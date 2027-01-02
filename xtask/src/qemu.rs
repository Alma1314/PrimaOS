use crate::protocol;
use std::sync::mpsc;
use std::{
    env,
    ffi::OsString,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const SUCCESS_EXIT_CODE: i32 = 33;
const PANIC_EXIT_CODE: i32 = 35;
const TEST_TIMEOUT: Duration = Duration::from_secs(30);
// Recovery probes boot and rebuild components under TCG. This wall-clock
// watchdog is independent of guest request deadlines and polling budgets.
const RECOVERY_TIMEOUT: Duration = Duration::from_secs(60);
/// 7-B SMP 压测/曲线在 MTTCG 下比普通启动多出并发工作量，单独放宽有界等待。
const SMP_STRESS_TIMEOUT: Duration = Duration::from_secs(180);
const QEMU_INSTALL_COMMAND: &str =
    "winget install --id SoftwareFreedomConservancy.QEMU --exact --version 11.0.50";

pub(crate) struct CapturedOutput {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

#[derive(Debug)]
struct CapturedStreams {
    stdout: String,
    stderr: String,
}

/// Minimal seam for the timeout cleanup state machine.
trait ChildControl {
    fn kill(&mut self) -> io::Result<()>;
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>>;
    fn wait(&mut self) -> io::Result<ExitStatus>;
}

impl ChildControl for Child {
    fn kill(&mut self) -> io::Result<()> {
        Child::kill(self)
    }

    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        Child::try_wait(self)
    }

    fn wait(&mut self) -> io::Result<ExitStatus> {
        Child::wait(self)
    }
}

pub(crate) fn run_bios_interactive(image: &Path) -> Result<(), String> {
    let qemu = locate_qemu()?;
    let status = Command::new(&qemu)
        .args(qemu_args(image))
        .status()
        .map_err(|error| format!("failed to start {}: {error}", qemu.display()))?;
    validate_exit_code(status.code(), SUCCESS_EXIT_CODE)
}

pub(crate) fn run_bios_test(image: &Path) -> Result<(), String> {
    let output = run_captured(image)?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_output(&output.stdout).map_err(|error| with_output(error, &output))?;
    protocol::validate_service_traces(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_native_app_trace(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_stage5_capacity(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_stage5_tty(&output.stdout).map_err(|error| with_output(error, &output))?;
    protocol::validate_user_fault_trace(&output.stdout).map_err(|error| with_output(error, &output))
}

/// D14 has its own scoped witness; the supervisor intentionally terminates
/// ALPHA and exits through a capability-authorized debug port before init's
/// ordinary acceptance. It must not be counted as a normal boot-suite round.
pub(crate) fn run_bios_domains(image: &Path, round: u32) -> Result<(), String> {
    let output = run_captured(image)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    fs_write_domain_log(root, round, &output.stdout)?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|e| with_output(e, &output))?;
    protocol::validate_domains(&output.stdout).map_err(|e| with_output(e, &output))?;
    println!("PASS S6DOM round={round} roots=2 shared_log=3 denied=3 survivor=1");
    Ok(())
}
/// P5-1 只读探测：用指定 vCPU 数启动同一镜像，只额外验证 ACPI/MADT 见证；
/// 正常启动事件仍走各自的校验器不在此重复。AP 不启动，`cpus=` 只代表固件报告。
pub(crate) fn run_bios_smp(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_smp(image, smp), TEST_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/SMP-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve smp witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    validate_boot_output(&output)?;
    protocol::validate_smp(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!("PASS SMP smp={smp} round={round} cpus={smp} lapic=matched online=1");
    Ok(())
}

/// P5-2：除只读探测外，AP 经 INIT-SIPI-SIPI 进入长模式并置在线位。
pub(crate) fn run_bios_smp_ap(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_smp(image, smp), TEST_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/SMPAP-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve smp-ap witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    validate_boot_output(&output)?;
    protocol::validate_smp_ap(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!(
        "PASS SMP-AP smp={smp} round={round} aps={} online={smp} percpu={} tss=distinct",
        u32::from(smp) - 1,
        u32::from(smp) - 1
    );
    Ok(())
}

/// P5-4-1: isolated directed IPI transport, plus a missing-reply timeout.
pub(crate) fn run_bios_ipi(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_smp(image, smp), TEST_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/IPI-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve ipi witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_ipi(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!(
        "PASS IPI smp={smp} round={round} roundtrips={} directed=1 ack_timeout=1",
        smp - 1
    );
    Ok(())
}

/// P5-4-2: bounded single-page shootdown with generation/ack and timeout negative.
pub(crate) fn run_bios_tlb(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_smp(image, smp), TEST_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/TLB-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve tlb witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_tlb(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!(
        "PASS TLB smp={smp} round={round} invalidated={} stale_pre={} fresh_post={} \
         duplicate_ignored=1 ack_timeout=1",
        (smp - 1) * 2,
        (smp - 1) * 2,
        (smp - 1) * 2
    );
    Ok(())
}

/// STAB-1d: controlled shared-root real-path shootdown matrix.
pub(crate) fn run_bios_shootdown(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_shootdown(image, smp), TEST_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/SHOOTDOWN-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve shootdown witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_shootdown(&output.stdout, smp)
        .map_err(|error| with_output(error, &output))?;
    println!(
        "PASS SHOOTDOWN smp={smp} round={round} stale_pre={} fresh_post={} late_ack={} \
         duplicate_ignored={} ack_timeout=1 switch_safe={} activate_wait={} retire_safe=1 \
         stop_safe={} cs_gate={} output_cow={} retire_hold=1 replace_order={} cap_quota=1 task_quota=1 \
         queue_quota=1 table_quota=1 cpu_quota=1 ack_deadline=1",
        smp - 1,
        smp - 1,
        smp - 1,
        smp - 1,
        smp - 1,
        smp - 1,
        smp - 1,
        smp - 1,
        smp - 1,
        smp - 1
    );
    Ok(())
}

/// GS-3：`-smp 2/4` 下每 CPU 经 `%gs` 自识别。镜像在见证后立即退出，故只校验
/// SMP 事件序列与 `SMP|gs=` 行，不跑完整启动/用户-phase 校验器（见报告范围说明）。
pub(crate) fn run_bios_gs3(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_smp(image, smp), TEST_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/GS3-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve gs3 witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_gs3(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!("PASS GS-3 smp={smp} round={round} cpus={smp} index=gs base=distinct apic=madt");
    Ok(())
}

/// P5-3b-1：`-smp 2/4` 下每 CPU 的 CPL0 `int 0x80`/#PF 现场隔离。镜像在见证后立即
/// 退出，故只校验 SMP 事件序列与 `SMP|entry=` 行（不跑用户-phase 校验器）。
pub(crate) fn run_bios_entry(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_smp(image, smp), TEST_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/ENTRY-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve entry witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_entry(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!("PASS ENTRY smp={smp} round={round} cpus={smp} int80=percpu fault=percpu");
    Ok(())
}

/// P5-3b-3：`-smp 2/4` 下两个真实任务在各自 CPU 上经队列运行，完成屏障、跨核唤醒、
/// `SYS_FORK`、嵌套故障与收尾。镜像在见证后立即退出，校验 SMP 事件、`SMP|stopexit=`
/// 与 `SMP|sched=`。
pub(crate) fn run_bios_sched(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_sched(image, smp), SMP_STRESS_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/SCHED-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve sched witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_sched(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!(
        "PASS SCHED smp={smp} round={round} active=2 online={smp} queue=percpu fork=parent-cpu wake=target-cpu stopexit=cross-cpu eagain=1 deadline=1"
    );
    Ok(())
}

/// 7-B：非探针 SMP 运行镜像——`-smp 2/4` 下正常启动、每 CPU 调度并运行期
/// TLB shootdown。保留完整日志用于校验，并在通过后打印每 CPU 恢复计数。
pub(crate) fn run_bios_smp_runtime(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_sched(image, smp), SMP_STRESS_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/SMPRT-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve smp runtime witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_smp_runtime(&output.stdout, smp)
        .map_err(|error| with_output(error, &output))?;
    // SMP 下阻塞/直投/排队路径的计数取决于跨核时序，只校验完整语义与结构；
    // 单核的固定计数基线仍由默认 validate_output 校验。
    protocol::validate_output_echo(&output.stdout, None)
        .map_err(|error| with_output(error, &output))?;
    let witness = protocol::smp_runtime_summary(&output.stdout, smp)
        .map_err(|error| with_output(error, &output))?;
    println!("PASS SMP-RUNTIME smp={smp} round={round} {witness}");
    Ok(())
}

/// 7-B：非探针 SMP 运行镜像 + 并行 fork/exec/TLB 压测工作负载（2/4 vCPU 两轮）。
pub(crate) fn run_bios_smp_stress(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_sched(image, smp), SMP_STRESS_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/SMPS-{smp}-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve smp stress witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    let summary = protocol::validate_smp_stress(&output.stdout, smp)
        .map_err(|error| with_output(error, &output))?;
    println!("PASS SMP-STRESS smp={smp} round={round} {summary}");
    Ok(())
}

/// 7.1-R R1 P6：单镜像联合场景探针（2/4 vCPU，各两轮）。
#[cfg(feature = "r1-p6-probe")]
pub(crate) fn run_bios_r1_p6(image: &Path, smp: u8, round: u32) -> Result<(), String> {
    let mut args = qemu_args_sched(image, smp);
    let machine = args
        .iter()
        .position(|arg| arg == "-machine")
        .ok_or("missing -machine")?;
    args[machine + 1] = "q35".into();
    // A disposable DMA peer, independent of the BIOS drive.
    args.extend(
        [
            "-device",
            "intel-iommu",
            "-drive",
            "id=p6,if=none,format=raw,file.driver=null-co,file.size=4M",
            "-device",
            "virtio-blk-pci,drive=p6,addr=05.0,disable-legacy=on,iommu_platform=on",
        ]
        .map(OsString::from),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let profile = if cfg!(feature = "r1-p6-pressure") {
        "R1P6-pressure"
    } else {
        "R1P6"
    };
    let path = root.join(format!("target/prima-os/{profile}-{smp}-{round}.log"));
    let result = run_captured_with(args, SMP_STRESS_TIMEOUT);
    let capture = match &result {
        Ok(output) => &output.stdout,
        Err(error) => error,
    };
    std::fs::write(path, capture)
        .map_err(|error| format!("could not preserve R1 P6 witness: {error}"))?;
    let output = result?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_r1_p6(&output.stdout, smp).map_err(|error| with_output(error, &output))?;
    println!("PASS {profile} smp={smp} round={round}");
    Ok(())
}

/// 7-B：1/2/4 vCPU 同一非探针压测镜像的 guest TSC 曲线样本（每配置 5 轮）。
pub(crate) fn run_bios_smp_curve(image: &Path, smp: u8, run: u32) -> Result<(), String> {
    let output = run_captured_with(qemu_args_sched(image, smp), SMP_STRESS_TIMEOUT)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/SMPSCURVE-{smp}-{run}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve smp curve witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    let cycles = protocol::smp_curve_cycles(&output.stdout, smp)
        .map_err(|error| with_output(error, &output))?;
    println!("PASS SMP-CURVE smp={smp} run={run} cycles={cycles}");
    Ok(())
}

/// GS-1：受控 ring3 用户 GS 探针（单核默认参数）。只校验退出码与 `GS|` 见证；
/// 该镜像替换了用户程序，故不跑完整用户-phase 校验器（见 GS-1 报告的范围说明）。
pub(crate) fn run_bios_gs(image: &Path, round: u32) -> Result<(), String> {
    let output = run_captured(image)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/GS-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve gs witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_gs(&output.stdout).map_err(|error| with_output(error, &output))?;
    println!(
        "PASS GS round={round} read1=magic1 read2=magic2 invalid=EINVAL post_syscall=magic1 \
post_yield=magic1 post_pf=magic1 post_irq=magic1 nmi(kernel,userlike,window,ist,nested)=1 delivered=8"
    );
    Ok(())
}

/// 2/4 vCPU 启动仍须通过默认镜像的既有校验器；AP parked 时事件应不变。
fn validate_boot_output(output: &CapturedOutput) -> Result<(), String> {
    protocol::validate_output(&output.stdout).map_err(|error| with_output(error, output))?;
    protocol::validate_service_traces(&output.stdout)
        .map_err(|error| with_output(error, output))?;
    protocol::validate_native_app_trace(&output.stdout)
        .map_err(|error| with_output(error, output))?;
    protocol::validate_stage5_capacity(&output.stdout)
        .map_err(|error| with_output(error, output))?;
    protocol::validate_stage5_tty(&output.stdout).map_err(|error| with_output(error, output))?;
    protocol::validate_user_fault_trace(&output.stdout).map_err(|error| with_output(error, output))
}

/// 把默认单核参数中的 `-smp 1` 替换为指定 vCPU 数；其余参数保持冻结。
fn qemu_args_smp(image: &Path, smp: u8) -> Vec<OsString> {
    let mut args = qemu_args(image);
    if let Some(index) = args.iter().position(|argument| argument == "-smp") {
        args[index + 1] = OsString::from(smp.to_string());
    }
    args
}

/// P5-3b-3：真实双核负载用 MTTCG（每 vCPU 一个宿主线程），否则单线程 TCG 会在
/// 自旋 vCPU 上饿死另一核，无法观察同时执行。其余参数与 SMP 基线一致，不改默认镜像。
fn qemu_args_sched(image: &Path, smp: u8) -> Vec<OsString> {
    let mut args = qemu_args_smp(image, smp);
    if let Some(index) = args.iter().position(|argument| argument == "-accel") {
        args[index + 1] = OsString::from("tcg,thread=multi");
    }
    args
}

/// STAB-1d：目标 AP 自旋确认 shootdown，需每 vCPU 一个宿主线程，
/// 否则单线程 TCG 会饿死发起方或目标。
fn qemu_args_shootdown(image: &Path, smp: u8) -> Vec<OsString> {
    qemu_args_sched(image, smp)
}

/// WIN-M2 bounded ring3 prototype: the supervisor exits through the debug port
/// after two original PE children report 42. Not a normal boot-suite round.
pub(crate) fn run_bios_winpe(image: &Path, round: u32) -> Result<(), String> {
    let output = run_captured(image)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/WINPE-{round}.log")),
        &output.stdout,
    )
    .map_err(|error| format!("could not preserve winpe witness: {error}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|e| with_output(e, &output))?;
    protocol::validate_winpe(&output.stdout).map_err(|e| with_output(e, &output))?;
    println!(
        "PASS WINPE round={round} unpublish=clean dlls=3 forwarder=winpe-fwd.dll!Fwd children=2 results=42,42 reloc=1 parent_alive=1"
    );
    Ok(())
}

fn fs_write_domain_log(root: &Path, round: u32, text: &str) -> Result<(), String> {
    std::fs::write(
        root.join(format!("target/prima-os/S6DOM-{round}.log")),
        text,
    )
    .map_err(|e| format!("could not preserve domain witness: {e}"))
}

fn benchmark_cpus() -> Result<u8, String> {
    match (
        cfg!(feature = "smp-runtime"),
        std::env::var("PRIMA_G6_CPUS").as_deref(),
    ) {
        (false, Err(std::env::VarError::NotPresent) | Ok("1")) => Ok(1),
        (true, Ok("2")) => Ok(2),
        (true, Ok("4")) => Ok(4),
        _ => Err("G6 requires smp-runtime exactly for PRIMA_G6_CPUS=2 or 4".into()),
    }
}

pub(crate) fn run_bios_gate(image: &Path, round: u32) -> Result<(), String> {
    let cpus = benchmark_cpus()?;
    let output = if cpus == 1 {
        run_captured(image)?
    } else {
        run_captured_with(qemu_args_sched(image, cpus), bios_timeout()?)?
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/S6GATE-{round}.log")),
        &output.stdout,
    )
    .map_err(|e| format!("could not preserve gate witness: {e}"))?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|e| with_output(e, &output))?;
    if cpus > 1 {
        protocol::validate_smp_ap(&output.stdout, cpus).map_err(|e| with_output(e, &output))?;
    }
    if option_env!("PRIMA_GATE_CASE") == Some("C1") {
        let summary = validate_cow_bench(&output.stdout).map_err(|e| with_output(e, &output))?;
        println!("PASS S7COW round={round} {summary}");
        return Ok(());
    }
    if option_env!("PRIMA_GATE_CASE") == Some("I1") {
        let summary = validate_ipc_bench(&output.stdout).map_err(|e| with_output(e, &output))?;
        println!("PASS S7IPC round={round} {summary}");
        return Ok(());
    }
    if option_env!("PRIMA_GATE_CASE") == Some("N1") {
        let summary = validate_native_bench(&output.stdout).map_err(|e| with_output(e, &output))?;
        println!("PASS S7NATIVE round={round} {summary}");
        return Ok(());
    }
    if matches!(option_env!("PRIMA_GATE_CASE"), Some("G4" | "G5")) {
        let user_mode = option_env!("PRIMA_GATE_CASE") == Some("G5");
        let summary =
            validate_gate_bench(&output.stdout, user_mode).map_err(|e| with_output(e, &output))?;
        let prefix = if user_mode { "S7" } else { "S6" };
        println!("PASS {prefix}BENCH round={round} {summary}");
        return Ok(());
    }
    if let Some(case) = option_env!("PRIMA_GATE_CASE") {
        validate_gate_matrix(&output.stdout, case).map_err(|e| with_output(e, &output))?;
        println!("PASS S6MATRIX round={round} case={case} verified=1 state=1 audit=1");
        return Ok(());
    }
    validate_gate_output(&output.stdout).map_err(|e| with_output(e, &output))?;
    println!(
        "PASS S6GATE round={round} int80=1 fast=1 registers=1 signals=1 retry=1 output_failures=3 duplicate=1 orphan=1 admission=1 rejected=9 audit=1"
    );
    Ok(())
}

fn validate_gate_bench(output: &str, user_mode: bool) -> Result<String, String> {
    let count: usize = if user_mode { 128 } else { 1000 };
    let prefix = if user_mode { "S7" } else { "S6" };
    let boundary = if user_mode {
        "user-wrapper"
    } else {
        "pre-iret"
    };
    if output.contains("|event=panic|") {
        return Err("benchmark panicked".into());
    }
    let history: Vec<_> = output
        .lines()
        .filter(|s| s.starts_with(&format!("{prefix}HISTORY|")))
        .collect();
    let expected_history = format!(
        "{prefix}HISTORY|deliveries={count};audit_roots={count};dedicated_slots_saved={count};verified=1"
    );
    if history != [expected_history.as_str()] {
        return Err("benchmark requires one verified audit-backed history record".into());
    }
    let headers: Vec<_> = output
        .lines()
        .filter(|s| s.starts_with(&format!("{prefix}BENCH|")))
        .collect();
    let Some(header) = headers.first().filter(|_| headers.len() == 1) else {
        return Err("benchmark needs one calibration record".into());
    };
    let hz = header
        .strip_prefix(&format!("{prefix}BENCH|samples={count};hz="))
        .and_then(|s| s.strip_suffix(&format!(";boundary={boundary};verified=1")))
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|hz| *hz > 0)
        .ok_or("invalid benchmark calibration")?;
    let names: &[&str] = if user_mode {
        &[
            "trap-queue",
            "queue-deliver",
            "deliver-reply",
            "reply-resume",
            "kernel-total",
            "user-entry",
            "user-return",
            "user-total",
            // G5 phase extension: splits the two task switches out of
            // queue-deliver / deliver-reply. The original fields stay frozen.
            "queue-wait",
            "switch-service",
            "wait-output",
            "reply-dispatch",
            "resume-client",
        ]
    } else {
        &[
            "trap-queue",
            "queue-deliver",
            "deliver-reply",
            "reply-resume",
            "total",
        ]
    };
    let phase_rows: Vec<Vec<u64>> = if user_mode {
        output
            .lines()
            .filter_map(|s| s.strip_prefix("S7PHASE|"))
            .map(|line| {
                line.split(';')
                    .map(str::parse)
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<_, _>>()
            .map_err(|_| "invalid phase timestamp")?
    } else {
        Vec::new()
    };
    if user_mode && phase_rows.len() != count {
        return Err("benchmark requires one phase row per sample".into());
    }
    let mut durations = vec![Vec::new(); names.len()];
    let mut previous = 0;
    for (index, line) in output
        .lines()
        .filter_map(|s| s.strip_prefix(&format!("{prefix}TIME|")))
        .enumerate()
    {
        let values: Vec<u64> = line
            .split(';')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| "invalid benchmark timestamp")?;
        if values.len() != if user_mode { 8 } else { 6 }
            || values[0] != index as u64
            || values[1] == 0
            || values[1] < previous
            || !values[1..].windows(2).all(|w| w[0] <= w[1])
        {
            return Err("unordered or incomplete benchmark sample".into());
        }
        let kernel = if user_mode { 2 } else { 1 };
        for phase in 0..4 {
            durations[phase].push(values[kernel + phase + 1] - values[kernel + phase]);
        }
        durations[4].push(values[kernel + 4] - values[kernel]);
        if user_mode {
            durations[5].push(values[2] - values[1]);
            durations[6].push(values[7] - values[6]);
            durations[7].push(values[7] - values[1]);
            let Some(extra) = phase_rows.get(index) else {
                return Err("unexpected extra benchmark sample".into());
            };
            if extra.len() != 4 || extra[0] != index as u64 {
                return Err("unordered or incomplete phase sample".into());
            }
            let (t5, t6, t7) = (extra[1], extra[2], extra[3]);
            if t5 == 0
                || t6 == 0
                || t7 == 0
                || !(values[3] <= t5
                    && t5 <= t6
                    && t6 <= values[4]
                    && values[5] <= t7
                    && t7 <= values[6])
            {
                return Err("unordered phase sample".into());
            }
            durations[8].push(t5 - values[3]);
            durations[9].push(t6 - t5);
            durations[10].push(values[4] - t6);
            durations[11].push(t7 - values[5]);
            durations[12].push(values[6] - t7);
        }
        previous = *values.last().unwrap();
    }
    if durations[0].len() != count {
        return Err(format!("benchmark requires exactly {count} samples"));
    }
    Ok(benchmark_summary(
        count,
        hz,
        boundary,
        names,
        &mut durations,
    ))
}

pub(crate) fn benchmark_summary(
    count: usize,
    hz: u64,
    boundary: &str,
    names: &[&str],
    durations: &mut [Vec<u64>],
) -> String {
    let mut summary = format!("samples={count} hz={hz} boundary={boundary}");
    for (name, samples) in names.iter().zip(durations) {
        samples.sort_unstable();
        // Nearest-rank median/p99; integer nanoseconds from the measured PIT/TSC ratio.
        let ns = |cycles: u64| u128::from(cycles) * 1_000_000_000 / u128::from(hz);
        summary.push_str(&format!(
            " {name}_ns={}/{}",
            ns(samples[(count * 50).div_ceil(100) - 1]),
            ns(samples[(count * 99).div_ceil(100) - 1])
        ));
    }
    summary
}

fn validate_native_bench(output: &str) -> Result<String, String> {
    if output.contains("|event=panic|") {
        return Err("native benchmark panicked".into());
    }
    let headers: Vec<_> = output
        .lines()
        .filter(|s| s.starts_with("S7NATIVE|"))
        .collect();
    let Some(header) = headers.first().filter(|_| headers.len() == 1) else {
        return Err("native benchmark requires one verified header".into());
    };
    let hz = header
        .strip_prefix("S7NATIVE|samples=128;hz=")
        .and_then(|s| s.strip_suffix(";boundary=user-wrapper;number=7;task=2;gate=0;verified=1"))
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|hz| *hz > 0)
        .ok_or("invalid native benchmark calibration or identity")?;
    let mut durations = Vec::new();
    let mut previous = 0;
    for (index, line) in output
        .lines()
        .filter_map(|s| s.strip_prefix("S7NTIME|"))
        .enumerate()
    {
        let values: Vec<u64> = line
            .split(';')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| "invalid native benchmark receipt")?;
        if values.len() != 4
            || values[0] != index as u64
            || values[1] == 0
            || values[1] < previous
            || values[2] < values[1]
            || values[3] != 2
        {
            return Err("unordered, incomplete or incorrect native benchmark receipt".into());
        }
        durations.push(values[2] - values[1]);
        previous = values[2];
    }
    if durations.len() != 128 {
        return Err("native benchmark requires exactly 128 samples".into());
    }
    Ok(benchmark_summary(
        128,
        hz,
        "user-wrapper",
        &["user-total"],
        &mut [durations],
    ))
}

fn validate_cow_bench(output: &str) -> Result<String, String> {
    if output.contains("|event=panic|") {
        return Err("COW benchmark panicked".into());
    }
    let headers: Vec<_> = output.lines().filter(|s| s.starts_with("S7COW|")).collect();
    let Some(header) = headers.first().filter(|_| headers.len() == 1) else {
        return Err("COW benchmark requires one verified header".into());
    };
    let hz = header
        .strip_prefix("S7COW|samples=64;hz=")
        .and_then(|s| {
            s.strip_suffix(";boundary=user-store;task=2;faults=64;observer=checked;verified=1")
        })
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|hz| *hz > 0)
        .ok_or("invalid COW benchmark calibration or boundary")?;
    let mut durations = Vec::new();
    let mut frames = Vec::new();
    let mut previous = 0;
    for (index, line) in output
        .lines()
        .filter_map(|s| s.strip_prefix("S7CTIME|"))
        .enumerate()
    {
        let v: Vec<u64> = line
            .split(';')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| "invalid COW benchmark receipt")?;
        if index >= 64
            || v.len() != 8
            || v[0] != index as u64
            || v[1] == 0
            || v[1] < previous
            || v[2] < v[1]
            || v[3] != 65536 + index as u64
            || v[4] != 0x0000_0b00_0040_0000 + index as u64 * 4096
            || v[5] != 7
        {
            return Err("unordered, incomplete or incorrect COW benchmark receipt".into());
        }
        for frame in &v[6..8] {
            if *frame == 0 || *frame & !0x000f_ffff_ffff_f000 != 0 || frames.contains(frame) {
                return Err("invalid or aliased COW benchmark frame".into());
            }
            frames.push(*frame);
        }
        durations.push(v[2] - v[1]);
        previous = v[2];
    }
    if durations.len() != 64 {
        return Err("COW benchmark requires exactly 64 samples".into());
    }
    Ok(benchmark_summary(
        64,
        hz,
        "user-store",
        &["user-total"],
        &mut [durations],
    ))
}

#[test]
fn cow_benchmark_requires_fresh_frames_and_user_write_fault_receipts() {
    let header = "S7COW|samples=64;hz=1000000000;boundary=user-store;task=2;faults=64;observer=checked;verified=1\n";
    let rows: Vec<_> = (0..64u64)
        .map(|i| {
            format!(
                "S7CTIME|{i};{};{};{};{};7;{};{}\n",
                1000 + i * 100,
                1012 + i * 101,
                65536 + i,
                0x0000_0b00_0040_0000 + i * 4096,
                4096 + i * 8192,
                8192 + i * 8192
            )
        })
        .collect();
    let good = format!("{header}{}", rows.concat());
    assert!(
        validate_cow_bench(&good)
            .unwrap()
            .contains("user-total_ns=43/75")
    );
    assert!(validate_native_bench(&good).is_err());
    assert!(validate_ipc_bench(&good).is_err());
    assert!(validate_gate_bench(&good, true).is_err());
    for (old, new) in [
        ("samples=64", "samples=63"),
        ("hz=1000000000", "hz=0"),
        ("user-store", "user-wrapper"),
        ("task=2", "task=1"),
        ("faults=64", "faults=63"),
        ("observer=checked", "observer=none"),
        ("verified=1", "verified=0"),
    ] {
        assert!(validate_cow_bench(&good.replace(old, new)).is_err());
    }
    let fields: Vec<_> = rows[1]
        .trim()
        .strip_prefix("S7CTIME|")
        .unwrap()
        .split(';')
        .collect();
    for (field, bad) in [
        (0, "0"),
        (1, "0"),
        (1, "999"),
        (2, "1099"),
        (3, "65536"),
        (4, "0"),
        (5, "3"),
        (5, "0"),
        (6, "0"),
        (6, "4097"),
        (6, "4503599627370496"),
        (6, "4096"),
        (6, "8192"),
        (7, "12288"),
        (7, "8192"),
        (7, "no-number"),
    ] {
        let mut f = fields.clone();
        f[field] = bad;
        assert!(
            validate_cow_bench(&good.replace(&rows[1], &format!("S7CTIME|{}\n", f.join(";"))))
                .is_err()
        );
    }
    for bad in [
        good.replace(header, ""),
        format!("{header}{good}"),
        good.replace(&rows[1], ""),
        format!("{good}{}", rows[0]),
        good.replace(&rows[1], &rows[0]),
        good.replace(&rows[1], "S7CTIME|1;2\n"),
        format!("{good}|event=panic|\n"),
    ] {
        assert!(validate_cow_bench(&bad).is_err());
    }
}

fn validate_ipc_bench(output: &str) -> Result<String, String> {
    if output.contains("|event=panic|") {
        return Err("IPC benchmark panicked".into());
    }
    let headers: Vec<_> = output.lines().filter(|s| s.starts_with("S7IPC|")).collect();
    let Some(header) = headers.first().filter(|_| headers.len() == 1) else {
        return Err("IPC benchmark requires one verified header".into());
    };
    let (hz, identities) = header
        .strip_prefix("S7IPC|samples=64;hz=")
        .and_then(|s| s.strip_suffix(";direct=128;queued=0;blocks=128;verified=1"))
        .and_then(|s| s.split_once(";boundary=user-wrapper;client="))
        .ok_or("invalid IPC benchmark calibration or paths")?;
    let hz = hz
        .parse::<u64>()
        .ok()
        .filter(|hz| *hz > 0)
        .ok_or("invalid IPC frequency")?;
    let (client, service) = identities
        .split_once(";service=")
        .ok_or("missing IPC identities")?;
    let identity = |text: &str, id: u32| {
        text.parse::<u64>()
            .ok()
            .filter(|value| *value as u32 == id && *value >> 32 != 0)
    };
    let client = identity(client, 2).ok_or("invalid IPC client identity")?;
    let service = identity(service, 1).ok_or("invalid IPC service identity")?;
    let mut durations = Vec::new();
    let mut previous_time = 0;
    let mut previous_message = 0;
    for (index, line) in output
        .lines()
        .filter_map(|s| s.strip_prefix("S7ITIME|"))
        .enumerate()
    {
        let v: Vec<u64> = line
            .split(';')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| "invalid IPC benchmark receipt")?;
        if index >= 64
            || v.len() != 15
            || v[0] != index as u64
            || v[1] == 0
            || v[1] < previous_time
            || v[2] < v[1]
            || v[3] != 65536 + (64 - index) as u64
            || v[9] != (64 - index) as u64
            || v[4..7] != [0; 3]
            || v[10..13] != [0; 3]
            || v[7] != service
            || v[13] != client
            || v[14] <= previous_message
            || v[8] <= v[14]
            || v[8] > u32::MAX as u64
        {
            return Err("unordered, incomplete or incorrect IPC benchmark receipt".into());
        }
        durations.push(v[2] - v[1]);
        previous_time = v[2];
        previous_message = v[8];
    }
    if durations.len() != 64 {
        return Err("IPC benchmark requires exactly 64 samples".into());
    }
    Ok(benchmark_summary(
        64,
        hz,
        "user-wrapper",
        &["user-total"],
        &mut [durations],
    ))
}

#[cfg(test)]
#[test]
fn ipc_benchmark_requires_sequenced_authenticated_roundtrips() {
    let header = "S7IPC|samples=64;hz=1000000000;boundary=user-wrapper;client=8589934594;service=4294967297;direct=128;queued=0;blocks=128;verified=1\n";
    let rows: Vec<_> = (0..64)
        .map(|i| {
            format!(
                "S7ITIME|{i};{};{};{};0;0;0;4294967297;{};{};0;0;0;8589934594;{}\n",
                i * 1000 + 1,
                i * 1000 + 13 + i,
                65600 - i,
                2 * i + 2,
                64 - i,
                2 * i + 1
            )
        })
        .collect();
    let good = header.to_owned() + &rows.concat();
    assert!(
        validate_ipc_bench(&good)
            .unwrap()
            .ends_with("user-total_ns=43/75")
    );
    assert!(validate_native_bench(&good).is_err());
    assert!(validate_gate_bench(&good, true).is_err());
    for (old, new) in [
        ("samples=64", "samples=63"),
        ("hz=1000000000", "hz=0"),
        ("boundary=user-wrapper", "boundary=pre-iret"),
        ("client=8589934594", "client=8589934595"),
        ("client=8589934594", "client=2"),
        ("service=4294967297", "service=4294967298"),
        ("service=4294967297", "service=1"),
        ("direct=128", "direct=127"),
        ("queued=0", "queued=1"),
        ("blocks=128", "blocks=127"),
        ("verified=1", "verified=0"),
    ] {
        assert!(validate_ipc_bench(&good.replace(old, new)).is_err());
    }
    let values: Vec<_> = rows[0]
        .trim()
        .strip_prefix("S7ITIME|")
        .unwrap()
        .split(';')
        .collect();
    for (field, bad_value) in [
        (0, "1"),
        (1, "0"),
        (1, "14"),
        (2, "0"),
        (3, "65601"),
        (4, "1"),
        (5, "1"),
        (6, "1"),
        (7, "8589934593"),
        (8, "1"),
        (8, "4294967296"),
        (9, "63"),
        (10, "1"),
        (11, "1"),
        (12, "1"),
        (13, "4294967298"),
        (14, "0"),
        (14, "bad"),
    ] {
        let mut bad = values.clone();
        bad[field] = bad_value;
        let bad_row = format!("S7ITIME|{}\n", bad.join(";"));
        assert!(validate_ipc_bench(&good.replace(&rows[0], &bad_row)).is_err());
    }
    for bad in [
        good.replace(header, ""),
        good.clone() + header,
        good.replace(&rows[0], ""),
        good.clone() + &rows[0],
        good.replace("S7ITIME|1;1001", "S7ITIME|1;12"),
        good.replace(
            "S7ITIME|1;1001;1014;65599;0;0;0;4294967297;4;63;0;0;0;8589934594;3",
            "S7ITIME|1;1001;1014;65599;0;0;0;4294967297;4;63;0;0;0;8589934594;2",
        ),
        good.replace(&rows[0], "S7ITIME|0;1\n"),
        good.replace(&rows[0], &(rows[0].trim().to_owned() + ";0\n")),
        good + "PRIMA|event=panic|status=error\n",
        "S7NATIVE|samples=128;hz=1;boundary=user-wrapper;number=7;task=2;gate=0;verified=1".into(),
    ] {
        assert!(validate_ipc_bench(&bad).is_err());
    }
}

#[cfg(test)]
#[test]
fn native_benchmark_requires_correct_return_values_and_complete_ordered_samples() {
    let header = "S7NATIVE|samples=128;hz=1000000000;boundary=user-wrapper;number=7;task=2;gate=0;verified=1\n";
    let mut good = header.to_owned();
    for i in 0..128 {
        let t = i * 1000 + 1;
        good.push_str(&format!("S7NTIME|{i};{t};{};2\n", t + 12 + i));
    }
    assert!(
        validate_native_bench(&good)
            .unwrap()
            .ends_with("user-total_ns=75/138")
    );
    assert!(validate_gate_bench(&good, true).is_err());
    assert!(
        validate_native_bench("S7BENCH|samples=128;hz=1;boundary=user-wrapper;verified=1").is_err()
    );
    for bad in [
        good.replace(header, ""),
        good.clone() + header,
        good.replace("samples=128", "samples=127"),
        good.replace("hz=1000000000", "hz=0"),
        good.replace("number=7", "number=8"),
        good.replace("task=2", "task=1"),
        good.replace("gate=0", "gate=1"),
        good.replace("verified=1", "verified=0"),
        good.replace("boundary=user-wrapper", "boundary=pre-iret"),
        good.replace("S7NTIME|0;1;13;2\n", ""),
        good.replace("S7NTIME|1;1001", "S7NTIME|2;1001"),
        good.replace("S7NTIME|0;1;13;2", "S7NTIME|0;1;13;3"),
        good.replace("S7NTIME|0;1;13;2", "S7NTIME|0;1;13"),
        good.replace("S7NTIME|0;1;13;2", "S7NTIME|0;1;13;2;2"),
        good.replace("S7NTIME|0;1;13;2", "S7NTIME|0;0;13;2"),
        good.replace("S7NTIME|0;1;13;2", "S7NTIME|0;14;13;2"),
        good.replace("S7NTIME|1;1001", "S7NTIME|1;12"),
        good.replace("S7NTIME|0;1;13;2", "S7NTIME|0;bad;13;2"),
        good.clone() + "S7NTIME|128;128001;128141;2\n",
        good + "PRIMA|event=panic|status=error\n",
    ] {
        assert!(validate_native_bench(&bad).is_err());
    }
}

#[cfg(test)]
#[test]
fn benchmark_rejects_missing_reordered_regressed_and_duplicate_samples() {
    let header = "S6BENCH|samples=1000;hz=1000000000;boundary=pre-iret;verified=1\n";
    let history =
        "S6HISTORY|deliveries=1000;audit_roots=1000;dedicated_slots_saved=1000;verified=1\n";
    let mut good = history.to_owned() + header;
    for i in 0..1000 {
        let t = i * 10 + 1;
        good.push_str(&format!(
            "S6TIME|{i};{t};{};{};{};{}\n",
            t + 1,
            t + 3,
            t + 6,
            t + 9
        ));
    }
    assert!(
        validate_gate_bench(&good, false)
            .unwrap()
            .contains("total_ns=9/9")
    );
    assert!(validate_gate_bench(&good, true).is_err());
    for bad in [
        good.replace(history, ""),
        good.clone() + history,
        good.replace("dedicated_slots_saved=1000", "dedicated_slots_saved=0"),
        good.replace(header, ""),
        good.clone() + header,
        good.replace("hz=1000000000", "hz=0"),
        good.replace("S6TIME|0;1;2;4;7;10\n", ""),
        good.replace("S6TIME|1;11", "S6TIME|2;11"),
        good.replace("S6TIME|0;1;2", "S6TIME|0;3;2"),
        good.clone() + "S6TIME|1000;10001;10002;10004;10007;10010\n",
        good + "PRIMA|event=panic|status=error\n",
    ] {
        assert!(validate_gate_bench(&bad, false).is_err());
    }
}

#[cfg(test)]
#[test]
fn user_benchmark_requires_complete_ordered_outer_and_kernel_intervals() {
    let history = "S7HISTORY|deliveries=128;audit_roots=128;dedicated_slots_saved=128;verified=1\n";
    let header = "S7BENCH|samples=128;hz=1000000000;boundary=user-wrapper;verified=1\n";
    let mut good = history.to_owned() + header;
    for i in 0..128 {
        let t = i * 1000 + 1;
        good.push_str(&format!(
            "S7TIME|{i};{t};{};{};{};{};{};{}\n",
            t + 1,
            t + 2,
            t + 4,
            t + 7,
            t + 10,
            t + 12 + i
        ));
        good.push_str(&format!("S7PHASE|{i};{};{};{}\n", t + 3, t + 4, t + 8));
    }
    let summary = validate_gate_bench(&good, true).unwrap();
    assert!(summary.contains("kernel-total_ns=9/9"));
    assert!(summary.contains("user-entry_ns=1/1 user-return_ns=65/128 user-total_ns=75/138"));
    assert!(summary.contains("queue-wait_ns=1/1"));
    assert!(summary.contains("resume-client_ns=2/2"));
    assert!(validate_gate_bench(&good, false).is_err());
    for bad in [
        good.replace(history, ""),
        good.clone() + history,
        good.replace("audit_roots=128", "audit_roots=127"),
        good.replace(header, ""),
        good.clone() + header,
        good.replace("hz=1000000000", "hz=0"),
        good.replace("boundary=user-wrapper", "boundary=pre-iret"),
        good.replace("S7TIME|0;1;2;3;5;8;11;13\n", ""),
        good.replace("S7TIME|1;1001", "S7TIME|2;1001"),
        good.replace("S7TIME|0;1;2", "S7TIME|0;3;2"), // begin after kernel entry
        good.replace(";11;13\n", ";11;10\n"),         // end before kernel resume
        good.replace("S7TIME|1;1001", "S7TIME|1;12"), // next begin before previous end
        good.replace("S7TIME|0;1;2", "S7TIME|0;0;2"),
        good.replace("S7TIME|0;1;2;", "S7TIME|0;1;"),
        good.replace("S7PHASE|0;4;5;9\n", ""), // missing phase row
        good.replace("S7PHASE|0;4;5;9", "S7PHASE|0;2;5;9"), // t5 before t1
        good.replace("S7PHASE|0;4;5;9", "S7PHASE|0;5;4;9"), // t5 after t6
        good.replace("S7PHASE|0;4;5;9", "S7PHASE|0;4;5;7"), // t7 before t3
        good.clone() + "S7TIME|128;128001;128002;128003;128005;128008;128011;128141\n",
        good + "PRIMA|event=panic|status=error\n",
    ] {
        assert!(validate_gate_bench(&bad, true).is_err());
    }
}

#[cfg(test)]
#[test]
fn gate_witness_rejects_missing_duplicate_failed_or_panicked_records() {
    let good = "S6GATE|int80=1;fast=1;registers=1;signals=1;retry=1;output_failures=3;duplicate=1;orphan=1;admission=1;rejected=9;audit=1\n";
    assert!(validate_gate_output(good).is_ok());
    for bad in [
        String::new(),
        good.repeat(2),
        good.replace("fast=1", "fast=0"),
        good.replace("output_failures=3", "output_failures=2"),
        good.replace(";admission=1", ""),
        good.replace("admission=1", "admission=0"),
        good.replace(";rejected=9", ""),
        good.replace("rejected=9", "rejected=8"),
        good.to_owned() + "PRIMA|v=1|seq=9|event=panic|status=error\n",
    ] {
        assert!(validate_gate_output(&bad).is_err());
    }
}

fn validate_gate_output(output: &str) -> Result<(), String> {
    let records: Vec<_> = output
        .lines()
        .filter(|line| line.starts_with("S6GATE|"))
        .collect();
    if records
        != [
            "S6GATE|int80=1;fast=1;registers=1;signals=1;retry=1;output_failures=3;duplicate=1;orphan=1;admission=1;rejected=9;audit=1",
        ]
        || output.contains("|event=panic|")
    {
        return Err("missing or invalid G1 gate witness".into());
    }
    Ok(())
}

fn validate_gate_matrix(output: &str, case: &str) -> Result<(), String> {
    let expected = format!("S6MATRIX|case={case};verified=1;state=1;audit=1");
    if !["G2", "G2-death", "G3"].contains(&case)
        || output
            .lines()
            .filter(|line| line.starts_with("S6MATRIX|"))
            .collect::<Vec<_>>()
            != [expected]
        || output.contains("|event=panic|")
    {
        return Err("missing or invalid G2/G3 gate witness".into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn matrix_requires_the_selected_complete_unique_success_record() {
    for case in ["G2", "G2-death", "G3"] {
        let good = format!("S6MATRIX|case={case};verified=1;state=1;audit=1\n");
        assert!(validate_gate_matrix(&good, case).is_ok());
        for bad in [
            good.repeat(2),
            good.replace("verified=1", "verified=0"),
            good.replace(";audit=1", ""),
            good.clone() + "PRIMA|event=panic|status=error",
        ] {
            assert!(validate_gate_matrix(&bad, case).is_err());
        }
        assert!(validate_gate_matrix(&good, "other").is_err());
    }
}

/// Expected terminal failure, distinct from every ordinary success suite. The
/// panic status alone is insufficient: require the nominated guard's evidence.
pub(crate) fn run_bios_gate_audit(image: &Path, site: &str, round: u32) -> Result<(), String> {
    let output = run_captured(image)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(
        root.join(format!("target/prima-os/S6AUDIT-{site}-{round}.log")),
        &output.stdout,
    )
    .map_err(|e| format!("could not preserve audit-stop witness: {e}"))?;
    validate_exit_code(output.status.code(), PANIC_EXIT_CODE)
        .map_err(|e| with_output(e, &output))?;
    crate::gate_audit::validate_output(&output.stdout, site)
        .map_err(|e| with_output(e, &output))?;
    println!("PASS S6AUDIT site={site} round={round} exit=35 unchanged=1");
    Ok(())
}

/// M5–M9：托管程序轮（echo、时间/fd/vfs/meta 探针与 sbase cat/ls 共用同一证据通道）。
pub(crate) fn run_bios_test_program(
    image: &Path,
    name: &str,
    expected_stdout: &[u8],
    expected_ipc: Option<(u64, u64, u64)>,
) -> Result<(u64, u64, u64), String> {
    #[cfg(feature = "network-time")]
    let output = if name == "T1" {
        run_sntp(image)?
    } else {
        run_captured(image)?
    };
    #[cfg(not(feature = "network-time"))]
    let output = run_captured(image)?;
    // 证据落盘：每个托管程序的原始串口流写到 `target/prima-os/<name>.log`，报告引用
    // 计数/输出时不必依赖终端滚动；失败时 `with_output` 仍带完整输出。
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask must be directly under the workspace root");
    let log = workspace
        .join("target/prima-os")
        .join(format!("{name}.log"));
    let _ = std::fs::write(log, &output.stdout);
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    let ipc = protocol::validate_output_impl(
        &output.stdout,
        if name == "N1" { None } else { expected_ipc },
        cfg!(feature = "rtc-utc") && name == "T1",
    )
    .map_err(|error| with_output(error, &output))?;
    if name == "N1" {
        protocol::validate_timed_ipc(ipc, expected_ipc)
            .map_err(|error| with_output(error, &output))?;
    }
    protocol::validate_service_traces(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_native_app_trace(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_user_fault_trace(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_stage5_echo(&output.stdout, name, expected_stdout)
        .map_err(|error| with_output(error, &output))?;
    Ok(ipc)
}

/// M14：带 marker 驱动输入注入的 QEMU 捕获运行器。
///
/// `script` 的每一对 `(marker, bytes)` 在串口输出首次出现 `marker` 时写入 QEMU
/// stdin（即 guest 串口输入）。这样输入不会早于 guest 的读请求被丢弃。
fn run_captured_input(
    image: &Path,
    script: &[(&'static str, &'static [u8])],
) -> Result<CapturedOutput, String> {
    let timeout = bios_timeout()?;
    let qemu = locate_qemu()?;
    let mut command = Command::new(&qemu);
    command.args(qemu_args(image));
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = xtask::spawn_qemu(&mut command)?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let (sender, receiver) = mpsc::channel::<Vec<u8>>();
    let writer = thread::Builder::new()
        .name("prima-qemu-input".to_owned())
        .spawn(move || {
            for chunk in receiver {
                if stdin.write_all(&chunk).is_err() {
                    break;
                }
                let _ = stdin.flush();
            }
        })
        .map_err(|error| format!("failed to start input writer: {error}"))?;
    let script_owned: Vec<(String, Vec<u8>)> = script
        .iter()
        .map(|(marker, bytes)| ((*marker).to_owned(), bytes.to_vec()))
        .collect();
    let reader = thread::Builder::new()
        .name("prima-qemu-stdout".to_owned())
        .spawn(move || {
            let mut out = Vec::new();
            let mut buffer = [0u8; 4096];
            let mut used = vec![false; script_owned.len()];
            let mut stream = stdout;
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        out.extend_from_slice(&buffer[..count]);
                        for (index, (marker, bytes)) in script_owned.iter().enumerate() {
                            if used[index] || marker.is_empty() {
                                continue;
                            }
                            if contains_bytes(&out, marker.as_bytes()) {
                                used[index] = true;
                                let _ = sender.send(bytes.to_vec());
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            out
        })
        .map_err(|error| format!("failed to start QEMU stdout reader: {error}"))?;
    let stderr_reader = thread::Builder::new()
        .name("prima-qemu-stderr".to_owned())
        .spawn(move || {
            let mut out = Vec::new();
            let mut stream = stderr;
            let _ = stream.read_to_end(&mut out);
            out
        })
        .map_err(|error| format!("failed to start QEMU stderr reader: {error}"))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let stdout = reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                return Err(format!(
                    "QEMU timed out after {}s with input script\nstdout:\n{}\nstderr:\n{}",
                    timeout.as_secs(),
                    String::from_utf8_lossy(&stdout),
                    String::from_utf8_lossy(&stderr)
                ));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("failed while waiting for QEMU: {error}"));
            }
        }
    };
    let stdout = reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    let _ = writer.join();
    Ok(CapturedOutput {
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

/// M14：托管程序轮 + marker 驱动串口输入。
pub(crate) fn run_bios_test_input(
    image: &Path,
    name: &str,
    run: usize,
    expected_stdout: &[u8],
    expected_ipc: Option<protocol::InteractiveIpc>,
    script: &[(&'static str, &'static [u8])],
) -> Result<protocol::InteractiveIpc, String> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask must be directly under the workspace root");
    let directory = workspace.join("target/prima-os");
    let run_log = directory.join(format!("{name}-run{run}.log"));
    let output = run_captured_input(image, script).inspect_err(|error| {
        let _ = std::fs::write(&run_log, error);
    })?;
    let _ = std::fs::write(run_log, &output.stdout);
    let log = directory.join(format!("{name}.log"));
    let _ = std::fs::write(log, &output.stdout);
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    let ipc = protocol::validate_output_echo(&output.stdout, None)
        .map_err(|error| with_output(error, &output))?;
    let ipc = protocol::interactive_ipc(&output.stdout, ipc)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_interactive_ipc(ipc, expected_ipc)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_service_traces(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_native_app_trace(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_user_fault_trace(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_stage5_echo(&output.stdout, name, expected_stdout)
        .map_err(|error| with_output(error, &output))?;
    Ok(ipc)
}

/// 用固定 BIOS 参数捕获一次运行（切片 A/B 的既有路径）。
fn bios_timeout() -> Result<Duration, String> {
    match std::env::var("PRIMA_BIOS_TIMEOUT_SECS") {
        Err(std::env::VarError::NotPresent) => Ok(TEST_TIMEOUT),
        Ok(value) => value
            .parse::<u64>()
            .ok()
            .filter(|n| (1..=300).contains(n))
            .map(Duration::from_secs)
            .ok_or_else(|| "expected PRIMA_BIOS_TIMEOUT_SECS in 1..=300".into()),
        Err(e) => Err(e.to_string()),
    }
}
fn run_captured(image: &Path) -> Result<CapturedOutput, String> {
    run_captured_with(qemu_args(image), bios_timeout()?)
}

/// 切片 P：跑一次 BIOS 镜像并返回已通过退出码与事件序列校验的串口输出，
/// 供差分比较器提取 `user_cow_ready` 观测。校验语义与 `run_bios_test` 完全一致。
pub(crate) fn run_bios_capture(image: &Path) -> Result<String, String> {
    let output = run_captured(image)?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_output(&output.stdout).map_err(|error| with_output(error, &output))?;
    protocol::validate_service_traces(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_native_app_trace(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_stage5_capacity(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    protocol::validate_stage5_tty(&output.stdout).map_err(|error| with_output(error, &output))?;
    protocol::validate_user_fault_trace(&output.stdout)
        .map_err(|error| with_output(error, &output))?;
    Ok(output.stdout)
}

/// The Linux image has its own strict protocol in stage6, rather than the
/// ordinary native-service acceptance traces checked by run_bios_capture.
#[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean"))]
pub(crate) fn run_bios_linux_capture(image: &Path) -> Result<String, String> {
    linux_capture(
        image,
        if cfg!(feature = "libos-bench") {
            benchmark_cpus()?
        } else {
            1
        },
    )
}

#[cfg(all(feature = "linux-proxy-lean", feature = "smp-runtime"))]
pub(crate) fn run_isolation_smp(image: &Path) -> Result<String, String> {
    linux_capture(image, 2)
}

#[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean"))]
fn linux_capture(image: &Path, cpus: u8) -> Result<String, String> {
    // 11 例 Linux 差分中 M3 原始 ABI 矩阵约 471 次陷门，TCG 单核下超过
    // 默认 30s 预算；该切片使用与参考 guest 同量级的更宽超时。
    const LINUX_TIMEOUT: Duration = Duration::from_secs(120);
    let args = if cpus == 1 {
        qemu_args(image)
    } else {
        qemu_args_sched(image, cpus)
    };
    let output = run_captured_with(args, LINUX_TIMEOUT)?;
    if cpus > 1 {
        protocol::validate_smp_ap(&output.stdout, cpus).map_err(|e| with_output(e, &output))?;
    }
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    Ok(output.stdout)
}

/// A scenario probe image with its own IPC shape: check the boot exit code and
/// leave the trace assertions to the caller.
pub(crate) fn run_bios_probe_capture(image: &Path) -> Result<String, String> {
    let output = run_captured(image)?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    Ok(output.stdout)
}

pub(crate) fn run_recovery_capture(image: &Path) -> Result<String, String> {
    let output = run_captured_with(qemu_args(image), RECOVERY_TIMEOUT)?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    Ok(output.stdout)
}

/// DG-7-1b：按 DRV-0 设备 profile 的最小子集（`virtio-rng-pci`）跑一次 PCI 枚举镜像。
///
/// 其余参数与冻结的默认 BIOS 启动一致；只插入一个设备，不改默认回归。
pub(crate) fn run_bios_pci_capture(image: &Path) -> Result<String, String> {
    let mut args = qemu_args(image);
    if let Some(index) = args.iter().position(|argument| argument == "-drive") {
        args.splice(
            index..index,
            [OsString::from("-device"), OsString::from("virtio-rng-pci")],
        );
    }
    let output = run_captured_with(args, TEST_TIMEOUT)?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    Ok(output.stdout)
}

/// DRV-3a / DRV-0：独立数据盘的扇区数（16 MiB / 512 B）。
const BLK_TEST_SECTORS: u64 = 32_768;

/// 测试盘每扇区的已知模式；必须与 `prima-user/src/blk_probe.rs` 的校验一致。
fn blk_sector_byte(sector: u64, index: usize) -> u8 {
    if index < 8 {
        (sector ^ 0xa5a5_5a5a_1234_5678).to_le_bytes()[index]
    } else {
        sector.wrapping_mul(31).wrapping_add(index as u64) as u8
    }
}

/// 生成 DRV-0 冻结的 16 MiB 已知模式测试数据盘（git-ignored `target/`）。
fn ensure_blk_test_disk() -> Result<PathBuf, String> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("xtask manifest has no parent")?
        .join("target/prima-os");
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("failed to create {}: {error}", directory.display()))?;
    let path = directory.join("blk-data.img");
    let mut data = vec![0u8; (BLK_TEST_SECTORS * 512) as usize];
    for sector in 0..BLK_TEST_SECTORS {
        let start = (sector * 512) as usize;
        for (index, byte) in data[start..start + 512].iter_mut().enumerate() {
            *byte = blk_sector_byte(sector, index);
        }
    }
    std::fs::write(&path, &data)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
    Ok(path)
}

/// DRV-3a：独立设备测试调用——`virtio-blk-pci` + 已知模式数据盘，不改启动盘。
pub(crate) fn run_bios_blk_capture(image: &Path) -> Result<String, String> {
    let disk = ensure_blk_test_disk()?;
    let mut args = qemu_args(image);
    if let Some(index) = args.iter().position(|argument| argument == "-drive") {
        args.splice(
            index..index,
            [
                OsString::from("-drive"),
                OsString::from(format!(
                    "id=data0,if=none,format=raw,cache=none,file={}",
                    disk.display()
                )),
                OsString::from("-device"),
                OsString::from(
                    "virtio-blk-pci,id=blk0,drive=data0,addr=04.0,disable-legacy=on,queue-size=128",
                ),
            ],
        );
    }
    let output = run_captured_with(args, TEST_TIMEOUT)?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|error| with_output(error, &output))?;
    Ok(output.stdout)
}

/// 通用 QEMU 捕获运行器：给定完整参数与超时，返回退出状态与双流输出。
///
/// 切片 P 的参考 Linux guest 复用此入口（`-kernel`/`-initrd` 参数、独立 180s 超时）。
pub(crate) fn run_captured_with(
    args: Vec<OsString>,
    timeout: Duration,
) -> Result<CapturedOutput, String> {
    let qemu = locate_qemu()?;
    let mut command = Command::new(&qemu);
    command.args(args);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    // Only the opt-in local G6 runner provides a private QMP socket.
    let placement = env::var("PRIMA_G6_QMP").ok();
    if let Some(path) = &placement {
        command.args(["-S", "-qmp", &format!("unix:{path},server=on,wait=off")]);
    }
    let mut child = xtask::spawn_qemu(&mut command)?;

    let placement_started = Instant::now();
    if let Some(path) = &placement {
        let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/g6_placement.py");
        let result = Command::new("python3")
            .arg("-B")
            .arg(helper)
            .arg(child.id().to_string())
            .arg(path)
            .status();
        if !matches!(&result, Ok(status) if status.success()) {
            let cleanup = terminate_child_with(&mut child);
            return Err(format!(
                "G6 placement failed: {result:?}, cleanup: {cleanup:?}"
            ));
        }
    }
    let stdout = child
        .stdout
        .take()
        .expect("stdout is piped when the child is created");
    let stderr = child
        .stderr
        .take()
        .expect("stderr is piped when the child is created");
    let (stdout_reader, stderr_reader) =
        start_readers_with(&mut child, stdout, stderr, spawn_reader)?;
    let started = if placement.is_some() {
        placement_started
    } else {
        Instant::now()
    };

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let cleanup = terminate_child_with(&mut child);
                return match cleanup {
                    Ok(cleanup) => {
                        let streams = join_readers(stdout_reader, stderr_reader);
                        Err(format!(
                            "QEMU timed out after {}s; {cleanup}\n{}",
                            timeout.as_secs(),
                            streams.diagnostics()
                        ))
                    }
                    Err(cleanup) => Err(format!(
                        "QEMU timed out after {}s; {cleanup}; reader threads were not joined because QEMU may still be running",
                        timeout.as_secs()
                    )),
                };
            }
            Err(error) => {
                let cleanup = terminate_child_with(&mut child);
                return match cleanup {
                    Ok(cleanup) => {
                        let streams = join_readers(stdout_reader, stderr_reader);
                        Err(format!(
                            "failed while waiting for QEMU: {error}; {cleanup}\n{}",
                            streams.diagnostics()
                        ))
                    }
                    Err(cleanup) => Err(format!(
                        "failed while waiting for QEMU: {error}; {cleanup}; reader threads were not joined because QEMU may still be running"
                    )),
                };
            }
        }
    };

    join_readers(stdout_reader, stderr_reader)
        .into_output()
        .map(|streams| CapturedOutput {
            status,
            stdout: streams.stdout,
            stderr: streams.stderr,
        })
}

pub(crate) fn locate_qemu() -> Result<PathBuf, String> {
    let executable = if cfg!(windows) {
        "qemu-system-x86_64.exe"
    } else {
        "qemu-system-x86_64"
    };

    if let Some(path) = env::var_os("PATH") {
        for directory in env::split_paths(&path) {
            let candidate = directory.join(executable);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    #[cfg(windows)]
    {
        let winget_path = PathBuf::from(r"C:\Program Files\qemu\qemu-system-x86_64.exe");
        if winget_path.is_file() {
            return Ok(winget_path);
        }
    }

    Err(format!(
        "qemu-system-x86_64 not found; install it with: {QEMU_INSTALL_COMMAND}"
    ))
}

fn qemu_args(image: &Path) -> Vec<OsString> {
    let mut args = vec![
        "-machine".into(),
        "pc-i440fx-8.2".into(),
        "-accel".into(),
        "tcg,thread=single".into(),
        "-cpu".into(),
        "qemu64".into(),
        "-smp".into(),
        "1".into(),
        "-m".into(),
        "128M".into(),
        "-display".into(),
        "none".into(),
        "-monitor".into(),
        "none".into(),
        "-serial".into(),
        "stdio".into(),
        "-no-reboot".into(),
        "-nic".into(),
        "none".into(),
        "-device".into(),
        "isa-debug-exit,iobase=0xf4,iosize=0x04".into(),
        "-drive".into(),
        format!("format=raw,file={}", image.display()).into(),
        "-boot".into(),
        "order=c,strict=on".into(),
    ];
    if cfg!(feature = "rtc-utc") {
        args.extend(["-rtc".into(), "base=utc,clock=vm".into()]);
    }
    if let Some(path) = env::var_os("PRIMA_QEMU_DEBUG_LOG") {
        args.extend(["-d".into(), "int,cpu_reset".into(), "-D".into(), path]);
    }
    args
}

fn validate_exit_code(actual: Option<i32>, expected: i32) -> Result<(), String> {
    match actual {
        Some(actual) if actual == expected => Ok(()),
        Some(actual) => Err(format!(
            "unexpected QEMU exit code: expected {expected}, got {actual}; panic exit code is {PANIC_EXIT_CODE}"
        )),
        None => Err(format!(
            "QEMU returned no numeric exit code; expected {expected}"
        )),
    }
}

type ReaderResult = io::Result<Vec<u8>>;
type ReaderHandle = JoinHandle<ReaderResult>;
type ReaderJob = Box<dyn FnOnce() -> ReaderResult + Send>;

fn spawn_reader(name: &'static str, read: ReaderJob) -> io::Result<ReaderHandle> {
    thread::Builder::new().name(name.to_owned()).spawn(read)
}

fn start_readers_with<Stdout, Stderr, Spawn>(
    child: &mut impl ChildControl,
    stdout: Stdout,
    stderr: Stderr,
    mut spawn: Spawn,
) -> Result<(ReaderHandle, ReaderHandle), String>
where
    Stdout: Read + Send + 'static,
    Stderr: Read + Send + 'static,
    Spawn: FnMut(&'static str, ReaderJob) -> io::Result<ReaderHandle>,
{
    let stdout_reader = match spawn("prima-qemu-stdout", read_job(stdout)) {
        Ok(reader) => reader,
        Err(error) => {
            let startup = format!("failed to start QEMU stdout reader: {error}");
            let cleanup = terminate_child_with(child);
            return Err(startup_cleanup_error(startup, cleanup, false));
        }
    };

    match spawn("prima-qemu-stderr", read_job(stderr)) {
        Ok(stderr_reader) => Ok((stdout_reader, stderr_reader)),
        Err(error) => {
            let startup = format!("failed to start QEMU stderr reader: {error}");
            let cleanup = terminate_child_with(child);
            Err(match cleanup {
                Ok(cleanup) => {
                    let stdout = join_reader(stdout_reader, "stdout").unwrap_or_else(|error| error);
                    format!("{startup}; {cleanup}\nstdout:\n{stdout}")
                }
                Err(cleanup) => startup_cleanup_error(startup, Err(cleanup), true),
            })
        }
    }
}

fn read_job<R>(mut reader: R) -> ReaderJob
where
    R: Read + Send + 'static,
{
    Box::new(move || {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

fn startup_cleanup_error(
    startup: String,
    cleanup: Result<String, String>,
    reader_started: bool,
) -> String {
    match cleanup {
        Ok(cleanup) => format!("{startup}; {cleanup}"),
        Err(cleanup) if reader_started => format!(
            "{startup}; {cleanup}; reader thread was not joined because QEMU may still be running"
        ),
        Err(cleanup) => format!("{startup}; {cleanup}"),
    }
}

struct ReaderResults {
    stdout: Result<String, String>,
    stderr: Result<String, String>,
}

impl ReaderResults {
    fn diagnostics(&self) -> String {
        format!(
            "stdout:\n{}\nstderr:\n{}",
            self.stdout.as_deref().unwrap_or_else(|error| error),
            self.stderr.as_deref().unwrap_or_else(|error| error)
        )
    }

    fn into_output(self) -> Result<CapturedStreams, String> {
        match (self.stdout, self.stderr) {
            (Ok(stdout), Ok(stderr)) => Ok(CapturedStreams { stdout, stderr }),
            (stdout, stderr) => Err(ReaderResults { stdout, stderr }.diagnostics()),
        }
    }
}

fn join_readers(
    stdout_reader: JoinHandle<io::Result<Vec<u8>>>,
    stderr_reader: JoinHandle<io::Result<Vec<u8>>>,
) -> ReaderResults {
    ReaderResults {
        stdout: join_reader(stdout_reader, "stdout"),
        stderr: join_reader(stderr_reader, "stderr"),
    }
}

fn join_reader(
    reader: JoinHandle<io::Result<Vec<u8>>>,
    stream_name: &str,
) -> Result<String, String> {
    let bytes = reader
        .join()
        .map_err(|_| format!("{stream_name} reader thread panicked"))?
        .map_err(|error| format!("failed to read QEMU {stream_name}: {error}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn terminate_child_with(child: &mut impl ChildControl) -> Result<String, String> {
    match child.kill() {
        Ok(()) => child
            .wait()
            .map(|_| "QEMU child terminated".to_owned())
            .map_err(|error| format!("QEMU cleanup failed after kill: wait failed: {error}")),
        Err(kill_error) => match child.try_wait() {
            Ok(Some(_)) => Ok("QEMU child already exited".to_owned()),
            Ok(None) => Err(format!(
                "QEMU cleanup failed: kill failed: {kill_error}; child is still running"
            )),
            Err(wait_error) => Err(format!(
                "QEMU cleanup failed: kill failed: {kill_error}; try_wait failed: {wait_error}"
            )),
        },
    }
}

fn with_output(error: String, output: &CapturedOutput) -> String {
    format!(
        "{error}\nstdout:\n{}\nstderr:\n{}",
        output.stdout, output.stderr
    )
}

#[cfg(any(feature = "disk-test", test))]
fn validate_storage_quota(output: &str, full: bool) -> Result<(), String> {
    let quota: Vec<_> = output.lines().filter(|s| s.starts_with("Q7C|")).collect();
    let required: &[&str] = if full {
        &["Q7C|block=1", "Q7C|space=1", "Q7C|net=1"]
    } else {
        &["Q7C|block=1"]
    };
    if quota != required {
        return Err(format!("quota={quota:?}, expected {required:?}"));
    }
    Ok(())
}

#[cfg(feature = "disk-test")]
/// FS-R3: keep the same data file across independent QEMU processes.
fn storage_boot(image: &Path, disk: &Path, read_only: bool) -> Result<String, String> {
    let args = storage_args(image, disk, read_only)?;
    let output = run_captured_with(args, TEST_TIMEOUT)?;
    std::fs::write(disk.with_extension("log"), &output.stdout).map_err(|e| e.to_string())?;
    validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
        .map_err(|e| with_output(e, &output))?;
    Ok(output.stdout)
}

pub(crate) fn test_storage(image: &Path) -> Result<(), String> {
    #[cfg(not(feature = "disk-test"))]
    {
        let _ = image;
        Err("test-storage requires --features disk-test".to_owned())
    }
    #[cfg(feature = "disk-test")]
    {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target/prima-os/storage");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        for round in 1..=2 {
            for mode in 0..=4u8 {
                let disk = root.join(format!("disk-{round}-{mode}.img"));
                let seed = prima_initgen::rootfs::disk_test_image(mode)
                    .map_err(|e| format!("seed: {e:?}"))?;
                std::fs::write(&disk, &seed).map_err(|e| e.to_string())?;
                for boot in 1..=2 {
                    let output = storage_boot(image, &disk, false)?;
                    std::fs::write(
                        root.join(format!("disk-{round}-{mode}-{boot}.log")),
                        &output,
                    )
                    .map_err(|e| e.to_string())?;
                    let expected = match (mode, boot) {
                        (0, 1) => "FSR3|write=1;bytes=8193;sync=1".to_owned(),
                        (0, _) => "FSR3|reopen=1;bytes=8193;rename=1;mode=1".to_owned(),
                        (_, 1) => format!("FSR3|cut={mode}"),
                        _ => "FSR3|recover=1;consistent=1".to_owned(),
                    };
                    let lines: Vec<_> = output.lines().filter(|s| s.starts_with("FSR3|")).collect();
                    validate_storage_quota(&output, mode == 0 && boot == 1)
                        .map_err(|why| format!("storage mode={mode} boot={boot}: {why}"))?;
                    if lines != [expected.as_str()] {
                        return Err(format!(
                            "storage round={round} mode={mode} boot={boot}: expected {expected}, got {lines:?}"
                        ));
                    }
                    println!("PASS storage round={round} mode={mode} boot={boot}: {expected}");
                }
            }
            for (label, bytes, read_only) in [
                ("invalid", vec![0; 16 * 1024 * 1024], false),
                (
                    "readonly",
                    prima_initgen::rootfs::disk_test_image(0)
                        .map_err(|e| format!("seed: {e:?}"))?,
                    true,
                ),
            ] {
                let disk = root.join(format!("{label}-{round}.img"));
                std::fs::write(&disk, &bytes).map_err(|e| e.to_string())?;
                let output = storage_boot(image, &disk, read_only)?;
                // RedoxFS mount cleanup can need a write, so RO may reject
                // before a writable instance is published.
                let expected = "FSR3|mount_error=1";
                if !output.lines().any(|s| s == expected)
                    || (read_only && !output.contains("FSR3DIAG|readonly=1"))
                    || std::fs::read(&disk).map_err(|e| e.to_string())? != bytes
                {
                    return Err(format!(
                        "{label} did not reject without modifying the disk: {output}"
                    ));
                }
                println!("PASS storage round={round} {label}: unchanged=1");
            }
        }
        Ok(())
    }
}

fn storage_args(image: &Path, disk: &Path, read_only: bool) -> Result<Vec<OsString>, String> {
    let disk = std::fs::canonicalize(disk).map_err(|e| format!("data image: {e}"))?;
    if !disk.is_file()
        || disk == std::fs::canonicalize(image).map_err(|e| e.to_string())?
        || disk.to_string_lossy().contains(',')
    {
        return Err(
            "data image must be a separate regular file with no comma in its path".to_owned(),
        );
    }
    let mut args = qemu_args(image);
    let index = args
        .iter()
        .position(|argument| argument == "-drive")
        .ok_or("missing boot drive")?;
    args.splice(
        index..index,
        [
            OsString::from("-drive"),
            OsString::from(format!(
                "id=data0,if=none,format=raw,cache=none,readonly={},file={}",
                if read_only { "on" } else { "off" },
                disk.display()
            )),
            OsString::from("-device"),
            OsString::from(
                "virtio-blk-pci,id=blk0,drive=data0,addr=04.0,disable-legacy=on,queue-size=128",
            ),
        ],
    );
    Ok(args)
}

/// DRV-5：与 guest 探针逐字节交换三帧的受控宿主对端（`-netdev socket` 连接我方监听）。
fn net_peer_exchange(listener: std::net::TcpListener) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
    const PEER_MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
    const FRAME_LEN: usize = 64;
    fn guest_frame(sequence: u8) -> [u8; FRAME_LEN] {
        let mut frame = [0u8; FRAME_LEN];
        frame[0..6].fill(0xff);
        frame[6..12].copy_from_slice(&MAC);
        frame[12..14].copy_from_slice(&[0x88, 0xb5]);
        frame[14..26].copy_from_slice(b"PRIMA-NET-TX");
        frame[26] = sequence;
        frame
    }
    fn reply_frame(sequence: u8) -> [u8; FRAME_LEN] {
        let mut frame = [0u8; FRAME_LEN];
        frame[0..6].copy_from_slice(&MAC);
        frame[6..12].copy_from_slice(&PEER_MAC);
        frame[12..14].copy_from_slice(&[0x88, 0xb5]);
        frame[14..26].copy_from_slice(b"PRIMA-NET-RX");
        frame[26] = sequence;
        frame
    }
    let mut stream = accept_peer(listener)?;
    for sequence in 0..=2u8 {
        let mut length = [0u8; 4];
        stream
            .read_exact(&mut length)
            .map_err(|error| format!("net peer length frame {sequence}: {error}"))?;
        let size = u32::from_be_bytes(length) as usize;
        if size != FRAME_LEN {
            return Err(format!(
                "net peer frame {sequence}: expected length {FRAME_LEN}, got {size}"
            ));
        }
        let mut frame = [0u8; FRAME_LEN];
        stream
            .read_exact(&mut frame)
            .map_err(|error| format!("net peer payload frame {sequence}: {error}"))?;
        let expected = guest_frame(sequence);
        if frame != expected {
            return Err(format!(
                "net peer frame {sequence} differs:\nexpected={expected:02x?}\nactual  ={frame:02x?}"
            ));
        }
        let reply = reply_frame(sequence);
        stream
            .write_all(&(reply.len() as u32).to_be_bytes())
            .and_then(|()| stream.write_all(&reply))
            .and_then(|()| stream.flush())
            .map_err(|error| format!("net peer reply frame {sequence}: {error}"))?;
    }
    let _ = TcpStream::shutdown(&stream, std::net::Shutdown::Both);
    Ok(())
}

/// DRV-5：独立设备测试调用——virtio-net-pci + 受控 socket 对端，两轮逐字节对比。
pub(crate) fn test_virtio_net(image: &Path) -> Result<(), String> {
    let mut baseline: Option<Vec<String>> = None;
    for run in 1..=2 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
            .map_err(|error| format!("net peer bind: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("net peer addr: {error}"))?
            .port();
        let peer = thread::spawn(move || net_peer_exchange(listener));
        let mut args = qemu_args(image);
        let index = args
            .iter()
            .position(|argument| argument == "-drive")
            .ok_or("missing boot drive")?;
        args.splice(
            index..index,
            [
                OsString::from("-netdev"),
                OsString::from(format!("socket,id=net0,connect=127.0.0.1:{port}")),
                OsString::from("-device"),
                OsString::from(
                    "virtio-net-pci,id=net0,netdev=net0,addr=05.0,disable-legacy=on,mac=52:54:00:12:34:56",
                ),
            ],
        );
        let output = run_captured_with(args, TEST_TIMEOUT);
        let peer_result = peer.join().map_err(|_| "net peer panicked".to_owned())?;
        let output = output?;
        validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
            .map_err(|error| with_output(error, &output))?;
        peer_result.map_err(|error| format!("{error}\nstdout:\n{}", output.stdout))?;
        for expected in [
            "NET|probe=1",
            "NET|id=1af4:1041",
            "NET|queue=256",
            "NET|mac=525400123456",
            "NET|tx=2;len=64",
            "NET|rx=2;len=64",
            "NET|bp=1;n=128",
            "NET|reset=1",
            "NET|reopened=1",
            "NET|stale=1;reclaimed=1",
            "NET|link=1",
            "NET|qreject=1;qbp=1;qreset=1;qstale=1",
            "NET|qsettled=380,320,5",
            "NET|qreleased=76,1",
            "NET|qinflight=0,0",
            "NET|qconsistent=1",
            "NET|done=1",
        ] {
            if !output.stdout.contains(expected) {
                return Err(format!(
                    "DRV-5 run {run} missing witness {expected:?};\n{}",
                    output.stdout
                ));
            }
        }
        let lines: Vec<String> = output
            .stdout
            .lines()
            .filter(|line| line.trim_start().starts_with("NET|"))
            .map(str::to_owned)
            .collect();
        match &baseline {
            Some(previous) if previous != &lines => {
                return Err(format!(
                    "DRV-5 run {run} NET lines differ from run 1:\n{previous:?}\n{lines:?}"
                ));
            }
            None => baseline = Some(lines),
            _ => {}
        }
        println!("PASS virtio-net run={run}");
    }
    Ok(())
}

/// 7-G / 7-F：q35 + intel-iommu 下终止在途读驱动任务，校验安全停止、DMA 失效与
/// 新队列代次读回；两轮 `DRVDEATH|` 见证逐字节一致，并校验独立接管 worker 的
/// `DRVTAKEOVER|spawn,permit,bound,reclaimed` 与身份区分/无失败诊断。
pub(crate) fn test_driver_death(image: &Path) -> Result<(), String> {
    let disk = ensure_blk_test_disk()?;
    let expected = [
        "DRVDEATH|probe=1",
        "DRVDEATH|bind=1",
        "DRVDEATH|armed=1",
        "DRVDEATH|died=1",
        "DRVTAKEOVER|spawn=1",
        "DRVDEATH|rebind=1",
        "DRVDEATH|reset=1",
        "DRVTAKEOVER|permit=1",
        "DRVTAKEOVER|bound=1",
        "DRVDEATH|read=1",
        "DRVDEATH|late=1",
        "DRVTAKEOVER|reclaimed=5",
        "DRVDEATH|done=1",
    ];
    let failure_diags = [
        "clock_unavailable=1",
        "old_alive=1",
        "begin_refused=1",
        "spawn_failed=1",
        "identity_invalid=1",
        "go_failed=1",
        "permit_refused=1",
        "worker_failed=1",
        "bind_refused=1",
        "activate_failed=1",
        "not_done=1",
        "takeover_timeout=1",
        "destroy_failed=1",
        "reset=0",
    ];
    let mut baseline: Option<Vec<String>> = None;
    for run in 1..=2 {
        let mut args = qemu_args(image);
        let machine = args
            .iter()
            .position(|argument| argument == "-machine")
            .ok_or("missing -machine")?;
        args[machine + 1] = OsString::from("q35");
        let index = args
            .iter()
            .position(|argument| argument == "-drive")
            .ok_or("missing boot drive")?;
        args.splice(
            index..index,
            [
                OsString::from("-device"),
                OsString::from("intel-iommu"),
                OsString::from("-drive"),
                OsString::from(format!(
                    "id=data0,if=none,format=raw,cache=none,file={}",
                    disk.display()
                )),
                OsString::from("-device"),
                OsString::from(
                    "virtio-blk-pci,id=blk0,drive=data0,addr=04.0,disable-legacy=on,queue-size=128,iommu_platform=on",
                ),
            ],
        );
        let output = run_captured_with(args, RECOVERY_TIMEOUT)?;
        validate_takeover_dma(&output.stderr).map_err(|error| with_output(error, &output))?;
        validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
            .map_err(|error| with_output(error, &output))?;
        let lines: Vec<String> = output
            .stdout
            .lines()
            .filter(|line| {
                line.trim_start().starts_with("DRVDEATH|")
                    || line.trim_start().starts_with("DRVTAKEOVER|")
            })
            .map(str::to_owned)
            .collect();
        if lines != expected {
            return Err(format!(
                "7-G driver death run {run} unexpected trace {lines:?}; expected {expected:?}"
            ));
        }
        match &baseline {
            Some(previous) if previous != &lines => {
                return Err(format!(
                    "7-G driver death run {run} DRVDEATH lines differ from run 1:\n{previous:?}\n{lines:?}"
                ));
            }
            None => baseline = Some(lines),
            _ => {}
        }
        for line in output.stdout.lines() {
            let line = line.trim();
            if let Some(token) = failure_diags.iter().find(|token| line.contains(*token)) {
                return Err(format!(
                    "7-G driver death run {run} diagnostic failure {token}: {line}"
                ));
            }
        }
        let diag = output
            .stdout
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with("DRVDEATHDIAG|old_did="))
            .ok_or_else(|| format!("7-G driver death run {run} missing takeover diagnostic"))?;
        let field = |key: &str| -> Option<u64> {
            diag.split(';')
                .find_map(|part| part.strip_prefix(key))
                .and_then(|value| value.parse::<u64>().ok())
        };
        let old_cookie = field("old_cookie=")
            .ok_or_else(|| format!("7-G driver death run {run} missing old_cookie"))?;
        let new_cookie = field("new_cookie=")
            .ok_or_else(|| format!("7-G driver death run {run} missing new_cookie"))?;
        if old_cookie == 0 || new_cookie == 0 || old_cookie == new_cookie {
            return Err(format!(
                "7-G driver death run {run} takeover cookies not distinct: old={old_cookie} new={new_cookie}"
            ));
        }
        println!("PASS driver-death run={run}");
    }
    Ok(())
}

/// 7-G R4：q35 + intel-iommu 下同一镜像内存活动态应用跨驱动死亡续行；
/// 两轮校验基础接管见证与 `DRVDEATHR4|` 顺序及诊断。
pub(crate) fn test_driver_death_r4(image: &Path, cpus: u8) -> Result<(), String> {
    let disk = ensure_blk_test_disk()?;
    let mut prefixes = [
        (cfg!(feature = "driver-manager-handoff"), 0),
        (cfg!(feature = "driver-manager-prefix-2"), 2),
        (cfg!(feature = "driver-manager-prefix-3"), 3),
        (cfg!(feature = "driver-manager-prefix-4"), 4),
        (cfg!(feature = "driver-manager-prefix-5"), 5),
    ]
    .into_iter()
    .filter_map(|(active, n)| active.then_some(n));
    let released = prefixes.next().unwrap_or(1);
    let pending = cfg!(feature = "driver-manager-pending-drop");
    if pending && released == 0 {
        return Err("pending drop requires at least one destroyed segment".into());
    }
    if prefixes.next().is_some() {
        return Err("select only one manager checkpoint".into());
    }
    let base_expected = [
        "DRVDEATH|probe=1",
        "DRVDEATH|bind=1",
        "DRVDEATH|armed=1",
        "DRVDEATH|died=1",
        "DRVTAKEOVER|spawn=1",
        "DRVDEATH|rebind=1",
        "DRVDEATH|reset=1",
        "DRVTAKEOVER|permit=1",
        "DRVTAKEOVER|bound=1",
        "DRVDEATH|read=1",
        "DRVDEATH|late=1",
        "DRVTAKEOVER|reclaimed=5",
    ];
    let r4_expected = [
        "DRVDEATHR4|app_up=1",
        "DRVDEATHR4|app_committed=1",
        "DRVDEATHR4|app_submitted=1",
        #[cfg(feature = "driver-death-revoke")]
        "DRVDEATHR4|revoked=4",
        "DRVDEATHR4|probe_done=1",
        "DRVDEATHR4|app_checked=1",
        "DRVDEATHR4|old_request=1",
        "DRVDEATHR4|committed_ok=1",
        "DRVDEATHR4|new_request=1",
        "DRVDEATHR4|service_ready=1",
        "DRVDEATHR4|reply_lost=1",
        "DRVDEATHR4|existing_result=1",
        "DRVDEATHR4|uncertain_unknown=1",
        "DRVDEATHR4|unknown_no_replay=1",
        "DRVDEATHR4|adjudicated=1",
        #[cfg(feature = "driver-death-dyn")]
        "DRVDEATHR4|elf_tls_restored=1",
        "DRVDEATHR4|done=1",
    ];
    let failure_diags = [
        "clock_unavailable=1",
        "old_alive=1",
        "begin_refused=1",
        "spawn_failed=1",
        "identity_invalid=1",
        "go_failed=1",
        "permit_refused=1",
        "worker_failed=1",
        "bind_refused=1",
        "activate_failed=1",
        "not_done=1",
        "takeover_timeout=1",
        "destroy_failed=1",
        "reset=0",
        "r4_roles_failed=1",
        "r4_old_failed=1",
        "r4_app_failed=1",
        "r4_service_invalid=1",
        "r4_not_done=1",
        "r4_service_timeout=1",
    ];
    let mut base_baseline: Option<Vec<String>> = None;
    let mut r4_baseline: Option<Vec<String>> = None;
    for run in 1..=2 {
        let mut args = if cpus == 1 {
            qemu_args(image)
        } else {
            qemu_args_sched(image, cpus)
        };
        let machine = args
            .iter()
            .position(|argument| argument == "-machine")
            .ok_or("missing -machine")?;
        args[machine + 1] = OsString::from("q35");
        let index = args
            .iter()
            .position(|argument| argument == "-drive")
            .ok_or("missing boot drive")?;
        args.splice(
            index..index,
            [
                OsString::from("-device"),
                OsString::from("intel-iommu"),
                OsString::from("-drive"),
                OsString::from(format!(
                    "id=data0,if=none,format=raw,cache=none,file={}",
                    disk.display()
                )),
                OsString::from("-device"),
                OsString::from(
                    "virtio-blk-pci,id=blk0,drive=data0,addr=04.0,disable-legacy=on,queue-size=128,iommu_platform=on",
                ),
            ],
        );
        let output = run_captured_with(args, RECOVERY_TIMEOUT)?;
        validate_takeover_dma(&output.stderr).map_err(|error| with_output(error, &output))?;
        validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
            .map_err(|error| with_output(error, &output))?;
        if cpus > 1 {
            protocol::validate_smp_ap(&output.stdout, cpus)
                .map_err(|error| with_output(error, &output))?;
        }
        if cfg!(feature = "driver-manager-loss") {
            if cfg!(feature = "driver-manager-settle") {
                validate_manager_settle(&output.stdout, released, pending)
                    .map_err(|e| with_output(e, &output))?;
                println!(
                    "PASS manager loss after unregister run={run} cpus={cpus} pending_drop={pending} resumed={}",
                    5 - released
                );
                continue;
            }
            validate_manager_loss(&output.stdout).map_err(|e| with_output(e, &output))?;
            println!("PASS manager loss before activation run={run} cpus={cpus} isolated=5");
            continue;
        }
        let pick = |prefixes: &[&str]| -> Vec<String> {
            output
                .stdout
                .lines()
                .map(str::trim)
                .filter(|line| prefixes.iter().any(|prefix| line.starts_with(prefix)))
                .map(str::to_owned)
                .collect()
        };
        if cfg!(feature = "driver-death-revoke") && !revocation_in_window(&output.stdout) {
            return Err(with_output(
                format!("run {run} missing or mistimed revocation"),
                &output,
            ));
        }
        let base = pick(&["DRVDEATH|", "DRVTAKEOVER|"]);
        let r4 = pick(&["DRVDEATHR4|"]);
        if base != base_expected {
            return Err(with_output(
                format!("run {run} base trace {base:?}"),
                &output,
            ));
        }
        if r4 != r4_expected {
            return Err(with_output(format!("run {run} r4 trace {r4:?}"), &output));
        }
        match &base_baseline {
            Some(previous) if previous != &base => {
                return Err(format!("run {run} base differs"));
            }
            None => base_baseline = Some(base),
            _ => {}
        }
        match &r4_baseline {
            Some(previous) if previous != &r4 => {
                return Err(format!("run {run} r4 differs"));
            }
            None => r4_baseline = Some(r4),
            _ => {}
        }
        for line in output.stdout.lines() {
            let line = line.trim();
            if let Some(token) = failure_diags.iter().find(|token| line.contains(*token)) {
                return Err(format!("run {run} diagnostic failure {token}: {line}"));
            }
        }
        let mut diag = std::collections::HashMap::new();
        for line in output.stdout.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("DRVDEATHR4DIAG|")
                && let Some((key, value)) = rest.split_once('=')
                && let Ok(number) = value.parse::<u64>()
            {
                diag.insert(key.to_owned(), number);
            }
        }
        let get = |key: &str| {
            diag.get(key)
                .copied()
                .ok_or_else(|| format!("run {run} missing R4 diag {key}"))
        };
        let (app, worker, old) = (
            get("app_cookie")?,
            get("worker_cookie")?,
            get("old_cookie")?,
        );
        if app == 0 || worker == 0 || old == 0 || app == worker || app == old || worker == old {
            return Err(format!(
                "run {run} R4 identities not distinct: {app}/{worker}/{old}"
            ));
        }
        if get("service_epoch")? != 2
            || get("side_effects")? != 4
            || get("mapping_seq")? != 2
            || get("lease_seq")? < 1
            || get("audit_seq")? < 1
            || !r4_progress_valid(
                get("other_at_arm")?,
                get("other_during_takeover")?,
                get("other_completions")?,
            )
            || get("ready_state")? != 1
            || get("ready_seq")? != 4
            || get("ready_epoch")? != 2
            || get("service_effects")? != 2
        {
            return Err(format!("run {run} R4 diag mismatch: {diag:?}"));
        }
        println!(
            "PASS driver-death-r4 run={run} cpus={cpus} elf={} other_during_takeover={}",
            cfg!(feature = "driver-death-dyn"),
            get("other_during_takeover")?
        );
    }
    Ok(())
}

// The standalone IOMMU negative probe intentionally triggers translation faults.
fn validate_takeover_dma(stderr: &str) -> Result<(), String> {
    if let Some(line) = stderr
        .lines()
        .find(|line| line.contains("vtd_iova_to_slpte") || line.contains("vtd_iommu_translate"))
    {
        return Err(format!("unexpected VT-d fault during takeover: {line}"));
    }
    Ok(())
}

fn validate_manager_settle(stdout: &str, released: usize, pending: bool) -> Result<(), String> {
    if released > 5 || (pending && released == 0) {
        return Err("invalid manager release count".into());
    }
    let before = format!("DRVLOSS|released_before={released}");
    let after = format!("DRVLOSS|released_after={}", 5 - released);
    let mut expected = vec![
        "DRVDEATH|died=1",
        "DRVTAKEOVER|permit=1",
        "DRVTAKEOVER|bound=1",
        "DRVDEATH|read=1",
        "DRVDEATH|late=1",
        before.as_str(),
        after.as_str(),
        "DRVLOSS|remaining=0",
    ];
    let pending_slot;
    if pending {
        pending_slot = format!("DRVLOSS|pending_drop_slot={}", released - 1);
        expected.insert(5, &pending_slot);
    }
    if stdout
        .lines()
        .map(str::trim)
        .filter(|line| {
            expected.contains(line)
                || line.starts_with("DRVLOSS|")
                || line.contains("|reclaimed=")
                || line.contains("|service_ready=")
                || line.contains("|done=")
                || line.contains("|checkpoint_failed=")
        })
        .eq(expected.iter().copied())
    {
        Ok(())
    } else {
        Err("invalid partial settlement after manager death".into())
    }
}

fn validate_manager_loss(stdout: &str) -> Result<(), String> {
    let expected = [
        "DRVDEATH|died=1",
        "DRVTAKEOVER|permit=1",
        "DRVTAKEOVER|bound=1",
        "DRVLOSS|before_activate=1",
        "DRVTAKEOVERDIAG|held_guards=5",
        "DRVLOSS|isolated=5",
        "DRVLOSS|custody=5",
    ];
    let mut events = stdout.lines().map(str::trim).filter(|line| {
        expected.contains(line) || line.starts_with("DRVTAKEOVERDIAG|manager_lost=")
    });
    if events.by_ref().take(4).ne(expected[..4].iter().copied())
        || !events
            .next()
            .and_then(|line| line.strip_prefix("DRVTAKEOVERDIAG|manager_lost="))
            .and_then(|raw| raw.parse::<u64>().ok())
            .is_some_and(|cookie| cookie >> 32 != 0)
        || events.ne(expected[4..].iter().copied())
        || [
            "|activate=",
            "|reclaimed=",
            "|service_ready=",
            "|done=",
            "|manager_destroy_failed=",
            "|activation_timeout=",
        ]
        .iter()
        .any(|tag| stdout.contains(tag))
    {
        return Err("missing manager death or unsafe progress after manager loss".into());
    }
    Ok(())
}

fn revocation_in_window(stdout: &str) -> bool {
    let events = [
        "DRVDEATH|died=1",
        "DRVDEATHR4|revoked=4",
        "DRVDEATHR4|probe_done=1",
    ];
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| events.contains(line))
        .eq(events)
}

fn r4_progress_valid(before: u64, during: u64, total: u64) -> bool {
    during > 0
        && total
            .checked_sub(before)
            .is_some_and(|delta| delta >= during)
}

/// 7-F / DRV-1：q35 + intel-iommu 下的域绑定与非法 DMA 拒绝（两轮逐字节见证）。
pub(crate) fn test_iommu(image: &Path) -> Result<(), String> {
    let disk = ensure_blk_test_disk()?;
    let peer_disk = disk.with_file_name("iommu-peer.img");
    let mut peer_data = vec![0u8; 4096 * 17];
    for (index, block) in peer_data.as_chunks_mut::<4096>().0.iter_mut().enumerate() {
        block.fill(0x60 + index as u8);
    }
    std::fs::write(&peer_disk, peer_data).map_err(|e| format!("IOMMU peer disk: {e}"))?;
    let mut baseline: Option<Vec<String>> = None;
    for run in 1..=2 {
        let mut args = qemu_args(image);
        let machine = args
            .iter()
            .position(|argument| argument == "-machine")
            .ok_or("missing -machine")?;
        args[machine + 1] = OsString::from("q35");
        let index = args
            .iter()
            .position(|argument| argument == "-drive")
            .ok_or("missing boot drive")?;
        args.splice(
            index..index,
            [
                OsString::from("-device"),
                OsString::from("intel-iommu"),
                OsString::from("-drive"),
                OsString::from(format!(
                    "id=data0,if=none,format=raw,cache=none,file={}",
                    disk.display()
                )),
                OsString::from("-device"),
                OsString::from(
                    "virtio-blk-pci,id=blk0,drive=data0,addr=04.0,disable-legacy=on,queue-size=128,iommu_platform=on",
                ),
                OsString::from("-drive"),
                OsString::from(format!(
                    "id=data1,if=none,format=raw,cache=none,file={}",
                    peer_disk.display()
                )),
                OsString::from("-device"),
                OsString::from(
                    "virtio-blk-pci,id=blk1,drive=data1,addr=05.0,disable-legacy=on,queue-size=128,iommu_platform=on",
                ),
            ],
        );
        let output = run_captured_with(args, RECOVERY_TIMEOUT)?;
        validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
            .map_err(|error| with_output(error, &output))?;
        let data = std::fs::read(&disk).map_err(|err| format!("read recovered disk: {err}"))?;
        let first = blk_sector_byte(8, 0);
        let marker = if run == 1 { !first } else { first };
        if data.len() != BLK_TEST_SECTORS as usize * 512
            || data.iter().enumerate().any(|(i, byte)| {
                let original = blk_sector_byte((i / 512) as u64, i % 512);
                *byte
                    != if (4096..8192).contains(&i) {
                        marker
                    } else {
                        original
                    }
            })
        {
            return Err(format!("IOMMU run {run} unexpected disk contents"));
        }
        let expected = [
            "IOMMU|peer_did=1;before=1",
            "IOMMU|probe=1",
            "IOMMU|id=1af4:1042",
            "IOMMU|bind=1;did=2",
            "IOMMU|read=1;st=0",
            "IOMMU|deny=1;same=1",
            "IOMMU|rebind_readonly=1",
            "IOMMU|progress=1;reset=1",
            "IOMMU|reclaimed=1",
            "IOMMU|reconcile=1",
            "IOMMU|done=1",
            "IOMMU|peer_after=16",
        ];
        let lines: Vec<String> = output
            .stdout
            .lines()
            .filter(|line| line.trim_start().starts_with("IOMMU|"))
            .map(str::to_owned)
            .collect();
        if lines != expected {
            return Err(format!("IOMMU run {run} unexpected trace {lines:?}"));
        }
        match &baseline {
            Some(previous) if previous != &lines => {
                return Err(format!(
                    "7-F IOMMU run {run} IOMMU lines differ from run 1:\n{previous:?}\n{lines:?}"
                ));
            }
            None => baseline = Some(lines),
            _ => {}
        }
        println!("PASS iommu run={run}");
    }
    Ok(())
}

/// 7-F：单块系统盘（MBR 引导分区 + 0xDA RedoxFS 根分区），从该盘独立启动并验证
/// 跨重启文件持久化；两轮写/重开矩阵各使用全新系统盘。
#[cfg(feature = "disk-test")]
pub(crate) fn test_boot_disk(image: &Path) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/prima-os/boot-disk");
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let boot = std::fs::read(image).map_err(|e| format!("read boot image: {e}"))?;
    if boot.len() < 512 || boot[510] != 0x55 || boot[511] != 0xaa {
        return Err("boot image has no MBR signature".to_owned());
    }
    let boot_sectors = boot.len().div_ceil(512) as u64;
    let start_lba = boot_sectors.div_ceil(2048) * 2048;
    for round in 1..=2 {
        let volume = prima_initgen::rootfs::disk_test_image(0)
            .map_err(|e| format!("system volume seed: {e:?}"))?;
        if volume.len() % 4096 != 0 {
            return Err("system volume is not 4 KiB aligned".to_owned());
        }
        let sectors = (volume.len() / 512) as u32;
        let mut system = boot.clone();
        system.resize(start_lba as usize * 512, 0);
        system.extend_from_slice(&volume);
        let entry = 446 + 2 * 16;
        system[entry] = 0x00;
        system[entry + 4] = 0xda;
        system[entry + 8..entry + 12].copy_from_slice(&(start_lba as u32).to_le_bytes());
        system[entry + 12..entry + 16].copy_from_slice(&sectors.to_le_bytes());
        let disk = root.join(format!("system-{round}.img"));
        std::fs::write(&disk, &system).map_err(|e| e.to_string())?;
        for boot_round in 1..=2 {
            let mut args = qemu_args(image);
            // Remove the IDE boot drive; the single system disk is attached as virtio-blk.
            let drive = args
                .iter()
                .position(|argument| argument == "-drive")
                .ok_or("missing IDE boot drive")?;
            args.drain(drive..drive + 2);
            let insert = args
                .iter()
                .position(|argument| argument == "-boot")
                .ok_or("missing -boot")?;
            args.splice(
                insert..insert,
                [
                    OsString::from("-drive"),
                    OsString::from(format!(
                        "id=boot0,if=none,format=raw,cache=none,file={}",
                        disk.display()
                    )),
                    OsString::from("-device"),
                    OsString::from(
                        "virtio-blk-pci,id=blk0,drive=boot0,addr=04.0,disable-legacy=on,queue-size=128",
                    ),
                ],
            );
            let output = run_captured_with(args, TEST_TIMEOUT)?;
            validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
                .map_err(|error| with_output(error, &output))?;
            if !output
                .stdout
                .lines()
                .filter(|line| line.starts_with("G7|"))
                .eq(["G7|read_recovered=1"])
            {
                return Err(with_output(
                    "expected one recovered system disk read".to_owned(),
                    &output,
                ));
            }
            let expected = if boot_round == 1 {
                "FSR3|write=1;bytes=8193;sync=1"
            } else {
                "FSR3|reopen=1;bytes=8193;rename=1;mode=1"
            };
            let lines: Vec<_> = output
                .stdout
                .lines()
                .filter(|s| s.starts_with("FSR3|"))
                .collect();
            if lines != [expected] {
                return Err(format!(
                    "boot-disk round={round} boot={boot_round}: expected {expected}, got {lines:?}\n{}",
                    output.stdout
                ));
            }
            println!("PASS boot-disk round={round} boot={boot_round}: {expected}");
        }
    }
    Ok(())
}

pub(crate) fn run_bios_storage(image: &Path, disk: &Path) -> Result<(), String> {
    let status = Command::new(locate_qemu()?)
        .args(storage_args(image, disk, false)?)
        .status()
        .map_err(|e| format!("storage QEMU: {e}"))?;
    validate_exit_code(status.code(), SUCCESS_EXIT_CODE)
}

fn accept_peer(listener: std::net::TcpListener) -> Result<std::net::TcpStream, String> {
    use std::time::{Duration, Instant};
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("net peer listener: {error}"))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("net peer: QEMU did not connect within 20s".to_owned());
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(format!("net peer accept: {error}")),
        }
    };
    stream
        .set_nonblocking(false)
        .map_err(|error| format!("net peer blocking mode: {error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(25)))
        .map_err(|error| format!("net peer read timeout: {error}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| format!("net peer write timeout: {error}"))?;
    Ok(stream)
}
#[cfg(feature = "network-time")]
fn sntp_exchange(listener: std::net::TcpListener) -> Result<(), String> {
    use prima_runtime::{sntp, time::UnixTime};
    use std::io::{Read, Write};
    let mut stream = accept_peer(listener)?;
    stream
        .set_read_timeout(Some(RECOVERY_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut bytes = [0; 94];
    stream.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    if bytes[..4] != 90u32.to_be_bytes() {
        return Err("bad SNTP length".into());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let reply = sntp::response(
        bytes[4..].try_into().unwrap(),
        UnixTime {
            sec: now.as_secs() as i64,
            nsec: now.subsec_nanos(),
        },
    )
    .ok_or("bad SNTP request")?;
    bytes[4..].copy_from_slice(&reply);
    stream.write_all(&bytes).map_err(|e| e.to_string())?;
    let mut end = [0];
    let _ = stream.read(&mut end);
    Ok(())
}
#[cfg(feature = "network-time")]
fn run_sntp(image: &Path) -> Result<CapturedOutput, String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("net peer bind: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("net peer addr: {error}"))?
        .port();
    let peer = thread::spawn(move || sntp_exchange(listener));
    let mut args = qemu_args(image);
    let index = args
        .iter()
        .position(|argument| argument == "-drive")
        .ok_or("missing boot drive")?;
    args.splice(
            index..index,
            [
                OsString::from("-netdev"),
                OsString::from(format!("socket,id=net0,connect=127.0.0.1:{port}")),
                OsString::from("-device"),
                OsString::from(
                    "virtio-net-pci,id=net0,netdev=net0,addr=05.0,disable-legacy=on,mac=52:54:00:12:34:56",
                ),
            ],
        );

    let output = run_captured_with(args, RECOVERY_TIMEOUT);
    let result = peer.join().map_err(|_| "SNTP peer panicked")?;
    let output = output?;
    result?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    #[test]
    fn checkpoint_trace_requires_ordered_one_plus_four_and_zero_residue() {
        let trace = [
            "DRVDEATH|died=1",
            "DRVTAKEOVER|permit=1",
            "DRVTAKEOVER|bound=1",
            "DRVDEATH|read=1",
            "DRVDEATH|late=1",
            "DRVLOSS|released_before=1",
            "DRVLOSS|released_after=4",
            "DRVLOSS|remaining=0",
        ]
        .join("\n");
        for released in 0..=5 {
            let log = trace
                .replace("before=1", &format!("before={released}"))
                .replace("after=4", &format!("after={}", 5 - released));
            assert!(super::validate_manager_settle(&log, released, false).is_ok());
            assert!(super::validate_manager_settle(&log, released, true).is_err());
            if released > 0 {
                let pending = log.replace(
                    "DRVLOSS|released_before",
                    &format!(
                        "DRVLOSS|pending_drop_slot={}\nDRVLOSS|released_before",
                        released - 1
                    ),
                );
                assert!(super::validate_manager_settle(&pending, released, true).is_ok());
                assert!(super::validate_manager_settle(&pending, released, false).is_err());
                let wrong = pending.replace("pending_drop_slot=", "pending_drop_slot=9");
                assert!(super::validate_manager_settle(&wrong, released, true).is_err());
            }
            assert!(super::validate_manager_settle(&log, (released + 1) % 6, false).is_err());
        }
        assert!(super::validate_manager_settle(&trace, 6, false).is_err());
        for bad in [
            trace.replace("remaining=0", "remaining=1"),
            trace.replace("released_after=4", "released_after=5"),
            trace.replace("DRVLOSS|released_before=1", ""),
            format!("{trace}\nDRVLOSS|released_after=4"),
            format!("{trace}\nDRVDEATHR4|service_ready=1"),
        ] {
            assert!(super::validate_manager_settle(&bad, 1, false).is_err());
        }
    }

    #[test]
    fn isolated_worker_requires_proven_loss_and_no_reclaim() {
        let trace = [
            "DRVDEATH|died=1",
            "DRVTAKEOVER|permit=1",
            "DRVTAKEOVER|bound=1",
            "DRVLOSS|before_activate=1",
            "DRVTAKEOVERDIAG|manager_lost=4294967300",
            "DRVTAKEOVERDIAG|held_guards=5",
            "DRVLOSS|isolated=5",
            "DRVLOSS|custody=5",
        ]
        .join("\n");
        assert!(super::validate_manager_loss(&trace).is_ok());
        for bad in [
            trace.replace("4294967300", "0"),
            trace.replace("held_guards=5", "held_guards=4"),
            trace.replace("DRVLOSS|before_activate=1", ""),
            format!("{trace}\nDRVTAKEOVER|reclaimed=5"),
            format!("{trace}\nDRVDEATHR4|done=1"),
            format!("{trace}\nDRVTAKEOVERDIAG|activate=1"),
            format!("{trace}\nDRVLOSS|isolated=5"),
        ] {
            assert!(super::validate_manager_loss(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn revocation_must_complete_once_between_death_and_probe_end() {
        let death = "DRVDEATH|died=1";
        let revoke = "DRVDEATHR4|revoked=4";
        let end = "DRVDEATHR4|probe_done=1";
        assert!(super::revocation_in_window(
            &[death, "other", revoke, end].join("\n")
        ));
        for events in [
            vec![death, end],
            vec![revoke, death, end],
            vec![death, end, revoke],
            vec![death, revoke, revoke, end],
        ] {
            assert!(!super::revocation_in_window(&events.join("\n")));
        }
    }

    #[test]
    fn takeover_rejects_vtd_faults_even_with_successful_guest_exit() {
        assert!(super::validate_takeover_dma("").is_ok());
        for fault in [
            "vtd_iova_to_slpte: detected slpte permission error",
            "vtd_iommu_translate: detected translation failure",
        ] {
            assert!(super::validate_takeover_dma(&format!("warning\nqemu: {fault}")).is_err());
        }
    }

    #[test]
    fn r4_progress_requires_new_acknowledgements_inside_the_window() {
        assert!(super::r4_progress_valid(3, 1, 5));
        assert!(!super::r4_progress_valid(3, 0, 5));
        assert!(!super::r4_progress_valid(3, 2, 4));
        assert!(!super::r4_progress_valid(u64::MAX, 1, 0));
    }

    #[test]
    fn storage_quota_rejects_missing_repeated_or_failed_checks() {
        let ok = "Q7C|block=1\nQ7C|space=1\nQ7C|net=1\n";
        assert!(super::validate_storage_quota(ok, true).is_ok());
        assert!(super::validate_storage_quota(ok, false).is_err());
        for bad in [
            ok.repeat(2),
            ok.replace("net=1", "net=0"),
            ok.replace("Q7C|space=1", ""),
            ok.replace("Q7C|block=1", ""),
        ] {
            assert!(super::validate_storage_quota(&bad, true).is_err());
        }
    }

    use super::{
        ChildControl, PANIC_EXIT_CODE, SUCCESS_EXIT_CODE, TEST_TIMEOUT, join_readers, qemu_args,
        start_readers_with, terminate_child_with, validate_exit_code,
    };
    use std::{
        io::{self, Cursor},
        path::Path,
        process::{Command, ExitStatus},
        sync::mpsc,
        thread,
        time::Duration,
    };

    struct FakeChild {
        kill_error: Option<io::Error>,
        try_wait_result: Option<io::Result<Option<ExitStatus>>>,
        wait_result: Option<io::Result<ExitStatus>>,
        wait_signal: Option<mpsc::Sender<()>>,
        calls: Vec<&'static str>,
    }

    impl ChildControl for FakeChild {
        fn kill(&mut self) -> io::Result<()> {
            self.calls.push("kill");
            self.kill_error.take().map_or(Ok(()), Err)
        }

        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            self.calls.push("try_wait");
            self.try_wait_result
                .take()
                .expect("test configures one try_wait result")
        }

        fn wait(&mut self) -> io::Result<ExitStatus> {
            self.calls.push("wait");
            if let Some(signal) = self.wait_signal.take() {
                signal.send(()).expect("test receiver remains open");
            }
            self.wait_result
                .take()
                .expect("test configures one wait result")
        }
    }

    #[test]
    fn first_reader_startup_failure_terminates_and_reaps_child() {
        let mut child = FakeChild {
            kill_error: None,
            try_wait_result: None,
            wait_result: Some(Ok(success_status())),
            wait_signal: None,
            calls: Vec::new(),
        };
        let mut spawn_calls = 0;
        let mut reader_names = Vec::new();
        let error = start_readers_with(
            &mut child,
            Cursor::new(Vec::<u8>::new()),
            Cursor::new(Vec::<u8>::new()),
            |name, _| {
                spawn_calls += 1;
                reader_names.push(name);
                Err(io::Error::other("stdout spawn denied"))
            },
        )
        .unwrap_err();

        assert_eq!(spawn_calls, 1);
        assert_eq!(reader_names, ["prima-qemu-stdout"]);
        assert_eq!(child.calls, ["kill", "wait"]);
        assert!(error.contains("failed to start QEMU stdout reader: stdout spawn denied"));
        assert!(error.contains("QEMU child terminated"));
    }

    #[test]
    fn second_reader_startup_failure_cleans_child_then_joins_first_reader() {
        let (cleanup_confirmed, cleanup_observed) = mpsc::channel();
        let mut cleanup_observed = Some(cleanup_observed);
        let mut child = FakeChild {
            kill_error: None,
            try_wait_result: None,
            wait_result: Some(Ok(success_status())),
            wait_signal: Some(cleanup_confirmed),
            calls: Vec::new(),
        };
        let mut spawn_calls = 0;
        let mut reader_names = Vec::new();
        let error = start_readers_with(
            &mut child,
            Cursor::new(b"stdout preserved".to_vec()),
            Cursor::new(Vec::<u8>::new()),
            |name, read| {
                spawn_calls += 1;
                reader_names.push(name);
                if spawn_calls == 1 {
                    let cleanup_observed = cleanup_observed
                        .take()
                        .expect("test starts the stdout reader once");
                    Ok(thread::spawn(move || {
                        cleanup_observed
                            .recv_timeout(Duration::from_secs(1))
                            .map_err(io::Error::other)?;
                        read()
                    }))
                } else {
                    Err(io::Error::other("stderr spawn denied"))
                }
            },
        )
        .unwrap_err();

        assert_eq!(spawn_calls, 2);
        assert_eq!(reader_names, ["prima-qemu-stdout", "prima-qemu-stderr"]);
        assert_eq!(child.calls, ["kill", "wait"]);
        assert!(error.contains("failed to start QEMU stderr reader: stderr spawn denied"));
        assert!(error.contains("QEMU child terminated"));
        assert!(error.contains("stdout preserved"));
    }

    #[test]
    fn failed_reader_startup_cleanup_does_not_join_live_pipe_reader() {
        let mut child = FakeChild {
            kill_error: Some(io::Error::other("access denied")),
            try_wait_result: Some(Ok(None)),
            wait_result: None,
            wait_signal: None,
            calls: Vec::new(),
        };
        let (reader_gate, reader_waiting) = mpsc::channel::<()>();
        let mut reader_waiting = Some(reader_waiting);
        let mut spawn_calls = 0;
        let error = start_readers_with(
            &mut child,
            Cursor::new(Vec::<u8>::new()),
            Cursor::new(Vec::<u8>::new()),
            |_, read| {
                spawn_calls += 1;
                if spawn_calls == 1 {
                    let reader_waiting = reader_waiting
                        .take()
                        .expect("test starts the stdout reader once");
                    Ok(thread::spawn(move || {
                        reader_waiting.recv().map_err(io::Error::other)?;
                        read()
                    }))
                } else {
                    Err(io::Error::other("stderr spawn denied"))
                }
            },
        )
        .unwrap_err();

        assert_eq!(child.calls, ["kill", "try_wait"]);
        assert!(error.contains("kill failed: access denied"));
        assert!(error.contains("reader thread was not joined because QEMU may still be running"));
        drop(reader_gate);
    }

    fn success_status() -> ExitStatus {
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("cmd");
            command.args(["/C", "exit", "0"]);
            command
        };
        #[cfg(not(windows))]
        let mut command = Command::new("true");
        command
            .status()
            .expect("test harness should provide a successful status")
    }

    #[test]
    fn failed_kill_of_running_child_never_calls_blocking_wait() {
        let mut child = FakeChild {
            kill_error: Some(io::Error::other("access denied")),
            try_wait_result: Some(Ok(None)),
            wait_result: None,
            wait_signal: None,
            calls: Vec::new(),
        };

        let error = terminate_child_with(&mut child).unwrap_err();

        assert!(error.contains("kill failed: access denied"));
        assert_eq!(child.calls, ["kill", "try_wait"]);
    }

    #[test]
    fn reader_error_still_collects_other_stream_diagnostic() {
        let stdout_reader = thread::spawn(|| -> io::Result<Vec<u8>> {
            Err(io::Error::other("stdout read failure"))
        });
        let stderr_reader = thread::spawn(|| Ok(b"stderr preserved".to_vec()));

        let error = join_readers(stdout_reader, stderr_reader)
            .into_output()
            .unwrap_err();

        assert!(error.contains("failed to read QEMU stdout: stdout read failure"));
        assert!(error.contains("stderr preserved"));
    }

    #[test]
    fn reader_panic_still_collects_other_stream_diagnostic() {
        let stdout_reader = thread::spawn(|| Ok(b"stdout preserved".to_vec()));
        let stderr_reader = thread::spawn(|| -> io::Result<Vec<u8>> { panic!("stderr panic") });

        let error = join_readers(stdout_reader, stderr_reader)
            .into_output()
            .unwrap_err();

        assert!(error.contains("stdout preserved"));
        assert!(error.contains("stderr reader thread panicked"));
    }

    #[test]
    fn arguments_are_fixed_single_core_and_headless() {
        let image = Path::new("C:/prima/prima-os-bios.img");
        let actual: Vec<String> = qemu_args(image)
            .into_iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            actual,
            vec![
                "-machine",
                "pc-i440fx-8.2",
                "-accel",
                "tcg,thread=single",
                "-cpu",
                "qemu64",
                "-smp",
                "1",
                "-m",
                "128M",
                "-display",
                "none",
                "-monitor",
                "none",
                "-serial",
                "stdio",
                "-no-reboot",
                "-nic",
                "none",
                "-device",
                "isa-debug-exit,iobase=0xf4,iosize=0x04",
                "-drive",
                "format=raw,file=C:/prima/prima-os-bios.img",
                "-boot",
                "order=c,strict=on",
            ]
        );
        assert_eq!(TEST_TIMEOUT, Duration::from_secs(30));
    }

    #[test]
    fn accepts_success_exit_code() {
        assert_eq!(
            validate_exit_code(Some(SUCCESS_EXIT_CODE), SUCCESS_EXIT_CODE),
            Ok(())
        );
    }

    #[test]
    fn rejects_panic_exit_code_when_success_is_expected() {
        let error = validate_exit_code(Some(PANIC_EXIT_CODE), SUCCESS_EXIT_CODE).unwrap_err();
        assert!(error.contains("expected 33"));
        assert!(error.contains("got 35"));
    }

    #[test]
    fn rejects_missing_process_exit_code() {
        let error = validate_exit_code(None, SUCCESS_EXIT_CODE).unwrap_err();
        assert!(error.contains("no numeric exit code"));
    }
}

#[cfg(feature = "smp-diagnostics")]
pub(crate) mod diagnostics;
