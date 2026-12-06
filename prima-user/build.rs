fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let image = prima_initgen::rootfs::compressed(false).expect("RedoxFS boot rootfs");
    let path = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(path.join("rootfs.lz4"), image).unwrap();
}
