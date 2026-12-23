//! STAB-1d：受控共享 root 的真实路径 shootdown 矩阵。
//!
//! BSP 用真实 `task_create_held` + `memseg_map` 建一个 Prepared 任务根 R，
//! 并把同一 VA 映射到两页 Segment。每个 AP 受控地把 CR3 切到 R 并记录本 CPU
//! 当前根，先在 CPL0 读一次共享页建立旧翻译，再由 BSP 走真实
//! `memseg_unmap`/`memseg_map` 改叶；AP 观察到新值才算 shootdown 生效。
//!
//! 额外矩阵：缺确认（抑制 ACK，发送方有界超时）、延迟确认（解除抑制后补确认）、
//! 重复投递（无新 ticket 的重投只计数一次）、并发换根（AP 离开 R 时不发 IPI，
//! AP 换回 R 后读到新映射）。
//!
//! 边界：AP 全程 CPL0、IF=0，由自旋内 `tlb::service_pending` 确认；不使用
//! 调度器、用户态或 IRQ15 handler。只验证协议与真实映射路径，不构成完整 SMP
//! 验收。

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::bootstrap;
use crate::cpu::local::MAX_CPUS;
use crate::mem::FRAME_SIZE;
use crate::rights::{Right, Rights};
use crate::vspace;

/// 共享页 VA（PML4 槽 27，避开 held 任务代码槽 26）。
const SHARED_VA: u64 = 27u64 << 39;
const CODE_VA: u64 = 26u64 << 39;
const STACK_VA: u64 = CODE_VA + FRAME_SIZE;
/// 停核阶段使用的第二个任务根（PML4 槽 24/25）。
const CODE2_VA: u64 = 24u64 << 39;
const STACK2_VA: u64 = CODE2_VA + FRAME_SIZE;
/// STAB-1l：输出 COW 页（槽 27 内，共享页之后）。
const OUTPUT_VA: u64 = SHARED_VA + 2 * FRAME_SIZE;
/// 输出前后内容：AP 先读到旧值（建立只读翻译），输出准备后必须读到新值。
const OUTPUT_OLD: u64 = 0x4f55_5450_5554_4f4c; // "OUTPUTOL"
const OUTPUT_NEW: u64 = 0x4f55_5450_5554_4e45; // "OUTPUTNE"
/// 用户代码写入的“已进入 CPL3”标记页（低地址便于绝对寻址）。
const MARKER_VA: u64 = 0x40_0000;
const MARKER_VALUE: u32 = 0x1234_5678;
const MARK_A: u64 = 0x5348_4f54_5f41_4d41; // "SHOT_AMA"
const MARK_B: u64 = 0x5348_4f54_5f42_4d42; // "SHOT_BMB"
/// 缺确认反例的短上限（真实路径用 `POLL_LIMIT`）。
const PROBE_LIMIT: u32 = 4_000_000;
/// DG-1：物理截止触发时，补确认仍须在短上限内完成。
const DEADLINE_LATE_LIMIT: u32 = PROBE_LIMIT;

const STAGE_WAIT: u32 = 0;
const STAGE_GATE: u32 = 1;
const STAGE_DONE: u32 = 2;
const STAGE_SWITCH: u32 = 3;
const STAGE_DONE2: u32 = 4;
const STAGE_ACTIVATE: u32 = 5;
const STAGE_DESTROY: u32 = 6;
const STAGE_LEAVE: u32 = 7;
const STAGE_KERNEL_STOP: u32 = 8;
const STAGE_RELEASE: u32 = 9;
const STAGE_STOP_USER: u32 = 10;
const STAGE_OUTPUT_READ: u32 = 11;
const STAGE_OUTPUT: u32 = 12;
const STAGE_REPLACE_LEFT: u32 = 13;
const STAGE_REPLACE: u32 = 14;

static APS: AtomicU32 = AtomicU32::new(0);
static ROOT: AtomicU64 = AtomicU64::new(0);
static TASK: AtomicU32 = AtomicU32::new(0);
static STAGE: AtomicU32 = AtomicU32::new(STAGE_WAIT);
static AP_PRE: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
static AP_ARMED: AtomicU32 = AtomicU32::new(0);
static AP_RESULT: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static AP_SWITCHED: AtomicU32 = AtomicU32::new(0);
static AP_SWITCH_RESULT: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static AP_ACTIVATING: AtomicU32 = AtomicU32::new(0);
static AP_ACTIVATED: AtomicU32 = AtomicU32::new(0);
static AP_ACTIVATE_RESULT: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static AP_LEFT: AtomicU32 = AtomicU32::new(0);
static AP_KERNEL_READY: AtomicU32 = AtomicU32::new(0);
static ROOT2: AtomicU64 = AtomicU64::new(0);
static TASK2: AtomicU32 = AtomicU32::new(0);
static AP_USER: AtomicU32 = AtomicU32::new(0);
static AP_SVR: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// STAB-1l：输出 COW 的 AP 侧观测。
static AP_OUTPUT_PRE: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static AP_OUTPUT_READY: AtomicU32 = AtomicU32::new(0);
static AP_OUTPUT: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// STAB-1p：写后取目标集顺序的 AP 侧观测。
static AP_REPLACE_LEFT: AtomicU32 = AtomicU32::new(0);
static AP_REPLACE_WINDOW: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
static AP_REPLACE_RESULT: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];

/// main 在 `start_aps` 成功后记录 AP 数。
pub fn note_aps(aps: u32) {
    APS.store(aps, Ordering::SeqCst);
}

fn ap_mask(aps: u32) -> u32 {
    ((1u32 << (aps + 1)) - 1) & !1
}

/// 本探针见证；各计数都必须等于 AP 数（缺确认固定为一次）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Witness {
    pub cpus: u32,
    pub rounds: u32,
    pub stale_pre: u32,
    pub fresh_post: u32,
    pub late_ack: u32,
    pub duplicate_ignored: u32,
    pub ack_timeout: u32,
    pub switch_safe: u32,
    pub activate_wait: u32,
    pub retire_safe: u32,
    pub stop_safe: u32,
    pub cs_gate: u32,
    pub output_cow: u32,
    pub retire_hold: u32,
    pub replace_order: u32,
    pub cap_quota: u32,
    pub task_quota: u32,
    pub queue_quota: u32,
    pub table_quota: u32,
    /// DG-3-4 / 7-C：CPU 时间配额账本的周期预算、局部节流、跨域隔离、补给与内核豁免。
    pub cpu_quota: u32,
    /// DG-1：时间源已校准，等待由物理截止而非迭代上限返回未确认。
    pub ack_deadline: u32,
}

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

fn read_shared() -> u64 {
    prima_ostd::mm::read_u64(SHARED_VA)
}

/// AP 侧：切到共享根、建立旧翻译、按阶段观察并在自旋内确认。
pub fn ap_run(cpu: usize) -> ! {
    let ap_root = crate::cpu::cr3_phys();
    while ROOT.load(Ordering::Acquire) == 0 {
        core::hint::spin_loop();
    }
    let root = ROOT.load(Ordering::Acquire);
    let task = TASK.load(Ordering::Acquire);
    crate::cpu::write_cr3(root);
    crate::tlb::record_current(cpu, task, root);
    let pre = read_shared();
    AP_PRE[cpu].store(pre, Ordering::SeqCst);
    AP_ARMED.fetch_or(1u32 << cpu, Ordering::SeqCst);

    let mut witnessed = false;
    let mut switched = false;
    let mut activated = false;
    let mut left = false;
    let mut kernel_gate_done = false;
    let mut output_pre = false;
    let mut output_done = false;
    let mut replace_left = false;
    let mut replace_activated = false;
    let mut replace_done = false;
    loop {
        crate::tlb::service_pending();
        match STAGE.load(Ordering::Acquire) {
            STAGE_DONE | STAGE_SWITCH | STAGE_DONE2 | STAGE_ACTIVATE | STAGE_RELEASE
                if !witnessed =>
            {
                let post = read_shared();
                AP_RESULT[cpu].store(
                    if post == MARK_B {
                        1
                    } else if post == MARK_A {
                        2
                    } else {
                        3
                    },
                    Ordering::SeqCst,
                );
                witnessed = true;
            }
            STAGE_SWITCH | STAGE_DONE2 | STAGE_ACTIVATE | STAGE_RELEASE if !switched => {
                // 并发换根：离开 R（CR3 写刷新本 CPU 翻译）；保守目标集仍可包含本 CPU。
                crate::cpu::write_cr3(ap_root);
                crate::tlb::record_current(cpu, 0, ap_root);
                AP_SWITCHED.fetch_or(1u32 << cpu, Ordering::SeqCst);
                while STAGE.load(Ordering::Acquire) == STAGE_SWITCH {
                    crate::tlb::service_pending();
                    core::hint::spin_loop();
                }
                crate::cpu::write_cr3(root);
                crate::tlb::record_current(cpu, task, root);
                let post = read_shared();
                AP_SWITCH_RESULT[cpu].store(if post == MARK_A { 1 } else { 2 }, Ordering::SeqCst);
                switched = true;
            }
            STAGE_ACTIVATE | STAGE_RELEASE if switched && !activated => {
                // STAB-1e：BSP 持有该根的卸载 guard；重新进入必须等待确认完成。
                AP_ACTIVATING.fetch_or(1u32 << cpu, Ordering::SeqCst);
                crate::cpu::write_cr3(ap_root);
                crate::cpu::write_cr3(root);
                crate::tlb::activate_current(cpu, task, root);
                let post = read_shared();
                AP_ACTIVATE_RESULT[cpu].store(if post == MARK_A { 1 } else { 2 }, Ordering::SeqCst);
                AP_ACTIVATED.fetch_or(1u32 << cpu, Ordering::SeqCst);
                activated = true;
            }
            STAGE_OUTPUT_READ if activated && !output_pre => {
                // 先读一次，把只读 COW 翻译装入本 CPU TLB。
                let value = prima_ostd::mm::read_u64(OUTPUT_VA);
                AP_OUTPUT_PRE[cpu].store(if value == OUTPUT_OLD { 1 } else { 2 }, Ordering::SeqCst);
                AP_OUTPUT_READY.fetch_or(1u32 << cpu, Ordering::SeqCst);
                output_pre = true;
            }
            STAGE_OUTPUT if output_pre && !output_done => {
                // 输出准备替换叶后，本 CPU 必须看到新帧；stale 翻译会读回旧值。
                crate::tlb::service_pending();
                let value = prima_ostd::mm::read_u64(OUTPUT_VA);
                AP_OUTPUT[cpu].store(if value == OUTPUT_NEW { 1 } else { 2 }, Ordering::SeqCst);
                output_done = true;
            }
            STAGE_REPLACE_LEFT if !replace_left => {
                // STAB-1p：先离开根，替换窗口内重新激活；保守目标集仍包含本 CPU。
                crate::cpu::write_cr3(ap_root);
                crate::tlb::record_current(cpu, 0, ap_root);
                AP_REPLACE_LEFT.fetch_or(1u32 << cpu, Ordering::SeqCst);
                replace_left = true;
            }
            STAGE_REPLACE_LEFT if replace_left && !replace_activated => {
                // 叶已替换、请求尚未发布：激活后的首次读取必须见新叶。
                crate::tlb::service_pending();
                if crate::tlb::probe_replace_reached() {
                    crate::cpu::write_cr3(root);
                    crate::tlb::activate_current(cpu, task, root);
                    let value = prima_ostd::mm::read_u64(OUTPUT_VA);
                    AP_REPLACE_WINDOW[cpu]
                        .store(if value == OUTPUT_NEW { 1 } else { 2 }, Ordering::SeqCst);
                    crate::tlb::probe_replace_arrive();
                    replace_activated = true;
                }
            }
            STAGE_REPLACE if replace_activated && !replace_done => {
                // 操作返回后写入区分值；旧翻译会读回上一阶段的新值。
                crate::tlb::service_pending();
                let value = prima_ostd::mm::read_u64(OUTPUT_VA);
                AP_REPLACE_RESULT[cpu].store(
                    if value == OUTPUT_OLD {
                        1
                    } else if value == OUTPUT_NEW {
                        2
                    } else {
                        3
                    },
                    Ordering::SeqCst,
                );
                replace_done = true;
            }
            STAGE_LEAVE if activated && !left => {
                // STAB-1f：卸载后离开根；根 PML4 只有此时才可回收。
                crate::cpu::write_cr3(ap_root);
                crate::tlb::activate_current(cpu, 0, ap_root);
                AP_LEFT.fetch_or(1u32 << cpu, Ordering::SeqCst);
                left = true;
            }
            STAGE_KERNEL_STOP if left && !kernel_gate_done => {
                // CS 门控负例：内核来源开中断接收停核 IPI，但不得停放。
                prima_ostd::arch::sti();
                AP_KERNEL_READY.fetch_or(1u32 << cpu, Ordering::SeqCst);
                while STAGE.load(Ordering::Acquire) == STAGE_KERNEL_STOP {
                    core::hint::spin_loop();
                }
                prima_ostd::arch::cli();
                kernel_gate_done = true;
            }
            STAGE_STOP_USER if left => {
                // 停核阶段：进入第二个真实用户根并以 CPL3 自旋，等待停核 IPI。
                let root2 = ROOT2.load(Ordering::Acquire);
                let task2 = TASK2.load(Ordering::Acquire);
                // 在 AP 根下短暂开中断，排空 shootdown 阶段积压的 pending IPI
                // （handler 负责 EOI；否则 ISR 优先级会阻塞停核向量）。
                prima_ostd::arch::sti();
                for _ in 0..10_000 {
                    core::hint::spin_loop();
                }
                prima_ostd::arch::cli();
                // LAPIC 窗口只在 AP 根/引导根中；切到任务根前读取 SVR。
                AP_SVR[cpu].store(
                    prima_ostd::mm::read_u32(crate::smp::lapic_base() + 0xf0),
                    Ordering::SeqCst,
                );
                crate::cpu::write_cr3(root2);
                crate::tlb::activate_current(cpu, task2, root2);
                AP_USER.fetch_or(1u32 << cpu, Ordering::SeqCst);
                let frame = crate::exc::SretFrame {
                    rip: CODE2_VA,
                    rsp: STACK2_VA + FRAME_SIZE - 16,
                    cs: u64::from(crate::gdt::USER_CS),
                    ss: u64::from(crate::gdt::USER_DS),
                    rflags: 0x202,
                    ..crate::exc::SretFrame::ZERO
                };
                crate::exc::resume(&frame);
            }
            STAGE_RELEASE if witnessed && switched && activated && left => break,
            _ => core::hint::spin_loop(),
        }
    }
    crate::cpu::write_cr3(ap_root);
    crate::tlb::record_current(cpu, 0, 0);
    loop {
        prima_ostd::arch::hlt();
    }
}

/// BSP 侧：建根并运行真实映射、缺确认、延迟确认、重复投递与换根矩阵。
pub fn run(offset: u64) -> Result<Witness, &'static str> {
    let aps = APS.load(Ordering::SeqCst);
    if aps == 0 || aps as usize >= MAX_CPUS {
        return Err("shootdown-cpu-count");
    }
    let rx = Rights::from_rights(&[Right::SegMapR, Right::SegMapX]);
    let rw = Rights::from_rights(&[Right::SegMapR, Right::SegMapW]);
    let map = |phys: u64| crate::mem::phys_to_virt(phys, offset);

    let code = bootstrap::memseg_create(1, 1, rx, offset).map_err(|_| "shootdown-code-seg")?;
    let req = bootstrap::TaskCreateRequest {
        code_seg_cap: code,
        code_offset: 0,
        code_pages: 1,
        load_base: CODE_VA,
        entry: CODE_VA,
        stack_top: STACK_VA + FRAME_SIZE,
        parent_ns_cap: bootstrap::NAMESPACE_CAP_HANDLE,
        root_rights: Rights::from_rights(&[Right::NsResolve]),
        initial_caps: [crate::handle::Handle::ZERO; 2],
        name: 0,
    };
    let parent_root = crate::sched::root(bootstrap::INIT_TASK_ID).ok_or("shootdown-parent-root")?;
    let made = bootstrap::task_create_held(bootstrap::INIT_TASK_ID, &req, parent_root, offset)
        .map_err(|_| "shootdown-create-held")?;
    let seg = bootstrap::memseg_create(1, 2, rw, offset).map_err(|_| "shootdown-data-seg")?;

    bootstrap::memseg_map(
        1,
        seg,
        made.manager_cap,
        0,
        SHARED_VA,
        1,
        rw,
        made.root_phys,
        offset,
    )
    .map_err(|_| "shootdown-first-map")?;
    write_marker(made.root_phys, SHARED_VA, MARK_A, map)?;

    // STAB-1l：输出辅助按 `sched::root(task)` 取目标根；该任务不被调度，
    // 仅登记根以便复用真实 `prepare_task_output`。
    crate::sched::set_root(made.task_id, made.root_phys);
    ROOT.store(made.root_phys, Ordering::Release);
    TASK.store(made.task_id, Ordering::SeqCst);
    STAGE.store(STAGE_GATE, Ordering::SeqCst);
    wait_bits(&AP_ARMED, ap_mask(aps), "shootdown-arm-timeout")?;
    for cpu in 1..=aps as usize {
        if AP_PRE[cpu].load(Ordering::SeqCst) != MARK_A {
            return Err("shootdown-stale-pre");
        }
    }

    // 真实路径：卸载页 0、映射页 1；确认后 AP 必须读到新帧。
    bootstrap::memseg_unmap(1, made.manager_cap, SHARED_VA, 1, made.root_phys, offset)
        .map_err(|_| "shootdown-unmap")?;
    bootstrap::memseg_map(
        1,
        seg,
        made.manager_cap,
        1,
        SHARED_VA,
        1,
        rw,
        made.root_phys,
        offset,
    )
    .map_err(|_| "shootdown-second-map")?;
    write_marker(made.root_phys, SHARED_VA, MARK_B, map)?;
    STAGE.store(STAGE_DONE, Ordering::SeqCst);
    wait_results(
        aps,
        &AP_RESULT,
        1,
        "shootdown-main-timeout",
        "shootdown-main-stale",
        "shootdown-main-unknown",
    )?;

    let mask = ap_mask(aps);
    // 缺确认：抑制 ACK，发送方有界失败；解除后补确认。
    crate::tlb::probe_suppress(true, mask);
    let (ok, ticket) = crate::tlb::probe_issue(mask, SHARED_VA, 1, PROBE_LIMIT);
    if ok {
        return Err("shootdown-timeout-negative");
    }
    crate::tlb::probe_suppress(false, mask);
    for cpu in 1..=aps as usize {
        if !crate::tlb::probe_wait_ack(cpu, ticket, PROBE_LIMIT) {
            return Err("shootdown-late-ack");
        }
    }

    // DG-1：时间源已校准，缺确认等待由**物理截止**返回（迭代上限取 MAX）。
    crate::tlb::probe_suppress(true, mask);
    let deadline_ticket =
        crate::tlb::probe_deadline(mask, SHARED_VA, 1).ok_or("shootdown-deadline-negative")?;
    crate::tlb::probe_suppress(false, mask);
    for cpu in 1..=aps as usize {
        if !crate::tlb::probe_wait_ack(cpu, deadline_ticket, DEADLINE_LATE_LIMIT) {
            return Err("shootdown-deadline-late-ack");
        }
    }
    let ack_deadline = 1;

    // 重复投递：不发布新 ticket，只重投 IPI；目标只计一次忽略。
    crate::tlb::probe_arm_duplicate(mask);
    for cpu in 1..=aps as usize {
        if !crate::tlb::probe_redeliver(cpu) {
            return Err("shootdown-redeliver");
        }
    }
    for cpu in 1..=aps as usize {
        wait_duplicate(cpu)?;
    }

    // 并发换根：AP 离开 R 后仍接收保守失效；换回 R 后读到新映射。
    STAGE.store(STAGE_SWITCH, Ordering::SeqCst);
    wait_bits(&AP_SWITCHED, mask, "shootdown-switch-timeout")?;
    bootstrap::memseg_unmap(1, made.manager_cap, SHARED_VA, 1, made.root_phys, offset)
        .map_err(|_| "shootdown-switch-unmap")?;
    bootstrap::memseg_map(
        1,
        seg,
        made.manager_cap,
        0,
        SHARED_VA,
        1,
        rw,
        made.root_phys,
        offset,
    )
    .map_err(|_| "shootdown-switch-map")?;
    write_marker(made.root_phys, SHARED_VA, MARK_A, map)?;
    STAGE.store(STAGE_DONE2, Ordering::SeqCst);
    wait_results(
        aps,
        &AP_SWITCH_RESULT,
        1,
        "shootdown-switch-timeout",
        "shootdown-switch-stale",
        "shootdown-switch-unknown",
    )?;

    // STAB-1e：BSP 持有该根的卸载 guard，AP 重新进入必须在 `activate_current`
    // 中等待；确认完成前任何 AP 都不得返回执行。
    let guard = crate::tlb::begin_mutation(made.root_phys);
    STAGE.store(STAGE_ACTIVATE, Ordering::SeqCst);
    wait_bits(&AP_ACTIVATING, mask, "shootdown-activate-arm-timeout")?;
    // 给“未等待的实现”足够时间暴露；有等待时 ACTIVATED 必为 0。
    for _ in 0..50_000 {
        core::hint::spin_loop();
    }
    if AP_ACTIVATED.load(Ordering::SeqCst) != 0 {
        return Err("shootdown-activate-no-wait");
    }
    drop(guard);
    wait_bits(&AP_ACTIVATED, mask, "shootdown-activate-timeout")?;
    wait_results(
        aps,
        &AP_ACTIVATE_RESULT,
        1,
        "shootdown-activate-timeout",
        "shootdown-activate-stale",
        "shootdown-activate-unknown",
    )?;

    // STAB-1l：跨 CPU 输出 COW。AP 仍以 R 为当前根；输出页先改成 COW 只读，
    // AP 读取后把旧翻译装入 TLB，BSP 再走真实 `prepare_task_output` 换叶。
    let out_seg = bootstrap::memseg_create(1, 2, rw, offset).map_err(|_| "shootdown-output-seg")?;
    bootstrap::memseg_map(
        1,
        out_seg,
        made.manager_cap,
        0,
        OUTPUT_VA,
        1,
        rw,
        made.root_phys,
        offset,
    )
    .map_err(|_| "shootdown-output-map")?;
    write_marker(made.root_phys, OUTPUT_VA, OUTPUT_OLD, map)?;
    let leaf =
        vspace::read_leaf(made.root_phys, OUTPUT_VA, map).map_err(|_| "shootdown-output-leaf")?;
    vspace::write_leaf_raw(
        made.root_phys,
        OUTPUT_VA,
        (leaf & !vspace::PT_WRITABLE) | vspace::PT_COW,
        map,
    )
    .map_err(|_| "shootdown-output-cow")?;
    STAGE.store(STAGE_OUTPUT_READ, Ordering::SeqCst);
    wait_bits(&AP_OUTPUT_READY, mask, "shootdown-output-arm-timeout")?;
    for cpu in 1..=aps as usize {
        if AP_OUTPUT_PRE[cpu].load(Ordering::SeqCst) != 1 {
            return Err("shootdown-output-stale-pre");
        }
    }
    let output = crate::syscall::prepare_task_output(TASK.load(Ordering::SeqCst), OUTPUT_VA, 8)
        .map_err(|_| "shootdown-output-prepare")?;
    output.write(&OUTPUT_NEW.to_le_bytes(), map);
    let leaf = vspace::read_leaf(made.root_phys, OUTPUT_VA, map)
        .map_err(|_| "shootdown-output-newleaf")?;
    if leaf & vspace::PT_WRITABLE == 0 {
        return Err("shootdown-output-not-writable");
    }
    STAGE.store(STAGE_OUTPUT, Ordering::SeqCst);
    wait_results(
        aps,
        &AP_OUTPUT,
        1,
        "shootdown-output-timeout",
        "shootdown-output-stale",
        "shootdown-output-unknown",
    )?;

    // STAB-1p：写后取目标集顺序。输出叶重新标为 COW 只读，AP 先离开根；
    // `prepare_task_output` 分配新帧、替换叶，之后才进入 `shootdown_range`。
    // 探针在该处开窗：AP 此时激活必须看到新叶；若实现先取目标集后写叶，
    // 窗口会开在旧叶上，AP 的首次读取在失效请求发布前就会暴露陈旧值。
    let leaf =
        vspace::read_leaf(made.root_phys, OUTPUT_VA, map).map_err(|_| "shootdown-replace-leaf")?;
    vspace::write_leaf_raw(
        made.root_phys,
        OUTPUT_VA,
        (leaf & !vspace::PT_WRITABLE) | vspace::PT_COW,
        map,
    )
    .map_err(|_| "shootdown-replace-cow")?;
    STAGE.store(STAGE_REPLACE_LEFT, Ordering::SeqCst);
    wait_bits(&AP_REPLACE_LEFT, mask, "shootdown-replace-left-timeout")?;
    crate::tlb::probe_arm_replace(aps);
    let output = crate::syscall::prepare_task_output(TASK.load(Ordering::SeqCst), OUTPUT_VA, 8)
        .map_err(|_| "shootdown-replace-prepare")?;
    output.write(&OUTPUT_OLD.to_le_bytes(), map);
    STAGE.store(STAGE_REPLACE, Ordering::SeqCst);
    wait_results(
        aps,
        &AP_REPLACE_RESULT,
        1,
        "shootdown-replace-timeout",
        "shootdown-replace-stale",
        "shootdown-replace-unknown",
    )?;
    for cpu in 1..=aps as usize {
        if AP_REPLACE_WINDOW[cpu].load(Ordering::SeqCst) != 1 {
            return Err("shootdown-replace-window");
        }
    }

    // STAB-1f：在 AP 仍激活该根时销毁任务；映射拆除走真实路径，
    // 根 PML4 必须等 AP 离开后才回收。
    STAGE.store(STAGE_DESTROY, Ordering::SeqCst);
    bootstrap::task_destroy(
        bootstrap::INIT_TASK_ID,
        made.task_id,
        Some(made.root_phys),
        offset,
    )
    .map_err(|_| "shootdown-destroy")?;
    if crate::tlb::retired_root_count() == 0 {
        return Err("shootdown-root-freed-early");
    }
    if !crate::tlb::is_retired(made.root_phys) {
        return Err("shootdown-root-not-retired");
    }
    // STAB-1m：AP 仍在根上时反复驱动回收，根必须继续滞留——释放只允许在
    // 最后一个 CPU 离开之后发生。
    for _ in 0..4 {
        crate::tlb::drain_retired_roots();
        if !crate::tlb::is_retired(made.root_phys) {
            return Err("shootdown-root-freed-while-active");
        }
    }
    STAGE.store(STAGE_LEAVE, Ordering::SeqCst);
    wait_bits(&AP_LEFT, mask, "shootdown-leave-timeout")?;
    crate::tlb::drain_retired_roots();
    if crate::tlb::retired_root_count() != 0 || crate::tlb::is_retired(made.root_phys) {
        return Err("shootdown-root-leak");
    }

    // CS 门控负例：AP 在内核态开中断接收停核 IPI，但必须不停放。
    STAGE.store(STAGE_KERNEL_STOP, Ordering::SeqCst);
    wait_bits(&AP_KERNEL_READY, mask, "shootdown-kernelstop-arm")?;
    let gate_ticket = crate::stop::request(mask);
    let mut gate_irq = false;
    for _ in 0..100 {
        for cpu in 1..=aps as usize {
            let _ = crate::smp::stop_cpu(cpu);
        }
        for _ in 0..1000 {
            core::hint::spin_loop();
        }
        if crate::stop::irq_count() > 0 {
            gate_irq = true;
            break;
        }
    }
    if !gate_irq {
        return Err("shootdown-cs-noirq");
    }
    if (1..=aps as usize).any(|cpu| crate::stop::stopped(cpu, gate_ticket)) {
        return Err("shootdown-cs-stopped");
    }
    if crate::stop::cpl3_count() != 0 {
        return Err("shootdown-cs-cpl3");
    }

    // STAB-1g：第二个根；AP 进入 CPL3 后由 CS 感知的停核 IPI 停放。
    let code2 = bootstrap::memseg_create(1, 1, rx, offset).map_err(|_| "shootdown-stop-code")?;
    let req2 = bootstrap::TaskCreateRequest {
        code_seg_cap: code2,
        code_offset: 0,
        code_pages: 1,
        load_base: CODE2_VA,
        entry: CODE2_VA,
        stack_top: STACK2_VA + FRAME_SIZE,
        parent_ns_cap: bootstrap::NAMESPACE_CAP_HANDLE,
        root_rights: Rights::from_rights(&[Right::NsResolve]),
        initial_caps: [crate::handle::Handle::ZERO; 2],
        name: 0,
    };
    let made2 = bootstrap::task_create_held(bootstrap::INIT_TASK_ID, &req2, parent_root, offset)
        .map_err(|_| "shootdown-stop-held")?;
    let stack2 = bootstrap::memseg_create(1, 1, rw, offset).map_err(|_| "shootdown-stop-stack")?;
    bootstrap::memseg_map(
        1,
        stack2,
        made2.manager_cap,
        0,
        STACK2_VA,
        1,
        rw,
        made2.root_phys,
        offset,
    )
    .map_err(|_| "shootdown-stop-stack-map")?;
    let marker_seg =
        bootstrap::memseg_create(1, 1, rw, offset).map_err(|_| "shootdown-stop-marker")?;
    bootstrap::memseg_map(
        1,
        marker_seg,
        made2.manager_cap,
        0,
        MARKER_VA,
        1,
        rw,
        made2.root_phys,
        offset,
    )
    .map_err(|_| "shootdown-stop-marker-map")?;
    let marker = vspace::read_user_leaf(made2.root_phys, MARKER_VA, map)
        .map_err(|_| "shootdown-stop-marker-leaf")?;
    let marker_frame = map(marker & vspace::PT_ADDR_MASK);
    prima_ostd::mm::write_u64(marker_frame, 0);
    let pte = vspace::read_user_leaf(made2.root_phys, CODE2_VA, map)
        .map_err(|_| "shootdown-stop-leaf")?;
    // pushfq; pop eax; mov [MARKER_VA+4], eax;
    // mov eax, imm32; mov [MARKER_VA], eax; jmp $
    prima_ostd::mm::write_bytes(
        map(pte & vspace::PT_ADDR_MASK),
        &[
            0x9c, 0x58, 0x89, 0x04, 0x25, 0x04, 0x00, 0x40, 0x00, 0xb8, 0x78, 0x56, 0x34, 0x12,
            0x89, 0x04, 0x25, 0x00, 0x00, 0x40, 0x00, 0xeb, 0xfe,
        ],
    );
    ROOT2.store(made2.root_phys, Ordering::Release);
    TASK2.store(made2.task_id, Ordering::SeqCst);
    STAGE.store(STAGE_STOP_USER, Ordering::SeqCst);
    wait_bits(&AP_USER, mask, "shootdown-stop-user-timeout")?;
    let mut user_spins = 0u32;
    while prima_ostd::mm::read_u32(marker_frame) != MARKER_VALUE {
        if user_spins >= PROBE_LIMIT {
            return Err("shootdown-stop-nouser");
        }
        core::hint::spin_loop();
        user_spins += 1;
    }
    if prima_ostd::mm::read_u32(marker_frame.wrapping_add(4)) & 0x200 == 0 {
        return Err("shootdown-stop-if");
    }

    let ticket = crate::stop::request(mask);
    let mut spins = 0u32;
    let mut sent_any = false;
    loop {
        let mut pending = 0u32;
        for cpu in 1..=aps as usize {
            if !crate::stop::stopped(cpu, ticket) {
                pending |= 1u32 << cpu;
            }
        }
        if pending == 0 {
            break;
        }
        if spins % 64 == 0 {
            for cpu in 1..=aps as usize {
                sent_any |= crate::smp::stop_cpu(cpu);
            }
        }
        if spins >= PROBE_LIMIT {
            return Err(if !sent_any {
                "shootdown-stop-send"
            } else if (1..=aps as usize).any(|cpu| AP_SVR[cpu].load(Ordering::SeqCst) & 0x100 == 0)
            {
                "shootdown-stop-svr"
            } else if crate::stop::irq_count() == 0 {
                "shootdown-stop-nodeliver"
            } else if crate::stop::cpl3_count() == 0 {
                "shootdown-stop-nocpl3"
            } else if (0..MAX_CPUS)
                .any(|cpu| crate::stop::cpl3_on(cpu) > 0 && mask & (1u32 << cpu) == 0)
            {
                "shootdown-stop-wrongcpu"
            } else if (1..=aps as usize)
                .any(|cpu| crate::stop::cpl3_on(cpu) > 0 && crate::stop::request_ticket(cpu) == 0)
            {
                "shootdown-stop-req0"
            } else if (1..=aps as usize).any(|cpu| {
                crate::stop::cpl3_on(cpu) > 0
                    && crate::stop::seen_ticket(cpu) >= crate::stop::request_ticket(cpu)
            }) {
                "shootdown-stop-seen"
            } else if (1..=aps as usize)
                .any(|cpu| crate::stop::cpl3_on(cpu) > 0 && crate::stop::passed_on(cpu) > 0)
            {
                "shootdown-stop-store"
            } else {
                "shootdown-stop-late"
            });
        }
        core::hint::spin_loop();
        spins += 1;
    }

    // STAB-4b：在 guest 内对活的任务域执行一次 Capability 配额/隔离/恢复检查。
    let (filled, isolated, recovered) =
        bootstrap::probe_capability_quota(bootstrap::INIT_TASK_ID, made2.task_id)?;
    let cap_quota = filled & isolated & recovered;
    // STAB-4c：guest 内 Task 域配额/隔离/线程退出后恢复。
    let (task_filled, task_isolated, task_recovered) =
        bootstrap::probe_task_quota(bootstrap::INIT_TASK_ID)?;
    let task_quota = task_filled & task_isolated & task_recovered;
    // STAB-4e：guest 内 IPC 队列域配额/跨域隔离/出队后恢复。
    let (queue_filled, queue_isolated, queue_recovered) =
        bootstrap::probe_queue_quota(bootstrap::INIT_TASK_ID)?;
    let queue_quota = queue_filled & queue_isolated & queue_recovered;
    let (space, other_space) = bootstrap::gate::with_state(|state| {
        Ok((
            state.task_domain(bootstrap::INIT_TASK_ID),
            state.task_domain(made2.task_id),
        ))
    })
    .map_err(|_| "table-quota-domain")?;
    let table_quota = crate::frames::probe_table_quota(space, other_space)?;
    // DG-3-4 / 7-C：用 guest 的真实域 id 在独立 CPU 账本上验证预算/节流/隔离/补给。
    let cpu_quota = crate::quota::probe_cpu_quota(space, other_space)?;

    let rounds = aps;
    Ok(Witness {
        cpus: aps + 1,
        rounds,
        stale_pre: rounds,
        fresh_post: rounds,
        late_ack: rounds,
        duplicate_ignored: rounds,
        ack_timeout: 1,
        switch_safe: rounds,
        activate_wait: rounds,
        retire_safe: 1,
        stop_safe: rounds,
        cs_gate: rounds,
        output_cow: rounds,
        retire_hold: 1,
        replace_order: rounds,
        cap_quota,
        task_quota,
        queue_quota,
        table_quota,
        cpu_quota,
        ack_deadline,
    })
}

fn write_marker(
    root: u64,
    va: u64,
    marker: u64,
    map: impl Fn(u64) -> u64 + Copy,
) -> Result<(), &'static str> {
    let pte = vspace::read_user_leaf(root, va, &map).map_err(|_| "shootdown-leaf")?;
    prima_ostd::mm::write_u64(map(pte & vspace::PT_ADDR_MASK), marker);
    Ok(())
}

fn wait_bits(bits: &AtomicU32, expected: u32, reason: &'static str) -> Result<(), &'static str> {
    let mut spins = 0u32;
    while bits.load(Ordering::SeqCst) & expected != expected {
        if spins >= PROBE_LIMIT {
            return Err(reason);
        }
        core::hint::spin_loop();
        spins += 1;
    }
    Ok(())
}

fn wait_results(
    aps: u32,
    results: &[AtomicU32; MAX_CPUS],
    expected: u32,
    timeout: &'static str,
    stale: &'static str,
    other: &'static str,
) -> Result<(), &'static str> {
    for cpu in 1..=aps as usize {
        let mut spins = 0u32;
        loop {
            match results[cpu].load(Ordering::SeqCst) {
                value if value == expected => break,
                2 => return Err(stale),
                3 => return Err(other),
                _ => {}
            }
            if spins >= PROBE_LIMIT {
                return Err(timeout);
            }
            core::hint::spin_loop();
            spins += 1;
        }
    }
    Ok(())
}

fn wait_duplicate(cpu: usize) -> Result<(), &'static str> {
    let mut spins = 0u32;
    while crate::tlb::probe_duplicates(cpu) != 1 {
        if spins >= PROBE_LIMIT {
            return Err("shootdown-duplicate");
        }
        core::hint::spin_loop();
        spins += 1;
    }
    Ok(())
}
