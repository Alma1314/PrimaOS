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

/// MBR partition type used by 7-F system disks for the RedoxFS root partition.
pub const ROOT_PARTITION_TYPE: u8 = 0xda;

/// Parse an MBR sector and return the first partition of `partition_type` as
/// `(start_lba, capacity_bytes)`. Rejects missing signatures, zero fields and
/// capacities that are not a multiple of the 4 KiB filesystem block.
pub fn parse_mbr_partition(bytes: &[u8], partition_type: u8) -> Option<(u64, u64)> {
    if bytes.len() < 512 || bytes[510] != 0x55 || bytes[511] != 0xaa {
        return None;
    }
    for index in 0..4 {
        let entry = &bytes[446 + index * 16..446 + index * 16 + 16];
        if entry[4] != partition_type {
            continue;
        }
        let start = u32::from_le_bytes(entry[8..12].try_into().expect("4 bytes"));
        let sectors = u32::from_le_bytes(entry[12..16].try_into().expect("4 bytes"));
        if start == 0 || sectors == 0 {
            continue;
        }
        let capacity = u64::from(sectors) * 512;
        if capacity < BLOCK_BYTES as u64 || !capacity.is_multiple_of(BLOCK_BYTES as u64) {
            continue;
        }
        return Some((u64::from(start), capacity));
    }
    None
}

/// Fixed DMA buffers stay owned until reset is acknowledged. No automatic retry.
pub struct Device {
    queue: Option<VirtQueue>,
    window: Option<Capability>,
    mapped: bool,
    pages: [Option<(Capability, u64)>; 5],
    pub capacity: u64,
    pub read_only: bool,
    base_sector: u64,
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
            base_sector: 0,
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
        let high = rt.read_user_u32(MMIO + 4)?;
        if high & 1 == 0 {
            return Err(Error::InvalidResponse);
        }
        // Accept VIRTIO_F_ACCESS_PLATFORM (word 1 bit 1) when offered behind an IOMMU.
        let driver_high = 1 | (high & 2);
        rt.write_user_u32(MMIO + 8, 0)?;
        rt.write_user_u32(MMIO + 12, FLUSH_FEATURE | (low & (1 << 5)))?;
        rt.write_user_u32(MMIO + 8, 1)?;
        rt.write_user_u32(MMIO + 12, driver_high)?;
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
        // 7-F system disk: a partition table at LBA 0 selects the RedoxFS root
        // partition; raw volumes keep block 0 as filesystem block 0.
        let mut sector_zero = [0u8; BLOCK_BYTES];
        self.transfer(rt, READ, 0, &mut sector_zero)?;
        if let Some((base_sector, capacity)) =
            parse_mbr_partition(&sector_zero, ROOT_PARTITION_TYPE)
            && base_sector * 512 + capacity <= self.capacity
        {
            self.base_sector = base_sector;
            self.capacity = capacity;
        }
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
        let sector = self
            .base_sector
            .checked_add(block.checked_mul(8).ok_or(Error::InvalidInput)?)
            .ok_or(Error::InvalidInput)?;
        rt.write_user_bytes(ctrl + 8, &sector.to_le_bytes())?;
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
/// Result of a deliberately unmapped DMA read (7-F / DRV-1 negative evidence).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnmappedDmaOutcome {
    /// The device completed the request (status byte observed).
    pub completed: bool,
    /// Request status (0xff when the request never completed).
    pub status: u8,
    /// Every byte of the unmapped scratch page stayed at the sentinel value.
    pub intact: bool,
}

impl Device {
    /// Open the virtio-blk device and bind its BDF to this task's IOMMU domain.
    ///
    /// On platforms without an IOMMU the bind fails and the device is dropped,
    /// keeping the no-isolation configuration explicit rather than silently
    /// claiming isolation.
    pub fn open_bound(rt: &Rt, bdf: u16) -> Result<(Self, u16)> {
        let device = Self::open(rt)?;
        let domain = rt.dev_iommu_bind(bdf)?;
        Ok((device, domain))
    }

    /// Submit one read whose data descriptor targets a registered-then-unregistered
    /// IOVA. With an active IOMMU domain the device must not modify the page.
    pub fn read_into_unmapped(&mut self, rt: &Rt, scratch_va: u64) -> Result<UnmappedDmaOutcome> {
        if self.failed {
            return Err(Error::InvalidInput);
        }
        let task = rt.self_capability()?;
        let segment = rt.memseg_create(1, RW)?;
        if let Err(error) = rt.memseg_map(segment, task, 0, scratch_va, 1, RW) {
            let _ = rt.memseg_destroy(segment);
            let _ = rt.cap_drop(segment);
            return Err(error);
        }
        let result = (|| {
            let buffer = rt.dev_dma_register(segment, 0, 1, DmaDirection::FromDevice)?;
            for word in 0..(BLOCK_BYTES / 4) as u64 {
                rt.write_user_u32(scratch_va + word * 4, 0xa5a5_a5a5)?;
            }
            // Removing the registration clears the IOMMU leaf mapping; the
            // segment remains mapped so the CPU can still inspect it.
            rt.dev_dma_unregister(segment)?;
            let ctrl = DMA + 3 * 4096;
            rt.write_user_u32(ctrl, 0)?;
            rt.write_user_u32(ctrl + 4, 0)?;
            rt.write_user_u32(ctrl + 8, 0)?;
            rt.write_user_u32(ctrl + 12, 0)?;
            rt.write_user_u8(ctrl + STATUS, 0xff)?;
            let cp = self.pages[3].ok_or(Error::InvalidResponse)?.1;
            let parts = [
                (cp, 16, false),
                (buffer.phys, BLOCK_BYTES as u32, true),
                (cp + STATUS, 1, true),
            ];
            let queue = self.queue.as_mut().ok_or(Error::InvalidResponse)?;
            let head = queue.submit_chain_mixed(rt, &parts)?;
            queue.notify(rt)?;
            let mut completed = false;
            let mut status = 0xffu8;
            let mut polls = 0u32;
            while polls < 200_000 {
                match queue.poll(rt) {
                    Ok(Some(done)) => {
                        if done.id == head {
                            completed = true;
                            status = rt.read_user_u8(ctrl + STATUS)?;
                        }
                        break;
                    }
                    Ok(None) => polls += 1,
                    Err(_) => break,
                }
            }
            let mut intact = true;
            for word in 0..(BLOCK_BYTES / 4) as u64 {
                if rt.read_user_u32(scratch_va + word * 4)? != 0xa5a5_a5a5 {
                    intact = false;
                    break;
                }
            }
            Ok(UnmappedDmaOutcome {
                completed,
                status,
                intact,
            })
        })();
        let _ = rt.memseg_unmap(task, scratch_va, 1);
        let _ = rt.memseg_destroy(segment);
        let _ = rt.cap_drop(segment);
        result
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
    fn mbr_partition_parser_selects_root_partition_and_rejects_bad_geometry() {
        let mut sector = [0u8; BLOCK_BYTES];
        sector[510] = 0x55;
        sector[511] = 0xaa;
        // slot 0: unrelated type; slot 2: Prima root partition at LBA 14336 (32768 sectors).
        sector[446 + 4] = 0x20;
        let entry = &mut sector[446 + 2 * 16..446 + 2 * 16 + 16];
        entry[4] = ROOT_PARTITION_TYPE;
        entry[8..12].copy_from_slice(&14336u32.to_le_bytes());
        entry[12..16].copy_from_slice(&32768u32.to_le_bytes());
        assert_eq!(
            parse_mbr_partition(&sector, ROOT_PARTITION_TYPE),
            Some((14336, 16 * 1024 * 1024))
        );
        assert_eq!(parse_mbr_partition(&sector, 0x7f), None);
        sector[511] = 0;
        assert_eq!(parse_mbr_partition(&sector, ROOT_PARTITION_TYPE), None);
        let mut short = [0u8; 512];
        short[510] = 0x55;
        short[511] = 0xaa;
        let entry = &mut short[446..462];
        entry[4] = ROOT_PARTITION_TYPE;
        entry[8..12].copy_from_slice(&1u32.to_le_bytes());
        entry[12..16].copy_from_slice(&3u32.to_le_bytes()); // < 4096 bytes
        assert_eq!(parse_mbr_partition(&short, ROOT_PARTITION_TYPE), None);
    }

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
