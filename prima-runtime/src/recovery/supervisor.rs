//! DG-5-4：最小监督者的重启预算状态机（host 片）。
//!
//! 只冻结“何时重启、退避多久、何时放弃”的纯策略；不创建 Task、不持段、不与
//! 内核交互。调用方提供单调毫秒时间并在每次观察到失败/成功时推进本状态机。
//! 内核不承载重启决策，策略留在用户态监督任务。

/// 默认配置：最多 5 次重启，退避 10 ms 起翻倍、上限 1000 ms，总期限 10 s。
///
/// 数值是可测参数，不是性能门槛；测量后可调，但不得改为无限重试。
pub const DEFAULT_MAX_RESTARTS: u32 = 5;
pub const DEFAULT_BASE_DELAY_MS: u32 = 10;
pub const DEFAULT_MAX_DELAY_MS: u32 = 1000;
pub const DEFAULT_DEADLINE_MS: u64 = 10_000;

/// 监督者配置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestartPolicy {
    max_restarts: u32,
    base_delay_ms: u32,
    max_delay_ms: u32,
    deadline_ms: u64,
}

impl RestartPolicy {
    /// 构造配置；`max_delay_ms` 提升到不小于 `base_delay_ms`，避免退避倒退。
    pub const fn new(
        max_restarts: u32,
        base_delay_ms: u32,
        max_delay_ms: u32,
        deadline_ms: u64,
    ) -> Self {
        Self {
            max_restarts,
            base_delay_ms,
            max_delay_ms: if max_delay_ms < base_delay_ms {
                base_delay_ms
            } else {
                max_delay_ms
            },
            deadline_ms,
        }
    }

    pub const fn defaults() -> Self {
        Self::new(
            DEFAULT_MAX_RESTARTS,
            DEFAULT_BASE_DELAY_MS,
            DEFAULT_MAX_DELAY_MS,
            DEFAULT_DEADLINE_MS,
        )
    }

    pub const fn max_restarts(&self) -> u32 {
        self.max_restarts
    }

    pub const fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }
}

/// 失败后的决定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartDecision {
    /// 在 `delay_ms` 后以新 epoch 重启。
    Restart { epoch: u32, delay_ms: u32 },
    /// 预算耗尽；系统进入显式降级，不再自动重启。
    GiveUp(GiveUpReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiveUpReason {
    /// 连续重启次数达到上限。
    RestartsExhausted,
    /// 从本轮首次失败起超过总期限。
    DeadlineExceeded,
    /// 重启 epoch 耗尽（`u32` 溢出）；不静默回绕。
    EpochExhausted,
}

/// 监督者预算状态：连续失败计数、本轮首次失败时间与下一 epoch。
#[derive(Clone, Copy, Debug)]
pub struct Supervisor {
    policy: RestartPolicy,
    /// 当前运行实例的 epoch；0 表示尚未成功启动。
    running_epoch: u32,
    /// 本轮连续重启次数。
    restarts: u32,
    /// 本轮首次失败时间（单调毫秒）。
    first_failure_ms: Option<u64>,
}

impl Supervisor {
    pub const fn new(policy: RestartPolicy, initial_epoch: u32) -> Self {
        Self {
            policy,
            running_epoch: initial_epoch,
            restarts: 0,
            first_failure_ms: None,
        }
    }

    pub fn running_epoch(&self) -> u32 {
        self.running_epoch
    }

    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// 观察到成功启动：重置连续失败计数与本轮期限。
    pub fn on_success(&mut self, epoch: u32) {
        self.running_epoch = epoch;
        self.restarts = 0;
        self.first_failure_ms = None;
    }

    /// 外部原因（如管理器重启）使实例 epoch 前进但不消耗、不清零重启预算。
    /// 只接受严格更大的 epoch；后续失败从该 epoch 递增，耗尽仍 fail-closed。
    pub fn advance_epoch_to(&mut self, epoch: u32) -> bool {
        if epoch <= self.running_epoch {
            return false;
        }
        self.running_epoch = epoch;
        true
    }

    /// 观察到实例失败：返回重启或放弃。`now_ms` 必须是单调时间。
    pub fn on_failure(&mut self, now_ms: u64) -> RestartDecision {
        let first = *self.first_failure_ms.get_or_insert(now_ms);
        if now_ms.saturating_sub(first) >= self.policy.deadline_ms {
            return RestartDecision::GiveUp(GiveUpReason::DeadlineExceeded);
        }
        if self.restarts >= self.policy.max_restarts {
            return RestartDecision::GiveUp(GiveUpReason::RestartsExhausted);
        }
        let Some(next_epoch) = self.running_epoch.checked_add(1) else {
            return RestartDecision::GiveUp(GiveUpReason::EpochExhausted);
        };
        let attempt = self.restarts.min(31);
        let delay_ms = self
            .policy
            .base_delay_ms
            .saturating_mul(1u32 << attempt)
            .min(self.policy.max_delay_ms);
        self.restarts += 1;
        self.running_epoch = next_epoch;
        RestartDecision::Restart {
            epoch: next_epoch,
            delay_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_caps_and_gives_up_after_the_restart_budget() {
        let mut supervisor = Supervisor::new(RestartPolicy::new(3, 10, 25, 10_000), 1);
        assert_eq!(
            supervisor.on_failure(0),
            RestartDecision::Restart {
                epoch: 2,
                delay_ms: 10
            }
        );
        assert_eq!(
            supervisor.on_failure(1),
            RestartDecision::Restart {
                epoch: 3,
                delay_ms: 20
            }
        );
        assert_eq!(
            supervisor.on_failure(2),
            RestartDecision::Restart {
                epoch: 4,
                delay_ms: 25
            }
        );
        assert_eq!(
            supervisor.on_failure(3),
            RestartDecision::GiveUp(GiveUpReason::RestartsExhausted)
        );
        assert_eq!(supervisor.running_epoch(), 4, "放弃后不再发布新 epoch");
    }

    #[test]
    fn total_deadline_is_measured_from_the_first_failure_in_the_streak() {
        let mut supervisor = Supervisor::new(RestartPolicy::new(100, 10, 20, 100), 1);
        assert!(matches!(
            supervisor.on_failure(0),
            RestartDecision::Restart { .. }
        ));
        assert!(matches!(
            supervisor.on_failure(40),
            RestartDecision::Restart { .. }
        ));
        assert_eq!(
            supervisor.on_failure(100),
            RestartDecision::GiveUp(GiveUpReason::DeadlineExceeded)
        );
    }

    #[test]
    fn a_successful_start_resets_the_streak_and_keeps_epochs_monotonic() {
        let mut supervisor = Supervisor::new(RestartPolicy::new(2, 10, 100, 1_000), 1);
        assert!(matches!(
            supervisor.on_failure(0),
            RestartDecision::Restart { epoch: 2, .. }
        ));
        supervisor.on_success(2);
        assert_eq!(supervisor.restarts(), 0);
        assert_eq!(
            supervisor.on_failure(500),
            RestartDecision::Restart {
                epoch: 3,
                delay_ms: 10
            },
            "成功启动后重新计算退避与期限"
        );
    }

    #[test]
    fn epoch_exhaustion_fails_closed_without_wrapping() {
        let mut supervisor = Supervisor::new(RestartPolicy::new(10, 1, 1, 10_000), u32::MAX);
        assert_eq!(
            supervisor.on_failure(0),
            RestartDecision::GiveUp(GiveUpReason::EpochExhausted)
        );
    }

    #[test]
    fn external_epoch_advance_keeps_the_budget_and_stays_monotonic() {
        let mut supervisor = Supervisor::new(RestartPolicy::new(2, 10, 100, 10_000), 1);
        assert!(matches!(
            supervisor.on_failure(0),
            RestartDecision::Restart { epoch: 2, .. }
        ));
        assert!(!supervisor.advance_epoch_to(2), "must strictly advance");
        assert!(!supervisor.advance_epoch_to(1), "never moves backwards");
        assert!(supervisor.advance_epoch_to(5));
        assert_eq!(supervisor.restarts(), 1, "advance consumes no budget");
        assert_eq!(
            supervisor.on_failure(1),
            RestartDecision::Restart {
                epoch: 6,
                delay_ms: 20
            },
            "next failure continues from the advanced epoch"
        );
        assert_eq!(
            supervisor.on_failure(2),
            RestartDecision::GiveUp(GiveUpReason::RestartsExhausted)
        );
        let mut exhausted = Supervisor::new(RestartPolicy::new(10, 1, 1, 10_000), 1);
        assert!(exhausted.advance_epoch_to(u32::MAX));
        assert_eq!(
            exhausted.on_failure(0),
            RestartDecision::GiveUp(GiveUpReason::EpochExhausted)
        );
    }
}
