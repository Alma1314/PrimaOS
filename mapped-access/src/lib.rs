#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
//! 穿透映射内存的 POD 访问原语（唯一允许 `unsafe` 的内存触面之一）。
//!
//! 内核里大量访问发生在"已由页表映射、但类型系统看不到"的地址上：页表项、用户帧、
//! IPC 缓冲、物理直映射区、静态帧缓冲。本模块把这些裸访问收敛为一组**安全** `fn`。
//!
//! **契约（所有访问器共同）**：`va` 必须已映射且对声明的长度可读/可写；由调用方保证
//! （内核侧由页表与帧归属不变量保证）。误用可产生 UB——本层**信任调用方**，不宣称 sound，
//! 与 `arch` 的取向一致。

use core::ptr;

/// 读 `va` 处的 u32（LAPIC 等 32 位 MMIO 寄存器）。
///
/// 契约：`va`（4 字节）已映射且可读；不声明对齐以外的缓存/排序语义。
#[inline]
pub fn read_u32(va: u64) -> u32 {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可读。
    unsafe { ptr::read_volatile(va as *const u32) }
}

/// 读 `va` 处的 u16（virtio common config 等 16 位寄存器）。
///
/// 契约：`va`（2 字节）已映射且可读。
#[inline]
pub fn read_u16(va: u64) -> u16 {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可读。
    unsafe { ptr::read_volatile(va as *const u16) }
}

/// 写 `va` 处的 u16（virtio 队列选择/通知等 16 位寄存器）。
///
/// 契约：`va`（2 字节）已映射且可写。
#[inline]
pub fn write_u16(va: u64, value: u16) {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可写。
    unsafe { ptr::write_volatile(va as *mut u16, value) }
}

/// 写 `va` 处的 u32（LAPIC ICR/TPR/SVR 等 32 位 MMIO 寄存器）。
///
/// 契约：`va`（4 字节）已映射且可写；MMIO 的到达/排序由设备契约决定。
#[inline]
pub fn write_u32(va: u64, value: u32) {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可写。
    unsafe { ptr::write_volatile(va as *mut u32, value) }
}

/// 读 `va` 处的 u8。
///
/// 契约：`va`（1 字节）已映射且可读。
#[inline]
pub fn read_u8(va: u64) -> u8 {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可读。
    unsafe { ptr::read_volatile(va as *const u8) }
}

/// 写 `va` 处的 u8。
///
/// 契约：`va`（1 字节）已映射且可写。
#[inline]
pub fn write_u8(va: u64, value: u8) {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可写。
    unsafe { ptr::write_volatile(va as *mut u8, value) }
}

/// 读 `va + index` 处的 u8。
#[inline]
pub fn read_u8_at(va: u64, index: u64) -> u8 {
    read_u8(va + index)
}

/// 写 `va + index` 处的 u8。
#[inline]
pub fn write_u8_at(va: u64, index: u64, value: u8) {
    write_u8(va + index, value)
}

/// 把 `va` 起 `len` 字节当作独占可变切片。
///
/// 契约：`[va, va+len)` 已映射、可写，且调用方在借用期间独占该范围（不允许仍有其他
/// 共享引用或并行访问）。`'static` 是穿透映射的既有约定，不是内存所有权。
#[inline]
pub fn bytes_mut_at(va: u64, len: usize) -> &'static mut [u8] {
    // SAFETY: 见函数契约——调用方保证映射、可写性与独占性。
    unsafe { core::slice::from_raw_parts_mut(va as *mut u8, len) }
}
