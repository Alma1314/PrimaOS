//! DG-5-1：用户态组件恢复的 WAL 段头/记录编解码与损坏处理。
//!
//! 格式由 [DG-5 契约](../../docs/superpowers/specs/2026-12-04-dg5-recovery-protocol.md)
//! 冻结：段头 32 B、记录头 40 B + 变长负载，所有整数小端，CRC32C（Castagnoli）
//! 覆盖段头或“记录头（校验字段置零）+ 负载”。本模块只做编解码与扫描，不分配、
//! 不接触存储或服务策略；按 `ClientRequestId` 重建的请求表见 [`requests`]。
//!
//! 扫描规则：尾部不完整或尾部校验失败的记录整体丢弃并报告 `tail_truncated`；
//! 中部校验/magic/版本/序号错误一律 `Err`，由调用方保留段并 fail-closed，不截断、
//! 不格式化。记录停止后允许全零的未写区；出现非零尾随字节视为损坏。

mod batch;
mod client;
mod reconcile;
mod requests;
mod supervisor;
mod switch;
pub use batch::{
    BULK_BATCH_OP, BatchError, BatchPhase, RecoveredBatch, execute_version_2,
    execute_version_2_with_checkpoint,
};
pub use client::{
    ClientAction, EffectClass, MAX_QUERY_POLLS, MAX_RECOVERY_SKIP, MAX_SAME_ID_RETRIES,
    OPEN_WATERMARK_MASK, OPEN_WATERMARK_SHIFT, QueryTracker, RecoveryStep, Resolution,
    classify_request_page, continue_sequence, decide, decide_class, decode_open_watermark,
    direct_identity, encode_open_watermark, proxy_identity, recovery_skip_target, request_identity,
    resolve, same_incarnation, valid_client_cookie,
};
pub use reconcile::{Reconcile, reconcile_version_2};
pub use requests::{
    AdmitOutcome, MAX_TRACKED_REQUESTS, QueryResult, RequestError, RequestLog, RequestState,
};
pub use supervisor::{GiveUpReason, RestartDecision, RestartPolicy, Supervisor};
pub use switch::{
    ControlRead, SWITCH_BANK_BYTES, SWITCH_BANKS, SWITCH_BYTES, SWITCH_MAGIC, SwitchControl,
    attach_active, choose_active, compact_and_publish, read_control,
};

/// 段头字节数。
pub const SEGMENT_HEADER_BYTES: usize = 32;
/// 记录头字节数。
pub const RECORD_HEADER_BYTES: usize = 40;
/// 格式版本。
pub const VERSION: u16 = 1;
/// 单个请求负载（Effect/Result 数据）上限。
pub const MAX_DATA_BYTES: usize = 4096;
/// 记录负载上限：Result 头 20 B + 数据。
pub const MAX_PAYLOAD_BYTES: usize = MAX_DATA_BYTES + 20;

/// 段头 magic：ASCII `PWLG`。
pub const SEGMENT_MAGIC: u32 = u32::from_le_bytes(*b"PWLG");
/// 记录头 magic：ASCII `PWLR`。
pub const RECORD_MAGIC: u32 = u32::from_le_bytes(*b"PWLR");
/// 记录类型：实例代次。
pub const KIND_INSTANCE: u8 = 1;
/// 记录类型：受理。
pub const KIND_ADMIT: u8 = 2;
/// 记录类型：副作用意图/内容。
pub const KIND_EFFECT: u8 = 3;
/// 记录类型：结果。
pub const KIND_RESULT: u8 = 4;
/// 记录类型：客户端确认水位。
///
/// 格式扩展（DG-5-2d-3f）：在 version 1 的记录头内新增 kind 5，负载为
/// `next_seq u64`，记录头 `client_cookie` 为该水位所属客户端。旧读者遇到未知
/// kind 会 `BadKind` fail-closed，不会误解释；本仓库没有需要兼容的旧段。
pub const KIND_ACK: u8 = 5;
/// 结果未知（副作用是否发生无法证明）。
pub const FLAG_UNKNOWN: u8 = 1;

/// WAL 编解码错误；`Incomplete` 只用于扫描时的尾部截断信号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalError {
    BadMagic,
    BadVersion,
    BadHeader,
    BadKind,
    BadSequence,
    TooLarge,
    /// 段剩余空间不足以容纳记录。
    Full,
    Checksum,
    Incomplete,
    CorruptTail,
}

/// 段头。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentHeader {
    pub service_name: u64,
    pub instance_epoch: u32,
    pub segment_bytes: u32,
}

/// 客户端请求身份；不跨客户端实例复用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientRequestId {
    pub client_cookie: u64,
    pub client_seq: u64,
}

/// 记录负载（借用输入/输出缓冲）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalPayload<'a> {
    Instance {
        previous_epoch: u32,
        next_seq: u64,
    },
    Admit {
        request: ClientRequestId,
        op: u16,
        flags: u16,
        arg_hash: u32,
    },
    Effect {
        request: ClientRequestId,
        effect_hash: u32,
        bytes: &'a [u8],
    },
    Result {
        request: ClientRequestId,
        status: i32,
        result_hash: u32,
        bytes: &'a [u8],
    },
    /// 客户端确认水位：序号 `< next_seq` 的完成/未知请求可回收。
    Ack {
        client_cookie: u64,
        next_seq: u64,
    },
}

impl WalPayload<'_> {
    fn kind(&self) -> u8 {
        match self {
            Self::Instance { .. } => KIND_INSTANCE,
            Self::Admit { .. } => KIND_ADMIT,
            Self::Effect { .. } => KIND_EFFECT,
            Self::Result { .. } => KIND_RESULT,
            Self::Ack { .. } => KIND_ACK,
        }
    }

    fn client_cookie(&self) -> u64 {
        match self {
            Self::Instance { .. } => 0,
            Self::Admit { request, .. }
            | Self::Effect { request, .. }
            | Self::Result { request, .. } => request.client_cookie,
            Self::Ack { client_cookie, .. } => *client_cookie,
        }
    }

    /// 负载字节数（不含 40 B 记录头）。
    pub fn payload_len(&self) -> usize {
        match self {
            Self::Instance { .. } => 12,
            Self::Admit { .. } => 16,
            Self::Effect { bytes, .. } => 16 + bytes.len(),
            Self::Result { bytes, .. } => 20 + bytes.len(),
            Self::Ack { .. } => 8,
        }
    }
}

/// 一条已解析记录；`payload` 借用输入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordRef<'a> {
    pub seq: u64,
    pub instance_epoch: u32,
    pub flags: u8,
    pub payload: WalPayload<'a>,
}

/// 扫描汇总。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanInfo {
    pub records: usize,
    /// 有效记录消耗的字节数（相对扫描起点）。
    pub used: usize,
    pub tail_truncated: bool,
    pub last_seq: Option<u64>,
}

/// CRC32C（Castagnoli，反向多项式 0x82F63B78）。
pub fn crc32c(bytes: &[u8]) -> u32 {
    !update(!0u32, bytes)
}

fn update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0x82f6_3b78 & mask);
        }
    }
    crc
}

fn crc32c_parts(first: &[u8], zeroed_checksum: &[u8], second: &[u8]) -> u32 {
    let mut crc = update(!0u32, first);
    crc = update(crc, zeroed_checksum);
    crc = update(crc, second);
    !crc
}

fn put_u16(out: &mut [u8], offset: usize, value: u16) {
    out[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut [u8], offset: usize, value: u32) {
    out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut [u8], offset: usize, value: u64) {
    out[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn get_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn get_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn get_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(word)
}

/// 编码段头；`segment_bytes` 至少容纳段头。
pub fn encode_segment_header(
    header: &SegmentHeader,
    out: &mut [u8; SEGMENT_HEADER_BYTES],
) -> Result<(), WalError> {
    if (header.segment_bytes as usize) < SEGMENT_HEADER_BYTES {
        return Err(WalError::BadHeader);
    }
    out.fill(0);
    put_u32(out, 0, SEGMENT_MAGIC);
    put_u16(out, 4, VERSION);
    put_u16(out, 6, SEGMENT_HEADER_BYTES as u16);
    put_u64(out, 8, header.service_name);
    put_u32(out, 16, header.instance_epoch);
    put_u32(out, 24, header.segment_bytes);
    let checksum = crc32c(&out[..28]);
    put_u32(out, 28, checksum);
    Ok(())
}

/// 解析并校验段头；版本/长度/校验不匹配即拒绝，不尝试修复。
pub fn parse_segment_header(bytes: &[u8]) -> Result<SegmentHeader, WalError> {
    if bytes.len() < SEGMENT_HEADER_BYTES {
        return Err(WalError::BadHeader);
    }
    if get_u32(bytes, 0) != SEGMENT_MAGIC {
        return Err(WalError::BadMagic);
    }
    if get_u16(bytes, 4) != VERSION {
        return Err(WalError::BadVersion);
    }
    if get_u16(bytes, 6) as usize != SEGMENT_HEADER_BYTES {
        return Err(WalError::BadHeader);
    }
    if crc32c(&bytes[..28]) != get_u32(bytes, 28) {
        return Err(WalError::Checksum);
    }
    let header = SegmentHeader {
        service_name: get_u64(bytes, 8),
        instance_epoch: get_u32(bytes, 16),
        segment_bytes: get_u32(bytes, 24),
    };
    if (header.segment_bytes as usize) < SEGMENT_HEADER_BYTES {
        return Err(WalError::BadHeader);
    }
    Ok(header)
}

/// 编码一条记录，返回总字节数；缓冲不足或负载超限即失败，不部分写入。
pub fn encode_record(
    seq: u64,
    instance_epoch: u32,
    flags: u8,
    payload: WalPayload<'_>,
    out: &mut [u8],
) -> Result<usize, WalError> {
    if flags & !FLAG_UNKNOWN != 0 {
        return Err(WalError::BadHeader);
    }
    if matches!(
        payload,
        WalPayload::Effect { bytes, .. } | WalPayload::Result { bytes, .. }
            if bytes.len() > MAX_DATA_BYTES
    ) {
        return Err(WalError::TooLarge);
    }
    if let WalPayload::Ack {
        client_cookie,
        next_seq,
    } = payload
        && (client_cookie == 0 || next_seq == 0)
    {
        return Err(WalError::BadHeader);
    }
    let payload_len = payload.payload_len();
    if payload_len > MAX_PAYLOAD_BYTES {
        return Err(WalError::TooLarge);
    }
    let total = RECORD_HEADER_BYTES + payload_len;
    if out.len() < total {
        return Err(WalError::TooLarge);
    }
    out[..total].fill(0);
    put_u32(out, 0, RECORD_MAGIC);
    put_u16(out, 4, VERSION);
    out[6] = payload.kind();
    out[7] = flags;
    put_u32(out, 8, payload_len as u32);
    put_u64(out, 12, seq);
    put_u32(out, 20, instance_epoch);
    put_u64(out, 28, payload.client_cookie());
    let body = &mut out[RECORD_HEADER_BYTES..total];
    match payload {
        WalPayload::Instance {
            previous_epoch,
            next_seq,
        } => {
            put_u32(body, 0, previous_epoch);
            put_u64(body, 4, next_seq);
        }
        WalPayload::Admit {
            request,
            op,
            flags,
            arg_hash,
        } => {
            put_u64(body, 0, request.client_seq);
            put_u16(body, 8, op);
            put_u16(body, 10, flags);
            put_u32(body, 12, arg_hash);
        }
        WalPayload::Effect {
            request,
            effect_hash,
            bytes,
        } => {
            put_u64(body, 0, request.client_seq);
            put_u32(body, 8, bytes.len() as u32);
            put_u32(body, 12, effect_hash);
            body[16..].copy_from_slice(bytes);
        }
        WalPayload::Result {
            request,
            status,
            result_hash,
            bytes,
        } => {
            put_u64(body, 0, request.client_seq);
            put_u32(body, 8, status as u32);
            put_u32(body, 12, result_hash);
            put_u32(body, 16, bytes.len() as u32);
            body[20..].copy_from_slice(bytes);
        }
        WalPayload::Ack { next_seq, .. } => {
            put_u64(body, 0, next_seq);
        }
    }
    let checksum = crc32c_parts(&out[..36], &[0u8; 4], &out[RECORD_HEADER_BYTES..total]);
    put_u32(out, 36, checksum);
    Ok(total)
}

/// 解析一条记录，返回记录与消耗字节数；数据不足只返回 `Incomplete`，供扫描器
/// 判定尾部截断。
pub fn parse_record(bytes: &[u8]) -> Result<(RecordRef<'_>, usize), WalError> {
    if bytes.len() < RECORD_HEADER_BYTES {
        return Err(WalError::Incomplete);
    }
    if get_u32(bytes, 0) != RECORD_MAGIC {
        return Err(WalError::BadMagic);
    }
    if get_u16(bytes, 4) != VERSION {
        return Err(WalError::BadVersion);
    }
    let kind = bytes[6];
    if !(KIND_INSTANCE..=KIND_ACK).contains(&kind) {
        return Err(WalError::BadKind);
    }
    let flags = bytes[7];
    if flags & !FLAG_UNKNOWN != 0 {
        return Err(WalError::BadHeader);
    }
    let payload_len = get_u32(bytes, 8) as usize;
    if payload_len > MAX_PAYLOAD_BYTES {
        return Err(WalError::TooLarge);
    }
    let total = RECORD_HEADER_BYTES + payload_len;
    if bytes.len() < total {
        return Err(WalError::Incomplete);
    }
    let checksum = crc32c_parts(&bytes[..36], &[0u8; 4], &bytes[RECORD_HEADER_BYTES..total]);
    if checksum != get_u32(bytes, 36) {
        return Err(WalError::Checksum);
    }
    let client_cookie = get_u64(bytes, 28);
    let body = &bytes[RECORD_HEADER_BYTES..total];
    let payload = match kind {
        KIND_INSTANCE => {
            if payload_len != 12 || client_cookie != 0 {
                return Err(WalError::BadHeader);
            }
            WalPayload::Instance {
                previous_epoch: get_u32(body, 0),
                next_seq: get_u64(body, 4),
            }
        }
        KIND_ADMIT => {
            if payload_len != 16 {
                return Err(WalError::BadHeader);
            }
            WalPayload::Admit {
                request: ClientRequestId {
                    client_cookie,
                    client_seq: get_u64(body, 0),
                },
                op: get_u16(body, 8),
                flags: get_u16(body, 10),
                arg_hash: get_u32(body, 12),
            }
        }
        KIND_EFFECT => {
            if payload_len < 16 {
                return Err(WalError::BadHeader);
            }
            let data_len = get_u32(body, 8) as usize;
            if data_len > MAX_DATA_BYTES || 16 + data_len != payload_len {
                return Err(WalError::BadHeader);
            }
            WalPayload::Effect {
                request: ClientRequestId {
                    client_cookie,
                    client_seq: get_u64(body, 0),
                },
                effect_hash: get_u32(body, 12),
                bytes: &body[16..],
            }
        }
        KIND_RESULT => {
            if payload_len < 20 {
                return Err(WalError::BadHeader);
            }
            let data_len = get_u32(body, 16) as usize;
            if data_len > MAX_DATA_BYTES || 20 + data_len != payload_len {
                return Err(WalError::BadHeader);
            }
            WalPayload::Result {
                request: ClientRequestId {
                    client_cookie,
                    client_seq: get_u64(body, 0),
                },
                status: get_u32(body, 8) as i32,
                result_hash: get_u32(body, 12),
                bytes: &body[20..],
            }
        }
        _ => {
            if payload_len != 8 || client_cookie == 0 {
                return Err(WalError::BadHeader);
            }
            let next_seq = get_u64(body, 0);
            if next_seq == 0 {
                return Err(WalError::BadHeader);
            }
            WalPayload::Ack {
                client_cookie,
                next_seq,
            }
        }
    };
    Ok((
        RecordRef {
            seq: get_u64(bytes, 12),
            instance_epoch: get_u32(bytes, 20),
            flags,
            payload,
        },
        total,
    ))
}

/// 读取一条记录的声明总长；只在 magic/版本/负载长度可解释时返回。
fn declared_record_len(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < RECORD_HEADER_BYTES
        || get_u32(bytes, 0) != RECORD_MAGIC
        || get_u16(bytes, 4) != VERSION
    {
        return None;
    }
    let payload_len = get_u32(bytes, 8) as usize;
    if payload_len > MAX_PAYLOAD_BYTES {
        return None;
    }
    RECORD_HEADER_BYTES.checked_add(payload_len)
}

/// 顺序扫描日志。尾部不完整或尾部校验失败的记录被丢弃并置 `tail_truncated`；
/// 中部损坏或序号不递增即返回错误，调用方不得截断或格式化。
pub fn scan<'a>(
    bytes: &'a [u8],
    mut visit: impl FnMut(RecordRef<'a>) -> Result<(), WalError>,
) -> Result<ScanInfo, WalError> {
    let mut offset = 0usize;
    let mut records = 0usize;
    let mut last_seq: Option<u64> = None;
    let mut tail_truncated = false;
    loop {
        let rest = &bytes[offset..];
        if rest.is_empty() {
            break;
        }
        if rest.iter().all(|byte| *byte == 0) {
            break;
        }
        if rest.len() < RECORD_HEADER_BYTES {
            tail_truncated = true;
            break;
        }
        if get_u32(rest, 0) != RECORD_MAGIC {
            return Err(WalError::BadMagic);
        }
        match parse_record(rest) {
            Ok((record, total)) => {
                if last_seq.is_some_and(|last| record.seq <= last) {
                    return Err(WalError::BadSequence);
                }
                visit(record)?;
                last_seq = Some(record.seq);
                records += 1;
                offset += total;
            }
            Err(WalError::Incomplete) => {
                tail_truncated = true;
                break;
            }
            Err(WalError::Checksum) => {
                // 尾部撕裂写入可能留下完整长度但校验失败的记录；只有其后的
                // 未写区全零时才按尾部丢弃，否则是中部损坏。
                let total = declared_record_len(rest).ok_or(WalError::Checksum)?;
                let end = offset.checked_add(total).ok_or(WalError::BadHeader)?;
                if end <= bytes.len() && bytes[end..].iter().all(|byte| *byte == 0) {
                    tail_truncated = true;
                    break;
                }
                return Err(WalError::Checksum);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(ScanInfo {
        records,
        used: offset,
        tail_truncated,
        last_seq,
    })
}

/// 校验段头后扫描记录区；段头损坏即拒绝，不尝试跳过或修复。
pub fn scan_segment<'a>(
    bytes: &'a [u8],
    visit: impl FnMut(RecordRef<'a>) -> Result<(), WalError>,
) -> Result<(SegmentHeader, ScanInfo), WalError> {
    let header = parse_segment_header(bytes)?;
    // 段只占前 `segment_bytes` 字节；缓冲可比声明容量大（调用方提供整块内存），
    // 也可比声明容量小（流式/测试缓冲），此时只扫描实际存在的字节。
    let end = (header.segment_bytes as usize).min(bytes.len());
    let info = scan(&bytes[SEGMENT_HEADER_BYTES..end], visit)?;
    Ok((header, info))
}

/// 追加写入器：在调用方提供的段缓冲上格式化、重开与追加记录。
///
/// 只修改 `segment_bytes` 范围内的字节；追加在剩余空间不足时返回 [`WalError::Full`]
/// 且不写部分记录。`open` 对尾部不完整记录执行“整体丢弃并清零”，中部损坏则
/// 返回错误且不修改缓冲。
pub struct WalWriter<'a> {
    bytes: &'a mut [u8],
    capacity: usize,
    used: usize,
    next_seq: u64,
    tail_truncated: bool,
}

impl<'a> WalWriter<'a> {
    /// 初始化空段：清零记录区并写段头；首条记录序号为 1。
    pub fn format(bytes: &'a mut [u8], header: SegmentHeader) -> Result<Self, WalError> {
        let capacity = header.segment_bytes as usize;
        if capacity < SEGMENT_HEADER_BYTES || capacity > bytes.len() {
            return Err(WalError::BadHeader);
        }
        bytes[..capacity].fill(0);
        let mut segment = [0u8; SEGMENT_HEADER_BYTES];
        encode_segment_header(&header, &mut segment)?;
        bytes[..SEGMENT_HEADER_BYTES].copy_from_slice(&segment);
        Ok(Self {
            bytes,
            capacity,
            used: SEGMENT_HEADER_BYTES,
            next_seq: 1,
            tail_truncated: false,
        })
    }

    /// 重开已有段：校验段头并扫描；尾部不完整记录清零丢弃，中部损坏拒绝。
    pub fn open(bytes: &'a mut [u8]) -> Result<Self, WalError> {
        let header = parse_segment_header(bytes)?;
        let capacity = header.segment_bytes as usize;
        if capacity > bytes.len() {
            return Err(WalError::BadHeader);
        }
        let (_, info) = scan_segment(&bytes[..capacity], |_| Ok(()))?;
        let used = SEGMENT_HEADER_BYTES + info.used;
        let next_seq = match info.last_seq {
            Some(seq) => seq.checked_add(1).ok_or(WalError::BadHeader)?,
            None => 1,
        };
        if info.tail_truncated {
            bytes[used..capacity].fill(0);
        }
        Ok(Self {
            bytes,
            capacity,
            used,
            next_seq,
            tail_truncated: info.tail_truncated,
        })
    }

    /// 追加一条记录并返回其段内序号；空间不足不写部分记录。
    pub fn append(
        &mut self,
        instance_epoch: u32,
        flags: u8,
        payload: WalPayload<'_>,
    ) -> Result<u64, WalError> {
        if payload.payload_len() > MAX_PAYLOAD_BYTES {
            return Err(WalError::TooLarge);
        }
        let needed = RECORD_HEADER_BYTES + payload.payload_len();
        if self.used + needed > self.capacity {
            return Err(WalError::Full);
        }
        let seq = self.next_seq;
        let start = self.used;
        let capacity = self.capacity;
        let total = encode_record(
            seq,
            instance_epoch,
            flags,
            payload,
            &mut self.bytes[start..capacity],
        )?;
        self.used += total;
        self.next_seq = seq.checked_add(1).ok_or(WalError::BadHeader)?;
        Ok(seq)
    }

    pub fn used(&self) -> usize {
        self.used
    }

    /// 段声明的可写容量（含段头）。
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// 只读访问段缓冲，供请求表按 `ClientRequestId` 查询既有结果。
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }

    /// 原地更新段头的实例代次；成功启动后在追加 `Instance` 后调用。
    pub fn set_instance_epoch(&mut self, epoch: u32) -> Result<(), WalError> {
        let mut header = parse_segment_header(self.bytes)?;
        header.instance_epoch = epoch;
        let mut encoded = [0u8; SEGMENT_HEADER_BYTES];
        encode_segment_header(&header, &mut encoded)?;
        self.bytes[..SEGMENT_HEADER_BYTES].copy_from_slice(&encoded);
        Ok(())
    }

    /// 本次重开是否丢弃了尾部不完整记录。
    pub fn tail_truncated(&self) -> bool {
        self.tail_truncated
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    fn request(seq: u64) -> ClientRequestId {
        ClientRequestId {
            client_cookie: (7u64 << 32) | 3,
            client_seq: seq,
        }
    }

    fn segment() -> Vec<u8> {
        let mut bytes = vec![0u8; 512];
        encode_segment_header(
            &SegmentHeader {
                service_name: 0x1122,
                instance_epoch: 4,
                segment_bytes: 512,
            },
            (&mut bytes[..SEGMENT_HEADER_BYTES])
                .try_into()
                .expect("segment header"),
        )
        .unwrap();
        bytes.truncate(SEGMENT_HEADER_BYTES);
        bytes
    }

    fn push(bytes: &mut Vec<u8>, seq: u64, epoch: u32, flags: u8, payload: WalPayload<'_>) {
        let mut scratch = [0u8; RECORD_HEADER_BYTES + MAX_PAYLOAD_BYTES];
        let len = encode_record(seq, epoch, flags, payload, &mut scratch).unwrap();
        bytes.extend_from_slice(&scratch[..len]);
    }

    fn records<'a>(bytes: &'a [u8]) -> Vec<RecordRef<'a>> {
        let mut out = Vec::new();
        scan_segment(bytes, |record| {
            out.push(record);
            Ok(())
        })
        .unwrap();
        out
    }

    #[test]
    fn segment_and_all_record_kinds_roundtrip() {
        let mut bytes = segment();
        let header = parse_segment_header(&bytes).unwrap();
        assert_eq!(header.service_name, 0x1122);
        assert_eq!(header.instance_epoch, 4);
        assert_eq!(header.segment_bytes, 512);

        push(
            &mut bytes,
            1,
            1,
            0,
            WalPayload::Instance {
                previous_epoch: 0,
                next_seq: 2,
            },
        );
        push(
            &mut bytes,
            2,
            2,
            0,
            WalPayload::Admit {
                request: request(10),
                op: 7,
                flags: 3,
                arg_hash: 0xdead_beef,
            },
        );
        push(
            &mut bytes,
            3,
            2,
            0,
            WalPayload::Effect {
                request: request(10),
                effect_hash: 0x1234,
                bytes: b"payload",
            },
        );
        push(
            &mut bytes,
            4,
            2,
            FLAG_UNKNOWN,
            WalPayload::Result {
                request: request(10),
                status: -5,
                result_hash: 0x99,
                bytes: b"res",
            },
        );

        let parsed = records(&bytes);
        assert_eq!(parsed.len(), 4);
        assert_eq!(
            parsed[0].payload,
            WalPayload::Instance {
                previous_epoch: 0,
                next_seq: 2,
            }
        );
        assert_eq!(
            parsed[1].payload,
            WalPayload::Admit {
                request: request(10),
                op: 7,
                flags: 3,
                arg_hash: 0xdead_beef,
            }
        );
        assert_eq!(
            parsed[2].payload,
            WalPayload::Effect {
                request: request(10),
                effect_hash: 0x1234,
                bytes: b"payload",
            }
        );
        assert_eq!(parsed[3].flags, FLAG_UNKNOWN);
        assert_eq!(
            parsed[3].payload,
            WalPayload::Result {
                request: request(10),
                status: -5,
                result_hash: 0x99,
                bytes: b"res",
            }
        );
    }

    #[test]
    fn incomplete_tail_is_dropped_and_reported() {
        let mut bytes = segment();
        push(
            &mut bytes,
            1,
            1,
            0,
            WalPayload::Admit {
                request: request(1),
                op: 1,
                flags: 0,
                arg_hash: 0,
            },
        );
        let valid_len = bytes.len();
        push(
            &mut bytes,
            2,
            1,
            0,
            WalPayload::Effect {
                request: request(1),
                effect_hash: 0,
                bytes: b"abcd",
            },
        );
        bytes.truncate(bytes.len() - 3);
        let mut seen = 0;
        let (_, info) = scan_segment(&bytes, |_| {
            seen += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, 1);
        assert_eq!(info.records, 1);
        assert!(info.tail_truncated);
        assert_eq!(info.last_seq, Some(1));
        assert_eq!(valid_len, SEGMENT_HEADER_BYTES + 16 + RECORD_HEADER_BYTES);
    }

    #[test]
    fn interior_corruption_fails_closed() {
        let mut bytes = segment();
        push(
            &mut bytes,
            1,
            1,
            0,
            WalPayload::Admit {
                request: request(1),
                op: 1,
                flags: 0,
                arg_hash: 0,
            },
        );
        push(
            &mut bytes,
            2,
            1,
            0,
            WalPayload::Admit {
                request: request(2),
                op: 1,
                flags: 0,
                arg_hash: 0,
            },
        );
        let index = SEGMENT_HEADER_BYTES + RECORD_HEADER_BYTES;
        bytes[index] ^= 0x80;
        assert_eq!(scan_segment(&bytes, |_| Ok(())), Err(WalError::Checksum));
    }

    #[test]
    fn bad_segment_or_record_version_is_rejected() {
        let mut bytes = segment();
        bytes[4] = 9;
        assert_eq!(parse_segment_header(&bytes), Err(WalError::BadVersion));

        let mut bytes = segment();
        push(
            &mut bytes,
            1,
            1,
            0,
            WalPayload::Admit {
                request: request(1),
                op: 1,
                flags: 0,
                arg_hash: 0,
            },
        );
        let record_start = SEGMENT_HEADER_BYTES;
        bytes[record_start + 4] = 9;
        // parse_record 在 CRC 之前检查版本，故改版本先命中 BadVersion。
        assert_eq!(scan_segment(&bytes, |_| Ok(())), Err(WalError::BadVersion));
    }

    #[test]
    fn zero_tail_is_free_space_and_nonzero_garbage_is_corrupt() {
        let mut bytes = segment();
        push(
            &mut bytes,
            1,
            1,
            0,
            WalPayload::Admit {
                request: request(1),
                op: 1,
                flags: 0,
                arg_hash: 0,
            },
        );
        let mut free = bytes.clone();
        free.extend_from_slice(&[0u8; 8]);
        assert!(!scan_segment(&free, |_| Ok(())).unwrap().1.tail_truncated);

        let mut garbage = bytes;
        garbage.extend_from_slice(&[0u8; 4]);
        garbage.push(1);
        garbage.extend_from_slice(&[0xaa; RECORD_HEADER_BYTES]);
        assert_eq!(scan_segment(&garbage, |_| Ok(())), Err(WalError::BadMagic));
    }

    #[test]
    fn sequence_must_strictly_increase() {
        let mut bytes = segment();
        for request_seq in 1..=2 {
            push(
                &mut bytes,
                1 + request_seq,
                1,
                0,
                WalPayload::Admit {
                    request: request(request_seq),
                    op: 1,
                    flags: 0,
                    arg_hash: 0,
                },
            );
        }
        // 把第二条的 seq 改回 2 并重算校验。
        let second = SEGMENT_HEADER_BYTES + RECORD_HEADER_BYTES + 16;
        let total = SEGMENT_HEADER_BYTES + 2 * (RECORD_HEADER_BYTES + 16);
        put_u64(&mut bytes, second + 12, 2);
        let checksum = crc32c_parts(
            &bytes[second..second + 36],
            &[0u8; 4],
            &bytes[second + RECORD_HEADER_BYTES..total],
        );
        put_u32(&mut bytes, second + 36, checksum);
        assert_eq!(scan_segment(&bytes, |_| Ok(())), Err(WalError::BadSequence));
    }

    #[test]
    fn oversized_payload_and_unknown_flags_are_rejected() {
        let mut out = [0u8; RECORD_HEADER_BYTES + MAX_PAYLOAD_BYTES];
        let too_big = [0u8; MAX_DATA_BYTES + 1];
        assert_eq!(
            encode_record(
                1,
                1,
                0,
                WalPayload::Effect {
                    request: request(1),
                    effect_hash: 0,
                    bytes: &too_big,
                },
                &mut out,
            ),
            Err(WalError::TooLarge)
        );
        assert_eq!(
            encode_record(
                1,
                1,
                2,
                WalPayload::Admit {
                    request: request(1),
                    op: 1,
                    flags: 0,
                    arg_hash: 0,
                },
                &mut out,
            ),
            Err(WalError::BadHeader)
        );
    }

    fn header(capacity: usize) -> SegmentHeader {
        SegmentHeader {
            service_name: 0x11,
            instance_epoch: 1,
            segment_bytes: capacity as u32,
        }
    }

    fn admit(seq: u64) -> WalPayload<'static> {
        WalPayload::Admit {
            request: request(seq),
            op: 1,
            flags: 0,
            arg_hash: 0,
        }
    }

    #[test]
    fn writer_formats_appends_and_reopens_with_the_next_sequence() {
        let mut buffer = vec![0u8; 512];
        {
            let mut writer = WalWriter::format(&mut buffer, header(512)).unwrap();
            assert_eq!(writer.append(1, 0, admit(1)).unwrap(), 1);
            assert_eq!(writer.append(1, 0, admit(2)).unwrap(), 2);
            assert_eq!(writer.used(), SEGMENT_HEADER_BYTES + 2 * 56);
        }
        {
            let mut writer = WalWriter::open(&mut buffer).unwrap();
            assert_eq!(writer.next_seq(), 3);
            assert!(!writer.tail_truncated());
            assert_eq!(writer.append(2, 0, admit(3)).unwrap(), 3);
        }
        let parsed = records(&buffer);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[2].seq, 3);
        assert_eq!(parsed[2].instance_epoch, 2);
    }

    #[test]
    fn writer_full_leaves_no_partial_record() {
        let capacity = SEGMENT_HEADER_BYTES + 2 * 56;
        let mut buffer = vec![0u8; capacity];
        {
            let mut writer = WalWriter::format(&mut buffer, header(capacity)).unwrap();
            assert_eq!(writer.append(1, 0, admit(1)).unwrap(), 1);
            assert_eq!(writer.append(1, 0, admit(2)).unwrap(), 2);
            assert_eq!(writer.used(), capacity);
            assert_eq!(writer.append(1, 0, admit(3)), Err(WalError::Full));
            assert_eq!(writer.used(), capacity);
        }
        assert_eq!(records(&buffer).len(), 2);
    }

    #[test]
    fn writer_discards_an_incomplete_tail_on_reopen() {
        let capacity = SEGMENT_HEADER_BYTES + 2 * 56;
        let mut buffer = vec![0u8; capacity];
        {
            let mut writer = WalWriter::format(&mut buffer, header(capacity)).unwrap();
            assert_eq!(writer.append(1, 0, admit(1)).unwrap(), 1);
        }
        // 尾记录声明 60 B（Result 空数据），但段在 56 B 处结束 → 不完整。
        let mut scratch = [0u8; RECORD_HEADER_BYTES + MAX_PAYLOAD_BYTES];
        let len = encode_record(
            2,
            1,
            0,
            WalPayload::Result {
                request: request(1),
                status: 0,
                result_hash: 0,
                bytes: b"",
            },
            &mut scratch,
        )
        .unwrap();
        let start = SEGMENT_HEADER_BYTES + 56;
        buffer[start..].copy_from_slice(&scratch[..56]);
        assert_eq!(len, 60);

        {
            let mut writer = WalWriter::open(&mut buffer).unwrap();
            assert!(writer.tail_truncated());
            assert_eq!(writer.used(), start);
            assert_eq!(writer.next_seq(), 2);
            assert_eq!(writer.append(1, 0, admit(2)).unwrap(), 2);
        }
        let parsed = records(&buffer);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[1].seq, 2);
    }

    #[test]
    fn writer_rejects_interior_corruption_without_modifying_the_segment() {
        let mut buffer = vec![0u8; 512];
        {
            let mut writer = WalWriter::format(&mut buffer, header(512)).unwrap();
            writer.append(1, 0, admit(1)).unwrap();
            writer.append(1, 0, admit(2)).unwrap();
        }
        buffer[SEGMENT_HEADER_BYTES + RECORD_HEADER_BYTES] ^= 0x40;
        let snapshot = buffer.clone();
        let result = WalWriter::open(&mut buffer);
        assert!(matches!(result, Err(WalError::Checksum)));
        assert_eq!(buffer, snapshot);
    }
}
