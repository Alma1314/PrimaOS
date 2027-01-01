//! DG-3-4 / 7-C：CPU 时间配额与磁盘空间/I/O 计量的内核侧切片。
//!
//! 本模块冻结 CPU 维度的单位、归属与判据：
//!
//! - **单位**：实际用户态执行时间纳秒（由校准后的 TSC 差值计算，`time::ns_from_cycles`）。
//! - **归属**：运行 Task 的能力空间域（`bootstrap::gate::State::task_domain`）；线程/fork
//!   同域合并；内核域 0 与内核线程不受每域上限约束。
//! - **周期与补给**：固定 `CPU_PERIOD_NS`（100 ms）滑窗；每域每周期最多消耗
//!   `CPU_BUDGET_NS`（50 ms）。周期切换时该域用量按需归零（隐式补给，无后台线程）。
//! - **超限隔离**：域耗尽只把该域的 Task 从可运行选择中过滤（`throttled`），其它域
//!   继续进展；到达下一周期自动恢复。不是全局 fail-stop。
//! - **生命周期**：Task 销毁/迁移不另设计数器；用量按域累计，周期滚动清退。查询由
//!   账本现算，重复计费由用户态区间边界决定。
//!
//! 纯账本 `CpuQuota` 可在 host 单测直接构造；静态实例只由计时钩子/探针访问，避免在
//! 调度器热路径引入独立锁以外的分配。默认路径沿用 PIT（`preempt.rs`），
//! SMP 路径使用每核定时器及系统调用边界，共享同一墙钟与域预算。

use core::sync::atomic::{AtomicU64, Ordering};
use prima_x86_64_ostd::sync::StaticCell;

pub use prima_kernel_core::quota::*;

static LIVE: StaticCell<CpuQuota> = StaticCell::new(CpuQuota::new(CPU_PERIOD_NS, CPU_BUDGET_NS));
// Diagnostic counters are updated and sampled under LIVE. The final slot
// counts explicit ticks separately from task 0. Reused numeric task IDs accumulate across incarnations.
#[cfg(feature = "smp-curve-diag")]
static SLOT_NS: [AtomicU64; crate::sched::MAX_TASKS + 2] =
    [const { AtomicU64::new(0) }; crate::sched::MAX_TASKS + 2];

#[cfg(feature = "smp-curve-diag")]
pub fn charge_snapshot() -> (u64, u64, [u64; crate::sched::MAX_TASKS + 2]) {
    LIVE.with(|ledger| {
        (
            ledger.throttles(),
            ledger.charged_ns(),
            core::array::from_fn(|i| SLOT_NS[i].load(Ordering::Relaxed)),
        )
    })
}

static NOW_NS: AtomicU64 = AtomicU64::new(0);

/// H2 快速路径（`quota::smp::eligible`）：记录最近一次“可能节流”的配额 epoch
/// （`now_ns / CPU_PERIOD_NS`）。节流只在同一 epoch 内成立（槽位跨周期归零，
/// 满表保守分支也要求槽位处于当前 epoch），所以当前 epoch 严格晚于记录 epoch
/// 时可证明没有域被节流，`eligible` 不必取 `BOOTSTRAP_STATE`/`LIVE` 锁。
const NO_THROTTLE_EPOCH: u64 = u64::MAX;
static MARKED_EPOCH: AtomicU64 = AtomicU64::new(NO_THROTTLE_EPOCH);

/// 跟踪同一 epoch 内被计费的域集合：任一域被节流，或不同域数达到账本容量
/// `MAX_CPU_DOMAINS`（此后满表保守分支可能把新域判为节流）时，本轮必须打标。
#[derive(Clone, Copy)]
struct EpochTracker {
    epoch: u64,
    domains: [u32; MAX_CPU_DOMAINS],
    count: usize,
}

impl EpochTracker {
    const fn new() -> Self {
        Self {
            epoch: NO_THROTTLE_EPOCH,
            domains: [0; MAX_CPU_DOMAINS],
            count: 0,
        }
    }

    /// 在 `LIVE` 锁内调用；返回是否需要在 `MARKED_EPOCH` 记下该 epoch。
    fn observe(&mut self, domain: u32, epoch: u64, throttled: bool) -> bool {
        if throttled {
            return true;
        }
        if epoch != self.epoch {
            self.epoch = epoch;
            self.count = 0;
        }
        if domain != 0 && !self.domains[..self.count].contains(&domain) {
            if self.count >= MAX_CPU_DOMAINS {
                return true;
            }
            self.domains[self.count] = domain;
            self.count += 1;
            // The ledger may now be full for this epoch; a new domain would
            // hit its conservative fail-closed throttle without a charge.
            if self.count >= MAX_CPU_DOMAINS {
                return true;
            }
        }
        false
    }
}

static EPOCH_TRACKER: StaticCell<EpochTracker> = StaticCell::new(EpochTracker::new());

#[cfg_attr(not(any(test, feature = "smp-runtime")), allow(dead_code))]
#[inline]
fn allows_fast_epoch(now_ns: u64, marked: u64) -> bool {
    marked == NO_THROTTLE_EPOCH || now_ns / CPU_PERIOD_NS > marked
}

/// 在 `LIVE` 锁内记录一次计费结果；必要时标记该 epoch（Release 发布）。
#[inline]
fn note_charge(domain: u32, now_ns: u64, throttled: bool) {
    let epoch = now_ns / CPU_PERIOD_NS;
    let mark = EPOCH_TRACKER.with_mut(|tracker| tracker.observe(domain, epoch, throttled));
    if mark {
        MARKED_EPOCH.store(epoch, Ordering::Release);
    }
}

/// 当前单调累计时钟（ns），只由计时钩子推进，用于周期补给判定。
pub fn now_ns() -> u64 {
    NOW_NS.load(Ordering::Relaxed)
}

/// 计时钩子：推进物理时钟并把 `delta_ns` 计入 `domain`。返回该域是否被节流。
pub fn tick(domain: u32, delta_ns: u64) -> bool {
    let now = NOW_NS
        .fetch_add(delta_ns, Ordering::Relaxed)
        .saturating_add(delta_ns);
    LIVE.with_mut(|quota| {
        let throttled = quota.charge(domain, delta_ns, now);
        #[cfg(feature = "smp-curve-diag")]
        SLOT_NS[crate::sched::MAX_TASKS + 1].fetch_add(delta_ns, Ordering::Relaxed);
        note_charge(domain, now, throttled);
        throttled
    })
}

/// 当前周期该域是否已被节流。
pub fn throttled(domain: u32) -> bool {
    let now = NOW_NS.load(Ordering::Relaxed);
    LIVE.with(|quota| quota.throttled(domain, now))
}

/// P4：能力空间 id 被新 incarnation 复用前退役旧域槽（清除旧账与节流状态）。
///
/// 内核域 0 或未知域返回 `false`；由 bootstrap 的 id 复用点（`ensure_thread_slot`/
/// `reclaimable_dead_task`）在返回复用 id 前调用（共享文件补丁见 R1 P4 报告）。
pub fn retire_domain(domain: u32) -> bool {
    if domain == 0 {
        return false;
    }
    LIVE.with_mut(|quota| quota.retire_domain(domain))
}

/// 任务所属域；未就绪/无状态时归内核域 0（不节流）。
pub fn task_domain(task: u32) -> u32 {
    crate::bootstrap::gate::with_state(|state| Ok(state.task_domain(task))).unwrap_or(0)
}

/// 该任务所在域当前是否被节流。
pub fn task_throttled(task: u32) -> bool {
    let domain = task_domain(task);
    domain != 0 && throttled(domain)
}

/// 只读观测：`(节流次数, 补给次数, 累计计费 ns)`。
pub fn live_stats() -> (u64, u64, u64) {
    LIVE.with(|quota| (quota.throttles(), quota.refills(), quota.charged_ns()))
}

/// QEMU guest 配额探针：用真实常量在独立账本上验证 CPU 时间判据。
///
/// 返回 1 表示全部成立：周期预算边界、超限局部化到该域、另一域继续、跨周期自动
/// 补给、内核域不受每域上限。只测纯账本逻辑，不改变 live 账本。
pub fn probe_cpu_quota(domain_a: u32, domain_b: u32) -> Result<u32, &'static str> {
    if domain_a == 0 || domain_b == 0 || domain_a == domain_b {
        return Err("cpu-quota-domains");
    }
    let mut quota = CpuQuota::new(CPU_PERIOD_NS, CPU_BUDGET_NS);
    let half = CPU_BUDGET_NS / 2;
    if quota.charge(domain_a, half, 0) {
        return Err("cpu-quota-early-throttle");
    }
    // 恰在预算边界仍允许运行；再计 1ns 即局部节流。
    if quota.charge(domain_a, CPU_BUDGET_NS - half, 0) {
        return Err("cpu-quota-boundary");
    }
    if !quota.charge(domain_a, 1, 0) {
        return Err("cpu-quota-over-budget");
    }
    // 另一域不受影响且可继续跑满自己的预算。
    if quota.charge(domain_b, CPU_BUDGET_NS, 0) {
        return Err("cpu-quota-isolation");
    }
    if quota.used(domain_b, 0) != CPU_BUDGET_NS || !quota.throttled(domain_a, 0) {
        return Err("cpu-quota-accounting");
    }
    // 内核域可超过每域上限且不节流。
    if quota.charge(0, CPU_BUDGET_NS * 4, 0) {
        return Err("cpu-quota-kernel-domain");
    }
    // 进入下一周期：用量归零（自动补给），原节流域恢复并可再运行。
    let next = CPU_PERIOD_NS;
    if quota.throttled(domain_a, next) || quota.used(domain_a, next) != 0 {
        return Err("cpu-quota-refill");
    }
    if quota.charge(domain_a, half, next) {
        return Err("cpu-quota-recover");
    }
    if quota.refills() == 0 || quota.throttles() != 1 {
        return Err("cpu-quota-counters");
    }
    // 同时驱动真实静态账本（preempt_tick 使用的同一 `tick`/`throttled` 路径）。
    if tick(domain_a, CPU_BUDGET_NS) || throttled(domain_a) {
        return Err("cpu-quota-live-budget");
    }
    if !tick(domain_a, 1) || !throttled(domain_a) {
        return Err("cpu-quota-live-throttle");
    }
    if throttled(domain_b) {
        return Err("cpu-quota-live-isolation");
    }
    if tick(domain_b, CPU_BUDGET_NS) || throttled(domain_b) || throttled(domain_a) {
        return Err("cpu-quota-live-refill");
    }
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_boundary_is_inclusive_then_throttles_only_that_domain() {
        let mut q = CpuQuota::new(100, 40);
        assert!(!q.charge(1, 40, 0));
        assert!(!q.throttled(1, 0));
        assert!(q.charge(1, 1, 0));
        assert!(q.throttled(1, 0));
        assert!(!q.charge(2, 40, 0));
        assert_eq!(q.used(1, 0), 41);
        assert_eq!(q.used(2, 0), 40);
        assert_eq!(q.throttles(), 1);
    }

    #[test]
    fn period_rollover_refills_without_background_thread() {
        let mut q = CpuQuota::new(100, 40);
        assert!(q.charge(1, 41, 99));
        assert!(q.throttled(1, 99));
        assert!(!q.throttled(1, 100));
        assert_eq!(q.used(1, 100), 0);
        assert!(!q.charge(1, 40, 100));
        assert_eq!(q.refills(), 1);
        // 多次周期跳跃只累计一次该域的隐式补给。
        assert!(q.charge(1, 41, 350));
        assert_eq!(q.refills(), 2);
    }

    #[test]
    fn kernel_domain_is_never_throttled_but_is_accounted() {
        let mut q = CpuQuota::new(100, 40);
        assert!(!q.charge(0, 100_000, 0));
        assert!(!q.throttled(0, 0));
        assert_eq!(q.used(0, 0), 100_000);
        assert!(!q.charge(0, 1, 0));
        assert_eq!(q.throttles(), 0);
        assert_eq!(q.charged_ns(), 100_001);
    }

    #[test]
    fn repeated_charges_in_one_period_count_one_throttle_event() {
        let mut q = CpuQuota::new(100, 40);
        assert!(!q.charge(3, 30, 0));
        assert!(q.charge(3, 11, 0));
        assert!(q.charge(3, 1, 0));
        assert!(q.charge(3, 5, 0));
        assert_eq!(q.throttles(), 1);
        assert_eq!(q.used(3, 0), 47);
    }

    #[test]
    fn zero_delta_and_unknown_domain_are_safe() {
        let mut q = CpuQuota::new(100, 40);
        assert!(!q.charge(5, 0, 0));
        assert_eq!(q.used(9, 0), 0);
        assert!(!q.throttled(9, 0));
        assert_eq!(q.charged_ns(), 0);
    }

    #[test]
    fn fixed_constants_match_frozen_policy() {
        assert_eq!(CPU_PERIOD_NS, 100_000_000);
        assert_eq!(CPU_BUDGET_NS, 50_000_000);
        assert_eq!(probe_cpu_quota(1, 2), Ok(1));
        assert_eq!(probe_cpu_quota(0, 2), Err("cpu-quota-domains"));
        assert_eq!(probe_cpu_quota(1, 1), Err("cpu-quota-domains"));
    }

    #[test]
    fn live_retire_domain_is_kernel_safe_and_does_not_touch_other_domains() {
        // 不推进 LIVE 时钟：只验证内核域安全与未知域幂等，不改变 probe 的周期假设。
        assert!(!retire_domain(0));
        assert!(!retire_domain(30));
        assert!(!retire_domain(30));
        assert!(!throttled(30));
    }

    #[test]
    fn throttle_epoch_gate_marks_only_throttled_or_full_epochs() {
        let period = CPU_PERIOD_NS;
        assert!(allows_fast_epoch(0, NO_THROTTLE_EPOCH));
        let mut tracker = EpochTracker::new();
        let epoch = 5;
        assert!(!tracker.observe(7, epoch, false));
        assert!(!tracker.observe(7, epoch, false));
        assert!(!tracker.observe(8, epoch, false));
        // Same-domain repeats and kernel domain 0 never fill the capacity.
        for _ in 0..64 {
            assert!(!tracker.observe(0, epoch, false));
            assert!(!tracker.observe(8, epoch, false));
        }
        // A throttled charge marks its epoch; only a later epoch is fast again.
        assert!(tracker.observe(9, epoch, true));
        assert!(!allows_fast_epoch(epoch * period + period - 1, epoch));
        assert!(allows_fast_epoch((epoch + 1) * period, epoch));
        // Saturated ledger capacity in one epoch marks conservatively.
        let mut full = EpochTracker::new();
        for domain in 1..MAX_CPU_DOMAINS as u32 {
            assert!(!full.observe(domain, 2, false));
        }
        assert!(full.observe(MAX_CPU_DOMAINS as u32, 2, false));
        // A new epoch resets the per-epoch domain count.
        assert!(!full.observe(1, 3, false));
    }
}

#[cfg(feature = "smp-runtime")]
pub mod smp {
    use super::*;
    use crate::cpu::local::{MAX_CPUS, current_index};
    use core::sync::atomic::AtomicU32;
    use prima_x86_64_ostd::arch::timestamp_counter;

    static BASE: AtomicU64 = AtomicU64::new(0);
    static HZ: AtomicU64 = AtomicU64::new(0);
    static START: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static METERED: AtomicU32 = AtomicU32::new(0);
    static TIMERS: AtomicU32 = AtomicU32::new(0);
    static WAITING: AtomicU32 = AtomicU32::new(0);
    static RESTORED: AtomicU64 = AtomicU64::new(0);
    static PARKED: AtomicU64 = AtomicU64::new(0);

    pub fn init() {
        BASE.store(timestamp_counter(), Ordering::Relaxed);
        HZ.store(
            crate::preempt::timestamp_hz().expect("SMP timebase"),
            Ordering::Release,
        );
        // One CPU uses the existing PIT. Otherwise IRQ0 stays masked and
        // each local APIC delivers the same gate on its own CPU.
        if crate::smp::lapic_base() != 0 {
            crate::irq::set_mask(0, true);
        }
        prima_x86_64_ostd::entry::set_timer_handler(timer);
        arm();
    }

    pub fn arm() {
        let base = crate::smp::lapic_base();
        if base == 0 {
            return;
        }
        use prima_x86_64_ostd::mm::write_u32;
        // xAPIC divide by 16, periodic. TSC deltas, not the assumed APIC
        // frequency, determine elapsed time and replenishment.
        write_u32(base + 0x3e0, 3);
        write_u32(
            base + 0x320,
            (1 << 17) | u32::from(crate::preempt::TIMER_VECTOR),
        );
        write_u32(base + 0x380, 625_000);
    }

    fn elapsed(tsc: u64) -> u64 {
        crate::time::ns_from_cycles(
            BASE.load(Ordering::Relaxed),
            tsc,
            HZ.load(Ordering::Acquire),
        )
        .unwrap_or(0)
    }

    #[cfg(feature = "smp-curve-diag")]
    static FORGOTTEN: AtomicU64 = AtomicU64::new(0);

    #[cfg(feature = "smp-curve-diag")]
    pub(crate) fn outstanding() -> (u64, u64) {
        (
            FORGOTTEN.load(Ordering::Relaxed),
            u64::from(WAITING.load(Ordering::Relaxed).count_ones()),
        )
    }

    pub fn forget(task: u32) {
        let _previous = WAITING.fetch_and(!(1 << task), Ordering::Relaxed);
        #[cfg(feature = "smp-curve-diag")]
        if _previous & (1 << task) != 0 {
            FORGOTTEN.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn resume(task: u32) {
        if WAITING.fetch_and(!(1 << task), Ordering::Relaxed) & (1 << task) != 0 {
            RESTORED.fetch_add(1, Ordering::Relaxed);
        }
        begin();
    }

    fn begin() {
        START[current_index()].store(timestamp_counter(), Ordering::Relaxed);
    }

    // Serialize the epoch with the charge. Parallel CPUs share elapsed
    // wall time, while intervals consumed in one domain add together.
    pub fn end() {
        let cpu = current_index();
        let stop = timestamp_counter();
        let start = START[cpu].swap(0, Ordering::Relaxed);
        if start == 0 || stop <= start {
            return;
        }
        let task = crate::sched::current();
        let domain = crate::bootstrap::task_domain(task);
        let start = elapsed(start);
        let stop = elapsed(stop);
        if stop <= start {
            return;
        }
        LIVE.with_mut(|ledger| {
            let now = stop.max(NOW_NS.load(Ordering::Relaxed));
            NOW_NS.store(now, Ordering::Relaxed);
            let throttled = ledger.charge_interval(domain, start, stop, now);
            #[cfg(feature = "smp-curve-diag")]
            SLOT_NS[task as usize].fetch_add(stop - start, Ordering::Relaxed);
            note_charge(domain, now, throttled);
        });
        if domain != 0 {
            METERED.fetch_or(1 << cpu, Ordering::Relaxed);
        }
    }

    pub fn eligible(task: u32) -> bool {
        if HZ.load(Ordering::Acquire) == 0 {
            return true;
        }
        let now = elapsed(timestamp_counter()).max(NOW_NS.load(Ordering::Relaxed));
        // H2：当前 epoch 可证明无节流时直接放行，不再经 bootstrap 锁查域。
        if allows_fast_epoch(now, MARKED_EPOCH.load(Ordering::Acquire)) {
            return true;
        }
        let domain = crate::bootstrap::task_domain(task);
        LIVE.with(|ledger| !ledger.throttled(domain, now))
    }

    pub fn stats() -> (u32, u32, u64, u64) {
        (
            METERED.load(Ordering::Relaxed),
            TIMERS.load(Ordering::Relaxed),
            PARKED.load(Ordering::Relaxed),
            RESTORED.load(Ordering::Relaxed),
        )
    }

    extern "C" fn timer(frame: prima_x86_64_ostd::entry::SaveBlock, _rsp: u64) {
        let base = crate::smp::lapic_base();
        if base == 0 {
            prima_x86_64_ostd::arch::outb(0x20, 0x20);
        } else {
            prima_x86_64_ostd::mm::write_u32(base + 0xb0, 0);
        }
        let cpu = current_index();
        TIMERS.fetch_or(1 << cpu, Ordering::Relaxed);
        let user = frame.cs() & 3 == 3;
        if user {
            end();
        }
        crate::syscall::inject_wait_wakes(&crate::bootstrap::expire_physical_waits(
            crate::preempt::physical_sample(cpu == 0),
        ));
        if !user {
            return;
        }
        return_user(|| frame.to_sret_frame());
    }

    // A syscall-heavy task must also be stopped when all timer deliveries
    // happen outside CPL3. Materialize its return frame only when parked.
    pub fn return_user(frame: impl FnOnce() -> crate::exc::SretFrame) {
        let task = crate::sched::current();
        if !eligible(task) {
            WAITING.fetch_or(1 << task, Ordering::Relaxed);
            PARKED.fetch_add(1, Ordering::Relaxed);
            crate::sched::set_frame(task, frame());
            crate::sched::park_budget(current_index(), task);
        }
        begin();
    }
}
