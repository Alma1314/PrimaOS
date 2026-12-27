//! 7-H AArch64 单核机制验证验收入口：构建 EL0 探针与 EL1 内核镜像，在 QEMU
//! `virt`（GICv2、1 vCPU）上运行两轮，并与宿主 `prima_cosir::a64_compat` 参考观察逐行
//! 差分。原始串口输出只保存在 ignored 的 `target/prima-os/`。

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const TARGET: &str = "aarch64-unknown-none-softfloat";
const PROBE_PACKAGE: &str = "prima-aarch64-probe";
const ENTRY_PACKAGE: &str = "prima-aarch64-entry";
const PROBE_BIN: &str = "prima-aarch64-probe";
const KERNEL_BIN: &str = "prima-aarch64-kernel";
const TIMEOUT: Duration = Duration::from_secs(30);
const DONE_OK: &str = "A64DONE|fail=0";

fn workspace_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "xtask manifest has no parent".to_owned())
}

fn locate_qemu() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("PRIMA_QEMU_AARCH64") {
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(format!(
                "PRIMA_QEMU_AARCH64={} is not a file",
                path.display()
            ));
        }
        return Ok(path);
    }
    let candidate = PathBuf::from("qemu-system-aarch64");
    match Command::new(&candidate).arg("--version").output() {
        Ok(output) if output.status.success() => Ok(candidate),
        _ => Err(
            "qemu-system-aarch64 not found in PATH; install qemu-system-arm or set PRIMA_QEMU_AARCH64"
                .to_owned(),
        ),
    }
}

fn cargo_binary() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

fn run_cargo(
    root: &Path,
    target_dir: &Path,
    manifest: &Path,
    package: &str,
    probe: Option<&Path>,
) -> Result<(), String> {
    let mut command = Command::new(cargo_binary());
    command
        .current_dir(root)
        .env("CARGO_TARGET_DIR", target_dir)
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "--manifest-path",
        ])
        .arg(manifest)
        .args(["--target", TARGET, "-p", package]);
    if let Some(probe) = probe {
        command.env("PRIMA_AARCH64_PROBE", probe);
    }
    let output = command
        .output()
        .map_err(|error| format!("failed to run cargo build for {package}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo build {package} failed ({}):\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

fn extract_a64_lines(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| line.starts_with("A64|") || line.starts_with("A64DONE"))
        .map(str::to_owned)
        .collect()
}

fn split_observations(lines: &[String]) -> (Vec<String>, Vec<String>) {
    let mut observed = Vec::new();
    let mut done = Vec::new();
    for line in lines {
        if line.starts_with("A64|") {
            observed.push(line.clone());
        } else if line.starts_with("A64DONE") {
            done.push(line.clone());
        }
    }
    (observed, done)
}

fn compare_observation(round: u32, observed: &[String], expected: &[String]) -> Result<(), String> {
    let mut index = 0usize;
    while index < observed.len() && index < expected.len() {
        if observed[index] != expected[index] {
            return Err(format!(
                "AArch64 run {round} observation diverged at line {}: expected `{}`, got `{}`",
                index + 1,
                expected[index],
                observed[index]
            ));
        }
        index += 1;
    }
    if observed.len() != expected.len() {
        let missing: Vec<&str> = expected[observed.len().min(expected.len())..]
            .iter()
            .take(3)
            .map(String::as_str)
            .collect();
        let extra: Vec<&str> = observed[expected.len().min(observed.len())..]
            .iter()
            .take(3)
            .map(String::as_str)
            .collect();
        return Err(format!(
            "AArch64 run {round} observation length {} != reference {} (missing next {:?}, extra next {:?})",
            observed.len(),
            expected.len(),
            missing,
            extra
        ));
    }
    Ok(())
}

fn run_qemu_once(
    qemu: &Path,
    root: &Path,
    kernel: &Path,
    round: u32,
) -> Result<Vec<String>, String> {
    let mut child = Command::new(qemu)
        .current_dir(root)
        .args([
            "-machine",
            "virt,gic-version=2",
            "-cpu",
            "cortex-a53",
            "-smp",
            "1",
            "-m",
            "256M",
            "-display",
            "none",
            // The witness uses UART only. Avoid the default NIC and its PXE ROM.
            "-nic",
            "none",
            "-serial",
            "stdio",
            "-monitor",
            "none",
            "-no-reboot",
            "-semihosting-config",
            "enable=on,target=native",
            "-kernel",
        ])
        .arg(kernel)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to start {}: {error}", qemu.display()))?;

    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "AArch64 QEMU run {round} timed out after {}s",
                    TIMEOUT.as_secs()
                ));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "failed waiting for AArch64 QEMU run {round}: {error}"
                ));
            }
        }
    };

    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut stream) = child.stdout.take() {
        let _ = stream.read_to_string(&mut stdout);
    }
    if let Some(mut stream) = child.stderr.take() {
        let _ = stream.read_to_string(&mut stderr);
    }
    let log_path = root.join(format!("target/prima-os/aarch64-run{round}.log"));
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(
        &log_path,
        format!("status={status}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}\n"),
    );
    // QEMU 8.2.2 的本机半主机 `SYS_EXIT(ADP_Stopped_ApplicationExit)` 实测退出码为 1；
    // 验收判决依赖完整规范观察流与 `A64DONE|fail=0`，不接受超时或信号终止。
    if status.code().is_none() {
        return Err(format!(
            "AArch64 QEMU run {round} terminated by signal ({status}); see {}",
            log_path.display()
        ));
    }
    Ok(extract_a64_lines(&stdout))
}

pub fn build() -> Result<PathBuf, String> {
    let root = workspace_root()?;

    let target_dir = root.join("target/prima-os/aarch64-target");
    let arch_manifest = root.join("arch/aarch64/Cargo.toml");
    let release_dir = target_dir.join(TARGET).join("release");
    let probe = release_dir.join(PROBE_BIN);
    let kernel = release_dir.join(KERNEL_BIN);

    run_cargo(&root, &target_dir, &arch_manifest, PROBE_PACKAGE, None)?;
    crate::elf::validate(&probe, crate::elf::Machine::Aarch64)?;
    run_cargo(
        &root,
        &target_dir,
        &arch_manifest,
        ENTRY_PACKAGE,
        Some(&probe),
    )?;
    crate::elf::validate(&kernel, crate::elf::Machine::Aarch64)?;
    println!("AArch64 image {}", kernel.display());
    Ok(kernel)
}

pub fn lint() -> Result<(), String> {
    let kernel = build()?;
    let probe = kernel.with_file_name(PROBE_BIN);
    let status = Command::new(cargo_binary())
        .current_dir(workspace_root()?.join("arch/aarch64"))
        .env("PRIMA_AARCH64_PROBE", probe)
        .args([
            "clippy",
            "--locked",
            "--release",
            "--workspace",
            "--target",
            TARGET,
            "--",
            "-D",
            "warnings",
        ])
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("AArch64 Clippy failed: {status}"));
    }
    Ok(())
}

pub fn run() -> Result<(), String> {
    let lines = run_qemu_once(&locate_qemu()?, &workspace_root()?, &build()?, 0)?;
    for line in &lines {
        println!("{line}");
    }
    if split_observations(&lines).1 != [DONE_OK] {
        return Err("AArch64 run did not complete".into());
    }
    Ok(())
}

pub fn test() -> Result<(), String> {
    let root = workspace_root()?;
    let qemu = locate_qemu()?;
    let kernel = build()?;
    let mut expected = prima_cosir::a64_compat::reference_trace();
    // Physical time is a platform witness only, outside abstract COSIR time.
    expected.insert(3, "A64|mono_ns|status=0".to_owned());
    let mut previous: Option<Vec<String>> = None;
    let rounds = crate::regression_rounds()?;
    for round in 1..=rounds {
        let lines = run_qemu_once(&qemu, &root, &kernel, round)?;
        let (observed, done) = split_observations(&lines);
        if done.len() != 1 || done[0] != DONE_OK {
            return Err(format!(
                "AArch64 run {round} expected single `{DONE_OK}`, got {done:?}"
            ));
        }
        compare_observation(round, &observed, &expected)?;
        if let Some(reference) = &previous
            && reference != &observed
        {
            return Err(format!(
                "AArch64 run {round} differs from run 1 across rounds"
            ));
        }
        previous = Some(observed);
        println!("PASS aarch64 qemu round={round} cases={}", expected.len());
    }
    println!("PASS 7H AARCH64 cases={} runs={rounds}", expected.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_only_a64_observation_and_done_lines() {
        let log = "boot noise\nA64|boot|status=0\r\nA64DONE|fail=0\nother\n";
        assert_eq!(
            extract_a64_lines(log),
            vec!["A64|boot|status=0", "A64DONE|fail=0"]
        );
    }

    #[test]
    fn comparison_reports_first_divergence_and_length() {
        let expected = vec!["A64|a|status=0".to_owned(), "A64|b|status=0".to_owned()];
        let observed = vec!["A64|a|status=0".to_owned(), "A64|b|status=-2".to_owned()];
        let error = compare_observation(1, &observed, &expected).unwrap_err();
        assert!(error.contains("line 2"), "{error}");
        let short = vec!["A64|a|status=0".to_owned()];
        let error = compare_observation(2, &short, &expected).unwrap_err();
        assert!(error.contains("length 1 != reference 2"), "{error}");
    }
}
