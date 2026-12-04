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

#[cfg(test)]
mod tests {
    use super::*;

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
}
