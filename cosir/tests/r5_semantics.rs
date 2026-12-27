//! R5 COSIR ↔ kernel semantics conformance inputs (host, MODEL-TEST scope).
//!
//! Same inputs as the kernel host tests and the Lean `Formal.AuthoritySlot`
//! anchors: authorization outcomes, `cap_drop`, slot/ID reuse representation,
//! allocation-failure boundaries, and namespace-destroy container retirement.
//! These host checks establish the cosir side of the comparison only; they do
//! not import or refine the kernel implementation.

use prima_cosir::abstract_ops::{DeriveError, derive_capability};
use prima_cosir::authority::{
    AuthorityError, cap_derive, cap_drop, locations_well_formed, ns_bind, ns_destroy, ns_resolve,
};
use prima_cosir::state::*;

fn fixture() -> State {
    let mut s = State::default();
    for task in 1..=3 {
        s.tasks.insert(
            task,
            Task {
                id: task,
                status: TaskStatus::Running,
                vspace: vec![],
                root_ns_cap: 0,
                kernel_resume_frame: None,
            },
        );
    }
    s.segments.insert(
        1,
        Segment {
            bytes: vec![],
            kernel_readable: true,
        },
    );
    s.namespaces.insert(1, Namespace);
    for (id, object, rights) in [
        (
            1,
            CapObject::Task(2),
            CAP_DERIVE | CAP_TASK_SEND | CAP_TASK_DESTROY,
        ),
        (
            2,
            CapObject::Segment(1),
            CAP_DERIVE | CAP_SEG_MAP_R | CAP_SEG_MAP_W,
        ),
        (
            3,
            CapObject::Namespace(1),
            CAP_DERIVE
                | CAP_NS_BIND
                | CAP_NS_UNBIND
                | CAP_NS_RESOLVE
                | CAP_NS_DESTROY
                | CAP_NS_MOUNT
                | CAP_NS_UNMOUNT,
        ),
        (
            4,
            CapObject::Task(3),
            CAP_DERIVE | CAP_TASK_SEND | CAP_TASK_DESTROY,
        ),
    ] {
        s.insert_capability(
            id,
            Capability {
                owner: 1,
                object,
                rights,
                active: true,
                parent: None,
            },
        );
        s.push_audit(
            Actor::Kernel,
            AuditKind::CapabilityMinted { cap: id, holder: 1 },
        );
    }
    assert!(locations_well_formed(&s));
    s
}

fn unchanged<T: std::fmt::Debug + PartialEq>(
    s: &mut State,
    error: T,
    f: impl FnOnce(&mut State) -> T,
) {
    let before = s.clone();
    assert_eq!(f(s), error);
    assert_eq!(*s, before);
}

#[test]
fn authorization_outcomes_and_state_deltas() {
    let mut s = fixture();
    // Success: one child record, one HeldBy position, one audit event.
    let derived = cap_derive(&mut s, 1, 2, CAP_SEG_MAP_R).expect("derive");
    assert_eq!(derived, 5);
    assert_eq!(s.capabilities[&derived].parent, Some(2));
    assert_eq!(s.capabilities[&derived].object, CapObject::Segment(1));
    assert_eq!(s.capabilities[&derived].rights, CAP_SEG_MAP_R);
    assert!(s.held(1, derived));
    assert!(matches!(
        s.audit.last().map(|e| &e.kind),
        Some(AuditKind::CapabilityDerived { cap, parent, .. }) if *cap == derived && *parent == 2
    ));
    assert!(locations_well_formed(&s));

    // Single-failure classes, each with an unchanged-state assertion.
    unchanged(&mut s, Err(AuthorityError::NotHeld), |s| {
        cap_derive(s, 2, 2, CAP_SEG_MAP_R)
    });
    unchanged(&mut s, Err(AuthorityError::InvalidCap), |s| {
        cap_derive(s, 1, 99, CAP_SEG_MAP_R)
    });
    unchanged(&mut s, Err(AuthorityError::MissingRight), |s| {
        cap_derive(s, 1, derived, CAP_SEG_MAP_R)
    });
    unchanged(&mut s, Err(AuthorityError::RightsExceeded), |s| {
        cap_derive(s, 1, 2, CAP_TASK_DESTROY)
    });
    // `WrongRightType` is defensive: unreachable in a well-formed state (§4.4),
    // since every right in a parent mask is already well typed for its object.
    s.segments.remove(&1);
    unchanged(&mut s, Err(AuthorityError::TargetDead), |s| {
        cap_derive(s, 1, 2, CAP_SEG_MAP_R)
    });
}

#[test]
fn drop_clears_single_position_keeps_child_and_protects_root() {
    let mut s = fixture();
    let child = cap_derive(&mut s, 1, 2, CAP_SEG_MAP_R | CAP_DERIVE).expect("child");
    assert_eq!(s.locations[&child], CapLocation::HeldBy(1));

    // Dropping the parent removes only the parent's position; child stays usable.
    cap_drop(&mut s, 1, 2).expect("drop parent");
    assert!(!s.locations.contains_key(&2));
    assert!(s.held(1, child));
    assert!(s.capabilities.contains_key(&2), "record must be retained");
    let grandchild = cap_derive(&mut s, 1, child, CAP_SEG_MAP_R).expect("child still usable");
    assert_eq!(s.capabilities[&grandchild].parent, Some(child));

    // Repeated drop / wrong holder fail without state change.
    unchanged(&mut s, Err(AuthorityError::NotHeld), |s| cap_drop(s, 1, 2));
    unchanged(&mut s, Err(AuthorityError::NotHeld), |s| cap_drop(s, 2, 3));

    // Structural root namespace capability is protected.
    s.tasks.get_mut(&1).unwrap().root_ns_cap = 3;
    unchanged(&mut s, Err(AuthorityError::StructuralCap), |s| {
        cap_drop(s, 1, 3)
    });
    s.tasks.get_mut(&1).unwrap().root_ns_cap = 0;

    // A stale token (dead target) may still be dropped (§4.5).
    s.segments.remove(&1);
    cap_drop(&mut s, 1, child).expect("stale token drop");
    assert!(!s.locations.contains_key(&child));
    assert!(locations_well_formed(&s));
}

#[test]
fn cosir_ids_are_not_reused_while_kernel_slots_bump_generation() {
    let mut s = fixture();
    let first = cap_derive(&mut s, 1, 2, CAP_SEG_MAP_R | CAP_DERIVE).expect("first");
    cap_drop(&mut s, 1, first).expect("drop");
    let second = cap_derive(&mut s, 1, 2, CAP_SEG_MAP_R | CAP_DERIVE).expect("second");
    assert_ne!(
        second, first,
        "COSIR W1: CapId is monotone and never reused"
    );
    assert!(second > first);
    // The old token has no position and cannot authorize or re-derive; its
    // append-only record remains (COSIR §4.3 stale-token rule).
    assert!(s.capabilities.contains_key(&first));
    assert!(!s.locations.contains_key(&first));
    unchanged(&mut s, Err(AuthorityError::NotHeld), |s| {
        cap_derive(s, 1, first, 0)
    });
    unchanged(&mut s, Err(AuthorityError::NotHeld), |s| {
        cap_drop(s, 1, first)
    });
    // Deriving from the new token allocates yet another fresh id.
    let child = cap_derive(&mut s, 1, second, CAP_SEG_MAP_R).expect("child");
    assert!(child > second);
    assert_eq!(s.capabilities[&child].parent, Some(second));
    assert!(locations_well_formed(&s));
}

#[test]
fn allocation_failure_boundaries_and_explicit_slot_checks_are_atomic() {
    let mut s = fixture();
    // Explicit-id CDT helper: occupied slot / order violation / missing Derive.
    unchanged(&mut s, Err(DeriveError::SlotOccupied), |s| {
        derive_capability(s, 1, 2)
    });
    unchanged(&mut s, Err(DeriveError::OrderViolation), |s| {
        derive_capability(s, 2, 1)
    });
    let child = cap_derive(&mut s, 1, 2, CAP_SEG_MAP_R).expect("child");
    unchanged(&mut s, Err(DeriveError::NoDeriveRight), |s| {
        derive_capability(s, child, child + 1)
    });
    // Host CapId overflow boundary: u32::MAX is the last issued id here; the
    // next allocation is refused with state unchanged. The kernel reserves
    // u32::MAX as the exhaustion boundary and refuses one id earlier.
    s.next_cap = u64::from(u32::MAX);
    let last = cap_derive(&mut s, 1, 2, 0).expect("last id");
    assert_eq!(last, u32::MAX);
    unchanged(&mut s, Err(AuthorityError::IdExhausted), |s| {
        cap_derive(s, 1, 2, 0)
    });
    assert!(s.locations.contains_key(&child));
}

#[test]
fn ns_destroy_retires_contained_token_without_touching_children() {
    let mut s = fixture();
    // Derive a child with Derive, then derive a grandchild from it, then bind
    // the child into the init namespace and destroy that namespace.
    let token = cap_derive(&mut s, 1, 2, CAP_DERIVE | CAP_SEG_MAP_R).expect("token");
    let grandchild = cap_derive(&mut s, 1, token, CAP_DERIVE | CAP_SEG_MAP_R).expect("grandchild");
    ns_bind(&mut s, 1, 3, "data/token", token).expect("bind");
    assert_eq!(
        s.locations[&token],
        CapLocation::InNamespace(1, "data/token".into())
    );
    unchanged(&mut s, Err(AuthorityError::NotHeld), |s| {
        cap_derive(s, 1, token, CAP_SEG_MAP_R)
    });

    // Structural root namespace capability blocks destruction.
    s.tasks.get_mut(&1).unwrap().root_ns_cap = 3;
    unchanged(&mut s, Err(AuthorityError::StructuralCap), |s| {
        ns_destroy(s, 1, 3)
    });
    s.tasks.get_mut(&1).unwrap().root_ns_cap = 0;

    ns_destroy(&mut s, 1, 3).expect("destroy namespace");
    // Contained token has no position; its derived child is untouched.
    assert!(!s.locations.contains_key(&token));
    assert!(s.capabilities.contains_key(&token));
    assert!(s.held(1, grandchild));
    assert!(!s.namespaces.contains_key(&1));
    // The grandchild still authorizes (derive with reduced rights).
    let leaf = cap_derive(&mut s, 1, grandchild, CAP_SEG_MAP_R).expect("child of retired token");
    assert_eq!(s.capabilities[&leaf].parent, Some(grandchild));
    assert!(locations_well_formed(&s));
    // A stale mount token cannot resolve through the destroyed namespace.
    assert!(ns_resolve(&mut s, 1, 3, "data/token", CAP_SEG_MAP_R).is_err());
}
