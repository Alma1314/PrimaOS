//! 穿透映射内存的 POD 访问原语（唯一允许 `unsafe` 的内存触面之一）。
//!
//! 内核里大量访问发生在"已由页表映射、但类型系统看不到"的地址上：页表项、用户帧、
//! IPC 缓冲、物理直映射区、静态帧缓冲。本模块把这些裸访问收敛为一组**安全** `fn`。
//!
//! **契约（所有访问器共同）**：`va` 必须已映射且对声明的长度可读/可写；由调用方保证
//! （内核侧由页表与帧归属不变量保证）。误用可产生 UB——本层**信任调用方**，不宣称 sound，
//! 与 `arch` 的取向一致。

use core::ptr;

/// 读 `va` 处的 u64。
///
/// 契约：`va`（8 字节）已映射且可读。
#[inline]
pub fn read_u64(va: u64) -> u64 {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可读。
    unsafe { ptr::read_volatile(va as *const u64) }
}

/// 写 `va` 处的 u64。
///
/// 契约：`va`（8 字节）已映射且可写。
#[inline]
pub fn write_u64(va: u64, value: u64) {
    // SAFETY: 见模块与函数契约——调用方保证 va 已映射可写。
    unsafe { ptr::write_volatile(va as *mut u64, value) }
}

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

/// 读 `va + index*8` 处的 u64（页表项等按索引寻址）。
#[inline]
pub fn read_u64_at(va: u64, index: u64) -> u64 {
    read_u64(va + index * 8)
}

/// 写 `va + index*8` 处的 u64。
#[inline]
pub fn write_u64_at(va: u64, index: u64, value: u64) {
    write_u64(va + index * 8, value)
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

/// 从 `va` 起清零 `len` 字节普通 RAM。
///
/// 契约：`[va, va+len)` 已映射、可写且不是 MMIO；调用方独占该内存。
#[inline]
pub fn fill_zero(va: u64, len: usize) {
    // SAFETY: 调用方保证整段普通 RAM 有效且独占；无需对每个 qword 做易失写入。
    unsafe { ptr::write_bytes(va as *mut u8, 0, len) }
}

/// Copy bytes into exclusively owned ordinary RAM (not MMIO).
///
/// Contract: the destination is mapped and writable for the entire slice, and
/// does not overlap the source. The caller keeps both mappings valid.
#[inline]
pub fn write_bytes(va: u64, bytes: &[u8]) {
    // SAFETY: the caller guarantees valid, disjoint RAM ranges and exclusive output.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), va as *mut u8, bytes.len()) }
}

// Preserve the existing path, with an enforced type boundary instead of a
// caller-only assertion that arbitrary T happens to have initialized bytes.
pub use crate::pod::bytes_of;

/// 把 `va` 起 `len` 字节当作只读切片。
///
/// 契约：`[va, va+len)` 已映射且可读。
#[inline]
pub fn bytes_at(va: u64, len: usize) -> &'static [u8] {
    // SAFETY: 见函数契约——调用方保证映射范围与只读性。
    unsafe { core::slice::from_raw_parts(va as *const u8, len) }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_bytes_preserves_unaligned_range_boundaries() {
        let mut destination = [0xa5; 4112];
        let source = core::array::from_fn::<_, 4097, _>(|i| (i % 251) as u8);
        let address = destination.as_mut_ptr() as u64 + 3;
        write_bytes(address, &source);
        write_bytes(address, &[]);
        assert_eq!(&destination[..3], &[0xa5; 3]);
        assert_eq!(&destination[3..4100], &source);
        assert_eq!(&destination[4100..], &[0xa5; 12]);
    }

    #[test]
    fn bytes_mut_at_round_trips_writes() {
        let mut buffer = [0u8; 16];
        let address = buffer.as_mut_ptr() as u64;
        let slice = bytes_mut_at(address, buffer.len());
        slice[3..7].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(&buffer[3..7], &[1, 2, 3, 4]);
        assert_eq!(bytes_at(address, buffer.len())[7], 0);
    }

    #[test]
    fn fill_zero_writes_requested_bytes() {
        let mut buffer = [0xaau64; 4];
        let va = buffer.as_mut_ptr() as u64;
        fill_zero(va + 1, 15);
        assert_eq!(buffer[0], 0xaa);
        assert_eq!(buffer[1], 0);
        assert_eq!(buffer[2..], [0xaa, 0xaa]);
    }

    #[test]
    fn read_write_u64_roundtrip() {
        let mut slot = 0u64;
        let va = (&mut slot) as *mut u64 as u64;
        write_u64(va, 0x1234_5678);
        assert_eq!(read_u64(va), 0x1234_5678);
    }

    #[test]
    fn indexed_access_uses_eight_byte_stride() {
        let mut table = [0u64; 3];
        let va = table.as_mut_ptr() as u64;
        write_u64_at(va, 2, 0x42);
        assert_eq!(read_u64_at(va, 2), 0x42);
        assert_eq!(table, [0, 0, 0x42]);
    }

    #[test]
    fn bytes_of_exposes_object_bytes() {
        let bytes = bytes_of(&0x1122_3344_5566_7788u64);
        assert_eq!(bytes.len(), 8);
    }

    #[test]
    fn u8_accessors_roundtrip() {
        let mut bytes = [0u8; 2];
        let va = bytes.as_mut_ptr() as u64;
        write_u8_at(va, 1, 0x5a);
        assert_eq!(read_u8_at(va, 1), 0x5a);
        assert_eq!(bytes, [0, 0x5a]);
    }
}
