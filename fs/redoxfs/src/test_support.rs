//! Shared host fixtures backed by actual RedoxFS blocks, with I/O accounting.
#![allow(dead_code)]
extern crate std;
use crate::{
    Disk, RedoxBackend,
    memory::{MemoryDisk, VOLUME_BYTES},
};
use prima_runtime::vfs::{self, InstanceEpoch};
use std::{cell::Cell, vec, vec::Vec};

pub struct TrackedDisk {
    pub memory: MemoryDisk<Vec<u8>>,
    pub writes: Cell<usize>,
    pub fail_read: Cell<bool>,
    pub fail_write: Cell<bool>,
}
impl Disk for TrackedDisk {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> syscall::Result<usize> {
        if self.fail_read.get() {
            return Err(syscall::Error::new(syscall::EIO));
        }
        unsafe { self.memory.read_at(block, out) }
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> syscall::Result<usize> {
        if self.fail_write.get() {
            return Err(syscall::Error::new(syscall::EIO));
        }
        let n = unsafe { self.memory.write_at(block, data) }?;
        self.writes.set(self.writes.get() + 1);
        Ok(n)
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> syscall::Result<()> {
        Ok(())
    }

    fn size(&mut self) -> syscall::Result<u64> {
        self.memory.size()
    }
}
pub type Ram = RedoxBackend<TrackedDisk>;
pub fn fixture() -> Ram {
    let disk = TrackedDisk {
        memory: MemoryDisk(vec![0; VOLUME_BYTES]),
        writes: Cell::new(0),
        fail_read: Cell::new(false),
        fail_write: Cell::new(false),
    };
    let mut fs = RedoxBackend::create(disk, InstanceEpoch(0)).unwrap();
    vfs::populate_root(&mut fs).unwrap();
    fs.disk().writes.set(0);
    fs
}
