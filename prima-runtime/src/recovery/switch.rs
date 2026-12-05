//! DG-5：两段 WAL 的原子切换与崩溃安全提交点（host 模型）。
//!
//! 压实写入**目标段**后，只有目标段完整落盘并通过重扫校验，才发布控制块把
//! 活动槽切到目标。控制块是**两个 16 B 银行**：每次发布只写“非最新”的那个银行，
//! 另一个银行保留上一次已提交状态。因此：
//!
//! - 写新银行撕裂时，读者仍能读到上一次已提交银行 → 回到旧活动槽，而不是硬编码
//!   槽 0（那可能是刚被压实格式化的半写目标）；
//! - 两个银行都不可读且非全零时 fail-closed，不猜活动槽；
//! - 全零表示从未切换，退回槽 0。
//!
//! 代次在发布时强制严格递增。旧段不被擦除，保留到新段被证明可读；物理销毁与
//! 跨整机持久化不在本片范围（7-F/FS-R3）。崩溃窗口由调用方丢弃内存后重读模拟。

use super::{
    RequestError, RequestLog, VERSION, WalError, crc32c, get_u16, get_u32, put_u16, put_u32,
    scan_segment,
};

/// 控制银行 magic：ASCII `PWSW`。
pub const SWITCH_MAGIC: u32 = u32::from_le_bytes(*b"PWSW");
/// 单个控制银行字节数。
pub const SWITCH_BANK_BYTES: usize = 16;
/// 控制银行数：一个提交、一个保留上一已提交状态。
pub const SWITCH_BANKS: usize = 2;
/// 控制块总字节数。
pub const SWITCH_BYTES: usize = SWITCH_BANK_BYTES * SWITCH_BANKS;

/// 已提交的段切换控制：活动槽、上一已提交槽与单调代次。
///
/// 代次在发布时强制严格递增；读取本身是无状态的，不消费代次。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchControl {
    pub active: u8,
    pub previous: u8,
    pub generation: u32,
}

/// 单个银行的编解码；`out` 至少 [`SWITCH_BANK_BYTES`]。
fn write_bank(control: &SwitchControl, out: &mut [u8]) -> Result<(), WalError> {
    if control.active > 1
        || control.previous > 1
        || control.active == control.previous
        || control.generation == 0
    {
        return Err(WalError::BadHeader);
    }
    let block = &mut out[..SWITCH_BANK_BYTES];
    block.fill(0);
    put_u32(block, 0, SWITCH_MAGIC);
    put_u16(block, 4, VERSION);
    block[6] = control.active;
    block[7] = control.previous;
    put_u32(block, 8, control.generation);
    let checksum = crc32c(&block[..12]);
    put_u32(block, 12, checksum);
    Ok(())
}

/// 读取一个银行；全零银行视为“空”，其余无效形式返回 `None`。
fn read_bank(bytes: &[u8]) -> Option<SwitchControl> {
    if bytes.len() < SWITCH_BANK_BYTES {
        return None;
    }
    let block = &bytes[..SWITCH_BANK_BYTES];
    if block.iter().all(|byte| *byte == 0) {
        return None;
    }
    if get_u32(block, 0) != SWITCH_MAGIC || get_u16(block, 4) != VERSION {
        return None;
    }
    if crc32c(&block[..12]) != get_u32(block, 12) {
        return None;
    }
    let active = block[6];
    let previous = block[7];
    let generation = get_u32(block, 8);
    if active > 1 || previous > 1 || active == previous || generation == 0 {
        return None;
    }
    Some(SwitchControl {
        active,
        previous,
        generation,
    })
}

fn bank(bytes: &[u8], index: usize) -> Option<SwitchControl> {
    let start = index * SWITCH_BANK_BYTES;
    if start >= bytes.len() {
        return None;
    }
    read_bank(&bytes[start..])
}

/// 控制块读取结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlRead {
    /// 全零：从未完成过切换，使用回退槽。
    Empty,
    /// 最新有效银行。
    Valid(SwitchControl),
    /// 非零但无可读银行（或两个有效银行代次相同）：fail-closed。
    Torn,
}

/// 读取控制块，返回代次最新的有效银行。
pub fn read_control(bytes: &[u8]) -> ControlRead {
    let all_zero = |slice: &[u8]| slice.iter().all(|byte| *byte == 0);
    let first = bank(bytes, 0);
    let second = bank(bytes, 1);
    match (first, second) {
        (None, None) => {
            let available = &bytes[..bytes.len().min(SWITCH_BYTES)];
            if all_zero(available) {
                ControlRead::Empty
            } else {
                ControlRead::Torn
            }
        }
        (Some(control), None) | (None, Some(control)) => ControlRead::Valid(control),
        (Some(first), Some(second)) => match first.generation.cmp(&second.generation) {
            core::cmp::Ordering::Greater => ControlRead::Valid(first),
            core::cmp::Ordering::Less => ControlRead::Valid(second),
            core::cmp::Ordering::Equal => ControlRead::Torn,
        },
    }
}

/// 选择活动槽：有效控制块用其槽位；空退回 `fallback`；撕裂 fail-closed（`None`）。
pub fn choose_active(bytes: &[u8], fallback: u8) -> Option<u8> {
    match read_control(bytes) {
        ControlRead::Valid(control) => Some(control.active),
        ControlRead::Empty => Some(fallback),
        ControlRead::Torn => None,
    }
}

/// 返回最新有效银行的下标；仅在全零或单有效银行时给出写入目标。
fn next_bank(bytes: &[u8]) -> Option<usize> {
    let first = bank(bytes, 0);
    let second = bank(bytes, 1);
    match (first, second) {
        (None, None) => Some(0),
        (Some(_), None) => Some(1),
        (None, Some(_)) => Some(0),
        (Some(first), Some(second)) => match first.generation.cmp(&second.generation) {
            core::cmp::Ordering::Greater => Some(1),
            core::cmp::Ordering::Less => Some(0),
            core::cmp::Ordering::Equal => None,
        },
    }
}

/// 把 `source` 压实到 `target`，目标段通过重扫校验后再原子发布控制银行。
///
/// 失败时控制块保持原值，旧活动段继续可见；成功返回借用 `target` 的新日志。
/// 调用方负责保证 `active_slot` 确实是 `target` 所在的槽位。
///
/// 语义：
/// - 全零控制块：写银行 0，`previous = active_slot ^ 1`；
/// - 已有有效银行：要求 `generation` 严格大于最新代次，写**另一个**银行，
///   保留最新银行直到新银行完整写入；
/// - 非零但无可读银行（撕裂且无上一提交）：fail-closed，不发布。
pub fn compact_and_publish<'b>(
    source: &RequestLog<'_>,
    target: &'b mut [u8],
    control: &mut [u8; SWITCH_BYTES],
    active_slot: u8,
    generation: u32,
) -> Result<RequestLog<'b>, RequestError> {
    if active_slot > 1 {
        return Err(RequestError::Wal(WalError::BadHeader));
    }
    let state = read_control(&control[..]);
    let (target_bank, previous) = match state {
        ControlRead::Empty => (0usize, active_slot ^ 1),
        ControlRead::Valid(current) => {
            if generation <= current.generation {
                return Err(RequestError::Wal(WalError::BadSequence));
            }
            let slot = next_bank(&control[..]).ok_or(RequestError::Wal(WalError::BadHeader))?;
            (slot, current.active)
        }
        ControlRead::Torn => return Err(RequestError::Wal(WalError::BadHeader)),
    };
    let next = SwitchControl {
        active: active_slot,
        previous,
        generation,
    };
    // 先压实并校验目标段；任何一步失败都不发布控制银行。
    let compacted = source.compact_into(target)?;
    let (_, info) =
        scan_segment(compacted.segment_bytes(), |_| Ok(())).map_err(RequestError::Wal)?;
    if info.tail_truncated {
        return Err(RequestError::Wal(WalError::CorruptTail));
    }
    write_bank(&next, &mut control[target_bank * SWITCH_BANK_BYTES..])
        .map_err(RequestError::Wal)?;
    Ok(compacted)
}

/// 依据控制块从双段中选择活动段并**在同实例内**重建请求表。
///
/// 本函数调用 [`RequestLog::attach`]，不发布新实例 epoch；因此**不能**作为服务
/// 重启入口——重启必须经 `store_wal_open` → [`RequestLog::open`]（发布
/// `max(requested, previous+1)`），否则旧 `result_epoch` 会与新实例相等，旧 OPEN
/// 被误判为 `Duplicate` 而不是 `StaleHandle`。
///
/// 控制块为空时退回槽 0（调用方保证槽 0 是初始段）；有效时用其活动槽；撕裂且
/// 无上一已提交银行时 fail-closed，不静默回退旧段（回退会复活已确认身份）。
pub fn attach_active<'b>(
    segments: [&'b mut [u8]; 2],
    control: &[u8; SWITCH_BYTES],
) -> Result<RequestLog<'b>, RequestError> {
    let active = choose_active(control, 0).ok_or(RequestError::Wal(WalError::BadHeader))? as usize;
    let [first, second] = segments;
    let chosen = if active == 0 { first } else { second };
    RequestLog::attach(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn publish_bank(control: &mut [u8; SWITCH_BYTES], index: usize, value: SwitchControl) {
        write_bank(&value, &mut control[index * SWITCH_BANK_BYTES..]).unwrap();
    }

    #[test]
    fn newest_bank_wins_and_torn_newest_falls_back_to_previous() {
        let mut out = [0u8; SWITCH_BYTES];
        assert_eq!(read_control(&out), ControlRead::Empty);
        let first = SwitchControl {
            active: 1,
            previous: 0,
            generation: 1,
        };
        publish_bank(&mut out, 0, first);
        assert_eq!(read_control(&out), ControlRead::Valid(first));
        let second = SwitchControl {
            active: 0,
            previous: 1,
            generation: 2,
        };
        publish_bank(&mut out, 1, second);
        assert_eq!(read_control(&out), ControlRead::Valid(second));
        // 撕裂最新银行：退回上一已提交银行（槽 1），而不是硬编码槽 0。
        out[SWITCH_BANK_BYTES + 12] ^= 0x80;
        assert_eq!(read_control(&out), ControlRead::Valid(first));
        assert_eq!(choose_active(&out, 0), Some(1));
        // 两个银行都不可读：fail-closed。
        out[12] ^= 0x80;
        assert_eq!(read_control(&out), ControlRead::Torn);
        assert_eq!(choose_active(&out, 0), None);
    }

    #[test]
    fn zero_generation_same_slot_and_bad_slot_are_rejected() {
        let mut out = [0u8; SWITCH_BYTES];
        for bad in [
            SwitchControl {
                active: 0,
                previous: 1,
                generation: 0,
            },
            SwitchControl {
                active: 2,
                previous: 0,
                generation: 1,
            },
            SwitchControl {
                active: 1,
                previous: 1,
                generation: 1,
            },
        ] {
            assert_eq!(
                write_bank(&bad, &mut out[..SWITCH_BANK_BYTES]),
                Err(WalError::BadHeader)
            );
        }
    }

    #[test]
    fn equal_generations_across_banks_are_ambiguous() {
        let mut out = [0u8; SWITCH_BYTES];
        publish_bank(
            &mut out,
            0,
            SwitchControl {
                active: 0,
                previous: 1,
                generation: 3,
            },
        );
        publish_bank(
            &mut out,
            1,
            SwitchControl {
                active: 1,
                previous: 0,
                generation: 3,
            },
        );
        assert_eq!(read_control(&out), ControlRead::Torn);
        assert_eq!(choose_active(&out, 0), None);
    }
}
