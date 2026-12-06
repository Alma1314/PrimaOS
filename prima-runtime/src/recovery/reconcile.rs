//! DG-5-3：副作用日志与存储实际状态的对账（host 首规则）。
//!
//! `Effect` 已记录但 `Result` 缺失时，调用方不得盲重放。本模块只判定**可从
//! 存储状态证明**的窄集合；其余一律 `Unknown`。首批规则：
//!
//! - 单操作批；
//! - 该操作是 `OPEN` 且带 `OPEN_CREATE | OPEN_EXCLUSIVE`、无 `OPEN_TRUNCATE`；
//! - 起始目录是服务根（`DIRFD_ROOT`），路径可由日志独立解析。
//!
//! 存在目标对象 → `Applied`；`NoEnt` → `NotApplied`；其他错误或任何不满足上述
//! 条件的批 → `Unknown`。`NotApplied` 依赖服务是路径的唯一写入者；并发外部修改
//! 不在本切片保证内。
//!
//! **已知限制**：按 fd 寻址的 READ/WRITE/CLOSE 等操作没有在 Effect 中记录
//! `FileObjectId`，服务重启后无法从日志定位目标对象，因此只能 `Unknown`。补记录
//! 需要扩展 Effect 负载或批描述符，并另行冻结。

use crate::bulk::{
    self, DIRFD_ROOT, OPEN_CREATE, OPEN_EXCLUSIVE, OPEN_TRUNCATE, PAGE_BYTES, Request,
};
use crate::vfs::{self, NodeBackend, VfsError, View};

/// 对账结论；不是协议结果，调用方仍须按请求表状态回复。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconcile {
    /// 存储状态已证明副作用生效。
    Applied,
    /// 存储状态证明目标未创建（要求无并发外部写入者）。
    NotApplied,
    /// 无法证明；按 `Unknown` 出口。
    Unknown,
}

/// 从验证后的请求页判定一个批的副作用是否已生效。
pub fn reconcile_version_2<S: NodeBackend>(
    page: &[u8; PAGE_BYTES],
    sequence: u64,
    storage: &mut S,
    view: View,
) -> Result<Reconcile, bulk::Invalid> {
    let (requests, count) = bulk::validate_version_2(page, sequence)?;
    if count != 1 {
        return Ok(Reconcile::Unknown);
    }
    let request = requests[0];
    let exclusive_create = OPEN_CREATE | OPEN_EXCLUSIVE;
    if request.op != Request::OPEN
        || request.fd != DIRFD_ROOT
        || (request.offset & exclusive_create) != exclusive_create
        || (request.offset & OPEN_TRUNCATE) != 0
    {
        return Ok(Reconcile::Unknown);
    }
    let path = &page[request.data..request.data + request.length];
    match vfs::resolve_in(storage, view, view.root, path) {
        Ok(_) => Ok(Reconcile::Applied),
        Err(VfsError::NoEnt) => Ok(Reconcile::NotApplied),
        Err(_) => Ok(Reconcile::Unknown),
    }
}
