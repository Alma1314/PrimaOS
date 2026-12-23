#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
#![cfg(target_arch = "x86_64")]

/// 触发一次写只读页的 page fault：向 `addr` 写入，若该页 present 但只读则 #PF。
///
/// 故障指令固定为 `mov qword ptr [rax], rax`（`48 89 00`，3 字节），与上层的
/// `FAULT_SKIP_LEN` 成对。写故障的 error code 为 `P|W`（0x3）。
///
/// 契约：`addr` 必须可访问或按预期故障；本函数不捕获异常本身。
pub fn trigger_page_fault_write(addr: u64) {
    // SAFETY: 见函数契约——故意触发缺页，由已装载的 #PF 入口接管。
    unsafe {
        core::arch::asm!(
            "mov qword ptr [rax], rax",
            inout("rax") addr => _,
            options(nostack, preserves_flags)
        );
    }
}
