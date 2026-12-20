//! 服务级打开对象。没有 syscall、errno、Linux fd 号或应用结构体布局。
//! 同一存储的多个表须由服务串行使用；表不实现 Clone，释放须显式 close/close_all。

use super::{
    self as fs, AccessMode, FileObjectId, InstanceEpoch, NodeBackend, NodeId, NodeKind, OpenFlags,
    VfsError,
};

/// 客户端局部句柄；服务按认证 owner 解析，不是 Capability 或全局表索引。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleId(pub usize);

/// 不包含磁盘/镜像布局的元数据。personality 自行转换 stat/dirent/status。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileInfo {
    pub id: NodeId,
    pub kind: NodeKind,
    pub size: u64,
    pub mode: u16,
}

impl FileInfo {
    pub(super) fn new(id: NodeId, node: &fs::Node) -> Self {
        Self {
            id,
            kind: node.kind,
            size: node.size,
            mode: node.mode,
        }
    }
}

/// 相对游标的有符号位移；不依赖某个 OS 的 whence 数值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekFrom {
    Start(i64),
    Current(i64),
    End(i64),
}

#[derive(Clone, Copy)]
struct OpenFile {
    /// 跨实例可核对的对象身份；授权与命中都以它为准。
    object: FileObjectId,
    /// 同实例的路径层节点号；后端负责映射到 `object` 的真实对象号。
    node: NodeId,
    offset: u64,
    access: AccessMode,
    append: bool,
    owners: u32,
    handles: [usize; 32],
}

/// 固定容量、无分配的打开文件表。一个表项对应一个打开对象；dup 的 fd 别名由
/// LibOS 管理并继续引用同一 HandleId。独立 open 得到独立游标。
///
/// 表绑定一个实例代次：`bind_instance` 发布新代次后，既有表项全部视为旧实例
/// 引用（对象操作返回 [`VfsError::Stale`]），`close` 只释放槽位、不触碰存储。
pub struct OpenFiles<const N: usize> {
    files: [Option<OpenFile>; N],
    owner: u8,
    owner_limit: usize,
    instance: InstanceEpoch,
    /// 每个 owner 槽位的内核能力空间 id；0 表示未绑定/内核控制路径（不受限）。
    owner_space: [u32; 32],
    /// 每个能力空间的 OFD 上限；0 表示不启用。
    space_limit: usize,
}

impl<const N: usize> Default for OpenFiles<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> OpenFiles<N> {
    pub const fn new() -> Self {
        Self::with_owner_limit(N)
    }

    /// Service policy, applied before any create/truncate side effect. Shared
    /// OFDs count once for each holder, independently of fd aliases.
    pub const fn with_owner_limit(owner_limit: usize) -> Self {
        Self {
            files: [None; N],
            owner: 0,
            owner_limit,
            instance: InstanceEpoch(0),
            owner_space: [0; 32],
            space_limit: 0,
        }
    }

    /// 绑定 owner 槽位的内核能力空间；0 解除绑定（控制路径不受每空间上限）。
    pub fn set_owner_space(&mut self, owner: u8, space: u32) -> Result<(), VfsError> {
        let Some(slot) = self.owner_space.get_mut(owner as usize) else {
            return Err(VfsError::Invalid);
        };
        *slot = space;
        Ok(())
    }

    /// 启用每能力空间的 OFD 上限；0 关闭。
    pub fn set_space_limit(&mut self, limit: usize) {
        self.space_limit = limit;
    }

    /// 与 `owner` 同属一个能力空间的所有 owner 位；未绑定/内核路径返回 0。
    pub fn space_mask(&self, owner: u8) -> u32 {
        let Some(space) = self.owner_space.get(owner as usize) else {
            return 0;
        };
        if *space == 0 {
            return 0;
        }
        let mut mask = 0u32;
        for (slot, mapped) in self.owner_space.iter().enumerate() {
            if *mapped == *space {
                mask |= 1 << slot;
            }
        }
        mask
    }

    /// 当前 owner 绑定的能力空间域；未绑定/控制路径为内核域 0。
    pub fn charge_domain(&self) -> u64 {
        u64::from(
            self.owner_space
                .get(self.owner as usize)
                .copied()
                .unwrap_or(0),
        )
    }

    fn bind_storage_domain<S: NodeBackend>(&self, storage: &mut S) {
        storage.set_charge_domain(self.charge_domain());
    }

    /// `mask` 中任一 owner 可访问的 OFD 数（共享 OFD 只计一次）。
    pub fn count_for_owners(&self, mask: u32) -> usize {
        self.files
            .iter()
            .flatten()
            .filter(|file| file.owners & mask != 0)
            .count()
    }

    fn space_headroom(&self) -> bool {
        if self.space_limit == 0 {
            return true;
        }
        let mask = self.space_mask(self.owner);
        mask == 0 || self.count_for_owners(mask) < self.space_limit
    }

    /// 当前表绑定的实例代次。
    pub const fn instance(&self) -> InstanceEpoch {
        self.instance
    }

    /// 发布新的实例代次（挂载/重开时由服务调用）。既有表项成为旧实例引用，
    /// 只能经由 `close` 释放槽位，不能再读写存储。
    pub fn bind_instance(&mut self, instance: InstanceEpoch) {
        self.instance = instance;
    }

    /// 句柄引用的文件对象身份；旧实例代次返回 `Stale`。
    pub fn object(&self, id: HandleId) -> Result<FileObjectId, VfsError> {
        self.get(id).map(|file| file.object)
    }

    /// Select an authenticated service-side Process/reservation slot.
    pub fn set_owner(&mut self, owner: u8) -> Result<(), VfsError> {
        if owner >= 32 {
            return Err(VfsError::Invalid);
        }
        self.owner = owner;
        Ok(())
    }

    /// Reserve every inherited OFD before publishing a fork child. The VFS
    /// open reference counts OFDs, while these bits count Process holders.
    pub fn fork_owner(&mut self, from: u8, to: u8) -> Result<(), VfsError> {
        if from >= 32 || to >= 32 || from == to {
            return Err(VfsError::Invalid);
        }
        if self
            .files
            .iter()
            .flatten()
            .any(|f| f.owners & (1 << to) != 0)
        {
            return Err(VfsError::Invalid);
        }
        if self.owner_len(from) > self.owner_limit {
            return Err(VfsError::TooManyOpen);
        }
        for file in self.files.iter_mut().flatten() {
            if file.owners & (1 << from) != 0 {
                file.handles[to as usize] = file.handles[from as usize];
                file.owners |= 1 << to;
            }
        }
        Ok(())
    }

    pub fn close_owner<S: NodeBackend>(
        &mut self,
        storage: &mut S,
        owner: u8,
    ) -> Result<(), VfsError> {
        let previous = self.owner;
        self.set_owner(owner)?;
        let result = self.close_all(storage);
        self.owner = previous;
        result
    }

    pub fn len(&self) -> usize {
        self.files.iter().flatten().count()
    }

    pub fn owner_len(&self, owner: u8) -> usize {
        self.files
            .iter()
            .flatten()
            .filter(|file| owner < 32 && file.owners & (1 << owner) != 0)
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // ponytail: the live service has nine entries; add an index only if larger
    // tables make this per-operation scan significant.
    fn slot(&self, id: HandleId) -> Result<usize, VfsError> {
        self.files
            .iter()
            .position(|file| {
                file.as_ref().is_some_and(|file| {
                    file.owners & (1 << self.owner) != 0
                        && file.handles[self.owner as usize] == id.0
                })
            })
            .ok_or(VfsError::BadHandle)
    }

    fn get(&self, id: HandleId) -> Result<&OpenFile, VfsError> {
        let file = self.files[self.slot(id)?].as_ref().unwrap();
        if file.object.instance != self.instance {
            return Err(VfsError::Stale);
        }
        Ok(file)
    }

    fn get_for<S: NodeBackend>(&self, storage: &S, id: HandleId) -> Result<&OpenFile, VfsError> {
        let file = self.get(id)?;
        if storage
            .instance_epoch()
            .is_some_and(|epoch| epoch != file.object.instance)
        {
            return Err(VfsError::Stale);
        }
        Ok(file)
    }

    fn get_mut(&mut self, id: HandleId) -> Result<&mut OpenFile, VfsError> {
        let slot = self.slot(id)?;
        Ok(self.files[slot].as_mut().unwrap())
    }

    /// 先预留表容量，再调用可能 create/truncate 的后端；表满无文件系统副作用。
    pub fn open<S: NodeBackend>(
        &mut self,
        storage: &mut S,
        start: NodeId,
        path: &[u8],
        flags: OpenFlags,
    ) -> Result<(HandleId, FileInfo), VfsError> {
        self.open_in(storage, fs::View::ROOT, start, path, flags)
    }

    /// 受限视图内的打开；路径解析与创建都不能越过视图根。
    pub fn open_in<S: NodeBackend>(
        &mut self,
        storage: &mut S,
        view: fs::View,
        start: NodeId,
        path: &[u8],
        flags: OpenFlags,
    ) -> Result<(HandleId, FileInfo), VfsError> {
        if storage
            .instance_epoch()
            .is_some_and(|epoch| epoch != self.instance)
        {
            return Err(VfsError::Stale);
        }
        // 每 owner/每能力空间准入都先于表项预留与后端副作用；space 0 不受限。
        if self.owner_len(self.owner) >= self.owner_limit || !self.space_headroom() {
            return Err(VfsError::TooManyOpen);
        }
        storage.set_charge_domain(self.charge_domain());
        let handle = (0..self.owner_limit.min(N))
            .find(|id| self.slot(HandleId(*id)).is_err())
            .ok_or(VfsError::TooManyOpen)?;
        let index = self
            .files
            .iter()
            .position(Option::is_none)
            .ok_or(VfsError::TooManyOpen)?;
        let opened = fs::open_in(storage, view, start, path, flags)?;
        let node = opened.node;
        storage.acquire(opened.id)?;
        let mut handles = [0; 32];
        handles[self.owner as usize] = handle;
        self.files[index] = Some(OpenFile {
            object: FileObjectId::new(self.instance, storage.object_id(opened.id)),
            node: opened.id,
            offset: 0,
            access: flags.access,
            append: flags.append,
            owners: 1 << self.owner,
            handles,
        });
        Ok((HandleId(handle), FileInfo::new(opened.id, &node)))
    }

    pub fn info<S: NodeBackend>(
        &self,
        storage: &mut S,
        id: HandleId,
    ) -> Result<FileInfo, VfsError> {
        let file = self.get_for(storage, id)?;
        fs::metadata(storage, file.node)
    }

    pub fn read<S: NodeBackend>(
        &mut self,
        storage: &mut S,
        id: HandleId,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        let file = self.get_for(storage, id)?;
        let node = fs::read_node(storage, file.node)?;
        if !file.access.allows_read() || node.kind == NodeKind::Directory {
            return Err(VfsError::BadHandle);
        }
        let count = fs::read(storage, &node, file.offset, out)?;
        self.get_mut(id)?.offset += count as u64;
        Ok(count)
    }

    /// 现有原生目录记录流；Linux dirent 布局在 C 适配层生成。
    pub fn read_directory_bytes<S: NodeBackend>(
        &mut self,
        storage: &mut S,
        id: HandleId,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        let file = self.get_for(storage, id)?;
        if !file.access.allows_read() {
            return Err(VfsError::BadHandle);
        }
        let count = fs::dir_bytes(storage, file.node, file.offset, out)?;
        self.get_mut(id)?.offset += count as u64;
        Ok(count)
    }

    pub fn write<S: NodeBackend>(
        &mut self,
        storage: &mut S,
        id: HandleId,
        bytes: &[u8],
    ) -> Result<usize, VfsError> {
        let file = self.get_for(storage, id)?;
        let mut node = fs::read_node(storage, file.node)?;
        if !file.access.allows_write() || node.kind == NodeKind::Directory {
            return Err(VfsError::BadHandle);
        }
        if node.kind == NodeKind::Null {
            return Ok(bytes.len());
        }
        self.bind_storage_domain(storage);
        let offset = if file.append { node.size } else { file.offset };
        let count = fs::write(storage, file.node, &mut node, offset, bytes)?;
        if count != 0 {
            self.get_mut(id)?.offset = offset + count as u64;
        }
        Ok(count)
    }

    pub fn seek<S: NodeBackend>(
        &mut self,
        storage: &mut S,
        id: HandleId,
        from: SeekFrom,
    ) -> Result<u64, VfsError> {
        let file = self.get_for(storage, id)?;
        let node = fs::read_node(storage, file.node)?;
        let (end, limit) = match node.kind {
            NodeKind::File => (node.size, storage.seek_limit()),
            NodeKind::Directory => {
                let end = fs::dir_total(storage, file.node)? as u64;
                (end, end)
            }
            NodeKind::Null => (0, 0),
            NodeKind::Symlink => return Err(VfsError::Invalid),
        };
        let (base, offset) = match from {
            SeekFrom::Start(offset) => (0, offset),
            SeekFrom::Current(offset) => (file.offset, offset),
            SeekFrom::End(offset) => (end, offset),
        };
        let next = base
            .checked_add_signed(offset)
            .filter(|next| *next <= limit)
            .ok_or(VfsError::Invalid)?;
        self.get_mut(id)?.offset = next;
        Ok(next)
    }

    /// 显式偏移读取；不触及共享 OFD 游标。
    pub fn read_at<S: NodeBackend>(
        &self,
        storage: &mut S,
        id: HandleId,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        let file = self.get_for(storage, id)?;
        if !file.access.allows_read() {
            return Err(VfsError::BadHandle);
        }
        let node = fs::read_node(storage, file.node)?;
        if node.kind != NodeKind::File {
            return Err(VfsError::Invalid);
        }
        fs::read(storage, &node, offset, out)
    }

    /// 显式偏移写入，忽略 append 且不触及共享 OFD 游标。
    pub fn write_at<S: NodeBackend>(
        &self,
        storage: &mut S,
        id: HandleId,
        offset: u64,
        bytes: &[u8],
    ) -> Result<usize, VfsError> {
        let file = self.get_for(storage, id)?;
        if !file.access.allows_write() {
            return Err(VfsError::BadHandle);
        }
        let mut node = fs::read_node(storage, file.node)?;
        if node.kind != NodeKind::File {
            return Err(VfsError::Invalid);
        }
        self.bind_storage_domain(storage);
        fs::write(storage, file.node, &mut node, offset, bytes)
    }

    /// 按打开时授予的 access 调整长度；后续 chmod 不撤销该授权。
    pub fn resize<S: NodeBackend>(
        &self,
        storage: &mut S,
        id: HandleId,
        size: u64,
    ) -> Result<(), VfsError> {
        let file = self.get_for(storage, id)?;
        if !file.access.allows_write() {
            return Err(VfsError::BadHandle);
        }
        let mut node = fs::read_node(storage, file.node)?;
        self.bind_storage_domain(storage);
        fs::resize(storage, file.node, &mut node, size)
    }

    /// 后端 release 成功后才释放表项；失败保留槽位，是否可重试由后端故障契约决定。
    /// 旧实例代次的表项只释放槽位：存储已属于新实例，不能按同号对象减引用。
    pub fn close<S: NodeBackend>(&mut self, storage: &mut S, id: HandleId) -> Result<(), VfsError> {
        let index = self.slot(id)?;
        let file = self.files[index].as_ref().unwrap();
        let remaining = file.owners & !(1 << self.owner);
        if remaining != 0 {
            self.files[index].as_mut().unwrap().owners = remaining;
            return Ok(());
        }
        if file.object.instance != self.instance
            || storage
                .instance_epoch()
                .is_some_and(|epoch| epoch != file.object.instance)
        {
            self.files[index] = None;
            return Ok(());
        }
        storage.release(file.node)?;
        self.files[index] = None;
        Ok(())
    }

    /// 显式会话清理；首个错误后保留剩余表项，失败实例须按后端契约处理。
    pub fn close_all<S: NodeBackend>(&mut self, storage: &mut S) -> Result<(), VfsError> {
        for index in 0..N {
            if let Some(file) = self.files[index]
                .as_ref()
                .filter(|file| file.owners & (1 << self.owner) != 0)
            {
                self.close(storage, HandleId(file.handles[self.owner as usize]))?;
            }
        }
        Ok(())
    }
}
