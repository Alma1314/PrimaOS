//! DG-5-2：bulk v2 批次的恢复包装（host 片）。
//!
//! 一个 bulk v2 批是一个逻辑请求：`ClientRequestId = (client_cookie, sequence)`。
//! 协议验证先于受理；`Effect` 记录验证后的请求页，`Result` 记录执行后的完成页。
//! 重复批次命中日志而不再次执行；`Effect` 无结果返回 `Unknown`；结果落段失败时
//! 不得向客户端回复成功。
//!
//! **句柄边界**：完成结果来自旧实例且批内包含 `OPEN` 时，返回 [`RecoveredBatch::StaleHandle`]；
//! 服务重启不复活旧 fd，客户端应重新打开。Gate 请求不在本片范围——其投递线协议
//! 尚无稳定请求 id（见 DG-5 契约未决项）。

use super::{
    AdmitOutcome, ClientRequestId, QueryResult, RequestError, RequestLog, RequestState, crc32c,
};
use crate::bulk::{self, PAGE_BYTES, Request};
use crate::bulk_exec;
use crate::vfs::{OpenFiles, Storage, VfsError, View};

/// `Admit` 负载中的操作码：一个 bulk v2 批。
pub const BULK_BATCH_OP: u16 = 1;

/// 批次处理结局。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveredBatch {
    /// 本次执行并记录结果。
    Executed,
    /// 同实例重复提交；`page` 已填回既有完成页。
    Duplicate { status: i32 },
    /// 副作用是否完成无法证明，或仅有受理；客户端不得自动重放非幂等操作。
    Unknown { status: Option<i32> },
    /// 完成结果来自旧实例且批内包含 `OPEN`；旧 fd 不复活，应返回 `ESTALE`。
    StaleHandle { status: i32 },
}

/// 批次恢复错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchError {
    /// 协议验证失败；未受理、未执行。
    Invalid(bulk::Invalid),
    /// 请求表/日志错误；未执行副作用。
    Request(RequestError),
    /// 副作用已执行，但结果无法落段；不得回复成功。
    ResultNotRecorded(RequestError),
}

impl From<RequestError> for BatchError {
    fn from(error: RequestError) -> Self {
        Self::Request(error)
    }
}

/// 执行一个 bulk v2 批，按 `(client_cookie, sequence)` 去重与查询。
///
/// `page` 必须是客户端重新提交的**请求页**；成功/重复返回时会被完成页覆盖。
#[allow(clippy::too_many_arguments)]
pub fn execute_version_2<S: Storage, const N: usize>(
    log: &mut RequestLog<'_>,
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    client_cookie: u64,
    sequence: u64,
    page: &mut [u8; PAGE_BYTES],
    error_status: impl Fn(VfsError) -> u32,
) -> Result<RecoveredBatch, BatchError> {
    let (requests, count) =
        bulk::validate_version_2(page, sequence).map_err(BatchError::Invalid)?;
    let id = ClientRequestId {
        client_cookie,
        client_seq: sequence,
    };
    let opened = requests[..count]
        .iter()
        .any(|request| request.op == Request::OPEN);
    match log
        .admit(id, BULK_BATCH_OP, 0, crc32c(page))
        .map_err(BatchError::Request)?
    {
        AdmitOutcome::New | AdmitOutcome::Existing(RequestState::Admitted) => {
            run(log, files, storage, view, id, sequence, page, error_status)
        }
        AdmitOutcome::Existing(RequestState::EffectPending) => {
            Ok(RecoveredBatch::Unknown { status: None })
        }
        AdmitOutcome::Existing(RequestState::Unknown { status }) => Ok(RecoveredBatch::Unknown {
            status: Some(status),
        }),
        AdmitOutcome::Existing(RequestState::Complete { status }) => {
            let recorded = match log
                .query(id)
                .map_err(|error| BatchError::Request(RequestError::Wal(error)))?
            {
                QueryResult::Complete { status, payload } => (status, payload),
                _ => return Err(BatchError::Request(RequestError::Corrupt)),
            };
            if recorded.1.len() != PAGE_BYTES {
                return Err(BatchError::Request(RequestError::Corrupt));
            }
            page.copy_from_slice(recorded.1);
            let current_instance = log.completed_epoch(id) == Some(log.instance_epoch());
            if opened && !current_instance {
                Ok(RecoveredBatch::StaleHandle { status })
            } else {
                Ok(RecoveredBatch::Duplicate { status })
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run<S: Storage, const N: usize>(
    log: &mut RequestLog<'_>,
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    id: ClientRequestId,
    sequence: u64,
    page: &mut [u8; PAGE_BYTES],
    error_status: impl Fn(VfsError) -> u32,
) -> Result<RecoveredBatch, BatchError> {
    // Effect 先于副作用；失败则本次没有任何副作用。
    log.effect(id, page).map_err(BatchError::Request)?;
    // 预验证已成功；此处再次验证失败只可能来自实现错误，且批量验证是原子的。
    if let Err(invalid) =
        bulk_exec::execute_version_2(files, storage, view, page, sequence, error_status)
    {
        return Err(BatchError::Invalid(invalid));
    }
    // 结果必须先落段才能回复；失败时副作用已发生，只能按 Unknown 结算。
    log.complete(id, 0, page)
        .map_err(BatchError::ResultNotRecorded)?;
    Ok(RecoveredBatch::Executed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bulk::{DIRFD_ROOT, HEADER_BYTES, OPEN_CREATE, OPEN_EXCLUSIVE};
    use crate::recovery::{SegmentHeader, WalError};
    use crate::vfs::{self, OpenFiles, Storage, View};
    use std::vec;
    use std::vec::Vec;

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

    fn status(page: &[u8]) -> u32 {
        let at = HEADER_BYTES + 24;
        u32::from_le_bytes(page[at..at + 4].try_into().unwrap())
    }

    fn create_page(sequence: u64, name: &[u8]) -> [u8; PAGE_BYTES] {
        let mut page = [0u8; PAGE_BYTES];
        bulk::initialize(&mut page, sequence, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::OPEN,
                fd: DIRFD_ROOT,
                offset: OPEN_CREATE | OPEN_EXCLUSIVE,
                length: name.len(),
                data: bulk::DATA_OFFSET,
            },
        );
        page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + name.len()].copy_from_slice(name);
        page
    }

    fn segment(capacity: usize) -> Vec<u8> {
        vec![0u8; capacity]
    }

    fn create_log(bytes: &mut [u8], epoch: u32) -> RequestLog<'_> {
        RequestLog::create(
            bytes,
            SegmentHeader {
                service_name: 0x5354,
                instance_epoch: epoch,
                segment_bytes: bytes.len() as u32,
            },
            epoch,
        )
        .unwrap()
    }

    fn store() -> Ram {
        let mut ram = Ram([0; 4096]);
        vfs::format(&mut ram).unwrap();
        vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
        ram
    }

    #[test]
    fn duplicate_batch_hits_the_recorded_page_without_second_effect() {
        let mut bytes = segment(16384);
        let mut ram = store();
        let mut files = OpenFiles::<8>::new();
        let request = create_page(1, b"/x");
        let mut page = request;
        {
            let mut log = create_log(&mut bytes, 1);
            assert_eq!(
                execute_version_2(
                    &mut log,
                    &mut files,
                    &mut ram,
                    View::ROOT,
                    7,
                    1,
                    &mut page,
                    |_| 5,
                )
                .unwrap(),
                RecoveredBatch::Executed
            );
            assert_eq!(status(&page), 0);
        }
        let mut page = request;
        let mut files = OpenFiles::<8>::new();
        // Same instance (attach does not publish a new epoch): a repeated batch is
        // a Duplicate. Reopening with `open` would be a new instance and the old
        // OPEN result is correctly StaleHandle (covered separately).
        let mut log = RequestLog::attach(&mut bytes).unwrap();
        assert_eq!(
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                1,
                &mut page,
                |_| 5,
            )
            .unwrap(),
            RecoveredBatch::Duplicate { status: 0 }
        );
        // 若第二次执行，EXCL 创建会返回 EEXIST；完成页仍保留首次成功。
        assert_eq!(status(&page), 0);
    }

    #[test]
    fn open_batch_from_a_previous_instance_reports_a_stale_handle() {
        let mut bytes = segment(16384);
        let mut ram = store();
        let mut files = OpenFiles::<8>::new();
        let request = create_page(1, b"/x");
        {
            let mut page = request;
            let mut log = create_log(&mut bytes, 1);
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                1,
                &mut page,
                |_| 5,
            )
            .unwrap();
        }
        let mut page = request;
        let mut files = OpenFiles::<8>::new();
        let mut log = RequestLog::open(&mut bytes, 2).unwrap();
        assert_eq!(
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                1,
                &mut page,
                |_| 5,
            )
            .unwrap(),
            RecoveredBatch::StaleHandle { status: 0 }
        );
        assert_eq!(status(&page), 0, "完成页仍是过去副作用的记录");
    }

    #[test]
    fn compaction_does_not_make_an_old_open_result_current() {
        let mut source = segment(16384);
        let mut ram = store();
        let mut files = OpenFiles::<8>::new();
        let request = create_page(1, b"/x");
        {
            let mut log = create_log(&mut source, 1);
            let mut page = request;
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                1,
                &mut page,
                |_| 5,
            )
            .unwrap();
        }
        let log = RequestLog::open(&mut source, 2).unwrap();
        let mut target = segment(16384);
        {
            let mut compacted = log.compact_into(&mut target).unwrap();
            let mut files = OpenFiles::<8>::new();
            let mut page = request;
            assert_eq!(
                execute_version_2(
                    &mut compacted,
                    &mut files,
                    &mut ram,
                    View::ROOT,
                    7,
                    1,
                    &mut page,
                    |_| 5,
                ),
                Ok(RecoveredBatch::StaleHandle { status: 0 })
            );
            assert_eq!(
                compacted.completed_epoch(ClientRequestId {
                    client_cookie: 7,
                    client_seq: 1
                }),
                Some(1)
            );
        }
        let attached = RequestLog::attach(&mut target).unwrap();
        assert_eq!(attached.instance_epoch(), 2);
        assert_eq!(
            attached.completed_epoch(ClientRequestId {
                client_cookie: 7,
                client_seq: 1
            }),
            Some(1)
        );
    }

    #[test]
    fn admitted_only_batch_is_executed_once_but_effect_pending_is_unknown() {
        let mut bytes = segment(16384);
        let mut ram = store();
        let mut files = OpenFiles::<8>::new();
        let request = create_page(1, b"/x");
        {
            let mut log = create_log(&mut bytes, 1);
            log.admit(
                ClientRequestId {
                    client_cookie: 7,
                    client_seq: 1,
                },
                BULK_BATCH_OP,
                0,
                crc32c(&request),
            )
            .unwrap();
            let mut page = request;
            assert_eq!(
                execute_version_2(
                    &mut log,
                    &mut files,
                    &mut ram,
                    View::ROOT,
                    7,
                    1,
                    &mut page,
                    |_| 5,
                )
                .unwrap(),
                RecoveredBatch::Executed
            );
            assert!(vfs::resolve(&mut ram, vfs::ROOT, b"/x").is_ok());
        }

        // 另一个序列只有 Effect：重开后必须 Unknown，且不执行创建。
        let mut bytes = segment(16384);
        let request = create_page(2, b"/y");
        {
            let mut log = create_log(&mut bytes, 1);
            log.admit(
                ClientRequestId {
                    client_cookie: 7,
                    client_seq: 2,
                },
                BULK_BATCH_OP,
                0,
                crc32c(&request),
            )
            .unwrap();
            log.effect(
                ClientRequestId {
                    client_cookie: 7,
                    client_seq: 2,
                },
                &request,
            )
            .unwrap();
        }
        let mut ram = store();
        let mut files = OpenFiles::<8>::new();
        let mut log = RequestLog::open(&mut bytes, 1).unwrap();
        let mut page = request;
        assert_eq!(
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                2,
                &mut page,
                |_| 5,
            )
            .unwrap(),
            RecoveredBatch::Unknown { status: None }
        );
        assert!(vfs::resolve(&mut ram, vfs::ROOT, b"/y").is_err());
    }

    #[test]
    fn result_logging_failure_never_claims_success_and_retry_is_unknown() {
        // 容量恰好容纳 Effect（4292 B）但不容纳 Result（4156 B）。
        let mut bytes = segment(4300);
        let mut ram = store();
        let mut files = OpenFiles::<8>::new();
        let request = create_page(1, b"/x");
        let mut page = request;
        let mut log = create_log(&mut bytes, 1);
        assert_eq!(
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                1,
                &mut page,
                |_| 5,
            ),
            Err(BatchError::ResultNotRecorded(RequestError::Wal(
                WalError::Full
            )))
        );
        assert!(vfs::resolve(&mut ram, vfs::ROOT, b"/x").is_ok());
        let mut retry = request;
        assert_eq!(
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                1,
                &mut retry,
                |_| 5,
            )
            .unwrap(),
            RecoveredBatch::Unknown { status: None }
        );
        assert_eq!(status(&retry), 0, "请求页未被完成状态污染");
    }

    #[test]
    fn invalid_batch_is_not_admitted_or_executed() {
        let mut bytes = segment(16384);
        let mut ram = store();
        let mut files = OpenFiles::<8>::new();
        let request = create_page(1, b"/x");
        let mut page = request;
        let mut log = create_log(&mut bytes, 1);
        assert_eq!(
            execute_version_2(
                &mut log,
                &mut files,
                &mut ram,
                View::ROOT,
                7,
                2,
                &mut page,
                |_| 5,
            ),
            Err(BatchError::Invalid(crate::bulk::Invalid::Sequence))
        );
        assert!(vfs::resolve(&mut ram, vfs::ROOT, b"/x").is_err());
        assert_eq!(
            log.state(ClientRequestId {
                client_cookie: 7,
                client_seq: 2,
            }),
            None
        );
    }
}
