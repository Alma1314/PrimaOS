//! P5-4-2：跨 CPU 单页失效（TLB shootdown）协议探针。
//!
//! 在 BSP 根的高半区建立一页共享窗口（PML4 槽 508），AP 根在 SIPI 前复制同一
//! 上级页表项，故 BSP 改写叶 PTE 与 AP 观察到的是同一张页表。AP 先触摸该页建立
//! 旧翻译并停放；BSP 改写 PTE 后用单调 generation 发布请求、定向 IPI，目标在
//! handler 内先读旧值、`invlpg`、再读新值并确认。BSP 只做有界轮询，超时即失败，
//! 不持锁、不静默成功；确认前不回收或复用被失效的帧。
//!
//! 边界：单页、单请求在途、CPL0 探针镜像；不接调度、COW、fork/exec/exit 或
//! 共享 root 并行的运行期路径。generation 只防迟到/重复确认，不是完整撤销协议。

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use prima_x86_64_kernel::tlb::{acked, should_service, ticket_complete};

const VECTOR: u32 = 0x2f; // 与 P5-4-1 相同的固定 DPL0 门；仅本镜像借用 IRQ15。
const EOI: u64 = 0xb0;
const POLL_LIMIT: u32 = 10_000_000;
/// 高半区专用窗口（PML4 槽 508）；使用前要求该槽为空。
const TEST_VA: u64 = 0xffff_fd80_0000_0000;
const MARK_A: u64 = 0x544c_425f_4f4c_4441; // "TLB_OLDA"
const MARK_B: u64 = 0x544c_425f_4e45_5742; // "TLB_NEWB"
/// 探针帧的保留归属标签；不经 Capability 暴露。
const FRAME_SEGMENT: u32 = u32::MAX - 1;

static LAPIC: AtomicU64 = AtomicU64::new(0);
static PHYS_OFFSET: AtomicU64 = AtomicU64::new(0);
static FRAME_A: AtomicU64 = AtomicU64::new(0);
static FRAME_B: AtomicU64 = AtomicU64::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static ARMED: AtomicU32 = AtomicU32::new(0);
static SILENT: AtomicBool = AtomicBool::new(false);
static NEXT_GEN: AtomicU64 = AtomicU64::new(0);
static GEN: [AtomicU64; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU64::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static SEEN: [AtomicU64; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU64::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static ACKED: [AtomicU64; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU64::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static PRE: [AtomicU64; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU64::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static POST: [AtomicU64; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU64::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static BASELINE: [AtomicU64; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU64::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static INVALIDATIONS: [AtomicU32; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU32::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static RECEIVED: [AtomicU32; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU32::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];
static DUPLICATES: [AtomicU32; prima_x86_64_kernel::cpu::local::MAX_CPUS] =
    [const { AtomicU32::new(0) }; prima_x86_64_kernel::cpu::local::MAX_CPUS];

/// 在 BSP 根上建立共享测试窗口；必须在 [`prima_x86_64_kernel::smp::start_aps`] 复制 AP 根之前调用。
pub(crate) fn prepare_window(phys_offset: u64) -> Result<(), &'static str> {
    let root = prima_x86_64_kernel::cpu::cr3_phys();
    let slot = (TEST_VA >> 39) & 0x1ff;
    if prima_x86_64_ostd::mm::read_u64(prima_x86_64_kernel::mem::phys_to_virt(
        root + slot * 8,
        phys_offset,
    )) & 1
        != 0
    {
        return Err("tlb-window-occupied");
    }
    prima_x86_64_kernel::frames::open_segment(
        FRAME_SEGMENT,
        prima_x86_64_kernel::frames::Pool::Cpu,
    )
    .map_err(|_| "tlb-frame-segment")?;
    let a = prima_x86_64_kernel::frames::allocate_for_segment(FRAME_SEGMENT)
        .map_err(|_| "tlb-frame")?;
    let b = prima_x86_64_kernel::frames::allocate_for_segment(FRAME_SEGMENT)
        .map_err(|_| "tlb-frame")?;
    let map = |phys: u64| prima_x86_64_kernel::mem::phys_to_virt(phys, phys_offset);
    prima_x86_64_ostd::mm::write_u64(map(a), MARK_A);
    prima_x86_64_ostd::mm::write_u64(map(b), MARK_B);
    prima_x86_64_kernel::vspace::map_4k(
        root,
        TEST_VA,
        map,
        || prima_x86_64_kernel::frames::allocate_table_frame().ok(),
        a,
        true,
        false,
        |frame| {
            let _ = prima_x86_64_kernel::frames::release_table_frame(frame);
        },
    )
    .map_err(|_| "tlb-window-map")?;
    PHYS_OFFSET.store(phys_offset, Ordering::Relaxed);
    FRAME_A.store(a, Ordering::Relaxed);
    FRAME_B.store(b, Ordering::Relaxed);
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

/// LAPIC 窗口在 [`prima_x86_64_kernel::smp::start_aps`] 内映射后提供给 AP 与 handler。
pub(crate) fn prepare_lapic(lapic: u64) {
    LAPIC.store(lapic, Ordering::Relaxed);
}

pub(crate) fn enable_local() {
    prima_x86_64_kernel::diagnostics::enable_lapic(LAPIC.load(Ordering::Relaxed));
}

/// AP 在停放前触摸测试页，使本 CPU 持有旧翻译；随后发布已就绪位。
pub(crate) fn ap_arm(cpu: usize) {
    BASELINE[cpu].store(prima_x86_64_ostd::mm::read_u64(TEST_VA), Ordering::Relaxed);
    ARMED.fetch_or(1u32 << cpu, Ordering::SeqCst);
}

/// IPI handler：先观测旧翻译，再 `invlpg` 并观测新翻译；只有更新的代次才确认。
pub(crate) fn interrupt() {
    let cpu = prima_x86_64_kernel::cpu::local::current_index();
    let lapic = LAPIC.load(Ordering::Relaxed);
    RECEIVED[cpu].fetch_add(1, Ordering::SeqCst);
    prima_x86_64_ostd::mm::write_u32(lapic + EOI, 0);
    let request = GEN[cpu].load(Ordering::Acquire);
    if should_service(request, SEEN[cpu].load(Ordering::Acquire)) {
        let pre = prima_x86_64_ostd::mm::read_u64(TEST_VA);
        prima_x86_64_ostd::arch::invlpg(TEST_VA);
        let post = prima_x86_64_ostd::mm::read_u64(TEST_VA);
        PRE[cpu].store(pre, Ordering::Relaxed);
        POST[cpu].store(post, Ordering::Relaxed);
        SEEN[cpu].store(request, Ordering::Release);
        INVALIDATIONS[cpu].fetch_add(1, Ordering::SeqCst);
        if !SILENT.load(Ordering::SeqCst) {
            ACKED[cpu].store(request, Ordering::Release);
        }
    } else if request != 0 {
        DUPLICATES[cpu].fetch_add(1, Ordering::SeqCst);
    }
}

/// 本切片的有界见证；由调用方写入串口协议行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlbWitness {
    pub cpus: u32,
    pub rounds: u32,
    pub invalidated: u32,
    pub stale_pre: u32,
    pub fresh_post: u32,
    pub duplicate_ignored: u32,
    pub ack_timeout: u32,
}

/// BSP 以 IF=0 进入；每个 AP 依次做 A→B 与 B→A 两轮失效，再验证重复投递幂等，
/// 最后用一次受控静默确认反例要求超时。返回 Ok 表示所有观察都符合冻结语义。
pub fn run(
    report: &prima_x86_64_kernel::topology::Report,
    aps: u32,
) -> Result<TlbWitness, &'static str> {
    if cfg!(feature = "entry-percpu-probe") {
        return Err("tlb-feature-conflict");
    }
    if !READY.load(Ordering::Relaxed) {
        return Err("tlb-window-missing");
    }
    if aps == 0 || aps >= prima_x86_64_kernel::cpu::local::MAX_CPUS as u32 {
        return Err("tlb-cpu-count");
    }
    if prima_x86_64_kernel::smp::online_mask() != (1u32 << (aps + 1)) - 1 {
        return Err("tlb-active-set");
    }
    wait_armed(aps)?;
    for cpu in 1..=aps as usize {
        if BASELINE[cpu].load(Ordering::Relaxed) != MARK_A {
            return Err("tlb-baseline");
        }
    }

    let lapic = LAPIC.load(Ordering::Relaxed);
    let mut invalidated = 0u32;
    let mut stale_pre = 0u32;
    let mut fresh_post = 0u32;
    let mut last_ticket = 0u64;
    // 每轮改写一次共享 PTE，把同一 ticket 广播给所有活动 AP；全部确认后才算完成。
    for (from, to) in [(MARK_A, MARK_B), (MARK_B, MARK_A)] {
        let frame = if to == MARK_A {
            FRAME_A.load(Ordering::Relaxed)
        } else {
            FRAME_B.load(Ordering::Relaxed)
        };
        let ticket = NEXT_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        remap(frame)?;
        let mut before = [0u32; prima_x86_64_kernel::cpu::local::MAX_CPUS];
        for cpu in 1..=aps as usize {
            before[cpu] = INVALIDATIONS[cpu].load(Ordering::SeqCst);
            GEN[cpu].store(ticket, Ordering::Release);
            prima_x86_64_kernel::diagnostics::send_ipi(
                lapic,
                apic_for(report, cpu as u32)?,
                VECTOR,
            )
            .map_err(|_| "tlb-icr-timeout")?;
        }
        let mut acks = [0u64; prima_x86_64_kernel::cpu::local::MAX_CPUS];
        for cpu in 1..=aps as usize {
            if !wait_ack(cpu, ticket) {
                return Err("tlb-ack-timeout");
            }
            acks[cpu] = ACKED[cpu].load(Ordering::Acquire);
            if PRE[cpu].load(Ordering::Acquire) != from {
                return Err("tlb-stale-pre");
            }
            if POST[cpu].load(Ordering::Acquire) != to {
                return Err("tlb-fresh-post");
            }
            if INVALIDATIONS[cpu].load(Ordering::SeqCst) != before[cpu] + 1 {
                return Err("tlb-invalidation-count");
            }
            invalidated += 1;
            stale_pre += 1;
            fresh_post += 1;
        }
        if !ticket_complete(ticket, &acks[1..=aps as usize]) {
            return Err("tlb-ticket-incomplete");
        }
        last_ticket = ticket;
    }

    // 同代次重投递：目标必须只计重复，不得再次失效或确认新 ticket。
    let first = apic_for(report, 1)?;
    let seen_before = INVALIDATIONS[1].load(Ordering::SeqCst);
    let received_before = RECEIVED[1].load(Ordering::SeqCst);
    let duplicates_before = DUPLICATES[1].load(Ordering::SeqCst);
    prima_x86_64_kernel::diagnostics::send_ipi(lapic, first, VECTOR)
        .map_err(|_| "tlb-icr-timeout")?;
    if !wait_received(1, received_before + 1) {
        return Err("tlb-duplicate-not-received");
    }
    if INVALIDATIONS[1].load(Ordering::SeqCst) != seen_before
        || DUPLICATES[1].load(Ordering::SeqCst) != duplicates_before + 1
    {
        return Err("tlb-duplicate-reprocessed");
    }

    // 受控反例：目标执行失效但不确认；发起方必须以超时失败结束，不得静默成功。
    SILENT.store(true, Ordering::SeqCst);
    let ticket = last_ticket + 1;
    let frame = if PRE[1].load(Ordering::Acquire) == MARK_A {
        FRAME_B.load(Ordering::Relaxed)
    } else {
        FRAME_A.load(Ordering::Relaxed)
    };
    remap(frame)?;
    GEN[1].store(ticket, Ordering::Release);
    let invalidations_before = INVALIDATIONS[1].load(Ordering::SeqCst);
    prima_x86_64_kernel::diagnostics::send_ipi(lapic, first, VECTOR)
        .map_err(|_| "tlb-icr-timeout")?;
    if wait_ack(1, ticket) {
        return Err("tlb-timeout-negative");
    }
    if INVALIDATIONS[1].load(Ordering::SeqCst) != invalidations_before + 1 {
        return Err("tlb-timeout-not-executed");
    }

    Ok(TlbWitness {
        cpus: aps + 1,
        rounds: aps * 2,
        invalidated,
        stale_pre,
        fresh_post,
        duplicate_ignored: 1,
        ack_timeout: 1,
    })
}

fn apic_for(
    report: &prima_x86_64_kernel::topology::Report,
    index: u32,
) -> Result<u32, &'static str> {
    let mut current = 0u32;
    for order in 0..report.topology.count() {
        let apic = report.topology.apic_id(order).ok_or("tlb-topology")?;
        if apic == report.bsp_apic_id {
            continue;
        }
        current += 1;
        if current == index {
            return Ok(apic);
        }
    }
    Err("tlb-topology")
}

fn wait_armed(aps: u32) -> Result<(), &'static str> {
    let expected = ((1u32 << (aps + 1)) - 1) & !1;
    if prima_x86_64_kernel::diagnostics::poll_bounded(POLL_LIMIT, || {
        ARMED.load(Ordering::SeqCst) & expected == expected
    }) {
        Ok(())
    } else {
        Err("tlb-arm-timeout")
    }
}

fn wait_ack(cpu: usize, ticket: u64) -> bool {
    prima_x86_64_ostd::arch::sti();
    let done = prima_x86_64_kernel::diagnostics::poll_bounded(POLL_LIMIT, || {
        acked(ticket, ACKED[cpu].load(Ordering::Acquire))
    });
    prima_x86_64_ostd::arch::cli();
    done
}

fn wait_received(cpu: usize, expected: u32) -> bool {
    prima_x86_64_ostd::arch::sti();
    let done = prima_x86_64_kernel::diagnostics::poll_bounded(POLL_LIMIT, || {
        RECEIVED[cpu].load(Ordering::SeqCst) >= expected
    });
    prima_x86_64_ostd::arch::cli();
    done
}

fn remap(frame: u64) -> Result<(), &'static str> {
    let offset = PHYS_OFFSET.load(Ordering::Relaxed);
    prima_x86_64_kernel::vspace::map_4k(
        prima_x86_64_kernel::cpu::cr3_phys(),
        TEST_VA,
        |phys| prima_x86_64_kernel::mem::phys_to_virt(phys, offset),
        || None,
        frame,
        true,
        false,
        |_| {},
    )
    .map_err(|_| "tlb-remap")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_generation_is_serviced() {
        assert!(!should_service(0, 0));
        assert!(should_service(1, 0));
        assert!(!should_service(1, 1));
        assert!(!should_service(1, 2));
    }

    #[test]
    fn late_or_old_acknowledgement_does_not_complete_a_ticket() {
        assert!(!acked(3, 2));
        assert!(acked(3, 3));
        assert!(acked(3, 4));
    }

    #[test]
    fn ticket_completes_only_after_every_target_acknowledges() {
        assert!(!ticket_complete(2, &[]));
        assert!(!ticket_complete(2, &[2, 1]));
        assert!(ticket_complete(2, &[2, 3]));
        assert!(ticket_complete(2, &[2]));
    }
}
