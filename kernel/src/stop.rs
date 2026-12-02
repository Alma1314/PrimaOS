//! STAB-1g：CS 感知的远程停核。
//!
//! BSP 对目标 CPU 发布停核 ticket 并定向 IPI。IPI handler 只在被中断来源为
//! CPL3 时停放该 CPU；内核来源不处理，由发送方重试。停放前 EOI、切到内核根、
//! 撤出 shootdown 目标集并回收退休根；被中断的用户现场不再恢复。

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::cpu::local::MAX_CPUS;

pub(crate) const VECTOR: u32 = 0x2e; // 与 shootdown 的 IRQ15 分离。

static NEXT: AtomicU64 = AtomicU64::new(0);
/// 探针模式：不检查成员位图，任何 CPL3 目标都可停。
static STOP_ALL: AtomicBool = AtomicBool::new(false);
/// 进程组模式：只停放这些 Task。
static MEMBERS: AtomicU32 = AtomicU32::new(0);
static REQUEST: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static SEEN: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static STOPPED: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
#[cfg(feature = "shootdown-probe")]
static IRQS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
#[cfg(feature = "shootdown-probe")]
static CPL3S: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
#[cfg(feature = "shootdown-probe")]
static PASSED: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// STAB-1j：sched 镜像中按成员位图停放的次数（见证用）。
#[cfg(feature = "sched-percpu-probe")]
static MEMBER_STOPS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];

/// 向 `mask` 中的 CPU 发布停核请求，返回 ticket（探针：任何 CPL3 目标）。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn request(mask: u32) -> u64 {
    STOP_ALL.store(true, Ordering::SeqCst);
    publish(mask)
}

/// 进程组模式：只有 `members` 位图中的当前任务会被停放。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn request_members(mask: u32, members: u32) -> u64 {
    MEMBERS.store(members, Ordering::SeqCst);
    STOP_ALL.store(false, Ordering::SeqCst);
    publish(mask)
}

fn publish(mask: u32) -> u64 {
    let ticket = NEXT.fetch_add(1, Ordering::SeqCst) + 1;
    for (cpu, slot) in REQUEST.iter().enumerate() {
        if mask & (1u32 << cpu) != 0 {
            slot.store(ticket, Ordering::Release);
        }
    }
    ticket
}

/// STAB-1j：`cpu` 上因成员位图命中而停放的次数。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn member_stops(cpu: usize) -> u32 {
    MEMBER_STOPS
        .get(cpu)
        .map_or(0, |slot| slot.load(Ordering::Relaxed))
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn stopped(cpu: usize, ticket: u64) -> bool {
    STOPPED
        .get(cpu)
        .is_some_and(|slot| slot.load(Ordering::Acquire) >= ticket)
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn irq_count() -> u32 {
    IRQS.iter().map(|slot| slot.load(Ordering::Relaxed)).sum()
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn cpl3_count() -> u32 {
    CPL3S.iter().map(|slot| slot.load(Ordering::Relaxed)).sum()
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn cpl3_on(cpu: usize) -> u32 {
    CPL3S
        .get(cpu)
        .map_or(0, |slot| slot.load(Ordering::Relaxed))
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn passed_on(cpu: usize) -> u32 {
    PASSED
        .get(cpu)
        .map_or(0, |slot| slot.load(Ordering::Relaxed))
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn request_ticket(cpu: usize) -> u64 {
    REQUEST
        .get(cpu)
        .map_or(0, |slot| slot.load(Ordering::Acquire))
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn seen_ticket(cpu: usize) -> u64 {
    SEEN.get(cpu).map_or(0, |slot| slot.load(Ordering::Acquire))
}

/// IPI handler：仅 CPL3 来源执行停放。
///
/// 停核是终态（CPU 不再返回用户或内核循环），因此不写 LAPIC EOI；用户根未必
/// 映射 LAPIC 窗口，EOI 会在错误地址上故障。发送方只在目标已确认进入 CPL3 后
/// 投递一次，故不会依赖同向量再次进入。
pub(crate) fn interrupt(cs: u64) {
    let cpu = crate::cpu::local::current_index();
    if cpu >= MAX_CPUS {
        return;
    }
    #[cfg(feature = "shootdown-probe")]
    IRQS[cpu].fetch_add(1, Ordering::Relaxed);
    let task = crate::cpu::local::task_on(cpu);
    let member = STOP_ALL.load(Ordering::Acquire)
        || (task != 0 && MEMBERS.load(Ordering::Acquire) & (1u32 << task) != 0);
    if cs & 3 != 3 || !member {
        // 非目标准备重试：EOI 后返回。任务根已继承 LAPIC 窗口。
        eoi();
        return;
    }
    #[cfg(feature = "shootdown-probe")]
    CPL3S[cpu].fetch_add(1, Ordering::Relaxed);
    let ticket = REQUEST[cpu].load(Ordering::Acquire);
    if ticket == 0 || ticket <= SEEN[cpu].load(Ordering::Acquire) {
        eoi();
        return;
    }
    #[cfg(feature = "shootdown-probe")]
    PASSED[cpu].fetch_add(1, Ordering::Relaxed);
    #[cfg(feature = "sched-percpu-probe")]
    MEMBER_STOPS[cpu].fetch_add(1, Ordering::Relaxed);
    SEEN[cpu].store(ticket, Ordering::Release);
    STOPPED[cpu].store(ticket, Ordering::Release);
    park(cpu)
}

fn eoi() {
    let lapic = crate::smp::lapic_base();
    if lapic != 0 {
        prima_ostd::mm::write_u32(lapic + 0xb0, 0);
    }
}

/// 停核落点：离开共享用户根后停在本 CPU 上；被中断现场不再恢复。
fn park(cpu: usize) -> ! {
    #[cfg(feature = "sched-percpu-probe")]
    crate::sched::park_terminating(cpu);
    #[cfg(not(feature = "sched-percpu-probe"))]
    {
        if let Some(root) = crate::user::kernel_root()
            && crate::cpu::cr3_phys() != root
        {
            crate::cpu::write_cr3(root);
        }
        crate::tlb::record_current(cpu, 0, 0);
        crate::tlb::drain_retired_roots();
        crate::cpu::local::set_current_task(0);
        loop {
            prima_ostd::arch::hlt();
        }
    }
}

/// STAB-1i：组退出前的停核屏障。成功表示没有在线 CPU 仍把成员 Task 作为
/// 当前任务（用户来源由 IPI 停放；内核来源在 `resume` 的终止检查处离开）。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn quiesce(members: u32, limit: u32) -> bool {
    let self_cpu = crate::cpu::local::current_index();
    let cpus = crate::tlb::online_mask() & !(1u32 << self_cpu);
    let _ticket = request_members(cpus, members);
    let mut spins = 0u32;
    loop {
        let mut busy = 0u32;
        for cpu in 0..MAX_CPUS {
            if cpu == self_cpu {
                continue;
            }
            let task = crate::cpu::local::task_on(cpu);
            if task != 0 && members & (1u32 << task) != 0 {
                busy |= 1u32 << cpu;
            }
        }
        if busy == 0 {
            return true;
        }
        if spins % 64 == 0 {
            for cpu in 0..MAX_CPUS {
                if busy & (1u32 << cpu) != 0 {
                    let _ = crate::smp::stop_cpu(cpu);
                }
            }
        }
        if spins >= limit {
            return false;
        }
        core::hint::spin_loop();
        spins += 1;
    }
}
