//! RedoxFS Disk over a manager-authorized, single-client block service.
use crate::{BLOCK_SIZE, Disk};
use core::sync::atomic::{Ordering, fence};
use prima_runtime::{Capability, Runtime, TaskId, device::block::*};
use syscall::error::{EIO, Error, Result};

pub struct RemoteDisk {
    peer: TaskId,
    send: Capability,
    segment: Capability,
    sequence: u32,
    failed: bool,
    capacity: u64,
    #[cfg(feature = "fault-probe")]
    cut: (u8, u8),
}
impl RemoteDisk {
    pub fn attach(peer: TaskId, send: Capability, segment: Capability) -> Result<Self> {
        let rt = Runtime::x86_64();
        let task = rt.self_capability().map_err(|_| Error::new(EIO))?;
        if rt.memseg_map(segment, task, 0, CLIENT_VA, 2, RW).is_err() {
            let _ = rt.cap_drop(segment);
            let _ = rt.cap_drop(send);
            #[cfg(feature = "fault-probe")]
            diagnostic(2);
            return Err(Error::new(EIO));
        }
        #[cfg(feature = "fault-probe")]
        if rt.yield_to(segment) != Err(prima_runtime::Error::Denied) {
            return Err(Error::new(EIO));
        }
        let mut disk = Self {
            peer,
            send,
            segment,
            sequence: 0,
            failed: false,
            capacity: 0,
            #[cfg(feature = "fault-probe")]
            cut: (0, 0),
        };
        disk.call(SIZE, 0).inspect_err(|_| {
            #[cfg(feature = "fault-probe")]
            diagnostic(3);
        })?;
        disk.capacity = rt
            .read_user_u64(CLIENT_VA + CONTROL + 24)
            .map_err(|_| Error::new(EIO))?;
        if disk.capacity == 0 || !disk.capacity.is_multiple_of(BLOCK_SIZE) {
            return Err(Error::new(EIO));
        }
        Ok(disk)
    }
    #[cfg(feature = "fault-probe")]
    pub fn arm_cut(&mut self, stage: u8) {
        self.cut = (stage, 0);
    }
    #[cfg(feature = "fault-probe")]
    fn cut_point(&self, stage: u8) {
        if self.cut.0 == stage {
            let rt = Runtime::x86_64();
            if let Ok(serial) = rt.dev_ioport_create(0x3f8, 8) {
                for byte in b"FSR3|cut=".iter().copied().chain([b'0' + stage, b'\n']) {
                    let _ = rt.dev_ioport_out(serial, 0x3f8, byte);
                }
            }
            if let Ok(exit) = rt.dev_ioport_create(0xf4, 4) {
                let _ = rt.dev_ioport_out32(exit, 0xf4, 0x10);
            }
            loop {
                core::hint::spin_loop();
            }
        }
    }
    fn call(&mut self, op: u32, block: u64) -> Result<()> {
        if self.failed {
            return Err(Error::new(EIO));
        }
        self.sequence = self.sequence.checked_add(1).ok_or(Error::new(EIO))?;
        let rt = Runtime::x86_64();
        let ctl = CLIENT_VA + CONTROL;
        let result = (|| {
            rt.write_user_u32(ctl, self.sequence)?;
            rt.write_user_u32(ctl + 4, op)?;
            rt.write_user_bytes(ctl + 8, &block.to_le_bytes())?;
            fence(Ordering::Release);
            rt.send(
                self.peer,
                self.send,
                REQUEST | u64::from(self.sequence),
                &[],
            )?;
            // No recv: ordinary Store requests must remain queued for its main loop.
            // ponytail: one outstanding request; add multiplexing only with a real user.
            for _ in 0..100_000 {
                if rt.read_user_u32(ctl + 16)? == self.sequence {
                    fence(Ordering::Acquire);
                    return if rt.read_user_u32(ctl + 20)? == 0 {
                        Ok(())
                    } else {
                        Err(prima_runtime::Error::InvalidResponse)
                    };
                }
                rt.yield_to(self.send)?;
            }
            Err(prima_runtime::Error::Again)
        })();
        if result.is_err() {
            self.failed = true;
        }
        result.map_err(|_| Error::new(EIO))
    }
}
impl Disk for RemoteDisk {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        if !out.len().is_multiple_of(BLOCK_BYTES) {
            return Err(Error::new(EIO));
        }
        let rt = Runtime::x86_64();
        for (i, chunk) in out.chunks_mut(BLOCK_BYTES).enumerate() {
            self.call(READ, block.checked_add(i as u64).ok_or(Error::new(EIO))?)?;
            rt.read_user_bytes(CLIENT_VA, chunk)
                .map_err(|_| Error::new(EIO))?;
        }
        Ok(out.len())
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        if !data.len().is_multiple_of(BLOCK_BYTES) {
            return Err(Error::new(EIO));
        }
        let rt = Runtime::x86_64();
        for (i, chunk) in data.chunks(BLOCK_BYTES).enumerate() {
            rt.write_user_bytes(CLIENT_VA, chunk)
                .map_err(|_| Error::new(EIO))?;
            self.call(WRITE, block.checked_add(i as u64).ok_or(Error::new(EIO))?)?;
        }
        Ok(data.len())
    }
    fn sync(&mut self) -> Result<()> {
        #[cfg(feature = "fault-probe")]
        if self.cut.0 != 0 {
            self.cut.1 += 1;
            self.cut_point(if self.cut.1 == 1 { 1 } else { 3 });
        }
        self.call(FLUSH, 0)?;
        #[cfg(feature = "fault-probe")]
        if self.cut.0 != 0 {
            self.cut_point(if self.cut.1 == 1 { 2 } else { 4 });
        }
        Ok(())
    }
    fn size(&mut self) -> Result<u64> {
        Ok(self.capacity)
    }
}
impl Drop for RemoteDisk {
    fn drop(&mut self) {
        // No DMA targets this transport buffer; the block service uses its own bounce pages.
        let rt = Runtime::x86_64();
        if let Ok(task) = rt.self_capability() {
            let _ = rt.memseg_unmap(task, CLIENT_VA, 2);
        }
        let _ = rt.cap_drop(self.segment);
        let _ = rt.cap_drop(self.send);
    }
}

#[cfg(feature = "fault-probe")]
fn diagnostic(code: u8) {
    let rt = Runtime::x86_64();
    if let Ok(serial) = rt.dev_ioport_create(0x3f8, 8) {
        for byte in b"RDIAG|".iter().copied().chain([b'0' + code, b'\n']) {
            let _ = rt.dev_ioport_out(serial, 0x3f8, byte);
        }
        let _ = rt.dev_destroy(serial);
        let _ = rt.cap_drop(serial);
    }
}
