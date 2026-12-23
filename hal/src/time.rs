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
