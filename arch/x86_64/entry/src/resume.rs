//! 切片 D 的恢复落点与收尾（二进制 crate 模块）。
//!
//! `protocol`/`serial`/`qemu` 都属于二进制 crate，lib 无法访问，故"恢复后要做
//! 什么"必须放在这里。流程：`run_and_exit` 取 `idt` 捕获的 #PF 现场帧，改写成
//! 指向框架恢复落点、指向专用恢复栈、带两个哨兵寄存器的帧，经
//! `prima_x86_64_kernel::exc::resume` 真实 `iretq` 进去；框架落点把实测寄存器/栈/RFLAGS 记入静态，
//! 再经注册的 `after_resume` 上报证据并退出 QEMU。
//!
//! **边界：** 这不是抽象模型的 `exc_resume`（无 capability/subscription/pending/
//! `TaskResumed` audit/`Faulted→Ready`），也不恢复被捕现场本身（RIP/RSP 被改写为
//! landing/恢复栈）。它是 ring0 低层跳板，用来实证"验证一帧后真实恢复"。
//!
//! 切片 AH 后，裸落点与它触碰的静态已下沉 [`prima_x86_64_ostd::entry`]；本模块只保留恢复栈、
//! 落点注册与收尾逻辑，不含任何 `unsafe`。

use crate::protocol;
use crate::qemu;
use crate::serial;
use prima_x86_64_ostd::sync::StaticCell;

/// 恢复栈容量（16 KiB，`#[repr(align(16))]` 保证栈顶 16 对齐）。
const RESUME_STACK_SIZE: usize = 16 * 1024;

#[repr(align(16))]
struct ResumeStack(
    #[allow(dead_code)] // 只经 `as_ptr()` 取地址使用，从不按字段读取。
    [u8; RESUME_STACK_SIZE],
);

/// 专用恢复栈：切换 `rsp` 到这里，证明恢复真的换了栈（盲跳路径做不到）。
static RESUME_STACK: StaticCell<ResumeStack> = StaticCell::new(ResumeStack([0; RESUME_STACK_SIZE]));

/// SPEC-073：§12.10 帧验证所需的 `(landing, stack_bottom, stack_top)`。
#[cfg(not(feature = "sched-percpu-probe"))]
pub fn resume_target() -> (u64, u64, u64) {
    let (bottom, top) = stack_bounds();
    (prima_x86_64_ostd::entry::resume_landing_addr(), bottom, top)
}

/// 恢复栈的 `(下界, 上界)`；上界为 one-past-end、16 对齐。
fn stack_bounds() -> (u64, u64) {
    let base = RESUME_STACK.as_ptr() as u64;
    (base, base + RESUME_STACK_SIZE as u64)
}

/// 恢复后的收尾：核对四条车道、上报 `exc_resume_ready`、发出 `boot_complete`、退出。
///
/// 由框架裸落点经注册回调进入（不返回）；实测寄存器/栈/RFLAGS 从框架静态读取。
extern "C" fn after_resume() -> ! {
    let r12 = prima_x86_64_ostd::entry::seen_r12();
    let r13 = prima_x86_64_ostd::entry::seen_r13();
    let rsp = prima_x86_64_ostd::entry::seen_rsp();
    let rflags = prima_x86_64_ostd::entry::seen_rflags();
    let (_, top) = stack_bounds();

    let resumed = r12 == prima_x86_64_kernel::exc::RESUME_SENTINEL_A
        && r13 == prima_x86_64_kernel::exc::RESUME_SENTINEL_B;
    let rsp_ok = rsp == top;
    // 恢复帧把 ZF(bit 6) 置位；若 RFLAGS 未被 iretq 恢复则该位不会出现。
    let flags_ok = rflags & (1 << 6) != 0;

    // SPEC-082：Timer 见证——采集点必须在抢占阶段**之后**（`t1` 依赖 PIT tick 推进到期）。
    protocol::timer_ready(&prima_x86_64_kernel::syscall::timer_witness());
    protocol::audit_ready(&prima_x86_64_kernel::syscall::audit_witness());
    protocol::exc_resume_ready(r12, r13, resumed as u32, rsp_ok as u32, flags_ok as u32);
    match prima_x86_64_kernel::bootstrap::platform_segments_record() {
        Ok(record) => protocol::platform_segments_ready(&record),
        Err(_) => protocol::panic_event(),
    }
    match prima_x86_64_kernel::bootstrap::authority_record() {
        Ok(record) => protocol::authority_ready(&record),
        Err(_) => protocol::panic_event(),
    }
    match prima_x86_64_kernel::frames::witness() {
        Ok(witness) => protocol::frames_ready(&witness),
        Err(_) => protocol::panic_event(),
    }
    // SPEC-069：自建 CR3 见证——此刻内核正运行在**自建根**（或其克隆）上。
    match prima_x86_64_kernel::user::self_root_witness() {
        Some(witness) => protocol::self_root_ready(&witness),
        None => protocol::panic_event(),
    }
    // SPEC-070：Faulted 状态机见证（boot 期采集，此刻上报）。
    match prima_x86_64_kernel::bootstrap::fault_witness_record() {
        Some(witness) => protocol::fault_ready(&witness),
        None => protocol::panic_event(),
    }
    match prima_x86_64_kernel::bootstrap::task_state_audit() {
        Some(audit) => protocol::state_audit_ready(&audit),
        None => protocol::panic_event(),
    }
    match prima_x86_64_kernel::bootstrap::reclaim_witness_record() {
        Some(witness) => protocol::reclaim_ready(&witness),
        None => protocol::panic_event(),
    }
    match prima_x86_64_kernel::bootstrap::resume_witness_record() {
        Some(witness) => protocol::resume_ready(&witness),
        None => protocol::panic_event(),
    }
    #[cfg(feature = "smp-runtime")]
    protocol::smp_runtime_ready(&prima_x86_64_kernel::smp_runtime::witness());
    protocol::stage5_capacity_dump();
    protocol::boot_complete();
    protocol::user_fault_dump();
    serial::flush();
    qemu::exit(qemu::SUCCESS)
}

/// GS-1：受控 GS 探针的收尾——读取 ring3 探针回执，输出 `GS|...;PASS/FAIL` 后退出。
#[cfg(feature = "gs-probe")]
fn gs_probe_exit() -> ! {
    let witness = prima_x86_64_kernel::user::gs_probe_witness();
    protocol::gs_ready(&witness);
    serial::flush();
    qemu::exit(if witness.evidence_ok() {
        qemu::SUCCESS
    } else {
        qemu::PANIC
    })
}

/// 切片 G：用户任务以 `int3` 从 CPL3 陷入内核时的收尾回调（由 `idt` 调用，不返回）。
///
/// GS-1 受控探针镜像改走 [`gs_probe_exit`]（只校验 GS，不跑完整见证链）；默认镜像走完整链。
pub extern "C" fn user_trap_exit() -> ! {
    #[cfg(feature = "gs-probe")]
    {
        gs_probe_exit()
    }
    #[cfg(not(feature = "gs-probe"))]
    {
        user_trap_exit_default()
    }
}

/// 默认镜像的完整收尾链（`int3` 回调）。
///
/// 用户 COW 的 error code 在故障时已单独保存（后续驱动 #PF 可覆盖硬件槽）；据此构造
/// [`prima_x86_64_kernel::user::UserWitness`]、发出 `user_cow_ready`，随后继续切片 D 的帧恢复见证。
fn user_trap_exit_default() -> ! {
    let err = prima_x86_64_kernel::cow::user_cow_err()
        .unwrap_or_else(prima_x86_64_kernel::idt::last_fault_err);
    let witness = prima_x86_64_kernel::user::witness(err);
    protocol::user_cow_ready(&witness);
    let syscall = prima_x86_64_kernel::syscall::witness();
    protocol::syscall_ready(&syscall);
    let auth = prima_x86_64_kernel::syscall::auth_witness();
    protocol::syscall_auth_ready(&auth);
    let exc = prima_x86_64_kernel::syscall::exc_witness();
    protocol::exc_ready(&exc);
    let pending = prima_x86_64_kernel::syscall::pending_witness();
    protocol::exc_pending_ready(&pending);
    let fast = prima_x86_64_kernel::syscall::fast_witness();
    protocol::syscall_fast_ready(&fast);
    let multitask = prima_x86_64_kernel::syscall::mt_witness();
    protocol::multitask_ready(&multitask);
    let exc_wait = prima_x86_64_kernel::syscall::exc_wait_witness();
    protocol::exc_wait_ready(&exc_wait);
    protocol::handle_ready();
    let caps = prima_x86_64_kernel::syscall::cap_witness();
    protocol::cap_lifecycle_ready(&caps);
    let memseg = prima_x86_64_kernel::syscall::memseg_witness();
    protocol::memseg_ready(&memseg);
    let ipc = prima_x86_64_kernel::syscall::ipc_witness();
    protocol::ipc_ready(&ipc);
    let task = prima_x86_64_kernel::syscall::task_witness();
    protocol::task_ready(&task);
    // EXO-3M：服务语义事件不再由内核组装。保留原 seq 25–29 的空槽位，使后续事件
    // 字节不变；用户态证据以下面的原始 trace / Y 页 / 活句柄扫描输出。
    for _ in 0..5 {
        protocol::skip_event();
    }
    protocol::trace_bytes_dump(prima_x86_64_kernel::user::USER_HELLO_VA, 0);
    protocol::trace_bytes_dump(prima_x86_64_kernel::user::USER_HELLO2_VA, 1);
    protocol::stage5_task_capacity_dump();
    protocol::trace_live_handles_dump(prima_x86_64_kernel::user::USER_HELLO_VA, 0);
    protocol::trace_live_handles_dump(prima_x86_64_kernel::user::USER_HELLO2_VA, 1);
    protocol::y_bytes_dump(prima_x86_64_kernel::user::USER_Y_VA);
    protocol::page_live_handles_dump(prima_x86_64_kernel::user::USER_Y_VA);
    let namespace = prima_x86_64_kernel::syscall::ns_witness();
    protocol::namespace_ready(&namespace);
    // 切回内核根后 USER_Y_VA 不再映射，Timer/audit 回执须在 task 1 根下缓存（SPEC-082/083）。
    prima_x86_64_kernel::syscall::cache_timer_receipts();
    prima_x86_64_kernel::syscall::cache_audit_receipts();
    // 此后由 PIT 抢占轮转，收尾也由时钟触发。
    prima_x86_64_kernel::preempt::set_finish_handler(preempt_finish);
    prima_x86_64_kernel::preempt::run()
}

/// 切片 O 完成回调：上报时钟抢占见证，再走既有 `exc_resume` 收尾（不返回）。
fn preempt_finish() -> ! {
    // SPEC-082 / §10.3：在抢占收尾时一次推进累计 tick，清空 deadline ≤ now 的 Pending。
    // 逐 tick 投递会在中断上下文中唤醒任务、修改调度状态，并扰动 preempt_ready.mark* 见证。
    let _ = prima_x86_64_kernel::bootstrap::advance_time(prima_x86_64_kernel::preempt::ticks());
    let witness = prima_x86_64_kernel::preempt::witness();
    protocol::preempt_ready(&witness);
    run_and_exit()
}

/// 构造并校验一帧恢复帧，然后真实 `iretq` 进去（不返回）。
///
/// 帧的 RIP 指向框架恢复落点、RSP 指向恢复栈顶、CS/SS 为内核选择子、RFLAGS 仅置
/// FIXED+ZF、两个哨兵寄存器置为已知常量。若校验失败则按 panic 退出（不盲目恢复）。
pub fn run_and_exit() -> ! {
    // 落点回调须在跳转前注册（框架落点经该函数指针进入 after_resume）。
    prima_x86_64_ostd::entry::set_resume_handler(after_resume);

    let mut frame = prima_x86_64_kernel::idt::fault_frame();
    let (bottom, top) = stack_bounds();
    frame.rip = prima_x86_64_ostd::entry::resume_landing_addr();
    frame.rsp = top;
    frame.cs = prima_x86_64_kernel::exc::KERNEL_CS;
    frame.ss = prima_x86_64_kernel::exc::KERNEL_SS;
    frame.rflags = prima_x86_64_kernel::exc::KERNEL_RFLAGS_FIXED | (1 << 6);
    frame.r12 = prima_x86_64_kernel::exc::RESUME_SENTINEL_A;
    frame.r13 = prima_x86_64_kernel::exc::RESUME_SENTINEL_B;

    if prima_x86_64_kernel::exc::validate_for_kernel_resume(&frame, frame.rip, bottom, top).is_err()
    {
        protocol::panic_event();
        serial::flush();
        qemu::exit(qemu::PANIC)
    }

    // 帧活在本（boot）栈上；`resume` 不返回，故其地址在跳转期间始终有效。
    prima_x86_64_kernel::exc::resume(&frame)
}
