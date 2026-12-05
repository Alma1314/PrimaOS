//! DG-3-4 块 I/O 适配接口的 host 反例。
//!
//! 只验证 `admit_block`/`settle_block` 的单位与退费语义；真实 virtio-blk
//! 提交/完成点尚未接线（建议见服务接线报告）。

use prima_runtime::device::{
    BlockIoOutcome, IoDimension, IoQuotaError, IoQuotaLedger, IoQuotaLimits,
};

fn limits(per_domain: [u64; 4], global: [u64; 4]) -> IoQuotaLimits {
    IoQuotaLimits::new(per_domain, global)
}

#[test]
fn admit_charges_request_and_bytes_and_short_completion_settles_actual() {
    let mut ledger = IoQuotaLedger::new(limits([8192, 4, 0, 0], [16384, 8, 0, 0]));
    let lease = ledger.admit_block(1, 4096).expect("admit block");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 4096);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskRequests), 1);

    ledger
        .settle_block(lease, BlockIoOutcome::Completed(3000))
        .expect("short completion");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskRequests), 0);
    let stats = ledger.domain_stats(1).expect("stats");
    assert_eq!(stats.completed_requests, 1);
    assert_eq!(stats.settled_disk_bytes, 3000);
    assert_eq!(stats.settled_disk_requests, 1);
}

#[test]
fn failed_and_cancelled_refund_once() {
    let mut ledger = IoQuotaLedger::new(limits([8192, 4, 0, 0], [16384, 8, 0, 0]));
    let failed = ledger.admit_block(1, 512).expect("admit");
    ledger
        .settle_block(failed, BlockIoOutcome::Failed)
        .expect("failed");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(
        ledger.settle_block(failed, BlockIoOutcome::Failed),
        Err(IoQuotaError::UnknownLease { id: failed.id() })
    );

    let cancelled = ledger.admit_block(1, 512).expect("admit");
    ledger
        .settle_block(cancelled, BlockIoOutcome::Cancelled)
        .expect("cancelled");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    let stats = ledger.domain_stats(1).expect("stats");
    assert_eq!(stats.failed_requests, 1);
    assert_eq!(stats.cancelled_requests, 1);
    assert_eq!(stats.completed_requests, 0);
}

#[test]
fn completion_above_reservation_is_rejected_without_state_change() {
    let mut ledger = IoQuotaLedger::new(limits([100, 4, 0, 0], [1000, 16, 0, 0]));
    let lease = ledger.admit_block(1, 100).expect("admit");
    assert_eq!(
        ledger.settle_block(lease, BlockIoOutcome::Completed(101)),
        Err(IoQuotaError::InvalidActual)
    );
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 100);
    ledger
        .settle_block(lease, BlockIoOutcome::Completed(100))
        .expect("valid completion");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
}

#[test]
fn device_reset_reclaims_all_in_flight_requests_for_the_domain() {
    let mut ledger = IoQuotaLedger::new(limits([64, 16, 0, 0], [1024, 64, 0, 0]));
    let _first = ledger.admit_block(1, 20).expect("first");
    let _second = ledger.admit_block(1, 20).expect("second");
    let other = ledger.admit_block(2, 10).expect("other domain");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 40);

    // 模拟设备复位：没有完成点，显式按域回收，不静默退费。
    assert_eq!(ledger.reclaim_domain(1), 2);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(ledger.in_flight(2, IoDimension::DiskBytes), 10);
    assert_eq!(ledger.domain_stats(1).expect("stats").abandoned_requests, 2);

    // 复位后另一域与回收域都能重新提交。
    let again = ledger.admit_block(1, 64).expect("domain 1 recovers");
    ledger
        .settle_block(again, BlockIoOutcome::Completed(64))
        .expect("complete");
    ledger
        .settle_block(other, BlockIoOutcome::Completed(10))
        .expect("complete other");
}
