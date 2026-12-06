//! FS-R3/DRV-4: one-client block protocol and modern virtio device, in userspace.
use super::{DmaDirection, PciBar, PciConfig, PortPciConfig, VirtQueue, enumerate_bus};
use crate::{Capability, Error, Result, Rights, Runtime, X86_64Transport};

pub const CONNECT: u64 = 0xBD10_0000_0000_0000;
pub const ATTACH: u64 = 0xBD11_0000_0000_0000;
pub const REQUEST: u64 = 0xBD12_0000_0000_0000;
pub const CLIENT_VA: u64 = 0x0000_0d40_0000_0000;
pub const SERVER_VA: u64 = 0x0000_0e50_0000_0000;
pub const CONTROL: u64 = 4096;
pub const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
pub const READ: u32 = 1;
pub const WRITE: u32 = 2;
pub const FLUSH: u32 = 3;
pub const SIZE: u32 = 4;
pub const BLOCK_BYTES: usize = 4096;
const MMIO: u64 = SERVER_VA + 0x20_0000;
const DMA: u64 = SERVER_VA + 0x30_0000;
const STATUS: u64 = 32;
const FLUSH_FEATURE: u32 = 1 << 9;
type Rt = Runtime<X86_64Transport>;

/// Validation shared with the server; blocks are 4 KiB, capacity is in bytes.
pub fn valid_request(op: u32, block: u64, capacity: u64, read_only: bool) -> bool {
    match op {
        READ | WRITE => {
            !(op == WRITE && read_only)
                && block
                    .checked_add(1)
                    .and_then(|n| n.checked_mul(BLOCK_BYTES as u64))
                    .is_some_and(|end| end <= capacity)
        }
        FLUSH => !read_only && block == 0,
        SIZE => block == 0,
        _ => false,
    }
}

/// Fixed DMA buffers stay owned until reset is acknowledged. No automatic retry.
pub struct Device {
    queue: Option<VirtQueue>,
    window: Option<Capability>,
    mapped: bool,
    pages: [Option<(Capability, u64)>; 5],
    pub capacity: u64,
    pub read_only: bool,
    failed: bool,
}
impl Device {
    pub fn open(rt: &Rt) -> Result<Self> {
        let mut device = Self {
            queue: None,
            window: None,
            mapped: false,
            pages: [None; 5],
            capacity: 0,
            read_only: false,
            failed: false,
        };
        let config = rt.dev_ioport_create(0xcf8, 8)?;
        let result = device.initialize(rt, config);
        let _ = rt.dev_destroy(config);
        let _ = rt.cap_drop(config);
        result?;
        Ok(device)
    }
    fn initialize(&mut self, rt: &Rt, config: Capability) -> Result<()> {
        let mut target = None;
        enumerate_bus(
            0,
            |address| PortPciConfig::new(rt, config, address),
            |device| {
                if device.address.device == 4
                    && device.function.vendor_id == 0x1af4
                    && device.function.device_id == 0x1042
                {
                    for bar in device.function.bars.iter().flatten() {
                        if let PciBar::Memory {
                            base,
                            size,
                            address_64: true,
                            ..
                        } = *bar
                        {
                            target = Some((device.address, base, size));
                        }
                    }
                }
                Ok(())
            },
        )
        .map_err(|_| Error::InvalidResponse)?;
        let (address, base, size) = target.ok_or(Error::InvalidResponse)?;
        if size < 0x4000 {
            return Err(Error::InvalidResponse);
        }
        let mut cfg = PortPciConfig::new(rt, config, address);
        let command = cfg.read_u32(4).ok_or(Error::InvalidResponse)?;
        cfg.write_u32(4, (command & 0xffff) | 6)
            .ok_or(Error::InvalidResponse)?;
        let window = rt.dev_mmio_create(base, size)?;
        self.window = Some(window);
        rt.dev_mmio_map(window, 0, MMIO, size, true)?;
        self.mapped = true;
        rt.write_user_u8(MMIO + 0x14, 0)?;
        if rt.read_user_u8(MMIO + 0x14)? != 0 {
            return Err(Error::InvalidResponse);
        }
        rt.write_user_u8(MMIO + 0x14, 3)?;
        rt.write_user_u32(MMIO, 0)?;
        let low = rt.read_user_u32(MMIO + 4)?;
        self.read_only = low & (1 << 5) != 0;
        if low & FLUSH_FEATURE == 0 {
            return Err(Error::InvalidResponse);
        }
        rt.write_user_u32(MMIO, 1)?;
        if rt.read_user_u32(MMIO + 4)? & 1 == 0 {
            return Err(Error::InvalidResponse);
        }
        rt.write_user_u32(MMIO + 8, 0)?;
        rt.write_user_u32(MMIO + 12, FLUSH_FEATURE | (low & (1 << 5)))?;
        rt.write_user_u32(MMIO + 8, 1)?;
        rt.write_user_u32(MMIO + 12, 1)?;
        rt.write_user_u8(MMIO + 0x14, 0x0b)?;
        if rt.read_user_u8(MMIO + 0x14)? & 8 == 0 {
            return Err(Error::InvalidResponse);
        }
        let sectors = u64::from(rt.read_user_u32(MMIO + 0x2000)?)
            | (u64::from(rt.read_user_u32(MMIO + 0x2004)?) << 32);
        self.capacity = sectors.checked_mul(512).ok_or(Error::InvalidResponse)?;
        if self.capacity == 0 || !self.capacity.is_multiple_of(4096) {
            return Err(Error::InvalidResponse);
        }
        let task = rt.self_capability()?;
        for (i, direction) in [
            DmaDirection::ToDevice,
            DmaDirection::ToDevice,
            DmaDirection::FromDevice,
            DmaDirection::Both,
            DmaDirection::Both,
        ]
        .iter()
        .enumerate()
        {
            let segment = rt.memseg_create(1, RW)?;
            // Record immediately so partial setup follows the same cleanup path.
            self.pages[i] = Some((segment, 0));
            let buffer = rt.dev_dma_register(segment, 0, 1, *direction)?;
            self.pages[i] = Some((segment, buffer.phys));
            rt.memseg_map(segment, task, 0, DMA + i as u64 * 4096, 1, RW)?;
        }
        let phys = |i: usize| self.pages[i].expect("allocated page").1;
        self.queue = Some(VirtQueue::new(
            rt,
            MMIO,
            MMIO + 0x3000,
            DMA,
            phys(0),
            DMA + 4096,
            phys(1),
            DMA + 8192,
            phys(2),
        )?);
        rt.write_user_u8(MMIO + 0x14, 0x0f)?;
        Ok(())
    }
    pub fn execute(
        &mut self,
        rt: &Rt,
        op: u32,
        block: u64,
        bytes: &mut [u8; BLOCK_BYTES],
    ) -> Result<()> {
        if self.failed || !valid_request(op, block, self.capacity, self.read_only) {
            return Err(Error::InvalidInput);
        }
        if op == SIZE {
            return Ok(());
        }
        let result = self.transfer(rt, op, block, bytes);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn transfer(
        &mut self,
        rt: &Rt,
        op: u32,
        block: u64,
        bytes: &mut [u8; BLOCK_BYTES],
    ) -> Result<()> {
        let ctrl = DMA + 3 * 4096;
        let data = DMA + 4 * 4096;
        let kind = match op {
            READ => 0,
            WRITE => 1,
            FLUSH => 4,
            _ => return Err(Error::InvalidInput),
        };
        rt.write_user_u32(ctrl, kind)?;
        rt.write_user_u32(ctrl + 4, 0)?;
        rt.write_user_bytes(ctrl + 8, &(block * 8).to_le_bytes())?;
        rt.write_user_u8(ctrl + STATUS, 0xff)?;
        if op == WRITE {
            rt.write_user_bytes(data, bytes)?;
        }
        let cp = self.pages[3].ok_or(Error::InvalidResponse)?.1;
        let dp = self.pages[4].ok_or(Error::InvalidResponse)?.1;
        let parts = [
            (cp, 16, false),
            (dp, BLOCK_BYTES as u32, op == READ),
            (cp + STATUS, 1, true),
        ];
        let flush = [(cp, 16, false), (cp + STATUS, 1, true)];
        let queue = self.queue.as_mut().ok_or(Error::InvalidResponse)?;
        let head = queue.submit_chain_mixed(rt, if op == FLUSH { &flush } else { &parts })?;
        queue.notify(rt)?;
        for _ in 0..2_000_000 {
            if let Some(done) = queue.poll(rt)? {
                let expected = if op == READ {
                    BLOCK_BYTES as u32 + 1
                } else {
                    1
                };
                if done.id != head || done.len != expected || rt.read_user_u8(ctrl + STATUS)? != 0 {
                    return Err(Error::InvalidResponse);
                }
                if op == READ {
                    rt.read_user_bytes(data, bytes)?;
                }
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(Error::Again)
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        let rt = Runtime::x86_64();
        if self.mapped
            && (rt.write_user_u8(MMIO + 0x14, 0).is_err() || rt.read_user_u8(MMIO + 0x14) != Ok(0))
        {
            // Device quiescence unconfirmed: retain DMA and mappings until teardown.
            return;
        }
        if let Ok(task) = rt.self_capability() {
            for (i, page) in self.pages.iter_mut().enumerate() {
                if let Some((cap, _)) = page.take() {
                    let _ = rt.memseg_unmap(task, DMA + i as u64 * 4096, 1);
                    let _ = rt.dev_dma_unregister(cap);
                    let _ = rt.memseg_destroy(cap);
                    let _ = rt.cap_drop(cap);
                }
            }
        }
        if let Some(window) = self.window.take() {
            if self.mapped {
                let _ = rt.dev_mmio_unmap(window, MMIO);
            }
            let _ = rt.dev_destroy(window);
            let _ = rt.cap_drop(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block_admission_rejects_unknown_readonly_overflow_and_cross_capacity() {
        assert!(valid_request(READ, 0, 4096, true));
        assert!(!valid_request(WRITE, 0, 4096, true));
        assert!(!valid_request(FLUSH, 0, 4096, true));
        assert!(!valid_request(READ, 1, 4096, false));
        assert!(!valid_request(READ, u64::MAX, u64::MAX, false));
        assert!(!valid_request(99, 0, 4096, false));
        assert!(!valid_request(FLUSH, 1, 4096, false));
    }
}
