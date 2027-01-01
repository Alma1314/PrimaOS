//! FS-R3/DRV-4: one-client block protocol and modern virtio device, in userspace.
use prima_runtime::device::{
    DmaDirection, PciBar, PciConfig, PortPciConfig, VirtQueue, enumerate_bus,
};
use prima_runtime::{Capability, Error, Result, Runtime, X86_64Transport};

use prima_runtime::device::block::*;

const MMIO: u64 = SERVER_VA + 0x20_0000;
const DMA: u64 = SERVER_VA + 0x30_0000;
const POLLS: u32 = 2_000_000;
const STATUS: u64 = 32;
const FLUSH_FEATURE: u32 = 1 << 9;
type Rt = Runtime<X86_64Transport>;

/// 7-G：写 `device_status = 0` 并在有界轮询内读回；与 `dma::stop` 同一
/// 系统调用序列，但把最后一次真实读回值交给调用方（非 0 = 未确认停止）。
fn stop_confirm(rt: &Rt, status: u64, readback: &mut u8) -> Result<()> {
    rt.write_user_u8(status, 0)?;
    for _ in 0..10_000 {
        let value = rt.read_user_u8(status)?;
        *readback = value;
        if value == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(Error::InvalidResponse)
}

/// 7-G：隔离诱饵页槽位数上限（旧实例 DMA 页最多 5 个 + 占位帧；加上 5 个新环页须 ≤ 16 个 DMA 登记上限）。
pub const GUARD_CAPS: usize = if cfg!(feature = "driver-death") {
    10
} else {
    0
};
const _: () = assert!(GUARD_CAPS + 5 <= 16);

/// Fixed DMA buffers stay owned until reset is acknowledged. No automatic retry.
pub struct Device {
    queue: Option<VirtQueue>,
    window: Option<Capability>,
    mapped: bool,
    pages: [Option<crate::dma::Page>; 5],
    pub capacity: u64,
    pub read_only: bool,
    base_sector: u64,
    iommu_bound: bool,
    failed: bool,
    /// 7-G：written device_status=0 and observed readback 0 in this instance.
    reset_confirmed: bool,
    /// 7-G：last device_status byte read back while confirming stop (0 = confirmed).
    stop_readback: u8,
    /// 7-G：the last submit attempt found no free descriptor chain.
    queue_full: bool,
    /// 7-G：隔离诱饵页（旧实例在途 DMA 物理页，以 Both 权限登记但绝不进入新队列）。
    /// 持有其 Segment cap 使帧在新实例期间保持隔离；不随 Device release 释放。
    guard_caps: [Option<Capability>; GUARD_CAPS],
    guard_phys: [u64; GUARD_CAPS],
    guard_count: u8,
}

/// 7-G：新 DMA 页物理地址若仍是旧实例在途 DMA 的地址，必须改作隔离诱饵页。
pub fn dma_phys_forbidden(phys: u64, forbidden: &[u64]) -> bool {
    phys != 0 && forbidden.contains(&phys)
}

/// 从 512 字节 MBR 头解析 RedoxFS 根分区，并要求分区末端不超过设备容量。
fn root_partition_from_mbr_header(header: &[u8], capacity: u64) -> Option<(u64, u64)> {
    parse_mbr_partition(header, ROOT_PARTITION_TYPE).filter(|(base, part)| {
        base.checked_mul(512)
            .and_then(|start| start.checked_add(*part))
            .is_some_and(|end| end <= capacity)
    })
}

/// 7-G driver-death hook: identity of a submitted but unharvested read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingRead {
    pub block: u64,
    pub head: u16,
    pub generation: u32,
}
impl Device {
    pub fn open(rt: &Rt) -> Result<Self> {
        Self::open_inner(rt, None).map(|(device, _)| device)
    }

    fn empty() -> Self {
        Self {
            queue: None,
            window: None,
            mapped: false,
            pages: [const { None }; 5],
            capacity: 0,
            read_only: false,
            base_sector: 0,
            iommu_bound: false,
            failed: false,
            reset_confirmed: false,
            stop_readback: 0xff,
            queue_full: false,
            guard_caps: [None; GUARD_CAPS],
            guard_phys: [0; GUARD_CAPS],
            guard_count: 0,
        }
    }
    fn open_inner(rt: &Rt, bdf: Option<u16>) -> Result<(Self, u16)> {
        let mut device = Self::empty();
        let config = rt.dev_ioport_create(0xcf8, 8)?;
        let result = device.initialize(rt, config, bdf);
        let _ = rt.dev_destroy(config);
        let _ = rt.cap_drop(config);
        let domain = result?;
        Ok((device, domain))
    }
    fn initialize(&mut self, rt: &Rt, config: Capability, bdf: Option<u16>) -> Result<u16> {
        let domain = self.prepare(rt, config, bdf, &[], &[None; 5])?;
        self.activate(rt)?;
        Ok(domain)
    }
    /// Phase 1 (7-G takeover): bind the BDF to this task's IOMMU domain, map
    /// MMIO, write `device_status = 0` and observe the readback (0 = stop
    /// confirmed). A successful bind after the old task died is the only
    /// userspace-visible DMA-invalidation completion evidence: the kernel clears
    /// the BDF binding only after both context and IOTLB flushes returned
    /// completion; otherwise it returns `Error::Again` (AlreadyBound).
    /// No feature negotiation, DMA page allocation, queue programming or device
    /// request happens in this phase; forbidden old DMA frames are quarantined
    /// as Both decoys immediately after the new domain is bound.
    fn prepare(
        &mut self,
        rt: &Rt,
        config: Capability,
        bdf: Option<u16>,
        _forbidden: &[u64],
        old_caps: &[Option<Capability>; 5],
    ) -> Result<u16> {
        let mut target = None;
        enumerate_bus(
            0,
            |address| PortPciConfig::new(rt, config, address),
            |device| {
                let address = device.address;
                let actual = (u16::from(address.bus) << 8)
                    | (u16::from(address.device) << 3)
                    | u16::from(address.function);
                if actual == bdf.unwrap_or(4 << 3)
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
        // Even the partition discovery read must run behind translation.
        let domain = if let Some(requested) = bdf {
            rt.dev_iommu_bind(requested)?
        } else {
            0
        };
        self.iommu_bound = bdf.is_some();
        if self.iommu_bound {
            self.adopt_old_guard_caps(rt, old_caps)?;
        }
        let mut cfg = PortPciConfig::new(rt, config, address);
        let command = cfg.read_u32(4).ok_or(Error::InvalidResponse)?;
        cfg.write_u32(4, (command & 0xffff) | 6)
            .ok_or(Error::InvalidResponse)?;
        let window = rt.dev_mmio_create(base, size)?;
        self.window = Some(window);
        rt.dev_mmio_map(window, 0, MMIO, size, true)?;
        self.mapped = true;
        let mut readback = 0xffu8;
        let stopped = stop_confirm(rt, MMIO + 0x14, &mut readback);
        self.stop_readback = readback;
        self.reset_confirmed = stopped.is_ok() && readback == 0;
        stopped?;
        Ok(domain)
    }
    /// Phase 2 (7-G takeover): only after the supervisor issued `Bind` permission.
    /// Negotiates features, allocates DMA pages, programs the queue and performs
    /// the initial MBR read. The stop readback and `reset_confirmed` stay those
    /// observed in phase 1.
    pub fn activate(&mut self, rt: &Rt) -> Result<()> {
        self.activate_with_guards(rt, &[], |_| {})
    }

    /// Phase 2 with old-instance DMA quarantine: any new DMA page whose physical
    /// address is in `forbidden` (old in-flight DMA pages) is returned and the
    /// frame is pinned as a Both-access decoy mapping outside the new queue, so
    /// a late old DMA can only reach isolated unused memory (never new rings or
    /// request buffers). `stage` reports progress for diagnostics.
    pub fn activate_with_guards<F: FnMut(u8)>(
        &mut self,
        rt: &Rt,
        forbidden: &[u64],
        mut stage: F,
    ) -> Result<()> {
        stage(0);
        rt.write_user_u8(MMIO + 0x14, 3)?;
        rt.write_user_u32(MMIO, 0)?;
        let low = rt.read_user_u32(MMIO + 4)?;
        self.read_only = low & (1 << 5) != 0;
        if low & FLUSH_FEATURE == 0 {
            return Err(Error::InvalidResponse);
        }
        rt.write_user_u32(MMIO, 1)?;
        let high = rt.read_user_u32(MMIO + 4)?;
        if high & 1 == 0 || (self.iommu_bound && high & 2 == 0) {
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
        stage(1);
        let task = rt.self_capability()?;
        stage(2);
        for (i, direction) in [
            DmaDirection::ToDevice,
            DmaDirection::ToDevice,
            // QEMU reads used.idx when enabling a split queue. Only this
            // dedicated used-ring page needs both device reads and writes.
            DmaDirection::Both,
            DmaDirection::Both,
            DmaDirection::Both,
        ]
        .iter()
        .enumerate()
        {
            let mut attempts = 0u32;
            loop {
                crate::dma::Page::allocate(
                    &mut self.pages[i],
                    rt,
                    task,
                    DMA + i as u64 * 4096,
                    RW,
                    *direction,
                )?;
                let phys = self.pages[i].as_ref().expect("allocated page").phys;
                if !dma_phys_forbidden(phys, forbidden) {
                    break;
                }
                // 仍被旧实例在途 DMA 引用的帧：释放该角色页并以 Both 诱饵页重新
                // 取得同一回收帧（不进入新队列/请求缓冲），再重试角色页。
                let page = self.pages[i].take().expect("allocated page");
                crate::dma::Page::release(page, rt, task)?;
                let Some(slot) = self.guard_caps.iter().position(|slot| slot.is_none()) else {
                    return Err(Error::Again);
                };
                let guard = rt.memseg_create(1, RW)?;
                let buffer = rt.dev_dma_register(guard, 0, 1, DmaDirection::Both)?;
                self.guard_caps[slot] = Some(guard);
                self.guard_phys[slot] = buffer.phys;
                self.guard_count = self.guard_count.max(slot as u8 + 1);
                attempts += 1;
                if attempts > 8 {
                    return Err(Error::Again);
                }
            }
        }
        stage(3);
        let phys = |i: usize| self.pages[i].as_ref().expect("allocated page").phys;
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
        stage(4);
        // 7-F system disk: a partition table at LBA 0 selects the RedoxFS root
        // partition; raw volumes keep block 0 as filesystem block 0.
        // The device writes block 0 into the mapped DMA data page; read only the
        // 512-byte MBR header into a small local instead of keeping a 4 KiB
        // sector buffer alive in this frame. BETA's block-service stack is 4
        // pages and the nested open/activate frames were already close to it.
        self.transfer(rt, READ, 0, None, POLLS)?;
        let mut header = [0u8; 512];
        rt.read_user_bytes(DMA + 4 * 4096, &mut header)?;
        if let Some((base_sector, capacity)) =
            root_partition_from_mbr_header(&header, self.capacity)
        {
            self.base_sector = base_sector;
            self.capacity = capacity;
        }
        stage(5);
        Ok(())
    }

    /// 7-G：当前 DMA 环/缓冲页的物理地址（未分配为 0），供接管隔离诱饵使用。
    pub fn dma_phys(&self) -> [u64; 5] {
        let mut out = [0u64; 5];
        for (index, page) in self.pages.iter().enumerate() {
            if let Some(page) = page {
                out[index] = page.phys;
            }
        }
        out
    }

    /// 7-G：已登记的隔离诱饵页实际物理地址（用于核对等于旧实例页）。
    pub fn guard_phys(&self) -> [u64; GUARD_CAPS] {
        self.guard_phys
    }

    pub fn guard_count(&self) -> u8 {
        self.guard_count
    }

    /// 7-G：当前 5 个 DMA 环/缓冲页的 Segment 根 cap（旧探针派生移交用）。
    pub fn dma_caps(&self) -> [Option<Capability>; 5] {
        let mut out = [None; 5];
        for (index, page) in self.pages.iter().enumerate() {
            if let Some(page) = page {
                out[index] = Some(page.cap);
            }
        }
        out
    }

    /// 7-G：接管 worker 在 `dev_iommu_bind` 成功后、任何 MMIO/status 写与新页
    /// 分配之前，对旧实例移交的 5 个 Segment cap 逐个以 Both 权限登记为隔离诱饵；
    /// 保留 cap 使旧帧确定性地保持存活、不进入回收池，也不可能被新环页复用。
    fn adopt_old_guard_caps(&mut self, rt: &Rt, old_caps: &[Option<Capability>; 5]) -> Result<()> {
        for cap in old_caps.iter().flatten() {
            let Some(slot) = self.guard_caps.iter().position(|slot| slot.is_none()) else {
                return Err(Error::Again);
            };
            let buffer = rt.dev_dma_register(*cap, 0, 1, DmaDirection::Both)?;
            self.guard_caps[slot] = Some(*cap);
            self.guard_phys[slot] = buffer.phys;
            self.guard_count = self.guard_count.max(slot as u8 + 1);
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
        self.submit(rt, op, block, bytes, POLLS)
    }

    pub fn partition_start(&self) -> u64 {
        self.base_sector
    }

    /// A zero budget still submits and notifies. The caller must retire this
    /// device before reusing its DMA buffers on timeout.
    pub fn read_with_budget(
        &mut self,
        rt: &Rt,
        block: u64,
        bytes: &mut [u8; BLOCK_BYTES],
        polls: u32,
    ) -> Result<()> {
        if self.failed || !valid_request(READ, block, self.capacity, self.read_only) {
            return Err(Error::InvalidInput);
        }
        self.submit(rt, READ, block, bytes, polls)
    }

    /// 7-G driver-death hook: publish and notify one READ to the device without
    /// polling for its completion. The status byte remains `0xff`; the caller
    /// is expected to terminate this driver instance before harvesting it.
    pub fn arm_read(&mut self, rt: &Rt, block: u64) -> Result<PendingRead> {
        if self.failed || !valid_request(READ, block, self.capacity, self.read_only) {
            return Err(Error::InvalidInput);
        }
        self.queue_full = false;
        let ctrl = DMA + 3 * 4096;
        rt.write_user_u32(ctrl, 0)?;
        rt.write_user_u32(ctrl + 4, 0)?;
        let sector = self
            .base_sector
            .checked_add(block.checked_mul(8).ok_or(Error::InvalidInput)?)
            .ok_or(Error::InvalidInput)?;
        rt.write_user_bytes(ctrl + 8, &sector.to_le_bytes())?;
        rt.write_user_u8(ctrl + STATUS, 0xff)?;
        let cp = self.pages[3].as_ref().ok_or(Error::InvalidResponse)?.phys;
        let dp = self.pages[4].as_ref().ok_or(Error::InvalidResponse)?.phys;
        let parts = [
            (cp, 16, false),
            (dp, BLOCK_BYTES as u32, true),
            (cp + STATUS, 1, true),
        ];
        let submitted = {
            let queue = self.queue.as_mut().ok_or(Error::InvalidResponse)?;
            let generation = queue.generation();
            (queue.submit_chain_mixed(rt, &parts), generation)
        };
        let (head, generation) = match submitted {
            (Ok(head), generation) => (head, generation),
            (Err(error), _) => {
                if error == Error::Again {
                    self.queue_full = true;
                }
                return Err(error);
            }
        };
        {
            let queue = self.queue.as_mut().ok_or(Error::InvalidResponse)?;
            queue.notify(rt)?;
        }
        Ok(PendingRead {
            block,
            head,
            generation,
        })
    }

    fn submit(
        &mut self,
        rt: &Rt,
        op: u32,
        block: u64,
        bytes: &mut [u8; BLOCK_BYTES],
        polls: u32,
    ) -> Result<()> {
        let result = self.transfer(rt, op, block, Some(bytes), polls);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    /// 7-G：reset has been acknowledged (device_status=0 read back 0) in this
    /// instance. False before initialization completes or after an explicit
    /// stop request failed to be acknowledged.
    pub fn reset_confirmed(&self) -> bool {
        self.reset_confirmed
    }

    /// 7-G：最后一次设备停止读回的真实状态字节（0 = 已确认；0xff = 未确认）。
    pub fn stop_readback(&self) -> u8 {
        self.stop_readback
    }

    /// 7-G：whether the last failed submit found the device queue full.
    pub fn queue_full(&self) -> bool {
        self.queue_full
    }

    /// Current virtqueue generation (None before the queue is programmed).
    pub fn queue_generation(&self) -> Option<u32> {
        self.queue.as_ref().map(|queue| queue.generation())
    }

    fn transfer(
        &mut self,
        rt: &Rt,
        op: u32,
        block: u64,
        bytes: Option<&mut [u8; BLOCK_BYTES]>,
        polls: u32,
    ) -> Result<()> {
        self.queue_full = false;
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
            let bytes = bytes.as_deref().ok_or(Error::InvalidInput)?;
            rt.write_user_bytes(data, bytes)?;
        }
        let cp = self.pages[3].as_ref().ok_or(Error::InvalidResponse)?.phys;
        let dp = self.pages[4].as_ref().ok_or(Error::InvalidResponse)?.phys;
        let parts = [
            (cp, 16, false),
            (dp, BLOCK_BYTES as u32, op == READ),
            (cp + STATUS, 1, true),
        ];
        let flush = [(cp, 16, false), (cp + STATUS, 1, true)];
        let submitted = {
            let queue = self.queue.as_mut().ok_or(Error::InvalidResponse)?;
            queue.submit_chain_mixed(rt, if op == FLUSH { &flush } else { &parts })
        };
        let head = match submitted {
            Ok(head) => head,
            Err(error) => {
                if error == Error::Again {
                    self.queue_full = true;
                }
                return Err(error);
            }
        };
        {
            let queue = self.queue.as_mut().ok_or(Error::InvalidResponse)?;
            queue.notify(rt)?;
        }
        let queue = self.queue.as_mut().ok_or(Error::InvalidResponse)?;
        for _ in 0..polls {
            if let Some(done) = queue.poll(rt)? {
                let expected = if op == READ {
                    BLOCK_BYTES as u32 + 1
                } else {
                    1
                };
                if done.id != head || done.len != expected || rt.read_user_u8(ctrl + STATUS)? != 0 {
                    return Err(Error::InvalidResponse);
                }
                if op == READ
                    && let Some(bytes) = bytes
                {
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
        Self::open_inner(rt, Some(bdf))
    }

    /// 7-G 接管阶段 1（独立驱动任务）：只做 BDF 绑定与设备停止确认，不做任何
    /// 新实例设备操作（不协商特性、不分配 DMA 页、不编程队列、不发请求）。
    /// 旧任务死亡后 `dev_iommu_bind` 返回 `Error::Again` 表示旧上下文的
    /// 上下文/IOTLB 失效尚未确认（内核保留绑定与域页表）；成功返回则证明两项
    /// 失效均已分别回报完成且旧绑定已释放。`stop_readback()` 给出真实读回字节。
    pub fn open_bound_quiesced(
        rt: &Rt,
        bdf: u16,
        forbidden: &[u64],
        old_caps: &[Option<Capability>; 5],
    ) -> Result<(Self, u16)> {
        let mut device = Self::empty();
        let config = rt.dev_ioport_create(0xcf8, 8)?;
        let result = device.prepare(rt, config, Some(bdf), forbidden, old_caps);
        let _ = rt.dev_destroy(config);
        let _ = rt.cap_drop(config);
        let domain = result?;
        Ok((device, domain))
    }

    /// Stop submissions permanently and wait for the device to acknowledge reset.
    pub fn stop(&mut self, rt: &Rt) -> Result<()> {
        self.failed = true;
        if self.mapped {
            let mut readback = self.stop_readback;
            let result = stop_confirm(rt, MMIO + 0x14, &mut readback);
            self.stop_readback = readback;
            self.reset_confirmed = result.is_ok() && readback == 0;
            return result;
        }
        Ok(())
    }

    /// Submit one read whose data descriptor targets a registered-then-unregistered
    /// IOVA. With an active IOMMU domain the device must not modify the page.
    pub fn read_into_unmapped(&mut self, rt: &Rt, scratch_va: u64) -> Result<UnmappedDmaOutcome> {
        self.probe_stale_write(rt, scratch_va, false)
    }

    /// Keep the same page but replace its writable IOVA with a read-only one.
    #[cfg(feature = "iommu-probe")]
    pub fn read_into_restricted(&mut self, rt: &Rt, scratch_va: u64) -> Result<UnmappedDmaOutcome> {
        self.probe_stale_write(rt, scratch_va, true)
    }

    fn probe_stale_write(
        &mut self,
        rt: &Rt,
        scratch_va: u64,
        rebind: bool,
    ) -> Result<UnmappedDmaOutcome> {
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
        let mut registered = false;
        let result = (|| {
            let buffer = rt.dev_dma_register(segment, 0, 1, DmaDirection::FromDevice)?;
            registered = true;
            for word in 0..(BLOCK_BYTES / 4) as u64 {
                rt.write_user_u32(scratch_va + word * 4, 0xa5a5_a5a5)?;
            }
            let ctrl = DMA + 3 * 4096;
            rt.write_user_u32(ctrl, 0)?;
            rt.write_user_u32(ctrl + 4, 0)?;
            rt.write_user_u32(ctrl + 8, 0)?;
            rt.write_user_u32(ctrl + 12, 0)?;
            rt.write_user_u8(ctrl + STATUS, 0xff)?;
            let cp = self.pages[3].as_ref().ok_or(Error::InvalidResponse)?.phys;
            let parts = [
                (cp, 16, false),
                (buffer.phys, BLOCK_BYTES as u32, true),
                (cp + STATUS, 1, true),
            ];
            // Prepare under the old grant, publish only after invalidation.
            // Removing the registration clears the IOMMU leaf mapping; the
            // segment remains mapped so the CPU can still inspect it.
            rt.dev_dma_unregister(segment)?;
            registered = false;
            if rt.dev_dma_unregister(segment) != Err(Error::NotFound) {
                return Err(Error::InvalidResponse);
            }
            if rebind {
                let replacement = rt.dev_dma_register(segment, 0, 1, DmaDirection::ToDevice)?;
                registered = true;
                if replacement.phys != buffer.phys {
                    return Err(Error::InvalidResponse);
                }
                // A distinct pattern represents the new use of this page.
                for word in 0..(BLOCK_BYTES / 4) as u64 {
                    rt.write_user_u32(scratch_va + word * 4, 0x3cc3_3cc3)?;
                }
            }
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
            let sentinel = if rebind { 0x3cc3_3cc3 } else { 0xa5a5_a5a5 };
            let mut intact = true;
            for word in 0..(BLOCK_BYTES / 4) as u64 {
                if rt.read_user_u32(scratch_va + word * 4)? != sentinel {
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
        if !matches!(&result, Ok(outcome) if outcome.completed && outcome.intact) {
            // A late request could reach this IOVA if the scratch page were
            // recycled. Keep it pinned unless reset has been acknowledged.
            self.stop(rt)?;
        }
        if registered {
            rt.dev_dma_unregister(segment)?;
        }
        rt.memseg_unmap(task, scratch_va, 1)?;
        rt.memseg_destroy(segment)?;
        rt.cap_drop(segment)?;
        result
    }
}

impl Device {
    /// Consume the device and report whether reset and DMA reclamation succeeded.
    pub fn close(mut self, rt: &Rt) -> Result<()> {
        self.release(rt)
    }

    /// Only after authorized activation and a successful second reset.
    /// The manager retains destroy rights for the five inherited segments.
    /// Do not release guards from Drop or any failed setup path.
    #[cfg(feature = "driver-death")]
    pub fn close_after_takeover(mut self, rt: &Rt) -> Result<()> {
        self.release(rt)?;
        if self.guard_count != 5 {
            return Err(Error::InvalidResponse);
        }
        close_takeover_guards(rt, &mut self.guard_caps)
    }

    /// R4：替代服务保持新设备/队列存活时，仅注销并 drop 五个旧实例隔离诱饵
    /// 登记（管理器据此可回收旧段），不释放新实例的队列与 DMA 页。
    #[cfg(feature = "driver-death")]
    pub fn release_takeover_guards(&mut self, rt: &Rt) -> Result<()> {
        if self.guard_count != 5 {
            return Err(Error::InvalidResponse);
        }
        close_takeover_guards(rt, &mut self.guard_caps)
    }

    fn release(&mut self, rt: &Rt) -> Result<()> {
        crate::dma::release(rt, &mut self.window, self.mapped, MMIO, &mut self.pages)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.release(&Runtime::x86_64());
    }
}

/// Worker 侧接管结束后的五段隔离诱饵注销与能力 drop。每个成功的注销/drop
/// 只执行一次；失败时返回错误并保留尚未完成的槽位（不输出成功、不提前释放），
/// 由管理器登记隔离归属。
#[cfg(feature = "driver-death")]
pub(crate) fn close_takeover_guards<T: prima_runtime::SyscallTransport>(
    rt: &Runtime<T>,
    guards: &mut [Option<Capability>],
) -> Result<()> {
    if guards.len() < 5 {
        return Err(Error::InvalidResponse);
    }
    for slot in guards.iter_mut().take(5) {
        let cap = slot.ok_or(Error::InvalidResponse)?;
        rt.dev_dma_unregister(cap)?;
        rt.cap_drop(cap)?;
        *slot = None;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::dma_phys_forbidden;

    #[test]
    fn old_instance_dma_phys_pages_are_never_reused_as_new_dma_pages() {
        let old = [0x24d000, 0x24e000, 0x24f000, 0x250000, 0x251000];
        assert!(dma_phys_forbidden(0x251000, &old));
        assert!(!dma_phys_forbidden(0x252000, &old));
        assert!(!dma_phys_forbidden(0, &old));
        assert!(!dma_phys_forbidden(0x251000, &[]));
    }

    #[test]
    fn root_partition_header_requires_512_byte_mbr_and_fits_device_capacity() {
        use super::root_partition_from_mbr_header;
        use prima_runtime::device::block::ROOT_PARTITION_TYPE;
        let full = 32 * 1024 * 1024u64;
        let part = 16 * 1024 * 1024u64;
        let mut header = [0u8; 512];
        header[510] = 0x55;
        header[511] = 0xaa;
        let entry = &mut header[446..462];
        entry[4] = ROOT_PARTITION_TYPE;
        entry[8..12].copy_from_slice(&2048u32.to_le_bytes());
        entry[12..16].copy_from_slice(&((part / 512) as u32).to_le_bytes());
        let base = 2048 * 512;
        assert_eq!(
            root_partition_from_mbr_header(&header, full),
            Some((2048, part))
        );
        // Truncated header, wrong partition type and partition past capacity.
        assert_eq!(root_partition_from_mbr_header(&header[..511], full), None);
        let mut wrong = header;
        wrong[446 + 4] = 0x83;
        assert_eq!(root_partition_from_mbr_header(&wrong, full), None);
        assert_eq!(
            root_partition_from_mbr_header(&header, base + part - 1),
            None
        );
        assert_eq!(
            root_partition_from_mbr_header(&header, base + part),
            Some((2048, part))
        );
    }

    #[cfg(feature = "driver-death")]
    mod takeover_guards {
        use super::super::close_takeover_guards;
        use core::cell::Cell;
        use prima_runtime::{Capability, Runtime, SyscallTransport, TransportError};

        struct GuardTrace {
            calls: Cell<usize>,
            fail_at: Option<usize>,
        }

        impl SyscallTransport for GuardTrace {
            fn invoke(&self, number: u64, args: [u64; 6]) -> Result<u64, TransportError> {
                let index = self.calls.get();
                // 5 segments x (unregister 98, drop 12) in order.
                let segment = index / 2;
                let expected = if index.is_multiple_of(2) { 98 } else { 12 };
                assert_eq!(number, expected, "unexpected op at call {index}");
                assert_eq!(args[0], 0x100000001 + segment as u64);
                self.calls.set(index + 1);
                if self.fail_at == Some(index) {
                    return Err(TransportError::NotUserMode);
                }
                Ok(0)
            }
        }

        #[test]
        fn worker_unregister_or_drop_failure_reports_error_and_retains_remaining_guards() {
            for fail_at in 0..10 {
                let runtime = Runtime::new(GuardTrace {
                    calls: Cell::new(0),
                    fail_at: Some(fail_at),
                });
                let mut guards = [None; 5];
                for (index, slot) in guards.iter_mut().enumerate() {
                    *slot = Capability::from_raw(0x100000001 + index as u64).ok();
                }
                assert!(close_takeover_guards(&runtime, &mut guards).is_err());
                // Slots before the failing step are fully released; the failing
                // slot and every later slot stay held (no premature release).
                let released_slots = fail_at / 2;
                for (index, slot) in guards.iter().enumerate() {
                    assert_eq!(
                        slot.is_none(),
                        index < released_slots,
                        "fail_at={fail_at} slot={index}"
                    );
                }
                assert_eq!(runtime.into_transport().calls.get(), fail_at + 1);
            }
            // Success path: all five unregistered and dropped exactly once.
            let runtime = Runtime::new(GuardTrace {
                calls: Cell::new(0),
                fail_at: None,
            });
            let mut guards = [None; 5];
            for (index, slot) in guards.iter_mut().enumerate() {
                *slot = Capability::from_raw(0x100000001 + index as u64).ok();
            }
            assert!(close_takeover_guards(&runtime, &mut guards).is_ok());
            assert!(guards.iter().all(Option::is_none));
            assert_eq!(runtime.into_transport().calls.get(), 10);
        }
    }
}
