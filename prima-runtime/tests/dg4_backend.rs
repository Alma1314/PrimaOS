//! DG-4 host 证据：最小文件后端接口、对象身份宽化与 OFD/身份分离。
//!
//! 这些测试只覆盖 `prima-runtime` 的 host 模型与参考 OFD 适配层：
//! 不接 Store、不涉及 RedoxFS、块设备、持久化、`fsync` 或断电一致性，
//! 不能作为 DG-4 关闭、7-F 或 FS-R3 的证据。

use prima_runtime::vfs::{
    BackendFiles, BackendObjectId, FileBackend, FileObjectId, InstanceEpoch, NodeId, VfsError,
};

#[derive(Default)]
struct Object {
    data: Vec<u8>,
    refs: usize,
}

/// 可注入短读/短写/写失败的内存后端；`reopen` 模拟换新实例代次。
struct MemBackend {
    epoch: u32,
    objects: Vec<Object>,
    short_read: Option<usize>,
    short_write: Option<usize>,
    fail_write: bool,
    opens: usize,
    reads: usize,
    writes: usize,
    closes: usize,
}

impl MemBackend {
    fn new(epoch: u32, data: &[u8]) -> Self {
        Self {
            epoch,
            objects: vec![Object {
                data: data.to_vec(),
                refs: 0,
            }],
            short_read: None,
            short_write: None,
            fail_write: false,
            opens: 0,
            reads: 0,
            writes: 0,
            closes: 0,
        }
    }

    /// 重开同一镜像：发布新代次并丢弃旧实例的打开引用。
    fn reopen(&mut self) {
        self.epoch += 1;
        for object in &mut self.objects {
            object.refs = 0;
        }
    }

    fn data(&self, index: usize) -> &[u8] {
        &self.objects[index].data
    }

    fn refs(&self, index: usize) -> usize {
        self.objects[index].refs
    }
}

impl FileBackend for MemBackend {
    fn instance(&self) -> InstanceEpoch {
        InstanceEpoch(self.epoch)
    }

    fn identity(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        if (object.raw() as usize) >= self.objects.len() {
            return Err(VfsError::NoEnt);
        }
        Ok(FileObjectId::new(self.instance(), object))
    }

    fn open(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        let id = self.identity(object)?;
        self.opens += 1;
        self.objects[object.raw() as usize].refs += 1;
        Ok(id)
    }

    fn read(
        &mut self,
        object: FileObjectId,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        self.check_current(object)?;
        self.reads += 1;
        let data = &self.objects[object.object.raw() as usize].data;
        let start = (offset as usize).min(data.len());
        let mut count = (data.len() - start).min(out.len());
        if let Some(limit) = self.short_read {
            count = count.min(limit);
        }
        out[..count].copy_from_slice(&data[start..start + count]);
        Ok(count)
    }

    fn write(&mut self, object: FileObjectId, offset: u64, data: &[u8]) -> Result<usize, VfsError> {
        self.check_current(object)?;
        self.writes += 1;
        if self.fail_write {
            // 失败原子性：不留下部分写入，也不报告完成量。
            return Err(VfsError::Io);
        }
        let mut count = data.len();
        if let Some(limit) = self.short_write {
            count = count.min(limit);
        }
        let store = &mut self.objects[object.object.raw() as usize].data;
        let start = offset as usize;
        if start > store.len() {
            store.resize(start, 0);
        }
        let end = start + count;
        if end > store.len() {
            store.resize(end, 0);
        }
        store[start..end].copy_from_slice(&data[..count]);
        Ok(count)
    }

    fn close(&mut self, object: FileObjectId) -> Result<(), VfsError> {
        self.check_current(object)?;
        self.closes += 1;
        let object = &mut self.objects[object.object.raw() as usize];
        object.refs = object.refs.checked_sub(1).ok_or(VfsError::Invalid)?;
        Ok(())
    }

    fn lookup(
        &mut self,
        directory: FileObjectId,
        _name: &[u8],
    ) -> Result<Option<FileObjectId>, VfsError> {
        self.check_current(directory)?;
        // 该测试后端的对象都是文件，没有目录项。
        Err(VfsError::NotDir)
    }

    fn truncate(&mut self, object: FileObjectId, size: u64) -> Result<(), VfsError> {
        self.check_current(object)?;
        let Some(entry) = self.objects.get_mut(object.object.raw() as usize) else {
            return Err(VfsError::NoEnt);
        };
        if size > 4096 {
            return Err(VfsError::NoSpace);
        }
        entry.data.resize(size as usize, 0);
        Ok(())
    }
}

#[test]
fn reopen_publishes_new_epoch_and_old_identity_is_stale() {
    let mut backend = MemBackend::new(1, b"hello");
    let object = BackendObjectId::new(0);
    let old = backend.identity(object).unwrap();
    assert_eq!(old.instance, InstanceEpoch(1));

    backend.reopen();

    // 旧 FileObjectId 在整个后端接口上失效；裸对象号只能解析到当前代次的新身份。
    assert_eq!(backend.read(old, 0, &mut [0u8; 4]), Err(VfsError::Stale));
    assert_eq!(backend.write(old, 0, b"x"), Err(VfsError::Stale));
    assert_eq!(backend.close(old), Err(VfsError::Stale));

    let new = backend.identity(object).unwrap();
    assert_eq!(new.object, old.object);
    assert_ne!(new.instance, old.instance);
    assert_eq!(new.instance, InstanceEpoch(2));
}

#[test]
fn backend_object_id_holds_u64_while_pvfs_slot_range_is_explicit() {
    let epoch = InstanceEpoch(7);
    let wide = BackendObjectId::new(u64::MAX);
    let id = FileObjectId::new(epoch, wide);
    assert_eq!(id.object.raw(), u64::MAX);
    assert_eq!(id.node(), None);
    assert!(id.is_stale(InstanceEpoch(8)));

    // PVFS 槽范围是 0..MAX_NODES（当前 32）：31 是最后一个槽，32 起就不是 PVFS 节点。
    let slot = |raw: u64| FileObjectId::new(epoch, BackendObjectId::new(raw)).node();
    assert_eq!(slot(0), Some(0));
    assert_eq!(slot(31), Some(31));
    assert_eq!(slot(32), None);
    assert_eq!(slot(255), None);
    assert_eq!(slot(256), None);
    assert_eq!(slot(u32::MAX as u64), None);
    assert_eq!(slot(u64::MAX), None);

    // 类型转换只检查 u32 宽度，明确不承诺 PVFS 槽有效性。
    assert_eq!(NodeId::try_from(BackendObjectId::new(31)), Ok(31));
    assert_eq!(
        NodeId::try_from(BackendObjectId::new(u32::MAX as u64)),
        Ok(u32::MAX)
    );
    assert_eq!(
        NodeId::try_from(BackendObjectId::new(u32::MAX as u64 + 1)),
        Err(())
    );
    assert_eq!(NodeId::try_from(wide), Err(()));
}

#[test]
fn identity_is_backend_scoped_and_two_ofds_keep_independent_cursors() {
    let backend = MemBackend::new(1, b"abcdef");
    let mut files = BackendFiles::<_, 4>::new(backend);
    let object = BackendObjectId::new(0);
    let (first, first_id) = files.open(object).unwrap();
    let (second, second_id) = files.open(object).unwrap();

    // 同一对象的两个 OFD 共享身份，但槽位与游标独立。
    assert_ne!(first, second);
    assert_eq!(first_id, second_id);
    assert_eq!(files.identity(first), Ok(first_id));
    assert_eq!(files.identity(second), Ok(second_id));
    assert_eq!(files.identity(first), files.backend_mut().identity(object));

    let mut head = [0u8; 2];
    assert_eq!(files.read(first, &mut head), Ok(2));
    assert_eq!(&head, b"ab");
    assert_eq!(files.offset(first), Ok(2));
    assert_eq!(files.offset(second), Ok(0));

    let mut again = [0u8; 2];
    assert_eq!(files.read(second, &mut again), Ok(2));
    assert_eq!(&again, b"ab");
    assert_eq!(files.backend().refs(0), 2);

    files.close(first).unwrap();
    files.close(second).unwrap();
    assert!(files.is_empty());
    assert_eq!(files.backend().refs(0), 0);
}

#[test]
fn short_read_reports_actual_bytes_without_claiming_completion() {
    let mut backend = MemBackend::new(1, b"abcdef");
    backend.short_read = Some(2);
    let mut files = BackendFiles::<_, 2>::new(backend);
    let (handle, _) = files.open(BackendObjectId::new(0)).unwrap();

    let mut out = [0u8; 6];
    assert_eq!(files.read(handle, &mut out), Ok(2));
    assert_eq!(&out[..2], b"ab");
    assert_eq!(files.offset(handle), Ok(2));

    assert_eq!(files.read(handle, &mut out), Ok(2));
    assert_eq!(files.offset(handle), Ok(4));
}

#[test]
fn partial_write_reports_and_advances_only_written_bytes() {
    let mut backend = MemBackend::new(1, b"");
    backend.short_write = Some(3);
    let mut files = BackendFiles::<_, 2>::new(backend);
    let (handle, _) = files.open(BackendObjectId::new(0)).unwrap();

    assert_eq!(files.write(handle, b"abcdef"), Ok(3));
    assert_eq!(files.offset(handle), Ok(3));
    assert_eq!(files.backend().data(0), b"abc");

    assert_eq!(files.write(handle, b"def"), Ok(3));
    assert_eq!(files.offset(handle), Ok(6));
    assert_eq!(files.backend().data(0), b"abcdef");
}

#[test]
fn failed_write_reports_error_and_leaves_position_and_data_unchanged() {
    let mut backend = MemBackend::new(1, b"hello");
    backend.fail_write = true;
    let mut files = BackendFiles::<_, 2>::new(backend);
    let (handle, _) = files.open(BackendObjectId::new(0)).unwrap();

    assert_eq!(files.write(handle, b"zzz"), Err(VfsError::Io));
    // 失败后不推进游标、不改变对象内容，也不把失败当短写汇报。
    assert_eq!(files.offset(handle), Ok(0));
    assert_eq!(files.backend().data(0), b"hello");
    assert_eq!(files.backend().writes, 1);

    let mut out = [0u8; 5];
    assert_eq!(files.read(handle, &mut out), Ok(5));
    assert_eq!(&out, b"hello");
}

#[test]
fn stale_epoch_rejects_handles_before_backend_calls_and_frees_slot_on_close() {
    let backend = MemBackend::new(1, b"data");
    let mut files = BackendFiles::<_, 2>::new(backend);
    let (handle, old) = files.open(BackendObjectId::new(0)).unwrap();
    let reads = files.backend().reads;
    let writes = files.backend().writes;

    // 重开同一镜像：旧 OFD 全部失效。
    files.backend_mut().reopen();

    let mut out = [0u8; 4];
    assert_eq!(files.read(handle, &mut out), Err(VfsError::Stale));
    assert_eq!(files.write(handle, b"x"), Err(VfsError::Stale));
    assert_eq!(files.identity(handle), Err(VfsError::Stale));
    assert_eq!(files.backend().reads, reads);
    assert_eq!(files.backend().writes, writes);

    // 旧代次 close 只释放槽位，不触碰新实例的引用计数。
    assert_eq!(files.close(handle), Ok(()));
    assert_eq!(files.backend().closes, 0);
    assert!(files.is_empty());

    let (fresh, new) = files.open(BackendObjectId::new(0)).unwrap();
    assert_eq!(new.instance, InstanceEpoch(2));
    assert_ne!(new, old);
    files.close(fresh).unwrap();
}

#[test]
fn full_table_refuses_open_before_backend_side_effect() {
    let backend = MemBackend::new(1, b"x");
    let mut files = BackendFiles::<_, 1>::new(backend);
    files.open(BackendObjectId::new(0)).unwrap();
    assert_eq!(
        files.open(BackendObjectId::new(0)),
        Err(VfsError::TooManyOpen)
    );
    assert_eq!(files.backend().opens, 1);
    assert_eq!(files.backend().refs(0), 1);
}

#[test]
fn into_backend_refuses_while_any_ofd_is_open() {
    let backend = MemBackend::new(1, b"x");
    let mut files = BackendFiles::<_, 2>::new(backend);
    let (handle, _) = files.open(BackendObjectId::new(0)).unwrap();
    assert_eq!(files.backend().refs(0), 1);

    let mut files = match files.into_backend() {
        Ok(_) => panic!("unclosed OFD must refuse backend extraction"),
        Err(files) => files,
    };
    // 拒绝不会丢弃表或后端引用。
    assert_eq!(files.backend().refs(0), 1);
    assert_eq!(files.len(), 1);

    files.close(handle).unwrap();
    let backend = files.into_backend().ok().expect("all OFDs closed");
    assert_eq!(backend.refs(0), 0);
}
