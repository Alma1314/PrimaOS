//! 7-H 有界 COMPAT-TEST 宿主参考模型测试：固定观察语法与关键语义结果。

use prima_cosir::a64_compat::reference_trace;

#[test]
fn reference_trace_is_deterministic_and_well_formed() {
    let first = reference_trace();
    let second = reference_trace();
    assert_eq!(first, second, "reference observation must be deterministic");
    assert!(first.iter().all(|line| line.starts_with("A64|")));
    assert_eq!(first.first().unwrap(), "A64|boot|status=0");
    assert_eq!(first.last().unwrap(), "A64|frames_balanced|status=0");
    assert_eq!(
        first
            .iter()
            .filter(|line| line.starts_with("A64|fault_isolated|"))
            .count(),
        1,
        "one isolated fault expected"
    );
}

#[test]
fn reference_observations_cover_mechanisms_and_denials() {
    let trace = reference_trace();
    let expect = [
        "A64|cap_derive_escalate|status=-13",
        "A64|cap_parent_dropped|status=-2",
        "A64|cap_child_revoked|status=-2",
        "A64|cap_wrong_owner|status=-13",
        "A64|mem_read_page0|status=287454020",
        "A64|mem_map_overlap|status=-13",
        "A64|mem_ro_derive_nomap|status=-13",
        "A64|mem_seg_dead_destroy|status=-13",
        "A64|fault_isolated|status=0",
        "A64|mem_isolation_secret|status=305441741",
        "A64|ipc_send_no_right|status=-13",
        "A64|ipc_send_wrong_receiver|status=-13",
        "A64|ipc_recv_payload|status=305419896",
        "A64|ipc_recv_nonblock_empty|status=-11",
        "A64|sched_preempt_progress|status=0",
        "A64|exit_child_alive|status=5",
        "A64|exit_child_cap_dead|status=-13",
    ];
    for line in expect {
        assert!(trace.iter().any(|actual| actual == line), "missing {line}");
    }
}
