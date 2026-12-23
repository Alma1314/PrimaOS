#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "entry-percpu-probe")]
pub mod entry_probe;
#[cfg(feature = "ipi-probe")]
pub mod ipi_probe;
#[cfg(feature = "gs-probe")]
pub mod nmi_probe;
#[cfg(feature = "sched-percpu-probe")]
pub mod sched_probe;
#[cfg(feature = "shootdown-probe")]
pub mod shootdown_probe;
#[cfg(feature = "tlb-probe")]
pub mod tlb_probe;
#[cfg(any(
    feature = "ipi-probe",
    feature = "tlb-probe",
    feature = "entry-percpu-probe",
    feature = "sched-percpu-probe"
))]
pub fn install() {
    prima_x86_64_kernel::diagnostics::install(prima_x86_64_kernel::diagnostics::Hooks {
        #[cfg(feature = "ipi-probe")]
        ipi_enable_local: ipi_probe::enable_local,
        #[cfg(feature = "ipi-probe")]
        ipi_interrupt: ipi_probe::interrupt,
        #[cfg(feature = "ipi-probe")]
        ipi_prepare: ipi_probe::prepare,
        #[cfg(feature = "tlb-probe")]
        tlb_ap_arm: tlb_probe::ap_arm,
        #[cfg(feature = "tlb-probe")]
        tlb_enable_local: tlb_probe::enable_local,
        #[cfg(feature = "tlb-probe")]
        tlb_interrupt: tlb_probe::interrupt,
        #[cfg(feature = "tlb-probe")]
        tlb_prepare_lapic: tlb_probe::prepare_lapic,
        #[cfg(feature = "tlb-probe")]
        tlb_prepare_window: tlb_probe::prepare_window,
        #[cfg(feature = "entry-percpu-probe")]
        entry_run_local: entry_probe::run_local,
        #[cfg(feature = "entry-percpu-probe")]
        entry_run_user_local: entry_probe::run_user_local,
        #[cfg(feature = "sched-percpu-probe")]
        sched_placement_mask: (1 << sched_probe::PARTICIPANTS) - 1,
        #[cfg(feature = "sched-percpu-probe")]
        sched_ap_enter: sched_probe::ap_enter,
        #[cfg(feature = "sched-percpu-probe")]
        sched_note_ap_entry: sched_probe::note_ap_entry,
        #[cfg(feature = "sched-percpu-probe")]
        sched_note_resume: sched_probe::note_resume,
        #[cfg(feature = "sched-percpu-probe")]
        sched_note_sched_err: sched_probe::note_sched_err,
        #[cfg(feature = "sched-percpu-probe")]
        sched_note_stage: sched_probe::note_stage,
        #[cfg(feature = "sched-percpu-probe")]
        sched_note_task: sched_probe::note_task,
        #[cfg(feature = "sched-percpu-probe")]
        sched_tick: sched_probe::tick,
        #[cfg(feature = "sched-percpu-probe")]
        sched_poll: sched_probe::poll,
    });
}
