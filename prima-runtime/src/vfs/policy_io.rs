//! Storage-independent operations shared by path policy and OpenFiles.
use super::*;

pub fn read_node<S: NodeBackend>(storage: &mut S, id: NodeId) -> Result<Node, VfsError> {
    storage.read_node(id)
}
pub fn metadata<S: NodeBackend>(storage: &mut S, id: NodeId) -> Result<FileInfo, VfsError> {
    let node = storage.read_node(id)?;
    if is_free(&node) {
        return Err(VfsError::NoEnt);
    }
    Ok(FileInfo::new(id, &node))
}
pub(super) fn lookup<S: NodeBackend>(
    storage: &mut S,
    id: NodeId,
    name: &[u8],
) -> Result<Option<NodeId>, VfsError> {
    storage.lookup_node(id, name)
}
pub(super) fn has_children<S: NodeBackend>(storage: &mut S, id: NodeId) -> Result<bool, VfsError> {
    Ok(storage.entry_count(id)? > 2)
}
pub fn read_link<S: NodeBackend>(storage: &mut S, node: &Node) -> Result<[u8; MAX_PATH], VfsError> {
    if node.kind != NodeKind::Symlink {
        return Err(VfsError::NotDir);
    }
    let len = usize::try_from(node.size)
        .ok()
        .filter(|len| *len <= MAX_PATH)
        .ok_or(VfsError::Invalid)?;
    let mut out = [0; MAX_PATH];
    if storage.read_data(node, 0, &mut out[..len])? != len {
        return Err(VfsError::Io);
    }
    Ok(out)
}
pub fn read<S: NodeBackend>(
    storage: &mut S,
    node: &Node,
    offset: u64,
    out: &mut [u8],
) -> Result<usize, VfsError> {
    match node.kind {
        NodeKind::Null => Ok(0),
        NodeKind::Directory => Err(VfsError::NotDir),
        NodeKind::Symlink => Err(VfsError::Invalid),
        NodeKind::File => {
            let count = storage.read_data(node, offset, out)?;
            if count > out.len() {
                return Err(VfsError::Io);
            }
            Ok(count)
        }
    }
}
pub fn write<S: NodeBackend>(
    storage: &mut S,
    id: NodeId,
    node: &mut Node,
    offset: u64,
    data: &[u8],
) -> Result<usize, VfsError> {
    if node.kind != NodeKind::File {
        return Err(VfsError::NotDir);
    }
    if node.id != id {
        return Err(VfsError::Invalid);
    }
    if data.is_empty() {
        return Ok(0);
    }
    offset
        .checked_add(data.len() as u64)
        .ok_or(VfsError::NoSpace)?;
    let count = storage.write_data(node, offset, data)?;
    if count > data.len() {
        return Err(VfsError::Io);
    }
    // No fallible metadata refresh after a successful write: it must not hide
    // accepted bytes and tempt the caller into replaying a completed operation.
    node.size = node
        .size
        .max(offset.checked_add(count as u64).ok_or(VfsError::Io)?);
    Ok(count)
}
pub fn resize<S: NodeBackend>(
    storage: &mut S,
    id: NodeId,
    node: &mut Node,
    size: u64,
) -> Result<(), VfsError> {
    if node.kind != NodeKind::File {
        return Err(VfsError::Invalid);
    }
    if node.id != id {
        return Err(VfsError::Invalid);
    }
    storage.resize_data(node, size)?;
    node.size = size;
    Ok(())
}
pub fn truncate<S: NodeBackend>(
    storage: &mut S,
    id: NodeId,
    node: &mut Node,
    size: u64,
) -> Result<(), VfsError> {
    if node.kind != NodeKind::File {
        return Err(VfsError::NotDir);
    }
    if !node.writable() {
        return Err(VfsError::Access);
    }
    if size > node.size {
        return Err(VfsError::Invalid);
    }
    resize(storage, id, node, size)
}
pub fn dir_entry_count<S: NodeBackend>(storage: &mut S, id: NodeId) -> Result<usize, VfsError> {
    storage.entry_count(id)
}
pub fn dir_entry<S: NodeBackend>(
    storage: &mut S,
    id: NodeId,
    index: usize,
) -> Result<Option<DirEntry>, VfsError> {
    storage.entry(id, index)
}
