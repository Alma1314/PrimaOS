//! Userspace path, rooted-view and owner-aware OFD policy over NodeBackend.
//! The disk implementation is RedoxFS; this module contains no disk codec.
//! Names remain bounded to 16 bytes, paths to 64 bytes and six components.
//! Permissions, symlinks, null-device I/O and caller ownership are shared by
//! native services, batches and personalities. Inodes are not authorization.

mod backend;
mod handles;
mod nodes;
mod policy_io;
pub use backend::{BackendFiles, FileBackend};
pub use handles::{FileInfo, HandleId, OpenFiles, SeekFrom};
pub use nodes::NodeBackend;
pub use policy_io::{
    dir_entry, dir_entry_count, metadata, read, read_link, read_node, resize, truncate, write,
};
use policy_io::{has_children, lookup};

/// Live-node budget, including unlinked nodes retained by open references.
pub const MAX_NODES: usize = 32;
/// 单个名称的字节上限。
pub const MAX_NAME: usize = 16;
/// 一次 VFS 请求可携带的路径字节上限。
pub const MAX_PATH: usize = 64;
/// 路径分量上限。
pub const MAX_COMPONENTS: usize = 6;
/// 根节点编号。
pub const ROOT: NodeId = 0;

/// 一个会话可见的根视图。绝对路径从 `root` 开始，`..` 在 `root` 处停留；
/// `shared` 指向另一个子树（显式共享），`..` 从该子树根返回 `root`。
/// 视图只约束路径解析，不改变节点归属或打开对象权限。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub root: NodeId,
    pub shared: Option<NodeId>,
}

impl View {
    /// 服务根：既有协议与直接客户端的行为。
    pub const ROOT: Self = Self {
        root: ROOT,
        shared: None,
    };

    pub const fn new(root: NodeId) -> Self {
        Self { root, shared: None }
    }

    pub const fn shared(root: NodeId, shared: NodeId) -> Self {
        Self {
            root,
            shared: Some(shared),
        }
    }
}

/// 视图内的共享挂载名；仅作为 `View.root` 的第一段匹配。
pub const SHARED_MOUNT: &[u8] = b"shared";

/// 保留的已删除节点父号；后端不得把它作为真实节点编号。
/// 只有最后一个打开引用释放后，节点槽和内容才可复用。
pub const FREE_PARENT: NodeId = 0xff;

/// 节点是否已被删除（槽位可复用）。
fn is_free(node: &Node) -> bool {
    node.parent == FREE_PARENT
}

/// Backend-local path identity within one instance; never an authority token.
/// Its u32 width is independent of the live-node budget. RedoxFS explicitly
/// maps inode-1 to this value and uses the actual inode in FileObjectId.
pub type NodeId = u32;

/// 文件系统实例代次。每次挂载/重开由服务单调发布，跨重启不保证可比较；
/// 旧代次的引用不得按数值相同命中新实例对象。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceEpoch(pub u32);

/// 后端对象号（例如 RedoxFS inode）。只在本实例内有意义，**不是授权凭据**；
/// 数值相同不构成跨实例命中，路径、受限视图、会话与 OFD owner 仍是授权来源。
///
/// 宽度取 `u64` 以容纳不同后端对象号；路径编号须由具体后端显式映射。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BackendObjectId(pub u64);

impl BackendObjectId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl From<NodeId> for BackendObjectId {
    fn from(node: NodeId) -> Self {
        Self(u64::from(node))
    }
}

impl TryFrom<BackendObjectId> for NodeId {
    type Error = ();

    /// 只检查 u32 宽度；转换结果不建立后端对象到路径节点的映射。
    fn try_from(object: BackendObjectId) -> Result<Self, Self::Error> {
        Self::try_from(object.0).map_err(|_| ())
    }
}

/// 文件对象身份：后端对象号只有与该对象所属实例代次配对后才是一个可核对的引用。
/// 它不是授权凭据；路径、受限视图、会话与 OFD owner 仍是授权来源。
///
/// DG-4 把身份键从 `NodeId` 宽化为 [`BackendObjectId`]，使身份不再截断后端对象号；
/// 后端自行维护路径编号与实际对象身份之间的映射。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileObjectId {
    pub instance: InstanceEpoch,
    pub object: BackendObjectId,
}

impl FileObjectId {
    pub const fn new(instance: InstanceEpoch, object: BackendObjectId) -> Self {
        Self { instance, object }
    }

    /// 引用是否属于给定实例；旧代次一律 `Stale`，不得按数值相同命中新实例对象。
    pub const fn is_stale(self, instance: InstanceEpoch) -> bool {
        self.instance.0 != instance.0
    }
}

/// 节点类型。数值是线上/镜像编码，不直接等于 Linux `d_type`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NodeKind {
    Directory = 0,
    File = 1,
    /// `/dev/null` 一类字符设备占位：读总是 EOF，写被丢弃。
    Null = 2,
    /// M13a：符号链接；目标字节保存在内容区（`data`/`size`），不占节点内联空间。
    Symlink = 3,
}

impl NodeKind {
    /// 从线上编码解析；未知编码确定失败。
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Directory),
            1 => Some(Self::File),
            2 => Some(Self::Null),
            3 => Some(Self::Symlink),
            _ => None,
        }
    }

    /// 线上编码。
    pub const fn as_raw(self) -> u8 {
        self as u8
    }
}

/// VFS 逻辑错误；存储服务把它们映射到冻结 errno。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VfsError {
    /// `ENOENT`。
    NoEnt,
    /// `ENOTDIR`。
    NotDir,
    /// `EACCES`。
    Access,
    /// `EEXIST`。
    Exist,
    /// `EINVAL`。
    Invalid,
    /// `ENOSPC`。
    NoSpace,
    /// 镜像未格式化/损坏。
    Unformatted,
    /// 调用方提供的存储读写失败。
    Io,
    /// `ELOOP`：符号链接展开超过冻结深度。
    Loop,
    /// 打开句柄不存在，或访问模式不允许此操作。
    BadHandle,
    /// 打开文件表已满（由 personality 选择 errno/status 映射）。
    TooManyOpen,
    /// `ESTALE`：引用属于已失效的实例代次；不得回落到新实例的同号对象。
    Stale,
}

/// 一个 VFS 节点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    /// Backend-local node identity, separate from storage placement.
    pub id: NodeId,
    pub kind: NodeKind,
    pub parent: NodeId,
    /// 后端打开引用的有界快照；引用增减通过 NodeBackend，禁止复制表来复制引用。
    open_refs: u8,
    /// 权限位（低 9 位）。单用户模型只看 owner 读写位。
    pub mode: u16,
    pub size: u64,
    pub name_len: u8,
    pub name: [u8; MAX_NAME],
}

impl Node {
    pub fn open_references(&self) -> u8 {
        self.open_refs
    }

    pub fn snapshot(
        id: NodeId,
        kind: NodeKind,
        parent: NodeId,
        mode: u16,
        size: u64,
        open_refs: u8,
        bytes: &[u8],
    ) -> Result<Self, VfsError> {
        if bytes.len() > MAX_NAME {
            return Err(VfsError::Invalid);
        }
        let mut name = [0; MAX_NAME];
        name[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            id,
            kind,
            parent,
            mode,
            size,
            open_refs,
            name_len: bytes.len() as u8,
            name,
        })
    }
    /// 节点名称字节。
    pub fn name_bytes(&self) -> &[u8] {
        &self.name[..self.name_len as usize]
    }

    /// owner 写位；阶段 5 的单用户权限模型只用这一位做写检查。
    pub fn writable(&self) -> bool {
        self.mode & 0o200 != 0
    }

    /// owner 读位。
    pub fn readable(&self) -> bool {
        self.mode & 0o400 != 0
    }
}

/// 目录枚举的一条记录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub node: NodeId,
    pub kind: NodeKind,
    pub name_len: u8,
    pub name: [u8; MAX_NAME],
}

impl DirEntry {
    /// 名称字节。
    pub fn name_bytes(&self) -> &[u8] {
        &self.name[..self.name_len as usize]
    }
}

/// 访问意图；各 personality/协议在边界处解码自己的 flag 数值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccessMode {
    #[default]
    ReadOnly,
    WriteOnly,
    ReadWrite,
}

impl AccessMode {
    pub const fn allows_read(self) -> bool {
        !matches!(self, Self::WriteOnly)
    }
    pub const fn allows_write(self) -> bool {
        !matches!(self, Self::ReadOnly)
    }
}

/// `open` 的规范化意图；不接受任何 OS 的原始 flag 位。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenFlags {
    pub access: AccessMode,
    pub create: bool,
    pub exclusive: bool,
    pub truncate: bool,
    pub append: bool,
    pub directory: bool,
}

/// 一次成功 open 的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub id: NodeId,
    pub node: Node,
}

const TINY_ELF: &[u8] = &tiny_elf();
const fn tiny_elf() -> [u8; 530] {
    let mut bytes = [0; 530];
    let fields = [
        (0, 127),
        (1, b'E'),
        (2, b'L'),
        (3, b'F'),
        (4, 2),
        (5, 1),
        (6, 1),
        (16, 2),
        (18, 62),
        (20, 1),
        (25, 2),
        (26, 64),
        (32, 64),
        (52, 64),
        (54, 56),
        (56, 2),
        (64, 1),
        (68, 5),
        (82, 64),
        (90, 64),
        (96, 18),
        (97, 2),
        (105, 16),
        (113, 16),
        (120, 4),
        (128, 176),
        (152, 44),
    ];
    let mut i = 0;
    while i < fields.len() {
        bytes[fields[i].0] = fields[i].1;
        i += 1;
    }
    let note = prima_abi::program_contract::note(prima_abi::program_contract::POSIX_STATIC, 1);
    i = 0;
    while i < note.len() {
        let word = note[i].to_le_bytes();
        let mut j = 0;
        while j < 4 {
            bytes[176 + i * 4 + j] = word[j];
            j += 1;
        }
        i += 1;
    }
    let code = [
        0x48, 0x8b, 0x04, 0x24, 0x48, 0x89, 0xc7, 0x48, 0xc7, 0xc0, 54, 0, 0, 0, 0x0f, 0x05, 0xeb,
        0xfe,
    ];
    i = 0;
    while i < code.len() {
        bytes[512 + i] = code[i];
        i += 1;
    }
    bytes
}

struct InitialNode {
    name: &'static [u8],
    parent: NodeId,
    kind: NodeKind,
    mode: u16,
    content: &'static [u8],
}

/// 静态根文件系统。顺序必须保持：父节点先于子节点，节点 0 固定为根。
const INITIAL: [InitialNode; 13] = [
    InitialNode {
        name: b"",
        parent: ROOT,
        kind: NodeKind::Directory,
        mode: 0o555,
        content: b"",
    },
    InitialNode {
        name: b"f",
        parent: ROOT,
        kind: NodeKind::File,
        mode: 0o666,
        content: b"",
    },
    InitialNode {
        name: b"README",
        parent: ROOT,
        kind: NodeKind::File,
        mode: 0o444,
        content: b"prima rootfs\n",
    },
    InitialNode {
        name: b"etc",
        parent: ROOT,
        kind: NodeKind::Directory,
        mode: 0o555,
        content: b"",
    },
    InitialNode {
        name: b"motd",
        parent: 3,
        kind: NodeKind::File,
        mode: 0o444,
        content: b"welcome\n",
    },
    InitialNode {
        name: b"hostname",
        parent: 3,
        kind: NodeKind::File,
        mode: 0o444,
        content: b"prima\n",
    },
    InitialNode {
        name: b"usr",
        parent: ROOT,
        kind: NodeKind::Directory,
        mode: 0o555,
        content: b"",
    },
    InitialNode {
        name: b"lib",
        parent: 6,
        kind: NodeKind::Directory,
        mode: 0o555,
        content: b"",
    },
    InitialNode {
        name: b"version",
        parent: 7,
        kind: NodeKind::File,
        mode: 0o444,
        content: b"1.0\n",
    },
    InitialNode {
        name: b"tmp",
        parent: ROOT,
        kind: NodeKind::Directory,
        mode: 0o777,
        content: b"",
    },
    InitialNode {
        name: b"dev",
        parent: ROOT,
        kind: NodeKind::Directory,
        mode: 0o555,
        content: b"",
    },
    InitialNode {
        name: b"null",
        parent: 10,
        kind: NodeKind::Null,
        mode: 0o666,
        content: b"",
    },
    InitialNode {
        name: b"tiny.elf",
        kind: NodeKind::File,
        parent: ROOT,
        mode: 0o755,
        content: TINY_ELF,
    },
];

/// Populate a freshly created backend with the existing Prima root fixture.
/// Explicit host/image construction only; mounting never calls this function.
pub fn populate_root<S: NodeBackend>(storage: &mut S) -> Result<(), VfsError> {
    if storage.entry_count(ROOT)? != 2 {
        return Err(VfsError::Exist);
    }
    let mut ids = [ROOT; INITIAL.len()];
    for (index, initial) in INITIAL.iter().enumerate().skip(1) {
        ids[index] = storage
            .create_node(
                ids[initial.parent as usize],
                initial.name,
                initial.kind,
                initial.mode,
                initial.content,
            )?
            .id;
    }
    storage.set_mode(ROOT, INITIAL[0].mode)
}

#[derive(Clone, Copy)]
struct Component {
    len: u8,
    bytes: [u8; MAX_NAME],
}

impl Component {
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    fn is_dot(&self) -> bool {
        self.as_bytes() == b"."
    }

    fn is_dot_dot(&self) -> bool {
        self.as_bytes() == b".."
    }
}

struct ParsedPath {
    count: u8,
    components: [Component; MAX_COMPONENTS],
    absolute: bool,
    trailing_slash: bool,
}

impl ParsedPath {
    fn parse(path: &[u8]) -> Result<Self, VfsError> {
        if path.is_empty() || path.len() > MAX_PATH || path.contains(&0) {
            return Err(VfsError::Invalid);
        }
        let absolute = path[0] == b'/';
        let trailing_slash = path.last() == Some(&b'/');
        let mut parsed = Self {
            count: 0,
            components: [Component {
                len: 0,
                bytes: [0u8; MAX_NAME],
            }; MAX_COMPONENTS],
            absolute,
            trailing_slash,
        };
        let mut index = 0usize;
        while index < path.len() {
            if path[index] == b'/' {
                index += 1;
                continue;
            }
            let start = index;
            while index < path.len() && path[index] != b'/' {
                index += 1;
            }
            let bytes = &path[start..index];
            if bytes.len() > MAX_NAME {
                return Err(VfsError::Invalid);
            }
            if parsed.count as usize == MAX_COMPONENTS {
                return Err(VfsError::Invalid);
            }
            let mut component = Component {
                len: bytes.len() as u8,
                bytes: [0u8; MAX_NAME],
            };
            component.bytes[..bytes.len()].copy_from_slice(bytes);
            parsed.components[parsed.count as usize] = component;
            parsed.count += 1;
        }
        if !absolute && parsed.count == 0 {
            return Err(VfsError::Invalid);
        }
        Ok(parsed)
    }

    fn component(&self, index: usize) -> &Component {
        &self.components[index]
    }

    fn prefix(&self) -> Self {
        let mut prefix = Self {
            count: self.count.saturating_sub(1),
            components: self.components,
            absolute: self.absolute,
            trailing_slash: false,
        };
        prefix.count = prefix.count.min(MAX_COMPONENTS as u8);
        prefix
    }

    fn last(&self) -> Option<&Component> {
        if self.count == 0 {
            None
        } else {
            Some(&self.components[self.count as usize - 1])
        }
    }
}

/// M13a：符号链接展开的冻结深度上限。
pub const MAX_SYMLINK_DEPTH: u8 = 8;
/// 展开符号链接时待处理分量的上限（避免无限增长）。
const PENDING_COMPONENTS: usize = MAX_COMPONENTS * 2 + 4;

/// 按分量逐项走路径，并在遇到符号链接时展开。
///
/// 相对目标从链接所在目录开始，绝对目标从视图根开始；展开深度由
/// [`MAX_SYMLINK_DEPTH`] 冻结，剩余分量按原顺序接在目标分量之后。链接目标
/// 本身仍受 [`MAX_PATH`] 解析规则约束，故总分量数有界。
fn walk<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    parsed: &ParsedPath,
) -> Result<NodeId, VfsError> {
    let mut current = if parsed.absolute { view.root } else { start };
    if !parsed.absolute && !in_view(storage, view, current)? {
        return Err(VfsError::Access);
    }
    if !parsed.absolute && read_node(storage, current)?.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    let mut pending = [Component {
        len: 0,
        bytes: [0u8; MAX_NAME],
    }; PENDING_COMPONENTS];
    let mut count = 0usize;
    for index in 0..parsed.count as usize {
        pending[count] = *parsed.component(index);
        count += 1;
    }
    let mut index = 0usize;
    let mut depth = 0u8;
    let mut require_directory = parsed.trailing_slash;
    while index < count {
        let component = pending[index];
        if current == view.root
            && let Some(shared) = view.shared
            && component.as_bytes() == SHARED_MOUNT
        {
            // 显式共享挂载：只匹配视图根的第一段；其 `..` 返回视图根。
            current = shared;
            index += 1;
            continue;
        }
        index += 1;
        if read_node(storage, current)?.kind != NodeKind::Directory {
            return Err(VfsError::NotDir);
        }
        if component.is_dot() {
            continue;
        }
        if component.is_dot_dot() {
            current = parent_in_view(storage, view, current)?;
            continue;
        }
        let id = lookup(storage, current, component.as_bytes())?.ok_or(VfsError::NoEnt)?;
        let node = read_node(storage, id)?;
        if node.kind != NodeKind::Symlink {
            current = id;
            continue;
        }
        if depth >= MAX_SYMLINK_DEPTH {
            return Err(VfsError::Loop);
        }
        depth += 1;
        let target = read_link(storage, &node)?;
        let len = node.size as usize;
        let target = ParsedPath::parse(&target[..len])?;
        let remaining = count - index;
        let total = remaining + target.count as usize;
        if total > PENDING_COMPONENTS {
            return Err(VfsError::Invalid);
        }
        if remaining == 0 && target.trailing_slash {
            require_directory = true;
        }
        // 目标分量插到剩余分量之前；相对目标以链接父目录为基准。
        pending.copy_within(index..count, target.count as usize);
        pending[..target.count as usize]
            .copy_from_slice(&target.components[..target.count as usize]);
        index = 0;
        count = total;
        current = if target.absolute {
            view.root
        } else {
            node.parent
        };
    }
    if require_directory && read_node(storage, current)?.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if !in_view(storage, view, current)? {
        return Err(VfsError::Access);
    }
    Ok(current)
}

/// `..` 在视图根处停留；共享子树根返回视图根。
fn parent_in_view<S: NodeBackend>(
    storage: &mut S,
    view: View,
    current: NodeId,
) -> Result<NodeId, VfsError> {
    if current == view.root {
        return Ok(view.root);
    }
    if view.shared == Some(current) {
        return Ok(view.root);
    }
    Ok(read_node(storage, current)?.parent)
}

/// 节点是否属于视图（根子树或共享子树）。
pub fn in_view<S: NodeBackend>(
    storage: &mut S,
    view: View,
    node: NodeId,
) -> Result<bool, VfsError> {
    if in_subtree(storage, view.root, node)? {
        return Ok(true);
    }
    match view.shared {
        Some(shared) => in_subtree(storage, shared, node),
        None => Ok(false),
    }
}

/// 解析路径（不创建）。`start` 是相对路径的起始目录；绝对路径从服务根开始。
pub fn resolve<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    path: &[u8],
) -> Result<NodeId, VfsError> {
    resolve_in(storage, View::ROOT, start, path)
}

/// 受限视图内的路径解析；绝对路径从视图根开始。
pub fn resolve_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    path: &[u8],
) -> Result<NodeId, VfsError> {
    walk(storage, view, start, &ParsedPath::parse(path)?)
}

/// M13a：解析到**末项本身**，不跟随末项的符号链接（`lstat`/`readlink` 语义）。
///
/// 前缀分量仍按 [`walk`] 展开链接；末项为空、`.`、`..` 或父目录不存在时确定失败。
pub fn resolve_link<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    path: &[u8],
) -> Result<NodeId, VfsError> {
    resolve_link_in(storage, View::ROOT, start, path)
}

/// 受限视图内的 `lstat` 路径解析。
pub fn resolve_link_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    path: &[u8],
) -> Result<NodeId, VfsError> {
    let parsed = ParsedPath::parse(path)?;
    if parsed.count == 0 {
        return Err(VfsError::Invalid);
    }
    let last = parsed.last().copied().ok_or(VfsError::Invalid)?;
    if last.is_dot() || last.is_dot_dot() {
        return Err(VfsError::Invalid);
    }
    let directory = walk(storage, view, start, &parsed.prefix())?;
    if !in_view(storage, view, directory)? {
        return Err(VfsError::Access);
    }
    lookup(storage, directory, last.as_bytes())?.ok_or(VfsError::NoEnt)
}

/// 打开/创建文件或目录。
pub fn open<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    path: &[u8],
    flags: OpenFlags,
) -> Result<Opened, VfsError> {
    open_in(storage, View::ROOT, start, path, flags)
}

/// 受限视图内的打开/创建；路径解析与创建都不能越过视图根。
pub fn open_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    path: &[u8],
    flags: OpenFlags,
) -> Result<Opened, VfsError> {
    let parsed = ParsedPath::parse(path)?;
    // 独占创建按目录项判断，不能先跟随末项链接（包括悬空链接）。
    if flags.create
        && flags.exclusive
        && let Some(last) = parsed.last()
    {
        let parent = walk(storage, view, start, &parsed.prefix())?;
        if lookup(storage, parent, last.as_bytes())?.is_some() {
            return Err(VfsError::Exist);
        }
    }
    let resolved = walk(storage, view, start, &parsed);
    if let Ok(id) = resolved {
        return finish_open(storage, id, flags);
    }
    if resolved != Err(VfsError::NoEnt) || !flags.create {
        return Err(resolved.err().unwrap_or(VfsError::NoEnt));
    }
    // 只有**末项**缺失才允许创建；前缀缺失/非目录仍按原错误返回。
    let Some(last) = parsed.last().copied() else {
        return Err(VfsError::NoEnt);
    };
    if last.is_dot() || last.is_dot_dot() {
        return Err(VfsError::NoEnt);
    }
    let directory = walk(storage, view, start, &parsed.prefix())?;
    if !in_view(storage, view, directory)? {
        return Err(VfsError::Access);
    }
    let parent = read_node(storage, directory)?;
    if parent.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if !parent.writable() {
        return Err(VfsError::Access);
    }
    if flags.directory {
        return Err(VfsError::NoEnt);
    }
    if parsed.trailing_slash {
        return Err(VfsError::NotDir);
    }
    if lookup(storage, directory, last.as_bytes())?.is_some() {
        let id = walk(storage, view, start, &parsed)?;
        return finish_open(storage, id, flags);
    }
    storage.create_node(directory, last.as_bytes(), NodeKind::File, 0o666, &[])
}

fn finish_open<S: NodeBackend>(
    storage: &mut S,
    id: NodeId,
    flags: OpenFlags,
) -> Result<Opened, VfsError> {
    let mut node = read_node(storage, id)?;
    if node.open_refs == u8::MAX {
        return Err(VfsError::TooManyOpen);
    }
    if flags.create && flags.exclusive {
        return Err(VfsError::Exist);
    }
    if flags.directory && node.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if flags.access.allows_read() && node.kind != NodeKind::Null && !node.readable() {
        return Err(VfsError::Access);
    }
    if flags.access.allows_write() {
        // `/dev/null` 接受任意 access：读总是 EOF，写被丢弃。
        if node.kind == NodeKind::Null {
            // allowed
        } else if node.kind != NodeKind::File || !node.writable() {
            return Err(VfsError::Access);
        }
    }
    if flags.truncate {
        if node.kind != NodeKind::File || !node.writable() {
            return Err(VfsError::Access);
        }
        storage.resize_data(&mut node, 0)?;
        node = read_node(storage, id)?;
    }
    Ok(Opened { id, node })
}

/// `mkdir`：在可写目录中创建一个空目录（mode 由调用方忽略，统一 0777/可写）。
pub fn mkdir<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    path: &[u8],
) -> Result<NodeId, VfsError> {
    mkdir_in(storage, View::ROOT, start, path)
}

/// 受限视图内的 `mkdir`。
pub fn mkdir_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    path: &[u8],
) -> Result<NodeId, VfsError> {
    let parsed = ParsedPath::parse(path)?;
    if parsed.count == 0 {
        return Err(VfsError::Exist);
    }
    let last = parsed.last().copied().ok_or(VfsError::Invalid)?;
    if last.is_dot() || last.is_dot_dot() {
        return Err(VfsError::Exist);
    }
    let directory = walk(storage, view, start, &parsed.prefix())?;
    if !in_view(storage, view, directory)? {
        return Err(VfsError::Access);
    }
    let parent = read_node(storage, directory)?;
    if parent.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if !parent.writable() {
        return Err(VfsError::Access);
    }
    if lookup(storage, directory, last.as_bytes())?.is_some() {
        return Err(VfsError::Exist);
    }
    storage
        .create_node(directory, last.as_bytes(), NodeKind::Directory, 0o777, &[])
        .map(|node| node.id)
}

/// `unlink`/`rmdir`：删除末项。目录必须为空（`remove_dir`），普通文件/设备按文件删除；
/// 根、`.`、`..` 与只读父目录确定失败。打开目录暂不允许删除，普通文件可延迟回收。
pub fn unlink<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    path: &[u8],
    remove_dir: bool,
) -> Result<NodeId, VfsError> {
    unlink_in(storage, View::ROOT, start, path, remove_dir)
}

/// 受限视图内的 `unlink`/`rmdir`。
pub fn unlink_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    path: &[u8],
    remove_dir: bool,
) -> Result<NodeId, VfsError> {
    let parsed = ParsedPath::parse(path)?;
    if parsed.count == 0 {
        return Err(VfsError::Access);
    }
    let last = parsed.last().copied().ok_or(VfsError::Invalid)?;
    if last.is_dot() || last.is_dot_dot() {
        return Err(VfsError::Invalid);
    }
    let directory = walk(storage, view, start, &parsed.prefix())?;
    if !in_view(storage, view, directory)? {
        return Err(VfsError::Access);
    }
    let parent = read_node(storage, directory)?;
    if parent.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if !parent.writable() {
        return Err(VfsError::Access);
    }
    let id = lookup(storage, directory, last.as_bytes())?.ok_or(VfsError::NoEnt)?;
    let node = read_node(storage, id)?;
    // 尾随 `/` 要求目标是目录（Linux `unlink("file/")` → ENOTDIR）。
    if parsed.trailing_slash && node.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if remove_dir {
        if node.kind != NodeKind::Directory {
            return Err(VfsError::NotDir);
        }
        if has_children(storage, id)? {
            // 冻结错误集没有 ENOTEMPTY；用 EACCES 表达“目录非空不可删”。
            return Err(VfsError::Access);
        }
        if node.open_refs != 0 {
            return Err(VfsError::Access);
        }
    } else {
        if node.kind == NodeKind::Directory {
            // 冻结错误集没有 EISDIR；用 EACCES 表达“目录不能用 unlink 删除”。
            return Err(VfsError::Access);
        }
        if node.kind == NodeKind::Null {
            return Err(VfsError::Access);
        }
    }
    storage.remove_node(directory, last.as_bytes(), id)?;
    Ok(id)
}

/// M13b：修改节点权限位（低 12 位）。路径跟随符号链接；空路径表示 `start` 节点
/// 本身（`fchmod`）。单用户模型不校验 uid/gid，只保存与检查 owner 读写位。
pub fn chmod<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    path: &[u8],
    mode: u16,
) -> Result<(), VfsError> {
    chmod_in(storage, View::ROOT, start, path, mode)
}

/// 受限视图内的 `chmod`/`fchmod`；空路径的 `start` 也必须在视图内。
pub fn chmod_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    path: &[u8],
    mode: u16,
) -> Result<(), VfsError> {
    if mode > 0o777 {
        return Err(VfsError::Invalid);
    }
    let id = if path.is_empty() {
        read_node(storage, start)?; // 仅校验节点存在，不跟随
        start
    } else {
        resolve_in(storage, view, start, path)?
    };
    if !in_view(storage, view, id)? {
        return Err(VfsError::Access);
    }
    storage.set_mode(id, mode)
}

/// M13a：在可写目录中创建符号链接，目标字节写入内容区。
///
/// 目标只做长度/非空校验，不要求当前存在（允许悬空链接）；解析时再按冻结深度
/// 展开。路径分量沿用 [`ParsedPath`] 上限，不复用 `path` 参数做拼接。
pub fn symlink<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    target: &[u8],
    path: &[u8],
) -> Result<NodeId, VfsError> {
    symlink_in(storage, View::ROOT, start, target, path)
}

/// 受限视图内的符号链接创建。
pub fn symlink_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    target: &[u8],
    path: &[u8],
) -> Result<NodeId, VfsError> {
    if target.is_empty() || target.len() > MAX_PATH {
        return Err(VfsError::Invalid);
    }
    let parsed = ParsedPath::parse(path)?;
    if parsed.count == 0 {
        return Err(VfsError::Exist);
    }
    let last = parsed.last().copied().ok_or(VfsError::Invalid)?;
    if last.is_dot() || last.is_dot_dot() {
        return Err(VfsError::Exist);
    }
    let directory = walk(storage, view, start, &parsed.prefix())?;
    if !in_view(storage, view, directory)? {
        return Err(VfsError::Access);
    }
    let parent = read_node(storage, directory)?;
    if parent.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if !parent.writable() {
        return Err(VfsError::Access);
    }
    if lookup(storage, directory, last.as_bytes())?.is_some() {
        return Err(VfsError::Exist);
    }
    storage
        .create_node(directory, last.as_bytes(), NodeKind::Symlink, 0o777, target)
        .map(|node| node.id)
}

/// `candidate` 是否位于 `ancestor` 之下（含自身）。
fn in_subtree<S: NodeBackend>(
    storage: &mut S,
    ancestor: NodeId,
    candidate: NodeId,
) -> Result<bool, VfsError> {
    let mut current = candidate;
    for _ in 0..=MAX_NODES {
        if current == ancestor {
            return Ok(true);
        }
        if current == ROOT {
            return Ok(false);
        }
        current = read_node(storage, current)?.parent;
        if current == FREE_PARENT {
            return Ok(false);
        }
    }
    Ok(false)
}

/// M13a：同一 VFS 内重命名/移动节点；末项不跟随符号链接。
///
/// 目标已存在时：文件/链接可替换文件/链接，目录只能替换空目录；错误集沿用
/// 冻结的 `ENOENT`/`ENOTDIR`/`EACCES`/`EINVAL`，不新增 errno。
pub fn rename<S: NodeBackend>(
    storage: &mut S,
    start: NodeId,
    from: &[u8],
    to: &[u8],
) -> Result<(), VfsError> {
    rename_in(storage, View::ROOT, start, from, to)
}

/// 受限视图内的重命名；源和目标都必须解析到同一视图。
pub fn rename_in<S: NodeBackend>(
    storage: &mut S,
    view: View,
    start: NodeId,
    from: &[u8],
    to: &[u8],
) -> Result<(), VfsError> {
    let from_parsed = ParsedPath::parse(from)?;
    if from_parsed.count == 0 {
        return Err(VfsError::Invalid);
    }
    let from_last = from_parsed.last().copied().ok_or(VfsError::Invalid)?;
    if from_last.is_dot() || from_last.is_dot_dot() {
        return Err(VfsError::Invalid);
    }
    let from_dir = walk(storage, view, start, &from_parsed.prefix())?;
    if !in_view(storage, view, from_dir)? {
        return Err(VfsError::Access);
    }
    if !read_node(storage, from_dir)?.writable() {
        return Err(VfsError::Access);
    }
    let from_id = lookup(storage, from_dir, from_last.as_bytes())?.ok_or(VfsError::NoEnt)?;
    let from_node = read_node(storage, from_id)?;
    if from_parsed.trailing_slash && from_node.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    let to_parsed = ParsedPath::parse(to)?;
    if to_parsed.count == 0 {
        return Err(VfsError::Invalid);
    }
    let to_last = to_parsed.last().copied().ok_or(VfsError::Invalid)?;
    if to_last.is_dot() || to_last.is_dot_dot() {
        return Err(VfsError::Invalid);
    }
    let to_dir = walk(storage, view, start, &to_parsed.prefix())?;
    if !in_view(storage, view, to_dir)? {
        return Err(VfsError::Access);
    }
    let to_parent = read_node(storage, to_dir)?;
    if to_parent.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if !to_parent.writable() {
        return Err(VfsError::Access);
    }
    if to_parsed.trailing_slash && from_node.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    if to_dir == from_id {
        return Err(VfsError::Invalid);
    }
    if from_node.kind == NodeKind::Directory && in_subtree(storage, from_id, to_dir)? {
        return Err(VfsError::Invalid);
    }
    if let Some(existing) = lookup(storage, to_dir, to_last.as_bytes())? {
        if existing == from_id {
            // 同一路径：Linux 返回成功且不改动。
            return Ok(());
        }
        let target = read_node(storage, existing)?;
        if target.kind == NodeKind::Directory {
            if from_node.kind != NodeKind::Directory {
                return Err(VfsError::NotDir);
            }
            if has_children(storage, existing)? {
                return Err(VfsError::Access);
            }
            if target.open_refs != 0 {
                return Err(VfsError::Access);
            }
        } else if from_node.kind == NodeKind::Directory {
            return Err(VfsError::NotDir);
        }
    }
    storage.move_node(
        from_dir,
        from_last.as_bytes(),
        to_dir,
        to_last.as_bytes(),
        from_id,
    )
}

fn dir_record(entry: &DirEntry) -> usize {
    4 + entry.name_len as usize
}

/// 目录的序列化总字节数（每条记录：`node:u16 | kind:u8 | name_len:u8 | name`）。
pub fn dir_total<S: NodeBackend>(storage: &mut S, id: NodeId) -> Result<usize, VfsError> {
    let count = dir_entry_count(storage, id)?;
    let mut total = 0usize;
    for index in 0..count {
        if let Some(entry) = dir_entry(storage, id, index)? {
            total += dir_record(&entry);
        }
    }
    Ok(total)
}

/// 从目录序列化字节流中读取 `offset..` 的一段，返回拷贝的字节数。
pub fn dir_bytes<S: NodeBackend>(
    storage: &mut S,
    id: NodeId,
    offset: u64,
    out: &mut [u8],
) -> Result<usize, VfsError> {
    let count = dir_entry_count(storage, id)?;
    let mut position = 0usize;
    let mut written = 0usize;
    let begin = offset as usize;
    let end = begin.saturating_add(out.len());
    for index in 0..count {
        let Some(entry) = dir_entry(storage, id, index)? else {
            break;
        };
        let record_len = dir_record(&entry);
        if position >= end {
            break;
        }
        if position + record_len > begin {
            let record_start = position;
            // Neutral directory records retain u16 identities; reject overflow explicitly.
            // 更宽带号的线协议版本留给 RedoxFS 接线（R2）冻结。
            let node = u16::try_from(entry.node)
                .map_err(|_| VfsError::Invalid)?
                .to_le_bytes();
            let record = [node[0], node[1], entry.kind.as_raw(), entry.name_len];
            for (index, byte) in record.iter().enumerate() {
                let absolute = record_start + index;
                if absolute >= begin && absolute < end && written < out.len() {
                    let target = absolute - begin;
                    out[target] = *byte;
                    written += 1;
                }
            }
            for (index, byte) in entry.name_bytes().iter().enumerate() {
                let absolute = record_start + 4 + index;
                if absolute >= begin && absolute < end && written < out.len() {
                    let target = absolute - begin;
                    out[target] = *byte;
                    written += 1;
                }
            }
        }
        position += record_len;
    }
    Ok(written)
}
