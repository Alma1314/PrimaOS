//! Prima file backend over the pinned RedoxFS v8 core.
//! Path authorization and OFD ownership belong to the caller. No implicit mkfs.
#![no_std]

extern crate alloc;
pub mod guest;
pub mod heap;
pub mod memory;
mod nodes;
pub mod remote;
#[cfg(all(feature = "host", not(target_os = "none")))]
#[doc(hidden)]
pub mod test_support;

use alloc::{borrow::Cow, collections::BTreeMap, string::String, vec::Vec};
use prima_runtime::device::{KERNEL_DOMAIN, SpaceCharge, SpaceQuota, SpaceQuotaLimits};
use prima_runtime::vfs::{BackendObjectId, FileBackend, FileObjectId, InstanceEpoch, VfsError};
use redoxfs::Transaction;
pub use redoxfs::{BLOCK_SIZE, Disk, FileSystem, Header, Node, TreePtr, VERSION};
use syscall::error::{self, Error};

/// Prima's byte-name and virtual-device profile inside upstream format v8.
/// Stored in the first eight bytes of the checksummed header padding.
pub const PROFILE_MAGIC: &[u8; 8] = b"PRIMAv1\0";
const _: () = assert!(core::mem::offset_of!(Header, padding) == 3168);

pub struct RedoxBackend<D: Disk> {
    fs: FileSystem<ExactDisk<D>>,
    instance: InstanceEpoch,
    failed: bool,
    links: BTreeMap<u32, nodes::Link>,
    /// DG-3-4：已分配块空间的按域配额；默认禁用，启用后由下方路径维护。
    space: SpaceQuota,
    /// 当前操作请求域（新建对象归属快照来源；0 为内核/控制域）。
    charge_domain: u64,
    /// 对象创建时的归属域快照（inode → domain）；既有对象缺省归内核域。
    owners: BTreeMap<u32, u64>,
    /// 已 unlink 但仍被打开引用的对象：blocks/owner 待最后 close 回收时退费。
    pending_release: BTreeMap<u32, (u64, u64)>,
}

// Upstream call sites do not consistently check short transfers. Reject them
// centrally, including arithmetic overflow and access beyond the fixed image.
struct ExactDisk<D> {
    disk: D,
    size: u64,
}
impl<D: Disk> ExactDisk<D> {
    fn new(mut disk: D) -> Result<Self, VfsError> {
        let size = disk.size().map_err(map_error)?;
        if size < (redoxfs::HEADER_RING + 4) * BLOCK_SIZE || !size.is_multiple_of(BLOCK_SIZE) {
            return Err(VfsError::Unformatted);
        }
        Ok(Self { disk, size })
    }
    fn check(&self, block: u64, len: usize) -> syscall::Result<()> {
        if block
            .checked_mul(BLOCK_SIZE)
            .and_then(|n| n.checked_add(len as u64))
            .is_none_or(|end| end > self.size)
        {
            return Err(Error::new(error::EIO));
        }
        Ok(())
    }
}
impl<D: Disk> Disk for ExactDisk<D> {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> syscall::Result<usize> {
        self.check(block, out.len())?;
        // Safety: forward the Disk contract after validating the image range.
        let count = unsafe { self.disk.read_at(block, out)? };
        if count != out.len() {
            return Err(Error::new(error::EIO));
        }
        Ok(count)
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> syscall::Result<usize> {
        self.check(block, data.len())?;
        // Safety: same bounded image contract as read_at. A short/error write
        // is uncertain; the owning instance is poisoned rather than retried.
        let count = unsafe { self.disk.write_at(block, data)? };
        if count != data.len() {
            return Err(Error::new(error::EIO));
        }
        Ok(count)
    }
    fn sync(&mut self) -> syscall::Result<()> {
        self.disk.sync()
    }
    fn size(&mut self) -> syscall::Result<u64> {
        Ok(self.size)
    }
}

fn map_error(error: Error) -> VfsError {
    match error.errno {
        error::ENOENT => VfsError::NoEnt,
        error::ENOTDIR => VfsError::NotDir,
        error::EISDIR => VfsError::BadHandle,
        error::EACCES | error::EPERM => VfsError::Access,
        error::EEXIST => VfsError::Exist,
        error::ENOSPC => VfsError::NoSpace,
        error::EINVAL => VfsError::Invalid,
        _ => VfsError::Io,
    }
}

fn pointer(object: BackendObjectId) -> Result<TreePtr<Node>, VfsError> {
    // The pinned v8 TreePtr is u32, despite the neutral identity being u64.
    let id = u32::try_from(object.raw()).map_err(|_| VfsError::NoEnt)?;
    if id == 0 {
        return Err(VfsError::NoEnt);
    }
    Ok(TreePtr::new(id))
}

fn name(bytes: &[u8]) -> Result<Cow<'_, str>, VfsError> {
    if bytes.is_empty()
        || bytes.len() > prima_runtime::vfs::MAX_NAME
        || bytes.contains(&0)
        || bytes.contains(&b'/')
        || bytes == b"."
        || bytes == b".."
    {
        return Err(VfsError::Invalid);
    }
    let plain = |byte: u8| (b' '..=b'~').contains(&byte) && byte != b'%' && byte != b':';
    if bytes.iter().all(|byte| plain(*byte)) {
        return core::str::from_utf8(bytes)
            .map(Cow::Borrowed)
            .map_err(|_| VfsError::Invalid);
    }
    // RedoxFS's API uses UTF-8 and forbids ':'. Encode bytes bijectively so
    // Prima retains its byte-name contract; literal '%' is escaped as well.
    let mut encoded = String::with_capacity(bytes.len() * 3);
    for &byte in bytes {
        if plain(byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(b"0123456789ABCDEF"[usize::from(byte >> 4)]));
            encoded.push(char::from(b"0123456789ABCDEF"[usize::from(byte & 15)]));
        }
    }
    Ok(Cow::Owned(encoded))
}

fn decode_name(encoded: &str) -> Result<Vec<u8>, VfsError> {
    let mut bytes = Vec::new();
    let mut source = encoded.as_bytes().iter().copied();
    while let Some(byte) = source.next() {
        let byte = if byte == b'%' {
            let hi = source
                .next()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or(VfsError::Invalid)?;
            let lo = source
                .next()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or(VfsError::Invalid)?;
            (hi * 16 + lo) as u8
        } else {
            byte
        };
        if bytes.len() >= prima_runtime::vfs::MAX_NAME {
            return Err(VfsError::Invalid);
        }
        bytes.push(byte);
    }
    // Reject alternate spellings, overlong names, slash/NUL and reserved dots.
    if name(&bytes)?.as_ref() != encoded {
        return Err(VfsError::Invalid);
    }
    Ok(bytes)
}

/// Read-only validation of the raw v8 header ring, shared by mounting and CLI.
/// This does not validate the complete allocator or file tree.
pub fn inspect_headers<D: Disk>(disk: &mut D) -> Result<Header, VfsError> {
    let size = disk.size().map_err(map_error)?;
    if size < (redoxfs::HEADER_RING + 4) * BLOCK_SIZE || !size.is_multiple_of(BLOCK_SIZE) {
        return Err(VfsError::Unformatted);
    }
    let mut newest: Option<Header> = None;
    for slot in 0..redoxfs::HEADER_RING {
        let mut header = Header::default();
        // Safety: the fixed ring is within the validated image capacity.
        let count = unsafe { disk.read_at(slot, &mut header) }.map_err(map_error)?;
        if count != BLOCK_SIZE as usize {
            return Err(VfsError::Io);
        }
        if &header.signature == redoxfs::SIGNATURE && header.version.to_ne() != VERSION {
            return Err(VfsError::Unformatted);
        }
        if !header.valid() {
            continue;
        }
        if header.generation() % redoxfs::HEADER_RING != slot
            || header.size() != size
            || header.encrypted()
        {
            return Err(VfsError::Unformatted);
        }
        if let Some(previous) = newest {
            if previous.uuid() != header.uuid() {
                return Err(VfsError::Unformatted);
            }
            if previous.generation() >= header.generation() {
                continue;
            }
        }
        newest = Some(header);
    }
    newest.ok_or(VfsError::Unformatted)
}

impl<D: Disk> RedoxBackend<D> {
    #[cfg(feature = "fault-probe")]
    pub fn disk_mut_for_probe(&mut self) -> &mut D {
        &mut self.fs.disk.disk
    }

    pub fn disk(&self) -> &D {
        &self.fs.disk.disk
    }

    /// Consume a stopped instance before reopening its disk with a fresh epoch.
    /// The caller must discard all of its old OFDs.
    pub fn into_disk(self) -> D {
        self.fs.disk.disk
    }

    /// Open an existing raw v8 volume at block zero. Never creates a filesystem.
    /// The caller must supply a fresh epoch and a bounded, exact-transfer Disk.
    pub fn open(disk: D, instance: InstanceEpoch) -> Result<Self, VfsError> {
        let mut disk = ExactDisk::new(disk)?;
        let header = inspect_headers(&mut disk)?;
        if &header.padding[..PROFILE_MAGIC.len()] != PROFILE_MAGIC {
            return Err(VfsError::Unformatted);
        }
        // Upstream needs a valid starting slot. A torn slot zero must not hide
        // later valid commits, nor may an unknown format fall back to an old one.
        let slot = header.generation() % redoxfs::HEADER_RING;
        let fs = FileSystem::open(disk, None, Some(slot), true).map_err(map_error)?;
        let mut backend = Self {
            fs,
            instance,
            failed: false,
            links: BTreeMap::new(),
            space: SpaceQuota::disabled(),
            charge_domain: KERNEL_DOMAIN,
            owners: BTreeMap::new(),
            pending_release: BTreeMap::new(),
        };
        backend.index_tree()?;
        Ok(backend)
    }

    /// Explicit host-only formatting; firmware/user services must load an image.
    #[cfg(all(feature = "host", not(target_os = "none")))]
    pub fn create(disk: D, instance: InstanceEpoch) -> Result<Self, VfsError> {
        let mut fs = FileSystem::create(ExactDisk::new(disk)?, None, 0, 0).map_err(map_error)?;
        fs.tx(|tx| {
            tx.header.padding[..PROFILE_MAGIC.len()].copy_from_slice(PROFILE_MAGIC);
            tx.header_changed = true;
            Ok(())
        })
        .map_err(map_error)?;
        let mut backend = Self {
            fs,
            instance,
            failed: false,
            links: BTreeMap::new(),
            space: SpaceQuota::disabled(),
            charge_domain: KERNEL_DOMAIN,
            owners: BTreeMap::new(),
            pending_release: BTreeMap::new(),
        };
        backend.index_tree()?;
        Ok(backend)
    }

    pub fn root(&self) -> FileObjectId {
        FileObjectId::new(self.instance, BackendObjectId::new(1))
    }

    /// DG-3-4：启用已分配块空间配额，并把当前已有对象的块作为内核域基线入账。
    pub fn enable_space_quota(&mut self, limits: SpaceQuotaLimits) -> Result<(), VfsError> {
        if self.space.is_enabled() {
            return Ok(());
        }
        self.space = SpaceQuota::with_limits(limits);
        let inodes: Vec<u32> = self.links.keys().map(|id| id + 1).collect();
        let mut baseline = 0u64;
        for inode in inodes {
            let ptr: TreePtr<Node> = TreePtr::new(inode);
            let blocks = self.tx(|tx| Ok(tx.read_tree(ptr)?.data().blocks()))?;
            baseline = baseline
                .checked_add(blocks.saturating_mul(BLOCK_SIZE))
                .ok_or(VfsError::NoSpace)?;
        }
        if baseline != 0 {
            self.space
                .add_committed(KERNEL_DOMAIN, baseline)
                .map_err(|_| VfsError::NoSpace)?;
        }
        Ok(())
    }

    /// 当前空间配额账本（只读检查/宿主测试）。
    pub fn space_quota(&self) -> &SpaceQuota {
        &self.space
    }

    /// 设置后续新建对象的归属域（服务层按认证 Process 的能力空间设置）。
    pub fn set_charge_domain(&mut self, domain: u64) {
        self.charge_domain = domain;
    }

    fn owner_of(&self, inode: u32) -> u64 {
        self.owners.get(&inode).copied().unwrap_or(KERNEL_DOMAIN)
    }

    fn reserve_space(&mut self, domain: u64, bytes: u64) -> Result<SpaceCharge, VfsError> {
        if !self.space.is_enabled() || bytes == 0 {
            return Ok(SpaceCharge::inactive());
        }
        self.space
            .reserve(domain, bytes)
            .map_err(|_| VfsError::NoSpace)
    }

    fn settle_space(&mut self, charge: SpaceCharge, actual_bytes: u64) -> Result<(), VfsError> {
        if !charge.is_active() {
            return Ok(());
        }
        if self.space.commit(charge, actual_bytes).is_err() {
            // 预留上界不足属于实现缺陷；毒化实例，避免在账目不一致时继续。
            self.failed = true;
            return Err(VfsError::Io);
        }
        Ok(())
    }

    fn drop_space(&mut self, charge: SpaceCharge) {
        let _ = self.space.abort(charge);
    }

    fn blocks_of(&mut self, ptr: TreePtr<Node>) -> Result<u64, VfsError> {
        self.tx(|tx| Ok(tx.read_tree(ptr)?.data().blocks()))
    }

    /// 文件增长到 `new_end` 的保守块上界（含节点/记录元数据）。返回总块数。
    fn block_bound(new_end: u64) -> u64 {
        let data_blocks = new_end.div_ceil(BLOCK_SIZE);
        2 + data_blocks.saturating_mul(2) + new_end.div_ceil(BLOCK_SIZE * 64)
    }

    /// 记录一个被删除名字的对象：无打开引用则立即回收配额；仍被打开则待 close 回收。
    fn release_removed(&mut self, inode: u32, blocks: u64, owner: u64) {
        let bytes = blocks.saturating_mul(BLOCK_SIZE);
        let usages = self.fs.node_usages.get(&inode).copied().unwrap_or(0);
        if usages == 0 {
            self.space.free(owner, bytes);
            self.owners.remove(&inode);
            self.pending_release.remove(&inode);
        } else {
            self.pending_release.insert(inode, (owner, blocks));
        }
    }

    fn finish_release(&mut self, inode: u32) {
        if let Some((owner, blocks)) = self.pending_release.remove(&inode) {
            self.space.free(owner, blocks.saturating_mul(BLOCK_SIZE));
        }
        self.owners.remove(&inode);
    }

    /// Persist prior successful operations; an uncertain barrier poisons this instance.
    pub fn sync(&mut self) -> Result<(), VfsError> {
        if self.failed {
            return Err(VfsError::Io);
        }
        if let Err(error) = self.fs.disk.sync() {
            self.failed = true;
            return Err(map_error(error));
        }
        Ok(())
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    fn tx<T>(
        &mut self,
        operation: impl FnOnce(&mut Transaction<ExactDisk<D>>) -> syscall::Result<T>,
    ) -> Result<T, VfsError> {
        if self.failed {
            return Err(VfsError::Io);
        }
        let result = self.fs.tx(operation).map_err(map_error);
        // Upstream open/close notifications mutate non-transactional memory.
        // After I/O or allocation failure no operation may retry on this instance.
        if matches!(result, Err(VfsError::Io | VfsError::NoSpace)) {
            self.failed = true;
        }
        result
    }

    pub fn create_file(
        &mut self,
        parent: FileObjectId,
        bytes: &[u8],
        mode: u16,
    ) -> Result<FileObjectId, VfsError> {
        self.check_current(parent)?;
        self.create_kind(parent, bytes, Node::MODE_FILE | (mode & 0o777), &[])
    }

    pub fn unlink_file(&mut self, parent: FileObjectId, bytes: &[u8]) -> Result<(), VfsError> {
        self.remove_name(parent, bytes, false)
    }

    pub fn rename(
        &mut self,
        from: FileObjectId,
        source: &[u8],
        to: FileObjectId,
        destination: &[u8],
    ) -> Result<(), VfsError> {
        self.move_name(from, source, to, destination)
    }

    pub fn size(&mut self, object: FileObjectId) -> Result<u64, VfsError> {
        self.check_current(object)?;
        let ptr = pointer(object.object)?;
        self.tx(|tx| Ok(tx.read_tree(ptr)?.data().size()))
    }
}

impl<D: Disk> FileBackend for RedoxBackend<D> {
    fn instance(&self) -> InstanceEpoch {
        self.instance
    }

    fn identity(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        let ptr = pointer(object)?;
        self.tx(|tx| tx.read_tree(ptr).map(|_| ()))?;
        Ok(FileObjectId::new(self.instance, object))
    }

    fn open(&mut self, object: BackendObjectId) -> Result<FileObjectId, VfsError> {
        let ptr = pointer(object)?;
        if self.fs.node_usages.get(&ptr.id()).copied().unwrap_or(0) >= u64::from(u8::MAX) {
            return Err(VfsError::TooManyOpen);
        }
        self.tx(|tx| {
            tx.read_tree(ptr)?;
            tx.on_open_node(ptr)
        })?;
        Ok(FileObjectId::new(self.instance, object))
    }

    fn read(
        &mut self,
        object: FileObjectId,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        self.check_current(object)?;
        let ptr = pointer(object.object)?;
        self.tx(|tx| {
            let node = tx.read_tree(ptr)?;
            if node.data().is_dir() {
                return Err(Error::new(error::EISDIR));
            }
            if !node.data().is_file() {
                return Err(Error::new(error::EINVAL));
            }
            tx.read_node(ptr, offset, out, 0, 0)
        })
    }

    fn write(&mut self, object: FileObjectId, offset: u64, data: &[u8]) -> Result<usize, VfsError> {
        self.check_current(object)?;
        let ptr = pointer(object.object)?;
        if offset.checked_add(data.len() as u64).is_none() {
            return Err(VfsError::Invalid);
        }
        if !data.is_empty() && offset + data.len() as u64 > self.fs.header.size() {
            return Err(VfsError::NoSpace);
        }
        if data.is_empty() {
            return self.tx(|tx| {
                let node = tx.read_tree(ptr)?;
                if node.data().is_dir() {
                    return Err(Error::new(error::EISDIR));
                }
                if !node.data().is_file() {
                    return Err(Error::new(error::ENOTDIR));
                }
                Ok(0)
            });
        }
        // DG-3-4：按对象创建域在写入前预留最大块增长，完成后只结算实际增长。
        let inode = ptr.id();
        let owner = self.owner_of(inode);
        let old_blocks = self.blocks_of(ptr)?;
        let new_end = offset + data.len() as u64;
        let bound = Self::block_bound(new_end).saturating_sub(old_blocks);
        let charge = self.reserve_space(owner, bound.saturating_mul(BLOCK_SIZE))?;
        let written = match self.tx(|tx| {
            let node = tx.read_tree(ptr)?;
            if node.data().is_dir() {
                return Err(Error::new(error::EISDIR));
            }
            if !node.data().is_file() {
                return Err(Error::new(error::ENOTDIR));
            }
            tx.write_node(ptr, offset, data, 0, 0)
        }) {
            Ok(count) => count,
            Err(error) => {
                self.drop_space(charge);
                return Err(error);
            }
        };
        let new_blocks = self.blocks_of(ptr)?;
        let grown = new_blocks.saturating_sub(old_blocks);
        self.settle_space(charge, grown.saturating_mul(BLOCK_SIZE))?;
        Ok(written)
    }

    fn close(&mut self, object: FileObjectId) -> Result<(), VfsError> {
        self.check_current(object)?;
        let ptr = pointer(object.object)?;
        self.tx(|tx| tx.on_close_node(ptr))?;
        self.reap_link(ptr.id());
        Ok(())
    }

    fn lookup(
        &mut self,
        directory: FileObjectId,
        bytes: &[u8],
    ) -> Result<Option<FileObjectId>, VfsError> {
        self.check_current(directory)?;
        let parent = pointer(directory.object)?;
        let name = name(bytes)?;
        let result = self.tx(|tx| {
            if !tx.read_tree(parent)?.data().is_dir() {
                return Err(Error::new(error::ENOTDIR));
            }
            tx.find_node(parent, name.as_ref())
                .map(|node| node.ptr().id())
        });
        match result {
            Ok(id) => Ok(Some(FileObjectId::new(
                self.instance,
                BackendObjectId::new(u64::from(id)),
            ))),
            Err(VfsError::NoEnt) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn truncate(&mut self, object: FileObjectId, size: u64) -> Result<(), VfsError> {
        self.check_current(object)?;
        // The bounded Prima profile uses the volume size as its logical offset
        // budget too. Reject oversized growth before upstream allocation/loops.
        if size > self.fs.header.size() {
            return Err(VfsError::NoSpace);
        }
        let ptr = pointer(object.object)?;
        let inode = ptr.id();
        let owner = self.owner_of(inode);
        let (old_size, old_blocks) = self.tx(|tx| {
            let node = tx.read_tree(ptr)?;
            if node.data().mode() & Node::MODE_TYPE != Node::MODE_FILE {
                return Err(Error::new(error::EINVAL));
            }
            Ok((node.data().size(), node.data().blocks()))
        })?;
        let charge = if size > old_size {
            let bound = Self::block_bound(size).saturating_sub(old_blocks);
            self.reserve_space(owner, bound.saturating_mul(BLOCK_SIZE))?
        } else {
            SpaceCharge::inactive()
        };
        if let Err(error) = self.tx(|tx| {
            if tx.read_tree(ptr)?.data().mode() & Node::MODE_TYPE != Node::MODE_FILE {
                return Err(Error::new(error::EINVAL));
            }
            tx.truncate_node(ptr, size, 0, 0)
        }) {
            self.drop_space(charge);
            return Err(error);
        }
        let new_blocks = self.blocks_of(ptr)?;
        if size >= old_size {
            let grown = new_blocks.saturating_sub(old_blocks);
            self.settle_space(charge, grown.saturating_mul(BLOCK_SIZE))?;
        } else {
            let shrunk = old_blocks.saturating_sub(new_blocks);
            if shrunk != 0 {
                self.space.free(owner, shrunk.saturating_mul(BLOCK_SIZE));
            }
        }
        Ok(())
    }
}
