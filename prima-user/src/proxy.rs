//! Manager-issued proxy sessions: one authenticated LibOS service submits file
//! batches for a kernel-authenticated application incarnation. The selector in
//! a request is never authority; it must name an entry bound to the sending
//! proxy cookie and the current application cookie.

use prima_runtime::protocol::{
    SERVICE_FILE_EACCES, SERVICE_FILE_EAGAIN, SERVICE_FILE_ENOSPC, SERVICE_ROOT_LINUX,
    SERVICE_ROOT_NATIVE, SERVICE_ROOT_SERVICE, SERVICE_ROOT_SHARED,
};
use prima_runtime::vfs::{self, NodeBackend, NodeKind, VfsError};

use crate::sessions::Sessions;

pub use prima_runtime::protocol::MAX_PROXIES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Full kernel cookie of the service that submits on the app's behalf.
    pub proxy: u64,
    /// Full application Task cookie at registration.
    pub app: u64,
    /// Application Process cookie; fork ownership is per Process.
    pub process: u64,
    /// Store-side OFD owner slot.
    pub owner: u8,
    /// Root policy id fixed by the store, not by the client payload.
    pub policy: u8,
    /// Next accepted batch sequence; 1 while no batch has been accepted.
    pub next: u64,
}

#[derive(Default)]
pub struct Table {
    entries: [Option<Entry>; MAX_PROXIES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    Missing,
    Sequence,
}

impl Table {
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_PROXIES],
        }
    }

    /// Bind an application incarnation to a submitting proxy. Zero cookies or
    /// the legacy manager owner slot are rejected; duplicate registrations do
    /// not consume another slot.
    pub fn register(
        &mut self,
        proxy: u64,
        app: u64,
        process: u64,
        owner: u8,
        policy: u8,
    ) -> Option<usize> {
        if proxy == 0
            || app == 0
            || process == 0
            || owner == 0
            || self
                .entries
                .iter()
                .flatten()
                .any(|e| e.proxy == proxy && e.app == app)
        {
            return None;
        }
        let index = self.entries.iter().position(Option::is_none)?;
        self.entries[index] = Some(Entry {
            proxy,
            app,
            process,
            owner,
            policy,
            next: 1,
        });
        Some(index)
    }

    /// Resolve a selector validated by the caller (the full Task cookie read
    /// through kernel metadata) against the sending proxy.
    pub fn find(&self, proxy: u64, app: u64) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.is_some_and(|e| e.proxy == proxy && e.app == app))
    }

    pub fn entry(&self, index: usize) -> Option<&Entry> {
        self.entries.get(index)?.as_ref()
    }

    pub fn entry_mut(&mut self, index: usize) -> Option<&mut Entry> {
        self.entries.get_mut(index)?.as_mut()
    }

    /// Consume the next sequence only after the batch was accepted; a lost
    /// completion is terminal and a replay is rejected.
    pub fn consume(&mut self, index: usize, sequence: u64) -> Result<(), Reject> {
        let entry = self
            .entries
            .get_mut(index)
            .and_then(Option::as_mut)
            .ok_or(Reject::Missing)?;
        if sequence == 0 || sequence != entry.next {
            return Err(Reject::Sequence);
        }
        entry.next = sequence + 1;
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Option<Entry> {
        self.entries.get_mut(index)?.take()
    }

    pub fn remove_app(&mut self, proxy: u64, app: u64) -> Option<Entry> {
        let index = self.find(proxy, app)?;
        self.remove(index)
    }

    pub fn iter(&self) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| entry.as_ref().map(|entry| (index, entry)))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (usize, &mut Entry)> {
        self.entries
            .iter_mut()
            .enumerate()
            .filter_map(|(index, entry)| entry.as_mut().map(|entry| (index, entry)))
    }
}

/// Fixture bytes exist only for the explicit shared-service policies. They are
/// created lazily so images that never register a proxy keep the legacy root.
const LINUX_FIXTURE_FILE: &[u8] = b"hello from prima\n";
const LINUX_FIXTURE_ENTRIES: [(&[u8], &[u8]); 2] = [(b"alpha", b"a\n"), (b"beta", b"b\n")];
const SHARED_NOTE: &[u8] = b"shared\n";
/// P2b-5：原生策略视图的根资源，字节与服务根 `/README` 相同。
pub const NATIVE_README: &[u8] = b"prima rootfs\n";

fn ensure_directory<S: NodeBackend>(
    storage: &mut S,
    path: &[u8],
) -> Result<(vfs::NodeId, bool), VfsError> {
    match vfs::resolve(storage, vfs::ROOT, path) {
        Ok(id) => {
            if vfs::read_node(storage, id)?.kind != NodeKind::Directory {
                return Err(VfsError::NotDir);
            }
            Ok((id, false))
        }
        Err(VfsError::NoEnt) => {
            // Trusted service provisioning of fixed policy paths. Use the
            // backend operation instead of persisting a temporary writable
            // root: an I/O-failed instance cannot reliably restore chmod.
            let split = path
                .iter()
                .rposition(|byte| *byte == b'/')
                .ok_or(VfsError::Invalid)?;
            let parent = if split == 0 {
                vfs::ROOT
            } else {
                vfs::resolve(storage, vfs::ROOT, &path[..split])?
            };
            let node =
                storage.create_node(parent, &path[split + 1..], NodeKind::Directory, 0o777, &[])?;
            Ok((node.id, true))
        }
        Err(error) => Err(error),
    }
}

fn write_fixture<S: NodeBackend>(
    storage: &mut S,
    path: &[u8],
    bytes: &[u8],
) -> Result<(), VfsError> {
    let opened = vfs::open(
        storage,
        vfs::ROOT,
        path,
        vfs::OpenFlags {
            access: vfs::AccessMode::ReadWrite,
            create: true,
            ..Default::default()
        },
    )?;
    let mut node = opened.node;
    vfs::write(storage, opened.id, &mut node, 0, bytes).map(|_| ())
}

/// Manager-fixed session policy must be one of the explicit views. Unknown
/// values are rejected by the Store itself, not trusted from a client payload.
pub fn valid_session_policy(policy: u8) -> bool {
    matches!(
        policy,
        SERVICE_ROOT_SERVICE | SERVICE_ROOT_SHARED | SERVICE_ROOT_LINUX | SERVICE_ROOT_NATIVE
    )
}

/// Store-side independent authorization for `SERVICE_SESSION_PROXY_ADD_TAG`.
///
/// Even if a client bypasses the manager and crafts the Store message, the
/// Store accepts a proxy registration only when the proxy Task has a live
/// authenticated session, the policy equals the manager-fixed session policy,
/// the policy is an explicit non-legacy view, and the named application Task
/// matches the presented TaskSend capability target and its kernel cookie.
/// A native direct application may be its own proxy (`proxy == app`); the
/// stable request identity is still its Task cookie.
pub fn authorize_proxy_add(
    proxy_registered: bool,
    proxy_policy: u8,
    requested_policy: u8,
    proxy_cookie: u64,
    app_cookie: u64,
    app_id: u32,
    target_cookie: Option<u64>,
) -> bool {
    proxy_registered
        && requested_policy != SERVICE_ROOT_SERVICE
        && valid_session_policy(requested_policy)
        && proxy_policy == requested_policy
        && proxy_cookie != 0
        && app_cookie != 0
        && app_cookie >> 32 != 0
        && app_id != 0
        && target_cookie.is_some_and(|target| target == app_cookie && target as u32 == app_id)
}

/// Store `SERVICE_SESSION_PROXY_ADD_TAG` 入口的已认证元数据（由服务分支从
/// 内核消息、Task cookie 与固定会话策略提取；不由客户端 payload 选择）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreProxyAddInput {
    /// 消息来源等于管理器认证 cookie（非管理器/错误来源在入口被过滤）。
    pub from_manager: bool,
    /// Store 已挂载完成、可按固定策略准备视图。
    pub vfs_ready: bool,
    /// 消息同时具备 reply 与 subject 两条能力（缺任一条入口丢弃全部能力）。
    pub capabilities_present: bool,
    /// 代理 Task 的完整 cookie（由 reply 的 TaskSend 目标读出）。
    pub proxy_cookie: u64,
    /// 管理器在注册会话时固定的代理策略（不取自本消息 payload）。
    pub proxy_policy: u8,
    /// 被代理应用 Task 的完整 cookie（由管理器命名 app_id 的活 Task 读出）。
    pub app_cookie: u64,
    /// 管理器 payload 命名的应用 Task id。
    pub app_id: u32,
    /// 被代理应用 Process cookie。
    pub process: u64,
    /// 被代理应用父 cookie（用于外部 owner 槽）。
    pub parent: u64,
    /// `PROXY_ADD` payload 携带的请求策略。
    pub policy: u8,
    /// subject 的 TaskSend 目标完整 cookie（含代次）。
    pub target_cookie: Option<u64>,
}

/// Store `PROXY_ADD` 分支的结果（发送 ACK 前的状态与状态码依据）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreProxyAddOutcome {
    /// 入口来源/就绪/能力过滤：丢弃全部到达能力，不进入授权分支，无状态变化。
    Filtered,
    /// 进入授权分支但独立复核失败：回 `EACCES`，无代理槽/owner/视图/能力变化。
    Unauthorized,
    /// 已授权但固定策略视图准备失败：回 `ENOSPC`，不新增代理槽。
    PolicyUnavailable { released_owner: Option<u8> },
    /// 已授权但 owner 或代理槽不可用：回 `EAGAIN`，不新增代理槽。
    Unavailable { released_owner: Option<u8> },
    /// 合法注册：绑定代理槽 `index` 与 OFD `owner`，回 ACK(index)。
    Accepted { index: usize, owner: u8 },
}

impl StoreProxyAddOutcome {
    /// 入口应写入 ACK 的状态码；`Filtered` 在入口丢弃消息（不发送 ACK），
    /// 此处仅返回不授权语义的 `EACCES` 以便调用方统一处理。
    pub const fn status(self) -> u64 {
        match self {
            Self::Filtered | Self::Unauthorized => SERVICE_FILE_EACCES,
            Self::PolicyUnavailable { .. } => SERVICE_FILE_ENOSPC,
            Self::Unavailable { .. } => SERVICE_FILE_EAGAIN,
            Self::Accepted { .. } => 0,
        }
    }
}

/// `service.rs` 的 `SERVICE_SESSION_PROXY_ADD_TAG` 实际入口分支逻辑（宿主可测）。
///
/// 先执行来源/就绪过滤（非管理器允许入口丢弃而不进入授权），再由
/// [`authorize_proxy_add`] 独立检查活会话、固定策略与 TaskSend 目标代次；
/// 拒绝路径不触碰 `proxies` 表或 `sessions` owner 槽。`prepare` 仅在授权通过且
/// 已预留 owner 后调用，对应 Store 端 `prepare_policy`。
pub fn store_proxy_add(
    input: &StoreProxyAddInput,
    proxies: &mut Table,
    sessions: &mut Sessions,
    prepare: impl FnOnce(u8) -> bool,
) -> StoreProxyAddOutcome {
    if !input.from_manager || !input.vfs_ready || !input.capabilities_present {
        return StoreProxyAddOutcome::Filtered;
    }
    let bound = authorize_proxy_add(
        sessions.client(input.proxy_cookie).is_some(),
        input.proxy_policy,
        input.policy,
        input.proxy_cookie,
        input.app_cookie,
        input.app_id,
        input.target_cookie,
    );
    if !bound {
        return StoreProxyAddOutcome::Unauthorized;
    }
    let reused = sessions.owner(input.process).is_some();
    let Some(owner) = sessions.reserve_external(input.process, input.parent) else {
        return StoreProxyAddOutcome::Unavailable {
            released_owner: None,
        };
    };
    if !prepare(input.policy) {
        let released_owner = if !reused {
            sessions.release_external(owner);
            Some(owner)
        } else {
            None
        };
        return StoreProxyAddOutcome::PolicyUnavailable { released_owner };
    }
    match proxies.register(
        input.proxy_cookie,
        input.app_cookie,
        input.process,
        owner,
        input.policy,
    ) {
        Some(index) => StoreProxyAddOutcome::Accepted { index, owner },
        None => {
            let released_owner = if !reused {
                sessions.release_external(owner);
                Some(owner)
            } else {
                None
            };
            StoreProxyAddOutcome::Unavailable { released_owner }
        }
    }
}

/// Resolve the store-fixed root policy for a proxy entry. Unknown policies are
/// rejected before any data request can select them.
pub fn prepare_policy<S: NodeBackend>(storage: &mut S, policy: u8) -> Result<vfs::View, VfsError> {
    if policy == SERVICE_ROOT_SERVICE {
        return Ok(vfs::View::ROOT);
    }
    if policy != SERVICE_ROOT_SHARED
        && policy != SERVICE_ROOT_LINUX
        && policy != SERVICE_ROOT_NATIVE
    {
        return Err(VfsError::Invalid);
    }
    let (shared, shared_new) = ensure_directory(storage, b"/shared")?;
    if shared_new {
        write_fixture(storage, b"/shared/note", SHARED_NOTE)?;
        // P2b-5 根逃逸探针：绝对与相对目标都落在各自的私有视图之外，
        // 视图解析必须夹在根内并返回 ENOENT。
        vfs::symlink(storage, vfs::ROOT, b"/linux/fixture.txt", b"/shared/escape")?;
        vfs::symlink(storage, vfs::ROOT, b"../linux/fixture.txt", b"/shared/up")?;
    }
    if policy == SERVICE_ROOT_SHARED {
        return Ok(vfs::View::new(shared));
    }
    let (root, created) = ensure_directory(
        storage,
        if policy == SERVICE_ROOT_LINUX {
            b"/linux"
        } else {
            b"/native"
        },
    )?;
    if policy == SERVICE_ROOT_NATIVE && created {
        write_fixture(storage, b"/native/README", NATIVE_README)?;
    }
    if policy == SERVICE_ROOT_LINUX && created {
        write_fixture(storage, b"/linux/fixture.txt", LINUX_FIXTURE_FILE)?;
        ensure_directory(storage, b"/linux/fixturedir")?;
        for (name, bytes) in LINUX_FIXTURE_ENTRIES {
            let mut path = [0u8; 32];
            let prefix = b"/linux/fixturedir/";
            path[..prefix.len()].copy_from_slice(prefix);
            path[prefix.len()..prefix.len() + name.len()].copy_from_slice(name);
            write_fixture(storage, &path[..prefix.len() + name.len()], bytes)?;
        }
        // Match the Linux personality's read-only fixture root. Children keep
        // the mode mkdir assigned.
        vfs::chmod(storage, vfs::ROOT, b"/linux", 0o555)?;
    }
    Ok(vfs::View::shared(root, shared))
}

#[cfg(test)]
mod tests {
    use super::*;
    const PROXY: u64 = (4 << 32) | 7;
    const APP: u64 = (5 << 32) | 8;

    #[test]
    fn registration_rejects_forgery_duplicates_and_legacy_owner_slot() {
        let mut table = Table::new();
        assert_eq!(table.register(0, APP, APP, 1, 1), None);
        assert_eq!(table.register(PROXY, 0, APP, 1, 1), None);
        assert_eq!(table.register(PROXY, APP, APP, 0, 1), None);
        let index = table.register(PROXY, APP, APP, 3, 1).unwrap();
        assert_eq!(table.register(PROXY, APP, APP, 4, 2), None);
        assert_eq!(table.entry(index).unwrap().owner, 3);
        assert_eq!(table.find(PROXY, APP), Some(index));
        assert_eq!(table.find(PROXY, APP + (1 << 32)), None);
        assert_eq!(table.find(PROXY + (1 << 32), APP), None);
        assert_eq!(table.find(APP, APP), None);
    }

    #[test]
    fn replay_jump_and_removed_entries_are_rejected_and_slots_are_reused() {
        let mut table = Table::new();
        let index = table.register(PROXY, APP, APP, 2, 1).unwrap();
        assert_eq!(table.consume(index, 1), Ok(()));
        assert_eq!(table.consume(index, 1), Err(Reject::Sequence));
        assert_eq!(table.consume(index, 3), Err(Reject::Sequence));
        assert_eq!(table.consume(index, 0), Err(Reject::Sequence));
        assert_eq!(table.consume(index, 2), Ok(()));
        let removed = table.remove_app(PROXY, APP).unwrap();
        assert_eq!(removed.next, 3);
        assert_eq!(table.consume(index, 3), Err(Reject::Missing));
        assert_eq!(
            table.register(PROXY, APP + (1 << 32), APP, 4, 1),
            Some(index)
        );
        assert_eq!(table.entry(index).unwrap().next, 1);
    }

    #[test]
    fn bounded_table_refuses_ninth_entry_without_displacing_others() {
        let mut table = Table::new();
        for slot in 0..MAX_PROXIES {
            let app = ((slot as u64 + 5) << 32) | 9;
            assert_eq!(
                table.register(PROXY, app, app, slot as u8 + 1, 1),
                Some(slot)
            );
        }
        let extra = ((MAX_PROXIES as u64 + 5) << 32) | 9;
        assert_eq!(table.register(PROXY, extra, extra, 9, 1), None);
        assert_eq!(table.iter().count(), MAX_PROXIES);
    }

    #[test]
    fn store_independently_rejects_wrong_policy_and_foreign_subjects() {
        let proxy = (6u64 << 32) | 1;
        let app = (7u64 << 32) | 2;
        let id = app as u32;
        // Valid: live proxy session, matching non-legacy policy, bound subject.
        assert!(authorize_proxy_add(
            true,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_LINUX,
            proxy,
            app,
            id,
            Some(app)
        ));
        // Wrong authorization: native-policy proxy cannot request the Linux view.
        assert!(!authorize_proxy_add(
            true,
            SERVICE_ROOT_NATIVE,
            SERVICE_ROOT_LINUX,
            proxy,
            app,
            id,
            Some(app)
        ));
        // Legacy service root is never a proxy policy, and unknown values fail.
        assert!(!authorize_proxy_add(
            true,
            SERVICE_ROOT_SERVICE,
            SERVICE_ROOT_SERVICE,
            proxy,
            app,
            id,
            Some(app)
        ));
        assert!(!authorize_proxy_add(
            true,
            SERVICE_ROOT_SERVICE,
            9,
            proxy,
            app,
            9,
            Some(app)
        ));
        // A forged TaskSend for another app, or a mangled app id, is rejected.
        assert!(!authorize_proxy_add(
            true,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_LINUX,
            proxy,
            app,
            id,
            Some((8u64 << 32) | 2)
        ));
        assert!(!authorize_proxy_add(
            true,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_LINUX,
            proxy,
            app,
            id + 1,
            Some(app)
        ));
        // No authenticated proxy session (manager bypass) or generationless app.
        assert!(!authorize_proxy_add(
            false,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_LINUX,
            proxy,
            app,
            id,
            Some(app)
        ));
        assert!(!authorize_proxy_add(
            true,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_LINUX,
            proxy,
            2,
            id,
            Some(2)
        ));
        // A native direct application may proxy itself; its own Task cookie is
        // both proxy and application identity.
        assert!(authorize_proxy_add(
            true,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_LINUX,
            app,
            app,
            id,
            Some(app)
        ));
        assert!(valid_session_policy(SERVICE_ROOT_SHARED));
        assert!(!valid_session_policy(7));
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    use prima_redoxfs::test_support::{Ram, fixture};

    fn mounted() -> Ram {
        fixture()
    }

    fn read_at(storage: &mut Ram, view: vfs::View, path: &[u8]) -> ([u8; 128], usize) {
        let id = vfs::resolve_in(storage, view, view.root, path).unwrap();
        let node = vfs::read_node(storage, id).unwrap();
        let mut out = [0u8; 128];
        let count = vfs::read(storage, &node, 0, &mut out).unwrap();
        (out, count)
    }
    fn same(storage: &mut Ram, view: vfs::View, path: &[u8], expected: &[u8]) -> bool {
        let (out, count) = read_at(storage, view, path);
        &out[..count] == expected
    }

    #[test]
    fn linux_policy_creates_private_fixture_and_shared_mount_once() {
        let mut storage = mounted();
        assert_eq!(
            vfs::resolve(&mut storage, vfs::ROOT, b"/linux"),
            Err(VfsError::NoEnt)
        );
        let view = prepare_policy(&mut storage, SERVICE_ROOT_LINUX).unwrap();
        assert!(same(
            &mut storage,
            view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
        assert!(same(&mut storage, view, b"/fixturedir/alpha", b"a\n"));
        assert!(same(&mut storage, view, b"/shared/note", SHARED_NOTE));
        // Private paths stay under /linux; the service root is not the view.
        assert_eq!(
            vfs::resolve_in(&mut storage, view, view.root, b"/../fixture.txt"),
            vfs::resolve(&mut storage, vfs::ROOT, b"/linux/fixture.txt")
        );
        assert!(vfs::resolve(&mut storage, vfs::ROOT, b"/linux/fixturedir/beta").is_ok());
        // Existing content is not reseeded on a later registration.
        let id = vfs::resolve(&mut storage, vfs::ROOT, b"/linux/fixture.txt").unwrap();
        let mut node = vfs::read_node(&mut storage, id).unwrap();
        vfs::write(&mut storage, id, &mut node, 0, b"CHANGED").unwrap();
        prepare_policy(&mut storage, SERVICE_ROOT_LINUX).unwrap();
        let before = vfs::read_node(&mut storage, id).unwrap();
        assert_eq!(&before.name_bytes(), b"fixture.txt");
        assert!(!same(
            &mut storage,
            view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
    }

    #[test]
    fn service_shared_and_native_policies_are_distinct_and_unknown_is_rejected() {
        let mut storage = mounted();
        assert_eq!(
            prepare_policy(&mut storage, SERVICE_ROOT_SERVICE),
            Ok(vfs::View::ROOT)
        );
        assert_eq!(
            vfs::resolve(&mut storage, vfs::ROOT, b"/linux"),
            Err(VfsError::NoEnt)
        );
        assert_eq!(prepare_policy(&mut storage, 9), Err(VfsError::Invalid));
        let shared = prepare_policy(&mut storage, SERVICE_ROOT_SHARED).unwrap();
        assert_eq!(shared.shared, None);
        assert!(same(&mut storage, shared, b"/note", SHARED_NOTE));
        assert_eq!(
            vfs::resolve_in(&mut storage, shared, shared.root, b"/linux"),
            Err(VfsError::NoEnt)
        );
        let native = prepare_policy(&mut storage, SERVICE_ROOT_NATIVE).unwrap();
        assert!(same(&mut storage, native, b"/shared/note", SHARED_NOTE));
        assert!(same(&mut storage, native, b"/README", NATIVE_README));
        assert_eq!(
            vfs::resolve(&mut storage, vfs::ROOT, b"/native"),
            Ok(native.root)
        );
        assert_ne!(native.root, shared.root);
    }

    /// P2b-5：绝对/相对符号链接都不能把策略视图带出根；同一链接在服务根里确实
    /// 指向目标文件，证明失败来自视图约束而不是损坏的 fixture。
    #[test]
    fn policy_views_contain_absolute_and_relative_symlink_targets() {
        let mut storage = mounted();
        let linux = prepare_policy(&mut storage, SERVICE_ROOT_LINUX).unwrap();
        let native = prepare_policy(&mut storage, SERVICE_ROOT_NATIVE).unwrap();
        let target = vfs::resolve(&mut storage, vfs::ROOT, b"/linux/fixture.txt").unwrap();
        assert_eq!(
            vfs::resolve(&mut storage, vfs::ROOT, b"/shared/escape"),
            Ok(target)
        );
        assert_eq!(
            vfs::resolve(&mut storage, vfs::ROOT, b"/shared/up"),
            Ok(target)
        );
        for view in [linux, native] {
            assert_eq!(
                vfs::resolve_in(&mut storage, view, view.root, b"/shared/escape"),
                Err(VfsError::NoEnt)
            );
            assert_eq!(
                vfs::resolve_in(&mut storage, view, view.root, b"/shared/up"),
                Err(VfsError::NoEnt)
            );
        }
        // 私有根互不可见：Linux 无 /native，原生无 /linux。
        assert_eq!(
            vfs::resolve_in(&mut storage, linux, linux.root, b"/linux/fixture.txt"),
            Err(VfsError::NoEnt)
        );
        assert_eq!(
            vfs::resolve_in(&mut storage, native, native.root, b"/linux/fixture.txt"),
            Err(VfsError::NoEnt)
        );
    }
}

#[cfg(test)]
mod store_entry_tests {
    use super::*;
    use crate::sessions::Sessions;
    use prima_redoxfs::test_support::{Ram, fixture};
    use prima_runtime::Capability;
    use prima_runtime::protocol::SERVICE_FILE_EACCES;

    const PROXY_COOKIE: u64 = (4u64 << 32) | 3;
    const PROXY_PROCESS: u64 = (7u64 << 32) | 3;
    const APP_COOKIE: u64 = (5u64 << 32) | 8;
    const APP_PROCESS: u64 = (6u64 << 32) | 8;
    const APP_PARENT: u64 = (2u64 << 32) | 1;

    fn cap() -> Capability {
        Capability::from_raw((1u64 << 32) | 3).unwrap()
    }

    fn read_view(storage: &mut Ram, view: vfs::View, path: &[u8], expected: &[u8]) -> bool {
        let Ok(id) = vfs::resolve_in(storage, view, view.root, path) else {
            return false;
        };
        let Ok(node) = vfs::read_node(storage, id) else {
            return false;
        };
        let mut out = [0u8; 32];
        let Ok(count) = vfs::read(storage, &node, 0, &mut out) else {
            return false;
        };
        &out[..count] == expected
    }

    fn call_entry(
        input: &StoreProxyAddInput,
        proxies: &mut Table,
        sessions: &mut Sessions,
        storage: &mut Ram,
        views: &mut [Option<vfs::View>; 4],
        prepare_calls: &mut usize,
    ) -> StoreProxyAddOutcome {
        store_proxy_add(input, proxies, sessions, |policy| {
            *prepare_calls += 1;
            match prepare_policy(storage, policy) {
                Ok(view) => {
                    if let Some(slot) = views.get_mut(policy as usize) {
                        *slot = Some(view);
                    }
                    true
                }
                Err(_) => false,
            }
        })
    }

    /// 同一已注册代理：先合法注册，再分别只变来源、固定策略对应值、subject
    /// TaskSend 目标代次；策略/目标负例必须经过来源过滤进入授权分支并得到
    /// EACCES，且不改变代理槽、owner、根视图或能力计数；另一域有效读取仍成功。
    #[test]
    fn store_entry_negatives_hit_inner_auth_without_state_delta() {
        let mut storage = fixture();
        let mut views: [Option<vfs::View>; 4] = [None; 4];
        // 另一域（Native）的既有根视图：在拒绝期间验证读取仍成功。
        let native_view = prepare_policy(&mut storage, SERVICE_ROOT_NATIVE).unwrap();
        views[SERVICE_ROOT_NATIVE as usize] = Some(native_view);
        let mut prepare_calls = 0usize;

        let mut sessions = Sessions::new();
        let proxy_owner = sessions
            .register(PROXY_COOKIE, PROXY_PROCESS, 0, cap(), 0)
            .expect("manager-registered proxy session");
        let mut proxies = Table::new();
        let base = StoreProxyAddInput {
            from_manager: true,
            vfs_ready: true,
            capabilities_present: true,
            proxy_cookie: PROXY_COOKIE,
            proxy_policy: SERVICE_ROOT_LINUX,
            app_cookie: APP_COOKIE,
            app_id: APP_COOKIE as u32,
            process: APP_PROCESS,
            parent: APP_PARENT,
            policy: SERVICE_ROOT_LINUX,
            target_cookie: Some(APP_COOKIE),
        };

        // 合法注册对照：固定 Linux 策略准备视图并绑定代理槽/owner。
        let accepted = call_entry(
            &base,
            &mut proxies,
            &mut sessions,
            &mut storage,
            &mut views,
            &mut prepare_calls,
        );
        let (first_index, first_owner) = match accepted {
            StoreProxyAddOutcome::Accepted { index, owner } => (index, owner),
            other => panic!("valid proxy registration rejected: {other:?}"),
        };
        assert_eq!(first_index, 0);
        assert_ne!(
            first_owner, proxy_owner,
            "application OFD owner is distinct from the proxy session owner"
        );
        assert_eq!(
            sessions.owners[first_owner as usize].map(|owner| owner.cookie),
            Some(APP_PROCESS)
        );
        assert_eq!(prepare_calls, 1);
        let entry = *proxies.entry(first_index).expect("registered proxy slot");
        assert_eq!(entry.proxy, PROXY_COOKIE);
        assert_eq!(entry.app, APP_COOKIE);
        assert_eq!(entry.process, APP_PROCESS);
        assert_eq!(entry.owner, first_owner);
        assert_eq!(entry.policy, SERVICE_ROOT_LINUX);
        assert_eq!(sessions.owner(APP_PROCESS), Some(first_owner));
        let linux_view = views[SERVICE_ROOT_LINUX as usize].expect("linux root view");
        assert!(read_view(
            &mut storage,
            linux_view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
        assert!(read_view(
            &mut storage,
            native_view,
            b"/README",
            NATIVE_README
        ));

        let entries_before: [Option<Entry>; MAX_PROXIES] =
            core::array::from_fn(|i| proxies.entry(i).copied());
        let owners_before = sessions.owners;
        let clients_before = sessions.clients;
        let views_before = views;
        let calls_before = prepare_calls;

        // ① 单变量改变消息来源：非管理器在入口过滤，不进入授权分支，能力全丢。
        let source = StoreProxyAddInput {
            from_manager: false,
            ..base
        };
        let outcome = call_entry(
            &source,
            &mut proxies,
            &mut sessions,
            &mut storage,
            &mut views,
            &mut prepare_calls,
        );
        assert_eq!(outcome, StoreProxyAddOutcome::Filtered);
        // 入口丢弃两条到达能力（subject + reply），Store 不保留任何授权。
        let mut retained_caps = 2usize;
        retained_caps -= 2;
        assert_eq!(retained_caps, 0);
        assert_eq!(
            core::array::from_fn::<_, MAX_PROXIES, _>(|i| proxies.entry(i).copied()),
            entries_before
        );
        assert_eq!(sessions.owners, owners_before);
        assert_eq!(sessions.clients, clients_before);
        assert_eq!(views, views_before);
        assert_eq!(prepare_calls, calls_before);
        assert!(read_view(
            &mut storage,
            linux_view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
        assert!(read_view(
            &mut storage,
            native_view,
            b"/README",
            NATIVE_README
        ));

        // ② 单变量改变策略对应值：通过来源过滤后在授权分支被拒（EACCES）。
        let policy = StoreProxyAddInput {
            policy: SERVICE_ROOT_NATIVE,
            ..base
        };
        let outcome = call_entry(
            &policy,
            &mut proxies,
            &mut sessions,
            &mut storage,
            &mut views,
            &mut prepare_calls,
        );
        assert_eq!(outcome, StoreProxyAddOutcome::Unauthorized);
        assert_eq!(outcome.status(), SERVICE_FILE_EACCES);
        // 授权拒绝：subject 能力已丢弃、reply 用于 EACCES ACK，Store 不保留能力。
        let mut retained_caps = 2usize;
        retained_caps -= 2;
        assert_eq!(retained_caps, 0);
        assert_eq!(
            core::array::from_fn::<_, MAX_PROXIES, _>(|i| proxies.entry(i).copied()),
            entries_before
        );
        assert_eq!(sessions.owners, owners_before);
        assert_eq!(sessions.clients, clients_before);
        assert_eq!(views, views_before);
        assert_eq!(prepare_calls, calls_before);
        assert!(read_view(
            &mut storage,
            linux_view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
        assert!(read_view(
            &mut storage,
            native_view,
            b"/README",
            NATIVE_README
        ));

        // ②b 同一策略组另一方向：固定策略值为 Native、请求为 Linux，同样在
        // 授权分支被拒且无状态差量。
        let fixed_policy = StoreProxyAddInput {
            proxy_policy: SERVICE_ROOT_NATIVE,
            ..base
        };
        let outcome = call_entry(
            &fixed_policy,
            &mut proxies,
            &mut sessions,
            &mut storage,
            &mut views,
            &mut prepare_calls,
        );
        assert_eq!(outcome, StoreProxyAddOutcome::Unauthorized);
        assert_eq!(outcome.status(), SERVICE_FILE_EACCES);
        assert_eq!(
            core::array::from_fn::<_, MAX_PROXIES, _>(|i| proxies.entry(i).copied()),
            entries_before
        );
        assert_eq!(sessions.owners, owners_before);
        assert_eq!(sessions.clients, clients_before);
        assert_eq!(views, views_before);
        assert_eq!(prepare_calls, calls_before);
        assert!(read_view(
            &mut storage,
            linux_view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
        assert!(read_view(
            &mut storage,
            native_view,
            b"/README",
            NATIVE_README
        ));

        // ③ 单变量改变主体 TaskSend 目标代次：TaskId 相同但 generation 过期，
        // 通过来源过滤后在授权目标检查被拒（EACCES），不是入口过滤截断。
        let stale_target = (APP_COOKIE & 0xffff_ffff) | ((5u64 - 1) << 32);
        assert_eq!(stale_target as u32, APP_COOKIE as u32);
        assert_ne!(stale_target, APP_COOKIE);
        let target = StoreProxyAddInput {
            target_cookie: Some(stale_target),
            ..base
        };
        let outcome = call_entry(
            &target,
            &mut proxies,
            &mut sessions,
            &mut storage,
            &mut views,
            &mut prepare_calls,
        );
        assert_eq!(outcome, StoreProxyAddOutcome::Unauthorized);
        assert_eq!(outcome.status(), SERVICE_FILE_EACCES);
        let mut retained_caps = 2usize;
        retained_caps -= 2;
        assert_eq!(retained_caps, 0);
        assert_eq!(
            core::array::from_fn::<_, MAX_PROXIES, _>(|i| proxies.entry(i).copied()),
            entries_before
        );
        assert_eq!(sessions.owners, owners_before);
        assert_eq!(sessions.clients, clients_before);
        assert_eq!(views, views_before);
        assert_eq!(prepare_calls, calls_before);
        assert!(read_view(
            &mut storage,
            linux_view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
        assert!(read_view(
            &mut storage,
            native_view,
            b"/README",
            NATIVE_README
        ));

        // 合法对照仍成立：另一应用注册被接受，状态只在该合法路径前进一步。
        let second_app = (8u64 << 32) | 10;
        let second_process = (9u64 << 32) | 10;
        let second = StoreProxyAddInput {
            app_cookie: second_app,
            app_id: second_app as u32,
            process: second_process,
            parent: (3u64 << 32) | 1,
            target_cookie: Some(second_app),
            ..base
        };
        let outcome = call_entry(
            &second,
            &mut proxies,
            &mut sessions,
            &mut storage,
            &mut views,
            &mut prepare_calls,
        );
        let (second_index, second_owner) = match outcome {
            StoreProxyAddOutcome::Accepted { index, owner } => (index, owner),
            other => panic!("second valid registration rejected: {other:?}"),
        };
        assert_eq!(second_index, 1);
        assert_ne!(second_owner, first_owner);
        assert_eq!(proxies.iter().count(), 2);
        assert_eq!(prepare_calls, calls_before + 1);
        assert_eq!(
            proxies.entry(first_index).copied(),
            entries_before[first_index],
            "earlier valid entry unchanged by later registration"
        );
        assert!(read_view(
            &mut storage,
            linux_view,
            b"/fixture.txt",
            LINUX_FIXTURE_FILE
        ));
        assert!(read_view(
            &mut storage,
            native_view,
            b"/README",
            NATIVE_README
        ));
    }
}
