#![no_std]
#![forbid(unsafe_code)]

//! 原生服务的可 host 验证逻辑；ring3 入口与 I/O 留在各二进制中。
pub mod staging;
pub mod startup;

pub mod console;
pub mod file_ops;
pub mod network;
pub mod proxy;
pub mod sessions;

pub mod domain_probe;

/// DG-7-1b：真实 QEMU 内的授权 PCI 枚举探针（专用 `pci-probe` 构建）。
#[cfg(feature = "pci-probe")]
pub mod pci_probe;

/// DRV-3a：真实 QEMU 内的最小 virtio-blk 只读探针（专用 `blk-probe` 构建）。
#[cfg(feature = "blk-probe")]
pub mod blk_probe;
