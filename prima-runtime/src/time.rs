//! Physical time is independent of the abstract Timer clock.
use crate::{Error, Result, Runtime, SyscallTransport};
use prima_abi::syscall::{SYS_MONO_NOW_NS, SYS_WAIT_UNTIL_NS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MonoNs(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpanNs(pub u64);

impl MonoNs {
    pub fn checked_add(self, span: SpanNs) -> Result<Self> {
        self.0
            .checked_add(span.0)
            .filter(|n| *n <= i64::MAX as u64)
            .map(Self)
            .ok_or(Error::InvalidInput)
    }
}

impl<T: SyscallTransport> Runtime<T> {
    /// Call physical_time_enable first.
    pub fn mono_now_ns(&self) -> Result<MonoNs> {
        let raw = self.call(SYS_MONO_NOW_NS, [0; 6])?;
        if raw > i64::MAX as u64 {
            return Err(Error::InvalidResponse);
        }
        Ok(MonoNs(raw))
    }
    pub fn wait_until_ns(&self, deadline: MonoNs) -> Result<()> {
        if deadline.0 > i64::MAX as u64 {
            return Err(Error::InvalidInput);
        }
        match self.call(SYS_WAIT_UNTIL_NS, [deadline.0, 0, 0, 0, 0, 0])? {
            1 => Ok(()),
            _ => Err(Error::InvalidResponse),
        }
    }
    /// Measured wake lateness and whether it exceeded the caller's budget.
    pub fn wait_with_budget(&self, deadline: MonoNs, budget: SpanNs) -> Result<(SpanNs, bool)> {
        self.wait_until_ns(deadline)?;
        let late = self
            .mono_now_ns()?
            .0
            .checked_sub(deadline.0)
            .ok_or(Error::InvalidResponse)?;
        Ok((SpanNs(late), late > budget.0))
    }
    pub fn sleep_for_ns(&self, span: SpanNs) -> Result<()> {
        self.wait_until_ns(self.mono_now_ns()?.checked_add(span)?)
    }
}

/// POSIX seconds and a normalized subsecond part. No native-layout wire casts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnixTime {
    pub sec: i64,
    pub nsec: u32,
}

impl UnixTime {
    pub fn advance(self, elapsed: SpanNs) -> Result<Self> {
        if self.nsec >= 1_000_000_000 {
            return Err(Error::InvalidInput);
        }
        let total =
            i128::from(self.sec) * 1_000_000_000 + i128::from(self.nsec) + i128::from(elapsed.0);
        Ok(Self {
            sec: i64::try_from(total.div_euclid(1_000_000_000)).map_err(|_| Error::InvalidInput)?,
            nsec: total.rem_euclid(1_000_000_000) as u32,
        })
    }
}

/// Compact calendar view for the managed C client. Bit 62 marks a reply,
/// seconds occupy 32 bits and the lower 30 bits carry normalized ns.
pub const BOOTTIME_QUERY: u64 = 0x434c_0000_0000_0002;
pub const CALENDAR_QUERY: u64 = 0x434c_0000_0000_0001;
pub const CALENDAR_UNSYNCED: u64 = 0x434c_0000_ffff_ffff;
pub fn calendar_reply(time: UnixTime) -> Result<u64> {
    let sec = u32::try_from(time.sec).map_err(|_| Error::InvalidInput)?;
    if time.nsec >= 1_000_000_000 {
        return Err(Error::InvalidInput);
    }
    Ok((1 << 62) | (u64::from(sec) << 30) | u64::from(time.nsec))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Mock;
    impl SyscallTransport for Mock {
        fn invoke(
            &self,
            number: u64,
            args: [u64; 6],
        ) -> core::result::Result<u64, crate::TransportError> {
            match number {
                SYS_MONO_NOW_NS => Ok(9_500_000),
                SYS_WAIT_UNTIL_NS => {
                    assert_eq!(args, [10_500_000, 0, 0, 0, 0, 0]);
                    Ok((-4i64) as u64)
                }
                _ => panic!(),
            }
        }
    }
    #[test]
    fn relative_sleep_preserves_fraction_and_reports_interruption() {
        let rt = Runtime::new(Mock);
        assert_eq!(rt.sleep_for_ns(SpanNs(1_000_000)), Err(Error::Interrupted));
        assert_eq!(rt.sleep_for_ns(SpanNs(u64::MAX)), Err(Error::InvalidInput));
        assert_eq!(rt.wait_until_ns(MonoNs(1 << 63)), Err(Error::InvalidInput));
    }
}
