#![no_std]
#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

//! 7-H AArch64 单核机制验证内核（EL1）——零 `unsafe`，硬件触面在
//! `prima-aarch64-ostd`。目标：同一 POSIR 契约下的能力隔离、Segment/页表内存、
//! 抢占调度与能力门控 IPC；仅覆盖
//! `docs/superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md`
//! 冻结的有界观察集，不是完整阶段 7 或 POSIX/Linux 兼容实现。

mod elf;
mod frames;
mod kernel;
mod paging;
mod report;

use prima_aarch64_ostd::boot::TrapFrame;

/// 入口对象调用：初始化平台、建立初始任务并进入 EL0。
pub fn boot_entry() -> ! {
    kernel::boot_start()
}

/// 入口对象在异常现场调用：处理 SVC/IRQ/用户故障并可能切换任务。
pub fn trap_entry(frame: &mut TrapFrame, kind: u64) {
    kernel::handle_trap(frame, kind);
}
