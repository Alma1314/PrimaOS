#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod gate;
pub mod handle;
pub mod namespace;
pub mod quota;
pub mod rights;
pub mod sched;
pub mod tlb;
