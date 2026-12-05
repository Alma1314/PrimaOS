//! PVFS 对 [`FileBackend`] 的适配：把现有 RAM 镜像语义映射到中立后端接口。
//!
//! 本层是 R2 的“可替换点”：Store 继续负责路径解析、受限视图与授权，解析出 PVFS 节点号后
//! 以 [`BackendObjectId`] 调用本适配层；RedoxFS 接线时以同形状的实现替换。
//!
//! 语义与既有 `OpenFiles` 路径一致：
//!
//! - `open` 增加节点 `open_refs`，`close` 减少并在孤儿上做延迟回收；
//! - 读写沿用 `vfs` 的稀疏写、搬迁与权限后的存储检查；目录读/写与符号链接读的错误形状不变；
//! - `/dev/null` 写被丢弃并报告全长，读总是 EOF；
//! - PVFS 的存储原语是“全写或不变”，因此**不会产生部分写**；存储失败返回 `Io`，
//!   不报告完成量。多步操作（压实/搬迁）中途失败可能已改动镜像，这不属于本适配层承诺的
//!   OFD 原子性；`BackendFiles` 在错误时不会推进游标。
//!
//! 本适配层不做路径解析、不接收全局路径、不涉及持久化/flush/`fsync`。

use super::{
    self as fs, BackendObjectId, FileBackend, FileObjectId, InstanceEpoch, MAX_NODES, NodeId,
    NodeKind, Storage, VfsError,
};

/// 以一段 [`Storage`] 为镜像的 PVFS 后端，绑定一个实例代次。
pub struct PvfsBackend<S: Storage> {
    storage: S,
    instance: InstanceEpoch,
}

impl<S: Storage> PvfsBackend<S> {
    /// 包装已格式化/已挂载的存储；调用方负责发布匹配的实例代次。
    pub fn new(storage: S, instance: InstanceEpoch) -> Self {
        Self { storage, instance }
    }

    /// 挂载（空存储自动格式化）并绑定代次；与 `vfs::mount` 的边界一致。
    pub fn mount(mut storage: S, instance: InstanceEpoch) -> Result<Self, VfsError> {
        fs::mount(&mut storage)?;
        Ok(Self { storage, instance })
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    pub fn epoch(&self) -> InstanceEpoch {
        self.instance
    }

    /// 发布新的实例代次（重挂/重开）。既有 OFD 身份随即成为旧实例引用；调用方
    /// 随后应 `recover_open_files` 清理镜像内旧引用。与 `OpenFiles::bind_instance` 一致。
    pub fn bind_instance(&mut self, instance: InstanceEpoch) {
        self.instance = instance;
    }

    /// PVFS 槽范围检查：类型能装下不等于槽表里有该对象；越界一律 `NoEnt`，
    /// 不截断、不回落到其他节点。
    fn node(object: BackendObjectId) -> Result<NodeId, VfsError> {
        if object.raw() < MAX_NODES as u64 {
            Ok(object.raw() as NodeId)
        } else {
            Err(VfsError::NoEnt)
        }
    }
}

impl<S: Storage> FileBackend for PvfsBackend<S> {
    fn instance(&self) -> InstanceEpoch {
        self.instance
    }

    fn identity(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        let node = Self::node(object)?;
        // metadata 对已回收槽返回 NoEnt，与现有对象查询一致。
        fs::metadata(&mut self.storage, node)?;
        Ok(FileObjectId::new(self.instance, object))
    }

    fn open(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        let id = Self::node(object)?;
        let mut node = fs::read_node(&mut self.storage, id)?;
        if fs::is_free(&node) {
            return Err(VfsError::NoEnt);
        }
        // 与 OpenFiles::open 相同：引用计数饱和上报 TooManyOpen，失败不改节点。
        node.open_refs = node.open_refs.checked_add(1).ok_or(VfsError::TooManyOpen)?;
        fs::write_node(&mut self.storage, id, &node)?;
        Ok(FileObjectId::new(self.instance, object))
    }

    fn read(
        &mut self,
        object: FileObjectId,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        self.check_current(object)?;
        let node = fs::read_node(&mut self.storage, Self::node(object.object)?)?;
        // 与 OpenFiles::read 一致：目录 fd 的 read 是错误句柄，不是 NotDir。
        if node.kind == NodeKind::Directory {
            return Err(VfsError::BadHandle);
        }
        fs::read(&mut self.storage, &node, offset, out)
    }

    fn write(&mut self, object: FileObjectId, offset: u64, data: &[u8]) -> Result<usize, VfsError> {
        self.check_current(object)?;
        let id = Self::node(object.object)?;
        let mut node = fs::read_node(&mut self.storage, id)?;
        // 与 OpenFiles::write 一致：目录 fd 的 write 是错误句柄。
        if node.kind == NodeKind::Directory {
            return Err(VfsError::BadHandle);
        }
        // OpenFiles 对 /dev/null 的写在到达 fs::write 前被丢弃并报告全长。
        if node.kind == NodeKind::Null {
            return Ok(data.len());
        }
        fs::write(&mut self.storage, id, &mut node, offset, data)
    }

    fn close(&mut self, object: FileObjectId) -> Result<(), VfsError> {
        self.check_current(object)?;
        let id = Self::node(object.object)?;
        let mut node = fs::read_node(&mut self.storage, id)?;
        node.open_refs = node.open_refs.checked_sub(1).ok_or(VfsError::Invalid)?;
        if node.parent == fs::ORPHAN_PARENT && node.open_refs == 0 {
            node.parent = fs::FREE_PARENT;
            node.size = 0;
            node.data = 0;
        }
        fs::write_node(&mut self.storage, id, &node)
    }

    fn lookup(
        &mut self,
        directory: FileObjectId,
        name: &[u8],
    ) -> Result<Option<FileObjectId>, VfsError> {
        self.check_current(directory)?;
        let id = Self::node(directory.object)?;
        // metadata 对已回收槽返回 NoEnt；名字与父类型由 vfs::lookup 校验。
        let parent = fs::metadata(&mut self.storage, id)?;
        if parent.kind != NodeKind::Directory {
            return Err(VfsError::NotDir);
        }
        let found = fs::lookup(&mut self.storage, id, name)?;
        Ok(found.map(|node| FileObjectId::new(self.instance, BackendObjectId::from(node))))
    }

    fn truncate(&mut self, object: FileObjectId, size: u64) -> Result<(), VfsError> {
        self.check_current(object)?;
        let id = Self::node(object.object)?;
        let mut node = fs::read_node(&mut self.storage, id)?;
        // resize 支持增长补零与缩小；非普通文件 Invalid，容量不足 NoSpace。
        fs::resize(&mut self.storage, id, &mut node, size)
    }
}
