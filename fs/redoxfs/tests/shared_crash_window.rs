#![cfg(feature = "host")]
//! DG-5：确认水位持久化、段切换与崩溃窗口的 host 反例。
//!
//! 本测试把 WAL 段字节当作“服务重启后可读”的持久状态：在受理、执行、结果记录、
//! 回复与确认各点前后丢弃 `RequestLog`（内存状态）并按同一段重开，模拟组件崩溃。
//! 存储后端（`Ram`）跨崩溃存活，代表外部副作用已提交；任何重试都不得产生第二次
//! 副作用，且 `Unknown`/`InProgress` 不得被伪报为 `Complete`。
//!
//! 触发反例（修复前失败）：
//! - 确认水位只存内存，`attach`/`open` 后旧序号重新变 `New`；
//! - 压实丢弃已确认记录后，目标段重开把旧 `ClientRequestId` 当新请求。
//!
//! 这些测试只覆盖 host 语义；服务接线、跨进程重启与整机断电不在本片范围。

use prima_runtime::bulk::{
    self, DIRFD_ROOT, HEADER_BYTES, OPEN_CREATE, OPEN_EXCLUSIVE, PAGE_BYTES, Request,
};
use prima_runtime::bulk_exec;
use prima_runtime::recovery::{
    AdmitOutcome, BULK_BATCH_OP, BatchError, BatchPhase, ClientRequestId, ControlRead, QueryResult,
    RecoveredBatch, RequestError, RequestLog, RequestState, SWITCH_BANK_BYTES, SWITCH_BYTES,
    SegmentHeader, SwitchControl, WalError, attach_active, choose_active, compact_and_publish,
    crc32c, decode_open_watermark, encode_open_watermark, execute_version_2,
    execute_version_2_with_checkpoint, read_control,
};
use prima_runtime::vfs::{self, OpenFiles, View};

use prima_redoxfs::test_support::{Ram, fixture};
fn store() -> Ram {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    ram.disk().writes.set(0);
    ram
}

const COOKIE: u64 = 7;

fn id(seq: u64) -> ClientRequestId {
    ClientRequestId {
        client_cookie: COOKIE,
        client_seq: seq,
    }
}

fn header(capacity: usize) -> SegmentHeader {
    SegmentHeader {
        service_name: 0x4447,
        instance_epoch: 1,
        segment_bytes: capacity as u32,
    }
}

fn create_log(bytes: &mut [u8], epoch: u32) -> RequestLog<'_> {
    RequestLog::create(bytes, header(bytes.len()), epoch).unwrap()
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

fn completion_status(page: &[u8]) -> u32 {
    let at = HEADER_BYTES + 24;
    u32::from_le_bytes(page[at..at + 4].try_into().unwrap())
}

fn path_exists(ram: &mut Ram, path: &[u8]) -> bool {
    vfs::resolve(ram, vfs::ROOT, path).is_ok()
}

/// 完整执行一个 bulk 批（受理→执行→记录结果），返回完成页与写入次数快照。
fn execute_once(
    log: &mut RequestLog<'_>,
    ram: &mut Ram,
    files: &mut OpenFiles<8>,
    sequence: u64,
    name: &[u8],
) -> ([u8; PAGE_BYTES], usize) {
    let mut page = create_page(sequence, name);
    let result = execute_version_2(
        log,
        files,
        ram,
        View::ROOT,
        COOKIE,
        sequence,
        &mut page,
        |_| 5,
    );
    assert_eq!(result, Ok(RecoveredBatch::Executed));
    let writes = ram.disk().writes.get();
    (page, writes)
}

// ---------------------------------------------------------------------------
// 确认水位持久化（修复前失败）
// ---------------------------------------------------------------------------

#[test]
fn attach_preserves_acknowledgement_and_retires_old_id() {
    let mut segment = vec![0u8; 16384];
    {
        let mut log = create_log(&mut segment, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
        log.complete(id(1), 0, b"done").unwrap();
        assert_eq!(log.acknowledge(COOKIE, 2).unwrap(), 1);
    }
    // 崩溃后仅凭段重建；确认水位必须仍在段中。
    let mut log = RequestLog::attach(&mut segment).unwrap();
    assert_eq!(log.acknowledged(COOKIE), 2, "确认水位必须跨 attach 保留");
    assert_eq!(
        log.admit(id(1), BULK_BATCH_OP, 0, 1),
        Err(RequestError::Retired),
        "已确认序号不得重新变 New"
    );
    assert_eq!(
        log.query(id(1)).unwrap(),
        QueryResult::NotFound,
        "已确认序号查询必须 NotFound，而不是旧 Complete"
    );
    assert!(log.watermark(COOKIE) >= 2, "续发水位不得低于已确认水位");
}

#[test]
fn open_preserves_acknowledgement_and_retires_old_id() {
    let mut segment = vec![0u8; 16384];
    {
        let mut log = create_log(&mut segment, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
        log.complete(id(1), 0, b"done").unwrap();
        log.acknowledge(COOKIE, 2).unwrap();
    }
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    assert_eq!(log.acknowledged(COOKIE), 2);
    assert_eq!(
        log.admit(id(1), BULK_BATCH_OP, 0, 1),
        Err(RequestError::Retired)
    );
    assert_eq!(log.query(id(1)).unwrap(), QueryResult::NotFound);
}

#[test]
fn compacted_target_reopen_does_not_treat_acked_id_as_new() {
    let mut source = vec![0u8; 16384];
    let mut log = create_log(&mut source, 1);
    log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
    log.complete(id(1), 0, b"one").unwrap();
    log.admit(id(2), BULK_BATCH_OP, 0, 2).unwrap();
    log.complete(id(2), 0, b"two").unwrap();
    log.acknowledge(COOKIE, 2).unwrap();

    let mut target = vec![0u8; 16384];
    {
        let compacted = log.compact_into(&mut target).unwrap();
        assert_eq!(compacted.acknowledged(COOKIE), 2);
    }
    // 目标段必须自带确认水位；否则旧 id 会从 Retired 回到 New（重复副作用风险）。
    let mut reopened = RequestLog::attach(&mut target).unwrap();
    assert_eq!(reopened.acknowledged(COOKIE), 2);
    assert_eq!(
        reopened.admit(id(1), BULK_BATCH_OP, 0, 1),
        Err(RequestError::Retired),
        "压实后重开不得把已确认旧 id 当 New"
    );
    assert_eq!(reopened.query(id(1)).unwrap(), QueryResult::NotFound);
    assert_eq!(
        reopened.state(id(2)),
        Some(RequestState::Complete { status: 0 }),
        "未确认的完成结果必须保留"
    );
}

// ---------------------------------------------------------------------------
// 崩溃窗口：受理、执行、结果、回复、确认各点前后
// ---------------------------------------------------------------------------

#[test]
fn checkpoint_hook_fires_at_each_frozen_crash_window_in_order() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    let mut files = OpenFiles::<8>::new();
    let mut log = create_log(&mut segment, 1);
    let mut page = create_page(1, b"/x");
    let mut phases = Vec::new();
    assert_eq!(
        execute_version_2_with_checkpoint(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut page,
            |_| 5,
            |phase| phases.push(phase),
        ),
        Ok(RecoveredBatch::Executed)
    );
    assert_eq!(
        phases,
        vec![
            BatchPhase::BeforeAdmit,
            BatchPhase::AfterAdmit,
            BatchPhase::AfterEffect,
            BatchPhase::AfterExecution,
            BatchPhase::AfterResult,
        ]
    );
    assert_eq!(
        phases.iter().map(|phase| phase.code()).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );

    // Invalid input is rejected before admit and must not reach any window.
    let mut invalid = [0u8; PAGE_BYTES];
    let mut phases = Vec::new();
    assert!(matches!(
        execute_version_2_with_checkpoint(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            2,
            &mut invalid,
            |_| 5,
            |phase| phases.push(phase),
        ),
        Err(BatchError::Invalid(_))
    ));
    assert!(phases.is_empty());
}

#[test]
fn crash_before_admit_retries_once_without_duplicate_side_effect() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    let mut files = OpenFiles::<8>::new();
    // 崩溃时没有任何记录，也没有副作用。
    assert!(!path_exists(&mut ram, b"/x"));

    let mut log = create_log(&mut segment, 1);
    let (_, writes) = execute_once(&mut log, &mut ram, &mut files, 1, b"/x");
    assert!(path_exists(&mut ram, b"/x"));
    assert!(writes > 0);
    // 回复丢失后同一 id 重试：命中结果，不再执行。
    let mut files = OpenFiles::<8>::new();
    let mut retry = create_page(1, b"/x");
    let before = ram.disk().writes.get();
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut retry,
            |_| 5,
        ),
        Ok(RecoveredBatch::Duplicate { status: 0 })
    );
    assert_eq!(ram.disk().writes.get(), before, "重试不得产生第二次副作用");
}

#[test]
fn crash_after_admit_before_effect_replays_once() {
    let mut segment = vec![0u8; 16384];
    let request = create_page(1, b"/x");
    {
        let mut log = create_log(&mut segment, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, crc32c(&request))
            .unwrap();
        // 崩溃：Admit 已落段，无副作用。
    }
    let mut ram = store();
    let mut files = OpenFiles::<8>::new();
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    assert_eq!(
        log.query(id(1)).unwrap(),
        QueryResult::InProgress,
        "仅 Admit 的请求是 InProgress，不得报 Complete"
    );
    let mut page = request;
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut page,
            |_| 5,
        ),
        Ok(RecoveredBatch::Executed)
    );
    assert!(path_exists(&mut ram, b"/x"));
}

#[test]
fn crash_after_effect_before_execution_is_unknown_and_not_replayed() {
    let mut segment = vec![0u8; 16384];
    let request = create_page(1, b"/x");
    {
        let mut log = create_log(&mut segment, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, crc32c(&request))
            .unwrap();
        log.effect(id(1), &request).unwrap();
        // 崩溃：Effect 已落段，但副作用未执行。
    }
    let mut ram = store();
    let mut files = OpenFiles::<8>::new();
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    assert_eq!(
        log.query(id(1)).unwrap(),
        QueryResult::Unknown { status: None },
        "Effect 无 Result 必须是 Unknown，不能伪报 Complete"
    );
    let before = ram.disk().writes.get();
    let mut page = request;
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut page,
            |_| 5,
        ),
        Ok(RecoveredBatch::Unknown { status: None })
    );
    assert_eq!(
        ram.disk().writes.get(),
        before,
        "Unknown 不得盲目重放多操作批"
    );
    assert!(!path_exists(&mut ram, b"/x"), "副作用未执行，目标不得出现");
}

#[test]
fn crash_after_execution_before_result_is_unknown_not_complete() {
    let mut segment = vec![0u8; 16384];
    let request = create_page(1, b"/x");
    let mut ram = store();
    {
        let mut log = create_log(&mut segment, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, crc32c(&request))
            .unwrap();
        log.effect(id(1), &request).unwrap();
        // 副作用已提交（文件已创建），但结果尚未落段就崩溃。
        let mut files = OpenFiles::<8>::new();
        let mut page = request;
        bulk_exec::execute_version_2(&mut files, &mut ram, View::ROOT, &mut page, 1, |_| 5)
            .unwrap();
    }
    assert!(path_exists(&mut ram, b"/x"));
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    assert_eq!(
        log.query(id(1)).unwrap(),
        QueryResult::Unknown { status: None },
        "副作用已提交但结果缺失只能是 Unknown"
    );
    let before = ram.disk().writes.get();
    let mut files = OpenFiles::<8>::new();
    let mut page = request;
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut page,
            |_| 5,
        ),
        Ok(RecoveredBatch::Unknown { status: None })
    );
    assert_eq!(ram.disk().writes.get(), before, "副作用不得重复提交");
}

#[test]
fn crash_during_result_write_drops_the_torn_tail_to_unknown() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    let end;
    {
        let mut log = create_log(&mut segment, 1);
        let mut files = OpenFiles::<8>::new();
        let (_, _) = execute_once(&mut log, &mut ram, &mut files, 1, b"/x");
        end = log.used();
    }
    // 撕裂 Result 的最后一个字节；其后未写区全零，扫描按尾部丢弃。
    segment[end - 1] ^= 0xff;
    let log = RequestLog::open(&mut segment, 2).unwrap();
    assert_eq!(
        log.state(id(1)),
        Some(RequestState::EffectPending),
        "未完整提交的 Result 必须整体丢弃"
    );
    assert_eq!(
        log.query(id(1)).unwrap(),
        QueryResult::Unknown { status: None }
    );
}

#[test]
fn crash_after_result_before_reply_returns_recorded_result_without_second_effect() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    let mut files = OpenFiles::<8>::new();
    {
        let mut log = create_log(&mut segment, 1);
        let (page, writes) = execute_once(&mut log, &mut ram, &mut files, 1, b"/x");
        assert_eq!(completion_status(&page), 0);
        assert!(writes > 0);
        // 崩溃：Result 已落段，回复尚未送达客户端。
    }
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    assert_eq!(
        log.query(id(1)).unwrap().status(),
        Some(0),
        "查询必须返回已记录结果"
    );
    let before = ram.disk().writes.get();
    let mut files = OpenFiles::<8>::new();
    let mut retry = create_page(1, b"/x");
    // 批内是 OPEN：结果来自旧实例，返回既有完成页但旧 fd 不复活。
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut retry,
            |_| 5,
        ),
        Ok(RecoveredBatch::StaleHandle { status: 0 })
    );
    assert_eq!(ram.disk().writes.get(), before);
    assert_eq!(completion_status(&retry), 0);
}

#[test]
fn crash_after_ack_rejects_reuse_as_retired_and_is_not_complete() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    {
        let mut log = create_log(&mut segment, 1);
        let mut files = OpenFiles::<8>::new();
        execute_once(&mut log, &mut ram, &mut files, 1, b"/x");
        assert_eq!(log.acknowledge(COOKIE, 2).unwrap(), 1);
        // 崩溃：确认已提交，客户端不再重试该序号。
    }
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    assert_eq!(log.acknowledged(COOKIE), 2);
    assert_eq!(
        log.admit(id(1), BULK_BATCH_OP, 0, crc32c(&create_page(1, b"/x"))),
        Err(RequestError::Retired)
    );
    assert_eq!(log.query(id(1)).unwrap(), QueryResult::NotFound);
    assert_eq!(log.watermark(COOKIE), 2);
}

#[test]
fn reopened_open_result_from_old_instance_is_stale_not_executed() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    {
        let mut log = create_log(&mut segment, 1);
        let mut files = OpenFiles::<8>::new();
        execute_once(&mut log, &mut ram, &mut files, 1, b"/x");
    }
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    let before = ram.disk().writes.get();
    let mut files = OpenFiles::<8>::new();
    let mut retry = create_page(1, b"/x");
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut retry,
            |_| 5,
        ),
        Ok(RecoveredBatch::StaleHandle { status: 0 }),
        "旧实例的 OPEN 结果不得复活旧句柄"
    );
    assert_eq!(ram.disk().writes.get(), before, "StaleHandle 不得重新执行");
}

#[test]
fn same_boot_restart_derives_next_epoch_and_stalehandles_old_open() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    {
        let mut log = create_log(&mut segment, 1);
        let mut files = OpenFiles::<8>::new();
        execute_once(&mut log, &mut ram, &mut files, 1, b"/x");
        assert_eq!(log.completed_epoch(id(1)), Some(1));
    }
    // 模拟同一启动内 Store 进程重启：挂载计数器又从 1 开始。
    let mut log = RequestLog::open(&mut segment, 1).unwrap();
    assert_eq!(log.instance_epoch(), 2, "重开不得复用已发布 epoch 1");
    let before = ram.disk().writes.get();
    let mut files = OpenFiles::<8>::new();
    let mut retry = create_page(1, b"/x");
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut retry,
            |_| 5,
        ),
        Ok(RecoveredBatch::StaleHandle { status: 0 }),
        "同启动重启后旧 OPEN 必须 StaleHandle，不能当 Duplicate 复活 fd"
    );
    assert_eq!(ram.disk().writes.get(), before);
}

#[test]
fn batch_rejects_retired_identity_without_second_effect() {
    let mut segment = vec![0u8; 16384];
    let mut ram = store();
    let mut log = create_log(&mut segment, 1);
    let mut files = OpenFiles::<8>::new();
    execute_once(&mut log, &mut ram, &mut files, 1, b"/x");
    log.acknowledge(COOKIE, 2).unwrap();
    let before = ram.disk().writes.get();
    let mut files = OpenFiles::<8>::new();
    let mut retry = create_page(1, b"/x");
    assert_eq!(
        execute_version_2(
            &mut log,
            &mut files,
            &mut ram,
            View::ROOT,
            COOKIE,
            1,
            &mut retry,
            |_| 5,
        ),
        Err(BatchError::Request(RequestError::Retired))
    );
    assert_eq!(ram.disk().writes.get(), before);
}

// ---------------------------------------------------------------------------
// 原子段切换：目标完整发布后可见，旧段保留，控制块撕裂退回
// ---------------------------------------------------------------------------

#[test]
fn segment_switch_is_invisible_until_published_and_keeps_ack() {
    let mut seg0 = vec![0u8; 16384];
    let mut seg1 = vec![0u8; 16384];
    let mut control = [0u8; SWITCH_BYTES];
    assert_eq!(read_control(&control), ControlRead::Empty);
    assert_eq!(choose_active(&control, 0), Some(0), "未切换时使用槽 0");

    {
        let mut log = create_log(&mut seg0, 1);
        log.admit(id(2), BULK_BATCH_OP, 0, 2).unwrap();
        log.complete(id(2), 0, b"keep").unwrap();
        log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
        log.complete(id(1), 0, b"gone").unwrap();
        log.acknowledge(COOKIE, 2).unwrap();

        let compacted = compact_and_publish(&log, &mut seg1, &mut control, 1, 1).unwrap();
        assert_eq!(compacted.acknowledged(COOKIE), 2);
        assert_eq!(compacted.state(id(1)), None);
        assert_eq!(
            compacted.state(id(2)),
            Some(RequestState::Complete { status: 0 })
        );
    }
    assert_eq!(
        read_control(&control),
        ControlRead::Valid(SwitchControl {
            active: 1,
            previous: 0,
            generation: 1
        })
    );
    assert_eq!(choose_active(&control, 0), Some(1));

    {
        let mut active =
            attach_active([seg0.as_mut_slice(), seg1.as_mut_slice()], &control).unwrap();
        assert_eq!(active.acknowledged(COOKIE), 2, "切换后确认水位必须保持");
        assert_eq!(
            active.admit(id(1), BULK_BATCH_OP, 0, 1),
            Err(RequestError::Retired),
            "切换后已确认旧 id 仍是 Retired"
        );
        assert_eq!(active.query(id(1)).unwrap(), QueryResult::NotFound);
        assert_eq!(
            active.state(id(2)),
            Some(RequestState::Complete { status: 0 })
        );
    }

    // 旧段保留且仍可读；擦除/销毁不在本片范围。
    let old = RequestLog::attach(seg0.as_mut_slice()).unwrap();
    assert_eq!(old.state(id(2)), Some(RequestState::Complete { status: 0 }));
}

#[test]
fn torn_newest_bank_falls_back_to_previous_committed_segment() {
    let mut seg0 = vec![0u8; 16384];
    let mut seg1 = vec![0u8; 16384];
    let mut control = [0u8; SWITCH_BYTES];
    {
        let mut log = create_log(&mut seg0, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
        log.complete(id(1), 0, b"one").unwrap();
        log.acknowledge(COOKIE, 2).unwrap();
        // 第一次切换 0→1：写银行 0（gen1, active1）。
        compact_and_publish(&log, &mut seg1, &mut control, 1, 1).unwrap();
    }
    {
        // 第二次切换 1→0：目标槽 0 被格式化重写，写银行 1（gen2, active0）。
        let source = RequestLog::attach(seg1.as_mut_slice()).unwrap();
        compact_and_publish(&source, &mut seg0, &mut control, 0, 2).unwrap();
    }
    assert_eq!(
        read_control(&control),
        ControlRead::Valid(SwitchControl {
            active: 0,
            previous: 1,
            generation: 2
        })
    );
    // 撕裂最新银行（银行 1）：必须回到上一已提交槽 1，而不是刚被半写的槽 0。
    let mut torn = control;
    torn[SWITCH_BANK_BYTES + 12] ^= 0x80;
    assert_eq!(
        read_control(&torn),
        ControlRead::Valid(SwitchControl {
            active: 1,
            previous: 0,
            generation: 1
        })
    );
    assert_eq!(choose_active(&torn, 0), Some(1), "撕裂最新银行必须回到槽 1");
    {
        let mut active = attach_active([seg0.as_mut_slice(), seg1.as_mut_slice()], &torn).unwrap();
        assert_eq!(active.acknowledged(COOKIE), 2, "回退段必须保留较新确认水位");
        assert_eq!(
            active.admit(id(1), BULK_BATCH_OP, 0, 1),
            Err(RequestError::Retired),
            "回退段不得把已确认旧 id 当 New"
        );
        assert_eq!(active.query(id(1)).unwrap(), QueryResult::NotFound);
    }

    // 两个银行都不可读：fail-closed，不猜活动槽。
    let mut both = control;
    both[12] ^= 0x80;
    both[SWITCH_BANK_BYTES + 12] ^= 0x80;
    assert_eq!(read_control(&both), ControlRead::Torn);
    assert_eq!(choose_active(&both, 0), None);
    assert!(matches!(
        attach_active([seg0.as_mut_slice(), seg1.as_mut_slice()], &both),
        Err(RequestError::Wal(WalError::BadHeader))
    ));
}

#[test]
fn switch_publication_rejects_non_increasing_generation() {
    let mut seg0 = vec![0u8; 16384];
    let mut seg1 = vec![0u8; 16384];
    let mut seg2 = vec![0u8; 16384];
    let mut control = [0u8; SWITCH_BYTES];
    let mut log = create_log(&mut seg0, 1);
    log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
    {
        let _first = compact_and_publish(&log, &mut seg1, &mut control, 1, 5).unwrap();
    }
    let committed = ControlRead::Valid(SwitchControl {
        active: 1,
        previous: 0,
        generation: 5,
    });
    assert_eq!(read_control(&control), committed);
    for generation in [5u32, 4] {
        let error = match compact_and_publish(&log, &mut seg2, &mut control, 0, generation) {
            Ok(_) => panic!("non-increasing generation must be rejected"),
            Err(error) => error,
        };
        assert_eq!(error, RequestError::Wal(WalError::BadSequence));
        assert_eq!(read_control(&control), committed, "拒绝不得改控制块");
    }
    // 严格递增可发布。
    let _second = compact_and_publish(&log, &mut seg2, &mut control, 0, 6).unwrap();
    assert_eq!(
        read_control(&control),
        ControlRead::Valid(SwitchControl {
            active: 0,
            previous: 1,
            generation: 6
        })
    );
}

#[test]
fn failed_publication_leaves_the_control_block_unchanged() {
    let mut seg0 = vec![0u8; 16384];
    let mut log = create_log(&mut seg0, 1);
    log.admit(id(2), BULK_BATCH_OP, 0, 2).unwrap();
    log.complete(id(2), 0, b"keep").unwrap();
    let mut small = vec![0u8; 100];
    let mut control = [0u8; SWITCH_BYTES];
    let snapshot = control;
    let error = match compact_and_publish(&log, &mut small, &mut control, 1, 2) {
        Ok(_) => panic!("too-small target must fail"),
        Err(error) => error,
    };
    assert_eq!(error, RequestError::Wal(WalError::Full));
    assert_eq!(control, snapshot, "发布失败不得改控制块");
    assert_eq!(
        choose_active(&control, 0),
        Some(0),
        "控制块未提交，仍用旧段"
    );
}

// ---------------------------------------------------------------------------
// 客户端重连续发：OPEN_RECOVERY 回复携带持久水位
// ---------------------------------------------------------------------------

#[test]
fn open_recovery_reply_reports_persisted_continuation_watermark() {
    let mut segment = vec![0u8; 16384];
    {
        let mut log = create_log(&mut segment, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
        log.complete(id(1), 0, b"done").unwrap();
        log.acknowledge(COOKIE, 2).unwrap();
    }
    // 服务重启后（新实例）只凭段重建；OPEN 回复把水位编码进 ACK 高位。
    let mut log = RequestLog::open(&mut segment, 2).unwrap();
    let reply = encode_open_watermark(log.watermark(COOKIE));
    assert_eq!(reply & 0xff, 0, "低 8 位仍是成功状态，不被水位污染");
    assert_eq!(
        decode_open_watermark(reply),
        2,
        "续发水位必须是持久确认水位"
    );
    // 客户端从水位续发：已确认序号 Retired，下一序号可受理。
    assert_eq!(
        log.admit(id(1), BULK_BATCH_OP, 0, 1),
        Err(RequestError::Retired)
    );
    assert_eq!(log.admit(id(2), BULK_BATCH_OP, 0, 2), Ok(AdmitOutcome::New));
}

#[test]
fn reconnect_after_switch_continues_above_acknowledged_sequence() {
    let mut seg0 = vec![0u8; 16384];
    let mut seg1 = vec![0u8; 16384];
    let mut control = [0u8; SWITCH_BYTES];
    {
        let mut log = create_log(&mut seg0, 1);
        log.admit(id(1), BULK_BATCH_OP, 0, 1).unwrap();
        log.complete(id(1), 0, b"one").unwrap();
        log.acknowledge(COOKIE, 2).unwrap();
        compact_and_publish(&log, &mut seg1, &mut control, 1, 1).unwrap();
    }
    let mut active = attach_active([seg0.as_mut_slice(), seg1.as_mut_slice()], &control).unwrap();
    let reply = encode_open_watermark(active.watermark(COOKIE));
    assert_eq!(decode_open_watermark(reply), 2);
    assert_eq!(
        active.admit(id(1), BULK_BATCH_OP, 0, 1),
        Err(RequestError::Retired),
        "切换后重连不得复用已确认序号"
    );
    assert_eq!(active.query(id(1)).unwrap(), QueryResult::NotFound);
    assert_eq!(
        active.admit(id(2), BULK_BATCH_OP, 0, 2),
        Ok(AdmitOutcome::New),
        "客户端从水位续发的下一序号可受理"
    );
}

// `QueryResult` 没有便捷的状态读取；用小扩展 trait 保持断言简洁。
trait QueryStatus {
    fn status(&self) -> Option<i32>;
}

impl QueryStatus for QueryResult<'_> {
    fn status(&self) -> Option<i32> {
        match self {
            QueryResult::Complete { status, .. } => Some(*status),
            QueryResult::Unknown { status } => *status,
            QueryResult::InProgress | QueryResult::NotFound => None,
        }
    }
}
