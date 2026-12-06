//! 波次 2B host 见证：块传输形状的后端（部分完成/失败/身份/epoch）。
//!
//! 这里的 `BlockBackend` 是**测试替身**，不是 RedoxFS，也不是生产后端或块驱动：
//! 它只证明 `FileBackend` 能承载块层的显式长度、短传输与中途失败，并为
//! [RedoxFS 适配契约](../../docs/superpowers/specs/2026-12-05-dg4-redoxfs-backend-adapter.md)
//! 提供可观察的 host 语义。不涉及真实磁盘、持久化、`fsync`、断电或 QEMU。

use prima_runtime::vfs::{
    BackendFiles, BackendObjectId, FileBackend, FileObjectId, InstanceEpoch, VfsError,
};

/// 故意取超出 u32 的对象号，见证后端身份宽度不截断。
const OBJECT: BackendObjectId = BackendObjectId::new(0x1_0000_0001);
const BLOCK: usize = 4;
const CAPACITY: usize = 32;

/// 以固定块大小传输、可注入短传输与坏偏移的测试“设备”。
struct BlockDisk {
    bytes: Vec<u8>,
    /// 单次调用最多传输的字节数；小于请求即产生短传输。
    max_transfer: usize,
    /// 触及该字节的传输返回 `Io`（在拷贝前失败）。
    bad_offset: Option<usize>,
}

impl BlockDisk {
    fn new() -> Self {
        Self {
            bytes: vec![0u8; CAPACITY],
            max_transfer: CAPACITY,
            bad_offset: None,
        }
    }

    fn faults(&self, offset: usize, len: usize) -> bool {
        self.bad_offset
            .is_some_and(|bad| offset <= bad && bad < offset + len)
    }

    fn read_at(&mut self, offset: usize, out: &mut [u8]) -> Result<usize, VfsError> {
        if offset >= self.bytes.len() {
            return Ok(0);
        }
        let len = (self.bytes.len() - offset)
            .min(out.len())
            .min(self.max_transfer);
        if len == 0 {
            return Ok(0);
        }
        if self.faults(offset, len) {
            return Err(VfsError::Io);
        }
        out[..len].copy_from_slice(&self.bytes[offset..offset + len]);
        Ok(len)
    }

    fn write_at(&mut self, offset: usize, data: &[u8]) -> Result<usize, VfsError> {
        if offset >= self.bytes.len() {
            return Err(VfsError::NoSpace);
        }
        let len = data
            .len()
            .min(self.bytes.len() - offset)
            .min(self.max_transfer);
        if len == 0 {
            return Err(VfsError::NoSpace);
        }
        if self.faults(offset, len) {
            return Err(VfsError::Io);
        }
        self.bytes[offset..offset + len].copy_from_slice(&data[..len]);
        Ok(len)
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// 块传输形状的测试后端：单对象、块进度、短传输/失败显式上报。
struct BlockBackend {
    disk: BlockDisk,
    instance: u32,
    size: usize,
    refs: u8,
}

impl BlockBackend {
    fn new(instance: u32) -> Self {
        Self {
            disk: BlockDisk::new(),
            instance,
            size: 0,
            refs: 0,
        }
    }

    /// 进程内重开：换实例代次并丢弃旧打开引用；镜像字节保留。
    /// 这不是跨重启持久化，也不模拟断电。
    fn reopen(&mut self) {
        self.instance += 1;
        self.refs = 0;
    }

    fn check_object(object: BackendObjectId) -> Result<(), VfsError> {
        if object.raw() == OBJECT.raw() {
            Ok(())
        } else {
            Err(VfsError::NoEnt)
        }
    }

    fn chunk(&self, offset: usize, len: usize) -> usize {
        let within = offset % BLOCK;
        (BLOCK - within).min(len)
    }
}

impl FileBackend for BlockBackend {
    fn instance(&self) -> InstanceEpoch {
        InstanceEpoch(self.instance)
    }

    fn identity(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        Self::check_object(object)?;
        Ok(FileObjectId::new(self.instance(), object))
    }

    fn open(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        let id = self.identity(object)?;
        self.refs = self.refs.checked_add(1).ok_or(VfsError::TooManyOpen)?;
        Ok(id)
    }

    fn read(
        &mut self,
        object: FileObjectId,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        self.check_current(object)?;
        Self::check_object(object.object)?;
        let mut done = 0usize;
        while done < out.len() && offset as usize + done < self.size {
            let chunk = self.chunk(offset as usize + done, out.len() - done);
            match self
                .disk
                .read_at(offset as usize + done, &mut out[done..done + chunk])
            {
                Ok(0) => break,
                Ok(count) => {
                    done += count;
                    if count < chunk {
                        break;
                    }
                }
                // 已有进展时按契约报告短读；零进展才报错。
                Err(error) => return if done == 0 { Err(error) } else { Ok(done) },
            }
        }
        Ok(done)
    }

    fn write(&mut self, object: FileObjectId, offset: u64, data: &[u8]) -> Result<usize, VfsError> {
        self.check_current(object)?;
        Self::check_object(object.object)?;
        let mut done = 0usize;
        while done < data.len() {
            let chunk = self.chunk(offset as usize + done, data.len() - done);
            match self
                .disk
                .write_at(offset as usize + done, &data[done..done + chunk])
            {
                Ok(0) => break,
                Ok(count) => {
                    done += count;
                    if count < chunk {
                        break;
                    }
                }
                Err(error) => return if done == 0 { Err(error) } else { Ok(done) },
            }
        }
        if offset as usize + done > self.size {
            self.size = offset as usize + done;
        }
        Ok(done)
    }

    fn close(&mut self, object: FileObjectId) -> Result<(), VfsError> {
        self.check_current(object)?;
        Self::check_object(object.object)?;
        self.refs = self.refs.checked_sub(1).ok_or(VfsError::Invalid)?;
        Ok(())
    }

    fn lookup(
        &mut self,
        directory: FileObjectId,
        _name: &[u8],
    ) -> Result<Option<FileObjectId>, VfsError> {
        self.check_current(directory)?;
        Self::check_object(directory.object)?;
        // 单对象镜像没有目录项。
        Err(VfsError::NotDir)
    }

    fn truncate(&mut self, object: FileObjectId, size: u64) -> Result<(), VfsError> {
        self.check_current(object)?;
        Self::check_object(object.object)?;
        if size > CAPACITY as u64 {
            return Err(VfsError::NoSpace);
        }
        let size = size as usize;
        if size > self.size {
            self.disk.bytes[self.size..size].fill(0);
        }
        self.size = size;
        Ok(())
    }
}

fn open(backend: BlockBackend) -> (BackendFiles<BlockBackend, 4>, prima_runtime::vfs::HandleId) {
    let mut files = BackendFiles::<_, 4>::new(backend);
    let (handle, _) = files.open(OBJECT).unwrap();
    (files, handle)
}

#[test]
fn block_short_transfer_reports_partial_write_and_advances_only_written() {
    let mut backend = BlockBackend::new(1);
    backend.disk.max_transfer = 3;
    let (mut files, handle) = open(backend);

    assert_eq!(files.write(handle, b"abcdefgh"), Ok(3));
    assert_eq!(files.offset(handle), Ok(3));
    assert_eq!(&files.backend().disk.bytes()[..3], b"abc");

    // 后续写从实际游标继续：块边界把 5 字节拆成 1+3 后遇单次上限，短写为 4。
    assert_eq!(files.write(handle, b"defgh"), Ok(4));
    assert_eq!(files.offset(handle), Ok(7));
    assert_eq!(&files.backend().disk.bytes()[..7], b"abcdefg");

    assert_eq!(files.write(handle, b"h"), Ok(1));
    assert_eq!(files.offset(handle), Ok(8));
    assert_eq!(&files.backend().disk.bytes()[..8], b"abcdefgh");
}

#[test]
fn block_failure_after_progress_reports_short_write_not_error() {
    let mut backend = BlockBackend::new(1);
    backend.disk.bad_offset = Some(6);
    let (mut files, handle) = open(backend);

    // 第一块（0..4）成功；第二块触及坏偏移 → 已提交 4 字节，按契约返回 Ok(4)。
    assert_eq!(files.write(handle, b"abcdefgh"), Ok(4));
    assert_eq!(files.offset(handle), Ok(4));
    assert_eq!(&files.backend().disk.bytes()[..4], b"abcd");
    assert_eq!(&files.backend().disk.bytes()[4..8], &[0, 0, 0, 0]);
}

#[test]
fn block_failure_before_any_progress_reports_error_and_leaves_state() {
    let mut backend = BlockBackend::new(1);
    backend.disk.bad_offset = Some(0);
    let (mut files, handle) = open(backend);

    assert_eq!(files.write(handle, b"abcd"), Err(VfsError::Io));
    assert_eq!(files.offset(handle), Ok(0));
    assert_eq!(files.backend().disk.bytes(), &[0u8; CAPACITY][..]);
}

#[test]
fn block_short_read_stops_at_actual_transfer() {
    let backend = BlockBackend::new(1);
    let (mut files, handle) = open(backend);
    files.write(handle, b"abcdefgh").unwrap();
    files.seek(handle, 0).unwrap();
    files.backend_mut().disk.max_transfer = 2;

    let mut out = [0u8; 8];
    assert_eq!(files.read(handle, &mut out), Ok(2));
    assert_eq!(&out[..2], b"ab");
    assert_eq!(files.offset(handle), Ok(2));

    // 从块内偏移继续：第一个块剩 2 字节，然后新块再传 2 字节，共 4。
    assert_eq!(files.read(handle, &mut out), Ok(4));
    assert_eq!(&out[..4], b"cdef");
    assert_eq!(files.offset(handle), Ok(6));
}

#[test]
fn block_reopen_epoch_stales_old_identity_while_image_bytes_survive() {
    let backend = BlockBackend::new(1);
    // 先写入数据，再重开换代次；镜像字节与长度在进程内保留。
    let (mut files, handle) = open(backend);
    files.write(handle, b"persist").unwrap();
    let old = files.identity(handle).unwrap();
    // 身份宽度保真：超出 u32 的对象号不被截断，也不隐式映射为路径节点。
    assert_eq!(old.object.raw(), 0x1_0000_0001);
    assert!(prima_runtime::vfs::NodeId::try_from(old.object).is_err());

    files.backend_mut().reopen();
    let mut out = [0u8; 7];
    assert_eq!(files.read(handle, &mut out), Err(VfsError::Stale));
    assert_eq!(files.write(handle, b"x"), Err(VfsError::Stale));
    assert_eq!(files.identity(handle), Err(VfsError::Stale));

    // 新代次重新打开同一对象：读到旧数据；旧身份不命中。
    let (fresh, new) = files.open(OBJECT).unwrap();
    assert_ne!(new, old);
    assert_eq!(new.instance, InstanceEpoch(2));
    assert_eq!(files.read(fresh, &mut out), Ok(7));
    assert_eq!(&out, b"persist");
    files.close(fresh).unwrap();
    let _ = handle;
}
