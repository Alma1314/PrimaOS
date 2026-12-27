---
id: report-stage7-1-r1-p0-capacity-inventory
kind: report
authority: scoped-capacity-review
status: prepared-for-review
lifecycle: current
updated: 2026-12-27
---

# 7.1-R R1 P0：内核固定容量与资源生命周期审计、设计评审与已采纳切片

## 结论与范围

本报告完成[内核资源管理计划](../plans/2026-12-25-kernel-resource-management.md)的 P0
（容量清单、依赖图、内存预算、候选方案对照、反例与采纳决策），并记录按评审结论在本片
实施的、仅落在本轨道 owned 文件中的切片证据：

- **P1 已实现**（`arch/x86_64/kernel/src/{frames,mem}.rs`）：物理帧紧急保留类
  （`EMERGENCY_FRAMES = 16`，普通数据帧不得低于保留阈值，特权页表帧可取用）、可用区间
  稀疏描述符与空洞零成本说明、失败原因分类说明与多组宿主反例（保留边界、配额优先、
  小容量逐次注入与回收再增长、元数据容量与物理耗尽区分、稀疏高地址跨区间）。
- **P2 已实现为隔离原型**（`arch/x86_64/kernel/src/arena.rs` 的 `PagedPool`）：分页
  类型化对象池，逻辑槽身份 `(index, generation)` 与存储位置 `(page, offset)` 分离，
  优先复用空槽、满时按页增长、空页在最后一个对象释放后归还；代次耗尽退役而非回绕；
  失败（容量/初始化）不留半初始化对象或预留。含 6 项宿主反例。**尚未接入默认分配路径**
  （见 P2/P3 接入条件）。
- **P4 计费规则已在本文冻结**；已实现部分为帧归属/页表帧域配额/紧急保留规则与测试；
  对象槽、外部向量槽、分页池计量的域扣费属于接入后的后续切片，规则与失败顺序在此先
  行确定。
- **P3 延后**：Segment 对象表与帧向量的位图迁移在共享 `bootstrap.rs` 中，需与 lead
  及 R2 协调后串行合入，并在同一候选上由 lead 串行重跑 W7 等 QEMU 验收。
- **P5 仅分析，不改历史语义**：计划要求在独立裁决前禁止覆盖或删除历史；本片保持
  `MAX_CAPABILITY_HISTORY=1280` 与 `MAX_AUDIT_EVENTS=16384` 语义不变，列出选项与限制。
- **P6 联合复核准备**（见文末）：列出在同一改造后候选上与 R2–R7 及 B–D 的联合复验
  项、命令入口与回退方式。

**证据范围**：仅宿主单元测试（`prima-x86_64-kernel --lib` 633 通过 / 1 忽略）、
owned 文件 `rustfmt` 与 diff 检查。**未运行** QEMU、`cargo xtask ...`、完整
`cargo test --workspace`、`cargo xtask lint/tcb`、`docs.py build/check` 或 Lean；
由 lead 串行执行。本报告不勾选阶段 7、7.1 或任何九轨/七项退出条件，不构成组织级独立
复核，不放宽任何预算、守卫或白名单，**不通过仅调大常量关闭 R1**。

另按 team-lead 补充口径纳入：[core-assurance 专项 04](../plans/2026-12-25-core-assurance.md)
的 MEM/OOM/压力表未覆盖项在本报告 §内存预算 与 §反例、缺口与暂停条件 登记；[Genode 借鉴提案](../specs/2026-12-25-genode-architecture-adoption.md)
只作为归属/重复计费与资源交易的反例与对照，**不新增 7.1 门槛或范围**；
W7 判据按"先成功创建 6 个 149 页压力段，再触发大映像部分分配失败并回滚"执行。

## 基线与输入

- 文档/证据基线：`fbcec8c`（lead 合并的 7.1-A 固定输入清单，父 `0fa3510`）；代码基线
  仍为 `0fa3510`。本片只改 owned 文件：
  `arch/x86_64/kernel/src/frames.rs`、`mem.rs`、`arena.rs`（外加本报告）；未改
  `bootstrap.rs`、`syscall.rs`、`Cargo.*`、xtask、阶段表、目录或其他成员 owned 文件。
- 开工与收尾 `git status --short`：共享工作树另有其他成员未完成改动（iommu.rs、sched.rs、
  smp_runtime.rs、prima-user、libos 等），本报告只对 owned 文件与聚焦宿主命令负责，
  不把共享树状态记作干净候选通过。
- 工具链：仓库固定 nightly（`rust-toolchain.toml`），`PATH` 前置
  `$HOME/.elan/bin:/usr/lib/llvm-18/bin`，宿主 x86_64 debug。
- 前序依据：[7-C 配额收口](2026-12-20-7c-quota-completion.md)（`MAX_FRAME_OWNERS`
  2048→2304 与 W7 记录）、[STAB-4f 段帧配额](2026-12-03-stab4f-segment-frames.md)、
  [S6-M2 大映像帧向量与有界预算](../specs/2026-10-31-stage6-exec-frame-capacity.md)、
  [7-G 退出门槛评估](2026-12-18-stage7-g-exit-readiness.md)、
  [7.1 联合回归计划](../plans/2026-12-21-stage7-1-consolidation.md)、
  [7.1 合并完成目标](../../authority/implementation-stages.md#合并后的完成目标)、
  [COSIR 原语规范](../../authority/cosir-primitives.md)、
  [Lean 映射](../../../lean/README.md)。

## 容量清单

每项按计划要求记录：定义与调用路径、计量单位、容量公式、内存位置、所有者、扣费点、
释放条件、锁顺序、拒绝结果、依赖契约、复现方法；"分类"区分硬件规模、并发峰值、
累计历史、安全配额。未实测的字段明确标为缺口。

### 分类总表

| 资源 | 首查位置 | 容量（当前值） | 分类 | 计量单位 | 首次耗尽/拒绝 | 典型失败点 |
|---|---|---|---|---|---|---|
| 可用物理区间描述符 | `mem.rs` `MAX_FREE_RANGES` | 128 个区间 | 硬件规模 | 区间 | 启动 `TooManyRanges` | 内存图碎片化固件 |
| 可回收帧栈 | `mem.rs` `MAX_RECYCLED_FRAMES` | `MAX_FRAME_OWNERS + MAX_TABLE_FRAMES` = 2560 | 并发峰值/元数据 | 帧 | `TooManyRanges`（释放失败） | 上界等于最大活动归属，理论不触发 |
| 物理空闲帧 | `mem.rs` `FreeFrameAllocator.remaining` | 启动 Usable 帧数（QEMU 约 2.9 万） | 硬件规模 | 4 KiB 帧 | `NoFrame` | 远晚于元数据容量（W7 在元数据处先失败） |
| 紧急保留帧（新） | `frames.rs` `EMERGENCY_FRAMES` | 16（`free/8 >= 16` 时启用） | 安全配额 | 帧 | 普通数据 `NoFrame` | 仅物理耗尽临近时生效 |
| 帧归属条目 | `frames.rs` `MAX_FRAME_OWNERS` / `OWNER_ARENA` | 2304 项 × 16 B | 并发峰值/元数据 | `(frame, seg_id)` | `CapacityExceeded` | **W7 首个限制点**（旧 2048 实测余 27377 物理帧） |
| image 帧向量 | `frames.rs` `MAX_IMAGE_FRAMES` / `IMAGE_VECTORS` | 2304 项 × 8 B | 硬件规模/镜像大小 | 帧 | `CapacityExceeded`（启动） | 镜像 > 9 MiB |
| 页表帧 | `frames.rs` `MAX_TABLE_FRAMES` | 256 | 并发峰值/元数据 | 帧 | `CapacityExceeded` | 大量独立根/映射 |
| 每域页表帧 | `frames.rs` `MAX_TABLE_FRAMES_PER_SPACE` | 128/域 | 安全配额 | 帧 | `CapacityExceeded` | 单域占满一半全局额度 |
| 页表根槽 | `frames.rs` `MAX_TABLE_ROOTS` | 64 | 并发峰值 | 根 | `CapacityExceeded` | 大量并发 VSpace 根 |
| Segment 对象槽 | `bootstrap.rs` `MAX_SEGMENT_OBJECTS` / `SEGMENT_ARENA` | 64（`<= u64::BITS` 编译断言） | 并发峰值/元数据 | 槽 | `CapacityExceeded` | 跨页增长需位图迁移（P3） |
| 私有 exec 段标记 | `bootstrap.rs` `private_exec_segments`、`EXEC_STAGED` | 各 64 位，按**槽下标**置位 | 并发峰值 | 位 | 编译期 `<=64` 拒绝 | 扩槽必须同步迁移两种掩码 |
| 普通段内联帧向量 | `bootstrap.rs` `SegmentFrames::Vector` | 149 帧（`MAX_SEGMENT_FRAMES`） | 安全配额/协议上限 | 帧 | `CapacityExceeded` | 公共 `memseg_create` 上限 |
| boot 服务映像帧向量 | `bootstrap.rs` `MAX_BOOT_SERVICE_FRAMES` | 1024（外部 arena 前缀） | 并发峰值/启动预算 | 帧 | `CapacityExceeded` | 仅内核创建的服务映像 |
| 私有 exec 帧向量 | `bootstrap.rs` `MAX_EXEC_IMAGE_FRAMES` | 640（外部 arena exec 池） | 安全配额 | 帧 | `CapacityExceeded` | 大于冻结 526+8 栈预算 |
| 外部帧向量元数据池 | `bootstrap.rs` `EXTERNAL_FRAME_ARENA` / `MAX_EXTERNAL_FRAMES` | 1024 + 2304 = 3328 槽 | 并发峰值/元数据 | 槽 | `CapacityExceeded` | 碎片：总空槽够但无连续 run/位图满 |
| 每域 Segment 帧配额 | `bootstrap.rs` `MAX_SEGMENT_FRAMES_PER_SPACE` | 1536/域 | 安全配额 | 帧 | `CapacityExceeded` | W7 要求高于 1420 |
| 每域映射页配额 | `bootstrap.rs` `MAX_MAPPED_PAGES_PER_SPACE` | 1536/域 | 安全配额 | vspace 条目 | `CapacityExceeded` | 大映像 + fork 子 |
| 逻辑 vspace 条目 | `bootstrap.rs` `MAX_VSPACE_ENTRIES` / `VSPACE_ARENA` | 2048 条 | 并发峰值/元数据 | 条目 | `CapacityExceeded` | exec/map 批量预检 |
| 延迟回收帧队列 | `sched.rs` `MAX_DEFERRED_FRAMES` | `1 + 3*2048 = 6145`/核 | 并发峰值 | 帧 | `DeferredQueueFull`/预检 `can_defer_frames` | 多核换根/teardown；shootdown 共享（R2） |
| exec 保留映射页 | `exec.rs` `MAX_RETAINED_PAGES`（`syscall.rs` 静态缓冲） | 128 页（`RetainedPage{entry,pte}`） | 并发峰值/协议上限 | 映射页 | `CapacityExceeded`（预检） | 单次 exec 跨镜像保留的匿名映射 |
| 能力槽 | `bootstrap.rs` `MAX_CAPABILITY_SLOTS` | 192（smp-stress 256） | 并发峰值/协议上限 | 槽 | `CapacityExceeded` | 槽保留区与内核根槽 |
| 每域能力/任务 | `bootstrap.rs` `MAX_CAPABILITIES_PER_SPACE`/`MAX_TASKS_PER_SPACE` | 64 / 8 | 安全配额 | 位置/任务 | `CapacityExceeded` | 单域隔离 |
| 能力历史 | `bootstrap.rs` `MAX_CAPABILITY_HISTORY` / `CAPABILITY_HISTORY_ARENA` | 1280 条（只追加） | 累计历史 | 记录 | `CapacityExceeded`（预检） | 反复重建 Store 耗尽（P5 未改） |
| 溯源链 | `bootstrap.rs` `MAX_TRACE_CHAIN` / `AuditTrace` | 1281 个 Handle（≈10.3 KiB 静态 scratch） | 累计历史/栈预算 | 节点 | 超长链 `AuditError::InvalidCap` | `audit_trace` 按值返回约 10 KiB；syscall 用 `audit_summary` |
| 审计事件 | `bootstrap.rs` `MAX_AUDIT_EVENTS` / `AUDIT_ARENA` | 16384 条 × 24 B | 累计历史 | 事件 | `AuditFull` | kernel 域 fail-stop；用户域 14336 预检拒绝 |
| 审计域计数 | `bootstrap.rs` `AUDIT_DOMAIN_ARENA` | `MAX_TASKS × REGIONS` 个 u16 | 元数据 | 计数 | 饱和 u16 | 远大于全局上限 |
| 审计预留 | `AuditLog.reserved` | 0..`MAX` 动态 | 安全配额 | 事件 | `can_append` 计入 | 多事件事务先 `reserve` 后提交 |
| 任务表 | `bootstrap.rs` `MAX_TASKS` | 18（smp-stress 26） | 并发峰值/协议上限 | 任务 | `NoSpace` | 每次启动拒绝复用死 id（历史记录保留） |
| 进程/等待/设备/定时器等 | `bootstrap.rs` 各表 | 见 §1.4 | 并发峰值 | 各自对象 | `CapacityExceeded`/`Full` | 专用表 |
| 组表 | `group.rs` `MAX_GROUPS`×`MAX_GROUP_MEMBERS` | 8 × 18，id 单调 | 协议上限/并发峰值 | 组/成员 | `Full`/`MembersFull`/`Exhausted` | 规格固定容量 |
| CPU 配额域槽 | `kernel/src/quota.rs` `MAX_CPU_DOMAINS` | 32（> `MAX_TASKS`） | 并发峰值 | 域槽 | 满时新域计费视为超限 | 回收过期 epoch 槽 |
| 内核栈/用户栈 | `user.rs`、`ostd/entry.rs` | 16(24)×32 KiB；syscall 栈 4×32 KiB | 硬件规模/并发峰值 | 字节 | 栈守卫/不够即失败 | 共享静态 BSS |
| fork 事务叶子快照 | `fork_tx.rs` `LEAVES` | `MAX_TASKS × MAX_VSPACE_ENTRIES` × 16 B ≈ 576 KiB | 并发峰值/元数据 | 叶子 | `NoFrame` | 单父一事务 |
| 本地句柄视图 | `cap_view.rs` `ENTRIES` | `MAX_CAPABILITY_SLOTS × MAX_TASKS` 槽 | 并发峰值/元数据 | 本地槽 | 视图槽耗尽 → `Handle::ZERO` | 每空间一代次/令牌 |

### 1.1 帧与页表（`frames.rs`、`mem.rs`）

- **定义与调用路径**：`mem::build_inventory` 按 bootloader `Usable` 区间取整（去掉未对齐
  尾页）得 `usable_frames`，镜像区间 `[kernel_phys_start, kernel_phys_end)` 得
  `image_frames`，两者不相交校验。`FreeFrameAllocator::from_regions` 为每个 Usable 区间
  建一条 `FreeFrameRange{start,end,next}`（地址空洞不占描述符、不计容量），并以
  `MAX_FREE_RANGES = 128` 显式拒绝过多区间。`frames::install` 在 boot 早期一次性
  `init_at`：`universe = usable_frames + image_frames`，`free = usable`，把镜像帧逐项
  物化进 `IMAGE_VECTORS`（`MAX_IMAGE_FRAMES = 2304`）。
- **计量单位与容量公式**：4 KiB 帧；`universe = free + segment_frames + table_frames +
  image_frames`（W6 守恒，`check_conservation`）；`check_disjoint` 逐帧两两不交，含
  image 向量自重叠。帧归属条目为无序集合 `(u64 frame, u32 segment_id)` 存于
  `OWNER_ARENA`（`MAX_FRAME_OWNERS = 2304`，16 B/项 → 36,864 B）。`Segment` 的顺序帧
  向量另存（`SegmentFrames`），删除采用末项交换，整段回收一次扫描。
- **内存位置**：`REGISTRY: StaticCell<FrameRegistry>`（`size_of = 28,328 B`，其中
  `FreeFrameAllocator = 24,608 B`）；`OWNER_ARENA`（1 段，host 单测 1024 段）；
  `IMAGE_VECTORS`（2304×8 B = 18,432 B/段）。均在静态 `.bss` 内，属于内核镜像
  `PT_LOAD` 的 `memsz`，因此已计入 image 帧归属，**不存在账外取帧**；`32 KiB`
  `FrameRegistry` 按值守卫与 `13 KiB` `BootstrapState` 守卫由既有测试钉住。
- **所有者与扣费点**：全局物理帧由内核持有；`allocate_for_segment(id)` 先查段标签存在、
  再查元数据容量（`CapacityExceeded`）与紧急保留阈值（`NoFrame`），最后从分配器取帧并
  登记 `(frame, id)`；`allocate_table_frame*` 为特权页表路径，可取用紧急保留，仍受
  `MAX_TABLE_FRAMES=256` 与每域 `MAX_TABLE_FRAMES_PER_SPACE=128`（以根所有者域
  `root_domains` 现算）限制；`allocate_root_frame` 先找根槽（`MAX_TABLE_ROOTS=64`）与
  域余量，再取帧。
- **释放条件**：`release_frame(id, frame)` 必须命中 `(frame, id)`；`release_table_frame`
  必须命中表项，释放根帧同时回收根槽并把残留子表脱离域归属（保守归内核域）；
  `release_segment_frames(id)` 回收该段全部后代帧后 `close_segment`。归还先完成
  `alloc.release`（校验区间、重复与回收栈容量）再删除归属，失败返回 `NotOwned` 且状态
  不变。`MAX_RECYCLED_FRAMES = MAX_FRAME_OWNERS + MAX_TABLE_FRAMES = 2560` 与最大活动
  归属数相等，故全量归还可无分配完成（`all_live_frames_can_be_returned_...`）。
- **锁顺序**：`BOOTSTRAP_STATE`（`StaticCell` 锁）→ `REGISTRY`（`StaticCell` 锁）→
  `OWNER_ARENA`/`IMAGE_VECTORS`（`StaticCell` 锁）；未发现反向路径。`frames::*` 自由
  函数只取 `REGISTRY` 锁。多核下这些锁的关中断/竞争归 R2 审查，本片不改。
- **拒绝结果**：`FrameError::{NoFrame, CapacityExceeded, UnknownSegment, NotOwned,
  Overlap, ConservationViolation, UniverseMismatch, NotInstalled}`；
  `AllocatorError::{TooManyRanges, InvalidRange, ImageOverlap, InvariantViolation,
  NoFrame}`；`MemError::{EmptyImage, InvalidImageRange, ImageOverlapsUsable,
  RegionsNotSortedOrOverlapping}`。**已知缺口**：`bootstrap.rs` 把段路径的
  `NoFrame` 与 `CapacityExceeded` 都映射为 `MemsegError::NoMemory` → `Errno::NoSpace`
  (`ENOSPC`)，调用方无法区分物理不足、元数据容量与域配额（改错误码属语义变化，需规格
  评审，本片未改）。
- **依赖契约**：COSIR §16 W6/§14 步骤 1、§5.1 逐帧向量、[S6-M2 契约](../specs/2026-10-31-stage6-exec-frame-capacity.md)、
  [STAB-4f 段帧配额](2026-12-03-stab4f-segment-frames.md)。
- **复现方法**：`cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib frames::tests`、
  `... --lib mem::tests`；QEMU 侧 `test-process W7` 由 lead 串行执行。

### 1.2 Segment 对象槽与两种位图（`bootstrap.rs`，共享热点）

- **定义与调用路径**：`SegmentObject{id, generation, creator, owner_space, pool, frames,
  allowed_access, active}` 存 `SEGMENT_ARENA`（64 槽，1 段；host 512 段）。
  `reusable_segment_index` 优先复用 `!active` 槽，否则追加至 `segment_count < 64`；
  `alloc_segment_slot` 取表内最大 id + 1（起 `USER_SEGMENT_ID_FIRST = 15`），单调
  `checked_add`，身份不复用；槽复用只改存储，`generation` 释放时 `wrapping_add(1).max(1)`。
  创建公共路径 `create_segment_object`；销毁 `memseg_destroy`；孤儿回收
  `reclaim_orphaned_segments_with`；私有 exec 暂存 `allocate_exec_segment` /
  `reclaim_exec_segments` / `discard_exec_segment` / `adopt_exec_segment`。
- **计量单位与容量公式**：对象槽 64；`u64` 位掩码按**槽下标** `1 << index` 置位
  （`private_exec_segments` 在 `BootstrapState`，`EXEC_STAGED` 为 `AtomicU64`），
  编译期 `const _: () = assert!(MAX_SEGMENT_OBJECTS <= u64::BITS)` 禁止 64 以上配置。
  域配额 `space_segment_frames(owner_space) + page_count <= 1536`，在取帧前预检。
- **所有者与扣费点**：`owner_space = task_domain(creator)` 创建时快照（内核创建为
  `KERNEL_ACTOR=0` 并豁免每域上限）；`create_segment_object` 顺序为：外部槽资格判定
  → 槽 id 空闲 → 可复用 index → `audit_can_append(1)` → 域帧余量 → `frames::open_segment`
  → 逐帧 `allocate_for_segment` + `zero_frame`（S2-X3，首次可见前清零）→ 铸根能力 →
  发布 `SegmentObject` → 审计 `ObjectCreated`。帧失败调用 `release_segment_frames` 并
  `clear_external` 只清已填前缀；铸能力失败同样逆序撤回。
- **释放条件**：`memseg_destroy` 要求 `!vspace.references_segment` 且
  `!dma.any_for_segment`，审计预检后 `release_segment_frames`、`clear_external`、置
  `active=false` 并递增 generation；孤儿回收在无 cap/映射/DMA 引用且审计可追加时执行，
  释放失败保留对象（不静默销毁）。私有 exec 段还要求 `EXEC_STAGED` 未置位或已 adopt；
  `destroy_private_exec_segment` 以 `memseg_destroy` + `drop_capability` 两阶段清理。
- **锁顺序**：`BOOTSTRAP_STATE` → `frames::REGISTRY` → `OWNER_ARENA`；掩码均在
  `BOOTSTRAP_STATE` 锁内改写（`EXEC_STAGED` 用 SeqCst 以约束跨核对可见性）。
- **拒绝结果**：`MemsegError::{CapacityExceeded, AuditFull, NoMemory, StillMapped,
  TargetDead, NoSuchCapability, ...}`；`AuditError`/`AuthError` 映射。注意叠加失败：
  若帧分配中途失败则返回 `NoMemory`，若域配额拒绝返回 `CapacityExceeded`。
- **反例（未修复，P3 范围）**：扩容对象槽 >64 必须把两套 u64 掩码整体迁移（例如改为
  位图数组并保持与对象表同一索引映射）；部分路径用 `(0..MAX_SEGMENT_OBJECTS)` 全扫描，
  扩容会线性放大锁内扫描成本。两种掩码一致性靠"创建/回收/销毁/adopt 时同时更新并在
  index 复用时清零"维持；未发现只更新其一的路径，但缺少 host 反例直接断言
  `EXEC_STAGED ⊆ private_exec_segments`。
- **复现方法**：`... --lib bootstrap::tests::stage5_segment_table_exhaustion_is_atomic`、
  `... reused_segment_storage_never_revives_an_old_capability_or_wraps_identity`、
  `... orphan_segment_slot_requires_no_capability_mapping_or_exec_mark`、
  `... segment_frame_quota_isolates_domains_and_reconciles_after_destroy`；QEMU 验证在
  lead 串行的 W7/W7b 与默认套件。

### 1.3 帧向量（`bootstrap.rs`，共享热点）

- **定义**：`SegmentFrames::{Vector{frames:[u64;149],count}, Image{count},
  External{slice: ArenaSlice, slots: ExternalSlots, count}}`，`size_of = 1,208 B`
  （守卫 `<= (149+4)*8 = 1224`）。`ExternalSlots::{Run(usize), Scattered([u64;
  MAX_FRAME_OWNERS.div_ceil(64) = 36])}`，位图 288 B 内联于对象值，按**逻辑页顺序**
  映射到外部槽扁平下标，`Run` 起点或位图位序决定顺序，绝不按物理地址排序。
- **容量公式与外部存储**：外部池 `EXTERNAL_FRAME_ARENA`（3328 槽 × 8 B = 26,624 B）：
  `[0, 1024)` 为 boot 服务映像专用前缀（仅 `id == USER_SEGMENT_ID_FIRST &&
  creator == KERNEL_ACTOR && cap_at == (HeldByTask(INIT_TASK_ID), SERVICE_IMAGE_CAP_SLOT)`
  且 `page_count <= 1024` 可 `Run(0)`）；`[1024, 3328)` 为 exec 池（≤ `MAX_FRAME_OWNERS`
  槽），`exec_frame_slots(pages)` 有界 first-fit：找到连续 `pages` 空槽返回 `Run`，
  否则取前 `pages` 个空槽返回 `Scattered` 位图；总空槽够但无连续且 `pages` 大于可用
  不连续集合时 `CapacityExceeded`（v1 已知碎片限制，写在 S6-M2 契约中）。
- **释放与回滚**：`clear_external` 仅清 `0..count` 已填前缀（其 `slots.index(page)` 与
  写入位置一致），失败回滚与销毁都先释放帧归属再清向量槽。活动 run/scattered 不与其它
  活动段重叠（同锁内独占选择）。帧 0（物理地址 0）与真实帧等价，向量只存 `FrameId`。
- **守卫**：`boot` 服务映像 1024、exec 私有段 640（`MAX_EXEC_IMAGE_FRAMES`，526 页
  ELF + 8 页栈 = 534）、普通段 149；`MAX_EXTERNAL_FRAMES = 1024 + MAX_FRAME_OWNERS
  = 3328` 与 owner 表上界同为 2304 对齐（exec 元数据池 ≤ owner 条目上界）。
- **复现方法**：`... --lib bootstrap::tests::boot_service_frame_vector_preserves_noncontiguous_order_outside_stack_values`、
  `... fragmented_exec_pool_preserves_order_neighbors_and_partial_rollback`、
  `... exec_vectors_reuse_only_their_own_run_and_keep_public_quotas`；W7 QEMU 由 lead 执行。

### 1.4 能力历史、溯源与审计（`bootstrap.rs`，共享热点）

- **能力历史**：`CapabilityHistoryRecord{handle, cap_id, parent, holder, rights, target,
  target_generation, created_at}` 存 `CAPABILITY_HISTORY_ARENA`（`MAX_CAPABILITY_HISTORY =
  1280`，1 段）；`can_record_capability`/`cap_history_count + k` 在 derive/fork 提交前
  预检，历史满即 `CapacityExceeded`/`AuditFull`（拒绝先于状态变更）。Gate 递送根记录
  存于审计 `GateDelivered{root}`，不可变，`capability_history_len` 合并计数。
  `CapRecord` 活动表 `CAPABILITY_RECORD_ARENA`（192/256 槽）；`CapId` 单调 u32。
- **溯源**：`audit_trace_into` 沿父链回退（活动表 → 不可变历史 → 审计派生事件），
  长度上限 `MAX_TRACE_CHAIN = 1281`。`AuditTrace` 10,248 B，存 `AUDIT_TRACE_SCRATCH`
  静态 scratch；公共 `audit_trace` 返回按值（约 10 KiB 栈值，只在非 syscall 路径或
  测试使用），syscall 路径使用 `audit_summary` 仅拷贝小摘要。
- **审计**：`AuditLog{base, count, reserved}` 指向 `AUDIT_ARENA`
  （`MAX_AUDIT_EVENTS = 16384` × 24 B = 393,216 B，全零有效变体放 `.bss`）。
  `AUDIT_KERNEL_RESERVE = MAX/16 = 1024`；`AUDIT_DOMAIN_LIMIT = MAX - 2*1024 = 14336`。
  `can_append_for(domain, count)`：用户域受每域 14336 与全局 `MAX - 1024` 双重约束，
  内核域只受全局上限（fail-stop）。`reserve(count)`/`release_reservation` 供多事件
  事务预占；`append` 若未预检越界即确定性 panic（防止越区写相邻实例）。
  `AUDIT_DOMAIN_ARENA` 为 `[u16; MAX_TASKS × REGIONS]` 每实例每域计数（饱和加）。
- **所有者/失败**：审计为全局累计历史，不按域回收；任一域耗尽只拒该域事件，内核保留
  不可被用户域占用。累计历史不释放：反复服务重建会线性消耗能力历史与审计（R1 风险，
  属 P5 语义裁决范围）。
- **复现方法**：`... --lib bootstrap::tests::audit_domain_budget_and_kernel_reserve_isolate_domains`、
  `... capability_history_retains_a_thousand_retired_identities_and_fails_at_capacity`、
  `... audit_trace_follows_history_beyond_concurrent_slot_count`、
  `... transition_is_rejected_when_the_audit_log_is_full`、
  `... direct_ipc_reserves_the_wake_audit_before_moving_capabilities`。

### 1.5 静态 arena 与专用表

- **`Arena<T, SLOTS, REGIONS>`（`arena.rs`）**：`claim()` 原子游标领段，段耗尽确定性
  panic（`arena exhausted`）；内核全部 `REGIONS = 1`，host 单测放大（512，owner 1024）。
  `get/set/project` 在 `StaticCell` 锁内访问。`project` 为不拷贝大对象到内核栈的借用
  投影（禁止回调内重入同锁）。
- **表清单**：`VSPACE_ARENA` 2048 条（40 B/条 ≈ 82 KiB）；`NS_ARENA` 16 项 × 8
  `MAX_NAMESPACE_OBJECTS`；`WAIT_ARENA` 112（32 公共 + 80 完成）对象、每对象 18 等待者；
  `DEVICE_ARENA` 8（每设备一个范围）；`MMIO_ARENA` 16；`DMA_ARENA` 16；
  `PREPARED_FORKS` 18；`GROUP_TABLES` 8 × 18；`GATE` 16 门 / 64 绑定与请求 /
  `QUEUE_DEPTH = 8`；`cap_view::ENTRIES` 192×18 本地槽；`kernel/src/gate.rs`
  `MAX_GATES=16, MAX_BINDINGS=64, QUEUE_DEPTH=8, OUTPUT_WORDS=12`；
  `kernel/src/namespace.rs` 路径分量 ≤4 ×16 字节；`fork_tx::LEAVES` 18×2048×16 B =
  589,824 B（smp-stress 26 行 ≈ 852 KiB）；`CpuQuota` 32 域槽（`kernel/src/quota.rs`）。
- **内核栈**：`user.rs` `KSTACK_SIZE = 32 KiB` × `USER_TASK_KSTACK_COUNT = 16`（smp-stress
  24）+ 守卫 4 KiB；`ostd/entry.rs` `SYSCALL_STACK_SIZE = 32 KiB` + 守卫 4 KiB ×
  `PERCPU_MAX = 4`；boot 启动栈 256 KiB（见 `frames.rs` 注释）；AP 栈 16 KiB（`smp.rs`）。
  这些不在帧注册表内（属 image/静态镜像或启动栈），已在 W6 image 归属内或由 bootloader
  提供；标注为"硬件规模/栈预算"。
- **大小守卫实测**：`BootstrapState = 13,176 B`（≤13 KiB），`FrameRegistry = 28,328 B`
  （≤32 KiB），`FreeFrameAllocator = 24,608 B`，`SegmentFrames = 1,208 B`（本片
  `registry_stays_within_the_value_size_budget` 与 `bootstrap_state_stays_within_the_stack_budget`）。

### 1.6 P1 新增：紧急保留规则（`frames.rs`）

- `EMERGENCY_FRAMES = 16`；`emergency_reserve_for(free) = 16 if free/8 >= 16 else 0`。
- `allocate_for_segment` 在 `remaining() <= reserve` 时返回 `FrameError::NoFrame`（不取帧，
  元数据计数不变）；`allocate_table_frame*`（页表特权路径）仍可用保留；域配额检查仍在
  取帧前，保留不绕过 `MAX_TABLE_FRAMES_PER_SPACE`。
- 保留阈值只是 `remaining()` 上的策略阈值，**不是独立分区**：`check_conservation`、
  `FrameWitness` 字段与回收栈上界全部不变。小宇宙（free < 128）不启用保留，既有
  "恰好用满"宿主夹具语义不变。生产 QEMU 空闲帧约 2.9 万（远大于 128），保留生效；
  W7 首个失败点是 owner 元数据 2304 条（远早于保留边界），故 **W7 的耗尽位置不变**，
  仍须 lead 在候选上串行复跑确认。

## 依赖图

```text
bootloader memory map
 └─ mem::build_inventory ──> FreeFrameAllocator::from_regions
        │ ranges ≤128（空洞不计容量）      remaining = Usable 帧
        └─ frames::install / FrameRegistry::init_at
              universe = free + segment + table + image
              ├─ IMAGE_VECTORS[2304]  (image 帧逐项)
              ├─ reserve ≤16 (P1)     (仅页表特权路径可低于阈值)
              ├─ owner ledger [2304]  (数据帧 → segment_id)
              ├─ table frames [256] / roots [64] / root_domains → per-space 128
              └─ SEGMENT_ARENA[64] (id, generation, owner_space, active)
                    └─ SegmentFrames: Vector[149] | Image | External(arena 1024 boot | 2304 exec)
                                                └─ EXTERNAL_FRAME_ARENA[3328] + Scattered[36×u64]
cap 派生/fork ──> 能力历史[1280] ──> 溯源链[1281]（静态 scratch）
任意状态变更 ──> 审计预检/保留 ──> AUDIT_ARENA[16384×24B] + 每域计数[18]
vspace 映射 ──> VSPACE_ARENA[2048] + 每域映射页[1536] + 页表帧(≤256, 域≤128)
段创建 ──> 每域段帧配额[1536]（owner_space 创建时快照）
```

**Check ordering（失败先于修改）**：`memseg_create`: `ZeroSize → page_count ≤ 149 →
rights → free_frames ≥ page_count（乐观预检，不扣保留）→ audit_can_append(2) →
alloc_segment_slot（槽/单调 id）→ create_segment_object（槽空闲、reusable index、
audit_can_append(1)、域帧余量、open_segment、逐帧分配+清零、铸根 → 发布 → 审计）`；
失败时逆序释放帧并 `clear_external`，段表槽不写。页表：`space_headroom` 早于取帧，
`vspace::map_4k` 部分的页表帧失败走既有回滚（`table_quota_rolls_back_partial_mapping...`）。

## 内存预算

下表中"实测"来自本片 host 测试输出；"推导"按字段大小公式，结构体尺寸未逐个
`size_of` 实测（标为缺口）。静态总量为数量级估计，未包含内核 text/debug 与 bootloader
自有结构。

| 存储 | 容量公式 | 字节 | 来源 |
|---|---|---|---|
| `AUDIT_ARENA` | 16384 × 24 B | 393,216 | 公式（注释实测 24 B/条） |
| `CAPABILITY_HISTORY_ARENA` | 1280 × `sizeof(CapabilityHistoryRecord)` | ≈ 72–82 KiB | 推导（结构体未实测） |
| `CAPABILITY_RECORD_ARENA` | 192 × `sizeof(CapabilityRecord)` | ≈ 9–12 KiB | 推导 |
| `SEGMENT_ARENA` | 64 × ≈1256 B | ≈ 80 KiB | 推导（`SegmentFrames=1208` 实测） |
| `EXTERNAL_FRAME_ARENA` | 3328 × 8 B | 26,624 | 公式 |
| `OWNER_ARENA` | 2304 × 16 B | 36,864 | 公式 |
| `IMAGE_VECTORS` | 2304 × 8 B | 18,432 | 公式 |
| `REGISTRY`（含 allocator） | 实测 | 28,328（allocator 24,608） | 实测 |
| `VSPACE_ARENA` | 2048 × 40 B | 81,920 | 推导 |
| `fork_tx::LEAVES` | 18 × 2048 × 16 B | 589,824（smp-stress 851,968） | 公式 |
| `cap_view::ENTRIES` | 3456 × 16 B | ≈ 55,296 | 推导 |
| `WAIT_ARENA` | 112 × ≈192 B | ≈ 21.5 KiB | 推导 |
| exec 保留页缓冲 | 128 × `sizeof(Option<RetainedPage>)` | ≈ 8 KiB | 推导 |
| `AuditTrace` scratch | 1281 × 8 B + 计数 | ≈ 10.3 KiB | 公式 |
| 内核栈 + syscall 栈（静态） | 16×32 KiB + 4×(32+4) KiB | 656 KiB（smp-stress 912 KiB） | 公式 |
| `BootstrapState` | 实测 | 13,176 | 实测 |

静态元数据总计约 **1.9 MiB**（数量级，含推导项）；其余栈峰值：syscall 栈 32 KiB 守卫、
boot 栈 256 KiB、`AuditTrace` 按值返回约 10.3 KiB 属最大单值（syscall 路径已改小摘要）。
活动数/累计数/高水位：帧归属、段对象、页表帧、能力槽均是"活动数"（可回收）；
能力历史、审计、溯源是"累计历史"（只追加，不回收）；每域配额（段帧 1536、映射页 1536、
页表帧 128、审计 14336、能力 64、任务 8）是"安全配额"；物理可用帧由内存图决定（硬件
规模）。高水位观测当前通过宿主测试与 QEMU 见证（如审计 `used/cap` 摘要），无内建全局
高水位计数器——登记为缺口。

## 候选方案对照与采纳

| 方案 | 最坏分配时延 | 内存开销 | 耗尽行为 | TCB/证明成本 | 本片取舍 |
|---|---|---|---|---|---|
| 维持原实现 | 固定：元数据线性扫描（段表 ≤64、owner ≤2304） | 静态数组固定在 `.bss` | 元数据先于物理耗尽；仅调大常量反复触顶 | 最低；W6 不变量已证 | 保留为基线；仅调大常量**不**作为 R1 收口 |
| 启动定容 | boot 期按内存图一次性确定（无运行期增长） | 精确预算，可算入 image 帧 | 容量上限在启动后固定；需额外策略配额复现 W7 | 低 | **部分采纳**：P1 保留阈值由 boot 可用帧计算；元数据预算公式与大小守卫继续钉住；不以它替代增长能力 |
| 通用堆 | 变长/不可预测；可能 panic 或碎片 | 堆管理器 + 对象头开销 | OOM 语义不清晰、难按域计费 | 高（新分配器 + 失败路径） | **不采纳**（R1 范围外；破坏确定性失败与零 `unsafe` 简单性） |
| 分页对象池 | 有界：优先复用空槽，满时取一页；空页在最后释放后归还 | 页粒度（`SLOTS×sizeof(T)`/页） | 区分槽不足与页配额不足；身份与存储分离、代次防回绕 | 中；行为可 host 穷举 | **采纳为原型**（本片 `PagedPool` + 6 项宿主反例）；接入 Segment/Group 等默认路径须先完成 P3 位图迁移与规格评审 |
| 显式资源授权（Genode 资源交易参考） | 需新增交易/委托操作 | 交易记录与归属元数据 | 资源由委托图逐边批准与回收 | 高（新原语/ABI） | **仅作对照与反例**（额度归属、共享页不重复计费、失败撤回顺序）；不新增 7.1 门槛/范围，不引入上游代码 |

## 反例、缺口与暂停条件

1. **元数据先于物理耗尽（已复现）**：7-C 记录 `owner_count=2048` 触顶时仍余 27377
   物理帧；`MAX_FRAME_OWNERS=2304` 后 W7 仍在第 6 个压力段之后令大映像部分分配失败并
   回滚（ENOSPC）。用户域、全局元数据与物理池三方不对齐，符合 P1 "区分物理不足/策略
   拒绝/元数据不足"的动机。本片新增 host 反例
   `metadata_capacity_and_physical_exhaustion_are_distinct_rejections` 在帧注册表层
   区分 `CapacityExceeded` 与 `NoFrame`；syscall 映射层仍统一为 ENOSPC（未改语义）。
2. **错误码吞并（未修，需规格）**：`MemsegError::NoMemory` 同时承载物理、元数据与
   `allocate_segment` 的多种失败 → `ENOSPC`；`memseg_create` 的 `free_frames >=
   page_count` 预检不扣保留（保留启用时空闲帧可能等于请求页数却仍拒绝）。
3. **小容量/边界（已测）**：保留阈值边界（127/128 帧）、保留不绕域配额、逐次注入到
   `NoFrame` 后释放再取、回收再增长连续三轮、稀疏高地址跨区间（8 GiB 区间 + 低端区间，
   空洞零成本）、全量归还不填充回收栈（2560 帧）、`init_at` 失败不改字段、image 向量
   自重叠检测、image 容量 2304 拒绝、`probe_table_quota` 部分映射回滚——均有 host 用例。
4. **Host 局限**：`Arena::claim` 段耗尽确定性 panic；并行 host 测试实例数受各
   `*_REGIONS`（512/1024）约束，内核只用 1 段。`FrameRegistry` 按值 28,328 B 仅余
   ~4.4 KiB 到 32 KiB 守卫；新增每实例字段应进 arena/静态存储而非结构体。
5. **累计历史无回收（P5 未改）**：反复重建 Store / 派生会消耗 1280 条能力历史与 16384
   条审计；耗尽后在预检处拒绝（无无记录副作用），但长期运行下第 N 次重建会被拒。历史
   只追加语义未经独立裁决前禁止覆盖或删除；本片只登记选项（全量分页保留、可信归档、
   活动派生关系与历史分离），未实现。
6. **能力历史与审计耦合**：`audit_trace_into` 每次沿审计日志线性扫描统计事件（O(审计
   条数 × 链长)），高水位后查询成本增长；`AuditTrace` 按值约 10.3 KiB，非 syscall 调用
   方须避免落在小栈上。
7. **域归属（P4 开放问题）**：`owner_space` 是创建时的 capability-space id（任务/进程
   id）；创建者退出而段仍被其它域映射/持有时，归属仍记旧域 id。若该 id 随后被复用，
   `space_segment_frames(old_space)` 会把旧占用计入新任务同 id 域。需在 P4 规格评审
   中决定是否改用带代次的域身份；本片只登记。
8. **`ExternalSlots` 碎片**：v1 已知限制（总空槽够但无连续 run 且位图路径不适用时拒绝）；
   本片未改 first-fit 顺序。位图与 `Run` 的顺序语义由 `slots.index(page)` 统一。
9. **未运行/未测量项**：QEMU 下冷启动、W7、大量短命对象、重复服务重建的首个失败点
   需 lead 串行实测（方法见下）；各结构体精确 `size_of`、静态总字节的 link map 实测、
   高水位计数器均未覆盖。
10. **暂停条件**：涉及共享 `bootstrap.rs` 的 P2/P3 接入在以下任一未满足时暂停：
    可行回滚路径（保留旧对象路径为回退构建入口或可恢复提交，禁止在线切换仍有存活
    对象的分配器）、额度归属明确（P4 规则评审）、故障处理规则明确（失败原子/逆序撤回
    与 W7 耗尽点复现）。P5 在无独立语义裁决时暂停。本片已满足：P1 的保留策略可在
    owned 文件内整体回退；未改变 W7 消耗顺序；未引入新 ABI/协议常量。

## 实施内容与验证

### 改动（仅 owned 文件）

| 文件 | 内容 |
|---|---|
| `arch/x86_64/kernel/src/frames.rs` | `EMERGENCY_FRAMES=16` 与 `emergency_reserve_for`；`FrameRegistry.reserve` 字段与 `reserved_frames()`；`allocate_for_segment` 不越过保留阈值；`allocate_table_frame*` 特权路径可用保留；全局 `reserved_frames()`；新增 5 项 host 测试（保留规则边界、保留与页表/配额、逐次注入三轮、元数据与物理拒绝区分、保留不绕域配额） |
| `arch/x86_64/kernel/src/mem.rs` | `MAX_FREE_RANGES` 稀疏描述符说明；新增稀疏高地址跨区间 host 测试（空洞零成本、跨区间分配与归还） |
| `arch/x86_64/kernel/src/arena.rs` | `PagedPool<T, SLOTS, PAGES>`、`ObjectHandle`、`PoolError`、`AllocError`；`allocate/allocate_with/get/location/release` 与 `live_count/pages_in_use`；6 项 host 测试（跨页增长与页耗尽、空槽复用与存活身份稳定、身份/存储分离跨页回收、代次耗尽退役不回绕、初始化失败无残留、最后对象释放恰好回收一次且两种顺序一致） |
| `docs/superpowers/reports/2026-12-27-stage7-1-r1-p0-capacity-inventory.md` | 本报告 |

### 命令与结果

| 命令 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib frames::tests --offline` | 本次实跑 | PASS：28 passed / 0 failed（含 5 项新测试） | host 单测 |
| `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib arena::tests --offline` | 本次实跑 | PASS：11 passed / 0 failed（含 6 项 `PagedPool` 新测试） | host 单测 |
| `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline` | 本次实跑 | PASS：633 passed / 0 failed / 1 ignored | host 单测（x86_64 内核 crate） |
| `rustfmt --edition 2024 arch/x86_64/kernel/src/{frames,mem,arena}.rs` | 本次实跑 | 退出 0 | owned 格式 |
| 首次实跑 `frames::tests` 新测试 | 本次实跑（已修） | 2 项失败：新测试误设保留阈值语义（页表用尽保留后只归还 1 帧不足以让普通路径越过保留；以及释放/重取后未放回暂存列表），修正测试预期与记录后通过；实现逻辑未改 | 失败保留 |
| QEMU / `cargo xtask test*` / `cargo xtask lint` / `cargo xtask tcb` / `cargo test --workspace` / `cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` / `docs.py build/check` / Lean | 未运行 | 共享工作树混有其它成员未完成改动；QEMU、完整 workspace、lint、docs 与提交由 lead 串行执行 | 限制 |

**QEMU 运行建议（lead 串行）**：① `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p
xtask --features linux-probe -- test-process W7` 两轮，核对先成功创建 6 个 149 页压力段、
再大映像部分分配失败回滚（ENOSPC）且经历不变；② `PRIMA_LINUX_ELF=/usr/bin/busybox
cargo run -q -p xtask --features linux-probe -- test`（默认套件）；③ `cargo run -q -p
xtask --features shootdown-probe -- test-shootdown`（2/4 vCPU）；④ SMP 与接管专项按
P6 清单执行。

## P4 计费规则（先行冻结）

按计划"P4 规则在 P0 评审，P1 后与 P2 同步实现"：

1. **物理数据帧**：由 `SegmentObject.owner_space`（创建时快照的能力空间域）支付，共享
   段映射进多个任务只计一次（按帧归属算）；内核创建路径（平台段、boot 服务映像、私有
   exec 段）归内核域 0，不占每域上限但占全局元数据与物理帧。已实现并有 host 反例
   （STAB-4f）。
2. **页表帧**：由 VSpace 根所有者域支付（`table_root` 映射到 `root_domains`，
   每域 128）；未登记根/内核根只受全局 256；根转移（fork 子域 adopt）按整根计数转移，
   超出目标域余量在转移前拒绝。已实现；本片新增用例确认紧急保留不绕过域配额。
3. **全局元数据（对象槽 64、外部向量槽 3328、owner 条目 2304、root 槽 64）**：当前
   记为内核全局资源，**不**向域收费；后续接入分页对象池时，规则冻结为：槽/索引页由
   创建操作在准入阶段按内核全局页配额预检，页内槽的扣费与对象同域归属（`owner_space`）
   可追溯，失败先于任何初始化发布。
4. **紧急储备（新，16 帧）**：内核所有，不向任何域收费、不被普通数据帧消耗，只允许
   页表/失效/回滚特权路径取用；释放后自动回到保留阈值之上。
5. **预扣→取得→初始化→发布→失败逆序撤回**：维持 `create_segment_object` 的现序
   （准入/审计预检 → 外部槽与对象槽 → 逐帧分配/清零 → 铸根 → 发布 → 审计），新增
   分页对象池以 `allocate_with` 先预检再初始化，失败不改槽代次/页占用；共享页不重复
   收费（按帧归属计），创建域退出后若仍有引用，`owner_space` 保留原归属（见反例 7 的
   域 id 复用风险，待规格评审）。
6. **单域耗尽后其他域继续进展**：段帧/映射页/页表帧/能力/审计均为每域上限 + 全局上限；
   单域触顶只拒绝该域，其它域在全局余量内继续（已有 host 反例覆盖页表帧、段帧与审计
   域预算）。

## P5 历史与审计方案对照（待独立裁决，不改语义）

当前语义（`bootstrap.rs`）：能力历史 1280 条只追加、溯源链上限 1281、审计 16384 条
（内核保留 1024、用户域 14336/域与全局 `MAX-1024`）；所有拒绝在修改状态前预检（现有
host 反例：`ns_unbind_audit_full_preserves_the_namespace_entry`、
`revoke_audit_full_preserves_the_subtree_positions_and_events`、
`process_termination_audit_failure_preserves_entire_group`、
`direct_ipc_reserves_the_wake_audit_before_moving_capabilities`）。[7-G 评估](2026-12-18-stage7-g-exit-readiness.md)
指出反复重建 Store 会线性耗尽历史；未获语义裁决前**禁止覆盖或删除历史**，本片未改
任何历史容量或语义。选项对照：

| 方案 | 长期运行行为 | 查询/可重建性 | 成本与风险 | 反例需覆盖 |
|---|---|---|---|---|
| 全量分页保留 | 只延后耗尽；页随累计记录线性增长 | 原样查询，父链完整 | 需帧/页归属与域扣费；无上限增长不可持续 | 长链、Store 重建、页耗尽 |
| 可信归档 | 活动段之外转存密封记录，内核保留摘要/索引 | 归档可用时完整；归档不可用时查询降级 | 完整性、可用性、查询延迟；存储服务故障时避免循环依赖（Store 自身重建需要历史） | 归档不可用、截断/篡改、并发查询 |
| 活动派生关系与历史分离 | 活动派生关系由存活记录表达；后代全部退休后可压缩/封存历史段 | 需裁决"能重建原授权链"的边界（审计摘要/父链查询是否仍覆盖已封存段） | 语义变化最大，必须先改契约并重审受影响检查项 | 丢弃父项、槽位复用、长链、审计满、拒绝无无记录副作用 |

**建议**：在独立语义裁决前不实施；先补可观测性（每轮净增长、预计耗尽点、稳态占用、
`audit_trace_into` 的线性扫描成本基线）并按同一负载（冷启动、W7、大量短命对象、重复
服务重建）由 lead 串行测量，再选择方案 3 + 密封归档或方案 2；任何方案都必须保留
"拒绝不产生无记录副作用"与审计预留/批量预检语义。

## P6 联合复核准备

P6 要求按[联合场景](../plans/2026-12-25-roadmap-execution.md)在同一改造后候选上组合
多核、撤销、故障恢复与耗尽；本片在候选上**未运行**任何 QEMU/联合场景，仅列出交接项：

| 联合项 | 注入/观察 | 与 R1 相关的通过条件 | 回退方式 |
|---|---|---|---|
| 2/4 vCPU 延迟失效确认（R2/R3） | 撤销/重绑期间另一域分配与释放帧 | 确认前不得复用已交帧；保留阈值不被普通域越过；域耗尽后其它域仍可分配（页表帧可取保留） | 回退 `frames.rs`/`mem.rs` 补丁重建镜像 |
| DMA 未静默（R3/R4） | 驱动死亡窗口内资源分配失败 | 失败不产生成功见证、无残留预留；页表帧仍从保留取得，回收释放后余额复原 | 同上；旧镜像配置保留 |
| 服务重启与耗尽交错（R4/R7-C） | 反复服务重建 + 分配失败注入 | 余额（universe = free+segment+table+image）对账、历史增长线性可解释、无跨域残留 | 恢复旧常量配置需另设可控预算复现 W7 失败点，不得只改预期错误码 |
| 分配失败与 W7 | 6×149 压力段后大映像部分分配失败并回滚 | 提前拒绝或绕过失败均须调查；ENOSPC 来自预期配额且已填前缀全部回滚 | 保留旧配置复跑与可控预算复现 |
| 无关工作者进展 | 任一域/对象耗尽时 | 其它域审计、段帧、页表帧、映射页配额内继续进展 | 同上 |

复核材料需记录候选提交、镜像/探针哈希、命令、失败与限制；`cargo test --workspace`、
`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、
`python3 scripts/check_workspaces.py`、`cargo xtask lint`、`cargo xtask tcb`、
`cargo xtask test`、`test-process W7`、`test-shootdown`、SMP 与接管专项、Lean
`lake build` 均由 lead 串行执行；本报告不声称这些命令已运行。

## 阶段/profile 影响



不修改阶段退出条件、九轨勾选、7.1 状态、profile、白名单、wire 标签、冻结错误码或默认
镜像冻结事件；不勾选任何勾选项。本文是**技术评审与宿主证据**，不是组织级独立复核；
P2/P3/P5 的接入与语义裁决仍需评审与 lead 串行合入。新报告与索引由 lead 在文档片登记。

## 后继关系

- [内核资源管理计划](../plans/2026-12-25-kernel-resource-management.md) 的 P0/P1 已交付
  宿主证据；P2 以隔离原型交付；P3/P4 接入与 P5 待评审/协调。
- 前序：[7.1 联合回归计划](../plans/2026-12-21-stage7-1-consolidation.md)、
  [7-C 配额收口](2026-12-20-7c-quota-completion.md)、
  [S6-M2 契约](../specs/2026-10-31-stage6-exec-frame-capacity.md)、
  [STAB-4f](2026-12-03-stab4f-segment-frames.md)、
  [7-G 退出门槛评估](2026-12-18-stage7-g-exit-readiness.md)。
- 待办与交接：P3 的 Segment 对象表/位图迁移与 P2 接入需要 `bootstrap.rs` 精确补丁由
  lead 串行合入；W7 与完整套件复跑由 lead 执行；P6 与 R2–R7 及 B–D 在同一改造后候选
  上联合复核。
- 后继子片已合入：`434dcad`（P4 CPU 配额域退役，owned）与 `2749bd7`（lead 合入 P4
  域 id 复用隔离与 P3 双 exec 掩码清零，新增 3 项 bootstrap 宿主反例，内核 lib 637
  passed / 0 failed / 1 ignored），见
  [P4/P3 后继报告](2026-12-27-stage7-1-r1-p4-domain-billing-and-p3-mask-patch.md)；
  尚未合入的仅剩 P3 分页增长接入与 P5 语义裁决，R1 仍开放，未勾选任何阶段项。
