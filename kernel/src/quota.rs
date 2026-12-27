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
        if domain == 0 {
            return false;
        }
        let epoch = self.epoch(now_ns);
        let active = &self.slots[..self.count];
        if let Some(slot) = active.iter().find(|slot| slot.domain == domain) {
            return slot.epoch == epoch && slot.used > self.budget_ns;
        }
        self.count == MAX_CPU_DOMAINS && active.iter().all(|slot| slot.epoch == epoch)
    }

    /// Charge a half-open execution interval. The caller serializes wall
    /// time across CPUs. A delayed sample still contributes to the total,
    /// but can neither rewind nor consume a later epoch's budget.
    pub fn charge_interval(&mut self, domain: u32, start: u64, end: u64, now: u64) -> bool {
        let elapsed = end.saturating_sub(start);
        let epoch_start = self.epoch(now).saturating_mul(self.period_ns);
        let active = end.min(now).saturating_sub(start.max(epoch_start));
        self.charged_ns = self.charged_ns.saturating_add(elapsed - active);
        self.charge(domain, active, now)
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
                let index = if self.count < MAX_CPU_DOMAINS {
                    self.count += 1;
                    self.count - 1
                } else if let Some(index) = self.slots.iter().position(|slot| slot.epoch < epoch) {
                    index
                } else {
                    // Never evict another domain's active budget.
                    return domain != 0;
                };
                self.slots[index] = CpuSlot {
                    domain,
                    used: 0,
                    epoch,
                };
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

    /// 退役一个域槽（P4 / 7.1-R：能力空间 id 被新 incarnation 复用前清除旧账）。
    ///
    /// 只移除 `domain` 的槽位：旧代次的 `used`/节流状态不再计入新同 id 域；
    /// 内核域 0 永不退役且返回 `false`；未知域无副作用返回 `false`。
    /// 槽位腾出后，下一周期/新域可重新准入（`count < MAX_CPU_DOMAINS`）。
    pub fn retire_domain(&mut self, domain: u32) -> bool {
        if domain == 0 {
            return false;
        }
        let Some(index) = self.slots[..self.count]
            .iter()
            .position(|slot| slot.domain == domain)
        else {
            return false;
        };
        for shift in index..self.count - 1 {
            self.slots[shift] = self.slots[shift + 1];
        }
        self.count -= 1;
        self.slots[self.count] = CpuSlot::EMPTY;
        true
    }

    fn epoch(&self, now_ns: u64) -> u64 {
        now_ns.checked_div(self.period_ns).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_intervals_add_cpu_time_without_advancing_wall_time() {
        let mut q = CpuQuota::new(100, 50);
        assert!(!q.charge_interval(1, 10, 35, 35));
        assert!(!q.charge_interval(1, 10, 35, 35));
        assert!(q.charge_interval(1, 35, 36, 36));
        assert!(!q.throttled(2, 36));
        assert_eq!(q.used(1, 36), 51);
        assert!(!q.throttled(1, 100));
    }
    #[test]
    fn delayed_and_straddling_samples_do_not_rewind_or_double_charge() {
        let mut q = CpuQuota::new(100, 50);
        q.charge_interval(1, 85, 110, 110);
        q.charge_interval(1, 60, 94, 110);
        q.charge_interval(1, 120, 119, 120);
        assert_eq!(q.used(1, 120), 10);
        assert_eq!(q.charged_ns(), 59);
    }
    #[test]
    fn saturated_table_preserves_live_budgets_and_recycles_expired_slots() {
        let mut q = CpuQuota::new(100, 50);
        for id in 1..=MAX_CPU_DOMAINS as u32 {
            assert!(!q.charge(id, 50, 50));
        }
        assert!(q.charge(77, 1, 51));
        assert!(q.throttled(77, 51));
        assert!(!q.throttled(0, 51));
        assert_eq!(q.used(1, 51), 50);
        assert!(!q.charge(77, 1, 101));
        assert_eq!(q.used(77, 101), 1);
    }

    #[test]
    fn reused_domain_id_starts_clean_after_retire() {
        let mut q = CpuQuota::new(100, 50);
        // 旧 incarnation 超预算被节流；另一域保持独立。
        assert!(q.charge(5, 51, 50));
        assert!(q.throttled(5, 50));
        assert!(!q.charge(6, 20, 50));
        assert!(q.retire_domain(5));
        assert!(!q.retire_domain(5), "second retire is a no-op");
        assert_eq!(q.used(5, 50), 0);
        assert!(!q.throttled(5, 50), "reused id must not inherit throttle");
        // 新同 id 域在同周期内可重新用满预算；不复用旧用量。
        assert!(!q.charge(5, 25, 50));
        assert!(!q.throttled(5, 50));
        assert_eq!(q.used(5, 50), 25);
        assert_eq!(q.used(6, 50), 20, "other domains untouched");
        assert!(q.charge(5, 26, 50));
        assert!(q.throttled(5, 50));
        assert_eq!(q.used(5, 50), 51);
        // 退役未知域与内核域为无副作用拒绝；其他域不受影响。
        assert!(!q.retire_domain(0));
        assert!(!q.retire_domain(99));
        assert_eq!(q.used(6, 50), 20);
    }

    #[test]
    fn retire_frees_a_saturated_slot_for_a_new_domain() {
        let mut q = CpuQuota::new(100, 50);
        for id in 1..=MAX_CPU_DOMAINS as u32 {
            assert!(!q.charge(id, 50, 50));
        }
        // 满表同周期内新域会 fail-closed 为超限；退役一个槽后可正常准入。
        assert!(q.charge(77, 1, 51));
        assert!(q.throttled(77, 51));
        assert!(q.retire_domain(MAX_CPU_DOMAINS as u32));
        assert!(!q.charge(77, 1, 51));
        assert!(!q.throttled(77, 51));
        assert_eq!(q.used(77, 51), 1);
    }
}
