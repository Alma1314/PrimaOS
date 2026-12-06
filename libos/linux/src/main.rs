#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![deny(unsafe_code)]

mod entry;

#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub extern "C" fn _start(a: u64, b: u64, c: u64, selection: u64, e: u64) -> ! {
    entry::run::<false>(a, b, c, selection, e)
}
