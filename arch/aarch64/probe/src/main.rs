#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

use prima_aarch64_abi::*;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    sys_exit(101);
}

#[inline(always)]
fn syscall(num: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> u64 {
    let mut ret = a0;
    // SAFETY: EL0 经 svc #0 进入本内核；内核恢复除 x0 外的全部通用寄存器。
    unsafe {
        asm!(
            "svc #0",
            in("x8") num,
            inout("x0") ret,
            in("x1") a1,
            in("x2") a2,
            in("x3") a3,
            in("x4") a4,
            in("x5") a5,
            options(nostack),
        );
    }
    ret
}

#[inline(always)]
fn sys0(num: u64) -> u64 {
    syscall(num, 0, 0, 0, 0, 0, 0)
}

fn report(case: u32, value: i64) {
    let _ = syscall(SYS_A64_REPORT, u64::from(case), value as u64, 0, 0, 0, 0);
}

fn sys_exit(code: u64) -> ! {
    let _ = syscall(SYS_PROCESS_EXIT, code, 0, 0, 0, 0, 0);
    loop {
        // 内核不会返回；保底自旋。
        core::hint::spin_loop();
    }
}

fn norm(raw: u64) -> i64 {
    let value = raw as i64;
    if value >= 0 { 0 } else { value }
}

fn derive(handle: u64, rights: u64) -> u64 {
    syscall(SYS_CAP_DERIVE, handle, rights, 0, 0, 0, 0)
}

fn create_seg(pages: u64, access: u64) -> u64 {
    syscall(SYS_MEMSEG_CREATE, pages, access, 0, 0, 0, 0)
}

fn map_seg(seg: u64, task: u64, offset: u64, base: u64, pages: u64, access: u64) -> u64 {
    syscall(SYS_MEMSEG_MAP, seg, task, offset, base, pages, access)
}

fn unmap_seg(task: u64, base: u64, pages: u64) -> u64 {
    syscall(SYS_MEMSEG_UNMAP, task, base, pages, 0, 0, 0)
}

fn send_msg(receiver: u64, cap: u64, payload: u64) -> u64 {
    syscall(SYS_SEND, receiver, cap, payload, 0, 0, 0)
}

/// EL0 读写已映射用户页（本探针用于验证真实用户映射生效）。
fn read_user_u64(addr: u64) -> u64 {
    // SAFETY: 仅在本探针预期已由内核映射的测试 VA 上调用。
    unsafe { core::ptr::read_volatile(addr as *const u64) }
}

fn write_user_u64(addr: u64, value: u64) {
    // SAFETY: 仅在本探针预期已由内核映射的测试 VA 上调用。
    unsafe { core::ptr::write_volatile(addr as *mut u64, value) };
}

fn role_init(self_cap: u64) -> ! {
    report(CASE_TASK_ID_INIT, sys0(SYS_TASK_ID) as i64);
    report(CASE_ECHO, syscall(SYS_ECHO, ECHO_ARG, 0, 0, 0, 0, 0) as i64);

    let unavailable = sys0(SYS_MONO_NOW_NS) as i64 == MONO_NOT_ENABLED;
    let enabled = sys0(SYS_TIME_ENABLE) == 0;
    let start = sys0(SYS_MONO_NOW_NS);
    let end = start.saturating_add(1_000_001);
    let ok = unavailable
        && enabled
        && start <= i64::MAX as u64
        && syscall(SYS_WAIT_UNTIL_NS, end, 0, 0, 0, 0, 0) == 1
        && sys0(SYS_TIME_ENABLE) == 0
        && (end..=i64::MAX as u64).contains(&sys0(SYS_MONO_NOW_NS))
        && syscall(SYS_WAIT_UNTIL_NS, 0, 0, 0, 0, 0, 0) == 1
        && syscall(SYS_WAIT_UNTIL_NS, u64::MAX, 0, 0, 0, 0, 0) as i64 == WAIT_DEADLINE_OUT_OF_RANGE;
    report(CASE_MONO_NS, if ok { 0 } else { -1 });

    // 非法调用号：保留 0 → EINVAL；未登记 999 → ENOSYS。
    report(CASE_SYS_ZERO, syscall(0, 0, 0, 0, 0, 0, 0) as i64);
    report(CASE_SYS_UNKNOWN, syscall(999, 0, 0, 0, 0, 0, 0) as i64);

    // ---- 能力派生/撤销树 ----
    let d1 = derive(self_cap, TASK_RIGHTS);
    report(CASE_CAP_DERIVE_OK, norm(d1));
    let d_limited = derive(d1, RIGHT_DERIVE | RIGHT_TASK_SEND);
    report(CASE_CAP_DERIVE_SUBSET_OK, norm(d_limited));
    let escalate = derive(d_limited, RIGHT_TASK_DESTROY);
    report(CASE_CAP_DERIVE_ESCALATE, escalate as i64);
    let wrong_type = derive(self_cap, RIGHT_SEG_MAP_R);
    report(CASE_CAP_DERIVE_WRONG_TYPE, wrong_type as i64);
    let zero = derive(self_cap, 0);
    report(CASE_CAP_DERIVE_ZERO, zero as i64);
    let grandchild = derive(d1, RIGHT_DERIVE | RIGHT_TASK_SEND);
    report(
        CASE_CAP_DROP_TREE,
        syscall(SYS_CAP_DROP, d1, 0, 0, 0, 0, 0) as i64,
    );
    let parent_use = derive(d_limited, RIGHT_DERIVE);
    report(CASE_CAP_PARENT_DROPPED, parent_use as i64);
    let child_use = derive(grandchild, RIGHT_DERIVE);
    report(CASE_CAP_CHILD_REVOKED, child_use as i64);
    let drop_again = syscall(SYS_CAP_DROP, d1, 0, 0, 0, 0, 0);
    report(CASE_CAP_DROP_TWICE, drop_again as i64);
    let survive = derive(self_cap, RIGHT_DERIVE);
    report(CASE_CAP_ROOT_SURVIVES, norm(survive));

    // ---- Segment 创建、映射、读写、越权与销毁 ----
    let seg1 = create_seg(2, ACCESS_RW);
    report(CASE_MEM_CREATE_OK, norm(seg1));
    report(CASE_MEM_CREATE_ZERO, create_seg(0, ACCESS_RW) as i64);
    report(CASE_MEM_CREATE_BAD_ACCESS, create_seg(1, 0) as i64);
    report(
        CASE_MEM_MAP_OK,
        map_seg(seg1, self_cap, 0, TEST_VA0, 2, ACCESS_RW) as i64,
    );
    write_user_u64(TEST_VA0, MEM_PAGE0_VALUE);
    write_user_u64(TEST_VA0 + 4096, MEM_PAGE1_VALUE);
    report(CASE_MEM_READ_PAGE0, read_user_u64(TEST_VA0) as i64);
    report(CASE_MEM_READ_PAGE1, read_user_u64(TEST_VA0 + 4096) as i64);
    report(
        CASE_MEM_MAP_OVERLAP,
        map_seg(seg1, self_cap, 0, TEST_VA0, 1, ACCESS_RW) as i64,
    );
    report(
        CASE_MEM_MAP_UNALIGNED,
        map_seg(seg1, self_cap, 0, TEST_VA0 + 1, 1, ACCESS_RW) as i64,
    );
    report(
        CASE_MEM_MAP_OOB,
        map_seg(seg1, self_cap, 2, TEST_VA1, 1, ACCESS_RW) as i64,
    );

    let seg_ro = create_seg(1, ACCESS_R);
    report(
        CASE_MEM_RO_MAP_OK,
        map_seg(seg_ro, self_cap, 0, TEST_VA_RO, 1, ACCESS_R) as i64,
    );
    report(
        CASE_MEM_MAP_RO_DENIED,
        map_seg(seg_ro, self_cap, 0, TEST_VA_RO_UNUSED, 1, ACCESS_W) as i64,
    );
    let seg_ro_nomap = derive(seg_ro, RIGHT_DERIVE);
    report(
        CASE_MEM_RO_DERIVE_NOMAP,
        map_seg(seg_ro_nomap, self_cap, 0, TEST_VA_RO_UNUSED, 1, ACCESS_R) as i64,
    );
    report(
        CASE_MEM_DESTROY_MAPPED,
        syscall(SYS_MEMSEG_DESTROY, seg_ro, 0, 0, 0, 0, 0) as i64,
    );
    report(
        CASE_MEM_RO_UNMAP_OK,
        unmap_seg(self_cap, TEST_VA_RO, 1) as i64,
    );
    report(
        CASE_MEM_RO_DESTROY_OK,
        syscall(SYS_MEMSEG_DESTROY, seg_ro, 0, 0, 0, 0, 0) as i64,
    );
    report(
        CASE_MEM_SEG_DEAD_MAP,
        map_seg(seg_ro, self_cap, 0, TEST_VA_RO_UNUSED, 1, ACCESS_R) as i64,
    );
    report(
        CASE_MEM_SEG_DEAD_DESTROY,
        syscall(SYS_MEMSEG_DESTROY, seg_ro_nomap, 0, 0, 0, 0, 0) as i64,
    );
    report(CASE_MEM_UNMAP_OK, unmap_seg(self_cap, TEST_VA0, 2) as i64);
    report(
        CASE_MEM_UNMAP_AGAIN,
        unmap_seg(self_cap, TEST_VA0, 2) as i64,
    );
    report(
        CASE_MEM_DESTROY_OK,
        syscall(SYS_MEMSEG_DESTROY, seg1, 0, 0, 0, 0, 0) as i64,
    );

    // ---- 跨域内存隔离与用户态故障隔离 ----
    let seg2 = create_seg(1, ACCESS_RW);
    let map2 = map_seg(seg2, self_cap, 0, TEST_VA0, 1, ACCESS_RW);
    write_user_u64(TEST_VA0, SECRET_VALUE);
    report(CASE_MEM_SECRET_READ, read_user_u64(TEST_VA0) as i64);
    let fault_child = syscall(SYS_TASK_CREATE, ROLE_FAULT, 0, 0, 0, 0, 0);
    report(CASE_TASK_SPAWN_FAULT, norm(fault_child));
    let _ = map2;
    let _ = sys0(SYS_YIELD);
    report(CASE_MEM_ISOLATION_SECRET, read_user_u64(TEST_VA0) as i64);
    report(CASE_MEM_NEIGHBOR_PROGRESS, 0);
    let unmap2 = unmap_seg(self_cap, TEST_VA0, 1);
    let destroy2 = syscall(SYS_MEMSEG_DESTROY, seg2, 0, 0, 0, 0, 0);
    let cleanup = if unmap2 == 0 && destroy2 == 0 {
        0
    } else if unmap2 != 0 {
        unmap2 as i64
    } else {
        destroy2 as i64
    };
    report(CASE_MEM_ISOLATION_CLEANUP, cleanup);

    // ---- IPC：授权、阻塞/唤醒与跨 owner 句柄拒绝 ----
    let ipc_cap = syscall(SYS_TASK_CREATE, ROLE_IPC_RECV, 0, 0, 0, 0, 0);
    report(CASE_TASK_SPAWN_IPC, norm(ipc_cap));
    let peer = syscall(SYS_TASK_INFO, 4, ipc_cap, 0, 0, 0, 0);
    report(CASE_IPC_PEER_ID, peer as i64);
    let no_send = derive(ipc_cap, RIGHT_DERIVE | RIGHT_TASK_DESTROY);
    report(
        CASE_IPC_SEND_NO_RIGHT,
        send_msg(peer, no_send, IPC_PAYLOAD) as i64,
    );
    report(
        CASE_IPC_SEND_WRONG_RECEIVER,
        send_msg(peer.wrapping_add(1), ipc_cap, IPC_PAYLOAD) as i64,
    );
    report(
        CASE_IPC_SEND_OK,
        send_msg(peer, ipc_cap, IPC_PAYLOAD) as i64,
    );
    let _ = sys0(SYS_YIELD);
    report(CASE_IPC_BLOCKED_PARENT_PROGRESS, 0);
    report(CASE_IPC_SEND2_OK, send_msg(peer, ipc_cap, self_cap) as i64);
    let _ = sys0(SYS_YIELD);
    report(CASE_IPC_PARENT_AFTER_WAKE, 0);

    // ---- 调度：定时器抢占忙循环任务与任务销毁 ----
    let spin_cap = syscall(SYS_TASK_CREATE, ROLE_SPIN, 0, 0, 0, 0, 0);
    report(CASE_TASK_SPAWN_SPIN, norm(spin_cap));
    let _ = sys0(SYS_YIELD);
    report(CASE_SCHED_PREEMPT_PROGRESS, 0);
    report(
        CASE_SCHED_TASK_DESTROY,
        syscall(SYS_TASK_DESTROY, spin_cap, 0, 0, 0, 0, 0) as i64,
    );
    report(
        CASE_SCHED_TASK_CAP_DEAD,
        syscall(SYS_TASK_INFO, 4, spin_cap, 0, 0, 0, 0) as i64,
    );

    // ---- 任务退出清理 ----
    let exit_cap = syscall(SYS_TASK_CREATE, ROLE_EXIT, 0, 0, 0, 0, 0);
    report(CASE_TASK_SPAWN_EXIT, norm(exit_cap));
    let _ = sys0(SYS_YIELD);
    report(
        CASE_EXIT_CHILD_CAP_DEAD,
        syscall(SYS_TASK_INFO, 4, exit_cap, 0, 0, 0, 0) as i64,
    );

    sys_exit(0);
}

fn role_ipc_recv() -> ! {
    let first = syscall(SYS_RECV, 0, 0, 0, 0, 0, 0);
    report(CASE_IPC_RECV_PAYLOAD, first as i64);
    let second = syscall(SYS_RECV, 0, 0, 0, 0, 0, 0);
    report(CASE_IPC_RECV2_GOT, i64::from(second != 0));
    let foreign = derive(second, RIGHT_DERIVE);
    report(CASE_CAP_WRONG_OWNER, foreign as i64);
    let empty = sys0(SYS_RECV_NONBLOCK);
    report(CASE_IPC_RECV_NONBLOCK_EMPTY, empty as i64);
    sys_exit(0);
}

fn role_spin() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

fn role_fault() -> ! {
    // 该 VA 仅在 init 任务的页表中映射；子任务访问应触发 EL0 翻译故障并由内核隔离。
    let _ = read_user_u64(TEST_VA0);
    sys_exit(102);
}

fn role_exit() -> ! {
    let id = sys0(SYS_TASK_ID);
    report(CASE_EXIT_CHILD_ALIVE, id as i64);
    sys_exit(0);
}

#[unsafe(no_mangle)]
pub extern "C" fn _start(role: u64, self_cap: u64) -> ! {
    match role {
        ROLE_INIT => role_init(self_cap),
        ROLE_IPC_RECV => role_ipc_recv(),
        ROLE_SPIN => role_spin(),
        ROLE_FAULT => role_fault(),
        ROLE_EXIT => role_exit(),
        _ => sys_exit(103),
    }
}
