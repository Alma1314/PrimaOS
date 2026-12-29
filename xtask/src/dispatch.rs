//! Select the platform before Cargo resolves optional x86 image artifacts.
use std::{env, path::Path, process::Command};
use xtask::{aarch64, artifact_lock, lint};

fn cargo(args: &[&str]) -> Result<(), String> {
    let status = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {args:?}: {status}"))
    }
}

fn arm(command: &str) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let _guard = artifact_lock::acquire(root, if command == "lint" { "build" } else { command })?;
    match command {
        "test" | "test-aarch64" => aarch64::test(),
        "build" => aarch64::build().map(drop),
        "run" => aarch64::run(),
        "lint" => {
            lint::arm_audit(true)?;
            aarch64::lint()
        }
        "tcb" => lint::arm_audit(false),
        _ => Err(format!("unsupported AArch64 command {command}")),
    }
}

fn dispatch(args: &[String]) -> Result<(), String> {
    let Some((command, rest)) = args.split_first() else {
        return Err("expected an xtask command".into());
    };
    let mut forwarded = vec![
        "run", "--locked", "-p", "xtask", "--bin", "xtask", "--", command,
    ];
    if command == "test-r1-p6" {
        forwarded.splice(6..6, ["--features", "r1-p6-probe"]);
    }
    if command == "test-time-net" {
        forwarded.splice(6..6, ["--features", "network-time"]);
    }
    if command == "test-time" {
        forwarded.splice(6..6, ["--features", "rtc-utc"]);
    }
    let mut both = false;
    match rest {
        [] if command == "test-aarch64" => return arm(command),
        [flag, arch]
            if flag == "--arch"
                && matches!(command.as_str(), "build" | "run" | "test" | "lint" | "tcb") =>
        {
            match arch.as_str() {
                "aarch64" => return arm(command),
                "x86_64" => (),
                _ => return Err(format!("unknown architecture {arch}")),
            }
        }
        [flag] if flag == "--all-arch" && matches!(command.as_str(), "test" | "lint" | "tcb") => {
            both = true;
            if command == "test" {
                cargo(&["test", "--locked", "--workspace"])?;
                cargo(&[
                    "test",
                    "--locked",
                    "--workspace",
                    "--manifest-path",
                    "arch/x86_64/Cargo.toml",
                ])?;
            }
        }
        _ if rest
            .iter()
            .any(|s| s.starts_with("--arch") || s == "--all-arch") =>
        {
            return Err("invalid architecture options".into());
        }
        _ => forwarded.extend(rest.iter().map(String::as_str)),
    }
    cargo(&forwarded)?;
    if both {
        arm(command)?;
    }
    Ok(())
}

fn main() -> Result<(), String> {
    dispatch(&env::args().skip(1).collect::<Vec<_>>())
}

#[test]
fn rejects_unknown_or_conflicting_platforms() {
    for args in [
        "test --arch unknown",
        "test --all-arch --arch aarch64",
        "run --all-arch",
    ] {
        assert!(
            dispatch(
                &args
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            )
            .is_err()
        );
    }
}
