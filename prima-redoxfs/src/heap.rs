//! Reclaiming allocator over one caller-owned, fixed-size writable arena.
use core::{
    alloc::{GlobalAlloc, Layout},
    cell::Cell,
    ptr,
};
use dlmalloc::{Allocator, Dlmalloc};
use spinning_top::Spinlock;

struct Region {
    start: usize,
    bytes: usize,
    supplied: Cell<bool>,
}

// SAFETY: the arena is supplied once, exclusively, under Arena's lock. dlmalloc
// owns its subdivisions; system release/remapping never invalidates them.
unsafe impl Allocator for Region {
    fn alloc(&self, size: usize) -> (*mut u8, usize, u32) {
        if size > self.bytes || self.start == 0 || self.supplied.replace(true) {
            return (ptr::null_mut(), 0, 0);
        }
        (self.start as *mut u8, self.bytes, 1)
    }
    fn remap(&self, _: *mut u8, _: usize, _: usize, _: bool) -> *mut u8 {
        ptr::null_mut()
    }
    fn free_part(&self, _: *mut u8, _: usize, _: usize) -> bool {
        false
    }
    fn free(&self, _: *mut u8, _: usize) -> bool {
        false
    }
    fn can_release_part(&self, _: u32) -> bool {
        false
    }
    fn allocates_zeros(&self) -> bool {
        false
    }
    fn page_size(&self) -> usize {
        4096
    }
}

/// Serializes allocation without allocating lock storage. Memory is reused
/// within the arena; its mapping stays owned by the process until exit.
pub struct Arena(Spinlock<Dlmalloc<Region>>);
impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}
impl Arena {
    pub const fn new() -> Self {
        Self(Spinlock::new(Dlmalloc::new_with_allocator(Region {
            start: 0,
            bytes: 0,
            supplied: Cell::new(false),
        })))
    }

    /// # Safety
    /// The nonempty page-aligned range must remain exclusively writable by this
    /// allocator until it and all its allocations have been discarded.
    pub unsafe fn initialize(&self, start: *mut u8, bytes: usize) -> bool {
        let address = start as usize;
        if address == 0
            || !address.is_multiple_of(4096)
            || !bytes.is_multiple_of(4096)
            || bytes < 4096
            || address.checked_add(bytes).is_none()
        {
            return false;
        }
        let mut heap = self.0.lock();
        if heap.allocator().start != 0 {
            return false;
        }
        *heap.allocator_mut() = Region {
            start: address,
            bytes,
            supplied: Cell::new(false),
        };
        true
    }
}

// SAFETY: dlmalloc implements the allocation layout contracts. The spinlock
// protects all metadata; initialization requires exclusive backing ownership.
unsafe impl GlobalAlloc for Arena {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { self.0.lock().malloc(layout.size(), layout.align()) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { self.0.lock().calloc(layout.size(), layout.align()) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { self.0.lock().free(pointer, layout.size(), layout.align()) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe {
            self.0
                .lock()
                .realloc(pointer, layout.size(), layout.align(), size)
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn fixed_arena_reclaims_aligns_and_survives_exhaustion() {
        let backing = Layout::from_size_align(128 * 4096, 4096).unwrap();
        // SAFETY: the allocation lives through the test, with no aliases other
        // than allocations made by this local arena.
        unsafe {
            let memory = std::alloc::alloc(backing);
            assert!(!memory.is_null());
            {
                let heap = Arena::new();
                assert!(heap.initialize(memory, backing.size()));
                assert!(!heap.initialize(memory, backing.size()));
                assert!(
                    heap.alloc(Layout::from_size_align(1, 1usize << 45).unwrap())
                        .is_null()
                );
                for _ in 0..100 {
                    let mut live = Vec::new();
                    for align in [8, 64, 4096] {
                        let layout = Layout::from_size_align(713, align).unwrap();
                        let p = heap.alloc_zeroed(layout);
                        assert!(!p.is_null());
                        assert_eq!((p as usize) % align, 0);
                        assert!(core::slice::from_raw_parts(p, 713).iter().all(|b| *b == 0));
                        ptr::write_bytes(p, 0x5a, 713);
                        let q = heap.realloc(p, layout, 8173);
                        assert!(!q.is_null());
                        assert_eq!((q as usize) % align, 0);
                        assert!(
                            core::slice::from_raw_parts(q, 713)
                                .iter()
                                .all(|b| *b == 0x5a)
                        );
                        live.push((q, Layout::from_size_align(8173, align).unwrap()));
                    }
                    for (p, layout) in live {
                        heap.dealloc(p, layout);
                    }
                }
                let layout = Layout::from_size_align(4096, 64).unwrap();
                let mut live = Vec::new();
                loop {
                    let p = heap.alloc(layout);
                    if p.is_null() {
                        break;
                    }
                    assert!(p as usize >= memory as usize);
                    assert!(p as usize + 4096 <= memory as usize + backing.size());
                    assert!(!live.contains(&p));
                    live.push(p);
                    assert!(live.len() <= 128);
                }
                assert!(live.len() >= 64);
                for p in live {
                    heap.dealloc(p, layout);
                }
                let large = Layout::from_size_align(400 * 1024, 4096).unwrap();
                let p = heap.alloc(large);
                assert!(!p.is_null());
                heap.dealloc(p, large);
            }
            std::alloc::dealloc(memory, backing);
        }
    }
}
