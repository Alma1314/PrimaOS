//! STAB-1：跨 CPU TLB 失效（shootdown）协议。
//!
//! 维护每 CPU 当前根快照、保守远程目标集、单调 ticket、
//! 定向 IPI 与有界确认。STAB-1b 起接入 `memseg_map/unmap/protect`、
//! `vspace_access_enable` 与 COW 换叶路径；单核镜像 ONLINE 只有 BSP，目标集
//! 为空，不发 IPI、不改变默认事件。
//!
//! 目标集覆盖所有在线且根快照非零的远端 CPU，不沿快照走查页表：
//! 快照不保活表帧，远端换根/回收可能与目标选择并发。
//!
//! 确认前不回收：`unmap` 先取得目标集并暂缓表帧归还，确认后才释放。
//! 超时是内核不变量失败（fail-stop），不静默成功。
//!
//! IPI 只由 `smp-ap` 镜像发送；`sched-percpu-probe` 在启动完成后 `activate`
//! 并安装锁自旋钩子，使关中断自旋的 CPU 也能确认。

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};

use crate::cpu::local::MAX_CPUS;

/// 与 P5-4-1/P5-4-2 共用的固定 DPL0 门（IRQ15）；只在这些镜像借用。
#[cfg(feature = "smp-ap")]
pub(crate) const SHOOTDOWN_VECTOR: u32 = 0x2f;
/// LAPIC EOI 寄存器偏移。
#[cfg(all(
    feature = "percpu-sched",
    not(feature = "tlb-probe"),
    not(feature = "ipi-probe")
))]
const LAPIC_EOI: u64 = 0xb0;
/// 单次 IPI 携带的区间上限；更长的映射按此分块确认。
const MAX_RANGE_PAGES: usize = 256;
/// 有界自旋上限（迭代数，独立于 TSC）。
const POLL_LIMIT: u32 = 50_000_000;

/// 本 CPU 当前激活的页根（CR3 物理地址）；0 表示尚未记录/空闲。
static CURRENT_ROOT: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// 单调 ticket；0 保留为“无请求”。
static NEXT_TICKET: AtomicU64 = AtomicU64::new(0);
/// 在线 CPU 位图；bit0 = BSP（上电即在线）。
static ONLINE: AtomicU32 = AtomicU32::new(1);
/// 7-B 运行期统计（`smp-runtime` 见证）：非空发布的批次数、目标通知数、
/// 全部确认的批次数、激活等待次数与退休根回收数。
static SHOOTDOWN_BATCHES: AtomicU64 = AtomicU64::new(0);
static SHOOTDOWN_TARGETS: AtomicU64 = AtomicU64::new(0);
static SHOOTDOWN_CONFIRMED: AtomicU64 = AtomicU64::new(0);
static ACTIVATION_WAITS: AtomicU64 = AtomicU64::new(0);
static RETIRED_ROOTS_FREED: AtomicU64 = AtomicU64::new(0);

/// 运行期 TLB 统计快照：`(批次数, 目标通知数, 确认批次数, 激活等待, 回收退休根)`。
#[cfg(feature = "smp-runtime")]
pub(crate) fn runtime_stats() -> [u64; 5] {
    [
        SHOOTDOWN_BATCHES.load(Ordering::Relaxed),
        SHOOTDOWN_TARGETS.load(Ordering::Relaxed),
        SHOOTDOWN_CONFIRMED.load(Ordering::Relaxed),
        ACTIVATION_WAITS.load(Ordering::Relaxed),
        RETIRED_ROOTS_FREED.load(Ordering::Relaxed),
    ]
}

/// 每 CPU 待处理请求 ticket；目标在此发布后由 IPI 或自旋钩子服务。
static REQUEST: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// 已服务到的 ticket。
static SEEN: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// 已确认的 ticket。
static ACK: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// 待失效区间起点与页数（单批在途，由 SERIAL 串行）。
static REQ_BASE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static REQ_PAGES: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// 单批在途串行锁。
static SERIAL: AtomicBool = AtomicBool::new(false);
/// STAB-1e：正在被真实卸载的根（0 = 无）。激活该根的 CPU 等待卸载确认。
static MUTATION_ROOT: AtomicU64 = AtomicU64::new(0);
/// STAB-1f：等待所有 CPU 离开后才回收的根 PML4。
const MAX_RETIRED_ROOTS: usize = 16;
/// 页根地址低位空闲，用于标记正在独占检查/释放的槽并保留根身份。
const ROOT_CLAIMED: u64 = 1;
static RETIRED_ROOTS: [AtomicU64; MAX_RETIRED_ROOTS] =
    [const { AtomicU64::new(0) }; MAX_RETIRED_ROOTS];
/// 启动期关闭：GS 区/AP 尚未就绪时不允许读 `%gs` 或发 IPI。
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// STAB-1d 探针：抑制这些 CPU 的确认（缺确认反例）。
#[cfg(feature = "shootdown-probe")]
static PROBE_SUPPRESS: AtomicU32 = AtomicU32::new(0);
/// STAB-1d 探针：对这些 CPU 的下一份重复投递计数一次。
#[cfg(feature = "shootdown-probe")]
static PROBE_DUP_ARM: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "shootdown-probe")]
static PROBE_DUP: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// STAB-1p：在目标集走查之后、发布确认之前让 AP 并发激活的窗口。
#[cfg(feature = "shootdown-probe")]
static PROBE_REPLACE_ARM: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "shootdown-probe")]
static PROBE_REPLACE_REACHED: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "shootdown-probe")]
static PROBE_REPLACE_ARRIVED: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "shootdown-probe")]
static PROBE_REPLACE_EXPECT: AtomicU32 = AtomicU32::new(0);

/// 写 CR3 后记录本 CPU 的根（单核与每 CPU 调度路径共用）。
pub(crate) fn record_current(cpu: usize, _task: u32, root: u64) {
    if cpu < MAX_CPUS {
        CURRENT_ROOT[cpu].store(root, Ordering::Release);
    }
}

/// 调度恢复写 CR3 后调用：发布根，并在该根正被卸载时等到确认完成。
///
/// 发布后先用 `SeqCst` 栅栏确保其它 CPU 的目标走查能看到本根，再等待
/// `MUTATION_ROOT` 清空；等待期间仍服务其它 CPU 的失效请求。这样“目标集计算
/// 之后、PTE 清除之前”新进入该根的 CPU 不会带着旧翻译继续运行。
pub(crate) fn activate_current(cpu: usize, task: u32, root: u64) {
    record_current(cpu, task, root);
    if root == 0 {
        return;
    }
    fence(Ordering::SeqCst);
    let mut spins = 0u32;
    let waiting = MUTATION_ROOT.load(Ordering::SeqCst) == root;
    if waiting {
        ACTIVATION_WAITS.fetch_add(1, Ordering::Relaxed);
    }
    #[cfg(feature = "smp-curve-diag")]
    let curve_started = prima_x86_64_ostd::arch::timestamp_counter();
    while MUTATION_ROOT.load(Ordering::SeqCst) == root {
        service_pending();
        if spins >= POLL_LIMIT {
            panic!("tlb activation wait timeout root={root:#x}");
        }
        core::hint::spin_loop();
        spins += 1;
    }
    #[cfg(feature = "smp-curve-diag")]
    if waiting {
        crate::smp_runtime::curve_diag::note_activation_wait(
            cpu,
            prima_x86_64_ostd::arch::timestamp_counter().wrapping_sub(curve_started),
        );
    }
    drain_retired_roots();
}

/// STAB-1f：根 PML4 只有在没有任何在线 CPU 的当前根仍指向它时才回收。
///
/// 调用方须保证该根不再被任何 Task 恢复（任务已销毁或已换根）；这里只检查
/// 每 CPU 快照，避免释放仍被 `CR3` 使用的页表根。
pub(crate) fn retire_root(frame: u64) {
    if frame == 0 {
        return;
    }
    for slot in &RETIRED_ROOTS {
        if slot
            .compare_exchange(0, frame, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            drain_retired_roots();
            return;
        }
    }
    panic!("tlb retired-root capacity");
}

/// 回收所有已无 CPU 引用的退休根；可并发调用。
pub(crate) fn drain_retired_roots() {
    let online = ONLINE.load(Ordering::SeqCst);
    for slot in &RETIRED_ROOTS {
        drain_retired_slot(
            slot,
            |frame| {
                (0..MAX_CPUS).any(|cpu| online & (1u32 << cpu) != 0 && current_root(cpu) == frame)
            },
            |frame| {
                RETIRED_ROOTS_FREED.fetch_add(1, Ordering::Relaxed);
                let _ = crate::frames::release_table_frame(frame);
            },
        );
    }
}

fn drain_retired_slot(slot: &AtomicU64, busy: impl FnOnce(u64) -> bool, release: impl FnOnce(u64)) {
    let frame = slot.load(Ordering::Acquire);
    if frame == 0
        || frame & ROOT_CLAIMED != 0
        || slot
            .compare_exchange(
                frame,
                frame | ROOT_CLAIMED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
    {
        return;
    }
    // Claim before checking: a stale scan followed by CAS(frame, 0) can free a
    // different incarnation of the same physical frame after slot reuse (ABA).
    if busy(frame) {
        slot.store(frame, Ordering::Release);
    } else {
        #[cfg(feature = "smp-curve-diag")]
        let curve_started = prima_x86_64_ostd::arch::timestamp_counter();
        release(frame);
        #[cfg(feature = "smp-curve-diag")]
        crate::smp_runtime::curve_diag::note_reclaim(
            prima_x86_64_ostd::arch::timestamp_counter().wrapping_sub(curve_started),
        );
        // Keep the slot claimed until the allocator has finished releasing it.
        slot.store(0, Ordering::Release);
    }
}

/// STAB-1f 探针：仍在等待回收的根数。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn retired_root_count() -> u32 {
    RETIRED_ROOTS
        .iter()
        .filter(|slot| slot.load(Ordering::Acquire) != 0)
        .count() as u32
}

/// STAB-1m 探针：`frame` 是否仍在退休队列中。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn is_retired(frame: u64) -> bool {
    frame != 0
        && RETIRED_ROOTS
            .iter()
            .any(|slot| slot.load(Ordering::Acquire) & !ROOT_CLAIMED == frame)
}

/// 本 CPU 当前根快照；未记录返回 0。
pub(crate) fn current_root(cpu: usize) -> u64 {
    CURRENT_ROOT
        .get(cpu)
        .map_or(0, |root| root.load(Ordering::Acquire))
}

/// 标记 CPU 在线（BSP 上电已置位）。
pub fn mark_online(cpu: usize) {
    if cpu < MAX_CPUS {
        ONLINE.fetch_or(1u32 << cpu, Ordering::SeqCst);
    }
}

/// 在线 CPU 位图。
pub fn online_mask() -> u32 {
    ONLINE.load(Ordering::SeqCst)
}

/// 启动完成后允许远程确认（`sched-percpu-probe` 专用）。
pub fn activate() {
    ACTIVE.store(true, Ordering::Release);
}

/// 在线且根快照非零的远端 CPU；快照只用于判零，绝不解引用。
fn targets_from(roots: &[u64; MAX_CPUS], online: u32, self_cpu: usize) -> u32 {
    let mut mask = 0u32;
    for (cpu, root) in roots.iter().enumerate() {
        let bit = 1u32 << cpu;
        if cpu != self_cpu && online & bit != 0 && *root != 0 {
            mask |= bit;
        }
    }
    mask
}

/// 新 ticket；从 1 开始，0 保留。
pub(crate) fn next_ticket() -> u64 {
    NEXT_TICKET.fetch_add(1, Ordering::SeqCst) + 1
}

pub use prima_kernel_core::tlb::{acked, should_service, ticket_complete};

/// `root` 的映射变化保守通知全部已登记根的远端 CPU。
///
/// ponytail: 最多 4 CPU，以额外 IPI 避免走查未保活的远端页表；精确筛选须先提供表帧读侧保活。
pub(crate) fn targets_range(root: u64, pages: usize, self_cpu: usize) -> u32 {
    targets_range_with(ONLINE.load(Ordering::SeqCst), root, pages, self_cpu)
}

fn targets_range_with(online: u32, root: u64, pages: usize, self_cpu: usize) -> u32 {
    if root == 0 || pages == 0 || online & !(1u32 << self_cpu) == 0 {
        return 0;
    }
    targets_from(&core::array::from_fn(current_root), online, self_cpu)
}

/// 服务本 CPU 的待处理请求：失效整个区间并发布确认。
///
/// 由 IPI handler、锁自旋钩子与空闲循环调用；只读原子量与 `invlpg`，不取任何锁。
pub fn service_pending() {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let cpu = crate::cpu::local::current_index();
    if cpu >= MAX_CPUS {
        return;
    }
    let request = REQUEST[cpu].load(Ordering::Acquire);
    let seen = SEEN[cpu].load(Ordering::Acquire);
    #[cfg(feature = "shootdown-probe")]
    {
        let bit = 1u32 << cpu;
        if request != 0
            && !should_service(request, seen)
            && PROBE_DUP_ARM.load(Ordering::Acquire) & bit != 0
        {
            PROBE_DUP[cpu].fetch_add(1, Ordering::SeqCst);
            PROBE_DUP_ARM.fetch_and(!bit, Ordering::AcqRel);
        }
    }
    if !should_service(request, seen) {
        return;
    }
    let base = REQ_BASE[cpu].load(Ordering::Relaxed);
    let pages = REQ_PAGES[cpu].load(Ordering::Relaxed) as usize;
    for page in 0..pages.min(MAX_RANGE_PAGES) {
        prima_x86_64_ostd::arch::invlpg(base + page as u64 * crate::mem::FRAME_SIZE);
    }
    #[cfg(feature = "shootdown-probe")]
    if PROBE_SUPPRESS.load(Ordering::Acquire) & (1u32 << cpu) != 0 {
        // 缺确认反例：执行失效但不推进 SEEN/ACK；解除后可补确认。
        return;
    }
    #[cfg(feature = "smp-diagnostics")]
    crate::progress::inject(3);
    #[cfg(feature = "r1-p6-probe")]
    if !crate::r1_p6::delay_tlb_ack(cpu) {
        return;
    }
    record_invalidation(&SEEN[cpu], &ACK[cpu], request);
    #[cfg(feature = "smp-diagnostics")]
    crate::progress::acknowledge(cpu, request);
}

// An IPI can finish the same ticket while a polling path is paused. If a
// later batch also finishes before the poller returns, neither watermark may
// regress. Only publish after all local invalidations for this ticket.
fn record_invalidation(seen: &AtomicU64, ack: &AtomicU64, ticket: u64) {
    seen.fetch_max(ticket, Ordering::Release);
    ack.fetch_max(ticket, Ordering::Release);
}

/// IPI handler：先 EOI，再按 ticket 服务；重复投递只重读 ticket。
#[cfg(all(
    feature = "percpu-sched",
    not(feature = "tlb-probe"),
    not(feature = "ipi-probe")
))]
pub(crate) fn interrupt() {
    let lapic = crate::smp::lapic_base();
    if lapic != 0 {
        prima_x86_64_ostd::mm::write_u32(lapic + LAPIC_EOI, 0);
    }
    service_pending();
}

/// 立即失效 `[base, pages)` 在所有已登记根的远程 CPU 上的翻译，并等待
/// 全部确认。空目标集直接返回；发送/确认失败是内核不变量违例，fail-stop。
pub(crate) fn shootdown_range(root: u64, mut base: u64, mut pages: usize) {
    let self_cpu = crate::cpu::local::current_index();
    while pages > 0 {
        let chunk = pages.min(MAX_RANGE_PAGES);
        let mask = targets_range(root, chunk, self_cpu);
        // STAB-1p：目标集已取；在发布前留出并发激活窗口。此时叶已替换，
        // 后激活的 CPU 必须见新叶（不依赖被列入目标集）。
        #[cfg(feature = "shootdown-probe")]
        probe_replace_gate();
        issue(mask, base, chunk);
        base += (chunk as u64) * crate::mem::FRAME_SIZE;
        pages -= chunk;
    }
}

/// STAB-1e：卸载期间的根保护。`begin` 取得单批串行并发布 `MUTATION_ROOT`；
/// 计算目标集、清叶与确认都必须在 guard 生命周期内完成，确认后才可归还表帧。
pub(crate) struct MutationGuard;

impl MutationGuard {
    /// 用已取得的目标集发布并等待；串行已由 guard 持有。
    pub(crate) fn confirm_mask(&self, mask: u32, base: u64, pages: usize) {
        if mask != 0 && !publish_wait(mask, base, pages, POLL_LIMIT).0 {
            panic!("tlb shootdown timeout targets={mask:#x}");
        }
    }
}

impl Drop for MutationGuard {
    fn drop(&mut self) {
        MUTATION_ROOT.store(0, Ordering::SeqCst);
        SERIAL.store(false, Ordering::Release);
    }
}

/// 开始一次需要“计算目标集 → 清叶 → 确认 → 归还”的卸载。
pub(crate) fn begin_mutation(root: u64) -> MutationGuard {
    acquire_serial();
    MUTATION_ROOT.store(root, Ordering::SeqCst);
    MutationGuard
}

/// 对已取得的目标集发布请求并等待确认。
pub(crate) fn issue(mask: u32, base: u64, pages: usize) {
    if mask == 0 {
        return;
    }
    if !issue_inner(mask, base, pages, POLL_LIMIT).0 {
        panic!("tlb shootdown timeout targets={mask:#x}");
    }
}

/// 发布并等待；返回 `(是否全部确认, ticket)`。探针用较短上限观察缺确认。
fn issue_inner(mask: u32, base: u64, pages: usize, limit: u32) -> (bool, u64) {
    acquire_serial();
    let result = publish_wait(mask, base, pages, limit);
    SERIAL.store(false, Ordering::Release);
    result
}

/// 调用方已持有串行（`issue_inner` 或 `MutationGuard`）。
fn publish_wait(mask: u32, base: u64, pages: usize, limit: u32) -> (bool, u64) {
    assert!(
        pages != 0 && pages <= MAX_RANGE_PAGES,
        "tlb shootdown range invalid"
    );
    let ticket = next_ticket();
    #[cfg(feature = "smp-diagnostics")]
    crate::progress::batch(ticket, mask, 0);
    SHOOTDOWN_BATCHES.fetch_add(1, Ordering::Relaxed);
    SHOOTDOWN_TARGETS.fetch_add(u64::from(mask.count_ones()), Ordering::Relaxed);
    for cpu in 0..MAX_CPUS {
        if mask & (1u32 << cpu) == 0 {
            continue;
        }
        REQ_BASE[cpu].store(base, Ordering::Relaxed);
        REQ_PAGES[cpu].store(pages as u32, Ordering::Relaxed);
        REQUEST[cpu].store(ticket, Ordering::Release);
        // An idle or IRQ-disabled target may observe the request before the IPI
        // arrives; both paths use the same ticket check.
        if !send_one(cpu) {
            panic!("tlb shootdown send failed cpu={cpu} ticket={ticket}");
        }
    }
    // DG-1：时间源已校准时叠加物理截止；未校准时退化为纯迭代 backstop。
    let mut clock = crate::time::Clock::start();
    let mut spins = 0u32;
    #[cfg(feature = "smp-curve-diag")]
    let curve_started = prima_x86_64_ostd::arch::timestamp_counter();
    #[cfg(feature = "smp-diagnostics")]
    let mut last_confirmed = 0;
    let complete = loop {
        #[cfg(feature = "smp-diagnostics")]
        let mut confirmed = 0;
        let mut acks = [0u64; MAX_CPUS];
        let mut count = 0;
        for (cpu, ack) in ACK.iter().enumerate() {
            if mask & (1u32 << cpu) != 0 {
                acks[count] = ack.load(Ordering::Acquire);
                #[cfg(feature = "smp-diagnostics")]
                if acked(ticket, acks[count]) {
                    confirmed |= 1 << cpu;
                }
                count += 1;
            }
        }
        #[cfg(feature = "smp-diagnostics")]
        if confirmed != last_confirmed {
            crate::progress::batch(ticket, mask, confirmed);
            last_confirmed = confirmed;
        }
        if ticket_complete(ticket, &acks[..count]) {
            break true;
        }
        if spins >= limit {
            break false;
        }
        if let Some(clock) = clock.as_mut()
            && clock.elapsed_ns() >= crate::time::ACK_DEADLINE_NS
        {
            break false;
        }
        service_pending();
        core::hint::spin_loop();
        spins += 1;
    };
    #[cfg(feature = "smp-curve-diag")]
    crate::smp_runtime::curve_diag::note_tlb_wait(
        crate::cpu::local::current_index(),
        prima_x86_64_ostd::arch::timestamp_counter().wrapping_sub(curve_started),
    );
    if complete {
        SHOOTDOWN_CONFIRMED.fetch_add(1, Ordering::Relaxed);
    }
    (complete, ticket)
}

fn acquire_serial() {
    let mut spins = 0u32;
    #[cfg(feature = "smp-curve-diag")]
    let curve_started = prima_x86_64_ostd::arch::timestamp_counter();
    while SERIAL
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        // The current holder may be waiting for this CPU; service it so the
        // outstanding batch can finish and release the serial.
        service_pending();
        if spins >= POLL_LIMIT {
            panic!("tlb shootdown serial timeout");
        }
        core::hint::spin_loop();
        spins += 1;
    }
    #[cfg(feature = "smp-curve-diag")]
    if spins > 0 {
        crate::smp_runtime::curve_diag::note_tlb_serial(
            crate::cpu::local::current_index(),
            prima_x86_64_ostd::arch::timestamp_counter().wrapping_sub(curve_started),
        );
    }
}

fn send_one(cpu: usize) -> bool {
    #[cfg(feature = "smp-ap")]
    {
        crate::smp::shootdown_cpu(cpu)
    }
    #[cfg(not(feature = "smp-ap"))]
    {
        let _ = cpu;
        false
    }
}

/// STAB-1g：排空 pending shootdown IPI（EOI + 复查请求）。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn irq_ack() {
    let lapic = crate::smp::lapic_base();
    if lapic != 0 {
        prima_x86_64_ostd::mm::write_u32(lapic + 0xb0, 0);
    }
    service_pending();
}

/// STAB-1d：抑制/恢复目标 CPU 的确认。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_suppress(enable: bool, mask: u32) {
    let mut current = PROBE_SUPPRESS.load(Ordering::Acquire);
    loop {
        let next = if enable {
            current | mask
        } else {
            current & !mask
        };
        match PROBE_SUPPRESS.compare_exchange(current, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(actual) => current = actual,
        }
    }
}

/// STAB-1d：对目标 CPU 的下一次“无新 ticket”投递计数一次。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_arm_duplicate(mask: u32) {
    PROBE_DUP_ARM.fetch_or(mask, Ordering::AcqRel);
}

#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_duplicates(cpu: usize) -> u32 {
    PROBE_DUP.get(cpu).map_or(0, |n| n.load(Ordering::SeqCst))
}

/// STAB-1d：有界发布；返回 `(是否确认, ticket)`。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_issue(mask: u32, base: u64, pages: usize, limit: u32) -> (bool, u64) {
    if mask == 0 {
        return (true, 0);
    }
    issue_inner(mask, base, pages, limit)
}

/// STAB-1d：等待被延迟的确认到达。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_wait_ack(cpu: usize, ticket: u64, limit: u32) -> bool {
    let mut spins = 0u32;
    while spins < limit {
        if acked(
            ticket,
            ACK.get(cpu).map_or(0, |a| a.load(Ordering::Acquire)),
        ) {
            return true;
        }
        service_pending();
        core::hint::spin_loop();
        spins += 1;
    }
    false
}

/// DG-1：时间源已校准时，以极大迭代上限发布，期望由物理截止返回未确认；
/// 返回被截断的 ticket。未校准时返回 `None`（调用方不得依赖无限等待）。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_deadline(mask: u32, base: u64, pages: usize) -> Option<u64> {
    if !crate::time::calibrated() || crate::time::Clock::start().is_none() {
        return None;
    }
    let (complete, ticket) = issue_inner(mask, base, pages, u32::MAX);
    (!complete).then_some(ticket)
}

/// STAB-1d：不改变 ticket，只重投一次 IPI（重复投递反例）。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_redeliver(cpu: usize) -> bool {
    send_one(cpu)
}

/// STAB-1p：武装一次“目标集已取、发布确认前”的激活窗口。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_arm_replace(expect: u32) {
    PROBE_REPLACE_ARRIVED.store(0, Ordering::Relaxed);
    PROBE_REPLACE_REACHED.store(false, Ordering::Relaxed);
    PROBE_REPLACE_EXPECT.store(expect, Ordering::Relaxed);
    PROBE_REPLACE_ARM.store(true, Ordering::Release);
}

/// STAB-1p：窗口是否已到达（叶已替换、目标集已取）。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_replace_reached() -> bool {
    PROBE_REPLACE_REACHED.load(Ordering::Acquire)
}

/// STAB-1p：一个 AP 已在窗口内完成激活与读取。
#[cfg(feature = "shootdown-probe")]
pub(crate) fn probe_replace_arrive() {
    PROBE_REPLACE_ARRIVED.fetch_add(1, Ordering::AcqRel);
}

/// STAB-1p：在有界窗口内等待全部 AP 激活。正确顺序下窗口在叶替换之后打开，
/// 激活会重装翻译并读取新叶；若实现把取目标集/发布提前到写叶之前，窗口会
/// 开在旧叶上，AP 的首次读取会在请求发布前暴露陈旧值。
#[cfg(feature = "shootdown-probe")]
fn probe_replace_gate() {
    if !PROBE_REPLACE_ARM.swap(false, Ordering::AcqRel) {
        return;
    }
    PROBE_REPLACE_REACHED.store(true, Ordering::Release);
    let expect = PROBE_REPLACE_EXPECT.load(Ordering::Acquire);
    let mut spins = 0u32;
    while PROBE_REPLACE_ARRIVED.load(Ordering::Acquire) < expect {
        service_pending();
        if spins >= POLL_LIMIT {
            panic!("tlb replace window timeout");
        }
        core::hint::spin_loop();
        spins += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_include_distinct_roots_but_exclude_self_idle_and_offline() {
        let roots = [0x1000, 0x1000, 0x2000, 0];
        assert_eq!(targets_from(&roots, 0b1111, 0), 0b0110);
        assert_eq!(targets_from(&roots, 0b1011, 0), 0b0010);
        assert_eq!(targets_from(&roots, 0b1111, 1), 0b0101);
        assert_eq!(targets_from(&roots, 0, 0), 0);
        assert_eq!(targets_range_with(0b1111, 0, 1, 0), 0);
        assert_eq!(targets_range_with(0b1111, 0x1000, 0, 0), 0);
        assert_eq!(targets_range_with(1, 0x1000, 1, 0), 0);
    }

    #[test]
    fn retired_slot_reuse_cannot_release_a_new_active_root() {
        use core::cell::Cell;
        let frame = 0x1234_0000;
        let slot = AtomicU64::new(frame);
        let active = Cell::new(false);
        let releases = Cell::new(0);
        drain_retired_slot(
            &slot,
            |_| {
                let was_busy = active.get();
                // Another drainer frees the frame, then it is allocated to a
                // new root, activated and retired in the same queue slot.
                drain_retired_slot(
                    &slot,
                    |_| false,
                    |_| {
                        releases.set(releases.get() + 1);
                        active.set(true);
                        slot.store(frame, Ordering::Release);
                    },
                );
                was_busy
            },
            |_| {
                assert!(
                    !active.get(),
                    "stale liveness check freed a reused active root"
                );
                releases.set(releases.get() + 1);
            },
        );
        assert_eq!(releases.get(), 1);
    }

    #[test]
    fn retired_slot_stays_claimed_through_release_and_restores_busy_roots() {
        let frame = 0x1234_0000;
        let slot = AtomicU64::new(frame);
        drain_retired_slot(&slot, |_| true, |_| panic!("active root released"));
        assert_eq!(slot.load(Ordering::Acquire), frame);
        drain_retired_slot(
            &slot,
            |_| false,
            |released| {
                assert_eq!(released, frame);
                assert_eq!(slot.load(Ordering::Acquire), frame | ROOT_CLAIMED);
                assert!(
                    slot.compare_exchange(0, frame, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                );
                drain_retired_slot(
                    &slot,
                    |_| panic!("claimed slot scanned"),
                    |_| panic!("double release"),
                );
            },
        );
        assert_eq!(slot.load(Ordering::Acquire), 0);
    }

    #[test]
    fn target_selection_does_not_walk_a_remote_root_that_can_be_retired() {
        // Neither address is dereferenceable: snapshots do not pin table
        // lifetimes, and no local or remote table walk is allowed here.
        let root = 0xbeef_0000;
        record_current(1, 2, 0xdead_0000);
        let mask = targets_range_with(0b11, root, 1, 0);
        record_current(1, 0, 0);
        assert_eq!(mask, 0b10);
    }

    #[test]
    fn empty_target_set_issues_nothing() {
        // 单核/空目标集的路径不得触碰 SERIAL、ticket 或硬件。
        issue(0, crate::vspace::VSPACE_VA, 1);
    }

    #[test]
    fn tickets_are_monotonic_and_start_past_zero() {
        let first = next_ticket();
        let second = next_ticket();
        assert!(first >= 1);
        assert_eq!(second, first + 1);
    }

    #[test]
    fn delayed_poller_cannot_overwrite_newer_ipi_confirmation() {
        let seen = AtomicU64::new(0);
        let ack = AtomicU64::new(0);
        record_invalidation(&seen, &ack, 1);
        record_invalidation(&seen, &ack, 2);
        record_invalidation(&seen, &ack, 1);
        assert_eq!(seen.load(Ordering::Acquire), 2);
        assert_eq!(ack.load(Ordering::Acquire), 2);
        assert!(!ticket_complete(3, &[ack.load(Ordering::Acquire)]));
    }

    #[test]
    fn only_newer_generations_are_serviced_and_acknowledged() {
        assert!(!should_service(0, 0));
        assert!(should_service(1, 0));
        assert!(!should_service(1, 1));
        assert!(!should_service(1, 2));
        assert!(!acked(3, 2));
        assert!(acked(3, 3));
        assert!(acked(3, 4));
        assert!(!ticket_complete(2, &[]));
        assert!(!ticket_complete(2, &[2, 1]));
        assert!(ticket_complete(2, &[2, 3]));
        assert!(ticket_complete(2, &[2]));
    }
}
