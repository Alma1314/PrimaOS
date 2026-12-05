//! 波次 2A host 证据：PVFS 的 `FileBackend` 适配与 `OpenFiles` 语义兼容。
//!
//! 只覆盖 RAM 镜像与 host 行为：不接 Store、RedoxFS、真实磁盘、持久化或 `fsync`；
//! 不能作为 DG-4 关闭、7-F 或 FS-R3 的证据。

use prima_runtime::vfs::{
    self, BackendFiles, BackendObjectId, FileBackend, FileObjectId, InstanceEpoch, OpenFiles,
    PvfsBackend, SeekFrom, Storage, VfsError,
};

struct Ram {
    bytes: Vec<u8>,
}

impl Ram {
    fn new() -> Self {
        Self {
            bytes: vec![0u8; 4096],
        }
    }

    fn formatted() -> Self {
        let mut ram = Self::new();
        vfs::format(&mut ram).unwrap();
        ram
    }
}

impl Storage for Ram {
    fn read(&mut self, offset: usize, out: &mut [u8]) -> bool {
        match self.bytes.get(offset..offset.saturating_add(out.len())) {
            Some(source) => {
                out.copy_from_slice(source);
                true
            }
            None => false,
        }
    }

    fn write(&mut self, offset: usize, data: &[u8]) -> bool {
        match self
            .bytes
            .get_mut(offset..offset.saturating_add(data.len()))
        {
            Some(target) => {
                target.copy_from_slice(data);
                true
            }
            None => false,
        }
    }
}

/// 内容区写失败注入；节点表写入仍成功，便于打开/关闭。
struct FailingRam {
    ram: Ram,
    fail_data: bool,
}

impl Storage for FailingRam {
    fn read(&mut self, offset: usize, out: &mut [u8]) -> bool {
        self.ram.read(offset, out)
    }

    fn write(&mut self, offset: usize, data: &[u8]) -> bool {
        if self.fail_data && offset >= vfs::CONTENT_OFFSET {
            return false;
        }
        self.ram.write(offset, data)
    }
}

fn create_flags() -> vfs::OpenFlags {
    vfs::OpenFlags {
        access: vfs::AccessMode::ReadWrite,
        create: true,
        ..Default::default()
    }
}

fn create_file(ram: &mut Ram, path: &[u8], data: &[u8]) -> vfs::NodeId {
    let opened = vfs::open(ram, vfs::ROOT, path, create_flags()).unwrap();
    let mut node = opened.node;
    vfs::write(ram, opened.id, &mut node, 0, data).unwrap();
    opened.id
}

#[test]
fn pvfs_backend_matches_open_files_open_write_read_close() {
    // 既有路径：OpenFiles 直接操作 PVFS 存储。
    let mut direct = Ram::formatted();
    let mut table = OpenFiles::<4>::new();
    let (fd, info) = table
        .open(&mut direct, vfs::ROOT, b"/tmp/parity", create_flags())
        .unwrap();
    assert_eq!(table.write(&mut direct, fd, b"hello"), Ok(5));
    assert_eq!(table.seek(&mut direct, fd, SeekFrom::Start(0)), Ok(0));
    let mut direct_out = [0u8; 8];
    assert_eq!(table.read(&mut direct, fd, &mut direct_out), Ok(5));
    assert_eq!(&direct_out[..5], b"hello");
    // 两种身份表示指向同一 PVFS 对象号。
    assert_eq!(table.object(fd).unwrap().node(), Some(info.id));
    table.close(&mut direct, fd).unwrap();

    // 新路径：PvfsBackend + BackendFiles。
    let mut backend_ram = Ram::formatted();
    let id = create_file(&mut backend_ram, b"/tmp/parity", b"");
    let mut files = BackendFiles::<_, 4>::new(PvfsBackend::new(backend_ram, InstanceEpoch(1)));
    let (handle, object) = files.open(BackendObjectId::from(id)).unwrap();
    assert_eq!(object.node(), Some(id));
    assert_eq!(files.write(handle, b"hello"), Ok(5));
    files.seek(handle, 0).unwrap();
    let mut backend_out = [0u8; 8];
    assert_eq!(files.read(handle, &mut backend_out), Ok(5));
    assert_eq!(&backend_out[..5], b"hello");
    files.close(handle).unwrap();
    let backend_ram = files
        .into_backend()
        .ok()
        .expect("all OFDs closed")
        .into_storage();

    // 两条路径对同一初始镜像产生逐字节相同的最终镜像（含引用计数）。
    assert_eq!(direct.bytes, backend_ram.bytes);
}

#[test]
fn pvfs_backend_short_read_at_eof_reports_partial_then_zero() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"abc");
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, _) = files.open(BackendObjectId::from(id)).unwrap();

    let mut out = [0u8; 8];
    assert_eq!(files.read(handle, &mut out), Ok(3));
    assert_eq!(&out[..3], b"abc");
    assert_eq!(files.offset(handle), Ok(3));
    assert_eq!(files.read(handle, &mut out), Ok(0));
    assert_eq!(files.offset(handle), Ok(3));
}

#[test]
fn pvfs_backend_storage_failure_does_not_report_completion_or_move_cursor() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"keep");
    let failing = FailingRam {
        ram,
        fail_data: true,
    };
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(failing, InstanceEpoch(1)));
    let (handle, _) = files.open(BackendObjectId::from(id)).unwrap();

    assert_eq!(files.write(handle, b"XXXX"), Err(VfsError::Io));
    assert_eq!(files.offset(handle), Ok(0));

    // 内容与节点大小保持不变；失败没有被伪装成短写。
    let failure_backend = files.backend_mut();
    let node = vfs::read_node(&mut failure_backend.storage_mut().ram, id).unwrap();
    assert_eq!(node.size, 4);
    files.seek(handle, 0).unwrap();
    let mut out = [0u8; 4];
    assert_eq!(files.read(handle, &mut out), Ok(4));
    assert_eq!(&out, b"keep");
}

#[test]
fn pvfs_backend_capacity_failure_is_explicit_nospace() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/big", b"");
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, _) = files.open(BackendObjectId::from(id)).unwrap();

    let too_much = vec![0x5au8; vfs::CONTENT_CAPACITY + 1];
    assert_eq!(files.write(handle, &too_much), Err(VfsError::NoSpace));
    assert_eq!(files.offset(handle), Ok(0));
    let mut out = [0u8; 1];
    assert_eq!(files.read(handle, &mut out), Ok(0));
}

#[test]
fn pvfs_backend_reopen_epoch_rejects_old_identity_without_hitting_same_number() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"v1");
    let object = BackendObjectId::from(id);
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, old) = files.open(object).unwrap();
    assert_eq!(old.instance, InstanceEpoch(1));

    // 重开：发布新代次并回收镜像内旧打开引用；旧 OFD 保留以验证失效。
    files.backend_mut().bind_instance(InstanceEpoch(2));
    vfs::recover_open_files(files.backend_mut().storage_mut()).unwrap();

    let mut out = [0u8; 2];
    assert_eq!(files.read(handle, &mut out), Err(VfsError::Stale));
    assert_eq!(files.write(handle, b"x"), Err(VfsError::Stale));

    let backend = files.backend_mut();
    assert_eq!(backend.read(old, 0, &mut out), Err(VfsError::Stale));
    assert_eq!(backend.write(old, 0, b"x"), Err(VfsError::Stale));
    assert_eq!(backend.close(old), Err(VfsError::Stale));

    // 同一数值对象解析到新代次；旧身份不命中。
    let new = backend.identity(object).unwrap();
    assert_eq!(new.object, old.object);
    assert_eq!(new.instance, InstanceEpoch(2));
    assert_ne!(new, old);

    let fresh = backend.open(object).unwrap();
    assert_eq!(backend.read(fresh, 0, &mut out), Ok(2));
    assert_eq!(&out, b"v1");
    backend.close(fresh).unwrap();
}

#[test]
fn pvfs_backend_two_ofds_keep_independent_cursors() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"abcdef");
    let mut files = BackendFiles::<_, 4>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let object = BackendObjectId::from(id);
    let (first, first_id) = files.open(object).unwrap();
    let (second, second_id) = files.open(object).unwrap();
    assert_eq!(first_id, second_id);
    assert_ne!(first, second);

    let mut one = [0u8; 2];
    assert_eq!(files.read(first, &mut one), Ok(2));
    assert_eq!(&one, b"ab");
    assert_eq!(files.offset(first), Ok(2));
    assert_eq!(files.offset(second), Ok(0));

    let mut two = [0u8; 2];
    assert_eq!(files.read(second, &mut two), Ok(2));
    assert_eq!(&two, b"ab");
    assert_eq!(files.read(first, &mut one), Ok(2));
    assert_eq!(&one, b"cd");
}

#[test]
fn pvfs_backend_open_reference_limit_matches_open_files() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"");
    let object = BackendObjectId::from(id);
    let mut files = BackendFiles::<_, 256>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    for _ in 0..u8::MAX {
        files.open(object).unwrap();
    }
    // 第 256 个引用与现有 finish_open 的饱和检查一致。
    assert_eq!(files.open(object), Err(VfsError::TooManyOpen));
}

#[test]
fn pvfs_backend_rejects_object_ids_outside_slot_table() {
    let ram = Ram::formatted();
    let mut backend = PvfsBackend::new(ram, InstanceEpoch(1));
    for raw in [32u64, 255, 256, u32::MAX as u64, u64::MAX] {
        let object = BackendObjectId::new(raw);
        assert_eq!(backend.identity(object), Err(VfsError::NoEnt));
        assert_eq!(backend.open(object), Err(VfsError::NoEnt));
    }
}

#[test]
fn pvfs_lookup_resolves_child_and_missing_is_none() {
    let mut ram = Ram::formatted();
    let dir = vfs::mkdir(&mut ram, vfs::ROOT, b"/tmp/d").unwrap();
    let file = create_file(&mut ram, b"/tmp/d/f", b"x");
    assert_eq!(
        vfs::resolve(&mut ram, vfs::ROOT, b"/tmp/d/f").unwrap(),
        file
    );

    let mut backend = PvfsBackend::new(ram, InstanceEpoch(1));
    let directory = backend.identity(BackendObjectId::from(dir)).unwrap();
    let found = backend.lookup(directory, b"f").unwrap().unwrap();
    assert_eq!(found.node(), Some(file));
    assert_eq!(found.instance, InstanceEpoch(1));
    assert_eq!(backend.lookup(directory, b"missing"), Ok(None));
}

#[test]
fn pvfs_lookup_rejects_bad_names_non_dirs_and_out_of_slot() {
    let mut ram = Ram::formatted();
    let dir = vfs::mkdir(&mut ram, vfs::ROOT, b"/tmp/d").unwrap();
    let file = create_file(&mut ram, b"/tmp/d/f", b"x");
    let mut backend = PvfsBackend::new(ram, InstanceEpoch(1));
    let directory = backend.identity(BackendObjectId::from(dir)).unwrap();
    let file_id = backend.identity(BackendObjectId::from(file)).unwrap();

    assert_eq!(backend.lookup(directory, b""), Err(VfsError::Invalid));
    assert_eq!(
        backend.lookup(directory, &[b'a'; vfs::MAX_NAME + 1]),
        Err(VfsError::Invalid)
    );
    assert_eq!(backend.lookup(file_id, b"x"), Err(VfsError::NotDir));

    let outside = FileObjectId::new(
        InstanceEpoch(1),
        BackendObjectId::new(vfs::MAX_NODES as u64),
    );
    assert_eq!(backend.lookup(outside, b"x"), Err(VfsError::NoEnt));
    assert_eq!(
        backend.lookup(
            FileObjectId::new(InstanceEpoch(2), BackendObjectId::from(dir)),
            b"f"
        ),
        Err(VfsError::Stale)
    );
}

#[test]
fn pvfs_backend_truncate_shrinks_and_grows_with_zero_fill() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"abcdef");
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, _) = files.open(BackendObjectId::from(id)).unwrap();

    files.truncate(handle, 3).unwrap();
    let mut out = [0u8; 8];
    assert_eq!(files.read(handle, &mut out), Ok(3));
    assert_eq!(&out[..3], b"abc");

    files.seek(handle, 0).unwrap();
    files.truncate(handle, 6).unwrap();
    let mut grown = [0u8; 6];
    assert_eq!(files.read(handle, &mut grown), Ok(6));
    assert_eq!(&grown, b"abc\0\0\0");
}

#[test]
fn pvfs_backend_truncate_matches_open_files_resize() {
    // 既有路径：OpenFiles::resize 缩小再增长。
    let mut direct = Ram::formatted();
    let mut table = OpenFiles::<2>::new();
    let (fd, _) = table
        .open(&mut direct, vfs::ROOT, b"/tmp/f", create_flags())
        .unwrap();
    table.write(&mut direct, fd, b"abcdef").unwrap();
    table.resize(&mut direct, fd, 3).unwrap();
    table.resize(&mut direct, fd, 6).unwrap();
    table.close(&mut direct, fd).unwrap();

    // 后端路径：同一操作序列。
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"abcdef");
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, _) = files.open(BackendObjectId::from(id)).unwrap();
    files.truncate(handle, 3).unwrap();
    files.truncate(handle, 6).unwrap();
    files.close(handle).unwrap();

    assert_eq!(
        direct.bytes,
        files
            .into_backend()
            .ok()
            .expect("all OFDs closed")
            .into_storage()
            .bytes
    );
}

#[test]
fn pvfs_backend_truncate_rejects_non_file_capacity_and_failure() {
    // 目录不是普通文件。
    let mut ram = Ram::formatted();
    let dir = vfs::mkdir(&mut ram, vfs::ROOT, b"/tmp/d").unwrap();
    let mut backend = PvfsBackend::new(ram, InstanceEpoch(1));
    let directory = backend.identity(BackendObjectId::from(dir)).unwrap();
    assert_eq!(backend.truncate(directory, 0), Err(VfsError::Invalid));

    // 超容量在副作用前拒绝。
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/big", b"abc");
    let mut backend = PvfsBackend::new(ram, InstanceEpoch(1));
    let object = backend.identity(BackendObjectId::from(id)).unwrap();
    assert_eq!(
        backend.truncate(object, vfs::CONTENT_CAPACITY as u64 + 1),
        Err(VfsError::NoSpace)
    );

    // 增长写失败：报错且大小不变。
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"abc");
    let failing = FailingRam {
        ram,
        fail_data: true,
    };
    let mut backend = PvfsBackend::new(failing, InstanceEpoch(1));
    let object = backend.identity(BackendObjectId::from(id)).unwrap();
    assert_eq!(backend.truncate(object, 6), Err(VfsError::Io));
    let node = vfs::read_node(&mut backend.storage_mut().ram, id).unwrap();
    assert_eq!(node.size, 3);
}

#[test]
fn pvfs_backend_truncate_rejects_stale_epoch() {
    let mut ram = Ram::formatted();
    let id = create_file(&mut ram, b"/tmp/f", b"abc");
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, old) = files.open(BackendObjectId::from(id)).unwrap();
    files.backend_mut().bind_instance(InstanceEpoch(2));
    vfs::recover_open_files(files.backend_mut().storage_mut()).unwrap();
    assert_eq!(files.truncate(handle, 1), Err(VfsError::Stale));
    assert_eq!(files.backend_mut().truncate(old, 1), Err(VfsError::Stale));
}

#[test]
fn pvfs_backend_directory_read_write_match_open_files_bad_handle() {
    // 既有 OFD 路径：目录以只读打开，read/write 都是错误句柄。
    let mut direct = Ram::formatted();
    vfs::mkdir(&mut direct, vfs::ROOT, b"/tmp/d").unwrap();
    let mut table = OpenFiles::<2>::new();
    let flags = vfs::OpenFlags {
        access: vfs::AccessMode::ReadOnly,
        directory: true,
        ..Default::default()
    };
    let (fd, _) = table
        .open(&mut direct, vfs::ROOT, b"/tmp/d", flags)
        .unwrap();
    let mut direct_out = [0u8; 4];
    assert_eq!(
        table.read(&mut direct, fd, &mut direct_out),
        Err(VfsError::BadHandle)
    );
    assert_eq!(table.write(&mut direct, fd, b"x"), Err(VfsError::BadHandle));
    table.close(&mut direct, fd).unwrap();

    // 后端路径：同一镜像语义。
    let mut ram = Ram::formatted();
    let dir = vfs::mkdir(&mut ram, vfs::ROOT, b"/tmp/d").unwrap();
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, _) = files.open(BackendObjectId::from(dir)).unwrap();
    let mut out = [0u8; 4];
    assert_eq!(files.read(handle, &mut out), Err(VfsError::BadHandle));
    assert_eq!(files.write(handle, b"x"), Err(VfsError::BadHandle));
}

#[test]
fn pvfs_backend_symlink_read_is_invalid_and_write_is_notdir() {
    let mut ram = Ram::formatted();
    vfs::symlink(&mut ram, vfs::ROOT, b"/tmp/target", b"/tmp/link").unwrap();
    let link = vfs::resolve_link(&mut ram, vfs::ROOT, b"/tmp/link").unwrap();
    let mut files = BackendFiles::<_, 2>::new(PvfsBackend::new(ram, InstanceEpoch(1)));
    let (handle, _) = files.open(BackendObjectId::from(link)).unwrap();
    let mut out = [0u8; 4];
    // 与 OFD 数据路径一致：符号链接 read 为 Invalid，直接写为 NotDir。
    assert_eq!(files.read(handle, &mut out), Err(VfsError::Invalid));
    assert_eq!(files.write(handle, b"x"), Err(VfsError::NotDir));
}
