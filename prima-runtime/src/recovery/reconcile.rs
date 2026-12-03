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
use crate::vfs::{self, Storage, VfsError, View};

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
pub fn reconcile_version_2<S: Storage>(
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
    match vfs::resolve_in(storage, view, vfs::ROOT, path) {
        Ok(_) => Ok(Reconcile::Applied),
        Err(VfsError::NoEnt) => Ok(Reconcile::NotApplied),
        Err(_) => Ok(Reconcile::Unknown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bulk::{self, HEADER_BYTES};
    use crate::vfs::{self, AccessMode, OpenFlags, Storage, View};

    struct Ram([u8; 4096]);
    impl Storage for Ram {
        fn read(&mut self, at: usize, bytes: &mut [u8]) -> bool {
            if let Some(source) = self.0.get(at..at.saturating_add(bytes.len())) {
                bytes.copy_from_slice(source);
                true
            } else {
                false
            }
        }
        fn write(&mut self, at: usize, bytes: &[u8]) -> bool {
            if let Some(target) = self.0.get_mut(at..at.saturating_add(bytes.len())) {
                target.copy_from_slice(bytes);
                true
            } else {
                false
            }
        }
    }

    fn store() -> Ram {
        let mut ram = Ram([0; 4096]);
        vfs::format(&mut ram).unwrap();
        vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
        ram
    }

    fn create_page(sequence: u64, flags: u64, name: &[u8]) -> [u8; PAGE_BYTES] {
        let mut page = [0u8; PAGE_BYTES];
        bulk::initialize(&mut page, sequence, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::OPEN,
                fd: DIRFD_ROOT,
                offset: flags,
                length: name.len(),
                data: bulk::DATA_OFFSET,
            },
        );
        page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + name.len()].copy_from_slice(name);
        page
    }

    fn create_file(ram: &mut Ram) {
        vfs::open(
            ram,
            vfs::ROOT,
            b"/x",
            OpenFlags {
                access: AccessMode::ReadWrite,
                create: true,
                ..OpenFlags::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn exclusive_create_is_applied_when_present_and_not_applied_when_absent() {
        let mut ram = store();
        let page = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE, b"/x");
        assert_eq!(
            reconcile_version_2(&page, 1, &mut ram, View::ROOT),
            Ok(Reconcile::NotApplied)
        );
        create_file(&mut ram);
        assert_eq!(
            reconcile_version_2(&page, 1, &mut ram, View::ROOT),
            Ok(Reconcile::Applied)
        );
    }

    #[test]
    fn non_exclusive_truncating_and_multi_op_batches_stay_unknown() {
        let mut ram = store();
        let non_exclusive = create_page(1, OPEN_CREATE, b"/x");
        assert_eq!(
            reconcile_version_2(&non_exclusive, 1, &mut ram, View::ROOT),
            Ok(Reconcile::Unknown)
        );
        let truncating = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE | OPEN_TRUNCATE, b"/x");
        assert_eq!(
            reconcile_version_2(&truncating, 1, &mut ram, View::ROOT),
            Ok(Reconcile::Unknown)
        );
        let mut multi = [0u8; PAGE_BYTES];
        bulk::initialize(&mut multi, 1, 2);
        for (index, name) in [b"/x".as_slice(), b"/y".as_slice()].into_iter().enumerate() {
            let data = bulk::DATA_OFFSET + index * 2;
            bulk::encode_request(
                &mut multi,
                index,
                Request {
                    op: Request::OPEN,
                    fd: DIRFD_ROOT,
                    offset: OPEN_CREATE | OPEN_EXCLUSIVE,
                    length: 2,
                    data,
                },
            );
            multi[data..data + 2].copy_from_slice(name);
        }
        assert_eq!(
            reconcile_version_2(&multi, 1, &mut ram, View::ROOT),
            Ok(Reconcile::Unknown)
        );
    }

    #[test]
    fn relative_paths_with_a_handle_and_invalid_sequences_are_not_reconciled() {
        let mut ram = store();
        let mut page = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE, b"x");
        page[HEADER_BYTES + 1] = 3; // 非 DIRFD_ROOT，旧句柄无法映射。
        assert_eq!(
            reconcile_version_2(&page, 1, &mut ram, View::ROOT),
            Ok(Reconcile::Unknown)
        );
        let page = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE, b"/x");
        assert_eq!(
            reconcile_version_2(&page, 2, &mut ram, View::ROOT),
            Err(bulk::Invalid::Sequence)
        );
    }
}
