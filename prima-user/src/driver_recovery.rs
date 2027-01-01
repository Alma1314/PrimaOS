//! 7-G / 7-F：驱动任务在途 I/O 死亡后的安全停止、DMA 失效与迟到完成拒绝。
//!
//! 本模块分两层：
//!
//! - **纯宿主可验证逻辑**（模块始终编译）：注入点与身份记录、迟到完成/旧代次
//!   请求判定、复用门控（停止确认 + DMA 失效确认 + 新代次）与盘侧容量分类。
//! - **`feature = "driver-death"` 测试钩子**（默认关闭，默认镜像与既有冻结事件
//!   逐字节不变）：BETA 端探针 `run` 在 IOMMU 域的 virtio-blk 上提交并通知一个
//!   读请求、不收割其完成就自毁；管理器端 `takeover` 等待旧任务死亡，循环重绑
//!   直到旧 BDF 上下文/IOTLB 失效确认（`dev_iommu_bind` 不再返回 AlreadyBound）
//!   且新实例复位读回 0，再以新队列代次读回已知模式并判定旧完成不会命中新请求。
//!
//! 注入点冻结为 `after_submit_before_harvest`：设备已收到请求（avail 已发布并
//! notify，状态字节仍为 `0xff`），驱动尚未收割完成时终止驱动任务。身份记录包含
//! 任务代次（cookie = id | generation<<32）、设备域（BDF + DID）、配额域与审计序号。
//!
//! 限制：Virtio used 元素不携带软件代次/票据，硬件迟到完成的可辨别性来自内核
//! IOMMU 上下文/IOTLB 失效确认（旧绑定仅在确认后释放）与新 DMA 页模式校验，不是
//! 设备报告的代次；并发跨核撤销与真实总线在途写排空不在本片。

use prima_runtime::Error;
use prima_runtime::device::{IoDimension, IoQuotaError};
use prima_runtime::recovery::{ClientRequestId, RequestState};

use crate::supervision::{DriverEvent, DriverPhase, DriverSupervisor};

/// 冻结的注入点名称。
pub const INJECTION_POINT: &str = "after_submit_before_harvest";

/// 默认 virtio-blk BDF（q35 DRV-0 配置 00:04.0）。
pub const DEVICE_BDF: u16 = 0x20;
/// 注入在途读的块号（测试盘块 1）。
pub const IN_FLIGHT_BLOCK: u64 = 1;
/// 接管方在新实例上重新读取的块号（块 0 首 8 字节为已知模式）。
pub const REUSED_BLOCK: u64 = 0;
/// 测试控制 tag：BETA 在设备收到请求后通告管理器。
/// 本地常量，仅在 `driver-death` 镜像使用，不改 `protocol.rs`。
pub const DRIVER_DEATH_ARMED_TAG: u64 = 0xDD01_0000_0000_0000;

/// 编码 ARMED 载荷：高 16 位 tag，bits 0..16 为头描述符，bits 16..32 为旧 DID。
pub const fn armed_payload(head: u16, domain_id: u16) -> u64 {
    DRIVER_DEATH_ARMED_TAG | (head as u64) | ((domain_id as u64) << 16)
}

/// 解码 ARMED 载荷；tag 不匹配返回 `None`。
pub const fn decode_armed(payload: u64) -> Option<(u16, u16)> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_ARMED_TAG {
        return None;
    }
    Some(((payload & 0xffff) as u16, ((payload >> 16) & 0xffff) as u16))
}

/// 任务实例身份：cookie 与内核 Task cookie 同构（代次在高速 32 位）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskIdentity {
    pub task_id: u32,
    pub generation: u32,
}

impl TaskIdentity {
    pub const fn cookie(self) -> u64 {
        self.task_id as u64 | ((self.generation as u64) << 32)
    }

    pub const fn from_cookie(cookie: u64) -> Self {
        Self {
            task_id: cookie as u32,
            generation: (cookie >> 32) as u32,
        }
    }
}

/// 一次驱动实例的完整身份记录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverInstance {
    pub instance_epoch: u32,
    pub task: TaskIdentity,
    pub bdf: u16,
    pub domain_id: u16,
    pub quota_domain: u64,
    pub audit_seq: u64,
}

/// 请求身份：所属实例 cookie + 队列代次 + 头描述符。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestIdentity {
    pub instance_cookie: u64,
    pub queue_generation: u32,
    pub head: u16,
}

/// 在途请求（设备已收到、尚未收割）的记录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InFlightRequest {
    pub request: RequestIdentity,
    pub request_seq: u32,
    pub op: u32,
    pub block: u64,
    pub quota_lease: u64,
}

/// 注入捕获：冻结注入点并绑定全部身份字段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverDeathInjection {
    pub instance: DriverInstance,
    pub in_flight: InFlightRequest,
    pub point: &'static str,
}

impl DriverDeathInjection {
    pub const fn capture(instance: DriverInstance, in_flight: InFlightRequest) -> Self {
        Self {
            instance,
            in_flight,
            point: INJECTION_POINT,
        }
    }
}

/// 停止与 DMA 失效确认；两项都成立才允许复用资源或绑定新实例。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StopProof {
    pub reset_confirmed: bool,
    pub dma_invalidated: bool,
}

impl StopProof {
    pub const fn reusable(self) -> bool {
        self.reset_confirmed && self.dma_invalidated
    }
}

/// 复用门控：旧实例提交被拒；新实例只有在两项确认到达且代次/cookie 更新后才被接受。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReuseGate {
    old_epoch: u32,
    old_cookie: u64,
    new_epoch: u32,
    new_cookie: u64,
    proof: StopProof,
    rebound: bool,
}

/// 门控拒绝原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateError {
    StopUnconfirmed,
    StaleEpoch,
    DuplicateInstance,
    InvalidCookie,
}

/// 提交判定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitVerdict {
    Accept,
    RejectOldInstance,
    RejectUnconfirmedStop,
    RejectStaleEpoch,
    RejectStaleCookie,
}

impl ReuseGate {
    pub const fn new(old_epoch: u32, old_cookie: u64) -> Self {
        Self {
            old_epoch,
            old_cookie,
            new_epoch: 0,
            new_cookie: 0,
            proof: StopProof {
                reset_confirmed: false,
                dma_invalidated: false,
            },
            rebound: false,
        }
    }

    /// 停止确认来自设备状态写 0 后读回 0；非 0 读回不得记为确认。
    pub fn confirm_device_stopped(&mut self, readback: u8) -> bool {
        if readback == 0 {
            self.proof.reset_confirmed = true;
            true
        } else {
            false
        }
    }

    /// DMA 失效确认要求上下文刷新与 IOTLB 刷新分别回报完成；缺一不可。
    pub fn confirm_dma_invalidated(&mut self, context_flushed: bool, iotlb_flushed: bool) -> bool {
        if context_flushed && iotlb_flushed {
            self.proof.dma_invalidated = true;
            true
        } else {
            false
        }
    }

    pub const fn proof(&self) -> StopProof {
        self.proof
    }

    /// 绑定新实例：必须两项确认齐全、epoch 严格递增、完整 cookie 不同于旧实例。
    pub fn bind_new(&mut self, epoch: u32, cookie: u64) -> Result<(), GateError> {
        if !self.proof.reusable() {
            return Err(GateError::StopUnconfirmed);
        }
        if epoch <= self.old_epoch {
            return Err(GateError::StaleEpoch);
        }
        if cookie == 0 {
            return Err(GateError::InvalidCookie);
        }
        if cookie == self.old_cookie {
            return Err(GateError::DuplicateInstance);
        }
        self.new_epoch = epoch;
        self.new_cookie = cookie;
        self.rebound = true;
        Ok(())
    }

    /// 接受提交前核对完整身份；旧实例即使仍在窗口内也永不复活。
    pub fn accepts_submission(&self, epoch: u32, cookie: u64) -> SubmitVerdict {
        if cookie == self.old_cookie && cookie != 0 {
            return SubmitVerdict::RejectOldInstance;
        }
        if !self.rebound || !self.proof.reusable() {
            return SubmitVerdict::RejectUnconfirmedStop;
        }
        if epoch != self.new_epoch {
            return SubmitVerdict::RejectStaleEpoch;
        }
        if cookie != self.new_cookie {
            return SubmitVerdict::RejectStaleCookie;
        }
        SubmitVerdict::Accept
    }
}

/// 重绑后的实例 epoch（首次 1，重绑固定 2，不复用旧值）。
pub const REBOUND_EPOCH: u32 = 2;
/// 旧驱动实例初始队列代次（`VirtQueue::reset` 后首次编程为 1；ARMED 载荷未携带）。
pub const OLD_QUEUE_GENERATION: u32 = 1;
/// 独立接管驱动任务在 `TaskSpec.name` 中的角色标记（本地常量，不进
/// `protocol.rs`）；`driver-death` 下 BETA 二进制据此进入 worker 路径而非自毁探针。
pub const TAKEOVER_WORKER_NAME: u64 = 0x4444_544b_0001_0002;

/// 管理器 → 独立接管任务的 worker 消息 tag（仅 `driver-death` 镜像，本地定义）。
pub const DRIVER_DEATH_PREPARED_TAG: u64 = 0xDD02_0000_0000_0000;
pub const DRIVER_DEATH_PREPARE_FAILED_TAG: u64 = 0xDD03_0000_0000_0000;
pub const DRIVER_DEATH_ACTIVATE_TAG: u64 = 0xDD04_0000_0000_0000;
pub const DRIVER_DEATH_ABORT_TAG: u64 = 0xDD05_0000_0000_0000;
pub const DRIVER_DEATH_DONE_TAG: u64 = 0xDD06_0000_0000_0000;
/// DMA 页物理地址消息 tag 范围 `0xDD07..=0xDD0B`（索引 0..4）：旧探针→管理器、
/// 管理器→worker（隔离诱饵列表）、worker→管理器（新页诊断）。
const DMA_PHYS_TAG_BASE: u64 = 0xDD07;
/// Worker 激活阶段诊断消息 tag。
pub const DRIVER_DEATH_STAGE_TAG: u64 = 0xDD0C_0000_0000_0000;
/// Worker 回显 pins 的 tag 范围 `0xDD0D..=0xDD11`（索引 0..4）。
const PINS_TAG_BASE: u64 = 0xDD0D;
/// Worker 诱饵/隔离统计：`tag | mask(0..8) | count<<8`。
pub const DRIVER_DEATH_GUARD_TAG: u64 = 0xDD12_0000_0000_0000;
/// Worker 上报每个诱饵段实际 phys 的 tag 范围 `0xDD13..=0xDD1E`（索引 0..11）。
const GUARD_PHYS_TAG_BASE: u64 = 0xDD13;

/// 接管阶段 1 的真实 DMA 失效证据。
///
/// 内核 `release_task` 只在上下文表清空且 `CCMD`/`IOTLB` 两项全局失效**分别**
/// 回报完成后才清除 BDF 绑定并释放域页表；任一失效超时都保留绑定并使后续
/// `dev_iommu_bind` 返回 `Error::Again`（AlreadyBound）。用户态没有分开查询两项
/// 失效结果的 syscall，故 `context_flushed`/`iotlb_flushed` 来自同一个真实观测：
/// 旧任务已死且 `dev_iommu_bind` 成功返回（旧绑定已释放）。期间见到的 `Again`
/// 只作为“旧绑定仍在/销毁在途”的显式诊断，不用于替代真实完成证据。
/// 单项内核失效（上下文表项清空 / IOTLB 全局失效）的回报结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlushOutcome {
    /// 尚未回报完成（延迟）；不得计为失效确认。
    #[default]
    Pending,
    /// 明确回报完成。
    Completed,
    /// 明确失败/超时；内核保留旧绑定，不得复用。
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaInvalidationEvidence {
    pub old_instance_dead: bool,
    pub binding_released: bool,
    pub pending_observed: bool,
    /// 上下文表项清空回报（与 IOTLB 分开核对）。
    pub context: FlushOutcome,
    /// IOTLB 全局失效回报（与上下文分开核对）。
    pub iotlb: FlushOutcome,
}

impl DmaInvalidationEvidence {
    /// 旧绑定已释放（`dev_iommu_bind` 成功）的唯一合法完整证据：内核只在两项
    /// 失效分别回报完成之后释放绑定，因此两项都为 `Completed`。
    pub const fn released(pending_observed: bool) -> Self {
        Self {
            old_instance_dead: true,
            binding_released: true,
            pending_observed,
            context: FlushOutcome::Completed,
            iotlb: FlushOutcome::Completed,
        }
    }

    /// 某项失效延迟/失败：旧绑定仍在（`binding_released == false`）。
    pub const fn flush_incomplete(
        context: FlushOutcome,
        iotlb: FlushOutcome,
        pending_observed: bool,
    ) -> Self {
        Self {
            old_instance_dead: true,
            binding_released: false,
            pending_observed,
            context,
            iotlb,
        }
    }

    pub const fn context_flushed(self) -> bool {
        self.old_instance_dead
            && self.binding_released
            && matches!(self.context, FlushOutcome::Completed)
    }

    pub const fn iotlb_flushed(self) -> bool {
        self.old_instance_dead
            && self.binding_released
            && matches!(self.iotlb, FlushOutcome::Completed)
    }

    /// 两项失效必须分别回报完成且旧绑定已释放。
    pub const fn both_flushed(self) -> bool {
        self.context_flushed() && self.iotlb_flushed()
    }
}

/// 接管被拒绝的原因（调用方必须保留隔离资源且不得输出成功）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeoverRefusal {
    DeathNotSignalled,
    OldStillSubmittable,
    OldAlive,
    WorkerSpawnFailed,
    WorkerIdentityInvalid,
    WorkerPrepareFailed,
    WorkerTimeout,
    StopUnconfirmed,
    DmaUnconfirmed,
    SupervisorNotPermitted,
    GateRejected(GateError),
    BindRefused,
    ActivationFailed,
    DoneUnconfirmed,
}

impl ReuseGate {
    /// 用真实停止读回与真实 DMA 失效证据驱动复用门控；任一未确认则门控保持关闭。
    pub fn confirm_from_evidence(
        &mut self,
        stop_readback: u8,
        evidence: DmaInvalidationEvidence,
    ) -> Result<StopProof, GateError> {
        let stop_ok = self.confirm_device_stopped(stop_readback);
        let dma_ok =
            self.confirm_dma_invalidated(evidence.context_flushed(), evidence.iotlb_flushed());
        if stop_ok && dma_ok && self.proof.reusable() {
            Ok(self.proof)
        } else {
            Err(GateError::StopUnconfirmed)
        }
    }
}

fn validate_new_instance_cookie(
    epoch: u32,
    new_cookie: u64,
    old_cookie: u64,
    manager_cookie: u64,
) -> Result<(), GateError> {
    if new_cookie == 0 || old_cookie == 0 || manager_cookie == 0 {
        return Err(GateError::InvalidCookie);
    }
    if epoch <= 1 {
        return Err(GateError::StaleEpoch);
    }
    if old_cookie == manager_cookie || new_cookie == old_cookie || new_cookie == manager_cookie {
        return Err(GateError::DuplicateInstance);
    }
    Ok(())
}

/// 新实例身份校验：epoch 严格大于 1，完整 cookie 与旧实例和管理器都不同
/// （数值 task id 复用但 generation 不同是不同 cookie；同 id 同代次必须是旧实例）。
pub fn new_instance_identity(
    epoch: u32,
    new_cookie: u64,
    old_cookie: u64,
    manager_cookie: u64,
    domain_id: u16,
    audit_seq: u64,
) -> Result<DriverInstance, GateError> {
    validate_new_instance_cookie(epoch, new_cookie, old_cookie, manager_cookie)?;
    Ok(DriverInstance {
        instance_epoch: epoch,
        task: TaskIdentity::from_cookie(new_cookie),
        bdf: DEVICE_BDF,
        domain_id,
        quota_domain: new_cookie,
        audit_seq,
    })
}

/// 在已取得真实停止/DMA 确认的复用门控上绑定被授权的新实例身份；旧实例或
/// 管理器自身 cookie 永不能作为新实例绑定。
pub fn bind_authorized_instance(
    gate: &mut ReuseGate,
    epoch: u32,
    new_cookie: u64,
    old_cookie: u64,
    manager_cookie: u64,
) -> Result<(), GateError> {
    validate_new_instance_cookie(epoch, new_cookie, old_cookie, manager_cookie)?;
    gate.bind_new(epoch, new_cookie)
}

/// 接管第一步：先由监督者把旧实例判死并进入 Quiesce，确认旧实例已不能再提交
/// 或接收请求后才允许继续等待死亡/重绑。
pub fn begin_takeover(
    supervisor: &mut DriverSupervisor,
    slot: usize,
    old_epoch: u32,
    old_cookie: u64,
    now_ms: u64,
) -> Result<DriverEvent, TakeoverRefusal> {
    let event = supervisor
        .on_instance_death(slot, old_epoch, old_cookie, now_ms)
        .ok_or(TakeoverRefusal::DeathNotSignalled)?;
    if supervisor.accepts_submission(slot, old_epoch, old_cookie)
        || supervisor.accepts_request(slot, old_epoch, old_cookie)
    {
        return Err(TakeoverRefusal::OldStillSubmittable);
    }
    Ok(event)
}

/// 把真实设备停止读回与真实 DMA 失效结果分别送入监督者：只有各自证据到达
/// 才投递对应确认；两项齐备并产生 `Bind { epoch: 2, .. }` 许可才返回 epoch。
/// 任何超时/拒绝都不得被当作许可。
pub fn confirm_takeover(
    supervisor: &mut DriverSupervisor,
    slot: usize,
    old_epoch: u32,
    stop_readback: u8,
    evidence: DmaInvalidationEvidence,
) -> Result<u32, TakeoverRefusal> {
    let stop_ok = stop_readback == 0;
    let flush = evidence.both_flushed();
    // 重复调用幂等：已经在等待绑定且两项确认已接受时不重复审计或重新发布事件。
    if stop_ok
        && flush
        && supervisor.phase(slot) == Some(DriverPhase::AwaitingBind)
        && supervisor.resources_reusable(slot)
    {
        return Ok(REBOUND_EPOCH);
    }
    let mut event = None;
    if stop_ok && let Some(produced) = supervisor.confirm_device_stopped(slot, old_epoch) {
        event = Some(produced);
    }
    if flush && let Some(produced) = supervisor.confirm_dma_invalidated(slot, old_epoch) {
        event = Some(produced);
    }
    match event {
        Some(DriverEvent::Bind { slot: s, epoch, .. })
            if s as usize == slot && epoch == REBOUND_EPOCH && stop_ok =>
        {
            Ok(epoch)
        }
        Some(DriverEvent::Bind { .. }) | Some(DriverEvent::Stopped { .. }) => {
            if !flush {
                Err(TakeoverRefusal::DmaUnconfirmed)
            } else if !stop_ok {
                Err(TakeoverRefusal::StopUnconfirmed)
            } else {
                Err(TakeoverRefusal::SupervisorNotPermitted)
            }
        }
        Some(DriverEvent::Quiesce { .. }) | Some(DriverEvent::Isolated { .. }) | None => {
            if !flush {
                Err(TakeoverRefusal::DmaUnconfirmed)
            } else if !stop_ok {
                Err(TakeoverRefusal::StopUnconfirmed)
            } else {
                Err(TakeoverRefusal::SupervisorNotPermitted)
            }
        }
    }
}

/// 旧实例身份（真实旧 cookie、旧队列代次与旧头描述符）构造的迟到完成必须由
/// 当前实例门控拒绝；返回实际判定给调用方检查。
pub fn classify_late_completion(
    gate: &mut CompletionGate,
    old_cookie: u64,
    old_queue_generation: u32,
    old_head: u16,
) -> CompletionVerdict {
    gate.observe(RequestIdentity {
        instance_cookie: old_cookie,
        queue_generation: old_queue_generation,
        head: old_head,
    })
}

pub const fn late_completion_rejected(verdict: CompletionVerdict) -> bool {
    matches!(verdict, CompletionVerdict::RejectStaleGeneration)
}

/// Worker 阶段 1 载荷：`tag(48..63) | readback(0..8) | did(8..24) |
/// retries(24..40) | pending_observed(40)`。
pub const fn prepared_payload(
    stop_readback: u8,
    domain_id: u16,
    retries: u32,
    pending_observed: bool,
) -> u64 {
    DRIVER_DEATH_PREPARED_TAG
        | (stop_readback as u64)
        | ((domain_id as u64) << 8)
        | (((retries & 0xffff) as u64) << 24)
        | ((pending_observed as u64) << 40)
}

pub const fn decode_prepared(payload: u64) -> Option<(u8, u16, u32, bool)> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_PREPARED_TAG {
        return None;
    }
    Some((
        (payload & 0xff) as u8,
        ((payload >> 8) & 0xffff) as u16,
        ((payload >> 24) & 0xffff) as u32,
        (payload >> 40) & 1 != 0,
    ))
}

pub const fn prepare_failed_payload(reason: u8) -> u64 {
    DRIVER_DEATH_PREPARE_FAILED_TAG | (reason as u64)
}

pub const fn decode_prepare_failed(payload: u64) -> Option<u8> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_PREPARE_FAILED_TAG {
        return None;
    }
    Some((payload & 0xff) as u8)
}

/// 管理器的监督许可载荷：`tag(48..63) | old_head(0..16) |
/// old_queue_generation(16..32) | epoch(32..40)`。
pub const fn activate_payload(old_head: u16, old_queue_generation: u32, epoch: u32) -> u64 {
    DRIVER_DEATH_ACTIVATE_TAG
        | (old_head as u64)
        | (((old_queue_generation & 0xffff) as u64) << 16)
        | (((epoch & 0xff) as u64) << 32)
}

pub const fn decode_activate(payload: u64) -> Option<(u16, u32, u32)> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_ACTIVATE_TAG {
        return None;
    }
    Some((
        (payload & 0xffff) as u16,
        ((payload >> 16) & 0xffff) as u32,
        ((payload >> 32) & 0xff) as u32,
    ))
}

const fn verdict_code(verdict: CompletionVerdict) -> u8 {
    match verdict {
        CompletionVerdict::Accept => 0,
        CompletionVerdict::RejectStaleGeneration => 1,
        CompletionVerdict::RejectStaleQueueGeneration => 2,
        CompletionVerdict::RejectUnknownHead => 3,
        CompletionVerdict::RejectDuplicate => 4,
    }
}

const fn verdict_from_code(code: u8) -> Option<CompletionVerdict> {
    match code {
        0 => Some(CompletionVerdict::Accept),
        1 => Some(CompletionVerdict::RejectStaleGeneration),
        2 => Some(CompletionVerdict::RejectStaleQueueGeneration),
        3 => Some(CompletionVerdict::RejectUnknownHead),
        4 => Some(CompletionVerdict::RejectDuplicate),
        _ => None,
    }
}

/// Worker 完成载荷：`tag(48..63) | flags(0..8: bit0 activated, bit1 read_ok,
/// bit2 closed) | verdict(8..16) | did(16..32) | qgen(32..40)`。
#[allow(clippy::too_many_arguments)]
pub const fn done_payload(
    activated: bool,
    read_ok: bool,
    closed: bool,
    verdict: CompletionVerdict,
    domain_id: u16,
    queue_generation: u32,
) -> u64 {
    let flags = (activated as u64) | ((read_ok as u64) << 1) | ((closed as u64) << 2);
    DRIVER_DEATH_DONE_TAG
        | flags
        | ((verdict_code(verdict) as u64) << 8)
        | ((domain_id as u64) << 16)
        | (((queue_generation & 0xff) as u64) << 32)
}

/// DMA 页物理地址载荷：`tag(48..63 = 0xDD07+index) | phys(0..48)`。
pub const fn dma_phys_payload(index: u8, phys: u64) -> u64 {
    ((DMA_PHYS_TAG_BASE + index as u64) << 48) | (phys & 0x0000_ffff_ffff_ffff)
}

pub const fn decode_dma_phys(payload: u64) -> Option<(u8, u64)> {
    let tag = payload >> 48;
    if tag < DMA_PHYS_TAG_BASE || tag > DMA_PHYS_TAG_BASE + 4 {
        return None;
    }
    Some((
        (tag - DMA_PHYS_TAG_BASE) as u8,
        payload & 0x0000_ffff_ffff_ffff,
    ))
}

/// Worker 回显收到的旧 phys：`tag(48..63 = 0xDD0D+index) | phys(0..48)`。
pub const fn pins_payload(index: u8, phys: u64) -> u64 {
    ((PINS_TAG_BASE + index as u64) << 48) | (phys & 0x0000_ffff_ffff_ffff)
}

pub const fn decode_pins(payload: u64) -> Option<(u8, u64)> {
    let tag = payload >> 48;
    if tag < PINS_TAG_BASE || tag > PINS_TAG_BASE + 4 {
        return None;
    }
    Some(((tag - PINS_TAG_BASE) as u8, payload & 0x0000_ffff_ffff_ffff))
}

pub const fn guard_report_payload(mask: u8, count: u8) -> u64 {
    DRIVER_DEATH_GUARD_TAG | (mask as u64) | ((count as u64) << 8)
}

pub const fn decode_guard_report(payload: u64) -> Option<(u8, u8)> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_GUARD_TAG {
        return None;
    }
    Some(((payload & 0xff) as u8, ((payload >> 8) & 0xff) as u8))
}

pub const fn guard_phys_payload(index: u8, phys: u64) -> u64 {
    ((GUARD_PHYS_TAG_BASE + index as u64) << 48) | (phys & 0x0000_ffff_ffff_ffff)
}

pub const fn decode_guard_phys(payload: u64) -> Option<(u8, u64)> {
    let tag = payload >> 48;
    if tag < GUARD_PHYS_TAG_BASE || tag > GUARD_PHYS_TAG_BASE + 9 {
        return None;
    }
    Some((
        (tag - GUARD_PHYS_TAG_BASE) as u8,
        payload & 0x0000_ffff_ffff_ffff,
    ))
}

/// Worker 激活阶段诊断载荷：`tag(48..63) | stage(0..8)`。
pub const fn stage_payload(stage: u8) -> u64 {
    DRIVER_DEATH_STAGE_TAG | (stage as u64)
}

pub const fn decode_stage(payload: u64) -> Option<u8> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_STAGE_TAG {
        return None;
    }
    Some((payload & 0xff) as u8)
}

pub const fn decode_done(payload: u64) -> Option<(bool, bool, bool, CompletionVerdict, u16, u32)> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_DONE_TAG {
        return None;
    }
    let flags = payload & 0xff;
    let verdict = match verdict_from_code(((payload >> 8) & 0xff) as u8) {
        Some(verdict) => verdict,
        None => return None,
    };
    Some((
        flags & 1 != 0,
        flags & 2 != 0,
        flags & 4 != 0,
        verdict,
        ((payload >> 16) & 0xffff) as u16,
        ((payload >> 32) & 0xff) as u32,
    ))
}

/// 迟到完成判定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionVerdict {
    Accept,
    RejectStaleGeneration,
    RejectStaleQueueGeneration,
    RejectUnknownHead,
    RejectDuplicate,
}

/// 队列完成门控：把完成归因到当前实例 cookie、当前队列代次与在途头描述符。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionGate {
    current_cookie: u64,
    queue_generation: u32,
    pending: Option<RequestIdentity>,
    harvested: Option<RequestIdentity>,
}

impl CompletionGate {
    pub const fn new(instance: DriverInstance, queue_generation: u32) -> Self {
        Self {
            current_cookie: instance.task.cookie(),
            queue_generation,
            pending: None,
            harvested: None,
        }
    }

    pub fn arm(&mut self, request: RequestIdentity) -> Result<(), CompletionVerdict> {
        if request.instance_cookie != self.current_cookie {
            return Err(CompletionVerdict::RejectStaleGeneration);
        }
        if request.queue_generation != self.queue_generation {
            return Err(CompletionVerdict::RejectStaleQueueGeneration);
        }
        if self.pending.is_some() || self.harvested == Some(request) {
            return Err(CompletionVerdict::RejectDuplicate);
        }
        self.pending = Some(request);
        Ok(())
    }

    pub fn observe(&mut self, completion: RequestIdentity) -> CompletionVerdict {
        if completion.instance_cookie != self.current_cookie {
            return CompletionVerdict::RejectStaleGeneration;
        }
        if completion.queue_generation != self.queue_generation {
            return CompletionVerdict::RejectStaleQueueGeneration;
        }
        if self.harvested == Some(completion) {
            return CompletionVerdict::RejectDuplicate;
        }
        if self.pending != Some(completion) {
            return CompletionVerdict::RejectUnknownHead;
        }
        self.pending = None;
        self.harvested = Some(completion);
        CompletionVerdict::Accept
    }
}

/// 服务请求/回复身份判定（disk_service 使用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyVerdict {
    Accept,
    RejectStaleGeneration,
    RejectWrongSender,
    RejectStaleSequence,
}

/// 校验单客户端请求：完整 cookie（含 generation）必须与当前客户端一致，
/// 同 id 旧代次明确区分；序号必须恰好为 `current_seq + 1`。
pub fn classify_request(
    sender_cookie: u64,
    expected_client_cookie: u64,
    seq: u32,
    current_seq: u32,
) -> ReplyVerdict {
    if sender_cookie != expected_client_cookie {
        if sender_cookie as u32 == expected_client_cookie as u32 {
            return ReplyVerdict::RejectStaleGeneration;
        }
        return ReplyVerdict::RejectWrongSender;
    }
    if seq == 0 || current_seq.checked_add(1) != Some(seq) {
        return ReplyVerdict::RejectStaleSequence;
    }
    ReplyVerdict::Accept
}

/// 盘侧容量边界分类：区分域配额、账本租约槽、设备队列与协议/设备错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapacityClass {
    Admitted,
    DomainQuota { dimension: IoDimension },
    GlobalQuota { dimension: IoDimension },
    FailStopped,
    LeaseTableFull,
    DomainTableFull,
    DeviceQueueFull,
    DeviceTimeout,
    DeviceError,
    InvalidInput,
}

impl CapacityClass {
    /// 非零类别码；只写本地控制页诊断字，不改变既有失败位协议。
    pub const fn code(self) -> u32 {
        match self {
            Self::Admitted => 0,
            Self::DomainQuota { .. } => 1,
            Self::GlobalQuota { .. } => 2,
            Self::FailStopped => 3,
            Self::LeaseTableFull => 4,
            Self::DomainTableFull => 5,
            Self::DeviceQueueFull => 6,
            Self::DeviceTimeout => 7,
            Self::DeviceError => 8,
            Self::InvalidInput => 9,
        }
    }
}

/// 准入失败分类。域额度与账本槽位不得混为同一错误。
pub const fn classify_admission(error: IoQuotaError) -> CapacityClass {
    match error {
        IoQuotaError::DomainExhausted { dimension, .. } => CapacityClass::DomainQuota { dimension },
        IoQuotaError::GlobalExhausted { dimension } => CapacityClass::GlobalQuota { dimension },
        IoQuotaError::FailStopped => CapacityClass::FailStopped,
        IoQuotaError::LeaseTableFull => CapacityClass::LeaseTableFull,
        IoQuotaError::DomainTableFull => CapacityClass::DomainTableFull,
        IoQuotaError::EmptyRequest
        | IoQuotaError::UnknownLease { .. }
        | IoQuotaError::InvalidActual => CapacityClass::InvalidInput,
    }
}

/// 设备提交失败分类；`queue_full` 来自驱动对提交返回 `Error::Again` 的归因。
pub const fn classify_submit_error(error: Error, queue_full: bool) -> CapacityClass {
    match error {
        Error::Again if queue_full => CapacityClass::DeviceQueueFull,
        Error::Again => CapacityClass::DeviceTimeout,
        Error::InvalidInput => CapacityClass::InvalidInput,
        _ => CapacityClass::DeviceError,
    }
}

/// R4：存活动态应用的连续性状态（同一镜像内的原应用实例，不重启）。
///
/// 原应用在驱动死亡前后保持自己的完整 Task cookie、TLS 累积值、库初始化计数
/// （必须仍为 1，不重新初始化）、未决请求身份与已提交状态。恢复后由应用自己
/// 核对上述字段，再提交内容不同的新请求。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicApp {
    pub cookie: u64,
    pub tls_value: u64,
    pub init_count: u32,
    pub pending_request: Option<ClientRequestId>,
    pub committed_block: u64,
    pub committed_value: u64,
}

/// 动态共享库初始 TLS 值（与 7-E 原生变体一致的固定夹具值）。
pub const DYN_TLS_INITIAL: u64 = 5;

impl DynamicApp {
    pub const fn start(cookie: u64) -> Self {
        Self {
            cookie,
            tls_value: DYN_TLS_INITIAL,
            init_count: 1,
            pending_request: None,
            committed_block: 0,
            committed_value: 0,
        }
    }

    /// 调用一次共享库（累加 TLS）；返回新累积值。
    pub fn lib_call(&mut self, delta: u64) -> u64 {
        self.tls_value = self.tls_value.wrapping_add(delta);
        self.tls_value
    }

    pub fn request_id(&self, sequence: u64) -> ClientRequestId {
        ClientRequestId {
            client_cookie: self.cookie,
            client_seq: sequence,
        }
    }
}

/// 6-G 请求身份对应的操作类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestOp {
    Read,
    Write,
}

/// 替代服务维护的请求记录（与 DG-5 请求表状态一致，另存内容与执行计数）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveredRequest {
    pub id: ClientRequestId,
    pub op: RequestOp,
    pub block: u64,
    pub value: u64,
    pub state: RequestState,
    pub result_value: u64,
    /// 实际执行（读或写副作用）次数；查询/重试不得增加。
    pub executions: u32,
    /// 最近一次执行该请求的服务实例 epoch。
    pub served_epoch: u32,
}

/// 请求查询/提交的协议结局。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestOutcome {
    Complete { status: i32, value: u64 },
    InProgress,
    Unknown { status: Option<i32> },
    NotFound,
}

/// 受理结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveredAdmit {
    New,
    Existing(RequestState),
    Conflict,
    TableFull,
}

pub const MAX_RECOVERED_REQUESTS: usize = 8;
/// 恢复模型跟踪的块数（块号 0..7；足够区分已提交块、在途读块与新写块）。
pub const RECOVERED_BLOCKS: u64 = 8;

/// 跨服务实例保留的持久状态（块内容、请求记录、独立副作用计数）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersistentRecoveryState {
    pub blocks: [u64; RECOVERED_BLOCKS as usize],
    entries: [Option<RecoveredRequest>; MAX_RECOVERED_REQUESTS],
    /// 独立核对的目标状态变化次数：只在写副作用真正落到块存储时加一。
    pub side_effects: u32,
}

impl PersistentRecoveryState {
    pub const fn initial() -> Self {
        let mut blocks = [0u64; RECOVERED_BLOCKS as usize];
        blocks[0] = 0x0123_4567_89ab_cdef;
        blocks[1] = 0x1111_1111_1111_1111;
        Self {
            blocks,
            entries: [None; MAX_RECOVERED_REQUESTS],
            side_effects: 0,
        }
    }

    pub fn request(&self, id: ClientRequestId) -> Option<RecoveredRequest> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.id == id)
            .copied()
    }

    fn request_mut(&mut self, id: ClientRequestId) -> Option<&mut RecoveredRequest> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|entry| entry.id == id)
    }

    /// 按原身份查询已有请求状态。
    pub fn query(&self, id: ClientRequestId) -> RequestOutcome {
        let Some(entry) = self.request(id) else {
            return RequestOutcome::NotFound;
        };
        match entry.state {
            RequestState::Admitted => RequestOutcome::InProgress,
            RequestState::EffectPending => RequestOutcome::Unknown { status: None },
            RequestState::Unknown { status } => RequestOutcome::Unknown {
                status: Some(status),
            },
            RequestState::Complete { status } => RequestOutcome::Complete {
                status,
                value: entry.result_value,
            },
        }
    }
}

/// 服务/实例身份与资源序号记录：服务 epoch、驱动实例完整 cookie、映射与租约
/// 序号、监督审计序号、另一域完成数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceIdentityRecord {
    pub epoch: u32,
    pub instance_cookie: u64,
    pub mapping_seq: u64,
    pub lease_seq: u64,
    pub audit_seq: u64,
    pub other_domain_completions: u64,
}

/// 替代服务实例：持有本实例身份与共享的持久请求/块状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryService {
    pub identity: ServiceIdentityRecord,
    pub state: PersistentRecoveryState,
}

impl RecoveryService {
    pub const fn new(identity: ServiceIdentityRecord, state: PersistentRecoveryState) -> Self {
        Self { identity, state }
    }

    /// 以新服务 epoch/实例身份重启，保留持久请求与块内容（不保留旧实例运行时）。
    pub const fn restart(&self, identity: ServiceIdentityRecord) -> Self {
        Self {
            identity,
            state: self.state,
        }
    }

    /// 受理新请求或命中同身份既有记录；同身份不同操作/内容为冲突。
    pub fn admit(
        &mut self,
        id: ClientRequestId,
        op: RequestOp,
        block: u64,
        value: u64,
    ) -> RecoveredAdmit {
        if let Some(entry) = self.state.request(id) {
            return if entry.op == op && entry.block == block && entry.value == value {
                RecoveredAdmit::Existing(entry.state)
            } else {
                RecoveredAdmit::Conflict
            };
        }
        let Some(slot) = self.state.entries.iter().position(Option::is_none) else {
            return RecoveredAdmit::TableFull;
        };
        self.state.entries[slot] = Some(RecoveredRequest {
            id,
            op,
            block,
            value,
            state: RequestState::Admitted,
            result_value: 0,
            executions: 0,
            served_epoch: 0,
        });
        RecoveredAdmit::New
    }

    /// 执行一次读（无副作用；同 id 已有结果时只返回既有结果，不重执行）。
    pub fn execute_read(&mut self, id: ClientRequestId) -> RequestOutcome {
        let epoch = self.identity.epoch;
        let blocks = self.state.blocks;
        let Some(entry) = self.state.request(id) else {
            return RequestOutcome::NotFound;
        };
        if entry.op != RequestOp::Read {
            return RequestOutcome::Unknown { status: None };
        }
        match entry.state {
            RequestState::Complete { status } => RequestOutcome::Complete {
                status,
                value: entry.result_value,
            },
            RequestState::Admitted => {
                if entry.block >= RECOVERED_BLOCKS {
                    return RequestOutcome::Unknown { status: None };
                }
                let value = blocks[entry.block as usize];
                if let Some(entry) = self.state.request_mut(id) {
                    entry.state = RequestState::Complete { status: 0 };
                    entry.result_value = value;
                    entry.executions += 1;
                    entry.served_epoch = epoch;
                }
                RequestOutcome::Complete { status: 0, value }
            }
            RequestState::EffectPending => RequestOutcome::Unknown { status: None },
            RequestState::Unknown { status } => RequestOutcome::Unknown {
                status: Some(status),
            },
        }
    }

    /// 执行一次写副作用并把记录推进到“副作用已发生、结果未落盘”。
    /// 同一请求不得重复执行（状态非 Admitted 时返回 false）。
    pub fn apply_write_effect(&mut self, id: ClientRequestId, block: u64, value: u64) -> bool {
        let epoch = self.identity.epoch;
        let Some(entry) = self.state.request(id) else {
            return false;
        };
        if entry.op != RequestOp::Write
            || entry.block != block
            || entry.value != value
            || entry.state != RequestState::Admitted
            || block >= RECOVERED_BLOCKS
        {
            return false;
        }
        self.state.blocks[block as usize] = value;
        self.state.side_effects += 1;
        if let Some(entry) = self.state.request_mut(id) {
            entry.state = RequestState::EffectPending;
            entry.executions += 1;
            entry.served_epoch = epoch;
        }
        true
    }

    /// 结果落盘成功：写请求从 EffectPending 推进到 Complete；重复落盘被拒绝。
    pub fn persist_result(&mut self, id: ClientRequestId, status: i32) -> bool {
        let Some(entry) = self.state.request(id) else {
            return false;
        };
        if entry.state != RequestState::EffectPending {
            return false;
        }
        if let Some(entry) = self.state.request_mut(id) {
            entry.state = RequestState::Complete { status };
            entry.result_value = entry.value;
        }
        true
    }

    /// 已生效但结果未落盘的写：按可查询事实（目标块回读）裁定。回读与效果内容
    /// 一致则判已生效并完成记录；否则登记协议 `Unknown`，绝不重放副作用。
    pub fn adjudicate_effect_pending(
        &mut self,
        id: ClientRequestId,
        readback: Option<u64>,
        unknown_status: i32,
    ) -> RequestOutcome {
        let Some(entry) = self.state.request(id) else {
            return RequestOutcome::NotFound;
        };
        if entry.state != RequestState::EffectPending {
            return self.state.query(id);
        }
        if readback == Some(entry.value) && entry.block < RECOVERED_BLOCKS {
            let value = self.state.blocks[entry.block as usize];
            if let Some(entry) = self.state.request_mut(id) {
                entry.state = RequestState::Complete { status: 0 };
                entry.result_value = value;
            }
            RequestOutcome::Complete { status: 0, value }
        } else {
            if let Some(entry) = self.state.request_mut(id) {
                entry.state = RequestState::Unknown {
                    status: unknown_status,
                };
            }
            RequestOutcome::Unknown {
                status: Some(unknown_status),
            }
        }
    }

    /// 同身份重试/查询：已有结果返回一次既有结果，Unknown 不重放，绝不二次执行。
    pub fn resubmit(&mut self, id: ClientRequestId) -> RequestOutcome {
        match self.state.query(id) {
            RequestOutcome::InProgress => {
                let entry = self.state.request(id);
                if let Some(entry) = entry
                    && entry.op == RequestOp::Read
                {
                    return self.execute_read(id);
                }
                RequestOutcome::InProgress
            }
            other => other,
        }
    }

    pub fn query(&self, id: ClientRequestId) -> RequestOutcome {
        self.state.query(id)
    }
}

/// R4：Ready 语义裁定。`ProbeEnd` 只表示接管探针完成（读回、关闭设备、旧段
/// 结算成功）；`ServiceReady` 还必须有一条 Ready 之后由外部客户端（非 worker
/// 自身）经替代服务 epoch 完成的新请求证据。重复外部请求不产生第二条证据。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceReadiness {
    ProbeEnd,
    ServiceReady,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadinessEvidence {
    pub request: ClientRequestId,
    pub served_epoch: u32,
    pub side_effects: u32,
    pub mapping_seq: u64,
    pub lease_seq: u64,
    pub audit_seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceReadyGate {
    state: ServiceReadiness,
    evidence: Option<ReadinessEvidence>,
}

impl Default for ServiceReadyGate {
    fn default() -> Self {
        Self::new()
    }
}

impl ServiceReadyGate {
    pub const fn new() -> Self {
        Self {
            state: ServiceReadiness::ProbeEnd,
            evidence: None,
        }
    }

    /// `on_instance_ready`/`done=1` 之后仍只是探针结束，不代表服务可用。
    pub const fn state(&self) -> ServiceReadiness {
        self.state
    }

    pub const fn evidence(&self) -> Option<ReadinessEvidence> {
        self.evidence
    }

    /// 记录一条在探针结束后由外部客户端发起并完成的请求；worker 自读
    /// （请求 cookie 等于新实例 cookie）、旧服务 epoch 或零 cookie 均不计入。
    #[allow(clippy::too_many_arguments)]
    pub fn on_completed_request(
        &mut self,
        request: ClientRequestId,
        served_epoch: u32,
        expected_epoch: u32,
        side_effects: u32,
        identity: &ServiceIdentityRecord,
    ) -> bool {
        if self.state == ServiceReadiness::ServiceReady
            || request.client_cookie == 0
            || request.client_cookie == identity.instance_cookie
            || served_epoch != expected_epoch
            || identity.epoch != expected_epoch
        {
            return false;
        }
        self.state = ServiceReadiness::ServiceReady;
        self.evidence = Some(ReadinessEvidence {
            request,
            served_epoch,
            side_effects,
            mapping_seq: identity.mapping_seq,
            lease_seq: identity.lease_seq,
            audit_seq: identity.audit_seq,
        });
        true
    }
}

/// R4 QEMU 路径角色标记（本地常量，不进 `protocol.rs`）：独立存活应用与另一域
/// 任务均复用 BETA 代码段但使用不同 `TaskSpec.name` 角色标记。
#[cfg(feature = "driver-manager-loss")]
pub const CUSTODIAN_NAME: u64 = 0x4444_544b_0001_0005;
#[cfg(feature = "driver-manager-loss")]
const ISOLATED_NOTICE: u64 = 0xdd30_0000_0000_0005;
#[cfg(feature = "driver-manager-settle")]
const UNREGISTERED: u64 = 0xdd31_0000_0000_0000;

#[cfg(feature = "driver-manager-settle")]
fn released_prefix(payload: u64) -> Option<usize> {
    match payload.checked_sub(UNREGISTERED)? {
        n @ 0..=5 => Some(n as usize),
        _ => None,
    }
}
pub const DYNAMIC_APP_NAME: u64 = 0x4444_544b_0001_0003;
pub const OTHER_DOMAIN_NAME: u64 = 0x4444_544b_0001_0004;

/// R4 本地消息 tag（高 16 位，`driver-death-r4` 构建；不改 `protocol.rs`）。
pub const DRIVER_DEATH_R4_REQUEST_TAG: u64 = 0xDD20_0000_0000_0000;
pub const DRIVER_DEATH_R4_REPLY_TAG: u64 = 0xDD21_0000_0000_0000;
pub const DRIVER_DEATH_R4_WAITING_TAG: u64 = 0xDD22_0000_0000_0000;
pub const DRIVER_DEATH_R4_EXEC_TAG: u64 = 0xDD23_0000_0000_0000;
pub const DRIVER_DEATH_R4_RESULT_TAG: u64 = 0xDD24_0000_0000_0000;
pub const DRIVER_DEATH_R4_SERVICE_OPEN_TAG: u64 = 0xDD25_0000_0000_0000;
pub const DRIVER_DEATH_R4_COOKIE_TAG: u64 = 0xDD26_0000_0000_0000;
pub const DRIVER_DEATH_R4_RESUME_TAG: u64 = 0xDD27_0000_0000_0000;
pub const DRIVER_DEATH_R4_REPLY_LOST_TAG: u64 = 0xDD28_0000_0000_0000;
pub const DRIVER_DEATH_R4_STOP_TAG: u64 = 0xDD29_0000_0000_0000;
pub const DRIVER_DEATH_R4_STOPPED_TAG: u64 = 0xDD2A_0000_0000_0000;
pub const DRIVER_DEATH_R4_EVENT_TAG: u64 = 0xDD2B_0000_0000_0000;
pub const DRIVER_DEATH_R4_OTHER_PING_TAG: u64 = 0xDD2C_0000_0000_0000;
pub const DRIVER_DEATH_R4_OTHER_ACK_TAG: u64 = 0xDD2D_0000_0000_0000;
pub const R4_REVOKE_START: u64 = 0xDD2F_0000_0000_0000;
pub const R4_REVOKE_DONE: u64 = R4_REVOKE_START | 1;
pub const R4_REVOKE_FAILED: u64 = R4_REVOKE_START | 2;
pub const DRIVER_DEATH_R4_OLD_EVENT_TAG: u64 = 0xDD2E_0000_0000_0000;

/// One revocation per takeover. Only the manager may start the window,
/// after observing death. A rejected transition permanently closes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RevocationWindow {
    #[default]
    Idle,
    Pending,
    Confirmed,
    Closed,
    Failed,
}

impl RevocationWindow {
    fn advance(&mut self, expected: Self, next: Self) -> bool {
        if *self != expected {
            *self = Self::Failed;
            return false;
        }
        *self = next;
        true
    }

    pub fn start(&mut self) -> bool {
        self.advance(Self::Idle, Self::Pending)
    }

    /// Caller authenticates the other domain's task generation first.
    pub fn acknowledge(&mut self, payload: u64) -> bool {
        if payload != R4_REVOKE_DONE {
            *self = Self::Failed;
            return false;
        }
        self.advance(Self::Pending, Self::Confirmed)
    }

    pub fn close(&mut self) -> bool {
        self.advance(Self::Confirmed, Self::Closed)
    }
}

#[test]
fn revocation_window_requires_exactly_one_success_between_death_and_open() {
    let mut window = RevocationWindow::default();
    assert!(!window.acknowledge(R4_REVOKE_DONE));
    assert!(!window.start());
    let mut pending = RevocationWindow::default();
    assert!(pending.start());
    let mut missing = pending;
    assert!(!missing.close());
    assert!(!missing.acknowledge(R4_REVOKE_DONE));
    let mut failed = pending;
    assert!(!failed.acknowledge(R4_REVOKE_FAILED));
    assert!(!failed.acknowledge(R4_REVOKE_DONE));
    assert!(!failed.close());
    assert!(pending.acknowledge(R4_REVOKE_DONE));
    let mut duplicate = pending;
    assert!(!duplicate.acknowledge(R4_REVOKE_DONE));
    assert!(!duplicate.close());
    assert!(pending.close());
    assert!(!pending.acknowledge(R4_REVOKE_DONE));
    assert!(!pending.close());
}

/// R4 请求操作码。
pub const R4_OP_READ: u8 = 0;
pub const R4_OP_WRITE: u8 = 1;
pub const R4_OP_ARM_READ: u8 = 2;
pub const R4_OP_WRITE_UNKNOWN: u8 = 3;
pub const R4_OP_ADJUDICATE: u8 = 4;

/// R4 应用/旧探针事件码。
pub const R4_OLD_EVENT_PROBE: u8 = 1;
pub const R4_OLD_EVENT_BIND: u8 = 2;
pub const R4_OLD_EVENT_ARMED: u8 = 3;
pub const R4_EVENT_APP_UP: u8 = 1;
pub const R4_EVENT_APP_COMMITTED: u8 = 2;
pub const R4_EVENT_APP_CHECKED: u8 = 3;
pub const R4_EVENT_APP_OLD_OK: u8 = 4;
pub const R4_EVENT_APP_COMMITTED_OK: u8 = 5;
pub const R4_EVENT_APP_NEW_OK: u8 = 6;
pub const R4_EVENT_APP_EXISTING_OK: u8 = 7;
pub const R4_EVENT_APP_UNKNOWN_OK: u8 = 8;
pub const R4_EVENT_APP_NO_REPLAY_OK: u8 = 9;
pub const R4_EVENT_APP_ADJUDICATED_OK: u8 = 10;
pub const R4_EVENT_APP_DONE: u8 = 11;
pub const R4_EVENT_ELF_DONE: u8 = 12;
pub const R4_EVENT_FAIL: u8 = 0x7f;

/// 请求/结果载荷中的 20 位内容值掩码。
pub const R4_VALUE_MASK: u32 = 0x000f_ffff;
/// R4 服务阶段（Serving）的有界期限（100 Hz tick，约 20 s）。
pub const R4_SERVICE_TIMEOUT_TICKS: u64 = 2_000;

/// 请求/执行载荷：`tag(48..63) | seq(0..16) | op(16..20) | block(20..24) | value(24..44)`。
pub const fn r4_request_like_payload(tag: u64, seq: u16, op: u8, block: u8, value: u32) -> u64 {
    tag | (seq as u64)
        | (((op & 0xf) as u64) << 16)
        | (((block & 0xf) as u64) << 20)
        | (((value & R4_VALUE_MASK) as u64) << 24)
}

pub const fn r4_request_payload(seq: u16, op: u8, block: u8, value: u32) -> u64 {
    r4_request_like_payload(DRIVER_DEATH_R4_REQUEST_TAG, seq, op, block, value)
}

pub const fn r4_exec_payload(seq: u16, op: u8, block: u8, value: u32) -> u64 {
    r4_request_like_payload(DRIVER_DEATH_R4_EXEC_TAG, seq, op, block, value)
}

pub const fn decode_r4_request_like(payload: u64, tag: u64) -> Option<(u16, u8, u8, u32)> {
    if payload & 0xffff_0000_0000_0000 != tag {
        return None;
    }
    Some((
        (payload & 0xffff) as u16,
        ((payload >> 16) & 0xf) as u8,
        ((payload >> 20) & 0xf) as u8,
        ((payload >> 24) & R4_VALUE_MASK as u64) as u32,
    ))
}

/// 结果/回复载荷：`tag(48..63) | seq(0..16) | status(16..24) | value(24..44) |
/// effects(44..48)`；`effects` 是服务侧独立累计的实际写副作用次数（低 4 位）。
pub const fn r4_result_like_payload(
    tag: u64,
    seq: u16,
    status: u8,
    value: u32,
    effects: u8,
) -> u64 {
    tag | (seq as u64)
        | ((status as u64) << 16)
        | (((value & R4_VALUE_MASK) as u64) << 24)
        | (((effects & 0xf) as u64) << 44)
}

pub const fn r4_result_payload(seq: u16, status: u8, value: u32, effects: u8) -> u64 {
    r4_result_like_payload(DRIVER_DEATH_R4_RESULT_TAG, seq, status, value, effects)
}

pub const fn r4_reply_payload(seq: u16, status: u8, value: u32, effects: u8) -> u64 {
    r4_result_like_payload(DRIVER_DEATH_R4_REPLY_TAG, seq, status, value, effects)
}

pub const fn decode_r4_result_like(payload: u64, tag: u64) -> Option<(u16, u8, u32, u8)> {
    if payload & 0xffff_0000_0000_0000 != tag {
        return None;
    }
    Some((
        (payload & 0xffff) as u16,
        ((payload >> 16) & 0xff) as u8,
        ((payload >> 24) & R4_VALUE_MASK as u64) as u32,
        ((payload >> 44) & 0xf) as u8,
    ))
}

/// Service open 载荷：`tag(48..63) | flags(0..8: bit0 activated, bit1 read_ok,
/// bit2 late_ok, bit3 released_guards) | did(8..24) | qgen(24..32)`。
pub const fn r4_service_open_payload(
    activated: bool,
    read_ok: bool,
    late_ok: bool,
    released: bool,
    domain_id: u16,
    queue_generation: u32,
) -> u64 {
    let flags = (activated as u64)
        | ((read_ok as u64) << 1)
        | ((late_ok as u64) << 2)
        | ((released as u64) << 3);
    DRIVER_DEATH_R4_SERVICE_OPEN_TAG
        | flags
        | ((domain_id as u64) << 8)
        | (((queue_generation & 0xff) as u64) << 24)
}

pub const fn decode_r4_service_open(payload: u64) -> Option<(bool, bool, bool, bool, u16, u32)> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_R4_SERVICE_OPEN_TAG {
        return None;
    }
    let flags = payload & 0xff;
    Some((
        flags & 1 != 0,
        flags & 2 != 0,
        flags & 4 != 0,
        flags & 8 != 0,
        ((payload >> 8) & 0xffff) as u16,
        ((payload >> 24) & 0xff) as u32,
    ))
}

/// 应用 cookie 分片载荷：`tag(48..63) | part(32) | chunk32(0..32)`。
pub const fn r4_cookie_part_payload(part: u8, chunk: u32) -> u64 {
    DRIVER_DEATH_R4_COOKIE_TAG | ((part as u64 & 1) << 32) | (chunk as u64)
}

pub const fn decode_r4_cookie_part(payload: u64) -> Option<(u8, u32)> {
    if payload & 0xffff_0000_0000_0000 != DRIVER_DEATH_R4_COOKIE_TAG {
        return None;
    }
    Some((((payload >> 32) & 1) as u8, (payload & 0xffff_ffff) as u32))
}

pub const fn r4_event_payload(tag: u64, event: u8) -> u64 {
    tag | (event as u64)
}

pub const fn decode_r4_event_tag(payload: u64, tag: u64) -> Option<u8> {
    if payload & 0xffff_0000_0000_0000 != tag {
        return None;
    }
    Some((payload & 0xff) as u8)
}

/// R4 写模式：8 字节小端值重复填满块缓冲；读回取前 8 字节并掩到 20 位。
pub fn r4_write_pattern<const N: usize>(value: u32) -> [u8; N] {
    let bytes = ((value & R4_VALUE_MASK) as u64).to_le_bytes();
    let mut out = [0u8; N];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = bytes[index % 8];
    }
    out
}

pub fn r4_block_value(bytes: &[u8]) -> u32 {
    if bytes.len() < 8 {
        return 0;
    }
    let mut word = [0u8; 8];
    word.copy_from_slice(&bytes[..8]);
    (u64::from_le_bytes(word) as u32) & R4_VALUE_MASK
}

#[derive(Default, PartialEq)]
enum Reservation {
    #[default]
    Collecting,
    Registered,
    Releasing,
}

/// 单个旧段的结算状态（按不可重复的成功步骤推进）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SegmentSlotState {
    /// No capability was received for this slot.
    Unreceived = 0,
    /// Segment capability still held; destroy pending.
    Held,
    /// Segment destroyed; capability drop pending.
    DestroyedPendingDrop,
    /// Segment destroyed and capability dropped; slot released.
    Released,
}

/// Manager-side ownership of the five inherited segments. Keep progress
/// across partial failures: a failed cap drop must never repeat destruction.
#[derive(Default)]
pub struct GuardSettlement {
    // Keep ordered identities after drop. Never use these values for syscalls.
    identities: [u64; 5],
    caps: [Option<prima_runtime::Capability>; 5],
    phase: Reservation,
    destroyed: [bool; 5],
    failed_step: Option<u8>,
}

/// 管理器侧自动续做同一路径的结算尝试上限；耗尽后进入有终态记录的隔离，
/// 不无界重试、不把保留的旧段记作已释放。
pub const SETTLEMENT_RETRY_LIMIT: u16 = 3;

/// 隔离资源的责任归属（谁持有销毁权、谁仍持有映射/登记）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsolationOwner {
    /// Manager owns the retained destroy rights; no worker holds mapped device state.
    Manager,
    /// Manager owns destroy rights; the worker task still holds mapped device or guard refs.
    ManagerWithWorker(u64),
    /// Manager died; the detached worker task holds the mapped device and derived segment refs.
    DetachedWorker(u64),
}

impl IsolationOwner {
    /// 诊断编码：0 Manager、1 ManagerWithWorker、2 DetachedWorker。
    pub const fn code(self) -> u64 {
        match self {
            Self::Manager => 0,
            Self::ManagerWithWorker(_) => 1,
            Self::DetachedWorker(_) => 2,
        }
    }
}

/// 结算终态/进度；`Isolated` 表示协议允许保留隔离且已登记归属/占用/终态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettlementDisposition {
    Pending,
    Reclaiming,
    Settled,
    Isolated,
}

impl SettlementDisposition {
    /// 诊断编码：0 Pending、1 Reclaiming、2 Settled、3 Isolated。
    pub const fn code(self) -> u64 {
        match self {
            Self::Pending => 0,
            Self::Reclaiming => 1,
            Self::Settled => 2,
            Self::Isolated => 3,
        }
    }
}

/// 可查询的接管旧段结算记录：旧 epoch、剩余占用槽、已销毁/已 drop 计数、
/// 责任方、最后失败步骤与当前处置。`Settled` 之外的记录都不是“已释放”。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettlementRecord {
    pub slot: u8,
    pub epoch: u32,
    pub disposition: SettlementDisposition,
    pub owner: IsolationOwner,
    pub unregistered: bool,
    pub slots: [SegmentSlotState; 5],
    pub remaining: u8,
    pub destroyed: u8,
    pub dropped: u8,
    pub attempts: u16,
    pub last_failed_step: Option<u8>,
}

impl SettlementRecord {
    /// 尚有未结算旧段（包括隔离终态）。
    pub const fn outstanding(self) -> bool {
        self.remaining != 0 || !matches!(self.disposition, SettlementDisposition::Settled)
    }
}

/// 管理器持有的结算记录（一次接管一个记录）；失败后保留，不以清状态代替。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettlementLedger {
    identities: [u64; 5],
    record: Option<SettlementRecord>,
}

impl SettlementLedger {
    pub const fn new() -> Self {
        Self {
            record: None,
            identities: [0; 5],
        }
    }

    pub const fn record(&self) -> Option<SettlementRecord> {
        self.record
    }

    /// 待结算旧 epoch：终态 `Settled` 之前都存在（含隔离）。
    pub fn outstanding_epoch(&self) -> Option<u32> {
        self.record.and_then(|record| {
            (record.disposition != SettlementDisposition::Settled).then_some(record.epoch)
        })
    }

    pub fn begin(&mut self, slot: u8, epoch: u32, owner: IsolationOwner, guards: &GuardSettlement) {
        if self.record.is_some() {
            return;
        }
        self.identities = guards.identities;
        self.record = Some(SettlementRecord {
            slot,
            epoch,
            disposition: SettlementDisposition::Pending,
            owner,
            unregistered: guards.unregistered(),
            slots: guards.slot_states(),
            remaining: guards.remaining(),
            destroyed: guards.destroyed_count(),
            dropped: guards.dropped_count(),
            attempts: 0,
            last_failed_step: guards.failed_step(),
        });
    }

    fn sync(&mut self, guards: &GuardSettlement) {
        if let Some(record) = self.record.as_mut() {
            record.unregistered = guards.unregistered();
            record.slots = guards.slot_states();
            record.remaining = guards.remaining();
            record.destroyed = guards.destroyed_count();
            record.dropped = guards.dropped_count();
            record.last_failed_step = guards.failed_step();
        }
    }

    /// 记录一次有界尝试失败后的进度。
    fn note_attempt(&mut self, guards: &GuardSettlement, attempts: u16) {
        if let Some(record) = self.record.as_mut() {
            record.disposition = SettlementDisposition::Reclaiming;
            record.attempts = attempts;
        }
        self.sync(guards);
    }

    /// 全部旧段销毁且能力 drop 完成，登记为已结算。
    fn settle(&mut self, guards: &GuardSettlement) {
        self.sync(guards);
        if let Some(record) = self.record.as_mut() {
            record.disposition = SettlementDisposition::Settled;
        }
    }

    /// 明确失败终态：登记归属、占用与最后失败步骤，不记作已释放。
    pub fn isolate(
        &mut self,
        slot: u8,
        epoch: u32,
        owner: IsolationOwner,
        guards: &GuardSettlement,
    ) {
        if self.record.is_some_and(|record| {
            self.identities != guards.identities
                || record.slot != slot
                || record.epoch != epoch
                || record.disposition == SettlementDisposition::Settled
        }) {
            return;
        }
        self.begin(slot, epoch, owner, guards);
        self.sync(guards);
        if let Some(record) = self.record.as_mut() {
            record.disposition = SettlementDisposition::Isolated;
            record.owner = owner;
        }
    }
}

/// 结算/隔离记录入口：已有已结算记录时不降级；否则登记（或更新）为隔离终态。
pub fn isolate_settlement(
    ledger: &mut SettlementLedger,
    guards: &GuardSettlement,
    slot: u8,
    epoch: u32,
    owner: IsolationOwner,
) -> SettlementRecord {
    if ledger
        .record()
        .is_some_and(|record| record.disposition == SettlementDisposition::Settled)
    {
        return ledger.record().expect("settled record exists");
    }
    ledger.isolate(slot, epoch, owner, guards);
    ledger.record().expect("isolated record exists")
}

impl GuardSettlement {
    pub fn install(&mut self, index: usize, cap: prima_runtime::Capability) -> bool {
        if self.phase != Reservation::Collecting || self.caps.contains(&Some(cap)) {
            return false;
        }
        let Some(slot @ None) = self.caps.get_mut(index) else {
            return false;
        };
        self.identities[index] = cap.as_raw();
        *slot = Some(cap);
        true
    }

    pub fn cap(&self, index: usize) -> Option<prima_runtime::Capability> {
        self.caps.get(index).copied().flatten()
    }

    pub fn complete(&self) -> bool {
        self.caps.iter().all(Option::is_some)
    }

    /// 额外登记是否已解除（注销成功）。
    pub fn unregistered(&self) -> bool {
        self.phase == Reservation::Releasing
    }

    /// 仍持有的旧段槽位数（包括已销毁但未 drop 的）。
    pub fn remaining(&self) -> u8 {
        self.caps.iter().filter(|cap| cap.is_some()).count() as u8
    }

    /// 已成功销毁的旧段数。
    pub fn destroyed_count(&self) -> u8 {
        self.destroyed
            .iter()
            .filter(|destroyed| **destroyed)
            .count() as u8
    }

    /// 已成功 drop 的旧段数。
    pub fn dropped_count(&self) -> u8 {
        self.caps
            .iter()
            .zip(self.destroyed)
            .filter(|(cap, destroyed)| cap.is_none() && *destroyed)
            .count() as u8
    }

    fn slot_states(&self) -> [SegmentSlotState; 5] {
        core::array::from_fn(|index| match (self.caps[index], self.destroyed[index]) {
            (None, false) => SegmentSlotState::Unreceived,
            (None, true) => SegmentSlotState::Released,
            (Some(_), true) => SegmentSlotState::DestroyedPendingDrop,
            (Some(_), false) => SegmentSlotState::Held,
        })
    }

    pub fn slot_state(&self, index: usize) -> Option<SegmentSlotState> {
        self.slot_states().get(index).copied()
    }

    /// 最近一次失败的操作编号：0 注销，1/3/5/7/9 段 0..4 销毁，
    /// 2/4/6/8/10 段 0..4 能力 drop。
    pub fn failed_step(&self) -> Option<u8> {
        self.failed_step
    }

    pub fn reserve<T: prima_runtime::SyscallTransport>(
        &mut self,
        rt: &prima_runtime::Runtime<T>,
    ) -> Result<(), Error> {
        if self.phase != Reservation::Collecting || !self.complete() {
            return Err(Error::InvalidInput);
        }
        rt.dev_dma_register(
            self.caps[0].ok_or(Error::InvalidInput)?,
            0,
            1,
            prima_runtime::device::DmaDirection::Both,
        )?;
        self.phase = Reservation::Registered;
        Ok(())
    }

    /// Called only after supervisor permission, worker reset and unregister.
    /// 每个成功步骤只执行一次；失败时返回该步骤编号并保留剩余槽位供续做。
    pub fn reclaim<T: prima_runtime::SyscallTransport>(
        &mut self,
        rt: &prima_runtime::Runtime<T>,
    ) -> Result<(), Error> {
        self.reclaim_prefix(rt, 5, false)
    }

    #[cfg(feature = "driver-manager-settle")]
    pub fn checkpoint<T: prima_runtime::SyscallTransport>(
        &mut self,
        rt: &prima_runtime::Runtime<T>,
        released: usize,
    ) -> Result<u64, Error> {
        if self.phase != Reservation::Registered || !self.complete() || released > self.caps.len() {
            return Err(Error::InvalidInput);
        }
        self.reclaim_prefix(rt, released, false)?;
        Ok(UNREGISTERED + released as u64)
    }

    /// Stop after the last successful destroy, before dropping its capability.
    /// The successor always owns separate copies. It needs the number of
    /// destroyed objects, independent of the old manager's local drop count.
    #[cfg(feature = "driver-manager-settle")]
    pub fn checkpoint_pending_drop<T: prima_runtime::SyscallTransport>(
        &mut self,
        rt: &prima_runtime::Runtime<T>,
        destroyed: usize,
    ) -> Result<u64, Error> {
        if self.phase != Reservation::Registered
            || !self.complete()
            || !(1..=self.caps.len()).contains(&destroyed)
        {
            return Err(Error::InvalidInput);
        }
        self.reclaim_prefix(rt, destroyed, true)?;
        Ok(UNREGISTERED + destroyed as u64)
    }

    // Only accept a checkpoint from the pinned manager after confirming death.
    // The successor must still drop every local copy of a destroyed segment.
    #[cfg(feature = "driver-manager-settle")]
    fn adopt_release(&mut self, released: usize) -> bool {
        if self.phase != Reservation::Collecting || !self.complete() || released > self.caps.len() {
            return false;
        }
        self.phase = Reservation::Releasing;
        self.destroyed[..released].fill(true);
        true
    }

    fn reclaim_prefix<T: prima_runtime::SyscallTransport>(
        &mut self,
        rt: &prima_runtime::Runtime<T>,
        count: usize,
        stop_before_last_drop: bool,
    ) -> Result<(), Error> {
        if self.phase == Reservation::Registered {
            let cap = self.caps[0].ok_or(Error::InvalidInput)?;
            if let Err(error) = rt.dev_dma_unregister(cap) {
                self.failed_step = Some(0);
                return Err(error);
            }
            self.phase = Reservation::Releasing;
        } else if self.phase != Reservation::Releasing {
            self.failed_step = None;
            return Err(Error::InvalidInput);
        }
        for index in 0..count {
            let Some(cap) = self.caps[index] else {
                continue;
            };
            if !self.destroyed[index] {
                if let Err(error) = rt.memseg_destroy(cap) {
                    self.failed_step = Some((1 + 2 * index) as u8);
                    return Err(error);
                }
                self.destroyed[index] = true;
            }
            if stop_before_last_drop && index + 1 == count {
                break;
            }
            if let Err(error) = rt.cap_drop(cap) {
                self.failed_step = Some((2 + 2 * index) as u8);
                return Err(error);
            }
            self.caps[index] = None;
        }
        self.failed_step = None;
        Ok(())
    }
}

/// 同一路径自动续做的有界结算：最多 `SETTLEMENT_RETRY_LIMIT` 次尝试。
/// 暂时失败在界内完成则记 `Settled`；耗尽则登记终态 `Isolated`
/// （责任方、剩余占用、已成功步骤与失败点），绝不记为已释放。
/// 已 `Settled` 或已 `Isolated` 的重复调用不再发起系统调用。
pub fn settle_guards<T: prima_runtime::SyscallTransport>(
    guards: &mut GuardSettlement,
    ledger: &mut SettlementLedger,
    rt: &prima_runtime::Runtime<T>,
    slot: u8,
    epoch: u32,
    owner: IsolationOwner,
) -> bool {
    if let Some(record) = ledger.record() {
        if ledger.identities != guards.identities || record.slot != slot || record.epoch != epoch {
            return false;
        }
        let released = guards.unregistered()
            && guards.remaining() == 0
            && guards.dropped_count() == 5
            && guards.failed_step().is_none();
        match record.disposition {
            SettlementDisposition::Settled => return released,
            SettlementDisposition::Isolated => {
                // 后续处置完成（外部显式续做已释放全部槽位）后只登记终态，
                // 不重复已成功的操作；否则保持隔离终态。
                if released {
                    ledger.settle(guards);
                    return true;
                }
                return false;
            }
            SettlementDisposition::Pending | SettlementDisposition::Reclaiming => {}
        }
    }
    ledger.begin(slot, epoch, owner, guards);
    for attempt in 1..=SETTLEMENT_RETRY_LIMIT {
        match guards.reclaim(rt) {
            Ok(()) => {
                ledger.note_attempt(guards, attempt);
                ledger.settle(guards);
                return true;
            }
            Err(_) => ledger.note_attempt(guards, attempt),
        }
    }
    ledger.isolate(slot, epoch, owner, guards);
    false
}

/// Only absence or a different incarnation of the same task proves death.
fn old_instance_gone(old: u64, observed: Result<u64, Error>) -> bool {
    old != 0
        && match observed {
            Err(Error::NotFound) => true,
            Ok(current) => current != 0 && current as u32 == old as u32 && current != old,
            Err(_) => false,
        }
}

fn manager_matches(expected: u64, sender: Option<prima_runtime::TaskId>, generation: u32) -> bool {
    expected != 0
        && sender.is_some_and(|task| {
            TaskIdentity {
                task_id: task.as_raw(),
                generation,
            }
            .cookie()
                == expected
        })
}

/// Worker 等待激活许可期间对一条消息的纯判定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerDecision {
    /// 精确固定的存活管理器给出 epoch 2 激活许可。
    Activate {
        old_head: u16,
        old_queue_generation: u32,
        epoch: u32,
    },
    /// 来源代次/载荷不匹配：忽略，不激活、不改状态。
    Ignore,
    /// 固定管理器明确 Abort：放弃激活并保留隔离。
    Abort,
    /// 固定管理器已死亡（消息来自旧会话或死亡后才被读取）：拒绝激活。
    ManagerLost,
    /// 激活许可的 epoch 不是唯一允许的重绑代次：拒绝激活。
    RefuseEpoch(u32),
}

/// 激活前门控：只有从委托发送能力固定的**存活**管理器实例（完整 cookie 含
/// generation）发出的 epoch 2 激活许可才能激活新队列。数值 task id 被复用但
/// 代次不同的新任务、旧会话迟到消息或错误代次一律不激活。
pub fn worker_activation_decision(
    pinned_manager: u64,
    sender: Option<prima_runtime::TaskId>,
    sender_generation: u32,
    payload: u64,
    manager_alive: bool,
) -> WorkerDecision {
    if !manager_matches(pinned_manager, sender, sender_generation) {
        return WorkerDecision::Ignore;
    }
    if payload == DRIVER_DEATH_ABORT_TAG {
        return WorkerDecision::Abort;
    }
    match decode_activate(payload) {
        None => WorkerDecision::Ignore,
        Some((old_head, old_queue_generation, epoch)) => {
            if !manager_alive {
                WorkerDecision::ManagerLost
            } else if epoch != REBOUND_EPOCH {
                WorkerDecision::RefuseEpoch(epoch)
            } else {
                WorkerDecision::Activate {
                    old_head,
                    old_queue_generation,
                    epoch,
                }
            }
        }
    }
}

/// Bound work even when ticks stall or unrelated messages keep arriving.
pub const TAKEOVER_POLL_LIMIT: u32 = 1_000_000;
pub fn takeover_expired(now: Option<u64>, deadline: u64, polls: u32) -> bool {
    polls >= TAKEOVER_POLL_LIMIT || now.is_none_or(|ticks| ticks >= deadline)
}

#[cfg(feature = "driver-death")]
mod probe {
    #![allow(dead_code, unused_imports)]
    use super::*;
    use prima_drivers::block::Device;
    use prima_runtime::device::block::{BLOCK_BYTES, READ, WRITE};
    use prima_runtime::{Capability, Rights, Runtime, SyscallTransport, TaskId, X86_64Transport};

    const SERIAL_BASE: u16 = 0x3f8;
    const SERIAL_PORTS: u16 = 8;
    const REBIND_RETRIES: u32 = 10_000;
    const DEATH_POLLS: u32 = 10_000;
    /// 管理器等待 worker Prepared/Done 消息的有界期限（100 Hz tick）。
    pub const TAKEOVER_TIMEOUT_TICKS: u64 = 500;

    struct Line {
        bytes: [u8; 192],
        len: usize,
    }

    impl Line {
        const fn new() -> Self {
            Self {
                bytes: [0; 192],
                len: 0,
            }
        }
        fn text(&mut self, text: &[u8]) {
            self.bytes[self.len..self.len + text.len()].copy_from_slice(text);
            self.len += text.len();
        }
        fn dec(&mut self, mut value: u64) {
            let mut buffer = [0u8; 20];
            let mut index = buffer.len();
            loop {
                index -= 1;
                buffer[index] = b'0' + (value % 10) as u8;
                value /= 10;
                if value == 0 {
                    break;
                }
            }
            self.text(&buffer[index..]);
        }
        fn emit<T: SyscallTransport>(&self, runtime: &Runtime<T>) {
            if let Ok(serial) = runtime.dev_ioport_create(SERIAL_BASE, SERIAL_PORTS) {
                for &byte in &self.bytes[..self.len] {
                    let _ = runtime.dev_ioport_out(serial, SERIAL_BASE, byte);
                }
                let _ = runtime.dev_ioport_out(serial, SERIAL_BASE, b'\n');
                let _ = runtime.dev_destroy(serial);
                let _ = runtime.cap_drop(serial);
            }
        }
    }

    fn line<T: SyscallTransport>(runtime: &Runtime<T>, text: &[u8]) {
        let mut out = Line::new();
        out.text(text);
        out.emit(runtime);
    }

    fn idle(runtime: &Runtime<X86_64Transport>) -> ! {
        // Park after the terminal reply so the manager can drain its inbox.
        loop {
            let _ = runtime.receive();
        }
    }

    pub fn ticks_now<T: SyscallTransport>(runtime: &Runtime<T>) -> u64 {
        runtime.physical_ticks().unwrap_or(0)
    }

    pub fn now_ms<T: SyscallTransport>(runtime: &Runtime<T>) -> u64 {
        ticks_now(runtime).saturating_mul(10)
    }

    /// 输出一行稳定见证（管理器单写者，避免多任务串口交错）。
    pub fn witness<T: SyscallTransport>(runtime: &Runtime<T>, text: &[u8]) {
        line(runtime, text);
    }

    pub fn diag_flag<T: SyscallTransport>(runtime: &Runtime<T>, name: &[u8]) {
        let mut out = Line::new();
        out.text(b"DRVDEATHDIAG|");
        out.text(name);
        out.text(b"=1");
        out.emit(runtime);
    }

    /// 新诊断行（非既有 9 条 DRVDEATH 稳定行）：`DRVTAKEOVERDIAG|label=p0;p1;...`。
    pub fn diag_pages<T: SyscallTransport>(runtime: &Runtime<T>, label: &[u8], pages: &[u64; 5]) {
        let mut out = Line::new();
        out.text(b"DRVTAKEOVERDIAG|");
        out.text(label);
        out.text(b"=");
        for (index, page) in pages.iter().enumerate() {
            if index != 0 {
                out.text(b";");
            }
            out.dec(*page);
        }
        out.emit(runtime);
    }

    pub fn diag_value<T: SyscallTransport>(runtime: &Runtime<T>, label: &[u8], value: u64) {
        let mut out = Line::new();
        out.text(b"DRVTAKEOVERDIAG|");
        out.text(label);
        out.text(b"=");
        out.dec(value);
        out.emit(runtime);
    }

    /// 有界重试 `EAGAIN`（接收方尚未阻塞于 recv 或队列瞬满），保留消息顺序。
    fn send_retry<T: SyscallTransport>(
        runtime: &Runtime<T>,
        task: TaskId,
        send: Capability,
        payload: u64,
    ) -> bool {
        for _ in 0..32 {
            match runtime.send(task, send, payload, &[]) {
                Ok(()) => return true,
                Err(Error::Again) => {
                    let _ = runtime.yield_task();
                }
                Err(_) => return false,
            }
        }
        false
    }

    /// 携带一个 Capability 的有界重试发送（`EAGAIN` 时 cap 仍在发送方）。
    fn send_retry_cap<T: SyscallTransport>(
        runtime: &Runtime<T>,
        task: TaskId,
        send: Capability,
        payload: u64,
        cap: Capability,
    ) -> bool {
        for _ in 0..64 {
            match runtime.send(task, send, payload, &[cap]) {
                Ok(()) => return true,
                Err(Error::Again) => {
                    let _ = runtime.yield_task();
                }
                Err(_) => return false,
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub fn diag_takeover<T: SyscallTransport>(
        runtime: &Runtime<T>,
        old_domain_id: u16,
        new_domain_id: u16,
        old_head: u16,
        queue_generation: u32,
        retries: u32,
        old_cookie: u64,
        new_cookie: u64,
    ) {
        let mut diag = Line::new();
        diag.text(b"DRVDEATHDIAG|old_did=");
        diag.dec(u64::from(old_domain_id));
        diag.text(b";new_did=");
        diag.dec(u64::from(new_domain_id));
        diag.text(b";old_head=");
        diag.dec(u64::from(old_head));
        diag.text(b";new_qgen=");
        diag.dec(u64::from(queue_generation));
        diag.text(b";retries=");
        diag.dec(u64::from(retries));
        diag.text(b";old_cookie=");
        diag.dec(old_cookie);
        diag.text(b";new_cookie=");
        diag.dec(new_cookie);

        diag.emit(runtime);
    }

    /// 有界等待旧任务实例 cookie 不再存活（完整 cookie 比较）。
    pub fn wait_old_dead<T: SyscallTransport>(
        runtime: &Runtime<T>,
        old_id: TaskId,
        old_cookie: u64,
    ) -> bool {
        if old_id.as_raw() != old_cookie as u32 {
            return false;
        }
        for _ in 0..DEATH_POLLS {
            if old_instance_gone(old_cookie, runtime.task_cookie(old_id)) {
                return true;
            }
            let _ = runtime.yield_task();
        }
        false
    }

    /// 7-G BETA 探针：在 IOMMU 域提交并通知一个读请求，通告管理器后自毁。
    ///
    /// 设备已收到请求（avail 发布 + notify）而驱动未收割（状态 0xff）；任务自毁
    /// 走内核 `release_device_state`，旧驱动没有机会执行复位或清理。
    pub fn run(
        runtime: &Runtime<X86_64Transport>,
        self_cap_raw: u64,
        send_cap_raw: u64,
        peer_raw: u64,
    ) -> ! {
        line(runtime, b"DRVDEATH|probe=1");
        let Ok((mut device, domain_id)) = Device::open_bound(runtime, DEVICE_BDF) else {
            line(runtime, b"DRVDEATHDIAG|open=0");
            destroy_self(runtime, self_cap_raw)
        };
        line(runtime, b"DRVDEATH|bind=1");
        let Ok(id) = runtime.task_id() else {
            destroy_self(runtime, self_cap_raw)
        };
        let cookie = runtime.task_cookie(id).unwrap_or(0);
        // 在自毁前把当前 DMA 页物理地址与派生 Segment cap 副本通告管理器，使接管
        // worker 能确定性地把旧帧以 Both 权限登记为隔离诱饵（旧帧不释放、不被新环复用）。
        if let Ok(send) = Capability::from_raw(send_cap_raw) {
            let old_phys = device.dma_phys();
            let old_caps = device.dma_caps();
            // Only the manager retains SegDestroy. The worker receives a
            // further attenuated Derive + MapR/W handle for registration.
            let guard_rights = Rights::from_bits((1 << 0) | (1 << 1) | (1 << 2) | (1 << 4));
            for (index, phys) in old_phys.iter().enumerate() {
                if *phys == 0 {
                    continue;
                }
                if let Some(parent) = old_caps[index]
                    && let Ok(derived) = runtime.cap_derive(parent, guard_rights)
                {
                    let _ = send_retry_cap(
                        runtime,
                        TaskId::from_raw(peer_raw as u32),
                        send,
                        dma_phys_payload(index as u8, *phys),
                        derived,
                    );
                }
            }
        }
        let Ok(pending) = device.arm_read(runtime, IN_FLIGHT_BLOCK) else {
            line(runtime, b"DRVDEATHDIAG|arm=0");
            destroy_self(runtime, self_cap_raw)
        };
        let mut diag = Line::new();
        diag.text(b"DRVDEATHDIAG|id=");
        diag.dec(u64::from(id.as_raw()));
        diag.text(b";cookie=");
        diag.dec(cookie);
        diag.text(b";did=");
        diag.dec(u64::from(domain_id));
        diag.text(b";qgen=");
        diag.dec(u64::from(pending.generation));
        diag.text(b";head=");
        diag.dec(u64::from(pending.head));
        diag.text(b";status=ff");
        diag.emit(runtime);
        line(runtime, b"DRVDEATH|armed=1");
        if let Ok(send) = Capability::from_raw(send_cap_raw) {
            let _ = send_retry(
                runtime,
                TaskId::from_raw(peer_raw as u32),
                send,
                armed_payload(pending.head, domain_id),
            );
        }
        // Deliberately no Device::close/Drop cleanup: the dead task cannot run it.
        destroy_self(runtime, self_cap_raw)
    }

    fn destroy_self(runtime: &Runtime<X86_64Transport>, self_cap_raw: u64) -> ! {
        if let Ok(self_cap) = Capability::from_raw(self_cap_raw) {
            let _ = runtime.task_destroy(self_cap);
        }
        line(runtime, b"DRVDEATHDIAG|destroy_failed=1");
        idle(runtime)
    }

    /// R4 诊断行（管理器单一写者）。
    pub fn diag_r4_value<T: SyscallTransport>(runtime: &Runtime<T>, label: &[u8], value: u64) {
        let mut out = Line::new();
        out.text(b"DRVDEATHR4DIAG|");
        out.text(label);
        out.text(b"=");
        out.dec(value);
        out.emit(runtime);
    }

    fn r4_send_old_event(
        runtime: &Runtime<X86_64Transport>,
        peer: TaskId,
        send: Capability,
        event: u8,
    ) -> bool {
        send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_OLD_EVENT_TAG, event),
        )
    }

    /// R4 旧驱动实例（epoch 1）的最小块服务探针：绑定 IOMMU 后等待管理器指令。
    /// 管理器先转发存活应用的已提交写（返回结果），再转发在途读（`ArmRead`）：
    /// 本任务提交并通知读后不发完成，发 ARMED 后自毁（内核释放其设备状态）。
    pub fn run_r4(
        runtime: &Runtime<X86_64Transport>,
        self_cap_raw: u64,
        send_cap_raw: u64,
        peer_raw: u64,
    ) -> ! {
        let peer = TaskId::from_raw(peer_raw as u32);
        let Ok(send) = Capability::from_raw(send_cap_raw) else {
            destroy_self(runtime, self_cap_raw)
        };
        let Ok(manager) = runtime.send_target_cookie(send) else {
            destroy_self(runtime, self_cap_raw)
        };
        if manager == 0 || manager as u32 != peer.as_raw() {
            destroy_self(runtime, self_cap_raw)
        }
        let _ = r4_send_old_event(runtime, peer, send, R4_OLD_EVENT_PROBE);
        let Ok((mut device, domain_id)) = Device::open_bound(runtime, DEVICE_BDF) else {
            let _ = r4_send_old_event(runtime, peer, send, R4_EVENT_FAIL);
            destroy_self(runtime, self_cap_raw)
        };
        let _ = r4_send_old_event(runtime, peer, send, R4_OLD_EVENT_BIND);
        let Ok(id) = runtime.task_id() else {
            destroy_self(runtime, self_cap_raw)
        };
        let _ = runtime.task_cookie(id).unwrap_or(0);
        let old_phys = device.dma_phys();
        let old_caps = device.dma_caps();
        let guard_rights = Rights::from_bits((1 << 0) | (1 << 1) | (1 << 2) | (1 << 4));
        for (index, phys) in old_phys.iter().enumerate() {
            if *phys == 0 {
                continue;
            }
            if let Some(parent) = old_caps[index]
                && let Ok(derived) = runtime.cap_derive(parent, guard_rights)
            {
                let _ = send_retry_cap(
                    runtime,
                    peer,
                    send,
                    dma_phys_payload(index as u8, *phys),
                    derived,
                );
            }
        }
        let _ = send_retry(runtime, peer, send, DRIVER_DEATH_R4_WAITING_TAG);
        loop {
            match runtime.receive() {
                Ok(message)
                    if manager_matches(manager, message.sender, message.sender_generation) =>
                {
                    let Some((seq, op, block, value)) =
                        decode_r4_request_like(message.payload, DRIVER_DEATH_R4_EXEC_TAG)
                    else {
                        continue;
                    };
                    match op {
                        R4_OP_WRITE => {
                            let mut bytes = r4_write_pattern::<BLOCK_BYTES>(value);
                            let ok = device
                                .execute(runtime, WRITE, u64::from(block), &mut bytes)
                                .is_ok();
                            let _ = send_retry(
                                runtime,
                                peer,
                                send,
                                r4_result_payload(
                                    seq,
                                    if ok { 0 } else { 1 },
                                    if ok { value } else { 0 },
                                    0,
                                ),
                            );
                        }
                        R4_OP_READ => {
                            let mut bytes = [0u8; BLOCK_BYTES];
                            let ok = device
                                .execute(runtime, READ, u64::from(block), &mut bytes)
                                .is_ok();
                            let value = if ok { r4_block_value(&bytes) } else { 0 };
                            let _ = send_retry(
                                runtime,
                                peer,
                                send,
                                r4_result_payload(seq, if ok { 0 } else { 1 }, value, 0),
                            );
                        }
                        R4_OP_ARM_READ => {
                            let Ok(pending) = device.arm_read(runtime, u64::from(block)) else {
                                let _ = r4_send_old_event(runtime, peer, send, R4_EVENT_FAIL);
                                destroy_self(runtime, self_cap_raw)
                            };
                            let _ = r4_send_old_event(runtime, peer, send, R4_OLD_EVENT_ARMED);
                            let _ = send_retry(
                                runtime,
                                peer,
                                send,
                                armed_payload(pending.head, domain_id),
                            );
                            destroy_self(runtime, self_cap_raw)
                        }
                        _ => {
                            let _ =
                                send_retry(runtime, peer, send, r4_result_payload(seq, 1, 0, 0));
                        }
                    }
                }
                Ok(_) => {}
                Err(_) => core::hint::spin_loop(),
            }
        }
    }

    fn r4_app_fail(runtime: &Runtime<X86_64Transport>, peer: TaskId, send: Capability) -> ! {
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_FAIL),
        );
        idle(runtime)
    }

    enum R4WaitReply {
        Reply(u8, u32),
        Lost,
    }

    fn r4_app_request(
        runtime: &Runtime<X86_64Transport>,
        peer: TaskId,
        send: Capability,
        seq: u16,
        op: u8,
        block: u8,
        value: u32,
    ) -> bool {
        send_retry(
            runtime,
            peer,
            send,
            r4_request_payload(seq, op, block, value),
        )
    }

    fn r4_app_wait_reply_or_lost(
        runtime: &Runtime<X86_64Transport>,
        manager: u64,
        seq: u16,
    ) -> R4WaitReply {
        loop {
            match runtime.receive() {
                Ok(message)
                    if manager_matches(manager, message.sender, message.sender_generation) =>
                {
                    if message.payload & 0xffff_0000_0000_0000 == DRIVER_DEATH_R4_REPLY_LOST_TAG
                        && (message.payload & 0xffff) as u16 == seq
                    {
                        return R4WaitReply::Lost;
                    }
                    if let Some((rseq, status, value, _effects)) =
                        decode_r4_result_like(message.payload, DRIVER_DEATH_R4_REPLY_TAG)
                        && rseq == seq
                    {
                        return R4WaitReply::Reply(status, value);
                    }
                }
                Ok(_) => {}
                Err(_) => core::hint::spin_loop(),
            }
        }
    }

    fn r4_app_wait_resume(runtime: &Runtime<X86_64Transport>, manager: u64) -> bool {
        loop {
            match runtime.receive() {
                Ok(message)
                    if manager_matches(manager, message.sender, message.sender_generation) =>
                {
                    if message.payload == DRIVER_DEATH_R4_RESUME_TAG {
                        return true;
                    }
                }
                Ok(_) => {}
                Err(_) => core::hint::spin_loop(),
            }
        }
    }

    /// R4 存活动态应用（同一任务实例，不重启）：维护 cookie/TLS/初始化计数/未决
    /// 请求/已提交状态；在途读触发驱动死亡，恢复后核对身份与原请求，提交内容不同的
    /// 新请求，并走回复丢失/Unknown/事实裁定路径。串口见证由管理器统一输出。
    pub fn dynamic_requests(runtime: &Runtime<X86_64Transport>, send_cap_raw: u64, peer_raw: u64) {
        let peer = TaskId::from_raw(peer_raw as u32);
        let Ok(send) = Capability::from_raw(send_cap_raw) else {
            idle(runtime)
        };
        let Ok(manager) = runtime.send_target_cookie(send) else {
            idle(runtime)
        };
        if manager == 0 || manager as u32 != peer.as_raw() {
            idle(runtime)
        }
        let Ok(id) = runtime.task_id() else {
            r4_app_fail(runtime, peer, send)
        };
        let cookie = runtime.task_cookie(id).unwrap_or(0);
        if cookie == 0 {
            r4_app_fail(runtime, peer, send)
        }
        let mut app = DynamicApp::start(cookie);
        let _ = app.lib_call(0x40);
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_UP),
        );
        // seq1：旧服务（epoch 1）接受的已提交写 W0。
        if !r4_app_request(runtime, peer, send, 1, R4_OP_WRITE, 2, 0xC0FFE) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 1) {
            R4WaitReply::Reply(0, 0xC0FFE) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        app.committed_block = 2;
        app.committed_value = 0xC0FFE;
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_COMMITTED),
        );
        let original = app;
        // seq2：在途读（设备已收到、驱动未收割时驱动任务死亡）。
        let pending_id = app.request_id(2);
        if !r4_app_request(runtime, peer, send, 2, R4_OP_READ, 1, 0) {
            r4_app_fail(runtime, peer, send)
        }
        app.pending_request = Some(pending_id);
        if !r4_app_wait_resume(runtime, manager) {
            r4_app_fail(runtime, peer, send)
        }
        // 恢复后由原应用核对原 cookie/TLS/初始化计数/未决请求 ID/已提交状态。
        if runtime.task_cookie(id) != Ok(original.cookie)
            || app.cookie != original.cookie
            || app.cookie == 0
            || app.tls_value != original.tls_value
            || app.tls_value != DYN_TLS_INITIAL.wrapping_add(0x40)
            || app.init_count != 1
            || app.init_count != original.init_count
            || app.pending_request != Some(pending_id)
            || app.committed_block != 2
            || app.committed_value != original.committed_value
        {
            r4_app_fail(runtime, peer, send)
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_CHECKED),
        );
        // 原未决读按原身份重试（读无副作用），由替代服务 epoch 2 完成。
        if !r4_app_request(runtime, peer, send, 2, R4_OP_READ, 1, 0) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 2) {
            R4WaitReply::Reply(0, _) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        app.pending_request = None;
        let _ = app.pending_request;
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_OLD_OK),
        );
        // seq3：经替代服务读回已提交块，核对已提交状态跨恢复保持。
        if !r4_app_request(runtime, peer, send, 3, R4_OP_READ, 2, 0) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 3) {
            R4WaitReply::Reply(0, 0xC0FFE) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_COMMITTED_OK),
        );
        // seq4：内容不同的新请求（写块 5），由替代服务 epoch 2 处理。
        if !r4_app_request(runtime, peer, send, 4, R4_OP_WRITE, 5, 0xBEEF1) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 4) {
            R4WaitReply::Reply(0, 0xBEEF1) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_NEW_OK),
        );
        // seq5：回复丢失对照。管理器丢弃首个结果并通知 Lost；应用按原身份重试，
        // 替代服务只返回既有结果，不二次执行副作用。
        if !r4_app_request(runtime, peer, send, 5, R4_OP_WRITE, 6, 0xABCDE) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 5) {
            R4WaitReply::Lost => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        if !r4_app_request(runtime, peer, send, 5, R4_OP_WRITE, 6, 0xABCDE) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 5) {
            R4WaitReply::Reply(0, 0xABCDE) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_EXISTING_OK),
        );
        // seq6：已生效但结果未落盘的不确定写：协议返回 Unknown，不盲重放；
        // 再按可查询事实（目标块回读）裁定。
        if !r4_app_request(runtime, peer, send, 6, R4_OP_WRITE_UNKNOWN, 7, 0x12345) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 6) {
            R4WaitReply::Reply(1, _) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_UNKNOWN_OK),
        );
        if !r4_app_request(runtime, peer, send, 6, R4_OP_WRITE_UNKNOWN, 7, 0x12345) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 6) {
            R4WaitReply::Reply(1, _) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_NO_REPLAY_OK),
        );
        if !r4_app_request(runtime, peer, send, 6, R4_OP_ADJUDICATE, 7, 0x12345) {
            r4_app_fail(runtime, peer, send)
        }
        match r4_app_wait_reply_or_lost(runtime, manager, 6) {
            R4WaitReply::Reply(0, 0x12345) => {}
            _ => r4_app_fail(runtime, peer, send),
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_ADJUDICATED_OK),
        );
    }

    pub fn finish_dynamic_app(
        runtime: &Runtime<X86_64Transport>,
        send_cap_raw: u64,
        peer_raw: u64,
        elf: Option<i32>,
    ) -> ! {
        let peer = TaskId::from_raw(peer_raw as u32);
        let Ok(send) = Capability::from_raw(send_cap_raw) else {
            idle(runtime)
        };
        if let Some(status) = elf
            && (status != 0
                || !send_retry(
                    runtime,
                    peer,
                    send,
                    r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_ELF_DONE),
                ))
        {
            r4_app_fail(runtime, peer, send)
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, R4_EVENT_APP_DONE),
        );
        // 原应用任务保持存活（不重启、不退出）。
        loop {
            let _ = runtime.receive();
        }
    }

    // A dedicated test task owns this VA. Reuse it only after unmap has
    // completed. Check the old handle on a vacant VA so overlap cannot mask
    // stale authority. On failure the test exits instead of reusing resources.
    #[cfg(feature = "driver-death-revoke")]
    fn revoke_during_takeover(rt: &Runtime<X86_64Transport>) -> prima_runtime::Result<()> {
        const VA: u64 = 0x0000_0D00_0000_0000;
        let rw = Rights::from_bits(6);
        let task = rt.self_capability()?;
        let mut segment = rt.memseg_create(1, rw)?;
        for generation in 1u64..=4 {
            rt.memseg_map(segment, task, 0, VA, 1, rw)?;
            rt.write_user_bytes(VA, &generation.to_le_bytes())?;
            if rt.read_user_u64(VA)? != generation
                || rt.memseg_destroy(segment) != Err(Error::Denied)
            {
                return Err(Error::InvalidResponse);
            }
            rt.memseg_unmap(task, VA, 1)?;
            rt.memseg_destroy(segment)?;
            let next = rt.memseg_create(1, rw)?;
            if rt.memseg_map(segment, task, 0, VA, 1, rw) != Err(Error::Denied) {
                return Err(Error::InvalidResponse);
            }
            rt.cap_drop(segment)?;
            segment = next;
        }
        rt.memseg_map(segment, task, 0, VA, 1, rw)?;
        if rt.read_user_u64(VA)? != 0 {
            return Err(Error::InvalidResponse);
        }
        rt.memseg_unmap(task, VA, 1)?;
        rt.memseg_destroy(segment)?;
        rt.cap_drop(segment)
    }

    /// R4 另一域任务：与驱动/替换服务无关的独立客户端，持续向管理器完成 ping
    /// 请求，用于证明故障窗口期间另一域仍在进展。
    pub fn other_domain(
        runtime: &Runtime<X86_64Transport>,
        _self_cap_raw: u64,
        send_cap_raw: u64,
        peer_raw: u64,
    ) -> ! {
        let peer = TaskId::from_raw(peer_raw as u32);
        let Ok(send) = Capability::from_raw(send_cap_raw) else {
            idle(runtime)
        };
        let Ok(manager) = runtime.send_target_cookie(send) else {
            idle(runtime)
        };
        if manager == 0 || manager as u32 != peer.as_raw() {
            idle(runtime)
        }
        loop {
            let _ = send_retry(runtime, peer, send, DRIVER_DEATH_R4_OTHER_PING_TAG);
            let mut acked = false;
            while !acked {
                match runtime.receive() {
                    Ok(message)
                        if manager_matches(manager, message.sender, message.sender_generation) =>
                    {
                        #[cfg(feature = "driver-death-revoke")]
                        if message.payload == R4_REVOKE_START {
                            let reply = if revoke_during_takeover(runtime).is_ok() {
                                R4_REVOKE_DONE
                            } else {
                                R4_REVOKE_FAILED
                            };
                            if !send_retry(runtime, peer, send, reply) {
                                idle(runtime);
                            }
                        }
                        if message.payload == DRIVER_DEATH_R4_OTHER_ACK_TAG {
                            acked = true;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => core::hint::spin_loop(),
                }
            }
            let _ = runtime.yield_task();
        }
    }

    fn r4_outcome_reply(outcome: RequestOutcome) -> (u8, u32) {
        match outcome {
            RequestOutcome::Complete { status: 0, value } => (0, (value as u32) & R4_VALUE_MASK),
            _ => (1, 0),
        }
    }

    fn r4_service_read(
        runtime: &Runtime<X86_64Transport>,
        device: &mut Device,
        service: &mut RecoveryService,
        app_cookie: u64,
        seq: u16,
        block: u8,
    ) -> (u8, u32) {
        let id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: seq as u64,
        };
        if let Some(entry) = service.state.request(id) {
            if entry.op != RequestOp::Read || entry.state != RequestState::Admitted {
                return r4_outcome_reply(service.query(id));
            }
        } else if service.admit(id, RequestOp::Read, u64::from(block), 0) != RecoveredAdmit::New {
            return r4_outcome_reply(service.query(id));
        }
        let mut bytes = [0u8; BLOCK_BYTES];
        if device
            .execute(runtime, READ, u64::from(block), &mut bytes)
            .is_err()
        {
            return (1, 0);
        }
        let value = r4_block_value(&bytes);
        if u64::from(block) < RECOVERED_BLOCKS {
            service.state.blocks[usize::from(block)] = u64::from(value);
        }
        r4_outcome_reply(service.execute_read(id))
    }

    fn r4_service_write(
        runtime: &Runtime<X86_64Transport>,
        device: &mut Device,
        service: &mut RecoveryService,
        app_cookie: u64,
        seq: u16,
        block: u8,
        value: u32,
    ) -> (u8, u32) {
        let id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: seq as u64,
        };
        if service.state.request(id).is_some() {
            return r4_outcome_reply(service.query(id));
        }
        if service.admit(id, RequestOp::Write, u64::from(block), u64::from(value))
            != RecoveredAdmit::New
        {
            return r4_outcome_reply(service.query(id));
        }
        let mut bytes = r4_write_pattern::<BLOCK_BYTES>(value);
        if device
            .execute(runtime, WRITE, u64::from(block), &mut bytes)
            .is_err()
        {
            return (1, 0);
        }
        if !service.apply_write_effect(id, u64::from(block), u64::from(value)) {
            return (1, 0);
        }
        let _ = service.persist_result(id, 0);
        (0, value)
    }

    fn r4_service_write_unknown(
        runtime: &Runtime<X86_64Transport>,
        device: &mut Device,
        service: &mut RecoveryService,
        app_cookie: u64,
        seq: u16,
        block: u8,
        value: u32,
    ) -> (u8, u32) {
        let id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: seq as u64,
        };
        if service.state.request(id).is_some() {
            return r4_outcome_reply(service.query(id));
        }
        if service.admit(id, RequestOp::Write, u64::from(block), u64::from(value))
            != RecoveredAdmit::New
        {
            return (1, 0);
        }
        let mut bytes = r4_write_pattern::<BLOCK_BYTES>(value);
        if device
            .execute(runtime, WRITE, u64::from(block), &mut bytes)
            .is_err()
        {
            return (1, 0);
        }
        if !service.apply_write_effect(id, u64::from(block), u64::from(value)) {
            return (1, 0);
        }
        r4_outcome_reply(service.query(id))
    }

    fn r4_service_adjudicate(
        runtime: &Runtime<X86_64Transport>,
        device: &mut Device,
        service: &mut RecoveryService,
        app_cookie: u64,
        seq: u16,
        block: u8,
    ) -> (u8, u32) {
        let id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: seq as u64,
        };
        let mut bytes = [0u8; BLOCK_BYTES];
        if device
            .execute(runtime, READ, u64::from(block), &mut bytes)
            .is_err()
        {
            return (1, 0);
        }
        let readback = u64::from(r4_block_value(&bytes));
        if u64::from(block) < RECOVERED_BLOCKS {
            service.state.blocks[usize::from(block)] = readback;
        }
        r4_outcome_reply(service.adjudicate_effect_pending(id, Some(readback), 1))
    }

    /// R4 替代服务 worker 在激活并通过探针读回后：释放旧隔离诱饵登记（旧段可由
    /// 管理器结算），保持新设备/队列存活并服务外部应用请求；最后按管理器 STOP
    /// 关闭设备并报告。
    #[allow(clippy::too_many_arguments)]
    fn serve_r4_worker(
        runtime: &Runtime<X86_64Transport>,
        mut device: Device,
        peer: TaskId,
        send: Capability,
        manager: u64,
        old_cookie: u64,
        read_ok: bool,
        verdict: CompletionVerdict,
        new_domain_id: u16,
        queue_generation: u32,
    ) -> ! {
        let released = device.release_takeover_guards(runtime).is_ok();
        let late_ok = late_completion_rejected(verdict);
        let _ = send_retry(
            runtime,
            peer,
            send,
            r4_service_open_payload(
                true,
                read_ok,
                late_ok,
                released,
                new_domain_id,
                queue_generation,
            ),
        );
        if !released || !read_ok || !late_ok || queue_generation == 0 {
            idle(runtime);
        }
        let cookie = runtime
            .task_id()
            .ok()
            .and_then(|task| runtime.task_cookie(task).ok())
            .unwrap_or(0);
        if cookie == 0 || cookie == old_cookie {
            idle(runtime);
        }
        let identity = ServiceIdentityRecord {
            epoch: REBOUND_EPOCH,
            instance_cookie: cookie,
            mapping_seq: 2,
            lease_seq: 0,
            audit_seq: 0,
            other_domain_completions: 0,
        };
        let mut service = RecoveryService::new(identity, PersistentRecoveryState::initial());
        let mut app_cookie = 0u64;
        let mut cookie_parts = 0u8;
        loop {
            match runtime.receive() {
                Ok(message)
                    if manager_matches(manager, message.sender, message.sender_generation) =>
                {
                    if message.payload == DRIVER_DEATH_R4_STOP_TAG {
                        let closed = device.close(runtime).is_ok();
                        let _ = send_retry(
                            runtime,
                            peer,
                            send,
                            DRIVER_DEATH_R4_STOPPED_TAG | (closed as u64),
                        );
                        idle(runtime);
                    }
                    if let Some((part, chunk)) = decode_r4_cookie_part(message.payload) {
                        if part == 0 {
                            app_cookie = (app_cookie & !0xffff_ffff) | u64::from(chunk);
                            cookie_parts |= 1;
                        } else {
                            app_cookie = (app_cookie & 0xffff_ffff) | (u64::from(chunk) << 32);
                            cookie_parts |= 2;
                        }
                        continue;
                    }
                    let Some((seq, op, block, value)) =
                        decode_r4_request_like(message.payload, DRIVER_DEATH_R4_EXEC_TAG)
                    else {
                        continue;
                    };
                    if cookie_parts != 0x3 || app_cookie == 0 {
                        continue;
                    }
                    let (status, result_value) = match op {
                        R4_OP_READ => r4_service_read(
                            runtime,
                            &mut device,
                            &mut service,
                            app_cookie,
                            seq,
                            block,
                        ),
                        R4_OP_WRITE => r4_service_write(
                            runtime,
                            &mut device,
                            &mut service,
                            app_cookie,
                            seq,
                            block,
                            value,
                        ),
                        R4_OP_WRITE_UNKNOWN => r4_service_write_unknown(
                            runtime,
                            &mut device,
                            &mut service,
                            app_cookie,
                            seq,
                            block,
                            value,
                        ),
                        R4_OP_ADJUDICATE => r4_service_adjudicate(
                            runtime,
                            &mut device,
                            &mut service,
                            app_cookie,
                            seq,
                            block,
                        ),
                        _ => (1, 0),
                    };
                    let effects = service.state.side_effects.min(0xf) as u8;
                    let _ = send_retry(
                        runtime,
                        peer,
                        send,
                        r4_result_payload(seq, status, result_value, effects),
                    );
                }
                Ok(_) => {}
                Err(_) => core::hint::spin_loop(),
            }
        }
    }

    /// 已知测试盘模式（与 `xtask` 的 `blk_sector_byte` 一致）。
    const fn sector_byte(sector: u64, index: usize) -> u8 {
        if index < 8 {
            (sector ^ 0xa5a5_5a5a_1234_5678).to_le_bytes()[index]
        } else {
            (sector.wrapping_mul(31).wrapping_add(index as u64)) as u8
        }
    }

    fn block_matches(block: u64, bytes: &[u8; BLOCK_BYTES]) -> bool {
        bytes.iter().enumerate().all(|(i, byte)| {
            let sector = block * 8 + (i / 512) as u64;
            *byte == sector_byte(sector, i % 512)
        })
    }

    /// 7-G 接管结果（诊断/主机侧核对用）。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TakeoverResult {
        pub old_cookie: u64,
        pub new_cookie: u64,
        pub old_domain_id: u16,
        pub new_domain_id: u16,
        pub old_head: u16,
        pub new_queue_generation: u32,
        pub invalidation_retries: u32,
        pub proof: StopProof,
        pub reuse_gate: ReuseGate,
        pub late_verdict: CompletionVerdict,
        pub reused_read_ok: bool,
        pub closed: bool,
    }

    /// This task keeps only Derive + SegDestroy. An isolated worker is still
    /// pinning the pages, so proving authority must not perform a destroy.
    #[cfg(feature = "driver-manager-loss")]
    pub fn custodian(rt: &Runtime<X86_64Transport>, send_raw: u64, peer_raw: u64) -> ! {
        let peer = TaskId::from_raw(peer_raw as u32);
        let Ok(send) = Capability::from_raw(send_raw) else {
            idle(rt)
        };
        let Ok(manager) = rt.send_target_cookie(send) else {
            idle(rt)
        };
        if manager == 0 || manager as u32 != peer.as_raw() {
            idle(rt);
        }
        let mut guards = GuardSettlement::default();
        let mut pages = [0; 5];
        let mut worker = 0;
        let mut confirmed = 0usize;
        // Manager identity is pinned by the delegated send token. The worker
        // echoes the actual five DMA registrations, in order, before its notice.
        for _ in 0..12 {
            let Ok(msg) = rt.receive() else {
                break;
            };
            if manager_matches(manager, msg.sender, msg.sender_generation) {
                #[cfg(feature = "driver-manager-settle")]
                if let Some(released) = released_prefix(msg.payload)
                    && worker != 0
                    && guards.complete()
                    && msg.capabilities.iter().all(Option::is_none)
                {
                    if !wait_old_dead(rt, peer, manager) {
                        break;
                    }
                    if !guards.adopt_release(released) {
                        break;
                    }
                    let mut ledger = SettlementLedger::new();
                    if settle_guards(&mut guards, &mut ledger, rt, 1, 1, IsolationOwner::Manager)
                        && guards.remaining() == 0
                        && guards.dropped_count() == 5
                    {
                        let mut line = *b"DRVLOSS|released_after=0";
                        *line.last_mut().unwrap() += (5 - released) as u8;
                        witness(rt, &line);
                        witness(rt, b"DRVLOSS|remaining=0");
                        if let Ok(exit) = rt.dev_ioport_create(0xf4, 1) {
                            let _ = rt.dev_ioport_out(exit, 0xf4, 16);
                        }
                    } else {
                        diag_value(
                            rt,
                            b"custody_failed_step",
                            u64::from(guards.failed_step().unwrap_or(255)),
                        );
                    }
                    idle(rt);
                }
                if worker == 0 {
                    if msg.payload >> 32 == 0
                        || msg.payload as u32 == 0
                        || msg.payload == manager
                        || msg.capabilities.iter().any(Option::is_some)
                    {
                        break;
                    }
                    worker = msg.payload;
                } else {
                    let Some((index, phys)) = decode_dma_phys(msg.payload) else {
                        break;
                    };
                    let Some(cap) = msg.capabilities[0] else {
                        break;
                    };
                    if msg.capabilities[1..].iter().any(Option::is_some)
                        || pages.contains(&phys)
                        || !guards.install(index as usize, cap)
                    {
                        break;
                    }
                    pages[index as usize] = phys;
                }
                continue;
            }
            if !manager_matches(worker, msg.sender, msg.sender_generation)
                || msg.capabilities.iter().any(Option::is_some)
                || !guards.complete()
            {
                break;
            }
            if confirmed < pages.len() {
                if decode_pins(msg.payload) != Some((confirmed as u8, pages[confirmed])) {
                    break;
                }
                confirmed += 1;
                continue;
            }
            if msg.payload == ISOLATED_NOTICE && old_instance_gone(manager, rt.task_cookie(peer)) {
                let mut ledger = SettlementLedger::new();
                let record = isolate_settlement(
                    &mut ledger,
                    &guards,
                    1,
                    1,
                    IsolationOwner::ManagerWithWorker(worker),
                );
                if record.remaining != 5 || record.dropped != 0 || !record.outstanding() {
                    break;
                }
                for index in 0..5 {
                    let Some(cap) = guards.cap(index) else {
                        idle(rt)
                    };
                    // The settlement manager must not be able to read these pages.
                    if rt.cap_derive(cap, Rights::from_bits(1 << 1)) != Err(Error::Denied) {
                        diag_flag(rt, b"custody_not_restricted");
                        idle(rt);
                    }
                    let Ok(proof) = rt.cap_derive(cap, Rights::from_bits(1 << 4)) else {
                        diag_flag(rt, b"custody_right_missing");
                        idle(rt);
                    };
                    if rt.cap_drop(proof).is_err() {
                        idle(rt);
                    }
                }
                witness(rt, b"DRVLOSS|custody=5");
                if let Ok(exit) = rt.dev_ioport_create(0xf4, 1) {
                    let _ = rt.dev_ioport_out(exit, 0xf4, 16);
                }
                idle(rt);
            }
        }
        diag_value(rt, b"custody_incomplete", u64::from(guards.remaining()));
        diag_flag(rt, b"custody_invalid");
        idle(rt)
    }

    /// 独立接管驱动任务（epoch 2，由管理器创建并以新 Task cookie 授权）。
    ///
    /// 阶段 1：等待管理器 Go（载荷 = 旧实例 cookie）→ 有界重试
    /// `Device::open_bound_quiesced`（旧失效未确认时 `Error::Again` 保留不释放），
    /// 成功即旧绑定释放（上下文/IOTLB 失效分别完成的唯一用户态证据）并取得真实
    /// 停止读回 → 上报 Prepared，不分配 DMA 页、不协商、不发请求。
    /// 阶段 2：仅收到管理器监督许可 `ACTIVATE`（epoch 2）后才 `activate`、以新
    /// 实例身份读回已知块、用真实旧身份（cookie/队列代次/头）判定迟到完成被拒、
    /// 关闭设备并上报 Done。拒绝/Abort 时保留映射资源（隔离）而不输出成功。
    pub fn worker(
        runtime: &Runtime<X86_64Transport>,
        _self_cap_raw: u64,
        send_cap_raw: u64,
        peer_raw: u64,
    ) -> ! {
        let peer = TaskId::from_raw(peer_raw as u32);
        let Ok(send) = Capability::from_raw(send_cap_raw) else {
            idle(runtime)
        };
        // Pin the manager incarnation from the delegated send capability,
        // never from the first untrusted message or a later task-slot lookup.
        let Ok(manager) = runtime.send_target_cookie(send) else {
            idle(runtime)
        };
        if manager == 0 || manager as u32 != peer.as_raw() {
            idle(runtime);
        }
        #[cfg(all(
            feature = "driver-manager-loss",
            not(feature = "driver-manager-settle")
        ))]
        let custody;
        let old_cookie = loop {
            match runtime.receive() {
                Ok(message)
                    if manager_matches(manager, message.sender, message.sender_generation)
                        && message.payload != 0 =>
                {
                    if message.payload == DRIVER_DEATH_ABORT_TAG {
                        idle(runtime);
                    }
                    #[cfg(all(
                        feature = "driver-manager-loss",
                        not(feature = "driver-manager-settle")
                    ))]
                    {
                        let Some(token) = message.capabilities[0] else {
                            idle(runtime)
                        };
                        let Ok(target) = runtime.send_target_cookie(token) else {
                            idle(runtime)
                        };
                        custody = (TaskId::from_raw(target as u32), token);
                    }
                    break message.payload;
                }
                Ok(_) => continue,
                Err(_) => core::hint::spin_loop(),
            }
        };
        let mut forbidden = [0u64; 5];
        let mut old_caps: [Option<Capability>; 5] = [None; 5];
        let mut forbidden_mask = 0u8;
        let mut pin_polls = 0u32;
        while forbidden_mask != 0x1f {
            match runtime.try_receive() {
                Ok(Some(message))
                    if manager_matches(manager, message.sender, message.sender_generation) =>
                {
                    if message.payload == DRIVER_DEATH_ABORT_TAG {
                        idle(runtime);
                    }
                    if let Some((index, phys)) = decode_dma_phys(message.payload)
                        && usize::from(index) < 5
                    {
                        forbidden[usize::from(index)] = phys;
                        old_caps[usize::from(index)] = message.capabilities[0];
                        forbidden_mask |= 1 << index;
                    }
                }
                Ok(_) => {}
                Err(_) => {}
            }
            pin_polls = pin_polls.saturating_add(1);
            if pin_polls >= 1_000_000 {
                idle(runtime);
            }
            let _ = runtime.yield_task();
        }
        if old_caps.iter().any(Option::is_none) {
            let _ = send_retry(runtime, peer, send, prepare_failed_payload(3));
            idle(runtime);
        }
        for (index, phys) in forbidden.iter().enumerate() {
            if *phys != 0 {
                let _ = send_retry(runtime, peer, send, pins_payload(index as u8, *phys));
            }
        }
        let mut retries = 0u32;
        let mut pending_seen = false;
        let mut prepared = Err(1u8);
        loop {
            match Device::open_bound_quiesced(runtime, DEVICE_BDF, &forbidden, &old_caps) {
                Ok(pair) => {
                    prepared = Ok(pair);
                    break;
                }
                Err(Error::Again) => {
                    pending_seen = true;
                    if retries >= REBIND_RETRIES {
                        break;
                    }
                    retries += 1;
                    let _ = runtime.yield_task();
                }
                Err(_) => {
                    prepared = Err(2u8);
                    break;
                }
            }
        }
        let (mut device, new_domain_id) = match prepared {
            Ok(pair) => pair,
            Err(reason) => {
                let _ = send_retry(runtime, peer, send, prepare_failed_payload(reason));
                idle(runtime);
            }
        };
        let readback = device.stop_readback();
        {
            let guard_phys = device.guard_phys();
            let guard_count = device.guard_count();
            let mut guard_mask = 0u8;
            for (index, phys) in forbidden.iter().enumerate() {
                if *phys != 0 && guard_phys.contains(phys) && index < 8 {
                    guard_mask |= 1 << index;
                }
            }
            let _ = send_retry(
                runtime,
                peer,
                send,
                guard_report_payload(guard_mask, guard_count),
            );
            for index in 0..guard_count {
                let phys = guard_phys[usize::from(index)];
                if phys != 0 {
                    let _ = send_retry(runtime, peer, send, guard_phys_payload(index, phys));
                }
            }
        }
        let _ = send_retry(
            runtime,
            peer,
            send,
            prepared_payload(readback, new_domain_id, retries, pending_seen),
        );
        // No new-instance operation (feature negotiation, DMA page allocation,
        // queue programming, device request) runs before supervisor permission.
        // If the pinned manager dies before sending ACTIVATE, the worker refuses
        // activation even if the manager task slot is later reused (full cookie
        // compare) and keeps the device/guards isolated with a terminal diag.
        let deadline = ticks_now(runtime).saturating_add(TAKEOVER_TIMEOUT_TICKS);
        let mut polls = 0;
        let (old_head, old_queue_generation, epoch) = loop {
            // A dead manager may leave no queued message. Poll even when the
            // inbox contains unrelated traffic, and check after dequeue.
            let incoming = runtime.try_receive();
            let observed = runtime.task_cookie(peer);
            if old_instance_gone(manager, observed) {
                diag_value(runtime, b"manager_lost", manager);
                diag_value(runtime, b"held_guards", u64::from(device.guard_count()));
                let pins = device.guard_phys();
                let intact = device.guard_count() == 5
                    && pins[..5] == forbidden
                    && forbidden
                        .iter()
                        .enumerate()
                        .all(|(i, p)| *p != 0 && !pins[..i].contains(p));
                core::mem::forget(device);
                if intact {
                    witness(runtime, b"DRVLOSS|isolated=5");
                    #[cfg(all(
                        feature = "driver-manager-loss",
                        not(feature = "driver-manager-settle")
                    ))]
                    {
                        for (index, phys) in pins[..5].iter().enumerate() {
                            if !send_retry(
                                runtime,
                                custody.0,
                                custody.1,
                                pins_payload(index as u8, *phys),
                            ) {
                                idle(runtime);
                            }
                        }
                        let _ = send_retry(runtime, custody.0, custody.1, ISOLATED_NOTICE);
                    }
                }
                idle(runtime);
            }
            polls += 1;
            if takeover_expired(runtime.physical_ticks().ok(), deadline, polls) {
                diag_flag(runtime, b"activation_timeout");
                core::mem::forget(device);
                idle(runtime);
            }
            match incoming {
                Ok(Some(message))
                    if manager_matches(manager, message.sender, message.sender_generation) =>
                {
                    let alive = observed == Ok(manager);
                    match worker_activation_decision(
                        manager,
                        message.sender,
                        message.sender_generation,
                        message.payload,
                        alive,
                    ) {
                        WorkerDecision::Activate {
                            old_head,
                            old_queue_generation,
                            epoch,
                        } => break (old_head, old_queue_generation, epoch),
                        WorkerDecision::Abort => {
                            core::mem::forget(device);
                            idle(runtime);
                        }
                        WorkerDecision::Ignore => continue,
                        WorkerDecision::ManagerLost => {
                            diag_value(runtime, b"manager_lost", manager);
                            core::mem::forget(device);
                            idle(runtime);
                        }
                        WorkerDecision::RefuseEpoch(refused) => {
                            diag_value(runtime, b"epoch_refused", u64::from(refused));
                            core::mem::forget(device);
                            idle(runtime);
                        }
                    }
                }
                _ => {
                    let _ = runtime.yield_task();
                }
            }
        };
        if epoch != REBOUND_EPOCH {
            core::mem::forget(device);
            idle(runtime);
        }
        if device
            .activate_with_guards(runtime, &forbidden, |stage| {
                let _ = send_retry(runtime, peer, send, stage_payload(stage));
            })
            .is_ok()
        {
            let guard_phys = device.guard_phys();
            let guard_count = device.guard_count();
            let mut guard_mask = 0u8;
            for (index, phys) in forbidden.iter().enumerate() {
                if *phys != 0 && guard_phys.contains(phys) && index < 8 {
                    guard_mask |= 1 << index;
                }
            }
            let _ = send_retry(
                runtime,
                peer,
                send,
                guard_report_payload(guard_mask, guard_count),
            );
            for index in 0..guard_count {
                let phys = guard_phys[usize::from(index)];
                if phys != 0 {
                    let _ = send_retry(runtime, peer, send, guard_phys_payload(index, phys));
                }
            }
            let new_phys = device.dma_phys();
            for (index, phys) in new_phys.iter().enumerate() {
                if *phys != 0 {
                    let _ = send_retry(runtime, peer, send, dma_phys_payload(index as u8, *phys));
                }
            }
            let cookie = runtime
                .task_id()
                .ok()
                .and_then(|task| runtime.task_cookie(task).ok())
                .unwrap_or(0);
            let mut read_ok = false;
            let mut queue_generation = 0u32;
            let mut verdict = CompletionVerdict::RejectUnknownHead;
            if cookie != 0 && cookie != old_cookie {
                let instance = DriverInstance {
                    instance_epoch: REBOUND_EPOCH,
                    task: TaskIdentity::from_cookie(cookie),
                    bdf: DEVICE_BDF,
                    domain_id: new_domain_id,
                    quota_domain: cookie,
                    audit_seq: 0,
                };
                queue_generation = device.queue_generation().unwrap_or(0);
                let mut completion = CompletionGate::new(instance, queue_generation);
                verdict = classify_late_completion(
                    &mut completion,
                    old_cookie,
                    old_queue_generation,
                    old_head,
                );
                let mut bytes = [0u8; BLOCK_BYTES];
                // Reissue the interrupted idempotent read, then alternate
                // distinct blocks so stale buffer contents cannot pass.
                read_ok = [IN_FLIGHT_BLOCK, REUSED_BLOCK, IN_FLIGHT_BLOCK, REUSED_BLOCK]
                    .into_iter()
                    .all(|block| {
                        bytes.fill(0);
                        device.execute(runtime, READ, block, &mut bytes).is_ok()
                            && block_matches(block, &bytes)
                    });
            }
            #[cfg(not(feature = "driver-death-r4"))]
            {
                let closed = device.close_after_takeover(runtime).is_ok();
                let _ = send_retry(
                    runtime,
                    peer,
                    send,
                    done_payload(
                        true,
                        read_ok,
                        closed,
                        verdict,
                        new_domain_id,
                        queue_generation,
                    ),
                );
                idle(runtime);
            }
            #[cfg(feature = "driver-death-r4")]
            serve_r4_worker(
                runtime,
                device,
                peer,
                send,
                manager,
                old_cookie,
                read_ok,
                verdict,
                new_domain_id,
                queue_generation,
            );
        }
        // Activation failed: keep the mapped window/state isolated, report no success.
        core::mem::forget(device);
        let _ = send_retry(
            runtime,
            peer,
            send,
            done_payload(
                false,
                false,
                false,
                CompletionVerdict::RejectUnknownHead,
                new_domain_id,
                0,
            ),
        );
        idle(runtime)
    }
}

#[cfg(feature = "driver-manager-loss")]
pub use probe::custodian;
#[cfg(feature = "driver-death")]
pub use probe::{
    TAKEOVER_TIMEOUT_TICKS, TakeoverResult, diag_flag, diag_pages, diag_r4_value, diag_takeover,
    diag_value, dynamic_requests, finish_dynamic_app, now_ms, other_domain, run, run_r4, ticks_now,
    wait_old_dead, witness, worker,
};

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use prima_runtime::TransportError;
    use prima_runtime::device::{IoQuotaLedger, IoQuotaLimits, VirtQueue};
    use prima_runtime::protocol::{
        SERVICE_BLOCK_QUOTA_GLOBAL_BYTES, SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS,
        SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES, SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS,
    };
    use prima_runtime::{Error as RtError, Runtime};

    #[test]
    fn death_requires_absence_or_same_slot_successor() {
        let old = (2u64 << 32) | 8;
        for result in [
            Ok(old),
            Ok(0),
            Ok(old + 1),
            Err(Error::Again),
            Err(Error::InvalidResponse),
        ] {
            assert!(!old_instance_gone(old, result));
        }
        assert!(old_instance_gone(old, Err(Error::NotFound)));
        assert!(old_instance_gone(old, Ok(old + (1 << 32))));
    }

    #[test]
    fn worker_rejects_recycled_manager_and_missing_sender() {
        let manager = (2u64 << 32) | 8;
        let peer = Some(prima_runtime::TaskId::from_raw(8));
        assert!(manager_matches(manager, peer, 2));
        assert!(!manager_matches(manager, peer, 3));
        assert!(!manager_matches(manager, None, 2));
    }

    #[test]
    fn takeover_deadline_bounds_missing_and_frozen_clocks() {
        assert!(takeover_expired(None, 500, 0));
        assert!(!takeover_expired(Some(499), 500, TAKEOVER_POLL_LIMIT - 1));
        assert!(takeover_expired(Some(500), 500, 1));
        assert!(takeover_expired(Some(0), 500, TAKEOVER_POLL_LIMIT));
    }

    fn instance(epoch: u32, id: u32, generation: u32, did: u16) -> DriverInstance {
        DriverInstance {
            instance_epoch: epoch,
            task: TaskIdentity {
                task_id: id,
                generation,
            },
            bdf: DEVICE_BDF,
            domain_id: did,
            quota_domain: (generation as u64) << 32 | id as u64,
            audit_seq: 17,
        }
    }

    #[test]
    fn injection_records_request_task_generation_domain_quota_and_audit() {
        let old = instance(1, 7, 3, 1);
        let in_flight = InFlightRequest {
            request: RequestIdentity {
                instance_cookie: old.task.cookie(),
                queue_generation: 1,
                head: 3,
            },
            request_seq: 5,
            op: 1,
            block: IN_FLIGHT_BLOCK,
            quota_lease: 42,
        };
        let captured = DriverDeathInjection::capture(old, in_flight);
        assert_eq!(captured.point, "after_submit_before_harvest");
        assert_eq!(captured.instance.task.cookie(), (3u64 << 32) | 7);
        assert_eq!(
            TaskIdentity::from_cookie(captured.instance.task.cookie()),
            old.task
        );
        assert_eq!(captured.instance.bdf, 0x20);
        assert_eq!(captured.instance.domain_id, 1);
        assert_eq!(captured.instance.quota_domain, (3u64 << 32) | 7);
        assert_eq!(captured.instance.audit_seq, 17);
        assert_eq!(captured.in_flight.request.head, 3);
        assert_eq!(captured.in_flight.quota_lease, 42);
        // ARMED 载荷冻结：tag 高 16 位 + head + 旧 DID。
        let payload = armed_payload(3, 2);
        assert_eq!(payload >> 48, 0xdd01);
        assert_eq!(decode_armed(payload), Some((3, 2)));
        assert_eq!(decode_armed(0x1234_0000_0000_0000), None);
    }

    #[test]
    fn old_generation_reply_and_out_of_order_sequence_rejected() {
        let client = (2u64 << 32) | 7;
        assert_eq!(classify_request(client, client, 1, 0), ReplyVerdict::Accept);
        assert_eq!(
            classify_request((1u64 << 32) | 7, client, 1, 0),
            ReplyVerdict::RejectStaleGeneration
        );
        assert_eq!(
            classify_request((2u64 << 32) | 8, client, 1, 0),
            ReplyVerdict::RejectWrongSender
        );
        assert_eq!(
            classify_request(client, client, 1, 1),
            ReplyVerdict::RejectStaleSequence
        );
        assert_eq!(
            classify_request(client, client, 0, 0),
            ReplyVerdict::RejectStaleSequence
        );
    }

    #[test]
    fn reuse_requires_stop_and_invalidation_then_new_epoch_and_cookie() {
        let old_cookie = (1u64 << 32) | 6;
        let new_cookie = (1u64 << 32) | 3;
        let mut gate = ReuseGate::new(1, old_cookie);
        assert!(!gate.confirm_device_stopped(0xff));
        assert!(!gate.proof().reset_confirmed);
        assert!(!gate.confirm_dma_invalidated(true, false));
        assert!(!gate.proof().dma_invalidated);
        // 未确认停止/DMA 时，新实例与旧实例都不能提交。
        assert_eq!(
            gate.bind_new(2, new_cookie),
            Err(GateError::StopUnconfirmed)
        );
        assert_eq!(
            gate.accepts_submission(1, old_cookie),
            SubmitVerdict::RejectOldInstance
        );
        assert_eq!(
            gate.accepts_submission(2, new_cookie),
            SubmitVerdict::RejectUnconfirmedStop
        );
        assert!(gate.confirm_device_stopped(0));
        assert!(!gate.proof().reusable());
        assert!(gate.confirm_dma_invalidated(true, true));
        assert!(gate.proof().reusable());
        // 两项确认后仍拒绝旧 epoch、旧 cookie 与完全相同的实例 cookie。
        assert_eq!(gate.bind_new(1, new_cookie), Err(GateError::StaleEpoch));
        assert_eq!(
            gate.bind_new(2, old_cookie),
            Err(GateError::DuplicateInstance)
        );
        assert_eq!(gate.bind_new(2, 0), Err(GateError::InvalidCookie));
        assert_eq!(
            gate.accepts_submission(1, old_cookie),
            SubmitVerdict::RejectOldInstance
        );
        assert_eq!(gate.bind_new(2, new_cookie), Ok(()));
        assert_eq!(
            gate.accepts_submission(2, new_cookie),
            SubmitVerdict::Accept
        );
        assert_eq!(
            gate.accepts_submission(3, new_cookie),
            SubmitVerdict::RejectStaleEpoch
        );
        assert_eq!(
            gate.accepts_submission(2, (2u64 << 32) | 3),
            SubmitVerdict::RejectStaleCookie
        );
        assert_eq!(
            gate.accepts_submission(1, old_cookie),
            SubmitVerdict::RejectOldInstance
        );
    }

    #[test]
    fn late_completion_from_old_instance_or_generation_never_hits_new_request() {
        let old = instance(1, 6, 4, 1);
        let new = instance(2, 3, 1, 1);
        let old_cookie = old.task.cookie();
        let new_cookie = new.task.cookie();
        let mut gate = CompletionGate::new(new, 1);
        let new_req = RequestIdentity {
            instance_cookie: new_cookie,
            queue_generation: 1,
            head: 3,
        };
        assert_eq!(gate.arm(new_req), Ok(()));
        // 旧实例的迟到完成：即使队列代次与头描述符相同也必须拒绝。
        assert_eq!(
            gate.observe(RequestIdentity {
                instance_cookie: old_cookie,
                queue_generation: 1,
                head: 3,
            }),
            CompletionVerdict::RejectStaleGeneration
        );
        // 同实例但旧队列代次（复位前队列）被拒。
        assert_eq!(
            gate.observe(RequestIdentity {
                instance_cookie: new_cookie,
                queue_generation: 0,
                head: 3,
            }),
            CompletionVerdict::RejectStaleQueueGeneration
        );
        // 未知头/重复完成不改变在途归属。
        assert_eq!(
            gate.observe(RequestIdentity {
                instance_cookie: new_cookie,
                queue_generation: 1,
                head: 7,
            }),
            CompletionVerdict::RejectUnknownHead
        );
        assert_eq!(gate.observe(new_req), CompletionVerdict::Accept);
        assert_eq!(gate.observe(new_req), CompletionVerdict::RejectDuplicate);
        // 旧代次完成不能命中已经完成的新请求，也不能重新武装自己。
        assert_eq!(
            gate.arm(RequestIdentity {
                instance_cookie: old_cookie,
                queue_generation: 1,
                head: 0,
            }),
            Err(CompletionVerdict::RejectStaleGeneration)
        );
    }

    fn production_limits() -> IoQuotaLimits {
        IoQuotaLimits::new(
            [
                SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES,
                SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS,
                0,
                0,
            ],
            [
                SERVICE_BLOCK_QUOTA_GLOBAL_BYTES,
                SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS,
                0,
                0,
            ],
        )
    }

    #[test]
    fn production_limits_exhaust_64_lease_slots_before_domain_4096_quota() {
        assert_eq!(SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS, 4096);
        assert_eq!(SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS, 16384);
        assert_eq!(prima_runtime::device::MAX_IO_LEASES, 64);
        let mut ledger = IoQuotaLedger::new(production_limits());
        let domain = 0x0000_0007_0000_0001u64;
        let bytes = 4096 + 16;
        let mut leases = [None; 64];
        for slot in leases.iter_mut() {
            *slot = Some(
                ledger
                    .admit_block(domain, bytes)
                    .expect("lease slot within 64 admitted"),
            );
        }
        assert_eq!(ledger.active_leases(), 64);
        assert_eq!(
            ledger.in_flight(domain, IoDimension::DiskRequests),
            64,
            "64 < 4096: domain request quota is not the first ceiling"
        );
        assert_eq!(ledger.global_in_flight(IoDimension::DiskRequests), 64);
        let error = ledger.admit_block(domain, bytes).unwrap_err();
        assert_eq!(error, IoQuotaError::LeaseTableFull);
        assert_eq!(classify_admission(error), CapacityClass::LeaseTableFull);
        assert_eq!(classify_admission(error).code(), 4);
        // 结算后槽位与账目恢复，不泄漏。
        for lease in leases.into_iter().flatten() {
            assert_eq!(
                ledger.settle_block(lease, prima_runtime::device::BlockIoOutcome::Cancelled),
                Ok(())
            );
        }
        assert_eq!(ledger.active_leases(), 0);
        assert!(ledger.admit_block(domain, bytes).is_ok());
    }

    #[test]
    fn disk_test_fixture_limit_separates_domain_quota_from_lease_slots() {
        // `disk-test` 的同步服务夹具把每域请求额度调为 1；只有此时可直接观察
        // DomainExhausted（域额度）而账本仍有 63 个空闲租约槽。
        let mut limits = production_limits();
        limits.per_domain[IoDimension::DiskRequests.index()] = 1;
        let mut ledger = IoQuotaLedger::new(limits);
        let domain = 0x0000_0002_0000_0007u64;
        let other = 0x0000_0002_0000_0008u64;
        let first = ledger.admit_block(domain, 16).expect("first admitted");
        let error = ledger.admit_block(domain, 16).unwrap_err();
        assert_eq!(
            error,
            IoQuotaError::DomainExhausted {
                domain,
                dimension: IoDimension::DiskRequests
            }
        );
        assert_eq!(classify_admission(error).code(), 1);
        assert_eq!(
            classify_admission(error),
            CapacityClass::DomainQuota {
                dimension: IoDimension::DiskRequests
            }
        );
        assert_eq!(ledger.active_leases(), 1, "lease slots still available");
        // 另一域不受此域额度耗尽影响。
        let second = ledger
            .admit_block(other, 16)
            .expect("other domain admitted");
        assert_eq!(ledger.active_leases(), 2);
        assert_eq!(
            ledger.settle_block(first, prima_runtime::device::BlockIoOutcome::Failed),
            Ok(())
        );
        assert_eq!(
            ledger.settle_block(second, prima_runtime::device::BlockIoOutcome::Failed),
            Ok(())
        );
        assert!(ledger.admit_block(domain, 16).is_ok());
    }

    #[test]
    fn global_exhaustion_is_distinct_and_latches_fail_stop() {
        let mut limits = production_limits();
        limits.global[IoDimension::DiskRequests.index()] = 2;
        let mut ledger = IoQuotaLedger::new(limits);
        let a = ledger.admit_block(0x0000_0001_0000_0001, 16).unwrap();
        let b = ledger.admit_block(0x0000_0001_0000_0002, 16).unwrap();
        let error = ledger.admit_block(0x0000_0001_0000_0003, 16).unwrap_err();
        assert_eq!(
            error,
            IoQuotaError::GlobalExhausted {
                dimension: IoDimension::DiskRequests
            }
        );
        assert_eq!(classify_admission(error).code(), 2);
        assert!(ledger.is_failed_stop());
        assert_eq!(
            ledger.admit_block(0x0000_0001_0000_0004, 16),
            Err(IoQuotaError::FailStopped)
        );
        assert_eq!(classify_admission(IoQuotaError::FailStopped).code(), 3);
        let _ = (a, b);
    }

    #[test]
    fn guard_settlement_resumes_each_failed_step_without_replaying_successes() {
        use core::cell::Cell;
        struct Trace {
            next: Cell<usize>,
            fail_at: Cell<Option<usize>>,
        }
        impl prima_runtime::SyscallTransport for Trace {
            fn invoke(&self, number: u64, args: [u64; 6]) -> Result<u64, TransportError> {
                if number == 97 {
                    return Ok(0);
                }
                let i = self.next.get();
                // unregister the manager mapping, then destroy/drop each segment.
                assert_eq!(number, [98, 16, 12, 16, 12, 16, 12, 16, 12, 16, 12][i]);
                assert_eq!(args[0], 0x100000001 + i.saturating_sub(1) as u64 / 2);
                if self.fail_at.get() == Some(i) {
                    self.fail_at.set(None);
                    return Err(TransportError::NotUserMode);
                }
                self.next.set(i + 1);
                Ok(0)
            }
        }
        for failed in 0..11 {
            let rt = Runtime::new(Trace {
                next: Cell::new(0),
                fail_at: Cell::new(Some(failed)),
            });
            let mut guards = GuardSettlement::default();
            for i in 0..5 {
                let cap = prima_runtime::Capability::from_raw(0x100000001 + i as u64).unwrap();
                assert!(guards.install(i, cap));
                assert!(!guards.install(i, cap));
            }
            assert!(guards.reclaim(&rt).is_err());
            guards.reserve(&rt).unwrap();
            assert!(guards.reserve(&rt).is_err());
            assert!(guards.reclaim(&rt).is_err());
            guards.reclaim(&rt).unwrap();
            guards.reclaim(&rt).unwrap();
            assert!(guards.caps.iter().all(Option::is_none));
            assert_eq!(rt.into_transport().next.get(), 11);
        }
    }

    struct Never;
    impl prima_runtime::SyscallTransport for Never {
        fn invoke(&self, _: u64, _: [u64; 6]) -> core::result::Result<u64, TransportError> {
            unreachable!("the queue only performs user-memory accesses")
        }
    }

    #[repr(align(4096))]
    struct Page([u8; 4096]);

    #[test]
    fn device_queue_exhaustion_is_distinct_from_quota_errors() {
        let runtime = Runtime::new(Never);
        let mut page = Page([0u8; 4096]);
        let base = page.0.as_mut_ptr() as u64;
        let (desc, avail, used, common, notify) =
            (base, base + 0x400, base + 0x800, base + 0xc00, base + 0xd00);
        runtime.write_user_u16(common + 0x18, 4).unwrap();
        let mut queue = VirtQueue::new(
            &runtime, common, notify, desc, 0x1000, avail, 0x2000, used, 0x3000,
        )
        .unwrap();
        // 一个 3 描述符块请求链占满 4 槽队列中唯一连续可分配区间。
        let first = queue
            .submit_chain_mixed(
                &runtime,
                &[(0x5000, 16, false), (0x6000, 4096, true), (0x7000, 1, true)],
            )
            .unwrap();
        assert_eq!(first, 0);
        let error = queue
            .submit_chain_mixed(
                &runtime,
                &[(0x5000, 16, false), (0x6000, 4096, true), (0x7000, 1, true)],
            )
            .unwrap_err();
        assert_eq!(error, RtError::Again);
        assert_eq!(
            classify_submit_error(error, true),
            CapacityClass::DeviceQueueFull
        );
        assert_eq!(classify_submit_error(error, true).code(), 6);
        // 轮询预算耗尽也返回 Again，但不是队列耗尽，不得混为同一结局。
        assert_eq!(
            classify_submit_error(RtError::Again, false),
            CapacityClass::DeviceTimeout
        );
        assert_eq!(classify_submit_error(RtError::Again, false).code(), 7);
        assert_eq!(
            classify_submit_error(RtError::InvalidInput, false).code(),
            9
        );
        assert_eq!(
            classify_submit_error(RtError::InvalidResponse, false).code(),
            8
        );
    }

    #[test]
    fn takeover_evidence_requires_release_and_stop_readback_for_gate_and_supervisor() {
        use crate::supervision::{DriverEvent, DriverSupervisor};
        let old = (1u64 << 32) | 8;
        let manager = (1u64 << 32) | 4;
        let worker = (3u64 << 32) | 8;
        let pending = DmaInvalidationEvidence {
            old_instance_dead: true,
            binding_released: false,
            pending_observed: true,
            context: FlushOutcome::Pending,
            iotlb: FlushOutcome::Pending,
        };
        let released = DmaInvalidationEvidence::released(true);
        assert!(!pending.context_flushed() || !pending.iotlb_flushed());
        assert!(released.context_flushed() && released.iotlb_flushed());
        let mut gate = ReuseGate::new(1, old);
        assert_eq!(
            gate.confirm_from_evidence(0, pending),
            Err(GateError::StopUnconfirmed)
        );
        assert!(gate.proof().reset_confirmed);
        assert!(!gate.proof().dma_invalidated);
        assert!(!gate.proof().reusable());
        assert_eq!(gate.bind_new(2, worker), Err(GateError::StopUnconfirmed));
        let mut non_stop = ReuseGate::new(1, old);
        assert_eq!(
            non_stop.confirm_from_evidence(0xff, released),
            Err(GateError::StopUnconfirmed)
        );
        assert!(!non_stop.proof().reset_confirmed);
        assert!(non_stop.proof().dma_invalidated);
        assert!(!non_stop.proof().reusable());
        assert_eq!(
            non_stop.bind_new(2, worker),
            Err(GateError::StopUnconfirmed)
        );
        let mut gate = ReuseGate::new(1, old);
        assert!(gate.confirm_from_evidence(0, released).is_ok());
        assert_eq!(
            bind_authorized_instance(&mut gate, 2, old, old, manager),
            Err(GateError::DuplicateInstance)
        );
        assert_eq!(
            bind_authorized_instance(&mut gate, 2, manager, old, manager),
            Err(GateError::DuplicateInstance)
        );
        assert!(bind_authorized_instance(&mut gate, 2, worker, old, manager).is_ok());
        assert_eq!(gate.accepts_submission(2, worker), SubmitVerdict::Accept);
        let mut supervisor = DriverSupervisor::new();
        assert!(supervisor.bind_instance(0, 1, old, 0).is_ok());
        assert_eq!(
            begin_takeover(&mut supervisor, 0, 1, old, 1),
            Ok(DriverEvent::Quiesce { slot: 0, epoch: 1 })
        );
        assert!(!supervisor.accepts_submission(0, 1, old));
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0xff, released),
            Err(TakeoverRefusal::StopUnconfirmed)
        );
        assert!(!supervisor.resources_reusable(0));
        assert_eq!(
            supervisor.phase(0),
            Some(crate::supervision::DriverPhase::Quiescing)
        );
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(supervisor.bind_instance(0, 2, worker, 2), Ok(()));
    }

    #[test]
    fn worker_protocol_payloads_roundtrip_and_reject_foreign_tags() {
        let prepared = prepared_payload(0, 3, 7, true);
        assert_eq!(decode_prepared(prepared), Some((0, 3, 7, true)));
        assert_eq!(decode_prepared(armed_payload(1, 2)), None);
        assert_eq!(decode_prepare_failed(prepare_failed_payload(2)), Some(2));
        assert_eq!(decode_prepare_failed(prepared), None);
        let activate = activate_payload(5, 1, 2);
        assert_eq!(decode_activate(activate), Some((5, 1, 2)));
        assert_eq!(decode_activate(prepared), None);
        for verdict in [
            CompletionVerdict::Accept,
            CompletionVerdict::RejectStaleGeneration,
            CompletionVerdict::RejectStaleQueueGeneration,
            CompletionVerdict::RejectUnknownHead,
            CompletionVerdict::RejectDuplicate,
        ] {
            let payload = done_payload(true, true, false, verdict, 3, 2);
            assert_eq!(
                decode_done(payload),
                Some((true, true, false, verdict, 3, 2))
            );
        }
        assert_eq!(decode_done(activate), None);
        for index in 0..5u8 {
            let phys = 0x24d000 + u64::from(index) * 0x1000;
            let payload = dma_phys_payload(index, phys);
            assert_eq!(decode_dma_phys(payload), Some((index, phys)));
            assert_eq!(decode_dma_phys(payload ^ (1 << 63)), None);
        }
        assert_eq!(decode_dma_phys(dma_phys_payload(5, 0x1000)), None);
        assert_eq!(decode_dma_phys(prepared), None);
        assert_eq!(decode_stage(stage_payload(3)), Some(3));
        assert_eq!(decode_stage(prepared), None);
        for index in 0..5u8 {
            let phys = 0x24e000 + u64::from(index) * 0x4000;
            assert_eq!(decode_pins(pins_payload(index, phys)), Some((index, phys)));
            assert_eq!(decode_dma_phys(pins_payload(index, phys)), None);
        }
        assert_eq!(
            decode_guard_report(guard_report_payload(0x1f, 5)),
            Some((0x1f, 5))
        );
        assert_eq!(decode_guard_report(pins_payload(0, 0x24e000)), None);
        for index in 0..10u8 {
            let phys = 0x250000 + u64::from(index) * 0x1000;
            assert_eq!(
                decode_guard_phys(guard_phys_payload(index, phys)),
                Some((index, phys))
            );
        }
        assert_eq!(decode_guard_phys(guard_phys_payload(10, 0x250000)), None);
        assert_eq!(decode_guard_phys(guard_report_payload(0x1f, 5)), None);
    }

    #[test]
    fn late_completion_uses_real_old_identity_and_old_resource_epoch_misses_new() {
        let old = (1u64 << 32) | 8;
        let worker = (3u64 << 32) | 8;
        let manager = (1u64 << 32) | 4;
        let identity = new_instance_identity(REBOUND_EPOCH, worker, old, manager, 3, 11).unwrap();
        let mut completion = CompletionGate::new(identity, 2);
        let verdict = classify_late_completion(&mut completion, old, OLD_QUEUE_GENERATION, 5);
        assert_eq!(verdict, CompletionVerdict::RejectStaleGeneration);
        assert!(late_completion_rejected(verdict));
        assert!(!late_completion_rejected(
            CompletionVerdict::RejectUnknownHead
        ));
        // Same instance but old queue generation is still rejected.
        assert_eq!(
            classify_late_completion(&mut completion, worker, 1, 5),
            CompletionVerdict::RejectStaleQueueGeneration
        );
        assert_eq!(
            new_instance_identity(REBOUND_EPOCH, worker, old, manager, 3, 0)
                .unwrap()
                .task,
            TaskIdentity::from_cookie(worker)
        );
    }

    fn quiesced_supervisor(old: u64) -> crate::supervision::DriverSupervisor {
        let mut supervisor = crate::supervision::DriverSupervisor::new();
        assert!(supervisor.bind_instance(0, 1, old, 0).is_ok());
        assert_eq!(
            begin_takeover(&mut supervisor, 0, 1, old, 1),
            Ok(DriverEvent::Quiesce { slot: 0, epoch: 1 })
        );
        supervisor
    }

    #[test]
    fn non_zero_stop_readback_and_single_flush_delay_or_failure_block_permit() {
        let old = (1u64 << 32) | 8;
        let new = (3u64 << 32) | 8;
        let released = DmaInvalidationEvidence::released(true);
        // 设备停止超时/读回非零：不得许可、不得绑定、不得提前复用。
        let mut supervisor = quiesced_supervisor(old);
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0xff, released),
            Err(TakeoverRefusal::StopUnconfirmed)
        );
        assert_eq!(supervisor.phase(0), Some(DriverPhase::Quiescing));
        assert_eq!(supervisor.pending_settlement(0), Some(1));
        assert!(!supervisor.resources_reusable(0));
        let mut gate = ReuseGate::new(1, old);
        assert_eq!(
            gate.confirm_from_evidence(0xff, released),
            Err(GateError::StopUnconfirmed)
        );
        assert!(gate.proof().dma_invalidated);
        assert!(!gate.proof().reusable());
        assert_eq!(gate.bind_new(2, new), Err(GateError::StopUnconfirmed));
        // 迟到停止确认到达后只结算一次。
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(supervisor.phase(0), Some(DriverPhase::AwaitingBind));
        // 上下文与 IOTLB 失效分别延迟/失败（各只延迟一项）：
        // 1) 真实内核证据：旧绑定未释放（dev_iommu_bind 仍 EAGAIN）。
        let cases = [
            (FlushOutcome::Completed, FlushOutcome::Pending),
            (FlushOutcome::Pending, FlushOutcome::Completed),
            (FlushOutcome::Completed, FlushOutcome::Failed),
            (FlushOutcome::Failed, FlushOutcome::Completed),
            (FlushOutcome::Failed, FlushOutcome::Failed),
        ];
        for (context, iotlb) in cases {
            let mut supervisor = quiesced_supervisor(old);
            let incomplete = DmaInvalidationEvidence::flush_incomplete(context, iotlb, true);
            assert!(!incomplete.context_flushed());
            assert!(!incomplete.iotlb_flushed());
            assert!(!incomplete.both_flushed());
            assert_eq!(
                confirm_takeover(&mut supervisor, 0, 1, 0, incomplete),
                Err(TakeoverRefusal::DmaUnconfirmed)
            );
            assert_eq!(supervisor.phase(0), Some(DriverPhase::Quiescing));
            assert_eq!(supervisor.pending_settlement(0), Some(1));
            assert!(!supervisor.resources_reusable(0));
            assert_eq!(
                supervisor.bind_instance(0, 2, new, 2),
                Err(crate::supervision::DriverRefusal::BindNotReady)
            );
            let mut gate = ReuseGate::new(1, old);
            assert_eq!(
                gate.confirm_from_evidence(0, incomplete),
                Err(GateError::StopUnconfirmed)
            );
            assert!(!gate.proof().dma_invalidated);
            assert_eq!(gate.bind_new(2, new), Err(GateError::StopUnconfirmed));
            // 两项分别回报完成且旧绑定释放后才许可（epoch 2）。
            assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
            assert_eq!(supervisor.phase(0), Some(DriverPhase::AwaitingBind));
        }
        // 2) 单项未完成即使绑定报告已释放也不得通过：分别判定两项。
        for (context, iotlb) in [
            (FlushOutcome::Completed, FlushOutcome::Pending),
            (FlushOutcome::Pending, FlushOutcome::Completed),
            (FlushOutcome::Completed, FlushOutcome::Failed),
            (FlushOutcome::Failed, FlushOutcome::Completed),
        ] {
            let one_missing = DmaInvalidationEvidence {
                old_instance_dead: true,
                binding_released: true,
                pending_observed: true,
                context,
                iotlb,
            };
            assert!(!one_missing.both_flushed());
            let mut supervisor = quiesced_supervisor(old);
            assert_eq!(
                confirm_takeover(&mut supervisor, 0, 1, 0, one_missing),
                Err(TakeoverRefusal::DmaUnconfirmed)
            );
            assert_eq!(supervisor.phase(0), Some(DriverPhase::Quiescing));
            assert!(!supervisor.resources_reusable(0));
            let mut gate = ReuseGate::new(1, old);
            assert_eq!(
                gate.confirm_from_evidence(0, one_missing),
                Err(GateError::StopUnconfirmed)
            );
            assert!(!gate.proof().dma_invalidated);
        }
    }

    #[test]
    fn late_confirmation_after_isolation_settles_once_and_duplicate_calls_are_idempotent() {
        let old = (1u64 << 32) | 8;
        let mut supervisor = crate::supervision::DriverSupervisor::new();
        assert!(supervisor.bind_instance(0, 1, old, 0).is_ok());
        assert!(supervisor.on_instance_ready(0, 1, old, 0));
        assert_eq!(
            supervisor.on_instance_death(0, 1, old, 0),
            Some(DriverEvent::Quiesce { slot: 0, epoch: 1 })
        );
        assert_eq!(supervisor.poll(0, 999), None);
        assert_eq!(
            supervisor.poll(0, 1_000),
            Some(DriverEvent::Isolated { slot: 0, epoch: 1 })
        );
        assert_eq!(supervisor.poll(0, 5_000), None, "isolation reported once");
        let incomplete = DmaInvalidationEvidence::flush_incomplete(
            FlushOutcome::Completed,
            FlushOutcome::Pending,
            true,
        );
        // 停止确认先到、DMA 失效仍缺一项：仍保持隔离，不产生许可。
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0, incomplete),
            Err(TakeoverRefusal::DmaUnconfirmed)
        );
        assert_eq!(supervisor.phase(0), Some(DriverPhase::Isolated));
        assert_eq!(supervisor.pending_settlement(0), Some(1));
        assert!(!supervisor.resources_reusable(0));
        let audit_after_stop = supervisor.audit_len();
        // 重复调用同一不完整确认：不重复审计、不产生事件。
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0, incomplete),
            Err(TakeoverRefusal::DmaUnconfirmed)
        );
        assert_eq!(supervisor.audit_len(), audit_after_stop);
        // 迟到完整失效确认：在隔离态完成结算一次。
        let released = DmaInvalidationEvidence::released(true);
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(supervisor.phase(0), Some(DriverPhase::AwaitingBind));
        assert_eq!(supervisor.pending_settlement(0), None);
        assert!(supervisor.resources_reusable(0));
        let settled_audit = supervisor.audit_len();
        // 重复完整确认幂等：返回同一 epoch、无新审计、无新事件。
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(supervisor.audit_len(), settled_audit);
        assert_eq!(supervisor.confirm_device_stopped(0, 1), None);
        assert_eq!(supervisor.confirm_dma_invalidated(0, 1), None);
        assert_eq!(supervisor.audit_len(), settled_audit);
    }

    struct ScriptedReclaim {
        already_destroyed: usize,
        reversed: bool,
        next: Cell<usize>,
        fail_step: usize,
        failures_left: Cell<u32>,
        calls: Cell<u32>,
    }

    impl ScriptedReclaim {
        fn new(fail_step: usize, failures_left: u32) -> Self {
            Self {
                already_destroyed: 0,
                reversed: false,
                next: Cell::new(0),
                fail_step,
                failures_left: Cell::new(failures_left),
                calls: Cell::new(0),
            }
        }
    }

    impl prima_runtime::SyscallTransport for ScriptedReclaim {
        fn invoke(&self, number: u64, args: [u64; 6]) -> Result<u64, TransportError> {
            if number == 97 {
                return Ok(0);
            }
            let mut i = self.next.get();
            if i % 2 == 1 && i / 2 < self.already_destroyed {
                i += 1;
            }
            assert!(i < 11, "syscall after settlement completed");
            self.calls.set(self.calls.get() + 1);
            let expected = if i == 0 {
                98
            } else if i % 2 == 1 {
                16
            } else {
                12
            };
            assert_eq!(number, expected, "unexpected op at step {i}");
            let expected_cap = if i == 0 {
                0x100000001
            } else {
                0x100000001 + ((i as u64 - 1) / 2)
            };
            let expected_cap = if self.reversed {
                0x100000005 - (expected_cap - 0x100000001)
            } else {
                expected_cap
            };
            assert_eq!(args[0], expected_cap, "wrong segment at step {i}");
            if i == self.fail_step && self.failures_left.get() > 0 {
                self.failures_left.set(self.failures_left.get() - 1);
                return Err(TransportError::NotUserMode);
            }
            self.next.set(i + 1);
            Ok(0)
        }
    }

    fn installed_guards() -> GuardSettlement {
        let mut guards = GuardSettlement::default();
        for i in 0..5 {
            let cap = prima_runtime::Capability::from_raw(0x100000001 + i as u64).unwrap();
            assert!(guards.install(i, cap));
        }
        guards
    }

    #[cfg(feature = "driver-manager-settle")]
    #[test]
    fn pending_drop_transfers_destroy_progress_but_not_local_drops() {
        for count in 1..=5 {
            let rt = Runtime::new(ScriptedReclaim::new(0, 0));
            let mut original = installed_guards();
            original.reserve(&rt).unwrap();
            for invalid in [0, 6] {
                assert!(original.checkpoint_pending_drop(&rt, invalid).is_err());
            }
            let payload = original.checkpoint_pending_drop(&rt, count).unwrap();
            assert_eq!(
                original.slot_state(count - 1),
                Some(SegmentSlotState::DestroyedPendingDrop)
            );
            assert_eq!(original.dropped_count() as usize, count - 1);
            assert_eq!(rt.into_transport().calls.get() as usize, 2 * count);
            let mut successor = installed_guards();
            assert!(successor.adopt_release(released_prefix(payload).unwrap()));
            assert!(!successor.adopt_release(count));
            let rt = Runtime::new(ScriptedReclaim {
                already_destroyed: count,
                next: Cell::new(1),
                ..ScriptedReclaim::new(2 * count, 1)
            });
            assert!(successor.reclaim(&rt).is_err());
            assert_eq!(successor.failed_step(), Some((2 * count) as u8));
            successor.reclaim(&rt).unwrap();
            assert_eq!(successor.dropped_count(), 5);
            assert_eq!(successor.remaining(), 0);
            assert_eq!(rt.into_transport().calls.get() as usize, 11 - count);
            let rt = Runtime::new(ScriptedReclaim::new(2 * count - 1, 1));
            let mut failed = installed_guards();
            failed.reserve(&rt).unwrap();
            assert!(failed.checkpoint_pending_drop(&rt, count).is_err());
            assert_eq!(failed.slot_state(count - 1), Some(SegmentSlotState::Held));
        }
    }

    #[cfg(feature = "driver-manager-settle")]
    #[test]
    fn checkpoint_only_acknowledges_complete_prefixes() {
        let rt = Runtime::new(ScriptedReclaim::new(0, 0));
        let mut invalid = installed_guards();
        invalid.reserve(&rt).unwrap();
        assert!(invalid.checkpoint(&rt, 6).is_err());
        assert_eq!(rt.into_transport().calls.get(), 0);
        assert_eq!(released_prefix(UNREGISTERED - 1), None);
        assert_eq!(released_prefix(UNREGISTERED + 6), None);
        for count in 0..=5 {
            let rt = Runtime::new(ScriptedReclaim::new(0, 0));
            let mut original = installed_guards();
            original.reserve(&rt).unwrap();
            let payload = original.checkpoint(&rt, count).unwrap();
            assert_eq!(released_prefix(payload), Some(count));
            assert_eq!(original.remaining() as usize, 5 - count);
            let mut successor = installed_guards();
            assert!(!successor.adopt_release(6));
            assert!(successor.adopt_release(count));
            assert_eq!(successor.destroyed, core::array::from_fn(|i| i < count));
            assert_eq!(successor.remaining(), 5);
            let rt = Runtime::new(ScriptedReclaim {
                already_destroyed: count,
                next: Cell::new(1),
                ..ScriptedReclaim::new(0, 0)
            });
            successor.reclaim(&rt).unwrap();
            assert_eq!(successor.remaining(), 0);
            assert_eq!(rt.into_transport().calls.get() as usize, 10 - count);
            for step in 0..=2 * count {
                let rt = Runtime::new(ScriptedReclaim::new(step, 1));
                let mut failed = installed_guards();
                failed.reserve(&rt).unwrap();
                assert!(failed.checkpoint(&rt, count).is_err());
                assert_eq!(failed.failed_step(), Some(step as u8));
                failed.reclaim(&rt).unwrap();
                assert_eq!(failed.remaining(), 0);
            }
        }
    }

    #[cfg(feature = "driver-manager-settle")]
    #[test]
    fn checkpoint_does_not_replay_unregister_or_first_destroy_in_successor() {
        let mut original = installed_guards();
        let rt = Runtime::new(ScriptedReclaim::new(0, 0));
        assert!(original.checkpoint(&rt, 1).is_err());
        original.reserve(&rt).unwrap();
        assert!(!original.adopt_release(1));
        original.checkpoint(&rt, 1).unwrap();
        assert_eq!(original.remaining(), 4);
        assert!(original.checkpoint(&rt, 1).is_err());
        assert_eq!(rt.into_transport().calls.get(), 3);
        assert!(!GuardSettlement::default().adopt_release(1));
        let mut successor = installed_guards();
        assert!(successor.adopt_release(1));
        assert!(!successor.adopt_release(1));
        let rt = Runtime::new(ScriptedReclaim {
            next: Cell::new(2),
            ..ScriptedReclaim::new(2, 1)
        });
        let mut ledger = SettlementLedger::new();
        for _ in 0..2 {
            assert!(settle_guards(
                &mut successor,
                &mut ledger,
                &rt,
                1,
                1,
                IsolationOwner::Manager
            ));
        }
        assert_eq!(rt.into_transport().calls.get(), 10);
        assert_eq!(ledger.outstanding_epoch(), None);
    }

    #[test]
    fn partial_delivery_never_reports_missing_guards_as_released() {
        let mut guards = GuardSettlement::default();
        assert!(guards.install(3, installed_guards().cap(3).unwrap()));
        let mut ledger = SettlementLedger::new();
        ledger.isolate(0, 1, IsolationOwner::Manager, &guards);
        let record = ledger.record().unwrap();
        let mut expected = [SegmentSlotState::Unreceived; 5];
        expected[3] = SegmentSlotState::Held;
        assert_eq!(record.slots, expected);
        assert_eq!(record.dropped, 0);
        assert_eq!(record.remaining, 1);
        assert!(record.outstanding());
        assert_eq!(guards.slot_state(5), None);
    }

    #[test]
    fn settlement_rejects_reordered_guards_before_and_after_release() {
        let rt = Runtime::new(ScriptedReclaim::new(2, 0));
        let mut guards = installed_guards();
        guards.reserve(&rt).unwrap();
        let mut other = GuardSettlement::default();
        for index in 0..5 {
            assert!(other.install(index, guards.cap(4 - index).unwrap()));
        }
        let other_rt = Runtime::new(ScriptedReclaim {
            reversed: true,
            ..ScriptedReclaim::new(2, 0)
        });
        other.reserve(&other_rt).unwrap();
        let mut ledger = SettlementLedger::new();
        let owner = IsolationOwner::Manager;
        ledger.begin(3, 7, owner, &guards);
        let pending = ledger;
        ledger.isolate(3, 7, IsolationOwner::DetachedWorker(9), &other);
        assert!(!settle_guards(
            &mut other,
            &mut ledger,
            &other_rt,
            3,
            7,
            owner
        ));
        assert_eq!(ledger, pending);
        assert_eq!(other.remaining(), 5);
        assert!(settle_guards(&mut guards, &mut ledger, &rt, 3, 7, owner));
        other.reclaim(&other_rt).unwrap();
        assert!(!settle_guards(
            &mut other,
            &mut ledger,
            &other_rt,
            3,
            7,
            owner
        ));
        assert!(settle_guards(&mut guards, &mut ledger, &rt, 3, 7, owner));
        assert_eq!(other_rt.into_transport().calls.get(), 11);
    }

    #[test]
    fn settlement_rejects_wrong_epoch_slot_and_empty_replacement_without_reclaim() {
        let rt = Runtime::new(ScriptedReclaim::new(2, 0));
        let mut guards = installed_guards();
        guards.reserve(&rt).unwrap();
        let mut ledger = SettlementLedger::new();
        let owner = IsolationOwner::Manager;
        ledger.begin(3, 7, owner, &guards);
        let pending = ledger;
        for (slot, epoch) in [(4, 7), (3, 8)] {
            assert!(!settle_guards(
                &mut guards,
                &mut ledger,
                &rt,
                slot,
                epoch,
                owner
            ));
            ledger.isolate(slot, epoch, IsolationOwner::DetachedWorker(9), &guards);
            assert_eq!(ledger, pending);
            assert_eq!(guards.remaining(), 5);
        }
        assert!(settle_guards(&mut guards, &mut ledger, &rt, 3, 7, owner));
        let settled = ledger;
        assert!(!settle_guards(&mut guards, &mut ledger, &rt, 3, 8, owner));
        let mut empty = GuardSettlement::default();
        assert!(!settle_guards(&mut empty, &mut ledger, &rt, 3, 7, owner));
        ledger.isolate(3, 7, owner, &empty);
        assert_eq!(ledger, settled);
        assert_eq!(rt.into_transport().calls.get(), 11);
    }

    #[test]
    fn manager_reclaim_transient_failure_resumes_within_bound_and_duplicate_call_is_noop() {
        for fail_step in 0..11 {
            let rt = Runtime::new(ScriptedReclaim::new(fail_step, 1));
            let mut guards = installed_guards();
            guards.reserve(&rt).unwrap();
            let mut ledger = SettlementLedger::new();
            assert!(
                settle_guards(&mut guards, &mut ledger, &rt, 0, 1, IsolationOwner::Manager),
                "transient failure at step {fail_step} must be resumed within bound"
            );
            assert_eq!(guards.remaining(), 0);
            assert_eq!(guards.failed_step(), None);
            assert!(guards.unregistered());
            let record = ledger.record().unwrap();
            assert_eq!(record.disposition, SettlementDisposition::Settled);
            assert_eq!(record.remaining, 0);
            assert_eq!(record.destroyed, 5);
            assert_eq!(record.dropped, 5);
            assert_eq!(record.slots, [SegmentSlotState::Released; 5]);
            assert_eq!(record.attempts, 2, "one failed attempt then completion");
            assert_eq!(record.last_failed_step, None);
            assert!(!record.outstanding());
            assert_eq!(ledger.outstanding_epoch(), None);
            // 已结算后重复调用：结果仍为 true，且传输层对完成后的额外调用会 panic。
            assert!(settle_guards(
                &mut guards,
                &mut ledger,
                &rt,
                0,
                1,
                IsolationOwner::Manager
            ));
            // 一次失败 + 11 个成功步骤；已成功的步骤不重放。
            assert_eq!(rt.into_transport().calls.get(), 12);
        }
    }

    #[test]
    fn manager_reclaim_persistent_failure_isolates_with_ownership_and_follow_up_settles() {
        for fail_step in 0..11usize {
            // 失败次数超过自动续做上限：终态必须隔离且不记作已释放。
            let attempts_allowed = u32::from(SETTLEMENT_RETRY_LIMIT);
            let rt = Runtime::new(ScriptedReclaim::new(fail_step, attempts_allowed));
            let mut guards = installed_guards();
            guards.reserve(&rt).unwrap();
            let mut ledger = SettlementLedger::new();
            assert!(!settle_guards(
                &mut guards,
                &mut ledger,
                &rt,
                0,
                1,
                IsolationOwner::Manager
            ));
            let record = ledger.record().unwrap();
            assert_eq!(record.disposition, SettlementDisposition::Isolated);
            assert_eq!(record.epoch, 1);
            assert_eq!(record.owner, IsolationOwner::Manager);
            assert_eq!(record.attempts, SETTLEMENT_RETRY_LIMIT);
            assert_eq!(record.last_failed_step, Some(fail_step as u8));
            assert!(record.outstanding());
            assert_eq!(ledger.outstanding_epoch(), Some(1));
            let (unregistered, destroyed, dropped, remaining, pending_slot) = if fail_step == 0 {
                (false, 0, 0, 5, 0)
            } else if fail_step % 2 == 1 {
                let i = (fail_step - 1) / 2;
                (true, i as u8, i as u8, 5 - i as u8, i)
            } else {
                let i = (fail_step - 2) / 2;
                (true, i as u8 + 1, i as u8, 5 - i as u8, i)
            };
            assert_eq!(record.unregistered, unregistered, "step {fail_step}");
            assert_eq!(record.destroyed, destroyed, "step {fail_step}");
            assert_eq!(record.dropped, dropped, "step {fail_step}");
            assert_eq!(record.remaining, remaining, "step {fail_step}");
            assert_eq!(guards.remaining(), remaining);
            assert_eq!(guards.unregistered(), unregistered);
            for (index, slot) in record.slots.iter().enumerate() {
                let expected = if fail_step == 0 || index > pending_slot {
                    SegmentSlotState::Held
                } else if index < pending_slot {
                    SegmentSlotState::Released
                } else if fail_step % 2 == 1 {
                    SegmentSlotState::Held
                } else {
                    SegmentSlotState::DestroyedPendingDrop
                };
                assert_eq!(*slot, expected);
                assert_eq!(guards.slot_state(index), Some(expected), "step {fail_step}");
            }
            // 有界：重复调用不再尝试、不发起系统调用、仍不记作已释放。
            let calls = rt.into_transport().calls.get();
            assert_eq!(calls, fail_step as u32 + attempts_allowed);
        }
        // 后续处置：外部显式续做释放全部槽位后重复入口只登记终态。
        let fail_step = 2; // 段 0 销毁成功、drop 失败
        let rt = Runtime::new(ScriptedReclaim::new(fail_step, 3));
        let mut guards = installed_guards();
        guards.reserve(&rt).unwrap();
        let mut ledger = SettlementLedger::new();
        assert!(!settle_guards(
            &mut guards,
            &mut ledger,
            &rt,
            0,
            1,
            IsolationOwner::ManagerWithWorker(77)
        ));
        assert_eq!(
            ledger.record().unwrap().owner,
            IsolationOwner::ManagerWithWorker(77)
        );
        // 重复入口保持隔离（不自动越界重试）。
        assert!(!settle_guards(
            &mut guards,
            &mut ledger,
            &rt,
            0,
            1,
            IsolationOwner::Manager
        ));
        // 外部显式续做（失败预算已用尽，后续调用成功）后登记已结算。
        guards.reclaim(&rt).unwrap();
        assert_eq!(guards.remaining(), 0);
        assert!(settle_guards(
            &mut guards,
            &mut ledger,
            &rt,
            0,
            1,
            IsolationOwner::Manager
        ));
        assert_eq!(
            ledger.record().unwrap().disposition,
            SettlementDisposition::Settled
        );
        assert_eq!(ledger.outstanding_epoch(), None);
    }

    #[test]
    fn worker_activation_requires_pinned_live_manager_and_rejects_reused_slot() {
        let manager = (2u64 << 32) | 8;
        let manager_id = prima_runtime::TaskId::from_raw(8);
        let activate = activate_payload(5, 1, REBOUND_EPOCH);
        assert_eq!(
            worker_activation_decision(manager, Some(manager_id), 2, activate, true),
            WorkerDecision::Activate {
                old_head: 5,
                old_queue_generation: 1,
                epoch: REBOUND_EPOCH
            }
        );
        // 管理器任务槽被复用（同数值 id、新 generation）：不得激活。
        assert_eq!(
            worker_activation_decision(manager, Some(manager_id), 3, activate, true),
            WorkerDecision::Ignore
        );
        assert_eq!(
            worker_activation_decision(manager, None, 2, activate, true),
            WorkerDecision::Ignore
        );
        // 旧会话迟到消息：载荷相同但固定管理器已死亡，不得激活。
        assert_eq!(
            worker_activation_decision(manager, Some(manager_id), 2, activate, false),
            WorkerDecision::ManagerLost
        );
        // 错误代次的激活许可不得激活。
        assert_eq!(
            worker_activation_decision(
                manager,
                Some(manager_id),
                2,
                activate_payload(5, 1, REBOUND_EPOCH + 1),
                true
            ),
            WorkerDecision::RefuseEpoch(REBOUND_EPOCH + 1)
        );
        // 非本协议载荷与 Abort。
        assert_eq!(
            worker_activation_decision(manager, Some(manager_id), 2, 0x1234, true),
            WorkerDecision::Ignore
        );
        assert_eq!(
            worker_activation_decision(manager, Some(manager_id), 2, DRIVER_DEATH_ABORT_TAG, false),
            WorkerDecision::Abort
        );
    }

    #[test]
    fn manager_loss_before_activation_records_detached_worker_ownership() {
        let rt = Runtime::new(ScriptedReclaim::new(0, 0));
        let mut guards = installed_guards();
        guards.reserve(&rt).unwrap();
        let worker_cookie = (3u64 << 32) | 8;
        let mut ledger = SettlementLedger::new();
        let record = isolate_settlement(
            &mut ledger,
            &guards,
            0,
            1,
            IsolationOwner::DetachedWorker(worker_cookie),
        );
        assert_eq!(record.disposition, SettlementDisposition::Isolated);
        assert_eq!(record.epoch, 1);
        assert_eq!(record.owner, IsolationOwner::DetachedWorker(worker_cookie));
        assert_eq!(record.remaining, 5);
        assert_eq!(record.destroyed, 0);
        assert_eq!(record.dropped, 0);
        assert!(!record.unregistered);
        assert!(record.outstanding());
        assert_eq!(ledger.outstanding_epoch(), Some(1));
        for index in 0..5 {
            assert_eq!(guards.slot_state(index), Some(SegmentSlotState::Held));
        }
        // 管理权不在存活任务手中时，自动结算路径不得把隔离记作已释放或重试。
        assert!(!settle_guards(
            &mut guards,
            &mut ledger,
            &rt,
            0,
            1,
            IsolationOwner::Manager
        ));
        assert_eq!(
            ledger.record().unwrap().owner,
            IsolationOwner::DetachedWorker(worker_cookie)
        );
        assert_eq!(
            ledger.record().unwrap().disposition,
            SettlementDisposition::Isolated
        );
        assert_eq!(rt.into_transport().calls.get(), 0);
    }

    #[test]
    fn r3_delayed_remote_core_confirmation_blocks_rebind_and_late_events_are_old_only() {
        use crate::supervision::{DriverRefusal, DriverSupervisor};
        let old = (1u64 << 32) | 8;
        let new = (3u64 << 32) | 8;
        let peer = (2u64 << 32) | 9;
        let manager = (1u64 << 32) | 4;
        let mut supervisor = DriverSupervisor::new();
        assert!(supervisor.bind_instance(0, 1, old, 0).is_ok());
        assert!(supervisor.bind_instance(1, 1, peer, 0).is_ok());
        assert!(supervisor.route_request(0, 1, old).is_ok());
        assert!(supervisor.complete_request(0, 1, old).is_ok());
        assert!(supervisor.route_request(1, 1, peer).is_ok());
        assert!(supervisor.complete_request(1, 1, peer).is_ok());
        assert_eq!(supervisor.progress(1), 1);
        // Concurrent revocation of the running instance with two remote targets.
        assert!(supervisor.begin_revocation_targets(0, 1, old, 2).is_ok());
        assert!(!supervisor.accepts_request(0, 1, old));
        assert!(!supervisor.accepts_resource(0, 1, old, 1));
        assert_eq!(
            supervisor.route_request(0, 1, old),
            Err(DriverRefusal::RevocationPending)
        );
        assert_eq!(
            supervisor.complete_request(0, 1, old),
            Err(DriverRefusal::RevocationPending)
        );
        // Death arrives while the revocation is in flight: old stays blocked and
        // the revocation marker is preserved across death.
        assert_eq!(
            supervisor.on_instance_death(0, 1, old, 10),
            Some(DriverEvent::Quiesce { slot: 0, epoch: 1 })
        );
        assert_eq!(supervisor.pending_settlement(0), Some(1));
        let targets = supervisor.revocation_targets(0).expect("targets kept");
        assert_eq!(targets.target_mask(), 0b11);
        assert_eq!(targets.pending_mask(), 0b11);
        assert!(!targets.reuse_allowed());
        // Both stop and DMA confirmations are accepted, but binding stays
        // refused until every target CPU acknowledges revocation.
        let released = DmaInvalidationEvidence::released(false);
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(supervisor.phase(0), Some(DriverPhase::AwaitingBind));
        assert!(supervisor.revocation_pending(0));
        assert_eq!(
            supervisor.confirm_revocation(0, 1, old),
            Err(DriverRefusal::RevocationPending)
        );
        assert_eq!(
            supervisor.bind_instance(0, 2, new, 20),
            Err(DriverRefusal::RevocationPending)
        );
        assert!(!supervisor.accepts_request(0, 2, new));
        // Old late completion never reaches the new epoch.
        assert_eq!(
            supervisor.complete_request(0, 1, old),
            Err(DriverRefusal::Dead)
        );
        // One remote CPU acknowledges; duplicate ack is idempotent and a
        // non-target CPU is rejected without touching the set.
        assert_eq!(supervisor.confirm_revocation_cpu(0, 1, old, 0), Ok(true));
        assert_eq!(supervisor.confirm_revocation_cpu(0, 1, old, 0), Ok(false));
        assert_eq!(
            supervisor.confirm_revocation_cpu(0, 1, old, 2),
            Err(DriverRefusal::InvalidCpuTarget)
        );
        let targets = supervisor.revocation_targets(0).expect("targets kept");
        assert_eq!(targets.confirmed_mask(), 0b01);
        assert_eq!(targets.pending_mask(), 0b10);
        assert_eq!(targets.acks(0), 1);
        assert_eq!(targets.acks(1), 0);
        assert!(!targets.reuse_allowed());
        assert_eq!(
            supervisor.confirm_revocation(0, 1, old),
            Err(DriverRefusal::RevocationPending)
        );
        assert_eq!(
            supervisor.bind_instance(0, 2, new, 21),
            Err(DriverRefusal::RevocationPending)
        );
        // Unrelated domain keeps progressing throughout the revocation window.
        assert!(supervisor.route_request(1, 1, peer).is_ok());
        assert!(supervisor.complete_request(1, 1, peer).is_ok());
        assert_eq!(supervisor.progress(1), 2);
        // Delayed far-core confirmation arrives: only now is reuse allowed.
        assert_eq!(supervisor.confirm_revocation_cpu(0, 1, old, 1), Ok(true));
        assert!(supervisor.revocation_targets(0).unwrap().all_confirmed());
        assert_eq!(supervisor.confirm_revocation(0, 1, old), Ok(()));
        assert_eq!(
            supervisor.confirm_revocation(0, 1, old),
            Err(DriverRefusal::StaleEpoch)
        );
        assert!(supervisor.bind_instance(0, 2, new, 30).is_ok());
        // Old completion after the new bind is rejected on epoch before any
        // late old revocation appears.
        assert_eq!(
            supervisor.complete_request(0, 1, old),
            Err(DriverRefusal::StaleEpoch)
        );
        // Late remote ack and late revocation for the retired old identity only
        // concern the old epoch; new instance keeps serving and old references fail.
        assert_eq!(
            supervisor.confirm_revocation_cpu(0, 1, old, 1),
            Err(DriverRefusal::StaleEpoch)
        );
        assert!(supervisor.begin_revocation(0, 1, old).is_ok());
        assert!(supervisor.accepts_request(0, 2, new));
        assert!(supervisor.accepts_resource(0, 2, new, 2));
        assert!(!supervisor.accepts_resource(0, 2, new, 1));
        assert!(!supervisor.accepts_request(0, 2, old));
        assert!(supervisor.route_request(0, 2, new).is_ok());
        assert!(supervisor.complete_request(0, 2, new).is_ok());
        assert_eq!(supervisor.progress(0), 2);
        assert_eq!(
            supervisor.route_request(0, 1, old),
            Err(DriverRefusal::StaleEpoch)
        );
        assert_eq!(
            supervisor.complete_request(0, 1, old),
            Err(DriverRefusal::RevocationPending)
        );
        // Protocol-level completion gate also rejects the real old identity.
        let identity = new_instance_identity(REBOUND_EPOCH, new, old, manager, 3, 9).unwrap();
        let mut completion = CompletionGate::new(identity, 2);
        assert_eq!(
            classify_late_completion(&mut completion, old, OLD_QUEUE_GENERATION, 5),
            CompletionVerdict::RejectStaleGeneration
        );
        // Late old revocation confirmation clears only the old marker; new
        // instance still serves.
        assert_eq!(supervisor.confirm_revocation(0, 1, old), Ok(()));
        assert!(supervisor.accepts_request(0, 2, new));
        assert!(supervisor.route_request(1, 1, peer).is_ok());
        assert!(supervisor.complete_request(1, 1, peer).is_ok());
        assert_eq!(supervisor.progress(1), 3);
    }

    #[test]
    fn r3_silent_device_with_delayed_dma_isolates_then_settles_once_on_late_confirm() {
        let old = (1u64 << 32) | 8;
        let new = (3u64 << 32) | 8;
        let mut supervisor = quiesced_supervisor(old);
        assert_eq!(supervisor.settle_deadline_ms(0), Some(1_001));
        let silent = DmaInvalidationEvidence::flush_incomplete(
            FlushOutcome::Pending,
            FlushOutcome::Pending,
            true,
        );
        // Device never acknowledges stop and DMA invalidations are still pending.
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0xff, silent),
            Err(TakeoverRefusal::DmaUnconfirmed)
        );
        assert_eq!(supervisor.phase(0), Some(DriverPhase::Quiescing));
        assert!(!supervisor.resources_reusable(0));
        assert_eq!(supervisor.poll(0, 1_000), None);
        assert_eq!(
            supervisor.poll(0, 1_001),
            Some(DriverEvent::Isolated { slot: 0, epoch: 1 })
        );
        assert_eq!(supervisor.poll(0, 5_000), None);
        assert_eq!(supervisor.phase(0), Some(DriverPhase::Isolated));
        assert_eq!(supervisor.pending_settlement(0), Some(1));
        assert!(!supervisor.resources_reusable(0));
        assert_eq!(
            supervisor.bind_instance(0, 2, new, 1_002),
            Err(crate::supervision::DriverRefusal::BindNotReady)
        );
        assert_eq!(
            supervisor.complete_request(0, 1, old),
            Err(crate::supervision::DriverRefusal::Isolated)
        );
        // Stop readback non-zero with only one invalidation completed: still no
        // permit, and the isolation record stays.
        let context_only = DmaInvalidationEvidence::flush_incomplete(
            FlushOutcome::Completed,
            FlushOutcome::Pending,
            true,
        );
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0xff, context_only),
            Err(TakeoverRefusal::DmaUnconfirmed)
        );
        assert_eq!(supervisor.phase(0), Some(DriverPhase::Isolated));
        assert!(!supervisor.resources_reusable(0));
        // Stop confirmed, but only one of the two invalidations completed.
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0, context_only),
            Err(TakeoverRefusal::DmaUnconfirmed)
        );
        assert_eq!(supervisor.phase(0), Some(DriverPhase::Isolated));
        assert_eq!(supervisor.pending_settlement(0), Some(1));
        assert!(!supervisor.resources_reusable(0));
        let audit_after_stop_confirm = supervisor.audit_len();
        assert_eq!(
            confirm_takeover(&mut supervisor, 0, 1, 0, context_only),
            Err(TakeoverRefusal::DmaUnconfirmed)
        );
        assert_eq!(supervisor.audit_len(), audit_after_stop_confirm);
        // Both invalidations confirmed and stop readback zero: late settlement
        // succeeds exactly once.
        let released = DmaInvalidationEvidence::released(true);
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(supervisor.phase(0), Some(DriverPhase::AwaitingBind));
        assert_eq!(supervisor.pending_settlement(0), None);
        assert!(supervisor.resources_reusable(0));
        let settled_audit = supervisor.audit_len();
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        assert_eq!(supervisor.audit_len(), settled_audit);
        assert!(supervisor.bind_instance(0, 2, new, 2_000).is_ok());
        assert_eq!(
            supervisor.complete_request(0, 1, old),
            Err(crate::supervision::DriverRefusal::StaleEpoch)
        );
        assert!(supervisor.accepts_resource(0, 2, new, 2));
        assert!(!supervisor.accepts_resource(0, 2, new, 1));

        // Confirmations may arrive in either order, but each is latched only
        // for its own epoch: DMA first still blocks without stop, and the later
        // stop confirmation completes the pair exactly once.
        let mut out_of_order = quiesced_supervisor(old);
        assert_eq!(
            confirm_takeover(&mut out_of_order, 0, 1, 0xff, released),
            Err(TakeoverRefusal::StopUnconfirmed)
        );
        assert_eq!(out_of_order.phase(0), Some(DriverPhase::Quiescing));
        assert!(!out_of_order.resources_reusable(0));
        assert_eq!(
            out_of_order.bind_instance(0, 2, new, 1_004),
            Err(crate::supervision::DriverRefusal::BindNotReady)
        );
        assert_eq!(confirm_takeover(&mut out_of_order, 0, 1, 0, silent), Ok(2));
        assert_eq!(out_of_order.phase(0), Some(DriverPhase::AwaitingBind));
        assert!(out_of_order.resources_reusable(0));
        assert!(out_of_order.bind_instance(0, 2, new, 1_005).is_ok());
    }

    #[test]
    fn dynamic_app_survives_driver_death_and_continues_with_replacement_service() {
        let app_cookie = (11u64 << 32) | 0x33;
        let old_cookie = (8u64 << 32) | 1;
        let worker_cookie = (9u64 << 32) | 1;
        let manager_cookie = (5u64 << 32) | 0x20;
        let other_domain_cookie = (12u64 << 32) | 0x44;

        // 1) 原服务 epoch 1：动态应用初始化 TLS、写已提交状态 W0、提交在途读 R1。
        let old_identity = ServiceIdentityRecord {
            epoch: 1,
            instance_cookie: old_cookie,
            mapping_seq: 1,
            lease_seq: 1,
            audit_seq: 2,
            other_domain_completions: 1,
        };
        let mut old_service =
            RecoveryService::new(old_identity, PersistentRecoveryState::initial());
        let mut app = DynamicApp::start(app_cookie);
        assert_eq!(app.tls_value, DYN_TLS_INITIAL);
        assert_eq!(app.init_count, 1);
        assert_eq!(app.lib_call(0x40), 69);
        let committed_id = app.request_id(1);
        assert_eq!(
            old_service.admit(committed_id, RequestOp::Write, 2, 0xC0FFEE),
            RecoveredAdmit::New
        );
        assert!(old_service.apply_write_effect(committed_id, 2, 0xC0FFEE));
        assert!(old_service.persist_result(committed_id, 0));
        app.committed_block = 2;
        app.committed_value = 0xC0FFEE;

        let pending_id = app.request_id(2);
        assert_eq!(
            old_service.admit(pending_id, RequestOp::Read, 1, 0),
            RecoveredAdmit::New
        );
        app.pending_request = Some(pending_id);
        let before = app;
        assert_eq!(old_service.state.side_effects, 1);

        // 2) 驱动实例死亡与 R3 接管；另一域在整个故障窗口持续完成请求。
        let mut supervisor = crate::supervision::DriverSupervisor::new();
        assert!(supervisor.bind_instance(0, 1, old_cookie, 0).is_ok());
        assert!(supervisor.on_instance_ready(0, 1, old_cookie, 0));
        assert!(
            supervisor
                .bind_instance(1, 1, other_domain_cookie, 0)
                .is_ok()
        );
        assert!(supervisor.on_instance_ready(1, 1, other_domain_cookie, 0));
        assert_eq!(supervisor.route_request(1, 1, other_domain_cookie), Ok(()));
        assert_eq!(
            supervisor.complete_request(1, 1, other_domain_cookie),
            Ok(())
        );
        let other_before = supervisor.progress(1);
        assert_eq!(
            begin_takeover(&mut supervisor, 0, 1, old_cookie, 10),
            Ok(DriverEvent::Quiesce { slot: 0, epoch: 1 })
        );
        assert_eq!(supervisor.route_request(1, 1, other_domain_cookie), Ok(()));
        assert_eq!(
            supervisor.complete_request(1, 1, other_domain_cookie),
            Ok(())
        );
        assert_eq!(supervisor.route_request(1, 1, other_domain_cookie), Ok(()));
        assert_eq!(
            supervisor.complete_request(1, 1, other_domain_cookie),
            Ok(())
        );
        let other_during = supervisor.progress(1);
        assert_eq!(other_during, other_before + 2);
        let released = DmaInvalidationEvidence::released(true);
        assert_eq!(confirm_takeover(&mut supervisor, 0, 1, 0, released), Ok(2));
        let mut gate = ReuseGate::new(1, old_cookie);
        assert!(gate.confirm_from_evidence(0, released).is_ok());
        assert!(
            bind_authorized_instance(&mut gate, 2, worker_cookie, old_cookie, manager_cookie)
                .is_ok()
        );
        assert!(supervisor.bind_instance(0, 2, worker_cookie, 20).is_ok());
        assert!(supervisor.on_instance_ready(0, 2, worker_cookie, 21));
        // `on_instance_ready`/`done=1` 只表示探针结束，不代表服务可用。
        let mut ready_gate = ServiceReadyGate::new();
        assert_eq!(ready_gate.state(), ServiceReadiness::ProbeEnd);

        // 3) 替代服务 epoch 2 在持久状态上重启；原应用核对自身身份与原请求。
        let replacement_identity = ServiceIdentityRecord {
            epoch: 2,
            instance_cookie: worker_cookie,
            mapping_seq: 2,
            lease_seq: 2,
            audit_seq: supervisor.audit_len() as u64,
            other_domain_completions: supervisor.progress(1),
        };
        let mut replacement = old_service.restart(replacement_identity);
        assert_ne!(replacement.identity.epoch, old_service.identity.epoch);
        assert_ne!(
            replacement.identity.instance_cookie,
            old_service.identity.instance_cookie
        );
        assert_eq!(old_service.identity.epoch, 1);
        assert_eq!(app.cookie, before.cookie);
        assert_eq!(app.tls_value, before.tls_value);
        assert_eq!(app.tls_value, 69);
        assert_eq!(app.init_count, before.init_count);
        assert_eq!(app.init_count, 1);
        assert_eq!(app.pending_request, Some(pending_id));
        assert_eq!(app.committed_block, before.committed_block);
        assert_eq!(app.committed_value, before.committed_value);
        // 原应用按原身份查询原未决请求：未收割的读没有副作用，可同 id 重试一次。
        assert_eq!(replacement.query(pending_id), RequestOutcome::InProgress);
        assert_eq!(
            replacement.resubmit(pending_id),
            RequestOutcome::Complete {
                status: 0,
                value: 0x1111_1111_1111_1111
            }
        );
        let pending_record = replacement.state.request(pending_id).unwrap();
        assert_eq!(pending_record.executions, 1);
        assert_eq!(pending_record.served_epoch, 2);
        app.pending_request = None;
        // 已提交状态按原请求身份只读回既有结果，不重执行。
        assert_eq!(
            replacement.query(committed_id),
            RequestOutcome::Complete {
                status: 0,
                value: 0xC0FFEE
            }
        );
        assert_eq!(
            replacement.state.request(committed_id).unwrap().executions,
            1
        );
        assert_eq!(replacement.state.side_effects, 1);

        // 4) 原应用提交内容不同的新请求 R2（写块 5），由替代服务 epoch 2 处理。
        let new_id = app.request_id(3);
        assert_ne!(new_id, pending_id);
        assert_eq!(
            replacement.admit(new_id, RequestOp::Write, 5, 0xBEEF_0001),
            RecoveredAdmit::New
        );
        assert!(replacement.apply_write_effect(new_id, 5, 0xBEEF_0001));
        assert!(replacement.persist_result(new_id, 0));
        let new_record = replacement.state.request(new_id).unwrap();
        assert_eq!(new_record.executions, 1);
        assert_eq!(new_record.served_epoch, 2);
        assert_eq!(replacement.state.blocks[5], 0xBEEF_0001);
        assert_eq!(replacement.state.side_effects, 2);
        assert_eq!(supervisor.route_request(0, 2, worker_cookie), Ok(()));
        assert_eq!(supervisor.complete_request(0, 2, worker_cookie), Ok(()));
        assert_eq!(replacement.identity.mapping_seq, 2);
        assert_eq!(replacement.identity.lease_seq, 2);
        assert!(replacement.identity.audit_seq > old_identity.audit_seq);
        assert_eq!(replacement.identity.other_domain_completions, other_during);
        assert!(other_during > other_before);

        // 5) Ready 语义：on_instance_ready 只到探针结束；外部客户端请求完成后才可声明服务可用。
        let worker_self_read = ClientRequestId {
            client_cookie: worker_cookie,
            client_seq: 1,
        };
        assert!(!ready_gate.on_completed_request(worker_self_read, 2, 2, 0, &replacement.identity));
        assert!(!ready_gate.on_completed_request(pending_id, 1, 2, 0, &replacement.identity));
        assert_eq!(ready_gate.state(), ServiceReadiness::ProbeEnd);
        assert!(ready_gate.on_completed_request(
            new_id,
            2,
            2,
            replacement.state.side_effects,
            &replacement.identity
        ));
        assert_eq!(ready_gate.state(), ServiceReadiness::ServiceReady);
        let evidence = ready_gate.evidence().unwrap();
        assert_eq!(evidence.request, new_id);
        assert_eq!(evidence.served_epoch, 2);
        assert_eq!(evidence.side_effects, 2);
        assert_eq!(evidence.mapping_seq, 2);
        assert_eq!(evidence.lease_seq, 2);
        assert_eq!(evidence.audit_seq, replacement.identity.audit_seq);
    }

    #[test]
    fn lost_reply_query_returns_existing_result_once_without_second_side_effect() {
        let app_cookie = (11u64 << 32) | 0x33;
        let identity = ServiceIdentityRecord {
            epoch: 2,
            instance_cookie: (9u64 << 32) | 1,
            mapping_seq: 2,
            lease_seq: 2,
            audit_seq: 9,
            other_domain_completions: 3,
        };
        let mut service = RecoveryService::new(identity, PersistentRecoveryState::initial());
        let id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: 10,
        };
        assert_eq!(
            service.admit(id, RequestOp::Write, 4, 0xAA55),
            RecoveredAdmit::New
        );
        assert!(service.apply_write_effect(id, 4, 0xAA55));
        assert!(service.persist_result(id, 0));
        // 回复丢失：客户端以原身份重试/查询，只得到既有结果且不二次执行。
        assert_eq!(
            service.admit(id, RequestOp::Write, 4, 0xAA55),
            RecoveredAdmit::Existing(RequestState::Complete { status: 0 })
        );
        assert_eq!(
            service.resubmit(id),
            RequestOutcome::Complete {
                status: 0,
                value: 0xAA55
            }
        );
        assert_eq!(
            service.query(id),
            RequestOutcome::Complete {
                status: 0,
                value: 0xAA55
            }
        );
        assert_eq!(
            service.resubmit(id),
            RequestOutcome::Complete {
                status: 0,
                value: 0xAA55
            }
        );
        assert_eq!(service.state.request(id).unwrap().executions, 1);
        assert_eq!(service.state.side_effects, 1);
        assert_eq!(service.state.blocks[4], 0xAA55);
        // 同身份不同内容不得变成第二次写。
        assert_eq!(
            service.admit(id, RequestOp::Write, 4, 0xBB66),
            RecoveredAdmit::Conflict
        );
        assert!(!service.apply_write_effect(id, 4, 0xBB66));
        assert_eq!(service.state.side_effects, 1);
        // 服务换代后仍只返回既有结果，不重放。
        let mut restarted = service.restart(ServiceIdentityRecord {
            epoch: 3,
            instance_cookie: (10u64 << 32) | 2,
            mapping_seq: 3,
            lease_seq: 3,
            audit_seq: 12,
            other_domain_completions: 4,
        });
        assert_eq!(
            restarted.resubmit(id),
            RequestOutcome::Complete {
                status: 0,
                value: 0xAA55
            }
        );
        assert_eq!(restarted.state.side_effects, 1);
        assert_eq!(restarted.state.request(id).unwrap().executions, 1);
    }

    #[test]
    fn effect_before_result_persisted_is_adjudicated_from_facts_or_unknown_never_replayed() {
        let app_cookie = (11u64 << 32) | 0x33;
        let identity = ServiceIdentityRecord {
            epoch: 2,
            instance_cookie: (9u64 << 32) | 1,
            mapping_seq: 2,
            lease_seq: 2,
            audit_seq: 9,
            other_domain_completions: 3,
        };
        let next_identity = ServiceIdentityRecord {
            epoch: 3,
            instance_cookie: (10u64 << 32) | 2,
            mapping_seq: 3,
            lease_seq: 3,
            audit_seq: 12,
            other_domain_completions: 4,
        };
        // A：写已生效但结果落盘前中断；目标块回读证明生效 → 按事实裁定完成。
        let mut service_a = RecoveryService::new(identity, PersistentRecoveryState::initial());
        let a_id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: 11,
        };
        assert_eq!(
            service_a.admit(a_id, RequestOp::Write, 6, 0xCC11),
            RecoveredAdmit::New
        );
        assert!(service_a.apply_write_effect(a_id, 6, 0xCC11));
        let mut restarted_a = service_a.restart(next_identity);
        assert_eq!(
            restarted_a.query(a_id),
            RequestOutcome::Unknown { status: None }
        );
        assert_eq!(
            restarted_a.resubmit(a_id),
            RequestOutcome::Unknown { status: None }
        );
        assert_eq!(restarted_a.state.side_effects, 1);
        assert_eq!(restarted_a.state.request(a_id).unwrap().executions, 1);
        let readback = Some(restarted_a.state.blocks[6]);
        assert_eq!(
            restarted_a.adjudicate_effect_pending(a_id, readback, 5),
            RequestOutcome::Complete {
                status: 0,
                value: 0xCC11
            }
        );
        assert_eq!(restarted_a.state.side_effects, 1);
        assert_eq!(restarted_a.state.request(a_id).unwrap().executions, 1);
        assert_eq!(
            restarted_a.query(a_id),
            RequestOutcome::Complete {
                status: 0,
                value: 0xCC11
            }
        );
        assert_eq!(
            restarted_a.adjudicate_effect_pending(a_id, Some(0xCC11), 5),
            RequestOutcome::Complete {
                status: 0,
                value: 0xCC11
            }
        );
        assert_eq!(restarted_a.state.side_effects, 1);

        // B：写已生效但结果落盘前中断且无法回读证明 → 协议 Unknown，不盲重放。
        let mut service_b = RecoveryService::new(identity, PersistentRecoveryState::initial());
        let b_id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: 12,
        };
        assert_eq!(
            service_b.admit(b_id, RequestOp::Write, 7, 0xDD22),
            RecoveredAdmit::New
        );
        assert!(service_b.apply_write_effect(b_id, 7, 0xDD22));
        let mut restarted_b = service_b.restart(next_identity);
        assert_eq!(
            restarted_b.adjudicate_effect_pending(b_id, None, 5),
            RequestOutcome::Unknown { status: Some(5) }
        );
        assert_eq!(restarted_b.state.side_effects, 1);
        assert_eq!(restarted_b.state.request(b_id).unwrap().executions, 1);
        assert_eq!(
            restarted_b.query(b_id),
            RequestOutcome::Unknown { status: Some(5) }
        );
        assert_eq!(
            restarted_b.resubmit(b_id),
            RequestOutcome::Unknown { status: Some(5) }
        );
        assert_eq!(restarted_b.state.side_effects, 1);
        assert_eq!(restarted_b.state.blocks[7], 0xDD22);

        // C：回读值与效果不一致同样无法判定 → Unknown，仍不重放。
        let mut service_c = RecoveryService::new(identity, PersistentRecoveryState::initial());
        let c_id = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: 13,
        };
        assert_eq!(
            service_c.admit(c_id, RequestOp::Write, 7, 0xEE33),
            RecoveredAdmit::New
        );
        assert!(service_c.apply_write_effect(c_id, 7, 0xEE33));
        let mut restarted_c = service_c.restart(next_identity);
        assert_eq!(
            restarted_c.adjudicate_effect_pending(c_id, Some(0), 6),
            RequestOutcome::Unknown { status: Some(6) }
        );
        assert_eq!(restarted_c.state.side_effects, 1);
        assert_eq!(restarted_c.state.request(c_id).unwrap().executions, 1);
        assert_eq!(
            restarted_c.resubmit(c_id),
            RequestOutcome::Unknown { status: Some(6) }
        );
    }

    #[test]
    fn ready_after_takeover_is_probe_end_until_external_client_request_completes() {
        let app_cookie = (11u64 << 32) | 0x33;
        let worker_cookie = (9u64 << 32) | 1;
        let identity = ServiceIdentityRecord {
            epoch: 2,
            instance_cookie: worker_cookie,
            mapping_seq: 2,
            lease_seq: 2,
            audit_seq: 7,
            other_domain_completions: 1,
        };
        let mut gate = ServiceReadyGate::new();
        assert_eq!(gate.state(), ServiceReadiness::ProbeEnd);
        assert_eq!(gate.evidence(), None);
        // worker 自读（请求 cookie 等于替代实例 cookie）不计为外部客户端请求。
        let worker_read = ClientRequestId {
            client_cookie: worker_cookie,
            client_seq: 1,
        };
        assert!(!gate.on_completed_request(worker_read, 2, 2, 0, &identity));
        // 旧服务 epoch 或零 cookie 不计入。
        let app_request = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: 1,
        };
        assert!(!gate.on_completed_request(app_request, 1, 2, 0, &identity));
        assert!(!gate.on_completed_request(
            ClientRequestId {
                client_cookie: 0,
                client_seq: 1
            },
            2,
            2,
            0,
            &identity
        ));
        assert_eq!(gate.state(), ServiceReadiness::ProbeEnd);
        // 探针结束后由外部客户端发起并由 epoch 2 完成的请求才构成服务可用证据。
        assert!(gate.on_completed_request(app_request, 2, 2, 1, &identity));
        assert_eq!(gate.state(), ServiceReadiness::ServiceReady);
        let evidence = gate.evidence().unwrap();
        assert_eq!(evidence.request, app_request);
        assert_eq!(evidence.served_epoch, 2);
        assert_eq!(evidence.side_effects, 1);
        assert_eq!(evidence.mapping_seq, 2);
        assert_eq!(evidence.lease_seq, 2);
        assert_eq!(evidence.audit_seq, 7);
        // 后续请求不替换首条服务可用证据。
        let next = ClientRequestId {
            client_cookie: app_cookie,
            client_seq: 2,
        };
        assert!(!gate.on_completed_request(next, 2, 2, 2, &identity));
        assert_eq!(gate.evidence().unwrap().request, app_request);
    }

    #[test]
    fn r4_payloads_roundtrip_and_keep_legacy_tags_distinct() {
        for op in [
            R4_OP_READ,
            R4_OP_WRITE,
            R4_OP_ARM_READ,
            R4_OP_WRITE_UNKNOWN,
            R4_OP_ADJUDICATE,
        ] {
            let request = r4_request_payload(7, op, 5, 0xBEEF1);
            assert_eq!(
                decode_r4_request_like(request, DRIVER_DEATH_R4_REQUEST_TAG),
                Some((7, op, 5, 0xBEEF1))
            );
            assert_eq!(
                decode_r4_request_like(request, DRIVER_DEATH_R4_EXEC_TAG),
                None
            );
            let exec = r4_exec_payload(9, op, 2, 0x12345);
            assert_eq!(
                decode_r4_request_like(exec, DRIVER_DEATH_R4_EXEC_TAG),
                Some((9, op, 2, 0x12345))
            );
        }
        let result = r4_result_payload(11, 1, 0xABCDE, 3);
        assert_eq!(
            decode_r4_result_like(result, DRIVER_DEATH_R4_RESULT_TAG),
            Some((11, 1, 0xABCDE, 3))
        );
        assert_eq!(
            decode_r4_result_like(result, DRIVER_DEATH_R4_REPLY_TAG),
            None
        );
        let reply = r4_reply_payload(12, 0, 0xC0FFE, 2);
        assert_eq!(
            decode_r4_result_like(reply, DRIVER_DEATH_R4_REPLY_TAG),
            Some((12, 0, 0xC0FFE, 2))
        );
        let open = r4_service_open_payload(true, true, true, true, 3, 9);
        assert_eq!(
            decode_r4_service_open(open),
            Some((true, true, true, true, 3, 9))
        );
        assert_eq!(decode_r4_service_open(result), None);
        let cookie = 0x1234_5678_9abc_def0u64;
        assert_eq!(
            decode_r4_cookie_part(r4_cookie_part_payload(0, cookie as u32)),
            Some((0, cookie as u32))
        );
        assert_eq!(
            decode_r4_cookie_part(r4_cookie_part_payload(1, (cookie >> 32) as u32)),
            Some((1, (cookie >> 32) as u32))
        );
        assert_eq!(decode_r4_cookie_part(r4_request_payload(0, 0, 0, 0)), None);
        for event in [
            R4_OLD_EVENT_PROBE,
            R4_OLD_EVENT_BIND,
            R4_OLD_EVENT_ARMED,
            R4_EVENT_APP_UP,
            R4_EVENT_APP_DONE,
            R4_EVENT_ELF_DONE,
            R4_EVENT_FAIL,
        ] {
            let payload = r4_event_payload(DRIVER_DEATH_R4_EVENT_TAG, event);
            assert_eq!(
                decode_r4_event_tag(payload, DRIVER_DEATH_R4_EVENT_TAG),
                Some(event)
            );
            assert_eq!(
                decode_r4_event_tag(payload, DRIVER_DEATH_R4_OLD_EVENT_TAG),
                None
            );
        }
        // 角色标记与旧 worker 角色以及彼此不同。
        assert_ne!(DYNAMIC_APP_NAME, TAKEOVER_WORKER_NAME);
        assert_ne!(OTHER_DOMAIN_NAME, TAKEOVER_WORKER_NAME);
        assert_ne!(DYNAMIC_APP_NAME, OTHER_DOMAIN_NAME);
        // R4 tag 与既有 driver-death 本地 tag 不重叠。
        for legacy in [
            DRIVER_DEATH_ARMED_TAG,
            DRIVER_DEATH_PREPARED_TAG,
            DRIVER_DEATH_PREPARE_FAILED_TAG,
            DRIVER_DEATH_ACTIVATE_TAG,
            DRIVER_DEATH_ABORT_TAG,
            DRIVER_DEATH_DONE_TAG,
            DRIVER_DEATH_STAGE_TAG,
            DRIVER_DEATH_GUARD_TAG,
        ] {
            for r4tag in [
                DRIVER_DEATH_R4_REQUEST_TAG,
                DRIVER_DEATH_R4_REPLY_TAG,
                DRIVER_DEATH_R4_WAITING_TAG,
                DRIVER_DEATH_R4_EXEC_TAG,
                DRIVER_DEATH_R4_RESULT_TAG,
                DRIVER_DEATH_R4_SERVICE_OPEN_TAG,
                DRIVER_DEATH_R4_COOKIE_TAG,
                DRIVER_DEATH_R4_RESUME_TAG,
                DRIVER_DEATH_R4_REPLY_LOST_TAG,
                DRIVER_DEATH_R4_STOP_TAG,
                DRIVER_DEATH_R4_STOPPED_TAG,
                DRIVER_DEATH_R4_EVENT_TAG,
                DRIVER_DEATH_R4_OTHER_PING_TAG,
                DRIVER_DEATH_R4_OTHER_ACK_TAG,
                DRIVER_DEATH_R4_OLD_EVENT_TAG,
            ] {
                assert_ne!(legacy & 0xffff_0000_0000_0000, r4tag);
            }
        }
        // 20 位值往返与掩码。
        let bytes = r4_write_pattern::<64>(0xABCDE);
        assert_eq!(r4_block_value(&bytes), 0xABCDE);
        assert_eq!(r4_block_value(&r4_write_pattern::<8>(0x12345)), 0x12345);
        assert_eq!(r4_block_value(&[0u8; 4]), 0);
        assert_eq!(
            r4_block_value(&r4_write_pattern::<8>(u32::MAX)),
            R4_VALUE_MASK
        );
    }
}
