//! R5 host 反例：生产配置首个限制点、降额夹具区分、另一域预留与终态对账。
//!
//! 仅覆盖 `prima-runtime` 记账模型；不涉及 QEMU、真实设备完成点或组织级复核。

use prima_runtime::device::net::{MAX_FRAME, MAX_TX_BUFFERS, NET_HEADER_LEN};
use prima_runtime::device::{
    BlockIoOutcome, IoActual, IoDimension, IoLease, IoQuotaError, IoQuotaLedger, IoQuotaLimits,
    IoRequest, IoStats, KERNEL_DOMAIN, MAX_IO_LEASES, NetworkQuota,
};
use prima_runtime::protocol::{
    SERVICE_BLOCK_QUOTA_GLOBAL_BYTES, SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS,
    SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES, SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS,
    SERVICE_NET_QUOTA_GLOBAL_PACKETS, SERVICE_NET_QUOTA_GLOBAL_WIRE,
    SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS, SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
};

const BLOCK_REQUEST_CHARGE: u64 = 4096 + 16;

fn production_block_limits() -> IoQuotaLimits {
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

/// disk-test 降额夹具：只把每域请求数降为 1，其余保持生产值。
fn fixture_block_limits() -> IoQuotaLimits {
    let mut limits = production_block_limits();
    limits.per_domain[IoDimension::DiskRequests.index()] = 1;
    limits
}

fn production_net_limits() -> IoQuotaLimits {
    IoQuotaLimits::new(
        [
            0,
            0,
            SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
            SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS,
        ],
        [
            0,
            0,
            SERVICE_NET_QUOTA_GLOBAL_WIRE,
            SERVICE_NET_QUOTA_GLOBAL_PACKETS,
        ],
    )
}

fn stats_identity(stats: IoStats, active: [u64; 4]) -> bool {
    let charged = [
        stats.charged_disk_bytes,
        stats.charged_disk_requests,
        stats.charged_net_wire_bytes,
        stats.charged_net_packets,
    ];
    let released = [
        stats.released_disk_bytes,
        stats.released_disk_requests,
        stats.released_net_wire_bytes,
        stats.released_net_packets,
    ];
    (0..4).all(|i| charged[i] == released[i] + active[i])
}

fn ledger_balances(ledger: &IoQuotaLedger, domain: u64) -> [u64; 4] {
    let usage = ledger.domain_usage(domain).unwrap_or([0; 4]);
    let global = ledger.global_stats();
    let domain_stats = ledger.domain_stats(domain).unwrap_or_default();
    assert!(stats_identity(
        global,
        [
            ledger.global_in_flight(IoDimension::DiskBytes),
            ledger.global_in_flight(IoDimension::DiskRequests),
            ledger.global_in_flight(IoDimension::NetWireBytes),
            ledger.global_in_flight(IoDimension::NetPackets),
        ]
    ));
    assert!(stats_identity(domain_stats, usage));
    usage
}

#[test]
fn production_block_first_limiter_is_shared_lease_table_not_domain_or_global_quota() {
    let domain = (7u64 << 32) | 1;
    let other = (8u64 << 32) | 2;
    let mut ledger = IoQuotaLedger::new(production_block_limits());
    let mut leases: [Option<IoLease>; MAX_IO_LEASES] = [None; MAX_IO_LEASES];

    // 配置：生产限额保持 4096 请求/16 MiB，不因夹具而放宽或收紧。
    assert_eq!(
        ledger.limits().per_domain[IoDimension::DiskRequests.index()],
        SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS
    );
    assert_eq!(
        ledger.limits().per_domain[IoDimension::DiskBytes.index()],
        SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES
    );
    assert_eq!(
        ledger.limits().global[IoDimension::DiskRequests.index()],
        SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS
    );

    let mut peak_active = 0usize;
    for slot in &mut leases {
        *slot = Some(
            ledger
                .admit_block(domain, BLOCK_REQUEST_CHARGE)
                .expect("within 64 lease slots"),
        );
        peak_active = peak_active.max(ledger.active_leases());
        ledger_balances(&ledger, domain);
    }
    assert_eq!(peak_active, MAX_IO_LEASES);
    assert_eq!(ledger.active_leases(), MAX_IO_LEASES);
    let peak_domain_bytes = ledger.in_flight(domain, IoDimension::DiskBytes);
    let peak_domain_requests = ledger.in_flight(domain, IoDimension::DiskRequests);
    assert_eq!(peak_domain_bytes, 64 * BLOCK_REQUEST_CHARGE);
    assert_eq!(peak_domain_requests, 64);
    // 拒绝前域额度与全局额度都仍有余额，首个限制点只能是共享租约槽。
    assert!(peak_domain_bytes < SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES);
    assert!(peak_domain_requests < SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS);
    assert!(ledger.global_in_flight(IoDimension::DiskBytes) < SERVICE_BLOCK_QUOTA_GLOBAL_BYTES);
    assert!(
        ledger.global_in_flight(IoDimension::DiskRequests) < SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS
    );

    // 第 65 笔：同域与另一域都得到 LeaseTableFull，绝不伪装成 DomainExhausted。
    for rejected_domain in [domain, other] {
        let error = ledger
            .admit_block(rejected_domain, BLOCK_REQUEST_CHARGE)
            .expect_err("65th request must be rejected");
        assert_eq!(error, IoQuotaError::LeaseTableFull);
        assert!(!matches!(
            error,
            IoQuotaError::DomainExhausted { .. } | IoQuotaError::GlobalExhausted { .. }
        ));
    }
    assert!(!ledger.is_failed_stop());
    assert_eq!(ledger.active_leases(), MAX_IO_LEASES);
    ledger_balances(&ledger, domain);

    // 槽满不锁存：结算一笔后另一域即可用该槽（全局与另一域均有预算）。
    ledger
        .fail(leases[0].take().expect("first lease"))
        .expect("release one slot");
    let other_lease = ledger
        .admit_block(other, BLOCK_REQUEST_CHARGE)
        .expect("other domain takes freed slot");
    ledger
        .complete(
            other_lease,
            IoActual::full(&IoRequest::disk(BLOCK_REQUEST_CHARGE)),
        )
        .expect("other domain completes once");
    // 重复完成/失败/取消同一租约均不再次退款。
    let after_other = ledger.global_stats();
    assert_eq!(
        ledger.complete(other_lease, IoActual::full(&IoRequest::disk(0))),
        Err(IoQuotaError::UnknownLease {
            id: other_lease.id()
        })
    );
    assert_eq!(
        ledger.settle_block(other_lease, BlockIoOutcome::Cancelled),
        Err(IoQuotaError::UnknownLease {
            id: other_lease.id()
        })
    );
    assert_eq!(ledger.global_stats(), after_other);

    // 全部在途项可追溯到责任域；异常回收只结算一次。
    let traceable: Vec<u64> = ledger.leases().map(|lease| lease.domain()).collect();
    assert_eq!(traceable.len(), 63);
    assert!(traceable.iter().all(|&owner| owner == domain));
    assert_eq!(ledger.reclaim_domain(domain), 63);
    assert_eq!(ledger.reclaim_domain(domain), 0);
    assert_eq!(ledger.active_leases(), 0);
    assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 0);
    let ending = ledger_balances(&ledger, domain);
    assert_eq!(ending, [0; 4]);
    let global = ledger.global_stats();
    assert_eq!(global.completed_requests, 1);
    assert_eq!(global.abandoned_requests, 63);
    assert_eq!(global.charged_disk_bytes, global.released_disk_bytes);
    assert_eq!(global.settled_disk_bytes, BLOCK_REQUEST_CHARGE);
    assert!(ledger.is_consistent());
}

#[test]
fn lowered_disk_fixture_proves_domain_quota_but_is_not_production_first_limiter() {
    let domain = (9u64 << 32) | 1;
    let other = (10u64 << 32) | 2;
    let mut limits = fixture_block_limits();
    limits.global = production_block_limits().global;
    let fixture = IoQuotaLimits::new(limits.per_domain, limits.global);
    assert_ne!(fixture, production_block_limits());
    assert_eq!(fixture.per_domain[IoDimension::DiskRequests.index()], 1);
    assert_eq!(
        fixture.per_domain[IoDimension::DiskBytes.index()],
        SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES
    );
    let mut ledger = IoQuotaLedger::new(fixture);

    // 域额度（降额夹具）耗尽时：仅该域被拒，另一域仍有预算且全局有余量。
    let held = ledger
        .admit_block(domain, BLOCK_REQUEST_CHARGE)
        .expect("first fixture request");
    let error = ledger
        .admit_block(domain, BLOCK_REQUEST_CHARGE)
        .expect_err("second request exceeds lowered fixture domain cap");
    assert_eq!(
        error,
        IoQuotaError::DomainExhausted {
            domain,
            dimension: IoDimension::DiskRequests,
        }
    );
    assert_eq!(ledger.active_leases(), 1);
    assert!(
        ledger.in_flight(domain, IoDimension::DiskBytes) < SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES
    );
    assert!(ledger.global_in_flight(IoDimension::DiskBytes) < SERVICE_BLOCK_QUOTA_GLOBAL_BYTES);
    let other_lease = ledger
        .admit_block(other, BLOCK_REQUEST_CHARGE)
        .expect("other domain has its own budget");
    ledger
        .complete(
            other_lease,
            IoActual::full(&IoRequest::disk(BLOCK_REQUEST_CHARGE)),
        )
        .expect("other domain completes while domain 1 is exhausted");
    assert_eq!(ledger.in_flight(other, IoDimension::DiskRequests), 0);
    ledger_balances(&ledger, domain);
    ledger_balances(&ledger, other);

    // 同一租约只能结算一次：完成、失败、取消、超时、回收后重复通知不退款。
    ledger
        .settle_block(held, BlockIoOutcome::Failed)
        .expect("fixture lease settles once");
    let after_settle = (
        ledger.domain_usage(domain),
        ledger.domain_stats(domain),
        ledger.global_stats(),
        ledger.global_in_flight(IoDimension::DiskBytes),
    );
    for result in [
        ledger.settle_block(held, BlockIoOutcome::Failed),
        ledger.settle_block(held, BlockIoOutcome::Cancelled),
        ledger.settle_block(held, BlockIoOutcome::Completed(0)),
        ledger.complete(held, IoActual::full(&held.request())),
        ledger.fail(held),
        ledger.cancel(held),
    ] {
        assert_eq!(result, Err(IoQuotaError::UnknownLease { id: held.id() }));
    }
    assert_eq!(
        (
            ledger.domain_usage(domain),
            ledger.domain_stats(domain),
            ledger.global_stats(),
            ledger.global_in_flight(IoDimension::DiskBytes),
        ),
        after_settle
    );
    assert_eq!(ledger.reclaim_domain(domain), 0);
    ledger_balances(&ledger, domain);
    assert!(ledger.is_consistent());
}

#[test]
fn timeout_isolation_stays_traceable_and_other_domain_keeps_room() {
    let domain = (11u64 << 32) | 3;
    let other = (12u64 << 32) | 4;
    let mut ledger = IoQuotaLedger::new(production_block_limits());
    // 模拟超时/未收割项保留在途（未静默退费）。
    let isolated = ledger
        .admit_block(domain, BLOCK_REQUEST_CHARGE)
        .expect("isolated timeout request");
    assert_eq!(ledger.leases().filter(|l| l.domain() == domain).count(), 1);
    assert_eq!(ledger.in_flight(domain, IoDimension::DiskRequests), 1);
    // 另一域在隔离期间完整取得预算并完成；全局仍有大量余量。
    for _ in 0..4 {
        let lease = ledger
            .admit_block(other, BLOCK_REQUEST_CHARGE)
            .expect("other domain admitted while isolated lease held");
        ledger
            .complete(
                lease,
                IoActual::full(&IoRequest::disk(BLOCK_REQUEST_CHARGE)),
            )
            .expect("other domain completes");
    }
    ledger_balances(&ledger, domain);
    ledger_balances(&ledger, other);
    // 隔离项在域销毁时按责任域回收一次；重复回收/迟到完成不二次退款。
    assert_eq!(ledger.reclaim_domain(domain), 1);
    let after_reclaim = ledger.global_stats();
    assert_eq!(ledger.reclaim_domain(domain), 0);
    assert_eq!(
        ledger.complete(isolated, IoActual::full(&isolated.request())),
        Err(IoQuotaError::UnknownLease { id: isolated.id() })
    );
    assert_eq!(ledger.global_stats(), after_reclaim);
    assert!(ledger.is_consistent());
    let usable = ledger
        .admit_block(domain, BLOCK_REQUEST_CHARGE)
        .expect("domain recovers after reclaim");
    ledger.fail(usable).expect("release recovered");
    ledger_balances(&ledger, domain);
    assert!(ledger.is_consistent());
}

#[test]
fn network_device_window_precedes_production_quota_and_identity_reconciles() {
    let wire = (NET_HEADER_LEN + MAX_FRAME) as u64;
    assert_eq!(MAX_TX_BUFFERS, 4);
    assert_eq!(wire * MAX_TX_BUFFERS as u64, 6104);
    assert!(wire * (MAX_TX_BUFFERS as u64) < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE);
    assert!((MAX_TX_BUFFERS as u64) < SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS);
    // 生产配置下 4 个设备槽全部在途时，配额仅使用 6104 字节/4 报文；
    // 第 5 份预留仍能通过配额（设备窗口才是首个限制点）。
    let mut production = NetworkQuota::with_limits(production_net_limits());
    let mut held = Vec::new();
    for _ in 0..MAX_TX_BUFFERS {
        held.push(
            production
                .reserve_with_payload(1, wire, MAX_FRAME as u64, 1)
                .expect("device window fits production quota"),
        );
    }
    assert_eq!(
        production.global_in_flight(),
        (MAX_TX_BUFFERS as u64 * wire, MAX_TX_BUFFERS as u64)
    );
    assert_eq!(production.global_admitted(), production.global_in_flight());
    let fifth = production
        .reserve_with_payload(1, wire, MAX_FRAME as u64, 1)
        .expect("production quota is not the first limiter");
    production.release(fifth);
    for charge in held {
        production.complete(charge);
    }
    assert_eq!(production.global_in_flight(), (0, 0));
    assert!(production.is_consistent());
    let usage = production.usage(1).expect("usage");
    assert_eq!(usage.admitted_wire_bytes, 5 * wire);
    assert_eq!(usage.settled_wire_bytes, 4 * wire);
    assert_eq!(usage.released_wire_bytes, wire);
    assert_eq!(usage.admitted_packets, 5);
    assert_eq!(usage.settled_packets, 4);
    assert_eq!(usage.released_packets, 1);

    // 降额夹具（严格小于生产配置）：域 1 耗尽时域 2 仍有预算并完成。
    let mut fixture =
        NetworkQuota::with_limits(IoQuotaLimits::new([0, 0, 76, 8], [0, 0, 1000, 16]));
    assert_ne!(fixture.limits(), production_net_limits());
    let first = fixture
        .reserve_with_payload(1, 76, 64, 1)
        .expect("fixture domain 1 first");
    assert_eq!(
        fixture.reserve_with_payload(1, 76, 64, 1),
        Err(IoQuotaError::DomainExhausted {
            domain: 1,
            dimension: IoDimension::NetWireBytes,
        })
    );
    let other = fixture
        .reserve_with_payload(2, 76, 64, 1)
        .expect("domain 2 progresses during domain 1 exhaustion");
    fixture.complete(other);
    fixture.release(first);
    assert_eq!(fixture.global_in_flight(), (0, 0));
    let u1 = fixture.usage(1).expect("domain 1");
    let u2 = fixture.usage(2).expect("domain 2");
    assert_eq!(
        (
            u1.admitted_wire_bytes,
            u1.settled_wire_bytes,
            u1.released_wire_bytes
        ),
        (76, 0, 76)
    );
    assert_eq!(
        (
            u2.admitted_wire_bytes,
            u2.settled_wire_bytes,
            u2.released_wire_bytes
        ),
        (76, 76, 0)
    );
    assert!(fixture.is_consistent());
    assert_eq!(fixture.global_admitted(), (152, 2));

    // 同域等额在途时，一次完成只消费自己的回执。重复使用由编译失败用例覆盖。
    let first = fixture.reserve_with_payload(3, 10, 8, 1).unwrap();
    let second = fixture.reserve_with_payload(3, 10, 8, 1).unwrap();
    fixture.complete(first);
    assert_eq!(fixture.global_in_flight(), (10, 1));
    fixture.release(second);
    assert_eq!(fixture.global_in_flight(), (0, 0));
    let usage = fixture.usage(3).unwrap();
    assert_eq!((usage.settled_packets, usage.released_packets), (1, 1));
    assert!(fixture.is_consistent());

    // 内核域不受每域限额但占全局额度（既有语义，回归确认）。
    let mut kernel = NetworkQuota::with_limits(IoQuotaLimits::new([0, 0, 10, 1], [0, 0, 20, 2]));
    let k1 = kernel
        .reserve_with_payload(KERNEL_DOMAIN, 15, 0, 1)
        .expect("kernel");
    let k2 = kernel
        .reserve_with_payload(KERNEL_DOMAIN, 5, 0, 1)
        .expect("kernel 2");
    assert_eq!(
        kernel.reserve_with_payload(KERNEL_DOMAIN, 1, 0, 1),
        Err(IoQuotaError::GlobalExhausted {
            dimension: IoDimension::NetWireBytes,
        })
    );
    kernel.release(k1);
    kernel.release(k2);
    assert!(kernel.is_consistent());
}
