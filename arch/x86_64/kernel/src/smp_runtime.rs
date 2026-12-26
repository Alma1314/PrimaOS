//! 7-B：非探针 SMP 运行镜像的启动同步与运行期见证。
//!
//! 与 `sched_probe` 的边界：本模块不替换用户程序、不注入探针阶段、不提前退出；
//! 它只在正常启动路径中协调 AP 等待 BSP 完成内核根/引导状态之后进入每 CPU 调度空闲
//! 循环，并汇总每 CPU 恢复计数供 `test-smp-runtime` 校验。

#[cfg(feature = "smp-stress")]
use core::sync::atomic::AtomicU64;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::cpu::local::MAX_CPUS;

/// BSP 完成引导准备后置位；AP 在此之前自旋等待（IF=0，无用户态/中断）。
static GO: AtomicBool = AtomicBool::new(false);
/// 已上线的 AP 数（不含 BSP）。
static APS: AtomicU32 = AtomicU32::new(0);

/// 记录已上线的 AP 数（`start_aps` 成功后由 BSP 调用）。
pub fn note_aps(aps: u32) {
    APS.store(aps, Ordering::SeqCst);
}

/// 允许 AP 进入每 CPU 调度空闲循环；须在 BSP 已建立内核根、引导状态与 TLB 钩子后调用。
pub fn release_aps() {
    #[cfg(feature = "smp-diagnostics")]
    crate::progress::inject(1);
    prima_x86_64_ostd::entry::enable_gs_swap();
    crate::quota::smp::init();
    GO.store(true, Ordering::SeqCst);
    #[cfg(feature = "smp-diagnostics")]
    crate::progress::mark(0, crate::progress::RELEASED);
}

/// AP 的调度入口：等待 BSP 放行、配置本 CPU 快路径 MSR，然后只消费本 CPU 队列。
pub fn ap_enter(cpu: usize) -> ! {
    #[cfg(feature = "smp-diagnostics")]
    crate::progress::mark(cpu, crate::progress::AP_WAIT);
    while !GO.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
    #[cfg(feature = "smp-diagnostics")]
    {
        if cpu == 1 {
            crate::progress::inject(2);
        }
    }
    crate::syscall::configure_fast_path();
    crate::quota::smp::arm();
    crate::sched::idle_for(cpu)
}

/// 7-B 压力镜像（`smp-stress`）运行期 syscall 计数：成功 fork、成功 exec、
/// 跨 CPU 直投唤醒各一次。仅测试镜像启用，普通 `smp-runtime` 输出保持零。
#[cfg(feature = "smp-stress")]
static FORKS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "smp-stress")]
static EXECS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "smp-stress")]
static CROSS_CPU_WAKES: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "smp-stress")]
pub(crate) fn note_fork() {
    FORKS.fetch_add(1, Ordering::Relaxed);
}

#[cfg(feature = "smp-stress")]
pub(crate) fn note_exec() {
    EXECS.fetch_add(1, Ordering::Relaxed);
}

#[cfg(feature = "smp-stress")]
pub(crate) fn note_cross_cpu_wake() {
    CROSS_CPU_WAKES.fetch_add(1, Ordering::Relaxed);
}

/// 运行期 SMP 见证：在线 CPU 数、每 CPU 成功恢复进入用户态的次数、TLB
/// shootdown 计数（批次/目标/确认/激活等待/回收退休根）与压力镜像 syscall 计数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeWitness {
    pub cpus: u32,
    pub online: u32,
    pub resumes: [u32; MAX_CPUS],
    pub tlb: [u64; 5],
    pub forks: u64,
    pub execs: u64,
    pub wakes: u64,
    pub ownership_ok: bool,
}

impl RuntimeWitness {
    pub fn evidence_ok(&self) -> bool {
        let expected = (1u32 << self.cpus.min(MAX_CPUS as u32)) - 1;
        let base = self.ownership_ok
            && self.cpus >= 1
            && self.cpus as usize <= MAX_CPUS
            && self.online == expected
            && self.resumes[self.cpus as usize..]
                .iter()
                .all(|count| *count == 0)
            && self.resumes[..self.cpus as usize]
                .iter()
                .all(|count| *count > 0);
        // 多核时运行期路径必须实际发出并确认过 TLB shootdown；单核无远端目标。
        let [batches, targets, confirmed, ..] = self.tlb;
        let tlb_ok = batches == confirmed
            && (self.cpus == 1 || batches > 0)
            && targets >= batches
            && targets <= batches.saturating_mul(u64::from(self.cpus.saturating_sub(1)));
        base && tlb_ok
    }

    /// 压力镜像：4 个 worker、每 worker 4 轮 fork/exec，且多核至少一次跨核直投唤醒（包括服务通信）。具体串口文本由驱动另报 `SMPS|`。
    pub fn stress_ok(&self) -> bool {
        let base = self.evidence_ok() && self.forks >= 16 && self.execs >= 16;
        base && (self.cpus < 2 || self.wakes > 0)
    }
}

/// 采集当前运行期见证（由 BSP 收尾输出）。
pub fn witness() -> RuntimeWitness {
    let cpus = APS.load(Ordering::SeqCst) + 1;
    let resumes = core::array::from_fn(crate::sched::resumes_on);
    #[cfg(feature = "smp-stress")]
    let (forks, execs, wakes) = (
        FORKS.load(Ordering::Relaxed),
        EXECS.load(Ordering::Relaxed),
        CROSS_CPU_WAKES.load(Ordering::Relaxed),
    );
    #[cfg(not(feature = "smp-stress"))]
    let (forks, execs, wakes) = (0, 0, 0);
    let online = crate::tlb::online_mask();
    RuntimeWitness {
        cpus,
        online,
        ownership_ok: crate::sched::ownership_ok(online),
        resumes,
        tlb: crate::tlb::runtime_stats(),
        forks,
        execs,
        wakes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_witness_requires_every_online_cpu_to_resume_a_task() {
        let base = RuntimeWitness {
            cpus: 2,
            online: 0b11,
            resumes: [4, 2, 0, 0],
            tlb: [3, 3, 3, 0, 0],
            forks: 0,
            execs: 0,
            ownership_ok: true,
            wakes: 0,
        };
        assert!(base.evidence_ok());
        for targets in [2, 4] {
            assert!(
                !RuntimeWitness {
                    tlb: [3, targets, 3, 0, 0],
                    ..base
                }
                .evidence_ok()
            );
        }
        assert!(
            !RuntimeWitness {
                resumes: [4, 2, 1, 0],
                ..base
            }
            .evidence_ok()
        );
        assert!(
            !RuntimeWitness {
                ownership_ok: false,
                ..base
            }
            .evidence_ok()
        );
        assert!(
            !RuntimeWitness {
                online: 0b01,
                ..base
            }
            .evidence_ok()
        );
        assert!(
            !RuntimeWitness {
                resumes: [4, 0, 0, 0],
                ..base
            }
            .evidence_ok()
        );
        assert!(
            !RuntimeWitness {
                resumes: [0, 2, 0, 0],
                ..base
            }
            .evidence_ok()
        );
    }

    #[test]
    fn stress_witness_requires_all_forks_execs_and_cross_cpu_wakeups() {
        let base = RuntimeWitness {
            cpus: 2,
            online: 0b11,
            resumes: [4, 2, 0, 0],
            tlb: [3, 3, 3, 0, 0],
            forks: 16,
            execs: 16,
            ownership_ok: true,
            wakes: 2,
        };
        assert!(base.stress_ok());
        assert!(!RuntimeWitness { forks: 15, ..base }.stress_ok());
        assert!(!RuntimeWitness { execs: 15, ..base }.stress_ok());
        assert!(!RuntimeWitness { wakes: 0, ..base }.stress_ok());
        let single = RuntimeWitness {
            cpus: 1,
            online: 1,
            resumes: [4, 0, 0, 0],
            tlb: [0, 0, 0, 0, 0],
            forks: 16,
            execs: 16,
            ownership_ok: true,
            wakes: 0,
        };
        assert!(single.stress_ok());
    }
}
