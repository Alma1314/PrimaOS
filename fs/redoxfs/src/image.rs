//! Explicit host mkfs and read-only header inspection; never formats an existing path.
use redoxfs::{BLOCK_SIZE, DiskFile, HEADER_RING, VERSION};
use std::{
    env,
    error::Error,
    fs::{File, OpenOptions},
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn inspect(path: &Path) -> Result<()> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    let size = metadata.len();
    if !metadata.is_file()
        || size < (HEADER_RING + 4) * BLOCK_SIZE
        || !size.is_multiple_of(BLOCK_SIZE)
    {
        return Err("expected a regular, block-aligned raw RedoxFS image".into());
    }
    let header = prima_redoxfs::inspect_headers(&mut DiskFile::from(file))
        .map_err(|error| format!("invalid or unsupported RedoxFS header ring: {error:?}"))?;
    println!(
        "RedoxFS version={VERSION} block_size={BLOCK_SIZE} size_bytes={} generation={} profile={} uuid={:02x?}",
        header.size(),
        header.generation(),
        if &header.padding[..prima_redoxfs::PROFILE_MAGIC.len()] == prima_redoxfs::PROFILE_MAGIC {
            "prima-v1"
        } else {
            "unsupported"
        },
        header.uuid()
    );
    Ok(())
}

fn create(path: &Path, size: u64, rootfs: bool) -> Result<()> {
    if size < (HEADER_RING + 4) * BLOCK_SIZE || !size.is_multiple_of(BLOCK_SIZE) {
        return Err("size must be bytes, a multiple of 4096 and at least 1064960".into());
    }
    // Exclusive creation also rejects existing devices and symlinks. On failure,
    // retain the partial image for diagnosis; never retry or overwrite it.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)?;
    file.set_len(size)?;
    let sync = file.try_clone()?;
    let mut fs = prima_redoxfs::RedoxBackend::create(
        DiskFile::from(file),
        prima_runtime::vfs::InstanceEpoch(1),
    )
    .map_err(|error| format!("format: {error:?}"))?;
    if rootfs {
        prima_runtime::vfs::populate_root(&mut fs).map_err(|error| format!("rootfs: {error:?}"))?;
    }
    drop(fs);
    sync.sync_all()?;
    inspect(path)
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [command, path] if command == "check" => inspect(Path::new(path)),
        [command, path, size] if command == "create" || command == "create-rootfs" => create(Path::new(path), size.to_str().ok_or("invalid size")?.parse()?, command == "create-rootfs"),
        _ => Err("usage: prima-redoxfs-image create|create-rootfs NEW_PATH SIZE_BYTES | check PATH (headers only, not fsck)".into()),
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("prima-redoxfs-image: {error}");
        std::process::exit(1);
    }
}
