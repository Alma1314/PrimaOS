#![cfg(feature = "host")]
use prima_runtime::bulk::{DIRFD_ROOT, HEADER_BYTES, OPEN_CREATE, OPEN_EXCLUSIVE};
use prima_runtime::recovery::{SegmentHeader, WalError};
use prima_runtime::vfs::{self, OpenFiles, View};
use prima_runtime::{
    bulk::{self, PAGE_BYTES, Request},
    recovery::*,
};
use std::vec;
use std::vec::Vec;

use prima_redoxfs::test_support::{Ram, fixture};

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
    let mut ram = fixture();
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
        Err(BatchError::Invalid(prima_runtime::bulk::Invalid::Sequence))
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
