//! 切片 O：PIT 时钟抢占 —— 真实 8259 PIC + 8254 PIT 在 CPL3 抢占两个任务。
//!
//! 与既有协作式调度（`SYS_YIELD`）不同，本模块的切换**不由任务主动发起**：8254 通道 0
//! 周期性拉高 IRQ0，8259 主片把其中继到 IDT vector 32，裸入口 [`timer_entry`] 保存被中断
//! 任务的完整用户上下文（布局同 `syscall_entry` 的 15-GPR 保存块 + 5-qword 硬件帧，无
//! error code），由 [`preempt_tick`] 发 EOI、把当前任务置回 Ready、`sched::switch_to` 到
//! 下一任务。切换时 `sched::resume` 写目标任务 CR3 与 `TSS.rsp0`，故两任务各有独立地址
//! 空间与内核栈。
//!
//! **只在 CPL3 抢占：** 内核 idle 允许 IRQ0 唤醒物理期限等待者，然后返回原 idle 帧。
//! 后台计时不执行抢占见证的任务轮转，也不推进 COSIR 抽象 Timer 时钟。
//!
//! **范围边界：** 单核、无 APIC timer、无 PCID/TLB shootdown、不宣称真实硬件或 `KERNEL-TRACE`。

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::bootstrap::INIT_TASK_ID;
use crate::mem::phys_to_virt;
use crate::sched;
use crate::syscall::TASK2_ID;
use prima_x86_64_ostd::entry::SaveBlock;
use prima_x86_64_ostd::sync::StaticCell;

/// 8259 主片命令/数据口。
const PIC1_CMD: u16 = 0x20;
const PIC1_DATA: u16 = 0x21;
/// 8259 从片命令/数据口。
const PIC2_CMD: u16 = 0xa0;
const PIC2_DATA: u16 = 0xa1;
/// 8254 PIT 通道 0 数据口与命令口。
const PIT_CH0: u16 = 0x40;
const PIT_CMD: u16 = 0x43;
/// 时钟中断向量（PIC 主片重映射到 0x20 起）。
pub const TIMER_VECTOR: u8 = 0x20;
/// PIT 分频：1193182 Hz / 11932 ≈ 100 Hz。
const PIT_DIVISOR: u16 = 11932;
/// 每个任务需累计的「被时钟抢占」次数，达到后收尾。
const PREEMPT_THRESHOLD: u64 = 2;
/// 收尾额外等待自旋标记落盘的 tick 上限。宿主饥饿时 PIT 中断可能连续注入，
/// 任务在写入标记前就被抢占；超过该上限仍收尾（见证失败，由校验器拒绝），
/// 不让探针无限运行。
const PREEMPT_SETTLE_LIMIT: u64 = 1000;

static PREEMPT_ENABLE: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);
/// 单 CPU 校准时间戳：IRQ0 只负责期限唤醒。
static TIME_COUNTER: StaticCell<Option<TimeCounter>> = StaticCell::new(None);

struct TimeCounter {
    base: u64,
    cycles_per_tick: u64,
    hz: u64,
    last_tick: u64,
    progress: prima_hal::time::CounterProgress,
}

/// Calibration used only to interpret single-CPU timestamp samples.
pub fn timestamp_hz() -> Option<u64> {
    TIME_COUNTER.with(|slot| slot.as_ref().map(|counter| counter.hz))
}
/// 各任务被时钟抢占的次数（索引即 Task id）。
static PREEMPTS: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
/// DG-3-4：上次时钟 tick 的 TSC 采样（单核 PIT 路径）；首次 tick 只建立基线。
static LAST_QUOTA_TSC: AtomicU64 = AtomicU64::new(0);

/// 各任务在时钟入口观测到的 CR3 根物理地址。
static OBS_CR3: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
/// 各任务在时钟入口观测到的内核栈 rsp（证明 per-task 内核栈）。
static OBS_RSP: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
/// 完成回调（由二进制 crate 注册；不返回）。
static FINISH: StaticCell<Option<fn() -> !>> = StaticCell::new(None);

/// 注册完成回调。回调不得返回。
pub fn set_finish_handler(handler: fn() -> !) {
    FINISH.with_mut(|slot| *slot = Some(handler));
}

/// 发 EOI 给主片（IRQ0 只需主片）。
fn eoi() {
    prima_x86_64_ostd::arch::outb(PIC1_CMD, 0x20);
}

/// Calibrate the single-CPU timestamp counter over two PIT periods. Deadlines
/// use this monotonic source even while user code has interrupts disabled. IRQ0
/// only wakes sleepers; it never advances the abstract COSIR timer clock.
pub fn start_time_counter() -> bool {
    // Re-enabling must not replace the runtime LAPIC/quota handler.
    if TIME_COUNTER.with(Option::is_some) {
        return true;
    }
    let ready = TIME_COUNTER.with_mut(|slot| {
        if slot.is_some() {
            return true;
        }
        prima_x86_64_ostd::arch::outb(PIT_CMD, 0x34);
        prima_x86_64_ostd::arch::outb(PIT_CH0, (PIT_DIVISOR & 0xff) as u8);
        prima_x86_64_ostd::arch::outb(PIT_CH0, (PIT_DIVISOR >> 8) as u8);
        let mut last = read_pit_count().min(PIT_DIVISOR);
        let base = prima_x86_64_ostd::arch::timestamp_counter();
        let mut clocks = 0u64;
        for _ in 0..2_000_000 {
            let now = read_pit_count().min(PIT_DIVISOR);
            clocks += u64::from(counter_delta(last, now));
            last = now;
            if clocks >= u64::from(PIT_DIVISOR) * 2 {
                break;
            }
        }
        let end = prima_x86_64_ostd::arch::timestamp_counter();
        if clocks < u64::from(PIT_DIVISOR) * 2 || end <= base {
            return false;
        }
        let Some(cycles) = (end - base).checked_mul(u64::from(PIT_DIVISOR)) else {
            return false;
        };
        let cycles_per_tick = cycles / clocks;
        if cycles_per_tick == 0 {
            return false;
        }
        let Some(product) = cycles_per_tick.checked_mul(1_193_182) else {
            return false;
        };
        *slot = Some(TimeCounter {
            hz: product / u64::from(PIT_DIVISOR),
            base: end,
            cycles_per_tick,
            last_tick: 0,
            progress: Default::default(),
        });
        true
    });
    if ready {
        prima_x86_64_ostd::entry::set_timer_handler(preempt_tick);
        crate::irq::set_mask(0, false);
    }
    ready
}

/// 锁存并读取通道 0 的当前倒计数（先低字节后高字节）。
fn read_pit_count() -> u16 {
    prima_x86_64_ostd::arch::outb(PIT_CMD, 0x00);
    let low = prima_x86_64_ostd::arch::inb(PIT_CH0) as u16;
    let high = prima_x86_64_ostd::arch::inb(PIT_CH0) as u16;
    (high << 8) | low
}

/// Sample both domains together. Legacy division stays exact even if the
/// nanosecond watchdog rejects the clock.
pub fn physical_sample(periodic: bool) -> (u64, Option<u64>) {
    TIME_COUNTER.with_mut(|slot| {
        let Some(counter) = slot else {
            return (0, None);
        };
        let cycles = prima_x86_64_ostd::arch::timestamp_counter();
        #[cfg(feature = "smp-runtime")]
        let Some(cycles) = crate::smp_runtime::bsp_cycles(cycles) else {
            return (counter.last_tick, None);
        };
        let delta = cycles.saturating_sub(counter.base);
        counter.last_tick = counter.last_tick.max(delta / counter.cycles_per_tick);
        let ns = counter
            .progress
            .observe(cycles, periodic)
            .and_then(|c| prima_hal::time::ns_from_cycles(counter.base, c, counter.hz))
            .filter(|n| *n <= i64::MAX as u64);
        (counter.last_tick, ns)
    })
}

pub fn time_ticks() -> u64 {
    physical_sample(false).0
}

pub fn mono_now_ns() -> Option<u64> {
    #[cfg(feature = "smp-runtime")]
    if crate::smp_runtime::clock_mask() & crate::tlb::online_mask() != crate::tlb::online_mask() {
        return None;
    }
    #[cfg(all(feature = "smp-ap", not(feature = "smp-runtime")))]
    if crate::tlb::online_mask() & !1 != 0 {
        return None;
    }
    physical_sample(false).1
}

pub fn reachable_ns(deadline: u64) -> bool {
    TIME_COUNTER.with(|slot| {
        slot.as_ref().is_some_and(|counter| {
            prima_hal::time::deadline_cycles(counter.base, deadline, counter.hz).is_some()
        })
    })
}

#[cfg(not(feature = "percpu-sched"))]
static IDLE_ONESHOT: AtomicBool = AtomicBool::new(false);

#[cfg(not(feature = "percpu-sched"))]
fn program_pit(mode: u8, count: u16) {
    use prima_x86_64_ostd::arch::outb;
    outb(PIT_CMD, mode);
    outb(PIT_CH0, count as u8);
    outb(PIT_CH0, (count >> 8) as u8);
}

/// Only the idle CPU borrows IRQ0. Never postpone the current maintenance
/// interrupt or let a sub-tick request advance the scheduler tick.
#[cfg(not(feature = "percpu-sched"))]
pub fn prepare_idle() -> bool {
    let Some(end) = crate::bootstrap::earliest_ns_wait() else {
        return true;
    };
    let sample = physical_sample(false);
    let Some(now) = sample.1.filter(|now| *now < end) else {
        crate::syscall::inject_wait_wakes(&crate::bootstrap::expire_physical_waits(sample));
        return false;
    };
    if !PREEMPT_ENABLE.load(Ordering::Relaxed) && !IDLE_ONESHOT.load(Ordering::Relaxed) {
        let count = (u128::from(end - now) * 1_193_182)
            .div_ceil(1_000_000_000)
            .max(2);
        if count < u128::from(read_pit_count()) {
            IDLE_ONESHOT.store(true, Ordering::Relaxed);
            program_pit(0x30, count as u16);
        }
    }
    true
}

/// 两个倒计数采样之间经过的 PIT 时钟数（含一次重装的回绕）。
const fn counter_delta(last: u16, now: u16) -> u16 {
    if last >= now {
        last - now
    } else {
        last + PIT_DIVISOR - now
    }
}

/// 重映射 8259、只放行 IRQ0，并启动 8254 通道 0（~100 Hz）。
///
/// 在 IF=0 的内核态调用：PIC/PIT 就绪后由 `iretq` 恢复到 IF=1 的用户帧，时钟才开始到达。
pub fn init_timer() {
    // ICW1：初始化 + 需要 ICW4。
    prima_x86_64_ostd::arch::outb(PIC1_CMD, 0x11);
    prima_x86_64_ostd::arch::outb(PIC2_CMD, 0x11);
    // ICW2：主片偏移 0x20、从片偏移 0x28。
    prima_x86_64_ostd::arch::outb(PIC1_DATA, TIMER_VECTOR);
    prima_x86_64_ostd::arch::outb(PIC2_DATA, 0x28);
    // ICW3：主片 IRQ2 接从片；从片接在 IRQ2。
    prima_x86_64_ostd::arch::outb(PIC1_DATA, 0x04);
    prima_x86_64_ostd::arch::outb(PIC2_DATA, 0x02);
    // ICW4：8086 模式。
    prima_x86_64_ostd::arch::outb(PIC1_DATA, 0x01);
    prima_x86_64_ostd::arch::outb(PIC2_DATA, 0x01);
    // OCW1：主片只放行 IRQ0（0xFE），从片全屏蔽。
    prima_x86_64_ostd::arch::outb(PIC1_DATA, 0xFE);
    prima_x86_64_ostd::arch::outb(PIC2_DATA, 0xFF);
    // 8254 通道 0：模式 3（方波）、先低后高写分频。
    prima_x86_64_ostd::arch::outb(PIT_CMD, 0x36);
    prima_x86_64_ostd::arch::outb(PIT_CH0, (PIT_DIVISOR & 0xff) as u8);
    prima_x86_64_ostd::arch::outb(PIT_CH0, (PIT_DIVISOR >> 8) as u8);
}

/// 两次 PIT tick 之间的纳秒差；未校准或首次 tick 返回 0（只建立基线）。
fn quota_tick_ns() -> u64 {
    let now = prima_x86_64_ostd::arch::timestamp_counter();
    let last = LAST_QUOTA_TSC.swap(now, Ordering::Relaxed);
    if last == 0 {
        return 0;
    }
    let Some(hz) = timestamp_hz() else {
        return 0;
    };
    crate::time::ns_from_cycles(last, now, hz).unwrap_or(0)
}

/// 时钟 tick 的内核侧处理（由框架裸入口 `timer_entry` 经注册回调调用）。
///
/// `frame` 是裸入口 15-GPR 保存块的类型化视图；`entry_rsp` 是进入时的内核栈 rsp。仅 CPL3
/// 且抢占已启用时动作：发 EOI、计数、记录当前任务 CR3/rsp，把当前完整 `SretFrame` 存入
/// 调度器，若阈值达到则收尾，否则切到下一 Ready 任务（不返回）。
extern "C" fn preempt_tick(frame: SaveBlock, entry_rsp: u64) {
    crate::bootstrap::gate_audit::enforce_stop("irq");
    // The kernel idle loop also receives IRQ0. Always acknowledge it before
    // inspecting CS, and never decode the absent ring0 RSP/SS slots.
    eoi();
    #[cfg(not(feature = "percpu-sched"))]
    if IDLE_ONESHOT.swap(false, Ordering::Relaxed) {
        program_pit(0x34, PIT_DIVISOR);
    }
    crate::syscall::inject_wait_wakes(&crate::bootstrap::expire_physical_waits(physical_sample(
        true,
    )));
    let cs = frame.cs();
    if cs & 3 != 3 {
        return;
    }
    if !PREEMPT_ENABLE.load(Ordering::Relaxed) {
        return;
    }
    TICKS.fetch_add(1, Ordering::Relaxed);

    let cur = sched::current();
    let idx = cur as usize;
    if idx < PREEMPTS.len() {
        OBS_CR3[idx].store(crate::cpu::cr3_phys(), Ordering::Relaxed);
        OBS_RSP[idx].store(entry_rsp, Ordering::Relaxed);
    }

    // DG-3-4：按域计入本次 tick 的实际执行时间；超限域从候选过滤，另一域继续。
    let delta_ns = quota_tick_ns();
    if delta_ns != 0 {
        let domain = crate::quota::task_domain(cur);
        crate::quota::tick(domain, delta_ns);
    }
    let Some(next) = sched::pick_next_where(cur, |task| !crate::quota::task_throttled(task)) else {
        // 全部候选都被节流：保留当前帧等待下一 tick/周期补给；不误判为可运行空集。
        return;
    };

    let frame_value = frame.to_sret_frame();
    if idx < PREEMPTS.len() {
        PREEMPTS[idx].fetch_add(1, Ordering::Relaxed);
    }
    sched::set_frame(cur, frame_value);

    let preempt1 = PREEMPTS[INIT_TASK_ID as usize].load(Ordering::Relaxed);
    let preempt2 = PREEMPTS[TASK2_ID as usize].load(Ordering::Relaxed);
    if preempt1 >= PREEMPT_THRESHOLD && preempt2 >= PREEMPT_THRESHOLD {
        let (_, _, mark1, mark2) = spin_probe();
        if finish_ready(
            preempt1,
            preempt2,
            mark1,
            mark2,
            TICKS.load(Ordering::Relaxed),
        ) {
            finish();
        }
    }

    sched::switch_to(next)
}

/// 调用完成回调（不返回）；未注册时停机。
fn finish() -> ! {
    if let Some(handler) = FINISH.with(|slot| *slot) {
        handler();
    }
    loop {
        prima_x86_64_ostd::arch::hlt();
    }
}

/// 一次时钟抢占见证的实测证据。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreemptWitness {
    pub ticks: u64,
    pub preempt1: u64,
    pub preempt2: u64,
    /// 两任务各自的 PML4 物理地址（应互异且非零）。
    pub root1: u64,
    pub root2: u64,
    /// 时钟入口观测到的 CR3（应分别等于 root1/root2）。
    pub cr31: u64,
    pub cr32: u64,
    /// 时钟入口观测到的内核栈 rsp 与两任务内核栈边界。
    pub rsp1: u64,
    pub rsp2: u64,
    pub kstack1_bottom: u64,
    pub kstack1_top: u64,
    pub kstack2_bottom: u64,
    pub kstack2_top: u64,
    /// 同 VA（[`crate::user::SPIN_DATA_VA`]）在两任务根下解析出的物理帧（应互异）。
    pub data1: u64,
    pub data2: u64,
    /// 两任务空转代码写入各自数据帧的标记（应 1 / 2）。
    pub mark1: u64,
    pub mark2: u64,
}

impl PreemptWitness {
    /// 纯判定：时钟抢占是否满足全部成功条件（host 可测）。
    pub fn evidence_ok(&self) -> bool {
        self.ticks > 0
            && self.preempt1 >= PREEMPT_THRESHOLD
            && self.preempt2 >= PREEMPT_THRESHOLD
            && self.root1 != 0
            && self.root2 != 0
            && self.root1 != self.root2
            && self.cr31 == self.root1
            && self.cr32 == self.root2
            && self.rsp1 != self.rsp2
            && self.rsp1 > self.kstack1_bottom
            && self.rsp1 <= self.kstack1_top
            && self.rsp2 > self.kstack2_bottom
            && self.rsp2 <= self.kstack2_top
            && self.data1 != 0
            && self.data2 != 0
            && self.data1 != self.data2
            && self.mark1 == INIT_TASK_ID as u64
            && self.mark2 == TASK2_ID as u64
    }
}

/// 读取一个 qword（经直映射）。
fn read_phys_qword(phys: u64, offset: u64) -> u64 {
    prima_x86_64_ostd::mm::read_u64(phys_to_virt(phys, offset))
}

/// 某任务根的 PML4 虚拟地址（直映射），用于 `cpu::translate`。
fn root_va(root_phys: u64, offset: u64) -> u64 {
    phys_to_virt(root_phys, offset)
}

/// SPEC-082：累计的 PIT tick 数——`advance_time` 的推进源（`now` 的单位即 tick）。
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

/// 两任务自旋数据帧及其标记（`prepare_spin` 已清零数据帧）。收尾检查与
/// 见证采集共用这一来源，避免两处翻译逻辑漂移。
fn spin_probe() -> (u64, u64, u64, u64) {
    let offset = crate::cow::root_and_offset()
        .map(|(_, offset)| offset)
        .unwrap_or(0);
    let root1 = sched::root(INIT_TASK_ID).unwrap_or(0);
    let root2 = sched::root(TASK2_ID).unwrap_or(0);
    let map = |phys: u64| phys_to_virt(phys, offset);
    let data = |root: u64| {
        if root == 0 {
            0
        } else {
            crate::cpu::translate(root_va(root, offset), crate::user::SPIN_DATA_VA, map)
                .unwrap_or(0)
        }
    };
    let data1 = data(root1);
    let data2 = data(root2);
    let mark = |phys: u64| {
        if phys != 0 {
            read_phys_qword(phys, offset)
        } else {
            0
        }
    };
    (data1, data2, mark(data1), mark(data2))
}

/// 收尾判定：两任务各被抢占至少阈值次，且自旋标记已落盘；宿主饥饿下超过
/// `PREEMPT_SETTLE_LIMIT` 仍收尾，让校验器拒绝而不是无限运行。
fn finish_ready(preempt1: u64, preempt2: u64, mark1: u64, mark2: u64, ticks: u64) -> bool {
    preempt1 >= PREEMPT_THRESHOLD
        && preempt2 >= PREEMPT_THRESHOLD
        && ((mark1 == INIT_TASK_ID as u64 && mark2 == TASK2_ID as u64)
            || ticks >= PREEMPT_SETTLE_LIMIT)
}

/// 收集抢占见证（在完成回调中调用，单核无并发）。
pub fn witness() -> PreemptWitness {
    let root1 = sched::root(INIT_TASK_ID).unwrap_or(0);
    let root2 = sched::root(TASK2_ID).unwrap_or(0);
    let (data1, data2, mark1, mark2) = spin_probe();
    let top1 = sched::kstack_top(INIT_TASK_ID).unwrap_or(0);
    let top2 = sched::kstack_top(TASK2_ID).unwrap_or(0);
    PreemptWitness {
        ticks: TICKS.load(Ordering::Relaxed),
        preempt1: PREEMPTS[INIT_TASK_ID as usize].load(Ordering::Relaxed),
        preempt2: PREEMPTS[TASK2_ID as usize].load(Ordering::Relaxed),
        root1,
        root2,
        cr31: OBS_CR3[INIT_TASK_ID as usize].load(Ordering::Relaxed),
        cr32: OBS_CR3[TASK2_ID as usize].load(Ordering::Relaxed),
        rsp1: OBS_RSP[INIT_TASK_ID as usize].load(Ordering::Relaxed),
        rsp2: OBS_RSP[TASK2_ID as usize].load(Ordering::Relaxed),
        kstack1_bottom: top1.saturating_sub(crate::user::KSTACK_SIZE as u64),
        kstack1_top: top1,
        kstack2_bottom: top2.saturating_sub(crate::user::KSTACK_SIZE as u64),
        kstack2_top: top2,
        data1,
        data2,
        mark1,
        mark2,
    }
}

/// 屏蔽 8259 的全部中断（进入 CPL3 前调用）。
///
/// **必须**：8259 上电默认把 IRQ0 映射到 vector `0x08`——那正是 IDT 的 `#DF` 门。进入 CPL3 的
/// 用户帧 `RFLAGS.IF=1`，若用户阶段长于 PIT 默认周期（约 55 ms），未屏蔽的 IRQ0 会以 vector 8
/// 交付，而 `#DF` 门按「带错误码」出栈、硬件中断却不压错误码，栈即刻错位 → 三重故障。
/// 该缺陷在 S2-D4 之前不可见（用户阶段短于 55 ms），由本切片更长的用户序列暴露。
///
/// `init_timer` 自己用 OCW1 只放行 IRQ0（`0xFE`），故时钟抢占阶段不受影响。
pub fn mask_all_irqs() {
    prima_x86_64_ostd::arch::outb(PIC1_DATA, 0xff);
    prima_x86_64_ostd::arch::outb(PIC2_DATA, 0xff);
}

/// 进入时钟抢占阶段：装入两任务空转帧、启动 PIT/PIC，然后恢复 task 1（不返回）。
///
/// 由 `user_trap_exit` 在所有既有 witness 之后调用；此时 task 1 为 Running、task 2 为 Ready。
pub fn run() -> ! {
    // 先把 tick 回调注册进框架裸入口，再放行 IRQ0（此前 PIC 全屏蔽，不会有时钟到达）。
    prima_x86_64_ostd::entry::set_timer_handler(preempt_tick);
    let (f1, f2) = crate::user::spin_frames();
    sched::set_frame(INIT_TASK_ID, f1);
    sched::set_frame(TASK2_ID, f2);
    init_timer();
    PREEMPT_ENABLE.store(true, Ordering::Relaxed);
    // 7-B：每 CPU 队列调度下把两个抢占任务重绑到 BSP 队列（task2 就绪、task1 运行），
    // 使时钟抢占的 `pick_next`/`switch_to` 走同一队列协议。
    #[cfg(feature = "percpu-sched")]
    sched::prepare_spin_tasks(crate::cpu::local::BSP, INIT_TASK_ID, TASK2_ID);
    sched::resume(INIT_TASK_ID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_waits_for_spin_marks_unless_settle_limit_is_reached() {
        // 抢占达标且标记落盘 → 收尾。
        assert!(finish_ready(2, 2, 1, 2, 8));
        // 标记未落盘 → 继续运行；超过上限后照常收尾（由校验器拒绝）。
        assert!(!finish_ready(2, 2, 0, 0, 8));
        assert!(!finish_ready(2, 2, 1, 0, PREEMPT_SETTLE_LIMIT - 1));
        assert!(finish_ready(2, 2, 1, 0, PREEMPT_SETTLE_LIMIT));
        // 抢占未达标 → 不论标记与 tick 都不收尾。
        assert!(!finish_ready(1, 2, 1, 2, PREEMPT_SETTLE_LIMIT));
        assert!(!finish_ready(2, 1, 1, 2, PREEMPT_SETTLE_LIMIT));
    }

    fn valid() -> PreemptWitness {
        PreemptWitness {
            ticks: 4,
            preempt1: 2,
            preempt2: 2,
            root1: 0x1000,
            root2: 0x2000,
            cr31: 0x1000,
            cr32: 0x2000,
            rsp1: 0xFFFF_8000_0001_0400,
            rsp2: 0xFFFF_8000_0002_0400,
            kstack1_bottom: 0xFFFF_8000_0001_0000,
            kstack1_top: 0xFFFF_8000_0001_4000,
            kstack2_bottom: 0xFFFF_8000_0002_0000,
            kstack2_top: 0xFFFF_8000_0002_4000,
            data1: 0x3000,
            data2: 0x4000,
            mark1: 1,
            mark2: 2,
        }
    }

    #[test]
    fn accepts_complete_preempt_evidence() {
        assert!(valid().evidence_ok());
    }

    #[test]
    fn rejects_shared_address_space() {
        let mut w = valid();
        w.root2 = w.root1;
        w.cr32 = w.root1;
        assert!(!w.evidence_ok());
    }

    #[test]
    fn rejects_unrotated_tasks() {
        let mut w = valid();
        w.preempt2 = 1; // task 2 只被抢占一次 ⇒ 未真正轮转
        assert!(!w.evidence_ok());
    }

    #[test]
    fn rejects_same_kernel_stack() {
        let mut w = valid();
        w.rsp2 = w.rsp1;
        assert!(!w.evidence_ok());
    }

    #[test]
    fn rejects_shared_physical_frame() {
        let mut w = valid();
        w.data2 = w.data1;
        assert!(!w.evidence_ok());
    }

    #[test]
    fn rejects_wrong_marker() {
        let mut w = valid();
        w.mark2 = 1; // 两任务写了同一标记 ⇒ 地址空间未隔离
        assert!(!w.evidence_ok());
    }

    #[test]
    fn timer_vector_is_master_pic_base() {
        assert_eq!(TIMER_VECTOR, 0x20);
    }

    #[test]
    fn counter_delta_handles_reload_and_same_sample() {
        assert_eq!(counter_delta(100, 100), 0);
        assert_eq!(counter_delta(100, 40), 60);
        // 倒计数 3 → 重装后 11930：经过 3 + (11932 - 11930) 个时钟。
        assert_eq!(counter_delta(3, 11930), 5);
    }
}
