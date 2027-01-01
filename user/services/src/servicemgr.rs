//! SPEC-104/105/106：**ring3 服务管理器**——运行期注册表、按名解析、请求路由/转发，以及
//! **表驱动的端点创建**的宿主。
//!
//! 决策见 `docs/superpowers/specs/2026-10-13-stage4-ring3-service-manager-design.md`：把服务发现、
//! 路由与端点创建从 `init` 的手写 x86 机器码迁到本独立 ring3 任务。本映像**不含任何服务名字面量
//! 之外的对端/端点 task id**——端点与客户端都以本管理器为对端（对端 id 由创建时经入口 `r8`
//! 运行期指派），本管理器按自报消息里的名字建注册表、按客户端写入共享段的请求名解析、并把
//! `prepare` 与共享段 cap 转发给解析到的端点。
//!
//! **SPEC-105**：端点不再由 `init` 的手写汇编创建。`init` 只把建端点所需的 cap 移交本管理器
//! （父 Namespace + 每服务的代码段/栈段），本管理器按 [`SERVICE_TABLE`] 表驱动地
//! `task_create` + 映射栈；入口地址由本管理器**自行解析代码段 ELF 头的 `e_entry`** 得到。
//!
//! **SPEC-106（S4-D3）**：服务表从 2 项泛化为 [`SERVICES`] 项，新增三个**基础服务**端点
//! （日志 / Namespace / 基础存储，各为独立二进制 `prima-log`/`prima-ns`/`prima-store`）。三者与
//! `ALPHA`/`BETA` 走同一条表驱动创建路径，但不参与 wire 协商：各自向本管理器自报**存在标记**
//! （`kind` 归槽 + 每二进制相异的 40 位值），随后本管理器向三者各发一条**路由探针**并收回应答。
//! 注册名、存在标记与探针应答写回共享段，构成「三服务由本管理器按表建立、且请求路由到了正确的
//! 服务二进制」的逐字段见证。
//!
//! **SPEC-111/112（S4-D3 收口）**：本管理器另向三服务**运行期移交内核权限**——Namespace 服务收到
//! 一份 `NsResolve` 只读副本（代理 `SYS_NS_RESOLVE`）；日志/存储服务各收到一个 `SYS_MEMSEG_CREATE`
//! 铸出的**持久化 MemorySegment**（落日志/落数据）。两者的句柄写回共享段，供内核侧逐字段核验。
//!
//! **SPEC-114（S4-D4）**：服务表新增第 6 项——**用户态驱动** `prima-driver`（注册名 `ioprt`）。
//! 它与三个基础服务走同一条表驱动创建路径，但不参与 §15 的定序状态探针：本管理器
//! `SYS_DEV_IOPORT_CREATE` 铸出一个覆盖 COM1 的 `Device(IOPortRange)` Capability，经
//! `SERVICE_DEV_CAP_TAG` **运行期移交**该驱动，随后发两条受控端口请求（区间内往返 / 区间外探测），
//! 应答写回共享段供内核逐字段核验。驱动的 id 最大（末位创建）而在最小 id 优先的调度器上优先级
//! 最低，故收尾条件必须等待它的应答（见下方 ⑥ 的说明），否则它永不被调度。
//!
//! 与本映像一起构成判决性见证的，是本管理器写回**客户端共享段**固定偏移的自证字段（自身 task
//! id + 二进制标记）与解析结果——内核见证按共享段偏移读回，故「注册表/解析由独立 ring3 映像
//! 产出」是逐字节可核验的，而非仅凭 init 的回执。
//!
//! 消息处理是**顺序无关的事件循环**：客户端的 Hello 与各端点自报、done、标记与探针应答、以及
//! `init` 的建端点移交可按任意次序到达，状态齐全时才推进下一阶段。

#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![deny(unsafe_code)]

#[cfg(target_os = "none")]
use core::panic::PanicInfo;
#[cfg(feature = "store-restart")]
use prima_runtime::protocol::SERVICE_NAME_ABI_CRASH;
use prima_runtime::protocol::SERVICE_NET_REQUEST_TAG;
use prima_runtime::protocol::SERVICE_SESSION_ROUTE_TAG;
use prima_runtime::protocol::{
    SERVICE_FILE_EACCES, SERVICE_ROOT_LINUX, SERVICE_ROOT_NATIVE, SERVICE_ROOT_SERVICE,
    SERVICE_SESSION_FORK_ACK_TAG, SERVICE_SESSION_FORK_REGISTER_TAG, SERVICE_SESSION_POLICY_SHIFT,
    SERVICE_SESSION_PREPARED_FLAG, SERVICE_SESSION_PROXY_ADD_TAG,
    SERVICE_SESSION_PROXY_REGISTER_TAG,
};
use prima_runtime::protocol::{
    SERVICE_SESSION_ACK_TAG, SERVICE_SESSION_ADD_TAG, SERVICE_SESSION_REGISTER_TAG,
};
use prima_runtime::protocol::{
    STAGE5_TTY_CANCEL_ACK_TAG, STAGE5_TTY_CANCEL_TAG, STAGE5_TTY_READ_ACK_TAG,
};
// 7.1-C：仅默认配置的 tty 转发路径使用；abi-joint 由管理器直接回显。
#[cfg(not(feature = "abi-joint"))]
use prima_runtime::protocol::STAGE5_ECHO_WRITE_TAG;
use prima_runtime::{
    Capability, Error, Rights, Runtime, SyscallTransport, TaskId,
    protocol::{
        ELF_ENTRY_OFFSET, ENDPOINT_CODE_PROBE_VA, ENDPOINT_CODE_VA, ENDPOINT_STACK_VA, IOPORT_BASE,
        IOPORT_COUNT, NATIVE_APP_BAD_LENGTH, NATIVE_APP_BYTES, NATIVE_APP_CANCELLED,
        NATIVE_APP_DATA_VA, NATIVE_APP_DONE_TAG, NATIVE_APP_OK, NATIVE_APP_OP_CANCEL,
        NATIVE_APP_OP_DATA, NATIVE_APP_OP_EXECUTE, NATIVE_APP_OP_SUBMIT, NATIVE_APP_QUEUED,
        NATIVE_APP_REQUEST_TAG, SERVICE_ABI_ISOLATION_TAG, SERVICE_BEHAVIOR_ALPHA,
        SERVICE_BEHAVIOR_BETA, SERVICE_BEHAVIOR_DRIVER, SERVICE_BEHAVIOR_LOG,
        SERVICE_BEHAVIOR_NONE, SERVICE_BEHAVIOR_NS, SERVICE_BEHAVIOR_STORE, SERVICE_DEV_CAP_TAG,
        SERVICE_ECHO_ARGS_OFFSET, SERVICE_FILE_CLIENT_SHIFT, SERVICE_FILE_ENOENT,
        SERVICE_FILE_FD_SHIFT, SERVICE_FILE_OP_OPEN, SERVICE_FILE_OP_SHIFT, SERVICE_FILE_REPLY_TAG,
        SERVICE_FILE_REQUEST_TAG, SERVICE_IMAGE_DIR_HEADER, SERVICE_IMAGE_ENTRY_LEN,
        SERVICE_IMAGE_KIND_ABI_ISOLATION_CRASH, SERVICE_IMAGE_KIND_ABI_ISOLATION_FAULT,
        SERVICE_IMAGE_KIND_ABI_ISOLATION_QUOTA, SERVICE_IMAGE_KIND_ABI_ISOLATION_REVOKE,
        SERVICE_IMAGE_KIND_C_PROBE, SERVICE_IMAGE_KIND_ECHO_ARGS, SERVICE_IMAGE_KIND_LINUX,
        SERVICE_IMAGE_KIND_LINUX_MATRIX, SERVICE_IMAGE_KIND_NATIVE_APP,
        SERVICE_IMAGE_KIND_SERVICEMGR, SERVICE_IMAGE_KIND_TTY, SERVICE_IMAGE_MAGIC,
        SERVICE_MARKER_KIND_SHIFT, SERVICE_MARKER_MASK, SERVICE_MARKER_TAG, SERVICE_NAME_ABI_FAULT,
        SERVICE_NAME_ABI_QUOTA, SERVICE_NAME_ABI_REVOKE, SERVICE_NAME_ALPHA, SERVICE_NAME_BETA,
        SERVICE_NAME_DRIVER, SERVICE_NAME_LINUX_MATRIX, SERVICE_NAME_LINUX_QUOTA,
        SERVICE_NAME_LINUX_SCENARIO, SERVICE_NAME_LINUX_SHARED, SERVICE_NAME_LOG,
        SERVICE_NAME_MASK, SERVICE_NAME_NATIVE_SCENARIO, SERVICE_NAME_NS, SERVICE_NAME_OFFSET,
        SERVICE_NAME_STORE, SERVICE_NS_CAP_TAG, SERVICE_PROXY_DONE_TAG, SERVICE_SEG_TAG,
        SERVICE_SERVE_ARG_A, SERVICE_SERVE_ARG_B, SERVICE_SERVE_OP_ADVANCE,
        SERVICE_SERVE_OP_IOPORT_OOR, SERVICE_SERVE_OP_IOPORT_RW, SERVICE_SERVE_OP_QUERY,
        SERVICE_SERVE_OP_RESOLVE, SERVICE_SERVE_PROBES, SERVICE_SERVE_TAG, SERVICE_SETUP_TAG,
        SERVICE_VFS_CHMOD_TAG, SERVICE_VFS_COMMIT_CLIENT_SHIFT, SERVICE_VFS_COMMIT_TAG,
        SERVICE_VFS_LINK_CLIENT_SHIFT, SERVICE_VFS_LINK_OFFSET_SHIFT, SERVICE_VFS_LINK_READ_TAG,
        SERVICE_VFS_LINK_REPLY_TAG, SERVICE_VFS_MUTATE_TAG, SERVICE_VFS_OPEN_TAG,
        SERVICE_VFS_PAIR_COMMIT_TAG, SERVICE_VFS_PAIR_OP_MASK, SERVICE_VFS_PAIR_OP_SHIFT,
        SERVICE_VFS_PAIR_REPLY_TAG, SERVICE_VFS_PAIR_TAG, SERVICE_VFS_PATH_TAG,
        SERVICE_VFS_ROOT_PATH, SERVICE_VFS_STATUS_CLIENT_SHIFT, SERVICE_VFS_STATUS_COUNT_MASK,
        SERVICE_VFS_STATUS_TAG, SERVICE_VMA_CAP_REQUEST_TAG, SERVICE_VMA_CLIENT_SHIFT,
        SERVICE_WAKE_TAG, SERVICEMGR_HELLO_TAG, STAGE5_C_PROBE_TAG, STAGE5_TTY_ACK_TAG,
        STAGE5_TTY_LINE_MAX, STAGE5_TTY_MODE_TAG, STAGE5_TTY_READ_CHUNK,
        STAGE5_TTY_READ_COUNT_SHIFT, STAGE5_TTY_READ_MAX_SHIFT, STAGE5_TTY_READ_REPLY_TAG,
        STAGE5_TTY_READ_TAG, STAGE5_TTY_READY_TAG, STAGE5_TTY_SYNC_ACK_TAG, STAGE5_TTY_SYNC_TAG,
        STAGE5_TTY_WRITE_TAG, native_app_hash, native_app_reply, pack_file_reply,
        pack_service_name, pack_service_request, pack_vfs_pair_reply, pack_vma_cap_reply,
    },
    task::TaskSpec,
    trace::{
        EVENT_NATIVE_APP, EVENT_SERVICE_NEGOTIATED, EVENT_SERVICE_REPLY, EVENT_SERVICE_SELECTED,
        EVENT_SERVICEMGR, EVENT_STAGE5_CAPACITY, EVENT_STAGE5_CLEANUP,
    },
};
use prima_user::console::{CANCEL_SERVED, CANCEL_WAITING, Reads as TtyReads, SERVED};
#[cfg(feature = "driver-death")]
use prima_user::driver_recovery;
use prima_user::network::Network as NetState;
use prima_user::sessions::{Client as FileClient, MAX_CLIENTS};
#[cfg(feature = "driver-death")]
use prima_user::supervision::DriverSupervisor;
#[cfg(feature = "service-group")]
use prima_user::supervision::ManagerSupervisor;

/// 客户端把共享段映射到的 VA（与本进程自身根内的同一物理帧映射目标；与 `prima-user` 一致）。
const USER_SEG_VA: u64 = 0x0000_0A00_0000_7000;
const TRACE_BASE: u64 = USER_SEG_VA + prima_runtime::trace::SHARED_OFFSET;

// The service and driver handshakes together exceed one sender's IPC quota.
// EAGAIN leaves capabilities with us. Yield so local receivers can drain the
// queue, then retry only the unaccepted message, preserving transfer order.
fn send_startup(
    runtime: &Runtime<impl SyscallTransport>,
    task: TaskId,
    authority: Capability,
    payload: u64,
    caps: &[Capability],
) -> Result<(), Error> {
    for _ in 0..32 {
        match runtime.send(task, authority, payload, caps) {
            Err(Error::Again) => {
                let _ = runtime.yield_task();
            }
            result => return result,
        }
    }
    runtime.send(task, authority, payload, caps)
}

fn trace_emit(
    runtime: &Runtime<impl SyscallTransport>,
    id: u64,
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    e: u64,
) -> prima_runtime::Result<()> {
    runtime.trace_append_shared(TRACE_BASE, [id, a, b, c, d, e])
}
/// 阶段 5 片 C：经受控端口路径把见证行写到 COM1。
fn serial_puts(
    runtime: &Runtime<impl SyscallTransport>,
    cap: Capability,
    bytes: &[u8],
) -> prima_runtime::Result<()> {
    for &byte in bytes {
        runtime.dev_ioport_out(cap, IOPORT_BASE, byte)?;
    }
    Ok(())
}

fn serial_dec(
    runtime: &Runtime<impl SyscallTransport>,
    cap: Capability,
    mut value: u64,
) -> prima_runtime::Result<()> {
    let mut buf = [0u8; 20];
    let mut index = buf.len();
    loop {
        index -= 1;
        buf[index] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    serial_puts(runtime, cap, &buf[index..])
}

/// 7-A 双白名单收尾：打印原生/POSIX sbase `cat` 的 ECHO 见证与双路径结果，再从
/// QEMU 退出端口结束。Linux 侧失败或 sbase 非零退出都落入 status=1。
fn finish_whitelist(
    runtime: &Runtime<impl SyscallTransport>,
    exit_status: u64,
    echo_len: u64,
    echo_hash: u32,
    ok: bool,
) {
    if let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT) {
        let _ = serial_puts(runtime, serial, b"\r\nECHO|status=");
        let _ = serial_dec(runtime, serial, exit_status);
        let _ = serial_puts(runtime, serial, b";len=");
        let _ = serial_dec(runtime, serial, echo_len);
        let _ = serial_puts(runtime, serial, b";hash=");
        let _ = serial_dec(runtime, serial, echo_hash as u64);
        let _ = serial_puts(runtime, serial, b"\r\n");
        let _ = serial_puts(
            runtime,
            serial,
            b"S7WHL|linux=1;native=1;shared=1;proxy=1;status=",
        );
        let _ = serial_dec(runtime, serial, if ok { 0 } else { 1 });
        let _ = serial_puts(runtime, serial, b"\n");
        let _ = runtime.cap_drop(serial);
    }
    if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
        let _ = runtime.dev_ioport_out(exit, 0xf4, if ok { 16 } else { 17 });
    }
}

/// 客户端把 `PONG` 的 payload 写回共享段内的偏移（与 `prima-user`/内核一致）。
const SERVICE_REPLY_OFFSET: u64 = 64;
/// 协商结果/负例码在共享段内的偏移（与 `user/apps/src/main.rs` 一致）。
const SERVICE_NEGOTIATED_OFFSET: u64 = 128;
const SERVICE_NEGATIVES_OFFSET: u64 = 136;
const SERVICE_NEGOTIATED_B_OFFSET: u64 = 144;
const SERVICE_ALPHA_MARKER_OFFSET: u64 = 176;
const SERVICE_BETA_MARKER_OFFSET: u64 = 184;
const SERVICE_ENDPOINT_ALPHA_OFFSET: u64 = 160;
const SERVICE_ENDPOINT_BETA_OFFSET: u64 = 168;
// Retire session authority at the same lifetime boundary as the Process,
// including the final cleanup path that never returns to the receive loop.
fn reap_file_sessions(
    runtime: &Runtime<impl SyscallTransport>,
    file_sessions: &mut [Option<FileClient>; MAX_CLIENTS],
    signal_caps: &mut [Option<Capability>; MAX_CLIENTS],
    tty_reads: &mut TtyReads,
) {
    for client in file_sessions {
        if let Some(old) = *client
            && runtime
                .task_cookie(TaskId::from_raw(old.cookie as u32))
                .ok()
                != Some(old.cookie)
        {
            let _ = runtime.cap_drop(old.reply);
            if let Some(control) = signal_caps[old.cookie as u32 as usize].take() {
                let _ = runtime.cap_drop(control);
            }
            *client = None;
            for read in &mut tty_reads.slots {
                if read.is_some_and(|r| r.cookie == old.cookie) {
                    *read = None;
                }
            }
        }
    }
}

/// EXO-3H：在 servicemgr 内读回自己映射的客户端共享段偏移；内核不再解释这些偏移。
fn read_shared(runtime: &Runtime<impl SyscallTransport>, offset: u64) -> u64 {
    runtime.read_user_u64(USER_SEG_VA + offset).unwrap_or(0)
}

fn read_native_app_hash(runtime: &Runtime<impl SyscallTransport>) -> Option<u32> {
    let mut chunk = [0u8; 64];
    let mut hash = 2_166_136_261u32;
    let mut offset = 0usize;
    while offset < NATIVE_APP_BYTES {
        runtime
            .read_user_bytes(NATIVE_APP_DATA_VA + offset as u64, &mut chunk)
            .ok()?;
        for byte in chunk {
            hash = native_app_hash(hash, byte);
        }
        offset += chunk.len();
    }
    Some(hash)
}

/// 端点用户栈的页大小。
const FRAME_SIZE: u64 = 0x1000;
/// 普通服务端点的栈页数。M8 曾把 VFS 解析栈帧压回 2 页；P3-2 的 v2 会话把共享
/// `run` 帧增至约 7.9 KiB，2 页（8 KiB）在 `run` 序言处即压到只读代码页（log/ns
/// 启动页故障）。扩为 4 页（16 KiB），不放宽任何校验。
const SERVICE_STACK_PAGES: u64 = 4;
/// R4 的旧实例和接管任务在处理块请求时还要保留调用方的块缓冲区。
const BLOCK_PROBE_STACK_PAGES: u64 = 8;
/// RedoxFS open and record/compression paths need 160 KiB (observed in QEMU).
/// Both boot modes retain the public 149-page Segment and domain quotas.
const STORE_STACK_PAGES: u64 = 40;
/// P2b-4 原为场景端点/客户端统一配置 64 页。RedoxFS 接线后，基础端点
/// 使用上面的角色预算；Linux 与原生场景客户端仍保留 64 页复合请求栈。
const SCENARIO_STACK_PAGES: u64 = 64;
/// P2b-4：场景端点的栈基址放在映像最大跨度（Linux personality 约 3.2 MiB）之上，
/// 避免与 `ENDPOINT_STACK_VA` 的固定 1 MiB 槽重叠而映射失败。
const SCENARIO_STACK_VA: u64 = 0x0000_0B00_0060_0000;
/// P2b-4：Linux personality 以同样的入口 ABI 创建 guest Task，因此其结构性根
/// 必须兼有 `Derive` 与 `NsResolve`；其余场景端点仍只有 `NsResolve`。
const SCENARIO_ROOT_RIGHTS: Rights = Rights::from_bits((1 << 0) | (1 << 8));
/// C 入口栈页数：musl 的 `__libc_start_main` 与 `snprintf` 调用链合计超过 4 页；
/// 8 页容纳启动初始化与格式化路径，同时把映射条目控制在新的 vspace 预算内。
const C_STACK_PAGES: u64 = 8;
/// M3b/M9：C 任务的匿名内存 arena（96 页 RW），与栈**同一 Segment** 的不同偏移。
///
/// 适配层按固定 VA bump 分配（首 40 页 brk、其余 56 页 mmap），因此映射必须在任务运行
/// 前就位。与栈合并创建可复用同一次 `memseg_create`——C 探针运行期的容量快照已是
/// segment 41/48、audit 757/768，不能为堆再增一次审计与段槽。
/// **M9**：从 64 页扩到 96 页——sbase `ls` 启动时按 `PATH_MAX` 分配 64 KiB 的 visited
/// 表，64 页布局的 16 页 brk 无法容纳；brk 扩到 40 页，mmap 区保留 56 页供 140000
/// 字节的独立映射。该常量必须与 `prima_syscall.c` 的 `PRIMA_HEAP_VA/PRIMA_HEAP_PAGES`
/// 一致。
const C_HEAP_VA: u64 = 0x0000_0C00_0000_0000;
const C_HEAP_PAGES: u64 = 96;
/// 只读 + 可写映射权（`SegMapR|SegMapW`）。
const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
/// 段 cap 的子集：`SegMapR|SegMapW` + `Derive`（`memseg_map` 前置要求段 cap 含 `Derive`）。
const RW_DERIVE: Rights = Rights::from_bits((1 << 0) | (1 << 1) | (1 << 2));
/// 段 cap 的子集：`SegMapR` + `Derive`（交给 init 映射只读）。
const R_DERIVE: Rights = Rights::from_bits((1 << 0) | (1 << 1));
/// 只读映射权（`SegMapR`）——自解 ELF 入口与 endpoint 令牌用。
const R_ONLY: Rights = Rights::from_bits(1 << 1);

/// ELF64 头/程序头字段偏移（相对 ELF 基址）。
const ELF_PHOFF: u64 = 32;
const ELF_PHENTSIZE: u64 = 54;
const ELF_PHNUM: u64 = 56;
const ELF_PH_SIZE: u64 = 56;
const PT_LOAD: u32 = 1;
const PF_W: u32 = 2;
/// 私有数据段的临时映射 VA（远高于探测映射，避免与任何端点/用户段相交）。
const DATA_PROBE_VA: u64 = 0x0000_0A20_0000_0000;
/// 单个 ELF 支持的可写 `PT_LOAD` 数（固定探针与 musl 程序都远小于此）。
const WRITABLE_SEGMENTS: usize = 4;

/// ELF 中一个可写 `PT_LOAD` 的页对齐范围。
#[derive(Clone, Copy)]
struct WritableSegment {
    /// 页对齐起始（相对 ELF 基址）。
    start: u64,
    pages: u64,
    /// 段内首字节在映像中的 VA：装载器按 vaddr 打包并已应用相对重定位，
    /// 故复制源和目标都必须以 vaddr 定位，不能用 ELF `p_offset`。
    vaddr: u64,
    /// 非 BSS 字节数（`p_filesz`）；其余部分由新段清零。
    file_size: u64,
}
/// 端点初始帧 `initial_cap0` 的权利（仅 `TaskSend`；指向本管理器）。
const TASK_SEND_RIGHTS: Rights = Rights::from_bits(1 << 5);
/// M4：绑定到 Namespace 路径的文件访问令牌。`NsResolve` 要求被绑定项含 `Derive`
/// 才能派生子集，故令牌本身除 `TaskSend` 外必须带 `Derive`。
const TASK_SEND_DERIVE: Rights = Rights::from_bits((1 << 0) | (1 << 5));
/// 新端点结构性根的 Namespace 权利（仅 `NsResolve`）。
const NS_RESOLVE_RIGHTS: Rights = Rights::from_bits(1 << 8);
/// DG-5-4b-3d：监督者只持销毁权（`GroupDestroy`，位 35；G1-e）。
#[cfg(feature = "service-group")]
const GROUP_DESTROY_RIGHTS: Rights = Rights::from_bits(1 << 35);
/// M10：交给 C 任务的 arena 映射授权（`Derive|SegMapR|SegMapW`，不含 `SegMapX`）。
/// 只允许对同一 Segment 重映射/改权，不允许执行，也不含 `SegDestroy`。
const ARENA_MAP_RIGHTS: Rights = Rights::from_bits((1 << 0) | (1 << 1) | (1 << 2));

/// 端点自报 id 的消息 tag（高 16 位；与 `prima-runtime::protocol`/内核一致）。
const SERVICE_ID_TAG: u64 = 0x5EC1_0000_0000_0000;
/// 端点完成协商的消息 tag。
const SERVICE_DONE_TAG: u64 = 0x5EC2_0000_0000_0000;
/// 转发 `prepare` 的消息 tag；payload 低 8 位携带路由到的行为码。
const SERVICE_PREPARE_TAG: u64 = 0x5EC3_0000_0000_0000;
/// 应答客户端的 payload（`"PONG"` ‖ opcode ‖ request_id；与内核 `SERVICE_REPLY_WORD` 一致）。
const SERVICE_REPLY_WORD: u64 = 0x0003_8001_474E_4F50;
/// 未注册名（解析拒绝负例的目标）。
const SERVICE_NAME_UNKNOWN: u64 = pack_service_name(b"ghost");

/// 管理器 → init 的控制消息 tag（`0x5E56` 是存活自报；以下三条互异、且与端点 tag 不相交）。
const SERVICEMGR_WAKE_TAG: u64 = 0x5E57_0000_0000_0000;
const SERVICEMGR_SEG_TAG: u64 = 0x5E58_0000_0000_0000;
const SERVICEMGR_FINISH_TAG: u64 = 0x5E59_0000_0000_0000;
const SERVICEMGR_ABI_RELEASE_TAG: u64 = 0x5E64_0000_0000_0000;

/// 本映像编译进二进制的标记（见证按共享段偏移读回，证明字段来自**本独立映像**）。
const SERVICEMGR_BINARY_MARKER: u64 = 0x5345_5256_4D47_5203;

/// 管理器写回客户端共享段的固定偏移（内核 `user.rs` 侧同款）。
const OFF_SERVICEMGR_ID: u64 = 192;
const OFF_SERVICEMGR_MARKER: u64 = 200;
const OFF_RESOLVED: u64 = 208;
const OFF_UNKNOWN: u64 = 216;
const OFF_DONE_BETA: u64 = 224;
const OFF_REG_A_NAME: u64 = 232;
const OFF_REG_B_NAME: u64 = 240;
const OFF_BETA_SELF: u64 = 248;
const OFF_DONE_ALPHA: u64 = 256;
const OFF_CLIENT_ID: u64 = 264;
/// SPEC-105：见证管理器**确实创建了**端点及其收到的建端点参数。
const OFF_MGR_CREATED: u64 = 272;
const OFF_MGR_TOKEN: u64 = 280;
const OFF_MGR_MANAGER: u64 = 288;
/// SPEC-105：两个端点自解出的 ELF 入口（load_base 相对值），证明入口来自**本管理器的解析**。
const OFF_MGR_ENTRY_A: u64 = 304;
const OFF_MGR_ENTRY_B: u64 = 312;
/// SPEC-106：三个基础服务的 (id, 存在标记, 探针应答)，各占 8 B；以及已应答的基础服务数。
const OFF_LOG_ID: u64 = 320;
const OFF_LOG_MARK: u64 = 328;
const OFF_NS_ID: u64 = 336;
const OFF_NS_MARK: u64 = 344;
const OFF_STORE_ID: u64 = 352;
const OFF_STORE_MARK: u64 = 360;
const OFF_SERVICES: u64 = 368;
/// SPEC-110：每个基础服务的**定序状态见证**占 3 槽（推进 A / 推进 B / 查询），共 24 B。
const OFF_LOG_REPLY: u64 = 376;
const OFF_NS_REPLY: u64 = 400;
const OFF_STORE_REPLY: u64 = 424;
/// SPEC-111：Namespace 服务**代理解析**的内核返回句柄（第 4 条应答，单独一槽）。
const OFF_NS_RESOLVED: u64 = 448;
/// SPEC-112（S4-D3 收口）：日志/存储服务的**持久化段**内核句柄（管理器 `SYS_MEMSEG_CREATE` 铸出，
/// 运行期移交服务）。内核侧据此核验「确为活的内核 Segment 对象」。
const OFF_LOG_SEG: u64 = 456;
const OFF_STORE_SEG: u64 = 464;
/// SPEC-114（S4-D4）：用户态驱动的 (id, 存在标记, 内核设备句柄)；受控端口的两条应答各占 8 B。
const OFF_DRIVER_ID: u64 = 472;
const OFF_DRIVER_MARK: u64 = 480;
const OFF_DRIVER_DEV: u64 = 488;
const OFF_DRIVER_REPLY: u64 = 496;

/// 服务表条目数（`ALPHA`/`BETA` + 日志/Namespace/存储三个基础服务 + SPEC-114 的用户态驱动）。
const SERVICES: usize = 6;
/// 基础服务的表下标起点（`SERVICE_BEHAVIOR_LOG` = 3 ⇒ 下标 2）。
const BASE_FIRST: usize = 2;
const LOG_SLOT: usize = BASE_FIRST;
const STORE_SLOT: usize = BASE_FIRST + 2;
/// Store 控制段页数（状态 + staging + 切换控制块 + 两个 WAL 槽）。
#[cfg(not(all(feature = "store-restart", feature = "service-supervisor")))]
const STORE_SEGMENT_PAGES: u64 = 26;
/// DG-5-4e：持久卷由 3 个 128 页 Segment 组成，管理器保留根能力并派生移交。
#[cfg(feature = "store-restart")]
const STORE_VOLUME_CHUNKS: usize = 3;
#[cfg(all(feature = "store-restart", not(feature = "service-supervisor")))]
const STORE_VOLUME_CHUNK_PAGES: u64 = 128;
/// SPEC-114：**基础服务**（日志/Namespace/存储）的表项数——§15 的定序状态探针**只打这三个**，
/// 用户态驱动走自己的受控端口握手。
const BASE_COUNT: usize = 3;
/// SPEC-111：Namespace 服务的表下标（`SERVICE_BEHAVIOR_NS` = 4 ⇒ 下标 3）——三个基础服务里唯一
/// 代理内核机制者，故比其余两个**多一条**代理解析请求。
const NS_SLOT: usize = 3;
/// SPEC-114：用户态驱动的表下标（`SERVICE_BEHAVIOR_DRIVER` = 6 ⇒ 下标 5）。
const DRIVER_SLOT: usize = 5;
/// 7-G / 7-F：driver-death 监督槽位（沿用 BETA 表下标 1，独立于 DRIVER_SLOT）。
#[cfg(feature = "driver-death")]
const DRIVER_DEATH_SLOT: usize = 1;

/// 7-G / R4：独立接管驱动任务（epoch 2）的状态。阶段 1 只做绑定/停止确认并上报
/// Prepared；只有监督者给出 `Bind { epoch: 2 }` 后才下发激活许可并等待 Done。
#[cfg(feature = "driver-death")]
#[derive(Clone, Copy)]
enum DriverTakeover {
    AwaitingPrepared {
        worker_id: TaskId,
        worker_cookie: u64,
        send: Capability,
        old_cookie: u64,
        old_head: u16,
        old_domain_id: u16,
        manager_cookie: u64,
        expected_dma: [u64; 5],
        pins: [u64; 5],
        pins_seen: u8,
        guard_reported: bool,
        guard_mask_ok: bool,
        deadline_ticks: u64,
    },
    AwaitingDone {
        worker_id: TaskId,
        worker_cookie: u64,
        send: Capability,
        old_cookie: u64,
        old_head: u16,
        old_domain_id: u16,
        new_domain_id: u16,
        retries: u32,
        reset_confirmed: bool,
        reuse_gate: driver_recovery::ReuseGate,
        expected_dma: [u64; 5],
        new_phys: [u64; 5],
        deadline_ticks: u64,
    },
    /// R4：替代服务 epoch 2 已就绪并保持新设备存活，等待外部应用请求/关闭。
    #[allow(dead_code)]
    Serving { deadline_ticks: u64 },
}

#[cfg(feature = "driver-death")]
fn driver_error_code(error: Error) -> u64 {
    match error {
        Error::Again => 1,
        Error::Denied => 2,
        Error::NotFound => 3,
        Error::InvalidInput => 4,
        Error::InvalidResponse => 5,
        Error::ResourceExhausted => 6,
        Error::Transport(_) => 7,
        Error::Fault => 8,
        Error::MalformedCapability => 9,
        Error::AlreadyExists => 10,
        Error::NotDirectory => 11,
        Error::Unsupported => 12,
        Error::Interrupted => 13,
        Error::UnknownErrno(code) => 100u64.saturating_add_signed(code),
    }
}

/// R3：接管失败/中断时登记隔离归属、占用与终态（不把保留的旧段记作已释放）。
/// 管理器失败后保留结算记录，为同一路径的后续处置与诊断提供可查询终态。
#[cfg(feature = "driver-death")]
fn driver_isolate_guards(
    runtime: &Runtime<impl SyscallTransport>,
    settlement: &mut driver_recovery::SettlementLedger,
    guards: &driver_recovery::GuardSettlement,
    owner: driver_recovery::IsolationOwner,
) {
    let record =
        driver_recovery::isolate_settlement(settlement, guards, DRIVER_DEATH_SLOT as u8, 1, owner);
    driver_recovery::diag_value(runtime, b"settle_state", record.disposition.code());
    driver_recovery::diag_value(runtime, b"settle_owner", record.owner.code());
    // Two bits per slot, slot zero in the least significant bits.
    let slots = record
        .slots
        .iter()
        .rev()
        .fold(0u64, |bits, state| (bits << 2) | *state as u64);
    driver_recovery::diag_value(runtime, b"settle_slots", slots);
    driver_recovery::diag_value(runtime, b"settle_remaining", u64::from(record.remaining));
    driver_recovery::diag_value(runtime, b"settle_destroyed", u64::from(record.destroyed));
    driver_recovery::diag_value(runtime, b"settle_dropped", u64::from(record.dropped));
    if let Some(step) = record.last_failed_step {
        driver_recovery::diag_value(runtime, b"settle_step", u64::from(step));
    }
}

#[cfg(feature = "driver-death")]
fn driver_takeover_expired(
    state: &Option<DriverTakeover>,
    now_ticks: Option<u64>,
    polls: u32,
) -> bool {
    match state {
        Some(DriverTakeover::AwaitingPrepared { deadline_ticks, .. })
        | Some(DriverTakeover::AwaitingDone { deadline_ticks, .. })
        | Some(DriverTakeover::Serving { deadline_ticks }) => {
            driver_recovery::takeover_expired(now_ticks, *deadline_ticks, polls)
        }
        None => false,
    }
}

/// 以 BETA 代码段创建独立接管驱动任务（不同 TaskSpec.name 角色标记与新的完整
/// Task cookie）；无空闲 id 时允许复用 Dead 槽（新 generation 使旧 token 失效），
/// 不扩容 MAX_TASKS 预算。
#[cfg(feature = "driver-death")]
fn driver_death_spawn_worker(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: &Capability,
    parent_ns: Capability,
    spec: Pending,
    group: Option<Capability>,
) -> Option<(TaskId, u64, Capability)> {
    let mut spec = spec;
    spec.name = driver_recovery::TAKEOVER_WORKER_NAME;
    let mut created = [false; SERVICES];
    let (_token, manager, _entry, _stack, _data) = create_service(
        runtime,
        self_cap,
        parent_ns,
        &spec,
        DRIVER_SLOT,
        &mut created,
        false,
        None,
        cfg!(feature = "driver-death-r4").then_some((BLOCK_PROBE_STACK_PAGES, ENDPOINT_STACK_VA)),
        None,
        group,
        true,
    )?;
    let cookie = runtime.send_target_cookie(manager).ok()?;
    if cookie == 0 {
        return None;
    }
    let send = runtime.cap_derive(manager, TASK_SEND_RIGHTS).ok()?;
    Some((TaskId::from_raw(cookie as u32), cookie, send))
}

#[cfg(feature = "driver-death")]
fn driver_takeover_on_worker_message(
    runtime: &Runtime<impl SyscallTransport>,
    supervisor: &mut DriverSupervisor,
    state: &mut Option<DriverTakeover>,
    guards: &mut driver_recovery::GuardSettlement,
    settlement: &mut driver_recovery::SettlementLedger,
    source_cookie: u64,
    payload: u64,
) -> bool {
    let Some(current) = *state else {
        return false;
    };
    match current {
        DriverTakeover::AwaitingPrepared {
            worker_id,
            worker_cookie,
            send,
            old_cookie,
            old_head,
            old_domain_id,
            manager_cookie,
            expected_dma,
            pins,
            pins_seen,
            guard_reported,
            guard_mask_ok,
            deadline_ticks,
        } => {
            if source_cookie != worker_cookie {
                return false;
            }
            if let Some((mask, count)) = driver_recovery::decode_guard_report(payload) {
                let ok = mask == 0x1f && count == 5;
                driver_recovery::diag_value(
                    runtime,
                    b"guards_ready",
                    (u64::from(count) << 8) | u64::from(mask),
                );
                *state = Some(DriverTakeover::AwaitingPrepared {
                    worker_id,
                    worker_cookie,
                    send,
                    old_cookie,
                    old_head,
                    old_domain_id,
                    manager_cookie,
                    expected_dma,
                    pins,
                    pins_seen,
                    guard_reported: true,
                    guard_mask_ok: ok,
                    deadline_ticks,
                });
                return true;
            }
            if let Some((index, phys)) = driver_recovery::decode_guard_phys(payload) {
                driver_recovery::diag_value(runtime, b"gphys", (u64::from(index) << 48) | phys);
                return true;
            }
            if let Some((index, phys)) = driver_recovery::decode_pins(payload)
                && usize::from(index) < 5
            {
                let mut updated = pins;
                updated[usize::from(index)] = phys;
                let seen = pins_seen | (1 << index);
                if seen == 0x1f {
                    driver_recovery::diag_pages(runtime, b"pins", &updated);
                    if updated != expected_dma {
                        driver_recovery::diag_flag(runtime, b"pin_mismatch");
                        let _ = runtime.send(
                            worker_id,
                            send,
                            driver_recovery::DRIVER_DEATH_ABORT_TAG,
                            &[],
                        );
                        driver_isolate_guards(
                            runtime,
                            settlement,
                            guards,
                            driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                        );
                        let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                        *state = None;
                        return true;
                    }
                }
                *state = Some(DriverTakeover::AwaitingPrepared {
                    worker_id,
                    worker_cookie,
                    send,
                    old_cookie,
                    old_head,
                    old_domain_id,
                    manager_cookie,
                    expected_dma,
                    pins: updated,
                    pins_seen: seen,
                    guard_reported,
                    guard_mask_ok,
                    deadline_ticks,
                });
                return true;
            }
            if let Some((readback, new_domain_id, retries, pending_seen)) =
                driver_recovery::decode_prepared(payload)
            {
                if !guard_reported || !guard_mask_ok || pins_seen != 0x1f || pins != expected_dma {
                    driver_recovery::diag_flag(runtime, b"guard_not_ready");
                    let _ = runtime.send(
                        worker_id,
                        send,
                        driver_recovery::DRIVER_DEATH_ABORT_TAG,
                        &[],
                    );
                    driver_isolate_guards(
                        runtime,
                        settlement,
                        guards,
                        driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                    );
                    let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                    *state = None;
                    return true;
                }
                let evidence = driver_recovery::DmaInvalidationEvidence::released(pending_seen);
                let permitted = driver_recovery::confirm_takeover(
                    supervisor,
                    DRIVER_DEATH_SLOT,
                    1,
                    readback,
                    evidence,
                );
                if let Ok(epoch) = permitted {
                    // 仅在监督许可真正成立后输出成功见证；失败不输出 rebind/reset/permit。
                    driver_recovery::witness(runtime, b"DRVDEATH|rebind=1");
                    driver_recovery::witness(runtime, b"DRVDEATH|reset=1");
                    driver_recovery::witness(runtime, b"DRVTAKEOVER|permit=1");
                    let mut reuse_gate = driver_recovery::ReuseGate::new(1, old_cookie);
                    let gate_ok = reuse_gate.confirm_from_evidence(readback, evidence).is_ok()
                        && driver_recovery::bind_authorized_instance(
                            &mut reuse_gate,
                            epoch,
                            worker_cookie,
                            old_cookie,
                            manager_cookie,
                        )
                        .is_ok();
                    let now = driver_recovery::now_ms(runtime);
                    if !gate_ok
                        || supervisor
                            .bind_instance(DRIVER_DEATH_SLOT, epoch, worker_cookie, now)
                            .is_err()
                    {
                        driver_recovery::diag_flag(runtime, b"bind_refused");
                        let _ = runtime.send(
                            worker_id,
                            send,
                            driver_recovery::DRIVER_DEATH_ABORT_TAG,
                            &[],
                        );
                        driver_isolate_guards(
                            runtime,
                            settlement,
                            guards,
                            driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                        );
                        let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                        *state = None;
                        return true;
                    }
                    driver_recovery::witness(runtime, b"DRVTAKEOVER|bound=1");
                    if cfg!(feature = "driver-manager-loss")
                        && !cfg!(feature = "driver-manager-settle")
                    {
                        // Fault injection: no ACTIVATE or ABORT will wake the worker.
                        driver_recovery::witness(runtime, b"DRVLOSS|before_activate=1");
                        if let Ok(me) = runtime.self_capability() {
                            let _ = runtime.task_destroy(me);
                        }
                        driver_recovery::diag_flag(runtime, b"manager_destroy_failed");
                        return true;
                    }
                    let activate = driver_recovery::activate_payload(
                        old_head,
                        driver_recovery::OLD_QUEUE_GENERATION,
                        epoch,
                    );
                    let mut activate_error = Some(Error::Again);
                    for _ in 0..4096 {
                        match runtime.send(worker_id, send, activate, &[]) {
                            Ok(()) => {
                                activate_error = None;
                                break;
                            }
                            Err(Error::Again) => {
                                activate_error = Some(Error::Again);
                                let _ = runtime.yield_task();
                            }
                            Err(error) => {
                                activate_error = Some(error);
                                break;
                            }
                        }
                    }
                    if let Some(error) = activate_error {
                        driver_recovery::diag_flag(runtime, b"activate_failed");
                        driver_recovery::diag_value(
                            runtime,
                            b"activate_err",
                            driver_error_code(error),
                        );
                        driver_isolate_guards(
                            runtime,
                            settlement,
                            guards,
                            driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                        );
                        let _ = supervisor.on_instance_death(
                            DRIVER_DEATH_SLOT,
                            epoch,
                            worker_cookie,
                            now,
                        );
                        let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                        *state = None;
                        return true;
                    }
                    let deadline_ticks = driver_recovery::ticks_now(runtime)
                        .saturating_add(driver_recovery::TAKEOVER_TIMEOUT_TICKS);
                    *state = Some(DriverTakeover::AwaitingDone {
                        worker_id,
                        worker_cookie,
                        send,
                        old_cookie,
                        old_head,
                        old_domain_id,
                        new_domain_id,
                        retries,
                        reset_confirmed: readback == 0,
                        reuse_gate,
                        expected_dma,
                        new_phys: [0u64; 5],
                        deadline_ticks,
                    });
                    driver_recovery::diag_value(runtime, b"activate", 1);
                } else {
                    if readback != 0 {
                        driver_recovery::diag_flag(runtime, b"reset=0");
                    }
                    driver_recovery::diag_flag(runtime, b"permit_refused");
                    let _ = runtime.send(
                        worker_id,
                        send,
                        driver_recovery::DRIVER_DEATH_ABORT_TAG,
                        &[],
                    );
                    driver_isolate_guards(
                        runtime,
                        settlement,
                        guards,
                        driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                    );
                    let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                    *state = None;
                }
                true
            } else if let Some(reason) = driver_recovery::decode_prepare_failed(payload) {
                driver_recovery::diag_flag(runtime, b"worker_failed");
                if reason == 3 {
                    driver_recovery::diag_flag(runtime, b"guard_cap_missing");
                }
                driver_isolate_guards(
                    runtime,
                    settlement,
                    guards,
                    driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                );
                let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                *state = None;
                true
            } else {
                false
            }
        }
        DriverTakeover::AwaitingDone {
            worker_id: _worker_id,
            worker_cookie,
            send: _send,
            old_cookie,
            old_head,
            old_domain_id,
            new_domain_id,
            retries,
            reset_confirmed,
            reuse_gate,
            expected_dma,
            new_phys,
            deadline_ticks,
        } => {
            if source_cookie != worker_cookie {
                return false;
            }
            if let Some(stage) = driver_recovery::decode_stage(payload) {
                driver_recovery::diag_value(runtime, b"stage", u64::from(stage));
                return true;
            }
            if let Some((mask, count)) = driver_recovery::decode_guard_report(payload) {
                driver_recovery::diag_value(
                    runtime,
                    b"guards",
                    (u64::from(count) << 8) | u64::from(mask),
                );
                return true;
            }
            if let Some((index, phys)) = driver_recovery::decode_guard_phys(payload) {
                driver_recovery::diag_value(runtime, b"gphys2", (u64::from(index) << 48) | phys);
                return true;
            }
            if let Some((index, phys)) = driver_recovery::decode_dma_phys(payload)
                && usize::from(index) < 5
            {
                let mut updated = new_phys;
                updated[usize::from(index)] = phys;
                let first_complete =
                    new_phys.contains(&0) && updated.iter().all(|value| *value != 0);
                *state = Some(DriverTakeover::AwaitingDone {
                    worker_id: _worker_id,
                    worker_cookie,
                    send: _send,
                    old_cookie,
                    old_head,
                    old_domain_id,
                    new_domain_id,
                    retries,
                    reset_confirmed,
                    reuse_gate,
                    expected_dma,
                    new_phys: updated,
                    deadline_ticks,
                });
                if first_complete {
                    driver_recovery::diag_pages(runtime, b"new_dma", &updated);
                }
                return true;
            }
            let Some((activated, read_ok, closed, verdict, did, qgen)) =
                driver_recovery::decode_done(payload)
            else {
                return false;
            };
            if read_ok {
                driver_recovery::witness(runtime, b"DRVDEATH|read=1");
            }
            let late_ok = driver_recovery::late_completion_rejected(verdict);
            if late_ok {
                driver_recovery::witness(runtime, b"DRVDEATH|late=1");
            }
            let gate_ok = reuse_gate.proof().reusable()
                && reuse_gate.accepts_submission(2, worker_cookie)
                    == driver_recovery::SubmitVerdict::Accept;
            let done = activated
                && reset_confirmed
                && read_ok
                && late_ok
                && closed
                && did == new_domain_id
                && gate_ok
                && qgen != 0
                && new_phys.iter().enumerate().all(|(i, p)| {
                    *p != 0 && !expected_dma.contains(p) && !new_phys[..i].contains(p)
                });
            let now = driver_recovery::now_ms(runtime);
            // The worker reported reset and unregister. The kernel also
            // refuses segment destruction while any DMA mapping remains.
            // R3: failed/partial reclaim is retried on the same path within a
            // bound and ends in a recorded Isolated terminal, never "released".
            let reclaimed = if done {
                let settled = driver_recovery::settle_guards(
                    guards,
                    settlement,
                    runtime,
                    DRIVER_DEATH_SLOT as u8,
                    1,
                    driver_recovery::IsolationOwner::Manager,
                );
                if settled {
                    driver_recovery::witness(runtime, b"DRVTAKEOVER|reclaimed=5");
                } else {
                    driver_isolate_guards(
                        runtime,
                        settlement,
                        guards,
                        driver_recovery::IsolationOwner::Manager,
                    );
                }
                settled
            } else {
                let owner = if closed {
                    driver_recovery::IsolationOwner::Manager
                } else {
                    driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie)
                };
                driver_isolate_guards(runtime, settlement, guards, owner);
                false
            };
            let passed =
                reclaimed && supervisor.on_instance_ready(DRIVER_DEATH_SLOT, 2, worker_cookie, now);
            if passed {
                driver_recovery::witness(runtime, b"DRVDEATH|done=1");
            } else {
                driver_recovery::diag_flag(runtime, b"not_done");
                let _ = supervisor.on_instance_death(DRIVER_DEATH_SLOT, 2, worker_cookie, now);
                let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
            }
            driver_recovery::diag_takeover(
                runtime,
                old_domain_id,
                new_domain_id,
                old_head,
                qgen,
                retries,
                old_cookie,
                worker_cookie,
            );
            *state = None;
            // The probe killed BETA before normal service registration. Finish
            // only after the supervisor decision and all trace records.
            if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
                let _ = runtime.dev_ioport_out(exit, 0xf4, if passed { 16 } else { 17 });
            }
            true
        }
        DriverTakeover::Serving { .. } => false,
    }
}

/// R4：同镜像动态应用续行的管理器协调状态（`driver-death-r4` 构建）。
#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
#[derive(Clone, Copy)]
struct DriverR4State {
    app_cookie: u64,
    app_task: TaskId,
    app_send: Capability,
    other_cookie: u64,
    other_task: TaskId,
    other_send: Capability,
    old_task: TaskId,
    old_cookie: u64,
    old_send: Option<Capability>,
    old_ready: bool,
    old_events_seen: u8,
    pending_app: Option<(u16, u8, u8, u32)>,
    armed: bool,
    other_completions: u64,
    other_during_takeover: u64,
    #[cfg(feature = "driver-manager-settle")]
    custodian: Option<(TaskId, Capability)>,
    other_at_arm: u64,
    #[cfg(feature = "driver-death-revoke")]
    revocation: driver_recovery::RevocationWindow,
    probe_done: bool,
    ready_gate: driver_recovery::ServiceReadyGate,
    service_identity: Option<driver_recovery::ServiceIdentityRecord>,
    worker_id: Option<TaskId>,
    worker_cookie: u64,
    worker_send: Option<Capability>,
    reply_dropped: bool,
    reply_loss_seq: u16,
    old_write_effects: u64,
    worker_effects: u64,
    write_effects_forwarded: u64,
    seen_write_seqs: u64,
    requests_forwarded: u64,
    app_up: bool,
    app_committed: bool,
    app_checked: bool,
    old_request_ok: bool,
    committed_ok: bool,
    new_request_ok: bool,
    existing_result_ok: bool,
    unknown_ok: bool,
    no_replay_ok: bool,
    adjudicated_ok: bool,
    app_done: bool,
    stopping: bool,
    stopped: bool,
    failed: bool,
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
impl DriverR4State {
    fn new(
        (app_task, app_cookie, app_send): (TaskId, u64, Capability),
        (other_task, other_cookie, other_send): (TaskId, u64, Capability),
        old_task: TaskId,
        old_cookie: u64,
        old_send: Option<Capability>,
    ) -> Self {
        Self {
            app_cookie,
            app_task,
            app_send,
            other_cookie,
            other_task,
            other_send,
            old_task,
            old_cookie,
            old_send,
            old_ready: false,
            old_events_seen: 0,
            pending_app: None,
            armed: false,
            other_completions: 0,
            other_during_takeover: 0,
            #[cfg(feature = "driver-manager-settle")]
            custodian: None,
            other_at_arm: 0,
            #[cfg(feature = "driver-death-revoke")]
            revocation: driver_recovery::RevocationWindow::default(),
            probe_done: false,
            ready_gate: driver_recovery::ServiceReadyGate::new(),
            service_identity: None,
            worker_id: None,
            worker_cookie: 0,
            worker_send: None,
            reply_dropped: false,
            reply_loss_seq: 5,
            old_write_effects: 0,
            worker_effects: 0,
            write_effects_forwarded: 0,
            seen_write_seqs: 0,
            requests_forwarded: 0,
            app_up: false,
            app_committed: false,
            app_checked: false,
            old_request_ok: false,
            committed_ok: false,
            new_request_ok: false,
            existing_result_ok: false,
            unknown_ok: false,
            no_replay_ok: false,
            adjudicated_ok: false,
            app_done: false,
            stopping: false,
            stopped: false,
            failed: false,
        }
    }
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_death_spawn_role(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: &Capability,
    parent_ns: Capability,
    spec: Pending,
    role: u64,
    group: Option<Capability>,
) -> Option<(TaskId, u64, Capability)> {
    let mut spec = spec;
    spec.name = role;
    let mut created = [false; SERVICES];
    let (_token, manager, _entry, _stack, _data) = create_service(
        runtime,
        self_cap,
        parent_ns,
        &spec,
        DRIVER_SLOT,
        &mut created,
        false,
        None,
        (cfg!(feature = "driver-death-dyn") && role == driver_recovery::DYNAMIC_APP_NAME)
            .then_some((8, ENDPOINT_STACK_VA)),
        None,
        group,
        true,
    )?;
    let cookie = runtime.send_target_cookie(manager).ok()?;
    if cookie == 0 {
        return None;
    }
    let send = runtime.cap_derive(manager, TASK_SEND_RIGHTS).ok()?;
    Some((TaskId::from_raw(cookie as u32), cookie, send))
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_r4_exit(runtime: &Runtime<impl SyscallTransport>, ok: bool) {
    if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
        let _ = runtime.dev_ioport_out(exit, 0xf4, if ok { 16 } else { 17 });
    }
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_r4_forward_to_old(
    runtime: &Runtime<impl SyscallTransport>,
    r4: &mut DriverR4State,
    request: (u16, u8, u8, u32),
) {
    let (seq, op, block, value) = request;
    let Some(old_send) = r4.old_send else {
        r4.pending_app = Some(request);
        return;
    };
    let exec_op = if op == driver_recovery::R4_OP_READ && !r4.armed {
        driver_recovery::R4_OP_ARM_READ
    } else {
        op
    };
    if (op == driver_recovery::R4_OP_WRITE || op == driver_recovery::R4_OP_WRITE_UNKNOWN)
        && seq < 64
        && (r4.seen_write_seqs & (1u64 << seq)) == 0
    {
        r4.seen_write_seqs |= 1u64 << seq;
        r4.old_write_effects = r4.old_write_effects.saturating_add(1);
        r4.write_effects_forwarded = r4.write_effects_forwarded.saturating_add(1);
    }
    if exec_op == driver_recovery::R4_OP_ARM_READ {
        r4.armed = true;
        r4.other_at_arm = r4.other_completions;
        driver_recovery::witness(runtime, b"DRVDEATHR4|app_submitted=1");
    }
    if send_startup(
        runtime,
        r4.old_task,
        old_send,
        driver_recovery::r4_exec_payload(seq, exec_op, block, value),
        &[],
    )
    .is_err()
    {
        r4.failed = true;
    }
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_r4_maybe_service_ready(
    runtime: &Runtime<impl SyscallTransport>,
    r4: &mut DriverR4State,
    supervisor: &mut DriverSupervisor,
) {
    if r4.failed || r4.ready_gate.state() != driver_recovery::ServiceReadiness::ProbeEnd {
        return;
    }
    let Some(identity) = r4.service_identity else {
        return;
    };
    let effects = r4.old_write_effects.saturating_add(r4.worker_effects) as u32;
    let request = prima_runtime::recovery::ClientRequestId {
        client_cookie: r4.app_cookie,
        client_seq: 4,
    };
    if r4
        .ready_gate
        .on_completed_request(request, 2, 2, effects, &identity)
    {
        // 服务可用（ServiceReady）是唯一清零连续失败预算的点：由探针结束后的
        // 外部非 worker 客户端（app_cookie）经当前服务 epoch 完成新请求确认。
        let now = driver_recovery::now_ms(runtime);
        let budget_reset =
            supervisor.on_service_ready(DRIVER_DEATH_SLOT, 2, r4.worker_cookie, r4.app_cookie, now);
        if !budget_reset {
            r4.failed = true;
            driver_recovery::diag_flag(runtime, b"r4_service_ready_refused");
            return;
        }
        driver_recovery::witness(runtime, b"DRVDEATHR4|service_ready=1");
        driver_recovery::diag_r4_value(runtime, b"ready_seq", 4);
        driver_recovery::diag_r4_value(runtime, b"ready_epoch", 2);
        driver_recovery::diag_r4_value(runtime, b"service_effects", u64::from(effects));
    }
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_r4_on_app_event(
    runtime: &Runtime<impl SyscallTransport>,
    r4: &mut DriverR4State,
    event: u8,
    supervisor: &mut DriverSupervisor,
) {
    match event {
        driver_recovery::R4_EVENT_APP_UP => {
            r4.app_up = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|app_up=1");
        }
        driver_recovery::R4_EVENT_APP_COMMITTED => {
            r4.app_committed = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|app_committed=1");
        }
        driver_recovery::R4_EVENT_APP_CHECKED => {
            r4.app_checked = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|app_checked=1");
        }
        driver_recovery::R4_EVENT_APP_OLD_OK => {
            r4.old_request_ok = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|old_request=1");
        }
        driver_recovery::R4_EVENT_APP_COMMITTED_OK => {
            r4.committed_ok = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|committed_ok=1");
        }
        driver_recovery::R4_EVENT_APP_NEW_OK => {
            r4.new_request_ok = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|new_request=1");
            driver_r4_maybe_service_ready(runtime, r4, supervisor);
        }
        driver_recovery::R4_EVENT_APP_EXISTING_OK => {
            r4.existing_result_ok = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|existing_result=1");
        }
        driver_recovery::R4_EVENT_APP_UNKNOWN_OK => {
            r4.unknown_ok = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|uncertain_unknown=1");
        }
        driver_recovery::R4_EVENT_APP_NO_REPLAY_OK => {
            r4.no_replay_ok = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|unknown_no_replay=1");
        }
        driver_recovery::R4_EVENT_APP_ADJUDICATED_OK => {
            r4.adjudicated_ok = true;
            driver_recovery::witness(runtime, b"DRVDEATHR4|adjudicated=1");
        }
        #[cfg(feature = "driver-death-dyn")]
        driver_recovery::R4_EVENT_ELF_DONE if r4.adjudicated_ok && !r4.app_done => {
            driver_recovery::witness(runtime, b"DRVDEATHR4|elf_tls_restored=1");
        }
        driver_recovery::R4_EVENT_APP_DONE => {
            r4.app_done = true;
            if !r4.stopping
                && let (Some(worker_id), Some(worker_send)) = (r4.worker_id, r4.worker_send)
            {
                r4.stopping = true;
                let _ = send_startup(
                    runtime,
                    worker_id,
                    worker_send,
                    driver_recovery::DRIVER_DEATH_R4_STOP_TAG,
                    &[],
                );
            }
        }
        driver_recovery::R4_EVENT_FAIL => {
            r4.failed = true;
            driver_recovery::diag_flag(runtime, b"r4_app_failed");
            driver_r4_exit(runtime, false);
        }
        _ => {}
    }
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_death_r4_on_message(
    runtime: &Runtime<impl SyscallTransport>,
    r4: &mut DriverR4State,
    source_cookie: u64,
    payload: u64,
    supervisor: &mut DriverSupervisor,
) -> bool {
    if source_cookie == r4.old_cookie {
        if let Some(event) = driver_recovery::decode_r4_event_tag(
            payload,
            driver_recovery::DRIVER_DEATH_R4_OLD_EVENT_TAG,
        ) {
            match event {
                driver_recovery::R4_OLD_EVENT_PROBE if r4.old_events_seen & 1 == 0 => {
                    r4.old_events_seen |= 1;
                    driver_recovery::witness(runtime, b"DRVDEATH|probe=1");
                }
                driver_recovery::R4_OLD_EVENT_BIND if r4.old_events_seen & 2 == 0 => {
                    r4.old_events_seen |= 2;
                    driver_recovery::witness(runtime, b"DRVDEATH|bind=1");
                }
                driver_recovery::R4_OLD_EVENT_ARMED if r4.old_events_seen & 4 == 0 => {
                    r4.old_events_seen |= 4;
                    driver_recovery::witness(runtime, b"DRVDEATH|armed=1");
                }
                driver_recovery::R4_EVENT_FAIL => {
                    r4.failed = true;
                    driver_recovery::diag_flag(runtime, b"r4_old_failed");
                }
                _ => {}
            }
            return true;
        }
        if payload == driver_recovery::DRIVER_DEATH_R4_WAITING_TAG {
            r4.old_ready = true;
            if let Some(request) = r4.pending_app.take() {
                driver_r4_forward_to_old(runtime, r4, request);
            }
            return true;
        }
        if let Some((seq, status, value, effects)) = driver_recovery::decode_r4_result_like(
            payload,
            driver_recovery::DRIVER_DEATH_R4_RESULT_TAG,
        ) {
            r4.worker_effects = r4.worker_effects.max(u64::from(effects));
            let _ = send_startup(
                runtime,
                r4.app_task,
                r4.app_send,
                driver_recovery::r4_reply_payload(seq, status, value, effects),
                &[],
            );
            return true;
        }
    }
    if source_cookie == r4.app_cookie {
        if let Some(event) = driver_recovery::decode_r4_event_tag(
            payload,
            driver_recovery::DRIVER_DEATH_R4_EVENT_TAG,
        ) {
            driver_r4_on_app_event(runtime, r4, event, supervisor);
            return true;
        }
        if let Some((seq, op, block, value)) = driver_recovery::decode_r4_request_like(
            payload,
            driver_recovery::DRIVER_DEATH_R4_REQUEST_TAG,
        ) {
            if r4.probe_done {
                if let (Some(worker_id), Some(worker_send)) = (r4.worker_id, r4.worker_send) {
                    if (op == driver_recovery::R4_OP_WRITE
                        || op == driver_recovery::R4_OP_WRITE_UNKNOWN)
                        && seq < 64
                        && (r4.seen_write_seqs & (1u64 << seq)) == 0
                    {
                        r4.seen_write_seqs |= 1u64 << seq;
                        r4.write_effects_forwarded = r4.write_effects_forwarded.saturating_add(1);
                    }
                    r4.requests_forwarded = r4.requests_forwarded.saturating_add(1);
                    if send_startup(
                        runtime,
                        worker_id,
                        worker_send,
                        driver_recovery::r4_exec_payload(seq, op, block, value),
                        &[],
                    )
                    .is_err()
                    {
                        r4.failed = true;
                    }
                } else {
                    r4.failed = true;
                }
            } else if r4.old_ready {
                driver_r4_forward_to_old(runtime, r4, (seq, op, block, value));
            } else {
                r4.pending_app = Some((seq, op, block, value));
            }
            return true;
        }
    }
    #[cfg(feature = "driver-death-revoke")]
    if source_cookie == r4.other_cookie
        && matches!(
            payload,
            driver_recovery::R4_REVOKE_DONE | driver_recovery::R4_REVOKE_FAILED
        )
    {
        if r4.armed && !r4.probe_done && r4.revocation.acknowledge(payload) {
            driver_recovery::witness(runtime, b"DRVDEATHR4|revoked=4");
        } else {
            r4.failed = true;
            driver_recovery::diag_flag(runtime, b"revoke_failed_or_late");
            driver_r4_exit(runtime, false);
        }
        return true;
    }
    if source_cookie == r4.other_cookie
        && payload == driver_recovery::DRIVER_DEATH_R4_OTHER_PING_TAG
    {
        if send_startup(
            runtime,
            r4.other_task,
            r4.other_send,
            driver_recovery::DRIVER_DEATH_R4_OTHER_ACK_TAG,
            &[],
        )
        .is_err()
        {
            r4.failed = true;
            driver_recovery::diag_flag(runtime, b"r4_other_ack_failed");
            return true;
        }
        r4.other_completions = r4.other_completions.saturating_add(1);
        if r4.armed && !r4.probe_done {
            r4.other_during_takeover = r4.other_completions.saturating_sub(r4.other_at_arm);
        }
        return true;
    }
    false
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_r4_finish(
    runtime: &Runtime<impl SyscallTransport>,
    r4: &DriverR4State,
    supervisor: &DriverSupervisor,
) {
    let identity = r4.service_identity;
    let ready = r4.ready_gate.state() == driver_recovery::ServiceReadiness::ServiceReady;
    let budget_reset = supervisor.service_ready(DRIVER_DEATH_SLOT);
    let side_effects = r4.old_write_effects.saturating_add(r4.worker_effects);
    let ok = r4.app_up
        && r4.app_committed
        && r4.app_checked
        && r4.old_request_ok
        && r4.committed_ok
        && r4.new_request_ok
        && r4.existing_result_ok
        && r4.unknown_ok
        && r4.no_replay_ok
        && r4.adjudicated_ok
        && r4.probe_done
        && ready
        && budget_reset
        && r4.old_write_effects == 1
        && r4.worker_effects == 3
        && r4.write_effects_forwarded == 4
        && r4.other_during_takeover > 0
        && r4.stopped
        && !r4.failed;
    driver_recovery::diag_r4_value(runtime, b"app_cookie", r4.app_cookie);
    driver_recovery::diag_r4_value(runtime, b"worker_cookie", r4.worker_cookie);
    driver_recovery::diag_r4_value(runtime, b"old_cookie", r4.old_cookie);
    driver_recovery::diag_r4_value(runtime, b"service_epoch", 2);
    driver_recovery::diag_r4_value(runtime, b"side_effects", side_effects);
    driver_recovery::diag_r4_value(runtime, b"mapping_seq", 2);
    driver_recovery::diag_r4_value(runtime, b"lease_seq", r4.requests_forwarded);
    driver_recovery::diag_r4_value(runtime, b"audit_seq", supervisor.audit_len() as u64);
    driver_recovery::diag_r4_value(runtime, b"other_at_arm", r4.other_at_arm);
    driver_recovery::diag_r4_value(runtime, b"other_completions", r4.other_completions);
    driver_recovery::diag_r4_value(runtime, b"other_during_takeover", r4.other_during_takeover);
    driver_recovery::diag_r4_value(runtime, b"ready_state", if ready { 1 } else { 0 });
    driver_recovery::diag_r4_value(runtime, b"ready_budget", u64::from(budget_reset));
    if let Some(identity) = identity {
        driver_recovery::diag_r4_value(runtime, b"ready_audit_seq", identity.audit_seq);
    }
    if ok {
        driver_recovery::witness(runtime, b"DRVDEATHR4|done=1");
    } else {
        driver_recovery::diag_flag(runtime, b"r4_not_done");
    }
    driver_r4_exit(runtime, ok);
}

#[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
fn driver_takeover_on_r4_worker_message(
    runtime: &Runtime<impl SyscallTransport>,
    supervisor: &mut DriverSupervisor,
    state: &mut Option<DriverTakeover>,
    guards: &mut driver_recovery::GuardSettlement,
    settlement: &mut driver_recovery::SettlementLedger,
    r4: &mut DriverR4State,
    (source_cookie, payload): (u64, u64),
) -> bool {
    let Some(current) = *state else {
        return false;
    };
    match current {
        DriverTakeover::AwaitingDone {
            worker_id,
            worker_cookie,
            send,
            old_cookie,
            old_head,
            old_domain_id,
            new_domain_id,
            retries,
            reset_confirmed,
            reuse_gate,
            expected_dma,
            new_phys,
            deadline_ticks,
        } => {
            if source_cookie != worker_cookie {
                return false;
            }
            let Some((activated, read_ok, late_ok, released, did, qgen)) =
                driver_recovery::decode_r4_service_open(payload)
            else {
                return false;
            };
            #[cfg(feature = "driver-death-revoke")]
            if !r4.revocation.close() {
                r4.failed = true;
                driver_recovery::diag_flag(runtime, b"revoke_unconfirmed");
            }
            let gate_ok = reuse_gate.proof().reusable()
                && reuse_gate.accepts_submission(2, worker_cookie)
                    == driver_recovery::SubmitVerdict::Accept;
            let verified = !r4.failed
                && activated
                && reset_confirmed
                && read_ok
                && late_ok
                && released
                && did == new_domain_id
                && gate_ok
                && qgen != 0
                && new_phys.iter().enumerate().all(|(i, p)| {
                    *p != 0 && !expected_dma.contains(p) && !new_phys[..i].contains(p)
                });
            let now = driver_recovery::now_ms(runtime);
            if verified {
                if read_ok {
                    driver_recovery::witness(runtime, b"DRVDEATH|read=1");
                }
                if late_ok {
                    driver_recovery::witness(runtime, b"DRVDEATH|late=1");
                }
            }
            #[cfg(feature = "driver-manager-settle")]
            if verified {
                // Commit only after worker release, successful unregister and
                // the selected destroy prefix. Never fall back to two writers.
                let count = if cfg!(feature = "driver-manager-handoff") {
                    0
                } else if cfg!(feature = "driver-manager-prefix-2") {
                    2
                } else if cfg!(feature = "driver-manager-prefix-3") {
                    3
                } else if cfg!(feature = "driver-manager-prefix-4") {
                    4
                } else if cfg!(feature = "driver-manager-prefix-5") {
                    5
                } else {
                    1
                };
                let pending = cfg!(feature = "driver-manager-pending-drop");
                if let Some((id, token)) = r4.custodian.take()
                    && let Ok(payload) = (if pending {
                        guards.checkpoint_pending_drop(runtime, count)
                    } else {
                        guards.checkpoint(runtime, count)
                    })
                    && send_startup(runtime, id, token, payload, &[]).is_ok()
                    && let Ok(me) = runtime.self_capability()
                {
                    if pending {
                        let mut line = *b"DRVLOSS|pending_drop_slot=0";
                        *line.last_mut().unwrap() += guards.dropped_count();
                        driver_recovery::witness(runtime, &line);
                    }
                    let mut line = *b"DRVLOSS|released_before=0";
                    *line.last_mut().unwrap() += guards.destroyed_count();
                    driver_recovery::witness(runtime, &line);
                    let _ = runtime.task_destroy(me);
                }
                r4.failed = true;
                driver_recovery::diag_flag(runtime, b"checkpoint_failed");
                driver_r4_exit(runtime, false);
                return true;
            }
            let settled = verified
                && driver_recovery::settle_guards(
                    guards,
                    settlement,
                    runtime,
                    DRIVER_DEATH_SLOT as u8,
                    1,
                    driver_recovery::IsolationOwner::Manager,
                );
            if settled {
                driver_recovery::witness(runtime, b"DRVTAKEOVER|reclaimed=5");
            } else {
                driver_recovery::diag_flag(runtime, b"r4_service_invalid");
                driver_isolate_guards(
                    runtime,
                    settlement,
                    guards,
                    driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                );
            }
            let passed =
                settled && supervisor.on_instance_ready(DRIVER_DEATH_SLOT, 2, worker_cookie, now);
            if !passed {
                driver_recovery::diag_flag(runtime, b"not_done");
                let _ = supervisor.on_instance_death(DRIVER_DEATH_SLOT, 2, worker_cookie, now);
                let _ = supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                *state = None;
                r4.failed = true;
                driver_r4_exit(runtime, false);
                return true;
            }
            driver_recovery::diag_takeover(
                runtime,
                old_domain_id,
                new_domain_id,
                old_head,
                qgen,
                retries,
                old_cookie,
                worker_cookie,
            );
            driver_recovery::witness(runtime, b"DRVDEATHR4|probe_done=1");
            let deadline = driver_recovery::ticks_now(runtime)
                .saturating_add(driver_recovery::R4_SERVICE_TIMEOUT_TICKS);
            *state = Some(DriverTakeover::Serving {
                deadline_ticks: deadline,
            });
            r4.probe_done = true;
            r4.worker_id = Some(worker_id);
            r4.worker_cookie = worker_cookie;
            r4.worker_send = Some(send);
            r4.service_identity = Some(driver_recovery::ServiceIdentityRecord {
                epoch: 2,
                instance_cookie: worker_cookie,
                mapping_seq: 2,
                lease_seq: r4.requests_forwarded,
                audit_seq: supervisor.audit_len() as u64,
                other_domain_completions: r4.other_completions,
            });
            let app_cookie = r4.app_cookie;
            let _ = send_startup(
                runtime,
                worker_id,
                send,
                driver_recovery::r4_cookie_part_payload(0, app_cookie as u32),
                &[],
            );
            let _ = send_startup(
                runtime,
                worker_id,
                send,
                driver_recovery::r4_cookie_part_payload(1, (app_cookie >> 32) as u32),
                &[],
            );
            let _ = send_startup(
                runtime,
                r4.app_task,
                r4.app_send,
                driver_recovery::DRIVER_DEATH_R4_RESUME_TAG,
                &[],
            );
            let _ = (retries, deadline_ticks, old_cookie, old_head, old_domain_id);
            true
        }
        DriverTakeover::Serving { .. } => {
            if source_cookie != r4.worker_cookie {
                return false;
            }
            if payload & 0xffff_0000_0000_0000 == driver_recovery::DRIVER_DEATH_R4_STOPPED_TAG {
                r4.stopped = true;
                driver_r4_finish(runtime, r4, supervisor);
                return true;
            }
            let Some((seq, status, value, effects)) = driver_recovery::decode_r4_result_like(
                payload,
                driver_recovery::DRIVER_DEATH_R4_RESULT_TAG,
            ) else {
                return false;
            };
            r4.worker_effects = r4.worker_effects.max(u64::from(effects));
            if seq == r4.reply_loss_seq && !r4.reply_dropped {
                r4.reply_dropped = true;
                driver_recovery::witness(runtime, b"DRVDEATHR4|reply_lost=1");
                let _ = send_startup(
                    runtime,
                    r4.app_task,
                    r4.app_send,
                    driver_recovery::DRIVER_DEATH_R4_REPLY_LOST_TAG | u64::from(seq),
                    &[],
                );
                return true;
            }
            let _ = send_startup(
                runtime,
                r4.app_task,
                r4.app_send,
                driver_recovery::r4_reply_payload(seq, status, value, effects),
                &[],
            );
            true
        }
        _ => false,
    }
}
/// SPEC-114：驱动的受控端口请求条数（区间内往返 + 区间外探测）。
const DRIVER_PROBES: u64 = 2;

/// SPEC-111/114：某端点收到的**应答**条数（Namespace 服务多一条 `RESOLVE`；驱动两条端口探测）。
const fn probes_for(slot: usize) -> u64 {
    if slot == DRIVER_SLOT {
        DRIVER_PROBES
    } else if slot == NS_SLOT {
        SERVICE_SERVE_PROBES + 1
    } else {
        SERVICE_SERVE_PROBES
    }
}

/// 注册表条目：端点名 → 行为码、task id、发送凭据。
#[derive(Clone, Copy)]
struct Endpoint {
    id: u64,
    authority: Capability,
    behavior: u64,
}

/// SPEC-105/108：待创建的服务（`init` 移交的**代码段** cap + 运行期参数）。
///
/// SPEC-108：**栈段**不再由 `init` 移交——[`create_service`] 用 `SYS_MEMSEG_CREATE` 自建。
#[derive(Clone, Copy)]
struct Pending {
    code: Capability,
    offset_pages: u64,
    pages: u64,
    name: u64,
}

/// P2b-4 proxy scenario: a Linux personality and a native/POSIX client, both
/// created from the service image directory and authorized as Store clients.
/// The mode is inferred from the manifest, so historical images are unaffected.
#[derive(Clone, Copy)]
struct Scenario {
    #[cfg(feature = "rtc-utc")]
    calendar: Option<Pending>,
    linux: Option<Pending>,
    /// 第二个 Linux 场景（共享授权与 fork 限额），与 `linux` 分属不同启动镜像。
    linux_matrix: Option<Pending>,
    native: Option<Pending>,
    /// 7-A：隔离探针（配额耗尽 / 单侧故障 / 派生授权撤销）与对应 Linux 场景共存。
    isolation_quota: Option<Pending>,
    isolation_fault: Option<Pending>,
    isolation_revoke: Option<Pending>,
    /// 7-A：提交窗口死亡的默认 C 客户端（stage5-async 崩溃点探针），仅
    /// store-restart 验收构建；五窗口完成后退出，Linux 侧在替换后的 Store 上续行。
    #[cfg(feature = "store-restart")]
    isolation_crash: Option<Pending>,
    linux_id: Option<u64>,
    native_id: Option<u64>,
    isolation_id: Option<u64>,
    linux_cookie: u64,
    native_cookie: u64,
    linux_task: Option<Capability>,
    isolation_cookie: u64,
    isolation_reply: Option<Capability>,
    isolation_stage: u8,
    /// 7-A 崩溃模式：C 客户端注册 Store 会话所用的授权 cookie（管理器在创建
    /// 时登记，`view` 据此下发服务根策略，与普通 C 探针一致）。
    #[cfg(feature = "store-restart")]
    crash_cookie: u64,
    /// 7-A：Linux 代理 + 原生/POSIX C 白名单（sbase）组合镜像。
    whitelist: bool,
    done: u32,
    reported: u32,
}

impl Scenario {
    const EMPTY: Self = Self {
        #[cfg(feature = "rtc-utc")]
        calendar: None,
        linux: None,
        linux_matrix: None,
        native: None,
        isolation_quota: None,
        isolation_fault: None,
        isolation_revoke: None,
        #[cfg(feature = "store-restart")]
        isolation_crash: None,
        linux_id: None,
        native_id: None,
        isolation_id: None,
        linux_cookie: 0,
        native_cookie: 0,
        linux_task: None,
        isolation_cookie: 0,
        isolation_reply: None,
        isolation_stage: 0,
        #[cfg(feature = "store-restart")]
        crash_cookie: 0,
        whitelist: false,
        done: 0,
        reported: 0,
    };
    fn enabled(&self) -> bool {
        #[cfg(feature = "store-restart")]
        if self.isolation_crash.is_some() {
            return true;
        }
        self.linux.is_some()
            || self.linux_matrix.is_some()
            || self.isolation_quota.is_some()
            || self.isolation_fault.is_some()
            || self.isolation_revoke.is_some()
    }
    fn isolation_mode(&self) -> u8 {
        #[cfg(feature = "abi-joint")]
        if self.isolation_revoke.is_some() {
            return 3;
        }
        #[cfg(feature = "store-restart")]
        if self.isolation_crash.is_some() {
            return 4;
        }
        if self.isolation_quota.is_some() {
            1
        } else if self.isolation_fault.is_some() {
            2
        } else if self.isolation_revoke.is_some() {
            3
        } else {
            0
        }
    }
    /// Both clients have reported; the request id is stable.
    fn complete(&self) -> bool {
        if self.isolation_mode() != 0 {
            self.isolation_stage == 3
        } else {
            self.reported & 0b11 == 0b11
        }
    }
    fn view(&self, cookie: u64) -> Option<u8> {
        if cookie == 0 {
            None
        } else if cookie == self.linux_cookie {
            Some(SERVICE_ROOT_LINUX)
        } else if cookie == self.native_cookie || cookie == self.isolation_cookie {
            Some(SERVICE_ROOT_NATIVE)
        } else {
            // 7-A 崩溃模式：默认 C 客户端与普通 C 探针同权（服务根），仅在
            // 管理器创建时登记的 cookie 上生效。
            #[cfg(feature = "store-restart")]
            if self.crash_cookie != 0 && cookie == self.crash_cookie {
                return Some(SERVICE_ROOT_SERVICE);
            }
            None
        }
    }
}

/// SPEC-105/106：**服务表**——名字 → 行为码。加一个服务 = 表里一行 + 一个二进制 + init 移交一对
/// cap（「init 零改动」尚未做到，见报告登记）。
const SERVICE_TABLE: [(u64, u64); SERVICES] = [
    (SERVICE_NAME_ALPHA, SERVICE_BEHAVIOR_ALPHA),
    (SERVICE_NAME_BETA, SERVICE_BEHAVIOR_BETA),
    (SERVICE_NAME_LOG, SERVICE_BEHAVIOR_LOG),
    (SERVICE_NAME_NS, SERVICE_BEHAVIOR_NS),
    (SERVICE_NAME_STORE, SERVICE_BEHAVIOR_STORE),
    (SERVICE_NAME_DRIVER, SERVICE_BEHAVIOR_DRIVER),
];

/// 名字 → 行为码（未注册 → `NONE`）。表驱动：SPEC-105 起扫描 [`SERVICE_TABLE`]。
fn behavior_for(name: u64) -> u64 {
    let mut index = 0;
    while index < SERVICES {
        if SERVICE_TABLE[index].0 == name {
            return SERVICE_TABLE[index].1;
        }
        index += 1;
    }
    SERVICE_BEHAVIOR_NONE
}

/// 服务管理器入口。装载器提供 ring3 栈；入口参数由 ABI 保留。
///
/// 第 2 参数（`rsi` = `initial_caps[0]`）是 `init` 移交的**回发凭据**（目标 task 1 + `TaskSend`），
/// 本管理器用它向 init 自报存活、并在收尾把共享段只读副本交回 init。第 5 参数（`r8`）是该凭据
/// 所指向的**对端 task id**（由 `task_create` 运行期指派）。
#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub extern "C" fn _start(
    self_cap_raw: u64,
    init_cap_raw: u64,
    image_cap_raw: u64,
    _name_raw: u64,
    peer_raw: u64,
) -> ! {
    let runtime = Runtime::x86_64();
    let (Ok(self_cap), Ok(init_cap)) = (
        Capability::from_raw(self_cap_raw),
        Capability::from_raw(init_cap_raw),
    ) else {
        idle();
    };
    // DG-5-4c：监督者以 TaskSpec.name 携带新 epoch（>=2）；非零即恢复模式管理器。
    #[cfg(feature = "manager-recovery")]
    let recovery_mode = _name_raw != 0;
    #[cfg(not(feature = "manager-recovery"))]
    let recovery_mode = false;
    // SPEC-109：`initial_cap1` 是内核打包的**单一服务映像段**（零 IPC 移交）。
    let Ok(image_cap) = Capability::from_raw(image_cap_raw) else {
        idle();
    };
    let init_id = TaskId::from_raw(peer_raw as u32);
    #[cfg(feature = "rtc-utc")]
    let mut calendar: Option<(u64, Capability)> = None;
    #[cfg(feature = "rtc-utc")]
    let mut calendar_client: Option<(u64, Capability)> = None;
    let self_id = runtime.task_id().map_or(0, |task| task.as_raw() as u64);

    #[cfg(feature = "iommu-probe")]
    let mut iommu_peer = prima_user::iommu_probe::Peer::start(&runtime);

    // 自报存活：init 据此见证「管理器已建起且 id 非 init」。
    let _ = runtime.send(
        init_id,
        init_cap,
        SERVICEMGR_HELLO_TAG | (self_id & 0xff),
        &[],
    );

    // DG-5-4b-3d：受管服务组默认关闭，避免在监督者（G1-e）能销毁它之前改变既有
    // 启动事件与句柄编号。启用 `service-group` 时：建组失败即确定性停机；建组成功后
    // 端点必须入组，否则该端点不被创建。
    #[cfg(feature = "service-group")]
    let service_group = {
        let Some(group) = runtime.group_create().ok() else {
            idle();
        };
        let destroy = runtime.cap_derive(group, GROUP_DESTROY_RIGHTS).ok();
        #[cfg(feature = "service-supervisor")]
        if let Some(destroy) = destroy {
            // G1-e：把销毁副本移交监督者；组销毁只能由监督者发起。
            let _ = runtime.send(
                init_id,
                init_cap,
                prima_runtime::protocol::SERVICEMGR_GROUP_TAG,
                &[destroy],
            );
        }
        #[cfg(not(feature = "service-supervisor"))]
        let _ = destroy;
        Some(group)
    };
    #[cfg(not(feature = "service-group"))]
    let service_group: Option<Capability> = None;

    // DG-5-4c：管理器生命周期在监督者 host 模型中的记账。本镜像内没有独立监督 Task、
    // 管理器重启或时钟源（分别依赖内核启动接线与 DG-1），因此这里只把“管理器创建”
    // 路径（epoch + 受管成员）接入模型；死亡/终止由监督任务的 `on_manager_death` 驱动，
    // 目前只有 host 证据。默认（feature 关闭）不编译本变量。
    #[cfg(feature = "service-group")]
    let mut supervisor = ManagerSupervisor::new();

    let mut segment: Option<Capability> = None;
    let mut client: Option<Capability> = None;
    let mut client_id = 0u64;
    let mut registry: [Option<Endpoint>; SERVICES] = [None; SERVICES];
    let mut alpha_forwarded = false;
    let mut alpha_done = false;
    let mut beta_forwarded = false;
    let mut beta_done = false;
    let mut pong_sent = false;
    let mut app_done = false;
    let mut app_flags = 0u64;
    let mut app_hashes = [0u32; 2];
    let mut app_data = 0u64;
    let mut app_queued = 0u64;
    let mut app_cancel = 0u64;
    let mut app_skipped = 0u64;
    let mut app_error = 0u64;
    let mut app_pending = false;
    let mut app_cancelled = false;
    let mut finished = false;
    let mut capacity_probe: Option<(Capability, u64, Capability, Option<Capability>)> = None;
    let mut capacity_done = false;
    let mut capacity_exit_status = u64::MAX;
    let mut capacity_id = 0u64;
    let mut capacity_stack_reclaimed = false;
    let mut capacity_rejected = false;
    // M12b：C 退出后存储服务的已打开句柄数；u64::MAX 表示查询未完成。
    let mut cleanup_done = false;
    let mut cleanup_handles = u64::MAX;
    // 阶段 5 片 C：tty 服务自己注册、管理器的串口见证设备、C 的两条 write 与本轮 ACK。
    let mut tty: Option<Endpoint> = None;
    let mut tty_created = false;
    let mut mgr_serial: Option<Capability> = None;
    let mut tty_writes = [(0u64, 0u64); 2];
    let mut tty_write_count = 0;
    let mut tty_ack = false;
    // M8：rootfs 授权入口（store 的 TaskSend 副本绑定到 isolated_ns 的 "fs"）、一次授权
    // 解析的结果、同步请求的客户端 id，以及管理器→C 任务的发送凭据（C 创建后派生，退出时回收）。
    let mut rootfs_bound = false;
    let mut file_authorized = false;
    let mut file_sessions: [Option<FileClient>; MAX_CLIENTS] = [None; MAX_CLIENTS];
    let mut signal_caps: [Option<Capability>; MAX_CLIENTS] = [None; MAX_CLIENTS];
    let mut store_manager: Option<Capability> = None;
    #[cfg(feature = "store-restart")]
    let mut store_segment: Option<Capability> = None;
    #[cfg(feature = "store-restart")]
    let mut store_volume: [Option<Capability>; STORE_VOLUME_CHUNKS] = [None; STORE_VOLUME_CHUNKS];
    #[cfg(feature = "store-restart")]
    let mut store_stack: Option<Capability> = None;
    #[cfg(feature = "store-restart")]
    let mut store_data: Option<Capability> = None;
    #[cfg(feature = "store-restart")]
    let mut restart_probe_cookie: u64 = 0;
    // 7-A 崩溃模式：C 客户端的 Process 与栈/私有数据段句柄（退出报告后终止
    // Process 并显式销毁段，避免占用全局 Segment 对象配额与 cap 槽）。
    #[cfg(feature = "store-restart")]
    let mut crash_task: Option<(Capability, Capability, Option<Capability>)> = None;
    #[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
    let mut supervisor_store_received = false;
    #[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
    let mut supervisor_store_restart_reseg = false;
    #[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
    let mut store_ready_sent = false;
    #[cfg(feature = "manager-recovery")]
    let mut recovery_ready = false;
    #[cfg(feature = "manager-recovery")]
    let mut recovery_client: u64 = 0;
    let mut file_client: Option<u32> = None;
    // M19：loopback UDP 端点表；DG-3-4 起默认启用按域线字节/报文配额。
    let mut net = NetState::with_network_quota(prima_runtime::device::IoQuotaLimits::new(
        [
            0,
            0,
            prima_runtime::protocol::SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
            prima_runtime::protocol::SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS,
        ],
        [
            0,
            0,
            prima_runtime::protocol::SERVICE_NET_QUOTA_GLOBAL_WIRE,
            prima_runtime::protocol::SERVICE_NET_QUOTA_GLOBAL_PACKETS,
        ],
    ));
    // M14：fd 0 的行规程状态。
    let mut tty_input = TtyInput::new();
    let mut tty_reads = TtyReads::new();
    let mut tty_irq: Option<(Capability, u32)> = None;
    let mut tty_drain = false;
    let mut c_send: Option<Capability> = None;
    #[cfg(feature = "service-supervisor")]
    let mut fallback_init: Option<Capability> = None;
    #[cfg(feature = "service-supervisor")]
    let mut fallback_init_task: Option<TaskId> = None;
    #[cfg(feature = "service-supervisor")]
    let supervisor_cookie = runtime.send_target_cookie(init_cap).ok();
    // SPEC-105/106：建端点状态。
    let mut ns: Option<Capability> = None;
    let mut isolated_ns: Option<Capability> = None;
    let mut domain_roots: [Option<Capability>; 2] = [None; 2];
    let mut domain_managers: [Option<Capability>; 2] = [None; 2];
    let mut pending: [Option<Pending>; SERVICES] = [None; SERVICES];
    let mut c_probe: Option<Pending> = None;
    let mut tty_pending: Option<Pending> = None;
    // M5：存在 args 块时，本轮 C 映像按 sbase `echo` 用例运行；否则是固定探针。
    let mut echo_args_pending: Option<(u64, u64)> = None;
    let mut echo_mode = false;
    let mut echo_len = 0u64;
    let mut echo_hash = 2_166_136_261u32;
    let mut tty_sync_requested = false;
    let mut tty_sync_ack = false;
    // P2b-4：代理场景模式由 manifest 中的 Linux personality 条目决定。
    let mut scenario = Scenario::EMPTY;
    let mut scenario_slot = [false; SERVICES];
    let mut scenario_attempted = false;
    #[cfg(feature = "abi-joint")]
    let mut joint_clients = [None; 2];
    #[cfg(feature = "abi-joint")]
    let mut ledger_waiting = None;
    #[cfg(feature = "abi-joint")]
    let mut ledger_ready = false;
    #[cfg(feature = "abi-joint")]
    let mut joint_linux_reply = None;
    // SPEC-109：从映像段首页目录一次性读出全部服务的（名字 → 段内页偏移/页数）。
    let _ = read_image_directory(
        &runtime,
        &self_cap,
        image_cap,
        &mut pending,
        &mut c_probe,
        &mut tty_pending,
        &mut echo_args_pending,
        &mut scenario,
    );
    scenario.whitelist =
        (scenario.linux.is_some() || scenario.linux_matrix.is_some()) && c_probe.is_some();
    #[cfg(feature = "windows-pe-probe")]
    if option_env!("PRIMA_WINPE_PROBE").is_some() {
        prima_windows::winpe::run_or_exit(&runtime);
    }
    let mut created = 0u64;
    let mut created_slot: [bool; SERVICES] = [false; SERVICES];
    // EXO-3M：端点栈段句柄（本管理器创建），供原始 trace 的通用活对象判定。
    let mut stack_segs: [u64; SERVICES] = [0; SERVICES];
    // SPEC-106：三个基础服务的存在标记与路由探针应答。
    let mut marker: [u64; SERVICES] = [0; SERVICES];
    let mut probe_sent = false;
    #[cfg(feature = "disk-store")]
    let mut disk_connected = false;
    // SPEC-114：用户态驱动的受控 I/O 握手是否已发起。
    let mut driver_sent = false;
    // 7-G / 7-F：驱动任务实例监督（纯策略状态机）；旧实例死亡后按双确认门控重绑。
    #[cfg(feature = "driver-death")]
    let driver_death_timed = runtime.physical_time_enable().is_ok();
    #[cfg(feature = "driver-death")]
    let mut driver_supervisor = DriverSupervisor::new();
    #[cfg(feature = "driver-death")]
    let mut driver_death_beta: Option<(TaskId, u64)> = None;
    #[cfg(feature = "driver-death")]
    let mut driver_death_handled = false;
    #[cfg(feature = "driver-death")]
    let mut driver_takeover: Option<DriverTakeover> = None;
    #[cfg(feature = "driver-death")]
    let mut old_dma_phys: [u64; 5] = [0; 5];
    #[cfg(feature = "driver-death")]
    let mut guards = driver_recovery::GuardSettlement::default();
    #[cfg(feature = "driver-death")]
    let mut settlement = driver_recovery::SettlementLedger::new();
    #[cfg(feature = "driver-death")]
    let mut driver_takeover_polls: u32 = 0;
    #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
    let mut driver_r4: Option<DriverR4State> = None;
    // SPEC-110：每个基础服务已收到的应答条数（0..3）与**已答完 3 条**的服务数。
    let mut reply_count: [u64; SERVICES] = [0; SERVICES];
    let mut served = 0u64;
    loop {
        let mut skipped = 0;
        while let Some(reply) = net.next_delivery_excluding(skipped) {
            if runtime
                .send(
                    TaskId::from_raw(reply.cookie as u32),
                    reply.reply,
                    reply.payload,
                    &[],
                )
                .is_ok()
            {
                net.delivered(reply);
            } else if runtime
                .task_cookie(TaskId::from_raw(reply.cookie as u32))
                .ok()
                != Some(reply.cookie)
            {
                net.drop_client(reply.cookie);
            } else {
                skipped |= 1 << (reply.cookie as u32);
            }
        }
        tty_pump(
            &runtime,
            mgr_serial,
            tty_irq.map(|(dev, _)| dev),
            &mut tty_drain,
            &mut tty_input,
            &mut tty_reads,
            &signal_caps,
            &mut echo_len,
            &mut echo_hash,
        );
        if skipped != 0 {
            // Give clients a turn, then keep a wakeup queued for our receive.
            // Existing requests remain ahead of it, so one full client cannot
            // strand another client's RPC. A full own mailbox already wakes us.
            let _ = runtime.yield_task();
            let _ = runtime.send(TaskId::from_raw(self_id as u32), self_cap, 0, &[]);
        }
        #[cfg(feature = "driver-death")]
        if driver_takeover.is_some() {
            driver_takeover_polls = driver_takeover_polls.saturating_add(1);
        }
        #[cfg(feature = "driver-death")]
        if driver_takeover.is_some()
            && driver_takeover_expired(
                &driver_takeover,
                runtime.physical_ticks().ok(),
                driver_takeover_polls,
            )
        {
            driver_recovery::diag_flag(&runtime, b"takeover_timeout");
            if let Some(current) = driver_takeover {
                match current {
                    DriverTakeover::AwaitingPrepared {
                        worker_id,
                        worker_cookie,
                        send,
                        ..
                    } => {
                        let _ = runtime.send(
                            worker_id,
                            send,
                            driver_recovery::DRIVER_DEATH_ABORT_TAG,
                            &[],
                        );
                        driver_isolate_guards(
                            &runtime,
                            &mut settlement,
                            &guards,
                            driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                        );
                    }
                    DriverTakeover::AwaitingDone { worker_cookie, .. } => {
                        let now = driver_recovery::now_ms(&runtime);
                        driver_isolate_guards(
                            &runtime,
                            &mut settlement,
                            &guards,
                            driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                        );
                        let _ = driver_supervisor.on_instance_death(
                            DRIVER_DEATH_SLOT,
                            2,
                            worker_cookie,
                            now,
                        );
                    }
                    DriverTakeover::Serving { .. } => {
                        driver_recovery::diag_flag(&runtime, b"r4_service_timeout");
                        #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
                        if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
                            let _ = runtime.dev_ioport_out(exit, 0xf4, 17);
                        }
                    }
                }
            }
            let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
            driver_takeover = None;
            driver_takeover_polls = 0;
        }
        #[cfg(feature = "driver-death")]
        let message = if driver_takeover.is_some() {
            // 接管在飞：非阻塞收包 + 让出，避免向自身邮箱灌自唤醒消息占满发送域配额。
            match runtime.try_receive() {
                Ok(Some(message)) => message,
                _ => {
                    if driver_takeover_polls > 0 && driver_takeover_polls.is_multiple_of(100_000) {
                        driver_recovery::diag_value(
                            &runtime,
                            b"polling",
                            u64::from(driver_takeover_polls),
                        );
                    }
                    // 单核 first_ready 会在管理器和低编号 worker 之间反复切换。
                    // 空邮箱时短暂阻塞管理器，给其他就绪客户端执行机会。
                    #[cfg(feature = "driver-death-r4")]
                    if let Ok(now) = runtime.physical_ticks()
                        && runtime
                            .wait_physical_deadline(now.saturating_add(1))
                            .is_ok()
                    {
                        continue;
                    }
                    let _ = runtime.yield_task();
                    continue;
                }
            }
        } else {
            let Ok(message) = runtime.receive() else {
                continue;
            };
            message
        };
        #[cfg(not(feature = "driver-death"))]
        let Ok(message) = runtime.receive() else {
            continue;
        };
        let source_cookie = message.sender.map_or(0, |task| {
            u64::from(task.as_raw()) | (u64::from(message.sender_generation) << 32)
        });
        #[cfg(feature = "driver-death")]
        if !driver_death_handled
            && let Some((index, phys)) = driver_recovery::decode_dma_phys(message.payload)
            && let Some((_, old_cookie)) = driver_death_beta
            && source_cookie == old_cookie
            && usize::from(index) < 5
        {
            if let Some(cap) = message.capabilities[0] {
                if guards.install(usize::from(index), cap) {
                    old_dma_phys[usize::from(index)] = phys;
                } else {
                    let _ = runtime.cap_drop(cap);
                }
            }
            continue;
        }
        #[cfg(feature = "driver-death")]
        if !driver_death_handled
            && let Some((old_head, old_domain_id)) = driver_recovery::decode_armed(message.payload)
            && let Some((beta_task, old_cookie)) = driver_death_beta
            && source_cookie == old_cookie
        {
            // R3：任何等待/重绑前先让监督者把旧实例判死并阻止其继续提交/接收。
            let now = driver_recovery::now_ms(&runtime);
            driver_death_handled = true;
            if driver_recovery::begin_takeover(
                &mut driver_supervisor,
                DRIVER_DEATH_SLOT,
                1,
                old_cookie,
                now,
            )
            .is_err()
            {
                driver_recovery::diag_flag(&runtime, b"begin_refused");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            if !driver_death_timed || runtime.physical_ticks().is_err() {
                driver_recovery::diag_flag(&runtime, b"clock_unavailable");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            if !driver_recovery::wait_old_dead(&runtime, beta_task, old_cookie) {
                driver_recovery::diag_flag(&runtime, b"old_alive");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            driver_recovery::witness(&runtime, b"DRVDEATH|died=1");
            #[cfg(feature = "driver-death-revoke")]
            if let Some(r4) = driver_r4.as_mut()
                && (!r4.revocation.start()
                    || send_startup(
                        &runtime,
                        r4.other_task,
                        r4.other_send,
                        driver_recovery::R4_REVOKE_START,
                        &[],
                    )
                    .is_err())
            {
                r4.failed = true;
                driver_recovery::diag_flag(&runtime, b"revoke_send_failed");
                driver_r4_exit(&runtime, false);
                continue;
            }
            let manager_cookie = runtime
                .task_id()
                .ok()
                .and_then(|task| runtime.task_cookie(task).ok())
                .unwrap_or(0);
            let Some(parent_ns) = isolated_ns else {
                driver_recovery::diag_flag(&runtime, b"no_namespace");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            };
            let worker = pending[DRIVER_DEATH_SLOT].and_then(|spec| {
                driver_death_spawn_worker(&runtime, &self_cap, parent_ns, spec, service_group)
            });
            let Some((worker_id, worker_cookie, send)) = worker else {
                driver_recovery::diag_flag(&runtime, b"spawn_failed");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            };
            // R4：新实例身份（完整 cookie 含 generation + epoch 2）必须同时区别于
            // 旧驱动任务与管理器自身；管理器自身 cookie 不再用于 epoch 2 绑定。
            if driver_recovery::new_instance_identity(
                2,
                worker_cookie,
                old_cookie,
                manager_cookie,
                old_domain_id,
                0,
            )
            .is_err()
            {
                driver_recovery::diag_flag(&runtime, b"identity_invalid");
                let _ = runtime.send(
                    worker_id,
                    send,
                    driver_recovery::DRIVER_DEATH_ABORT_TAG,
                    &[],
                );
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            if !old_dma_phys.iter().all(|phys| *phys != 0) {
                driver_recovery::diag_flag(&runtime, b"old_dma_missing");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            if !guards.complete() {
                driver_recovery::diag_flag(&runtime, b"guard_cap_missing");
                let _ = runtime.send(
                    worker_id,
                    send,
                    driver_recovery::DRIVER_DEATH_ABORT_TAG,
                    &[],
                );
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            // 保留旧 BETA 的 DID 槽位（旧域已释放）：管理器先占一个自己的 IOMMU 域，
            // 使新 worker 绑定时拿到不同的 DID，避免 QEMU IOTLB 按 DID 残留的旧叶项。
            if guards.reserve(&runtime).is_err() {
                driver_recovery::diag_flag(&runtime, b"domain_reserve_failed");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            driver_recovery::diag_pages(&runtime, b"old_dma", &old_dma_phys);
            // Prepare a dedicated settlement manager outside the worker's group.
            // A worker never receives SegDestroy. No authority goes to the other domain.
            #[cfg(feature = "driver-manager-loss")]
            let custody = {
                let Some((id, _, token)) = pending[DRIVER_DEATH_SLOT].and_then(|spec| {
                    driver_death_spawn_role(
                        &runtime,
                        &self_cap,
                        parent_ns,
                        spec,
                        driver_recovery::CUSTODIAN_NAME,
                        None,
                    )
                }) else {
                    driver_recovery::diag_flag(&runtime, b"custody_spawn_failed");
                    driver_r4_exit(&runtime, false);
                    continue;
                };
                let mut sent = send_startup(&runtime, id, token, worker_cookie, &[]).is_ok();
                for (index, phys) in old_dma_phys.iter().enumerate() {
                    let Some(copy) = guards.cap(index).and_then(|cap| {
                        runtime
                            .cap_derive(cap, Rights::from_bits(1 | (1 << 4)))
                            .ok()
                    }) else {
                        sent = false;
                        break;
                    };
                    if send_startup(
                        &runtime,
                        id,
                        token,
                        driver_recovery::dma_phys_payload(index as u8, *phys),
                        &[copy],
                    )
                    .is_err()
                    {
                        let _ = runtime.cap_drop(copy);
                        sent = false;
                        break;
                    }
                }
                if !sent {
                    driver_recovery::diag_flag(&runtime, b"custody_send_failed");
                    driver_r4_exit(&runtime, false);
                    continue;
                }
                #[cfg(feature = "driver-manager-settle")]
                {
                    let Some(r4) = driver_r4.as_mut() else {
                        continue;
                    };
                    r4.custodian = Some((id, token));
                    []
                }
                #[cfg(not(feature = "driver-manager-settle"))]
                [token]
            };
            #[cfg(not(feature = "driver-manager-loss"))]
            let custody = [];
            // 载荷 = 旧实例 cookie；worker 只做证据采集，未获激活许可不得开展新实例操作。
            if send_startup(&runtime, worker_id, send, old_cookie, &custody).is_err() {
                driver_recovery::diag_flag(&runtime, b"go_failed");
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::Manager,
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            let mut pin_failed = false;
            for (index, phys) in old_dma_phys.iter().enumerate() {
                let Some(guard_cap) = guards.cap(index) else {
                    pin_failed = true;
                    break;
                };
                let Ok(worker_cap) = runtime.cap_derive(guard_cap, RW_DERIVE) else {
                    pin_failed = true;
                    break;
                };
                if send_startup(
                    &runtime,
                    worker_id,
                    send,
                    driver_recovery::dma_phys_payload(index as u8, *phys),
                    &[worker_cap],
                )
                .is_err()
                {
                    let _ = runtime.cap_drop(worker_cap);
                    pin_failed = true;
                    break;
                }
            }
            if pin_failed {
                driver_recovery::diag_flag(&runtime, b"pin_failed");
                let _ = runtime.send(
                    worker_id,
                    send,
                    driver_recovery::DRIVER_DEATH_ABORT_TAG,
                    &[],
                );
                driver_isolate_guards(
                    &runtime,
                    &mut settlement,
                    &guards,
                    driver_recovery::IsolationOwner::ManagerWithWorker(worker_cookie),
                );
                let _ = driver_supervisor.fail_takeover(DRIVER_DEATH_SLOT);
                continue;
            }
            driver_recovery::witness(&runtime, b"DRVTAKEOVER|spawn=1");
            let deadline_ticks = driver_recovery::ticks_now(&runtime)
                .saturating_add(driver_recovery::TAKEOVER_TIMEOUT_TICKS);
            driver_takeover = Some(DriverTakeover::AwaitingPrepared {
                worker_id,
                worker_cookie,
                send,
                old_cookie,
                old_head,
                old_domain_id,
                manager_cookie,
                expected_dma: old_dma_phys,
                pins: [0; 5],
                pins_seen: 0,
                guard_reported: false,
                guard_mask_ok: false,
                deadline_ticks,
            });
            driver_takeover_polls = 0;
            continue;
        }
        #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
        if let Some(r4_state) = driver_r4.as_mut()
            && driver_death_r4_on_message(
                &runtime,
                r4_state,
                source_cookie,
                message.payload,
                &mut driver_supervisor,
            )
        {
            continue;
        }
        #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
        if let Some(r4_state) = driver_r4.as_mut()
            && driver_takeover_on_r4_worker_message(
                &runtime,
                &mut driver_supervisor,
                &mut driver_takeover,
                &mut guards,
                &mut settlement,
                r4_state,
                (source_cookie, message.payload),
            )
        {
            continue;
        }
        #[cfg(feature = "driver-death")]
        if driver_takeover_on_worker_message(
            &runtime,
            &mut driver_supervisor,
            &mut driver_takeover,
            &mut guards,
            &mut settlement,
            source_cookie,
            message.payload,
        ) {
            continue;
        }
        #[cfg(all(feature = "service-supervisor", feature = "service-group"))]
        if message.payload >> 48 == prima_runtime::protocol::SERVICEMGR_TEST_CRASH_TAG >> 48
            && runtime.send_target_cookie(init_cap).ok() == Some(source_cookie)
        {
            // DG-5-4c 测试控制：监督者要求重启出的管理器在服务重建前自毁。
            let _ = runtime.task_destroy(self_cap);
            loop {
                let _ = runtime.receive();
            }
        }
        #[cfg(feature = "service-supervisor")]
        if message.payload >> 48 == prima_runtime::protocol::SERVICE_SUPERVISOR_TEST_EXIT_TAG >> 48
            && capacity_probe.is_some_and(|(manager, _, _, _)| {
                runtime.send_target_cookie(manager).ok() == Some(source_cookie)
            })
        {
            // DG-5-4b-1 测试控制（仅 service-supervisor 镜像）：把共享段交给 init
            // 映射后自毁，供监督者死亡检测 QEMU 见证；不发送正常 FINISH。
            #[cfg(feature = "service-group")]
            let _ = runtime.send(
                init_id,
                init_cap,
                prima_runtime::protocol::SERVICEMGR_TEST_MODE_TAG | (message.payload & 0xffff),
                &[],
            );
            let _ = runtime.send(init_id, init_cap, SERVICEMGR_WAKE_TAG, &[]);
            if let Some(seg) = segment
                && let Ok(read_only) = runtime.cap_derive(seg, R_DERIVE)
            {
                let _ = runtime.send(init_id, init_cap, SERVICEMGR_SEG_TAG, &[read_only]);
            }
            let _ = runtime.task_destroy(self_cap);
            loop {
                let _ = runtime.receive();
            }
        }
        #[cfg(feature = "service-supervisor")]
        if message.payload >> 48 == prima_runtime::protocol::SERVICEMGR_INIT_FALLBACK_TAG >> 48
            && fallback_init.is_none()
            && supervisor_cookie.is_some_and(|cookie| source_cookie == cookie)
            && let Some(cap) = message.capabilities[0]
        {
            // DG-5-4d：监督者临终移交的 init 回发凭据，供降级路径直发 FINISH。
            if let Ok(cookie) = runtime.send_target_cookie(cap) {
                fallback_init = Some(cap);
                fallback_init_task = Some(TaskId::from_raw(cookie as u32));
            } else {
                let _ = runtime.cap_drop(cap);
            }
            continue;
        }
        #[cfg(feature = "service-supervisor")]
        if message.payload >> 48
            == prima_runtime::protocol::SERVICE_SUPERVISOR_CRASH_PROBE_TAG >> 48
            && capacity_probe.is_some_and(|(manager, _, _, _)| {
                runtime.send_target_cookie(manager).ok() == Some(source_cookie)
            })
        {
            // DG-5-4d 测试控制：转发监督者自毁请求，确认其 cookie 失效后签认。
            let expected = runtime.send_target_cookie(init_cap).ok();
            let mut died = false;
            if runtime
                .send(
                    init_id,
                    init_cap,
                    prima_runtime::protocol::SERVICEMGR_SUPERVISOR_CRASH_TAG,
                    &[],
                )
                .is_ok()
                && let Some(cookie) = expected
            {
                let timed = runtime.physical_time_enable().is_ok();
                for _ in 0..200 {
                    if runtime.task_cookie(init_id).ok() != Some(cookie) {
                        died = true;
                        break;
                    }
                    if timed {
                        let now = runtime.physical_ticks().unwrap_or(0);
                        let _ = runtime.wait_physical_deadline(now.saturating_add(1));
                    } else {
                        let _ = runtime.yield_task();
                    }
                }
            }
            if let Some(send) = c_send {
                let _ = runtime.send(
                    TaskId::from_raw(source_cookie as u32),
                    send,
                    prima_runtime::protocol::SERVICE_SUPERVISOR_CRASH_PROBE_TAG
                        | u64::from(u8::from(!died)),
                    &[],
                );
            }
            continue;
        }
        #[cfg(feature = "manager-recovery")]
        if message.payload >> 48 == prima_runtime::protocol::SERVICE_RECOVERY_FINISHED_TAG >> 48
            && recovery_mode
            && recovery_client != 0
            && source_cookie == recovery_client
        {
            // DG-5-4c：幸存客户端完成重连/查询/续发后转发监督者，由其收尾。
            let _ = runtime.send(
                init_id,
                init_cap,
                prima_runtime::protocol::SERVICEMGR_RECOVERY_READY_TAG,
                &[],
            );
            continue;
        }
        #[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
        if message.payload >> 48 == prima_runtime::protocol::SERVICEMGR_STORE_SEGMENT_TAG >> 48
            && supervisor_cookie.is_some_and(|cookie| source_cookie == cookie)
            && let Some(cap) = message.capabilities[0]
        {
            // DG-5-4b-2：监督者只移交仅映射派生副本；管理器不保留根。
            let index = (message.payload & 0xff) as usize;
            let mut stored = false;
            if index == 0 && store_segment.is_none() {
                store_segment = Some(cap);
                supervisor_store_received = true;
                stored = true;
            } else if (1..=STORE_VOLUME_CHUNKS).contains(&index)
                && store_volume[index - 1].is_none()
            {
                store_volume[index - 1] = Some(cap);
                supervisor_store_received = true;
                stored = true;
            }
            if !stored {
                let _ = runtime.cap_drop(cap);
            }
            #[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
            if !store_ready_sent
                && !recovery_mode
                && store_segment.is_some()
                && store_volume.iter().all(Option::is_some)
            {
                let _ = runtime.send(
                    init_id,
                    init_cap,
                    prima_runtime::protocol::SERVICEMGR_STORE_READY_TAG,
                    &[],
                );
                store_ready_sent = true;
            }
            continue;
        }
        #[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
        if message.payload >> 48
            == prima_runtime::protocol::SERVICE_SUPERVISOR_STORE_PROBE_TAG >> 48
            && capacity_probe.is_some_and(|(manager, _, _, _)| {
                runtime.send_target_cookie(manager).ok() == Some(source_cookie)
            })
        {
            // DG-5-4b-2 测试控制：签认初始移交与重启再派生均来自监督者根。
            let ok = supervisor_store_received && supervisor_store_restart_reseg;
            if let Some(send) = c_send {
                let _ = runtime.send(
                    TaskId::from_raw(source_cookie as u32),
                    send,
                    prima_runtime::protocol::SERVICE_SUPERVISOR_STORE_PROBE_TAG
                        | u64::from(u8::from(!ok)),
                    &[],
                );
            }
            continue;
        }
        for cookie in net.client_cookies().into_iter().filter(|c| *c != 0) {
            if runtime.task_cookie(TaskId::from_raw(cookie as u32)).ok() != Some(cookie) {
                net.drop_client(cookie);
            }
        }
        for cookie in net.owner_cookies().into_iter().filter(|c| *c != 0) {
            if runtime.task_cookie(TaskId::from_raw(cookie as u32)).ok() != Some(cookie) {
                net.release_owner(cookie);
            }
        }
        reap_file_sessions(
            &runtime,
            &mut file_sessions,
            &mut signal_caps,
            &mut tty_reads,
        );
        #[cfg(feature = "abi-joint")]
        if message.payload >> 48 == prima_runtime::protocol::JOINT_LEDGER >> 48
            && let Some(phase) = ledger_waiting
            && message.payload as u8 == phase
            && registry[STORE_SLOT].is_some_and(|store| {
                runtime.send_target_cookie(store.authority).ok() == Some(source_cookie)
            })
        {
            let active = (message.payload >> 8) & 255;
            let pending = (message.payload >> 16) & 255;
            let bytes = (message.payload >> 24) & 0xffff;
            let manager_sessions = file_sessions.iter().flatten().count();
            let port = runtime
                .dev_ioport_create(IOPORT_BASE, IOPORT_COUNT)
                .unwrap();
            serial_puts(&runtime, port, b"S7JWAL|bytes=").unwrap();
            serial_dec(&runtime, port, bytes).unwrap();
            serial_puts(&runtime, port, b"\nS7JLEDGER|phase=").unwrap();
            serial_dec(&runtime, port, u64::from(phase)).unwrap();
            serial_puts(&runtime, port, b";active=").unwrap();
            serial_dec(&runtime, port, active).unwrap();
            serial_puts(&runtime, port, b";pending=").unwrap();
            serial_dec(&runtime, port, pending).unwrap();
            serial_puts(&runtime, port, b";manager=").unwrap();
            serial_dec(&runtime, port, manager_sessions as u64).unwrap();
            serial_puts(&runtime, port, b"\n").unwrap();
            runtime.dev_destroy(port).unwrap();
            runtime.cap_drop(port).unwrap();
            ledger_waiting = None;
            ledger_ready = true;
            let ok = active == 0 && pending == 0 && manager_sessions == 0 && bytes != 0;
            if phase == 2 || !ok {
                let exit = runtime.dev_ioport_create(0xf4, 1).unwrap();
                runtime
                    .dev_ioport_out(exit, 0xf4, if ok { 16 } else { 17 })
                    .unwrap();
                continue;
            }
        }
        #[cfg(feature = "abi-joint")]
        if message.payload >> 48 == prima_runtime::protocol::JOINT_LEDGER >> 48 && !ledger_ready {
            panic!("unexpected ledger");
        }
        let client_send = file_sessions
            .get(source_cookie as u32 as usize)
            .copied()
            .flatten()
            .filter(|c| c.cookie == source_cookie)
            .map(|c| c.reply)
            .or_else(|| {
                c_send.filter(|cap| runtime.send_target_cookie(*cap).ok() == Some(source_cookie))
            });
        #[cfg(feature = "rtc-utc")]
        if calendar.is_some_and(|(cookie, _)| cookie == source_cookie) {
            for cap in message.capabilities.into_iter().flatten() {
                let _ = runtime.cap_drop(cap);
            }
            if let Some((client, reply)) = calendar_client.take()
                && runtime.send_target_cookie(reply).ok() == Some(client)
            {
                let _ = runtime.send(TaskId::from_raw(client as u32), reply, message.payload, &[]);
            }
            continue;
        }
        #[cfg(feature = "rtc-utc")]
        if matches!(
            message.payload,
            prima_runtime::time::CALENDAR_QUERY | prima_runtime::time::BOOTTIME_QUERY
        ) {
            for cap in message.capabilities.into_iter().flatten() {
                let _ = runtime.cap_drop(cap);
            }
            let Some(reply) = client_send else { continue };
            if calendar.is_none() {
                calendar = (|| {
                    let spec = scenario.calendar.as_ref()?;
                    let (_, handle, _, _, _) = create_service(
                        &runtime,
                        &self_cap,
                        isolated_ns.or(ns)?,
                        spec,
                        LOG_SLOT,
                        &mut [false; SERVICES],
                        false,
                        None,
                        Some((16, ENDPOINT_STACK_VA)),
                        None,
                        service_group,
                        true,
                    )?;
                    let send = runtime.cap_derive(handle, TASK_SEND_RIGHTS).ok()?;
                    Some((runtime.send_target_cookie(send).ok()?, send))
                })();
            }
            if calendar_client.is_none()
                && let Some((cookie, send)) = calendar
                && runtime
                    .send(TaskId::from_raw(cookie as u32), send, message.payload, &[])
                    .is_ok()
            {
                calendar_client = Some((source_cookie, reply));
            } else {
                let _ = runtime.send(
                    TaskId::from_raw(source_cookie as u32),
                    reply,
                    prima_runtime::time::CALENDAR_UNSYNCED,
                    &[],
                );
            }
            continue;
        }
        if source_cookie == 0
            && tty_irq.is_some_and(|(_, source)| message.payload == (u64::from(source) | (7 << 16)))
        {
            tty_drain = true;
            continue;
        }
        #[cfg(feature = "store-restart")]
        if message.payload >> 48 == prima_runtime::protocol::SERVICE_RECOVERY_RESTART_TAG >> 48
            && restart_probe_cookie != 0
            && source_cookie == restart_probe_cookie
            && file_authorized
            && registry[STORE_SLOT].is_some()
        {
            // DG-5-4e 测试控制：销毁旧 Store 任务，用保留的同一持久段重建新实例。
            if let Some(endpoint) = registry[STORE_SLOT].take() {
                let _ = runtime.cap_drop(endpoint.authority);
            }
            if let Some(old) = store_manager.take() {
                let _ = runtime.task_destroy(old);
                let _ = runtime.cap_drop(old);
            }
            if let Some(cap) = store_stack.take() {
                // 旧实例地址空间已拆除；显式销毁其栈/数据段，避免每次重启
                // 占用全局 Segment 对象配额（崩溃自毁时同样遗留根 cap）。
                let _ = runtime.memseg_destroy(cap);
                let _ = runtime.cap_drop(cap);
            }
            if let Some(cap) = store_data.take() {
                let _ = runtime.memseg_destroy(cap);
                let _ = runtime.cap_drop(cap);
            }
            file_client = None;
            created_slot[STORE_SLOT] = false;
            #[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
            {
                // DG-5-4b-2：Store 重启前向监督者请求从保留根重新派生四个段副本。
                supervisor_store_restart_reseg = fetch_supervisor_store_segments(
                    &runtime,
                    init_id,
                    init_cap,
                    supervisor_cookie,
                    &mut store_segment,
                    &mut store_volume,
                );
            }
            let recreated = if let (Some(parent_ns), Some(spec), Some(segment_root)) =
                (isolated_ns, pending[STORE_SLOT], store_segment)
            {
                create_service(
                    &runtime,
                    &self_cap,
                    parent_ns,
                    &spec,
                    STORE_SLOT,
                    &mut created_slot,
                    false,
                    None,
                    None,
                    None,
                    service_group,
                    true,
                )
                .map(|created| (created, segment_root))
            } else {
                None
            };
            if let Some(((_token, manager, _entry, stack, data), segment_root)) = recreated {
                #[cfg(feature = "service-group")]
                let _ = supervisor.add_member(manager.as_raw());
                store_manager = Some(manager);
                store_stack = Some(stack);
                store_data = data;
                stack_segs[STORE_SLOT] = stack.as_raw();
                if let Ok(send) = runtime.cap_derive(manager, TASK_SEND_RIGHTS)
                    && let Ok(cookie) = runtime.send_target_cookie(manager)
                {
                    let task = TaskId::from_raw(cookie as u32);
                    let _ = runtime.send(task, send, SERVICE_WAKE_TAG, &[]);
                    #[cfg(all(feature = "store-restart", not(feature = "service-supervisor")))]
                    for (index, chunk) in store_volume.iter().enumerate() {
                        if let Some(root) = *chunk
                            && let Ok(copy) = runtime.cap_derive(root, RW_DERIVE)
                        {
                            let _ = runtime.send(
                                task,
                                send,
                                prima_runtime::protocol::SERVICE_STORE_VOLUME_TAG | index as u64,
                                &[copy],
                            );
                        }
                    }
                    #[cfg(all(feature = "store-restart", feature = "service-supervisor"))]
                    for (index, chunk) in store_volume.iter_mut().enumerate() {
                        if let Some(chunk) = chunk.take() {
                            let _ = runtime.send(
                                task,
                                send,
                                prima_runtime::protocol::SERVICE_STORE_VOLUME_TAG | index as u64,
                                &[chunk],
                            );
                        }
                    }
                    #[cfg(all(feature = "store-restart", not(feature = "service-supervisor")))]
                    if let Ok(copy) = runtime.cap_derive(segment_root, RW_DERIVE) {
                        let _ = runtime.send(task, send, SERVICE_SEG_TAG, &[copy]);
                    }
                    #[cfg(all(feature = "store-restart", feature = "service-supervisor"))]
                    {
                        store_segment = None;
                        let _ = runtime.send(task, send, SERVICE_SEG_TAG, &[segment_root]);
                    }
                }
                if let Some(ack) = c_send {
                    let _ = runtime.send(
                        TaskId::from_raw(source_cookie as u32),
                        ack,
                        prima_runtime::protocol::SERVICE_RECOVERY_RESTART_TAG | 1,
                        &[],
                    );
                }
            } else if let Some(ack) = c_send {
                let _ = runtime.send(
                    TaskId::from_raw(source_cookie as u32),
                    ack,
                    prima_runtime::protocol::SERVICE_RECOVERY_RESTART_TAG | 2,
                    &[],
                );
            }
            continue;
        }
        if message.payload >> 48 == SERVICE_SESSION_REGISTER_TAG >> 48
            || message.payload >> 48 == SERVICE_SESSION_FORK_REGISTER_TAG >> 48
        {
            let Some(reply) = message.capabilities[0] else {
                continue;
            };
            let subject = runtime.send_target_cookie(reply).unwrap_or(0);
            let signal = message.capabilities[1];
            let task = TaskId::from_raw(subject as u32);
            let process = runtime.task_process_cookie(task).unwrap_or(0);
            let parent = runtime.task_parent_cookie(task).unwrap_or(0);
            let preparing = message.payload >> 48 == SERVICE_SESSION_FORK_REGISTER_TAG >> 48;
            let source_client = file_sessions
                .get(source_cookie as u32 as usize)
                .copied()
                .flatten()
                .filter(|c| c.cookie == source_cookie);
            let valid = if preparing {
                source_client.is_some_and(|c| c.process == parent)
                    && runtime.task_prepared(task).ok() == Some(true)
            } else {
                subject == source_cookie && subject != 0
            };
            if !valid
                || signal.is_some_and(|cap| runtime.send_target_cookie(cap).ok() != Some(subject))
            {
                let _ = runtime.cap_drop(reply);
                if let Some(cap) = signal {
                    let _ = runtime.cap_drop(cap);
                }
                continue;
            }
            if preparing
                && !net.inherit(
                    source_client.expect("authenticated parent").process,
                    process,
                )
            {
                let parent = source_client.expect("authenticated parent");
                let _ = runtime.send(
                    TaskId::from_raw(parent.cookie as u32),
                    parent.reply,
                    SERVICE_SESSION_FORK_ACK_TAG | 11,
                    &[],
                );
                let _ = runtime.cap_drop(reply);
                if let Some(cap) = signal {
                    let _ = runtime.cap_drop(cap);
                }
                continue;
            }
            let root = capacity_probe.is_some_and(|(cap, _, _, _)| {
                runtime.send_target_cookie(cap).ok() == Some(subject)
            });
            // P2b-4：场景客户端由管理器从签名镜像目录创建，其 Task id 在
            // 创建时登记；这里按内核 cookie 的后代关系再核一次发送者。
            let recovery_authorized = {
                #[cfg(feature = "manager-recovery")]
                {
                    recovery_mode && recovery_ready && !preparing
                }
                #[cfg(not(feature = "manager-recovery"))]
                {
                    false
                }
            };
            let authorized = scenario.view(subject).is_some()
                || (file_authorized
                    && (root
                        || file_sessions
                            .iter()
                            .flatten()
                            .any(|c| c.process == process || c.process == parent)))
                || recovery_authorized;
            // 7-A：双 personality 镜像中的原生/POSIX 白名单 C 任务（manager 的
            // capacity_probe）使用独立的 `/native` + `/shared` 策略视图；普通 C
            // 探针的 policy 为 0（服务根）。policy 由管理器固定，客户端不能选择。
            let session_policy = if let Some(view) = scenario.view(subject) {
                view
            } else if scenario.enabled()
                && scenario.native_id.is_none()
                && scenario.isolation_id.is_none()
                && capacity_probe.is_some_and(|(probe, _, _, _)| {
                    runtime.send_target_cookie(probe).ok() == Some(subject)
                })
            {
                SERVICE_ROOT_NATIVE
            } else {
                SERVICE_ROOT_SERVICE
            };
            let forwarded = if authorized
                && let (Some(manager), Some(store)) = (store_manager, registry[STORE_SLOT])
            {
                let client_result = runtime.cap_derive(reply, TASK_SEND_RIGHTS);
                let store_result = runtime.cap_derive(manager, TASK_SEND_RIGHTS);
                if let (Ok(client_reply), Ok(store_send)) = (client_result, store_result) {
                    let flags = if preparing {
                        SERVICE_SESSION_PREPARED_FLAG
                    } else {
                        0
                    };
                    let store_cookie = runtime
                        .task_cookie(TaskId::from_raw(store.id as u32))
                        .unwrap_or(0);
                    let route = SERVICE_SESSION_ROUTE_TAG
                        | ((store_cookie >> 32) << 8)
                        | (store_cookie & 0xff);
                    if runtime.send(task, reply, route, &[]).is_ok()
                        && runtime
                            .send(
                                TaskId::from_raw(store.id as u32),
                                store.authority,
                                SERVICE_SESSION_ADD_TAG
                                    | flags
                                    | ((u64::from(session_policy)) << SERVICE_SESSION_POLICY_SHIFT)
                                    | (message.payload & 0xffff_ffff),
                                &[client_reply, store_send],
                            )
                            .is_ok()
                    {
                        true
                    } else {
                        let _ = runtime.cap_drop(client_reply);
                        let _ = runtime.cap_drop(store_send);
                        false
                    }
                } else {
                    if let Ok(cap) = client_result {
                        let _ = runtime.cap_drop(cap);
                    }
                    if let Ok(cap) = store_result {
                        let _ = runtime.cap_drop(cap);
                    }
                    false
                }
            } else {
                false
            };
            #[cfg(feature = "manager-recovery")]
            if recovery_authorized && forwarded {
                recovery_client = subject;
            }
            if forwarded && (task.as_raw() as usize) < MAX_CLIENTS {
                let index = task.as_raw() as usize;
                if let Some(old) = file_sessions[index] {
                    let _ = runtime.cap_drop(old.reply);
                }
                if let Some(old) = signal_caps[index].take() {
                    let _ = runtime.cap_drop(old);
                }
                signal_caps[index] = signal;
                file_sessions[index] = Some(FileClient {
                    cookie: subject,
                    process,
                    reply,
                    owner: 0,
                });
            } else {
                if preparing {
                    net.release_owner(process);
                    if let Some(parent) = source_client {
                        let _ = runtime.send(
                            TaskId::from_raw(parent.cookie as u32),
                            parent.reply,
                            SERVICE_SESSION_FORK_ACK_TAG | SERVICE_FILE_ENOENT,
                            &[],
                        );
                    }
                } else {
                    let _ = runtime.send(
                        task,
                        reply,
                        SERVICE_SESSION_ACK_TAG | SERVICE_FILE_ENOENT,
                        &[],
                    );
                }
                let _ = runtime.cap_drop(reply);
                if let Some(cap) = signal {
                    let _ = runtime.cap_drop(cap);
                }
            }
            continue;
        }
        if message.payload >> 48 == SERVICE_SESSION_PROXY_REGISTER_TAG >> 48 {
            let (Some(subject), Some(reply)) = (message.capabilities[0], message.capabilities[1])
            else {
                for cap in message.capabilities.into_iter().flatten() {
                    let _ = runtime.cap_drop(cap);
                }
                continue;
            };
            let subject_cookie = runtime.send_target_cookie(subject).unwrap_or(0);
            let reply_cookie = runtime.send_target_cookie(reply).unwrap_or(0);
            let policy = (message.payload & 0xff) as u8;
            let parent = file_sessions
                .get(source_cookie as u32 as usize)
                .copied()
                .flatten()
                .filter(|client| client.cookie == source_cookie);
            // P2b-5：受管 gate fork 在内核里没有 Process 父系；主体绑定改为
            // 客户端出示的 TaskSend 能力本身（内核只允许持有者派生该能力）。
            #[cfg(feature = "abi-joint")]
            let injection = {
                use prima_runtime::protocol::{JOINT_BAD_POLICY, JOINT_BAD_SUBJECT};
                match message.payload & (JOINT_BAD_POLICY | JOINT_BAD_SUBJECT) {
                    flag @ (JOINT_BAD_POLICY | JOINT_BAD_SUBJECT)
                        if scenario.isolation_mode() == 3
                            && source_cookie == scenario.isolation_cookie
                            && subject_cookie == source_cookie
                            && policy == SERVICE_ROOT_NATIVE =>
                    {
                        flag
                    }
                    _ => 0,
                }
            };
            #[cfg(not(feature = "abi-joint"))]
            let injection = 0;
            let valid = scenario.view(source_cookie) == Some(policy)
                && parent.is_some()
                && subject_cookie != 0
                && reply_cookie == source_cookie
                && message.payload
                    == SERVICE_SESSION_PROXY_REGISTER_TAG | injection | u64::from(policy);
            let forwarded = if valid && let Some(store) = registry[STORE_SLOT] {
                // Keep the real transferred TaskSend, change just one claim.
                #[cfg(feature = "abi-joint")]
                let (policy, subject_cookie) = match injection {
                    prima_runtime::protocol::JOINT_BAD_SUBJECT => (policy, self_id),
                    prima_runtime::protocol::JOINT_BAD_POLICY => {
                        (SERVICE_ROOT_LINUX, subject_cookie)
                    }
                    _ => (policy, subject_cookie),
                };
                let add = SERVICE_SESSION_PROXY_ADD_TAG
                    | ((policy as u64) << 32)
                    | (subject_cookie & 0xffff_ffff);
                runtime
                    .send(
                        TaskId::from_raw(store.id as u32),
                        store.authority,
                        add,
                        &[reply, subject],
                    )
                    .is_ok()
            } else {
                false
            };
            if !forwarded {
                if reply_cookie == source_cookie && source_cookie != 0 {
                    let _ = runtime.send(
                        TaskId::from_raw(source_cookie as u32),
                        reply,
                        SERVICE_SESSION_ACK_TAG | SERVICE_FILE_EACCES,
                        &[],
                    );
                }
                let _ = runtime.cap_drop(subject);
                let _ = runtime.cap_drop(reply);
            }
            continue;
        }
        #[cfg(feature = "abi-joint")]
        if message.payload == prima_runtime::protocol::JOINT_BASE
            && source_cookie != 0
            && source_cookie == scenario.linux_cookie
            && scenario.isolation_stage == 1
            && scenario.isolation_mode() == 3
        {
            let reply = message.capabilities[0]
                .filter(|cap| runtime.send_target_cookie(*cap).ok() == Some(source_cookie))
                .expect("baseline reply");
            joint_linux_reply = Some(reply);
            let cap = scenario.isolation_reply.take().expect("native waiting");
            runtime
                .send(
                    TaskId::from_raw(scenario.isolation_cookie as u32),
                    cap,
                    prima_runtime::protocol::JOINT_BASE | 1,
                    &[],
                )
                .unwrap();
            runtime.cap_drop(cap).unwrap();
            scenario.isolation_stage = 4;
            continue;
        }
        if scenario.enabled() && message.payload >> 48 == SERVICE_ABI_ISOLATION_TAG >> 48 {
            let id = u64::from(source_cookie as u32);
            if scenario.isolation_id == Some(id) && scenario.isolation_cookie == source_cookie {
                let stage = (message.payload & 0xff) as u8;
                let ok = (message.payload >> 8) & 0xff != 0;
                let mode = scenario.isolation_mode();
                #[cfg(feature = "abi-joint")]
                if stage == 3 && mode == 3 && scenario.isolation_stage == 4 {
                    if !ok {
                        scenario.done |= 0x4000_0000;
                    }
                    scenario.isolation_reply = Some(
                        message.capabilities[0]
                            .filter(|cap| {
                                runtime.send_target_cookie(*cap).ok() == Some(source_cookie)
                            })
                            .expect("native hold"),
                    );
                    let cap = joint_linux_reply.take().expect("linux waiting");
                    runtime
                        .send(
                            TaskId::from_raw(scenario.linux_cookie as u32),
                            cap,
                            prima_runtime::protocol::JOINT_BASE | 1,
                            &[],
                        )
                        .unwrap();
                    runtime.cap_drop(cap).unwrap();
                    scenario.isolation_stage = 1;
                    continue;
                }
                if stage == 1 && (mode == 1 || mode == 3) && scenario.isolation_stage == 0 {
                    if let Some(cap) = message.capabilities[0]
                        && runtime.send_target_cookie(cap).ok() == Some(source_cookie)
                    {
                        scenario.isolation_reply = Some(cap);
                        scenario.isolation_stage = 1;
                        if !ok {
                            scenario.done |= 0x4000_0000;
                        }
                    } else {
                        for cap in message.capabilities.into_iter().flatten() {
                            let _ = runtime.cap_drop(cap);
                        }
                        scenario.done |= 0x4000_0000;
                    }
                } else if stage == 0x10 && mode == 2 && scenario.isolation_stage == 0 {
                    if let Some(cap) = message.capabilities[0]
                        && runtime.send_target_cookie(cap).ok() == Some(source_cookie)
                    {
                        let mut killed = false;
                        if let Some(task) = scenario.linux_task.take() {
                            let destroyed = runtime.task_destroy(task).is_ok();
                            let _ = runtime.cap_drop(task);
                            killed = destroyed
                                && scenario.linux_id.is_some_and(|linux_id| {
                                    runtime.task_cookie(TaskId::from_raw(linux_id as u32))
                                        == Err(Error::NotFound)
                                });
                        }
                        if killed {
                            scenario.linux_cookie = 0;
                        } else {
                            scenario.done |= 0x4000_0000;
                        }
                        scenario.isolation_stage = 0x11;
                        let _ = runtime.send(
                            TaskId::from_raw(id as u32),
                            cap,
                            SERVICEMGR_ABI_RELEASE_TAG | u64::from(u8::from(killed)),
                            &[],
                        );
                    } else {
                        for cap in message.capabilities.into_iter().flatten() {
                            let _ = runtime.cap_drop(cap);
                        }
                        scenario.done |= 0x4000_0000;
                    }
                } else if (stage == 2 && mode == 1 && scenario.isolation_stage == 2)
                    || (stage == 2 && mode == 3 && scenario.isolation_stage == 2)
                    || (stage == 0x12 && mode == 2 && scenario.isolation_stage == 0x11)
                {
                    scenario.isolation_stage = 3;
                    if !ok {
                        scenario.done |= 0x4000_0000;
                    }
                } else {
                    for cap in message.capabilities.into_iter().flatten() {
                        let _ = runtime.cap_drop(cap);
                    }
                }
                if scenario.isolation_stage == 3 {
                    let ok = scenario.done == 0;
                    if let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT) {
                        let line: &[u8] = match mode {
                            1 => {
                                b"S7ISO|mode=quota;exhausted=native;other=linux;progress=1;status="
                            }
                            2 => b"S7ISO|mode=fault;fault=linux;survivor=native;progress=1;status=",
                            _ => {
                                b"S7ISO|mode=revoke;held=8;revoked=1;other=linux;progress=1;status="
                            }
                        };
                        let _ = serial_puts(&runtime, serial, line);
                        let _ = serial_dec(&runtime, serial, if ok { 0 } else { 1 });
                        let _ = serial_puts(&runtime, serial, b"\n");
                        #[cfg(feature = "abi-joint")]
                        runtime.dev_destroy(serial).unwrap();
                        let _ = runtime.cap_drop(serial);
                    }
                    #[cfg(feature = "abi-joint")]
                    if ok && mode == 3 && scenario.isolation_crash.is_some() {
                        for client in &mut joint_clients {
                            let (task, stack, data): (Capability, Capability, Option<Capability>) =
                                client.take().expect("joint client");
                            runtime.task_destroy(task).unwrap();
                            runtime.cap_drop(task).unwrap();
                            for cap in [Some(stack), data].into_iter().flatten() {
                                runtime.memseg_destroy(cap).unwrap();
                                runtime.cap_drop(cap).unwrap();
                            }
                        }
                        scenario.isolation_revoke = None;
                        scenario.isolation_id = None;
                        scenario.isolation_cookie = 0;
                        scenario.linux_id = None;
                        scenario.linux_cookie = 0;
                        scenario.linux_task = None;
                        scenario.reported = 0;
                        scenario.isolation_stage = 0;
                        scenario_attempted = false;
                        ledger_ready = false;
                        let store = registry[STORE_SLOT].unwrap();
                        runtime
                            .send(
                                TaskId::from_raw(store.id as u32),
                                store.authority,
                                prima_runtime::protocol::JOINT_LEDGER | 1,
                                &[],
                            )
                            .unwrap();
                        ledger_waiting = Some(1);
                        let port = runtime
                            .dev_ioport_create(IOPORT_BASE, IOPORT_COUNT)
                            .unwrap();
                        serial_puts(&runtime, port, b"S7JCLEAN|clients=2;active=0;status=0\n")
                            .unwrap();
                        runtime.dev_destroy(port).unwrap();
                        runtime.cap_drop(port).unwrap();
                    } else if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
                        let _ = runtime.dev_ioport_out(exit, 0xf4, if ok { 16 } else { 17 });
                    }
                    #[cfg(not(feature = "abi-joint"))]
                    if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
                        let _ = runtime.dev_ioport_out(exit, 0xf4, if ok { 16 } else { 17 });
                    }
                }
            } else {
                for cap in message.capabilities.into_iter().flatten() {
                    let _ = runtime.cap_drop(cap);
                }
            }
            // 7-A：配额阶跃必须继续流到下方服务创建块，由 stage=1 触发 Linux 侧创建；
            // 其余隔离消息同样不丢弃本轮尾部处理。
        }
        if scenario.enabled() && message.payload >> 48 == SERVICE_PROXY_DONE_TAG >> 48 {
            let id = u64::from(source_cookie as u32);
            let bit = if scenario.linux_id == Some(id) && scenario.linux_cookie == source_cookie {
                0b01
            } else if scenario.native_id == Some(id) && scenario.native_cookie == source_cookie {
                0b10
            } else {
                0
            };
            if bit != 0 {
                let first = scenario.reported == 0;
                scenario.reported |= bit;
                if message.payload & 0xff != 0 {
                    scenario.done |= 0x8000_0000;
                }
                if scenario.whitelist {
                    if scenario.reported == 0b11 && capacity_done && echo_mode && tty_sync_ack {
                        let ok = scenario.done == 0;
                        finish_whitelist(&runtime, capacity_exit_status, echo_len, echo_hash, ok);
                    }
                } else if scenario.isolation_mode() == 0 {
                    // P2b-5：记录单侧先退出；另一侧仍继续，直到两侧都报告。
                    if first
                        && !scenario.complete()
                        && let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT)
                    {
                        let _ = serial_puts(
                            &runtime,
                            serial,
                            if bit == 0b01 {
                                b"S7HALF|first=linux\n"
                            } else {
                                b"S7HALF|first=native\n"
                            },
                        );
                        let _ = runtime.cap_drop(serial);
                    }
                    if scenario.complete() {
                        let ok = scenario.done == 0;
                        if let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT) {
                            let _ = serial_puts(
                                &runtime,
                                serial,
                                b"S7ABI|linux=1;native=1;proxy=1;status=",
                            );
                            let _ = serial_dec(&runtime, serial, if ok { 0 } else { 1 });
                            let _ = serial_puts(&runtime, serial, b"\n");
                            let _ = runtime.cap_drop(serial);
                        }
                        if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
                            let _ = runtime.dev_ioport_out(exit, 0xf4, if ok { 16 } else { 17 });
                        }
                    }
                } else if matches!(scenario.isolation_mode(), 1 | 3)
                    && scenario.isolation_stage == 1
                    && bit == 0b01
                {
                    // 7-A 配额/撤销隔离：Linux 一侧在原生侧保持（配额耗尽或已建立
                    // 的派生授权）时完成真实白名单读取，管理器签认后用放行消息
                    // 结束保持窗口。撤销模式在放行后才撤销授权。
                    let ok = scenario.done == 0 && message.payload & 0xff == 0;
                    if scenario.isolation_mode() == 1
                        && let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT)
                    {
                        let _ = serial_puts(
                            &runtime,
                            serial,
                            b"S7ISOQ|case=quota;exhausted=native;other=linux;progress=1;status=",
                        );
                        let _ = serial_dec(&runtime, serial, if ok { 0 } else { 1 });
                        let _ = serial_puts(&runtime, serial, b"\n");
                        let _ = runtime.cap_drop(serial);
                    }
                    if let Some(reply) = scenario.isolation_reply.take() {
                        let _ = runtime.send(
                            TaskId::from_raw(scenario.isolation_id.unwrap_or(0) as u32),
                            reply,
                            SERVICEMGR_ABI_RELEASE_TAG | u64::from(u8::from(ok)),
                            &[],
                        );
                        #[cfg(feature = "abi-joint")]
                        let _ = runtime.cap_drop(reply);
                    }
                    if !ok {
                        scenario.done |= 0x4000_0000;
                    }
                    scenario.isolation_stage = 2;
                } else if scenario.isolation_mode() == 4
                    && scenario.isolation_stage == 1
                    && bit == 0b01
                {
                    // 7-A 崩溃窗口隔离：C 客户端完成五窗口并退出后，Linux 侧在
                    // 替换后的 Store 上完成两次共享读取；管理器签认整场并结束。
                    let ok = scenario.done == 0 && message.payload & 0xff == 0;
                    if let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT) {
                        let _ = serial_puts(
                            &runtime,
                            serial,
                            b"S7ISO|mode=crash;windows=5;client=c;other=linux;progress=1;status=",
                        );
                        let _ = serial_dec(&runtime, serial, if ok { 0 } else { 1 });
                        let _ = serial_puts(&runtime, serial, b"\n");
                        #[cfg(feature = "abi-joint")]
                        runtime.dev_destroy(serial).unwrap();
                        let _ = runtime.cap_drop(serial);
                    }
                    #[cfg(feature = "abi-joint")]
                    if ok {
                        let (task, stack, data) =
                            joint_clients[1].take().expect("final Linux client");
                        runtime.task_destroy(task).unwrap();
                        runtime.cap_drop(task).unwrap();
                        for cap in [Some(stack), data].into_iter().flatten() {
                            runtime.memseg_destroy(cap).unwrap();
                            runtime.cap_drop(cap).unwrap();
                        }
                        let store = registry[STORE_SLOT].unwrap();
                        runtime
                            .send(
                                TaskId::from_raw(store.id as u32),
                                store.authority,
                                prima_runtime::protocol::JOINT_LEDGER | 2,
                                &[],
                            )
                            .unwrap();
                        ledger_waiting = Some(2);
                        continue;
                    }
                    if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
                        let _ = runtime.dev_ioport_out(exit, 0xf4, if ok { 16 } else { 17 });
                    }
                }
            }
            continue;
        }
        if message.payload >> 48 == NATIVE_APP_REQUEST_TAG >> 48 && pong_sent {
            // 控制消息携带操作与长度；8 KiB 数据留在客户端移交的跨页共享 Segment 中。
            let op = (message.payload >> 40) & 0xff;
            let length = (message.payload & 0xffff_ffff) as usize;
            let (status, hash) = if op == NATIVE_APP_OP_SUBMIT && length == NATIVE_APP_BYTES {
                app_pending = true;
                app_cancelled = false;
                app_queued += 1;
                (NATIVE_APP_QUEUED, 0)
            } else if op == NATIVE_APP_OP_CANCEL && app_pending {
                app_pending = false;
                app_cancelled = true;
                app_cancel += 1;
                (NATIVE_APP_CANCELLED, 0)
            } else if op == NATIVE_APP_OP_EXECUTE && app_cancelled {
                app_cancelled = false;
                app_skipped += 1;
                (NATIVE_APP_CANCELLED, 0)
            } else if (op != NATIVE_APP_OP_DATA && op != NATIVE_APP_OP_EXECUTE)
                || (op == NATIVE_APP_OP_DATA && length != NATIVE_APP_BYTES)
                || (op == NATIVE_APP_OP_EXECUTE && !app_pending)
            {
                app_error += 1;
                (NATIVE_APP_BAD_LENGTH, 0)
            } else if let Some(hash) = read_native_app_hash(&runtime) {
                app_pending = false;
                if app_data < 2 {
                    app_hashes[app_data as usize] = hash;
                }
                app_data += 1;
                (NATIVE_APP_OK, hash)
            } else {
                app_error += 1;
                (NATIVE_APP_BAD_LENGTH, 0)
            };
            if let Some(client_cap) = client {
                let _ = runtime.send(
                    TaskId::from_raw(client_id as u32),
                    client_cap,
                    native_app_reply(status, hash),
                    &[],
                );
            }
        } else if message.payload >> 48 == NATIVE_APP_DONE_TAG >> 48 && pong_sent {
            app_flags = message.payload & 0xf;
            app_done = true;
        } else if message.payload >> 48 == SERVICE_SETUP_TAG >> 48 {
            // ⓪' SPEC-105：init 移交父 Namespace（单 cap，payload 仅 tag）。
            if let Some(cap0) = message.capabilities[0]
                && ns.is_none()
            {
                ns = Some(cap0);
                // 普通端点所需的结构性根只指向空 Namespace；全局解析权单独交给 NS 服务。
                isolated_ns = runtime.namespace_create().ok();
            }
        } else if message.capabilities[1].is_some() {
            // ① 客户端 Hello（唯一带**两条** cap 的消息：段 cap + 客户端自管理 cap）。
            if segment.is_none() {
                let (Some(seg), Some(client_cap)) =
                    (message.capabilities[0], message.capabilities[1])
                else {
                    continue;
                };
                client_id = message.payload & 0xff;
                if runtime
                    .memseg_map(seg, self_cap, 0, USER_SEG_VA, 1, RW)
                    .is_err()
                    || runtime
                        .memseg_map(seg, self_cap, 1, NATIVE_APP_DATA_VA, 3, RW)
                        .is_err()
                {
                    continue;
                }
                let _ =
                    runtime.write_user_bytes(USER_SEG_VA + OFF_CLIENT_ID, &client_id.to_le_bytes());
                let _ = runtime
                    .write_user_bytes(USER_SEG_VA + OFF_SERVICEMGR_ID, &self_id.to_le_bytes());
                let _ = runtime.write_user_bytes(
                    USER_SEG_VA + OFF_SERVICEMGR_MARKER,
                    &SERVICEMGR_BINARY_MARKER.to_le_bytes(),
                );
                segment = Some(seg);
                client = Some(client_cap);
            }
        } else if message.payload >> 48 == SERVICE_ID_TAG >> 48 {
            // ② 端点/服务自报（cap0 = 自管理凭据，管理器据此回送转发/路由探针）。
            let name = (message.payload >> 8) & SERVICE_NAME_MASK;
            let behavior = behavior_for(name);
            let slot = behavior.wrapping_sub(1) as usize;
            if let Some(authority) = message.capabilities[0]
                && behavior != SERVICE_BEHAVIOR_NONE
                && slot < SERVICES
                && registry[slot].is_none()
                && {
                    #[cfg(feature = "driver-death")]
                    {
                        slot != DRIVER_DEATH_SLOT
                            || driver_death_beta.is_none_or(|(_, cookie)| source_cookie == cookie)
                    }
                    #[cfg(not(feature = "driver-death"))]
                    {
                        true
                    }
                }
            {
                let id = message.payload & 0xff;
                registry[slot] = Some(Endpoint {
                    id,
                    authority,
                    behavior,
                });
                if let Some(seg) = segment {
                    if behavior == SERVICE_BEHAVIOR_ALPHA {
                        let _ = runtime
                            .write_user_bytes(USER_SEG_VA + OFF_REG_A_NAME, &name.to_le_bytes());
                    } else if behavior == SERVICE_BEHAVIOR_BETA {
                        // BETA announces itself only after its device probe and reset.
                        #[cfg(feature = "iommu-probe")]
                        if let Some(peer) = iommu_peer.take() {
                            peer.finish(&runtime);
                        }
                        let _ = runtime
                            .write_user_bytes(USER_SEG_VA + OFF_REG_B_NAME, &name.to_le_bytes());
                        // 把**管理器收集到的**端点 id 写回，与管理器收到的注册名同源。
                        let _ = runtime
                            .write_user_bytes(USER_SEG_VA + OFF_BETA_SELF, &id.to_le_bytes());
                    } else {
                        let _ = runtime.write_user_bytes(
                            USER_SEG_VA + base_id_offset(slot),
                            &id.to_le_bytes(),
                        );
                    }
                    let _ = seg;
                }
            }
        } else if message.payload >> 48 == STAGE5_TTY_READY_TAG >> 48 {
            // 阶段 5 片 C：tty 服务就绪。管理器铸一块 COM1 设备给它做字节流后端，另铸一块
            // 只留给自己的见证行输出（两块独立权威，互不转移）。
            if let Some(authority) = message.capabilities[0]
                && tty.is_none()
            {
                let id = message.payload & 0xff;
                tty = Some(Endpoint {
                    id,
                    authority,
                    behavior: 0,
                });
                if let Ok(dev) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT)
                    && runtime
                        .send(
                            TaskId::from_raw(id as u32),
                            authority,
                            SERVICE_DEV_CAP_TAG,
                            &[dev],
                        )
                        .is_err()
                {
                    // 发送失败时 cap 未被移动，仍由管理器持有；显式归还避免泄漏。
                    let _ = runtime.cap_drop(dev);
                }
                if let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT) {
                    mgr_serial = Some(serial);
                    if let Ok((dev, source)) = runtime.dev_irq_create(4) {
                        if let Ok(source_id) = runtime.dev_irq_subscribe(source) {
                            tty_irq = Some((dev, source_id));
                            let _ = runtime.dev_ioport_out(serial, IOPORT_BASE + 1, 1);
                            if let Ok(mcr) = runtime.dev_ioport_in(serial, IOPORT_BASE + 4) {
                                let _ = runtime.dev_ioport_out(serial, IOPORT_BASE + 4, mcr | 8);
                            }
                            tty_drain = true;
                        } else {
                            let _ = runtime.dev_destroy(dev);
                            let _ = runtime.cap_drop(dev);
                        }
                        let _ = runtime.cap_drop(source);
                    }
                }
            }
        } else if message.payload >> 48 == STAGE5_TTY_WRITE_TAG >> 48 {
            // C 的 write(1/2)：管理器逐字节转发给 tty。字节流不设长度上限；只保留前两条用于
            // 固定探针的 CIO 见证。
            let fd = (message.payload >> 16) & 0xff;
            let byte = (message.payload >> 24) & 0xff;
            if fd == 1 || fd == 2 {
                if echo_mode {
                    echo_len += 1;
                    echo_hash = native_app_hash(echo_hash, byte as u8);
                }
                if tty_write_count < 2 {
                    tty_writes[tty_write_count] = (fd, byte);
                }
                tty_write_count += 1;
                // 7.1-C 联合镜像（abi-joint）：管理器直接回显 C 客户端 stdout。
                // 逐字节经 tty 服务转发时实测先丢字节（约一条内核队列深度）后
                // 使整场停摆；管理器在自身消息循环内同步写串口无此问题。仅限
                // 该诊断配置；默认配置仍走 tty 转发。
                #[cfg(feature = "abi-joint")]
                if let Some(serial) = mgr_serial {
                    let _ = runtime.dev_ioport_out(serial, IOPORT_BASE, byte as u8);
                }
                #[cfg(not(feature = "abi-joint"))]
                if let Some(endpoint) = tty {
                    // M5：echo 走独立 tag，tty 不输出探针诊断行。
                    let payload = if echo_mode || scenario.isolation_mode() == 4 {
                        (message.payload & 0x0000_ffff_ffff_ffff) | STAGE5_ECHO_WRITE_TAG
                    } else {
                        message.payload
                    };
                    let _ = runtime.send(
                        TaskId::from_raw(endpoint.id as u32),
                        endpoint.authority,
                        payload,
                        &[],
                    );
                }
                if !echo_mode
                    && scenario.isolation_mode() != 4
                    && !recovery_mode
                    && tty_write_count == 2
                    && let Some(serial) = mgr_serial
                {
                    let sender = (message.payload >> 32) & 0xff;
                    // tty 的数据字节没有换行；先换行，避免见证行被 'h'/'i' 前缀。
                    let _ = serial_puts(&runtime, serial, b"\r\nCIO|task=");
                    let _ = serial_dec(&runtime, serial, sender);
                    for (fd, byte) in tty_writes {
                        let _ = serial_puts(&runtime, serial, b";fd=");
                        let _ = serial_dec(&runtime, serial, fd);
                        let _ = serial_puts(&runtime, serial, b";ch=");
                        let _ = serial_dec(&runtime, serial, byte);
                    }
                    let _ = serial_puts(&runtime, serial, b"\r\n");
                }
            }
        } else if message.payload >> 48 == STAGE5_TTY_ACK_TAG >> 48 {
            tty_ack = true;
        } else if message.payload >> 48 == STAGE5_TTY_SYNC_ACK_TAG >> 48 {
            tty_sync_ack = true;
        } else if matches!(
            message.payload >> 48,
            tag if tag == SERVICE_VFS_OPEN_TAG >> 48
                || tag == SERVICE_VFS_CHMOD_TAG >> 48
                || tag == SERVICE_VFS_PATH_TAG >> 48
                || tag == SERVICE_VFS_MUTATE_TAG >> 48
                || tag == SERVICE_VFS_COMMIT_TAG >> 48
                || tag == SERVICE_VFS_PAIR_TAG >> 48
                || tag == SERVICE_VFS_PAIR_COMMIT_TAG >> 48
                || tag == SERVICE_VFS_LINK_READ_TAG >> 48
        ) {
            // M8/M13a：C 适配层 → 管理器 → 存储服务。rootfs 授权在 C 创建时一次建立；这里只做
            // 路由，不解析文件路径。OPEN/PATH/COMMIT、双路径暂存与 readlink 分段都原样转发；
            // 只有 COMMIT/PAIR_COMMIT/LINK_READ 会设置应答槽。
            let tag = message.payload >> 48;
            let is_commit = tag == SERVICE_VFS_COMMIT_TAG >> 48;
            let is_pair_commit = tag == SERVICE_VFS_PAIR_COMMIT_TAG >> 48;
            let is_link_read = tag == SERVICE_VFS_LINK_READ_TAG >> 48;
            let client = if is_commit || is_pair_commit {
                ((message.payload >> SERVICE_VFS_COMMIT_CLIENT_SHIFT) & 0xff) as u32
            } else if is_link_read {
                ((message.payload >> SERVICE_VFS_LINK_CLIENT_SHIFT) & 0xff) as u32
            } else {
                0
            };
            let forwarded = if file_authorized {
                registry[STORE_SLOT].is_some_and(|store| {
                    runtime
                        .send(
                            TaskId::from_raw(store.id as u32),
                            store.authority,
                            message.payload,
                            &[],
                        )
                        .is_ok()
                })
            } else {
                false
            };
            if forwarded {
                if is_commit || is_pair_commit || is_link_read {
                    file_client = Some(client);
                }
            } else if let Some(send) = client_send {
                // 授权/转发失败也必须回送**同一族**的应答；否则 C 任务会在
                // pair/link 通道上过滤掉 FILE_REPLY 并永久阻塞。
                let reply = if is_pair_commit {
                    pack_vfs_pair_reply(
                        (message.payload >> SERVICE_VFS_PAIR_OP_SHIFT) & SERVICE_VFS_PAIR_OP_MASK,
                        SERVICE_FILE_ENOENT,
                        0,
                    )
                } else if is_link_read {
                    SERVICE_VFS_LINK_REPLY_TAG
                        | (SERVICE_FILE_ENOENT << SERVICE_VFS_LINK_OFFSET_SHIFT)
                } else {
                    pack_file_reply(SERVICE_FILE_OP_OPEN, 0, SERVICE_FILE_ENOENT, 0)
                };
                let _ = runtime.send(TaskId::from_raw(client), send, reply, &[]);
            }
        } else if message.payload >> 48 == STAGE5_TTY_MODE_TAG >> 48 {
            // M14：termios 的 ICANON/ECHO 变化（适配层单向通知）。
            if client_send.is_some() {
                tty_input.canonical = message.payload & 1 != 0;
                tty_input.echo = message.payload & 2 != 0;
                tty_input.signals = message.payload & 4 != 0;
                tty_drain = true;
            }
        } else if message.payload >> 48 == STAGE5_TTY_READ_TAG >> 48 {
            if let Some(send) = client_send {
                let sequence = message.payload as u16;
                let max = ((message.payload >> STAGE5_TTY_READ_MAX_SHIFT) & 0xff) as u8;
                if tty_irq.is_none()
                    || !tty_reads.enqueue(
                        source_cookie,
                        send,
                        sequence,
                        max.clamp(1, STAGE5_TTY_READ_CHUNK as u8),
                    )
                {
                    let reply = STAGE5_TTY_READ_REPLY_TAG
                        | (u64::from(sequence) << 32)
                        | (0xff << STAGE5_TTY_READ_COUNT_SHIFT)
                        | 11;
                    let _ = runtime.send(TaskId::from_raw(source_cookie as u32), send, reply, &[]);
                }
                tty_drain = true;
            }
        } else if message.payload >> 48 == STAGE5_TTY_CANCEL_TAG >> 48
            && let Some(client_send) = client_send
        {
            if !tty_reads.cancel(source_cookie, message.payload as u16) {
                // An admission error can race with interruption before its
                // reply is consumed. There are no bytes committed in this case.
                let payload = STAGE5_TTY_CANCEL_ACK_TAG | ((message.payload & 0xffff) << 32) | 1;
                let _ = runtime.send(
                    TaskId::from_raw(source_cookie as u32),
                    client_send,
                    payload,
                    &[],
                );
            }
        } else if message.payload >> 48 == STAGE5_TTY_READ_ACK_TAG >> 48 && client_send.is_some() {
            tty_reads.acknowledge(source_cookie, message.payload as u16);
            tty_drain = true;
        } else if message.payload >> 48 == SERVICE_NET_REQUEST_TAG >> 48 {
            if let Some(client) = file_sessions
                .get(source_cookie as u32 as usize)
                .copied()
                .flatten()
                .filter(|c| c.cookie == source_cookie)
            {
                net.request(source_cookie, client.process, client.reply, message.payload);
            }
        } else if message.payload >> 48 == SERVICE_FILE_REQUEST_TAG >> 48 {
            // M4/M8：已授权的读/写/lseek/close。句柄只能由一次成功的 open 产生；管理器
            // 不解释文件内容或目录，VFS 完全在存储服务侧。
            let op = (message.payload >> SERVICE_FILE_OP_SHIFT) & 0xf;
            let client = ((message.payload >> SERVICE_FILE_CLIENT_SHIFT) & 0xff) as u32;
            let forwarded = if file_authorized {
                registry[STORE_SLOT].is_some_and(|store| {
                    runtime
                        .send(
                            TaskId::from_raw(store.id as u32),
                            store.authority,
                            message.payload,
                            &[],
                        )
                        .is_ok()
                })
            } else {
                false
            };
            if forwarded {
                file_client = Some(client);
            } else if let Some(send) = client_send {
                let fd = (message.payload >> SERVICE_FILE_FD_SHIFT) & 0xf;
                let _ = runtime.send(
                    TaskId::from_raw(client),
                    send,
                    pack_file_reply(op, fd, SERVICE_FILE_ENOENT, 0),
                    &[],
                );
            }
        } else if matches!(
            message.payload >> 48,
            tag if tag == SERVICE_FILE_REPLY_TAG >> 48
                || tag == SERVICE_VFS_PAIR_REPLY_TAG >> 48
                || tag == SERVICE_VFS_LINK_REPLY_TAG >> 48
        ) {
            // M4/M13a：存储服务的同步应答回送 C 任务；无等待者时丢弃。
            if let (Some(client), Some(send)) = (file_client.take(), client_send) {
                let _ = runtime.send(TaskId::from_raw(client), send, message.payload, &[]);
            }
        } else if message.payload >> 48 == SERVICE_VMA_CAP_REQUEST_TAG >> 48 {
            // M10：C 任务首次 mmap 时申请 arena Segment 的映射授权。只有 C 程序运行期
            // (`capacity_probe`) 才有可派生的 stack cap；不能回执时由 C 侧退化为
            // “只 free 不 unmap”，不得让 C 阻塞在 RECV。
            let client = ((message.payload >> SERVICE_VMA_CLIENT_SHIFT) & 0xff) as u32;
            let mut delivered = false;
            if let Some((manager, _, stack, _)) = capacity_probe {
                let authority = client_send.unwrap_or(manager);
                if let Ok(arena) = runtime.cap_derive(stack, ARENA_MAP_RIGHTS) {
                    if runtime
                        .send(
                            TaskId::from_raw(client),
                            authority,
                            pack_vma_cap_reply(0),
                            &[arena],
                        )
                        .is_ok()
                    {
                        delivered = true;
                    } else {
                        let _ = runtime.cap_drop(arena);
                    }
                }
                if !delivered {
                    let _ = runtime.send(
                        TaskId::from_raw(client),
                        authority,
                        pack_vma_cap_reply(1),
                        &[],
                    );
                }
            } else if let Some(send) = client_send {
                let _ = runtime.send(TaskId::from_raw(client), send, pack_vma_cap_reply(1), &[]);
            }
        } else if message.payload >> 48 == STAGE5_C_PROBE_TAG >> 48 {
            // Sender parks after reporting exit; terminate its entire Process
            // before reclaiming the shared stack/data segments.
            // 屏蔽状态字节与 ID 字节后必须等于固定标签（含 0x5a 见证），再记录两者。
            if message.payload & !((0xff << 16) | 0xff) == (STAGE5_C_PROBE_TAG & !0xff) {
                capacity_id = message.payload & 0xff;
                capacity_exit_status = (message.payload >> 16) & 0xff;
            }
            // 7-A 崩溃模式：C 客户端完成五个提交窗口后退出。终止其 Process 并
            // 以退出状态签认，随后置位 stage 1 触发 Linux 侧创建（其共享读取
            // 因此落在最后一次替换后的 Store 上）。
            #[cfg(feature = "store-restart")]
            if scenario.isolation_mode() == 4
                && scenario.crash_cookie != 0
                && source_cookie == scenario.crash_cookie
                && message.payload & !((0xff << 16) | 0xff) == (STAGE5_C_PROBE_TAG & !0xff)
            {
                if let Some((task, stack, data)) = crash_task.take() {
                    let terminated = runtime
                        .process_terminate(task, capacity_exit_status as u8)
                        .is_ok();
                    let _ = runtime.cap_drop(task);
                    // 客户端已死：显式销毁其栈/私有数据段并回收授权通道。泄漏的
                    // Segment 对象或 cap 槽会让后续 Linux 侧的创建越过配额
                    // （create_service 静默返回 None，场景挂起）。
                    let _ = runtime.memseg_destroy(stack);
                    let _ = runtime.cap_drop(stack);
                    if let Some(data) = data {
                        let _ = runtime.memseg_destroy(data);
                        let _ = runtime.cap_drop(data);
                    }
                    if let Some(send) = c_send.take() {
                        let _ = runtime.cap_drop(send);
                    }
                    if let Ok(serial) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT) {
                        let _ = serial_puts(
                            &runtime,
                            serial,
                            b"S7ISOC|case=crash;windows=5;client=c;exit=",
                        );
                        let _ = serial_dec(&runtime, serial, u64::from(capacity_exit_status));
                        let _ = serial_puts(&runtime, serial, b";status=");
                        let _ = serial_dec(
                            &runtime,
                            serial,
                            u64::from(!(terminated && capacity_exit_status == 0)),
                        );
                        let _ = serial_puts(&runtime, serial, b"\n");
                        #[cfg(feature = "abi-joint")]
                        runtime.dev_destroy(serial).unwrap();
                        let _ = runtime.cap_drop(serial);
                    }
                    if !terminated {
                        scenario.done |= 0x4000_0000;
                    }
                    scenario.isolation_stage = 1;
                }
            }
            if let Some((manager, entry_offset, stack, data)) = capacity_probe {
                if runtime
                    .process_terminate(manager, capacity_exit_status as u8)
                    .is_err()
                {
                    continue;
                }
                reap_file_sessions(
                    &runtime,
                    &mut file_sessions,
                    &mut signal_caps,
                    &mut tty_reads,
                );
                let stack_reclaimed = runtime.memseg_destroy(stack).is_ok();
                let data_reclaimed = match data {
                    Some(data) => runtime.memseg_destroy(data).is_ok(),
                    None => true,
                };
                // 字段沿用 `stack_reclaimed`：C 的栈段与私有数据段都必须被回收。
                capacity_stack_reclaimed = stack_reclaimed && data_reclaimed;
                let _ = runtime.cap_drop(stack);
                if let Some(data) = data {
                    let _ = runtime.cap_drop(data);
                }
                if let Some(send) = c_send.take() {
                    let _ = runtime.cap_drop(send);
                }
                let _ = runtime.cap_drop(manager);
                if let (Some(spec), Some(parent_ns)) = (c_probe, isolated_ns) {
                    // Dead 记录仍占 ID 16；合法请求必须确定地返回 ENOSPC。
                    capacity_rejected = runtime.task_create(&TaskSpec {
                        code_segment: spec.code,
                        code_offset: spec.offset_pages,
                        code_pages: spec.pages,
                        load_base: ENDPOINT_CODE_VA,
                        entry: ENDPOINT_CODE_VA + entry_offset,
                        stack_top: ENDPOINT_STACK_VA + FRAME_SIZE,
                        parent_namespace: Some(parent_ns),
                        root_rights: NS_RESOLVE_RIGHTS,
                        initial_capabilities: [None, None],
                        name: spec.name,
                    }) == Err(Error::ResourceExhausted);
                }
            }
            capacity_done = true;
            // M5：C 已退出，说明全部字节已发给 tty；用屏障消息确认它们已落到串口，
            // 之后才允许输出 `ECHO|` 见证并收尾。
            if echo_mode
                && !tty_sync_requested
                && let Some(endpoint) = tty
            {
                let _ = runtime.send(
                    TaskId::from_raw(endpoint.id as u32),
                    endpoint.authority,
                    STAGE5_TTY_SYNC_TAG,
                    &[],
                );
                tty_sync_requested = true;
            }
        } else if message.payload >> 48 == SERVICE_DONE_TAG >> 48 {
            // ③ 端点完成协商。先转发的是 `ALPHA`，故首个 done 属 `ALPHA`。
            if !alpha_done {
                alpha_done = true;
                if segment.is_some() {
                    let _ = runtime.write_user_bytes(
                        USER_SEG_VA + OFF_DONE_ALPHA,
                        &message.payload.to_le_bytes(),
                    );
                }
            } else {
                beta_done = true;
                if segment.is_some() {
                    let _ = runtime.write_user_bytes(
                        USER_SEG_VA + OFF_DONE_BETA,
                        &message.payload.to_le_bytes(),
                    );
                }
            }
        } else if message.payload >> 48 == SERVICE_MARKER_TAG >> 48 {
            // ③' SPEC-106：基础服务自报存在标记（kind 归槽 + 每二进制相异的 marker）。
            let kind = (message.payload >> SERVICE_MARKER_KIND_SHIFT) & 0xff;
            let slot = kind.wrapping_sub(1) as usize;
            if (BASE_FIRST..SERVICES).contains(&slot) && marker[slot] == 0 {
                marker[slot] = message.payload & SERVICE_MARKER_MASK;
                if segment.is_some() {
                    let _ = runtime.write_user_bytes(
                        USER_SEG_VA + base_mark_offset(slot),
                        &marker[slot].to_le_bytes(),
                    );
                }
            }
        } else if message.payload >> 48 == SERVICE_SERVE_TAG >> 48 {
            // ③'' SPEC-106/110：基础服务的**定序状态应答**（kind 归槽，按到达顺序填该服务的第
            // 0/1/2 槽——同一发送者到同一服务保序，故推进 A、推进 B、查询的应答依序落位）。
            let kind = (message.payload >> 32) & 0xff;
            let slot = kind.wrapping_sub(1) as usize;
            let wanted = probes_for(slot);
            if (BASE_FIRST..SERVICES).contains(&slot) && reply_count[slot] < wanted {
                let index = reply_count[slot];
                reply_count[slot] += 1;
                if segment.is_some() {
                    // 前 `SERVICE_SERVE_PROBES` 条落状态槽；Namespace 服务的第 4 条落代理解析槽。
                    let offset = if index < SERVICE_SERVE_PROBES {
                        base_reply_offset(slot) + index * 8
                    } else {
                        OFF_NS_RESOLVED
                    };
                    let _ = runtime
                        .write_user_bytes(USER_SEG_VA + offset, &message.payload.to_le_bytes());
                    // 三个**基础服务**的定序应答齐 ⇒ 服务数 +1（`services` 语义不变，SPEC-114 的
                    // 用户态驱动走自己的受控端口握手，不并入该计数）。
                    if reply_count[slot] == wanted && slot < BASE_FIRST + BASE_COUNT {
                        served += 1;
                        let _ = runtime
                            .write_user_bytes(USER_SEG_VA + OFF_SERVICES, &served.to_le_bytes());
                    }
                }
            }
        }

        // ⓪' SPEC-105/106：cap、参数与共享段齐全即创建端点（表驱动）——建端点证据写回共享段，故
        // 须待客户端 Hello 把段映射进本根之后。DG-5-4c 恢复模式无新共享段，仍按表重建基础服务。
        let service_parent = isolated_ns.filter(|_| segment.is_some() || recovery_mode);
        if let Some(parent_ns) = service_parent {
            let mut slot = if recovery_mode { BASE_FIRST } else { 0 };
            let slot_limit = if recovery_mode {
                BASE_FIRST + BASE_COUNT
            } else {
                SERVICES
            };
            while slot < slot_limit {
                let parent_ns = if prima_user::domain_probe::ENABLED && slot < 2 {
                    if domain_roots[slot].is_none() {
                        domain_roots[slot] = runtime.namespace_create().ok();
                    }
                    domain_roots[slot].unwrap_or(parent_ns)
                } else {
                    parent_ns
                };
                if !created_slot[slot]
                    && let Some(spec) = pending[slot]
                    && let Some((_token, manager, _entry, stack, data)) = create_service(
                        &runtime,
                        &self_cap,
                        parent_ns,
                        &spec,
                        slot,
                        &mut created_slot,
                        false,
                        None,
                        if scenario.enabled() {
                            // Base services use the same proven role budgets as
                            // ordinary boot, at the scenario's disjoint VA.
                            // Reserve the large scenario stack for its clients.
                            Some((
                                if spec.name == SERVICE_NAME_STORE {
                                    STORE_STACK_PAGES
                                } else {
                                    SERVICE_STACK_PAGES
                                },
                                SCENARIO_STACK_VA,
                            ))
                        } else {
                            None
                        },
                        None,
                        service_group,
                        recovery_mode,
                    )
                {
                    #[cfg(feature = "service-group")]
                    let _ = supervisor.add_member(manager.as_raw());
                    if slot < 2 {
                        domain_managers[slot] = Some(manager);
                    }
                    #[cfg(feature = "driver-death")]
                    if slot == DRIVER_DEATH_SLOT {
                        // 独立监督 BETA 驱动实例：记录完整 Task cookie（含代次）与 epoch 1。
                        let now = runtime.physical_ticks().unwrap_or(0).saturating_mul(10);
                        if let Ok(cookie) = runtime.send_target_cookie(manager)
                            && cookie != 0
                            && driver_supervisor
                                .bind_instance(DRIVER_DEATH_SLOT, 1, cookie, now)
                                .is_ok()
                        {
                            // 绑定本身不是探针结束，更不是服务可用；不调用
                            // `on_instance_ready`/`on_service_ready`。
                            driver_death_beta = Some((TaskId::from_raw(cookie as u32), cookie));
                        }
                    }
                    if slot == STORE_SLOT {
                        store_manager = Some(manager);
                        #[cfg(feature = "store-restart")]
                        {
                            store_stack = Some(stack);
                            store_data = data;
                        }
                    }
                    let _ = data;
                    created += 1;
                    stack_segs[slot] = stack.as_raw();
                    if segment.is_some() {
                        let _ = runtime.write_user_bytes(
                            USER_SEG_VA + OFF_MGR_CREATED,
                            &created.to_le_bytes(),
                        );
                    }
                }
                slot += 1;
            }
            #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
            if driver_r4.is_none()
                && let Some((old_task, old_cookie)) = driver_death_beta
                && let Some(spec) = pending[DRIVER_DEATH_SLOT]
            {
                let app = driver_death_spawn_role(
                    &runtime,
                    &self_cap,
                    parent_ns,
                    spec,
                    driver_recovery::DYNAMIC_APP_NAME,
                    service_group,
                );
                let other = driver_death_spawn_role(
                    &runtime,
                    &self_cap,
                    parent_ns,
                    spec,
                    driver_recovery::OTHER_DOMAIN_NAME,
                    service_group,
                );
                if let (Some(app), Some(other)) = (app, other) {
                    let old_send = domain_managers[DRIVER_DEATH_SLOT]
                        .and_then(|cap| runtime.cap_derive(cap, TASK_SEND_RIGHTS).ok());
                    driver_r4 = Some(DriverR4State::new(
                        app, other, old_task, old_cookie, old_send,
                    ));
                    driver_recovery::diag_value(&runtime, b"r4_roles", 1);
                } else {
                    driver_recovery::diag_flag(&runtime, b"r4_roles_failed");
                }
            }
            // 阶段 5 片 C：tty 服务在建端点阶段创建，早于 C 探针；它随后自报就绪。
            // 只尝试一次：失败后重试只会重复铸造/回滚 cap，缺失的证据由 QEMU 验收暴露。
            if !tty_created && let Some(spec) = tty_pending {
                let mut tty_slot = [false; SERVICES];
                let created = create_service(
                    &runtime,
                    &self_cap,
                    parent_ns,
                    &spec,
                    DRIVER_SLOT,
                    &mut tty_slot,
                    false,
                    None,
                    None,
                    None,
                    service_group,
                    recovery_mode,
                );
                #[cfg(feature = "service-group")]
                if let Some((_token, manager, _entry, _stack, _data)) = created {
                    let _ = supervisor.add_member(manager.as_raw());
                }
                #[cfg(not(feature = "service-group"))]
                let _ = created;
                tty_created = true;
            }
            // P2b-4：Store 已处理完段 + 三条探针（同一发送者 FIFO）后，两
            // 个场景客户端才创建并注册，避免落在 Store 尚未挂载的窗口。
            if scenario.enabled()
                && !scenario_attempted
                && reply_count[STORE_SLOT] >= probes_for(STORE_SLOT)
            {
                #[cfg(feature = "abi-joint")]
                if scenario.isolation_crash.is_some() && !ledger_ready {
                    if ledger_waiting.is_none() {
                        let phase = u8::from(scenario.isolation_revoke.is_none());
                        let store = registry[STORE_SLOT].unwrap();
                        runtime
                            .send(
                                TaskId::from_raw(store.id as u32),
                                store.authority,
                                prima_runtime::protocol::JOINT_LEDGER | u64::from(phase),
                                &[],
                            )
                            .unwrap();
                        ledger_waiting = Some(phase);
                    }
                    continue;
                }
                scenario_attempted = true;
                let mut create_client = |mut spec: Pending| -> Option<(u64, u64, Capability)> {
                    if scenario.whitelist && spec.name == SERVICE_NAME_LINUX_MATRIX {
                        spec.name = SERVICE_NAME_LINUX_SHARED;
                    }
                    create_service(
                        &runtime,
                        &self_cap,
                        parent_ns,
                        &spec,
                        0,
                        &mut scenario_slot,
                        false,
                        None,
                        Some((SCENARIO_STACK_PAGES, SCENARIO_STACK_VA)),
                        if spec.name == SERVICE_NAME_LINUX_SCENARIO
                            || spec.name == SERVICE_NAME_LINUX_MATRIX
                            || spec.name == SERVICE_NAME_LINUX_SHARED
                        {
                            Some(SCENARIO_ROOT_RIGHTS)
                        } else {
                            None
                        },
                        service_group,
                        false,
                    )
                    .and_then(|(_token, manager, _entry, _stack, _data)| {
                        #[cfg(feature = "abi-joint")]
                        if spec.name == SERVICE_NAME_ABI_REVOKE {
                            joint_clients[0] = Some((manager, _stack, _data));
                        }
                        #[cfg(feature = "service-group")]
                        let _ = supervisor.add_member(manager.as_raw());
                        let cookie = runtime.send_target_cookie(manager).ok()?;
                        Some((u64::from(cookie as u32), cookie, manager))
                    })
                };
                if matches!(scenario.isolation_mode(), 1 | 3) {
                    if let Some(spec) = scenario.isolation_quota.or(scenario.isolation_revoke)
                        && let Some((id, cookie, _task)) = create_client(spec)
                    {
                        scenario.isolation_id = Some(id);
                        scenario.isolation_cookie = cookie;
                    }
                } else if scenario.isolation_mode() == 4 {
                    // 7-A 崩溃模式：创建默认 C 客户端（stage5-async 崩溃点探针）。
                    // 它自行武装五个冻结窗口、等待 Store 死亡并向管理器请求替换；
                    // 退出报告（STAGE5_C_PROBE_TAG）触发 Linux 侧创建。授权与
                    // 栈准备沿白名单 C 任务的次序：先建任务，再绑定/解析 rootfs
                    // （创建前多占 cap 槽会让 task_create 越过上限）。
                    #[cfg(feature = "store-restart")]
                    if let Some(spec) = scenario.isolation_crash {
                        let mut crash_slot = [false; SERVICES];
                        if let Some((_token, manager, _entry, stack, data)) = create_service(
                            &runtime,
                            &self_cap,
                            parent_ns,
                            &spec,
                            0,
                            &mut crash_slot,
                            true,
                            None,
                            None,
                            None,
                            service_group,
                            cfg!(feature = "abi-joint"),
                        ) {
                            if !rootfs_bound
                                && let Ok(copy) = runtime.cap_derive(self_cap, TASK_SEND_DERIVE)
                            {
                                let result =
                                    runtime.namespace_bind(parent_ns, SERVICE_VFS_ROOT_PATH, copy);
                                rootfs_bound = result.is_ok();
                                if !rootfs_bound {
                                    let _ = runtime.cap_drop(copy);
                                } else if let Ok(resolve) =
                                    runtime.cap_derive(parent_ns, NS_RESOLVE_RIGHTS)
                                {
                                    let resolved = runtime.namespace_resolve(
                                        resolve,
                                        SERVICE_VFS_ROOT_PATH,
                                        TASK_SEND_RIGHTS,
                                    );
                                    let _ = runtime.cap_drop(resolve);
                                    file_authorized = match resolved {
                                        Ok(cap) => {
                                            let _ = runtime.cap_drop(cap);
                                            true
                                        }
                                        Err(_) => false,
                                    };
                                }
                            }
                            if let Ok(send) = runtime.cap_derive(manager, TASK_SEND_RIGHTS) {
                                c_send = Some(send);
                            }
                            let cookie = runtime.send_target_cookie(manager).unwrap_or(0);
                            restart_probe_cookie = cookie;
                            scenario.crash_cookie = cookie;
                            crash_task = Some((manager, stack, data));
                        } else {
                            scenario.done |= 0x4000_0000;
                        }
                    }
                } else {
                    if let Some(spec) = scenario.linux.or(scenario.linux_matrix)
                        && let Some((id, cookie, task)) = create_client(spec)
                    {
                        scenario.linux_id = Some(id);
                        scenario.linux_cookie = cookie;
                        scenario.linux_task = Some(task);
                    }
                    if let Some(spec) = scenario.native
                        && let Some((id, cookie, _task)) = create_client(spec)
                    {
                        scenario.native_id = Some(id);
                        scenario.native_cookie = cookie;
                    }
                    if let Some(spec) = scenario.isolation_fault
                        && let Some((id, cookie, _task)) = create_client(spec)
                    {
                        scenario.isolation_id = Some(id);
                        scenario.isolation_cookie = cookie;
                    }
                }
            }
            // 7-A 配额/撤销隔离：原生侧就绪（配额耗尽并保持 / 派生授权建立并
            // 保持）后才创建 Linux 侧；这样另一侧在保持窗口内的进展是确定的，
            // 不依赖调度顺序。崩溃模式在 C 客户端退出后（stage 1 由退出处理置位）
            // 创建 Linux 侧，使其两次共享读取落在替换后的 Store 上。
            if (matches!(scenario.isolation_mode(), 1 | 3)
                || (cfg!(feature = "store-restart") && scenario.isolation_mode() == 4))
                && scenario.isolation_stage == 1
                && scenario.linux_id.is_none()
                && let Some(spec) = scenario.linux.or(scenario.linux_matrix).map(|mut spec| {
                    spec.name = if cfg!(feature = "abi-joint") && scenario.isolation_mode() == 3 {
                        prima_runtime::protocol::SERVICE_NAME_LINUX_JOINT
                    } else {
                        SERVICE_NAME_LINUX_QUOTA
                    };
                    spec
                })
                && let Some((_token, manager, _entry, _stack, _data)) = create_service(
                    &runtime,
                    &self_cap,
                    parent_ns,
                    &spec,
                    0,
                    &mut scenario_slot,
                    false,
                    None,
                    Some((SCENARIO_STACK_PAGES, SCENARIO_STACK_VA)),
                    Some(SCENARIO_ROOT_RIGHTS),
                    service_group,
                    // 7-A 崩溃模式：五次 Store 替换 + C 客户端退出已把 18 槽任务表
                    // 推到 17 条（Dead 墓碑占位不复用），表外 id 因资源残留被判
                    // busy 时 free_id 耗尽——按 DG-5-4e 复用 Dead 槽。
                    cfg!(feature = "store-restart") && scenario.isolation_mode() == 4,
                )
                && let Ok(cookie) = runtime.send_target_cookie(manager)
            {
                #[cfg(feature = "service-group")]
                let _ = supervisor.add_member(manager.as_raw());
                #[cfg(feature = "abi-joint")]
                {
                    joint_clients[1] = Some((manager, _stack, _data));
                }
                scenario.linux_id = Some(u64::from(cookie as u32));
                scenario.linux_cookie = cookie;
                scenario.linux_task = Some(manager);
            }
            // 7-A：双白名单镜像的最小服务集——等待 tty 就绪后创建原生/POSIX
            // C 白名单任务（sbase cat），使用与常规托管程序相同的 C 栈/参数
            // 通道，但该会话在 Store 固定绑定 `/native` 策略视图（管理器在
            // SERVICE_SESSION_REGISTER 时按 capacity_probe 主体下发 policy）。
            if scenario.whitelist
                && tty.is_some()
                && capacity_probe.is_none()
                && !capacity_done
                && let Some(spec) = c_probe
            {
                let c_args = echo_args_pending.map(|(offset_pages, pages)| ArgsImage {
                    image: image_cap,
                    offset_pages,
                    pages,
                });
                echo_mode = echo_args_pending.is_some();
                if let Some((_token, manager, entry, stack, data)) = create_service(
                    &runtime,
                    &self_cap,
                    parent_ns,
                    &spec,
                    DRIVER_SLOT,
                    &mut created_slot,
                    true,
                    c_args,
                    None,
                    None,
                    service_group,
                    false,
                ) {
                    #[cfg(feature = "service-group")]
                    let _ = supervisor.add_member(manager.as_raw());
                    if !rootfs_bound
                        && let Ok(copy) = runtime.cap_derive(self_cap, TASK_SEND_DERIVE)
                    {
                        let result = runtime.namespace_bind(parent_ns, SERVICE_VFS_ROOT_PATH, copy);
                        rootfs_bound = result.is_ok();
                        if !rootfs_bound {
                            let _ = runtime.cap_drop(copy);
                        } else if let Ok(resolve) = runtime.cap_derive(parent_ns, NS_RESOLVE_RIGHTS)
                        {
                            let resolved = runtime.namespace_resolve(
                                resolve,
                                SERVICE_VFS_ROOT_PATH,
                                TASK_SEND_RIGHTS,
                            );
                            let _ = runtime.cap_drop(resolve);
                            file_authorized = match resolved {
                                Ok(cap) => {
                                    let _ = runtime.cap_drop(cap);
                                    true
                                }
                                Err(_) => false,
                            };
                        }
                    }
                    if let Ok(send) = runtime.cap_derive(manager, TASK_SEND_RIGHTS) {
                        c_send = Some(send);
                    }
                    capacity_probe = Some((manager, entry, stack, data));
                    c_probe = None;
                } else {
                    capacity_done = true;
                }
            }
        }

        // DG-5-4c：恢复模式没有新的客户端共享段，跳过仅用于首次协商的旧流程；
        // 基础服务交接（probe_sent）与名字发布仍在下方执行。
        if let Some(seg) = segment {
            // ④ 首次转发：`ALPHA` 行为（既有 `service_negotiated` 见证的产出方）。以注册表就绪为准，
            // 与基础服务的注册互不耦合。
            #[cfg(feature = "driver-death")]
            let beta_present = registry[1].is_some() || driver_death_handled;
            #[cfg(not(feature = "driver-death"))]
            let beta_present = registry[1].is_some();
            if registry[0].is_some() && beta_present && !alpha_forwarded {
                if let Some(alpha) = registry[0]
                    && let Ok(copy) = runtime.cap_derive(seg, RW_DERIVE)
                {
                    forward(&runtime, &alpha, copy);
                }
                alpha_forwarded = true;
            }

            // ⑤ 读客户端写入共享段的**请求名**并按名解析，再二次转发到解析到的行为。
            if alpha_done && !beta_forwarded {
                let requested = runtime
                    .read_user_u64(USER_SEG_VA + SERVICE_NAME_OFFSET)
                    .unwrap_or(0);
                let resolved = behavior_for(requested);
                let selected_unknown = behavior_for(SERVICE_NAME_UNKNOWN);
                let _ =
                    runtime.write_user_bytes(USER_SEG_VA + OFF_RESOLVED, &resolved.to_le_bytes());
                let _ = runtime
                    .write_user_bytes(USER_SEG_VA + OFF_UNKNOWN, &selected_unknown.to_le_bytes());
                let slot = resolved.wrapping_sub(1) as usize;
                if resolved != SERVICE_BEHAVIOR_NONE
                    && slot < SERVICES
                    && let Some(endpoint) = registry[slot]
                    && {
                        #[cfg(feature = "driver-death")]
                        {
                            slot != DRIVER_DEATH_SLOT
                        }
                        #[cfg(not(feature = "driver-death"))]
                        {
                            true
                        }
                    }
                    && let Ok(copy) = runtime.cap_derive(seg, RW_DERIVE)
                {
                    forward(&runtime, &endpoint, copy);
                } else {
                    // 未注册名（`NONE`）被拒绝、不转发：无第二个 done，直接允许收尾。
                    beta_done = true;
                }
                beta_forwarded = true;
            }

            // ⑤' SPEC-106/110：三个基础服务都已注册即各发**定序三条**请求（推进 A、推进 B、查询，
            // 只发一次）。同一发送者保序，故服务按推进→推进→查询处理，应答依序落位各自的状态槽。
            #[cfg(feature = "disk-store")]
            if !disk_connected
                && beta_done
                && let (Some(beta), Some(store)) = (registry[1], registry[STORE_SLOT])
                && let (Some(beta_root), Some(store_root)) = (domain_managers[1], store_manager)
                && let Ok(reply) = runtime.cap_derive(store_root, TASK_SEND_RIGHTS)
                && let Ok(send) = runtime.cap_derive(beta_root, TASK_SEND_RIGHTS)
                && let Ok(buffer) = runtime.memseg_create(2, RW_DERIVE)
                && let Ok(copy) = runtime.cap_derive(buffer, RW_DERIVE)
            {
                #[cfg(feature = "disk-test")]
                prima_user::disk_witness::diagnostic(10);
                use prima_runtime::device::block::{ATTACH, CONNECT};
                let _ = runtime.send(
                    TaskId::from_raw(beta.id as u32),
                    beta.authority,
                    CONNECT | store.id,
                    &[buffer, reply],
                );
                let _ = runtime.send(
                    TaskId::from_raw(store.id as u32),
                    store.authority,
                    ATTACH | beta.id,
                    &[send, copy],
                );
                disk_connected = true;
            }
        }
        if !probe_sent
            && (!cfg!(feature = "disk-store") || beta_done)
            && registry[BASE_FIRST].is_some()
            && registry[BASE_FIRST + 1].is_some()
            && registry[BASE_FIRST + 2].is_some()
        {
            // SPEC-111：把客户端共享段的**只读派生副本**绑定到专用路径 `svc`，供 Namespace 服务
            // 代理解析——绑定是**纯 ring3 行为**（管理器持带 `NsBind` 的父 Namespace）。用派生副本
            // 而非原段：`bind` 会把 cap 移入 Namespace，原段仍须交回 init。
            if let Some(ns_cap) = ns
                && let Some(seg) = segment
                && let Ok(entry) = runtime.cap_derive(seg, RW_DERIVE)
            {
                let _ = runtime.namespace_bind(ns_cap, "svc", entry);
            }
            // SPEC-111：先给 Namespace 服务**运行期移交**一份 `NsResolve` 只读 Namespace 副本——
            // 保留无 cap 唤醒 + 带 cap 消息的两条连续发送协议；阶段 2 直投修复已解除
            // 内核限制。只有该服务收到，故 log/store 始终无 Namespace 权限（最小权限）。
            if let Some(ns_cap) = ns
                && let Some(ns_ep) = registry[NS_SLOT]
                && let Ok(copy) = runtime.cap_derive(ns_cap, NS_RESOLVE_RIGHTS)
            {
                let task = TaskId::from_raw(ns_ep.id as u32);
                let _ = send_startup(&runtime, task, ns_ep.authority, SERVICE_WAKE_TAG, &[]);
                let _ = send_startup(&runtime, task, ns_ep.authority, SERVICE_NS_CAP_TAG, &[copy]);
            }
            // SPEC-112：为日志/存储服务各 `SYS_MEMSEG_CREATE` 一个持久化段并**运行期移交**——
            // 服务把它映射进自身根后据此落日志/落数据。句柄先写回共享段（内核侧核验），再以
            // 「无 cap 唤醒 + 带 cap 消息」两条连发移交（接收方可能阻塞在 recv）。Namespace 服务
            // 不持段（最小权限）。移交先于下面的定序请求——同一发送者保序，故服务必先收到段。
            let mut slot = BASE_FIRST;
            while slot < BASE_FIRST + BASE_COUNT {
                if slot != NS_SLOT
                    && let Some(endpoint) = registry[slot]
                {
                    #[cfg(all(feature = "store-restart", feature = "service-supervisor"))]
                    let storage = if slot == STORE_SLOT {
                        store_segment.take()
                    } else {
                        runtime.memseg_create(1, RW).ok()
                    };
                    #[cfg(not(all(feature = "store-restart", feature = "service-supervisor")))]
                    let storage = runtime
                        .memseg_create(
                            if slot == STORE_SLOT {
                                STORE_SEGMENT_PAGES
                            } else {
                                1
                            },
                            RW,
                        )
                        .ok();
                    if let Some(storage) = storage {
                        if let Some(seg) = segment {
                            let _ = runtime.write_user_bytes(
                                USER_SEG_VA + base_seg_offset(slot),
                                &storage.as_raw().to_le_bytes(),
                            );
                            let _ = seg;
                        }
                        #[cfg(all(feature = "store-restart", not(feature = "service-supervisor")))]
                        if slot == STORE_SLOT {
                            store_segment = Some(storage);
                        }
                        let task = TaskId::from_raw(endpoint.id as u32);
                        let _ =
                            send_startup(&runtime, task, endpoint.authority, SERVICE_WAKE_TAG, &[]);
                        #[cfg(all(feature = "store-restart", not(feature = "service-supervisor")))]
                        if slot == STORE_SLOT {
                            for (index, slot_chunk) in store_volume.iter_mut().enumerate() {
                                if let Ok(chunk) =
                                    runtime.memseg_create(STORE_VOLUME_CHUNK_PAGES, RW)
                                {
                                    *slot_chunk = Some(chunk);
                                    if let Ok(copy) = runtime.cap_derive(chunk, RW_DERIVE) {
                                        let _ = send_startup(
                                            &runtime,
                                            task,
                                            endpoint.authority,
                                            prima_runtime::protocol::SERVICE_STORE_VOLUME_TAG
                                                | index as u64,
                                            &[copy],
                                        );
                                    }
                                }
                            }
                        }
                        #[cfg(all(feature = "store-restart", feature = "service-supervisor"))]
                        if slot == STORE_SLOT {
                            for (index, slot_chunk) in store_volume.iter_mut().enumerate() {
                                if let Some(chunk) = slot_chunk.take() {
                                    let _ = send_startup(
                                        &runtime,
                                        task,
                                        endpoint.authority,
                                        prima_runtime::protocol::SERVICE_STORE_VOLUME_TAG
                                            | index as u64,
                                        &[chunk],
                                    );
                                }
                            }
                        }
                        #[cfg(all(feature = "store-restart", not(feature = "service-supervisor")))]
                        let forward = if slot == STORE_SLOT {
                            runtime.cap_derive(storage, RW_DERIVE).ok()
                        } else {
                            Some(storage)
                        };
                        #[cfg(any(
                            not(feature = "store-restart"),
                            all(feature = "store-restart", feature = "service-supervisor")
                        ))]
                        let forward = Some(storage);
                        if let Some(seg) = forward {
                            let _ = send_startup(
                                &runtime,
                                task,
                                endpoint.authority,
                                SERVICE_SEG_TAG,
                                &[seg],
                            );
                        }
                    }
                }
                slot += 1;
            }
            let mut slot = BASE_FIRST;
            while slot < BASE_FIRST + BASE_COUNT {
                if let Some(endpoint) = registry[slot] {
                    let task = TaskId::from_raw(endpoint.id as u32);
                    let _ = send_startup(
                        &runtime,
                        task,
                        endpoint.authority,
                        pack_service_request(SERVICE_SERVE_OP_ADVANCE, SERVICE_SERVE_ARG_A),
                        &[],
                    );
                    let _ = send_startup(
                        &runtime,
                        task,
                        endpoint.authority,
                        pack_service_request(SERVICE_SERVE_OP_ADVANCE, SERVICE_SERVE_ARG_B),
                        &[],
                    );
                    let _ = send_startup(
                        &runtime,
                        task,
                        endpoint.authority,
                        pack_service_request(SERVICE_SERVE_OP_QUERY, 0),
                        &[],
                    );
                    // SPEC-111：Namespace 服务多一条**代理解析**请求——它持有内核给的 `NsResolve`
                    // 结构性根，据此调 `SYS_NS_RESOLVE` 返回内核命名空间树的句柄。
                    if slot == NS_SLOT {
                        let _ = send_startup(
                            &runtime,
                            task,
                            endpoint.authority,
                            pack_service_request(SERVICE_SERVE_OP_RESOLVE, 0),
                            &[],
                        );
                    }
                }
                slot += 1;
            }
            probe_sent = true;
        }

        // ⑤'' SPEC-114：**用户态驱动**的受控 I/O 握手。独立于上面的一次性基础服务探针块：那个块由
        // 「三个基础服务已注册」触发，而驱动不属于它们（`served` 也不计入驱动）。管理器
        // `SYS_DEV_IOPORT_CREATE` 铸一个覆盖 COM1 的 `Device(IOPortRange)`，句柄写回共享段（内核侧
        // 核验其为活的内核 `Device`），再运行期移交给驱动；随后两条受控端口请求。
        if !driver_sent
            && registry[DRIVER_SLOT].is_some()
            && segment.is_some()
            && let Some(driver) = registry[DRIVER_SLOT]
            && let Ok(dev) = runtime.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT)
        {
            if let Some(seg) = segment {
                let _ = runtime
                    .write_user_bytes(USER_SEG_VA + OFF_DRIVER_DEV, &dev.as_raw().to_le_bytes());
                let _ = seg;
            }
            let task = TaskId::from_raw(driver.id as u32);
            let _ = send_startup(&runtime, task, driver.authority, SERVICE_WAKE_TAG, &[]);
            let _ = send_startup(
                &runtime,
                task,
                driver.authority,
                SERVICE_DEV_CAP_TAG,
                &[dev],
            );
            let _ = send_startup(
                &runtime,
                task,
                driver.authority,
                pack_service_request(SERVICE_SERVE_OP_IOPORT_RW, 0),
                &[],
            );
            let _ = send_startup(
                &runtime,
                task,
                driver.authority,
                pack_service_request(SERVICE_SERVE_OP_IOPORT_OOR, 0),
                &[],
            );
            driver_sent = true;
        }

        #[cfg(feature = "manager-recovery")]
        if recovery_mode
            && !recovery_ready
            && probe_sent
            && reply_count[STORE_SLOT] >= probes_for(STORE_SLOT)
        {
            // DG-5-4c：新 epoch 管理器在 Store 重建并处理完段/探针之后才发布稳定名字。
            // 先撤销旧 epoch 的绑定，再把本实例的发送凭据重新绑定到根 Namespace 的 `fs`，
            // 幸存客户端据此获得面向新实例的授权；旧绑定/旧句柄不再解析到新实例。
            if let Some(ns_cap) = ns {
                for stale in [SERVICE_VFS_ROOT_PATH, "svc"] {
                    if let Ok(old) = runtime.namespace_unbind(ns_cap, stale) {
                        let _ = runtime.cap_drop(old);
                    }
                }
                if let Ok(copy) = runtime.cap_derive(self_cap, TASK_SEND_DERIVE) {
                    if runtime
                        .namespace_bind(ns_cap, SERVICE_VFS_ROOT_PATH, copy)
                        .is_ok()
                    {
                        rootfs_bound = true;
                        if let Ok(resolve) = runtime.cap_derive(ns_cap, NS_RESOLVE_RIGHTS) {
                            let resolved = runtime.namespace_resolve(
                                resolve,
                                SERVICE_VFS_ROOT_PATH,
                                TASK_SEND_RIGHTS,
                            );
                            let _ = runtime.cap_drop(resolve);
                            file_authorized = match resolved {
                                Ok(cap) => {
                                    let _ = runtime.cap_drop(cap);
                                    true
                                }
                                Err(_) => false,
                            };
                        }
                    } else {
                        let _ = runtime.cap_drop(copy);
                    }
                }
            }
            recovery_ready = file_authorized;
            if recovery_ready && !store_ready_sent {
                let _ = runtime.send(
                    init_id,
                    init_cap,
                    prima_runtime::protocol::SERVICEMGR_STORE_READY_TAG,
                    &[],
                );
                store_ready_sent = true;
            }
        }

        // ⑥ 两轮转发、三个基础服务探针与**用户态驱动的两条受控端口应答**都完成：应答客户端
        // （`PONG`），并把共享段只读副本交回 init。
        //
        // SPEC-114：驱动的**两条受控端口应答**必须并入收尾条件——这是调度层面的硬要求。调度器
        // `sched::pick_next` 取**最小 Ready id**，而驱动的 id 最大（服务表末位创建），只有在其余
        // 任务全部阻塞时才轮得到它。管理器每条消息处理完都会跑一遍本循环的尾部；若这里不等待驱动
        // 应答，管理器会**在同一轮迭代内**接着把 `PONG`/`FINISH` 发完并阻塞，之后 init（id 1）成为
        // 最小 Ready 任务，驱动再不被选中（实测：`task_status(15)` 恒为 `Ready`、`driver_io0/io1`
        // 恒为 0——这正是本片第一版的行为）。把驱动应答并入本条件后，管理器在等待期间只是阻塞在
        // `receive`，驱动因而成为唯一 Ready 任务而被调度。
        if scenario.whitelist
            && capacity_done
            && echo_mode
            && tty_sync_ack
            && scenario.reported & 0b10 == 0
        {
            if capacity_exit_status != 0 {
                scenario.done |= 0x4000_0000;
            }
            scenario.reported |= 0b10;
            if scenario.reported & 0b01 == 0b01 {
                let ok = scenario.done == 0;
                finish_whitelist(&runtime, capacity_exit_status, echo_len, echo_hash, ok);
            }
        }
        if beta_done
            && served == BASE_COUNT as u64
            && reply_count[DRIVER_SLOT] >= DRIVER_PROBES
            && !pong_sent
            && let Some(client_cap) = client
        {
            let _ = runtime.send(
                TaskId::from_raw(client_id as u32),
                client_cap,
                SERVICE_REPLY_WORD,
                &[],
            );
            // 等客户端把应答写回共享段（offset 64）后再收尾——否则 init 可能先 `int3`，内核见证
            // 会读到未写入的 0。客户端被 `PONG` 直投唤醒后必然写入。
            let echo = loop {
                let _ = runtime.yield_task();
                let value = runtime
                    .read_user_u64(USER_SEG_VA + SERVICE_REPLY_OFFSET)
                    .unwrap_or(0);
                if value != 0 {
                    break value;
                }
            };
            pong_sent = true;
            let _ = trace_emit(&runtime, EVENT_SERVICE_REPLY, client_id, echo, 0, 0, 0);
        }
        // tty 必须先完成注册并拿到设备，C 探针的 write 才有后端；未注册时继续事件循环，
        // 让 tty 在管理器阻塞于 receive 时被调度。
        if pong_sent && app_done && tty.is_some() && !finished {
            if capacity_probe.is_none() && !capacity_done {
                let c_args = echo_args_pending.map(|(offset_pages, pages)| ArgsImage {
                    image: image_cap,
                    offset_pages,
                    pages,
                });
                // 参数块的存在即表示走托管程序通道；解析失败会让 create_service
                // 返回 None，从而让本轮确定地失败，而不是退回固定探针参数。
                echo_mode = echo_args_pending.is_some();
                #[cfg(feature = "manager-recovery")]
                let probe_parent = ns;
                #[cfg(not(feature = "manager-recovery"))]
                let probe_parent = isolated_ns;
                #[cfg(feature = "manager-recovery")]
                let probe_group = None;
                #[cfg(not(feature = "manager-recovery"))]
                let probe_group = service_group;
                if let (Some(spec), Some(parent_ns)) = (c_probe, probe_parent) {
                    if let Some((_token, manager, entry, stack, data)) = create_service(
                        &runtime,
                        &self_cap,
                        parent_ns,
                        &spec,
                        DRIVER_SLOT,
                        &mut created_slot,
                        true,
                        c_args,
                        None,
                        None,
                        probe_group,
                        false,
                    ) {
                        #[cfg(feature = "service-group")]
                        let _ = supervisor.add_member(manager.as_raw());
                        // M8：把存储服务的访问令牌绑定到 C 任务根继承的 Namespace 路径 "fs"，
                        // 并**一次**解析成功作为 rootfs 授权。必须在 C 创建之后做——创建前多占
                        // 一个 cap 槽会让 `task_create` 的 `live + 3 + initial` 越过上限而返回
                        // ENOSPC。授权只在创建时建立；后续 VFS 操作沿用该授权，不逐次解析文件
                        // 路径（Namespace 是授权入口，文件树在用户态存储服务里）。
                        // DG-5-4c 恢复镜像把 C 探针留在受管组外并让其根指向 init 根 Namespace，
                        // 以便管理器重启后按稳定名字重新解析服务。
                        #[cfg(feature = "manager-recovery")]
                        let bind_ns = ns;
                        #[cfg(not(feature = "manager-recovery"))]
                        let bind_ns = isolated_ns;
                        if !rootfs_bound
                            && let Some(ns_cap) = bind_ns
                            && let Ok(copy) = runtime.cap_derive(self_cap, TASK_SEND_DERIVE)
                        {
                            let result =
                                runtime.namespace_bind(ns_cap, SERVICE_VFS_ROOT_PATH, copy);
                            rootfs_bound = result.is_ok();
                            if !rootfs_bound {
                                let _ = runtime.cap_drop(copy);
                            } else if let Ok(resolve) =
                                runtime.cap_derive(ns_cap, NS_RESOLVE_RIGHTS)
                            {
                                let resolved = runtime.namespace_resolve(
                                    resolve,
                                    SERVICE_VFS_ROOT_PATH,
                                    TASK_SEND_RIGHTS,
                                );
                                let _ = runtime.cap_drop(resolve);
                                file_authorized = match resolved {
                                    Ok(cap) => {
                                        let _ = runtime.cap_drop(cap);
                                        true
                                    }
                                    Err(_) => false,
                                };
                            }
                        }
                        // M4：派生「管理器 → C 任务」的发送凭据，供文件应答回送；C 退出时回收。
                        if let Ok(send) = runtime.cap_derive(manager, TASK_SEND_RIGHTS) {
                            c_send = Some(send);
                        }
                        #[cfg(feature = "store-restart")]
                        {
                            restart_probe_cookie = runtime.send_target_cookie(manager).unwrap_or(0);
                        }
                        capacity_probe = Some((manager, entry, stack, data));
                    } else {
                        capacity_done = true; // 后续 trace 记录失败，QEMU 验收拒绝。
                    }
                } else {
                    capacity_done = true;
                }
            }
            // 探针：还要等 tty 完成两条 write 的处理与 ioport 正反例。
            // echo：等 tty 处理完排空屏障，确保冻结 stdout 已全部落到串口。
            if !capacity_done || (!echo_mode && !tty_ack) || (echo_mode && !tty_sync_ack) {
                continue;
            }
            // M12b：C 任务退出后向存储服务查询已打开句柄数。此时 tty 同步已完成，
            // 除该只读应答外不应再有客户端消息；查询失败保留 MAX，让验收拒绝。
            if !cleanup_done && capacity_probe.is_some() && capacity_exit_status != u64::MAX {
                if let Some(store) = registry[STORE_SLOT] {
                    let request = SERVICE_VFS_STATUS_TAG
                        | ((self_id & 0xff) << SERVICE_VFS_STATUS_CLIENT_SHIFT);
                    if runtime
                        .send(
                            TaskId::from_raw(store.id as u32),
                            store.authority,
                            request,
                            &[],
                        )
                        .is_ok()
                    {
                        loop {
                            let Ok(message) = runtime.receive() else {
                                continue;
                            };
                            if message.payload >> 48 == SERVICE_VFS_STATUS_TAG >> 48 {
                                cleanup_handles = message.payload & SERVICE_VFS_STATUS_COUNT_MASK;
                                break;
                            }
                        }
                    }
                }
                cleanup_done = true;
            }
            if prima_user::domain_probe::ENABLED && cleanup_done {
                let passed = run_domain_probe(
                    &runtime,
                    self_cap,
                    &registry,
                    domain_roots,
                    domain_managers,
                    mgr_serial,
                );
                if let Some(serial) = mgr_serial {
                    let _ = serial_puts(
                        &runtime,
                        serial,
                        if passed {
                            b"S6DOM|PASS\r\n"
                        } else {
                            b"S6DOM|FAIL\r\n"
                        },
                    );
                }
                if let Ok(exit) = runtime.dev_ioport_create(0xf4, 1) {
                    let _ = runtime.dev_ioport_out(exit, 0xf4, if passed { 16 } else { 17 });
                }
                loop {
                    let _ = runtime.receive();
                }
            }
            if echo_mode && let Some(serial) = mgr_serial {
                let _ = serial_puts(&runtime, serial, b"\r\nECHO|status=");
                let _ = serial_dec(&runtime, serial, capacity_exit_status);
                let _ = serial_puts(&runtime, serial, b";len=");
                let _ = serial_dec(&runtime, serial, echo_len);
                let _ = serial_puts(&runtime, serial, b";hash=");
                let _ = serial_dec(&runtime, serial, echo_hash as u64);
                let _ = serial_puts(&runtime, serial, b"\r\n");
            }
            // 两次成功的数据读回、一次执行前取消、一次越界拒绝与客户端的四项检查，
            // 均由独立 ring3 管理器提交为原始 trace，xtask 负责判断其含义。
            let _ = trace_emit(
                &runtime,
                EVENT_NATIVE_APP,
                NATIVE_APP_BYTES as u64,
                app_hashes[0] as u64,
                app_hashes[1] as u64,
                (app_data << 32)
                    | (app_queued << 24)
                    | (app_cancel << 16)
                    | (app_skipped << 8)
                    | app_error,
                app_flags,
            );
            // EXO-3E：把 service-reply 的共享段字段作为通用 trace 记录交给内核透传，
            // 内核不再读 `USER_HELLO2_VA + {CLIENT_ID, REPLY}`。
            // EXO-3F：service-negotiated 的共享段字段也用通用 trace 透传。
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICE_NEGOTIATED,
                read_shared(&runtime, OFF_MGR_TOKEN),
                read_shared(&runtime, OFF_MGR_MANAGER),
                read_shared(&runtime, SERVICE_ENDPOINT_ALPHA_OFFSET),
                read_shared(&runtime, OFF_DONE_ALPHA),
                read_shared(&runtime, SERVICE_NEGOTIATED_OFFSET),
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICE_NEGOTIATED,
                read_shared(&runtime, SERVICE_NEGATIVES_OFFSET),
                0,
                0,
                0,
                0,
            );
            // EXO-3G：service-selected 的共享段字段用三条通用 trace 记录透传。
            let alpha_marker = runtime
                .read_user_u64(USER_SEG_VA + SERVICE_ALPHA_MARKER_OFFSET)
                .unwrap_or(0);
            let beta_marker = runtime
                .read_user_u64(USER_SEG_VA + SERVICE_BETA_MARKER_OFFSET)
                .unwrap_or(0);
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICE_SELECTED,
                read_shared(&runtime, 48),
                read_shared(&runtime, OFF_RESOLVED),
                read_shared(&runtime, OFF_UNKNOWN),
                read_shared(&runtime, OFF_DONE_BETA),
                read_shared(&runtime, SERVICE_NEGOTIATED_B_OFFSET),
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICE_SELECTED,
                read_shared(&runtime, SERVICE_ENDPOINT_ALPHA_OFFSET),
                read_shared(&runtime, SERVICE_ENDPOINT_BETA_OFFSET),
                read_shared(&runtime, SERVICE_ENDPOINT_BETA_OFFSET),
                alpha_marker,
                beta_marker,
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICE_SELECTED,
                client_id,
                read_shared(&runtime, OFF_REG_A_NAME),
                read_shared(&runtime, OFF_REG_B_NAME),
                // EXO-3M：端点栈段句柄（本管理器创建）作为通用原始值上报；内核只做活对象扫描。
                stack_segs[0],
                stack_segs[1],
            );
            // EXO-3H：servicemgr 的共享段字段用六条通用 trace 记录透传。
            let log_id = registry[LOG_SLOT].map_or(0, |endpoint| endpoint.id);
            let ns_id = registry[NS_SLOT].map_or(0, |endpoint| endpoint.id);
            let store_id = registry[STORE_SLOT].map_or(0, |endpoint| endpoint.id);
            let driver_id = registry[DRIVER_SLOT].map_or(0, |endpoint| endpoint.id);
            let log_reply = base_reply_offset(LOG_SLOT);
            let ns_reply = base_reply_offset(NS_SLOT);
            let store_reply = base_reply_offset(STORE_SLOT);
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICEMGR,
                self_id,
                SERVICEMGR_BINARY_MARKER,
                created,
                read_shared(&runtime, OFF_MGR_ENTRY_A),
                read_shared(&runtime, OFF_MGR_ENTRY_B),
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICEMGR,
                served,
                log_id,
                ns_id,
                store_id,
                marker[LOG_SLOT],
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICEMGR,
                marker[NS_SLOT],
                marker[STORE_SLOT],
                read_shared(&runtime, log_reply),
                read_shared(&runtime, log_reply + 8),
                read_shared(&runtime, log_reply + 16),
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICEMGR,
                read_shared(&runtime, ns_reply),
                read_shared(&runtime, ns_reply + 8),
                read_shared(&runtime, ns_reply + 16),
                read_shared(&runtime, store_reply),
                read_shared(&runtime, store_reply + 8),
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICEMGR,
                read_shared(&runtime, store_reply + 16),
                read_shared(&runtime, OFF_NS_RESOLVED),
                read_shared(&runtime, OFF_LOG_SEG),
                read_shared(&runtime, OFF_STORE_SEG),
                driver_id,
            );
            let _ = trace_emit(
                &runtime,
                EVENT_SERVICEMGR,
                marker[DRIVER_SLOT],
                read_shared(&runtime, OFF_DRIVER_DEV),
                read_shared(&runtime, OFF_DRIVER_REPLY),
                read_shared(&runtime, OFF_DRIVER_REPLY + 8),
                0,
            );
            let _ = trace_emit(
                &runtime,
                EVENT_STAGE5_CAPACITY,
                capacity_id,
                STAGE5_C_PROBE_TAG >> 8 & 0xff,
                capacity_exit_status,
                u64::from(capacity_stack_reclaimed),
                u64::from(capacity_rejected),
            );
            // M12b：清理见证放在既有容量记录之后，保持既有 trace 下标不变。
            let _ = trace_emit(
                &runtime,
                EVENT_STAGE5_CLEANUP,
                capacity_id,
                cleanup_handles,
                0,
                0,
                0,
            );
            // 三段**连发**（中间不让出）：唤醒先于带 cap 消息，宿主的 `BlockedRecv` 约束不触发。
            #[cfg(not(feature = "service-supervisor"))]
            {
                let _ = runtime.send(init_id, init_cap, SERVICEMGR_WAKE_TAG, &[]);
                if let Some(seg) = segment
                    && let Ok(read_only) = runtime.cap_derive(seg, R_DERIVE)
                {
                    let _ = runtime.send(init_id, init_cap, SERVICEMGR_SEG_TAG, &[read_only]);
                }
                let _ = runtime.send(init_id, init_cap, SERVICEMGR_FINISH_TAG, &[]);
            }
            #[cfg(feature = "service-supervisor")]
            {
                let mut degraded = false;
                let mut target = (init_id, init_cap);
                if runtime
                    .send(init_id, init_cap, SERVICEMGR_WAKE_TAG, &[])
                    .is_err()
                    && let (Some(cap), Some(task)) = (fallback_init, fallback_init_task)
                {
                    // DG-5-4d：监督者已死亡时走其移交的 init 回发凭据并带显式降级标记。
                    let _ = runtime.send(task, cap, SERVICEMGR_WAKE_TAG, &[]);
                    target = (task, cap);
                    degraded = true;
                }
                if let Some(seg) = segment
                    && let Ok(read_only) = runtime.cap_derive(seg, R_DERIVE)
                {
                    let _ = runtime.send(target.0, target.1, SERVICEMGR_SEG_TAG, &[read_only]);
                }
                let finish = if degraded {
                    SERVICEMGR_FINISH_TAG
                        | (prima_runtime::protocol::SERVICEMGR_DEGRADED_MARKER << 32)
                        | ((self_id & 0xff) << 16)
                        | (((init_id.as_raw() as u64) & 0xff) << 8)
                } else {
                    SERVICEMGR_FINISH_TAG
                };
                let _ = runtime.send(target.0, target.1, finish, &[]);
            }
            finished = true;
        }
    }
}

/// DG-5-4b-2：请求监督者从保留根重新派生 Store 控制段与三个卷块副本并等待全部到达。
#[cfg(all(feature = "service-supervisor", feature = "store-restart"))]
fn fetch_supervisor_store_segments(
    runtime: &Runtime<impl SyscallTransport>,
    supervisor_id: TaskId,
    supervisor_cap: Capability,
    expected_cookie: Option<u64>,
    store_segment: &mut Option<Capability>,
    store_volume: &mut [Option<Capability>; STORE_VOLUME_CHUNKS],
) -> bool {
    let Some(expected) = expected_cookie else {
        return false;
    };
    if runtime
        .send(
            supervisor_id,
            supervisor_cap,
            prima_runtime::protocol::SERVICEMGR_STORE_RESEG_TAG,
            &[],
        )
        .is_err()
    {
        return false;
    }
    let needed = 1 + STORE_VOLUME_CHUNKS as u32;
    let mut got = 0u32;
    for _ in 0..128 {
        if got == needed {
            break;
        }
        let Ok(message) = runtime.receive() else {
            continue;
        };
        if message.payload >> 48 != prima_runtime::protocol::SERVICEMGR_STORE_SEGMENT_TAG >> 48 {
            continue;
        }
        let source_cookie = message.sender.map_or(0, |task| {
            u64::from(task.as_raw()) | (u64::from(message.sender_generation) << 32)
        });
        if source_cookie != expected {
            continue;
        }
        let Some(cap) = message.capabilities[0] else {
            continue;
        };
        let index = (message.payload & 0xff) as usize;
        if index == 0 && store_segment.is_none() {
            *store_segment = Some(cap);
            got += 1;
        } else if (1..=STORE_VOLUME_CHUNKS).contains(&index) && store_volume[index - 1].is_none() {
            store_volume[index - 1] = Some(cap);
            got += 1;
        } else {
            let _ = runtime.cap_drop(cap);
        }
    }
    got == needed
}

/// SPEC-109：映射映像段**首页目录**（只读）读出服务表——名字 → 段内页偏移/页数。
///
/// 目录布局（little-endian u64）：`magic | count | [name | offset_pages | page_count] × count`。
/// 读毕即卸载探测映射。目录非法或无匹配时静默跳过（服务缺失由后续见证暴露）。
#[allow(clippy::too_many_arguments)]
fn read_image_directory(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: &Capability,
    image: Capability,
    pending: &mut [Option<Pending>; SERVICES],
    c_probe: &mut Option<Pending>,
    tty_pending: &mut Option<Pending>,
    echo_args: &mut Option<(u64, u64)>,
    scenario: &mut Scenario,
) -> Result<(), ()> {
    runtime
        .memseg_map(image, *self_cap, 0, ENDPOINT_CODE_PROBE_VA, 1, R_ONLY)
        .map_err(|_| ())?;
    let magic = runtime.read_user_u64(ENDPOINT_CODE_PROBE_VA).unwrap_or(0);
    let count = runtime
        .read_user_u64(ENDPOINT_CODE_PROBE_VA + 8)
        .unwrap_or(0);
    if magic == SERVICE_IMAGE_MAGIC {
        // EXO-2D：目录项为 `kind | offset_pages | pages`。kind 是用户态协议号
        // （既有 `SERVICE_BEHAVIOR_*`）；服务管理器自身 kind 被跳过。
        let mut index = 0u64;
        while index < count {
            let at =
                ENDPOINT_CODE_PROBE_VA + SERVICE_IMAGE_DIR_HEADER + index * SERVICE_IMAGE_ENTRY_LEN;
            let kind = runtime.read_user_u64(at).unwrap_or(0);
            let offset_pages = runtime.read_user_u64(at + 8).unwrap_or(0);
            let pages = runtime.read_user_u64(at + 16).unwrap_or(0);
            if kind == SERVICE_IMAGE_KIND_C_PROBE && pages != 0 {
                *c_probe = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: pack_service_name(b"cprog"),
                });
            } else if kind == prima_runtime::protocol::SERVICE_IMAGE_KIND_CALENDAR && pages != 0 {
                #[cfg(feature = "rtc-utc")]
                {
                    scenario.calendar = Some(Pending {
                        code: image,
                        offset_pages,
                        pages,
                        name: pack_service_name(b"clock"),
                    });
                }
            } else if kind == SERVICE_IMAGE_KIND_TTY && pages != 0 {
                *tty_pending = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: pack_service_name(b"tty"),
                });
            } else if kind == SERVICE_IMAGE_KIND_ECHO_ARGS && pages != 0 {
                *echo_args = Some((offset_pages, pages));
            } else if kind == SERVICE_IMAGE_KIND_LINUX && pages != 0 {
                scenario.linux = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: SERVICE_NAME_LINUX_SCENARIO,
                });
            } else if kind == SERVICE_IMAGE_KIND_LINUX_MATRIX && pages != 0 {
                scenario.linux_matrix = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: SERVICE_NAME_LINUX_MATRIX,
                });
            } else if kind == SERVICE_IMAGE_KIND_NATIVE_APP && pages != 0 {
                scenario.native = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: SERVICE_NAME_NATIVE_SCENARIO,
                });
            } else if kind == SERVICE_IMAGE_KIND_ABI_ISOLATION_QUOTA && pages != 0 {
                scenario.isolation_quota = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: SERVICE_NAME_ABI_QUOTA,
                });
            } else if kind == SERVICE_IMAGE_KIND_ABI_ISOLATION_FAULT && pages != 0 {
                scenario.isolation_fault = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: SERVICE_NAME_ABI_FAULT,
                });
            } else if kind == SERVICE_IMAGE_KIND_ABI_ISOLATION_REVOKE && pages != 0 {
                scenario.isolation_revoke = Some(Pending {
                    code: image,
                    offset_pages,
                    pages,
                    name: SERVICE_NAME_ABI_REVOKE,
                });
            } else if kind == SERVICE_IMAGE_KIND_ABI_ISOLATION_CRASH && pages != 0 {
                // 7-A：提交窗口死亡的默认 C 客户端；编排仅存在于 store-restart
                // 验收构建，其余构建不识别该 kind（镜像打包错误会被验收暴露）。
                #[cfg(feature = "store-restart")]
                {
                    scenario.isolation_crash = Some(Pending {
                        code: image,
                        offset_pages,
                        pages,
                        name: SERVICE_NAME_ABI_CRASH,
                    });
                }
            } else if kind != SERVICE_IMAGE_KIND_SERVICEMGR && pages != 0 {
                let Some(slot) = (kind as usize).checked_sub(1) else {
                    index += 1;
                    continue;
                };
                if slot < SERVICES && SERVICE_TABLE[slot].1 == kind {
                    pending[slot] = Some(Pending {
                        code: image,
                        offset_pages,
                        pages,
                        name: SERVICE_TABLE[slot].0,
                    });
                }
            }
            index += 1;
        }
    }
    let _ = runtime.memseg_unmap(*self_cap, ENDPOINT_CODE_PROBE_VA, 1);
    Ok(())
}

/// SPEC-106/114：基础服务与用户态驱动（下标 ≥ [`BASE_FIRST`]）在共享段内的 id 见证偏移。
fn base_id_offset(slot: usize) -> u64 {
    [OFF_LOG_ID, OFF_NS_ID, OFF_STORE_ID, OFF_DRIVER_ID][slot - BASE_FIRST]
}

/// SPEC-106/114：基础服务与驱动在共享段内的存在标记见证偏移。
fn base_mark_offset(slot: usize) -> u64 {
    [OFF_LOG_MARK, OFF_NS_MARK, OFF_STORE_MARK, OFF_DRIVER_MARK][slot - BASE_FIRST]
}

/// SPEC-106/110/114：基础服务与驱动在共享段内的**应答见证起始**偏移（第 `index` 条读 `+ index*8`）。
fn base_reply_offset(slot: usize) -> u64 {
    [
        OFF_LOG_REPLY,
        OFF_NS_REPLY,
        OFF_STORE_REPLY,
        OFF_DRIVER_REPLY,
    ][slot - BASE_FIRST]
}

/// SPEC-112：日志/存储服务的**持久化段句柄**在共享段内的见证偏移（Namespace 服务不持段，槽位空）。
fn base_seg_offset(slot: usize) -> u64 {
    [OFF_LOG_SEG, 0, OFF_STORE_SEG][slot - BASE_FIRST]
}

/// SPEC-105/108：表驱动地创建一个端点——自解 ELF 入口 → **自建栈段** → `task_create` → 映射栈。
///
/// 创建者（本管理器）从自身 `self_cap` 派生指向自己的 `TaskSend` 凭据作 `initial_cap0`（端点据此
/// 自报/发 done 直达本管理器），从代码段派生只读令牌作 `initial_cap1`（非零 = 端点角色）。
///
/// **SPEC-108**：栈段由本管理器 `SYS_MEMSEG_CREATE` **自建**（不再由 `init` 移交）——服务任务的
/// 全部创建（代码段之外的栈）就此收敛到 ring3。`memseg_create` 铸出的根 cap 属主是本管理器，
/// 故随后可 `memseg_map` 进新端点根。
#[allow(clippy::too_many_arguments)]
fn create_service(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: &Capability,
    ns_cap: Capability,
    spec: &Pending,
    slot: usize,
    created_slot: &mut [bool; SERVICES],
    c_stack: bool,
    c_args: Option<ArgsImage>,
    stack_override: Option<(u64, u64)>,
    root_rights: Option<Rights>,
    group: Option<Capability>,
    reclaim_dead: bool,
) -> Option<(Capability, Capability, u64, Capability, Option<Capability>)> {
    created_slot[slot] = true;
    let (Ok(initial0), Ok(initial1)) = (
        runtime.cap_derive(*self_cap, TASK_SEND_RIGHTS),
        runtime.cap_derive(spec.code, R_ONLY),
    ) else {
        return None;
    };
    // 自解 ELF 入口：把代码段只读映射到本管理器根内探测页读 `e_entry`（偏移 24..32，未被
    // 装载器覆写），随后卸载——入口不来自 init 的手写字面量。
    let Ok(()) = runtime.memseg_map(
        spec.code,
        *self_cap,
        spec.offset_pages,
        ENDPOINT_CODE_PROBE_VA,
        spec.pages,
        R_ONLY,
    ) else {
        let _ = runtime.cap_drop(initial0);
        let _ = runtime.cap_drop(initial1);
        return None;
    };
    let e_entry = runtime
        .read_user_u64(ENDPOINT_CODE_PROBE_VA + ELF_ENTRY_OFFSET)
        .unwrap_or(u64::MAX);
    // M12：冻结 auxv 需要的 program header 元数据。`AT_PHDR` 指向映像内
    // `e_phoff`；若表越出映射页则拒绝创建，避免把不可读地址写进初始栈。
    let e_phoff = runtime
        .read_user_u64(ENDPOINT_CODE_PROBE_VA + ELF_PHOFF)
        .unwrap_or(u64::MAX);
    let e_phent = read_u16_at(runtime, ENDPOINT_CODE_PROBE_VA + ELF_PHENTSIZE).unwrap_or(0) as u64;
    let e_phnum = read_u16_at(runtime, ENDPOINT_CODE_PROBE_VA + ELF_PHNUM).unwrap_or(0) as u64;
    let aux_valid = e_phoff != u64::MAX
        && e_phent >= ELF_PH_SIZE
        && e_phnum != 0
        && e_phnum <= 16
        && e_phoff
            .checked_add(e_phnum.saturating_mul(e_phent))
            .is_some_and(|end| end <= spec.pages * FRAME_SIZE);
    let Some(writable) = parse_writable_segments(runtime, ENDPOINT_CODE_PROBE_VA, spec.pages)
    else {
        let _ = runtime.memseg_unmap(*self_cap, ENDPOINT_CODE_PROBE_VA, spec.pages);
        let _ = runtime.cap_drop(initial0);
        let _ = runtime.cap_drop(initial1);
        return None;
    };
    if e_entry == u64::MAX || !aux_valid {
        let _ = runtime.memseg_unmap(*self_cap, ENDPOINT_CODE_PROBE_VA, spec.pages);
        let _ = runtime.cap_drop(initial0);
        let _ = runtime.cap_drop(initial1);
        return None;
    }
    let aux = ElfAux {
        phdr: ENDPOINT_CODE_VA + e_phoff,
        phent: e_phent,
        phnum: e_phnum,
        entry: ENDPOINT_CODE_VA + e_entry,
    };
    // W^X：可写 `PT_LOAD` 不能映射共享映像页，也不能与可执行页同权。为每个可写范围建一块
    // **私有**段：按 vaddr 复制已重定位的映像字节、BSS 由新段清零，随后替换掉子任务中的
    // 只读代码页映射。
    let mut data_segments: [Option<(Capability, WritableSegment)>; WRITABLE_SEGMENTS] =
        [None; WRITABLE_SEGMENTS];
    for (slot, segment) in writable.into_iter().flatten().enumerate() {
        let Ok(data) = runtime.memseg_create(segment.pages, RW) else {
            drop_data_segments(runtime, &mut data_segments);
            let _ = runtime.memseg_unmap(*self_cap, ENDPOINT_CODE_PROBE_VA, spec.pages);
            let _ = runtime.cap_drop(initial0);
            let _ = runtime.cap_drop(initial1);
            return None;
        };
        if runtime
            .memseg_map(data, *self_cap, 0, DATA_PROBE_VA, segment.pages, RW)
            .is_err()
        {
            let _ = runtime.memseg_destroy(data);
            let _ = runtime.cap_drop(data);
            drop_data_segments(runtime, &mut data_segments);
            let _ = runtime.memseg_unmap(*self_cap, ENDPOINT_CODE_PROBE_VA, spec.pages);
            let _ = runtime.cap_drop(initial0);
            let _ = runtime.cap_drop(initial1);
            return None;
        }
        let destination = DATA_PROBE_VA + (segment.vaddr - segment.start);
        let mut copied = 0u64;
        let mut chunk = [0u8; 64];
        while copied < segment.file_size {
            let count = core::cmp::min(64, (segment.file_size - copied) as usize);
            let source = ENDPOINT_CODE_PROBE_VA + segment.vaddr + copied;
            if runtime
                .read_user_bytes(source, &mut chunk[..count])
                .is_err()
                || runtime
                    .write_user_bytes(destination + copied, &chunk[..count])
                    .is_err()
            {
                let _ = runtime.memseg_unmap(*self_cap, DATA_PROBE_VA, segment.pages);
                let _ = runtime.memseg_destroy(data);
                let _ = runtime.cap_drop(data);
                drop_data_segments(runtime, &mut data_segments);
                let _ = runtime.memseg_unmap(*self_cap, ENDPOINT_CODE_PROBE_VA, spec.pages);
                let _ = runtime.cap_drop(initial0);
                let _ = runtime.cap_drop(initial1);
                return None;
            }
            copied += count as u64;
        }
        let _ = runtime.memseg_unmap(*self_cap, DATA_PROBE_VA, segment.pages);
        data_segments[slot] = Some((data, segment));
    }
    let _ = runtime.memseg_unmap(*self_cap, ENDPOINT_CODE_PROBE_VA, spec.pages);
    // SPEC-108：自建栈段（`R|W`）；C 入口用多页，musl 初始化需要。
    // M3b：C 任务的匿名 arena 与栈同段，见 `C_HEAP_VA`。
    let (stack_pages, stack_base) = stack_override.unwrap_or((
        if c_stack {
            C_STACK_PAGES
        } else if spec.name == SERVICE_NAME_STORE {
            // RedoxFS open plus the Store handler exceeds the former 64 KiB
            // stack (QEMU fault at FileSystem::open's stack probe). Its record
            // paths also use large block values. Reserve 160 KiB within the
            // unchanged 149-page Segment and per-domain quotas.
            STORE_STACK_PAGES
        } else if cfg!(any(
            feature = "net-probe",
            feature = "iommu-probe",
            feature = "driver-death-r4"
        )) && spec.name == SERVICE_NAME_BETA
        {
            // BETA rebuilds queues while retaining the probe buffers for comparison.
            BLOCK_PROBE_STACK_PAGES
        } else {
            SERVICE_STACK_PAGES
        },
        ENDPOINT_STACK_VA,
    ));
    let segment_pages = if c_stack {
        C_STACK_PAGES + C_HEAP_PAGES
    } else {
        stack_pages
    };
    let Ok(stack) = runtime.memseg_create(segment_pages, RW) else {
        drop_data_segments(runtime, &mut data_segments);
        return None;
    };
    let stack_offset = if c_stack {
        prepare_c_stack(runtime, self_cap, stack, c_args, &aux)
    } else {
        Some(stack_pages * FRAME_SIZE)
    };
    let Some(stack_offset) = stack_offset else {
        let _ = runtime.memseg_destroy(stack);
        let _ = runtime.cap_drop(stack);
        let _ = runtime.cap_drop(initial0);
        let _ = runtime.cap_drop(initial1);
        drop_data_segments(runtime, &mut data_segments);
        return None;
    };
    let entry = ENDPOINT_CODE_VA + e_entry;
    let task_spec = TaskSpec {
        code_segment: spec.code,
        code_offset: spec.offset_pages,
        code_pages: spec.pages,
        load_base: ENDPOINT_CODE_VA,
        entry,
        stack_top: stack_base + stack_offset,
        parent_namespace: Some(ns_cap),
        root_rights: root_rights.unwrap_or(NS_RESOLVE_RIGHTS),
        initial_capabilities: [Some(initial0), Some(initial1)],
        name: spec.name,
    };
    let create_result = if reclaim_dead {
        runtime.task_create_reclaim(&task_spec)
    } else {
        runtime.task_create(&task_spec)
    };
    let Ok(manager) = create_result else {
        let _ = runtime.memseg_destroy(stack);
        let _ = runtime.cap_drop(stack);
        let _ = runtime.cap_drop(initial0);
        let _ = runtime.cap_drop(initial1);
        drop_data_segments(runtime, &mut data_segments);
        return None;
    };
    // DG-5-4b-3d：建组成功后新端点必须入组；失败则整体回滚，不留下组外服务。
    if let Some(group) = group
        && runtime.group_join(group, manager).is_err()
    {
        let _ = runtime.task_destroy(manager);
        let _ = runtime.memseg_destroy(stack);
        let _ = runtime.cap_drop(stack);
        let _ = runtime.cap_drop(manager);
        drop_data_segments(runtime, &mut data_segments);
        return None;
    }
    // 独立栈段映射进新端点根（`memseg_map` 的目标根由 `manager` cap 的目标 task 派生）。
    // M3b：C 任务把同段的后续 64 页映射为固定 VA 的匿名 arena（无额外 create/audit）。
    let heap_mapped = !c_stack
        || runtime
            .memseg_map(stack, manager, C_STACK_PAGES, C_HEAP_VA, C_HEAP_PAGES, RW)
            .is_ok();
    let stack_mapped = runtime
        .memseg_map(stack, manager, 0, stack_base, stack_pages, RW)
        .is_ok();
    if !stack_mapped || !heap_mapped {
        let _ = runtime.task_destroy(manager);
        let _ = runtime.memseg_destroy(stack);
        let _ = runtime.cap_drop(stack);
        let _ = runtime.cap_drop(manager);
        drop_data_segments(runtime, &mut data_segments);
        return None;
    }
    // 用私有数据段替换子任务中的只读代码页：先解除 RX 映射，再以 RW 映射私有段。
    for data_slot in 0..WRITABLE_SEGMENTS {
        let Some((data, segment)) = data_segments[data_slot] else {
            continue;
        };
        let va = ENDPOINT_CODE_VA + segment.start;
        if runtime.memseg_unmap(manager, va, segment.pages).is_err()
            || runtime
                .memseg_map(data, manager, 0, va, segment.pages, RW)
                .is_err()
        {
            let _ = runtime.task_destroy(manager);
            let _ = runtime.memseg_destroy(stack);
            let _ = runtime.cap_drop(stack);
            let _ = runtime.cap_drop(manager);
            for (data, _) in data_segments.iter().flatten() {
                let _ = runtime.memseg_destroy(*data);
                let _ = runtime.cap_drop(*data);
            }
            return None;
        }
    }
    let data_cap = data_segments.iter().flatten().next().map(|(cap, _)| *cap);
    write_created_witness(runtime, slot, e_entry, initial1, manager);
    Some((initial1, manager, e_entry, stack, data_cap))
}

/// 失败回滚：销毁并归还所有已建的私有数据段（含尚未映射进子任务的那些）。
fn drop_data_segments(
    runtime: &Runtime<impl SyscallTransport>,
    segments: &mut [Option<(Capability, WritableSegment)>; WRITABLE_SEGMENTS],
) {
    for (data, _) in segments.iter_mut().flatten() {
        let _ = runtime.memseg_destroy(*data);
        let _ = runtime.cap_drop(*data);
    }
}

fn read_u16_at(runtime: &Runtime<impl SyscallTransport>, at: u64) -> Option<u16> {
    let mut bytes = [0u8; 2];
    runtime.read_user_bytes(at, &mut bytes).ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32_at(runtime: &Runtime<impl SyscallTransport>, at: u64) -> Option<u32> {
    let mut bytes = [0u8; 4];
    runtime.read_user_bytes(at, &mut bytes).ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// 从映射在 `image_va` 的 ELF 解析可写 `PT_LOAD` 范围。返回 `None` 表示 ELF 结构非法：
/// 宁可拒绝创建，也不静默丢掉数据段。
fn parse_writable_segments(
    runtime: &Runtime<impl SyscallTransport>,
    image_va: u64,
    image_pages: u64,
) -> Option<[Option<WritableSegment>; WRITABLE_SEGMENTS]> {
    let image_len = image_pages.checked_mul(FRAME_SIZE)?;
    let phoff = runtime.read_user_u64(image_va + ELF_PHOFF).ok()?;
    let phentsize = read_u16_at(runtime, image_va + ELF_PHENTSIZE)? as u64;
    let phnum = read_u16_at(runtime, image_va + ELF_PHNUM)? as u64;
    if phentsize < ELF_PH_SIZE || phnum > 16 {
        return None;
    }
    let table_end = phoff.checked_add(phnum.checked_mul(phentsize)?)?;
    if table_end > image_len {
        return None;
    }
    let mut segments: [Option<WritableSegment>; WRITABLE_SEGMENTS] = [None; WRITABLE_SEGMENTS];
    let mut count = 0usize;
    for index in 0..phnum {
        let at = image_va + phoff + index * phentsize;
        let kind = read_u32_at(runtime, at)?;
        let flags = read_u32_at(runtime, at + 4)?;
        if kind != PT_LOAD || flags & PF_W == 0 {
            continue;
        }
        let vaddr = runtime.read_user_u64(at + 16).ok()?;
        let file_size = runtime.read_user_u64(at + 32).ok()?;
        let mem_size = runtime.read_user_u64(at + 40).ok()?;
        if file_size > mem_size || mem_size == 0 {
            return None;
        }
        let start = vaddr & !(FRAME_SIZE - 1);
        let end = vaddr.checked_add(mem_size)?.checked_add(FRAME_SIZE - 1)? & !(FRAME_SIZE - 1);
        if end > image_len || vaddr.checked_add(file_size)? > image_len {
            return None;
        }
        let pages = (end - start) / FRAME_SIZE;
        if pages == 0 || count == WRITABLE_SEGMENTS {
            return None;
        }
        for previous in segments[..count].iter().flatten() {
            if start < previous.start + previous.pages * FRAME_SIZE
                && previous.start < start + pages * FRAME_SIZE
            {
                return None;
            }
        }
        segments[count] = Some(WritableSegment {
            start,
            pages,
            vaddr,
            file_size,
        });
        count += 1;
    }
    Some(segments)
}

/// M12：参数块的冻结上限。数量与单串长度由 u8 长度字节约束；字符串总量受单页
/// 参数载体与 8 页 C 栈约束，管理器只保留元数据，不把参数字节复制进自己的栈。
const MAX_C_ARGS: usize = 16;
const MAX_C_ENV: usize = 8;
const ARGS_MAGIC: u8 = 0xa5;
const ARGS_VERSION: u8 = 2;
/// auxv 字数：[`prima_abi::auxv::CORE_KEYS`] 的 7 对 key/value，再加 `AT_NULL` 一对。
const AUX_WORDS: usize = 2 * prima_abi::auxv::CORE_KEYS.len() + 2;
/// 参数载体在管理器根内的临时映射 VA（与代码探测页/数据探测页分离）。
const ARGS_PROBE_VA: u64 = 0x0000_0A00_0010_0000;

/// 固定探针的 argv/envp（无参数载体时的注入）。
const PROBE_ARGV: [&[u8]; 2] = [b"stage5-probe", b"stack-ready"];
/// M12：固定探针的 envp 扩展为三项，覆盖非空/空值环境变量与 ABI 标记。
const FIXED_ENV: [&[u8]; 3] = [b"PRIMA_ABI=1", b"M12_ENV=one", b"M12_EMPTY="];
/// legacy 参数载体只携带 argv；envp 保持 M5 的单一 `PRIMA_ABI=1`。
const PROBE_ENV: [&[u8]; 1] = [b"PRIMA_ABI=1"];

/// M8/M12：C 入口映像的参数块（manifest `ECHO_ARGS` 条目）。
#[derive(Clone, Copy)]
struct ArgsImage {
    image: Capability,
    offset_pages: u64,
    pages: u64,
}

/// M12：elf auxv 的静态部分。`entry`/`phdr` 是**已加装载基址**的绝对地址。
#[derive(Clone, Copy)]
struct ElfAux {
    phdr: u64,
    phent: u64,
    phnum: u64,
    entry: u64,
}

/// 参数块的元数据。只保存长度与页内偏移，字符串在写栈时按块流式复制。
#[derive(Clone, Copy)]
struct CArgMeta {
    argc: u8,
    envc: u8,
    lens: [u8; MAX_C_ARGS],
    starts: [u16; MAX_C_ARGS],
    env_lens: [u8; MAX_C_ENV],
    env_starts: [u16; MAX_C_ENV],
}

/// 单个字符串来源：参数载体映像或固定探针常量。
#[derive(Clone, Copy)]
enum StringSource<'a> {
    Image { blob: u64 },
    Fixed(&'a [&'a [u8]]),
}

/// argv 与 envp 可以来自不同来源：legacy 参数块只携带 argv，envp 仍是
/// 管理器注入的 `PRIMA_ABI=1`。
#[derive(Clone, Copy)]
struct CArgSource<'a> {
    argv: StringSource<'a>,
    env: StringSource<'a>,
}

fn read_arg_byte(runtime: &Runtime<impl SyscallTransport>, at: u64) -> Option<u8> {
    let mut byte = [0u8; 1];
    runtime.read_user_bytes(at, &mut byte).ok()?;
    Some(byte[0])
}

/// 解析参数载体。无 `0xa5` 前缀时保持 M5 legacy 格式 `[argc][len, bytes]...`，
/// 其 envp 由管理器固定为 `PRIMA_ABI=1`；版本化格式为
/// `[0xa5][2][argc][len, bytes]... [envc][len, bytes]...`。
fn parse_arg_image(
    runtime: &Runtime<impl SyscallTransport>,
    blob: u64,
    image_len: u64,
) -> Option<CArgMeta> {
    let first = read_arg_byte(runtime, blob)?;
    let (argc, mut at, versioned) = if first == ARGS_MAGIC {
        if read_arg_byte(runtime, blob + 1)? != ARGS_VERSION {
            return None;
        }
        (read_arg_byte(runtime, blob + 2)? as usize, 3u64, true)
    } else {
        (first as usize, 1u64, false)
    };
    if argc == 0 || argc > MAX_C_ARGS {
        return None;
    }
    let mut meta = CArgMeta {
        argc: argc as u8,
        envc: 0,
        lens: [0; MAX_C_ARGS],
        starts: [0; MAX_C_ARGS],
        env_lens: [0; MAX_C_ENV],
        env_starts: [0; MAX_C_ENV],
    };
    for index in 0..argc {
        let len = read_arg_byte(runtime, blob + at)? as usize;
        let start = at + 1;
        if start + len as u64 > image_len {
            return None;
        }
        meta.lens[index] = len as u8;
        meta.starts[index] = start as u16;
        at = start + len as u64;
    }
    if versioned {
        let envc = read_arg_byte(runtime, blob + at)? as usize;
        at += 1;
        if envc > MAX_C_ENV {
            return None;
        }
        meta.envc = envc as u8;
        for index in 0..envc {
            let len = read_arg_byte(runtime, blob + at)? as usize;
            let start = at + 1;
            if start + len as u64 > image_len {
                return None;
            }
            meta.env_lens[index] = len as u8;
            meta.env_starts[index] = start as u16;
            at = start + len as u64;
        }
    }
    Some(meta)
}

fn fixed_arg_meta() -> CArgMeta {
    let mut meta = CArgMeta {
        argc: PROBE_ARGV.len() as u8,
        envc: FIXED_ENV.len() as u8,
        lens: [0; MAX_C_ARGS],
        starts: [0; MAX_C_ARGS],
        env_lens: [0; MAX_C_ENV],
        env_starts: [0; MAX_C_ENV],
    };
    for (index, arg) in PROBE_ARGV.iter().enumerate() {
        meta.lens[index] = arg.len() as u8;
    }
    for (index, item) in FIXED_ENV.iter().enumerate() {
        meta.env_lens[index] = item.len() as u8;
    }
    meta
}

/// 把单个 argv/envp 字符串从来源复制到栈内偏移，并补 NUL。
fn copy_stack_string(
    runtime: &Runtime<impl SyscallTransport>,
    stack: u64,
    source: StringSource<'_>,
    index: usize,
    start: u64,
    len: usize,
    dst: u64,
) -> bool {
    let mut copied = 0usize;
    while copied < len {
        let count = core::cmp::min(32, len - copied);
        let mut chunk = [0u8; 32];
        match source {
            StringSource::Image { blob } => {
                if runtime
                    .read_user_bytes(blob + start + copied as u64, &mut chunk[..count])
                    .is_err()
                {
                    return false;
                }
            }
            StringSource::Fixed(bytes) => {
                let bytes = bytes[index];
                if copied + count > bytes.len() {
                    return false;
                }
                chunk[..count].copy_from_slice(&bytes[copied..copied + count]);
            }
        }
        if runtime
            .write_user_bytes(stack + dst + copied as u64, &chunk[..count])
            .is_err()
        {
            return false;
        }
        copied += count;
    }
    runtime
        .write_user_bytes(stack + dst + len as u64, &[0])
        .is_ok()
}

fn write_stack_word(
    runtime: &Runtime<impl SyscallTransport>,
    stack: u64,
    index: usize,
    value: u64,
) -> bool {
    runtime
        .write_user_bytes(stack + index as u64 * 8, &value.to_le_bytes())
        .is_ok()
}

/// 把冻结的 auxv 写入栈。`argv0` 是 `argv[0]` 的栈内绝对地址（`AT_EXECFN`）。
///
/// 键号、键序与取值口径都来自 [`prima_abi::auxv`]（S6-M2 ⑤），本函数只提供装载相关的
/// 值；`AT_BASE` 恒为 0（静态 PIE 无解释器）。
fn write_auxv(
    runtime: &Runtime<impl SyscallTransport>,
    stack: u64,
    index: usize,
    argv0: u64,
    aux: &ElfAux,
) -> bool {
    let values = prima_abi::auxv::Values {
        execfn: argv0,
        ..prima_abi::auxv::Values::new(FRAME_SIZE, aux.phdr, aux.phent, aux.phnum, aux.entry)
    };
    let pairs = prima_abi::auxv::core_pairs(&values);
    let mut written = true;
    for (offset, (key, value)) in pairs.iter().enumerate() {
        written &= write_stack_word(runtime, stack, index + offset * 2, *key);
        written &= write_stack_word(runtime, stack, index + offset * 2 + 1, *value);
    }
    // AT_NULL 终止符。
    written &= write_stack_word(runtime, stack, index + AUX_WORDS - 2, 0);
    written &= write_stack_word(runtime, stack, index + AUX_WORDS - 1, 0);
    written
}

/// 按冻结布局写入 `[argc, argv...NULL, envp...NULL, auxv]`。
///
/// 字符串紧跟在指针表之后（不逐串 16 字节对齐），表与字符串都必须落在 C 栈内。
/// `AT_EXECFN` 指向 `argv[0]`。
fn write_c_stack(
    runtime: &Runtime<impl SyscallTransport>,
    source: CArgSource<'_>,
    meta: &CArgMeta,
    aux: &ElfAux,
) -> Option<u64> {
    let argc = meta.argc as usize;
    let envc = meta.envc as usize;
    let offset = prima_user::startup::stack_offset(
        C_STACK_PAGES * FRAME_SIZE,
        &meta.lens[..argc],
        &meta.env_lens[..envc],
        AUX_WORDS,
    )?;
    let stack = ENDPOINT_CODE_PROBE_VA + offset;
    let base = ENDPOINT_STACK_VA + offset;
    let aux_index = 3 + argc + envc;
    let header_words = aux_index + AUX_WORDS;
    let mut cursor = ((header_words as u64 * 8) + 15) & !15;
    let limit = C_STACK_PAGES * FRAME_SIZE - offset;
    let mut written = cursor <= limit && write_stack_word(runtime, stack, 0, argc as u64);
    let mut offsets = [0u64; MAX_C_ARGS];
    for (index, offset) in offsets.iter_mut().enumerate().take(argc) {
        let len = meta.lens[index] as usize;
        if cursor + len as u64 + 1 > limit {
            return None;
        }
        *offset = cursor;
        written &= write_stack_word(runtime, stack, 1 + index, base + cursor);
        written &= copy_stack_string(
            runtime,
            stack,
            source.argv,
            index,
            meta.starts[index] as u64,
            len,
            cursor,
        );
        cursor += len as u64 + 1;
    }
    written &= write_stack_word(runtime, stack, 1 + argc, 0);
    for index in 0..envc {
        let len = meta.env_lens[index] as usize;
        if cursor + len as u64 + 1 > limit {
            return None;
        }
        written &= write_stack_word(runtime, stack, 2 + argc + index, base + cursor);
        written &= copy_stack_string(
            runtime,
            stack,
            source.env,
            index,
            meta.env_starts[index] as u64,
            len,
            cursor,
        );
        cursor += len as u64 + 1;
    }
    written &= write_stack_word(runtime, stack, 2 + argc + envc, 0);
    written &= write_auxv(runtime, stack, aux_index, base + offsets[0], aux);
    (written && cursor <= limit).then_some(offset)
}

/// 将 C 的 argc/argv/envp/auxv 写入同一栈段，再卸载管理器内的临时映射。
///
/// 布局冻结（M12）：rsp 指向 `[argc, argv...NULL, envp...NULL, auxv]`；指针表从
/// 栈顶页内偏移 0 起，字符串从 16 字节对齐的表尾开始连续排列。auxv 含
/// `AT_PAGESZ`/`AT_PHDR`/`AT_PHENT`/`AT_PHNUM`/`AT_ENTRY`/`AT_BASE`/`AT_EXECFN`
/// 与 `AT_NULL`。参数载体按块流式复制，管理器不保留字符串副本。
fn prepare_c_stack(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: &Capability,
    stack: Capability,
    args: Option<ArgsImage>,
    aux: &ElfAux,
) -> Option<u64> {
    let alias = ENDPOINT_CODE_PROBE_VA;
    runtime
        .memseg_map(stack, *self_cap, 0, alias, C_STACK_PAGES, RW)
        .ok()?;
    let mut mapped_args: Option<(Capability, u64)> = None;
    let result = (|| {
        let (source, meta) = match args {
            None => (
                CArgSource {
                    argv: StringSource::Fixed(&PROBE_ARGV),
                    env: StringSource::Fixed(&FIXED_ENV),
                },
                fixed_arg_meta(),
            ),
            Some(image) => {
                if image.pages == 0 {
                    return None;
                }
                runtime
                    .memseg_map(
                        image.image,
                        *self_cap,
                        image.offset_pages,
                        ARGS_PROBE_VA,
                        image.pages,
                        R_ONLY,
                    )
                    .ok()?;
                mapped_args = Some((image.image, image.pages));
                let blob = ARGS_PROBE_VA + SERVICE_ECHO_ARGS_OFFSET;
                let len = image.pages * FRAME_SIZE - SERVICE_ECHO_ARGS_OFFSET;
                let mut meta = parse_arg_image(runtime, blob, len)?;
                // legacy 格式没有 envp 段：沿用 M5 的管理器注入。
                let env = if meta.envc == 0 {
                    meta.envc = 1;
                    meta.env_lens[0] = PROBE_ENV[0].len() as u8;
                    StringSource::Fixed(&PROBE_ENV)
                } else {
                    StringSource::Image { blob }
                };
                (
                    CArgSource {
                        argv: StringSource::Image { blob },
                        env,
                    },
                    meta,
                )
            }
        };
        write_c_stack(runtime, source, &meta, aux)
    })();
    if let Some((_image, pages)) = mapped_args {
        let _ = runtime.memseg_unmap(*self_cap, ARGS_PROBE_VA, pages);
    }
    let unmapped = runtime
        .memseg_unmap(*self_cap, alias, C_STACK_PAGES)
        .is_ok();
    result.filter(|_| unmapped)
}

/// SPEC-105：把「管理器确实创建了端点」的证据、收到的建端点参数与**自解出的 ELF 入口**
/// 写回共享段固定偏移（内核见证据此读回）。
fn write_created_witness(
    runtime: &Runtime<impl SyscallTransport>,
    slot: usize,
    entry_offset: u64,
    token: Capability,
    manager: Capability,
) {
    // 入口只记 `ALPHA`(槽 0)/`BETA`(槽 1) 的——基础服务不写该字段，避免覆盖既有见证。
    let entry_offset_field = match slot {
        0 => Some(OFF_MGR_ENTRY_A),
        1 => Some(OFF_MGR_ENTRY_B),
        _ => None,
    };
    if let Some(field) = entry_offset_field {
        let _ = runtime.write_user_bytes(USER_SEG_VA + field, &entry_offset.to_le_bytes());
    }
    // 令牌/管理 cap 只记 **ALPHA**（槽 0）的——内核 `service_negotiated_ready` 讲的是 ALPHA 的
    // 协商，而后建的端点/服务会覆盖同一偏移。
    if slot == 0 {
        let _ =
            runtime.write_user_bytes(USER_SEG_VA + OFF_MGR_TOKEN, &token.as_raw().to_le_bytes());
        let _ = runtime.write_user_bytes(
            USER_SEG_VA + OFF_MGR_MANAGER,
            &manager.as_raw().to_le_bytes(),
        );
    }
}

/// 转发一条 `prepare(behavior)` 无 cap 唤醒 + 一条携带共享段 cap 的消息给端点。
///
/// 保留两条**连续**发送的 SPEC-104 协议。阶段 2 直投修复后，内核已可把带 cap 消息
/// 直接递送给阻塞在 `recv` 的接收者；移除此唤醒需同步修改服务端协议和见证。
/// M14：fd 0 的最小行规程。字节来自服务管理器持有的 COM1 设备 cap；
/// UART IRQ 唤醒管理器；无可用字节时立即返回事件循环。
#[derive(Clone, Copy)]
struct TtyInput {
    canonical: bool,
    echo: bool,
    signals: bool,
    line: [u8; STAGE5_TTY_LINE_MAX],
    line_len: usize,
    ready: [u8; STAGE5_TTY_LINE_MAX],
    ready_len: usize,
    eof: bool,
}

impl TtyInput {
    const fn new() -> Self {
        Self {
            canonical: true,
            echo: true,
            signals: true,
            line: [0; STAGE5_TTY_LINE_MAX],
            line_len: 0,
            ready: [0; STAGE5_TTY_LINE_MAX],
            ready_len: 0,
            eof: false,
        }
    }

    fn take(&mut self, max: usize) -> Option<(usize, [u8; STAGE5_TTY_READ_CHUNK])> {
        let mut bytes = [0u8; STAGE5_TTY_READ_CHUNK];
        if self.ready_len > 0 {
            let count = self.ready_len.min(max).min(STAGE5_TTY_READ_CHUNK);
            bytes[..count].copy_from_slice(&self.ready[..count]);
            for index in count..self.ready_len {
                self.ready[index - count] = self.ready[index];
            }
            self.ready_len -= count;
            return Some((count, bytes));
        }
        if self.eof {
            self.eof = false;
            return Some((0, bytes));
        }
        None
    }

    fn push(&mut self, byte: u8) {
        if self.ready_len < self.ready.len() {
            self.ready[self.ready_len] = byte;
            self.ready_len += 1;
        }
    }

    /// 处理一个输入字节；返回需要回显的字节（不超过 32）。
    fn feed(&mut self, byte: u8, echo: &mut [u8; 32]) -> usize {
        let mut out = 0usize;
        if !self.canonical {
            self.push(byte);
            if self.echo {
                echo[0] = byte;
                return 1;
            }
            return 0;
        }
        match byte {
            b'\n' | b'\r' => {
                for index in 0..self.line_len {
                    self.push(self.line[index]);
                }
                self.line_len = 0;
                self.push(b'\n');
                if self.echo {
                    echo[0] = b'\n';
                    out = 1;
                }
            }
            0x7f | 0x08 => {
                if self.line_len > 0 {
                    self.line_len -= 1;
                    if self.echo {
                        echo[0] = 0x08;
                        echo[1] = b' ';
                        echo[2] = 0x08;
                        out = 3;
                    }
                }
            }
            0x04 => {
                if self.line_len == 0 {
                    self.eof = true;
                } else {
                    for index in 0..self.line_len {
                        self.push(self.line[index]);
                    }
                    self.line_len = 0;
                }
            }
            _ => {
                if self.line_len + 1 < self.line.len() {
                    self.line[self.line_len] = byte;
                    self.line_len += 1;
                }
                if self.echo {
                    echo[0] = byte;
                    out = 1;
                }
            }
        }
        out
    }
}

/// Flush replies before consuming more UART bytes. A full mailbox keeps both the
/// request and input unchanged; a cancellation acknowledges whether bytes committed.
#[allow(clippy::too_many_arguments)]
fn tty_pump<T: SyscallTransport>(
    runtime: &Runtime<T>,
    serial: Option<Capability>,
    irq: Option<Capability>,
    drain: &mut bool,
    input: &mut TtyInput,
    reads: &mut TtyReads,
    signal_caps: &[Option<Capability>; MAX_CLIENTS],
    echo_len: &mut u64,
    echo_hash: &mut u32,
) {
    for slot in &mut reads.slots {
        let Some(read) = *slot else {
            continue;
        };
        if read.state != CANCEL_WAITING && read.state != CANCEL_SERVED {
            continue;
        }
        let payload = STAGE5_TTY_CANCEL_ACK_TAG
            | (u64::from(read.sequence) << 32)
            | u64::from(read.state == CANCEL_WAITING);
        if runtime
            .send(
                TaskId::from_raw(read.cookie as u32),
                read.reply,
                payload,
                &[],
            )
            .is_ok()
        {
            if read.state == CANCEL_WAITING {
                *slot = None;
            } else if let Some(read) = slot {
                read.state = SERVED;
            }
        }
    }
    loop {
        while let Some(index) = reads.oldest() {
            let read = reads.slots[index].expect("occupied read slot");
            let mut next = *input;
            let Some((count, bytes)) = next.take(read.max as usize) else {
                break;
            };
            let mut data = 0;
            for (index, byte) in bytes[..count].iter().enumerate() {
                data |= u64::from(*byte) << (8 * index);
            }
            let payload = STAGE5_TTY_READ_REPLY_TAG
                | (u64::from(read.sequence) << 32)
                | ((count as u64) << STAGE5_TTY_READ_COUNT_SHIFT)
                | data;
            if runtime
                .send(
                    TaskId::from_raw(read.cookie as u32),
                    read.reply,
                    payload,
                    &[],
                )
                .is_err()
            {
                if runtime
                    .task_cookie(TaskId::from_raw(read.cookie as u32))
                    .ok()
                    != Some(read.cookie)
                {
                    reads.slots[index] = None;
                    continue;
                }
                return;
            }
            *input = next;
            reads.slots[index]
                .as_mut()
                .expect("occupied read slot")
                .state = SERVED;
            *drain = true;
        }
        if !*drain || input.eof || input.ready_len + input.line_len >= STAGE5_TTY_LINE_MAX {
            return;
        }
        let (Some(serial), Some(irq)) = (serial, irq) else {
            return;
        };
        // This loop drains bytes already present; it never waits for a future byte.
        let Ok(status) = runtime.dev_ioport_in(serial, IOPORT_BASE + 5) else {
            return;
        };
        if status & 1 == 0 {
            *drain = false;
            let _ = runtime.dev_irq_unmask(irq);
            return;
        }
        let Ok(byte) = runtime.dev_ioport_in(serial, IOPORT_BASE) else {
            return;
        };
        if input.signals && matches!(byte, 3 | 28) {
            input.line_len = 0;
            input.ready_len = 0;
            input.eof = false;
            let mut notified = 0u32;
            for read in reads
                .slots
                .iter()
                .flatten()
                .filter(|r| r.state == prima_user::console::WAITING)
            {
                let task = read.cookie as u32;
                if task as usize >= MAX_CLIENTS || notified & (1 << task) != 0 {
                    continue;
                }
                if signal_caps[task as usize]
                    .is_some_and(|cap| runtime.send_target_cookie(cap).ok() == Some(read.cookie))
                {
                    let _ = runtime.notify_task(
                        TaskId::from_raw(task),
                        if byte == 3 { 2 } else { 3 },
                        0,
                    );
                    notified |= 1 << task;
                }
            }
            if input.echo {
                for byte in [b'^', if byte == 3 { b'C' } else { b'\\' }, b'\n'] {
                    let _ = runtime.dev_ioport_out(serial, IOPORT_BASE, byte);
                    *echo_len += 1;
                    *echo_hash = native_app_hash(*echo_hash, byte);
                }
            }
            continue;
        }
        let mut echo = [0; 32];
        let count = input.feed(byte, &mut echo);
        for &byte in &echo[..count] {
            let _ = runtime.dev_ioport_out(serial, IOPORT_BASE, byte);
            *echo_len += 1;
            *echo_hash = native_app_hash(*echo_hash, byte);
        }
    }
}

fn forward(runtime: &Runtime<impl SyscallTransport>, endpoint: &Endpoint, segment: Capability) {
    let receiver = TaskId::from_raw(endpoint.id as u32);
    let _ = runtime.send(
        receiver,
        endpoint.authority,
        SERVICE_PREPARE_TAG | endpoint.behavior,
        &[],
    );
    let _ = runtime.send(receiver, endpoint.authority, 0, &[segment]);
}

fn idle() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    #[cfg(feature = "abi-joint")]
    {
        let rt = Runtime::x86_64();
        if let Some(loc) = _info.location()
            && let Ok(port) = rt.dev_ioport_create(IOPORT_BASE, IOPORT_COUNT)
        {
            let _ = serial_puts(&rt, port, b"S7ERR|manager_line=");
            let _ = serial_dec(&rt, port, u64::from(loc.line()));
            let _ = serial_puts(&rt, port, b"\n");
        }
        if let Ok(exit) = rt.dev_ioport_create(0xf4, 1) {
            let _ = rt.dev_ioport_out(exit, 0xf4, 17);
        }
    }
    idle()
}

fn run_domain_probe(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    registry: &[Option<Endpoint>; SERVICES],
    roots: [Option<Capability>; 2],
    managers: [Option<Capability>; 2],
    serial: Option<Capability>,
) -> bool {
    use prima_user::domain_probe::{FOREIGN, INIT, LOG, TAG_MASK, WORD_MASK};
    let (Some(a), Some(b), Some(ra), Some(rb), Some(kill), Some(serial)) = (
        registry[0],
        registry[1],
        roots[0],
        roots[1],
        managers[0],
        serial,
    ) else {
        return false;
    };
    if ra == rb || ra.as_raw() & !WORD_MASK != 0 || rb.as_raw() & !WORD_MASK != 0 {
        return false;
    }
    let _ = serial_puts(runtime, serial, b"S6DOM|roots a=");
    let _ = serial_dec(runtime, serial, ra.as_raw());
    let _ = serial_puts(runtime, serial, b";b=");
    let _ = serial_dec(runtime, serial, rb.as_raw());
    let _ = serial_puts(runtime, serial, b"\r\n");
    for (endpoint, root) in [(a, ra), (b, rb)] {
        let Ok(log) = runtime.cap_derive(self_cap, Rights::from_bits(1 | (1 << 5))) else {
            return false;
        };
        if runtime.namespace_bind(root, "log", log).is_err() {
            return false;
        }
        let Ok(view) = runtime.cap_derive(root, NS_RESOLVE_RIGHTS) else {
            return false;
        };
        if runtime
            .send(
                TaskId::from_raw(endpoint.id as u32),
                endpoint.authority,
                INIT,
                &[view],
            )
            .is_err()
        {
            return false;
        }
    }
    // Both clients must have initialized the same VA before either checks it.
    let mut initialized = 0u8;
    for _ in 0..2 {
        let Ok(message) = runtime.receive() else {
            return false;
        };
        if message.sender == Some(TaskId::from_raw(a.id as u32))
            && message.payload == INIT | a.id
            && initialized & 1 == 0
        {
            initialized |= 1;
        } else if message.sender == Some(TaskId::from_raw(b.id as u32))
            && message.payload == INIT | b.id
            && initialized & 2 == 0
        {
            initialized |= 2;
        } else {
            return false;
        }
    }
    if initialized != 3 {
        return false;
    }
    for (step, endpoint, foreign) in [(0, a, rb), (1, b, ra), (2, b, ra)] {
        if step == 2 && runtime.process_terminate(kill, 9).is_err() {
            return false;
        }
        if runtime
            .send(
                TaskId::from_raw(endpoint.id as u32),
                endpoint.authority,
                FOREIGN | foreign.as_raw(),
                &[],
            )
            .is_err()
        {
            return false;
        }
        let Ok(message) = runtime.receive() else {
            return false;
        };
        if message.sender != Some(TaskId::from_raw(endpoint.id as u32))
            || message.payload & TAG_MASK != LOG
            || message.payload & WORD_MASK != (endpoint.id << 8) | 7
        {
            return false;
        }
        let _ = serial_puts(runtime, serial, b"S6DOM|log step=");
        let _ = serial_dec(runtime, serial, step);
        let _ = serial_puts(runtime, serial, b";task=");
        let _ = serial_dec(runtime, serial, endpoint.id);
        let _ = serial_puts(runtime, serial, b";flags=7\r\n");
    }
    true
}
