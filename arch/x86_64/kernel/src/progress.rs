//! Diagnostic image only. The host reads the aligned page after QEMU stops.
//! One writer per CPU (kernel paths with interrupts disabled). Odd sequence
//! means execution stopped mid-update. No allocations, locks or serial I/O.
use crate::cpu::local::MAX_CPUS;
use core::sync::atomic::{AtomicU64, Ordering::*};

#[repr(C, align(4096))]
struct Page {
    magic: AtomicU64,
    epoch: AtomicU64,
    injection: AtomicU64,
    deferred: AtomicU64,
    slots: [[AtomicU64; 8]; MAX_CPUS],
}
static PAGE: Page = Page {
    magic: AtomicU64::new(0),
    epoch: AtomicU64::new(0),
    injection: AtomicU64::new(0),
    deferred: AtomicU64::new(0),
    slots: [const { [const { AtomicU64::new(0) }; 8] }; MAX_CPUS],
};

pub fn begin() {
    PAGE.epoch
        .store(prima_x86_64_ostd::arch::timestamp_counter(), Relaxed);
    PAGE.injection
        .store(prima_x86_64_ostd::arch::inb(0xe9) as u64, Relaxed);
    PAGE.magic.store(u64::from_le_bytes(*b"PR7Bdiag"), Release);
    mark(0, ROOT_START);
}

pub const ROOT_START: u64 = 1;
pub const ROOT_DONE: u64 = 2;
pub const RELEASED: u64 = 4;
pub const SCHED: u64 = 8;
pub const RESUMED: u64 = 16;
pub const AP_WAIT: u64 = 32;

fn update(cpu: usize, f: impl FnOnce(&[AtomicU64; 8])) {
    let slot = &PAGE.slots[cpu];
    slot[0].fetch_add(1, AcqRel);
    f(slot);
    slot[7].store(prima_x86_64_ostd::arch::timestamp_counter(), Relaxed);
    slot[0].fetch_add(1, Release);
}
pub fn mark(cpu: usize, flag: u64) {
    update(cpu, |s| {
        s[1].fetch_or(flag, Relaxed);
        if flag == RESUMED {
            s[2].fetch_add(1, Relaxed);
        }
    });
}

pub fn inject(mode: u64) {
    if PAGE.injection.load(Acquire) == mode {
        loop {
            core::hint::spin_loop();
        }
    }
}
pub fn batch(ticket: u64, mask: u32, confirmed: u32) {
    update(crate::cpu::local::current_index(), |s| {
        s[3].store(ticket, Relaxed);
        s[4].store(mask.into(), Relaxed);
        s[5].store(confirmed.into(), Relaxed);
    });
}
pub fn acknowledge(cpu: usize, ticket: u64) {
    update(cpu, |s| {
        s[6].store(ticket, Relaxed);
    });
}
const SUMMARIES: core::ops::Range<u64> = 0x7c00_0000..0x7c00_0004;

/// Force the preflight observation that precedes a concurrent block.
/// Only the stress driver's four worker summaries use these payloads.
pub fn stale(payload: u64) -> bool {
    PAGE.injection.load(Acquire) == 4 && SUMMARIES.contains(&payload)
}

pub fn deferred(payload: u64) {
    if SUMMARIES.contains(&payload) {
        PAGE.deferred.fetch_add(1, Relaxed);
    }
}
