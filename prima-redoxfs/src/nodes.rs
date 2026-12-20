//! Adapter for Prima's existing path and owner-aware OFD policies.
use super::*;
use prima_runtime::vfs::{self, DirEntry, NodeBackend, NodeId, NodeKind, Opened};

const ORPHAN: NodeId = 0xfe;
const NULL_MODE: u16 = 0x2000; // Unix character-device type; I/O is Prima policy.

#[derive(Clone, Copy)]
pub(super) struct Link {
    parent: NodeId,
    len: u8,
    name: [u8; vfs::MAX_NAME],
}

fn policy_id(inode: u32) -> Result<NodeId, VfsError> {
    let id = inode.checked_sub(1).ok_or(VfsError::NoEnt)?;
    if id == ORPHAN || id == vfs::FREE_PARENT {
        return Err(VfsError::Invalid);
    }
    Ok(id)
}

impl<D: Disk> RedoxBackend<D> {
    fn file_id(&self, id: NodeId) -> Result<FileObjectId, VfsError> {
        if !self.links.contains_key(&id) {
            return Err(VfsError::NoEnt);
        }
        let inode = id.checked_add(1).ok_or(VfsError::NoEnt)?;
        Ok(FileObjectId::new(
            self.instance,
            BackendObjectId::new(u64::from(inode)),
        ))
    }

    fn link(&mut self, inode: u32, parent: NodeId, bytes: &[u8]) -> Result<(), VfsError> {
        let id = policy_id(inode)?;
        if bytes.len() > vfs::MAX_NAME
            || self.links.len() >= vfs::MAX_NODES && !self.links.contains_key(&id)
        {
            return Err(VfsError::NoSpace);
        }
        let mut name = [0; vfs::MAX_NAME];
        name[..bytes.len()].copy_from_slice(bytes);
        self.links.insert(
            id,
            Link {
                parent,
                len: bytes.len() as u8,
                name,
            },
        );
        Ok(())
    }

    pub(super) fn index_tree(&mut self) -> Result<(), VfsError> {
        self.link(1, vfs::ROOT, &[])?;
        let mut pending = Vec::from([1u32]);
        while let Some(inode) = pending.pop() {
            let children = self.tx(|tx| {
                let mut children = Vec::new();
                tx.child_nodes(TreePtr::new(inode), &mut children)?;
                Ok(children)
            })?;
            for child in children {
                let ptr = child.node_ptr();
                let id = policy_id(ptr.id())?;
                if self.links.contains_key(&id) {
                    return Err(VfsError::Invalid);
                }
                let name = child.name().ok_or(VfsError::Invalid)?;
                self.link(ptr.id(), policy_id(inode)?, &decode_name(name)?)?;
                if self.tx(|tx| Ok(tx.read_tree(ptr)?.data().is_dir()))? {
                    pending.push(ptr.id());
                }
            }
        }
        Ok(())
    }

    pub(super) fn create_kind(
        &mut self,
        parent: FileObjectId,
        bytes: &[u8],
        mode: u16,
        content: &[u8],
    ) -> Result<FileObjectId, VfsError> {
        self.check_current(parent)?;
        // ponytail: same 32 live-node budget as the current Prima profile;
        // replace the bounded parent/name index when a larger profile is frozen.
        if self.links.len() >= vfs::MAX_NODES {
            return Err(VfsError::NoSpace);
        }
        if bytes.len() > vfs::MAX_NAME {
            return Err(VfsError::Invalid);
        }
        let ptr = pointer(parent.object)?;
        let parent_id = policy_id(ptr.id())?;
        if !self.links.contains_key(&parent_id) {
            return Err(VfsError::NoEnt);
        }
        let name = name(bytes)?;
        // DG-3-4：在创建任何节点/目录项块之前按创建域预留空间上界。
        let domain = self.charge_domain;
        let parent_before = self.blocks_of(ptr)?;
        let bound_blocks = Self::block_bound(content.len() as u64).saturating_add(2);
        let charge = self.reserve_space(domain, bound_blocks.saturating_mul(BLOCK_SIZE))?;
        let inode = match self.tx(|tx| {
            if !tx.read_tree(ptr)?.data().is_dir() {
                return Err(Error::new(error::ENOTDIR));
            }
            let node = tx.create_node(ptr, name.as_ref(), mode, 0, 0)?;
            let inode = node.ptr();
            if !content.is_empty() {
                tx.write_node(inode, 0, content, 0, 0)?;
            }
            Ok(inode.id())
        }) {
            Ok(inode) => inode,
            Err(error) => {
                self.drop_space(charge);
                return Err(error);
            }
        };
        if let Err(error) = self.link(inode, parent_id, bytes) {
            self.drop_space(charge);
            return Err(error);
        }
        let node_after = self.blocks_of(TreePtr::new(inode))?;
        let parent_after = self.blocks_of(ptr)?;
        let actual_blocks = node_after.saturating_add(parent_after.saturating_sub(parent_before));
        self.settle_space(charge, actual_blocks.saturating_mul(BLOCK_SIZE))?;
        self.owners.insert(inode, domain);
        Ok(FileObjectId::new(
            self.instance,
            BackendObjectId::new(u64::from(inode)),
        ))
    }

    fn retire_link(&mut self, inode: u32) {
        let id = inode - 1;
        if self.fs.node_usages.get(&inode).copied().unwrap_or(0) == 0 {
            self.links.remove(&id);
        } else if let Some(link) = self.links.get_mut(&id) {
            link.parent = ORPHAN;
        }
    }

    pub(super) fn reap_link(&mut self, inode: u32) {
        if self
            .links
            .get(&(inode - 1))
            .is_some_and(|link| link.parent == ORPHAN)
        {
            self.retire_link(inode);
            self.finish_release(inode);
        }
    }

    pub(super) fn remove_name(
        &mut self,
        parent: FileObjectId,
        bytes: &[u8],
        directory: bool,
    ) -> Result<(), VfsError> {
        self.check_current(parent)?;
        let ptr = pointer(parent.object)?;
        let name = name(bytes)?;
        let (inode, blocks, links) = self.tx(|tx| {
            if !tx.read_tree(ptr)?.data().is_dir() {
                return Err(Error::new(error::ENOTDIR));
            }
            let node = tx.find_node(ptr, name.as_ref())?;
            let inode = node.ptr().id();
            let tree = tx.read_tree(node.ptr())?;
            let blocks = tree.data().blocks();
            let links = tree.data().links();
            Ok((inode, blocks, links))
        })?;
        self.tx(|tx| {
            tx.remove_node(
                ptr,
                name.as_ref(),
                if directory {
                    Node::MODE_DIR
                } else {
                    Node::MODE_FILE
                },
            )?;
            Ok(())
        })?;
        if links <= 1 {
            let owner = self.owner_of(inode);
            self.release_removed(inode, blocks, owner);
        }
        self.retire_link(inode);
        Ok(())
    }

    pub(super) fn move_name(
        &mut self,
        from: FileObjectId,
        source: &[u8],
        to: FileObjectId,
        destination: &[u8],
    ) -> Result<(), VfsError> {
        self.check_current(from)?;
        self.check_current(to)?;
        if destination.len() > vfs::MAX_NAME {
            return Err(VfsError::Invalid);
        }
        let from = pointer(from.object)?;
        let to = pointer(to.object)?;
        let source = name(source)?;
        let destination_str = name(destination)?;
        let (inode, target) = self.tx(|tx| {
            if !tx.read_tree(from)?.data().is_dir() || !tx.read_tree(to)?.data().is_dir() {
                return Err(Error::new(error::ENOTDIR));
            }
            let inode = tx.find_node(from, source.as_ref())?.ptr().id();
            let target = match tx.find_node(to, destination_str.as_ref()) {
                Ok(node) => {
                    let tree = tx.read_tree(node.ptr())?;
                    if node.ptr().id() != inode {
                        Some((node.ptr().id(), tree.data().blocks(), tree.data().links()))
                    } else {
                        None
                    }
                }
                Err(err) if err.errno == error::ENOENT => None,
                Err(err) => return Err(err),
            };
            tx.rename_node(from, source.as_ref(), to, destination_str.as_ref())?;
            Ok((inode, target))
        })?;
        if let Some((target, blocks, links)) = target {
            if links <= 1 {
                let owner = self.owner_of(target);
                self.release_removed(target, blocks, owner);
            }
            self.retire_link(target);
        }
        self.link(inode, policy_id(to.id())?, destination)
    }
}

impl<D: Disk> NodeBackend for RedoxBackend<D> {
    fn instance_epoch(&self) -> Option<InstanceEpoch> {
        Some(self.instance)
    }
    fn set_charge_domain(&mut self, domain: u64) {
        self.charge_domain = domain;
    }
    fn object_id(&self, id: NodeId) -> BackendObjectId {
        BackendObjectId::new(u64::from(id) + 1)
    }
    fn read_node(&mut self, id: NodeId) -> Result<vfs::Node, VfsError> {
        let link = *self.links.get(&id).ok_or(VfsError::NoEnt)?;
        let ptr = pointer(self.file_id(id)?.object)?;
        let (mode, size) = self.tx(|tx| {
            let node = tx.read_tree(ptr)?;
            Ok((node.data().mode(), node.data().size()))
        })?;
        let kind = match mode & Node::MODE_TYPE {
            Node::MODE_FILE => NodeKind::File,
            Node::MODE_DIR => NodeKind::Directory,
            Node::MODE_SYMLINK => NodeKind::Symlink,
            NULL_MODE => NodeKind::Null,
            _ => return Err(VfsError::Invalid),
        };
        // Prima's stat contract does not expose RedoxFS directory allocation.
        let size = if matches!(kind, NodeKind::Directory | NodeKind::Null) {
            0
        } else {
            size
        };
        let refs = self.fs.node_usages.get(&ptr.id()).copied().unwrap_or(0);
        vfs::Node::snapshot(
            id,
            kind,
            link.parent,
            mode & 0o777,
            size,
            u8::try_from(refs).map_err(|_| VfsError::TooManyOpen)?,
            &link.name[..link.len as usize],
        )
    }
    fn lookup_node(&mut self, parent: NodeId, name: &[u8]) -> Result<Option<NodeId>, VfsError> {
        let parent = self.file_id(parent)?;
        FileBackend::lookup(self, parent, name)?
            .map(|file| policy_id(file.object.raw() as u32))
            .transpose()
    }
    fn create_node(
        &mut self,
        parent: NodeId,
        bytes: &[u8],
        kind: NodeKind,
        mode: u16,
        content: &[u8],
    ) -> Result<Opened, VfsError> {
        let parent = self.file_id(parent)?;
        let file = self.create_kind(
            parent,
            bytes,
            (mode & 0o777)
                | match kind {
                    NodeKind::File => Node::MODE_FILE,
                    NodeKind::Directory => Node::MODE_DIR,
                    NodeKind::Symlink => Node::MODE_SYMLINK,
                    NodeKind::Null => NULL_MODE,
                },
            content,
        )?;
        let id = policy_id(file.object.raw() as u32)?;
        let node = NodeBackend::read_node(self, id)?;
        Ok(Opened { id, node })
    }
    fn remove_node(&mut self, parent: NodeId, bytes: &[u8], id: NodeId) -> Result<(), VfsError> {
        let directory = NodeBackend::read_node(self, id)?.kind == NodeKind::Directory;
        self.remove_name(self.file_id(parent)?, bytes, directory)
    }
    fn move_node(
        &mut self,
        from: NodeId,
        source: &[u8],
        to: NodeId,
        destination: &[u8],
        _: NodeId,
    ) -> Result<(), VfsError> {
        self.move_name(self.file_id(from)?, source, self.file_id(to)?, destination)
    }
    fn set_mode(&mut self, id: NodeId, mode: u16) -> Result<(), VfsError> {
        let ptr = pointer(self.file_id(id)?.object)?;
        self.tx(|tx| {
            let mut node = tx.read_tree(ptr)?;
            let kind = node.data().mode() & Node::MODE_TYPE;
            node.data_mut().set_mode(kind | (mode & 0o777));
            tx.sync_tree(node)
        })
    }
    fn acquire(&mut self, id: NodeId) -> Result<(), VfsError> {
        let file = self.file_id(id)?;
        let ptr = pointer(file.object)?;
        if self.fs.node_usages.get(&ptr.id()).copied().unwrap_or(0) >= u64::from(u8::MAX) {
            return Err(VfsError::TooManyOpen);
        }
        FileBackend::open(self, file.object).map(|_| ())
    }
    fn release(&mut self, id: NodeId) -> Result<(), VfsError> {
        FileBackend::close(self, self.file_id(id)?)
    }
    fn read_data(
        &mut self,
        node: &vfs::Node,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, VfsError> {
        let ptr = pointer(self.file_id(node.id)?.object)?;
        match node.kind {
            NodeKind::Null => Ok(0),
            NodeKind::Directory => Err(VfsError::NotDir),
            _ => self.tx(|tx| tx.read_node(ptr, offset, out, 0, 0)),
        }
    }
    fn write_data(
        &mut self,
        node: &mut vfs::Node,
        offset: u64,
        bytes: &[u8],
    ) -> Result<usize, VfsError> {
        FileBackend::write(self, self.file_id(node.id)?, offset, bytes)
    }
    fn resize_data(&mut self, node: &mut vfs::Node, size: u64) -> Result<(), VfsError> {
        FileBackend::truncate(self, self.file_id(node.id)?, size)
    }
    fn entry_count(&mut self, id: NodeId) -> Result<usize, VfsError> {
        if NodeBackend::read_node(self, id)?.kind != NodeKind::Directory {
            return Err(VfsError::NotDir);
        }
        Ok(2 + self
            .links
            .iter()
            .filter(|(child, link)| **child != vfs::ROOT && link.parent == id)
            .count())
    }
    fn entry(&mut self, id: NodeId, index: usize) -> Result<Option<DirEntry>, VfsError> {
        let node = NodeBackend::read_node(self, id)?;
        if node.kind != NodeKind::Directory {
            return Err(VfsError::NotDir);
        }
        let (child, name) = if index == 0 {
            (id, &b"."[..])
        } else if index == 1 {
            (node.parent, &b".."[..])
        } else {
            let Some((child, link)) = self
                .links
                .iter()
                .filter(|(child, link)| **child != vfs::ROOT && link.parent == id)
                .nth(index - 2)
            else {
                return Ok(None);
            };
            let mut entry = DirEntry {
                node: *child,
                kind: NodeKind::File,
                name_len: link.len,
                name: link.name,
            };
            entry.kind = NodeBackend::read_node(self, *child)?.kind;
            return Ok(Some(entry));
        };
        let mut entry = DirEntry {
            node: child,
            kind: NodeKind::Directory,
            name_len: name.len() as u8,
            name: [0; vfs::MAX_NAME],
        };
        entry.name[..name.len()].copy_from_slice(name);
        Ok(Some(entry))
    }
    fn seek_limit(&self) -> u64 {
        self.fs.header.size()
    }
}
