#![cfg(feature = "host")]
use prima_redoxfs::{RedoxBackend, test_support::fixture};
use prima_runtime::vfs::{
    self, BackendFiles, BackendObjectId, FileBackend, InstanceEpoch, NodeBackend, OpenFiles,
    VfsError,
};

#[test]
fn owner_and_neutral_ofds_have_the_same_truncate_data_and_independent_cursors() {
    let mut backend = fixture();
    let mut owners = OpenFiles::<2>::new();
    let flags = vfs::OpenFlags {
        create: true,
        access: vfs::AccessMode::ReadWrite,
        ..Default::default()
    };
    let (fd, info) = owners
        .open(&mut backend, vfs::ROOT, b"/tmp/f", flags)
        .unwrap();
    owners.write(&mut backend, fd, b"abcdef").unwrap();
    owners.resize(&mut backend, fd, 3).unwrap();
    owners.resize(&mut backend, fd, 6).unwrap();
    let mut expected = [0; 8];
    assert_eq!(owners.read_at(&mut backend, fd, 0, &mut expected), Ok(6));
    owners.close_all(&mut backend).unwrap();
    let mut files = BackendFiles::<_, 2>::new(backend);
    let (first, _) = files
        .open(BackendObjectId::new(u64::from(info.id) + 1))
        .unwrap();
    let (second, _) = files
        .open(BackendObjectId::new(u64::from(info.id) + 1))
        .unwrap();
    let mut out = [0; 8];
    assert_eq!(files.read(first, &mut out), Ok(6));
    assert_eq!(out, expected);
    assert_eq!(files.read(first, &mut out), Ok(0));
    assert_eq!(files.offset(first), Ok(6));
    assert_eq!(files.offset(second), Ok(0));
    assert_eq!(files.read(second, &mut out[..2]), Ok(2));
    assert_eq!(files.offset(second), Ok(2));
}

#[test]
fn neutral_open_reference_budget_rejects_before_increment_and_recovers_on_close() {
    let mut backend = fixture();
    let file = backend.create_file(backend.root(), b"refs", 0o600).unwrap();
    let mut files = BackendFiles::<_, 256>::new(backend);
    let mut ids = Vec::new();
    for _ in 0..u8::MAX {
        ids.push(files.open(file.object).unwrap().0);
    }
    let before = files.backend().disk().memory.0.clone();
    assert_eq!(files.open(file.object), Err(VfsError::TooManyOpen));
    assert_eq!(files.backend().disk().memory.0, before);
    for id in ids {
        files.close(id).unwrap();
    }
    assert!(files.open(file.object).is_ok());
}

#[test]
fn oversized_growth_is_rejected_before_transaction_and_does_not_poison_instance() {
    let mut backend = fixture();
    let file = backend
        .create_file(backend.root(), b"budget", 0o600)
        .unwrap();
    backend.write(file, 0, b"kept").unwrap();
    let before = backend.disk().memory.0.clone();
    for size in [prima_redoxfs::memory::VOLUME_BYTES as u64 + 1, u64::MAX] {
        assert_eq!(backend.truncate(file, size), Err(VfsError::NoSpace));
    }
    assert_eq!(
        backend.write(file, prima_redoxfs::memory::VOLUME_BYTES as u64, b"x"),
        Err(VfsError::NoSpace)
    );
    assert_eq!(backend.disk().memory.0, before);
    assert!(!backend.failed());
    assert_eq!(backend.write(file, u64::MAX, b""), Ok(0));
    let mut out = [0; 4];
    assert_eq!(backend.read(file, 0, &mut out), Ok(4));
    assert_eq!(&out, b"kept");
}

#[test]
fn neutral_non_file_errors_and_stale_truncate_do_not_modify_volume() {
    let mut backend = fixture();
    let root = backend.root();
    assert_eq!(backend.read(root, 0, &mut [0]), Err(VfsError::BadHandle));
    assert_eq!(backend.write(root, 0, b"x"), Err(VfsError::BadHandle));
    assert_eq!(backend.truncate(root, 0), Err(VfsError::Invalid));
    vfs::symlink(&mut backend, vfs::ROOT, b"/tmp/target", b"/tmp/link").unwrap();
    let link = vfs::resolve_link(&mut backend, vfs::ROOT, b"/tmp/link").unwrap();
    let id = backend.object_id(link);
    let object = backend.identity(id).unwrap();
    assert_eq!(backend.read(object, 0, &mut [0]), Err(VfsError::Invalid));
    assert_eq!(backend.write(object, 0, b"x"), Err(VfsError::NotDir));
    let mut backend = RedoxBackend::open(backend.into_disk(), InstanceEpoch(1)).unwrap();
    let before = backend.disk().memory.0.clone();
    assert_eq!(backend.truncate(object, 0), Err(VfsError::Stale));
    assert!(backend.disk().memory.0 == before);
}

#[test]
fn reopen_reaps_lost_orphans_and_resets_linked_memory_references() {
    let mut backend = fixture();
    let linked = backend
        .create_file(backend.root(), b"linked", 0o600)
        .unwrap();
    let orphan = backend
        .create_file(backend.root(), b"orphan", 0o600)
        .unwrap();
    FileBackend::open(&mut backend, linked.object).unwrap();
    FileBackend::open(&mut backend, orphan.object).unwrap();
    backend.write(orphan, 0, b"old").unwrap();
    backend.unlink_file(backend.root(), b"orphan").unwrap();
    let mut backend = RedoxBackend::open(backend.into_disk(), InstanceEpoch(1)).unwrap();
    assert_eq!(backend.identity(orphan.object), Err(VfsError::NoEnt));
    let path = u32::try_from(linked.object.raw()).unwrap() - 1;
    assert_eq!(
        NodeBackend::read_node(&mut backend, path)
            .unwrap()
            .open_references(),
        0
    );
}
