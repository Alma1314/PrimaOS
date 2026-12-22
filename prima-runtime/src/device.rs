//! SPEC-113 / COSIR §15：设备对象（本片仅 `IOPortRange` 种）与**受控 I/O 端口**路径。
//!
//! `dev_ioport_create(base_port, port_count)` 铸出一个覆盖 `[base_port, base_port + port_count)`
//! 的设备 Capability；持有者只能在**该区间内**读/写端口——内核在授权时校验端口落在区间内，
//! 超出即拒绝（受控 I/O 路径的核心约束）。

use crate::{Capability, Result, SyscallTransport, syscall, transport::Runtime};

mod pci;
pub use pci::{
    BAR_COUNT, CONFIG_ADDRESS_PORT, CONFIG_ADDRESS_PORTS, CONFIG_BYTES, MAX_DEVICES, PciAddress,
    PciBar, PciConfig, PciDevice, PciError, PciFunction, PciResourceRegistry, PortPciConfig,
    enumerate_bus,
};

pub mod block;
pub mod net;
mod virtqueue;
pub use virtqueue::{Completion, MAX_TRACKED_DESCRIPTORS, VirtQueue};

mod quota;
pub use quota::{
    BlockIoOutcome, IoActual, IoCharges, IoDimension, IoLease, IoQuotaError, IoQuotaLedger,
    IoQuotaLimits, IoRequest, IoStats, KERNEL_DOMAIN, MAX_IO_DOMAINS, MAX_IO_LEASES,
    MAX_SERVICE_QUOTA_DOMAINS, MAX_SPACE_DOMAINS, MAX_SPACE_RESERVATIONS, NetworkCharge,
    NetworkQuota, NetworkQuotaUsage, SpaceCharge, SpaceQuota, SpaceQuotaError, SpaceQuotaLimits,
    SpaceUsage,
};

/// DG-7-2d：IRQ 线观测值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrqStatus {
    pub delivered: u64,
    pub dropped: u64,
    pub stormed: bool,
}

/// DG-7-2：DMA 缓冲方向，登记后固定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaDirection {
    /// 设备读取内存。
    ToDevice,
    /// 设备写入内存。
    FromDevice,
    /// 双向（显式选择）。
    Both,
}

impl DmaDirection {
    const fn raw(self) -> u64 {
        match self {
            Self::ToDevice => 0,
            Self::FromDevice => 1,
            Self::Both => 2,
        }
    }
}

/// DG-7-2：DMA 登记回执。无 IOMMU 平台 `phys` 是设备可见的 guest physical 地址。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBuffer {
    pub phys: u64,
    pub pages: u64,
    pub epoch: u64,
}

impl<T: SyscallTransport> Runtime<T> {
    /// Notify a Task using a held TaskDestroy authority (or a permitted Process
    /// relationship). Slots and payloads are interpreted by the target runtime.
    pub fn notify_task(&self, target: crate::TaskId, slot: u32, value: u64) -> Result<()> {
        self.call_unit(
            syscall::UPCALL_CONTROL,
            [3, u64::from(target.as_raw()), u64::from(slot), 1, value, 0],
        )
    }
    /// §15.7: create an IRQ device and a separately delegable subscription token.
    pub fn dev_irq_create(&self, line: u8) -> Result<(Capability, Capability)> {
        let mut words = [0u64; 2];
        self.call_unit(
            syscall::DEV_IRQ_CREATE,
            [line as u64, words.as_mut_ptr() as u64, 0, 0, 0, 0],
        )?;
        Ok((
            Capability::from_raw(words[0])?,
            Capability::from_raw(words[1])?,
        ))
    }
    pub fn dev_irq_subscribe(&self, source: Capability) -> Result<u32> {
        self.call(syscall::EXC_SUBSCRIBE, [source.as_raw(), 7, 0, 0, 0, 0])
            .map(|id| id as u32)
    }
    pub fn dev_irq_mask(&self, device: Capability) -> Result<()> {
        self.call_unit(syscall::DEV_IRQ_MASK, [device.as_raw(), 1, 0, 0, 0, 0])
    }
    pub fn dev_irq_unmask(&self, device: Capability) -> Result<()> {
        self.call_unit(syscall::DEV_IRQ_MASK, [device.as_raw(), 0, 0, 0, 0, 0])
    }

    /// DG-7-2d：读取该 IRQ 线的投递、超预算丢弃与 storm 状态。
    ///
    /// 超预算后内核保持屏蔽并停止唤醒；所有者调用 [`Self::dev_irq_unmask`] 即重开
    /// 预算窗口并清除 storm。
    pub fn dev_irq_status(&self, device: Capability) -> Result<IrqStatus> {
        let mut out = [0u64; 3];
        self.call_unit(
            syscall::DEV_IRQ_STATUS,
            [device.as_raw(), out.as_mut_ptr() as u64, 0, 0, 0, 0],
        )?;
        Ok(IrqStatus {
            delivered: out[0],
            dropped: out[1],
            stormed: out[2] != 0,
        })
    }

    /// §15.5：铸造一个覆盖 `[base_port, base_port + port_count)` 的 `IOPortRange` 设备 Capability。
    pub fn dev_ioport_create(&self, base_port: u16, port_count: u16) -> Result<Capability> {
        let raw = self.call(
            syscall::DEV_IOPORT_CREATE,
            [base_port as u64, port_count as u64, 0, 0, 0, 0],
        )?;
        Capability::from_raw(raw)
    }

    /// DG-7-1c：铸造一个覆盖 `[base_phys, base_phys + len)` 的 `MmioRegion` 设备 Capability。
    ///
    /// `base_phys`/`len` 须 4 KiB 对齐且非零；映射由 [`Self::dev_mmio_map`] 建立。
    pub fn dev_mmio_create(&self, base_phys: u64, len: u64) -> Result<Capability> {
        let raw = self.call(syscall::DEV_MMIO_CREATE, [base_phys, len, 0, 0, 0, 0])?;
        Capability::from_raw(raw)
    }

    /// DG-7-1c：把窗口的 `[offset, offset+len)` 映射到调用者自己的 `va`（页对齐）。
    pub fn dev_mmio_map(
        &self,
        cap: Capability,
        offset: u64,
        va: u64,
        len: u64,
        write: bool,
    ) -> Result<()> {
        self.call_unit(
            syscall::DEV_MMIO_MAP,
            [cap.as_raw(), offset, va, len, u64::from(write), 0],
        )
    }

    /// DG-7-1c：解除调用者在 `va` 的 MMIO 映射（无记录为幂等成功）。
    pub fn dev_mmio_unmap(&self, cap: Capability, va: u64) -> Result<()> {
        self.call_unit(syscall::DEV_MMIO_UNMAP, [cap.as_raw(), va, 0, 0, 0, 0])
    }

    /// 7-F / DRV-1：把 PCI 设备 BDF 绑定到调用任务的 IOMMU 域，返回域编号。
    ///
    /// 仅 boot 服务映像执行体可绑定；无 IOMMU 平台返回错误，不改变旧的无隔离语义。
    pub fn dev_iommu_bind(&self, bdf: u16) -> Result<u16> {
        let raw = self.call(syscall::DEV_IOMMU_BIND, [u64::from(bdf), 0, 0, 0, 0, 0])?;
        u16::try_from(raw).map_err(|_| crate::Error::InvalidResponse)
    }

    /// DG-7-2：把 Segment 的 `[offset_pages, offset_pages + pages)` 登记为 DMA 缓冲。
    ///
    /// 区段必须物理连续；返回设备可见的 guest physical 基址与登记代次。
    /// 同一 Segment 每个属主只能登记一次，释放前不得销毁 Segment。
    pub fn dev_dma_register(
        &self,
        segment: Capability,
        offset_pages: u64,
        pages: u64,
        direction: DmaDirection,
    ) -> Result<DmaBuffer> {
        let mut out = [0u64; 3];
        self.call_unit(
            syscall::DEV_DMA_REGISTER,
            [
                segment.as_raw(),
                offset_pages,
                pages,
                direction.raw(),
                out.as_mut_ptr() as u64,
                0,
            ],
        )?;
        Ok(DmaBuffer {
            phys: out[0],
            pages: out[1],
            epoch: out[2],
        })
    }

    /// DG-7-2：解除 DMA 登记。Segment 本身仍由 `memseg_destroy` 释放。
    pub fn dev_dma_unregister(&self, segment: Capability) -> Result<()> {
        self.call_unit(
            syscall::DEV_DMA_UNREGISTER,
            [segment.as_raw(), 0, 0, 0, 0, 0],
        )
    }

    /// §15.5：向 `cap` 授权区间内的 `port` 写一字节（内核代执行 `outb`）。区间外返回 `Denied`/`InvalidInput`。
    pub fn dev_ioport_out(&self, cap: Capability, port: u16, value: u8) -> Result<()> {
        self.call_unit(
            syscall::DEV_IOPORT_OUT,
            [cap.as_raw(), port as u64, value as u64, 1, 0, 0],
        )
    }

    /// §15.5：从 `cap` 授权区间内的 `port` 读一字节（内核代执行 `inb`）。区间外返回 `Denied`/`InvalidInput`。
    pub fn dev_ioport_in(&self, cap: Capability, port: u16) -> Result<u8> {
        let raw = self.call(
            syscall::DEV_IOPORT_IN,
            [cap.as_raw(), port as u64, 1, 0, 0, 0],
        )?;
        Ok(raw as u8)
    }

    /// DG-7-1b：向 `cap` 授权区间内写一个双字（内核代执行 `outl`）；整个 4 字节区间都须在授权范围内。
    pub fn dev_ioport_out32(&self, cap: Capability, port: u16, value: u32) -> Result<()> {
        self.call_unit(
            syscall::DEV_IOPORT_OUT,
            [cap.as_raw(), port as u64, value as u64, 4, 0, 0],
        )
    }

    /// DG-7-1b：从 `cap` 授权区间内读一个双字（内核代执行 `inl`）；整个 4 字节区间都须在授权范围内。
    pub fn dev_ioport_in32(&self, cap: Capability, port: u16) -> Result<u32> {
        let raw = self.call(
            syscall::DEV_IOPORT_IN,
            [cap.as_raw(), port as u64, 4, 0, 0, 0],
        )?;
        Ok(raw as u32)
    }

    /// EXO-4A / §15.8：销毁 `Device` 对象；此后旧 cap 上的端口 I/O 返回已失效错误。
    pub fn dev_destroy(&self, cap: Capability) -> Result<()> {
        self.call_unit(syscall::DEV_DESTROY, [cap.as_raw(), 0, 0, 0, 0, 0])
    }
}
