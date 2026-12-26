//! DG-5-2d：客户端在服务重连后的查询决策（host 片）。
//!
//! 服务死亡后客户端不得复用旧句柄；重新解析稳定名字并取得新授权后，以同一
//! `ClientRequestId` 查询，再按本模块的冻结规则决定是否重试。查询本身幂等，
//! 但 `Unknown` 不得被自动重放为非幂等操作。
//!
//! 本模块还冻结了默认客户端使用的有界恢复跟踪器、副作用分类与身份规则：
//! - 写/刷盘/外部网络副作用在 `Unknown` 下绝不自动重放；
//! - `InProgress` 先有界等待查询，只在等待结束后串行复用同一身份；
//! - 查询失败不得转化为重放；
//! - 代理会话的请求身份是内核认证的应用 Task cookie（不是代理 Task cookie 或
//!   槽位号），槽位复用产生新 cookie 即新身份。

use super::{ClientRequestId, QueryResult, Reconcile};
use crate::bulk::{self, PAGE_BYTES, Request};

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

/// 按冻结规则与副作用类别决定动作；写/刷盘/外部副作用不因 `Unknown` 自动重试。
pub fn decide_class(
    reply: QueryResult<'_>,
    request_sent: bool,
    class: EffectClass,
) -> ClientAction {
    decide(reply, request_sent, class.idempotent())
}

/// 副作用类别：决定失联后是否允许自动重放同一请求。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectClass {
    /// 只读操作（READ/READ_AT/STAT/STAT_PATH/GETDENTS）；重放同一 id 不改状态。
    ReadOnly,
    /// 文件写入、创建、截断、关闭等可变操作。
    Write,
    /// 刷盘/同步（如未来的 fsync 批）。
    Sync,
    /// 外部网络/控制台等对端副作用；不在 Store 批内，显式登记以便拒绝重放。
    External,
}

impl EffectClass {
    /// 仅只读操作在 `Unknown` 下允许以同一 id 重试；写、刷盘与外部副作用交给
    /// 上层显式裁决，绝不盲目重放。
    pub const fn idempotent(self) -> bool {
        matches!(self, Self::ReadOnly)
    }
}

/// 从已序列化的 bulk v2 请求页判定副作用类别。
///
/// 只有全部操作都是只读时才归类为 [`EffectClass::ReadOnly`]；任何 `OPEN`
/// （可能创建/截断/分配句柄）、`WRITE`、`CLOSE`、`LSEEK` 等都按写处理。
/// 协议验证失败返回 [`bulk::Invalid`]，调用方不得因此消耗请求身份。
pub fn classify_request_page(
    page: &[u8; PAGE_BYTES],
    sequence: u64,
) -> Result<EffectClass, bulk::Invalid> {
    let (requests, count) = bulk::validate_version_2(page, sequence)?;
    let mut class = EffectClass::ReadOnly;
    for request in &requests[..count] {
        match request.op {
            Request::READ
            | Request::READ_AT
            | Request::STAT
            | Request::STAT_PATH
            | Request::GETDENTS => {}
            Request::WRITE | Request::WRITE_AT => class = EffectClass::Write,
            _ => {
                if class == EffectClass::ReadOnly {
                    class = EffectClass::Write;
                }
            }
        }
    }
    Ok(class)
}

/// 客户端实例 cookie 必须带非零 generation；数值相同但 generation 不同是
/// 新实例，旧 `ClientRequestId` 永不命中。
pub const fn valid_client_cookie(cookie: u64) -> bool {
    cookie != 0 && cookie >> 32 != 0
}

/// 同一客户端实例的判定：完整 cookie 相等且带 generation。
pub const fn same_incarnation(old: u64, new: u64) -> bool {
    valid_client_cookie(old) && old == new
}

/// 直接会话的请求身份 cookie 就是发送方 Task 实例 cookie。
pub const fn direct_identity(sender_cookie: u64) -> Option<u64> {
    if valid_client_cookie(sender_cookie) {
        Some(sender_cookie)
    } else {
        None
    }
}

/// 代理会话的请求身份 cookie 是被代理的应用 Task 实例 cookie。
///
/// 代理 Task cookie、槽位号与 session generation 都不进入身份：槽位被新应用
/// 复用时应用 cookie 变化，旧结果不会命中；Store 重启后同一应用 cookie 稳定。
/// 原生直接应用可以作为自己的代理（`proxy == app`），身份仍是其 Task cookie。
pub const fn proxy_identity(proxy_cookie: u64, app_cookie: u64) -> Option<u64> {
    if valid_client_cookie(proxy_cookie) && valid_client_cookie(app_cookie) {
        Some(app_cookie)
    } else {
        None
    }
}

/// 构造请求身份；序号 0 永不允许。
pub const fn request_identity(identity_cookie: u64, sequence: u64) -> Option<ClientRequestId> {
    if valid_client_cookie(identity_cookie) && sequence != 0 {
        Some(ClientRequestId {
            client_cookie: identity_cookie,
            client_seq: sequence,
        })
    } else {
        None
    }
}

/// `InProgress` 查询的有界等待次数；耗尽后不无限等待。
pub const MAX_QUERY_POLLS: u8 = 8;
/// 同一身份允许的自动重试次数（服务端按 id 去重；一次足以覆盖受理后崩溃）。
pub const MAX_SAME_ID_RETRIES: u8 = 1;
/// 恢复会话向水位快进的最大实际跨度（目标相对当前已完成水位）；超出即有界
/// 失败而不是无限等待或复用旧序号。
pub const MAX_RECOVERY_SKIP: u64 = 1024;

/// 恢复续发目标：下次发送 `next_seq` 时需先消费到 ordinal `next_seq - 1`。
///
/// 上限按**实际快进距离** `target - completed` 检查，而不是绝对序号：正常会话在
/// 任意高序号上零跨度/小跨度续发都通过；只有已完成为 `completed` 而目标远高于
/// 它（水位远高于本地已完成）时才返回 `None`。`target <= completed` 表示无需快进，
/// 调用方不得回退已完成序号。
pub const fn recovery_skip_target(next_seq: u64, completed: u64) -> Option<u64> {
    let Some(target) = next_seq.checked_sub(1) else {
        return None;
    };
    if target <= completed {
        return Some(target);
    }
    if target - completed <= MAX_RECOVERY_SKIP {
        Some(target)
    } else {
        None
    }
}

/// 续发序号：不得低于服务返回水位（已受理最大序号 + 1）。
pub const fn continue_sequence(local_next: u64, watermark: u64) -> u64 {
    let local = if local_next == 0 { 1 } else { local_next };
    let watermark = if watermark == 0 { 1 } else { watermark };
    if local > watermark { local } else { watermark }
}

/// 查询驱动的一步；调用方必须按此执行，不得自行把 `PollAgain` 当作重放。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryStep {
    /// 返回既有结果页/状态。
    ReturnExisting,
    /// 有界等待后再次查询；此期间不得并发重放同一 id。
    PollAgain,
    /// 串行重发同一 `ClientRequestId`（服务端去重，至多一次副作用）。
    RetrySameId,
    /// 请求从未发送，可直接发送。
    ResendUnsent,
    /// 无法证明结局；返回明确错误，交上层裁决。
    Unknown,
    /// 协议错误或保留窗口被越过；放弃自动恢复。
    Abandon,
}

/// 客户端恢复查询跟踪器：记录有界等待、同 id 重试次数与已确认水位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryTracker {
    sequence: u64,
    request_sent: bool,
    class: EffectClass,
    acknowledged: u64,
    polls: u8,
    retries: u8,
}

impl QueryTracker {
    /// `acknowledged` 是客户端本地记录的最后确认水位（下一待确认序号）；
    /// 序号低于该水位说明已离开保留窗口，`NotFound` 只能放弃。
    pub const fn new(
        sequence: u64,
        request_sent: bool,
        class: EffectClass,
        acknowledged: u64,
    ) -> Self {
        Self {
            sequence,
            request_sent,
            class,
            acknowledged,
            polls: 0,
            retries: 0,
        }
    }

    pub const fn polls(&self) -> u8 {
        self.polls
    }

    pub const fn retries(&self) -> u8 {
        self.retries
    }

    /// 处理一次查询回复。
    pub fn on_query(&mut self, reply: QueryResult<'_>) -> RecoveryStep {
        match reply {
            QueryResult::Complete { .. } => RecoveryStep::ReturnExisting,
            QueryResult::InProgress => {
                if self.polls < MAX_QUERY_POLLS {
                    self.polls += 1;
                    RecoveryStep::PollAgain
                } else if self.can_retry() {
                    // 等待结束后串行复用同一身份：Store 对已受理请求只执行一次。
                    self.retries += 1;
                    RecoveryStep::RetrySameId
                } else {
                    RecoveryStep::Unknown
                }
            }
            QueryResult::Unknown { .. } => {
                if self.class.idempotent() && self.can_retry() {
                    self.retries += 1;
                    RecoveryStep::RetrySameId
                } else {
                    RecoveryStep::Unknown
                }
            }
            QueryResult::NotFound => {
                if !self.request_sent {
                    self.request_sent = true;
                    RecoveryStep::ResendUnsent
                } else if self.sequence >= self.acknowledged && self.can_retry() {
                    // 尚未被确认水位越过：受理前窗口，按同一 id 重发。
                    self.retries += 1;
                    RecoveryStep::RetrySameId
                } else {
                    RecoveryStep::Abandon
                }
            }
        }
    }

    /// 查询本身失败（传输/授权错误）：不得转化为重放。
    pub const fn on_query_failure(&self) -> RecoveryStep {
        RecoveryStep::Abandon
    }

    fn can_retry(&self) -> bool {
        self.retries < MAX_SAME_ID_RETRIES
    }
}

/// 查询 + 可选对账后的最终判定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// 服务端记录了结果（唯一可作为成功证据的出口）。
    Complete { status: i32 },
    /// 有界等待后再次查询。
    Poll,
    /// 允许以同一 id 串行重试一次。
    RetrySameId,
    /// 请求从未发送。
    ResendUnsent,
    /// 结局未知；保留记录，交上层显式裁决。
    Unknown,
    /// 放弃；协议错误或保留窗口被越过。
    Abandon,
}

/// 按冻结规则把查询结果与对账结论映射为客户端结局。
///
/// 对账结论**不是**协议结果：即使存储证明 `Applied`，缺失的完成页无法可靠重建，
/// 仍不得伪造成功（`Complete` 只来自 `QueryResult::Complete`）。`NotApplied`
/// 也不使写/刷盘/外部副作用自动重放。
pub fn resolve(
    reply: QueryResult<'_>,
    request_sent: bool,
    class: EffectClass,
    reconcile: Option<Reconcile>,
) -> Resolution {
    match reply {
        QueryResult::Complete { status, .. } => Resolution::Complete { status },
        QueryResult::InProgress => Resolution::Poll,
        QueryResult::Unknown { .. } => {
            let _ = reconcile;
            if class.idempotent() {
                Resolution::RetrySameId
            } else {
                Resolution::Unknown
            }
        }
        QueryResult::NotFound => {
            if request_sent {
                Resolution::Abandon
            } else {
                Resolution::ResendUnsent
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_page(path: &[u8], flags: u64) -> [u8; PAGE_BYTES] {
        let mut page = [0u8; PAGE_BYTES];
        bulk::initialize(&mut page, 1, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::OPEN,
                fd: bulk::DIRFD_ROOT,
                offset: flags,
                length: path.len(),
                data: bulk::DATA_OFFSET,
            },
        );
        page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + path.len()].copy_from_slice(path);
        page
    }

    fn read_page() -> [u8; PAGE_BYTES] {
        let mut page = [0u8; PAGE_BYTES];
        bulk::initialize(&mut page, 1, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::READ,
                fd: 3,
                length: 8,
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        );
        page
    }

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

    #[test]
    fn effect_class_never_auto_replays_writes_syncs_or_external_effects() {
        assert_eq!(
            classify_request_page(&read_page(), 1),
            Ok(EffectClass::ReadOnly)
        );
        let create = open_page(b"/x", bulk::OPEN_CREATE | bulk::OPEN_EXCLUSIVE);
        assert_eq!(classify_request_page(&create, 1), Ok(EffectClass::Write));
        assert!(!EffectClass::Write.idempotent());
        assert!(!EffectClass::Sync.idempotent());
        assert!(!EffectClass::External.idempotent());
        for class in [EffectClass::Write, EffectClass::Sync, EffectClass::External] {
            assert_eq!(
                decide_class(QueryResult::Unknown { status: None }, true, class),
                ClientAction::Abandon
            );
            assert_eq!(
                resolve(QueryResult::Unknown { status: None }, true, class, None),
                Resolution::Unknown
            );
        }
        assert_eq!(
            decide_class(
                QueryResult::Unknown { status: None },
                true,
                EffectClass::ReadOnly
            ),
            ClientAction::RetrySameRequest
        );
    }

    #[test]
    fn invalid_request_page_is_rejected_before_consuming_an_identity() {
        let page = [0u8; PAGE_BYTES];
        assert!(classify_request_page(&page, 1).is_err());
        let create = open_page(b"/x", 0);
        assert!(
            classify_request_page(&create, 2).is_err(),
            "header/sequence mismatch"
        );
    }

    #[test]
    fn identity_rules_reject_zero_generation_and_slot_reuse() {
        let old = (4u64 << 32) | 7;
        let new = (5u64 << 32) | 7;
        assert!(same_incarnation(old, old));
        assert!(
            !same_incarnation(old, new),
            "same slot, new generation is a new identity"
        );
        assert!(!same_incarnation(old, 0));
        assert!(valid_client_cookie(old));
        assert!(!valid_client_cookie(7));
        assert_eq!(direct_identity(old), Some(old));
        assert_eq!(direct_identity(7), None);
        // 代理身份取自应用 cookie，不是代理服务 cookie 或槽位号。
        let proxy = (6u64 << 32) | 1;
        assert_eq!(proxy_identity(proxy, old), Some(old));
        assert_eq!(proxy_identity(proxy, proxy), Some(proxy));
        assert_eq!(proxy_identity(proxy, 0), None);
        assert_eq!(request_identity(old, 3).map(|id| id.client_seq), Some(3));
        assert!(request_identity(old, 0).is_none());
    }

    #[test]
    fn in_progress_polls_are_bounded_and_only_then_retry_serially() {
        let mut tracker = QueryTracker::new(4, true, EffectClass::Write, 0);
        for _ in 0..MAX_QUERY_POLLS {
            assert_eq!(
                tracker.on_query(QueryResult::InProgress),
                RecoveryStep::PollAgain
            );
        }
        // 等待耗尽后以同一 id 串行重发一次（服务端只执行一次），不无限轮询。
        assert_eq!(
            tracker.on_query(QueryResult::InProgress),
            RecoveryStep::RetrySameId
        );
        assert_eq!(
            tracker.on_query(QueryResult::InProgress),
            RecoveryStep::Unknown
        );
        assert_eq!(tracker.retries(), 1);
        assert_eq!(tracker.on_query_failure(), RecoveryStep::Abandon);
    }

    #[test]
    fn unknown_retries_only_reads_once_and_never_with_reconcile_as_success() {
        let mut write = QueryTracker::new(9, true, EffectClass::Write, 0);
        assert_eq!(
            write.on_query(QueryResult::Unknown { status: None }),
            RecoveryStep::Unknown
        );
        let mut read = QueryTracker::new(9, true, EffectClass::ReadOnly, 0);
        assert_eq!(
            read.on_query(QueryResult::Unknown { status: None }),
            RecoveryStep::RetrySameId
        );
        assert_eq!(
            read.on_query(QueryResult::Unknown { status: None }),
            RecoveryStep::Unknown
        );
        // 对账 Applied/NotApplied 都不伪造成功页，也不允许写自动重放。
        for reconcile in [
            Reconcile::Applied,
            Reconcile::NotApplied,
            Reconcile::Unknown,
        ] {
            assert_eq!(
                resolve(
                    QueryResult::Unknown { status: None },
                    true,
                    EffectClass::Write,
                    Some(reconcile)
                ),
                Resolution::Unknown
            );
        }
        assert_eq!(
            resolve(
                QueryResult::Complete {
                    status: 0,
                    payload: b"ok"
                },
                true,
                EffectClass::Write,
                Some(Reconcile::Unknown)
            ),
            Resolution::Complete { status: 0 }
        );
    }

    #[test]
    fn not_found_respects_acknowledged_watermark_floor() {
        let mut unacknowledged = QueryTracker::new(5, true, EffectClass::Write, 3);
        assert_eq!(
            unacknowledged.on_query(QueryResult::NotFound),
            RecoveryStep::RetrySameId
        );
        assert_eq!(
            unacknowledged.on_query(QueryResult::NotFound),
            RecoveryStep::Abandon
        );
        let mut retired = QueryTracker::new(2, true, EffectClass::Write, 3);
        assert_eq!(
            retired.on_query(QueryResult::NotFound),
            RecoveryStep::Abandon
        );
        let mut unsent = QueryTracker::new(1, false, EffectClass::Write, 1);
        assert_eq!(
            unsent.on_query(QueryResult::NotFound),
            RecoveryStep::ResendUnsent
        );
    }

    #[test]
    fn watermark_continuation_is_bounded_and_never_rewinds() {
        assert_eq!(continue_sequence(1, 5), 5);
        assert_eq!(continue_sequence(7, 5), 7);
        assert_eq!(continue_sequence(0, 0), 1);
        assert_eq!(recovery_skip_target(5, 0), Some(4));
        assert_eq!(recovery_skip_target(1, 0), Some(0));
        assert_eq!(recovery_skip_target(0, 0), None);
        // 既有边界：从 0 快进恰好 MAX 通过，再多 1 拒绝。
        assert_eq!(
            recovery_skip_target(MAX_RECOVERY_SKIP + 1, 0),
            Some(MAX_RECOVERY_SKIP)
        );
        assert_eq!(recovery_skip_target(MAX_RECOVERY_SKIP + 2, 0), None);
        // R1：上限按实际跨度检查，正常高序号零跨度/小跨度通过。
        assert_eq!(recovery_skip_target(1026, 1025), Some(1025));
        assert_eq!(recovery_skip_target(10_001, 10_000), Some(10_000));
        assert_eq!(recovery_skip_target(10_101, 10_000), Some(10_100));
        assert_eq!(
            recovery_skip_target(100_000, 100_000 - MAX_RECOVERY_SKIP - 1),
            Some(99_999)
        );
        // 目标低于已完成水位：不要求快进，调用方不得回退 completed。
        assert_eq!(recovery_skip_target(5, 9), Some(4));
        // 真正超限：目标相对水位超过 MAX 跨度即明确拒绝。
        assert_eq!(
            recovery_skip_target(100_001, 100_000 - MAX_RECOVERY_SKIP - 1),
            None
        );
    }
}
