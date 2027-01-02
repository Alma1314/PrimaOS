//! 8259 IRQ delivery. Hardware entries mask one-shot device lines and retain a
//! coalesced pending bit until the ordinary exception mailbox can accept it.
use crate::{bootstrap, syscall};
use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
static INITIALIZED: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicU16 = AtomicU16::new(0);

/// DG-7-2d：每线预算窗口（PIT tick，约 10 ms）。
pub const BUDGET_WINDOW_TICKS: u64 = 1;
/// 每窗口最多硬件投递次数（约 25.6 kHz）。高于 COM1 的最高字节率。
pub const BUDGET_PER_WINDOW: u32 = 256;

/// DG-7-2d：每线观测值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrqStatus {
    pub delivered: u32,
    pub dropped: u32,
    pub stormed: bool,
}

struct LineBudget {
    window: AtomicU64,
    count: AtomicU32,
    delivered: AtomicU32,
    dropped: AtomicU32,
    stormed: AtomicBool,
}

impl LineBudget {
    const fn new() -> Self {
        Self {
            window: AtomicU64::new(0),
            count: AtomicU32::new(0),
            delivered: AtomicU32::new(0),
            dropped: AtomicU32::new(0),
            stormed: AtomicBool::new(false),
        }
    }
}

static BUDGETS: [LineBudget; 16] = [const { LineBudget::new() }; 16];

/// 纯窗口策略：窗口过期则重开并计 1，否则计数加一。
fn advance(window: u64, count: u32, now: u64) -> (u64, u32) {
    if now.saturating_sub(window) >= BUDGET_WINDOW_TICKS {
        (now, 1)
    } else {
        (window, count.saturating_add(1))
    }
}

/// 记一次硬件投递；返回是否应投递唤醒（超预算则保持屏蔽并丢弃）。
///
/// IRQ 上下文内无锁：SMP 下窗口重置与计数可能是近似值，但不会破坏
/// “有界”性质或阻塞中断。
fn account(line: u8) -> bool {
    let budget = &BUDGETS[line as usize];
    let now = crate::preempt::ticks();
    if now == 0 {
        // 定时器尚未校准：不做预算（设备 IRQ 尚未启用）。
        budget.delivered.fetch_add(1, Ordering::Relaxed);
        return true;
    }
    let (window, count) = advance(
        budget.window.load(Ordering::Relaxed),
        budget.count.load(Ordering::Relaxed),
        now,
    );
    budget.window.store(window, Ordering::Relaxed);
    budget.count.store(count, Ordering::Relaxed);
    if count > BUDGET_PER_WINDOW {
        budget.dropped.fetch_add(1, Ordering::Relaxed);
        budget.stormed.store(true, Ordering::Relaxed);
        false
    } else {
        budget.delivered.fetch_add(1, Ordering::Relaxed);
        true
    }
}

/// 解除掩码时清除 storm 锁存；返回清除前是否处于 storm（供审计）。
///
/// 预算窗口与计数**不**在这里重置——否则每次正常解除掩码都会把窗口清零，
/// 风暴永远达不到上限。速率仍由时间窗约束；窗口过期后自然恢复投递。
pub fn recover(line: u8) -> bool {
    BUDGETS[line as usize]
        .stormed
        .swap(false, Ordering::Relaxed)
}

/// 读取某线的投递/丢弃/storm 观测。
pub fn status(line: u8) -> IrqStatus {
    let budget = &BUDGETS[line as usize];
    IrqStatus {
        delivered: budget.delivered.load(Ordering::Relaxed),
        dropped: budget.dropped.load(Ordering::Relaxed),
        stormed: budget.stormed.load(Ordering::Relaxed),
    }
}
fn initialize() {
    if INITIALIZED.swap(true, Ordering::Relaxed) {
        return;
    }
    for (port, value) in [
        (0x20, 0x11),
        (0xa0, 0x11),
        (0x21, 0x20),
        (0xa1, 0x28),
        (0x21, 4),
        (0xa1, 2),
        (0x21, 1),
        (0xa1, 1),
        (0x21, 0xff),
        (0xa1, 0xff),
    ] {
        prima_x86_64_ostd::arch::outb(port, value);
    }
}
pub fn set_mask(line: u8, masked: bool) {
    initialize();
    let port = if line < 8 { 0x21 } else { 0xa1 };
    let current = prima_x86_64_ostd::arch::inb(port);
    let bit = 1 << (line & 7);
    prima_x86_64_ostd::arch::outb(
        port,
        if masked {
            current | bit
        } else {
            current & !bit
        },
    );
    if line >= 8 {
        let master = prima_x86_64_ostd::arch::inb(0x21);
        let slave = prima_x86_64_ostd::arch::inb(0xa1);
        prima_x86_64_ostd::arch::outb(
            0x21,
            if slave == 0xff {
                master | 4
            } else {
                master & !4
            },
        );
    }
}
pub fn disable(line: u8) {
    set_mask(line, true);
    PENDING.fetch_and(!(1 << line), Ordering::Relaxed);
}
pub extern "C" fn dispatch(raw_line: u64, _cs: u64) {
    // STAB-1g：CS 感知的停核 IPI；只有被中断来源为 CPL3 才停放。
    #[cfg(feature = "shootdown-probe")]
    if raw_line == 15 {
        // 排空此前 shootdown 阶段留下的 pending IPI（仅 EOI + 已服务检查）。
        crate::tlb::irq_ack();
        return;
    }
    #[cfg(any(feature = "shootdown-probe", feature = "percpu-sched"))]
    if raw_line == 14 {
        crate::stop::interrupt(_cs);
        return;
    }
    // Isolated IPI image reserves IRQ15's existing DPL0 entry; physical PIC
    // lines remain masked and this image exits before any device/user workload.
    #[cfg(feature = "ipi-probe")]
    if raw_line == 15 {
        (crate::diagnostics::hooks().ipi_interrupt)();
        return;
    }
    // P5-4-2：同一 IRQ15 DPL0 门承载单向失效 IPI；与 ipi-probe 互斥编译。
    #[cfg(feature = "tlb-probe")]
    if raw_line == 15 {
        (crate::diagnostics::hooks().tlb_interrupt)();
        return;
    }
    // STAB-1b：真实路径的跨 CPU 失效 IPI；与上述两个专用探针互斥编译。
    #[cfg(all(
        feature = "percpu-sched",
        not(feature = "tlb-probe"),
        not(feature = "ipi-probe")
    ))]
    if raw_line == 15 {
        crate::tlb::interrupt();
        return;
    }
    let line = raw_line as u8;
    // Spurious IRQ7 sends no EOI; spurious IRQ15 acknowledges only the cascade.
    if line == 7 || line == 15 {
        let command = if line == 7 { 0x20 } else { 0xa0 };
        prima_x86_64_ostd::arch::outb(command, 0x0b);
        if prima_x86_64_ostd::arch::inb(command) & 0x80 == 0 {
            if line == 15 {
                prima_x86_64_ostd::arch::outb(0x20, 0x20);
            }
            return;
        }
    }
    set_mask(line, true);
    // DG-7-2d：超预算时保持屏蔽并丢弃唤醒，等待所有者显式解除掩码恢复。
    if account(line) {
        PENDING.fetch_or(1 << line, Ordering::Relaxed);
    }
    if line >= 8 {
        prima_x86_64_ostd::arch::outb(0xa0, 0x20);
    }
    prima_x86_64_ostd::arch::outb(0x20, 0x20);
    retry_pending();
}

fn take_line(bits: &mut u16) -> u8 {
    let line = bits.trailing_zeros() as u8;
    *bits &= *bits - 1;
    line
}

pub fn retry_pending() {
    // Keep the original ascending snapshot order. IRQ0 belongs to the timer.
    let mut pending = PENDING.load(Ordering::Relaxed) & !1;
    while pending != 0 {
        let line = take_line(&mut pending);
        let Some(source) = bootstrap::irq_source(line) else {
            PENDING.fetch_and(!(1 << line), Ordering::Relaxed);
            continue;
        };
        if let Ok(outcome) = bootstrap::exc_raise(source, bootstrap::ExcKind::ExternalInterrupt) {
            PENDING.fetch_and(!(1 << line), Ordering::Relaxed);
            syscall::complete_irq_wakes(&outcome);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_pending_lines_are_visited_once_in_order() {
        let mut bits = (1 << 15) | (1 << 1) | (1 << 6);
        for line in [1, 6, 15] {
            assert_eq!(take_line(&mut bits), line);
        }
        assert_eq!(bits, 0);
    }

    #[test]
    fn budget_window_suppresses_past_the_limit_and_resets_on_the_next_window() {
        let window = 100u64;
        let mut count = 0u32;
        for _ in 0..BUDGET_PER_WINDOW {
            let (next_window, next_count) = advance(window, count, 100);
            assert_eq!(next_window, 100);
            count = next_count;
        }
        assert_eq!(count, BUDGET_PER_WINDOW);
        let (_, over) = advance(window, count, 100);
        assert!(over > BUDGET_PER_WINDOW, "must suppress past the budget");
        let (next_window, next_count) = advance(window, count, 100 + BUDGET_WINDOW_TICKS);
        assert_eq!(next_window, 100 + BUDGET_WINDOW_TICKS);
        assert_eq!(next_count, 1, "a new window restarts the budget");
    }
}
