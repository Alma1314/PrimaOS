//! 物理帧分配器（4 KiB，位图，单核）。
//!
//! 保留区：内核镜像及 BSS 位于 0x4008_0000 起；帧池从 0x4200_0000 到 0x5000_0000
//!（QEMU `-m 256M` 的上半部）。分配时清零，释放时校验范围与占用位。

use prima_ostd_aarch64::mm;
use prima_ostd_aarch64::sync::StaticCell;

pub const MAX_TASK_FRAMES: usize = 64;

const FRAME_BASE: u64 = 0x4200_0000;
const FRAME_END: u64 = 0x5000_0000;
const FRAME_COUNT: usize = ((FRAME_END - FRAME_BASE) / 4096) as usize;
const WORDS: usize = FRAME_COUNT.div_ceil(64);

struct Pool {
    used: [u64; WORDS],
    free: usize,
    initial: usize,
}

const fn empty_pool() -> Pool {
    Pool {
        used: [0; WORDS],
        free: FRAME_COUNT,
        initial: FRAME_COUNT,
    }
}

static POOL: StaticCell<Pool> = StaticCell::new(empty_pool());

pub fn init() {
    POOL.with_mut(|pool| {
        pool.used = [0; WORDS];
        pool.free = FRAME_COUNT;
        pool.initial = FRAME_COUNT;
    });
}

pub fn alloc() -> Option<u64> {
    let mut found = None;
    POOL.with_mut(|pool| {
        for (word_index, word) in pool.used.iter_mut().enumerate() {
            let available = !*word;
            if available != 0 {
                let bit = available.trailing_zeros() as usize;
                let index = word_index * 64 + bit;
                if index < FRAME_COUNT {
                    *word |= 1u64 << bit;
                    pool.free -= 1;
                    found = Some(FRAME_BASE + (index as u64) * 4096);
                }
                break;
            }
        }
    });
    if let Some(frame) = found {
        mm::zero_page(frame);
    }
    found
}

pub fn free(frame: u64) -> bool {
    if !(FRAME_BASE..FRAME_END).contains(&frame) || !frame.is_multiple_of(4096) {
        return false;
    }
    let index = ((frame - FRAME_BASE) / 4096) as usize;
    let mut released = false;
    POOL.with_mut(|pool| {
        let word_index = index / 64;
        let bit = index % 64;
        let mask = 1u64 << bit;
        if pool.used[word_index] & mask != 0 {
            pool.used[word_index] &= !mask;
            pool.free += 1;
            released = true;
        }
    });
    released
}

pub fn free_count() -> usize {
    POOL.with(|pool| pool.free)
}

pub fn initial_count() -> usize {
    POOL.with(|pool| pool.initial)
}

pub fn balanced() -> bool {
    free_count() == initial_count()
}
