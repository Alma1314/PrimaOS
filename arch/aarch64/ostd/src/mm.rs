//! 身份直映射下的内存与 MMIO 访问原语。
//!
//! 契约：这些函数只接受内核已映射、有效的物理/虚拟地址；调用方保证长度与对齐。
//! 主要面向内核静态结构、页表帧、PL011/GIC 寄存器（Device 属性映射）。
#[inline]
pub fn read_u64(addr: u64) -> u64 {
    // SAFETY: 见模块契约；调用方保证地址有效且 8 字节对齐。
    unsafe { core::ptr::read_volatile(addr as *const u64) }
}

#[inline]
pub fn write_u64(addr: u64, value: u64) {
    // SAFETY: 见模块契约。
    unsafe { core::ptr::write_volatile(addr as *mut u64, value) }
}

#[inline]
pub fn read_u32(addr: u64) -> u32 {
    // SAFETY: 见模块契约；调用方保证地址有效且 4 字节对齐。
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

#[inline]
pub fn write_u32(addr: u64, value: u32) {
    // SAFETY: 见模块契约。
    unsafe { core::ptr::write_volatile(addr as *mut u32, value) }
}

#[inline]
pub fn read_u8(addr: u64) -> u8 {
    // SAFETY: 见模块契约。
    unsafe { core::ptr::read_volatile(addr as *const u8) }
}

#[inline]
pub fn write_u8(addr: u64, value: u8) {
    // SAFETY: 见模块契约。
    unsafe { core::ptr::write_volatile(addr as *mut u8, value) }
}

/// 将 `bytes` 写入从 `addr` 开始的连续内存（逐字节 volatile，供 ELF 装载/清零）。
pub fn write_bytes(addr: u64, bytes: &[u8]) {
    let mut offset = 0usize;
    while offset < bytes.len() {
        write_u8(addr + offset as u64, bytes[offset]);
        offset += 1;
    }
}

/// 将以 `addr` 开头的 `len` 字节清零。
pub fn zero_bytes(addr: u64, len: usize) {
    let mut offset = 0usize;
    while offset < len {
        write_u8(addr + offset as u64, 0);
        offset += 1;
    }
}

/// 4 KiB 页清零。
pub fn zero_page(frame: u64) {
    let mut offset = 0u64;
    while offset < 4096 {
        write_u64(frame + offset, 0);
        offset += 8;
    }
}

/// 从固定字节切片复制到可能包含 `.bss` 尾部的目标页区域。
pub fn copy_bytes(dst: u64, src: &[u8]) {
    write_bytes(dst, src);
}
