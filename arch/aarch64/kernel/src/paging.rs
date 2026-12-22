//! AArch64 4 KiB 粒度、39 位 VA（3 级：L1 1 GiB block / L2 2 MiB / L3 4 KiB）页表。
//!
//! 每个任务拥有独立 L1 根：L1[0] 为低 1 GiB 设备块，L1[1] 为内核/帧池身份块，
//! L1[2] 起为用户映射（内核固定只映射用户区间 `[0x8000_0000, 0xC000_0000)`）。
//! 内核在身份映射下直接读写页表帧；映射变更后单核全量 TLB 失效。

use prima_a64_abi::{ACCESS_R, ACCESS_W, ACCESS_X, USER_BASE, USER_END};
use prima_ostd_aarch64::boot;
use prima_ostd_aarch64::mm;
use prima_ostd_aarch64::sync::StaticCell;

use crate::frames;

pub const MAX_TASK_TABLES: usize = 24;
pub const PAGE: u64 = 4096;
const ADDR_MASK: u64 = 0x0000_ffff_ffff_f000;

const L1_DEVICE: u64 = 0x701 | (1 << 54);
const L1_KERNEL: u64 = 0x4000_0000 | 0x705 | (1 << 54);
const PAGE_ATTR: u64 = 0x3 | (1 << 2) | (0b11 << 8) | (1 << 10) | (1 << 11);
const PXN: u64 = 1 << 53;
const UXN: u64 = 1 << 54;

#[repr(C, align(4096))]
struct PageTable([u64; 512]);

const ZERO_TABLE: PageTable = PageTable([0; 512]);

static BOOT_L1: StaticCell<PageTable> = StaticCell::new(ZERO_TABLE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    OutOfBounds,
    Overlap,
    OutOfMemory,
}

pub fn boot_l1_phys() -> u64 {
    BOOT_L1.addr()
}

pub fn init() {
    let base = BOOT_L1.addr();
    mm::write_u64(base, L1_DEVICE);
    mm::write_u64(base + 8, L1_KERNEL);
    boot::enable_mmu(base);
}

pub fn new_task_root() -> Result<u64, MapError> {
    let frame = frames::alloc().ok_or(MapError::OutOfMemory)?;
    mm::write_u64(frame, L1_DEVICE);
    mm::write_u64(frame + 8, L1_KERNEL);
    Ok(frame)
}

fn indices(va: u64) -> (usize, usize, usize) {
    (
        ((va >> 30) & 0x1ff) as usize,
        ((va >> 21) & 0x1ff) as usize,
        ((va >> 12) & 0x1ff) as usize,
    )
}

fn alloc_table(tables: &mut [u64; MAX_TASK_TABLES], count: &mut usize) -> Result<u64, MapError> {
    if *count >= MAX_TASK_TABLES {
        return Err(MapError::OutOfMemory);
    }
    let frame = frames::alloc().ok_or(MapError::OutOfMemory)?;
    tables[*count] = frame;
    *count += 1;
    Ok(frame)
}

fn leaf_attrs(access: u64) -> u64 {
    let mut attrs = PAGE_ATTR | PXN;
    if access & ACCESS_W != 0 {
        attrs |= 0x40; // AP[1]=1, AP[2]=0: EL0/EL1 RW
    } else {
        attrs |= 0xC0; // AP[1]=1, AP[2]=1: EL0/EL1 RO
    }
    if access & ACCESS_X == 0 {
        attrs |= UXN;
    }
    attrs
}

pub fn map_page(
    l1_phys: u64,
    va: u64,
    phys: u64,
    access: u64,
    tables: &mut [u64; MAX_TASK_TABLES],
    count: &mut usize,
) -> Result<(), MapError> {
    if !(USER_BASE..USER_END).contains(&va) || !va.is_multiple_of(PAGE) {
        return Err(MapError::OutOfBounds);
    }
    if access == 0 || access & !(ACCESS_R | ACCESS_W | ACCESS_X) != 0 {
        return Err(MapError::OutOfBounds);
    }
    let (l1_index, l2_index, l3_index) = indices(va);
    if l1_index != 2 {
        return Err(MapError::OutOfBounds);
    }

    let l1_entry = mm::read_u64(l1_phys + (l1_index as u64) * 8);
    let l2_table = if l1_entry & 0x3 == 0x3 {
        l1_entry & ADDR_MASK
    } else if l1_entry == 0 {
        let table = alloc_table(tables, count)?;
        mm::write_u64(l1_phys + (l1_index as u64) * 8, table | 0x3);
        table
    } else {
        return Err(MapError::Overlap);
    };

    let l2_entry = mm::read_u64(l2_table + (l2_index as u64) * 8);
    let l3_table = if l2_entry & 0x3 == 0x3 {
        l2_entry & ADDR_MASK
    } else if l2_entry == 0 {
        let table = alloc_table(tables, count)?;
        mm::write_u64(l2_table + (l2_index as u64) * 8, table | 0x3);
        table
    } else {
        return Err(MapError::Overlap);
    };

    let slot = l3_table + (l3_index as u64) * 8;
    if mm::read_u64(slot) & 0x3 == 0x3 {
        return Err(MapError::Overlap);
    }
    mm::write_u64(slot, (phys & ADDR_MASK) | leaf_attrs(access));
    boot::tlbi_all();
    Ok(())
}

pub fn leaf_phys(l1_phys: u64, va: u64) -> Option<u64> {
    if !(USER_BASE..USER_END).contains(&va) {
        return None;
    }
    let (l1_index, l2_index, l3_index) = indices(va);
    let l1_entry = mm::read_u64(l1_phys + (l1_index as u64) * 8);
    if l1_entry & 0x3 != 0x3 {
        return None;
    }
    let l2_table = l1_entry & ADDR_MASK;
    let l2_entry = mm::read_u64(l2_table + (l2_index as u64) * 8);
    if l2_entry & 0x3 != 0x3 {
        return None;
    }
    let l3_table = l2_entry & ADDR_MASK;
    let leaf = mm::read_u64(l3_table + (l3_index as u64) * 8);
    if leaf & 0x3 == 0x3 {
        Some(leaf & ADDR_MASK)
    } else {
        None
    }
}

pub fn unmap_page(l1_phys: u64, va: u64) -> bool {
    if !(USER_BASE..USER_END).contains(&va) {
        return false;
    }
    let (l1_index, l2_index, l3_index) = indices(va);
    let l1_entry = mm::read_u64(l1_phys + (l1_index as u64) * 8);
    if l1_entry & 0x3 != 0x3 {
        return false;
    }
    let l2_table = l1_entry & ADDR_MASK;
    let l2_entry = mm::read_u64(l2_table + (l2_index as u64) * 8);
    if l2_entry & 0x3 != 0x3 {
        return false;
    }
    let l3_table = l2_entry & ADDR_MASK;
    let slot = l3_table + (l3_index as u64) * 8;
    if mm::read_u64(slot) & 0x3 != 0x3 {
        return false;
    }
    mm::write_u64(slot, 0);
    boot::tlbi_all();
    true
}

pub fn is_mapped(l1_phys: u64, va: u64) -> bool {
    leaf_phys(l1_phys, va).is_some()
}
