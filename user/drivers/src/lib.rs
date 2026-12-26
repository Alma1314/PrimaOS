#![no_std]
#![forbid(unsafe_code)]

//! Concrete PCI drivers for the native x86_64 service images.
#[cfg(target_arch = "x86_64")]
pub mod block;
#[cfg(target_arch = "x86_64")]
pub mod net;

#[cfg(target_arch = "x86_64")]
mod dma;
