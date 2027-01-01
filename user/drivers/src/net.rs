//! DRV-5: modern virtio-net device (queues 0/1, header + frame, bounded waits).
//!
//! The driver owns all DMA buffers through [`prima_runtime::device::DmaDirection`] registrations and
//! never relies on interrupts for completion. Frame contents (Ethernet header and
//! payload) stay in the caller; this module only handles virtqueue transport.
use prima_runtime::device::{
    DmaDirection, IoQuotaLimits, MAX_TRACKED_DESCRIPTORS, NetworkCharge, NetworkQuota,
    NetworkQuotaUsage, PciBar, PciConfig, PortPciConfig, VirtQueue, enumerate_bus,
};
use prima_runtime::{Capability, Error, Result, Rights, Runtime, X86_64Transport};

use prima_runtime::device::net::*;

const TOTAL_PAGES: usize = 10;
const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
const MMIO_OFFSET: u64 = 0x0;
const DEVICE_OFFSET: u64 = 0x2000;
const NOTIFY_OFFSET: u64 = 0x3000;
/// QEMU 8.2 modern virtio-pci notify multiplier (DRV-0 frozen platform).
const NOTIFY_MULTIPLIER: u32 = 4;
const DEVICE_FEATURE_SELECT: u64 = 0x00;
const DEVICE_FEATURE: u64 = 0x04;
const DRIVER_FEATURE_SELECT: u64 = 0x08;
const DRIVER_FEATURE: u64 = 0x0c;
const DEVICE_STATUS: u64 = 0x14;
const CONFIG_PHYS: u64 = 0x2000;
const MAC_FEATURE: u32 = 1 << 5;
const STATUS_FEATURE: u32 = 1 << 16;
const VERSION_1_HIGH: u32 = 1;
const ACCESS_PLATFORM_HIGH: u32 = 1 << 1;
const MIN_WINDOW: u64 = 0x4000;
type Rt = Runtime<X86_64Transport>;

/// Local completion identity. The queue page capability distinguishes reopen;
/// a sequence distinguishes reuse of a descriptor within and across resets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TxTicket {
    queue: Capability,
    sequence: u64,
    pub head: u16,
}

pub struct NetDevice {
    sequence: u64,
    pending: [Option<TxTicket>; MAX_TX_BUFFERS],
    window: Option<Capability>,
    mapped: bool,
    pages: [Option<crate::dma::Page>; TOTAL_PAGES],
    rx: Option<VirtQueue>,
    tx: Option<VirtQueue>,
    mmio_base: u64,
    dma_base: u64,
    /// Descriptor head -> RX/TX buffer slot (0xff none).
    rx_head_slot: [u8; MAX_TRACKED_DESCRIPTORS],
    tx_head_slot: [u8; MAX_TRACKED_DESCRIPTORS],
    rx_posted: [bool; MAX_RX_BUFFERS],
    /// DG-3-4：默认禁用的按域网络配额；在发送提交前预留、完成时结算。
    quota: NetworkQuota,
    quota_domain: u64,
    /// 与 TX 缓冲槽对齐的在途预留；仅在完成或拆除路径各释放一次。
    tx_charge: [Option<NetworkCharge>; MAX_TX_BUFFERS],

    features_low: u32,
    features_high: u32,
    mac: [u8; 6],
    failed: bool,
    /// Diagnostic code of the last transfer failure (0 none).
    pub last_error: u8,
}

impl NetDevice {
    /// Discover the modern virtio-net at DRV-0 slot 05.0, map its window and bring
    /// up receive/transmit queues 0/1 using fixed DMA pages.
    pub fn open(rt: &Rt, mmio_base: u64, dma_base: u64) -> Result<Self> {
        let mut device = Self {
            window: None,
            mapped: false,
            pages: [const { None }; TOTAL_PAGES],
            rx: None,
            tx: None,
            mmio_base,
            dma_base,
            rx_head_slot: [0xff; MAX_TRACKED_DESCRIPTORS],
            tx_head_slot: [0xff; MAX_TRACKED_DESCRIPTORS],
            rx_posted: [false; MAX_RX_BUFFERS],
            quota: NetworkQuota::disabled(),
            quota_domain: 0,
            tx_charge: [const { None }; MAX_TX_BUFFERS],
            features_low: 0,
            features_high: VERSION_1_HIGH,
            mac: [0; 6],
            failed: false,
            sequence: 0,
            pending: [None; MAX_TX_BUFFERS],
            last_error: 0,
        };
        let config = rt.dev_ioport_create(0xcf8, 8)?;
        let result = device.initialize(rt, config);
        let _ = rt.dev_destroy(config);
        let _ = rt.cap_drop(config);
        result?;
        Ok(device)
    }

    fn initialize(&mut self, rt: &Rt, config: Capability) -> Result<()> {
        let mmio_base = self.mmio_base;
        let dma_base = self.dma_base;
        let mut target = None;
        enumerate_bus(
            0,
            |address| PortPciConfig::new(rt, config, address),
            |found| {
                if found.address.device == 5
                    && found.function.vendor_id == 0x1af4
                    && found.function.device_id == 0x1041
                {
                    for bar in found.function.bars.iter().flatten() {
                        if let PciBar::Memory { base, size, .. } = *bar
                            && size >= MIN_WINDOW
                        {
                            target = Some((found.address, base, size));
                            break;
                        }
                    }
                }
                Ok(())
            },
        )
        .map_err(|_| Error::InvalidResponse)?;
        let (address, base, size) = target.ok_or(Error::InvalidResponse)?;
        let mut cfg = PortPciConfig::new(rt, config, address);
        let command = cfg.read_u32(4).ok_or(Error::InvalidResponse)?;
        cfg.write_u32(4, (command & 0xffff) | 6)
            .ok_or(Error::InvalidResponse)?;
        let window = rt.dev_mmio_create(base, size)?;
        self.window = Some(window);
        rt.dev_mmio_map(window, 0, mmio_base, size, true)?;
        self.mapped = true;
        let common = mmio_base + MMIO_OFFSET;
        let device_cfg = mmio_base + DEVICE_OFFSET;
        let notify = mmio_base + NOTIFY_OFFSET;

        // Reset -> ACKNOWLEDGE | DRIVER.
        crate::dma::stop(rt, common + DEVICE_STATUS)?;
        rt.write_user_u8(common + DEVICE_STATUS, 3)?;
        rt.write_user_u32(common + DEVICE_FEATURE_SELECT, 0)?;
        let low = rt.read_user_u32(common + DEVICE_FEATURE)?;
        rt.write_user_u32(common + DEVICE_FEATURE_SELECT, 1)?;
        let high = rt.read_user_u32(common + DEVICE_FEATURE)?;
        if low & MAC_FEATURE == 0 || high & VERSION_1_HIGH == 0 {
            return Err(Error::InvalidResponse);
        }
        let mut driver_low = MAC_FEATURE;
        if low & STATUS_FEATURE != 0 {
            driver_low |= STATUS_FEATURE;
        }
        self.features_low = driver_low;
        self.features_high = VERSION_1_HIGH | (high & ACCESS_PLATFORM_HIGH);
        rt.write_user_u32(common + DRIVER_FEATURE_SELECT, 0)?;
        rt.write_user_u32(common + DRIVER_FEATURE, driver_low)?;
        rt.write_user_u32(common + DRIVER_FEATURE_SELECT, 1)?;
        rt.write_user_u32(common + DRIVER_FEATURE, self.features_high)?;
        rt.write_user_u8(common + DEVICE_STATUS, 0x0b)?;
        if rt.read_user_u8(common + DEVICE_STATUS)? & 8 == 0 {
            return Err(Error::InvalidResponse);
        }
        for (index, byte) in self.mac.iter_mut().enumerate() {
            *byte = rt.read_user_u8(device_cfg + index as u64)?;
        }

        let task = rt.self_capability()?;
        let directions = [
            DmaDirection::ToDevice,
            DmaDirection::ToDevice,
            DmaDirection::FromDevice,
            DmaDirection::ToDevice,
            DmaDirection::ToDevice,
            DmaDirection::FromDevice,
            DmaDirection::Both,
            DmaDirection::Both,
            DmaDirection::ToDevice,
            DmaDirection::ToDevice,
        ];
        for (index, direction) in directions.iter().enumerate() {
            crate::dma::Page::allocate(
                &mut self.pages[index],
                rt,
                task,
                dma_base + index as u64 * 4096,
                RW,
                *direction,
            )?;
        }
        let phys = |i: usize| self.pages[i].as_ref().expect("allocated page").phys;
        self.rx = Some(VirtQueue::new_indexed(
            rt,
            common,
            notify,
            NOTIFY_MULTIPLIER,
            0,
            dma_base,
            phys(0),
            dma_base + 4096,
            phys(1),
            dma_base + 2 * 4096,
            phys(2),
        )?);
        self.tx = Some(VirtQueue::new_indexed(
            rt,
            common,
            notify,
            NOTIFY_MULTIPLIER,
            1,
            dma_base + 3 * 4096,
            phys(3),
            dma_base + 4 * 4096,
            phys(4),
            dma_base + 5 * 4096,
            phys(5),
        )?);
        rt.write_user_u8(common + DEVICE_STATUS, 0x0f)?;
        self.post_rx(rt)?;
        Ok(())
    }

    pub fn queue_size(&self) -> Result<u16> {
        Ok(self.rx.as_ref().ok_or(Error::InvalidResponse)?.size())
    }

    pub fn mac(&self) -> [u8; 6] {
        self.mac
    }

    /// Current device-config link status bit (VIRTIO_NET_S_LINK_UP = 1).
    pub fn link_up(&self, rt: &Rt) -> bool {
        rt.read_user_u16(self.mmio_base + CONFIG_PHYS + 6)
            .is_ok_and(|status| status & 1 != 0)
    }

    pub fn features_low(&self) -> u32 {
        self.features_low
    }

    /// DG-3-4：启用按域网络配额（线字节 = 12 字节 virtio 头 + 以太网帧长，
    /// 应用字节 = 帧长只记录不占配额，报文 = 1）。默认不启用，保持既有行为。
    pub fn enable_network_quota(&mut self, limits: IoQuotaLimits, domain: u64) {
        self.quota_domain = domain;
        self.quota.enable(limits);
    }

    /// 配额是否启用。
    pub fn network_quota_enabled(&self) -> bool {
        self.quota.is_enabled()
    }

    /// 当前归属域的配额用量。
    pub fn network_quota_usage(&self) -> Option<NetworkQuotaUsage> {
        self.quota.usage(self.quota_domain)
    }

    /// 全局在途 `(线字节, 报文数)`。
    pub fn network_quota_global_in_flight(&self) -> (u64, u64) {
        self.quota.global_in_flight()
    }

    /// 全局已结算 `(线字节, 报文数)`。
    pub fn network_quota_global_settled(&self) -> (u64, u64) {
        self.quota.global_settled()
    }

    /// 全局已结算应用有效字节。
    pub fn network_quota_global_settled_payload(&self) -> u64 {
        self.quota.global_settled_payload()
    }

    /// 全局已释放（失败/超时/复位/关闭）`(线字节, 报文数)`。
    pub fn network_quota_global_released(&self) -> (u64, u64) {
        self.quota.global_released()
    }

    /// 配额账本对账检查。
    pub fn network_quota_consistent(&self) -> bool {
        self.quota.is_consistent()
    }

    fn buffer_phys(&self, slot: usize) -> Option<u64> {
        let (page, local) = if slot < MAX_RX_BUFFERS {
            (6 + slot / 2, slot % 2)
        } else {
            let local = slot - MAX_RX_BUFFERS;
            (8 + local / 2, local % 2)
        };
        self.pages[page]
            .as_ref()
            .map(|page| page.phys + local as u64 * BUFFER_STRIDE as u64)
    }

    fn rx_buffer_va(&self, slot: usize) -> u64 {
        self.dma_base + 6 * 4096 + slot as u64 * BUFFER_STRIDE as u64
    }

    fn tx_buffer_va(&self, slot: usize) -> u64 {
        self.dma_base + 8 * 4096 + slot as u64 * BUFFER_STRIDE as u64
    }

    fn post_rx(&mut self, rt: &Rt) -> Result<()> {
        for slot in 0..MAX_RX_BUFFERS {
            if self.rx_posted[slot] {
                continue;
            }
            let phys = self.buffer_phys(slot).ok_or(Error::InvalidResponse)?;
            let queue = self.rx.as_mut().ok_or(Error::InvalidResponse)?;
            let head = queue.submit(rt, phys, BUFFER_STRIDE as u32)?;
            self.rx_head_slot[usize::from(head)] = slot as u8;
            self.rx_posted[slot] = true;
        }
        // virtio-net rx buffers are announced to the device by a queue notify.
        if let Some(queue) = self.rx.as_ref() {
            queue.notify(rt)?;
        }
        Ok(())
    }

    /// Send one Ethernet frame. The caller must reap the returned ticket
    /// with [`Self::wait_tx`] before the transmit slot may be reused.
    pub fn send_frame(&mut self, rt: &Rt, frame: &[u8]) -> Result<TxTicket> {
        if self.failed || !valid_frame_len(frame.len()) {
            return Err(Error::InvalidInput);
        }
        let sequence = self.sequence.checked_add(1).ok_or(Error::InvalidResponse)?;
        let queue_cap = self.pages[3].as_ref().ok_or(Error::InvalidResponse)?.cap;
        let slot = (0..MAX_TX_BUFFERS)
            .find(|slot| self.pending[*slot].is_none())
            .ok_or(Error::Again)?;
        let base_va = self.tx_buffer_va(slot);
        let base_phys = self
            .buffer_phys(MAX_RX_BUFFERS + slot)
            .ok_or(Error::InvalidResponse)?;
        // DG-3-4：在写入 DMA/提交通知前原子预留。设备缓冲/队列耗尽先返回 `Again`，
        // 配额耗尽返回 `ResourceExhausted`（ENOSPC），两者不混淆且都不产生部分扣费。
        let charge = self
            .quota
            .reserve_with_payload(
                self.quota_domain,
                (NET_HEADER_LEN + frame.len()) as u64,
                frame.len() as u64,
                1,
            )
            .map_err(|_| Error::ResourceExhausted)?;
        let mut header = [0u8; NET_HEADER_LEN];
        // No GSO/checksum offload: the header is all zeros.
        header[0] = 0;
        let prepared = rt
            .write_user_bytes(base_va, &header)
            .and_then(|()| rt.write_user_bytes(base_va + NET_HEADER_LEN as u64, frame));
        if let Err(error) = prepared {
            self.quota.release(charge);
            return Err(error);
        }
        let parts = [
            (base_phys, NET_HEADER_LEN as u32, false),
            (base_phys + NET_HEADER_LEN as u64, frame.len() as u32, false),
        ];
        let queue = self.tx.as_mut().ok_or(Error::InvalidResponse)?;
        let head = match queue.submit_chain_mixed(rt, &parts) {
            Ok(head) => head,
            Err(Error::Again) => {
                self.quota.release(charge);
                return Err(Error::Again);
            }
            Err(error) => {
                self.quota.release(charge);
                self.failed = true;
                return Err(error);
            }
        };

        self.tx_head_slot[usize::from(head)] = slot as u8;
        if let Err(error) = queue.notify(rt) {
            self.quota.release(charge);
            self.failed = true;
            return Err(error);
        }
        self.tx_charge[slot] = Some(charge);
        self.sequence = sequence;
        let ticket = TxTicket {
            queue: queue_cap,
            sequence,
            head,
        };
        self.pending[slot] = Some(ticket);
        Ok(ticket)
    }

    /// Wait for one transmit completion with a bounded poll budget.
    pub fn wait_tx(&mut self, rt: &Rt, ticket: TxTicket, budget: u32) -> Result<()> {
        // Reject stale waiters before touching the used ring.
        if self.failed || !self.pending.contains(&Some(ticket)) {
            return Err(Error::InvalidInput);
        }
        let head = ticket.head;
        for tick in 0..budget {
            if tick % 256 == 0 {
                let _ = rt.yield_task();
            }
            let queue = self.tx.as_mut().ok_or(Error::InvalidResponse)?;
            match queue.poll(rt) {
                Ok(Some(done)) => {
                    if done.id != head || done.len != 0 {
                        self.last_error = 10 + (done.id != head) as u8 + 2 * (done.len != 0) as u8;
                        self.failed = true;
                        return Err(Error::InvalidResponse);
                    }
                    let slot = usize::from(self.tx_head_slot[usize::from(head)]);
                    if slot >= MAX_TX_BUFFERS {
                        self.failed = true;
                        return Err(Error::InvalidResponse);
                    }
                    self.tx_head_slot[usize::from(head)] = 0xff;
                    self.pending[slot] = None;
                    // DG-3-4：设备确认完成后才结算（实际线字节/报文/应用字节）。
                    // 超时或错误分支保持预留，由 reset/close 拆除路径统一释放，
                    // 不静默退费；陈旧票据不存在于 pending，不重复结算。
                    let mut charge = self.tx_charge[slot].take();
                    settle_charge(&mut self.quota, &mut charge);
                    return Ok(());
                }
                Ok(None) => core::hint::spin_loop(),
                Err(error) => {
                    self.last_error = 20;
                    self.failed = true;
                    return Err(error);
                }
            }
        }
        self.last_error = 30;
        self.failed = true;
        Err(Error::Again)
    }

    /// Poll one receive completion; returns `Ok(None)` when no completion is ready.
    pub fn receive_frame(&mut self, rt: &Rt, out: &mut [u8]) -> Result<Option<usize>> {
        if self.failed {
            return Err(Error::InvalidInput);
        }
        let result = self.receive_inner(rt, out);
        // 配额拒绝只丢弃该入站帧（缓冲已重新投递），不锁存设备失败状态。
        if result.is_err() && !matches!(result, Err(Error::ResourceExhausted)) {
            self.failed = true;
        }
        result
    }

    fn receive_inner(&mut self, rt: &Rt, out: &mut [u8]) -> Result<Option<usize>> {
        let head = self.rx.as_mut().ok_or(Error::InvalidResponse)?.poll(rt)?;
        let Some(done) = head else {
            return Ok(None);
        };
        let slot = usize::from(self.rx_head_slot[usize::from(done.id)]);
        if slot >= MAX_RX_BUFFERS || done.len < NET_HEADER_LEN as u32 {
            self.failed = true;
            return Err(Error::InvalidResponse);
        }
        let frame_len = done.len as usize - NET_HEADER_LEN;
        if !valid_frame_len(frame_len) || frame_len > out.len() {
            self.failed = true;
            return Err(Error::InvalidResponse);
        }
        let va = self.rx_buffer_va(slot) + NET_HEADER_LEN as u64;
        rt.read_user_bytes(va, &mut out[..frame_len])?;
        self.rx_head_slot[usize::from(done.id)] = 0xff;
        self.rx_posted[slot] = false;
        self.post_rx(rt)?;
        // DG-3-4：入站帧在完成点按同一单位计费（只有此时帧长已知；设备预投递
        // 缓冲本身不占配额）。额度不足时丢弃该帧并返回 ResourceExhausted。
        if self.quota.is_enabled() {
            let charge = self
                .quota
                .reserve_with_payload(
                    self.quota_domain,
                    (NET_HEADER_LEN + frame_len) as u64,
                    frame_len as u64,
                    1,
                )
                .map_err(|_| Error::ResourceExhausted)?;
            self.quota.complete(charge);
        }
        Ok(Some(frame_len))
    }

    /// Fill the transmit queue with two-descriptor chains without notifying the
    /// device: proves bounded backpressure (`Error::Again`) with no submission loss.
    /// Returns the number of chains accepted before the queue became full.
    pub fn fill_tx_queue(&mut self, rt: &Rt) -> Result<u32> {
        if self.failed || self.pending.iter().any(Option::is_some) {
            return Err(Error::InvalidInput);
        }
        self.failed = true; // Diagnostic chains may only be discarded by reset.
        let phys = self
            .buffer_phys(MAX_RX_BUFFERS)
            .ok_or(Error::InvalidResponse)?;
        let parts = [
            (phys, NET_HEADER_LEN as u32, false),
            (phys + NET_HEADER_LEN as u64, 60, false),
        ];
        let mut accepted = 0u32;
        loop {
            let queue = self.tx.as_mut().ok_or(Error::InvalidResponse)?;
            match queue.submit_chain_mixed(rt, &parts) {
                Ok(_) => accepted += 1,
                Err(Error::Again) => break,
                Err(error) => {
                    self.failed = true;
                    return Err(error);
                }
            }
        }
        if accepted == 0 {
            self.failed = true;
            return Err(Error::InvalidResponse);
        }
        Ok(accepted)
    }

    /// Reset device and queues, renegotiate features, reprogram queues and re-post
    /// receive buffers. In-flight descriptors from the old generation are dropped.
    pub fn reset(&mut self, rt: &Rt) -> Result<()> {
        self.failed = true;
        let common = self.mmio_base + MMIO_OFFSET;
        crate::dma::stop(rt, common + DEVICE_STATUS)?;
        rt.write_user_u8(common + DEVICE_STATUS, 3)?;
        rt.write_user_u32(common + DRIVER_FEATURE_SELECT, 0)?;
        rt.write_user_u32(common + DRIVER_FEATURE, self.features_low)?;
        rt.write_user_u32(common + DRIVER_FEATURE_SELECT, 1)?;
        rt.write_user_u32(common + DRIVER_FEATURE, self.features_high)?;
        rt.write_user_u8(common + DEVICE_STATUS, 0x0b)?;
        if rt.read_user_u8(common + DEVICE_STATUS)? & 8 == 0 {
            return Err(Error::InvalidResponse);
        }
        let rx = self.rx.as_mut().ok_or(Error::InvalidResponse)?;
        rx.reset(rt)?;
        rx.reprogram(rt)?;
        let tx = self.tx.as_mut().ok_or(Error::InvalidResponse)?;
        tx.reset(rt)?;
        tx.reprogram(rt)?;
        rt.write_user_u8(common + DEVICE_STATUS, 0x0f)?;
        self.rx_head_slot = [0xff; MAX_TRACKED_DESCRIPTORS];
        self.tx_head_slot = [0xff; MAX_TRACKED_DESCRIPTORS];
        self.rx_posted = [false; MAX_RX_BUFFERS];
        self.pending = [None; MAX_TX_BUFFERS];
        self.post_rx(rt)?;
        // 复位已确认旧代次描述符作废：在途 TX 预留按释放（非结算）各退一次。
        refund_charges(&mut self.quota, &mut self.tx_charge);
        self.failed = false;
        Ok(())
    }
}

impl NetDevice {
    /// Replace a failed instance in place only after reset and DMA teardown.
    /// Outstanding frames have unknown delivery status and must never be
    /// retransmitted here. Reopening in place avoids returning a second
    /// ~4.5 KiB `Self` through the 4-page BETA service stack; quota limits and
    /// cumulative counters are preserved (in-flight TX charges were refunded
    /// by the successful teardown).
    pub fn recover(&mut self, rt: &Rt) -> Result<()> {
        if !self.failed {
            return Err(Error::InvalidInput);
        }
        let mac = self.mac;
        self.release(rt)?;
        // Return to the same uninitialised state as `open`, keeping the fixed
        // DMA/MMIO bases and the quota configuration/counters.
        self.mapped = false;
        self.pages = [const { None }; TOTAL_PAGES];
        self.rx = None;
        self.tx = None;
        self.rx_head_slot = [0xff; MAX_TRACKED_DESCRIPTORS];
        self.tx_head_slot = [0xff; MAX_TRACKED_DESCRIPTORS];
        self.rx_posted = [false; MAX_RX_BUFFERS];
        self.pending = [None; MAX_TX_BUFFERS];
        self.tx_charge = [const { None }; MAX_TX_BUFFERS];
        self.features_low = 0;
        self.features_high = VERSION_1_HIGH;
        self.mac = [0; 6];
        self.failed = false;
        self.sequence = 0;
        self.last_error = 0;
        let config = rt.dev_ioport_create(0xcf8, 8)?;
        let result = self.initialize(rt, config);
        let _ = rt.dev_destroy(config);
        let _ = rt.cap_drop(config);
        result?;
        if self.mac != mac {
            return Err(Error::InvalidResponse);
        }
        Ok(())
    }

    /// Consume the device and report whether reset and DMA reclamation succeeded.
    pub fn close(mut self, rt: &Rt) -> Result<()> {
        self.release(rt)
    }

    fn release(&mut self, rt: &Rt) -> Result<()> {
        let had_window = self.window.is_some();
        let result = crate::dma::release(
            rt,
            &mut self.window,
            self.mapped,
            self.mmio_base,
            &mut self.pages,
        );
        // 仅在拆除确认成功时释放未完成 TX 预留；未确认停止时保留隔离/待结算。
        if result.is_ok() && had_window {
            refund_charges(&mut self.quota, &mut self.tx_charge);
        }
        result
    }
}

/// 拆除/复位路径释放全部未完成 TX 预留（每个槽一次）。重复调用为空操作，
/// 因此 close 后的 Drop 或失败重试不会二次退费。
fn refund_charges(quota: &mut NetworkQuota, charges: &mut [Option<NetworkCharge>; MAX_TX_BUFFERS]) {
    for slot in charges.iter_mut() {
        if let Some(charge) = slot.take() {
            quota.release(charge);
        }
    }
}

/// 单个 TX 槽完成时结算一次；槽已空则空操作（陈旧票据不重复结算）。
fn settle_charge(quota: &mut NetworkQuota, charge: &mut Option<NetworkCharge>) {
    if let Some(charge) = charge.take() {
        quota.complete(charge);
    }
}

impl Drop for NetDevice {
    fn drop(&mut self) {
        let _ = self.release(&Runtime::x86_64());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prima_runtime::device::{IoDimension, IoQuotaError};

    fn limits(
        per_wire: u64,
        per_packets: u64,
        global_wire: u64,
        global_packets: u64,
    ) -> IoQuotaLimits {
        IoQuotaLimits::new(
            [0, 0, per_wire, per_packets],
            [0, 0, global_wire, global_packets],
        )
    }

    #[test]
    fn tx_charge_is_settled_once_and_refunded_once_across_reset_and_close() {
        let mut quota = NetworkQuota::with_limits(limits(1000, 8, 4000, 32));
        let mut charges: [Option<NetworkCharge>; MAX_TX_BUFFERS] = [const { None }; MAX_TX_BUFFERS];
        // 两个槽提交预留：一个正常完成结算，一个超时未收割留待拆除释放。
        charges[0] = Some(quota.reserve_with_payload(7, 76, 64, 1).expect("first"));
        charges[1] = Some(quota.reserve_with_payload(7, 76, 64, 1).expect("second"));
        assert_eq!(quota.global_in_flight(), (152, 2));
        settle_charge(&mut quota, &mut charges[0]);
        // 同一槽再次结算（陈旧票据/重复调用）为空操作，不重复结算。
        settle_charge(&mut quota, &mut charges[0]);
        assert_eq!(quota.global_settled(), (76, 1));
        assert_eq!(quota.global_settled_payload(), 64);
        assert_eq!(quota.global_in_flight(), (76, 1));
        // 复位/关闭拆除路径释放剩余在途；重复调用不二次退费。
        refund_charges(&mut quota, &mut charges);
        refund_charges(&mut quota, &mut charges);
        assert_eq!(quota.global_in_flight(), (0, 0));
        assert_eq!(quota.global_released(), (76, 1));
        assert_eq!(quota.global_settled(), (76, 1));
        assert!(quota.is_consistent());
        let usage = quota.usage(7).expect("usage");
        assert_eq!(usage.settled_wire_bytes, 76);
        assert_eq!(usage.settled_payload_bytes, 64);
        assert_eq!(usage.released_wire_bytes, 76);
        assert_eq!(usage.released_packets, 1);
    }

    #[test]
    fn quota_rejection_before_reservation_leaves_state_and_slots_untouched() {
        // 配额耗尽：预留失败导致零扣费；设备槽/队列耗尽由 send_frame 的 Again 表达。
        let mut quota = NetworkQuota::with_limits(limits(75, 8, 4000, 32));
        let mut charges: [Option<NetworkCharge>; MAX_TX_BUFFERS] = [const { None }; MAX_TX_BUFFERS];
        assert_eq!(
            quota.reserve_with_payload(7, 76, 64, 1),
            Err(IoQuotaError::DomainExhausted {
                domain: 7,
                dimension: IoDimension::NetWireBytes,
            })
        );
        assert_eq!(quota.global_in_flight(), (0, 0));
        assert_eq!(quota.usage(7), None);
        refund_charges(&mut quota, &mut charges);
        assert_eq!(quota.global_released(), (0, 0));
        assert!(quota.is_consistent());
    }
}
