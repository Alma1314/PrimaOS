//! DG-7-1 前置：PCI 配置空间与 BAR 的**中立解析**（host 模型）。
//!
//! 本模块不访问端口/ECAM，也不授权；调用方必须先通过内核/服务取得受限的配置
//! 空间访问权，再把探测结果交给本模块。解析只接受类型 0（端点）头，拒绝桥/卡
//! 头、非法对齐与溢出的 BAR；未赋值（原值为 0）的 BAR 视为不可用。
//!
//! BAR 大小按 PCI 标准探测：保存原值 → 写全 1 → 读掩码 → 恢复。64 位 BAR 同时
//! 探测高低两字并消耗下一个 BAR 槽。

/// 配置空间大小（类型 0 头足够）。
pub const CONFIG_BYTES: usize = 256;
/// 端点头的 BAR 数量。
pub const BAR_COUNT: usize = 6;
/// BAR 起始偏移。
pub const BAR_OFFSET: usize = 0x10;

/// 受限的配置空间访问；实现者负责授权与副作用。
pub trait PciConfig {
    fn read_u32(&mut self, offset: usize) -> Option<u32>;
    fn write_u32(&mut self, offset: usize, value: u32) -> Option<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PciError {
    /// 读配置空间越界/失败。
    Config,
    /// `vendor_id == 0xffff`：总线上没有该功能。
    Absent,
    /// 非类型 0 端点头（桥/卡总线等）。
    UnsupportedHeader,
    /// 类型位、对齐或容量非法。
    BadBar,
    /// 登记表容量不足。
    Capacity,
    /// 重复设备或 BAR 窗口重叠。
    ResourceConflict,
}

/// 一个已探测的 BAR。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PciBar {
    Io {
        base: u16,
        size: u32,
    },
    Memory {
        base: u64,
        size: u64,
        prefetchable: bool,
        address_64: bool,
    },
}

/// 类型 0 端点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciFunction {
    pub vendor_id: u16,
    pub device_id: u16,
    pub revision: u8,
    pub prog_if: u8,
    pub subclass: u8,
    pub class: u8,
    pub header_type: u8,
    pub bars: [Option<PciBar>; BAR_COUNT],
}

impl PciFunction {
    /// 读取并探测一个端点；不修改配置空间的最终状态（每个 BAR 原值被恢复）。
    pub fn probe(config: &mut impl PciConfig) -> Result<Self, PciError> {
        let id = config.read_u32(0).ok_or(PciError::Config)?;
        let vendor_id = id as u16;
        if vendor_id == 0xffff {
            return Err(PciError::Absent);
        }
        let device_id = (id >> 16) as u16;
        let class = config.read_u32(0x08).ok_or(PciError::Config)?;
        let revision = class as u8;
        let prog_if = (class >> 8) as u8;
        let subclass = (class >> 16) as u8;
        let class_code = (class >> 24) as u8;
        let header = config.read_u32(0x0c).ok_or(PciError::Config)?;
        let header_type = (header >> 16) as u8;
        if header_type & 0x7f != 0 {
            return Err(PciError::UnsupportedHeader);
        }

        let mut bars = [None; BAR_COUNT];
        let mut index = 0;
        while index < BAR_COUNT {
            let offset = BAR_OFFSET + index * 4;
            let original = config.read_u32(offset).ok_or(PciError::Config)?;
            if original == 0 {
                index += 1;
                continue;
            }
            if original & 1 != 0 {
                let mask = probe_mask(config, offset)?;
                let size = (!(mask & 0xffff_fffc)).wrapping_add(1);
                let base = original & 0xffff_fffc;
                if size <= 4 || !size.is_power_of_two() || base > 0xffff || base & (size - 1) != 0 {
                    return Err(PciError::BadBar);
                }
                bars[index] = Some(PciBar::Io {
                    base: base as u16,
                    size,
                });
                index += 1;
                continue;
            }

            let kind = (original >> 1) & 3;
            if kind == 0b01 || kind == 0b11 {
                return Err(PciError::BadBar);
            }
            let prefetchable = original & 0x8 != 0;
            let low_mask = probe_mask(config, offset)?;
            if kind == 0b10 {
                if index + 1 >= BAR_COUNT {
                    return Err(PciError::BadBar);
                }
                let high_offset = offset + 4;
                let high_original = config.read_u32(high_offset).ok_or(PciError::Config)?;
                let high_mask = probe_mask(config, high_offset)?;
                let base = ((high_original as u64) << 32) | u64::from(original & 0xffff_fff0);
                let mask = ((high_mask as u64) << 32) | u64::from(low_mask & 0xffff_fff0);
                let size = (!mask).wrapping_add(1);
                if size <= 0x10 || !size.is_power_of_two() || base & (size - 1) != 0 {
                    return Err(PciError::BadBar);
                }
                bars[index] = Some(PciBar::Memory {
                    base,
                    size,
                    prefetchable,
                    address_64: true,
                });
                index += 2;
            } else {
                let base = u64::from(original & 0xffff_fff0);
                let size = u64::from((!(low_mask & 0xffff_fff0)).wrapping_add(1));
                if size <= 0x10 || !size.is_power_of_two() || base & (size - 1) != 0 {
                    return Err(PciError::BadBar);
                }
                bars[index] = Some(PciBar::Memory {
                    base,
                    size,
                    prefetchable,
                    address_64: false,
                });
                index += 1;
            }
        }

        Ok(Self {
            vendor_id,
            device_id,
            revision,
            prog_if,
            subclass,
            class: class_code,
            header_type,
            bars,
        })
    }
}

fn probe_mask(config: &mut impl PciConfig, offset: usize) -> Result<u32, PciError> {
    let original = config.read_u32(offset).ok_or(PciError::Config)?;
    let mask = config
        .write_u32(offset, u32::MAX)
        .and_then(|_| config.read_u32(offset));
    // 读取或探测写失败也必须尝试恢复；恢复本身失败时显式返回 Config。
    config.write_u32(offset, original).ok_or(PciError::Config)?;
    mask.ok_or(PciError::Config)
}

/// 配置机制 #1 的地址端口基址；授权区间必须覆盖 `0xCF8..0xD00`。
pub const CONFIG_ADDRESS_PORT: u16 = 0xcf8;
/// 地址端口 + 数据端口的总端口数。
pub const CONFIG_ADDRESS_PORTS: u16 = 8;
/// 地址端口读写的启动位（bit 31）。
const CONFIG_ENABLE: u32 = 0x8000_0000;

/// PCI 地址（bus/device/function）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PciAddress {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl PciAddress {
    /// 构造合法地址；`device < 32`、`function < 8`。
    pub const fn new(bus: u8, device: u8, function: u8) -> Option<Self> {
        if device < 32 && function < 8 {
            Some(Self {
                bus,
                device,
                function,
            })
        } else {
            None
        }
    }

    /// 配置地址字（高位启动位 + 总线/设备/功能/对齐偏移）。
    pub const fn config_address(self, offset: usize) -> u32 {
        CONFIG_ENABLE
            | ((self.bus as u32) << 16)
            | ((self.device as u32) << 11)
            | ((self.function as u32) << 8)
            | (offset as u32 & 0xfc)
    }
}

/// 基于**已授权 `IOPortRange`** 的配置机制 #1 访问。
///
/// 调用方必须先把 `0xCF8..0xD00` 的 `Device(IOPortRange)` Capability 交给本结构；
/// 内核按区间校验每次端口 I/O，越界返回错误并经 [`PciConfig`] 转为 `None`。
///
/// **必须使用 32 位端口访问**：QEMU/真实硬件不保证子双字写会更新配置地址寄存器
/// （实测 QEMU pc-i440fx 忽略地址端口的字节写），故一次访问 = 地址端口写双字 +
/// 数据端口读写双字。
pub struct PortPciConfig<'a, T: crate::SyscallTransport> {
    runtime: &'a crate::Runtime<T>,
    cap: crate::Capability,
    address: PciAddress,
}

impl<'a, T: crate::SyscallTransport> PortPciConfig<'a, T> {
    pub const fn new(
        runtime: &'a crate::Runtime<T>,
        cap: crate::Capability,
        address: PciAddress,
    ) -> Self {
        Self {
            runtime,
            cap,
            address,
        }
    }

    fn select(&self, offset: usize) -> Option<()> {
        self.runtime
            .dev_ioport_out32(
                self.cap,
                CONFIG_ADDRESS_PORT,
                self.address.config_address(offset),
            )
            .ok()
    }
}

impl<T: crate::SyscallTransport> PciConfig for PortPciConfig<'_, T> {
    fn read_u32(&mut self, offset: usize) -> Option<u32> {
        if !offset.is_multiple_of(4) || offset >= CONFIG_BYTES {
            return None;
        }
        self.select(offset)?;
        self.runtime
            .dev_ioport_in32(self.cap, CONFIG_ADDRESS_PORT + 4)
            .ok()
    }

    fn write_u32(&mut self, offset: usize, value: u32) -> Option<()> {
        if !offset.is_multiple_of(4) || offset >= CONFIG_BYTES {
            return None;
        }
        self.select(offset)?;
        self.runtime
            .dev_ioport_out32(self.cap, CONFIG_ADDRESS_PORT + 4, value)
            .ok()
    }
}

/// 一个已发现的功能。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciDevice {
    pub address: PciAddress,
    pub function: PciFunction,
}

/// 资源登记表的容量（设备 × BAR）。枚举本身通过回调逐个交付，无需此上限。
pub const MAX_DEVICES: usize = 32;

/// 枚举 `bus` 上的类型 0 端点：先功能 0，头类型多功能位为 1 时再扫功能 1..8。
///
/// `at` 为每个地址构造独立配置访问；不存在（`Absent`）与桥/非端点头被跳过，
/// 其余解析错误整体返回。每个发现的设备交给 `found`（可在其中立即打印或登记），
/// 调用方无需在栈上预留整张设备表。
pub fn enumerate_bus<C: PciConfig>(
    bus: u8,
    mut at: impl FnMut(PciAddress) -> C,
    mut found: impl FnMut(PciDevice) -> Result<(), PciError>,
) -> Result<usize, PciError> {
    let mut count = 0;
    for device in 0..32u8 {
        let address = PciAddress::new(bus, device, 0).expect("device < 32");
        let function = match PciFunction::probe(&mut at(address)) {
            Ok(function) => function,
            Err(PciError::Absent | PciError::UnsupportedHeader) => continue,
            Err(error) => return Err(error),
        };
        let multi = function.header_type & 0x80 != 0;
        found(PciDevice { address, function })?;
        count += 1;
        if !multi {
            continue;
        }
        for index in 1..8u8 {
            let Some(address) = PciAddress::new(bus, device, index) else {
                return Err(PciError::BadBar);
            };
            let function = match PciFunction::probe(&mut at(address)) {
                Ok(function) => function,
                Err(PciError::Absent | PciError::UnsupportedHeader) => continue,
                Err(error) => return Err(error),
            };
            found(PciDevice { address, function })?;
            count += 1;
        }
    }
    Ok(count)
}

/// 单一已登记 BAR（设备身份 + 窗口）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RegisteredBar {
    address: PciAddress,
    bar: PciBar,
}

/// 设备资源登记表：只记录 firmware 已赋值的 BAR，拒绝重叠与重复登记。
///
/// 登记本身不授予访问权；[`Self::authorize_memory`]/[`Self::authorize_io`] 仅回答
/// “请求窗口是否完全落在**该设备**已登记的 BAR 内”。真正的 MMIO/端口授权仍由
/// 内核 Capability 执行。
pub struct PciResourceRegistry {
    bars: [Option<RegisteredBar>; MAX_DEVICES],
    count: usize,
}

impl PciResourceRegistry {
    pub const fn new() -> Self {
        Self {
            bars: [None; MAX_DEVICES],
            count: 0,
        }
    }

    fn occupied(&self) -> impl Iterator<Item = RegisteredBar> + '_ {
        self.bars[..self.count].iter().flatten().copied()
    }

    /// 登记一个功能的全部已赋值 BAR；重叠、重复设备或容量不足整体拒绝。
    pub fn insert_function(
        &mut self,
        address: PciAddress,
        function: &PciFunction,
    ) -> Result<(), PciError> {
        if self.occupied().any(|entry| entry.address == address) {
            return Err(PciError::ResourceConflict);
        }
        let mut fresh = [None; BAR_COUNT];
        let mut fresh_count = 0;
        for bar in function.bars.iter().flatten().copied() {
            for other in fresh[..fresh_count].iter().flatten() {
                if overlaps(bar, *other) {
                    return Err(PciError::ResourceConflict);
                }
            }
            for other in self.occupied() {
                if overlaps(bar, other.bar) {
                    return Err(PciError::ResourceConflict);
                }
            }
            if fresh_count == fresh.len() || self.count == self.bars.len() {
                return Err(PciError::Capacity);
            }
            fresh[fresh_count] = Some(bar);
            fresh_count += 1;
        }
        for bar in fresh[..fresh_count].iter().flatten().copied() {
            self.bars[self.count] = Some(RegisteredBar { address, bar });
            self.count += 1;
        }
        Ok(())
    }

    /// 移除该地址的全部登记；未登记时为幂等 no-op。
    pub fn release(&mut self, address: PciAddress) {
        let mut write = 0;
        for read in 0..self.count {
            if let Some(entry) = self.bars[read]
                && entry.address != address
            {
                self.bars[write] = Some(entry);
                write += 1;
            }
        }
        for slot in &mut self.bars[write..self.count] {
            *slot = None;
        }
        self.count = write;
    }

    /// 请求的 MMIO 窗口是否完全落在该设备登记的某个 MMIO BAR 内。
    pub fn authorize_memory(&self, address: PciAddress, base: u64, len: u64) -> bool {
        len != 0
            && self.occupied().any(|entry| {
                entry.address == address
                    && matches!(entry.bar, PciBar::Memory { base: bar_base, size, .. }
                        if base >= bar_base && base.saturating_add(len) <= bar_base.saturating_add(size))
            })
    }

    /// 请求的 I/O 窗口是否完全落在该设备登记的某个 I/O BAR 内。
    pub fn authorize_io(&self, address: PciAddress, base: u16, len: u16) -> bool {
        len != 0
            && self.occupied().any(|entry| {
                entry.address == address
                    && matches!(entry.bar, PciBar::Io { base: bar_base, size }
                        if base >= bar_base && u64::from(base) + u64::from(len) <= u64::from(bar_base) + u64::from(size))
            })
    }

    pub const fn count(&self) -> usize {
        self.count
    }
}

impl Default for PciResourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// 两个 BAR 窗口是否重叠（I/O 与 MMIO 空间独立）。
fn overlaps(a: PciBar, b: PciBar) -> bool {
    match (a, b) {
        (PciBar::Io { base: a, size: al }, PciBar::Io { base: b, size: bl }) => {
            u64::from(a) < u64::from(b) + u64::from(bl)
                && u64::from(b) < u64::from(a) + u64::from(al)
        }
        (
            PciBar::Memory {
                base: a, size: al, ..
            },
            PciBar::Memory {
                base: b, size: bl, ..
            },
        ) => a < b.saturating_add(bl) && b < a.saturating_add(al),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Fake {
        words: [u32; CONFIG_BYTES / 4],
        masks: [u32; CONFIG_BYTES / 4],
        probing: [bool; CONFIG_BYTES / 4],
    }

    impl Fake {
        fn new() -> Self {
            Self {
                words: [0; CONFIG_BYTES / 4],
                masks: [0; CONFIG_BYTES / 4],
                probing: [false; CONFIG_BYTES / 4],
            }
        }
        fn dword(offset: usize) -> usize {
            offset / 4
        }
        fn set(&mut self, offset: usize, value: u32) {
            self.words[Self::dword(offset)] = value;
        }
        fn set_mask(&mut self, offset: usize, mask: u32) {
            self.masks[Self::dword(offset)] = mask;
        }
    }

    impl PciConfig for Fake {
        fn read_u32(&mut self, offset: usize) -> Option<u32> {
            if !offset.is_multiple_of(4) || offset >= CONFIG_BYTES {
                return None;
            }
            let index = Self::dword(offset);
            Some(if self.probing[index] {
                self.masks[index]
            } else {
                self.words[index]
            })
        }
        fn write_u32(&mut self, offset: usize, value: u32) -> Option<()> {
            if !offset.is_multiple_of(4) || offset >= CONFIG_BYTES {
                return None;
            }
            let index = Self::dword(offset);
            if value == u32::MAX {
                self.probing[index] = true;
            } else {
                self.words[index] = value;
                self.probing[index] = false;
            }
            Some(())
        }
    }

    fn endpoint(vendor: u16, device: u16) -> Fake {
        let mut config = Fake::new();
        config.set(0, u32::from(vendor) | (u32::from(device) << 16));
        config.set(0x08, 0x0001_0200); // class 0, subclass 2, prog_if 1, revision 0
        config
    }

    #[test]
    fn parses_a_32_bit_memory_bar_and_restores_it() {
        let mut config = endpoint(0x1af4, 0x1001);
        config.set(0x10, 0xfe00_0008); // prefetchable, type 00
        config.set_mask(0x10, 0xffff_e000); // size 0x2000
        let function = PciFunction::probe(&mut config).unwrap();
        assert_eq!(function.vendor_id, 0x1af4);
        assert_eq!(function.class, 0);
        assert_eq!(
            function.bars[0],
            Some(PciBar::Memory {
                base: 0xfe00_0000,
                size: 0x2000,
                prefetchable: true,
                address_64: false
            })
        );
        assert_eq!(config.words[Fake::dword(0x10)], 0xfe00_0008, "原值必须恢复");
    }

    #[test]
    fn parses_a_64_bit_bar_and_consumes_the_next_slot() {
        let mut config = endpoint(0x1af4, 0x1001);
        config.set(0x10, 0xfe00_0004); // type 10, 64-bit
        config.set(0x14, 0x0000_0000);
        config.set_mask(0x10, 0xffff_c004); // size 0x4000
        config.set_mask(0x14, 0xffff_ffff);
        let function = PciFunction::probe(&mut config).unwrap();
        assert_eq!(
            function.bars[0],
            Some(PciBar::Memory {
                base: 0xfe00_0000,
                size: 0x4000,
                prefetchable: false,
                address_64: true
            })
        );
        assert_eq!(function.bars[1], None, "高字不是独立 BAR");
        assert_eq!(config.words[Fake::dword(0x10)], 0xfe00_0004);
        assert_eq!(config.words[Fake::dword(0x14)], 0);
    }

    #[test]
    fn parses_io_bars_and_rejects_misalignment_and_bridge_headers() {
        let mut config = endpoint(0x8086, 0x1234);
        config.set(0x10, 0xc001);
        config.set_mask(0x10, 0xffff_ffc1);
        let function = PciFunction::probe(&mut config).unwrap();
        assert_eq!(
            function.bars[0],
            Some(PciBar::Io {
                base: 0xc000,
                size: 0x40
            })
        );

        let mut bad = endpoint(0x8086, 0x1234);
        bad.set(0x10, 0xfe00_1000);
        bad.set_mask(0x10, 0xffff_e000);
        assert_eq!(PciFunction::probe(&mut bad), Err(PciError::BadBar));

        let mut bridge = endpoint(0x8086, 0x1234);
        bridge.set(0x0c, 1 << 16);
        assert_eq!(
            PciFunction::probe(&mut bridge),
            Err(PciError::UnsupportedHeader)
        );
    }

    #[test]
    fn a_failed_mask_read_still_restores_the_bar() {
        struct FailedRead(Fake);
        impl PciConfig for FailedRead {
            fn read_u32(&mut self, offset: usize) -> Option<u32> {
                if offset == BAR_OFFSET && self.0.probing[Fake::dword(offset)] {
                    None
                } else {
                    self.0.read_u32(offset)
                }
            }
            fn write_u32(&mut self, offset: usize, value: u32) -> Option<()> {
                self.0.write_u32(offset, value)
            }
        }
        let mut config = FailedRead(endpoint(0x1af4, 0x1001));
        config.0.set(BAR_OFFSET, 0xfe00_0008);
        assert_eq!(PciFunction::probe(&mut config), Err(PciError::Config));
        assert!(!config.0.probing[Fake::dword(BAR_OFFSET)]);
        assert_eq!(config.0.words[Fake::dword(BAR_OFFSET)], 0xfe00_0008);
    }

    #[test]
    fn non_power_of_two_bar_sizes_are_rejected_for_every_kind() {
        for (original, mask, high) in [
            (0xc001, 0xffff_ffd1, None),
            (0xfe00_0008, 0xffff_d000, None),
            (0xfe00_0004, 0xffff_d004, Some(0xffff_ffff)),
        ] {
            let mut config = endpoint(0x1af4, 0x1001);
            config.set(BAR_OFFSET, original);
            config.set_mask(BAR_OFFSET, mask);
            if let Some(high) = high {
                config.set_mask(BAR_OFFSET + 4, high);
            }
            assert_eq!(PciFunction::probe(&mut config), Err(PciError::BadBar));
        }
    }

    #[test]
    fn absent_device_and_port_io_writes_are_rejected() {
        let mut absent = Fake::new();
        absent.set(0, u32::MAX);
        assert_eq!(PciFunction::probe(&mut absent), Err(PciError::Absent));

        let mut guarded = endpoint(0x1af4, 0x1001);
        assert_eq!(guarded.read_u32(0x100), None);
        assert_eq!(guarded.write_u32(0x100, 0), None);
    }

    // -----------------------------------------------------------------
    // DG-7-1b：授权端口配置访问、枚举与 BAR 资源登记
    // -----------------------------------------------------------------

    use crate::{Capability, Runtime, TransportError, syscall};
    use core::cell::Cell;
    use std::cell::RefCell;

    /// 模拟机制 #1：地址端口 0xCF8..0xCFC + 数据端口 0xCFC..0xD00。
    /// 只服务 `device` 上功能 0 的配置空间；其它地址返回 0xFFFF_FFFF（不存在）。
    struct PortIo {
        bytes: [u8; CONFIG_BYTES],
        mask_bytes: [u8; CONFIG_BYTES],
        probing: [bool; CONFIG_BYTES],
        address: Cell<u32>,
        last_address: Cell<u32>,
        io_count: Cell<u32>,
        allow: Cell<bool>,
        device: u8,
    }

    impl PortIo {
        fn new(device: u8) -> Self {
            Self {
                bytes: [0; CONFIG_BYTES],
                mask_bytes: [0; CONFIG_BYTES],
                probing: [false; CONFIG_BYTES],
                address: Cell::new(0),
                last_address: Cell::new(0),
                io_count: Cell::new(0),
                allow: Cell::new(true),
                device,
            }
        }

        fn set(&mut self, offset: usize, value: u32) {
            self.bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }

        fn set_mask(&mut self, offset: usize, mask: u32) {
            self.mask_bytes[offset..offset + 4].copy_from_slice(&mask.to_le_bytes());
        }

        fn read_byte(&self, offset: usize) -> u8 {
            if self.probing[offset] {
                self.mask_bytes[offset]
            } else {
                self.bytes[offset]
            }
        }

        fn write_byte(&mut self, offset: usize, value: u8) {
            if value == 0xff {
                self.probing[offset] = true;
            } else {
                self.bytes[offset] = value;
                self.probing[offset] = false;
            }
        }
    }

    #[test]
    fn port_config_access_encodes_addresses_and_probes_over_authorized_io() {
        let mut space = PortIo::new(4);
        space.set(0, 0x1001_1af4); // vendor 0x1af4, device 0x1001
        space.set(0x08, 0x0001_0200);
        space.set(0x10, 0xfe00_0008);
        space.set_mask(0x10, 0xffff_e000);
        let space = std::rc::Rc::new(RefCell::new(space));
        let runtime = Runtime::new(PortIoTransport {
            space: space.clone(),
            record: std::rc::Rc::new(RefCell::new(std::vec::Vec::new())),
        });
        let cap = Capability::from_raw(0x1_0000_0001).unwrap();
        let address = PciAddress::new(0, 4, 0).unwrap();
        let function = {
            let mut config = PortPciConfig::new(&runtime, cap, address);
            let function = PciFunction::probe(&mut config).unwrap();
            // 非对齐/越界偏移不产生端口 I/O。
            let before = space.borrow().io_count.get();
            assert_eq!(config.read_u32(2), None);
            assert_eq!(config.write_u32(CONFIG_BYTES, 0), None);
            assert_eq!(space.borrow().io_count.get(), before);
            function
        };
        assert_eq!(function.vendor_id, 0x1af4);
        assert_eq!(
            function.bars[0],
            Some(PciBar::Memory {
                base: 0xfe00_0000,
                size: 0x2000,
                prefetchable: true,
                address_64: false
            })
        );
        let transport = runtime.into_transport();
        let recorded = transport.record.borrow();
        assert!(
            recorded
                .iter()
                .all(|(port, _)| (0xcf8..0xd00).contains(port))
        );
        let address = transport.space.borrow().last_address.get();
        assert_eq!(address & 0x8000_f800, 0x8000_0000 | (4 << 11));
    }

    struct PortIoTransport {
        space: std::rc::Rc<RefCell<PortIo>>,
        record: std::rc::Rc<RefCell<std::vec::Vec<(u16, u64)>>>,
    }

    impl PortIo {
        fn read_config(&self, offset: usize) -> u32 {
            let mut bytes = [0u8; 4];
            for (index, byte) in bytes.iter_mut().enumerate() {
                *byte = self.read_byte(offset + index);
            }
            u32::from_le_bytes(bytes)
        }
    }

    impl crate::SyscallTransport for PortIoTransport {
        fn invoke(&self, number: u64, args: [u64; 6]) -> core::result::Result<u64, TransportError> {
            let port = args[1] as u16;
            let mut space = self.space.borrow_mut();
            space.io_count.set(space.io_count.get() + 1);
            // 与内核一致：整个访问区间须落在授权窗口内。
            let width = match number {
                syscall::DEV_IOPORT_OUT => args[3] as u16,
                syscall::DEV_IOPORT_IN => args[2] as u16,
                _ => panic!("unexpected syscall {number}"),
            };
            let width = if width == 0 { 1 } else { width };
            let in_range = matches!(width, 1 | 4)
                && (0xcf8..0xd00).contains(&port)
                && (0xcf8..0xd00).contains(&(port + width - 1));
            if !space.allow.get() || !in_range {
                return Ok((-13i64) as u64);
            }
            let address = space.address.get();
            let matches = address & 0x8000_0000 != 0
                && (address >> 16) & 0xff == 0
                && (address >> 11) & 0x1f == u32::from(space.device)
                && (address >> 8) & 7 == 0;
            match number {
                syscall::DEV_IOPORT_OUT => {
                    let value = args[2] as u32;
                    if port == 0xcf8 {
                        space.address.set(value);
                        space.last_address.set(value);
                    } else if (0xcf8..0xcfc).contains(&port) {
                        let shift = (port - 0xcf8) as u32 * 8;
                        let mut address = space.address.get();
                        address &= !(0xff << shift);
                        address |= (value & 0xff) << shift;
                        space.address.set(address);
                    } else {
                        let offset = (address & 0xfc) as usize + (port - 0xcfc) as usize;
                        for index in 0..width as usize {
                            space.write_byte(offset + index, (value >> (index * 8)) as u8);
                        }
                    }
                    self.record.borrow_mut().push((port, u64::from(value)));
                    Ok(0)
                }
                syscall::DEV_IOPORT_IN => {
                    if port == 0xcf8 {
                        return Ok(u64::from(space.address.get()));
                    }
                    if !matches {
                        return Ok(0xffff_ffff);
                    }
                    let offset = (address & 0xfc) as usize + (port - 0xcfc) as usize;
                    if width == 4 {
                        Ok(u64::from(space.read_config(offset)))
                    } else {
                        Ok(u64::from(space.read_byte(offset)))
                    }
                }
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn enumeration_scans_multi_function_devices_and_skips_bridges() {
        let mut virtio = endpoint(0x1af4, 0x1001);
        virtio.set(0x10, 0xfe00_0008);
        virtio.set_mask(0x10, 0xffff_e000);
        let mut net0 = endpoint(0x1af4, 0x1000);
        net0.set(0x0c, 0x80 << 16); // 多功能
        let mut net1 = endpoint(0x1af4, 0x1000);
        net1.set(0x10, 0xc001);
        net1.set_mask(0x10, 0xffff_ffc1);
        let bridge = {
            let mut bridge = endpoint(0x8086, 0x1234);
            bridge.set(0x0c, 1 << 16);
            bridge
        };
        let mut devices = std::vec::Vec::new();
        let count = enumerate_bus(
            0,
            |address| match (address.device, address.function) {
                (4, 0) => virtio.clone(),
                (5, 0) => net0.clone(),
                (5, 1) => net1.clone(),
                (6, 0) => bridge.clone(),
                _ => {
                    let mut absent = Fake::new();
                    absent.set(0, u32::MAX);
                    absent
                }
            },
            |device| {
                devices.push(device);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(count, 3);
        assert_eq!(devices[0].address, PciAddress::new(0, 4, 0).unwrap());
        assert_eq!(devices[1].address, PciAddress::new(0, 5, 0).unwrap());
        assert_eq!(devices[2].address, PciAddress::new(0, 5, 1).unwrap());
        assert_eq!(devices[1].function.header_type & 0x80, 0x80);
    }

    fn memory_bar(base: u64, size: u64) -> PciBar {
        PciBar::Memory {
            base,
            size,
            prefetchable: false,
            address_64: false,
        }
    }

    fn function_with(bars: [Option<PciBar>; BAR_COUNT]) -> PciFunction {
        PciFunction {
            vendor_id: 0x1af4,
            device_id: 0x1000,
            revision: 0,
            prog_if: 0,
            subclass: 0,
            class: 0,
            header_type: 0,
            bars,
        }
    }

    #[test]
    fn resource_registry_rejects_overlap_and_authorizes_only_registered_windows() {
        let a = PciAddress::new(0, 4, 0).unwrap();
        let b = PciAddress::new(0, 5, 0).unwrap();
        let mut registry = PciResourceRegistry::new();
        registry
            .insert_function(
                a,
                &function_with([
                    Some(memory_bar(0x1000_0000, 0x1000)),
                    Some(PciBar::Io {
                        base: 0xc000,
                        size: 0x40,
                    }),
                    None,
                    None,
                    None,
                    None,
                ]),
            )
            .unwrap();
        assert_eq!(registry.count(), 2);
        assert!(registry.authorize_memory(a, 0x1000_0000, 0x1000));
        assert!(registry.authorize_memory(a, 0x1000_0400, 0x100));
        assert!(!registry.authorize_memory(a, 0x1000_0f00, 0x200));
        assert!(!registry.authorize_memory(b, 0x1000_0000, 0x10));
        assert!(registry.authorize_io(a, 0xc010, 0x10));
        assert!(!registry.authorize_io(a, 0xc030, 0x20));

        // 重叠窗口整体拒绝，已有登记不变。
        assert_eq!(
            registry.insert_function(
                b,
                &function_with([
                    Some(memory_bar(0x1000_0800, 0x1000)),
                    None,
                    None,
                    None,
                    None,
                    None,
                ])
            ),
            Err(PciError::ResourceConflict)
        );
        assert_eq!(registry.count(), 2);
        assert!(!registry.authorize_memory(b, 0x1000_0800, 0x10));
        // 相邻窗口可登记。
        registry
            .insert_function(
                b,
                &function_with([
                    Some(memory_bar(0x1000_1000, 0x1000)),
                    None,
                    None,
                    None,
                    None,
                    None,
                ]),
            )
            .unwrap();
        assert!(registry.authorize_memory(b, 0x1000_1000, 0x1000));
        // 已有登记的设备重复登记被拒绝。
        assert_eq!(
            registry.insert_function(b, &function_with([None; BAR_COUNT])),
            Err(PciError::ResourceConflict)
        );
        registry.release(a);
        assert!(!registry.authorize_memory(a, 0x1000_0000, 0x10));
        assert!(registry.authorize_memory(b, 0x1000_1000, 0x10));
    }

    #[test]
    fn port_config_maps_kernel_denial_to_config_error() {
        let mut space = PortIo::new(4);
        space.set(0, 0x1001_1af4);
        space.allow.set(false);
        let runtime = Runtime::new(PortIoTransport {
            space: std::rc::Rc::new(RefCell::new(space)),
            record: std::rc::Rc::new(RefCell::new(std::vec::Vec::new())),
        });
        let cap = Capability::from_raw(0x1_0000_0001).unwrap();
        let address = PciAddress::new(0, 4, 0).unwrap();
        let mut config = PortPciConfig::new(&runtime, cap, address);
        assert_eq!(PciFunction::probe(&mut config), Err(PciError::Config));
    }
}
