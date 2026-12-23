//! Bounded gate queues and request states. The caller serializes the mutation
//! with authority checks, completion and audit publication.
use crate::rights::{Right, Rights};

/// 门控对象上限（模型常量，不是机器 ABI 保证）。
pub const MAX_GATES: usize = 16;
/// 绑定/未决请求槽上限：每个绑定在 attach 时预留一个请求槽。
pub const MAX_BINDINGS: usize = 64;
/// 每个门控可递送队列深度；满后进入 `WaitingCapacity`。
pub const QUEUE_DEPTH: usize = 8;
/// `gate_wait` 输出布局：12 个小端 `u64`，共 96 字节。
pub const OUTPUT_WORDS: usize = 12;
pub const OUTPUT_BYTES: u64 = (OUTPUT_WORDS * 8) as u64;
/// 输出布局版本。
pub const VERSION: u64 = 1;

/// Gate 根权利：`{Derive, GateAttach, GateServe}`。
pub const GATE_ROOT_RIGHTS: Rights =
    Rights::from_rights(&[Right::Derive, Right::GateAttach, Right::GateServe]);
/// 请求根权利：`{Derive, GateServe}`。
pub const REQUEST_ROOT_RIGHTS: Rights = Rights::from_rights(&[Right::Derive, Right::GateServe]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// 权限/身份不匹配（缺 GateAttach/GateServe、非固定服务者、非持有者）。
    Denied,
    /// 门控/绑定/槽位/等待对象额度不足。
    Capacity,
    /// 目标状态不允许（非 Ready、已有绑定、已有未决 trap）。
    Busy,
    /// 对象已终结或代次不匹配。
    Stale,
    /// 审计耗尽：内核进入全局 fail-stop，不把内部错误返回给客户端。
    AuditFull,
}

/// 请求状态；`Idle` 表示该绑定预留的槽当前空闲。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    WaitingCapacity,
    Queued,
    Delivered,
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Replied,
    Aborted,
    Orphaned,
    Cancelled,
}

/// Remove cancelled requests and normalize the remaining FIFO to offset zero.
pub fn cancel<const N: usize>(slots: &mut [u32; N], head: &mut u32, len: &mut u32, id: u32) {
    let mut kept = [0; N];
    let mut count = 0;
    for index in 0..*len as usize {
        let value = slots[(*head as usize + index) % N];
        if value != id {
            kept[count] = value;
            count += 1;
        }
    }
    *slots = kept;
    *head = 0;
    *len = count as u32;
}

#[test]
fn cancellation_preserves_wrapped_fifo_and_clears_unused_slots() {
    let (mut queue, mut head, mut len) = ([2, 3, 0, 1], 3, 3);
    cancel(&mut queue, &mut head, &mut len, 2);
    assert_eq!((queue, head, len), ([1, 3, 0, 0], 0, 2));
}
