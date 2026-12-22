//! DRV-5: modern virtio-net device (queues 0/1, header + frame, bounded waits).
//!
//! The driver owns all DMA buffers through [`super::DmaDirection`] registrations and
//! never relies on interrupts for completion. Frame contents (Ethernet header and
//! payload) stay in the caller; this module only handles virtqueue transport.
use super::{
    DmaDirection, MAX_TRACKED_DESCRIPTORS, PciBar, PciConfig, PortPciConfig, VirtQueue,
    enumerate_bus,
};
use crate::{Capability, Error, Result, Rights, Runtime, X86_64Transport};

pub const NET_HEADER_LEN: usize = 12;
pub const MAX_FRAME: usize = 1514;
/// Two buffers per 4096-byte page: 12-byte header + frame data.
pub const BUFFER_PAGE_BYTES: usize = 4096;
pub const BUFFER_STRIDE: usize = BUFFER_PAGE_BYTES / 2;
pub const MAX_RX_BUFFERS: usize = 4;
pub const MAX_TX_BUFFERS: usize = 4;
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

/// A transmitted/received Ethernet frame is accepted when it fits one buffer.
pub fn valid_frame_len(len: usize) -> bool {
    (14..=MAX_FRAME).contains(&len)
}

/// Fixed buffer slot base inside the registered DMA pages.
pub fn buffer_offset(slot: usize) -> u64 {
    (slot / 2) as u64 * BUFFER_PAGE_BYTES as u64 + (slot % 2) as u64 * BUFFER_STRIDE as u64
}

pub struct NetDevice {
    window: Option<Capability>,
    mapped: bool,
    pages: [Option<(Capability, u64)>; TOTAL_PAGES],
    rx: Option<VirtQueue>,
    tx: Option<VirtQueue>,
    mmio_base: u64,
    dma_base: u64,
    /// Descriptor head -> RX/TX buffer slot (0xff none).
    rx_head_slot: [u8; MAX_TRACKED_DESCRIPTORS],
    tx_head_slot: [u8; MAX_TRACKED_DESCRIPTORS],
    rx_posted: [bool; MAX_RX_BUFFERS],
    tx_busy: [bool; MAX_TX_BUFFERS],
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
            pages: [None; TOTAL_PAGES],
            rx: None,
            tx: None,
            mmio_base,
            dma_base,
            rx_head_slot: [0xff; MAX_TRACKED_DESCRIPTORS],
            tx_head_slot: [0xff; MAX_TRACKED_DESCRIPTORS],
            rx_posted: [false; MAX_RX_BUFFERS],
            tx_busy: [false; MAX_TX_BUFFERS],
            features_low: 0,
            features_high: VERSION_1_HIGH,
            mac: [0; 6],
            failed: false,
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
        rt.write_user_u8(common + DEVICE_STATUS, 0)?;
        if rt.read_user_u8(common + DEVICE_STATUS)? != 0 {
            return Err(Error::InvalidResponse);
        }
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
            let segment = rt.memseg_create(1, RW)?;
            self.pages[index] = Some((segment, 0));
            let buffer = rt.dev_dma_register(segment, 0, 1, *direction)?;
            self.pages[index] = Some((segment, buffer.phys));
            rt.memseg_map(segment, task, 0, dma_base + index as u64 * 4096, 1, RW)?;
        }
        let phys = |i: usize| self.pages[i].expect("allocated page").1;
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

    fn buffer_phys(&self, slot: usize) -> Option<u64> {
        let (page, local) = if slot < MAX_RX_BUFFERS {
            (6 + slot / 2, slot % 2)
        } else {
            let local = slot - MAX_RX_BUFFERS;
            (8 + local / 2, local % 2)
        };
        self.pages[page].map(|(_, phys)| phys + local as u64 * BUFFER_STRIDE as u64)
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

    /// Send one Ethernet frame. The caller must reap the returned descriptor head
    /// with [`Self::wait_tx`] before the transmit slot may be reused.
    pub fn send_frame(&mut self, rt: &Rt, frame: &[u8]) -> Result<u16> {
        if self.failed || !valid_frame_len(frame.len()) {
            return Err(Error::InvalidInput);
        }
        let slot = (0..MAX_TX_BUFFERS)
            .find(|slot| !self.tx_busy[*slot])
            .ok_or(Error::Again)?;
        let base_va = self.tx_buffer_va(slot);
        let base_phys = self
            .buffer_phys(MAX_RX_BUFFERS + slot)
            .ok_or(Error::InvalidResponse)?;
        let mut header = [0u8; NET_HEADER_LEN];
        // No GSO/checksum offload: the header is all zeros.
        header[0] = 0;
        rt.write_user_bytes(base_va, &header)?;
        rt.write_user_bytes(base_va + NET_HEADER_LEN as u64, frame)?;
        let parts = [
            (base_phys, NET_HEADER_LEN as u32, false),
            (base_phys + NET_HEADER_LEN as u64, frame.len() as u32, false),
        ];
        let queue = self.tx.as_mut().ok_or(Error::InvalidResponse)?;
        let head = match queue.submit_chain_mixed(rt, &parts) {
            Ok(head) => head,
            Err(Error::Again) => return Err(Error::Again),
            Err(error) => {
                self.failed = true;
                return Err(error);
            }
        };
        self.tx_busy[slot] = true;
        self.tx_head_slot[usize::from(head)] = slot as u8;
        if let Err(error) = queue.notify(rt) {
            self.failed = true;
            return Err(error);
        }
        Ok(head)
    }

    /// Wait for one transmit completion with a bounded poll budget.
    pub fn wait_tx(&mut self, rt: &Rt, head: u16, budget: u32) -> Result<()> {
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
                    self.tx_busy[slot] = false;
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
        let head = {
            let queue = self.rx.as_mut().ok_or(Error::InvalidResponse)?;
            queue.poll(rt)?
        };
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
        Ok(Some(frame_len))
    }

    /// Fill the transmit queue with two-descriptor chains without notifying the
    /// device: proves bounded backpressure (`Error::Again`) with no submission loss.
    /// Returns the number of chains accepted before the queue became full.
    pub fn fill_tx_queue(&mut self, rt: &Rt) -> Result<u32> {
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
        let common = self.mmio_base + MMIO_OFFSET;
        rt.write_user_u8(common + DEVICE_STATUS, 0)?;
        if rt.read_user_u8(common + DEVICE_STATUS)? != 0 {
            return Err(Error::InvalidResponse);
        }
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
        self.tx_busy = [false; MAX_TX_BUFFERS];
        self.failed = false;
        self.post_rx(rt)?;
        Ok(())
    }
}

impl Drop for NetDevice {
    fn drop(&mut self) {
        let rt = Runtime::x86_64();
        if self.mapped
            && (rt.write_user_u8(self.mmio_base + DEVICE_STATUS, 0).is_err()
                || rt.read_user_u8(self.mmio_base + DEVICE_STATUS) != Ok(0))
        {
            // Quiescence unconfirmed: retain DMA and mappings.
            return;
        }
        if let Ok(task) = rt.self_capability() {
            for (index, page) in self.pages.iter_mut().enumerate() {
                if let Some((cap, _)) = page.take() {
                    let _ = rt.memseg_unmap(task, self.dma_base + index as u64 * 4096, 1);
                    let _ = rt.dev_dma_unregister(cap);
                    let _ = rt.memseg_destroy(cap);
                    let _ = rt.cap_drop(cap);
                }
            }
        }
        if let Some(window) = self.window.take() {
            if self.mapped {
                let _ = rt.dev_mmio_unmap(window, self.mmio_base);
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
    fn frame_length_and_slot_offsets_are_bounded() {
        assert!(!valid_frame_len(0));
        assert!(!valid_frame_len(13));
        assert!(valid_frame_len(14));
        assert!(valid_frame_len(60));
        assert!(valid_frame_len(MAX_FRAME));
        assert!(!valid_frame_len(MAX_FRAME + 1));
        assert_eq!(buffer_offset(0), 0);
        assert_eq!(buffer_offset(1), 2048);
        assert_eq!(buffer_offset(2), 4096);
        assert_eq!(buffer_offset(3), 6144);
        const { assert!(BUFFER_STRIDE >= NET_HEADER_LEN + MAX_FRAME) };
    }
}
