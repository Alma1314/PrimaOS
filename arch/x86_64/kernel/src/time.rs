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

pub use prima_hal::time::ns_from_cycles;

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
            base: prima_x86_64_ostd::arch::timestamp_counter(),
            last: 0,
        })
    }

    /// 相对 `start` 的单调经过时间（ns）；回退/溢出返回上次值并计数。
    pub fn elapsed_ns(&mut self) -> u64 {
        let now = prima_x86_64_ostd::arch::timestamp_counter();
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
