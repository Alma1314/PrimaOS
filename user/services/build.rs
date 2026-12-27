fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let image = prima_initgen::rootfs::compressed(false).expect("RedoxFS boot rootfs");
    let path = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(path.join("rootfs.lz4"), image).unwrap();
    if cfg!(feature = "driver-death-dyn")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none")
    {
        build_dynamic_probe(&path);
    }
}

// Reuse the exact native recovery executable, DSO and bounded loader from 7-E.
// Only the dedicated BETA test binary links these objects.
fn build_dynamic_probe(out: &std::path::Path) {
    let dir = std::path::Path::new("../../libos/linux/dyn");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rerun-if-changed=src/r4_dyn.c");
    println!("cargo:rerun-if-changed=../../libos/linux/c/prima_abi.h");
    assert!(
        std::process::Command::new("python3")
            .arg(dir.join("build.py"))
            .arg("--fixtures-only")
            .arg("--out")
            .arg(out)
            .status()
            .unwrap()
            .success()
    );
    for source in [
        dir.join("dyn_core.c"),
        dir.join("stage5_dyn.c"),
        "src/r4_dyn.c".into(),
    ] {
        let object = out.join(source.file_name().unwrap()).with_extension("o");
        assert!(
            std::process::Command::new("clang")
                .args([
                    "--target=x86_64-unknown-none",
                    "-ffreestanding",
                    "-fPIC",
                    "-mno-red-zone",
                    "-fno-stack-protector",
                    "-mgeneral-regs-only",
                    "-O2",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-DPRIMA_MANAGER_RECOVERY_PROBE",
                    "-I../../libos/linux/c",
                    "-I../../libos/linux/dyn",
                    "-I"
                ])
                .arg(out)
                .arg("-c")
                .arg(&source)
                .arg("-o")
                .arg(&object)
                .status()
                .unwrap()
                .success(),
            "failed to build {}",
            source.display()
        );
        println!("cargo:rustc-link-arg-bin=prima-beta={}", object.display());
    }
}
