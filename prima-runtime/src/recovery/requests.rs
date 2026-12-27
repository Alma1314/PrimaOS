//! DG-5-2：按 `ClientRequestId` 重建的请求表与去重/查询状态机。
//!
//! 在 [`WalWriter`] 之上落实 DG-5-1 的重启恢复算法：受理（Admit）→ 副作用
//! （Effect）→ 结果（Result）的完成点写入段后，重开时按同一 `ClientRequestId`
//! 重建状态；重复受理只命中既有状态，不产生第二次副作用。查询返回
//! `Complete`/`InProgress`/`Unknown`/`NotFound`（DG-5 契约的 `QUERY` 出口）。
//!
//! 本模块仍不接线服务：没有段分配、持久介质或客户端协议。请求表为固定容量，
//! 满即拒绝新的可恢复请求（保留策略/压实属 DG-5-2 后续片）。

use super::{
    ClientRequestId, FLAG_UNKNOWN, RecordRef, SegmentHeader, WalError, WalPayload, WalWriter,
    crc32c, scan_segment,
};

/// 同时跟踪的请求上限。
///
/// `ponytail:` 固定线性表，满即拒绝新请求；结果缓存/保留窗口与压实接入时再按
/// 段容量重定，不提前做索引结构。
pub const MAX_TRACKED_REQUESTS: usize = 16;
/// 同时保留确认水位的客户端上限。
pub const MAX_ACKNOWLEDGED_CLIENTS: usize = 16;

/// 单个请求的可观察状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestState {
    /// 已受理、无副作用记录：重启后可安全重放一次。
    Admitted,
    /// 副作用已记录、无结果：可幂等重放，或按 `Unknown` 结算。
    EffectPending,
    /// 结果已记录：只服务查询，不再执行。
    Complete { status: i32 },
    /// 显式记录的“状态未知”。
    Unknown { status: i32 },
}

/// 受理结果：新请求返回 `New`，重复 `ClientRequestId` 返回既有状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmitOutcome {
    New,
    Existing(RequestState),
}

/// `QUERY` 出口；`payload` 直接借用日志段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryResult<'a> {
    Complete { status: i32, payload: &'a [u8] },
    InProgress,
    Unknown { status: Option<i32> },
    NotFound,
}

/// 请求表操作错误；格式错误与状态错误分开。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    Wal(WalError),
    TableFull,
    /// 同一 `ClientRequestId` 的 op/参数与已登记请求不符。
    Conflict,
    /// 当前状态不允许该操作（例如未受理就写副作用）。
    BadState,
    /// 客户端已确认该序号，禁止再复用同一身份。
    Retired,
    /// 重开时日志内部不一致（Effect/Result 无对应 Admit）。
    Corrupt,
}

impl From<WalError> for RequestError {
    fn from(error: WalError) -> Self {
        Self::Wal(error)
    }
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    id: ClientRequestId,
    op: u16,
    arg_hash: u32,
    effect_hash: Option<u32>,
    /// 结果记录写入的实例代次；用于区分同实例重试与跨重启查询。
    result_epoch: Option<u32>,
    state: RequestState,
}

/// [`RequestLog::restore`] 的扫描结果。
struct Restored<'a> {
    entries: [Option<Entry>; MAX_TRACKED_REQUESTS],
    acknowledged: [(u64, u64); MAX_ACKNOWLEDGED_CLIENTS],
    writer: WalWriter<'a>,
    previous_epoch: u32,
}

/// 把段中的确认记录并入水位表；同一 cookie 的水位必须单调，否则是损坏。
fn record_ack(
    table: &mut [(u64, u64); MAX_ACKNOWLEDGED_CLIENTS],
    client_cookie: u64,
    next_seq: u64,
) -> Result<(), RequestError> {
    if client_cookie == 0 || next_seq == 0 {
        return Err(RequestError::Corrupt);
    }
    if let Some(slot) = table
        .iter()
        .position(|(cookie, _)| *cookie == client_cookie)
    {
        if next_seq < table[slot].1 {
            return Err(RequestError::Corrupt);
        }
        table[slot].1 = next_seq;
        return Ok(());
    }
    let slot = table
        .iter()
        .position(|(cookie, _)| *cookie == 0)
        .ok_or(RequestError::TableFull)?;
    table[slot] = (client_cookie, next_seq);
    Ok(())
}

fn acknowledged_next(table: &[(u64, u64); MAX_ACKNOWLEDGED_CLIENTS], client_cookie: u64) -> u64 {
    if client_cookie == 0 {
        return 1;
    }
    table
        .iter()
        .find(|(cookie, _)| *cookie == client_cookie)
        .map(|(_, next)| *next)
        .unwrap_or(1)
}

/// 日志段 + 由该段重建的请求表。
pub struct RequestLog<'a> {
    writer: WalWriter<'a>,
    entries: [Option<Entry>; MAX_TRACKED_REQUESTS],
    /// 每个客户端的确认水位（下一未确认序号）；cookie 0 表示空槽。
    acknowledged: [(u64, u64); MAX_ACKNOWLEDGED_CLIENTS],
    instance_epoch: u32,
}

impl<'a> RequestLog<'a> {
    /// 格式化新段并发布首个实例代次（追加一条 `Instance` 记录）。
    pub fn create(
        bytes: &'a mut [u8],
        header: SegmentHeader,
        instance_epoch: u32,
    ) -> Result<Self, RequestError> {
        let mut writer = WalWriter::format(bytes, header)?;
        let next_seq = writer.next_seq();
        writer.append(
            instance_epoch,
            0,
            WalPayload::Instance {
                previous_epoch: 0,
                next_seq,
            },
        )?;
        writer.set_instance_epoch(instance_epoch)?;
        Ok(Self {
            writer,
            entries: [None; MAX_TRACKED_REQUESTS],
            acknowledged: [(0, 0); MAX_ACKNOWLEDGED_CLIENTS],
            instance_epoch,
        })
    }

    /// 重开已有段：重建请求表，并发布**单调**的新实例代次后再接受请求。
    ///
    /// 发布代次取 `max(调用方请求值, WAL 中上一实例 + 1)`：调用方（例如服务每次
    /// 挂载都从 1 计数的计数器）不能复用已发布实例，否则旧 `result_epoch` 会被误判
    /// 为当前实例、旧 OPEN 被当作 `Duplicate` 而不是 `StaleHandle`。尾部落下的不
    /// 完整记录由 [`WalWriter::open`] 整体清零丢弃；中部损坏返回错误且不修改缓冲。
    pub fn open(bytes: &'a mut [u8], instance_epoch: u32) -> Result<Self, RequestError> {
        let Restored {
            entries,
            acknowledged,
            mut writer,
            previous_epoch,
        } = Self::restore(bytes)?;
        let floor = previous_epoch
            .checked_add(1)
            .ok_or(RequestError::Wal(WalError::BadHeader))?;
        let published = instance_epoch.max(floor);
        let next_seq = writer.next_seq();
        writer.append(
            published,
            0,
            WalPayload::Instance {
                previous_epoch,
                next_seq,
            },
        )?;
        writer.set_instance_epoch(published)?;
        Ok(Self {
            writer,
            entries,
            acknowledged,
            instance_epoch: published,
        })
    }

    /// 不发布新实例：按段头代次重建请求表，供同一实例内逐请求挂载。
    ///
    /// 与 [`Self::open`] 共用扫描与尾部丢弃；不追加 `Instance`、不修改段头。
    /// `ponytail:` 每次调用重扫整段；服务接线时若成为热点再保留长生命周期实例。
    pub fn attach(bytes: &'a mut [u8]) -> Result<Self, RequestError> {
        let Restored {
            entries,
            acknowledged,
            writer,
            previous_epoch: instance_epoch,
        } = Self::restore(bytes)?;
        Ok(Self {
            writer,
            entries,
            acknowledged,
            instance_epoch,
        })
    }

    fn restore(bytes: &'a mut [u8]) -> Result<Restored<'a>, RequestError> {
        let mut entries = [None; MAX_TRACKED_REQUESTS];
        let mut acknowledged = [(0u64, 0u64); MAX_ACKNOWLEDGED_CLIENTS];
        let mut last_epoch = 0u32;
        let mut failure: Option<RequestError> = None;
        let scan = scan_segment(bytes, |record| {
            if let WalPayload::Ack {
                client_cookie,
                next_seq,
            } = record.payload
            {
                return match record_ack(&mut acknowledged, client_cookie, next_seq) {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        failure = Some(error);
                        Err(WalError::CorruptTail)
                    }
                };
            }
            if matches!(record.payload, WalPayload::Instance { .. }) {
                last_epoch = last_epoch.max(record.instance_epoch);
            }
            match apply_record(&mut entries, &record) {
                Ok(()) => Ok(()),
                Err(error) => {
                    failure = Some(error);
                    Err(WalError::CorruptTail)
                }
            }
        });
        if let Some(error) = failure {
            return Err(error);
        }
        let (header, _) = scan?;
        // 已确认序号在重开后仍按 `Retired` 处理：从内存表移除，查询返回 NotFound。
        // 若段中同一 cookie 的已确认序号仍有未结算（仅 Admit/Effect）记录，说明
        // 确认先于结算落段，段状态自相矛盾，fail-closed。
        for slot in entries.iter_mut() {
            let Some(entry) = slot.as_ref() else {
                continue;
            };
            let retired =
                entry.id.client_seq < acknowledged_next(&acknowledged, entry.id.client_cookie);
            let state = entry.state;
            if !retired {
                continue;
            }
            match state {
                RequestState::Complete { .. } | RequestState::Unknown { .. } => *slot = None,
                RequestState::Admitted | RequestState::EffectPending => {
                    return Err(RequestError::Corrupt);
                }
            }
        }
        let writer = WalWriter::open(bytes)?;
        let previous_epoch = if last_epoch == 0 {
            header.instance_epoch
        } else {
            last_epoch
        };
        Ok(Restored {
            entries,
            acknowledged,
            writer,
            previous_epoch,
        })
    }

    pub fn instance_epoch(&self) -> u32 {
        self.instance_epoch
    }

    /// 某客户端 cookie 的下一可用序号（已受理最大序号 + 1，至少为确认水位）。
    ///
    /// 重连时服务把该水位返回给客户端，客户端从水位续发，禁止把序号重置为 1
    /// 复用同一 cookie。`u64::MAX` 表示序号耗尽，必须换新客户端实例。
    pub fn watermark(&self, client_cookie: u64) -> u64 {
        self.entries
            .iter()
            .flatten()
            .filter(|entry| entry.id.client_cookie == client_cookie)
            .map(|entry| entry.id.client_seq)
            .max()
            .map_or(1, |seq| seq.saturating_add(1))
            .max(self.acknowledged_for(client_cookie))
    }

    /// 客户端确认序号 `< next_seq` 的请求已完成且不再查询/重试。
    ///
    /// 只回收该 cookie 下已 `Complete`/`Unknown` 的表项；若水位内仍有未结算
    /// 请求则整体拒绝（`BadState`），不部分回收。水位单调、按 cookie 独立，并在
    /// 改动内存前追加一条 `Ack` 记录持久化；重开时由该记录重建。
    pub fn acknowledge(
        &mut self,
        client_cookie: u64,
        next_seq: u64,
    ) -> Result<usize, RequestError> {
        if client_cookie == 0 {
            return Err(RequestError::BadState);
        }
        let current = self.acknowledged_for(client_cookie);
        if next_seq < current {
            return Err(RequestError::Conflict);
        }
        if next_seq == current {
            return Ok(0);
        }
        for entry in self.entries.iter().flatten() {
            if entry.id.client_cookie == client_cookie
                && entry.id.client_seq < next_seq
                && !matches!(
                    entry.state,
                    RequestState::Complete { .. } | RequestState::Unknown { .. }
                )
            {
                return Err(RequestError::BadState);
            }
        }
        let slot = match self
            .acknowledged
            .iter()
            .position(|(cookie, _)| *cookie == client_cookie)
        {
            Some(slot) => slot,
            None => self
                .acknowledged
                .iter()
                .position(|(cookie, _)| *cookie == 0)
                .ok_or(RequestError::TableFull)?,
        };
        // 先落段再改内存：崩溃在记录之后意味着更高的确认水位仍生效；追加失败
        // 则不回收任何表项。
        self.writer.append(
            self.instance_epoch,
            0,
            WalPayload::Ack {
                client_cookie,
                next_seq,
            },
        )?;
        self.acknowledged[slot] = (client_cookie, next_seq);
        let mut removed = 0;
        for entry in &mut self.entries {
            if entry.as_ref().is_some_and(|entry| {
                entry.id.client_cookie == client_cookie && entry.id.client_seq < next_seq
            }) {
                *entry = None;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// 客户端已确认的下一序号；未确认时为 1。
    pub fn acknowledged(&self, client_cookie: u64) -> u64 {
        self.acknowledged_for(client_cookie)
    }

    /// 把当前仍在表中的请求压缩到 `target` 新段；已回收（不在表中）的记录丢弃。
    ///
    /// `target` 是独立缓冲，源段不变；容量不足时返回错误，`target` 可能只写了部分，
    /// 调用方不得把它当作有效段。成功返回的新日志沿用当前实例代次，并保留各条
    /// 结果原有的写入代次；当前确认水位以 `Ack` 记录写入目标段，目标段重开后
    /// 已确认旧序号仍是 `Retired`/`NotFound`。
    pub fn compact_into<'b>(&self, target: &'b mut [u8]) -> Result<RequestLog<'b>, RequestError> {
        let source_header = super::parse_segment_header(self.writer.bytes())?;
        let header = SegmentHeader {
            service_name: source_header.service_name,
            instance_epoch: self.instance_epoch,
            segment_bytes: target.len() as u32,
        };
        let mut new = RequestLog::create(target, header, self.instance_epoch)?;
        let mut failure: Option<RequestError> = None;
        let scan = scan_segment(self.writer.bytes(), |record| {
            let result = match record.payload {
                WalPayload::Instance { .. } => Ok(()),
                WalPayload::Admit { request, .. }
                | WalPayload::Effect { request, .. }
                | WalPayload::Result { request, .. }
                    if self.tracks(request) =>
                {
                    // 压实只重排段内序号，不把旧结果改记为当前实例。
                    new.writer
                        .append(record.instance_epoch, record.flags, record.payload)
                        .map_err(RequestError::Wal)
                        .and_then(|_| apply_record(&mut new.entries, &record))
                }
                _ => Ok(()),
            };
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    failure = Some(error);
                    Err(WalError::CorruptTail)
                }
            }
        });
        if let Some(error) = failure {
            return Err(error);
        }
        scan?;
        // 把确认水位写进目标段：目标段重开后，已确认旧序号仍是 `Retired`/`NotFound`。
        for &(client_cookie, next_seq) in &self.acknowledged {
            if client_cookie != 0 && next_seq > 1 {
                new.writer.append(
                    new.instance_epoch,
                    0,
                    WalPayload::Ack {
                        client_cookie,
                        next_seq,
                    },
                )?;
            }
        }
        // 压实仍在同一服务实例内，已确认身份不能重新变成新请求。
        new.acknowledged = self.acknowledged;
        Ok(new)
    }

    fn tracks(&self, id: ClientRequestId) -> bool {
        self.find(id).is_some()
    }

    fn acknowledged_for(&self, client_cookie: u64) -> u64 {
        if client_cookie == 0 {
            return 1;
        }
        self.acknowledged
            .iter()
            .find(|(cookie, _)| *cookie == client_cookie)
            .map(|(_, next)| *next)
            .unwrap_or(1)
    }

    pub fn used(&self) -> usize {
        self.writer.used()
    }

    /// 当前段的声明容量；服务据此在接近满时先压实。
    pub fn capacity(&self) -> usize {
        self.writer.capacity()
    }

    /// 段缓冲只读视图（含段头）；供压实发布前重扫校验。
    pub fn segment_bytes(&self) -> &[u8] {
        self.writer.bytes()
    }

    /// 登记一次请求。重复身份不写第二条 `Admit`，返回既有状态供调用方决定
    /// 回复既有结果、继续查询或拒绝第二次副作用。
    pub fn admit(
        &mut self,
        id: ClientRequestId,
        op: u16,
        flags: u16,
        arg_hash: u32,
    ) -> Result<AdmitOutcome, RequestError> {
        if id.client_seq < self.acknowledged_for(id.client_cookie) {
            return Err(RequestError::Retired);
        }
        if let Some(entry) = self.find(id) {
            if entry.op != op || entry.arg_hash != arg_hash {
                return Err(RequestError::Conflict);
            }
            return Ok(AdmitOutcome::Existing(entry.state));
        }
        let slot = self
            .entries
            .iter()
            .position(|entry| entry.is_none())
            .ok_or(RequestError::TableFull)?;
        self.writer.append(
            self.instance_epoch,
            0,
            WalPayload::Admit {
                request: id,
                op,
                flags,
                arg_hash,
            },
        )?;
        self.entries[slot] = Some(Entry {
            id,
            op,
            arg_hash,
            effect_hash: None,
            result_epoch: None,
            state: RequestState::Admitted,
        });
        Ok(AdmitOutcome::New)
    }

    /// 先写 `Effect` 再执行副作用。同 id 同内容的重放幂等成功；不同内容或
    /// 已完成请求拒绝。
    pub fn effect(&mut self, id: ClientRequestId, bytes: &[u8]) -> Result<(), RequestError> {
        let effect_hash = crc32c(bytes);
        let slot = self.slot(id).ok_or(RequestError::BadState)?;
        let entry = self.entries[slot].as_ref().ok_or(RequestError::BadState)?;
        match entry.state {
            RequestState::Admitted => {}
            RequestState::EffectPending => {
                return if entry.effect_hash == Some(effect_hash) {
                    Ok(())
                } else {
                    Err(RequestError::Conflict)
                };
            }
            RequestState::Complete { .. } | RequestState::Unknown { .. } => {
                return Err(RequestError::Conflict);
            }
        }
        self.writer.append(
            self.instance_epoch,
            0,
            WalPayload::Effect {
                request: id,
                effect_hash,
                bytes,
            },
        )?;
        let entry = self.entries[slot].as_mut().ok_or(RequestError::BadState)?;
        entry.effect_hash = Some(effect_hash);
        entry.state = RequestState::EffectPending;
        Ok(())
    }

    /// 副作用完成后记录结果；重复提交只允许在既有状态一致时命中。
    ///
    /// 回复丢失后的客户端重试应先经 [`Self::admit`]/[`Self::query`] 取回既有
    /// 结果，而不是再次调用本方法。
    pub fn complete(
        &mut self,
        id: ClientRequestId,
        status: i32,
        bytes: &[u8],
    ) -> Result<(), RequestError> {
        let result_hash = crc32c(bytes);
        let slot = self.slot(id).ok_or(RequestError::BadState)?;
        let entry = self.entries[slot].as_ref().ok_or(RequestError::BadState)?;
        match entry.state {
            RequestState::Admitted | RequestState::EffectPending => {}
            RequestState::Complete { .. } | RequestState::Unknown { .. } => {
                return Err(RequestError::Conflict);
            }
        }
        self.writer.append(
            self.instance_epoch,
            0,
            WalPayload::Result {
                request: id,
                status,
                result_hash,
                bytes,
            },
        )?;
        let entry = self.entries[slot].as_mut().ok_or(RequestError::BadState)?;
        entry.state = RequestState::Complete { status };
        entry.result_epoch = Some(self.instance_epoch);
        Ok(())
    }

    /// 副作用是否发生无法证明时显式记录 `Unknown`，不得静默重放。
    pub fn unknown(&mut self, id: ClientRequestId, status: i32) -> Result<(), RequestError> {
        let slot = self.slot(id).ok_or(RequestError::BadState)?;
        let entry = self.entries[slot].as_ref().ok_or(RequestError::BadState)?;
        match entry.state {
            // 副作用记录之前崩溃的请求可以安全重放，不进入 Unknown。
            RequestState::EffectPending => {}
            RequestState::Admitted => return Err(RequestError::BadState),
            RequestState::Complete { .. } | RequestState::Unknown { .. } => {
                return Err(RequestError::Conflict);
            }
        }
        self.writer.append(
            self.instance_epoch,
            FLAG_UNKNOWN,
            WalPayload::Result {
                request: id,
                status,
                result_hash: 0,
                bytes: &[],
            },
        )?;
        let entry = self.entries[slot].as_mut().ok_or(RequestError::BadState)?;
        entry.state = RequestState::Unknown { status };
        entry.result_epoch = Some(self.instance_epoch);
        Ok(())
    }

    pub fn state(&self, id: ClientRequestId) -> Option<RequestState> {
        self.find(id).map(|entry| entry.state)
    }

    /// 结果记录所属的实例代次；只有与 [`Self::instance_epoch`] 相同才说明该
    /// 完成页来自当前实例、其服务内句柄仍可能有效。
    pub fn completed_epoch(&self, id: ClientRequestId) -> Option<u32> {
        self.find(id).and_then(|entry| entry.result_epoch)
    }

    /// 查询既有请求；结果负载直接从段中借用，不复制到请求表。
    pub fn query(&self, id: ClientRequestId) -> Result<QueryResult<'_>, WalError> {
        let Some(state) = self.state(id) else {
            return Ok(QueryResult::NotFound);
        };
        match state {
            RequestState::Admitted => Ok(QueryResult::InProgress),
            RequestState::EffectPending => Ok(QueryResult::Unknown { status: None }),
            RequestState::Unknown { status } => Ok(QueryResult::Unknown {
                status: Some(status),
            }),
            RequestState::Complete {
                status: expected_status,
            } => {
                let mut found = None;
                scan_segment(self.writer.bytes(), |record| {
                    if record.flags & FLAG_UNKNOWN == 0
                        && let WalPayload::Result {
                            request,
                            status,
                            bytes: payload,
                            ..
                        } = record.payload
                        && request == id
                        && status == expected_status
                    {
                        found = Some((status, payload));
                    }
                    Ok(())
                })?;
                match found {
                    Some((status, payload)) => Ok(QueryResult::Complete { status, payload }),
                    None => Err(WalError::CorruptTail),
                }
            }
        }
    }

    fn find(&self, id: ClientRequestId) -> Option<&Entry> {
        self.entries.iter().flatten().find(|entry| entry.id == id)
    }

    fn slot(&self, id: ClientRequestId) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|entry| entry.id == id))
    }
}

fn apply_record(
    entries: &mut [Option<Entry>; MAX_TRACKED_REQUESTS],
    record: &RecordRef<'_>,
) -> Result<(), RequestError> {
    match record.payload {
        WalPayload::Instance { .. } => Ok(()),
        WalPayload::Admit {
            request,
            op,
            arg_hash,
            ..
        } => {
            if let Some(entry) = entries.iter().flatten().find(|entry| entry.id == request) {
                return if entry.op == op && entry.arg_hash == arg_hash {
                    Ok(())
                } else {
                    Err(RequestError::Conflict)
                };
            }
            let slot = entries
                .iter()
                .position(|entry| entry.is_none())
                .ok_or(RequestError::TableFull)?;
            entries[slot] = Some(Entry {
                id: request,
                op,
                arg_hash,
                effect_hash: None,
                result_epoch: None,
                state: RequestState::Admitted,
            });
            Ok(())
        }
        WalPayload::Effect {
            request,
            effect_hash,
            ..
        } => {
            let entry = entries
                .iter_mut()
                .flatten()
                .find(|entry| entry.id == request)
                .ok_or(RequestError::Corrupt)?;
            match entry.state {
                RequestState::Admitted | RequestState::EffectPending => {
                    entry.effect_hash = Some(effect_hash);
                    entry.state = RequestState::EffectPending;
                }
                RequestState::Complete { .. } | RequestState::Unknown { .. } => {}
            }
            Ok(())
        }
        WalPayload::Result {
            request, status, ..
        } => {
            let entry = entries
                .iter_mut()
                .flatten()
                .find(|entry| entry.id == request)
                .ok_or(RequestError::Corrupt)?;
            entry.state = if record.flags & FLAG_UNKNOWN != 0 {
                RequestState::Unknown { status }
            } else {
                RequestState::Complete { status }
            };
            entry.result_epoch = Some(record.instance_epoch);
            Ok(())
        }
        // 确认记录由 [`RequestLog::restore`] 单独并入水位表，不改变请求状态。
        WalPayload::Ack { .. } => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    fn id(seq: u64) -> ClientRequestId {
        ClientRequestId {
            client_cookie: (9u64 << 32) | 2,
            client_seq: seq,
        }
    }

    fn header() -> SegmentHeader {
        SegmentHeader {
            service_name: 0x5150,
            instance_epoch: 1,
            segment_bytes: 4096,
        }
    }

    #[test]
    fn reopened_log_dedupes_and_returns_the_recorded_result() {
        let mut bytes = vec![0u8; 4096];
        {
            let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
            assert_eq!(log.admit(id(1), 7, 0, 0xaa).unwrap(), AdmitOutcome::New);
            log.effect(id(1), b"write").unwrap();
            log.complete(id(1), 0, b"done").unwrap();
        }
        let mut log = RequestLog::open(&mut bytes, 2).unwrap();
        assert_eq!(
            log.admit(id(1), 7, 0, 0xaa).unwrap(),
            AdmitOutcome::Existing(RequestState::Complete { status: 0 })
        );
        assert_eq!(
            log.query(id(1)).unwrap(),
            QueryResult::Complete {
                status: 0,
                payload: b"done"
            }
        );
        assert_eq!(
            log.admit(id(1), 8, 0, 0xaa).unwrap_err(),
            RequestError::Conflict
        );
        assert_eq!(log.instance_epoch(), 2);
        assert_eq!(
            super::super::parse_segment_header(log.writer.bytes())
                .unwrap()
                .instance_epoch,
            2,
            "成功重开必须把段头代次推进到当前实例"
        );
    }

    #[test]
    fn reopen_never_reuses_a_published_instance_epoch() {
        let mut bytes = vec![0u8; 4096];
        {
            let mut log = RequestLog::create(&mut bytes, header(), 5).unwrap();
            log.admit(id(1), 7, 0, 1).unwrap();
        }
        // 服务挂载计数器请求 1；WAL 已发布 5，必须提升到 6。
        let log = RequestLog::open(&mut bytes, 1).unwrap();
        assert_eq!(log.instance_epoch(), 6);
        assert_eq!(
            super::super::parse_segment_header(log.writer.bytes())
                .unwrap()
                .instance_epoch,
            6
        );
    }

    #[test]
    fn effect_without_result_reopens_as_unknown_and_can_be_settled() {
        let mut bytes = vec![0u8; 4096];
        {
            let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
            log.admit(id(2), 7, 0, 1).unwrap();
            log.effect(id(2), b"payload").unwrap();
        }
        let mut log = RequestLog::open(&mut bytes, 2).unwrap();
        assert_eq!(
            log.query(id(2)).unwrap(),
            QueryResult::Unknown { status: None }
        );
        // 同一副作用幂等重放，然后结算结果。
        log.effect(id(2), b"payload").unwrap();
        log.complete(id(2), 5, b"ok").unwrap();
        assert_eq!(
            log.query(id(2)).unwrap(),
            QueryResult::Complete {
                status: 5,
                payload: b"ok"
            }
        );
    }

    #[test]
    fn corrupted_result_tail_reverts_to_the_last_committed_state() {
        let mut bytes = vec![0u8; 4096];
        let result_end;
        {
            let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
            log.admit(id(3), 7, 0, 2).unwrap();
            log.effect(id(3), b"data").unwrap();
            log.complete(id(3), 0, b"result-payload").unwrap();
            result_end = log.used();
        }
        // 令尾部 Result 记录的校验失败；其后未写区为零，按尾部丢弃。
        bytes[result_end - 1] ^= 0xff;
        let log = RequestLog::open(&mut bytes, 2).unwrap();
        assert_eq!(
            log.state(id(3)),
            Some(RequestState::EffectPending),
            "尾部未提交的 Result 必须整体丢弃"
        );
        assert_eq!(
            log.query(id(3)).unwrap(),
            QueryResult::Unknown { status: None }
        );
    }

    #[test]
    fn duplicate_admit_and_full_table_do_not_append_records() {
        let mut bytes = vec![0u8; 4096];
        let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
        assert_eq!(log.admit(id(5), 1, 0, 0).unwrap(), AdmitOutcome::New);
        let used = log.used();
        assert_eq!(
            log.admit(id(5), 1, 0, 0).unwrap(),
            AdmitOutcome::Existing(RequestState::Admitted)
        );
        assert_eq!(log.used(), used, "重复受理不得追加记录");
        for seq in 0..MAX_TRACKED_REQUESTS as u64 - 1 {
            assert_eq!(
                log.admit(id(100 + seq), 1, 0, 0).unwrap(),
                AdmitOutcome::New
            );
        }
        let used = log.used();
        assert_eq!(
            log.admit(id(999), 1, 0, 0).unwrap_err(),
            RequestError::TableFull
        );
        assert_eq!(log.used(), used, "表满不得留下部分记录");
        assert_eq!(log.state(id(999)), None);
    }

    #[test]
    fn unknown_requires_an_effect_record() {
        let mut bytes = vec![0u8; 4096];
        let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
        log.admit(id(6), 1, 0, 0).unwrap();
        let used = log.used();
        assert_eq!(log.unknown(id(6), 5).unwrap_err(), RequestError::BadState);
        assert_eq!(log.used(), used);
        log.effect(id(6), b"x").unwrap();
        log.unknown(id(6), 5).unwrap();
        assert_eq!(
            log.query(id(6)).unwrap(),
            QueryResult::Unknown { status: Some(5) }
        );
    }

    #[test]
    fn attach_rebuilds_without_publishing_or_moving_the_header() {
        let mut bytes = vec![0u8; 4096];
        {
            let mut log = RequestLog::create(&mut bytes, header(), 4).unwrap();
            log.admit(id(1), 7, 0, 1).unwrap();
            log.complete(id(1), 0, b"ok").unwrap();
        }
        let used;
        {
            let mut log = RequestLog::attach(&mut bytes).unwrap();
            assert_eq!(log.instance_epoch(), 4);
            assert_eq!(
                super::super::parse_segment_header(log.writer.bytes())
                    .unwrap()
                    .instance_epoch,
                4
            );
            assert_eq!(log.state(id(1)), Some(RequestState::Complete { status: 0 }));
            used = log.used();
            log.admit(id(2), 7, 0, 2).unwrap();
        }

        let log = RequestLog::attach(&mut bytes).unwrap();
        assert_eq!(log.used(), used + 56, "attach 本身不得写记录");
        assert_eq!(
            super::super::parse_segment_header(log.writer.bytes())
                .unwrap()
                .instance_epoch,
            4,
            "attach 不得发布新实例"
        );
        let mut epoch = None;
        super::super::scan_segment(&bytes, |record| {
            if let super::WalPayload::Admit { request, .. } = record.payload
                && request == id(2)
            {
                epoch = Some(record.instance_epoch);
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(epoch, Some(4), "attach 写出的记录沿用段头实例代次");
    }

    #[test]
    fn watermark_tracks_the_highest_sequence_per_client_cookie() {
        let mut bytes = vec![0u8; 4096];
        let request = |cookie: u64, seq: u64| ClientRequestId {
            client_cookie: cookie,
            client_seq: seq,
        };
        {
            let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
            log.admit(request(0xaa, 1), 1, 0, 0).unwrap();
            log.admit(request(0xaa, 3), 1, 0, 0).unwrap();
            log.admit(request(0xbb, 2), 1, 0, 0).unwrap();
            log.admit(request(0xcc, u64::MAX), 1, 0, 0).unwrap();
            assert_eq!(log.watermark(0xaa), 4);
            assert_eq!(log.watermark(0xbb), 3);
            assert_eq!(log.watermark(0xdd), 1, "未知客户端从 1 开始");
            assert_eq!(
                log.watermark(0xcc),
                u64::MAX,
                "序号耗尽必须饱和，不得回绕到 1"
            );
        }

        let log = RequestLog::attach(&mut bytes).unwrap();
        assert_eq!(log.watermark(0xaa), 4, "重开必须恢复水位");
        assert_eq!(log.watermark(0xbb), 3);
    }

    #[test]
    fn watermark_does_not_rewind_after_acknowledging_every_request() {
        let mut bytes = vec![0u8; 4096];
        let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
        log.admit(id(10), 7, 0, 10).unwrap();
        log.complete(id(10), 0, b"done").unwrap();
        log.acknowledge(id(10).client_cookie, 11).unwrap();
        assert_eq!(log.watermark(id(10).client_cookie), 11);
        assert_eq!(log.watermark(42), 1);
    }

    #[test]
    fn compaction_keeps_same_instance_acknowledgements_and_rejects_replay() {
        let mut source = vec![0u8; 4096];
        let mut log = RequestLog::create(&mut source, header(), 1).unwrap();
        log.admit(id(1), 7, 0, 1).unwrap();
        log.complete(id(1), 0, b"done").unwrap();
        log.acknowledge(id(1).client_cookie, 2).unwrap();
        log.acknowledge(42, 5).unwrap();
        let mut target = vec![0u8; 4096];
        let mut compacted = log.compact_into(&mut target).unwrap();
        assert_eq!(compacted.acknowledged(id(1).client_cookie), 2);
        assert_eq!(compacted.acknowledged(42), 5);
        assert_eq!(compacted.admit(id(1), 7, 0, 1), Err(RequestError::Retired));
        assert_eq!(compacted.watermark(id(1).client_cookie), 2);
    }

    #[test]
    fn acknowledge_retires_completed_entries_and_rejects_reuse() {
        let mut bytes = vec![0u8; 4096];
        let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
        let cookie = id(1).client_cookie;
        log.admit(id(1), 7, 0, 1).unwrap();
        log.complete(id(1), 0, b"a").unwrap();
        log.admit(id(2), 7, 0, 2).unwrap();
        log.complete(id(2), 0, b"b").unwrap();
        assert_eq!(log.acknowledge(cookie, 3).unwrap(), 2);
        assert_eq!(log.acknowledged(cookie), 3);
        assert_eq!(log.state(id(1)), None);
        assert_eq!(log.state(id(2)), None);
        assert_eq!(
            log.admit(id(1), 7, 0, 1).unwrap_err(),
            RequestError::Retired
        );
        assert_eq!(log.admit(id(3), 7, 0, 3).unwrap(), AdmitOutcome::New);
    }

    #[test]
    fn acknowledge_refuses_to_retire_unresolved_requests_atomically() {
        let mut bytes = vec![0u8; 4096];
        let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
        let cookie = id(1).client_cookie;
        log.admit(id(1), 7, 0, 1).unwrap();
        log.complete(id(1), 0, b"a").unwrap();
        log.admit(id(2), 7, 0, 2).unwrap();
        let used = log.used();
        assert_eq!(
            log.acknowledge(cookie, 3).unwrap_err(),
            RequestError::BadState
        );
        assert_eq!(log.acknowledged(cookie), 1);
        assert_eq!(
            log.state(id(1)),
            Some(RequestState::Complete { status: 0 }),
            "失败不得部分回收"
        );
        assert_eq!(log.state(id(2)), Some(RequestState::Admitted));
        assert_eq!(log.used(), used);
    }

    #[test]
    fn acknowledge_is_monotonic_and_scoped_per_cookie() {
        let mut bytes = vec![0u8; 4096];
        let mut log = RequestLog::create(&mut bytes, header(), 1).unwrap();
        let cookie = id(1).client_cookie;
        log.admit(id(1), 7, 0, 1).unwrap();
        log.complete(id(1), 0, b"a").unwrap();
        assert_eq!(log.acknowledge(cookie, 2).unwrap(), 1);
        assert_eq!(
            log.acknowledge(cookie, 1).unwrap_err(),
            RequestError::Conflict
        );
        let other = ClientRequestId {
            client_cookie: cookie + 1,
            client_seq: 1,
        };
        assert_eq!(log.acknowledge(other.client_cookie, 5).unwrap(), 0);
        assert_eq!(log.acknowledged(other.client_cookie), 5);
        assert_eq!(
            log.admit(other, 7, 0, 9).unwrap_err(),
            RequestError::Retired
        );
        let fresh = ClientRequestId {
            client_cookie: cookie + 2,
            client_seq: 1,
        };
        assert_eq!(log.admit(fresh, 7, 0, 9).unwrap(), AdmitOutcome::New);
    }

    #[test]
    fn compaction_drops_acknowledged_records_and_keeps_the_rest() {
        let mut source = vec![0u8; 16384];
        let mut log = RequestLog::create(&mut source, header(), 1).unwrap();
        let cookie = id(1).client_cookie;
        log.admit(id(1), 7, 0, 1).unwrap();
        log.complete(id(1), 0, b"one").unwrap();
        log.admit(id(2), 7, 0, 2).unwrap();
        log.complete(id(2), 0, b"two").unwrap();
        log.admit(id(3), 7, 0, 3).unwrap();
        log.acknowledge(cookie, 2).unwrap();

        let mut target = vec![0u8; 16384];
        let compacted = log.compact_into(&mut target).unwrap();
        assert_eq!(compacted.state(id(1)), None, "已确认记录被丢弃");
        assert_eq!(
            compacted.state(id(2)),
            Some(RequestState::Complete { status: 0 })
        );
        assert_eq!(
            compacted.query(id(2)).unwrap(),
            QueryResult::Complete {
                status: 0,
                payload: b"two"
            }
        );
        assert_eq!(compacted.state(id(3)), Some(RequestState::Admitted));
        assert!(compacted.used() < log.used());
    }

    #[test]
    fn compaction_preserves_effect_pending_and_allows_settlement() {
        let mut source = vec![0u8; 16384];
        let mut log = RequestLog::create(&mut source, header(), 1).unwrap();
        log.admit(id(4), 7, 0, 4).unwrap();
        log.effect(id(4), b"effect").unwrap();
        let mut target = vec![0u8; 16384];
        let mut compacted = log.compact_into(&mut target).unwrap();
        assert_eq!(compacted.state(id(4)), Some(RequestState::EffectPending));
        assert_eq!(
            compacted.query(id(4)).unwrap(),
            QueryResult::Unknown { status: None }
        );
        compacted.effect(id(4), b"effect").unwrap();
        compacted.complete(id(4), 0, b"ok").unwrap();
        assert_eq!(
            compacted.query(id(4)).unwrap(),
            QueryResult::Complete {
                status: 0,
                payload: b"ok"
            }
        );
    }

    #[test]
    fn compaction_to_a_small_target_fails_without_touching_the_source() {
        let mut source = vec![0u8; 16384];
        let mut log = RequestLog::create(&mut source, header(), 1).unwrap();
        log.admit(id(5), 7, 0, 5).unwrap();
        log.complete(id(5), 0, b"value").unwrap();
        let used = log.used();
        let mut target = vec![0u8; 150];
        let error = match log.compact_into(&mut target) {
            Ok(_) => panic!("small target must fail"),
            Err(error) => error,
        };
        assert_eq!(error, RequestError::Wal(WalError::Full));
        assert_eq!(log.used(), used);
        assert_eq!(
            log.query(id(5)).unwrap(),
            QueryResult::Complete {
                status: 0,
                payload: b"value"
            }
        );
    }

    #[test]
    fn unadmitted_effect_is_reported_as_corruption() {
        let mut bytes = vec![0u8; 512];
        {
            let mut writer = WalWriter::format(
                &mut bytes,
                SegmentHeader {
                    service_name: 0x5150,
                    instance_epoch: 1,
                    segment_bytes: 512,
                },
            )
            .unwrap();
            writer
                .append(
                    1,
                    0,
                    WalPayload::Effect {
                        request: id(4),
                        effect_hash: crc32c(b"x"),
                        bytes: b"x",
                    },
                )
                .unwrap();
        }
        let error = match RequestLog::open(&mut bytes, 2) {
            Ok(_) => panic!("unadmitted Effect must fail closed"),
            Err(error) => error,
        };
        assert_eq!(error, RequestError::Corrupt);
    }

    #[test]
    fn crash_windows_have_distinct_outcomes_and_duplicate_completion_appends_nothing() {
        // 提交前退出：未受理请求重开后 NotFound，可安全以同一 id 首次执行。
        let mut before = vec![0u8; 4096];
        {
            let _log = RequestLog::create(&mut before, header(), 1).unwrap();
        }
        let mut log = RequestLog::open(&mut before, 2).unwrap();
        assert_eq!(log.query(id(1)).unwrap(), QueryResult::NotFound);
        assert_eq!(log.admit(id(1), 7, 0, 0x11).unwrap(), AdmitOutcome::New);
        assert_eq!(log.state(id(1)), Some(RequestState::Admitted));

        // 受理后副作用前退出：InProgress，重开后可执行一次。
        let mut admitted = vec![0u8; 4096];
        {
            let mut log = RequestLog::create(&mut admitted, header(), 1).unwrap();
            log.admit(id(2), 7, 0, 0x22).unwrap();
        }
        let mut log = RequestLog::open(&mut admitted, 2).unwrap();
        assert_eq!(log.query(id(2)).unwrap(), QueryResult::InProgress);
        log.effect(id(2), b"write").unwrap();

        // 副作用已提交、结果未落盘退出：Unknown，不得伪造成功。
        let mut effect = vec![0u8; 4096];
        {
            let mut log = RequestLog::create(&mut effect, header(), 1).unwrap();
            log.admit(id(3), 7, 0, 0x33).unwrap();
            log.effect(id(3), b"write").unwrap();
        }
        let mut log = RequestLog::open(&mut effect, 2).unwrap();
        assert_eq!(
            log.query(id(3)).unwrap(),
            QueryResult::Unknown { status: None }
        );
        log.unknown(id(3), 5).unwrap();
        assert_eq!(
            log.query(id(3)).unwrap(),
            QueryResult::Unknown { status: Some(5) }
        );

        // 结果已记录、回复丢失：只返回既有结果一次；重复完成被拒绝且不追加记录。
        let mut result = vec![0u8; 4096];
        let used;
        let completed_epoch;
        {
            let mut log = RequestLog::create(&mut result, header(), 1).unwrap();
            log.admit(id(4), 7, 0, 0x44).unwrap();
            log.effect(id(4), b"write").unwrap();
            log.complete(id(4), 0, b"done").unwrap();
            used = log.used();
            completed_epoch = log.completed_epoch(id(4));
        }
        let mut log = RequestLog::open(&mut result, 2).unwrap();
        assert_eq!(
            log.query(id(4)).unwrap(),
            QueryResult::Complete {
                status: 0,
                payload: b"done"
            }
        );
        assert_eq!(
            log.admit(id(4), 7, 0, 0x44).unwrap(),
            AdmitOutcome::Existing(RequestState::Complete { status: 0 })
        );
        let used_after_reopen = log.used();
        assert_eq!(
            log.complete(id(4), 0, b"done").unwrap_err(),
            RequestError::Conflict
        );
        assert_eq!(
            log.used(),
            used_after_reopen,
            "duplicate completion must not append a second Result record"
        );
        assert_eq!(completed_epoch, Some(1));
        assert_eq!(
            log.completed_epoch(id(4)),
            Some(1),
            "old result keeps its epoch"
        );
        assert!(used > 0 && used_after_reopen > used);
        // 旧结果在新实例仍只返回既有结果；不产生第二次执行。
        assert_eq!(log.instance_epoch(), 2);
    }
}
