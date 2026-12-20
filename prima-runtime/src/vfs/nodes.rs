//! Node operations actually used by path policy and the owner-aware OFD table.
//! Implementations own storage layout and open references; callers own authority.
use super::{BackendObjectId, DirEntry, InstanceEpoch, Node, NodeId, NodeKind, Opened, VfsError};

pub trait NodeBackend {
    fn instance_epoch(&self) -> Option<InstanceEpoch> {
        None
    }
    /// 绑定当前操作的请求域（供实现把新分配块记到创建者域）；默认忽略。
    fn set_charge_domain(&mut self, _domain: u64) {}
    fn object_id(&self, node: NodeId) -> BackendObjectId {
        node.into()
    }
    fn read_node(&mut self, node: NodeId) -> Result<Node, VfsError>;
    fn lookup_node(&mut self, parent: NodeId, name: &[u8]) -> Result<Option<NodeId>, VfsError>;
    fn create_node(
        &mut self,
        parent: NodeId,
        name: &[u8],
        kind: NodeKind,
        mode: u16,
        content: &[u8],
    ) -> Result<Opened, VfsError>;
    fn remove_node(&mut self, parent: NodeId, name: &[u8], node: NodeId) -> Result<(), VfsError>;
    fn move_node(
        &mut self,
        from: NodeId,
        source: &[u8],
        to: NodeId,
        destination: &[u8],
        node: NodeId,
    ) -> Result<(), VfsError>;
    fn set_mode(&mut self, node: NodeId, mode: u16) -> Result<(), VfsError>;
    fn acquire(&mut self, node: NodeId) -> Result<(), VfsError>;
    fn release(&mut self, node: NodeId) -> Result<(), VfsError>;
    fn read_data(&mut self, node: &Node, offset: u64, out: &mut [u8]) -> Result<usize, VfsError>;
    fn write_data(&mut self, node: &mut Node, offset: u64, data: &[u8]) -> Result<usize, VfsError>;
    fn resize_data(&mut self, node: &mut Node, size: u64) -> Result<(), VfsError>;
    fn entry_count(&mut self, node: NodeId) -> Result<usize, VfsError>;
    fn entry(&mut self, node: NodeId, index: usize) -> Result<Option<DirEntry>, VfsError>;
    fn seek_limit(&self) -> u64;
}
