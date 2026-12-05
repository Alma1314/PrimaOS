//! DG-3-4 host 反例：磁盘/网络 I/O 配额的准入、结算、转移与回收。
//!
//! 这些测试只验证 `prima-runtime` 的 host 记账模型；不涉及内核完成点、DMA、
//! QEMU 或真实设备，不能作为 7-C 或 DG-3-4 的完成证据。

use prima_runtime::device::{
    IoActual, IoDimension, IoQuotaError, IoQuotaLedger, IoQuotaLimits, IoRequest, KERNEL_DOMAIN,
    MAX_IO_DOMAINS,
};

fn limits(per_domain: [u64; 4], global: [u64; 4]) -> IoQuotaLimits {
    IoQuotaLimits::new(per_domain, global)
}

#[test]
fn disk_and_network_units_are_charged_and_settled_separately() {
    let mut ledger = IoQuotaLedger::new(limits([8192, 4, 4096, 4], [16384, 8, 8192, 8]));
    let disk = IoRequest::disk(4096);
    let net = IoRequest::network(1500, 1400, 2);

    let disk_lease = ledger.admit(1, disk).expect("disk admitted");
    let net_lease = ledger.admit(1, net).expect("network admitted");
    assert_eq!(ledger.active_leases(), 2);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 4096);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskRequests), 1);
    assert_eq!(ledger.in_flight(1, IoDimension::NetWireBytes), 1500);
    assert_eq!(ledger.in_flight(1, IoDimension::NetPackets), 2);
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 4096);

    // 短完成只结算实际字节；预留全部退还。
    ledger
        .complete(
            disk_lease,
            IoActual {
                disk_bytes: 3000,
                ..IoActual::default()
            },
        )
        .expect("short disk completion");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskRequests), 0);
    let stats = ledger.domain_stats(1).expect("domain 1 stats");
    assert_eq!(stats.completed_requests, 1);
    assert_eq!(stats.settled_disk_bytes, 3000);
    assert_eq!(stats.settled_disk_requests, 1);

    // 网络有效字节单独记录，不占线字节配额。
    ledger
        .complete(net_lease, IoActual::full(&net))
        .expect("network completion");
    let stats = ledger.domain_stats(1).expect("domain 1 stats");
    assert_eq!(stats.completed_requests, 2);
    assert_eq!(stats.settled_net_wire_bytes, 1500);
    assert_eq!(stats.settled_net_payload_bytes, 1400);
    assert_eq!(stats.settled_net_packets, 2);
    assert_eq!(ledger.active_leases(), 0);
    assert_eq!(ledger.global_in_flight(IoDimension::NetWireBytes), 0);
}

#[test]
fn single_domain_exhaustion_isolates_and_recovers_without_fail_stop() {
    let mut ledger = IoQuotaLedger::new(limits([64, 16, 64, 16], [1024, 64, 1024, 64]));
    let first = ledger
        .admit(1, IoRequest::disk(64))
        .expect("first admitted");
    assert_eq!(
        ledger.admit(1, IoRequest::disk(64)),
        Err(IoQuotaError::DomainExhausted {
            domain: 1,
            dimension: IoDimension::DiskBytes,
        })
    );
    assert!(
        !ledger.is_failed_stop(),
        "local denial must not latch fail-stop"
    );

    // 另一域在本地耗尽期间继续取得进展。
    let other = ledger
        .admit(2, IoRequest::disk(64))
        .expect("other domain admitted");
    ledger
        .complete(first, IoActual::full(&IoRequest::disk(64)))
        .expect("release first");
    ledger
        .complete(other, IoActual::full(&IoRequest::disk(64)))
        .expect("release other");

    let again = ledger
        .admit(1, IoRequest::disk(64))
        .expect("domain 1 recovers");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 64);
    ledger
        .complete(again, IoActual::full(&IoRequest::disk(64)))
        .expect("final release");
}

#[test]
fn global_exhaustion_latches_fail_stop_distinct_from_local_denial() {
    let mut ledger = IoQuotaLedger::new(limits([1000, 16, 1000, 16], [100, 2, 1000, 16]));
    let first = ledger.admit(1, IoRequest::disk(60)).expect("60 bytes");
    let second = ledger.admit(2, IoRequest::disk(40)).expect("40 bytes");
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 100);

    assert_eq!(
        ledger.admit(2, IoRequest::disk(1)),
        Err(IoQuotaError::GlobalExhausted {
            dimension: IoDimension::DiskBytes,
        })
    );
    assert!(ledger.is_failed_stop());

    // 释放后全局有余量，但 fail-stop 是锁存的，不会回退为“隔离成功”。
    ledger
        .complete(first, IoActual::full(&IoRequest::disk(60)))
        .expect("release one");
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 40);
    assert_eq!(
        ledger.admit(3, IoRequest::disk(1)),
        Err(IoQuotaError::FailStopped)
    );
    ledger
        .complete(second, IoActual::full(&IoRequest::disk(40)))
        .expect("release two");
    assert_eq!(
        ledger.admit(3, IoRequest::disk(1)),
        Err(IoQuotaError::FailStopped)
    );
}

#[test]
fn transfer_conserves_global_usage_and_is_atomic() {
    let mut ledger = IoQuotaLedger::new(limits([100, 16, 100, 16], [1000, 64, 1000, 64]));
    let lease = ledger.admit(1, IoRequest::disk(60)).expect("admit");
    ledger.transfer_lease(lease, 2).expect("transfer with room");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(ledger.in_flight(2, IoDimension::DiskBytes), 60);
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 60);

    // 原句柄在转移后结算，计入当前归属域。
    ledger
        .complete(lease, IoActual::full(&IoRequest::disk(60)))
        .expect("complete after transfer");
    assert_eq!(
        ledger.domain_stats(2).expect("domain 2").completed_requests,
        1
    );
    assert_eq!(
        ledger.domain_stats(1).expect("domain 1").completed_requests,
        0
    );

    let a = ledger.admit(1, IoRequest::disk(80)).expect("A 80");
    let b = ledger.admit(2, IoRequest::disk(50)).expect("B 50");
    assert_eq!(
        ledger.transfer_lease(a, 2),
        Err(IoQuotaError::DomainExhausted {
            domain: 2,
            dimension: IoDimension::DiskBytes,
        })
    );
    // 失败不改变双方账目。
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 80);
    assert_eq!(ledger.in_flight(2, IoDimension::DiskBytes), 50);
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 130);

    // 内核域不受每域上限，但仍计入全局。
    ledger
        .transfer_lease(a, KERNEL_DOMAIN)
        .expect("transfer to kernel");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(ledger.in_flight(KERNEL_DOMAIN, IoDimension::DiskBytes), 80);
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 130);
    ledger.fail(b).expect("release B");
}

#[test]
fn abnormal_exit_reclaims_in_flight_leases_without_double_refund() {
    let mut ledger = IoQuotaLedger::new(limits([64, 16, 64, 16], [1024, 64, 1024, 64]));
    let d1 = [
        ledger.admit(1, IoRequest::disk(20)).expect("d1 a"),
        ledger.admit(1, IoRequest::disk(20)).expect("d1 b"),
        ledger.admit(1, IoRequest::disk(20)).expect("d1 c"),
    ];
    let d2 = ledger.admit(2, IoRequest::disk(10)).expect("d2");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 60);

    assert_eq!(ledger.reclaim_domain(1), 3);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskRequests), 0);
    assert_eq!(ledger.in_flight(2, IoDimension::DiskBytes), 10);
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 10);
    let stats = ledger.domain_stats(1).expect("domain 1 stats");
    assert_eq!(stats.abandoned_requests, 3);
    assert_eq!(stats.completed_requests, 0);

    // 已回收租约不能二次退费。
    assert_eq!(
        ledger.complete(d1[0], IoActual::full(&d1[0].request())),
        Err(IoQuotaError::UnknownLease { id: d1[0].id() })
    );

    // 两个域都能重新取得配额进展。
    let recovered = ledger.admit(1, IoRequest::disk(64)).expect("d1 recovers");
    let more = ledger.admit(2, IoRequest::disk(54)).expect("d2 progresses");
    ledger.fail(recovered).expect("release recovered");
    ledger.fail(more).expect("release more");
    ledger.fail(d2).expect("release d2");
}

#[test]
fn kernel_domain_bypasses_per_domain_caps_but_consumes_global() {
    let mut ledger = IoQuotaLedger::new(limits([10, 1, 10, 1], [1000, 64, 1000, 64]));
    let kernel = ledger
        .admit(KERNEL_DOMAIN, IoRequest::disk(100))
        .expect("kernel over local cap");
    assert_eq!(ledger.in_flight(KERNEL_DOMAIN, IoDimension::DiskBytes), 100);
    let kernel_ops = ledger
        .admit(KERNEL_DOMAIN, IoRequest::disk(0))
        .expect("kernel second request");
    assert_eq!(
        ledger.in_flight(KERNEL_DOMAIN, IoDimension::DiskRequests),
        2
    );
    assert_eq!(ledger.global_in_flight(IoDimension::DiskRequests), 2);

    let user = ledger
        .admit(1, IoRequest::disk(10))
        .expect("user local cap");
    assert_eq!(
        ledger.admit(1, IoRequest::disk(0)),
        Err(IoQuotaError::DomainExhausted {
            domain: 1,
            dimension: IoDimension::DiskRequests,
        })
    );
    ledger.fail(kernel).expect("release kernel");
    ledger.fail(kernel_ops).expect("release kernel ops");
    ledger.fail(user).expect("release user");
}

#[test]
fn rejected_request_charges_nothing() {
    let mut ledger = IoQuotaLedger::new(limits([1000, 1, 1000, 16], [1000, 16, 1000, 16]));
    let lease = ledger
        .admit(1, IoRequest::disk(200))
        .expect("first request");
    assert_eq!(
        ledger.admit(1, IoRequest::disk(200)),
        Err(IoQuotaError::DomainExhausted {
            domain: 1,
            dimension: IoDimension::DiskRequests,
        })
    );
    // 字节维度本来有余额，但整次请求被拒绝，没有部分扣费。
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 200);
    assert_eq!(ledger.in_flight(1, IoDimension::DiskRequests), 1);
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 200);
    assert_eq!(ledger.active_leases(), 1);
    ledger.fail(lease).expect("release");
}

#[test]
fn actual_above_reservation_is_rejected_without_state_change() {
    let mut ledger = IoQuotaLedger::new(limits([100, 4, 100, 4], [1000, 16, 1000, 16]));
    let lease = ledger.admit(1, IoRequest::disk(100)).expect("admit");
    assert_eq!(
        ledger.complete(
            lease,
            IoActual {
                disk_bytes: 101,
                ..IoActual::default()
            }
        ),
        Err(IoQuotaError::InvalidActual)
    );
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 100);
    assert_eq!(ledger.active_leases(), 1);
    ledger
        .complete(
            lease,
            IoActual {
                disk_bytes: 99,
                ..IoActual::default()
            },
        )
        .expect("valid settlement");
    assert_eq!(
        ledger.domain_stats(1).expect("stats").settled_disk_bytes,
        99
    );
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
}

#[test]
fn network_packet_cap_is_independent_of_byte_cap() {
    let mut ledger = IoQuotaLedger::new(limits([0, 0, 10000, 1], [0, 0, 10000, 4]));
    let first = ledger
        .admit(1, IoRequest::network(900, 850, 1))
        .expect("one packet");
    assert_eq!(
        ledger.admit(1, IoRequest::network(1, 1, 1)),
        Err(IoQuotaError::DomainExhausted {
            domain: 1,
            dimension: IoDimension::NetPackets,
        })
    );
    assert_eq!(ledger.in_flight(1, IoDimension::NetWireBytes), 900);
    assert_eq!(ledger.in_flight(1, IoDimension::NetPackets), 1);

    let other = ledger
        .admit(2, IoRequest::network(1, 1, 1))
        .expect("other domain packet");
    ledger
        .complete(first, IoActual::full(&IoRequest::network(900, 850, 1)))
        .expect("release");
    ledger
        .complete(other, IoActual::full(&IoRequest::network(1, 1, 1)))
        .expect("release");
}

#[test]
fn domain_slots_are_reused_after_usage_returns_to_zero() {
    let big = 1_000_000u64;
    let mut ledger = IoQuotaLedger::new(limits([1024, 64, 1024, 64], [big, big, big, big]));

    // 16 个不同域依次完成请求；槽位用满但在途全零。
    for domain in 1..=MAX_IO_DOMAINS as u64 {
        let lease = ledger.admit(domain, IoRequest::disk(1)).expect("admit");
        ledger
            .complete(lease, IoActual::full(&IoRequest::disk(1)))
            .expect("complete");
    }
    assert_eq!(ledger.domain_count(), MAX_IO_DOMAINS);
    assert_eq!(
        ledger
            .domain_stats(1)
            .expect("domain 1 stats")
            .completed_requests,
        1
    );

    // 第 17 个域复用闲置槽：登记成功，旧槽 stats 被重置，全局统计保留。
    let lease = ledger
        .admit(99, IoRequest::disk(1))
        .expect("idle slot reused");
    assert_eq!(ledger.domain_count(), MAX_IO_DOMAINS);
    assert_eq!(ledger.domain_stats(1), None);
    assert_eq!(
        ledger
            .domain_stats(99)
            .expect("new domain")
            .completed_requests,
        0
    );
    assert_eq!(
        ledger.global_stats().completed_requests,
        MAX_IO_DOMAINS as u64
    );
    ledger
        .complete(lease, IoActual::full(&IoRequest::disk(1)))
        .expect("complete reused");

    // 全部槽都有在途用量时仍是真正的表满；回收后立即可复用。
    let mut full = IoQuotaLedger::new(limits([1024, 64, 1024, 64], [big, big, big, big]));
    for domain in 1..=MAX_IO_DOMAINS as u64 {
        full.admit(domain, IoRequest::disk(1)).expect("in-flight");
    }
    assert_eq!(
        full.admit(99, IoRequest::disk(1)),
        Err(IoQuotaError::DomainTableFull)
    );
    assert_eq!(full.reclaim_domain(1), 1);
    // stats 保留到槽被复用；全局累计始终保留。
    assert_eq!(
        full.domain_stats(1)
            .expect("stats retained until reuse")
            .abandoned_requests,
        1
    );
    let reused = full
        .admit(99, IoRequest::disk(1))
        .expect("reclaim frees slot");
    assert_eq!(full.domain_count(), MAX_IO_DOMAINS);
    assert_eq!(full.domain_stats(1), None);
    assert_eq!(
        full.domain_stats(99).expect("new stats").admitted_requests,
        1
    );
    assert_eq!(full.global_stats().abandoned_requests, 1);
    full.fail(reused).expect("release");
}

#[test]
fn failure_and_cancel_refund_exactly_once() {
    let mut ledger = IoQuotaLedger::new(limits([100, 4, 100, 4], [1000, 16, 1000, 16]));
    let failed = ledger.admit(1, IoRequest::disk(40)).expect("admit");
    ledger.fail(failed).expect("fail");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(
        ledger.fail(failed),
        Err(IoQuotaError::UnknownLease { id: failed.id() })
    );

    let cancelled = ledger.admit(1, IoRequest::disk(40)).expect("admit");
    ledger.cancel(cancelled).expect("cancel");
    assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
    assert_eq!(
        ledger.complete(cancelled, IoActual::full(&cancelled.request())),
        Err(IoQuotaError::UnknownLease { id: cancelled.id() })
    );
    let stats = ledger.domain_stats(1).expect("stats");
    assert_eq!(stats.failed_requests, 1);
    assert_eq!(stats.cancelled_requests, 1);
    assert_eq!(stats.completed_requests, 0);
}
