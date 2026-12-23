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
}

#[derive(Clone, Copy)]
struct Domain {
    task: u32,
    did: u16,
    slpt_phys: u64,
}

#[derive(Clone, Copy)]
struct Binding {
    bdf: u16,
    task: u32,
    domain: u8,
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
    next_did: u16,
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
            next_did: 1,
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
            next_did: 1,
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
    write_u32(state.base_va + REG_GCMD, GCMD_TE);
    if !wait_gcmd(state, GSTS_TES) {
        return Err(IommuError::MappingFailed);
    }
    state.enabled = true;
    Ok(())
}

fn invalidate_context(state: &State) {
    write_u64(state.base_va + REG_CCMD, CCMD_ICC | CCMD_GLOBAL_INVL);
}

fn invalidate_iotlb(state: &State) {
    if state.enabled {
        write_u64(state.base_va + REG_IOTLB, IOTLB_IVT | IOTLB_GLOBAL_FLUSH);
    }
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
            return Ok(index);
        }
        let slot = self
            .domains
            .iter()
            .position(|domain| domain.is_none())
            .ok_or(IommuError::CapacityExceeded)?;
        let did = self.next_did;
        if did == 0 {
            return Err(IommuError::CapacityExceeded);
        }
        let slpt = allocate_table(self)?;
        self.next_did = self.next_did.wrapping_add(1).max(1);
        self.domains[slot] = Some(Domain {
            task,
            did,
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
            write_u64(root_va + (bus as u64) * 8, root_entry(table));
            table
        } else {
            self.context[bus]
        };
        let context_va = phys_to_virt(context_phys, self.phys_offset);
        let devfn = u64::from(bdf & 0xff);
        write_u64(context_va + devfn * 16, context_lo(domain.slpt_phys));
        write_u64(context_va + devfn * 16 + 8, context_hi(domain.did));
        self.bindings[slot] = Some(Binding {
            bdf,
            task,
            domain: domain_index as u8,
        });
        if !self.enabled {
            enable_translation(self)?;
        }
        invalidate_context(self);
        invalidate_iotlb(self);
        Ok(domain.did)
    }

    fn release_task(&mut self, task: u32) {
        let mut changed = false;
        let mut domains_to_release = [false; MAX_DOMAINS];
        for binding in &mut self.bindings {
            if let Some(entry) = *binding
                && entry.task == task
            {
                let bus = usize::from(entry.bdf >> 8);
                if bus < MAX_BUSES && self.context[bus] != 0 {
                    let context_va = phys_to_virt(self.context[bus], self.phys_offset);
                    let devfn = u64::from(entry.bdf & 0xff);
                    write_u64(context_va + devfn * 16, 0);
                    write_u64(context_va + devfn * 16 + 8, 0);
                }
                domains_to_release[usize::from(entry.domain)] = true;
                *binding = None;
                changed = true;
            }
        }
        for (index, release) in domains_to_release.iter().enumerate() {
            if *release && let Some(domain) = self.domains[index].take() {
                destroy_domain_tables(self, &domain);
            }
        }
        if changed {
            invalidate_context(self);
            invalidate_iotlb(self);
        }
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
        let index = state.ensure_domain(task)?;
        let domain = state.domains[index].ok_or(IommuError::MappingFailed)?;
        for page in 0..u64::from(pages) {
            map_page(state, &domain, phys + page * IOMMU_PAGE, direction)?;
        }
        invalidate_iotlb(state);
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
        invalidate_iotlb(state);
        Ok(())
    })
}

/// 任务退出：清除其上下文表项、销毁域页表并刷新缓存。
pub fn release_task(task: u32) {
    if !active() {
        return;
    }
    STATE.with_mut(|state| {
        if state.present {
            state.release_task(task);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
