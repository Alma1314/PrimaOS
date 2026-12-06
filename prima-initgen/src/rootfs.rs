//! Host construction of the only boot filesystem: a Prima-profile RedoxFS v8
//! volume. LZ4 is a build-input representation, not another filesystem format.
use prima_redoxfs::{
    RedoxBackend,
    memory::{MemoryDisk, VOLUME_BYTES},
};
use prima_runtime::vfs::{self, InstanceEpoch, VfsError};

pub fn image(linux_fixture: bool) -> Result<Vec<u8>, VfsError> {
    image_with_size(linux_fixture, VOLUME_BYTES)
}

pub fn image_with_size(linux_fixture: bool, capacity: usize) -> Result<Vec<u8>, VfsError> {
    let mut bytes = vec![0; capacity];
    {
        let mut backend = RedoxBackend::create(MemoryDisk(bytes.as_mut_slice()), InstanceEpoch(1))?;
        vfs::populate_root(&mut backend)?;
        if linux_fixture {
            vfs::chmod(&mut backend, vfs::ROOT, b"/", 0o755)?;
            vfs::mkdir(&mut backend, vfs::ROOT, b"/fixturedir")?;
            for (path, content) in [
                (b"/fixture.txt".as_slice(), b"hello from prima\n".as_slice()),
                (b"/fixturedir/alpha".as_slice(), b"a\n".as_slice()),
                (b"/fixturedir/beta".as_slice(), b"b\n".as_slice()),
            ] {
                let opened = vfs::open(
                    &mut backend,
                    vfs::ROOT,
                    path,
                    vfs::OpenFlags {
                        create: true,
                        access: vfs::AccessMode::ReadWrite,
                        ..Default::default()
                    },
                )?;
                let mut node = opened.node;
                vfs::write(&mut backend, opened.id, &mut node, 0, content)?;
            }
            vfs::chmod(&mut backend, vfs::ROOT, b"/", 0o555)?;
        }
    }
    Ok(bytes)
}

pub fn compressed(linux_fixture: bool) -> Result<Vec<u8>, VfsError> {
    image(linux_fixture).map(|bytes| lz4_flex::block::compress(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boot_seeds_expand_to_mountable_redoxfs_and_reject_damage() {
        for linux in [false, true] {
            let seed = compressed(linux).unwrap();
            assert!(seed.len() < 128 * 1024);
            let mut bytes = vec![0xa5; VOLUME_BYTES];
            prima_redoxfs::memory::load_seed(&seed, &mut bytes).unwrap();
            let disk = prima_redoxfs::memory::CompactDisk::from_bytes(&bytes).unwrap();
            assert!(disk.resident_bytes() < 64 * 1024);
            let mut backend = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
            let path = if linux {
                b"/fixture.txt".as_slice()
            } else {
                b"/README".as_slice()
            };
            let opened = vfs::open(&mut backend, vfs::ROOT, path, Default::default()).unwrap();
            let mut out = [0; 32];
            let n = vfs::read(&mut backend, &opened.node, 0, &mut out).unwrap();
            assert_eq!(
                &out[..n],
                if linux {
                    b"hello from prima\n".as_slice()
                } else {
                    b"prima rootfs\n".as_slice()
                }
            );
            let mut wrong_size = [0; 4096];
            assert!(prima_redoxfs::memory::load_seed(&seed, &mut wrong_size).is_err());
            let mut bytes = vec![0; VOLUME_BYTES];
            assert!(prima_redoxfs::memory::load_seed(&seed[..seed.len() / 2], &mut bytes).is_err());
        }
    }
}

/// Explicit disposable raw-disk fixture; mode is read by the disk-test Store.
pub fn disk_test_image(mode: u8) -> Result<Vec<u8>, VfsError> {
    let mut bytes = image_with_size(false, 16 * 1024 * 1024)?;
    let mut fs = RedoxBackend::open(MemoryDisk(bytes.as_mut_slice()), InstanceEpoch(2))?;
    let file = fs.create_file(fs.root(), b"fsr3-mode", 0o600)?;
    use prima_runtime::vfs::FileBackend;
    fs.write(file, 0, &[mode])?;
    drop(fs);
    Ok(bytes)
}
