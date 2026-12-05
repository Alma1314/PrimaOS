//! DG-4：最小文件后端接口与参考 OFD 适配层。
//!
//! 本模块只冻结**文件数据路径**的最小操作集：打开/读/写/关闭、对象身份与实例代次。
//! 它不是通用文件系统插件层：路径解析、受限视图、lookup/create/unlink/readdir 仍留在
//! `vfs`/Store；RedoxFS 接线（R2）时再按 DG-4-0 的操作表扩展，避免对只有一个实现的
//! 操作预建抽象。
//!
//! 语义冻结（与 [DG-4-0](../../../docs/superpowers/specs/2026-12-03-dg4-file-objects.md) 一致）：
//!
//! - **显式长度**：`read`/`write` 返回实际完成的字节数，`0` 表示无进展；允许短读/短写。
//! - **失败不伪报成功**：返回 `Err` 时不得同时报告完成量；若已提交部分字节，必须返回
//!   `Ok(n)` 显式短写。调用方在 `Err` 时不得推进游标或声明数据已写入。
//! - **身份**：后端对象号（如 RedoxFS inode）只在实例内有意义，不是授权凭据；
//!   所有对象操作先比对实例代次，旧代次一律 [`VfsError::Stale`]，不得按数值相同命中。
//! - **寿命**：`open` 取得一个后端打开引用，必须由 `close` 释放；`identity` 只查询身份，
//!   不取得引用。`unlink` 后旧对象保留到最后 `close` 由后端负责。
//! - **持久化边界**：本接口不定义 flush/FUA/`fsync`、块提交顺序或断电一致性；
//!   这些由 FS-R3/DRV-4 冻结。返回的完成量只表示实例内可见，不外推为已持久化。

use super::{BackendObjectId, FileObjectId, HandleId, InstanceEpoch, VfsError};

/// 最小、与 OS ABI 无关的文件后端。
///
/// 实现者负责把自身错误映射到中立的 [`VfsError`]；personality 再把 `VfsError`
/// 映射到 errno/NTSTATUS。实现不得把后端对象号当作授权凭据。
pub trait FileBackend {
    /// 当前实例代次；同一后端实例生命周期内稳定，重开/重挂必须换新值。
    fn instance(&self) -> InstanceEpoch;

    /// 查询对象身份，不取得打开引用；对象不属于本实例时返回 [`VfsError::Stale`]。
    fn identity(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError>;

    /// 打开对象，取得一个后端引用并返回其身份。失败不得留下已打开的引用。
    fn open(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError>;

    /// 读至多 `out.len()` 字节；返回实际拷贝的字节数（短读合法，`0` 为 EOF/无进展）。
    /// 返回值不得超过 `out.len()`，也不得把未拷贝的字节计为完成。
    ///
    /// 目录对象在 OFD 路径上不可读：实现按服务语义返回 [`VfsError::BadHandle`]。
    fn read(
        &mut self,
        object: FileObjectId,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, VfsError>;

    /// 写至多 `data.len()` 字节；返回实际写入的字节数（短写合法）。
    /// 若只写入一部分，必须返回 `Ok(n)` 而不是 `Err`；返回 `Err` 表示没有可报告的完成量。
    ///
    /// 目录对象在 OFD 路径上不可读写：实现按服务语义返回 [`VfsError::BadHandle`]，
    /// 与 `OpenFiles` 的错误一致。
    fn write(&mut self, object: FileObjectId, offset: u64, data: &[u8]) -> Result<usize, VfsError>;

    /// 释放一个由 [`FileBackend::open`] 取得的引用。
    /// 旧实例代次的引用返回 [`VfsError::Stale`]；调用方只释放本地槽位、不触碰新实例。
    fn close(&mut self, object: FileObjectId) -> Result<(), VfsError>;

    /// 在目录对象内按单个名字查找，返回目标身份；不存在返回 `Ok(None)`。
    ///
    /// 只做名字→对象解析：父不是目录 → `NotDir`，名字为空/超限 → `Invalid`，
    /// 旧代次 → `Stale`。受限视图、根与授权仍由 Store 检查；后端不接收全局路径，
    /// 也不因数值相同建立授权。
    fn lookup(
        &mut self,
        directory: FileObjectId,
        name: &[u8],
    ) -> Result<Option<FileObjectId>, VfsError>;

    /// 把普通文件设为精确长度：缩小截断、增长补零，不改变调用方 OFD 游标。
    /// 访问权限由调用方按打开时授予的 access 检查；非普通文件 → `Invalid`，
    /// 容量不足 → `NoSpace`。失败不得声明成功，也不返回部分完成量。
    fn truncate(&mut self, object: FileObjectId, size: u64) -> Result<(), VfsError>;

    /// 对象操作前的实例代次守卫；实现应以此拒绝旧代次引用。
    fn check_current(&self, object: FileObjectId) -> Result<(), VfsError> {
        if object.is_stale(self.instance()) {
            Err(VfsError::Stale)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BackendOfd {
    object: FileObjectId,
    offset: u64,
}

/// 一个很小的 OFD 表，用来在 host 上见证后端接口语义，并作为 R2 接线的参考形状。
///
/// 它**不**包含 owner/能力空间策略（那是服务层 `OpenFiles` 的职责），只负责：
/// 每个 OFD 独立游标；操作前校验实例代次；短读/短写按实际完成量推进游标；
/// 后端报错时游标与槽位都不前移；旧代次 `close` 只释放槽位。
pub struct BackendFiles<B: FileBackend, const N: usize> {
    backend: B,
    files: [Option<BackendOfd>; N],
}

impl<B: FileBackend, const N: usize> BackendFiles<B, N> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            files: [None; N],
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// 取回后端（例如换实例代次后重建适配层）。
    ///
    /// 只有所有 OFD 都已关闭才返回 `Ok`；仍有打开项时原样退回本表（`Err(self)`），
    /// 避免静默丢弃后端引用。调用方可先 `close` 再重试。
    pub fn into_backend(self) -> Result<B, Self> {
        if self.files.iter().all(Option::is_none) {
            Ok(self.backend)
        } else {
            Err(self)
        }
    }

    pub fn len(&self) -> usize {
        self.files.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn ofd(&self, handle: HandleId) -> Result<&BackendOfd, VfsError> {
        let file = self
            .files
            .get(handle.0)
            .and_then(Option::as_ref)
            .ok_or(VfsError::BadHandle)?;
        if file.object.is_stale(self.backend.instance()) {
            return Err(VfsError::Stale);
        }
        Ok(file)
    }

    /// 预留槽位后再调用后端 open；表满时没有后端副作用。
    pub fn open(&mut self, object: BackendObjectId) -> Result<(HandleId, FileObjectId), VfsError> {
        let slot = self
            .files
            .iter()
            .position(Option::is_none)
            .ok_or(VfsError::TooManyOpen)?;
        let id = self.backend.open(object)?;
        self.files[slot] = Some(BackendOfd {
            object: id,
            offset: 0,
        });
        Ok((HandleId(slot), id))
    }

    /// OFD 记录的对象身份；旧代次返回 [`VfsError::Stale`]。
    pub fn identity(&self, handle: HandleId) -> Result<FileObjectId, VfsError> {
        self.ofd(handle).map(|file| file.object)
    }

    pub fn offset(&self, handle: HandleId) -> Result<u64, VfsError> {
        self.ofd(handle).map(|file| file.offset)
    }

    /// 设置绝对游标；旧代次返回 `Stale`。不访问后端。
    pub fn seek(&mut self, handle: HandleId, offset: u64) -> Result<u64, VfsError> {
        self.ofd(handle)?;
        if let Some(slot) = self.files.get_mut(handle.0).and_then(Option::as_mut) {
            slot.offset = offset;
        }
        Ok(offset)
    }

    /// 短读只推进实际字节；后端报错或违反长度契约时不推进。
    pub fn read(&mut self, handle: HandleId, out: &mut [u8]) -> Result<usize, VfsError> {
        let file = *self.ofd(handle)?;
        let count = self.backend.read(file.object, file.offset, out)?;
        if count > out.len() {
            return Err(VfsError::Io);
        }
        if let Some(slot) = self.files.get_mut(handle.0).and_then(Option::as_mut) {
            slot.offset += count as u64;
        }
        Ok(count)
    }

    /// 短写只按实际完成量推进游标；后端报错时不推进、不报告完成。
    pub fn write(&mut self, handle: HandleId, data: &[u8]) -> Result<usize, VfsError> {
        let file = *self.ofd(handle)?;
        let count = self.backend.write(file.object, file.offset, data)?;
        if count > data.len() {
            return Err(VfsError::Io);
        }
        if let Some(slot) = self.files.get_mut(handle.0).and_then(Option::as_mut) {
            slot.offset += count as u64;
        }
        Ok(count)
    }

    /// 按打开时授予的 access 语义调整长度；不改变 OFD 游标。
    /// 老代次返回 `Stale`；后端失败不声明成功。
    pub fn truncate(&mut self, handle: HandleId, size: u64) -> Result<(), VfsError> {
        let file = *self.ofd(handle)?;
        self.backend.truncate(file.object, size)
    }

    /// 成功关闭后释放槽位；后端失败保留槽位供重试。旧代次只释放槽位。
    pub fn close(&mut self, handle: HandleId) -> Result<(), VfsError> {
        let Some(file) = self.files.get(handle.0).and_then(|slot| *slot) else {
            return Err(VfsError::BadHandle);
        };
        if file.object.is_stale(self.backend.instance()) {
            self.files[handle.0] = None;
            return Ok(());
        }
        self.backend.close(file.object)?;
        self.files[handle.0] = None;
        Ok(())
    }
}
