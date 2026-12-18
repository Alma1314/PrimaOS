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
use crate::vfs::{NodeBackend, OpenFiles, VfsError, View};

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

/// DG-5 冻结故障窗口对应的批次相位；feature-only 测试控制面在命中时终止
/// 服务进程，模拟该窗口处的崩溃。生产调用方传空回调。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchPhase {
    BeforeAdmit,
    AfterAdmit,
    AfterEffect,
    AfterExecution,
    AfterResult,
}

impl BatchPhase {
    /// 与 C 测试控制面约定的稳定编号（1..=5）。
    pub const fn code(self) -> u8 {
        match self {
            Self::BeforeAdmit => 1,
            Self::AfterAdmit => 2,
            Self::AfterEffect => 3,
            Self::AfterExecution => 4,
            Self::AfterResult => 5,
        }
    }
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
pub fn execute_version_2<S: NodeBackend, const N: usize>(
    log: &mut RequestLog<'_>,
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    client_cookie: u64,
    sequence: u64,
    page: &mut [u8; PAGE_BYTES],
    error_status: impl Fn(VfsError) -> u32,
) -> Result<RecoveredBatch, BatchError> {
    execute_version_2_with_checkpoint(
        log,
        files,
        storage,
        view,
        client_cookie,
        sequence,
        page,
        error_status,
        |_| {},
    )
}

/// 与 [`execute_version_2`] 相同，但在每个冻结崩溃窗口的边界调用 `checkpoint`。
/// 回调在受理前、受理后副作用前、Effect 后执行前、执行后结果前、Result 后各触发一次。
#[allow(clippy::too_many_arguments)]
pub fn execute_version_2_with_checkpoint<S: NodeBackend, const N: usize>(
    log: &mut RequestLog<'_>,
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    client_cookie: u64,
    sequence: u64,
    page: &mut [u8; PAGE_BYTES],
    error_status: impl Fn(VfsError) -> u32,
    mut checkpoint: impl FnMut(BatchPhase),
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
    checkpoint(BatchPhase::BeforeAdmit);
    match log
        .admit(id, BULK_BATCH_OP, 0, crc32c(page))
        .map_err(BatchError::Request)?
    {
        AdmitOutcome::New | AdmitOutcome::Existing(RequestState::Admitted) => run(
            log,
            files,
            storage,
            view,
            id,
            sequence,
            page,
            error_status,
            &mut checkpoint,
        ),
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
fn run<S: NodeBackend, const N: usize>(
    log: &mut RequestLog<'_>,
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    id: ClientRequestId,
    sequence: u64,
    page: &mut [u8; PAGE_BYTES],
    error_status: impl Fn(VfsError) -> u32,
    checkpoint: &mut impl FnMut(BatchPhase),
) -> Result<RecoveredBatch, BatchError> {
    // 受理已落段但副作用尚未开始的窗口。
    checkpoint(BatchPhase::AfterAdmit);
    // Effect 先于副作用；失败则本次没有任何副作用。
    log.effect(id, page).map_err(BatchError::Request)?;
    // Effect 已落段但副作用尚未执行的窗口。
    checkpoint(BatchPhase::AfterEffect);
    // 预验证已成功；此处再次验证失败只可能来自实现错误，且批量验证是原子的。
    if let Err(invalid) =
        bulk_exec::execute_version_2(files, storage, view, page, sequence, error_status)
    {
        return Err(BatchError::Invalid(invalid));
    }
    // 副作用已执行但 Result 尚未落段的窗口。
    checkpoint(BatchPhase::AfterExecution);
    // 结果必须先落段才能回复；失败时副作用已发生，只能按 Unknown 结算。
    log.complete(id, 0, page)
        .map_err(BatchError::ResultNotRecorded)?;
    // Result 已落段但回复尚未送达的窗口。
    checkpoint(BatchPhase::AfterResult);
    Ok(RecoveredBatch::Executed)
}
