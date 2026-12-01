//! STAB-1：跨 CPU TLB 失效（shootdown）协议基础设施。
//!
//! 默认镜像编译但不发 IPI：本模块维护每 CPU 当前根快照，给出“哪些 CPU 的
//! 页表树会看到同一叶 PTE”的目标集，以及单调 ticket 与确认判定。IPI 发送
//! 与接收由接入切片（1b/1c）按 feature 挂接。
//!
//! 目标集按**叶 PTE 物理地址**判定而不是只比较 CR3：共享上级页表（BSP 根
//! 与 AP 根共享的槽）或共享 root 的线程都因此被覆盖。
//!
//! STAB-1a：协议接口在 1b/1c 接入调用点之前只由 host 测试使用；接入后移除
//! 本模块的 `dead_code` 豁免。
#![allow(dead_code)]

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::cpu::local::MAX_CPUS;

/// 本 CPU 当前激活的页根（CR3 物理地址）；0 表示尚未记录。
static CURRENT_ROOT: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// 本 CPU 当前任务 id；0 表示空闲。
static CURRENT_TASK: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// 单调 ticket；0 保留为“无请求”。
static NEXT_TICKET: AtomicU64 = AtomicU64::new(0);

/// 写 CR3 后记录本 CPU 的根与任务（单核与每 CPU 调度路径共用）。
pub(crate) fn record_current(cpu: usize, task: u32, root: u64) {
    if cpu < MAX_CPUS {
        CURRENT_TASK[cpu].store(task, Ordering::Release);
        CURRENT_ROOT[cpu].store(root, Ordering::Release);
    }
}

/// 本 CPU 当前根快照；未记录返回 0。
pub(crate) fn current_root(cpu: usize) -> u64 {
    CURRENT_ROOT
        .get(cpu)
        .map_or(0, |root| root.load(Ordering::Acquire))
}

/// 本 CPU 当前任务快照；未记录返回 0。
pub(crate) fn current_task(cpu: usize) -> u32 {
    CURRENT_TASK
        .get(cpu)
        .map_or(0, |task| task.load(Ordering::Acquire))
}

/// 纯目标集：在线且非自身、叶 PTE 物理地址与 `entry` 相同的 CPU 位图。
pub(crate) fn targets_from(
    entries: &[Option<u64>; MAX_CPUS],
    entry: u64,
    online: u32,
    self_cpu: usize,
) -> u32 {
    let mut mask = 0u32;
    for (cpu, found) in entries.iter().enumerate() {
        let bit = 1u32 << cpu;
        if cpu == self_cpu || online & bit == 0 {
            continue;
        }
        if *found == Some(entry) {
            mask |= bit;
        }
    }
    mask
}

/// 计算目标集：对每个在线 CPU 用其当前根走查 `va`，比较叶 PTE 物理地址。
/// 走查失败（未映射/大页/无根）的 CPU 不计入目标。
pub(crate) fn targets(
    va: u64,
    entry: u64,
    online: u32,
    self_cpu: usize,
    map: impl Fn(u64) -> u64,
) -> u32 {
    let mut entries = [None; MAX_CPUS];
    for (cpu, slot) in entries.iter_mut().enumerate() {
        if online & (1u32 << cpu) == 0 || cpu == self_cpu {
            continue;
        }
        let root = current_root(cpu);
        if root != 0 {
            *slot = crate::vspace::leaf_entry_phys(root, va, &map);
        }
    }
    targets_from(&entries, entry, online, self_cpu)
}

/// 新 ticket；从 1 开始，0 保留。
pub(crate) fn next_ticket() -> u64 {
    NEXT_TICKET.fetch_add(1, Ordering::SeqCst) + 1
}

/// 只有严格更新的请求才执行失效。
pub(crate) fn should_service(request: u64, seen: u64) -> bool {
    request > seen
}

/// 单个目标的确认只接受不旧于所发 ticket 的代次。
pub(crate) fn acked(ticket: u64, ack: u64) -> bool {
    ack >= ticket
}

/// 全部目标确认才算完成；空目标集不算完成。
pub(crate) fn ticket_complete(ticket: u64, acks: &[u64]) -> bool {
    !acks.is_empty() && acks.iter().all(|ack| acked(ticket, *ack))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_select_only_cpus_sharing_the_same_leaf_entry() {
        let mut entries = [None; MAX_CPUS];
        entries[0] = Some(0x1000);
        entries[1] = Some(0x1000);
        entries[2] = Some(0x2000);
        entries[3] = Some(0x1000);
        // 自身与不同叶不计入；离线位忽略。
        assert_eq!(targets_from(&entries, 0x1000, 0b1111, 0), 0b1010);
        assert_eq!(targets_from(&entries, 0x2000, 0b1111, 0), 0b0100);
        assert_eq!(targets_from(&entries, 0x1000, 0b0011, 0), 0b0010);
        // 未走查（None）不会命中。
        assert_eq!(targets_from(&entries, 0x3000, 0b1111, 0), 0);
    }

    #[test]
    fn tickets_are_monotonic_and_start_past_zero() {
        let first = next_ticket();
        let second = next_ticket();
        assert!(first >= 1);
        assert_eq!(second, first + 1);
    }

    #[test]
    fn only_newer_generations_are_serviced_and_acknowledged() {
        assert!(!should_service(0, 0));
        assert!(should_service(1, 0));
        assert!(!should_service(1, 1));
        assert!(!should_service(1, 2));
        assert!(!acked(3, 2));
        assert!(acked(3, 3));
        assert!(acked(3, 4));
        assert!(!ticket_complete(2, &[]));
        assert!(!ticket_complete(2, &[2, 1]));
        assert!(ticket_complete(2, &[2, 3]));
        assert!(ticket_complete(2, &[2]));
    }
}
