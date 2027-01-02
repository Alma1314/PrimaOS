pub mod aarch64;
pub mod artifact_lock;
pub mod elf;
pub mod lint;

/// An explicitly requested short regression still exercises every case.
/// Invalid values never silently reduce acceptance coverage.
pub fn regression_rounds() -> Result<u32, String> {
    match std::env::var("PRIMA_TEST_ROUNDS") {
        Err(std::env::VarError::NotPresent) => Ok(2),
        Ok(value) if value == "2" => Ok(2),
        Ok(value) if value == "1" => Ok(1),
        _ => Err("PRIMA_TEST_ROUNDS must be 1 or 2".to_owned()),
    }
}

/// Snapshot selected file inputs under the xtask artifact lock, before QEMU
/// can modify a disk. Ordinary invocations do not require Python.
pub fn spawn_qemu(command: &mut std::process::Command) -> Result<std::process::Child, String> {
    let receipt = if std::env::var_os("PRIMA_CI_BOOT_RECEIPT").is_some() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("xtask workspace");
        let mut recorder = std::process::Command::new("python3");
        if let Some(dir) = command.get_current_dir() {
            recorder.current_dir(dir);
        }
        let output = recorder
            .arg("-B")
            .arg(root.join("scripts/record_boot.py"))
            .args(command.get_args())
            .stderr(std::process::Stdio::inherit())
            .output()
            .map_err(|err| format!("record QEMU inputs: {err}"))?;
        if !output.status.success() {
            return Err(format!("record QEMU inputs: {}", output.status));
        }
        Some(String::from_utf8(output.stdout).map_err(|err| err.to_string())?)
    } else {
        None
    };
    let child = command.spawn().map_err(|error| {
        format!(
            "failed to start {}: {error}",
            command.get_program().to_string_lossy()
        )
    })?;
    if let Some(inputs) = receipt {
        println!("\nPRIMA_BOOT_INPUTS {} {}", child.id(), inputs.trim_end());
    }
    Ok(child)
}
