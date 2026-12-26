//! Host state-machine regression for R1: normal high-sequence continuation must
//! not be rejected by the absolute skip bound, while a genuinely large skip is
//! refused without rewinding the client's completed position.

use prima_runtime::async_batch::{CREDITS, Claim, Producer, Session};
use prima_runtime::recovery::{MAX_RECOVERY_SKIP, continue_sequence, recovery_skip_target};

#[test]
fn ten_thousand_fault_free_batches_never_hit_the_skip_bound() {
    let mut producer = Producer::new(1);
    let mut session = Session::new(1);
    let mut completed = 0u64;
    let mut next_seq = 1u64;
    for _ in 0..10_000 {
        let seq = continue_sequence(next_seq, 0);
        let target = recovery_skip_target(seq, completed)
            .unwrap_or_else(|| panic!("normal continuation rejected at seq {seq}"));
        assert_eq!(target, seq - 1);
        assert_eq!(
            target, completed,
            "a synchronous one-request client has zero skip span"
        );
        let ordinal = producer.next_publish().unwrap();
        assert_eq!(ordinal, seq - 1);
        assert!(producer.commit_publish(seq));
        session.publish(1, ordinal + 1).unwrap();
        assert_eq!(session.claim(), Claim::Execute(ordinal));
        assert_eq!(session.complete(), Some(ordinal));
        producer.observe(ordinal + 1).unwrap();
        completed = ordinal + 1;
        assert_eq!(completed, seq);
        next_seq = seq + 1;
    }
    assert_eq!(completed, 10_000);
    assert_eq!(next_seq, 10_001);
    assert_eq!(recovery_skip_target(next_seq, completed), Some(10_000));
    assert!(producer.drained());
    assert_eq!(session.close(), Ok(()));
}

#[test]
fn high_sequence_small_spans_pass_and_oversized_skip_is_refused_without_rewind() {
    assert_eq!(recovery_skip_target(1026, 1025), Some(1025));
    assert_eq!(recovery_skip_target(50_001, 50_000), Some(50_000));
    assert_eq!(recovery_skip_target(50_101, 50_000), Some(50_100));
    assert_eq!(
        recovery_skip_target(50_000 + MAX_RECOVERY_SKIP + 1, 50_000),
        Some(50_000 + MAX_RECOVERY_SKIP)
    );
    assert_eq!(
        recovery_skip_target(50_000 + MAX_RECOVERY_SKIP + 2, 50_000),
        None,
        "a real skip larger than MAX_RECOVERY_SKIP is an explicit refusal"
    );

    // A refused skip leaves the continuation sequence and completed cursor alone:
    // the caller returns an error and never moves `completed` backwards or reuses
    // an old identity.
    let completed = 50_000u64;
    let watermark = 50_000 + MAX_RECOVERY_SKIP + 50;
    let next_seq = continue_sequence(completed + 1, watermark);
    assert_eq!(next_seq, watermark);
    assert_eq!(recovery_skip_target(next_seq, completed), None);
    assert_eq!(completed, 50_000);
    assert_eq!(continue_sequence(completed + 1, 50_000), 50_001);
}

#[test]
fn bounded_skip_is_chunked_within_the_session_credit_window() {
    let mut producer = Producer::new(9);
    let mut session = Session::new(9);
    let target = MAX_RECOVERY_SKIP;
    let mut completed = 0u64;
    let mut chunks = 0u64;
    while completed < target {
        let end = (completed + CREDITS).min(target);
        assert_eq!(producer.next_publish(), Some(completed));
        assert!(producer.commit_publish(end));
        session.publish(9, end).unwrap();
        for ordinal in completed..end {
            assert_eq!(session.claim(), Claim::Execute(ordinal));
            assert_eq!(session.complete(), Some(ordinal));
        }
        producer.observe(end).unwrap();
        completed = end;
        chunks += 1;
    }
    assert_eq!(completed, target);
    assert_eq!(chunks, target / CREDITS);
    assert!(producer.drained());
    assert_eq!(session.close(), Ok(()));
}
