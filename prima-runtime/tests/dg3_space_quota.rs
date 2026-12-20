//! DG-3-4：磁盘已分配空间配额的 host 反例。

use prima_runtime::device::{
    KERNEL_DOMAIN, MAX_SPACE_DOMAINS, MAX_SPACE_RESERVATIONS, SpaceQuota, SpaceQuotaError,
    SpaceQuotaLimits,
};

fn quota(per_domain: u64, global: u64) -> SpaceQuota {
    SpaceQuota::with_limits(SpaceQuotaLimits::new(per_domain, global))
}

#[test]
fn disabled_quota_is_a_noop() {
    let mut q = SpaceQuota::disabled();
    let c = q.reserve(7, 100).unwrap();
    assert!(!c.is_active());
    assert!(q.commit(c, 80).is_ok());
    assert!(q.abort(c).is_ok());
    assert_eq!(q.free(7, 50), 0);
    assert_eq!(q.global_usage(), (0, 0));
}

#[test]
fn domain_exhaustion_isolates_and_recovers_after_free() {
    let mut q = quota(1000, 4000);
    let a = q.reserve(1, 800).unwrap();
    assert_eq!(
        q.reserve(1, 300),
        Err(SpaceQuotaError::DomainExhausted {
            domain: 1,
            requested: 300
        })
    );
    // 另一域及内核域继续；预留失败不记账。
    let b = q.reserve(2, 500).unwrap();
    let k = q.reserve(KERNEL_DOMAIN, 2000).unwrap();
    assert_eq!(q.global_usage(), (0, 800 + 500 + 2000));
    q.abort(b).unwrap();
    q.commit(a, 700).unwrap();
    q.commit(k, 100).unwrap();
    assert_eq!(q.global_usage(), (800, 0));
    assert_eq!(q.free(1, 300), 300);
    assert!(q.reserve(1, 600).is_ok());
}

#[test]
fn global_exhaustion_rejects_without_latching_and_partial_commit_refunds() {
    let mut q = quota(1000, 1000);
    let a = q.reserve(1, 600).unwrap();
    assert_eq!(
        q.reserve(2, 500),
        Err(SpaceQuotaError::GlobalExhausted { requested: 500 })
    );
    assert_eq!(q.global_usage(), (0, 600));
    q.commit(a, 450).unwrap();
    assert_eq!(q.global_usage(), (450, 0));
    let b = q.reserve(2, 500).unwrap();
    assert!(q.reserve(2, 100).is_err());
    q.abort(b).unwrap();
    assert_eq!(q.global_usage(), (450, 0));
}

#[test]
fn commit_validates_actual_and_each_charge_settles_once() {
    let mut q = quota(1000, 1000);
    let c = q.reserve(1, 100).unwrap();
    assert_eq!(q.commit(c, 101), Err(SpaceQuotaError::InvalidActual));
    assert_eq!(q.global_usage(), (0, 100));
    q.commit(c, 64).unwrap();
    assert_eq!(
        q.abort(c),
        Err(SpaceQuotaError::UnknownReservation { id: c.id() })
    );
    assert_eq!(q.usage(1).unwrap().committed, 64);
    assert_eq!(q.usage(1).unwrap().allocated_bytes, 64);
}

#[test]
fn kernel_domain_bypasses_per_domain_but_counts_global() {
    let mut q = quota(100, 500);
    let k = q.reserve(KERNEL_DOMAIN, 400).unwrap();
    assert!(q.reserve(1, 100).is_ok());
    assert_eq!(
        q.reserve(2, 1),
        Err(SpaceQuotaError::GlobalExhausted { requested: 1 })
    );
    q.abort(k).unwrap();
    assert!(q.reserve(2, 1).is_ok());
}

#[test]
fn free_never_borrows_from_other_domains() {
    let mut q = quota(1000, 1000);
    let a = q.reserve(1, 100).unwrap();
    q.commit(a, 100).unwrap();
    let b = q.reserve(2, 200).unwrap();
    q.commit(b, 200).unwrap();
    assert_eq!(q.free(1, 999), 100);
    assert_eq!(q.global_usage(), (200, 0));
    assert_eq!(q.usage(1).unwrap().committed, 0);
    assert_eq!(q.usage(2).unwrap().committed, 200);
}

#[test]
fn domain_exit_reclaims_pending_but_keeps_committed_objects() {
    let mut q = quota(1000, 2000);
    let committed = q.reserve(1, 300).unwrap();
    q.commit(committed, 300).unwrap();
    let pending = q.reserve(1, 400).unwrap();
    assert_eq!(q.active_reservations(), 1);
    assert_eq!(q.reclaim_domain(1), 1);
    assert_eq!(q.global_usage(), (300, 0));
    assert_eq!(q.usage(1).unwrap().abandoned_reservations, 1);
    assert_eq!(
        q.commit(pending, 400),
        Err(SpaceQuotaError::UnknownReservation { id: pending.id() })
    );
    assert_eq!(q.free(1, 300), 300);
    assert_eq!(q.global_usage(), (0, 0));
}

#[test]
fn domain_and_reservation_slots_are_reused_and_tables_have_distinct_errors() {
    let mut q = quota(1_000_000, 10_000_000);
    for domain in 1..=MAX_SPACE_DOMAINS as u64 {
        let c = q.reserve(domain, 10).unwrap();
        q.commit(c, 10).unwrap();
    }
    // 所有槽都有已提交占用时是新域的表满，不静默丢账。
    assert_eq!(
        q.reserve(MAX_SPACE_DOMAINS as u64 + 1, 10),
        Err(SpaceQuotaError::DomainTableFull)
    );
    // 释放一个域后其槽可复用，旧域用量视图重置。
    assert_eq!(q.free(1, 10), 10);
    let next = q.reserve(MAX_SPACE_DOMAINS as u64 + 1, 10).unwrap();
    assert!(next.is_active());
    assert_eq!(q.usage(1), None);
    q.abort(next).unwrap();

    let mut pending = Vec::new();
    for _ in 0..MAX_SPACE_RESERVATIONS {
        pending.push(q.reserve(2, 1).unwrap());
    }
    assert_eq!(q.reserve(2, 1), Err(SpaceQuotaError::ReservationTableFull));
    q.abort(pending[0]).unwrap();
    assert!(q.reserve(2, 1).is_ok());
}
