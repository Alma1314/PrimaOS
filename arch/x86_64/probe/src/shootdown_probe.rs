//! BSP verdict over the privileged shootdown fixture.
pub use prima_x86_64_kernel::shootdown::{Witness, note_aps, run};

pub fn evidence_ok(w: &Witness) -> bool {
    w.stale_pre == w.rounds
        && w.fresh_post == w.rounds
        && w.late_ack == w.rounds
        && w.duplicate_ignored == w.rounds
        && w.ack_timeout == 1
        && w.switch_safe == w.rounds
        && w.activate_wait == w.rounds
        && w.retire_safe == 1
        && w.stop_safe == w.rounds
        && w.cs_gate == w.rounds
        && w.output_cow == w.rounds
        && w.retire_hold == 1
        && w.replace_order == w.rounds
        && w.cap_quota == 1
        && w.task_quota == 1
        && w.queue_quota == 1
        && w.table_quota == 1
        && w.cpu_quota == 1
        && w.ack_deadline == 1
}
