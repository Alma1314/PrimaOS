//! SPEC-081：固定容量、按实例分段的静态 arena。
//!
//! `BootstrapState` 已贴 13 KiB 结构体守卫（见 `bootstrap.rs` 的
//! `bootstrap_state_stays_within_the_stack_budget`），阶段 3 的 Namespace 条目存储**不得内联**。
//! 本模块提供与 [`AUDIT_ARENA`](crate::bootstrap) 同一模式的通用版本：容量与段数都放在静态
//! 存储里，结构体内只留一个 8 字节的 [`ArenaSlice`] 句柄。
//!
//! **段的意义**：内核只构造一个 `BootstrapState`（1 段足矣），而 host 单测**并行**构造多个
//! state——每个实例领一段、段之间不重叠，故单测互不干扰。段由原子游标分配，耗尽即确定性
//! panic（不静默复用他人区段）。
//!
//! **口径**：本模块不引入 `unsafe`（内核 crate 是 `#![deny(unsafe_code)]`）；可变性由
//! [`StaticCell`] 的 IRQ-safe 锁承担；不同 host 实例也经原子互斥，不能仅凭区段不同
//! 就构造对整个二维数组的并发可变引用。

use core::marker::PhantomData;
use core::sync::atomic::{AtomicUsize, Ordering};

use prima_x86_64_ostd::sync::StaticCell;

/// 一次 [`Arena::claim`] 得到的区段句柄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaSlice {
    region: usize,
}

impl ArenaSlice {
    /// 区段序号（供证据/调试；语义上只需原样回传给 [`Arena`] 的读写接口）。
    pub const fn region(self) -> usize {
        self.region
    }
}

/// `REGIONS` 个区段、每段 `SLOTS` 槽的静态 arena。
pub struct Arena<T: Copy, const SLOTS: usize, const REGIONS: usize> {
    cells: StaticCell<[[Option<T>; SLOTS]; REGIONS]>,
    cursor: AtomicUsize,
}

impl<T: Copy, const SLOTS: usize, const REGIONS: usize> Arena<T, SLOTS, REGIONS> {
    /// 构造一个全空的 arena（`const`，可用于 `static`）。
    pub const fn new() -> Self {
        Self {
            cells: StaticCell::new([[None; SLOTS]; REGIONS]),
            cursor: AtomicUsize::new(0),
        }
    }

    /// 每段的槽数。
    pub const fn slot_count(&self) -> usize {
        SLOTS
    }

    /// 领一个区段。区段耗尽即确定性 panic——单测里段数足够，内核只用 1 段。
    pub fn claim(&self) -> ArenaSlice {
        let region = self.cursor.fetch_add(1, Ordering::Relaxed);
        assert!(
            region < REGIONS,
            "arena exhausted: 提高 REGIONS（它不占 BootstrapState 空间）"
        );
        ArenaSlice { region }
    }

    /// 读第 `index` 槽的副本；越界返回 `None`。
    pub fn get(&self, slice: ArenaSlice, index: usize) -> Option<T> {
        if index >= SLOTS {
            return None;
        }
        self.cells.with(|cells| cells[slice.region][index])
    }

    /// Project a small value without copying the whole stored object onto the
    /// kernel stack. The borrowed record cannot escape the locked callback.
    pub fn project<R>(
        &self,
        slice: ArenaSlice,
        index: usize,
        project: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        if index >= SLOTS {
            return None;
        }
        self.cells
            .with(|cells| cells[slice.region][index].as_ref().map(project))
    }

    /// Return the physical slot, including holes in the index space. The
    /// predicate only inspects a record and must not reenter the arena.
    pub(crate) fn position(
        &self,
        slice: ArenaSlice,
        matches: impl Fn(&T) -> bool,
    ) -> Option<usize> {
        self.cells.with(|cells| {
            for (index, entry) in cells[slice.region].iter().enumerate() {
                if let Some(record) = entry
                    && matches(record)
                {
                    return Some(index);
                }
            }
            None
        })
    }

    /// Search the occupied prefix under one guard. The predicate must not reenter the arena.
    pub(crate) fn find_in_prefix(
        &self,
        slice: ArenaSlice,
        count: usize,
        matches: impl Fn(&T) -> bool,
    ) -> Option<T> {
        self.cells.with(|cells| {
            cells[slice.region]
                .get(..count)?
                .iter()
                .flatten()
                .find(|item| matches(item))
                .copied()
        })
    }

    /// Remove the first match without changing the order of the remaining entries.
    /// Keep the guard local to the search and move, never across a TLB shootdown.
    pub(crate) fn remove_in_prefix(
        &self,
        slice: ArenaSlice,
        count: usize,
        matches: impl Fn(&T) -> bool,
    ) -> Option<T> {
        self.cells.with_mut(|cells| {
            let entries = cells[slice.region].get_mut(..count)?;
            let index = entries
                .iter()
                .position(|entry| entry.as_ref().is_some_and(&matches))?;
            let removed = entries[index];
            entries.copy_within(index + 1.., index);
            entries[count - 1] = None;
            removed
        })
    }

    /// 写第 `index` 槽；越界为 no-op（调用方以 `slot_count` 自限）。
    pub fn set(&self, slice: ArenaSlice, index: usize, value: Option<T>) {
        if index >= SLOTS {
            return;
        }
        self.cells
            .with_mut(|cells| cells[slice.region][index] = value);
    }
}

impl<T: Copy, const SLOTS: usize, const REGIONS: usize> Default for Arena<T, SLOTS, REGIONS> {
    fn default() -> Self {
        Self::new()
    }
}

/// 分页类型化对象池的句柄：`index` 是逻辑槽号，`generation` 是槽的复用代次。
///
/// 身份 `(index, generation)` 与存储位置 `(page, offset)` 分离：逻辑槽表与存储页
/// 独立分配；页空时归还页池，槽复用时代次单调递增；代次耗尽则退役该槽而非回绕，
/// 因此旧句柄不会命中新对象。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectHandle {
    index: u32,
    generation: u32,
}

impl ObjectHandle {
    /// 逻辑槽号（不随存储页变化）。
    pub const fn index(self) -> u32 {
        self.index
    }

    /// 该逻辑槽本次分配的代次。
    pub const fn generation(self) -> u32 {
        self.generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotIdentity {
    /// 从未分配过（首次分配使用代次 1）。
    NeverUsed,
    /// 已释放，可按 `generation + 1` 复用；`generation == u32::MAX` 不会留在 Free。
    Free { generation: u32 },
    /// 存活：`location` 是存储格扁平下标（`page * SLOTS + slot`）。
    Live { generation: u32, location: u32 },
    /// 代次耗尽退役，不再复用（避免回绕到与旧句柄相同的代次）。
    Retired { generation: u32 },
}

/// 分页对象池的拒绝原因；区分"元数据槽不足"与"存储页不足"。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolError {
    /// 没有可复用的空槽或未用槽（全部存活/退役）。
    Exhausted,
    /// 没有可启用的空闲存储页（页配额用尽）。
    StorageExhausted,
    /// 句柄不指向存活对象（未知槽、旧代次、已释放或已退役）。
    StaleHandle,
    /// 指定槽号当前已有存活对象，不能再次激活（应先 release）。
    Occupied,
}

/// `allocate_with` 的失败：初始化闭包失败或池容量拒绝。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocError<E> {
    Init(E),
    Pool(PoolError),
}

/// Paged pool slot value: `Copy` plus a const empty placeholder.
///
/// Storing `T` directly (instead of `Option<T>`) lets commits copy from a
/// borrowed value straight into the pool slot without materializing
/// `Some(value)` temporaries on the kernel stack (each `SegmentObject` is
/// about 1.2 KiB).
pub trait PoolValue: Copy {
    /// Placeholder written into unused/freed storage slots.
    const EMPTY: Self;
}

impl PoolValue for u32 {
    const EMPTY: Self = 0;
}

/// 一个池实例的存储与元数据（放在静态区段里，不占用 `BootstrapState`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PoolRegion<T: PoolValue, const SLOTS: usize, const PAGES: usize> {
    pages: [[T; SLOTS]; PAGES],
    page_live: [u16; PAGES],
    page_used: [u64; PAGES],
    used_pages: u64,
    identities: [[SlotIdentity; SLOTS]; PAGES],
    live: usize,
    in_use_pages: usize,
}

impl<T: PoolValue, const SLOTS: usize, const PAGES: usize> PoolRegion<T, SLOTS, PAGES> {
    const EMPTY: Self = Self {
        pages: [[T::EMPTY; SLOTS]; PAGES],
        page_live: [0; PAGES],
        page_used: [0; PAGES],
        used_pages: 0,
        identities: [[SlotIdentity::NeverUsed; SLOTS]; PAGES],
        live: 0,
        in_use_pages: 0,
    };
}

/// 分页对象池的小句柄（`Copy`，可内联进 `BootstrapState`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagedPool<T: PoolValue, const SLOTS: usize, const PAGES: usize> {
    region: u32,
    marker: PhantomData<T>,
}

/// 分页类型化对象池的静态存储（P2 原型 → P3 默认段表接入，7.1-R）。
///
/// 语义：逻辑槽优先复用空槽；存储优先填入已启用页的空格，没有空格才启用一页
/// （至多 `PAGES` 页）。最后一个存活对象释放后该页归还页池，之后可按需再次启用。
/// 任一失败（无槽、无页、初始化失败）不改变逻辑槽代次、页占用计数或页内容。
/// 身份 `(index, generation)` 与存储位置 `(page, offset)` 分离；槽号可通过
/// [`Self::activate_at`]/[`Self::release_index`] 按外部索引激活/释放。
pub struct PagedPoolStore<
    T: PoolValue,
    const SLOTS: usize,
    const PAGES: usize,
    const REGIONS: usize,
> {
    regions: StaticCell<[PoolRegion<T, SLOTS, PAGES>; REGIONS]>,
    cursor: AtomicUsize,
}

impl<T: PoolValue, const SLOTS: usize, const PAGES: usize, const REGIONS: usize>
    PagedPoolStore<T, SLOTS, PAGES, REGIONS>
{
    /// 空存储（`const`，可用于 `static`）。
    pub const fn new() -> Self {
        assert!(PAGES > 0 && SLOTS > 0, "pool needs at least one page slot");
        assert!(PAGES <= 64, "used-page bitmap must fit in u64");
        assert!(SLOTS <= u16::MAX as usize, "page occupancy must fit in u16");
        assert!(SLOTS < 64, "slot occupancy bitmap must fit in u64");
        assert!(
            PAGES * SLOTS <= u32::MAX as usize,
            "logical slot index must fit in u32"
        );
        Self {
            regions: StaticCell::new([PoolRegion::EMPTY; REGIONS]),
            cursor: AtomicUsize::new(0),
        }
    }

    /// 为本实例领一个池区段（段耗尽即确定性 panic；内核只领一次）。
    pub fn claim(&self) -> PagedPool<T, SLOTS, PAGES> {
        let region = self.cursor.fetch_add(1, Ordering::Relaxed);
        assert!(
            region < REGIONS,
            "paged pool exhausted: 提高 REGIONS（它不占 BootstrapState 空间）"
        );
        PagedPool {
            region: region as u32,
            marker: PhantomData,
        }
    }

    /// 逻辑槽总数（跨全部页）。
    pub const fn total_slots(&self) -> usize {
        PAGES * SLOTS
    }

    fn with_region<R>(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        f: impl FnOnce(&PoolRegion<T, SLOTS, PAGES>) -> R,
    ) -> R {
        let region = pool.region as usize;
        assert!(region < REGIONS, "paged pool handle out of range");
        self.regions.with(|regions| f(&regions[region]))
    }

    fn with_region_mut<R>(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        f: impl FnOnce(&mut PoolRegion<T, SLOTS, PAGES>) -> R,
    ) -> R {
        let region = pool.region as usize;
        assert!(region < REGIONS, "paged pool handle out of range");
        self.regions.with_mut(|regions| f(&mut regions[region]))
    }

    /// 当前存活对象数。
    pub fn live_count(&self, pool: &PagedPool<T, SLOTS, PAGES>) -> usize {
        self.with_region(pool, |region| region.live)
    }

    /// 当前启用的存储页数（已归还的空页不计）。
    pub fn pages_in_use(&self, pool: &PagedPool<T, SLOTS, PAGES>) -> usize {
        self.with_region(pool, |region| region.in_use_pages)
    }

    /// 代次耗尽退役的逻辑槽数。
    pub fn retired_slots(&self, pool: &PagedPool<T, SLOTS, PAGES>) -> usize {
        self.with_region(pool, |region| {
            region
                .identities
                .iter()
                .flatten()
                .filter(|identity| matches!(identity, SlotIdentity::Retired { .. }))
                .count()
        })
    }

    /// 指定逻辑槽当前是否可激活（未使用或已释放且非退役），且存储可用。
    pub fn can_activate(&self, pool: &PagedPool<T, SLOTS, PAGES>, index: u32) -> bool {
        self.with_region(pool, |region| {
            Self::preflight_activate(region, index).is_ok()
        })
    }

    /// 指定逻辑槽当前是否有存活对象。
    pub fn slot_live(&self, pool: &PagedPool<T, SLOTS, PAGES>, index: u32) -> bool {
        self.with_region(pool, |region| {
            Self::identity_at(region, index)
                .is_some_and(|identity| matches!(identity, SlotIdentity::Live { .. }))
        })
    }

    /// 指定逻辑槽是否处于已释放可复用状态（`Free`，非 NeverUsed/Retired）。
    pub fn slot_free(&self, pool: &PagedPool<T, SLOTS, PAGES>, index: u32) -> bool {
        self.with_region(pool, |region| {
            Self::identity_at(region, index)
                .is_some_and(|identity| matches!(identity, SlotIdentity::Free { .. }))
        })
    }

    /// 借用投影存活槽中的对象（避免把大对象整体拷贝到内核栈）。
    pub fn project_index<R>(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        index: u32,
        project: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        self.with_region(pool, |region| match Self::identity_at(region, index)? {
            SlotIdentity::Live { location, .. } => Some(project(
                &region.pages[location as usize / SLOTS][location as usize % SLOTS],
            )),
            _ => None,
        })
    }

    /// 指定逻辑槽的存活句柄（若存活）。
    pub fn slot_handle(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        index: u32,
    ) -> Option<ObjectHandle> {
        self.with_region(pool, |region| match Self::identity_at(region, index)? {
            SlotIdentity::Live { generation, .. } => Some(ObjectHandle { index, generation }),
            _ => None,
        })
    }

    /// 指定逻辑槽上次使用/当前代次（未使用返回 `None`）。
    pub fn slot_generation(&self, pool: &PagedPool<T, SLOTS, PAGES>, index: u32) -> Option<u32> {
        self.with_region(pool, |region| match Self::identity_at(region, index)? {
            SlotIdentity::NeverUsed => None,
            SlotIdentity::Free { generation }
            | SlotIdentity::Live { generation, .. }
            | SlotIdentity::Retired { generation } => Some(generation),
        })
    }

    fn identity_at(region: &PoolRegion<T, SLOTS, PAGES>, index: u32) -> Option<SlotIdentity> {
        let flat = index as usize;
        if flat >= PAGES * SLOTS {
            return None;
        }
        Some(region.identities[flat / SLOTS][flat % SLOTS])
    }

    /// 存储侧预检：优先填入已启用页的空格，否则启用一个新页。
    fn preflight_storage(region: &PoolRegion<T, SLOTS, PAGES>) -> Result<(u32, bool), PoolError> {
        for page in 0..PAGES {
            if region.used_pages & (1u64 << page) == 0 || region.page_live[page] as usize >= SLOTS {
                continue;
            }
            let free = !region.page_used[page] & ((1u64 << SLOTS) - 1);
            if free != 0 {
                let slot = free.trailing_zeros() as usize;
                return Ok(((page * SLOTS + slot) as u32, false));
            }
        }
        let page = (0..PAGES)
            .find(|&page| region.used_pages & (1u64 << page) == 0)
            .ok_or(PoolError::StorageExhausted)?;
        Ok(((page * SLOTS) as u32, true))
    }

    /// 通用预检：返回 (逻辑槽号, 新代次, 存储格, 是否需启用新页)。
    /// 先判存储页配额（`StorageExhausted`），再判逻辑槽（`Exhausted`）。
    fn preflight(region: &PoolRegion<T, SLOTS, PAGES>) -> Result<(u32, u32, u32, bool), PoolError> {
        let (location, new_page) = Self::preflight_storage(region)?;
        let mut fresh = None;
        let mut reusable = None;
        'search: for (page, row) in region.identities.iter().enumerate() {
            for (slot, identity) in row.iter().enumerate() {
                let index = (page * SLOTS + slot) as u32;
                match identity {
                    SlotIdentity::Free { .. } => {
                        reusable = Some(index);
                        break 'search;
                    }
                    SlotIdentity::NeverUsed if fresh.is_none() => fresh = Some(index),
                    _ => {}
                }
            }
        }
        let index = reusable.or(fresh).ok_or(PoolError::Exhausted)?;
        let generation = match Self::identity_at(region, index).ok_or(PoolError::Exhausted)? {
            SlotIdentity::Free { generation } => {
                generation.checked_add(1).ok_or(PoolError::Exhausted)?
            }
            SlotIdentity::NeverUsed => 1,
            _ => return Err(PoolError::Exhausted),
        };
        Ok((index, generation, location, new_page))
    }

    /// 按指定逻辑槽号预检：返回 (新代次, 存储格, 是否需启用新页)。
    fn preflight_activate(
        region: &PoolRegion<T, SLOTS, PAGES>,
        index: u32,
    ) -> Result<(u32, u32, bool), PoolError> {
        let identity = Self::identity_at(region, index).ok_or(PoolError::Exhausted)?;
        let generation = match identity {
            SlotIdentity::NeverUsed => 1,
            SlotIdentity::Free { generation } => {
                generation.checked_add(1).ok_or(PoolError::Exhausted)?
            }
            SlotIdentity::Live { .. } => return Err(PoolError::Occupied),
            SlotIdentity::Retired { .. } => return Err(PoolError::Exhausted),
        };
        let (location, new_page) = Self::preflight_storage(region)?;
        Ok((generation, location, new_page))
    }

    fn commit(
        region: &mut PoolRegion<T, SLOTS, PAGES>,
        index: u32,
        generation: u32,
        location: u32,
        new_page: bool,
        value: T,
    ) {
        Self::commit_ref(region, index, generation, location, new_page, &value);
    }

    fn commit_ref(
        region: &mut PoolRegion<T, SLOTS, PAGES>,
        index: u32,
        generation: u32,
        location: u32,
        new_page: bool,
        value: &T,
    ) {
        let page = location as usize / SLOTS;
        let slot = location as usize % SLOTS;
        // 直接写入存储槽：不构造 `Option<T>`/`Some(value)` 临时值。
        region.pages[page][slot] = *value;
        region.page_used[page] |= 1u64 << slot;
        region.page_live[page] += 1;
        if new_page {
            region.used_pages |= 1u64 << page;
            region.in_use_pages += 1;
        }
        let identity_page = index as usize / SLOTS;
        let identity_slot = index as usize % SLOTS;
        region.identities[identity_page][identity_slot] = SlotIdentity::Live {
            generation,
            location,
        };
        region.live += 1;
    }

    /// 分配一个对象并发布；失败不改变任何状态。
    pub fn allocate(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        value: T,
    ) -> Result<ObjectHandle, PoolError> {
        let plan = self.with_region(pool, |region| Self::preflight(region))?;
        let (index, generation, location, new_page) = plan;
        self.with_region_mut(pool, |region| {
            Self::commit(region, index, generation, location, new_page, value);
        });
        Ok(ObjectHandle { index, generation })
    }

    /// 预扣（预检不修改）→ 初始化 → 发布。初始化失败逆序撤销：槽/页占用均不变。
    pub fn allocate_with<E>(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        init: impl FnOnce() -> Result<T, E>,
    ) -> Result<ObjectHandle, AllocError<E>> {
        let plan = self
            .with_region(pool, |region| Self::preflight(region))
            .map_err(AllocError::Pool)?;
        let (index, generation, location, new_page) = plan;
        let value = init().map_err(AllocError::Init)?;
        self.with_region_mut(pool, |region| {
            Self::commit(region, index, generation, location, new_page, value);
        });
        Ok(ObjectHandle { index, generation })
    }

    /// 激活指定的逻辑槽（用于外部按索引维护的表）；代次递增并返回新代次。
    pub fn activate_at(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        index: u32,
        value: T,
    ) -> Result<u32, PoolError> {
        self.activate_at_ref(pool, index, &value)
    }

    /// 同 [`Self::activate_at`]，但按引用写入，避免把大对象复制到内核栈。
    pub fn activate_at_ref(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        index: u32,
        value: &T,
    ) -> Result<u32, PoolError> {
        let plan = self.with_region(pool, |region| Self::preflight_activate(region, index))?;
        let (generation, location, new_page) = plan;
        self.with_region_mut(pool, |region| {
            Self::commit_ref(region, index, generation, location, new_page, value);
        });
        Ok(generation)
    }

    /// 替换存活槽中的值，不改变逻辑槽身份/代次/存储位置。
    pub fn update_index(&self, pool: &PagedPool<T, SLOTS, PAGES>, index: u32, value: T) -> bool {
        self.update_index_ref(pool, index, &value)
    }

    /// 同 [`Self::update_index`]，但按引用写入，避免把大对象复制到内核栈。
    pub fn update_index_ref(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        index: u32,
        value: &T,
    ) -> bool {
        self.with_region_mut(pool, |region| {
            let Some(SlotIdentity::Live { location, .. }) = Self::identity_at(region, index) else {
                return false;
            };
            let page = location as usize / SLOTS;
            let slot = location as usize % SLOTS;
            region.pages[page][slot] = *value;
            true
        })
    }

    /// 原地修改存活槽中的对象（不复制整个对象到内核栈）。
    pub fn with_index_mut<R>(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        index: u32,
        project: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        self.with_region_mut(pool, |region| match Self::identity_at(region, index)? {
            SlotIdentity::Live { location, .. } => Some(project(
                &mut region.pages[location as usize / SLOTS][location as usize % SLOTS],
            )),
            _ => None,
        })
    }

    fn release_slot(
        region: &mut PoolRegion<T, SLOTS, PAGES>,
        index: u32,
        expected_generation: Option<u32>,
    ) -> Result<T, PoolError> {
        let identity = Self::identity_at(region, index).ok_or(PoolError::StaleHandle)?;
        let SlotIdentity::Live {
            generation,
            location,
        } = identity
        else {
            return Err(PoolError::StaleHandle);
        };
        if let Some(expected) = expected_generation
            && expected != generation
        {
            return Err(PoolError::StaleHandle);
        }
        let page = location as usize / SLOTS;
        let slot = location as usize % SLOTS;
        if region.page_used[page] & (1u64 << slot) == 0 {
            return Err(PoolError::StaleHandle);
        }
        let value = region.pages[page][slot];
        region.pages[page][slot] = T::EMPTY;
        region.page_used[page] &= !(1u64 << slot);
        region.page_live[page] -= 1;
        region.live -= 1;
        if region.page_live[page] == 0 {
            region.used_pages &= !(1u64 << page);
            region.in_use_pages -= 1;
        }
        let identity_page = index as usize / SLOTS;
        let identity_slot = index as usize % SLOTS;
        region.identities[identity_page][identity_slot] = if generation == u32::MAX {
            SlotIdentity::Retired { generation }
        } else {
            SlotIdentity::Free { generation }
        };
        Ok(value)
    }

    fn live_location(region: &PoolRegion<T, SLOTS, PAGES>, handle: ObjectHandle) -> Option<u32> {
        match Self::identity_at(region, handle.index)? {
            SlotIdentity::Live {
                generation,
                location,
            } if generation == handle.generation => Some(location),
            _ => None,
        }
    }

    /// 存活对象的副本；旧句柄/已释放/已退役返回 `None`。
    pub fn get(&self, pool: &PagedPool<T, SLOTS, PAGES>, handle: ObjectHandle) -> Option<T> {
        self.with_region(pool, |region| {
            let location = Self::live_location(region, handle)?;
            let page = location as usize / SLOTS;
            let slot = location as usize % SLOTS;
            Some(region.pages[page][slot])
        })
    }

    /// 按逻辑槽号取存活对象的副本（不校验代次，供按索引维护的表使用）。
    pub fn get_index(&self, pool: &PagedPool<T, SLOTS, PAGES>, index: u32) -> Option<T> {
        self.with_region(pool, |region| match Self::identity_at(region, index)? {
            SlotIdentity::Live { location, .. } => {
                Some(region.pages[location as usize / SLOTS][location as usize % SLOTS])
            }
            _ => None,
        })
    }

    /// 存活对象的存储位置 `(page, offset)`（身份/位置分离的诊断与计费观测）。
    pub fn location(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        handle: ObjectHandle,
    ) -> Option<(usize, usize)> {
        self.with_region(pool, |region| {
            let location = Self::live_location(region, handle)?;
            Some((location as usize / SLOTS, location as usize % SLOTS))
        })
    }

    /// 释放对象并返回其值。重复释放/旧代次返回 `StaleHandle` 且不再次扣减。
    /// 页上最后一个对象释放后该页归还页池（`pages_in_use` 减一）。
    pub fn release(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        handle: ObjectHandle,
    ) -> Result<T, PoolError> {
        self.with_region_mut(pool, |region| {
            Self::release_slot(region, handle.index, Some(handle.generation))
        })
    }

    /// 按逻辑槽号释放存活对象（不校验外部索引外的代次；代次由身份表递增）。
    pub fn release_index(
        &self,
        pool: &PagedPool<T, SLOTS, PAGES>,
        index: u32,
    ) -> Result<T, PoolError> {
        self.with_region_mut(pool, |region| Self::release_slot(region, index, None))
    }

    /// 两个池句柄指向的区段内容是否逐字段相同（测试快照比较）。
    pub fn same_state(&self, a: &PagedPool<T, SLOTS, PAGES>, b: &PagedPool<T, SLOTS, PAGES>) -> bool
    where
        T: PartialEq,
    {
        self.regions
            .with(|regions| regions[a.region as usize] == regions[b.region as usize])
    }

    /// P6（7.1-R，仅 `r1-p6-probe` 专用镜像编译）：`(live, pages_in_use, retired_slots)`。
    #[cfg(feature = "r1-p6-probe")]
    pub fn test_snapshot(&self, pool: &PagedPool<T, SLOTS, PAGES>) -> (usize, usize, usize) {
        (
            self.live_count(pool),
            self.pages_in_use(pool),
            self.retired_slots(pool),
        )
    }
}

impl<T: PoolValue, const SLOTS: usize, const PAGES: usize, const REGIONS: usize> Default
    for PagedPoolStore<T, SLOTS, PAGES, REGIONS>
{
    fn default() -> Self {
        Self::new()
    }
}

/// 无符号位图数组（P3 / 7.1-R）：替代固定 u64 exec 掩码，支持跨字更新与包含关系断言。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotMask<const WORDS: usize>([u64; WORDS]);

impl<const WORDS: usize> SlotMask<WORDS> {
    /// 全零位图。
    pub const fn new() -> Self {
        Self([0; WORDS])
    }

    /// 位宽（`WORDS * 64`）。
    pub const fn bits(&self) -> usize {
        WORDS * 64
    }

    /// 底层字（供调试/包含断言）。
    pub const fn words(&self) -> &[u64; WORDS] {
        &self.0
    }

    /// 置位；越界位为 no-op。
    pub fn set(&mut self, bit: usize) {
        if bit < WORDS * 64 {
            self.0[bit / 64] |= 1u64 << (bit % 64);
        }
    }

    /// 清位；越界位为 no-op。
    pub fn clear(&mut self, bit: usize) {
        if bit < WORDS * 64 {
            self.0[bit / 64] &= !(1u64 << (bit % 64));
        }
    }

    /// 测试位；越界返回 `false`。
    pub fn contains(&self, bit: usize) -> bool {
        bit < WORDS * 64 && self.0[bit / 64] & (1u64 << (bit % 64)) != 0
    }

    /// 置位数。
    pub fn count(&self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    /// `self ⊆ other`（逐字包含关系）。
    pub fn is_subset_of(&self, other: &Self) -> bool {
        self.0
            .iter()
            .zip(other.0.iter())
            .all(|(left, right)| left & !right == 0)
    }

    /// 清空全部位。
    pub fn clear_all(&mut self) {
        self.0 = [0; WORDS];
    }
}

impl<const WORDS: usize> Default for SlotMask<WORDS> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_removal_preserves_order_and_leaves_other_slots_untouched() {
        let arena: Arena<u32, 5, 1> = Arena::new();
        let region = arena.claim();
        for (index, value) in [1, 2, 3, 2, 5].into_iter().enumerate() {
            arena.set(region, index, Some(value));
        }
        assert_eq!(arena.remove_in_prefix(region, 0, |_| true), None);
        assert_eq!(arena.remove_in_prefix(region, 4, |v| *v == 5), None);
        assert_eq!(arena.remove_in_prefix(region, 4, |v| *v == 2), Some(2));
        assert_eq!(arena.find_in_prefix(region, 3, |v| *v > 1), Some(3));
        assert_eq!(
            [0, 1, 2, 3, 4].map(|i| arena.get(region, i)),
            [Some(1), Some(3), Some(2), None, Some(5)]
        );
        assert_eq!(arena.remove_in_prefix(region, 3, |v| *v == 2), Some(2));
        assert_eq!(arena.get(region, 2), None);
    }

    #[test]
    fn claim_returns_distinct_regions() {
        let arena: Arena<u32, 4, 2> = Arena::new();
        let first = arena.claim();
        let second = arena.claim();
        assert_ne!(first, second);
        assert_eq!(first.region(), 0);
        assert_eq!(second.region(), 1);
    }

    #[test]
    fn regions_do_not_share_slots() {
        let arena: Arena<u32, 4, 2> = Arena::new();
        let a = arena.claim();
        let b = arena.claim();
        arena.set(a, 0, Some(11));
        arena.set(b, 0, Some(22));
        assert_eq!(arena.get(a, 0), Some(11));
        assert_eq!(arena.get(b, 0), Some(22));
    }

    #[test]
    fn out_of_range_slot_is_none_and_write_is_ignored() {
        let arena: Arena<u32, 2, 1> = Arena::new();
        let slice = arena.claim();
        assert_eq!(arena.slot_count(), 2);
        assert_eq!(arena.get(slice, 2), None);
        arena.set(slice, 5, Some(1));
        assert_eq!(arena.get(slice, 5), None);
        assert_eq!(arena.get(slice, 1), None);
    }

    #[test]
    fn position_preserves_holes_first_match_and_region() {
        let arena: Arena<u32, 64, 2> = Arena::new();
        let a = arena.claim();
        let b = arena.claim();
        arena.set(b, 0, Some(7));
        arena.set(a, 63, Some(7));
        arena.set(a, 3, Some(7));
        assert_eq!(arena.position(a, |v| *v == 7), Some(3));
        arena.set(a, 3, None);
        assert_eq!(arena.position(a, |v| *v == 7), Some(63));
        assert_eq!(arena.position(a, |v| *v == 8), None);
        assert_eq!(arena.position(b, |v| *v == 7), Some(0));
    }

    #[test]
    fn clearing_a_slot_is_observable() {
        let arena: Arena<u32, 2, 1> = Arena::new();
        let slice = arena.claim();
        arena.set(slice, 0, Some(7));
        arena.set(slice, 0, None);
        assert_eq!(arena.get(slice, 0), None);
    }

    #[test]
    #[should_panic(expected = "arena exhausted")]
    fn claiming_past_the_last_region_panics() {
        let arena: Arena<u32, 1, 1> = Arena::new();
        let _ = arena.claim();
        let _ = arena.claim();
    }

    // ---- PagedPoolStore（7.1-R P2/P3）host 反例 ----

    #[test]
    fn grows_page_by_page_and_rejects_when_storage_pages_are_exhausted() {
        static STORE: PagedPoolStore<u32, 2, 2, 8> = PagedPoolStore::new();
        let pool = STORE.claim();
        assert_eq!(STORE.pages_in_use(&pool), 0);
        assert_eq!(STORE.live_count(&pool), 0);
        let a = STORE.allocate(&pool, 10).unwrap();
        assert_eq!(STORE.pages_in_use(&pool), 1);
        let b = STORE.allocate(&pool, 11).unwrap();
        assert_eq!(
            STORE.pages_in_use(&pool),
            1,
            "second slot fits on first page"
        );
        let c = STORE.allocate(&pool, 12).unwrap();
        assert_eq!(STORE.pages_in_use(&pool), 2, "crosses to the second page");
        let d = STORE.allocate(&pool, 13).unwrap();
        assert_eq!(STORE.pages_in_use(&pool), 2);
        // 满池拒绝且不改变状态。
        assert_eq!(STORE.allocate(&pool, 14), Err(PoolError::StorageExhausted));
        assert_eq!(STORE.live_count(&pool), 4);
        assert_eq!(STORE.pages_in_use(&pool), 2);
        for (handle, value) in [(a, 10), (b, 11), (c, 12), (d, 13)] {
            assert_eq!(STORE.get(&pool, handle), Some(value));
        }
        // 释放第一页全部对象：该页归还页池；第二页仍占用。
        assert_eq!(STORE.release(&pool, a), Ok(10));
        assert_eq!(STORE.pages_in_use(&pool), 2);
        assert_eq!(STORE.release(&pool, b), Ok(11));
        assert_eq!(STORE.pages_in_use(&pool), 1);
        // 回收后再增长：新对象重新启用归还的页。
        let e = STORE.allocate(&pool, 20).unwrap();
        assert_eq!(STORE.pages_in_use(&pool), 2);
        assert_eq!(STORE.location(&pool, e), Some((0, 0)));
        assert_eq!(STORE.get(&pool, c), Some(12));
        assert_eq!(STORE.get(&pool, d), Some(13));
        // 旧句柄重放被拒：释放过的槽即使被复用也不会命中新对象。
        assert_eq!(STORE.get(&pool, a), None);
        assert_eq!(STORE.get(&pool, b), None);
        assert_eq!(STORE.release(&pool, a), Err(PoolError::StaleHandle));
        assert_eq!(STORE.release(&pool, b), Err(PoolError::StaleHandle));
        assert_eq!(
            STORE.pages_in_use(&pool),
            2,
            "stale replay must not free a page"
        );
    }

    #[test]
    fn reuses_free_slot_before_fresh_identity_and_keeps_live_handles_stable() {
        static STORE: PagedPoolStore<u32, 4, 2, 8> = PagedPoolStore::new();
        let pool = STORE.claim();
        let a = STORE.allocate(&pool, 1).unwrap();
        let b = STORE.allocate(&pool, 2).unwrap();
        assert!(a.index() < b.index());
        assert_eq!(STORE.release(&pool, a), Ok(1));
        let c = STORE.allocate(&pool, 3).unwrap();
        assert_eq!(c.index(), a.index());
        assert_eq!(c.generation(), a.generation() + 1);
        assert_eq!(STORE.get(&pool, b), Some(2));
        assert_eq!(STORE.get(&pool, a), None);
        assert_eq!(STORE.get(&pool, c), Some(3));
        assert_eq!(STORE.pages_in_use(&pool), 1);
    }

    #[test]
    fn identity_is_separate_from_storage_across_page_recycle() {
        static STORE: PagedPoolStore<u32, 2, 2, 8> = PagedPoolStore::new();
        let pool = STORE.claim();
        let a = STORE.allocate(&pool, 1).unwrap();
        let b = STORE.allocate(&pool, 2).unwrap();
        let c = STORE.allocate(&pool, 3).unwrap();
        let d = STORE.allocate(&pool, 4).unwrap();
        assert_eq!(STORE.location(&pool, a), Some((0, 0)));
        assert_eq!(STORE.location(&pool, c), Some((1, 0)));
        STORE.release(&pool, a).unwrap();
        STORE.release(&pool, b).unwrap();
        assert_eq!(STORE.pages_in_use(&pool), 1);
        STORE.release(&pool, c).unwrap();
        assert_eq!(STORE.pages_in_use(&pool), 1);
        let e = STORE.allocate(&pool, 5).unwrap();
        assert_eq!(e.index(), a.index());
        assert_eq!(e.generation(), a.generation() + 1);
        assert_eq!(STORE.location(&pool, e), Some((1, 0)));
        assert_eq!(STORE.get(&pool, d), Some(4));
        assert_eq!(STORE.get(&pool, e), Some(5));
        assert_eq!(STORE.get(&pool, a), None);
    }

    #[test]
    fn generation_exhaustion_retires_the_slot_instead_of_wrapping() {
        static SINGLE: PagedPoolStore<u32, 1, 1, 8> = PagedPoolStore::new();
        let pool = SINGLE.claim();
        let first = SINGLE.allocate(&pool, 7).unwrap();
        assert_eq!(first.generation(), 1);
        // 模拟该槽已用到最大代次（等价于 2^32-1 次复用）。
        SINGLE.with_region_mut(&pool, |region| {
            region.identities[0][0] = SlotIdentity::Live {
                generation: u32::MAX,
                location: 0,
            };
        });
        let max_handle = ObjectHandle {
            index: 0,
            generation: u32::MAX,
        };
        assert_eq!(SINGLE.get(&pool, max_handle), Some(7));
        assert_eq!(SINGLE.release(&pool, max_handle), Ok(7));
        assert_eq!(SINGLE.pages_in_use(&pool), 0);
        assert_eq!(SINGLE.retired_slots(&pool), 1);
        // 槽已退役：既不复用也不分配新槽 → Exhausted；旧句柄与回绕句柄都不命中。
        assert_eq!(SINGLE.allocate(&pool, 8), Err(PoolError::Exhausted));
        assert_eq!(SINGLE.retired_slots(&pool), 1);
        assert_eq!(SINGLE.live_count(&pool), 0);
        assert_eq!(SINGLE.get(&pool, max_handle), None);
        assert_eq!(SINGLE.get(&pool, first), None);
        // 另一页的空槽仍可分配（退役只影响该槽）。
        static TWO: PagedPoolStore<u32, 1, 2, 8> = PagedPoolStore::new();
        let two = TWO.claim();
        let old = TWO.allocate(&two, 1).unwrap();
        TWO.with_region_mut(&two, |region| {
            region.identities[0][0] = SlotIdentity::Live {
                generation: u32::MAX,
                location: 0,
            };
        });
        let old_max = ObjectHandle {
            index: 0,
            generation: u32::MAX,
        };
        assert_eq!(TWO.release(&two, old_max), Ok(1));
        let next = TWO.allocate(&two, 2).unwrap();
        assert_ne!(next.index(), old.index());
        assert_eq!(next.generation(), 1);
        assert_eq!(TWO.get(&two, old), None);
        assert_eq!(TWO.get(&two, next), Some(2));
    }

    #[test]
    fn failed_initialization_leaves_no_partial_object_or_reservation() {
        static STORE: PagedPoolStore<u32, 2, 2, 8> = PagedPoolStore::new();
        let pool = STORE.claim();
        let _a = STORE.allocate(&pool, 7).unwrap();
        let result: Result<ObjectHandle, AllocError<&'static str>> =
            STORE.allocate_with(&pool, || Err("init failed"));
        assert_eq!(result, Err(AllocError::Init("init failed")));
        assert_eq!(STORE.live_count(&pool), 1);
        assert_eq!(STORE.pages_in_use(&pool), 1);
        static FULL: PagedPoolStore<u32, 1, 1, 8> = PagedPoolStore::new();
        let full = FULL.claim();
        let _x = FULL.allocate(&full, 1).unwrap();
        let mut called = false;
        let result: Result<ObjectHandle, AllocError<&'static str>> =
            FULL.allocate_with(&full, || {
                called = true;
                Ok(2)
            });
        assert_eq!(result, Err(AllocError::Pool(PoolError::StorageExhausted)));
        assert!(!called);
        assert_eq!(FULL.live_count(&full), 1);
        let ok = STORE.claim();
        let handle = STORE
            .allocate_with(&ok, || Ok::<_, &'static str>(9))
            .unwrap();
        assert_eq!(STORE.get(&ok, handle), Some(9));
        assert_eq!(STORE.live_count(&ok), 1);
        assert_eq!(STORE.pages_in_use(&ok), 1);
    }

    #[test]
    fn last_object_release_frees_the_page_exactly_once_in_either_order() {
        static STORE: PagedPoolStore<u32, 2, 2, 8> = PagedPoolStore::new();
        let forward = STORE.claim();
        let a = STORE.allocate(&forward, 1).unwrap();
        let b = STORE.allocate(&forward, 2).unwrap();
        let c = STORE.allocate(&forward, 3).unwrap();
        assert_eq!(STORE.release(&forward, a), Ok(1));
        assert_eq!(STORE.pages_in_use(&forward), 2);
        STORE.release(&forward, b).unwrap();
        assert_eq!(STORE.pages_in_use(&forward), 1);
        assert_eq!(STORE.release(&forward, a), Err(PoolError::StaleHandle));
        assert_eq!(STORE.release(&forward, b), Err(PoolError::StaleHandle));
        assert_eq!(STORE.pages_in_use(&forward), 1);
        STORE.release(&forward, c).unwrap();
        assert_eq!(STORE.pages_in_use(&forward), 0);
        assert_eq!(STORE.live_count(&forward), 0);
        let reverse = STORE.claim();
        let x = STORE.allocate(&reverse, 1).unwrap();
        let y = STORE.allocate(&reverse, 2).unwrap();
        let _z = STORE.allocate(&reverse, 3).unwrap();
        STORE.release(&reverse, y).unwrap();
        STORE.release(&reverse, x).unwrap();
        assert_eq!(STORE.pages_in_use(&reverse), 1);
        assert_eq!(STORE.release(&reverse, x), Err(PoolError::StaleHandle));
        assert_eq!(STORE.live_count(&reverse), 1);
        for _ in 0..4 {
            let _ = STORE.release(&reverse, y);
            let _ = STORE.release(&reverse, x);
        }
        assert_eq!(STORE.pages_in_use(&reverse), 1);
        assert_eq!(STORE.live_count(&reverse), 1);
    }

    #[test]
    fn activate_at_update_and_release_index_keep_identity_generation_monotonic() {
        static STORE: PagedPoolStore<u32, 2, 3, 8> = PagedPoolStore::new();
        let pool = STORE.claim();
        assert!(STORE.can_activate(&pool, 4));
        assert_eq!(STORE.activate_at(&pool, 4, 100), Ok(1));
        assert_eq!(STORE.get_index(&pool, 4), Some(100));
        assert_eq!(STORE.activate_at(&pool, 4, 101), Err(PoolError::Occupied));
        assert!(STORE.update_index(&pool, 4, 102));
        assert_eq!(STORE.get_index(&pool, 4), Some(102));
        assert_eq!(STORE.slot_handle(&pool, 4).unwrap().generation(), 1);
        assert_eq!(STORE.release_index(&pool, 4), Ok(102));
        assert_eq!(STORE.get_index(&pool, 4), None);
        assert_eq!(STORE.slot_generation(&pool, 4), Some(1));
        assert_eq!(STORE.release_index(&pool, 4), Err(PoolError::StaleHandle));
        // 同一逻辑槽复用：代次递增，旧句柄不命中。
        let old = STORE.slot_handle(&pool, 4);
        assert!(old.is_none());
        assert_eq!(STORE.activate_at(&pool, 4, 103), Ok(2));
        assert_eq!(STORE.slot_generation(&pool, 4), Some(2));
        let handle = STORE.slot_handle(&pool, 4).unwrap();
        assert_eq!(STORE.get(&pool, handle), Some(103));
        // 跨页扩展：槽 4(页2) 之后激活槽 0/2 落在页 0；空页在最后对象释放后归还。
        assert_eq!(STORE.activate_at(&pool, 0, 1), Ok(1));
        assert_eq!(STORE.activate_at(&pool, 2, 2), Ok(1));
        assert_eq!(STORE.pages_in_use(&pool), 2);
        STORE.release_index(&pool, 0).unwrap();
        STORE.release_index(&pool, 2).unwrap();
        assert_eq!(STORE.pages_in_use(&pool), 1, "only page 2 remains");
        assert_eq!(STORE.release_index(&pool, 4), Ok(103));
        assert_eq!(STORE.pages_in_use(&pool), 0);
        // 回收再增长：再次激活走最低空闲页。
        assert_eq!(STORE.activate_at(&pool, 0, 9), Ok(2));
        assert_eq!(
            STORE.location(&pool, STORE.slot_handle(&pool, 0).unwrap()),
            Some((0, 0))
        );
    }

    #[test]
    fn slot_mask_updates_across_word_boundaries_and_checks_subset() {
        let mut mask: SlotMask<2> = SlotMask::new();
        assert_eq!(mask.bits(), 128);
        mask.set(0);
        mask.set(63);
        mask.set(64);
        mask.set(65);
        mask.set(127);
        mask.set(128); // 越界 no-op
        assert!(mask.contains(0) && mask.contains(63) && mask.contains(64));
        assert!(mask.contains(65) && mask.contains(127));
        assert!(!mask.contains(128));
        assert_eq!(mask.count(), 5);
        assert_eq!(
            mask.words(),
            &[0x8000_0000_0000_0001, 0x8000_0000_0000_0003]
        );
        let mut small: SlotMask<2> = SlotMask::new();
        small.set(64);
        small.set(127);
        assert!(small.is_subset_of(&mask));
        assert!(!mask.is_subset_of(&small));
        mask.clear(64);
        assert!(!mask.contains(64));
        assert!(!small.is_subset_of(&mask));
        small.clear(64);
        assert!(small.is_subset_of(&mask));
        mask.clear_all();
        assert_eq!(mask.count(), 0);
        assert!(!small.is_subset_of(&mask));
    }
}
