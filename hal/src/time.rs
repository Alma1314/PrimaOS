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

/// Earliest absolute counter value whose floor-converted reading reaches ns.
pub fn deadline_cycles(base: u64, ns: u64, hz: u64) -> Option<u64> {
    if hz == 0 || ns > i64::MAX as u64 {
        return None;
    }
    let delta = (u128::from(ns) * u128::from(hz)).div_ceil(1_000_000_000);
    base.checked_add(u64::try_from(delta).ok()?)
}

/// Single-writer projection. Only periodic watchdog observations count stalls.
#[derive(Default)]
pub struct CounterProgress {
    last: u64,
    watchdog: u64,
    stalled: u8,
    pub regressions: u64,
}

impl CounterProgress {
    pub fn observe(&mut self, cycles: u64, periodic: bool) -> Option<u64> {
        if self.stalled >= 2 {
            return None;
        }
        if cycles < self.last {
            self.regressions = self.regressions.saturating_add(1);
        }
        self.last = self.last.max(cycles);
        if periodic {
            self.stalled = if self.last == self.watchdog {
                self.stalled + 1
            } else {
                0
            };
            self.watchdog = self.last;
        }
        (self.stalled < 2).then_some(self.last)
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

#[cfg(test)]
mod deadline_tests {
    use super::*;
    #[test]
    fn inverse_rounds_up_without_early_expiry() {
        for hz in [3, 1_193_182, 2_000_000_001] {
            for ns in [1, 9_999_999, 10_000_000, 10_000_001] {
                let c = deadline_cycles(7, ns, hz).unwrap();
                assert!(ns_from_cycles(7, c, hz).unwrap() >= ns);
                assert!(ns_from_cycles(7, c - 1, hz).unwrap() < ns);
            }
        }
        assert_eq!(deadline_cycles(u64::MAX, 1, 1), None);
        assert_eq!(deadline_cycles(0, 1, 0), None);
    }
    #[test]
    fn regression_clamps_and_only_periodic_checks_fail_closed() {
        let mut p = CounterProgress::default();
        assert_eq!(p.observe(7, true), Some(7));
        assert_eq!(p.observe(6, false), Some(7));
        assert_eq!(p.regressions, 1);
        assert_eq!(p.observe(7, true), Some(7));
        assert_eq!(p.observe(7, true), None);
        assert_eq!(p.observe(8, true), None);
    }
}
