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
}

/// `allocate_with` 的失败：初始化闭包失败或池容量拒绝。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocError<E> {
    Init(E),
    Pool(PoolError),
}

/// 分页类型化对象池（P2 隔离原型，7.1-R）。
///
/// 语义：分配时优先复用已有空闲逻辑槽；存储优先填入已启用页的空格，没有空格才启用
/// 一页（至多 `PAGES` 页）。最后一个存活对象释放后该页归还页池，之后可按需再次启用。
/// 任一失败（无槽、无页、初始化失败）不改变逻辑槽代次、页占用计数或页内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagedPool<T: Copy, const SLOTS: usize, const PAGES: usize> {
    pages: [[Option<T>; SLOTS]; PAGES],
    page_live: [u16; PAGES],
    used_pages: u64,
    identities: [[SlotIdentity; SLOTS]; PAGES],
    live: usize,
    in_use_pages: usize,
}

impl<T: Copy, const SLOTS: usize, const PAGES: usize> PagedPool<T, SLOTS, PAGES> {
    /// 空池（不产生分配；页在首次需要时才启用）。
    pub const fn new() -> Self {
        assert!(PAGES > 0 && SLOTS > 0, "pool needs at least one page slot");
        assert!(PAGES <= 64, "used-page bitmap must fit in u64");
        assert!(SLOTS <= u16::MAX as usize, "page occupancy must fit in u16");
        assert!(
            PAGES * SLOTS <= u32::MAX as usize,
            "logical slot index must fit in u32"
        );
        Self {
            pages: [[None; SLOTS]; PAGES],
            page_live: [0; PAGES],
            used_pages: 0,
            identities: [[SlotIdentity::NeverUsed; SLOTS]; PAGES],
            live: 0,
            in_use_pages: 0,
        }
    }

    /// 当前存活对象数。
    pub fn live_count(&self) -> usize {
        self.live
    }

    /// 当前启用的存储页数（已归还的空页不计）。
    pub fn pages_in_use(&self) -> usize {
        self.in_use_pages
    }

    /// 逻辑槽总数（跨全部页）。
    pub fn total_slots(&self) -> usize {
        PAGES * SLOTS
    }

    fn identity_index(index: u32) -> Option<(usize, usize)> {
        let flat = index as usize;
        if flat >= PAGES * SLOTS {
            return None;
        }
        Some((flat / SLOTS, flat % SLOTS))
    }

    /// 预检（只读）：返回 (逻辑槽号, 新代次, 存储格, 是否需启用新页)。
    ///
    /// 先判存储页配额（`StorageExhausted`），再判逻辑槽（`Exhausted`）；两者都只读。
    fn preflight(&self) -> Result<(u32, u32, u32, bool), PoolError> {
        let storage = self.preflight_storage()?;
        let mut fresh = None;
        let mut reusable = None;
        'search: for (page, row) in self.identities.iter().enumerate() {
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
        let generation = match self.identity_at(index).ok_or(PoolError::Exhausted)? {
            SlotIdentity::Free { generation } => {
                generation.checked_add(1).ok_or(PoolError::Exhausted)?
            }
            SlotIdentity::NeverUsed => 1,
            _ => return Err(PoolError::Exhausted),
        };
        Ok((index, generation, storage.0, storage.1))
    }

    /// 存储侧预检：优先填入已启用页的空格，否则启用一个新页。
    fn preflight_storage(&self) -> Result<(u32, bool), PoolError> {
        for (page, row) in self.pages.iter().enumerate() {
            if self.used_pages & (1u64 << page) == 0 || self.page_live[page] as usize >= SLOTS {
                continue;
            }
            if let Some(slot) = row.iter().position(Option::is_none) {
                return Ok(((page * SLOTS + slot) as u32, false));
            }
        }
        let page = (0..PAGES)
            .find(|&page| self.used_pages & (1u64 << page) == 0)
            .ok_or(PoolError::StorageExhausted)?;
        Ok(((page * SLOTS) as u32, true))
    }

    fn identity_at(&self, index: u32) -> Option<SlotIdentity> {
        let (page, slot) = Self::identity_index(index)?;
        Some(self.identities[page][slot])
    }

    fn commit(
        &mut self,
        index: u32,
        generation: u32,
        location: u32,
        new_page: bool,
        value: T,
    ) -> ObjectHandle {
        let page = location as usize / SLOTS;
        let slot = location as usize % SLOTS;
        self.pages[page][slot] = Some(value);
        self.page_live[page] += 1;
        if new_page {
            self.used_pages |= 1u64 << page;
            self.in_use_pages += 1;
        }
        let (identity_page, identity_slot) =
            Self::identity_index(index).expect("preflight checked logical slot");
        self.identities[identity_page][identity_slot] = SlotIdentity::Live {
            generation,
            location,
        };
        self.live += 1;
        ObjectHandle { index, generation }
    }

    /// 分配一个对象并发布；失败不改变任何状态。
    pub fn allocate(&mut self, value: T) -> Result<ObjectHandle, PoolError> {
        let (index, generation, location, new_page) = self.preflight()?;
        Ok(self.commit(index, generation, location, new_page, value))
    }

    /// 预扣（预检不修改）→ 初始化 → 发布。初始化失败逆序撤销：槽/页占用均不变。
    pub fn allocate_with<E>(
        &mut self,
        init: impl FnOnce() -> Result<T, E>,
    ) -> Result<ObjectHandle, AllocError<E>> {
        let (index, generation, location, new_page) = self.preflight().map_err(AllocError::Pool)?;
        let value = init().map_err(AllocError::Init)?;
        Ok(self.commit(index, generation, location, new_page, value))
    }

    fn live_location(&self, handle: ObjectHandle) -> Option<u32> {
        match self.identity_at(handle.index)? {
            SlotIdentity::Live {
                generation,
                location,
            } if generation == handle.generation => Some(location),
            _ => None,
        }
    }

    /// 存活对象的副本；旧句柄/已释放/已退役返回 `None`。
    pub fn get(&self, handle: ObjectHandle) -> Option<T> {
        let location = self.live_location(handle)?;
        let page = location as usize / SLOTS;
        let slot = location as usize % SLOTS;
        self.pages[page][slot]
    }

    /// 存活对象的存储位置 `(page, offset)`（身份/位置分离的诊断与计费观测）。
    pub fn location(&self, handle: ObjectHandle) -> Option<(usize, usize)> {
        let location = self.live_location(handle)?;
        Some((location as usize / SLOTS, location as usize % SLOTS))
    }

    /// 释放对象并返回其值。重复释放/旧代次返回 `StaleHandle` 且不再次扣减。
    /// 页上最后一个对象释放后该页归还页池（`pages_in_use` 减一）。
    pub fn release(&mut self, handle: ObjectHandle) -> Result<T, PoolError> {
        let location = self.live_location(handle).ok_or(PoolError::StaleHandle)?;
        let page = location as usize / SLOTS;
        let slot = location as usize % SLOTS;
        let value = self.pages[page][slot]
            .take()
            .ok_or(PoolError::StaleHandle)?;
        self.page_live[page] -= 1;
        self.live -= 1;
        if self.page_live[page] == 0 {
            self.used_pages &= !(1u64 << page);
            self.in_use_pages -= 1;
        }
        let (identity_page, identity_slot) =
            Self::identity_index(handle.index).expect("live handle has valid slot");
        self.identities[identity_page][identity_slot] = if handle.generation == u32::MAX {
            SlotIdentity::Retired {
                generation: handle.generation,
            }
        } else {
            SlotIdentity::Free {
                generation: handle.generation,
            }
        };
        Ok(value)
    }
}

impl<T: Copy, const SLOTS: usize, const PAGES: usize> Default for PagedPool<T, SLOTS, PAGES> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    // ---- PagedPool（7.1-R P2）host 反例 ----

    #[test]
    fn grows_page_by_page_and_rejects_when_storage_pages_are_exhausted() {
        let mut pool: PagedPool<u32, 2, 2> = PagedPool::new();
        assert_eq!(pool.pages_in_use(), 0);
        assert_eq!(pool.live_count(), 0);
        let a = pool.allocate(10).unwrap();
        assert_eq!(pool.pages_in_use(), 1);
        let b = pool.allocate(11).unwrap();
        assert_eq!(pool.pages_in_use(), 1, "second slot fits on the first page");
        let c = pool.allocate(12).unwrap();
        assert_eq!(pool.pages_in_use(), 2, "crosses to the second page");
        let d = pool.allocate(13).unwrap();
        assert_eq!(pool.pages_in_use(), 2);
        let before = pool.clone();
        assert_eq!(pool.allocate(14), Err(PoolError::StorageExhausted));
        assert_eq!(pool, before, "rejected allocation leaves no residue");
        for (handle, value) in [(a, 10), (b, 11), (c, 12), (d, 13)] {
            assert_eq!(pool.get(handle), Some(value));
        }
        assert_eq!(pool.live_count(), 4);
        // 释放第一页全部对象：该页归还页池；第二页仍占用。
        assert_eq!(pool.release(a), Ok(10));
        assert_eq!(pool.pages_in_use(), 2);
        assert_eq!(pool.release(b), Ok(11));
        assert_eq!(pool.pages_in_use(), 1);
        // 回收后再增长：新对象重新启用归还的页。
        let e = pool.allocate(20).unwrap();
        assert_eq!(pool.pages_in_use(), 2);
        assert_eq!(pool.location(e), Some((0, 0)));
        assert_eq!(pool.get(c), Some(12));
        assert_eq!(pool.get(d), Some(13));
        // 旧句柄重放被拒：释放过的槽即使被复用也不会命中新对象。
        assert_eq!(pool.get(a), None);
        assert_eq!(pool.get(b), None);
        assert_eq!(pool.release(a), Err(PoolError::StaleHandle));
        assert_eq!(pool.release(b), Err(PoolError::StaleHandle));
        assert_eq!(pool.pages_in_use(), 2, "stale replay must not free a page");
    }

    #[test]
    fn reuses_free_slot_before_fresh_identity_and_keeps_live_handles_stable() {
        let mut pool: PagedPool<u32, 4, 2> = PagedPool::new();
        let a = pool.allocate(1).unwrap();
        let b = pool.allocate(2).unwrap();
        assert!(a.index() < b.index());
        assert_eq!(pool.release(a), Ok(1));
        // 复用最低空闲逻辑槽 a.index，代次递增；存活对象 b 身份不变。
        let c = pool.allocate(3).unwrap();
        assert_eq!(c.index(), a.index());
        assert_eq!(c.generation(), a.generation() + 1);
        assert_eq!(pool.get(b), Some(2));
        assert_eq!(pool.get(a), None);
        assert_eq!(pool.get(c), Some(3));
        // 同页仍有 b：页数不增。
        assert_eq!(pool.pages_in_use(), 1);
    }

    #[test]
    fn identity_is_separate_from_storage_across_page_recycle() {
        let mut pool: PagedPool<u32, 2, 2> = PagedPool::new();
        let a = pool.allocate(1).unwrap(); // page 0, offset 0
        let b = pool.allocate(2).unwrap(); // page 0, offset 1
        let c = pool.allocate(3).unwrap(); // page 1, offset 0
        let d = pool.allocate(4).unwrap(); // page 1, offset 1
        assert_eq!(pool.location(a), Some((0, 0)));
        assert_eq!(pool.location(c), Some((1, 0)));
        pool.release(a).unwrap();
        pool.release(b).unwrap();
        assert_eq!(pool.pages_in_use(), 1, "page 0 returned after last release");
        pool.release(c).unwrap();
        assert_eq!(pool.pages_in_use(), 1, "page 1 still hosts d");
        // 新对象复用 a 的逻辑槽（身份），但存储优先填入仍启用的 page 1 空槽。
        let e = pool.allocate(5).unwrap();
        assert_eq!(e.index(), a.index());
        assert_eq!(e.generation(), a.generation() + 1);
        assert_eq!(pool.location(e), Some((1, 0)));
        assert_eq!(pool.get(d), Some(4));
        assert_eq!(pool.get(e), Some(5));
        assert_eq!(pool.get(a), None);
    }

    #[test]
    fn generation_exhaustion_retires_the_slot_instead_of_wrapping() {
        // 单槽单页：代次到 u32::MAX 释放后必须退役，再次分配失败而非回绕代次 1。
        let mut pool: PagedPool<u32, 1, 1> = PagedPool::new();
        let first = pool.allocate(7).unwrap();
        assert_eq!(first.generation(), 1);
        // 模拟该槽已用到最大代次（等价于 2^32-1 次复用）。
        pool.identities[0][0] = SlotIdentity::Live {
            generation: u32::MAX,
            location: 0,
        };
        let max_handle = ObjectHandle {
            index: 0,
            generation: u32::MAX,
        };
        assert_eq!(pool.get(max_handle), Some(7));
        assert_eq!(pool.release(max_handle), Ok(7));
        assert_eq!(pool.pages_in_use(), 0);
        assert_eq!(pool.live_count(), 0);
        // 槽已退役：既不复用也不分配新槽 → Exhausted；旧句柄与回绕句柄都不命中。
        let before = pool.clone();
        assert_eq!(pool.allocate(8), Err(PoolError::Exhausted));
        assert_eq!(pool, before);
        assert_eq!(pool.get(max_handle), None);
        assert_eq!(pool.get(first), None);
        // 另一页的空槽仍可分配（退役只影响该槽）。
        let mut two: PagedPool<u32, 1, 2> = PagedPool::new();
        let old = two.allocate(1).unwrap();
        two.identities[0][0] = SlotIdentity::Live {
            generation: u32::MAX,
            location: 0,
        };
        let old_max = ObjectHandle {
            index: 0,
            generation: u32::MAX,
        };
        assert_eq!(two.release(old_max), Ok(1));
        let next = two.allocate(2).unwrap();
        assert_ne!(next.index(), old.index());
        assert_eq!(next.generation(), 1);
        assert_eq!(two.get(old), None);
        assert_eq!(two.get(next), Some(2));
    }

    #[test]
    fn failed_initialization_leaves_no_partial_object_or_reservation() {
        let mut pool: PagedPool<u32, 2, 2> = PagedPool::new();
        let _a = pool.allocate(7).unwrap();
        let before = pool.clone();
        let result: Result<ObjectHandle, AllocError<&'static str>> =
            pool.allocate_with(|| Err("init failed"));
        assert_eq!(result, Err(AllocError::Init("init failed")));
        assert_eq!(pool, before, "failed init must not reserve slot or page");
        assert_eq!(pool.live_count(), 1);
        assert_eq!(pool.pages_in_use(), 1);
        // 预检容量失败同样不调用初始化。
        let mut full: PagedPool<u32, 1, 1> = PagedPool::new();
        let _x = full.allocate(1).unwrap();
        let before = full.clone();
        let mut called = false;
        let result: Result<ObjectHandle, AllocError<&'static str>> = full.allocate_with(|| {
            called = true;
            Ok(2)
        });
        assert_eq!(result, Err(AllocError::Pool(PoolError::StorageExhausted)));
        assert!(!called);
        assert_eq!(full, before);
        // 初始化成功后正常发布。
        let mut ok: PagedPool<u32, 2, 2> = PagedPool::new();
        let handle = ok.allocate_with(|| Ok::<_, &'static str>(9)).unwrap();
        assert_eq!(ok.get(handle), Some(9));
        assert_eq!(ok.live_count(), 1);
        assert_eq!(ok.pages_in_use(), 1);
    }

    #[test]
    fn last_object_release_frees_the_page_exactly_once_in_either_order() {
        let mut forward: PagedPool<u32, 2, 2> = PagedPool::new();
        let a = forward.allocate(1).unwrap();
        let b = forward.allocate(2).unwrap();
        let c = forward.allocate(3).unwrap(); // page 1
        assert_eq!(forward.release(a), Ok(1));
        assert_eq!(forward.pages_in_use(), 2, "one object remains on page 0");
        forward.release(b).unwrap();
        assert_eq!(forward.pages_in_use(), 1);
        // 对已释放句柄重放：只返回陈旧错误，不再扣减页计数。
        assert_eq!(forward.release(a), Err(PoolError::StaleHandle));
        assert_eq!(forward.release(b), Err(PoolError::StaleHandle));
        assert_eq!(forward.pages_in_use(), 1);
        forward.release(c).unwrap();
        assert_eq!(forward.pages_in_use(), 0);
        assert_eq!(forward.live_count(), 0);
        // 逆序释放得到相同终态：最后释放者恰好回收页一次。
        let mut reverse: PagedPool<u32, 2, 2> = PagedPool::new();
        let x = reverse.allocate(1).unwrap();
        let y = reverse.allocate(2).unwrap();
        let _z = reverse.allocate(3).unwrap();
        reverse.release(y).unwrap();
        reverse.release(x).unwrap();
        assert_eq!(reverse.pages_in_use(), 1);
        assert_eq!(reverse.release(x), Err(PoolError::StaleHandle));
        assert_eq!(reverse.live_count(), 1);
        assert_eq!(reverse.page_live[0], 0);
        assert_eq!(reverse.page_live[1], 1);
        // 反复失败尝试不会下溢或再次回收页。
        for _ in 0..4 {
            let _ = reverse.release(y);
            let _ = reverse.release(x);
        }
        assert_eq!(reverse.pages_in_use(), 1);
        assert_eq!(reverse.live_count(), 1);
    }
}
