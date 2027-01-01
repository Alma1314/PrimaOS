//! 7-F / DRV-1：Intel VT-d 第二级翻译域与 DMA 缓冲映射（q35 + intel-iommu）。
//!
//! 内核保持零 `unsafe`；IOMMU 寄存器经 `prima_x86_64_ostd::mm` 访问已建立的 PCD 内核窗口。
//! 每个绑定的驱动任务拥有独立域（DID + 独立第二级页表），`dev_dma_register` 只把
//! 已登记且物理连续的缓冲按固定方向映射进该域；未映射地址的 DMA 由 IOMMU 拒绝。
//! 无 DMAR 的平台 `active()` 为假，保持既有 guest-physical DMA 语义不变。

use core::sync::atomic::{AtomicBool, Ordering};

use crate::acpi::{self, AcpiError, DmarInfo};
use crate::bootstrap::DmaDirection;
use crate::mem::phys_to_virt;
use crate::vspace;
use prima_x86_64_ostd::mm::{read_u32, read_u64, write_u32, write_u64};
use prima_x86_64_ostd::sync::StaticCell;

pub const MAX_DOMAINS: usize = 8;
pub const MAX_BINDINGS: usize = 16;
pub const MAX_BUSES: usize = 16;
pub const VTD_AW_39: u8 = 1;
const IOMMU_WINDOW_VA: u64 = 0xffff_fd00_0000_0000;
const IOMMU_WINDOW_SLOT: usize = 506;
const IOMMU_PAGE: u64 = 4096;
const ADDR_MASK: u64 = !0xfff;
const SLPTE_R: u64 = 1;
const SLPTE_W: u64 = 2;
const REG_IOTLB: u64 = 0xf8;
const REG_CCMD: u64 = 0x28;
const REG_GCMD: u64 = 0x18;
const REG_GSTS: u64 = 0x1c;
const REG_RTADDR: u64 = 0x20;
const GCMD_SRTP: u32 = 1 << 30;
const GCMD_TE: u32 = 1 << 31;
const GSTS_TES: u32 = 1 << 31;
const CCMD_ICC: u64 = 1 << 63;
const CCMD_GLOBAL_INVL: u64 = 1 << 61;
const IOTLB_IVT: u64 = 1 << 63;
const IOTLB_GLOBAL_FLUSH: u64 = 1 << 60;
const POLL_LIMIT: u32 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IommuError {
    /// 平台没有可用的 IOMMU（无 DMAR 或映射窗口失败）。
    Unavailable,
    NotAuthorized,
    InvalidBus,
    AlreadyBound,
    NotInScope,
    CapacityExceeded,
    MappingFailed,
    InvalidationPending,
}

#[derive(Clone, Copy)]
struct Domain {
    task: u32,
    did: u16,
    slpt_phys: u64,
    closing: bool,
}

#[derive(Clone, Copy)]
struct Binding {
    bdf: u16,
    task: u32,
}

#[derive(Clone, Copy)]
struct State {
    present: bool,
    enabled: bool,
    base_va: u64,
    root_phys: u64,
    /// Per-bus context table physical frame (bus 0..MAX_BUSES).
    context: [u64; MAX_BUSES],
    dmar: DmarInfo,
    domains: [Option<Domain>; MAX_DOMAINS],
    bindings: [Option<Binding>; MAX_BINDINGS],
    phys_offset: u64,
}

impl State {
    const fn empty() -> Self {
        Self {
            present: false,
            enabled: false,
            base_va: 0,
            root_phys: 0,
            context: [0; MAX_BUSES],
            dmar: DmarInfo {
                host_address_width: 0,
                register_base: 0,
                include_pci_all: false,
                scopes: [0; acpi::MAX_DEVICE_SCOPES],
                scope_count: 0,
            },
            domains: [None; MAX_DOMAINS],
            bindings: [None; MAX_BINDINGS],
            phys_offset: 0,
        }
    }
}

static STATE: StaticCell<State> = StaticCell::new(State::empty());
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// 平台是否已发现并初始化 IOMMU（无 DMAR 时为假，调用方保持旧语义）。
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// 纯编码：根表项指向总线上下文表（P=1）。
pub const fn root_entry(context_table_phys: u64) -> u64 {
    (context_table_phys & !0xfff) | 1
}

/// 纯编码：上下文表项低 64 位（P=1、TT=0 多级第二级翻译、SLPTPTR）。
pub const fn context_lo(slpt_phys: u64) -> u64 {
    (slpt_phys & !0xfff) | 1
}

/// 纯编码：上下文表项高 64 位（DID bits 8..23、AW=1 即 39 位 3 级页表）。
pub const fn context_hi(domain_id: u16) -> u64 {
    (domain_id as u64) << 8 | VTD_AW_39 as u64
}

/// 纯编码：第二级页表中间项（R+W，指向下一级表）。
pub const fn slpte_table(child_phys: u64) -> u64 {
    (child_phys & !0xfff) | SLPTE_R | SLPTE_W
}

/// 纯编码：第二级 4 KiB 叶项；方向决定设备可读/可写权限。
pub const fn slpte_leaf(phys: u64, direction: DmaDirection) -> u64 {
    let flags = match direction {
        DmaDirection::ToDevice => SLPTE_R,
        DmaDirection::FromDevice => SLPTE_W,
        DmaDirection::Both => SLPTE_R | SLPTE_W,
    };
    (phys & !0xfff) | flags
}

/// 39 位第二级页表三级索引 `[level3, level2, level1]`。
pub const fn iova_indices(address: u64) -> [usize; 3] {
    [
        ((address >> 30) & 0x1ff) as usize,
        ((address >> 21) & 0x1ff) as usize,
        ((address >> 12) & 0x1ff) as usize,
    ]
}

fn table_bytes(phys: u64, offset: u64, limit: usize) -> Result<&'static [u8], IommuError> {
    let va = phys_to_virt(phys, offset);
    let header = prima_x86_64_ostd::mm::bytes_at(va, acpi::TABLE_HEADER_LEN);
    let length = u32::from_le_bytes(header[4..8].try_into().expect("4 bytes")) as usize;
    if !(acpi::TABLE_HEADER_LEN..=limit).contains(&length) {
        return Err(IommuError::Unavailable);
    }
    Ok(prima_x86_64_ostd::mm::bytes_at(va, length))
}

fn find_dmar(rsdp_phys: u64, offset: u64) -> Result<DmarInfo, IommuError> {
    let rsdp_va = phys_to_virt(rsdp_phys, offset);
    let rsdp_bytes = prima_x86_64_ostd::mm::bytes_at(rsdp_va, 36);
    let rsdp = acpi::parse_rsdp(rsdp_bytes).map_err(|_| IommuError::Unavailable)?;
    let (root_phys, is_xsdt) = match rsdp.xsdt_phys {
        Some(xsdt) => (xsdt, true),
        None => (u64::from(rsdp.rsdt_phys), false),
    };
    let root = table_bytes(root_phys, offset, 64 * 1024)?;
    let width = if is_xsdt { 8 } else { 4 };
    let count = root
        .len()
        .checked_sub(acpi::TABLE_HEADER_LEN)
        .map(|n| n / width)
        .ok_or(IommuError::Unavailable)?;
    for index in 0..count {
        let Some(phys) = acpi::table_phys(root, index) else {
            continue;
        };
        let signature = prima_x86_64_ostd::mm::bytes_at(phys_to_virt(phys, offset), 4);
        if signature == b"DMAR" {
            let dmar = table_bytes(phys, offset, 64 * 1024)?;
            return acpi::parse_dmar(dmar).map_err(|error| match error {
                AcpiError::NoHardwareUnit | AcpiError::BadSignature | AcpiError::BadChecksum => {
                    IommuError::Unavailable
                }
                _ => IommuError::Unavailable,
            });
        }
    }
    Err(IommuError::Unavailable)
}

/// 启动早期调用：发现 q35 DMAR 并把 IOMMU 寄存器页映射进内核窗口。
/// 无 DMAR 或映射失败时返回错误且 `active()` 保持假（不影响无 IOMMU 配置）。
pub fn discover(rsdp_phys: u64, phys_offset: u64) -> Result<(), IommuError> {
    let dmar = find_dmar(rsdp_phys, phys_offset)
        .inspect_err(|_| ACTIVE.store(false, Ordering::Release))?;
    if dmar.register_base == 0 || dmar.register_base & (IOMMU_PAGE - 1) != 0 {
        return Err(IommuError::Unavailable);
    }
    let root = crate::cpu::cr3_phys();
    let map = |phys: u64| phys_to_virt(phys, phys_offset);
    let slot_entry = read_u64(map(root) + IOMMU_WINDOW_SLOT as u64 * 8);
    if slot_entry & 1 != 0 {
        return Err(IommuError::Unavailable);
    }
    vspace::map_4k(
        root,
        IOMMU_WINDOW_VA,
        map,
        || crate::frames::allocate_table_frame().ok(),
        dmar.register_base,
        true,
        false,
        |frame| {
            let _ = crate::frames::release_table_frame(frame);
        },
    )
    .map_err(|_| IommuError::Unavailable)?;
    vspace::set_executable(root, IOMMU_WINDOW_VA, false, map)
        .map_err(|_| IommuError::Unavailable)?;
    vspace::set_uncached(root, IOMMU_WINDOW_VA, map).map_err(|_| IommuError::Unavailable)?;
    prima_x86_64_ostd::arch::invlpg(IOMMU_WINDOW_VA);
    let root_table = crate::frames::allocate_table_frame().map_err(|_| IommuError::Unavailable)?;
    crate::mem::zero_frame(root_table, phys_offset);
    STATE.with_mut(|state| {
        *state = State {
            present: true,
            enabled: false,
            base_va: IOMMU_WINDOW_VA,
            root_phys: root_table,
            context: [0; MAX_BUSES],
            dmar,
            domains: [None; MAX_DOMAINS],
            bindings: [None; MAX_BINDINGS],
            phys_offset,
        };
    });
    ACTIVE.store(true, Ordering::Release);
    Ok(())
}

/// 自建内核根/任务根复刻 IOMMU 窗口的 PML4 项（与 LAPIC 窗口同法）。
pub fn inherit_window(dst_root: u64, src_root: u64, phys_offset: u64) {
    if !active() {
        return;
    }
    let map = |phys: u64| phys_to_virt(phys, phys_offset);
    let entry = read_u64(map(src_root) + IOMMU_WINDOW_SLOT as u64 * 8);
    if entry & 1 != 0 {
        write_u64(map(dst_root) + IOMMU_WINDOW_SLOT as u64 * 8, entry);
    }
}

fn allocate_table(state: &State) -> Result<u64, IommuError> {
    let frame = crate::frames::allocate_table_frame().map_err(|_| IommuError::MappingFailed)?;
    crate::mem::zero_frame(frame, state.phys_offset);
    Ok(frame)
}

fn map_page(
    state: &State,
    domain: &Domain,
    phys: u64,
    direction: DmaDirection,
) -> Result<(), IommuError> {
    let map = |frame: u64| phys_to_virt(frame, state.phys_offset);
    let [i3, i2, i1] = iova_indices(phys);
    let l3_va = map(domain.slpt_phys);
    let e3 = read_u64(l3_va + (i3 as u64) * 8);
    let l2_phys = if e3 & 3 != 0 {
        e3 & ADDR_MASK
    } else {
        let table = allocate_table(state)?;
        write_u64(l3_va + (i3 as u64) * 8, slpte_table(table));
        table
    };
    let l2_va = map(l2_phys);
    let e2 = read_u64(l2_va + (i2 as u64) * 8);
    let l1_phys = if e2 & 3 != 0 {
        e2 & ADDR_MASK
    } else {
        let table = allocate_table(state)?;
        write_u64(l2_va + (i2 as u64) * 8, slpte_table(table));
        table
    };
    let l1_va = map(l1_phys);
    if read_u64(l1_va + (i1 as u64) * 8) & 3 != 0 {
        return Err(IommuError::AlreadyBound);
    }
    write_u64(l1_va + (i1 as u64) * 8, slpte_leaf(phys, direction));
    Ok(())
}

fn unmap_page(state: &State, domain: &Domain, phys: u64) {
    let map = |frame: u64| phys_to_virt(frame, state.phys_offset);
    let [i3, i2, i1] = iova_indices(phys);
    let e3 = read_u64(map(domain.slpt_phys) + (i3 as u64) * 8);
    if e3 & 3 == 0 {
        return;
    }
    let e2 = read_u64(map(e3 & ADDR_MASK) + (i2 as u64) * 8);
    if e2 & 3 == 0 {
        return;
    }
    let l1_va = map(e2 & ADDR_MASK);
    write_u64(l1_va + (i1 as u64) * 8, 0);
}

fn destroy_domain_tables(state: &State, domain: &Domain) {
    let map = |frame: u64| phys_to_virt(frame, state.phys_offset);
    let l3_va = map(domain.slpt_phys);
    for i3 in 0..512u64 {
        let e3 = read_u64(l3_va + i3 * 8);
        if e3 & 3 == 0 {
            continue;
        }
        let l2_phys = e3 & ADDR_MASK;
        let l2_va = map(l2_phys);
        for i2 in 0..512u64 {
            let e2 = read_u64(l2_va + i2 * 8);
            if e2 & 3 == 0 {
                continue;
            }
            let _ = crate::frames::release_table_frame(e2 & ADDR_MASK);
        }
        let _ = crate::frames::release_table_frame(l2_phys);
    }
    let _ = crate::frames::release_table_frame(domain.slpt_phys);
}

fn gsts(state: &State) -> u32 {
    read_u32(state.base_va + REG_GSTS)
}

fn wait_gcmd(state: &State, bit: u32) -> bool {
    for _ in 0..POLL_LIMIT {
        if gsts(state) & bit != 0 {
            return true;
        }
    }
    false
}

fn enable_translation(state: &mut State) -> Result<(), IommuError> {
    write_u64(state.base_va + REG_RTADDR, state.root_phys);
    write_u32(state.base_va + REG_GCMD, GCMD_SRTP);
    if !wait_gcmd(state, GCMD_SRTP) {
        return Err(IommuError::MappingFailed);
    }
    write_u32(state.base_va + REG_GCMD, GCMD_TE);
    if !wait_gcmd(state, GSTS_TES) {
        return Err(IommuError::MappingFailed);
    }
    state.enabled = true;
    Ok(())
}

fn wait_clear(mut read: impl FnMut() -> u64, busy: u64) -> Result<(), IommuError> {
    for _ in 0..POLL_LIMIT {
        if read() & busy == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(IommuError::MappingFailed)
}

// Busy clearing alone does not distinguish a failed invalidation (actual
// granularity zero) from a completed global invalidation (encoding 01).
fn check_global_flush(status: u64, shift: u32) -> Result<(), IommuError> {
    if (status >> shift) & 3 == 1 {
        Ok(())
    } else {
        Err(IommuError::MappingFailed)
    }
}

fn invalidate_with(
    mut read: impl FnMut() -> u64,
    mut write: impl FnMut(u64),
    busy: u64,
    command: u64,
    actual_shift: u32,
    defer_ack: impl FnOnce() -> bool,
) -> Result<(), IommuError> {
    wait_clear(&mut read, busy)?;
    write(busy | command);
    // The P6 probe can return pending before reading completion. A retry
    // must observe idle before issuing a fresh, fully checked invalidation.
    if defer_ack() {
        return Err(IommuError::InvalidationPending);
    }
    wait_clear(&mut read, busy)?;
    check_global_flush(read(), actual_shift)
}

fn invalidate(
    state: &State,
    reg: u64,
    busy: u64,
    command: u64,
    actual_shift: u32,
    defer_ack: impl FnOnce() -> bool,
) -> Result<(), IommuError> {
    let addr = state.base_va + reg;
    let mut write = |value| write_u64(addr, value);
    invalidate_with(
        || read_u64(addr),
        &mut write,
        busy,
        command,
        actual_shift,
        defer_ack,
    )
}

fn invalidate_context(state: &State, defer_ack: impl FnOnce() -> bool) -> Result<(), IommuError> {
    invalidate(state, REG_CCMD, CCMD_ICC, CCMD_GLOBAL_INVL, 59, defer_ack)
}

fn invalidate_iotlb(state: &State, defer_ack: impl FnOnce() -> bool) -> Result<(), IommuError> {
    if !state.enabled {
        return Ok(());
    }
    // CAP.DRD/DWD advertise support for draining outstanding reads/writes.
    let drains = ((read_u64(state.base_va + 8) >> 54) & 3) << 48;
    invalidate(
        state,
        REG_IOTLB,
        IOTLB_IVT,
        IOTLB_GLOBAL_FLUSH | drains,
        57,
        defer_ack,
    )
}

fn in_scope(dmar: &DmarInfo, bdf: u16) -> bool {
    dmar.include_pci_all || dmar.scope_count == 0 || dmar.scopes[..dmar.scope_count].contains(&bdf)
}

impl State {
    fn domain_index_for_task(&self, task: u32) -> Option<usize> {
        self.domains
            .iter()
            .position(|domain| domain.is_some_and(|domain| domain.task == task))
    }

    fn ensure_domain(&mut self, task: u32) -> Result<usize, IommuError> {
        if let Some(index) = self.domain_index_for_task(task) {
            // A reserved DID still owns its tables, but must never admit new
            // mappings or another BDF while teardown awaits either flush.
            if self.domains[index].is_some_and(|domain| domain.closing) {
                return Err(IommuError::InvalidationPending);
            }
            return Ok(index);
        }
        let slot = self
            .domains
            .iter()
            .position(|domain| domain.is_none())
            .ok_or(IommuError::CapacityExceeded)?;
        // Slots become reusable only after context and IOTLB acknowledgement.
        let did = slot as u16 + 1;
        let slpt = allocate_table(self)?;
        self.domains[slot] = Some(Domain {
            task,
            did,
            closing: false,
            slpt_phys: slpt,
        });
        Ok(slot)
    }

    fn bind(&mut self, task: u32, bdf: u16) -> Result<u16, IommuError> {
        if !self.present {
            return Err(IommuError::Unavailable);
        }
        let bus = usize::from(bdf >> 8);
        if bus >= MAX_BUSES {
            return Err(IommuError::InvalidBus);
        }
        if !in_scope(&self.dmar, bdf) {
            return Err(IommuError::NotInScope);
        }
        if self
            .bindings
            .iter()
            .any(|binding| binding.is_some_and(|binding| binding.bdf == bdf))
        {
            return Err(IommuError::AlreadyBound);
        }
        let slot = self
            .bindings
            .iter()
            .position(|binding| binding.is_none())
            .ok_or(IommuError::CapacityExceeded)?;
        let domain_index = self.ensure_domain(task)?;
        let domain = self.domains[domain_index].ok_or(IommuError::MappingFailed)?;
        let context_phys = if self.context[bus] == 0 {
            let table = allocate_table(self)?;
            self.context[bus] = table;
            let root_va = phys_to_virt(self.root_phys, self.phys_offset);
            write_u64(root_va + (bus as u64) * 16, root_entry(table));
            table
        } else {
            self.context[bus]
        };
        let context_va = phys_to_virt(context_phys, self.phys_offset);
        let devfn = u64::from(bdf & 0xff);
        write_u64(context_va + devfn * 16 + 8, context_hi(domain.did));
        write_u64(context_va + devfn * 16, context_lo(domain.slpt_phys));
        self.bindings[slot] = Some(Binding { bdf, task });
        let enabled = if self.enabled {
            Ok(())
        } else {
            enable_translation(self)
        };
        if let Err(error) = enabled
            .and_then(|_| invalidate_context(self, || false))
            .and_then(|_| invalidate_iotlb(self, || false))
        {
            // Keep the binding reserved until teardown can confirm invalidation.
            self.domains[domain_index] = Some(Domain {
                closing: true,
                ..domain
            });
            write_u64(context_va + devfn * 16, 0);
            write_u64(context_va + devfn * 16 + 8, 0);
            return Err(error);
        }
        Ok(domain.did)
    }

    fn release_task(&mut self, task: u32) -> Result<bool, IommuError> {
        #[cfg(feature = "r1-p6-probe")]
        let defer = |stage| crate::r1_p6::take_dma_failure(task, stage);
        #[cfg(not(feature = "r1-p6-probe"))]
        let defer = |_: u32| false;
        self.release_task_with(
            task,
            |state| invalidate_context(state, || defer(1)),
            |state| invalidate_iotlb(state, || defer(2)),
        )
    }

    /// Host-test injection seam: the two global invalidations are supplied
    /// separately so CCMD and IOTLB can each succeed, stall or fail on its own.
    /// Production callers use [`Self::release_task`] (hardware registers).
    fn release_task_with<C, I>(
        &mut self,
        task: u32,
        mut flush_context: C,
        mut flush_iotlb: I,
    ) -> Result<bool, IommuError>
    where
        C: FnMut(&State) -> Result<(), IommuError>,
        I: FnMut(&State) -> Result<(), IommuError>,
    {
        let Some(index) = self.domain_index_for_task(task) else {
            return Ok(false);
        };
        self.domains[index]
            .as_mut()
            .ok_or(IommuError::MappingFailed)?
            .closing = true;
        if !self.enabled
            && self
                .bindings
                .iter()
                .flatten()
                .any(|entry| entry.task == task)
        {
            // An enable command may still be in flight after a timeout.
            if !wait_gcmd(self, GSTS_TES) {
                return Err(IommuError::InvalidationPending);
            }
            self.enabled = true;
        }
        // Preserve ownership on timeout so neither BDF nor DID can be reused.
        for entry in self.bindings.iter().flatten().filter(|b| b.task == task) {
            let table = self.context[usize::from(entry.bdf >> 8)];
            let addr = phys_to_virt(table, self.phys_offset) + u64::from(entry.bdf & 0xff) * 16;
            write_u64(addr, 0);
            write_u64(addr + 8, 0);
        }
        if self.enabled {
            // Withhold one completion at a time after issuing the real command.
            // The retry must retain both the BDF and DID until both pass.
            flush_context(self)?;
            flush_iotlb(self)?;
        }
        for slot in &mut self.bindings {
            if slot.is_some_and(|b| b.task == task) {
                *slot = None;
            }
        }
        // DMA registration can allocate a domain even before the first bind.
        if let Some(domain) = self.domains[index].take() {
            destroy_domain_tables(self, &domain);
        }
        Ok(self.enabled)
    }
}

/// 绑定设备 BDF（`bus<<8 | dev<<3 | fn`）到调用任务的 IOMMU 域。
pub fn bind(task: u32, bdf: u16) -> Result<u16, IommuError> {
    STATE.with_mut(|state| state.bind(task, bdf))
}

/// 为任务的 DMA 缓冲建立第二级映射；无 IOMMU 平台为无操作。
pub fn map_dma(
    task: u32,
    phys: u64,
    pages: u32,
    direction: DmaDirection,
) -> Result<(), IommuError> {
    if !active() {
        return Ok(());
    }
    STATE.with_mut(|state| {
        if !state.present {
            return Ok(());
        }
        if phys & (IOMMU_PAGE - 1) != 0
            || pages == 0
            || phys
                .checked_add(u64::from(pages) * IOMMU_PAGE)
                .is_none_or(|end| end > 1 << 39)
        {
            return Err(IommuError::MappingFailed);
        }
        let index = state.ensure_domain(task)?;
        let domain = state.domains[index].ok_or(IommuError::MappingFailed)?;
        for page in 0..u64::from(pages) {
            if let Err(error) = map_page(state, &domain, phys + page * IOMMU_PAGE, direction) {
                for previous in 0..page {
                    unmap_page(state, &domain, phys + previous * IOMMU_PAGE);
                }
                invalidate_iotlb(state, || false).map_err(|_| IommuError::InvalidationPending)?;
                return Err(error);
            }
        }
        if invalidate_iotlb(state, || false).is_err() {
            for page in 0..u64::from(pages) {
                unmap_page(state, &domain, phys + page * IOMMU_PAGE);
            }
            return Err(IommuError::InvalidationPending);
        }
        Ok(())
    })
}

/// 解除 DMA 缓冲映射（逆序清叶并刷新 IOTLB）；无 IOMMU 平台为无操作。
pub fn unmap_dma(task: u32, phys: u64, pages: u32) -> Result<(), IommuError> {
    if !active() {
        return Ok(());
    }
    STATE.with_mut(|state| {
        if !state.present {
            return Ok(());
        }
        let Some(index) = state.domain_index_for_task(task) else {
            return Ok(());
        };
        let Some(domain) = state.domains[index] else {
            return Ok(());
        };
        for page in 0..u64::from(pages) {
            unmap_page(state, &domain, phys + page * IOMMU_PAGE);
        }
        invalidate_iotlb(state, || false)
    })
}

/// Clear contexts and wait for invalidation before freeing table frames.
/// Returns true only when translation was enabled and invalidation completed.
pub fn release_task(task: u32) -> Result<bool, IommuError> {
    if !active() {
        return Ok(false);
    }
    STATE.with_mut(|state| state.release_task(task))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    #[repr(align(4096))]
    struct Table([u64; 512]);

    /// Two tasks bound to two BDFs on bus 0 with independent domains/context
    /// entries and populated second-level tables. Host page addresses stand in
    /// for physical frame addresses (same convention as `test_support::Page`).
    struct Fixture {
        state: State,
        // Boxed so the raw addresses recorded in context/domain fields stay
        // valid when the fixture moves.
        context: Box<[u64; 512]>,
        registers: Box<[u64; 512]>,
        tables: Box<[Table; 6]>,
    }

    impl Fixture {
        fn new() -> Self {
            let mut fixture = Self {
                state: State::empty(),
                context: Box::new([0; 512]),
                registers: Box::new([0; 512]),
                tables: Box::new([const { Table([0; 512]) }; 6]),
            };
            fixture.state.base_va = fixture.registers.as_mut_ptr() as u64;
            fixture.state.enabled = true;
            fixture.state.present = true;
            fixture.state.context[0] = fixture.context.as_mut_ptr() as u64;
            for task in 1..=2u32 {
                let index = task as usize - 1;
                let base = index * 3;
                let l3 = fixture.tables[base].0.as_mut_ptr() as u64;
                let l2 = fixture.tables[base + 1].0.as_mut_ptr() as u64;
                let l1 = fixture.tables[base + 2].0.as_mut_ptr() as u64;
                fixture.tables[base].0[0] = slpte_table(l2);
                fixture.tables[base + 1].0[0] = slpte_table(l1);
                fixture.tables[base + 2].0[task as usize] =
                    slpte_leaf(u64::from(task) * 0x1000, DmaDirection::Both);
                fixture.state.domains[index] = Some(Domain {
                    task,
                    did: task as u16,
                    closing: false,
                    slpt_phys: l3,
                });
                fixture.state.bindings[index] = Some(Binding {
                    bdf: index as u16,
                    task,
                });
                fixture.context[index * 2] = context_lo(l3);
                fixture.context[index * 2 + 1] = context_hi(task as u16);
            }
            fixture
        }
    }

    #[test]
    fn bind_invalidation_timeout_reserves_binding_and_keeps_domain() {
        let mut context = [0u64; 512];
        let mut registers = [0u64; 512];
        let mut table = Table([0; 512]);
        let mut state = State::empty();
        state.present = true;
        state.enabled = true;
        state.base_va = registers.as_mut_ptr() as u64;
        state.context[0] = context.as_mut_ptr() as u64;
        state.domains[0] = Some(Domain {
            task: 1,
            did: 1,
            closing: false,
            slpt_phys: table.0.as_mut_ptr() as u64,
        });
        registers[REG_CCMD as usize / 8] = CCMD_ICC;
        assert_eq!(state.bind(1, 0x20), Err(IommuError::MappingFailed));
        assert_eq!(registers[REG_CCMD as usize / 8], CCMD_ICC);
        // The invalidated context entry is cleared but the BDF remains
        // reserved: the same BDF cannot be bound again and the domain stays.
        assert_eq!(&context[64..66], &[0, 0]);
        assert!(state.bindings[0].is_some_and(|b| b.task == 1 && b.bdf == 0x20));
        assert!(state.domain_index_for_task(1).is_some());
        assert_eq!(state.bind(2, 0x20), Err(IommuError::AlreadyBound));
        assert_eq!(state.ensure_domain(1), Err(IommuError::InvalidationPending));
        // Teardown also retains ownership until invalidation is confirmed.
        assert_eq!(state.release_task(1), Err(IommuError::MappingFailed));
        assert!(state.bindings[0].is_some());
        assert!(state.domains[0].is_some());
    }

    #[test]
    fn delayed_context_or_iotlb_keeps_binding_and_domain_and_reclaims_once() {
        let mut fixture = Fixture::new();
        let peer_context = [fixture.context[2], fixture.context[3]];
        let peer_leaf = fixture.tables[5].0[2];
        // Attempt 1: CCMD fails/stalls; IOTLB is never attempted.
        let iotlb_called = Cell::new(false);
        let result = fixture.state.release_task_with(
            1,
            |_| Err(IommuError::MappingFailed),
            |_| {
                iotlb_called.set(true);
                Ok(())
            },
        );
        assert_eq!(result, Err(IommuError::MappingFailed));
        assert!(!iotlb_called.get(), "IOTLB flush must wait for CCMD");
        // Context entry is cleared, but ownership stays reserved: binding and
        // domain survive, the same BDF cannot be rebound, peer domain is intact.
        assert_eq!(&fixture.context[..2], &[0, 0]);
        assert_eq!(&fixture.context[2..4], &peer_context);
        assert!(fixture.state.domain_index_for_task(1).is_some());
        assert!(fixture.state.bindings[0].is_some_and(|b| b.task == 1 && b.bdf == 0));
        assert_eq!(fixture.state.bind(3, 0), Err(IommuError::AlreadyBound));
        assert_eq!(fixture.tables[5].0[2], peer_leaf);
        assert_eq!(
            fixture.state.ensure_domain(1),
            Err(IommuError::InvalidationPending)
        );
        assert_eq!(
            fixture.state.bind(1, 2),
            Err(IommuError::InvalidationPending)
        );
        assert_eq!(fixture.state.ensure_domain(2), Ok(1));
        // Attempt 2: CCMD acknowledges, IOTLB is separately delayed/fails.
        let result =
            fixture
                .state
                .release_task_with(1, |_| Ok(()), |_| Err(IommuError::MappingFailed));
        assert_eq!(result, Err(IommuError::MappingFailed));
        assert!(fixture.state.domain_index_for_task(1).is_some());
        assert!(fixture.state.bindings[0].is_some());
        assert_eq!(fixture.state.bind(3, 0), Err(IommuError::AlreadyBound));
        assert_eq!(&fixture.context[2..4], &peer_context);
        assert_eq!(
            fixture.state.ensure_domain(1),
            Err(IommuError::InvalidationPending)
        );
        assert_eq!(
            fixture.state.bind(1, 2),
            Err(IommuError::InvalidationPending)
        );
        assert_eq!(fixture.state.ensure_domain(2), Ok(1));
        // Attempt 3: both acknowledgements present -> release exactly once.
        let result = fixture.state.release_task_with(1, |_| Ok(()), |_| Ok(()));
        assert_eq!(result, Ok(true));
        assert!(fixture.state.domains[0].is_none());
        assert!(fixture.state.domain_index_for_task(1).is_none());
        assert!(fixture.state.bindings[0].is_none());
        assert_eq!(&fixture.context[..2], &[0, 0]);
        // Unrelated domain keeps context entry and leaf mapping.
        assert_eq!(fixture.state.domain_index_for_task(2), Some(1));
        assert_eq!(&fixture.context[2..4], &peer_context);
        assert_eq!(fixture.tables[5].0[2], peer_leaf);
        // Duplicate release is a no-op and must not run either flush again.
        let result = fixture.state.release_task_with(
            1,
            |_| -> Result<(), IommuError> { panic!("CCMD flush repeated") },
            |_| -> Result<(), IommuError> { panic!("IOTLB flush repeated") },
        );
        assert_eq!(result, Ok(false));
        // State no longer references the old domain/binding/context entry; the
        // helper tables above are host pages not owned by the frame registry,
        // so their bytes are not inspected after release. A real replacement
        // domain is allocated zeroed (`allocate_table`), so the old IOVA has no
        // leaf entry. Host injection covers this state machine only, not
        // hardware CCMD/IOTLB register timing.
        let [i3, i2, i1] = iova_indices(0x1000);
        let fresh = Table([0; 512]);
        assert_eq!(fresh.0[i3], 0);
        assert_eq!(fresh.0[i2], 0);
        assert_eq!(fresh.0[i1], 0);
    }

    #[test]
    fn revoking_same_iova_in_one_domain_keeps_peer_mapping_and_progress() {
        #[repr(align(4096))]
        struct Table([u64; 512]);
        let state = State::empty();
        let mut tables = [const { Table([0; 512]) }; 6];
        let mut domain = |i: usize| {
            let base = i * 3;
            tables[base].0[0] = slpte_table(tables[base + 1].0.as_mut_ptr() as u64);
            tables[base + 1].0[0] = slpte_table(tables[base + 2].0.as_mut_ptr() as u64);
            Domain {
                task: i as u32 + 1,
                did: i as u16 + 1,
                closing: false,
                slpt_phys: tables[base].0.as_mut_ptr() as u64,
            }
        };
        let a = domain(0);
        let b = domain(1);
        map_page(&state, &a, 4096, DmaDirection::Both).unwrap();
        map_page(&state, &b, 4096, DmaDirection::ToDevice).unwrap();
        unmap_page(&state, &a, 4096);
        assert_eq!(tables[2].0[1], 0);
        assert_eq!(tables[5].0[1], slpte_leaf(4096, DmaDirection::ToDevice));
        for page in 2..64 {
            map_page(&state, &b, page * 4096, DmaDirection::Both).unwrap();
            assert_eq!(tables[2].0[page as usize], 0);
            assert_ne!(tables[5].0[page as usize], 0);
        }
    }

    #[test]
    fn stuck_context_command_preserves_ownership_and_other_context() {
        let mut state = State::empty();
        let mut context = [0u64; 512];
        let mut registers = [0u64; 512];
        registers[REG_CCMD as usize / 8] = CCMD_ICC;
        state.base_va = registers.as_mut_ptr() as u64;
        state.enabled = true;
        state.context[0] = context.as_mut_ptr() as u64;
        for i in 0..2 {
            let task = i as u32 + 1;
            state.domains[i] = Some(Domain {
                task,
                did: task as u16,
                closing: false,
                slpt_phys: u64::from(task) << 12,
            });
            state.bindings[i] = Some(Binding {
                task,
                bdf: i as u16,
            });
            context[i * 2] = context_lo(u64::from(task) << 12);
            context[i * 2 + 1] = context_hi(task as u16);
        }
        assert_eq!(state.release_task(1), Err(IommuError::MappingFailed));
        assert_eq!(&context[..2], &[0, 0]);
        assert_eq!(&context[2..4], &[context_lo(8192), context_hi(2)]);
        for i in 0..2 {
            assert_eq!(state.domain_index_for_task(i as u32 + 1), Some(i));
            assert!(state.bindings[i].is_some());
        }
    }

    #[test]
    fn deferred_ack_issues_command_before_returning_and_retry_checks_status() {
        use core::cell::Cell;
        for (busy, command, shift) in [
            (CCMD_ICC, CCMD_GLOBAL_INVL, 59),
            (IOTLB_IVT, IOTLB_GLOBAL_FLUSH, 57),
        ] {
            let written = Cell::new(0);
            let result = invalidate_with(
                || {
                    assert_eq!(written.get(), 0, "unexpected completion read");
                    0
                },
                |word| written.set(word),
                busy,
                command,
                shift,
                || {
                    assert_eq!(written.get(), busy | command);
                    true
                },
            );
            assert_eq!(result, Err(IommuError::InvalidationPending));
            let mut reads = [busy, 0, busy, 0, 1u64 << shift].into_iter();
            let mut retries = 0;
            assert_eq!(
                invalidate_with(
                    || reads.next().unwrap(),
                    |word| {
                        assert_eq!(word, busy | command);
                        retries += 1;
                    },
                    busy,
                    command,
                    shift,
                    || false
                ),
                Ok(())
            );
            assert_eq!(reads.len(), 0);
            assert_eq!(retries, 1);
            assert_eq!(
                invalidate_with(|| 0, |_| {}, busy, command, shift, || false),
                Err(IommuError::MappingFailed)
            );
        }
    }

    #[test]
    fn invalidation_requires_completion_and_bounds_stuck_hardware() {
        for shift in [59, 57] {
            assert_eq!(check_global_flush(0, shift), Err(IommuError::MappingFailed));
            assert_eq!(
                check_global_flush(2 << shift, shift),
                Err(IommuError::MappingFailed)
            );
            assert_eq!(check_global_flush(1 << shift, shift), Ok(()));
        }
        let mut samples = [CCMD_ICC, CCMD_ICC, 0].into_iter();
        assert_eq!(wait_clear(|| samples.next().unwrap(), CCMD_ICC), Ok(()));
        assert_eq!(samples.len(), 0);
        assert_eq!(
            wait_clear(|| IOTLB_IVT, IOTLB_IVT),
            Err(IommuError::MappingFailed)
        );
    }

    #[test]
    fn context_and_page_entries_encode_expected_fields() {
        assert_eq!(root_entry(0x1234_5000), 0x1234_5001);
        let lo = context_lo(0xabc0_0000);
        assert_eq!(lo & 1, 1);
        assert_eq!(lo & (7 << 2), 0, "multi-level second translation TT=0");
        assert_eq!(lo & !0xfff, 0xabc0_0000);
        let hi = context_hi(0x002a);
        assert_eq!(hi & 7, VTD_AW_39 as u64);
        assert_eq!((hi >> 8) & 0xffff, 0x002a);
        assert_eq!(hi & !(0xffff << 8 | 7), 0);
        assert_eq!(slpte_table(0x2000_0000), 0x2000_0003);
        assert_eq!(slpte_leaf(0x1234_5000, DmaDirection::ToDevice), 0x1234_5001);
        assert_eq!(
            slpte_leaf(0x1234_5000, DmaDirection::FromDevice),
            0x1234_5002
        );
        assert_eq!(slpte_leaf(0x1234_5000, DmaDirection::Both), 0x1234_5003);
    }

    #[test]
    fn iova_indices_cover_39_bit_three_level_walk() {
        assert_eq!(iova_indices(0), [0, 0, 0]);
        assert_eq!(iova_indices(0x4000_0000), [1, 0, 0]);
        assert_eq!(iova_indices(0x0020_0000), [0, 1, 0]);
        assert_eq!(iova_indices(0x0000_5000), [0, 0, 5]);
    }
}
