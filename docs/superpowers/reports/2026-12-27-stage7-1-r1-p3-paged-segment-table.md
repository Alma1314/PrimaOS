---
id: report-stage7-1-r1-p3-paged-segment-table
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-qemu-not-run
lifecycle: current
updated: 2026-12-27
---

# 7.1-R R1 P3 实施：SlotMask 双位图与 PagedPool 接入 Segment 对象表（宿主证据）

## 结论与范围

按用户裁决在隔离副本（基线 `8979254`）实现「完整接入 PagedPool」：两套 exec u64 掩码
迁移为 `SlotMask<2>` 位图数组（跨字更新、包含关系断言），`PagedPoolStore` 替换
`SEGMENT_ARENA` 接入 Segment 对象默认路径（16 槽/页 × 8 页 = 128 槽；身份/存储分离、
按需启用页、空页在最后对象释放后归还、槽/页耗尽区分、域计费与失败逆序撤回保持）。
帧向量政策**不变**：`SegmentFrames::Vector` 内联 149 页、`Image` 走帧注册表、`External`
走 boot 1024 前缀 + exec 2304 池（first-fit `Run`/`Scattered`），不改变 W7 几何。

**证据范围**：仅隔离副本 host 单元测试（`prima-x86_64-kernel --lib` 656 passed /
0 failed / 1 ignored，含 P5 与 P3 新增反例）；QEMU/W7/默认套件/lint/完整 workspace/
docs.py/Lean 未运行，待 lead 在共享树收口后合入并串行执行；不勾选阶段，零 unsafe，
13 KiB BootstrapState 守卫未放宽（实测 13,224 B）。

## 方案比较与冻结（Segment / 帧向量）

| 方案 | 最坏分配 | 内存/碎片 | 身份/回收 | 本片取舍 |
|---|---|---|---|---|
| 维持固定 arena + u64 掩码 | O(1) 扫槽 | 64 槽固定；空槽仍占对象存储；掩码位宽限 64 | 槽复用代次从对象字段读，死项保留墓碑 | 基线；仅调大常量不满足 R1 |
| 帧向量独立分页索引 | 需新索引层 | 减小 SegmentObject 尺寸但改所有帧读路径 | — | **推迟**：W7/exec 几何冻结，独立评审后再动 |
| 内联短向量 + 外部池（保留） | 149 内联；big 走外部 first-fit | 大段碎片限制已登记（S6-M2） | 逻辑顺序由 slots.index 统一 | **冻结保留**（与 P5/P3 改动正交） |
| 分页对象池接入 Segment 对象表 | 优先复用空槽/空页格；满时启用一页；页满/槽退役才拒绝 | 128 槽按页可回收；对象身份与存储位置分离 | `(index, generation)` 单调，退役不回绕；旧句柄不命中 | **采纳**（本片实现） |

## 实现内容

| 文件 | 内容 |
|---|---|
| `arch/x86_64/kernel/src/arena.rs` | `PagedPool` 由内联原型重构为静态分区域存储 `PagedPoolStore<T, SLOTS, PAGES, REGIONS>` + 小句柄 `PagedPool`（`Copy`，可内联进 BootstrapState）；新增 `activate_at`/`can_activate`/`update_index`/`release_index`/`get_index`/`slot_live`/`slot_free`/`slot_handle`/`slot_generation`/`project_index`/`retired_slots`/`pages_in_use`/`live_count`/`same_state`；`PoolError::{Exhausted, StorageExhausted, StaleHandle, Occupied}`；新增 `SlotMask<WORDS>`（`set/clear/contains/count/is_subset_of/clear_all/words`，越界安全）；13 项 host 测试（原 6 项迁移 + 激活/更新/释放索引/页归还/跨字掩码） |
| `arch/x86_64/kernel/src/bootstrap.rs` | `SEGMENT_SLOTS_PER_PAGE=16`、`SEGMENT_PAGES=8`、`MAX_SEGMENT_OBJECTS=128`；`SEGMENT_POOL: PagedPoolStore<SegmentObject,16,8,SEGMENT_REGIONS>` 替换 `SEGMENT_ARENA`；`BootstrapState`: `segments: PagedPool` 句柄、`segment_id_watermark: u32`、`private_exec_segments: SegmentSlotMask`、`exec_staged: SegmentSlotMask`（原全局 `AtomicU64` `EXEC_STAGED` 移除，随实例并在状态锁内改写）；`set_segment_at` &mut：存活槽替换/空闲槽 `activate_at` 递增代次/`None` 释放对象存储归还空页；`reusable_segment_index` 识别 Free 身份与旧 inactive 墓碑；`alloc_segment_slot` 用单调水位（释放对象存储不再回退 id）；`create_segment_object` 在审计/取帧前 `segment_slot_writable` 预检，发布 `assert!(stored)`；孤儿回收与 `memseg_destroy` 改为 `set_segment_at(index, None)`（墓碑语义移至池身份表，代次在下次激活递增）；`clear_segment_slot_marks` 清两种位图并 `debug_assert!(exec_slot_masks_consistent)`；exec 暂存/接管/提交改用掩码方法；`segment_pool_stats()`（test）观测 `(live, pages_in_use, retired)` |
| `arch/x86_64/kernel/src/gate.rs` / `launch.rs` | `private_exec_segments.count_ones()` → `.count()`（两处调用点适配 `SlotMask`） |
| 测试 | 更新受影响既有测试：`orphan_segment_reclamation_destroys_unreferenced_user_segment` 由墓碑 `Some(inactive, generation+1)` 改为 `segment_at(1).is_none()` + `slot_free` + 身份表 `slot_generation==Some(旧代次)`（偏差登记：墓碑不再占对象存储）；掩码测试改 `SlotMask` API；新增 P3 反例见下 |

## 新增/更新宿主反例

| 测试 | 覆盖 |
|---|---|
| `arena::tests::*`（13 项） | 页逐一增长、满页/满槽拒绝不改状态、空页最后对象释放恰好一次（正逆序/重复释放）、跨页回收再增长、身份/存储分离、代次耗尽退役不回绕、初始化失败无残留、`activate_at/update_index/release_index` 代次单调、`SlotMask` 跨字(63/64/65/127/128 边界)与包含关系 |
| `p3_segment_pool_grows_by_page_and_reclaims_empty_page` | image 段占槽后 1..16 槽填满 page 0 / 跨页启用 page 1；释放 page 1 全部对象后页归还；再激活先填回 page 0 空格并代次递增；填满后重新启用 page 1 |
| `p3_released_segment_slot_never_revives_identity_and_ids_stay_monotonic` | 释放槽后对象存储消失、旧 id 不命中、id 水位不回退；槽复用代次 1→2，新 id 可查旧 id 仍不命中 |
| `p3_slot_reuse_clears_cross_word_exec_masks_and_keeps_subset_invariant` | 槽 63/64/65 两种掩码同时置位→统一清零且 `staged⊆private`；staged 单独置位时包含断言失败 |
| `p3_segment_table_scales_to_128_slots_and_reports_pool_exhaustion` | 128 槽填满后 8 页在用，`reusable_segment_index/alloc_segment_slot` 返回 None、无额外槽可激活；释放一槽复用（代次→2）；释放整页 16 槽后页数减一 |
| 原有 `stage5_segment_table_exhaustion_is_atomic` 等 656 项 | `segment_count=MAX_SEGMENT_OBJECTS`（128）仍原子返回 `CapacityExceeded`；既有 W7 形状用例、exec staged 用例与 P5 用例通过 |

## 命令与结果

| 命令 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `CARGO_TARGET_DIR=/tmp/r1-p35-target cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline arena::tests` | 本次实跑（隔离副本） | 退出 0：13 passed / 0 failed | host 单测 |
| `CARGO_TARGET_DIR=/tmp/r1-p35-target cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline` | 本次实跑（隔离副本） | 退出 0：656 passed / 0 failed / 1 ignored（含 P5 6 项 + P3/arena 新增） | host 单测（x86_64 内核 crate） |
| `... budget -- --nocapture` | 本次实跑 | `BootstrapState=13,224 B`（≤13,312 守卫）、`FrameRegistry=28,328 B`、`SegmentFrames=1,208 B` | 尺寸守卫 |
| `cargo check --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --offline` | 本次实跑 | 退出 0（生产 lib 编译通过） | 编译 |
| QEMU / W7 / 默认套件 / `cargo xtask lint` / 完整 workspace / `docs.py` / Lean | 未运行 | 由 lead 在共享树收口后合入并串行执行 | 限制 |

**失败记录**：P3 过程中 `orphan_segment_reclamation_destroys_unreferenced_user_segment`
按旧墓碑语义读 `segment_at(1).unwrap()` 失败一次（已按新语义更新并记录偏差）；
`p3_segment_pool_grows...` 首次对“回收后新对象先填已启用页空格”期望写错（两次修正测试
预期，实现未改）；其余 656 项一次通过。

**QEMU 运行建议（lead 串行）**：合入后运行
`PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-process W7`
两轮（预期先成功创建 6 个 149 页压力段，再大映像部分分配失败 ENOSPC 并回滚；段对象
容量 64→128 不改帧向量/owner 上限，耗尽位置应不变）、
`PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test`
默认套件、`cargo run -q -p xtask --features shootdown-probe -- test-shootdown`（2/4 vCPU）、
`cargo run -q -p xtask --features smp-runtime -- test-smp-runtime`，以及
`cargo xtask lint`/`tcb`、`cargo test --workspace`。

## 限制与未覆盖

- 仅 host 证据；QEMU/W7 几何与镜像帧预算未验证。内核 `.bss` 因 `SEGMENT_POOL`
  （128 槽 × Option<SegmentObject>，约 162 KiB/区段）与 P5 `SEALED_HISTORY_ARENA`
  增大，需 lead 构建默认/专用镜像确认 `MAX_IMAGE_FRAMES=2304` 与启动正常；若镜像帧
  超限须先回退/调整候选（不得静默放宽 image 上限）。
- 池身份代次与 `SegmentObject.generation` 是两套代次：抽象 Segment 身份仍由单调
  `id`（水位不从存储回退）+ 旧 cap 目标代次拒绝保证；池身份代次保护槽级句柄/诊断。
- `set_segment_at(Some(...))` 对存活槽是替换值（测试/平台追加帧）；生产创建路径先
  `segment_slot_writable` 预检；无额外锁，仍由全局状态锁串行化。
- P2 的“并发最后对象释放”仍以状态锁串行化模拟（两次释放只结算一次），非真实多核
  并发 allocator；归档/P3 均无跨核并发测试。
- 帧向量仍为原实现（未分页化）；`ExternalSlots` 碎片限制保持原契约；`MAX_SEGMENT_OBJECTS`
  增长到 128 未以 QEMU 长时压力验证高水位；组织级独立复核未完成；R1/P3 保持开放。

## 后继关系

- 前序：[P0 容量审计](2026-12-27-stage7-1-r1-p0-capacity-inventory.md)、
  [P4/P3 后继](2026-12-27-stage7-1-r1-p4-domain-billing-and-p3-mask-patch.md)、
  [P5 历史归档实施](2026-12-27-stage7-1-r1-p5-history-archive.md)。
- 待办：lead 合入隔离副本补丁并在干净候选复跑 W7/默认套件/SMP/shootdown/lint；
  joint 的 `R1P6` 同镜像探针使用新容量 128 与 `SlotMask<2>`/分页池观测。
