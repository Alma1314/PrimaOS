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
    #[cfg(feature = "smp-curve-diag")]
    curve_diag::install_hook();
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

/// 7-B 曲线归因诊断（`smp-curve-diag` 专用特性，默认与 `smp-stress` 镜像不启用）。
///
/// 只累加 TSC 计数，不分配、不加锁、不改变确认/回收协议；串口仅在该特性镜像收尾
/// 输出一行 `SMPD|`。诊断本身有观测开销，因此不作为正式曲线样本，也不扣除开销。
#[cfg(feature = "smp-curve-diag")]
pub(crate) mod curve_diag {
    use super::MAX_CPUS;
    use core::sync::atomic::{AtomicU64, Ordering};
    use prima_x86_64_ostd::arch::timestamp_counter;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct CurveDiag {
        pub(crate) lock_spins: u64,
        pub(crate) lock_wait_tsc: u64,
        pub(crate) tlb_service_tsc: u64,
        pub(crate) tlb_wait_tsc: u64,
        pub(crate) tlb_wait_max: u64,
        pub(crate) tlb_serial_tsc: u64,
        pub(crate) activation_wait_tsc: u64,
        pub(crate) activation_wait_max: u64,
        pub(crate) activation_waits: u64,
        pub(crate) reclaim_tsc: u64,
        pub(crate) reclaimed: u64,
        pub(crate) wake_issued: u64,
        pub(crate) wake_matched: u64,
        pub(crate) wake_latency_tsc: u64,
        pub(crate) wake_latency_max: u64,
    }

    static LOCK_SPINS: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    /// 上一次锁自旋钩子返回时的 TSC；下一次钩子进入时的间隔作为争用等待下界。
    static LAST_HOOK_END: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static LOCK_WAIT_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static TLB_SERVICE_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static TLB_WAIT_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static TLB_WAIT_MAX: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static TLB_SERIAL_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static ACTIVATION_WAIT_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static ACTIVATION_WAIT_MAX: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
    static ACTIVATION_WAITS: AtomicU64 = AtomicU64::new(0);
    static RECLAIM_TSC: AtomicU64 = AtomicU64::new(0);
    static RECLAIMED: AtomicU64 = AtomicU64::new(0);
    static WAKE_ISSUED: AtomicU64 = AtomicU64::new(0);
    static WAKE_MATCHED: AtomicU64 = AtomicU64::new(0);
    static WAKE_LATENCY_TSC: AtomicU64 = AtomicU64::new(0);
    static WAKE_LATENCY_MAX: AtomicU64 = AtomicU64::new(0);
    static WAKE_PENDING_TSC: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];

    fn note_max(slot: &AtomicU64, value: u64) {
        let mut current = slot.load(Ordering::Relaxed);
        while value > current {
            match slot.compare_exchange_weak(current, value, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(observed) => current = observed,
            }
        }
    }

    /// 替换运行期锁自旋钩子：仍服务待处理 TLB 请求，并统计争用自旋次数与间隔。
    pub(crate) fn install_hook() {
        prima_x86_64_ostd::sync::set_spin_hook(spin_hook);
    }

    fn spin_hook() {
        let cpu = crate::cpu::local::current_index();
        let started = timestamp_counter();
        if cpu < MAX_CPUS {
            LOCK_SPINS[cpu].fetch_add(1, Ordering::Relaxed);
            let last = LAST_HOOK_END[cpu].load(Ordering::Relaxed);
            if last != 0 && started > last {
                LOCK_WAIT_TSC[cpu].fetch_add(started - last, Ordering::Relaxed);
            }
        }
        crate::tlb::service_pending();
        let ended = timestamp_counter();
        if cpu < MAX_CPUS {
            TLB_SERVICE_TSC[cpu].fetch_add(ended.wrapping_sub(started), Ordering::Relaxed);
            LAST_HOOK_END[cpu].store(ended, Ordering::Relaxed);
        }
    }

    /// 发起方在 `publish_wait` 中等待目标确认的 TSC 时长。
    pub(crate) fn note_tlb_wait(cpu: usize, ticks: u64) {
        if cpu < MAX_CPUS {
            TLB_WAIT_TSC[cpu].fetch_add(ticks, Ordering::Relaxed);
            note_max(&TLB_WAIT_MAX[cpu], ticks);
        }
    }

    /// 发起方在 `acquire_serial` 中等待 TLB 串行权的 TSC 时长。
    pub(crate) fn note_tlb_serial(cpu: usize, ticks: u64) {
        if cpu < MAX_CPUS {
            TLB_SERIAL_TSC[cpu].fetch_add(ticks, Ordering::Relaxed);
        }
    }

    /// 换根时等待在途 shootdown 卸载完成的 TSC 时长。
    pub(crate) fn note_activation_wait(cpu: usize, ticks: u64) {
        ACTIVATION_WAITS.fetch_add(1, Ordering::Relaxed);
        if cpu < MAX_CPUS {
            ACTIVATION_WAIT_TSC[cpu].fetch_add(ticks, Ordering::Relaxed);
            note_max(&ACTIVATION_WAIT_MAX[cpu], ticks);
        }
    }

    /// 退休根表帧释放（`release(frame)`）的 TSC 时长。
    pub(crate) fn note_reclaim(ticks: u64) {
        RECLAIMED.fetch_add(1, Ordering::Relaxed);
        RECLAIM_TSC.fetch_add(ticks, Ordering::Relaxed);
    }

    /// 跨核唤醒已发出：记录目标 CPU 的最近一次唤醒时间戳。
    pub(crate) fn note_wake(target: usize) {
        if target < MAX_CPUS {
            WAKE_ISSUED.fetch_add(1, Ordering::Relaxed);
            WAKE_PENDING_TSC[target].store(timestamp_counter(), Ordering::Relaxed);
        }
    }

    /// 目标 CPU 进入 `resume`；若此前有跨核唤醒记录则计入延迟。多次未恢复唤醒覆盖为
    /// 最近一次，`wake_matched <= wake_issued`，只作下界参考。
    pub(crate) fn note_resume(cpu: usize) {
        if cpu < MAX_CPUS {
            let issued = WAKE_PENDING_TSC[cpu].swap(0, Ordering::Relaxed);
            if issued != 0 {
                let latency = timestamp_counter().wrapping_sub(issued);
                WAKE_MATCHED.fetch_add(1, Ordering::Relaxed);
                WAKE_LATENCY_TSC.fetch_add(latency, Ordering::Relaxed);
                note_max(&WAKE_LATENCY_MAX, latency);
            }
        }
    }

    fn sum(values: &[AtomicU64; MAX_CPUS]) -> u64 {
        values
            .iter()
            .map(|value| value.load(Ordering::Relaxed))
            .sum()
    }

    fn maximum(values: &[AtomicU64; MAX_CPUS]) -> u64 {
        values
            .iter()
            .map(|value| value.load(Ordering::Relaxed))
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn snapshot() -> CurveDiag {
        CurveDiag {
            lock_spins: sum(&LOCK_SPINS),
            lock_wait_tsc: sum(&LOCK_WAIT_TSC),
            tlb_service_tsc: sum(&TLB_SERVICE_TSC),
            tlb_wait_tsc: sum(&TLB_WAIT_TSC),
            tlb_wait_max: maximum(&TLB_WAIT_MAX),
            tlb_serial_tsc: sum(&TLB_SERIAL_TSC),
            activation_wait_tsc: sum(&ACTIVATION_WAIT_TSC),
            activation_wait_max: maximum(&ACTIVATION_WAIT_MAX),
            activation_waits: ACTIVATION_WAITS.load(Ordering::Relaxed),
            reclaim_tsc: RECLAIM_TSC.load(Ordering::Relaxed),
            reclaimed: RECLAIMED.load(Ordering::Relaxed),
            wake_issued: WAKE_ISSUED.load(Ordering::Relaxed),
            wake_matched: WAKE_MATCHED.load(Ordering::Relaxed),
            wake_latency_tsc: WAKE_LATENCY_TSC.load(Ordering::Relaxed),
            wake_latency_max: WAKE_LATENCY_MAX.load(Ordering::Relaxed),
        }
    }

    fn push(out: &mut [u8], len: &mut usize, bytes: &[u8]) {
        if let Some(slot) = out.get_mut(*len..*len + bytes.len()) {
            slot.copy_from_slice(bytes);
            *len += bytes.len();
        }
    }

    fn push_decimal(out: &mut [u8], len: &mut usize, mut value: u64) {
        let mut digits = [0u8; 20];
        let mut count = 0;
        loop {
            digits[count] = b'0' + (value % 10) as u8;
            count += 1;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        digits[..count].reverse();
        push(out, len, &digits[..count]);
    }

    /// 渲染一行 `SMPD|...`；返回写入长度（缓冲不足时截断，调用方保证容量足够）。
    pub(crate) fn render(diag: &CurveDiag, out: &mut [u8]) -> usize {
        let fields: [(&[u8], u64); 15] = [
            (b"lock_spins=", diag.lock_spins),
            (b"lock_wait_tsc=", diag.lock_wait_tsc),
            (b"tlb_service_tsc=", diag.tlb_service_tsc),
            (b"tlb_wait_tsc=", diag.tlb_wait_tsc),
            (b"tlb_wait_max=", diag.tlb_wait_max),
            (b"tlb_serial_tsc=", diag.tlb_serial_tsc),
            (b"activation_wait_tsc=", diag.activation_wait_tsc),
            (b"activation_wait_max=", diag.activation_wait_max),
            (b"activation_waits=", diag.activation_waits),
            (b"reclaim_tsc=", diag.reclaim_tsc),
            (b"reclaimed=", diag.reclaimed),
            (b"wake_issued=", diag.wake_issued),
            (b"wake_matched=", diag.wake_matched),
            (b"wake_latency_tsc=", diag.wake_latency_tsc),
            (b"wake_latency_max=", diag.wake_latency_max),
        ];
        let mut len = 0usize;
        push(out, &mut len, b"SMPD|");
        for (index, (label, value)) in fields.iter().enumerate() {
            if index > 0 {
                push(out, &mut len, b";");
            }
            push(out, &mut len, label);
            push_decimal(out, &mut len, *value);
        }
        push(out, &mut len, b"\r\n");
        len
    }

    #[cfg(all(not(test), target_os = "none"))]
    fn write_serial(bytes: &[u8]) {
        const COM1: u16 = 0x3f8;
        const TRANSMITTER_EMPTY: u8 = 1 << 5;
        for &byte in bytes {
            while prima_x86_64_ostd::arch::inb(COM1 + 5) & TRANSMITTER_EMPTY == 0 {
                core::hint::spin_loop();
            }
            prima_x86_64_ostd::arch::outb(COM1, byte);
        }
    }

    /// 运行期见证收尾输出；仅在裸机镜像写入串口，宿主测试不触端口。
    pub(crate) fn emit() {
        let diag = snapshot();
        let mut buffer = [0u8; 512];
        let len = render(&diag, &mut buffer);
        #[cfg(all(not(test), target_os = "none"))]
        write_serial(&buffer[..len]);
        #[cfg(not(all(not(test), target_os = "none")))]
        let _ = len;
    }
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
    #[cfg(feature = "smp-curve-diag")]
    curve_diag::emit();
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

    #[cfg(feature = "smp-curve-diag")]
    #[test]
    fn curve_diag_line_renders_every_counter_in_order() {
        let snapshot = curve_diag::CurveDiag {
            lock_spins: 3,
            tlb_wait_tsc: 900,
            wake_matched: 2,
            ..Default::default()
        };
        let mut buffer = [0u8; 512];
        let len = curve_diag::render(&snapshot, &mut buffer);
        let text = core::str::from_utf8(&buffer[..len]).unwrap();
        assert!(text.starts_with("SMPD|lock_spins=3;lock_wait_tsc=0;"));
        assert!(text.contains(";tlb_wait_tsc=900;tlb_wait_max=0;"));
        assert!(text.contains(";wake_matched=2;wake_latency_tsc=0;wake_latency_max=0\r\n"));
        assert!(text.ends_with("\r\n"));
        assert_eq!(len, text.len());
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
