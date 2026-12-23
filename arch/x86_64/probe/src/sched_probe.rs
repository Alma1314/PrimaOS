//! P5-3b-3：每 CPU 可运行队列、创建时放置与唯一运行者的受控双核探针。
//!
//! 本模块只编入 `sched-percpu-probe`（隐含 `smp-ap`/`gs3-probe`/`entry-percpu-probe`），
//! 普通镜像不含它。BSP 与一个 AP 各发布一个**真实 Task**（task 1/2，来自真实
//! `BootstrapState`），进入每 CPU 调度循环：用户机器码先在内核屏障等待双方到齐，
//! 再由 CPU1 的真实 `SYS_RECV` 阻塞、CPU0 的真实 `SYS_SEND` 跨核唤醒；随后双方执行
//! 真实 `SYS_FORK`（子任务按父 CPU 入队），最后在用户态写只读页触发 #PF，处理程序在
//! 同一 CPU 嵌套触发一次 CPL0 #PF 后再换映射成功重试。所有用户现场由每 CPU 入口槽保存。
//!
//! P5-3b-4 追加：`SYS_TASK_START` 的 held-launch 创建时放置、prepared fork
//! （`SYS_FORK_TRANSACTION`）与 `SYS_THREAD_CREATE` 的随父/随调用者发布，以及双核同时
//! `SYS_EXEC_REPLACE` 换根后 4 轮跨核阻塞/唤醒（丢唤醒矩阵）。
//!
//! P5-3b-5 追加：反向 4 轮丢唤醒；Gate spawn/fork 的创建时放置（仅 host 单测）。
//! P5-3b-6 追加：pre-exec fork 子进程并发 exec 第二映像，父进程 exec 后核对换根、
//! 停放与 owner，再做 fork/exec 后的双向唤醒。
//!
//! **边界**：仅 2 个 CPU 承载负载（`-smp 4` 的其余 AP 在线但停放）；本命令使用 MTTCG
//! （每 vCPU 一个宿主线程）观察真实并行，单线程 TCG 会在自旋 vCPU 上饿死同一工作负载。
//! 仍无 IPI：跨核唤醒只按 owner 入队，由目标 CPU 自己的空闲循环轮询（P5-4 引入 IPI 前
//! 的探针取舍）。Gate 端到端双核行为与用户态服务管理器仍未接线。

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use prima_x86_64_ostd::entry::{self, AbiFrame, SretFrame};

use prima_x86_64_kernel::bootstrap;
use prima_x86_64_kernel::frames;
use prima_x86_64_kernel::gdt::{USER_CS, USER_DS};
use prima_x86_64_kernel::handle::Handle;
use prima_x86_64_kernel::mem::{FRAME_SIZE, phys_to_virt};
use prima_x86_64_kernel::rights::{Right, Rights};
use prima_x86_64_kernel::sched;
use prima_x86_64_kernel::vspace;

const MAX_CPUS: usize = prima_x86_64_kernel::cpu::local::MAX_CPUS;
const MAX_TASKS: usize = sched::MAX_TASKS;

/// 探针用户区（PML4 槽 24；每任务根各自映射，同 VA 不同物理帧）。
const U_SLOT: usize = 24;
const U_CODE_VA: u64 = (U_SLOT as u64) << 39;
const U_STACK_VA: u64 = U_CODE_VA + FRAME_SIZE;
const U_DATA_VA: u64 = U_CODE_VA + 2 * FRAME_SIZE;
const U_RO_VA: u64 = U_CODE_VA + 3 * FRAME_SIZE;
/// 嵌套 CPL0 故障地址（PML4 槽 25，未映射）。
const NESTED_VA: u64 = (25u64) << 39;
/// held-launch 任务自己的代码/栈 VA（PML4 槽 26；父根该槽为空，避免与探针页重叠）。
const HELD_CODE_VA: u64 = (26u64) << 39;
const HELD_STACK_VA: u64 = HELD_CODE_VA + FRAME_SIZE;

/// 探针 syscall 魔数（真实调用号之外；处理程序只识别这些，其余转交真实分派）。
const MAGIC_BARRIER: u64 = 0x5C0D_0100;
const MAGIC_WAIT_BLOCKED: u64 = 0x5C0D_0200;
const MAGIC_WAKE_SEEN: u64 = 0x5C0D_0300;
const MAGIC_CHILD_RUN: u64 = 0x5C0D_0400;
const MAGIC_CHILD_DONE: u64 = 0x5C0D_0500;
const MAGIC_FORK_DONE: u64 = 0x5C0D_0600;
const MAGIC_NESTED_DONE: u64 = 0x5C0D_0700;
const MAGIC_CPU_DONE: u64 = 0x5C0D_0800;
const MAGIC_HELD_RUN: u64 = 0x5C0D_1100;
const MAGIC_HELD_WAIT: u64 = 0x5C0D_1200;
const MAGIC_PREP_CHILD_RUN: u64 = 0x5C0D_1300;
const MAGIC_PREP_CHILD_DONE: u64 = 0x5C0D_1400;
const MAGIC_PREP_DONE: u64 = 0x5C0D_1500;
const MAGIC_THREAD_RUN: u64 = 0x5C0D_1600;
const MAGIC_THREAD_DONE: u64 = 0x5C0D_1700;
const MAGIC_EXEC_BARRIER: u64 = 0x5C0D_1800;
const MAGIC_EXEC_RUN: u64 = 0x5C0D_1900;
const MAGIC_EXEC_FAIL: u64 = 0x5C0D_1A00;
const MAGIC_LOST_ACK: u64 = 0x5C0D_1B00;
const MAGIC_LOST_WAIT: u64 = 0x5C0D_1C00;
const MAGIC_LOST_DONE: u64 = 0x5C0D_1D00;
const MAGIC_REV_GATE: u64 = 0x5C0D_1E00;
const MAGIC_REV_ACK: u64 = 0x5C0D_1F00;
const MAGIC_REV_WAIT: u64 = 0x5C0D_2000;
const MAGIC_REV_DONE: u64 = 0x5C0D_2100;
const MAGIC_FORK_EXEC_CHILD_RUN: u64 = 0x5C0D_2300;
const MAGIC_FORK_EXEC_DONE: u64 = 0x5C0D_2400;
const MAGIC_FE_FAIL: u64 = 0x5C0D_2500;
const MAGIC_POST_ACK: u64 = 0x5C0D_2600;
const MAGIC_POST_WAIT: u64 = 0x5C0D_2700;
const MAGIC_POST_DONE: u64 = 0x5C0D_2800;
// STAB-2：exec 后再次 fork 的父子返回见证。
const MAGIC_EF_PARENT: u64 = 0x5C0D_2900;
const MAGIC_EF_CHILD: u64 = 0x5C0D_2A00;
/// 父进程轮询：本 CPU 的 fork 子进程是否已从换根后的映像返回。
const MAGIC_EF_WAIT: u64 = 0x5C0D_2B00;
/// STAB-1j：跨 CPU 进程组成员退出的见证调用。
const MAGIC_STOP_RUN: u64 = 0x5C0D_2C00;
const MAGIC_EXIT_FAIL: u64 = 0x5C0D_2D00;
/// STAB-1k：内核长路径成员 + 屏障超时的负例。
const MAGIC_HOLD_KERNEL: u64 = 0x5C0D_2E00;
const MAGIC_HOLD_BACK: u64 = 0x5C0D_2F00;
const MAGIC_EXIT_AGAIN: u64 = 0x5C0D_3000;
const MAGIC_ERR_FAIL: u64 = 0x5C0D_3100;
/// STAB-1o：阻塞在内核等待的成员在组退出时被拆除，且不得恢复执行。
const MAGIC_BLOCK_BACK: u64 = 0x5C0D_3200;
const MAGIC_BLK_FAIL: u64 = 0x5C0D_3300;

/// 组退出的代码/两栈（独立 root 的 PML4 槽 24；同页内 victim 在 0、exiter 在 0x60）。
const STOP_CODE_VA: u64 = 24u64 << 39;
const STOP_STACK0_VA: u64 = STOP_CODE_VA + FRAME_SIZE;
const STOP_STACK1_VA: u64 = STOP_CODE_VA + 2 * FRAME_SIZE;
const STOP_EXITER_OFF: u64 = 0x60;
/// 组退出场景的总超时（TSC 周期）。
const EXIT_LIMIT: u64 = 2_000_000_000;
/// STAB-1k：内核长路径成员等待释放的上限（须覆盖一次完整的屏障超时）。
const HOLD_LIMIT: u64 = 20_000_000_000;

/// 换根后跨核阻塞/唤醒矩阵的轮数。
const LOST_ROUNDS: u64 = 4;

/// 探针数据页内的布局（避开 `SYS_RECV` 输出指针与 ELF 映像）。
const RECV_OUT_OFF: u64 = 0x100;
// `SYS_RECV` 的输出区从 0x100 起最多写 40 字节，元数据与 ELF 映像必须避开。
const HELD_CAP_OFF: u64 = 0x7e0;
const IMAGE_LEN_OFF: u64 = 0x7f0;
const ELF_IMAGE_OFF: u64 = 0x800;
/// exec 后新映像的装载 VA 与入口（PML4 槽 1；槽 0 被内核低半区映像占用）。
const EXEC_IMAGE_VA: u64 = 1u64 << 39;
/// 子进程 exec 的第二映像根槽（与父映像槽 1 区分，便于核对旧映射消失）。
///
/// 选用任务根已清零的 `U_SLOT`：bootloader 低半区其余槽可能含 supervisor 项，
/// exec 会拒绝在已存在的 supervisor PML4 项上建立用户映像。
const EXEC_CHILD_VA: u64 = 24u64 << 39;
/// 子进程 ELF 在 fork 前数据页中的偏移（父 ELF 从 0x800 起，约 1 KiB）。
const CHILD_ELF_DATA_OFF: u32 = 0xC00;

/// 跨核 SEND/RECV 的载荷；双方都核对。
const PAYLOAD: u64 = 0x5C0D_9001;

/// 超时（TSC 周期）。
const BARRIER_LIMIT: u64 = 1_000_000_000;
const BLOCKED_LIMIT: u64 = 2_000_000_000;
const WATCHDOG_LIMIT: u64 = 2_000_000_000;

/// Only CPU0 and CPU1 enter the scheduling loop, even on a four-way guest.
pub(crate) const PARTICIPANTS: usize = 2;
static ACTIVE: AtomicU32 = AtomicU32::new(1);
static APS: AtomicU32 = AtomicU32::new(0);
static GO: AtomicBool = AtomicBool::new(false);
static PHYS: AtomicU64 = AtomicU64::new(0);
static START: AtomicU64 = AtomicU64::new(0);
static SETUP_STEP: AtomicU32 = AtomicU32::new(0);

static ARRIVED: AtomicU32 = AtomicU32::new(0);
static BARRIER_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static WAKE_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static FORK_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static CHILD_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static NESTED_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static PREP_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static THREAD_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static EXEC_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static LOST_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static LOST_ACK: [AtomicU32; LOST_ROUNDS as usize] =
    [const { AtomicU32::new(0) }; LOST_ROUNDS as usize];
static REV_ACK: [AtomicU32; LOST_ROUNDS as usize] =
    [const { AtomicU32::new(0) }; LOST_ROUNDS as usize];
static REV_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static REV_FAIL: AtomicBool = AtomicBool::new(false);
static FORK_EXEC_RAN: [AtomicU32; MAX_TASKS] = [const { AtomicU32::new(0) }; MAX_TASKS];
static FORK_EXEC_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static FE_CODE: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// fork/exec 后双向矩阵的 2 轮确认（0 = CPU0→CPU1，1 = CPU1→CPU0）。
static POST_ACK: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static POST_OK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static POST_FAIL: AtomicBool = AtomicBool::new(false);
static EXEC_ARRIVED: AtomicU32 = AtomicU32::new(0);
static LAUNCH_OK: AtomicU32 = AtomicU32::new(0);
static HELD_RAN: AtomicBool = AtomicBool::new(false);
static HELD_TASK: AtomicU32 = AtomicU32::new(0);
static HELD_OWNER: AtomicU32 = AtomicU32::new(u32::MAX);
static THREAD_RAN: [AtomicU32; MAX_TASKS] = [const { AtomicU32::new(0) }; MAX_TASKS];
static PREP_CHILD_RAN: [AtomicU32; MAX_TASKS] = [const { AtomicU32::new(0) }; MAX_TASKS];
static PRE_EXEC_ROOT: [AtomicU64; MAX_TASKS] = [const { AtomicU64::new(0) }; MAX_TASKS];
static DATA_FRAME: [AtomicU64; MAX_TASKS] = [const { AtomicU64::new(0) }; MAX_TASKS];
static DONE: AtomicU32 = AtomicU32::new(0);
static PARK_FAILED: AtomicU32 = AtomicU32::new(0);
static TIMED_OUT: AtomicBool = AtomicBool::new(false);
/// 诊断：每 CPU 空闲循环阶段（1 = ap_enter，2 = 见 GO，3 = 见候选，4 = 取出，5 = 调度成功）。
static STAGE: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static STAGE_TASK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static SCHED_ERR: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static EXC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static EXC_RIP: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static AP_ENTRIES: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static AP_LAST_INDEX: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static SPIN: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static FORK_RAW: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static RESUMES: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// STAB-2：exec 后再次 fork 的父/子返回计数（每 CPU 各一次）。
static EF_PARENT: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static EF_CHILD: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// STAB-1j：跨 CPU 进程组退出。leader（victim）在 CPU1、非 leader 成员（exiter）在
/// CPU0 调用 `SYS_PROCESS_EXIT`，`finish_process` 的停核屏障必须把 CPU1 的成员停住。
static EXIT_STARTED: AtomicBool = AtomicBool::new(false);
static EXIT_DONE: AtomicBool = AtomicBool::new(false);
static EXIT_FAIL: AtomicU32 = AtomicU32::new(0);
static EXIT_CODE: AtomicU32 = AtomicU32::new(0);
static EXIT_START: AtomicU64 = AtomicU64::new(0);
static EXIT_LEADER: AtomicU32 = AtomicU32::new(0);
static EXIT_EXITER: AtomicU32 = AtomicU32::new(0);
static EXIT_VICTIM_CPU: AtomicU32 = AtomicU32::new(u32::MAX);
/// STAB-1k：成员在内核长路径时屏障超时——`SYS_PROCESS_EXIT` 返回 EAGAIN 且撤回
/// 停核请求；成员回到 CPL3 后重试才拆除。
static ERR_STARTED: AtomicBool = AtomicBool::new(false);
static ERR_DONE: AtomicBool = AtomicBool::new(false);
static ERR_FAIL: AtomicU32 = AtomicU32::new(0);
static ERR_CODE: AtomicU32 = AtomicU32::new(0);
static ERR_START: AtomicU64 = AtomicU64::new(0);
static ERR_LEADER: AtomicU32 = AtomicU32::new(0);
static ERR_EXITER: AtomicU32 = AtomicU32::new(0);
static ERR_VICTIM_CPU: AtomicU32 = AtomicU32::new(u32::MAX);
static VICTIM_IN_HOLD: AtomicU32 = AtomicU32::new(0);
static VICTIM_BACK: AtomicU32 = AtomicU32::new(0);
static RELEASE_HOLD: AtomicU32 = AtomicU32::new(0);
static EAGAIN_SEEN: AtomicU32 = AtomicU32::new(0);
static EAGAIN_CODE: AtomicU32 = AtomicU32::new(0);
/// 每阶段结束时该 CPU 的成员停核计数快照（见证用）。
static EXIT_STOPS: AtomicU32 = AtomicU32::new(0);
static ERR_STOPS: AtomicU32 = AtomicU32::new(0);
/// 每阶段收敛时 CPU1 已无该阶段成员运行（后续阶段会复用 CPU1，必须快照）。
static EXIT_IDLE: AtomicU32 = AtomicU32::new(0);
static ERR_IDLE: AtomicU32 = AtomicU32::new(0);
/// STAB-1n：终止位门控——发布/唤醒拒绝，且放行前目标绝不执行。
static TERM_STARTED: AtomicBool = AtomicBool::new(false);
static TERM_DONE: AtomicBool = AtomicBool::new(false);
static TERM_FAIL: AtomicU32 = AtomicU32::new(0);
static TERM_CODE: AtomicU32 = AtomicU32::new(0);
static TERM_LEADER: AtomicU32 = AtomicU32::new(0);
static TERM_VICTIM_CPU: AtomicU32 = AtomicU32::new(u32::MAX);
static TERM_PLACE_REJECTED: AtomicU32 = AtomicU32::new(0);
static TERM_NOT_RUN: AtomicU32 = AtomicU32::new(0);
static TERM_CONTROL: AtomicU32 = AtomicU32::new(0);
static TERM_WAKE_SKIP: AtomicU32 = AtomicU32::new(0);
/// STAB-1o：阻塞在内核等待的成员的组退出。
static BLK_STARTED: AtomicBool = AtomicBool::new(false);
static BLK_DONE: AtomicBool = AtomicBool::new(false);
static BLK_FAIL: AtomicU32 = AtomicU32::new(0);
static BLK_CODE: AtomicU32 = AtomicU32::new(0);
static BLK_LEADER: AtomicU32 = AtomicU32::new(0);
static BLK_EXITER: AtomicU32 = AtomicU32::new(0);
static BLK_VICTIM_CPU: AtomicU32 = AtomicU32::new(u32::MAX);
static BLK_BLOCKED: AtomicU32 = AtomicU32::new(0);
static BLK_RESUMED: AtomicU32 = AtomicU32::new(0);
static BLK_IDLE: AtomicU32 = AtomicU32::new(0);
static BLK_START: AtomicU64 = AtomicU64::new(0);

pub fn note_stage(cpu: usize, value: u32) {
    if cpu < MAX_CPUS {
        STAGE[cpu].store(value, Ordering::SeqCst);
    }
}

pub fn note_task(cpu: usize, task: u32) {
    if cpu < MAX_CPUS {
        STAGE_TASK[cpu].store(task, Ordering::SeqCst);
    }
}

pub fn note_sched_err(cpu: usize, code: u32) {
    if cpu < MAX_CPUS {
        SCHED_ERR[cpu].store(code, Ordering::SeqCst);
    }
}

pub fn note_ap_entry(apic_slot: usize, index: u32) {
    if apic_slot < MAX_CPUS {
        AP_ENTRIES[apic_slot].fetch_add(1, Ordering::SeqCst);
        AP_LAST_INDEX[apic_slot].store(index, Ordering::SeqCst);
    }
}

pub fn note_resume(cpu: usize) {
    if cpu < MAX_CPUS {
        RESUMES[cpu].fetch_add(1, Ordering::SeqCst);
    }
}

/// 任务首次被观察到的执行 CPU（u32::MAX = 未观察）。
static EXEC_CPU: [AtomicU32; MAX_TASKS] = [const { AtomicU32::new(u32::MAX) }; MAX_TASKS];
/// 任务曾在两个 CPU 上被观察到的次数（唯一运行者反例计数）。
static EXEC_SPLIT: AtomicU32 = AtomicU32::new(0);
static RO_FRAME: [AtomicU64; MAX_TASKS] = [const { AtomicU64::new(0) }; MAX_TASKS];
static CHILD_PARENT: [AtomicU32; MAX_TASKS] = [const { AtomicU32::new(0) }; MAX_TASKS];

fn tsc() -> u64 {
    prima_x86_64_ostd::arch::timestamp_counter()
}

fn cpu_now() -> usize {
    prima_x86_64_kernel::cpu::local::index_from_gs_base()
}

fn elapsed(start: u64) -> u64 {
    tsc().wrapping_sub(start)
}

fn active() -> u32 {
    ACTIVE.load(Ordering::SeqCst)
}

/// 记录任务在 `cpu` 上执行；出现跨 CPU 观察即记一次唯一运行者反例。
fn observe(task: u32, cpu: usize) {
    if task as usize >= MAX_TASKS {
        return;
    }
    match EXEC_CPU[task as usize].compare_exchange(
        u32::MAX,
        cpu as u32,
        Ordering::SeqCst,
        Ordering::SeqCst,
    ) {
        Ok(_) => {}
        Err(seen) if seen == cpu as u32 => {}
        Err(_) => {
            EXEC_SPLIT.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn owned_by_current(task: u32, cpu: usize) -> bool {
    sched::owner(task) == Some(cpu)
}

/// 覆盖并返回探针 syscall 分派；真实调用号转交 [`prima_x86_64_kernel::syscall::handle`]。
pub fn install_handlers() {
    entry::set_syscall_handler(probe_syscall);
    entry::set_page_fault_handler(probe_fault);
    entry::set_cpu_exception_handler(probe_cpu_exception);
}

/// 诊断：CPU 异常把向量/错误码/RIP 记入本 CPU 槽后停放（BSP 汇总打印）。
extern "C" fn probe_cpu_exception(
    tag: u64,
    block: prima_x86_64_ostd::entry::SaveBlock,
    error: u64,
) -> ! {
    let cpu = prima_x86_64_kernel::cpu::local::index_from_gs_base();
    let with_error = tag & 0x100 != 0;
    let cs = if with_error {
        block.cs_with_error()
    } else {
        block.cs()
    };
    let frame = if with_error {
        block.to_sret_frame_with_error()
    } else {
        block.to_sret_frame()
    };
    let packed =
        (tag & 0xff) | ((error & 0xff) << 8) | ((cs & 3) << 16) | (u64::from(with_error) << 20);
    EXC[cpu].store(packed, Ordering::SeqCst);
    EXC_RIP[cpu].store(frame.rip, Ordering::SeqCst);
    loop {
        prima_x86_64_ostd::arch::hlt();
    }
}

extern "C" fn probe_syscall(frame: AbiFrame) -> u64 {
    let cpu = cpu_now();
    match frame.num() {
        MAGIC_BARRIER => barrier(cpu),
        MAGIC_WAIT_BLOCKED => wait_blocked(),
        MAGIC_WAKE_SEEN => wake_seen(cpu, frame.arg(1)),
        MAGIC_CHILD_RUN => child_run(cpu),
        MAGIC_CHILD_DONE => child_done(cpu),
        MAGIC_FORK_DONE => fork_done(cpu, frame.arg(1)),
        MAGIC_NESTED_DONE => u64::from(NESTED_OK[cpu].load(Ordering::SeqCst) != 0) ^ 1,
        MAGIC_CPU_DONE => cpu_done(cpu),
        MAGIC_HELD_RUN => held_run(cpu),
        MAGIC_HELD_WAIT => held_wait(),
        MAGIC_PREP_CHILD_RUN => prep_child_run(cpu),
        MAGIC_PREP_CHILD_DONE => child_done(cpu),
        MAGIC_PREP_DONE => prep_done(cpu, frame.arg(1)),
        MAGIC_THREAD_RUN => thread_run(cpu),
        MAGIC_THREAD_DONE => thread_done(cpu, frame.arg(1)),
        MAGIC_EXEC_BARRIER => exec_barrier(),
        MAGIC_EXEC_RUN => exec_run(cpu),
        MAGIC_EXEC_FAIL => exec_fail(cpu),
        MAGIC_LOST_ACK => lost_ack(frame.arg(0), frame.arg(1)),
        MAGIC_LOST_WAIT => lost_wait(frame.arg(0)),
        MAGIC_LOST_DONE => lost_done(cpu),
        MAGIC_REV_GATE => rev_gate(frame.arg(0)),
        MAGIC_REV_ACK => rev_ack(frame.arg(0), frame.arg(1)),
        MAGIC_REV_WAIT => rev_wait(frame.arg(0)),
        MAGIC_REV_DONE => rev_done(cpu),
        MAGIC_FORK_EXEC_CHILD_RUN => fork_exec_child_run(cpu),
        MAGIC_FORK_EXEC_DONE => fork_exec_done(cpu, frame.arg(0)),
        MAGIC_FE_FAIL => fe_fail(cpu, frame.arg(0)),
        MAGIC_POST_ACK => post_ack(frame.arg(0), frame.arg(1)),
        MAGIC_POST_WAIT => post_wait(frame.arg(0)),
        MAGIC_POST_DONE => post_done(cpu),
        MAGIC_EF_PARENT => {
            EF_PARENT[cpu].fetch_add(1, Ordering::SeqCst);
            0
        }
        MAGIC_EF_CHILD => {
            EF_CHILD[cpu].fetch_add(1, Ordering::SeqCst);
            0
        }
        MAGIC_EF_WAIT => u64::from(EF_CHILD[cpu].load(Ordering::SeqCst) > 0),
        MAGIC_STOP_RUN => stop_run(cpu),
        MAGIC_EXIT_FAIL => exit_fail(cpu, frame.arg(0)),
        MAGIC_HOLD_KERNEL => hold_kernel(cpu),
        MAGIC_HOLD_BACK => hold_back(cpu),
        MAGIC_EXIT_AGAIN => exit_again(frame.arg(0)),
        MAGIC_ERR_FAIL => err_fail(frame.arg(0)),
        MAGIC_BLOCK_BACK => {
            BLK_RESUMED.store(1, Ordering::SeqCst);
            0
        }
        MAGIC_BLK_FAIL => blk_fail(frame.arg(0)),
        _ => prima_x86_64_kernel::syscall::handle(frame),
    }
}

fn barrier(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    let owned = owned_by_current(task, cpu);
    ARRIVED.fetch_add(1, Ordering::SeqCst);
    let start = tsc();
    while ARRIVED.load(Ordering::SeqCst) < active() {
        if elapsed(start) > BARRIER_LIMIT {
            return 1;
        }
        core::hint::spin_loop();
    }
    BARRIER_OK[cpu].store(u32::from(owned), Ordering::SeqCst);
    0
}

fn wait_blocked() -> u64 {
    let start = tsc();
    while !bootstrap::is_blocked_recv_global(2) {
        if elapsed(start) > BLOCKED_LIMIT {
            return 1;
        }
        core::hint::spin_loop();
    }
    0
}

/// `arg`：CPU0 传 SEND 返回值（0 = 成功），CPU1 传 RECV 收到的载荷。
fn wake_seen(cpu: usize, arg: u64) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    let expected = if cpu == 0 { 0 } else { PAYLOAD };
    let ok = arg == expected && owned_by_current(task, cpu);
    WAKE_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

fn child_run(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    let owned = owned_by_current(task, cpu);
    let parent = cpu as u32 + 1;
    if (task as usize) < MAX_TASKS {
        CHILD_PARENT[task as usize].store(parent, Ordering::SeqCst);
    }
    let parent_ok = sched::owner(parent) == Some(cpu);
    let ok = task > 2 && owned && parent_ok;
    CHILD_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

fn child_done(cpu: usize) -> ! {
    let task = sched::current();
    observe(task, cpu);
    // 子任务只记录自己的结束位，由父任务在 FORK_DONE 中核对。
    let _ = task;
    park(cpu)
}

fn fork_done(cpu: usize, child: u64) -> u64 {
    FORK_RAW[cpu].store(child, Ordering::SeqCst);
    let parent = sched::current();
    observe(parent, cpu);
    let Ok(child) = u32::try_from(child) else {
        return 1;
    };
    let child_owned = sched::owner(child) == Some(cpu);
    let child_seen = CHILD_OK[cpu].load(Ordering::SeqCst) != 0;
    let parked = bootstrap::task_status(child) == Some(bootstrap::TaskStatus::BlockedRecv);
    let parent_ok = sched::owner(parent) == Some(cpu);
    let ok = child > 2
        && child_owned
        && child_seen
        && parked
        && parent_ok
        && CHILD_PARENT[child as usize].load(Ordering::SeqCst) == parent;
    FORK_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

fn held_run(cpu: usize) -> ! {
    let task = sched::current();
    observe(task, cpu);
    HELD_TASK.store(task, Ordering::SeqCst);
    HELD_OWNER.store(
        sched::owner(task).map_or(u32::MAX, |owner| owner as u32),
        Ordering::SeqCst,
    );
    HELD_RAN.store(true, Ordering::SeqCst);
    park(cpu)
}

/// CPU0 等 held 任务在其 owner CPU 上真实执行并停放。
fn held_wait() -> u64 {
    let start = tsc();
    while !HELD_RAN.load(Ordering::SeqCst) {
        if elapsed(start) > BLOCKED_LIMIT {
            return 1;
        }
        core::hint::spin_loop();
    }
    let task = HELD_TASK.load(Ordering::SeqCst);
    let owner = HELD_OWNER.load(Ordering::SeqCst);
    let ok = task > 2
        && sched::owner(task) == Some(owner as usize)
        && EXEC_CPU[task as usize].load(Ordering::SeqCst) == owner
        && bootstrap::task_status(task) == Some(bootstrap::TaskStatus::BlockedRecv);
    LAUNCH_OK.store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

fn prep_child_run(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    if (task as usize) < MAX_TASKS {
        PREP_CHILD_RAN[task as usize].store(1, Ordering::SeqCst);
    }
    0
}

fn prep_done(cpu: usize, child: u64) -> u64 {
    let parent = sched::current();
    observe(parent, cpu);
    let Ok(child) = u32::try_from(child) else {
        return 1;
    };
    if child as usize >= MAX_TASKS {
        return 1;
    }
    let ran = PREP_CHILD_RAN[child as usize].load(Ordering::SeqCst) != 0;
    let parked = bootstrap::task_status(child) == Some(bootstrap::TaskStatus::BlockedRecv);
    let ok = child > 2
        && ran
        && parked
        && sched::owner(child) == Some(cpu)
        && sched::owner(parent) == Some(cpu)
        && EXEC_CPU[child as usize].load(Ordering::SeqCst) == cpu as u32;
    PREP_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

fn thread_run(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    if (task as usize) < MAX_TASKS {
        THREAD_RAN[task as usize].store(1, Ordering::SeqCst);
    }
    0
}

fn thread_done(cpu: usize, thread: u64) -> u64 {
    let parent = sched::current();
    observe(parent, cpu);
    let Ok(thread) = u32::try_from(thread) else {
        return 1;
    };
    if thread as usize >= MAX_TASKS {
        return 1;
    }
    let ran = THREAD_RAN[thread as usize].load(Ordering::SeqCst) != 0;
    let gone = bootstrap::task_status(thread).is_none_or(|s| s == bootstrap::TaskStatus::Dead);
    let single = bootstrap::process_of(parent)
        .is_none_or(|process| bootstrap::process_threads(process) == 1);
    let ok = thread > 2
        && ran
        && gone
        && single
        && sched::owner(thread).is_none()
        && sched::owner(parent) == Some(cpu);
    THREAD_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

/// 双核同时进入 exec 的屏障；返回后双方各自调用 `SYS_EXEC_REPLACE`。
fn exec_barrier() -> u64 {
    let task = sched::current();
    if (task as usize) < MAX_TASKS {
        PRE_EXEC_ROOT[task as usize].store(sched::current_root().unwrap_or(0), Ordering::SeqCst);
    }
    EXEC_ARRIVED.fetch_add(1, Ordering::SeqCst);
    let start = tsc();
    while EXEC_ARRIVED.load(Ordering::SeqCst) < active() {
        if elapsed(start) > BARRIER_LIMIT {
            return 1;
        }
        core::hint::spin_loop();
    }
    0
}

/// exec 后的新映像入口：确认已换根、owner 未变、旧用户映射已消失；返回本 CPU 供分支。
fn exec_run(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    let before = PRE_EXEC_ROOT[task as usize].load(Ordering::SeqCst);
    let after = sched::current_root().unwrap_or(0);
    let (_, offset) =
        prima_x86_64_kernel::cow::root_and_offset().unwrap_or((0, PHYS.load(Ordering::SeqCst)));
    let old_code_gone =
        vspace::read_user_leaf(after, U_CODE_VA, |p| phys_to_virt(p, offset)).is_err();
    let ok = before != 0
        && after != 0
        && after != before
        && old_code_gone
        && sched::owner(task) == Some(cpu);
    EXEC_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    cpu as u64
}

fn exec_fail(cpu: usize) -> ! {
    EXEC_OK[cpu].store(0, Ordering::SeqCst);
    cpu_done(cpu)
}

fn lost_ack(round: u64, ok: u64) -> u64 {
    if let Some(slot) = LOST_ACK.get(round as usize) {
        // 用户侧 `sete` 置 1 表示载荷相符。
        slot.store(if ok != 0 { 1 } else { 2 }, Ordering::SeqCst);
    }
    0
}

/// CPU0 每轮发送前确认上一轮已被接收方确认。
fn lost_wait(round: u64) -> u64 {
    let start = tsc();
    loop {
        match LOST_ACK
            .get(round as usize)
            .map(|slot| slot.load(Ordering::SeqCst))
        {
            Some(1) => return 0,
            Some(2) => return 1,
            Some(_) => {
                if elapsed(start) > BLOCKED_LIMIT {
                    return 1;
                }
                core::hint::spin_loop();
            }
            None => return 1,
        }
    }
}

fn lost_done(cpu: usize) -> u64 {
    let ok = LOST_ACK.iter().all(|slot| slot.load(Ordering::SeqCst) == 1);
    LOST_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

/// 反向发送方每轮先等接收方真正阻塞，避免消息落 pending（那不是唤醒）。
fn rev_gate(task: u64) -> u64 {
    let start = tsc();
    while !bootstrap::is_blocked_recv_global(task as u32) {
        if elapsed(start) > BLOCKED_LIMIT {
            REV_FAIL.store(true, Ordering::SeqCst);
            return 1;
        }
        core::hint::spin_loop();
    }
    0
}

fn rev_ack(round: u64, ok: u64) -> u64 {
    if let Some(slot) = REV_ACK.get(round as usize) {
        slot.store(if ok != 0 { 1 } else { 2 }, Ordering::SeqCst);
    }
    0
}

fn rev_wait(round: u64) -> u64 {
    let start = tsc();
    loop {
        match REV_ACK
            .get(round as usize)
            .map(|slot| slot.load(Ordering::SeqCst))
        {
            Some(1) => return 0,
            Some(2) => return 1,
            Some(_) => {
                if elapsed(start) > BLOCKED_LIMIT {
                    REV_FAIL.store(true, Ordering::SeqCst);
                    return 1;
                }
                core::hint::spin_loop();
            }
            None => return 1,
        }
    }
}

fn rev_done(cpu: usize) -> u64 {
    let ok = !REV_FAIL.load(Ordering::SeqCst)
        && REV_ACK.iter().all(|slot| slot.load(Ordering::SeqCst) == 1);
    REV_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

/// 子进程 exec 后的第二映像入口：记录已运行并停放，供父进程核对。
fn fork_exec_child_run(cpu: usize) -> ! {
    let task = sched::current();
    observe(task, cpu);
    if (task as usize) < MAX_TASKS {
        FORK_EXEC_RAN[task as usize].store(1, Ordering::SeqCst);
    }
    park(cpu)
}

/// 父进程核对子进程已 exec 到第二映像：旧父映像消失、新映像存在、随父 CPU 停放。
fn fork_exec_done(cpu: usize, child: u64) -> u64 {
    let parent = sched::current();
    observe(parent, cpu);
    let Ok(child) = u32::try_from(child) else {
        FE_CODE[cpu].store(1, Ordering::SeqCst);
        return 1;
    };
    if child as usize >= MAX_TASKS {
        FE_CODE[cpu].store(1, Ordering::SeqCst);
        return 1;
    }
    let ran = FORK_EXEC_RAN[child as usize].load(Ordering::SeqCst) != 0;
    let parked = bootstrap::task_status(child) == Some(bootstrap::TaskStatus::BlockedRecv);
    let root = sched::root(child).unwrap_or(0);
    let (_, offset) =
        prima_x86_64_kernel::cow::root_and_offset().unwrap_or((0, PHYS.load(Ordering::SeqCst)));
    let old_gone = root != 0
        && vspace::read_user_leaf(root, EXEC_IMAGE_VA, |p| phys_to_virt(p, offset)).is_err();
    let new_present = root != 0
        && vspace::read_user_leaf(root, EXEC_CHILD_VA, |p| phys_to_virt(p, offset)).is_ok();
    let mut code = 0u32;
    if !(child > 2) {
        code |= 1;
    }
    if !ran {
        code |= 2;
    }
    if !parked {
        code |= 4;
    }
    if !old_gone {
        code |= 8;
    }
    if !new_present {
        code |= 16;
    }
    if sched::owner(child) != Some(cpu) {
        code |= 32;
    }
    if sched::owner(parent) != Some(cpu) {
        code |= 64;
    }
    if FE_CODE[cpu].load(Ordering::SeqCst) & 0x8000_0000 == 0 {
        FE_CODE[cpu].store(code, Ordering::SeqCst);
    }
    let ok = code == 0;
    FORK_EXEC_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

/// 子进程 exec 失败：标记失败并停放（不提前置 CPU DONE）。
fn fe_fail(cpu: usize, errno: u64) -> ! {
    FE_CODE[cpu].store(0x8000_0000 | errno as u32, Ordering::SeqCst);
    FORK_EXEC_OK[cpu].store(0, Ordering::SeqCst);
    park(cpu)
}

fn post_ack(round: u64, ok: u64) -> u64 {
    if let Some(slot) = POST_ACK.get(round as usize) {
        slot.store(if ok != 0 { 1 } else { 2 }, Ordering::SeqCst);
    }
    0
}

fn post_wait(round: u64) -> u64 {
    let start = tsc();
    loop {
        match POST_ACK
            .get(round as usize)
            .map(|slot| slot.load(Ordering::SeqCst))
        {
            Some(1) => return 0,
            Some(2) => return 1,
            Some(_) => {
                if elapsed(start) > BLOCKED_LIMIT {
                    POST_FAIL.store(true, Ordering::SeqCst);
                    return 1;
                }
                core::hint::spin_loop();
            }
            None => return 1,
        }
    }
}

fn post_done(cpu: usize) -> u64 {
    let ok = !POST_FAIL.load(Ordering::SeqCst)
        && POST_ACK.iter().all(|slot| slot.load(Ordering::SeqCst) == 1);
    POST_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
    u64::from(!ok)
}

/// STAB-1j：victim 首次进入 CPL3 后记录其 CPU，随后在用户态自旋等待停核 IPI。
fn stop_run(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    if task == EXIT_LEADER.load(Ordering::SeqCst) {
        EXIT_VICTIM_CPU.store(cpu as u32, Ordering::SeqCst);
    }
    if task == ERR_LEADER.load(Ordering::SeqCst) {
        ERR_VICTIM_CPU.store(cpu as u32, Ordering::SeqCst);
    }
    if task == TERM_LEADER.load(Ordering::SeqCst) {
        TERM_VICTIM_CPU.store(cpu as u32, Ordering::SeqCst);
    }
    if task == BLK_LEADER.load(Ordering::SeqCst) {
        BLK_VICTIM_CPU.store(cpu as u32, Ordering::SeqCst);
    }
    0
}

/// STAB-1j：`SYS_PROCESS_EXIT` 返回即失败（成功路径不再返回用户态）；记录 errno。
fn exit_fail(cpu: usize, errno: u64) -> u64 {
    EXIT_CODE.store(u32::try_from(errno).unwrap_or(u32::MAX), Ordering::SeqCst);
    EXIT_FAIL.store(cpu as u32 + 1, Ordering::SeqCst);
    0
}

/// STAB-1k：victim 在**内核**等待释放；中断关闭期间停核 IPI 只能滞留。
fn hold_kernel(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    if task == ERR_LEADER.load(Ordering::SeqCst) {
        ERR_VICTIM_CPU.store(cpu as u32, Ordering::SeqCst);
        VICTIM_IN_HOLD.store(1, Ordering::SeqCst);
    }
    let start = tsc();
    while RELEASE_HOLD.load(Ordering::SeqCst) == 0 {
        if elapsed(start) > HOLD_LIMIT {
            return 1;
        }
        core::hint::spin_loop();
    }
    0
}

/// STAB-1k：victim 从内核长路径返回 CPL3 后报告；若它被已撤回的请求停放，此报告不会到达。
fn hold_back(cpu: usize) -> u64 {
    let task = sched::current();
    observe(task, cpu);
    if task == ERR_LEADER.load(Ordering::SeqCst) {
        ERR_VICTIM_CPU.store(cpu as u32, Ordering::SeqCst);
        VICTIM_BACK.store(1, Ordering::SeqCst);
    }
    0
}

/// STAB-1k：exiter 收到 EAGAIN 后核对 errno、释放内核长路径并等 victim 回到 CPL3。
fn exit_again(errno: u64) -> u64 {
    if errno
        != prima_x86_64_kernel::syscall::encode_errno(prima_x86_64_kernel::syscall::Errno::Again)
    {
        ERR_CODE.store(errno as u32, Ordering::SeqCst);
        ERR_FAIL.store(1, Ordering::SeqCst);
        return 1;
    }
    EAGAIN_SEEN.store(1, Ordering::SeqCst);
    EAGAIN_CODE.store(errno as u32, Ordering::SeqCst);
    RELEASE_HOLD.store(1, Ordering::SeqCst);
    let start = tsc();
    while VICTIM_BACK.load(Ordering::SeqCst) == 0 {
        if elapsed(start) > BLOCKED_LIMIT {
            ERR_FAIL.store(2, Ordering::SeqCst);
            return 1;
        }
        core::hint::spin_loop();
    }
    0
}

/// STAB-1k：负例的 exiter 重试仍失败时记录。
fn err_fail(errno: u64) -> u64 {
    ERR_CODE.store(errno as u32, Ordering::SeqCst);
    ERR_FAIL.store(3, Ordering::SeqCst);
    0
}

fn cpu_done(cpu: usize) -> ! {
    let task = sched::current();
    observe(task, cpu);
    DONE.fetch_or(1u32 << cpu, Ordering::SeqCst);
    park(cpu)
}

fn park(cpu: usize) -> ! {
    let task = sched::current();
    if bootstrap::probe_block_recv_global(task).is_err() {
        PARK_FAILED.fetch_add(1, Ordering::SeqCst);
    }
    sched::park_current(cpu)
}

/// 用户 #PF 处理：本探针的只读页 → 先嵌套触发 CPL0 故障，再换私有可写映射并重试。
extern "C" fn probe_fault(frame: &SretFrame) -> u64 {
    let cpu = cpu_now();
    if frame.cs & 3 == 3 {
        let cr2 = entry::percpu_fault_addr(cpu);
        let err = entry::percpu_fault_error(cpu);
        if err & 0x2 != 0 && (cr2 & !0xfff) == U_RO_VA {
            let outer_user = entry::percpu_user_frame(cpu);
            let outer_frame = entry::percpu_fault_frame(cpu);
            let task = sched::current();
            let nested = NESTED_VA + cpu as u64 * FRAME_SIZE;
            entry::trigger_page_fault(nested);
            let inner_addr = entry::percpu_fault_addr(cpu);
            let inner_err = entry::percpu_fault_error(cpu);
            let after_user = entry::percpu_user_frame(cpu);
            let user_intact = after_user.rip == outer_user.rip
                && after_user.rsp == outer_user.rsp
                && after_user.cs == outer_user.cs
                && after_user.ss == outer_user.ss;
            let mapped = map_private_ro(task);
            let ok = inner_addr == nested && inner_err & 0x1 == 0 && user_intact && mapped;
            NESTED_OK[cpu].store(u32::from(ok), Ordering::SeqCst);
            if ok {
                return outer_user.rip;
            }
            return prima_x86_64_kernel::cow::dispatch(&outer_frame);
        }
    }
    prima_x86_64_kernel::cow::dispatch(frame)
}

/// 把本任务只读页复制到新帧并以可写映射替换（仅当前任务根）。
fn map_private_ro(task: u32) -> bool {
    let Some(root) = sched::current_root() else {
        return false;
    };
    let offset = PHYS.load(Ordering::SeqCst);
    let source = RO_FRAME[task as usize].load(Ordering::SeqCst);
    if source == 0 {
        return false;
    }
    let Ok(copy) = frames::allocate_table_frame() else {
        return false;
    };
    prima_x86_64_kernel::mem::zero_frame(copy, offset);
    for index in 0..(FRAME_SIZE / 8) {
        let word = prima_x86_64_ostd::mm::read_u64(phys_to_virt(source, offset) + index * 8);
        prima_x86_64_ostd::mm::write_u64(phys_to_virt(copy, offset) + index * 8, word);
    }
    let map = |phys: u64| phys_to_virt(phys, offset);
    if vspace::map_4k(
        root,
        U_RO_VA,
        map,
        || None,
        copy,
        true,
        true,
        |frame| {
            let _ = frames::release_table_frame(frame);
        },
    )
    .is_err()
    {
        let _ = frames::release_table_frame(copy);
        return false;
    }
    if vspace::set_executable(root, U_RO_VA, false, map).is_err() {
        return false;
    }
    prima_x86_64_ostd::arch::invlpg(U_RO_VA);
    true
}

// ---------------------------------------------------------------------------
// 用户机器码
// ---------------------------------------------------------------------------

const BUF_LEN: usize = 1024;

struct Asm {
    buf: [u8; BUF_LEN],
    at: usize,
}

impl Asm {
    fn new() -> Self {
        Self {
            buf: [0; BUF_LEN],
            at: 0,
        }
    }

    fn emit(&mut self, bytes: &[u8]) {
        self.buf[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }

    fn imm64(&mut self, prefix: [u8; 2], value: u64) {
        self.emit(&prefix);
        self.emit(&value.to_le_bytes());
    }

    fn mov_rax(&mut self, value: u64) {
        self.imm64([0x48, 0xB8], value);
    }
    fn mov_rdi(&mut self, value: u64) -> usize {
        self.imm64([0x48, 0xBF], value);
        self.at - 8
    }
    fn mov_rsi(&mut self, value: u64) {
        self.imm64([0x48, 0xBE], value);
    }
    fn mov_rdx(&mut self, value: u64) {
        self.imm64([0x48, 0xBA], value);
    }
    fn mov_r12_rax(&mut self) {
        self.emit(&[0x49, 0x89, 0xC4]);
    }
    fn mov_rsi_rax(&mut self) {
        self.emit(&[0x48, 0x89, 0xC6]);
    }
    fn mov_rdi_r12(&mut self) {
        self.emit(&[0x4C, 0x89, 0xE7]);
    }
    fn mov_rsi_r12(&mut self) {
        self.emit(&[0x4C, 0x89, 0xE6]);
    }
    fn xor_rdi(&mut self) {
        self.emit(&[0x48, 0x31, 0xFF]);
    }
    fn xor_rsi(&mut self) {
        self.emit(&[0x48, 0x31, 0xF6]);
    }
    fn xor_rdx(&mut self) {
        self.emit(&[0x48, 0x31, 0xD2]);
    }
    fn xor_r10_r8_r9(&mut self) {
        self.emit(&[0x4D, 0x31, 0xD2, 0x4D, 0x31, 0xC0, 0x4D, 0x31, 0xC9]);
    }
    fn xor_r10(&mut self) {
        self.emit(&[0x4D, 0x31, 0xD2]);
    }
    fn int80(&mut self) {
        self.emit(&[0xCD, 0x80]);
    }
    fn ud2(&mut self) {
        self.emit(&[0x0F, 0x0B]);
    }
    /// `rax = base`，再把 `[rax+disp]` 读入 `rdi`。
    fn load_rdi_at(&mut self, base: u64, disp: u32) {
        self.mov_rax(base);
        self.emit(&[0x48, 0x8B, 0xB8]);
        self.emit(&disp.to_le_bytes());
    }
    /// `rax = base`，再把 `[rax+disp]` 读入 `rsi`。
    fn load_rsi_at(&mut self, base: u64, disp: u32) {
        self.mov_rax(base);
        self.emit(&[0x48, 0x8B, 0xB0]);
        self.emit(&disp.to_le_bytes());
    }
    fn jmp(&mut self) -> usize {
        self.emit(&[0xE9, 0, 0, 0, 0]);
        self.at - 4
    }
    fn jz(&mut self) -> usize {
        self.emit(&[0x0F, 0x84, 0, 0, 0, 0]);
        self.at - 4
    }
    fn jne(&mut self) -> usize {
        self.emit(&[0x0F, 0x85, 0, 0, 0, 0]);
        self.at - 4
    }
    fn jb(&mut self) -> usize {
        self.emit(&[0x0F, 0x82, 0, 0, 0, 0]);
        self.at - 4
    }
    fn patch(&mut self, at: usize, target: usize) {
        let rel = (target as i64 - (at + 4) as i64) as i32;
        self.buf[at..at + 4].copy_from_slice(&rel.to_le_bytes());
    }
    fn patch_imm(&mut self, at: usize, value: u64) {
        self.buf[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
}

/// 用户程序（两任务同一份；`rbx` 保存初始 CPU 编码，exec 改写后仍保留）。
fn user_code() -> [u8; BUF_LEN] {
    let mut a = Asm::new();
    // rbx = cpu
    a.emit(&[0x48, 0x89, 0xFB]);
    a.mov_rax(MAGIC_BARRIER);
    a.emit(&[0x48, 0x89, 0xDF]); // mov rdi, rbx
    a.int80();
    a.emit(&[0x48, 0x83, 0xFB, 0x00]); // cmp rbx, 0
    let to_blocker = a.jne();

    // ---- CPU0：等待对端阻塞后发送 ----
    a.mov_rax(MAGIC_WAIT_BLOCKED);
    a.mov_rdi(2);
    a.int80();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_SEND);
    a.mov_rdi(2);
    a.mov_rsi(bootstrap::TASK2_SEND_CAP_HANDLE.encode());
    a.mov_rdx(PAYLOAD);
    a.xor_r10_r8_r9();
    a.int80();
    a.mov_r12_rax();
    a.mov_rax(MAGIC_WAKE_SEEN);
    a.mov_rdi(0);
    a.mov_rsi_r12();
    a.int80();
    let to_fork = a.jmp();

    // ---- CPU1：阻塞接收 ----
    let blocker = a.at;
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
    a.mov_rdi(U_DATA_VA + RECV_OUT_OFF);
    a.xor_rsi();
    a.int80();
    a.mov_rsi_rax(); // 载荷
    a.mov_rax(MAGIC_WAKE_SEEN);
    a.mov_rdi(1);
    a.int80();

    // ---- 双方：真实 fork（r13=0 标记普通子进程） ----
    let after_wake = a.at;
    a.patch(to_fork, after_wake);
    a.emit(&[0x4D, 0x31, 0xED]); // xor r13, r13
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_FORK);
    a.xor_rdi();
    a.int80();
    a.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
    let to_child = a.jz();
    a.mov_r12_rax(); // 子 id
    a.emit(&[0x49, 0x89, 0xC7]); // mov r15, rax：保留到 exec 后核对子进程
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_YIELD);
    a.int80();
    a.mov_rax(MAGIC_FORK_DONE);
    a.mov_rdi(0);
    a.mov_rsi_r12();
    a.int80();

    // ---- 父：写只读页 → 嵌套故障 → 重试成功后继续 ----
    a.mov_rax(U_RO_VA);
    a.mov_rdx(0x5A5A_5A5A_5A5A_5A5A);
    a.emit(&[0x48, 0x89, 0x10]); // mov [rax], rdx
    a.mov_rax(MAGIC_NESTED_DONE);
    a.mov_rdi(0);
    a.int80();

    // ---- held-launch：只有 CPU0 持有管理器凭据 ----
    a.emit(&[0x48, 0x83, 0xFB, 0x00]); // cmp rbx, 0
    let to_skip_held = a.jne();
    a.load_rdi_at(U_DATA_VA, HELD_CAP_OFF as u32);
    a.xor_rsi();
    a.xor_rdx();
    a.xor_r10();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_TASK_START);
    a.int80();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_YIELD);
    a.int80();
    a.mov_rax(MAGIC_HELD_WAIT);
    a.xor_rdi();
    a.int80();
    let after_held = a.at;
    a.patch(to_skip_held, after_held);

    // ---- prepared fork：r13=1 标记（寄存器随保存帧复制，不触发 COW 写） ----
    a.emit(&[0x49, 0xC7, 0xC5, 0x01, 0x00, 0x00, 0x00]); // mov r13, 1
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_FORK_TRANSACTION);
    a.xor_rdi();
    a.xor_rsi();
    a.int80();
    a.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
    let to_child_prep = a.jz();
    a.mov_r12_rax(); // ticket
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_FORK_TRANSACTION);
    a.mov_rdi(1);
    a.mov_rsi_r12();
    a.int80();
    a.mov_r12_rax(); // 子 id
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_YIELD);
    a.int80();
    a.mov_rax(MAGIC_PREP_DONE);
    a.mov_rdi(0);
    a.mov_rsi_r12();
    a.int80();

    // ---- 线程创建：随调用者 CPU 发布，让出给线程 ----
    let thread_entry_imm = a.mov_rdi(0); // 生成末尾回填线程入口 VA
    a.mov_rsi(U_DATA_VA + 0xF00);
    a.xor_rdx();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_THREAD_CREATE);
    a.int80();
    a.mov_r12_rax();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_YIELD);
    a.int80();
    a.mov_rax(MAGIC_THREAD_DONE);
    a.mov_rdi(0);
    a.mov_rsi_r12();
    a.int80();

    // ---- 双核同时 exec：屏障后各自换根 ----
    a.mov_rax(MAGIC_EXEC_BARRIER);
    a.xor_rdi();
    a.int80();
    a.load_rsi_at(U_DATA_VA, IMAGE_LEN_OFF as u32); // rsi = 映像长度
    a.mov_rdi(U_DATA_VA + ELF_IMAGE_OFF);
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_EXEC_REPLACE);
    a.xor_rdx();
    a.xor_r10_r8_r9();
    a.int80();
    // exec 失败时仍上报并收尾（见证不通过）。
    a.mov_rax(MAGIC_EXEC_FAIL);
    a.xor_rdi();
    a.int80();
    a.ud2();

    // ---- 普通 fork 子进程：报告运行后 exec 数据页中的第二映像并停放 ----
    let child = a.at;
    a.patch(to_child, child);
    a.patch(to_child_prep, child);
    a.emit(&[0x4D, 0x85, 0xED]); // test r13, r13
    let to_prep_child = a.jne();
    a.mov_rax(MAGIC_CHILD_RUN);
    a.xor_rdi();
    a.int80();
    a.load_rsi_at(U_DATA_VA, CHILD_ELF_DATA_OFF + 96); // 子 ELF p_filesz
    a.mov_rdi(U_DATA_VA + CHILD_ELF_DATA_OFF as u64);
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_EXEC_REPLACE);
    a.xor_rdx();
    a.xor_r10_r8_r9();
    a.int80();
    a.emit(&[0x48, 0x89, 0xC7]); // mov rdi, rax（保留 exec 错误码）
    a.mov_rax(MAGIC_FE_FAIL);
    a.int80();
    a.ud2();

    // ---- prepared fork 子进程：报告后停放 ----
    let prep_child = a.at;
    a.patch(to_prep_child, prep_child);
    a.mov_rax(MAGIC_PREP_CHILD_RUN);
    a.xor_rdi();
    a.int80();
    a.mov_rax(MAGIC_PREP_CHILD_DONE);
    a.xor_rdi();
    a.int80();
    a.ud2();

    // ---- 线程入口：报告后自毁（父任务此前已让出） ----
    let thread = a.at;
    a.patch_imm(thread_entry_imm, U_CODE_VA + thread as u64);
    a.mov_rax(MAGIC_THREAD_RUN);
    a.xor_rdi();
    a.int80();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_THREAD_EXIT);
    a.xor_rdi();
    a.int80();
    a.ud2();

    a.patch(to_blocker, blocker);
    a.buf
}

/// held-launch 任务的最小用户程序：报告后停放。
fn held_code() -> [u8; 32] {
    let mut a = Asm::new();
    a.mov_rax(MAGIC_HELD_RUN);
    a.xor_rdi();
    a.int80();
    a.ud2();
    let mut out = [0u8; 32];
    out.copy_from_slice(&a.buf[..32]);
    out
}

/// exec 后新映像的机器码：正向/反向丢唤醒、核对 pre-exec fork 子进程的第二映像 exec，
/// 最后做 fork/exec 后的双向唤醒。
fn exec_code() -> ([u8; BUF_LEN], usize) {
    let mut a = Asm::new();
    a.mov_rax(MAGIC_EXEC_RUN);
    a.xor_rdi();
    a.int80();
    a.emit(&[0x48, 0x83, 0xF8, 0x00]); // cmp rax, 0
    let to_recv = a.jne();

    // CPU0：每轮等确认后再发送，共 LOST_ROUNDS 轮。
    a.emit(&[0x4D, 0x31, 0xE4]); // xor r12, r12
    let send_loop = a.at;
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_SEND);
    a.mov_rdi(2);
    a.mov_rsi(bootstrap::TASK2_SEND_CAP_HANDLE.encode());
    a.mov_rdx(PAYLOAD);
    a.emit(&[0x4C, 0x01, 0xE2]); // add rdx, r12
    a.xor_r10_r8_r9();
    a.int80();
    // 发送后等本轮确认，再进入下一轮（轮 0 之前无需等待）。
    a.mov_rax(MAGIC_LOST_WAIT);
    a.mov_rdi_r12();
    a.int80();
    a.emit(&[0x49, 0xFF, 0xC4]); // inc r12
    a.emit(&[0x49, 0x83, 0xFC, LOST_ROUNDS as u8]); // cmp r12, LOST_ROUNDS
    let send_back = a.jb();
    let to_done = a.jmp();

    // CPU1：每轮阻塞接收、核对载荷并确认。
    let recv = a.at;
    a.patch(to_recv, recv);
    a.emit(&[0x4D, 0x31, 0xE4]); // xor r12, r12
    let recv_loop = a.at;
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
    a.emit(&[0x48, 0x8D, 0x7C, 0x24, 0xF0]); // lea rdi, [rsp-16]
    a.xor_rsi();
    a.int80();
    a.mov_rdx(PAYLOAD);
    a.emit(&[0x4C, 0x01, 0xE2]); // add rdx, r12（期望载荷）
    a.emit(&[0x31, 0xF6]); // xor esi, esi
    a.emit(&[0x48, 0x39, 0xD0]); // cmp rax, rdx
    a.emit(&[0x40, 0x0F, 0x94, 0xC6]); // sete sil
    a.mov_rax(MAGIC_LOST_ACK);
    a.mov_rdi_r12();
    a.int80();
    a.emit(&[0x49, 0xFF, 0xC4]); // inc r12
    a.emit(&[0x49, 0x83, 0xFC, LOST_ROUNDS as u8]);
    let recv_back = a.jb();

    let done = a.at;
    a.patch(to_done, done);
    a.patch(send_back, send_loop);
    a.patch(recv_back, recv_loop);
    a.mov_rax(MAGIC_LOST_DONE);
    a.xor_rdi();
    a.int80();

    // ---- 反向矩阵：换 CPU1 发送、CPU0 阻塞接收（仍共 LOST_ROUNDS 轮） ----
    // rbx 在 exec 前后由保存帧保留（本任务初始 CPU 编码）。
    a.emit(&[0x48, 0x83, 0xFB, 0x00]); // cmp rbx, 0
    let to_rev_send = a.jne();

    // CPU0：每轮阻塞接收、核对载荷并确认。
    a.emit(&[0x4D, 0x31, 0xE4]); // xor r12, r12
    let rev_recv_loop = a.at;
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
    a.emit(&[0x48, 0x8D, 0x7C, 0x24, 0xF0]); // lea rdi, [rsp-16]
    a.xor_rsi();
    a.int80();
    a.mov_rdx(PAYLOAD);
    a.emit(&[0x4C, 0x01, 0xE2]); // add rdx, r12
    a.emit(&[0x31, 0xF6]); // xor esi, esi
    a.emit(&[0x48, 0x39, 0xD0]); // cmp rax, rdx
    a.emit(&[0x40, 0x0F, 0x94, 0xC6]); // sete sil
    a.mov_rax(MAGIC_REV_ACK);
    a.mov_rdi_r12();
    a.int80();
    a.emit(&[0x49, 0xFF, 0xC4]); // inc r12
    a.emit(&[0x49, 0x83, 0xFC, LOST_ROUNDS as u8]);
    let rev_recv_back = a.jb();
    let to_rev_done = a.jmp();

    // CPU1：每轮等 CPU0 真正阻塞后发送，再等确认。
    let rev_send = a.at;
    a.patch(to_rev_send, rev_send);
    a.emit(&[0x4D, 0x31, 0xE4]); // xor r12, r12
    let rev_send_loop = a.at;
    a.mov_rax(MAGIC_REV_GATE);
    a.mov_rdi(1);
    a.int80();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_SEND);
    a.mov_rdi(1);
    a.mov_rsi(bootstrap::PROBE_TASK1_SEND_CAP_HANDLE.encode());
    a.mov_rdx(PAYLOAD);
    a.emit(&[0x4C, 0x01, 0xE2]); // add rdx, r12
    a.xor_r10_r8_r9();
    a.int80();
    a.mov_rax(MAGIC_REV_WAIT);
    a.mov_rdi_r12();
    a.int80();
    a.emit(&[0x49, 0xFF, 0xC4]); // inc r12
    a.emit(&[0x49, 0x83, 0xFC, LOST_ROUNDS as u8]);
    let rev_send_back = a.jb();

    let rev_done = a.at;
    a.patch(to_rev_done, rev_done);
    a.patch(rev_recv_back, rev_recv_loop);
    a.patch(rev_send_back, rev_send_loop);
    a.mov_rax(MAGIC_REV_DONE);
    a.xor_rdi();
    a.int80();

    // ---- 核对 pre-exec fork 子进程已 exec 第二映像并停放 ----
    // 子 id 在 fork 后存入 r15，exec 只重置 rax/rdi，故此处仍有效。
    a.mov_rax(MAGIC_FORK_EXEC_DONE);
    a.emit(&[0x4C, 0x89, 0xFF]); // mov rdi, r15
    a.int80();

    // ---- fork/exec 后双向丢唤醒：CPU0→CPU1，再 CPU1→CPU0 ----
    a.emit(&[0x48, 0x83, 0xFB, 0x00]); // cmp rbx, 0
    let to_post_cpu1 = a.jne();

    // CPU0：先发送，再阻塞接收反向。
    a.mov_rax(MAGIC_WAIT_BLOCKED);
    a.mov_rdi(2);
    a.int80();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_SEND);
    a.mov_rdi(2);
    a.mov_rsi(bootstrap::TASK2_SEND_CAP_HANDLE.encode());
    a.mov_rdx(PAYLOAD + 0x10);
    a.xor_r10_r8_r9();
    a.int80();
    a.mov_rax(MAGIC_POST_WAIT);
    a.xor_rdi();
    a.int80();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
    a.emit(&[0x48, 0x8D, 0x7C, 0x24, 0xF0]); // lea rdi, [rsp-16]
    a.xor_rsi();
    a.int80();
    a.mov_rdx(PAYLOAD + 0x11);
    a.emit(&[0x31, 0xF6]); // xor esi, esi
    a.emit(&[0x48, 0x39, 0xD0]); // cmp rax, rdx
    a.emit(&[0x40, 0x0F, 0x94, 0xC6]); // sete sil
    a.mov_rax(MAGIC_POST_ACK);
    a.mov_rdi(1);
    a.int80();
    let to_post_done = a.jmp();

    // CPU1：先阻塞接收，再发送反向。
    let post_cpu1 = a.at;
    a.patch(to_post_cpu1, post_cpu1);
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
    a.emit(&[0x48, 0x8D, 0x7C, 0x24, 0xF0]); // lea rdi, [rsp-16]
    a.xor_rsi();
    a.int80();
    a.mov_rdx(PAYLOAD + 0x10);
    a.emit(&[0x31, 0xF6]); // xor esi, esi
    a.emit(&[0x48, 0x39, 0xD0]); // cmp rax, rdx
    a.emit(&[0x40, 0x0F, 0x94, 0xC6]); // sete sil
    a.mov_rax(MAGIC_POST_ACK);
    a.xor_rdi();
    a.int80();
    a.mov_rax(MAGIC_REV_GATE);
    a.mov_rdi(1);
    a.int80();
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_SEND);
    a.mov_rdi(1);
    a.mov_rsi(bootstrap::PROBE_TASK1_SEND_CAP_HANDLE.encode());
    a.mov_rdx(PAYLOAD + 0x11);
    a.xor_r10_r8_r9();
    a.int80();
    a.mov_rax(MAGIC_POST_WAIT);
    a.mov_rdi(1);
    a.int80();

    let post_done = a.at;
    a.patch(to_post_done, post_done);
    a.mov_rax(MAGIC_POST_DONE);
    a.xor_rdi();
    a.int80();

    // ---- exec 后再次 fork：父与子都必须从换根后的映像返回并报告 ----
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_FORK);
    a.xor_rdi();
    a.int80();
    a.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
    let ef_child = a.jz();
    a.mov_rax(MAGIC_EF_PARENT);
    a.xor_rdi();
    a.int80();
    // 父进程让出并等待本 CPU 的子进程从新映像返回，避免收尾先于子进程调度。
    a.emit(&[0x4D, 0x31, 0xF6]); // xor r14, r14
    let wait_loop = a.at;
    a.mov_rax(prima_x86_64_kernel::syscall::SYS_YIELD);
    a.xor_rdi();
    a.int80();
    a.mov_rax(MAGIC_EF_WAIT);
    a.xor_rdi();
    a.int80();
    a.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
    let wait_done = a.jne();
    a.emit(&[0x49, 0xFF, 0xC6]); // inc r14
    a.emit(&[0x49, 0x81, 0xFE, 0x00, 0x00, 0x10, 0x00]); // cmp r14, 0x100000
    let wait_back = a.jb();
    let wait_end = a.at;
    a.patch(wait_done, wait_end);
    a.patch(wait_back, wait_loop);
    let ef_join = a.jmp();
    let ef_child_at = a.at;
    a.patch(ef_child, ef_child_at);
    a.mov_rax(MAGIC_EF_CHILD);
    a.xor_rdi();
    a.int80();
    let ef_join_at = a.at;
    a.patch(ef_join, ef_join_at);

    a.mov_rax(MAGIC_CPU_DONE);
    a.xor_rdi();
    a.int80();
    a.ud2();
    let len = a.at;
    (a.buf, len)
}

/// 子进程 exec 的第二映像机器码：报告已换根并停放。
fn child_exec_code() -> ([u8; BUF_LEN], usize) {
    let mut a = Asm::new();
    a.mov_rax(MAGIC_FORK_EXEC_CHILD_RUN);
    a.xor_rdi();
    a.int80();
    a.ud2();
    let len = a.at;
    (a.buf, len)
}

/// 第二映像：单段 RX ELF，映射到与父映像不同的根槽（`EXEC_CHILD_VA`）。
fn child_exec_elf() -> ([u8; 512], usize) {
    const OFF: usize = 64 + 56;
    let mut image = [0u8; 512];
    let (code, code_len) = child_exec_code();
    let len = OFF + code_len;
    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 2;
    image[5] = 1;
    image[6] = 1;
    image[16..18].copy_from_slice(&2u16.to_le_bytes());
    image[18..20].copy_from_slice(&62u16.to_le_bytes());
    image[20..24].copy_from_slice(&1u32.to_le_bytes());
    image[24..32].copy_from_slice(&(EXEC_CHILD_VA + OFF as u64).to_le_bytes());
    image[32..40].copy_from_slice(&64u64.to_le_bytes());
    image[52..54].copy_from_slice(&64u16.to_le_bytes());
    image[54..56].copy_from_slice(&56u16.to_le_bytes());
    image[56..58].copy_from_slice(&1u16.to_le_bytes());
    image[64..68].copy_from_slice(&1u32.to_le_bytes());
    image[68..72].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
    image[72..80].copy_from_slice(&0u64.to_le_bytes());
    image[80..88].copy_from_slice(&EXEC_CHILD_VA.to_le_bytes());
    image[88..96].copy_from_slice(&EXEC_CHILD_VA.to_le_bytes());
    image[96..104].copy_from_slice(&(len as u64).to_le_bytes());
    image[104..112].copy_from_slice(&(len as u64).to_le_bytes());
    image[112..120].copy_from_slice(&4096u64.to_le_bytes());
    image[OFF..len].copy_from_slice(&code[..code_len]);
    (image, len)
}

/// 单段静态 ELF64：ELF 头/程序头/机器码同处一个 RX `PT_LOAD`（offset 0）。
fn exec_elf() -> ([u8; 2048], usize) {
    const OFF: usize = 64 + 56;
    let mut image = [0u8; 2048];
    let (code, code_len) = exec_code();
    let len = OFF + code_len;
    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 2; // ELFCLASS64
    image[5] = 1; // ELFDATA2LSB
    image[6] = 1; // EV_CURRENT
    image[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    image[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
    image[20..24].copy_from_slice(&1u32.to_le_bytes()); // e_version
    image[24..32].copy_from_slice(&(EXEC_IMAGE_VA + OFF as u64).to_le_bytes()); // e_entry
    image[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
    image[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
    image[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
    image[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum
    // phdr
    image[64..68].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    image[68..72].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
    image[72..80].copy_from_slice(&0u64.to_le_bytes()); // p_offset
    image[80..88].copy_from_slice(&EXEC_IMAGE_VA.to_le_bytes()); // p_vaddr
    image[88..96].copy_from_slice(&EXEC_IMAGE_VA.to_le_bytes()); // p_paddr
    image[96..104].copy_from_slice(&(len as u64).to_le_bytes()); // p_filesz
    image[104..112].copy_from_slice(&(len as u64).to_le_bytes()); // p_memsz
    image[112..120].copy_from_slice(&4096u64.to_le_bytes()); // p_align
    image[OFF..OFF + code_len].copy_from_slice(&code[..code_len]);
    (image, len)
}

// ---------------------------------------------------------------------------
// 任务/地址空间构建
// ---------------------------------------------------------------------------

fn alloc_frame() -> Option<u64> {
    frames::allocate_table_frame().ok()
}

fn build_task(task: u32, cpu: usize, offset: u64) -> Result<(), u32> {
    let source = prima_x86_64_kernel::user::kernel_root().ok_or(1u32)?;
    let root = frames::allocate_table_frame().map_err(|_| 2u32)?;
    let map = |phys: u64| phys_to_virt(phys, offset);
    vspace::clone_root(source, root, map);
    vspace::zero_slot(root, U_SLOT, map);

    let code = frames::allocate_table_frame().map_err(|_| 3u32)?;
    prima_x86_64_kernel::mem::zero_frame(code, offset);
    let bytes = user_code();
    prima_x86_64_ostd::mm::write_bytes(phys_to_virt(code, offset), &bytes);
    vspace::map_4k(root, U_CODE_VA, map, alloc_frame, code, false, true, |_| {})
        .map_err(|_| 4u32)?;

    for (va, step) in [(U_STACK_VA, 5u32), (U_DATA_VA, 6)] {
        let frame = frames::allocate_table_frame().map_err(|_| step)?;
        prima_x86_64_kernel::mem::zero_frame(frame, offset);
        vspace::map_4k(root, va, map, alloc_frame, frame, true, true, |_| {}).map_err(|_| step)?;
        vspace::set_executable(root, va, false, map).map_err(|_| step)?;
        if va == U_DATA_VA {
            DATA_FRAME[task as usize].store(frame, Ordering::SeqCst);
            let (image, len) = exec_elf();
            assert!(
                ELF_IMAGE_OFF + len as u64 <= CHILD_ELF_DATA_OFF as u64,
                "parent image overlaps child ELF"
            );
            prima_x86_64_ostd::mm::write_bytes(
                phys_to_virt(frame, offset) + ELF_IMAGE_OFF,
                &image[..len],
            );
            prima_x86_64_ostd::mm::write_u64(
                phys_to_virt(frame, offset) + IMAGE_LEN_OFF,
                len as u64,
            );
            let (child, child_len) = child_exec_elf();
            prima_x86_64_ostd::mm::write_bytes(
                phys_to_virt(frame, offset) + CHILD_ELF_DATA_OFF as u64,
                &child[..child_len],
            );
        }
    }

    let ro = frames::allocate_table_frame().map_err(|_| 7u32)?;
    prima_x86_64_kernel::mem::zero_frame(ro, offset);
    vspace::map_4k(root, U_RO_VA, map, alloc_frame, ro, false, true, |_| {}).map_err(|_| 8u32)?;
    vspace::set_executable(root, U_RO_VA, false, map).map_err(|_| 9u32)?;
    RO_FRAME[task as usize].store(ro, Ordering::SeqCst);

    let kstack = prima_x86_64_kernel::user::task_kstack_top(task).ok_or(10u32)?;
    sched::set_root(task, root);
    sched::set_kstack_top(task, kstack);
    let mut frame = SretFrame::ZERO;
    frame.rip = U_CODE_VA;
    frame.rsp = U_STACK_VA + FRAME_SIZE - 8;
    frame.cs = USER_CS as u64;
    frame.ss = USER_DS as u64;
    frame.rflags = 0x2; // IF=0：探针不用时钟中断
    frame.rdi = cpu as u64;
    sched::set_frame(task, frame);
    Ok(())
}

fn setup_roots(offset: u64) -> Result<(), u32> {
    build_task(1, 0, offset)?;
    bootstrap::probe_ensure_process(1).map_err(|_| 11u32)?;
    if active() >= 2 {
        build_task(2, 1, offset)?;
        bootstrap::probe_ensure_process(2).map_err(|_| 12u32)?;
        // P5-3b-5：反向丢唤醒矩阵需要 task 2 持有目标 `Task(1)` 的发送凭据。
        bootstrap::probe_grant_reverse_send().map_err(|_| 22u32)?;
    }
    create_held(offset)
}

/// 用真实 `task_create_held` + `memseg_map` 建一个 Prepared 任务，管理器凭据交给 task 1；
/// 用户程序随后经 `SYS_TASK_START` 让内核做创建时放置。
fn create_held(offset: u64) -> Result<(), u32> {
    let rx = Rights::from_rights(&[Right::SegMapR, Right::SegMapX]);
    let rw = Rights::from_rights(&[Right::SegMapR, Right::SegMapW]);
    let code = bootstrap::memseg_create(1, 1, rx, offset).map_err(|_| 13u32)?;
    let req = bootstrap::TaskCreateRequest {
        code_seg_cap: code,
        code_offset: 0,
        code_pages: 1,
        load_base: HELD_CODE_VA,
        entry: HELD_CODE_VA,
        stack_top: HELD_STACK_VA + FRAME_SIZE,
        parent_ns_cap: bootstrap::NAMESPACE_CAP_HANDLE,
        root_rights: Rights::from_rights(&[Right::NsResolve]),
        initial_caps: [Handle::ZERO; 2],
        name: 0,
    };
    let parent_root = sched::root(1).ok_or(14u32)?;
    let made = bootstrap::task_create_held(1, &req, parent_root, offset).map_err(|_| 15u32)?;
    let stack = bootstrap::memseg_create(1, 1, rw, offset).map_err(|_| 16u32)?;
    bootstrap::memseg_map(
        1,
        stack,
        made.manager_cap,
        0,
        HELD_STACK_VA,
        1,
        rw,
        made.root_phys,
        offset,
    )
    .map_err(|_| 17u32)?;
    let map = |phys: u64| phys_to_virt(phys, offset);
    let pte = vspace::read_user_leaf(made.root_phys, HELD_CODE_VA, map).map_err(|_| 18u32)?;
    let frame = pte & 0x000f_ffff_ffff_f000;
    prima_x86_64_ostd::mm::write_bytes(phys_to_virt(frame, offset), &held_code());
    prima_x86_64_kernel::user::register_created_task(
        made.task_id,
        made.root_phys,
        HELD_CODE_VA,
        HELD_STACK_VA + FRAME_SIZE,
        made.self_cap.encode(),
        [0; 2],
        0,
    )
    .map_err(|_| 19u32)?;
    let data = DATA_FRAME[1].load(Ordering::SeqCst);
    if data == 0 {
        return Err(20u32);
    }
    prima_x86_64_ostd::mm::write_u64(
        phys_to_virt(data, offset) + HELD_CAP_OFF,
        made.manager_cap.encode(),
    );
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExitMode {
    Stop,
    Hold,
    Block,
}

/// STAB-1j/1k/1o：victim 报告进入 CPL3 后自旋（或先进入内核长路径）；exiter 调用
/// `SYS_PROCESS_EXIT`，若返回则上报 errno（负例先核对 EAGAIN、释放成员再重试一次）。
fn exit_code_bytes(mode: ExitMode) -> [u8; 256] {
    let mut out = [0u8; 256];
    let mut victim = Asm::new();
    victim.mov_rax(MAGIC_STOP_RUN);
    victim.xor_rdi();
    victim.int80();
    match mode {
        ExitMode::Stop => {}
        ExitMode::Hold => {
            victim.mov_rax(MAGIC_HOLD_KERNEL);
            victim.xor_rdi();
            victim.int80();
            victim.mov_rax(MAGIC_HOLD_BACK);
            victim.xor_rdi();
            victim.int80();
        }
        ExitMode::Block => {
            // 阻塞在 SYS_RECV：内核等待期间成员不在任何 CPU 上。
            victim.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
            victim.mov_rdi(STOP_STACK0_VA + FRAME_SIZE - 64);
            victim.xor_rsi();
            victim.int80();
            victim.mov_rax(MAGIC_BLOCK_BACK);
            victim.xor_rdi();
            victim.int80();
        }
    }
    victim.emit(&[0xEB, 0xFE]); // jmp $
    out[..victim.at].copy_from_slice(&victim.buf[..victim.at]);

    let mut exiter = Asm::new();
    exiter.mov_rax(prima_x86_64_kernel::syscall::SYS_PROCESS_EXIT);
    exiter.xor_rdi();
    exiter.int80();
    match mode {
        ExitMode::Hold => {
            // 第一次调用应返回 EAGAIN：上报并等 victim 回到 CPL3，成功则重试退出。
            exiter.emit(&[0x48, 0x89, 0xC7]); // mov rdi, rax（保留 errno）
            exiter.mov_rax(MAGIC_EXIT_AGAIN);
            exiter.int80();
            exiter.emit(&[0x48, 0x85, 0xC0]); // test rax, rax
            let to_fail = exiter.jne();
            exiter.mov_rax(prima_x86_64_kernel::syscall::SYS_PROCESS_EXIT);
            exiter.xor_rdi();
            exiter.int80();
            let fail = exiter.at;
            exiter.patch(to_fail, fail);
            exiter.emit(&[0x48, 0x89, 0xC7]); // mov rdi, rax
            exiter.mov_rax(MAGIC_ERR_FAIL);
            exiter.int80();
        }
        ExitMode::Block => {
            exiter.emit(&[0x48, 0x89, 0xC7]); // mov rdi, rax（保留 errno）
            exiter.mov_rax(MAGIC_BLK_FAIL);
            exiter.int80();
        }
        ExitMode::Stop => {
            exiter.emit(&[0x48, 0x89, 0xC7]); // mov rdi, rax（保留 errno）
            exiter.mov_rax(MAGIC_EXIT_FAIL);
            exiter.int80();
        }
    }
    // 失败上报后阻塞自己，使 BSP 空闲循环能打印见证并收尾；yield 会把本任务
    // 重新选回同一 CPU，仍占住执行权。
    exiter.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
    exiter.mov_rdi(STOP_STACK1_VA + FRAME_SIZE - 64);
    exiter.xor_rsi();
    exiter.int80();
    exiter.emit(&[0xEB, 0xFE]); // jmp $
    let at = STOP_EXITER_OFF as usize;
    out[at..at + exiter.at].copy_from_slice(&exiter.buf[..exiter.at]);
    out
}

/// STAB-1j/1k：建独立 root，leader（victim）与第二线程（exiter）共享之。
fn build_exit_group(offset: u64, mode: ExitMode) -> Result<(u32, u32), u32> {
    let source = prima_x86_64_kernel::user::kernel_root().ok_or(40u32)?;
    let root = frames::allocate_table_frame().map_err(|_| 41u32)?;
    let map = |phys: u64| phys_to_virt(phys, offset);
    vspace::clone_root(source, root, map);
    vspace::zero_slot(root, 24, map);

    let code = frames::allocate_table_frame().map_err(|_| 42u32)?;
    prima_x86_64_kernel::mem::zero_frame(code, offset);
    prima_x86_64_ostd::mm::write_bytes(phys_to_virt(code, offset), &exit_code_bytes(mode));
    vspace::map_4k(
        root,
        STOP_CODE_VA,
        map,
        alloc_frame,
        code,
        false,
        true,
        |_| {},
    )
    .map_err(|_| 43u32)?;

    for (va, step) in [(STOP_STACK0_VA, 44u32), (STOP_STACK1_VA, 45)] {
        let frame = frames::allocate_table_frame().map_err(|_| step)?;
        prima_x86_64_kernel::mem::zero_frame(frame, offset);
        vspace::map_4k(root, va, map, alloc_frame, frame, true, true, |_| {}).map_err(|_| step)?;
        vspace::set_executable(root, va, false, map).map_err(|_| step)?;
    }

    let victim_top = STOP_STACK0_VA + FRAME_SIZE - 8;
    let exiter_top = STOP_STACK1_VA + FRAME_SIZE - 8;
    let exiter_entry = STOP_CODE_VA + STOP_EXITER_OFF;
    // `thread_create` 只把线程挂到调用者 Process；先建 leader，再改挂为独立 Process，
    // 第二个线程随 leader 发布——两个成员最终分处 CPU1/CPU0。
    let leader = bootstrap::thread_create(1, STOP_CODE_VA, victim_top).map_err(|_| 46u32)?;
    bootstrap::probe_rehome_as_leader(leader).map_err(|_| 47u32)?;
    prima_x86_64_kernel::user::register_thread_task(leader, root, STOP_CODE_VA, victim_top, 0, 0)
        .map_err(|_| 48u32)?;
    let exiter = bootstrap::thread_create(leader, exiter_entry, exiter_top).map_err(|_| 49u32)?;
    prima_x86_64_kernel::user::register_thread_task(exiter, root, exiter_entry, exiter_top, 0, 0)
        .map_err(|_| 50u32)?;
    Ok((leader, exiter))
}

/// 新阶段复用已销毁的 Task id 时，清掉上一代的执行观察，避免静默期/唯一运行者
/// 误判。
fn reset_observation(task: u32) {
    if (task as usize) < MAX_TASKS {
        EXEC_CPU[task as usize].store(u32::MAX, Ordering::SeqCst);
    }
}

/// STAB-1j：发布 victim 到 CPU1，确认它已进入 CPL3，再把 exiter 发布到 CPU0。
fn start_exit() {
    EXIT_STARTED.store(true, Ordering::SeqCst);
    EXIT_START.store(tsc(), Ordering::SeqCst);
    let fail = |code: u32| {
        EXIT_CODE.store(code, Ordering::SeqCst);
        EXIT_FAIL.store(0x8000_0000 | code, Ordering::SeqCst);
        EXIT_DONE.store(true, Ordering::SeqCst);
    };
    let (leader, exiter) = match build_exit_group(PHYS.load(Ordering::SeqCst), ExitMode::Stop) {
        Ok(pair) => pair,
        Err(step) => return fail(step),
    };
    EXIT_LEADER.store(leader, Ordering::SeqCst);
    EXIT_EXITER.store(exiter, Ordering::SeqCst);
    reset_observation(leader);
    reset_observation(exiter);
    if sched::publish_placed(leader, 1).is_err() {
        return fail(0x100);
    }
    let start = tsc();
    while EXIT_VICTIM_CPU.load(Ordering::SeqCst) == u32::MAX {
        if elapsed(start) > BLOCKED_LIMIT {
            return fail(0x101);
        }
        core::hint::spin_loop();
    }
    if sched::publish_placed(exiter, 0).is_err() {
        fail(0x102);
    }
}

/// STAB-1j：CPU0 空闲循环推进组退出；完成条件为成员进程已拆除、CPU1 成员已停放且
/// 终止位已清。
fn check_exit() {
    if EXIT_FAIL.load(Ordering::SeqCst) != 0 {
        EXIT_DONE.store(true, Ordering::SeqCst);
        return;
    }
    let leader = EXIT_LEADER.load(Ordering::SeqCst);
    let exiter = EXIT_EXITER.load(Ordering::SeqCst);
    let victim_cpu = EXIT_VICTIM_CPU.load(Ordering::SeqCst);
    let stopped = victim_cpu != u32::MAX
        && prima_x86_64_kernel::diagnostics::member_stops(victim_cpu as usize) > 0;
    let gone = leader != 0 && bootstrap::process_members(leader).is_none();
    let parked = victim_cpu != u32::MAX
        && prima_x86_64_kernel::cpu::local::task_on(victim_cpu as usize) == 0;
    let cleared = exiter != 0
        && !prima_x86_64_kernel::diagnostics::is_terminating(leader)
        && !prima_x86_64_kernel::diagnostics::is_terminating(exiter);
    if gone
        && stopped
        && parked
        && cleared
        && sched::owner(leader).is_none()
        && sched::owner(exiter).is_none()
    {
        EXIT_STOPS.store(
            prima_x86_64_kernel::diagnostics::member_stops(victim_cpu as usize),
            Ordering::SeqCst,
        );
        EXIT_IDLE.store(u32::from(parked), Ordering::SeqCst);
        EXIT_DONE.store(true, Ordering::SeqCst);
        return;
    }
    if elapsed(EXIT_START.load(Ordering::SeqCst)) > EXIT_LIMIT {
        EXIT_CODE.store(0x103, Ordering::SeqCst);
        EXIT_FAIL.store(0x8000_0103, Ordering::SeqCst);
        EXIT_DONE.store(true, Ordering::SeqCst);
    }
}

/// STAB-1j：BSP 空闲循环入口——推进一次（启动或检查）。
pub fn advance_exit() {
    if !EXIT_STARTED.load(Ordering::SeqCst) {
        start_exit();
    } else if !EXIT_DONE.load(Ordering::SeqCst) {
        check_exit();
    }
}

/// STAB-1j：场景是否已收敛（成功或失败），BSP 据此决定收尾。
pub fn exit_ready() -> bool {
    EXIT_DONE.load(Ordering::SeqCst)
}

/// STAB-1j：跨 CPU 进程组退出的见证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitWitness {
    pub cpus: u32,
    pub online: u32,
    pub victim_cpu: u32,
    pub stopped: u32,
    pub victim_ran: u32,
    pub teardown: u32,
    pub cleared: u32,
    pub victim_idle: u32,
    pub failed: u32,
    pub code: u32,
}

impl ExitWitness {
    pub fn evidence_ok(&self) -> bool {
        self.cpus == 2
            && self.online >= 2
            && self.victim_cpu == 1
            && self.stopped >= 1
            && self.victim_ran == 1
            && self.teardown == 1
            && self.cleared == 1
            && self.victim_idle == 1
            && self.failed == 0
            && self.code == 0
    }
}

pub fn exit_witness() -> ExitWitness {
    let victim_cpu = EXIT_VICTIM_CPU.load(Ordering::SeqCst);
    let leader = EXIT_LEADER.load(Ordering::SeqCst);
    let exiter = EXIT_EXITER.load(Ordering::SeqCst);
    let ran = victim_cpu != u32::MAX;
    ExitWitness {
        cpus: active(),
        online: prima_x86_64_kernel::smp::online_mask().count_ones(),
        victim_cpu,
        stopped: if ran {
            EXIT_STOPS.load(Ordering::SeqCst)
        } else {
            0
        },
        victim_ran: u32::from(ran),
        teardown: u32::from(leader != 0 && bootstrap::process_members(leader).is_none()),
        cleared: u32::from(
            exiter != 0
                && !prima_x86_64_kernel::diagnostics::is_terminating(leader)
                && !prima_x86_64_kernel::diagnostics::is_terminating(exiter),
        ),
        victim_idle: EXIT_IDLE.load(Ordering::SeqCst),
        failed: EXIT_FAIL.load(Ordering::SeqCst),
        code: EXIT_CODE.load(Ordering::SeqCst),
    }
}

/// STAB-1k：发布进入内核长路径的 victim 到 CPU1；等它确实停在内核里，再发布 exiter。
fn start_err() {
    ERR_STARTED.store(true, Ordering::SeqCst);
    ERR_START.store(tsc(), Ordering::SeqCst);
    let fail = |code: u32| {
        ERR_CODE.store(code, Ordering::SeqCst);
        ERR_FAIL.store(0x8000_0000 | code, Ordering::SeqCst);
        ERR_DONE.store(true, Ordering::SeqCst);
    };
    let (leader, exiter) = match build_exit_group(PHYS.load(Ordering::SeqCst), ExitMode::Hold) {
        Ok(pair) => pair,
        Err(step) => return fail(step),
    };
    ERR_LEADER.store(leader, Ordering::SeqCst);
    ERR_EXITER.store(exiter, Ordering::SeqCst);
    reset_observation(leader);
    reset_observation(exiter);
    if sched::publish_placed(leader, 1).is_err() {
        return fail(0x200);
    }
    let start = tsc();
    while ERR_VICTIM_CPU.load(Ordering::SeqCst) == u32::MAX
        || VICTIM_IN_HOLD.load(Ordering::SeqCst) == 0
    {
        if elapsed(start) > BLOCKED_LIMIT {
            return fail(0x201);
        }
        core::hint::spin_loop();
    }
    if sched::publish_placed(exiter, 0).is_err() {
        fail(0x202);
    }
}

/// STAB-1k：完成条件——EAGAIN 已核对、victim 已从内核长路径返回 CPL3、随后被停、
/// 进程已拆除且终止位已清。
fn check_err() {
    if ERR_FAIL.load(Ordering::SeqCst) != 0 {
        ERR_DONE.store(true, Ordering::SeqCst);
        return;
    }
    let leader = ERR_LEADER.load(Ordering::SeqCst);
    let exiter = ERR_EXITER.load(Ordering::SeqCst);
    let victim_cpu = ERR_VICTIM_CPU.load(Ordering::SeqCst);
    let stopped = victim_cpu != u32::MAX
        && prima_x86_64_kernel::diagnostics::member_stops(victim_cpu as usize) > 0;
    let gone = leader != 0 && bootstrap::process_members(leader).is_none();
    let parked = victim_cpu != u32::MAX
        && prima_x86_64_kernel::cpu::local::task_on(victim_cpu as usize) == 0;
    let cleared = exiter != 0
        && !prima_x86_64_kernel::diagnostics::is_terminating(leader)
        && !prima_x86_64_kernel::diagnostics::is_terminating(exiter);
    if EAGAIN_SEEN.load(Ordering::SeqCst) == 1
        && VICTIM_BACK.load(Ordering::SeqCst) == 1
        && gone
        && stopped
        && parked
        && cleared
        && sched::owner(leader).is_none()
        && sched::owner(exiter).is_none()
    {
        let total = prima_x86_64_kernel::diagnostics::member_stops(victim_cpu as usize);
        ERR_STOPS.store(
            total.saturating_sub(EXIT_STOPS.load(Ordering::SeqCst)),
            Ordering::SeqCst,
        );
        ERR_IDLE.store(u32::from(parked), Ordering::SeqCst);
        ERR_DONE.store(true, Ordering::SeqCst);
        return;
    }
    if elapsed(ERR_START.load(Ordering::SeqCst)) > HOLD_LIMIT {
        ERR_CODE.store(0x203, Ordering::SeqCst);
        ERR_FAIL.store(0x8000_0203, Ordering::SeqCst);
        ERR_DONE.store(true, Ordering::SeqCst);
    }
}

/// STAB-1k：BSP 空闲循环在正例收敛后推进负例（正例失败则跳过）。
pub fn advance_stopperr() {
    if !exit_ready() || EXIT_FAIL.load(Ordering::SeqCst) != 0 {
        return;
    }
    if !ERR_STARTED.load(Ordering::SeqCst) {
        start_err();
    } else if !ERR_DONE.load(Ordering::SeqCst) {
        check_err();
    }
}

/// STAB-1k：负例是否已收敛；正例失败时视为跳过。
pub fn stopperr_ready() -> bool {
    EXIT_FAIL.load(Ordering::SeqCst) != 0 || ERR_DONE.load(Ordering::SeqCst)
}

/// STAB-1k：屏障超时负例的见证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopperrWitness {
    pub cpus: u32,
    pub online: u32,
    pub victim_cpu: u32,
    pub eagain: u32,
    pub held: u32,
    pub back: u32,
    pub stopped: u32,
    pub teardown: u32,
    pub cleared: u32,
    pub victim_idle: u32,
    pub failed: u32,
    pub code: u32,
    /// DG-1：停核等待在已校准时间源下运行（物理截止已启用）。
    pub deadline: u32,
}

impl StopperrWitness {
    pub fn evidence_ok(&self) -> bool {
        self.cpus == 2
            && self.online >= 2
            && self.victim_cpu == 1
            && self.eagain == 1
            && self.deadline == 1
            && self.held == 1
            && self.back == 1
            && self.stopped >= 1
            && self.teardown == 1
            && self.cleared == 1
            && self.victim_idle == 1
            && self.failed == 0
    }
}

pub fn stopperr_witness() -> StopperrWitness {
    let victim_cpu = ERR_VICTIM_CPU.load(Ordering::SeqCst);
    let leader = ERR_LEADER.load(Ordering::SeqCst);
    let exiter = ERR_EXITER.load(Ordering::SeqCst);
    let ran = victim_cpu != u32::MAX;
    StopperrWitness {
        cpus: active(),
        online: prima_x86_64_kernel::smp::online_mask().count_ones(),
        victim_cpu,
        eagain: EAGAIN_SEEN.load(Ordering::SeqCst),
        held: VICTIM_IN_HOLD.load(Ordering::SeqCst),
        back: VICTIM_BACK.load(Ordering::SeqCst),
        stopped: if ran {
            ERR_STOPS.load(Ordering::SeqCst)
        } else {
            0
        },
        teardown: u32::from(leader != 0 && bootstrap::process_members(leader).is_none()),
        cleared: u32::from(
            exiter != 0
                && !prima_x86_64_kernel::diagnostics::is_terminating(leader)
                && !prima_x86_64_kernel::diagnostics::is_terminating(exiter),
        ),
        victim_idle: ERR_IDLE.load(Ordering::SeqCst),
        failed: ERR_FAIL.load(Ordering::SeqCst),
        code: ERR_CODE.load(Ordering::SeqCst),
        deadline: u32::from(prima_x86_64_kernel::time::calibrated()),
    }
}

/// STAB-1n：终止位门控。标记后发布必须失败、目标不得执行；清位后同一目标
/// 正常跑起来（控制组）。随后对运行中的目标置位并尝试唤醒，队列不得增长。
fn start_termgate() {
    TERM_STARTED.store(true, Ordering::SeqCst);
    let fail = |code: u32| {
        TERM_CODE.store(code, Ordering::SeqCst);
        TERM_FAIL.store(0x8000_0000 | code, Ordering::SeqCst);
        TERM_DONE.store(true, Ordering::SeqCst);
    };
    let (leader, exiter) = match build_exit_group(PHYS.load(Ordering::SeqCst), ExitMode::Stop) {
        Ok(pair) => pair,
        Err(step) => return fail(step),
    };
    TERM_LEADER.store(leader, Ordering::SeqCst);
    reset_observation(leader);
    reset_observation(exiter);
    let mask = (1u32 << leader) | (1u32 << exiter);
    prima_x86_64_kernel::diagnostics::mark_terminating(mask);
    if sched::publish_placed(leader, 1).is_ok() {
        return fail(1);
    }
    TERM_PLACE_REJECTED.store(1, Ordering::SeqCst);
    let mut quiet = true;
    for _ in 0..1_000_000 {
        if prima_x86_64_kernel::cpu::local::task_on(1) != 0
            || EXEC_CPU[leader as usize].load(Ordering::SeqCst) != u32::MAX
        {
            quiet = false;
        }
        core::hint::spin_loop();
    }
    if !quiet {
        return fail(2);
    }
    TERM_NOT_RUN.store(1, Ordering::SeqCst);
    prima_x86_64_kernel::diagnostics::clear_terminating(mask);
    if sched::publish_placed(leader, 1).is_err() {
        return fail(3);
    }
    let start = tsc();
    while EXEC_CPU[leader as usize].load(Ordering::SeqCst) == u32::MAX {
        if elapsed(start) > BLOCKED_LIMIT {
            return fail(4);
        }
        core::hint::spin_loop();
    }
    TERM_CONTROL.store(1, Ordering::SeqCst);
    // 目标此刻在 CPU1 运行（owner 已置、不在队列）；置位后唤醒不得入队。
    prima_x86_64_kernel::diagnostics::mark_terminating(mask);
    let before = sched::queue_lengths()[1];
    sched::wake_enqueue(leader);
    let after = sched::queue_lengths()[1];
    if before != after {
        return fail(5);
    }
    TERM_WAKE_SKIP.store(1, Ordering::SeqCst);
    prima_x86_64_kernel::diagnostics::clear_terminating(mask);
    TERM_DONE.store(true, Ordering::SeqCst);
}

/// STAB-1n：在前两阶段收敛后推进终止门控（任一前阶段失败则跳过）。
pub fn advance_termgate() {
    if !blkexit_ready()
        || EXIT_FAIL.load(Ordering::SeqCst) != 0
        || ERR_FAIL.load(Ordering::SeqCst) != 0
        || BLK_FAIL.load(Ordering::SeqCst) != 0
    {
        return;
    }
    if !TERM_STARTED.load(Ordering::SeqCst) {
        start_termgate();
    }
}

/// STAB-1n：终止门控是否已收敛；前阶段失败时视为跳过。
pub fn termgate_ready() -> bool {
    EXIT_FAIL.load(Ordering::SeqCst) != 0
        || ERR_FAIL.load(Ordering::SeqCst) != 0
        || BLK_FAIL.load(Ordering::SeqCst) != 0
        || TERM_DONE.load(Ordering::SeqCst)
}

/// STAB-1n：终止位门控的见证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermGateWitness {
    pub cpus: u32,
    pub online: u32,
    pub victim_cpu: u32,
    pub place_rejected: u32,
    pub not_run: u32,
    pub control: u32,
    pub wake_skip: u32,
    pub failed: u32,
    pub code: u32,
}

impl TermGateWitness {
    pub fn evidence_ok(&self) -> bool {
        self.cpus == 2
            && self.online >= 2
            && self.victim_cpu == 1
            && self.place_rejected == 1
            && self.not_run == 1
            && self.control == 1
            && self.wake_skip == 1
            && self.failed == 0
    }
}

pub fn termgate_witness() -> TermGateWitness {
    TermGateWitness {
        cpus: active(),
        online: prima_x86_64_kernel::smp::online_mask().count_ones(),
        victim_cpu: TERM_VICTIM_CPU.load(Ordering::SeqCst),
        place_rejected: TERM_PLACE_REJECTED.load(Ordering::SeqCst),
        not_run: TERM_NOT_RUN.load(Ordering::SeqCst),
        control: TERM_CONTROL.load(Ordering::SeqCst),
        wake_skip: TERM_WAKE_SKIP.load(Ordering::SeqCst),
        failed: TERM_FAIL.load(Ordering::SeqCst),
        code: TERM_CODE.load(Ordering::SeqCst),
    }
}

/// STAB-1o：exiter 收到意外返回时记录。
fn blk_fail(errno: u64) -> u64 {
    BLK_CODE.store(errno as u32, Ordering::SeqCst);
    BLK_FAIL.store(1, Ordering::SeqCst);
    0
}

/// STAB-1o：发布阻塞在内核等待的 leader，确认其进入 BlockedRecv 后再发布 exiter。
fn start_blkexit() {
    BLK_STARTED.store(true, Ordering::SeqCst);
    BLK_START.store(tsc(), Ordering::SeqCst);
    let fail = |code: u32| {
        BLK_CODE.store(code, Ordering::SeqCst);
        BLK_FAIL.store(0x8000_0000 | code, Ordering::SeqCst);
        BLK_DONE.store(true, Ordering::SeqCst);
    };
    let (leader, exiter) = match build_exit_group(PHYS.load(Ordering::SeqCst), ExitMode::Block) {
        Ok(pair) => pair,
        Err(step) => return fail(step),
    };
    BLK_LEADER.store(leader, Ordering::SeqCst);
    BLK_EXITER.store(exiter, Ordering::SeqCst);
    reset_observation(leader);
    reset_observation(exiter);
    if sched::publish_placed(leader, 1).is_err() {
        return fail(0x300);
    }
    let start = tsc();
    while BLK_VICTIM_CPU.load(Ordering::SeqCst) == u32::MAX
        || bootstrap::task_status(leader) != Some(bootstrap::TaskStatus::BlockedRecv)
    {
        if elapsed(start) > BLOCKED_LIMIT {
            return fail(0x301);
        }
        core::hint::spin_loop();
    }
    BLK_BLOCKED.store(1, Ordering::SeqCst);
    if sched::publish_placed(exiter, 0).is_err() {
        fail(0x302);
    }
}

/// STAB-1o：成员已在 CPU1 阻塞；退出必须拆除它且不得恢复执行。
fn check_blkexit() {
    if BLK_FAIL.load(Ordering::SeqCst) != 0 {
        BLK_DONE.store(true, Ordering::SeqCst);
        return;
    }
    let leader = BLK_LEADER.load(Ordering::SeqCst);
    let exiter = BLK_EXITER.load(Ordering::SeqCst);
    let gone = leader != 0 && bootstrap::process_members(leader).is_none();
    let cleared = exiter != 0
        && !prima_x86_64_kernel::diagnostics::is_terminating(leader)
        && !prima_x86_64_kernel::diagnostics::is_terminating(exiter);
    if gone
        && cleared
        && BLK_RESUMED.load(Ordering::SeqCst) == 0
        && sched::owner(leader).is_none()
        && sched::owner(exiter).is_none()
    {
        BLK_IDLE.store(
            u32::from(prima_x86_64_kernel::cpu::local::task_on(1) == 0),
            Ordering::SeqCst,
        );
        BLK_DONE.store(true, Ordering::SeqCst);
        return;
    }
    if elapsed(BLK_START.load(Ordering::SeqCst)) > EXIT_LIMIT {
        BLK_CODE.store(0x303, Ordering::SeqCst);
        BLK_FAIL.store(0x8000_0303, Ordering::SeqCst);
        BLK_DONE.store(true, Ordering::SeqCst);
    }
}

/// STAB-1o：在超时负例收敛后推进阻塞成员退出（任一前阶段失败则跳过）。
pub fn advance_blkexit() {
    if !stopperr_ready()
        || EXIT_FAIL.load(Ordering::SeqCst) != 0
        || ERR_FAIL.load(Ordering::SeqCst) != 0
    {
        return;
    }
    if !BLK_STARTED.load(Ordering::SeqCst) {
        start_blkexit();
    } else if !BLK_DONE.load(Ordering::SeqCst) {
        check_blkexit();
    }
}

/// STAB-1o：阻塞成员退出是否已收敛；前阶段失败时视为跳过。
pub fn blkexit_ready() -> bool {
    EXIT_FAIL.load(Ordering::SeqCst) != 0
        || ERR_FAIL.load(Ordering::SeqCst) != 0
        || BLK_DONE.load(Ordering::SeqCst)
}

/// STAB-1o：阻塞成员退出的见证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlkExitWitness {
    pub cpus: u32,
    pub online: u32,
    pub victim_cpu: u32,
    pub blocked: u32,
    pub teardown: u32,
    pub cleared: u32,
    pub victim_idle: u32,
    pub not_resumed: u32,
    pub failed: u32,
    pub code: u32,
}

impl BlkExitWitness {
    pub fn evidence_ok(&self) -> bool {
        self.cpus == 2
            && self.online >= 2
            && self.victim_cpu == 1
            && self.blocked == 1
            && self.teardown == 1
            && self.cleared == 1
            && self.victim_idle == 1
            && self.not_resumed == 1
            && self.failed == 0
    }
}

pub fn blkexit_witness() -> BlkExitWitness {
    let leader = BLK_LEADER.load(Ordering::SeqCst);
    let exiter = BLK_EXITER.load(Ordering::SeqCst);
    let victim_cpu = BLK_VICTIM_CPU.load(Ordering::SeqCst);
    BlkExitWitness {
        cpus: active(),
        online: prima_x86_64_kernel::smp::online_mask().count_ones(),
        victim_cpu,
        blocked: BLK_BLOCKED.load(Ordering::SeqCst),
        teardown: u32::from(leader != 0 && bootstrap::process_members(leader).is_none()),
        cleared: u32::from(
            exiter != 0
                && !prima_x86_64_kernel::diagnostics::is_terminating(leader)
                && !prima_x86_64_kernel::diagnostics::is_terminating(exiter),
        ),
        victim_idle: BLK_IDLE.load(Ordering::SeqCst),
        not_resumed: u32::from(BLK_RESUMED.load(Ordering::SeqCst) == 0),
        failed: BLK_FAIL.load(Ordering::SeqCst),
        code: BLK_CODE.load(Ordering::SeqCst),
    }
}

/// 记录已上线的 AP 数（main 在 `start_aps` 成功后调用）。
pub fn note_aps(aps: u32) {
    APS.store(aps, Ordering::SeqCst);
}

/// BSP 的启动入口：发布两个真实任务后进入本 CPU 调度循环（不返回）。
pub fn setup_and_enter(offset: u64) -> ! {
    PHYS.store(offset, Ordering::SeqCst);
    let online = APS.load(Ordering::SeqCst) + 1;
    ACTIVE.store(online.min(PARTICIPANTS as u32), Ordering::SeqCst);
    entry::set_fast_syscall_handler(prima_x86_64_kernel::syscall::handle_fast);
    install_handlers();
    if let Err(step) = setup_roots(offset) {
        SETUP_STEP.store(step, Ordering::SeqCst);
        finalize()
    }
    if sched::publish_placed(1, 0).is_err() {
        SETUP_STEP.store(20, Ordering::SeqCst);
        finalize()
    }
    if active() >= 2 && sched::publish_placed(2, 1).is_err() {
        SETUP_STEP.store(21, Ordering::SeqCst);
        finalize()
    }
    entry::enable_gs_swap();
    START.store(tsc(), Ordering::SeqCst);
    GO.store(true, Ordering::SeqCst);
    sched::idle_for(prima_x86_64_kernel::cpu::local::BSP)
}

/// AP 的调度入口：等待 BSP 发布后只消费本 CPU 队列（不返回）。
pub fn ap_enter(cpu: usize) -> ! {
    note_stage(cpu, 1);
    // 本片只有 CPU0/CPU1 承载负载；其余 AP 在线后立即停放，不参与调度。
    if cpu >= PARTICIPANTS {
        loop {
            prima_x86_64_ostd::arch::hlt();
        }
    }
    while !GO.load(Ordering::SeqCst) {
        SPIN[cpu].fetch_add(1, Ordering::SeqCst);
        core::hint::spin_loop();
    }
    note_stage(cpu, 2);
    sched::idle_for(cpu)
}

/// 全部活动 CPU 的根任务都已完成（由 `DONE` 位图判定）。
pub fn complete() -> bool {
    let mask = (1u32 << active()) - 1;
    DONE.load(Ordering::SeqCst) & mask == mask
}

/// BSP 空闲循环的看门狗。
pub fn tick(cpu: usize) {
    if cpu != prima_x86_64_kernel::cpu::local::BSP {
        return;
    }
    let start = START.load(Ordering::SeqCst);
    if start != 0 && elapsed(start) > WATCHDOG_LIMIT && !complete() {
        TIMED_OUT.store(true, Ordering::SeqCst);
        finalize()
    }
}

/// 收尾是否由看门狗触发（供 BSP 输出失败原因）。
pub fn timed_out() -> bool {
    TIMED_OUT.load(Ordering::SeqCst)
}

/// 构建失败步骤码（0 = 未失败）。
pub fn setup_step() -> u32 {
    SETUP_STEP.load(Ordering::SeqCst)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedWitness {
    pub cpus: u32,
    pub online: u32,
    pub place_ok: u32,
    pub single_ok: u32,
    pub queues_ok: u32,
    pub barrier_ok: u32,
    pub wake_ok: u32,
    pub fork_ok: u32,
    pub child_ok: u32,
    pub nested_ok: u32,
    pub launch_ok: u32,
    pub prepared_ok: u32,
    pub thread_ok: u32,
    pub exec_ok: u32,
    pub lost_ok: u32,
    pub reverse_ok: u32,
    pub forkexec_ok: u32,
    pub post_ok: u32,
    /// 每个 CPU 上 exec 后再次 fork 的父与子都返回并报告。
    pub refork_ok: u32,
}

impl SchedWitness {
    pub fn evidence_ok(&self) -> bool {
        self.cpus >= 1
            && self.online >= self.cpus
            && self.place_ok == self.cpus
            && self.single_ok == self.cpus
            && self.queues_ok == self.cpus
            && self.barrier_ok == self.cpus
            && self.wake_ok == self.cpus
            && self.fork_ok == self.cpus
            && self.child_ok == self.cpus
            && self.nested_ok == self.cpus
            && self.launch_ok == 1
            && self.prepared_ok == self.cpus
            && self.thread_ok == self.cpus
            && self.exec_ok == self.cpus
            && self.lost_ok == self.cpus
            && self.reverse_ok == self.cpus
            && self.forkexec_ok == self.cpus
            && self.post_ok == self.cpus
            && self.refork_ok == self.cpus
    }
}

pub fn witness() -> SchedWitness {
    let cpus = active();
    let (_, _, _, violations, _) = sched::queue_stats();
    let mut witness = SchedWitness {
        cpus,
        online: prima_x86_64_kernel::smp::online_mask().count_ones(),
        place_ok: 0,
        single_ok: cpus.saturating_sub(violations + EXEC_SPLIT.load(Ordering::SeqCst)),
        queues_ok: 0,
        barrier_ok: 0,
        wake_ok: 0,
        fork_ok: 0,
        child_ok: 0,
        nested_ok: 0,
        launch_ok: LAUNCH_OK.load(Ordering::SeqCst),
        prepared_ok: 0,
        thread_ok: 0,
        exec_ok: 0,
        lost_ok: 0,
        reverse_ok: 0,
        forkexec_ok: 0,
        post_ok: 0,
        refork_ok: 0,
    };
    for cpu in 0..cpus as usize {
        let task = cpu as u32 + 1;
        let placed = sched::owner(task) == Some(cpu)
            && EXEC_CPU[task as usize].load(Ordering::SeqCst) == cpu as u32;
        witness.place_ok += u32::from(placed);
        let (enq, deq) = sched::queue_cpu_stats(cpu);
        witness.queues_ok += u32::from(enq > 0 && deq > 0);
        witness.barrier_ok += BARRIER_OK[cpu].load(Ordering::SeqCst);
        witness.wake_ok += WAKE_OK[cpu].load(Ordering::SeqCst);
        witness.fork_ok += FORK_OK[cpu].load(Ordering::SeqCst);
        witness.child_ok += CHILD_OK[cpu].load(Ordering::SeqCst);
        witness.nested_ok += NESTED_OK[cpu].load(Ordering::SeqCst);
        witness.prepared_ok += PREP_OK[cpu].load(Ordering::SeqCst);
        witness.thread_ok += THREAD_OK[cpu].load(Ordering::SeqCst);
        witness.exec_ok += EXEC_OK[cpu].load(Ordering::SeqCst);
        witness.lost_ok += LOST_OK[cpu].load(Ordering::SeqCst);
        witness.reverse_ok += REV_OK[cpu].load(Ordering::SeqCst);
        witness.forkexec_ok += FORK_EXEC_OK[cpu].load(Ordering::SeqCst);
        let refork =
            EF_PARENT[cpu].load(Ordering::SeqCst) > 0 && EF_CHILD[cpu].load(Ordering::SeqCst) > 0;
        witness.refork_ok += u32::from(refork);
        witness.post_ok += POST_OK[cpu].load(Ordering::SeqCst);
    }
    witness
}

#[derive(Clone, Copy)]
pub struct Progress {
    pub done: u32,
    pub arrived: u32,
    pub barrier: [u32; MAX_CPUS],
    pub wake: [u32; MAX_CPUS],
    pub fork: [u32; MAX_CPUS],
    pub child: [u32; MAX_CPUS],
    pub nested: [u32; MAX_CPUS],
    pub prepared: [u32; MAX_CPUS],
    pub thread: [u32; MAX_CPUS],
    pub exec: [u32; MAX_CPUS],
    pub lost: [u32; MAX_CPUS],
    pub reverse: [u32; MAX_CPUS],
    pub forkexec: [u32; MAX_CPUS],
    pub fe_code: [u32; MAX_CPUS],
    pub post: [u32; MAX_CPUS],
    pub launch: u32,
    pub exec_arrived: u32,
    pub held_owner: u32,
    pub held_task: u32,
    pub queues: [u8; MAX_CPUS],
    pub park_failed: u32,
    pub setup_step: u32,
    pub stage: [u32; MAX_CPUS],
    pub stage_task: [u32; MAX_CPUS],
    pub sched_err: [u32; MAX_CPUS],
    pub resumes: [u32; MAX_CPUS],
    pub fork_raw: [u64; MAX_CPUS],
    pub spin: [u32; MAX_CPUS],
    pub exc: [u64; MAX_CPUS],
    pub exc_rip: [u64; MAX_CPUS],
    pub ap_entries: [u32; MAX_CPUS],
    pub ap_last_index: [u32; MAX_CPUS],
    pub go: bool,
}

pub fn progress() -> Progress {
    Progress {
        done: DONE.load(Ordering::SeqCst),
        arrived: ARRIVED.load(Ordering::SeqCst),
        barrier: core::array::from_fn(|cpu| BARRIER_OK[cpu].load(Ordering::SeqCst)),
        wake: core::array::from_fn(|cpu| WAKE_OK[cpu].load(Ordering::SeqCst)),
        fork: core::array::from_fn(|cpu| FORK_OK[cpu].load(Ordering::SeqCst)),
        child: core::array::from_fn(|cpu| CHILD_OK[cpu].load(Ordering::SeqCst)),
        nested: core::array::from_fn(|cpu| NESTED_OK[cpu].load(Ordering::SeqCst)),
        prepared: core::array::from_fn(|cpu| PREP_OK[cpu].load(Ordering::SeqCst)),
        thread: core::array::from_fn(|cpu| THREAD_OK[cpu].load(Ordering::SeqCst)),
        exec: core::array::from_fn(|cpu| EXEC_OK[cpu].load(Ordering::SeqCst)),
        lost: core::array::from_fn(|cpu| LOST_OK[cpu].load(Ordering::SeqCst)),
        reverse: core::array::from_fn(|cpu| REV_OK[cpu].load(Ordering::SeqCst)),
        forkexec: core::array::from_fn(|cpu| FORK_EXEC_OK[cpu].load(Ordering::SeqCst)),
        fe_code: core::array::from_fn(|cpu| FE_CODE[cpu].load(Ordering::SeqCst)),
        post: core::array::from_fn(|cpu| POST_OK[cpu].load(Ordering::SeqCst)),
        launch: LAUNCH_OK.load(Ordering::SeqCst),
        exec_arrived: EXEC_ARRIVED.load(Ordering::SeqCst),
        held_owner: HELD_OWNER.load(Ordering::SeqCst),
        held_task: HELD_TASK.load(Ordering::SeqCst),
        queues: sched::queue_lengths(),
        park_failed: PARK_FAILED.load(Ordering::SeqCst),
        setup_step: SETUP_STEP.load(Ordering::SeqCst),
        stage: core::array::from_fn(|cpu| STAGE[cpu].load(Ordering::SeqCst)),
        stage_task: core::array::from_fn(|cpu| STAGE_TASK[cpu].load(Ordering::SeqCst)),
        sched_err: core::array::from_fn(|cpu| SCHED_ERR[cpu].load(Ordering::SeqCst)),
        resumes: core::array::from_fn(|cpu| RESUMES[cpu].load(Ordering::SeqCst)),
        fork_raw: core::array::from_fn(|cpu| FORK_RAW[cpu].load(Ordering::SeqCst)),
        spin: core::array::from_fn(|cpu| SPIN[cpu].load(Ordering::SeqCst)),
        exc: core::array::from_fn(|cpu| EXC[cpu].load(Ordering::SeqCst)),
        exc_rip: core::array::from_fn(|cpu| EXC_RIP[cpu].load(Ordering::SeqCst)),
        ap_entries: core::array::from_fn(|cpu| AP_ENTRIES[cpu].load(Ordering::SeqCst)),
        ap_last_index: core::array::from_fn(|cpu| AP_LAST_INDEX[cpu].load(Ordering::SeqCst)),
        go: GO.load(Ordering::SeqCst),
    }
}

/// BSP 收尾：交给 `prima-x86_64-ostd` 已登记的收尾回调（二进制侧负责打印与退出）。
pub fn finalize() -> ! {
    entry::finish_now(prima_x86_64_kernel::cpu::local::BSP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_code_encodes_relative_branches_inside_the_buffer() {
        let code = user_code();
        assert!(code[..].iter().any(|byte| *byte == 0xCD));
        // 所有 rel32 目标都落在缓冲区内（越界即机器码生成错误）。
        let mut at = 0;
        while at + 5 < BUF_LEN {
            let rel = if code[at] == 0xE9 {
                Some(at + 1)
            } else if code[at] == 0x0F && matches!(code[at + 1], 0x84 | 0x85 | 0x82) {
                Some(at + 2)
            } else {
                None
            };
            if let Some(rel_at) = rel {
                let rel = i32::from_le_bytes(code[rel_at..rel_at + 4].try_into().unwrap());
                let target = (rel_at + 4) as i64 + rel as i64;
                assert!(
                    target >= 0 && target < BUF_LEN as i64,
                    "branch target {}",
                    target
                );
                at = rel_at + 4;
                continue;
            }
            at += 1;
        }
    }

    #[test]
    fn exec_image_is_a_single_loadable_segment_with_entry_inside() {
        let (image, len) = exec_elf();
        assert!(len < 2048);
        let plan = prima_x86_64_kernel::exec::plan(&image[..len]).expect("probe ELF is loadable");
        assert_eq!(plan.count, 1);
        assert_eq!(plan.entry, EXEC_IMAGE_VA + 120);
        let part = plan.segments[0].unwrap();
        assert!(plan.entry >= part.vaddr && plan.entry < part.vaddr + part.memsz);
        assert!(part.executable && !part.writable);
    }

    #[test]
    fn child_exec_image_is_a_loadable_segment_at_its_own_root_slot() {
        let (image, len) = child_exec_elf();
        let plan = prima_x86_64_kernel::exec::plan(&image[..len]).expect("child ELF is loadable");
        assert_eq!(plan.count, 1);
        assert_eq!(plan.entry, EXEC_CHILD_VA + 120);
        let part = plan.segments[0].unwrap();
        assert_eq!(part.vaddr, EXEC_CHILD_VA);
        assert!(part.executable && !part.writable);
    }

    /// 父 ELF 与子 ELF 必须落在同一数据页的不同区间。
    #[test]
    fn parent_and_child_images_fit_the_probe_data_page() {
        let (_, len) = exec_elf();
        let (_, child_len) = child_exec_elf();
        assert!(ELF_IMAGE_OFF + len as u64 <= CHILD_ELF_DATA_OFF as u64);
        assert!(CHILD_ELF_DATA_OFF as u64 + child_len as u64 <= FRAME_SIZE);
    }

    /// STAB-1j/1k：victim 与 exiter 的机器码必须完整落在各自槽位（各含 `int 0x80`）。
    #[test]
    fn exit_code_keeps_victim_and_exiter_apart() {
        let off = STOP_EXITER_OFF as usize;
        for (mode, victim_ints, exiter_ints) in [
            (ExitMode::Stop, 1, 2),
            (ExitMode::Hold, 3, 4),
            (ExitMode::Block, 3, 2),
        ] {
            let code = exit_code_bytes(mode);
            assert_eq!(
                code[..off]
                    .windows(2)
                    .filter(|op| *op == [0xCD, 0x80])
                    .count(),
                victim_ints
            );
            assert_eq!(
                code[off..]
                    .windows(2)
                    .filter(|op| *op == [0xCD, 0x80])
                    .count(),
                exiter_ints + 1 // SYS_RECV parks the exiter after a failure report.
            );
            let mut park = Asm::new();
            park.mov_rax(prima_x86_64_kernel::syscall::SYS_RECV);
            park.mov_rdi(STOP_STACK1_VA + FRAME_SIZE - 64);
            park.xor_rsi();
            park.int80();
            park.emit(&[0xEB, 0xFE]);
            let end = code.iter().rposition(|byte| *byte != 0).unwrap() + 1;
            assert!(code[off..end].ends_with(&park.buf[..park.at]));
        }
    }

    #[test]
    fn witness_requires_every_count_to_match_active_cpus() {
        let base = SchedWitness {
            cpus: 2,
            online: 2,
            place_ok: 2,
            single_ok: 2,
            queues_ok: 2,
            barrier_ok: 2,
            wake_ok: 2,
            fork_ok: 2,
            child_ok: 2,
            nested_ok: 2,
            launch_ok: 1,
            prepared_ok: 2,
            thread_ok: 2,
            exec_ok: 2,
            lost_ok: 2,
            reverse_ok: 2,
            forkexec_ok: 2,
            post_ok: 2,
            refork_ok: 2,
        };
        assert!(base.evidence_ok());
        assert!(
            !SchedWitness {
                refork_ok: 1,
                ..base
            }
            .evidence_ok()
        );
        assert!(
            !SchedWitness {
                nested_ok: 1,
                ..base
            }
            .evidence_ok()
        );
        assert!(!SchedWitness { exec_ok: 1, ..base }.evidence_ok());
        assert!(
            !SchedWitness {
                reverse_ok: 1,
                ..base
            }
            .evidence_ok()
        );
        assert!(
            !SchedWitness {
                forkexec_ok: 1,
                ..base
            }
            .evidence_ok()
        );
        assert!(!SchedWitness { post_ok: 1, ..base }.evidence_ok());
        assert!(
            !SchedWitness {
                launch_ok: 0,
                ..base
            }
            .evidence_ok()
        );
        assert!(
            !SchedWitness {
                single_ok: 1,
                ..base
            }
            .evidence_ok()
        );
    }
}

/// The BSP advances the exit cases only after all initial rounds have completed.
pub(crate) fn poll() {
    if !complete() {
        return;
    }
    advance_exit();
    advance_stopperr();
    advance_blkexit();
    advance_termgate();
    if exit_ready() && stopperr_ready() && blkexit_ready() && termgate_ready() {
        finalize();
    }
}
