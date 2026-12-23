//! DG-1：统一单调物理时间域（TSC → ns）。
//!
//! 只供实现层期限使用；不产生 COSIR 抽象状态。时间源未校准（`hz` 未知）时
//! 调用方必须退化为迭代 backstop，不得假定时间可用。回退/溢出不得静默当作
//! 正常前进：`Clock` 返回上次值并计数，由探针与报告检查。

use core::sync::atomic::{AtomicU64, Ordering};

/// 期限常量：单次 shootdown 等待的物理上限。迭代上限仍是独立 backstop。
pub const ACK_DEADLINE_NS: u64 = 1_000_000_000;
/// 期限常量：组退出停核屏障的物理上限。
pub const QUIESCE_DEADLINE_NS: u64 = 1_000_000_000;

/// 观测到的回退/溢出次数（跨所有 `Clock`）。
static REGRESSIONS: AtomicU64 = AtomicU64::new(0);

/// 纯转换：`cycles` 相对 `base` 的经过时间（ns）。
///
/// `hz == 0`、回退（`cycles < base`）或结果超出 `u64` 时返回 `None`。
pub fn ns_from_cycles(base: u64, cycles: u64, hz: u64) -> Option<u64> {
    if hz == 0 {
        return None;
    }
    let delta = u64::checked_sub(cycles, base)?;
    let ns = u128::from(delta) * 1_000_000_000u128 / u128::from(hz);
    u64::try_from(ns).ok()
}

/// 时间源是否已校准（镜像显式启动过校准）。
pub fn calibrated() -> bool {
    crate::preempt::timestamp_hz().is_some()
}

/// 至今观测到的回退/溢出次数。
pub fn regressions() -> u64 {
    REGRESSIONS.load(Ordering::Acquire)
}

/// 一次等待使用的单调时钟。`start` 只取一次 `hz`，循环内只读 TSC。
pub struct Clock {
    hz: u64,
    base: u64,
    last: u64,
}

impl Clock {
    /// 未校准或 `hz` 为 0 时返回 `None`。
    pub fn start() -> Option<Self> {
        let hz = crate::preempt::timestamp_hz()?;
        if hz == 0 {
            return None;
        }
        Some(Self {
            hz,
            base: prima_ostd::arch::timestamp_counter(),
            last: 0,
        })
    }

    /// 相对 `start` 的单调经过时间（ns）；回退/溢出返回上次值并计数。
    pub fn elapsed_ns(&mut self) -> u64 {
        let now = prima_ostd::arch::timestamp_counter();
        match ns_from_cycles(self.base, now, self.hz) {
            Some(ns) if ns > self.last => self.last = ns,
            Some(_) => {}
            None => {
                REGRESSIONS.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_uses_hz_and_handles_frequency_difference() {
        assert_eq!(ns_from_cycles(0, 1_000, 1_000), Some(1_000_000_000));
        assert_eq!(ns_from_cycles(0, 1_000, 2_000), Some(500_000_000));
        assert_eq!(ns_from_cycles(100, 200, 1_000), Some(100_000_000));
    }

    #[test]
    fn per_core_epoch_offset_shifts_elapsed_time() {
        // 同一绝对 cycle、不同 epoch 等价于不同 CPU 的启动偏移。
        assert_eq!(ns_from_cycles(1_000, 2_000, 1_000), Some(1_000_000_000));
        assert_eq!(ns_from_cycles(1_500, 2_000, 1_000), Some(500_000_000));
    }

    #[test]
    fn regression_and_zero_hz_are_rejected() {
        assert_eq!(ns_from_cycles(100, 50, 1_000), None);
        assert_eq!(ns_from_cycles(0, 10, 0), None);
    }

    #[test]
    fn overflow_saturates_to_none() {
        // u64::MAX cycles at 1 Hz is ~1.8e28 ns, beyond u64.
        assert_eq!(ns_from_cycles(0, u64::MAX, 1), None);
    }
}
