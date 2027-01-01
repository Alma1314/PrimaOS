//! DG-3-4 网络服务配额适配器的 host 反例。
//!
//! 只验证紧凑适配器的单位、原子拒绝与全局/局部区分；真实 `prima-user`
//! 网络服务接线在 `prima-user/src/network.rs` 的测试中覆盖。

use prima_runtime::device::{
    IoDimension, IoQuotaError, IoQuotaLimits, KERNEL_DOMAIN, MAX_SERVICE_QUOTA_DOMAINS,
    NetworkQuota,
};

fn limits(per_wire: u64, per_packets: u64, global_wire: u64, global_packets: u64) -> IoQuotaLimits {
    IoQuotaLimits::new(
        [0, 0, per_wire, per_packets],
        [0, 0, global_wire, global_packets],
    )
}

#[test]
fn disabled_quota_is_a_noop() {
    let mut quota = NetworkQuota::disabled();
    assert!(!quota.is_enabled());
    let charge = quota.reserve(1, 64, 1).expect("disabled admits");
    assert!(!charge.is_active());
    quota.complete(charge);
    let charge = quota.reserve(1, 64, 1).expect("disabled admits release");
    quota.release(charge);
    assert_eq!(quota.usage(1), None);
    assert_eq!(quota.global_in_flight(), (0, 0));
    assert_eq!(quota.global_settled(), (0, 0));
}

#[test]
fn local_exhaustion_isolates_other_domains_and_completion_recovers() {
    let mut quota = NetworkQuota::with_limits(limits(3, 8, 1000, 100));
    let first = quota.reserve(1, 3, 1).expect("first packet");
    assert!(first.is_active());
    assert_eq!(
        quota.reserve(1, 1, 1),
        Err(IoQuotaError::DomainExhausted {
            domain: 1,
            dimension: IoDimension::NetWireBytes,
        })
    );
    let other = quota.reserve(2, 3, 1).expect("other domain");
    assert_eq!(quota.global_in_flight(), (6, 2));

    quota.complete(first);
    assert_eq!(quota.usage(1).expect("domain 1").wire_bytes, 0);
    assert_eq!(quota.usage(1).expect("domain 1").settled_wire_bytes, 3);
    assert_eq!(quota.usage(1).expect("domain 1").settled_packets, 1);
    // 完成后退费；同域恢复、全局仍保留另一域的在途量。
    assert_eq!(quota.reserve(1, 3, 1).expect("recovered").wire_bytes(), 3);
    assert_eq!(quota.global_in_flight(), (6, 2));
    quota.release(other);
}

#[test]
fn global_exhaustion_is_distinct_and_not_latched() {
    let mut quota = NetworkQuota::with_limits(limits(100, 100, 3, 100));
    let first = quota.reserve(1, 3, 1).expect("fills global bytes");
    assert_eq!(
        quota.reserve(2, 3, 1),
        Err(IoQuotaError::GlobalExhausted {
            dimension: IoDimension::NetWireBytes,
        })
    );
    // 全局拒绝不锁存：释放后另一域可继续。
    quota.complete(first);
    assert_eq!(quota.global_in_flight(), (0, 0));
    let second = quota.reserve(2, 3, 1).expect("after release");
    quota.release(second);
}

#[test]
fn packet_cap_is_independent_of_byte_cap() {
    let mut quota = NetworkQuota::with_limits(limits(100, 1, 100, 2));
    let first = quota.reserve(1, 10, 1).expect("one packet");
    assert_eq!(
        quota.reserve(1, 1, 1),
        Err(IoQuotaError::DomainExhausted {
            domain: 1,
            dimension: IoDimension::NetPackets,
        })
    );
    let other = quota.reserve(2, 1, 1).expect("other packet");
    quota.release(first);
    let again = quota.reserve(1, 1, 1).expect("packet recovered");
    quota.release(other);
    quota.release(again);
}

#[test]
fn domain_slots_are_reused_after_idle() {
    let mut quota = NetworkQuota::with_limits(limits(100, 100, 100_000, 100_000));
    for domain in 1..=MAX_SERVICE_QUOTA_DOMAINS as u64 {
        let charge = quota.reserve(domain, 1, 1).expect("fill slots");
        quota.complete(charge);
    }
    // 全部槽在途为零：新域复用闲置槽，旧域统计被重置。
    let charge = quota.reserve(999, 1, 1).expect("idle slot reused");
    assert!(quota.usage(999).is_some());
    assert_eq!(quota.usage(999).expect("new domain").settled_packets, 0);
    assert_eq!(quota.usage(1), None);
    quota.release(charge);
}

#[test]
fn kernel_domain_skips_local_cap_but_uses_global() {
    let mut quota = NetworkQuota::with_limits(limits(2, 1, 2, 1));
    let kernel = quota
        .reserve(KERNEL_DOMAIN, 2, 1)
        .expect("kernel over local");
    assert_eq!(quota.global_in_flight(), (2, 1));
    assert_eq!(
        quota.reserve(1, 1, 1),
        Err(IoQuotaError::GlobalExhausted {
            dimension: IoDimension::NetWireBytes,
        })
    );
    quota.release(kernel);
    assert_eq!(quota.global_in_flight(), (0, 0));
}
