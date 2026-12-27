//! Serialized calendar state. Only the service task holds the RTC device.
//! IPC readers have no operation that can supply or replace an anchor.
use prima_runtime::{
    Error, Result, Runtime, SyscallTransport,
    time::{MonoNs, SpanNs, UnixTime},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    RtcUtc,
    Administrator,
    Network,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    pub instance: u64,
    pub version: u64,
    pub mono: MonoNs,
    pub unix: UnixTime,
    pub source: Source,
    pub sampling_error: SpanNs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub anchor: Anchor,
    pub sampled_at: MonoNs,
    pub time: UnixTime,
}

pub struct Calendar {
    instance: u64,
    writer: u64,
    anchor: Option<Anchor>,
    last_adjustment: Option<i128>,
    suspended_ns: u64,
    pending: Option<(MonoNs, u64)>,
}

impl Calendar {
    pub const fn new(instance: u64, writer: u64) -> Self {
        Self {
            instance,
            writer,
            anchor: None,
            last_adjustment: None,
            suspended_ns: 0,
            pending: None,
        }
    }

    pub fn last_adjustment_ns(&self) -> Option<i128> {
        self.last_adjustment
    }

    pub fn update(&mut self, authenticated_sender: u64, next: Anchor) -> Result<()> {
        if self.writer == 0 || authenticated_sender != self.writer {
            return Err(Error::Denied);
        }
        if self.instance == 0
            || next.instance != self.instance
            || next.version == 0
            || self
                .anchor
                .is_some_and(|old| next.version <= old.version || next.mono < old.mono)
        {
            return Err(Error::InvalidInput);
        }
        next.unix.advance(SpanNs(0))?;
        let adjustment = if self.anchor.is_some() {
            let old = self.read(next.mono)?.time;
            Some(
                (i128::from(next.unix.sec) - i128::from(old.sec)) * 1_000_000_000
                    + i128::from(next.unix.nsec)
                    - i128::from(old.nsec),
            )
        } else {
            None
        };
        self.pending = None;
        self.anchor = Some(next);
        self.last_adjustment = adjustment;
        Ok(())
    }

    /// Platform callback. The external counter must keep running across suspend.
    pub fn prepare_suspend(&mut self, sender: u64, now: MonoNs, external_ns: u64) -> Result<()> {
        if sender == 0 || sender != self.writer {
            return Err(Error::Denied);
        }
        self.read(now)?;
        if self.pending.is_some() {
            return Err(Error::Again);
        }
        self.pending = Some((now, external_ns));
        Ok(())
    }
    pub fn resume(&mut self, sender: u64, now: MonoNs, external_ns: u64) -> Result<()> {
        if sender == 0 || sender != self.writer {
            return Err(Error::Denied);
        }
        let (start, external) = self.pending.ok_or(Error::Again)?;
        let active = now.0.checked_sub(start.0).ok_or(Error::InvalidInput)?;
        let gap = external_ns
            .checked_sub(external)
            .and_then(|n| n.checked_sub(active))
            .ok_or(Error::InvalidInput)?;
        let total = self
            .suspended_ns
            .checked_add(gap)
            .ok_or(Error::InvalidInput)?;
        now.0.checked_add(total).ok_or(Error::InvalidInput)?;
        let s = self.read(now)?;
        self.update(
            sender,
            Anchor {
                mono: now,
                unix: s.time.advance(SpanNs(gap))?,
                version: s.anchor.version.checked_add(1).ok_or(Error::InvalidInput)?,
                ..s.anchor
            },
        )?;
        self.suspended_ns = total;
        Ok(())
    }
    pub fn boot_time_ns(&self, now: MonoNs) -> Result<SpanNs> {
        now.0
            .checked_add(self.suspended_ns)
            .map(SpanNs)
            .ok_or(Error::InvalidInput)
    }
    pub fn read(&self, now: MonoNs) -> Result<Snapshot> {
        let anchor = self.anchor.ok_or(Error::Again)?;
        let elapsed = now.0.checked_sub(anchor.mono.0).ok_or(Error::Again)?;
        Ok(Snapshot {
            anchor,
            sampled_at: now,
            time: anchor.unix.advance(SpanNs(elapsed))?,
        })
    }

    /// Called only on the explicitly configured UTC platform. Never poll UIP
    /// indefinitely or use a guessed century. Two equal samples reject rollover.
    pub fn initialize_rtc<T: SyscallTransport>(&mut self, rt: &Runtime<T>) -> Result<()> {
        if self.anchor.is_some() {
            return Ok(());
        }
        let me = rt.task_cookie(rt.task_id()?)?;
        if me == 0 || me != self.writer {
            return Err(Error::Denied);
        }
        rt.physical_time_enable()?;
        let rtc = rt.dev_ioport_create(0x70, 2)?;
        let read = |reg| {
            rt.dev_ioport_out(rtc, 0x70, reg)?;
            rt.dev_ioport_in(rtc, 0x71)
        };
        let sample = || -> Result<[u8; 8]> {
            if read(10)? & 128 != 0 || read(13)? & 128 == 0 {
                return Err(Error::Again);
            }
            let data = [
                read(11)?,
                read(0x32)?,
                read(9)?,
                read(8)?,
                read(7)?,
                read(4)?,
                read(2)?,
                read(0)?,
            ];
            if read(10)? & 128 != 0 {
                return Err(Error::Again);
            }
            Ok(data)
        };
        let result = (|| {
            for _ in 0..4 {
                let start = rt.mono_now_ns()?;
                let (Ok(a), Ok(b)) = (sample(), sample()) else {
                    continue;
                };
                let end = rt.mono_now_ns()?;
                if a != b {
                    continue;
                }
                let width = end.0.checked_sub(start.0).ok_or(Error::Again)?;
                if width >= 1_000_000_000 {
                    continue;
                }
                return self.update(
                    me,
                    Anchor {
                        instance: self.instance,
                        version: 1,
                        mono: MonoNs(start.0 + width / 2),
                        unix: decode_rtc(a)?,
                        source: Source::RtcUtc,
                        sampling_error: SpanNs(1_000_000_000 + width.div_ceil(2)),
                    },
                );
            }
            Err(Error::Again)
        })();
        let _ = rt.dev_destroy(rtc);
        let _ = rt.cap_drop(rtc);
        result
    }
}

fn decode_rtc(
    [status, century, year, month, day, hour, minute, second]: [u8; 8],
) -> Result<UnixTime> {
    if status & 0x82 != 2 {
        return Err(Error::InvalidInput);
    }
    let number = |n: u8| -> Result<i64> {
        let value = if status & 4 != 0 {
            n
        } else {
            if n & 15 > 9 || n >> 4 > 9 {
                return Err(Error::InvalidInput);
            }
            (n >> 4) * 10 + (n & 15)
        };
        Ok(i64::from(value))
    };
    let year_part = number(year)?;
    let year = number(century)? * 100 + year_part;
    let month = number(month)?;
    let day = number(day)?;
    let (hour, minute, second) = (number(hour)?, number(minute)?, number(second)?);
    if year_part > 99
        || !(1970..=2099).contains(&year)
        || !(1..=12).contains(&month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(Error::InvalidInput);
    }
    // 2000 is a leap year. 1900 and 2100 are outside this RTC profile.
    let months = [
        31,
        28 + i64::from(year % 4 == 0),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let index = month as usize - 1;
    if !(1..=months[index]).contains(&day) {
        return Err(Error::InvalidInput);
    }
    let days =
        (year - 1970) * 365 + (year - 1) / 4 - 1969 / 4 + months[..index].iter().sum::<i64>() + day
            - 1;
    Ok(UnixTime {
        sec: days * 86400 + hour * 3600 + minute * 60 + second,
        nsec: 0,
    })
}

#[cfg(all(feature = "network-time", target_arch = "x86_64"))]
impl Calendar {
    pub fn sync_network(&mut self, rt: &Runtime<prima_runtime::X86_64Transport>) -> Result<()> {
        use prima_runtime::sntp;
        let old = self.anchor.ok_or(Error::Again)?;
        if old.source == Source::Network {
            return Ok(());
        }
        let mut dev =
            prima_drivers::net::NetDevice::open(rt, 0x0000_0e80_0000_0000, 0x0000_0e80_0010_0000)?;
        let sample = (|| {
            if dev.mac() != sntp::MAC {
                return Err(Error::Denied);
            }
            let start = rt.mono_now_ns()?;
            let sent = self.read(start)?.time;
            let tx = dev.send_frame(rt, &sntp::request(sent))?;
            dev.wait_tx(rt, tx, 4_000_000)?;
            let mut frame = [0; 1514];
            for poll in 0..4_000_000 {
                if poll % 256 == 0 {
                    if rt.mono_now_ns()?.0.saturating_sub(start.0) > 2_000_000_000 {
                        return Err(Error::Again);
                    }
                    rt.yield_task()?;
                }
                if let Some(n) = dev.receive_frame(rt, &mut frame)? {
                    let elapsed = rt
                        .mono_now_ns()?
                        .0
                        .checked_sub(start.0)
                        .ok_or(Error::Again)?;
                    let unix =
                        sntp::validate(&frame[..n], sent, elapsed).ok_or(Error::InvalidInput)?;
                    return Ok(Anchor {
                        mono: MonoNs(start.0 + elapsed / 2),
                        unix,
                        source: Source::Network,
                        version: old.version.checked_add(1).ok_or(Error::InvalidInput)?,
                        sampling_error: SpanNs(elapsed.div_ceil(2) + 1),
                        ..old
                    });
                }
            }
            Err(Error::Again)
        })();
        dev.close(rt)?;
        self.update(rt.task_cookie(rt.task_id()?)?, sample?)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn suspend_only_adds_missing_elapsed_time_once() {
        let mut clock = Calendar::new(1, 2);
        clock
            .update(
                2,
                Anchor {
                    instance: 1,
                    version: 1,
                    mono: MonoNs(0),
                    unix: UnixTime { sec: 1, nsec: 0 },
                    source: Source::Administrator,
                    sampling_error: SpanNs(0),
                },
            )
            .unwrap();
        clock.prepare_suspend(2, MonoNs(10), 100).unwrap();
        assert_eq!(clock.resume(3, MonoNs(20), 200), Err(Error::Denied));
        assert_eq!(clock.resume(2, MonoNs(20), 105), Err(Error::InvalidInput));
        clock.resume(2, MonoNs(20), 200).unwrap();
        assert_eq!(clock.boot_time_ns(MonoNs(20)), Ok(SpanNs(110)));
        assert_eq!(clock.read(MonoNs(20)).unwrap().time.nsec, 110);
        assert_eq!(clock.resume(2, MonoNs(20), 200), Err(Error::Again));
    }

    use super::*;
    #[test]
    fn rtc_modes_dates_and_rollover() {
        assert_eq!(
            decode_rtc([2, 0x20, 0x24, 1, 1, 0, 0, 0]).unwrap().sec,
            1_704_067_200
        );
        assert_eq!(decode_rtc([6, 19, 70, 1, 1, 0, 0, 0]).unwrap().sec, 0);
        assert!(decode_rtc([6, 20, 0, 2, 29, 23, 59, 59]).is_ok());
        assert!(decode_rtc([6, 20, 1, 2, 29, 23, 59, 59]).is_err());
        assert!(decode_rtc([2, 0x20, 0x24, 1, 1, 0, 0, 0x1a]).is_err());
    }
    #[test]
    fn update_is_atomic_and_restarts_have_no_epoch() {
        let mut service = Calendar::new(7, 3);
        let mut a = Anchor {
            instance: 7,
            version: 1,
            mono: MonoNs(2),
            unix: UnixTime {
                sec: -1,
                nsec: 999_999_999,
            },
            source: Source::Administrator,
            sampling_error: SpanNs(1),
        };
        assert_eq!(service.read(MonoNs(2)), Err(Error::Again));
        assert_eq!(service.update(4, a), Err(Error::Denied));
        service.update(3, a).unwrap();
        assert_eq!(
            service.read(MonoNs(3)).unwrap().time,
            UnixTime { sec: 0, nsec: 0 }
        );
        assert_eq!(service.update(3, a), Err(Error::InvalidInput));
        a.version = 2;
        a.mono = MonoNs(3);
        service.update(3, a).unwrap();
        assert_eq!(service.last_adjustment_ns(), Some(-1));
        a.version = 3;
        a.unix.nsec = 1_000_000_000;
        assert_eq!(service.update(3, a), Err(Error::InvalidInput));
        assert_eq!(service.read(MonoNs(3)).unwrap().anchor.version, 2);
        let mut restarted = Calendar::new(8, 3);
        assert!(restarted.update(3, a).is_err());
        assert_eq!(restarted.read(MonoNs(3)), Err(Error::Again));
        assert!(
            UnixTime {
                sec: i64::MAX,
                nsec: 999_999_999
            }
            .advance(SpanNs(1))
            .is_err()
        );
    }
}
