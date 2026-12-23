#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
// framekernel 边界（SPEC-076/079）：本 crate 为上层机制，**零 unsafe**（含测试代码），全部
// 硬件触面收敛进唯一信任面 `prima-ostd`。本 crate 内不存在任何 `#[allow(unsafe_code)]`。
#![deny(unsafe_code)]

pub mod acpi;
pub mod arena;
pub mod bootstrap;
pub mod cap_view;
pub mod cow;
pub mod cpu;
#[cfg(feature = "entry-percpu-probe")]
#[path = "../../probe/src/entry_probe.rs"]
pub mod entry_probe;
pub mod exc;
#[doc(hidden)]
pub mod exec;
pub mod fault;
pub mod frames;
pub mod gdt;
pub mod group;
pub mod handle;
pub mod idt;
pub mod iommu;
#[cfg(feature = "ipi-probe")]
#[path = "../../probe/src/ipi_probe.rs"]
pub mod ipi_probe;
#[cfg(all(feature = "ipi-probe", feature = "tlb-probe"))]
compile_error!("ipi-probe and tlb-probe both borrow IRQ15 and cannot be enabled together");
pub mod irq;
pub mod mem;
pub mod msr;
pub mod namespace;
#[cfg(feature = "gs-probe")]
#[path = "../../probe/src/nmi_probe.rs"]
pub mod nmi_probe;
pub mod preempt;
#[cfg(feature = "smp-diagnostics")]
pub mod progress;
pub mod quota;
pub mod rights;
pub mod sched;
#[cfg(feature = "sched-percpu-probe")]
#[path = "../../probe/src/sched_probe.rs"]
pub mod sched_probe;
#[cfg(feature = "shootdown-probe")]
#[path = "../../probe/src/shootdown_probe.rs"]
pub mod shootdown_probe;
#[doc(hidden)]
pub mod signal;
#[cfg(feature = "smp-ap")]
pub mod smp;
#[cfg(feature = "smp-probe")]
#[path = "../../probe/src/smp_probe.rs"]
pub mod smp_probe;
#[cfg(feature = "smp-runtime")]
pub mod smp_runtime;
#[cfg(any(feature = "shootdown-probe", feature = "percpu-sched"))]
pub mod stop;
pub mod syscall;
#[cfg(test)]
pub mod test_support;
pub mod time;
pub mod tlb;
#[cfg(feature = "tlb-probe")]
#[path = "../../probe/src/tlb_probe.rs"]
pub mod tlb_probe;
pub mod user;
pub mod vspace;

pub mod fork_tx;
