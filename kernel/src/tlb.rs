//! STAB-1：跨 CPU TLB 失效（shootdown）协议。
//!
//! 维护每 CPU 当前根快照、目标集（按叶 PTE 物理地址判定）、单调 ticket、
//! 定向 IPI 与有界确认。STAB-1b 起接入 `memseg_map/unmap/protect`、
//! `vspace_access_enable` 与 COW 换叶路径；单核镜像 ONLINE 只有 BSP，目标集
//! 为空，不发 IPI、不改变默认事件。
//!
//! 目标集按**叶 PTE 物理地址**判定而不是只比较 CR3：共享上级页表（BSP 根
//! 与 AP 根共享的槽）或共享 root 的线程都因此被覆盖。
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
    feature = "sched-percpu-probe",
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
    while MUTATION_ROOT.load(Ordering::SeqCst) == root {
        service_pending();
        if spins >= POLL_LIMIT {
            panic!("tlb activation wait timeout root={root:#x}");
        }
        core::hint::spin_loop();
        spins += 1;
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
        let frame = slot.load(Ordering::Acquire);
        if frame == 0 {
            continue;
        }
        let busy =
            (0..MAX_CPUS).any(|cpu| online & (1u32 << cpu) != 0 && current_root(cpu) == frame);
        if !busy
            && slot
                .compare_exchange(frame, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            let _ = crate::frames::release_table_frame(frame);
        }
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
            .any(|slot| slot.load(Ordering::Acquire) == frame)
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

/// 纯目标集：在线且非自身、叶 PTE 物理地址与 `entry` 相同的 CPU 位图。
pub(crate) fn targets_from(
    entries: &[Option<u64>; MAX_CPUS],
    entry: u64,
    online: u32,
    self_cpu: usize,
) -> u32 {
    let mut mask = 0u32;
    for (cpu, found) in entries.iter().enumerate() {
        let bit = 1u32 << cpu;
        if cpu == self_cpu || online & bit == 0 {
            continue;
        }
        if *found == Some(entry) {
            mask |= bit;
        }
    }
    mask
}

/// 计算目标集：对每个在线 CPU 用其当前根走查 `va`，比较叶 PTE 物理地址。
/// 走查失败（未映射/大页/无根）的 CPU 不计入目标。
pub(crate) fn targets(
    va: u64,
    entry: u64,
    online: u32,
    self_cpu: usize,
    map: impl Fn(u64) -> u64,
) -> u32 {
    let mut entries = [None; MAX_CPUS];
    for (cpu, slot) in entries.iter_mut().enumerate() {
        if online & (1u32 << cpu) == 0 || cpu == self_cpu {
            continue;
        }
        let root = current_root(cpu);
        if root != 0 {
            *slot = crate::vspace::leaf_entry_phys(root, va, &map);
        }
    }
    targets_from(&entries, entry, online, self_cpu)
}

/// 新 ticket；从 1 开始，0 保留。
pub(crate) fn next_ticket() -> u64 {
    NEXT_TICKET.fetch_add(1, Ordering::SeqCst) + 1
}

/// 只有严格更新的请求才执行失效。
pub(crate) fn should_service(request: u64, seen: u64) -> bool {
    request > seen
}

/// 单个目标的确认只接受不旧于所发 ticket 的代次。
pub(crate) fn acked(ticket: u64, ack: u64) -> bool {
    ack >= ticket
}

/// 全部目标确认才算完成；空目标集不算完成。
pub(crate) fn ticket_complete(ticket: u64, acks: &[u64]) -> bool {
    !acks.is_empty() && acks.iter().all(|ack| acked(ticket, *ack))
}

/// `root` 下 `[base, base + pages*4096)` 的远程目标集：逐页比较每个在线 CPU
/// 当前根看到的**叶 PTE 槽物理地址**。区间目标集是各页的并集。
pub(crate) fn targets_range(
    root: u64,
    base: u64,
    pages: usize,
    map: impl Fn(u64) -> u64 + Copy,
    self_cpu: usize,
) -> u32 {
    let online = ONLINE.load(Ordering::SeqCst);
    // 单核：不逐页走查，保持默认镜像路径与开销不变。
    if online & !(1u32 << self_cpu) == 0 {
        return 0;
    }
    targets_range_with(online, root, base, pages, map, self_cpu)
}

fn targets_range_with(
    online: u32,
    root: u64,
    base: u64,
    pages: usize,
    map: impl Fn(u64) -> u64 + Copy,
    self_cpu: usize,
) -> u32 {
    if root == 0 || pages == 0 {
        return 0;
    }
    let mut mask = 0u32;
    for page in 0..pages {
        let va = base + page as u64 * crate::mem::FRAME_SIZE;
        if let Some(entry) = crate::vspace::leaf_entry_phys(root, va, map) {
            mask |= targets(va, entry, online, self_cpu, map);
        }
    }
    mask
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
        prima_ostd::arch::invlpg(base + page as u64 * crate::mem::FRAME_SIZE);
    }
    #[cfg(feature = "shootdown-probe")]
    if PROBE_SUPPRESS.load(Ordering::Acquire) & (1u32 << cpu) != 0 {
        // 缺确认反例：执行失效但不推进 SEEN/ACK；解除后可补确认。
        return;
    }
    SEEN[cpu].store(request, Ordering::Release);
    ACK[cpu].store(request, Ordering::Release);
}

/// IPI handler：先 EOI，再按 ticket 服务；重复投递只重读 ticket。
#[cfg(all(
    feature = "sched-percpu-probe",
    not(feature = "tlb-probe"),
    not(feature = "ipi-probe")
))]
pub(crate) fn interrupt() {
    let lapic = crate::smp::lapic_base();
    if lapic != 0 {
        prima_ostd::mm::write_u32(lapic + LAPIC_EOI, 0);
    }
    service_pending();
}

/// 立即失效 `[base, pages)` 在所有共享该叶 PTE 的远程 CPU 上的翻译，并等待
/// 全部确认。空目标集直接返回；发送/确认失败是内核不变量违例，fail-stop。
pub(crate) fn shootdown_range(
    root: u64,
    mut base: u64,
    mut pages: usize,
    map: impl Fn(u64) -> u64 + Copy,
) {
    let self_cpu = crate::cpu::local::current_index();
    while pages > 0 {
        let chunk = pages.min(MAX_RANGE_PAGES);
        let mask = targets_range(root, base, chunk, map, self_cpu);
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
    let mut spins = 0u32;
    let complete = loop {
        let mut acks = [0u64; MAX_CPUS];
        let mut count = 0;
        for (cpu, ack) in ACK.iter().enumerate() {
            if mask & (1u32 << cpu) != 0 {
                acks[count] = ack.load(Ordering::Acquire);
                count += 1;
            }
        }
        if ticket_complete(ticket, &acks[..count]) {
            break true;
        }
        if spins >= limit {
            break false;
        }
        service_pending();
        core::hint::spin_loop();
        spins += 1;
    };
    (complete, ticket)
}

fn acquire_serial() {
    let mut spins = 0u32;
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
        prima_ostd::mm::write_u32(lapic + 0xb0, 0);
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
/// 开在旧叶上，AP 缓存旧帧且不再被后续确认覆盖。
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
    fn targets_select_only_cpus_sharing_the_same_leaf_entry() {
        let mut entries = [None; MAX_CPUS];
        entries[0] = Some(0x1000);
        entries[1] = Some(0x1000);
        entries[2] = Some(0x2000);
        entries[3] = Some(0x1000);
        // 自身与不同叶不计入；离线位忽略。
        assert_eq!(targets_from(&entries, 0x1000, 0b1111, 0), 0b1010);
        assert_eq!(targets_from(&entries, 0x2000, 0b1111, 0), 0b0100);
        assert_eq!(targets_from(&entries, 0x1000, 0b0011, 0), 0b0010);
        // 未走查（None）不会命中。
        assert_eq!(targets_from(&entries, 0x3000, 0b1111, 0), 0);
    }

    #[test]
    fn range_targets_include_only_cpus_sharing_the_leaf_entry() {
        use crate::test_support::PagePool;
        let mut pool = PagePool::new();
        let root = pool.alloc().unwrap();
        let shared = pool.alloc().unwrap();
        let private = pool.alloc().unwrap();
        let data = pool.alloc().unwrap();
        let va = crate::vspace::VSPACE_VA;
        let identity = |phys| phys;
        crate::vspace::map_4k(
            root,
            va,
            identity,
            || pool.alloc(),
            data,
            true,
            true,
            |_| {},
        )
        .unwrap();
        // clone_root 复制 PML4 项、共享下级页表，故叶槽地址相同。
        crate::vspace::clone_root(root, shared, identity);
        // 独立页表的叶槽不同，即使映射同一物理帧也不是目标。
        crate::vspace::map_4k(
            private,
            va,
            identity,
            || pool.alloc(),
            data,
            true,
            true,
            |_| {},
        )
        .unwrap();
        record_current(0, 1, root);
        record_current(1, 2, shared);
        record_current(2, 3, private);
        // 使用显式在线集，避免并行测试看到被本测试修改的全局位图。
        let mask = targets_range_with(0b111, root, va, 1, identity, 0);
        assert_ne!(mask & (1 << 1), 0, "shared leaf entry is a target");
        assert_eq!(mask & (1 << 2), 0, "independent tables are not targets");
        record_current(0, 0, 0);
        record_current(1, 0, 0);
        record_current(2, 0, 0);
    }

    #[test]
    fn empty_target_set_issues_nothing() {
        // 单核/无共享叶的路径不得触碰 SERIAL、ticket 或硬件。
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
