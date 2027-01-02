use core::fmt;
use core::num::NonZeroU32;

use crate::group::{GroupError, GroupTable, MAX_GROUP_MEMBERS};
use crate::handle::Handle;
use crate::mem::FrameInventory;
use crate::namespace::{MAX_PATH_COMPONENTS, NsEntry, NsEntryKind, Path};
use crate::rights::{DeviceKind, ObjectKind, Right, Rights};
use prima_x86_64_ostd::sync::StaticCell;

#[path = "completion.rs"]
pub mod completion;
#[path = "gate.rs"]
pub mod gate;
#[path = "gate_audit.rs"]
pub mod gate_audit;
#[cfg(feature = "gate-audit-probe")]
#[path = "diagnostics/gate_audit_probe.rs"]
pub mod gate_audit_probe;
#[cfg(feature = "gate-probe")]
#[path = "diagnostics/gate_probe.rs"]
pub mod gate_probe;
#[path = "launch.rs"]
pub mod launch;

pub const INIT_TASK_ID: u32 = 1;
/// 初始根 Capability 的**物理槽索引**（S2-D1：句柄 = 槽索引 + generation）。
pub const IMAGE_CAP_SLOT: u32 = 1;
pub const NAMESPACE_CAP_SLOT: u32 = 2;
pub const TASK_CAP_SLOT: u32 = 3;
pub const INITIAL_CAPABILITY_COUNT: u32 = 3;
/// 初始根 Capability 的 generation（首次投入使用的槽）。
pub const INITIAL_CAP_GENERATION: u32 = 1;

/// const 上下文里构造句柄（非法组合返回 [`Handle::ZERO`]，由调用方常量保证合法）。
const fn cap_handle(slot: u32, generation: u32) -> Handle {
    match Handle::new(slot, generation) {
        Ok(handle) => handle,
        Err(_) => Handle::ZERO,
    }
}

/// 初始 image Segment Capability 的 ABI 句柄。
pub const IMAGE_CAP_HANDLE: Handle = cap_handle(IMAGE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// 初始 Namespace Capability 的 ABI 句柄。
pub const NAMESPACE_CAP_HANDLE: Handle = cap_handle(NAMESPACE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// 初始 Task Capability 的 ABI 句柄。
pub const TASK_CAP_HANDLE: Handle = cap_handle(TASK_CAP_SLOT, INITIAL_CAP_GENERATION);

/// §5.1：image Segment 的对象 ID（阶段 3 的 `SegmentTable` 槽位）。
pub const IMAGE_SEGMENT_ID: u32 = 1;
/// §5.4：init Namespace 的对象 ID。
pub const INIT_NAMESPACE_ID: u32 = 1;
/// §14 步骤 5：image Segment 根 Capability 的有限权限集。
pub const IMAGE_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::SegMapR,
    Right::SegMapX,
    Right::SegDestroy,
]);
/// §14 步骤 5：init Namespace 根 Capability 的**完整且有限**的 Namespace 权限集。
///
/// 先前实现用通配符 `"all"`，违反 §4.1 的 `FiniteSet<Right>` 与 `well_typed_rights`；
/// SPEC-061 改为规范列出的有限集（这会修正 `bootstrap_ready.namespace_rights` 的取值）。
pub const NAMESPACE_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::NsResolve,
    Right::NsBind,
    Right::NsUnbind,
    Right::NsMount,
    Right::NsUnmount,
    Right::NsDestroy,
]);
/// §14 步骤 5：init Task 根 Capability 的有限权限集。
pub const TASK_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::TaskSend,
    Right::TaskManageVSpace,
    Right::TaskDestroy,
]);
/// DG-5-4b-3c：受管组根 Capability 的权限集（管理器持有）。
pub const GROUP_ROOT_RIGHTS: Rights =
    Rights::from_rights(&[Right::Derive, Right::GroupJoin, Right::GroupDestroy]);
/// S2-D1：Capability 物理槽总数（初始 3 + 预定义异常源 + 平台 Segment cap + 派生 + 余量）。
///
/// 槽位会被复用（释放时 generation 递增），故该值是**同时存活**的 Capability 上限，
/// 不是历史累计数。
///
/// SPEC-094：boot 期峰值已达 **62**，`task_create` 前置（`live_count + 3 + initial_count
/// ≤ MAX`）在给 `ALPHA` 端点加一条独立栈段 cap 后需要 ≥ 68 的余量——原值 64 会令 boot 自测的
/// `task_create` 失败，调度器随后在 init 的 `SYS_YIELD` 上 `pick_next` 无 Ready 任务而 panic
/// （实测 `syscall.rs` `yield_call`）。按项目既有先例（SPEC-074 审计、SPEC-091 vspace：容量墙
/// → 扩展并**照实重测结构体守卫**）把上限提到 **72**。
///
/// SPEC-104：服务管理器迁移后端点/客户端改为以 `servicemgr` 为对端——init 从管理器的管理 cap
/// **运行期派生**三条发送凭据作 `initial_cap0`（原 bootstrap 发送凭据仍铸留、不再移动），客户端
/// Hello 与两端点自报各多携一条自管理 cap，`servicemgr` 另派生三份段 cap（RW×2 给端点、R 给
/// init）。峰值越过 72，故照 SPEC-094 先例扩到 **80**。
///
/// SPEC-106（S4-D3）：服务表从 2 项扩到 5 项（日志/Namespace/基础存储三个基础服务各为独立任务），
/// 每个服务需一条独立代码段 cap、一条独立栈段 cap（`init` 持有、随建端点移交给管理器），另加
/// 服务任务自身与运行期派生的 cap；活动峰值实测已达 **95**，故照 SPEC-094/104 先例扩到 **144**。
/// 该扩容把 [`NS_ROOT_CAP_SLOT_BASE`] 推到 136，槽 62..67 用于六个服务的段 cap。
///
/// 为在同一结构体里容纳该扩容，Segment 对象表已**移入静态 arena**（[`SEGMENT_ARENA`]），
/// 腾出 5.3 KiB；守卫仍为 13 KiB。
///
///
/// **M4 144 → 160**：文件服务的 Namespace 授权令牌在 C 任务创建后占用一个 cap，且
/// C 的创建本身需要 `live + 3 + initial`；原上限下 `derive_capability_to_holder`
/// 在结构性根派生时返回 `CapacityExceeded`，C 任务无法创建。照既有先例扩容并重测。
///
/// 守卫（`BootstrapState` ≤ 13 KiB）**未放宽**，见
/// `bootstrap_state_stays_within_the_stack_budget`（SPEC-104 照实重测；SPEC-106 再次照实重测）。
// Fork's inherited tokens and authenticated two-cap service handoff coexist.
// The 160-slot build peaks at 153 while reserved internal slots make both
// handoff derivations fail. Keep the 13 KiB BootstrapState guard unchanged.
#[cfg(not(feature = "smp-stress"))]
pub const MAX_CAPABILITY_SLOTS: usize = 192;
/// 7-B 压测镜像：4 worker + 并行 fork/exec 与 TLB 段/凭据峰值需要额外槽位。
#[cfg(feature = "smp-stress")]
pub const MAX_CAPABILITY_SLOTS: usize = 256;
/// 兼容别名：历史上该常量用于 positions 表容量，现等于槽位数。
const MAX_CAPABILITY_POSITIONS: usize = MAX_CAPABILITY_SLOTS;

/// ISSUE-AUTH-003：平台/见证 Task 的结构根预留槽区间。
///
/// 这些 Task 由内部 `create_task` 辅助路径创建，其根 cap 不能占用最低空闲槽——那会平移
/// init 机器码内嵌的派生句柄槽（S2-D2）与既有 QEMU 证据。区间位于动态分配峰值之上、
/// Namespace 根区间（[`NS_ROOT_CAP_SLOT_BASE`] = 136）之下，并由 [`CapabilitySlotTable::alloc`]
/// 跳过，避免运行期动态分配撞入。
pub const INTERNAL_TASK_ROOT_SLOT_BASE: u32 = 120;
pub const INTERNAL_TASK_ROOT_SLOT_COUNT: u32 = 8;

/// 任务表容量（含已保留槽位与已销毁记录）。
///
/// SPEC-087：普通 id 空间 `2..8` 被保留的 Dead（3/4）与 Faulted（5/6/7）记录占满，
/// `next_free_id` 返回 `None`，故上调至 12 使存活的 Rust 客户端拿到 id 8。
/// `user::USER_TASK_KSTACK_COUNT` 覆盖 id 3..18；超过覆盖范围时，
/// `register_created_task` 会确定性失败（`NoSpace`）而非带着空内核栈调度。
/// SPEC-106：S4-D3 的服务表扩到 5 项——`servicemgr`8 + 客户端 9 + 五个服务端点 10..14，故上限
/// 12→**16**。阶段 5 为全量服务之后的首个 C Task 预留 id 16。
/// 阶段 5 片 C：tty 服务占 id 16，C 探针因此改占 id 17，表容量 17→**18**；内核栈数组
/// （`user::USER_TASK_KSTACK_COUNT = 16`，覆盖 id 3..18）仍足用。
/// `sched` 复用此常量。
#[cfg(not(feature = "smp-stress"))]
pub(crate) const MAX_TASKS: usize = 18;
/// 7-B 压测镜像：额外 8 槽容纳 4 worker + 各自 fork 子任务（默认镜像仍为 18）。
#[cfg(feature = "smp-stress")]
pub(crate) const MAX_TASKS: usize = 26;
/// STAB-4a：单个能力空间的准入上限。
///
/// 单位是 `Process.cap_space`（线程与 fork 子共享）。Task 上限按 live Task 计；
/// Capability 上限按 `HeldByTask` 位置计。内核内部 `create_task`、平台/内核持有
/// 的 Capability 与消息/Namespace 容器不计入用户域，保持既有 bring-up 路径不变。
pub const MAX_TASKS_PER_SPACE: usize = 8;
pub const MAX_CAPABILITIES_PER_SPACE: usize = 64;
/// STAB-4d：单个能力空间的映射页上限。
///
/// 按 `TaskVspace` 条目计：每个 Task 在其根中的每页映射各计一页；fork/COW
/// 复制到子根的映射再次计入同一域（地址空间/页表压力按根计，共享物理帧不
/// 折抵）。上限允许一个 526 页的静态 Linux 映像与其 fork 子同时存在。
pub const MAX_MAPPED_PAGES_PER_SPACE: usize = 1536;
/// STAB-4f：单个能力空间可创建的共享 Segment 物理帧上限。
///
/// 与 [`MAX_MAPPED_PAGES_PER_SPACE`] 的地址空间页不同，这里计的是**物理帧
/// 所有者**：每个活跃 Segment 的全部帧归属其创建者域（`SegmentObject::owner_space`
/// 在创建时快照），因此一个共享段映射进多个 Task 只计一次物理内存。用户可见的
/// `memseg_create` 受此限；内核创建路径（平台段、boot 服务映像、exec 私有段）
/// 归内核域，不受每域上限约束。
///
/// 取值 **1536** 与 [`MAX_MAPPED_PAGES_PER_SPACE`] 对齐，并容纳既有 W7 exec
/// 探针的冻结用法：同一 fork 族在一个域内先建 526 页大映像（4 段）、再建 6 个
/// 149 页压力段（894 页）以触发**全局**帧耗尽；上限必须高于 1420，否则域限会
/// 提前拒绝、把全局 `ENOSPC` 变成 `ENOENT`。全局可用帧约 29695，单域 1536 页
/// 远小于全局，隔离仍成立。
pub const MAX_SEGMENT_FRAMES_PER_SPACE: usize = 1536;
/// Audit 容量。
///
/// SPEC-071（`ISSUE-TASK-003`）：§13.1/W13 要求**每次** Task 状态迁移都追加 `TaskStateChanged`。
/// 实测补齐调度路径后 boot 期共 **50** 条该类事件、审计总需求 130 条 > 原容量 128（被打满），
/// 故按项目既有先例（切片 R：**保留 16 KiB 结构体守卫**、调整容量并显式登记）把容量提到 170。
///
/// 尺寸实测：`AuditEvent` = 24 B（`Option` 经 niche 优化同为 24 B），`BootstrapState` 由
/// 15304 B 增至 **16312 B**，仍 ≤ 守卫 16384 B——**守卫未放宽**，但结构体余量只剩 72 B。
/// 后续任何进一步存储增长都**必须先做审计存储重构**（把 `AuditLog` 移出 `BootstrapState`），
/// 登记为已知瓶颈。
/// SPEC-074：容量不再受 `BootstrapState` 守卫约束（存储已移出结构体），故提到 256 以留足余量。
/// 2026-10-13：256 在 boot 期已贴上限（实测补事件即 `AuditFull` 级联），提到 512 为
/// `ISSUE-EXC-011` 的 Task Capability 审计补事件留出余量（仍不占 `BootstrapState`）。
/// 2026-10-15（SPEC-114）：512 在 boot 期已**贴上限**——加入第 6 个服务（用户态驱动）后，
/// 它自身两次被调度（`Ready→Running→BlockedRecv`）**并**令服务管理器多出若干 `Running↔BlockedRecv`
/// 往返，迁移事件净增 36 条；实测峰值 `used=530`（512 下首个抢占 tick 即 `AuditFull`，经
/// `sched::switch_to` 的 `expect` 变成 panic）。提到 **768** 留 ~45% 余量。
/// **M4（2026-10-18）768 → 2048**：文件授权在 C 任务创建后增加一次 `ns_bind`，每次 `open`
/// 的 `NsResolve` 解析也会追加审计；更主要的是同步文件请求让 C/管理器/存储服务多出大量
/// `Running↔BlockedRecv` 迁移。768 在探针运行期触顶并触发 `append without capacity
/// precheck`；实测收尾 `used=1268`。照既有先例扩容并照实重测，未放宽任何检查。
/// **M8（2026-10-20）2048 → 8192**：用户态 VFS 的多级路径用 OPEN/PATH/COMMIT 三段式传输，
/// 目录枚举又把一段 listing 按 3 字节分片；探针的同步文件 IPC 与迁移事件显著多于 M7。
/// 2048 在 M7 已用到 1969，本片必然触顶。按既有先例扩容并照实重测，未放宽任何检查。
/// 该容量不占 `BootstrapState`（存储已在 [`AUDIT_ARENA`] 静态），故不受 16 KiB 守卫约束。
// The complete execve/crt/reexec witness exceeds the old 8192-record budget
// through the bounded 3-byte VFS protocol. Storage remains outside the state.
const MAX_AUDIT_EVENTS: usize = 16384;

/// SPEC-074：审计 arena 按**实例**划分的区段数。
///
/// 内核只构造一个 `BootstrapState`，故只需 1 段；host 单测并行构造多个 state（每次 `empty()`
/// 领一段），需要足够多段才不至于耗尽。段数与容量都**不影响 `BootstrapState` 尺寸**。
#[cfg(not(test))]
const AUDIT_REGIONS: usize = 1;
#[cfg(test)]
const AUDIT_REGIONS: usize = 512;

/// 切片 L：内核 actor 的 Task ID。异常通知以此作为发送者，永不参与 `is_live` 校验。
pub const KERNEL_ACTOR: u32 = 0;
/// 切片 L：异常源数量上限（page_fault_source + syscall_trap_source + 余量）。
const MAX_EXC_SOURCES: usize = 4;
/// 切片 L：单个异常源的订阅者上限。
const MAX_SUBSCRIBERS: usize = 4;
/// 切片 L：预定义异常源 Capability 的槽位起始索引（初始 3 槽之后）。
///
/// 平台初始化按固定顺序创建 `page_fault_source`、`syscall_trap_source`，故它们拿到
/// 槽 4、5，句柄分别为 [`EXC_PAGE_FAULT_HANDLE`]、[`EXC_SYSCALL_TRAP_HANDLE`]。
pub const EXC_SOURCE_CAP_SLOT_BASE: u32 = 4;
/// `page_fault_source` 根 Capability 的 ABI 句柄。
pub const EXC_PAGE_FAULT_HANDLE: Handle =
    cap_handle(EXC_SOURCE_CAP_SLOT_BASE, INITIAL_CAP_GENERATION);
/// `syscall_trap_source` 根 Capability 的 ABI 句柄。
pub const EXC_SYSCALL_TRAP_HANDLE: Handle =
    cap_handle(EXC_SOURCE_CAP_SLOT_BASE + 1, INITIAL_CAP_GENERATION);
/// 切片 L：异常源根 Capability 的权限集（对齐 §12.6）。
pub const EXC_SOURCE_RIGHTS: Rights =
    Rights::from_rights(&[Right::Derive, Right::ExcSubscribe, Right::ExcSourceDestroy]);
/// 切片 L：预定义 `page_fault_source` 的 ID。
pub const PAGE_FAULT_SOURCE_ID: u32 = 1;

/// SPEC-070：`Faulted` 见证 Task 的**保留槽位** id（普通 id 从 2 起分配）。
///
/// 用保留槽位而非 `next_free_id`，使该 Task 不占用普通 id——既有 `child=3`/`grandchild=4`
/// 等 id 证据不发生顺移。
pub const FAULT_WITNESS_TASK_ID: u32 = 7;

/// SPEC-072：内核回收见证的**保留槽位**——不可恢复的 Faulted 任务（将被回收）。
pub const RECLAIM_WITNESS_TASK_ID: u32 = 6;
/// SPEC-072：内核回收反例的**保留槽位**——可恢复的 Faulted 任务（必须被拒绝回收）。
pub const RECLAIM_NEGATIVE_TASK_ID: u32 = 5;
/// 切片 L：预定义 `syscall_trap_source` 的 ID。
pub const SYSCALL_TRAP_SOURCE_ID: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditEvent {
    MessageSent {
        message_id: u32,
        sender: u32,
        receiver: u32,
    },
    /// Private completion lifecycle; no user capability is minted.
    Completion {
        object: u32,
        owner: u64,
        generation: u64,
        action: completion::Action,
    },
    MessageReceived {
        message_id: u32,
        receiver: u32,
    },
    MessageDropped {
        message_id: u32,
    },
    TaskDestroyed {
        task_id: u32,
        generation: u32,
    },
    CapabilityDerived {
        cap: Handle,
        parent: Handle,
        holder: u32,
    },
    CapabilityMoved {
        cap: Handle,
        from: CapabilityLocation,
        to: CapabilityLocation,
    },
    CapabilityRevoked {
        cap: Handle,
    },
    /// Controlled fork inheritance; distinct from user cap_derive's Derive gate.
    CapabilityForkInherited {
        cap: Handle,
        source: Handle,
        child: u32,
    },
    CapabilityForkRebound {
        cap: Handle,
        source: Handle,
        child: u32,
    },
    ForkPrepared {
        parent: u32,
        child: u32,
        ticket: Handle,
    },
    ForkPublished {
        child: u32,
    },
    ForkAborted {
        child: u32,
    },
    /// S2-D2：显式 `cap_drop`（§4.5）。撤销走 [`AuditEvent::CapabilityRevoked`]。
    CapabilityDropped {
        cap: Handle,
    },
    /// 切片 L：异常源创建（§12.6）。
    ExcSourceCreated {
        source_id: u32,
        cap: Handle,
        kind: ExcKind,
    },
    /// 切片 L：订阅成功（§12.4）。
    ExcSubscribed {
        source_id: u32,
        task: u32,
        kind: ExcKind,
    },
    /// 切片 L：取消订阅（§12.4）。
    ExcUnsubscribed {
        source_id: u32,
        task: u32,
    },
    /// 切片 L：异常触发（§12.5）。
    ExceptionRaised {
        source_id: u32,
        kind: ExcKind,
    },
    /// 切片 P：Bootstrap 铸造初始 Authority（§14 步骤 9 / §13.1 `Bootstrapped`）。
    Bootstrapped,
    /// 切片 P：对象创建（§13.1 要求活动对象有创建事件）。
    ObjectCreated {
        object_id: u32,
        kind: ObjectKind,
    },
    /// 对象销毁。各对象种类独立分配 ID，故审计必须携带准确类型。
    ObjectDestroyed {
        object_id: u32,
        kind: ObjectKind,
    },
    /// DG-5-4b-3c：Task 加入受管组（成员集合变化）。
    GroupJoined {
        group: u32,
        task: u32,
    },
    /// M15：WaitObject generation 递增（COSIR §21.2.2）。
    WaitSignaled {
        object_id: u32,
        generation: u64,
    },
    /// 切片 P：Task 状态迁移（W13 要求每次迁移有事件）。
    TaskStateChanged {
        task_id: u32,
        status: TaskStatus,
    },
    /// SPEC-073 / §12.10 成功动作 4：一次成功的 `exc_resume`（§13.1 的唯一例外——
    /// `Faulted → Ready` 以本事件记录，而非 `TaskStateChanged`）。
    TaskResumed {
        task_id: u32,
    },
    /// DG-7-2d：某 IRQ 线超预算后由所有者显式解除掩码恢复。
    IrqStorm {
        line: u8,
    },
    /// S2-D4：`task_create` 成功（§8.1 步骤 8）。
    TaskCreated {
        task_id: u32,
        generation: u32,
    },
    TaskTlsSet {
        caller: u32,
        task_cookie: u64,
        base: u64,
    },
    GateThreadSpawned {
        gate: u32,
        request: u32,
        service_cookie: u64,
        parent_cookie: u64,
        child_cookie: u64,
    },
    GateTaskForked {
        request: u32,
        service_cookie: u64,
        parent_cookie: u64,
        child_cookie: u64,
    },
    GateImageReplaced {
        request: u32,
        service_cookie: u64,
        task_cookie: u64,
        old_root: (u64, u64),
        new_root: (u64, u64),
        entry: u64,
    },

    TaskContextGranted {
        caller: u32,
        manager: Handle,
        context: Handle,
        task_cookie: u64,
    },
    GateContextAccessed {
        gate: u32,
        request: u32,
        client_cookie: u64,
        service_cookie: u64,
        context: Handle,
        rip: u64,
        rsp: u64,
        rflags: u64,
        fpu: bool,
        write: bool,
    },
    TaskImageLoaded {
        caller: u32,
        task_cookie: u64,
        entry: u64,
    },
    /// SPEC-081 / §13.1 `CapMinted`：铸造根 Capability（`parent = None`）。
    ///
    /// §14 步骤 9 要求 bootstrap 也记录三条初始根的铸造事件；它们虽由
    /// [`InitialCapability`] 表示，仍以本事件入审计（W13 的创建记录）。
    CapabilityMinted {
        cap: Handle,
        holder: u32,
    },
    /// SPEC-081 / §11.3：`ns_bind` 成功。
    NsBound {
        ns: u32,
        path: Path,
        cap: Handle,
    },
    /// SPEC-081 / §11.4：`ns_unbind` 成功。
    NsUnbound {
        ns: u32,
        path: Path,
        cap: Handle,
    },
    /// SPEC-081 / §11.5：`ns_mount` 成功（挂载子 Capability 是新派生的）。
    NsMounted {
        ns: u32,
        path: Path,
        source_ns: u32,
        cap: Handle,
    },
    /// SPEC-081 / §11.6：`ns_unmount` 成功（含 stale Mount 的清理）。
    NsUnmounted {
        ns: u32,
        path: Path,
        cap: Handle,
    },
    /// SPEC-081 / §11.7：`ns_resolve` 成功。
    ///
    /// §13.1 要求它记录：起始 Namespace Capability、规范化路径、依次经过的 Mount Capability、
    /// 最终父 Capability 与新 Capability——本事件的 `start_cap`/`path`/`mounts`/`parent`/`cap`
    /// 逐项对应。
    NsResolved {
        start_cap: Handle,
        path: Path,
        mount_count: u8,
        mounts: [Handle; MAX_PATH_COMPONENTS],
        parent: Handle,
        cap: Handle,
    },
    /// SPEC-082 / §10.2 成功动作 3：`timer_set`（无论随后是 `Pending` 还是立即 `Fired`）。
    TimerSet {
        timer_id: u32,
        creator: u32,
        deadline: Instant,
    },
    /// SPEC-082 / §10.2/§10.3/§10.6：Timer 进入 `Fired`（每次进入恰一条——exactly-once 的一半）。
    TimerFired {
        timer_id: u32,
        deadline: Instant,
        fired_at: Instant,
    },
    /// SPEC-082 / §10.4/§10.5：Timer 进入 `Cancelled`（`Pending` 的显式取消或 recipient 销毁）。
    TimerCancelled {
        timer_id: u32,
        reason: TimerCancelReason,
    },
    /// COSIR §7.4 / M10：一次成功的 `memseg_protect`。
    ///
    /// 规范以 `(target_base, page_count)` 表达整段区间的原子改权，故一次调用一条事件。
    /// `access` 是新的逻辑访问集。
    VspaceProtChanged {
        task_id: u32,
        base: u64,
        page_count: u32,
        access: Rights,
        task_cap: Handle,
    },
    VspaceAccessEnabled {
        task_id: u32,
        base: u64,
        page_count: u32,
        enabled: bool,
        task_cap: Handle,
    },
    /// S6-M1/M1b：门控创建（铸出 Gate 根能力之前）。`service_cookie` 含 Task 代次。
    GateCreated {
        gate: u32,
        service: u32,
        service_cookie: u64,
    },
    /// S6-M1/M1b：一个客户端绑定到门控；`orphan` 是服务授权消失后的返回值。
    GateAttached {
        gate: u32,
        client: u32,
        client_cookie: u64,
        orphan: u64,
    },
    /// S6-M1/M1b：客户端 trap 被拦下，原始 number/args 按不透明 u64 记录。
    GateTrapped {
        gate: u32,
        request: u32,
        client_cookie: u64,
        number: u64,
        args: [u64; 6],
        flags: u64,
    },
    /// S6-M1/M1b：请求交付给服务者（请求能力已安装）。
    GateDelivered {
        gate: u32,
        request: u32,
        service: u32,
        /// Immutable request-root history; retained after every alias retires.
        root: CapabilityHistoryRecord,
    },
    /// S6-M1/M1b：容量等待者按 FIFO 晋级到可递送队列。
    GatePromoted {
        gate: u32,
        request: u32,
    },
    /// S6-M1/M1b：请求终结（reply/abort/孤儿化各有原因）；`value` 为不透明返回值。
    GateTerminated {
        gate: u32,
        request: u32,
        value: u64,
        reason: gate::Reason,
    },
    /// S6-M1/M1b：固定服务者死亡，门控孤儿化；`requests` 是同时终结的请求数。
    GateOrphaned {
        gate: u32,
        requests: u32,
    },
    /// S6-M1/M1b：客户端销毁解除绑定（服务者侧保留 fail-closed 的其余绑定）。
    GateDetached {
        gate: u32,
        client: u32,
    },
    /// S6-M1/M1b：请求者销毁时不恢复帧，只撤销请求能力。
    GateCancelled {
        gate: u32,
        request: u32,
    },
    /// Successful proxy copy; raw addresses and direction have no OS semantics.
    GateCopied {
        gate: u32,
        request: u32,
        client_cookie: u64,
        service_cookie: u64,
        client_va: u64,
        service_va: u64,
        len: u64,
        out: bool,
    },
    /// Native control rejection. Args retain the caller's raw local handles;
    /// an invalid handle is not asserted to identify a Gate or Request.
    GateControlRejected {
        caller: u32,
        caller_cookie: u64,
        number: u64,
        args: [u64; 6],
        result: u64,
    },
}

/// DG-3：单域上限另让出 1024 条给其它用户域；内核另有 1024 条保留。
const AUDIT_DOMAIN_LIMIT: usize = MAX_AUDIT_EVENTS - 2 * AUDIT_KERNEL_RESERVE;
/// DG-3：留给内核域与必要事件的全局余量；用户域合计最多使用 `MAX - 保留`。
const AUDIT_KERNEL_RESERVE: usize = MAX_AUDIT_EVENTS / 16;

#[derive(Clone, Copy)]
pub struct AuditLog {
    /// 本实例在 [`AUDIT_ARENA`] 中的区段起点（按段划分，实例之间不重叠）。
    base: usize,
    /// 已追加条数（区段内的偏移由 `base + count` 给出）。
    count: usize,
    reserved: usize,
}

impl core::fmt::Debug for AuditLog {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AuditLog")
            .field("base", &self.base)
            .field("count", &self.count)
            .field("reserved", &self.reserved)
            .finish()
    }
}

impl PartialEq for AuditLog {
    fn eq(&self, other: &Self) -> bool {
        self.count == other.count && self.reserved == other.reserved
    }
}

impl Eq for AuditLog {}

/// SPEC-074：审计条目的**存储**——与 `BootstrapState` 解耦。
///
/// 移出结构体的理由是尺寸：`BootstrapState` 已贴到 16 KiB 守卫（余 72 B），而审计日志是其中
/// 最大的一块（170 条 × 24 B = 4080 B）。移到静态 arena 后，结构体降到约 **12.2 KiB**，
/// 且容量/段数都不再占结构体空间——后续切片可自由扩容。
///
/// 段由 `AUDIT_CURSOR` 原子分配，故 host 单测并行构造的多个 state **各有独立区段**，互不干扰。
// `count` is the sole initialization boundary, so unused slots need no Option.
// This all-zero valid variant also lets the linker place storage in BSS rather
// than embedding megabytes of nonzero None discriminants in the boot image.
static AUDIT_ARENA: StaticCell<[AuditEvent; MAX_AUDIT_EVENTS * AUDIT_REGIONS]> = StaticCell::new(
    [AuditEvent::MessageSent {
        message_id: 0,
        sender: 0,
        receiver: 0,
    }; MAX_AUDIT_EVENTS * AUDIT_REGIONS],
);

/// DG-3：每实例、每审计域的追加条数，与 [`AUDIT_ARENA`] 按同区段索引。
///
/// 放在外置静态区而非 `AuditLog` 内，避免撑大 `BootstrapState` 的尺寸断言。
/// 域 id 是 Task id（`< MAX_TASKS`）；内核域 `KERNEL_ACTOR` 不受域预算限制。
static AUDIT_DOMAIN_ARENA: StaticCell<[u16; MAX_TASKS * AUDIT_REGIONS]> =
    StaticCell::new([0; MAX_TASKS * AUDIT_REGIONS]);

// Test overrides are local to the host test thread; one capacity test must
// not change another test's production admission domain.
#[cfg(test)]
std::thread_local! {
    static TEST_AUDIT_DOMAIN: core::cell::Cell<Option<u32>> = const { core::cell::Cell::new(None) };
}

/// 串行化修改域覆盖的测试，避免并行 host 测试互相影响。
#[cfg(test)]
static AUDIT_DOMAIN_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn audit_domain_test_lock() -> std::sync::MutexGuard<'static, ()> {
    AUDIT_DOMAIN_TEST_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
fn test_audit_domain() -> Option<u32> {
    TEST_AUDIT_DOMAIN.get()
}

#[cfg(test)]
pub(crate) fn set_test_audit_domain(domain: Option<u32>) {
    TEST_AUDIT_DOMAIN.set(domain);
}

/// 测试守卫：在作用域内把审计域固定为内核域 0（只受全局 fail-stop 上限），
/// 用于验证“精确全局容量”或超出单域预算的既有工作负载。
#[cfg(test)]
pub(crate) struct KernelAuditDomain;

#[cfg(test)]
impl KernelAuditDomain {
    pub(crate) fn enter() -> Self {
        set_test_audit_domain(Some(KERNEL_ACTOR));
        Self
    }
}

#[cfg(test)]
impl Drop for KernelAuditDomain {
    fn drop(&mut self) {
        set_test_audit_domain(None);
    }
}
static AUDIT_CURSOR: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

impl AuditLog {
    /// SPEC-074：在 arena 里为本实例领一段并返回句柄。
    ///
    /// 段耗尽即确定性 panic（不静默复用他人区段）——单测里段数足够，内核只用 1 段。
    fn claim() -> Self {
        use core::sync::atomic::Ordering;
        let base = AUDIT_CURSOR.fetch_add(MAX_AUDIT_EVENTS, Ordering::Relaxed);
        assert!(
            base + MAX_AUDIT_EVENTS <= MAX_AUDIT_EVENTS * AUDIT_REGIONS,
            "audit arena exhausted: 提高 AUDIT_REGIONS（它不占 BootstrapState 空间）"
        );
        Self {
            base,
            count: 0,
            reserved: 0,
        }
    }

    /// 本实例的域计数槽下标。`base` 总是 [`MAX_AUDIT_EVENTS`] 的整数倍。
    fn domain_index(&self, domain: u32) -> usize {
        (self.base / MAX_AUDIT_EVENTS) * MAX_TASKS + domain as usize
    }

    fn domain_used(&self, domain: u32) -> usize {
        let index = self.domain_index(domain);
        AUDIT_DOMAIN_ARENA.with(|arena| usize::from(arena[index]))
    }

    fn can_append(&self, count: usize) -> bool {
        self.count
            .saturating_add(count)
            .saturating_add(self.reserved)
            <= MAX_AUDIT_EVENTS
    }

    /// DG-3：该域可用的全局上限。内核域可用全部；用户域让出内核保留。
    fn domain_cap(domain: u32) -> usize {
        if domain == KERNEL_ACTOR {
            MAX_AUDIT_EVENTS
        } else {
            MAX_AUDIT_EVENTS - AUDIT_KERNEL_RESERVE
        }
    }

    /// DG-3：域预算与全局保留的组合准入。用户域同时受每域上限与全局
    /// `MAX - 内核保留` 约束；域 `KERNEL_ACTOR` 只受全局上限（fail-stop）。
    fn can_append_for(&self, domain: u32, count: usize) -> bool {
        debug_assert!((domain as usize) < MAX_TASKS, "audit domain out of range");
        if domain != KERNEL_ACTOR
            && self.domain_used(domain).saturating_add(count) > AUDIT_DOMAIN_LIMIT
        {
            return false;
        }
        self.count
            .saturating_add(count)
            .saturating_add(self.reserved)
            <= Self::domain_cap(domain)
    }

    /// DG-3：追加并计入域用量。域预算由调用方经 [`Self::can_append_for`] 预检；
    /// 这里的断言只守全局硬上限（与 [`Self::append`] 相同）。
    fn append_for(&mut self, domain: u32, event: AuditEvent) {
        debug_assert!((domain as usize) < MAX_TASKS, "audit domain out of range");
        self.append(event);
        let index = self.domain_index(domain);
        AUDIT_DOMAIN_ARENA.with_mut(|arena| {
            arena[index] = arena[index].saturating_add(1);
        });
    }

    fn reserve(&mut self, count: usize) -> bool {
        if !self.can_append(count) {
            return false;
        }
        self.reserved += count;
        true
    }
    fn release_reservation(&mut self, count: usize) {
        self.reserved = self
            .reserved
            .checked_sub(count)
            .expect("audit reservation belongs to this transaction");
    }

    fn append(&mut self, event: AuditEvent) {
        // 所有可失败路径都应在修改状态前用 `can_append` 预检。若仍然越界，宁可确定性 panic
        // 也不能写出本实例的 arena 区段（会覆盖相邻实例/越界）。
        assert!(
            self.can_append(1),
            "audit append without capacity precheck: count={} cap={MAX_AUDIT_EVENTS}",
            self.count
        );
        let index = self.base + self.count;
        AUDIT_ARENA.with_mut(|arena| arena[index] = event);
        self.count += 1;
    }

    /// 第 `index` 条的**副本**（存储不在结构体内，故不暴露内部引用）。
    fn entry(&self, index: usize) -> Option<AuditEvent> {
        if index >= self.count {
            return None;
        }
        AUDIT_ARENA.with(|arena| Some(arena[self.base + index]))
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.count
    }

    /// 是否存在满足谓词的条目（同样避免借出 arena 内部引用）。
    #[cfg(test)]
    fn any(&self, mut pred: impl FnMut(&AuditEvent) -> bool) -> bool {
        for index in 0..self.count {
            if self.entry(index).is_some_and(|event| pred(&event)) {
                return true;
            }
        }
        false
    }

    /// 按序遍历已追加条目（值拷贝，避免借出 arena 内部）。
    fn for_each(&self, mut visit: impl FnMut(&AuditEvent)) {
        for index in 0..self.count {
            if let Some(event) = self.entry(index) {
                visit(&event);
            }
        }
    }
}

/// §13.2：父 Cap 可在派生后丢弃并复用槽位，链长由追加式历史容量约束。
pub const MAX_TRACE_CHAIN: usize = MAX_CAPABILITY_HISTORY + 1;

/// §13.2：一条 Capability 的不可变祖先链与相关事件摘要（`audit(cap)` 的返回值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditTrace {
    pub chain: [Handle; MAX_TRACE_CHAIN],
    pub chain_len: usize,
    pub minted: u32,
    pub derived: u32,
    pub moves: u32,
    pub created: u32,
    pub destroyed: u32,
    pub target_live: bool,
    /// 单节点实现不表示跨节点代理根（`origin = None` 恒真）。
    pub origin_none: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditError {
    InvalidCaller,
    InvalidCap,
    NotHeld,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Ready,
    /// An image exists but its explicit publication has not committed.
    Prepared,
    Running,
    BlockedRecv,
    /// COSIR §5.2/§21.2：阻塞在 `wait_objects`（等待一个或多个 WaitObject）。
    BlockedWait,
    /// §5.2/§12.5：硬件执行异常使 Task 进入的常规状态。不可由调度隐式恢复。
    Faulted,
    Dead,
}

/// §5.2：Faulted Task 关联的未决异常（`status == Faulted ⇔ pending_exc != None`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingExc {
    pub source_id: u32,
    pub kind: ExcKind,
}

/// §5.2 的 Task 种类（本细化层只创建 CPU Task；其余种类在对应机制落地时扩展）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Cpu,
}

/// 单节点细化层：所有 Task 的 `node` 都是本节点。
pub const LOCAL_NODE: u32 = 0;

/// COSIR §5.2：`wait_objects` 的单个等待条目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitEntry {
    pub object: u32,
    pub observed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitClock {
    Abstract,
    Tick100,
    MonoNs,
}

/// COSIR §5.2：`BlockedWait` 时保存的等待请求（最多两个对象，覆盖 Any/All 最小集合）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitRequest {
    pub entries: [WaitEntry; 2],
    pub count: usize,
    pub mode: u64,
    pub deadline: Option<Instant>,
    /// Never compare deadlines from different domains.
    pub clock: WaitClock,
    /// Private kernel completions defer upcalls until their controlled terminal step.
    pub alertable: bool,
}

/// COSIR §5.6：等待结果编码（0=满足、1=超时、2=目标死亡）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitResultCode {
    Satisfied,
    TimedOut,
    TargetDead,
    ClockUnavailable,
}

impl WaitResultCode {
    pub const fn code(self) -> u64 {
        match self {
            Self::Satisfied => 0,
            Self::TimedOut => 1,
            Self::TargetDead => 2,
            Self::ClockUnavailable => crate::syscall::encode_errno(crate::syscall::Errno::Again),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskRecord {
    pub id: u32,
    pub generation: u32,
    pub status: TaskStatus,
    /// Distinguishes managed initial launch from a ticket-controlled fork.
    pub launch_held: bool,
    /// §5.2/§14 步骤 4：创建者（`KERNEL_ACTOR` = 0）。
    pub creator: u32,
    /// §5.2/§14 步骤 4：Task 种类。
    pub kind: TaskKind,
    /// DG-7-1c-d：执行体来自不可变 boot 服务映像（`USER_SEGMENT_ID_FIRST`）时，
    /// 允许铸设备窗口（I/O/MMIO/IRQ）。fork/exec 不继承。
    pub device_authority: bool,
    /// §5.2/§14 步骤 4：所属节点。
    pub node: u32,
    /// §5.2/§14 步骤 7：Task 的结构性根 Namespace Capability（[`Handle::ZERO`] 表示无）。
    pub root_ns_cap: Handle,
    /// The self capability installed in this Task's creation context. Only this
    /// token is rebound on fork; other explicit Task capabilities keep targets.
    pub self_cap: Handle,
    /// §5.2：Task 入口虚拟地址（`memseg_unmap` 的 `entry` 页保护）。
    pub entry: u64,
    /// §5.2/W9：仅 `status == Faulted` 时非空（双向不变量由 `check_faulted_invariant` 钉住）。
    pub pending_exc: Option<PendingExc>,
    /// M15b：所属 Process（线程模型；单线程 Task 也各有 Process）。
    pub process: Option<u32>,
    /// M16b-3：clone 的 `child_tid`（线程退出前清零并 futex 唤醒）。
    pub clear_child_tid: u64,
    /// M17b：wait4 等待的子 Process（None = 未等待）。
    pub waiting_process: Option<u32>,
    /// M17b：wait4 的 status 输出指针。
    pub wait_status_ptr: u64,
    /// COSIR §5.2：仅 `BlockedWait` 时非空。
    pub wait_request: Option<WaitRequest>,
    /// COSIR §5.6：唤醒后待领取的结果（`schedule` 消费）。
    pub pending_wait_result: Option<WaitResultCode>,
    pending: Option<IpcMessage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskError {
    NoSuchTask,
    DuplicateTask,
    CapacityExceeded,
    AlreadyRunning,
    NotRunning,
    NotReady,
    CannotDestroyInit,
    CannotDestroyRunning,
    HasLiveThreads,
    AuditFull,
    /// SPEC-072：§8.2 内核回收路径的前置不成立——目标不是「不可恢复的 Faulted」。
    NotUnrecoverable,
}

/// S2-D4：`task_create` 的失败原因（§8.1 的错误名）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskCreateError {
    /// cap 槽位从未分配 / 目标对象已销毁。
    NoSuchCapability,
    /// cap 不在调用者手中。
    NotHolder,
    /// `code_pages = 0` 或 `code_offset + code_pages` 超出 Segment 帧数（`InvalidCodeRange`）。
    InvalidCodeRange,
    /// 入口不在 `[load_base, load_base + code_pages*4 KiB)`（`InvalidEntry`）。
    InvalidEntry,
    /// `parent_ns_cap` 不是 Namespace 或已失效（`InvalidNamespace`）。
    InvalidNamespace,
    /// 缺 `SegMapR`/`SegMapX`/`NsResolve`/`Derive` 等前置权限（`MissingRight`）。
    MissingRight,
    /// `root_rights ⊄ parent_ns_cap.rights`（`RightsExceeded`）或 `root_rights` 缺 `NsResolve`。
    RightsExceeded,
    /// `initial_caps` 有一条不可用（`InvalidInitialCap`）。
    InvalidInitialCap,
    /// `initial_caps` 有重复（`DuplicateCap`）。
    DuplicateCap,
    /// `initial_caps` 含活动 Task 的结构性根 Namespace Capability。
    StructuralCap,
    /// 任务表 / cap 槽位已满。
    CapacityExceeded,
    /// 页帧不足。
    NoMemory,
    AuditFull,
}

/// DG-5-4b-3c：组操作的失败原因（模型错误、能力校验、预检与成员终止分开报告）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupOpError {
    Group(GroupError),
    Auth(AuthError),
    /// 成员无效（自身、已死、Prepared 或非 Task Capability）。
    InvalidMember,
    /// 原子预检失败：任一成员不可终止时整体拒绝，不终止任何成员。
    Preflight,
    AuditFull,
    CapacityExceeded,
    /// 预检通过后单成员终止失败；组已置为失败状态，保留成员供清点。
    Task(TaskError),
}

/// DG-5-4b-3c：`group_destroy` 的成员终止回执（供 syscall 清调度槽）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupDestroyed {
    pub members: [u32; MAX_GROUP_MEMBERS],
    pub count: usize,
}

impl GroupDestroyed {
    pub const EMPTY: Self = Self {
        members: [0; MAX_GROUP_MEMBERS],
        count: 0,
    };

    fn push(&mut self, task: u32) {
        if self.count < MAX_GROUP_MEMBERS {
            self.members[self.count] = task;
            self.count += 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.members[..self.count].iter().copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedFork {
    parent: u32,
    ticket: Handle,
    audit_budget: usize,
    root: u64,
}
#[cfg(not(test))]
const PREPARED_FORK_REGIONS: usize = 1;
#[cfg(test)]
const PREPARED_FORK_REGIONS: usize = 512;
static PREPARED_FORKS: crate::arena::Arena<PreparedFork, MAX_TASKS, PREPARED_FORK_REGIONS> =
    crate::arena::Arena::new();

// Even hostile queued messages cannot consume the cancellation budget.
const FORK_ABORT_AUDIT_BUDGET: usize = MAX_CAPABILITY_SLOTS
    + 3 * MAX_MESSAGES
    + 2 * MAX_TIMERS
    + MAX_EXC_SOURCES
    + 2 * MAX_SEGMENT_OBJECTS
    + 4;

/// S2-D4：`task_create` 的请求块（用户内存布局见 `syscall.rs`；细化层字段 `stack_top` 在内）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskCreateRequest {
    pub code_seg_cap: Handle,
    pub code_offset: u64,
    pub code_pages: u64,
    pub load_base: u64,
    pub entry: u64,
    /// 细化层字段：新 Task 的初始 `rsp`（抽象模型 §5.2 的 Task 无 SP）。
    pub stack_top: u64,
    pub parent_ns_cap: Handle,
    pub root_rights: Rights,
    pub initial_caps: [Handle; MAX_TASK_INITIAL_CAPS],
    /// SPEC-101：细化层字段——服务管理器在创建时**运行期指派**给新 Task 的服务名（0 = 不指派）。
    /// 抽象模型 §5.2 的 Task 无此字段；细化层把它按值写入新任务初始帧 `rcx`（第 4 个入口参数），
    /// 使端点的身份是运行期数据而非编译进二进制的常量。
    pub name: u64,
}

/// §8.1 的 `initial_caps` 在本细化层固定为至多 2 条（与消息携带 cap 同容量）。
pub const MAX_TASK_INITIAL_CAPS: usize = 2;

/// §8.1 步骤 3：新 Task 的根管理 Capability 权限，恰为 `{Derive, TaskSend, TaskManageVSpace, TaskDestroy}`。
pub const MANAGER_TASK_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::TaskSend,
    Right::TaskManageVSpace,
    Right::TaskDestroy,
]);

/// S2-D4：`task_create` 成功后的产物（`root_phys` 供 syscall 层登记调度器）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskCreateOutcome {
    pub manager_cap: Handle,
    pub self_cap: Handle,
    pub root_ns_cap: Handle,
    pub task_id: u32,
    pub root_phys: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskTable {
    next_generation: u64,
    pub entries: [Option<TaskRecord>; MAX_TASKS],
    pub count: usize,
    /// M15b-2b：已销毁 Task 的墓碑（记录已回收，`task_status` 仍报 Dead）。
    pub dead: u32,
}

impl TaskTable {
    const fn with_init() -> Self {
        let mut entries = [None; MAX_TASKS];
        entries[0] = Some(TaskRecord {
            id: INIT_TASK_ID,
            generation: 1,
            // §14 步骤 8：init 初始状态必须为 Ready，首次调度时迁 Running。
            status: TaskStatus::Ready,
            launch_held: false,
            // §14 步骤 4：init 由 KernelActor 创建，CPU Task，本节点。
            creator: KERNEL_ACTOR,
            kind: TaskKind::Cpu,
            device_authority: true,
            node: LOCAL_NODE,
            root_ns_cap: NAMESPACE_CAP_HANDLE,
            self_cap: TASK_CAP_HANDLE,
            entry: 0,
            pending_exc: None,
            process: None,
            clear_child_tid: 0,
            waiting_process: None,
            wait_status_ptr: 0,
            wait_request: None,
            pending_wait_result: None,
            pending: None,
        });
        Self {
            entries,
            next_generation: 2,
            count: 1,
            dead: 0,
        }
    }

    fn find(&self, task_id: u32) -> Option<&TaskRecord> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|task| task.id == task_id)
    }

    fn find_mut(&mut self, task_id: u32) -> Option<&mut TaskRecord> {
        self.entries[..self.count]
            .iter_mut()
            .flatten()
            .find(|task| task.id == task_id)
    }

    /// 最低 id 的 Dead 记录（线程创建惰性回收用）。
    pub fn find_dead_id(&self) -> Option<u32> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .filter(|task| task.status == TaskStatus::Dead)
            .map(|task| task.id)
            .min()
    }

    pub fn is_dead(&self, task_id: u32) -> bool {
        task_id < 32 && self.dead & (1u32 << task_id) != 0
    }

    /// M15b-2b：销毁后的墓碑状态（记录可能已回收）。
    pub fn status_of(&self, task_id: u32) -> Option<TaskStatus> {
        self.find(task_id)
            .map(|task| task.status)
            .or_else(|| self.is_dead(task_id).then_some(TaskStatus::Dead))
    }

    pub fn create(&mut self, task_id: u32) -> Result<(), TaskError> {
        self.create_with_entry(task_id, 0)
    }

    /// S2-D4：按 §8.1 步骤 1 建 Task 记录并写入入口 VA（`memseg_unmap` 的入口页保护依据）。
    pub fn create_with_entry(&mut self, task_id: u32, entry: u64) -> Result<(), TaskError> {
        if self.find(task_id).is_some() {
            return Err(TaskError::DuplicateTask);
        }
        if self.count == MAX_TASKS {
            return Err(TaskError::CapacityExceeded);
        }
        let generation =
            u32::try_from(self.next_generation).map_err(|_| TaskError::CapacityExceeded)?;
        if task_id < 32 {
            self.dead &= !(1u32 << task_id);
        }
        self.next_generation += 1;
        self.entries[self.count] = Some(TaskRecord {
            id: task_id,
            generation,
            status: TaskStatus::Ready,
            launch_held: false,
            // 平台/KernelActor 内部创建的 Task；`task_create` 会随后覆写为调用者。
            creator: KERNEL_ACTOR,
            kind: TaskKind::Cpu,
            device_authority: false,
            node: LOCAL_NODE,
            // 非 init 任务由创建者显式设置结构根；本切片不创建此类任务的结构根。
            root_ns_cap: Handle::ZERO,
            self_cap: Handle::ZERO,
            entry,
            pending_exc: None,
            process: None,
            clear_child_tid: 0,
            waiting_process: None,
            wait_status_ptr: 0,
            wait_request: None,
            pending_wait_result: None,
            pending: None,
        });
        self.count += 1;
        Ok(())
    }

    /// S2-D4：`task_create` 选定的新 id——最小空闲的 id（`≥ 2`，init 与已有任务之外）。
    pub fn next_free_id(&self) -> Option<u32> {
        let mut task_id = INIT_TASK_ID + 1;
        while (task_id as usize) < MAX_TASKS {
            if self.find(task_id).is_none() {
                return Some(task_id);
            }
            task_id += 1;
        }
        None
    }

    /// 回滚时恢复被回收的 Dead 记录（仅 `task_create` 死槽复用失败路径使用）。
    pub fn restore(&mut self, record: TaskRecord) -> bool {
        if self.count >= MAX_TASKS || self.find(record.id).is_some() {
            return false;
        }
        self.entries[self.count] = Some(record);
        self.count += 1;
        if record.id < 32 {
            self.dead |= 1u32 << record.id;
        }
        true
    }

    /// S2-D4：移除 Task 记录（仅供 `task_create` 的回滚路径；正常销毁走 `finish_destroy` 保留
    /// `Dead` 记录，使 id 不复用）。
    pub fn remove(&mut self, task_id: u32) -> bool {
        let Some(index) = self.entries[..self.count]
            .iter()
            .position(|entry| entry.is_some_and(|task| task.id == task_id))
        else {
            return false;
        };
        for shift in index..self.count - 1 {
            self.entries[shift] = self.entries[shift + 1];
        }
        self.entries[self.count - 1] = None;
        self.count -= 1;
        true
    }

    /// S2-D4：写入结构根 Capability（§8.1 步骤 6）。
    pub fn set_root_ns_cap(&mut self, task_id: u32, cap: Handle) -> Result<(), TaskError> {
        self.find_mut(task_id)
            .ok_or(TaskError::NoSuchTask)
            .map(|task| task.root_ns_cap = cap)
    }

    /// 目标 Task 是否存活（非 `Dead`）。S2-D4：授权与目标存活的判定入口。
    pub fn is_live(&self, task_id: u32) -> bool {
        self.find(task_id)
            .is_some_and(|task| task.status != TaskStatus::Dead)
    }

    pub fn schedule(&mut self, task_id: u32) -> Result<(), TaskError> {
        // P5-3b-3：单核镜像保持「全系统至多一个 Running」；每 CPU 分区镜像改为
        // 「同一任务不得重复 Running」，跨 CPU 的同时运行由 `sched` 的 owner 与
        // 单运行者守卫约束（每个 Task 仍只在一个 CPU 上执行）。
        #[cfg(not(feature = "percpu-sched"))]
        if self.entries[..self.count]
            .iter()
            .flatten()
            .any(|task| task.status == TaskStatus::Running)
        {
            return Err(TaskError::AlreadyRunning);
        }
        let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
        #[cfg(feature = "percpu-sched")]
        if task.status == TaskStatus::Running {
            return Err(TaskError::AlreadyRunning);
        }
        if task.status != TaskStatus::Ready {
            return Err(TaskError::NotReady);
        }
        task.status = TaskStatus::Running;
        // §8.4 步骤 3：`schedule` 进 Running 时消费并清空 `kernel_resume_frame`（细化层持有）。
        crate::sched::clear_kernel_resume_frame(task_id);
        Ok(())
    }

    pub fn yield_task(&mut self, task_id: u32) -> Result<(), TaskError> {
        let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
        if task.status != TaskStatus::Running {
            return Err(TaskError::NotRunning);
        }
        task.status = TaskStatus::Ready;
        Ok(())
    }

    /// §12.5 成功动作 3：把**正在运行**的 `task_id` 置为 `Faulted` 并写入唯一 `pending_exc`。
    ///
    /// 前置 4：`faulting_task` 必须是 Running（否则返回 [`TaskError::NotRunning`]，状态不变）。
    pub fn fault(&mut self, task_id: u32, source_id: u32, kind: ExcKind) -> Result<(), TaskError> {
        let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
        if task.status != TaskStatus::Running {
            return Err(TaskError::NotRunning);
        }
        task.status = TaskStatus::Faulted;
        task.pending_exc = Some(PendingExc { source_id, kind });
        Ok(())
    }

    /// §12.10 成功动作 2/5：清除 `pending_exc` 并把目标从 `Faulted` 置为 `Ready`。
    fn resume_faulted(&mut self, task_id: u32) -> Result<(), TaskError> {
        let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
        task.pending_exc = None;
        task.status = TaskStatus::Ready;
        Ok(())
    }

    /// §5.2/W9：`status == Faulted ⇔ pending_exc != None`（双向），且非 Faulted 者必为 `None`。
    pub fn check_faulted_invariant(&self) -> Result<(), TaskError> {
        for task in self.entries[..self.count].iter().flatten() {
            if (task.status == TaskStatus::Faulted) != task.pending_exc.is_some() {
                return Err(TaskError::NotRunning);
            }
        }
        Ok(())
    }

    fn prepare_destroy(&self, task_id: u32) -> Result<(), TaskError> {
        if task_id == INIT_TASK_ID {
            return Err(TaskError::CannotDestroyInit);
        }
        let task = self.find(task_id).ok_or(TaskError::NoSuchTask)?;
        if task.status == TaskStatus::Running
            && !(cfg!(feature = "percpu-sched") && crate::sched::is_terminating(task_id))
        {
            return Err(TaskError::CannotDestroyRunning);
        }
        Ok(())
    }

    fn finish_destroy(&mut self, task_id: u32) -> Result<(), TaskError> {
        {
            let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
            task.status = TaskStatus::Dead;
            task.wait_request = None;
            task.pending_wait_result = None;
            // §8.2 步骤 6：清空目标的 `pending_exc` 与 `kernel_resume_frame`（覆盖 Faulted 与已恢复者）。
            task.pending_exc = None;
        }
        crate::sched::clear_kernel_resume_frame(task_id);
        Ok(())
    }

    fn block_recv(&mut self, task_id: u32) -> Result<(), TaskError> {
        let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
        if task.status == TaskStatus::Running || task.status == TaskStatus::Ready {
            task.status = TaskStatus::BlockedRecv;
            return Ok(());
        }
        Err(TaskError::NotRunning)
    }

    fn wake_recv(&mut self, task_id: u32) -> Result<(), TaskError> {
        let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
        if task.status == TaskStatus::BlockedRecv {
            task.status = TaskStatus::Ready;
        }
        Ok(())
    }

    fn is_blocked_recv(&self, task_id: u32) -> bool {
        self.find(task_id)
            .is_some_and(|task| task.status == TaskStatus::BlockedRecv)
    }

    fn set_pending(&mut self, task_id: u32, message: IpcMessage) -> Result<(), TaskError> {
        let task = self.find_mut(task_id).ok_or(TaskError::NoSuchTask)?;
        task.pending = Some(message);
        if task.status == TaskStatus::BlockedRecv {
            task.status = TaskStatus::Ready;
        }
        Ok(())
    }

    fn take_pending(&mut self, task_id: u32) -> Option<IpcMessage> {
        self.find_mut(task_id).and_then(|task| task.pending.take())
    }
}

/// IPC 队列容量（跨全部任务共享的 pending 消息槽）。
///
/// SPEC-106：`init` 进入 ring3 后**连续不让出**地发 12 条建端点移交消息（6 条无 cap 唤醒 +
/// 6 条带 cap 的「代码段 + 栈段」），8 槽会在收件人尚未被调度时丢尾（父 Namespace 恰在其列，
/// 使服务表里五条全部建不出来）。提到 **32** 留足余量。
const MAX_MESSAGES: usize = 32;
pub const MAX_MESSAGE_CAPABILITIES: usize = 2;

/// STAB-4e：单个能力空间的排队 IPC 消息上限。
///
/// 单位是「一条排队中的 IPC 消息占用全局队列的一个槽位」，归属取**发送方**能力空间
/// （入队时快照）。全局槽位总数 [`MAX_MESSAGES`] 不变，仍是真正全局故障的界限；
/// 本限额只保证**单域耗尽不拖垮其它域**。
///
/// 取值 **16**：SPEC-106 记载 `init` 进入 ring3 后**连续不让出**地发 12 条建端点移交
/// 消息（6 条无 cap 唤醒 + 6 条带 cap），且历史上 8 槽曾因此丢尾——父 Namespace 恰在其列，
/// 使服务表里五条端点全部建不出来。故下限必须高于 12，取 16 留出余量。
/// 上限取全局槽位的一半：单域最多占用一半槽位，其余域始终保有另一半的余量。
pub const MAX_QUEUED_MESSAGES_PER_SPACE: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcMessage {
    pub id: u32,
    pub sender: u32,
    pub sender_generation: u32,
    pub receiver: u32,
    pub payload: u64,
    pub capabilities: [Handle; MAX_MESSAGE_CAPABILITIES],
    /// STAB-4e：由 `usize` 收窄为 `u32`，使本结构体在新增 `sender_space` 后尺寸不变。
    ///
    /// `BootstrapState` 恰好顶在 13 KiB 守卫上限（`IpcQueue` 内联 32 份本结构体），
    /// 故归属快照必须零成本落位：上界为 `MAX_MESSAGE_CAPABILITIES`（2）的计数用 `u32` 足够，
    /// 省下的 4 字节正好容纳 `sender_space`。
    pub capability_count: u32,
    /// STAB-4e：入队时快照的发送方能力空间（`space_of(sender)`）。
    ///
    /// 归属在**入队时**固定：发送方之后被销毁或换域，不改变已排队消息的归属。
    /// 内核 actor 发送的事件归内核域 `0`，不占用任何用户域的额度。
    pub sender_space: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcError {
    NoSuchTask,
    NotAuthorized,
    TooManyCapabilities,
    InvalidCapability,
    CapabilityHolderMismatch,
    /// §9.1 前置 6：待传 Capability 是活动 Task 的结构性根 Namespace Capability。
    StructuralCap,
    AuditFull,
    QueueFull,
    QueueEmpty,
    /// STAB-2/N1：进入阻塞前已有可投递信号；不睡觉，按 `EINTR` 返回。
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcQueue {
    pub entries: [Option<IpcMessage>; MAX_MESSAGES],
    pub count: usize,
    peak_count: usize,
    next_id: u64,
}

impl IpcQueue {
    const fn empty() -> Self {
        Self {
            entries: [None; MAX_MESSAGES],
            count: 0,
            peak_count: 0,
            next_id: 1,
        }
    }

    fn allocate_id(&mut self) -> u32 {
        let id = u32::try_from(self.next_id).expect("preflighted message ID");
        self.next_id += 1;
        id
    }

    fn can_allocate_ids(&self, count: usize) -> bool {
        self.next_id
            .checked_add(count as u64)
            .is_some_and(|next| next <= u64::from(u32::MAX) + 1)
    }

    fn send(&mut self, message: IpcMessage) -> Result<(), IpcError> {
        if self.count == MAX_MESSAGES {
            return Err(IpcError::QueueFull);
        }
        self.entries[self.count] = Some(message);
        self.count += 1;
        self.peak_count = self.peak_count.max(self.count);
        Ok(())
    }

    /// Preflight view of the next queued message for `receiver` without dequeuing it.
    fn peek(&self, receiver: u32) -> Option<IpcMessage> {
        if self.count == 0 {
            return None;
        }
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|message| message.receiver == receiver)
            .copied()
    }

    fn receive(&mut self, receiver: u32) -> Result<IpcMessage, IpcError> {
        if self.count == 0 {
            return Err(IpcError::QueueEmpty);
        }
        let index = self.entries[..self.count]
            .iter()
            .position(|entry| entry.is_some_and(|message| message.receiver == receiver))
            .ok_or(IpcError::QueueEmpty)?;
        let message = self.entries[index].take().ok_or(IpcError::QueueEmpty)?;
        for position in index..self.count - 1 {
            self.entries[position] = self.entries[position + 1];
        }
        self.entries[self.count - 1] = None;
        self.count -= 1;
        Ok(message)
    }

    fn remove_task(&mut self, task_id: u32) {
        let mut position = 0;
        while position < self.count {
            let remove = self.entries[position].is_some_and(|message| message.receiver == task_id);
            if remove {
                for shift in position..self.count - 1 {
                    self.entries[shift] = self.entries[shift + 1];
                }
                self.entries[self.count - 1] = None;
                self.count -= 1;
            } else {
                position += 1;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootstrapSnapshot {
    pub task_id: u32,
    pub image_cap: Handle,
    pub namespace_cap: Handle,
    pub task_cap: Handle,
    pub image_base: u64,
    pub image_len: u64,
    pub image_frames: u64,
    pub free_frames: u64,
}

// Initial rights are immutable constants, not independent snapshot state. Keep
// them computed so widening Rights does not enlarge the bounded bootstrap stack.
impl BootstrapSnapshot {
    pub const fn image_rights(self) -> Rights {
        IMAGE_RIGHTS
    }
    pub const fn namespace_rights(self) -> Rights {
        NAMESPACE_RIGHTS
    }
    pub const fn task_rights(self) -> Rights {
        TASK_RIGHTS
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialObject {
    ImageSegment,
    Namespace,
    InitTask,
}

impl InitialObject {
    /// 初始对象在 `ObjectRef` 中的引用。
    pub const fn target(self) -> ObjectRef {
        match self {
            InitialObject::ImageSegment => ObjectRef::Segment(IMAGE_SEGMENT_ID),
            InitialObject::Namespace => ObjectRef::Namespace(INIT_NAMESPACE_ID),
            InitialObject::InitTask => ObjectRef::Task(INIT_TASK_ID),
        }
    }

    /// §4.1 类型匹配用的对象类型。
    pub const fn kind(self) -> ObjectKind {
        self.target().kind()
    }
}

/// Capability 目标对象的类型化引用（§4.1 的 `ObjectRef` 子集）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRef {
    Segment(u32),
    Task(u32),
    Namespace(u32),
    ExcSource(u32),
    /// SPEC-082 / §5.5：定时器对象。
    Timer(u32),
    /// SPEC-113 / §15.2：设备对象。`kind` 随引用携带，供 W2 类型检查（§15.2）。
    Device(u32, DeviceKind),
    /// M15 / COSIR §5.6：通用等待对象。
    WaitObject(u32),
    /// S6-M1（M1b）：门控对象。
    Gate(u32),
    /// S6-M1（M1b）：被拦下的单个请求；终结后句柄全部失效。
    GateRequest(u32),
    /// DG-5-4b-3c：受管服务组；销毁后旧 id/旧能力不命中新组。
    Group(u32),
}

impl ObjectRef {
    pub const fn kind(self) -> ObjectKind {
        match self {
            ObjectRef::Segment(_) => ObjectKind::Segment,
            ObjectRef::Task(_) => ObjectKind::Task,
            ObjectRef::Namespace(_) => ObjectKind::Namespace,
            ObjectRef::ExcSource(_) => ObjectKind::ExcSource,
            ObjectRef::Timer(_) => ObjectKind::Timer,
            ObjectRef::Device(_, kind) => ObjectKind::Device(kind),
            ObjectRef::WaitObject(_) => ObjectKind::WaitObject,
            ObjectRef::Gate(_) => ObjectKind::Gate,
            ObjectRef::GateRequest(_) => ObjectKind::GateRequest,
            ObjectRef::Group(_) => ObjectKind::Group,
        }
    }

    /// 目标对象的 id。各类型的 id 空间**独立**（如 image `Segment(1)` 与 init
    /// `Namespace(1)` 同为 1），故按目标过滤审计事件时必须与 [`Self::kind`] 合用。
    pub const fn id(self) -> u32 {
        match self {
            Self::Segment(id)
            | Self::Task(id)
            | Self::Namespace(id)
            | Self::ExcSource(id)
            | Self::Timer(id)
            | Self::Device(id, _)
            | Self::WaitObject(id)
            | Self::Gate(id)
            | Self::GateRequest(id)
            | Self::Group(id) => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialCapability {
    pub handle: Handle,
    pub object: InitialObject,
    pub holder: u32,
    pub rights: Rights,
    /// §4.2：单调 `CapId`（初始三条根取 1..3；parent 序检查据此不受槽位复用影响）。
    pub cap_id: u32,
    /// §4.2/§13.1：创建事件序号。Bootstrap 根以 `Bootstrapped`（序号 0）为创建记录。
    pub created_at: u32,
}

impl InitialCapability {
    pub const fn rights_for(&self, right: Right) -> bool {
        self.rights.contains(right)
    }
}

/// Capability 位置（§4.3）。丢弃即位置条目消失，不再需要 `Dropped` 变体。
///
/// 切片 R：平台 bring-up 的 Segment 根 Capability 由**内核平台 actor**持有，而不是任何用户
/// Task——故位置模型为内核持有单列一类（[`CapabilityLocation::HeldByKernel`]），既不复用
/// `HeldByTask(KERNEL_ACTOR)` 假造一个不存在的 Task，也不需要弱化持有者存活校验。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityLocation {
    HeldByTask(u32),
    /// 内核平台 actor 持有（[`KERNEL_ACTOR`]）；不是 TaskTable 条目。
    HeldByKernel,
    InMessage(u32),
    /// SPEC-081 / §4.3：位于 Namespace `ns` 的某条路径上。
    ///
    /// 只编码 `ns` id——具体路径由 [`NsEntry`] 反查、并由 `Ns*` 审计事件显式记录（见设计文档
    /// §0.1 第 2 条：把 69 B 的 `Path` 塞进每条位置会无谓放大按槽直索引的位置表）。
    InNamespace(u32),
}

impl CapabilityLocation {
    /// 位置对应的持有者 id（`InMessage` 与 `InNamespace` 都没有 Task 持有者）。
    ///
    /// `InNamespace` 返回 `None` 是**有意**的：§4.5/§4.6 要求「移动只在规范列出的原子操作内
    /// 发生」，于是 `authorize`/`derive`/`drop` 的「必须由 caller 持有」前置对它自然给出
    /// `NotHeld`/`NotHolder`，不需要各处再加特例。
    pub const fn holder_id(self) -> Option<u32> {
        match self {
            CapabilityLocation::HeldByTask(task_id) => Some(task_id),
            CapabilityLocation::HeldByKernel => Some(KERNEL_ACTOR),
            CapabilityLocation::InMessage(_) => None,
            CapabilityLocation::InNamespace(_) => None,
        }
    }

    /// 位置所在的 Namespace（仅 [`CapabilityLocation::InNamespace`] 返回 `Some`）。
    pub const fn namespace_id(self) -> Option<u32> {
        match self {
            CapabilityLocation::InNamespace(ns) => Some(ns),
            _ => None,
        }
    }

    /// `holder` 是否就是该位置的持有者（`InMessage` 恒否）。
    pub const fn is_held_by(self, holder: u32) -> bool {
        match self.holder_id() {
            Some(id) => id == holder,
            None => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilityPosition {
    pub handle: Handle,
    pub location: CapabilityLocation,
}

/// 位置表：**按槽索引直索引**（`entries[slot]`），槽释放即条目消失。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilityPositionTable {
    pub entries: [Option<CapabilityPosition>; MAX_CAPABILITY_POSITIONS],
    /// 当前存在的条目数（初始根 + 存活派生）。
    pub count: usize,
}

/// 槽位状态（S2-X4 判定）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    /// 槽位空闲（从未分配，或已释放且未复用）。
    Free,
    /// 槽位已被复用：句柄的 generation 落后于当前槽位。
    Stale,
    /// 槽位处于活动状态且 generation 匹配。
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotEntry {
    /// 0 表示 generation 耗尽后的永久退役槽；从不返回为合法句柄。
    pub generation: u32,
    pub in_use: bool,
}

/// Capability 槽位与 generation 表（S2-D1 的分配权威）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilitySlotTable {
    pub entries: [SlotEntry; MAX_CAPABILITY_SLOTS],
    peak_live: usize,
}

impl CapabilitySlotTable {
    const fn empty() -> Self {
        Self {
            entries: [SlotEntry {
                generation: Handle::FIRST_GENERATION,
                in_use: false,
            }; MAX_CAPABILITY_SLOTS],
            peak_live: 0,
        }
    }

    /// 保留一个固定槽（初始根、预定义异常源、平台根），返回其当前 generation 的句柄。
    ///
    /// **不重置 generation**：槽位一旦被释放过，其 generation 已递增，重置回 1 会让旧句柄
    /// 复活（违反 S2-X4）。调用方须先以 [`Self::slot_free`] 确认槽可用。
    fn reserve(&mut self, slot: u32) -> Handle {
        assert!(self.slot_free(slot), "capability slot is unavailable");
        self.entries[slot as usize].in_use = true;
        self.peak_live = self.peak_live.max(self.live_count());
        cap_handle(slot, self.entries[slot as usize].generation)
    }

    /// 该槽位是否可被保留（合法索引、未被占用、未退役）。
    pub fn slot_free(&self, slot: u32) -> bool {
        slot != 0
            && (slot as usize) < MAX_CAPABILITY_SLOTS
            && !self.entries[slot as usize].in_use
            && self.entries[slot as usize].generation != 0
    }

    /// 分配最小空闲槽；槽位复用时不改变 generation（generation 只在释放时递增）。
    fn normal_free_count(&self) -> usize {
        (1..MAX_CAPABILITY_SLOTS as u32)
            .filter(|slot| {
                !(INTERNAL_TASK_ROOT_SLOT_BASE
                    ..INTERNAL_TASK_ROOT_SLOT_BASE + INTERNAL_TASK_ROOT_SLOT_COUNT)
                    .contains(slot)
                    && self.slot_free(*slot)
            })
            .count()
    }

    pub fn alloc(&mut self) -> Option<Handle> {
        let mut index = 1;
        while index < MAX_CAPABILITY_SLOTS {
            let slot = index as u32;
            if (INTERNAL_TASK_ROOT_SLOT_BASE
                ..INTERNAL_TASK_ROOT_SLOT_BASE + INTERNAL_TASK_ROOT_SLOT_COUNT)
                .contains(&slot)
            {
                index += 1;
                continue;
            }
            if self.slot_free(slot) {
                self.entries[index].in_use = true;
                self.peak_live = self.peak_live.max(self.live_count());
                return Handle::new(index as u32, self.entries[index].generation).ok();
            }
            index += 1;
        }
        None
    }

    /// 释放槽位：generation 递增；耗尽则置 0 永久退役，使旧句柄不可复活（S2-X4）。
    pub fn free(&mut self, handle: Handle) -> bool {
        let index = handle.index() as usize;
        if index == 0 || index >= MAX_CAPABILITY_SLOTS {
            return false;
        }
        if !self.entries[index].in_use || self.entries[index].generation != handle.generation() {
            return false;
        }
        let next = handle.next_generation().unwrap_or(0);
        self.entries[index] = SlotEntry {
            generation: next,
            in_use: false,
        };
        true
    }

    pub fn check(&self, handle: Handle) -> SlotState {
        let index = handle.index() as usize;
        if index == 0 || index >= MAX_CAPABILITY_SLOTS {
            return SlotState::Free;
        }
        let entry = self.entries[index];
        if !entry.in_use {
            return SlotState::Free;
        }
        if entry.generation != handle.generation() {
            return SlotState::Stale;
        }
        SlotState::Live
    }

    pub fn live_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.in_use).count()
    }
}

/// §4.2 的一条 `CapRecord`（初始 3 条根由 [`InitialCapability`] 表示，其余都在本表）。
///
/// `parent = None`：随对象创建铸造的根 Capability；`Some(p)`：由 `p` 派生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilityRecord {
    pub handle: Handle,
    /// §4.2：单调 `CapId`。句柄索引可被复用，故父子字面序用本字段而不是槽索引。
    pub cap_id: u32,
    pub parent: Option<Handle>,
    pub holder: u32,
    pub rights: Rights,
    /// 目标对象（派生时必须与父相同）。
    pub target: ObjectRef,
    pub target_generation: u32,
    /// §4.2/§13.1：对应铸造/派生事件的审计序号。
    pub created_at: u32,
}

/// §4.2：`caps` 追加式历史表中的一条不可变记录。
///
/// 活动 `CapRecord` 在位置消失后从 [`CapabilityRecordTable`] 删除（槽位可复用），但本表只追加、
/// 从不修改或删除，`cap_drop`/撤销不会移除历史条目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilityHistoryRecord {
    pub handle: Handle,
    pub cap_id: u32,
    pub parent: Option<Handle>,
    pub holder: u32,
    pub rights: Rights,
    pub target: ObjectRef,
    pub target_generation: u32,
    pub created_at: u32,
}

impl From<CapabilityRecord> for CapabilityHistoryRecord {
    fn from(record: CapabilityRecord) -> Self {
        Self {
            handle: record.handle,
            cap_id: record.cap_id,
            parent: record.parent,
            holder: record.holder,
            rights: record.rights,
            target: record.target,
            target_generation: record.target_generation,
            created_at: record.created_at,
        }
    }
}

/// General capability-history capacity. Gate delivery roots retain their
/// immutable records in GateDelivered instead; derived aliases still use this arena.
pub const MAX_CAPABILITY_HISTORY: usize = 1280;
#[cfg(not(test))]
const CAPABILITY_HISTORY_REGIONS: usize = 1;
#[cfg(test)]
const CAPABILITY_HISTORY_REGIONS: usize = 512;
static CAPABILITY_HISTORY_ARENA: crate::arena::Arena<
    CapabilityHistoryRecord,
    MAX_CAPABILITY_HISTORY,
    CAPABILITY_HISTORY_REGIONS,
> = crate::arena::Arena::new();

/// P5（7.1-R）：可信密封归档容量（活动历史 1280 的 2 倍）。归档为内核自有静态存储，
/// 满时压缩拒绝且不删除活动记录；不依赖 Store/VFS。
pub const MAX_SEALED_HISTORY: usize = MAX_CAPABILITY_HISTORY * 2;
#[cfg(not(test))]
const SEALED_HISTORY_REGIONS: usize = 1;
#[cfg(test)]
const SEALED_HISTORY_REGIONS: usize = 512;

/// P5：一条密封历史记录 + 滚动链摘要（FNV-1a 完整性自检，非密码学安全）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealedHistoryRecord {
    pub record: CapabilityHistoryRecord,
    pub chain_digest: u64,
}

static SEALED_HISTORY_ARENA: crate::arena::Arena<
    SealedHistoryRecord,
    MAX_SEALED_HISTORY,
    SEALED_HISTORY_REGIONS,
> = crate::arena::Arena::new();

/// P5：归档完整性/可用性错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryArchiveError {
    /// 归档容量不足：不压缩、不删除活动记录。
    ArchiveFull,
    /// 归档校验失败（字段或滚动摘要被改写）。
    Tampered,
    /// 归档条数/槽缺失（截断）。
    Truncated,
}

/// P5：一次压缩的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryCompaction {
    pub sealed: usize,
    pub remaining: usize,
}

const SEALED_HISTORY_SEED: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// 任务/域退出时仅当活动历史达到该水位才尝试自动密封（保留既有小规模路径逐字节行为）。
const HISTORY_COMPACT_WATERMARK: usize = MAX_CAPABILITY_HISTORY - MAX_CAPABILITY_HISTORY / 4;

fn fnv1a_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn fnv1a_u32(hash: u64, value: u32) -> u64 {
    fnv1a_bytes(hash, &value.to_le_bytes())
}

fn fnv1a_u64(hash: u64, value: u64) -> u64 {
    fnv1a_bytes(hash, &value.to_le_bytes())
}

fn hash_handle(hash: u64, handle: Handle) -> u64 {
    fnv1a_u64(
        fnv1a_u32(hash, handle.index()),
        u64::from(handle.generation()),
    )
}

/// 对一条历史记录的全部字段（含完整 Handle 与 target 的 kind/id/设备种类）计算链摘要。
fn sealed_history_digest(previous: u64, record: &CapabilityHistoryRecord) -> u64 {
    let hash = hash_handle(previous, record.handle);
    let hash = fnv1a_u32(hash, record.cap_id);
    let hash = match record.parent {
        Some(parent) => hash_handle(fnv1a_bytes(hash, &[1]), parent),
        None => fnv1a_bytes(hash, &[0]),
    };
    let hash = fnv1a_u32(hash, record.holder);
    let hash = fnv1a_u64(hash, record.rights.bits());
    let target_tag = match record.target {
        ObjectRef::Segment(_) => 1u32,
        ObjectRef::Task(_) => 2,
        ObjectRef::Namespace(_) => 3,
        ObjectRef::ExcSource(_) => 4,
        ObjectRef::Timer(_) => 5,
        ObjectRef::Device(_, kind) => {
            6 + match kind {
                crate::rights::DeviceKind::MmioRegion => 0u32,
                crate::rights::DeviceKind::IoPortRange => 1,
                crate::rights::DeviceKind::DmaBuffer => 2,
                crate::rights::DeviceKind::InterruptLine => 3,
            }
        }
        ObjectRef::WaitObject(_) => 10,
        ObjectRef::Gate(_) => 11,
        ObjectRef::GateRequest(_) => 12,
        ObjectRef::Group(_) => 13,
    };
    let hash = fnv1a_u32(fnv1a_u32(hash, target_tag), record.target.id());
    let hash = fnv1a_u32(hash, record.target_generation);
    fnv1a_u32(hash, record.created_at)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeriveError {
    MalformedHandle,
    /// 槽位从未分配。
    NoSuchParent,
    /// 槽位已被复用（旧句柄）。
    StaleHandle,
    /// 父不在调用者手中。
    ParentNotHeld,
    /// 父目标对象已销毁。
    TargetDead,
    /// 父缺少 `Derive`。
    MissingDerive,
    /// `requested ⊄ parent.rights`。
    RightsEscalation,
    /// 请求权限与目标对象类型不符（§4.1 `well_typed`）。
    WrongRightType,
    CapacityExceeded,
    AuditFull,
}

/// ISSUE-AUDIT-007：活动 `CapRecord` 表移入静态 arena——表项随 `cap_id`/`created_at` 扩容后，
/// 内联会越过 `BootstrapState` 的 13 KiB 守卫。与 `SEGMENT_ARENA`/审计区段同一模式。
#[cfg(not(test))]
const CAPABILITY_RECORD_REGIONS: usize = 1;
#[cfg(test)]
const CAPABILITY_RECORD_REGIONS: usize = 512;
static CAPABILITY_RECORD_ARENA: crate::arena::Arena<
    CapabilityRecord,
    MAX_CAPABILITY_SLOTS,
    CAPABILITY_RECORD_REGIONS,
> = crate::arena::Arena::new();

/// CapRecord 表：按槽索引直索引（内容在 [`CAPABILITY_RECORD_ARENA`]）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilityRecordTable {
    pub slice: crate::arena::ArenaSlice,
    pub count: usize,
}

impl CapabilityRecordTable {
    fn claim() -> Self {
        Self {
            slice: CAPABILITY_RECORD_ARENA.claim(),
            count: 0,
        }
    }

    /// 按槽索引查找。**越界索引返回 `None` 而非 panic**——`Handle` 只是编码，槽索引上界由本表
    /// 决定；对不可信 ring3 传入的畸形句柄（如 `0xffff_ffff_ffff_ffea`），此路径必须安全失败。
    pub fn find(&self, handle: Handle) -> Option<CapabilityRecord> {
        let index = handle.index() as usize;
        if index >= MAX_CAPABILITY_SLOTS {
            return None;
        }
        CAPABILITY_RECORD_ARENA
            .get(self.slice, index)
            .filter(|record| record.handle == handle)
    }

    pub fn insert(&mut self, record: CapabilityRecord) -> Result<CapabilityRecord, DeriveError> {
        let index = record.handle.index() as usize;
        if index >= MAX_CAPABILITY_SLOTS {
            return Err(DeriveError::MalformedHandle);
        }
        if CAPABILITY_RECORD_ARENA.get(self.slice, index).is_some() {
            return Err(DeriveError::CapacityExceeded);
        }
        CAPABILITY_RECORD_ARENA.set(self.slice, index, Some(record));
        self.count += 1;
        Ok(record)
    }

    fn remove(&mut self, handle: Handle) -> bool {
        let index = handle.index() as usize;
        if self.find(handle).is_none() {
            return false;
        }
        CAPABILITY_RECORD_ARENA.set(self.slice, index, None);
        self.count -= 1;
        true
    }

    fn get_index(&self, index: usize) -> Option<CapabilityRecord> {
        CAPABILITY_RECORD_ARENA.get(self.slice, index)
    }

    /// 测试专用：直接改写一条表项（用于构造损坏状态的反例）。
    #[cfg(test)]
    fn set_index(&mut self, index: usize, record: Option<CapabilityRecord>) {
        CAPABILITY_RECORD_ARENA.set(self.slice, index, record);
    }
}

// ---------------------------------------------------------------------------
// 切片 L：异常源 / 订阅 / pending 递送（COSIR §12.4~12.6）
// ---------------------------------------------------------------------------

/// 切片 L：异常种类。当前只建模两个预定义单 kind 源。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcKind {
    /// 页故障（对应 `page_fault_source`）。
    PageFault,
    /// 一般保护故障（§12.10 可恢复）。
    GeneralProtectionFault,
    /// 除零（§12.10 可恢复）。
    DivideError,
    /// 非法指令（§12.10 可恢复）。
    InvalidOpcode,
    /// 双重故障（§12.10 **不可恢复**：Task 永久保持 `Faulted`）。
    DoubleFault,
    /// syscall trap（对应 `syscall_trap_source`；**非**硬件执行异常）。
    SyscallTrap,
    /// Asynchronous device notification; never faults the interrupted Task.
    ExternalInterrupt,
}

impl ExcKind {
    /// §12.5 前置 4：是否为**硬件执行异常**（只有它会把 `faulting_task` 置 Faulted）。
    pub const fn is_hardware(self) -> bool {
        !matches!(self, ExcKind::SyscallTrap | ExcKind::ExternalInterrupt)
    }

    /// §12.10 前置 6：`exc_resume` 是否可恢复该种类（`DoubleFault` 等为不可恢复）。
    pub const fn is_recoverable(self) -> bool {
        matches!(
            self,
            ExcKind::PageFault
                | ExcKind::GeneralProtectionFault
                | ExcKind::DivideError
                | ExcKind::InvalidOpcode
        )
    }
}

/// 异常种类的稳定编码（协议/镜像常量与 syscall 共用）。
pub const fn kind_code(kind: ExcKind) -> u32 {
    match kind {
        ExcKind::PageFault => 1,
        ExcKind::SyscallTrap => 2,
        ExcKind::GeneralProtectionFault => 3,
        ExcKind::DivideError => 4,
        ExcKind::InvalidOpcode => 5,
        ExcKind::DoubleFault => 6,
        ExcKind::ExternalInterrupt => 7,
    }
}

/// 异常种类的稳定名字（日志用）。
pub const fn kind_name(kind: ExcKind) -> &'static str {
    match kind {
        ExcKind::PageFault => "page_fault",
        ExcKind::SyscallTrap => "syscall_trap",
        ExcKind::GeneralProtectionFault => "general_protection_fault",
        ExcKind::DivideError => "divide_error",
        ExcKind::InvalidOpcode => "invalid_opcode",
        ExcKind::DoubleFault => "double_fault",
        ExcKind::ExternalInterrupt => "external_interrupt",
    }
}

/// 切片 L：订阅生命周期与递送的错误（对齐 §12.4/§12.5 错误名）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcError {
    /// 授权表尚未安装。
    NotInstalled,
    /// 找不到源（cap 不指向任何异常源）。
    NoSuchSource,
    /// 源不支持的 kind（`InvalidKind`）。
    InvalidKind,
    /// kind 与源的 kind 不兼容（`KindMismatch`）。
    KindMismatch,
    /// 缺 `ExcSubscribe`（`MissingRight`）。
    MissingRight,
    /// cap 不在调用者手中。
    NotHolder,
    /// 已订阅同一源（`AlreadySubscribed`）。
    AlreadySubscribed,
    /// 未订阅（`NotSubscribed`）。
    NotSubscribed,
    /// 订阅者/源容量已满。
    Full,
    /// Audit 容量已满。
    AuditFull,
    /// 目标 Task 不存在或已死。
    NoSuchTask,
    /// §12.5 前置 4 不成立：`faulting_task` 不是 `Running`（状态不变）。
    NotRunning,
}

/// 切片 L：一个异常源。capability 元数据内联在源记录里，**不进入 positions 表**
/// （它没有位置迁移语义），但其句柄占用 [`CapabilitySlotTable`] 的槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExcSource {
    pub id: u32,
    pub kind: ExcKind,
    /// 指向本源的根 Capability 句柄；holder/rights 存于 [`CapabilityRecordTable`]。
    pub cap: Handle,
    pub subscribers: [Option<u32>; MAX_SUBSCRIBERS],
    pub count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExcSourceTable {
    pub entries: [Option<ExcSource>; MAX_EXC_SOURCES],
    /// 高水位槽位数；`entries[..count]` 中可能有已销毁源留下的空洞。
    pub count: usize,
    /// 源 id 的单调分配器：销毁后 id 不回头，空洞只复用槽位。
    next_id: u64,
}

impl ExcSourceTable {
    const fn empty() -> Self {
        Self {
            entries: [None; MAX_EXC_SOURCES],
            count: 0,
            next_id: 1,
        }
    }

    /// 下一个可用槽位：优先复用活动范围内的空洞，否则追加。
    fn vacant_slot(&self) -> Option<usize> {
        if let Some(index) = self.entries[..self.count].iter().position(Option::is_none) {
            Some(index)
        } else if self.count < MAX_EXC_SOURCES {
            Some(self.count)
        } else {
            None
        }
    }

    /// 预留一个槽位并分配永不复用的源 id；调用方随后写入条目。
    ///
    /// 若铸造 Capability 失败，id 被跳过（保持单调），槽位仍为空可再次预留。
    fn reserve(&mut self) -> Option<(usize, u32)> {
        let index = self.vacant_slot()?;
        let id = u32::try_from(self.next_id).ok()?;
        self.next_id += 1;
        Some((index, id))
    }

    /// DG-7-5a：把预留槽位落成活动源；追加到高水位之外时扩展 `count`。
    fn occupy(&mut self, index: usize, source: ExcSource) {
        if index == self.count {
            self.count += 1;
        }
        self.entries[index] = Some(source);
    }

    pub fn find(&self, source_id: u32) -> Option<&ExcSource> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|source| source.id == source_id)
    }

    pub fn find_by_cap(&self, cap: Handle) -> Option<&ExcSource> {
        self.entries[..self.count]
            .iter()
            .flatten()
            .find(|source| source.cap == cap)
    }

    fn find_mut(&mut self, source_id: u32) -> Option<&mut ExcSource> {
        self.entries[..self.count]
            .iter_mut()
            .flatten()
            .find(|source| source.id == source_id)
    }

    /// S2-D4 / §8.2 步骤 7：从所有源的订阅集合移除 `task`。
    ///
    /// 返回被移除的订阅条数；本表不持 Audit，调用者须逐源追加 ExcUnsubscribed。
    pub fn remove_subscriber(&mut self, task: u32) -> usize {
        let mut removed = 0usize;
        for source in self.entries[..self.count].iter_mut().flatten() {
            let mut index = 0usize;
            while index < source.count {
                if source.subscribers[index] == Some(task) {
                    for shift in index..source.count - 1 {
                        source.subscribers[shift] = source.subscribers[shift + 1];
                    }
                    source.count -= 1;
                    source.subscribers[source.count] = None;
                    removed += 1;
                } else {
                    index += 1;
                }
            }
        }
        removed
    }
}

/// SPEC-071：§13.1/W13 的 Task 状态迁移审计汇总（QEMU 见证）。
///
/// 计数**按目标状态**分列，使"每条迁移路径都真的有事件"成为可断言的事实；
/// `used`/`cap` 钉住审计余量（本切片实测 81+32=113 ≤ 128，故无需存储重构）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskStateAudit {
    pub to_running: u32,
    pub to_ready: u32,
    pub to_blocked: u32,
    pub to_faulted: u32,
    pub used: u32,
    pub cap: u32,
}

impl TaskStateAudit {
    pub fn total(&self) -> u32 {
        self.to_running + self.to_ready + self.to_blocked + self.to_faulted
    }
}

/// SPEC-073：§12.10 `exc_resume` 的失败原因（对齐规范错误名）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcResumeError {
    NoSuchTask,
    /// 前置 5：调用者（细化口径：故障任务本身）必须处于 `Faulted` 且有 `pending_exc`。
    NotFaulted,
    /// 前置 6：`pending_exc.kind` 不可恢复（`DoubleFault` 等）——保持 `Faulted`。
    UnrecoverableFault,
    /// 前置 8：调用者的 `kernel_resume_frame` 必须为 `None`。
    FramePending,
    /// 帧未通过 `validate_for_kernel_resume`。
    InvalidFrame,
    /// 帧偏移越界（超出内核持有的恢复帧缓冲）。
    OutOfBounds,
    /// Audit 容量不足。
    AuditFull,
}

/// SPEC-073：§12.10 的 `sret_frame_seg_cap` 所指存储（**细化口径**）。
///
/// POSIR 侧该参数是「持有恢复现场的 Segment Capability」；本细化层由 **KernelActor 持有的
/// 静态缓冲**承担（与 SPEC-066 的 `HeldByKernel` 同一取向：内核私有、不铸用户可持 cap）。
/// §12.10 成功动作 1「清零 Segment 中 `[frame_offset, frame_offset + 0xA0)` 的已消费 frame
/// bytes」在此等价为清零该缓冲的对应字节。
pub const RESUME_FRAME_BUFFER_LEN: usize = 0x200;
struct ResumeFrameBuffer([u8; RESUME_FRAME_BUFFER_LEN]);

impl ResumeFrameBuffer {
    const fn new() -> Self {
        Self([0; RESUME_FRAME_BUFFER_LEN])
    }

    fn install(&mut self, offset: usize, bytes: &[u8]) -> Result<(), ExcResumeError> {
        let end = offset
            .checked_add(bytes.len())
            .ok_or(ExcResumeError::OutOfBounds)?;
        let target = self
            .0
            .get_mut(offset..end)
            .ok_or(ExcResumeError::OutOfBounds)?;
        target.copy_from_slice(bytes);
        Ok(())
    }

    fn frame(&self, offset: usize) -> Option<[u8; crate::exc::SRET_FRAME_LEN]> {
        let end = offset.checked_add(crate::exc::SRET_FRAME_LEN)?;
        self.0.get(offset..end)?.try_into().ok()
    }

    /// Keep the same borrow through validation/commit and clear only on success.
    fn consume<R>(
        &mut self,
        offset: usize,
        commit: impl FnOnce(&[u8; crate::exc::SRET_FRAME_LEN]) -> Result<R, ExcResumeError>,
    ) -> Result<R, ExcResumeError> {
        let end = offset
            .checked_add(crate::exc::SRET_FRAME_LEN)
            .ok_or(ExcResumeError::OutOfBounds)?;
        let target: &mut [u8; crate::exc::SRET_FRAME_LEN] = self
            .0
            .get_mut(offset..end)
            .ok_or(ExcResumeError::OutOfBounds)?
            .try_into()
            .expect("fixed frame length");
        let result = commit(target)?;
        target.fill(0);
        Ok(result)
    }
}

static RESUME_FRAME_BUFFER: StaticCell<ResumeFrameBuffer> =
    StaticCell::new(ResumeFrameBuffer::new());

/// SPEC-073：把一帧的编码写进内核持有的恢复帧缓冲（见证/代调方在调用前使用）。
pub fn install_resume_frame(frame_offset: usize, bytes: &[u8]) -> Result<(), ExcResumeError> {
    RESUME_FRAME_BUFFER.with_mut(|buffer| buffer.install(frame_offset, bytes))
}

/// SPEC-073：读取内核持有的恢复帧缓冲（返回副本，不借出静态切片）。
pub fn resume_frame_bytes(frame_offset: usize) -> Option<[u8; crate::exc::SRET_FRAME_LEN]> {
    RESUME_FRAME_BUFFER.with(|buffer| buffer.frame(frame_offset))
}

/// SPEC-073：§12.10 `exc_resume` 的 QEMU 见证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResumeWitness {
    pub task_id: u32,
    /// 正例（可恢复的 `Faulted`）恢复成功（1 = 成功）。
    pub resumed: u32,
    /// 成功动作 5 之后的状态编码（应为 `Ready` = 0）。
    pub status_after: u32,
    /// 成功动作 2：`pending_exc` 已清除（1 = 已清）。
    pub pending_cleared: u32,
    /// 成功动作 3：`kernel_resume_frame` 已写入（1 = 已写）。
    pub frame_saved: u32,
    /// 成功动作 1：缓冲中该帧的字节已清零（1 = 已清）。
    pub frame_bytes_zeroed: u32,
    /// Checked offset arithmetic rejects invalid ranges without changing the buffer.
    pub bounds_rejected: u32,
    /// §8.4 步骤 3：再次 `schedule` 进 `Running` 时 `kernel_resume_frame` 被消费清空（1 = 成立）。
    pub frame_consumed: u32,
    /// 前置 6：不可恢复种类再次 `exc_resume` 被拒且保持 `Faulted`（1 = 成立）。
    pub unrecoverable_rejected: u32,
    /// 生命周期收尾：该任务随后经 §8.2 内核路径回收为 `Dead`（1 = 成功）。
    pub reclaimed_after: u32,
    /// W9 双向不变量在全程后仍成立（1 = 成立）。
    pub invariant_ok: u32,
}

/// SPEC-072：§8.2 内核回收路径（`KernelActor`，无 `task_cap`）的 QEMU 见证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReclaimWitness {
    /// 被回收的保留槽位任务（不可恢复的 Faulted）。
    pub task_id: u32,
    /// 反例任务的保留槽位（可恢复的 Faulted，必须拒绝回收）。
    pub negative_task: u32,
    /// `is_unrecoverable_faulted` 对正例为真（1 = 成立）。
    pub unrecoverable: u32,
    /// 内核回收成功（1 = 成功）。
    pub reclaimed: u32,
    /// 反例（可恢复的 Faulted）被拒绝且状态不变（1 = 成立）。
    pub negative_rejected: u32,
    /// 回收后目标不再存活（1 = 不再存活）。
    pub after_dead: u32,
    /// 回收后 `pending_exc` 已按 §8.2 步骤 6 清空（1 = 已清空）。
    pub pending_cleared: u32,
    /// W9 双向不变量在回收后仍成立（1 = 成立）。
    pub invariant_ok: u32,
}

/// SPEC-070：`Faulted` 状态机的 QEMU 见证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultWitness {
    pub task_id: u32,
    /// §12.5 前置 4 通过时的状态（应为 `Running`）。
    pub before: TaskStatus,
    /// 成功动作 3 之后的状态（应为 `Faulted`）。
    pub after: TaskStatus,
    /// `raise_exception` 是否成功（1 = 成功）。
    pub raised: u32,
    /// `pending_exc.source_id`（应为 `PAGE_FAULT_SOURCE_ID`）。
    pub pending_source: u32,
    /// `pending_exc.kind` 的稳定编码（应为 `PageFault` = 1）。
    pub pending_kind: u32,
    /// §12.5 前置 4 反例：对 Ready 的 init raise 硬件异常被拒且状态不变（1 = 成立）。
    pub precond_rejected: u32,
    /// W9 双向不变量 `Faulted ⇔ pending_exc != None`（1 = 成立）。
    pub invariant_ok: u32,
    /// 调度器不会隐式恢复：`schedule(Faulted)` 被拒且状态不变（1 = 成立）。
    pub unschedulable: u32,
}

/// 切片 L：一次 `raise_exception` 的实测结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RaiseOutcome {
    /// 投递到的订阅者数量。
    pub delivered: usize,
    /// 经 BlockedRecv 直投（写入 pending 并唤醒）的数量。
    pub pending: usize,
    /// 通知消息 ID。
    pub message_id: u32,
    /// 通知 payload（编码 source_id + kind）。
    pub payload: u64,
    /// 切片 N：被写入 pending 并唤醒的 BlockedRecv 订阅者（首个；无则 `None`）。
    pub woken: Option<u32>,
    pub woken_tasks: u32,
}

/// 切片 L：平台初始化期间那次 pending 递送的留证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExcBootRecord {
    pub delivered: usize,
    pub pending: usize,
    pub message_id: u32,
    pub payload: u64,
    /// 取回 pending 后目标 Task 的状态是否回到 Ready。
    pub task_ready_after: bool,
    /// 切片 N：平台初始化完成时的 `ExceptionRaised` Audit 计数（供 SPEC-050 见证快照，
    /// 使后续切片新增的 raise 不扰动其期望值）。
    pub audit_raised: usize,
}

/// 切片 L：四类异常相关 Audit 事件的计数（供见证对账）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExcAuditCounts {
    pub created: usize,
    pub subscribed: usize,
    pub unsubscribed: usize,
    pub raised: usize,
}

/// 切片 L：异常通知 payload——低位 16 位 source_id，高 16 位 kind 编码。
pub const fn exc_notification_payload(source_id: u32, kind: ExcKind) -> u64 {
    (source_id as u64 & 0xFFFF) | ((kind_code(kind) as u64) << 16)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapabilityPositionError {
    MalformedHandle,
    NoSuchCapability,
    StaleHandle,
    NotHeld,
    HolderMismatch,
    DuplicateCapability,
    CapacityExceeded,
    ProtectedTask,
    /// §4.5：活动 Task 的结构性根 Namespace Capability 不可丢弃。
    StructuralCap,
    /// 目标位置要求活动 Task（§4.3 W4）。
    InvalidHolder,
    AuditFull,
}

impl CapabilityPositionTable {
    fn from_capabilities(
        capabilities: &[InitialCapability; INITIAL_CAPABILITY_COUNT as usize],
    ) -> Self {
        let mut table = Self {
            entries: [None; MAX_CAPABILITY_POSITIONS],
            count: 0,
        };
        for capability in capabilities {
            table.entries[capability.handle.index() as usize] = Some(CapabilityPosition {
                handle: capability.handle,
                location: CapabilityLocation::HeldByTask(capability.holder),
            });
            table.count += 1;
        }
        table
    }

    /// 按槽索引定位，再校验完整句柄；越界或旧代次返回 `None`。
    pub fn find(&self, handle: Handle) -> Option<&CapabilityPosition> {
        self.entries
            .get(handle.index() as usize)
            .and_then(Option::as_ref)
            .filter(|entry| entry.handle == handle)
    }

    fn find_mut(&mut self, handle: Handle) -> Option<&mut CapabilityPosition> {
        self.entries
            .get_mut(handle.index() as usize)
            .and_then(Option::as_mut)
            .filter(|entry| entry.handle == handle)
    }

    pub fn register(&mut self, handle: Handle, holder: u32) -> Result<(), CapabilityPositionError> {
        self.register_location(handle, CapabilityLocation::HeldByTask(holder))
    }

    /// 按显式位置登记（内核持有 vs Task 持有的区分点，切片 R）。
    pub fn register_location(
        &mut self,
        handle: Handle,
        location: CapabilityLocation,
    ) -> Result<(), CapabilityPositionError> {
        let index = handle.index() as usize;
        if index >= MAX_CAPABILITY_POSITIONS {
            return Err(CapabilityPositionError::MalformedHandle);
        }
        if self.entries[index].is_some() {
            return Err(CapabilityPositionError::DuplicateCapability);
        }
        if self.count == MAX_CAPABILITY_POSITIONS {
            return Err(CapabilityPositionError::CapacityExceeded);
        }
        self.entries[index] = Some(CapabilityPosition { handle, location });
        self.count += 1;
        Ok(())
    }

    /// 每个槽至多一个位置条目（按槽索引直索引，故唯一性由构造保证）。
    pub fn has_unique_active_locations(&self) -> bool {
        self.entries
            .iter()
            .flatten()
            .all(|entry| entry.handle.index() != 0)
    }

    pub fn move_to_task(
        &mut self,
        handle: Handle,
        from_task: u32,
        to_task: u32,
    ) -> Result<(), CapabilityPositionError> {
        let entry = self
            .find_mut(handle)
            .ok_or(CapabilityPositionError::NoSuchCapability)?;
        if !entry.location.is_held_by(from_task) {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        entry.location = CapabilityLocation::HeldByTask(to_task);
        Ok(())
    }

    pub fn drop_from_task(
        &mut self,
        handle: Handle,
        holder: u32,
    ) -> Result<(), CapabilityPositionError> {
        let entry = self
            .find_mut(handle)
            .ok_or(CapabilityPositionError::NoSuchCapability)?;
        if !entry.location.is_held_by(holder) {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        self.remove(handle);
        Ok(())
    }

    pub fn remove(&mut self, handle: Handle) -> bool {
        let index = handle.index() as usize;
        if index >= MAX_CAPABILITY_POSITIONS {
            return false;
        }
        let slot = &mut self.entries[index];
        if slot.is_some_and(|entry| entry.handle == handle) {
            *slot = None;
            self.count -= 1;
            true
        } else {
            false
        }
    }

    fn move_to_message(
        &mut self,
        handle: Handle,
        holder: u32,
        message_id: u32,
    ) -> Result<(), CapabilityPositionError> {
        let entry = self
            .find_mut(handle)
            .ok_or(CapabilityPositionError::NoSuchCapability)?;
        if !entry.location.is_held_by(holder) {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        entry.location = CapabilityLocation::InMessage(message_id);
        Ok(())
    }

    fn move_from_message(
        &mut self,
        handle: Handle,
        message_id: u32,
        receiver: u32,
    ) -> Result<(), CapabilityPositionError> {
        let entry = self
            .find_mut(handle)
            .ok_or(CapabilityPositionError::NoSuchCapability)?;
        if entry.location != CapabilityLocation::InMessage(message_id) {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        entry.location = CapabilityLocation::HeldByTask(receiver);
        Ok(())
    }

    /// SPEC-081 / §4.6：`HeldBy(holder) → InNamespace(ns)`（`ns_bind` 的位置变化）。
    pub fn move_to_namespace(
        &mut self,
        handle: Handle,
        holder: u32,
        ns: u32,
    ) -> Result<(), CapabilityPositionError> {
        let entry = self
            .find_mut(handle)
            .ok_or(CapabilityPositionError::NoSuchCapability)?;
        if !entry.location.is_held_by(holder) {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        entry.location = CapabilityLocation::InNamespace(ns);
        Ok(())
    }

    /// SPEC-081 / §4.6：`InNamespace(ns) → HeldBy(holder)`（`ns_unbind` 的位置变化）。
    pub fn move_from_namespace(
        &mut self,
        handle: Handle,
        ns: u32,
        holder: u32,
    ) -> Result<(), CapabilityPositionError> {
        let entry = self
            .find_mut(handle)
            .ok_or(CapabilityPositionError::NoSuchCapability)?;
        if entry.location != CapabilityLocation::InNamespace(ns) {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        entry.location = CapabilityLocation::HeldByTask(holder);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameOwnership {
    pub image_start: u64,
    pub image_end: u64,
    pub image_frames: u64,
    pub free_frames: u64,
}

/// 平台 bring-up Segment 的槽位 id 区间（切片 R：`frames::SEG_*` 即这些 id）。
///
/// id 1 保留给 image；2..14 是 13 个平台区域；用户经 `memseg_create` 创建的 Segment 从
/// [`USER_SEGMENT_ID_FIRST`] 起。**帧注册表的归属标签与 Segment id 恒等**——独立的
/// `100 + id` 标签命名空间在切片 R 取消。
pub const PLATFORM_SEGMENT_ID_FIRST: u32 = 2;
pub const PLATFORM_SEGMENT_ID_LAST: u32 = 14;
pub const PLATFORM_SEGMENT_COUNT: usize = 13;
/// 平台 Segment 根 Capability 的槽位基址（32..44）。
///
/// 必须避开槽 4/5（预定义异常源）与槽 6/7（ring3 见证程序内嵌的句柄，见
/// `syscall.rs` 的 `CAP_CHILD*`/`MEMSEG_CAP*`），故显式指定高位区间而不用最低空闲分配。
pub const PLATFORM_SEGMENT_CAP_SLOT_BASE: u32 = 32;
/// 平台 Task Capability 槽位（45 = task 1，46 = task 2）。
pub const PLATFORM_TASK_CAP_SLOT_BASE: u32 =
    PLATFORM_SEGMENT_CAP_SLOT_BASE + PLATFORM_SEGMENT_COUNT as u32;
pub const PLATFORM_TASK_CAP_COUNT: usize = 2;
pub const PLATFORM_TASK1_CAP_HANDLE: Handle =
    cap_handle(PLATFORM_TASK_CAP_SLOT_BASE, INITIAL_CAP_GENERATION);
pub const PLATFORM_TASK2_CAP_HANDLE: Handle =
    cap_handle(PLATFORM_TASK_CAP_SLOT_BASE + 1, INITIAL_CAP_GENERATION);
/// 平台 Task Capability 只用于把平台区域映射进对应任务根，故只给 vspace 管理权。
pub const PLATFORM_TASK_RIGHTS: Rights =
    Rights::from_rights(&[Right::Derive, Right::TaskManageVSpace]);
/// 用户创建 Segment 的槽位起点（平台区间之后）。
pub const USER_SEGMENT_ID_FIRST: u32 = PLATFORM_SEGMENT_ID_LAST + 1;

/// SPEC-066：11 条用户可见平台段 id → 属主 Task id（按 id 升序）。
///
/// `SEG_VSPACE`/`SEG_COW` **不在表内**：它们 `allowed_access` 为空（`memseg_map` 对其必然
/// `RightsExceeded`），且根 cap 带 `SegDestroy`——交给不可信用户等于授权销毁内核自建映射与
/// COW 私有帧区，故保留内核持有。
pub const PLATFORM_SEGMENT_OWNERS: [(u32, u32); 11] = [
    (crate::frames::SEG_TASK1_CODE, INIT_TASK_ID),
    (crate::frames::SEG_TASK1_STACK, INIT_TASK_ID),
    (crate::frames::SEG_TASK1_X, INIT_TASK_ID),
    (crate::frames::SEG_TASK1_Y, INIT_TASK_ID),
    (crate::frames::SEG_TASK2_CODE, 2),
    (crate::frames::SEG_TASK2_STACK, 2),
    (crate::frames::SEG_TASK2_Y, 2),
    (crate::frames::SEG_SPIN1_CODE, INIT_TASK_ID),
    (crate::frames::SEG_SPIN1_DATA, INIT_TASK_ID),
    (crate::frames::SEG_SPIN2_CODE, 2),
    (crate::frames::SEG_SPIN2_DATA, 2),
];

/// 切片 S：用户 IPC 见证所需 Capability 的槽位基址（47 = task 1 的发送权，48 = task 2 的自管理权）。
///
/// 避开 1..5（初始根/异常源）、6/7/8（ring3 见证程序内嵌句柄）、32..46（平台 cap）与
/// `UNSET_CAP`(60)。这两条是**新增铸造**，不动内核持有的平台 cap。
pub const USER_IPC_CAP_SLOT_BASE: u32 =
    PLATFORM_TASK_CAP_SLOT_BASE + PLATFORM_TASK_CAP_COUNT as u32;
/// task 1 持有、目标 `Task(2)`、含 `TaskSend`：**发给 task 2 的授权凭证**。
pub const TASK2_SEND_CAP_HANDLE: Handle =
    cap_handle(USER_IPC_CAP_SLOT_BASE, INITIAL_CAP_GENERATION);
/// task 2 持有、目标 `Task(2)`、含 `TaskManageVSpace`：把自己收到的共享段映射进自己的根。
pub const TASK2_SELF_CAP_HANDLE: Handle =
    cap_handle(USER_IPC_CAP_SLOT_BASE + 1, INITIAL_CAP_GENERATION);
/// 发送权：只给 `TaskSend`（不含 `Derive`，不可自我复制）。
pub const TASK2_SEND_RIGHTS: Rights = Rights::from_rights(&[Right::TaskSend]);
/// 自管理权：只给 `TaskManageVSpace`。
pub const TASK2_SELF_RIGHTS: Rights = Rights::from_rights(&[Right::TaskManageVSpace]);

/// S2-D4：`task_create` 见证所需 Capability 的槽位（49 = 新 Task 的代码段，50 = task 1 的
/// `Task(1)`+`TaskSend`，作为 `initial_caps` 移入新 Task）。
///
/// 避开 1..5、6/7/8、32..48（切片 R/S）与 `UNSET_CAP`(60)。两条均为 `mint_root_capability_at`
/// 的**新增铸造**，不动内核持有的平台 cap。
pub const TASK_CREATE_CODE_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 2;
/// task 1 自持的 `Task(1)`+`TaskSend`：`initial_caps` 把它移入新 Task，使子任务能向 task 1 发送。
pub const TASK_CREATE_SEND_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 3;
/// 新 Task 代码段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapX, SegDestroy}`）。
pub const TASK_CREATE_CODE_CAP_HANDLE: Handle =
    cap_handle(TASK_CREATE_CODE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// 作为 `initial_cap0` 移入新 Task 的句柄（句柄在移动中不变，子任务代码内嵌此常量）。
pub const TASK_CREATE_SEND_CAP_HANDLE: Handle =
    cap_handle(TASK_CREATE_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);
/// 切片 V：task 4 的回发凭据槽（task 3 的那条已随其销毁被撤销，不能复用同一槽）。
pub const TASK4_SEND_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 4;
/// task 4 持有、授权 `SYS_SEND` 给 task 1 的凭据（经第二次 create 的 `initial_cap0` 移入）。
pub const TASK4_SEND_CAP_HANDLE: Handle = cap_handle(TASK4_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-087：第二个（**存活**）Rust 客户端的回发凭据槽。
///
/// task 3/task 4 的凭据都随其销毁被撤销，故存活客户端必须另铸一条。
pub const CLIENT_SEND_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 5;
/// SPEC-087：经第三次 create 的 `initial_cap0` 移入存活客户端的 `Task(1)`+`TaskSend`。
pub const CLIENT_SEND_CAP_HANDLE: Handle = cap_handle(CLIENT_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-088：Rust **服务端点**的回发凭据槽（客户端凭据随其自身持有，服务需另铸一条）。
pub const SERVICE_SEND_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 6;
/// SPEC-088：经第四次 create 的 `initial_cap0` 移入服务任务的 `Task(1)`+`TaskSend`。
pub const SERVICE_SEND_CAP_HANDLE: Handle =
    cap_handle(SERVICE_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-092：**第二个**独立服务端点的回发凭据槽（每个任务各需一条 `Task(1)`+`TaskSend`）。
pub const SERVICE2_SEND_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 7;
/// SPEC-092：经第五次 create 的 `initial_cap0` 移入第二个服务端点的凭据。
pub const SERVICE2_SEND_CAP_HANDLE: Handle =
    cap_handle(SERVICE2_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-093：**第二个**服务端点**独立代码段**的根 Capability 槽（承载独立的二进制映像）。
pub const SERVICE2_CODE_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 8;
/// SPEC-093：第二个端点代码段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapX, SegDestroy}`）。
pub const SERVICE2_CODE_CAP_HANDLE: Handle =
    cap_handle(SERVICE2_CODE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-093：**第二个**服务端点**独立栈段**的根 Capability 槽（独立**物理栈帧**，不再与 A 共享）。
pub const SERVICE2_STACK_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 9;
/// SPEC-093：第二个端点栈段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapW, SegDestroy}`）。
pub const SERVICE2_STACK_CAP_HANDLE: Handle =
    cap_handle(SERVICE2_STACK_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-103：ring3 **服务管理器**独立代码段的根 Capability 槽（承载独立二进制 `prima-servicemgr`）。
pub const SERVICE3_CODE_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 10;
/// SPEC-103：服务管理器代码段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapX, SegDestroy}`）。
pub const SERVICE3_CODE_CAP_HANDLE: Handle =
    cap_handle(SERVICE3_CODE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-103：ring3 **服务管理器**独立栈段的根 Capability 槽（独立物理栈帧）。
pub const SERVICE3_STACK_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 11;
/// SPEC-103：服务管理器栈段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapW, SegDestroy}`）。
pub const SERVICE3_STACK_CAP_HANDLE: Handle =
    cap_handle(SERVICE3_STACK_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-103：服务管理器的回发凭据槽（目标 `Task(1)` + `TaskSend`，经 `initial_cap0` 移入其自身）。
pub const SERVICEMGR_SEND_CAP_SLOT: u32 = USER_IPC_CAP_SLOT_BASE + 12;
/// SPEC-103：经第六次 create 的 `initial_cap0` 移入服务管理器的凭据。
pub const SERVICEMGR_SEND_CAP_HANDLE: Handle =
    cap_handle(SERVICEMGR_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);
/// DG-5-4b-1：最小外部监督任务在 `init` 侧的固定槽位（`service-supervisor` feature）。
///
/// 只增 `init` 持有的两条 bring-up cap：一条发往 `init` 的回发凭据（监督者的
/// `initial_cap0`）和一条独立栈段（`init` 映射进监督者）。监督器代码仍取自服务映像
/// 段的监督者条目，不单铸代码段。槽位 68/69 位于既有服务段槽（62..67）与 Namespace
/// 根区间（136 起）之间的空档，不推进 usercap 固定块。
#[cfg(feature = "service-supervisor")]
pub const SUPERVISOR_SEND_CAP_SLOT: u32 = 68;
#[cfg(feature = "service-supervisor")]
pub const SUPERVISOR_STACK_CAP_SLOT: u32 = 69;
/// 监督者栈段页数（仅栈；其逻辑与内核 KSTACK 分离）。
#[cfg(feature = "service-supervisor")]
pub const SUPERVISOR_STACK_PAGES: usize = 16;
/// 监督者的 `initial_cap0`：目标 `Task(1)` + `TaskSend`。
#[cfg(feature = "service-supervisor")]
pub const SUPERVISOR_SEND_CAP_HANDLE: Handle =
    cap_handle(SUPERVISOR_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);
/// `init` 映射进监督者的独立栈段根 Capability。
#[cfg(feature = "service-supervisor")]
pub const SUPERVISOR_STACK_CAP_HANDLE: Handle =
    cap_handle(SUPERVISOR_STACK_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-106（S4-D3）：三个基础服务（日志 `prima-log`、Namespace `prima-nsvc`、基础存储
/// `prima-store`）的**独立代码段**与**独立栈段**根 Capability 槽。
///
/// 落在 `SERVICE_STACK_CAP_SLOT`(61) 与 `NS_ROOT_CAP_SLOT_BASE`（SPEC-106 起 96-8=88）之间的
/// 空档（62..67），与既有固定预留区间结构上不相交。六条 cap 的持有者均为 task 1（`init`），
/// 由 `init` 在建端点移交里交给 `prima-servicemgr`。
pub const LOG_CODE_CAP_SLOT: u32 = 62;
pub const LOG_STACK_CAP_SLOT: u32 = 63;
pub const NS_CODE_CAP_SLOT: u32 = 64;
pub const NS_STACK_CAP_SLOT: u32 = 65;
pub const STORE_CODE_CAP_SLOT: u32 = 66;
pub const STORE_STACK_CAP_SLOT: u32 = 67;
/// SPEC-106：日志服务代码段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapX, SegDestroy}`）。
pub const LOG_CODE_CAP_HANDLE: Handle = cap_handle(LOG_CODE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-106：日志服务栈段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapW, SegDestroy}`）。
pub const LOG_STACK_CAP_HANDLE: Handle = cap_handle(LOG_STACK_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-106：Namespace 服务代码段的根 Capability。
pub const NS_CODE_CAP_HANDLE: Handle = cap_handle(NS_CODE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-106：Namespace 服务栈段的根 Capability。
pub const NS_STACK_CAP_HANDLE: Handle = cap_handle(NS_STACK_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-106：基础存储服务代码段的根 Capability。
pub const STORE_CODE_CAP_HANDLE: Handle = cap_handle(STORE_CODE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-106：基础存储服务栈段的根 Capability。
pub const STORE_STACK_CAP_HANDLE: Handle = cap_handle(STORE_STACK_CAP_SLOT, INITIAL_CAP_GENERATION);

/// SPEC-109：**服务映像段**的根 Capability 槽（`init` 持）——用于把各服务代码子区间
/// 映射进各自任务根（客户端/端点/servicemgr 均取自同一段的页偏移）。
pub const SERVICE_IMAGE_CAP_SLOT: u32 = 62;
/// SPEC-109：服务映像段的**移交**用根 Capability 槽（`init` 持）——作为 `prima-servicemgr` 的
/// `initial_cap1` **移动**进管理器；管理器据此读段尾目录并派生端点代码只读令牌。
///
/// 与 [`SERVICE_IMAGE_CAP_SLOT`] 指向**同一段**：`init` 需要一条自留（在管理器创建之后仍要
/// 映射客户端代码），管理器需要一条被移走的。
pub const SERVICE_IMAGE_MGR_CAP_SLOT: u32 = 63;
/// SPEC-109：服务映像段的 `init` 自留根 Capability。
pub const SERVICE_IMAGE_CAP_HANDLE: Handle =
    cap_handle(SERVICE_IMAGE_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-109：服务映像段移交给 `prima-servicemgr` 的根 Capability（作 `initial_cap1`）。
pub const SERVICE_IMAGE_MGR_CAP_HANDLE: Handle =
    cap_handle(SERVICE_IMAGE_MGR_CAP_SLOT, INITIAL_CAP_GENERATION);
/// SPEC-094：**第一个**服务端点（`ALPHA`）的**独立栈段**根 Capability 槽。
///
/// SPEC-093 之前该端点沿用客户端（task 8）经 `SYS_MEMSEG_CREATE` 建的那条栈段 `Y[368]`——
/// 两个任务映射**同一物理栈帧**。本槽另建独立栈段，闭合该共享。
///
/// **为何是 61**：本槽须避开两侧的固定预留区间与哨兵。ISSUE-CAP-002 修复后，usercap 占
/// 47..56、Namespace 根 cap 占槽位顶端 64..71（见 [`NS_ROOT_CAP_SLOT_BASE`]），故 61
/// （`>` `UNSET_CAP`(60) 且 `<` 64）落在两段预留区间之间的空档，结构上不与任何固定区间重叠。
pub const SERVICE_STACK_CAP_SLOT: u32 = 61;
/// SPEC-094：第一个端点栈段的根 Capability（持有者 task 1，`{Derive, SegMapR, SegMapW, SegDestroy}`）。
pub const SERVICE_STACK_CAP_HANDLE: Handle =
    cap_handle(SERVICE_STACK_CAP_SLOT, INITIAL_CAP_GENERATION);
/// 代码段根 Capability 权限：只给 `{R, X}` 映射权 + `Derive`（供 `memseg_map` 的授权检查）+ 销毁权。
pub const TASK_CREATE_CODE_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::SegMapR,
    Right::SegMapX,
    Right::SegDestroy,
]);
/// 管理器只需派生服务代码令牌和映射/装载 ELF，不持销毁整个服务映像的权限。
pub const SERVICE_IMAGE_MGR_RIGHTS: Rights =
    Rights::from_rights(&[Right::Derive, Right::SegMapR, Right::SegMapX]);
/// 新 Task 的结构性根 Namespace 权限（`root_rights`）：只含 `NsResolve`。
pub const TASK_CREATE_ROOT_NS_RIGHTS: Rights = Rights::from_rights(&[Right::NsResolve]);
/// 新 Task 代码段的访问集（§8.1 步骤 2：初始代码映射权限恰为 `{R, X}`）。
pub const TASK_CREATE_CODE_ACCESS: Rights = Rights::from_rights(&[Right::SegMapR, Right::SegMapX]);

/// 平台 Segment id → 根 Capability 槽位。
pub const fn platform_segment_cap_slot(id: u32) -> u32 {
    PLATFORM_SEGMENT_CAP_SLOT_BASE + (id - PLATFORM_SEGMENT_ID_FIRST)
}

/// 平台 Segment id → 根 Capability 句柄（gen1）。
pub const fn platform_segment_cap_handle(id: u32) -> Handle {
    cap_handle(platform_segment_cap_slot(id), INITIAL_CAP_GENERATION)
}

/// 该平台区域是否保留**内核直映射**（不走 `memseg_map`）。
///
/// VSPACE 见证区需要 `set_leaf` 重映射见证、COW 需要 fault-time 换映射且页为内核私有
/// （`allowed_access` 为空），二者都超出 `memseg_map` 的语义。
pub const fn platform_segment_is_direct(id: u32) -> bool {
    id == crate::frames::SEG_VSPACE || id == crate::frames::SEG_COW
}

/// 切片 R：平台 bring-up Segment 对象化的阶段末见证（`platform_segments_ready` 事件）。
///
/// 按需计算、不落存储字段（`BootstrapState` 已贴近 16 KiB 结构体守卫）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformSegmentsRecord {
    /// 真实存在且活动的平台 Segment 对象数。
    pub segments: u32,
    pub first_id: u32,
    pub last_id: u32,
    /// 通过全部校验的平台根 Capability 数（槽 live、目标 `Segment(id)`、位置为内核或存活
    /// Task 持有、权限非空且类型正确）。
    pub roots: u32,
    /// SPEC-066：按位置分类——由存活用户 Task 持有的平台段根数。
    pub user_roots: u32,
    /// SPEC-066：按位置分类——仍由内核持有的平台段根数（`SEG_VSPACE`/`SEG_COW`）。
    pub kernel_roots: u32,
    /// SPEC-066：逐槽属主 Task id（内核持有记 [`KERNEL_ACTOR`]），与 `cap_handles` 同序。
    pub holders: [u32; PLATFORM_SEGMENT_COUNT],
    /// 通过校验的平台 Task Capability 数。
    pub task_caps: u32,
    /// SPEC-066：平台 Task Capability 的逐槽属主 Task id。
    pub task_holders: [u32; PLATFORM_TASK_CAP_COUNT],
    /// 经 `memseg_map` 授权中介映射的平台区域数。
    pub mapped: u32,
    /// 保留内核直映射的平台区域数。
    pub direct: u32,
    /// `TaskVspaceTable` 中 `seg_id` 落在平台区间的逻辑映射条目数。
    pub vspace: u32,
    /// 逐帧归属标签与 Segment id 恒等（`owner_of(frame) == Segment(id)`）且无缺帧。
    pub unified: bool,
    pub cap_handles: [Handle; PLATFORM_SEGMENT_COUNT],
    pub task_cap_handles: [Handle; PLATFORM_TASK_CAP_COUNT],
    pub frame_counts: [u32; PLATFORM_SEGMENT_COUNT],
    pub direct_ids: [u32; 2],
}

/// 单个 Segment 的帧向量容量（`memseg_create` 的页数上限）。
///
/// SPEC-109：服务映像段把 8 个服务 ELF + 1 个 C 探针 ELF + 1 个目录页打包为**单段**，
/// 故上限须 ≥ `user::install_boot_image` 计算的实际总页数。PT_LOAD 写段装载使
/// servicemgr 从 17 页增至 20 页，实测总量 82 页（14+8+20+8+8+8+5+6+4+1）。
///
/// M4：C 探针链接 `printf`/`fflush` 后从 12 页增至 14 页，服务映像段实测总量 97 页
/// （含目录页），越过旧上限 96。按既有先例扩展并照实重测守卫；保留 31 页余量。
///
/// M8：存储服务加入用户态 VFS 后实测 19 页，C 探针 15 页，服务映像段总量 129 页
/// （另加目录页 = 130），越过旧上限 128。只扩到 136（保留 6 页余量）：先扩到 192 时在
/// 驱动故障切换/退出收尾处触发三重故障，具体根因未定位；`SegmentFrames` 会按值出现在
/// 内核栈帧里，扩容会增加栈占用，故 192 不作为可用配置。
/// **M9 扩容 136 → 144**：sbase `ls` 的 C 映像 24 页，使 boot manifest 的服务映像段
/// 合计 137 页（含目录页），越过 136。只扩到 144（8 页余量），不重复 M8 试过的 192；
/// 仍按 `>` 拒绝越界，且不改变 `SegmentFrames` 的逐帧归属检查。
/// **M12b 扩容 144 → 149**：M12a 的参数块/auxv 解析使 `prima-servicemgr` 到 26 页；
/// M12b 的句柄查询/清理协议使 log/ns/store 各到 21 页。`ls` 用例的服务映像合计
/// 149 页（目录页 1 + 服务/C 探针/参数载体 148）。144/146 都会让
/// `install_boot_image` 在启动早期确定拒绝。只按实测扩到 149，不放开逐页检查。
pub const MAX_SEGMENT_FRAMES: usize = 149;
/// The aggregate boot service image uses external vector storage. This budget
/// is independent of per-user Segment size and does not enlarge stack values.
pub const MAX_BOOT_SERVICE_FRAMES: usize = 1024;
/// Private replacement image, including its stack. The frozen 526-page ELF
/// needs 534 pages with the current eight-page stack. Public memseg stays 149.
pub const MAX_EXEC_IMAGE_FRAMES: usize = 640;
// External vector metadata has a disjoint boot prefix and a bounded exec pool.
const MAX_EXTERNAL_FRAMES: usize = MAX_BOOT_SERVICE_FRAMES + crate::frames::MAX_FRAME_OWNERS;

/// §7.2：`access` 只允许 R/W/X 三个 Segment 映射权限。
pub const SEGMENT_ACCESS_RIGHTS: Rights =
    Rights::from_rights(&[Right::SegMapR, Right::SegMapW, Right::SegMapX]);

/// §7.1 步骤 4：根 Capability 权限 = `Derive | SegDestroy` + 按 `allowed_access` 加入 SegMap*。
pub const SEGMENT_ROOT_RIGHTS: Rights = SEGMENT_ACCESS_RIGHTS;

/// §5.1：Segment 的帧集合。
///
/// `Vector` 是用户/平台 bring-up Segment 的**内联真实帧向量**（容量 [`MAX_SEGMENT_FRAMES`]）。
/// `Image` 是 bootloader 载入的 image Segment 的**真实逐帧向量**（SPEC-068）；其帧数随内核
/// 镜像变化（实测 663–778），无法内联进本结构（`BootstrapState` 已贴近 16 KiB 守卫，见
/// [`MAX_SEGMENT_OBJECTS`] 注释），故向量物化在帧注册表 `frames::image_frame_*` 中，
/// 此处持有其长度。`frame_at` 对 `Image` 逐帧委托注册表——与 `Vector` 同为 §5.1 的
/// `Vector<FrameId>`，不再是 `(base, count)` 区间表达（ISSUE-FRAME-001）。
// Keep the 149-frame inline variant unchanged. Large exec/boot vectors use
// the external arena, so growth does not enlarge values on the kernel stack.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentFrames {
    Vector {
        frames: [u64; MAX_SEGMENT_FRAMES],
        count: usize,
    },
    Image {
        count: usize,
    },
    External {
        slice: crate::arena::ArenaSlice,
        slots: ExternalSlots,
        count: usize,
    },
}

// Slot order is logical page order, never physical address order. The bitmap
// fits inside the existing inline vector budget even at maximum fragmentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum ExternalSlots {
    Run(usize),
    Scattered([u64; crate::frames::MAX_FRAME_OWNERS.div_ceil(64)]),
}

impl ExternalSlots {
    fn index(&self, mut page: usize) -> usize {
        match self {
            Self::Run(start) => start + page,
            Self::Scattered(words) => {
                for (i, &word) in words.iter().enumerate() {
                    let n = word.count_ones() as usize;
                    if page < n {
                        let mut bits = word;
                        for _ in 0..page {
                            bits &= bits - 1;
                        }
                        return MAX_BOOT_SERVICE_FRAMES + i * 64 + bits.trailing_zeros() as usize;
                    }
                    page -= n;
                }
                unreachable!("page outside selected exec slots")
            }
        }
    }
}

impl SegmentFrames {
    /// Release only the filled prefix, including on partial allocation failure.
    fn clear_external(&self) {
        if let Self::External {
            slice,
            slots,
            count,
        } = self
        {
            for page in 0..*count {
                EXTERNAL_FRAME_ARENA.set(*slice, slots.index(page), None);
            }
        }
    }

    pub fn frame_count(&self) -> usize {
        match self {
            SegmentFrames::Vector { count, .. } => *count,
            SegmentFrames::Image { count } => *count,
            SegmentFrames::External { count, .. } => *count,
        }
    }

    pub fn frame_at(&self, index: usize) -> Option<u64> {
        match self {
            SegmentFrames::Vector { frames, count } => {
                if index < *count {
                    Some(frames[index])
                } else {
                    None
                }
            }
            SegmentFrames::Image { count } => {
                if index < *count {
                    crate::frames::image_frame_at(index).ok()
                } else {
                    None
                }
            }
            SegmentFrames::External {
                slice,
                slots,
                count,
            } => (index < *count)
                .then(|| EXTERNAL_FRAME_ARENA.get(*slice, slots.index(index)))
                .flatten(),
        }
    }
}

/// SPEC-093：`prepare_task_create_caps` 返回的两个代码段帧向量。
///
/// 第一段（`code`）给 `ALPHA` 端点（`prima-smoke`），第二段（`code2`）给 `BETA` 端点
/// （`prima-beta`）——两者是**不同 ELF**，各占一个 Segment（`MAX_SEGMENT_FRAMES=16` 容不下
/// 10+8 页，故不能合段）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskCreateImages {
    /// SPEC-109：**单一服务映像段**——6 个独立 ELF 页对齐打包 + 段尾目录页。
    ///
    /// 取代 SPEC-093/103/106 的 6 个独立代码段（`code`/`code2`/`code3`/`code_log`/`code_ns`/
    /// `code_store`）：加服务不再需要新段与新 cap 槽。
    pub image: SegmentFrames,
}

/// §5.1：Segment 对象（阶段 2：image / 平台 bring-up / 用户创建三类共用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentObject {
    /// 槽位索引（即 §5.1 的 `SegId`；`IMAGE_SEGMENT_ID` 保留给 image）。
    pub id: u32,
    /// 槽位复用计数（`memseg_destroy` 后递增，使旧句柄不可用）。
    pub generation: u32,
    pub creator: u32,
    /// STAB-4f：创建时快照的资源域（`creator` 的能力空间；内核创建为 `KERNEL_ACTOR`）。
    pub owner_space: u32,
    pub pool: crate::frames::Pool,
    pub frames: SegmentFrames,
    pub allowed_access: Rights,
    pub active: bool,
}

impl SegmentObject {
    pub fn frame_count(&self) -> usize {
        self.frames.frame_count()
    }
}

impl crate::arena::PoolValue for SegmentObject {
    const EMPTY: Self = Self {
        id: 0,
        generation: 0,
        creator: 0,
        owner_space: 0,
        pool: crate::frames::Pool::Cpu,
        frames: SegmentFrames::Image { count: 0 },
        allowed_access: Rights::from_rights(&[]),
        active: false,
    };
}

/// 每个 Task 的逻辑 vspace 视图（`memseg_map`/`unmap` 维护；`StillMapped` 与重叠判定的依据）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VspaceEntry {
    /// SPEC-088：Task id 恒非零，用 `NonZeroU32` 为 `Option<VspaceEntry>` 提供 niche。
    pub task_id: NonZeroU32,
    pub va: u64,
    pub seg_id: u32,
    pub seg_offset: u64,
    pub access: Rights,
}

/// SPEC-091：逻辑 vspace 视图的容量。
///
/// 存储已移出 `BootstrapState`（见 [`VSPACE_ARENA`]），故该值**不占结构体空间**——可自由扩容而
/// 不破 13 KiB 软守卫。取值与 `MAX_CAPABILITY_SLOTS` 对齐；当前 boot 实测占用 41。
///
/// **SPEC-105 扩容 64 → 80**：ring3 服务管理器表驱动创建端点后，boot 末段的逻辑映射条目数达到
/// 旧上限 64，使 `init` 收下共享段只读副本的 `memseg_map` 以 `CapacityExceeded` 失败。按本常量
/// 的设计意图（可自由扩容、与 `MAX_CAPABILITY_SLOTS` 对齐）扩到 80。
///
/// **SPEC-106 扩容 80 → 96**：S4-D3 的服务表扩到 5 项后，每个服务端点各贡献「代码 + 栈」两条
/// 映射，加上转发共享段与探测映射，80 条再次触顶——`BETA` 收到转发后 `memseg_map` 以
/// `CapacityExceeded` 失败，协商与 `done` 均不产出，管理器停在等 `beta_done`。仍按同一设计意图
/// 扩容，不占结构体空间。
///
/// **SPEC-114 扩容 96 → 128**：S4-D4 加入第 6 个服务（用户态驱动）后，boot 末段的逻辑映射条目
/// 实测达 **98**（临时探针打印 `vspace.count`），越过旧上限 96 → 第 7 个任务起的 `memseg_map`
/// 以 `CapacityExceeded` 失败，症状是内核按 `USER_HELLO2_VA` 读共享段**全部读成「地址」**、
/// `service_reply_ready.map` 变 `ENOENT`。该计数是**真实增长而非泄漏**（`teardown_vspace` 确有
/// `vspace.remove`），故仍按其设计意图扩容到 128。
///
/// **阶段 5 片 C 扩容 128 → 144**：加入 tty 服务后，C 探针创建前的实测逻辑映射条目为 **126**，
/// 其 4 页探测映射需要 130 > 128，`memseg_map` 以 `CapacityExceeded`（errno `ENOENT`）失败，
/// 表现为管理器无法创建 C 探针。按该常量注明的设计意图（与 `MAX_CAPABILITY_SLOTS = 144`
/// 对齐）扩容；计数为真实增长，非泄漏。
///
/// **M3 扩容 144 → 192**：C 探针改用静态 musl 后，ELF 代码段 10 页、可写段 2 个、入口栈
/// 8 页（musl 启动 + `snprintf` 栈用量超过 4 页），创建期逻辑映射条目越过 144
/// （`CapacityExceeded`）。这是真实增长，非泄漏；容量证据随 M3 重测。
///
/// **M3b 扩容 192 → 256**：mallocng 的匿名内存经 `memseg_map` 逐页计入本视图——16 页 brk
/// 区加上一次 140000 字节（35 页）的独立 mmap，峰值已超过 M3 余量。单次匿名映射上限仍是
/// `MAX_SEGMENT_FRAMES` 页；扩容量而非放宽任何检查。
///
/// **M4 扩容 256 → 320**：C 探针链接 `printf`/`fflush` 后，服务映像段的总页数从 91 增至 97，
/// 且逐页计入 init 的逻辑映射；init 早期自测在 256 下 `memseg_map` 触顶后无 Ready 任务。
/// 按既有先例扩展并照实重测，未放宽任何容量检查。
///
/// **M9 扩容 320 → 384**：C 任务堆从 64 页扩到 96 页（sbase `ls` 的 64 KiB visited 表），
/// 同一 Segment 的映射条目增加 32；VFS 探针的 130 页映像段 + 104 页栈/堆仍可容纳。
/// 这是真实增长而非放宽检查；`memseg_map` 的容量判定保持 `>` 语义。
///
/// **7-A 扩容 2048 → 2560**：崩溃隔离镜像（mode 4）在五次 Store 替换（每次重建重挂
/// 代码/数据段与监督者派生段副本）加默认 C 客户端会话后，Linux 侧 guest 装载前的
/// 实测逻辑映射条目为 **1648**；busybox `cat` 映像 + 栈共 **534** 页，`check_exec`
/// 的 `2048 - (1648 - 1) = 401 < 534` 触顶。五次替换是场景设计行为，计数为真实
/// 增长而非泄漏（`teardown_vspace` 确有 `vspace.remove`）；按既有先例扩容，未放宽
/// 任何单类容量检查。`fork_tx` 的叶快照与 `MAX_DEFERRED_FRAMES` 随常量联动。
// Fork duplicates logical mappings while physical read-only/COW pages remain
// shared. Include the base services, parent, child and replacement exec image.
// S6-M2: source plus old/new large images and base services remain bounded.
pub const MAX_VSPACE_ENTRIES: usize = 2560;

/// SPEC-091：arena 区段数。内核只构造一个 `BootstrapState`（1 段），host 单测并行构造多个 state。
#[cfg(not(test))]
const VSPACE_REGIONS: usize = 1;
#[cfg(test)]
const VSPACE_REGIONS: usize = 512;

/// SPEC-091：vspace 条目存储——与 `BootstrapState` 解耦。
///
/// 移出理由同 SPEC-074（审计）/ SPEC-081（Namespace）：`BootstrapState` 已贴 13 KiB 软守卫
/// （余量仅 72 B），而内联的 `[Option<VspaceEntry>; 44]` = 1408 B 是其中较大一块。移入静态 arena
/// 后结构体缩小，且容量不再占结构体空间——多端点服务切片据此把上限提到 64。
static VSPACE_ARENA: crate::arena::Arena<VspaceEntry, MAX_VSPACE_ENTRIES, VSPACE_REGIONS> =
    crate::arena::Arena::new();

/// S2-D3：每 Task 的逻辑 vspace 视图。条目内容在 [`VSPACE_ARENA`] 里按实例分段，结构体内只留
/// 区段句柄与计数。
#[derive(Clone, Copy)]
pub struct TaskVspaceTable {
    slice: crate::arena::ArenaSlice,
    count: usize,
}

impl core::fmt::Debug for TaskVspaceTable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TaskVspaceTable")
            .field("region", &self.slice.region())
            .field("count", &self.count)
            .finish()
    }
}

impl PartialEq for TaskVspaceTable {
    fn eq(&self, other: &Self) -> bool {
        self.slice == other.slice && self.count == other.count
    }
}

impl Eq for TaskVspaceTable {}

impl TaskVspaceTable {
    /// 在 arena 里为本实例领一段并返回空表（段耗尽即确定性 panic，见 [`crate::arena::Arena::claim`]）。
    fn empty() -> Self {
        Self {
            slice: VSPACE_ARENA.claim(),
            count: 0,
        }
    }

    /// 条目数（等价于旧的内联 `count` 字段）。
    pub fn count(&self) -> usize {
        self.count
    }

    /// 第 `index` 槽的副本；越界或空槽返回 `None`。
    fn entry(&self, index: usize) -> Option<VspaceEntry> {
        VSPACE_ARENA.get(self.slice, index)
    }

    fn find(&self, task_id: u32, va: u64) -> Option<VspaceEntry> {
        VSPACE_ARENA.find_in_prefix(self.slice, self.count, |entry| {
            entry.task_id.get() == task_id && entry.va == va
        })
    }

    /// 按序遍历条目（值拷贝，不借出 arena 内部）。
    fn for_each_entry(&self, mut visit: impl FnMut(&VspaceEntry)) {
        let mut index = 0;
        while index < self.count {
            if let Some(entry) = self.entry(index) {
                visit(&entry);
            }
            index += 1;
        }
    }

    /// M17b：把 `from` 的映射条目复制给 `to`（fork 子进程的模型视图）。
    fn clone_entries_for(&mut self, from: u32, to: u32) -> Result<(), MemsegError> {
        let count = self.count;
        let mut needed = 0;
        self.for_each_entry(|entry| needed += usize::from(entry.task_id.get() == from));
        if needed > MAX_VSPACE_ENTRIES - count {
            return Err(MemsegError::CapacityExceeded);
        }
        let mut index = 0;
        while index < count {
            if let Some(entry) = self
                .entry(index)
                .filter(|entry| entry.task_id.get() == from)
            {
                self.insert(VspaceEntry {
                    task_id: core::num::NonZeroU32::new(to).expect("task id nonzero"),
                    ..entry
                })?;
            }
            index += 1;
        }
        Ok(())
    }

    /// SPEC-107：该任务的**首个**映射 VA（无则 `None`）。供销毁路径「找到一个、拆一个」的滚动
    /// 循环使用——免去 `[u64; MAX_VSPACE_ENTRIES]` 栈快照随容量常量放大内核栈占用。
    fn first_mapping(&self, task_id: u32) -> Option<u64> {
        VSPACE_ARENA
            .find_in_prefix(self.slice, self.count, |entry| {
                entry.task_id.get() == task_id
            })
            .map(|entry| entry.va)
    }

    fn insert(&mut self, entry: VspaceEntry) -> Result<(), MemsegError> {
        if self.count == MAX_VSPACE_ENTRIES {
            return Err(MemsegError::CapacityExceeded);
        }
        VSPACE_ARENA.set(self.slice, self.count, Some(entry));
        self.count += 1;
        Ok(())
    }

    fn remove(&mut self, task_id: u32, va: u64) -> Option<VspaceEntry> {
        let entry = VSPACE_ARENA.remove_in_prefix(self.slice, self.count, |entry| {
            entry.task_id.get() == task_id && entry.va == va
        })?;
        self.count -= 1;
        Some(entry)
    }

    fn references_segment(&self, seg_id: u32) -> bool {
        VSPACE_ARENA
            .find_in_prefix(self.slice, self.count, |entry| entry.seg_id == seg_id)
            .is_some()
    }

    /// §7.4：把已存在条目的 `access` 原位改写（Segment 与 offset 不变）。
    ///
    /// 前置由调用方先行验证；找不到条目返回 `false` 且不改动。
    fn set_access(&mut self, task_id: u32, va: u64, access: Rights) -> bool {
        let mut index = 0;
        while index < self.count {
            if let Some(entry) = self.entry(index)
                && entry.task_id.get() == task_id
                && entry.va == va
            {
                VSPACE_ARENA.set(self.slice, index, Some(VspaceEntry { access, ..entry }));
                return true;
            }
            index += 1;
        }
        false
    }
}

/// S2-D3：`memseg_*` 的失败原因（对齐 §7.1~§7.4 的错误名）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemsegError {
    ZeroSize,
    InvalidAccess,
    NoMemory,
    MalformedHandle,
    NoSuchCapability,
    StaleHandle,
    NotInstalled,
    NotHolder,
    MissingRight,
    MissingMapRight,
    RightsExceeded,
    WrongRightType,
    TargetDead,
    /// COSIR §7.3/§7.4：`task_cap` 未指向有效 Task，或目标不是 CPU Task。
    InvalidTask,
    OutOfBounds,
    Overlap,
    EntryMapping,
    NotMapped,
    StillMapped,
    CapacityExceeded,
    AuditFull,
}

/// §5.4：Namespace 对象。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamespaceObject {
    pub id: u32,
    pub creator: u32,
    /// §5.4/§14 步骤 3：所属节点（单节点细化层恒为 [`LOCAL_NODE`]）。
    pub node: u32,
    /// 当前活动条目数（条目内容在 [`NsEntryTable`] 承载）。
    pub entries: usize,
}

/// SPEC-081：Namespace 条目存储。
///
/// 与 [`AuditLog`] 同构：内容在静态 arena（[`NS_ARENA`]）里按实例分段，结构体内只留一个
/// 区段句柄——`BootstrapState` 已贴 13 KiB 守卫，**不得内联**。
#[derive(Clone, Copy)]
pub struct NsEntryTable {
    slice: crate::arena::ArenaSlice,
}

impl core::fmt::Debug for NsEntryTable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NsEntryTable")
            .field("region", &self.slice.region())
            .field("count", &self.count())
            .finish()
    }
}

impl PartialEq for NsEntryTable {
    fn eq(&self, other: &Self) -> bool {
        self.slice == other.slice
    }
}

impl Eq for NsEntryTable {}

static NS_ARENA: crate::arena::Arena<NsEntry, MAX_NS_ENTRIES, NS_REGIONS> =
    crate::arena::Arena::new();

impl NsEntryTable {
    /// 在 arena 里为本实例领一段（段耗尽即确定性 panic，见 [`crate::arena::Arena::claim`]）。
    fn claim() -> Self {
        Self {
            slice: NS_ARENA.claim(),
        }
    }

    /// 当前条目数（线性扫描；条目上限 16，代价可忽略）。
    pub fn count(&self) -> usize {
        let mut count = 0;
        let mut index = 0;
        while index < MAX_NS_ENTRIES {
            if NS_ARENA.get(self.slice, index).is_some() {
                count += 1;
            }
            index += 1;
        }
        count
    }

    /// 是否存在条目（用于「条目全清空后才能销毁 Namespace」之类的判定）。
    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// `ns` 内的条目数。
    pub fn count_in(&self, ns: u32) -> usize {
        let mut count = 0;
        self.for_each(|entry| {
            if entry.ns == ns {
                count += 1;
            }
        });
        count
    }

    /// 第一个空槽（满则 `None`）。
    fn free_slot(&self) -> Option<usize> {
        let mut index = 0;
        while index < MAX_NS_ENTRIES {
            if NS_ARENA.get(self.slice, index).is_none() {
                return Some(index);
            }
            index += 1;
        }
        None
    }

    fn store(&self, index: usize, entry: NsEntry) {
        NS_ARENA.set(self.slice, index, Some(entry));
    }

    fn clear(&self, index: usize) {
        NS_ARENA.set(self.slice, index, None);
    }

    /// 按序遍历条目（值拷贝，不借出 arena 内部）。
    pub fn for_each(&self, mut visit: impl FnMut(NsEntry)) {
        let mut index = 0;
        while index < MAX_NS_ENTRIES {
            if let Some(entry) = NS_ARENA.get(self.slice, index) {
                visit(entry);
            }
            index += 1;
        }
    }

    /// 在 `ns` 内精确查找路径为 `path` 的条目。
    pub fn find_in(&self, ns: u32, path: &Path) -> Option<(usize, NsEntry)> {
        let mut found = None;
        let mut index = 0;
        while index < MAX_NS_ENTRIES {
            if let Some(entry) = NS_ARENA
                .get(self.slice, index)
                .filter(|entry| entry.ns == ns && entry.path == *path)
            {
                found = Some((index, entry));
                break;
            }
            index += 1;
        }
        found
    }

    /// 按 Capability 反查条目（位置 `InNamespace(ns)` 的具体路径由它给出）。
    pub fn find_by_cap(&self, cap: Handle) -> Option<NsEntry> {
        let mut found = None;
        let mut index = 0;
        while index < MAX_NS_ENTRIES {
            if let Some(entry) = NS_ARENA
                .get(self.slice, index)
                .filter(|entry| entry.cap == cap)
            {
                found = Some(entry);
                break;
            }
            index += 1;
        }
        found
    }

    /// `ns` 内是否存在「`path` 的终端祖先」——即某条目的路径严格前缀于 `path`（§11.1 约束 3）。
    pub fn has_terminal_ancestor(&self, ns: u32, path: &Path) -> bool {
        let mut found = false;
        self.for_each(|entry| {
            if entry.ns == ns && entry.path.strict_prefix_of(path) {
                found = true;
            }
        });
        found
    }

    /// `ns` 内是否存在「`path` 的后代条目」——即某条目的路径以 `path` 为严格前缀（§11.1 约束 3）。
    pub fn has_descendant(&self, ns: u32, path: &Path) -> bool {
        let mut found = false;
        self.for_each(|entry| {
            if entry.ns == ns && path.strict_prefix_of(&entry.path) {
                found = true;
            }
        });
        found
    }

    /// `ns` 内沿 `Mount` 边可直达的 Namespace id（供 `ns_mount` 的环检测 DFS）。
    pub fn mount_targets(&self, ns: u32, mut visit: impl FnMut(u32)) {
        self.for_each(|entry| {
            if entry.ns == ns && entry.kind == NsEntryKind::Mount {
                visit(entry.target_ns);
            }
        });
    }

    /// 删除 `ns` 内的全部条目并返回被删除条目数（`ns_destroy` 与测试用）。
    pub fn clear_namespace(&self, ns: u32) -> usize {
        let mut removed = 0;
        let mut index = 0;
        while index < MAX_NS_ENTRIES {
            let matched = NS_ARENA
                .get(self.slice, index)
                .is_some_and(|entry| entry.ns == ns);
            if matched {
                self.clear(index);
                removed += 1;
            }
            index += 1;
        }
        removed
    }
}

/// SPEC-081 / §11：Namespace 路径操作的失败域。
///
/// 前 15 个与规范 §11.2–§11.8 列出的错误名一一对应；末两个是实现层的资源可用性失败
/// （§6.2 明确排除在抽象层失败之外）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NsError {
    /// §6.1 Actor 约束：调用者不是活动 Task。
    InvalidCaller,
    /// `cap` 不是有效 CapId（§11.3/§11.5 的 `InvalidCap`）。
    InvalidCap,
    /// 目标不是活动 Namespace（含目标已销毁）。
    InvalidNamespace,
    /// 缺少指定权限（§11.3–§11.8 的 `MissingRight`）。
    MissingRight(Right),
    /// 调用者未持有该 Capability（§11.3/§11.5/§11.8 的 `NotHeld`）。
    NotHeld,
    /// `ns_bind` 的 `cap` 目标对象已销毁（`usable` 失败）。
    TargetDead,
    /// `ns_resolve` 遇到已销毁的挂载目标（§11.7 的 `MountTargetDead`）。
    MountTargetDead,
    /// 是活动 Task 的结构性根 Namespace（§11.8 的 `StructuralCap`）。
    StructuralCap,
    /// 父项不可被派生（缺 `NsResolve`/`Derive`，§11.5/§11.7 的 `NotDelegable`）。
    NotDelegable,
    /// 新增 `destination → source` 边会形成 Mount 环（§11.5 的 `MountCycle`）。
    MountCycle,
    /// 路径未精确指向预期条目（§11.4/§11.6 的 `NotFound`）。
    NotFound,
    /// `Bound` 之后仍有剩余分量（§11.7 的 `NotDirectory`）。
    NotDirectory,
    /// 路径存在终端祖先、同名条目或后代条目（§11.1 约束 3 的 `Overlap`）。
    Overlap,
    /// 请求权限不是父权限的子集（§11.7 的 `RightsExceeded`）。
    RightsExceeded,
    /// 请求权限对目标对象类型非法。
    WrongRightType,
    /// 实现层：槽位/对象/条目容量耗尽（§6.2 排除项）。
    CapacityExceeded,
    /// 实现层：审计容量耗尽（§6.2 排除项）。
    AuditFull,
}

/// SPEC-081：Namespace 路径操作被拒绝的**实现层计数**（供 `namespace_ready` 见证）。
///
/// 失败不改变抽象状态（§6.2），故这些计数不进审计日志——它们只是本切片的观测记录。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NsRejects {
    pub cycles: u32,
    pub overlaps: u32,
    pub non_directory: u32,
    pub invalid_path: u32,
}

/// M15b / COSIR Process 提案：活动 Process 上限（= MAX_TASKS）。
pub const MAX_PROCESSES: usize = MAX_TASKS;

/// M15b：Process 是线程组（共享地址空间/fd/cwd 的用户态概念），调度单元仍是 Task。
/// wait status distinguishes ordinary exit from signal termination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessExit {
    Exited(u8),
    Signaled(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessTermination {
    pub leader: u32,
    pub members: u32,
    pub wakes: WaitWake,
    pub parent: Option<u32>,
    pub cookie: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: u32,
    pub creator: u32,
    /// 线程组的能力空间代表（leader Task id）；同组线程共享 holder。
    pub leader: u32,
    /// Process 的能力空间代表；fork 子有独立空间，同 Process 的线程共享它。
    pub cap_space: u32,
    /// Immutable group for Process-family upcalls; independent services get distinct groups.
    pub upcall_group: u64,
    /// M17：父进程（fork 建立；init 为 None）。
    pub parent: Option<u32>,
    pub forked: bool,
    /// M17：退出状态（wait4 读取；None = 未退出）。
    pub exit_status: Option<ProcessExit>,
    /// M17b：等待本进程退出的父 Task（位图，task id ≤ 31）。
    pub waiters: u32,
    pub waiter_count: usize,
    /// 线程位图（task id 1..=MAX_TASKS；紧凑表示以守住 `BootstrapState` 栈预算）。
    pub threads: u32,
    pub thread_count: usize,
    pub exit: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessTable {
    pub entries: [Option<Process>; MAX_PROCESSES],
    pub count: usize,
}

impl ProcessTable {
    const fn empty() -> Self {
        Self {
            entries: [None; MAX_PROCESSES],
            count: 0,
        }
    }

    pub fn find(&self, id: u32) -> Option<&Process> {
        self.entries
            .iter()
            .flatten()
            .find(|process| process.id == id)
    }

    fn find_mut(&mut self, id: u32) -> Option<&mut Process> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|process| process.id == id)
    }

    fn next_id(&self) -> u32 {
        self.entries
            .iter()
            .flatten()
            .map(|process| process.id + 1)
            .max()
            .unwrap_or(0)
    }

    fn insert(&mut self, process: Process) -> bool {
        if let Some(slot) = self.entries.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(process);
            self.count += 1;
            true
        } else {
            false
        }
    }

    fn remove(&mut self, id: u32) -> Option<Process> {
        for slot in self.entries.iter_mut() {
            if slot.is_some_and(|process| process.id == id) {
                let process = slot.take();
                self.count -= 1;
                return process;
            }
        }
        None
    }
}

/// Public wait quota remains independent of attach-time completion reservations.
pub const MAX_PUBLIC_WAIT_OBJECTS: usize = 32;
/// S6-M1: at most 64 client waits plus 16 service waits, stored in the arena.
pub const MAX_COMPLETION_WAITS: usize = 80;
pub const MAX_WAIT_OBJECTS: usize = MAX_PUBLIC_WAIT_OBJECTS + MAX_COMPLETION_WAITS;
/// COSIR §21.1.1：根 WaitObject Capability 的权限集。
pub const WAIT_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::WaitWait,
    Right::WaitSignal,
    Right::WaitDestroy,
]);

/// COSIR §5.6 / §21：等待对象。语义中立，只维护 generation 与（后续切片的）等待者。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitObject {
    pub id: u32,
    pub creator: u32,
    pub generation: u64,
    pub waiters: [Option<u32>; MAX_WAITERS],
    pub waiter_count: usize,
    /// Full Task cookie; private completion objects have no public authority.
    completion_owner: Option<u64>,
}

/// 每个 WaitObject 的等待者上限（与 MAX_TASKS 对齐的保守值）。
pub const MAX_WAITERS: usize = MAX_TASKS;

static WAIT_ARENA: crate::arena::Arena<WaitObject, MAX_WAIT_OBJECTS, VSPACE_REGIONS> =
    crate::arena::Arena::new();
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitObjectTable {
    slice: crate::arena::ArenaSlice,
    pub count: usize,
    next_id: u64,
}
impl WaitObjectTable {
    fn empty() -> Self {
        Self {
            slice: WAIT_ARENA.claim(),
            count: 0,
            next_id: 0,
        }
    }
    fn iter(&self) -> impl Iterator<Item = WaitObject> + '_ {
        (0..MAX_WAIT_OBJECTS).filter_map(|index| WAIT_ARENA.get(self.slice, index))
    }
    pub fn find(&self, id: u32) -> Option<WaitObject> {
        self.iter().find(|object| object.id == id)
    }
    fn write(&self, object: WaitObject) {
        let index = (0..MAX_WAIT_OBJECTS)
            .find(|&index| {
                WAIT_ARENA
                    .get(self.slice, index)
                    .is_some_and(|o| o.id == object.id)
            })
            .expect("live wait object");
        WAIT_ARENA.set(self.slice, index, Some(object));
    }
    fn next_id(&self) -> Option<u32> {
        u32::try_from(self.next_id).ok()
    }
    fn insert(&mut self, object: WaitObject) -> bool {
        let Some(index) =
            (0..MAX_WAIT_OBJECTS).find(|&index| WAIT_ARENA.get(self.slice, index).is_none())
        else {
            return false;
        };
        WAIT_ARENA.set(self.slice, index, Some(object));
        self.count += 1;
        self.next_id += 1;
        true
    }
    fn remove(&mut self, id: u32) -> Option<WaitObject> {
        let index = (0..MAX_WAIT_OBJECTS).find(|&index| {
            WAIT_ARENA
                .get(self.slice, index)
                .is_some_and(|o| o.id == id)
        })?;
        let old = WAIT_ARENA.get(self.slice, index);
        WAIT_ARENA.set(self.slice, index, None);
        self.count -= 1;
        old
    }
}

/// 一次唤醒操作波及的 Task 与结果（≤ 一个对象的等待者上限）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitWake {
    pub tasks: [Option<(u32, WaitResultCode)>; MAX_WAITERS],
    pub count: usize,
}

impl WaitWake {
    const fn empty() -> Self {
        Self {
            tasks: [None; MAX_WAITERS],
            count: 0,
        }
    }

    fn push(&mut self, task: u32, result: WaitResultCode) {
        if self.count < MAX_WAITERS {
            self.tasks[self.count] = Some((task, result));
            self.count += 1;
        }
    }
}

/// `signal_object` 的结果：新 generation 与被唤醒的 Task。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalOutcome {
    pub generation: u64,
    pub wakes: WaitWake,
}

/// M17b：wait4 的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait4Outcome {
    Exited(i64, ProcessExit),
    None,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait4Error {
    EChild,
}

/// M15b-2：线程创建的失败名。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadError {
    InvalidCaller,
    InvalidEntry,
    InvalidStack,
    CapacityExceeded,
    AuditFull,
    /// M17b：多线程进程不能 fork（返回 EAGAIN）。
    Busy,
}

/// COSIR §21.1/§21.2 的失败名。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitError {
    InvalidCaller,
    InvalidCap,
    InvalidWaitObject,
    NotHeld,
    MissingRight(Right),
    TargetDead,
    CapacityExceeded,
    AuditFull,
    DuplicateWaitObject,
    InvalidGeneration,
    /// M15a-1：需要阻塞，但阻塞路径尚未实现（syscall 映射为 `EAGAIN`）。
    WouldBlock,
}

/// `wait_objects` 的立即结果；阻塞路径在后续切片返回 `WouldBlock`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    Satisfied,
    TimedOut,
    /// 已登记为 BlockedWait；调用方保存帧并切走。
    Blocked,
}

/// SPEC-082 / §5.5：Timer 的取消原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerCancelReason {
    ByTask(u32),
    RecipientDestroyed,
}

/// SPEC-082 / §5.5：`TimerState`。Timer 是一次性的——`Fired` 与 `Cancelled` 都不回到 `Pending`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerState {
    Pending {
        deadline: Instant,
        recipient: u32,
    },
    Fired {
        deadline: Instant,
        recipient: u32,
        fired_at: Instant,
        /// §10.6：本 Timer 对应的唯一通知 `MsgId`（`TimerFired` 与 `MessageSent` 的交汇点）。
        notification: u32,
    },
    Cancelled {
        deadline: Instant,
        recipient: u32,
        reason: TimerCancelReason,
    },
}

impl TimerState {
    pub const fn deadline(&self) -> Instant {
        match self {
            TimerState::Pending { deadline, .. }
            | TimerState::Fired { deadline, .. }
            | TimerState::Cancelled { deadline, .. } => *deadline,
        }
    }

    pub const fn recipient(&self) -> u32 {
        match self {
            TimerState::Pending { recipient, .. }
            | TimerState::Fired { recipient, .. }
            | TimerState::Cancelled { recipient, .. } => *recipient,
        }
    }

    pub const fn is_pending(&self) -> bool {
        matches!(self, TimerState::Pending { .. })
    }

    pub const fn is_fired(&self) -> bool {
        matches!(self, TimerState::Fired { .. })
    }

    pub const fn is_cancelled(&self) -> bool {
        matches!(self, TimerState::Cancelled { .. })
    }
}

/// SPEC-113 / §15：设备的授权范围。DG-7-1c 增加 MMIO 窗口；IRQ 行保留既有来源。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceRange {
    IoPort { base: u16, count: u16 },
    Mmio { base: u64, len: u64 },
    Irq { line: u8, source: u32 },
}

/// SPEC-113 / §15：活动设备对象（种类由 [`DeviceObject::range`] 推出）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceObject {
    pub id: u32,
    pub creator: u32,
    pub range: DeviceRange,
}

impl DeviceObject {
    /// §15：设备种类（审计与能力引用共用）。
    pub fn kind(self) -> DeviceKind {
        match self.range {
            DeviceRange::IoPort { .. } => DeviceKind::IoPortRange,
            DeviceRange::Mmio { .. } => DeviceKind::MmioRegion,
            DeviceRange::Irq { .. } => DeviceKind::InterruptLine,
        }
    }

    /// §15.5：端口 `port` 是否落在本设备的授权区间 `[base, base + count)` 内。
    /// 区间按 u32 计算，避免 `base + count` 在 u16 上回绕。
    pub fn covers(self, port: u16) -> bool {
        match self.range {
            DeviceRange::IoPort { base, count } => {
                let port = port as u32;
                let base = base as u32;
                port >= base && port < base + count as u32
            }
            _ => false,
        }
    }

    /// DG-7-1c：整个 `[base, base + len)` 是否落在本设备的 MMIO 窗口内。
    pub fn covers_mmio(self, base: u64, len: u64) -> bool {
        match self.range {
            DeviceRange::Mmio {
                base: window,
                len: window_len,
            } => {
                len != 0
                    && base >= window
                    && base
                        .checked_add(len)
                        .is_some_and(|end| end <= window.saturating_add(window_len))
            }
            _ => false,
        }
    }

    /// IRQ 设备的 `(line, source)`；其它种类返回 `None`。
    pub fn irq(self) -> Option<(u8, u32)> {
        match self.range {
            DeviceRange::Irq { line, source } => Some((line, source)),
            _ => None,
        }
    }
}

/// DG-7-1c：设备对象存储的 arena 区段数（与其它表同一模式；host 测试并行构造多个 state）。
#[cfg(not(test))]
const DEVICE_REGIONS: usize = 1;
#[cfg(test)]
const DEVICE_REGIONS: usize = 512;

/// 设备对象移出 `BootstrapState`，为 [`DeviceRange`] 与后续映射记录留空间。
static DEVICE_ARENA: crate::arena::Arena<DeviceObject, MAX_DEVICES, DEVICE_REGIONS> =
    crate::arena::Arena::new();

/// SPEC-113：活动设备表（固定容量；条目在 [`DEVICE_ARENA`]）。
#[derive(Clone, Copy)]
pub struct DeviceTable {
    slice: crate::arena::ArenaSlice,
    count: usize,
    next_id: u64,
}

impl core::fmt::Debug for DeviceTable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeviceTable")
            .field("region", &self.slice.region())
            .field("count", &self.count)
            .finish()
    }
}

impl PartialEq for DeviceTable {
    fn eq(&self, other: &Self) -> bool {
        self.slice == other.slice && self.count == other.count && self.next_id == other.next_id
    }
}

impl Eq for DeviceTable {}

impl DeviceTable {
    fn empty() -> Self {
        Self {
            slice: DEVICE_ARENA.claim(),
            count: 0,
            next_id: 1,
        }
    }

    pub fn find(&self, id: u32) -> Option<DeviceObject> {
        let mut found = None;
        for index in 0..self.count {
            if let Some(device) = DEVICE_ARENA.get(self.slice, index)
                && device.id == id
            {
                found = Some(device);
                break;
            }
        }
        found
    }

    fn next_id(&self) -> Option<u32> {
        u32::try_from(self.next_id).ok()
    }

    fn insert(&mut self, device: DeviceObject) -> bool {
        if self.count == MAX_DEVICES {
            return false;
        }
        DEVICE_ARENA.set(self.slice, self.count, Some(device));
        self.count += 1;
        self.next_id += 1;
        true
    }

    /// EXO-4A / §15.8：删除活动设备对象；返回是否找到并删除。
    fn remove(&mut self, id: u32) -> bool {
        let mut index = None;
        for cursor in 0..self.count {
            if DEVICE_ARENA
                .get(self.slice, cursor)
                .is_some_and(|device| device.id == id)
            {
                index = Some(cursor);
                break;
            }
        }
        let Some(index) = index else {
            return false;
        };
        for shift in index..self.count - 1 {
            DEVICE_ARENA.set(self.slice, shift, DEVICE_ARENA.get(self.slice, shift + 1));
        }
        DEVICE_ARENA.set(self.slice, self.count - 1, None);
        self.count = self.count.saturating_sub(1);
        true
    }
}

/// DG-7-1c：一条设备 MMIO 映射记录。`task` 是 vspace 属主（进程 leader）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmioMapping {
    pub task: u32,
    pub device_id: u32,
    pub va: u64,
    pub pages: u32,
}

/// 全局 MMIO 映射记录上限。
pub const MAX_MMIO_MAPPINGS: usize = 16;

#[cfg(not(test))]
const MMIO_REGIONS: usize = 1;
#[cfg(test)]
const MMIO_REGIONS: usize = 512;

static MMIO_ARENA: crate::arena::Arena<MmioMapping, MAX_MMIO_MAPPINGS, MMIO_REGIONS> =
    crate::arena::Arena::new();

/// DG-7-1c：活动 MMIO 映射记录（设备撤销、fork/exec 义务与任务退出清理的依据）。
#[derive(Clone, Copy)]
pub struct MmioMappings {
    slice: crate::arena::ArenaSlice,
    count: usize,
}

impl core::fmt::Debug for MmioMappings {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MmioMappings")
            .field("region", &self.slice.region())
            .field("count", &self.count)
            .finish()
    }
}

impl PartialEq for MmioMappings {
    fn eq(&self, other: &Self) -> bool {
        self.slice == other.slice && self.count == other.count
    }
}

impl Eq for MmioMappings {}

impl MmioMappings {
    fn empty() -> Self {
        Self {
            slice: MMIO_ARENA.claim(),
            count: 0,
        }
    }

    fn entry(&self, index: usize) -> Option<MmioMapping> {
        MMIO_ARENA.get(self.slice, index)
    }

    fn insert(&mut self, mapping: MmioMapping) -> bool {
        if self.count == MAX_MMIO_MAPPINGS {
            return false;
        }
        MMIO_ARENA.set(self.slice, self.count, Some(mapping));
        self.count += 1;
        true
    }

    fn find(&self, task: u32, va: u64) -> Option<MmioMapping> {
        let mut found = None;
        for index in 0..self.count {
            if let Some(mapping) = self.entry(index)
                && mapping.task == task
                && mapping.va == va
            {
                found = Some(mapping);
                break;
            }
        }
        found
    }

    fn remove(&mut self, task: u32, va: u64) -> Option<MmioMapping> {
        let mut index = None;
        for cursor in 0..self.count {
            if self
                .entry(cursor)
                .is_some_and(|mapping| mapping.task == task && mapping.va == va)
            {
                index = Some(cursor);
                break;
            }
        }
        let index = index?;
        let removed = self.entry(index);
        for shift in index..self.count - 1 {
            MMIO_ARENA.set(self.slice, shift, self.entry(shift + 1));
        }
        MMIO_ARENA.set(self.slice, self.count - 1, None);
        self.count -= 1;
        removed
    }

    /// 删除某任务的全部记录（任务销毁路径）。
    fn remove_task(&mut self, task: u32) {
        let mut write = 0;
        for read in 0..self.count {
            if let Some(mapping) = self.entry(read)
                && mapping.task != task
            {
                MMIO_ARENA.set(self.slice, write, Some(mapping));
                write += 1;
            }
        }
        for slot in write..self.count {
            MMIO_ARENA.set(self.slice, slot, None);
        }
        self.count = write;
    }

    fn any_for_task(&self, task: u32) -> bool {
        (0..self.count).any(|index| self.entry(index).is_some_and(|m| m.task == task))
    }

    fn any_for_device(&self, device_id: u32) -> bool {
        (0..self.count).any(|index| self.entry(index).is_some_and(|m| m.device_id == device_id))
    }

    /// `[va, va + len)` 是否与该任务的记录相交。
    fn overlaps(&self, task: u32, va: u64, len: u64) -> bool {
        let end = va.saturating_add(len);
        (0..self.count).any(|index| {
            self.entry(index).is_some_and(|mapping| {
                if mapping.task != task {
                    return false;
                }
                let span = u64::from(mapping.pages) * 4096;
                mapping.va < end && va < mapping.va.saturating_add(span)
            })
        })
    }
}

/// DG-7-2：DMA 缓冲方向（固定于登记时）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaDirection {
    /// 设备读取内存（缓冲区是设备输入）。
    ToDevice,
    /// 设备写入内存（缓冲区是设备输出）。
    FromDevice,
    /// 双向（显式选择，不隐式放宽）。
    Both,
}

impl DmaDirection {
    fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::ToDevice),
            1 => Some(Self::FromDevice),
            2 => Some(Self::Both),
            _ => None,
        }
    }
}

/// DG-7-2：一条 DMA 缓冲登记。无 IOMMU 平台直接暴露 guest physical 地址。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaRegistration {
    /// vspace 属主（任务销毁路径按此清理）。
    pub task: u32,
    pub seg_id: u32,
    /// 段内页偏移。
    pub offset: u64,
    pub pages: u32,
    pub phys: u64,
    pub direction: DmaDirection,
    /// 单调登记代次；重新登记同一区段发布新代次。
    pub epoch: u64,
}

/// 全局 DMA 登记上限。
/// 7-F：virtio-net 需要 6 条队列环页 + 2 页接收 + 2 页发送共 10 条固定登记，
/// 旧上限 8 不足以容纳真实的双队列网卡驱动；容量提升后仍逐条做归属/独占校验。
pub const MAX_DMA_REGISTRATIONS: usize = 16;

#[cfg(not(test))]
const DMA_REGIONS: usize = 1;
#[cfg(test)]
const DMA_REGIONS: usize = 512;

static DMA_ARENA: crate::arena::Arena<DmaRegistration, MAX_DMA_REGISTRATIONS, DMA_REGIONS> =
    crate::arena::Arena::new();

/// DG-7-2：活动 DMA 登记表（设备/驱动独占与任务退出清理的依据）。
#[derive(Clone, Copy)]
pub struct DmaRegistrations {
    slice: crate::arena::ArenaSlice,
    count: usize,
    next_epoch: u64,
}

impl core::fmt::Debug for DmaRegistrations {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DmaRegistrations")
            .field("region", &self.slice.region())
            .field("count", &self.count)
            .finish()
    }
}

impl PartialEq for DmaRegistrations {
    fn eq(&self, other: &Self) -> bool {
        self.slice == other.slice
            && self.count == other.count
            && self.next_epoch == other.next_epoch
    }
}

impl Eq for DmaRegistrations {}

impl DmaRegistrations {
    fn empty() -> Self {
        Self {
            slice: DMA_ARENA.claim(),
            count: 0,
            next_epoch: 1,
        }
    }

    fn entry(&self, index: usize) -> Option<DmaRegistration> {
        DMA_ARENA.get(self.slice, index)
    }

    fn insert(&mut self, mut registration: DmaRegistration) -> Option<DmaRegistration> {
        if self.count == MAX_DMA_REGISTRATIONS {
            return None;
        }
        registration.epoch = self.next_epoch;
        self.next_epoch += 1;
        DMA_ARENA.set(self.slice, self.count, Some(registration));
        self.count += 1;
        Some(registration)
    }

    fn find_segment(&self, task: u32, seg_id: u32) -> Option<DmaRegistration> {
        (0..self.count).find_map(|index| {
            self.entry(index)
                .filter(|registration| registration.task == task && registration.seg_id == seg_id)
        })
    }

    fn remove_segment(&mut self, task: u32, seg_id: u32) -> Option<DmaRegistration> {
        let index = (0..self.count).find(|&cursor| {
            self.entry(cursor).is_some_and(|registration| {
                registration.task == task && registration.seg_id == seg_id
            })
        })?;
        let removed = self.entry(index);
        for shift in index..self.count - 1 {
            DMA_ARENA.set(self.slice, shift, self.entry(shift + 1));
        }
        DMA_ARENA.set(self.slice, self.count - 1, None);
        self.count -= 1;
        removed
    }

    // No reset witness and no translation barrier: detach ownership but
    // keep frames pinned. Task IDs may be reused, the sentinel never is.
    fn quarantine_task(&mut self, task: u32) {
        for index in 0..self.count {
            if let Some(mut registration) = self.entry(index)
                && registration.task == task
            {
                registration.task = u32::MAX;
                DMA_ARENA.set(self.slice, index, Some(registration));
            }
        }
    }

    fn any_for_segment(&self, seg_id: u32) -> bool {
        (0..self.count).any(|index| self.entry(index).is_some_and(|r| r.seg_id == seg_id))
    }

    fn remove_task(&mut self, task: u32) {
        let mut write = 0;
        for read in 0..self.count {
            if let Some(registration) = self.entry(read)
                && registration.task != task
            {
                DMA_ARENA.set(self.slice, write, Some(registration));
                write += 1;
            }
        }
        for slot in write..self.count {
            DMA_ARENA.set(self.slice, slot, None);
        }
        self.count = write;
    }
}

/// DG-7-2：DMA 登记失败域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaError {
    InvalidCaller,
    NotAuthorized,
    NoSuchCapability,
    TargetDead,
    InvalidDirection,
    InvalidRange,
    /// 区段不是物理连续。
    NotContiguous,
    AlreadyRegistered,
    NotRegistered,
    CapacityExceeded,
}

/// SPEC-082 / §5.5：`Timer { creator, state }`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerObject {
    pub id: u32,
    pub creator: u32,
    pub state: TimerState,
}

/// SPEC-082：活动 Timer 表（固定容量）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerTable {
    pub entries: [Option<TimerObject>; MAX_TIMERS],
    pub count: usize,
    next_id: u64,
}

impl TimerTable {
    pub const fn empty() -> Self {
        Self {
            entries: [None; MAX_TIMERS],
            count: 0,
            next_id: 1,
        }
    }

    pub fn find(&self, id: u32) -> Option<&TimerObject> {
        self.entries.iter().flatten().find(|timer| timer.id == id)
    }

    fn find_mut(&mut self, id: u32) -> Option<&mut TimerObject> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|timer| timer.id == id)
    }

    /// Opaque IDs never name a later object after destruction.
    fn next_id(&self) -> Option<u32> {
        u32::try_from(self.next_id).ok()
    }

    fn insert(&mut self, timer: TimerObject) -> bool {
        let Some(slot) = self.entries.iter_mut().find(|slot| slot.is_none()) else {
            return false;
        };
        *slot = Some(timer);
        self.count += 1;
        self.next_id += 1;
        true
    }

    /// 从活动表删除并返回被删除的对象（§8.2 步骤 5 / §10.5 用）。
    fn remove(&mut self, id: u32) -> Option<TimerObject> {
        let slot = self
            .entries
            .iter_mut()
            .find(|slot| slot.is_some_and(|timer| timer.id == id))?;
        let removed = slot.take();
        if removed.is_some() {
            self.count -= 1;
        }
        removed
    }

    /// 按 `(deadline, id)` 稳定序收集全部 `Pending` 且已到期的 Timer id。
    fn due_pending(&self, now: Instant) -> [Option<u32>; MAX_TIMERS] {
        let mut due = [None; MAX_TIMERS];
        let mut count = 0;
        // 选择排序式的稳定收集：反复取「最小 (deadline, id)」的未收集项。
        let mut taken = [false; MAX_TIMERS];
        loop {
            let mut best: Option<(usize, Instant, u32)> = None;
            for (index, timer) in self.entries.iter().enumerate() {
                let Some(timer) = timer else { continue };
                if taken[index] || !timer.state.is_pending() || timer.state.deadline() > now {
                    continue;
                }
                let key = (timer.state.deadline(), timer.id);
                let better = match best {
                    None => true,
                    Some((_, deadline, id)) => key < (deadline, id),
                };
                if better {
                    best = Some((index, key.0, key.1));
                }
            }
            let Some((index, _, id)) = best else { break };
            taken[index] = true;
            due[count] = Some(id);
            count += 1;
            if count == MAX_TIMERS {
                break;
            }
        }
        due
    }
}

/// SPEC-082：`timer_cancel` 的状态返回（§10.4 明示 `AlreadyFired`/`AlreadyCancelled` **不是**失败）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerCancelOutcome {
    Cancelled,
    AlreadyFired,
    AlreadyCancelled,
}

/// SPEC-082 / §10：Timer 操作的失败域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerError {
    /// §6.1 Actor 约束：调用者不是活动 Task。
    InvalidCaller,
    /// `cap` 不是有效 CapId。
    InvalidCap,
    /// §10.4/§10.5 的 `InvalidTimer`：`cap` 不指向有效 Timer。
    InvalidTimer,
    /// 不在 `HeldBy(caller)`。
    NotHeld,
    /// 缺少指定权限。
    MissingRight(Right),
    /// §10.3 的 `InvalidTime`：`new_now < now`（违反时间单调性）。
    InvalidTime,
    /// 实现层：Timer 表或槽位容量耗尽（§6.2 排除项）。
    CapacityExceeded,
    /// 实现层：审计容量耗尽（§6.2 排除项）。
    AuditFull,
}

/// SPEC-113 / §15：设备操作的失败域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceError {
    /// §6.1 Actor 约束：调用者不是活动 Task。
    InvalidCaller,
    /// DG-7-1c-d：调用者不是 boot 服务映像的执行体，不得铸设备窗口。
    NotAuthorized,
    /// `cap` 不是有效 CapId。
    InvalidCap,
    /// `cap` 不指向 Device。
    NotADevice,
    /// `cap` 指向的 Device 已不存在。
    DeadDevice,
    /// 不在 `HeldBy(caller)`。
    NotHeld,
    /// 缺少指定权限。
    MissingRight(Right),
    /// §15.5：端口落在设备授权区间之外（受控 I/O 路径的核心拒绝分支）。
    PortOutOfRange,
    /// §15.5：访问宽度不是 1 或 4 字节（DG-7-1b）。
    InvalidWidth,
    /// §15.5 构造约束：`port_count == 0`。
    EmptyRange,
    /// DG-7-1c：MMIO 窗口非零长度、4 KiB 对齐或地址加长度溢出。
    InvalidRange,
    /// DG-7-1c：仍有 MMIO 映射引用该设备，撤销前须解除映射。
    Busy,
    Overlap,
    /// 实现层：设备表或槽位容量耗尽（§6.2 排除项）。
    CapacityExceeded,
    /// 实现层：审计容量耗尽（§6.2 排除项）。
    AuditFull,
}

/// SPEC-082：Timer 的实现层计数（失败/状态返回不产生审计事件，故单列）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimerStats {
    /// `deadline ≤ now` 而在 `timer_set` 的同一原子操作内立即触发者（S3-D4）。
    pub immediate_fired: u32,
    /// `timer_cancel` 得到 `AlreadyCancelled` 的次数（§10.4 的状态返回）。
    pub already_cancelled: u32,
    /// `timer_cancel` 得到 `AlreadyFired` 的次数。
    pub already_fired: u32,
    /// 用户显式 `timer_destroy` 成功的次数（审计里的 `ObjectDestroyed` 不区分对象类型，
    /// 故本计数单列）。
    pub destroyed: u32,
}

/// SPEC-082：`timer_ready` 见证的计数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimerAudit {
    pub now: u64,
    pub timers: u32,
    pub sets: u32,
    pub fired: u32,
    pub cancelled: u32,
    pub destroyed: u32,
    /// 其中 `deadline ≤ now` 而**在同一原子操作内**立即触发者（S3-D4）。
    pub immediate_fired: u32,
    /// `timer_cancel` 得到 `AlreadyCancelled` 的次数（状态返回，不产生新事件）。
    pub already_cancelled: u32,
    /// 每个 Fired Timer 都恰有一条 `TimerFired` 且恰有一条同 `MsgId` 的 `MessageSent`（S3-X2）。
    pub exactly_once_ok: u32,
}

/// SPEC-081：`namespace_ready` 见证的计数（活动对象 + 审计事件 + 拒绝计数）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NamespaceAudit {
    pub namespaces: u32,
    pub entries: u32,
    pub binds: u32,
    pub unbinds: u32,
    pub mounts: u32,
    pub unmounts: u32,
    pub resolves: u32,
    pub cycles_rejected: u32,
    pub overlaps_rejected: u32,
    pub non_directory_rejected: u32,
    pub invalid_path_rejected: u32,
    /// 成功执行过环检测并判定无环的挂载次数（每次成功 `ns_mount` 一次）。
    pub acyclic_ok: u32,
}

/// 切片 P：初始 Authority 的阶段末见证（供 `authority_ready` 事件使用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootstrapRecord {
    pub caps: u32,
    pub segments: u32,
    pub namespaces: u32,
    pub booted: bool,
    /// §14 步骤 8：bootstrap 完成时 init 状态为 `Ready`。
    pub initial_status_ready: bool,
    /// §14 前置 3：入口落在 image 范围内（已在 `create_state` 校验）。
    pub entry_in_image: bool,
    pub root_ns_cap: Handle,
    /// W13：首次调度后 init 已迁到 `Running`。
    pub init_running: bool,
}

/// §5.1/§5.4 对象表容量：image(1) + 平台 bring-up 13 个(2..14) + 用户创建 Segment(15..)。
///
/// `memseg_destroy` 保留死亡记录直到槽复用；新对象使用严格递增ID，旧cap不复活。
/// SPEC-106 起该表移入静态 arena（[`SEGMENT_ARENA`]），**不再占用 `BootstrapState` 空间**，
/// 故可自由扩容——从 32 提到 **48**，为 S4-D3 的三个基础服务端点（各代码段 + 栈段）腾槽。
// S6-M2: base objects + four source chunks + six pressure objects + old/new
// image staging exceed 48. Keep a bounded 64-slot table and the existing mask.
/// P3（7.1-R）：Segment 对象表接入分页对象池：16 槽/页 × 8 页 = 128 逻辑槽（较原 64
/// 增长；按需启用页、空页在最后对象释放后归还、身份与存储位置分离）。帧向量政策不变。
pub const SEGMENT_SLOTS_PER_PAGE: usize = 16;
pub const SEGMENT_PAGES: usize = 8;
pub const MAX_SEGMENT_OBJECTS: usize = SEGMENT_SLOTS_PER_PAGE * SEGMENT_PAGES;
const SEGMENT_MASK_WORDS: usize = MAX_SEGMENT_OBJECTS.div_ceil(64);
const _: () = assert!(MAX_SEGMENT_OBJECTS <= SEGMENT_MASK_WORDS * u64::BITS as usize);
/// P3：两种 exec 掩码迁移为位图数组（跨字更新；`SlotMask<WORDS>`）。
pub type SegmentSlotMask = crate::arena::SlotMask<SEGMENT_MASK_WORDS>;
/// SPEC-106：Segment 存储的区段数（内核只构造一个 state ⇒ 1 段；host 单测并行构造多个 state，
/// 每实例领一段，故与 [`VSPACE_REGIONS`] 同款留足）。
#[cfg(not(test))]
const SEGMENT_REGIONS: usize = 1;
#[cfg(test)]
const SEGMENT_REGIONS: usize = 512;
/// P3：Segment 对象表的分页对象池存储（内容在静态区段，`BootstrapState` 只留小句柄）。
static SEGMENT_POOL: crate::arena::PagedPoolStore<
    SegmentObject,
    SEGMENT_SLOTS_PER_PAGE,
    SEGMENT_PAGES,
    SEGMENT_REGIONS,
> = crate::arena::PagedPoolStore::new();
static EXTERNAL_FRAME_ARENA: crate::arena::Arena<u64, MAX_EXTERNAL_FRAMES, SEGMENT_REGIONS> =
    crate::arena::Arena::new();
/// SPEC-081：Namespace 对象上限（init + `ns_create` 创建的）。
///
/// 原为 2（只物化 init）。切片 AJ 把它提到 8 以便 `ns_mount` 有环检测的真实对象可挂；
/// `NamespaceObject` 只有 16 B，内联增量约 96 B，远在 13 KiB 守卫余量（约 3.2 KiB）内。
pub const MAX_NAMESPACE_OBJECTS: usize = 8;

/// SPEC-081：`ns_create` 铸造的根 Capability 预留槽位基址（**槽位空间顶端**的
/// `MAX_NAMESPACE_OBJECTS` 个槽：`[MAX_CAPABILITY_SLOTS - MAX_NAMESPACE_OBJECTS, MAX_CAPABILITY_SLOTS)`）。
///
/// ring3 见证程序以 const fn 拼装机码，句柄必须编译期可知——故仿 SPEC-066 的
/// `PLATFORM_SEGMENT_CAP_SLOT_BASE` 用显式预留区间，而非「最低空闲槽」（后者会被
/// `cap_derive`/`memseg_create` 的动态分配抢占，且位置取决于此前执行过的全部 syscall）。
///
/// **ISSUE-CAP-002 修复（2026-10-12）**：原基址 52 使区间 52..59 与 usercap 47..56
/// **重叠**，`ns_create` 实际只剩 57/58/59 三槽（恰够 boot 的 3 次；任何落在该区的新 cap
/// 都会令第 3 次 `ns_create` `ENOSPC` 并级联）。改为**顶端对齐**后，区间 64..71 与
/// usercap(47..56)、`UNSET_CAP`(60)、`SERVICE_STACK_CAP_SLOT`(61) 结构上**不相交**；
/// 以 `MAX_CAPABILITY_SLOTS - MAX_NAMESPACE_OBJECTS` 表达，使 `MAX_CAPABILITY_SLOTS`
/// 扩容时自动保持顶端对齐且不重叠（无需再平移任何 usercap——它们内嵌在 ring3 机码里）。
pub const NS_ROOT_CAP_SLOT_BASE: u32 = (MAX_CAPABILITY_SLOTS - MAX_NAMESPACE_OBJECTS) as u32;
/// SPEC-081：单个 Namespace 的条目上限（§5.4 的细化层容量约束）。
pub const MAX_NS_ENTRIES: usize = 16;

/// SPEC-082 / §10.1：抽象绝对时间。单位由细化层定（本实现取 PIT tick，见设计文档 §0.1）。
pub type Instant = u64;
/// SPEC-082：活动 Timer 上限（§5.5；细化为固定容量表，约 8 × 32 B = 256 B 内联）。
pub const MAX_TIMERS: usize = 8;
/// SPEC-113 / §15.2：活动设备对象上限（条目在 arena；每设备一个范围）。
pub const MAX_DEVICES: usize = 8;
/// SPEC-113 / §15.5：`dev_ioport_create` 铸出的根 Capability 权限集。
pub const DEVICE_IOPORT_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::DevIORead,
    Right::DevIOWrite,
    Right::DevDestroy,
]);
/// DG-7-1c：`dev_mmio_create` 铸出的根 Capability 权限集。
///
/// MMIO 使用独立读写位（`DevMMIOR`/`DevMMIOW`），不与 I/O 端口权限混用。
pub const DEVICE_MMIO_RIGHTS: Rights = Rights::from_rights(&[
    Right::Derive,
    Right::DevMMIOR,
    Right::DevMMIOW,
    Right::DevDestroy,
]);
/// SPEC-082 / §10.2 成功动作 2：Timer 根 Capability 的权限集。
pub const TIMER_RIGHTS: Rights =
    Rights::from_rights(&[Right::Derive, Right::TimerCancel, Right::TimerDestroy]);
/// SPEC-082 / §10.6：`FromKernel(TimerFired(id))` 通知 payload 的来源标签（不可伪造标记）。
pub const TIMER_FIRED_TAG: u64 = 0x71E4_0000_0000_0000;

/// SPEC-082：把 Timer id 编码为内核事件 payload。
pub const fn timer_fired_payload(timer_id: u32) -> u64 {
    TIMER_FIRED_TAG | timer_id as u64
}

/// SPEC-082：从 payload 解出 Timer id（非本类事件返回 `None`）。
pub const fn timer_fired_id(payload: u64) -> Option<u32> {
    if payload & TIMER_FIRED_TAG == TIMER_FIRED_TAG {
        Some((payload & 0xffff_ffff) as u32)
    } else {
        None
    }
}
/// SPEC-081：Namespace 条目 arena 的区段数（内核只构造一个 state，故 1 段；host 单测并行
/// 构造多个 state，各领一段互不干扰——理由与 [`AUDIT_REGIONS`] 完全相同）。
#[cfg(not(test))]
const NS_REGIONS: usize = 1;
#[cfg(test)]
const NS_REGIONS: usize = 512;

/// DG-5-4b-3c：每实例组表的区段数。组表自身在 arena，实例句柄很小；
/// 与 gate 表同一模式，故不增加 `BootstrapState` 尺寸。
#[cfg(not(test))]
const GROUP_TABLE_REGIONS: usize = 1;
#[cfg(test)]
const GROUP_TABLE_REGIONS: usize = 512;
static GROUP_TABLES: StaticCell<[Option<GroupTable>; GROUP_TABLE_REGIONS]> =
    StaticCell::new([None; GROUP_TABLE_REGIONS]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootstrapState {
    pub snapshot: BootstrapSnapshot,
    /// S2-D1：Capability 槽位与 generation（分配权威）。
    pub slots: CapabilitySlotTable,
    pub capabilities: [InitialCapability; INITIAL_CAPABILITY_COUNT as usize],
    pub positions: CapabilityPositionTable,
    /// §4.2：除初始 3 条根之外的全部**活动** `CapRecord`（铸造根 + 派生）。
    pub records: CapabilityRecordTable,
    /// ISSUE-AUDIT-007 / §4.2：追加式 `CapRecord` 历史（内容在静态 arena）。
    pub cap_history: crate::arena::ArenaSlice,
    pub cap_history_count: usize,
    /// P5：可信密封归档（内核自有静态区段；只保存已完全退休的记录）。
    pub sealed_history: crate::arena::ArenaSlice,
    pub sealed_history_count: usize,
    sealed_history_digest: u64,
    /// §4.2：单调 `CapId` 分配游标（初始 3 条根占 1..3）。
    pub next_cap_id: u32,
    pub tasks: TaskTable,
    pub ipc: IpcQueue,
    pub audit: AuditLog,
    pub frame_ownership: FrameOwnership,
    /// 切片 L：异常源表（capability 元数据内联，不入 positions）。
    pub exc_sources: ExcSourceTable,
    /// 切片 L：平台初始化期间 pending 递送的留证。
    pub exc_boot: Option<ExcBootRecord>,
    /// §5.1：Segment 对象表（image + 平台 bring-up + 用户创建）。**内容在静态分页对象池**
    /// [`SEGMENT_POOL`]，本字段只是一个小句柄（身份/存储分离，按需分页、空页归还）。
    segments: crate::arena::PagedPool<SegmentObject, SEGMENT_SLOTS_PER_PAGE, SEGMENT_PAGES>,
    external_frames: crate::arena::ArenaSlice,
    pub segment_count: usize,
    /// P3：单调递增的 Segment id 水位（槽对象存储释放后仍保持身份不复用）。
    segment_id_watermark: u32,
    /// Kernel-private exec Segments are reclaimed after their final mapping.
    /// P3：两种 exec 掩码均为位图数组（跨字更新）。
    private_exec_segments: SegmentSlotMask,
    /// 暂存 exec 段标记（原全局 u64 原子；现随实例、仅在状态锁内改写）。
    exec_staged: SegmentSlotMask,
    /// 切片 P：§14 步骤 3 物化的 init Namespace。
    pub namespaces: [Option<NamespaceObject>; MAX_NAMESPACE_OBJECTS],
    pub namespace_count: usize,
    /// SPEC-081：Namespace 条目存储（内容在静态 arena，本字段只是一个区段句柄）。
    pub ns_entries: NsEntryTable,
    /// SPEC-081：被拒绝的 Namespace 操作计数（实现层观测，不属抽象状态）。
    pub ns_rejects: NsRejects,
    /// SPEC-082 / §10.1：抽象绝对时间（单位 = PIT tick，见设计文档 §0.1）。
    pub now: Instant,
    /// SPEC-082 / §5.5：活动 Timer 表。
    pub timers: TimerTable,
    /// SPEC-082：Timer 的实现层计数（不属抽象状态）。
    pub timer_stats: TimerStats,
    /// SPEC-113 / §15.2：活动设备表。
    pub devices: DeviceTable,
    /// DG-7-1c：活动 MMIO 映射记录（设备撤销与 fork/exec 义务的依据）。
    mmio: MmioMappings,
    /// DG-7-2：活动 DMA 缓冲登记。
    dma: DmaRegistrations,
    /// M15 / COSIR §5.6：活动等待对象表。
    pub wait_objects: WaitObjectTable,
    ns_wait_generation: u64,
    /// M15b：Process/线程组表。
    pub processes: ProcessTable,
    prepared_forks: crate::arena::ArenaSlice,
    pub fork_views: crate::cap_view::ForkViews,
    /// S2-D3：每 Task 的逻辑 vspace 视图（`memseg_map`/`unmap` 维护）。
    pub vspace: TaskVspaceTable,
    /// 切片 P：W14——`bootstrap` 成功后置位；重复调用返回 `AlreadyBooted`。
    pub booted: bool,
    /// 切片 P：初始 Authority 的阶段末见证记录。
    pub boot_record: Option<BootstrapRecord>,
}

// The same layout guard applies to production builds, before a large state can
// enter the 32 KiB syscall stack. Keep the descriptive host regression as well.
#[cfg(not(feature = "smp-stress"))]
const _: () = assert!(core::mem::size_of::<BootstrapState>() <= 13 * 1024);
/// 压测镜像任务表/队列从 18 扩至 26、能力槽 192 扩至 256（仅专用测试镜像）。
#[cfg(feature = "smp-stress")]
const _: () = assert!(core::mem::size_of::<BootstrapState>() <= 22 * 1024);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootstrapError {
    EmptyImage,
    ImageRangeOverflow,
    InvalidFrameOwnership,
    InvalidAuthority,
    /// §14 前置 3：入口必须落在 image 范围内。
    EntryOutsideImage,
    /// W14：`booted=true` 后不得再次成功执行 `bootstrap`。
    AlreadyBooted,
    /// 细化层审计容量耗尽（容量是 §6.2 排除项；失败保持状态不变）。
    AuditFull,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorityError {
    InvalidCount,
    DuplicateCapability,
    MissingPosition,
    PositionMismatch,
    InvalidHolder,
    InvalidParent,
    RightsEscalation,
    InvalidInactiveState,
}

/// 切片 K / S2-D1：授权查询失败原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// 授权表尚未安装（`install` 未调用）。
    NotInstalled,
    /// 句柄编码非法（index 或 generation 为 0）。
    MalformedHandle,
    /// 槽位从未分配（或已释放且未复用）。
    NoSuchCapability,
    /// 槽位已被复用，句柄的 generation 落后（S2-X4：stale handle 不可授权）。
    StaleHandle,
    /// Capability 存在但当前位置不在调用者手中。
    NotHolder,
    /// 持有者缺少所请求的权限。
    MissingRight,
    /// 目标对象已销毁：stale token 不可用于授权（但可 `cap_drop`）。
    TargetDead,
}

/// S2-D2：`cap_drop` 失败原因（§4.5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropError {
    NotInstalled,
    MalformedHandle,
    NoSuchCapability,
    StaleHandle,
    NotHolder,
    /// 活动 Task 的结构性根 Namespace Capability。
    StructuralCap,
    AuditFull,
}

impl BootstrapState {
    pub fn validate_authority(&self) -> Result<(), AuthorityError> {
        // 计数：初始 3 条根 + 记录表 = 有位置的 Capability；且与活动槽数一致。
        if self.positions.count != INITIAL_CAPABILITY_COUNT as usize + self.records.count
            || self.slots.live_count() != self.positions.count
            || self.records.count > MAX_CAPABILITY_SLOTS
            || self.audit.count > MAX_AUDIT_EVENTS
        {
            return Err(AuthorityError::InvalidCount);
        }

        // 初始根：槽 live、holder 活跃、权限非空且与目标类型匹配（§4.1）。
        for capability in &self.capabilities {
            if self.slots.check(capability.handle) != SlotState::Live {
                return Err(AuthorityError::MissingPosition);
            }
            if !self.tasks.is_live(capability.holder) || capability.rights.is_empty() {
                return Err(AuthorityError::InvalidHolder);
            }
            if !capability.rights.well_typed(capability.object.kind()) {
                return Err(AuthorityError::RightsEscalation);
            }
        }

        // 每条 CapRecord：槽 live、位置存在、父链权限子集/目标相同/单调 CapId、类型匹配。
        for index in 0..MAX_CAPABILITY_SLOTS {
            let Some(record) = self.records.get_index(index) else {
                continue;
            };
            if self.slots.check(record.handle) != SlotState::Live {
                return Err(AuthorityError::InvalidCount);
            }
            if self.positions.find(record.handle).is_none() {
                return Err(AuthorityError::MissingPosition);
            }
            if record.cap_id >= self.next_cap_id {
                return Err(AuthorityError::DuplicateCapability);
            }
            if let Some(parent) = record.parent {
                // 父可能已被 drop；其不可变记录仍在历史表中（§4.2：子不受父丢弃影响）。
                let parent_record = self
                    .immutable_record(parent)
                    .ok_or(AuthorityError::InvalidParent)?;
                // ISSUE-CAP-004 / §4.2：`parent < child` 用单调 CapId 判定，不用槽索引。
                if parent_record.cap_id >= record.cap_id {
                    return Err(AuthorityError::InvalidParent);
                }
                if !record.rights.subset_of(parent_record.rights) {
                    return Err(AuthorityError::RightsEscalation);
                }
                if parent_record.target != record.target
                    || parent_record.target_generation != record.target_generation
                {
                    return Err(AuthorityError::InvalidParent);
                }
            }
            if !record.rights.well_typed(record.target.kind()) {
                return Err(AuthorityError::RightsEscalation);
            }
            // ISSUE-AUDIT-007：每个活动记录都必须在追加式历史中有不可变副本。
            let historical = self
                .capability_history_record(record.handle)
                .ok_or(AuthorityError::MissingPosition)?;
            if historical.cap_id != record.cap_id
                || historical.parent != record.parent
                || historical.holder != record.holder
                || historical.rights != record.rights
                || historical.target != record.target
                || historical.target_generation != record.target_generation
                || historical.created_at != record.created_at
            {
                return Err(AuthorityError::InvalidParent);
            }
        }
        // 初始根同样占用单调 CapId 1..3，且必须严格小于游标。
        for capability in &self.capabilities {
            if capability.cap_id >= self.next_cap_id {
                return Err(AuthorityError::DuplicateCapability);
            }
        }

        // 位置：HeldByTask 的任务必须活跃；HeldByKernel 的持有者不是 Task、恒在；InMessage
        // 的消息必须在队列中且含该句柄；InNamespace 的条目必须存在（SPEC-081）。
        for position in self.positions.entries.iter().flatten() {
            match position.location {
                CapabilityLocation::HeldByTask(task_id) => {
                    if !self.tasks.is_live(task_id) {
                        return Err(AuthorityError::InvalidHolder);
                    }
                }
                CapabilityLocation::HeldByKernel => {}
                CapabilityLocation::InMessage(message_id) => {
                    let queued =
                        self.ipc.entries[..self.ipc.count]
                            .iter()
                            .flatten()
                            .any(|message| {
                                message.id == message_id
                                    && message.capabilities[..message.capability_count as usize]
                                        .contains(&position.handle)
                            });
                    if !queued {
                        return Err(AuthorityError::PositionMismatch);
                    }
                }
                CapabilityLocation::InNamespace(ns_id) => {
                    // 条目（而非仅 Namespace 对象）必须存在，且它的 cap 就是这条位置。
                    let recorded = self
                        .ns_entries
                        .find_by_cap(position.handle)
                        .is_some_and(|entry| entry.ns == ns_id);
                    if !recorded {
                        return Err(AuthorityError::PositionMismatch);
                    }
                }
            }
        }

        // §14 步骤 2/3：image Segment 与 init Namespace 必须物化。
        if self.segment_index(IMAGE_SEGMENT_ID).is_none()
            || self.namespaces[..self.namespace_count]
                .iter()
                .flatten()
                .all(|namespace| namespace.id != INIT_NAMESPACE_ID)
        {
            return Err(AuthorityError::InvalidHolder);
        }

        // W5：每个活动非 RemoteProxy Task 的结构性根 Namespace Capability 都必须由该 Task
        // 持有、指向活动 Namespace 且含 `NsResolve`。本细化层只创建 CPU Task。
        for task in self.tasks.entries.iter().flatten() {
            if task.status == TaskStatus::Dead {
                continue;
            }
            if task.root_ns_cap == Handle::ZERO {
                return Err(AuthorityError::InvalidHolder);
            }
            let root_ns_cap = task.root_ns_cap;
            let root_position = self
                .positions
                .find(root_ns_cap)
                .ok_or(AuthorityError::InvalidHolder)?;
            if root_position.location != CapabilityLocation::HeldByTask(self.space_of(task.id)) {
                return Err(AuthorityError::InvalidHolder);
            }
            let root_rights = self
                .rights_of(root_ns_cap)
                .ok_or(AuthorityError::InvalidHolder)?;
            if !root_rights.contains(Right::NsResolve) {
                return Err(AuthorityError::RightsEscalation);
            }
            let Some(ObjectRef::Namespace(ns_id)) = self.target_of(root_ns_cap) else {
                return Err(AuthorityError::InvalidHolder);
            };
            if !self.namespaces[..self.namespace_count]
                .iter()
                .flatten()
                .any(|namespace| namespace.id == ns_id)
            {
                return Err(AuthorityError::InvalidHolder);
            }
        }

        // 异常源：cap 必须是一条目标为 `ExcSource(id)` 的 live 记录；订阅者活跃；id 唯一。
        for source in self.exc_sources.entries[..self.exc_sources.count]
            .iter()
            .flatten()
        {
            let record = self
                .immutable_record(source.cap)
                .ok_or(AuthorityError::MissingPosition)?;
            if record.target != ObjectRef::ExcSource(source.id) || record.rights.is_empty() {
                return Err(AuthorityError::InvalidHolder);
            }
            let duplicate = self.exc_sources.entries[..self.exc_sources.count]
                .iter()
                .flatten()
                .filter(|candidate| candidate.cap == source.cap || candidate.id == source.id)
                .count();
            if duplicate > 1 || source.count > MAX_SUBSCRIBERS {
                return Err(AuthorityError::DuplicateCapability);
            }
            for subscriber in source.subscribers[..source.count].iter().flatten() {
                if !self.tasks.is_live(*subscriber) {
                    return Err(AuthorityError::InvalidHolder);
                }
            }
        }
        Ok(())
    }

    /// §3/§4.2：共同提交单调 CapId 与句柄；任一资源耗尽时两者均不变。
    fn allocate_capability_slot(&mut self, slot: Option<u32>) -> Option<(u32, Handle)> {
        let id = self.next_cap_id;
        let next_id = id.checked_add(1)?;
        let handle = match slot {
            Some(slot) if self.slots.slot_free(slot) => self.slots.reserve(slot),
            Some(_) => return None,
            None => self.slots.alloc()?,
        };
        self.next_cap_id = next_id;
        Some((id, handle))
    }

    fn can_record_capability(&self) -> bool {
        self.cap_history_count < MAX_CAPABILITY_HISTORY
    }

    /// 把一条已提交的 `CapRecord` 追加到不可变历史表。
    fn append_capability_history(&mut self, record: CapabilityRecord) {
        let index = self.cap_history_count;
        CAPABILITY_HISTORY_ARENA.set(self.cap_history, index, Some(record.into()));
        self.cap_history_count += 1;
    }

    /// ISSUE-AUDIT-007：历史表中的累计 `CapRecord` 数（含已 drop/撤销的条目）。
    /// P5：累计口径 = 活动历史 + 已密封归档 + GateDelivered 根。
    pub fn capability_history_len(&self) -> usize {
        let mut count = self.cap_history_count + self.sealed_history_count;
        self.audit.for_each(|event| {
            if matches!(event, AuditEvent::GateDelivered { .. }) {
                count += 1;
            }
        });
        count
    }

    /// 按完整句柄查不可变历史记录（便捷包装）：活动 → 密封归档（校验通过）→
    /// GateDelivered；归档不可用/损坏时返回 `None`。需要区分“不存在”与
    /// “归档篡改/截断”时使用 [`Self::history_record_checked`]。
    pub fn capability_history_record(&self, handle: Handle) -> Option<CapabilityHistoryRecord> {
        self.history_record_checked(handle).ok().flatten()
    }

    /// P5 显式查询：`Ok(Some(record))` 命中，`Ok(None)` 不存在（含错误 generation），
    /// `Err(Tampered/Truncated)` 归档完整性失败（不静默当作不存在）。
    pub fn history_record_checked(
        &self,
        handle: Handle,
    ) -> Result<Option<CapabilityHistoryRecord>, HistoryArchiveError> {
        let active = (0..self.cap_history_count)
            .filter_map(|index| CAPABILITY_HISTORY_ARENA.get(self.cap_history, index))
            .find(|record| record.handle == handle);
        if active.is_some() {
            return Ok(active);
        }
        self.verify_sealed_history()?;
        if let Some(sealed) = self.sealed_history_record_unchecked(handle) {
            return Ok(Some(sealed));
        }
        let mut found = None;
        self.audit.for_each(|event| {
            if let AuditEvent::GateDelivered { root, .. } = *event
                && root.handle == handle
            {
                found = Some(root);
            }
        });
        Ok(found)
    }

    /// P5：校验密封归档的条数与 FNV-1a 滚动链摘要，返回已密封条数。
    pub fn verify_sealed_history(&self) -> Result<usize, HistoryArchiveError> {
        if self.sealed_history_count > MAX_SEALED_HISTORY {
            return Err(HistoryArchiveError::Truncated);
        }
        let mut digest = SEALED_HISTORY_SEED;
        for index in 0..self.sealed_history_count {
            let Some(entry) = SEALED_HISTORY_ARENA.get(self.sealed_history, index) else {
                return Err(HistoryArchiveError::Truncated);
            };
            let expected = sealed_history_digest(digest, &entry.record);
            if expected != entry.chain_digest || entry.record.handle.is_zero() {
                return Err(HistoryArchiveError::Tampered);
            }
            digest = expected;
        }
        if digest != self.sealed_history_digest {
            return Err(HistoryArchiveError::Tampered);
        }
        Ok(self.sealed_history_count)
    }

    /// P5：已密封历史条数（不含活动历史；**不校验归档完整性**，仅计数）。
    pub fn sealed_history_len(&self) -> usize {
        self.sealed_history_count
    }

    /// 不重复校验的内部扫描：调用方须已通过 [`Self::verify_sealed_history`] 或刚完成校验。
    fn sealed_history_record_unchecked(&self, handle: Handle) -> Option<CapabilityHistoryRecord> {
        (0..self.sealed_history_count)
            .filter_map(|index| SEALED_HISTORY_ARENA.get(self.sealed_history, index))
            .find(|entry| entry.record.handle == handle)
            .map(|entry| entry.record)
    }

    /// 不依赖活动性的父句柄解析（活动表 → 活动历史 → 已校验归档 → 审计派生事件）。
    /// 不重复校验归档；调用方须保证归档已校验或只处理活动/历史记录（压缩入口先校验一次）。
    fn parent_handle_of_unchecked(&self, handle: Handle) -> Option<Handle> {
        if self
            .capabilities
            .iter()
            .any(|capability| capability.handle == handle)
        {
            return None;
        }
        if let Some(record) = self
            .records
            .find(handle)
            .filter(|record| record.handle == handle)
        {
            return record.parent;
        }
        if let Some(record) = (0..self.cap_history_count)
            .filter_map(|index| CAPABILITY_HISTORY_ARENA.get(self.cap_history, index))
            .find(|record| record.handle == handle)
        {
            return record.parent;
        }
        if let Some(record) = self.sealed_history_record_unchecked(handle) {
            return record.parent;
        }
        let mut found = None;
        self.audit.for_each(|event| {
            if let AuditEvent::CapabilityDerived { cap, parent, .. } = *event
                && cap == handle
            {
                found = Some(parent);
            }
        });
        found
    }

    /// 该 Handle 是否出现在任一存活 Capability 的祖先链上（含其自身）。
    ///
    /// 可达性前提：合法状态的父链由单调 `CapId` 派生构成，深度 ≤ `MAX_TRACE_CHAIN`
    /// （历史容量 1280 + 根 = 1281；`audit_trace_into` 对超长链返回 `InvalidCap`）。
    /// 若损坏/循环状态达到上界，保守地视为仍被活链保护（返回 `true` 不密封），
    /// 避免误删可能需要重建的记录。
    fn handle_used_by_live_chain(&self, target: Handle) -> bool {
        for slot in 0..MAX_CAPABILITY_SLOTS {
            let Some(record) = self.records.get_index(slot) else {
                continue;
            };
            let mut current = record.handle;
            let mut steps = 0usize;
            while !current.is_zero() {
                if current == target {
                    return true;
                }
                let Some(parent) = self.parent_handle_of_unchecked(current) else {
                    break;
                };
                current = parent;
                steps += 1;
                if steps >= MAX_TRACE_CHAIN {
                    return true;
                }
            }
        }
        false
    }

    /// P5：把已完全退休的历史记录密封进内核静态归档并压缩活动历史。
    ///
    /// 条件：句柄槽非 Live（旧 generation）且不在任何存活能力祖先链中；归档校验失败
    /// 或容量不足时返回错误且不修改任何状态（不删除活动记录）。入口先校验归档一次，
    /// 判定与搬运使用不重复校验的内部查找（成本 O(S + H·(L·C + H))，S≤2560 为已密封
    /// 条数、H≤1280 为活动历史、L≤192 为活动记录槽、C 为活链长度；含损坏/篡改）。
    /// 成功压缩不追加审计事件；任务销毁处的机会式调用忽略其错误。
    pub fn compact_retired_history(&mut self) -> Result<HistoryCompaction, HistoryArchiveError> {
        self.compact_retired_history_with_limit(MAX_SEALED_HISTORY)
    }

    fn compact_retired_history_with_limit(
        &mut self,
        limit: usize,
    ) -> Result<HistoryCompaction, HistoryArchiveError> {
        let sealed_before = self.verify_sealed_history()?;
        let mut sealable = [0u64; MAX_CAPABILITY_HISTORY.div_ceil(64)];
        let mut seal_count = 0usize;
        for index in 0..self.cap_history_count {
            let Some(record) = CAPABILITY_HISTORY_ARENA.get(self.cap_history, index) else {
                continue;
            };
            if self.slots.check(record.handle) != SlotState::Live
                && !self.handle_used_by_live_chain(record.handle)
            {
                sealable[index / 64] |= 1u64 << (index % 64);
                seal_count += 1;
            }
        }
        if seal_count == 0 {
            return Ok(HistoryCompaction {
                sealed: 0,
                remaining: self.cap_history_count,
            });
        }
        if sealed_before + seal_count > limit.min(MAX_SEALED_HISTORY) {
            return Err(HistoryArchiveError::ArchiveFull);
        }
        let mut digest = self.sealed_history_digest;
        let mut archive_index = sealed_before;
        for index in 0..self.cap_history_count {
            if sealable[index / 64] & (1u64 << (index % 64)) == 0 {
                continue;
            }
            let Some(record) = CAPABILITY_HISTORY_ARENA.get(self.cap_history, index) else {
                continue;
            };
            let chain_digest = sealed_history_digest(digest, &record);
            SEALED_HISTORY_ARENA.set(
                self.sealed_history,
                archive_index,
                Some(SealedHistoryRecord {
                    record,
                    chain_digest,
                }),
            );
            digest = chain_digest;
            archive_index += 1;
        }
        let mut write = 0usize;
        for index in 0..self.cap_history_count {
            if sealable[index / 64] & (1u64 << (index % 64)) != 0 {
                continue;
            }
            let record = CAPABILITY_HISTORY_ARENA.get(self.cap_history, index);
            CAPABILITY_HISTORY_ARENA.set(self.cap_history, write, record);
            write += 1;
        }
        for index in write..self.cap_history_count {
            CAPABILITY_HISTORY_ARENA.set(self.cap_history, index, None);
        }
        self.cap_history_count = write;
        self.sealed_history_count = archive_index;
        self.sealed_history_digest = digest;
        Ok(HistoryCompaction {
            sealed: seal_count,
            remaining: write,
        })
    }

    /// P5：活动/归档条目的审计统计规则（与 `audit_trace_into` 共用）。
    /// 返回 `[minted, derived, moves, created, destroyed]`。
    fn chain_audit_counts(
        &self,
        chain: &[Handle],
        cap: Handle,
        target: ObjectRef,
        target_generation: Option<u32>,
    ) -> [u32; 5] {
        let kind = target.kind();
        let mut counts = [0u32; 5];
        self.audit.for_each(|event| match *event {
            AuditEvent::CapabilityMinted { cap: event_cap, .. } if chain.contains(&event_cap) => {
                counts[0] += 1;
            }
            AuditEvent::CapabilityDerived { cap: event_cap, .. }
            | AuditEvent::CapabilityForkInherited { cap: event_cap, .. }
                if chain.contains(&event_cap) =>
            {
                counts[1] += 1;
            }
            AuditEvent::CapabilityMoved { cap: event_cap, .. }
            | AuditEvent::CapabilityDropped { cap: event_cap }
                if event_cap == cap =>
            {
                counts[2] += 1;
            }
            AuditEvent::ObjectCreated {
                object_id,
                kind: event_kind,
            } if object_id == target.id() && event_kind == kind => counts[3] += 1,
            AuditEvent::ObjectDestroyed {
                object_id,
                kind: event_kind,
            } if object_id == target.id() && event_kind == kind => counts[4] += 1,
            AuditEvent::TaskCreated {
                task_id,
                generation,
            } if target == ObjectRef::Task(task_id) && target_generation == Some(generation) => {
                counts[3] += 1;
            }
            AuditEvent::TaskDestroyed {
                task_id,
                generation,
            } if target == ObjectRef::Task(task_id) && target_generation == Some(generation) => {
                counts[4] += 1;
            }
            AuditEvent::ExcSourceCreated { source_id, .. }
                if target == ObjectRef::ExcSource(source_id) =>
            {
                counts[3] += 1;
            }
            AuditEvent::TimerSet { timer_id, .. } if target == ObjectRef::Timer(timer_id) => {
                counts[3] += 1;
            }
            _ => {}
        });
        counts
    }

    /// P5：对已归档（或退休）句柄由密封/活动历史与审计日志重建授权链摘要（只读）。
    ///
    /// 显式结果：`Ok(Some)` 摘要；`Ok(None)` 句柄未知或链长超界；`Err` 表示归档校验
    /// 失败（篡改/截断），不与“不存在”混淆。入口校验归档一次，链遍历使用不重复校验的
    /// 内部查找。
    pub fn archived_audit_summary(
        &self,
        handle: Handle,
    ) -> Result<Option<AuditSummary>, HistoryArchiveError> {
        self.verify_sealed_history()?;
        let Some(record) = self.immutable_record(handle) else {
            return Ok(None);
        };
        let mut chain = [Handle::ZERO; MAX_TRACE_CHAIN];
        let mut len = 0usize;
        let mut current = handle;
        loop {
            if len == MAX_TRACE_CHAIN {
                return Ok(None);
            }
            chain[len] = current;
            len += 1;
            let parent = if current == handle {
                record.parent
            } else {
                self.parent_handle_of_unchecked(current)
            };
            match parent {
                Some(parent) => current = parent,
                None => break,
            }
        }
        chain[..len].reverse();
        let counts = self.chain_audit_counts(
            &chain[..len],
            handle,
            record.target,
            Some(record.target_generation),
        );
        let target_live = self.target_live(record.target)
            && (!matches!(record.target, ObjectRef::Task(_))
                || self.target_generation(record.target) == record.target_generation);
        Ok(Some(AuditSummary {
            chain_len: len,
            minted: counts[0],
            derived: counts[1],
            moves: counts[2],
            created: counts[3],
            destroyed: counts[4],
            target_live,
        }))
    }

    /// 句柄 → 单调 `CapId`（初始根或活动 `CapRecord`）。
    pub fn cap_id_of(&self, handle: Handle) -> Option<u32> {
        self.capabilities
            .iter()
            .find(|capability| capability.handle == handle)
            .map(|capability| capability.cap_id)
            .or_else(|| self.records.find(handle).map(|record| record.cap_id))
    }

    /// 不可变记录查询（活动表或历史表），供父链校验在父已被 drop 后继续工作。
    fn immutable_record(&self, handle: Handle) -> Option<CapabilityHistoryRecord> {
        if let Some(capability) = self
            .capabilities
            .iter()
            .find(|capability| capability.handle == handle)
        {
            return Some(CapabilityHistoryRecord {
                handle: capability.handle,
                cap_id: capability.cap_id,
                parent: None,
                holder: capability.holder,
                rights: capability.rights,
                target: capability.object.target(),
                target_generation: self.target_generation(capability.object.target()),
                created_at: capability.created_at,
            });
        }
        self.records
            .find(handle)
            .map(|record| CapabilityHistoryRecord {
                handle: record.handle,
                cap_id: record.cap_id,
                parent: record.parent,
                holder: record.holder,
                rights: record.rights,
                target: record.target,
                target_generation: record.target_generation,
                created_at: record.created_at,
            })
            .or_else(|| self.capability_history_record(handle))
    }

    /// 句柄 → 权限集合（初始根或 CapRecord）。
    pub fn rights_of(&self, handle: Handle) -> Option<Rights> {
        self.capabilities
            .iter()
            .find(|capability| capability.handle == handle)
            .map(|capability| capability.rights)
            .or_else(|| self.records.find(handle).map(|record| record.rights))
    }

    /// 句柄 → 目标对象（初始根或 CapRecord）。
    pub fn target_of(&self, handle: Handle) -> Option<ObjectRef> {
        self.capabilities
            .iter()
            .find(|capability| capability.handle == handle)
            .map(|capability| capability.object.target())
            .or_else(|| self.records.find(handle).map(|record| record.target))
    }

    fn target_generation(&self, target: ObjectRef) -> u32 {
        match target {
            ObjectRef::Task(task) => self.tasks.find(task).map_or(0, |task| task.generation),
            _ => 0,
        }
    }

    fn cap_target_generation(&self, handle: Handle) -> Option<u32> {
        self.immutable_record(handle)
            .map(|record| record.target_generation)
    }

    pub fn cap_target_live(&self, handle: Handle) -> bool {
        self.target_of(handle).is_some_and(|target| {
            self.target_live(target)
                && (!matches!(target, ObjectRef::Task(_))
                    || self.cap_target_generation(handle) == Some(self.target_generation(target)))
        })
    }

    /// `caller` 是否持有句柄（位置为 `HeldBy(caller)`）。
    pub fn holder_of(&self, handle: Handle) -> Option<u32> {
        self.positions
            .find(handle)
            .and_then(|position| position.location.holder_id())
    }

    /// §13.2 `audit(cap)`：纯查询，不改变任何状态。
    ///
    /// 前置只有两条：`caller` 是存活 Task，且 `cap` 当前由 `caller` 持有。**目标对象是否存活
    /// 不参与前置**——被销毁的对象只要 Capability 仍在 caller 手中就仍可查询（§4.3 的
    /// `live(target)` 以 `target_live` 字段表达，而非拒绝查询）。
    pub fn audit_trace(&self, caller: u32, cap: Handle) -> Result<AuditTrace, AuditError> {
        let mut trace = AuditTrace::EMPTY;
        self.audit_trace_into(caller, cap, &mut trace)?;
        Ok(trace)
    }

    fn audit_trace_into(
        &self,
        caller: u32,
        cap: Handle,
        trace: &mut AuditTrace,
    ) -> Result<(), AuditError> {
        if !self.tasks.is_live(caller) {
            return Err(AuditError::InvalidCaller);
        }
        if self.slots.check(cap) != SlotState::Live {
            return Err(AuditError::InvalidCap);
        }
        let target = self.target_of(cap).ok_or(AuditError::InvalidCap)?;
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(AuditError::NotHeld);
        }
        trace.chain.fill(Handle::ZERO);
        trace.chain_len = 0;
        trace.minted = 0;
        trace.derived = 0;
        trace.moves = 0;
        trace.created = 0;
        trace.destroyed = 0;
        trace.target_live = self.cap_target_live(cap);
        trace.origin_none = true;
        let mut current = cap;
        loop {
            // General derived records plus at most one audit-backed request root.
            if trace.chain_len == MAX_TRACE_CHAIN {
                return Err(AuditError::InvalidCap);
            }
            trace.chain[trace.chain_len] = current;
            trace.chain_len += 1;
            // parent token 可能已被丢弃并复用了槽位；不可变的派生事件仍带着旧 handle 与其
            // parent，故 records 查不到时回退到审计日志。
            let parent = self
                .records
                .find(current)
                .filter(|record| record.handle == current)
                .and_then(|record| record.parent)
                .or_else(|| {
                    let mut found = None;
                    self.audit.for_each(|event| {
                        if let AuditEvent::CapabilityDerived { cap, parent, .. } = *event
                            && cap == current
                        {
                            found = Some(parent);
                        }
                    });
                    found
                });
            match parent {
                Some(parent) => current = parent,
                None => break,
            }
        }
        trace.chain[..trace.chain_len].reverse();
        let kind = target.kind();
        self.audit.for_each(|event| match *event {
            AuditEvent::CapabilityMinted { cap: event_cap, .. }
                if trace.chain[..trace.chain_len].contains(&event_cap) =>
            {
                trace.minted += 1
            }
            AuditEvent::CapabilityDerived { cap: event_cap, .. }
            | AuditEvent::CapabilityForkInherited { cap: event_cap, .. }
                if trace.chain[..trace.chain_len].contains(&event_cap) =>
            {
                trace.derived += 1
            }
            AuditEvent::CapabilityMoved { cap: event_cap, .. }
            | AuditEvent::CapabilityDropped { cap: event_cap }
                if event_cap == cap =>
            {
                trace.moves += 1
            }
            AuditEvent::ObjectCreated {
                object_id,
                kind: event_kind,
            } if object_id == target.id() && event_kind == kind => trace.created += 1,
            AuditEvent::ObjectDestroyed {
                object_id,
                kind: event_kind,
            } if object_id == target.id() && event_kind == kind => trace.destroyed += 1,
            AuditEvent::TaskCreated {
                task_id,
                generation,
            } if target == ObjectRef::Task(task_id)
                && self.cap_target_generation(cap) == Some(generation) =>
            {
                trace.created += 1
            }
            AuditEvent::TaskDestroyed {
                task_id,
                generation,
            } if target == ObjectRef::Task(task_id)
                && self.cap_target_generation(cap) == Some(generation) =>
            {
                trace.destroyed += 1
            }
            AuditEvent::ExcSourceCreated { source_id, .. }
                if target == ObjectRef::ExcSource(source_id) =>
            {
                trace.created += 1
            }
            AuditEvent::TimerSet { timer_id, .. } if target == ObjectRef::Timer(timer_id) => {
                trace.created += 1
            }
            _ => {}
        });
        Ok(())
    }

    pub fn audit_len(&self) -> usize {
        self.audit.count
    }

    /// 目标对象是否存活（§4.3 `usable` 的 `live(target)` 分量）。
    pub fn target_live(&self, target: ObjectRef) -> bool {
        match target {
            ObjectRef::Segment(id) => self.segment_index(id).is_some(),
            ObjectRef::Task(id) => self.tasks.is_live(id),
            ObjectRef::Namespace(id) => self.namespaces[..self.namespace_count]
                .iter()
                .flatten()
                .any(|namespace| namespace.id == id),
            ObjectRef::ExcSource(id) => self.exc_sources.find(id).is_some(),
            ObjectRef::Timer(id) => self.timers.find(id).is_some(),
            ObjectRef::Device(id, _) => self.devices.find(id).is_some(),
            ObjectRef::WaitObject(id) => self.wait_objects.find(id).is_some(),
            ObjectRef::Gate(id) => self.gate_tables().find(id).is_some_and(|gate| gate.live),
            ObjectRef::GateRequest(id) => {
                let tables = self.gate_tables();
                tables
                    .request(id)
                    .is_some_and(|request| tables.find(request.gate).is_some_and(|gate| gate.live))
            }
            ObjectRef::Group(id) => self.group_table().live(id),
        }
    }

    /// SPEC-071：汇总审计日志里按目标状态分类的 `TaskStateChanged` 计数与审计余量。
    pub fn task_state_audit(&self) -> TaskStateAudit {
        let mut audit = TaskStateAudit {
            to_running: 0,
            to_ready: 0,
            to_blocked: 0,
            to_faulted: 0,
            used: self.audit.count as u32,
            cap: MAX_AUDIT_EVENTS as u32,
        };
        let log = self.audit;
        log.for_each(|event| {
            if let AuditEvent::TaskStateChanged { status, .. } = event {
                match status {
                    TaskStatus::Running => audit.to_running += 1,
                    TaskStatus::Ready => audit.to_ready += 1,
                    TaskStatus::BlockedRecv | TaskStatus::BlockedWait => audit.to_blocked += 1,
                    TaskStatus::Faulted => audit.to_faulted += 1,
                    // `Dead` 是细化态、非 POSIR 状态，§13.1 不对它要求事件（登记在案）。
                    TaskStatus::Dead | TaskStatus::Prepared => {}
                }
            }
        });
        audit
    }

    /// SPEC-081：Namespace 路径操作的汇总（活动对象 + 审计事件计数 + 拒绝计数）。
    pub fn namespace_audit(&self) -> NamespaceAudit {
        let mut audit = NamespaceAudit {
            namespaces: self.namespace_count as u32,
            entries: self.ns_entries.count() as u32,
            binds: 0,
            unbinds: 0,
            mounts: 0,
            unmounts: 0,
            resolves: 0,
            cycles_rejected: self.ns_rejects.cycles,
            overlaps_rejected: self.ns_rejects.overlaps,
            non_directory_rejected: self.ns_rejects.non_directory,
            invalid_path_rejected: self.ns_rejects.invalid_path,
            acyclic_ok: 0,
        };
        let log = self.audit;
        log.for_each(|event| match event {
            AuditEvent::NsBound { .. } => audit.binds += 1,
            AuditEvent::NsUnbound { .. } => audit.unbinds += 1,
            AuditEvent::NsMounted { .. } => audit.mounts += 1,
            AuditEvent::NsUnmounted { .. } => audit.unmounts += 1,
            AuditEvent::NsResolved { .. } => audit.resolves += 1,
            _ => {}
        });
        // 每次成功的 `ns_mount` 都在提交前跑完了环检测 DFS 并判定无环。
        audit.acyclic_ok = audit.mounts;
        audit
    }

    /// SPEC-070：`Faulted` 状态机的 boot 期见证。
    ///
    /// **采集时机必须在 `activate_init` 之前**：§8.4 的 `schedule` 只允许至多一个 Running，
    /// 此刻尚无任何 Task 处于 Running，故"建见证 Task → 调度为 Running → §12.5 置 Faulted"
    /// 是一条**合法**路径。见证 Task 用**保留槽位** [`FAULT_WITNESS_TASK_ID`]，不占用普通 id、
    /// 不铸 Capability、不取帧，故既有 id/帧/cap 序列不受扰动。
    ///
    /// 同时钉住三条反例/前提：对 **Ready** 任务 raise 硬件异常必须被拒（前置 4）、
    /// `status == Faulted ⇔ pending_exc != None`（W9 双向）、Faulted 任务不可被 `schedule`
    /// 选中（它不在 Ready 集合内，调度器不会隐式恢复它）。
    pub fn fault_witness(&mut self) -> Result<FaultWitness, TaskError> {
        if !self.audit_can_append(1) {
            return Err(TaskError::AuditFull);
        }
        let task_id = FAULT_WITNESS_TASK_ID;
        self.create_task(task_id)?;
        // 前置 4 反例：init 此刻仍是 Ready，对它 raise 硬件异常必须被拒且不留痕。
        let precond_rejected =
            self.tasks
                .fault(INIT_TASK_ID, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
                .is_err()
                && self.tasks.find(INIT_TASK_ID).is_some_and(|task| {
                    task.status == TaskStatus::Ready && task.pending_exc.is_none()
                });
        // 合法路径：Ready → Running → Faulted。
        self.tasks.schedule(task_id)?;
        let before = self.task_status_of(task_id).unwrap_or(TaskStatus::Dead);
        // 只走 §12.5 前置 4 + 成功动作 3 + `TaskStateChanged` 审计（状态机本体），**不经**
        // `raise_exception` 的通知递送：boot 期 `page_fault_source` 已有内核侧订阅者，
        // 递送会往其邮箱塞一条通知，扰动既有 IPC 证据（实测）。完整形态见 `exc_raise_on`，
        // 其递送语义由 host 单测钉住。
        let raised = self
            .tasks
            .fault(task_id, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
            .is_ok();
        if raised {
            self.audit_append(AuditEvent::TaskStateChanged {
                task_id,
                status: TaskStatus::Faulted,
            });
        }
        let pending = self.task_pending_exc(task_id);
        let after = self.task_status_of(task_id).unwrap_or(TaskStatus::Dead);
        let invariant_ok = self.tasks.check_faulted_invariant().is_ok();
        // 调度器不会选中 Faulted 任务：它既不是 Ready，`schedule` 也要求 Ready。
        let unschedulable = self.tasks.schedule(task_id).is_err()
            && self
                .tasks
                .find(task_id)
                .is_some_and(|task| task.status == TaskStatus::Faulted);
        Ok(FaultWitness {
            task_id,
            before,
            after,
            raised: u32::from(raised),
            pending_source: pending.map(|exc| exc.source_id).unwrap_or(0),
            pending_kind: pending.map(|exc| kind_code(exc.kind)).unwrap_or(0),
            precond_rejected: u32::from(precond_rejected),
            invariant_ok: u32::from(invariant_ok),
            unschedulable: u32::from(unschedulable),
        })
    }

    /// SPEC-072：§8.2 内核回收路径的 boot 期见证（与 `fault_witness` 同一窗口：
    /// 必须在 `activate_init` **之前**，此刻尚无任何 Task 处于 `Running`，`schedule` 合法）。
    ///
    /// 反例先行——**可恢复**的 `Faulted`（`PageFault` 且源存活）**不得**被内核回收（它是
    /// §12.10 的候选，回收会绕过未来的恢复路径）；正例为**不可恢复**的 `Faulted`
    /// （`DoubleFault`，§12.10 前置 6），由 KernelActor 无 cap 回收。
    pub fn reclaim_witness(&mut self) -> Result<ReclaimWitness, TaskError> {
        // 本见证会直接追加两条 `TaskStateChanged`（正/反例各一）；`kernel_reclaim_task`
        // 自身再按实际销毁事件预检。这里先保证前两条不会越界。
        if !self.audit_can_append(4) {
            return Err(TaskError::AuditFull);
        }
        // 反例：可恢复的 Faulted。
        self.create_task(RECLAIM_NEGATIVE_TASK_ID)?;
        self.tasks.schedule(RECLAIM_NEGATIVE_TASK_ID)?;
        self.tasks.fault(
            RECLAIM_NEGATIVE_TASK_ID,
            PAGE_FAULT_SOURCE_ID,
            ExcKind::PageFault,
        )?;
        self.audit_append(AuditEvent::TaskStateChanged {
            task_id: RECLAIM_NEGATIVE_TASK_ID,
            status: TaskStatus::Faulted,
        });
        let negative_rejected = matches!(
            self.kernel_reclaim_task(RECLAIM_NEGATIVE_TASK_ID, None, 0),
            Err(TaskError::NotUnrecoverable)
        ) && self
            .tasks
            .find(RECLAIM_NEGATIVE_TASK_ID)
            .is_some_and(|task| task.status == TaskStatus::Faulted && task.pending_exc.is_some());

        // 正例：不可恢复的 Faulted。
        self.create_task(RECLAIM_WITNESS_TASK_ID)?;
        self.tasks.schedule(RECLAIM_WITNESS_TASK_ID)?;
        self.tasks.fault(
            RECLAIM_WITNESS_TASK_ID,
            PAGE_FAULT_SOURCE_ID,
            ExcKind::DoubleFault,
        )?;
        self.audit_append(AuditEvent::TaskStateChanged {
            task_id: RECLAIM_WITNESS_TASK_ID,
            status: TaskStatus::Faulted,
        });
        let unrecoverable = self.is_unrecoverable_faulted(RECLAIM_WITNESS_TASK_ID);
        let reclaimed = self
            .kernel_reclaim_task(RECLAIM_WITNESS_TASK_ID, None, 0)
            .is_ok();
        let after_dead = !self.tasks.is_live(RECLAIM_WITNESS_TASK_ID);
        let pending_cleared = self
            .tasks
            .find(RECLAIM_WITNESS_TASK_ID)
            .is_some_and(|task| task.pending_exc.is_none());
        let invariant_ok = self.tasks.check_faulted_invariant().is_ok();
        Ok(ReclaimWitness {
            task_id: RECLAIM_WITNESS_TASK_ID,
            negative_task: RECLAIM_NEGATIVE_TASK_ID,
            unrecoverable: u32::from(unrecoverable),
            reclaimed: u32::from(reclaimed),
            negative_rejected: u32::from(negative_rejected),
            after_dead: u32::from(after_dead),
            pending_cleared: u32::from(pending_cleared),
            invariant_ok: u32::from(invariant_ok),
        })
    }

    fn task_status_of(&self, task_id: u32) -> Option<TaskStatus> {
        self.tasks.status_of(task_id)
    }

    fn task_pending_exc(&self, task_id: u32) -> Option<PendingExc> {
        self.tasks.find(task_id).and_then(|task| task.pending_exc)
    }

    /// §14 步骤 8 + W13：首次调度 init——`Ready → Running` 并追加 `TaskStateChanged`。
    pub fn activate_init(&mut self) -> Result<(), BootstrapError> {
        if !self
            .tasks
            .find(INIT_TASK_ID)
            .is_some_and(|task| task.status == TaskStatus::Ready)
        {
            return Err(BootstrapError::InvalidAuthority);
        }
        if !self.audit_can_append(1) {
            return Err(BootstrapError::AuditFull);
        }
        let Some(task) = self.tasks.find_mut(INIT_TASK_ID) else {
            return Err(BootstrapError::InvalidAuthority);
        };
        task.status = TaskStatus::Running;
        self.audit_append(AuditEvent::TaskStateChanged {
            task_id: INIT_TASK_ID,
            status: TaskStatus::Running,
        });
        if let Some(record) = self.boot_record.as_mut() {
            record.init_running = true;
        }
        Ok(())
    }

    /// 切片 K / S2-D1：授权查询——`caller` 是否持有 `cap` 且该 Capability 具备 `right`。
    ///
    /// 检查顺序（S2-X4）：槽位状态 → 目标存活 → 持有者 → 权限。stale 句柄在槽位阶段即被拒，
    /// 不会因槽位复用而重获 Authority。失败不修改状态。
    pub fn authorize(&self, caller: u32, cap: Handle, right: Right) -> Result<Handle, AuthError> {
        match self.slots.check(cap) {
            SlotState::Free => return Err(AuthError::NoSuchCapability),
            SlotState::Stale => return Err(AuthError::StaleHandle),
            SlotState::Live => {}
        }
        self.target_of(cap).ok_or(AuthError::NoSuchCapability)?;
        if !self.cap_target_live(cap) {
            return Err(AuthError::TargetDead);
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(AuthError::NotHolder);
        }
        let rights = self.rights_of(cap).ok_or(AuthError::NoSuchCapability)?;
        if !rights.contains(right) {
            return Err(AuthError::MissingRight);
        }
        Ok(cap)
    }

    /// 解码 syscall/协议传入的裸 `u64` 句柄（`Malformed` → [`AuthError::MalformedHandle`]）。
    ///
    /// 除格式外还校验**槽索引上界**：`Handle` 只是编码，任何 `index ≥ MAX_CAPABILITY_SLOTS` 的
    /// 句柄都不可能是本表铸造的，在此即拒为 `MalformedHandle`，杜绝畸形句柄进入模型后触发越界。
    pub fn decode_handle(&self, raw: u64) -> Result<Handle, AuthError> {
        let handle = Handle::decode(raw).map_err(|_| AuthError::MalformedHandle)?;
        if handle.index() as usize >= MAX_CAPABILITY_SLOTS {
            return Err(AuthError::MalformedHandle);
        }
        Ok(handle)
    }

    /// S2-D2：`cap_drop`（§4.5）。目标对象已销毁不构成失败；结构性根被保护。
    pub fn drop_capability(&mut self, caller: u32, cap: Handle) -> Result<(), DropError> {
        self.drop_capability_inner(caller, cap, false)
    }

    /// `kernel=true` 只用于销毁/取消事务内部的 token 退休：其审计只受全局上限。
    fn drop_capability_inner(
        &mut self,
        caller: u32,
        cap: Handle,
        kernel: bool,
    ) -> Result<(), DropError> {
        match self.slots.check(cap) {
            SlotState::Free => return Err(DropError::NoSuchCapability),
            SlotState::Stale => return Err(DropError::StaleHandle),
            SlotState::Live => {}
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(DropError::NotHolder);
        }
        if self.is_structural_root_ns_cap(cap) {
            return Err(DropError::StructuralCap);
        }
        let prepared_ticket = (1..MAX_TASKS).any(|id| {
            PREPARED_FORKS
                .get(self.prepared_forks, id)
                .is_some_and(|tx| tx.ticket == cap)
        });
        let gate_loss = self.gate_cap_loss_plan(&[cap], None);
        if !prepared_ticket && !self.preflight_gate_cap_loss(gate_loss, 1, caller, kernel) {
            return Err(DropError::AuditFull);
        }
        let dropped_segment = matches!(self.target_of(cap), Some(ObjectRef::Segment(_)));
        if self.retire_capability(cap) {
            if kernel {
                self.audit_append_kernel(AuditEvent::CapabilityDropped { cap });
            } else {
                self.audit_append(AuditEvent::CapabilityDropped { cap });
            }
        }
        self.commit_gate_cap_loss(gate_loss);
        if dropped_segment {
            self.reclaim_orphaned_segments();
        }
        Ok(())
    }

    /// 释放一个 Capability 的槽位（内部用：派生撤销/任务销毁）。返回是否成功。
    fn retire_capability(&mut self, cap: Handle) -> bool {
        if let Some(child) = (1..MAX_TASKS).find(|id| {
            PREPARED_FORKS
                .get(self.prepared_forks, *id)
                .is_some_and(|tx| tx.ticket == cap)
        }) {
            let offset = crate::cow::offset_cached();
            self.cancel_prepared(child as u32, offset)
                .expect("reserved fork cancellation");
        }
        self.positions.remove(cap);
        self.records.remove(cap);
        self.fork_views.retire(cap);
        self.slots.free(cap)
    }

    /// 铸造一条根 Capability（随对象创建，`parent = None`，§4.2）。
    pub fn mint_root_capability(
        &mut self,
        holder: u32,
        rights: Rights,
        target: ObjectRef,
    ) -> Result<Handle, DeriveError> {
        let holder = self.space_of(holder);
        if holder != KERNEL_ACTOR && !self.space_capability_headroom(holder) {
            return Err(DeriveError::CapacityExceeded);
        }
        if !self.audit_can_append(1) {
            return Err(DeriveError::AuditFull);
        }
        if !rights.well_typed(target.kind()) || self.is_completion_target(target) {
            return Err(DeriveError::WrongRightType);
        }
        if !self.can_record_capability() {
            return Err(DeriveError::CapacityExceeded);
        }
        let record = self.install_root_capability(holder, rights, target)?;
        self.append_capability_history(record);
        Ok(record.handle)
    }

    /// Caller preflights rights, live slots, positions and audit capacity, then
    /// commits immutable history to the general arena or the delivery event in
    /// the same non-schedulable transaction. This helper only installs live state.
    fn install_root_capability(
        &mut self,
        holder: u32,
        rights: Rights,
        target: ObjectRef,
    ) -> Result<CapabilityRecord, DeriveError> {
        let (cap_id, handle) = self
            .allocate_capability_slot(None)
            .ok_or(DeriveError::CapacityExceeded)?;
        let created_at = self.audit.count as u32;
        let record = self.records.insert(CapabilityRecord {
            handle,
            cap_id,
            parent: None,
            holder,
            rights,
            target,
            target_generation: self.target_generation(target),
            created_at,
        })?;
        self.positions
            .register(handle, holder)
            .map_err(|_| DeriveError::CapacityExceeded)?;
        Ok(record)
    }

    /// 在**显式槽位**铸造一条根 Capability（切片 R：平台 actor 的固定槽区间）。
    ///
    /// 与 [`Self::mint_root_capability`] 的差别只有分配策略：平台 cap 必须落在预留区间内，
    /// 以免占用 ring3 见证程序内嵌句柄所用的最低空闲槽。`slot` 为 0、越界或已占用即失败。
    pub fn mint_root_capability_at(
        &mut self,
        holder: CapabilityLocation,
        slot: u32,
        rights: Rights,
        target: ObjectRef,
    ) -> Result<Handle, DeriveError> {
        if let Some(holder) = holder.holder_id().filter(|id| *id != KERNEL_ACTOR)
            && !self.space_capability_headroom(holder)
        {
            return Err(DeriveError::CapacityExceeded);
        }
        if !self.slots.slot_free(slot) {
            return Err(DeriveError::CapacityExceeded);
        }
        if !self.audit_can_append(1) {
            return Err(DeriveError::AuditFull);
        }
        if !rights.well_typed(target.kind()) || self.is_completion_target(target) {
            return Err(DeriveError::WrongRightType);
        }
        if !self.can_record_capability() {
            return Err(DeriveError::CapacityExceeded);
        }
        let record_holder = holder.holder_id().unwrap_or(KERNEL_ACTOR);
        let (cap_id, handle) = self
            .allocate_capability_slot(Some(slot))
            .ok_or(DeriveError::CapacityExceeded)?;
        let created_at = self.audit.count as u32;
        let record = self.records.insert(CapabilityRecord {
            handle,
            cap_id,
            parent: None,
            holder: record_holder,
            rights,
            target,
            target_generation: self.target_generation(target),
            created_at,
        })?;
        self.positions
            .register_location(handle, holder)
            .map_err(|_| DeriveError::CapacityExceeded)?;
        self.append_capability_history(record);
        Ok(handle)
    }

    /// 切片 L：创建一个异常源并铸造其根 Capability（holder 为 init Task）。
    ///
    /// 返回 `(source_id, cap_handle)`。追加 `ExcSourceCreated` Audit（§12.6）。
    pub fn exc_source_create(&mut self, kind: ExcKind) -> Result<(u32, Handle), ExcError> {
        if !self.audit_can_append(1) {
            return Err(ExcError::AuditFull);
        }
        if self.exc_sources.vacant_slot().is_none() {
            return Err(ExcError::Full);
        }
        let (slot, source_id) = self.exc_sources.reserve().ok_or(ExcError::Full)?;
        let cap = self
            .mint_root_capability(
                INIT_TASK_ID,
                EXC_SOURCE_RIGHTS,
                ObjectRef::ExcSource(source_id),
            )
            .map_err(|_| ExcError::Full)?;
        self.exc_sources.occupy(
            slot,
            ExcSource {
                id: source_id,
                kind,
                cap,
                subscribers: [None; MAX_SUBSCRIBERS],
                count: 0,
            },
        );
        self.audit_append(AuditEvent::ExcSourceCreated {
            source_id,
            cap,
            kind,
        });
        Ok((source_id, cap))
    }

    /// §12.6 `exc_source_destroy`：清空订阅者、从活动表删除源、追加销毁事件。
    ///
    /// 指向该源的 Capability 变为 stale token——细化层以 `target_live` 表达（源不在表中，
    /// 任何经它的授权都失败），与 `memseg_destroy`/`ns_destroy` 同口径：**不回收槽位**
    /// （异常源 cap 本就不入 `positions`，其槽由 `MAX_CAPABILITY_SLOTS` 兜住，登记为泄漏）。
    /// 成功动作 5 的「stale」在此不表现为 `SlotState::Stale`，而是目标不活。
    ///
    /// `ExcSourceId` **不复用**（`count` 保持，§3；`next_id` 因此仍单调）。
    /// 已 `Faulted` 且 `pending_exc.source_id` 指向本源的 Task **不受影响**（§12.6：源销毁
    /// 不改变其状态、不产生通知；它只能经 §8.2 的内核回收路径处置）。
    pub fn exc_source_destroy(&mut self, caller: u32, cap: Handle) -> Result<(), ExcError> {
        if !self.tasks.is_live(caller) {
            return Err(ExcError::NoSuchTask);
        }
        if self.slots.check(cap) != SlotState::Live {
            return Err(ExcError::NoSuchSource);
        }
        let source_id = self.source_for_cap(cap).ok_or(ExcError::NoSuchSource)?.id;
        let record = self.records.find(cap).ok_or(ExcError::NoSuchSource)?;
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(ExcError::NotHolder);
        }
        if !record.rights.contains(Right::ExcSourceDestroy) {
            return Err(ExcError::MissingRight);
        }
        if !self.audit_can_append(1) {
            return Err(ExcError::AuditFull);
        }
        // 成功动作 1/2/3：订阅集合随源对象一同消失；源从活动表移除（`count` 不减，
        // 故 `next_id` 不回头、`ExcSourceId` 不复用）。
        if let Some(index) = self.exc_sources.entries[..self.exc_sources.count]
            .iter()
            .position(|entry| entry.is_some_and(|source| source.id == source_id))
        {
            self.exc_sources.entries[index] = None;
        }
        // 成功动作 4：追加带对象类型的销毁事件。
        self.audit_append(AuditEvent::ObjectDestroyed {
            object_id: source_id,
            kind: ObjectKind::ExcSource,
        });
        Ok(())
    }

    fn source_for_cap(&self, cap: Handle) -> Option<&ExcSource> {
        let ObjectRef::ExcSource(id) = self.target_of(cap)? else {
            return None;
        };
        self.exc_sources.find(id)
    }

    /// 切片 L：`caller` 用持有的 `cap_id` 订阅 `kind`（§12.4）。
    ///
    /// 成功返回 source_id；失败不修改任何状态、不追加 Audit。
    pub fn exc_subscribe(
        &mut self,
        caller: u32,
        cap: Handle,
        kind: ExcKind,
    ) -> Result<u32, ExcError> {
        if !self.tasks.is_live(caller) {
            return Err(ExcError::NoSuchTask);
        }
        if !self.audit_can_append(1) {
            return Err(ExcError::AuditFull);
        }
        if self.slots.check(cap) != SlotState::Live {
            return Err(ExcError::NoSuchSource);
        }
        let source = self.source_for_cap(cap).ok_or(ExcError::NoSuchSource)?;
        let source_id = source.id;
        let record = self.records.find(cap).ok_or(ExcError::NoSuchSource)?;
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(ExcError::NotHolder);
        }
        if !record.rights.contains(Right::ExcSubscribe) {
            return Err(ExcError::MissingRight);
        }
        if source.kind != kind {
            return Err(ExcError::KindMismatch);
        }
        let source = self
            .exc_sources
            .find_mut(source_id)
            .ok_or(ExcError::NoSuchSource)?;
        if source.subscribers[..source.count]
            .iter()
            .flatten()
            .any(|task| *task == caller)
        {
            return Err(ExcError::AlreadySubscribed);
        }
        if source.count == MAX_SUBSCRIBERS {
            return Err(ExcError::Full);
        }
        source.subscribers[source.count] = Some(caller);
        source.count += 1;
        self.audit_append(AuditEvent::ExcSubscribed {
            source_id,
            task: caller,
            kind,
        });
        Ok(source_id)
    }

    /// 切片 L：`caller` 取消对 `cap_id` 所指源的订阅（§12.4）。
    pub fn exc_unsubscribe(&mut self, caller: u32, cap: Handle) -> Result<u32, ExcError> {
        if !self.tasks.is_live(caller) {
            return Err(ExcError::NoSuchTask);
        }
        if !self.audit_can_append(1) {
            return Err(ExcError::AuditFull);
        }
        if self.slots.check(cap) != SlotState::Live {
            return Err(ExcError::NoSuchSource);
        }
        let source = self.source_for_cap(cap).ok_or(ExcError::NoSuchSource)?;
        let source_id = source.id;
        let record = self.records.find(cap).ok_or(ExcError::NoSuchSource)?;
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(ExcError::NotHolder);
        }
        if !record.rights.contains(Right::ExcSubscribe) {
            return Err(ExcError::MissingRight);
        }
        let source = self
            .exc_sources
            .find_mut(source_id)
            .ok_or(ExcError::NoSuchSource)?;
        let Some(position) = source.subscribers[..source.count]
            .iter()
            .position(|task| task.is_some_and(|task| task == caller))
        else {
            return Err(ExcError::NotSubscribed);
        };
        for index in position..source.count - 1 {
            source.subscribers[index] = source.subscribers[index + 1];
        }
        source.subscribers[source.count - 1] = None;
        source.count -= 1;
        self.audit_append(AuditEvent::ExcUnsubscribed {
            source_id,
            task: caller,
        });
        Ok(source_id)
    }

    /// 切片 N：查询 `caller` 是否已订阅 `cap_id` 所指源的 `kind`；成功返回 source_id。
    ///
    /// 纯查询，不修改状态、不追加 Audit（§13.1）。
    pub fn exc_subscribed(&self, caller: u32, cap: Handle, kind: ExcKind) -> Result<u32, ExcError> {
        if !self.tasks.is_live(caller) {
            return Err(ExcError::NoSuchTask);
        }
        if self.slots.check(cap) != SlotState::Live {
            return Err(ExcError::NoSuchSource);
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(ExcError::NotHolder);
        }
        if self
            .rights_of(cap)
            .is_none_or(|r| !r.contains(Right::ExcSubscribe))
        {
            return Err(ExcError::MissingRight);
        }
        let source = self.source_for_cap(cap).ok_or(ExcError::NoSuchSource)?;
        if source.kind != kind {
            return Err(ExcError::KindMismatch);
        }
        if !source.subscribers[..source.count]
            .iter()
            .flatten()
            .any(|task| *task == caller)
        {
            return Err(ExcError::NotSubscribed);
        }
        Ok(source.id)
    }

    /// 切片 L：内核侧登记订阅（不经理 Capability 门控），供平台初始化使用。
    fn exc_source_add_subscriber(&mut self, source_id: u32, task: u32) -> Result<(), ExcError> {
        if !self.tasks.is_live(task) {
            return Err(ExcError::NoSuchTask);
        }
        if !self.audit_can_append(1) {
            return Err(ExcError::AuditFull);
        }
        let kind = self
            .exc_sources
            .find(source_id)
            .ok_or(ExcError::NoSuchSource)?
            .kind;
        let source = self
            .exc_sources
            .find_mut(source_id)
            .ok_or(ExcError::NoSuchSource)?;
        if source.subscribers[..source.count]
            .iter()
            .flatten()
            .any(|subscriber| *subscriber == task)
        {
            return Err(ExcError::AlreadySubscribed);
        }
        if source.count == MAX_SUBSCRIBERS {
            return Err(ExcError::Full);
        }
        source.subscribers[source.count] = Some(task);
        source.count += 1;
        self.audit_append(AuditEvent::ExcSubscribed {
            source_id,
            task,
            kind,
        });
        Ok(())
    }

    /// 切片 L：`raise_exception`——追加 `ExceptionRaised` 并向每个订阅者递送通知（§12.5）。
    ///
    /// BlockedRecv 的订阅者走直投：`set_pending` 写入 pending 并置 Ready，追加
    /// `MessageSent`+`MessageReceived`；其余订阅者入 IPC 队列，追加 `MessageSent`。
    /// 容量在修改任何状态前预检，保证原子性。
    /// §12.5：`raise_exception` 的**完整形态**——带 `faulting_task`。
    ///
    /// **硬件执行异常**：前置 4 要求 `faulting_task` 必须是 `Running`（否则 `NotRunning`，
    /// 且状态原子不变）；成功动作 3 把它置 `Faulted`、写入唯一 `pending_exc`、并追加
    /// `TaskStateChanged(→ Faulted)`。随后仍按订阅表递送通知——§12.9 规定**未订阅**也照样
    /// 进入 `Faulted`（只是不产生通知），故状态迁移与递送是两件事。
    /// 非硬件异常（`SyscallTrap`）不触碰 Task 状态，与 [`Self::exc_raise`] 等价。
    fn check_exc_raise(
        &self,
        source_id: u32,
        kind: ExcKind,
        extra_audit: usize,
    ) -> Result<(), ExcError> {
        let source = self
            .exc_sources
            .find(source_id)
            .ok_or(ExcError::NoSuchSource)?;
        if source.kind != kind {
            return Err(ExcError::KindMismatch);
        }
        let direct = source.subscribers[..source.count]
            .iter()
            .flatten()
            .filter(|&&task| self.tasks.is_blocked_recv(task))
            .count();
        let queued = source.count - direct;
        if !self.audit_can_append(extra_audit + 1 + 3 * direct + queued) {
            return Err(ExcError::AuditFull);
        }
        if self.ipc.count + queued > MAX_MESSAGES || !self.ipc.can_allocate_ids(source.count) {
            return Err(ExcError::Full);
        }
        Ok(())
    }

    pub fn exc_raise_on(
        &mut self,
        source_id: u32,
        kind: ExcKind,
        faulting_task: u32,
    ) -> Result<RaiseOutcome, ExcError> {
        if !kind.is_hardware() {
            return self.exc_raise(source_id, kind);
        }
        let source = self
            .exc_sources
            .find(source_id)
            .ok_or(ExcError::NoSuchSource)?;
        if source.kind != kind {
            return Err(ExcError::KindMismatch);
        }
        self.check_exc_raise(source_id, kind, 1)?;
        // 前置 4 由 `fault` 内部校验；失败时此处无任何写入（原子）。
        self.tasks
            .fault(faulting_task, source_id, kind)
            .map_err(|_| ExcError::NotRunning)?;
        self.audit_append(AuditEvent::TaskStateChanged {
            task_id: faulting_task,
            status: TaskStatus::Faulted,
        });
        self.exc_raise(source_id, kind)
    }

    pub fn exc_raise(&mut self, source_id: u32, kind: ExcKind) -> Result<RaiseOutcome, ExcError> {
        self.check_exc_raise(source_id, kind, 0)?;
        let source = self
            .exc_sources
            .find(source_id)
            .ok_or(ExcError::NoSuchSource)?;
        if source.kind != kind {
            return Err(ExcError::KindMismatch);
        }
        let mut subscribers = [None; MAX_SUBSCRIBERS];
        let mut count = 0;
        for task in source.subscribers[..source.count].iter().flatten() {
            subscribers[count] = Some(*task);
            count += 1;
        }
        let direct = subscribers[..count]
            .iter()
            .flatten()
            .filter(|task| self.tasks.is_blocked_recv(**task))
            .count();
        let queued = count - direct;
        let audit_events = 1 + direct * 3 + queued;
        if !self.audit_can_append(audit_events) {
            return Err(ExcError::AuditFull);
        }
        if queued > 0 && self.ipc.count + queued > MAX_MESSAGES {
            return Err(ExcError::Full);
        }
        if !self.ipc.can_allocate_ids(count) {
            return Err(ExcError::Full);
        }
        let payload = exc_notification_payload(source_id, kind);
        self.audit_append(AuditEvent::ExceptionRaised { source_id, kind });
        let mut delivered = 0;
        let mut pending = 0;
        let mut first_message_id = 0;
        let mut woken = None;
        let mut woken_tasks = 0;
        for task in subscribers[..count].iter().flatten().copied() {
            let message_id = self.ipc.allocate_id();
            if first_message_id == 0 {
                first_message_id = message_id;
            }
            let message = IpcMessage {
                id: message_id,
                sender: KERNEL_ACTOR,
                sender_generation: 0,
                receiver: task,
                payload,
                capabilities: [Handle::ZERO; MAX_MESSAGE_CAPABILITIES],
                capability_count: 0,
                // STAB-4e：内核 actor 归内核域 0，不占用任何用户域的额度。
                sender_space: KERNEL_ACTOR,
            };
            // §6.3: all delivery capacity was preflighted; send precedes wake/receive.
            self.audit_append(AuditEvent::MessageSent {
                message_id,
                sender: KERNEL_ACTOR,
                receiver: task,
            });
            if self.tasks.is_blocked_recv(task) {
                self.set_pending_task(task, message)
                    .map_err(|_| ExcError::NoSuchTask)?;
                self.audit_append(AuditEvent::MessageReceived {
                    message_id,
                    receiver: task,
                });
                pending += 1;
                woken_tasks |= 1 << task;
                if woken.is_none() {
                    woken = Some(task);
                }
            } else {
                self.ipc.send(message).map_err(|_| ExcError::Full)?;
            }
            delivered += 1;
        }
        Ok(RaiseOutcome {
            delivered,
            pending,
            message_id: first_message_id,
            payload,
            woken,
            woken_tasks,
        })
    }

    /// 切片 L：平台初始化——显式创建两个预定义异常源，并实证一次 pending 直投。
    ///
    /// task 2 订阅 page_fault_source 后进入 BlockedRecv；`exc_raise` 直投写入其
    /// pending 并置 Ready，随后取回消息，留证于 `exc_boot`。
    pub fn platform_init(&mut self) -> Result<(), ExcError> {
        let (page_fault_source, _) = self.exc_source_create(ExcKind::PageFault)?;
        let _ = self.exc_source_create(ExcKind::SyscallTrap)?;
        self.create_task(2).map_err(|_| ExcError::Full)?;
        // DG-7-1c-d：平台任务随内核启动，保留铸设备窗口的权限。
        if let Some(task) = self.tasks.find_mut(2) {
            task.device_authority = true;
        }
        self.exc_source_add_subscriber(page_fault_source, 2)?;
        self.block_recv_task(2).map_err(|_| ExcError::NoSuchTask)?;
        let outcome = self.exc_raise(page_fault_source, ExcKind::PageFault)?;
        let message = self.tasks.take_pending(2);
        let task_ready_after = self
            .tasks
            .find(2)
            .is_some_and(|task| task.status == TaskStatus::Ready);
        self.exc_boot = Some(ExcBootRecord {
            delivered: outcome.delivered,
            pending: outcome.pending,
            message_id: message.map(|message| message.id).unwrap_or(0),
            payload: message.map(|message| message.payload).unwrap_or(0),
            task_ready_after,
            audit_raised: self.exc_audit_counts().raised,
        });
        Ok(())
    }

    /// 切片 L：四类异常相关 Audit 事件的计数。
    pub fn exc_audit_counts(&self) -> ExcAuditCounts {
        let mut counts = ExcAuditCounts {
            created: 0,
            subscribed: 0,
            unsubscribed: 0,
            raised: 0,
        };
        let log = self.audit;
        log.for_each(|event| match event {
            AuditEvent::ExcSourceCreated { .. } => counts.created += 1,
            AuditEvent::ExcSubscribed { .. } => counts.subscribed += 1,
            AuditEvent::ExcUnsubscribed { .. } => counts.unsubscribed += 1,
            AuditEvent::ExceptionRaised { .. } => counts.raised += 1,
            _ => {}
        });
        counts
    }

    /// §4.4 `cap_derive`：`caller` 用持有的 `parent` 派生一个子 Capability。
    ///
    /// 失败不修改状态。检查顺序：槽位 → 父持有 → 目标存活 → `Derive` 权限 →
    /// 权限子集（`RightsExceeded`）→ 类型匹配（`WrongRightType`）。
    pub fn derive_capability(
        &mut self,
        caller: u32,
        parent: Handle,
        rights: Rights,
    ) -> Result<Handle, DeriveError> {
        let caller = self.space_of(caller);
        match self.slots.check(parent) {
            SlotState::Free => return Err(DeriveError::NoSuchParent),
            SlotState::Stale => return Err(DeriveError::StaleHandle),
            SlotState::Live => {}
        }
        if self.holder_of(parent) != Some(self.space_of(caller)) {
            return Err(DeriveError::ParentNotHeld);
        }
        let target = self.target_of(parent).ok_or(DeriveError::NoSuchParent)?;
        if !self.cap_target_live(parent) {
            return Err(DeriveError::TargetDead);
        }
        let parent_rights = self.rights_of(parent).ok_or(DeriveError::NoSuchParent)?;
        if !parent_rights.contains(Right::Derive) {
            return Err(DeriveError::MissingDerive);
        }
        if !rights.subset_of(parent_rights) {
            return Err(DeriveError::RightsEscalation);
        }
        if !rights.well_typed(target.kind()) || self.is_completion_target(target) {
            return Err(DeriveError::WrongRightType);
        }
        if !self.audit_can_append(1) {
            return Err(DeriveError::AuditFull);
        }
        if !self.can_record_capability() || !self.space_capability_headroom(caller) {
            return Err(DeriveError::CapacityExceeded);
        }
        let (cap_id, handle) = self
            .allocate_capability_slot(None)
            .ok_or(DeriveError::CapacityExceeded)?;
        let created_at = self.audit.count as u32;
        let record = self.records.insert(CapabilityRecord {
            handle,
            cap_id,
            parent: Some(parent),
            holder: caller,
            rights,
            target,
            target_generation: self.target_generation(target),
            created_at,
        })?;
        self.positions
            .register(handle, caller)
            .map_err(|_| DeriveError::CapacityExceeded)?;
        self.append_capability_history(record);
        self.audit_append(AuditEvent::CapabilityDerived {
            cap: handle,
            parent,
            holder: caller,
        });
        Ok(handle)
    }

    /// S2-D4：§8.1 步骤 6 的派生变体——子 Capability **落在指定 Task 手中**（而非调用者）。
    ///
    /// 除位置与 `holder` 外与 [`Self::derive_capability`] 同：父必须在调用者手中、目标存活、
    /// 子权限 ⊆ 父权限且类型匹配。用于 `task_create` 从 `parent_ns_cap` 派生新 Task 的
    /// 结构性根 Namespace Capability。
    pub fn derive_capability_to_holder(
        &mut self,
        caller: u32,
        parent: Handle,
        rights: Rights,
        holder: u32,
    ) -> Result<Handle, DeriveError> {
        self.derive_capability_to_holder_in_slot(caller, parent, rights, holder, None)
    }

    /// ISSUE-AUTH-003：同 [`Self::derive_capability_to_holder`]，但子 Capability 落在显式槽位。
    ///
    /// 内部 Task 的结构根必须使用预留槽区间，避免平移 init 机器码内嵌的派生句柄。
    pub fn derive_capability_to_holder_at(
        &mut self,
        caller: u32,
        parent: Handle,
        rights: Rights,
        holder: u32,
        slot: u32,
    ) -> Result<Handle, DeriveError> {
        self.derive_capability_to_holder_in_slot(caller, parent, rights, holder, Some(slot))
    }

    fn derive_capability_to_holder_in_slot(
        &mut self,
        caller: u32,
        parent: Handle,
        rights: Rights,
        holder: u32,
        slot: Option<u32>,
    ) -> Result<Handle, DeriveError> {
        let holder = self.space_of(holder);
        match self.slots.check(parent) {
            SlotState::Free => return Err(DeriveError::NoSuchParent),
            SlotState::Stale => return Err(DeriveError::StaleHandle),
            SlotState::Live => {}
        }
        if self.holder_of(parent) != Some(self.space_of(caller)) {
            return Err(DeriveError::ParentNotHeld);
        }
        let target = self.target_of(parent).ok_or(DeriveError::NoSuchParent)?;
        if !self.cap_target_live(parent) {
            return Err(DeriveError::TargetDead);
        }
        let parent_rights = self.rights_of(parent).ok_or(DeriveError::NoSuchParent)?;
        if !parent_rights.contains(Right::Derive) {
            return Err(DeriveError::MissingDerive);
        }
        if !rights.subset_of(parent_rights) {
            return Err(DeriveError::RightsEscalation);
        }
        if !rights.well_typed(target.kind()) || self.is_completion_target(target) {
            return Err(DeriveError::WrongRightType);
        }
        if !self.audit_can_append(1) {
            return Err(DeriveError::AuditFull);
        }
        if !self.can_record_capability() || !self.space_capability_headroom(holder) {
            return Err(DeriveError::CapacityExceeded);
        }
        if let Some(slot) = slot
            && !self.slots.slot_free(slot)
        {
            return Err(DeriveError::CapacityExceeded);
        }
        let (cap_id, handle) = self
            .allocate_capability_slot(slot)
            .ok_or(DeriveError::CapacityExceeded)?;
        let created_at = self.audit.count as u32;
        let record = self.records.insert(CapabilityRecord {
            handle,
            cap_id,
            parent: Some(parent),
            holder,
            rights,
            target,
            target_generation: self.target_generation(target),
            created_at,
        })?;
        self.positions
            .register(handle, holder)
            .map_err(|_| DeriveError::CapacityExceeded)?;
        self.append_capability_history(record);
        self.audit_append(AuditEvent::CapabilityDerived {
            cap: handle,
            parent,
            holder,
        });
        Ok(handle)
    }

    // -----------------------------------------------------------------------
    // SPEC-081：§11 Namespace 路径操作（切片 AJ）
    // -----------------------------------------------------------------------

    /// SPEC-081：`cap` 必须由 `caller` 持有、可用、指向活动 Namespace 且含 `right`；
    /// 成功返回该 Namespace 的 id。七个 `ns_*` 操作共用的前置入口。
    pub fn authorize_namespace(
        &self,
        caller: u32,
        cap: Handle,
        right: Right,
    ) -> Result<u32, NsError> {
        if !self.tasks.is_live(caller) {
            return Err(NsError::InvalidCaller);
        }
        match self.slots.check(cap) {
            SlotState::Free => return Err(NsError::InvalidCap),
            SlotState::Stale => return Err(NsError::InvalidNamespace),
            SlotState::Live => {}
        }
        let target = self.target_of(cap).ok_or(NsError::InvalidCap)?;
        let ObjectRef::Namespace(ns) = target else {
            return Err(NsError::InvalidNamespace);
        };
        if !self.target_live(target) {
            return Err(NsError::InvalidNamespace);
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(NsError::NotHeld);
        }
        let rights = self.rights_of(cap).ok_or(NsError::InvalidCap)?;
        if !rights.contains(right) {
            return Err(NsError::MissingRight(right));
        }
        Ok(ns)
    }

    /// SPEC-081 / §11.8：`ns` 是否是任一**活动** Task 的结构性根 Namespace。
    ///
    /// 按 **Namespace** 而非 Capability 判定（规范原文是「该 Namespace 不是任何活动 Task 的
    /// 结构性根 Namespace」）：即使要销毁的是指向该 ns 的另一个 Capability，只要该 ns 仍是某
    /// 活动 Task 的根，销毁就必须被拒绝。
    pub fn is_structural_root_namespace(&self, ns: u32) -> bool {
        self.tasks.entries.iter().flatten().any(|task| {
            task.status != TaskStatus::Dead
                && task.root_ns_cap != Handle::ZERO
                && self.target_of(task.root_ns_cap) == Some(ObjectRef::Namespace(ns))
        })
    }

    /// SPEC-081 / §11.3 前置 4：`cap` 是否是任一活动 Task 的结构性根 Namespace Capability。
    fn is_structural_root_ns_cap(&self, cap: Handle) -> bool {
        self.tasks
            .entries
            .iter()
            .flatten()
            .any(|task| task.status != TaskStatus::Dead && task.root_ns_cap == cap)
    }

    /// SPEC-081：`cap` 是否「可用」（槽活动 + 目标存活）。§11.4/§11.6 的 stale token 清理
    /// 路径**不**要求这一点，故单列一个判定。
    fn is_usable_cap(&self, cap: Handle) -> bool {
        matches!(self.slots.check(cap), SlotState::Live)
            && self
                .target_of(cap)
                .is_some_and(|target| self.target_live(target))
    }

    /// 最小未用且未被历史 Capability 引用的 Namespace id。
    /// 已销毁对象若重用 id，旧 cap 的 `target_live` 会错误地重新变真。
    fn next_namespace_id(&self) -> u32 {
        let mut candidate = 1;
        loop {
            let used = self
                .namespaces
                .iter()
                .flatten()
                .any(|namespace| namespace.id == candidate);
            let historically_referenced = (0..self.cap_history_count)
                .filter_map(|index| CAPABILITY_HISTORY_ARENA.get(self.cap_history, index))
                .any(|record| record.target == ObjectRef::Namespace(candidate));
            if !used && !historically_referenced {
                return candidate;
            }
            candidate += 1;
        }
    }

    /// SPEC-081：更新某 Namespace 的条目计数（`NamespaceObject.entries` 只用于上报/见证，
    /// 真实内容在 [`NsEntryTable`]）。
    fn set_namespace_entry_count(&mut self, ns: u32, entries: usize) {
        if let Some(object) = self
            .namespaces
            .iter_mut()
            .flatten()
            .find(|object| object.id == ns)
        {
            object.entries = entries;
        }
    }

    /// SPEC-081 / §11.5、§11.7：从**非调用者持有**的父项派生（路径授权语义）。
    ///
    /// 与 [`Self::derive_capability`] 的差别：父项不要求由 `caller` 持有（`ns_resolve` 的父项
    /// 就在 Namespace 里），且子 Capability 的落点由 `location` 指定。`record.holder` 记为
    /// `caller`——位于 Namespace 中的 Capability 没有 Task 持有者（§4.6），`caller` 是唯一
    /// 可归属的 actor（登记见设计文档 §5 第 4 条）。
    fn derive_capability_at(
        &mut self,
        caller: u32,
        parent: Handle,
        rights: Rights,
        location: CapabilityLocation,
    ) -> Result<Handle, NsError> {
        let holder = location.holder_id().unwrap_or(caller);
        match self.slots.check(parent) {
            SlotState::Free => return Err(NsError::InvalidCap),
            SlotState::Stale => return Err(NsError::MountTargetDead),
            SlotState::Live => {}
        }
        let target = self.target_of(parent).ok_or(NsError::InvalidCap)?;
        if !self.cap_target_live(parent) {
            return Err(NsError::MountTargetDead);
        }
        let parent_rights = self.rights_of(parent).ok_or(NsError::InvalidCap)?;
        if !parent_rights.contains(Right::Derive) {
            return Err(NsError::NotDelegable);
        }
        if !rights.subset_of(parent_rights) {
            return Err(NsError::RightsExceeded);
        }
        if !rights.well_typed(target.kind()) {
            return Err(NsError::WrongRightType);
        }
        if !self.audit_can_append(1) {
            return Err(NsError::AuditFull);
        }
        if !self.can_record_capability() {
            return Err(NsError::CapacityExceeded);
        }
        if let CapabilityLocation::HeldByTask(holder) = location
            && !self.space_capability_headroom(holder)
        {
            return Err(NsError::CapacityExceeded);
        }
        let (cap_id, handle) = self
            .allocate_capability_slot(None)
            .ok_or(NsError::CapacityExceeded)?;
        let created_at = self.audit.count as u32;
        let record = self
            .records
            .insert(CapabilityRecord {
                handle,
                cap_id,
                parent: Some(parent),
                holder,
                rights,
                target,
                target_generation: self.target_generation(target),
                created_at,
            })
            .map_err(|_| NsError::CapacityExceeded)?;
        self.positions
            .register_location(handle, location)
            .map_err(|_| NsError::CapacityExceeded)?;
        self.append_capability_history(record);
        self.audit_append(AuditEvent::CapabilityDerived {
            cap: handle,
            parent,
            holder,
        });
        Ok(handle)
    }

    /// SPEC-081 / §11.2 `ns_create`：建空 Namespace 并铸造调用者持有的完整根 Capability。
    ///
    /// §11.2 声明「无失败分支」；细化层的元数据空间耗尽（槽/对象/审计容量）映射为
    /// [`NsError::CapacityExceeded`]/[`NsError::AuditFull`]，属 §6.2 明确排除的资源可用性问题。
    pub fn ns_create(&mut self, caller: u32) -> Result<Handle, NsError> {
        if !self.tasks.is_live(caller) {
            return Err(NsError::InvalidCaller);
        }
        let object_slot = self
            .namespaces
            .iter()
            .position(|slot| slot.is_none())
            .ok_or(NsError::CapacityExceeded)?;
        // 根 Capability 落在预留区间的**第一个空闲槽**：`ns_destroy` 只销毁对象、不释放仍被
        // 调用者持有的根 Capability，故不能按对象槽索引直接映射到 cap 槽。
        let cap_slot = (NS_ROOT_CAP_SLOT_BASE
            ..NS_ROOT_CAP_SLOT_BASE + MAX_NAMESPACE_OBJECTS as u32)
            .find(|slot| self.slots.slot_free(*slot))
            .ok_or(NsError::CapacityExceeded)?;
        if !self.audit_can_append(2) {
            return Err(NsError::AuditFull);
        }
        let ns_id = self.next_namespace_id();
        let handle = self
            .mint_root_capability_at(
                CapabilityLocation::HeldByTask(self.space_of(caller)),
                cap_slot,
                NAMESPACE_RIGHTS,
                ObjectRef::Namespace(ns_id),
            )
            .map_err(|_| NsError::CapacityExceeded)?;
        self.namespaces[object_slot] = Some(NamespaceObject {
            id: ns_id,
            creator: caller,
            node: LOCAL_NODE,
            entries: 0,
        });
        self.namespace_count += 1;
        self.audit_append(AuditEvent::ObjectCreated {
            object_id: ns_id,
            kind: ObjectKind::Namespace,
        });
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: handle,
            holder: self.space_of(caller),
        });
        Ok(handle)
    }

    /// SPEC-081 / §11.3 `ns_bind`：把调用者持有的 `cap` 移到 `InNamespace(ns, path)`。
    pub fn ns_bind(
        &mut self,
        caller: u32,
        ns_cap: Handle,
        path: Path,
        cap: Handle,
    ) -> Result<(), NsError> {
        let ns = self.authorize_namespace(caller, ns_cap, Right::NsBind)?;
        match self.slots.check(cap) {
            SlotState::Free | SlotState::Stale => return Err(NsError::InvalidCap),
            SlotState::Live => {}
        }
        self.target_of(cap).ok_or(NsError::InvalidCap)?;
        if !self.cap_target_live(cap) {
            return Err(NsError::TargetDead);
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(NsError::NotHeld);
        }
        if self.is_structural_root_ns_cap(cap) {
            return Err(NsError::StructuralCap);
        }
        if self.ns_entries.find_in(ns, &path).is_some()
            || self.ns_entries.has_terminal_ancestor(ns, &path)
            || self.ns_entries.has_descendant(ns, &path)
        {
            self.ns_rejects.overlaps += 1;
            return Err(NsError::Overlap);
        }
        let slot = self
            .ns_entries
            .free_slot()
            .ok_or(NsError::CapacityExceeded)?;
        let gate_loss = self.gate_cap_loss_plan(&[cap], None);
        if !self.preflight_gate_cap_loss(gate_loss, 2, caller, false) {
            return Err(NsError::AuditFull);
        }
        let from = self
            .positions
            .find(cap)
            .map(|position| position.location)
            .ok_or(NsError::NotHeld)?;
        self.positions
            .move_to_namespace(cap, self.space_of(caller), ns)
            .map_err(|_| NsError::NotHeld)?;
        self.ns_entries.store(
            slot,
            NsEntry {
                ns,
                path,
                kind: NsEntryKind::Bound,
                cap,
                creator: caller,
                target_ns: 0,
            },
        );
        let entries = self.ns_entries.count_in(ns);
        self.set_namespace_entry_count(ns, entries);
        self.audit_append(AuditEvent::CapabilityMoved {
            cap,
            from,
            to: CapabilityLocation::InNamespace(ns),
        });
        self.audit_append(AuditEvent::NsBound { ns, path, cap });
        self.commit_gate_cap_loss(gate_loss);
        Ok(())
    }

    /// SPEC-081 / §11.4 `ns_unbind`：删条目并把 `cap` 取回调用者手中。
    ///
    /// 被绑定 Capability 的**目标可以已经销毁**——stale token 仍可取回（§11.4 明示）。
    pub fn ns_unbind(
        &mut self,
        caller: u32,
        ns_cap: Handle,
        path: Path,
    ) -> Result<Handle, NsError> {
        let ns = self.authorize_namespace(caller, ns_cap, Right::NsUnbind)?;
        let (slot, entry) = self
            .ns_entries
            .find_in(ns, &path)
            .ok_or(NsError::NotFound)?;
        if entry.kind != NsEntryKind::Bound {
            return Err(NsError::NotFound);
        }
        if !self.audit_can_append(2) {
            return Err(NsError::AuditFull);
        }
        // STAB-3：失败不得改变状态。活动 token 必须先在位置表中确认，才清除条目。
        let holder = self.space_of(caller);
        let retired = self.retired_capability(entry.cap);
        if !retired
            && !self
                .positions
                .find(entry.cap)
                .is_some_and(|position| position.location == CapabilityLocation::InNamespace(ns))
        {
            return Err(NsError::NotFound);
        }
        self.ns_entries.clear(slot);
        let entries = self.ns_entries.count_in(ns);
        self.set_namespace_entry_count(ns, entries);
        // 撤销后容器保留失效身份；释放只返回该身份，不重建位置或授权。
        if !retired {
            self.positions
                .move_from_namespace(entry.cap, ns, holder)
                .expect("preflighted namespace position");
            self.audit_append(AuditEvent::CapabilityMoved {
                cap: entry.cap,
                from: CapabilityLocation::InNamespace(ns),
                to: CapabilityLocation::HeldByTask(holder),
            });
        }
        self.audit_append(AuditEvent::NsUnbound {
            ns,
            path,
            cap: entry.cap,
        });
        Ok(entry.cap)
    }

    /// SPEC-081 / §11.5 `ns_mount`：把 `source` Namespace 挂到 `destination` 的 `path` 上。
    pub fn ns_mount(
        &mut self,
        caller: u32,
        destination_cap: Handle,
        path: Path,
        source_cap: Handle,
    ) -> Result<(), NsError> {
        let destination = self.authorize_namespace(caller, destination_cap, Right::NsMount)?;
        match self.slots.check(source_cap) {
            SlotState::Free => return Err(NsError::InvalidCap),
            SlotState::Stale => return Err(NsError::InvalidNamespace),
            SlotState::Live => {}
        }
        let target = self.target_of(source_cap).ok_or(NsError::InvalidCap)?;
        let ObjectRef::Namespace(source) = target else {
            return Err(NsError::InvalidNamespace);
        };
        if !self.target_live(target) {
            return Err(NsError::InvalidNamespace);
        }
        if self.holder_of(source_cap) != Some(self.space_of(caller)) {
            return Err(NsError::NotHeld);
        }
        let source_rights = self.rights_of(source_cap).ok_or(NsError::InvalidCap)?;
        if !source_rights.contains(Right::NsResolve) || !source_rights.contains(Right::Derive) {
            return Err(NsError::NotDelegable);
        }
        // 前置 6「同一节点」：单机细化层恒满足（跨节点挂载不在本实现范围，登记）。
        if self.ns_entries.find_in(destination, &path).is_some()
            || self.ns_entries.has_terminal_ancestor(destination, &path)
            || self.ns_entries.has_descendant(destination, &path)
        {
            self.ns_rejects.overlaps += 1;
            return Err(NsError::Overlap);
        }
        if self.namespace_reaches(source, destination) {
            self.ns_rejects.cycles += 1;
            return Err(NsError::MountCycle);
        }
        let slot = self
            .ns_entries
            .free_slot()
            .ok_or(NsError::CapacityExceeded)?;
        if !self.audit_can_append(2) {
            return Err(NsError::AuditFull);
        }
        // 成功动作 1/2：派生权限恰为 `{NsResolve, Derive}` 的子 Capability，直接放入
        // `InNamespace(destination, path)`；`source_cap` 仍由调用者持有。
        let child_rights = Rights::from_rights(&[Right::NsResolve, Right::Derive]);
        let child = self.derive_capability_at(
            caller,
            source_cap,
            child_rights,
            CapabilityLocation::InNamespace(destination),
        )?;
        self.ns_entries.store(
            slot,
            NsEntry {
                ns: destination,
                path,
                kind: NsEntryKind::Mount,
                cap: child,
                creator: caller,
                target_ns: source,
            },
        );
        let entries = self.ns_entries.count_in(destination);
        self.set_namespace_entry_count(destination, entries);
        self.audit_append(AuditEvent::NsMounted {
            ns: destination,
            path,
            source_ns: source,
            cap: child,
        });
        Ok(())
    }

    /// SPEC-081 / §11.6 `ns_unmount`：删挂载条目与挂载子 Capability 的位置。
    ///
    /// 源 Namespace 已销毁、挂载 Capability 已 stale 均**不**构成失败（§11.6 明示）。
    pub fn ns_unmount(&mut self, caller: u32, ns_cap: Handle, path: Path) -> Result<(), NsError> {
        let ns = self.authorize_namespace(caller, ns_cap, Right::NsUnmount)?;
        let (slot, entry) = self
            .ns_entries
            .find_in(ns, &path)
            .ok_or(NsError::NotFound)?;
        if entry.kind != NsEntryKind::Mount {
            return Err(NsError::NotFound);
        }
        if !self.audit_can_append(2) {
            return Err(NsError::AuditFull);
        }
        self.ns_entries.clear(slot);
        let entries = self.ns_entries.count_in(ns);
        self.set_namespace_entry_count(ns, entries);
        // §11.6 / §4.6：**只删除位置**（`CapRecord` 不变）；已经解析出去的子 Capability 不受影响。
        // STAB-3：已撤销的失效身份没有活动位置，也不重复产生 drop 事件。
        if !self.retired_capability(entry.cap) {
            self.positions.remove(entry.cap);
            self.audit_append(AuditEvent::CapabilityDropped { cap: entry.cap });
        }
        self.audit_append(AuditEvent::NsUnmounted {
            ns,
            path,
            cap: entry.cap,
        });
        Ok(())
    }

    /// SPEC-081 / §11.7 `ns_resolve`：按路径解析并派生新 Capability 到调用者手中。
    pub fn ns_resolve(
        &mut self,
        caller: u32,
        ns_cap: Handle,
        path: Path,
        requested_rights: Rights,
    ) -> Result<Handle, NsError> {
        let start_ns = self.authorize_namespace(caller, ns_cap, Right::NsResolve)?;
        let mut current_ns = start_ns;
        let mut index = 0usize;
        // 起始父项是调用者持有的 `ns_cap`（路径为空时即它本身）；每遇到一个条目就前推。
        let mut parent = ns_cap;
        let mut mounts = [Handle::ZERO; MAX_PATH_COMPONENTS];
        let mut mount_count = 0usize;

        while index < path.len() {
            let (consumed, entry) = self
                .match_entry_prefix(current_ns, &path, index)
                .ok_or(NsError::NotFound)?;
            index += consumed;
            match entry.kind {
                NsEntryKind::Bound => {
                    if index != path.len() {
                        // §11.7 算法 3：`Bound` 后仍有剩余分量。
                        self.ns_rejects.non_directory += 1;
                        return Err(NsError::NotDirectory);
                    }
                    parent = entry.cap;
                }
                NsEntryKind::Mount => {
                    // §11.7 算法 4：挂载 Capability 必须可用（槽活动 + 目标存活，stale Mount
                    // 因此在此得 `MountTargetDead`），且目标是 Namespace 且有 `NsResolve`。
                    if !self.is_usable_cap(entry.cap) {
                        return Err(NsError::MountTargetDead);
                    }
                    let rights = self.rights_of(entry.cap).ok_or(NsError::MountTargetDead)?;
                    if !rights.contains(Right::NsResolve) {
                        return Err(NsError::NotDelegable);
                    }
                    if index == path.len() {
                        // 挂载点恰为路径末端：以挂载 Capability 为派生父项。
                        parent = entry.cap;
                    } else {
                        if mount_count == MAX_PATH_COMPONENTS {
                            return Err(NsError::NotFound);
                        }
                        mounts[mount_count] = entry.cap;
                        mount_count += 1;
                        current_ns = entry.target_ns;
                    }
                }
            }
        }

        // 算法 5/6：最终父项可用、含 `Derive`，且 `requested_rights` 是它的合法子集。
        self.target_of(parent).ok_or(NsError::TargetDead)?;
        if !self.cap_target_live(parent) {
            return Err(NsError::TargetDead);
        }
        let parent_rights = self.rights_of(parent).ok_or(NsError::TargetDead)?;
        if !parent_rights.contains(Right::Derive) {
            return Err(NsError::NotDelegable);
        }
        if !requested_rights.subset_of(parent_rights) {
            return Err(NsError::RightsExceeded);
        }
        if !self.audit_can_append(2) {
            return Err(NsError::AuditFull);
        }
        // 算法 7：派生新 Capability 放到 `HeldBy(caller)`；父项保持在 Namespace 中不变。
        let handle = self.derive_capability_at(
            caller,
            parent,
            requested_rights,
            CapabilityLocation::HeldByTask(self.space_of(caller)),
        )?;
        let mut mount_list = [Handle::ZERO; MAX_PATH_COMPONENTS];
        let mut i = 0;
        while i < mount_count {
            mount_list[i] = mounts[i];
            i += 1;
        }
        self.audit_append(AuditEvent::NsResolved {
            start_cap: ns_cap,
            path,
            mount_count: mount_count as u8,
            mounts: mount_list,
            parent,
            cap: handle,
        });
        Ok(handle)
    }

    /// SPEC-081 / §11.8 `ns_destroy`：删 Namespace 的全部条目与对象。
    pub fn ns_destroy(&mut self, caller: u32, ns_cap: Handle) -> Result<(), NsError> {
        let ns = self.authorize_namespace(caller, ns_cap, Right::NsDestroy)?;
        if self.is_structural_root_namespace(ns) {
            return Err(NsError::StructuralCap);
        }
        // 每个条目同时记录位置删除及对应的 Namespace 操作。
        let entry_count = self.ns_entries.count_in(ns);
        if !self.audit_can_append(entry_count * 2 + 1) {
            return Err(NsError::AuditFull);
        }
        // 收集待删条目（先取值再改，避免闭包借用冲突）。
        let mut doomed = [None; MAX_NS_ENTRIES];
        let mut doomed_count = 0usize;
        self.ns_entries.for_each(|entry| {
            if entry.ns == ns && doomed_count < MAX_NS_ENTRIES {
                doomed[doomed_count] = Some(entry);
                doomed_count += 1;
            }
        });
        self.ns_entries.clear_namespace(ns);
        let mut i = 0;
        while i < doomed_count {
            let entry = doomed[i].expect("collected namespace entry");
            let cap = entry.cap;
            // Binding already settled Gate holder loss. Keep immutable
            // ancestry, retire only the contained token, never its children.
            if !self.retired_capability(cap) {
                self.retire_capability(cap);
                self.audit_append(AuditEvent::CapabilityDropped { cap });
            }
            match entry.kind {
                NsEntryKind::Bound => self.audit_append(AuditEvent::NsUnbound {
                    ns,
                    path: entry.path,
                    cap,
                }),
                NsEntryKind::Mount => self.audit_append(AuditEvent::NsUnmounted {
                    ns,
                    path: entry.path,
                    cap,
                }),
            }
            i += 1;
        }
        // 成功动作 3：从活动 Namespace 表删除。
        self.remove_namespace_object(ns);
        self.audit_append(AuditEvent::ObjectDestroyed {
            object_id: ns,
            kind: ObjectKind::Namespace,
        });
        self.reclaim_orphaned_segments();
        Ok(())
    }

    /// SPEC-081：从活动 Namespace 表删除对象（`ns_destroy` 用）。
    ///
    /// §11.8 明示**不**全局扫描其他 Namespace 中指向它的挂载项——那些条目留作 stale Mount，
    /// 解析时得 `MountTargetDead`，由管理者另行 `ns_unmount`。
    fn remove_namespace_object(&mut self, ns: u32) {
        if let Some(slot) = self
            .namespaces
            .iter()
            .position(|object| object.is_some_and(|object| object.id == ns))
        {
            self.namespaces[slot] = None;
            self.namespace_count = self.namespace_count.saturating_sub(1);
        }
    }

    /// SPEC-081 / §11.7：在 `ns` 内找「从分量 `from` 起、路径前缀恰好匹配」的条目。
    ///
    /// §11.1 约束 3 保证同一 Namespace 内不会有两个条目互为前缀，故至多一个匹配。
    fn match_entry_prefix(&self, ns: u32, path: &Path, from: usize) -> Option<(usize, NsEntry)> {
        let mut found = None;
        self.ns_entries.for_each(|entry| {
            if entry.ns != ns {
                return;
            }
            let len = entry.path.len();
            if from + len > path.len() {
                return;
            }
            let mut matches = true;
            let mut i = 0;
            while i < len {
                if entry.path.component(i) != path.component(from + i) {
                    matches = false;
                    break;
                }
                i += 1;
            }
            if matches {
                found = Some((len, entry));
            }
        });
        found
    }

    /// SPEC-081 / §11.1 约束 6：从 `from` 沿 Mount 边能否到达 `to`（环检测）。
    ///
    /// `visited` 位集保证 DFS 终止（节点数 ≤ [`MAX_NAMESPACE_OBJECTS`]）——这是确定性判据，
    /// 不是「限制深度」的近似。
    pub fn namespace_reaches(&self, from: u32, to: u32) -> bool {
        if from == to {
            return true;
        }
        let mut visited = [false; MAX_NAMESPACE_OBJECTS];
        // 一个已访问节点最多展开一次，但它的多条边可指向同一节点；栈须容纳全部边。
        let mut stack = [0u32; MAX_NS_ENTRIES];
        let mut stack_len = 1usize;
        stack[0] = from;
        while stack_len > 0 {
            stack_len -= 1;
            let current = stack[stack_len];
            if let Some(mark) = self
                .namespaces
                .iter()
                .position(|object| object.is_some_and(|object| object.id == current))
            {
                if visited[mark] {
                    continue;
                }
                visited[mark] = true;
            }
            let mut reached = false;
            self.ns_entries.mount_targets(current, |target| {
                if target == to {
                    reached = true;
                }
                if stack_len < MAX_NS_ENTRIES {
                    stack[stack_len] = target;
                    stack_len += 1;
                }
            });
            if reached {
                return true;
            }
        }
        false
    }

    // -----------------------------------------------------------------------
    // SPEC-113：§15 设备（本片仅 IOPortRange 种）
    // -----------------------------------------------------------------------

    /// DG-7-1c-d：设备窗口铸造权只授予执行不可变 boot 服务映像的 Task。
    ///
    /// 服务管理器和 ring3 探针都从同一 boot 映像段执行，故可铸窗口并把窗口 Capability
    /// 分派给驱动；fork/exec/线程创建的执行体不继承该权限。
    fn device_authority(&self, caller: u32) -> bool {
        #[cfg(feature = "r1-p6-probe")]
        if crate::r1_p6::dma_task_allowed(caller) {
            return true;
        }
        self.tasks
            .find(caller)
            .is_some_and(|task| task.device_authority)
    }

    /// §15.5 `dev_ioport_create(base_port, port_count)`：建 `IOPortRange` 设备对象并铸根
    /// Capability（权限 `{Derive, DevIORead, DevIOWrite, DevDestroy}`）。
    ///
    /// §15.5 声明「无失败分支」（`base_port`/`port_count` 由平台枚举提供）；细化层的表/槽/审计
    /// 容量耗尽映射为 [`DeviceError::CapacityExceeded`]/[`DeviceError::AuditFull`]，`port_count == 0`
    /// 为构造约束 [`DeviceError::EmptyRange`]。
    pub fn dev_ioport_create(
        &mut self,
        caller: u32,
        base_port: u16,
        port_count: u16,
    ) -> Result<Handle, DeviceError> {
        if !self.tasks.is_live(caller) {
            return Err(DeviceError::InvalidCaller);
        }
        if !self.device_authority(caller) {
            return Err(DeviceError::NotAuthorized);
        }
        if port_count == 0 {
            return Err(DeviceError::EmptyRange);
        }
        if self.devices.count == MAX_DEVICES {
            return Err(DeviceError::CapacityExceeded);
        }
        if !self.audit_can_append(2) {
            return Err(DeviceError::AuditFull);
        }
        let id = self
            .devices
            .next_id()
            .ok_or(DeviceError::CapacityExceeded)?;
        let handle = self
            .mint_root_capability(
                caller,
                DEVICE_IOPORT_RIGHTS,
                ObjectRef::Device(id, DeviceKind::IoPortRange),
            )
            .map_err(|_| DeviceError::CapacityExceeded)?;
        if !self.devices.insert(DeviceObject {
            id,
            creator: caller,
            range: DeviceRange::IoPort {
                base: base_port,
                count: port_count,
            },
        }) {
            return Err(DeviceError::CapacityExceeded);
        }
        self.audit_append(AuditEvent::ObjectCreated {
            object_id: id,
            kind: ObjectKind::Device(DeviceKind::IoPortRange),
        });
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: handle,
            holder: self.space_of(caller),
        });
        Ok(handle)
    }

    /// DG-7-1c `dev_mmio_create(base_phys, len)`：建 `MmioRegion` 设备对象并铸根
    /// Capability（`{Derive, DevIORead, DevIOWrite, DevDestroy}`）。
    ///
    /// `base_phys`/`len` 须 4 KiB 对齐且非零、和不溢出；映射本身由
    /// `SYS_DEV_MMIO_MAP`（未实现）提供，本函数只铸窗口能力。
    pub fn dev_mmio_create(
        &mut self,
        caller: u32,
        base_phys: u64,
        len: u64,
    ) -> Result<Handle, DeviceError> {
        const PAGE: u64 = 4096;
        if !self.tasks.is_live(caller) {
            return Err(DeviceError::InvalidCaller);
        }
        if !self.device_authority(caller) {
            return Err(DeviceError::NotAuthorized);
        }
        if len == 0 {
            return Err(DeviceError::EmptyRange);
        }
        if !base_phys.is_multiple_of(PAGE)
            || !len.is_multiple_of(PAGE)
            || base_phys.checked_add(len).is_none()
        {
            return Err(DeviceError::InvalidRange);
        }
        if self.devices.count == MAX_DEVICES {
            return Err(DeviceError::CapacityExceeded);
        }
        if !self.audit_can_append(2) {
            return Err(DeviceError::AuditFull);
        }
        let id = self
            .devices
            .next_id()
            .ok_or(DeviceError::CapacityExceeded)?;
        let handle = self
            .mint_root_capability(
                caller,
                DEVICE_MMIO_RIGHTS,
                ObjectRef::Device(id, DeviceKind::MmioRegion),
            )
            .map_err(|_| DeviceError::CapacityExceeded)?;
        if !self.devices.insert(DeviceObject {
            id,
            creator: caller,
            range: DeviceRange::Mmio {
                base: base_phys,
                len,
            },
        }) {
            return Err(DeviceError::CapacityExceeded);
        }
        self.audit_append(AuditEvent::ObjectCreated {
            object_id: id,
            kind: ObjectKind::Device(DeviceKind::MmioRegion),
        });
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: handle,
            holder: self.space_of(caller),
        });
        Ok(handle)
    }

    /// DG-7-1c：把设备窗口的 `[offset, offset+len)` 映射到调用者自己的 vspace。
    ///
    /// 页对齐、整段在窗口内、权限按 `write` 选择 `DevMMIOW`/`DevMMIOR`；叶不可执行、
    /// 带 PCD；与既有逻辑映射/真实 PTE/其它 MMIO 记录重叠即 `Overlap`。失败不改页表。
    #[allow(clippy::too_many_arguments)]
    pub fn dev_mmio_map(
        &mut self,
        caller: u32,
        cap: Handle,
        offset: u64,
        target_base: u64,
        len: u64,
        write: bool,
        root_phys: u64,
        phys_offset: u64,
    ) -> Result<(), DeviceError> {
        const PAGE: u64 = 4096;
        if len == 0 {
            return Err(DeviceError::EmptyRange);
        }
        if !offset.is_multiple_of(PAGE)
            || !target_base.is_multiple_of(PAGE)
            || !len.is_multiple_of(PAGE)
        {
            return Err(DeviceError::InvalidRange);
        }
        let right = if write {
            Right::DevMMIOW
        } else {
            Right::DevMMIOR
        };
        let id = self.authorize_device(caller, cap, right)?;
        let device = self.devices.find(id).ok_or(DeviceError::DeadDevice)?;
        let DeviceRange::Mmio { base, .. } = device.range else {
            return Err(DeviceError::NotADevice);
        };
        // `offset` 是窗口内偏移；包含判定用绝对物理区间。
        if !device.covers_mmio(base + offset, len) {
            return Err(DeviceError::PortOutOfRange);
        }
        let pages = usize::try_from(len / PAGE).map_err(|_| DeviceError::InvalidRange)?;
        if Self::user_vspace_end(target_base, pages).is_err() {
            return Err(DeviceError::InvalidRange);
        }
        let task = self.vspace_owner(caller);
        if self.mmio.count == MAX_MMIO_MAPPINGS {
            return Err(DeviceError::CapacityExceeded);
        }
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        for index in 0..pages {
            let va = target_base + index as u64 * PAGE;
            if self.vspace.find(task, va).is_some()
                || crate::vspace::leaf_phys_or_none(root_phys, va, map).is_some()
                || self.mmio.overlaps(task, va, PAGE)
            {
                return Err(DeviceError::Overlap);
            }
        }
        let needed = crate::vspace::missing_range_tables(root_phys, target_base, pages, map)
            .map_err(|_| DeviceError::InvalidRange)?;
        if needed > crate::frames::MAX_TABLE_FRAMES {
            return Err(DeviceError::CapacityExceeded);
        }
        let mut tables = [0u64; crate::frames::MAX_TABLE_FRAMES];
        for index in 0..needed {
            match crate::frames::allocate_table_frame_for(root_phys) {
                Ok(frame) => tables[index] = frame,
                Err(_) => {
                    for frame in &tables[..index] {
                        let _ = crate::frames::release_table_frame(*frame);
                    }
                    return Err(DeviceError::CapacityExceeded);
                }
            }
        }
        let flush_local = needs_local_tlb_flush(root_phys, crate::sched::current_root());
        let mut used = 0;
        for index in 0..pages {
            let va = target_base + index as u64 * PAGE;
            let phys = base + offset + index as u64 * PAGE;
            crate::vspace::map_4k(
                root_phys,
                va,
                map,
                || {
                    let frame = tables.get(used).copied().filter(|frame| *frame != 0)?;
                    used += 1;
                    Some(frame)
                },
                phys,
                write,
                true,
                |_| {},
            )
            .expect("complete mmio map table reservation");
            crate::vspace::set_executable(root_phys, va, false, map)
                .expect("mmio leaf never executable");
            crate::vspace::set_uncached(root_phys, va, map).expect("mmio leaf uncached");
            if flush_local {
                prima_x86_64_ostd::arch::invlpg(va);
            }
        }
        tlb_shootdown_or_defer(root_phys, target_base, pages);
        let inserted = self.mmio.insert(MmioMapping {
            task,
            device_id: id,
            va: target_base,
            pages: pages as u32,
        });
        debug_assert!(inserted, "mmio mapping capacity prechecked");
        Ok(())
    }

    /// DG-7-1c：解除调用者在该 `va` 的设备映射；无记录为幂等 no-op。
    pub fn dev_mmio_unmap(
        &mut self,
        caller: u32,
        cap: Handle,
        target_base: u64,
        root_phys: u64,
        phys_offset: u64,
    ) -> Result<(), DeviceError> {
        let id = self.authorize_device_held(caller, cap)?;
        let task = self.vspace_owner(caller);
        let Some(record) = self.mmio.find(task, target_base) else {
            return Ok(());
        };
        if record.device_id != id {
            return Err(DeviceError::NotADevice);
        }
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        let flush_local = needs_local_tlb_flush(root_phys, crate::sched::current_root());
        for index in 0..record.pages as usize {
            let va = target_base + index as u64 * 4096;
            // 每页清叶并确认；原先额外对整区间再发一次 shootdown 与逐页确认重复，已去除。
            unmap_leaf_confirmed(root_phys, va, map, FreedRelease::Immediate)
                .map_err(|_| DeviceError::PortOutOfRange)?;
            if flush_local {
                prima_x86_64_ostd::arch::invlpg(va);
            }
        }
        let _ = self.mmio.remove(task, target_base);
        Ok(())
    }

    /// DG-7-2：把 Segment 的 `[offset, offset+pages)` 登记为 DMA 缓冲。
    ///
    /// 只接受物理连续区段（无 IOMMU 平台直接给出 guest physical 地址）；方向在登记时
    /// 固定，同一 Segment 每个属主只允许一条登记。返回新代次。
    pub fn dev_dma_register(
        &mut self,
        caller: u32,
        cap: Handle,
        offset: u64,
        pages: usize,
        direction: u64,
    ) -> Result<DmaRegistration, DmaError> {
        const PAGE: u64 = 4096;
        if !self.tasks.is_live(caller) {
            return Err(DmaError::InvalidCaller);
        }
        if !self.device_authority(caller) {
            return Err(DmaError::NotAuthorized);
        }
        let direction = DmaDirection::from_raw(direction).ok_or(DmaError::InvalidDirection)?;
        if pages == 0 {
            return Err(DmaError::InvalidRange);
        }
        let seg_id = match self.authorize(caller, cap, Right::Derive) {
            Ok(_) => match self.target_of(cap) {
                Some(ObjectRef::Segment(id)) => id,
                _ => return Err(DmaError::NoSuchCapability),
            },
            Err(_) => return Err(DmaError::NoSuchCapability),
        };
        let rights = self.rights_of(cap).ok_or(DmaError::NoSuchCapability)?;
        if (direction != DmaDirection::FromDevice && !rights.contains(Right::SegMapR))
            || (direction != DmaDirection::ToDevice && !rights.contains(Right::SegMapW))
        {
            return Err(DmaError::NotAuthorized);
        }
        let (frame_count, active) = self
            .segment_property(seg_id, |segment| (segment.frame_count(), segment.active))
            .ok_or(DmaError::TargetDead)?;
        if !active {
            return Err(DmaError::TargetDead);
        }
        let end = offset
            .checked_add(pages as u64)
            .ok_or(DmaError::InvalidRange)?;
        if end > frame_count as u64 {
            return Err(DmaError::InvalidRange);
        }
        let task = self.vspace_owner(caller);
        if self.dma.find_segment(task, seg_id).is_some()
            || self.dma.find_segment(u32::MAX, seg_id).is_some()
        {
            return Err(DmaError::AlreadyRegistered);
        }
        let first = self
            .segment_frame(seg_id, offset as usize)
            .ok_or(DmaError::InvalidRange)?;
        for index in 1..pages {
            let frame = self
                .segment_frame(seg_id, offset as usize + index)
                .ok_or(DmaError::InvalidRange)?;
            if frame != first + index as u64 * PAGE {
                return Err(DmaError::NotContiguous);
            }
        }
        self.dma
            .insert(DmaRegistration {
                task,
                seg_id,
                offset,
                pages: pages as u32,
                phys: first,
                direction,
                epoch: 0,
            })
            .ok_or(DmaError::CapacityExceeded)?;
        // 7-F / DRV-1：IOMMU 平台为任务的域建立受限第二级映射；方向是叶权限来源。
        if let Err(error) = crate::iommu::map_dma(task, first, pages as u32, direction) {
            if error == crate::iommu::IommuError::InvalidationPending {
                // Keep the segment pinned until unregister or domain teardown succeeds.
                return Err(DmaError::CapacityExceeded);
            }
            let _ = self.dma.remove_segment(task, seg_id);
            return Err(DmaError::CapacityExceeded);
        }
        Ok(self
            .dma
            .find_segment(task, seg_id)
            .expect("registration inserted before mapping"))
    }

    /// DG-7-2：解除 DMA 登记；区段本身仍由 `memseg_destroy` 释放。
    pub fn dev_dma_unregister(
        &mut self,
        caller: u32,
        cap: Handle,
    ) -> Result<DmaRegistration, DmaError> {
        if !self.tasks.is_live(caller) {
            return Err(DmaError::InvalidCaller);
        }
        if !self.device_authority(caller) {
            return Err(DmaError::NotAuthorized);
        }
        let seg_id = match self.authorize(caller, cap, Right::Derive) {
            Ok(_) => match self.target_of(cap) {
                Some(ObjectRef::Segment(id)) => id,
                _ => return Err(DmaError::NoSuchCapability),
            },
            Err(_) => return Err(DmaError::NoSuchCapability),
        };
        let task = self.vspace_owner(caller);
        let removed = self
            .dma
            .find_segment(task, seg_id)
            .ok_or(DmaError::NotRegistered)?;
        crate::iommu::unmap_dma(task, removed.phys, removed.pages)
            .map_err(|_| DmaError::CapacityExceeded)?;
        self.dma.remove_segment(task, seg_id);
        Ok(removed)
    }

    pub fn dev_irq_create(
        &mut self,
        caller: u32,
        line: u8,
    ) -> Result<(Handle, Handle), DeviceError> {
        if !self.tasks.is_live(caller) {
            return Err(DeviceError::InvalidCaller);
        }
        if !self.device_authority(caller) {
            return Err(DeviceError::NotAuthorized);
        }
        let mut line_taken = false;
        for index in 0..self.devices.count {
            if DEVICE_ARENA
                .get(self.devices.slice, index)
                .and_then(DeviceObject::irq)
                .is_some_and(|(irq, _)| irq == line)
            {
                line_taken = true;
                break;
            }
        }
        if line_taken {
            return Err(DeviceError::Overlap);
        }
        let device = self
            .devices
            .next_id()
            .ok_or(DeviceError::CapacityExceeded)?;
        if self.devices.count == MAX_DEVICES
            || self.exc_sources.vacant_slot().is_none()
            || self.cap_history_count + 2 > MAX_CAPABILITY_HISTORY
            || self.next_cap_id.checked_add(2).is_none()
        {
            return Err(DeviceError::CapacityExceeded);
        }
        let slots = (1..MAX_CAPABILITY_SLOTS as u32)
            .filter(|&slot| {
                self.slots.slot_free(slot)
                    && !(INTERNAL_TASK_ROOT_SLOT_BASE
                        ..INTERNAL_TASK_ROOT_SLOT_BASE + INTERNAL_TASK_ROOT_SLOT_COUNT)
                        .contains(&slot)
            })
            .count();
        if slots < 2 {
            return Err(DeviceError::CapacityExceeded);
        }
        if !self.audit_can_append(4) {
            return Err(DeviceError::AuditFull);
        }
        let (source_slot, source) = self
            .exc_sources
            .reserve()
            .expect("IRQ source slot preflight");
        let dev = self
            .mint_root_capability(
                caller,
                Rights::from_rights(&[
                    Right::Derive,
                    Right::DevInterruptSubscribe,
                    Right::DevDestroy,
                ]),
                ObjectRef::Device(device, DeviceKind::InterruptLine),
            )
            .expect("IRQ device mint preflight");
        let notification = self
            .mint_root_capability(
                caller,
                Rights::from_rights(&[Right::Derive, Right::ExcSubscribe]),
                ObjectRef::ExcSource(source),
            )
            .expect("IRQ source mint preflight");
        self.exc_sources.occupy(
            source_slot,
            ExcSource {
                id: source,
                kind: ExcKind::ExternalInterrupt,
                cap: notification,
                subscribers: [None; MAX_SUBSCRIBERS],
                count: 0,
            },
        );
        assert!(self.devices.insert(DeviceObject {
            id: device,
            creator: caller,
            range: DeviceRange::Irq { line, source },
        }));
        self.audit_append(AuditEvent::ExcSourceCreated {
            source_id: source,
            cap: notification,
            kind: ExcKind::ExternalInterrupt,
        });
        self.audit_append(AuditEvent::ObjectCreated {
            object_id: device,
            kind: ObjectKind::Device(DeviceKind::InterruptLine),
        });
        for cap in [dev, notification] {
            self.audit_append(AuditEvent::CapabilityMinted {
                cap,
                holder: self.space_of(caller),
            });
        }
        Ok((dev, notification))
    }
    pub fn irq_line(&self, caller: u32, cap: Handle) -> Result<u8, DeviceError> {
        let id = self.authorize_device(caller, cap, Right::DevInterruptSubscribe)?;
        self.devices
            .find(id)
            .and_then(DeviceObject::irq)
            .map(|(line, _)| line)
            .ok_or(DeviceError::NotADevice)
    }

    /// EXO-4A / §15：通用 Device 授权——`cap` 须由活动 `caller` 持有、可用、指向活动
    /// `Device` 且含 `right`。返回设备 id。端口范围检查由调用方按操作补充。
    fn authorize_device(&self, caller: u32, cap: Handle, right: Right) -> Result<u32, DeviceError> {
        let id = self.authorize_device_held(caller, cap)?;
        let rights = self.rights_of(cap).ok_or(DeviceError::InvalidCap)?;
        if !rights.contains(right) {
            return Err(DeviceError::MissingRight(right));
        }
        Ok(id)
    }

    /// DG-7-1c：只校验持有关系与设备存活，不要求特定权限（解除映射用）。
    fn authorize_device_held(&self, caller: u32, cap: Handle) -> Result<u32, DeviceError> {
        if !self.tasks.is_live(caller) {
            return Err(DeviceError::InvalidCaller);
        }
        match self.slots.check(cap) {
            SlotState::Free => return Err(DeviceError::InvalidCap),
            SlotState::Stale => return Err(DeviceError::DeadDevice),
            SlotState::Live => {}
        }
        let target = self.target_of(cap).ok_or(DeviceError::InvalidCap)?;
        let ObjectRef::Device(id, _) = target else {
            return Err(DeviceError::NotADevice);
        };
        if self.devices.find(id).is_none() {
            return Err(DeviceError::DeadDevice);
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(DeviceError::NotHeld);
        }
        Ok(id)
    }

    /// §15.5：授权一次端口 I/O——在 [`Self::authorize_device`] 之上再校验**整个访问区间**
    /// `[port, port + width)` 落在设备授权区间内（越界即 [`DeviceError::PortOutOfRange`]）。
    /// 返回设备 id。
    fn authorize_ioport(
        &self,
        caller: u32,
        cap: Handle,
        port: u16,
        width: u8,
        right: Right,
    ) -> Result<u32, DeviceError> {
        let id = self.authorize_device(caller, cap, right)?;
        let device = self.devices.find(id).ok_or(DeviceError::DeadDevice)?;
        let end = u32::from(port) + u32::from(width) - 1;
        if end > u32::from(u16::MAX) || !device.covers(port) || !device.covers(end as u16) {
            return Err(DeviceError::PortOutOfRange);
        }
        Ok(id)
    }

    /// SPEC-113 / §15.5：受控端口**写**——授权后由内核代执行 `outb`/`outl`。
    ///
    /// `width` 只接受 1 或 4（DG-7-1b 增加双字访问以驱动 PCI 配置机制 #1）。
    pub fn dev_ioport_out(
        &mut self,
        caller: u32,
        cap: Handle,
        port: u16,
        width: u8,
        value: u32,
    ) -> Result<(), DeviceError> {
        if width != 1 && width != 4 {
            return Err(DeviceError::InvalidWidth);
        }
        self.authorize_ioport(caller, cap, port, width, Right::DevIOWrite)?;
        if width == 4 {
            prima_x86_64_ostd::arch::outl(port, value);
        } else {
            prima_x86_64_ostd::arch::outb(port, value as u8);
        }
        Ok(())
    }

    /// SPEC-113 / §15.5：受控端口**读**——授权后由内核代执行 `inb`/`inl`。
    ///
    /// `width` 只接受 1 或 4（DG-7-1b 增加双字访问以驱动 PCI 配置机制 #1）。
    pub fn dev_ioport_in(
        &mut self,
        caller: u32,
        cap: Handle,
        port: u16,
        width: u8,
    ) -> Result<u32, DeviceError> {
        if width != 1 && width != 4 {
            return Err(DeviceError::InvalidWidth);
        }
        self.authorize_ioport(caller, cap, port, width, Right::DevIORead)?;
        Ok(if width == 4 {
            prima_x86_64_ostd::arch::inl(port)
        } else {
            u32::from(prima_x86_64_ostd::arch::inb(port))
        })
    }

    /// EXO-4A / §15.8：销毁 `Device` 对象。
    ///
    /// 前置：`cap` 由活动 `caller` 持有、可用、指向活动 Device，且含 `DevDestroy`。
    /// 成功动作：从活动 Device 表删除对象并追加 `ObjectDestroyed`；所有指向它的现有 cap
    /// 随后在 [`Self::authorize_device`] 得到 `DeadDevice`（可见撤销/abort 路径）。
    pub fn dev_destroy(&mut self, caller: u32, cap: Handle) -> Result<(), DeviceError> {
        let id = self.authorize_device(caller, cap, Right::DevDestroy)?;
        let device = self.devices.find(id).ok_or(DeviceError::DeadDevice)?;
        // DG-7-1c：设备被映射期间不可销毁（先解除映射，再按契约回收）。
        if self.mmio.any_for_device(id) {
            return Err(DeviceError::Busy);
        }
        let irq = device.irq();
        if !self.audit_can_append(1 + usize::from(irq.is_some())) {
            return Err(DeviceError::AuditFull);
        }
        if !self.devices.remove(id) {
            return Err(DeviceError::DeadDevice);
        }
        if let Some((_, source)) = irq {
            if let Some(index) = self.exc_sources.entries[..self.exc_sources.count]
                .iter()
                .position(|s| s.is_some_and(|s| s.id == source))
            {
                self.exc_sources.entries[index] = None;
            }
            self.audit_append(AuditEvent::ObjectDestroyed {
                object_id: source,
                kind: ObjectKind::ExcSource,
            });
        }
        self.audit_append(AuditEvent::ObjectDestroyed {
            object_id: id,
            kind: ObjectKind::Device(device.kind()),
        });
        Ok(())
    }

    // -----------------------------------------------------------------------
    // SPEC-082：§10 Timer（切片 AK）
    // -----------------------------------------------------------------------

    /// §10.1 `time_now`：纯查询，不改状态、无失败分支。
    pub const fn time_now(&self) -> Instant {
        self.now
    }

    /// SPEC-082：`cap` 必须由 `caller` 持有、可用、指向活动 Timer 且含 `right`。
    fn authorize_timer(&self, caller: u32, cap: Handle, right: Right) -> Result<u32, TimerError> {
        if !self.tasks.is_live(caller) {
            return Err(TimerError::InvalidCaller);
        }
        match self.slots.check(cap) {
            SlotState::Free => return Err(TimerError::InvalidCap),
            SlotState::Stale => return Err(TimerError::InvalidTimer),
            SlotState::Live => {}
        }
        let target = self.target_of(cap).ok_or(TimerError::InvalidCap)?;
        let ObjectRef::Timer(id) = target else {
            return Err(TimerError::InvalidTimer);
        };
        if self.timers.find(id).is_none() {
            return Err(TimerError::InvalidTimer);
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(TimerError::NotHeld);
        }
        let rights = self.rights_of(cap).ok_or(TimerError::InvalidCap)?;
        if !rights.contains(right) {
            return Err(TimerError::MissingRight(right));
        }
        Ok(id)
    }

    /// SPEC-082 / §6.3：内核事件投递（`FromKernel`，无 sender Task、不携带 Capability）。
    ///
    /// **不复用** `send_message_with_capabilities`——它要求指向 receiver 的 `TaskSend`
    /// Capability，而内核事件没有发送方 Task；这里复用其投递主体（直投 / 排队两条路径）。
    fn enqueue_kernel_event(&mut self, receiver: u32, timer_id: u32) -> u32 {
        let message = IpcMessage {
            id: self.ipc.allocate_id(),
            sender: KERNEL_ACTOR,
            sender_generation: 0,
            receiver,
            payload: timer_fired_payload(timer_id),
            capabilities: [Handle::ZERO; MAX_MESSAGE_CAPABILITIES],
            capability_count: 0,
            // STAB-4e：内核 actor 归内核域 0，不占用任何用户域的额度。
            sender_space: KERNEL_ACTOR,
        };
        let message_id = message.id;
        // timer_set/advance_time preflight the complete delivery before mutation.
        self.audit_append(AuditEvent::MessageSent {
            message_id,
            sender: KERNEL_ACTOR,
            receiver,
        });
        if self.tasks.is_blocked_recv(receiver) {
            // 直投：写 pending 并把接收者从 `BlockedRecv` 迁到 `Ready`（§6.3 步骤 3）。
            let _ = self.set_pending_task(receiver, message);
            self.audit_append(AuditEvent::MessageReceived {
                message_id,
                receiver,
            });
        } else {
            let _ = self.ipc.send(message);
        }
        message_id
    }

    /// §10.2 `timer_set`：只能为自己创建 Timer（接收者固定为调用者）。
    ///
    /// §10.2 声明「无失败分支」；细化层的表/槽/审计容量耗尽映射为
    /// [`TimerError::CapacityExceeded`]/[`TimerError::AuditFull`]（§6.2 排除项）。
    pub fn timer_set(&mut self, caller: u32, deadline: Instant) -> Result<Handle, TimerError> {
        if !self.tasks.is_live(caller) {
            return Err(TimerError::InvalidCaller);
        }
        if self.timers.count == MAX_TIMERS {
            return Err(TimerError::CapacityExceeded);
        }
        let immediate = deadline <= self.now;
        // 审计预算：TimerSet + CapabilityMinted（+ 立即触发时的 TimerFired 与通知最多 3 条）。
        let audit_needed = 2 + if immediate { 4 } else { 0 };
        if !self.audit_can_append(audit_needed) {
            return Err(TimerError::AuditFull);
        }
        if immediate && !self.tasks.is_blocked_recv(caller) && self.ipc.count == MAX_MESSAGES {
            return Err(TimerError::CapacityExceeded);
        }
        if immediate && !self.ipc.can_allocate_ids(1) {
            return Err(TimerError::CapacityExceeded);
        }
        let id = self.timers.next_id().ok_or(TimerError::CapacityExceeded)?;
        let handle = self
            .mint_root_capability(caller, TIMER_RIGHTS, ObjectRef::Timer(id))
            .map_err(|_| TimerError::CapacityExceeded)?;
        let state = if immediate {
            TimerState::Fired {
                deadline,
                recipient: caller,
                fired_at: self.now,
                notification: 0,
            }
        } else {
            TimerState::Pending {
                deadline,
                recipient: caller,
            }
        };
        if !self.timers.insert(TimerObject {
            id,
            creator: caller,
            state,
        }) {
            return Err(TimerError::CapacityExceeded);
        }
        // §10.2 成功动作 3：`TimerSet` 先于任何 `TimerFired`。
        self.audit_append(AuditEvent::TimerSet {
            timer_id: id,
            creator: caller,
            deadline,
        });
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: handle,
            holder: self.space_of(caller),
        });
        if immediate {
            // §10.2 成功动作 5：同一原子操作内追 `TimerFired` → 投递通知 → 以该 `MsgId` 进入 `Fired`。
            self.timer_stats.immediate_fired += 1;
            self.audit_append(AuditEvent::TimerFired {
                timer_id: id,
                deadline,
                fired_at: self.now,
            });
            let notification = self.enqueue_kernel_event(caller, id);
            if let Some(timer) = self.timers.find_mut(id) {
                timer.state = TimerState::Fired {
                    deadline,
                    recipient: caller,
                    fired_at: self.now,
                    notification,
                };
            }
        }
        Ok(handle)
    }

    /// §10.4 `timer_cancel`。
    ///
    /// `Fired`/`Cancelled` 返回 [`TimerCancelOutcome`] 的状态返回（**不是**失败），且状态不变。
    pub fn timer_cancel(
        &mut self,
        caller: u32,
        cap: Handle,
    ) -> Result<TimerCancelOutcome, TimerError> {
        let id = self.authorize_timer(caller, cap, Right::TimerCancel)?;
        let Some(timer) = self.timers.find(id).copied() else {
            return Err(TimerError::InvalidTimer);
        };
        match timer.state {
            TimerState::Pending {
                deadline,
                recipient,
            } => {
                if !self.audit_can_append(1) {
                    return Err(TimerError::AuditFull);
                }
                let reason = TimerCancelReason::ByTask(caller);
                if let Some(timer) = self.timers.find_mut(id) {
                    timer.state = TimerState::Cancelled {
                        deadline,
                        recipient,
                        reason,
                    };
                }
                self.audit_append(AuditEvent::TimerCancelled {
                    timer_id: id,
                    reason,
                });
                Ok(TimerCancelOutcome::Cancelled)
            }
            TimerState::Fired { .. } => {
                self.timer_stats.already_fired += 1;
                Ok(TimerCancelOutcome::AlreadyFired)
            }
            TimerState::Cancelled { .. } => {
                self.timer_stats.already_cancelled += 1;
                Ok(TimerCancelOutcome::AlreadyCancelled)
            }
        }
    }

    /// §10.5 `timer_destroy`：从活动 Timer 表删除；已排队/已交付的通知**不撤回**。
    pub fn timer_destroy(&mut self, caller: u32, cap: Handle) -> Result<(), TimerError> {
        let id = self.authorize_timer(caller, cap, Right::TimerDestroy)?;
        let Some(timer) = self.timers.find(id).copied() else {
            return Err(TimerError::InvalidTimer);
        };
        let pending = timer.state.is_pending();
        if !self.audit_can_append(if pending { 2 } else { 1 }) {
            return Err(TimerError::AuditFull);
        }
        self.timers.remove(id);
        if pending {
            // §10.5：仍为 `Pending` 时先追 `TimerCancelled`，**不产生通知**。
            self.audit_append(AuditEvent::TimerCancelled {
                timer_id: id,
                reason: TimerCancelReason::ByTask(caller),
            });
        }
        self.audit_append(AuditEvent::ObjectDestroyed {
            object_id: id,
            kind: ObjectKind::Timer,
        });
        self.timer_stats.destroyed += 1;
        Ok(())
    }

    /// §10.3 `advance_time`：KernelActor 内部迁移。
    ///
    /// 本实现的驱动点是**抢占收尾**（`resume::preempt_finish` 一次推进到累计 tick），
    /// **不是** `preempt_tick` 逐 tick 调用——后者会在中断上下文里做通知投递（唤醒任务、
    /// 改调度状态），并让中断处理时长进入用户任务的执行时序，扰动 `preempt_ready.mark*`
    /// 这类时序敏感见证（实测逐 tick 调用会让 `mark1` 由 `0x1` 变 `0x0`）。
    pub fn advance_time(&mut self, new_now: Instant) -> Result<(), TimerError> {
        if new_now < self.now {
            // §10.3：失败时 `now` 与全部 Timer 状态**不变**。
            return Err(TimerError::InvalidTime);
        }
        let due = self.timers.due_pending(new_now);
        let due_count = due.iter().flatten().count();
        if due_count == 0 {
            self.now = new_now;
            return Ok(());
        }
        // Only the first notification to each BlockedRecv Task is delivered
        // directly; later notifications to that same Task enter its FIFO.
        let mut direct_recipients = [false; MAX_TASKS];
        let mut direct = 0;
        for id in due.iter().flatten() {
            let recipient = self.timers.find(*id).expect("due timer").state.recipient();
            if self.tasks.is_blocked_recv(recipient) && !direct_recipients[recipient as usize] {
                direct_recipients[recipient as usize] = true;
                direct += 1;
            }
        }
        let queued = due_count - direct;
        // Direct: TimerFired + MessageSent + state transition + MessageReceived.
        if !self.audit_can_append(direct * 4 + queued * 2) {
            return Err(TimerError::AuditFull);
        }
        if self.ipc.count + queued > MAX_MESSAGES || !self.ipc.can_allocate_ids(due_count) {
            return Err(TimerError::CapacityExceeded);
        }
        self.now = new_now;
        let mut index = 0;
        while index < MAX_TIMERS {
            let Some(id) = due[index] else { break };
            index += 1;
            let Some(timer) = self.timers.find(id).copied() else {
                continue;
            };
            let deadline = timer.state.deadline();
            let recipient = timer.state.recipient();
            // §10.3 步骤 4/5：先追 `TimerFired`，再投递通知并取得 `MsgId`，Timer 以该 `MsgId`
            // 进入 `Fired`。（§6.3 保证同一消息的 `MessageSent` 先于 `MessageReceived`。）
            self.audit_append(AuditEvent::TimerFired {
                timer_id: id,
                deadline,
                fired_at: new_now,
            });
            let notification = self.enqueue_kernel_event(recipient, id);
            if let Some(timer) = self.timers.find_mut(id) {
                timer.state = TimerState::Fired {
                    deadline,
                    recipient,
                    fired_at: new_now,
                    notification,
                };
            }
        }
        Ok(())
    }

    /// SPEC-082 / §8.2 步骤 5：Task 销毁时清理以它为 recipient 的全部 Timer。
    ///
    /// `Pending` 先追加 `TimerCancelled(RecipientDestroyed)`（**不产生**通知）；`Fired`/`Cancelled`
    /// 只追加对象销毁事件；随后一律从活动表删除。返回处理的 Timer 数。
    fn destroy_timers_of_recipient(&mut self, task_id: u32) -> usize {
        let mut ids = [0u32; MAX_TIMERS];
        let mut count = 0;
        for timer in self.timers.entries.iter().flatten() {
            if timer.state.recipient() == task_id && count < MAX_TIMERS {
                ids[count] = timer.id;
                count += 1;
            }
        }
        let mut index = 0;
        while index < count {
            let id = ids[index];
            index += 1;
            if let Some(timer) = self.timers.find(id).copied() {
                self.timers.remove(id);
                if timer.state.is_pending() {
                    self.audit_append_kernel(AuditEvent::TimerCancelled {
                        timer_id: id,
                        reason: TimerCancelReason::RecipientDestroyed,
                    });
                }
                self.audit_append_kernel(AuditEvent::ObjectDestroyed {
                    object_id: id,
                    kind: ObjectKind::Timer,
                });
            }
        }
        count
    }

    /// SPEC-082：§8.2 步骤 5 的审计预算（0 = 无需预算，多数销毁路径用它预检）。
    fn timers_of_recipient_audit_cost(&self, task_id: u32) -> usize {
        self.timers
            .entries
            .iter()
            .flatten()
            .filter(|timer| timer.state.recipient() == task_id)
            .map(|timer| if timer.state.is_pending() { 2 } else { 1 })
            .sum()
    }

    /// SPEC-082：`timer_ready` 见证的计数（含 exactly-once 判定，S3-X2）。
    pub fn timer_audit(&self) -> TimerAudit {
        let mut audit = TimerAudit {
            now: self.now,
            timers: self.timers.count as u32,
            immediate_fired: self.timer_stats.immediate_fired,
            already_cancelled: self.timer_stats.already_cancelled,
            destroyed: self.timer_stats.destroyed,
            ..TimerAudit::default()
        };
        let log = self.audit;
        log.for_each(|event| match event {
            AuditEvent::TimerSet { .. } => audit.sets += 1,
            AuditEvent::TimerCancelled { .. } => audit.cancelled += 1,
            AuditEvent::TimerFired { .. } => audit.fired += 1,
            _ => {}
        });
        // S3-X2（exactly-once）：每个**处于 `Fired` 的活动 Timer** 必须恰有一条 `TimerFired`
        // 事件、且其 `notification` 恰对应一条 `MessageSent`。
        let mut exactly_once = true;
        for timer in self.timers.entries.iter().flatten() {
            let TimerState::Fired { notification, .. } = timer.state else {
                continue;
            };
            let mut fired_events = 0;
            let mut sent_events = 0;
            log.for_each(|event| match event {
                AuditEvent::TimerFired { timer_id, .. } if *timer_id == timer.id => {
                    fired_events += 1;
                }
                AuditEvent::MessageSent { message_id, .. } if *message_id == notification => {
                    sent_events += 1;
                }
                _ => {}
            });
            if fired_events != 1 || sent_events != 1 {
                exactly_once = false;
            }
        }
        audit.exactly_once_ok = exactly_once as u32;
        audit
    }

    /// STAB-3：容器内退休身份的统一判定。
    ///
    /// 撤销只删除**活动位置**并释放槽位；消息/Namespace 结构仍保存原句柄。该句柄
    /// 的历史记录不可变且以 generation 唯一，因此可区分“曾经铸造后被撤销”与伪造句柄，
    /// 且槽位复用后的新句柄 generation 不同，不会借旧容器条目获得授权。
    pub(crate) fn retired_capability(&self, cap: Handle) -> bool {
        self.slots.check(cap) != SlotState::Live && self.capability_history_record(cap).is_some()
    }

    /// Walk immutable ancestry across dropped intermediate handles. A parent
    /// always predates its child, so each history entry is visited at most
    /// once per live candidate. Compare full handles even after slot reuse.
    fn revoke_subtree(&self, root: Handle) -> ([Handle; MAX_CAPABILITY_SLOTS], usize) {
        let mut revoked = [Handle::ZERO; MAX_CAPABILITY_SLOTS];
        revoked[0] = root;
        let mut count = 1;
        for index in 1..MAX_CAPABILITY_SLOTS {
            let Some(entry) = CAPABILITY_RECORD_ARENA.get(self.records.slice, index) else {
                continue;
            };
            let mut parent = entry.parent;
            if parent.is_none() || entry.handle == root {
                continue;
            }
            if parent != Some(root) {
                for i in (0..self.cap_history_count).rev() {
                    if let Some(record) = CAPABILITY_HISTORY_ARENA.get(self.cap_history, i)
                        && Some(record.handle) == parent
                    {
                        parent = record.parent;
                        if parent.is_none() || parent == Some(root) {
                            break;
                        }
                    }
                }
            }
            if parent == Some(root) {
                revoked[count] = entry.handle;
                count += 1;
            }
        }
        (revoked, count)
    }

    /// 撤销以 `cap` 为根的派生子树（内部模型能力；§4.7 第一版不提供用户可调 `cap_revoke`）。
    pub fn revoke_capability(
        &mut self,
        cap: Handle,
        holder: u32,
    ) -> Result<(), CapabilityPositionError> {
        match self.slots.check(cap) {
            SlotState::Free => return Err(CapabilityPositionError::NoSuchCapability),
            SlotState::Stale => return Err(CapabilityPositionError::StaleHandle),
            SlotState::Live => {}
        }
        if self.holder_of(cap) != Some(self.space_of(holder)) {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        // W5：结构性根 Namespace Capability 不得被直接撤销/丢弃。
        if self.is_structural_root_ns_cap(cap) {
            return Err(CapabilityPositionError::StructuralCap);
        }
        let (revoked, revoked_count) = self.revoke_subtree(cap);
        let gate_loss = self.gate_cap_loss_plan(&revoked[..revoked_count], None);
        if !self.preflight_gate_cap_loss(gate_loss, revoked_count, holder, false) {
            return Err(CapabilityPositionError::AuditFull);
        }
        for revoked_cap in revoked[..revoked_count].iter().copied() {
            self.retire_capability(revoked_cap);
            self.audit_append(AuditEvent::CapabilityRevoked { cap: revoked_cap });
        }
        self.commit_gate_cap_loss(gate_loss);
        self.reclaim_orphaned_segments();
        Ok(())
    }

    /// §4.6：位置迁移（同一槽、同一 generation，句柄不变）。无用户可调 move 原语。
    pub fn move_capability(
        &mut self,
        cap: Handle,
        from_task: u32,
        to_task: u32,
    ) -> Result<(), CapabilityPositionError> {
        match self.slots.check(cap) {
            SlotState::Free => return Err(CapabilityPositionError::NoSuchCapability),
            SlotState::Stale => return Err(CapabilityPositionError::StaleHandle),
            SlotState::Live => {}
        }
        // W5：结构性根 Namespace Capability 不得被直接移动。
        if self.is_structural_root_ns_cap(cap) {
            return Err(CapabilityPositionError::StructuralCap);
        }
        // W4：`HeldBy(t)` 要求 t 是活动 Task。
        if !self.tasks.is_live(to_task) {
            return Err(CapabilityPositionError::InvalidHolder);
        }
        // M15b-2：holder 以能力空间（Process leader）表示；单线程 Task 退化为自身 id。
        let from_task = self.space_of(from_task);
        let to_task = self.space_of(to_task);
        // Validate source before preflighting a possible global stop.
        if !self
            .positions
            .find(cap)
            .is_some_and(|pos| pos.location.is_held_by(from_task))
        {
            return Err(CapabilityPositionError::HolderMismatch);
        }
        let gate_loss = self.gate_cap_loss_plan(&[cap], Some(to_task));
        if !self.preflight_gate_cap_loss(gate_loss, 1, from_task, false) {
            return Err(CapabilityPositionError::AuditFull);
        }
        // 审计记录**实际**的源位置（内核持有的 cap 移交时 `from` 是 `HeldByKernel`）。
        let from = self
            .positions
            .find(cap)
            .map(|position| position.location)
            .ok_or(CapabilityPositionError::NoSuchCapability)?;
        self.positions.move_to_task(cap, from_task, to_task)?;
        self.audit_append(AuditEvent::CapabilityMoved {
            cap,
            from,
            to: CapabilityLocation::HeldByTask(to_task),
        });
        self.commit_gate_cap_loss(gate_loss);
        Ok(())
    }

    /// §8.2：只丢弃该 Task 自持的 token，保留其它持有者/容器中的后代。
    /// ID 退役及历史保留与 cap_drop 相同；这不是递归撤销。
    pub fn drop_task_capabilities(
        &mut self,
        task_id: u32,
    ) -> Result<usize, CapabilityPositionError> {
        if task_id == INIT_TASK_ID {
            return Err(CapabilityPositionError::ProtectedTask);
        }
        let mut handles = [Handle::ZERO; MAX_CAPABILITY_POSITIONS];
        let mut count = 0;
        for position in self.positions.entries.iter().flatten() {
            if position.location == CapabilityLocation::HeldByTask(task_id)
                && count < MAX_CAPABILITY_POSITIONS
            {
                handles[count] = position.handle;
                count += 1;
            }
        }
        if handles[..count]
            .iter()
            .any(|cap| self.is_structural_root_ns_cap(*cap))
        {
            return Err(CapabilityPositionError::StructuralCap);
        }
        let gate_loss = self.gate_cap_loss_plan(&handles[..count], None);
        if !self.preflight_gate_cap_loss(gate_loss, count, task_id, true) {
            return Err(CapabilityPositionError::AuditFull);
        }
        for cap in handles[..count].iter().copied() {
            self.retire_capability(cap);
            self.audit_append(AuditEvent::CapabilityDropped { cap });
        }
        self.commit_gate_cap_loss(gate_loss);
        self.reclaim_orphaned_segments();
        Ok(count)
    }

    /// ISSUE-AUTH-003：内部/平台路径创建 Task 时同时建立 W5 的结构性根。
    ///
    /// 根从 init 的结构性根 Namespace Capability 派生（§8.1 步骤 6 同一语义），落在预留槽区间，
    /// 不扰动最低空闲槽上的用户可见派生句柄。
    pub fn create_task(&mut self, task_id: u32) -> Result<(), TaskError> {
        let slot = (INTERNAL_TASK_ROOT_SLOT_BASE
            ..INTERNAL_TASK_ROOT_SLOT_BASE + INTERNAL_TASK_ROOT_SLOT_COUNT)
            .find(|slot| self.slots.slot_free(*slot))
            .ok_or(TaskError::CapacityExceeded)?;
        if !self.audit_can_append(1) {
            return Err(TaskError::AuditFull);
        }
        self.tasks.create(task_id)?;
        match self.derive_capability_to_holder_at(
            INIT_TASK_ID,
            NAMESPACE_CAP_HANDLE,
            TASK_CREATE_ROOT_NS_RIGHTS,
            task_id,
            slot,
        ) {
            Ok(root) => {
                if self.tasks.set_root_ns_cap(task_id, root).is_err() {
                    self.retire_capability(root);
                    self.tasks.remove(task_id);
                    return Err(TaskError::CapacityExceeded);
                }
                Ok(())
            }
            Err(DeriveError::AuditFull) => {
                self.tasks.remove(task_id);
                Err(TaskError::AuditFull)
            }
            Err(_) => {
                self.tasks.remove(task_id);
                Err(TaskError::CapacityExceeded)
            }
        }
    }

    // ------------------------------------------------------------------
    // DG-5-4b-3c：受管服务组（G1-c）
    // ------------------------------------------------------------------

    /// 本实例的组表（按审计区段身份索引；与 gate 表同一模式）。
    pub(crate) fn group_table(&self) -> GroupTable {
        GROUP_TABLES
            .with(|cells| cells[self.audit.base / MAX_AUDIT_EVENTS])
            .expect("group table claimed at boot")
    }

    fn save_group_table(&self, table: GroupTable) {
        GROUP_TABLES.with_mut(|cells| cells[self.audit.base / MAX_AUDIT_EVENTS] = Some(table));
    }

    /// 由 `create_state` 在实例建好后调用：领取组表并登记实例。
    pub(super) fn claim_group_table(&self) {
        self.save_group_table(GroupTable::new());
    }

    /// 创建一个空组并铸造调用者持有的根 Capability（`{Derive, GroupJoin, GroupDestroy}`）。
    pub fn group_create(&mut self, caller: u32) -> Result<Handle, GroupOpError> {
        if !self.tasks.is_live(caller) {
            return Err(GroupOpError::Auth(AuthError::NoSuchCapability));
        }
        if !self.audit_can_append(2) {
            return Err(GroupOpError::AuditFull);
        }
        let mut table = self.group_table();
        let group_id = table.create().map_err(GroupOpError::Group)?;
        self.save_group_table(table);
        let handle = match self.mint_root_capability(
            caller,
            GROUP_ROOT_RIGHTS,
            ObjectRef::Group(group_id),
        ) {
            Ok(handle) => handle,
            Err(error) => {
                let mut table = self.group_table();
                table.finish_destroy(group_id);
                self.save_group_table(table);
                return Err(match error {
                    DeriveError::AuditFull => GroupOpError::AuditFull,
                    _ => GroupOpError::CapacityExceeded,
                });
            }
        };
        self.audit_append(AuditEvent::ObjectCreated {
            object_id: group_id,
            kind: ObjectKind::Group,
        });
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: handle,
            holder: self.space_of(caller),
        });
        Ok(handle)
    }

    /// 把 Task 加入组：组能力需 `GroupJoin`，成员 Task Capability 需 `TaskDestroy`。
    pub fn group_join(
        &mut self,
        caller: u32,
        group_cap: Handle,
        task_cap: Handle,
    ) -> Result<(), GroupOpError> {
        self.authorize(caller, group_cap, Right::GroupJoin)
            .map_err(GroupOpError::Auth)?;
        let Some(ObjectRef::Group(group_id)) = self.target_of(group_cap) else {
            return Err(GroupOpError::Auth(AuthError::TargetDead));
        };
        self.authorize(caller, task_cap, Right::TaskDestroy)
            .map_err(GroupOpError::Auth)?;
        let Some(ObjectRef::Task(task_id)) = self.target_of(task_cap) else {
            return Err(GroupOpError::InvalidMember);
        };
        // 自身不能成为成员：组销毁由创建者发起，成员终止不能包含调用者。
        if task_id == caller || task_id == INIT_TASK_ID || !self.tasks.is_live(task_id) {
            return Err(GroupOpError::InvalidMember);
        }
        if self.tasks.status_of(task_id) == Some(TaskStatus::Prepared) {
            return Err(GroupOpError::InvalidMember);
        }
        if !self.audit_can_append(1) {
            return Err(GroupOpError::AuditFull);
        }
        let mut table = self.group_table();
        table.join(group_id, task_id).map_err(GroupOpError::Group)?;
        self.save_group_table(table);
        self.audit_append(AuditEvent::GroupJoined {
            group: group_id,
            task: task_id,
        });
        Ok(())
    }

    /// 销毁组并终止全部成员：预检通过后按既有 Task 销毁路径逐个终止。
    ///
    /// 预检（任一成员不可终止、审计不足）失败时组、成员与能力全部不变。预检通过后
    /// 若单成员终止失败，不复活已终止成员：组置为失败状态并返回原因（契约 G1 第 5 条）。
    pub fn group_destroy(
        &mut self,
        caller: u32,
        group_cap: Handle,
        root_of: impl Fn(u32) -> Option<u64>,
        phys_offset: u64,
    ) -> Result<GroupDestroyed, GroupOpError> {
        self.authorize(caller, group_cap, Right::GroupDestroy)
            .map_err(GroupOpError::Auth)?;
        let Some(ObjectRef::Group(group_id)) = self.target_of(group_cap) else {
            return Err(GroupOpError::Auth(AuthError::TargetDead));
        };
        let members = self
            .group_table()
            .members(group_id)
            .ok_or(GroupOpError::Group(GroupError::NotFound))?;
        // 原子预检：先确定全部成员都能走既有销毁路径，且审计总量足够。
        let mut cost = MAX_TASKS + 1;
        for &member in members.iter().flatten() {
            if member == caller || member == INIT_TASK_ID {
                return Err(GroupOpError::Preflight);
            }
            let Some(status) = self.tasks.status_of(member) else {
                return Err(GroupOpError::Preflight);
            };
            if !self.tasks.is_live(member)
                || matches!(status, TaskStatus::Running | TaskStatus::Prepared)
            {
                return Err(GroupOpError::Preflight);
            }
            if self
                .process_of(member)
                .and_then(|id| self.processes.find(id))
                .is_some_and(|process| process.leader == member && process.thread_count > 1)
            {
                return Err(GroupOpError::Preflight);
            }
            cost += self.destroy_audit_events(member);
        }
        if self.gate_audit_diagnostic().is_some()
            || (self
                .wait_objects
                .iter()
                .any(|object| object.completion_owner.is_some())
                && self
                    .preflight_gate_audit(
                        cost,
                        self.task_cookie(caller).unwrap_or(0),
                        gate_audit::Operation::Destroy,
                    )
                    .is_err())
            || !self.audit_can_append_kernel(cost)
        {
            return Err(GroupOpError::AuditFull);
        }
        let snapshot = {
            let mut table = self.group_table();
            let snapshot = table.begin_destroy(group_id).map_err(GroupOpError::Group)?;
            self.save_group_table(table);
            snapshot
        };
        let mut destroyed = GroupDestroyed::EMPTY;
        for &member in snapshot.iter().flatten() {
            let root = if self.task_is_thread(member) {
                None
            } else {
                root_of(member)
            };
            match self.task_destroy(caller, member, root, phys_offset) {
                Ok(()) => destroyed.push(member),
                Err(error) => {
                    let mut table = self.group_table();
                    table.fail_destroy(group_id);
                    self.save_group_table(table);
                    return Err(GroupOpError::Task(error));
                }
            }
        }
        let mut table = self.group_table();
        table.finish_destroy(group_id);
        self.save_group_table(table);
        // 组销毁属内核回收事务的一部分：记入内核域，避免调用者域预算不足时
        // 在已终止全部成员后触发追加 panic。
        self.audit_append_kernel(AuditEvent::ObjectDestroyed {
            object_id: group_id,
            kind: ObjectKind::Group,
        });
        Ok(destroyed)
    }

    /// §13.1/W13：为一次**已提交**的 Task 状态迁移追加 `TaskStateChanged`。
    ///
    /// 容量预检必须**先于**迁移提交：调用方在改动状态前用 `can_append(1)` 预检，失败即
    /// `AuditFull` 且状态不变（§6.5 先验证后原子提交）。容量不足时调度会显式失败，
    /// 不静默丢弃事件。
    fn audit_transition(&mut self, task_id: u32, status: TaskStatus) {
        self.audit_append(AuditEvent::TaskStateChanged { task_id, status });
    }

    /// §8.4 步骤 3 + §13.1：`Ready → Running` 并追加 `TaskStateChanged`。
    pub fn schedule_task(&mut self, task_id: u32) -> Result<(), TaskError> {
        if self.gate_audit_diagnostic().is_some() || !self.audit_can_append_kernel(1) {
            return Err(TaskError::AuditFull);
        }
        self.tasks.schedule(task_id)?;
        self.audit_append_kernel(AuditEvent::TaskStateChanged {
            task_id,
            status: TaskStatus::Running,
        });
        Ok(())
    }

    /// §8.4 + §13.1：`Running → Ready`（协作让出）并追加 `TaskStateChanged`。
    pub fn yield_task(&mut self, task_id: u32) -> Result<(), TaskError> {
        if self.gate_audit_diagnostic().is_some() || !self.audit_can_append_kernel(1) {
            return Err(TaskError::AuditFull);
        }
        self.tasks.yield_task(task_id)?;
        self.audit_append_kernel(AuditEvent::TaskStateChanged {
            task_id,
            status: TaskStatus::Ready,
        });
        Ok(())
    }

    /// §8.2/§12.9 + §13.1：`Running|Ready → BlockedRecv` 并追加 `TaskStateChanged`。
    pub fn block_recv_task(&mut self, task_id: u32) -> Result<(), TaskError> {
        if !self.audit_can_append(1) {
            return Err(TaskError::AuditFull);
        }
        self.tasks.block_recv(task_id)?;
        self.audit_transition(task_id, TaskStatus::BlockedRecv);
        Ok(())
    }

    /// §8.2 唤醒 + §13.1：`BlockedRecv → Ready` 并追加 `TaskStateChanged`（无迁移则不追加）。
    pub fn wake_recv_task(&mut self, task_id: u32) -> Result<(), TaskError> {
        if !self.tasks.is_blocked_recv(task_id) {
            return Ok(());
        }
        if !self.audit_can_append(1) {
            return Err(TaskError::AuditFull);
        }
        self.tasks.wake_recv(task_id)?;
        self.audit_transition(task_id, TaskStatus::Ready);
        Ok(())
    }

    /// §12.9 pending 直投：写 pending 并在 `BlockedRecv` 时唤醒（§13.1 记 `→ Ready`）。
    pub fn set_pending_task(&mut self, task_id: u32, message: IpcMessage) -> Result<(), TaskError> {
        let wakes = self.tasks.is_blocked_recv(task_id);
        if wakes && !self.audit_can_append(1) {
            return Err(TaskError::AuditFull);
        }
        self.tasks.set_pending(task_id, message)?;
        if wakes {
            self.audit_transition(task_id, TaskStatus::Ready);
        }
        Ok(())
    }

    /// S2-D4：§8.1 `task_create` 的完整成功动作。
    ///
    /// 失败保持在**任何状态修改之前**：全部前置（§8.1 1–8）与容量/审计预检先做；提交阶段
    /// （建记录 → 铸 manager/self → 派生 root_ns → 移动 initial_caps → 审计）在预检保证下逐条
    /// 不可能失败，任一失败仍按已提交量回滚。
    ///
    /// `boot_root` 是新 Task 地址空间的克隆源（bootloader 根，含内核高半区）；`phys_offset` 是
    /// 物理直映射偏移。新根清空三个用户 PML4 槽，代码页按 §8.1 步骤 2 装成 `{R, X}` 用户映射并
    /// 记入 `TaskVspaceTable`。返回的 [`TaskCreateOutcome`] 由 syscall 层登记到调度器（`sched`
    /// 不属于本模型层）。
    pub fn task_create(
        &mut self,
        caller: u32,
        req: &TaskCreateRequest,
        boot_root: u64,
        phys_offset: u64,
    ) -> Result<TaskCreateOutcome, TaskCreateError> {
        self.task_create_mode(caller, req, boot_root, phys_offset, false)
    }

    /// DG-5-4e：与 [`Self::task_create`] 相同，但正常 id 用尽时回收一个 Dead Task 槽。
    pub fn task_create_reclaim(
        &mut self,
        caller: u32,
        req: &TaskCreateRequest,
        boot_root: u64,
        phys_offset: u64,
    ) -> Result<TaskCreateOutcome, TaskCreateError> {
        self.task_create_mode(caller, req, boot_root, phys_offset, true)
    }

    fn task_create_mode(
        &mut self,
        caller: u32,
        req: &TaskCreateRequest,
        boot_root: u64,
        phys_offset: u64,
        reclaim_dead: bool,
    ) -> Result<TaskCreateOutcome, TaskCreateError> {
        // ---- 前置 1：代码 Segment Capability ----
        if self.slots.check(req.code_seg_cap) != SlotState::Live {
            return Err(TaskCreateError::NoSuchCapability);
        }
        if self.holder_of(req.code_seg_cap) != Some(self.space_of(caller)) {
            return Err(TaskCreateError::NotHolder);
        }
        let code_seg_id = match self.target_of(req.code_seg_cap) {
            Some(ObjectRef::Segment(id)) if self.target_live(ObjectRef::Segment(id)) => id,
            _ => return Err(TaskCreateError::NoSuchCapability),
        };
        let code_rights = self
            .rights_of(req.code_seg_cap)
            .ok_or(TaskCreateError::NoSuchCapability)?;
        if !code_rights.contains(Right::SegMapR) || !code_rights.contains(Right::SegMapX) {
            return Err(TaskCreateError::MissingRight);
        }
        // ---- 前置 2：代码范围 ----
        let frame_count = self
            .segment_property(code_seg_id, |segment| segment.frame_count() as u64)
            .unwrap_or(0);
        let code_end_offset = req
            .code_offset
            .checked_add(req.code_pages)
            .ok_or(TaskCreateError::InvalidCodeRange)?;
        if req.code_pages == 0 || code_end_offset > frame_count {
            return Err(TaskCreateError::InvalidCodeRange);
        }
        // ---- 前置 3：入口落在代码范围内 ----
        if !req.load_base.is_multiple_of(crate::mem::FRAME_SIZE) {
            return Err(TaskCreateError::InvalidEntry);
        }
        let code_end = req
            .code_pages
            .checked_mul(crate::mem::FRAME_SIZE)
            .and_then(|span| req.load_base.checked_add(span))
            .ok_or(TaskCreateError::InvalidEntry)?;
        if req.entry < req.load_base || req.entry >= code_end {
            return Err(TaskCreateError::InvalidEntry);
        }
        // ---- 前置 4/5：父 Namespace Capability 与 root_rights ----
        if self.slots.check(req.parent_ns_cap) != SlotState::Live {
            return Err(TaskCreateError::InvalidNamespace);
        }
        if self.holder_of(req.parent_ns_cap) != Some(self.space_of(caller)) {
            return Err(TaskCreateError::NotHolder);
        }
        let parent_is_live_ns = matches!(
            self.target_of(req.parent_ns_cap),
            Some(ObjectRef::Namespace(id)) if self.target_live(ObjectRef::Namespace(id))
        );
        if !parent_is_live_ns {
            return Err(TaskCreateError::InvalidNamespace);
        }
        let parent_rights = self
            .rights_of(req.parent_ns_cap)
            .ok_or(TaskCreateError::InvalidNamespace)?;
        if !parent_rights.contains(Right::NsResolve) || !parent_rights.contains(Right::Derive) {
            return Err(TaskCreateError::MissingRight);
        }
        if !req.root_rights.contains(Right::NsResolve)
            || !req.root_rights.subset_of(parent_rights)
            || !req.root_rights.well_typed(ObjectKind::Namespace)
        {
            return Err(TaskCreateError::RightsExceeded);
        }
        // ---- 前置 6：initial_caps ----
        let mut initial_count = 0usize;
        for (index, cap) in req.initial_caps.iter().copied().enumerate() {
            if cap.is_zero() {
                continue;
            }
            if req.initial_caps[..index].contains(&cap) {
                return Err(TaskCreateError::DuplicateCap);
            }
            if cap == req.code_seg_cap || cap == req.parent_ns_cap {
                return Err(TaskCreateError::InvalidInitialCap);
            }
            if self
                .tasks
                .entries
                .iter()
                .flatten()
                .any(|task| task.root_ns_cap == cap)
            {
                return Err(TaskCreateError::StructuralCap);
            }
            if self.slots.check(cap) != SlotState::Live
                || self.holder_of(cap) != Some(self.space_of(caller))
            {
                return Err(TaskCreateError::InvalidInitialCap);
            }
            if self
                .target_of(cap)
                .is_none_or(|_| !self.cap_target_live(cap))
                || self.rights_of(cap).is_none()
            {
                return Err(TaskCreateError::InvalidInitialCap);
            }
            initial_count += 1;
        }
        // ---- 前置 7：任务表 / 三条新能力及其完整提交预算 ----
        if !self.space_task_headroom(self.space_of(caller))
            || !self.mapped_page_headroom(self.space_of(caller), req.code_pages as usize)
        {
            return Err(TaskCreateError::CapacityExceeded);
        }
        let free_id = (INIT_TASK_ID + 1..MAX_TASKS as u32)
            .find(|id| self.tasks.find(*id).is_none() && !self.domain_id_busy(*id));
        // DG-5-4b-1：监督者镜像在首任管理器之前多建一个 Task；让显式 reclaim 变体
        // 提前复用 Dead 槽，使固定 18 槽表仍能容纳既有服务（默认语义不变）。
        let prefer_dead =
            reclaim_dead && (cfg!(feature = "service-supervisor") || free_id.is_none());
        let new_id = if prefer_dead {
            match self.reclaimable_dead_task() {
                Some(id) => id,
                None => free_id.ok_or(TaskCreateError::CapacityExceeded)?,
            }
        } else {
            free_id.ok_or(TaskCreateError::CapacityExceeded)?
        };
        crate::quota::retire_domain(new_id);
        if self.slots.normal_free_count() < 3
            || self.cap_history_count + 3 > MAX_CAPABILITY_HISTORY
            || self.next_cap_id.checked_add(3).is_none()
        {
            return Err(TaskCreateError::CapacityExceeded);
        }
        let gate_loss = self.gate_cap_loss_plan(&req.initial_caps, Some(new_id));
        // Manager mint, self/root derivations, TaskCreated, transfers and any
        // resulting Gate orphaning must all fit before allocating page tables.
        if !self.preflight_gate_cap_loss(gate_loss, 4 + initial_count, caller, false) {
            return Err(TaskCreateError::AuditFull);
        }
        if self.processes.count == MAX_PROCESSES {
            return Err(TaskCreateError::CapacityExceeded);
        }
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        // ---- 成功动作 2：新地址空间 + 代码页 ----
        let root =
            crate::frames::allocate_root_frame(new_id).map_err(|_| TaskCreateError::NoMemory)?;
        let mut fresh_tables = [0u64; 4];
        let mut fresh_count = 0usize;
        let rollback = |fresh_tables: &[u64; 4], fresh_count: usize| {
            for frame in fresh_tables[..fresh_count].iter().copied() {
                let _ = crate::frames::release_table_frame(frame);
            }
            let _ = crate::frames::release_table_frame(root);
        };
        crate::vspace::clone_root(boot_root, root, map);
        for slot in [
            crate::user::USER_SLOT,
            crate::user::USER2_SLOT,
            crate::user::USER3_SLOT,
        ] {
            crate::vspace::zero_slot(root, slot, map);
        }
        for index in 0..req.code_pages {
            let va = req.load_base + index * crate::mem::FRAME_SIZE;
            let Some(frame) =
                self.segment_frame(code_seg_id, req.code_offset as usize + index as usize)
            else {
                rollback(&fresh_tables, fresh_count);
                return Err(TaskCreateError::NoSuchCapability);
            };
            let mut alloc_count = fresh_count;
            let mapped = crate::vspace::map_4k(
                root,
                va,
                map,
                || match crate::frames::allocate_table_frame_for(root) {
                    Ok(table) => {
                        if alloc_count < fresh_tables.len() {
                            fresh_tables[alloc_count] = table;
                            alloc_count += 1;
                        }
                        Some(table)
                    }
                    Err(_) => None,
                },
                frame,
                false,
                true,
                |frame| {
                    let _ = crate::frames::release_table_frame(frame);
                },
            );
            fresh_count = alloc_count;
            if mapped.is_err() {
                rollback(&fresh_tables, fresh_count);
                return Err(TaskCreateError::NoMemory);
            }
        }
        // ---- 成功动作 1：Task 记录 ----
        let dead_backup = if reclaim_dead && self.tasks.find(new_id).is_some() {
            let backup = self.tasks.find(new_id).copied();
            self.tasks.remove(new_id);
            backup
        } else {
            None
        };
        if self.create_task_record(new_id, req.entry).is_err() {
            if let Some(record) = dead_backup {
                self.tasks.restore(record);
            }
            rollback(&fresh_tables, fresh_count);
            return Err(TaskCreateError::CapacityExceeded);
        }
        if let Some(task) = self.tasks.find_mut(new_id) {
            // §8.1 成功动作 1/2：记录调用者为创建者；种类/节点沿用 CPU/本节点。
            task.creator = caller;
            // DG-7-1c-d：代码来自启动映像段才允许铸设备窗口。
            task.device_authority = code_seg_id == USER_SEGMENT_ID_FIRST;
        }
        let mut vspace_count = 0u64;
        for index in 0..req.code_pages {
            let va = req.load_base + index * crate::mem::FRAME_SIZE;
            let inserted = self.vspace.insert(VspaceEntry {
                task_id: NonZeroU32::new(new_id).expect("task id is nonzero"),
                va,
                seg_id: code_seg_id,
                seg_offset: req.code_offset + index,
                access: Rights::from_rights(&[Right::SegMapR, Right::SegMapX]),
            });
            if inserted.is_err() {
                while vspace_count > 0 {
                    vspace_count -= 1;
                    let va = req.load_base + vspace_count * crate::mem::FRAME_SIZE;
                    let _ = self.vspace.remove(new_id, va);
                }
                let _ = self.tasks.remove(new_id);
                if let Some(record) = dead_backup {
                    self.tasks.restore(record);
                }
                rollback(&fresh_tables, fresh_count);
                return Err(TaskCreateError::CapacityExceeded);
            }
            vspace_count += 1;
        }
        // ---- 成功动作 3/4：manager cap（调用者）与 self cap（新 Task） ----
        let Ok(manager_cap) =
            self.mint_root_capability(caller, MANAGER_TASK_RIGHTS, ObjectRef::Task(new_id))
        else {
            let _ = self.tasks.remove(new_id);
            if let Some(record) = dead_backup {
                self.tasks.restore(record);
            }
            rollback(&fresh_tables, fresh_count);
            return Err(TaskCreateError::CapacityExceeded);
        };
        // §8.1 动作 8 + §13.1：铸造即追加 `CapabilityMinted`（`mint_root_capability` 只
        // `can_append(1)` 预留额度、由调用者补发——与 `ns_create` 同模式）。
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: manager_cap,
            holder: self.space_of(caller),
        });
        // §8.1 动作 4：self Cap 从 manager Cap **派生**（`parent = manager_cap`、权限相同），
        // 非独立铸造；`derive_capability_to_holder` 内部追加 `CapabilityDerived`（W2 溯源链）。
        let Ok(self_cap) =
            self.derive_capability_to_holder(caller, manager_cap, MANAGER_TASK_RIGHTS, new_id)
        else {
            self.retire_capability(manager_cap);
            let _ = self.tasks.remove(new_id);
            if let Some(record) = dead_backup {
                self.tasks.restore(record);
            }
            rollback(&fresh_tables, fresh_count);
            return Err(TaskCreateError::CapacityExceeded);
        };
        self.tasks.find_mut(new_id).expect("new task").self_cap = self_cap;
        // ---- 成功动作 6：从 parent_ns_cap 派生新 Task 的结构性根 ----
        let Ok(root_ns_cap) =
            self.derive_capability_to_holder(caller, req.parent_ns_cap, req.root_rights, new_id)
        else {
            self.retire_capability(self_cap);
            self.retire_capability(manager_cap);
            let _ = self.tasks.remove(new_id);
            if let Some(record) = dead_backup {
                self.tasks.restore(record);
            }
            rollback(&fresh_tables, fresh_count);
            return Err(TaskCreateError::CapacityExceeded);
        };
        if self.tasks.set_root_ns_cap(new_id, root_ns_cap).is_err() {
            self.retire_capability(root_ns_cap);
            self.retire_capability(self_cap);
            self.retire_capability(manager_cap);
            let _ = self.tasks.remove(new_id);
            if let Some(record) = dead_backup {
                self.tasks.restore(record);
            }
            rollback(&fresh_tables, fresh_count);
            return Err(TaskCreateError::CapacityExceeded);
        }
        // ---- 成功动作 7：initial_caps 从调用者移入新 Task ----
        for cap in req.initial_caps.iter().copied() {
            if cap.is_zero() {
                continue;
            }
            let from = CapabilityLocation::HeldByTask(self.space_of(caller));
            self.positions
                .move_to_task(cap, self.space_of(caller), new_id)
                .expect("initial capabilities validated before Task creation");
            self.audit_append(AuditEvent::CapabilityMoved {
                cap,
                from,
                to: CapabilityLocation::HeldByTask(new_id),
            });
        }
        // ---- 成功动作 8：TaskCreated（M15b：新 Task 建立单线程 Process，leader 为新 Task） ----
        if let Some(process) = self.create_process(new_id) {
            self.attach_thread(process, new_id);
        }
        self.audit_append(AuditEvent::TaskCreated {
            task_id: new_id,
            generation: self.tasks.find(new_id).expect("created task").generation,
        });
        // Apply loss once after all initial tokens have moved; orphaning one
        // request must not invalidate a later transfer halfway through creation.
        self.commit_gate_cap_loss(gate_loss);
        Ok(TaskCreateOutcome {
            manager_cap,
            self_cap,
            root_ns_cap,
            task_id: new_id,
            root_phys: root,
        })
    }

    /// §8.2 `task_destroy` 的完整路径。`root_phys = Some` 时先执行步骤 1（删除目标全部页映射、
    /// 归还空表帧与目标根帧）；`None` 供不经地址空间的模型层调用。
    ///
    /// **切片 V**：`caller` 为目标自身时走 [`Self::task_destroy_self`]（§8.2「删除自身是合法
    /// 的」）。该判断必须先于 `prepare_destroy`——调用者此刻是 `Running`，否则会先撞
    /// `CannotDestroyRunning` 而永远走不到自毁。
    pub fn task_destroy(
        &mut self,
        caller: u32,
        task_id: u32,
        root_phys: Option<u64>,
        phys_offset: u64,
    ) -> Result<(), TaskError> {
        if self.tasks.status_of(task_id) == Some(TaskStatus::Prepared)
            && !self.task_launch_held(task_id)
        {
            return Err(TaskError::NotReady);
        }
        if self
            .process_of(task_id)
            .and_then(|id| self.processes.find(id))
            .is_some_and(|p| p.leader == task_id && p.thread_count > 1)
        {
            return Err(TaskError::HasLiveThreads);
        }
        if task_id == caller {
            return self.task_destroy_self(caller, root_phys, phys_offset);
        }
        self.tasks.prepare_destroy(task_id)?;
        if !self.can_audit_task_destroy(task_id) {
            return Err(TaskError::AuditFull);
        }
        self.cancel_prepared_children(task_id)?;
        self.teardown_vspace(task_id, root_phys, phys_offset)?;
        self.destroy_task_model(task_id)
    }

    /// 切片 V：§8.2 的自毁路径。
    ///
    /// 模型清理与 [`Self::task_destroy`] 一致，唯一区别是**页表帧（含根帧）只入延迟队列**：
    /// 自毁者此刻正运行在自己的 CR3 上，必须等 `sched::resume` 完成 `write_cr3` 之后
    /// （`sched::flush_deferred_frames`）才能归还。
    ///
    /// 不触碰调度器：后继任务的存在性与切换由 syscall 层（`pick_next` + `exit_to`）负责。
    fn task_destroy_self(
        &mut self,
        caller: u32,
        root_phys: Option<u64>,
        phys_offset: u64,
    ) -> Result<(), TaskError> {
        if caller == INIT_TASK_ID {
            return Err(TaskError::CannotDestroyInit);
        }
        // 自身作为销毁目标是合法的（§8.2），故不做 `CannotDestroyRunning` 检查。
        if !self.can_audit_task_destroy(caller) {
            return Err(TaskError::AuditFull);
        }
        self.cancel_prepared_children(caller)?;
        if root_phys.is_some() {
            let mut mappings = 0;
            self.vspace
                .for_each_entry(|entry| mappings += usize::from(entry.task_id.get() == caller));
            if !crate::sched::can_defer_frames(1 + 3 * mappings) {
                return Err(TaskError::CapacityExceeded);
            }
        }
        self.release_device_state(caller)?;
        if let Some(root) = root_phys {
            let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
            // SPEC-107：逐个挑出该任务的映射并拆除——不复制 VA 到栈上快照，去掉「容量常量放大
            // 即挤压内核栈」的隐式耦合（SPEC-106 §5.4 的 `SYS_TASK_DESTROY` 栈溢出）。
            // ponytail: bounded O(n²) scan on destroy; indexed mappings if this
            // becomes a bottleneck with larger address spaces.
            while let Some(entry_va) = self.vspace.first_mapping(caller) {
                // STAB-1c：兄弟线程可能仍在其它 CPU 上运行同一 root；确认后才延迟归还。
                match unmap_leaf_confirmed(root, entry_va, map, FreedRelease::CpuDeferred) {
                    Ok(()) => {}
                    // M17b：子根中可能没有该模型条目（共享/大页/已拆除），视为已拆除。
                    Err(crate::vspace::VspaceError::BadRoot) => {}
                    Err(_) => return Err(TaskError::NoSuchTask),
                }
                let _ = self.vspace.remove(caller, entry_va);
            }
            // STAB-1f：根 PML4 可能仍被其它共享 root 的 CPU 使用，等全部离开再回收。
            crate::tlb::retire_root(root);
        }
        self.destroy_task_body(caller)
    }

    /// Whole-Process exit: preflight the complete group, remove workers before
    /// their shared authority-space leader, and report one wait status.
    pub fn terminate_process(
        &mut self,
        leader: u32,
        status: ProcessExit,
        root: Option<u64>,
        offset: u64,
        active_root: bool,
    ) -> Result<ProcessTermination, TaskError> {
        if leader == INIT_TASK_ID {
            return Err(TaskError::CannotDestroyInit);
        }
        if !self.tasks.is_live(leader) {
            return Err(TaskError::NoSuchTask);
        }
        if self.tasks.status_of(leader) == Some(TaskStatus::Prepared)
            && !self.task_launch_held(leader)
        {
            return Err(TaskError::NotReady);
        }
        let process_id = self.process_of(leader);
        let process = process_id.and_then(|id| self.processes.find(id).copied());
        if process.is_some_and(|p| p.leader != leader) {
            return Err(TaskError::HasLiveThreads);
        }
        let parent = process
            .and_then(|p| p.parent)
            .and_then(|id| self.processes.find(id))
            .map(|p| p.leader);
        let cookie = self.task_cookie(leader).expect("live leader");
        let callback_wake = parent.is_some_and(|id| {
            let slot = crate::signal::route(id, 0);
            slot != 0
                && crate::signal::action(id, slot).is_some_and(|a| a.handler > 1)
                && crate::signal::mask(id) & (1 << (slot - 1)) == 0
                && matches!(
                    self.tasks.status_of(id),
                    Some(TaskStatus::BlockedWait | TaskStatus::BlockedRecv)
                )
        });
        let members = process.map_or(1u32 << leader, |p| p.threads);
        let cost = (1..MAX_TASKS as u32)
            .filter(|id| members & (1 << id) != 0)
            .map(|id| self.destroy_audit_events(id))
            .sum::<usize>()
            + MAX_TASKS
            + usize::from(callback_wake);
        if self.gate_audit_diagnostic().is_some()
            || (self
                .wait_objects
                .iter()
                .any(|o| o.completion_owner.is_some())
                && self
                    .preflight_gate_audit(
                        cost,
                        self.task_cookie(leader).unwrap_or(0),
                        gate_audit::Operation::Destroy,
                    )
                    .is_err())
            || !self.audit_can_append_kernel(cost)
        {
            return Err(TaskError::AuditFull);
        }
        if active_root
            && root.is_some()
            && !crate::sched::can_defer_frames(1 + 3 * self.vspace.count)
        {
            return Err(TaskError::CapacityExceeded);
        }
        for id in 1..MAX_TASKS as u32 {
            if members & (1 << id) != 0 {
                self.cancel_prepared_children(id)?;
            }
        }
        // Finish the fallible device barrier before deleting any worker.
        self.release_device_state(leader)?;
        for id in 1..MAX_TASKS as u32 {
            if id != leader && members & (1 << id) != 0 {
                self.destroy_task_body(id)?;
            }
        }
        if active_root {
            self.task_destroy_self(leader, root, offset)?;
        } else {
            self.teardown_vspace(leader, root, offset)?;
            self.destroy_task_body(leader)?;
        }
        let wakes = match process_id {
            Some(id) if self.processes.find(id).is_some() => {
                self.process_exit_reason(id, status)?
            }
            _ => WaitWake::empty(),
        };
        Ok(ProcessTermination {
            leader,
            members,
            wakes,
            parent,
            cookie,
        })
    }

    /// §8.2 步骤 2/3/4/8/9 所需的审计条数（丢弃消息 + pending + `TaskDestroyed`）。
    fn destroy_audit_events(&self, task_id: u32) -> usize {
        let pending = self
            .tasks
            .find(task_id)
            .is_some_and(|task| task.pending.is_some());
        let mut dropped = 0usize;
        let mut dropped_caps = 0usize;
        for message in self.ipc.entries[..self.ipc.count].iter().flatten() {
            if message.receiver == task_id {
                dropped += 1;
                dropped_caps += message.capability_count as usize;
            }
        }
        let held = self
            .positions
            .entries
            .iter()
            .flatten()
            .filter(|position| position.location == CapabilityLocation::HeldByTask(task_id))
            .count();
        let subscriptions = self.exc_sources.entries[..self.exc_sources.count]
            .iter()
            .flatten()
            .filter(|source| source.subscribers[..source.count].contains(&Some(task_id)))
            .count();
        let thread_root = self.tasks.find(task_id).is_some_and(|task| {
            self.space_of(task_id) != task_id
                && !task.self_cap.is_zero()
                && self.holder_of(task.self_cap) == Some(self.space_of(task_id))
        });
        dropped
            + usize::from(thread_root)
            + dropped_caps
            + held
            + subscriptions
            + usize::from(pending)
            + 1
            + self.completion_wait_count(task_id)
            + self.timers_of_recipient_audit_cost(task_id)
            + 2 * self.private_exec_segments.count()
            + self.gate_cleanup_audit_events(task_id)
    }

    /// 既有模型层入口（无地址空间拆除）：`caller` 取一个不可能是任务 id 的值。
    pub fn destroy_task(&mut self, task_id: u32) -> Result<(), TaskError> {
        self.task_destroy(u32::MAX, task_id, None, 0)
    }

    /// §12.10 的 `exc_resume`——**细化口径 (A)：`KernelActor` 代故障任务调用**。
    ///
    /// POSIR 侧要求「调用者 Task 处于 `Faulted`」，而细化层中 `Faulted` 任务不在 `Running`、
    /// 无法发起 syscall，故由内核在故障路径上代调；`sret_frame_seg_cap` 由内核持有的
    /// [`RESUME_FRAME_BUFFER`] 承担（同 SPEC-066 `HeldByKernel` 的取向）。**该口径偏差登记在案。**
    ///
    /// 前置（全部先于任何写入）：5（`Faulted` 且有 `pending_exc`）、6（种类可恢复）、
    /// 8（`kernel_resume_frame == None`）。成功动作：2 清 `pending_exc`、3 存
    /// `kernel_resume_frame`、4 追加 `TaskResumed`、5 `Faulted → Ready`。
    /// （动作 1「清零已消费帧字节」由调用方在缓冲上完成，见 [`kernel_exc_resume`]。）
    pub fn exc_resume_faulted(
        &mut self,
        task_id: u32,
        frame: crate::exc::SretFrame,
    ) -> Result<(), ExcResumeError> {
        let Some(task) = self.tasks.find(task_id) else {
            return Err(ExcResumeError::NoSuchTask);
        };
        let Some(pending) = task.pending_exc else {
            return Err(ExcResumeError::NotFaulted);
        };
        if task.status != TaskStatus::Faulted {
            return Err(ExcResumeError::NotFaulted);
        }
        if !pending.kind.is_recoverable() {
            return Err(ExcResumeError::UnrecoverableFault);
        }
        if crate::sched::kernel_resume_frame(task_id).is_some() {
            return Err(ExcResumeError::FramePending);
        }
        if !self.audit_can_append(1) {
            return Err(ExcResumeError::AuditFull);
        }
        // 预检已全部通过，此后不再有失败点。
        self.tasks
            .resume_faulted(task_id)
            .map_err(|_| ExcResumeError::NoSuchTask)?;
        crate::sched::set_kernel_resume_frame(task_id, frame);
        self.audit_append(AuditEvent::TaskResumed { task_id });
        Ok(())
    }

    /// §8.2 L735：目标是否处于「**不可恢复终态**」——判词 = **`exc_resume` 必定失败**。
    ///
    /// 与 [`Self::exc_resume_faulted`] 的前置**逐条对应**，防止两者漂移：
    /// - 前置 5（`Faulted` 且有 `pending_exc`）是本判据的前提；
    /// - 前置 6（`pending_exc.kind` 不可恢复）是本细化层内**唯一**能成立的不成功条件。
    ///
    /// **SPEC-074 收紧（登记）**：SPEC-072 的过渡口径还含「异常源已不存在」一支（依 §12.6
    /// L1440）。但 §12.10 的 `exc_source_cap` 授权语义在本细化层尚未实现（`exc_resume` 不查源），
    /// 源销毁后我们**照样能恢复**该任务——故那一支与实现不符，**据此撤销**。收紧后的判词只认
    /// 「种类不可恢复」，与 `exc_resume` 的实际前置一致。
    pub fn is_unrecoverable_faulted(&self, task_id: u32) -> bool {
        self.tasks.find(task_id).is_some_and(|task| {
            task.status == TaskStatus::Faulted
                && task
                    .pending_exc
                    .is_some_and(|pending| !pending.kind.is_recoverable())
        })
    }

    /// §8.2 的**内核回收路径**（`KernelActor`，**无需 `task_cap`**）。
    ///
    /// 前置：目标处于「不可恢复终态」（[`Self::is_unrecoverable_faulted`]）且不是 init。
    /// 成功动作与 [`Self::task_destroy`] 的模型清理一致——含 §8.2 步骤 6 清空 `pending_exc`
    /// 与 `kernel_resume_frame`、步骤 7 从异常源订阅集合移除、`TaskDestroyed` 审计。
    /// `root_phys` 给出时一并拆除目标地址空间（与 `task_destroy` 同一语义；内核回收方通常
    /// 也持有该根）。
    ///
    /// 失败即 `TaskError`，且前置校验先于任何写入。
    pub fn kernel_reclaim_task(
        &mut self,
        task_id: u32,
        root_phys: Option<u64>,
        phys_offset: u64,
    ) -> Result<(), TaskError> {
        if task_id == INIT_TASK_ID {
            return Err(TaskError::CannotDestroyInit);
        }
        if !self.is_unrecoverable_faulted(task_id) {
            return Err(TaskError::NotUnrecoverable);
        }
        if !self.can_audit_task_destroy(task_id) {
            return Err(TaskError::AuditFull);
        }
        self.cancel_prepared_children(task_id)?;
        self.teardown_vspace(task_id, root_phys, phys_offset)?;
        // §8.2 步骤 7：从所有异常源的订阅集合移除目标。
        self.exc_sources.remove_subscriber(task_id);
        self.destroy_task_body(task_id)
    }

    fn release_device_state(&mut self, task: u32) -> Result<(), TaskError> {
        if crate::iommu::release_task(task).map_err(|_| TaskError::CapacityExceeded)? {
            self.dma.remove_task(task);
        } else {
            self.dma.quarantine_task(task);
        }
        self.mmio.remove_task(task);
        Ok(())
    }

    /// 拆除目标地址空间（`task_destroy` 与内核回收路径共用）。
    fn teardown_vspace(
        &mut self,
        task_id: u32,
        root_phys: Option<u64>,
        phys_offset: u64,
    ) -> Result<(), TaskError> {
        self.release_device_state(task_id)?;
        let Some(root) = root_phys else {
            return Ok(());
        };
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        // SPEC-107：同 [`Self::task_destroy_self`]——滚动拆除，无栈上 VA 快照。
        while let Some(entry_va) = self.vspace.first_mapping(task_id) {
            // STAB-1c：进程组内其它 CPU 可能仍持有该 root 的翻译。
            unmap_leaf_confirmed(root, entry_va, map, FreedRelease::Immediate)
                .map_err(|_| TaskError::NoSuchTask)?;
            let _ = self.vspace.remove(task_id, entry_va);
        }
        // STAB-1f：根帧延迟到所有 CPU 离开该根后再回收。
        crate::tlb::retire_root(root);
        Ok(())
    }

    fn destroy_task_model(&mut self, task_id: u32) -> Result<(), TaskError> {
        self.tasks.prepare_destroy(task_id)?;
        self.destroy_task_body(task_id)
    }

    /// 销毁的公共清理体（§8.2 步骤 2/3/4/8/9），**不含** `prepare_destroy` 前置。
    ///
    /// 自毁路径（[`Self::task_destroy_self`]）复用它——调用者此刻是 `Running`，不能过
    /// `prepare_destroy` 的 Running 检查。
    fn destroy_task_body(&mut self, task_id: u32) -> Result<(), TaskError> {
        let pending_message = self.tasks.find(task_id).and_then(|task| task.pending);
        let mut dropped_message_ids = [0u32; MAX_MESSAGES];
        let mut dropped_count = 0;
        // §8.2 步骤 2/3：同时收集被丢弃的消息与其携带的 Capability（后者位置删除需丢弃事件）。
        let mut dropped_caps = [Handle::ZERO; MAX_MESSAGES * MAX_MESSAGE_CAPABILITIES];
        let mut dropped_cap_count = 0;
        for message in self.ipc.entries[..self.ipc.count].iter().flatten() {
            if message.receiver != task_id {
                continue;
            }
            if dropped_count < MAX_MESSAGES {
                dropped_message_ids[dropped_count] = message.id;
                dropped_count += 1;
            }
            for cap in message.capabilities[..message.capability_count as usize]
                .iter()
                .copied()
            {
                if dropped_cap_count < dropped_caps.len() {
                    dropped_caps[dropped_cap_count] = cap;
                    dropped_cap_count += 1;
                }
            }
        }
        if !self.can_audit_task_destroy(task_id) {
            return Err(TaskError::AuditFull);
        }
        // S6-M1/M1b：门控清理与预算同一事务——客户端销毁取消请求且不恢复帧，
        // 服务者销毁孤儿化门控并以 attach 配置值终结全部未决请求。
        self.gate_on_task_destroy(task_id);
        // Retire only the official kernel-minted thread root, preserving all
        // delegated descendants and other shared-Process capabilities.
        if self.space_of(task_id) != task_id {
            let cap = self.tasks.find(task_id).expect("task exists").self_cap;
            if !cap.is_zero() && self.holder_of(cap) == Some(self.space_of(task_id)) {
                self.drop_capability_inner(task_id, cap, true)
                    .map_err(|_| TaskError::NoSuchTask)?;
            }
        }
        // 审计容量检查先于 Process/结构根/能力位置的任何修改。
        self.detach_thread(task_id);
        let mut sources = [0u32; MAX_EXC_SOURCES];
        let mut source_count = 0;
        for source in self.exc_sources.entries[..self.exc_sources.count]
            .iter()
            .flatten()
        {
            if source.subscribers[..source.count].contains(&Some(task_id)) {
                sources[source_count] = source.id;
                source_count += 1;
            }
        }
        self.exc_sources.remove_subscriber(task_id);
        for source_id in sources[..source_count].iter().copied() {
            self.audit_append_kernel(AuditEvent::ExcUnsubscribed {
                source_id,
                task: task_id,
            });
        }
        // 先清目标结构根，再丢弃其 held token；不递归撤销外部后代。
        if let Some(task) = self.tasks.find_mut(task_id) {
            task.root_ns_cap = Handle::ZERO;
        }
        self.drop_task_capabilities(task_id)
            .map_err(|_| TaskError::NoSuchTask)?;
        for cap in dropped_caps[..dropped_cap_count].iter().copied() {
            if !cap.is_zero() && !self.retired_capability(cap) {
                self.retire_capability(cap);
                // §8.2 步骤 3/9：消息内 Capability 的位置被删除 → 追加丢弃事件。
                self.audit_append_kernel(AuditEvent::CapabilityDropped { cap });
            }
        }
        // §8.2 步骤 5：清理以该 Task 为 recipient 的全部 Timer（`Pending` 先记
        // `TimerCancelled(RecipientDestroyed)`，随后一律删除；已排队/已交付的通知不撤回）。
        self.destroy_timers_of_recipient(task_id);
        let _ = self.tasks.take_pending(task_id);
        self.ipc.remove_task(task_id);
        self.destroy_completion_waits(task_id);
        self.tasks.finish_destroy(task_id)?;
        // DG-5-4b-3c：Task 死亡自动离开所在组（幂等；组销毁过程也会调用）。
        {
            let mut table = self.group_table();
            table.leave(task_id);
            self.save_group_table(table);
        }
        self.fork_views.clear(task_id);
        self.reclaim_exec_segments()
            .map_err(|_| TaskError::NoSuchTask)?;
        // M15a-2：把该 Task 从所有 WaitObject 的等待队列移除。
        self.detach_waiter(task_id);
        for message_id in dropped_message_ids[..dropped_count].iter().copied() {
            self.audit_append_kernel(AuditEvent::MessageDropped { message_id });
        }
        if let Some(message) = pending_message {
            self.audit_append_kernel(AuditEvent::MessageDropped {
                message_id: message.id,
            });
        }
        self.audit_append_kernel(AuditEvent::TaskDestroyed {
            task_id,
            generation: self
                .tasks
                .find(task_id)
                .expect("dead task record")
                .generation,
        });
        self.reclaim_orphaned_segments();
        if self.cap_history_count >= HISTORY_COMPACT_WATERMARK {
            let _ = self.compact_retired_history();
        }
        Ok(())
    }

    /// §8.2：发送一条不带 Capability 的消息。
    ///
    /// `send_cap` 必须是**指向 `receiver`** 且含 `TaskSend` 的 Task Capability——授权绑定接收者，
    /// 不接受「持有任一 `TaskSend` cap 即可发给任意任务」的宽松判定。
    pub fn send_message(
        &mut self,
        sender: u32,
        receiver: u32,
        send_cap: Handle,
        payload: u64,
    ) -> Result<bool, IpcError> {
        self.send_message_with_capabilities(sender, receiver, send_cap, payload, &[])
    }

    /// §8.2：发送一条（可携带 Capability 的）消息。授权与失败语义同上。
    pub fn send_message_with_capabilities(
        &mut self,
        sender: u32,
        receiver: u32,
        send_cap: Handle,
        payload: u64,
        capability_ids: &[Handle],
    ) -> Result<bool, IpcError> {
        if !self.tasks.is_live(sender) || !self.tasks.is_live(receiver) {
            return Err(IpcError::NoSuchTask);
        }
        if self.authorize(sender, send_cap, Right::TaskSend).is_err()
            || self.target_of(send_cap) != Some(ObjectRef::Task(receiver))
        {
            return Err(IpcError::NotAuthorized);
        }
        if capability_ids.len() > MAX_MESSAGE_CAPABILITIES {
            return Err(IpcError::TooManyCapabilities);
        }
        let mut capabilities = [Handle::ZERO; MAX_MESSAGE_CAPABILITIES];
        for (index, cap) in capability_ids.iter().copied().enumerate() {
            if capabilities[..index].contains(&cap) {
                return Err(IpcError::InvalidCapability);
            }
            match self.slots.check(cap) {
                SlotState::Live => {}
                SlotState::Free | SlotState::Stale => return Err(IpcError::InvalidCapability),
            }
            if self.holder_of(cap) != Some(self.space_of(sender)) {
                return Err(IpcError::CapabilityHolderMismatch);
            }
            // §9.1 前置 5：待传 Capability 必须 `usable`（目标对象仍存活）。
            self.target_of(cap).ok_or(IpcError::InvalidCapability)?;
            if !self.cap_target_live(cap) {
                return Err(IpcError::InvalidCapability);
            }
            // §9.1 前置 6：任何活动 Task 的结构性根 Namespace Capability 都不得随消息转移。
            // init 的 `SERVICE_SETUP_TAG` 已改为先派生副本（ISSUE-AUTH-004）。
            if self.is_structural_root_ns_cap(cap) {
                return Err(IpcError::StructuralCap);
            }
            capabilities[index] = cap;
        }
        let direct_delivery = self.tasks.is_blocked_recv(receiver);
        if !direct_delivery && self.ipc.count == MAX_MESSAGES {
            return Err(IpcError::QueueFull);
        }
        // STAB-4e：排队路径占用全局队列槽位，先检查发送方域的余额。
        // 直投不占队列槽位，故不受本域限额约束。
        if !direct_delivery && !self.queued_message_headroom(sender) {
            return Err(IpcError::QueueFull);
        }
        // §13.1：每个携带的 Capability 都发生一次位置变化（→ `InMessage` 或 `HeldBy(receiver)`），
        // 各追加一条 `CapabilityMoved`。
        let audit_events = (if direct_delivery { 3 } else { 1 }) + capability_ids.len();
        if !self.ipc.can_allocate_ids(1) {
            return Err(IpcError::QueueFull);
        }
        let destination = if direct_delivery {
            Some(self.space_of(receiver))
        } else {
            None
        };
        let gate_loss = self.gate_cap_loss_plan(capability_ids, destination);
        if !self.preflight_gate_cap_loss(gate_loss, audit_events, sender, false) {
            return Err(IpcError::AuditFull);
        }
        let message = IpcMessage {
            id: self.ipc.allocate_id(),
            sender,
            sender_generation: self.tasks.find(sender).expect("live sender").generation,
            receiver,
            payload,
            capabilities,
            capability_count: capability_ids.len() as u32,
            // STAB-4e：入队时快照发送方能力空间；发送方之后被销毁或换域，
            // 不改变已排队消息的归属。
            sender_space: self.space_of(sender),
        };
        // §6.3: the send linearization event precedes cap moves and receiver wake.
        // Authorization, positions, IDs, queue and the full audit budget are checked above.
        self.audit_append(AuditEvent::MessageSent {
            message_id: message.id,
            sender,
            receiver,
        });
        if direct_delivery {
            for cap in capabilities[..capability_ids.len()].iter().copied() {
                let from = self.positions.find(cap).map(|position| position.location);
                self.positions
                    .move_to_task(cap, self.space_of(sender), self.space_of(receiver))
                    .map_err(|_| IpcError::CapabilityHolderMismatch)?;
                // §13.1：位置变化必须追加 `CapabilityMoved`（直投：`HeldBy(sender)` → `HeldBy(receiver)`）。
                if let Some(from) = from {
                    self.audit_append(AuditEvent::CapabilityMoved {
                        cap,
                        from,
                        to: CapabilityLocation::HeldByTask(self.space_of(receiver)),
                    });
                }
            }
            self.set_pending_task(receiver, message)
                .map_err(|_| IpcError::NoSuchTask)?;
            self.audit_append(AuditEvent::MessageReceived {
                message_id: message.id,
                receiver,
            });
        } else {
            for cap in capabilities[..capability_ids.len()].iter().copied() {
                let from = self.positions.find(cap).map(|position| position.location);
                self.positions
                    .move_to_message(cap, self.space_of(sender), message.id)
                    .map_err(|_| IpcError::CapabilityHolderMismatch)?;
                // §13.1：位置变化必须追加 `CapabilityMoved`（排队：`HeldBy(sender)` → `InMessage`）。
                if let Some(from) = from {
                    self.audit_append(AuditEvent::CapabilityMoved {
                        cap,
                        from,
                        to: CapabilityLocation::InMessage(message.id),
                    });
                }
            }
            self.ipc.send(message)?;
        }
        self.commit_gate_cap_loss(gate_loss);
        // 返回本次是否走直投；调用方必须以它（而非锁外的阻塞快照）决定唤醒/写回。
        Ok(direct_delivery)
    }

    pub fn receive_message(&mut self, receiver: u32) -> Result<IpcMessage, IpcError> {
        self.receive_message_mode(receiver, true)
    }

    /// DG-5-4b-1：非阻塞接收；空队列时不把任务置为 `BlockedRecv`。
    pub fn receive_message_nonblock(&mut self, receiver: u32) -> Result<IpcMessage, IpcError> {
        self.receive_message_mode(receiver, false)
    }

    fn receive_message_mode(
        &mut self,
        receiver: u32,
        block_on_empty: bool,
    ) -> Result<IpcMessage, IpcError> {
        if !self.tasks.is_live(receiver) {
            return Err(IpcError::NoSuchTask);
        }
        if let Some(message) = self.tasks.take_pending(receiver) {
            return Ok(message);
        }
        if !self.audit_can_append(1 + MAX_MESSAGE_CAPABILITIES) {
            return Err(IpcError::AuditFull);
        }
        // STAB-3：在出队前验证所有活动 token 的位置；失败不得丢掉消息。
        if let Some(message) = self.ipc.peek(receiver) {
            for cap in message.capabilities[..message.capability_count as usize]
                .iter()
                .copied()
            {
                if !self.retired_capability(cap)
                    && !self.positions.find(cap).is_some_and(|position| {
                        position.location == CapabilityLocation::InMessage(message.id)
                    })
                {
                    return Err(IpcError::InvalidCapability);
                }
            }
        }
        match self.ipc.receive(receiver) {
            Ok(message) => {
                for cap in message.capabilities[..message.capability_count as usize]
                    .iter()
                    .copied()
                {
                    let from = self.positions.find(cap).map(|position| position.location);
                    // 撤销后消息保留失效身份；接收只交付该身份，不重建位置。
                    if !self.retired_capability(cap) {
                        self.positions
                            .move_from_message(cap, message.id, self.space_of(receiver))
                            .expect("preflighted message position");
                    }
                    // §13.1：位置变化必须追加 `CapabilityMoved`（接收：`InMessage` → `HeldBy(receiver)`）。
                    if let Some(from) = from {
                        self.audit_append(AuditEvent::CapabilityMoved {
                            cap,
                            from,
                            to: CapabilityLocation::HeldByTask(self.space_of(receiver)),
                        });
                    }
                }
                self.audit_append(AuditEvent::MessageReceived {
                    message_id: message.id,
                    receiver,
                });
                let _ = self.wake_recv_task(receiver);
                Ok(message)
            }
            Err(IpcError::QueueEmpty) => {
                if !block_on_empty {
                    return Err(IpcError::QueueEmpty);
                }
                // STAB-2/N1：kill 的 `interrupt_for_upcall` 只在目标已
                // `BlockedRecv` 时唤醒；若信号在本任务进入阻塞前已 pending
                // （用户态被抢断后才发起 `recvfrom`），进入阻塞将再无唤醒源。
                // 在置阻塞前、持本状态锁查信号锁，与该路径「置 pending 后请求
                // 本锁」串行，不留睡眠窗口。
                if crate::signal::pending(receiver) != 0 {
                    return Err(IpcError::Interrupted);
                }
                let _ = self.block_recv_task(receiver);
                Err(IpcError::QueueEmpty)
            }
            Err(error) => Err(error),
        }
    }

    /// 一句柄是否指向某个 Task（`send_call`/`memseg_*` 的 root 派生用）。
    pub fn task_of_cap(&self, cap: Handle) -> Option<u32> {
        match self.target_of(cap) {
            Some(ObjectRef::Task(task_id)) => Some(task_id),
            _ => None,
        }
    }

    /// SPEC-112：一句柄是否指向一个**活的** `Segment` 对象（内核侧核验服务持有的持久化段）。
    pub fn segment_of_cap(&self, cap: Handle) -> Option<u32> {
        match self.target_of(cap) {
            Some(ObjectRef::Segment(id)) if self.segment_index(id).is_some() => Some(id),
            _ => None,
        }
    }

    /// SPEC-114：一句柄是否指向一个**活的** `Device` 对象（内核侧核验驱动持有的端口环）。
    pub fn device_of_cap(&self, cap: Handle) -> Option<u32> {
        match self.target_of(cap) {
            Some(ObjectRef::Device(id, _)) if self.devices.find(id).is_some() => Some(id),
            _ => None,
        }
    }
}

/// 单核无 PCID：只有当前 Task 的页表根可能在本核缓存了用户页翻译。
/// 非当前根在下一次 `sched::resume` 写 CR3 时自然失效。
fn needs_local_tlb_flush(target_root: u64, current_root: Option<u64>) -> bool {
    current_root == Some(target_root)
}

/// H1：在一个 `BOOTSTRAP_STATE` 临界区内合并跨核 TLB 确认/范围 shootdown。
///
/// 全局包装函数经 [`with_state_deferred`] 登记一个按 CPU 的合并域：方法内部的
/// `unmap_leaf_confirmed` / `tlb_shootdown_or_defer` 检测到当前 CPU 处于合并域时，
/// 只做叶清除并把确认区间、待释放表帧与 mutation guard 记入本 CPU 的 `PENDING`；
/// 包装函数在**仍持有 `BOOTSTRAP_STATE` 锁时**调用 `finish` 完成确认、释放表帧与
/// guard 释放（保持旧互斥前提：目标 CPU 若不在用户态，就在自旋该锁并由 spin hook
/// 服务 pending）。直接调用 `BootstrapState` 方法（宿主测试、单核探针）不进入
/// 合并域，保持原有逐叶即时确认路径。
///
/// 锁顺序：`BOOTSTRAP_STATE` → `PENDING[cpu]` → (`tlb SERIAL` / `sched` 延迟帧队列
/// / 页帧表)；guard 在首次清叶时懒取（同样在 `BOOTSTRAP_STATE` 内），确认完成前
/// 表帧不归还、段帧不回收；多根回退时在锁内确认前一根（有界退化）。
mod deferred_tlb {
    use crate::cpu::local::MAX_CPUS;
    use crate::vspace::VspaceError;
    use core::sync::atomic::{AtomicBool, Ordering};
    use prima_x86_64_ostd::sync::StaticCell;

    pub(super) const MAX_RANGES: usize = 32;
    pub(super) const MAX_FREED: usize = crate::frames::MAX_TABLE_FRAMES + 4;
    /// 与 `tlb::publish_wait` 的 `MAX_RANGE_PAGES` 一致：确认区间按此分块。
    const CONFIRM_CHUNK_PAGES: usize = 256;

    #[derive(Clone, Copy, Default)]
    struct Range {
        root: u64,
        base: u64,
        pages: usize,
    }

    #[derive(Clone, Copy)]
    struct Freed {
        frame: u64,
        cpu_deferred: bool,
    }

    struct Mutation {
        guard: crate::tlb::MutationGuard,
        root: u64,
        mask: u32,
        ranges: [Range; MAX_RANGES],
        range_count: usize,
        freed: [Freed; MAX_FREED],
        freed_count: usize,
    }

    struct Pending {
        ranges: [Range; MAX_RANGES],
        range_count: usize,
        mutation: Option<Mutation>,
    }

    impl Pending {
        const fn new() -> Self {
            Self {
                ranges: [Range {
                    root: 0,
                    base: 0,
                    pages: 0,
                }; MAX_RANGES],
                range_count: 0,
                mutation: None,
            }
        }
    }

    static ACTIVE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];
    static PENDING: [StaticCell<Pending>; MAX_CPUS] =
        [const { StaticCell::new(Pending::new()) }; MAX_CPUS];

    pub(super) fn is_active(cpu: usize) -> bool {
        cpu < MAX_CPUS && ACTIVE[cpu].load(Ordering::Acquire)
    }

    fn new_mutation(root: u64, cpu: usize) -> Mutation {
        let guard = crate::tlb::begin_mutation(root);
        let mask = crate::tlb::targets_range(root, 1, cpu);
        Mutation {
            guard,
            root,
            mask,
            ranges: [Range {
                root: 0,
                base: 0,
                pages: 0,
            }; MAX_RANGES],
            range_count: 0,
            freed: [Freed {
                frame: 0,
                cpu_deferred: false,
            }; MAX_FREED],
            freed_count: 0,
        }
    }

    fn confirm_ranges(m: &mut Mutation) {
        for index in 0..m.range_count {
            let range = m.ranges[index];
            let mut offset = 0usize;
            while offset < range.pages {
                let chunk = (range.pages - offset).min(CONFIRM_CHUNK_PAGES);
                let addr = range.base + (offset as u64) * crate::mem::FRAME_SIZE;
                m.guard.confirm_mask(m.mask, addr, chunk);
                offset += chunk;
            }
        }
        m.range_count = 0;
    }

    fn release_freed(m: &mut Mutation) {
        for entry in &m.freed[..m.freed_count] {
            if entry.cpu_deferred {
                let _ = crate::sched::defer_table_frame(entry.frame);
            } else {
                let _ = crate::frames::release_table_frame(entry.frame);
            }
        }
        m.freed_count = 0;
    }

    fn record_freed(m: &mut Mutation, frame: u64, cpu_deferred: bool) {
        if m.freed_count < MAX_FREED {
            m.freed[m.freed_count] = Freed {
                frame,
                cpu_deferred,
            };
            m.freed_count += 1;
        } else {
            // Buffer overflow is unreachable for a root within MAX_TABLE_FRAMES;
            // keep the frame safe (never released before its range confirms).
            let _ = crate::sched::defer_table_frame(frame);
        }
    }

    /// 记录一个已清叶的确认区间；相邻区间合并。满额时用已持有的 guard 立即
    /// 确认先前区间（有界退化到锁内等待，不丢失确认与释放顺序）。
    fn push_confirm(m: &mut Mutation, base: u64, pages: usize) {
        if pages == 0 {
            return;
        }
        if let Some(last) = m.ranges[..m.range_count].last_mut() {
            let end = last
                .base
                .saturating_add((last.pages as u64) * crate::mem::FRAME_SIZE);
            if last.root == m.root && end == base {
                last.pages = last.pages.saturating_add(pages);
                return;
            }
        }
        if m.range_count < MAX_RANGES {
            m.ranges[m.range_count] = Range {
                root: m.root,
                base,
                pages,
            };
            m.range_count += 1;
            return;
        }
        confirm_ranges(m);
        m.ranges[0] = Range {
            root: m.root,
            base,
            pages,
        };
        m.range_count = 1;
    }

    /// 立即完成当前 mutation（确认 → 释放表帧 → guard 释放）。仅用于多根
    /// 回退或方法内满额；调用时 `BOOTSTRAP_STATE` 锁仍被持有（有界降级）。
    fn flush_mutation(p: &mut Pending) {
        if let Some(mut m) = p.mutation.take() {
            confirm_ranges(&mut m);
            release_freed(&mut m);
            drop(m.guard);
        }
    }

    /// 进入延后域。mutation guard 不预取：确认仍在 `BOOTSTRAP_STATE` 锁内完成，
    /// 保持既有 bootstrap → SERIAL/TLB 锁顺序；guard 在首次清叶时懒取。
    pub(super) fn begin(cpu: usize) {
        if cpu >= MAX_CPUS {
            return;
        }
        ACTIVE[cpu].store(true, Ordering::Release);
        PENDING[cpu].with_mut(|p| {
            p.range_count = 0;
            p.mutation = None;
        });
    }

    /// 记录一个范围 shootdown；返回 true 表示已接管（由 `finish` 合并确认），
    /// false 表示调用方应立即走原路径（未激活或范围表满）。若当前持有同根
    /// mutation guard 则并入其确认区间，避免在同一 guard 下重入 `SERIAL` 死锁。
    pub(super) fn record_range(root: u64, base: u64, pages: usize) -> bool {
        let cpu = crate::cpu::local::current_index();
        if !is_active(cpu) {
            return false;
        }
        if root == 0 || pages == 0 {
            return true;
        }
        PENDING[cpu].with_mut(|p| {
            if let Some(m) = p.mutation.as_ref()
                && m.root == root
            {
                let m = p.mutation.as_mut().expect("checked mutation scope");
                push_confirm(m, base, pages);
                return true;
            }
            if p.mutation.is_some() {
                flush_mutation(p);
            }
            if p.range_count < MAX_RANGES {
                p.ranges[p.range_count] = Range { root, base, pages };
                p.range_count += 1;
                true
            } else {
                false
            }
        })
    }

    /// 延后版 `unmap_leaf_confirmed`：清叶并记录确认区间与待释放表帧。
    pub(super) fn unmap_leaf(
        root: u64,
        va: u64,
        map: impl Fn(u64) -> u64 + Copy,
        cpu_deferred: bool,
    ) -> Result<(), VspaceError> {
        let cpu = crate::cpu::local::current_index();
        if cpu >= MAX_CPUS {
            return Err(VspaceError::BadRoot);
        }
        PENDING[cpu].with_mut(|p| {
            match p.mutation.as_ref() {
                Some(m) if m.root == root => {}
                Some(_) => flush_mutation(p),
                None => {}
            }
            // 若同一个包装函数先登记了普通范围 shootdown 再开始清叶，先按原顺序
            // 完成这些范围（此时未持有 mutation guard/SERIAL），避免 finish 中
            // 持有 guard 再调用 shootdown_range 重入 SERIAL 自锁。
            if p.mutation.is_none() && p.range_count > 0 {
                for index in 0..p.range_count {
                    let range = p.ranges[index];
                    p.ranges[index] = Range {
                        root: 0,
                        base: 0,
                        pages: 0,
                    };
                    if range.root != 0 && range.pages != 0 {
                        crate::tlb::shootdown_range(range.root, range.base, range.pages);
                    }
                }
                p.range_count = 0;
            }
            if p.mutation.is_none() {
                // 首次清叶时取 guard（与原 unmap_leaf_confirmed 相同：在
                // BOOTSTRAP_STATE 锁内取得 SERIAL 并发布 MUTATION_ROOT）。
                p.mutation = Some(new_mutation(root, cpu));
            }
            let m = p.mutation.as_mut().expect("mutation scope");
            let mut freed = [0u64; 3];
            let mut count = 0usize;
            crate::vspace::unmap_4k(root, va, map, |frame| {
                if count < freed.len() {
                    freed[count] = frame;
                    count += 1;
                }
                Ok(())
            })?;
            for frame in &freed[..count] {
                record_freed(m, *frame, cpu_deferred);
            }
            push_confirm(m, va, 1);
            Ok(())
        })
    }

    /// 在仍持有 `BOOTSTRAP_STATE` 锁时调用：完成合并区间的确认与表帧释放。
    pub(super) fn finish(cpu: usize) {
        if cpu >= MAX_CPUS {
            return;
        }
        ACTIVE[cpu].store(false, Ordering::Release);
        PENDING[cpu].with_mut(|p| {
            for range in &p.ranges[..p.range_count] {
                if range.root != 0 && range.pages != 0 {
                    crate::tlb::shootdown_range(range.root, range.base, range.pages);
                }
            }
            p.range_count = 0;
            flush_mutation(p);
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        // These tests share the per-CPU pending slot of the host BSP.
        static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

        #[test]
        fn record_range_requires_active_scope_and_clears_on_finish() {
            let _guard = TEST_LOCK.lock().unwrap();
            let cpu = crate::cpu::local::current_index();
            assert!(!record_range(0x1000, 0x2000, 1));
            begin(cpu);
            assert!(is_active(cpu));
            assert!(record_range(0x1000, 0x2000, 1));
            assert!(record_range(0x1000, 0x3000, 2));
            assert!(record_range(0, 0x4000, 1), "null root is consumed");
            PENDING[cpu].with(|p| {
                assert_eq!(p.range_count, 2);
                assert!(p.mutation.is_none());
            });
            finish(cpu);
            assert!(!is_active(cpu));
            PENDING[cpu].with(|p| {
                assert_eq!(p.range_count, 0);
                assert!(p.mutation.is_none());
            });
            assert!(!record_range(0x1000, 0x2000, 1));
        }

        #[test]
        fn mutation_scope_coalesces_contiguous_confirms_and_records_freed() {
            let _guard = TEST_LOCK.lock().unwrap();
            let cpu = crate::cpu::local::current_index();
            begin(cpu);
            PENDING[cpu].with_mut(|p| {
                p.mutation = Some(new_mutation(0x4000, cpu));
                let m = p.mutation.as_mut().expect("lazy mutation scope");
                assert_eq!(m.root, 0x4000);
                assert_eq!(m.mask, 0);
                record_freed(m, 0x5000, false);
                record_freed(m, 0x6000, true);
                push_confirm(m, 0x7000, 1);
                push_confirm(m, 0x8000, 1);
                push_confirm(m, 0x9000, 3);
                push_confirm(m, 0xB000, 2);
                assert_eq!(m.range_count, 2);
                assert_eq!(m.ranges[0].base, 0x7000);
                assert_eq!(m.ranges[0].pages, 5);
                assert_eq!(m.ranges[1].base, 0xB000);
                assert_eq!(m.ranges[1].pages, 2);
                assert_eq!(m.freed_count, 2);
                assert!(!m.freed[0].cpu_deferred);
                assert!(m.freed[1].cpu_deferred);
                // Do not hand synthetic frames to the real allocator on finish.
                m.freed_count = 0;
            });
            finish(cpu);
            assert!(!is_active(cpu));
            PENDING[cpu].with(|p| assert!(p.mutation.is_none()));
        }

        #[test]
        fn confirm_range_overflow_flushes_earlier_ranges_and_keeps_the_last() {
            let _guard = TEST_LOCK.lock().unwrap();
            let cpu = crate::cpu::local::current_index();
            begin(cpu);
            PENDING[cpu].with_mut(|p| {
                p.mutation = Some(new_mutation(0x8000, cpu));
                let m = p.mutation.as_mut().expect("lazy mutation scope");
                for index in 0..MAX_RANGES {
                    push_confirm(m, 0x10000 + (index as u64) * 0x2000, 1);
                }
                assert_eq!(m.range_count, MAX_RANGES);
                // One more non-contiguous range overflows: earlier ranges are
                // confirmed with the already-held guard (mask 0 here) and the
                // new range becomes the sole pending entry.
                let overflow = 0x10000 + (MAX_RANGES as u64) * 0x2000;
                push_confirm(m, overflow, 1);
                assert_eq!(m.range_count, 1);
                assert_eq!(m.ranges[0].base, overflow);
                assert_eq!(m.ranges[0].pages, 1);
            });
            finish(cpu);
            PENDING[cpu].with(|p| assert!(p.mutation.is_none()));
        }

        #[test]
        fn record_range_for_other_root_flushes_the_active_mutation_scope() {
            let _guard = TEST_LOCK.lock().unwrap();
            let cpu = crate::cpu::local::current_index();
            begin(cpu);
            PENDING[cpu].with_mut(|p| {
                p.mutation = Some(new_mutation(0x4000, cpu));
                let m = p.mutation.as_mut().expect("lazy mutation scope");
                push_confirm(m, 0x7000, 1);
            });
            // A range shootdown for a different root cannot reuse the guard.
            assert!(record_range(0x9000, 0x2000, 1));
            PENDING[cpu].with(|p| {
                assert!(p.mutation.is_none());
                assert_eq!(p.range_count, 1);
                assert_eq!(p.ranges[0].root, 0x9000);
            });
            finish(cpu);
            assert!(!is_active(cpu));
            PENDING[cpu].with(|p| assert_eq!(p.range_count, 0));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FreedRelease {
    Immediate,
    CpuDeferred,
}

/// STAB-1c：清除 `va` 的叶，取得远程目标集，确认后才把变空的表帧交给
/// `release`（立即归还或延迟队列）。与 `memseg_unmap` 共享同一协议。
///
/// H1：在全局包装函数的延后域内（`with_state_deferred`）只清叶并登记，
/// 确认与表帧释放由包装函数在 `BOOTSTRAP_STATE` 锁外完成。
fn unmap_leaf_confirmed(
    root: u64,
    va: u64,
    map: impl Fn(u64) -> u64 + Copy,
    release: FreedRelease,
) -> Result<(), crate::vspace::VspaceError> {
    let cpu = crate::cpu::local::current_index();
    if deferred_tlb::is_active(cpu) {
        return deferred_tlb::unmap_leaf(root, va, map, release == FreedRelease::CpuDeferred);
    }
    // STAB-1e：guard 覆盖“计算目标集 → 清叶 → 确认”；期间激活该根的 CPU
    // 在 `activate_current` 等待，不会带着旧翻译继续运行。
    let guard = crate::tlb::begin_mutation(root);
    let targets = crate::tlb::targets_range(root, 1, cpu);
    let mut freed = [0u64; 3];
    let mut count = 0;
    crate::vspace::unmap_4k(root, va, map, |frame| {
        if count < freed.len() {
            freed[count] = frame;
            count += 1;
        }
        Ok(())
    })?;
    guard.confirm_mask(targets, va, 1);
    for frame in &freed[..count] {
        match release {
            FreedRelease::Immediate => {
                let _ = crate::frames::release_table_frame(*frame);
            }
            FreedRelease::CpuDeferred => {
                let _ = crate::sched::defer_table_frame(*frame);
            }
        }
    }
    drop(guard);
    Ok(())
}

/// 范围 shootdown：延后域内登记到本 CPU 的 pending，锁外再确认；否则立即确认。
fn tlb_shootdown_or_defer(root: u64, base: u64, pages: usize) {
    if deferred_tlb::record_range(root, base, pages) {
        return;
    }
    crate::tlb::shootdown_range(root, base, pages);
}

impl BootstrapState {
    /// S2-D4：Segment 的第 `index` 帧（`task_create` 装代码页时用）。
    fn segment_frame(&self, id: u32, index: usize) -> Option<u64> {
        let slot = self.segment_index(id)?;
        SEGMENT_POOL
            .project_index(&self.segments, slot as u32, |s| s.frames.frame_at(index))
            .flatten()
    }

    /// P3：Segment 表的第 `index` 槽副本（内容在 [`SEGMENT_POOL`]）。
    fn segment_at(&self, index: usize) -> Option<SegmentObject> {
        if index >= MAX_SEGMENT_OBJECTS {
            return None;
        }
        SEGMENT_POOL.get_index(&self.segments, index as u32)
    }

    /// 按槽号借用投影，不把完整 `SegmentObject`（约 1.2 KiB）复制到内核栈。
    fn segment_at_property<R>(
        &self,
        index: usize,
        project: impl FnOnce(&SegmentObject) -> R,
    ) -> Option<R> {
        if index >= MAX_SEGMENT_OBJECTS {
            return None;
        }
        SEGMENT_POOL.project_index(&self.segments, index as u32, project)
    }

    /// P3：写 Segment 表的第 `index` 槽：存活槽替换值（保持身份/存储位置）；空闲/未用
    /// 槽按分页对象池激活（代次递增、按需启用页）；`None` 释放对象存储并归还空页
    /// （身份表保留代次，旧句柄不命中）。返回是否成功。
    fn set_segment_at(&mut self, index: usize, value: Option<SegmentObject>) -> bool {
        if index >= MAX_SEGMENT_OBJECTS {
            return false;
        }
        let index = index as u32;
        match value.as_ref() {
            Some(segment) => {
                self.segment_id_watermark = self.segment_id_watermark.max(segment.id);
                if SEGMENT_POOL.update_index_ref(&self.segments, index, segment) {
                    return true;
                }
                SEGMENT_POOL
                    .activate_at_ref(&self.segments, index, segment)
                    .is_ok()
            }
            None => SEGMENT_POOL.release_index(&self.segments, index).is_ok(),
        }
    }

    /// P3：该槽是否可写入新对象（存活槽替换或可激活空闲槽）。
    fn segment_slot_writable(&self, index: usize) -> bool {
        if index >= MAX_SEGMENT_OBJECTS {
            return false;
        }
        let index = index as u32;
        SEGMENT_POOL.can_activate(&self.segments, index)
            || SEGMENT_POOL.project_index(&self.segments, index, |s| !s.active) == Some(true)
    }

    fn segment(&self, id: u32) -> Option<SegmentObject> {
        self.segment_at(self.segment_index(id)?)
    }

    fn segment_property<R>(&self, id: u32, project: impl FnOnce(&SegmentObject) -> R) -> Option<R> {
        SEGMENT_POOL.project_index(&self.segments, self.segment_index(id)? as u32, project)
    }

    fn segment_index(&self, id: u32) -> Option<usize> {
        (0..MAX_SEGMENT_OBJECTS).find(|&index| {
            SEGMENT_POOL.project_index(&self.segments, index as u32, |s| s.id == id && s.active)
                == Some(true)
        })
    }

    fn segment_slot_free(&self, id: u32) -> bool {
        !(0..MAX_SEGMENT_OBJECTS).any(|index| {
            SEGMENT_POOL.project_index(&self.segments, index as u32, |s| s.id == id) == Some(true)
        })
    }

    fn reusable_segment_index(&self) -> Option<usize> {
        (0..self.segment_count.min(MAX_SEGMENT_OBJECTS))
            .find(|&i| {
                SEGMENT_POOL.slot_free(&self.segments, i as u32)
                    || SEGMENT_POOL.project_index(&self.segments, i as u32, |s| !s.active)
                        == Some(true)
            })
            .or_else(|| {
                (self.segment_count < MAX_SEGMENT_OBJECTS
                    && (SEGMENT_POOL.slot_free(&self.segments, self.segment_count as u32)
                        || SEGMENT_POOL.can_activate(&self.segments, self.segment_count as u32)))
                .then_some(self.segment_count)
            })
    }

    /// Reuse storage slots, never object identities. IDs advance from a
    /// monotonic watermark so releasing slot storage never revives an old ID.
    fn alloc_segment_slot(&mut self) -> Option<u32> {
        self.reusable_segment_index()?;
        let base = self.segment_id_watermark.max(USER_SEGMENT_ID_FIRST - 1);
        base.checked_add(1)
    }

    /// 取帧 → 逐帧清零 → 建 `SegmentObject` → 铸根 Capability。
    ///
    /// 用户路径（`memseg_create`）与平台 bring-up 路径（`platform_create_segment`）的公共内核。
    /// `cap_slot = Some` 表示在预留槽位铸**内核持有**的根 Capability；`None` 表示按最低空闲槽
    /// 铸给 `creator`。失败保持原子：已取帧全部归还、归属标签关闭。
    #[allow(clippy::too_many_arguments)]
    fn create_segment_object(
        &mut self,
        id: u32,
        creator: u32,
        page_count: usize,
        allowed_access: Rights,
        phys_offset: u64,
        cap_at: Option<(CapabilityLocation, u32)>,
    ) -> Result<(Handle, SegmentFrames), MemsegError> {
        let external_slots = if page_count <= MAX_SEGMENT_FRAMES {
            None
        } else if page_count <= MAX_BOOT_SERVICE_FRAMES
            && id == USER_SEGMENT_ID_FIRST
            && creator == KERNEL_ACTOR
            && cap_at
                == Some((
                    CapabilityLocation::HeldByTask(INIT_TASK_ID),
                    SERVICE_IMAGE_CAP_SLOT,
                ))
        {
            Some(ExternalSlots::Run(0))
        } else if creator == KERNEL_ACTOR
            && matches!(cap_at, Some((CapabilityLocation::HeldByKernel, _)))
        {
            Some(
                self.exec_frame_slots(page_count)
                    .ok_or(MemsegError::CapacityExceeded)?,
            )
        } else {
            return Err(MemsegError::CapacityExceeded);
        };
        if !self.segment_slot_free(id) {
            return Err(MemsegError::CapacityExceeded);
        }
        let index = self
            .reusable_segment_index()
            .ok_or(MemsegError::CapacityExceeded)?;
        // P3：槽/页激活余量在取帧与审计之前预检；失败保持原子。
        if !self.segment_slot_writable(index) {
            return Err(MemsegError::CapacityExceeded);
        }
        if !self.audit_can_append(1) {
            return Err(MemsegError::AuditFull);
        }
        // STAB-4f：物理帧归属在创建时快照。用户可见 Segment 计入创建者域，
        // 内核创建路径归内核域并豁免每域上限；准入在任何帧分配/状态修改前。
        let owner_space = self.task_domain(creator);
        if !self.segment_frame_headroom(owner_space, page_count) {
            return Err(MemsegError::CapacityExceeded);
        }
        if crate::frames::open_segment(id, crate::frames::Pool::Cpu).is_err() {
            return Err(MemsegError::NoMemory);
        }
        let mut segment_frames = if let Some(slots) = external_slots {
            SegmentFrames::External {
                slice: self.external_frames,
                slots,
                count: 0,
            }
        } else {
            SegmentFrames::Vector {
                frames: [0; MAX_SEGMENT_FRAMES],
                count: 0,
            }
        };
        let mut count = 0;
        while count < page_count {
            let frame = match crate::frames::allocate_for_segment(id) {
                Ok(frame) => frame,
                Err(_) => {
                    crate::frames::release_segment_frames(id)
                        .expect("fresh Segment allocation rollback");
                    segment_frames.clear_external();
                    return Err(MemsegError::NoMemory);
                }
            };
            // S2-X3：帧在首次可见前清零（归还帧残留的旧字节不得泄漏）。
            crate::mem::zero_frame(frame, phys_offset);
            match &mut segment_frames {
                SegmentFrames::Vector {
                    frames,
                    count: length,
                } => {
                    frames[count] = frame;
                    *length += 1;
                }
                SegmentFrames::External {
                    slice,
                    slots,
                    count: length,
                } => {
                    EXTERNAL_FRAME_ARENA.set(*slice, slots.index(count), Some(frame));
                    *length += 1;
                }
                SegmentFrames::Image { .. } => unreachable!(),
            }
            count += 1;
        }
        let root_rights = SEGMENT_ROOT_RIGHTS
            .intersection(allowed_access)
            .union(Rights::from_rights(&[Right::Derive, Right::SegDestroy]));
        let minted = match cap_at {
            Some((location, slot)) => {
                self.mint_root_capability_at(location, slot, root_rights, ObjectRef::Segment(id))
            }
            None => self.mint_root_capability(creator, root_rights, ObjectRef::Segment(id)),
        };
        let handle = match minted {
            Ok(handle) => handle,
            Err(_) => {
                crate::frames::release_segment_frames(id)
                    .expect("fresh Segment capability rollback");
                segment_frames.clear_external();
                return Err(MemsegError::CapacityExceeded);
            }
        };
        let stored = self.set_segment_at(
            index,
            Some(SegmentObject {
                id,
                generation: INITIAL_CAP_GENERATION,
                creator,
                owner_space,
                pool: crate::frames::Pool::Cpu,
                frames: segment_frames,
                allowed_access,
                active: true,
            }),
        );
        assert!(stored, "segment slot precheck guaranteed activation");
        self.segment_count = self.segment_count.max(index + 1);
        self.clear_segment_slot_marks(index);
        self.audit_append(AuditEvent::ObjectCreated {
            object_id: id,
            kind: ObjectKind::Segment,
        });
        Ok((handle, segment_frames))
    }

    /// §7.1 `memseg_create`：用户可调——校验（含空/越界权限、目标访问集）后取槽并建对象。
    pub fn memseg_create(
        &mut self,
        caller: u32,
        page_count: usize,
        allowed_access: Rights,
        phys_offset: u64,
    ) -> Result<Handle, MemsegError> {
        if page_count == 0 {
            return Err(MemsegError::ZeroSize);
        }
        if page_count > MAX_SEGMENT_FRAMES {
            return Err(MemsegError::CapacityExceeded);
        }
        if allowed_access.is_empty() || !allowed_access.well_typed(ObjectKind::Segment) {
            return Err(MemsegError::InvalidAccess);
        }
        if allowed_access
            .intersection(SEGMENT_ACCESS_RIGHTS)
            .is_empty()
        {
            return Err(MemsegError::InvalidAccess);
        }
        if !crate::frames::free_frames().is_ok_and(|free| free >= page_count) {
            return Err(MemsegError::NoMemory);
        }
        if !self.audit_can_append(2) {
            return Err(MemsegError::AuditFull);
        }
        let slot = self
            .alloc_segment_slot()
            .ok_or(MemsegError::CapacityExceeded)?;
        self.create_segment_object(slot, caller, page_count, allowed_access, phys_offset, None)
            .map(|(handle, _)| handle)
    }

    /// 切片 R：把一个平台 bring-up 区域建为真实 Segment 对象并铸内核持有的根 Capability。
    ///
    /// 与 `memseg_create` 的差别：id 固定为 `frames::SEG_*`（2..14）、允许**空** `allowed_access`
    /// （VSPACE/COW 是内核私有页，不授予任何 SegMap 权限）、根 cap 铸在预留槽位。
    pub fn platform_create_segment(
        &mut self,
        id: u32,
        page_count: usize,
        allowed_access: Rights,
        phys_offset: u64,
    ) -> Result<(Handle, SegmentFrames), MemsegError> {
        if !(PLATFORM_SEGMENT_ID_FIRST..=PLATFORM_SEGMENT_ID_LAST).contains(&id) {
            return Err(MemsegError::CapacityExceeded);
        }
        if page_count == 0 {
            return Err(MemsegError::ZeroSize);
        }
        if page_count > MAX_SEGMENT_FRAMES {
            return Err(MemsegError::CapacityExceeded);
        }
        if !allowed_access.is_empty()
            && (!allowed_access.well_typed(ObjectKind::Segment)
                || !allowed_access.subset_of(SEGMENT_ACCESS_RIGHTS))
        {
            return Err(MemsegError::InvalidAccess);
        }
        if !crate::frames::free_frames().is_ok_and(|free| free >= page_count) {
            return Err(MemsegError::NoMemory);
        }
        self.create_segment_object(
            id,
            KERNEL_ACTOR,
            page_count,
            allowed_access,
            phys_offset,
            Some((
                CapabilityLocation::HeldByKernel,
                platform_segment_cap_slot(id),
            )),
        )
    }

    /// 平台 Segment 的第 `index` 帧（用于内核直映射与内容初始化）。
    pub fn platform_segment_frame(&self, id: u32, index: usize) -> Result<u64, MemsegError> {
        self.segment_frame(id, index).ok_or(MemsegError::TargetDead)
    }

    /// 为一个**内核私有**平台 Segment 追加一帧（COW 段的 fault-time 私有页）。
    ///
    /// 帧仍经唯一取帧入口 `frames::allocate_for_segment(id)` 取得，故 W6 归属与守恒不变；
    /// 追加失败时释放刚取的帧，不留无归属帧。
    pub fn platform_append_frame(&mut self, id: u32) -> Result<u64, MemsegError> {
        let index = self.segment_index(id).ok_or(MemsegError::TargetDead)?;
        let can_grow = self
            .segment_at_property(index, |segment| {
                matches!(segment.frames, SegmentFrames::Vector { .. })
                    && segment.frame_count() < MAX_SEGMENT_FRAMES
            })
            .ok_or(MemsegError::TargetDead)?;
        if !can_grow {
            return Err(MemsegError::CapacityExceeded);
        }
        let frame = crate::frames::allocate_for_segment(id).map_err(|_| MemsegError::NoMemory)?;
        let stored =
            SEGMENT_POOL.with_index_mut(&self.segments, index as u32, |segment| match &mut segment
                .frames
            {
                SegmentFrames::Vector { frames, count } => {
                    frames[*count] = frame;
                    *count += 1;
                    true
                }
                SegmentFrames::Image { .. } | SegmentFrames::External { .. } => false,
            });
        if stored != Some(true) {
            let _ = crate::frames::release_frame(id, frame);
            return Err(MemsegError::CapacityExceeded);
        }
        Ok(frame)
    }

    /// 切片 R：为 task 1 / task 2 铸平台 Task Capability（内核持有，含 `TaskManageVSpace`）。
    ///
    /// 必须在 `platform_init`（已 `create_task(2)`）之后调用，否则 task 2 目标不存活。
    pub fn platform_prepare_task_caps(&mut self) -> Result<(), MemsegError> {
        for (slot, task_id) in [
            (PLATFORM_TASK_CAP_SLOT_BASE, INIT_TASK_ID),
            (PLATFORM_TASK_CAP_SLOT_BASE + 1, 2),
        ] {
            self.mint_root_capability_at(
                CapabilityLocation::HeldByKernel,
                slot,
                PLATFORM_TASK_RIGHTS,
                ObjectRef::Task(task_id),
            )
            .map_err(|_| MemsegError::CapacityExceeded)?;
        }
        Ok(())
    }

    /// SPEC-066：把 11 条用户可见平台段根 Capability 与 2 条平台 Task Capability 按属主
    /// 移交给 task 1 / task 2，使用户可自持使用（`authorize` 要求 `holder_of(cap) == caller`）。
    ///
    /// 迁移复用既有 [`Self::move_capability`]（同槽同 generation，句柄不变），审计记
    /// `from = HeldByKernel`。`SEG_VSPACE`/`SEG_COW` 保留内核持有，理由见
    /// [`PLATFORM_SEGMENT_OWNERS`]。
    ///
    /// 必须在 bring-up 的全部 `map_region` 之后调用——那些映射以 `KERNEL_ACTOR` 为 caller，
    /// 移交后内核不再持有这些 cap，无法再代用户映射。
    pub fn handover_platform_caps(&mut self) -> Result<(), CapabilityPositionError> {
        for (id, owner) in PLATFORM_SEGMENT_OWNERS {
            self.move_capability(platform_segment_cap_handle(id), KERNEL_ACTOR, owner)?;
        }
        for (slot, owner) in [
            (PLATFORM_TASK_CAP_SLOT_BASE, INIT_TASK_ID),
            (PLATFORM_TASK_CAP_SLOT_BASE + 1, 2),
        ] {
            self.move_capability(
                cap_handle(slot, INITIAL_CAP_GENERATION),
                KERNEL_ACTOR,
                owner,
            )?;
        }
        Ok(())
    }

    /// 切片 S：播种用户 IPC 见证所需的两条 Capability。
    ///
    /// 均**新增铸造**（不动内核持有的平台 cap，故 `platform_segments_record().task_caps` 仍为 2）：
    /// task 1 得 `Task(2)`+`TaskSend`（发给 task 2 的授权凭证），task 2 得 `Task(2)`+`TaskManageVSpace`
    /// （把自己收到的共享段映射进自己的根）。**不给任何任务对他方地址空间或消息通道的权限。**
    pub fn prepare_user_ipc_caps(&mut self) -> Result<(), MemsegError> {
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            USER_IPC_CAP_SLOT_BASE,
            TASK2_SEND_RIGHTS,
            ObjectRef::Task(2),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(2),
            USER_IPC_CAP_SLOT_BASE + 1,
            TASK2_SELF_RIGHTS,
            ObjectRef::Task(2),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        Ok(())
    }

    /// S2-D4：建新 Task 的代码 Segment（用户区第一个 id）并铸两条 bring-up Capability。
    ///
    /// 返回代码段帧向量，供内核装载独立用户 ELF。代码段用**用户区 id**而非平台区间，
    /// 故 `PLATFORM_SEGMENT_ID_LAST`/`PLATFORM_SEGMENT_COUNT` 与平台 cap 槽 32..44 不变。
    ///
    /// 必须在 `platform_prepare_task_caps` 之后调用（两条 cap 的目标 Task(1) 已存活），且在
    /// 既有 bring-up 取帧序列**之后**调用（避免平移切片 E/F/G/O 的物理帧序列）。
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_task_create_caps(
        &mut self,
        image_pages: usize,
        phys_offset: u64,
    ) -> Result<TaskCreateImages, MemsegError> {
        if image_pages == 0 || image_pages > MAX_BOOT_SERVICE_FRAMES {
            return Err(MemsegError::OutOfBounds);
        }
        // SPEC-109：**单一服务映像段**——6 个独立 ELF 页对齐打包 + 段尾目录页。
        let (_, image) = self.create_segment_object(
            USER_SEGMENT_ID_FIRST,
            KERNEL_ACTOR,
            image_pages,
            TASK_CREATE_CODE_ACCESS,
            phys_offset,
            Some((
                CapabilityLocation::HeldByTask(INIT_TASK_ID),
                SERVICE_IMAGE_CAP_SLOT,
            )),
        )?;
        // 同段第二条根 cap：作 `prima-servicemgr` 的 `initial_cap1`，创建该任务时**移动**过去。
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            SERVICE_IMAGE_MGR_CAP_SLOT,
            SERVICE_IMAGE_MGR_RIGHTS,
            ObjectRef::Segment(USER_SEGMENT_ID_FIRST),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        // 服务管理器独立栈段：入口帧已超过 20 KiB（7-C 配额表增大后），
        // 另需 create_service 等调用栈；8 页（32 KiB）会在启动期溢出，扩为 16 页（64 KiB）。
        let stack3_id = self
            .alloc_segment_slot()
            .ok_or(MemsegError::CapacityExceeded)?;
        let stack3_access = Rights::from_rights(&[Right::SegMapR, Right::SegMapW]);
        self.create_segment_object(
            stack3_id,
            KERNEL_ACTOR,
            16,
            stack3_access,
            phys_offset,
            Some((
                CapabilityLocation::HeldByTask(INIT_TASK_ID),
                SERVICE3_STACK_CAP_SLOT,
            )),
        )?;
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            TASK_CREATE_SEND_CAP_SLOT,
            Rights::from_rights(&[Right::TaskSend]),
            ObjectRef::Task(INIT_TASK_ID),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        // 切片 V：task 4 的回发凭据（task 3 的那条已随其销毁撤销，不能复用同一槽）。
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            TASK4_SEND_CAP_SLOT,
            Rights::from_rights(&[Right::TaskSend]),
            ObjectRef::Task(INIT_TASK_ID),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        // SPEC-087：存活客户端的回发凭据（task 3/4 的已随其销毁撤销）。
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            CLIENT_SEND_CAP_SLOT,
            Rights::from_rights(&[Right::TaskSend]),
            ObjectRef::Task(INIT_TASK_ID),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        // SPEC-088：Rust 服务端点的回发凭据（服务与客户端是两个任务，各需一条）。
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            SERVICE_SEND_CAP_SLOT,
            Rights::from_rights(&[Right::TaskSend]),
            ObjectRef::Task(INIT_TASK_ID),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        // SPEC-092：第二个独立服务端点的回发凭据（每个服务任务各持一条，凭据随任务销毁撤销）。
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            SERVICE2_SEND_CAP_SLOT,
            Rights::from_rights(&[Right::TaskSend]),
            ObjectRef::Task(INIT_TASK_ID),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        // SPEC-103：ring3 服务管理器的回发凭据（目标 `Task(1)` + `TaskSend`）。
        self.mint_root_capability_at(
            CapabilityLocation::HeldByTask(INIT_TASK_ID),
            SERVICEMGR_SEND_CAP_SLOT,
            Rights::from_rights(&[Right::TaskSend]),
            ObjectRef::Task(INIT_TASK_ID),
        )
        .map_err(|_| MemsegError::CapacityExceeded)?;
        // DG-5-4b-1：监督者启动接线所需的 `init` 侧能力（feature 构建才铸造）：
        // 回发凭据 + 独立栈段。管理器创建、组销毁与死亡预算仍由监督者用户态持有；
        // 内核只提供通用 Task/等待/组机制。监督者代码/入口来自服务映像段的条目
        // （initgen/image 侧由 lead 落地）。
        #[cfg(feature = "service-supervisor")]
        {
            let stack_id = self
                .alloc_segment_slot()
                .ok_or(MemsegError::CapacityExceeded)?;
            self.create_segment_object(
                stack_id,
                KERNEL_ACTOR,
                SUPERVISOR_STACK_PAGES,
                Rights::from_rights(&[Right::SegMapR, Right::SegMapW]),
                phys_offset,
                Some((
                    CapabilityLocation::HeldByTask(INIT_TASK_ID),
                    SUPERVISOR_STACK_CAP_SLOT,
                )),
            )?;
            self.mint_root_capability_at(
                CapabilityLocation::HeldByTask(INIT_TASK_ID),
                SUPERVISOR_SEND_CAP_SLOT,
                Rights::from_rights(&[Right::TaskSend]),
                ObjectRef::Task(INIT_TASK_ID),
            )
            .map_err(|_| MemsegError::CapacityExceeded)?;
        }
        Ok(TaskCreateImages { image })
    }

    /// 一条平台根 Capability 的属主：满足全部结构性条件时返回其 holder id。
    ///
    /// SPEC-066：位置可以是内核持有，也可以是**存活**用户 Task 持有——平台段 cap 已按属主
    /// 移交，`HeldByKernel` 不再是唯一合法位置。
    fn platform_cap_holder(&self, handle: Handle, target: ObjectRef) -> Option<u32> {
        if self.slots.check(handle) != SlotState::Live || self.target_of(handle) != Some(target) {
            return None;
        }
        if !self
            .rights_of(handle)
            .is_some_and(|rights| !rights.is_empty() && rights.well_typed(target.kind()))
        {
            return None;
        }
        match self
            .positions
            .find(handle)
            .map(|position| position.location)
        {
            Some(CapabilityLocation::HeldByKernel) => Some(KERNEL_ACTOR),
            Some(CapabilityLocation::HeldByTask(task_id)) if self.tasks.is_live(task_id) => {
                Some(task_id)
            }
            _ => None,
        }
    }

    /// 切片 R：组装平台段对象化的阶段末见证（按需计算）。
    pub fn platform_segments_record(&self) -> PlatformSegmentsRecord {
        let platform_range = PLATFORM_SEGMENT_ID_FIRST..=PLATFORM_SEGMENT_ID_LAST;
        let mut record = PlatformSegmentsRecord {
            segments: 0,
            first_id: PLATFORM_SEGMENT_ID_FIRST,
            last_id: PLATFORM_SEGMENT_ID_LAST,
            roots: 0,
            user_roots: 0,
            kernel_roots: 0,
            holders: [KERNEL_ACTOR; PLATFORM_SEGMENT_COUNT],
            task_caps: 0,
            task_holders: [KERNEL_ACTOR; PLATFORM_TASK_CAP_COUNT],
            mapped: 0,
            direct: 0,
            vspace: 0,
            unified: true,
            cap_handles: [Handle::ZERO; PLATFORM_SEGMENT_COUNT],
            task_cap_handles: [Handle::ZERO; PLATFORM_TASK_CAP_COUNT],
            frame_counts: [0; PLATFORM_SEGMENT_COUNT],
            direct_ids: [crate::frames::SEG_VSPACE, crate::frames::SEG_COW],
        };
        for id in platform_range.clone() {
            let index = (id - PLATFORM_SEGMENT_ID_FIRST) as usize;
            let handle = platform_segment_cap_handle(id);
            record.cap_handles[index] = handle;
            // `holders` 只在通过校验的槽上有效；`roots == PLATFORM_SEGMENT_COUNT` 即全部有效。
            if let Some(holder) = self.platform_cap_holder(handle, ObjectRef::Segment(id)) {
                record.roots += 1;
                record.holders[index] = holder;
                if holder == KERNEL_ACTOR {
                    record.kernel_roots += 1;
                } else {
                    record.user_roots += 1;
                }
            }
            let Some(segment) = self.segment(id) else {
                continue;
            };
            record.segments += 1;
            record.frame_counts[index] = segment.frame_count() as u32;
            // 帧归属标签必须与 Segment id 恒等（迁移前是独立的 100+id 命名空间）。
            for frame_index in 0..segment.frame_count() {
                let owned = segment.frames.frame_at(frame_index).is_some_and(|frame| {
                    crate::frames::owner_of(frame)
                        .is_ok_and(|owner| owner == crate::frames::FrameOwner::Segment(id))
                });
                if !owned {
                    record.unified = false;
                }
            }
        }
        let mut vspace_hits = 0u32;
        self.vspace.for_each_entry(|entry| {
            if platform_range.contains(&entry.seg_id) {
                vspace_hits += 1;
            }
        });
        record.vspace = vspace_hits;
        for id in platform_range {
            // 只统计真实存在的对象，与 `segments` 的口径一致。
            if self.segment_index(id).is_none() {
                continue;
            }
            if platform_segment_is_direct(id) {
                record.direct += 1;
            } else if self.vspace.references_segment(id) {
                record.mapped += 1;
            }
        }
        for (offset, task_id) in [(0u32, INIT_TASK_ID), (1, 2)] {
            let handle = cap_handle(PLATFORM_TASK_CAP_SLOT_BASE + offset, INITIAL_CAP_GENERATION);
            record.task_cap_handles[offset as usize] = handle;
            if let Some(holder) = self.platform_cap_holder(handle, ObjectRef::Task(task_id)) {
                record.task_caps += 1;
                record.task_holders[offset as usize] = holder;
            }
        }
        record
    }

    fn vspace_owner(&self, task: u32) -> u32 {
        self.process_of(task)
            .and_then(|p| self.process_leader(p))
            .unwrap_or(task)
    }
    fn is_space_entry_page(&self, owner: u32, va: u64) -> bool {
        self.tasks.entries.iter().flatten().any(|task| {
            self.tasks.is_live(task.id)
                && self.vspace_owner(task.id) == owner
                && task.entry != 0
                && va == task.entry & !4095
        })
    }
    fn user_vspace_end(base: u64, pages: usize) -> Result<u64, MemsegError> {
        let span = (pages as u64)
            .checked_mul(4096)
            .ok_or(MemsegError::OutOfBounds)?;
        let end = base.checked_add(span).ok_or(MemsegError::OutOfBounds)?;
        if base & 4095 != 0 || end > (1 << 47) {
            return Err(MemsegError::OutOfBounds);
        }
        Ok(end)
    }

    /// §7.2 `memseg_map`：把 Segment 的页真实映射进目标 Task 的 vspace。
    #[allow(clippy::too_many_arguments)]
    pub fn memseg_map(
        &mut self,
        caller: u32,
        seg_cap: Handle,
        task_cap: Handle,
        seg_offset: u64,
        target_base: u64,
        page_count: usize,
        access: Rights,
        root_phys: u64,
        phys_offset: u64,
    ) -> Result<(), MemsegError> {
        if page_count == 0 {
            return Err(MemsegError::ZeroSize);
        }
        if access.is_empty() || !access.well_typed(ObjectKind::Segment) {
            return Err(MemsegError::InvalidAccess);
        }
        let seg_id = match self.authorize(caller, seg_cap, Right::Derive) {
            Ok(_) => match self.target_of(seg_cap) {
                Some(ObjectRef::Segment(id)) => id,
                _ => return Err(MemsegError::NoSuchCapability),
            },
            Err(error) => return Err(map_auth_error(error)),
        };
        let (frame_count, segment_allowed) = self
            .segment_property(seg_id, |segment| {
                (segment.frame_count(), segment.allowed_access)
            })
            .ok_or(MemsegError::TargetDead)?;
        if !access.subset_of(segment_allowed) {
            return Err(MemsegError::RightsExceeded);
        }
        // 每项请求访问都需要对应的 SegMap 授权。
        for right in [Right::SegMapR, Right::SegMapW, Right::SegMapX] {
            if access.contains(right) && !self.rights_of(seg_cap).is_some_and(|r| r.contains(right))
            {
                return Err(MemsegError::MissingMapRight);
            }
        }
        let task_id = match self.authorize(caller, task_cap, Right::TaskManageVSpace) {
            Ok(_) => match self.target_of(task_cap) {
                Some(ObjectRef::Task(id)) => id,
                _ => return Err(MemsegError::NoSuchCapability),
            },
            Err(error) => return Err(map_auth_error(error)),
        };
        let task_id = self.vspace_owner(task_id);
        if !self.gate_vm_mutation_permitted(caller, task_id)
            || self.has_prepared_child(task_id)
            || (self.tasks.status_of(task_id) == Some(TaskStatus::Prepared)
                && !self.task_launch_held(task_id))
        {
            return Err(MemsegError::StillMapped);
        }
        let _ = Self::user_vspace_end(target_base, page_count)?;
        let end = seg_offset
            .checked_add(page_count as u64)
            .ok_or(MemsegError::OutOfBounds)?;
        if end > frame_count as u64 {
            return Err(MemsegError::OutOfBounds);
        }
        if !target_base.is_multiple_of(crate::mem::FRAME_SIZE) {
            return Err(MemsegError::OutOfBounds);
        }
        // STAB-4d：域映射页配额在改叶/分配表帧之前检查。
        if !self.mapped_page_headroom(self.task_domain(task_id), page_count) {
            return Err(MemsegError::CapacityExceeded);
        }
        // 重叠：逻辑视图与目标根的真实 PTE 都要为空（W7）。
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        for index in 0..page_count {
            let va = target_base + (index as u64) * crate::mem::FRAME_SIZE;
            let pml4 = prima_x86_64_ostd::mm::read_u64_at(
                map(root_phys),
                crate::vspace::indices(va)[0] as u64,
            );
            if pml4 & crate::vspace::PT_PRESENT != 0 && pml4 & crate::vspace::PT_USER == 0 {
                return Err(MemsegError::Overlap);
            }
            if self.vspace.find(task_id, va).is_some() {
                return Err(MemsegError::Overlap);
            }
            if crate::vspace::leaf_phys_or_none(root_phys, va, map).is_some() {
                return Err(MemsegError::Overlap);
            }
        }
        if self.vspace.count() + page_count > MAX_VSPACE_ENTRIES {
            return Err(MemsegError::CapacityExceeded);
        }
        let needed = crate::vspace::missing_range_tables(root_phys, target_base, page_count, map)
            .map_err(|_| MemsegError::OutOfBounds)?;
        if needed > crate::frames::MAX_TABLE_FRAMES {
            return Err(MemsegError::NoMemory);
        }
        let mut tables = [0u64; crate::frames::MAX_TABLE_FRAMES];
        for index in 0..needed {
            match crate::frames::allocate_table_frame_for(root_phys) {
                Ok(frame) => tables[index] = frame,
                Err(_) => {
                    for frame in &tables[..index] {
                        let _ = crate::frames::release_table_frame(*frame);
                    }
                    return Err(MemsegError::NoMemory);
                }
            }
        }
        let mut used = 0;
        let flush_local = needs_local_tlb_flush(root_phys, crate::sched::current_root());
        let writable = access.contains(Right::SegMapW);
        for index in 0..page_count {
            let va = target_base + (index as u64) * crate::mem::FRAME_SIZE;
            let frame = self
                .segment_frame(seg_id, seg_offset as usize + index)
                .ok_or(MemsegError::OutOfBounds)?;
            crate::vspace::map_4k(
                root_phys,
                va,
                map,
                || {
                    let frame = tables.get(used).copied().filter(|frame| *frame != 0)?;
                    used += 1;
                    Some(frame)
                },
                frame,
                writable,
                true,
                |_| {},
            )
            .expect("complete map table reservation");
            crate::vspace::set_executable(root_phys, va, access.contains(Right::SegMapX), map)
                .expect("mapped leaf execution permission");
            if flush_local {
                prima_x86_64_ostd::arch::invlpg(va);
            }
            self.vspace.insert(VspaceEntry {
                task_id: NonZeroU32::new(task_id).expect("task id is nonzero"),
                va,
                seg_id,
                seg_offset: seg_offset + index as u64,
                access,
            })?;
        }
        // STAB-1b：共享 root 的其它 CPU 必须看到新叶；单核目标集为空。
        tlb_shootdown_or_defer(root_phys, target_base, page_count);
        Ok(())
    }

    /// §7.3 `memseg_unmap`：清除区间内的真实 PTE 与逻辑视图，回收变空的表结点。
    pub fn memseg_unmap(
        &mut self,
        caller: u32,
        task_cap: Handle,
        target_base: u64,
        page_count: usize,
        root_phys: u64,
        phys_offset: u64,
    ) -> Result<(), MemsegError> {
        let task_id = self.check_unmap(caller, task_cap, target_base, page_count)?;
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        let flush_local = needs_local_tlb_flush(root_phys, crate::sched::current_root());
        for index in 0..page_count {
            let va = target_base + (index as u64) * crate::mem::FRAME_SIZE;
            // STAB-1b/1c：确认后才归还表帧；归还失败不改变卸载结果。
            unmap_leaf_confirmed(root_phys, va, map, FreedRelease::Immediate)
                .map_err(|_| MemsegError::NotMapped)?;
            if flush_local {
                prima_x86_64_ostd::arch::invlpg(va);
            }
            let _ = self.vspace.remove(task_id, va);
        }
        // 延后确认时，段帧回收必须等跨核确认完成后由包装函数执行。
        if !deferred_tlb::is_active(crate::cpu::local::current_index()) {
            self.reclaim_orphaned_segments();
        }
        Ok(())
    }

    fn check_unmap(
        &self,
        caller: u32,
        task_cap: Handle,
        target_base: u64,
        page_count: usize,
    ) -> Result<u32, MemsegError> {
        if page_count == 0 {
            return Err(MemsegError::ZeroSize);
        }
        let task_id = match self.authorize(caller, task_cap, Right::TaskManageVSpace) {
            Ok(_) => match self.target_of(task_cap) {
                Some(ObjectRef::Task(id)) => id,
                _ => return Err(MemsegError::NoSuchCapability),
            },
            Err(error) => return Err(map_auth_error(error)),
        };
        let task_id = self.vspace_owner(task_id);
        if !self.gate_vm_mutation_permitted(caller, task_id)
            || self.has_prepared_child(task_id)
            || (self.tasks.status_of(task_id) == Some(TaskStatus::Prepared)
                && !self.task_launch_held(task_id))
        {
            return Err(MemsegError::StillMapped);
        }
        let _ = Self::user_vspace_end(target_base, page_count)?;
        for index in 0..page_count {
            let va = target_base + (index as u64) * crate::mem::FRAME_SIZE;
            if self.vspace.find(task_id, va).is_none() {
                return Err(MemsegError::NotMapped);
            }
            // 入口页不可卸载：任务入口在整个生命周期内必须可执行（§7.3）。
            if self.is_space_entry_page(task_id, va) {
                return Err(MemsegError::EntryMapping);
            }
        }
        Ok(task_id)
    }

    /// Validate the entire teardown before removing a detached thread's stack.
    /// No user instruction runs between unmap and Task retirement.
    pub fn thread_exit_unmap(
        &mut self,
        caller: u32,
        cap: Handle,
        base: u64,
        pages: usize,
        root: u64,
        offset: u64,
    ) -> Result<(), TaskError> {
        let task = self.tasks.find(caller).ok_or(TaskError::NoSuchTask)?;
        if !self.task_is_thread(caller) || task.status != TaskStatus::Running {
            return Err(TaskError::NotRunning);
        }
        if !matches!(self.target_of(cap), Some(ObjectRef::Task(target)) if self.vspace_owner(target) == self.vspace_owner(caller))
        {
            return Err(TaskError::NoSuchTask);
        }
        if !self.can_audit_task_destroy(caller) {
            return Err(TaskError::AuditFull);
        }
        if pages == 0
            || pages > MAX_VSPACE_ENTRIES
            || Self::user_vspace_end(base, pages).is_err()
            || self
                .authorize(caller, cap, Right::TaskManageVSpace)
                .is_err()
        {
            return Err(TaskError::NoSuchTask);
        }
        let owner = self.vspace_owner(caller);
        for index in 0..pages {
            let va = base + index as u64 * crate::mem::FRAME_SIZE;
            if self.vspace.find(owner, va).is_some() {
                self.check_unmap(caller, cap, va, 1)
                    .map_err(|_| TaskError::NoSuchTask)?;
            }
        }
        for index in 0..pages {
            let va = base + index as u64 * crate::mem::FRAME_SIZE;
            if self.vspace.find(owner, va).is_some() {
                self.memseg_unmap(caller, cap, va, 1, root, offset)
                    .expect("complete exit-unmap preflight");
            }
        }
        self.task_destroy(caller, caller, None, offset)
    }

    /// COSIR §7.4 / M10：`memseg_protect(task_cap, target_base, page_count, new_access)`。
    ///
    /// 前置按规范逐条验证后才改动任何状态（失败原子）：区间全部已映射、访问集非空且
    /// 不超过每页 Segment 的 `allowed_access`、新增权限有对应映射授权、入口页保持 `X`。
    /// 成功动作只改每页的 `access` 与叶 PTE 的可写/执行位，Segment/offset 不变，并追加一条
    /// [`AuditEvent::VspaceProtChanged`]。
    #[allow(clippy::too_many_arguments)]
    pub fn memseg_protect(
        &mut self,
        caller: u32,
        task_cap: Handle,
        target_base: u64,
        page_count: usize,
        new_access: Rights,
        root_phys: u64,
        phys_offset: u64,
    ) -> Result<(), MemsegError> {
        if page_count == 0 {
            return Err(MemsegError::ZeroSize);
        }
        if new_access.is_empty()
            || !new_access.well_typed(ObjectKind::Segment)
            || !new_access.subset_of(SEGMENT_ACCESS_RIGHTS)
        {
            return Err(MemsegError::InvalidAccess);
        }
        let task_id = match self.authorize(caller, task_cap, Right::TaskManageVSpace) {
            Ok(_) => match self.target_of(task_cap) {
                Some(ObjectRef::Task(id)) => id,
                _ => return Err(MemsegError::InvalidTask),
            },
            Err(error) => return Err(map_auth_error(error)),
        };
        let task_id = self.vspace_owner(task_id);
        if !self.gate_vm_mutation_permitted(caller, task_id)
            || self.has_prepared_child(task_id)
            || (self.tasks.status_of(task_id) == Some(TaskStatus::Prepared)
                && !self.task_launch_held(task_id))
        {
            return Err(MemsegError::StillMapped);
        }
        let _ = Self::user_vspace_end(target_base, page_count)?;
        // §7.4 前置 1：目标必须是 CPU Task（非 CPU Task 的 `entry` 是介质句柄）。
        if self
            .tasks
            .find(task_id)
            .is_none_or(|task| task.kind != TaskKind::Cpu)
        {
            return Err(MemsegError::InvalidTask);
        }
        if !target_base.is_multiple_of(crate::mem::FRAME_SIZE) {
            return Err(MemsegError::OutOfBounds);
        }
        let span = (page_count as u64)
            .checked_mul(crate::mem::FRAME_SIZE)
            .ok_or(MemsegError::OutOfBounds)?;
        let end = target_base
            .checked_add(span)
            .ok_or(MemsegError::OutOfBounds)?;
        // 第一遍：只验证，不写状态。
        let mut va = target_base;
        while va < end {
            let entry = self
                .vspace
                .find(task_id, va)
                .ok_or(MemsegError::NotMapped)?;
            let allowed = self
                .segment_property(entry.seg_id, |segment| segment.allowed_access)
                .ok_or(MemsegError::TargetDead)?;
            if !new_access.subset_of(allowed) {
                return Err(MemsegError::InvalidAccess);
            }
            let added = new_access.difference(entry.access);
            for (needed, mapping) in [
                (Right::SegMapR, Right::SegMapR),
                (Right::SegMapW, Right::SegMapW),
                (Right::SegMapX, Right::SegMapX),
            ] {
                if added.contains(needed)
                    && !self.caller_holds_segment_right(caller, entry.seg_id, mapping)
                {
                    return Err(MemsegError::MissingMapRight);
                }
            }
            // §7.4 前置 7 / W8：入口页不得失去执行权限。
            if self.is_space_entry_page(task_id, va) && !new_access.contains(Right::SegMapX) {
                return Err(MemsegError::EntryMapping);
            }
            va += crate::mem::FRAME_SIZE;
        }
        if !self.audit_can_append(1) {
            return Err(MemsegError::AuditFull);
        }
        // 第二遍：原子提交——逻辑访问集与叶 PTE 同步改写。
        let flush_local = needs_local_tlb_flush(root_phys, crate::sched::current_root());
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        let writable = new_access.contains(Right::SegMapW);
        let mut va = target_base;
        while va < end {
            let pte =
                crate::vspace::read_leaf(root_phys, va, map).map_err(|_| MemsegError::NotMapped)?;
            if pte & crate::vspace::PT_PRESENT == 0 {
                return Err(MemsegError::NotMapped);
            }
            let shared = pte & (crate::vspace::PT_SHARED | crate::vspace::PT_COW) != 0;
            let mut next = pte & !(crate::vspace::PT_WRITABLE | crate::vspace::PT_COW);
            next = crate::vspace::executable_leaf(next, new_access.contains(Right::SegMapX));
            if writable {
                next |= if shared {
                    crate::vspace::PT_COW
                } else {
                    crate::vspace::PT_WRITABLE
                };
            }
            crate::vspace::write_leaf_raw(root_phys, va, next, map)
                .map_err(|_| MemsegError::NotMapped)?;
            if flush_local {
                prima_x86_64_ostd::arch::invlpg(va);
            }
            if !self.vspace.set_access(task_id, va, new_access) {
                return Err(MemsegError::NotMapped);
            }
            va += crate::mem::FRAME_SIZE;
        }
        // STAB-1b：保护变化必须在共享该叶的其它 CPU 上生效后才返回。
        tlb_shootdown_or_defer(root_phys, target_base, page_count);
        self.audit_append(AuditEvent::VspaceProtChanged {
            task_id,
            base: target_base,
            page_count: page_count as u32,
            access: new_access,
            task_cap,
        });
        Ok(())
    }

    /// Suppress access without discarding frames, logical permissions or COW.
    /// Restoring access therefore cannot turn a fork-shared page writable.
    #[allow(clippy::too_many_arguments)] // Native mapping context and access range.
    pub fn vspace_access_enable(
        &mut self,
        caller: u32,
        cap: Handle,
        base: u64,
        pages: usize,
        enabled: bool,
        root: u64,
        offset: u64,
    ) -> Result<(), MemsegError> {
        let task = self.check_unmap(caller, cap, base, pages)?;
        if !self.audit_can_append(1) {
            return Err(MemsegError::AuditFull);
        }
        let map = |phys| crate::mem::phys_to_virt(phys, offset);
        for index in 0..pages {
            let va = base + index as u64 * crate::mem::FRAME_SIZE;
            let leaf =
                crate::vspace::read_leaf(root, va, map).map_err(|_| MemsegError::NotMapped)?;
            if leaf & crate::vspace::PT_PRESENT == 0
                || leaf & (crate::vspace::PT_USER | crate::vspace::PT_HIDDEN) == 0
            {
                return Err(MemsegError::NotMapped);
            }
        }
        for index in 0..pages {
            let va = base + index as u64 * crate::mem::FRAME_SIZE;
            let leaf = crate::vspace::read_leaf(root, va, map).expect("preflight leaf");
            let leaf = if enabled {
                (leaf | crate::vspace::PT_USER) & !crate::vspace::PT_HIDDEN
            } else {
                (leaf | crate::vspace::PT_HIDDEN) & !crate::vspace::PT_USER
            };
            crate::vspace::write_leaf_raw(root, va, leaf, map).expect("preflight path");
            if needs_local_tlb_flush(root, crate::sched::current_root()) {
                prima_x86_64_ostd::arch::invlpg(va);
            }
        }
        // STAB-1b：可访问性变化同样要覆盖共享 root 的其它 CPU。
        tlb_shootdown_or_defer(root, base, pages);
        self.audit_append(AuditEvent::VspaceAccessEnabled {
            task_id: task,
            base,
            page_count: pages as u32,
            enabled,
            task_cap: cap,
        });
        Ok(())
    }

    /// 调用者是否持有**某条**指向 `seg_id`、含 `right` 的活动 Capability。
    ///
    /// §7.4 前置 6 只要求“至少一个”对应 Segment 的映射授权；缩小权限不需要它。
    fn caller_holds_segment_right(&self, caller: u32, seg_id: u32, right: Right) -> bool {
        let caller = self.space_of(caller);
        for capability in self.capabilities.iter() {
            if capability.rights.contains(right)
                && capability.object.target() == ObjectRef::Segment(seg_id)
                && self.holder_of(capability.handle) == Some(caller)
                && self.target_live(capability.object.target())
            {
                return true;
            }
        }
        let mut index = 0;
        while index < MAX_CAPABILITY_SLOTS {
            if let Some(record) = self.records.get_index(index)
                && record.rights.contains(right)
                && record.target == ObjectRef::Segment(seg_id)
                && self.slots.check(record.handle) == SlotState::Live
                // `record.holder` 是**派生时的**属主，cap 随消息移动后由位置表决定当前持有者。
                && self.holder_of(record.handle) == Some(caller)
                && self.cap_target_live(record.handle)
            {
                return true;
            }
            index += 1;
        }
        false
    }

    /// 该 Segment 是否仍有任何活动 Capability 指向（记录表含内核持有根）。
    fn segment_has_capability(&self, seg_id: u32) -> bool {
        (0..MAX_CAPABILITY_SLOTS).any(|index| {
            self.records.get_index(index).is_some_and(|record| {
                record.target == ObjectRef::Segment(seg_id)
                    && self.slots.check(record.handle) == SlotState::Live
            })
        })
    }

    /// 首个已无任何 Capability/映射/DMA 引用的用户 Segment 槽。
    ///
    /// 内核/平台段（id 低于用户段起点）与私有 exec 段不参与；私有 exec 段由
    /// `reclaim_exec_segments` 按 staged/映射状态单独回收。
    fn orphan_segment_slot(&self) -> Option<usize> {
        (0..self.segment_count).find(|&index| {
            let Some(id) = self
                .segment_at_property(index, |segment| {
                    (segment.active && segment.id >= USER_SEGMENT_ID_FIRST).then_some(segment.id)
                })
                .flatten()
            else {
                return false;
            };
            #[cfg(feature = "r1-p6-probe")]
            if crate::r1_p6::pending_segment(id) {
                return false;
            }
            !self.private_exec_segments.contains(index)
                && !self.vspace.references_segment(id)
                && !self.dma.any_for_segment(id)
                && !self.segment_has_capability(id)
        })
    }

    /// 回收已完成最后一次引用释放的用户 Segment。
    ///
    /// 崩溃任务自建的会话段在任务销毁后可能仅剩派生 Capability；等最后一个
    /// 引用经 `cap_drop`/`memseg_unmap`/任务销毁消失后归还对象槽与帧，保证恢复
    /// 路径的 Segment 配额可对账。审计容量不足或帧回收失败时保留对象（不静默
    /// 销毁、不追加无记录事件）。
    fn reclaim_orphaned_segments(&mut self) {
        self.reclaim_orphaned_segments_with(|id| crate::frames::release_segment_frames(id).is_ok());
    }

    fn reclaim_orphaned_segments_with(&mut self, mut release: impl FnMut(u32) -> bool) {
        while let Some(index) = self.orphan_segment_slot() {
            let Some(id) = self.segment_at_property(index, |segment| segment.id) else {
                break;
            };
            if !self.audit_can_append_kernel(1) {
                break;
            }
            if !release(id) {
                break;
            }
            let _ = self.segment_at_property(index, |segment| segment.frames.clear_external());
            let released = self.set_segment_at(index, None);
            debug_assert!(released, "orphaned segment slot released");
            self.clear_segment_slot_marks(index);
            self.audit_append_kernel(AuditEvent::ObjectDestroyed {
                object_id: id,
                kind: ObjectKind::Segment,
            });
        }
    }

    /// §7.4 `memseg_destroy`：无活动映射时删除 Segment 并把全部帧归还来源池。
    pub fn memseg_destroy(&mut self, caller: u32, seg_cap: Handle) -> Result<(), MemsegError> {
        let seg_id = match self.authorize(caller, seg_cap, Right::SegDestroy) {
            Ok(_) => match self.target_of(seg_cap) {
                Some(ObjectRef::Segment(id)) => id,
                _ => return Err(MemsegError::NoSuchCapability),
            },
            Err(error) => return Err(map_auth_error(error)),
        };
        #[cfg(feature = "r1-p6-probe")]
        if crate::r1_p6::pending_segment(seg_id) {
            return Err(MemsegError::StillMapped);
        }
        if self.vspace.references_segment(seg_id) {
            return Err(MemsegError::StillMapped);
        }
        // DG-7-2：仍有 DMA 登记时须先解除登记（静默与回收顺序）。
        if self.dma.any_for_segment(seg_id) {
            return Err(MemsegError::StillMapped);
        }
        if !self.audit_can_append(1) {
            return Err(MemsegError::AuditFull);
        }
        let index = self.segment_index(seg_id).ok_or(MemsegError::TargetDead)?;
        crate::frames::release_segment_frames(seg_id).map_err(|_| MemsegError::NoMemory)?;
        let _ = self.segment_at_property(index, |segment| segment.frames.clear_external());
        let released = self.set_segment_at(index, None);
        debug_assert!(released, "destroyed segment slot released");
        self.clear_segment_slot_marks(index);
        self.audit_append(AuditEvent::ObjectDestroyed {
            object_id: seg_id,
            kind: ObjectKind::Segment,
        });
        Ok(())
    }
}

/// `MAP`/`UNMAP`/`DESTROY` 的授权错误到 `memseg` 错误的映射。
fn map_auth_error(error: AuthError) -> MemsegError {
    match error {
        AuthError::MalformedHandle => MemsegError::MalformedHandle,
        AuthError::NoSuchCapability => MemsegError::NoSuchCapability,
        AuthError::StaleHandle => MemsegError::StaleHandle,
        AuthError::NotInstalled => MemsegError::NotInstalled,
        AuthError::NotHolder => MemsegError::NotHolder,
        AuthError::MissingRight => MemsegError::MissingRight,
        AuthError::TargetDead => MemsegError::TargetDead,
    }
}

impl fmt::Display for BootstrapError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => formatter.write_str("empty image"),
            Self::ImageRangeOverflow => formatter.write_str("image range overflow"),
            Self::InvalidFrameOwnership => formatter.write_str("invalid frame ownership"),
            Self::InvalidAuthority => formatter.write_str("invalid authority"),
            Self::EntryOutsideImage => formatter.write_str("entry outside image range"),
            Self::AlreadyBooted => formatter.write_str("already booted"),
            Self::AuditFull => formatter.write_str("audit full"),
        }
    }
}

pub fn create_snapshot(
    image_base: u64,
    image_len: u64,
    image_frames: usize,
    free_frames: usize,
) -> Result<BootstrapSnapshot, BootstrapError> {
    if image_len == 0 || image_frames == 0 || free_frames == 0 {
        return Err(BootstrapError::EmptyImage);
    }
    image_base
        .checked_add(image_len)
        .ok_or(BootstrapError::ImageRangeOverflow)?;

    Ok(BootstrapSnapshot {
        task_id: INIT_TASK_ID,
        image_cap: IMAGE_CAP_HANDLE,
        namespace_cap: NAMESPACE_CAP_HANDLE,
        task_cap: TASK_CAP_HANDLE,
        image_base,
        image_len,
        image_frames: image_frames as u64,
        free_frames: free_frames as u64,
    })
}

/// §14 前置 3：入口必须落在 image 范围内。
pub const fn entry_in_image(entry: u64, image_base: u64, image_len: u64) -> bool {
    entry >= image_base && entry < image_base.saturating_add(image_len)
}

pub fn create_state(
    image_base: u64,
    image_len: u64,
    entry: u64,
    inventory: &FrameInventory,
) -> Result<BootstrapState, BootstrapError> {
    if is_installed() {
        return Err(BootstrapError::AlreadyBooted);
    }
    if inventory.kernel_phys_start >= inventory.kernel_phys_end
        || inventory.image_frames == 0
        || inventory.free_frames == 0
        || inventory.free_frames != inventory.usable_frames
    {
        return Err(BootstrapError::InvalidFrameOwnership);
    }
    // §14 前置 3 以**页**为单位：`image_virtual_base + image_frames.length * PAGE_SIZE`。
    // 不能直接用 `image_len`（字节）：镜像末页可能只部分使用，按字节比较会拒绝规范允许的
    // 末页内入口。
    let image_span = (inventory.image_frames as u64)
        .checked_mul(crate::mem::FRAME_SIZE)
        .ok_or(BootstrapError::ImageRangeOverflow)?;
    if !entry_in_image(entry, image_base, image_span) {
        return Err(BootstrapError::EntryOutsideImage);
    }
    let snapshot = create_snapshot(
        image_base,
        image_len,
        inventory.image_frames,
        inventory.free_frames,
    )?;
    let capabilities = [
        InitialCapability {
            handle: IMAGE_CAP_HANDLE,
            object: InitialObject::ImageSegment,
            holder: INIT_TASK_ID,
            rights: IMAGE_RIGHTS,
            cap_id: 1,
            created_at: 0,
        },
        InitialCapability {
            handle: NAMESPACE_CAP_HANDLE,
            object: InitialObject::Namespace,
            holder: INIT_TASK_ID,
            rights: NAMESPACE_RIGHTS,
            cap_id: 2,
            created_at: 0,
        },
        InitialCapability {
            handle: TASK_CAP_HANDLE,
            object: InitialObject::InitTask,
            holder: INIT_TASK_ID,
            rights: TASK_RIGHTS,
            cap_id: 3,
            created_at: 0,
        },
    ];
    let positions = CapabilityPositionTable::from_capabilities(&capabilities);

    // §14 步骤 2：以 image_frames 建只允许 {R,X} 的 image Segment（pool=CPU）。
    // SPEC-068：帧集合是真实逐帧向量（物化在帧注册表），此处记其长度。
    let segments = SEGMENT_POOL.claim();
    assert_eq!(
        SEGMENT_POOL.activate_at(
            &segments,
            0,
            SegmentObject {
                id: IMAGE_SEGMENT_ID,
                generation: INITIAL_CAP_GENERATION,
                // §14 步骤 2：image Segment 由 KernelActor 在 bootstrap 中创建。
                creator: KERNEL_ACTOR,
                owner_space: KERNEL_ACTOR,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Image {
                    count: inventory.image_frames,
                },
                allowed_access: Rights::from_rights(&[Right::SegMapR, Right::SegMapX]),
                active: true,
            }
        ),
        Ok(1)
    );
    // §14 步骤 3：建空 init Namespace。
    let mut namespaces = [None; MAX_NAMESPACE_OBJECTS];
    namespaces[0] = Some(NamespaceObject {
        id: INIT_NAMESPACE_ID,
        // §14 步骤 3：Namespace 由 KernelActor 在 bootstrap 中创建。
        creator: KERNEL_ACTOR,
        node: LOCAL_NODE,
        entries: 0,
    });

    let mut slots = CapabilitySlotTable::empty();
    for slot in [IMAGE_CAP_SLOT, NAMESPACE_CAP_SLOT, TASK_CAP_SLOT] {
        slots.reserve(slot);
    }

    let mut state = BootstrapState {
        snapshot,
        slots,
        capabilities,
        positions,
        records: CapabilityRecordTable::claim(),
        cap_history: CAPABILITY_HISTORY_ARENA.claim(),
        sealed_history: SEALED_HISTORY_ARENA.claim(),
        sealed_history_count: 0,
        sealed_history_digest: SEALED_HISTORY_SEED,
        prepared_forks: PREPARED_FORKS.claim(),
        private_exec_segments: SegmentSlotMask::new(),
        exec_staged: SegmentSlotMask::new(),
        segment_id_watermark: 0,
        cap_history_count: 0,
        next_cap_id: 4,
        tasks: TaskTable::with_init(),
        ipc: IpcQueue::empty(),
        audit: AuditLog::claim(),
        frame_ownership: FrameOwnership {
            image_start: inventory.kernel_phys_start,
            image_end: inventory.kernel_phys_end,
            image_frames: inventory.image_frames as u64,
            free_frames: inventory.free_frames as u64,
        },
        exc_sources: ExcSourceTable::empty(),
        exc_boot: None,
        segments,
        external_frames: EXTERNAL_FRAME_ARENA.claim(),
        segment_count: 1,
        namespaces,
        namespace_count: 1,
        ns_entries: NsEntryTable::claim(),
        ns_rejects: NsRejects::default(),
        now: 0,
        timers: TimerTable::empty(),
        wait_objects: WaitObjectTable::empty(),
        ns_wait_generation: 0,
        processes: ProcessTable::empty(),
        fork_views: crate::cap_view::ForkViews::claim(),
        timer_stats: TimerStats::default(),
        devices: DeviceTable::empty(),
        mmio: MmioMappings::empty(),
        dma: DmaRegistrations::empty(),
        vspace: TaskVspaceTable::empty(),
        // §14 步骤 9 / W14：bootstrap 成功即置位。
        booted: true,
        boot_record: Some(BootstrapRecord {
            caps: INITIAL_CAPABILITY_COUNT,
            segments: 1,
            namespaces: 1,
            booted: true,
            initial_status_ready: true,
            entry_in_image: true,
            root_ns_cap: NAMESPACE_CAP_HANDLE,
            init_running: false,
        }),
    };
    if let Some(task) = state.tasks.find_mut(INIT_TASK_ID) {
        task.entry = entry;
    }
    // S6-M1/M1b：门控表存放在静态 arena（实例索引复用审计区段号），不增加结构体尺寸。
    state.claim_gate_tables();
    // DG-5-4b-3c：组表同样按实例索引，不进 BootstrapState。
    state.claim_group_table();
    // §14 步骤 9 / §13.1：写第一组 Audit 事件。
    state.audit.append(AuditEvent::Bootstrapped);
    state.audit.append(AuditEvent::ObjectCreated {
        object_id: IMAGE_SEGMENT_ID,
        kind: ObjectKind::Segment,
    });
    state.audit.append(AuditEvent::ObjectCreated {
        object_id: INIT_NAMESPACE_ID,
        kind: ObjectKind::Namespace,
    });
    // W13「每个活动对象都有创建事件」+ §13.1：init Task 是**创建**（非状态迁移），
    // 故与 `task_create`（成功动作 8）一致用 `TaskCreated`，不误用 `TaskStateChanged`。
    state.audit.append(AuditEvent::TaskCreated {
        task_id: INIT_TASK_ID,
        generation: 1,
    });
    // §14 步骤 5/6 + 步骤 9：三条初始根 Capability 的铸造事件（W13 创建记录）。
    for capability in &capabilities {
        state.audit.append(AuditEvent::CapabilityMinted {
            cap: capability.handle,
            holder: capability.holder,
        });
    }
    state
        .validate_authority()
        .map_err(|_| BootstrapError::InvalidAuthority)?;
    Ok(state)
}

/// 是否已安装 Bootstrap 状态（W14 幂等判定）。
pub fn is_installed() -> bool {
    BOOTSTRAP_STATE.with(|slot| slot.is_some())
}

/// 切片 P：读取初始 Authority 见证记录（未安装或无记录时报错）。
pub fn authority_record() -> Result<BootstrapRecord, BootstrapError> {
    BOOTSTRAP_STATE.with(
        |slot| match slot.as_ref().and_then(|state| state.boot_record) {
            Some(record) => Ok(record),
            None => Err(BootstrapError::InvalidAuthority),
        },
    )
}

/// Compact syscall projection; the full immutable ancestry remains available
/// from BootstrapState::audit_trace without copying it through syscall frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditSummary {
    pub chain_len: usize,
    pub minted: u32,
    pub derived: u32,
    pub moves: u32,
    pub created: u32,
    pub destroyed: u32,
    pub target_live: bool,
}

impl AuditTrace {
    const EMPTY: Self = Self {
        chain: [Handle::ZERO; MAX_TRACE_CHAIN],
        chain_len: 0,
        minted: 0,
        derived: 0,
        moves: 0,
        created: 0,
        destroyed: 0,
        target_live: false,
        origin_none: true,
    };
}
static AUDIT_TRACE_SCRATCH: StaticCell<AuditTrace> = StaticCell::new(AuditTrace::EMPTY);

/// Single CPU, IRQ-masked read-only query; no scheduling or callback can escape
/// this scratch borrow. Only the small summary crosses the syscall stack.
pub fn audit_summary(caller: u32, cap: Handle) -> Result<AuditSummary, AuditError> {
    BOOTSTRAP_STATE.with(|slot| {
        let state = slot.as_ref().ok_or(AuditError::InvalidCaller)?;
        AUDIT_TRACE_SCRATCH.with_mut(|trace| {
            state.audit_trace_into(caller, cap, trace)?;
            Ok(AuditSummary {
                chain_len: trace.chain_len,
                minted: trace.minted,
                derived: trace.derived,
                moves: trace.moves,
                created: trace.created,
                destroyed: trace.destroyed,
                target_live: trace.target_live,
            })
        })
    })
}

#[cfg(feature = "r1-p6-probe")]
pub fn r1_p6_archive_refusal() -> bool {
    // Simulate zero remaining archive capacity for just this transaction.
    BOOTSTRAP_STATE.with_mut(|slot| {
        let Some(state) = slot.as_mut() else {
            return false;
        };
        let sealed = state.sealed_history_len();
        let active = state.cap_history_count;
        let audit = state.audit.count;
        matches!(
            state.compact_retired_history_with_limit(sealed),
            Err(HistoryArchiveError::ArchiveFull)
        ) && state.verify_sealed_history() == Ok(sealed)
            && state.cap_history_count == active
            && state.audit.count == audit
    })
}

#[cfg(feature = "r1-p6-probe")]
pub fn r1_p6_snapshot(selector: u64) -> u64 {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref().map_or(u64::MAX, |state| {
            // The full disjointness proof is quadratic. Only run it at explicit
            // checkpoints, never for each counter read or polling iteration.
            match selector {
                0 => crate::frames::free_frames().map_or(u64::MAX, |v| v as u64),
                1 => crate::frames::reserved_frames().map_or(u64::MAX, |v| v as u64),
                2 => crate::frames::owner_entries().map_or(u64::MAX, |v| v as u64),
                3 => crate::frames::witness().map_or(u64::MAX, |w| w.segment_frames),
                4 => crate::frames::table_frame_entries().map_or(u64::MAX, |v| v as u64),
                5 => crate::frames::image_frame_count().map_or(u64::MAX, |v| v as u64),
                20 => {
                    let owner = state.vspace_owner(crate::sched::current());
                    crate::frames::retained_cow(|segment| {
                        let mut found = false;
                        state.vspace.for_each_entry(|e| {
                            found |= e.task_id.get() == owner && e.seg_id == segment
                        });
                        found
                    })
                    .map_or(u64::MAX, |v| v as u64)
                }
                21 => MAX_SEGMENT_FRAMES_PER_SPACE.saturating_sub(
                    state.space_segment_frames(state.task_domain(crate::sched::current())),
                ) as u64,
                23 => crate::frames::MAX_FRAME_OWNERS as u64,
                22 => u64::from(crate::frames::witness().is_ok_and(|w| w.conserved && w.disjoint)),
                6 => state.audit.count as u64,
                7 => state.audit_reserved_len() as u64,
                8 => state.cap_history_count as u64,
                9 => state.segment_pool_stats().0 as u64,
                10 => state.segment_pool_stats().1 as u64,
                11 => state.segment_pool_stats().2 as u64,
                13 => state.sealed_history_len() as u64,
                14 => u64::from(state.verify_sealed_history().is_ok()),
                17 => u64::from(state.exec_slot_masks_consistent()),
                _ => 0,
            }
        })
    })
}

pub fn audit_len() -> Option<usize> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().map(BootstrapState::audit_len))
}

/// §14 步骤 8 + W13：首次调度 init——`Ready → Running` 并追加 `TaskStateChanged`。
pub fn activate_init() -> Result<(), BootstrapError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.activate_init(),
        None => Err(BootstrapError::InvalidAuthority),
    })
}

/// SPEC-071：取 Task 状态迁移审计汇总（授权表未安装时 `None`）。
pub fn task_state_audit() -> Option<TaskStateAudit> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().map(|state| state.task_state_audit()))
}

/// SPEC-070：采集 `Faulted` 见证（必须在 `activate_init` **之前**调用）。
pub fn collect_fault_witness() -> Result<FaultWitness, TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.fault_witness(),
        None => Err(TaskError::NoSuchTask),
    })
}

/// SPEC-070：已采集的 `Faulted` 见证（供收尾事件上报）。
static FAULT_WITNESS: StaticCell<Option<FaultWitness>> = StaticCell::new(None);

/// 采集并登记 `Faulted` 见证。
pub fn record_fault_witness() -> Result<(), TaskError> {
    let witness = collect_fault_witness()?;
    FAULT_WITNESS.with_mut(|slot| *slot = Some(witness));
    Ok(())
}

/// SPEC-073：§12.10 `exc_resume` 的 KernelActor 代调入口（细化口径 A）。
///
/// 帧从内核持有的 [`RESUME_FRAME_BUFFER`] 的 `frame_offset` 处读取并**先验证**；验证与全部
/// 前置通过后才落状态，成功后再执行动作 1（清零该段已消费字节）。任一失败即返回错误且
/// **State 与缓冲都不变**。
pub fn kernel_exc_resume(
    task_id: u32,
    frame_offset: usize,
    landing: u64,
    stack_bottom: u64,
    stack_top: u64,
) -> Result<(), ExcResumeError> {
    // Lock order: resume buffer -> bootstrap state -> scheduler cells.
    // Never call install/read recursively from a state commit or transfer control.
    RESUME_FRAME_BUFFER.with_mut(|buffer| {
        buffer.consume(frame_offset, |bytes| {
            let frame = crate::exc::SretFrame::decode(bytes);
            if crate::exc::validate_for_kernel_resume(&frame, landing, stack_bottom, stack_top)
                .is_err()
            {
                return Err(ExcResumeError::InvalidFrame);
            }
            BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
                Some(state) => state.exc_resume_faulted(task_id, frame),
                None => Err(ExcResumeError::NoSuchTask),
            })
        })
    })
}

/// SPEC-073：§12.10 的完整见证（`KernelActor` 代故障任务 `exc_resume`）。
///
/// 必须在 `activate_init` **之前**的同一窗口调用（此刻无 Task `Running`，`schedule` 合法）。
/// 全过程只用**保留槽位任务** [`RECLAIM_NEGATIVE_TASK_ID`]（§8.2 回收见证已证明它"可恢复
/// ⇒ 不得回收"）：把它从 `Faulted` 恢复 → 再次 `schedule` 见证帧被消费 → 置为不可恢复终态
/// 并见证前置 6 拒绝 → 最后由 §8.2 内核路径回收。既覆盖 §12.10 的全部成功动作，又把该任务
/// 收尾为 `Dead`，不再留下永久 `Faulted` 记录。
pub fn record_resume_witness(
    landing: u64,
    stack_bottom: u64,
    stack_top: u64,
) -> Result<(), ExcResumeError> {
    let task_id = RECLAIM_NEGATIVE_TASK_ID;
    let before = resume_frame_bytes(0);
    let mut bounds_rejected = install_resume_frame(usize::MAX, &[1])
        == Err(ExcResumeError::OutOfBounds)
        && install_resume_frame(RESUME_FRAME_BUFFER_LEN, &[1]) == Err(ExcResumeError::OutOfBounds);
    for offset in [
        RESUME_FRAME_BUFFER_LEN - crate::exc::SRET_FRAME_LEN + 1,
        usize::MAX - crate::exc::SRET_FRAME_LEN + 1,
        usize::MAX,
    ] {
        bounds_rejected &= resume_frame_bytes(offset).is_none()
            && kernel_exc_resume(task_id, offset, landing, stack_bottom, stack_top)
                == Err(ExcResumeError::OutOfBounds);
    }
    bounds_rejected &= resume_frame_bytes(0) == before;
    let mut frame = crate::exc::SretFrame::ZERO;
    frame.rip = landing;
    frame.rsp = stack_top - 16;
    frame.cs = crate::exc::KERNEL_CS;
    frame.ss = crate::exc::KERNEL_SS;
    // 与切片 D 的恢复跳板同一约定：固定位 + ZF（落点据此证明 RFLAGS 真被 iretq 恢复）。
    frame.rflags = crate::exc::KERNEL_RFLAGS_FIXED | (1 << 6);
    frame.r12 = crate::exc::RESUME_SENTINEL_A;
    frame.r13 = crate::exc::RESUME_SENTINEL_B;
    if crate::exc::validate_for_kernel_resume(&frame, landing, stack_bottom, stack_top).is_err() {
        return Err(ExcResumeError::InvalidFrame);
    }
    install_resume_frame(0, &frame.encode())?;

    // 正例：代调 exc_resume。
    let resumed = kernel_exc_resume(task_id, 0, landing, stack_bottom, stack_top).is_ok();
    let status_after = match task_status(task_id) {
        Some(TaskStatus::Ready) => 0u32,
        Some(TaskStatus::Prepared) => 6u32,
        Some(TaskStatus::Running) => 1,
        Some(TaskStatus::BlockedRecv) => 2,
        Some(TaskStatus::Faulted) => 3,
        _ => 4,
    };
    let pending_cleared = BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|state| state.tasks.find(task_id))
            .is_some_and(|task| task.pending_exc.is_none())
    });
    let frame_saved = crate::sched::kernel_resume_frame(task_id).is_some();
    let frame_bytes_zeroed = resume_frame_bytes(0) == Some([0u8; crate::exc::SRET_FRAME_LEN]);

    // §8.4 步骤 3：再次调度进 Running 时 `kernel_resume_frame` 被消费清空。
    let frame_consumed = schedule_task_global(task_id).is_ok()
        && crate::sched::kernel_resume_frame(task_id).is_none();

    // 前置 6 反例：不可恢复种类再次代调必须被拒且保持 Faulted。
    install_resume_frame(0, &frame.encode())?;
    let unrecoverable_rejected = {
        let faulted = BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
            Some(state) => state
                .tasks
                .fault(task_id, PAGE_FAULT_SOURCE_ID, ExcKind::DoubleFault)
                .is_ok(),
            None => false,
        });
        if faulted {
            BOOTSTRAP_STATE.with_mut(|slot| {
                if let Some(state) = slot.as_mut() {
                    state.audit.append(AuditEvent::TaskStateChanged {
                        task_id,
                        status: TaskStatus::Faulted,
                    });
                }
            });
        }
        matches!(
            kernel_exc_resume(task_id, 0, landing, stack_bottom, stack_top),
            Err(ExcResumeError::UnrecoverableFault)
        ) && task_status(task_id) == Some(TaskStatus::Faulted)
    };

    // 收尾：不可恢复终态 → §8.2 内核回收。
    let reclaimed_after =
        kernel_reclaim_task(task_id).is_ok() && task_status(task_id) != Some(TaskStatus::Faulted);
    let invariant_ok = BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .is_some_and(|state| state.tasks.check_faulted_invariant().is_ok())
    });

    let witness = ResumeWitness {
        task_id,
        resumed: u32::from(resumed),
        status_after,
        pending_cleared: u32::from(pending_cleared),
        frame_saved: u32::from(frame_saved),
        frame_bytes_zeroed: u32::from(frame_bytes_zeroed),
        bounds_rejected: u32::from(bounds_rejected),
        frame_consumed: u32::from(frame_consumed),
        unrecoverable_rejected: u32::from(unrecoverable_rejected),
        reclaimed_after: u32::from(reclaimed_after),
        invariant_ok: u32::from(invariant_ok),
    };
    RESUME_WITNESS.with_mut(|slot| *slot = Some(witness));
    Ok(())
}

/// SPEC-073：把 §8.2 内核回收路径包装成布尔（见证用）。
fn kernel_reclaim_task(task_id: u32) -> Result<(), TaskError> {
    with_state_deferred(|state| state.kernel_reclaim_task(task_id, None, 0))
        .unwrap_or(Err(TaskError::NoSuchTask))
}

static RESUME_WITNESS: StaticCell<Option<ResumeWitness>> = StaticCell::new(None);

/// SPEC-073：已登记的 `exc_resume` 见证（未采集时为 `None`）。
pub fn resume_witness_record() -> Option<ResumeWitness> {
    RESUME_WITNESS.with(|slot| *slot)
}

/// SPEC-072：采集并登记内核回收见证（必须在 `activate_init` 之前调用）。
pub fn record_reclaim_witness() -> Result<(), TaskError> {
    let witness = BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.reclaim_witness(),
        None => Err(TaskError::NoSuchTask),
    })?;
    RECLAIM_WITNESS.with_mut(|slot| *slot = Some(witness));
    Ok(())
}

/// SPEC-072：已登记的内核回收见证（未采集时为 `None`）。
pub fn reclaim_witness_record() -> Option<ReclaimWitness> {
    RECLAIM_WITNESS.with(|slot| *slot)
}

static RECLAIM_WITNESS: StaticCell<Option<ReclaimWitness>> = StaticCell::new(None);

/// 取已登记的 `Faulted` 见证（未采集时为 `None`）。
pub fn fault_witness_record() -> Option<FaultWitness> {
    FAULT_WITNESS.with(|slot| *slot)
}

/// 切片 K：全局 Bootstrap 授权表的存储（单核 boot 早期安装一次）。
static BOOTSTRAP_STATE: StaticCell<Option<BootstrapState>> = StaticCell::new(None);

/// H1：在持 `BOOTSTRAP_STATE` 锁时，把方法内产生的多个 TLB 确认/范围 shootdown
/// 合并为合并区间并在**释放锁前**由本 CPU 冲刷。
///
/// 回归修正（2026-12-27）：曾把 `finish` 移到 `BOOTSTRAP_STATE` 释放之后，但 2 vCPU
/// `driver-death-r4` 随即在 `tlb.rs` `issue()` 超时。根因：目标 CPU 若正处于关中断的
/// bootstrap 临界区（如 task_create/memseg_map 等长路径），它不会轮询 TLB 请求，只有
/// 在旧协议下“发起方持 bootstrap 锁、目标要么用户态收 IPI、要么自旋该锁由 spin hook
/// 服务 pending”才保证及时确认；锁外等待打破了这个互斥前提。现在保持旧互斥顺序
/// （bootstrap → SERIAL/TLB），但仍保留安全收益：unmap/teardown 多页合并为连续区间
/// 确认（ticket 数与 IPI 数减少）、`dev_mmio_unmap` 去除重复整段 shootdown、guard 在
/// 清叶时懒取且贯穿一个包装调用内的全部叶（确认完成前表帧不归还、段帧不回收）。
fn with_state_deferred<R>(f: impl FnOnce(&mut BootstrapState) -> R) -> Option<R> {
    let cpu = crate::cpu::local::current_index();
    deferred_tlb::begin(cpu);
    BOOTSTRAP_STATE.with_mut(|slot| {
        let result = slot.as_mut().map(f);
        // finish 在锁内完成确认与表帧释放；其 PENDING[cpu] 内层锁的顺序为
        // BOOTSTRAP_STATE → PENDING[cpu] → tlb/帧表，不存在反向获取。
        deferred_tlb::finish(cpu);
        result
    })
}

/// 延迟确认完成后（若操作成功）再做依赖“远端已失效”的孤儿段回收。
fn reclaim_segments_after_confirm() {
    BOOTSTRAP_STATE.with_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.reclaim_orphaned_segments();
        }
    });
}

/// 安装 Bootstrap 授权表，供 syscall 授权查询使用（在进入 CPL3 前调用一次）。
pub fn install(state: BootstrapState) {
    BOOTSTRAP_STATE.with_mut(|slot| {
        *slot = Some(state);
    })
}

/// 查询全局授权表：`caller` 是否持有 `cap` 且具备 `right`。
pub fn authorize(caller: u32, cap: Handle, right: Right) -> Result<Handle, AuthError> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.authorize(caller, cap, right),
        None => Err(AuthError::NotInstalled),
    })
}

/// 解码 syscall 传入的裸句柄（未安装时也报 `NotInstalled`）。
pub fn decode_handle(raw: u64) -> Result<Handle, AuthError> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.decode_handle(raw),
        None => Err(AuthError::NotInstalled),
    })
}

/// S2-D4：全局 bring-up——建新 Task 的代码段并铸两条 Capability，返回代码段帧向量。
///
/// SPEC-093：额外建第二个端点（`BETA`）的**独立代码段**与**独立栈段**，返回两个代码段向量。
#[allow(clippy::too_many_arguments)]
pub fn prepare_task_create_caps(
    image_pages: usize,
    phys_offset: u64,
) -> Result<TaskCreateImages, MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.prepare_task_create_caps(image_pages, phys_offset),
        None => Err(MemsegError::TargetDead),
    })
}

/// SPEC-093：查询 `task_id` 在虚拟地址 `va` 处映射所属的 Segment id（无映射返回 `None`）。
///
/// 用于见证两个端点的**栈段相异**（独立物理栈帧），而非仅凭「共享同一段的句柄」推断。
pub fn vspace_access_enable(
    caller: u32,
    cap: Handle,
    base: u64,
    pages: usize,
    enabled: bool,
    root: u64,
    offset: u64,
) -> Result<(), MemsegError> {
    with_state_deferred(|state| {
        state.vspace_access_enable(caller, cap, base, pages, enabled, root, offset)
    })
    .unwrap_or(Err(MemsegError::InvalidTask))
}

pub(crate) fn check_exec_adopt(caller: u32, cap: Handle) -> Result<(), MemsegError> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .ok_or(MemsegError::InvalidTask)?
            .check_exec_adopt(caller, cap)
    })
}
pub(crate) fn adopt_exec_segment(caller: u32, cap: Handle) {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .expect("bootstrap")
            .adopt_exec_segment(caller, cap)
    })
}

pub(crate) fn task_mapping(task: u32, va: u64) -> Option<VspaceEntry> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|s| s.vspace.find(s.vspace_owner(task), va))
    })
}

pub fn mapped_segment_at(task_id: u32, va: u64) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|state| state.vspace.find(task_id, va).map(|entry| entry.seg_id))
    })
}

/// S2-D4：全局 `task_create`（§8.1）。
pub fn task_create(
    caller: u32,
    req: &TaskCreateRequest,
    boot_root: u64,
    phys_offset: u64,
) -> Result<TaskCreateOutcome, TaskCreateError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.task_create(caller, req, boot_root, phys_offset),
        None => Err(TaskCreateError::NoSuchCapability),
    })
}

/// DG-5-4e：允许回收 Dead 槽的 `task_create` 变体（仅显式调用方使用）。
pub fn task_create_reclaim(
    caller: u32,
    req: &TaskCreateRequest,
    boot_root: u64,
    phys_offset: u64,
) -> Result<TaskCreateOutcome, TaskCreateError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.task_create_reclaim(caller, req, boot_root, phys_offset),
        None => Err(TaskCreateError::NoSuchCapability),
    })
}

pub fn task_create_held(
    caller: u32,
    req: &TaskCreateRequest,
    root: u64,
    offset: u64,
) -> Result<TaskCreateOutcome, TaskCreateError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.task_create_held(caller, req, root, offset),
        None => Err(TaskCreateError::NoSuchCapability),
    })
}

/// S2-D4：全局 `task_destroy`（§8.2）。
pub fn task_destroy(
    caller: u32,
    task_id: u32,
    root_phys: Option<u64>,
    phys_offset: u64,
) -> Result<(), TaskError> {
    with_state_deferred(|state| state.task_destroy(caller, task_id, root_phys, phys_offset))
        .unwrap_or(Err(TaskError::NoSuchTask))
}

pub fn thread_exit_unmap(
    caller: u32,
    cap: Handle,
    base: u64,
    pages: usize,
    root: u64,
    offset: u64,
) -> Result<(), TaskError> {
    let result = with_state_deferred(|state| {
        state.thread_exit_unmap(caller, cap, base, pages, root, offset)
    })
    .unwrap_or(Err(TaskError::NoSuchTask));
    if result.is_ok() {
        reclaim_segments_after_confirm();
    }
    result
}

/// STAB-1i：进程组退出前的成员位图（leader 位 + 线程成员）。
pub fn process_members(leader: u32) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| {
        let state = slot.as_ref()?;
        if !state.tasks.is_live(leader) {
            return None;
        }
        match state.process_of(leader) {
            Some(process) => {
                let process = state.processes.find(process)?;
                (process.leader == leader).then_some(process.threads)
            }
            None => Some(1u32 << leader),
        }
    })
}

pub fn terminate_process(
    leader: u32,
    status: ProcessExit,
    root: Option<u64>,
    offset: u64,
    active_root: bool,
) -> Result<ProcessTermination, TaskError> {
    with_state_deferred(|state| state.terminate_process(leader, status, root, offset, active_root))
        .unwrap_or(Err(TaskError::NoSuchTask))
}

/// S2-D4：见证用——活动（非 `Dead`）Task 数。
pub fn live_task_count() -> usize {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .map(|state| {
                state
                    .tasks
                    .entries
                    .iter()
                    .flatten()
                    .filter(|task| task.status != TaskStatus::Dead)
                    .count()
            })
            .unwrap_or(0)
    })
}

/// STAB-4b：在 guest 内验证单域 Capability 配额、跨域隔离与释放后恢复。
///
/// 只由 `shootdown-probe` 镜像调用；用活的 Task 作为域持有者，不改变普通镜像。
#[cfg(feature = "shootdown-probe")]
pub fn probe_capability_quota(caller: u32, domain: u32) -> Result<(u32, u32, u32), &'static str> {
    let rights = Rights::from_rights(&[Right::SegMapR]);
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or("quota-state")?;
        let mut grants = 0u32;
        let mut last = Handle::ZERO;
        loop {
            match state.derive_capability_to_holder(caller, IMAGE_CAP_HANDLE, rights, domain) {
                Ok(cap) => {
                    grants += 1;
                    last = cap;
                }
                Err(DeriveError::CapacityExceeded) => break,
                Err(_) => return Err("quota-derive"),
            }
        }
        let space = state.space_of(domain);
        if grants == 0 || state.space_capability_count(space) != MAX_CAPABILITIES_PER_SPACE {
            return Err("quota-fill");
        }
        if state
            .derive_capability_to_holder(caller, IMAGE_CAP_HANDLE, rights, domain)
            .is_ok()
        {
            return Err("quota-full-accepted");
        }
        let extra = state
            .derive_capability(caller, IMAGE_CAP_HANDLE, rights)
            .map_err(|_| "quota-isolation")?;
        state
            .drop_capability(caller, extra)
            .map_err(|_| "quota-cleanup")?;
        state
            .drop_capability(domain, last)
            .map_err(|_| "quota-drop")?;
        state
            .derive_capability_to_holder(caller, IMAGE_CAP_HANDLE, rights, domain)
            .map_err(|_| "quota-recover")?;
        Ok((1, 1, 1))
    })
}

/// STAB-4c：在 guest 内验证单域 Task 配额、跨域隔离与线程退出后恢复。
///
/// 新建一个独立 Task 域并用 `thread_create` 填满；只由 `shootdown-probe`
/// 镜像调用，普通镜像不编译。
#[cfg(feature = "shootdown-probe")]
pub fn probe_task_quota(caller: u32) -> Result<(u32, u32, u32), &'static str> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or("task-quota-state")?;
        let domain = (2..MAX_TASKS as u32)
            .find(|id| state.tasks.find(*id).is_none())
            .ok_or("task-quota-id")?;
        state.create_task(domain).map_err(|_| "task-quota-domain")?;
        let mut threads = [0u32; MAX_TASKS];
        let mut count = 0usize;
        loop {
            if count >= MAX_TASKS {
                return Err("task-quota-fill");
            }
            match state.thread_create(domain, 0x1000, 0x2000) {
                Ok(thread) => {
                    threads[count] = thread;
                    count += 1;
                }
                Err(ThreadError::CapacityExceeded) => break,
                Err(_) => return Err("task-quota-create"),
            }
        }
        if count + 1 != MAX_TASKS_PER_SPACE
            || state.space_task_count(state.space_of(domain)) != MAX_TASKS_PER_SPACE
        {
            return Err("task-quota-fill");
        }
        if state.thread_create(domain, 0x1000, 0x2000).is_ok() {
            return Err("task-quota-full-accepted");
        }
        // 另一域（init）仍可创建线程。
        let other = state
            .thread_create(caller, 0x1000, 0x2000)
            .map_err(|_| "task-quota-isolation")?;
        state
            .destroy_task(other)
            .map_err(|_| "task-quota-cleanup")?;
        // 一个线程退出后同域恢复准入。
        state
            .destroy_task(threads[0])
            .map_err(|_| "task-quota-drop")?;
        if state.space_task_count(state.space_of(domain)) != MAX_TASKS_PER_SPACE - 1 {
            return Err("task-quota-reconcile");
        }
        state
            .thread_create(domain, 0x1000, 0x2000)
            .map_err(|_| "task-quota-recover")?;
        Ok((1, 1, 1))
    })
}

/// STAB-4e：在 guest 内验证单域 IPC 队列配额、跨域隔离与出队后恢复。
///
/// 只由 `shootdown-probe` 镜像调用；用两个独立能力空间（`init` 域与一个自建的新
/// Task 域），不改变普通镜像。
#[cfg(feature = "shootdown-probe")]
pub fn probe_queue_quota(caller: u32) -> Result<(u32, u32, u32), &'static str> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or("queue-quota-state")?;
        // 接收方取自已存在的、自成一域的 Task：`task_create` 路径建的 Task 其
        // Process 的 `cap_space` 为自身 id，故 `space_of` 取自身 id 而与 `init` 域不同。
        // 该域不持有其它能力，余额充足。
        let receiver = (2..MAX_TASKS as u32)
            .find(|id| state.tasks.find(*id).is_some() && state.space_of(*id) == *id)
            .ok_or("queue-quota-id")?;
        let sender = caller;
        if state.space_of(sender) == state.space_of(receiver) {
            return Err("queue-quota-same-space");
        }
        // 发送方域持有一条指向接收方的 `TaskSend` 能力。
        let send_cap = state
            .mint_root_capability(sender, Rights::from_rights(&[Right::TaskSend]), {
                ObjectRef::Task(receiver)
            })
            .map_err(|_| "queue-quota-cap")?;
        // 填满本域额度。
        for index in 0..MAX_QUEUED_MESSAGES_PER_SPACE {
            if state
                .send_message(sender, receiver, send_cap, index as u64)
                .is_err()
            {
                return Err("queue-quota-fill");
            }
        }
        if state.space_queued_messages(state.space_of(sender)) != MAX_QUEUED_MESSAGES_PER_SPACE {
            return Err("queue-quota-count");
        }
        // 本域额度已满：拒绝，且不写入任何状态。
        let before = state.ipc.count;
        if state
            .send_message(sender, receiver, send_cap, 0xffff)
            .is_ok()
        {
            return Err("queue-quota-full-accepted");
        }
        if state.ipc.count != before {
            return Err("queue-quota-mutated");
        }
        // 另一域（接收方所在域）仍可发送：单域耗尽不拖垮其它域。
        // 接收方域铸造一条指向发送方的 `TaskSend`（该域余额充足）。
        let other_cap = state
            .mint_root_capability(receiver, Rights::from_rights(&[Right::TaskSend]), {
                ObjectRef::Task(sender)
            })
            .map_err(|_| "queue-quota-other-cap")?;
        if state.send_message(receiver, sender, other_cap, 1).is_err() {
            return Err("queue-quota-isolation");
        }
        // 接收方取走一条后，本域恢复准入（占用按发送方归属对账）。
        state
            .receive_message(receiver)
            .map_err(|_| "queue-quota-receive")?;
        if state.space_queued_messages(state.space_of(sender)) != MAX_QUEUED_MESSAGES_PER_SPACE - 1
        {
            return Err("queue-quota-reconcile");
        }
        if state
            .send_message(sender, receiver, send_cap, 0xfffe)
            .is_err()
        {
            return Err("queue-quota-recover");
        }
        Ok((1, 1, 1))
    })
}

/// S2-D4：见证用——活动 Capability 槽位数。
pub fn live_cap_count() -> usize {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .map(|state| state.slots.live_count())
            .unwrap_or(0)
    })
}

/// 阶段 5 容量水位。Segment 表复用已死亡槽位，`segment_slots` 仍记录分配过的表槽高水位；
/// Audit 只追加，`audit_used` 同样是高水位。Capability 与消息队列可回收，单独记录峰值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapacityUsage {
    pub cap_live: usize,
    pub cap_peak: usize,
    pub cap_limit: usize,
    pub segment_slots: usize,
    pub segment_limit: usize,
    pub message_queued: usize,
    pub message_peak: usize,
    pub message_limit: usize,
    pub audit_used: usize,
    pub audit_limit: usize,
}

pub fn capacity_usage() -> Option<CapacityUsage> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref().map(|state| CapacityUsage {
            cap_live: state.slots.live_count(),
            cap_peak: state.slots.peak_live,
            cap_limit: MAX_CAPABILITY_SLOTS,
            segment_slots: state.segment_count,
            segment_limit: MAX_SEGMENT_OBJECTS,
            message_queued: state.ipc.count,
            message_peak: state.ipc.peak_count,
            message_limit: MAX_MESSAGES,
            audit_used: state.audit.count,
            audit_limit: MAX_AUDIT_EVENTS,
        })
    })
}

/// S2-D2：全局 `cap_derive`（§4.4）。
pub fn derive_capability(
    caller: u32,
    parent: Handle,
    rights: Rights,
) -> Result<Handle, DeriveError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.derive_capability(caller, parent, rights),
        None => Err(DeriveError::CapacityExceeded),
    })
}

/// SPEC-081：全局 `ns_create`（§11.2）。
pub fn ns_create(caller: u32) -> Result<Handle, NsError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.ns_create(caller),
        None => Err(NsError::InvalidCaller),
    })
}

/// DG-5-4b-3c：全局 `group_create`。
pub fn group_create(caller: u32) -> Result<Handle, GroupOpError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.group_create(caller),
        None => Err(GroupOpError::Auth(AuthError::NotInstalled)),
    })
}

/// DG-5-4b-3c：全局 `group_join`。
pub fn group_join(caller: u32, group_cap: Handle, task_cap: Handle) -> Result<(), GroupOpError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.group_join(caller, group_cap, task_cap),
        None => Err(GroupOpError::Auth(AuthError::NotInstalled)),
    })
}

/// DG-5-4b-3c：全局 `group_destroy`（`root_of` 由调度层提供成员根）。
pub fn group_destroy(
    caller: u32,
    group_cap: Handle,
    root_of: impl Fn(u32) -> Option<u64>,
    phys_offset: u64,
) -> Result<GroupDestroyed, GroupOpError> {
    with_state_deferred(|state| state.group_destroy(caller, group_cap, root_of, phys_offset))
        .unwrap_or(Err(GroupOpError::Auth(AuthError::NotInstalled)))
}

/// SPEC-081：全局 `ns_bind`（§11.3）。
pub fn ns_bind(caller: u32, ns_cap: Handle, path: Path, cap: Handle) -> Result<(), NsError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.ns_bind(caller, ns_cap, path, cap),
        None => Err(NsError::InvalidCaller),
    })
}

/// SPEC-081：全局 `ns_unbind`（§11.4）。
pub fn ns_unbind(caller: u32, ns_cap: Handle, path: Path) -> Result<Handle, NsError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.ns_unbind(caller, ns_cap, path),
        None => Err(NsError::InvalidCaller),
    })
}

/// SPEC-081：全局 `ns_mount`（§11.5）。
pub fn ns_mount(
    caller: u32,
    destination_cap: Handle,
    path: Path,
    source_cap: Handle,
) -> Result<(), NsError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.ns_mount(caller, destination_cap, path, source_cap),
        None => Err(NsError::InvalidCaller),
    })
}

/// SPEC-081：全局 `ns_unmount`（§11.6）。
pub fn ns_unmount(caller: u32, ns_cap: Handle, path: Path) -> Result<(), NsError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.ns_unmount(caller, ns_cap, path),
        None => Err(NsError::InvalidCaller),
    })
}

/// SPEC-081：全局 `ns_resolve`（§11.7）。
pub fn ns_resolve(
    caller: u32,
    ns_cap: Handle,
    path: Path,
    requested_rights: Rights,
) -> Result<Handle, NsError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.ns_resolve(caller, ns_cap, path, requested_rights),
        None => Err(NsError::InvalidCaller),
    })
}

/// SPEC-081：全局 `ns_destroy`（§11.8）。
pub fn ns_destroy(caller: u32, ns_cap: Handle) -> Result<(), NsError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.ns_destroy(caller, ns_cap),
        None => Err(NsError::InvalidCaller),
    })
}

/// SPEC-081：记录一次「用户传入的路径文本非法」（`Path::parse` 在 syscall 层失败）。
///
/// 抽象状态不变（§6.2），只计一次实现层观测。
pub fn note_ns_invalid_path() {
    BOOTSTRAP_STATE.with_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.ns_rejects.invalid_path += 1;
        }
    });
}

/// SPEC-082：全局 `time_now`（§10.1；未安装时 `None`）。
pub fn time_now() -> Option<Instant> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().map(|state| state.time_now()))
}

impl BootstrapState {
    /// DG-3：当前上下文的审计域——本 CPU 正在服务/被中断的 Task 的能力空间。
    ///
    /// 内核上下文与越界/未知 id 归 `KERNEL_ACTOR`（域 0，不受域预算限制）。
    /// 中断发生在用户 syscall 内时沿用被中断任务的域；该简化在 DG-3 契约登记。
    fn audit_domain(&self) -> u32 {
        #[cfg(test)]
        if let Some(domain) = test_audit_domain() {
            return domain;
        }
        let task = crate::cpu::local::current_task();
        if task == 0 {
            return KERNEL_ACTOR;
        }
        let space = self.space_of(task);
        if (space as usize) < MAX_TASKS {
            space
        } else {
            KERNEL_ACTOR
        }
    }

    /// DG-3：按当前审计域做容量预检（域预算 + 全局保留）。
    ///
    /// 存在内核预留（prepared fork 事务）时只按全局上限预检：预留已覆盖该事务
    /// 的追加，取消/回收路径不得被用户域预算或内核保留拒绝。
    fn audit_can_append(&self, count: usize) -> bool {
        if self.audit.reserved != 0 {
            return self.audit.can_append(count);
        }
        self.audit.can_append_for(self.audit_domain(), count)
    }

    /// DG-3：按当前审计域追加并记账。
    fn audit_append(&mut self, event: AuditEvent) {
        let domain = self.audit_domain();
        self.audit.append_for(domain, event);
    }

    /// DG-3：内核回收/取消事务的审计预检——只受全局 fail-stop 上限。
    /// 这些事件由预留或内核清理产生，不得被用户域预算/内核保留阻塞。
    fn audit_can_append_kernel(&self, count: usize) -> bool {
        self.audit.can_append(count)
    }

    /// DG-3：内核回收/取消事务的追加，记入内核域 0。
    fn audit_append_kernel(&mut self, event: AuditEvent) {
        self.audit.append_for(KERNEL_ACTOR, event);
    }

    /// M15b-2：Task 的能力空间代表（同 Process 的线程共享 leader 的 holder）。
    pub fn space_of(&self, task_id: u32) -> u32 {
        self.tasks
            .find(task_id)
            .and_then(|task| task.process)
            .and_then(|process_id| self.processes.find(process_id))
            .map(|process| process.cap_space)
            .unwrap_or(task_id)
    }

    /// STAB-4a：该能力空间的 live Task 数。含 leader、线程与共享 `cap_space` 的
    /// fork 子；尚无 Process 的用户创建 Task 记到创建者所在域。用于准入与退出后
    /// 对账，不维护独立计数器，避免漂移。
    pub fn space_task_count(&self, space: u32) -> usize {
        self.tasks
            .entries
            .iter()
            .flatten()
            .filter(|task| self.tasks.is_live(task.id) && self.task_in_space(task, space))
            .count()
    }

    fn task_in_space(&self, task: &TaskRecord, space: u32) -> bool {
        if let Some(process) = task.process.and_then(|id| self.processes.find(id)) {
            return process.cap_space == space;
        }
        task.creator != KERNEL_ACTOR
            && self
                .tasks
                .find(task.creator)
                .is_some_and(|creator| self.space_of(creator.id) == space)
    }

    /// STAB-4a：该能力空间持有的活动 Capability 位置数（只看 `HeldBy*`）。
    ///
    /// 消息与 Namespace 容器、内核 actor 持有项不计入用户域；跨域共享的容器
    /// 归属留给后续 DG-3 切片。
    pub fn space_capability_count(&self, space: u32) -> usize {
        self.positions
            .entries
            .iter()
            .flatten()
            .filter(|position| {
                position
                    .location
                    .holder_id()
                    .is_some_and(|holder| self.space_of(holder) == space)
            })
            .count()
    }

    fn space_capability_headroom(&self, holder: u32) -> bool {
        let space = self.space_of(holder);
        self.space_capability_count(space) < MAX_CAPABILITIES_PER_SPACE
    }

    /// STAB-4e：该能力空间当前占用的全局 IPC 队列槽位数。
    ///
    /// 由队列条目**现算**，不维护独立计数器：归属快照写在每条消息上，消息被接收
    /// 或随接收方销毁被清理后计数立即下降，故不会与实际队列状态漂移。
    ///
    /// 只数**排队**消息：直投（接收者已阻塞于 `recv`）不占队列槽位。
    pub fn space_queued_messages(&self, space: u32) -> usize {
        self.ipc.entries[..self.ipc.count]
            .iter()
            .flatten()
            .filter(|message| message.sender_space == space)
            .count()
    }

    /// STAB-4e：发送方域的队列余额是否够再排一条。
    ///
    /// 内核域（`KERNEL_ACTOR` 发送的事件）不受每域上限约束，只受全局槽位限制——
    /// 否则用户域的额度决策会阻断内核事件投递。
    fn queued_message_headroom(&self, sender: u32) -> bool {
        if sender == KERNEL_ACTOR {
            return true;
        }
        self.space_queued_messages(self.space_of(sender)) < MAX_QUEUED_MESSAGES_PER_SPACE
    }

    /// STAB-4d：Task 的资源域。有 Process 时取 `cap_space`；没有 Process 的
    /// 用户创建 Task 记到创建者域；内核创建路径以自身 id 成域。
    pub fn task_domain(&self, task_id: u32) -> u32 {
        let task = self.tasks.find(task_id);
        if let Some(process) = task
            .and_then(|t| t.process)
            .and_then(|id| self.processes.find(id))
        {
            return process.cap_space;
        }
        match task {
            Some(task)
                if task.creator != KERNEL_ACTOR && self.tasks.find(task.creator).is_some() =>
            {
                self.space_of(task.creator)
            }
            _ => task_id,
        }
    }

    /// STAB-4d：该域的 `TaskVspace` 条目总数（每 Task 每页一条）。
    pub fn space_mapped_pages(&self, space: u32) -> usize {
        let mut pages = 0;
        self.vspace.for_each_entry(|entry| {
            if self.task_domain(entry.task_id.get()) == space {
                pages += 1;
            }
        });
        pages
    }

    fn mapped_page_headroom(&self, space: u32, pages: usize) -> bool {
        self.space_mapped_pages(space).saturating_add(pages) <= MAX_MAPPED_PAGES_PER_SPACE
    }

    /// STAB-4f：该域拥有的活跃 Segment 物理帧总数。
    ///
    /// 由段表**现算**，归属取创建时快照的 `owner_space`；段销毁后立即下降，
    /// 不维护独立计数器。内核域（`KERNEL_ACTOR`）的段不参与每域上限。
    pub fn space_segment_frames(&self, space: u32) -> usize {
        (0..self.segment_count)
            .filter_map(|index| {
                self.segment_at_property(index, |segment| {
                    (segment.active && segment.owner_space == space).then(|| segment.frame_count())
                })
                .flatten()
            })
            .sum()
    }

    /// P4（7.1-R）：域 id 复用状态。旧 incarnation 仍有计费残留，或仍有现存
    /// Process 以该 id 为 cap_space 时，不得把该编号复用为新任务/fork/线程 id。
    fn domain_id_busy(&self, space: u32) -> bool {
        space != KERNEL_ACTOR
            && (self
                .processes
                .entries
                .iter()
                .flatten()
                .any(|p| p.cap_space == space)
                || self.space_segment_frames(space) > 0
                || self.space_mapped_pages(space) > 0
                || self.space_queued_messages(space) > 0
                || self.space_capability_count(space) > 0
                || crate::frames::table_frames_for_space(space).unwrap_or(0) > 0)
    }

    /// P3（7.1-R）：槽位被释放/复用后两种 exec 掩码必须同时清零，
    /// 避免暂存位残留把新段误判为不可回收的暂存段。两种掩码均为位图数组。
    fn clear_segment_slot_marks(&mut self, index: usize) {
        self.private_exec_segments.clear(index);
        self.exec_staged.clear(index);
        debug_assert!(self.exec_slot_masks_consistent());
    }

    /// P3 包含关系断言：暂存段集合必须是私有 exec 段集合的子集。
    fn exec_slot_masks_consistent(&self) -> bool {
        self.exec_staged.is_subset_of(&self.private_exec_segments)
    }

    /// P3 观测：当前启用页数与存活/退役槽数（宿主测试与 P6 快照）。
    #[cfg(any(test, feature = "r1-p6-probe"))]
    pub(crate) fn segment_pool_stats(&self) -> (usize, usize, usize) {
        (
            SEGMENT_POOL.live_count(&self.segments),
            SEGMENT_POOL.pages_in_use(&self.segments),
            SEGMENT_POOL.retired_slots(&self.segments),
        )
    }

    /// P6 只读快照：审计预留计数。
    #[cfg(feature = "r1-p6-probe")]
    pub fn audit_reserved_len(&self) -> usize {
        self.audit.reserved
    }

    fn segment_frame_headroom(&self, space: u32, pages: usize) -> bool {
        space == KERNEL_ACTOR
            || self.space_segment_frames(space).saturating_add(pages)
                <= MAX_SEGMENT_FRAMES_PER_SPACE
    }

    fn space_task_headroom(&self, space: u32) -> bool {
        self.space_task_count(space) < MAX_TASKS_PER_SPACE
    }

    pub fn resolve_user_handle(&self, task: u32, local: Handle) -> Handle {
        self.fork_views.resolve(self.space_of(task), local)
    }

    pub fn expose_user_handle(&mut self, task: u32, token: Handle) -> Handle {
        let space = self.space_of(task);
        let slots = &self.slots;
        self.fork_views.expose(space, token, |handle| {
            slots.check(handle) == SlotState::Live
        })
    }

    pub fn process_identity(&self, caller: u32, selector: u64) -> Option<u32> {
        if selector > 1 || !self.tasks.is_live(caller) {
            return None;
        }
        let process = self
            .process_of(caller)
            .and_then(|id| self.processes.find(id));
        let leader = process.map_or(caller, |p| p.leader);
        if selector == 0 {
            return Some(leader);
        }
        if let Some(process) = process {
            if let Some(parent) = process.parent.and_then(|id| self.processes.find(id)) {
                return Some(parent.leader);
            }
            if process.forked {
                return Some(INIT_TASK_ID);
            }
        }
        let creator = self
            .tasks
            .find(leader)
            .map(|t| t.creator)
            .unwrap_or(KERNEL_ACTOR);
        Some(if creator == KERNEL_ACTOR || creator == leader {
            0
        } else {
            self.process_of(creator)
                .and_then(|id| self.processes.find(id))
                .map_or(creator, |p| p.leader)
        })
    }

    pub fn can_notify(&self, caller: u32, target: u32) -> bool {
        if self.task_cookie(caller).is_none() || self.task_cookie(target).is_none() {
            return false;
        }
        if caller == target {
            return true;
        }
        let group = |task| {
            self.process_of(task)
                .and_then(|id| self.processes.find(id))
                .map(|p| p.upcall_group)
        };
        if group(caller).is_some() && group(caller) == group(target) {
            return true;
        }
        for slot in 0..MAX_CAPABILITY_SLOTS {
            if let Some(record) = self.records.get_index(slot)
                && record.target == ObjectRef::Task(target)
                && self
                    .authorize(caller, record.handle, Right::TaskDestroy)
                    .is_ok()
            {
                return true;
            }
        }
        self.capabilities.iter().any(|cap| {
            cap.object.target() == ObjectRef::Task(target)
                && self
                    .authorize(caller, cap.handle, Right::TaskDestroy)
                    .is_ok()
        })
    }

    pub fn task_cookie(&self, task: u32) -> Option<u64> {
        self.tasks
            .find(task)
            .filter(|_| self.tasks.is_live(task))
            .map(|t| (u64::from(t.generation) << 32) | u64::from(t.id))
    }

    pub fn task_self_capability(&mut self, task: u32) -> Result<Handle, AuthError> {
        let cap = self
            .tasks
            .find(task)
            .filter(|_| self.tasks.is_live(task))
            .ok_or(AuthError::TargetDead)?
            .self_cap;
        if !cap.is_zero() {
            return self.authorize(task, cap, Right::TaskSend);
        }
        self.mint_thread_self_cap(task)
            .map_err(|_| AuthError::NoSuchCapability)
    }

    fn orphan_children(&mut self, parent: u32) {
        let mut reap = [0u32; MAX_PROCESSES];
        let mut count = 0;
        for child in self.processes.entries.iter_mut().flatten() {
            if child.parent != Some(parent) {
                continue;
            }
            child.parent = None;
            child.waiters = 0;
            child.waiter_count = 0;
            if child.thread_count == 0 {
                reap[count] = child.id;
                count += 1;
            }
        }
        for id in reap[..count].iter().copied() {
            self.processes.remove(id);
        }
    }

    fn fork_cap_count(&self, caller: u32) -> (usize, usize) {
        let space = self.space_of(caller);
        let mut count = 0;
        let mut self_caps = 0;
        for position in self.positions.entries.iter().flatten() {
            if position.location == CapabilityLocation::HeldByTask(space) {
                count += 1;
                self_caps += usize::from(
                    self.tasks
                        .find(caller)
                        .is_some_and(|task| task.self_cap == position.handle),
                );
            }
        }
        (count, self_caps)
    }

    /// Kernel-only controlled clone. Ordinary user derive retains its Derive check.
    fn inherit_fork_token(&mut self, source: Handle, child: u32) -> Result<Handle, ThreadError> {
        let rights = self
            .rights_of(source)
            .ok_or(ThreadError::CapacityExceeded)?;
        let target = self
            .target_of(source)
            .ok_or(ThreadError::CapacityExceeded)?;
        let (cap_id, handle) = self
            .allocate_capability_slot(None)
            .ok_or(ThreadError::CapacityExceeded)?;
        let record = self
            .records
            .insert(CapabilityRecord {
                handle,
                cap_id,
                parent: Some(source),
                holder: child,
                rights,
                target,
                target_generation: self.cap_target_generation(source).unwrap_or(0),
                created_at: self.audit.count as u32,
            })
            .map_err(|_| ThreadError::CapacityExceeded)?;
        self.positions
            .register(handle, child)
            .map_err(|_| ThreadError::CapacityExceeded)?;
        self.append_capability_history(record);
        self.audit_append(AuditEvent::CapabilityForkInherited {
            cap: handle,
            source,
            child,
        });
        Ok(handle)
    }

    /// Wait-only fixture setup; production fork establishes this relation itself.
    #[cfg(test)]
    fn set_fixture_parent(&mut self, child_process: u32, parent_process: u32) -> bool {
        let Some(_) = self.processes.find(parent_process) else {
            return false;
        };
        let Some(child) = self.processes.find_mut(child_process) else {
            return false;
        };
        child.parent = Some(parent_process);
        true
    }

    pub fn process_parent(&self, process_id: u32) -> Option<u32> {
        self.processes.find(process_id).and_then(|p| p.parent)
    }

    pub fn process_exit_status(&self, process_id: u32) -> Option<ProcessExit> {
        self.processes.find(process_id).and_then(|p| p.exit_status)
    }

    /// 线程/fork专用槽位分配；Dead且不再支撑waitable zombie时才可复用。
    ///
    /// `thread_create` 与 `task_create` 都可在正常 id 用尽时回收 Dead 槽；
    /// 仅有存活/等待者槽位时仍保持“表满 → ENOSPC”的负例语义。
    fn ensure_thread_slot(&mut self) -> Option<u32> {
        for id in (INIT_TASK_ID + 1)..MAX_TASKS as u32 {
            if self.tasks.find(id).is_none() && !self.domain_id_busy(id) {
                return Some(id);
            }
        }
        // 优先复用没有 cap 引用且域无残留的 Dead 记录；其它旧 token 依 incarnation 保持 stale。
        let mut fallback = None;
        for index in 0..self.tasks.count {
            let Some(task) = self.tasks.entries[index] else {
                continue;
            };
            if task.status != TaskStatus::Dead
                || self
                    .processes
                    .entries
                    .iter()
                    .flatten()
                    .any(|p| p.leader == task.id && p.thread_count == 0)
                || self.domain_id_busy(task.id)
            {
                continue;
            }
            if !self.cap_targets_task(task.id) {
                self.tasks.remove(task.id);
                crate::quota::retire_domain(task.id);
                return Some(task.id);
            }
            fallback.get_or_insert(task.id);
        }
        let dead = fallback?;
        self.tasks.remove(dead);
        crate::quota::retire_domain(dead);
        Some(dead)
    }

    /// 可复用的 Dead Task 槽：没有 Process 僵尸等待者且不被任何 live cap 指向优先；
    /// 若全部仍被旧 token 指向，退而选最小 Dead 槽（旧 token 随 incarnation 失效）。
    fn reclaimable_dead_task(&self) -> Option<u32> {
        let mut fallback = None;
        for index in 0..self.tasks.count {
            let Some(task) = self.tasks.entries[index] else {
                continue;
            };
            if task.status != TaskStatus::Dead {
                continue;
            }
            if self
                .processes
                .entries
                .iter()
                .flatten()
                .any(|p| p.leader == task.id && p.thread_count == 0)
                || self.domain_id_busy(task.id)
            {
                continue;
            }
            if !self.cap_targets_task(task.id) {
                return Some(task.id);
            }
            fallback.get_or_insert(task.id);
        }
        fallback
    }

    fn cap_targets_task(&self, task_id: u32) -> bool {
        (0..MAX_CAPABILITY_SLOTS).any(|index| {
            self.records
                .get_index(index)
                .is_some_and(|record| record.target == ObjectRef::Task(task_id))
        })
    }

    /// M15b-2b：创建新 incarnation；物理编号复用不删除旧 token 或其所在容器。
    fn create_task_record(&mut self, task_id: u32, entry: u64) -> Result<(), TaskError> {
        self.tasks.create_with_entry(task_id, entry)
    }

    /// M15b-2：用户态线程创建（共享调用者的 Process/能力空间/地址空间）。
    pub fn thread_create(
        &mut self,
        caller: u32,
        entry: u64,
        stack_top: u64,
    ) -> Result<u32, ThreadError> {
        self.thread_create_inner(caller, entry, stack_top, false)
    }

    fn thread_create_inner(
        &mut self,
        caller: u32,
        entry: u64,
        stack_top: u64,
        gated: bool,
    ) -> Result<u32, ThreadError> {
        if self.task_is_gated(caller) && !gated {
            return Err(ThreadError::Busy);
        }
        if !self.tasks.is_live(caller) {
            return Err(ThreadError::InvalidCaller);
        }
        if self.has_prepared_child(self.vspace_owner(caller)) {
            return Err(ThreadError::Busy);
        }
        if entry == 0 {
            return Err(ThreadError::InvalidEntry);
        }
        // 用户栈必须 16 对齐、非空且位于低半区。
        if stack_top < 0x1000 || stack_top & 0x7 != 0 || stack_top >> 47 != 0 {
            return Err(ThreadError::InvalidStack);
        }
        if !self.audit_can_append(4) {
            return Err(ThreadError::AuditFull);
        }
        if !self.space_task_headroom(self.space_of(caller)) {
            return Err(ThreadError::CapacityExceeded);
        }
        let new_id = self
            .ensure_thread_slot()
            .ok_or(ThreadError::CapacityExceeded)?;
        let process = match self.process_of(caller) {
            Some(process) => process,
            None => {
                let process = self
                    .create_process(caller)
                    .ok_or(ThreadError::CapacityExceeded)?;
                let _ = self.attach_thread_inner(process, caller, gated);
                process
            }
        };
        if self.create_task_record(new_id, entry).is_err() {
            return Err(ThreadError::CapacityExceeded);
        }
        let root_ns = self
            .tasks
            .find(caller)
            .map(|t| t.root_ns_cap)
            .unwrap_or(Handle::ZERO);
        if let Some(task) = self.tasks.find_mut(new_id) {
            task.creator = caller;
            task.root_ns_cap = root_ns;
        }
        if !self.attach_thread_inner(process, new_id, gated) {
            let _ = self.tasks.remove(new_id);
            return Err(ThreadError::CapacityExceeded);
        }
        self.audit_append(AuditEvent::TaskCreated {
            task_id: new_id,
            generation: self.tasks.find(new_id).expect("created task").generation,
        });
        Ok(new_id)
    }

    /// M15b-2：为新线程铸造自毁用的 Task cap（落在 Process 能力空间）。
    pub fn mint_thread_self_cap(&mut self, thread: u32) -> Result<Handle, ThreadError> {
        let cap = self
            .mint_root_capability(thread, MANAGER_TASK_RIGHTS, ObjectRef::Task(thread))
            .map_err(|_| ThreadError::CapacityExceeded)?;
        self.tasks
            .find_mut(thread)
            .ok_or(ThreadError::InvalidCaller)?
            .self_cap = cap;
        self.audit_append(AuditEvent::CapabilityMinted {
            cap,
            holder: self.space_of(thread),
        });
        Ok(cap)
    }

    /// Unpublished thread rollback must detach membership before removing the
    /// Task record, and retire only the freshly minted self root.
    pub fn thread_abort(&mut self, thread: u32) {
        let Some(task) = self.tasks.find(thread).copied() else {
            return;
        };
        if !task.self_cap.is_zero() && self.holder_of(task.self_cap) == Some(self.space_of(thread))
        {
            self.drop_capability(thread, task.self_cap)
                .expect("thread rollback audit preflight");
        }
        self.detach_thread(thread);
        self.audit_append(AuditEvent::TaskDestroyed {
            task_id: thread,
            generation: task.generation,
        });
        self.tasks.remove(thread);
    }

    /// M15b：建立一个 Process（内部 API；用户态线程创建在后续切片接线）。
    pub fn create_process(&mut self, creator: u32) -> Option<u32> {
        let id = self.processes.next_id();
        self.processes
            .insert(Process {
                id,
                creator,
                leader: creator,
                cap_space: creator,
                upcall_group: (self
                    .tasks
                    .find(creator)
                    .map_or(self.tasks.next_generation, |task| {
                        u64::from(task.generation)
                    })
                    << 32)
                    | u64::from(creator),
                parent: None,
                forked: false,
                exit_status: None,
                waiters: 0,
                waiter_count: 0,
                threads: 0,
                thread_count: 0,
                exit: None,
            })
            .then_some(id)
    }

    /// M15b：把一个 Task 挂到 Process；同一 Process 至多 MAX_TASKS 个线程。
    pub fn attach_thread(&mut self, process_id: u32, task_id: u32) -> bool {
        self.attach_thread_inner(process_id, task_id, false)
    }

    fn attach_thread_inner(&mut self, process_id: u32, task_id: u32, gated: bool) -> bool {
        if self.tasks.find(task_id).is_none() {
            return false;
        }
        if !gated
            && self.processes.find(process_id).is_some_and(|process| {
                (1..MAX_TASKS as u32)
                    .any(|id| process.threads & (1 << id) != 0 && self.task_is_gated(id))
            })
        {
            return false;
        }
        let Some(process) = self.processes.find_mut(process_id) else {
            return false;
        };
        if task_id == 0 || task_id > 31 {
            return false;
        }
        let bit = 1u32 << task_id;
        if process.threads & bit != 0 {
            return true;
        }
        process.threads |= bit;
        process.thread_count += 1;
        if let Some(task) = self.tasks.find_mut(task_id) {
            task.process = Some(process_id);
        }
        true
    }

    /// M15b：从 Process 摘除 Task；最后一个线程离开时删除 Process。
    fn detach_thread(&mut self, task_id: u32) {
        let Some(process_id) = self
            .tasks
            .find_mut(task_id)
            .and_then(|task| task.process.take())
        else {
            return;
        };
        let mut remove_process = false;
        if let Some(process) = self.processes.find_mut(process_id)
            && task_id > 0
            && task_id <= 31
        {
            let bit = 1u32 << task_id;
            if process.threads & bit != 0 {
                process.threads &= !bit;
                process.thread_count = process.thread_count.saturating_sub(1);
            }
            // M17b：fork 子进程保留僵尸 Process（parent 存在），直到 wait4 回收；
            // 无父进程的普通 Task 最后一个线程离开即删除。
            remove_process = process.thread_count == 0 && process.parent.is_none();
        }
        if remove_process {
            self.orphan_children(process_id);
            let _ = self.processes.remove(process_id);
        }
    }

    /// M16b-3：记录 clone 的 child_tid（线程退出时清零并唤醒）。
    pub fn set_clear_child_tid(&mut self, task_id: u32, addr: u64) {
        if let Some(task) = self.tasks.find_mut(task_id) {
            task.clear_child_tid = addr;
        }
    }

    pub fn clear_child_tid(&self, task_id: u32) -> u64 {
        self.tasks
            .find(task_id)
            .map(|task| task.clear_child_tid)
            .unwrap_or(0)
    }

    /// M16b：Task 是否为非 leader 线程（共享地址空间，退出不拆 root）。
    pub fn task_is_thread(&self, task_id: u32) -> bool {
        self.tasks
            .find(task_id)
            .and_then(|task| task.process)
            .and_then(|process| self.processes.find(process))
            .is_some_and(|process| process.leader != task_id)
    }

    pub fn process_leader(&self, process_id: u32) -> Option<u32> {
        self.processes
            .find(process_id)
            .map(|process| process.leader)
    }

    /// M17b：子进程退出，设置状态并唤醒等待者。
    /// M17b：该 Task 的一个映射段 id（COW 帧归属；无映射返回 None）。
    /// M17c：拆掉当前任务的全部用户映射（exec 用；不销毁任务）。
    pub fn exec_teardown(
        &mut self,
        caller: u32,
        root: u64,
        phys_offset: u64,
    ) -> Result<(), TaskError> {
        let map = |phys: u64| crate::mem::phys_to_virt(phys, phys_offset);
        while let Some(entry_va) = self.vspace.first_mapping(caller) {
            // STAB-1c：旧 root 的帧只在本 CPU 换根后归还，但兄弟 CPU 的翻译
            // 必须先确认失效。
            match unmap_leaf_confirmed(root, entry_va, map, FreedRelease::CpuDeferred) {
                Ok(()) | Err(crate::vspace::VspaceError::BadRoot) => {}
                Err(_) => return Err(TaskError::NoSuchTask),
            }
            let _ = self.vspace.remove(caller, entry_va);
        }
        Ok(())
    }

    /// Prefer a contiguous run. Exclusive BootstrapState access keeps the
    /// selected slots stable until filling or rollback, without reservations.
    fn exec_frame_slots(&self, pages: usize) -> Option<ExternalSlots> {
        if pages == 0 || pages > MAX_EXEC_IMAGE_FRAMES {
            return None;
        }
        let mut words = [0u64; crate::frames::MAX_FRAME_OWNERS.div_ceil(64)];
        let mut selected = 0;
        let mut run = 0;
        for index in MAX_BOOT_SERVICE_FRAMES..MAX_EXTERNAL_FRAMES {
            if EXTERNAL_FRAME_ARENA
                .get(self.external_frames, index)
                .is_some()
            {
                run = 0;
                continue;
            }
            run += 1;
            if run == pages {
                return Some(ExternalSlots::Run(index + 1 - pages));
            }
            if selected < pages {
                let offset = index - MAX_BOOT_SERVICE_FRAMES;
                words[offset / 64] |= 1 << (offset % 64);
                selected += 1;
            }
        }
        (selected == pages).then_some(ExternalSlots::Scattered(words))
    }

    /// Stage an exec image in a private Segment; no user receives its root cap.
    pub fn allocate_exec_segment(
        &mut self,
        pages: usize,
        offset: u64,
    ) -> Result<(u32, SegmentFrames), MemsegError> {
        if pages == 0 || pages > MAX_EXEC_IMAGE_FRAMES {
            return Err(MemsegError::CapacityExceeded);
        }
        if !self.audit_can_append(4 + 2 * self.private_exec_segments.count()) {
            return Err(MemsegError::AuditFull);
        }
        let id = self
            .alloc_segment_slot()
            .ok_or(MemsegError::CapacityExceeded)?;
        let slot = (1..MAX_CAPABILITY_SLOTS as u32)
            .find(|slot| {
                !(INTERNAL_TASK_ROOT_SLOT_BASE
                    ..INTERNAL_TASK_ROOT_SLOT_BASE + INTERNAL_TASK_ROOT_SLOT_COUNT)
                    .contains(slot)
                    && self.slots.slot_free(*slot)
            })
            .ok_or(MemsegError::CapacityExceeded)?;
        let (_, frames) = self.create_segment_object(
            id,
            KERNEL_ACTOR,
            pages,
            SEGMENT_ACCESS_RIGHTS,
            offset,
            Some((CapabilityLocation::HeldByKernel, slot)),
        )?;
        let index = self.segment_index(id).expect("new exec segment");
        self.private_exec_segments.set(index);
        self.exec_staged.set(index);
        debug_assert!(self.exec_slot_masks_consistent());
        Ok((id, frames))
    }

    pub fn reclaim_exec_segments(&mut self) -> Result<(), MemsegError> {
        for index in 0..self.segment_count {
            if !self.private_exec_segments.contains(index) || self.exec_staged.contains(index) {
                continue;
            }
            let id = self
                .segment_at_property(index, |segment| segment.id)
                .ok_or(MemsegError::TargetDead)?;
            if self.vspace.references_segment(id) {
                continue;
            }
            self.destroy_private_exec_segment(index, id)?;
        }
        Ok(())
    }

    /// Drop one staged exec Segment after its construction failed. The caller
    /// must have already released the new root and table reservations.
    pub fn discard_exec_segment(&mut self, segment: u32) -> Result<(), MemsegError> {
        let index = self.segment_index(segment).ok_or(MemsegError::TargetDead)?;
        self.destroy_private_exec_segment(index, segment)
    }

    fn destroy_private_exec_segment(
        &mut self,
        index: usize,
        segment: u32,
    ) -> Result<(), MemsegError> {
        if self.vspace.references_segment(segment) {
            return Err(MemsegError::StillMapped);
        }
        let cap = (0..MAX_CAPABILITY_SLOTS)
            .find_map(|slot| {
                self.records
                    .get_index(slot)
                    .filter(|record| {
                        record.target == ObjectRef::Segment(segment)
                            && self.holder_of(record.handle) == Some(KERNEL_ACTOR)
                    })
                    .map(|record| record.handle)
            })
            .ok_or(MemsegError::NoSuchCapability)?;
        self.memseg_destroy(KERNEL_ACTOR, cap)?;
        self.drop_capability(KERNEL_ACTOR, cap)
            .map_err(|_| MemsegError::AuditFull)?;
        self.clear_segment_slot_marks(index);
        Ok(())
    }

    pub(crate) fn check_exec_adopt(&self, caller: u32, cap: Handle) -> Result<(), MemsegError> {
        self.authorize(caller, cap, Right::SegDestroy)
            .map_err(map_auth_error)?;
        let Some(ObjectRef::Segment(id)) = self.target_of(cap) else {
            return Err(MemsegError::NoSuchCapability);
        };
        if self.segment_property(id, |s| s.creator) != Some(caller) {
            return Err(MemsegError::InvalidTask);
        }
        if !self.audit_can_append(4 + 2 * self.private_exec_segments.count()) {
            return Err(MemsegError::AuditFull);
        }
        Ok(())
    }
    pub(crate) fn adopt_exec_segment(&mut self, caller: u32, cap: Handle) {
        self.check_exec_adopt(caller, cap)
            .expect("exec adoption preflight");
        let Some(ObjectRef::Segment(id)) = self.target_of(cap) else {
            unreachable!()
        };
        let index = self.segment_index(id).expect("segment");
        let position = self.positions.find_mut(cap).expect("held token");
        let from = position.location;
        position.location = CapabilityLocation::HeldByKernel;
        self.private_exec_segments.set(index);
        self.exec_staged.clear(index);
        debug_assert!(self.exec_slot_masks_consistent());
        self.audit_append(AuditEvent::CapabilityMoved {
            cap,
            from,
            to: CapabilityLocation::HeldByKernel,
        });
    }

    pub fn check_exec(&self, caller: u32, pages: usize) -> Result<(), TaskError> {
        self.check_exec_inner(caller, pages, false)
    }
    fn check_exec_inner(&self, caller: u32, pages: usize, managed: bool) -> Result<(), TaskError> {
        if !self.tasks.is_live(caller) {
            return Err(TaskError::NoSuchTask);
        }
        // DG-7-1c：exec 换根不复制设备窗口；先解除映射（EAGAIN = 现有 Busy 映射）。
        if self.mmio.any_for_task(self.vspace_owner(caller)) {
            return Err(TaskError::HasLiveThreads);
        }
        if self
            .process_of(caller)
            .is_some_and(|p| self.process_threads(p) > 1)
        {
            return Err(TaskError::HasLiveThreads);
        }
        if (!managed && self.task_is_gated(caller)) || self.has_prepared_child(caller) {
            return Err(TaskError::HasLiveThreads);
        }
        let mut old = 0;
        self.vspace
            .for_each_entry(|e| old += usize::from(e.task_id.get() == caller));
        let domain_pages = self.space_mapped_pages(self.task_domain(caller));
        if domain_pages.saturating_sub(old).saturating_add(pages) > MAX_MAPPED_PAGES_PER_SPACE {
            return Err(TaskError::CapacityExceeded);
        }
        if pages > MAX_VSPACE_ENTRIES - (self.vspace.count - old)
            || !crate::sched::can_defer_frames(1 + 3 * old)
        {
            return Err(TaskError::CapacityExceeded);
        }
        Ok(())
    }

    /// Called after all copy-in, validation and allocation have succeeded.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_exec(
        &mut self,
        caller: u32,
        old_root: u64,
        offset: u64,
        segment: u32,
        plan: &crate::exec::ExecPlan,
        stack: u64,
        stack_pages: usize,
        retained: &[Option<crate::exec::RetainedPage>],
    ) -> Result<(), TaskError> {
        self.exec_teardown(caller, old_root, offset)?;
        let task = self.tasks.find_mut(caller).expect("exec caller");
        task.entry = plan.entry;
        task.clear_child_tid = 0;
        // DG-7-1c-d：exec 映像来自调用者提供的段，不再是 boot 服务映像。
        task.device_authority = false;
        // STAB-1f：旧根在本地换根后由 `activate_current` 触发延迟回收。
        crate::tlb::retire_root(old_root);
        let mut page_index = 0;
        for part in plan.segments.iter().flatten() {
            for page in 0..part.pages() {
                let access = Rights::from_rights(&[Right::SegMapR])
                    .union(if part.writable {
                        Rights::from_rights(&[Right::SegMapW])
                    } else {
                        Rights::from_rights(&[])
                    })
                    .union(if part.executable {
                        Rights::from_rights(&[Right::SegMapX])
                    } else {
                        Rights::from_rights(&[])
                    });
                self.vspace
                    .insert(VspaceEntry {
                        task_id: NonZeroU32::new(caller).expect("live Task"),
                        va: part.map_start + 4096 * page,
                        seg_id: segment,
                        seg_offset: page_index,
                        access,
                    })
                    .expect("exec capacity preflight");
                page_index += 1;
            }
        }
        for page in 0..stack_pages {
            self.vspace
                .insert(VspaceEntry {
                    task_id: NonZeroU32::new(caller).expect("live Task"),
                    va: stack + page as u64 * 4096,
                    seg_id: segment,
                    seg_offset: page_index + page as u64,
                    access: Rights::from_rights(&[Right::SegMapR, Right::SegMapW]),
                })
                .expect("exec stack capacity");
        }
        for page in retained.iter().flatten() {
            self.vspace
                .insert(page.entry)
                .expect("retained capacity preflight");
        }
        // The caller's new image is now referenced; allow it (and only other
        // committed images) to be reclaimed by the unreferenced sweep.
        if let Some(index) = self.segment_index(segment) {
            self.exec_staged.clear(index);
        }
        self.reclaim_exec_segments()
            .map_err(|_| TaskError::NoSuchTask)?;
        Ok(())
    }

    pub fn task_segment_id(&self, task_id: u32) -> Option<u32> {
        let task_id = self
            .process_of(task_id)
            .and_then(|p| self.process_leader(p))
            .unwrap_or(task_id);
        let mut found = None;
        self.vspace.for_each_entry(|entry| {
            if found.is_none() && entry.task_id.get() == task_id {
                found = Some(entry.seg_id);
            }
        });
        found
    }

    pub fn task_segment_at(&self, task: u32, address: u64) -> Option<u32> {
        let task = self
            .process_of(task)
            .and_then(|p| self.process_leader(p))
            .unwrap_or(task);
        self.vspace
            .find(task, address & !0xfff)
            .map(|entry| entry.seg_id)
    }

    /// Read-only admission check before any hardware page-table allocation/change.
    pub fn check_fork(&self, caller: u32) -> Result<(), ThreadError> {
        self.check_fork_inner(caller, false)
    }
    fn check_fork_inner(&self, caller: u32, managed: bool) -> Result<(), ThreadError> {
        if !self.tasks.is_live(caller) {
            return Err(ThreadError::InvalidCaller);
        }
        // DG-7-1c：fork 不把设备窗口复制给子进程。
        if self.mmio.any_for_task(self.vspace_owner(caller)) {
            return Err(ThreadError::Busy);
        }
        if self.tasks.next_generation > u64::from(u32::MAX) {
            return Err(ThreadError::CapacityExceeded);
        }
        if (!managed && self.task_is_gated(caller)) || self.has_prepared_child(caller) {
            return Err(ThreadError::Busy);
        }
        let parent_process = self.process_of(caller).ok_or(ThreadError::InvalidCaller)?;
        if self.process_threads(parent_process) != 1 {
            return Err(ThreadError::Busy);
        }
        let (caps, self_caps) = self.fork_cap_count(caller);
        if !self.audit_can_append(2 * caps + self_caps + if managed { 40 } else { 4 }) {
            return Err(ThreadError::AuditFull);
        }
        let space = self.space_of(caller);
        if !self.space_task_headroom(space) {
            return Err(ThreadError::CapacityExceeded);
        }
        let tokens = caps + 1 + usize::from(managed);
        if self.space_capability_count(space) + tokens > MAX_CAPABILITIES_PER_SPACE {
            return Err(ThreadError::CapacityExceeded);
        }
        if tokens > self.slots.normal_free_count()
            || tokens > MAX_CAPABILITY_HISTORY - self.cap_history_count
            || self.next_cap_id.checked_add(tokens as u32).is_none()
            || self
                .positions
                .entries
                .iter()
                .filter(|entry| entry.is_none())
                .count()
                < tokens
        {
            return Err(ThreadError::CapacityExceeded);
        }
        let mut mappings = 0;
        self.vspace
            .for_each_entry(|entry| mappings += usize::from(entry.task_id.get() == caller));
        if !self.mapped_page_headroom(self.task_domain(caller), mappings) {
            return Err(ThreadError::CapacityExceeded);
        }
        if self.processes.count == MAX_PROCESSES
            || mappings > MAX_VSPACE_ENTRIES - self.vspace.count
            || (self.tasks.next_free_id().is_none()
                && !self.tasks.entries.iter().flatten().any(|task| {
                    task.status == TaskStatus::Dead
                        && !self
                            .processes
                            .entries
                            .iter()
                            .flatten()
                            .any(|p| p.leader == task.id && p.thread_count == 0)
                }))
        {
            return Err(ThreadError::CapacityExceeded);
        }
        Ok(())
    }

    pub fn has_prepared_child(&self, parent: u32) -> bool {
        (1..MAX_TASKS).any(|id| {
            PREPARED_FORKS
                .get(self.prepared_forks, id)
                .is_some_and(|tx| tx.parent == parent)
        })
    }
    pub fn check_prepared_fork(&self, parent: u32) -> Result<(), ThreadError> {
        self.check_fork(parent)?;
        let (caps, self_caps) = self.fork_cap_count(parent);
        if !self.audit_can_append(2 * caps + self_caps + 6 + FORK_ABORT_AUDIT_BUDGET)
            || caps + 2 > self.slots.normal_free_count()
            || self.cap_history_count + caps + 2 > MAX_CAPABILITY_HISTORY
            || self.next_cap_id.checked_add((caps + 2) as u32).is_none()
        {
            return Err(ThreadError::CapacityExceeded);
        }
        Ok(())
    }
    pub fn prepare_fork(&mut self, parent: u32, entry: u64) -> Result<(u32, Handle), ThreadError> {
        self.check_prepared_fork(parent)?;
        let child = self.fork_create(parent, entry)?;
        let ticket = self
            .mint_root_capability(parent, MANAGER_TASK_RIGHTS, ObjectRef::Task(child))
            .expect("prepared fork authority preflight");
        self.tasks.find_mut(child).expect("created child").status = TaskStatus::Prepared;
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: ticket,
            holder: parent,
        });
        self.audit_append(AuditEvent::ForkPrepared {
            parent,
            child,
            ticket,
        });
        assert!(self.audit.reserve(FORK_ABORT_AUDIT_BUDGET));
        PREPARED_FORKS.set(
            self.prepared_forks,
            child as usize,
            Some(PreparedFork {
                parent,
                ticket,
                audit_budget: FORK_ABORT_AUDIT_BUDGET,
                root: 0,
            }),
        );
        Ok((child, ticket))
    }
    pub fn prepared_fork_child(&self, parent: u32, ticket: Handle) -> Result<u32, TaskError> {
        self.authorize(parent, ticket, Right::TaskDestroy)
            .map_err(|_| TaskError::NoSuchTask)?;
        let Some(ObjectRef::Task(child)) = self.target_of(ticket) else {
            return Err(TaskError::NoSuchTask);
        };
        let tx = PREPARED_FORKS
            .get(self.prepared_forks, child as usize)
            .ok_or(TaskError::NotReady)?;
        if tx.parent != parent || tx.ticket != ticket {
            return Err(TaskError::NotReady);
        }
        Ok(child)
    }
    pub fn set_prepared_fork_root(
        &mut self,
        parent: u32,
        ticket: Handle,
        root: u64,
    ) -> Result<(), TaskError> {
        let child = self.prepared_fork_child(parent, ticket)?;
        let mut tx = PREPARED_FORKS
            .get(self.prepared_forks, child as usize)
            .expect("checked transaction");
        tx.root = root;
        PREPARED_FORKS.set(self.prepared_forks, child as usize, Some(tx));
        Ok(())
    }
    pub fn publish_fork(&mut self, parent: u32, ticket: Handle) -> Result<u32, TaskError> {
        let child = self.prepared_fork_child(parent, ticket)?;
        let tx = PREPARED_FORKS
            .get(self.prepared_forks, child as usize)
            .expect("checked transaction");
        self.audit.release_reservation(tx.audit_budget);
        PREPARED_FORKS.set(self.prepared_forks, child as usize, None);
        self.tasks.find_mut(child).expect("prepared child").status = TaskStatus::Ready;
        self.audit_append(AuditEvent::ForkPublished { child });
        crate::fork_tx::forget(parent);
        Ok(child)
    }
    pub fn abort_prepared_fork(
        &mut self,
        parent: u32,
        ticket: Handle,
        offset: u64,
    ) -> Result<(), TaskError> {
        let child = self.prepared_fork_child(parent, ticket)?;
        self.cancel_prepared(child, offset)
    }
    fn cancel_prepared_children(&mut self, parent: u32) -> Result<(), TaskError> {
        let offset = crate::cow::offset_cached();
        for child in 1..MAX_TASKS {
            if PREPARED_FORKS
                .get(self.prepared_forks, child)
                .is_some_and(|tx| tx.parent == parent)
            {
                self.cancel_prepared(child as u32, offset)?;
            }
        }
        Ok(())
    }
    fn cancel_prepared(&mut self, child: u32, offset: u64) -> Result<(), TaskError> {
        let tx = PREPARED_FORKS
            .get(self.prepared_forks, child as usize)
            .ok_or(TaskError::NotReady)?;
        self.audit.release_reservation(tx.audit_budget);
        PREPARED_FORKS.set(self.prepared_forks, child as usize, None);
        if tx.root != 0 {
            let root = tx.root;
            crate::vspace::discard_cow_root(
                root,
                |phys| crate::mem::phys_to_virt(phys, offset),
                |frame| {
                    let _ = crate::frames::release_table_frame(frame);
                },
            );
            let _ = crate::frames::release_table_frame(root);
        }
        while let Some(va) = self.vspace.first_mapping(child) {
            self.vspace.remove(child, va);
        }
        let process = self.process_of(child);
        self.destroy_task_body(child)?;
        if let Some(process) = process {
            self.processes.remove(process);
        }
        self.tasks.remove(child);
        if self.holder_of(tx.ticket) == Some(self.space_of(tx.parent)) {
            self.drop_capability_inner(tx.parent, tx.ticket, true)
                .map_err(|_| TaskError::NoSuchTask)?;
        }
        if tx.root != 0 {
            crate::sched::clear_task(child);
        }
        crate::fork_tx::restore(tx.parent, offset);
        self.audit_append_kernel(AuditEvent::ForkAborted { child });
        Ok(())
    }

    /// M17b：fork 的模型部分（新 Process + 新 Task；地址空间由 syscall 层 COW 克隆）。
    pub fn fork_create(&mut self, caller: u32, entry: u64) -> Result<u32, ThreadError> {
        self.fork_create_inner(caller, entry, false)
    }
    fn fork_create_inner(
        &mut self,
        caller: u32,
        entry: u64,
        managed: bool,
    ) -> Result<u32, ThreadError> {
        self.check_fork_inner(caller, managed)?;
        let parent_process = self.process_of(caller).ok_or(ThreadError::InvalidCaller)?;
        let new_id = self
            .ensure_thread_slot()
            .ok_or(ThreadError::CapacityExceeded)?;
        let process = self
            .create_process(new_id)
            .ok_or(ThreadError::CapacityExceeded)?;
        let group = self
            .processes
            .find(parent_process)
            .expect("parent process")
            .upcall_group;
        let child_process = self.processes.find_mut(process).expect("new process");
        child_process.upcall_group = group;
        // Managed Gate clients keep personality ancestry outside the kernel;
        // they do not enter native wait4/zombie ownership.
        child_process.parent = (!managed).then_some(parent_process);
        child_process.forked = !managed;
        if self.create_task_record(new_id, entry).is_err() {
            let _ = self.processes.remove(process);
            return Err(ThreadError::CapacityExceeded);
        }
        if !self.attach_thread(process, new_id) {
            let _ = self.tasks.remove(new_id);
            let _ = self.processes.remove(process);
            return Err(ThreadError::CapacityExceeded);
        }
        // M17b：子进程继承父的 vspace 模型条目（COW 帧归属与销毁路径）。
        if self.vspace.clone_entries_for(caller, new_id).is_err() {
            let _ = self.tasks.remove(new_id);
            let _ = self.processes.remove(process);
            return Err(ThreadError::CapacityExceeded);
        }
        let parent_space = self.space_of(caller);
        let mut sources = [Handle::ZERO; MAX_CAPABILITY_SLOTS];
        let mut source_count = 0;
        for position in self.positions.entries.iter().flatten() {
            if position.location == CapabilityLocation::HeldByTask(parent_space) {
                sources[source_count] = position.handle;
                source_count += 1;
            }
        }
        let slots = &self.slots;
        assert!(self.fork_views.initialize(new_id, parent_space, |index| {
            let slot = slots.entries[index];
            (
                slot.generation,
                if slot.in_use {
                    Handle::new(index as u32, slot.generation).expect("live global handle")
                } else {
                    Handle::ZERO
                },
            )
        }));
        let self_root = self
            .mint_root_capability(new_id, MANAGER_TASK_RIGHTS, ObjectRef::Task(new_id))
            .expect("fork admission reserved root token");
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: self_root,
            holder: new_id,
        });
        let parent_root = self
            .tasks
            .find(caller)
            .map(|t| t.root_ns_cap)
            .unwrap_or(Handle::ZERO);
        let parent_self = self
            .tasks
            .find(caller)
            .map(|t| t.self_cap)
            .unwrap_or(Handle::ZERO);
        for source in sources[..source_count].iter().copied() {
            let cloned = if source == parent_self {
                let rights = self.rights_of(source).expect("held source rights");
                let token = self
                    .derive_capability_to_holder(new_id, self_root, rights, new_id)
                    .expect("fork admission reserved self token");
                self.audit_append(AuditEvent::CapabilityForkRebound {
                    cap: token,
                    source,
                    child: new_id,
                });
                token
            } else {
                self.inherit_fork_token(source, new_id)
                    .expect("fork admission reserved token")
            };
            if !self.fork_views.rebind(new_id, source, cloned) {
                // Internal model callers may own an as-yet unexported source.
                assert!(!self.expose_user_handle(new_id, cloned).is_zero());
            }
            if source == parent_self {
                self.tasks.find_mut(new_id).expect("child task").self_cap = cloned;
            }
            if source == parent_root {
                self.tasks
                    .set_root_ns_cap(new_id, cloned)
                    .expect("new child root");
            }
        }
        self.retire_capability(self_root);
        self.audit_append(AuditEvent::CapabilityDropped { cap: self_root });
        self.audit_append(AuditEvent::TaskCreated {
            task_id: new_id,
            generation: self.tasks.find(new_id).expect("created task").generation,
        });
        Ok(new_id)
    }

    /// Cancel an unpublished fork child, not a running process/zombie.
    pub fn fork_abort(&mut self, child: u32) {
        let process = self.process_of(child);
        if let Some(task) = self.tasks.find_mut(child) {
            task.root_ns_cap = Handle::ZERO;
        }
        let mut held = [Handle::ZERO; MAX_CAPABILITY_SLOTS];
        let mut count = 0;
        for position in self.positions.entries.iter().flatten() {
            if position.location == CapabilityLocation::HeldByTask(child) {
                held[count] = position.handle;
                count += 1;
            }
        }
        for cap in held[..count].iter().copied() {
            self.retire_capability(cap);
            self.audit_append(AuditEvent::CapabilityDropped { cap });
        }
        self.audit_append(AuditEvent::TaskDestroyed {
            task_id: child,
            generation: self
                .tasks
                .find(child)
                .expect("unpublished child")
                .generation,
        });
        self.fork_views.clear(child);
        while let Some(va) = self.vspace.first_mapping(child) {
            self.vspace.remove(child, va);
        }
        self.detach_thread(child);
        let _ = self.tasks.remove(child);
        if let Some(process) = process {
            let _ = self.processes.remove(process);
        }
    }

    pub fn wait_status_ptr(&self, task_id: u32) -> u64 {
        self.tasks
            .find(task_id)
            .map(|task| task.wait_status_ptr)
            .unwrap_or(0)
    }

    pub fn process_exit(&mut self, process_id: u32, status: i64) -> Result<WaitWake, TaskError> {
        self.process_exit_reason(process_id, ProcessExit::Exited(status as u8))
    }

    pub fn process_exit_reason(
        &mut self,
        process_id: u32,
        status: ProcessExit,
    ) -> Result<WaitWake, TaskError> {
        let process = self
            .processes
            .find(process_id)
            .ok_or(TaskError::NoSuchTask)?;
        let count = self
            .tasks
            .entries
            .iter()
            .flatten()
            .filter(|t| process.waiters & (1 << t.id) != 0 && t.status == TaskStatus::BlockedWait)
            .count();
        if !self.audit_can_append(count) {
            return Err(TaskError::AuditFull);
        }
        let mut wakes = WaitWake::empty();
        let mut reap = false;
        if let Some(process) = self.processes.find_mut(process_id) {
            process.exit_status = Some(status);
            let waiters = process.waiters;
            process.waiters = 0;
            process.waiter_count = 0;
            for task_id in 0..32u32 {
                if waiters & (1 << task_id) == 0 {
                    continue;
                }
                if let Some(task) = self.tasks.find_mut(task_id)
                    && task.status == TaskStatus::BlockedWait
                {
                    task.status = TaskStatus::Ready;
                    task.waiting_process = None;
                    wakes.push(task_id, WaitResultCode::Satisfied);
                    self.audit_append(AuditEvent::TaskStateChanged {
                        task_id,
                        status: TaskStatus::Ready,
                    });
                }
            }
            // 有等待者时状态已随唤醒交付，直接回收僵尸 Process。
            reap = wakes.count > 0;
        }
        self.orphan_children(process_id);
        if reap {
            let _ = self.processes.remove(process_id);
        }
        Ok(wakes)
    }

    /// M17b：wait4 的立即/阻塞判定。
    pub fn wait4(
        &mut self,
        caller: u32,
        pid: i64,
        status_ptr: u64,
        no_hang: bool,
    ) -> Result<Wait4Outcome, Wait4Error> {
        let caller_process = self.process_of(caller).ok_or(Wait4Error::EChild)?;
        let child = self
            .processes
            .entries
            .iter()
            .flatten()
            .find(|process| {
                process.parent == Some(caller_process)
                    && self.tasks.status_of(process.leader) != Some(TaskStatus::Prepared)
                    && (pid < 0 || process.leader as i64 == pid)
                    && self.tasks.find(process.leader).is_some()
            })
            .map(|process| process.id);
        let Some(child) = child else {
            return Err(Wait4Error::EChild);
        };
        let exit_status = self.processes.find(child).and_then(|p| p.exit_status);
        match exit_status {
            Some(status) => {
                let leader = self.processes.find(child).map(|p| p.leader).unwrap_or(0);
                // 回收：移除子进程与子 Task 记录（Dead 记录）。
                let _ = self.processes.remove(child);
                if leader != 0 {
                    self.detach_thread(leader);
                }
                Ok(Wait4Outcome::Exited(leader as i64, status))
            }
            None if no_hang => Ok(Wait4Outcome::None),
            None => {
                if let Some(process) = self.processes.find_mut(child)
                    && caller < 32
                {
                    process.waiters |= 1u32 << caller;
                    process.waiter_count += 1;
                }
                if let Some(task) = self.tasks.find_mut(caller) {
                    task.waiting_process = Some(child);
                    task.wait_status_ptr = status_ptr;
                    task.status = TaskStatus::BlockedWait;
                }
                Ok(Wait4Outcome::Blocked)
            }
        }
    }

    /// M15b：Task 所属 Process。
    pub fn process_of(&self, task_id: u32) -> Option<u32> {
        self.tasks.find(task_id).and_then(|task| task.process)
    }

    /// M15b：Process 的活动线程数。
    pub fn process_threads(&self, process_id: u32) -> usize {
        self.processes
            .find(process_id)
            .map(|process| process.thread_count)
            .unwrap_or(0)
    }

    fn wait_cap(&self, caller: u32, cap: Handle, right: Right) -> Result<u32, WaitError> {
        match self.slots.check(cap) {
            SlotState::Free => return Err(WaitError::InvalidCap),
            SlotState::Stale => return Err(WaitError::InvalidWaitObject),
            SlotState::Live => {}
        }
        let target = self.target_of(cap).ok_or(WaitError::InvalidCap)?;
        let ObjectRef::WaitObject(id) = target else {
            return Err(WaitError::InvalidWaitObject);
        };
        let object = self.wait_objects.find(id).ok_or(WaitError::TargetDead)?;
        if object.completion_owner.is_some() {
            return Err(WaitError::InvalidWaitObject);
        }
        if self.holder_of(cap) != Some(self.space_of(caller)) {
            return Err(WaitError::NotHeld);
        }
        let rights = self.rights_of(cap).ok_or(WaitError::InvalidCap)?;
        if !rights.contains(right) {
            return Err(WaitError::MissingRight(right));
        }
        Ok(id)
    }

    /// COSIR §21.1.1：创建 WaitObject 并返回调用者持有的根 Capability。
    pub fn wait_object_create(&mut self, caller: u32) -> Result<Handle, WaitError> {
        if !self.tasks.is_live(caller) {
            return Err(WaitError::InvalidCaller);
        }
        if self
            .wait_objects
            .iter()
            .filter(|o| o.completion_owner.is_none())
            .count()
            == MAX_PUBLIC_WAIT_OBJECTS
        {
            return Err(WaitError::CapacityExceeded);
        }
        if !self.audit_can_append(3) {
            return Err(WaitError::AuditFull);
        }
        let id = self
            .wait_objects
            .next_id()
            .ok_or(WaitError::CapacityExceeded)?;
        let handle = self
            .mint_root_capability(caller, WAIT_RIGHTS, ObjectRef::WaitObject(id))
            .map_err(|_| WaitError::CapacityExceeded)?;
        if !self.wait_objects.insert(WaitObject {
            id,
            creator: caller,
            generation: 0,
            waiters: [None; MAX_WAITERS],
            waiter_count: 0,
            completion_owner: None,
        }) {
            return Err(WaitError::CapacityExceeded);
        }
        self.audit_append(AuditEvent::ObjectCreated {
            object_id: id,
            kind: ObjectKind::WaitObject,
        });
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: handle,
            holder: self.space_of(caller),
        });
        Ok(handle)
    }

    /// COSIR §21.1.2：读取 generation（纯查询）。
    pub fn wait_object_observe(&mut self, caller: u32, cap: Handle) -> Result<u64, WaitError> {
        let id = self.wait_cap(caller, cap, Right::WaitWait)?;
        self.wait_objects
            .find(id)
            .map(|object| object.generation)
            .ok_or(WaitError::TargetDead)
    }

    /// COSIR §21.2.2：generation 加一，并唤醒满足条件的等待者。
    pub fn wait_object_signal(
        &mut self,
        caller: u32,
        cap: Handle,
    ) -> Result<SignalOutcome, WaitError> {
        let id = self.wait_cap(caller, cap, Right::WaitSignal)?;
        if !self.audit_can_append(1 + self.wait_objects.find(id).map_or(0, |o| o.waiter_count)) {
            return Err(WaitError::AuditFull);
        }
        let mut object = self.wait_objects.find(id).ok_or(WaitError::TargetDead)?;
        object.generation = object
            .generation
            .checked_add(1)
            .ok_or(WaitError::InvalidGeneration)?;
        let generation = object.generation;
        self.wait_objects.write(object);
        self.audit_append(AuditEvent::WaitSignaled {
            object_id: id,
            generation,
        });
        let wakes = self.collect_ready_waiters(id);
        Ok(SignalOutcome { generation, wakes })
    }

    /// 重新评估所有等待者（某个对象的 generation 变化后）。
    fn collect_ready_waiters(&mut self, signaled: u32) -> WaitWake {
        let mut wakes = WaitWake::empty();
        let waiters: [Option<u32>; MAX_WAITERS] = self
            .wait_objects
            .find(signaled)
            .map(|object| object.waiters)
            .unwrap_or([None; MAX_WAITERS]);
        for task_id in waiters.iter().flatten().copied() {
            let Some(request) = self.tasks.find(task_id).and_then(|task| task.wait_request) else {
                continue;
            };
            if !self.request_satisfied(&request) {
                continue;
            }
            if self.wake_waiter(task_id, WaitResultCode::Satisfied) {
                wakes.push(task_id, WaitResultCode::Satisfied);
            }
        }
        wakes
    }

    fn request_satisfied(&self, request: &WaitRequest) -> bool {
        let mut all = true;
        let mut any = false;
        for entry in request.entries[..request.count].iter() {
            let generation = self
                .wait_objects
                .find(entry.object)
                .map(|object| object.generation)
                .unwrap_or(0);
            let satisfied = generation > entry.observed;
            any |= satisfied;
            all &= satisfied;
        }
        if request.mode == 1 { all } else { any }
    }

    /// 把一个等待者从所有等待队列移除、清空请求、改 Ready 并记录结果。
    fn wake_waiter(&mut self, task_id: u32, result: WaitResultCode) -> bool {
        if !self.audit_can_append(1) {
            return false;
        }
        let Some(task) = self.tasks.find_mut(task_id) else {
            return false;
        };
        if task.status != TaskStatus::BlockedWait {
            return false;
        }
        let Some(request) = task.wait_request else {
            return false;
        };
        if !request.alertable {
            return false;
        }
        task.wait_request = None;
        task.pending_wait_result = Some(result);
        task.status = TaskStatus::Ready;
        for entry in request.entries[..request.count].iter() {
            if let Some(mut object) = self.wait_objects.find(entry.object) {
                for slot in object.waiters.iter_mut() {
                    if *slot == Some(task_id) {
                        *slot = None;
                        object.waiter_count = object.waiter_count.saturating_sub(1);
                    }
                }
                self.wait_objects.write(object);
            }
        }
        self.audit_transition(task_id, TaskStatus::Ready);
        true
    }

    /// 移除一个 Task 的全部等待登记（销毁/故障清理用）。
    fn detach_waiter(&mut self, task_id: u32) {
        if let Some(task) = self.tasks.find_mut(task_id) {
            task.wait_request = None;
        }
        for mut object in self.wait_objects.iter() {
            for slot in object.waiters.iter_mut() {
                if *slot == Some(task_id) {
                    *slot = None;
                    object.waiter_count = object.waiter_count.saturating_sub(1);
                }
            }
            self.wait_objects.write(object);
        }
    }

    pub fn block_upcall(&mut self, task_id: u32) -> Result<(), TaskError> {
        if self.tasks.status_of(task_id) != Some(TaskStatus::Running) {
            return Err(TaskError::NotRunning);
        }
        if !self.audit_can_append(1) {
            return Err(TaskError::AuditFull);
        }
        self.tasks.find_mut(task_id).expect("running task").status = TaskStatus::BlockedWait;
        self.audit_transition(task_id, TaskStatus::BlockedWait);
        Ok(())
    }

    pub fn interrupt_for_upcall(&mut self, task_id: u32) -> Result<bool, TaskError> {
        let task = self.tasks.find(task_id).ok_or(TaskError::NoSuchTask)?;
        if !matches!(
            task.status,
            TaskStatus::BlockedRecv | TaskStatus::BlockedWait
        ) || task.wait_request.is_some_and(|request| !request.alertable)
        {
            return Ok(false);
        }
        if !self.audit_can_append(1) {
            return Err(TaskError::AuditFull);
        }
        let waiting = task.waiting_process;
        if let Some(process) = waiting.and_then(|id| self.processes.find_mut(id)) {
            let bit = 1u32 << task_id;
            if process.waiters & bit != 0 {
                process.waiters &= !bit;
                process.waiter_count = process.waiter_count.saturating_sub(1);
            }
        }
        self.detach_waiter(task_id);
        let task = self.tasks.find_mut(task_id).expect("blocked task");
        task.waiting_process = None;
        task.wait_status_ptr = 0;
        task.pending_wait_result = None;
        task.status = TaskStatus::Ready;
        self.audit_transition(task_id, TaskStatus::Ready);
        Ok(true)
    }

    /// 到期的等待者全部唤醒为 `WaitTimedOut`。
    pub fn expire_waits(&mut self, now: Instant) -> WaitWake {
        self.expire_waits_on(Some(now), None)
    }

    fn expire_waits_on(
        &mut self,
        abstract_now: Option<Instant>,
        physical: Option<(u64, Option<u64>)>,
    ) -> WaitWake {
        let mut wakes = WaitWake::empty();
        let expired = {
            let mut list = [None; MAX_TASKS];
            let mut count = 0;
            for task in self.tasks.entries[..self.tasks.count].iter().flatten() {
                if task.status != TaskStatus::BlockedWait {
                    continue;
                }
                let Some(request) = task.wait_request else {
                    continue;
                };
                let Some(deadline) = request.deadline else {
                    continue;
                };
                // The owner commits the saved return frame before it can
                // receive a local timer interrupt. Remote CPUs must not race it.
                #[cfg(all(feature = "smp-runtime", not(test)))]
                if request.clock == WaitClock::MonoNs
                    && crate::sched::owner(task.id) != Some(crate::cpu::local::current_index())
                {
                    continue;
                }
                #[cfg(all(feature = "smp-runtime", not(test)))]
                if request.clock == WaitClock::Tick100 && crate::cpu::local::current_index() != 0 {
                    continue;
                }
                let result = match request.clock {
                    WaitClock::Abstract if abstract_now.is_some_and(|n| n >= deadline) => {
                        WaitResultCode::TimedOut
                    }
                    WaitClock::Tick100 if physical.is_some_and(|(n, _)| n >= deadline) => {
                        WaitResultCode::TimedOut
                    }
                    WaitClock::MonoNs => match physical {
                        Some((_, None)) => WaitResultCode::ClockUnavailable,
                        Some((_, Some(n))) if n >= deadline => WaitResultCode::TimedOut,
                        _ => continue,
                    },
                    _ => continue,
                };
                list[count] = Some((task.id, task.generation, request.mode, result));
                count += 1;
            }
            list
        };
        for (task_id, generation, wait_id, result) in expired.iter().flatten().copied() {
            if !self.tasks.find(task_id).is_some_and(|t| {
                t.generation == generation && t.wait_request.is_some_and(|w| w.mode == wait_id)
            }) {
                continue;
            }
            if self.wake_waiter(task_id, result) {
                wakes.push(task_id, result);
            }
        }
        wakes
    }

    pub fn wait_physical_deadline(
        &mut self,
        caller: u32,
        deadline: u64,
        now: u64,
        clock: WaitClock,
    ) -> Result<WaitOutcome, WaitError> {
        if self.tasks.status_of(caller) != Some(TaskStatus::Running) {
            return Err(WaitError::InvalidCaller);
        }
        if deadline <= now {
            return Ok(WaitOutcome::TimedOut);
        }
        if !self.audit_can_append(1) {
            return Err(WaitError::AuditFull);
        }
        let task = self
            .tasks
            .find_mut(caller)
            .ok_or(WaitError::InvalidCaller)?;
        if clock == WaitClock::MonoNs {
            self.ns_wait_generation = self
                .ns_wait_generation
                .checked_add(1)
                .ok_or(WaitError::InvalidGeneration)?;
        }
        task.wait_request = Some(WaitRequest {
            entries: [WaitEntry {
                object: 0,
                observed: 0,
            }; 2],
            count: 0,
            // Object-free waits have no Any/All mode. Use that word to
            // distinguish stale completions without growing every Task.
            mode: if clock == WaitClock::MonoNs {
                self.ns_wait_generation
            } else {
                0
            },
            deadline: Some(deadline),
            clock,
            alertable: true,
        });
        task.status = TaskStatus::BlockedWait;
        self.audit_transition(caller, TaskStatus::BlockedWait);
        Ok(WaitOutcome::Blocked)
    }

    /// COSIR §21.2.1 的立即路径：满足/立即超时；否则 `WouldBlock`。
    #[allow(clippy::too_many_arguments)]
    pub fn wait_objects(
        &mut self,
        caller: u32,
        cap0: Handle,
        observed0: u64,
        cap1: Handle,
        observed1: u64,
        mode: u64,
        timeout: u64,
    ) -> Result<WaitOutcome, WaitError> {
        self.wait_objects_at(
            caller,
            cap0,
            observed0,
            cap1,
            observed1,
            mode,
            timeout,
            WaitClock::Abstract,
            self.now,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn wait_objects_at(
        &mut self,
        caller: u32,
        cap0: Handle,
        observed0: u64,
        cap1: Handle,
        observed1: u64,
        mode: u64,
        timeout: u64,
        clock: WaitClock,
        now: u64,
    ) -> Result<WaitOutcome, WaitError> {
        if !self.tasks.is_live(caller) || !self.upcall_interruptible(caller) {
            return Err(WaitError::InvalidCaller);
        }
        let id0 = self.wait_cap(caller, cap0, Right::WaitWait)?;
        let id1 = if cap1 == Handle::ZERO {
            None
        } else {
            Some(self.wait_cap(caller, cap1, Right::WaitWait)?)
        };
        if id1 == Some(id0) {
            return Err(WaitError::DuplicateWaitObject);
        }
        let generation0 = self
            .wait_objects
            .find(id0)
            .ok_or(WaitError::TargetDead)?
            .generation;
        if observed0 > generation0 {
            return Err(WaitError::InvalidGeneration);
        }
        let generation1 = match id1 {
            Some(id) => {
                let generation = self
                    .wait_objects
                    .find(id)
                    .ok_or(WaitError::TargetDead)?
                    .generation;
                if observed1 > generation {
                    return Err(WaitError::InvalidGeneration);
                }
                Some(generation)
            }
            None => None,
        };
        let satisfied0 = generation0 > observed0;
        let satisfied = match (mode, generation1) {
            (0, _) => satisfied0 || generation1.is_some_and(|generation| generation > observed1),
            (1, Some(generation)) => satisfied0 && generation > observed1,
            (1, None) => satisfied0,
            _ => return Err(WaitError::InvalidCap),
        };
        if satisfied {
            return Ok(WaitOutcome::Satisfied);
        }
        if timeout != u64::MAX && timeout <= now {
            return Ok(WaitOutcome::TimedOut);
        }
        // 阻塞路径：检查每个目标对象的等待者容量与审计预算。
        let targets = if let Some(second) = id1 {
            [Some(id0), Some(second)]
        } else {
            [Some(id0), None]
        };
        for target in targets.iter().flatten() {
            let capacity = self
                .wait_objects
                .find(*target)
                .map(|object| object.waiter_count < MAX_WAITERS)
                .unwrap_or(false);
            if !capacity {
                return Err(WaitError::CapacityExceeded);
            }
        }
        if !self.audit_can_append(1) {
            return Err(WaitError::AuditFull);
        }
        let entries = [
            WaitEntry {
                object: id0,
                observed: observed0,
            },
            WaitEntry {
                object: id1.unwrap_or(0),
                observed: observed1,
            },
        ];
        let count = if id1.is_some() { 2 } else { 1 };
        let request = WaitRequest {
            entries,
            count,
            mode,
            clock,
            alertable: true,
            deadline: if timeout == u64::MAX {
                None
            } else {
                Some(timeout)
            },
        };
        let Some(task) = self.tasks.find_mut(caller) else {
            return Err(WaitError::InvalidCaller);
        };
        task.wait_request = Some(request);
        task.status = TaskStatus::BlockedWait;
        for entry in request.entries[..request.count].iter() {
            if let Some(mut object) = self.wait_objects.find(entry.object) {
                if let Some(slot) = object.waiters.iter_mut().find(|slot| slot.is_none()) {
                    *slot = Some(caller);
                    object.waiter_count += 1;
                }
                self.wait_objects.write(object);
            }
        }
        self.audit_transition(caller, TaskStatus::BlockedWait);
        Ok(WaitOutcome::Blocked)
    }

    /// COSIR §21.1.3：销毁对象；等待者以 `WaitTargetDead` 唤醒。
    pub fn wait_object_destroy(&mut self, caller: u32, cap: Handle) -> Result<WaitWake, WaitError> {
        let id = self.wait_cap(caller, cap, Right::WaitDestroy)?;
        if !self
            .audit_can_append_kernel(1 + self.wait_objects.find(id).map_or(0, |o| o.waiter_count))
        {
            return Err(WaitError::AuditFull);
        }
        let waiters: [Option<u32>; MAX_WAITERS] = self
            .wait_objects
            .find(id)
            .map(|object| object.waiters)
            .unwrap_or([None; MAX_WAITERS]);
        let mut wakes = WaitWake::empty();
        for task_id in waiters.iter().flatten().copied() {
            if self.wake_waiter(task_id, WaitResultCode::TargetDead) {
                wakes.push(task_id, WaitResultCode::TargetDead);
            }
        }
        self.wait_objects.remove(id).ok_or(WaitError::TargetDead)?;
        self.audit_append(AuditEvent::ObjectDestroyed {
            object_id: id,
            kind: ObjectKind::WaitObject,
        });
        Ok(wakes)
    }
}

/// SPEC-082：全局 `timer_set`（§10.2）。
/// M15b-2：全局线程创建。
pub fn allocate_exec_segment(
    pages: usize,
    offset: u64,
) -> Result<(u32, SegmentFrames), MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(MemsegError::TargetDead)?
            .allocate_exec_segment(pages, offset)
    })
}
pub fn reclaim_exec_segments() -> Result<(), MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(MemsegError::TargetDead)?
            .reclaim_exec_segments()
    })
}
/// Free one staged exec Segment after a failed exec construction.
pub fn discard_exec_segment(segment: u32) -> Result<(), MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(MemsegError::TargetDead)?
            .discard_exec_segment(segment)
    })
}
pub fn check_exec(caller: u32, pages: usize) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .ok_or(TaskError::NoSuchTask)?
            .check_exec(caller, pages)
    })
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_exec(
    caller: u32,
    old_root: u64,
    offset: u64,
    segment: u32,
    plan: &crate::exec::ExecPlan,
    stack: u64,
    stack_pages: usize,
    retained: &[Option<crate::exec::RetainedPage>],
) -> Result<(), TaskError> {
    with_state_deferred(|state| {
        state.commit_exec(
            caller,
            old_root,
            offset,
            segment,
            plan,
            stack,
            stack_pages,
            retained,
        )
    })
    .ok_or(TaskError::NoSuchTask)?
}

pub fn exec_teardown(caller: u32, root: u64, phys_offset: u64) -> Result<(), TaskError> {
    with_state_deferred(|state| state.exec_teardown(caller, root, phys_offset))
        .ok_or(TaskError::NoSuchTask)?
}

pub fn task_segment_id(task_id: u32) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|state| state.task_segment_id(task_id))
    })
}

pub fn process_of(task_id: u32) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().and_then(|state| state.process_of(task_id)))
}

/// DG-3-3：任务资源域（有 Process 取 `cap_space`；状态未安装时按任务自身）。
pub fn task_domain(task_id: u32) -> u32 {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .map_or(task_id, |state| state.task_domain(task_id))
    })
}

pub fn process_threads(process: u32) -> usize {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().map_or(0, |s| s.process_threads(process)))
}

pub fn process_leader(process_id: u32) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|state| state.process_leader(process_id))
    })
}

pub fn task_segment_at(task: u32, address: u64) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|state| state.task_segment_at(task, address))
    })
}

pub fn check_prepared_fork(parent: u32) -> Result<(), ThreadError> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .ok_or(ThreadError::InvalidCaller)?
            .check_prepared_fork(parent)
    })
}
pub fn prepare_fork(parent: u32, entry: u64) -> Result<(u32, Handle), ThreadError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(ThreadError::InvalidCaller)?
            .prepare_fork(parent, entry)
    })
}
pub fn set_prepared_fork_root(parent: u32, ticket: Handle, root: u64) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(TaskError::NoSuchTask)?
            .set_prepared_fork_root(parent, ticket, root)
    })
}
pub fn publish_fork(parent: u32, ticket: Handle) -> Result<u32, TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(TaskError::NoSuchTask)?
            .publish_fork(parent, ticket)
    })
}
pub fn abort_prepared_fork(parent: u32, ticket: Handle, offset: u64) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(TaskError::NoSuchTask)?
            .abort_prepared_fork(parent, ticket, offset)
    })
}

pub fn block_upcall(task: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(TaskError::NoSuchTask)?
            .block_upcall(task)
    })
}

/// False only while a kernel-private completion owns this Task's return.
pub fn upcall_interruptible(task: u32) -> bool {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .is_none_or(|state| state.upcall_interruptible(task))
    })
}

pub fn interrupt_for_upcall(task: u32) -> Result<bool, TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(TaskError::NoSuchTask)?
            .interrupt_for_upcall(task)
    })
}
pub fn task_cookie(task: u32) -> Option<u64> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref()?.task_cookie(task))
}
pub fn can_notify(caller: u32, target: u32) -> bool {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().is_some_and(|s| s.can_notify(caller, target)))
}

pub fn task_self_capability(task: u32) -> Result<Handle, AuthError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(AuthError::NotInstalled)?
            .task_self_capability(task)
    })
}

pub fn process_identity(caller: u32, selector: u64) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|state| state.process_identity(caller, selector))
    })
}

pub fn resolve_user_handle(task: u32, local: Handle) -> Handle {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .map_or(local, |state| state.resolve_user_handle(task, local))
    })
}

pub fn expose_user_handle(task: u32, token: Handle) -> Handle {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .map_or(token, |state| state.expose_user_handle(task, token))
    })
}

pub fn check_fork(caller: u32) -> Result<(), ThreadError> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.check_fork(caller),
        None => Err(ThreadError::InvalidCaller),
    })
}

pub fn fork_abort(child: u32) {
    BOOTSTRAP_STATE.with_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.fork_abort(child);
        }
    });
}

pub fn fork_create(caller: u32, entry: u64) -> Result<u32, ThreadError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.fork_create(caller, entry),
        None => Err(ThreadError::InvalidCaller),
    })
}

pub fn wait_status_ptr(task_id: u32) -> u64 {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .map(|state| state.wait_status_ptr(task_id))
            .unwrap_or(0)
    })
}

pub fn process_exit(process_id: u32, status: i64) -> Result<WaitWake, TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.process_exit(process_id, status),
        None => Err(TaskError::NoSuchTask),
    })
}

pub fn process_exit_reason(process_id: u32, status: ProcessExit) -> Result<WaitWake, TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.process_exit_reason(process_id, status),
        None => Err(TaskError::NoSuchTask),
    })
}

pub fn wait4(
    caller: u32,
    pid: i64,
    status_ptr: u64,
    no_hang: bool,
) -> Result<Wait4Outcome, Wait4Error> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.wait4(caller, pid, status_ptr, no_hang),
        None => Err(Wait4Error::EChild),
    })
}

pub fn task_is_thread(task_id: u32) -> bool {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .is_some_and(|state| state.task_is_thread(task_id))
    })
}

pub fn set_clear_child_tid(task_id: u32, addr: u64) {
    BOOTSTRAP_STATE.with_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.set_clear_child_tid(task_id, addr);
        }
    });
}

pub fn clear_child_tid(task_id: u32) -> u64 {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .map(|state| state.clear_child_tid(task_id))
            .unwrap_or(0)
    })
}

pub fn thread_create(caller: u32, entry: u64, stack_top: u64) -> Result<u32, ThreadError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.thread_create(caller, entry, stack_top),
        None => Err(ThreadError::InvalidCaller),
    })
}

pub fn mint_thread_self_cap(thread: u32) -> Result<Handle, ThreadError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.mint_thread_self_cap(thread),
        None => Err(ThreadError::InvalidCaller),
    })
}

pub fn thread_abort(thread: u32) {
    BOOTSTRAP_STATE.with_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.thread_abort(thread);
        }
    });
}

pub fn wait_object_create(caller: u32) -> Result<Handle, WaitError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.wait_object_create(caller),
        None => Err(WaitError::InvalidCaller),
    })
}

pub fn wait_object_observe(caller: u32, cap: Handle) -> Result<u64, WaitError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.wait_object_observe(caller, cap),
        None => Err(WaitError::InvalidCaller),
    })
}

pub fn wait_object_signal(caller: u32, cap: Handle) -> Result<SignalOutcome, WaitError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.wait_object_signal(caller, cap),
        None => Err(WaitError::InvalidCaller),
    })
}

#[allow(clippy::too_many_arguments)]
pub fn wait_objects(
    caller: u32,
    cap0: Handle,
    observed0: u64,
    cap1: Handle,
    observed1: u64,
    mode: u64,
    timeout: u64,
    clock: WaitClock,
    now: u64,
) -> Result<WaitOutcome, WaitError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) if clock == WaitClock::Abstract => {
            state.wait_objects(caller, cap0, observed0, cap1, observed1, mode, timeout)
        }
        Some(state) => state.wait_objects_at(
            caller, cap0, observed0, cap1, observed1, mode, timeout, clock, now,
        ),
        None => Err(WaitError::InvalidCaller),
    })
}

pub fn wait_object_destroy(caller: u32, cap: Handle) -> Result<WaitWake, WaitError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.wait_object_destroy(caller, cap),
        None => Err(WaitError::InvalidCaller),
    })
}

/// M15a-2：在 syscall 入口推进超时等待（无 IRQ 时时间由 syscall 推进）。
pub fn expire_waits_global() -> WaitWake {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.expire_waits(state.now),
        None => WaitWake::empty(),
    })
}

#[cfg(not(feature = "percpu-sched"))]
pub fn earliest_ns_wait() -> Option<u64> {
    BOOTSTRAP_STATE.with(|slot| {
        let state = slot.as_ref()?;
        state.tasks.entries[..state.tasks.count]
            .iter()
            .flatten()
            .filter(|t| t.status == TaskStatus::BlockedWait)
            .filter_map(|t| t.wait_request)
            .filter(|r| r.clock == WaitClock::MonoNs)
            .filter_map(|r| r.deadline)
            .min()
    })
}

pub fn expire_physical_waits(now: (u64, Option<u64>)) -> WaitWake {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.expire_waits_on(None, Some(now)),
        None => WaitWake::empty(),
    })
}

pub fn wait_physical_deadline(
    caller: u32,
    deadline: u64,
    now: u64,
    clock: WaitClock,
) -> Result<WaitOutcome, WaitError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.wait_physical_deadline(caller, deadline, now, clock),
        None => Err(WaitError::InvalidCaller),
    })
}

/// 消费当前 Task 的 pending 等待结果（结果已在唤醒时注入 rax）。
pub fn take_wait_result(task: u32) -> Option<WaitResultCode> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .and_then(|state| state.tasks.find_mut(task))
            .and_then(|task| task.pending_wait_result.take())
    })
}

pub fn timer_set(caller: u32, deadline: Instant) -> Result<Handle, TimerError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.timer_set(caller, deadline),
        None => Err(TimerError::InvalidCaller),
    })
}

/// SPEC-082：全局 `timer_cancel`（§10.4）。
pub fn timer_cancel(caller: u32, cap: Handle) -> Result<TimerCancelOutcome, TimerError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.timer_cancel(caller, cap),
        None => Err(TimerError::InvalidCaller),
    })
}

/// SPEC-082：全局 `timer_destroy`（§10.5）。
pub fn timer_destroy(caller: u32, cap: Handle) -> Result<(), TimerError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.timer_destroy(caller, cap),
        None => Err(TimerError::InvalidCaller),
    })
}

pub fn dev_irq_create(caller: u32, line: u8) -> Result<(Handle, Handle), DeviceError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        slot.as_mut()
            .ok_or(DeviceError::InvalidCaller)?
            .dev_irq_create(caller, line)
    })
}

/// DG-7-2d：记录一次 storm 恢复；审计容量不足时静默（不得阻止恢复）。
pub fn note_irq_storm(line: u8) {
    BOOTSTRAP_STATE.with_mut(|slot| {
        if let Some(state) = slot.as_mut()
            && state.audit_can_append(1)
        {
            state.audit_append(AuditEvent::IrqStorm { line });
        }
    });
}

/// DG-7-2：全局 `dev_dma_register`。
pub fn dev_dma_register(
    caller: u32,
    cap: Handle,
    offset: u64,
    pages: usize,
    direction: u64,
) -> Result<DmaRegistration, DmaError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.dev_dma_register(caller, cap, offset, pages, direction),
        None => Err(DmaError::InvalidCaller),
    })
}

/// 7-F / DRV-1：把设备 BDF 绑定到调用任务的 IOMMU 域（仅 boot 服务映像）。
pub fn dev_iommu_bind(caller: u32, bdf: u16) -> Result<u16, crate::iommu::IommuError> {
    BOOTSTRAP_STATE.with(|slot| {
        let state = slot
            .as_ref()
            .ok_or(crate::iommu::IommuError::NotAuthorized)?;
        if !state.tasks.is_live(caller) || !state.device_authority(caller) {
            return Err(crate::iommu::IommuError::NotAuthorized);
        }
        crate::iommu::bind(state.vspace_owner(caller), bdf)
    })
}

/// DG-7-2：全局 `dev_dma_unregister`。
pub fn dev_dma_unregister(caller: u32, cap: Handle) -> Result<DmaRegistration, DmaError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.dev_dma_unregister(caller, cap),
        None => Err(DmaError::InvalidCaller),
    })
}
pub fn irq_line(caller: u32, cap: Handle) -> Result<u8, DeviceError> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .ok_or(DeviceError::InvalidCaller)?
            .irq_line(caller, cap)
    })
}
pub fn irq_for_cap(cap: Handle) -> Option<u8> {
    BOOTSTRAP_STATE.with(|slot| {
        let s = slot.as_ref()?;
        let ObjectRef::Device(id, DeviceKind::InterruptLine) = s.target_of(cap)? else {
            return None;
        };
        s.devices.find(id)?.irq().map(|(line, _)| line)
    })
}

pub fn irq_source(line: u8) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| {
        let state = slot.as_ref()?;
        for index in 0..state.devices.count {
            if let Some((irq, source)) = DEVICE_ARENA
                .get(state.devices.slice, index)
                .and_then(DeviceObject::irq)
                && irq == line
            {
                return Some(source);
            }
        }
        None
    })
}

/// SPEC-113：全局 `dev_ioport_create`（§15.5）。
pub fn dev_ioport_create(
    caller: u32,
    base_port: u16,
    port_count: u16,
) -> Result<Handle, DeviceError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.dev_ioport_create(caller, base_port, port_count),
        None => Err(DeviceError::InvalidCaller),
    })
}

/// DG-7-1c：全局 `dev_mmio_create`（§15 MMIO 窗口能力）。
pub fn dev_mmio_create(caller: u32, base_phys: u64, len: u64) -> Result<Handle, DeviceError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.dev_mmio_create(caller, base_phys, len),
        None => Err(DeviceError::InvalidCaller),
    })
}

/// DG-7-1c：全局 MMIO 受限映射（调用者自己的 vspace）。
#[allow(clippy::too_many_arguments)]
pub fn dev_mmio_map(
    caller: u32,
    cap: Handle,
    offset: u64,
    target_base: u64,
    len: u64,
    write: bool,
    root_phys: u64,
    phys_offset: u64,
) -> Result<(), DeviceError> {
    with_state_deferred(|state| {
        state.dev_mmio_map(
            caller,
            cap,
            offset,
            target_base,
            len,
            write,
            root_phys,
            phys_offset,
        )
    })
    .unwrap_or(Err(DeviceError::InvalidCaller))
}

/// DG-7-1c：全局 MMIO 解除映射。
pub fn dev_mmio_unmap(
    caller: u32,
    cap: Handle,
    target_base: u64,
    root_phys: u64,
    phys_offset: u64,
) -> Result<(), DeviceError> {
    with_state_deferred(|state| {
        state.dev_mmio_unmap(caller, cap, target_base, root_phys, phys_offset)
    })
    .unwrap_or(Err(DeviceError::InvalidCaller))
}

/// SPEC-113：全局受控端口写（§15.5）。`width` 为 1 或 4 字节。
pub fn dev_ioport_out(
    caller: u32,
    cap: Handle,
    port: u16,
    width: u8,
    value: u32,
) -> Result<(), DeviceError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.dev_ioport_out(caller, cap, port, width, value),
        None => Err(DeviceError::InvalidCaller),
    })
}

/// SPEC-113：全局受控端口读（§15.5）。`width` 为 1 或 4 字节。
pub fn dev_ioport_in(caller: u32, cap: Handle, port: u16, width: u8) -> Result<u32, DeviceError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.dev_ioport_in(caller, cap, port, width),
        None => Err(DeviceError::InvalidCaller),
    })
}

/// EXO-4A / §15.8：全局 `dev_destroy`。
pub fn dev_destroy(caller: u32, cap: Handle) -> Result<(), DeviceError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.dev_destroy(caller, cap),
        None => Err(DeviceError::InvalidCaller),
    })
}

/// SPEC-082：全局 `advance_time`（§10.3，`KernelActor` 内部迁移）。
pub fn advance_time(new_now: Instant) -> Result<(), TimerError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.advance_time(new_now),
        None => Err(TimerError::InvalidTime),
    })
}

/// SPEC-082：Timer 的审计汇总（供 `timer_ready` 见证）。
pub fn timer_audit() -> Option<TimerAudit> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().map(|state| state.timer_audit()))
}

/// SPEC-081：Namespace 路径操作的审计汇总（供 `namespace_ready` 见证）。
///
/// 供 `namespace_ready` 见证使用——计数直接从审计日志推导，不额外占状态。
pub fn namespace_audit() -> Option<NamespaceAudit> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().map(|state| state.namespace_audit()))
}

/// S2-D3：全局 `memseg_create`（§7.1）。
pub fn memseg_create(
    caller: u32,
    page_count: usize,
    allowed_access: Rights,
    phys_offset: u64,
) -> Result<Handle, MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.memseg_create(caller, page_count, allowed_access, phys_offset),
        None => Err(MemsegError::NotInstalled),
    })
}

/// S2-D3：全局 `memseg_map`（§7.2）。
#[allow(clippy::too_many_arguments)]
pub fn memseg_map(
    caller: u32,
    seg_cap: Handle,
    task_cap: Handle,
    seg_offset: u64,
    target_base: u64,
    page_count: usize,
    access: Rights,
    root_phys: u64,
    phys_offset: u64,
) -> Result<(), MemsegError> {
    with_state_deferred(|state| {
        state.memseg_map(
            caller,
            seg_cap,
            task_cap,
            seg_offset,
            target_base,
            page_count,
            access,
            root_phys,
            phys_offset,
        )
    })
    .unwrap_or(Err(MemsegError::NotInstalled))
}

/// S2-D3：全局 `memseg_unmap`（§7.3）。
pub fn memseg_unmap(
    caller: u32,
    task_cap: Handle,
    target_base: u64,
    page_count: usize,
    root_phys: u64,
    phys_offset: u64,
) -> Result<(), MemsegError> {
    let result = with_state_deferred(|state| {
        state.memseg_unmap(
            caller,
            task_cap,
            target_base,
            page_count,
            root_phys,
            phys_offset,
        )
    })
    .unwrap_or(Err(MemsegError::NotInstalled));
    if result.is_ok() {
        reclaim_segments_after_confirm();
    }
    result
}

/// COSIR §7.4 / M10：全局 `memseg_protect`。
#[allow(clippy::too_many_arguments)]
pub fn memseg_protect(
    caller: u32,
    task_cap: Handle,
    target_base: u64,
    page_count: usize,
    new_access: Rights,
    root_phys: u64,
    phys_offset: u64,
) -> Result<(), MemsegError> {
    with_state_deferred(|state| {
        state.memseg_protect(
            caller,
            task_cap,
            target_base,
            page_count,
            new_access,
            root_phys,
            phys_offset,
        )
    })
    .unwrap_or(Err(MemsegError::NotInstalled))
}

/// S2-D3：全局 `memseg_destroy`（§7.5）。
pub fn memseg_destroy(caller: u32, seg_cap: Handle) -> Result<(), MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.memseg_destroy(caller, seg_cap),
        None => Err(MemsegError::NotInstalled),
    })
}

/// S2-D2：全局 `cap_drop`（§4.5）。
pub fn drop_capability(caller: u32, cap: Handle) -> Result<(), DropError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.drop_capability(caller, cap),
        None => Err(DropError::NotInstalled),
    })
}

/// 切片 L：平台初始化——创建预定义异常源并实证一次 pending 直投（进入 CPL3 前调用）。
pub fn platform_init_exception_sources() -> Result<(), ExcError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.platform_init(),
        None => Err(ExcError::NotInstalled),
    })
}

/// 切片 R：全局平台 Segment 创建（真实 Segment 对象 + 内核持有的可授权根 Capability）。
pub fn platform_create_segment(
    id: u32,
    page_count: usize,
    allowed_access: Rights,
    phys_offset: u64,
) -> Result<(Handle, SegmentFrames), MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.platform_create_segment(id, page_count, allowed_access, phys_offset),
        None => Err(MemsegError::NotInstalled),
    })
}

/// 切片 R：平台 Segment 的第 `index` 帧。
pub fn platform_segment_frame(id: u32, index: usize) -> Result<u64, MemsegError> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.platform_segment_frame(id, index),
        None => Err(MemsegError::NotInstalled),
    })
}

/// 切片 R：为内核私有平台 Segment 追加一帧（COW 段 fault-time 私有页）。
pub fn platform_append_frame(id: u32) -> Result<u64, MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.platform_append_frame(id),
        None => Err(MemsegError::NotInstalled),
    })
}

/// 切片 R：铸 task 1 / task 2 的平台 Task Capability（须在 `platform_init` 之后）。
pub fn platform_prepare_task_caps() -> Result<(), MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.platform_prepare_task_caps(),
        None => Err(MemsegError::NotInstalled),
    })
}

/// SPEC-066：按属主移交平台段 / Task Capability。
///
/// 必须在 bring-up 全部 `map_region` 之后、进入用户态之前调用（见
/// [`BootstrapState::handover_platform_caps`]）。未安装状态归为 `NoSuchCapability`
/// ——与「槽/对象不存在」同一失败语义。
pub fn handover_platform_caps() -> Result<(), CapabilityPositionError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.handover_platform_caps(),
        None => Err(CapabilityPositionError::NoSuchCapability),
    })
}

/// 切片 S：播种用户 IPC 见证所需的两条 Capability（须在 `platform_prepare_task_caps` 之后）。
pub fn prepare_user_ipc_caps() -> Result<(), MemsegError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.prepare_user_ipc_caps(),
        None => Err(MemsegError::NotInstalled),
    })
}

/// 切片 S：句柄是否指向某个 Task（供 syscall 层派生目标根）。
pub fn task_of_cap(cap: Handle) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.task_of_cap(cap),
        None => None,
    })
}

/// SPEC-112：句柄是否指向一个**活的** `Segment` 对象（供内核见证核验服务持有的持久化段）。
pub fn segment_of_cap(cap: Handle) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.segment_of_cap(cap),
        None => None,
    })
}

/// SPEC-114：句柄是否指向一个**活的** `Device` 对象（供内核见证核验驱动持有的端口环）。
pub fn device_of_cap(cap: Handle) -> Option<u32> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.device_of_cap(cap),
        None => None,
    })
}

/// 切片 S：接收者是否处于 `BlockedRecv`（供 `SYS_SEND` 判定投递路径）。
pub fn is_blocked_recv_global(task_id: u32) -> bool {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.tasks.is_blocked_recv(task_id),
        None => false,
    })
}

/// 切片 S：取走某个 Task 的 pending 消息（直投后由 `SYS_SEND` 消费，避免被后续 `SYS_RECV` 重复投递）。
pub fn take_pending_global(task_id: u32) -> Option<IpcMessage> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.tasks.take_pending(task_id),
        None => None,
    })
}

/// 切片 S：全局发送（接收者绑定的授权在 `BootstrapState` 内完成）。
pub fn send_message_with_capabilities(
    sender: u32,
    receiver: u32,
    send_cap: Handle,
    payload: u64,
    capability_ids: &[Handle],
) -> Result<bool, IpcError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.send_message_with_capabilities(
            sender,
            receiver,
            send_cap,
            payload,
            capability_ids,
        ),
        None => Err(IpcError::NoSuchTask),
    })
}

/// R6：`SYS_SEND` 前段的单锁合并预检：授权、目标核对与阻塞快照。
///
/// 与 `send_call` 原先依次调用 `authorize` → `task_of_cap` → `is_blocked_recv_global`
/// 的顺序和结果相同（未安装状态同样映射为 NotAuthorized → EACCES）；只取一次
/// `BOOTSTRAP_STATE` 锁（全局锁 3 → 1）。
pub fn send_preflight_authorized(
    sender: u32,
    receiver: u32,
    send_cap: Handle,
) -> Result<bool, IpcError> {
    BOOTSTRAP_STATE.with(|slot| {
        let Some(state) = slot.as_ref() else {
            return Err(IpcError::NotAuthorized);
        };
        if state.authorize(sender, send_cap, Right::TaskSend).is_err()
            || state.task_of_cap(send_cap) != Some(receiver)
        {
            return Err(IpcError::NotAuthorized);
        }
        Ok(state.tasks.is_blocked_recv(receiver))
    })
}

/// 切片 S：全局接收（空队列时会把接收者置为 `BlockedRecv`）。
pub fn receive_message(receiver: u32) -> Result<IpcMessage, IpcError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.receive_message(receiver),
        None => Err(IpcError::NoSuchTask),
    })
}

pub fn receive_message_nonblock(receiver: u32) -> Result<IpcMessage, IpcError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.receive_message_nonblock(receiver),
        None => Err(IpcError::NoSuchTask),
    })
}

/// 切片 R：读取平台段对象化见证记录（供 `platform_segments_ready` 事件）。
pub fn platform_segments_record() -> Result<PlatformSegmentsRecord, BootstrapError> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => Ok(state.platform_segments_record()),
        None => Err(BootstrapError::InvalidAuthority),
    })
}

/// 切片 L：全局订阅查询（供 syscall 层使用）。
pub fn exc_subscribe(caller: u32, cap: Handle, kind: ExcKind) -> Result<u32, ExcError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.exc_subscribe(caller, cap, kind),
        None => Err(ExcError::NotInstalled),
    })
}

/// 切片 L：全局取消订阅（供 syscall 层使用）。
pub fn exc_unsubscribe(caller: u32, cap: Handle) -> Result<u32, ExcError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.exc_unsubscribe(caller, cap),
        None => Err(ExcError::NotInstalled),
    })
}

/// 切片 L：读取异常相关 Audit 计数（授权表未安装时返回 `None`）。
pub fn exc_audit_counts() -> Option<ExcAuditCounts> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().map(|state| state.exc_audit_counts()))
}

/// 切片 L：读取平台初始化期间的 pending 递送留证。
pub fn exc_boot_record() -> Option<ExcBootRecord> {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().and_then(|state| state.exc_boot))
}

/// 切片 M：把 `task_id` 从 Running 让出为 Ready（协作式调度用）。
pub fn yield_task_global(task_id: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.yield_task(task_id),
        None => Err(TaskError::NoSuchTask),
    })
}

/// 切片 M：把 Ready 的 `task_id` 调度为 Running（协作式调度用）。
pub fn schedule_task_global(task_id: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.schedule_task(task_id),
        None => Err(TaskError::NoSuchTask),
    })
}

/// P5-3b-5：反向丢唤醒矩阵的发送凭据槽（task 2 持有、目标 `Task(1)`）。
///
/// 落在探针镜像未使用的低空闲区（9..32）；默认镜像不调用播种函数，槽位布局不变。
#[cfg(feature = "sched-percpu-probe")]
pub const PROBE_TASK1_SEND_CAP_SLOT: u32 = 31;
#[cfg(feature = "sched-percpu-probe")]
pub const PROBE_TASK1_SEND_CAP_HANDLE: Handle =
    cap_handle(PROBE_TASK1_SEND_CAP_SLOT, INITIAL_CAP_GENERATION);

/// P5-3b-5：为 task 2 铸一条目标 `Task(1)` 的 `TaskSend` 凭据（仅探针镜像）。
///
/// 默认镜像不调用，故不改变既有 usercap 固定块与默认 boot 能力布局。
#[cfg(feature = "sched-percpu-probe")]
pub fn probe_grant_reverse_send() -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or(TaskError::NoSuchTask)?;
        state
            .mint_root_capability_at(
                CapabilityLocation::HeldByTask(2),
                PROBE_TASK1_SEND_CAP_SLOT,
                TASK2_SEND_RIGHTS,
                ObjectRef::Task(1),
            )
            .map(|_| ())
            .map_err(|_| TaskError::CapacityExceeded)
    })
}

/// P5-3b-3：为平台直接创建的 Task 建立独立 Process（每个 Task 为自身 leader）。
///
/// `platform_init` 只用 `create_task` 建记录，不建 Process；而 `SYS_FORK` 的准入要求
/// 调用者是某个 Process 的单线程成员。探针任务在发布前经本函数补齐这一结构。
#[cfg(feature = "sched-percpu-probe")]
pub fn probe_ensure_process(task: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or(TaskError::NoSuchTask)?;
        if state.process_of(task).is_some() {
            return Ok(());
        }
        let process = state
            .create_process(task)
            .ok_or(TaskError::CapacityExceeded)?;
        if !state.attach_thread(process, task) {
            return Err(TaskError::CapacityExceeded);
        }
        Ok(())
    })
}

/// STAB-1j：把 `thread` 从所在 Process 摘出，建立以它为 leader 的新 Process。
///
/// 探针用：`thread_create` 只能把线程挂到调用者 Process；跨 CPU 进程组退出用例
/// 需要 leader 与另一成员分处两个 CPU，故先建独立 Process 再挂第二线程。
#[cfg(feature = "sched-percpu-probe")]
pub fn probe_rehome_as_leader(thread: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or(TaskError::NoSuchTask)?;
        state.detach_thread(thread);
        let process = state
            .create_process(thread)
            .ok_or(TaskError::CapacityExceeded)?;
        if !state.attach_thread(process, thread) {
            return Err(TaskError::CapacityExceeded);
        }
        Ok(())
    })
}

/// P5-3b-3：把当前 Running 任务置 `BlockedRecv`（探针停放语义）。
///
/// 仅 `sched-percpu-probe` 镜像使用：探针任务以真实阻塞状态退出 CPU，而不是留下
/// 一个仍标 `Running` 的假任务。
#[cfg(feature = "sched-percpu-probe")]
pub fn probe_block_recv_global(task_id: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.block_recv_task(task_id),
        None => Err(TaskError::NoSuchTask),
    })
}

/// 切片 M：读取任务状态（授权表未安装或任务不存在时返回 `None`）。
pub fn task_status(task_id: u32) -> Option<TaskStatus> {
    BOOTSTRAP_STATE.with(|slot| {
        slot.as_ref()
            .and_then(|state| state.tasks.status_of(task_id))
    })
}

/// Other unconfigured hardware traps retain the abstract Faulted contract.
/// Lazily create a matching single-kind source rather than mislabeling #UD/#DE
/// as a page-fault notification. C personalities normally consume their routes.
pub fn fault_hardware_global(task_id: u32, kind: ExcKind) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or(TaskError::NoSuchTask)?;
        if state.tasks.status_of(task_id) != Some(TaskStatus::Running) {
            return Err(TaskError::NotRunning);
        }
        if !state.audit.can_append(2) {
            return Err(TaskError::AuditFull);
        }
        let source = state
            .exc_sources
            .entries
            .iter()
            .flatten()
            .find(|s| s.kind == kind)
            .map(|s| s.id);
        let source = match source {
            Some(source) => source,
            None => {
                state
                    .exc_source_create(kind)
                    .map_err(|_| TaskError::CapacityExceeded)?
                    .0
            }
        };
        state.tasks.fault(task_id, source, kind)?;
        state.audit.append(AuditEvent::TaskStateChanged {
            task_id,
            status: TaskStatus::Faulted,
        });
        Ok(())
    })
}

/// 硬件 #PF：当前 Running 任务进入 Faulted，保留唯一 pending_exc 与审计记录。
pub fn fault_running_global(task_id: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| {
        let state = slot.as_mut().ok_or(TaskError::NoSuchTask)?;
        if !state.audit.can_append(1) {
            return Err(TaskError::AuditFull);
        }
        state
            .tasks
            .fault(task_id, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)?;
        state.audit.append(AuditEvent::TaskStateChanged {
            task_id,
            status: TaskStatus::Faulted,
        });
        Ok(())
    })
}

/// 切片 N：把 `task_id` 置为 BlockedRecv（`SYS_EXC_WAIT` 阻塞调用者用）。
pub fn block_recv_global(task_id: u32) -> Result<(), TaskError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.block_recv_task(task_id),
        None => Err(TaskError::NoSuchTask),
    })
}

/// 切片 N：内核 actor 触发一次 `raise_exception`（供 `SYS_TRAP` 使用）。
pub fn exc_raise(source_id: u32, kind: ExcKind) -> Result<RaiseOutcome, ExcError> {
    BOOTSTRAP_STATE.with_mut(|slot| match slot.as_mut() {
        Some(state) => state.exc_raise(source_id, kind),
        None => Err(ExcError::NotInstalled),
    })
}

/// 切片 N：查询 `caller` 是否已订阅 `cap` 所指源的 `kind`。
pub fn exc_subscribed(caller: u32, cap: Handle, kind: ExcKind) -> Result<u32, ExcError> {
    BOOTSTRAP_STATE.with(|slot| match slot.as_ref() {
        Some(state) => state.exc_subscribed(caller, cap, kind),
        None => Err(ExcError::NotInstalled),
    })
}

#[cfg(test)]
mod tests {
    use super::WaitClock;
    use super::{
        AuditError, AuditEvent, AuthError, AuthorityError, BootstrapError, BootstrapState,
        CapabilityLocation, CapabilityPositionError, DEVICE_IOPORT_RIGHTS, DEVICE_MMIO_RIGHTS,
        DeriveError, DeviceError, DeviceRange, DmaDirection, DmaRegistration, DmaRegistrations,
        DropError, EXC_PAGE_FAULT_HANDLE, EXC_SOURCE_RIGHTS, EXC_SYSCALL_TRAP_HANDLE, ExcError,
        ExcKind, ExcResumeError, GroupError, GroupOpError, Handle, IMAGE_CAP_HANDLE,
        IMAGE_CAP_SLOT, IMAGE_RIGHTS, IMAGE_SEGMENT_ID, INIT_NAMESPACE_ID, INIT_TASK_ID,
        INITIAL_CAP_GENERATION, INITIAL_CAPABILITY_COUNT, InitialObject, IpcError, IpcQueue,
        KERNEL_ACTOR, LOCAL_NODE, MAX_CAPABILITIES_PER_SPACE, MAX_CAPABILITY_SLOTS, MAX_DEVICES,
        MAX_MAPPED_PAGES_PER_SPACE, MAX_NAMESPACE_OBJECTS, MAX_QUEUED_MESSAGES_PER_SPACE,
        MAX_SEGMENT_FRAMES, MAX_SEGMENT_FRAMES_PER_SPACE, MAX_TASKS_PER_SPACE, MemsegError,
        MmioMapping, NAMESPACE_CAP_HANDLE, NAMESPACE_RIGHTS, NS_ROOT_CAP_SLOT_BASE, NsError,
        ObjectRef, PAGE_FAULT_SOURCE_ID, PLATFORM_SEGMENT_CAP_SLOT_BASE, PLATFORM_SEGMENT_COUNT,
        PLATFORM_SEGMENT_ID_FIRST, PLATFORM_SEGMENT_ID_LAST, PLATFORM_TASK_RIGHTS,
        PLATFORM_TASK1_CAP_HANDLE, PLATFORM_TASK2_CAP_HANDLE, Path, PendingExc, ProcessExit,
        RECLAIM_NEGATIVE_TASK_ID, RECLAIM_WITNESS_TASK_ID, SEGMENT_ROOT_RIGHTS,
        SERVICE_STACK_CAP_SLOT, SYSCALL_TRAP_SOURCE_ID, SegmentFrames, SegmentObject,
        TASK_CAP_HANDLE, TASK_RIGHTS, TASK2_SELF_CAP_HANDLE, TASK2_SEND_CAP_HANDLE, TIMER_RIGHTS,
        TaskError, TaskKind, TaskStatus, ThreadError, TimerCancelOutcome, TimerCancelReason,
        TimerError, TimerState, USER_IPC_CAP_SLOT_BASE, USER_SEGMENT_ID_FIRST, VspaceEntry,
        Wait4Error, Wait4Outcome, WaitError, WaitOutcome, WaitResultCode, create_snapshot,
        create_state, entry_in_image, platform_segment_cap_handle, platform_segment_cap_slot,
        platform_segment_is_direct,
    };
    use super::{MANAGER_TASK_RIGHTS, WAIT_RIGHTS};
    use crate::mem::FrameInventory;
    use crate::rights::{DeviceKind, ObjectKind, Right, Rights};

    #[test]
    fn resume_buffer_rejects_overflow_and_bounds_without_mutation() {
        let mut buffer = super::ResumeFrameBuffer([0x5a; super::RESUME_FRAME_BUFFER_LEN]);
        for offset in (0..=super::RESUME_FRAME_BUFFER_LEN + 1).chain([usize::MAX, usize::MAX - 100])
        {
            for len in [
                0,
                1,
                crate::exc::SRET_FRAME_LEN,
                super::RESUME_FRAME_BUFFER_LEN,
            ] {
                let input = [0x33; super::RESUME_FRAME_BUFFER_LEN];
                let before = buffer.0;
                let valid = offset <= before.len() && len <= before.len() - offset;
                assert_eq!(buffer.install(offset, &input[..len]).is_ok(), valid);
                if !valid {
                    assert_eq!(buffer.0, before);
                }
            }
            assert_eq!(
                buffer.frame(offset).is_some(),
                offset <= super::RESUME_FRAME_BUFFER_LEN - crate::exc::SRET_FRAME_LEN
            );
        }
    }

    #[test]
    fn resume_buffer_consumes_only_the_successfully_committed_window() {
        use super::{ExcResumeError, RESUME_FRAME_BUFFER_LEN, ResumeFrameBuffer};
        let mut buffer = ResumeFrameBuffer([0x5a; RESUME_FRAME_BUFFER_LEN]);
        for offset in [
            0,
            1,
            RESUME_FRAME_BUFFER_LEN - crate::exc::SRET_FRAME_LEN,
            usize::MAX,
        ] {
            let before = buffer.0;
            let mut called = false;
            let result: Result<(), _> = buffer.consume(offset, |_| {
                called = true;
                Err(ExcResumeError::AuditFull)
            });
            assert_eq!(
                result,
                Err(if offset == usize::MAX {
                    ExcResumeError::OutOfBounds
                } else {
                    ExcResumeError::AuditFull
                })
            );
            assert_eq!(called, offset != usize::MAX);
            assert_eq!(buffer.0, before);
        }
        let offset = 7;
        let result = buffer.consume(offset, |frame| {
            assert_eq!(frame, &[0x5a; crate::exc::SRET_FRAME_LEN]);
            Ok(42)
        });
        assert_eq!(result, Ok(42));
        assert!(buffer.0[..offset].iter().all(|&b| b == 0x5a));
        assert_eq!(buffer.frame(offset), Some([0; crate::exc::SRET_FRAME_LEN]));
        assert!(
            buffer.0[offset + crate::exc::SRET_FRAME_LEN..]
                .iter()
                .all(|&b| b == 0x5a)
        );
    }

    #[test]
    fn tlb_flush_only_for_current_root() {
        assert!(super::needs_local_tlb_flush(0x1000, Some(0x1000)));
        assert!(!super::needs_local_tlb_flush(0x2000, Some(0x1000)));
        assert!(!super::needs_local_tlb_flush(0x1000, None));
    }

    /// 测试用权限解析（非法串直接 panic，暴露出测试自身的错误）。
    pub(super) fn rights(text: &str) -> Rights {
        Rights::parse(text).expect("test rights text parses")
    }

    fn inventory() -> FrameInventory {
        FrameInventory {
            usable_frames: 16,
            image_frames: 3,
            free_frames: 16,
            usable_regions: 1,
            kernel_phys_start: 0x1000_0000,
            kernel_phys_end: 0x1000_3000,
        }
    }

    pub(super) fn fresh_state() -> super::BootstrapState {
        create_state(0x4000_0000, 0x3000, 0x4000_0100, &inventory()).unwrap()
    }

    /// ISSUE-CAP-001 反例：不可信 ring3 可构造**格式合法但槽索引越界**的句柄
    /// （`0xffff_ffff_ffff_ffea`：index `0xffffffea` ≥ `MAX_CAPABILITY_SLOTS`、generation 非零）。
    /// 此类句柄在解码边界即被拒，且三张按槽直索引的表一律安全失败（`None`/`false`），不得 panic。
    #[test]
    fn malformed_out_of_range_handles_fail_safety_not_panic() {
        let mut state = fresh_state();
        let bad = Handle::decode(0xffff_ffff_ffff_ffea).expect("format-valid, range-invalid");
        assert!(bad.index() as usize >= MAX_CAPABILITY_SLOTS);
        let before = state;

        // 解码边界（syscall/协议入口）拒绝越界索引。
        assert_eq!(
            state.decode_handle(0xffff_ffff_ffff_ffea),
            Err(AuthError::MalformedHandle)
        );
        // 记录 / 位置 / 槽三张表的按槽访问都安全失败。
        assert!(state.records.find(bad).is_none());
        assert!(state.positions.find(bad).is_none());
        assert!(state.holder_of(bad).is_none());
        assert!(state.rights_of(bad).is_none());
        assert!(state.target_of(bad).is_none());
        assert_eq!(
            state.authorize(INIT_TASK_ID, bad, Right::SegMapR),
            Err(AuthError::NoSuchCapability)
        );
        assert!(!state.positions.remove(bad));
        // 全部为纯查询/拒绝，状态逐字段不变。
        assert_eq!(state, before);
    }

    // -----------------------------------------------------------------------
    // SPEC-081：§11 Namespace 路径操作
    // -----------------------------------------------------------------------

    fn path(text: &str) -> Path {
        Path::parse(text.as_bytes()).expect("test path parses")
    }

    fn ns_of(state: &super::BootstrapState, cap: Handle) -> u32 {
        match state.target_of(cap) {
            Some(ObjectRef::Namespace(id)) => id,
            _ => panic!("cap does not target a namespace"),
        }
    }

    /// DG-3：域预算只拒绝耗尽的域；全局保留保证内核域用户域满后仍能追加。
    #[test]
    fn audit_domain_budget_and_kernel_reserve_isolate_domains() {
        let mut state = fresh_state();
        let event = AuditEvent::MessageSent {
            message_id: 1,
            sender: 0,
            receiver: 0,
        };
        let index = state.audit.domain_index(2);
        super::AUDIT_DOMAIN_ARENA.with_mut(|arena| {
            arena[index] = (super::AUDIT_DOMAIN_LIMIT - 1) as u16;
        });
        assert!(state.audit.can_append_for(2, 1));
        assert!(!state.audit.can_append_for(2, 2));
        assert!(state.audit.can_append_for(3, 1));
        state.audit.append_for(2, event);
        assert_eq!(state.audit.domain_used(2), super::AUDIT_DOMAIN_LIMIT);
        assert!(!state.audit.can_append_for(2, 1));
        // 域 3 与内核域不受域 2 耗尽影响。
        state.audit.append_for(3, event);
        assert_eq!(state.audit.domain_used(3), 1);

        // 用户域合计到达全局保留线：只拒绝用户域，内核域仍有保留余量。
        state.audit.count = super::MAX_AUDIT_EVENTS - super::AUDIT_KERNEL_RESERVE;
        assert!(!state.audit.can_append_for(3, 1));
        assert!(state.audit.can_append_for(super::KERNEL_ACTOR, 1));
        state.audit.append_for(super::KERNEL_ACTOR, event);
        assert_eq!(
            state.audit.count,
            super::MAX_AUDIT_EVENTS - super::AUDIT_KERNEL_RESERVE + 1
        );
    }

    /// DG-3：审计域取本 CPU 当前任务的能力空间；无任务/越界归内核域 0。
    #[test]
    fn audit_domain_tracks_the_current_task_space() {
        let _serial = super::audit_domain_test_lock();
        super::set_test_audit_domain(None);
        let state = fresh_state();
        let current = crate::cpu::local::current_task();
        let expected = if current == 0 {
            super::KERNEL_ACTOR
        } else {
            let space = state.space_of(current);
            if (space as usize) < super::MAX_TASKS {
                space
            } else {
                super::KERNEL_ACTOR
            }
        };
        assert_eq!(state.audit_domain(), expected);
    }

    #[test]
    fn audit_trace_reconstructs_parent_and_position_without_mutating() {
        let mut state = fresh_state();
        let child = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .expect("derive");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("x"), child)
            .expect("bind");
        assert_eq!(
            state.audit_trace(INIT_TASK_ID, child),
            Err(AuditError::NotHeld)
        );
        state
            .ns_unbind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("x"))
            .expect("unbind");
        let before = state.audit_len();
        let trace = state.audit_trace(INIT_TASK_ID, child).expect("query");
        let mut scratch = super::AuditTrace::EMPTY;
        state
            .audit_trace_into(INIT_TASK_ID, IMAGE_CAP_HANDLE, &mut scratch)
            .unwrap();
        state
            .audit_trace_into(INIT_TASK_ID, child, &mut scratch)
            .unwrap();
        assert_eq!(scratch, trace);
        assert_eq!(&trace.chain[..trace.chain_len], &[IMAGE_CAP_HANDLE, child]);
        // IMAGE_CAP 的初始铸造事件现在也入审计（§14 步骤 9），故根链上 minted = 1。
        assert_eq!((trace.minted, trace.derived, trace.moves), (1, 1, 2));
        assert_eq!((trace.created, trace.destroyed), (1, 0));
        assert!(trace.target_live && trace.origin_none);
        assert_eq!(state.audit_len(), before);
    }

    #[test]
    fn capability_history_retains_a_thousand_retired_identities_and_fails_at_capacity() {
        let mut state = fresh_state();
        let initial = state.cap_history_count;
        let mut first = None;
        while state.cap_history_count < super::MAX_CAPABILITY_HISTORY {
            let cap = state
                .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
                .unwrap();
            first.get_or_insert(cap);
            state.drop_capability(INIT_TASK_ID, cap).unwrap();
        }
        assert!(state.cap_history_count - initial >= 1000);
        assert!(state.capability_history_record(first.unwrap()).is_some());
        let before = state;
        assert_eq!(
            state.derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR")),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn audit_trace_separates_same_id_object_kinds() {
        let mut state = fresh_state();
        let timer = state.timer_set(INIT_TASK_ID, 5).expect("timer");
        state
            .timer_destroy(INIT_TASK_ID, timer)
            .expect("destroy timer");
        let timer_trace = state
            .audit_trace(INIT_TASK_ID, timer)
            .expect("audit destroyed timer");
        assert_eq!((timer_trace.created, timer_trace.destroyed), (1, 1));
        let _device = state
            .dev_ioport_create(INIT_TASK_ID, 0x3f8, 8)
            .expect("device");
        let namespace = state
            .audit_trace(INIT_TASK_ID, NAMESPACE_CAP_HANDLE)
            .expect("audit namespace");
        assert_eq!((namespace.created, namespace.destroyed), (1, 0));
        let task = state
            .audit_trace(INIT_TASK_ID, TASK_CAP_HANDLE)
            .expect("audit task");
        assert_eq!((task.created, task.destroyed), (1, 0));
    }

    #[test]
    fn audit_trace_follows_a_dropped_and_reused_parent_slot() {
        let mut state = fresh_state();
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("parent");
        let child = state
            .derive_capability(INIT_TASK_ID, parent, rights("SegMapR"))
            .expect("child");
        state
            .drop_capability(INIT_TASK_ID, parent)
            .expect("drop parent");
        let replacement = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .expect("reuse slot");
        assert_eq!(parent.index(), replacement.index());
        assert_ne!(parent, replacement);
        let trace = state.audit_trace(INIT_TASK_ID, child).expect("query child");
        assert_eq!(
            &trace.chain[..trace.chain_len],
            &[IMAGE_CAP_HANDLE, parent, child]
        );
        assert_eq!(trace.derived, 2);
    }

    #[test]
    fn audit_trace_follows_history_beyond_concurrent_slot_count() {
        let mut state = fresh_state();
        let mut parent = IMAGE_CAP_HANDLE;
        for _ in 0..MAX_CAPABILITY_SLOTS {
            let child = state
                .derive_capability(INIT_TASK_ID, parent, rights("Derive,SegMapR"))
                .expect("derive child");
            if parent != IMAGE_CAP_HANDLE {
                state
                    .drop_capability(INIT_TASK_ID, parent)
                    .expect("drop old parent");
            }
            parent = child;
        }
        let trace = state
            .audit_trace(INIT_TASK_ID, parent)
            .expect("long historical chain remains auditable");
        assert_eq!(trace.chain_len, MAX_CAPABILITY_SLOTS + 1);
        assert_eq!(trace.derived as usize, MAX_CAPABILITY_SLOTS);
    }

    #[test]
    fn audit_trace_accepts_a_held_capability_with_dead_target() {
        let mut state = fresh_state();
        let ns = state.ns_create(INIT_TASK_ID).expect("create");
        state.ns_destroy(INIT_TASK_ID, ns).expect("destroy");
        let trace = state
            .audit_trace(INIT_TASK_ID, ns)
            .expect("dead target is queryable");
        assert_eq!(&trace.chain[..trace.chain_len], &[ns]);
        assert_eq!(trace.minted, 1);
        assert_eq!((trace.created, trace.destroyed), (1, 1));
        assert!(!trace.target_live);
    }

    #[test]
    fn audit_trace_rejects_invalid_caller_cap_and_foreign_holder() {
        let mut state = fresh_state();
        assert_eq!(
            state.audit_trace(99, IMAGE_CAP_HANDLE),
            Err(AuditError::InvalidCaller)
        );
        assert_eq!(
            state.audit_trace(INIT_TASK_ID, Handle::ZERO),
            Err(AuditError::InvalidCap)
        );
        state.create_task(2).expect("task");
        assert_eq!(
            state.audit_trace(2, IMAGE_CAP_HANDLE),
            Err(AuditError::NotHeld)
        );
    }

    #[test]
    fn ns_create_mints_a_root_capability_in_the_reserved_slot_range() {
        let mut state = fresh_state();
        assert_eq!(state.namespace_count, 1);
        let cap = state.ns_create(INIT_TASK_ID).expect("create succeeds");
        assert_eq!(cap.index(), NS_ROOT_CAP_SLOT_BASE);
        assert_eq!(cap.generation(), INITIAL_CAP_GENERATION);
        assert_eq!(state.namespace_count, 2);
        assert_eq!(ns_of(&state, cap), 2);
        assert_eq!(state.holder_of(cap), Some(INIT_TASK_ID));
        assert_eq!(state.rights_of(cap), Some(NAMESPACE_RIGHTS));
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::CapabilityMinted { cap: minted, holder }
                if *minted == cap && *holder == INIT_TASK_ID
        )));
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::ObjectCreated {
                object_id: 2,
                kind: ObjectKind::Namespace
            }
        )));
    }

    /// ISSUE-CAP-002：Namespace 根 cap 预留区间必须与 usercap 固定块、`UNSET_CAP` 哨兵
    /// 与服务栈槽**结构上不相交**——这是原 52..59 基址与 usercap 47..56 重叠致
    /// `ns_create` 只剩 3 槽的回归守卫。
    #[test]
    fn ns_reserved_range_is_disjoint_from_fixed_cap_slots() {
        const UNSET_CAP_SLOT: u32 = 60;
        let ns_start = NS_ROOT_CAP_SLOT_BASE;
        let ns_end = ns_start + MAX_NAMESPACE_OBJECTS as u32;
        // usercap 固定块 = [USER_IPC_CAP_SLOT_BASE, USER_IPC_CAP_SLOT_BASE + 13)（+0/+1 切片 S，
        // +2/+3 task_create，+4 task4，+5 client，+6 service，+7..+9 service2，+10..+12 servicemgr）。
        let usercap_end = USER_IPC_CAP_SLOT_BASE + 13;
        assert!(
            ns_end <= MAX_CAPABILITY_SLOTS as u32,
            "NS 预留区间必须落在槽位空间内"
        );
        assert!(
            usercap_end <= ns_start,
            "usercap 固定块必须整体位于 NS 预留区间之下（原重叠缺陷）"
        );
        assert!(
            SERVICE_STACK_CAP_SLOT < ns_start && SERVICE_STACK_CAP_SLOT > UNSET_CAP_SLOT,
            "服务栈槽须避开 UNSET_CAP 哨兵并落在 NS 区间之下"
        );
    }

    #[test]
    fn ns_create_rejects_a_non_live_caller() {
        let mut state = fresh_state();
        assert_eq!(state.ns_create(2), Err(NsError::InvalidCaller));
    }

    #[test]
    fn ns_bind_moves_the_capability_into_the_namespace() {
        let mut state = fresh_state();
        state
            .ns_bind(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("lib"),
                IMAGE_CAP_HANDLE,
            )
            .expect("bind succeeds");
        assert_eq!(
            state
                .positions
                .find(IMAGE_CAP_HANDLE)
                .map(|position| position.location),
            Some(CapabilityLocation::InNamespace(1))
        );
        // 位于命名空间中的 Capability 没有 Task 持有者——`derive`/`drop` 因此自然拒绝它。
        assert_eq!(state.holder_of(IMAGE_CAP_HANDLE), None);
        assert_eq!(state.ns_entries.count_in(1), 1);
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::NsBound { ns: 1, cap, .. } if *cap == IMAGE_CAP_HANDLE
        )));
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::CapabilityMoved {
                cap,
                from: CapabilityLocation::HeldByTask(INIT_TASK_ID),
                to: CapabilityLocation::InNamespace(1),
            } if *cap == IMAGE_CAP_HANDLE
        )));
    }

    #[test]
    fn ns_bind_rejects_overlap_including_ancestors_and_descendants() {
        let mut state = fresh_state();
        let first = state.ns_create(INIT_TASK_ID).expect("create");
        let second = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("a"), first)
            .expect("first bind");
        // 同名条目。
        assert_eq!(
            state.ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("a"), second),
            Err(NsError::Overlap)
        );
        // 终端祖先（`a` 是 `a/b` 的严格前缀）。
        assert_eq!(
            state.ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("a/b"), second),
            Err(NsError::Overlap)
        );
        // 后代条目（先绑 `c/d`，再绑 `c`）。
        let third = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("c/d"), second)
            .expect("bind descendant");
        assert_eq!(
            state.ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("c"), third),
            Err(NsError::Overlap)
        );
    }

    #[test]
    fn ns_bind_rejects_a_structural_root_namespace_capability() {
        let mut state = fresh_state();
        assert_eq!(
            state.ns_bind(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("root"),
                NAMESPACE_CAP_HANDLE
            ),
            Err(NsError::StructuralCap)
        );
    }

    #[test]
    fn destroyed_namespace_id_cannot_resurrect_stale_capability() {
        let mut state = fresh_state();
        let old = state.ns_create(INIT_TASK_ID).expect("create old");
        let old_target = state.target_of(old);
        state.ns_destroy(INIT_TASK_ID, old).expect("destroy old");
        assert!(!state.target_live(old_target.unwrap()));
        let new = state.ns_create(INIT_TASK_ID).expect("create new");
        assert_ne!(state.target_of(new), old_target);
        assert!(!state.target_live(old_target.unwrap()));
    }

    #[test]
    fn ns_bind_rejects_missing_rights_and_foreign_namespaces() {
        let mut state = fresh_state();
        let cap = state.ns_create(INIT_TASK_ID).expect("create");
        // `cap` 只含 NsResolve/NsBind/... 但没有 Init 的根 cap 那种……用 Segment cap 当 ns_cap：
        assert_eq!(
            state.ns_bind(INIT_TASK_ID, IMAGE_CAP_HANDLE, path("x"), cap),
            Err(NsError::InvalidNamespace)
        );
        // ns_cap 是 TASK cap（也不是 Namespace）。
        assert_eq!(
            state.ns_bind(INIT_TASK_ID, TASK_CAP_HANDLE, path("x"), cap),
            Err(NsError::InvalidNamespace)
        );
    }

    #[test]
    fn ns_unbind_returns_the_capability_to_the_caller() {
        let mut state = fresh_state();
        let cap = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib"), cap)
            .expect("bind");
        let returned = state
            .ns_unbind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib"))
            .expect("unbind");
        assert_eq!(returned, cap);
        assert_eq!(state.holder_of(cap), Some(INIT_TASK_ID));
        assert_eq!(state.ns_entries.count_in(1), 0);
        assert_eq!(
            state.ns_unbind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib")),
            Err(NsError::NotFound)
        );
    }

    #[test]
    fn ns_unbind_rejects_a_mount_entry() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_mount(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("mnt"), a)
            .expect("mount");
        assert_eq!(
            state.ns_unbind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("mnt")),
            Err(NsError::NotFound)
        );
    }

    /// STAB-3：撤销后 Namespace 保留失效身份；槽位可被复用，但旧条目不得借新句柄
    /// 获得授权，释放时也不得移动新句柄的位置。
    #[test]
    fn revoke_crosses_retired_parent_without_touching_reused_slot() {
        for bound in [false, true] {
            let mut state = fresh_state();
            let derive = |s: &mut BootstrapState, from| {
                s.derive_capability(INIT_TASK_ID, from, rights("Derive,SegMapR"))
                    .unwrap()
            };
            let root = derive(&mut state, IMAGE_CAP_HANDLE);
            let middle = derive(&mut state, root);
            let leaf = derive(&mut state, middle);
            if bound {
                let ns = state.ns_create(INIT_TASK_ID).unwrap();
                state
                    .ns_bind(INIT_TASK_ID, ns, path("mid"), middle)
                    .unwrap();
                state.ns_destroy(INIT_TASK_ID, ns).unwrap();
            } else {
                state.drop_capability(INIT_TASK_ID, middle).unwrap();
            }
            assert!(state.retired_capability(middle));
            assert_eq!(state.holder_of(leaf), Some(INIT_TASK_ID));
            let other = derive(&mut state, IMAGE_CAP_HANDLE);
            assert_eq!(other.index(), middle.index());
            assert_ne!(other, middle);
            state.revoke_capability(root, INIT_TASK_ID).unwrap();
            assert!(state.retired_capability(leaf));
            assert!(
                state
                    .derive_capability(INIT_TASK_ID, leaf, rights("SegMapR"))
                    .is_err()
            );
            derive(&mut state, other);
        }
    }

    #[test]
    fn revoked_namespace_token_survives_slot_reuse_without_resurrecting_authority() {
        let mut state = fresh_state();
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("derive parent");
        let child = state
            .derive_capability(INIT_TASK_ID, parent, rights("SegMapR"))
            .expect("derive child");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib"), child)
            .expect("bind child");
        state
            .revoke_capability(parent, INIT_TASK_ID)
            .expect("revoke subtree");
        assert!(state.retired_capability(child));
        assert!(state.positions.find(child).is_none());
        // 失效条目不能被 resolve 成新授权。
        assert_eq!(
            state.ns_resolve(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("lib"),
                rights("SegMapR")
            ),
            Err(NsError::TargetDead)
        );
        // 复用被释放的槽位；新句柄与旧身份 generation 不同。
        let mut reused = None;
        for _ in 0..16 {
            let cap = state
                .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
                .expect("reuse slot");
            if cap.index() == child.index() {
                reused = Some(cap);
                break;
            }
        }
        let reused = reused.expect("child slot reused");
        assert_ne!(reused.generation(), child.generation());
        assert_eq!(state.holder_of(reused), Some(INIT_TASK_ID));
        // 释放失效条目：返回旧身份、清条目、不动新句柄。
        assert_eq!(
            state.ns_unbind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib")),
            Ok(child)
        );
        assert_eq!(state.ns_entries.count_in(1), 0);
        assert_eq!(state.holder_of(reused), Some(INIT_TASK_ID));
        assert_eq!(
            state.authorize(INIT_TASK_ID, reused, Right::Derive),
            Ok(reused)
        );
        assert_eq!(
            state.authorize(INIT_TASK_ID, child, Right::SegMapR),
            Err(AuthError::StaleHandle)
        );
        assert!(!state.audit.any(|event| matches!(
            event,
            AuditEvent::CapabilityMoved {
                cap,
                to: CapabilityLocation::HeldByTask(INIT_TASK_ID),
                ..
            } if *cap == child
        )));
        assert!(
            state
                .audit
                .any(|event| matches!(event, AuditEvent::NsUnbound { cap, .. } if *cap == child))
        );
    }

    /// STAB-3：审计容量不足时 ns_unbind 失败且不改变条目/位置。
    #[test]
    fn ns_unbind_audit_full_preserves_the_namespace_entry() {
        let mut state = fresh_state();
        let cap = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib"), cap)
            .expect("bind");
        let position = state.positions.find(cap).map(|entry| entry.location);
        state.audit.count = super::MAX_AUDIT_EVENTS - 1;
        assert_eq!(
            state.ns_unbind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib")),
            Err(NsError::AuditFull)
        );
        assert_eq!(state.ns_entries.count_in(1), 1);
        assert_eq!(
            state.positions.find(cap).map(|entry| entry.location),
            position
        );
    }

    /// STAB-3：消息中的失效身份在接收时照常交付，不重建位置、不复活授权；
    /// 无关消息继续进展。
    #[test]
    fn revoked_message_token_is_delivered_without_resurrecting_authority() {
        let mut state = fresh_state();
        state.create_task(2).expect("create receiver");
        state.prepare_user_ipc_caps().expect("ipc caps");
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("derive parent");
        let child = state
            .derive_capability(INIT_TASK_ID, parent, rights("SegMapR"))
            .expect("derive child");
        state
            .send_message_with_capabilities(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 55, &[child])
            .expect("queue message");
        assert_eq!(state.ipc.count, 1);
        assert_eq!(
            state.positions.find(child).map(|entry| entry.location),
            Some(CapabilityLocation::InMessage(1))
        );
        state
            .revoke_capability(parent, INIT_TASK_ID)
            .expect("revoke subtree");
        assert!(state.retired_capability(child));
        let mut reused = None;
        for _ in 0..16 {
            let cap = state
                .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
                .expect("reuse slot");
            if cap.index() == child.index() {
                reused = Some(cap);
                break;
            }
        }
        let reused = reused.expect("child slot reused");
        let message = state.receive_message(2).expect("receive retired token");
        assert_eq!(
            &message.capabilities[..message.capability_count as usize],
            &[child]
        );
        assert_eq!(state.ipc.count, 0);
        assert!(state.retired_capability(child));
        assert_eq!(
            state.authorize(2, child, Right::SegMapR),
            Err(AuthError::StaleHandle)
        );
        assert_eq!(state.holder_of(reused), Some(INIT_TASK_ID));
        assert_eq!(
            state.authorize(INIT_TASK_ID, reused, Right::Derive),
            Ok(reused)
        );
        assert!(!state.audit.any(|event| matches!(
            event,
            AuditEvent::CapabilityMoved {
                cap,
                to: CapabilityLocation::HeldByTask(2),
                ..
            } if *cap == child
        )));
        // 无关消息继续进展。
        state
            .send_message(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 56)
            .expect("unrelated send");
        state.receive_message(2).expect("unrelated receive");
    }

    // Both serializations of receive vs. revocation under the bootstrap lock.
    #[test]
    fn third_party_revocation_fences_queued_and_delivered_children_only() {
        for receive_first in [false, true] {
            let mut state = fresh_state();
            state.create_task(2).unwrap();
            state.create_task(3).unwrap();
            state.prepare_user_ipc_caps().unwrap();
            let parent = state
                .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
                .unwrap();
            let child = state
                .derive_capability(INIT_TASK_ID, parent, rights("SegMapR"))
                .unwrap();
            let peer = state
                .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
                .unwrap();
            state.move_capability(parent, INIT_TASK_ID, 3).unwrap();
            state
                .send_message_with_capabilities(
                    INIT_TASK_ID,
                    2,
                    TASK2_SEND_CAP_HANDLE,
                    55,
                    &[child, peer],
                )
                .unwrap();
            assert_eq!(
                state.revoke_capability(parent, INIT_TASK_ID),
                Err(CapabilityPositionError::HolderMismatch)
            );
            if receive_first {
                state.receive_message(2).unwrap();
                assert_eq!(state.authorize(2, child, Right::SegMapR), Ok(child));
            }
            state.revoke_capability(parent, 3).unwrap();
            if !receive_first {
                let message = state.receive_message(2).unwrap();
                assert_eq!(
                    &message.capabilities[..message.capability_count as usize],
                    &[child, peer]
                );
            }
            assert!(state.retired_capability(child));
            assert_eq!(
                state.authorize(2, child, Right::SegMapR),
                Err(AuthError::NoSuchCapability)
            );
            let replacement = (0..16)
                .map(|_| {
                    state
                        .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
                        .unwrap()
                })
                .find(|cap| cap.index() == child.index())
                .expect("reuse revoked slot");
            assert_eq!(
                state.authorize(INIT_TASK_ID, replacement, Right::SegMapR),
                Ok(replacement)
            );
            assert_eq!(
                state.authorize(2, child, Right::SegMapR),
                Err(AuthError::StaleHandle)
            );
            assert_eq!(state.authorize(2, peer, Right::SegMapR), Ok(peer));
            assert_eq!(state.ipc.count, 0);
        }
    }

    /// DG-2：撤销的审计容量预检先于任何记录/位置/事件改动。
    #[test]
    fn revoke_audit_full_preserves_the_subtree_positions_and_events() {
        let mut state = fresh_state();
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("derive parent");
        let child = state
            .derive_capability(INIT_TASK_ID, parent, rights("SegMapR"))
            .expect("derive child");
        let parent_position = state.positions.find(parent).map(|entry| entry.location);
        let child_position = state.positions.find(child).map(|entry| entry.location);
        let before = state.audit.count;
        // 子树含 parent + child：需要两条撤销事件，容量差一条即失败。
        state.audit.count = super::MAX_AUDIT_EVENTS - 1;
        assert_eq!(
            state.revoke_capability(parent, INIT_TASK_ID),
            Err(CapabilityPositionError::AuditFull)
        );
        assert!(state.records.find(parent).is_some());
        assert!(state.records.find(child).is_some());
        assert_eq!(
            state.positions.find(parent).map(|entry| entry.location),
            parent_position
        );
        assert_eq!(
            state.positions.find(child).map(|entry| entry.location),
            child_position
        );
        assert_eq!(state.slots.check(parent), super::SlotState::Live);
        assert_eq!(state.slots.check(child), super::SlotState::Live);
        assert!(!state.audit.any(|event| matches!(
            event,
            AuditEvent::CapabilityRevoked { cap } if *cap == parent || *cap == child
        )));
        assert_eq!(state.audit.count, before.max(super::MAX_AUDIT_EVENTS - 1));
        state.audit.count = before;
        assert_eq!(state.validate_authority(), Ok(()));
    }

    /// DG-2：撤销后容器中的退休身份在任务退出时只随消息丢弃一次，
    /// 不重复追加 `CapabilityDropped`，也不重建授权。
    #[test]
    fn task_exit_after_revocation_drops_retired_message_tokens_once() {
        let mut state = fresh_state();
        state.create_task(2).expect("create receiver");
        state.prepare_user_ipc_caps().expect("ipc caps");
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("derive parent");
        let child = state
            .derive_capability(INIT_TASK_ID, parent, rights("SegMapR"))
            .expect("derive child");
        state
            .send_message_with_capabilities(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 77, &[child])
            .expect("queue message");
        state
            .revoke_capability(parent, INIT_TASK_ID)
            .expect("revoke subtree");
        assert!(state.retired_capability(child));
        state.destroy_task(2).expect("destroy receiver");
        assert!(state.retired_capability(child));
        assert!(!state.audit.any(|event| matches!(
            event,
            AuditEvent::CapabilityDropped { cap } if *cap == child
        )));
        assert!(
            state
                .audit
                .any(|event| matches!(event, AuditEvent::MessageDropped { .. }))
        );
        assert_eq!(state.ipc.count, 0);
        assert_eq!(state.validate_authority(), Ok(()));
    }

    /// DG-2：Task id 复用分配新 generation；旧 cookie 不匹配任何活动 Task，
    /// 因此旧会话/旧授权不能在重启（新 incarnation）后复活。
    #[test]
    fn reused_task_id_gets_a_new_incarnation_cookie() {
        let mut state = fresh_state();
        state.create_task(2).expect("create");
        let old = state.task_cookie(2).expect("live cookie");
        state.destroy_task(2).expect("destroy");
        assert_eq!(state.task_cookie(2), None);
        // Dead 槽回收路径（`ensure_thread_slot` 对无 cap 引用的 Dead 记录
        // 先 `remove` 再重建）——此处直接走同一表操作。
        assert!(state.tasks.remove(2));
        state.create_task(2).expect("reuse id");
        let new = state.task_cookie(2).expect("new cookie");
        assert_eq!(new & 0xffff_ffff, 2);
        assert_ne!(new >> 32, old >> 32);
        assert_ne!(new, old);
        assert!(
            (0..=super::MAX_TASKS as u32).all(|id| state.task_cookie(id) != Some(old)),
            "old incarnation cookie must not match any live task"
        );
    }

    #[test]
    fn ns_mount_links_namespaces_and_rejects_cycles() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create a");
        let b = state.ns_create(INIT_TASK_ID).expect("create b");
        let a_ns = ns_of(&state, a);
        let b_ns = ns_of(&state, b);
        state
            .ns_mount(INIT_TASK_ID, a, path("x"), b)
            .expect("mount b under a");
        // 已有边 a → b；再加 b → a 会成环。
        assert_eq!(
            state.ns_mount(INIT_TASK_ID, b, path("y"), a),
            Err(NsError::MountCycle)
        );
        assert!(state.namespace_reaches(a_ns, b_ns));
        assert!(!state.namespace_reaches(b_ns, a_ns));
        // 自挂（destination == source）也成环。
        assert_eq!(
            state.ns_mount(INIT_TASK_ID, a, path("self"), a),
            Err(NsError::MountCycle)
        );
        assert_eq!(state.ns_entries.count_in(a_ns), 1);
    }

    #[test]
    fn wait_object_create_observe_signal_and_destroy() {
        let mut state = fresh_state();
        let cap = state
            .wait_object_create(INIT_TASK_ID)
            .expect("create wait object");
        assert_eq!(state.wait_object_observe(INIT_TASK_ID, cap), Ok(0));
        let outcome = state.wait_object_signal(INIT_TASK_ID, cap).expect("signal");
        assert_eq!(outcome.generation, 1);
        assert_eq!(outcome.wakes.count, 0);
        assert_eq!(state.wait_object_observe(INIT_TASK_ID, cap), Ok(1));
        // 观察值 0 已被 signal 满足。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, cap, 0, Handle::ZERO, 0, 0, u64::MAX),
            Ok(WaitOutcome::Satisfied)
        );
        // 观察值已最新且无超时：登记 BlockedWait。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, cap, 1, Handle::ZERO, 0, 0, u64::MAX),
            Ok(WaitOutcome::Blocked)
        );
        // 立即超时。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, cap, 1, Handle::ZERO, 0, 0, 0),
            Ok(WaitOutcome::TimedOut)
        );
        // 超前观测。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, cap, 5, Handle::ZERO, 0, 0, u64::MAX),
            Err(WaitError::InvalidGeneration)
        );
        // 销毁后目标失活。
        assert!(state.wait_object_destroy(INIT_TASK_ID, cap).is_ok());
        assert_eq!(
            state.wait_object_observe(INIT_TASK_ID, cap),
            Err(WaitError::TargetDead)
        );
        assert_eq!(
            state.wait_object_signal(INIT_TASK_ID, cap),
            Err(WaitError::TargetDead)
        );
    }

    #[test]
    fn ns_wait_cancel_reuse_and_generation_exhaustion() {
        let mut state = fresh_state();
        let id = INIT_TASK_ID;
        state.schedule_task(id).unwrap();
        assert_eq!(
            state.wait_physical_deadline(id, 1, 1, WaitClock::MonoNs),
            Ok(WaitOutcome::TimedOut)
        );
        state
            .wait_physical_deadline(id, 2, 1, WaitClock::MonoNs)
            .unwrap();
        assert!(state.interrupt_for_upcall(id).unwrap());
        state.schedule_task(id).unwrap();
        state
            .wait_physical_deadline(id, 3, 1, WaitClock::MonoNs)
            .unwrap();
        assert_eq!(state.expire_waits_on(None, Some((0, Some(2)))).count, 0);
        assert_eq!(state.expire_waits_on(None, Some((0, Some(3)))).count, 1);
        assert!(!state.interrupt_for_upcall(id).unwrap());
        state.schedule_task(id).unwrap();
        state.ns_wait_generation = u64::MAX;
        assert_eq!(
            state.wait_physical_deadline(id, 4, 3, WaitClock::MonoNs),
            Err(super::WaitError::InvalidGeneration)
        );
        assert!(state.tasks.find(id).unwrap().wait_request.is_none());
    }

    #[test]
    fn word_timeout_keeps_sub_tick_start_and_can_still_be_signaled() {
        let mut state = fresh_state();
        let id = INIT_TASK_ID;
        state.schedule_task(id).unwrap();
        let cap = state.wait_object_create(id).unwrap();
        let end = 19_500_000;
        assert_eq!(
            state.wait_objects_at(
                id,
                cap,
                0,
                Handle::ZERO,
                0,
                0,
                end,
                WaitClock::MonoNs,
                9_500_000
            ),
            Ok(WaitOutcome::Blocked)
        );
        assert_eq!(
            state
                .expire_waits_on(None, Some((1, Some(10_000_000))))
                .count,
            0
        );
        assert_eq!(
            state.expire_waits_on(None, Some((1, Some(end - 1)))).count,
            0
        );
        assert_eq!(state.expire_waits_on(None, Some((1, Some(end)))).count, 1);
        state.schedule_task(id).unwrap();
        assert_eq!(
            state.wait_objects_at(
                id,
                cap,
                0,
                Handle::ZERO,
                0,
                0,
                end + 1,
                WaitClock::MonoNs,
                end
            ),
            Ok(WaitOutcome::Blocked)
        );
        assert_eq!(state.wait_object_signal(id, cap).unwrap().wakes.count, 1);
        assert_eq!(
            state.expire_waits_on(None, Some((2, Some(end + 1)))).count,
            0
        );
    }

    #[test]
    fn ns_wait_ignores_ticks_and_fails_once_on_clock_loss() {
        let mut state = fresh_state();
        state.schedule_task(INIT_TASK_ID).unwrap();
        assert_eq!(
            state.wait_physical_deadline(INIT_TASK_ID, 10_500_000, 9_500_000, WaitClock::MonoNs),
            Ok(WaitOutcome::Blocked)
        );
        assert_eq!(state.expire_waits(u64::MAX).count, 0);
        assert_eq!(
            state
                .expire_waits_on(None, Some((u64::MAX, Some(10_000_000))))
                .count,
            0
        );
        assert_eq!(
            state.expire_waits_on(None, Some((0, None))).tasks[0],
            Some((INIT_TASK_ID, WaitResultCode::ClockUnavailable))
        );
        assert_eq!(
            state
                .expire_waits_on(None, Some((0, Some(11_000_000))))
                .count,
            0
        );
    }

    #[test]
    fn physical_deadlines_ignore_abstract_time_and_cancel_on_upcall() {
        let mut state = fresh_state();
        state.schedule_task(INIT_TASK_ID).unwrap();
        assert_eq!(
            state.wait_physical_deadline(INIT_TASK_ID, 12, 10, WaitClock::Tick100),
            Ok(WaitOutcome::Blocked)
        );
        assert_eq!(state.expire_waits(1000).count, 0);
        assert_eq!(state.expire_waits_on(None, Some((11, None))).count, 0);
        assert!(state.interrupt_for_upcall(INIT_TASK_ID).unwrap());
        assert_eq!(state.expire_waits_on(None, Some((12, None))).count, 0);
        state.schedule_task(INIT_TASK_ID).unwrap();
        assert_eq!(
            state.wait_physical_deadline(INIT_TASK_ID, 12, 12, WaitClock::Tick100),
            Ok(WaitOutcome::TimedOut)
        );
        assert_eq!(
            state.wait_physical_deadline(INIT_TASK_ID, 15, 12, WaitClock::Tick100),
            Ok(WaitOutcome::Blocked)
        );
        let wake = state.expire_waits_on(None, Some((15, None)));
        assert_eq!(
            wake.tasks[0],
            Some((INIT_TASK_ID, WaitResultCode::TimedOut))
        );
    }

    #[test]
    fn destroyed_wait_object_tokens_do_not_revive_when_another_object_is_created() {
        let mut state = fresh_state();
        let cap = state.wait_object_create(INIT_TASK_ID).unwrap();
        let delegated = state
            .derive_capability(INIT_TASK_ID, cap, super::WAIT_RIGHTS)
            .unwrap();
        let old = state.target_of(cap).unwrap();
        state.wait_object_destroy(INIT_TASK_ID, cap).unwrap();
        let fresh = state.wait_object_create(INIT_TASK_ID).unwrap();
        assert_ne!(state.target_of(fresh), Some(old));
        assert_eq!(
            state.wait_object_observe(INIT_TASK_ID, delegated),
            Err(WaitError::TargetDead)
        );
        assert_eq!(state.wait_object_observe(INIT_TASK_ID, fresh), Ok(0));
    }

    #[test]
    fn wait_objects_any_all_and_duplicates() {
        let mut state = fresh_state();
        let a = state.wait_object_create(INIT_TASK_ID).expect("create a");
        let b = state.wait_object_create(INIT_TASK_ID).expect("create b");
        let _ = state.wait_object_signal(INIT_TASK_ID, b).expect("signal b");
        // Any：b 已满足。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, a, 0, b, 0, 0, u64::MAX),
            Ok(WaitOutcome::Satisfied)
        );
        // All：a 未满足。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, a, 0, b, 0, 1, u64::MAX),
            Ok(WaitOutcome::Blocked)
        );
        let _ = state.wait_object_signal(INIT_TASK_ID, a).expect("signal a");
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, a, 0, b, 0, 1, u64::MAX),
            Ok(WaitOutcome::Satisfied)
        );
        // 重复等待同一对象。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, a, 0, a, 0, 0, u64::MAX),
            Err(WaitError::DuplicateWaitObject)
        );
        // 未知模式。
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, a, 0, b, 0, 9, u64::MAX),
            Err(WaitError::InvalidCap)
        );
    }

    #[test]
    fn wait_object_rights_are_enforced() {
        let mut state = fresh_state();
        let cap = state.wait_object_create(INIT_TASK_ID).expect("create");
        let observe_only = state
            .derive_capability(
                INIT_TASK_ID,
                cap,
                Rights::from_rights(&[Right::Derive, Right::WaitWait]),
            )
            .expect("derive");
        assert_eq!(
            state.wait_object_signal(INIT_TASK_ID, observe_only),
            Err(WaitError::MissingRight(Right::WaitSignal))
        );
        assert_eq!(state.wait_object_observe(INIT_TASK_ID, observe_only), Ok(0));
        assert_eq!(
            state.wait_object_destroy(INIT_TASK_ID, observe_only),
            Err(WaitError::MissingRight(Right::WaitDestroy))
        );
    }

    #[test]
    fn wait_blocks_then_signal_wakes_satisfied() {
        let mut state = fresh_state();
        let cap = state.wait_object_create(INIT_TASK_ID).expect("create");
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, cap, 0, Handle::ZERO, 0, 0, u64::MAX),
            Ok(WaitOutcome::Blocked)
        );
        assert_eq!(
            state.tasks.find(INIT_TASK_ID).expect("task").status,
            TaskStatus::BlockedWait
        );
        let outcome = state
            .wait_object_signal(INIT_TASK_ID, cap)
            .expect("signal wakes");
        assert_eq!(outcome.generation, 1);
        assert_eq!(outcome.wakes.count, 1);
        assert_eq!(
            outcome.wakes.tasks[0],
            Some((INIT_TASK_ID, WaitResultCode::Satisfied))
        );
        let task = state.tasks.find(INIT_TASK_ID).expect("task");
        assert_eq!(task.status, TaskStatus::Ready);
        assert_eq!(task.pending_wait_result, Some(WaitResultCode::Satisfied));
        assert_eq!(task.wait_request, None);
    }

    #[test]
    fn wait_expires_only_at_the_deadline() {
        let mut state = fresh_state();
        let cap = state.wait_object_create(INIT_TASK_ID).expect("create");
        let deadline = state.now + 10;
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, cap, 0, Handle::ZERO, 0, 0, deadline),
            Ok(WaitOutcome::Blocked)
        );
        assert_eq!(state.expire_waits(deadline - 1).count, 0);
        assert_eq!(
            state.tasks.find(INIT_TASK_ID).expect("task").status,
            TaskStatus::BlockedWait
        );
        let wakes = state.expire_waits(deadline);
        assert_eq!(wakes.count, 1);
        assert_eq!(
            wakes.tasks[0],
            Some((INIT_TASK_ID, WaitResultCode::TimedOut))
        );
        assert_eq!(
            state.tasks.find(INIT_TASK_ID).expect("task").status,
            TaskStatus::Ready
        );
    }

    #[test]
    fn wait_destroy_wakes_target_dead() {
        let mut state = fresh_state();
        let cap = state.wait_object_create(INIT_TASK_ID).expect("create");
        assert_eq!(
            state.wait_objects(INIT_TASK_ID, cap, 0, Handle::ZERO, 0, 0, u64::MAX),
            Ok(WaitOutcome::Blocked)
        );
        let wakes = state
            .wait_object_destroy(INIT_TASK_ID, cap)
            .expect("destroy");
        assert_eq!(wakes.count, 1);
        assert_eq!(
            wakes.tasks[0],
            Some((INIT_TASK_ID, WaitResultCode::TargetDead))
        );
        assert_eq!(
            state.tasks.find(INIT_TASK_ID).expect("task").status,
            TaskStatus::Ready
        );
    }

    #[test]
    fn process_family_notification_cannot_target_independent_services_or_reused_tasks() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).unwrap();
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let child = state.fork_create(INIT_TASK_ID, 0x400000).unwrap();
        assert!(state.can_notify(INIT_TASK_ID, child));
        assert!(state.can_notify(child, INIT_TASK_ID));
        let outsider = state
            .tasks
            .entries
            .iter()
            .flatten()
            .map(|t| t.id)
            .max()
            .unwrap()
            + 1;
        state.tasks.create(outsider).unwrap();
        let service = state.create_process(outsider).unwrap();
        assert!(state.attach_thread(service, outsider));
        assert!(!state.can_notify(child, outsider));
        state.orphan_children(parent);
        assert!(state.can_notify(child, INIT_TASK_ID));
        let _ = state.tasks.remove(outsider);
        state.tasks.create(outsider).unwrap();
        assert!(!state.can_notify(child, outsider));
    }

    #[test]
    fn process_groups_tasks_and_last_thread_removes_it() {
        let mut state = fresh_state();
        let process = state.create_process(INIT_TASK_ID).expect("process");
        assert_eq!(state.process_of(INIT_TASK_ID), None);
        assert!(state.attach_thread(process, INIT_TASK_ID));
        assert_eq!(state.process_of(INIT_TASK_ID), Some(process));
        assert_eq!(state.process_threads(process), 1);
        state.tasks.create(2).expect("task 2");
        assert!(state.attach_thread(process, 2));
        assert_eq!(state.process_of(2), Some(process));
        assert_eq!(state.process_threads(process), 2);
        // 重复挂载幂等。
        assert!(state.attach_thread(process, 2));
        assert_eq!(state.process_threads(process), 2);
        // 不存在的 Task / Process 失败。
        assert!(!state.attach_thread(process, 9));
        assert!(!state.attach_thread(99, 2));
        state.detach_thread(2);
        assert_eq!(state.process_threads(process), 1);
        assert_eq!(state.process_of(2), None);
        state.detach_thread(INIT_TASK_ID);
        assert_eq!(state.process_of(INIT_TASK_ID), None);
        assert!(state.processes.find(process).is_none());
    }

    #[test]
    fn nonleader_derivation_and_namespace_operations_keep_shared_authority() {
        let mut state = fresh_state();
        let thread = state.thread_create(INIT_TASK_ID, 0x1000, 0x2000).unwrap();
        let root = state.wait_object_create(INIT_TASK_ID).unwrap();
        let child = state.derive_capability(thread, root, WAIT_RIGHTS).unwrap();
        assert_eq!(state.authorize(thread, child, Right::WaitSignal), Ok(child));
        assert_eq!(
            state.authorize(INIT_TASK_ID, child, Right::WaitSignal),
            Ok(child)
        );
        let ns = state.ns_create(thread).unwrap();
        assert_eq!(state.authorize(thread, ns, Right::NsBind), Ok(ns));
        let source = state.ns_create(INIT_TASK_ID).unwrap();
        let path = Path::parse(b"object").unwrap();
        state.ns_bind(thread, source, path, child).unwrap();
        state
            .ns_mount(thread, ns, Path::parse(b"mount").unwrap(), source)
            .unwrap();
        assert_eq!(
            state
                .namespaces
                .iter()
                .flatten()
                .find(|object| object.id == ns_of(&state, source))
                .unwrap()
                .entries,
            1
        );
        assert_eq!(
            state
                .namespaces
                .iter()
                .flatten()
                .find(|object| object.id == ns_of(&state, ns))
                .unwrap()
                .entries,
            1
        );
        let resolved = state
            .ns_resolve(
                thread,
                ns,
                Path::parse(b"mount/object").unwrap(),
                WAIT_RIGHTS,
            )
            .unwrap();
        assert_eq!(
            state.authorize(INIT_TASK_ID, resolved, Right::WaitSignal),
            Ok(resolved)
        );
        assert_eq!(state.ns_unbind(thread, source, path), Ok(child));
        assert_eq!(state.authorize(thread, child, Right::WaitSignal), Ok(child));
        for cap in [child, ns, resolved] {
            assert_eq!(state.holder_of(cap), Some(INIT_TASK_ID));
        }
        state.validate_authority().unwrap();
    }

    #[test]
    fn threaded_ipc_keeps_task_endpoints_and_process_capability_holders() {
        let mut state = fresh_state();
        let thread = state.thread_create(INIT_TASK_ID, 0x1000, 0x2000).unwrap();
        state.create_task(10).unwrap();
        let to_peer = state
            .mint_root_capability(INIT_TASK_ID, MANAGER_TASK_RIGHTS, ObjectRef::Task(10))
            .unwrap();
        let to_thread = state
            .mint_root_capability(10, MANAGER_TASK_RIGHTS, ObjectRef::Task(thread))
            .unwrap();
        let cap = state.wait_object_create(INIT_TASK_ID).unwrap();
        state
            .send_message_with_capabilities(thread, 10, to_peer, 11, &[cap])
            .unwrap();
        let message = state.receive_message(10).unwrap();
        assert_eq!((message.sender, message.receiver), (thread, 10));
        assert_eq!(state.authorize(10, cap, Right::WaitSignal), Ok(cap));
        state.block_recv_task(thread).unwrap();
        state
            .send_message_with_capabilities(10, thread, to_thread, 12, &[cap])
            .unwrap();
        let message = state.receive_message(thread).unwrap();
        assert_eq!((message.sender, message.receiver), (10, thread));
        assert_eq!(state.authorize(thread, cap, Right::WaitSignal), Ok(cap));
        assert_eq!(
            state.authorize(INIT_TASK_ID, cap, Right::WaitSignal),
            Ok(cap)
        );
        state.validate_authority().unwrap();
    }

    #[test]
    fn ipc_audit_order_matches_send_move_wake_receive_at_exact_capacity() {
        let _serial = super::audit_domain_test_lock();
        let _domain = super::KernelAuditDomain::enter();
        for direct in [false, true] {
            for cap_count in 0..=super::MAX_MESSAGE_CAPABILITIES {
                let mut state = fresh_state();
                state.create_task(2).unwrap();
                state.prepare_user_ipc_caps().unwrap();
                let caps = [
                    IMAGE_CAP_HANDLE,
                    state.wait_object_create(INIT_TASK_ID).unwrap(),
                ];
                if direct {
                    state.block_recv_task(2).unwrap();
                }
                let needed = cap_count + if direct { 3 } else { 1 };
                while state.audit.can_append(needed) {
                    state
                        .audit
                        .append(AuditEvent::CapabilityDropped { cap: Handle::ZERO });
                }
                let before = state;
                assert_eq!(
                    state.send_message_with_capabilities(
                        INIT_TASK_ID,
                        2,
                        TASK2_SEND_CAP_HANDLE,
                        55,
                        &caps[..cap_count]
                    ),
                    Err(IpcError::AuditFull)
                );
                assert_eq!(state, before);
                state.audit.count -= 1; // Exactly enough space, including the wake event.
                let start = state.audit.len();
                let id = state.ipc.next_id as u32;
                state
                    .send_message_with_capabilities(
                        INIT_TASK_ID,
                        2,
                        TASK2_SEND_CAP_HANDLE,
                        55,
                        &caps[..cap_count],
                    )
                    .unwrap();
                assert_eq!(state.audit.len(), super::MAX_AUDIT_EVENTS);
                assert_eq!(
                    state.audit.entry(start),
                    Some(AuditEvent::MessageSent {
                        message_id: id,
                        sender: INIT_TASK_ID,
                        receiver: 2,
                    })
                );
                for (index, cap) in caps[..cap_count].iter().copied().enumerate() {
                    assert_eq!(
                        state.audit.entry(start + 1 + index),
                        Some(AuditEvent::CapabilityMoved {
                            cap,
                            from: CapabilityLocation::HeldByTask(INIT_TASK_ID),
                            to: if direct {
                                CapabilityLocation::HeldByTask(2)
                            } else {
                                CapabilityLocation::InMessage(id)
                            },
                        })
                    );
                }
                let message = if direct {
                    assert_eq!(
                        state.audit.entry(start + 1 + cap_count),
                        Some(AuditEvent::TaskStateChanged {
                            task_id: 2,
                            status: TaskStatus::Ready,
                        })
                    );
                    assert_eq!(
                        state.audit.entry(start + 2 + cap_count),
                        Some(AuditEvent::MessageReceived {
                            message_id: id,
                            receiver: 2,
                        })
                    );
                    assert_eq!(state.ipc.count, 0);
                    state.tasks.find(2).unwrap().pending.unwrap()
                } else {
                    assert!(state.tasks.find(2).unwrap().pending.is_none());
                    assert_eq!(state.ipc.count, 1);
                    state.ipc.entries[0].unwrap()
                };
                assert_eq!(
                    (message.id, message.payload, message.capability_count),
                    (id, 55, cap_count as u32)
                );
                assert_eq!(&message.capabilities[..cap_count], &caps[..cap_count]);
            }
        }
    }

    /// P5-3b-4：发送返回的直投标志必须来自锁内判定，供 syscall 层决定写回/唤醒。
    #[test]
    fn send_reports_locked_direct_decision() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        state.prepare_user_ipc_caps().unwrap();
        assert_eq!(
            state.send_message_with_capabilities(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 1, &[]),
            Ok(false)
        );
        assert!(state.receive_message(2).is_ok());
        state.block_recv_task(2).unwrap();
        assert_eq!(
            state.send_message_with_capabilities(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 2, &[]),
            Ok(true)
        );
    }

    #[test]
    fn exception_audit_order_and_capacity_cover_direct_and_queued_delivery() {
        let _serial = super::audit_domain_test_lock();
        let _domain = super::KernelAuditDomain::enter();
        for direct in [false, true] {
            let mut state = exc_state();
            state.create_task(2).unwrap();
            state
                .exc_source_add_subscriber(PAGE_FAULT_SOURCE_ID, 2)
                .unwrap();
            if direct {
                state.block_recv_task(2).unwrap();
            }
            let needed = if direct { 4 } else { 2 };
            state.audit.count = super::MAX_AUDIT_EVENTS - needed + 1;
            let before = state;
            assert_eq!(
                state.exc_raise(PAGE_FAULT_SOURCE_ID, ExcKind::PageFault),
                Err(ExcError::AuditFull)
            );
            assert_eq!(state, before);
            state.audit.count -= 1;
            let start = state.audit.len();
            let result = state
                .exc_raise(PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
                .unwrap();
            assert_eq!(state.audit.len(), super::MAX_AUDIT_EVENTS);
            assert_eq!(
                state.audit.entry(start + 1),
                Some(AuditEvent::MessageSent {
                    message_id: result.message_id,
                    sender: KERNEL_ACTOR,
                    receiver: 2,
                })
            );
            if direct {
                assert_eq!(
                    state.audit.entry(start + 2),
                    Some(AuditEvent::TaskStateChanged {
                        task_id: 2,
                        status: TaskStatus::Ready,
                    })
                );
                assert_eq!(
                    state.audit.entry(start + 3),
                    Some(AuditEvent::MessageReceived {
                        message_id: result.message_id,
                        receiver: 2,
                    })
                );
            }
            assert_eq!(result.pending, usize::from(direct));
            assert_eq!(state.ipc.count, usize::from(!direct));
        }
    }

    #[test]
    fn timer_audit_order_and_capacity_cover_immediate_and_deferred_delivery() {
        let _serial = super::audit_domain_test_lock();
        let _domain = super::KernelAuditDomain::enter();
        for immediate in [false, true] {
            for direct in [false, true] {
                let mut state = fresh_state();
                if !immediate {
                    state.timer_set(INIT_TASK_ID, 1).unwrap();
                }
                if direct {
                    state.block_recv_task(INIT_TASK_ID).unwrap();
                }
                // timer_set conservatively reserves six entries even for queued delivery.
                let needed = if immediate {
                    6
                } else if direct {
                    4
                } else {
                    2
                };
                state.audit.count = super::MAX_AUDIT_EVENTS - needed + 1;
                let before = state;
                if immediate {
                    assert_eq!(state.timer_set(INIT_TASK_ID, 0), Err(TimerError::AuditFull));
                } else {
                    assert_eq!(state.advance_time(1), Err(TimerError::AuditFull));
                }
                assert_eq!(state, before);
                state.audit.count -= 1;
                let start = state.audit.len() + if immediate { 3 } else { 1 };
                if immediate {
                    state.timer_set(INIT_TASK_ID, 0).unwrap();
                } else {
                    state.advance_time(1).unwrap();
                }
                let TimerState::Fired { notification, .. } = state.timers.find(1).unwrap().state
                else {
                    panic!("timer must fire");
                };
                assert_eq!(
                    state.audit.entry(start),
                    Some(AuditEvent::MessageSent {
                        message_id: notification,
                        sender: KERNEL_ACTOR,
                        receiver: INIT_TASK_ID,
                    })
                );
                if direct {
                    assert_eq!(
                        state.audit.entry(start + 1),
                        Some(AuditEvent::TaskStateChanged {
                            task_id: INIT_TASK_ID,
                            status: TaskStatus::Ready,
                        })
                    );
                    assert_eq!(
                        state.audit.entry(start + 2),
                        Some(AuditEvent::MessageReceived {
                            message_id: notification,
                            receiver: INIT_TASK_ID,
                        })
                    );
                }
                assert_eq!(state.audit.len(), start + if direct { 3 } else { 1 });
                assert_eq!(state.ipc.count, usize::from(!direct));
            }
        }
    }

    #[test]
    fn direct_ipc_reserves_the_wake_audit_before_moving_capabilities() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let send = state
            .mint_root_capability(INIT_TASK_ID, MANAGER_TASK_RIGHTS, ObjectRef::Task(2))
            .unwrap();
        let cap = state.wait_object_create(INIT_TASK_ID).unwrap();
        state.block_recv_task(2).unwrap();
        while state.audit.can_append(4) {
            state
                .audit
                .append(AuditEvent::CapabilityDropped { cap: Handle::ZERO });
        }
        let before = state;
        assert_eq!(
            state.send_message_with_capabilities(INIT_TASK_ID, 2, send, 12, &[cap]),
            Err(IpcError::AuditFull)
        );
        assert_eq!(state, before);
        assert_eq!(state.holder_of(cap), Some(INIT_TASK_ID));
    }

    #[test]
    fn thread_create_shares_process_and_capability_space() {
        let mut state = fresh_state();
        let cap = state.wait_object_create(INIT_TASK_ID).expect("wait object");
        let thread = state
            .thread_create(INIT_TASK_ID, 0x1000, 0x2000)
            .expect("thread");
        assert_eq!(state.process_of(thread), state.process_of(INIT_TASK_ID));
        assert_eq!(
            state.process_threads(state.process_of(thread).expect("process")),
            2
        );
        assert_eq!(state.space_of(thread), INIT_TASK_ID);
        let process = state.process_of(thread).expect("process");
        assert_eq!(state.process_leader(process), Some(INIT_TASK_ID));
        assert!(state.task_is_thread(thread));
        assert!(!state.task_is_thread(INIT_TASK_ID));
        // 线程与 leader 共享能力空间：leader 铸造的 cap 可被线程授权。
        assert_eq!(state.authorize(thread, cap, Right::WaitSignal), Ok(cap));
        // 非法入口/栈。
        assert_eq!(
            state.thread_create(INIT_TASK_ID, 0, 0x2000),
            Err(ThreadError::InvalidEntry)
        );
        assert_eq!(
            state.thread_create(INIT_TASK_ID, 0x1000, 0x2001),
            Err(ThreadError::InvalidStack)
        );
    }

    #[test]
    fn fork_inherits_authority_into_distinct_tokens_without_parent_close_effects() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).unwrap();
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let cap = state.wait_object_create(INIT_TASK_ID).unwrap();
        let child = state.fork_create(INIT_TASK_ID, 0x1000).unwrap();
        let child_cap = state.resolve_user_handle(child, cap);
        assert_ne!(child_cap, cap);
        assert_ne!(state.space_of(child), state.space_of(INIT_TASK_ID));
        assert_eq!(
            state.authorize(child, child_cap, Right::WaitSignal),
            Ok(child_cap)
        );
        state.drop_capability(child, child_cap).unwrap();
        assert_eq!(
            state.authorize(INIT_TASK_ID, cap, Right::WaitSignal),
            Ok(cap)
        );
        assert!(
            state
                .authorize(child, child_cap, Right::WaitSignal)
                .is_err()
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn fork_rebinds_self_authority_and_inherits_non_derivable_send_tokens() {
        let mut state = fresh_state();
        let process = state.create_process(INIT_TASK_ID).unwrap();
        assert!(state.attach_thread(process, INIT_TASK_ID));
        let reduced = state
            .derive_capability(INIT_TASK_ID, TASK_CAP_HANDLE, rights("TaskSend"))
            .unwrap();
        let child = state.fork_create(INIT_TASK_ID, 0x1000).unwrap();
        let self_cap = state.resolve_user_handle(child, TASK_CAP_HANDLE);
        assert_eq!(state.target_of(self_cap), Some(ObjectRef::Task(child)));
        assert_eq!(
            state.target_of(TASK_CAP_HANDLE),
            Some(ObjectRef::Task(INIT_TASK_ID))
        );
        let send = state.resolve_user_handle(child, reduced);
        assert_eq!(state.rights_of(send), Some(rights("TaskSend")));
        assert_eq!(state.target_of(send), Some(ObjectRef::Task(INIT_TASK_ID)));
        assert_eq!(
            state.derive_capability(child, send, rights("TaskSend")),
            Err(DeriveError::MissingDerive)
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn thread_registration_rollback_removes_membership_and_fresh_self_root() {
        let mut state = fresh_state();
        let process = state.create_process(INIT_TASK_ID).unwrap();
        state.attach_thread(process, INIT_TASK_ID);
        let thread = state.thread_create(INIT_TASK_ID, 0x2000, 0x8000).unwrap();
        let root = state.mint_thread_self_cap(thread).unwrap();
        state.thread_abort(thread);
        assert_eq!(state.process_threads(process), 1);
        assert_eq!(state.process_of(thread), None);
        assert_eq!(state.holder_of(root), None);
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn prepared_fork_is_invisible_to_wait_and_scheduler_until_publication() {
        let mut state = fresh_state();
        let process = state.create_process(INIT_TASK_ID).unwrap();
        state.attach_thread(process, INIT_TASK_ID);
        let (child, ticket) = state.prepare_fork(INIT_TASK_ID, 0x1000).unwrap();
        assert_eq!(state.tasks.status_of(child), Some(TaskStatus::Prepared));
        assert_eq!(state.tasks.schedule(child), Err(TaskError::NotReady));
        assert_eq!(
            state.wait4(INIT_TASK_ID, child as i64, 0, true),
            Err(Wait4Error::EChild)
        );
        assert_eq!(state.check_fork(INIT_TASK_ID), Err(ThreadError::Busy));
        assert_eq!(state.publish_fork(INIT_TASK_ID, ticket), Ok(child));
        assert_eq!(state.tasks.status_of(child), Some(TaskStatus::Ready));
        assert_eq!(state.audit.reserved, 0);
        state.drop_capability(INIT_TASK_ID, ticket).unwrap();
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn dropping_prepared_ticket_cancels_even_when_ordinary_audit_space_is_full() {
        let mut state = fresh_state();
        let process = state.create_process(INIT_TASK_ID).unwrap();
        state.attach_thread(process, INIT_TASK_ID);
        let (child, ticket) = state.prepare_fork(INIT_TASK_ID, 0x1000).unwrap();
        while state.audit.can_append(1) {
            state.audit.append(AuditEvent::TaskCreated {
                task_id: 99,
                generation: 1,
            });
        }
        state.drop_capability(INIT_TASK_ID, ticket).unwrap();
        assert!(!state.tasks.is_live(child));
        assert!(!state.has_prepared_child(INIT_TASK_ID));
        assert_eq!(state.audit.reserved, 0);
        assert!(
            state.audit.any(
                |event| matches!(event, AuditEvent::ForkAborted { child: id } if *id == child)
            )
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn retiring_a_delegated_ticket_cancels_without_panicking_or_leaving_the_token() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let process = state.create_process(INIT_TASK_ID).unwrap();
        state.attach_thread(process, INIT_TASK_ID);
        let (child, ticket) = state.prepare_fork(INIT_TASK_ID, 0x1000).unwrap();
        state.move_capability(ticket, INIT_TASK_ID, 2).unwrap();
        state.drop_capability(2, ticket).unwrap();
        assert!(!state.tasks.is_live(child));
        assert_eq!(state.holder_of(ticket), None);
        assert_eq!(state.audit.reserved, 0);
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn prepared_cancellation_retires_incoming_caps_and_preserves_external_descendants() {
        let mut state = fresh_state();
        let process = state.create_process(INIT_TASK_ID).unwrap();
        state.attach_thread(process, INIT_TASK_ID);
        let (child, ticket) = state.prepare_fork(INIT_TASK_ID, 0x1000).unwrap();
        let send = state
            .derive_capability(INIT_TASK_ID, ticket, rights("TaskSend"))
            .unwrap();
        let wait = state.wait_object_create(INIT_TASK_ID).unwrap();
        state
            .send_message_with_capabilities(INIT_TASK_ID, child, send, 7, &[wait])
            .unwrap();
        while state.audit.can_append(1) {
            state.audit.append(AuditEvent::TaskCreated {
                task_id: 99,
                generation: 1,
            });
        }
        state.drop_capability(INIT_TASK_ID, ticket).unwrap();
        assert_eq!(state.ipc.count, 0);
        assert_eq!(state.holder_of(wait), None);
        assert_eq!(state.holder_of(send), Some(INIT_TASK_ID));
        assert!(!state.cap_target_live(send));
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn parent_destruction_cancels_unpublished_child_without_creating_a_zombie() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let parent = state.create_process(2).unwrap();
        state.attach_thread(parent, 2);
        let (child, _) = state.prepare_fork(2, 0x1000).unwrap();
        state.destroy_task(2).unwrap();
        assert!(!state.tasks.is_live(child));
        assert!(
            !state
                .processes
                .entries
                .iter()
                .flatten()
                .any(|p| p.leader == child)
        );
        assert_eq!(state.audit.reserved, 0);
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn process_termination_removes_shared_workers_and_delivers_one_signal_status() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).unwrap();
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let child = state.fork_create(INIT_TASK_ID, 0x1000).unwrap();
        let worker = state.thread_create(child, 0x2000, 0x8000).unwrap();
        assert_eq!(state.destroy_task(child), Err(TaskError::HasLiveThreads));
        assert_eq!(
            state.wait4(INIT_TASK_ID, child as i64, 0, false),
            Ok(Wait4Outcome::Blocked)
        );
        let out = state
            .terminate_process(child, ProcessExit::Signaled(15), None, 0, true)
            .unwrap();
        assert_eq!(out.members, (1 << child) | (1 << worker));
        assert_eq!(out.wakes.count, 1);
        assert_eq!(state.tasks.status_of(child), Some(TaskStatus::Dead));
        assert_eq!(state.tasks.status_of(worker), Some(TaskStatus::Dead));
        assert_eq!(state.process_of(worker), None);
        assert_eq!(
            state.wait4(INIT_TASK_ID, -1, 0, true),
            Err(Wait4Error::EChild)
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn process_termination_audit_failure_preserves_entire_group() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).unwrap();
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let child = state.fork_create(INIT_TASK_ID, 0x1000).unwrap();
        let worker = state.thread_create(child, 0x2000, 0x8000).unwrap();
        let root = state.tasks.find(child).unwrap().root_ns_cap;
        while state.audit.can_append(1) {
            state.audit.append(AuditEvent::TaskCreated {
                task_id: 99,
                generation: 1,
            });
        }
        assert_eq!(
            state.terminate_process(child, ProcessExit::Exited(0), None, 0, false),
            Err(TaskError::AuditFull)
        );
        assert!(state.tasks.is_live(child) && state.tasks.is_live(worker));
        assert_eq!(state.tasks.find(child).unwrap().root_ns_cap, root);
        assert_eq!(state.holder_of(root), Some(child));
    }

    #[test]
    fn reused_task_id_keeps_queued_and_held_old_target_tokens_stale() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let cap = state
            .mint_root_capability(INIT_TASK_ID, rights("TaskSend,Derive"), ObjectRef::Task(2))
            .unwrap();
        let epoch = state.tasks.find(2).unwrap().generation;
        state.destroy_task(2).unwrap();
        state.tasks.remove(2);
        state.create_task_record(2, 0x1000).unwrap();
        assert_ne!(state.tasks.find(2).unwrap().generation, epoch);
        assert!(state.authorize(INIT_TASK_ID, cap, Right::TaskSend).is_err());
        assert!(
            state
                .derive_capability(INIT_TASK_ID, cap, rights("TaskSend"))
                .is_err()
        );
        assert_eq!(state.holder_of(cap), Some(INIT_TASK_ID));
        state.drop_capability(INIT_TASK_ID, cap).unwrap();
    }

    #[test]
    fn wait4_blocks_then_child_exit_wakes_and_reaps() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).expect("parent");
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        state.tasks.create(2).expect("task 2");
        let child = state.create_process(2).expect("child");
        assert!(state.attach_thread(child, 2));
        assert!(state.set_fixture_parent(child, parent));
        assert_eq!(
            state.wait4(INIT_TASK_ID, 2, 0, false),
            Ok(Wait4Outcome::Blocked)
        );
        assert_eq!(
            state.tasks.status_of(INIT_TASK_ID),
            Some(TaskStatus::BlockedWait)
        );
        let wakes = state.process_exit(child, 7).unwrap();
        assert_eq!(wakes.count, 1);
        assert_eq!(state.tasks.status_of(INIT_TASK_ID), Some(TaskStatus::Ready));
        // 有等待者时状态随唤醒交付并回收：再次 wait 得 ECHILD。
        assert_eq!(
            state.wait4(INIT_TASK_ID, -1, 0, true),
            Err(Wait4Error::EChild)
        );
    }

    #[test]
    fn wait4_nohang_reports_running_child_and_echild_without_children() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).expect("parent");
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        state.tasks.create(2).expect("task 2");
        let child = state.create_process(2).expect("child");
        assert!(state.attach_thread(child, 2));
        assert!(state.set_fixture_parent(child, parent));
        assert_eq!(
            state.wait4(INIT_TASK_ID, -1, 0, true),
            Ok(Wait4Outcome::None)
        );
        // 没有子进程的 Task。
        state.tasks.create(3).expect("task 3");
        let orphan = state.create_process(3).expect("orphan");
        assert!(state.attach_thread(orphan, 3));
        assert_eq!(state.wait4(3, -1, 0, true), Err(Wait4Error::EChild));
    }

    #[test]
    fn fork_capacity_failure_and_abort_leave_no_partial_process_or_mappings() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).unwrap();
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        // Fill vspace so cloning one parent entry cannot fit. The precheck and
        // create path must both reject without task/process/audit mutation.
        let entry = VspaceEntry {
            task_id: core::num::NonZeroU32::new(INIT_TASK_ID).unwrap(),
            va: 0x1000,
            seg_id: 1,
            seg_offset: 0,
            access: Rights::EMPTY,
        };
        for i in 0..super::MAX_VSPACE_ENTRIES {
            state
                .vspace
                .insert(VspaceEntry {
                    va: 0x1000 + i as u64 * 4096,
                    ..entry
                })
                .unwrap();
        }
        let tasks = state.tasks;
        let processes = state.processes;
        let audit = state.audit.count;
        assert_eq!(
            state.fork_create(INIT_TASK_ID, 0x1000),
            Err(ThreadError::CapacityExceeded)
        );
        assert_eq!(state.tasks, tasks);
        assert_eq!(state.processes, processes);
        assert_eq!(state.audit.count, audit);
        while let Some(va) = state.vspace.first_mapping(INIT_TASK_ID) {
            state.vspace.remove(INIT_TASK_ID, va);
        }
        state.vspace.insert(entry).unwrap();
        let child = state.fork_create(INIT_TASK_ID, 0x1000).unwrap();
        assert_eq!(state.vspace.count, 2);
        let process = state.process_of(child).unwrap();
        state.fork_abort(child);
        assert!(state.tasks.find(child).is_none());
        assert!(state.processes.find(process).is_none());
        assert_eq!(state.processes, processes);
        assert_eq!(state.vspace.count, 1);
        assert!(state.vspace.find(INIT_TASK_ID, 0x1000).is_some());
        assert_eq!(
            state.wait4(INIT_TASK_ID, -1, 0, true),
            Err(Wait4Error::EChild)
        );
    }

    #[test]
    fn fork_create_then_wait4_finds_child_by_pid() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).expect("parent");
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let child = state.fork_create(INIT_TASK_ID, 0x1000).expect("fork");
        let child_process = state.process_of(child).expect("child process");
        assert_eq!(state.process_parent(child_process), Some(parent));
        assert_eq!(state.process_leader(child_process), Some(child));
        // 子进程存活：WNOHANG 返回 None。
        assert_eq!(
            state.wait4(INIT_TASK_ID, child as i64, 0, true),
            Ok(Wait4Outcome::None)
        );
        // 子进程退出后按 pid 回收。
        let wakes = state.process_exit(child_process, 7).unwrap();
        assert_eq!(wakes.count, 0);
        assert_eq!(
            state.wait4(INIT_TASK_ID, child as i64, 0, true),
            Ok(Wait4Outcome::Exited(
                child as i64,
                super::ProcessExit::Exited(7)
            ))
        );
    }

    #[test]
    fn forked_child_process_survives_task_destroy_until_reaped() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).expect("parent");
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let child = state.fork_create(INIT_TASK_ID, 0x1000).expect("fork");
        let child_process = state.process_of(child).expect("child process");
        let wakes = state.process_exit(child_process, 9).unwrap();
        assert_eq!(wakes.count, 0);
        // 子 Task 退出（root 由 syscall 层传入；模型层用 None）。
        let _ = state.task_destroy(child, child, None, 0);
        // 僵尸 Process 仍在，wait4 可以回收。
        assert_eq!(state.process_parent(child_process), Some(parent));
        assert_eq!(
            state.wait4(INIT_TASK_ID, child as i64, 0, true),
            Ok(Wait4Outcome::Exited(
                child as i64,
                super::ProcessExit::Exited(9)
            ))
        );
        assert_eq!(
            state.wait4(INIT_TASK_ID, -1, 0, true),
            Err(Wait4Error::EChild)
        );
    }

    #[test]
    fn process_exit_with_waiter_reaps_the_zombie() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).expect("parent");
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let child = state.fork_create(INIT_TASK_ID, 0x1000).expect("fork");
        let child_process = state.process_of(child).expect("child process");
        assert_eq!(
            state.wait4(INIT_TASK_ID, child as i64, 0, false),
            Ok(Wait4Outcome::Blocked)
        );
        let wakes = state.process_exit(child_process, 3).unwrap();
        assert_eq!(wakes.count, 1);
        // 唤醒即回收：再次 wait 得 ECHILD。
        assert_eq!(
            state.wait4(INIT_TASK_ID, -1, 0, true),
            Err(Wait4Error::EChild)
        );
    }

    #[test]
    fn process_identity_is_shared_by_threads_and_fork_parent_is_the_process_leader() {
        let mut state = fresh_state();
        let thread = state.thread_create(INIT_TASK_ID, 0x1000, 0x2000).unwrap();
        assert_eq!(state.process_identity(thread, 0), Some(INIT_TASK_ID));
        assert_eq!(state.process_identity(INIT_TASK_ID, 2), None);
        state.thread_abort(thread);
        let child = state.fork_create(INIT_TASK_ID, 0x1000).unwrap();
        assert_eq!(state.process_identity(child, 0), Some(child));
        assert_eq!(state.process_identity(child, 1), Some(INIT_TASK_ID));
        state.fork_abort(child);
    }

    #[test]
    fn parent_removal_orphans_live_children_and_reaps_dead_children_before_id_reuse() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let parent = state.create_process(2).unwrap();
        assert!(state.attach_thread(parent, 2));
        state.create_task(3).unwrap();
        let live = state.create_process(3).unwrap();
        assert!(state.attach_thread(live, 3));
        assert!(state.set_fixture_parent(live, parent));
        state.processes.find_mut(live).unwrap().forked = true;
        state.create_task(4).unwrap();
        let dead = state.create_process(4).unwrap();
        assert!(state.attach_thread(dead, 4));
        assert!(state.set_fixture_parent(dead, parent));
        state.process_exit(dead, 7).unwrap();
        state.destroy_task(4).unwrap();
        assert!(state.processes.find(dead).is_some());
        state.destroy_task(2).unwrap();
        assert!(state.processes.find(parent).is_none());
        assert!(state.processes.find(dead).is_none());
        assert_eq!(state.process_parent(live), None);
        assert_eq!(state.process_identity(3, 1), Some(INIT_TASK_ID));
        state.process_exit(live, 9).unwrap();
        state.destroy_task(3).unwrap();
        assert!(state.processes.find(live).is_none());
    }

    #[test]
    fn fork_rejects_multithreaded_process() {
        let mut state = fresh_state();
        let parent = state.create_process(INIT_TASK_ID).expect("parent");
        assert!(state.attach_thread(parent, INIT_TASK_ID));
        let _thread = state
            .thread_create(INIT_TASK_ID, 0x1000, 0x2000)
            .expect("thread");
        assert_eq!(state.process_threads(parent), 2);
        assert_eq!(
            state.fork_create(INIT_TASK_ID, 0x1000),
            Err(ThreadError::Busy)
        );
    }

    #[test]
    fn ns_mount_requires_a_delegable_source() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create a");
        let b = state.ns_create(INIT_TASK_ID).expect("create b");
        let bare = state
            .derive_capability(INIT_TASK_ID, a, Rights::from_rights(&[Right::Derive]))
            .expect("derive");
        assert_eq!(
            state.ns_mount(INIT_TASK_ID, b, path("x"), bare),
            Err(NsError::NotDelegable)
        );
        // 非 Namespace 的 source 直接无效。
        assert_eq!(
            state.ns_mount(INIT_TASK_ID, b, path("x"), TASK_CAP_HANDLE),
            Err(NsError::InvalidNamespace)
        );
    }

    #[test]
    fn ns_resolve_walks_bound_and_mounted_entries() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_bind(INIT_TASK_ID, a, path("sub"), IMAGE_CAP_HANDLE)
            .expect("bind inside a");
        state
            .ns_mount(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("mnt"), a)
            .expect("mount a");
        let derived = state
            .ns_resolve(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("mnt/sub"),
                Rights::from_rights(&[Right::SegMapR]),
            )
            .expect("resolve through the mount");
        assert_eq!(state.holder_of(derived), Some(INIT_TASK_ID));
        assert_eq!(
            state.target_of(derived),
            Some(ObjectRef::Segment(IMAGE_SEGMENT_ID))
        );
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::NsResolved {
                start_cap,
                mount_count: 1,
                parent,
                cap,
                ..
            } if *start_cap == NAMESPACE_CAP_HANDLE
                && *parent == IMAGE_CAP_HANDLE
                && *cap == derived
        )));
    }

    #[test]
    fn ns_resolve_rejects_missing_and_non_directory_paths() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib"), a)
            .expect("bind");
        let ns_resolve_rights = Rights::from_rights(&[Right::NsResolve]);
        assert_eq!(
            state.ns_resolve(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("nope"),
                ns_resolve_rights
            ),
            Err(NsError::NotFound)
        );
        assert_eq!(
            state.ns_resolve(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("lib/x"),
                ns_resolve_rights
            ),
            Err(NsError::NotDirectory)
        );
    }

    #[test]
    fn ns_resolve_enforces_the_parent_rights_subset() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib"), a)
            .expect("bind");
        // 父项权限是 NAMESPACE_RIGHTS（不含 SegMapR）⇒ 请求 Segment 权限被拒。
        assert_eq!(
            state.ns_resolve(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("lib"),
                Rights::from_rights(&[Right::SegMapR])
            ),
            Err(NsError::RightsExceeded)
        );
    }

    #[test]
    fn ns_resolve_terminates_on_the_deepest_path() {
        // S3-X1：解析步数受路径分量数约束——最深的合法路径也必须终止并给出确定结果。
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        state
            .ns_mount(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("m"), a)
            .expect("mount");
        let result = state.ns_resolve(
            INIT_TASK_ID,
            NAMESPACE_CAP_HANDLE,
            path("m/a/b/c"),
            Rights::from_rights(&[Right::NsResolve]),
        );
        assert!(result.is_err());
    }

    #[test]
    fn ns_resolve_reports_mount_target_dead_for_stale_mounts() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        // 另派生一个持有 Capability，供挂载后销毁源 Namespace 使用。
        let destroy_cap = state
            .derive_capability(INIT_TASK_ID, a, NAMESPACE_RIGHTS)
            .expect("derive");
        state
            .ns_mount(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("mnt"), a)
            .expect("mount");
        state
            .ns_destroy(INIT_TASK_ID, destroy_cap)
            .expect("destroy source");
        // stale Mount 保留在原路径（§11.1 约束 5），解析得 `MountTargetDead`。
        assert_eq!(
            state.ns_resolve(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("mnt"),
                Rights::from_rights(&[Right::NsResolve])
            ),
            Err(NsError::MountTargetDead)
        );
        // 它只能被 `ns_unmount` 清理（§11.6：源已销毁不构成失败）。
        state
            .ns_unmount(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("mnt"))
            .expect("unmount stale mount");
        assert_eq!(state.ns_entries.count_in(1), 0);
    }

    #[test]
    fn ns_destroy_rejects_a_structural_root_namespace() {
        let mut state = fresh_state();
        assert_eq!(
            state.ns_destroy(INIT_TASK_ID, NAMESPACE_CAP_HANDLE),
            Err(NsError::StructuralCap)
        );
    }

    #[test]
    fn ns_destroy_clears_entries_and_removes_the_object() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        let keeper = state
            .derive_capability(INIT_TASK_ID, a, NAMESPACE_RIGHTS)
            .expect("derive keeper");
        state
            .ns_bind(INIT_TASK_ID, a, path("lib"), IMAGE_CAP_HANDLE)
            .expect("bind");
        state
            .ns_mount(INIT_TASK_ID, a, path("mnt"), NAMESPACE_CAP_HANDLE)
            .expect("mount");
        let a_ns = ns_of(&state, a);
        assert_eq!(state.ns_entries.count_in(a_ns), 2);
        let audit_before = state.audit.len();
        state.ns_destroy(INIT_TASK_ID, keeper).expect("destroy");
        assert_eq!(state.audit.len() - audit_before, 5);
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::NsUnbound { ns, path: event_path, cap }
                if *ns == a_ns && *event_path == path("lib") && *cap == IMAGE_CAP_HANDLE
        )));
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::NsUnmounted { ns, path: event_path, .. }
                if *ns == a_ns && *event_path == path("mnt")
        )));
        assert_eq!(state.ns_entries.count_in(a_ns), 0);
        assert_eq!(state.namespace_count, 1);
        assert!(!state.target_live(ObjectRef::Namespace(a_ns)));
        // §11.8：指向已销毁 Namespace 的 Capability 仍在（成为 stale token）。
        assert_eq!(state.holder_of(keeper), Some(INIT_TASK_ID));
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::ObjectDestroyed { object_id, .. } if *object_id == a_ns
        )));
    }

    #[test]
    fn failed_ns_operations_leave_the_state_unchanged() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create");
        let audit_before = state.audit.len();
        let entries_before = state.ns_entries.count();
        // 环检测失败：不改状态、不追加事件。
        assert_eq!(
            state.ns_mount(INIT_TASK_ID, a, path("self"), a),
            Err(NsError::MountCycle)
        );
        // 非目录解析失败：同样不改状态。
        state
            .ns_bind(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, path("lib"), a)
            .expect("bind");
        let audit_after_bind = state.audit.len();
        let entries_after_bind = state.ns_entries.count();
        assert_eq!(
            state.ns_resolve(
                INIT_TASK_ID,
                NAMESPACE_CAP_HANDLE,
                path("lib/x"),
                Rights::from_rights(&[Right::NsResolve])
            ),
            Err(NsError::NotDirectory)
        );
        assert_eq!(state.audit.len(), audit_after_bind);
        assert_eq!(state.ns_entries.count(), entries_after_bind);
        assert!(state.audit.len() > audit_before);
        assert_eq!(entries_before, 0);
    }

    #[test]
    fn namespace_reaches_is_a_bounded_dfs() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create a");
        let b = state.ns_create(INIT_TASK_ID).expect("create b");
        let c = state.ns_create(INIT_TASK_ID).expect("create c");
        let (a_ns, c_ns) = (ns_of(&state, a), ns_of(&state, c));
        state.ns_mount(INIT_TASK_ID, a, path("b"), b).expect("a→b");
        state.ns_mount(INIT_TASK_ID, b, path("c"), c).expect("b→c");
        assert!(state.namespace_reaches(a_ns, c_ns));
        assert!(!state.namespace_reaches(c_ns, a_ns));
        // 自身恒可达（`ns_mount` 因此拒绝自挂）。
        assert!(state.namespace_reaches(c_ns, c_ns));
    }

    #[test]
    fn namespace_reaches_checks_branches_after_duplicate_mount_edges() {
        let mut state = fresh_state();
        let a = state.ns_create(INIT_TASK_ID).expect("create a");
        let b = state.ns_create(INIT_TASK_ID).expect("create b");
        let c = state.ns_create(INIT_TASK_ID).expect("create c");
        let d = state.ns_create(INIT_TASK_ID).expect("create d");
        for suffix in b'0'..=b'7' {
            let name = [b'b', suffix];
            let mount_path = Path::parse(&name).expect("valid path");
            state.ns_mount(INIT_TASK_ID, a, mount_path, b).expect("a→b");
        }
        state.ns_mount(INIT_TASK_ID, a, path("c"), c).expect("a→c");
        state.ns_mount(INIT_TASK_ID, c, path("d"), d).expect("c→d");
        assert!(state.namespace_reaches(ns_of(&state, a), ns_of(&state, d)));
        assert_eq!(
            state.ns_mount(INIT_TASK_ID, d, path("a"), a),
            Err(NsError::MountCycle)
        );
    }

    // -----------------------------------------------------------------------
    // SPEC-082：§10 Timer
    // -----------------------------------------------------------------------

    fn count_events(
        state: &super::BootstrapState,
        mut pred: impl FnMut(&AuditEvent) -> bool,
    ) -> usize {
        let mut count = 0;
        state.audit.for_each(|event| {
            if pred(event) {
                count += 1;
            }
        });
        count
    }

    #[test]
    fn timer_set_with_a_future_deadline_leaves_it_pending() {
        let mut state = fresh_state();
        assert_eq!(state.time_now(), 0);
        let cap = state.timer_set(INIT_TASK_ID, 2).expect("set");
        assert_eq!(state.rights_of(cap), Some(TIMER_RIGHTS));
        assert_eq!(state.holder_of(cap), Some(INIT_TASK_ID));
        let timer = state.timers.find(1).expect("timer 1 exists");
        assert_eq!(timer.creator, INIT_TASK_ID);
        assert!(timer.state.is_pending());
        assert_eq!(timer.state.deadline(), 2);
        assert_eq!(timer.state.recipient(), INIT_TASK_ID);
        assert_eq!(
            count_events(&state, |event| matches!(
                event,
                AuditEvent::TimerSet { timer_id: 1, .. }
            )),
            1
        );
    }

    #[test]
    fn timer_destroy_does_not_reuse_ids_or_revive_an_old_capability() {
        let mut state = fresh_state();
        let old = state.timer_set(INIT_TASK_ID, 50).unwrap();
        state.timer_destroy(INIT_TASK_ID, old).unwrap();
        let fresh = state.timer_set(INIT_TASK_ID, 60).unwrap();
        assert_eq!(state.target_of(old), Some(ObjectRef::Timer(1)));
        assert_eq!(state.target_of(fresh), Some(ObjectRef::Timer(2)));
        let before = state;
        assert_eq!(
            state.timer_cancel(INIT_TASK_ID, old),
            Err(TimerError::InvalidTimer)
        );
        assert_eq!(state, before);
        state.timers.next_id = u64::from(u32::MAX) + 1;
        let before = state;
        assert_eq!(
            state.timer_set(INIT_TASK_ID, 70),
            Err(TimerError::CapacityExceeded)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn message_id_allocator_stops_after_last_id() {
        let mut queue = IpcQueue::empty();
        queue.next_id = u64::from(u32::MAX);
        assert!(!queue.can_allocate_ids(2));
        assert!(queue.can_allocate_ids(1));
        assert_eq!(queue.allocate_id(), u32::MAX);
        assert!(!queue.can_allocate_ids(1));
        assert!(queue.can_allocate_ids(0));
    }

    #[test]
    fn timer_set_with_a_past_deadline_fires_in_the_same_operation() {
        // S3-D4：过去/当前的 deadline **不是错误**，且在同一原子操作内触发。
        let mut state = fresh_state();
        let cap = state.timer_set(INIT_TASK_ID, 0).expect("set");
        let timer = state.timers.find(1).expect("timer 1 exists");
        let TimerState::Fired {
            deadline,
            fired_at,
            notification,
            ..
        } = timer.state
        else {
            panic!("timer must be Fired immediately");
        };
        assert_eq!((deadline, fired_at), (0, 0));
        assert_eq!(state.timer_stats.immediate_fired, 1);
        assert_eq!(
            count_events(&state, |event| matches!(
                event,
                AuditEvent::TimerFired { timer_id: 1, .. }
            )),
            1
        );
        assert_eq!(
            count_events(&state, |event| matches!(
                event,
                AuditEvent::MessageSent { message_id, .. } if *message_id == notification
            )),
            1
        );
        assert!(!cap.is_zero());
    }

    #[test]
    fn advance_time_rejects_a_backwards_clock_without_mutating() {
        let mut state = fresh_state();
        state.advance_time(5).expect("advance forward");
        let _ = state.timer_set(INIT_TASK_ID, 9).expect("set");
        let events_before = state.audit.len();
        // §10.3：`new_now < now` ⇒ `InvalidTime`，`now` 与全部 Timer 状态不变。
        assert_eq!(state.advance_time(4), Err(TimerError::InvalidTime));
        assert_eq!(state.time_now(), 5);
        assert_eq!(
            state.timers.find(1).map(|timer| timer.state.deadline()),
            Some(9)
        );
        assert_eq!(state.audit.len(), events_before);
    }

    #[test]
    fn advance_time_fires_due_timers_in_stable_order() {
        let mut state = fresh_state();
        let _first = state.timer_set(INIT_TASK_ID, 3).expect("first");
        let _second = state.timer_set(INIT_TASK_ID, 3).expect("second");
        let _late = state.timer_set(INIT_TASK_ID, 9).expect("late");
        state.advance_time(3).expect("advance");
        // §10.3 步骤 3：按 `(deadline, TimerId)` 稳定序处理——同 deadline 时 id 升序。
        let mut fired = [0u32; 4];
        let mut count = 0;
        state.audit.for_each(|event| {
            if let AuditEvent::TimerFired { timer_id, .. } = event {
                fired[count] = *timer_id;
                count += 1;
            }
        });
        assert_eq!(&fired[..count], &[1, 2]);
        assert!(
            state
                .timers
                .find(1)
                .is_some_and(|timer| timer.state.is_fired())
        );
        assert!(
            state
                .timers
                .find(2)
                .is_some_and(|timer| timer.state.is_fired())
        );
        // 未到期者保持 `Pending`（§10.3 迁移后不变式：所有 Pending 的 deadline > now）。
        assert!(
            state
                .timers
                .find(3)
                .is_some_and(|timer| timer.state.is_pending())
        );
        assert_eq!(state.time_now(), 3);
    }

    #[test]
    fn timer_cancel_returns_state_outcomes_not_failures() {
        let mut state = fresh_state();
        let pending = state.timer_set(INIT_TASK_ID, 5).expect("pending");
        assert_eq!(
            state.timer_cancel(INIT_TASK_ID, pending),
            Ok(TimerCancelOutcome::Cancelled)
        );
        assert!(
            state
                .timers
                .find(1)
                .is_some_and(|timer| timer.state.is_cancelled())
        );
        // 再次取消：`AlreadyCancelled` 是**状态返回**，状态与审计都不变。
        let events_before = state.audit.len();
        assert_eq!(
            state.timer_cancel(INIT_TASK_ID, pending),
            Ok(TimerCancelOutcome::AlreadyCancelled)
        );
        assert_eq!(state.audit.len(), events_before);
        assert_eq!(state.timer_stats.already_cancelled, 1);
        // `Fired` 的取消：`AlreadyFired`，状态不变。
        let fired = state.timer_set(INIT_TASK_ID, 0).expect("immediate");
        assert_eq!(
            state.timer_cancel(INIT_TASK_ID, fired),
            Ok(TimerCancelOutcome::AlreadyFired)
        );
        assert_eq!(state.timer_stats.already_fired, 1);
        assert!(
            state
                .timers
                .find(2)
                .is_some_and(|timer| timer.state.is_fired())
        );
    }

    #[test]
    fn timer_destroy_cancels_pending_and_keeps_a_fired_notification() {
        let mut state = fresh_state();
        let pending = state.timer_set(INIT_TASK_ID, 7).expect("pending");
        let fired = state.timer_set(INIT_TASK_ID, 0).expect("immediate");
        let notification = state.timers.find(2).map(|timer| match timer.state {
            TimerState::Fired { notification, .. } => notification,
            _ => 0,
        });
        state
            .timer_destroy(INIT_TASK_ID, pending)
            .expect("destroy pending");
        state
            .timer_destroy(INIT_TASK_ID, fired)
            .expect("destroy fired");
        assert_eq!(state.timers.count, 0);
        // §10.5：`Pending` 的销毁先产生取消事件…
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::TimerCancelled {
                timer_id: 1,
                reason: TimerCancelReason::ByTask(_)
            }
        )));
        // …而 `Fired` 的已排队通知**不撤回**。
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::MessageSent { message_id, .. } if Some(*message_id) == notification
        )));
        // 指向已销毁 Timer 的 Capability 失效（§10.5 的 stale token）。
        assert_eq!(
            state.timer_cancel(INIT_TASK_ID, pending),
            Err(TimerError::InvalidTimer)
        );
    }

    #[test]
    fn destroying_a_recipient_cancels_its_timers() {
        // §8.2 步骤 5 + W11。
        let mut state = fresh_state();
        let _ = state.timer_set(INIT_TASK_ID, 3).expect("set");
        assert_eq!(state.timers.count, 1);
        assert_eq!(state.destroy_timers_of_recipient(INIT_TASK_ID), 1);
        assert_eq!(state.timers.count, 0);
        assert!(state.audit.any(|event| matches!(
            event,
            AuditEvent::TimerCancelled {
                timer_id: 1,
                reason: TimerCancelReason::RecipientDestroyed
            }
        )));
        // W11：删除后活动 Timer 表不再含以该 Task 为 recipient 的条目。
        assert!(
            !state
                .timers
                .entries
                .iter()
                .flatten()
                .any(|timer| timer.state.recipient() == INIT_TASK_ID)
        );
    }

    #[test]
    fn destroying_one_recipient_preserves_other_recipients_timers() {
        let mut state = fresh_state();
        state.create_task(2).expect("second recipient");
        let _first = state.timer_set(INIT_TASK_ID, 3).expect("first timer");
        let second = state.timer_set(2, 7).expect("second timer");
        assert_eq!(state.destroy_timers_of_recipient(INIT_TASK_ID), 1);
        assert_eq!(state.timers.count, 1);
        assert!(
            state
                .timers
                .find(2)
                .is_some_and(|timer| timer.state.recipient() == 2 && timer.state.is_pending())
        );
        assert_eq!(state.target_of(second), Some(ObjectRef::Timer(2)));
        assert!(!state.audit.any(|event| matches!(
            event,
            AuditEvent::ObjectDestroyed {
                object_id: 2,
                kind: ObjectKind::Timer
            }
        )));
    }

    #[test]
    fn timer_audit_reports_exactly_once_for_fired_timers() {
        // S3-X2：每个 Fired Timer 恰一条 `TimerFired` 且恰一条同 `MsgId` 的 `MessageSent`。
        let mut state = fresh_state();
        let _ = state.timer_set(INIT_TASK_ID, 0).expect("immediate");
        let _ = state.timer_set(INIT_TASK_ID, 2).expect("future");
        state.advance_time(2).expect("advance");
        let audit = state.timer_audit();
        assert_eq!(audit.sets, 2);
        assert_eq!(audit.fired, 2);
        assert_eq!(audit.immediate_fired, 1);
        assert_eq!(audit.timers, 2);
        assert_eq!(audit.now, 2);
        assert_eq!(audit.exactly_once_ok, 1);
    }

    #[test]
    fn initial_authority_rights_are_well_typed_and_finite() {
        // SPEC-061：三组初始权限必须与目标对象类型匹配（§4.1），且不含通配符。
        assert!(IMAGE_RIGHTS.well_typed(ObjectKind::Segment));
        assert!(NAMESPACE_RIGHTS.well_typed(ObjectKind::Namespace));
        assert!(TASK_RIGHTS.well_typed(ObjectKind::Task));
        assert!(!NAMESPACE_RIGHTS.well_typed(ObjectKind::Segment));
        assert!(!NAMESPACE_RIGHTS.well_typed(ObjectKind::Task));
        assert_eq!(NAMESPACE_RIGHTS.count(), 7);
        assert_eq!(IMAGE_RIGHTS.count(), 4);
        assert_eq!(TASK_RIGHTS.count(), 4);
        assert!(Rights::parse("all").is_err());
    }

    #[test]
    fn initial_capability_handles_are_slot_and_generation_encoded() {
        // S2-D1：严格编码——gen1 的句柄不是裸槽索引。
        assert_eq!(IMAGE_CAP_HANDLE.index(), IMAGE_CAP_SLOT);
        assert_eq!(IMAGE_CAP_HANDLE.generation(), 1);
        assert_eq!(IMAGE_CAP_HANDLE.encode(), 0x0000_0001_0000_0001);
        assert_eq!(NAMESPACE_CAP_HANDLE.encode(), 0x0000_0001_0000_0002);
        assert_eq!(TASK_CAP_HANDLE.encode(), 0x0000_0001_0000_0003);
        assert_eq!(EXC_PAGE_FAULT_HANDLE.encode(), 0x0000_0001_0000_0004);
        assert_eq!(EXC_SYSCALL_TRAP_HANDLE.encode(), 0x0000_0001_0000_0005);
    }

    #[test]
    fn entry_must_lie_inside_the_image_range() {
        assert!(entry_in_image(0x4000_0000, 0x4000_0000, 0x3000));
        assert!(entry_in_image(0x4000_2fff, 0x4000_0000, 0x3000));
        assert!(!entry_in_image(0x4000_3000, 0x4000_0000, 0x3000));
        assert!(!entry_in_image(0x3fff_ffff, 0x4000_0000, 0x3000));
        assert_eq!(
            create_state(0x4000_0000, 0x3000, 0x5000_0000, &inventory()),
            Err(BootstrapError::EntryOutsideImage)
        );
    }

    #[test]
    fn init_starts_ready_and_activation_appends_a_state_change() {
        let mut state = fresh_state();
        assert_eq!(
            state.tasks.find(INIT_TASK_ID).unwrap().status,
            TaskStatus::Ready
        );
        assert!(!state.boot_record.unwrap().init_running);
        let before = state.audit.count;
        state.activate_init().unwrap();
        assert_eq!(
            state.tasks.find(INIT_TASK_ID).unwrap().status,
            TaskStatus::Running
        );
        assert_eq!(state.audit.count, before + 1);
        assert!(state.boot_record.unwrap().init_running);
        assert_eq!(state.activate_init(), Err(BootstrapError::InvalidAuthority));
    }

    #[test]
    fn snapshot_contains_exact_initial_authority() {
        let snapshot = create_snapshot(0x4000_0000, 0x3000, 3, 16).unwrap();
        assert_eq!(snapshot.task_id, 1);
        assert_eq!(INITIAL_CAPABILITY_COUNT, 3);
        assert_eq!(snapshot.image_cap, IMAGE_CAP_HANDLE);
        assert_eq!(snapshot.namespace_cap, NAMESPACE_CAP_HANDLE);
        assert_eq!(snapshot.task_cap, TASK_CAP_HANDLE);
        assert_eq!(snapshot.image_base, 0x4000_0000);
        assert_eq!(snapshot.image_len, 0x3000);
        assert_eq!(snapshot.image_frames, 3);
        assert_eq!(snapshot.free_frames, 16);
        assert_eq!(snapshot.image_rights(), IMAGE_RIGHTS);
        assert_eq!(snapshot.namespace_rights(), NAMESPACE_RIGHTS);
        assert_eq!(snapshot.task_rights(), TASK_RIGHTS);
    }

    #[test]
    fn snapshot_rejects_invalid_image() {
        assert_eq!(
            create_snapshot(0x4000_0000, 0, 1, 1),
            Err(BootstrapError::EmptyImage)
        );
        assert_eq!(
            create_snapshot(u64::MAX, 1, 1, 1),
            Err(BootstrapError::ImageRangeOverflow)
        );
    }

    #[test]
    fn state_has_unique_capability_records_and_disjoint_frame_classes() {
        let state = fresh_state();
        assert_eq!(state.capabilities[0].object, InitialObject::ImageSegment);
        assert_eq!(state.capabilities[1].object, InitialObject::Namespace);
        assert_eq!(state.capabilities[2].object, InitialObject::InitTask);
        assert!(state.positions.has_unique_active_locations());
        assert_eq!(state.slots.live_count(), INITIAL_CAPABILITY_COUNT as usize);
        assert_eq!(state.frame_ownership.image_frames, 3);
        assert_eq!(state.frame_ownership.free_frames, 16);
        assert_ne!(
            state.frame_ownership.image_start,
            state.frame_ownership.image_end
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn authority_validation_rejects_position_and_rights_corruption() {
        let mut state = fresh_state();
        state.positions.entries[IMAGE_CAP_SLOT as usize]
            .as_mut()
            .unwrap()
            .location = CapabilityLocation::HeldByTask(99);
        assert_eq!(
            state.validate_authority(),
            Err(AuthorityError::InvalidHolder)
        );

        let mut state = fresh_state();
        let child = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        // 越权：把子权限改成非父权限子集（TaskSend 不在 image cap 权限内）。
        let mut corrupted = state.records.find(child).expect("child record");
        corrupted.rights = Rights::from_rights(&[Right::SegMapR, Right::TaskSend]);
        state
            .records
            .set_index(child.index() as usize, Some(corrupted));
        assert_eq!(
            state.validate_authority(),
            Err(AuthorityError::RightsEscalation)
        );
    }

    #[test]
    fn state_rejects_inconsistent_frame_inventory() {
        let mut inventory = inventory();
        inventory.free_frames = 15;
        assert_eq!(
            create_state(0x4000_0000, 0x3000, 0x4000_0100, &inventory),
            Err(BootstrapError::InvalidFrameOwnership)
        );
    }

    #[test]
    fn capability_move_and_drop_preserve_unique_location() {
        let mut state = fresh_state();
        // W4：`HeldBy(t)` 要求 t 是活动 Task（本测试要移动到 task 2）。
        state.create_task(2).unwrap();
        state
            .move_capability(IMAGE_CAP_HANDLE, INIT_TASK_ID, 2)
            .unwrap();
        assert!(state
            .audit
            .any(|event| matches!(event, AuditEvent::CapabilityMoved { cap, .. } if *cap == IMAGE_CAP_HANDLE)));
        assert_eq!(
            state
                .positions
                .move_to_task(IMAGE_CAP_HANDLE, INIT_TASK_ID, 3),
            Err(CapabilityPositionError::HolderMismatch)
        );
        state.positions.drop_from_task(IMAGE_CAP_HANDLE, 2).unwrap();
        assert!(state.positions.has_unique_active_locations());
        // 初始 3 条根 + `create_task(2)` 派生的结构根；移走 image cap 后剩 3 条位置。
        assert_eq!(
            state.positions.count,
            INITIAL_CAPABILITY_COUNT as usize + 1 - 1
        );
    }

    #[test]
    fn capability_derivation_enforces_permission_monotonicity() {
        let mut state = fresh_state();
        let child = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .unwrap();
        assert_eq!(child.index(), 4);
        assert_eq!(child.generation(), 1);
        assert_eq!(
            state.records.find(child).unwrap().parent,
            Some(IMAGE_CAP_HANDLE)
        );
        assert_eq!(state.positions.count, INITIAL_CAPABILITY_COUNT as usize + 1);
        assert!(state.positions.has_unique_active_locations());
        assert_eq!(
            state.derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapW")),
            Err(DeriveError::RightsEscalation)
        );
        // TaskSend 不在父权限内（同时也不是 Segment 的合法权限）→ 先触发越权拒绝。
        assert_eq!(
            state.derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("TaskSend")),
            Err(DeriveError::RightsEscalation)
        );
        // 非持有者不能派生。
        assert_eq!(
            state.derive_capability(2, IMAGE_CAP_HANDLE, rights("Derive")),
            Err(DeriveError::ParentNotHeld)
        );
        state
            .positions
            .move_to_task(child, INIT_TASK_ID, 2)
            .unwrap();
        state.positions.drop_from_task(child, 2).unwrap();
        assert!(state.positions.has_unique_active_locations());
    }

    #[test]
    fn capability_slot_capacity_is_enforced_across_domains() {
        let mut state = fresh_state();
        // STAB-4a：单域上限先于全局槽位生效；用多个 holder 域共同填满全局槽表。
        // 内部 Task 根槽只有 8 个，故用 leader 1..=9 共 9 个域。
        for id in 2..=9 {
            state.create_task(id).expect("create holder task");
        }
        let mut granted = 0;
        'holders: for holder in 1..=9u32 {
            loop {
                match state.derive_capability_to_holder(
                    INIT_TASK_ID,
                    IMAGE_CAP_HANDLE,
                    rights("Derive"),
                    holder,
                ) {
                    Ok(_) => {
                        granted += 1;
                        assert!(
                            state.space_capability_count(state.space_of(holder))
                                <= MAX_CAPABILITIES_PER_SPACE
                        );
                    }
                    Err(DeriveError::CapacityExceeded) => break,
                    Err(error) => panic!("unexpected derive error: {error:?}"),
                }
            }
            if state.slots.normal_free_count() == 0 {
                break 'holders;
            }
        }
        assert!(granted > MAX_CAPABILITIES_PER_SPACE);
        // 槽 0 不用；8 个内部 Task 根槽已由 holder 创建占用，其余全部填满。
        assert_eq!(state.slots.live_count(), MAX_CAPABILITY_SLOTS - 1);
        assert_eq!(state.slots.peak_live, state.slots.live_count());
    }

    /// STAB-4a：单个能力空间的 Capability 配额耗尽只影响该域；释放一个位置后
    /// 计数立即对平，另一个域始终可以继续派生。
    #[test]
    fn capability_quota_isolates_domains_and_reconciles_after_drop() {
        let mut state = fresh_state();
        state.create_task(2).expect("domain 2");
        state.create_task(3).expect("domain 3");
        let mut caps = [Handle::ZERO; MAX_CAPABILITIES_PER_SPACE];
        let mut count = 0;
        loop {
            match state.derive_capability_to_holder(
                INIT_TASK_ID,
                IMAGE_CAP_HANDLE,
                rights("SegMapR"),
                2,
            ) {
                Ok(cap) => {
                    caps[count] = cap;
                    count += 1;
                }
                Err(DeriveError::CapacityExceeded) => break,
                Err(error) => panic!("unexpected derive error: {error:?}"),
            }
        }
        assert_eq!(
            state.space_capability_count(state.space_of(2)),
            MAX_CAPABILITIES_PER_SPACE
        );
        assert_eq!(
            state.derive_capability_to_holder(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"), 2),
            Err(DeriveError::CapacityExceeded)
        );
        // 另一域不受影响。
        state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive"))
            .expect("init domain has headroom");
        // 释放一个位置后恢复准入，计数对平。
        state.drop_capability(2, caps[0]).expect("drop one");
        assert_eq!(
            state.space_capability_count(state.space_of(2)),
            MAX_CAPABILITIES_PER_SPACE - 1
        );
        state
            .derive_capability_to_holder(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"), 2)
            .expect("slot returned to domain quota");
        assert_eq!(
            state.space_capability_count(state.space_of(2)),
            MAX_CAPABILITIES_PER_SPACE
        );
    }

    /// STAB-4a：Task 配额按能力空间计；耗尽只阻止该域创建线程，另一域可继续。
    /// 线程退出释放配额后同一域恢复准入。
    #[test]
    fn task_quota_isolates_domains_and_reconciles_after_thread_exit() {
        let mut state = fresh_state();
        state.create_task(2).expect("domain 2");
        state.create_task(3).expect("domain 3");
        let mut threads = [0u32; MAX_TASKS_PER_SPACE];
        let mut count = 0;
        loop {
            match state.thread_create(2, 0x1000, 0x2000) {
                Ok(thread) => {
                    threads[count] = thread;
                    count += 1;
                }
                Err(ThreadError::CapacityExceeded) => break,
                Err(error) => panic!("unexpected thread error: {error:?}"),
            }
        }
        // leader + 7 个线程后触顶。
        assert_eq!(count, MAX_TASKS_PER_SPACE - 1);
        assert_eq!(state.space_task_count(2), MAX_TASKS_PER_SPACE);
        // 另一域继续进展。
        state
            .thread_create(3, 0x1000, 0x2000)
            .expect("other domain progresses");
        assert_eq!(state.space_task_count(3), 2);
        // 一个线程退出后配额归还。
        state.destroy_task(threads[0]).expect("destroy thread");
        assert_eq!(state.space_task_count(2), MAX_TASKS_PER_SPACE - 1);
        state
            .thread_create(2, 0x1000, 0x2000)
            .expect("domain 2 regains a slot");
        assert_eq!(state.space_task_count(2), MAX_TASKS_PER_SPACE);
    }

    /// STAB-4d：同一能力空间内其它 Task 的映射计入域配额；满额时
    /// `check_exec` 拒绝，另一域不受影响；解除一页后恢复准入。
    #[test]
    fn mapped_page_quota_isolates_domains_and_reconciles_after_unmap() {
        let mut state = fresh_state();
        state.create_task(2).expect("leader 2");
        state.create_task(4).expect("sibling 4");
        state.create_task(3).expect("other domain");
        // 2 与 4 分属两个单线程 Process，但共享 cap_space = 2（模拟 fork 族）。
        let p2 = state.create_process(2).expect("process 2");
        state.attach_thread(p2, 2);
        let p4 = state.create_process(4).expect("process 4");
        state.processes.find_mut(p4).expect("process 4").cap_space = 2;
        state.attach_thread(p4, 4);
        assert_eq!(state.space_of(2), 2);
        assert_eq!(state.space_of(4), 2);
        for index in 0..MAX_MAPPED_PAGES_PER_SPACE {
            state
                .vspace
                .insert(VspaceEntry {
                    task_id: core::num::NonZeroU32::new(4).expect("task id"),
                    va: 0x1000_0000 + index as u64 * 4096,
                    seg_id: 40,
                    seg_offset: index as u64,
                    access: rights("SegMapR"),
                })
                .expect("fill domain mapping");
        }
        assert_eq!(
            state.space_mapped_pages(state.task_domain(2)),
            MAX_MAPPED_PAGES_PER_SPACE
        );
        assert!(!state.mapped_page_headroom(2, 1));
        assert!(state.mapped_page_headroom(3, 1));
        assert_eq!(state.check_exec(2, 1), Err(TaskError::CapacityExceeded));
        assert_eq!(state.check_exec(3, 1), Ok(()));
        // 解除一页后同一域恢复准入。
        state
            .vspace
            .remove(
                4,
                0x1000_0000 + (MAX_MAPPED_PAGES_PER_SPACE as u64 - 1) * 4096,
            )
            .expect("remove one mapping");
        assert_eq!(
            state.space_mapped_pages(state.task_domain(2)),
            MAX_MAPPED_PAGES_PER_SPACE - 1
        );
        assert_eq!(state.check_exec(2, 1), Ok(()));
    }

    /// STAB-4e：单个能力空间的排队 IPC 消息上限。
    ///
    /// 覆盖：域耗尽只拒绝该域（另一域继续进展）、消息被接收后本域恢复准入、
    /// 全局槽位界限不变、归属快照在发送方换域后不变。
    #[test]
    fn queue_quota_isolates_domains_and_reconciles_after_receive() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        state.create_task(3).unwrap();
        // 两个 Process 分属不同能力空间：域 2 与域 3。
        let p2 = state.create_process(2).unwrap();
        state.attach_thread(p2, 2);
        let p3 = state.create_process(3).unwrap();
        state.attach_thread(p3, 3);
        assert_eq!(state.space_of(2), 2);
        assert_eq!(state.space_of(3), 3);
        // 域 2 与域 3 各自持有一条指向对方 Task 的 `TaskSend` 能力（持有者按域记录）。
        let cap_2_to_3 = state
            .mint_root_capability(2, rights("TaskSend"), ObjectRef::Task(3))
            .expect("domain 2 send capability");
        let cap_3_to_2 = state
            .mint_root_capability(3, rights("TaskSend"), ObjectRef::Task(2))
            .expect("domain 3 send capability");

        // 域 2 排满自身额度。
        for index in 0..MAX_QUEUED_MESSAGES_PER_SPACE {
            state
                .send_message(2, 3, cap_2_to_3, index as u64)
                .expect("domain 2 fills its own quota");
        }
        assert_eq!(
            state.space_queued_messages(state.space_of(2)),
            MAX_QUEUED_MESSAGES_PER_SPACE
        );
        // 域 2 自身额度已满：拒绝，且不写入任何状态。
        let before = state.ipc.count;
        assert_eq!(
            state.send_message(2, 3, cap_2_to_3, 99),
            Err(IpcError::QueueFull)
        );
        assert_eq!(state.ipc.count, before);
        // 另一域继续进展：域 3 不受域 2 耗尽影响。
        state
            .send_message(3, 2, cap_3_to_2, 7)
            .expect("other domain progresses");
        // 域 3 的消息归属域 3，不计入域 2。
        assert_eq!(
            state.space_queued_messages(state.space_of(2)),
            MAX_QUEUED_MESSAGES_PER_SPACE
        );
        assert_eq!(state.space_queued_messages(state.space_of(3)), 1);

        // 任务 3 取走一条域 2 发给它的消息：占用的是**发送方**域 2 的槽位，
        // 故域 2 计数下降 1，域 3 的消息仍在队列中（它的接收者是任务 2）。
        state.receive_message(3).expect("receive");
        assert_eq!(
            state.space_queued_messages(state.space_of(2)),
            MAX_QUEUED_MESSAGES_PER_SPACE - 1
        );
        assert_eq!(state.space_queued_messages(state.space_of(3)), 1);
        // 域 2 恢复准入。
        state
            .send_message(2, 3, cap_2_to_3, 100)
            .expect("domain 2 regains a slot");
        assert_eq!(
            state.space_queued_messages(state.space_of(2)),
            MAX_QUEUED_MESSAGES_PER_SPACE
        );
        // 任务 2 取走域 3 发给它的消息后，域 3 的计数下降。
        state.receive_message(2).expect("receive");
        assert_eq!(state.space_queued_messages(state.space_of(3)), 0);
        // Two domains can genuinely fill the shared table. A third domain's
        // remaining quota cannot make space: this is a global failure, not an
        // isolation success. Releasing a global slot restores its admission.
        for index in 0..MAX_QUEUED_MESSAGES_PER_SPACE {
            state.send_message(3, 2, cap_3_to_2, index as u64).unwrap();
        }
        state.create_task(4).unwrap();
        let third = state
            .mint_root_capability(4, rights("TaskSend"), ObjectRef::Task(2))
            .unwrap();
        assert_eq!(state.ipc.count, super::MAX_MESSAGES);
        assert_eq!(state.space_queued_messages(4), 0);
        assert_eq!(state.send_message(4, 2, third, 0), Err(IpcError::QueueFull));
        assert_eq!(state.ipc.count, super::MAX_MESSAGES);
        state.receive_message(2).unwrap();
        state.send_message(4, 2, third, 0).unwrap();
        assert_eq!(state.space_queued_messages(4), 1);
    }

    /// STAB-4f：单个能力空间拥有的共享 Segment 物理帧上限。
    ///
    /// 覆盖：域耗尽后 `create_segment_object` 在取帧前拒绝、另一域通过、
    /// 内核域豁免、段销毁后同域立即恢复准入。
    #[test]
    fn segment_frame_quota_isolates_domains_and_reconciles_after_destroy() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        state.create_task(3).unwrap();
        let p2 = state.create_process(2).unwrap();
        state.attach_thread(p2, 2);
        let p3 = state.create_process(3).unwrap();
        state.attach_thread(p3, 3);
        assert_eq!(state.space_of(2), 2);
        assert_eq!(state.space_of(3), 3);

        // 以单段上限 149 帧为单位填满该域，最后一个段可小于 149。
        let space = state.space_of(2);
        let mut total = 0;
        let mut slots = 0;
        let mut last = 0;
        while total < MAX_SEGMENT_FRAMES_PER_SPACE {
            last = (MAX_SEGMENT_FRAMES_PER_SPACE - total).min(MAX_SEGMENT_FRAMES);
            state.set_segment_at(
                slots,
                Some(SegmentObject {
                    id: USER_SEGMENT_ID_FIRST + slots as u32,
                    generation: INITIAL_CAP_GENERATION,
                    creator: 2,
                    owner_space: space,
                    pool: crate::frames::Pool::Cpu,
                    frames: SegmentFrames::Vector {
                        frames: [0; MAX_SEGMENT_FRAMES],
                        count: last,
                    },
                    allowed_access: rights("SegMapR"),
                    active: true,
                }),
            );
            total += last;
            slots += 1;
        }
        state.segment_count = slots;
        assert_eq!(
            state.space_segment_frames(space),
            MAX_SEGMENT_FRAMES_PER_SPACE
        );
        assert!(!state.segment_frame_headroom(space, 1));
        assert!(state.segment_frame_headroom(state.space_of(3), 1));
        assert!(state.segment_frame_headroom(KERNEL_ACTOR, usize::MAX));

        // 用户路径的创建入口在取帧前按域拒绝。
        assert_eq!(
            state.create_segment_object(
                USER_SEGMENT_ID_FIRST + slots as u32,
                2,
                1,
                rights("SegMapR"),
                0,
                None,
            ),
            Err(MemsegError::CapacityExceeded)
        );

        // 销毁最后一个段后同域立即恢复相应额度。
        state.set_segment_at(slots - 1, None);
        assert_eq!(
            state.space_segment_frames(space),
            MAX_SEGMENT_FRAMES_PER_SPACE - last
        );
        assert!(state.segment_frame_headroom(space, last));
        assert!(!state.segment_frame_headroom(space, last + 1));
    }

    /// STAB-4e：归属在入队时快照——发送方之后换域，已排队消息的归属不变。
    #[test]
    fn queue_ownership_is_snapshotted_at_enqueue() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        state.create_task(3).unwrap();
        let p2 = state.create_process(2).unwrap();
        state.attach_thread(p2, 2);
        let cap_2_to_3 = state
            .mint_root_capability(2, rights("TaskSend"), ObjectRef::Task(3))
            .expect("domain 2 send capability");
        state.send_message(2, 3, cap_2_to_3, 1).expect("queue");
        assert_eq!(state.space_queued_messages(state.space_of(2)), 1);
        // 发送方换域（cap_space 改写）后，已排队消息仍归属原域。
        state.processes.find_mut(p2).expect("process 2").cap_space = 7;
        assert_eq!(state.space_of(2), 7);
        assert_eq!(state.space_queued_messages(7), 0);
        assert_eq!(state.space_queued_messages(2), 1);
    }

    #[test]
    fn stale_handle_is_rejected_after_slot_reuse() {
        // S2-X4：槽位释放后复用会递增 generation，旧句柄永远不再匹配。
        let mut state = fresh_state();
        let first = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive"))
            .unwrap();
        assert_eq!(state.drop_capability(INIT_TASK_ID, first), Ok(()));
        let second = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive"))
            .unwrap();
        assert_eq!(second.index(), first.index(), "最低空闲槽被复用");
        assert_eq!(second.generation(), first.generation() + 1);
        assert_ne!(second, first);
        assert_eq!(
            state.authorize(INIT_TASK_ID, first, Right::Derive),
            Err(AuthError::StaleHandle)
        );
        assert_eq!(
            state.authorize(INIT_TASK_ID, second, Right::Derive),
            Ok(second)
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn exhausted_generation_retires_slot_and_never_revives_old_handles() {
        let mut slots = super::CapabilitySlotTable::empty();
        slots.entries[1].generation = u32::MAX - 1;
        let penultimate = slots.alloc().unwrap();
        assert_eq!(penultimate.generation(), u32::MAX - 1);
        assert!(slots.free(penultimate));
        let last = slots.alloc().unwrap();
        assert_eq!(last, Handle::new(1, u32::MAX).unwrap());
        assert_eq!(slots.check(last), super::SlotState::Live);
        let occupied = slots;
        assert!(!slots.free(penultimate));
        assert_eq!(
            slots, occupied,
            "old generation cannot free the current occupant"
        );
        assert!(slots.free(last));
        assert_eq!(slots.live_count(), 0);
        assert!(
            !slots.slot_free(1),
            "exhausted slot must be permanently retired"
        );
        let retired = slots;
        assert!(!slots.free(last));
        assert_eq!(slots, retired, "repeated free must not mutate the table");
        for _ in 0..3 {
            let next = slots.alloc().unwrap();
            assert_ne!(next.index(), 1);
            for old in [penultimate, last, Handle::new(1, 1).unwrap()] {
                assert_ne!(slots.check(old), super::SlotState::Live);
            }
            assert!(slots.free(next));
        }
    }

    #[test]
    fn retired_slots_fail_dynamic_and_explicit_allocation_without_mutation() {
        let mut state = fresh_state();
        // Inject the terminal state instead of executing 2^32 allocation cycles.
        for entry in &mut state.slots.entries[4..] {
            entry.generation = 0;
            entry.in_use = false;
        }
        let before = state;
        assert_eq!(
            state.derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, IMAGE_RIGHTS),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
        assert_eq!(
            state.derive_capability_to_holder(
                INIT_TASK_ID,
                IMAGE_CAP_HANDLE,
                IMAGE_RIGHTS,
                INIT_TASK_ID
            ),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
        assert_eq!(
            state.derive_capability_to_holder_at(
                INIT_TASK_ID,
                IMAGE_CAP_HANDLE,
                IMAGE_RIGHTS,
                INIT_TASK_ID,
                4
            ),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
        assert_eq!(
            state.mint_root_capability(
                INIT_TASK_ID,
                IMAGE_RIGHTS,
                ObjectRef::Segment(IMAGE_SEGMENT_ID)
            ),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
        assert_eq!(
            state.mint_root_capability_at(
                CapabilityLocation::HeldByTask(INIT_TASK_ID),
                4,
                IMAGE_RIGHTS,
                ObjectRef::Segment(IMAGE_SEGMENT_ID)
            ),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn mint_rejects_unknown_right_bits_without_mutation() {
        let mut state = fresh_state();
        let before = state;
        let invalid = Rights::from_bits(IMAGE_RIGHTS.bits() | (1 << 31));
        assert_eq!(
            state.mint_root_capability(INIT_TASK_ID, invalid, ObjectRef::Segment(IMAGE_SEGMENT_ID)),
            Err(DeriveError::WrongRightType)
        );
        assert_eq!(state, before);
        assert_eq!(
            state.mint_root_capability_at(
                CapabilityLocation::HeldByKernel,
                8,
                invalid,
                ObjectRef::Segment(IMAGE_SEGMENT_ID)
            ),
            Err(DeriveError::WrongRightType)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn logical_cap_id_exhaustion_does_not_consume_a_slot() {
        let mut state = fresh_state();
        state.next_cap_id = u32::MAX;
        let before = state;
        for slot in [None, Some(8), Some(0), Some(u32::MAX)] {
            assert_eq!(state.allocate_capability_slot(slot), None);
            assert_eq!(state, before);
        }
        state.next_cap_id = u32::MAX - 1;
        let (id, handle) = state.allocate_capability_slot(None).unwrap();
        assert_eq!(id, u32::MAX - 1);
        assert_eq!(state.next_cap_id, u32::MAX);
        assert_eq!(state.slots.check(handle), super::SlotState::Live);
        let last = state;
        assert_eq!(state.allocate_capability_slot(None), None);
        assert_eq!(state, last);
    }

    #[test]
    fn namespace_derivation_exhaustion_leaves_cap_id_and_audit_unchanged() {
        let mut state = fresh_state();
        for entry in &mut state.slots.entries[4..] {
            entry.generation = 0;
            entry.in_use = false;
        }
        let before = state;
        assert_eq!(
            state.derive_capability_at(
                INIT_TASK_ID,
                IMAGE_CAP_HANDLE,
                IMAGE_RIGHTS,
                CapabilityLocation::InNamespace(INIT_NAMESPACE_ID),
            ),
            Err(NsError::CapacityExceeded)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn drop_capability_protects_the_live_structural_root() {
        let mut state = fresh_state();
        assert_eq!(
            state.drop_capability(INIT_TASK_ID, NAMESPACE_CAP_HANDLE),
            Err(DropError::StructuralCap)
        );
        assert_eq!(
            state.authorize(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, Right::NsResolve),
            Ok(NAMESPACE_CAP_HANDLE)
        );
    }

    #[test]
    fn drop_capability_rejects_non_holder_and_unknown_handle() {
        let mut state = fresh_state();
        assert_eq!(
            state.drop_capability(2, IMAGE_CAP_HANDLE),
            Err(DropError::NotHolder)
        );
        let unallocated = Handle::new(60, 1).unwrap();
        assert_eq!(
            state.drop_capability(INIT_TASK_ID, unallocated),
            Err(DropError::NoSuchCapability)
        );
    }

    #[test]
    fn dead_target_makes_the_token_stale_for_authorization_but_droppable() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let target_cap = state
            .mint_root_capability(INIT_TASK_ID, rights("TaskSend"), ObjectRef::Task(2))
            .unwrap();
        assert_eq!(
            state.authorize(INIT_TASK_ID, target_cap, Right::TaskSend),
            Ok(target_cap)
        );
        state.destroy_task(2).unwrap();
        // 目标已销毁：不可授权，但仍是可 `cap_drop` 的 stale token（§4.3/§4.5）。
        assert_eq!(
            state.authorize(INIT_TASK_ID, target_cap, Right::TaskSend),
            Err(AuthError::TargetDead)
        );
        assert_eq!(state.drop_capability(INIT_TASK_ID, target_cap), Ok(()));
    }

    #[test]
    fn revoking_parent_invalidates_derived_subtree_atomically() {
        let mut state = fresh_state();
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .unwrap();
        state.create_task(2).unwrap();
        state.move_capability(parent, INIT_TASK_ID, 2).unwrap();
        let child = state
            .derive_capability(2, parent, rights("Derive"))
            .unwrap();
        assert_eq!(
            state.revoke_capability(parent, INIT_TASK_ID),
            Err(CapabilityPositionError::HolderMismatch)
        );
        assert!(state.positions.has_unique_active_locations());
        state.revoke_capability(parent, 2).unwrap();
        assert!(state.records.find(parent).is_none());
        assert!(state.records.find(child).is_none());
        for cap in [parent, child] {
            assert!(state.audit.any(
                |event| matches!(event, AuditEvent::CapabilityRevoked { cap: id } if *id == cap)
            ));
        }
        // 撤销后句柄所在槽被释放并递增 generation → 旧句柄不再可用（对用户同为 ENOENT）。
        assert_eq!(
            state.authorize(2, child, Right::Derive),
            Err(AuthError::NoSuchCapability)
        );
        assert!(state.positions.has_unique_active_locations());
    }

    #[test]
    fn task_capability_cleanup_is_atomic_and_drops_only_held_tokens() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .unwrap();
        state.move_capability(parent, INIT_TASK_ID, 2).unwrap();
        let child = state
            .derive_capability(2, parent, rights("Derive"))
            .unwrap();
        // Structural failure must leave every held token and all audit unchanged.
        let positions = state.positions;
        let audit_used = state.audit.count;
        assert_eq!(
            state.drop_task_capabilities(2),
            Err(CapabilityPositionError::StructuralCap)
        );
        assert_eq!(state.positions, positions);
        assert_eq!(state.audit.count, audit_used);
        assert!(state.records.find(parent).is_some());
        assert!(state.records.find(child).is_some());
        state.tasks.find_mut(2).expect("task").root_ns_cap = Handle::ZERO;
        assert_eq!(state.drop_task_capabilities(2), Ok(3));
        assert!(state.records.find(parent).is_none());
        assert!(state.records.find(child).is_none());
        assert_eq!(state.drop_task_capabilities(2), Ok(0));
        assert_eq!(
            state.drop_task_capabilities(INIT_TASK_ID),
            Err(CapabilityPositionError::ProtectedTask)
        );
        assert!(state.positions.has_unique_active_locations());
    }

    #[test]
    fn task_lifecycle_enforces_single_running_and_destroy_cleanup() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        let cap = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .unwrap();
        state.move_capability(cap, INIT_TASK_ID, 2).unwrap();
        assert_eq!(state.tasks.entries[0].unwrap().status, TaskStatus::Running);
        #[cfg(not(feature = "percpu-sched"))]
        assert_eq!(state.schedule_task(2), Err(TaskError::AlreadyRunning));
        #[cfg(feature = "percpu-sched")]
        {
            state.schedule_task(2).unwrap();
            assert_eq!(state.schedule_task(2), Err(TaskError::AlreadyRunning));
            state.yield_task(2).unwrap();
        }
        state.yield_task(INIT_TASK_ID).unwrap();
        state.schedule_task(2).unwrap();
        assert_eq!(state.tasks.entries[1].unwrap().status, TaskStatus::Running);
        assert_eq!(state.destroy_task(2), Err(TaskError::CannotDestroyRunning));
        state.yield_task(2).unwrap();
        state.destroy_task(2).unwrap();
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Dead));
        assert!(state.records.find(cap).is_none());
        assert_eq!(
            state.destroy_task(INIT_TASK_ID),
            Err(TaskError::CannotDestroyInit)
        );
    }

    #[test]
    fn ipc_send_authorization_is_bound_to_the_receiver() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        state.prepare_user_ipc_caps().unwrap();
        // 非持有者：task 2 不持有 init 的 Task(1) cap。
        assert_eq!(
            state.send_message(2, INIT_TASK_ID, TASK_CAP_HANDLE, 1),
            Err(IpcError::NotAuthorized)
        );
        // 持有且含 TaskSend，但目标 `Task(2)` ≠ receiver(1)。
        assert_eq!(
            state.send_message(INIT_TASK_ID, INIT_TASK_ID, TASK2_SEND_CAP_HANDLE, 1),
            Err(IpcError::NotAuthorized)
        );
        // 持有且目标匹配，但缺 `TaskSend`（自管理 cap 只含 `TaskManageVSpace`）。
        assert_eq!(
            state.send_message(2, 2, TASK2_SELF_CAP_HANDLE, 1),
            Err(IpcError::NotAuthorized)
        );
        assert_eq!(state.ipc.count, 0);
        // 唯一合法组合：持有、目标匹配、权限齐备。
        state
            .send_message(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 5)
            .unwrap();
        assert_eq!(state.receive_message(2).unwrap().payload, 5);
    }

    #[test]
    fn user_ipc_caps_do_not_touch_platform_task_caps() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        assert_eq!(state.platform_segments_record().task_caps, 0);
        state.prepare_user_ipc_caps().unwrap();
        // 新增铸造落在 47/48，平台记录的 task_caps（槽 45/46）不受影响。
        assert_eq!(state.platform_segments_record().task_caps, 0);
        assert_eq!(TASK2_SEND_CAP_HANDLE.index(), USER_IPC_CAP_SLOT_BASE);
        assert_eq!(TASK2_SELF_CAP_HANDLE.index(), USER_IPC_CAP_SLOT_BASE + 1);
        assert_eq!(state.holder_of(TASK2_SEND_CAP_HANDLE), Some(INIT_TASK_ID));
        assert_eq!(state.holder_of(TASK2_SELF_CAP_HANDLE), Some(2));
        for (handle, right) in [
            (TASK2_SEND_CAP_HANDLE, Right::TaskSend),
            (TASK2_SELF_CAP_HANDLE, Right::TaskManageVSpace),
        ] {
            assert_eq!(state.target_of(handle), Some(ObjectRef::Task(2)));
            assert!(state.rights_of(handle).unwrap().contains(right));
        }
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn bootstrap_audit_records_the_three_initial_capability_mints() {
        // §14 步骤 9 / W13：初始根也是铸造记录；三条 CapMinted 与三个初始句柄一一对应。
        let state = fresh_state();
        let mut seen = [false; 3];
        state.audit.for_each(|event| {
            if let AuditEvent::CapabilityMinted { cap, holder } = event {
                assert_eq!(*holder, INIT_TASK_ID);
                for (index, handle) in [IMAGE_CAP_HANDLE, NAMESPACE_CAP_HANDLE, TASK_CAP_HANDLE]
                    .iter()
                    .enumerate()
                {
                    if cap == handle {
                        seen[index] = true;
                    }
                }
            }
        });
        assert_eq!(seen, [true, true, true]);
        assert_eq!(state.audit.count, 7);
    }

    #[test]
    fn init_task_represents_spec_creator_kind_and_node() {
        // §14 步骤 4：init 由 KernelActor 创建、CPU Task、本节点。
        let state = fresh_state();
        let init = state.tasks.find(INIT_TASK_ID).expect("init exists");
        assert_eq!(init.creator, KERNEL_ACTOR);
        assert_eq!(init.kind, TaskKind::Cpu);
        assert_eq!(init.node, LOCAL_NODE);
        assert_eq!(
            state.namespaces[0].as_ref().map(|ns| (ns.creator, ns.node)),
            Some((KERNEL_ACTOR, LOCAL_NODE))
        );
        assert_eq!(
            state.segment(IMAGE_SEGMENT_ID).map(|seg| seg.creator),
            Some(KERNEL_ACTOR)
        );
    }

    #[test]
    fn entry_range_is_checked_in_image_pages_not_partial_bytes() {
        // §14 前置 3：末页只部分使用时，入口落在该页内仍合法（按页上取整）。
        assert!(create_state(0x4000_0000, 0x2800, 0x4000_2f00, &inventory()).is_ok());
        assert_eq!(
            create_state(0x4000_0000, 0x2800, 0x4000_3000, &inventory()),
            Err(BootstrapError::EntryOutsideImage)
        );
    }

    #[test]
    fn structural_root_capability_cannot_be_moved_or_revoked() {
        let mut state = fresh_state();
        state.create_task(2).expect("receiver");
        assert_eq!(
            state.move_capability(NAMESPACE_CAP_HANDLE, INIT_TASK_ID, 2),
            Err(CapabilityPositionError::StructuralCap)
        );
        assert_eq!(
            state.revoke_capability(NAMESPACE_CAP_HANDLE, INIT_TASK_ID),
            Err(CapabilityPositionError::StructuralCap)
        );
        // 失败不得移动根 cap。
        assert_eq!(state.holder_of(NAMESPACE_CAP_HANDLE), Some(INIT_TASK_ID));
    }

    #[test]
    fn send_rejects_a_capability_whose_target_is_dead() {
        // §9.1 前置 5：目标对象已销毁的 token 不 `usable`，不得随消息转移。
        let mut state = fresh_state();
        state.create_task(2).expect("receiver");
        state.prepare_user_ipc_caps().expect("send cap");
        let dead = state.ns_create(INIT_TASK_ID).expect("namespace");
        state
            .ns_destroy(INIT_TASK_ID, dead)
            .expect("destroy namespace");
        assert!(state.target_of(dead).is_some());
        assert_eq!(
            state.send_message_with_capabilities(
                INIT_TASK_ID,
                2,
                TASK2_SEND_CAP_HANDLE,
                0,
                &[dead]
            ),
            Err(IpcError::InvalidCapability)
        );
        assert_eq!(state.holder_of(dead), Some(INIT_TASK_ID));
    }

    #[test]
    fn create_task_derives_a_structural_root_namespace_capability() {
        // ISSUE-AUTH-003：非 init Task 也必须满足 W5（活动非 RemoteProxy Task 有结构根）。
        let mut state = fresh_state();
        state.create_task(2).expect("task");
        let task = state.tasks.find(2).expect("task record");
        assert_ne!(task.root_ns_cap, Handle::ZERO);
        assert_eq!(state.holder_of(task.root_ns_cap), Some(2));
        assert_eq!(
            state.target_of(task.root_ns_cap),
            Some(ObjectRef::Namespace(INIT_NAMESPACE_ID))
        );
        assert!(
            state
                .rights_of(task.root_ns_cap)
                .expect("root rights")
                .contains(Right::NsResolve)
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn validate_authority_rejects_an_active_task_without_a_structural_root() {
        // ISSUE-AUTH-003：W5 的全局量化不得再跳过错根 Task。
        let mut state = fresh_state();
        state.create_task(2).expect("task");
        state.tasks.find_mut(2).expect("task record").root_ns_cap = Handle::ZERO;
        assert_eq!(
            state.validate_authority(),
            Err(AuthorityError::InvalidHolder)
        );
    }

    #[test]
    fn witness_tasks_are_created_with_structural_roots() {
        let mut state = fresh_state();
        state.platform_init().expect("platform init");
        let fault = state.fault_witness().expect("fault witness");
        let fault_root = state
            .tasks
            .find(fault.task_id)
            .expect("fault witness task")
            .root_ns_cap;
        assert_ne!(fault_root, Handle::ZERO);
        assert_eq!(state.holder_of(fault_root), Some(fault.task_id));
        state.reclaim_witness().expect("reclaim witness");
        let negative_root = state
            .tasks
            .find(RECLAIM_NEGATIVE_TASK_ID)
            .expect("negative witness task")
            .root_ns_cap;
        assert_ne!(negative_root, Handle::ZERO);
        // 正例任务已被内核回收为 Dead；W5 只约束活动 Task。
        assert_eq!(
            state.tasks.status_of(RECLAIM_WITNESS_TASK_ID),
            Some(TaskStatus::Dead)
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn send_rejects_a_structural_root_namespace_capability() {
        // ISSUE-AUTH-004：init 先派生副本再移交后，§9.1 前置 6 的发送侧守卫必须启用。
        let mut state = fresh_state();
        state.create_task(2).expect("receiver");
        state.prepare_user_ipc_caps().expect("send cap");
        assert_eq!(
            state.send_message_with_capabilities(
                INIT_TASK_ID,
                2,
                TASK2_SEND_CAP_HANDLE,
                0,
                &[NAMESPACE_CAP_HANDLE]
            ),
            Err(IpcError::StructuralCap)
        );
        assert_eq!(state.holder_of(NAMESPACE_CAP_HANDLE), Some(INIT_TASK_ID));
    }

    #[test]
    fn capability_history_survives_drop_and_records_creation_order() {
        // ISSUE-AUDIT-007：CapRecord 是追加式历史；drop 只删除位置，不删除不可变记录。
        let mut state = fresh_state();
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("parent");
        let parent_created = state
            .records
            .find(parent)
            .expect("parent record")
            .created_at;
        let child = state
            .derive_capability(INIT_TASK_ID, parent, rights("Derive"))
            .expect("child");
        let child_created = state.records.find(child).expect("child record").created_at;
        assert!(child_created > parent_created);
        let history_len = state.capability_history_len();
        state.drop_capability(INIT_TASK_ID, child).expect("drop");
        assert_eq!(state.capability_history_len(), history_len);
        let historical = state
            .capability_history_record(child)
            .expect("history record survives drop");
        assert_eq!(historical.created_at, child_created);
        assert_eq!(historical.parent, Some(parent));
        assert!(state.records.find(child).is_none());
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn cap_id_ordering_stays_monotonic_across_slot_reuse() {
        // ISSUE-CAP-004：§4.2 的 parent < child 由单调 CapId 保证，与槽位复用无关。
        let mut state = fresh_state();
        let first = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("first");
        let first_id = state.cap_id_of(first).expect("first cap id");
        state.drop_capability(INIT_TASK_ID, first).expect("drop");
        let second = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .expect("second");
        assert_eq!(second.index(), first.index(), "槽位应被复用");
        let second_id = state.cap_id_of(second).expect("second cap id");
        assert!(second_id > first_id);
        let child = state
            .derive_capability(INIT_TASK_ID, second, rights("Derive"))
            .expect("child");
        assert!(state.cap_id_of(child).expect("child cap id") > second_id);
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn queued_capability_position_keeps_authority_valid() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        state.prepare_user_ipc_caps().unwrap();
        // 接收者未阻塞 → 排队路径：cap 位置变成 `InMessage`。
        state
            .send_message_with_capabilities(
                INIT_TASK_ID,
                2,
                TASK2_SEND_CAP_HANDLE,
                7,
                &[IMAGE_CAP_HANDLE],
            )
            .unwrap();
        assert!(matches!(
            state.positions.find(IMAGE_CAP_HANDLE).unwrap().location,
            CapabilityLocation::InMessage(_)
        ));
        assert_eq!(state.validate_authority(), Ok(()));
        // 承载消息消失而位置仍为 `InMessage` → 位置校验必须拒绝（此前该分支无测试）。
        state.ipc.entries[0] = None;
        state.ipc.count = 0;
        assert_eq!(
            state.validate_authority(),
            Err(AuthorityError::PositionMismatch)
        );
    }

    #[test]
    fn ipc_fifo_blocks_empty_receiver_wakes_and_cleans_on_destroy() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        state.prepare_user_ipc_caps().unwrap();
        assert_eq!(state.receive_message(2), Err(IpcError::QueueEmpty));
        assert_eq!(
            state.tasks.entries[1].unwrap().status,
            TaskStatus::BlockedRecv
        );
        state
            .send_message(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 11)
            .unwrap();
        assert_eq!(state.tasks.entries[1].unwrap().status, TaskStatus::Ready);
        state
            .send_message(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 22)
            .unwrap();
        assert_eq!(state.receive_message(2).unwrap().payload, 11);
        assert_eq!(state.receive_message(2).unwrap().payload, 22);
        assert_eq!(state.receive_message(2), Err(IpcError::QueueEmpty));
        state
            .send_message(INIT_TASK_ID, 2, TASK2_SEND_CAP_HANDLE, 33)
            .unwrap();
        state.yield_task(INIT_TASK_ID).unwrap();
        state.destroy_task(2).unwrap();
        assert_eq!(state.ipc.count, 0);
        assert!(
            state
                .audit
                .any(|event| matches!(event, AuditEvent::MessageDropped { message_id: 3 }))
        );
        assert!(
            state
                .audit
                .any(|event| matches!(event, AuditEvent::TaskDestroyed { task_id: 2, .. }))
        );
    }

    /// STAB-2/N1：进入阻塞前已有可投递信号时不得置 `BlockedRecv`，返回
    /// `Interrupted`（等效 `EINTR`）；否则本任务将等到下一条消息才醒。
    #[test]
    fn receive_message_does_not_block_when_signal_is_already_pending() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(17).unwrap();
        // 用独立 task id，避免与并行测试共享的信号全局状态相撞。
        crate::signal::set_handler(17, 10, 0x2000);
        crate::signal::set_pending(17, 10);
        assert_eq!(state.receive_message(17), Err(IpcError::Interrupted));
        assert_ne!(
            state.tasks.find(17).unwrap().status,
            TaskStatus::BlockedRecv
        );
        crate::signal::clear_pending(17, 10);
        // 清掉信号后恢复原语义：空队列照常置 `BlockedRecv`。
        assert_eq!(state.receive_message(17), Err(IpcError::QueueEmpty));
        assert_eq!(
            state.tasks.find(17).unwrap().status,
            TaskStatus::BlockedRecv
        );
    }

    #[test]
    fn ipc_send_requires_task_send_capability_and_preserves_queue_on_denial() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        // 非持有者：task 2 不持有 init 的 Task cap。
        assert_eq!(
            state.send_message(2, INIT_TASK_ID, TASK_CAP_HANDLE, 7),
            Err(IpcError::NotAuthorized)
        );
        assert_eq!(state.ipc.count, 0);
        let send_cap = state
            .derive_capability(INIT_TASK_ID, TASK_CAP_HANDLE, rights("TaskSend"))
            .unwrap();
        state.move_capability(send_cap, INIT_TASK_ID, 2).unwrap();
        // 授权绑定接收者：该 cap 指向 `Task(1)`，发给 Task(2) 必须被拒。
        assert_eq!(
            state.send_message(2, 2, send_cap, 8),
            Err(IpcError::NotAuthorized)
        );
        assert_eq!(state.ipc.count, 0);
        state.send_message(2, INIT_TASK_ID, send_cap, 9).unwrap();
        assert_eq!(state.receive_message(INIT_TASK_ID).unwrap().payload, 9);
    }

    #[test]
    fn queued_status_survives_sender_destruction_before_or_after_receive() {
        // Each scenario owns its own arena-backed state; Copy is not a deep
        // snapshot of capability/audit storage.
        for consume_first in [false, true] {
            let mut state = fresh_state();
            state.activate_init().unwrap();
            state.create_task(2).unwrap();
            let send = state
                .derive_capability(INIT_TASK_ID, TASK_CAP_HANDLE, rights("TaskSend"))
                .unwrap();
            state.move_capability(send, INIT_TASK_ID, 2).unwrap();
            state.send_message(2, INIT_TASK_ID, send, 37).unwrap();
            assert_eq!(state.ipc.count, 1);
            if consume_first {
                assert_eq!(state.receive_message(INIT_TASK_ID).unwrap().payload, 37);
            }
            state.destroy_task(2).unwrap();
            assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Dead));
            assert_eq!(state.ipc.count, usize::from(!consume_first));
            if !consume_first {
                assert_eq!(state.receive_message(INIT_TASK_ID).unwrap().payload, 37);
            }
            assert_eq!(state.ipc.count, 0);
        }
    }

    #[test]
    fn task_exit_preserves_external_derived_tokens_and_queued_transfers() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        let parent = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .unwrap();
        state.move_capability(parent, INIT_TASK_ID, 2).unwrap();
        let held = state
            .derive_capability(2, parent, rights("SegMapR"))
            .unwrap();
        state.move_capability(held, 2, INIT_TASK_ID).unwrap();
        let queued = state
            .derive_capability(2, parent, rights("SegMapR"))
            .unwrap();
        let send = state
            .derive_capability(INIT_TASK_ID, TASK_CAP_HANDLE, rights("TaskSend"))
            .unwrap();
        state.move_capability(send, INIT_TASK_ID, 2).unwrap();
        state
            .send_message_with_capabilities(2, INIT_TASK_ID, send, 37, &[queued])
            .unwrap();
        state.destroy_task(2).unwrap();
        assert!(state.records.find(parent).is_none());
        assert_eq!(
            state.authorize(INIT_TASK_ID, held, Right::SegMapR),
            Ok(held)
        );
        let message = state.receive_message(INIT_TASK_ID).unwrap();
        assert_eq!(message.sender, 2);
        assert_eq!(message.capabilities[0], queued);
        assert_eq!(
            state.authorize(INIT_TASK_ID, queued, Right::SegMapR),
            Ok(queued)
        );
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn task_destroy_audit_exhaustion_preserves_process_root_and_held_capabilities() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        let process = state.create_process(2).unwrap();
        assert!(state.attach_thread(process, 2));
        state.audit.count = super::MAX_AUDIT_EVENTS - 1;
        let before = state;
        assert_eq!(state.destroy_task(2), Err(TaskError::AuditFull));
        assert_eq!(state, before);
        assert!(state.tasks.is_live(2));
        assert_eq!(state.process_of(2), Some(process));
        assert_ne!(state.tasks.find(2).unwrap().root_ns_cap, Handle::ZERO);
    }

    #[test]
    fn ipc_transfers_capability_atomically_through_message() {
        let mut state = fresh_state();
        state.activate_init().unwrap();
        state.create_task(2).unwrap();
        state.prepare_user_ipc_caps().unwrap();
        assert_eq!(state.receive_message(2), Err(IpcError::QueueEmpty));
        // Invalid transfer leaves both the sender's authority and receiver's wait untouched.
        assert_eq!(
            state.send_message_with_capabilities(
                INIT_TASK_ID,
                2,
                TASK2_SEND_CAP_HANDLE,
                54,
                &[Handle::ZERO],
            ),
            Err(IpcError::InvalidCapability)
        );
        assert_eq!(state.holder_of(IMAGE_CAP_HANDLE), Some(INIT_TASK_ID));
        assert_eq!(
            state.tasks.find(2).map(|task| task.status),
            Some(TaskStatus::BlockedRecv)
        );
        state
            .send_message_with_capabilities(
                INIT_TASK_ID,
                2,
                TASK2_SEND_CAP_HANDLE,
                55,
                &[IMAGE_CAP_HANDLE],
            )
            .unwrap();
        assert_eq!(state.ipc.count, 0);
        // 前 8 条是 §14 步骤 9 的初始 Authority 审计（含三条初始 CapMinted）；随后是
        // SPEC-071 的 Task 状态迁移（`prepare_user_ipc_caps`/`receive_message` 的空队列阻塞
        // 与投递唤醒）、§13.1 的携带 Capability 位置变化（直投：`HeldBy(init)` → `HeldBy(2)`）
        // 与消息事件。
        assert_eq!(state.audit.count, 14);
        assert_eq!(
            state.audit.entry(state.audit.len() - 3),
            Some(AuditEvent::CapabilityMoved {
                cap: IMAGE_CAP_HANDLE,
                from: CapabilityLocation::HeldByTask(INIT_TASK_ID),
                to: CapabilityLocation::HeldByTask(2),
            })
        );
        assert!(matches!(
            state.audit.entry(state.audit.len() - 4),
            Some(AuditEvent::MessageSent { message_id: 1, .. })
        ));
        assert_eq!(
            state.audit.entry(state.audit.len() - 2),
            Some(AuditEvent::TaskStateChanged {
                task_id: 2,
                status: TaskStatus::Ready
            })
        );
        assert!(matches!(
            state.audit.entry(state.audit.len() - 1),
            Some(AuditEvent::MessageReceived { message_id: 1, .. })
        ));
        assert_eq!(
            state.positions.find(IMAGE_CAP_HANDLE).unwrap().location,
            CapabilityLocation::HeldByTask(2)
        );
        assert_eq!(state.receive_message(2).unwrap().payload, 55);
        assert_eq!(
            state.send_message_with_capabilities(
                INIT_TASK_ID,
                2,
                TASK2_SEND_CAP_HANDLE,
                66,
                &[IMAGE_CAP_HANDLE]
            ),
            Err(IpcError::CapabilityHolderMismatch)
        );
        assert_eq!(state.ipc.count, 0);
    }

    #[test]
    fn authorize_grants_held_capability_with_right() {
        let state = fresh_state();
        assert_eq!(
            state.authorize(INIT_TASK_ID, IMAGE_CAP_HANDLE, Right::SegMapR),
            Ok(IMAGE_CAP_HANDLE)
        );
        assert_eq!(
            state.authorize(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, Right::NsResolve),
            Ok(NAMESPACE_CAP_HANDLE)
        );
        assert_eq!(
            state.authorize(INIT_TASK_ID, NAMESPACE_CAP_HANDLE, Right::SegMapW),
            Err(AuthError::MissingRight)
        );
    }

    #[test]
    fn authorize_denies_missing_right() {
        let state = fresh_state();
        // 初始 image cap 只有 SegMapR/MapX/Destroy，没有 SegMapW。
        assert_eq!(
            state.authorize(INIT_TASK_ID, IMAGE_CAP_HANDLE, Right::SegMapW),
            Err(AuthError::MissingRight)
        );
    }

    #[test]
    fn authorize_reports_unknown_and_stale_handles_distinctly() {
        let mut state = fresh_state();
        let unallocated = Handle::new(60, 1).unwrap();
        assert_eq!(
            state.authorize(INIT_TASK_ID, unallocated, Right::SegMapR),
            Err(AuthError::NoSuchCapability)
        );
        let cap = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive"))
            .unwrap();
        state.drop_capability(INIT_TASK_ID, cap).unwrap();
        state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive"))
            .unwrap();
        assert_eq!(
            state.authorize(INIT_TASK_ID, cap, Right::Derive),
            Err(AuthError::StaleHandle)
        );
    }

    #[test]
    fn authorize_rejects_non_holder() {
        let state = fresh_state();
        assert_eq!(
            state.authorize(2, IMAGE_CAP_HANDLE, Right::SegMapR),
            Err(AuthError::NotHolder)
        );
    }

    fn exc_state() -> super::BootstrapState {
        let mut state = fresh_state();
        state.exc_source_create(ExcKind::PageFault).unwrap();
        state.exc_source_create(ExcKind::SyscallTrap).unwrap();
        state
    }

    #[test]
    fn exc_source_create_mints_distinct_caps_and_audits() {
        let state = exc_state();
        assert_eq!(state.exc_sources.count, 2);
        let page_fault = state.exc_sources.find(PAGE_FAULT_SOURCE_ID).unwrap();
        assert_eq!(page_fault.kind, ExcKind::PageFault);
        assert_eq!(page_fault.cap, EXC_PAGE_FAULT_HANDLE);
        assert_eq!(
            state.records.find(EXC_PAGE_FAULT_HANDLE).unwrap().rights,
            EXC_SOURCE_RIGHTS
        );
        assert_eq!(
            state.exc_sources.find(SYSCALL_TRAP_SOURCE_ID).unwrap().cap,
            EXC_SYSCALL_TRAP_HANDLE
        );
        let counts = state.exc_audit_counts();
        assert_eq!(counts.created, 2);
        assert_eq!(counts.subscribed, 0);
        assert!(state.validate_authority().is_ok());
    }

    #[test]
    fn exc_subscribe_checks_holder_kind_and_duplicates() {
        let mut state = exc_state();
        let page_cap = EXC_PAGE_FAULT_HANDLE;
        assert_eq!(
            state.exc_subscribe(INIT_TASK_ID, page_cap, ExcKind::PageFault),
            Ok(PAGE_FAULT_SOURCE_ID)
        );
        assert_eq!(
            state.exc_subscribe(INIT_TASK_ID, page_cap, ExcKind::PageFault),
            Err(ExcError::AlreadySubscribed)
        );
        assert_eq!(
            state.exc_subscribe(INIT_TASK_ID, page_cap, ExcKind::SyscallTrap),
            Err(ExcError::KindMismatch)
        );
        assert_eq!(
            state.exc_subscribe(2, page_cap, ExcKind::PageFault),
            Err(ExcError::NoSuchTask)
        );
        assert_eq!(
            state.exc_subscribe(
                INIT_TASK_ID,
                Handle::new(61, 1).unwrap(),
                ExcKind::PageFault
            ),
            Err(ExcError::NoSuchSource)
        );
        // 缺少 ExcSubscribe：把源 cap 权限改窄后触发 MissingRight。
        let mut corrupted = state.records.find(page_cap).expect("source cap");
        corrupted.rights = Rights::from_rights(&[Right::Derive]);
        state
            .records
            .set_index(page_cap.index() as usize, Some(corrupted));
        assert_eq!(
            state.exc_subscribe(INIT_TASK_ID, page_cap, ExcKind::PageFault),
            Err(ExcError::MissingRight)
        );
        let mut restored = state.records.find(page_cap).expect("source cap");
        restored.rights = EXC_SOURCE_RIGHTS;
        state
            .records
            .set_index(page_cap.index() as usize, Some(restored));
        state.create_task(2).unwrap();
        state.move_capability(page_cap, INIT_TASK_ID, 2).unwrap();
        assert_eq!(
            state.exc_subscribe(INIT_TASK_ID, page_cap, ExcKind::PageFault),
            Err(ExcError::NotHolder)
        );
    }

    #[test]
    fn exc_unsubscribe_removes_and_audits_only_when_subscribed() {
        let mut state = exc_state();
        let page_cap = EXC_PAGE_FAULT_HANDLE;
        state
            .exc_subscribe(INIT_TASK_ID, page_cap, ExcKind::PageFault)
            .unwrap();
        assert_eq!(
            state.exc_unsubscribe(INIT_TASK_ID, page_cap),
            Ok(PAGE_FAULT_SOURCE_ID)
        );
        assert_eq!(
            state.exc_unsubscribe(INIT_TASK_ID, page_cap),
            Err(ExcError::NotSubscribed)
        );
        assert_eq!(
            state.exc_sources.find(PAGE_FAULT_SOURCE_ID).unwrap().count,
            0
        );
        assert_eq!(state.exc_audit_counts().unsubscribed, 1);
    }

    #[test]
    fn exc_source_destroy_removes_the_source_and_stales_its_cap() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        let page_cap = EXC_PAGE_FAULT_HANDLE;
        state
            .exc_subscribe(INIT_TASK_ID, page_cap, ExcKind::PageFault)
            .unwrap();
        assert_eq!(
            state.exc_sources.find(PAGE_FAULT_SOURCE_ID).unwrap().count,
            1
        );

        // 成功：源离开活动表、订阅集合随之消失、cap 的目标不再存活、其余源不受影响。
        assert_eq!(state.exc_source_destroy(INIT_TASK_ID, page_cap), Ok(()));
        assert!(state.exc_sources.find(PAGE_FAULT_SOURCE_ID).is_none());
        assert!(!state.target_live(ObjectRef::ExcSource(PAGE_FAULT_SOURCE_ID)));
        assert!(state.exc_sources.find(SYSCALL_TRAP_SOURCE_ID).is_some());
        assert!(state.validate_authority().is_ok());

        // 失败路径：同一 cap 再销毁（源已不在）、未知句柄、非持有者、缺 `ExcSourceDestroy`。
        assert_eq!(
            state.exc_source_destroy(INIT_TASK_ID, page_cap),
            Err(ExcError::NoSuchSource)
        );
        assert_eq!(
            state.exc_source_destroy(INIT_TASK_ID, Handle::new(61, 1).unwrap()),
            Err(ExcError::NoSuchSource)
        );
        assert_eq!(
            state.exc_source_destroy(2, EXC_SYSCALL_TRAP_HANDLE),
            Err(ExcError::NotHolder)
        );
        let mut corrupted = state
            .records
            .find(EXC_SYSCALL_TRAP_HANDLE)
            .expect("syscall trap cap");
        corrupted.rights = Rights::from_rights(&[Right::ExcSubscribe]);
        state
            .records
            .set_index(EXC_SYSCALL_TRAP_HANDLE.index() as usize, Some(corrupted));
        assert_eq!(
            state.exc_source_destroy(INIT_TASK_ID, EXC_SYSCALL_TRAP_HANDLE),
            Err(ExcError::MissingRight)
        );
        // 失败路径不改变状态。
        assert!(state.exc_sources.find(SYSCALL_TRAP_SOURCE_ID).is_some());
    }

    #[test]
    fn exc_raise_writes_pending_for_blocked_subscriber() {
        let mut state = exc_state();
        let page_source = PAGE_FAULT_SOURCE_ID;
        state.create_task(2).unwrap();
        state.exc_source_add_subscriber(page_source, 2).unwrap();
        state.tasks.block_recv(2).unwrap();

        let outcome = state.exc_raise(page_source, ExcKind::PageFault).unwrap();
        assert_eq!(outcome.delivered, 1);
        assert_eq!(outcome.pending, 1);
        assert_eq!(outcome.payload, (1 << 16) | 1);
        assert_eq!(
            state.tasks.find(2).unwrap().status,
            TaskStatus::Ready,
            "直投应把 BlockedRecv 唤醒为 Ready"
        );
        let message = state.tasks.take_pending(2).unwrap();
        assert_eq!(message.sender, KERNEL_ACTOR);
        assert_eq!(message.payload, outcome.payload);
        assert_eq!(message.id, outcome.message_id);
        assert_eq!(state.ipc.count, 0);
        let counts = state.exc_audit_counts();
        assert_eq!(counts.subscribed, 1);
        assert_eq!(counts.raised, 1);
        assert!(state.validate_authority().is_ok());
    }

    #[test]
    fn exc_raise_queues_notification_for_running_subscriber() {
        let mut state = exc_state();
        let page_source = PAGE_FAULT_SOURCE_ID;
        state.create_task(2).unwrap();
        state.exc_source_add_subscriber(page_source, 2).unwrap();

        let outcome = state.exc_raise(page_source, ExcKind::PageFault).unwrap();
        assert_eq!(outcome.delivered, 1);
        assert_eq!(outcome.pending, 0);
        assert_eq!(state.ipc.count, 1);
        let queued = state.ipc.entries[0].unwrap();
        assert_eq!(queued.sender, KERNEL_ACTOR);
        assert_eq!(queued.receiver, 2);
        assert_eq!(queued.payload, outcome.payload);
        assert!(state.validate_authority().is_ok());
    }

    #[test]
    fn exc_raise_rejects_unknown_source_and_kind_mismatch() {
        let mut state = exc_state();
        assert_eq!(
            state.exc_raise(99, ExcKind::PageFault),
            Err(ExcError::NoSuchSource)
        );
        assert_eq!(
            state.exc_raise(PAGE_FAULT_SOURCE_ID, ExcKind::SyscallTrap),
            Err(ExcError::KindMismatch)
        );
    }

    #[test]
    fn platform_init_witnesses_pending_delivery_and_audits() {
        let mut state = fresh_state();
        state.platform_init().unwrap();
        let boot = state.exc_boot.unwrap();
        assert_eq!(boot.delivered, 1);
        assert_eq!(boot.pending, 1);
        assert!(boot.task_ready_after);
        assert_eq!(boot.payload, (1 << 16) | 1);
        assert_eq!(boot.message_id, 1);
        assert_eq!(
            state.exc_sources.find(PAGE_FAULT_SOURCE_ID).unwrap().cap,
            EXC_PAGE_FAULT_HANDLE
        );
        let counts = state.exc_audit_counts();
        assert_eq!(counts.created, 2);
        assert_eq!(counts.subscribed, 1);
        assert_eq!(counts.raised, 1);
        assert!(state.validate_authority().is_ok());
    }

    #[test]
    fn platform_segment_ids_and_cap_slots_are_stable_and_disjoint() {
        // 切片 R：Segment 槽位 id 与帧归属标签**恒等**（`100 + id` 命名空间已取消）。
        assert_eq!(crate::frames::SEG_VSPACE, PLATFORM_SEGMENT_ID_FIRST);
        assert_eq!(crate::frames::SEG_COW, 3);
        assert_eq!(crate::frames::SEG_TASK1_CODE, 4);
        assert_eq!(crate::frames::SEG_SPIN2_DATA, PLATFORM_SEGMENT_ID_LAST);
        assert_eq!(PLATFORM_SEGMENT_COUNT, 13);
        assert_eq!(USER_SEGMENT_ID_FIRST, PLATFORM_SEGMENT_ID_LAST + 1);

        // 平台根 cap 的槽位区间既不碰初始根/异常源（1..5），也不碰 ring3 见证程序
        // 内嵌句柄所用的最低空闲槽（6/7）。
        assert_eq!(PLATFORM_SEGMENT_CAP_SLOT_BASE, 32);
        for id in PLATFORM_SEGMENT_ID_FIRST..=PLATFORM_SEGMENT_ID_LAST {
            let slot = platform_segment_cap_slot(id);
            assert!((32..45).contains(&slot), "平台槽 {slot} 越界");
        }
        assert_eq!(
            platform_segment_cap_handle(2).encode(),
            0x0000_0001_0000_0020
        );
        assert_eq!(
            platform_segment_cap_handle(14).encode(),
            0x0000_0001_0000_002c
        );
        assert_eq!(PLATFORM_TASK1_CAP_HANDLE.encode(), 0x0000_0001_0000_002d);
        assert_eq!(PLATFORM_TASK2_CAP_HANDLE.encode(), 0x0000_0001_0000_002e);
        assert!(PLATFORM_TASK_RIGHTS.contains(Right::TaskManageVSpace));

        // 只有 VSPACE 与 COW 保留内核直映射。
        assert!(platform_segment_is_direct(crate::frames::SEG_VSPACE));
        assert!(platform_segment_is_direct(crate::frames::SEG_COW));
        assert!(!platform_segment_is_direct(crate::frames::SEG_TASK1_CODE));
    }

    #[test]
    fn platform_root_capability_is_minted_at_an_explicit_kernel_held_slot() {
        let mut state = fresh_state();
        let mut frames = [0u64; MAX_SEGMENT_FRAMES];
        frames[0] = 0x20_0000;
        frames[1] = 0x21_0000;
        state.set_segment_at(
            state.segment_count,
            Some(SegmentObject {
                id: crate::frames::SEG_VSPACE,
                generation: INITIAL_CAP_GENERATION,
                creator: KERNEL_ACTOR,
                owner_space: KERNEL_ACTOR,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector { frames, count: 2 },
                allowed_access: Rights::EMPTY,
                active: true,
            }),
        );
        state.segment_count += 1;

        let handle = state
            .mint_root_capability_at(
                CapabilityLocation::HeldByKernel,
                platform_segment_cap_slot(crate::frames::SEG_VSPACE),
                SEGMENT_ROOT_RIGHTS,
                ObjectRef::Segment(crate::frames::SEG_VSPACE),
            )
            .unwrap();
        assert_eq!(
            handle,
            platform_segment_cap_handle(crate::frames::SEG_VSPACE)
        );
        assert_eq!(handle.encode(), 0x0000_0001_0000_0020);
        assert!(!state.slots.slot_free(handle.index()));
        assert_eq!(state.holder_of(handle), Some(KERNEL_ACTOR));
        assert_eq!(
            state.positions.find(handle).unwrap().location,
            CapabilityLocation::HeldByKernel
        );
        assert_eq!(
            state.authorize(KERNEL_ACTOR, handle, Right::SegMapR),
            Ok(handle)
        );
        // 内核持有的位置不是 Task，故不参与 Task 存活校验；init 的初始 Authority 仍为 3。
        assert_eq!(state.validate_authority(), Ok(()));
        assert_eq!(state.positions.count, INITIAL_CAPABILITY_COUNT as usize + 1);
        assert_eq!(state.records.find(handle).unwrap().holder, KERNEL_ACTOR);

        // 同一槽再铸、槽 0、越界槽都被拒（失败不改状态）。
        for slot in [32, 0, MAX_CAPABILITY_SLOTS as u32] {
            assert_eq!(
                state.mint_root_capability_at(
                    CapabilityLocation::HeldByKernel,
                    slot,
                    SEGMENT_ROOT_RIGHTS,
                    ObjectRef::Segment(crate::frames::SEG_VSPACE),
                ),
                Err(DeriveError::CapacityExceeded)
            );
        }
        assert_eq!(state.positions.count, INITIAL_CAPABILITY_COUNT as usize + 1);
    }

    #[test]
    fn platform_segment_record_witnesses_objects_caps_and_vspace() {
        let mut state = fresh_state();
        for (id, allowed) in [
            (crate::frames::SEG_VSPACE, Rights::EMPTY),
            (
                crate::frames::SEG_TASK1_CODE,
                Rights::from_rights(&[Right::SegMapR, Right::SegMapX]),
            ),
        ] {
            let mut frames = [0u64; MAX_SEGMENT_FRAMES];
            frames[0] = 0x20_0000 + id as u64 * 0x1000;
            frames[1] = 0x21_0000 + id as u64 * 0x1000;
            let count = if id == crate::frames::SEG_VSPACE {
                2
            } else {
                1
            };
            state.set_segment_at(
                state.segment_count,
                Some(SegmentObject {
                    id,
                    generation: INITIAL_CAP_GENERATION,
                    creator: KERNEL_ACTOR,
                    owner_space: KERNEL_ACTOR,
                    pool: crate::frames::Pool::Cpu,
                    frames: SegmentFrames::Vector { frames, count },
                    allowed_access: allowed,
                    active: true,
                }),
            );
            state.segment_count += 1;
            state
                .mint_root_capability_at(
                    CapabilityLocation::HeldByKernel,
                    platform_segment_cap_slot(id),
                    SEGMENT_ROOT_RIGHTS,
                    ObjectRef::Segment(id),
                )
                .unwrap();
        }
        // TASK1_CODE 经 `memseg_map` 留下逻辑映射；VSPACE 保留直映射，故无条目。
        state
            .vspace
            .insert(VspaceEntry {
                task_id: core::num::NonZeroU32::new(INIT_TASK_ID).expect("task id is nonzero"),
                va: 0x0000_0A00_0000_0000,
                seg_id: crate::frames::SEG_TASK1_CODE,
                seg_offset: 0,
                access: Rights::from_rights(&[Right::SegMapR, Right::SegMapX]),
            })
            .unwrap();

        let record = state.platform_segments_record();
        assert_eq!(record.segments, 2);
        assert_eq!(record.roots, 2);
        // SPEC-066：未移交时全部由内核持有（`holders` 只在通过校验的槽上有效）。
        assert_eq!(record.user_roots, 0);
        assert_eq!(record.kernel_roots, 2);
        assert_eq!(record.holders[0], KERNEL_ACTOR); // VSPACE
        assert_eq!(record.holders[1], KERNEL_ACTOR); // COW 未物化
        assert_eq!(record.holders[2], KERNEL_ACTOR); // TASK1_CODE
        assert_eq!(record.task_holders, [KERNEL_ACTOR, KERNEL_ACTOR]);
        assert_eq!(record.first_id, PLATFORM_SEGMENT_ID_FIRST);
        assert_eq!(record.last_id, PLATFORM_SEGMENT_ID_LAST);
        assert_eq!(record.mapped, 1);
        assert_eq!(record.direct, 1);
        assert_eq!(
            record.direct_ids,
            [crate::frames::SEG_VSPACE, crate::frames::SEG_COW]
        );
        assert_eq!(record.vspace, 1);
        // `frame_counts` 按 `id - first_id` 直索引：0=VSPACE(2)、1=COW(3)、2=TASK1_CODE(4)。
        assert_eq!(record.frame_counts[0], 2);
        assert_eq!(record.frame_counts[1], 0, "COW 未物化");
        assert_eq!(record.frame_counts[2], 1);
        // 帧注册表在 host 上未安装，`unified` 无法为真——该字段的权威证据是 QEMU 的
        // `platform_segments_ready.unified=1`（见 xtask 校验器）。
        assert!(!record.unified);
    }

    /// SPEC-066：11 条用户可见平台段 cap 与 2 条平台 Task cap 按属主移交，VSPACE/COW 保留内核。
    #[test]
    fn handover_platform_caps_assigns_owners_and_keeps_kernel_privates() {
        let mut state = fresh_state();
        // task 2 必须存活：属主为它的 cap 会经 `HeldByTask(2)` 的存活校验。
        state.create_task(2).unwrap();
        for id in PLATFORM_SEGMENT_ID_FIRST..=PLATFORM_SEGMENT_ID_LAST {
            let mut frames = [0u64; MAX_SEGMENT_FRAMES];
            frames[0] = 0x30_0000 + id as u64 * 0x1000;
            state.set_segment_at(
                state.segment_count,
                Some(SegmentObject {
                    id,
                    generation: INITIAL_CAP_GENERATION,
                    creator: KERNEL_ACTOR,
                    owner_space: KERNEL_ACTOR,
                    pool: crate::frames::Pool::Cpu,
                    frames: SegmentFrames::Vector { frames, count: 1 },
                    allowed_access: SEGMENT_ROOT_RIGHTS,
                    active: true,
                }),
            );
            state.segment_count += 1;
            state
                .mint_root_capability_at(
                    CapabilityLocation::HeldByKernel,
                    platform_segment_cap_slot(id),
                    SEGMENT_ROOT_RIGHTS,
                    ObjectRef::Segment(id),
                )
                .unwrap();
        }
        state.platform_prepare_task_caps().unwrap();

        let before = state.platform_segments_record();
        assert_eq!(
            (before.roots, before.user_roots, before.kernel_roots),
            (13, 0, 13)
        );

        state.handover_platform_caps().unwrap();

        let record = state.platform_segments_record();
        assert_eq!(record.roots, 13);
        assert_eq!(record.user_roots, 11);
        assert_eq!(record.kernel_roots, 2);
        assert_eq!(record.task_caps, 2);
        // 按 id 2..14 顺序：VSPACE/COW 内核持有，TASK1_*/SPIN1_* 归 1，TASK2_*/SPIN2_* 归 2。
        assert_eq!(
            record.holders,
            [KERNEL_ACTOR, KERNEL_ACTOR, 1, 1, 1, 1, 2, 2, 2, 1, 1, 2, 2]
        );
        assert_eq!(record.task_holders, [INIT_TASK_ID, 2]);

        // 属主可授权、非属主被拒；内核私有两段对任何 Task 都拒绝。
        let x_cap = platform_segment_cap_handle(crate::frames::SEG_TASK1_X);
        assert_eq!(
            state.authorize(INIT_TASK_ID, x_cap, Right::SegMapR),
            Ok(x_cap)
        );
        assert!(state.authorize(2, x_cap, Right::SegMapR).is_err());
        let task2_code = platform_segment_cap_handle(crate::frames::SEG_TASK2_CODE);
        assert_eq!(
            state.authorize(2, task2_code, Right::SegMapR),
            Ok(task2_code)
        );
        assert!(
            state
                .authorize(INIT_TASK_ID, task2_code, Right::SegMapR)
                .is_err()
        );
        for id in [crate::frames::SEG_VSPACE, crate::frames::SEG_COW] {
            let cap = platform_segment_cap_handle(id);
            assert_eq!(state.holder_of(cap), Some(KERNEL_ACTOR));
            assert!(state.authorize(INIT_TASK_ID, cap, Right::SegMapR).is_err());
            assert!(state.authorize(2, cap, Right::SegMapR).is_err());
        }

        // 13 条位置迁移审计（11 段 + 2 task cap），源位置为内核持有。
        let mut moved = 0usize;
        state.audit.for_each(|event| {
            if matches!(
                event,
                AuditEvent::CapabilityMoved {
                    from: CapabilityLocation::HeldByKernel,
                    ..
                }
            ) {
                moved += 1;
            }
        });
        assert_eq!(moved, 13);
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn orphan_segment_reclamation_destroys_unreferenced_user_segment() {
        let mut state = fresh_state();
        let id = USER_SEGMENT_ID_FIRST;
        let generation = INITIAL_CAP_GENERATION;
        state.set_segment_at(
            1,
            Some(SegmentObject {
                id,
                generation,
                creator: INIT_TASK_ID,
                owner_space: INIT_TASK_ID,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0; MAX_SEGMENT_FRAMES],
                    count: 0,
                },
                allowed_access: rights("SegMapR"),
                active: true,
            }),
        );
        state.segment_count = 2;
        let audit_before = state.audit.count;
        let mut released = std::vec::Vec::new();
        state.reclaim_orphaned_segments_with(|segment| {
            released.push(segment);
            true
        });
        assert_eq!(released, std::vec![id]);
        // P3：释放槽对象存储，空页可回收；身份表保留上次代次，槽标记 Free。
        assert!(state.segment_at(1).is_none());
        assert!(super::SEGMENT_POOL.slot_free(&state.segments, 1));
        assert_eq!(
            super::SEGMENT_POOL.slot_generation(&state.segments, 1),
            Some(generation)
        );
        assert_eq!(state.audit.count, audit_before + 1);
        assert_eq!(state.orphan_segment_slot(), None);

        // 帧回收失败时保留对象且不追加销毁事件。
        state.set_segment_at(
            1,
            Some(SegmentObject {
                id,
                generation: INITIAL_CAP_GENERATION,
                creator: INIT_TASK_ID,
                owner_space: INIT_TASK_ID,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0; MAX_SEGMENT_FRAMES],
                    count: 0,
                },
                allowed_access: rights("SegMapR"),
                active: true,
            }),
        );
        let audit_before = state.audit.count;
        state.reclaim_orphaned_segments_with(|_| false);
        assert!(state.segment_at(1).unwrap().active);
        assert_eq!(state.audit.count, audit_before);
    }

    #[test]
    fn orphan_segment_slot_requires_no_capability_mapping_or_exec_mark() {
        let mut state = fresh_state();
        let id = USER_SEGMENT_ID_FIRST;
        state.set_segment_at(
            1,
            Some(SegmentObject {
                id,
                generation: INITIAL_CAP_GENERATION,
                creator: INIT_TASK_ID,
                owner_space: INIT_TASK_ID,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0; MAX_SEGMENT_FRAMES],
                    count: 0,
                },
                allowed_access: rights("SegMapR"),
                active: true,
            }),
        );
        state.segment_count = 2;
        assert_eq!(state.orphan_segment_slot(), Some(1));
        let cap = state
            .mint_root_capability(INIT_TASK_ID, rights("SegMapR"), ObjectRef::Segment(id))
            .unwrap();
        assert!(state.segment_has_capability(id));
        assert_eq!(state.orphan_segment_slot(), None);
        state.retire_capability(cap);
        assert_eq!(state.orphan_segment_slot(), Some(1));
        state.private_exec_segments.set(1);
        assert_eq!(state.orphan_segment_slot(), None);
        state.private_exec_segments.clear(1);
        assert_eq!(state.orphan_segment_slot(), Some(1));
        // 平台段 id 与本状态中的 image 段永不进入用户孤儿回收。
        state.set_segment_at(0, None);
        assert_eq!(state.orphan_segment_slot(), Some(1));
        let mut platform = state.segment_at(1).unwrap();
        platform.id = crate::frames::SEG_TASK1_CODE;
        state.set_segment_at(1, Some(platform));
        assert_eq!(state.orphan_segment_slot(), None);
    }

    #[test]
    fn user_segment_slots_start_after_the_platform_range() {
        let mut state = fresh_state();
        assert_eq!(state.alloc_segment_slot(), Some(USER_SEGMENT_ID_FIRST));
        for id in PLATFORM_SEGMENT_ID_FIRST..=PLATFORM_SEGMENT_ID_LAST {
            state.set_segment_at(
                state.segment_count,
                Some(SegmentObject {
                    id,
                    generation: INITIAL_CAP_GENERATION,
                    creator: KERNEL_ACTOR,
                    owner_space: KERNEL_ACTOR,
                    pool: crate::frames::Pool::Cpu,
                    frames: SegmentFrames::Vector {
                        frames: [0; MAX_SEGMENT_FRAMES],
                        count: 0,
                    },
                    allowed_access: Rights::EMPTY,
                    active: true,
                }),
            );
            state.segment_count += 1;
        }
        assert_eq!(state.alloc_segment_slot(), Some(USER_SEGMENT_ID_FIRST));
    }

    #[test]
    fn stage5_segment_table_exhaustion_is_atomic() {
        let mut state = fresh_state();
        state.segment_count = super::MAX_SEGMENT_OBJECTS;
        let audit_before = state.audit.count;
        assert_eq!(
            state.create_segment_object(
                USER_SEGMENT_ID_FIRST,
                INIT_TASK_ID,
                1,
                rights("SegMapR"),
                0,
                None,
            ),
            Err(MemsegError::CapacityExceeded)
        );
        assert_eq!(state.segment_count, super::MAX_SEGMENT_OBJECTS);
        assert_eq!(state.audit.count, audit_before);
    }

    #[test]
    fn reused_segment_storage_never_revives_an_old_capability_or_wraps_identity() {
        let mut state = fresh_state();
        let mut object = SegmentObject {
            id: USER_SEGMENT_ID_FIRST,
            generation: INITIAL_CAP_GENERATION,
            creator: INIT_TASK_ID,
            owner_space: INIT_TASK_ID,
            pool: crate::frames::Pool::Cpu,
            frames: SegmentFrames::Vector {
                frames: [0; MAX_SEGMENT_FRAMES],
                count: 0,
            },
            allowed_access: rights("SegMapR"),
            active: true,
        };
        state.set_segment_at(1, Some(object));
        state.segment_count = 2;
        let old = state
            .mint_root_capability(
                INIT_TASK_ID,
                rights("SegMapR"),
                ObjectRef::Segment(object.id),
            )
            .unwrap();
        assert!(state.authorize(INIT_TASK_ID, old, Right::SegMapR).is_ok());
        for next in USER_SEGMENT_ID_FIRST + 1..USER_SEGMENT_ID_FIRST + 64 {
            object.active = false;
            state.set_segment_at(1, Some(object));
            assert_eq!(state.alloc_segment_slot(), Some(next));
            assert_eq!(state.reusable_segment_index(), Some(1));
            object.id = next;
            object.active = true;
            state.set_segment_at(1, Some(object));
            assert_eq!(
                state.authorize(INIT_TASK_ID, old, Right::SegMapR),
                Err(AuthError::TargetDead)
            );
        }
        assert_eq!(state.segment_count, 2);
        object.id = u32::MAX;
        object.active = false;
        state.set_segment_at(1, Some(object));
        assert_eq!(state.alloc_segment_slot(), None);
    }

    #[test]
    fn boot_service_frame_vector_preserves_noncontiguous_order_outside_stack_values() {
        let state = fresh_state();
        super::EXTERNAL_FRAME_ARENA.set(state.external_frames, 0, Some(0x9000));
        super::EXTERNAL_FRAME_ARENA.set(
            state.external_frames,
            super::MAX_BOOT_SERVICE_FRAMES - 1,
            Some(0x3000),
        );
        let frames = SegmentFrames::External {
            slice: state.external_frames,
            slots: super::ExternalSlots::Run(0),
            count: super::MAX_BOOT_SERVICE_FRAMES,
        };
        assert_eq!(frames.frame_at(0), Some(0x9000));
        assert_eq!(
            frames.frame_at(super::MAX_BOOT_SERVICE_FRAMES - 1),
            Some(0x3000)
        );
        assert_eq!(frames.frame_at(super::MAX_BOOT_SERVICE_FRAMES), None);
        assert!(core::mem::size_of::<SegmentFrames>() <= (MAX_SEGMENT_FRAMES + 4) * 8);
    }

    #[test]
    fn fragmented_exec_pool_preserves_order_neighbors_and_partial_rollback() {
        use super::{
            EXTERNAL_FRAME_ARENA as arena, MAX_BOOT_SERVICE_FRAMES as base,
            MAX_EXEC_IMAGE_FRAMES as pages, MAX_EXTERNAL_FRAMES as end,
        };
        let state = fresh_state();
        let slice = state.external_frames;
        // Exactly enough isolated slots, including the very last slot.
        for index in base - 1..end {
            if index < end - 2 * pages || index % 2 == end % 2 {
                arena.set(slice, index, Some(0x9000));
            }
        }
        let slots = state.exec_frame_slots(pages).unwrap();
        for page in 0..pages {
            let index = end - 2 * pages + 1 + 2 * page;
            assert_eq!(slots.index(page), index);
            arena.set(slice, index, Some((pages - page - 1) as u64 * 4096));
        }
        assert_eq!(state.exec_frame_slots(1), None);
        let frames = SegmentFrames::External {
            slice,
            slots,
            count: pages,
        };
        assert_eq!(frames.frame_at(0), Some((pages - 1) as u64 * 4096));
        assert_eq!(frames.frame_at(pages - 1), Some(0));
        assert_eq!(frames.frame_at(pages), None);
        frames.clear_external();
        assert_eq!(state.exec_frame_slots(pages), Some(slots));
        arena.set(slice, slots.index(0), Some(0));
        assert_eq!(state.exec_frame_slots(pages), None);
        SegmentFrames::External {
            slice,
            slots,
            count: 1,
        }
        .clear_external();
        assert_eq!(state.exec_frame_slots(pages), Some(slots));
        for index in base - 1..end {
            if index < end - 2 * pages || index % 2 == end % 2 {
                assert_eq!(arena.get(slice, index), Some(0x9000));
            }
        }
    }

    #[test]
    fn exec_vectors_reuse_only_their_own_run_and_keep_public_quotas() {
        let mut state = fresh_state();
        let other = fresh_state();
        let boot = SegmentFrames::External {
            slice: state.external_frames,
            slots: super::ExternalSlots::Run(0),
            count: super::MAX_BOOT_SERVICE_FRAMES,
        };
        super::EXTERNAL_FRAME_ARENA.set(state.external_frames, 0, Some(0));
        let start = super::MAX_BOOT_SERVICE_FRAMES;
        assert_eq!(
            state.exec_frame_slots(534),
            Some(super::ExternalSlots::Run(start))
        );

        let first = SegmentFrames::External {
            slice: state.external_frames,
            slots: super::ExternalSlots::Run(start),
            count: 534,
        };
        for i in 0..534 {
            super::EXTERNAL_FRAME_ARENA.set(
                state.external_frames,
                start + i,
                Some((534 - i) as u64 * 4096),
            );
        }
        let next = start + 534;
        assert_eq!(
            state.exec_frame_slots(534),
            Some(super::ExternalSlots::Run(next))
        );
        let second = SegmentFrames::External {
            slice: state.external_frames,
            slots: super::ExternalSlots::Run(next),
            count: 534,
        };
        for i in 0..534 {
            super::EXTERNAL_FRAME_ARENA.set(state.external_frames, next + i, Some(i as u64 * 4096));
        }
        assert_eq!(first.frame_at(0), Some(534 * 4096));
        assert_eq!(first.frame_at(533), Some(4096));
        assert_eq!(first.frame_at(534), None);
        assert_eq!(
            second.frame_at(0),
            Some(0),
            "physical frame zero occupies a slot"
        );
        assert_eq!(
            other.exec_frame_slots(534),
            Some(super::ExternalSlots::Run(start))
        );
        first.clear_external();
        assert_eq!(
            state.exec_frame_slots(534),
            Some(super::ExternalSlots::Run(start))
        );
        assert_eq!(boot.frame_at(0), Some(0));
        assert_eq!(second.frame_at(533), Some(533 * 4096));
        assert_eq!(
            state.exec_frame_slots(super::MAX_EXEC_IMAGE_FRAMES + 1),
            None
        );
        let before = (state.slots, state.audit.count, state.segment_count);
        assert_eq!(
            state.memseg_create(
                INIT_TASK_ID,
                MAX_SEGMENT_FRAMES + 1,
                Rights::from_rights(&[Right::SegMapR]),
                0
            ),
            Err(MemsegError::CapacityExceeded)
        );
        assert_eq!(
            state.allocate_exec_segment(super::MAX_EXEC_IMAGE_FRAMES + 1, 0),
            Err(MemsegError::CapacityExceeded)
        );
        assert_eq!(
            (state.slots, state.audit.count, state.segment_count),
            before
        );
        second.clear_external();
        assert_eq!(
            state.exec_frame_slots(super::MAX_EXEC_IMAGE_FRAMES),
            Some(super::ExternalSlots::Run(start))
        );
        assert_eq!(state.exec_frame_slots(0), None);
        for index in start..super::MAX_EXTERNAL_FRAMES {
            super::EXTERNAL_FRAME_ARENA.set(state.external_frames, index, Some(0));
        }
        assert_eq!(state.exec_frame_slots(1), None);
    }

    #[test]
    fn stage5_message_queue_high_water_survives_full_rejection_and_receive() {
        let mut queue = super::IpcQueue::empty();
        let message = super::IpcMessage {
            id: 1,
            sender: INIT_TASK_ID,
            sender_generation: 1,
            receiver: 2,
            payload: 0,
            capabilities: [Handle::ZERO; super::MAX_MESSAGE_CAPABILITIES],
            capability_count: 0,
            sender_space: super::INIT_TASK_ID,
        };
        for _ in 0..super::MAX_MESSAGES {
            queue.send(message).unwrap();
        }
        assert_eq!(queue.send(message), Err(IpcError::QueueFull));
        assert_eq!(queue.count, super::MAX_MESSAGES);
        assert_eq!(queue.peak_count, super::MAX_MESSAGES);
        queue.receive(2).unwrap();
        assert_eq!(queue.peak_count, super::MAX_MESSAGES);
    }

    #[test]
    fn platform_create_segment_validates_id_range_and_access_first() {
        let mut state = fresh_state();
        // id 必须在平台区间内：image 的 1 与用户区间的 15 都被拒。
        for id in [IMAGE_SEGMENT_ID, USER_SEGMENT_ID_FIRST] {
            assert_eq!(
                state.platform_create_segment(id, 1, Rights::EMPTY, 0),
                Err(MemsegError::CapacityExceeded)
            );
        }
        assert_eq!(
            state.platform_create_segment(crate::frames::SEG_VSPACE, 0, Rights::EMPTY, 0),
            Err(MemsegError::ZeroSize)
        );
        // 非空权限必须是 Segment 访问集的子集（`TaskSend` 不是 Segment 权限）。
        assert_eq!(
            state.platform_create_segment(crate::frames::SEG_TASK1_CODE, 1, rights("TaskSend"), 0),
            Err(MemsegError::InvalidAccess)
        );
        // 参数合法时进入取帧路径；host 未安装帧注册表，故以 `NoMemory` 结束
        // （真实取帧/清零/铸 cap 由 QEMU 的 `platform_segments_ready` 覆盖）。
        assert_eq!(
            state.platform_create_segment(
                crate::frames::SEG_TASK1_CODE,
                1,
                rights("SegMapR,SegMapX"),
                0
            ),
            Err(MemsegError::NoMemory)
        );
    }

    /// S2-D4：造一个含 task 2、一个活动 Segment 对象与其根 Capability 的授权表。
    ///
    /// 只登记对象元数据、**不取真实帧**——本组测试只覆盖「任何状态修改之前」的前置拒绝，
    /// 以及帧分配失败时的原子性；真实地址空间构造由 QEMU 见证（`task_ready`）。
    fn task_state() -> (super::BootstrapState, Handle, Handle) {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        state.set_segment_at(
            0,
            Some(SegmentObject {
                id: crate::frames::SEG_TASK1_CODE,
                generation: INITIAL_CAP_GENERATION,
                creator: KERNEL_ACTOR,
                owner_space: KERNEL_ACTOR,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0x1000; MAX_SEGMENT_FRAMES],
                    count: 2,
                },
                allowed_access: Rights::from_rights(&[Right::SegMapR, Right::SegMapX]),
                active: true,
            }),
        );
        state.segment_count = 1;
        let segment = ObjectRef::Segment(crate::frames::SEG_TASK1_CODE);
        let code_cap = state
            .mint_root_capability(INIT_TASK_ID, code_rights(), segment)
            .unwrap();
        // 同一授权表里的「缺 SegMapX」cap：用于权限不足的拒绝分支。
        let weak_cap = state
            .mint_root_capability(
                INIT_TASK_ID,
                Rights::from_rights(&[Right::Derive, Right::SegMapR, Right::SegDestroy]),
                segment,
            )
            .unwrap();
        (state, code_cap, weak_cap)
    }

    fn code_rights() -> Rights {
        Rights::from_rights(&[
            Right::Derive,
            Right::SegMapR,
            Right::SegMapX,
            Right::SegDestroy,
        ])
    }

    fn create_request(code_cap: Handle) -> super::TaskCreateRequest {
        super::TaskCreateRequest {
            code_seg_cap: code_cap,
            code_offset: 0,
            code_pages: 1,
            load_base: crate::user::USER3_CODE_VA,
            entry: crate::user::USER3_CODE_VA,
            stack_top: crate::user::USER3_STACK_VA + crate::mem::FRAME_SIZE,
            parent_ns_cap: NAMESPACE_CAP_HANDLE,
            root_rights: Rights::from_rights(&[Right::NsResolve]),
            initial_caps: [Handle::ZERO; super::MAX_TASK_INITIAL_CAPS],
            name: 0,
        }
    }

    /// S2-D4：`task_create` 的九类前置拒绝必须**在任何状态修改之前**发生。
    #[test]
    fn task_create_rejects_every_precondition_without_state_change() {
        let (state, code_cap, weak_cap) = task_state();
        let before = state;
        let boot_root = 0x2000;
        let cases: [(super::TaskCreateRequest, super::TaskCreateError); 8] = [
            // 1. 代码 cap 缺 SegMapX。
            (
                super::TaskCreateRequest {
                    code_seg_cap: weak_cap,
                    ..create_request(code_cap)
                },
                super::TaskCreateError::MissingRight,
            ),
            // 2. 入口越出代码范围。
            (
                super::TaskCreateRequest {
                    entry: crate::user::USER3_BASE_VA + 0x9000,
                    ..create_request(code_cap)
                },
                super::TaskCreateError::InvalidEntry,
            ),
            // 3. 代码页数为 0。
            (
                super::TaskCreateRequest {
                    code_pages: 0,
                    ..create_request(code_cap)
                },
                super::TaskCreateError::InvalidCodeRange,
            ),
            // 4. code_offset + code_pages 超出该 Segment 的帧数（2）。
            (
                super::TaskCreateRequest {
                    code_offset: 2,
                    code_pages: 1,
                    ..create_request(code_cap)
                },
                super::TaskCreateError::InvalidCodeRange,
            ),
            // 5. 父 Namespace cap 不是 Namespace（用 image Segment cap）。
            (
                super::TaskCreateRequest {
                    parent_ns_cap: IMAGE_CAP_HANDLE,
                    ..create_request(code_cap)
                },
                super::TaskCreateError::InvalidNamespace,
            ),
            // 6. root_rights 缺 NsResolve。
            (
                super::TaskCreateRequest {
                    root_rights: Rights::from_rights(&[Right::NsBind]),
                    ..create_request(code_cap)
                },
                super::TaskCreateError::RightsExceeded,
            ),
            // 7. root_rights ⊄ parent_ns_cap.rights（root 的 Namespace 权限不含 NsResolve？含；
            //    故用 NsDestroy 之外的自造位集：NsResolve ∪ {NsDestroy} 仍在父内，改用
            //    父 cap 之外的权限——这里以「类型不符」的 Segment 权限触发 RightsExceeded）。
            (
                super::TaskCreateRequest {
                    root_rights: Rights::from_rights(&[Right::NsResolve, Right::SegMapR]),
                    ..create_request(code_cap)
                },
                super::TaskCreateError::RightsExceeded,
            ),
            // 8. initial_caps 重复。
            (
                super::TaskCreateRequest {
                    initial_caps: [TASK_CAP_HANDLE, TASK_CAP_HANDLE],
                    ..create_request(code_cap)
                },
                super::TaskCreateError::DuplicateCap,
            ),
        ];
        for (index, (request, expected)) in cases.into_iter().enumerate() {
            let mut state = state;
            assert_eq!(
                state.task_create(INIT_TASK_ID, &request, boot_root, 0),
                Err(expected),
                "case {index} must be rejected"
            );
            assert_eq!(state, before, "case {index} must not modify state");
        }
    }

    /// S2-D4：`initial_caps` 含活动 Task 的结构性根 Capability 必须被拒（§8.1 前置 8）。
    #[test]
    fn task_create_rejects_structural_root_in_initial_caps() {
        let (mut state, code_cap, _) = task_state();
        // 把 task 2 的结构性根设成一条普通 Task cap（Namespace 根与 parent_ns_cap 同一条，
        // 无法在 initial_caps 里与前置 5 区分，故用可区分的替身钉住该分支）。
        state.tasks.set_root_ns_cap(2, TASK_CAP_HANDLE).unwrap();
        let before = state;
        let request = super::TaskCreateRequest {
            initial_caps: [TASK_CAP_HANDLE, Handle::ZERO],
            ..create_request(code_cap)
        };
        assert_eq!(
            state.task_create(INIT_TASK_ID, &request, 0x2000, 0),
            Err(super::TaskCreateError::StructuralCap)
        );
        assert_eq!(state, before);
    }

    /// S2-D4：非持有者 / 未知句柄 / 帧分配失败的原子性。
    #[test]
    fn task_create_rejects_foreign_handles_and_rolls_back_on_no_memory() {
        let (mut state, code_cap, _) = task_state();
        let before = state;
        // 代码 cap 不在调用者手中（调用者用 task 2）。
        assert_eq!(
            state.task_create(2, &create_request(code_cap), 0x2000, 0),
            Err(super::TaskCreateError::NotHolder)
        );
        assert_eq!(state, before);
        // 合法请求但 host 未安装帧注册表 → 取根表帧失败，且不留半成品。
        assert_eq!(
            state.task_create(INIT_TASK_ID, &create_request(code_cap), 0x2000, 0),
            Err(super::TaskCreateError::NoMemory)
        );
        assert_eq!(state, before);
        // 未分配槽位的「格式合法」句柄 → NoSuchCapability。
        let unset = Handle::new(60, 1).unwrap();
        assert_eq!(
            state.task_create(INIT_TASK_ID, &create_request(unset), 0x2000, 0),
            Err(super::TaskCreateError::NoSuchCapability)
        );
    }

    #[test]
    fn task_create_preflights_all_three_capabilities_and_four_audit_events() {
        for resource in 0..4 {
            let (mut state, code, _) = task_state();
            match resource {
                0 => state.audit.count = super::MAX_AUDIT_EVENTS - 3,
                1 => state.cap_history_count = super::MAX_CAPABILITY_HISTORY - 2,
                2 => state.next_cap_id = u32::MAX - 2,
                _ => {
                    // Free internal reserved slots cannot serve normal mints.
                    for slot in 1..MAX_CAPABILITY_SLOTS as u32 {
                        if state.slots.slot_free(slot) {
                            state.slots.entries[slot as usize].generation = 0;
                        }
                    }
                }
            }
            let before = state;
            assert_eq!(
                state.task_create(INIT_TASK_ID, &create_request(code), 0x2000, 0),
                Err(if resource == 0 {
                    super::TaskCreateError::AuditFull
                } else {
                    super::TaskCreateError::CapacityExceeded
                })
            );
            assert_eq!(state, before);
        }
        let (mut state, code, _) = task_state();
        let thread = state.thread_create(INIT_TASK_ID, 0x1000, 0x2000).unwrap();
        let before = state;
        // Host has no frame registry: shared capabilities pass authorization,
        // then root allocation fails cleanly without touching the fake boot root.
        assert_eq!(
            state.task_create(thread, &create_request(code), 0x2000, 0),
            Err(super::TaskCreateError::NoMemory)
        );
        assert_eq!(state, before);
    }

    /// 切片 V：§8.2「删除自身是合法的」——自毁路径必须先于 `CannotDestroyRunning` 判定生效；
    /// init 仍受结构保护。
    /// SPEC-070：§12.5 硬件执行异常把 **Running** 任务置 `Faulted` 并写唯一 `pending_exc`。
    /// SPEC-071：调度路径的每条迁移都必须追加 `TaskStateChanged`（§13.1/W13）。
    #[test]
    fn every_scheduler_transition_appends_a_state_change_event() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        let base = state.audit.count;
        state.schedule_task(2).unwrap(); // Ready → Running
        assert!(matches!(
            state.audit.entry(state.audit.len() - 1),
            Some(AuditEvent::TaskStateChanged {
                task_id: 2,
                status: TaskStatus::Running
            })
        ));
        state.yield_task(2).unwrap(); // Running → Ready
        assert!(matches!(
            state.audit.entry(state.audit.len() - 1),
            Some(AuditEvent::TaskStateChanged {
                task_id: 2,
                status: TaskStatus::Ready
            })
        ));
        state.block_recv_task(2).unwrap(); // Ready → BlockedRecv
        assert!(matches!(
            state.audit.entry(state.audit.len() - 1),
            Some(AuditEvent::TaskStateChanged {
                task_id: 2,
                status: TaskStatus::BlockedRecv
            })
        ));
        state.wake_recv_task(2).unwrap(); // BlockedRecv → Ready
        assert!(matches!(
            state.audit.entry(state.audit.len() - 1),
            Some(AuditEvent::TaskStateChanged {
                task_id: 2,
                status: TaskStatus::Ready
            })
        ));
        assert_eq!(state.audit.count, base + 4);
        // 无迁移的重复唤醒不得再追加事件（避免把"通知"误记成"迁移"）。
        state.wake_recv_task(2).unwrap();
        assert_eq!(state.audit.count, base + 4);
    }

    #[test]
    fn audit_entries_expose_only_appended_records_and_keep_instances_isolated() {
        let mut first = super::AuditLog::claim();
        let second = super::AuditLog::claim();
        assert_eq!(first.entry(0), None);
        let event = AuditEvent::MessageReceived {
            message_id: 7,
            receiver: 2,
        };
        first.append(event);
        assert_eq!(first.entry(0), Some(event));
        assert_eq!(first.entry(1), None);
        assert_eq!(second.entry(0), None);
    }

    /// SPEC-071：审计容量不足时迁移必须**整体失败**且状态不变（§6.5 先验证后原子提交）。
    #[test]
    fn transition_is_rejected_when_the_audit_log_is_full() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        while state.audit.can_append(1) {
            state.audit.append(AuditEvent::TaskStateChanged {
                task_id: 0,
                status: TaskStatus::Ready,
            });
        }
        let before = state.tasks.find(2).copied().unwrap();
        assert_eq!(state.schedule_task(2), Err(TaskError::AuditFull));
        assert_eq!(state.tasks.find(2).copied().unwrap(), before);
    }

    /// SPEC-071：审计汇总按**目标状态**分类，且 `Dead`（细化态）不产生事件。
    /// SPEC-072：§8.2 内核回收路径——只回收「不可恢复的 Faulted」，并有真实清理效果。
    /// SPEC-073：§12.10 成功动作 2/3/4/5——清 `pending_exc`、存 `kernel_resume_frame`、
    /// 追加 `TaskResumed`、`Faulted → Ready`。
    #[test]
    fn exc_resume_moves_a_recoverable_faulted_task_to_ready() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        state
            .tasks
            .fault(2, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
            .unwrap();
        crate::sched::clear_kernel_resume_frame(2);
        let before = state.audit.count;
        assert!(
            state
                .exc_resume_faulted(2, crate::exc::SretFrame::ZERO)
                .is_ok()
        );
        let task = state.tasks.find(2).copied().unwrap();
        assert_eq!(
            task.status,
            TaskStatus::Ready,
            "成功动作 5：Faulted → Ready"
        );
        assert!(task.pending_exc.is_none(), "成功动作 2：清 pending_exc");
        assert!(
            crate::sched::kernel_resume_frame(2).is_some(),
            "成功动作 3：存 kernel_resume_frame"
        );
        assert!(matches!(
            state.audit.entry(state.audit.len() - 1),
            Some(AuditEvent::TaskResumed { task_id: 2 })
        ));
        assert_eq!(
            state.audit.count,
            before + 1,
            "成功动作 4：恰追加一条 TaskResumed"
        );
        assert!(state.tasks.check_faulted_invariant().is_ok());
        crate::sched::clear_kernel_resume_frame(2);
    }

    /// SPEC-073：前置 5/6/8 的反例——非 `Faulted`、不可恢复种类、已有待消费帧都必须被拒
    /// 且**状态原子不变**。
    #[test]
    fn exc_resume_rejects_precondition_violations_atomically() {
        let mut state = exc_state();
        state.create_task(3).unwrap();
        crate::sched::clear_kernel_resume_frame(3);
        // 前置 5：Ready 不是 Faulted。
        let ready = state.tasks.find(3).copied().unwrap();
        assert_eq!(
            state.exc_resume_faulted(3, crate::exc::SretFrame::ZERO),
            Err(ExcResumeError::NotFaulted)
        );
        assert_eq!(state.tasks.find(3).copied().unwrap(), ready);
        // 前置 6：不可恢复种类。
        state.schedule_task(3).unwrap();
        state
            .tasks
            .fault(3, PAGE_FAULT_SOURCE_ID, ExcKind::DoubleFault)
            .unwrap();
        let faulted = state.tasks.find(3).copied().unwrap();
        assert_eq!(
            state.exc_resume_faulted(3, crate::exc::SretFrame::ZERO),
            Err(ExcResumeError::UnrecoverableFault)
        );
        assert_eq!(
            state.tasks.find(3).copied().unwrap(),
            faulted,
            "被拒的 exc_resume 不得改动任何字段"
        );
        // 前置 8：已有待消费的 kernel_resume_frame。
        state.tasks.find_mut(3).unwrap().pending_exc = Some(PendingExc {
            source_id: PAGE_FAULT_SOURCE_ID,
            kind: ExcKind::PageFault,
        });
        crate::sched::set_kernel_resume_frame(3, crate::exc::SretFrame::ZERO);
        assert_eq!(
            state.exc_resume_faulted(3, crate::exc::SretFrame::ZERO),
            Err(ExcResumeError::FramePending)
        );
        crate::sched::clear_kernel_resume_frame(3);
        state.tasks.find_mut(3).unwrap().pending_exc = None;
        state.tasks.find_mut(3).unwrap().status = TaskStatus::Dead;
    }

    #[test]
    fn kernel_reclaim_destroys_an_unrecoverable_faulted_task() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        state
            .tasks
            .fault(2, PAGE_FAULT_SOURCE_ID, ExcKind::DoubleFault)
            .unwrap();
        assert!(state.is_unrecoverable_faulted(2));
        assert!(state.kernel_reclaim_task(2, None, 0).is_ok());
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Dead));
        assert!(!state.tasks.is_live(2));
        assert!(state.tasks.check_faulted_invariant().is_ok());
    }

    /// SPEC-072：**可恢复**的 Faulted（`PageFault` 且源存活）不得被内核回收——它是 §12.10 的
    /// 候选，回收会绕过未来的恢复路径。
    #[test]
    fn kernel_reclaim_rejects_a_recoverable_faulted_task() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        state
            .tasks
            .fault(2, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
            .unwrap();
        assert!(!state.is_unrecoverable_faulted(2));
        let before = state.tasks.find(2).copied().unwrap();
        assert_eq!(
            state.kernel_reclaim_task(2, None, 0),
            Err(TaskError::NotUnrecoverable)
        );
        assert_eq!(state.tasks.find(2).copied().unwrap(), before);
    }

    /// SPEC-072：非 Faulted（`Ready`）与 init 都不在内核回收的范围内。
    #[test]
    fn kernel_reclaim_rejects_non_faulted_and_init() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        assert!(!state.is_unrecoverable_faulted(2), "Ready 不是不可恢复终态");
        assert_eq!(
            state.kernel_reclaim_task(2, None, 0),
            Err(TaskError::NotUnrecoverable)
        );
        assert_eq!(
            state.kernel_reclaim_task(INIT_TASK_ID, None, 0),
            Err(TaskError::CannotDestroyInit)
        );
    }

    /// SPEC-074：**源销毁不构成回收条件**——§12.10 的 `exc_source_cap` 授权语义未实现，
    /// `exc_resume` 不查源，故源销毁后该任务**仍可恢复**；判据必须与实现的前置一致，
    /// 不能沿用 SPEC-072 过渡口径里"源已销毁 ⇒ 不可恢复"那一支。
    #[test]
    fn destroyed_fault_source_does_not_make_a_faulted_task_reclaimable() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        state
            .tasks
            .fault(2, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
            .unwrap();
        // 摘掉该源记录。
        state.exc_sources.entries[0] = None;
        assert!(
            !state.is_unrecoverable_faulted(2),
            "源销毁不构成回收条件：exc_resume 本就不查源，该任务仍可恢复"
        );
        assert_eq!(
            state.kernel_reclaim_task(2, None, 0),
            Err(TaskError::NotUnrecoverable)
        );
        // 真正的不可恢复终态仍由「种类不可恢复」判定。
        state.tasks.find_mut(2).unwrap().pending_exc = Some(PendingExc {
            source_id: PAGE_FAULT_SOURCE_ID,
            kind: ExcKind::DoubleFault,
        });
        assert!(state.is_unrecoverable_faulted(2));
    }

    #[test]
    fn task_state_audit_counts_each_target_status() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        // 相对基线断言：夹具本身可能已产生状态迁移事件（不是本用例的被测面）。
        let before = state.task_state_audit();
        state.schedule_task(2).unwrap();
        state.yield_task(2).unwrap();
        state.block_recv_task(2).unwrap();
        state.wake_recv_task(2).unwrap();
        let audit = state.task_state_audit();
        assert_eq!(audit.to_running - before.to_running, 1);
        assert_eq!(audit.to_ready - before.to_ready, 2);
        assert_eq!(audit.to_blocked - before.to_blocked, 1);
        assert_eq!(audit.to_faulted - before.to_faulted, 0);
        assert_eq!(audit.total() - before.total(), 4);
        assert_eq!(audit.cap, super::MAX_AUDIT_EVENTS as u32);
        assert!(audit.used <= audit.cap);
    }

    #[test]
    fn faulting_a_running_task_sets_pending_exc_and_faulted_status() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        assert!(
            state
                .tasks
                .fault(2, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
                .is_ok()
        );
        let task = state.tasks.find(2).copied().unwrap();
        assert_eq!(task.status, TaskStatus::Faulted);
        assert_eq!(
            task.pending_exc,
            Some(PendingExc {
                source_id: PAGE_FAULT_SOURCE_ID,
                kind: ExcKind::PageFault,
            })
        );
        assert!(state.tasks.check_faulted_invariant().is_ok());
    }

    /// SPEC-070：§12.5 前置 4——`faulting_task` 非 Running 时拒绝且**状态原子不变**。
    #[test]
    fn faulting_a_non_running_task_is_rejected_without_state_change() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        // init 此刻是 Ready（尚未 activate_init）。
        let before = state.tasks.find(INIT_TASK_ID).copied().unwrap();
        assert_eq!(
            state
                .tasks
                .fault(INIT_TASK_ID, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault),
            Err(TaskError::NotRunning)
        );
        let after = state.tasks.find(INIT_TASK_ID).copied().unwrap();
        assert_eq!(before, after, "被拒的 fault 不得改动任何字段");
        assert!(state.tasks.check_faulted_invariant().is_ok());
    }

    /// SPEC-070：W9 双向不变量在**全部**状态迁移后仍成立；`task_destroy` 清空 `pending_exc`。
    #[test]
    fn faulted_invariant_holds_across_transitions_and_destroy() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        state
            .tasks
            .fault(2, PAGE_FAULT_SOURCE_ID, ExcKind::PageFault)
            .unwrap();
        assert!(state.tasks.check_faulted_invariant().is_ok());
        // §8.2 步骤 6：销毁清空 pending_exc 与 kernel_resume_frame（Faulted 不是 Running，故可销毁）。
        crate::sched::set_kernel_resume_frame(2, crate::exc::SretFrame::ZERO);
        assert!(state.tasks.prepare_destroy(2).is_ok());
        state.tasks.finish_destroy(2).unwrap();
        assert_eq!(crate::sched::kernel_resume_frame(2), None);
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Dead));
        assert!(state.tasks.check_faulted_invariant().is_ok());
    }

    /// SPEC-070：§12.10 的可恢复性矩阵与 §12.5 的"硬件执行异常"判定。
    #[test]
    fn exception_kind_classification_matrix() {
        assert!(!ExcKind::SyscallTrap.is_hardware());
        for kind in [
            ExcKind::PageFault,
            ExcKind::GeneralProtectionFault,
            ExcKind::DivideError,
            ExcKind::InvalidOpcode,
            ExcKind::DoubleFault,
        ] {
            assert!(kind.is_hardware(), "{kind:?} 是硬件执行异常");
        }
        assert!(ExcKind::PageFault.is_recoverable());
        assert!(ExcKind::GeneralProtectionFault.is_recoverable());
        assert!(ExcKind::DivideError.is_recoverable());
        assert!(ExcKind::InvalidOpcode.is_recoverable());
        assert!(
            !ExcKind::DoubleFault.is_recoverable(),
            "DoubleFault 不可恢复"
        );
    }

    /// SPEC-070：`exc_raise_on` 对**非硬件**异常不改 Task 状态（`SYS_TRAP` 语义不变）。
    #[test]
    fn exc_raise_on_keeps_status_for_non_hardware_kinds() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        let before = state.tasks.find(2).copied().unwrap();
        assert!(
            state
                .exc_raise_on(SYSCALL_TRAP_SOURCE_ID, ExcKind::SyscallTrap, 2)
                .is_ok()
        );
        assert_eq!(state.tasks.find(2).copied().unwrap(), before);
    }

    /// SPEC-070：`exc_raise_on` 完整形态——硬件异常置 Faulted，且**无订阅者时不产生消息**。
    #[test]
    fn exc_raise_on_faults_a_running_task_and_delivers_to_nobody() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        let outcome = state
            .exc_raise_on(PAGE_FAULT_SOURCE_ID, ExcKind::PageFault, 2)
            .unwrap();
        assert_eq!(outcome.delivered, 0, "无订阅者时不得产生通知");
        let task = state.tasks.find(2).copied().unwrap();
        assert_eq!(task.status, TaskStatus::Faulted);
        assert!(task.pending_exc.is_some());
        assert!(state.tasks.check_faulted_invariant().is_ok());
    }

    /// SPEC-070：`exc_raise_on` 的前置 4 失败即原子不变（不写 `pending_exc`、不改状态、不产通知）。
    #[test]
    fn exc_raise_on_rejects_a_non_running_faulting_task() {
        let mut state = exc_state();
        let before = state.tasks.find(INIT_TASK_ID).copied().unwrap();
        assert_eq!(
            state.exc_raise_on(PAGE_FAULT_SOURCE_ID, ExcKind::PageFault, INIT_TASK_ID),
            Err(ExcError::NotRunning)
        );
        assert_eq!(state.tasks.find(INIT_TASK_ID).copied().unwrap(), before);
    }

    #[test]
    fn task_destroy_allows_self_and_keeps_init_protected() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        // 让调用者处于 Running，模拟「正在运行的任务销毁自己」。
        state.schedule_task(2).unwrap();
        assert!(state.tasks.is_live(2));
        assert_eq!(state.task_destroy(2, 2, None, 0), Ok(()));
        assert!(!state.tasks.is_live(2), "自毁后目标不再是活动任务");
        // init 仍受保护。
        assert_eq!(
            state.task_destroy(INIT_TASK_ID, INIT_TASK_ID, None, 0),
            Err(TaskError::CannotDestroyInit)
        );
    }

    /// 切片 V：非自毁目标仍在 Running 时，`prepare_destroy` 的既有拒绝语义不变。
    #[test]
    fn task_destroy_still_rejects_running_others() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        assert_eq!(
            state.task_destroy(INIT_TASK_ID, 2, None, 0),
            Err(TaskError::CannotDestroyRunning)
        );
    }

    /// S2-D4 / §8.2 步骤 7：销毁把目标从所有异常源的订阅集合移除。
    #[test]
    fn task_destroy_removes_exception_subscribers() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        let source = PAGE_FAULT_SOURCE_ID;
        state.exc_source_add_subscriber(source, 2).unwrap();
        assert!(
            state
                .exc_sources
                .find(source)
                .unwrap()
                .subscribers
                .iter()
                .flatten()
                .any(|task| *task == 2)
        );
        state.task_destroy(INIT_TASK_ID, 2, None, 0).unwrap();
        assert!(
            !state
                .exc_sources
                .find(source)
                .unwrap()
                .subscribers
                .iter()
                .flatten()
                .any(|task| *task == 2)
        );
    }

    /// S2-D4：`remove_subscriber` 对多个源、多个订阅者都精确移除。
    #[test]
    fn remove_subscriber_covers_every_source() {
        let mut table = super::ExcSourceTable::empty();
        for (index, id) in [1u32, 2].into_iter().enumerate() {
            table.entries[index] = Some(super::ExcSource {
                id,
                kind: ExcKind::PageFault,
                cap: Handle::ZERO,
                subscribers: [Some(2), Some(3), None, None],
                count: 2,
            });
        }
        table.count = 2;
        assert_eq!(table.remove_subscriber(2), 2);
        for entry in table.entries[..table.count].iter().flatten() {
            assert_eq!(entry.count, 1);
            assert_eq!(entry.subscribers[0], Some(3));
            assert_eq!(entry.subscribers[1], None);
        }
        assert_eq!(table.remove_subscriber(9), 0);
    }

    /// S2-D4：`task_create` 成功时追加 `TaskCreated`；`destroy_audit_events` 覆盖消息与 pending。
    #[test]
    fn task_created_event_exists_and_destroy_audit_is_counted() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        state.audit.append(AuditEvent::TaskCreated {
            task_id: 2,
            generation: state.tasks.find(2).unwrap().generation,
        });
        assert!(
            state
                .audit
                .any(|event| matches!(event, AuditEvent::TaskCreated { task_id: 2, .. }))
        );
        // 无消息、无 pending：结构根 token 的 CapDropped + TaskDestroyed。
        assert_eq!(state.destroy_audit_events(2), 2);
    }

    /// S2-D4：`next_free_id` 跳过已占用 id；`remove` 供回滚且不复活已用 id。
    #[test]
    fn next_free_id_and_rollback_remove() {
        let mut table = super::TaskTable::with_init();
        assert_eq!(table.next_free_id(), Some(2));
        table.create(2).unwrap();
        assert_eq!(table.next_free_id(), Some(3));
        table.create(4).unwrap();
        assert_eq!(table.next_free_id(), Some(3));
        assert!(table.remove(2));
        assert_eq!(table.next_free_id(), Some(2));
        assert!(!table.remove(9));
    }

    #[test]
    fn task_create_reclaims_a_dead_slot_only_when_no_free_id_remains() {
        let (mut state, code_cap, _) = task_state();
        for id in 3..super::MAX_TASKS as u32 {
            state.tasks.create(id).unwrap();
        }
        assert_eq!(state.tasks.next_free_id(), None);
        assert_eq!(state.reclaimable_dead_task(), None);
        let before = state;
        assert_eq!(
            state.task_create(INIT_TASK_ID, &create_request(code_cap), 0x2000, 0),
            Err(super::TaskCreateError::CapacityExceeded)
        );
        assert_eq!(state, before);
        state.tasks.find_mut(17).unwrap().status = super::TaskStatus::Dead;
        assert_eq!(state.reclaimable_dead_task(), Some(17));
        let before = state;
        assert_eq!(
            state.task_create(INIT_TASK_ID, &create_request(code_cap), 0x2000, 0),
            Err(super::TaskCreateError::CapacityExceeded),
            "default task_create must still reject a full table with Dead records"
        );
        assert_eq!(state, before);
        // The explicit reclaim variant reaches real frame allocation (NoMemory
        // in the host harness); fallback rollback keeps state intact.
        assert_eq!(
            state.task_create_reclaim(INIT_TASK_ID, &create_request(code_cap), 0x2000, 0),
            Err(super::TaskCreateError::NoMemory)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn domain_id_busy_skips_reuse_of_ids_with_resource_residue() {
        let mut state = fresh_state();
        state.tasks.create(2).unwrap();
        state.tasks.find_mut(2).unwrap().status = TaskStatus::Dead;
        for id in 3..super::MAX_TASKS as u32 {
            state.tasks.create(id).unwrap();
        }
        // 无域残留时满表可复用 Dead 槽。
        assert!(!state.domain_id_busy(2));
        assert_eq!(state.ensure_thread_slot(), Some(2));
        assert!(state.tasks.find(2).is_none());
        // 活跃段仍归属旧域 id 时，Dead 槽不得复用为新任务/fork/线程 id。
        state.tasks.create(2).unwrap();
        state.tasks.find_mut(2).unwrap().status = TaskStatus::Dead;
        state.set_segment_at(
            1,
            Some(SegmentObject {
                id: USER_SEGMENT_ID_FIRST,
                generation: INITIAL_CAP_GENERATION,
                creator: INIT_TASK_ID,
                owner_space: 2,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0x1000; MAX_SEGMENT_FRAMES],
                    count: 1,
                },
                allowed_access: rights("SegMapR"),
                active: true,
            }),
        );
        state.segment_count = 2;
        assert!(state.domain_id_busy(2));
        assert_eq!(state.ensure_thread_slot(), None);
        assert!(
            state.tasks.find(2).is_some(),
            "busy dead slot stays retired"
        );
    }

    #[test]
    fn task_create_reclaim_skips_busy_dead_domain_id() {
        let (mut state, code_cap, _) = task_state();
        for id in 3..super::MAX_TASKS as u32 {
            state.tasks.create(id).unwrap();
        }
        state.tasks.find_mut(17).unwrap().status = super::TaskStatus::Dead;
        state.set_segment_at(
            1,
            Some(SegmentObject {
                id: USER_SEGMENT_ID_FIRST,
                generation: INITIAL_CAP_GENERATION,
                creator: INIT_TASK_ID,
                owner_space: 17,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0x1000; MAX_SEGMENT_FRAMES],
                    count: 1,
                },
                allowed_access: rights("SegMapR"),
                active: true,
            }),
        );
        state.segment_count = 2;
        assert!(state.domain_id_busy(17));
        assert_eq!(state.reclaimable_dead_task(), None);
        assert_eq!(
            state.task_create_reclaim(INIT_TASK_ID, &create_request(code_cap), 0x2000, 0),
            Err(super::TaskCreateError::CapacityExceeded)
        );
    }

    #[test]
    fn clear_segment_slot_marks_clears_both_exec_masks() {
        let mut state = fresh_state();
        let bit = 63usize;
        state.private_exec_segments.set(bit);
        state.exec_staged.set(bit);
        assert!(state.exec_slot_masks_consistent());
        state.clear_segment_slot_marks(bit);
        assert!(!state.private_exec_segments.contains(bit));
        assert!(!state.exec_staged.contains(bit));
        assert!(state.exec_slot_masks_consistent());
        // 跨字（64/65）位同样被统一清零且包含关系不变。
        state.private_exec_segments.set(64);
        state.private_exec_segments.set(65);
        state.exec_staged.set(64);
        state.exec_staged.set(65);
        assert!(state.exec_slot_masks_consistent());
        state.clear_segment_slot_marks(64);
        state.clear_segment_slot_marks(65);
        assert!(!state.private_exec_segments.contains(64));
        assert!(!state.exec_staged.contains(65));
        assert!(state.exec_slot_masks_consistent());
        // 包含关系反例：staged 有而 private 无时断言失败。
        state.exec_staged.set(70);
        assert!(!state.exec_slot_masks_consistent());
    }

    #[test]
    fn stage5_has_one_task_id_after_existing_services() {
        let mut table = super::TaskTable::with_init();
        // 现有服务（含片 C 的 tty）占 2..=16；C 探针取最后一个 id 17。
        for id in 2..=16 {
            table.create(id).unwrap();
        }
        assert_eq!(table.next_free_id(), Some(17));
        table.create(17).unwrap();
        #[cfg(feature = "smp-stress")]
        for id in 18..=25 {
            assert_eq!(table.next_free_id(), Some(id));
            table.create(id).unwrap();
        }
        assert_eq!(table.next_free_id(), None);
    }

    // Only the stress fixture has 26 tasks and 256 capabilities. Pin its
    // measured footprint separately, without changing the runtime stack.
    // 7.1-R R1 P3/P5 与阶段 7.1 时间子集增加段槽表与密封历史字段，
    // 实测由 17_080 B 增至 17_136 B；上限同步为 17_280 B。
    #[cfg(feature = "smp-stress")]
    #[test]
    fn stress_bootstrap_state_does_not_grow() {
        assert!(core::mem::size_of::<super::BootstrapState>() <= 17_280);
    }

    #[cfg(not(feature = "smp-stress"))]
    #[test]
    fn bootstrap_state_stays_within_the_stack_budget() {
        println!(
            "BootstrapState={} B; SegmentFrames={} B",
            core::mem::size_of::<super::BootstrapState>(),
            core::mem::size_of::<SegmentFrames>()
        );
        // `create_state` 按值返回该结构，内核启动栈有限：钉死上限防止后续扩容悄悄超栈。
        let size = core::mem::size_of::<super::BootstrapState>();
        assert!(size <= 16 * 1024, "BootstrapState size = {size} bytes");
        // SPEC-074：审计日志移出结构体后实测 12240 B（原 16312 B，释放 4072 B）。
        // 这里把"余量充足"钉住，既防再次撞 16 KiB 守卫，也防悄悄回归到内联存储。
        assert!(
            size <= 13 * 1024,
            "BootstrapState size = {size} bytes：审计存储应已移出结构体（SPEC-074），余量应 ≥ 3 KiB"
        );
    }

    // -----------------------------------------------------------------------
    // SPEC-113：§15 设备（IOPortRange）与受控 I/O 端口授权
    // -----------------------------------------------------------------------

    #[test]
    fn irq_subscription_delegation_and_destroy_use_current_locations_and_fresh_ids() {
        let mut state = fresh_state();
        state.create_task(2).unwrap();
        state.tasks.find_mut(INIT_TASK_ID).unwrap().status = TaskStatus::Running;
        let (dev, source) = state.dev_irq_create(INIT_TASK_ID, 4).unwrap();
        assert_eq!(
            state.dev_irq_create(INIT_TASK_ID, 4),
            Err(DeviceError::Overlap)
        );
        assert_eq!(
            state.exc_source_destroy(INIT_TASK_ID, source),
            Err(ExcError::MissingRight)
        );
        let delegated = state
            .derive_capability(
                INIT_TASK_ID,
                source,
                Rights::from_rights(&[Right::ExcSubscribe]),
            )
            .unwrap();
        state.move_capability(delegated, INIT_TASK_ID, 2).unwrap();
        state.drop_capability(INIT_TASK_ID, source).unwrap();
        let old_source = state
            .exc_subscribe(2, delegated, ExcKind::ExternalInterrupt)
            .unwrap();
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Ready));
        state.block_recv_task(2).unwrap();
        let event = state
            .exc_raise(old_source, ExcKind::ExternalInterrupt)
            .unwrap();
        assert_eq!(event.woken_tasks, 1 << 2);
        assert_eq!(
            state.tasks.status_of(INIT_TASK_ID),
            Some(TaskStatus::Running)
        );
        state.dev_destroy(INIT_TASK_ID, dev).unwrap();
        assert_eq!(
            state.exc_subscribed(2, delegated, ExcKind::ExternalInterrupt),
            Err(ExcError::NoSuchSource)
        );
        let (new_dev, new_source) = state.dev_irq_create(INIT_TASK_ID, 4).unwrap();
        assert_ne!(state.target_of(new_dev), state.target_of(dev));
        assert_ne!(
            state.target_of(new_source),
            Some(ObjectRef::ExcSource(old_source))
        );
    }

    #[test]
    fn dev_ioport_create_mints_a_typed_device_capability() {
        let mut state = fresh_state();
        let handle = state
            .dev_ioport_create(INIT_TASK_ID, 0x3f8, 8)
            .expect("device created");
        let target = state.target_of(handle).expect("root cap resolves");
        assert_eq!(target.kind(), ObjectKind::Device(DeviceKind::IoPortRange));
        let device = state.devices.find(target.id()).expect("device is live");
        assert_eq!(
            device.range,
            DeviceRange::IoPort {
                base: 0x3f8,
                count: 8
            }
        );
        assert!(device.covers(0x3f8) && device.covers(0x3ff));
        assert!(!device.covers(0x3f7) && !device.covers(0x400));
        // §15.5：根 cap 权限恰为 {Derive, DevIORead, DevIOWrite, DevDestroy}。
        assert_eq!(state.rights_of(handle), Some(DEVICE_IOPORT_RIGHTS));
    }

    #[test]
    fn device_window_creation_requires_boot_image_authority() {
        let mut state = fresh_state();
        state.create_task(2).expect("non-init task");
        assert_eq!(
            state.dev_ioport_create(2, 0x3f8, 8),
            Err(DeviceError::NotAuthorized)
        );
        assert_eq!(
            state.dev_mmio_create(2, 0xfe00_0000, 0x1000),
            Err(DeviceError::NotAuthorized)
        );
        assert_eq!(state.dev_irq_create(2, 4), Err(DeviceError::NotAuthorized));
        assert!(state.dev_ioport_create(INIT_TASK_ID, 0x3f8, 8).is_ok());
    }

    #[test]
    fn dma_registration_requires_authority_and_contiguous_segments() {
        let mut state = fresh_state();
        let rw = Rights::from_rights(&[Right::SegMapR, Right::SegMapW]);
        let mint =
            |state: &mut super::BootstrapState, id: u32, frames: [u64; MAX_SEGMENT_FRAMES]| {
                state.set_segment_at(
                    state.segment_count,
                    Some(SegmentObject {
                        id,
                        generation: INITIAL_CAP_GENERATION,
                        creator: INIT_TASK_ID,
                        owner_space: INIT_TASK_ID,
                        pool: crate::frames::Pool::Cpu,
                        frames: SegmentFrames::Vector { frames, count: 2 },
                        allowed_access: rw,
                        active: true,
                    }),
                );
                state.segment_count += 1;
                state
                    .mint_root_capability(
                        INIT_TASK_ID,
                        Rights::from_rights(&[
                            Right::Derive,
                            Right::SegDestroy,
                            Right::SegMapR,
                            Right::SegMapW,
                        ]),
                        ObjectRef::Segment(id),
                    )
                    .unwrap()
            };
        let uid = USER_SEGMENT_ID_FIRST;
        let mut frames = [0u64; MAX_SEGMENT_FRAMES];
        frames[0] = 0x2000_0000;
        frames[1] = 0x2000_1000;
        let cap = mint(&mut state, uid, frames);
        let reader = state
            .derive_capability(INIT_TASK_ID, cap, rights("Derive,SegMapR"))
            .unwrap();
        for direction in [1, 2] {
            assert_eq!(
                state.dev_dma_register(INIT_TASK_ID, reader, 0, 1, direction),
                Err(super::DmaError::NotAuthorized)
            );
        }
        let first = state.dev_dma_register(INIT_TASK_ID, cap, 0, 2, 1).unwrap();
        assert_eq!((first.phys, first.pages, first.epoch), (0x2000_0000, 2, 1));
        assert_eq!(
            state.dev_dma_register(INIT_TASK_ID, cap, 0, 2, 1),
            Err(super::DmaError::AlreadyRegistered)
        );
        // 登记存活时禁止销毁（尚未映射也拒绝）。
        assert_eq!(
            state.memseg_destroy(INIT_TASK_ID, cap),
            Err(MemsegError::StillMapped)
        );
        let removed = state.dev_dma_unregister(INIT_TASK_ID, cap).unwrap();
        assert_eq!(removed.seg_id, uid);
        assert_eq!(
            state.dev_dma_unregister(INIT_TASK_ID, cap),
            Err(super::DmaError::NotRegistered)
        );

        // 非 boot 映像任务没有登记权（在触碰 Capability 前拒绝）。
        state.create_task(2).unwrap();
        assert_eq!(
            state.dev_dma_register(2, cap, 0, 1, 1),
            Err(super::DmaError::NotAuthorized)
        );

        // 两页段中间有空洞 → NotContiguous；越界与非法方向也拒绝。
        let gid = uid + 1;
        let mut gap = [0u64; MAX_SEGMENT_FRAMES];
        gap[0] = 0x3000_0000;
        gap[1] = 0x3000_2000;
        let gap_cap = mint(&mut state, gid, gap);
        assert_eq!(
            state.dev_dma_register(INIT_TASK_ID, gap_cap, 0, 2, 1),
            Err(super::DmaError::NotContiguous)
        );
        assert_eq!(
            state.dev_dma_register(INIT_TASK_ID, cap, 1, 2, 1),
            Err(super::DmaError::InvalidRange)
        );
        assert_eq!(
            state.dev_dma_register(INIT_TASK_ID, cap, 0, 1, 9),
            Err(super::DmaError::InvalidDirection)
        );
    }

    #[test]
    fn dev_mmio_create_mints_a_page_aligned_window_and_rejects_bad_ranges() {
        let mut state = fresh_state();
        let handle = state
            .dev_mmio_create(INIT_TASK_ID, 0xfe00_0000, 0x2000)
            .expect("mmio window created");
        let target = state.target_of(handle).expect("root cap resolves");
        assert_eq!(target.kind(), ObjectKind::Device(DeviceKind::MmioRegion));
        let device = state.devices.find(target.id()).expect("device is live");
        assert_eq!(
            device.range,
            DeviceRange::Mmio {
                base: 0xfe00_0000,
                len: 0x2000
            }
        );
        assert!(device.covers_mmio(0xfe00_0000, 0x2000));
        assert!(device.covers_mmio(0xfe00_1000, 0x1000));
        assert!(!device.covers_mmio(0xfe00_0000, 0x2001));
        assert!(!device.covers_mmio(0xfe00_1000, 0x1001));
        assert!(!device.covers_mmio(0xfe00_2000, 0x1000));
        assert!(!device.covers_mmio(0xfe00_0000, 0));
        // 端口路径不得把 MMIO 窗口当作 I/O 区间。
        assert!(!device.covers(0x0));
        assert_eq!(state.rights_of(handle), Some(DEVICE_MMIO_RIGHTS));

        assert_eq!(
            state.dev_mmio_create(INIT_TASK_ID, 0xfe00_0000, 0),
            Err(DeviceError::EmptyRange)
        );
        assert_eq!(
            state.dev_mmio_create(INIT_TASK_ID, 0xfe00_0800, 0x1000),
            Err(DeviceError::InvalidRange)
        );
        assert_eq!(
            state.dev_mmio_create(INIT_TASK_ID, 0xfe00_0000, 0x800),
            Err(DeviceError::InvalidRange)
        );
        assert_eq!(
            state.dev_mmio_create(INIT_TASK_ID, u64::MAX - 0xfff, 0x2000),
            Err(DeviceError::InvalidRange)
        );
    }

    #[test]
    fn mmio_records_gate_destroy_fork_and_exec_and_clean_up() {
        let mut state = fresh_state();
        let handle = state
            .dev_mmio_create(INIT_TASK_ID, 0xfe00_0000, 0x1000)
            .expect("mmio window created");
        let id = state.target_of(handle).expect("root cap").id();
        let owner = state.vspace_owner(INIT_TASK_ID);
        let va = 0x0b00_0000_0000u64;
        assert!(state.mmio.insert(MmioMapping {
            task: owner,
            device_id: id,
            va,
            pages: 1,
        }));
        assert!(state.mmio.overlaps(owner, va, 0x1000));
        assert!(!state.mmio.overlaps(owner, va + 0x1000, 0x1000));
        assert!(!state.mmio.overlaps(owner + 1, va, 0x1000));
        // 映射存活期间：设备不可销毁、fork/exec 被拒。
        assert_eq!(
            state.dev_destroy(INIT_TASK_ID, handle),
            Err(DeviceError::Busy)
        );
        assert_eq!(
            state.check_fork_inner(INIT_TASK_ID, false),
            Err(ThreadError::Busy)
        );
        assert_eq!(
            state.check_exec_inner(INIT_TASK_ID, 1, false),
            Err(TaskError::HasLiveThreads)
        );
        // 任务销毁路径清除记录；随后设备可销毁。
        state.mmio.remove_task(owner);
        assert!(!state.mmio.any_for_task(owner));
        assert!(!state.mmio.any_for_device(id));
        state.dev_destroy(INIT_TASK_ID, handle).expect("destroy");
    }

    /// DG-7-5a：销毁 IRQ 设备后同一线可重新建对象，旧句柄指向已删除对象。
    #[test]
    fn irq_line_can_be_rebound_after_destroy_and_the_old_handle_is_dead() {
        let mut state = fresh_state();
        let (device, _source) = state.dev_irq_create(INIT_TASK_ID, 11).unwrap();
        let id = state.target_of(device).expect("irq device cap").id();
        state.dev_destroy(INIT_TASK_ID, device).unwrap();
        assert!(state.devices.find(id).is_none());
        assert_eq!(
            state.irq_line(INIT_TASK_ID, device),
            Err(DeviceError::DeadDevice)
        );
        let (rebound, _) = state
            .dev_irq_create(INIT_TASK_ID, 11)
            .expect("same line is free after destroy");
        assert_ne!(state.target_of(rebound).expect("rebound cap").id(), id);
    }

    #[test]
    fn self_exit_without_translation_quarantines_only_its_own_dma() {
        let mut state = exc_state();
        state.create_task(2).unwrap();
        state.schedule_task(2).unwrap();
        for task in [INIT_TASK_ID, 2] {
            state
                .dma
                .insert(DmaRegistration {
                    task,
                    seg_id: task,
                    offset: 0,
                    pages: 1,
                    phys: u64::from(task) * 4096,
                    direction: DmaDirection::FromDevice,
                    epoch: 0,
                })
                .unwrap();
        }
        state.task_destroy(2, 2, None, 0).unwrap();
        assert!(state.dma.find_segment(2, 2).is_none());
        assert!(state.dma.any_for_segment(2));
        assert!(state.dma.find_segment(INIT_TASK_ID, INIT_TASK_ID).is_some());
    }

    #[test]
    fn dma_task_exit_drops_registrations_and_rebinding_never_reuses_an_epoch() {
        let mut dma = DmaRegistrations::empty();
        let sample = |task, seg_id| DmaRegistration {
            task,
            seg_id,
            offset: 0,
            pages: 1,
            phys: 0x1000,
            direction: DmaDirection::FromDevice,
            epoch: 0,
        };
        let first = dma.insert(sample(7, 3)).expect("registration slot");
        dma.insert(sample(8, 4)).expect("registration slot");
        dma.remove_task(7);
        assert!(dma.find_segment(7, 3).is_none());
        assert!(
            dma.find_segment(8, 4).is_some(),
            "其他属主的登记不随退出清除"
        );
        let rebound = dma.insert(sample(7, 3)).expect("registration slot");
        assert!(
            rebound.epoch > first.epoch,
            "重新登记必须发布新代次，旧代次不复用"
        );
    }

    #[test]
    fn dev_ioport_access_rejects_unknown_width_and_partially_covered_ranges() {
        let mut state = fresh_state();
        let handle = state
            .dev_ioport_create(INIT_TASK_ID, 0xcf8, 8)
            .expect("device created");
        // 未知宽度在授权/硬件访问前拒绝（不会执行 `inl`/`outl`）。
        assert_eq!(
            state.dev_ioport_out(INIT_TASK_ID, handle, 0xcf8, 3, 0),
            Err(DeviceError::InvalidWidth)
        );
        assert_eq!(
            state.dev_ioport_in(INIT_TASK_ID, handle, 0xcfc, 2),
            Err(DeviceError::InvalidWidth)
        );
        // DG-7-1b：整个 4 字节区间都必须在授权窗口内。
        assert_eq!(
            state.dev_ioport_in(INIT_TASK_ID, handle, 0xcfe, 4),
            Err(DeviceError::PortOutOfRange)
        );
        assert_eq!(
            state.dev_ioport_out(INIT_TASK_ID, handle, 0xd00, 4, 0),
            Err(DeviceError::PortOutOfRange)
        );
        // 窄窗口（仅地址端口）对数据端口双字访问同样拒绝。
        let narrow = state
            .dev_ioport_create(INIT_TASK_ID, 0xcf8, 4)
            .expect("narrow device");
        assert_eq!(
            state.dev_ioport_in(INIT_TASK_ID, narrow, 0xcfc, 4),
            Err(DeviceError::PortOutOfRange)
        );
    }

    #[test]
    fn dev_ioport_create_rejects_an_empty_range() {
        let mut state = fresh_state();
        assert_eq!(
            state.dev_ioport_create(INIT_TASK_ID, 0x3f8, 0),
            Err(DeviceError::EmptyRange)
        );
        assert_eq!(state.devices.count, 0);
    }

    #[test]
    fn port_authorization_is_scoped_to_the_device_range() {
        let mut state = fresh_state();
        let handle = state.dev_ioport_create(INIT_TASK_ID, 0x3f8, 8).unwrap();
        // 仅授权层——host 单测不能执行特权 `outb`/`inb`，故不调 `dev_ioport_out`/`_in`。
        assert!(
            state
                .authorize_ioport(INIT_TASK_ID, handle, 0x3f8, 1, Right::DevIOWrite)
                .is_ok()
        );
        assert!(
            state
                .authorize_ioport(INIT_TASK_ID, handle, 0x3ff, 1, Right::DevIORead)
                .is_ok()
        );
        // 区间外的端口——即使持有正确的权利也被拒（受控 I/O 路径的核心约束）。
        assert_eq!(
            state.authorize_ioport(INIT_TASK_ID, handle, 0x2f8, 1, Right::DevIOWrite),
            Err(DeviceError::PortOutOfRange)
        );
        assert_eq!(
            state.authorize_ioport(INIT_TASK_ID, handle, 0x400, 1, Right::DevIORead),
            Err(DeviceError::PortOutOfRange)
        );
    }

    #[test]
    fn port_authorization_requires_the_matching_right() {
        let mut state = fresh_state();
        let handle = state.dev_ioport_create(INIT_TASK_ID, 0x3f8, 8).unwrap();
        let read_only = state
            .derive_capability(
                INIT_TASK_ID,
                handle,
                Rights::from_rights(&[Right::DevIORead]),
            )
            .expect("derived read-only device cap");
        // 无 DevIOWrite ⇒ 写被拒；读仍可。
        assert_eq!(
            state.authorize_ioport(INIT_TASK_ID, read_only, 0x3f8, 1, Right::DevIOWrite),
            Err(DeviceError::MissingRight(Right::DevIOWrite))
        );
        assert!(
            state
                .authorize_ioport(INIT_TASK_ID, read_only, 0x3f8, 1, Right::DevIORead)
                .is_ok()
        );
    }

    #[test]
    fn port_authorization_rejects_a_non_device_capability() {
        let state = fresh_state();
        // 初始 image Segment cap 不是 Device。
        assert_eq!(
            state.authorize_ioport(INIT_TASK_ID, IMAGE_CAP_HANDLE, 0x3f8, 1, Right::DevIOWrite),
            Err(DeviceError::NotADevice)
        );
    }

    #[test]
    fn device_table_saturates_at_its_capacity() {
        let mut state = fresh_state();
        for index in 0..MAX_DEVICES {
            state
                .dev_ioport_create(INIT_TASK_ID, 0x3f8 + index as u16, 1)
                .expect("within capacity");
        }
        assert_eq!(
            state.dev_ioport_create(INIT_TASK_ID, 0x400, 1),
            Err(DeviceError::CapacityExceeded)
        );
    }

    /// EXO-4A：`dev_destroy` 是可见撤销——旧 cap 立即失效，活动表容量释放。
    #[test]
    fn dev_destroy_stales_existing_caps_and_frees_capacity() {
        let mut state = fresh_state();
        let handle = state.dev_ioport_create(INIT_TASK_ID, 0x3f8, 8).unwrap();
        assert!(
            state
                .authorize_ioport(INIT_TASK_ID, handle, 0x3f8, 1, Right::DevIOWrite)
                .is_ok()
        );
        let id = state.target_of(handle).unwrap().id();
        state.dev_destroy(INIT_TASK_ID, handle).unwrap();
        assert!(state.devices.find(id).is_none());
        assert_eq!(state.devices.count, 0);
        assert_eq!(
            state.authorize_ioport(INIT_TASK_ID, handle, 0x3f8, 1, Right::DevIOWrite),
            Err(DeviceError::DeadDevice)
        );
        assert_eq!(
            state.dev_destroy(INIT_TASK_ID, handle),
            Err(DeviceError::DeadDevice)
        );
        // 容量复用：删除后可再次铸造。
        assert!(state.dev_ioport_create(INIT_TASK_ID, 0x3f8, 8).is_ok());
    }

    /// EXO-4A：缺少 `DevDestroy` 的派生 cap 不能销毁设备。
    #[test]
    fn dev_destroy_requires_the_destroy_right() {
        let mut state = fresh_state();
        let handle = state.dev_ioport_create(INIT_TASK_ID, 0x3f8, 8).unwrap();
        let read_only = state
            .derive_capability(
                INIT_TASK_ID,
                handle,
                Rights::from_rights(&[Right::DevIORead]),
            )
            .expect("derived read-only device cap");
        assert_eq!(
            state.dev_destroy(INIT_TASK_ID, read_only),
            Err(DeviceError::MissingRight(Right::DevDestroy))
        );
        // 失败原子性：对象仍在，根 cap 仍可销毁。
        assert!(
            state
                .devices
                .find(state.target_of(handle).unwrap().id())
                .is_some()
        );
        state.dev_destroy(INIT_TASK_ID, handle).unwrap();
    }

    #[test]
    fn validate_authority_rejects_source_cap_without_record() {
        let mut state = exc_state();
        // 源 cap 指向没有 CapRecord 的初始槽 → 违反「每个 live cap 有记录」。
        state.exc_sources.entries[0].as_mut().unwrap().cap = Handle::new(159, 1).unwrap();
        assert_eq!(
            state.validate_authority(),
            Err(AuthorityError::MissingPosition)
        );
    }

    /// M10 / COSIR §7.4：`memseg_protect` 同步改写逻辑访问集与叶 PTE 可写位；
    /// 新增权限缺 Segment 映射授权时整段失败且不改状态。
    #[test]
    fn memseg_protect_atomically_updates_access_and_write_bit() {
        let mut pool = crate::test_support::PagePool::new();
        let root = pool.alloc().unwrap();
        let frame = pool.alloc().unwrap();
        let va = 0x0000_0D00_0000_0000;
        let map = |phys: u64| phys;
        crate::vspace::map_4k(root, va, map, || pool.alloc(), frame, true, true, |_| {}).unwrap();

        let mut state = fresh_state();
        state.set_segment_at(
            0,
            Some(SegmentObject {
                id: 40,
                generation: INITIAL_CAP_GENERATION,
                creator: KERNEL_ACTOR,
                owner_space: KERNEL_ACTOR,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0; MAX_SEGMENT_FRAMES],
                    count: 0,
                },
                allowed_access: rights("SegMapR,SegMapW"),
                active: true,
            }),
        );
        state.segment_count = 1;
        state
            .vspace
            .insert(VspaceEntry {
                task_id: core::num::NonZeroU32::new(INIT_TASK_ID).expect("task id is nonzero"),
                va,
                seg_id: 40,
                seg_offset: 0,
                access: rights("SegMapR,SegMapW"),
            })
            .unwrap();

        // 缩小权限（RW → R）不需要任何 Segment 映射授权。
        let audit_before = state.audit.count;
        state
            .memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va,
                1,
                rights("SegMapR"),
                root,
                0,
            )
            .unwrap();
        assert_eq!(
            crate::vspace::read_leaf(root, va, map).unwrap() & crate::vspace::PT_WRITABLE,
            0
        );
        assert_eq!(
            state.vspace.find(INIT_TASK_ID, va).unwrap().access,
            rights("SegMapR")
        );
        assert_eq!(state.audit.count, audit_before + 1);
        assert!(matches!(
            state.audit.entry(audit_before),
            Some(AuditEvent::VspaceProtChanged {
                task_id: INIT_TASK_ID,
                base,
                page_count: 1,
                access,
                task_cap: TASK_CAP_HANDLE,
            }) if base == va && access == rights("SegMapR")
        ));

        // 增加 W 需要指向同一 Segment 的 SegMapW 授权；失败必须不改变 PTE/访问集。
        assert_eq!(
            state.memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va,
                1,
                rights("SegMapR,SegMapW"),
                root,
                0,
            ),
            Err(MemsegError::MissingMapRight)
        );
        assert_eq!(
            crate::vspace::read_leaf(root, va, map).unwrap() & crate::vspace::PT_WRITABLE,
            0
        );
        assert_eq!(
            state.vspace.find(INIT_TASK_ID, va).unwrap().access,
            rights("SegMapR")
        );

        // 铸一条映射授权后可恢复 RW。
        state
            .mint_root_capability(
                INIT_TASK_ID,
                rights("Derive,SegMapR,SegMapW"),
                ObjectRef::Segment(40),
            )
            .unwrap();
        state
            .memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va,
                1,
                rights("SegMapR,SegMapW"),
                root,
                0,
            )
            .unwrap();
        assert_ne!(
            crate::vspace::read_leaf(root, va, map).unwrap() & crate::vspace::PT_WRITABLE,
            0
        );
        assert_eq!(
            state.vspace.find(INIT_TASK_ID, va).unwrap().access,
            rights("SegMapR,SegMapW")
        );
    }

    /// M10：随消息移动到目标 Task 的 Segment cap 才能满足“新增权限”的映射授权，
    /// 判定必须读位置表的当前持有者，而不是派生时的 `CapRecord.holder`。
    #[test]
    fn memseg_protect_authorizes_a_moved_segment_capability() {
        let mut pool = crate::test_support::PagePool::new();
        let root = pool.alloc().unwrap();
        let frame = pool.alloc().unwrap();
        let va = 0x0000_0D00_0000_0000;
        let map = |phys: u64| phys;
        crate::vspace::map_4k(root, va, map, || pool.alloc(), frame, false, true, |_| {}).unwrap();

        let mut state = fresh_state();
        state.tasks.create_with_entry(2, 0).unwrap();
        state.set_segment_at(
            0,
            Some(SegmentObject {
                id: 40,
                generation: INITIAL_CAP_GENERATION,
                creator: KERNEL_ACTOR,
                owner_space: KERNEL_ACTOR,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0; MAX_SEGMENT_FRAMES],
                    count: 0,
                },
                allowed_access: rights("SegMapR,SegMapW"),
                active: true,
            }),
        );
        state.segment_count = 1;
        state
            .vspace
            .insert(VspaceEntry {
                task_id: core::num::NonZeroU32::new(2).expect("task id is nonzero"),
                va,
                seg_id: 40,
                seg_offset: 0,
                access: rights("SegMapR"),
            })
            .unwrap();
        let task_cap = state
            .mint_root_capability(2, rights("TaskManageVSpace"), ObjectRef::Task(2))
            .unwrap();
        let segment_cap = state
            .mint_root_capability(
                INIT_TASK_ID,
                rights("Derive,SegMapR,SegMapW"),
                ObjectRef::Segment(40),
            )
            .unwrap();

        // 尚未移动：task 2 不持有 Segment cap → 新增 W 被拒。
        assert_eq!(
            state.memseg_protect(2, task_cap, va, 1, rights("SegMapR,SegMapW"), root, 0,),
            Err(MemsegError::MissingMapRight)
        );
        state.move_capability(segment_cap, INIT_TASK_ID, 2).unwrap();
        state
            .memseg_protect(2, task_cap, va, 1, rights("SegMapR,SegMapW"), root, 0)
            .unwrap();
        assert_eq!(
            state.vspace.find(2, va).unwrap().access,
            rights("SegMapR,SegMapW")
        );
    }

    /// M10 / COSIR §7.4：逐条前置失败都保持状态不变。
    #[test]
    fn memseg_protect_rejects_bad_ranges_and_access_atomically() {
        let mut pool = crate::test_support::PagePool::new();
        let root = pool.alloc().unwrap();
        let frame = pool.alloc().unwrap();
        let va = 0x0000_0D00_0000_0000;
        let map = |phys: u64| phys;
        crate::vspace::map_4k(root, va, map, || pool.alloc(), frame, true, true, |_| {}).unwrap();

        let mut state = fresh_state();
        state.set_segment_at(
            0,
            Some(SegmentObject {
                id: 40,
                generation: INITIAL_CAP_GENERATION,
                creator: KERNEL_ACTOR,
                owner_space: KERNEL_ACTOR,
                pool: crate::frames::Pool::Cpu,
                frames: SegmentFrames::Vector {
                    frames: [0; MAX_SEGMENT_FRAMES],
                    count: 0,
                },
                allowed_access: rights("SegMapR,SegMapW"),
                active: true,
            }),
        );
        state.segment_count = 1;
        state
            .vspace
            .insert(VspaceEntry {
                task_id: core::num::NonZeroU32::new(INIT_TASK_ID).expect("task id is nonzero"),
                va,
                seg_id: 40,
                seg_offset: 0,
                access: rights("SegMapR,SegMapW"),
            })
            .unwrap();

        assert_eq!(
            state.memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va,
                0,
                rights("SegMapR"),
                root,
                0,
            ),
            Err(MemsegError::ZeroSize)
        );
        let audit_before = state.audit.count;
        assert_eq!(
            state.memseg_protect(INIT_TASK_ID, TASK_CAP_HANDLE, va, 1, Rights::EMPTY, root, 0,),
            Err(MemsegError::InvalidAccess)
        );
        // X 不在该 Segment 的 allowed_access 内。
        assert_eq!(
            state.memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va,
                1,
                rights("SegMapR,SegMapX"),
                root,
                0,
            ),
            Err(MemsegError::InvalidAccess)
        );
        // 区间中有一页未映射：整段拒绝。
        assert_eq!(
            state.memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va,
                2,
                rights("SegMapR"),
                root,
                0,
            ),
            Err(MemsegError::NotMapped)
        );
        assert_eq!(
            state.memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va + 8,
                1,
                rights("SegMapR"),
                root,
                0,
            ),
            Err(MemsegError::OutOfBounds)
        );
        // 入口页不得失去 X（W8）：把 init 入口临时指向该页，R 集不含 X。
        state.tasks.entries[0].as_mut().unwrap().entry = va;
        assert_eq!(
            state.memseg_protect(
                INIT_TASK_ID,
                TASK_CAP_HANDLE,
                va,
                1,
                rights("SegMapR"),
                root,
                0,
            ),
            Err(MemsegError::EntryMapping)
        );
        state.tasks.entries[0].as_mut().unwrap().entry = 0;
        // 全部失败后状态未动：PTE 仍可写、访问集仍为 RW、审计未增。
        assert_ne!(
            crate::vspace::read_leaf(root, va, map).unwrap() & crate::vspace::PT_WRITABLE,
            0
        );
        assert_eq!(
            state.vspace.find(INIT_TASK_ID, va).unwrap().access,
            rights("SegMapR,SegMapW")
        );
        assert_eq!(state.audit.count, audit_before);
    }

    // -----------------------------------------------------------------------
    // DG-5-4b-3c：受管服务组能力、join 校验与原子销毁
    // -----------------------------------------------------------------------

    fn group_target(state: &BootstrapState, handle: Handle) -> u32 {
        match state.target_of(handle) {
            Some(ObjectRef::Group(id)) => id,
            _ => panic!("expected group capability"),
        }
    }

    #[test]
    fn group_create_mints_a_live_root_capability_with_group_rights() {
        let mut state = fresh_state();
        let handle = state.group_create(INIT_TASK_ID).unwrap();
        let rights = state.rights_of(handle).unwrap();
        assert!(rights.contains(Right::GroupJoin));
        assert!(rights.contains(Right::GroupDestroy));
        assert!(rights.contains(Right::Derive));
        let Some(ObjectRef::Group(group_id)) = state.target_of(handle) else {
            panic!("group capability must target a group");
        };
        assert!(state.target_live(ObjectRef::Group(group_id)));
        assert!(state.group_table().live(group_id));

        let mut created = 0;
        let mut minted = 0;
        state.audit.for_each(|event| match event {
            AuditEvent::ObjectCreated { object_id, kind } if *kind == ObjectKind::Group => {
                assert_eq!(*object_id, group_id);
                created += 1;
            }
            AuditEvent::CapabilityMinted { cap, .. } if *cap == handle => minted += 1,
            _ => {}
        });
        assert_eq!((created, minted), (1, 1));
    }

    #[test]
    fn group_join_requires_both_rights_and_membership_is_immutable() {
        let mut state = fresh_state();
        let group = state.group_create(INIT_TASK_ID).unwrap();
        state.create_task(2).unwrap();
        let member = state
            .mint_root_capability(INIT_TASK_ID, TASK_RIGHTS, ObjectRef::Task(2))
            .unwrap();
        state.group_join(INIT_TASK_ID, group, member).unwrap();
        assert_eq!(
            state.group_join(INIT_TASK_ID, group, member),
            Err(GroupOpError::Group(GroupError::AlreadyMember))
        );
        // 自身不能成为成员。
        assert_eq!(
            state.group_join(INIT_TASK_ID, group, TASK_CAP_HANDLE),
            Err(GroupOpError::InvalidMember)
        );
        // 只有组销毁权、没有 GroupJoin 的副本被拒绝。
        let group_id = group_target(&state, group);
        let destroy_only = state
            .mint_root_capability(
                INIT_TASK_ID,
                Rights::from_rights(&[Right::Derive, Right::GroupDestroy]),
                ObjectRef::Group(group_id),
            )
            .unwrap();
        state.create_task(3).unwrap();
        let other_member = state
            .mint_root_capability(INIT_TASK_ID, TASK_RIGHTS, ObjectRef::Task(3))
            .unwrap();
        assert_eq!(
            state.group_join(INIT_TASK_ID, destroy_only, other_member),
            Err(GroupOpError::Auth(AuthError::MissingRight))
        );
    }

    #[test]
    fn group_destroy_preflight_is_atomic_and_then_terminates_every_member() {
        let mut state = fresh_state();
        let group = state.group_create(INIT_TASK_ID).unwrap();
        for task in [2, 3] {
            state.create_task(task).unwrap();
            let member = state
                .mint_root_capability(INIT_TASK_ID, TASK_RIGHTS, ObjectRef::Task(task))
                .unwrap();
            state.group_join(INIT_TASK_ID, group, member).unwrap();
        }
        let group_id = group_target(&state, group);

        // 成员 Running：预检整体拒绝，不终止任何成员，组仍可操作。
        state.schedule_task(2).unwrap();
        let audit_before = state.audit.count;
        assert_eq!(
            state.group_destroy(INIT_TASK_ID, group, |_| None, 0),
            Err(GroupOpError::Preflight)
        );
        assert_eq!(state.audit.count, audit_before);
        assert_eq!(
            state.group_table().members(group_id),
            Some([
                Some(2),
                Some(3),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ])
        );
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Running));
        assert!(state.target_live(ObjectRef::Group(group_id)));

        // 回到 Ready 后成功：成员终止、组移除、旧能力不再命中。
        state.yield_task(2).unwrap();
        let destroyed = state
            .group_destroy(INIT_TASK_ID, group, |_| None, 0)
            .unwrap();
        assert_eq!(destroyed.iter().collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Dead));
        assert_eq!(state.tasks.status_of(3), Some(TaskStatus::Dead));
        assert_eq!(state.group_table().members(group_id), None);
        assert!(!state.target_live(ObjectRef::Group(group_id)));
        assert_eq!(
            state.group_destroy(INIT_TASK_ID, group, |_| None, 0),
            Err(GroupOpError::Auth(AuthError::TargetDead))
        );
    }

    #[test]
    fn group_destroy_leaves_outsiders_and_task_death_removes_membership() {
        let mut state = fresh_state();
        let group = state.group_create(INIT_TASK_ID).unwrap();
        state.create_task(2).unwrap();
        state.create_task(3).unwrap();
        let member = state
            .mint_root_capability(INIT_TASK_ID, TASK_RIGHTS, ObjectRef::Task(2))
            .unwrap();
        state.group_join(INIT_TASK_ID, group, member).unwrap();

        // Task 独立死亡后自动离开组；再次销毁只处理剩余成员。
        state.destroy_task(2).unwrap();
        assert_eq!(state.group_table().contains(2), None);
        let destroyed = state
            .group_destroy(INIT_TASK_ID, group, |_| None, 0)
            .unwrap();
        assert_eq!(destroyed.count, 0);
        assert_eq!(state.tasks.status_of(3), Some(TaskStatus::Ready));
    }

    /// DG-5-4b-1（host 证据）：管理器死亡后，组对象与成员不随之消失；持有独立
    /// `GroupDestroy` 副本的监督者仍能原子终止全部成员。创建者的旧根能力在其死亡后
    /// 不再授权。监督者启动接线本身不在本测试范围。
    #[test]
    fn a_supervisor_destroy_copy_still_destroys_the_group_after_the_creator_dies() {
        let mut state = fresh_state();
        state.create_task(2).unwrap(); // manager / group creator
        state.create_task(3).unwrap(); // supervisor
        state.create_task(4).unwrap(); // managed service
        let group = state.group_create(2).unwrap();
        let group_id = group_target(&state, group);
        let member = state
            .mint_root_capability(2, TASK_RIGHTS, ObjectRef::Task(4))
            .unwrap();
        state.group_join(2, group, member).unwrap();
        // 管理器把 Destroy 副本交给监督者：监督者的独立能力只含 GroupDestroy。
        let destroy_copy = state
            .mint_root_capability(
                3,
                Rights::from_rights(&[Right::Derive, Right::GroupDestroy]),
                ObjectRef::Group(group_id),
            )
            .unwrap();

        // 管理器死亡：旧根能力失效，但组、成员与监督者副本都仍在。
        state.destroy_task(2).unwrap();
        assert!(state.target_live(ObjectRef::Group(group_id)));
        assert_eq!(state.tasks.status_of(4), Some(TaskStatus::Ready));
        assert!(matches!(
            state.group_destroy(2, group, |_| None, 0),
            Err(GroupOpError::Auth(_))
        ));
        assert_eq!(
            state
                .group_table()
                .members(group_id)
                .unwrap()
                .iter()
                .flatten()
                .count(),
            1
        );

        // 监督者用副本销毁：成员终止、组移除、副本目标随之失活。
        let destroyed = state.group_destroy(3, destroy_copy, |_| None, 0).unwrap();
        assert_eq!(destroyed.iter().collect::<Vec<_>>(), vec![4]);
        assert_eq!(state.tasks.status_of(4), Some(TaskStatus::Dead));
        assert_eq!(state.group_table().members(group_id), None);
        assert!(!state.target_live(ObjectRef::Group(group_id)));
        assert!(matches!(
            state.group_destroy(3, destroy_copy, |_| None, 0),
            Err(GroupOpError::Auth(_))
        ));
    }
}

#[cfg(test)]
#[path = "handle_table_tests.rs"]
mod handle_table_tests;

#[cfg(test)]
mod quota_mapping_tests {
    use super::tests::{fresh_state, rights};
    use super::*;
    use crate::frames::{MAX_TABLE_FRAMES, MAX_TABLE_FRAMES_PER_SPACE, MAX_TABLE_ROOTS};

    /// Pins the production limits to the values recorded in the formal mapping.
    #[test]
    fn quota_limits_match_formal_mapping() {
        assert_eq!(MAX_TASKS_PER_SPACE, 8);
        assert_eq!(MAX_CAPABILITIES_PER_SPACE, 64);
        assert_eq!(MAX_MAPPED_PAGES_PER_SPACE, 1536);
        assert_eq!(MAX_SEGMENT_FRAMES_PER_SPACE, 1536);
        assert_eq!(MAX_QUEUED_MESSAGES_PER_SPACE, 16);
        assert_eq!(MAX_MESSAGES, 32);
        assert_eq!(MAX_TABLE_FRAMES_PER_SPACE, 128);
        assert_eq!(MAX_TABLE_FRAMES, 256);
        assert_eq!(MAX_TABLE_ROOTS, 64);
        assert_eq!(MAX_AUDIT_EVENTS, 16384);
        assert_eq!(AUDIT_KERNEL_RESERVE, 1024);
        assert_eq!(AUDIT_DOMAIN_LIMIT, 14336);
        // DG-3-4 / 7-C：CPU 时间配额周期/预算与 `Formal.CpuQuota` 的冻结常量。
        assert_eq!(crate::quota::CPU_PERIOD_NS, 100_000_000);
        assert_eq!(crate::quota::CPU_BUDGET_NS, 50_000_000);
    }

    /// P5：父项丢弃、子仍活时不密封；全退休后密封并可由归档重建原授权链。
    #[test]
    fn p5_seals_only_retired_chains_and_reconstructs_released_parent_chain() {
        let mut state = fresh_state();
        let a = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .unwrap();
        let b = state
            .derive_capability(INIT_TASK_ID, a, rights("Derive,SegMapR"))
            .unwrap();
        let c = state
            .derive_capability(INIT_TASK_ID, b, rights("Derive,SegMapR"))
            .unwrap();
        let history_before = state.capability_history_len();
        // 只丢弃父项 a / a,b，子 c 仍活：活链祖先必须保留，不能密封。
        state.drop_capability(INIT_TASK_ID, a).unwrap();
        let report = state.compact_retired_history().unwrap();
        assert_eq!(report.sealed, 0);
        assert_eq!(state.sealed_history_len(), 0);
        // 存活 c 的父链仍可重建。
        let trace = state.audit_trace(INIT_TASK_ID, c).unwrap();
        assert_eq!(trace.chain_len, 4);
        state.drop_capability(INIT_TASK_ID, b).unwrap();
        assert_eq!(state.compact_retired_history().unwrap().sealed, 0);
        state.drop_capability(INIT_TASK_ID, c).unwrap();
        // 全退休：三条全部密封；活动历史清空，累计长度不变，审计未被改写。
        let audit_before = state.audit_len();
        let report = state.compact_retired_history().unwrap();
        assert_eq!(report.sealed, 3);
        assert_eq!(report.remaining, 0);
        assert_eq!(state.sealed_history_len(), 3);
        assert_eq!(state.verify_sealed_history(), Ok(3));
        assert_eq!(state.capability_history_len(), history_before);
        assert_eq!(state.audit_len(), audit_before);
        // 由归档重建原授权链：a → b → c 及父指针。
        let ra = state.capability_history_record(a).unwrap();
        let rb = state.capability_history_record(b).unwrap();
        let rc = state.capability_history_record(c).unwrap();
        assert_eq!(ra.parent, Some(IMAGE_CAP_HANDLE));
        assert_eq!(rb.parent, Some(a));
        assert_eq!(rc.parent, Some(b));
        let summary = state.archived_audit_summary(c).unwrap().unwrap();
        assert_eq!(summary.chain_len, 4);
        assert_eq!(summary.derived, 3);
        // 显式查询：命中为 Ok(Some)，不存在为 Ok(None)，不与归档损坏混淆。
        assert!(matches!(
            state.history_record_checked(c),
            Ok(Some(record)) if record.handle == c
        ));
        let unknown = Handle::new(1, 99).unwrap();
        assert_eq!(state.history_record_checked(unknown), Ok(None));
        assert_eq!(state.archived_audit_summary(unknown), Ok(None));
        // 已退休句柄的 audit_trace 仍以 InvalidCap 拒绝（不因归档开放）。
        assert_eq!(
            state.audit_trace(INIT_TASK_ID, c),
            Err(AuditError::InvalidCap)
        );
        // 释放的活动历史名额可重新准入。
        let fresh = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        assert_eq!(state.cap_history_count, 1);
        state.drop_capability(INIT_TASK_ID, fresh).unwrap();
    }

    /// P5：槽位复用/旧句柄只命中自己的完整 Handle 记录，不复活不串位。
    #[test]
    fn p5_slot_reuse_and_old_handles_do_not_resurrect_or_alias_sealed_records() {
        let mut state = fresh_state();
        let first = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        state.drop_capability(INIT_TASK_ID, first).unwrap();
        let second = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        state.drop_capability(INIT_TASK_ID, second).unwrap();
        if first.index() == second.index() {
            assert_ne!(first.generation(), second.generation());
        }
        let report = state.compact_retired_history().unwrap();
        assert_eq!(report.sealed, 2);
        let r1 = state.capability_history_record(first).unwrap();
        let r2 = state.capability_history_record(second).unwrap();
        assert_eq!(r1.handle, first);
        assert_eq!(r2.handle, second);
        assert_ne!(r1, r2);
        // 旧句柄查询始终命中自身；未注册的更高 generation 不命中。
        let stale = Handle::new(first.index(), first.generation() + 100).unwrap();
        assert!(state.capability_history_record(stale).is_none());
    }

    /// P5：模拟反复 Store 重建，多轮累计超过 1280 仍可准入且可查。
    #[test]
    fn p5_repeated_store_rebuild_cycles_exceed_active_history_capacity() {
        let mut state = fresh_state();
        let mut samples = [Handle::ZERO; 4];
        for (cycle, sample) in samples.iter_mut().enumerate() {
            for _ in 0..400 {
                let cap = state
                    .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
                    .expect("cycle stays within activity budget after sealing");
                if sample.is_zero() {
                    *sample = cap;
                }
                state.drop_capability(INIT_TASK_ID, cap).unwrap();
            }
            let report = state.compact_retired_history().unwrap();
            assert_eq!(report.sealed, 400, "cycle {cycle}");
            assert_eq!(state.cap_history_count, 0);
        }
        assert_eq!(state.sealed_history_len(), 1600);
        assert_eq!(state.verify_sealed_history(), Ok(1600));
        assert!(state.capability_history_len() >= 1600);
        for sample in samples {
            assert!(state.capability_history_record(sample).is_some());
        }
        // 若不做压缩，累计 1600 条早已超过 1280；此处证明压缩后仍能继续准入。
        let again = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        state.drop_capability(INIT_TASK_ID, again).unwrap();
    }

    /// P5：归档满时不压缩、不删除活动记录，1280 拒绝顺序与状态逐字段不变。
    #[test]
    fn p5_archive_full_fallback_preserves_active_history_and_rejection_order() {
        let mut state = fresh_state();
        for _ in 0..(MAX_SEALED_HISTORY / 640) {
            for _ in 0..640 {
                let cap = state
                    .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
                    .unwrap();
                state.drop_capability(INIT_TASK_ID, cap).unwrap();
            }
            let report = state.compact_retired_history().unwrap();
            assert_eq!(report.sealed, 640);
        }
        assert_eq!(state.sealed_history_len(), MAX_SEALED_HISTORY);
        assert_eq!(state.verify_sealed_history(), Ok(MAX_SEALED_HISTORY));
        // 额外一条退休记录无法密封：Err(ArchiveFull) 且不删除活动记录。
        let extra = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        state.drop_capability(INIT_TASK_ID, extra).unwrap();
        let active_before = state.cap_history_count;
        assert_eq!(
            state.compact_retired_history(),
            Err(HistoryArchiveError::ArchiveFull)
        );
        assert_eq!(state.cap_history_count, active_before);
        assert_eq!(state.sealed_history_len(), MAX_SEALED_HISTORY);
        assert!(state.capability_history_record(extra).is_some());
        // 归档满 + 不可密封活链：活链祖先继续占活动历史且压缩维持 ArchiveFull；
        // 活链仍可查询（上界 = 归档 2560 + 活动 1280，活链祖先不可密封会压缩可用余量）。
        let mut parent = IMAGE_CAP_HANDLE;
        for _ in 0..16 {
            let child = state
                .derive_capability(INIT_TASK_ID, parent, rights("Derive,SegMapR"))
                .unwrap();
            if parent != IMAGE_CAP_HANDLE {
                state.drop_capability(INIT_TASK_ID, parent).unwrap();
            }
            parent = child;
        }
        let active_with_chain = state.cap_history_count;
        assert_eq!(
            state.compact_retired_history(),
            Err(HistoryArchiveError::ArchiveFull)
        );
        assert_eq!(state.cap_history_count, active_with_chain);
        let chain_trace = state.audit_trace(INIT_TASK_ID, parent).unwrap();
        assert_eq!(chain_trace.chain_len, 17);
        state.drop_capability(INIT_TASK_ID, parent).unwrap();
        // 填满活动历史到 1280 后，原预检以 CapacityExceeded 拒绝且状态不变。
        while state.cap_history_count < MAX_CAPABILITY_HISTORY {
            let cap = state
                .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
                .unwrap();
            state.drop_capability(INIT_TASK_ID, cap).unwrap();
        }
        let before = state;
        assert_eq!(
            state.derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR")),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
    }

    /// P5：归档记录篡改与截断被检测，归档查询拒绝服务且压缩不改活动历史。
    #[test]
    fn p5_archive_tamper_and_truncation_are_detected_and_refused() {
        let mut state = fresh_state();
        let cap = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        state.drop_capability(INIT_TASK_ID, cap).unwrap();
        assert_eq!(state.compact_retired_history().unwrap().sealed, 1);
        let original = super::SEALED_HISTORY_ARENA
            .get(state.sealed_history, 0)
            .unwrap();
        // 篡改记录字段：校验失败，归档查询拒绝服务。
        let mut tampered = original;
        tampered.record.cap_id = tampered.record.cap_id.wrapping_add(1);
        super::SEALED_HISTORY_ARENA.set(state.sealed_history, 0, Some(tampered));
        assert_eq!(
            state.verify_sealed_history(),
            Err(HistoryArchiveError::Tampered)
        );
        // 显式查询必须区分篡改与不存在：Err(Tampered)，不是 Ok(None)。
        assert_eq!(
            state.history_record_checked(cap),
            Err(HistoryArchiveError::Tampered)
        );
        assert_eq!(
            state.archived_audit_summary(cap),
            Err(HistoryArchiveError::Tampered)
        );
        assert!(state.capability_history_record(cap).is_none());
        let active_before = state.cap_history_count;
        assert_eq!(
            state.compact_retired_history(),
            Err(HistoryArchiveError::Tampered)
        );
        assert_eq!(state.cap_history_count, active_before);
        // 截断：槽缺失。
        super::SEALED_HISTORY_ARENA.set(state.sealed_history, 0, None);
        assert_eq!(
            state.verify_sealed_history(),
            Err(HistoryArchiveError::Truncated)
        );
        assert_eq!(
            state.history_record_checked(cap),
            Err(HistoryArchiveError::Truncated)
        );
        assert!(state.capability_history_record(cap).is_none());
        // 仅篡改链摘要。
        let mut bad_digest = original;
        bad_digest.chain_digest ^= 1;
        super::SEALED_HISTORY_ARENA.set(state.sealed_history, 0, Some(bad_digest));
        assert_eq!(
            state.verify_sealed_history(),
            Err(HistoryArchiveError::Tampered)
        );
        // 恢复原记录后校验与查询恢复（显式 Ok(Some)）。
        super::SEALED_HISTORY_ARENA.set(state.sealed_history, 0, Some(original));
        assert_eq!(state.verify_sealed_history(), Ok(1));
        assert_eq!(
            state.history_record_checked(cap),
            Ok(Some(state.capability_history_record(cap).unwrap()))
        );
        assert_eq!(state.capability_history_record(cap).unwrap().handle, cap);
        // 归档损坏时新的压缩仍拒绝且不删除活动历史。
        let next = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        super::SEALED_HISTORY_ARENA.set(state.sealed_history, 0, Some(tampered));
        let before = state;
        assert_eq!(
            state.compact_retired_history(),
            Err(HistoryArchiveError::Tampered)
        );
        assert_eq!(state, before);
        state.drop_capability(INIT_TASK_ID, next).unwrap();
    }

    /// P5：归档/压缩不改变审计事件与预留语义；拒绝后审计预留仍归位。
    #[test]
    fn p5_archive_keeps_audit_reservation_and_rejection_semantics() {
        let mut state = fresh_state();
        let audit_before = state.audit_len();
        let reserved_before = state.audit.reserved;
        let cap = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR"))
            .unwrap();
        state.drop_capability(INIT_TASK_ID, cap).unwrap();
        // reserve 存在时压缩不改预留，且 release 仍成功。
        assert!(state.audit.reserve(3));
        assert_eq!(state.audit.reserved, reserved_before + 3);
        assert_eq!(state.compact_retired_history().unwrap().sealed, 1);
        // 压缩不追加也不删除任何审计事件，不改变预留计数。
        assert_eq!(state.audit.len(), audit_before + 2);
        assert_eq!(state.audit.reserved, reserved_before + 3);
        state.audit.release_reservation(3);
        assert_eq!(state.audit.reserved, reserved_before);
        // 压缩后再次 reserve/release 仍按原语义工作。
        assert!(state.audit.reserve(2));
        assert_eq!(state.audit.reserved, reserved_before + 2);
        state.audit.release_reservation(2);
        assert_eq!(state.audit.reserved, reserved_before);
    }

    /// P5：活动历史满 + 审计域满同时成立时的拒绝顺序与状态不变。
    #[test]
    fn p5_history_full_and_audit_domain_full_rejection_order_is_stable() {
        let mut state = fresh_state();
        let domain = state.audit_domain();
        let index = state.audit.domain_index(domain);
        super::AUDIT_DOMAIN_ARENA.with_mut(|arena| {
            arena[index] = super::AUDIT_DOMAIN_LIMIT as u16;
        });
        state.cap_history_count = MAX_CAPABILITY_HISTORY;
        // 原顺序：derive 先做 audit_can_append（审计域满 → AuditFull），
        // 再 can_record_capability（历史满 → CapacityExceeded）。
        let before = state;
        assert_eq!(
            state.derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR")),
            Err(DeriveError::AuditFull)
        );
        assert_eq!(state, before);
        // 审计有余量但历史满：CapacityExceeded，状态仍逐字段不变。
        super::AUDIT_DOMAIN_ARENA.with_mut(|arena| {
            arena[index] = 0;
        });
        let before = state;
        assert_eq!(
            state.derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("SegMapR")),
            Err(DeriveError::CapacityExceeded)
        );
        assert_eq!(state, before);
        // 历史满时压缩（无可密封）不改变状态与拒绝顺序。
        assert_eq!(
            state.compact_retired_history(),
            Ok(HistoryCompaction {
                sealed: 0,
                remaining: MAX_CAPABILITY_HISTORY
            })
        );
        assert_eq!(state, before);
    }

    /// P5：活动链 audit_trace 与归档摘要实现互相对拍；活链祖先受保护。
    #[test]
    fn p5_live_and_archived_audit_summary_match_and_live_chain_is_protected() {
        let mut state = fresh_state();
        let a = state
            .derive_capability(INIT_TASK_ID, IMAGE_CAP_HANDLE, rights("Derive,SegMapR"))
            .unwrap();
        let b = state
            .derive_capability(INIT_TASK_ID, a, rights("Derive,SegMapR"))
            .unwrap();
        let c = state
            .derive_capability(INIT_TASK_ID, b, rights("Derive,SegMapR"))
            .unwrap();
        let live = state.audit_trace(INIT_TASK_ID, c).unwrap();
        let live_summary = state.archived_audit_summary(c).unwrap().unwrap();
        assert_eq!(live_summary.chain_len, live.chain_len);
        assert_eq!(
            (
                live_summary.minted,
                live_summary.derived,
                live_summary.moves,
                live_summary.created,
                live_summary.destroyed,
            ),
            (
                live.minted,
                live.derived,
                live.moves,
                live.created,
                live.destroyed
            )
        );
        assert_eq!(live_summary.target_live, live.target_live);
        // 活链祖先全部受保护：压缩 0 条。
        assert_eq!(state.compact_retired_history().unwrap().sealed, 0);
        state.drop_capability(INIT_TASK_ID, a).unwrap();
        state.drop_capability(INIT_TASK_ID, b).unwrap();
        state.drop_capability(INIT_TASK_ID, c).unwrap();
        assert_eq!(state.compact_retired_history().unwrap().sealed, 3);
        let archived = state.archived_audit_summary(c).unwrap().unwrap();
        assert_eq!(archived.chain_len, live.chain_len);
        assert_eq!(archived.derived, live.derived);
        assert_eq!(archived.moves, live.moves + 1);
        // 长活链（48 层）同样保护全部祖先并可审计，归档摘要一致。
        let mut parent = IMAGE_CAP_HANDLE;
        let depth = 48u32;
        for _ in 0..depth {
            let child = state
                .derive_capability(INIT_TASK_ID, parent, rights("Derive,SegMapR"))
                .unwrap();
            if parent != IMAGE_CAP_HANDLE {
                state.drop_capability(INIT_TASK_ID, parent).unwrap();
            }
            parent = child;
        }
        assert_eq!(state.compact_retired_history().unwrap().sealed, 0);
        let trace = state.audit_trace(INIT_TASK_ID, parent).unwrap();
        assert_eq!(trace.chain_len, depth as usize + 1);
        assert_eq!(trace.derived, depth);
        let long_summary = state.archived_audit_summary(parent).unwrap().unwrap();
        assert_eq!(long_summary.chain_len, trace.chain_len);
        assert_eq!(long_summary.derived, trace.derived);
    }

    // ---- P3（7.1-R）：Segment 分页对象池 + SlotMask 掩码 + 128 槽 ----

    fn p3_segment(id: u32) -> SegmentObject {
        SegmentObject {
            id,
            generation: INITIAL_CAP_GENERATION,
            creator: INIT_TASK_ID,
            owner_space: INIT_TASK_ID,
            pool: crate::frames::Pool::Cpu,
            frames: SegmentFrames::Vector {
                frames: [0; MAX_SEGMENT_FRAMES],
                count: 0,
            },
            allowed_access: rights("SegMapR"),
            active: true,
        }
    }

    #[test]
    fn p3_segment_pool_grows_by_page_and_reclaims_empty_page() {
        let mut state = fresh_state();
        // 初始 image 段占 1 槽（page 0 live=1, pages_in_use=1）。
        assert_eq!(state.segment_pool_stats(), (1, 1, 0));
        for slot in 1..=15 {
            assert!(
                state.set_segment_at(slot, Some(p3_segment(USER_SEGMENT_ID_FIRST + slot as u32)))
            );
        }
        // 槽 1..15 填满 page 0 余下 15 格，仍在 1 页。
        assert_eq!(state.segment_pool_stats().1, 1);
        assert!(state.set_segment_at(16, Some(p3_segment(USER_SEGMENT_ID_FIRST + 16))));
        // 跨页增长：槽 16 启用 page 1。
        assert_eq!(state.segment_pool_stats(), (17, 2, 0));
        state.segment_count = 17;
        for slot in 1..=16 {
            assert!(state.set_segment_at(slot, None));
        }
        // page 1 的最后一个对象释放后归还（page 0 仍被 image 段占用）。
        assert_eq!(state.segment_pool_stats(), (1, 1, 0));
        assert!(state.segment_at(16).is_none());
        // 回收再增长：先填回 page 0 空格；填满后才重新启用 page 1。
        assert!(state.set_segment_at(16, Some(p3_segment(USER_SEGMENT_ID_FIRST + 17))));
        assert_eq!(state.segment_pool_stats(), (2, 1, 0));
        assert_eq!(
            super::SEGMENT_POOL.slot_generation(&state.segments, 16),
            Some(2)
        );
        for slot in 1..=15 {
            assert!(state.set_segment_at(
                slot,
                Some(p3_segment(USER_SEGMENT_ID_FIRST + 20 + slot as u32))
            ));
        }
        assert_eq!(state.segment_pool_stats(), (17, 2, 0));
        state.segment_count = 18;
        assert!(state.set_segment_at(17, Some(p3_segment(USER_SEGMENT_ID_FIRST + 40))));
        assert_eq!(state.segment_pool_stats(), (18, 2, 0));
    }

    #[test]
    fn p3_released_segment_slot_never_revives_identity_and_ids_stay_monotonic() {
        let mut state = fresh_state();
        let id = USER_SEGMENT_ID_FIRST;
        assert!(state.set_segment_at(1, Some(p3_segment(id))));
        state.segment_count = 2;
        // 水位记住最大 id：接下来分配 id+1。
        assert_eq!(state.alloc_segment_slot(), Some(id + 1));
        // 释放槽 1：对象存储消失，身份表 Free；旧 id 不命中、水位不回退。
        assert!(state.set_segment_at(1, None));
        assert!(state.segment_at(1).is_none());
        assert!(state.segment_index(id).is_none());
        assert_eq!(state.alloc_segment_slot(), Some(id + 1));
        // 复用槽 1 装新 id：代次递增，旧 id 仍不命中。
        assert_eq!(state.reusable_segment_index(), Some(1));
        assert!(state.set_segment_at(1, Some(p3_segment(id + 1))));
        assert_eq!(
            super::SEGMENT_POOL.slot_generation(&state.segments, 1),
            Some(2)
        );
        assert!(state.segment_index(id).is_none());
        assert_eq!(state.segment_index(id + 1), Some(1));
        assert_eq!(state.alloc_segment_slot(), Some(id + 2));
    }

    #[test]
    fn p3_slot_reuse_clears_cross_word_exec_masks_and_keeps_subset_invariant() {
        let mut state = fresh_state();
        for slot in [63usize, 64, 65] {
            state.segment_count = state.segment_count.max(slot + 1);
            assert!(
                state.set_segment_at(slot, Some(p3_segment(USER_SEGMENT_ID_FIRST + slot as u32)))
            );
            state.private_exec_segments.set(slot);
            state.exec_staged.set(slot);
            assert!(state.exec_slot_masks_consistent());
            // 槽复用/释放路径统一清两种掩码（跨字位）。
            state.clear_segment_slot_marks(slot);
            assert!(!state.private_exec_segments.contains(slot));
            assert!(!state.exec_staged.contains(slot));
            assert!(state.exec_slot_masks_consistent());
        }
        // 包含关系反例：staged 不能单独存在。
        state.exec_staged.set(64);
        assert!(!state.exec_slot_masks_consistent());
    }

    #[test]
    fn p3_segment_table_scales_to_128_slots_and_reports_pool_exhaustion() {
        let mut state = fresh_state();
        assert_eq!(MAX_SEGMENT_OBJECTS, 128);
        // 0 号 image 段已占；其余 127 槽填满（每段 0 帧，仅对象槽）。
        for slot in 1..MAX_SEGMENT_OBJECTS {
            assert!(
                state.set_segment_at(slot, Some(p3_segment(USER_SEGMENT_ID_FIRST + slot as u32)))
            );
        }
        state.segment_count = MAX_SEGMENT_OBJECTS;
        assert_eq!(state.segment_pool_stats().0, MAX_SEGMENT_OBJECTS);
        // 全部 8 页在用；无额外槽 → 容量拒绝且不可激活。
        assert_eq!(state.segment_pool_stats().1, super::SEGMENT_PAGES);
        assert_eq!(state.reusable_segment_index(), None);
        assert_eq!(state.alloc_segment_slot(), None);
        assert!(!state.segment_slot_writable(64));
        assert!(!state.set_segment_at(MAX_SEGMENT_OBJECTS, None));
        // 释放一个槽后可按原槽复用（代次递增），再填回。
        assert!(state.set_segment_at(64, None));
        assert_eq!(state.reusable_segment_index(), Some(64));
        assert_eq!(
            state.alloc_segment_slot(),
            Some(USER_SEGMENT_ID_FIRST + MAX_SEGMENT_OBJECTS as u32)
        );
        assert!(state.set_segment_at(64, Some(p3_segment(USER_SEGMENT_ID_FIRST + 300))));
        assert_eq!(
            super::SEGMENT_POOL.slot_generation(&state.segments, 64),
            Some(2)
        );
        // 释放一页全部 16 槽后页归还；重新增长复用该页。
        let page_start = 64 / super::SEGMENT_SLOTS_PER_PAGE * super::SEGMENT_SLOTS_PER_PAGE;
        for slot in page_start..page_start + super::SEGMENT_SLOTS_PER_PAGE {
            assert!(state.set_segment_at(slot, None));
        }
        assert_eq!(state.segment_pool_stats().1, super::SEGMENT_PAGES - 1);
    }
}
