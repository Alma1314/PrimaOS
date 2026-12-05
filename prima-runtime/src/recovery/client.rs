//! DG-5-2d：客户端在服务重连后的查询决策（host 片）。
//!
//! 服务死亡后客户端不得复用旧句柄；重新解析稳定名字并取得新授权后，以同一
//! `ClientRequestId` 查询，再按本模块的冻结规则决定是否重试。查询本身幂等，
//! 但 `Unknown` 不得被自动重放为非幂等操作。

use super::QueryResult;

/// `OPEN_RECOVERY` 回复中续发水位的位移。
///
/// ACK 负载低 8 位是 errno 状态、次 8 位是会话槽位；水位移到 16 位以上，既能
/// 与既有 `status = raw & 0xff` 解析兼容，又让 `OPEN` 默认回复保持 0。水位按低
/// 32 位传递（与 `ASYNC_CONFIRM` 的 `watermark_low32` 一致）；超过 2^32 的序号
/// 无法在线上表达，属已登记限制。
pub const OPEN_WATERMARK_SHIFT: u32 = 16;
/// 续发水位在 ACK 负载中的掩码（低 32 位水位）。
pub const OPEN_WATERMARK_MASK: u64 = 0xffff_ffff << OPEN_WATERMARK_SHIFT;

/// 把服务端续发水位编码进 `OPEN_RECOVERY` 的 ACK 状态位。
pub fn encode_open_watermark(watermark: u64) -> u64 {
    (watermark & 0xffff_ffff) << OPEN_WATERMARK_SHIFT
}

/// 从 `OPEN_RECOVERY` 的 ACK 负载解出续发水位（低位 errno/槽位不受影响）。
pub fn decode_open_watermark(reply: u64) -> u64 {
    (reply & OPEN_WATERMARK_MASK) >> OPEN_WATERMARK_SHIFT
}

/// 客户端在收到查询结果后的动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientAction {
    /// 使用既有结果，不再执行。
    Return,
    /// 有界等待后再次查询；不得据此并发重放同一请求。
    WaitBounded,
    /// 以**同一** `ClientRequestId` 重试原请求（仅幂等操作或从未发送过的请求）。
    RetrySameRequest,
    /// 放弃自动处理，交由上层显式裁决。
    Abandon,
}

/// 按查询结果决定动作。
///
/// - `Complete`：直接返回既有结果。
/// - `InProgress`：有界等待后查询，不能误判为未受理而并发重放。
/// - `Unknown`：幂等操作可用同一 id 重试（服务端去重）；非幂等只能放弃。
/// - `NotFound`：只有从未发送过请求时允许重试；已发送过则说明保留窗口已被越过，
///   属于协议错误，必须放弃而不是当作“未执行”。
pub fn decide(reply: QueryResult<'_>, request_sent: bool, idempotent: bool) -> ClientAction {
    match reply {
        QueryResult::Complete { .. } => ClientAction::Return,
        QueryResult::InProgress => ClientAction::WaitBounded,
        QueryResult::Unknown { .. } => {
            if idempotent {
                ClientAction::RetrySameRequest
            } else {
                ClientAction::Abandon
            }
        }
        QueryResult::NotFound => {
            if request_sent {
                ClientAction::Abandon
            } else {
                ClientAction::RetrySameRequest
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_results_are_returned_and_in_progress_never_replays() {
        assert_eq!(
            decide(
                QueryResult::Complete {
                    status: 0,
                    payload: b"x"
                },
                true,
                false
            ),
            ClientAction::Return
        );
        assert_eq!(
            decide(QueryResult::InProgress, true, true),
            ClientAction::WaitBounded
        );
    }

    #[test]
    fn unknown_is_retried_only_for_idempotent_requests() {
        assert_eq!(
            decide(QueryResult::Unknown { status: None }, true, false),
            ClientAction::Abandon
        );
        assert_eq!(
            decide(QueryResult::Unknown { status: Some(5) }, true, true),
            ClientAction::RetrySameRequest
        );
    }

    #[test]
    fn not_found_depends_on_whether_the_request_was_ever_sent() {
        assert_eq!(
            decide(QueryResult::NotFound, false, false),
            ClientAction::RetrySameRequest
        );
        assert_eq!(
            decide(QueryResult::NotFound, true, true),
            ClientAction::Abandon,
            "已发送请求的 NotFound 表示保留窗口被越过"
        );
    }
}
