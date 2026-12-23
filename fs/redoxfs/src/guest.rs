//! Process-private mappings under the existing public Segment/page quotas.
use crate::{Disk, memory};
use core::sync::atomic::{AtomicBool, Ordering};
use prima_runtime::{Capability, Error, Rights, Runtime};
use syscall::error::{EIO, Error as DiskError, Result as DiskResult};

const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
const CHUNK_PAGES: u64 = 128;
const MAX_CHUNKS: usize = 3;
pub const HEAP_BASE: usize = 0x0000_0d00_0000_0000;
pub const VOLUME_BASE: usize = HEAP_BASE + 0x20_0000;
pub const HEAP_BYTES: usize = CHUNK_PAGES as usize * 4096;
// Every native binary that links alloc uses the same allocator definition.
// Only a process needing dynamic memory initializes its private mapping.
#[cfg_attr(target_os = "none", global_allocator)]
pub static HEAP: crate::heap::Arena = crate::heap::Arena::new();
static HEAP_ACTIVE: AtomicBool = AtomicBool::new(false);
static VOLUME_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Owns its mappings and capabilities. Construction rolls back every completed
/// chunk on error. No clone or borrowed raw slice can outlive this owner.
pub struct Region {
    base: usize,
    bytes: usize,
    // TASK_INFO(5) returns the task's existing self capability, not a newly
    // derived token. Borrow it for mapping; never cap_drop it on region cleanup.
    task: Capability,
    chunks: [Option<Capability>; MAX_CHUNKS],
    active: &'static AtomicBool,
}
impl Region {
    fn map(base: usize, bytes: usize, active: &'static AtomicBool) -> Result<Self, Error> {
        if base == 0
            || !base.is_multiple_of(4096)
            || bytes == 0
            || !bytes.is_multiple_of(CHUNK_PAGES as usize * 4096)
            || bytes > MAX_CHUNKS * CHUNK_PAGES as usize * 4096
            || base.checked_add(bytes).is_none()
        {
            return Err(Error::InvalidInput);
        }
        let rt = Runtime::x86_64();
        let task = rt.self_capability()?;
        if active
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err(Error::InvalidInput);
        }
        let mut region = Self {
            base,
            bytes,
            task,
            chunks: [None; MAX_CHUNKS],
            active,
        };
        for (i, slot) in region
            .chunks
            .iter_mut()
            .take(bytes / (CHUNK_PAGES as usize * 4096))
            .enumerate()
        {
            let cap = rt.memseg_create(CHUNK_PAGES, RW)?;
            let address = base as u64 + i as u64 * CHUNK_PAGES * 4096;
            if let Err(error) = rt.memseg_map(cap, task, 0, address, CHUNK_PAGES, RW) {
                let _ = rt.memseg_destroy(cap);
                let _ = rt.cap_drop(cap);
                return Err(error);
            }
            *slot = Some(cap);
        }
        Ok(region)
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: all chunks were mapped RW before construction succeeded,
        // this unique owner has no persistent slice aliases, Drop unmaps them.
        unsafe { core::slice::from_raw_parts_mut(self.base as *mut u8, self.bytes) }
    }
}
impl Drop for Region {
    fn drop(&mut self) {
        let rt = Runtime::x86_64();
        for (i, cap) in self.chunks.iter_mut().enumerate() {
            if let Some(cap) = cap.take() {
                let _ = rt.memseg_unmap(
                    self.task,
                    self.base as u64 + i as u64 * CHUNK_PAGES * 4096,
                    CHUNK_PAGES,
                );
                let _ = rt.memseg_destroy(cap);
                let _ = rt.cap_drop(cap);
            }
        }
        self.active.store(false, Ordering::Release);
    }
}
impl Disk for Region {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> DiskResult<usize> {
        let range = memory::range(block, out.len(), self.bytes)?;
        out.copy_from_slice(&self.bytes_mut()[range]);
        Ok(out.len())
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> DiskResult<usize> {
        let range = memory::range(block, data.len(), self.bytes)?;
        self.bytes_mut()[range].copy_from_slice(data);
        Ok(data.len())
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> DiskResult<()> {
        Ok(())
    }

    fn size(&mut self) -> DiskResult<u64> {
        Ok(self.bytes as u64)
    }
}

pub fn initialize_heap(arena: &'static crate::heap::Arena) -> Result<(), Error> {
    let mut region = Region::map(HEAP_BASE, HEAP_BYTES, &HEAP_ACTIVE)?;
    let bytes = region.bytes_mut();
    // SAFETY: exclusive ownership is transferred to the process's static
    // allocator. The mapping is deliberately retained until process teardown.
    if !unsafe { arena.initialize(bytes.as_mut_ptr(), bytes.len()) } {
        return Err(Error::InvalidInput);
    }
    core::mem::forget(region);
    Ok(())
}

pub fn seeded_volume(seed: &[u8]) -> DiskResult<memory::CompactDisk> {
    let mut region = Region::map(VOLUME_BASE, memory::VOLUME_BYTES, &VOLUME_ACTIVE)
        .map_err(|_| DiskError::new(EIO))?;
    memory::load_seed(seed, region.bytes_mut())?;
    // Retain exact raw block contents, not 384 mostly empty physical pages.
    // Release the staging mappings/caps before filesystem open or any client.
    memory::CompactDisk::from_bytes(region.bytes_mut())
}
