#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
// framekernel 边界（SPEC-076/079）：本 crate 为上层机制，**零 unsafe**（含测试代码），全部
// 硬件触面收敛进唯一信任面 `prima-x86_64-ostd`。本 crate 内不存在任何 `#[allow(unsafe_code)]`。
#![deny(unsafe_code)]

pub mod acpi;
pub mod arena;
pub mod bootstrap;
pub mod cap_view;
pub mod cow;
pub mod cpu;
#[cfg(any(
    feature = "ipi-probe",
    feature = "tlb-probe",
    feature = "entry-percpu-probe",
    feature = "sched-percpu-probe"
))]
pub mod diagnostics;
pub mod exc;
#[doc(hidden)]
pub mod exec;
pub mod fault;
pub mod frames;
pub mod gdt;
pub mod group;
pub use prima_kernel_core::handle;
pub mod idt;
pub mod iommu;
#[cfg(all(feature = "ipi-probe", feature = "tlb-probe"))]
compile_error!("ipi-probe and tlb-probe both borrow IRQ15 and cannot be enabled together");
pub mod irq;
pub mod mem;
pub mod msr;
pub use prima_kernel_core::namespace;
pub mod preempt;
#[cfg(feature = "smp-diagnostics")]
pub mod progress;
pub mod quota;
#[cfg(feature = "r1-p6-probe")]
pub mod r1_p6;
pub use prima_kernel_core::rights;
pub mod sched;
#[cfg(feature = "shootdown-probe")]
#[path = "diagnostics/shootdown.rs"]
pub mod shootdown;
#[doc(hidden)]
pub mod signal;
#[cfg(feature = "smp-ap")]
pub mod smp;
#[cfg(feature = "smp-runtime")]
pub mod smp_runtime;
#[cfg(any(feature = "shootdown-probe", feature = "percpu-sched"))]
pub mod stop;
pub mod syscall;
#[cfg(test)]
pub mod test_support;
pub mod time;
pub mod tlb;
#[cfg(feature = "topology")]
pub mod topology;
pub mod user;
pub mod vspace;

pub mod fork_tx;
