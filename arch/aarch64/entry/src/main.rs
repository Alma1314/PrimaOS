#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! AArch64 内核镜像入口对象：只提供汇编引用的导出符号与 panic 处理，
//! 所有机制逻辑在零 `unsafe` 的 `prima-kernel-aarch64` 库中。

use core::panic::PanicInfo;

use prima_ostd_aarch64::boot::{self, TrapFrame};

#[unsafe(no_mangle)]
pub extern "C" fn prima_kernel_main() -> ! {
    prima_kernel_aarch64::boot_entry()
}

#[unsafe(no_mangle)]
pub extern "C" fn prima_a64_trap_dispatch(frame: &mut TrapFrame, kind: u64) -> *mut TrapFrame {
    prima_kernel_aarch64::trap_entry(frame, kind);
    frame as *mut TrapFrame
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    boot::serial_write_str("A64 PANIC: ");
    if let Some(location) = info.location() {
        boot::serial_write_str(location.file());
        boot::serial_write_str(":");
    }
    boot::serial_write_str("kernel panic\n");
    boot::semihosting_exit(1)
}
