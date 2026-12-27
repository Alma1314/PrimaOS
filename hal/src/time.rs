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

/// Affine conversion from an AP counter to BSP cycles. Calibrate only at boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CounterProjection {
    pub local: u64,
    pub reference: u64,
    pub numerator: u64,
    pub denominator: u64,
}
impl CounterProjection {
    pub fn calibrate(a: [u64; 3], b: [u64; 3]) -> Option<Self> {
        let midpoint = |[lo, _, hi]: [u64; 3]| Some(lo + hi.checked_sub(lo)? / 2);
        let x = midpoint(a)?;
        let y = midpoint(b)?;
        let numerator = y.checked_sub(x)?;
        let denominator = b[1].checked_sub(a[1])?;
        if numerator == 0 || denominator == 0 {
            return None;
        }
        if [a, b].iter().all(|t| (t[0]..=t[2]).contains(&t[1])) {
            return Some(Self {
                local: 0,
                reference: 0,
                numerator: 1,
                denominator: 1,
            });
        }
        // Reject noisy brackets and rates outside a factor of two.
        if [a, b].iter().any(|t| t[2] - t[0] > numerator / 1000)
            || numerator.abs_diff(denominator) > numerator.min(denominator)
        {
            return None;
        }
        Some(Self {
            local: b[1],
            reference: y,
            numerator,
            denominator,
        })
    }
    pub fn project(self, cycles: u64) -> Option<u64> {
        let scaled = (u128::from(cycles.checked_sub(self.local)?) * u128::from(self.numerator))
            .checked_div(u128::from(self.denominator))?;
        self.reference.checked_add(u64::try_from(scaled).ok()?)
    }
}
#[test]
fn offset_and_frequency_projection_rejects_bad_samples() {
    let p = CounterProjection::calibrate([99, 1000, 101], [10099, 6000, 10101]).unwrap();
    assert_eq!(p.project(6500), Some(11100));
    assert_eq!(p.project(5999), None);
    assert_eq!(p.project(u64::MAX), None);
    assert_eq!(
        CounterProjection::calibrate([99, 100, 101], [199, 200, 201])
            .unwrap()
            .project(999),
        Some(999)
    );
    assert_eq!(CounterProjection::calibrate([0, 1, 0], [2, 1, 2]), None);
    assert_eq!(CounterProjection::calibrate([1, 1, 0], [2, 3, 4]), None);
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
