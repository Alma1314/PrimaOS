#![forbid(unsafe_code)]

//! Host-side boot inputs. The native init image is currently x86_64 only.
pub use prima_x86_64_init::{
    Manifest, USER_CODE_LEN, USER_CODE_VA, USER_CODE2_VA, USER_Y_VA, generate, generate_smp, rights,
};

#[cfg(feature = "rootfs")]
pub mod rootfs;
