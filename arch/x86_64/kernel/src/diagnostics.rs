//! Published once by the BSP before enabling interrupts or starting APs.
//! No lock or allocation on the IRQ and scheduler paths.
use prima_x86_64_ostd::sync::Once;
pub struct Hooks {
    #[cfg(feature = "ipi-probe")]
    pub ipi_enable_local: fn(),
    #[cfg(feature = "ipi-probe")]
    pub ipi_interrupt: fn(),
    #[cfg(feature = "ipi-probe")]
    pub ipi_prepare: fn(u64, u32),
    #[cfg(feature = "tlb-probe")]
    pub tlb_ap_arm: fn(usize),
    #[cfg(feature = "tlb-probe")]
    pub tlb_enable_local: fn(),
    #[cfg(feature = "tlb-probe")]
    pub tlb_interrupt: fn(),
    #[cfg(feature = "tlb-probe")]
    pub tlb_prepare_lapic: fn(u64),
    #[cfg(feature = "tlb-probe")]
    pub tlb_prepare_window: fn(u64) -> Result<(), &'static str>,
    #[cfg(feature = "entry-percpu-probe")]
    pub entry_run_local: fn(usize, u64, u64),
    #[cfg(feature = "entry-percpu-probe")]
    pub entry_run_user_local: fn(usize, u64, u32) -> !,
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_placement_mask: u32,
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_ap_enter: fn(usize) -> !,
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_note_ap_entry: fn(usize, u32),
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_note_resume: fn(usize),
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_note_sched_err: fn(usize, u32),
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_note_stage: fn(usize, u32),
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_note_task: fn(usize, u32),
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_tick: fn(usize),
    #[cfg(feature = "sched-percpu-probe")]
    pub sched_poll: fn(),
}
static HOOKS: Once<Hooks> = Once::new();

pub fn install(hooks: Hooks) {
    assert!(HOOKS.set(hooks).is_ok());
}

pub(crate) fn hooks() -> &'static Hooks {
    HOOKS.get().expect("missing diagnostic hooks")
}

#[cfg(any(feature = "ipi-probe", feature = "tlb-probe"))]
pub fn enable_lapic(lapic: u64) {
    crate::smp::enable_lapic(lapic)
}
#[cfg(any(feature = "ipi-probe", feature = "tlb-probe"))]
pub fn poll_bounded(limit: u32, ready: impl FnMut() -> bool) -> bool {
    crate::smp::poll_bounded(limit, ready)
}
#[cfg(any(feature = "ipi-probe", feature = "tlb-probe"))]
pub fn send_ipi(lapic: u64, apic_id: u32, command: u32) -> Result<(), crate::smp::ApError> {
    crate::smp::send_ipi(lapic, apic_id, command)
}
#[cfg(feature = "sched-percpu-probe")]
pub fn member_stops(value: usize) -> u32 {
    crate::stop::member_stops(value)
}
#[cfg(feature = "sched-percpu-probe")]
pub fn is_terminating(value: u32) -> bool {
    crate::sched::is_terminating(value)
}
#[cfg(feature = "sched-percpu-probe")]
pub fn mark_terminating(value: u32) {
    crate::sched::mark_terminating(value)
}
#[cfg(feature = "sched-percpu-probe")]
pub fn clear_terminating(value: u32) {
    crate::sched::clear_terminating(value)
}
