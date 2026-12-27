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

use crate::supervision::{DriverEvent, DriverSupervisor};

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaInvalidationEvidence {
    pub old_instance_dead: bool,
    pub binding_released: bool,
    pub pending_observed: bool,
}

impl DmaInvalidationEvidence {
    pub const fn context_flushed(self) -> bool {
        self.old_instance_dead && self.binding_released
    }

    pub const fn iotlb_flushed(self) -> bool {
        self.old_instance_dead && self.binding_released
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
    let flush = evidence.context_flushed() && evidence.iotlb_flushed();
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

#[derive(Default, PartialEq)]
enum Reservation {
    #[default]
    Collecting,
    Registered,
    Releasing,
}

/// Manager-side ownership of the five inherited segments. Keep progress
/// across partial failures: a failed cap drop must never repeat destruction.
#[derive(Default)]
pub struct GuardSettlement {
    caps: [Option<prima_runtime::Capability>; 5],
    phase: Reservation,
    destroyed: [bool; 5],
}

impl GuardSettlement {
    pub fn install(&mut self, index: usize, cap: prima_runtime::Capability) -> bool {
        if self.phase != Reservation::Collecting || self.caps.contains(&Some(cap)) {
            return false;
        }
        let Some(slot @ None) = self.caps.get_mut(index) else {
            return false;
        };
        *slot = Some(cap);
        true
    }

    pub fn cap(&self, index: usize) -> Option<prima_runtime::Capability> {
        self.caps.get(index).copied().flatten()
    }

    pub fn complete(&self) -> bool {
        self.caps.iter().all(Option::is_some)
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
    pub fn reclaim<T: prima_runtime::SyscallTransport>(
        &mut self,
        rt: &prima_runtime::Runtime<T>,
    ) -> Result<(), Error> {
        if self.phase == Reservation::Registered {
            rt.dev_dma_unregister(self.caps[0].ok_or(Error::InvalidInput)?)?;
            self.phase = Reservation::Releasing;
        } else if self.phase != Reservation::Releasing {
            return Err(Error::InvalidInput);
        }
        for (slot, destroyed) in self.caps.iter_mut().zip(&mut self.destroyed) {
            let Some(cap) = *slot else { continue };
            if !*destroyed {
                rt.memseg_destroy(cap)?;
                *destroyed = true;
            }
            rt.cap_drop(cap)?;
            *slot = None;
        }
        Ok(())
    }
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

/// Bound work even when ticks stall or unrelated messages keep arriving.
pub const TAKEOVER_POLL_LIMIT: u32 = 1_000_000;
pub fn takeover_expired(now: Option<u64>, deadline: u64, polls: u32) -> bool {
    polls >= TAKEOVER_POLL_LIMIT || now.is_none_or(|ticks| ticks >= deadline)
}

#[cfg(feature = "driver-death")]
mod probe {
    use super::*;
    use prima_drivers::block::Device;
    use prima_runtime::device::block::{BLOCK_BYTES, READ};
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
        let old_cookie = loop {
            match runtime.receive() {
                Ok(message)
                    if manager_matches(manager, message.sender, message.sender_generation)
                        && message.payload != 0 =>
                {
                    if message.payload == DRIVER_DEATH_ABORT_TAG {
                        idle(runtime);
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
        // Wait without a timeout: if the manager disappears, this task stays
        // blocked (isolated, never activating) instead of idling on a poll count.
        let (old_head, old_queue_generation, epoch) = loop {
            match runtime.receive() {
                Ok(message)
                    if manager_matches(manager, message.sender, message.sender_generation) =>
                {
                    if message.payload == DRIVER_DEATH_ABORT_TAG {
                        core::mem::forget(device);
                        idle(runtime);
                    }
                    if let Some(decoded) = decode_activate(message.payload) {
                        break decoded;
                    }
                }
                Ok(_) => continue,
                Err(_) => core::hint::spin_loop(),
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

#[cfg(feature = "driver-death")]
pub use probe::{
    TAKEOVER_TIMEOUT_TICKS, TakeoverResult, diag_flag, diag_pages, diag_takeover, diag_value,
    now_ms, run, ticks_now, wait_old_dead, witness, worker,
};

#[cfg(test)]
mod tests {
    use super::*;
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
        };
        let released = DmaInvalidationEvidence {
            old_instance_dead: true,
            binding_released: true,
            pending_observed: true,
        };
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
}
