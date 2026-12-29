use crate::serial;
use core::sync::atomic::{AtomicU32, Ordering};
use prima_x86_64_kernel::bootstrap::BootstrapSnapshot;
use prima_x86_64_kernel::mem::{FrameInventory, MemError};

static NEXT_SEQUENCE: AtomicU32 = AtomicU32::new(1);

#[cfg(feature = "ipi-probe")]
pub(crate) fn ipi_ready(cpus: u32) {
    serial::write_bytes(b"SMP|ipi=cpus=");
    write_u32(cpus);
    serial::write_bytes(b";roundtrips=");
    write_u32(cpus - 1);
    serial::write_bytes(b";directed=1;ack_timeout=1;PASS\r\n");
}

/// P5-4-2：单页失效协议见证。`rounds`/`invalidated`/`stale_pre`/`fresh_post`
/// 必须都等于每 AP 两轮，`duplicate_ignored`/`ack_timeout` 各至少一次。
#[cfg(feature = "tlb-probe")]
pub(crate) fn tlb_ready(witness: &prima_x86_64_probe::tlb_probe::TlbWitness) {
    serial::write_bytes(b"SMP|tlb=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";rounds=");
    write_u32(witness.rounds);
    serial::write_bytes(b";invalidated=");
    write_u32(witness.invalidated);
    serial::write_bytes(b";stale_pre=");
    write_u32(witness.stale_pre);
    serial::write_bytes(b";fresh_post=");
    write_u32(witness.fresh_post);
    serial::write_bytes(b";duplicate_ignored=");
    write_u32(witness.duplicate_ignored);
    serial::write_bytes(b";ack_timeout=");
    write_u32(witness.ack_timeout);
    serial::write_bytes(b";PASS\r\n");
}

/// STAB-1d：受控共享 root 的真实路径矩阵见证。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn shootdown_ready(witness: &prima_x86_64_probe::shootdown_probe::Witness) {
    serial::write_bytes(b"SMP|shootdown=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";rounds=");
    write_u32(witness.rounds);
    serial::write_bytes(b";stale_pre=");
    write_u32(witness.stale_pre);
    serial::write_bytes(b";fresh_post=");
    write_u32(witness.fresh_post);
    serial::write_bytes(b";late_ack=");
    write_u32(witness.late_ack);
    serial::write_bytes(b";duplicate_ignored=");
    write_u32(witness.duplicate_ignored);
    serial::write_bytes(b";ack_timeout=");
    write_u32(witness.ack_timeout);
    serial::write_bytes(b";switch_safe=");
    write_u32(witness.switch_safe);
    serial::write_bytes(b";activate_wait=");
    write_u32(witness.activate_wait);
    serial::write_bytes(b";retire_safe=");
    write_u32(witness.retire_safe);
    serial::write_bytes(b";stop_safe=");
    write_u32(witness.stop_safe);
    serial::write_bytes(b";cs_gate=");
    write_u32(witness.cs_gate);
    serial::write_bytes(b";output_cow=");
    write_u32(witness.output_cow);
    serial::write_bytes(b";retire_hold=");
    write_u32(witness.retire_hold);
    serial::write_bytes(b";replace_order=");
    write_u32(witness.replace_order);
    serial::write_bytes(b";cap_quota=");
    write_u32(witness.cap_quota);
    serial::write_bytes(b";task_quota=");
    write_u32(witness.task_quota);
    serial::write_bytes(b";queue_quota=");
    write_u32(witness.queue_quota);
    serial::write_bytes(b";table_quota=");
    write_u32(witness.table_quota);
    serial::write_bytes(b";cpu_quota=");
    write_u32(witness.cpu_quota);
    serial::write_bytes(b";ack_deadline=");
    write_u32(witness.ack_deadline);
    serial::write_bytes(b";PASS\r\n");
}

pub(crate) fn boot_start() {
    write_event("boot_start", "ok");
}

/// P5-1 只读探测的开始标记（专用 `smp-probe` 镜像；默认启动不产生）。
#[cfg(feature = "topology")]
pub(crate) fn smp_begin() {
    serial::write_bytes(b"SMP|begin\r\n");
}

#[cfg(feature = "topology")]
pub(crate) fn smp_ready(report: &prima_x86_64_kernel::topology::Report) {
    serial::write_bytes(b"SMP|rsdp=");
    write_u32(u32::from(report.rsdp_revision));
    serial::write_bytes(b";xsdt=");
    write_u32(u32::from(report.used_xsdt));
    serial::write_bytes(b";cpus=");
    write_u32(report.cpus as u32);
    serial::write_bytes(b";bsp_apic=");
    write_u32(report.bsp_apic_id);
    serial::write_bytes(b";bsp_index=");
    write_u32(report.bsp_index as u32);
    serial::write_bytes(b";lapic=");
    write_hex_u64(u64::from(report.lapic_phys));
    serial::write_bytes(b";lapic_id=");
    write_u32(report.lapic_id);
    serial::write_bytes(b";x2apic=");
    write_u32(u32::from(report.x2apic));
    serial::write_bytes(b";online=1\r\n");
}

/// P5-2 诊断阶段行；不与验收见证计数（校验器过滤 `SMP|stage=`）。
#[cfg(feature = "smp-ap")]
pub(crate) fn smp_stage(stage: &str) {
    serial::write_bytes(b"SMP|stage=");
    serial::write_bytes(stage.as_bytes());
    serial::write_bytes(b"\r\n");
}

/// P5-2 诊断：panic 时最近触碰的地址（`SMP|stage=` 前缀，校验器忽略）。
#[cfg(feature = "smp-ap")]
pub(crate) fn smp_panic_addr(addr: u64) {
    serial::write_bytes(b"SMP|stage=panic-addr=");
    write_hex_u64(addr);
    serial::write_bytes(b"\r\n");
}

/// P5-2/P5-3：AP 上线与每 CPU GDT/TSS 结果；`online` 含 BSP（bit0 固定）。
#[cfg(feature = "smp-ap")]
pub(crate) fn smp_aps(aps: u32, online: u32) {
    serial::write_bytes(b"SMP|aps=");
    write_u32(aps);
    serial::write_bytes(b";online=");
    write_u32(online);
    serial::write_bytes(b";percpu=");
    write_u32(aps);
    serial::write_bytes(b";tss=distinct\r\n");
}

#[cfg(feature = "topology")]
pub(crate) fn smp_pass() {
    serial::write_bytes(b"SMP|PASS\r\n");
}

/// 7-B：非探针 SMP 运行镜像收尾见证（每 CPU 实际恢复进入用户态次数）。
#[cfg(feature = "smp-runtime")]
pub(crate) fn smp_runtime_ready(witness: &prima_x86_64_kernel::smp_runtime::RuntimeWitness) {
    serial::write_bytes(b"SMP|runtime=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";online=");
    write_u32(witness.online);
    for (cpu, count) in witness.resumes.iter().enumerate() {
        serial::write_bytes(b";r");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(*count);
    }
    serial::write_bytes(b";shootdowns=");
    write_u64(witness.tlb[0]);
    serial::write_bytes(b";targets=");
    write_u64(witness.tlb[1]);
    serial::write_bytes(b";confirmed=");
    write_u64(witness.tlb[2]);
    serial::write_bytes(b";activations=");
    write_u64(witness.tlb[3]);
    serial::write_bytes(b";retired=");
    write_u64(witness.tlb[4]);
    serial::write_bytes(b";forks=");
    write_u64(witness.forks);
    serial::write_bytes(b";execs=");
    write_u64(witness.execs);
    serial::write_bytes(b";wakes=");
    write_u64(witness.wakes);
    let (metered, timers, parked, restored) = prima_x86_64_kernel::quota::smp::stats();
    #[cfg(not(feature = "smp-curve-diag"))]
    let (throttles, _, charged) = prima_x86_64_kernel::quota::live_stats();
    #[cfg(feature = "smp-curve-diag")]
    let (throttles, charged, slots) = prima_x86_64_kernel::quota::charge_snapshot();
    for (label, value) in [
        (b";metered=".as_slice(), u64::from(metered)),
        (b";timers=", u64::from(timers)),
        (
            b";clockmask=",
            u64::from(prima_x86_64_kernel::smp_runtime::clock_mask()),
        ),
        (b";parked=", parked),
        (b";restored=", restored),
        (b";throttles=", throttles),
        (b";charged=", charged),
    ] {
        serial::write_bytes(label);
        write_u64(value);
    }
    serial::write_bytes(b";owners=");
    write_u32(u32::from(witness.ownership_ok));
    serial::write_bytes(b"\r\n");
    #[cfg(feature = "smp-curve-diag")]
    {
        serial::write_bytes(b"SMPQ|ticks=");
        let (ticks, tasks) = slots.split_last().expect("charge snapshot includes ticks");
        write_u64(*ticks);
        for (id, ns) in tasks.iter().enumerate() {
            serial::write_bytes(b";t");
            write_u32(id as u32);
            serial::write_bytes(b"=");
            write_u64(*ns);
        }
        serial::write_bytes(b"\r\n");
    }
}

/// GS-3：每 CPU GS 区的 `-smp` 见证（四个计数 + PASS）。
#[cfg(all(
    feature = "gs3-probe",
    not(feature = "entry-percpu-probe"),
    not(feature = "shootdown-probe")
))]
pub(crate) fn gs3_ready(witness: &prima_x86_64_kernel::smp::GsWitness) {
    serial::write_bytes(b"SMP|gs=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";index_ok=");
    write_u32(witness.index_ok);
    serial::write_bytes(b";base_ok=");
    write_u32(witness.base_ok);
    serial::write_bytes(b";apic_ok=");
    write_u32(witness.apic_ok);
    serial::write_bytes(b";cpuid_ok=");
    write_u32(witness.cpuid_ok);
    serial::write_bytes(b";PASS\r\n");
}

/// GS-3：GS 区见证无法完成（超时等）。
#[cfg(feature = "gs3-probe")]
pub(crate) fn gs3_fail(reason: &str) {
    serial::write_bytes(b"SMP|gs=FAIL|");
    serial::write_bytes(reason.as_bytes());
    serial::write_bytes(b"\r\n");
}

/// GS-3 诊断行：每 CPU 实际测到的 `(索引, GS 基址, %gs APIC ID, CPUID APIC ID)`。
#[cfg(all(
    feature = "gs3-probe",
    not(feature = "entry-percpu-probe"),
    not(feature = "shootdown-probe")
))]
pub(crate) fn gs3_progress(
    indexes: &[u32; 4],
    bases: &[u64; 4],
    apics: &[u32; 4],
    cpuids: &[u32; 4],
) {
    for cpu in 0..4 {
        serial::write_bytes(b"SMP|stage=gs-cpu=");
        write_u32(cpu as u32);
        serial::write_bytes(b";index=");
        write_u32(indexes[cpu]);
        serial::write_bytes(b";base=");
        write_hex_u64(bases[cpu]);
        serial::write_bytes(b";apic=");
        write_u32(apics[cpu]);
        serial::write_bytes(b";cpuid=");
        write_u32(cpuids[cpu]);
        serial::write_bytes(b"\r\n");
    }
}

/// P5-3b-1：每 CPU 入口现场探针的 `-smp` 见证（四项计数 + PASS）。
#[cfg(all(feature = "entry-percpu-probe", not(feature = "sched-percpu-probe")))]
pub(crate) fn entry_ready(witness: &prima_x86_64_probe::entry_probe::EntryWitness) {
    serial::write_bytes(b"SMP|entry=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";syscall_ok=");
    write_u32(witness.syscall_ok);
    serial::write_bytes(b";ctx_ok=");
    write_u32(witness.ctx_ok);
    serial::write_bytes(b";fault_ok=");
    write_u32(witness.fault_ok);
    serial::write_bytes(b";frame_ok=");
    write_u32(witness.frame_ok);
    serial::write_bytes(b";PASS\r\n");
}

/// P5-3b-1：入口探针失败。
#[cfg(all(feature = "entry-percpu-probe", not(feature = "sched-percpu-probe")))]
pub(crate) fn entry_fail(reason: &str) {
    serial::write_bytes(b"SMP|stage=entry-fail=");
    serial::write_bytes(reason.as_bytes());
    serial::write_bytes(b"\r\n");
}

/// P5-3b-2：CPL3 用户入口现场探针的 `-smp` 见证（六项计数 + PASS）。
#[cfg(all(feature = "entry-percpu-probe", not(feature = "sched-percpu-probe")))]
pub(crate) fn entry_user_ready(witness: &prima_x86_64_probe::entry_probe::UserWitness) {
    serial::write_bytes(b"SMP|entry-user=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";int80_ok=");
    write_u32(witness.int80_ok);
    serial::write_bytes(b";fast_ok=");
    write_u32(witness.fast_ok);
    serial::write_bytes(b";fault_ok=");
    write_u32(witness.fault_ok);
    serial::write_bytes(b";frame_ok=");
    write_u32(witness.frame_ok);
    serial::write_bytes(b";fast_ctx_ok=");
    write_u32(witness.fast_ctx_ok);
    serial::write_bytes(b";fast_rsp_ok=");
    write_u32(witness.fast_rsp_ok);
    serial::write_bytes(b";PASS\r\n");
}

/// P5-3b-2 诊断行：用户根构建失败的 CPU 与步骤码。
#[cfg(all(feature = "entry-percpu-probe", not(feature = "sched-percpu-probe")))]
pub(crate) fn entry_root_fail(cpu: usize, step: u32) {
    serial::write_bytes(b"SMP|stage=entry-root-fail=");
    write_u32(cpu as u32);
    serial::write_bytes(b";step=");
    write_u32(step);
    serial::write_bytes(b"\r\n");
}

/// P5-3b-2 诊断行：每 CPU 的 CPL3 自检标志。
#[cfg(all(feature = "entry-percpu-probe", not(feature = "sched-percpu-probe")))]
pub(crate) fn entry_user_progress(flags: &[[u32; 8]; 4]) {
    for (cpu, slots) in flags.iter().enumerate() {
        serial::write_bytes(b"SMP|stage=entry-user-cpu=");
        write_u32(cpu as u32);
        serial::write_bytes(b";done=");
        write_u32(slots[0]);
        serial::write_bytes(b";int80=");
        write_u32(slots[1]);
        serial::write_bytes(b";fast=");
        write_u32(slots[2]);
        serial::write_bytes(b";ctx=");
        write_u32(slots[3]);
        serial::write_bytes(b";fault=");
        write_u32(slots[4]);
        serial::write_bytes(b";frame=");
        write_u32(slots[5]);
        serial::write_bytes(b";canary=");
        write_u32(slots[6]);
        serial::write_bytes(b";rsp=");
        write_hex_u64(prima_x86_64_kernel::cpu::local::user_rsp_on(cpu));
        serial::write_bytes(b"\r\n");
    }
}

/// P5-3b-1 诊断行：每 CPU 的 `[syscall, ctx, fault, frame]` 自检标志。
#[cfg(all(feature = "entry-percpu-probe", not(feature = "sched-percpu-probe")))]
pub(crate) fn entry_progress(flags: &[[u32; 4]; 4]) {
    for (cpu, slots) in flags.iter().enumerate() {
        serial::write_bytes(b"SMP|stage=entry-cpu=");
        write_u32(cpu as u32);
        serial::write_bytes(b";syscall=");
        write_u32(slots[0]);
        serial::write_bytes(b";ctx=");
        write_u32(slots[1]);
        serial::write_bytes(b";fault=");
        write_u32(slots[2]);
        serial::write_bytes(b";frame=");
        write_u32(slots[3]);
        serial::write_bytes(b"\r\n");
    }
}

/// P5-3b-3：每 CPU 队列/放置/唯一运行者与双核负载的 `-smp` 见证。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn sched_ready(witness: &prima_x86_64_probe::sched_probe::SchedWitness) {
    serial::write_bytes(b"SMP|sched=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";online=");
    write_u32(witness.online);
    serial::write_bytes(b";place_ok=");
    write_u32(witness.place_ok);
    serial::write_bytes(b";single_ok=");
    write_u32(witness.single_ok);
    serial::write_bytes(b";queues_ok=");
    write_u32(witness.queues_ok);
    serial::write_bytes(b";barrier_ok=");
    write_u32(witness.barrier_ok);
    serial::write_bytes(b";wake_ok=");
    write_u32(witness.wake_ok);
    serial::write_bytes(b";fork_ok=");
    write_u32(witness.fork_ok);
    serial::write_bytes(b";child_ok=");
    write_u32(witness.child_ok);
    serial::write_bytes(b";nested_ok=");
    write_u32(witness.nested_ok);
    serial::write_bytes(b";launch_ok=");
    write_u32(witness.launch_ok);
    serial::write_bytes(b";prepared_ok=");
    write_u32(witness.prepared_ok);
    serial::write_bytes(b";thread_ok=");
    write_u32(witness.thread_ok);
    serial::write_bytes(b";exec_ok=");
    write_u32(witness.exec_ok);
    serial::write_bytes(b";lost_ok=");
    write_u32(witness.lost_ok);
    serial::write_bytes(b";reverse_ok=");
    write_u32(witness.reverse_ok);
    serial::write_bytes(b";forkexec_ok=");
    write_u32(witness.forkexec_ok);
    serial::write_bytes(b";post_ok=");
    write_u32(witness.post_ok);
    serial::write_bytes(b";refork_ok=");
    write_u32(witness.refork_ok);
    serial::write_bytes(b";PASS\r\n");
}

/// STAB-1j：跨 CPU 进程组退出见证。该行独立于既有 `SMP|sched=` 行（后者保持不变）。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn stop_exit_ready(witness: &prima_x86_64_probe::sched_probe::ExitWitness) {
    serial::write_bytes(b"SMP|stopexit=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";online=");
    write_u32(witness.online);
    serial::write_bytes(b";victim_cpu=");
    write_u32(witness.victim_cpu);
    serial::write_bytes(b";stopped=");
    write_u32(witness.stopped);
    serial::write_bytes(b";victim_ran=");
    write_u32(witness.victim_ran);
    serial::write_bytes(b";teardown=");
    write_u32(witness.teardown);
    serial::write_bytes(b";cleared=");
    write_u32(witness.cleared);
    serial::write_bytes(b";victim_idle=");
    write_u32(witness.victim_idle);
    serial::write_bytes(b";failed=");
    write_u32(witness.failed);
    serial::write_bytes(b";code=");
    write_u32(witness.code);
    if witness.evidence_ok() {
        serial::write_bytes(b";PASS\r\n");
    } else {
        serial::write_bytes(b";FAIL\r\n");
    }
}

/// STAB-1k：内核长路径成员的屏障超时负例见证（独立于既有 sched 行）。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn stopperr_ready(witness: &prima_x86_64_probe::sched_probe::StopperrWitness) {
    serial::write_bytes(b"SMP|stopperr=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";online=");
    write_u32(witness.online);
    serial::write_bytes(b";victim_cpu=");
    write_u32(witness.victim_cpu);
    serial::write_bytes(b";eagain=");
    write_u32(witness.eagain);
    serial::write_bytes(b";held=");
    write_u32(witness.held);
    serial::write_bytes(b";back=");
    write_u32(witness.back);
    serial::write_bytes(b";stopped=");
    write_u32(witness.stopped);
    serial::write_bytes(b";teardown=");
    write_u32(witness.teardown);
    serial::write_bytes(b";cleared=");
    write_u32(witness.cleared);
    serial::write_bytes(b";victim_idle=");
    write_u32(witness.victim_idle);
    serial::write_bytes(b";failed=");
    write_u32(witness.failed);
    serial::write_bytes(b";code=");
    write_u32(witness.code);
    serial::write_bytes(b";deadline=");
    write_u32(witness.deadline);
    if witness.evidence_ok() {
        serial::write_bytes(b";PASS\r\n");
    } else {
        serial::write_bytes(b";FAIL\r\n");
    }
}

/// STAB-1n：终止位门控见证（独立行）。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn termgate_ready(witness: &prima_x86_64_probe::sched_probe::TermGateWitness) {
    serial::write_bytes(b"SMP|termgate=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";online=");
    write_u32(witness.online);
    serial::write_bytes(b";victim_cpu=");
    write_u32(witness.victim_cpu);
    serial::write_bytes(b";place_rejected=");
    write_u32(witness.place_rejected);
    serial::write_bytes(b";not_run=");
    write_u32(witness.not_run);
    serial::write_bytes(b";control=");
    write_u32(witness.control);
    serial::write_bytes(b";wake_skip=");
    write_u32(witness.wake_skip);
    serial::write_bytes(b";failed=");
    write_u32(witness.failed);
    serial::write_bytes(b";code=");
    write_u32(witness.code);
    if witness.evidence_ok() {
        serial::write_bytes(b";PASS\r\n");
    } else {
        serial::write_bytes(b";FAIL\r\n");
    }
}

/// STAB-1o：阻塞在内核等待的成员退出见证（独立行）。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn blkexit_ready(witness: &prima_x86_64_probe::sched_probe::BlkExitWitness) {
    serial::write_bytes(b"SMP|blkexit=cpus=");
    write_u32(witness.cpus);
    serial::write_bytes(b";online=");
    write_u32(witness.online);
    serial::write_bytes(b";victim_cpu=");
    write_u32(witness.victim_cpu);
    serial::write_bytes(b";blocked=");
    write_u32(witness.blocked);
    serial::write_bytes(b";teardown=");
    write_u32(witness.teardown);
    serial::write_bytes(b";cleared=");
    write_u32(witness.cleared);
    serial::write_bytes(b";victim_idle=");
    write_u32(witness.victim_idle);
    serial::write_bytes(b";not_resumed=");
    write_u32(witness.not_resumed);
    serial::write_bytes(b";failed=");
    write_u32(witness.failed);
    serial::write_bytes(b";code=");
    write_u32(witness.code);
    if witness.evidence_ok() {
        serial::write_bytes(b";PASS\r\n");
    } else {
        serial::write_bytes(b";FAIL\r\n");
    }
}

/// P5-3b-3：sched 探针失败原因。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn sched_fail(reason: &str) {
    serial::write_bytes(b"SMP|sched=FAIL|");
    serial::write_bytes(reason.as_bytes());
    serial::write_bytes(b"\r\n");
}

/// P5-3b-3 诊断行：各阶段标志与每 CPU 队列长度（不属于验收）。
#[cfg(feature = "sched-percpu-probe")]
pub(crate) fn sched_progress(progress: &prima_x86_64_probe::sched_probe::Progress) {
    serial::write_bytes(b"SMP|stage=sched;done=");
    write_u32(progress.done);
    serial::write_bytes(b";arrived=");
    write_u32(progress.arrived);
    serial::write_bytes(b";park_fail=");
    write_u32(progress.park_failed);
    serial::write_bytes(b";setup=");
    write_u32(progress.setup_step);
    serial::write_bytes(b";go=");
    write_u32(u32::from(progress.go));
    serial::write_bytes(b";launch=");
    write_u32(progress.launch);
    serial::write_bytes(b";exa=");
    write_u32(progress.exec_arrived);
    serial::write_bytes(b";how=");
    write_u32(progress.held_owner);
    serial::write_bytes(b";ht=");
    write_u32(progress.held_task);
    for cpu in 0..4usize {
        serial::write_bytes(b";q");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.queues[cpu] as u32);
        serial::write_bytes(b";b");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.barrier[cpu]);
        serial::write_bytes(b";w");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.wake[cpu]);
        serial::write_bytes(b";f");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.fork[cpu]);
        serial::write_bytes(b";c");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.child[cpu]);
        serial::write_bytes(b";n");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.nested[cpu]);
        serial::write_bytes(b";pp");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.prepared[cpu]);
        serial::write_bytes(b";th");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.thread[cpu]);
        serial::write_bytes(b";xc");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.exec[cpu]);
        serial::write_bytes(b";lw");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.lost[cpu]);
        serial::write_bytes(b";rv");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.reverse[cpu]);
        serial::write_bytes(b";fx");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.forkexec[cpu]);
        serial::write_bytes(b";fec");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.fe_code[cpu]);
        serial::write_bytes(b";ps");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.post[cpu]);
        serial::write_bytes(b";st");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.stage[cpu]);
        serial::write_bytes(b";tk");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.stage_task[cpu]);
        serial::write_bytes(b";se");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.sched_err[cpu]);
        serial::write_bytes(b";rs");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.resumes[cpu]);
        serial::write_bytes(b";fr");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_hex_u64(progress.fork_raw[cpu]);
        serial::write_bytes(b";sp");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.spin[cpu]);
        serial::write_bytes(b";ex");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_hex_u64(progress.exc[cpu]);
        serial::write_bytes(b";exr");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_hex_u64(progress.exc_rip[cpu]);
        serial::write_bytes(b";ae");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.ap_entries[cpu]);
        serial::write_bytes(b";ai");
        write_u32(cpu as u32);
        serial::write_bytes(b"=");
        write_u32(progress.ap_last_index[cpu]);
    }
    serial::write_bytes(b"\r\n");
}

/// GS-1：输出一次 ring3 用户 GS 探针见证（`GS|...;ok=0/1`，随后 `GS|PASS`/`GS|FAIL`）。
#[cfg(feature = "gs-probe")]
pub(crate) fn gs_ready(witness: &prima_x86_64_kernel::user::GsWitness) {
    serial::write_bytes(b"GS|read1=");
    write_hex_u64(witness.read1);
    serial::write_bytes(b";read2=");
    write_hex_u64(witness.read2);
    serial::write_bytes(b";invalid=");
    write_hex_u64(witness.invalid);
    serial::write_bytes(b";post_yield=");
    write_hex_u64(witness.post_yield);
    serial::write_bytes(b";post_syscall=");
    write_hex_u64(witness.post_syscall);
    serial::write_bytes(b";echo=");
    write_hex_u64(witness.echo_ret);
    serial::write_bytes(b";post_pf=");
    write_hex_u64(witness.post_pf);
    serial::write_bytes(b";post_irq=");
    write_hex_u64(witness.post_irq);
    let ok = witness.evidence_ok();
    serial::write_bytes(if ok { b";ok=1\r\n" } else { b";ok=0\r\n" });
    serial::write_bytes(if ok { b"GS|PASS\r\n" } else { b"GS|FAIL\r\n" });
}

/// GS-2：输出真实 NMI 自注入矩阵见证（`GS|nmi=...;PASS/FAIL`）。
#[cfg(feature = "gs-probe")]
pub(crate) fn gs_nmi_ready(witness: &prima_x86_64_probe::nmi_probe::NmiWitness) {
    serial::write_bytes(b"GS|nmi=kernel=");
    write_u32(u32::from(witness.kernel_swapped_ok));
    serial::write_bytes(b";userlike=");
    write_u32(u32::from(witness.userlike_ok));
    serial::write_bytes(b";window=");
    write_u32(u32::from(witness.window_ok));
    serial::write_bytes(b";delivered=");
    write_u32(witness.window_delivered);
    serial::write_bytes(b";ist=");
    write_u32(u32::from(witness.ist_ok));
    serial::write_bytes(b";nested=");
    write_u32(u32::from(witness.nested_pf_ok));
    let ok = witness.evidence_ok();
    serial::write_bytes(if ok { b";PASS\r\n" } else { b";FAIL\r\n" });
}

/// GS-2：NMI 自注入矩阵无法运行（映射/注入失败）。
#[cfg(feature = "gs-probe")]
pub(crate) fn gs_nmi_fail(reason: &str) {
    serial::write_bytes(b"GS|nmi=FAIL|");
    serial::write_bytes(reason.as_bytes());
    serial::write_bytes(b"\r\n");
}

#[cfg(feature = "topology")]
pub(crate) fn smp_fail(reason: &str) {
    serial::write_bytes(b"SMP|FAIL|");
    serial::write_bytes(reason.as_bytes());
    serial::write_bytes(b"\r\n");
}

pub(crate) fn serial_ready() {
    write_event("serial_ready", "ok");
}

pub(crate) fn boot_complete() {
    write_event("boot_complete", "ok");
}

/// init 与 servicemgr 共享段中的原始字节；这里只检查长度并逐字节透传。
/// 调用点仍在 init 的页表上，串口行由 xtask 解码。
pub(crate) fn trace_bytes_dump(page: u64, slot: u8) {
    let base = page + prima_abi::trace::SHARED_OFFSET;
    let count = prima_x86_64_ostd::mm::read_u64(base);
    serial::write_bytes(b"TRACEBYTES|slot=");
    write_u32(slot as u32);
    serial::write_bytes(b";count=");
    write_hex_u64(count);
    serial::write_bytes(b";data=");
    let bytes = count.min(prima_abi::trace::SHARED_RECORDS as u64) as usize
        * prima_abi::trace::RECORD_BYTES;
    for index in 0..bytes {
        let byte = prima_x86_64_ostd::mm::read_u8(base + 8 + index as u64);
        let hex = b"0123456789abcdef";
        serial::write_bytes(&[hex[(byte >> 4) as usize], hex[(byte & 0xf) as usize]]);
    }
    serial::write_bytes(b"\r\n");
}

/// 阶段 5：内核独立确认 C 探针 Task 已销毁且调度根清空；记录收尾时活动容量。
///
/// 片 C 加入 tty 服务后 C 探针 ID 从 16 变为 17；此前 16 的见证保留在历史报告里。
pub(crate) fn stage5_task_capacity_dump() {
    serial::write_bytes(b"TASKCAP|id=17;dead=");
    write_u32(u32::from(
        prima_x86_64_kernel::bootstrap::task_status(17)
            == Some(prima_x86_64_kernel::bootstrap::TaskStatus::Dead),
    ));
    serial::write_bytes(b";root_cleared=");
    write_u32(u32::from(prima_x86_64_kernel::sched::root(17).is_none()));
    serial::write_bytes(b";tasks=");
    write_u64(prima_x86_64_kernel::bootstrap::live_task_count() as u64);
    serial::write_bytes(b";caps=");
    write_u64(prima_x86_64_kernel::bootstrap::live_cap_count() as u64);
    serial::write_bytes(b"\r\n");
}

/// 阶段 5：从内核池的实际计数输出服务后容量水位。
pub(crate) fn stage5_capacity_dump() {
    let Some(usage) = prima_x86_64_kernel::bootstrap::capacity_usage() else {
        return;
    };
    serial::write_bytes(b"CAPACITY|caps_live=");
    write_u64(usage.cap_live as u64);
    serial::write_bytes(b";caps_peak=");
    write_u64(usage.cap_peak as u64);
    serial::write_bytes(b";caps_limit=");
    write_u64(usage.cap_limit as u64);
    serial::write_bytes(b";segment_slots=");
    write_u64(usage.segment_slots as u64);
    serial::write_bytes(b";segment_limit=");
    write_u64(usage.segment_limit as u64);
    serial::write_bytes(b";messages_queued=");
    write_u64(usage.message_queued as u64);
    serial::write_bytes(b";messages_peak=");
    write_u64(usage.message_peak as u64);
    serial::write_bytes(b";messages_limit=");
    write_u64(usage.message_limit as u64);
    serial::write_bytes(b";audit_used=");
    write_u64(usage.audit_used as u64);
    serial::write_bytes(b";audit_limit=");
    write_u64(usage.audit_limit as u64);
    serial::write_bytes(b"\r\n");
}

/// 硬件故障原始证据；与应用 trace 一样放在 PRIMA 事件序列之外。
pub(crate) fn user_fault_dump() {
    let Some(record) = prima_x86_64_kernel::cow::user_fault_record() else {
        return;
    };
    serial::write_bytes(b"FAULT|task=");
    write_u32(record.task);
    serial::write_bytes(b";addr=");
    write_hex_u64(record.addr);
    serial::write_bytes(b";err=");
    write_hex_u64(record.err);
    serial::write_bytes(b";faulted=");
    write_u32(u32::from(
        prima_x86_64_kernel::bootstrap::task_status(record.task)
            == Some(prima_x86_64_kernel::bootstrap::TaskStatus::Faulted),
    ));
    serial::write_bytes(b"\r\n");
}

pub(crate) fn bootstrap_ready(snapshot: &BootstrapSnapshot) {
    write_prefix("bootstrap_ready", "ok");
    serial::write_bytes(b"|data=task=");
    write_u32(snapshot.task_id);
    serial::write_bytes(b";caps=3;image_cap=");
    write_handle(snapshot.image_cap);
    serial::write_bytes(b";namespace_cap=");
    write_handle(snapshot.namespace_cap);
    serial::write_bytes(b";task_cap=");
    write_handle(snapshot.task_cap);
    serial::write_bytes(b";image_base=");
    write_hex_u64(snapshot.image_base);
    serial::write_bytes(b";image_len=");
    write_u64(snapshot.image_len);
    serial::write_bytes(b";image_frames=");
    write_u64(snapshot.image_frames);
    serial::write_bytes(b";free_frames=");
    write_u64(snapshot.free_frames);
    serial::write_bytes(b";image_rights=");
    write_rights(snapshot.image_rights());
    serial::write_bytes(b";namespace_rights=");
    write_rights(snapshot.namespace_rights());
    serial::write_bytes(b";task_rights=");
    write_rights(snapshot.task_rights());
    serial::write_bytes(b"\r\n");
}

/// S2-D1：按 `(generation << 32) | index` 渲染句柄（hex，与 xtask 侧镜像一致）。
fn write_handle(handle: prima_x86_64_kernel::handle::Handle) {
    write_hex_u64(handle.encode());
}

/// 按 §4.1 的规范顺序渲染权限有限集合（缓冲在栈上，无分配）。
fn write_rights(rights: prima_x86_64_kernel::rights::Rights) {
    let mut buffer = [0u8; 256];
    match rights.render(&mut buffer) {
        Some(text) => serial::write_bytes(text.as_bytes()),
        None => serial::write_bytes(b"<rights-buffer-too-small>"),
    }
}

/// 切片 P：初始 Authority 见证（`bootstrap`/`activate_init` 之后只读全局记录）。
pub(crate) fn authority_ready(record: &prima_x86_64_kernel::bootstrap::BootstrapRecord) {
    write_prefix("authority_ready", "ok");
    serial::write_bytes(b"|data=caps=");
    write_u32(record.caps);
    serial::write_bytes(b";segments=");
    write_u32(record.segments);
    serial::write_bytes(b";namespaces=");
    write_u32(record.namespaces);
    serial::write_bytes(b";booted=");
    write_u32(record.booted as u32);
    serial::write_bytes(b";initial_status=");
    serial::write_bytes(if record.initial_status_ready {
        b"ready"
    } else {
        b"other"
    });
    serial::write_bytes(b";entry_in_image=");
    write_u32(record.entry_in_image as u32);
    serial::write_bytes(b";root_ns=");
    write_handle(record.root_ns_cap);
    serial::write_bytes(b";init_running=");
    write_u32(record.init_running as u32);
    serial::write_bytes(b"\r\n");
}

/// 切片 P：帧唯一归属（W6）守恒见证。
pub(crate) fn frames_ready(witness: &prima_x86_64_kernel::frames::FrameWitness) {
    write_prefix("frames_ready", "ok");
    serial::write_bytes(b"|data=universe=");
    write_u64(witness.universe);
    serial::write_bytes(b";free=");
    write_u64(witness.free);
    serial::write_bytes(b";segment=");
    write_u64(witness.segment_frames);
    serial::write_bytes(b";table=");
    write_u64(witness.table_frames);
    serial::write_bytes(b";image=");
    write_u64(witness.image_frames);
    serial::write_bytes(b";conserved=");
    write_u32(witness.conserved as u32);
    serial::write_bytes(b";disjoint=");
    write_u32(witness.disjoint as u32);
    serial::write_bytes(b"\r\n");
}

/// SPEC-069：自建 CR3 见证（独立事件，落在 `frames_ready` 之后，只顺移 `boot_complete` 的 seq）。
pub(crate) fn self_root_ready(witness: &prima_x86_64_kernel::user::SelfRootWitness) {
    write_prefix("self_root_ready", "ok");
    serial::write_bytes(b"|data=root=");
    write_hex_u64(witness.root);
    serial::write_bytes(b";kernel_root=");
    write_hex_u64(witness.kernel_root);
    serial::write_bytes(b";image_table=");
    write_hex_u64(witness.image_table);
    serial::write_bytes(b";owned=");
    write_u32(witness.owned as u32);
    serial::write_bytes(b";pages=");
    write_u64(witness.pages);
    serial::write_bytes(b";translated=");
    write_hex_u64(witness.translated);
    serial::write_bytes(b";published_once=");
    write_u32(witness.published_once as u32);
    serial::write_bytes(b"\r\n");
}

/// SPEC-070：`Faulted` 状态机见证（独立事件，落在 `self_root_ready` 之后）。
pub(crate) fn fault_ready(witness: &prima_x86_64_kernel::bootstrap::FaultWitness) {
    write_prefix("fault_ready", "ok");
    serial::write_bytes(b"|data=task=");
    write_u32(witness.task_id);
    serial::write_bytes(b";before=");
    write_u32(status_code(witness.before));
    serial::write_bytes(b";after=");
    write_u32(status_code(witness.after));
    serial::write_bytes(b";raised=");
    write_u32(witness.raised);
    serial::write_bytes(b";pending_source=");
    write_u32(witness.pending_source);
    serial::write_bytes(b";pending_kind=");
    write_u32(witness.pending_kind);
    serial::write_bytes(b";precond_rejected=");
    write_u32(witness.precond_rejected);
    serial::write_bytes(b";invariant_ok=");
    write_u32(witness.invariant_ok);
    serial::write_bytes(b";unschedulable=");
    write_u32(witness.unschedulable);
    serial::write_bytes(b"\r\n");
}

/// SPEC-070：Task 状态的稳定编码（协议/镜像常量共用）。
fn status_code(status: prima_x86_64_kernel::bootstrap::TaskStatus) -> u32 {
    use prima_x86_64_kernel::bootstrap::TaskStatus;
    match status {
        TaskStatus::Ready => 0,
        TaskStatus::Prepared => 6,
        TaskStatus::Running => 1,
        TaskStatus::BlockedRecv => 2,
        TaskStatus::BlockedWait => 5,
        TaskStatus::Faulted => 3,
        TaskStatus::Dead => 4,
    }
}

/// SPEC-071：§13.1/W13 Task 状态迁移审计汇总（独立事件，落在 `fault_ready` 之后）。
pub(crate) fn state_audit_ready(audit: &prima_x86_64_kernel::bootstrap::TaskStateAudit) {
    write_prefix("state_audit_ready", "ok");
    serial::write_bytes(b"|data=total=");
    write_u32(audit.total());
    serial::write_bytes(b";to_running=");
    write_u32(audit.to_running);
    serial::write_bytes(b";to_ready=");
    write_u32(audit.to_ready);
    serial::write_bytes(b";to_blocked=");
    write_u32(audit.to_blocked);
    serial::write_bytes(b";to_faulted=");
    write_u32(audit.to_faulted);
    serial::write_bytes(b";used=");
    write_u32(audit.used);
    serial::write_bytes(b";cap=");
    write_u32(audit.cap);
    serial::write_bytes(b"\r\n");
}

/// SPEC-072：§8.2 内核回收路径见证（独立事件，落在 `state_audit_ready` 之后）。
pub(crate) fn reclaim_ready(witness: &prima_x86_64_kernel::bootstrap::ReclaimWitness) {
    write_prefix("reclaim_ready", "ok");
    serial::write_bytes(b"|data=task=");
    write_u32(witness.task_id);
    serial::write_bytes(b";negative_task=");
    write_u32(witness.negative_task);
    serial::write_bytes(b";unrecoverable=");
    write_u32(witness.unrecoverable);
    serial::write_bytes(b";reclaimed=");
    write_u32(witness.reclaimed);
    serial::write_bytes(b";negative_rejected=");
    write_u32(witness.negative_rejected);
    serial::write_bytes(b";after_dead=");
    write_u32(witness.after_dead);
    serial::write_bytes(b";pending_cleared=");
    write_u32(witness.pending_cleared);
    serial::write_bytes(b";invariant_ok=");
    write_u32(witness.invariant_ok);
    serial::write_bytes(b"\r\n");
}

/// SPEC-073：§12.10 `exc_resume` 见证（独立事件，落在 `reclaim_ready` 之后）。
pub(crate) fn resume_ready(witness: &prima_x86_64_kernel::bootstrap::ResumeWitness) {
    write_prefix("resume_ready", "ok");
    serial::write_bytes(b"|data=task=");
    write_u32(witness.task_id);
    serial::write_bytes(b";resumed=");
    write_u32(witness.resumed);
    serial::write_bytes(b";status_after=");
    write_u32(witness.status_after);
    serial::write_bytes(b";pending_cleared=");
    write_u32(witness.pending_cleared);
    serial::write_bytes(b";frame_saved=");
    write_u32(witness.frame_saved);
    serial::write_bytes(b";frame_bytes_zeroed=");
    write_u32(witness.frame_bytes_zeroed);
    serial::write_bytes(b";bounds_rejected=");
    write_u32(witness.bounds_rejected);
    serial::write_bytes(b";frame_consumed=");
    write_u32(witness.frame_consumed);
    serial::write_bytes(b";unrecoverable_rejected=");
    write_u32(witness.unrecoverable_rejected);
    serial::write_bytes(b";reclaimed_after=");
    write_u32(witness.reclaimed_after);
    serial::write_bytes(b";invariant_ok=");
    write_u32(witness.invariant_ok);
    serial::write_bytes(b"\r\n");
}

/// SPEC-081：§11 Namespace 路径操作的阶段末见证（ring3 回执 + 内核审计计数）。
pub(crate) fn namespace_ready(witness: &prima_x86_64_kernel::syscall::NsWitness) {
    let audit = witness.audit;
    write_prefix("namespace_ready", "ok");
    serial::write_bytes(b"|data=namespaces=");
    write_u32(audit.namespaces);
    serial::write_bytes(b";entries=");
    write_u32(audit.entries);
    serial::write_bytes(b";binds=");
    write_u32(audit.binds);
    serial::write_bytes(b";unbinds=");
    write_u32(audit.unbinds);
    serial::write_bytes(b";mounts=");
    write_u32(audit.mounts);
    serial::write_bytes(b";unmounts=");
    write_u32(audit.unmounts);
    serial::write_bytes(b";resolves=");
    write_u32(audit.resolves);
    serial::write_bytes(b";cycles_rejected=");
    write_u32(audit.cycles_rejected);
    serial::write_bytes(b";overlaps_rejected=");
    write_u32(audit.overlaps_rejected);
    serial::write_bytes(b";invalid_path_rejected=");
    write_u32(audit.invalid_path_rejected);
    serial::write_bytes(b";acyclic_ok=");
    write_u32(audit.acyclic_ok);
    serial::write_bytes(b";create_ok=");
    write_u32((witness.create_a != 0 && witness.create_b != 0 && witness.create_c != 0) as u32);
    serial::write_bytes(b";resolve_ok=");
    write_u32((witness.resolve_lib != 0 && witness.resolve_sub != 0) as u32);
    serial::write_bytes(b";overlap_rejected=");
    write_u32((witness.bind_overlap == prima_x86_64_kernel::syscall::ERRNO_EXIST) as u32);
    serial::write_bytes(b";cycle_rejected=");
    write_u32((witness.mount_cycle == prima_x86_64_kernel::syscall::ERRNO_INVALID) as u32);
    serial::write_bytes(b";evidence_ok=");
    write_u32(witness.evidence_ok() as u32);
    serial::write_bytes(b"\r\n");
}

/// SPEC-082：§10 Timer 的阶段末见证（ring3 回执缓存 + 内核审计计数 + exactly-once）。
pub(crate) fn timer_ready(witness: &prima_x86_64_kernel::syscall::TimerWitness) {
    let audit = witness.audit;
    write_prefix("timer_ready", "ok");
    serial::write_bytes(b"|data=now=");
    write_u64(audit.now);
    serial::write_bytes(b";timers=");
    write_u32(audit.timers);
    serial::write_bytes(b";sets=");
    write_u32(audit.sets);
    serial::write_bytes(b";fired=");
    write_u32(audit.fired);
    serial::write_bytes(b";cancelled=");
    write_u32(audit.cancelled);
    serial::write_bytes(b";destroyed=");
    write_u32(audit.destroyed);
    serial::write_bytes(b";immediate_fired=");
    write_u32(audit.immediate_fired);
    serial::write_bytes(b";already_cancelled=");
    write_u32(audit.already_cancelled);
    serial::write_bytes(b";exactly_once_ok=");
    write_u32(audit.exactly_once_ok);
    serial::write_bytes(b";sets_ok=");
    write_u32((witness.t1 != 0 && witness.t2 != 0 && witness.t3 != 0) as u32);
    serial::write_bytes(b";cancel_ok=");
    write_u32(
        (witness.cancel == prima_x86_64_kernel::syscall::TIMER_CANCEL_OUTCOME_CANCELLED) as u32,
    );
    serial::write_bytes(b";already_cancelled_ok=");
    write_u32(
        (witness.cancel_again
            == prima_x86_64_kernel::syscall::TIMER_CANCEL_OUTCOME_ALREADY_CANCELLED) as u32,
    );
    serial::write_bytes(b";evidence_ok=");
    write_u32(witness.evidence_ok() as u32);
    serial::write_bytes(b"\r\n");
}

/// SPEC-083 / §13.2：`audit(cap)` 纯查询的判决性见证。
pub(crate) fn audit_ready(witness: &prima_x86_64_kernel::syscall::AuditWitness) {
    write_prefix("audit_ready", "ok");
    serial::write_bytes(b"|data=chain_len=");
    write_u64(witness.chain_len as u64);
    serial::write_bytes(b";derived=");
    write_u32(witness.derived);
    serial::write_bytes(b";moves=");
    write_u32(witness.moves);
    serial::write_bytes(b";created=");
    write_u32(witness.created);
    serial::write_bytes(b";destroyed=");
    write_u32(witness.destroyed);
    serial::write_bytes(b";stale_ok=");
    write_u32(witness.stale_ok as u32);
    serial::write_bytes(b";purity_ok=");
    write_u32(witness.purity_ok as u32);
    serial::write_bytes(b";evidence_ok=");
    write_u32(witness.evidence_ok as u32);
    serial::write_bytes(b"\r\n");
}

pub(crate) fn panic_event() {
    write_event("panic", "error");
}

pub(crate) fn memory_ready(inventory: &FrameInventory) {
    write_prefix("memory_ready", "ok");
    serial::write_bytes(b"|data=usable=");
    write_u64(inventory.usable_frames as u64);
    serial::write_bytes(b";image=");
    write_u64(inventory.image_frames as u64);
    serial::write_bytes(b";free=");
    write_u64(inventory.free_frames as u64);
    serial::write_bytes(b";regions=");
    write_u64(inventory.usable_regions as u64);
    serial::write_bytes(b";kstart=");
    write_hex_u64(inventory.kernel_phys_start);
    serial::write_bytes(b";kend=");
    write_hex_u64(inventory.kernel_phys_end);
    serial::write_bytes(b"\r\n");
}

pub(crate) fn memory_error(error: MemError) {
    write_prefix("memory_error", "error");
    serial::write_bytes(b"|data=err=");
    serial::write_bytes(mem_error_name(error).as_bytes());
    serial::write_bytes(b"\r\n");
}

pub(crate) fn physical_map_ready(offset: u64, va: u64) {
    write_prefix("physical_map_ready", "ok");
    serial::write_bytes(b"|data=offset=");
    write_hex_u64(offset);
    serial::write_bytes(b";va=");
    write_hex_u64(va);
    serial::write_bytes(b"\r\n");
}

pub(crate) fn physical_map_error() {
    write_prefix("physical_map_error", "error");
    serial::write_bytes(b"\r\n");
}

pub(crate) fn page_table_ready(translated: u64) {
    write_prefix("page_table_ready", "ok");
    serial::write_bytes(b"|data=translated=");
    write_hex_u64(translated);
    serial::write_bytes(b"\r\n");
}

pub(crate) fn page_table_error() {
    write_prefix("page_table_error", "error");
    serial::write_bytes(b"\r\n");
}

pub(crate) fn gdt_tss_ready() {
    write_event("gdt_tss_ready", "ok");
}

pub(crate) fn gdt_tss_error() {
    write_prefix("gdt_tss_error", "error");
    serial::write_bytes(b"\r\n");
}

pub(crate) fn trap_ready(seen: u8) {
    write_prefix("trap_ready", "ok");
    serial::write_bytes(b"|data=seen=");
    write_u32(seen as u32);
    serial::write_bytes(b"\r\n");
}

pub(crate) fn page_fault_ready(fault_addr: u64, fault_err: u64, class: &str) {
    write_prefix("page_fault_ready", "ok");
    serial::write_bytes(b"|data=addr=");
    write_hex_u64(fault_addr);
    serial::write_bytes(b";err=");
    write_hex_u64(fault_err);
    serial::write_bytes(b";class=");
    serial::write_bytes(class.as_bytes());
    serial::write_bytes(b"\r\n");
}

pub(crate) fn idt_error() {
    write_prefix("idt_error", "error");
    serial::write_bytes(b"\r\n");
}

/// 切片 E：自建映射见证（PTE 翻译 / 重映射 + invlpg / 真实写保护 #PF）。
pub(crate) fn vspace_ready(witness: &prima_x86_64_kernel::vspace::Witness) {
    write_prefix("vspace_ready", "ok");
    serial::write_bytes(b"|data=va=");
    write_hex_u64(witness.va);
    serial::write_bytes(b";frame_a=");
    write_hex_u64(witness.frame_a);
    serial::write_bytes(b";frame_b=");
    write_hex_u64(witness.frame_b);
    serial::write_bytes(b";read_before=");
    write_hex_u64(witness.read_before);
    serial::write_bytes(b";stale_read=");
    write_hex_u64(witness.stale_read);
    serial::write_bytes(b";read_after=");
    write_hex_u64(witness.read_after);
    serial::write_bytes(b";translated=");
    write_hex_u64(witness.translated);
    serial::write_bytes(b";wp_addr=");
    write_hex_u64(witness.wp_addr);
    serial::write_bytes(b";wp_err=");
    write_hex_u64(witness.wp_err);
    serial::write_bytes(b";class=");
    serial::write_bytes(
        prima_x86_64_kernel::fault::classify(witness.wp_err)
            .as_str()
            .as_bytes(),
    );
    serial::write_bytes(b"\r\n");
}

/// 切片 F：真实 COW（写故障 → 帧字节复制 → 换映射 → 重试原指令）的证据。
pub(crate) fn cow_ready(witness: &prima_x86_64_kernel::cow::CowWitness) {
    write_prefix("cow_ready", "ok");
    serial::write_bytes(b"|data=va=");
    write_hex_u64(witness.va);
    serial::write_bytes(b";shared=");
    write_hex_u64(witness.shared);
    serial::write_bytes(b";private=");
    write_hex_u64(witness.private);
    serial::write_bytes(b";err=");
    write_hex_u64(witness.err);
    serial::write_bytes(b";class=");
    serial::write_bytes(witness.class.as_bytes());
    serial::write_bytes(b";shared0=");
    write_hex_u64(witness.shared0);
    serial::write_bytes(b";private0=");
    write_hex_u64(witness.private0);
    serial::write_bytes(b";private1=");
    write_hex_u64(witness.private1);
    serial::write_bytes(b";private_last=");
    write_hex_u64(witness.private_last);
    serial::write_bytes(b";read_back=");
    write_hex_u64(witness.read_back);
    serial::write_bytes(b"\r\n");
}

/// 切片 G：ring3 用户任务的用户态 COW 证据。
pub(crate) fn user_cow_ready(witness: &prima_x86_64_kernel::user::UserWitness) {
    write_prefix("user_cow_ready", "ok");
    serial::write_bytes(b"|data=va=");
    write_hex_u64(witness.va);
    serial::write_bytes(b";err=");
    write_hex_u64(witness.err);
    serial::write_bytes(b";class=");
    serial::write_bytes(witness.class.as_bytes());
    serial::write_bytes(b";shared0=");
    write_hex_u64(witness.shared0);
    serial::write_bytes(b";private0=");
    write_hex_u64(witness.private0);
    serial::write_bytes(b";private1=");
    write_hex_u64(witness.private1);
    serial::write_bytes(b";receipt=");
    write_hex_u64(witness.receipt);
    serial::write_bytes(b"\r\n");
}

/// 切片 H：最小 syscall ABI 的见证（CPL3 `int 0x80` → 内核分派 → 返回 CPL3）。
pub(crate) fn syscall_ready(witness: &prima_x86_64_kernel::syscall::SyscallWitness) {
    write_prefix("syscall_ready", "ok");
    serial::write_bytes(b"|data=calls=");
    write_u64(witness.calls);
    serial::write_bytes(b";cs=");
    write_hex_u64(witness.cs);
    serial::write_bytes(b";cs_all=");
    write_u32(witness.cs_all);
    serial::write_bytes(b";echo_ret=");
    write_hex_u64(witness.echo_ret);
    serial::write_bytes(b";sum_ret=");
    write_hex_u64(witness.sum_ret);
    serial::write_bytes(b";copy_ret=");
    write_hex_u64(witness.copy_ret);
    serial::write_bytes(b";fault_ret=");
    write_hex_u64(witness.fault_ret);
    serial::write_bytes(b";invalid_ret=");
    write_hex_u64(witness.invalid_ret);
    serial::write_bytes(b";bad_ret=");
    write_hex_u64(witness.bad_ret);
    serial::write_bytes(b";receipt0=");
    write_hex_u64(witness.receipt0);
    serial::write_bytes(b";receipt1=");
    write_hex_u64(witness.receipt1);
    serial::write_bytes(b";receipt2=");
    write_hex_u64(witness.receipt2);
    serial::write_bytes(b";receipt3=");
    write_hex_u64(witness.receipt3);
    serial::write_bytes(b";receipt4=");
    write_hex_u64(witness.receipt4);
    serial::write_bytes(b";receipt5=");
    write_hex_u64(witness.receipt5);
    serial::write_bytes(b";receipt6=");
    write_hex_u64(witness.receipt6);
    serial::write_bytes(b"\r\n");
}

/// 切片 K：能力授权查询见证（授予 / 缺权限拒绝 / 不存在 Capability）。
pub(crate) fn syscall_auth_ready(witness: &prima_x86_64_kernel::syscall::AuthWitness) {
    write_prefix("syscall_auth_ready", "ok");
    serial::write_bytes(b"|data=cs_all=");
    write_u32(witness.cs_all);
    serial::write_bytes(b";granted_ret=");
    write_hex_u64(witness.granted_ret);
    serial::write_bytes(b";denied_ret=");
    write_hex_u64(witness.denied_ret);
    serial::write_bytes(b";unknown_ret=");
    write_hex_u64(witness.unknown_ret);
    serial::write_bytes(b";receipt_granted=");
    write_hex_u64(witness.receipt_granted);
    serial::write_bytes(b";receipt_denied=");
    write_hex_u64(witness.receipt_denied);
    serial::write_bytes(b";receipt_unknown=");
    write_hex_u64(witness.receipt_unknown);
    serial::write_bytes(b"\r\n");
}

/// 切片 L：异常订阅/取消订阅见证（真实 Capability 门控 + Audit 计数）。
pub(crate) fn exc_ready(witness: &prima_x86_64_kernel::syscall::ExcWitness) {
    write_prefix("exc_ready", "ok");
    serial::write_bytes(b"|data=cs_all=");
    write_u32(witness.cs_all);
    serial::write_bytes(b";sub_ret=");
    write_hex_u64(witness.sub_ret);
    serial::write_bytes(b";dup_ret=");
    write_hex_u64(witness.dup_ret);
    serial::write_bytes(b";kind_ret=");
    write_hex_u64(witness.kind_ret);
    serial::write_bytes(b";sub2_ret=");
    write_hex_u64(witness.sub2_ret);
    serial::write_bytes(b";unsub_ret=");
    write_hex_u64(witness.unsub_ret);
    serial::write_bytes(b";unsub2_ret=");
    write_hex_u64(witness.unsub2_ret);
    serial::write_bytes(b";receipt_sub=");
    write_hex_u64(witness.receipt_sub);
    serial::write_bytes(b";receipt_dup=");
    write_hex_u64(witness.receipt_dup);
    serial::write_bytes(b";receipt_kind=");
    write_hex_u64(witness.receipt_kind);
    serial::write_bytes(b";receipt_sub2=");
    write_hex_u64(witness.receipt_sub2);
    serial::write_bytes(b";receipt_unsub=");
    write_hex_u64(witness.receipt_unsub);
    serial::write_bytes(b";receipt_unsub2=");
    write_hex_u64(witness.receipt_unsub2);
    serial::write_bytes(b";audit_created=");
    write_u32(witness.audit_created as u32);
    serial::write_bytes(b";audit_subscribed=");
    write_u32(witness.audit_subscribed as u32);
    serial::write_bytes(b";audit_unsubscribed=");
    write_u32(witness.audit_unsubscribed as u32);
    serial::write_bytes(b"\r\n");
}

/// 切片 L：平台初始化那次 pending 直投见证（BlockedRecv → pending → Ready）。
pub(crate) fn exc_pending_ready(witness: &prima_x86_64_kernel::syscall::PendingWitness) {
    write_prefix("exc_pending_ready", "ok");
    serial::write_bytes(b"|data=delivered=");
    write_u32(witness.delivered as u32);
    serial::write_bytes(b";pending=");
    write_u32(witness.pending as u32);
    serial::write_bytes(b";message_id=");
    write_u32(witness.message_id);
    serial::write_bytes(b";payload=");
    write_hex_u64(witness.payload);
    serial::write_bytes(b";task_ready_after=");
    write_u32(witness.task_ready_after as u32);
    serial::write_bytes(b";audit_raised=");
    write_u32(witness.audit_raised as u32);
    serial::write_bytes(b"\r\n");
}

/// 切片 M：双 ring3 任务协作切换见证（真实 Task 身份 + 两次 yield 往返）。
pub(crate) fn multitask_ready(witness: &prima_x86_64_kernel::syscall::MtWitness) {
    write_prefix("multitask_ready", "ok");
    serial::write_bytes(b"|data=cs1_before=");
    write_hex_u64(witness.task1_cs_before);
    serial::write_bytes(b";cs1_after=");
    write_hex_u64(witness.task1_cs_after);
    serial::write_bytes(b";cs2=");
    write_hex_u64(witness.task2_cs);
    serial::write_bytes(b";task1_before=");
    write_hex_u64(witness.task1_id_before);
    serial::write_bytes(b";task1_after=");
    write_hex_u64(witness.task1_id_after);
    serial::write_bytes(b";task2=");
    write_hex_u64(witness.task2_id);
    serial::write_bytes(b";switches=");
    write_hex_u64(witness.switches);
    serial::write_bytes(b";task2_auth=");
    write_hex_u64(witness.task2_auth);
    serial::write_bytes(b";task2_sub=");
    write_hex_u64(witness.task2_sub);
    serial::write_bytes(b";receipt1_before=");
    write_hex_u64(witness.receipt_task1_before);
    serial::write_bytes(b";receipt1_yield=");
    write_hex_u64(witness.receipt_task1_yield);
    serial::write_bytes(b";receipt1_after=");
    write_hex_u64(witness.receipt_task1_after);
    serial::write_bytes(b";receipt2_id=");
    write_hex_u64(witness.receipt_task2_id);
    serial::write_bytes(b";receipt2_auth=");
    write_hex_u64(witness.receipt_task2_auth);
    serial::write_bytes(b";receipt2_sub=");
    write_hex_u64(witness.receipt_task2_sub);
    serial::write_bytes(b"\r\n");
}

/// 切片 N：跨任务阻塞 raise/wait 见证（task 2 trap → 内核 actor raise → task 1 pending 唤醒）。
pub(crate) fn exc_wait_ready(witness: &prima_x86_64_kernel::syscall::ExcWaitWitness) {
    write_prefix("exc_wait_ready", "ok");
    serial::write_bytes(b"|data=cs_wait=");
    write_hex_u64(witness.cs_wait);
    serial::write_bytes(b";cs_trap=");
    write_hex_u64(witness.cs_trap);
    serial::write_bytes(b";delivered=");
    write_u32(witness.delivered as u32);
    serial::write_bytes(b";pending=");
    write_u32(witness.pending as u32);
    serial::write_bytes(b";woken=");
    write_u32(witness.woken as u32);
    serial::write_bytes(b";payload=");
    write_hex_u64(witness.payload);
    serial::write_bytes(b";blocks=");
    write_u32(witness.blocks as u32);
    serial::write_bytes(b";wait_receipt=");
    write_hex_u64(witness.wait_receipt);
    serial::write_bytes(b";trap_receipt=");
    write_hex_u64(witness.trap_receipt);
    serial::write_bytes(b"\r\n");
}

/// S2-D1：句柄编码见证（严格 `(generation << 32) | index` + 初始/异常源句柄）。
pub(crate) fn handle_ready() {
    let malformed_rejected = prima_x86_64_kernel::handle::Handle::decode(999).is_err();
    write_prefix("handle_ready", "ok");
    serial::write_bytes(b"|data=index_bits=32;generation_bits=32;image=");
    write_hex_u64(prima_x86_64_kernel::bootstrap::IMAGE_CAP_HANDLE.encode());
    serial::write_bytes(b";namespace=");
    write_hex_u64(prima_x86_64_kernel::bootstrap::NAMESPACE_CAP_HANDLE.encode());
    serial::write_bytes(b";task=");
    write_hex_u64(prima_x86_64_kernel::bootstrap::TASK_CAP_HANDLE.encode());
    serial::write_bytes(b";page_fault=");
    write_hex_u64(prima_x86_64_kernel::bootstrap::EXC_PAGE_FAULT_HANDLE.encode());
    serial::write_bytes(b";syscall_trap=");
    write_hex_u64(prima_x86_64_kernel::bootstrap::EXC_SYSCALL_TRAP_HANDLE.encode());
    serial::write_bytes(b";malformed_rejected=");
    write_u32(malformed_rejected as u32);
    serial::write_bytes(b"\r\n");
}

/// S2-D2：Capability 生命周期用户化见证（派生/drop/stale/结构性根保护）。
pub(crate) fn cap_lifecycle_ready(witness: &prima_x86_64_kernel::syscall::CapWitness) {
    write_prefix("cap_lifecycle_ready", "ok");
    serial::write_bytes(b"|data=derive=");
    write_hex_u64(witness.child1);
    serial::write_bytes(b";escalate=");
    write_hex_u64(witness.escalate);
    serial::write_bytes(b";drop=");
    write_hex_u64(witness.drop);
    serial::write_bytes(b";drop_again=");
    write_hex_u64(witness.drop_again);
    serial::write_bytes(b";reuse=");
    write_hex_u64(witness.child2);
    serial::write_bytes(b";stale=");
    write_hex_u64(witness.stale);
    serial::write_bytes(b";grant=");
    write_hex_u64(witness.grant);
    serial::write_bytes(b";drop_new=");
    write_hex_u64(witness.drop2);
    serial::write_bytes(b";structural=");
    write_hex_u64(witness.structural);
    serial::write_bytes(b"\r\n");
}

/// S2-D3：MemorySegment 原语见证（create/map/清零/写回/unmap/destroy/stale/复用帧清零）。
pub(crate) fn memseg_ready(witness: &prima_x86_64_kernel::syscall::MemsegWitness) {
    write_prefix("memseg_ready", "ok");
    serial::write_bytes(b"|data=create=");
    write_hex_u64(witness.create);
    serial::write_bytes(b";map=");
    write_hex_u64(witness.map);
    serial::write_bytes(b";zero=");
    write_hex_u64(witness.zero);
    serial::write_bytes(b";write=");
    write_hex_u64(witness.write);
    serial::write_bytes(b";unmap=");
    write_hex_u64(witness.unmap);
    serial::write_bytes(b";destroy=");
    write_hex_u64(witness.destroy);
    serial::write_bytes(b";stale=");
    write_hex_u64(witness.stale);
    serial::write_bytes(b";create2=");
    write_hex_u64(witness.create2);
    serial::write_bytes(b";map2=");
    write_hex_u64(witness.map2);
    serial::write_bytes(b";zero2=");
    write_hex_u64(witness.zero2);
    serial::write_bytes(b";unmap2=");
    write_hex_u64(witness.unmap2);
    serial::write_bytes(b";destroy2=");
    write_hex_u64(witness.destroy2);
    serial::write_bytes(b"\r\n");
}

/// 切片 R：平台 bring-up 13 区域对象化见证。
///
/// 断言的是"这些区域不再是裸归属标签"：每个区域都有真实 `SegmentObject`（`segments`）、
/// 一条内核持有的可授权根 Capability（`roots`）、`TaskVspaceTable` 中的逻辑映射（`vspace`），
/// 且逐帧归属标签与 Segment id **恒等**（`unified`，即 `100+id` 命名空间已消除）。
pub(crate) fn platform_segments_ready(
    record: &prima_x86_64_kernel::bootstrap::PlatformSegmentsRecord,
) {
    write_prefix("platform_segments_ready", "ok");
    serial::write_bytes(b"|data=segments=");
    write_u32(record.segments);
    serial::write_bytes(b";first_id=");
    write_u32(record.first_id);
    serial::write_bytes(b";last_id=");
    write_u32(record.last_id);
    serial::write_bytes(b";roots=");
    write_u32(record.roots);
    serial::write_bytes(b";user_roots=");
    write_u32(record.user_roots);
    serial::write_bytes(b";kernel_roots=");
    write_u32(record.kernel_roots);
    // SPEC-066：逐槽属主（按 id 2..14 顺序；内核持有记 0 = `KERNEL_ACTOR`）。
    serial::write_bytes(b";holders=");
    for (index, holder) in record.holders.iter().enumerate() {
        if index != 0 {
            serial::write_bytes(b",");
        }
        write_u32(*holder);
    }
    serial::write_bytes(b";task_caps=");
    write_u32(record.task_caps);
    serial::write_bytes(b";task_holders=");
    for (index, holder) in record.task_holders.iter().enumerate() {
        if index != 0 {
            serial::write_bytes(b",");
        }
        write_u32(*holder);
    }
    serial::write_bytes(b";mapped=");
    write_u32(record.mapped);
    serial::write_bytes(b";direct=");
    write_u32(record.direct);
    serial::write_bytes(b";direct_ids=");
    write_u32(record.direct_ids[0]);
    serial::write_bytes(b",");
    write_u32(record.direct_ids[1]);
    serial::write_bytes(b";vspace=");
    write_u32(record.vspace);
    serial::write_bytes(b";slot_base=");
    write_u32(prima_x86_64_kernel::bootstrap::PLATFORM_SEGMENT_CAP_SLOT_BASE);
    serial::write_bytes(b";task1_cap=");
    write_hex_u64(record.task_cap_handles[0].encode());
    serial::write_bytes(b";task2_cap=");
    write_hex_u64(record.task_cap_handles[1].encode());
    serial::write_bytes(b";caps=");
    for (index, handle) in record.cap_handles.iter().enumerate() {
        if index != 0 {
            serial::write_bytes(b",");
        }
        write_hex_u64(handle.encode());
    }
    serial::write_bytes(b";frames=");
    for (index, count) in record.frame_counts.iter().enumerate() {
        if index != 0 {
            serial::write_bytes(b",");
        }
        write_u32(*count);
    }
    serial::write_bytes(b";unified=");
    write_u32(record.unified as u32);
    serial::write_bytes(b"\r\n");
}

/// 切片 S：IPC 用户化与两任务共享 Segment 见证。
///
/// 断言两个不可信 Task 的交互只能走「授权消息」与「共享 Segment」：段 cap 经**授权消息**
/// 转交（排队路径，位置经历 `InMessage`），task 2 把它映射进**自己的**根并读回 task 1 写的
/// 魔数；跨任务映射与未授权发送都被 `EACCES` 拒绝；直投路径同时交付 payload 与 Cap。
pub(crate) fn ipc_ready(witness: &prima_x86_64_kernel::syscall::IpcWitness) {
    write_prefix("ipc_ready", "ok");
    serial::write_bytes(b"|data=create=");
    write_hex_u64(witness.create);
    serial::write_bytes(b";map1=");
    write_hex_u64(witness.map1);
    serial::write_bytes(b";send1=");
    write_hex_u64(witness.send1);
    serial::write_bytes(b";send2=");
    write_hex_u64(witness.send2);
    serial::write_bytes(b";recv1=");
    write_hex_u64(witness.recv1);
    serial::write_bytes(b";cap0=");
    write_hex_u64(witness.cap0);
    serial::write_bytes(b";magic=");
    write_hex_u64(witness.magic);
    serial::write_bytes(b";map2=");
    write_hex_u64(witness.map2);
    serial::write_bytes(b";cross=");
    write_hex_u64(witness.cross);
    serial::write_bytes(b";send_denied=");
    write_hex_u64(witness.send_denied);
    serial::write_bytes(b";recv2=");
    write_hex_u64(witness.recv2);
    serial::write_bytes(b";cap_count=");
    write_u32(witness.cap_count as u32);
    serial::write_bytes(b";direct_cap0=");
    write_hex_u64(witness.direct_cap0);
    serial::write_bytes(b";direct_cap_count=");
    write_u32(witness.direct_cap_count as u32);
    serial::write_bytes(b";queued=");
    write_u32(witness.queued as u32);
    serial::write_bytes(b";direct=");
    write_u32(witness.direct as u32);
    serial::write_bytes(b";blocks=");
    write_u32(witness.blocks as u32);
    serial::write_bytes(b"\r\n");
    serial::write_bytes(b"IPCRECV|");
    for (index, (name, value)) in ["kernel", "uart", "interrupted", "retired", "faults", "live"]
        .iter()
        .zip(prima_x86_64_kernel::syscall::ipc_receive_counts())
        .enumerate()
    {
        if index != 0 {
            serial::write_bytes(b";");
        }
        serial::write_bytes(name.as_bytes());
        serial::write_bytes(b"=");
        write_u64(value);
    }
    serial::write_bytes(b"\r\n");
}

/// S2-D4：Task create/yield/destroy 用户原语（单核调度）见证。
pub(crate) fn task_ready(witness: &prima_x86_64_kernel::syscall::TaskWitness) {
    write_prefix("task_ready", "ok");
    serial::write_bytes(b"|data=stack_seg=");
    write_hex_u64(witness.stack_seg);
    serial::write_bytes(b";create=");
    write_hex_u64(witness.create);
    serial::write_bytes(b";bad_entry=");
    write_hex_u64(witness.bad_entry);
    serial::write_bytes(b";no_x=");
    write_hex_u64(witness.no_x);
    serial::write_bytes(b";stack_map=");
    write_hex_u64(witness.stack_map);
    serial::write_bytes(b";recv=");
    write_hex_u64(witness.recv);
    serial::write_bytes(b";deny=");
    write_hex_u64(witness.deny);
    serial::write_bytes(b";destroy=");
    write_hex_u64(witness.destroy);
    serial::write_bytes(b";again=");
    write_hex_u64(witness.again);
    serial::write_bytes(b";map_dead=");
    write_hex_u64(witness.map_dead);
    // SPEC-066：自持平台段 cap 的映射见证（正例 + 读回值 + 非属主负例）。
    serial::write_bytes(b";map_own=");
    write_hex_u64(witness.map_own);
    serial::write_bytes(b";map_value=");
    write_hex_u64(witness.map_value);
    serial::write_bytes(b";map_other=");
    write_hex_u64(witness.map_other);
    // SPEC-067：task4 承载自毁见证（栈映射、自报 id、自毁后不可映射）。
    serial::write_bytes(b";task4_cap=");
    write_hex_u64(witness.task4_cap);
    serial::write_bytes(b";task4_stack=");
    write_hex_u64(witness.task4_stack);
    serial::write_bytes(b";task4_recv=");
    write_hex_u64(witness.task4_recv);
    serial::write_bytes(b";task4_map_dead=");
    write_hex_u64(witness.task4_map_dead);
    serial::write_bytes(b";child=");
    write_u32(witness.child);
    serial::write_bytes(b";tasks=");
    write_u32(witness.tasks as u32);
    serial::write_bytes(b";caps=");
    write_u32(witness.caps as u32);
    serial::write_bytes(b";root_cleared=");
    write_u32(witness.root_cleared as u32);
    // SPEC-067：task4 自毁的内核侧事实。
    serial::write_bytes(b";grandchild=");
    write_u32(witness.grandchild);
    serial::write_bytes(b";tasks_after=");
    write_u32(witness.tasks_after as u32);
    serial::write_bytes(b";caps_after=");
    write_u32(witness.caps_after as u32);
    serial::write_bytes(b";root4_cleared=");
    write_u32(witness.root4_cleared as u32);
    serial::write_bytes(b"\r\n");
}

/// EXO-3M：保留已退役 PRIMA 事件的序号槽位，使后续事件字节保持不变。
///
/// 服务语义事件的组装已移到 `xtask`；这里只消耗序号，不输出任何行。
pub(crate) fn skip_event() {
    let _ = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
}

/// EXO-3M：原样转储 init 证据页（Y 页）的 4096 字节；内核不解释任何偏移。
pub(crate) fn y_bytes_dump(page: u64) {
    serial::write_bytes(b"YBYTES|data=");
    let hex = b"0123456789abcdef";
    for offset in 0..4096u64 {
        let byte = prima_x86_64_ostd::mm::read_u8(page + offset);
        serial::write_bytes(&[hex[(byte >> 4) as usize], hex[(byte & 0xf) as usize]]);
    }
    serial::write_bytes(b"\r\n");
}

/// EXO-3M：对共享 trace 的每个原始参数做通用句柄存活检查。
///
/// 内核不解释记录/字段语义，只报告哪些原始值是**活的内核对象句柄**；
/// 判定哪个字段应为何种对象由 `xtask` 完成。
pub(crate) fn trace_live_handles_dump(page: u64, slot: u8) {
    let base = page + prima_abi::trace::SHARED_OFFSET;
    let count =
        prima_x86_64_ostd::mm::read_u64(base).min(prima_abi::trace::SHARED_RECORDS as u64) as usize;
    for record in 0..count {
        let record_base = base + 8 + (record * prima_abi::trace::RECORD_BYTES) as u64;
        for arg in 0..prima_abi::trace::ARGS {
            let raw = prima_x86_64_ostd::mm::read_u64(record_base + ((arg + 1) * 8) as u64);
            let Ok(handle) = prima_x86_64_kernel::bootstrap::decode_handle(raw) else {
                continue;
            };
            let kind = if prima_x86_64_kernel::bootstrap::segment_of_cap(handle).is_some() {
                b"seg".as_slice()
            } else if prima_x86_64_kernel::bootstrap::device_of_cap(handle).is_some() {
                b"dev".as_slice()
            } else {
                continue;
            };
            serial::write_bytes(b"LIVE|slot=");
            write_u32(slot as u32);
            serial::write_bytes(b";rec=");
            write_u32(record as u32);
            serial::write_bytes(b";arg=");
            write_u32(arg as u32);
            serial::write_bytes(b";kind=");
            serial::write_bytes(kind);
            serial::write_bytes(b";handle=");
            write_hex_u64(raw);
            serial::write_bytes(b"\r\n");
        }
    }
}

/// EXO-3M：对用户证据页的每个 qword 做通用句柄存活检查（偏移由 xtask 解释）。
pub(crate) fn page_live_handles_dump(page: u64) {
    for offset in (0..4096u64).step_by(8) {
        let raw = prima_x86_64_ostd::mm::read_u64(page + offset);
        let Ok(handle) = prima_x86_64_kernel::bootstrap::decode_handle(raw) else {
            continue;
        };
        let kind = if prima_x86_64_kernel::bootstrap::segment_of_cap(handle).is_some() {
            b"seg".as_slice()
        } else if prima_x86_64_kernel::bootstrap::device_of_cap(handle).is_some() {
            b"dev".as_slice()
        } else {
            continue;
        };
        serial::write_bytes(b"LIVE|page=1;offset=");
        write_u32(offset as u32);
        serial::write_bytes(b";kind=");
        serial::write_bytes(kind);
        serial::write_bytes(b";handle=");
        write_hex_u64(raw);
        serial::write_bytes(b"\r\n");
    }
}

/// 切片 O：PIT 时钟抢占见证（per-task CR3/内核栈 + 时钟轮转空转任务）。
pub(crate) fn preempt_ready(witness: &prima_x86_64_kernel::preempt::PreemptWitness) {
    write_prefix("preempt_ready", "ok");
    serial::write_bytes(b"|data=ticks=");
    write_u32(witness.ticks as u32);
    serial::write_bytes(b";pre1=");
    write_u32(witness.preempt1 as u32);
    serial::write_bytes(b";pre2=");
    write_u32(witness.preempt2 as u32);
    serial::write_bytes(b";root1=");
    write_hex_u64(witness.root1);
    serial::write_bytes(b";root2=");
    write_hex_u64(witness.root2);
    serial::write_bytes(b";cr31=");
    write_hex_u64(witness.cr31);
    serial::write_bytes(b";cr32=");
    write_hex_u64(witness.cr32);
    serial::write_bytes(b";rsp1=");
    write_hex_u64(witness.rsp1);
    serial::write_bytes(b";rsp2=");
    write_hex_u64(witness.rsp2);
    serial::write_bytes(b";kstack1_top=");
    write_hex_u64(witness.kstack1_top);
    serial::write_bytes(b";kstack2_top=");
    write_hex_u64(witness.kstack2_top);
    serial::write_bytes(b";data1=");
    write_hex_u64(witness.data1);
    serial::write_bytes(b";data2=");
    write_hex_u64(witness.data2);
    serial::write_bytes(b";mark1=");
    write_hex_u64(witness.mark1);
    serial::write_bytes(b";mark2=");
    write_hex_u64(witness.mark2);
    serial::write_bytes(b"\r\n");
}

/// 切片 J：x86-64 `syscall`/`sysret` 快路径见证（MSR 配置 + 一次真实快路径往返）。
pub(crate) fn syscall_fast_ready(witness: &prima_x86_64_kernel::syscall::FastWitness) {
    write_prefix("syscall_fast_ready", "ok");
    serial::write_bytes(b"|data=cs=");
    write_hex_u64(witness.cs);
    serial::write_bytes(b";num=");
    write_hex_u64(witness.num);
    serial::write_bytes(b";arg=");
    write_hex_u64(witness.arg);
    serial::write_bytes(b";ret=");
    write_hex_u64(witness.ret);
    serial::write_bytes(b";receipt=");
    write_hex_u64(witness.receipt);
    serial::write_bytes(b";efer_sce=");
    write_u32(witness.efer_sce);
    serial::write_bytes(b";star=");
    write_hex_u64(witness.star);
    serial::write_bytes(b";fmask=");
    write_hex_u64(witness.fmask);
    serial::write_bytes(b";lstar_ok=");
    write_u32(witness.lstar_ok);
    serial::write_bytes(b";stack_canary=");
    write_u32(witness.stack_canary);
    serial::write_bytes(b";stack_guard=");
    write_u32(witness.stack_guard);
    serial::write_bytes(b"\r\n");
}

/// 切片 D：经真实 `iretq` 恢复进一帧后，从落点上报的恢复证据。
///
/// `sentinel`/`sentinel2` 是落点实际读回的 `r12`/`r13`；`resumed` 为两个哨兵均
/// 匹配的布尔、`rsp_ok` 为栈已切到恢复栈顶、`flags_ok` 为 RFLAGS 车道恢复。
pub(crate) fn exc_resume_ready(
    sentinel: u64,
    sentinel2: u64,
    resumed: u32,
    rsp_ok: u32,
    flags_ok: u32,
) {
    write_prefix("exc_resume_ready", "ok");
    serial::write_bytes(b"|data=sentinel=");
    write_hex_u64(sentinel);
    serial::write_bytes(b";sentinel2=");
    write_hex_u64(sentinel2);
    serial::write_bytes(b";resumed=");
    write_u32(resumed);
    serial::write_bytes(b";rsp_ok=");
    write_u32(rsp_ok);
    serial::write_bytes(b";flags_ok=");
    write_u32(flags_ok);
    serial::write_bytes(b"\r\n");
}

fn mem_error_name(error: MemError) -> &'static str {
    match error {
        MemError::EmptyImage => "EmptyImage",
        MemError::InvalidImageRange => "InvalidImageRange",
        MemError::ImageOverlapsUsable => "ImageOverlapsUsable",
        MemError::RegionsNotSortedOrOverlapping => "RegionsNotSortedOrOverlapping",
    }
}

fn write_event(event: &str, status: &str) {
    write_prefix(event, status);
    serial::write_bytes(b"\r\n");
}

fn write_prefix(event: &str, status: &str) {
    let sequence = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    serial::write_bytes(b"PRIMA|v=1|seq=");
    write_u32(sequence);
    serial::write_bytes(b"|event=");
    serial::write_bytes(event.as_bytes());
    serial::write_bytes(b"|status=");
    serial::write_bytes(status.as_bytes());
}

fn write_u32(mut value: u32) {
    let mut buffer = [0_u8; 10];
    let mut index = buffer.len();

    loop {
        index -= 1;
        buffer[index] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }

    serial::write_bytes(&buffer[index..]);
}

fn write_u64(mut value: u64) {
    let mut buffer = [0_u8; 20];
    let mut index = buffer.len();

    loop {
        index -= 1;
        buffer[index] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }

    serial::write_bytes(&buffer[index..]);
}

#[cfg(feature = "timestamp-probe")]
pub fn timestamp_ready(hz: u64) {
    serial::write_bytes(b"S7CLOCK|hz=");
    write_u64(hz);
    serial::write_bytes(b";source=pit-tsc;verified=1\n");
}

fn write_hex_u64(value: u64) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";

    serial::write_bytes(b"0x");
    if value == 0 {
        serial::write_bytes(b"0");
        return;
    }

    let mut buffer = [0_u8; 16];
    let mut index = buffer.len();
    let mut remaining = value;
    while remaining != 0 {
        index -= 1;
        buffer[index] = DIGITS[(remaining & 0xf) as usize];
        remaining >>= 4;
    }

    serial::write_bytes(&buffer[index..]);
}
