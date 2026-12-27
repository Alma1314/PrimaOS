//! 7.1-R R1 P6 test-only diagnostic hooks (feature `r1-p6-probe` only).
//!
//! Never compiled into default/release images. The control entry is a
//! feature-only syscall number (`0x1F00`) that is not part of `prima-abi`.
//! All injections are armed explicitly and are no-ops when not armed.

use core::sync::atomic::{AtomicU32, Ordering};

pub const SYS_R1_P6: u64 = 0x1F00;

const CMD_SNAP: u64 = 1;
const CMD_ARM_TLB_DELAY: u64 = 2;
const CMD_CLEAR_TLB_DELAY: u64 = 3;
const CMD_ARM_ALLOC_FAIL: u64 = 4;
const CMD_ARM_DMA_UNQUIESCED: u64 = 5;
const CMD_CLEAR_DMA: u64 = 6;
const CMD_CLEAR_ALLOC: u64 = 7;
const CMD_SET_BUDGET_STOPPED: u64 = 8;
const CMD_BUDGET_ACK: u64 = 9;

static DELAY_CPU: AtomicU32 = AtomicU32::new(u32::MAX);
static DELAY_REMAINING: AtomicU32 = AtomicU32::new(0);
static DMA_FAIL: AtomicU32 = AtomicU32::new(0);
static BUDGET_STOPPED: AtomicU32 = AtomicU32::new(0);
static BUDGET_ACK: AtomicU32 = AtomicU32::new(0);
static DMA_TASK_ALLOWED: AtomicU32 = AtomicU32::new(u32::MAX);

/// Test-only control dispatch; returns `u64::MAX` for unknown commands.
pub fn dispatch(cmd: u64, a0: u64, a1: u64, _a2: u64, _a3: u64, _a4: u64) -> u64 {
    match cmd {
        CMD_SNAP if a0 == 12 => u64::from(crate::tlb::online_mask().count_ones()),
        CMD_SNAP if a0 == 15 => u64::from(BUDGET_STOPPED.load(Ordering::Acquire)),
        CMD_SNAP if a0 == 16 => u64::from(BUDGET_ACK.load(Ordering::Acquire)),
        CMD_SNAP => crate::bootstrap::r1_p6_snapshot(a0),
        CMD_ARM_TLB_DELAY => {
            let cpu = a0.min(u64::from(u32::MAX)) as u32;
            let spins = a1.min(10_000_000) as u32;
            DELAY_CPU.store(cpu, Ordering::Release);
            DELAY_REMAINING.store(spins, Ordering::Release);
            0
        }
        CMD_CLEAR_TLB_DELAY => {
            DELAY_CPU.store(u32::MAX, Ordering::Release);
            DELAY_REMAINING.store(0, Ordering::Release);
            0
        }
        CMD_ARM_ALLOC_FAIL => {
            let _ = a0;
            crate::frames::set_test_alloc_fail(a1.clamp(1, 1_000_000) as usize);
            0
        }
        CMD_CLEAR_ALLOC => {
            crate::frames::clear_test_alloc_fail();
            0
        }
        CMD_ARM_DMA_UNQUIESCED => {
            // Feature-only diagnostic authorization for the dedicated DMA
            // child task (default guard is never relaxed outside this feature).
            DMA_TASK_ALLOWED.store(a0.min(u64::from(u32::MAX)) as u32, Ordering::Release);
            DMA_FAIL.store(1, Ordering::Release);
            0
        }
        CMD_CLEAR_DMA => {
            DMA_FAIL.store(0, Ordering::Release);
            DMA_TASK_ALLOWED.store(u32::MAX, Ordering::Release);
            0
        }
        CMD_SET_BUDGET_STOPPED => {
            let _ = a0;
            BUDGET_ACK.store(0, Ordering::Release);
            BUDGET_STOPPED.store(1, Ordering::Release);
            0
        }
        CMD_BUDGET_ACK => {
            BUDGET_ACK.store(1, Ordering::Release);
            0
        }
        _ => u64::MAX,
    }
}

/// Called by `tlb::service_pending` before publishing SEEN/ACK. Returns false
/// while the armed bounded delay remains, then re-enables confirmation.
pub fn delay_tlb_ack(cpu: usize) -> bool {
    if DELAY_CPU.load(Ordering::Acquire) != cpu as u32 {
        return true;
    }
    let remaining = DELAY_REMAINING.load(Ordering::Acquire);
    if remaining > 0 {
        DELAY_REMAINING.store(remaining - 1, Ordering::Release);
        return false;
    }
    DELAY_CPU.store(u32::MAX, Ordering::Release);
    true
}

/// Feature-only device-authority diagnostic grant for the joint probe child.
pub fn dma_task_allowed(task: u32) -> bool {
    DMA_TASK_ALLOWED.load(Ordering::Acquire) == task
}

/// Called by `iommu::State::release_task_with`; consumes one armed failure.
pub fn take_dma_failure() -> bool {
    DMA_FAIL.swap(0, Ordering::AcqRel) == 1
}

/// Feature-only direct COM1 write used by the probe after the last manager is
/// gone (budget exhaustion has no surviving tty relay). Privileged I/O stays
/// in ostd; kernel remains zero unsafe.
pub fn emit_serial(bytes: &[u8]) {
    for &byte in bytes {
        while prima_x86_64_ostd::arch::inb(0x3fd) & 0x20 == 0 {
            core::hint::spin_loop();
        }
        prima_x86_64_ostd::arch::outb(0x3f8, byte);
    }
}
