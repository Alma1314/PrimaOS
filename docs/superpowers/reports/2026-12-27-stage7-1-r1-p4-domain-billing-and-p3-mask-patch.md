---
id: report-stage7-1-r1-p4-domain-billing-p3-mask-patch
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-qemu-not-run
lifecycle: current
updated: 2026-12-27
---

# 7.1-R R1 后继子片：P4 域计费规则与 id 复用隔离、P3 共享掩码清零、P5 状态

## 结论与范围

本片承接已提交的 [P0 容量审计与 P1/P2 原型](2026-12-27-stage7-1-r1-p0-capacity-inventory.md)
（`a629d45` / `67fa8f3`），交付并已由 lead 复核合入：

- **P4 规则冻结与 id 复用问题的反例**：给出能力空间域 id（`cap_space`）被新 incarnation
  复用时串账/并域的具体代码路径反例，冻结"域 id 复用隔离"规则。
- **P4 已实现（owned `kernel/src/quota.rs`、`arch/x86_64/kernel/src/quota.rs`，提交
  `434dcad`）**：`CpuQuota::retire_domain(domain)` 与静态包装
  `quota::retire_domain(domain)`，在域 id 复用前清除旧代次 CPU 用量/节流状态；新增 3 项
  宿主反例（复用后同周期干净起算、满表退役腾槽、内核域/未知域幂等安全）。lead 复核：
  kernel quota 5 项、x86_64 quota 7 项通过。
- **P4 共享文件修改已合入（`bootstrap.rs`，提交 `2749bd7`）**：`domain_id_busy` 残留占用
  判定、`ensure_thread_slot`/`reclaimable_dead_task`/`task_create_mode` 复用点跳过 busy
  id 并调用 `quota::retire_domain`；新增 2 项 bootstrap 宿主反例
  （`domain_id_busy_skips_reuse_of_ids_with_resource_residue`、
  `task_create_reclaim_skips_busy_dead_domain_id`）。语义按实现：满表且无域残留时
  `ensure_thread_slot` 复用 Dead 槽，有残留时返回 `None`（fail-closed）；既有无残留
  reclaimable 测试不变。
- **P3 共享文件修改已合入（`bootstrap.rs`，提交 `2749bd7`）**：两种 Slot 掩码
  （`private_exec_segments` 与 `EXEC_STAGED`）在槽位复用/回收/销毁路径统一清零的
  `clear_segment_slot_marks` 助手；新增宿主反例 `clear_segment_slot_marks_clears_both_exec_masks`。
  P3 的分页对象池接入与 >64 槽位图迁移仍延后（需规格评审与 W7 复验），不扩大
  `MAX_SEGMENT_OBJECTS`、不放松守卫。
- **P5 状态**：按计划与 lead 口径，未获独立语义裁决前不覆盖/删除历史、不改
  `MAX_CAPABILITY_HISTORY`/`MAX_AUDIT_EVENTS` 或拒绝顺序；P5 选项对照见 P0 报告
  "P5 历史与审计方案对照" 节，本片无 P5 代码变更，**P5/R1 保持开放**。
- **P4 追加规则**：本报告冻结共享页/元数据槽/紧急保留的归属、预扣→初始化→发布逆序
  撤回、单域耗尽后他域进展口径（与 P0 报告一致，不新增门槛）。

**证据范围**：宿主单元测试与 owned 文件格式检查（成员聚焦实跑 + lead 复核）。**未运行**
QEMU、W7、`cargo xtask test`/`lint`/`tcb`、完整 `cargo test --workspace`、`docs.py` 或
Lean；由 lead 串行执行。不勾选阶段 7、7.1 或任何退出条件，不构成独立复核。

## 基线与输入

- 本片基线：`926ab06`；交付提交：owned 配额改动 `434dcad`，bootstrap P4/P3 合入
  `2749bd7`（lead，含 3 项新增宿主反例；`prima-x86_64-kernel --lib` 637 passed /
  0 failed / 1 ignored）。
- 成员 owned 改动：`kernel/src/quota.rs`、`arch/x86_64/kernel/src/quota.rs` 与本报告；
  `bootstrap.rs` 由 lead 按本报告 §A/§B 合入（成员未直接编辑共享文件）。P0 报告仅一行
  栈字节修正（648→656 KiB）及后继状态说明待 lead 随文档批次提交。
- 共享工作树混有其它成员改动（sched.rs、smp_runtime.rs、libos、xtask 等）；本片未触碰，
  也不把共享树记作干净候选。
- 计划与依据：[内核资源管理计划](../plans/2026-12-25-kernel-resource-management.md) 的
  P3/P4/P5；[P0 容量审计报告](2026-12-27-stage7-1-r1-p0-capacity-inventory.md)；
  [7.1 联合回归计划](../plans/2026-12-21-stage7-1-consolidation.md)；
  [STAB-4f 段帧配额](2026-12-03-stab4f-segment-frames.md)；
  [7-C 配额收口](2026-12-20-7c-quota-completion.md)。

## P4 冻结规则（补充 P0 报告 §P4）

1. **数据帧**：按 `SegmentObject.owner_space`（创建时快照的能力空间域）计费；共享段被
   多个任务映射只计一次；内核创建路径归内核域 0，占全局物理/元数据但不占每域上限。
2. **页表帧**：按 VSpace 根所有者域计费（`root_domains`，每域 128）；全局 256；根转移
   整根迁移计数并先查目标域余量；未登记/内核根只受全局上限。
3. **紧急保留（16 帧）**：内核所有，不向任何域收费；普通数据帧不得低于保留阈值，
   仅页表/失效/回滚特权路径可取用；域配额检查始终先于取帧，保留不绕过配额。
4. **全局元数据**（对象槽、外部向量槽、owner 条目、root 槽）：当前为内核全局资源，
   不向域收费；接入分页对象池后按内核全局页配额在准入阶段预检，页内槽归入对象同域
   `owner_space` 归属并可追溯；共享页只计一次。
5. **阶段顺序与撤回**：准入/预检（审计预留、域余量、槽位/页配额）→ 取得资源 → 初始化
   （取帧后清零，分页池 `allocate_with` 先预检再初始化）→ 发布（写对象表/段表）→
   审计提交；任一步失败沿逆序释放已取得资源（`release_segment_frames` + 前缀清空、
   释放能力、释放审计预留），失败不写入对象表、不消耗槽代次。
6. **单域耗尽**：每域上限（段帧 1536、映射页 1536、页表帧 128、能力 64、任务 8、审计
   14336/域与全局 `MAX-1024`、队列 16/域）拒绝只作用于该域；其它域在全局余量内继续。
7. **域身份复用隔离（本片冻结并实现 CPU 配额部分）**：
   - 能力空间 id 是计费域身份（`Process.cap_space`，线程/fork 同域合并）。
   - 一个曾被用作域 id 的 Task 编号，只有在**没有现存 Process 以该 id 为 `cap_space`、
     且该 id 名下没有残留计费占用**（活跃段 `owner_space`、页表根 `root_domains`、
     逻辑 vspace 映射页、该域排队消息、该域持有能力）时才可被新任务/fork/线程复用；
     否则跳过该编号；没有可复用编号时按 `CapacityExceeded` fail-closed，不得把旧账
     带入新域或把两个域合并。
   - 复用发生时须退役旧 CPU 配额槽（`quota::retire_domain(id)`），使新同 id 域从零
     用量起算、不继承旧代次节流。
8. **拒绝顺序**：任何可失败路径先预检后修改；拒绝不得产生无记录副作用（审计预留在
   提交失败时释放）。

## 反例：域 id 复用的串账与并域（代码路径）

当前 `bootstrap.rs` 路径：

1. `ensure_thread_slot`（fork/线程创建选新 id）在 `next_free_id()` 用尽后回收 `Dead`
   任务的编号；`reclaimable_dead_task` 也会返回 `Dead` 编号供 `task_create_mode` 复用。
2. `fork_create_inner` 对 `create_process(new_id)` 得到的新 Process 设
   `cap_space = new_id`；`thread_create_inner` 对无 Process 的调用者用
   `create_process(caller)` 设 `cap_space = caller`；`task_create_mode` 对
   `create_process(new_id)` 同样以新 id 为域。
3. `SegmentObject.owner_space` 是创建时的 `task_domain(creator)` 快照；域计费
   `space_segment_frames(space)` 与页表帧 `table_frames_in_space(space)` 按该整数 id
   现算；`CpuQuota` 槽也按整数 id 索引；`audit_domain_arena` 按 `domain = task id` 索引。
4. 因此一旦旧域（如 id 5 的任务，其段/页表/映射或队列残留仍在）的编号被
   `ensure_thread_slot` 或 `reclaimable_dead_task` 复用为新任务/fork 子域：
   - 新同 id 域 `space_segment_frames(5)` 会把旧段帧计入自身额度（串账，可能导致
     新域被早拒，或旧域销毁时扣到新域）；
   - 若旧 Process 仍以 5 为 `cap_space`（例如旧域的其它线程仍活、而 id 5 的 task 记录
     已为 Dead 并被回收），新 `create_process(5)` 的两个域合并为同一 id，配额与审计
     域预算共享；
   - `CpuQuota` 槽按 id 复用：同 100 ms 周期内旧代次已超预算时，新同 id 域会被
     旧用量节流（`throttled(5)` 为真）。
5. 现有测试未覆盖"Dead id 仍被域占用/残留引用时被复用"的组合；`reused_segment_storage_never_revives_an_old_capability_or_wraps_identity`
   只覆盖槽位复用与句柄代次，不覆盖域 id。

## P4 已实现部分（`434dcad` owned 配额 + `2749bd7` lead 合入 bootstrap）

| 文件 | 内容 | 提交 |
|---|---|---|
| `kernel/src/quota.rs` | `CpuQuota::retire_domain(domain) -> bool`：域 0 与未知域返回 `false` 无副作用；找到槽后前移去尾并清空；`used`/`throttled` 对新同 id 域从零起算，满表时腾出槽位。新增 2 项 host 测试 `reused_domain_id_starts_clean_after_retire`、`retire_frees_a_saturated_slot_for_a_new_domain` | `434dcad` |
| `arch/x86_64/kernel/src/quota.rs` | `pub fn retire_domain(domain: u32) -> bool` 包装 `LIVE` 静态账本（内核域 0 直接拒绝）；新增 host 测试 `live_retire_domain_is_kernel_safe_and_does_not_touch_other_domains`（不推进 `NOW_NS`，避免干扰既有 `probe_cpu_quota` 的周期假设） | `434dcad` |
| `arch/x86_64/kernel/src/bootstrap.rs` | `domain_id_busy`、`ensure_thread_slot`/`reclaimable_dead_task`/`task_create_mode` 跳过 busy id 并在复用点 `crate::quota::retire_domain`；新增 host 反例 `domain_id_busy_skips_reuse_of_ids_with_resource_residue`、`task_create_reclaim_skips_busy_dead_domain_id` | `2749bd7`（lead） |
| `arch/x86_64/kernel/src/bootstrap.rs` | `clear_segment_slot_marks(index)` 统一清 `private_exec_segments` 与 `EXEC_STAGED`，替换 `create_segment_object`/`reclaim_orphaned_segments_with`/`memseg_destroy` 三处单掩码清零；新增 host 反例 `clear_segment_slot_marks_clears_both_exec_masks` | `2749bd7`（lead） |

### 命令与结果

| 命令 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `cargo test -p prima-kernel-core --lib quota --offline` | 成员实跑（提交前） | 退出 0：5 passed / 0 failed（含 2 项新 `retire_domain` 测试） | host 单测（根工作区 kernel） |
| `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib quota::tests --offline` | 成员实跑（提交前） | 退出 0：7 passed / 0 failed（含 1 项新 live 包装测试） | host 单测（x86_64 内核） |
| `rustfmt --edition 2024 --check kernel/src/quota.rs arch/x86_64/kernel/src/quota.rs` | 成员实跑（先按同参数格式化） | 退出 0 | 格式 |
| `git diff --check -- kernel/src/quota.rs arch/x86_64/kernel/src/quota.rs` | 成员实跑 | 退出 0（`OWNED_DIFF_OK`） | owned diff 检查 |
| `cargo test -p prima-kernel-core --lib quota`（5 项）与 `--manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib quota::tests`（7 项） | lead 复核（`434dcad` 提交前） | 通过并提交 | host 单测（lead） |
| `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib`（bootstrap 补丁后） | lead 复核（`2749bd7`） | 退出 0：637 passed / 0 failed / 1 ignored；含 3 项新增 bootstrap 反例 | host 单测（lead） |
| QEMU / W7 / `cargo xtask lint` / 完整 workspace / `docs.py` / Lean | 未运行 | 由 lead 在干净候选串行执行；共享树混有其它成员改动 | 限制 |

P0 报告未提交的一行修正（栈字节 648→656 KiB）与后继状态说明留在工作树同一文档中，
由 lead 随文档集成批次登记/提交。

## 共享文件修改（已由 lead 按提案合入 `2749bd7`）

### A. `arch/x86_64/kernel/src/bootstrap.rs`：P4 域 id 复用隔离（已合入 `2749bd7`）

在 `impl BootstrapState`（`space_segment_frames` 附近，约 12200 行）新增：

```rust
    /// P4（7.1-R）：域 id 复用状态。旧 incarnation 仍有计费残留，或仍有现存
    /// Process 以该 id 为 cap_space 时，不得把该编号复用为新任务/fork/线程 id。
    fn domain_id_busy(&self, space: u32) -> bool {
        space != KERNEL_ACTOR
            && (self
                .processes
                .entries
                .iter()
                .flatten()
                .any(|p| p.cap_space == space)
                || self.space_segment_frames(space) > 0
                || self.space_mapped_pages(space) > 0
                || self.space_queued_messages(space) > 0
                || self.space_capability_count(space) > 0
                || crate::frames::table_frames_for_space(space).unwrap_or(0) > 0)
    }
```

`ensure_thread_slot`（约 12416 行）改为先跳过 busy 的空闲/Dead 编号，并在返回复用
编号前退役旧 CPU 配额槽：

```rust
    fn ensure_thread_slot(&mut self) -> Option<u32> {
        for id in (INIT_TASK_ID + 1)..MAX_TASKS as u32 {
            if self.tasks.find(id).is_none() && !self.domain_id_busy(id) {
                return Some(id);
            }
        }
        // 优先复用没有 cap 引用且域无残留的 Dead 记录；其它旧 token 依 incarnation 保持 stale。
        let mut fallback = None;
        for index in 0..self.tasks.count {
            let Some(task) = self.tasks.entries[index] else {
                continue;
            };
            if task.status != TaskStatus::Dead
                || self
                    .processes
                    .entries
                    .iter()
                    .flatten()
                    .any(|p| p.leader == task.id && p.thread_count == 0)
                || self.domain_id_busy(task.id)
            {
                continue;
            }
            if !self.cap_targets_task(task.id) {
                self.tasks.remove(task.id);
                crate::quota::retire_domain(task.id);
                return Some(task.id);
            }
            fallback.get_or_insert(task.id);
        }
        let dead = fallback?;
        self.tasks.remove(dead);
        crate::quota::retire_domain(dead);
        Some(dead)
    }
```

`reclaimable_dead_task`（约 12449 行）在跳过条件中同样加入
`|| self.domain_id_busy(task.id)`，并在 `task_create_mode`（约 8708–8722 行）改选空
闲 id、取得 `new_id` 后退役旧配额槽：

```rust
        let free_id = (INIT_TASK_ID + 1..MAX_TASKS as u32)
            .find(|id| self.tasks.find(*id).is_none() && !self.domain_id_busy(*id));
        // ... prefer_dead 分支不变 ...
        };
        crate::quota::retire_domain(new_id);
```

**合入后的 host 反例（`2749bd7`，3 项）**：`domain_id_busy_skips_reuse_of_ids_with_resource_residue`
（满表无残留时 `ensure_thread_slot` 复用 Dead 槽；活跃段仍归属旧域 id 时
`domain_id_busy(2)` 为真、`ensure_thread_slot()` 返回 `None` 且 Dead 槽保持未回收）、
`task_create_reclaim_skips_busy_dead_domain_id`（`reclaimable_dead_task()` 为 `None` 且
`task_create_reclaim` 返回 `CapacityExceeded`，不合并 `cap_space`）。既有
`reclaimable_dead_task` 相关测试（全表 Dead、无残留、无过程）行为不变：那里任务无域
占用，`domain_id_busy` 为假。CPU 配额退役的效果由 `434dcad` 的纯状态反例证明（复用后
同周期不继承节流、`retire_domain` 幂等）。

**已知限制（保留登记）**：`space_mapped_pages(space)` 通过
`task_domain(entry.task_id)` 归域；旧任务记录被移除后，其遗留 vspace 条目（若有）会
按 `task_id` 计而非按旧 `cap_space` 计，可能漏判。因此实现同时依赖"任务销毁时
teardown vspace 清空"的既有不变量；若后续评审认为不够，可在 `domain_id_busy` 追加
`self.vspace.for_each_entry(|e| e.task_id.get() == space)` 的显式扫描作为第二重检查
（成本：O(2048) × Dead 候选，仅在 id 复用路径，非热路径）。`audit_domain_arena`
按 `domain = task id` 计数，是累计历史（P5 范围），复用时不回退旧计数。

### B. `arch/x86_64/kernel/src/bootstrap.rs`：P3 两种 Slot 掩码一致性（已合入 `2749bd7`）

当前槽位复用 `create_segment_object`（约 9898 行）只清 `private_exec_segments`，
未清 `EXEC_STAGED`；`reclaim_orphaned_segments_with`（约 10908 行）与 `memseg_destroy`
（约 10961 行）同样只清前者。为让"槽位释放/复用一律清空两种掩码"成为单一入口，
在 `impl BootstrapState`（`reclaim_exec_segments` 附近）新增：

```rust
    /// P3（7.1-R）：槽位被释放/复用后两种 exec 掩码必须同时清零，
    /// 避免 EXEC_STAGED 残留把新段误判为不可回收的暂存段。
    fn clear_segment_slot_marks(&mut self, index: usize) {
        self.private_exec_segments &= !(1 << index);
        EXEC_STAGED.fetch_and(!(1 << index), core::sync::atomic::Ordering::SeqCst);
    }
```

把上述三处 `self.private_exec_segments &= !(1 << index);` 替换为
`self.clear_segment_slot_marks(index);`；`destroy_private_exec_segment` 与
`adopt_exec_segment` 中显式的两掩码更新保持不变（adopt 需保持 private 置位、staged
清零）。合入新增的 host 反例 `clear_segment_slot_marks_clears_both_exec_masks` 设置
槽 63 的两种掩码位后调用助手并断言两位均为 0；既有 exec 段用例
（`fragmented_exec_pool_preserves_order_neighbors_and_partial_rollback`、
`exec_vectors_reuse_only_their_own_run_and_keep_public_quotas`）在 `2749bd7` 的 637
项全量宿主测试中通过。**未扩大 `MAX_SEGMENT_OBJECTS`**；>64 槽需要位图数组迁移与
P2 对象池接入，需另做规格评审与 W7 复验，本片不实施。

### C. W7 / QEMU 建议（lead 串行）

- `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-process W7`
  两轮：预期先成功创建 6 个 149 页压力段，再令大映像部分分配失败（ENOSPC）并回滚；
  合入 P4/P3 补丁后 W7 路径不经过域 id 复用（single fork child id 不复用），预期事件
  不变；若出现提前拒绝或绕过失败，停止并调查。
- `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline`
  （合入 bootstrap 补丁后须仍 633+ passed）；`cargo test --workspace`；`cargo xtask lint`；
  `cargo run -q -p xtask --features driver-death-r4 -- test-driver-death-r4` 与
  `smp-runtime`/`shootdown-probe` 专项用于检查域/槽复用路径在接管与多核下无串账。
- 回退：P4 已实现部分回退 `kernel/src/quota.rs`/`arch/x86_64/kernel/src/quota.rs` 两个
  文件；bootstrap 补丁为独立小块（A 或 B 可分别回退），无 on-disk/wire 格式变化。

## P5 状态

**无代码变更，等待独立语义裁决。** 按 P0 报告 "P5 历史与审计方案对照"：
不覆盖/删除历史、不改 `MAX_CAPABILITY_HISTORY=1280`/`MAX_TRACE_CHAIN=1281`/
`MAX_AUDIT_EVENTS=16384`/拒绝顺序；P5 的比较（全量分页保留、可信归档、活动派生关系
与历史分离）与反例清单已交评审，所需可观测性（每轮净增长、稳态占用、耗尽预计点、
`audit_trace_into` 扫描成本）留待 lead 在 QEMU/长测上测量。获裁决前 R1 的 P5 项保持
开放。

## 阶段/profile 影响

不修改阶段退出条件、九轨/七项勾选、7.1 状态、profile、白名单、冻结错误码或默认镜像
冻结事件；不勾选任何项。新报告与目录登记由 lead 处理。

## 后继关系

- 前序：[P0 容量审计与 P1/P2 原型](2026-12-27-stage7-1-r1-p0-capacity-inventory.md)、
  [内核资源管理计划](../plans/2026-12-25-kernel-resource-management.md)。
- 已交付提交：owned 配额退役 `434dcad`；bootstrap P4/P3 合入 `2749bd7`（lead 复核：
  内核 lib 637 passed / 0 failed / 1 ignored，含 3 项新增宿主反例）。
- 仍开放：QEMU W7 两轮/默认套件/`cargo xtask lint` 由 lead 在干净候选串行复跑；P3
  分页增长接入与 P5 独立语义裁决保持开放；P6 与 R2–R7 及 B–D 在同一改造后候选上
  联合复核（清单见 P0 报告）。R1 不因本片提交而关闭。
