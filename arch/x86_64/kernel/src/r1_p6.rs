//! 7.1-R R1 P6 test-only diagnostic hooks (feature `r1-p6-probe` only).
//!
//! Never compiled into default/release images. The control entry is a
//! feature-only syscall number (`0x1F00`) that is not part of `prima-abi`.
//! All injections are armed explicitly and are no-ops when not armed.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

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
const CMD_ARCHIVE_REFUSAL: u64 = 11;
const DELAY_ACTIVE: u32 = 2;

static DELAY_OBSERVED: AtomicU32 = AtomicU32::new(0);
static OWNER_REFUSALS: AtomicU64 = AtomicU64::new(0);
static DELAY_TASK: AtomicU32 = AtomicU32::new(0);
static DELAY_CPU: AtomicU32 = AtomicU32::new(u32::MAX);
static DELAY_VA: AtomicU64 = AtomicU64::new(0);
static DELAY_SEGMENT: AtomicU32 = AtomicU32::new(0);
const ARMED: u32 = 1;
const RELEASE: u32 = 3;
const ACK: u32 = 4;
const SETUP: u32 = 5;
const READY: u32 = 6;
static DMA_OBSERVED: AtomicU32 = AtomicU32::new(0);
static DMA_FAIL: AtomicU32 = AtomicU32::new(0);
static BUDGET_STOPPED: AtomicU32 = AtomicU32::new(0);
static BUDGET_ACK: AtomicU32 = AtomicU32::new(0);
static DMA_TASK_ALLOWED: AtomicU32 = AtomicU32::new(u32::MAX);

/// Test-only control dispatch; returns `u64::MAX` for unknown commands.
pub fn dispatch(cmd: u64, a0: u64, a1: u64, _a2: u64, _a3: u64, _a4: u64) -> u64 {
    match cmd {
        CMD_ARCHIVE_REFUSAL => u64::from(crate::bootstrap::r1_p6_archive_refusal()),
        CMD_SNAP if a0 == 24 => OWNER_REFUSALS.load(Ordering::Acquire),
        CMD_SNAP if a0 == 19 => u64::from(DMA_OBSERVED.load(Ordering::Acquire)),
        CMD_SNAP if a0 == 18 => u64::from(DELAY_OBSERVED.load(Ordering::Acquire) == DELAY_ACTIVE),
        CMD_SNAP if a0 == 12 => u64::from(crate::tlb::online_mask().count_ones()),
        CMD_SNAP if a0 == 15 => u64::from(BUDGET_STOPPED.load(Ordering::Acquire)),
        CMD_SNAP if a0 == 16 => u64::from(BUDGET_ACK.load(Ordering::Acquire)),
        CMD_SNAP => crate::bootstrap::r1_p6_snapshot(a0),
        CMD_ARM_TLB_DELAY => {
            let Some(segment) = crate::bootstrap::task_segment_at(crate::sched::current(), a0)
            else {
                return u64::MAX;
            };
            let remote = crate::tlb::online_mask() & !(1 << crate::cpu::local::current_index());
            if remote == 0
                || DELAY_OBSERVED
                    .compare_exchange(0, SETUP, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
            {
                return u64::MAX;
            }
            DELAY_CPU.store(remote.trailing_zeros(), Ordering::Relaxed);
            DELAY_TASK.store(crate::sched::current(), Ordering::Relaxed);
            DELAY_VA.store(a0, Ordering::Relaxed);
            DELAY_SEGMENT.store(segment, Ordering::Release);
            DELAY_OBSERVED.store(READY, Ordering::Release);
            0
        }
        CMD_CLEAR_TLB_DELAY => {
            if DELAY_TASK.load(Ordering::Acquire) != crate::sched::current()
                || DELAY_OBSERVED
                    .compare_exchange(DELAY_ACTIVE, RELEASE, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
            {
                return 0;
            }
            let cpu = DELAY_CPU.load(Ordering::Acquire) as usize;
            if !crate::tlb::send_one(cpu) {
                return 0;
            }
            for _ in 0..1_000_000 {
                crate::tlb::service_pending();
                if DELAY_OBSERVED.load(Ordering::Acquire) == ACK {
                    DELAY_SEGMENT.store(0, Ordering::Release);
                    DELAY_OBSERVED.store(0, Ordering::Release);
                    return 1;
                }
                core::hint::spin_loop();
            }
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
        CMD_ARM_DMA_UNQUIESCED if a1 <= 2 && a0 != 0 && a0 < u64::from(u32::MAX) => {
            // Feature-only diagnostic authorization for the dedicated DMA
            // child task (default guard is never relaxed outside this feature).
            DMA_OBSERVED.store(0, Ordering::Release);
            DMA_TASK_ALLOWED.store(a0 as u32, Ordering::Release);
            DMA_FAIL.store(a1 as u32, Ordering::Release);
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

pub fn record_owner_refusal() {
    OWNER_REFUSALS.fetch_add(1, Ordering::Release);
}

/// Additional retirement barrier after the normal synchronous shootdown.
/// Keep its acknowledgement independent of later production tickets so
/// unrelated unmaps cannot satisfy it or block behind the diagnostic.
pub fn after_unmap(task: u32, va: u64) {
    if DELAY_OBSERVED.load(Ordering::Acquire) == READY
        && DELAY_TASK.load(Ordering::Relaxed) == task
        && DELAY_VA.load(Ordering::Relaxed) == va
        && DELAY_OBSERVED
            .compare_exchange(READY, ARMED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        let _ = crate::tlb::send_one(DELAY_CPU.load(Ordering::Relaxed) as usize);
    }
}

pub fn pending_segment(segment: u32) -> bool {
    segment != 0 && DELAY_SEGMENT.load(Ordering::Acquire) == segment
}

pub fn service_delay(cpu: usize) {
    let state = DELAY_OBSERVED.load(Ordering::Acquire);
    if !matches!(state, ARMED | RELEASE) || cpu as u32 != DELAY_CPU.load(Ordering::Relaxed) {
        return;
    }
    let next = if state == ARMED {
        prima_x86_64_ostd::arch::invlpg(DELAY_VA.load(Ordering::Relaxed));
        DELAY_ACTIVE
    } else {
        ACK
    };
    let _ = DELAY_OBSERVED.compare_exchange(state, next, Ordering::AcqRel, Ordering::Acquire);
}

/// Feature-only device-authority diagnostic grant for the joint probe child.
pub fn dma_task_allowed(task: u32) -> bool {
    DMA_TASK_ALLOWED.load(Ordering::Acquire) == task
}

/// Called by `iommu::State::release_task_with`; consumes one armed failure.
pub fn take_dma_failure(task: u32, stage: u32) -> bool {
    if !dma_task_allowed(task)
        || !matches!(stage, 1 | 2)
        || DMA_FAIL
            .compare_exchange(stage, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
    {
        return false;
    }
    DMA_OBSERVED.store(stage, Ordering::Release);
    true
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

#[test]
fn dma_refusal_is_scoped_to_task_and_flush_and_consumed_once() {
    for stage in [1, 2] {
        assert_eq!(dispatch(CMD_ARM_DMA_UNQUIESCED, 37, stage, 0, 0, 0), 0);
        assert!(!take_dma_failure(38, stage as u32));
        assert!(!take_dma_failure(37, 3 - stage as u32));
        assert_eq!(dispatch(CMD_SNAP, 19, 0, 0, 0, 0), 0);
        assert!(take_dma_failure(37, stage as u32));
        assert!(!take_dma_failure(37, stage as u32));
        assert_eq!(dispatch(CMD_SNAP, 19, 0, 0, 0, 0), stage);
        dispatch(CMD_CLEAR_DMA, 0, 0, 0, 0, 0);
        assert!(!dma_task_allowed(37));
    }
}
