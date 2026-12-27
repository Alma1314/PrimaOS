//! STAB-1g：CS 感知的远程停核。
//!
//! BSP 对目标 CPU 发布停核 ticket 并定向 IPI。IPI handler 只在被中断来源为
//! CPL3 时停放该 CPU；内核来源只 EOI/返回，由发送方重试。生产镜像的停放是终态、
//! 不再 EOI；sched 镜像落点是空闲循环，必须先 EOI 再停放、切到内核根、撤出
//! shootdown 目标集并回收退休根；被中断的用户现场不再恢复。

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
#[cfg(feature = "percpu-sched")]
static MEMBER_STOPS: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];

/// 向 `mask` 中的 CPU 发布停核请求，返回 ticket（探针：任何 CPL3 目标）。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn request(mask: u32) -> u64 {
    STOP_ALL.store(true, Ordering::SeqCst);
    publish(mask)
}

/// 进程组模式：只有 `members` 位图中的当前任务会被停放。
#[cfg(feature = "percpu-sched")]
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
/// 生产停核是终态（CPU 不再返回用户或内核循环），故停放前不写 LAPIC EOI。
/// sched 镜像的落点是空闲循环——CPU 仍可被重新调度，必须 EOI；否则该向量留在
/// ISR 中，同一向量的后续停核 IPI 永远不投递。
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
    #[cfg(feature = "percpu-sched")]
    MEMBER_STOPS[cpu].fetch_add(1, Ordering::Relaxed);
    SEEN[cpu].store(ticket, Ordering::Release);
    STOPPED[cpu].store(ticket, Ordering::Release);
    #[cfg(feature = "percpu-sched")]
    eoi();
    park(cpu)
}

fn eoi() {
    let lapic = crate::smp::lapic_base();
    if lapic != 0 {
        prima_x86_64_ostd::mm::write_u32(lapic + 0xb0, 0);
    }
}

/// 停核落点：离开共享用户根后停在本 CPU 上；被中断现场不再恢复。
fn park(cpu: usize) -> ! {
    #[cfg(feature = "percpu-sched")]
    crate::sched::park_terminating(cpu);
    #[cfg(not(feature = "percpu-sched"))]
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
            prima_x86_64_ostd::arch::hlt();
        }
    }
}

/// STAB-1k：撤回尚未被目标处理的停核 ticket。目标在内核长路径期间中断关闭，
/// IPI 会滞留；屏障超时（或已确认）后必须让迟到投递只 EOI/返回，否则目标回到
/// CPL3 时会被一个已放弃的退出请求停放。
#[cfg(feature = "percpu-sched")]
fn withdraw(ticket: u64, mask: u32) {
    for (cpu, slot) in SEEN.iter().enumerate() {
        if mask & (1u32 << cpu) != 0 && REQUEST[cpu].load(Ordering::Acquire) == ticket {
            slot.store(ticket, Ordering::Release);
        }
    }
}

/// 屏障的自旋上限。必须足以覆盖一次 IPI 往返，又不能让内核长路径成员把退出
/// 拖到秒级；取约一秒的探针墙钟上限（旧值 20M 在 MTTCG 下超出 30s 运行窗口）。
#[cfg(feature = "percpu-sched")]
pub(crate) const QUIESCE_SPINS: u32 = 2_000_000;

/// STAB-1i：组退出前的停核屏障。成功表示没有在线 CPU 仍把成员 Task 作为
/// 当前任务（用户来源由 IPI 停放；内核来源在 `resume` 的终止检查处离开）。
#[cfg(feature = "percpu-sched")]
pub(crate) fn quiesce(members: u32, limit: u32) -> bool {
    /// 重发停核 IPI 的间隔（自旋次数）。首次立即发送；正路径第一发即停放。
    const IPI_EVERY: u32 = 4096;
    let self_cpu = crate::cpu::local::current_index();
    let cpus = crate::tlb::online_mask() & !(1u32 << self_cpu);
    let ticket = request_members(cpus, members);
    // DG-1：时间源可用时叠加物理截止；未校准退化为纯迭代 backstop。
    let mut clock = crate::time::Clock::start();
    let mut spins = 0u32;
    let result = loop {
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
            break true;
        }
        if spins.is_multiple_of(IPI_EVERY) {
            for cpu in 0..MAX_CPUS {
                if busy & (1u32 << cpu) != 0 {
                    let _ = crate::smp::stop_cpu(cpu);
                }
            }
        }
        if spins >= limit {
            break false;
        }
        if let Some(clock) = clock.as_mut()
            && clock.elapsed_ns() >= crate::time::QUIESCE_DEADLINE_NS
        {
            break false;
        }
        // A member leaving its address space may be waiting for our TLB
        // acknowledgement. Service it even when this barrier runs with IRQs off.
        crate::tlb::service_pending();
        core::hint::spin_loop();
        spins += 1;
    };
    withdraw(ticket, cpus);
    result
}
