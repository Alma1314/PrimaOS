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
//!   账本现算，重复计费只发生在真实计时点（`preempt::preempt_tick`）。
//!
//! 纯账本 `CpuQuota` 可在 host 单测直接构造；静态实例只由计时钩子/探针访问，避免在
//! 调度器热路径引入独立锁以外的分配。当前接入点是单核 PIT 抢占（`preempt.rs`）；
//! APIC 定时器/AP 抢占由 7-B 的每 CPU 调度接入同一账本接口。

use core::sync::atomic::{AtomicU64, Ordering};
use prima_ostd::sync::StaticCell;

/// CPU 配额周期（纳秒）。
pub const CPU_PERIOD_NS: u64 = 100_000_000;
/// 单个用户域每周期可消耗的 CPU 时间（纳秒），即最多 50% 的一个周期。
pub const CPU_BUDGET_NS: u64 = 50_000_000;
/// 可跟踪的域数（覆盖 `MAX_TASKS` 的能力空间 id）。
pub const MAX_CPU_DOMAINS: usize = 32;
const _: () = assert!(CPU_BUDGET_NS <= CPU_PERIOD_NS);

#[derive(Clone, Copy, Debug)]
struct CpuSlot {
    domain: u32,
    used: u64,
    epoch: u64,
}

impl CpuSlot {
    const EMPTY: Self = Self {
        domain: 0,
        used: 0,
        epoch: u64::MAX,
    };
}

/// 按域 CPU 时间账本（纯状态机，host 可测）。
#[derive(Clone, Debug)]
pub struct CpuQuota {
    period_ns: u64,
    budget_ns: u64,
    slots: [CpuSlot; MAX_CPU_DOMAINS],
    count: usize,
    /// 观测到的节流次数（周期内首次超过预算）。
    throttles: u64,
    /// 周期滚动/补给次数。
    refills: u64,
    /// 已计费累计纳秒。
    charged_ns: u64,
}

impl CpuQuota {
    /// 构造空账本。
    pub const fn new(period_ns: u64, budget_ns: u64) -> Self {
        Self {
            period_ns,
            budget_ns,
            slots: [CpuSlot::EMPTY; MAX_CPU_DOMAINS],
            count: 0,
            throttles: 0,
            refills: 0,
            charged_ns: 0,
        }
    }

    /// 周期长度。
    pub const fn period_ns(&self) -> u64 {
        self.period_ns
    }

    /// 每周期预算。
    pub const fn budget_ns(&self) -> u64 {
        self.budget_ns
    }

    /// 观测到的节流次数。
    pub const fn throttles(&self) -> u64 {
        self.throttles
    }

    /// 观测到的周期补给次数。
    pub const fn refills(&self) -> u64 {
        self.refills
    }

    /// 累计计费纳秒。
    pub const fn charged_ns(&self) -> u64 {
        self.charged_ns
    }

    /// 某域当前周期已用时间；未登记或已跨周期返回 0。
    pub fn used(&self, domain: u32, now_ns: u64) -> u64 {
        let epoch = self.epoch(now_ns);
        self.slots[..self.count]
            .iter()
            .find(|slot| slot.domain == domain && slot.epoch == epoch)
            .map_or(0, |slot| slot.used)
    }

    /// 该域当前是否已超过本周期预算。内核域 0 永不节流。
    pub fn throttled(&self, domain: u32, now_ns: u64) -> bool {
        domain != 0 && self.used(domain, now_ns) > self.budget_ns
    }

    /// 记入 `delta_ns` 的实际执行时间，返回该域是否超限。内核域 0 只记账不节流。
    /// 单次计入后允许超过预算（判据为 `used > budget`）；到下一周期自动归零。
    pub fn charge(&mut self, domain: u32, delta_ns: u64, now_ns: u64) -> bool {
        if delta_ns == 0 {
            return self.throttled(domain, now_ns);
        }
        self.charged_ns = self.charged_ns.saturating_add(delta_ns);
        let epoch = self.epoch(now_ns);
        let index = match self.slots[..self.count]
            .iter()
            .position(|slot| slot.domain == domain)
        {
            Some(index) => index,
            None => {
                if self.count >= MAX_CPU_DOMAINS {
                    return false;
                }
                let index = self.count;
                self.slots[index] = CpuSlot {
                    domain,
                    used: 0,
                    epoch,
                };
                self.count += 1;
                index
            }
        };
        if self.slots[index].epoch != epoch {
            self.slots[index].epoch = epoch;
            self.slots[index].used = 0;
            self.refills += 1;
        }
        let was_throttled = domain != 0 && self.slots[index].used > self.budget_ns;
        self.slots[index].used = self.slots[index].used.saturating_add(delta_ns);
        let now_throttled = domain != 0 && self.slots[index].used > self.budget_ns;
        if now_throttled && !was_throttled {
            self.throttles += 1;
        }
        now_throttled
    }

    fn epoch(&self, now_ns: u64) -> u64 {
        now_ns.checked_div(self.period_ns).unwrap_or(0)
    }
}

static LIVE: StaticCell<CpuQuota> = StaticCell::new(CpuQuota::new(CPU_PERIOD_NS, CPU_BUDGET_NS));
static NOW_NS: AtomicU64 = AtomicU64::new(0);

/// 当前单调累计时钟（ns），只由计时钩子推进，用于周期补给判定。
pub fn now_ns() -> u64 {
    NOW_NS.load(Ordering::Relaxed)
}

/// 计时钩子：推进物理时钟并把 `delta_ns` 计入 `domain`。返回该域是否被节流。
pub fn tick(domain: u32, delta_ns: u64) -> bool {
    let now = NOW_NS
        .fetch_add(delta_ns, Ordering::Relaxed)
        .saturating_add(delta_ns);
    LIVE.with_mut(|quota| quota.charge(domain, delta_ns, now))
}

/// 当前周期该域是否已被节流。
pub fn throttled(domain: u32) -> bool {
    let now = NOW_NS.load(Ordering::Relaxed);
    LIVE.with(|quota| quota.throttled(domain, now))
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
}
