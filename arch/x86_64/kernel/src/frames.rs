//! 帧唯一归属注册表（COSIR §16 W6 / §14 步骤 1）。
//!
//! W6 要求 `frame_universe` 划分为三类**两两不交**的帧：`free_frames`、所有活动 CPU Segment
//! 的帧集合、保留帧（其中包含细化层自 `frame_universe` 分配、当前未映射进任何活动 Segment
//! 的**页表帧**）。§14 步骤 1 进一步要求 `free_frames = frame_universe \ image_frames`，即
//! image 帧**属于** universe 且由 image Segment 持有。
//!
//! 本模块是该不变量的单一归属点：所有取帧都必须经 [`allocate_for_segment`]（记入某活动
//! Segment）或 [`allocate_table_frame`]（记入保留页表帧），不存在不带归属的取帧 API。
//! 归属**不交性由构造保证**（单一分配器 + 带标签的取帧入口），**守恒性由计数校验**
//! （`free + segment + table + image == universe`）——任何绕过标签入口的分配都会让守恒式失衡。
//!
//! 先前实现有两处违反：`cow.rs` 把 `FreeFrameAllocator` 的**副本**存入上下文（两侧 `next`
//! 可各自推进），以及页表帧取走后完全无归属记账。本模块同时修掉这两点。
//!
//! SPEC-068（ISSUE-FRAME-001 收尾）：image 帧集合原以 `(start, end)` **区间**表达，
//! 本模块改为**真实逐帧向量** [`FrameRegistry::image_frame_at`]（§5.1 `frames: Vector<FrameId>`）。
//! 向量随注册表一起落在 `BootstrapState` **之外**（后者已贴近 16 KiB 结构体守卫），
//! 逐帧归属查询与不交性判定都覆盖它，不再有「区间判断」这条旁路。

use crate::mem::{FrameInventory, FreeFrameAllocator};
use prima_x86_64_ostd::sync::StaticCell;

/// 平台 bring-up 的活动 Segment ID（S1-X3 的归属标签；切片 R 起这些标签**就是** Segment 槽位 id：
/// `frame_label` 的独立命名空间已取消，归属标签与 `bootstrap::SegmentObject::id` 恒等）。
///
/// id 1 是 bootstrap 的 image Segment（其帧由 `image_frames` 类单独计数，从不经
/// `allocate_for_segment`，故不在此列）；id 2..14 是平台 bring-up 的 13 个区域；
/// 用户经 `memseg_create` 创建的 Segment 从 `bootstrap::USER_SEGMENT_ID_FIRST`(=15) 起分配。
pub const SEG_VSPACE: u32 = 2;
pub const SEG_COW: u32 = 3;
pub const SEG_TASK1_CODE: u32 = 4;
pub const SEG_TASK1_STACK: u32 = 5;
pub const SEG_TASK1_X: u32 = 6;
pub const SEG_TASK1_Y: u32 = 7;
pub const SEG_TASK2_CODE: u32 = 8;
pub const SEG_TASK2_STACK: u32 = 9;
pub const SEG_TASK2_Y: u32 = 10;
pub const SEG_SPIN1_CODE: u32 = 11;
pub const SEG_SPIN1_DATA: u32 = 12;
pub const SEG_SPIN2_CODE: u32 = 13;
pub const SEG_SPIN2_DATA: u32 = 14;

/// 页表帧归属的根槽位上限（每个活动 VSpace 根占一槽，根释放后复用）。
pub const MAX_TABLE_ROOTS: usize = 64;
/// 每个能力空间的页表帧上限。内核域 0 只受全局上限。
///
/// 取全局 256 的一半：单个用户域不能独占全局页表帧，另一域始终保有可测余量。
pub const MAX_TABLE_FRAMES_PER_SPACE: usize = 128;
/// 内核/平台域：启动自建根、内核见证与未登记根只受全局上限。
const KERNEL_DOMAIN: u32 = 0;

/// 保留页表帧的容量上限（自建页表规模远小于此）。
///
/// SPEC-106：从 128 提到 **256**——S4-D3 的服务表扩到 5 项后，每个任务根各有一套页表结点，
/// `BETA` 收到转发的共享段做 `memseg_map` 时 `allocate_table_frame` 返回 `Err`，`memseg_map`
/// 以 `NoMemory` 失败，协商与 `done` 均不产出。该表是全局帧注册表的一块静态数组，不占
/// `BootstrapState` 空间。
pub const MAX_TABLE_FRAMES: usize = 256;
/// 活动 Segment 的容量上限（image + 平台 bring-up 各区域 + 用户创建 Segment）。
///
/// SPEC-106：从 32 提到 **48**，与 `bootstrap::MAX_SEGMENT_OBJECTS` 对齐——S4-D3 的三个基础
/// 服务端点各占一个代码段与一个栈段，段表在 32 时触顶使后续 `memseg_create` 失败。
pub const MAX_SEGMENTS: usize = crate::bootstrap::MAX_SEGMENT_OBJECTS;
/// 非 image 数据帧的逐帧归属条目上限（S2-D3 的 frame → owner 查询）。
///
/// **M3b 192 → 256**：C 任务的栈与匿名 arena 合并为一个 72 页 Segment。旧上限
/// 192 下 8 页栈段仍可创建，故创建前的已用条目 ≤ 184；栈 + arena 的 72 页使
/// 256 成为可证明的上界。存储已移至 [`OWNER_ARENA`]，不占结构体预算。
///
/// **M9 256 → 320**：C 任务的栈 + arena 段从 72 页扩到 104 页（sbase `ls` 的
/// 64 KiB visited 表需要更大的 brk 区）。按同一上界算式 184 + 104 = 288，320 留出
/// 32 项余量；`memseg_create` 仍以 `owner_count == MAX_FRAME_OWNERS` 确定失败。
/// The exec handoff can retain the old arena, prepare up to 149 image/stack
/// frames, and privatize all 96 retained heap pages: 320+149+96+3=568 entries.
/// S6-M2: allow the 526-page file source and old/new 534-page images alongside
/// the bounded base services and retained pages: 320+526+534+534+96=2010.
/// The global quota still rejects excess concurrent allocations.
/// Image IDs live outside the value so the larger recycle stack still fits
/// the unchanged 32 KiB FrameRegistry guard.
///
/// 2026-12-20 (7-C): CPU/磁盘/I/O/网络配额实现使 boot 服务二进制增长
/// （约 20 余帧），W7 在 2048 上限下于第 6 个 pressure Segment 中途触顶而
/// 偏离预期 ENOSPC 路径。元数据容量扩到 2304（+2 KiB 静态/启动栈），物理
/// 帧全局配额不变；W7 仍在 6×149 压力后令 large exec 部分分配失败并回滚。
const DEFAULT_FRAME_OWNERS: usize = 2304;
/// The dual-personality image with a persistent Store exhausted 2304 entries
/// during guest heap growth. Budget one additional 128-page volume chunk of
/// metadata for large images. P6 retains its two fixed comparison budgets.
#[cfg(all(feature = "large-frame-registry", not(feature = "r1-p6-probe")))]
pub const MAX_FRAME_OWNERS: usize = DEFAULT_FRAME_OWNERS + 128;
#[cfg(all(
    not(feature = "r1-p6-pressure"),
    any(not(feature = "large-frame-registry"), feature = "r1-p6-probe")
))]
pub const MAX_FRAME_OWNERS: usize = DEFAULT_FRAME_OWNERS;
/// Controlled replay only. The combined image reached the owner limit two
/// pressure segments earlier than W7. Keep the same refusal point relative
/// to the sixth segment, without modifying the normal P6 or default budget.
#[cfg(feature = "r1-p6-pressure")]
const PRESSURE_FRAME_OWNERS: usize =
    DEFAULT_FRAME_OWNERS + 2 * crate::bootstrap::MAX_SEGMENT_FRAMES;
#[cfg(feature = "r1-p6-pressure")]
pub const MAX_FRAME_OWNERS: usize = PRESSURE_FRAME_OWNERS;
/// SPEC-068：image 帧向量容量（§5.1 的 `frames: Vector<FrameId>`）。
///
/// image 帧数随内核镜像体积增长（实测 663→778 帧），远超任何内联进 `BootstrapState`
/// 的定长数组所能承受的规模。S6-M2 把物化向量移到 IMAGE_VECTORS，复用每个注册表的
/// owner region 身份，释放按值预算给回收栈。超出即 `CapacityExceeded`——内核镜像
/// 超过 9 MiB 时启动失败，显式报错而非静默截断。
// G2/G3's opt-in machine matrix grows the debug ELF to ~8.6 MB. Keep
// materialized image ownership bounded at 9 MiB; user data quotas are separate.
pub const MAX_IMAGE_FRAMES: usize = 2304;

/// 紧急帧保留量（7.1-R P1，主数据帧分配不得触碰）。
///
/// 普通数据帧（Segment 帧，`allocate_for_segment`）在剩余空闲帧降到该保留量时即返回
/// `NoFrame`；特权页表帧分配（`allocate_table_frame*`）仍可从保留量取用，使撤销、回收
/// 与失败回滚所需的页表操作不被用户数据耗尽饿死。保留量只是 `alloc.remaining()` 上的
/// 策略阈值，不是独立分区，故 W6 守恒式不变；上限 16 也是回收栈容量上界的一部分
/// （页表帧仍计入 `MAX_TABLE_FRAMES`）。
///
/// 小宇宙（可用帧少于 `8 * EMERGENCY_FRAMES`，如既有的 7 帧宿主夹具）不启用保留，
/// 保持既有“恰好用满”反例语义。
pub const EMERGENCY_FRAMES: usize = 16;

/// 归属表 arena 的区段数：内核 1 段，host 单测并行构造多个注册表。
#[cfg(not(test))]
const OWNER_REGIONS: usize = 1;
#[cfg(test)]
const OWNER_REGIONS: usize = 1024;

/// 非 image 帧归属表的静态存储（每注册表实例一段，见 [`FrameRegistry`]）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner {
    frame: u64,
    segment: u32,
    #[cfg(feature = "r1-p6-probe")]
    cow: bool,
}
static OWNER_ARENA: crate::arena::Arena<Owner, MAX_FRAME_OWNERS, OWNER_REGIONS> =
    crate::arena::Arena::new();
// The existing owner region is the identity for both ledgers. No new handle,
// interval shortcut, per-lookup allocation, or runtime-sized stack value.
static IMAGE_VECTORS: StaticCell<[[u64; MAX_IMAGE_FRAMES]; OWNER_REGIONS]> =
    StaticCell::new([[0; MAX_IMAGE_FRAMES]; OWNER_REGIONS]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pool {
    Cpu,
    Gpu,
}

/// 一帧的归属类别（W6 的三类划分 + image 类）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOwner {
    /// image 区间内的帧（由 image Segment 持有）。
    Image,
    /// 某个活动 Segment 的数据帧（值为归属标签）。
    Segment(u32),
    /// 保留页表帧（未映射进任何活动 Segment）。
    Table,
    /// 空闲帧。
    Free,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    NotInstalled,
    NoFrame,
    UnknownSegment,
    CapacityExceeded,
    UniverseMismatch,
    ConservationViolation,
    /// 帧不在该归属名下（释放失败，状态不变）。
    NotOwned,
    /// W6 不交性被破坏（同一帧被计入两类归属）。
    Overlap,
}

/// W6 守恒见证（供协议事件与 host 单测使用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameWitness {
    pub universe: u64,
    pub free: u64,
    pub segment_frames: u64,
    pub table_frames: u64,
    pub image_frames: u64,
    pub conserved: bool,
    /// W6 逐帧不交性（`check_disjoint`）。
    pub disjoint: bool,
}

/// 帧归属注册表（纯逻辑，无 asm；全局安装见 [`install`]）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRegistry {
    alloc: FreeFrameAllocator,
    universe: usize,
    /// Image IDs are materialized in IMAGE_VECTORS using owner_slice's region.
    image_count: usize,
    segment_frames: usize,
    table_frames: [u64; MAX_TABLE_FRAMES],
    /// 每帧所属根槽位 + 1；0 表示未登记根（内核/平台域）。
    table_root: [u8; MAX_TABLE_FRAMES],
    table_count: usize,
    root_frames: [u64; MAX_TABLE_ROOTS],
    root_domains: [u32; MAX_TABLE_ROOTS],
    root_used: [bool; MAX_TABLE_ROOTS],
    /// 非 image 数据帧的 `(frame, segment_label)` 归属表（逐帧 owner 查询与不交性判定）。
    ///
    /// 存储移出结构体（与 vspace/audit 同一 arena 模式）：256 项内联会把
    /// `FrameRegistry` 推过 32 KiB 按值预算；arena 的段数只在 host 单测放大。
    owner_slice: Option<crate::arena::ArenaSlice>,
    owner_count: usize,
    segments: [Option<(u32, Pool)>; MAX_SEGMENTS],
    segment_count: usize,
    /// 主数据帧分配不得低于的空闲帧阈值（见 [`EMERGENCY_FRAMES`]）。
    reserve: usize,
}

/// 保留阈值：可用帧至少为保留量的 8 倍时才启用，否则为 0（小宇宙保持既有行为）。
fn emergency_reserve_for(free_frames: usize) -> usize {
    if free_frames / 8 >= EMERGENCY_FRAMES {
        EMERGENCY_FRAMES
    } else {
        0
    }
}

impl FrameRegistry {
    fn image_contains(&self, frame: u64, count: usize) -> bool {
        self.owner_slice.is_some_and(|slice| {
            IMAGE_VECTORS.with(|vectors| vectors[slice.region()][..count].contains(&frame))
        })
    }

    /// 第 `index` 项归属（未初始化或越界返回 `None`）。
    fn owner(&self, index: usize) -> Option<(u64, u32)> {
        self.owner_slice
            .and_then(|slice| OWNER_ARENA.get(slice, index))
            .map(|o| (o.frame, o.segment))
    }

    /// 写第 `index` 项归属（越界为 no-op）。
    fn set_owner(&mut self, index: usize, value: Option<(u64, u32)>) {
        if let Some(slice) = self.owner_slice {
            OWNER_ARENA.set(
                slice,
                index,
                value.map(|(frame, segment)| Owner {
                    frame,
                    segment,
                    #[cfg(feature = "r1-p6-probe")]
                    cow: false,
                }),
            );
        }
    }

    /// 空注册表（`const`；供 [`install`] 在静态上**就地**构造）。
    ///
    /// SPEC-068：image 向量使注册表达 ~27 KiB。`FrameRegistry` 若是"构造后按值返回"，
    /// boot 早期会在 256 KiB 启动栈上叠出多份副本，实测直接三重故障；故内核路径改为
    /// [`Self::init_at`] 就地写入，`empty()` 只作 `const` 初值、不产生运行时临时量。
    pub const fn empty() -> Self {
        Self {
            alloc: FreeFrameAllocator::empty(),
            universe: 0,
            image_count: 0,
            segment_frames: 0,
            table_frames: [0; MAX_TABLE_FRAMES],
            table_root: [0; MAX_TABLE_FRAMES],
            table_count: 0,
            root_frames: [0; MAX_TABLE_ROOTS],
            root_domains: [0; MAX_TABLE_ROOTS],
            root_used: [false; MAX_TABLE_ROOTS],
            owner_slice: None,
            owner_count: 0,
            segments: [None; MAX_SEGMENTS],
            segment_count: 0,
            reserve: 0,
        }
    }

    /// 按 §14 步骤 1 就地建立注册表：`free_frames = frame_universe \ image_frames`。
    ///
    /// 全部前置校验先于任何字段写入，故失败时 `self` 保持调用前状态。
    pub fn init_at(
        &mut self,
        inventory: &FrameInventory,
        alloc: FreeFrameAllocator,
    ) -> Result<(), FrameError> {
        if inventory.kernel_phys_start >= inventory.kernel_phys_end
            || inventory.image_frames == 0
            || inventory.free_frames != inventory.usable_frames
            || alloc.remaining() != inventory.free_frames
        {
            return Err(FrameError::UniverseMismatch);
        }
        if inventory.image_frames > MAX_IMAGE_FRAMES {
            return Err(FrameError::CapacityExceeded);
        }
        self.alloc = alloc;
        self.universe = inventory.usable_frames + inventory.image_frames;
        self.image_count = inventory.image_frames;
        if self.owner_slice.is_none() {
            self.owner_slice = Some(OWNER_ARENA.claim());
        }
        let region = self.owner_slice.expect("registry region").region();
        IMAGE_VECTORS.with_mut(|vectors| {
            for (index, slot) in vectors[region][..self.image_count].iter_mut().enumerate() {
                *slot = inventory.kernel_phys_start + (index as u64) * crate::mem::FRAME_SIZE;
            }
        });
        self.segment_frames = 0;
        self.table_count = 0;
        self.root_used = [false; MAX_TABLE_ROOTS];
        self.owner_count = 0;
        self.segment_count = 0;
        self.reserve = emergency_reserve_for(inventory.free_frames);
        Ok(())
    }

    /// 按值构造注册表（host 测试与 `new` 语义保留；内核 boot 路径用就地 [`install`]）。
    pub fn new(inventory: &FrameInventory, alloc: FreeFrameAllocator) -> Result<Self, FrameError> {
        let mut registry = Self::empty();
        registry.init_at(inventory, alloc)?;
        Ok(registry)
    }

    /// 登记一个活动 Segment。其帧由后续 [`allocate_for_segment`] 逐个归入。
    ///
    /// image Segment 是例外：它的帧就是 §14 的 `image_frames` 类，已在构造时计入
    /// [`FrameRegistry::image_frames`]，不经本函数计数（避免同一批帧被计两次）。
    pub fn open_segment(&mut self, id: u32, pool: Pool) -> Result<(), FrameError> {
        if self.segments[..self.segment_count]
            .iter()
            .flatten()
            .any(|(existing, _)| *existing == id)
        {
            return Err(FrameError::UnknownSegment);
        }
        if self.segment_count == MAX_SEGMENTS {
            return Err(FrameError::CapacityExceeded);
        }
        self.segments[self.segment_count] = Some((id, pool));
        self.segment_count += 1;
        Ok(())
    }

    /// 关闭一个活动 Segment 的归属标签（其帧必须已全部归还），使该标签可被复用。
    pub fn close_segment(&mut self, id: u32) -> Result<(), FrameError> {
        let Some(index) = self.segments[..self.segment_count]
            .iter()
            .position(|entry| entry.is_some_and(|(existing, _)| existing == id))
        else {
            return Err(FrameError::UnknownSegment);
        };
        for index in 0..self.owner_count {
            if self.owner(index).is_some_and(|(_, owner)| owner == id) {
                return Err(FrameError::NotOwned);
            }
        }
        for shift in index..self.segment_count - 1 {
            self.segments[shift] = self.segments[shift + 1];
        }
        self.segments[self.segment_count - 1] = None;
        self.segment_count -= 1;
        Ok(())
    }

    /// 为一个活动 Segment 取一帧并归入其名下（同时登记逐帧 owner）。
    ///
    /// 主数据帧不得使用紧急保留：剩余空闲帧低于 `reserve` 时返回 `NoFrame`；
    /// 元数据（逐帧归属条目）满时返回 `CapacityExceeded` 且不取帧。
    pub fn allocate_for_segment(&mut self, id: u32) -> Result<u64, FrameError> {
        self.allocate_data(id, false)
    }

    fn allocate_data(&mut self, id: u32, _cow: bool) -> Result<u64, FrameError> {
        if !self.segments[..self.segment_count]
            .iter()
            .flatten()
            .any(|(existing, _)| *existing == id)
        {
            return Err(FrameError::UnknownSegment);
        }
        if self.owner_count == MAX_FRAME_OWNERS {
            #[cfg(feature = "r1-p6-probe")]
            crate::r1_p6::record_owner_refusal();
            return Err(FrameError::CapacityExceeded);
        }
        if self.alloc.remaining() <= self.reserve {
            return Err(FrameError::NoFrame);
        }
        let frame = self.alloc.allocate().map_err(|_| FrameError::NoFrame)?;
        let slice = self.owner_slice.expect("live owner region");
        OWNER_ARENA.set(
            slice,
            self.owner_count,
            Some(Owner {
                frame,
                segment: id,
                #[cfg(feature = "r1-p6-probe")]
                cow: _cow,
            }),
        );
        self.owner_count += 1;
        self.segment_frames += 1;
        Ok(frame)
    }

    /// 仍保留给特权路径的空闲帧数：`min(reserve, 当前空闲帧)`。
    pub fn reserved_frames(&self) -> usize {
        self.reserve.min(self.alloc.remaining())
    }

    /// 根帧对应的根槽位（未登记或已释放返回 `None`）。
    fn root_slot(&self, frame: u64) -> Option<usize> {
        (0..MAX_TABLE_ROOTS).find(|&slot| self.root_used[slot] && self.root_frames[slot] == frame)
    }

    /// 已计入 `domain` 的页表帧数（含根帧本身）；按根槽位现算，不维护独立计数器。
    pub fn table_frames_in_space(&self, domain: u32) -> usize {
        let mut count = 0;
        for index in 0..self.table_count {
            let slot = self.table_root[index] as usize;
            if slot != 0 && self.root_used[slot - 1] && self.root_domains[slot - 1] == domain {
                count += 1;
            }
        }
        count
    }

    fn space_headroom(&self, domain: u32) -> bool {
        domain == KERNEL_DOMAIN || self.table_frames_in_space(domain) < MAX_TABLE_FRAMES_PER_SPACE
    }

    fn register_root(&mut self, slot: usize, frame: u64, domain: u32) {
        self.root_used[slot] = true;
        self.root_frames[slot] = frame;
        self.root_domains[slot] = domain;
        self.table_root[self.table_count - 1] = (slot + 1) as u8;
    }

    /// 取一帧作为**保留页表帧**（W6：未映射进活动 Segment 的页表帧）。
    /// 不带根归属，只受全局上限；用于启动自建根、内核见证与探针。
    ///
    /// 特权路径：可在紧急保留内取帧，使页表/失效/回滚不被普通数据帧耗尽阻断。
    pub fn allocate_table_frame(&mut self) -> Result<u64, FrameError> {
        if self.table_count == MAX_TABLE_FRAMES {
            return Err(FrameError::CapacityExceeded);
        }
        let frame = self.alloc.allocate().map_err(|_| FrameError::NoFrame)?;
        self.table_frames[self.table_count] = frame;
        self.table_root[self.table_count] = 0;
        self.table_count += 1;
        Ok(frame)
    }

    /// 为一个已登记的 VSpace 根取页表帧，计入该根所有者域；未登记根归内核域。
    pub fn allocate_table_frame_for(&mut self, root: u64) -> Result<u64, FrameError> {
        let Some(slot) = self.root_slot(root) else {
            return self.allocate_table_frame();
        };
        if !self.space_headroom(self.root_domains[slot]) {
            return Err(FrameError::CapacityExceeded);
        }
        let frame = self.allocate_table_frame()?;
        self.table_root[self.table_count - 1] = (slot + 1) as u8;
        Ok(frame)
    }

    /// 取一帧作为 VSpace 根并登记其所有者域；域无余量时在取帧前拒绝。
    pub fn allocate_root_frame(&mut self, domain: u32) -> Result<u64, FrameError> {
        let slot = (0..MAX_TABLE_ROOTS)
            .find(|&slot| !self.root_used[slot])
            .ok_or(FrameError::CapacityExceeded)?;
        if !self.space_headroom(domain) {
            return Err(FrameError::CapacityExceeded);
        }
        let frame = self.allocate_table_frame()?;
        self.register_root(slot, frame, domain);
        Ok(frame)
    }

    /// 把已登记根的所有权转给 `domain`（fork 子任务建立后由父域转给子域）。
    /// 根下所有页表帧随槽位一起转移，不重复计数。
    pub fn adopt_table_root(&mut self, frame: u64, domain: u32) -> Result<(), FrameError> {
        let slot = self.root_slot(frame).ok_or(FrameError::NotOwned)?;
        let tag = (slot + 1) as u8;
        let incoming = self.table_root[..self.table_count]
            .iter()
            .filter(|entry| **entry == tag)
            .count();
        if domain != KERNEL_DOMAIN
            && self.table_frames_in_space(domain) + incoming > MAX_TABLE_FRAMES_PER_SPACE
        {
            return Err(FrameError::CapacityExceeded);
        }
        self.root_domains[slot] = domain;
        Ok(())
    }

    /// `Segment` 销毁时归还一帧：撤销 owner 登记并放回空闲池（W6 守恒仍成立）。
    pub fn release_frame(&mut self, id: u32, frame: u64) -> Result<(), FrameError> {
        let Some(index) =
            (0..self.owner_count).find(|&index| self.owner(index) == Some((frame, id)))
        else {
            return Err(FrameError::NotOwned);
        };
        self.release_owner_at(index, frame)
    }

    // The owner ledger is an unordered set; each Segment's ordered vector is
    // stored separately. Swap removal avoids copying the whole ledger per page.
    fn release_owner_at(&mut self, index: usize, frame: u64) -> Result<(), FrameError> {
        // Complete the fallible release before removing its ownership record.
        self.alloc
            .release(frame)
            .map_err(|_| FrameError::NotOwned)?;
        self.owner_count -= 1;
        let slice = self.owner_slice.expect("live owner region");
        OWNER_ARENA.set(slice, index, OWNER_ARENA.get(slice, self.owner_count));
        self.set_owner(self.owner_count, None);
        self.segment_frames -= 1;
        Ok(())
    }

    /// `memseg_unmap` 回收变空的页表结点时归还一帧；根帧释放同时回收其根槽位。
    pub fn release_table_frame(&mut self, frame: u64) -> Result<(), FrameError> {
        let Some(index) = self.table_frames[..self.table_count]
            .iter()
            .position(|owned| *owned == frame)
        else {
            return Err(FrameError::NotOwned);
        };
        self.alloc
            .release(frame)
            .map_err(|_| FrameError::NotOwned)?;
        let slot = self.root_slot(frame);
        for shift in index..self.table_count - 1 {
            self.table_frames[shift] = self.table_frames[shift + 1];
            self.table_root[shift] = self.table_root[shift + 1];
        }
        self.table_count -= 1;
        if let Some(slot) = slot {
            self.root_used[slot] = false;
            // 根释放后仍残留的页表帧不再归属于任何域（保守记入内核域）。
            let tag = (slot + 1) as u8;
            for entry in &mut self.table_root[..self.table_count] {
                if *entry == tag {
                    *entry = 0;
                }
            }
        }
        Ok(())
    }

    /// Reclaim the actual ownership ledger, including later COW allocations.
    /// The caller must first prove that no address space references the Segment.
    pub fn release_segment_frames(&mut self, id: u32) -> Result<(), FrameError> {
        let mut index = 0;
        while index < self.owner_count {
            let (frame, owner) = self.owner(index).expect("live ownership record");
            if owner == id {
                self.release_owner_at(index, frame)?;
            } else {
                index += 1;
            }
        }
        self.close_segment(id)
    }

    /// 逐帧归属查询（W6 三类划分 + image 类；空闲帧返回 [`FrameOwner::Free`]）。
    ///
    /// SPEC-068：image 归属经**物化向量**逐帧判定，不再用 `(start, end)` 区间。
    pub fn owner_of(&self, frame: u64) -> FrameOwner {
        if self.image_contains(frame, self.image_count) {
            return FrameOwner::Image;
        }
        for index in 0..self.owner_count {
            if let Some((owned, id)) = self.owner(index)
                && owned == frame
            {
                return FrameOwner::Segment(id);
            }
        }
        if self.table_frames[..self.table_count].contains(&frame) {
            return FrameOwner::Table;
        }
        FrameOwner::Free
    }

    /// W6 不交性判定：逐帧归属两两不交（可检测「同一帧计入两类归属」的构造外错误）。
    ///
    /// SPEC-068：image 类自身（向量内无重复）也纳入判定——区间表达下"向量自身有重复"
    /// 根本不可表达，逐帧向量则必须自证无重复。
    pub fn check_disjoint(&self) -> Result<(), FrameError> {
        let mut index = 0;
        while index < self.image_count {
            let frame = self.image_frame_at(index).expect("image vector entry");
            if self.image_contains(frame, index) {
                return Err(FrameError::Overlap);
            }
            index += 1;
        }
        index = 0;
        while index < self.owner_count {
            let frame = self.owner(index).map(|(frame, _)| frame).unwrap_or(0);
            if self.image_contains(frame, self.image_count) {
                return Err(FrameError::Overlap);
            }
            if self.table_frames[..self.table_count].contains(&frame) {
                return Err(FrameError::Overlap);
            }
            let mut previous = 0;
            while previous < index {
                if self
                    .owner(previous)
                    .is_some_and(|(owned, _)| owned == frame)
                {
                    return Err(FrameError::Overlap);
                }
                previous += 1;
            }
            index += 1;
        }
        index = 0;
        while index < self.table_count {
            let frame = self.table_frames[index];
            if self.image_contains(frame, self.image_count)
                || self.table_frames[..index].contains(&frame)
            {
                return Err(FrameError::Overlap);
            }
            index += 1;
        }
        Ok(())
    }

    /// W6 守恒：`free + segment + table + image == universe`。
    ///
    /// 不交性由构造保证：每个帧只可能被 [`allocate_for_segment`] 或
    /// [`allocate_table_frame`] 取走一次，image 帧与 Usable 帧在 `mem::build_inventory`
    /// 与 `FreeFrameAllocator::from_regions` 中已校验不相交。
    pub fn check_conservation(&self) -> Result<(), FrameError> {
        let accounted =
            self.alloc.remaining() + self.segment_frames + self.table_count + self.image_count;
        if accounted == self.universe {
            Ok(())
        } else {
            Err(FrameError::ConservationViolation)
        }
    }

    pub fn witness(&self) -> FrameWitness {
        FrameWitness {
            universe: self.universe as u64,
            free: self.alloc.remaining() as u64,
            segment_frames: self.segment_frames as u64,
            table_frames: self.table_count as u64,
            image_frames: self.image_count as u64,
            conserved: self.check_conservation().is_ok(),
            disjoint: self.check_disjoint().is_ok(),
        }
    }

    pub fn free_frames(&self) -> usize {
        self.alloc.remaining()
    }

    /// SPEC-068：image 帧向量长度（§5.1 image Segment 的 `frames.length`）。
    pub fn image_frame_count(&self) -> usize {
        self.image_count
    }

    /// SPEC-068：image 帧向量的第 `index` 项（越界返回 `None`）。
    pub fn image_frame_at(&self, index: usize) -> Option<u64> {
        if index < self.image_count {
            let region = self.owner_slice?.region();
            Some(IMAGE_VECTORS.with(|vectors| vectors[region][index]))
        } else {
            None
        }
    }
}

/// SPEC-068：全局注册表**就地**构造（`const` 初值 + [`FrameRegistry::init_at`]）。
///
/// 不用 `Option<FrameRegistry>` 的"构造后按值放入"形态：那会在 boot 栈上产生数份
/// ~27 KiB 的临时量，实测溢出 256 KiB 启动栈并三重故障。`INSTALLED` 单独表达安装状态。
static REGISTRY: StaticCell<FrameRegistry> = StaticCell::new(FrameRegistry::empty());
static INSTALLED: StaticCell<bool> = StaticCell::new(false);

/// 安装全局帧注册表（boot 早期一次；进入任何取帧路径之前）。
///
/// 校验失败时不写入 `INSTALLED`，故注册表保持"未安装"，调用方可按 panic 处理。
pub fn install(inventory: &FrameInventory, alloc: FreeFrameAllocator) -> Result<(), FrameError> {
    REGISTRY.with_mut(|registry| -> Result<(), FrameError> {
        registry.init_at(inventory, alloc)?;
        registry.check_conservation()?;
        Ok(())
    })?;
    INSTALLED.with_mut(|installed| *installed = true);
    Ok(())
}

/// 在已安装的全局注册表上以可变引用执行 `f`；未安装时返回 [`FrameError::NotInstalled`]。
fn with_registry<T>(
    f: impl FnOnce(&mut FrameRegistry) -> Result<T, FrameError>,
) -> Result<T, FrameError> {
    if !INSTALLED.with(|installed| *installed) {
        return Err(FrameError::NotInstalled);
    }
    REGISTRY.with_mut(f)
}

/// 登记一个活动 Segment（其帧随后经 [`allocate_for_segment`] 归入）。
pub fn open_segment(id: u32, pool: Pool) -> Result<(), FrameError> {
    with_registry(|registry| registry.open_segment(id, pool))
}

/// 为一个活动 Segment 分配帧（唯一的数据帧取帧入口）。
pub fn allocate_for_segment(id: u32) -> Result<u64, FrameError> {
    allocate_data(id, false)
}

/// COW uses the same quota, allocator and release path as the original
/// segment. P6 additionally records the origin until the owner is removed.
pub fn allocate_cow(id: u32) -> Result<u64, FrameError> {
    allocate_data(id, true)
}

#[cfg(feature = "r1-p6-probe")]
pub fn retained_cow(mut mapped: impl FnMut(u32) -> bool) -> Result<usize, FrameError> {
    with_registry(|r| {
        let slice = r.owner_slice.ok_or(FrameError::UnknownSegment)?;
        let mut count = 0;
        for index in 0..r.owner_count {
            let o = OWNER_ARENA
                .get(slice, index)
                .ok_or(FrameError::ConservationViolation)?;
            if o.cow && mapped(o.segment) {
                count += 1;
            }
        }
        Ok(count)
    })
}

fn allocate_data(id: u32, _cow: bool) -> Result<u64, FrameError> {
    #[cfg(feature = "r1-p6-probe")]
    {
        let nth = TEST_ALLOC_FAIL_NTH.load(core::sync::atomic::Ordering::SeqCst);
        if nth != 0 {
            let count = TEST_ALLOC_COUNT.fetch_add(1, core::sync::atomic::Ordering::SeqCst) + 1;
            if count == nth {
                TEST_ALLOC_FAIL_NTH.store(0, core::sync::atomic::Ordering::SeqCst);
                return Err(FrameError::NoFrame);
            }
        }
    }
    with_registry(|registry| registry.allocate_data(id, _cow))
}

/// 分配一帧保留页表帧（唯一的页表帧取帧入口）。
pub fn allocate_table_frame() -> Result<u64, FrameError> {
    with_registry(|registry| registry.allocate_table_frame())
}

/// 为一个已登记的 VSpace 根分配页表帧，计入根所有者的能力空间。
pub fn allocate_table_frame_for(root: u64) -> Result<u64, FrameError> {
    with_registry(|registry| registry.allocate_table_frame_for(root))
}

/// 分配一帧 VSpace 根并登记其所有者域。
pub fn allocate_root_frame(domain: u32) -> Result<u64, FrameError> {
    with_registry(|registry| registry.allocate_root_frame(domain))
}

/// 把已登记根及其全部页表帧的所有权转给 `domain`。
pub fn adopt_table_root(frame: u64, domain: u32) -> Result<(), FrameError> {
    with_registry(|registry| registry.adopt_table_root(frame, domain))
}

/// 某一能力空间当前占用的页表帧数。
pub fn table_frames_for_space(domain: u32) -> Result<usize, FrameError> {
    with_registry(|registry| Ok(registry.table_frames_in_space(domain)))
}

/// 关闭某 Segment 的归属标签（帧须已全部归还）。
pub fn close_segment(id: u32) -> Result<(), FrameError> {
    with_registry(|registry| registry.close_segment(id))
}

/// 归还某 Segment 的一帧（销毁或回收路径）。
pub fn release_frame(id: u32, frame: u64) -> Result<(), FrameError> {
    with_registry(|registry| registry.release_frame(id, frame))
}

pub fn release_segment_frames(id: u32) -> Result<(), FrameError> {
    with_registry(|registry| registry.release_segment_frames(id))
}

/// 归还一帧保留页表帧（空表结点回收路径）。
pub fn release_table_frame(frame: u64) -> Result<(), FrameError> {
    with_registry(|registry| registry.release_table_frame(frame))
}

/// 当前空闲帧数（`memseg_create` 的容量前置校验）。
pub fn free_frames() -> Result<usize, FrameError> {
    with_registry(|registry| Ok(registry.free_frames()))
}

/// 仍保留给特权路径（页表帧）的紧急帧数。
pub fn reserved_frames() -> Result<usize, FrameError> {
    with_registry(|registry| Ok(registry.reserved_frames()))
}

/// P6（7.1-R，仅 `r1-p6-probe` 专用镜像编译）：数据帧分配注入计数与自动复位。
#[cfg(feature = "r1-p6-probe")]
static TEST_ALLOC_FAIL_NTH: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
#[cfg(feature = "r1-p6-probe")]
static TEST_ALLOC_COUNT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// 第 `nth` 次 `allocate_for_segment` 调用失败（`NoFrame`）后自动复位；0 表示关闭。
#[cfg(feature = "r1-p6-probe")]
pub fn set_test_alloc_fail(nth: usize) {
    TEST_ALLOC_COUNT.store(0, core::sync::atomic::Ordering::SeqCst);
    TEST_ALLOC_FAIL_NTH.store(nth, core::sync::atomic::Ordering::SeqCst);
}

#[cfg(feature = "r1-p6-probe")]
pub fn clear_test_alloc_fail() {
    TEST_ALLOC_FAIL_NTH.store(0, core::sync::atomic::Ordering::SeqCst);
    TEST_ALLOC_COUNT.store(0, core::sync::atomic::Ordering::SeqCst);
}

/// P6 只读快照：当前保留阈值、owner 条目数、页表帧条目数。
#[cfg(feature = "r1-p6-probe")]
pub fn reserve_limit() -> Result<usize, FrameError> {
    with_registry(|registry| Ok(registry.reserve))
}

#[cfg(feature = "r1-p6-probe")]
pub fn owner_entries() -> Result<usize, FrameError> {
    with_registry(|registry| Ok(registry.owner_count))
}

#[cfg(feature = "r1-p6-probe")]
pub fn table_frame_entries() -> Result<usize, FrameError> {
    with_registry(|registry| Ok(registry.table_count))
}

/// 逐帧归属查询。
pub fn owner_of(frame: u64) -> Result<FrameOwner, FrameError> {
    with_registry(|registry| Ok(registry.owner_of(frame)))
}

/// W6 不交性判定（owner 列表与页表帧两两不交，且均不与 image 向量相交）。
pub fn check_disjoint() -> Result<(), FrameError> {
    with_registry(|registry| registry.check_disjoint())
}

/// SPEC-068：image 帧向量长度。
pub fn image_frame_count() -> Result<usize, FrameError> {
    with_registry(|registry| Ok(registry.image_frame_count()))
}

/// SPEC-068：image 帧向量的第 `index` 项（`bootstrap::SegmentFrames::Image` 的逐帧委托）。
pub fn image_frame_at(index: usize) -> Result<u64, FrameError> {
    with_registry(|registry| registry.image_frame_at(index).ok_or(FrameError::NoFrame))
}

/// 观察全局注册表的守恒状态（见证事件用）。
pub fn witness() -> Result<FrameWitness, FrameError> {
    with_registry(|registry| Ok(registry.witness()))
}

/// Guest-only allocation pressure; every reservation stays unlinked, so no
/// TLB retirement ticket is needed before returning these frames.
#[cfg(feature = "shootdown-probe")]
pub fn probe_table_quota(space: u32, other_space: u32) -> Result<u32, &'static str> {
    with_registry(|registry| {
        if space == other_space || space == 0 || other_space == 0 {
            return Err(FrameError::ConservationViolation);
        }
        let before = registry.witness();
        let roots_before = registry.root_used;
        let count = MAX_TABLE_FRAMES_PER_SPACE - registry.table_frames_in_space(space);
        if count == 0 {
            return Err(FrameError::ConservationViolation);
        }
        let mut frames = [0; MAX_TABLE_FRAMES_PER_SPACE];
        let root = registry.allocate_root_frame(space)?;
        frames[0] = root;
        for frame in &mut frames[1..count] {
            *frame = registry.allocate_table_frame_for(root)?;
        }
        if registry.allocate_table_frame_for(root) != Err(FrameError::CapacityExceeded) {
            return Err(FrameError::ConservationViolation);
        }
        let other = registry.allocate_root_frame(other_space)?;
        registry.release_table_frame(other)?;
        let last = count - 1;
        registry.release_table_frame(frames[last])?;
        frames[last] = if last == 0 {
            registry.allocate_root_frame(space)?
        } else {
            registry.allocate_table_frame_for(root)?
        };
        for frame in frames[..count].iter().rev() {
            registry.release_table_frame(*frame)?;
        }
        if registry.witness() != before || registry.root_used != roots_before {
            return Err(FrameError::ConservationViolation);
        }
        Ok(1)
    })
    .map_err(|_| "table-quota")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bootloader_api::info::{MemoryRegion, MemoryRegionKind};

    #[test]
    fn table_quota_rolls_back_partial_mapping_and_reconciles_after_unmap() {
        use crate::test_support::{Page, PagePool};
        use crate::vspace;
        use std::cell::RefCell;
        let count = MAX_TABLE_FRAMES + 4;
        let pages: Vec<Page> = (0..count).map(|_| Page::zeroed()).collect();
        let start = pages[0].addr();
        let mut image = PagePool::new();
        let image = image.alloc().unwrap();
        let regions = [MemoryRegion {
            start,
            end: start + count as u64 * 4096,
            kind: MemoryRegionKind::Usable,
        }];
        let inventory = FrameInventory {
            usable_frames: count,
            image_frames: 1,
            free_frames: count,
            usable_regions: 1,
            kernel_phys_start: image,
            kernel_phys_end: image + 4096,
        };
        let alloc = FreeFrameAllocator::from_regions(&regions, image, image + 4096).unwrap();
        let registry = RefCell::new(FrameRegistry::new(&inventory, alloc).unwrap());
        let root = registry.borrow_mut().allocate_root_frame(2).unwrap();
        let fillers: Vec<_> = (1..MAX_TABLE_FRAMES_PER_SPACE - 1)
            .map(|_| {
                registry
                    .borrow_mut()
                    .allocate_table_frame_for(root)
                    .unwrap()
            })
            .collect();
        let before = registry.borrow().witness();
        let map_page = |root| {
            vspace::map_4k(
                root,
                vspace::VSPACE_VA,
                |p| p,
                || registry.borrow_mut().allocate_table_frame_for(root).ok(),
                image,
                false,
                true,
                |frame| registry.borrow_mut().release_table_frame(frame).unwrap(),
            )
        };
        // One slot remains in domain 2, but a fresh path needs three: no PTE
        // or frame ownership change survives the partially allocated batch.
        assert_eq!(map_page(root), Err(vspace::VspaceError::NoFrame));
        assert_eq!(registry.borrow().witness(), before);
        assert!(vspace::leaf_phys_or_none(root, vspace::VSPACE_VA, |p| p).is_none());
        let other = registry.borrow_mut().allocate_root_frame(3).unwrap();
        map_page(other).unwrap();
        assert_eq!(registry.borrow().table_frames_in_space(3), 4);
        for frame in fillers {
            registry.borrow_mut().release_table_frame(frame).unwrap();
        }
        map_page(root).unwrap();
        for (root, space) in [(root, 2), (other, 3)] {
            vspace::unmap_4k(
                root,
                vspace::VSPACE_VA,
                |p| p,
                |frame| {
                    registry.borrow_mut().release_table_frame(frame).unwrap();
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(registry.borrow().table_frames_in_space(space), 1);
            registry.borrow_mut().release_table_frame(root).unwrap();
            assert_eq!(registry.borrow().table_frames_in_space(space), 0);
        }
        assert_eq!(registry.borrow().witness().free, count as u64);
        assert!(registry.borrow().check_conservation().is_ok());
        assert!(registry.borrow().check_disjoint().is_ok());
    }

    /// 两块 Usable（共 6 帧）+ 镜像 2 帧：universe = 8。
    fn regions() -> [MemoryRegion; 3] {
        [
            MemoryRegion {
                start: 0x10_0000,
                end: 0x10_3000,
                kind: MemoryRegionKind::Usable,
            },
            MemoryRegion {
                start: 0x20_0000,
                end: 0x20_3000,
                kind: MemoryRegionKind::Usable,
            },
            MemoryRegion {
                start: 0x30_0000,
                end: 0x30_1000,
                kind: MemoryRegionKind::Usable,
            },
        ]
    }

    fn registry() -> FrameRegistry {
        let regions = regions();
        let inventory = FrameInventory {
            usable_frames: 7,
            image_frames: 2,
            free_frames: 7,
            usable_regions: 3,
            kernel_phys_start: 0x40_0000,
            kernel_phys_end: 0x40_2000,
        };
        let alloc = FreeFrameAllocator::from_regions(&regions, 0x40_0000, 0x40_2000).unwrap();
        FrameRegistry::new(&inventory, alloc).unwrap()
    }

    #[test]
    fn universe_includes_image_and_starts_conserved() {
        let registry = registry();
        assert_eq!(registry.witness().universe, 9);
        assert_eq!(registry.witness().free, 7);
        assert_eq!(registry.witness().image_frames, 2);
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn segment_and_table_allocations_stay_conserved() {
        let mut registry = registry();
        // image Segment 持有 2 帧。
        registry.open_segment(1, Pool::Cpu).unwrap();
        // bring-up Segment 取 3 帧。
        registry.open_segment(2, Pool::Cpu).unwrap();
        for _ in 0..3 {
            registry.allocate_for_segment(2).unwrap();
        }
        // 自建页表 2 帧。
        registry.allocate_table_frame().unwrap();
        registry.allocate_table_frame().unwrap();

        let witness = registry.witness();
        assert_eq!(witness.free, 2);
        // image Segment 的 2 帧计入 image_frames 类，不重复计入 segment_frames。
        assert_eq!(witness.segment_frames, 3);
        assert_eq!(witness.image_frames, 2);
        assert_eq!(witness.table_frames, 2);
        assert!(witness.conserved);
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn untagged_free_frame_loss_breaks_conservation() {
        let mut registry = registry();
        registry.open_segment(1, Pool::Cpu).unwrap();
        // 绕过标签入口直接取帧：free 减少但没有任何归属计数增加。
        registry.alloc.allocate().unwrap();
        assert_eq!(
            registry.check_conservation(),
            Err(FrameError::ConservationViolation)
        );
        assert!(!registry.witness().conserved);
    }

    #[test]
    fn unknown_segment_is_rejected() {
        let mut registry = registry();
        assert_eq!(
            registry.allocate_for_segment(99),
            Err(FrameError::UnknownSegment)
        );
    }

    #[test]
    fn duplicate_segment_id_is_rejected() {
        let mut registry = registry();
        registry.open_segment(1, Pool::Cpu).unwrap();
        assert_eq!(
            registry.open_segment(1, Pool::Cpu),
            Err(FrameError::UnknownSegment)
        );
    }

    #[test]
    fn table_frame_capacity_is_enforced() {
        // 构造一个帧数 ≥ MAX_TABLE_FRAMES 的 universe，验证容量上限先于取帧耗尽触发。
        let regions = [MemoryRegion {
            start: 0x10_0000,
            end: 0x10_0000 + 0x1000 * MAX_TABLE_FRAMES as u64,
            kind: MemoryRegionKind::Usable,
        }];
        let inventory = FrameInventory {
            usable_frames: MAX_TABLE_FRAMES,
            image_frames: 1,
            free_frames: MAX_TABLE_FRAMES,
            usable_regions: 1,
            kernel_phys_start: 0x40_0000,
            kernel_phys_end: 0x40_1000,
        };
        let alloc = FreeFrameAllocator::from_regions(&regions, 0x40_0000, 0x40_1000).unwrap();
        let mut registry = FrameRegistry::new(&inventory, alloc).unwrap();
        for _ in 0..MAX_TABLE_FRAMES {
            registry.allocate_table_frame().unwrap();
        }
        assert_eq!(
            registry.allocate_table_frame(),
            Err(FrameError::CapacityExceeded)
        );
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn all_live_frames_can_be_returned_without_filling_the_recycle_pool() {
        let count = MAX_FRAME_OWNERS + MAX_TABLE_FRAMES;
        let regions = [MemoryRegion {
            start: 0x10_0000,
            end: 0x10_0000 + count as u64 * crate::mem::FRAME_SIZE,
            kind: MemoryRegionKind::Usable,
        }];
        let inventory = FrameInventory {
            usable_frames: count,
            image_frames: 1,
            free_frames: count,
            usable_regions: 1,
            kernel_phys_start: 0x1000_0000,
            kernel_phys_end: 0x1000_1000,
        };
        let alloc = FreeFrameAllocator::from_regions(&regions, 0x1000_0000, 0x1000_1000).unwrap();
        let mut registry = FrameRegistry::new(&inventory, alloc).unwrap();
        registry.open_segment(1, Pool::Cpu).unwrap();
        let mut data = [0; MAX_FRAME_OWNERS];
        let mut tables = [0; MAX_TABLE_FRAMES];
        for frame in &mut data {
            *frame = registry.allocate_for_segment(1).unwrap();
        }
        for frame in &mut tables {
            *frame = registry.allocate_table_frame().unwrap();
        }
        assert_eq!(
            registry.allocate_for_segment(1),
            Err(FrameError::CapacityExceeded)
        );
        assert_eq!(
            registry.allocate_table_frame(),
            Err(FrameError::CapacityExceeded)
        );
        for frame in data {
            registry.release_frame(1, frame).unwrap();
        }
        for frame in tables {
            registry.release_table_frame(frame).unwrap();
        }
        assert_eq!(registry.alloc.remaining(), count);
        assert!(registry.check_conservation().is_ok());
        // The enlarged recycle stack must return every frame exactly once too.
        let recycled: std::collections::BTreeSet<_> = (0..count)
            .map(|_| registry.alloc.allocate().unwrap())
            .collect();
        assert_eq!(recycled.len(), count);
        assert_eq!(
            registry.alloc.allocate(),
            Err(crate::mem::AllocatorError::NoFrame)
        );
    }

    #[test]
    fn rejected_release_preserves_frame_ownership() {
        let mut registry = registry();
        registry.open_segment(1, Pool::Cpu).unwrap();
        registry.allocate_for_segment(1).unwrap();
        registry.set_owner(0, Some((0xdead_0000, 1)));
        let before = registry;
        assert_eq!(
            registry.release_frame(1, 0xdead_0000),
            Err(FrameError::NotOwned)
        );
        assert!(registry == before);

        registry.allocate_table_frame().unwrap();
        registry.table_frames[0] = 0xdead_1000;
        let before = registry;
        assert_eq!(
            registry.release_table_frame(0xdead_1000),
            Err(FrameError::NotOwned)
        );
        assert!(registry == before);
    }

    #[test]
    fn allocator_exhaustion_is_reported() {
        let mut registry = registry();
        registry.open_segment(1, Pool::Cpu).unwrap();
        for _ in 0..7 {
            registry.allocate_for_segment(1).unwrap();
        }
        assert_eq!(registry.allocate_for_segment(1), Err(FrameError::NoFrame));
        assert!(registry.check_conservation().is_ok());
    }

    #[cfg(feature = "r1-p6-probe")]
    #[test]
    fn cow_marker_moves_with_owner_and_expires_on_segment_release() {
        let mut r = registry();
        r.open_segment(1, Pool::Cpu).unwrap();
        r.open_segment(2, Pool::Cpu).unwrap();
        let first = r.allocate_for_segment(1).unwrap();
        let frame = r.allocate_data(2, true).unwrap();
        let slice = r.owner_slice.unwrap();
        r.release_frame(1, first).unwrap();
        assert!(OWNER_ARENA.get(slice, 0).unwrap().cow);
        r.release_segment_frames(2).unwrap();
        assert_eq!(r.owner_of(frame), FrameOwner::Free);
        r.allocate_for_segment(1).unwrap();
        assert!(!OWNER_ARENA.get(slice, 0).unwrap().cow);
        assert!(r.witness().conserved);
    }

    #[test]
    fn owner_query_release_and_disjointness_hold() {
        let mut registry = registry();
        registry.open_segment(1, Pool::Cpu).unwrap();
        registry.open_segment(2, Pool::Cpu).unwrap();
        let a = registry.allocate_for_segment(1).unwrap();
        let b = registry.allocate_for_segment(2).unwrap();
        let table = registry.allocate_table_frame().unwrap();
        assert_eq!(registry.owner_of(a), FrameOwner::Segment(1));
        assert_eq!(registry.owner_of(b), FrameOwner::Segment(2));
        assert_eq!(registry.owner_of(table), FrameOwner::Table);
        assert_eq!(registry.owner_of(0x40_0000), FrameOwner::Image);
        assert!(registry.check_disjoint().is_ok());

        // 归还后重算守恒与归属；同一帧不会被计两次。
        registry.release_frame(1, a).unwrap();
        assert_eq!(registry.owner_of(a), FrameOwner::Free);
        registry.release_table_frame(table).unwrap();
        assert_eq!(registry.owner_of(table), FrameOwner::Free);
        assert!(registry.check_disjoint().is_ok());
        assert!(registry.check_conservation().is_ok());
        assert!(registry.witness().disjoint);

        // 构造外错误：同一帧被两个 Segment 认领 → 不交性判定可检出。
        let index = registry.owner_count;
        registry.set_owner(index, Some((b, 1)));
        registry.owner_count += 1;
        assert_eq!(registry.check_disjoint(), Err(FrameError::Overlap));
        assert!(!registry.witness().disjoint);
    }

    #[test]
    fn segment_destruction_reclaims_initial_and_later_copy_frames_only() {
        let mut registry = registry();
        registry.open_segment(1, Pool::Cpu).unwrap();
        registry.open_segment(2, Pool::Cpu).unwrap();
        let initial = registry.allocate_for_segment(1).unwrap();
        let other = registry.allocate_for_segment(2).unwrap();
        let copied = registry.allocate_for_segment(1).unwrap();
        let other2 = registry.allocate_for_segment(2).unwrap();
        let copied2 = registry.allocate_for_segment(1).unwrap();
        registry.release_segment_frames(1).unwrap();
        assert_eq!(registry.owner_of(initial), FrameOwner::Free);
        assert_eq!(registry.owner_of(copied), FrameOwner::Free);
        assert_eq!(registry.owner_of(copied2), FrameOwner::Free);
        assert_eq!(registry.owner_of(other), FrameOwner::Segment(2));
        assert_eq!(registry.owner_of(other2), FrameOwner::Segment(2));
        assert!(registry.check_disjoint().is_ok());
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn releasing_a_frame_that_is_not_owned_is_rejected() {
        let mut registry = registry();
        registry.open_segment(1, Pool::Cpu).unwrap();
        let frame = registry.allocate_for_segment(1).unwrap();
        assert_eq!(
            registry.release_frame(1, frame + 0x1000),
            Err(FrameError::NotOwned)
        );
        assert_eq!(
            registry.release_table_frame(frame),
            Err(FrameError::NotOwned)
        );
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn inventory_mismatch_is_rejected() {
        let regions = regions();
        let inventory = FrameInventory {
            usable_frames: 7,
            image_frames: 2,
            free_frames: 6,
            usable_regions: 3,
            kernel_phys_start: 0x40_0000,
            kernel_phys_end: 0x40_2000,
        };
        let alloc = FreeFrameAllocator::from_regions(&regions, 0x40_0000, 0x40_2000).unwrap();
        assert_eq!(
            FrameRegistry::new(&inventory, alloc),
            Err(FrameError::UniverseMismatch)
        );
    }

    /// SPEC-068：image 帧是**真实逐帧向量**，逐帧归属查询与不交性判定都覆盖它。
    #[test]
    fn image_frames_are_materialized_as_a_real_vector() {
        let registry = registry();
        // 向量逐项等于 `[kernel_phys_start, kernel_phys_end)` 的逐帧枚举。
        assert_eq!(registry.image_frame_count(), 2);
        assert_eq!(registry.image_frame_at(0), Some(0x40_0000));
        assert_eq!(registry.image_frame_at(1), Some(0x40_1000));
        // 越界即 `None`（区间表达下无法区分"越界"与"区间外"）。
        assert_eq!(registry.image_frame_at(2), None);
        for index in 0..registry.image_frame_count() {
            let frame = registry.image_frame_at(index).unwrap();
            assert_eq!(registry.owner_of(frame), FrameOwner::Image);
        }
        // 区间端点（`kernel_phys_end`）不属于 image——逐帧向量与区间语义一致的边界证据。
        assert_eq!(registry.owner_of(0x40_2000), FrameOwner::Free);
        assert!(registry.check_disjoint().is_ok());
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn external_image_vectors_are_isolated_and_invalid_reinit_preserves_bytes() {
        let mut first = registry();
        let second = registry();
        let original: Vec<_> = (0..second.image_frame_count())
            .map(|i| second.image_frame_at(i).unwrap())
            .collect();
        let region = first.owner_slice.unwrap().region();
        super::IMAGE_VECTORS.with_mut(|vectors| vectors[region][0] = 0xdead_0000);
        assert_eq!(first.image_frame_at(0), Some(0xdead_0000));
        for (i, frame) in original.into_iter().enumerate() {
            assert_eq!(second.image_frame_at(i), Some(frame));
        }
        let inventory = FrameInventory {
            usable_frames: 7,
            image_frames: MAX_IMAGE_FRAMES + 1,
            free_frames: 7,
            usable_regions: 3,
            kernel_phys_start: 0x40_0000,
            kernel_phys_end: 0x40_2000,
        };
        let alloc = FreeFrameAllocator::from_regions(&regions(), 0x40_0000, 0x40_2000).unwrap();
        assert_eq!(
            first.init_at(&inventory, alloc),
            Err(FrameError::CapacityExceeded)
        );
        assert_eq!(first.image_frame_at(0), Some(0xdead_0000));
        assert!(second.check_disjoint().is_ok());
    }

    /// SPEC-068：向量自身重复必须被不交性判定检出（区间表达下这一反例不可表达）。
    #[test]
    fn image_vector_self_overlap_is_detected() {
        let registry = registry();
        assert!(registry.check_disjoint().is_ok());
        // 构造外错误：把第 1 项改写成第 0 项 → 同一帧在 image 向量内出现两次。
        let region = registry.owner_slice.unwrap().region();
        super::IMAGE_VECTORS.with_mut(|vectors| vectors[region][1] = vectors[region][0]);
        assert_eq!(registry.check_disjoint(), Err(FrameError::Overlap));
        assert!(!registry.witness().disjoint);
        // 守恒只看计数，故不受影响——不交性与守恒是两条独立判据。
        assert!(registry.check_conservation().is_ok());
    }

    /// SPEC-068：image 向量容量上限先于任何取帧触发，且失败不改动注册表。
    #[test]
    fn image_vector_capacity_is_enforced() {
        let regions = regions();
        let alloc = FreeFrameAllocator::from_regions(&regions, 0x40_0000, 0x40_2000).unwrap();
        let inventory = FrameInventory {
            usable_frames: 7,
            image_frames: MAX_IMAGE_FRAMES + 1,
            free_frames: 7,
            usable_regions: 3,
            kernel_phys_start: 0x40_0000,
            kernel_phys_end: 0x40_0000 + (MAX_IMAGE_FRAMES as u64 + 1) * crate::mem::FRAME_SIZE,
        };
        assert_eq!(
            FrameRegistry::new(&inventory, alloc),
            Err(FrameError::CapacityExceeded)
        );
    }

    /// SPEC-068：`init_at` 的失败前置须在**任何字段写入之前**——否则 `install` 会留下
    /// 半个注册表（`INSTALLED` 未置位但内容已被改写）。
    #[test]
    fn init_at_failure_leaves_the_registry_untouched() {
        let mut registry = registry();
        let before = registry.witness();
        let regions = regions();
        let alloc = FreeFrameAllocator::from_regions(&regions, 0x40_0000, 0x40_2000).unwrap();
        let bad = FrameInventory {
            usable_frames: 7,
            image_frames: 0,
            free_frames: 7,
            usable_regions: 3,
            kernel_phys_start: 0x40_0000,
            kernel_phys_end: 0x40_2000,
        };
        assert_eq!(
            registry.init_at(&bad, alloc),
            Err(FrameError::UniverseMismatch)
        );
        assert_eq!(registry.witness(), before);
    }

    fn registry_with_frames(usable: usize) -> FrameRegistry {
        let regions = [MemoryRegion {
            start: 0x10_0000,
            end: 0x10_0000 + usable as u64 * crate::mem::FRAME_SIZE,
            kind: MemoryRegionKind::Usable,
        }];
        let inventory = FrameInventory {
            usable_frames: usable,
            image_frames: 1,
            free_frames: usable,
            usable_regions: 1,
            kernel_phys_start: 0x1000_0000,
            kernel_phys_end: 0x1000_1000,
        };
        let alloc = FreeFrameAllocator::from_regions(&regions, 0x1000_0000, 0x1000_1000).unwrap();
        FrameRegistry::new(&inventory, alloc).unwrap()
    }

    #[test]
    fn table_frame_space_quota_stops_one_domain_before_global_exhaustion() {
        let mut registry = registry_with_frames(MAX_TABLE_FRAMES);
        let root_a = registry.allocate_root_frame(1).unwrap();
        for _ in 1..MAX_TABLE_FRAMES_PER_SPACE {
            registry.allocate_table_frame_for(root_a).unwrap();
        }
        assert_eq!(
            registry.table_frames_in_space(1),
            MAX_TABLE_FRAMES_PER_SPACE
        );
        assert_eq!(
            registry.allocate_table_frame_for(root_a),
            Err(FrameError::CapacityExceeded)
        );
        // 全局仍有空帧：另一域可继续分配。
        let root_b = registry.allocate_root_frame(2).unwrap();
        registry.allocate_table_frame_for(root_b).unwrap();
        assert_eq!(registry.table_frames_in_space(2), 2);
        assert!(registry.witness().free > 0);
        // 域 2 用满后，把域 1 的整根转入会超限：拒绝且归属不变。
        for _ in 2..MAX_TABLE_FRAMES_PER_SPACE {
            registry.allocate_table_frame_for(root_b).unwrap();
        }
        assert_eq!(
            registry.adopt_table_root(root_a, 2),
            Err(FrameError::CapacityExceeded)
        );
        assert_eq!(
            registry.table_frames_in_space(1),
            MAX_TABLE_FRAMES_PER_SPACE
        );
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn kernel_unattributed_table_frames_are_not_space_capped() {
        let mut registry = registry_with_frames(MAX_TABLE_FRAMES);
        for _ in 0..200 {
            registry.allocate_table_frame().unwrap();
        }
        assert_eq!(registry.table_frames_in_space(KERNEL_DOMAIN), 0);
        assert!(
            registry.allocate_table_frame().is_ok(),
            "内核域只受全局上限"
        );
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn root_adoption_moves_attribution_and_release_reclaims_the_slot() {
        let mut registry = registry_with_frames(MAX_TABLE_FRAMES);
        let root = registry.allocate_root_frame(1).unwrap();
        let first = registry.allocate_table_frame_for(root).unwrap();
        let second = registry.allocate_table_frame_for(root).unwrap();
        assert_eq!(registry.table_frames_in_space(1), 3);

        registry.adopt_table_root(root, 2).unwrap();
        assert_eq!(registry.table_frames_in_space(1), 0);
        assert_eq!(registry.table_frames_in_space(2), 3);

        registry.release_table_frame(first).unwrap();
        assert_eq!(registry.table_frames_in_space(2), 2);
        // 根先于子表释放：残留子表脱离归属（记内核域），不误计新根。
        registry.release_table_frame(root).unwrap();
        assert_eq!(registry.table_frames_in_space(2), 0);
        let reused = registry.allocate_root_frame(3).unwrap();
        assert_eq!(registry.table_frames_in_space(3), 1);
        registry.release_table_frame(reused).unwrap();
        registry.release_table_frame(second).unwrap();
        assert!(registry.check_conservation().is_ok());
    }

    /// SPEC-068：注册表按值大小上界。image 向量把注册表推到 ~27 KiB；再增长就必须
    /// 先评估 boot 早期栈帧（`install` 已改就地构造，但 `FrameRegistry::new` 仍按值返回，
    /// host 单测与未来调用点都受此约束）。
    #[test]
    fn registry_stays_within_the_value_size_budget() {
        println!(
            "FrameRegistry={} B; FreeFrameAllocator={} B",
            core::mem::size_of::<FrameRegistry>(),
            core::mem::size_of::<FreeFrameAllocator>()
        );
        assert!(
            core::mem::size_of::<FrameRegistry>() <= 32 * 1024,
            "FrameRegistry 按值大小 {} B 超出 32 KiB 预算",
            core::mem::size_of::<FrameRegistry>()
        );
    }

    #[test]
    fn reserve_rule_preserves_tiny_universes_and_scales_for_real_ones() {
        // 既有 7 帧宿主夹具与 127 帧以下宇宙不启用保留（恰好用满语义不变）。
        assert_eq!(super::emergency_reserve_for(0), 0);
        assert_eq!(super::emergency_reserve_for(7), 0);
        assert_eq!(super::emergency_reserve_for(127), 0);
        // 可用帧 >= 8 * EMERGENCY_FRAMES 时保留上限。
        assert_eq!(super::emergency_reserve_for(128), EMERGENCY_FRAMES);
        assert_eq!(
            super::emergency_reserve_for(MAX_TABLE_FRAMES),
            EMERGENCY_FRAMES
        );
        assert_eq!(
            super::emergency_reserve_for(MAX_FRAME_OWNERS + MAX_TABLE_FRAMES),
            EMERGENCY_FRAMES
        );
    }

    #[test]
    fn segment_allocation_stops_before_the_emergency_reserve_and_tables_may_use_it() {
        let usable = 10 * EMERGENCY_FRAMES; // 160：保留 16，普通可分配 144
        let mut registry = registry_with_frames(usable);
        assert_eq!(registry.reserved_frames(), EMERGENCY_FRAMES);
        registry.open_segment(2, Pool::Cpu).unwrap();
        let normal = usable - EMERGENCY_FRAMES;
        let mut frames = Vec::new();
        for _ in 0..normal {
            frames.push(registry.allocate_for_segment(2).unwrap());
        }
        let before = registry.witness();
        assert_eq!(registry.reserved_frames(), EMERGENCY_FRAMES);
        // 主数据帧分配到保留边界即拒绝，且不改变任何计数。
        assert_eq!(registry.allocate_for_segment(2), Err(FrameError::NoFrame));
        assert_eq!(registry.witness(), before);
        // 特权页表帧可从保留量取用；用尽保留后同样返回 NoFrame。
        let mut tables = Vec::new();
        for _ in 0..EMERGENCY_FRAMES {
            tables.push(registry.allocate_table_frame().unwrap());
        }
        assert_eq!(registry.reserved_frames(), 0);
        assert_eq!(registry.allocate_table_frame(), Err(FrameError::NoFrame));
        assert!(registry.check_conservation().is_ok());
        assert!(registry.check_disjoint().is_ok());
        // 归还全部页表帧后剩余恰等于保留阈值：普通数据帧仍被拒绝。
        for frame in tables {
            registry.release_table_frame(frame).unwrap();
        }
        assert_eq!(registry.reserved_frames(), EMERGENCY_FRAMES);
        assert_eq!(registry.allocate_for_segment(2), Err(FrameError::NoFrame));
        // 再归还一帧数据后余额超过保留阈值：普通分配恢复该额度（回收再取）。
        let released = frames.pop().unwrap();
        registry.release_frame(2, released).unwrap();
        assert_eq!(registry.reserved_frames(), EMERGENCY_FRAMES);
        assert_eq!(registry.allocate_for_segment(2), Ok(released));
        frames.push(released);
        // 全量归还不分配：数据帧回到初始余额。
        for frame in frames {
            registry.release_frame(2, frame).unwrap();
        }
        assert_eq!(registry.free_frames(), usable);
        assert_eq!(registry.reserved_frames(), EMERGENCY_FRAMES);
        assert_eq!(registry.witness().free, usable as u64);
        assert!(registry.check_conservation().is_ok());
    }

    #[test]
    fn reserve_never_bypasses_per_space_table_quota() {
        let mut registry = registry_with_frames(MAX_TABLE_FRAMES);
        let root_a = registry.allocate_root_frame(1).unwrap();
        for _ in 1..MAX_TABLE_FRAMES_PER_SPACE {
            registry.allocate_table_frame_for(root_a).unwrap();
        }
        // 域 1 恰满 128：保留仍在，但域配额优先拒绝。
        assert!(registry.reserved_frames() > 0);
        assert_eq!(
            registry.allocate_table_frame_for(root_a),
            Err(FrameError::CapacityExceeded)
        );
        // 另一域仍可从正常帧/保留帧取得自己的配额。
        let root_b = registry.allocate_root_frame(2).unwrap();
        registry.allocate_table_frame_for(root_b).unwrap();
        assert!(registry.check_conservation().is_ok());
        assert!(registry.check_disjoint().is_ok());
    }

    #[test]
    fn small_capacity_incremental_failure_keeps_balance_across_recycle_rounds() {
        // 160 帧可用（保留 16）：逐次推进到 NoFrame；释放一帧再试，连续三轮。
        let usable = 160;
        let mut registry = registry_with_frames(usable);
        registry.open_segment(2, Pool::Cpu).unwrap();
        for round in 0..3 {
            let mut held = Vec::new();
            // 逐次推进到边界：每轮都从当前余额走到 NoFrame。
            while let Ok(frame) = registry.allocate_for_segment(2) {
                held.push(frame);
                assert!(registry.check_conservation().is_ok());
            }
            let exhausted = registry.witness();
            assert!(registry.check_conservation().is_ok());
            assert!(registry.check_disjoint().is_ok());
            assert_eq!(
                registry.allocate_for_segment(2),
                Err(FrameError::NoFrame),
                "round {round} repeat failure must not change state"
            );
            assert_eq!(registry.witness(), exhausted);
            // 释放一帧：下一次取帧得到同一帧，余额恢复到失败前。
            let released = held.pop().unwrap();
            registry.release_frame(2, released).unwrap();
            assert_eq!(registry.allocate_for_segment(2), Ok(released));
            held.push(released);
            assert_eq!(held.len() + EMERGENCY_FRAMES, usable);
            // 再重复一次释放/重取（回收后再增长），然后全部归还。
            let released = held.pop().unwrap();
            registry.release_frame(2, released).unwrap();
            assert_eq!(registry.allocate_for_segment(2), Ok(released));
            held.push(released);
            for frame in held {
                registry.release_frame(2, frame).unwrap();
            }
            assert_eq!(registry.free_frames(), usable);
            assert_eq!(registry.reserved_frames(), EMERGENCY_FRAMES);
        }
        assert!(registry.check_conservation().is_ok());
        assert!(registry.check_disjoint().is_ok());
    }

    #[test]
    fn metadata_capacity_and_physical_exhaustion_are_distinct_rejections() {
        // 元数据容量：宇宙恰好 MAX_FRAME_OWNERS + 保留 + 余量，取帧先撞 owner 表。
        let mut registry = registry_with_frames(MAX_FRAME_OWNERS + 4 * EMERGENCY_FRAMES);
        registry.open_segment(1, Pool::Cpu).unwrap();
        registry.open_segment(2, Pool::Cpu).unwrap();
        let mut owned = Vec::new();
        for _ in 0..MAX_FRAME_OWNERS {
            owned.push(registry.allocate_for_segment(1).unwrap());
        }
        let before = registry.witness();
        // 元数据耗尽：拒绝为 CapacityExceeded，即使物理空闲帧充足。
        assert_eq!(
            registry.allocate_for_segment(1),
            Err(FrameError::CapacityExceeded)
        );
        assert_eq!(registry.witness(), before);
        assert!(registry.reserved_frames() > 0);
        // 释放一半后恢复；另开新段（同段标签回收无影响）继续取到物理边界。
        for frame in owned.drain(..MAX_FRAME_OWNERS / 2) {
            registry.release_frame(1, frame).unwrap();
        }
        // 另一段仍可分配（owner 表有空位）。
        let extra = registry.allocate_for_segment(2).unwrap();
        registry.release_frame(2, extra).unwrap();
        for frame in owned {
            registry.release_frame(1, frame).unwrap();
        }
        assert!(registry.check_conservation().is_ok());
        assert!(registry.check_disjoint().is_ok());
    }
}
