//! 规范化观察输出（`A64|case|status=value`）。

use core::fmt::{self, Write};

use prima_aarch64_ostd::boot;

struct Writer;

impl fmt::Write for Writer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        boot::serial_write_str(s);
        Ok(())
    }
}

pub fn emit(case: u32, value: i64) {
    let name = prima_aarch64_abi::case_name(case).unwrap_or("unknown");
    let _ = writeln!(Writer, "A64|{}|status={}", name, value);
}

pub fn done(fail: u32) {
    let _ = writeln!(Writer, "A64DONE|fail={}", fail);
}
