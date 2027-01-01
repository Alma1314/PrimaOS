//! SPEC-106（S4-D3）：三个**基础服务端点**（日志 / Namespace / 基础存储）的共用骨架。
//!
//! 三者是**各自独立的二进制**（`prima-log`/`prima-ns`/`prima-store`），仅 `NAME`/`KIND`/
//! `MARKER` 三个编译期参数相异——经 `#[path] mod service` 复用本骨架，避免三份近似副本。
//! 每个服务由 ring3 [`prima-servicemgr`](../../servicemgr.rs) 按服务表建立（入口由管理器自解
//! ELF 头得到），启动时向管理器自报：注册名 + 自管理凭据（供管理器回送路由）、以及**编译进自身
//! 二进制**的 40 位存在标记（证明三个服务各由不同程序运行）。
//!
//! 收到管理器的**请求**（[`SERVICE_SERVE_TAG`]）后，各服务按 `op` 语义处理：`ADVANCE` 把 `arg`
//! 并入**自身内部状态**，`QUERY` 只读回当前状态。应答带 `kind`（相异 ⇒ 路由到了正确的服务），
//! 且携带的是**状态**而非入参的回显——纯回声端点无法通过定序「推进/推进/查询」的判决。
//!
//! 服务的最小权限：初始持两条 cap——服务管理器从自身派生的 `TaskSend`（`initial_cap0`，指向
//! 管理器）与非零角色令牌（`initial_cap1`，由代码段派生）。**SPEC-111**：三个服务里只有 Namespace
//! 服务另经 [`SERVICE_NS_CAP_TAG`] 收到一份 `NsResolve` 只读 Namespace 副本（管理器从自身父
//! Namespace 派生，最小权限），据此代理 `SYS_NS_RESOLVE`；其余两个服务始终无 Namespace 权限。
//!
//! **SPEC-112（S4-D3 收口）**：日志/存储服务各自经 [`SERVICE_SEG_TAG`] 收到管理器 `SYS_MEMSEG_CREATE`
//! 铸出、运行期移交的**持久化 MemorySegment**，映射进自身根后据此**落日志/落数据**——`ADVANCE`
//! 把状态写进段、`QUERY` 从段读回（数据路径真正经过内核管理的内存）。Namespace 服务不持段。
//!
//! Store opens an explicit host-built RedoxFS volume in private mappings.
//! The control segment retains state, staging and WAL. File/directory
//! 句柄、路径解析、`O_CREAT`/`O_TRUNC`/`O_APPEND`/`O_EXCL`/`O_DIRECTORY` 与目录字节流都在本
//! 服务内完成；管理器只做授权与路由，内核不解析文件树。

use prima_runtime::protocol::{
    SERVICE_ROOT_SERVICE, SERVICE_SESSION_ACK_INDEX_SHIFT, SERVICE_SESSION_ACK_TAG,
    SERVICE_SESSION_ADD_TAG, SERVICE_SESSION_CLOSE_TAG, SERVICE_SESSION_FORK_ACK_TAG,
    SERVICE_SESSION_POLICY_MASK, SERVICE_SESSION_POLICY_SHIFT, SERVICE_SESSION_PREPARED_FLAG,
    SERVICE_SESSION_PROXY_ADD_TAG, SERVICE_SESSION_PROXY_CLOSE_TAG,
    SERVICE_SESSION_PROXY_SELECT_TAG, SERVICE_SESSION_PUBLISH_TAG, SERVICE_SESSION_RELEASE_TAG,
    SERVICE_SESSION_RESERVE_TAG,
};
use prima_user::proxy::{self, Table as ProxyTable};
use prima_user::sessions::{MAX_CLIENTS, Sessions};
use prima_user::staging::{
    LinkTarget, OpenStaging, PairStaging, SESSION_WIRE_BYTES, STAGED_CHMOD, STAGED_MKDIR,
    STAGED_RMDIR, STAGED_UNLINK, decode_session, encode_session,
};

use prima_runtime::{
    Capability, Rights, Runtime, SyscallTransport, TaskId,
    async_batch::{self, Cancel, Claim, CloseError, PublishError, Session},
    bulk,
    protocol::{
        SERVICE_BEHAVIOR_LOG, SERVICE_BEHAVIOR_NS, SERVICE_BEHAVIOR_STORE, SERVICE_DATA_VA,
        SERVICE_FILE_ARG_MASK, SERVICE_FILE_CHUNK, SERVICE_FILE_EACCES, SERVICE_FILE_EAGAIN,
        SERVICE_FILE_EALREADY, SERVICE_FILE_EBADF, SERVICE_FILE_EBUSY, SERVICE_FILE_ECANCELED,
        SERVICE_FILE_EEXIST, SERVICE_FILE_EFAULT, SERVICE_FILE_EINVAL, SERVICE_FILE_ELOOP,
        SERVICE_FILE_EMFILE, SERVICE_FILE_ENOENT, SERVICE_FILE_ENOSPC, SERVICE_FILE_ENOSYS,
        SERVICE_FILE_ENOTDIR, SERVICE_FILE_EOVERFLOW, SERVICE_FILE_ESTALE, SERVICE_FILE_FD_SHIFT,
        SERVICE_FILE_HANDLES, SERVICE_FILE_OP_CLOSE, SERVICE_FILE_OP_LSEEK, SERVICE_FILE_OP_OPEN,
        SERVICE_FILE_OP_READ, SERVICE_FILE_OP_READ_AT, SERVICE_FILE_OP_RESIZE,
        SERVICE_FILE_OP_SHIFT, SERVICE_FILE_OP_STAT, SERVICE_FILE_OP_WRITE,
        SERVICE_FILE_OP_WRITE_AT, SERVICE_FILE_REQUEST_TAG, SERVICE_FILE_SEEK_OFFSET_MASK,
        SERVICE_FILE_SEEK_WHENCE_SHIFT, SERVICE_FILE_WRITE_COUNT_SHIFT, SERVICE_MARKER_MASK,
        SERVICE_NAME_MASK, SERVICE_NS_CAP_TAG, SERVICE_SEG_TAG, SERVICE_SERVE_OP_ADVANCE,
        SERVICE_SERVE_OP_RESOLVE, SERVICE_SERVE_OP_SHIFT, SERVICE_SERVE_TAG,
        SERVICE_VFS_ACCESS_SHIFT, SERVICE_VFS_CHMOD_MODE_MASK, SERVICE_VFS_CHMOD_MODE_SHIFT,
        SERVICE_VFS_CHMOD_TAG, SERVICE_VFS_COMMIT_TAG, SERVICE_VFS_FIRST_BYTES_MASK,
        SERVICE_VFS_FLAG_APPEND, SERVICE_VFS_FLAG_CREATE, SERVICE_VFS_FLAG_DIRECTORY,
        SERVICE_VFS_FLAG_EXCLUSIVE, SERVICE_VFS_FLAG_STAT, SERVICE_VFS_FLAG_TRUNC,
        SERVICE_VFS_FLAGS_MASK, SERVICE_VFS_FLAGS_SHIFT, SERVICE_VFS_LINK_CHUNK,
        SERVICE_VFS_LINK_OFFSET_SHIFT, SERVICE_VFS_LINK_READ_TAG, SERVICE_VFS_LINK_REPLY_TAG,
        SERVICE_VFS_MUTATE_OP_MASK, SERVICE_VFS_MUTATE_OP_SHIFT, SERVICE_VFS_MUTATE_TAG,
        SERVICE_VFS_OPEN_TAG, SERVICE_VFS_PAIR_COMMIT_TAG, SERVICE_VFS_PAIR_OP_MASK,
        SERVICE_VFS_PAIR_OP_READLINK, SERVICE_VFS_PAIR_OP_RENAME, SERVICE_VFS_PAIR_OP_SHIFT,
        SERVICE_VFS_PAIR_OP_SYMLINK, SERVICE_VFS_PAIR_SLOT_SHIFT, SERVICE_VFS_PAIR_TAG,
        SERVICE_VFS_PATH_BYTES_MASK, SERVICE_VFS_PATH_LEN_SHIFT, SERVICE_VFS_PATH_MAX,
        SERVICE_VFS_PATH_OFFSET_SHIFT, SERVICE_VFS_PATH_TAG, SERVICE_VFS_START_SHIFT,
        SERVICE_VFS_STATUS_CLIENT_SHIFT, SERVICE_VFS_STATUS_COUNT_MASK, SERVICE_VFS_STATUS_TAG,
        SERVICE_WAKE_TAG, pack_file_reply, pack_service_marker, pack_service_reply,
        pack_vfs_pair_reply, try_pack_vfs_node,
    },
    vfs::{self, AccessMode, HandleId, NodeKind, OpenFiles, OpenFlags, SeekFrom},
};

/// SPEC-111：Namespace 服务代理解析的编译期路径（内核根 Namespace 里由 `init` 绑定，供
/// `SYS_NS_RESOLVE` 命中）。
const SERVICE_RESOLVE_PATH: &str = "svc";
/// SPEC-111：`SYS_NS_RESOLVE` **请求**的权限（`SegMapR`）——须是父项 `svc` 所绑 Capability
/// 权限的子集（`init` 绑定时用 `{Derive, SegMapR}`）；请求超出父项会得 `MissingRight`。
const NS_RESOLVE_REQUESTED: Rights = Rights::from_bits(1 << 1);
/// SPEC-111：代理不可用/失败时的哨兵（高位置 1，与任何合法 Capability 句柄不相交）。
const NS_RESOLVE_FAILED: u64 = u64::MAX;

/// 端点/服务自报的消息 tag（高 16 位；与 `prima-runtime::protocol`/内核/`beta.rs` 同款）。
const SERVICE_ID_TAG: u64 = 0x5EC1_0000_0000_0000;
/// 派生 `TaskSend` 用（服务→管理器）。
const TASK_SEND_RIGHTS: Rights = Rights::from_bits(1 << 5);
/// SPEC-112：持久化段的映射权（`SegMapR|SegMapW`）——服务把移交来的段映射进自身根后读写状态。
const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
/// 引导任务（init）的 task id。对端是它时**不**发无 cap 唤醒。
const BOOTSTRAP_TASK: u32 = 1;
/// Store 持久段页数：1 页状态 + 会话 staging + 切换控制块 + 两个 WAL 槽。
const SERVICE_STORE_PAGES: u64 = 26;
/// DG-5-4e：持久卷由 3 个 128 页 Segment 连续映射（每段低于 MAX_SEGMENT_FRAMES）。
/// 仅 `store-restart` 且非 `disk-store` 构建启用；默认镜像保持进程私有卷。
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
const SERVICE_VOLUME_CHUNK_PAGES: u64 = 128;
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
const SERVICE_VOLUME_CHUNKS: usize = 3;
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
const SERVICE_VOLUME_PAGES: usize = (SERVICE_VOLUME_CHUNK_PAGES as usize) * SERVICE_VOLUME_CHUNKS;
/// 持久卷三个连续块的固定 VA，避开端点/数据/bulk/场景栈区域。
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
const SERVICE_VOLUME_VA: u64 = 0x0000_0B00_0100_0000;
/// Store 会话 staging 起点（`MAX_CLIENTS × SESSION_WIRE_BYTES` 从这里开始）。
const SERVICE_STAGING_BASE: u64 = 4096;
/// PWSW 段切换控制块起点：staging 之后的 896 B 对齐空洞首个 32 B（两个银行）。
const SERVICE_SWITCH_OFFSET: u64 =
    SERVICE_STAGING_BASE + prima_user::sessions::MAX_CLIENTS as u64 * SESSION_WIRE_BYTES as u64;
/// WAL 区起点：控制块之后对齐到 24576。
const SERVICE_WAL_OFFSET: u64 = 24576;
/// 单个 WAL 槽容量：10 页。两个槽在 20 页 WAL 区内轮换。
const SERVICE_WAL_SLOT_BYTES: usize = 10 * 4096;
/// WAL 槽数（压实写入非活动槽后原子切换）。
const SERVICE_WAL_SLOTS: usize = 2;
/// 一个 bulk 批 Admit+Effect+Result 的保守预留；接近满时先压实再受理。
const SERVICE_WAL_BATCH_RESERVE: usize = 2
    * (prima_runtime::recovery::RECORD_HEADER_BYTES + prima_runtime::recovery::MAX_PAYLOAD_BYTES)
    + 128;
// staging、控制块与 WAL 互不重叠，且全部落在 26 页段内。
const _: () = assert!(
    SERVICE_SWITCH_OFFSET + prima_runtime::recovery::SWITCH_BYTES as u64 <= SERVICE_WAL_OFFSET
);
const _: () = assert!(
    SERVICE_WAL_OFFSET + SERVICE_WAL_SLOTS as u64 * SERVICE_WAL_SLOT_BYTES as u64
        <= SERVICE_STORE_PAGES * 4096
);
/// 状态页偏移 16 之后的持久卷头：magic u32 | 最近 VFS 实例代次 u32。
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
const SERVICE_VOLUME_MAGIC: u32 = 0x5652_5031;
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
const SERVICE_VOLUME_EPOCH_OFFSET: u64 = 16;
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
const _: () = assert!(SERVICE_VOLUME_PAGES * 4096 == prima_redoxfs::memory::VOLUME_BYTES);
/// M8：文件/目录服务端句柄的编号起点。
const SERVICE_FILE_FIRST_FD: u64 = 3;

#[cfg(not(feature = "disk-store"))]
#[cfg(not(feature = "store-restart"))]
type StoreDisk = prima_redoxfs::memory::CompactDisk;
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
type StoreDisk = prima_redoxfs::memory::MemoryDisk<&'static mut [u8]>;
#[cfg(feature = "disk-store")]
type StoreDisk = prima_redoxfs::remote::RemoteDisk;
type Backend = prima_redoxfs::RedoxBackend<StoreDisk>;
static BACKEND: spinning_top::Spinlock<Option<Backend>> = spinning_top::Spinlock::new(None);
/// DG-5 故障注入（仅 store-restart 验收构建）：下一次恢复批的崩溃点代码；
/// 0 表示未武装。命中后由处理器自毁，模拟对应冻结窗口的组件崩溃。
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
static STORE_CRASH_POINT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
#[cfg(not(feature = "disk-store"))]
static ROOTFS_SEED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rootfs.lz4"));

// Store is single-threaded. A guard covers one complete handler so no request
// can observe half of a path/OFD operation or a simultaneously reopened volume.
fn store_backend() -> spinning_top::MappedSpinlockGuard<'static, Backend> {
    spinning_top::SpinlockGuard::map(BACKEND.lock(), |backend| {
        backend
            .as_mut()
            .expect("Store backend must be mounted before file requests")
    })
}

/// 返回 Store WAL 槽 `slot`（0/1）的可写切片。
///
/// # Safety
/// 仅可在 Store 的 26 页持久段已成功映射到 [`SERVICE_DATA_VA`]、且本服务单线程
/// 独占时调用；两个槽互不重叠，可同时存在的源/目标切片必须来自不同槽，且都
/// 不覆盖状态页（0..4096）、会话 staging（4096..23680）或切换控制块。
#[allow(unsafe_code)]
unsafe fn wal_region(slot: u8) -> &'static mut [u8] {
    debug_assert!((slot as usize) < SERVICE_WAL_SLOTS);
    // SAFETY: 由调用方保证映射、槽号与独占；地址/长度是编译期常量。
    unsafe {
        core::slice::from_raw_parts_mut(
            (SERVICE_DATA_VA + SERVICE_WAL_OFFSET + slot as u64 * SERVICE_WAL_SLOT_BYTES as u64)
                as *mut u8,
            SERVICE_WAL_SLOT_BYTES,
        )
    }
}

/// 返回 Store 持久卷区（3×128 页连续映射）的可写切片。
///
/// # Safety
/// 仅在 `store-restart` 且非 `disk-store` 构建中、三个卷块已全部映射到
/// [`SERVICE_VOLUME_VA`]、且本服务单线程独占时调用；卷区不与任何控制段重叠，
/// 整个进程生命周期只构造一次并移入 `BACKEND`。
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
#[allow(unsafe_code)]
unsafe fn store_volume() -> &'static mut [u8] {
    // SAFETY: 由调用方保证映射、长度与独占；地址/长度是编译期常量。
    unsafe {
        core::slice::from_raw_parts_mut(SERVICE_VOLUME_VA as *mut u8, SERVICE_VOLUME_PAGES * 4096)
    }
}

/// 写入持久卷头（magic + VFS 实例代次）；先于卷字节被新实例打开。
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
fn write_volume_epoch(runtime: &Runtime<impl SyscallTransport>, epoch: u32) {
    let mut header = [0u8; 8];
    header[..4].copy_from_slice(&SERVICE_VOLUME_MAGIC.to_le_bytes());
    header[4..].copy_from_slice(&epoch.to_le_bytes());
    let _ = runtime.write_user_bytes(SERVICE_DATA_VA + SERVICE_VOLUME_EPOCH_OFFSET, &header);
}

/// 打开/初始化持久卷：首次使用从种子展开并写代次 1；已有卷按持久代次 +1
/// 重开，不重新 mkfs。返回 `(disk, next_epoch)`；任一步失败返回 `(None, None)`，
/// 调用方不得静默回退到空的进程私有卷。
#[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
#[allow(unsafe_code)]
fn persistent_store_disk(
    runtime: &Runtime<impl SyscallTransport>,
    backend: &mut Option<Backend>,
    instance_epoch: u32,
) -> (Option<StoreDisk>, Option<u32>) {
    if let Some(previous) = backend.take() {
        let Some(next_epoch) = instance_epoch.checked_add(1) else {
            return (None, None);
        };
        write_volume_epoch(runtime, next_epoch);
        return (Some(previous.into_disk()), Some(next_epoch));
    }
    let mut header = [0u8; 8];
    let persisted = runtime
        .read_user_bytes(SERVICE_DATA_VA + SERVICE_VOLUME_EPOCH_OFFSET, &mut header)
        .is_ok()
        && u32::from_le_bytes([header[0], header[1], header[2], header[3]]) == SERVICE_VOLUME_MAGIC;
    // SAFETY: 持久段已映射、单线程；切片在本函数内唯一构造并移入返回的盘。
    let volume = unsafe { store_volume() };
    if persisted {
        let previous = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let Some(next_epoch) = previous.checked_add(1) else {
            return (None, None);
        };
        write_volume_epoch(runtime, next_epoch);
        (
            Some(prima_redoxfs::memory::MemoryDisk(volume)),
            Some(next_epoch),
        )
    } else {
        if prima_redoxfs::memory::load_seed(ROOTFS_SEED, volume).is_err() {
            return (None, None);
        }
        write_volume_epoch(runtime, 1);
        (Some(prima_redoxfs::memory::MemoryDisk(volume)), Some(1))
    }
}

/// 返回 PWSW 段切换控制块。
///
/// # Safety
/// 控制块位于 staging 与 WAL 之间的空洞，不与两个槽、状态页或会话 staging 重叠；
/// 单线程调用，不与其它指向该 32 B 的引用并存。
#[allow(unsafe_code)]
unsafe fn switch_control() -> &'static mut [u8; prima_runtime::recovery::SWITCH_BYTES] {
    // SAFETY: 地址/长度是编译期常量，独占由调用方保证。
    unsafe {
        &mut *((SERVICE_DATA_VA + SERVICE_SWITCH_OFFSET)
            as *mut [u8; prima_runtime::recovery::SWITCH_BYTES])
    }
}

/// 打开 Store 的 WAL 段：按控制块选择活动槽；全零槽格式化，已有槽按当前实例
/// 代次重开。返回 `(日志, 槽号)`。
///
/// 返回的日志持有到服务进程结束；映射失败、段损坏，或控制块指向一个空槽
/// （例如目标数据丢失）都返回 `None`。调用方必须把 `None` 当作“无可恢复能力”，
/// 不得静默回退到旧槽——回退会复活已确认身份。
#[allow(unsafe_code)]
fn store_wal_open(
    name: u64,
    instance_epoch: u32,
) -> Option<(prima_runtime::recovery::RequestLog<'static>, u8)> {
    use prima_runtime::recovery::{RequestLog, SegmentHeader, choose_active};
    // SAFETY: 段已映射、单线程；只读借用立即结束，不与其他控制块引用并存。
    let slot = {
        let control = unsafe { switch_control() };
        choose_active(&control[..], 0)
    };
    // 撕裂且无上一已提交银行时 fail-closed：不猜槽位、不回退旧槽。
    let slot = slot?;
    if slot as usize >= SERVICE_WAL_SLOTS {
        return None;
    }
    // SAFETY: 只取一个槽，与服务单线程独占一致。
    let region = unsafe { wal_region(slot) };
    if region.iter().all(|byte| *byte == 0) {
        // 新段只初始化槽 0；控制块声称槽 1 却为空说明目标丢失，fail-closed。
        if slot != 0 {
            return None;
        }
        RequestLog::create(
            region,
            SegmentHeader {
                service_name: name,
                instance_epoch,
                segment_bytes: SERVICE_WAL_SLOT_BYTES as u32,
            },
            instance_epoch,
        )
        .ok()
        .map(|log| (log, slot))
    } else {
        RequestLog::open(region, instance_epoch)
            .ok()
            .map(|log| (log, slot))
    }
}

/// 把 Store WAL 压实到非活动槽并原子发布控制块；成功后替换句柄与槽号。
///
/// 失败时控制块与活动句柄都不变；目标槽可能只写了一部分，下次压实会先格式化
/// 再写。返回 `false` 表示无法压实（目标容量不足或状态损坏）。
#[allow(unsafe_code)]
fn compact_store_wal(
    wal: &mut Option<prima_runtime::recovery::RequestLog<'static>>,
    wal_slot: &mut u8,
) -> bool {
    use prima_runtime::recovery::{ControlRead, compact_and_publish, read_control};
    let target_slot = *wal_slot ^ 1;
    if target_slot as usize >= SERVICE_WAL_SLOTS {
        return false;
    }
    let Some(source) = wal.as_ref() else {
        return false;
    };
    // SAFETY: 控制块与 WAL 槽不重叠；只读借用立即结束。
    let generation = {
        let control = unsafe { switch_control() };
        match read_control(&control[..]) {
            ControlRead::Valid(control) => control.generation.checked_add(1),
            ControlRead::Empty => Some(1),
            // 无可读已提交银行：不压实、不发布。
            ControlRead::Torn => None,
        }
    };
    let Some(generation) = generation else {
        return false;
    };
    // SAFETY: 目标槽与源槽不同、互不重叠；源日志仍独占源槽。
    let target = unsafe { wal_region(target_slot) };
    // SAFETY: 控制块独占且与两个槽不重叠。
    let control = unsafe { switch_control() };
    match compact_and_publish(source, target, control, target_slot, generation) {
        Ok(compacted) => {
            *wal = Some(compacted);
            *wal_slot = target_slot;
            true
        }
        // 目标未发布；控制块保持旧值，调用方继续用旧槽。
        Err(_) => false,
    }
}

/// 恢复批是否因段满而失败（可先压实再重试一次）。
fn recovery_wal_full(error: &prima_runtime::recovery::BatchError) -> bool {
    matches!(
        error,
        prima_runtime::recovery::BatchError::Request(prima_runtime::recovery::RequestError::Wal(
            prima_runtime::recovery::WalError::Full
        ))
    )
}

#[derive(Clone, Copy)]
struct BulkChannel {
    cookie: u64,
    root: Option<Capability>,
    mapped: bool,
    active: bool,
    next: u64,
}

impl BulkChannel {
    const EMPTY: Self = Self {
        cookie: 0,
        root: None,
        mapped: false,
        active: false,
        next: 1,
    };

    fn address(slot: usize) -> u64 {
        bulk::SERVER_VA + slot as u64 * bulk::PAGE_BYTES as u64
    }

    // Keep the destroy capability when another Process still maps the buffer
    // (for example after an uncooperative client exits with live workers).
    fn retire(&mut self, rt: &Runtime<impl SyscallTransport>, task: Capability, slot: usize) {
        self.active = false;
        let Some(root) = self.root else {
            return;
        };
        if self.mapped {
            if rt.memseg_unmap(task, Self::address(slot), 1).is_err() {
                return;
            }
            self.mapped = false;
        }
        if rt.memseg_destroy(root).is_ok() {
            let _ = rt.cap_drop(root);
            self.root = None;
        }
    }
}

/// P3 version-2 session: one control page plus `ASYNC_CREDITS` data pages.
/// The protocol state lives in `async_batch::Store`; this struct only owns the
/// segment, the registered proxy route and the cached policy view.
#[derive(Clone, Copy)]
struct AsyncChannel {
    generation: u64,
    root: Option<Capability>,
    mapped: bool,
    active: bool,
    cookie: u64,
    /// 稳定请求身份 cookie：直接会话是客户端 Task cookie；代理会话是被代理
    /// 应用的 Task 实例 cookie（槽位复用产生新 cookie，不命中旧结果）。
    identity: u64,
    peer: u32,
    reply: Option<Capability>,
    owner: u8,
    view: vfs::View,
    /// DG-5 opt-in：该会话的批经请求表记录/去重。
    recover: bool,
}

impl AsyncChannel {
    const EMPTY: Self = Self {
        generation: 0,
        root: None,
        mapped: false,
        active: false,
        cookie: 0,
        identity: 0,
        peer: 0,
        reply: None,
        owner: 0,
        view: vfs::View::ROOT,
        recover: false,
    };

    fn proxy_address(index: usize) -> u64 {
        bulk::SERVER_VA
            + (ASYNC_PROXY_BASE + index * bulk::ASYNC_PAGES) as u64 * bulk::PAGE_BYTES as u64
    }

    fn direct_address(index: usize) -> u64 {
        bulk::SERVER_VA
            + (ASYNC_DIRECT_BASE + index * bulk::ASYNC_PAGES) as u64 * bulk::PAGE_BYTES as u64
    }

    fn retire(&mut self, rt: &Runtime<impl SyscallTransport>, task: Capability, address: u64) {
        self.active = false;
        self.identity = 0;
        let Some(root) = self.root else {
            return;
        };
        if self.mapped {
            if rt
                .memseg_unmap(task, address, bulk::ASYNC_PAGES as u64)
                .is_err()
            {
                return;
            }
            self.mapped = false;
        }
        if rt.memseg_destroy(root).is_ok() {
            let _ = rt.cap_drop(root);
            self.root = None;
        }
    }
}

/// Direct-client v2 sessions occupy the slots after the v1 regions; proxy v2
/// sessions follow them. Both are `ASYNC_PAGES` pages per slot.
const ASYNC_DIRECT_BASE: usize = prima_user::sessions::MAX_CLIENTS + proxy::MAX_PROXIES;
const ASYNC_PROXY_BASE: usize =
    ASYNC_DIRECT_BASE + prima_user::sessions::MAX_CLIENTS * bulk::ASYNC_PAGES;

fn async_fail_page(page: &mut [u8; bulk::PAGE_BYTES], status: u32) {
    for index in 0..bulk::MAX_OPS {
        bulk::complete(page, index, status, 0);
    }
}

fn async_reset<T: SyscallTransport>(rt: &Runtime<T>, session: &mut Session, control: u64) {
    session.reset();
    let _ = rt.write_user_bytes(
        control + bulk::ASYNC_GENERATION_OFFSET as u64,
        &session.generation().to_le_bytes(),
    );
}

/// Re-read the producer's control page after an IPC message (the write always
/// precedes the send) and fold its `tail` into the Store's authoritative
/// window. `head` in the page is producer-writable and therefore ignored.
fn async_load<T: SyscallTransport>(
    rt: &Runtime<T>,
    session: &mut Session,
    control: u64,
    doorbell_tail: Option<u32>,
) -> Result<(), u64> {
    let mut header = [0u8; bulk::ASYNC_HEADER_BYTES];
    if rt.read_user_bytes(control, &mut header).is_err() {
        async_reset(rt, session, control);
        return Err(SERVICE_FILE_EFAULT);
    }
    let Ok(fields) = bulk::validate_async(&header) else {
        async_reset(rt, session, control);
        return Err(SERVICE_FILE_EACCES);
    };
    if fields.generation != session.generation()
        || doorbell_tail.is_some_and(|tail| tail != fields.tail as u32)
    {
        async_reset(rt, session, control);
        return Err(SERVICE_FILE_EACCES);
    }
    match session.publish(session.generation(), fields.tail) {
        Ok(()) => Ok(()),
        Err(PublishError::Full) => Err(SERVICE_FILE_EAGAIN),
        Err(PublishError::Stale) => Err(SERVICE_FILE_ESTALE),
        Err(PublishError::Protocol) => {
            async_reset(rt, session, control);
            Err(SERVICE_FILE_EACCES)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn async_request<const N: usize, T: SyscallTransport, F: Fn(usize) -> u64 + Copy>(
    rt: &Runtime<T>,
    self_cap: Capability,
    store: &mut async_batch::Store<N>,
    channels: &mut [AsyncChannel; N],
    wal: &mut Option<prima_runtime::recovery::RequestLog<'static>>,
    address: F,
    tag: u64,
    wire_tag: u64,
    offset: u64,
    index: usize,
    cookie: u64,
    identity: u64,
    peer: TaskId,
    reply: Capability,
    owner: u8,
    view: vfs::View,
    payload: u64,
    capabilities: [Option<Capability>; 2],
) -> bool {
    let ack = |status: u64, caps: &[Capability]| {
        rt.send(
            peer,
            reply,
            (bulk::ASYNC_ACK + offset) | ((index as u64) << 8) | status,
            caps,
        )
        .is_ok()
    };
    if capabilities.iter().any(Option::is_some) {
        for cap in capabilities.into_iter().flatten() {
            let _ = rt.cap_drop(cap);
        }
        let _ = ack(SERVICE_FILE_EINVAL, &[]);
        return false;
    }
    // 稳定请求身份必须带 generation；零值或槽位号本身不能作为身份。
    if !prima_runtime::recovery::valid_client_cookie(identity) {
        let _ = ack(SERVICE_FILE_EACCES, &[]);
        return false;
    }
    let channel = &mut channels[index];
    if tag != bulk::ASYNC_OPEN && tag != bulk::ASYNC_OPEN_RECOVERY && channel.cookie != cookie {
        let _ = ack(SERVICE_FILE_EACCES, &[]);
        return false;
    }
    if tag != bulk::ASYNC_OPEN
        && tag != bulk::ASYNC_OPEN_RECOVERY
        && channel.active
        && !prima_runtime::recovery::same_incarnation(channel.identity, identity)
    {
        // 槽位/会话被复用后，调用方身份必须仍是本会话绑定时的同一实例；
        // 已关闭（inactive）会话的重复 CLOSE 保持幂等，不做身份拒绝。
        let _ = ack(SERVICE_FILE_EACCES, &[]);
        return false;
    }
    if matches!(tag, bulk::ASYNC_DOORBELL | bulk::ASYNC_CANCEL)
        && ((payload >> bulk::PROXY_SLOT_SHIFT) & bulk::PROXY_SLOT_MASK) as usize != index
    {
        let _ = ack(SERVICE_FILE_EINVAL, &[]);
        return false;
    }
    if matches!(tag, bulk::ASYNC_CONFIRM | bulk::ASYNC_QUERY)
        && (!channel.active
            || !channel.recover
            || store
                .session_mut(index)
                .is_none_or(|session| session.reset_flag()))
    {
        let _ = ack(SERVICE_FILE_EACCES, &[]);
        return false;
    }
    if tag == bulk::ASYNC_CONFIRM {
        // 代理会话的 payload 高 16 位含 proxy 偏移；归一化后再解析低 48 位。
        let normalized = (payload & 0x0000_ffff_ffff_ffff) | bulk::ASYNC_CONFIRM;
        let Some(confirm) = bulk::decode_async_confirm(normalized) else {
            let _ = ack(SERVICE_FILE_EINVAL, &[]);
            return false;
        };
        if confirm.slot != index
            || confirm.generation != channel.generation & bulk::ASYNC_GENERATION_MASK
        {
            let _ = ack(SERVICE_FILE_ESTALE, &[]);
            return false;
        }
        let Some(log) = wal.as_mut() else {
            let _ = ack(SERVICE_FILE_ENOSYS, &[]);
            return false;
        };
        match log.acknowledge(channel.identity, u64::from(confirm.watermark)) {
            Ok(_) => {
                let _ = ack(0, &[]);
            }
            Err(_) => {
                let _ = ack(SERVICE_FILE_EINVAL, &[]);
            }
        }
        return false;
    }
    if tag == bulk::ASYNC_QUERY {
        let normalized = (payload & 0x0000_ffff_ffff_ffff) | bulk::ASYNC_QUERY;
        let Some(query) = bulk::decode_async_query(normalized) else {
            let _ = ack(SERVICE_FILE_EINVAL, &[]);
            return false;
        };
        if query.slot != index
            || query.generation != channel.generation & bulk::ASYNC_GENERATION_MASK
        {
            let _ = ack(SERVICE_FILE_ESTALE, &[]);
            return false;
        }
        if store
            .session_mut(index)
            .is_some_and(|session| session.outstanding() != 0)
        {
            let _ = ack(bulk::QUERY_IN_PROGRESS, &[]);
            return false;
        }
        let Some(log) = wal.as_mut() else {
            let _ = ack(SERVICE_FILE_ENOSYS, &[]);
            return false;
        };
        let id = prima_runtime::recovery::ClientRequestId {
            client_cookie: channel.identity,
            client_seq: u64::from(query.sequence),
        };
        match log.query(id) {
            Ok(prima_runtime::recovery::QueryResult::Complete { payload, .. }) => {
                if payload.len() != bulk::PAGE_BYTES {
                    let _ = ack(SERVICE_FILE_EINVAL, &[]);
                } else if rt
                    .write_user_bytes(address(index) + bulk::PAGE_BYTES as u64, payload)
                    .is_err()
                {
                    let _ = ack(SERVICE_FILE_EFAULT, &[]);
                } else {
                    let _ = ack(bulk::QUERY_COMPLETE, &[]);
                }
            }
            Ok(prima_runtime::recovery::QueryResult::InProgress) => {
                let _ = ack(bulk::QUERY_IN_PROGRESS, &[]);
            }
            Ok(prima_runtime::recovery::QueryResult::Unknown { .. }) => {
                let _ = ack(bulk::QUERY_UNKNOWN, &[]);
            }
            Ok(prima_runtime::recovery::QueryResult::NotFound) => {
                let _ = ack(bulk::QUERY_NOT_FOUND, &[]);
            }
            Err(_) => {
                let _ = ack(SERVICE_FILE_EINVAL, &[]);
            }
        }
        return false;
    }
    if tag == bulk::ASYNC_OPEN || tag == bulk::ASYNC_OPEN_RECOVERY {
        if payload != wire_tag | ((index as u64) << bulk::PROXY_SLOT_SHIFT) {
            let _ = ack(SERVICE_FILE_EINVAL, &[]);
            return false;
        }
        // A reset session cannot be closed, only re-opened: retire it here.
        if store
            .session_mut(index)
            .is_some_and(|session| session.reset_flag())
        {
            let _ = store.remove(index);
            channel.retire(rt, self_cap, address(index));
        }
        // A previous close could only defer the destroy because the client
        // still maps the page; retry before reusing the slot.
        if channel.root.is_some() && !channel.active {
            channel.retire(rt, self_cap, address(index));
        }
        if channel.root.is_some() || channel.active {
            let _ = ack(SERVICE_FILE_EAGAIN, &[]);
            return false;
        }
        let Some(generation) = channel.generation.checked_add(1) else {
            let _ = ack(SERVICE_FILE_EAGAIN, &[]);
            return false;
        };
        let Ok(root) = rt.memseg_create(bulk::ASYNC_PAGES as u64, RW) else {
            let _ = ack(SERVICE_FILE_EAGAIN, &[]);
            return false;
        };
        channel.root = Some(root);
        if rt
            .memseg_map(
                root,
                self_cap,
                0,
                address(index),
                bulk::ASYNC_PAGES as u64,
                RW,
            )
            .is_err()
        {
            channel.retire(rt, self_cap, address(index));
            let _ = ack(SERVICE_FILE_EAGAIN, &[]);
            return false;
        }
        channel.mapped = true;
        let mut header = [0u8; bulk::ASYNC_HEADER_BYTES];
        bulk::initialize_async(&mut header, generation);
        if rt.write_user_bytes(address(index), &header).is_err() {
            channel.retire(rt, self_cap, address(index));
            let _ = ack(SERVICE_FILE_EFAULT, &[]);
            return false;
        }
        if !store.open(index, generation) {
            channel.retire(rt, self_cap, address(index));
            let _ = ack(SERVICE_FILE_EAGAIN, &[]);
            return false;
        }
        let Ok(view_cap) = rt.cap_derive(root, Rights::from_bits(7)) else {
            let _ = store.remove(index);
            channel.retire(rt, self_cap, address(index));
            let _ = ack(SERVICE_FILE_EAGAIN, &[]);
            return false;
        };
        channel.generation = generation;
        channel.active = true;
        channel.cookie = cookie;
        channel.identity = identity;
        channel.peer = peer.as_raw();
        channel.reply = Some(reply);
        channel.owner = owner;
        channel.view = view;
        channel.recover = tag == bulk::ASYNC_OPEN_RECOVERY;
        let mut open_status = 0u64;
        if channel.recover {
            // 恢复会话在 OPEN 回复里返回续发水位（ACK 低位保持 0）；没有 WAL
            // 就无法给出可续接的序号，不能把打开装作成功。
            let Some(log) = wal.as_ref() else {
                let _ = store.remove(index);
                channel.retire(rt, self_cap, address(index));
                let _ = ack(SERVICE_FILE_ENOSYS, &[]);
                return false;
            };
            open_status = prima_runtime::recovery::encode_open_watermark(log.watermark(identity));
        }
        if !ack(open_status, &[view_cap]) {
            let _ = rt.cap_drop(view_cap);
            let _ = store.remove(index);
            channel.retire(rt, self_cap, address(index));
        }
        return false;
    }
    if tag == bulk::ASYNC_CLOSE {
        if payload != wire_tag | ((index as u64) << bulk::PROXY_SLOT_SHIFT) {
            let _ = ack(SERVICE_FILE_EINVAL, &[]);
            return false;
        }
        let Some(session) = store.session_mut(index) else {
            // Already reclaimed by the death reaper: close stays idempotent.
            channel.retire(rt, self_cap, address(index));
            let _ = ack(0, &[]);
            return false;
        };
        if !channel.active {
            let _ = ack(0, &[]);
            return false;
        }
        if session.reset_flag() {
            channel.generation = session.generation();
            let _ = ack(SERVICE_FILE_EACCES, &[]);
            return false;
        }
        let status = match async_load(rt, session, address(index), None) {
            Err(status) => {
                if session.reset_flag() {
                    channel.generation = session.generation();
                }
                status
            }
            Ok(()) => match session.close() {
                Ok(()) => {
                    channel.retire(rt, self_cap, address(index));
                    let _ = store.remove(index);
                    0
                }
                Err(CloseError::Busy) => SERVICE_FILE_EBUSY,
                Err(CloseError::Reset) => SERVICE_FILE_EACCES,
            },
        };
        let _ = ack(status, &[]);
        return true;
    }
    let generation = (payload >> bulk::ASYNC_GENERATION_SHIFT) & bulk::ASYNC_GENERATION_MASK;
    let Some(session) = store.session_mut(index) else {
        channel.retire(rt, self_cap, address(index));
        let _ = ack(SERVICE_FILE_EACCES, &[]);
        return false;
    };
    if !channel.active || session.reset_flag() {
        let _ = ack(SERVICE_FILE_EACCES, &[]);
        return false;
    }
    if generation != session.generation() & bulk::ASYNC_GENERATION_MASK {
        let _ = ack(SERVICE_FILE_ESTALE, &[]);
        return false;
    }
    if tag == bulk::ASYNC_DOORBELL {
        match async_load(rt, session, address(index), Some(payload as u32)) {
            Ok(()) => true,
            Err(status) => {
                let _ = ack(status, &[]);
                // A reset still owes ECANCELED completions for unclaimed work.
                if session.reset_flag() {
                    channel.generation = session.generation();
                    true
                } else {
                    false
                }
            }
        }
    } else if tag == bulk::ASYNC_CANCEL {
        match async_load(rt, session, address(index), None) {
            Err(status) => {
                let _ = ack(status, &[]);
                if session.reset_flag() {
                    channel.generation = session.generation();
                    true
                } else {
                    false
                }
            }
            Ok(()) => {
                let head = session.head();
                let offset =
                    ((payload as u32) as u64).wrapping_sub(head & 0xffff_ffff) & 0xffff_ffff;
                let (status, drain) = match session.cancel(head.wrapping_add(offset)) {
                    Cancel::Cancelled => (0, true),
                    Cancel::Claimed => (SERVICE_FILE_EALREADY, false),
                    Cancel::Missing => (SERVICE_FILE_EINVAL, false),
                };
                let _ = ack(status, &[]);
                drain
            }
        }
    } else {
        false
    }
}

/// Fair drain: each round gives every live session at most `FAIR_QUOTA`
/// batches, then sends one merged `ASYNC_COMPLETE` per advanced session and
/// writes the new `head` into its control page. Rounds repeat until no session
/// advances, so a coalesced doorbell cannot leave published work stranded.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn async_drain<const N: usize, T: SyscallTransport, F: Fn(usize) -> u64 + Copy>(
    rt: &Runtime<T>,
    files: &mut OpenFiles<SERVICE_FILE_HANDLES>,
    store: &mut async_batch::Store<N>,
    channels: &mut [AsyncChannel; N],
    wal: &mut Option<prima_runtime::recovery::RequestLog<'static>>,
    wal_slot: &mut u8,
    address: F,
    offset: u64,
    _self_cap: Capability,
) {
    loop {
        let advanced = store.round(&mut |index, session, claim| {
            let channel = channels[index];
            let ordinal = match claim {
                Claim::Execute(ordinal) | Claim::Cancelled(ordinal) => ordinal,
                Claim::Idle => return,
            };
            let page_address =
                address(index) + (1 + Session::page(ordinal)) as u64 * bulk::PAGE_BYTES as u64;
            let mut page = [0u8; bulk::PAGE_BYTES];
            if rt.read_user_bytes(page_address, &mut page).is_err() {
                session.complete();
                return;
            }
            if matches!(claim, Claim::Cancelled(_)) {
                async_fail_page(&mut page, SERVICE_FILE_ECANCELED as u32);
            } else {
                let _ = files.set_owner(channel.owner);
                let mut storage = store_backend();
                let mut failure = None;
                if channel.recover {
                    if wal.is_none() {
                        failure = Some(SERVICE_FILE_ENOSYS as u32);
                    } else if !prima_runtime::recovery::valid_client_cookie(channel.identity) {
                        failure = Some(SERVICE_FILE_EACCES as u32);
                    } else {
                        // 接近满时先压实到非活动槽，避免批写到一半才 Full。
                        let near_full = wal.as_ref().is_some_and(|log| {
                            log.used().saturating_add(SERVICE_WAL_BATCH_RESERVE) > log.capacity()
                        });
                        if near_full && !compact_store_wal(wal, wal_slot) {
                            failure = Some(SERVICE_FILE_EAGAIN as u32);
                        } else {
                            let mut checkpoint = |phase: prima_runtime::recovery::BatchPhase| {
                                #[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
                                {
                                    use core::sync::atomic::Ordering;
                                    if STORE_CRASH_POINT.load(Ordering::SeqCst) == phase.code() {
                                        STORE_CRASH_POINT.store(0, Ordering::SeqCst);
                                        let _ = rt.task_destroy(_self_cap);
                                        loop {
                                            let _ = rt.receive();
                                        }
                                    }
                                }
                                #[cfg(not(all(
                                    feature = "store-restart",
                                    not(feature = "disk-store")
                                )))]
                                let _ = phase;
                            };
                            let mut outcome =
                                prima_runtime::recovery::execute_version_2_with_checkpoint(
                                    wal.as_mut().expect("wal present"),
                                    files,
                                    &mut *storage,
                                    channel.view,
                                    channel.identity,
                                    ordinal.wrapping_add(1),
                                    &mut page,
                                    |error| proxy_status(error) as u32,
                                    &mut checkpoint,
                                );
                            // 段满发生在受理/Effect 追加前，请求页与副作用都未变；
                            // 压实切换后以同一序号重试一次是首次执行，不是重放。
                            if matches!(&outcome, Err(error) if recovery_wal_full(error))
                                && compact_store_wal(wal, wal_slot)
                            {
                                outcome =
                                    prima_runtime::recovery::execute_version_2_with_checkpoint(
                                        wal.as_mut().expect("wal present"),
                                        files,
                                        &mut *storage,
                                        channel.view,
                                        channel.identity,
                                        ordinal.wrapping_add(1),
                                        &mut page,
                                        |error| proxy_status(error) as u32,
                                        &mut checkpoint,
                                    );
                            }
                            match outcome {
                                Ok(
                                    prima_runtime::recovery::RecoveredBatch::Executed
                                    | prima_runtime::recovery::RecoveredBatch::Duplicate { .. },
                                ) => {}
                                Ok(prima_runtime::recovery::RecoveredBatch::Unknown { .. }) => {
                                    // 显式结算 Unknown 记录，使客户端确认水位可以回收该
                                    // 序号；后续查询仍返回 UNKNOWN，不伪造完成页。
                                    if let Some(log) = wal.as_mut() {
                                        let _ = log.unknown(
                                            prima_runtime::recovery::ClientRequestId {
                                                client_cookie: channel.identity,
                                                client_seq: ordinal.wrapping_add(1),
                                            },
                                            SERVICE_FILE_EAGAIN as i32,
                                        );
                                    }
                                    failure = Some(SERVICE_FILE_EAGAIN as u32);
                                }
                                Ok(prima_runtime::recovery::RecoveredBatch::StaleHandle {
                                    ..
                                }) => {
                                    failure = Some(SERVICE_FILE_ESTALE as u32);
                                }
                                // 结果未落段：副作用可能已发生，只能按 Unknown 出口。
                                Err(prima_runtime::recovery::BatchError::ResultNotRecorded(_)) => {
                                    failure = Some(SERVICE_FILE_EAGAIN as u32);
                                }
                                Err(_) => failure = Some(SERVICE_FILE_EINVAL as u32),
                            }
                        }
                    }
                } else if prima_runtime::bulk_exec::execute_version_2(
                    files,
                    &mut *storage,
                    channel.view,
                    &mut page,
                    ordinal.wrapping_add(1),
                    |error| proxy_status(error) as u32,
                )
                .is_err()
                {
                    // The protocol is batch-atomic: nothing executed and no
                    // per-op status exists, so report EINVAL on every slot.
                    failure = Some(SERVICE_FILE_EINVAL as u32);
                }
                if let Some(status) = failure {
                    async_fail_page(&mut page, status);
                }
            }
            // Consume before output: a lost completion is terminal, never a
            // replay of an executed write.
            let _ = rt.write_user_bytes(page_address, &page);
            session.complete();
        });
        let mut progressed = false;
        for (index, head) in advanced.into_iter().flatten() {
            progressed = true;
            let channel = channels[index];
            let _ = rt.write_user_bytes(
                address(index) + bulk::ASYNC_HEAD_OFFSET as u64,
                &head.to_le_bytes(),
            );
            if let Some(reply) = channel.reply {
                let _ = rt.send(
                    TaskId::from_raw(channel.peer),
                    reply,
                    (bulk::ASYNC_COMPLETE + offset)
                        | ((index as u64) << bulk::PROXY_SLOT_SHIFT)
                        | u64::from(head as u32),
                    &[],
                );
            }
        }
        if !progressed {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn bulk_request<T: SyscallTransport>(
    rt: &Runtime<T>,
    self_cap: Capability,
    files: &mut OpenFiles<SERVICE_FILE_HANDLES>,
    channel: &mut BulkChannel,
    view: vfs::View,
    cookie: u64,
    reply: Capability,
    payload: u64,
    capabilities: [Option<Capability>; 2],
) {
    let slot = cookie as u32 as usize;
    let peer = TaskId::from_raw(cookie as u32);
    let tag = payload & 0xffff_0000_0000_0000;
    let sequence = payload as u32 as u64;
    let send = |tag, status, sequence, caps: &[Capability]| {
        rt.send(peer, reply, tag | (status << 32) | sequence, caps)
    };
    if capabilities.iter().any(Option::is_some) {
        for cap in capabilities.into_iter().flatten() {
            let _ = rt.cap_drop(cap);
        }
        let _ = send(
            if tag == bulk::OPEN {
                bulk::OPEN_REPLY
            } else {
                bulk::COMPLETE
            },
            SERVICE_FILE_EINVAL,
            sequence,
            &[],
        );
        return;
    }
    if tag == bulk::CLOSE {
        if payload != bulk::CLOSE {
            let _ = send(bulk::COMPLETE, SERVICE_FILE_EINVAL, sequence, &[]);
            return;
        }
        if channel.cookie == cookie {
            channel.retire(rt, self_cap, slot);
        }
        let _ = send(bulk::COMPLETE, 0, 0, &[]);
    } else if tag == bulk::OPEN {
        if payload != bulk::OPEN
            || channel.root.is_some()
            || (channel.cookie == cookie && channel.next > bulk::MAX_SEQUENCE)
        {
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        }
        if channel.cookie != cookie {
            *channel = BulkChannel {
                cookie,
                ..BulkChannel::EMPTY
            };
        }
        let Ok(root) = rt.memseg_create(1, RW) else {
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        };
        channel.root = Some(root);
        if rt
            .memseg_map(root, self_cap, 0, BulkChannel::address(slot), 1, RW)
            .is_err()
        {
            channel.retire(rt, self_cap, slot);
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        }
        channel.mapped = true;
        let Ok(view) = rt.cap_derive(root, Rights::from_bits(7)) else {
            channel.retire(rt, self_cap, slot);
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        };
        if send(bulk::OPEN_REPLY, 0, channel.next, &[view]).is_err() {
            let _ = rt.cap_drop(view);
            channel.retire(rt, self_cap, slot);
        } else {
            channel.active = true;
        }
    } else {
        let status = if !channel.active || channel.cookie != cookie || !channel.mapped {
            SERVICE_FILE_EACCES
        } else if payload != bulk::SUBMIT | sequence || sequence != channel.next {
            SERVICE_FILE_EINVAL
        } else {
            let mut page = [0; bulk::PAGE_BYTES];
            if rt
                .read_user_bytes(BulkChannel::address(slot), &mut page)
                .is_err()
            {
                SERVICE_FILE_EFAULT
            } else {
                let mut storage = store_backend();
                match prima_runtime::bulk_exec::execute(
                    files,
                    &mut *storage,
                    view,
                    &mut page,
                    sequence,
                    |e| vfs_status(e) as u32,
                ) {
                    Err(_) => SERVICE_FILE_EINVAL,
                    Ok(()) => {
                        // Consume before output/notification: never replay a write
                        // after a later failure. A lost completion is terminal.
                        channel.next += 1;
                        if rt
                            .write_user_bytes(BulkChannel::address(slot), &page)
                            .is_ok()
                        {
                            0
                        } else {
                            SERVICE_FILE_EFAULT
                        }
                    }
                }
            }
        };
        let _ = send(bulk::COMPLETE, status, sequence, &[]);
    }
}

/// One proxy buffer per registered application. The slot in the request is
/// checked against the manager-registered entry; fd values inside the batch
/// remain ordinary store handles checked against `owner`.
#[allow(clippy::too_many_arguments)]
fn proxy_bulk_request<T: SyscallTransport>(
    rt: &Runtime<T>,
    self_cap: Capability,
    files: &mut OpenFiles<SERVICE_FILE_HANDLES>,
    channel: &mut BulkChannel,
    owner: u8,
    view: vfs::View,
    index: usize,
    peer: TaskId,
    reply: Capability,
    payload: u64,
    capabilities: [Option<Capability>; 2],
    next: &mut u64,
) {
    let slot = prima_user::sessions::MAX_CLIENTS + index;
    let tag = payload & 0xffff_0000_0000_0000;
    let send = |tag, status, sequence, caps: &[Capability]| {
        rt.send(peer, reply, tag | (status << 32) | sequence, caps)
    };
    if capabilities.iter().any(Option::is_some) {
        for cap in capabilities.into_iter().flatten() {
            let _ = rt.cap_drop(cap);
        }
        let _ = send(
            if tag == bulk::PROXY_OPEN {
                bulk::OPEN_REPLY
            } else {
                bulk::COMPLETE
            },
            SERVICE_FILE_EINVAL,
            0,
            &[],
        );
        return;
    }
    if tag == bulk::PROXY_CLOSE {
        if payload != bulk::PROXY_CLOSE | index as u64 {
            let _ = send(bulk::COMPLETE, SERVICE_FILE_EINVAL, 0, &[]);
            return;
        }
        if channel.root.is_some() {
            channel.retire(rt, self_cap, slot);
        }
        let _ = send(bulk::COMPLETE, 0, 0, &[]);
        return;
    }
    if tag == bulk::PROXY_OPEN {
        if payload != bulk::PROXY_OPEN | index as u64 || *next > bulk::MAX_SEQUENCE {
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        }
        // A previous close had to retire the page while the client still mapped
        // the derived capability, so the destroy was deferred. Retry it before
        // reusing the slot; a client that still maps the page keeps EAGAIN.
        if channel.root.is_some() && !channel.active {
            channel.retire(rt, self_cap, slot);
        }
        if channel.root.is_some() {
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        }
        let Ok(root) = rt.memseg_create(1, RW) else {
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        };
        channel.root = Some(root);
        if rt
            .memseg_map(root, self_cap, 0, BulkChannel::address(slot), 1, RW)
            .is_err()
        {
            channel.retire(rt, self_cap, slot);
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        }
        channel.mapped = true;
        let Ok(view) = rt.cap_derive(root, Rights::from_bits(7)) else {
            channel.retire(rt, self_cap, slot);
            let _ = send(bulk::OPEN_REPLY, SERVICE_FILE_EAGAIN, 0, &[]);
            return;
        };
        if send(bulk::OPEN_REPLY, 0, *next, &[view]).is_err() {
            let _ = rt.cap_drop(view);
            channel.retire(rt, self_cap, slot);
        } else {
            channel.active = true;
        }
        return;
    }
    let sequence = payload & 0xffff_ffff;
    let encoded = bulk::PROXY_SUBMIT | ((index as u64) << bulk::PROXY_SLOT_SHIFT) | sequence;
    let status = if !channel.active || !channel.mapped {
        SERVICE_FILE_EACCES
    } else if payload != encoded || sequence != *next || sequence == 0 {
        SERVICE_FILE_EINVAL
    } else {
        let _ = files.set_owner(owner);
        let mut page = [0; bulk::PAGE_BYTES];
        if rt
            .read_user_bytes(BulkChannel::address(slot), &mut page)
            .is_err()
        {
            SERVICE_FILE_EFAULT
        } else {
            let mut storage = store_backend();
            match prima_runtime::bulk_exec::execute(
                files,
                &mut *storage,
                view,
                &mut page,
                sequence,
                |e| proxy_status(e) as u32,
            ) {
                Err(_) => SERVICE_FILE_EINVAL,
                Ok(()) => {
                    // Never replay a write after a later failure.
                    *next += 1;
                    if rt
                        .write_user_bytes(BulkChannel::address(slot), &page)
                        .is_ok()
                    {
                        0
                    } else {
                        SERVICE_FILE_EFAULT
                    }
                }
            }
        }
    };
    let _ = send(bulk::COMPLETE, status, sequence, &[]);
}

/// Resolve the store-fixed root policy for a proxy entry. Unknown policies are
/// rejected before any data request can select them.
fn prepare_policy<T: SyscallTransport>(
    _rt: &Runtime<T>,
    policy: u8,
) -> Result<vfs::View, vfs::VfsError> {
    proxy::prepare_policy(&mut *store_backend(), policy)
}

/// 基础服务主体：自报注册名/存在标记，随后应答请求（状态推进/查询，或 Namespace 代理解析）。
pub fn run<const KIND: u64>(
    name: u64,
    marker: u64,
    self_cap_raw: u64,
    send_cap_raw: u64,
    peer_raw: u64,
) -> ! {
    let kind = KIND;
    let runtime = Runtime::x86_64();
    if kind == SERVICE_BEHAVIOR_STORE
        && prima_redoxfs::guest::initialize_heap(&prima_redoxfs::guest::HEAP).is_err()
    {
        idle();
    }
    let peer = TaskId::from_raw(peer_raw as u32);
    let (Ok(self_cap), Ok(send_cap)) = (
        Capability::from_raw(self_cap_raw),
        Capability::from_raw(send_cap_raw),
    ) else {
        idle();
    };
    if let Ok(id) = runtime.task_id()
        && let Ok(authority) = runtime.cap_derive(self_cap, TASK_SEND_RIGHTS)
    {
        // 与端点同款：保留先唤醒、再带自管理凭据自报的两消息协议；
        // 阶段 2 直投修复后不再由内核限制要求此顺序。
        if peer.as_raw() != BOOTSTRAP_TASK {
            let _ = runtime.send(peer, send_cap, SERVICE_WAKE_TAG, &[]);
        }
        let _ = runtime.send(
            peer,
            send_cap,
            SERVICE_ID_TAG | ((name & SERVICE_NAME_MASK) << 8) | (id.as_raw() as u64 & 0xff),
            &[authority],
        );
        // 存在标记：`kind` 归槽、`marker` 逐二进制相异。
        let _ = runtime.send(
            peer,
            send_cap,
            pack_service_marker(kind, marker & SERVICE_MARKER_MASK),
            &[],
        );
    }
    // SPEC-110：服务内部状态——`op=ADVANCE` 请求按 `kind` 语义并入 `arg`，`op=QUERY`（或未知 op）
    // 只读回。三服务的转移语义各异，故同一请求序列得到三个互异的状态值。
    let mut state: u64 = 0;
    // SPEC-111：Namespace 服务管理器**运行期移交**的 `NsResolve` 副本（仅 Namespace 服务会收到；
    // 其余服务永远为 `None`，`op=RESOLVE` 时返回哨兵）。
    let mut ns_cap: Option<Capability> = None;
    // SPEC-112：管理器**运行期移交**的持久化段（仅日志/存储服务会收到）。收到后映射进自身根，
    // 此后状态**落盘于该内核 MemorySegment**——日志服务据此落日志、存储服务据此落数据。
    let mut data_seg: Option<Capability> = None;
    // DG-3：全局九个 OFD；每 owner 的局部 fd 3..10 不暴露全局槽位。
    let mut files = OpenFiles::<SERVICE_FILE_HANDLES>::with_owner_limit(
        prima_runtime::protocol::SERVICE_FILE_HANDLES_PER_OWNER,
    );
    // DG-3-2：owner 之上再按内核能力空间聚合，每空间同样最多 8 个 OFD；
    // 控制路径 owner 0 未绑定空间，不受每空间上限。
    files.set_space_limit(prima_runtime::protocol::SERVICE_FILE_HANDLES_PER_OWNER);
    let mut sessions = Sessions::new();
    let mut session_policies = [SERVICE_ROOT_SERVICE; MAX_CLIENTS];
    let mut bulk_channels = [BulkChannel::EMPTY; prima_user::sessions::MAX_CLIENTS];
    let mut proxies = ProxyTable::new();
    let mut proxy_channels = [BulkChannel::EMPTY; proxy::MAX_PROXIES];
    #[cfg(feature = "abi-joint")]
    let mut held: Option<(u64, usize, Option<u64>)> = None;
    let mut async_store = async_batch::Store::<{ proxy::MAX_PROXIES }>::new();
    let mut async_channels = [AsyncChannel::EMPTY; proxy::MAX_PROXIES];
    // Direct clients each own one v2 session keyed by their Task slot.
    let mut async_direct_store = async_batch::Store::<{ prima_user::sessions::MAX_CLIENTS }>::new();
    let mut async_direct_channels = [AsyncChannel::EMPTY; prima_user::sessions::MAX_CLIENTS];
    // Selected proxy slot and its root view for the following path operations.
    // The sender cookie is part of the tuple so another client cannot inherit it.
    let mut proxy_current: Option<(u64, usize, vfs::View)> = None;
    let mut policy_views: [Option<vfs::View>; 4] = [None; 4];
    let manager_cookie = runtime.task_cookie(peer).unwrap_or(0);
    // M8：rootfs 是否已在该段内成功格式化/挂载。
    let mut vfs_ready = false;
    // DG-5-4e：持久卷三个块（管理器移交后映射到连续 VA）。
    #[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
    let mut volume_segs: [Option<Capability>; SERVICE_VOLUME_CHUNKS] =
        [None; SERVICE_VOLUME_CHUNKS];
    #[cfg(not(feature = "disk-store"))]
    #[cfg(not(feature = "store-restart"))]
    let mut volume_seen = false;
    #[cfg(feature = "disk-store")]
    let mut remote_disk = None;
    // DG-4-1：每次成功挂载发布新的实例代次；旧代次的 OFD 一律 Stale。
    let mut instance_epoch: u32 = 0;
    // DG-5：Store 的 WAL 句柄与当前活动槽；段映射成功后持有到进程结束。
    let mut wal: Option<prima_runtime::recovery::RequestLog<'static>> = None;
    let mut wal_slot: u8 = 0;
    // M8：一次 `openat` 的分阶段路径暂存（OPEN / PATH* / COMMIT）。
    let mut staged = OpenStaging::EMPTY;
    // M13a：双路径/双字符串操作（rename/symlink/readlink）的暂存与最近一次链接目标。
    let mut pair = PairStaging::EMPTY;
    let mut link = LinkTarget::EMPTY;
    loop {
        let Ok(message) = runtime.receive() else {
            continue;
        };
        let tag = message.payload >> 48;
        let source_cookie = message.sender.map_or(0, |id| {
            u64::from(id.as_raw()) | (u64::from(message.sender_generation) << 32)
        });
        #[cfg(feature = "disk-store")]
        if tag == prima_runtime::device::block::ATTACH >> 48 {
            if source_cookie == manager_cookie
                && manager_cookie != 0
                && remote_disk.is_none()
                && let (Some(send), Some(buffer)) =
                    (message.capabilities[0], message.capabilities[1])
            {
                #[cfg(feature = "disk-test")]
                prima_user::disk_witness::diagnostic(20);
                remote_disk = prima_redoxfs::remote::RemoteDisk::attach(
                    TaskId::from_raw(message.payload as u32),
                    send,
                    buffer,
                )
                .ok();
            }
            #[cfg(feature = "disk-test")]
            prima_user::disk_witness::diagnostic(if remote_disk.is_some() { 21 } else { 22 });
            continue;
        }
        let from_manager = source_cookie == manager_cookie && manager_cookie != 0;
        let mut reply_peer = peer;
        let mut reply_send = send_cap;
        let mut staging_slot = 0usize;
        let mut view = vfs::View::ROOT;
        if kind == SERVICE_BEHAVIOR_STORE && vfs_ready {
            for (slot, channel) in bulk_channels.iter_mut().enumerate() {
                if channel.root.is_some()
                    && (!channel.active
                        || runtime
                            .task_cookie(TaskId::from_raw(channel.cookie as u32))
                            .ok()
                            != Some(channel.cookie))
                {
                    channel.retire(&runtime, self_cap, slot);
                }
            }
            // Reclaim dead incarnations, including a killed client that could not
            // send CLOSE. Leader destruction is guarded while workers are live.
            for i in 1..sessions.owners.len() {
                if let Some(owner) = sessions.owners[i]
                    && (if owner.cookie != 0 {
                        runtime
                            .task_cookie(TaskId::from_raw(owner.cookie as u32))
                            .ok()
                            != Some(owner.cookie)
                    } else {
                        runtime
                            .task_cookie(TaskId::from_raw(owner.parent as u32))
                            .ok()
                            != Some(owner.parent)
                    })
                {
                    let mut storage = store_backend();
                    if files.close_owner(&mut *storage, i as u8).is_ok() {
                        sessions.owners[i] = None;
                        let _ = files.set_owner_space(i as u8, 0);
                    }
                }
            }
            for slot in &mut sessions.clients {
                if let Some(client) = *slot
                    && runtime
                        .task_cookie(TaskId::from_raw(client.cookie as u32))
                        .ok()
                        != Some(client.cookie)
                {
                    let _ = runtime.cap_drop(client.reply);
                    let index = client.cookie as u32 as usize;
                    if index < MAX_CLIENTS {
                        session_policies[index] = SERVICE_ROOT_SERVICE;
                    }
                    *slot = None;
                }
            }
            // Direct v2 sessions are keyed by the client Task slot; a dead
            // opener is retired here with the same deferred-destroy retry.
            for (slot, channel) in async_direct_channels.iter_mut().enumerate() {
                if channel.root.is_some()
                    && (!channel.active
                        || runtime
                            .task_cookie(TaskId::from_raw(channel.cookie as u32))
                            .ok()
                            != Some(channel.cookie))
                {
                    channel.retire(&runtime, self_cap, AsyncChannel::direct_address(slot));
                    let _ = async_direct_store.remove(slot);
                }
            }
            // Reclaim proxy entries whose application or submitting LibOS died.
            // The owner close is retried while an I/O failure persists.
            // P3 v2 sessions reuse the same proxy index budget. A dead opener
            // is retired here; the deferred destroy keeps the segment cap when
            // the client still maps the page.
            for (index, channel) in async_channels.iter_mut().enumerate() {
                if channel.root.is_some()
                    && (!channel.active
                        || runtime
                            .task_cookie(TaskId::from_raw(channel.cookie as u32))
                            .ok()
                            != Some(channel.cookie))
                {
                    channel.retire(&runtime, self_cap, AsyncChannel::proxy_address(index));
                    let _ = async_store.remove(index);
                }
            }
            for (index, channel) in proxy_channels.iter_mut().enumerate() {
                // CLOSE may remove the proxy before the client unmaps. Retry
                // deferred destruction even if this slot is never opened again.
                if !channel.active && channel.root.is_some() {
                    channel.retire(
                        &runtime,
                        self_cap,
                        prima_user::sessions::MAX_CLIENTS + index,
                    );
                }
                let Some(entry) = proxies.entry(index).copied() else {
                    continue;
                };
                let alive = runtime.task_cookie(TaskId::from_raw(entry.app as u32)).ok()
                    == Some(entry.app)
                    && runtime
                        .task_cookie(TaskId::from_raw(entry.proxy as u32))
                        .ok()
                        == Some(entry.proxy);
                if alive {
                    continue;
                }
                channel.retire(
                    &runtime,
                    self_cap,
                    prima_user::sessions::MAX_CLIENTS + index,
                );
                async_channels[index].retire(
                    &runtime,
                    self_cap,
                    AsyncChannel::proxy_address(index),
                );
                let _ = async_store.remove(index);
                let mut storage = store_backend();
                if files.close_owner(&mut *storage, entry.owner).is_ok() {
                    sessions.release_external(entry.owner);
                    let _ = files.set_owner_space(entry.owner, 0);
                    proxies.remove(index);
                    if proxy_current.is_some_and(|(_, current, _)| current == index) {
                        proxy_current = None;
                    }
                }
            }
        }
        #[cfg(feature = "abi-joint")]
        if from_manager
            && kind == SERVICE_BEHAVIOR_STORE
            && vfs_ready
            && tag == prima_runtime::protocol::JOINT_LEDGER >> 48
        {
            let clients = sessions.clients.iter().flatten().count();
            let owners = sessions.owners.iter().flatten().count();
            let bound = proxies.iter().count();
            let pending = bulk_channels
                .iter()
                .chain(&proxy_channels)
                .filter(|c| c.root.is_some())
                .count()
                + async_direct_channels
                    .iter()
                    .chain(&async_channels)
                    .filter(|c| c.root.is_some())
                    .count()
                + usize::from(held.is_some());
            let used = wal.as_ref().expect("joint WAL").used();
            let active = files.len() + clients + owners + bound;
            let payload = message.payload
                | ((active as u64) << 8)
                | ((pending as u64) << 16)
                | ((used as u64) << 24);
            runtime.send(peer, send_cap, payload, &[]).unwrap();
            continue;
        }
        if tag == SERVICE_SESSION_ADD_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            if !from_manager || !vfs_ready {
                continue;
            }
            let (Some(reply), Some(store_send)) =
                (message.capabilities[0], message.capabilities[1])
            else {
                continue;
            };
            let cookie = runtime.send_target_cookie(reply).unwrap_or(0);
            let task = TaskId::from_raw(cookie as u32);
            let process = runtime.task_process_cookie(task).unwrap_or(0);
            let parent = runtime.task_parent_cookie(task).unwrap_or(0);
            let preparing = message.payload & SERVICE_SESSION_PREPARED_FLAG != 0;
            let parent_client = sessions.client(parent);
            let valid = !preparing
                || message.payload as u32 != 0
                    && parent_client.is_some()
                    && runtime.task_prepared(task).ok() == Some(true);
            let old = sessions.client(cookie);
            let session_policy = ((message.payload >> SERVICE_SESSION_POLICY_SHIFT)
                & SERVICE_SESSION_POLICY_MASK) as u8;
            // Store independently validates the manager-fixed policy value; an
            // unknown policy never falls back to the service root view.
            let accepted_owner = valid
                .then_some(session_policy)
                .filter(|policy| proxy::valid_session_policy(*policy))
                .and_then(|_| runtime.task_space(task).ok())
                .and_then(|space| {
                    // Prepare the filesystem view before publishing session readiness.
                    // First use creates the fixture tree, which can outlast the
                    // bounded proxy registration wait under SMP contention.
                    if session_policy != SERVICE_ROOT_SERVICE {
                        let slot = policy_views.get_mut(session_policy as usize)?;
                        if slot.is_none() {
                            *slot = Some(prepare_policy(&runtime, session_policy).ok()?);
                        }
                    }
                    sessions
                        .register(cookie, process, parent, reply, message.payload as u32)
                        .map(|owner| (owner, space))
                });
            let accepted = accepted_owner.is_some();
            if let Some((owner, space)) = accepted_owner {
                let _ = files.set_owner_space(owner, space);
                let index = task.as_raw() as usize;
                if index < MAX_CLIENTS {
                    session_policies[index] = session_policy;
                }
            }
            let status = if accepted {
                if let Some(old) = old {
                    let _ = runtime.cap_drop(old.reply);
                }
                let address = SERVICE_DATA_VA
                    + SERVICE_STAGING_BASE
                    + task.as_raw() as u64 * SESSION_WIRE_BYTES as u64;
                let _ = runtime.write_user_bytes(address, &[0; SESSION_WIRE_BYTES]);
                if runtime
                    .send(task, reply, SERVICE_SESSION_ACK_TAG, &[store_send])
                    .is_ok()
                {
                    0
                } else {
                    let _ = runtime.cap_drop(store_send);
                    SERVICE_FILE_EAGAIN
                }
            } else {
                if !preparing {
                    let _ = runtime.send(
                        task,
                        reply,
                        SERVICE_SESSION_ACK_TAG | SERVICE_FILE_EACCES,
                        &[],
                    );
                }
                let _ = runtime.cap_drop(reply);
                let _ = runtime.cap_drop(store_send);
                SERVICE_FILE_EACCES
            };
            if preparing && let Some(parent) = parent_client {
                let _ = runtime.send(
                    TaskId::from_raw(parent.cookie as u32),
                    parent.reply,
                    SERVICE_SESSION_FORK_ACK_TAG | status,
                    &[],
                );
            }
            continue;
        }
        if tag == SERVICE_SESSION_PROXY_ADD_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            let (Some(reply), Some(subject)) = (message.capabilities[0], message.capabilities[1])
            else {
                for cap in message.capabilities.into_iter().flatten() {
                    let _ = runtime.cap_drop(cap);
                }
                continue;
            };
            let proxy_cookie = runtime.send_target_cookie(reply).unwrap_or(0);
            let app_id = message.payload & 0xffff_ffff;
            let policy = ((message.payload >> 32) & 0xff) as u8;
            let app_task = TaskId::from_raw(app_id as u32);
            let app_cookie = runtime.task_cookie(app_task).unwrap_or(0);
            let process = runtime.task_process_cookie(app_task).unwrap_or(0);
            let parent = runtime.task_parent_cookie(app_task).unwrap_or(0);
            let app_space = runtime.task_space(app_task).unwrap_or(u32::MAX);
            // P2b-5：受管 gate fork 没有内核 Process 父系。主体绑定改为管理器
            // 转交的 TaskSend 能力：目标必须等于命名的活 Task，能力本身由内核
            // 保证只出现在其持有者手里。
            let target = runtime.send_target_cookie(subject).ok();
            let _ = runtime.cap_drop(subject);
            let proxy_policy = session_policies
                .get(proxy_cookie as u32 as usize)
                .copied()
                .unwrap_or(SERVICE_ROOT_SERVICE);
            // Store-side independent check: even a message that bypasses the
            // manager must present a live proxy session, the same manager-fixed
            // policy, and a TaskSend bound to the named application Task.
            // A forked child already owns the slot published by its parent's
            // reservation. Re-registration must not release that live owner.
            let reused = sessions.owner(process).is_some();
            #[cfg(feature = "abi-joint")]
            let snapshot = |table: &proxy::Table, sessions: &prima_user::sessions::Sessions| {
                let mut entries = [None; prima_runtime::protocol::MAX_PROXIES];
                for (i, entry) in table.iter() {
                    entries[i] = Some(*entry);
                }
                (entries, sessions.clients, sessions.owners)
            };
            #[cfg(feature = "abi-joint")]
            let before = snapshot(&proxies, &sessions);
            let outcome = proxy::store_proxy_add(
                &proxy::StoreProxyAddInput {
                    from_manager,
                    vfs_ready,
                    capabilities_present: true,
                    proxy_cookie,
                    proxy_policy,
                    app_cookie,
                    app_id: app_id as u32,
                    process,
                    parent,
                    policy,
                    target_cookie: target,
                },
                &mut proxies,
                &mut sessions,
                |policy| prepare_policy(&runtime, policy).is_ok(),
            );
            #[cfg(feature = "abi-joint")]
            let denial = if outcome == proxy::StoreProxyAddOutcome::Unauthorized {
                assert!(before == snapshot(&proxies, &sessions));
                assert!(sessions.client(proxy_cookie).is_some() && target == Some(proxy_cookie));
                assert!(app_cookie != 0 && app_cookie as u32 == app_id as u32);
                assert!(proxy_policy == prima_runtime::protocol::SERVICE_ROOT_NATIVE);
                // Identify the observed mismatch independently of the requested selector.
                if policy == proxy_policy {
                    assert!(app_cookie == manager_cookie && app_cookie != proxy_cookie);
                    prima_runtime::protocol::JOINT_BAD_SUBJECT
                } else {
                    assert!(
                        policy == prima_runtime::protocol::SERVICE_ROOT_LINUX
                            && app_cookie == proxy_cookie
                    );
                    prima_runtime::protocol::JOINT_BAD_POLICY
                }
            } else {
                0
            };
            if outcome == proxy::StoreProxyAddOutcome::Filtered {
                // Source/readiness filter: drop the reply capability too and
                // never enter the authorization branch.
                let _ = runtime.cap_drop(reply);
                continue;
            }
            let (index, status) = match outcome {
                proxy::StoreProxyAddOutcome::Accepted { index, owner } => {
                    let _ = files.set_owner_space(owner, app_space);
                    (Some(index), 0)
                }
                other => {
                    if let proxy::StoreProxyAddOutcome::PolicyUnavailable {
                        released_owner: Some(owner),
                    }
                    | proxy::StoreProxyAddOutcome::Unavailable {
                        released_owner: Some(owner),
                    } = other
                    {
                        let _ = files.set_owner_space(owner, 0);
                    }
                    (None, other.status())
                }
            };
            let ack = SERVICE_SESSION_ACK_TAG
                | ((index.unwrap_or(0) as u64) << SERVICE_SESSION_ACK_INDEX_SHIFT)
                | status;
            #[cfg(feature = "abi-joint")]
            let ack = ack | denial;
            if runtime
                .send(TaskId::from_raw(proxy_cookie as u32), reply, ack, &[])
                .is_err()
            {
                // Nothing was published to the client: reclaim the reservation.
                // A reused (inherited) owner belongs to the existing entry.
                if let Some(index) = index
                    && let Some(entry) = proxies.remove(index)
                    && !reused
                {
                    let mut storage = store_backend();
                    let _ = files.close_owner(&mut *storage, entry.owner);
                    sessions.release_external(entry.owner);
                    let _ = files.set_owner_space(entry.owner, 0);
                }
                let _ = runtime.cap_drop(reply);
            }
            continue;
        }
        if !from_manager {
            if kind != SERVICE_BEHAVIOR_STORE {
                for cap in message.capabilities.iter().flatten() {
                    let _ = runtime.cap_drop(*cap);
                }
                continue;
            }
            let Some(client) = sessions.client(source_cookie) else {
                continue;
            };
            reply_peer = TaskId::from_raw(client.cookie as u32);
            reply_send = client.reply;
            staging_slot = client.cookie as u32 as usize;
            let _ = files.set_owner(client.owner);
            #[cfg(feature = "abi-joint")]
            if tag == prima_runtime::protocol::JOINT_HOLD >> 48 {
                let index = (message.payload & 0xff) as usize;
                if held.is_none()
                    && proxies.entry(index).is_some_and(|e| {
                        e.proxy == client.cookie
                            && e.policy == prima_runtime::protocol::SERVICE_ROOT_NATIVE
                    })
                    && message.capabilities == [None; 2]
                {
                    held = Some((client.cookie, index, None));
                    let _ = runtime.send(reply_peer, reply_send, message.payload, &[]);
                }
                continue;
            }
            let session_policy = session_policies
                .get(staging_slot)
                .copied()
                .unwrap_or(SERVICE_ROOT_SERVICE);
            if session_policy != SERVICE_ROOT_SERVICE {
                view = match policy_views.get(session_policy as usize).copied().flatten() {
                    Some(view) => view,
                    None => match prepare_policy(&runtime, session_policy) {
                        Ok(view) => {
                            if let Some(slot) = policy_views.get_mut(session_policy as usize) {
                                *slot = Some(view);
                            }
                            view
                        }
                        // Unknown or unavailable policy view grants nothing.
                        Err(_) => vfs::View::new(vfs::FREE_PARENT),
                    },
                };
            }
            #[cfg(feature = "revoke-probe")]
            if message.payload >> 48 == prima_runtime::protocol::SERVICE_SESSION_DIAG_TAG >> 48 {
                // 7-D 测试控制：在扫描之后报告会话表占用；仅验收构建可达。
                let clients = sessions.clients.iter().flatten().count() as u64;
                let owners = sessions.owners.iter().flatten().count() as u64;
                let active = async_direct_channels
                    .iter()
                    .filter(|channel| channel.active)
                    .count() as u64;
                let payload = prima_runtime::protocol::SERVICE_SESSION_DIAG_TAG
                    | (clients << 16)
                    | (owners << 24)
                    | (active << 32);
                let _ = runtime.send(reply_peer, reply_send, payload, &[]);
                continue;
            }
            #[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
            if message.payload >> 48 == prima_runtime::protocol::SERVICE_STORE_CRASH_POINT_TAG >> 48
            {
                // DG-5 测试控制：为下一恢复批武装崩溃点并签认；仅专用验收构建。
                STORE_CRASH_POINT.store(
                    (message.payload & 0xff) as u8,
                    core::sync::atomic::Ordering::SeqCst,
                );
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    prima_runtime::protocol::SERVICE_STORE_CRASH_POINT_TAG,
                    &[],
                );
                continue;
            }
            if matches!(
                message.payload & 0xffff_0000_0000_0000,
                bulk::ASYNC_OPEN
                    | bulk::ASYNC_OPEN_RECOVERY
                    | bulk::ASYNC_DOORBELL
                    | bulk::ASYNC_CANCEL
                    | bulk::ASYNC_CLOSE
                    | bulk::ASYNC_CONFIRM
                    | bulk::ASYNC_QUERY
            ) {
                let drain = async_request(
                    &runtime,
                    self_cap,
                    &mut async_direct_store,
                    &mut async_direct_channels,
                    &mut wal,
                    AsyncChannel::direct_address,
                    message.payload & 0xffff_0000_0000_0000,
                    message.payload & 0xffff_0000_0000_0000,
                    0,
                    staging_slot,
                    client.cookie,
                    client.cookie,
                    reply_peer,
                    reply_send,
                    client.owner,
                    view,
                    message.payload,
                    message.capabilities,
                );
                if drain {
                    async_drain(
                        &runtime,
                        &mut files,
                        &mut async_direct_store,
                        &mut async_direct_channels,
                        &mut wal,
                        &mut wal_slot,
                        AsyncChannel::direct_address,
                        0,
                        self_cap,
                    );
                }
                continue;
            }
            if matches!(
                message.payload & 0xffff_0000_0000_0000,
                bulk::OPEN | bulk::SUBMIT | bulk::CLOSE
            ) {
                bulk_request(
                    &runtime,
                    self_cap,
                    &mut files,
                    &mut bulk_channels[staging_slot],
                    view,
                    client.cookie,
                    client.reply,
                    message.payload,
                    message.capabilities,
                );
                continue;
            }
            if matches!(
                message.payload & 0xffff_0000_0000_0000,
                bulk::PROXY_RESERVE | bulk::PROXY_PUBLISH | bulk::PROXY_RELEASE
            ) {
                let caps = message.capabilities;
                let kind = message.payload & 0xffff_0000_0000_0000;
                // PUBLISH carries the child's TaskSend capability; the other
                // lifecycle messages carry none.
                if kind != bulk::PROXY_PUBLISH {
                    for cap in caps.into_iter().flatten() {
                        let _ = runtime.cap_drop(cap);
                    }
                }
                let index =
                    ((message.payload >> bulk::PROXY_SLOT_SHIFT) & bulk::PROXY_SLOT_MASK) as usize;
                let entry = proxies.entry(index).copied().filter(|entry| {
                    entry.proxy == client.cookie
                        && runtime.task_cookie(TaskId::from_raw(entry.app as u32)).ok()
                            == Some(entry.app)
                });
                let mut published = 0u64;
                let value = if let Some(entry) = entry {
                    if kind == bulk::PROXY_RESERVE {
                        // Reserve a child owner from the application's own
                        // owner; the slot and OFD fork are decided by the store.
                        if let Some((owner, key)) = sessions.reserve(entry.process) {
                            if files.fork_owner(entry.owner, owner).is_ok() {
                                u64::from(key)
                            } else {
                                sessions.owners[owner as usize] = None;
                                let _ = files.set_owner_space(owner, 0);
                                0
                            }
                        } else {
                            0
                        }
                    } else if kind == bulk::PROXY_PUBLISH {
                        let child = TaskId::from_raw(
                            ((message.payload >> bulk::PROXY_CHILD_SHIFT) & 0xff) as u32,
                        );
                        let cookie = runtime.task_cookie(child).unwrap_or(0);
                        // A managed gate fork has no kernel process parent, so
                        // the presented TaskSend capability is the binding: the
                        // kernel only lets its holder derive a cap to that task.
                        let bound = caps[0].is_some_and(|cap| {
                            let target = runtime.send_target_cookie(cap).ok();
                            let _ = runtime.cap_drop(cap);
                            target == Some(cookie) && cookie != 0
                        });
                        for cap in caps[1..].iter().flatten() {
                            let _ = runtime.cap_drop(*cap);
                        }
                        let valid = bound
                            && sessions.publish(entry.process, message.payload as u32, cookie);
                        if valid {
                            // DG-3-2：子任务的内核能力空间在发布后才有任务身份。
                            let space = runtime.task_space(child).unwrap_or(u32::MAX);
                            if let Some(owner) = sessions.owner(cookie) {
                                let _ = files.set_owner_space(owner, space);
                            }
                            // The client needs the published owner to key its
                            // child session; reply bits 8..15 carry it.
                            published = u64::from(sessions.owner(cookie).unwrap_or(entry.owner));
                        }
                        u64::from(!valid)
                    } else {
                        let valid = if let Some((owner, record)) =
                            sessions.reservation(entry.process, message.payload as u32)
                        {
                            if record.cookie == 0 {
                                let mut storage = store_backend();
                                if files.close_owner(&mut *storage, owner).is_ok() {
                                    sessions.owners[owner as usize] = None;
                                    let _ = files.set_owner_space(owner, 0);
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else {
                            true // already reclaimed
                        };
                        u64::from(!valid)
                    }
                } else {
                    if kind == bulk::PROXY_PUBLISH {
                        for cap in caps.into_iter().flatten() {
                            let _ = runtime.cap_drop(cap);
                        }
                    }
                    u64::from(true)
                };
                // RESERVE reports a key; 0 is failure. PUBLISH reports the
                // published owner in bits 8..15 and 0/1 status. RELEASE reports
                // 0 success and 1 failure, matching the direct-client path.
                let status = if entry.is_some() {
                    value
                } else if kind == bulk::PROXY_RESERVE {
                    0
                } else {
                    1
                };
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    SERVICE_SESSION_FORK_ACK_TAG | (published << 8) | status,
                    &[],
                );
                continue;
            }
            if tag == SERVICE_SESSION_PROXY_SELECT_TAG >> 48 {
                for cap in message.capabilities.into_iter().flatten() {
                    let _ = runtime.cap_drop(cap);
                }
                let index = (message.payload & bulk::PROXY_SLOT_MASK) as usize;
                let selected = proxies.entry(index).copied().filter(|entry| {
                    entry.proxy == client.cookie
                        && runtime.task_cookie(TaskId::from_raw(entry.app as u32)).ok()
                            == Some(entry.app)
                });
                let status = if let Some(entry) = selected {
                    let cached = policy_views.get(entry.policy as usize).copied().flatten();
                    match cached.map(Ok).unwrap_or_else(|| {
                        prepare_policy(&runtime, entry.policy).inspect(|view| {
                            policy_views[entry.policy as usize] = Some(*view);
                        })
                    }) {
                        Ok(view) => {
                            proxy_current = Some((client.cookie, index, view));
                            let _ = files.set_owner(entry.owner);
                            0
                        }
                        Err(error) => {
                            proxy_current = None;
                            vfs_status(error)
                        }
                    }
                } else {
                    proxy_current = None;
                    SERVICE_FILE_EACCES
                };
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    SERVICE_SESSION_FORK_ACK_TAG | status,
                    &[],
                );
                continue;
            }
            if matches!(
                message.payload & 0xffff_0000_0000_0000,
                bulk::PROXY_OPEN | bulk::PROXY_SUBMIT | bulk::PROXY_CLOSE
            ) {
                let index = if tag == bulk::PROXY_SUBMIT >> 48 {
                    ((message.payload >> bulk::PROXY_SLOT_SHIFT) & bulk::PROXY_SLOT_MASK) as usize
                } else {
                    (message.payload & bulk::PROXY_SLOT_MASK) as usize
                };
                let entry = proxies.entry(index).copied().filter(|entry| {
                    entry.proxy == client.cookie
                        && runtime.task_cookie(TaskId::from_raw(entry.app as u32)).ok()
                            == Some(entry.app)
                });
                let status_tag = if tag == bulk::PROXY_OPEN >> 48 {
                    bulk::OPEN_REPLY
                } else {
                    bulk::COMPLETE
                };
                if let Some(entry) = entry {
                    let view = match policy_views.get(entry.policy as usize).copied().flatten() {
                        Some(view) => view,
                        None => match prepare_policy(&runtime, entry.policy) {
                            Ok(view) => {
                                if let Some(slot) = policy_views.get_mut(entry.policy as usize) {
                                    *slot = Some(view);
                                }
                                view
                            }
                            Err(error) => {
                                for cap in message.capabilities.iter().flatten().copied() {
                                    let _ = runtime.cap_drop(cap);
                                }
                                let _ = runtime.send(
                                    reply_peer,
                                    reply_send,
                                    status_tag | (vfs_status(error) << 32),
                                    &[],
                                );
                                continue;
                            }
                        },
                    };
                    let mut next = entry.next;
                    // Test-only one-element dispatch queue. A channel close takes
                    // effect before the saved submission goes through the same
                    // admission check as every other v1 submission.
                    #[cfg(feature = "abi-joint")]
                    if held == Some((client.cookie, index, None))
                        && message.payload
                            == bulk::PROXY_SUBMIT
                                | ((index as u64) << bulk::PROXY_SLOT_SHIFT)
                                | next
                        && message.capabilities == [None; 2]
                        && proxy_channels[index].active
                    {
                        held = Some((client.cookie, index, Some(message.payload)));
                        let _ = runtime.send(
                            reply_peer,
                            reply_send,
                            prima_runtime::protocol::JOINT_HOLD | (1 << 32) | next,
                            &[],
                        );
                        continue;
                    }

                    proxy_bulk_request(
                        &runtime,
                        self_cap,
                        &mut files,
                        &mut proxy_channels[index],
                        entry.owner,
                        view,
                        index,
                        reply_peer,
                        reply_send,
                        message.payload,
                        message.capabilities,
                        &mut next,
                    );
                    #[cfg(feature = "abi-joint")]
                    if message.payload == bulk::PROXY_CLOSE | index as u64
                        && let Some((cookie, slot, Some(submit))) = held
                        && (cookie, slot) == (client.cookie, index)
                    {
                        held = None;
                        proxy_bulk_request(
                            &runtime,
                            self_cap,
                            &mut files,
                            &mut proxy_channels[index],
                            entry.owner,
                            view,
                            index,
                            reply_peer,
                            reply_send,
                            submit,
                            [None; 2],
                            &mut next,
                        );
                    }

                    if let Some(entry) = proxies.entry_mut(index) {
                        entry.next = next;
                    }
                } else {
                    for cap in message.capabilities.into_iter().flatten() {
                        let _ = runtime.cap_drop(cap);
                    }
                    let _ = runtime.send(
                        reply_peer,
                        reply_send,
                        status_tag | (SERVICE_FILE_EACCES << 32),
                        &[],
                    );
                }
                continue;
            }
            let proxy_async = message.payload & 0xffff_0000_0000_0000;
            if matches!(
                proxy_async,
                tag if tag == bulk::ASYNC_OPEN + bulk::ASYNC_PROXY_OFFSET
                    || tag == bulk::ASYNC_OPEN_RECOVERY + bulk::ASYNC_PROXY_OFFSET
                    || tag == bulk::ASYNC_DOORBELL + bulk::ASYNC_PROXY_OFFSET
                    || tag == bulk::ASYNC_CANCEL + bulk::ASYNC_PROXY_OFFSET
                    || tag == bulk::ASYNC_CLOSE + bulk::ASYNC_PROXY_OFFSET
                    || tag == bulk::ASYNC_CONFIRM + bulk::ASYNC_PROXY_OFFSET
                    || tag == bulk::ASYNC_QUERY + bulk::ASYNC_PROXY_OFFSET
            ) {
                let async_tag = proxy_async - bulk::ASYNC_PROXY_OFFSET;
                let index =
                    ((message.payload >> bulk::PROXY_SLOT_SHIFT) & bulk::PROXY_SLOT_MASK) as usize;
                let entry = proxies.entry(index).copied().filter(|entry| {
                    entry.proxy == client.cookie
                        && runtime.task_cookie(TaskId::from_raw(entry.app as u32)).ok()
                            == Some(entry.app)
                });
                let Some(entry) = entry.filter(|_| vfs_ready) else {
                    for cap in message.capabilities.into_iter().flatten() {
                        let _ = runtime.cap_drop(cap);
                    }
                    // A missing proxy entry is already reclaimed; only CLOSE
                    // is idempotent, other operations stay EACCES.
                    let status = if async_tag == bulk::ASYNC_CLOSE {
                        async_channels[index].retire(
                            &runtime,
                            self_cap,
                            AsyncChannel::proxy_address(index),
                        );
                        let _ = async_store.remove(index);
                        0
                    } else {
                        SERVICE_FILE_EACCES
                    };
                    let _ = runtime.send(
                        reply_peer,
                        reply_send,
                        (bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET)
                            | ((index as u64) << 8)
                            | status,
                        &[],
                    );
                    continue;
                };
                // The policy view is fixed at proxy registration; cache it for
                // the OPEN that binds it to this session.
                let mut view = vfs::View::ROOT;
                if async_tag == bulk::ASYNC_OPEN || async_tag == bulk::ASYNC_OPEN_RECOVERY {
                    view = match policy_views.get(entry.policy as usize).copied().flatten() {
                        Some(view) => view,
                        None => match prepare_policy(&runtime, entry.policy) {
                            Ok(view) => {
                                if let Some(slot) = policy_views.get_mut(entry.policy as usize) {
                                    *slot = Some(view);
                                }
                                view
                            }
                            Err(error) => {
                                for cap in message.capabilities.into_iter().flatten() {
                                    let _ = runtime.cap_drop(cap);
                                }
                                let _ = runtime.send(
                                    reply_peer,
                                    reply_send,
                                    (bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET)
                                        | ((index as u64) << 8)
                                        | vfs_status(error),
                                    &[],
                                );
                                continue;
                            }
                        },
                    };
                }
                let drain = async_request(
                    &runtime,
                    self_cap,
                    &mut async_store,
                    &mut async_channels,
                    &mut wal,
                    AsyncChannel::proxy_address,
                    async_tag,
                    proxy_async,
                    bulk::ASYNC_PROXY_OFFSET,
                    index,
                    client.cookie,
                    entry.app,
                    reply_peer,
                    reply_send,
                    entry.owner,
                    view,
                    message.payload,
                    message.capabilities,
                );
                if drain {
                    async_drain(
                        &runtime,
                        &mut files,
                        &mut async_store,
                        &mut async_channels,
                        &mut wal,
                        &mut wal_slot,
                        AsyncChannel::proxy_address,
                        bulk::ASYNC_PROXY_OFFSET,
                        self_cap,
                    );
                }
                continue;
            }
            if tag == SERVICE_SESSION_PROXY_CLOSE_TAG >> 48 {
                for cap in message.capabilities.into_iter().flatten() {
                    let _ = runtime.cap_drop(cap);
                }
                let index = (message.payload & bulk::PROXY_SLOT_MASK) as usize;
                // A missing entry is already reclaimed: the application Task may
                // die before the proxy's exit close arrives, and the reaper
                // removes the entry first. A foreign entry stays EACCES.
                let status = match proxies.entry(index) {
                    Some(entry) if entry.proxy == client.cookie => {
                        proxy_channels[index].retire(
                            &runtime,
                            self_cap,
                            prima_user::sessions::MAX_CLIENTS + index,
                        );
                        async_channels[index].retire(
                            &runtime,
                            self_cap,
                            AsyncChannel::proxy_address(index),
                        );
                        let _ = async_store.remove(index);
                        if let Some(entry) = proxies.remove(index) {
                            let mut storage = store_backend();
                            let closed = files.close_owner(&mut *storage, entry.owner);
                            sessions.release_external(entry.owner);
                            let _ = files.set_owner_space(entry.owner, 0);
                            closed.map_or_else(vfs_status, |_| 0)
                        } else {
                            0
                        }
                    }
                    Some(_) => SERVICE_FILE_EACCES,
                    None => 0,
                };
                if proxy_current.is_some_and(|(_, current, _)| current == index) {
                    proxy_current = None;
                }
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    SERVICE_SESSION_FORK_ACK_TAG | status,
                    &[],
                );
                continue;
            }
            // A selected proxy slot owns the following path operations. An
            // invalid or stale selector falls back to the direct client only
            // after clearing itself.
            let owner = match proxy_current {
                Some((cookie, index, selected)) if cookie == source_cookie => {
                    match proxies.entry(index) {
                        Some(entry)
                            if runtime.task_cookie(TaskId::from_raw(entry.app as u32)).ok()
                                == Some(entry.app) =>
                        {
                            view = selected;
                            entry.owner
                        }
                        _ => {
                            proxy_current = None;
                            client.owner
                        }
                    }
                }
                _ => {
                    proxy_current = None;
                    client.owner
                }
            };
            let _ = files.set_owner(owner);
            if tag == SERVICE_SESSION_RESERVE_TAG >> 48 {
                let key = if let Some((owner, key)) = sessions.reserve(client.process) {
                    if files.fork_owner(client.owner, owner).is_ok() {
                        key
                    } else {
                        sessions.owners[owner as usize] = None;
                        let _ = files.set_owner_space(owner, 0);
                        0
                    }
                } else {
                    0
                };
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    SERVICE_SESSION_FORK_ACK_TAG | u64::from(key),
                    &[],
                );
                continue;
            }
            if tag == SERVICE_SESSION_PUBLISH_TAG >> 48 {
                let child = TaskId::from_raw((message.payload >> 32) as u8 as u32);
                let cookie = runtime.task_cookie(child).unwrap_or(0);
                let valid = runtime.task_parent_cookie(child).ok() == Some(client.process)
                    && sessions.publish(client.process, message.payload as u32, cookie);
                if valid {
                    let space = runtime.task_space(child).unwrap_or(u32::MAX);
                    if let Some(owner) = sessions.owner(cookie) {
                        let _ = files.set_owner_space(owner, space);
                    }
                }
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    SERVICE_SESSION_FORK_ACK_TAG | u64::from(!valid),
                    &[],
                );
                continue;
            }
            if tag == SERVICE_SESSION_RELEASE_TAG >> 48 {
                let valid = if let Some((owner, record)) =
                    sessions.reservation(client.process, message.payload as u32)
                {
                    if record.cookie == 0
                        || runtime
                            .task_prepared(TaskId::from_raw(record.cookie as u32))
                            .ok()
                            == Some(true)
                        || runtime
                            .task_cookie(TaskId::from_raw(record.cookie as u32))
                            .ok()
                            != Some(record.cookie)
                    {
                        let mut storage = store_backend();
                        if files.close_owner(&mut *storage, owner).is_ok() {
                            sessions.owners[owner as usize] = None;
                            let _ = files.set_owner_space(owner, 0);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    true
                }; // Already reclaimed after an observed death.
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    SERVICE_SESSION_FORK_ACK_TAG | u64::from(!valid),
                    &[],
                );
                continue;
            }
            if tag == SERVICE_SESSION_CLOSE_TAG >> 48 {
                let mut storage = store_backend();
                let status = files
                    .close_owner(&mut *storage, client.owner)
                    .map_or_else(vfs_status, |_| 0);
                let _ = runtime.send(
                    reply_peer,
                    reply_send,
                    SERVICE_SESSION_FORK_ACK_TAG | status,
                    &[],
                );
                continue;
            }
        } else {
            let _ = files.set_owner(0);
        }
        if kind == SERVICE_BEHAVIOR_STORE && vfs_ready {
            let mut wire = [0; SESSION_WIRE_BYTES];
            let address = SERVICE_DATA_VA
                + SERVICE_STAGING_BASE
                + staging_slot as u64 * SESSION_WIRE_BYTES as u64;
            let _ = runtime.read_user_bytes(address, &mut wire);
            decode_session(&wire, &mut staged, &mut pair, &mut link);
        }
        #[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
        if tag == prima_runtime::protocol::SERVICE_STORE_VOLUME_TAG >> 48 && from_manager {
            let chunk = message.payload as usize & 0xff;
            if chunk < SERVICE_VOLUME_CHUNKS
                && let Some(seg) = message.capabilities[0]
                && runtime
                    .memseg_map(
                        seg,
                        self_cap,
                        0,
                        SERVICE_VOLUME_VA + chunk as u64 * SERVICE_VOLUME_CHUNK_PAGES * 4096,
                        SERVICE_VOLUME_CHUNK_PAGES,
                        RW,
                    )
                    .is_ok()
            {
                volume_segs[chunk] = Some(seg);
            }
            continue;
        }
        // 服务端独立准入：仅 Namespace 服务可接收管理器移交的 NsResolve 副本；
        // 非管理器或非 NS 服务收到的能力一律丢弃，不能借此获得 Namespace 授权。
        if tag == SERVICE_NS_CAP_TAG >> 48 {
            let accepted = kind == SERVICE_BEHAVIOR_NS
                && from_manager
                && ns_cap.is_none()
                && message.capabilities[0].is_some();
            if accepted {
                ns_cap = message.capabilities[0];
            }
            for (index, cap) in message.capabilities.iter().flatten().enumerate() {
                if accepted && index == 0 {
                    continue;
                }
                let _ = runtime.cap_drop(*cap);
            }
        } else if tag == SERVICE_SEG_TAG >> 48 && !(from_manager && kind != SERVICE_BEHAVIOR_NS) {
            // 仅管理器可移交持久段，且 Namespace 服务不持段。
            for cap in message.capabilities.iter().flatten() {
                let _ = runtime.cap_drop(*cap);
            }
            continue;
        } else if tag == SERVICE_SEG_TAG >> 48 && from_manager {
            // SPEC-112：接管移交的持久化段并映射进**自身根**（RW）。映射失败则退回纯寄存器语义
            // （不 panic）——但那样管理器侧的内存句柄见证会落空，故失败可见。
            if let Some(seg) = message.capabilities[0]
                && runtime
                    .memseg_map(
                        seg,
                        self_cap,
                        0,
                        SERVICE_DATA_VA,
                        if kind == SERVICE_BEHAVIOR_STORE {
                            SERVICE_STORE_PAGES
                        } else {
                            1
                        },
                        RW,
                    )
                    .is_ok()
            {
                data_seg = Some(seg);
                // M8：存储服务在自己的段上格式化 rootfs；日志服务继续只用 0..8 的状态字。
                if kind == SERVICE_BEHAVIOR_STORE {
                    #[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
                    if volume_segs.iter().any(Option::is_none) {
                        continue;
                    }
                    // Load a host-built seed only for the first private volume.
                    // Existing bytes reopen with a fresh epoch; errors never mkfs.
                    let mut backend = BACKEND.lock();
                    #[cfg(feature = "disk-store")]
                    let disk = backend
                        .take()
                        .map(Backend::into_disk)
                        .or_else(|| remote_disk.take());
                    #[cfg(all(feature = "store-restart", not(feature = "disk-store")))]
                    let (disk, next_epoch_override) = {
                        let (disk, next) =
                            persistent_store_disk(&runtime, &mut backend, instance_epoch);
                        (disk, next)
                    };
                    #[cfg(not(all(feature = "store-restart", not(feature = "disk-store"))))]
                    let next_epoch_override: Option<u32> = None;
                    #[cfg(all(not(feature = "disk-store"), not(feature = "store-restart")))]
                    let disk = match backend.take() {
                        Some(previous) => Some(previous.into_disk()),
                        None if !volume_seen => {
                            volume_seen = true;
                            prima_redoxfs::guest::seeded_volume(ROOTFS_SEED).ok()
                        }
                        None => None, // A failed mount never re-seeds this instance.
                    };
                    vfs_ready = false;
                    let next_epoch = next_epoch_override.or_else(|| instance_epoch.checked_add(1));
                    if let Some(disk) = disk
                        && let Some(next_epoch) = next_epoch
                        && let Ok(mut mounted) = Backend::open(disk, vfs::InstanceEpoch(next_epoch))
                        && mounted
                            .enable_space_quota(prima_runtime::device::SpaceQuotaLimits::new(
                                prima_runtime::protocol::SERVICE_DISK_SPACE_PER_DOMAIN,
                                prima_runtime::protocol::SERVICE_DISK_SPACE_GLOBAL,
                            ))
                            .is_ok()
                    {
                        *backend = Some(mounted);
                        instance_epoch = next_epoch;
                        files.bind_instance(vfs::InstanceEpoch(instance_epoch));
                        vfs_ready = true;
                    }
                    #[cfg(feature = "disk-test")]
                    if vfs_ready {
                        prima_user::disk_witness::run(backend.as_mut().expect("mounted backend"));
                    } else {
                        prima_user::disk_witness::finish(b"FSR3|mount_error=1\n");
                    }
                    drop(backend);
                    // WAL 段在 VFS 就绪后初始化；按控制块选活动槽。
                    wal = None;
                    wal_slot = 0;
                    if vfs_ready && let Some((log, slot)) = store_wal_open(name, instance_epoch) {
                        wal = Some(log);
                        wal_slot = slot;
                    }
                }
            }
        } else if tag == SERVICE_SERVE_TAG >> 48 {
            let op = (message.payload >> SERVICE_SERVE_OP_SHIFT) & 0xff;
            let result = if op == SERVICE_SERVE_OP_ADVANCE {
                state = advance(kind, state, message.payload & 0xffff_ffff);
                // SPEC-112：落盘——推进后的状态写进移交来的段。
                if data_seg.is_some() {
                    let _ = runtime.write_user_bytes(SERVICE_DATA_VA, &state.to_le_bytes());
                }
                state
            } else if op == SERVICE_SERVE_OP_RESOLVE {
                // SPEC-111：代理一次内核 Namespace 解析——结果由**内核命名空间树**决定，非本服务的
                // 任何编译期常量。未收到 `NsResolve` 副本的服务返回哨兵（回声端点亦不可能产生句柄）。
                ns_cap.map_or(NS_RESOLVE_FAILED, |cap| resolve_namespace(&runtime, cap))
            } else {
                // SPEC-112：查询从**段**读回（而非本地寄存器）——数据路径真正经过内核管理的内存；
                // 无段的服务（Namespace）仍读本地状态，语义不变。
                if data_seg.is_some() {
                    runtime.read_user_u64(SERVICE_DATA_VA).unwrap_or(state)
                } else {
                    state
                }
            };
            let _ = runtime.send(
                reply_peer,
                reply_send,
                pack_service_reply(kind, result),
                &[],
            );
        } else if tag == SERVICE_VFS_OPEN_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M8/M9：open/stat 元数据。清空暂存路径并写入第一段字节。
            let flags =
                ((message.payload >> SERVICE_VFS_FLAGS_SHIFT) & SERVICE_VFS_FLAGS_MASK) as u8;
            let len = ((message.payload >> SERVICE_VFS_PATH_LEN_SHIFT) & 0xff) as usize;
            let start = ((message.payload >> SERVICE_VFS_START_SHIFT) & 0xff) as u8;
            let first = message.payload & SERVICE_VFS_FIRST_BYTES_MASK;
            if vfs_ready {
                pair.active = false;
                let _ = staged.begin(flags, len, start, first);
            } else {
                staged.active = false;
            }
        } else if tag == SERVICE_VFS_PATH_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            let offset = ((message.payload >> SERVICE_VFS_PATH_OFFSET_SHIFT) & 0xff) as usize;
            let bytes = message.payload & SERVICE_VFS_PATH_BYTES_MASK;
            if vfs_ready {
                if pair.active {
                    let _ = pair.append(offset, bytes);
                } else {
                    let _ = staged.append(offset, bytes);
                }
            } else {
                staged.active = false;
                pair.active = false;
            }
        } else if tag == SERVICE_VFS_COMMIT_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M8/M9：解析暂存路径。stat 只回元数据；open 成功时再分配服务端句柄。
            let reply = if vfs_ready {
                if staged.op != 0 {
                    mutate_staged(
                        &runtime,
                        &mut staged,
                        message.payload,
                        view,
                        files.charge_domain(),
                    )
                } else if staged.flags & SERVICE_VFS_FLAG_STAT as u8 != 0 {
                    stat_staged(&runtime, &mut staged, view)
                } else {
                    open_staged(&runtime, &mut staged, &mut files, view)
                }
            } else {
                pack_file_reply(SERVICE_FILE_OP_OPEN, 0, SERVICE_FILE_ENOSYS, 0)
            };
            let _ = runtime.send(reply_peer, reply_send, reply, &[]);
        } else if tag == SERVICE_VFS_STATUS_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M12b：只读句柄计数，供服务管理器在 C 退出后核对清理结果。
            let client = (message.payload >> SERVICE_VFS_STATUS_CLIENT_SHIFT) & 0xff;
            let open = files.len() as u64;
            let reply = SERVICE_VFS_STATUS_TAG
                | (client << SERVICE_VFS_STATUS_CLIENT_SHIFT)
                | (open & SERVICE_VFS_STATUS_COUNT_MASK);
            let _ = runtime.send(reply_peer, reply_send, reply, &[]);
        } else if tag == SERVICE_VFS_CHMOD_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M13b：chmod/fchmod 的路径暂存；mode 在 COMMIT 消息里携带。
            let len = ((message.payload >> SERVICE_VFS_PATH_LEN_SHIFT) & 0xff) as usize;
            let start = ((message.payload >> SERVICE_VFS_START_SHIFT) & 0xff) as u8;
            let first = message.payload & SERVICE_VFS_FIRST_BYTES_MASK;
            if vfs_ready {
                pair.active = false;
                let _ = staged.begin_chmod(len, start, first);
            } else {
                staged.active = false;
            }
        } else if tag == SERVICE_VFS_MUTATE_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M11：mkdir/unlink/rmdir 复用 OPEN/PATH/COMMIT 的分段路径传输。
            let op = ((message.payload >> SERVICE_VFS_MUTATE_OP_SHIFT) & SERVICE_VFS_MUTATE_OP_MASK)
                as u8;
            let len = ((message.payload >> SERVICE_VFS_PATH_LEN_SHIFT) & 0xff) as usize;
            let start = ((message.payload >> SERVICE_VFS_START_SHIFT) & 0xff) as u8;
            let first = message.payload & SERVICE_VFS_FIRST_BYTES_MASK;
            if vfs_ready {
                pair.active = false;
                let _ = staged.begin_mutate(op + 1, len, start, first);
            } else {
                staged.active = false;
            }
        } else if tag == SERVICE_VFS_PAIR_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M13a：双字符串操作的 OPEN（槽 0/1 的前 3 字节）。
            let op =
                ((message.payload >> SERVICE_VFS_PAIR_OP_SHIFT) & SERVICE_VFS_PAIR_OP_MASK) as u8;
            let slot = ((message.payload >> SERVICE_VFS_PAIR_SLOT_SHIFT) & 1) as u8;
            let len = ((message.payload >> SERVICE_VFS_PATH_LEN_SHIFT) & 0xff) as usize;
            let first = message.payload & SERVICE_VFS_FIRST_BYTES_MASK;
            staged.active = false;
            if op == SERVICE_VFS_PAIR_OP_READLINK as u8 {
                link = LinkTarget::EMPTY;
            }
            if !vfs_ready || !pair.begin(op, slot, len, first) {
                pair.active = false;
            }
        } else if tag == SERVICE_VFS_PAIR_COMMIT_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M13a：槽 0 的 COMMIT 只确认暂存；readlink 或槽 1 的 COMMIT 执行操作。
            let op =
                ((message.payload >> SERVICE_VFS_PAIR_OP_SHIFT) & SERVICE_VFS_PAIR_OP_MASK) as u8;
            let slot = ((message.payload >> SERVICE_VFS_PAIR_SLOT_SHIFT) & 1) as u8;
            let reply = if vfs_ready {
                match pair.commit(op, slot) {
                    Ok(false) => pack_vfs_pair_reply(op as u64, 0, 0),
                    Ok(true) => {
                        pair_staged(&runtime, &mut pair, &mut link, view, files.charge_domain())
                    }
                    Err(status) => pack_vfs_pair_reply(op as u64, status, 0),
                }
            } else {
                pair.active = false;
                pack_vfs_pair_reply(op as u64, SERVICE_FILE_EINVAL, 0)
            };
            let _ = runtime.send(reply_peer, reply_send, reply, &[]);
        } else if tag == SERVICE_VFS_LINK_READ_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M13a：readlink 目标按 3 字节分段取回。
            let offset = ((message.payload >> SERVICE_VFS_LINK_OFFSET_SHIFT) & 0xff) as usize;
            let mut status = 0u64;
            let mut bytes = 0u64;
            if offset > link.len as usize {
                status = SERVICE_FILE_EINVAL;
            } else {
                let count = (link.len as usize - offset).min(SERVICE_VFS_LINK_CHUNK);
                for index in 0..count {
                    bytes |= (link.bytes[offset + index] as u64) << (8 * index);
                }
            }
            let reply =
                SERVICE_VFS_LINK_REPLY_TAG | (status << SERVICE_VFS_LINK_OFFSET_SHIFT) | bytes;
            let _ = runtime.send(reply_peer, reply_send, reply, &[]);
        } else if tag == SERVICE_FILE_REQUEST_TAG >> 48 && kind == SERVICE_BEHAVIOR_STORE {
            // M4/M8：读/写/lseek/close 只在存储服务、且持久化段已映射后处理；否则明确拒绝。
            let response = if vfs_ready {
                file_request(&runtime, &mut files, message.payload)
            } else {
                pack_file_reply(
                    (message.payload >> SERVICE_FILE_OP_SHIFT) & 0xf,
                    (message.payload >> SERVICE_FILE_FD_SHIFT) & 0xf,
                    SERVICE_FILE_ENOSYS,
                    0,
                )
            };
            let _ = runtime.send(reply_peer, reply_send, response, &[]);
        }
        if kind == SERVICE_BEHAVIOR_STORE && vfs_ready {
            let address = SERVICE_DATA_VA
                + SERVICE_STAGING_BASE
                + staging_slot as u64 * SESSION_WIRE_BYTES as u64;
            let _ = runtime.write_user_bytes(address, &encode_session(&staged, &pair, &link));
        }
    }
}

fn open_flags(bits: u8) -> Result<OpenFlags, vfs::VfsError> {
    let bits = bits as u64;
    let access = match (bits >> SERVICE_VFS_ACCESS_SHIFT) & 3 {
        0 => AccessMode::ReadOnly,
        1 => AccessMode::WriteOnly,
        2 => AccessMode::ReadWrite,
        _ => return Err(vfs::VfsError::Invalid),
    };
    Ok(OpenFlags {
        access,
        create: bits & SERVICE_VFS_FLAG_CREATE != 0,
        exclusive: bits & SERVICE_VFS_FLAG_EXCLUSIVE != 0,
        truncate: bits & SERVICE_VFS_FLAG_TRUNC != 0,
        append: bits & SERVICE_VFS_FLAG_APPEND != 0,
        directory: bits & SERVICE_VFS_FLAG_DIRECTORY != 0,
    })
}

/// Proxy data-plane status: a full store handle table is `EMFILE`, while the
/// direct path keeps `EAGAIN` so buffer busy stays distinguishable.
fn proxy_status(error: vfs::VfsError) -> u64 {
    if error == vfs::VfsError::TooManyOpen {
        SERVICE_FILE_EMFILE
    } else {
        vfs_status(error)
    }
}

fn vfs_status(error: vfs::VfsError) -> u64 {
    match error {
        vfs::VfsError::NoEnt => SERVICE_FILE_ENOENT,
        vfs::VfsError::NotDir => SERVICE_FILE_ENOTDIR,
        vfs::VfsError::Access => SERVICE_FILE_EACCES,
        vfs::VfsError::Exist => SERVICE_FILE_EEXIST,
        vfs::VfsError::Invalid => SERVICE_FILE_EINVAL,
        vfs::VfsError::NoSpace => SERVICE_FILE_ENOSPC,
        vfs::VfsError::Unformatted => SERVICE_FILE_ENOSYS,
        vfs::VfsError::Io => SERVICE_FILE_EFAULT,
        vfs::VfsError::Loop => SERVICE_FILE_ELOOP,
        vfs::VfsError::BadHandle => SERVICE_FILE_EBADF,
        vfs::VfsError::TooManyOpen => SERVICE_FILE_EAGAIN,
        vfs::VfsError::Stale => SERVICE_FILE_ESTALE,
    }
}

/// 执行树变更；文件打开引用与目录项生命周期由 VFS 分别维护。
fn mutate_staged<T: SyscallTransport>(
    _runtime: &Runtime<T>,
    staged: &mut OpenStaging,
    commit: u64,
    view: vfs::View,
    charge_domain: u64,
) -> u64 {
    let reply = |status: u64| pack_file_reply(SERVICE_FILE_OP_OPEN, 0, status, 0);
    if !staged.active || staged.got != staged.len {
        staged.active = false;
        return reply(SERVICE_FILE_EINVAL);
    }
    let op = staged.op;
    let start = vfs::NodeId::from(staged.start);
    let len = staged.len as usize;
    staged.active = false;
    let mut storage = store_backend();
    storage.set_charge_domain(charge_domain);
    let path = &staged.path[..len];
    if op == STAGED_CHMOD {
        let mode = (commit >> SERVICE_VFS_CHMOD_MODE_SHIFT) & SERVICE_VFS_CHMOD_MODE_MASK;
        return match vfs::chmod_in(&mut *storage, view, start, path, mode as u16) {
            Ok(()) => reply(0),
            Err(error) => reply(vfs_status(error)),
        };
    }
    match op {
        STAGED_MKDIR => match vfs::mkdir_in(&mut *storage, view, start, path) {
            Ok(_) => reply(0),
            Err(error) => reply(vfs_status(error)),
        },
        STAGED_UNLINK | STAGED_RMDIR => {
            match vfs::unlink_in(&mut *storage, view, start, path, op == STAGED_RMDIR) {
                Ok(_) => reply(0),
                Err(error) => reply(vfs_status(error)),
            }
        }
        _ => reply(SERVICE_FILE_EINVAL),
    }
}

/// M8：把暂存路径交给 VFS 解析，并为成功结果分配一个服务端句柄。
fn open_staged<T: SyscallTransport>(
    _runtime: &Runtime<T>,
    staged: &mut OpenStaging,
    files: &mut OpenFiles<SERVICE_FILE_HANDLES>,
    view: vfs::View,
) -> u64 {
    let reply = |status: u64| pack_file_reply(SERVICE_FILE_OP_OPEN, 0, status, 0);
    if !staged.active || staged.got != staged.len {
        staged.active = false;
        return reply(SERVICE_FILE_EINVAL);
    }
    let flags = match open_flags(staged.flags) {
        Ok(flags) => flags,
        Err(error) => {
            staged.active = false;
            return reply(vfs_status(error));
        }
    };
    let start = vfs::NodeId::from(staged.start);
    let len = staged.len as usize;
    staged.active = false;
    let mut storage = store_backend();
    let (handle, info) = match files.open_in(&mut *storage, view, start, &staged.path[..len], flags)
    {
        Ok(opened) => opened,
        Err(error) => return reply(vfs_status(error)),
    };
    let fd = handle.0 as u64 + SERVICE_FILE_FIRST_FD;
    let Some(data) = try_pack_vfs_node(
        info.id as u64,
        info.kind.as_raw() as u64,
        info.size,
        info.mode,
    ) else {
        return reply(match files.close(&mut *storage, handle) {
            Ok(()) => SERVICE_FILE_EOVERFLOW,
            Err(error) => vfs_status(error),
        });
    };
    pack_file_reply(SERVICE_FILE_OP_OPEN, fd, 0, data)
}

/// M9：只解析暂存路径并回复元数据，不分配句柄、不做 access 检查。
fn stat_staged<T: SyscallTransport>(
    _runtime: &Runtime<T>,
    staged: &mut OpenStaging,
    view: vfs::View,
) -> u64 {
    let reply = |status: u64| pack_file_reply(SERVICE_FILE_OP_STAT, 0, status, 0);
    if !staged.active || staged.got != staged.len {
        staged.active = false;
        return reply(SERVICE_FILE_EINVAL);
    }
    let start = vfs::NodeId::from(staged.start);
    let len = staged.len as usize;
    staged.active = false;
    let mut storage = store_backend();
    let id = if len == 0 {
        match vfs::in_view(&mut *storage, view, start) {
            Ok(true) => start,
            Ok(false) => return reply(SERVICE_FILE_EACCES),
            Err(error) => return reply(vfs_status(error)),
        }
    } else {
        match vfs::resolve_in(&mut *storage, view, start, &staged.path[..len]) {
            Ok(id) => id,
            Err(error) => return reply(vfs_status(error)),
        }
    };
    let info = match vfs::metadata(&mut *storage, id) {
        Ok(node) => node,
        Err(error) => return reply(vfs_status(error)),
    };
    match try_pack_vfs_node(id as u64, info.kind.as_raw() as u64, info.size, info.mode) {
        Some(data) => pack_file_reply(SERVICE_FILE_OP_STAT, 0, 0, data),
        None => reply(SERVICE_FILE_EOVERFLOW),
    }
}

/// M13a：执行一次双路径操作（rename/symlink/readlink），返回 `PAIR_REPLY`。
///
/// 调用方已确认 VFS 可用、暂存态与 `op` 一致。`readlink` 的目标写入 `link`，供
/// 后续分段读取；失败时清空暂存态，避免半条请求留在服务里。
fn pair_staged<T: SyscallTransport>(
    _runtime: &Runtime<T>,
    pair: &mut PairStaging,
    link: &mut LinkTarget,
    view: vfs::View,
    charge_domain: u64,
) -> u64 {
    let op = pair.op as u64;
    let reply = |status: u64, data: u64| pack_vfs_pair_reply(op, status, data);
    if !pair.ready(0) {
        pair.active = false;
        return reply(SERVICE_FILE_EINVAL, 0);
    }
    let mut storage = store_backend();
    storage.set_charge_domain(charge_domain);
    let first_len = pair.lens[0] as usize;
    if op == SERVICE_VFS_PAIR_OP_READLINK {
        let id =
            match vfs::resolve_link_in(&mut *storage, view, vfs::ROOT, &pair.paths[0][..first_len])
            {
                Ok(id) => id,
                Err(error) => {
                    pair.active = false;
                    return reply(vfs_status(error), 0);
                }
            };
        let node = match vfs::read_node(&mut *storage, id) {
            Ok(node) => node,
            Err(error) => {
                pair.active = false;
                return reply(vfs_status(error), 0);
            }
        };
        if node.kind != NodeKind::Symlink {
            pair.active = false;
            return reply(SERVICE_FILE_EINVAL, 0);
        }
        let target = match vfs::read_link(&mut *storage, &node) {
            Ok(target) => target,
            Err(error) => {
                pair.active = false;
                return reply(vfs_status(error), 0);
            }
        };
        let len = node.size as usize;
        link.bytes = [0u8; SERVICE_VFS_PATH_MAX];
        link.bytes[..len].copy_from_slice(&target[..len]);
        link.len = len as u8;
        pair.active = false;
        return reply(0, len as u64);
    }
    if !pair.ready(1) {
        pair.active = false;
        return reply(SERVICE_FILE_EINVAL, 0);
    }
    let second_len = pair.lens[1] as usize;
    let status = match op {
        SERVICE_VFS_PAIR_OP_RENAME => vfs::rename_in(
            &mut *storage,
            view,
            vfs::ROOT,
            &pair.paths[0][..first_len],
            &pair.paths[1][..second_len],
        )
        .map_or_else(vfs_status, |_| 0),
        SERVICE_VFS_PAIR_OP_SYMLINK => vfs::symlink_in(
            &mut *storage,
            view,
            vfs::ROOT,
            &pair.paths[1][..second_len],
            &pair.paths[0][..first_len],
        )
        .map_or_else(vfs_status, |_| 0),
        _ => SERVICE_FILE_EINVAL,
    };
    pair.active = false;
    reply(status, 0)
}

/// 线协议编解码边界；打开对象语义在可 host 测试的 OpenFiles 中。
fn file_request<T: SyscallTransport>(
    _runtime: &Runtime<T>,
    files: &mut OpenFiles<SERVICE_FILE_HANDLES>,
    payload: u64,
) -> u64 {
    let op = (payload >> SERVICE_FILE_OP_SHIFT) & 0xf;
    let fd = (payload >> SERVICE_FILE_FD_SHIFT) & 0xf;
    let arg = payload & SERVICE_FILE_ARG_MASK;
    let reply = |status: u64, data: u64| pack_file_reply(op, fd, status, data);
    let Some(index) = fd.checked_sub(SERVICE_FILE_FIRST_FD) else {
        return reply(SERVICE_FILE_EBADF, 0);
    };
    let id = HandleId(index as usize);
    let mut storage = store_backend();
    let result = match op {
        SERVICE_FILE_OP_READ => {
            let cap = ((arg & 0xff) as usize).min(SERVICE_FILE_CHUNK as usize);
            let mut bytes = [0u8; SERVICE_FILE_CHUNK as usize];
            let count = match files.info(&mut *storage, id) {
                Ok(info) if info.kind == NodeKind::Directory => {
                    files.read_directory_bytes(&mut *storage, id, &mut bytes[..cap])
                }
                Ok(_) => files.read(&mut *storage, id, &mut bytes[..cap]),
                Err(error) => Err(error),
            };
            count.map(|count| {
                let mut data = 0u64;
                for (index, byte) in bytes[..count].iter().enumerate() {
                    data |= (*byte as u64) << (8 * index);
                }
                ((count as u64) << SERVICE_FILE_WRITE_COUNT_SHIFT) | data
            })
        }
        SERVICE_FILE_OP_WRITE => {
            let count = (((arg >> SERVICE_FILE_WRITE_COUNT_SHIFT) & 0xff) as usize)
                .min(SERVICE_FILE_CHUNK as usize);
            let mut bytes = [0u8; SERVICE_FILE_CHUNK as usize];
            for (index, byte) in bytes[..count].iter_mut().enumerate() {
                *byte = ((arg >> (8 * index)) & 0xff) as u8;
            }
            files
                .write(&mut *storage, id, &bytes[..count])
                .map(|count| count as u64)
        }
        SERVICE_FILE_OP_LSEEK => {
            let raw = (arg & SERVICE_FILE_SEEK_OFFSET_MASK) as i64;
            let offset = if raw & 0x2000_0000 != 0 {
                raw - 0x4000_0000
            } else {
                raw
            };
            let from = match (arg >> SERVICE_FILE_SEEK_WHENCE_SHIFT) & 3 {
                0 => SeekFrom::Start(offset),
                1 => SeekFrom::Current(offset),
                2 => SeekFrom::End(offset),
                _ => return reply(SERVICE_FILE_EINVAL, 0),
            };
            files.seek(&mut *storage, id, from)
        }
        SERVICE_FILE_OP_CLOSE => files.close(&mut *storage, id).map(|()| 0),
        SERVICE_FILE_OP_RESIZE | SERVICE_FILE_OP_READ_AT | SERVICE_FILE_OP_WRITE_AT => {
            prima_user::file_ops::request(files, &mut *storage, id, op, arg as u32)
        }
        _ => Err(vfs::VfsError::Invalid),
    };
    match result {
        Ok(data) => reply(0, data),
        Err(error) => reply(vfs_status(error), 0),
    }
}

/// SPEC-111：把编译期路径拷到本任务**栈上**（可读用户内存），调内核 `SYS_NS_RESOLVE`。
fn resolve_namespace<T: SyscallTransport>(runtime: &Runtime<T>, ns_cap: Capability) -> u64 {
    let path = SERVICE_RESOLVE_PATH.as_bytes();
    let mut buf = [0u8; 16];
    buf[..path.len()].copy_from_slice(path);
    let Ok(text) = core::str::from_utf8(&buf[..path.len()]) else {
        return NS_RESOLVE_FAILED;
    };
    runtime
        .namespace_resolve(ns_cap, text, NS_RESOLVE_REQUESTED)
        .map_or(NS_RESOLVE_FAILED, |cap| cap.as_raw())
}

/// SPEC-110：各基础服务的状态转移——**语义各异**（同一请求序列 → 三个互异的状态值）。
///
/// - 日志：`state += arg`（累计写入字节数）
/// - 存储：`state = (state << 8) | (arg & 0xff)`（追加低字节，像移位写入）
/// - Namespace：`state = (state << 4) ^ arg`（滚动指纹）
fn advance(kind: u64, state: u64, arg: u64) -> u64 {
    match kind {
        SERVICE_BEHAVIOR_LOG => state.wrapping_add(arg),
        SERVICE_BEHAVIOR_STORE => (state << 8) | (arg & 0xff),
        _ => (state << 4) ^ arg,
    }
}

fn idle() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    #[cfg(feature = "abi-joint")]
    {
        let rt = Runtime::x86_64();
        if let Ok(exit) = rt.dev_ioport_create(0xf4, 1) {
            let _ = rt.dev_ioport_out(exit, 0xf4, 17);
        }
    }
    idle()
}
