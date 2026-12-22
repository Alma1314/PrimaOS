//! AArch64 EL1 启动、异常入口与 sysreg/串口/GIC 操作。
//!
//! 目标平台：QEMU `virt`（GICv2、PL011、通用定时器），单核，镜像由 QEMU ELF
//! 装载到 0x4008_0000。异常入口在内核态被硬件屏蔽 IRQ；返回 EL0 时由
//! `spsr` 恢复（IRQ unmasked）。

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::mm::{read_u32, write_u8, write_u32};

const UART0: u64 = 0x0900_0000;
const GICD: u64 = 0x0800_0000;
const GICC: u64 = 0x0801_0000;
const TIMER_IRQ: u32 = 30;

static TICK_INTERVAL: AtomicU64 = AtomicU64::new(0);
static TIMER_HZ: AtomicU64 = AtomicU64::new(0);

/// 异常入口保存的 EL0/EL1 现场（与汇编偏移严格一致，272 字节）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TrapFrame {
    pub x: [u64; 31],
    pub sp_el0: u64,
    pub elr: u64,
    pub spsr: u64,
}

impl TrapFrame {
    pub const EMPTY: Self = Self {
        x: [0; 31],
        sp_el0: 0,
        elr: 0,
        spsr: 0,
    };
}

core::arch::global_asm!(
    r#"
.section .text.boot, "ax"
.globl _start
_start:
    mrs x0, CurrentEL
    lsr x0, x0, #2
    cmp x0, #2
    b.ne prima_el1_entry
    // QEMU 若以 EL2 启动，仅设置 HCR_EL2.RW 后降到 EL1h。
    mov x0, #(1 << 31)
    msr hcr_el2, x0
    mov x0, #0x3c5
    msr spsr_el2, x0
    adr x0, prima_el1_entry
    msr elr_el2, x0
    eret
prima_el1_entry:
    adrp x0, prima_a64_stack_top
    add x0, x0, :lo12:prima_a64_stack_top
    mov sp, x0
    adrp x1, __bss_start
    add x1, x1, :lo12:__bss_start
    adrp x2, __bss_end
    add x2, x2, :lo12:__bss_end
1:
    cmp x1, x2
    b.hs 2f
    str xzr, [x1], #8
    b 1b
2:
    bl prima_kernel_main
3:
    wfe
    b 3b

.section .bss.stack, "aw", @nobits
.balign 16
prima_a64_stack_bottom:
    .skip 65536
prima_a64_stack_top:

.section .text.vectors, "ax"
.balign 2048
.globl prima_a64_vectors
prima_a64_vectors:
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_el1_sync
    .balign 128
    b v_el1_irq
    .balign 128
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_el0_sync
    .balign 128
    b v_el0_irq
    .balign 128
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_bad
    .balign 128
    b v_bad

.section .text.stubs, "ax"
.macro SAVE_FRAME
    sub sp, sp, #272
    stp x0, x1, [sp, #0]
    stp x2, x3, [sp, #16]
    stp x4, x5, [sp, #32]
    stp x6, x7, [sp, #48]
    stp x8, x9, [sp, #64]
    stp x10, x11, [sp, #80]
    stp x12, x13, [sp, #96]
    stp x14, x15, [sp, #112]
    stp x16, x17, [sp, #128]
    stp x18, x19, [sp, #144]
    stp x20, x21, [sp, #160]
    stp x22, x23, [sp, #176]
    stp x24, x25, [sp, #192]
    stp x26, x27, [sp, #208]
    stp x28, x29, [sp, #224]
    str x30, [sp, #240]
    mrs x0, sp_el0
    str x0, [sp, #248]
    mrs x0, elr_el1
    str x0, [sp, #256]
    mrs x0, spsr_el1
    str x0, [sp, #264]
.endm

.macro TRAP_STUB name, kind
\name:
    SAVE_FRAME
    mov x0, sp
    mov x1, #\kind
    bl prima_a64_trap_dispatch
    b prima_restore_frame
.endm

TRAP_STUB v_bad, 4
TRAP_STUB v_el1_sync, 0
TRAP_STUB v_el1_irq, 1
TRAP_STUB v_el0_sync, 2
TRAP_STUB v_el0_irq, 3

.globl prima_restore_frame
prima_restore_frame:
    // x0 = 指向待恢复现场（内核栈上的 TrapFrame）。
    mov x16, x0
    adrp x17, prima_a64_stack_top
    add x17, x17, :lo12:prima_a64_stack_top
    mov sp, x17
    ldp x0, x1, [x16, #0]
    ldp x2, x3, [x16, #16]
    ldp x4, x5, [x16, #32]
    ldp x6, x7, [x16, #48]
    ldp x8, x9, [x16, #64]
    ldp x10, x11, [x16, #80]
    ldp x12, x13, [x16, #96]
    ldp x14, x15, [x16, #112]
    ldp x18, x19, [x16, #144]
    ldp x20, x21, [x16, #160]
    ldp x22, x23, [x16, #176]
    ldp x24, x25, [x16, #192]
    ldp x26, x27, [x16, #208]
    ldp x28, x29, [x16, #224]
    ldr x30, [x16, #240]
    ldr x17, [x16, #248]
    msr sp_el0, x17
    ldr x17, [x16, #256]
    msr elr_el1, x17
    ldr x17, [x16, #264]
    msr spsr_el1, x17
    ldr x17, [x16, #136]
    ldr x16, [x16, #128]
    eret
"#
);

/// 当前异常级别（1=EL1，2=EL2）。仅启动/诊断读取。
pub fn current_el() -> u64 {
    let value: u64;
    // SAFETY: 读取 CurrentEL 无内存或特权副作用。
    unsafe {
        asm!("mrs {}, CurrentEL", out(reg) value, options(nostack, preserves_flags));
    }
    value >> 2
}

/// 装载 VBAR_EL1（2 KiB 对齐向量表）。
pub fn install_vectors() {
    unsafe extern "C" {
        static prima_a64_vectors: u8;
    }
    // SAFETY: 向量表由本 crate 的 global_asm 提供且 2 KiB 对齐。
    let base = unsafe { &prima_a64_vectors as *const u8 as u64 };
    // SAFETY: 写 VBAR_EL1 后 isb 同步取指上下文。
    unsafe {
        asm!("msr vbar_el1, {}", "isb", in(reg) base, options(nostack));
    }
}

/// 读取 ELR_EL1（异常返回地址）。
pub fn read_esr_el1() -> u64 {
    let value: u64;
    // SAFETY: 只读系统寄存器。
    unsafe {
        asm!("mrs {}, esr_el1", out(reg) value, options(nostack, preserves_flags));
    }
    value
}

/// 读取 FAR_EL1（故障地址）。
pub fn read_far_el1() -> u64 {
    let value: u64;
    // SAFETY: 只读系统寄存器。
    unsafe {
        asm!("mrs {}, far_el1", out(reg) value, options(nostack, preserves_flags));
    }
    value
}

/// 建立 4 KiB 粒度、39 位 VA 的 EL1 翻译配置并开启 MMU。
///
/// 契约：`root` 指向已按本模块约定填写的 L1 页表物理基址（身份映射）。
pub fn enable_mmu(root: u64) {
    let mair: u64 = 0x0000_0000_0000_ff00; // attr0=Device nGnRnE, attr1=Normal WBWA
    let tcr: u64 = 25
        | (1 << 23) // EPD1：禁用 TTBR1 walks
        | (0b01 << 8) // IRGN0 WBWA
        | (0b01 << 10) // ORGN0 WBWA
        | (0b11 << 12) // SH0 inner shareable
        | (0b010 << 32); // IPS 40-bit
    // SAFETY: 以下为 EL1 系统寄存器写入；调用方保证页表根已准备且代码/栈在身份映射内。
    unsafe {
        asm!(
            "msr mair_el1, {mair}",
            "msr tcr_el1, {tcr}",
            "msr ttbr0_el1, {root}",
            "dsb ish",
            "isb",
            mair = in(reg) mair,
            tcr = in(reg) tcr,
            root = in(reg) root,
            options(nostack),
        );
        let mut sctlr: u64;
        asm!("mrs {}, sctlr_el1", out(reg) sctlr, options(nostack, preserves_flags));
        sctlr |= (1 << 0) | (1 << 2) | (1 << 12);
        asm!(
            "msr sctlr_el1, {}",
            "isb",
            in(reg) sctlr,
            options(nostack),
        );
    }
}

/// 切换 TTBR0 并失效全部 EL1 TLB 项（单核、ASID=0）。
pub fn switch_ttbr0(root: u64) {
    // SAFETY: 新根必须复刻内核身份映射；调用方保证当前代码/栈/调用方结构仍可达。
    unsafe {
        asm!(
            "dsb ishst",
            "msr ttbr0_el1, {root}",
            "isb",
            "tlbi vmalle1",
            "dsb ish",
            "isb",
            root = in(reg) root,
            options(nostack),
        );
    }
}

/// 失效本核全部 EL1 TLB 项（页表映射/解除映射后调用）。
pub fn tlbi_all() {
    // SAFETY: 单核下刷新缓存无内存别名；需要 dsb/isb 完成顺序。
    unsafe {
        asm!(
            "dsb ishst",
            "tlbi vmalle1",
            "dsb ish",
            "isb",
            options(nostack)
        );
    }
}

/// 首次进入或切换到指定用户现场（从静态 TrapFrame 恢复并 `eret` 到 EL0）。
///
/// 契约：`frame` 指向有效、16 字节对齐语义内的 `TrapFrame`（内核静态/任务结构），
/// 且新根页表已含内核身份映射；恢复过程把 SP_EL1 重置到内核启动栈顶。
pub fn enter_frame(frame: *const TrapFrame) -> ! {
    // SAFETY: 见函数契约；跳转到本模块汇编的恢复路径，x0 为现场指针。
    unsafe {
        asm!(
            "mov x0, {}",
            "b prima_restore_frame",
            in(reg) frame,
            options(noreturn),
        );
    }
}

/// 等待一次中断（当前 EL 且中断未屏蔽时）。
pub fn wfi() {
    // SAFETY: CPL1 下合法休眠指令。
    unsafe {
        asm!("wfi", options(nomem, nostack));
    }
}

/// 通过 ARM 半主机退出 QEMU（仅 QEMU 验收使用）。
pub fn semihosting_exit(code: u64) -> ! {
    let reason: u64 = if code == 0 { 0x20026 } else { 0x20023 };
    // SAFETY: hlt #0xF000 触发半主机调用；QEMU 由 `-semihosting-config` 接管且不返回。
    unsafe {
        asm!(
            "hlt #0xF000",
            in("x0") 0x18u64,
            in("x1") reason,
            options(noreturn),
        );
    }
}

// ---- PL011 串口 ----

pub fn serial_init() {
    write_u32(UART0 + 0x30, 0); // UARTCR=0
    write_u32(UART0 + 0x2c, 0x70); // LCR_H: 8N1 + FIFO
    write_u32(UART0 + 0x38, 0); // IMSC=0
    write_u32(UART0 + 0x30, 0x301); // UARTEN | TXE
}

pub fn serial_putc(byte: u8) {
    let mut spins = 0u32;
    while read_u32(UART0 + 0x18) & (1 << 5) != 0 && spins < 1_000_000 {
        spins += 1;
    }
    write_u8(UART0, byte);
}

pub fn serial_write_str(text: &str) {
    for byte in text.bytes() {
        serial_putc(byte);
    }
}

// ---- GICv2 + 通用定时器 ----

/// 初始化 GICv2（distributor + CPU interface）与 2 ms 周期物理定时器。
pub fn timer_init() {
    write_u32(GICD, 0);
    write_u32(GICD + 0x100, 1 << TIMER_IRQ); // ISENABLER0: PPI timer 30
    write_u32(GICC + 0x004, 0xff); // PMR
    write_u32(GICC, 0x1); // CTLR enable
    write_u32(GICD, 1);

    let freq: u64;
    // SAFETY: 读取 CNTFRQ_EL0 只读系统寄存器。
    unsafe {
        asm!("mrs {}, cntfrq_el0", out(reg) freq, options(nostack, preserves_flags));
    }
    let hz = if freq == 0 { 62_500_000 } else { freq };
    TIMER_HZ.store(hz, Ordering::Relaxed);
    let interval = (hz / 50).max(1000);
    TICK_INTERVAL.store(interval, Ordering::Relaxed);
    timer_disable();
}

pub fn timer_hz() -> u64 {
    TIMER_HZ.load(Ordering::Relaxed)
}

pub fn timer_rearm() {
    let interval = TICK_INTERVAL.load(Ordering::Relaxed);
    // SAFETY: EL1 物理定时器寄存器；ENABLE=1、IMASK=0。
    unsafe {
        asm!(
            "msr cntp_tval_el0, {interval}",
            "mov x9, #1",
            "msr cntp_ctl_el0, x9",
            interval = in(reg) interval,
            options(nostack),
        );
    }
}

/// 仅在调度抢占探针阶段启动定时器（普通序列期间不产生周期中断）。
pub fn timer_start() {
    timer_rearm();
}

/// 关闭物理定时器比较中断。
pub fn timer_disable() {
    // SAFETY: EL1 物理定时器控制寄存器；写入 0 关闭 ENABLE/IMASK=0。
    unsafe {
        asm!("msr cntp_ctl_el0, xzr", options(nostack));
    }
}

/// 应答最高优先级中断，返回 INTID。
pub fn gic_ack() -> u32 {
    read_u32(GICC + 0x00c)
}

/// 结束中断。
pub fn gic_eoi(intid: u32) {
    if intid < 1020 {
        write_u32(GICC + 0x010, intid);
    }
}

/// 定时器 PPI 在 QEMU virt/GICv2 上的 INTID。
pub const TIMER_INTID: u32 = TIMER_IRQ;
