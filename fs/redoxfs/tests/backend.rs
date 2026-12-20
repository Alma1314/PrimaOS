use prima_redoxfs::{BLOCK_SIZE, Disk, RedoxBackend};
use prima_runtime::vfs::{
    BackendFiles, BackendObjectId, FileBackend, HandleId, InstanceEpoch, VfsError,
};
use std::{cell::RefCell, rc::Rc};
use syscall::error::{EIO, Error, Result};

#[derive(Clone)]
struct Memory(Rc<RefCell<(Vec<u8>, Option<i32>)>>);
impl Memory {
    fn new() -> Self {
        Self(Rc::new(RefCell::new((vec![0; 16 * 1024 * 1024], None))))
    }
    fn range(block: u64, len: usize) -> Result<std::ops::Range<usize>> {
        let start = block
            .checked_mul(BLOCK_SIZE)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(Error::new(EIO))?;
        Ok(start..start.checked_add(len).ok_or(Error::new(EIO))?)
    }
}
impl Disk for Memory {
    // Safety: only checked slice access; no raw pointers or DMA.
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        let memory = self.0.borrow();
        out.copy_from_slice(
            memory
                .0
                .get(Self::range(block, out.len())?)
                .ok_or(Error::new(EIO))?,
        );
        Ok(out.len())
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        let mut memory = self.0.borrow_mut();
        if let Some(errno) = memory.1 {
            return Err(Error::new(errno));
        }
        memory
            .0
            .get_mut(Self::range(block, data.len())?)
            .ok_or(Error::new(EIO))?
            .copy_from_slice(data);
        Ok(data.len())
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn size(&mut self) -> Result<u64> {
        Ok(self.0.borrow().0.len() as u64)
    }
}

#[test]
fn ofd_unlink_and_reopen_use_real_redoxfs() {
    let disk = Memory::new();
    let mut backend = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let root = backend.root();
    let file = backend.create_file(root, b"held", 0o600).unwrap();
    let mut ofds = BackendFiles::<_, 2>::new(backend);
    let (handle, _) = ofds.open(file.object).unwrap();
    assert_eq!(ofds.write(handle, b"redox").unwrap(), 5);
    ofds.backend_mut().unlink_file(root, b"held").unwrap();
    assert_eq!(ofds.backend_mut().lookup(root, b"held"), Ok(None));
    ofds.seek(handle, 0).unwrap();
    let mut bytes = [0; 5];
    assert_eq!(ofds.read(handle, &mut bytes), Ok(5));
    assert_eq!(&bytes, b"redox");
    ofds.close(handle).unwrap();
    assert_eq!(
        ofds.backend_mut().identity(file.object),
        Err(VfsError::NoEnt)
    );
    drop(ofds);
    let mut reopened = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
    assert_eq!(reopened.lookup(reopened.root(), b"held"), Ok(None));
    assert_eq!(reopened.read(file, 0, &mut bytes), Err(VfsError::Stale));
    assert_eq!(reopened.close(file), Err(VfsError::Stale));
}

#[test]
fn rename_sparse_truncate_and_empty_write_survive_reopen() {
    let disk = Memory::new();
    let mut backend = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let root = backend.root();
    let file = backend.create_file(root, b"old", 0o600).unwrap();
    assert_eq!(backend.write(file, 8, b"x"), Ok(1));
    assert_eq!(backend.write(file, 1000, b""), Ok(0));
    assert_eq!(backend.size(file), Ok(9));
    backend.truncate(file, 12).unwrap();
    backend.rename(root, b"old", root, b"new").unwrap();
    drop(backend);
    let mut backend = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
    let file = backend.lookup(backend.root(), b"new").unwrap().unwrap();
    let mut actual = [255; 12];
    assert_eq!(backend.read(file, 0, &mut actual), Ok(12));
    assert_eq!(actual, [0, 0, 0, 0, 0, 0, 0, 0, b'x', 0, 0, 0]);
    assert_eq!(backend.lookup(backend.root(), b"old"), Ok(None));
}

#[test]
fn truncated_inline_and_record_bytes_never_reappear_in_holes_or_extensions() {
    let disk = Memory::new();
    let mut backend = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let file = backend.create_file(backend.root(), b"tail", 0o600).unwrap();
    for original in [6, 8192, 131073] {
        backend.truncate(file, 0).unwrap();
        backend.write(file, 0, &vec![0x5a; original]).unwrap();
        backend.truncate(file, 0).unwrap();
        backend.write(file, 5, b"X").unwrap();
        let mut out = [0xff; 6];
        assert_eq!(backend.read(file, 0, &mut out), Ok(6));
        assert_eq!(&out, b"\0\0\0\0\0X");
        backend.truncate(file, 2).unwrap();
        backend.truncate(file, 8192).unwrap();
        let mut out = [0xff; 8192];
        assert_eq!(backend.read(file, 0, &mut out), Ok(out.len()));
        assert!(out.iter().all(|b| *b == 0));
    }
    backend.truncate(file, 0).unwrap();
    backend.truncate(file, 70003).unwrap();
    drop(backend);
    let mut backend = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
    let file = backend.lookup(backend.root(), b"tail").unwrap().unwrap();
    let mut out = vec![0xff; 70003];
    assert_eq!(backend.read(file, 0, &mut out), Ok(out.len()));
    assert!(out.iter().all(|b| *b == 0));
}

#[test]
fn failed_commit_poisoned_instance_cannot_retry_or_advance_ofd() {
    let disk = Memory::new();
    let mut backend = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let file = backend.create_file(backend.root(), b"file", 0o600).unwrap();
    let mut ofds = BackendFiles::<_, 1>::new(backend);
    let (handle, _) = ofds.open(file.object).unwrap();
    disk.0.borrow_mut().1 = Some(EIO);
    assert_eq!(ofds.write(handle, b"lost"), Err(VfsError::Io));
    assert_eq!(ofds.offset(handle), Ok(0));
    assert!(ofds.backend().failed());
    disk.0.borrow_mut().1 = None;
    assert_eq!(ofds.write(handle, b"retry"), Err(VfsError::Io));
    drop(ofds);
    let mut reopened = RedoxBackend::open(disk.clone(), InstanceEpoch(2)).unwrap();
    let file = reopened.lookup(reopened.root(), b"file").unwrap().unwrap();
    assert_eq!(reopened.size(file), Ok(0));
    disk.0.borrow_mut().1 = Some(syscall::error::ENOSPC);
    assert_eq!(reopened.write(file, 0, b"full"), Err(VfsError::NoSpace));
    assert!(reopened.failed());
}

#[test]
fn real_block_allocator_exhaustion_stops_instance_without_ofd_progress() {
    let disk = Memory::new();
    disk.0
        .borrow_mut()
        .0
        .resize(prima_redoxfs::memory::VOLUME_BYTES, 0);
    let mut backend = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let file = backend.create_file(backend.root(), b"full", 0o600).unwrap();
    let mut files = BackendFiles::<_, 1>::new(backend);
    let (handle, _) = files.open(file.object).unwrap();
    // Within the logical volume bound, but too many incompressible records
    // for its free data blocks. This exercises upstream allocation exhaustion,
    // not an injected Disk error or the adapter's offset preflight.
    let mut bytes = vec![0; 768 * 1024];
    let mut random = 0x1234_5678u32;
    for chunk in bytes.as_chunks_mut::<4>().0 {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        chunk.copy_from_slice(&random.to_le_bytes());
    }
    assert_eq!(files.write(handle, &bytes), Err(VfsError::NoSpace));
    assert_eq!(files.offset(handle), Ok(0));
    assert!(files.backend().failed());
    assert_eq!(files.write(handle, b"retry"), Err(VfsError::Io));
    drop(files);
    let mut backend = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
    let file = backend.lookup(backend.root(), b"full").unwrap().unwrap();
    assert_eq!(backend.size(file), Ok(0));
}

#[test]
fn invalid_image_names_and_object_width_are_rejected() {
    let disk = Memory::new();
    assert!(RedoxBackend::open(disk.clone(), InstanceEpoch(1)).is_err());
    assert!(disk.0.borrow().0.iter().all(|byte| *byte == 0));
    let mut backend = RedoxBackend::create(disk, InstanceEpoch(1)).unwrap();
    for raw in [0, u64::from(u32::MAX) + 1, u64::MAX] {
        assert_eq!(
            backend.identity(BackendObjectId::new(raw)),
            Err(VfsError::NoEnt)
        );
    }
    for name in [&b""[..], b".", b"..", b"a/b", b"a\0b"] {
        assert_eq!(
            backend.create_file(backend.root(), name, 0o600),
            Err(VfsError::Invalid)
        );
    }
    assert_eq!(
        backend.write(backend.root(), 0, b"x"),
        Err(VfsError::BadHandle)
    );
    assert_eq!(backend.truncate(backend.root(), 0), Err(VfsError::Invalid));
    assert_eq!(
        backend.read(backend.root(), 0, &mut [0]),
        Err(VfsError::BadHandle)
    );
    let file = backend.create_file(backend.root(), b"leaf", 0o600).unwrap();
    assert_eq!(backend.lookup(file, b"child"), Err(VfsError::NotDir));
    assert_eq!(
        backend.create_file(file, b"child", 0o600),
        Err(VfsError::NotDir)
    );
    let mut ofds = BackendFiles::<_, 0>::new(backend);
    assert_eq!(
        ofds.open(BackendObjectId::new(1)),
        Err(VfsError::TooManyOpen)
    );
    assert_eq!(ofds.offset(HandleId(0)), Err(VfsError::BadHandle));
}

struct ShortRead(Memory);
impl Disk for ShortRead {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        // Safety: the checked memory disk owns the requested image range.
        unsafe {
            self.0.read_at(block, out)?;
        }
        Ok(out.len().saturating_sub(1))
    }
    unsafe fn write_at(&mut self, _: u64, _: &[u8]) -> Result<usize> {
        panic!("short read must never lead to writes")
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn size(&mut self) -> Result<u64> {
        self.0.size()
    }
}

#[test]
fn short_block_reads_are_errors_even_when_header_bytes_look_valid() {
    let disk = Memory::new();
    drop(RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap());
    let before = disk.0.borrow().0.clone();
    assert!(matches!(
        RedoxBackend::open(ShortRead(disk.clone()), InstanceEpoch(2)),
        Err(VfsError::Io)
    ));
    assert_eq!(disk.0.borrow().0, before);
}

#[test]
fn mount_and_checker_share_ring_selection_and_reject_unknown_versions() {
    let disk = Memory::new();
    let mut fs = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let file = fs.create_file(fs.root(), b"committed", 0o600).unwrap();
    fs.write(file, 0, b"kept").unwrap();
    drop(fs);
    // A valid later commit must still be usable when slot zero is torn.
    disk.0.borrow_mut().0[..BLOCK_SIZE as usize].fill(0);
    let mut reopened = RedoxBackend::open(disk.clone(), InstanceEpoch(2)).unwrap();
    let file = reopened
        .lookup(reopened.root(), b"committed")
        .unwrap()
        .unwrap();
    let mut actual = [0; 4];
    assert_eq!(reopened.read(file, 0, &mut actual), Ok(4));
    assert_eq!(&actual, b"kept");
    drop(reopened);
    {
        let mut bytes = disk.0.borrow_mut();
        let slot = (0..redoxfs::HEADER_RING as usize)
            .find(|slot| {
                &bytes.0[slot * BLOCK_SIZE as usize..slot * BLOCK_SIZE as usize + 8]
                    == redoxfs::SIGNATURE
            })
            .unwrap();
        let version = slot * BLOCK_SIZE as usize + 8;
        bytes.0[version..version + 8].copy_from_slice(&(redoxfs::VERSION + 1).to_le_bytes());
    }
    let before = disk.0.borrow().0.clone();
    assert!(matches!(
        RedoxBackend::open(disk.clone(), InstanceEpoch(3)),
        Err(VfsError::Unformatted)
    ));
    assert_eq!(disk.0.borrow().0, before);
}

#[test]
fn byte_names_colons_and_literal_percent_survive_reopen_without_aliases() {
    let names: &[&[u8]] = &[
        b"\xff",
        b"with:colon",
        b"with%colon",
        b"%3A",
        b":",
        "文件".as_bytes(),
        b"\x01\x7f\x80\xff",
        &[b'%'; 16],
        &[0xff; 16],
    ];
    let disk = Memory::new();
    let mut fs = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let mut objects = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let file = fs.create_file(fs.root(), name, 0o600).unwrap();
        assert!(!objects.contains(&file.object));
        objects.push(file.object);
        fs.write(file, 0, &[index as u8]).unwrap();
    }
    drop(fs);
    let mut fs = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
    for (index, name) in names.iter().enumerate() {
        let file = fs.lookup(fs.root(), name).unwrap().unwrap();
        assert_eq!(file.object, objects[index]);
        let node = prima_runtime::vfs::read_node(&mut fs, file.object.raw() as u32 - 1).unwrap();
        assert_eq!(node.name_bytes(), *name);
        let mut actual = [255];
        fs.read(file, 0, &mut actual).unwrap();
        assert_eq!(actual, [index as u8]);
    }
    fs.rename(fs.root(), names[0], fs.root(), b"re:\xff%")
        .unwrap();
    assert_eq!(fs.lookup(fs.root(), names[0]), Ok(None));
    fs.unlink_file(fs.root(), b"re:\xff%").unwrap();
    assert_eq!(fs.lookup(fs.root(), b"re:\xff%"), Ok(None));
}

#[test]
fn unmarked_redox_volume_is_rejected_before_cleanup_or_name_reinterpretation() {
    let disk = Memory::new();
    let mut foreign = redoxfs::FileSystem::create(disk.clone(), None, 0, 0).unwrap();
    foreign
        .tx(|tx| {
            tx.create_node(
                redoxfs::TreePtr::root(),
                "%3A",
                redoxfs::Node::MODE_FILE | 0o600,
                0,
                0,
            )
        })
        .unwrap();
    drop(foreign);
    let before = disk.0.borrow().0.clone();
    assert!(prima_redoxfs::inspect_headers(&mut disk.clone()).is_ok());
    assert!(matches!(
        RedoxBackend::open(disk.clone(), InstanceEpoch(1)),
        Err(VfsError::Unformatted)
    ));
    assert_eq!(disk.0.borrow().0, before);
}

struct FailAfterCommit {
    disk: Memory,
    armed: Rc<std::cell::Cell<bool>>,
    committed: Rc<std::cell::Cell<bool>>,
}
impl Disk for FailAfterCommit {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        // Safety: forwards to the checked, owned memory image.
        unsafe { self.disk.read_at(block, out) }
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        if self.armed.get() && self.committed.get() {
            return Err(Error::new(EIO));
        }
        // Safety: forwards the same bounded image range.
        let count = unsafe { self.disk.write_at(block, data)? };
        if self.armed.get() && block < redoxfs::HEADER_RING {
            self.committed.set(true);
        }
        Ok(count)
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn size(&mut self) -> Result<u64> {
        self.disk.size()
    }
}

#[test]
fn failed_proxy_provisioning_never_persists_a_writable_service_root() {
    let disk = Memory::new();
    let armed = Rc::new(std::cell::Cell::new(false));
    let committed = Rc::new(std::cell::Cell::new(false));
    let mut fs = RedoxBackend::create(
        FailAfterCommit {
            disk: disk.clone(),
            armed: armed.clone(),
            committed: committed.clone(),
        },
        InstanceEpoch(1),
    )
    .unwrap();
    prima_runtime::vfs::populate_root(&mut fs).unwrap();
    armed.set(true);
    assert_eq!(
        prima_user::proxy::prepare_policy(&mut fs, prima_runtime::protocol::SERVICE_ROOT_SHARED),
        Err(VfsError::Io)
    );
    assert!(committed.get());
    drop(fs);
    let mut reopened = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
    assert_eq!(
        prima_runtime::vfs::read_node(&mut reopened, prima_runtime::vfs::ROOT)
            .unwrap()
            .mode,
        0o555
    );
}

struct ShortWrite(Memory, Rc<std::cell::Cell<bool>>);
impl Disk for ShortWrite {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        // Safety: forward to the checked, owned memory image.
        unsafe { self.0.read_at(block, out) }
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        let data = if self.1.get() {
            &data[..data.len() / 2]
        } else {
            data
        };
        // Safety: writing a prefix stays within the original checked range.
        unsafe { self.0.write_at(block, data) }
    }
    // Explicit volatile-memory barrier; no persistent-media claim.
    fn sync(&mut self) -> Result<()> {
        Ok(())
    }

    fn size(&mut self) -> Result<u64> {
        self.0.size()
    }
}

#[test]
fn partial_block_write_is_uncertain_and_permanently_stops_instance() {
    let disk = Memory::new();
    let mut backend = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let file = backend
        .create_file(backend.root(), b"short", 0o600)
        .unwrap();
    drop(backend);
    let short = Rc::new(std::cell::Cell::new(false));
    let mut backend =
        RedoxBackend::open(ShortWrite(disk, short.clone()), InstanceEpoch(2)).unwrap();
    let id = backend.open(file.object).unwrap();
    short.set(true);
    assert_eq!(backend.write(id, 0, b"data"), Err(VfsError::Io));
    assert!(backend.failed());
    short.set(false);
    assert_eq!(backend.write(id, 0, b"retry"), Err(VfsError::Io));
    assert_eq!(backend.close(id), Err(VfsError::Io));
}

fn policy_fixture() -> RedoxBackend<Memory> {
    let mut backend = RedoxBackend::create(Memory::new(), InstanceEpoch(1)).unwrap();
    prima_runtime::vfs::populate_root(&mut backend).unwrap();
    backend
}

fn policy_files<const N: usize>() -> prima_runtime::vfs::OpenFiles<N> {
    let mut files = prima_runtime::vfs::OpenFiles::new();
    files.bind_instance(InstanceEpoch(1));
    files
}

#[test]
fn shared_path_policy_scopes_links_dotdot_permissions_and_null_on_redoxfs() {
    use prima_runtime::vfs::{self, NodeKind, OpenFlags, ROOT, View};
    let mut fs = policy_fixture();
    assert_eq!(vfs::resolve(&mut fs, ROOT, b"/tmp").unwrap(), 9);
    let a = vfs::mkdir(&mut fs, ROOT, b"/tmp/a").unwrap();
    let b = vfs::mkdir(&mut fs, ROOT, b"/tmp/b").unwrap();
    let mut files = policy_files::<2>();
    let (null, _) = files
        .open(
            &mut fs,
            ROOT,
            b"/dev/null",
            OpenFlags {
                access: prima_runtime::vfs::AccessMode::ReadWrite,
                ..OpenFlags::default()
            },
        )
        .unwrap();
    assert_eq!(files.write(&mut fs, null, b"discarded"), Ok(9));
    assert_eq!(files.read(&mut fs, null, &mut [255; 2]), Ok(0));
    files.close(&mut fs, null).unwrap();
    vfs::symlink(&mut fs, ROOT, b"/etc/motd", b"/tmp/a/escape").unwrap();
    assert_eq!(vfs::resolve_in(&mut fs, View::new(a), a, b"../../"), Ok(a));
    assert_eq!(
        vfs::resolve_in(&mut fs, View::new(a), a, b"escape"),
        Err(VfsError::NoEnt)
    );
    assert_eq!(
        vfs::resolve_in(&mut fs, View::new(a), b, b"."),
        Err(VfsError::Access)
    );
    assert_eq!(
        vfs::resolve(&mut fs, ROOT, b"/README/.."),
        Err(VfsError::NotDir)
    );
    assert_eq!(
        vfs::mkdir(&mut fs, ROOT, b"/etc/new"),
        Err(VfsError::Access)
    );
    let link = vfs::resolve_link(&mut fs, ROOT, b"/tmp/a/escape").unwrap();
    let node = vfs::read_node(&mut fs, link).unwrap();
    assert_eq!(node.kind, NodeKind::Symlink);
    assert_eq!(
        &vfs::read_link(&mut fs, &node).unwrap()[..node.size as usize],
        b"/etc/motd"
    );
    vfs::unlink(&mut fs, ROOT, b"/tmp/a/escape", false).unwrap();
    assert!(vfs::resolve(&mut fs, ROOT, b"/etc/motd").is_ok());
    assert_eq!(vfs::populate_root(&mut fs), Err(VfsError::Exist));
}

#[test]
fn owner_ofds_retain_unlinked_redox_files_until_last_fork_holder_closes() {
    use prima_runtime::vfs::{self, AccessMode, OpenFlags, ROOT, SeekFrom};
    let mut fs = policy_fixture();
    let mut files = policy_files::<3>();
    files.set_owner(1).unwrap();
    let (held, info) = files
        .open(
            &mut fs,
            ROOT,
            b"/tmp/held",
            OpenFlags {
                access: AccessMode::ReadWrite,
                create: true,
                ..OpenFlags::default()
            },
        )
        .unwrap();
    files.write(&mut fs, held, b"retained").unwrap();
    files.fork_owner(1, 2).unwrap();
    vfs::unlink(&mut fs, ROOT, b"/tmp/held", false).unwrap();
    files.close(&mut fs, held).unwrap();
    files.set_owner(2).unwrap();
    files.seek(&mut fs, held, SeekFrom::Start(0)).unwrap();
    let mut actual = [0; 8];
    assert_eq!(files.read(&mut fs, held, &mut actual), Ok(8));
    assert_eq!(&actual, b"retained");
    assert_eq!(
        files.object(held).unwrap().object.raw(),
        u64::from(info.id) + 1
    );
    files.close(&mut fs, held).unwrap();
    assert_eq!(vfs::metadata(&mut fs, info.id), Err(VfsError::NoEnt));
}

#[test]
fn owner_quotas_precede_redox_side_effects_and_old_epoch_close_is_local() {
    use prima_runtime::vfs::{self, AccessMode, OpenFlags, ROOT};
    let disk = Memory::new();
    let mut fs = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    vfs::populate_root(&mut fs).unwrap();
    let mut files = policy_files::<2>();
    files.set_space_limit(1);
    files.set_owner_space(1, 7).unwrap();
    files.set_owner_space(2, 7).unwrap();
    files.set_owner_space(3, 8).unwrap();
    files.set_owner(1).unwrap();
    let flags = OpenFlags {
        create: true,
        access: AccessMode::ReadWrite,
        ..OpenFlags::default()
    };
    let (old, _) = files.open(&mut fs, ROOT, b"/tmp/first", flags).unwrap();
    files.write(&mut fs, old, b"keep").unwrap();
    files.set_owner(2).unwrap();
    assert_eq!(
        files.open(&mut fs, ROOT, b"/tmp/rejected", flags),
        Err(VfsError::TooManyOpen)
    );
    assert_eq!(
        vfs::resolve(&mut fs, ROOT, b"/tmp/rejected"),
        Err(VfsError::NoEnt)
    );
    assert_eq!(
        files.open(
            &mut fs,
            ROOT,
            b"/tmp/first",
            OpenFlags {
                truncate: true,
                ..flags
            }
        ),
        Err(VfsError::TooManyOpen)
    );
    files.set_owner(3).unwrap();
    files.open(&mut fs, ROOT, b"/tmp/other", flags).unwrap();
    drop(fs);
    let mut fs = RedoxBackend::open(disk, InstanceEpoch(2)).unwrap();
    files.set_owner(1).unwrap();
    assert_eq!(files.read(&mut fs, old, &mut [0; 4]), Err(VfsError::Stale));
    files.close(&mut fs, old).unwrap();
    let mut new_files = prima_runtime::vfs::OpenFiles::<2>::new();
    new_files.bind_instance(InstanceEpoch(2));
    let (handle, _) = new_files
        .open(&mut fs, ROOT, b"/tmp/first", OpenFlags::default())
        .unwrap();
    let mut actual = [0; 4];
    assert_eq!(new_files.read(&mut fs, handle, &mut actual), Ok(4));
    assert_eq!(&actual, b"keep");
}

#[test]
fn redox_path_rename_replacement_preserves_old_ofd_and_large_file_metadata() {
    use prima_runtime::vfs::{self, AccessMode, OpenFlags, ROOT, SeekFrom};
    let mut fs = policy_fixture();
    let mut files = policy_files::<3>();
    let flags = OpenFlags {
        create: true,
        access: AccessMode::ReadWrite,
        ..OpenFlags::default()
    };
    let (old, _) = files.open(&mut fs, ROOT, b"/tmp/target", flags).unwrap();
    files.write(&mut fs, old, b"old").unwrap();
    let (new, info) = files.open(&mut fs, ROOT, b"/tmp/source", flags).unwrap();
    files.write_at(&mut fs, new, 70000, b"new").unwrap();
    assert_eq!(files.info(&mut fs, new).unwrap().size, 70003);
    use prima_runtime::protocol::{
        SERVICE_FILE_AT_COUNT_SHIFT, SERVICE_FILE_AT_OFFSET_MASK, SERVICE_FILE_OP_READ_AT,
        SERVICE_FILE_OP_WRITE_AT,
    };
    files
        .write_at(&mut fs, new, SERVICE_FILE_AT_OFFSET_MASK, b"m")
        .unwrap();
    let masked = SERVICE_FILE_AT_OFFSET_MASK as u32 | (1 << SERVICE_FILE_AT_COUNT_SHIFT);
    assert_eq!(
        prima_user::file_ops::request(&files, &mut fs, new, SERVICE_FILE_OP_READ_AT, masked),
        Ok(0)
    );
    assert_eq!(
        prima_user::file_ops::request(&files, &mut fs, new, SERVICE_FILE_OP_WRITE_AT, masked),
        Err(VfsError::NoSpace)
    );

    assert_eq!(
        prima_user::file_ops::request(
            &files,
            &mut fs,
            HandleId(99),
            SERVICE_FILE_OP_READ_AT,
            masked
        ),
        Err(VfsError::BadHandle)
    );
    let mut unchanged = [0; 1];
    files
        .read_at(&mut fs, new, SERVICE_FILE_AT_OFFSET_MASK, &mut unchanged)
        .unwrap();
    assert_eq!(&unchanged, b"m");
    vfs::rename(&mut fs, ROOT, b"/tmp/source", b"/tmp/target").unwrap();
    assert_eq!(vfs::resolve(&mut fs, ROOT, b"/tmp/target"), Ok(info.id));
    files.seek(&mut fs, old, SeekFrom::Start(0)).unwrap();
    let mut actual = [0; 3];
    files.read(&mut fs, old, &mut actual).unwrap();
    assert_eq!(&actual, b"old");
    vfs::chmod(&mut fs, ROOT, b"/tmp/target", 0).unwrap();
    files.write_at(&mut fs, new, 0, b"yes").unwrap();
    assert_eq!(
        files.open(&mut fs, ROOT, b"/tmp/target", OpenFlags::default()),
        Err(VfsError::Access)
    );
    files.resize(&mut fs, new, 8).unwrap();
    assert_eq!(files.info(&mut fs, new).unwrap().size, 8);
    files.close_all(&mut fs).unwrap();
}

#[test]
fn live_proxy_bulk_and_wal_handlers_accept_the_redox_backend() {
    use prima_runtime::{
        bulk::{self, Request},
        bulk_exec,
        protocol::{SERVICE_ROOT_LINUX, SERVICE_ROOT_NATIVE},
        recovery::{RecoveredBatch, RequestLog, SegmentHeader},
        vfs::{self, OpenFlags, ROOT, SeekFrom},
    };
    let mut fs = policy_fixture();
    let linux = prima_user::proxy::prepare_policy(&mut fs, SERVICE_ROOT_LINUX).unwrap();
    let native = prima_user::proxy::prepare_policy(&mut fs, SERVICE_ROOT_NATIVE).unwrap();
    assert_eq!(
        vfs::resolve_in(&mut fs, linux, native.root, b"."),
        Err(VfsError::Access)
    );
    assert_eq!(
        vfs::resolve_in(&mut fs, native, native.root, b"/shared/escape"),
        Err(VfsError::NoEnt)
    );
    let mut files = policy_files::<2>();
    files.set_owner(1).unwrap();
    let (handle, _) = files
        .open_in(
            &mut fs,
            linux,
            linux.root,
            b"/fixture.txt",
            OpenFlags::default(),
        )
        .unwrap();
    let mut expected = [0; 64];
    let len = files.read_at(&mut fs, handle, 0, &mut expected).unwrap();
    let mut page = [0; bulk::PAGE_BYTES];
    bulk::initialize(&mut page, 1, 1);
    bulk::encode_request(
        &mut page,
        0,
        Request {
            op: Request::READ,
            fd: handle.0 as u8 + bulk::WIRE_FD_BASE,
            offset: 0,
            length: 64,
            data: bulk::DATA_OFFSET,
        },
    );
    let request = page;
    let mut wal = vec![0; 40960];
    let header = SegmentHeader {
        service_name: 1,
        instance_epoch: 1,
        segment_bytes: wal.len() as u32,
    };
    let mut log = RequestLog::create(&mut wal, header, 1).unwrap();
    assert_eq!(
        prima_runtime::recovery::execute_version_2(
            &mut log,
            &mut files,
            &mut fs,
            linux,
            9,
            1,
            &mut page,
            |_| 5
        ),
        Ok(RecoveredBatch::Executed)
    );
    assert_eq!(
        &page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + len],
        &expected[..len]
    );
    assert_eq!(
        files.seek(&mut fs, handle, SeekFrom::Current(0)),
        Ok(len as u64)
    );
    page = request;
    assert!(matches!(
        prima_runtime::recovery::execute_version_2(
            &mut log,
            &mut files,
            &mut fs,
            linux,
            9,
            1,
            &mut page,
            |_| 5
        ),
        Ok(RecoveredBatch::Duplicate { .. })
    ));
    assert_eq!(
        files.seek(&mut fs, handle, SeekFrom::Current(0)),
        Ok(len as u64)
    );
    // DIRFD_ROOT means the current view root for relative paths as well.
    let mut relative = [0; bulk::PAGE_BYTES];
    bulk::initialize(&mut relative, 2, 1);
    bulk::encode_request(
        &mut relative,
        0,
        Request {
            op: Request::OPEN,
            fd: bulk::DIRFD_ROOT,
            offset: 0,
            length: 11,
            data: bulk::DATA_OFFSET,
        },
    );
    relative[bulk::DATA_OFFSET..bulk::DATA_OFFSET + 11].copy_from_slice(b"fixture.txt");
    bulk_exec::execute_version_2(&mut files, &mut fs, linux, &mut relative, 2, |_| 5).unwrap();
    assert_eq!(
        u32::from_le_bytes(
            relative[bulk::HEADER_BYTES + 24..bulk::HEADER_BYTES + 28]
                .try_into()
                .unwrap()
        ),
        0
    );
    files.close(&mut fs, HandleId(1)).unwrap();
    // The non-WAL batch path uses the same owner table and root guard.
    let mut page = [0; bulk::PAGE_BYTES];
    bulk::initialize(&mut page, 2, 1);
    bulk::encode_request(
        &mut page,
        0,
        Request {
            op: Request::STAT_PATH,
            fd: bulk::DIRFD_ROOT,
            offset: 0,
            length: 12,
            data: bulk::DATA_OFFSET,
        },
    );
    page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + 12].copy_from_slice(b"/fixture.txt");
    bulk_exec::execute_version_2(&mut files, &mut fs, linux, &mut page, 2, |_| 5).unwrap();
    assert_eq!(
        u32::from_le_bytes(
            page[bulk::HEADER_BYTES + 24..bulk::HEADER_BYTES + 28]
                .try_into()
                .unwrap()
        ),
        0
    );
    vfs::open_in(
        &mut fs,
        native,
        native.root,
        b"created",
        OpenFlags {
            create: true,
            exclusive: true,
            ..OpenFlags::default()
        },
    )
    .unwrap();
    let mut created = [0; bulk::PAGE_BYTES];
    bulk::initialize(&mut created, 3, 1);
    bulk::encode_request(
        &mut created,
        0,
        Request {
            op: Request::OPEN,
            fd: bulk::DIRFD_ROOT,
            offset: bulk::OPEN_CREATE | bulk::OPEN_EXCLUSIVE,
            length: 7,
            data: bulk::DATA_OFFSET,
        },
    );
    created[bulk::DATA_OFFSET..bulk::DATA_OFFSET + 7].copy_from_slice(b"created");
    assert_eq!(
        prima_runtime::recovery::reconcile_version_2(&created, 3, &mut fs, native),
        Ok(prima_runtime::recovery::Reconcile::Applied)
    );
    assert_eq!(vfs::read_node(&mut fs, ROOT).unwrap().mode, 0o555);
}

#[test]
fn image_cli_creates_checks_and_refuses_overwrite_or_bad_geometry() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("prima-redoxfs-image-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("volume.img");
    let cli = |command: &str, size: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_prima-redoxfs-image"));
        cmd.arg(command).arg(&path);
        if let Some(size) = size {
            cmd.arg(size);
        }
        cmd.output().unwrap()
    };
    assert!(!cli("create", Some("4096")).status.success());
    assert!(!path.exists());
    assert!(cli("create", Some("16777216")).status.success());
    let original = fs::read(&path).unwrap();
    let checked = cli("check", None);
    assert!(checked.status.success());
    assert!(String::from_utf8_lossy(&checked.stdout).contains("version=8 block_size=4096"));
    assert!(!cli("create", Some("16777216")).status.success());
    assert_eq!(fs::read(&path).unwrap(), original);

    // Every ring copy must be changed to reject an unknown format, rather than
    // accidentally relying on a remaining v8 copy. The CLI rejects even one
    // recognizable foreign-version slot conservatively.
    let mut invalid = original.clone();
    for slot in 0..redoxfs::HEADER_RING as usize {
        let base = slot * BLOCK_SIZE as usize;
        if &invalid[base..base + 8] == redoxfs::SIGNATURE {
            invalid[base + 8..base + 16].copy_from_slice(&9u64.to_le_bytes());
        }
    }
    fs::write(&path, &invalid).unwrap();
    assert!(!cli("check", None).status.success());
    assert_eq!(fs::read(&path).unwrap(), invalid);

    let mut corrupt = original;
    for slot in 0..redoxfs::HEADER_RING as usize {
        corrupt[(slot + 1) * BLOCK_SIZE as usize - 1] ^= 1;
    }
    fs::write(&path, &corrupt).unwrap();
    assert!(!cli("check", None).status.success());
    assert_eq!(fs::read(&path).unwrap(), corrupt);
    fs::write(&path, vec![0; 16 * 1024 * 1024]).unwrap();
    assert!(!cli("check", None).status.success());
    assert!(fs::read(&path).unwrap().iter().all(|byte| *byte == 0));
    let root_path = dir.join("root.img");
    assert!(
        Command::new(env!("CARGO_BIN_EXE_prima-redoxfs-image"))
            .arg("create-rootfs")
            .arg(&root_path)
            .arg("2097152")
            .status()
            .unwrap()
            .success()
    );
    let disk = redoxfs::DiskFile::open(&root_path).unwrap();
    let mut backend = RedoxBackend::open(disk, InstanceEpoch(1)).unwrap();
    let tiny =
        prima_runtime::vfs::resolve(&mut backend, prima_runtime::vfs::ROOT, b"/tiny.elf").unwrap();
    let node = prima_runtime::vfs::read_node(&mut backend, tiny).unwrap();
    let mut magic = [0; 4];
    assert_eq!(
        prima_runtime::vfs::read(&mut backend, &node, 0, &mut magic),
        Ok(4)
    );
    assert_eq!(&magic, b"\x7fELF");
    drop(backend);
    fs::remove_dir_all(dir).unwrap();
}
