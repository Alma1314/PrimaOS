use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=PRIMA_AARCH64_PROBE");
    let probe = env::var("PRIMA_AARCH64_PROBE").expect(
        "PRIMA_AARCH64_PROBE must point at the built EL0 probe ELF (use cargo xtask test-aarch64)",
    );
    println!("cargo:rerun-if-changed={probe}");
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("probe.bin");
    fs::copy(&probe, &out).unwrap_or_else(|error| {
        panic!(
            "failed to stage AArch64 probe {probe} -> {}: {error}",
            out.display()
        )
    });
}
