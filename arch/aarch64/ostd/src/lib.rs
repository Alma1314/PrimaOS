#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

//! 7-H AArch64 特权硬件层：唯一包含 `unsafe` 的 AArch64 crate。
//!
//! 上层 `prima-kernel-aarch64` 通过本 crate 的 safe API 完成 MMIO、异常入口、
//! MMU/TLB、GICv2 与通用定时器访问；本层不宣称 sound，前置条件写在各函数文档中。
//! 单核、中断在进入内核后屏蔽是调用方契约；`StaticCell` 不提供跨核锁语义。

pub mod boot;
pub mod mm;
pub mod sync;
