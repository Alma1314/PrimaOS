#![no_std]
#![forbid(unsafe_code)]

//! 7-H 有界 AArch64 机制验证 ABI：与 `prima-abi` 的调用号/权限/错误编码保持
//! 可复核对应，但不把本地探针专用的诊断调用当成冻结的跨平台 ABI。

// ---- syscall 调用号（与 prima-abi 相同号段；本地扩展见下） ----
pub const SYS_TIME_ENABLE: u64 = 39;
pub const SYS_MONO_NOW_NS: u64 = 103;
pub const SYS_WAIT_UNTIL_NS: u64 = 104;
pub const SYS_ECHO: u64 = 1;
pub const SYS_TASK_ID: u64 = 7;
pub const SYS_YIELD: u64 = 8;
pub const SYS_CAP_DERIVE: u64 = 11;
pub const SYS_CAP_DROP: u64 = 12;
pub const SYS_MEMSEG_CREATE: u64 = 13;
pub const SYS_MEMSEG_MAP: u64 = 14;
pub const SYS_MEMSEG_UNMAP: u64 = 15;
pub const SYS_MEMSEG_DESTROY: u64 = 16;
pub const SYS_SEND: u64 = 17;
pub const SYS_RECV: u64 = 18;
pub const SYS_TASK_CREATE: u64 = 19;
pub const SYS_TASK_DESTROY: u64 = 20;
pub const SYS_PROCESS_EXIT: u64 = 54;
pub const SYS_TASK_INFO: u64 = 63;
pub const SYS_RECV_NONBLOCK: u64 = 101;
/// 7-H 本地探针诊断调用：仅用于把观察值交给内核规范化为 `A64|<case>` 行。
pub const SYS_A64_REPORT: u64 = 1001;

// ---- 共享错误编码（负 errno 二补码，与既有内核一致） ----
pub const ENOENT: i64 = -2;
pub const EAGAIN: i64 = -11;
pub const EACCES: i64 = -13;
pub const EFAULT: i64 = -14;
pub const EINVAL: i64 = -22;
pub const ENOSPC: i64 = -28;
pub const ENOSYS: i64 = -38;

/// Expected negative results of the bounded monotonic clock witness.
pub const MONO_NOT_ENABLED: i64 = EAGAIN;
pub const WAIT_DEADLINE_OUT_OF_RANGE: i64 = EINVAL;

pub const fn encode_errno(errno: i64) -> u64 {
    errno as u64
}

pub const fn as_errno(raw: u64) -> i64 {
    raw as i64
}

// ---- 权限位（与 kernel/src/rights.rs 位序一致） ----
pub const RIGHT_DERIVE: u64 = 1 << 0;
pub const RIGHT_SEG_MAP_R: u64 = 1 << 1;
pub const RIGHT_SEG_MAP_W: u64 = 1 << 2;
pub const RIGHT_SEG_MAP_X: u64 = 1 << 3;
pub const RIGHT_SEG_DESTROY: u64 = 1 << 4;
pub const RIGHT_TASK_SEND: u64 = 1 << 5;
pub const RIGHT_TASK_MANAGE_VSPACE: u64 = 1 << 6;
pub const RIGHT_TASK_DESTROY: u64 = 1 << 7;

pub const TASK_RIGHTS: u64 =
    RIGHT_DERIVE | RIGHT_TASK_SEND | RIGHT_TASK_MANAGE_VSPACE | RIGHT_TASK_DESTROY;
pub const SEGMENT_RIGHTS: u64 =
    RIGHT_DERIVE | RIGHT_SEG_MAP_R | RIGHT_SEG_MAP_W | RIGHT_SEG_MAP_X | RIGHT_SEG_DESTROY;

/// Segment 创建/映射的访问位（与 Right 位相同）。
pub const ACCESS_R: u64 = RIGHT_SEG_MAP_R;
pub const ACCESS_W: u64 = RIGHT_SEG_MAP_W;
pub const ACCESS_X: u64 = RIGHT_SEG_MAP_X;
pub const ACCESS_RW: u64 = ACCESS_R | ACCESS_W;
pub const ACCESS_ALL: u64 = ACCESS_R | ACCESS_W | ACCESS_X;

// ---- 用户态/内核共享布局与探针参数 ----
pub const USER_BASE: u64 = 0x8000_0000;
pub const USER_END: u64 = 0xC000_0000;
pub const USER_STACK_BASE: u64 = 0x8E00_0000;
pub const USER_STACK_PAGES: u64 = 4;
pub const USER_STACK_TOP: u64 = USER_STACK_BASE + USER_STACK_PAGES * 4096;
pub const TEST_VA0: u64 = 0x9000_0000;
pub const TEST_VA1: u64 = 0x9010_0000;
pub const TEST_VA_RO: u64 = 0x9020_0000;
pub const TEST_VA_RO_UNUSED: u64 = 0x9030_0000;

pub const ECHO_ARG: u64 = 0x1234;
pub const ECHO_MASK: u64 = 0xFFFF_0000_FFFF_0000;

pub const ROLE_INIT: u64 = 0;
pub const ROLE_IPC_RECV: u64 = 1;
pub const ROLE_SPIN: u64 = 2;
pub const ROLE_FAULT: u64 = 3;
pub const ROLE_EXIT: u64 = 6;

pub const IPC_PAYLOAD: u64 = 0x1234_5678;
pub const MEM_PAGE0_VALUE: u64 = 0x1122_3344;
pub const MEM_PAGE1_VALUE: u64 = 0x5566_7788;
pub const SECRET_VALUE: u64 = 0x1234_ABCD;

// ---- 观察用例编号与冻结名称 ----
pub const CASE_BOOT: u32 = 1;
pub const CASE_MONO_NS: u32 = 62;
pub const CASE_ECHO: u32 = 2;
pub const CASE_TASK_ID_INIT: u32 = 3;
pub const CASE_CAP_DERIVE_OK: u32 = 4;
pub const CASE_CAP_DERIVE_SUBSET_OK: u32 = 5;
pub const CASE_CAP_DERIVE_ESCALATE: u32 = 6;
pub const CASE_CAP_DERIVE_WRONG_TYPE: u32 = 7;
pub const CASE_CAP_DERIVE_ZERO: u32 = 8;
pub const CASE_CAP_DROP_TREE: u32 = 9;
pub const CASE_CAP_PARENT_DROPPED: u32 = 10;
pub const CASE_CAP_CHILD_REVOKED: u32 = 11;
pub const CASE_CAP_DROP_TWICE: u32 = 12;
pub const CASE_CAP_ROOT_SURVIVES: u32 = 13;
pub const CASE_CAP_WRONG_OWNER: u32 = 14;
pub const CASE_MEM_CREATE_OK: u32 = 15;
pub const CASE_MEM_CREATE_ZERO: u32 = 16;
pub const CASE_MEM_CREATE_BAD_ACCESS: u32 = 17;
pub const CASE_MEM_MAP_OK: u32 = 18;
pub const CASE_MEM_MAP_OVERLAP: u32 = 19;
pub const CASE_MEM_MAP_UNALIGNED: u32 = 20;
pub const CASE_MEM_MAP_OOB: u32 = 21;
pub const CASE_MEM_MAP_RO_DENIED: u32 = 22;
pub const CASE_MEM_READ_PAGE0: u32 = 23;
pub const CASE_MEM_READ_PAGE1: u32 = 24;
pub const CASE_MEM_UNMAP_OK: u32 = 25;
pub const CASE_MEM_UNMAP_AGAIN: u32 = 26;
pub const CASE_MEM_RO_MAP_OK: u32 = 27;
pub const CASE_MEM_RO_DERIVE_NOMAP: u32 = 28;
pub const CASE_MEM_DESTROY_MAPPED: u32 = 29;
pub const CASE_MEM_RO_UNMAP_OK: u32 = 30;
pub const CASE_MEM_RO_DESTROY_OK: u32 = 31;
pub const CASE_MEM_SEG_DEAD_MAP: u32 = 32;
pub const CASE_MEM_SEG_DEAD_DESTROY: u32 = 33;
pub const CASE_MEM_DESTROY_OK: u32 = 34;
pub const CASE_MEM_SECRET_READ: u32 = 35;
pub const CASE_FAULT_ISOLATED: u32 = 36;
pub const CASE_MEM_ISOLATION_SECRET: u32 = 37;
pub const CASE_MEM_NEIGHBOR_PROGRESS: u32 = 38;
pub const CASE_MEM_ISOLATION_CLEANUP: u32 = 39;
pub const CASE_TASK_SPAWN_FAULT: u32 = 40;
pub const CASE_TASK_SPAWN_IPC: u32 = 41;
pub const CASE_IPC_PEER_ID: u32 = 42;
pub const CASE_IPC_SEND_NO_RIGHT: u32 = 43;
pub const CASE_IPC_SEND_WRONG_RECEIVER: u32 = 44;
pub const CASE_IPC_SEND_OK: u32 = 45;
pub const CASE_IPC_BLOCKED_PARENT_PROGRESS: u32 = 46;
pub const CASE_IPC_SEND2_OK: u32 = 47;
pub const CASE_IPC_RECV_PAYLOAD: u32 = 48;
pub const CASE_IPC_RECV2_GOT: u32 = 49;
pub const CASE_IPC_PARENT_AFTER_WAKE: u32 = 50;
pub const CASE_IPC_RECV_NONBLOCK_EMPTY: u32 = 51;
pub const CASE_TASK_SPAWN_SPIN: u32 = 52;
pub const CASE_SCHED_PREEMPT_PROGRESS: u32 = 53;
pub const CASE_SCHED_TASK_DESTROY: u32 = 54;
pub const CASE_SCHED_TASK_CAP_DEAD: u32 = 55;
pub const CASE_TASK_SPAWN_EXIT: u32 = 56;
pub const CASE_EXIT_CHILD_ALIVE: u32 = 57;
pub const CASE_EXIT_CHILD_CAP_DEAD: u32 = 58;
pub const CASE_SYS_ZERO: u32 = 59;
pub const CASE_SYS_UNKNOWN: u32 = 60;
pub const CASE_FRAMES_BALANCED: u32 = 61;

pub const fn case_name(case: u32) -> Option<&'static str> {
    match case {
        CASE_BOOT => Some("boot"),
        CASE_MONO_NS => Some("mono_ns"),
        CASE_ECHO => Some("echo"),
        CASE_TASK_ID_INIT => Some("task_id_init"),
        CASE_CAP_DERIVE_OK => Some("cap_derive_ok"),
        CASE_CAP_DERIVE_SUBSET_OK => Some("cap_derive_subset_ok"),
        CASE_CAP_DERIVE_ESCALATE => Some("cap_derive_escalate"),
        CASE_CAP_DERIVE_WRONG_TYPE => Some("cap_derive_wrong_type"),
        CASE_CAP_DERIVE_ZERO => Some("cap_derive_zero"),
        CASE_CAP_DROP_TREE => Some("cap_drop_tree"),
        CASE_CAP_PARENT_DROPPED => Some("cap_parent_dropped"),
        CASE_CAP_CHILD_REVOKED => Some("cap_child_revoked"),
        CASE_CAP_DROP_TWICE => Some("cap_drop_twice"),
        CASE_CAP_ROOT_SURVIVES => Some("cap_root_survives"),
        CASE_CAP_WRONG_OWNER => Some("cap_wrong_owner"),
        CASE_MEM_CREATE_OK => Some("mem_create_ok"),
        CASE_MEM_CREATE_ZERO => Some("mem_create_zero"),
        CASE_MEM_CREATE_BAD_ACCESS => Some("mem_create_bad_access"),
        CASE_MEM_MAP_OK => Some("mem_map_ok"),
        CASE_MEM_MAP_OVERLAP => Some("mem_map_overlap"),
        CASE_MEM_MAP_UNALIGNED => Some("mem_map_unaligned"),
        CASE_MEM_MAP_OOB => Some("mem_map_oob"),
        CASE_MEM_MAP_RO_DENIED => Some("mem_map_ro_denied"),
        CASE_MEM_READ_PAGE0 => Some("mem_read_page0"),
        CASE_MEM_READ_PAGE1 => Some("mem_read_page1"),
        CASE_MEM_UNMAP_OK => Some("mem_unmap_ok"),
        CASE_MEM_UNMAP_AGAIN => Some("mem_unmap_again"),
        CASE_MEM_RO_MAP_OK => Some("mem_ro_map_ok"),
        CASE_MEM_RO_DERIVE_NOMAP => Some("mem_ro_derive_nomap"),
        CASE_MEM_DESTROY_MAPPED => Some("mem_destroy_mapped"),
        CASE_MEM_RO_UNMAP_OK => Some("mem_ro_unmap_ok"),
        CASE_MEM_RO_DESTROY_OK => Some("mem_ro_destroy_ok"),
        CASE_MEM_SEG_DEAD_MAP => Some("mem_seg_dead_map"),
        CASE_MEM_SEG_DEAD_DESTROY => Some("mem_seg_dead_destroy"),
        CASE_MEM_DESTROY_OK => Some("mem_destroy_ok"),
        CASE_MEM_SECRET_READ => Some("mem_secret_read"),
        CASE_FAULT_ISOLATED => Some("fault_isolated"),
        CASE_MEM_ISOLATION_SECRET => Some("mem_isolation_secret"),
        CASE_MEM_NEIGHBOR_PROGRESS => Some("mem_neighbor_progress"),
        CASE_MEM_ISOLATION_CLEANUP => Some("mem_isolation_cleanup"),
        CASE_TASK_SPAWN_FAULT => Some("task_spawn_fault"),
        CASE_TASK_SPAWN_IPC => Some("task_spawn_ipc"),
        CASE_IPC_PEER_ID => Some("ipc_peer_id"),
        CASE_IPC_SEND_NO_RIGHT => Some("ipc_send_no_right"),
        CASE_IPC_SEND_WRONG_RECEIVER => Some("ipc_send_wrong_receiver"),
        CASE_IPC_SEND_OK => Some("ipc_send_ok"),
        CASE_IPC_BLOCKED_PARENT_PROGRESS => Some("ipc_blocked_parent_progress"),
        CASE_IPC_SEND2_OK => Some("ipc_send2_ok"),
        CASE_IPC_RECV_PAYLOAD => Some("ipc_recv_payload"),
        CASE_IPC_RECV2_GOT => Some("ipc_recv2_got"),
        CASE_IPC_PARENT_AFTER_WAKE => Some("ipc_parent_after_wake"),
        CASE_IPC_RECV_NONBLOCK_EMPTY => Some("ipc_recv_nonblock_empty"),
        CASE_TASK_SPAWN_SPIN => Some("task_spawn_spin"),
        CASE_SCHED_PREEMPT_PROGRESS => Some("sched_preempt_progress"),
        CASE_SCHED_TASK_DESTROY => Some("sched_task_destroy"),
        CASE_SCHED_TASK_CAP_DEAD => Some("sched_task_cap_dead"),
        CASE_TASK_SPAWN_EXIT => Some("task_spawn_exit"),
        CASE_EXIT_CHILD_ALIVE => Some("exit_child_alive"),
        CASE_EXIT_CHILD_CAP_DEAD => Some("exit_child_cap_dead"),
        CASE_SYS_ZERO => Some("sys_zero"),
        CASE_SYS_UNKNOWN => Some("sys_unknown"),
        CASE_FRAMES_BALANCED => Some("frames_balanced"),
        _ => None,
    }
}
