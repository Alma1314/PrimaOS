---
id: report-stage7-r5-cosir-semantics-20261227
kind: report
authority: scoped-semantics-alignment-and-model-review
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# 阶段 7.1-R5：COSIR 条款、内核实现与 Lean 命题的一一映射与偏差裁决

## 结论与范围

本片回应 7.1 计划 R5「COSIR 与实际内核语义偏离」：

1. 建立原语条款 → cosir 操作 → 共享/平台实现 → Lean 命题与遗漏项的映射，并按 V0–V5
   六列登记证据、缺口与不适用理由（§一）。
2. 用同一组输入对照授权、撤销、槽位复用、分配失败的返回值和状态差异：新增 cosir
   宿主测试 `cosir/tests/r5_semantics.rs`（5 项通过）与 Lean 模型
   `Formal.AuthoritySlot`（31 条定理），与内核 20 项命名宿主测试及完整
   `prima-x86_64-kernel --lib` 619 项（1 ignored）在同一干净基线 `fbcec8c` 上对照（§二、§三）。
3. 逐项裁决偏差：可接受的表示/优先级差异、已登记的偏差 `ISSUE-REVOKE-CONTAINER-001`、
   以及必须列为未证明项的字段（§二）。
4. 重放受影响证明并扩展 Rattle 变异：`Checks/Incarnation.lean` 补齐 2 条遗漏审计
   （14/14）；`scripts/check_handle_refinement.py --mutation-test` 从 1 种扩展为 3 种变异
   （generation 复位 1、耗尽时复位 1、构造器接受 generation=0），三者均在证明步骤被拒；
   过期输入探测退出 1（§四）。
5. G7/G8 复核索引的 7.1 增量登记与九轨/组织级缺口复核（§五）。

**结论边界**：全部运行均为 harness 内宿主/Lean 证据，**不是组织级独立复核**；不勾选
阶段 7、7.1 或任何九轨条件；未运行 QEMU、完整 workspace、lint、`docs.py build/check`
或提交（由 lead 串行）。新 Lean `Checks/AuthoritySlot.lean` 尚未列入 `scripts/ci.py`
`formal` 元组，精确补丁见 §四，由 lead 合入。

## 基线与输入

- 代码基线 `fbcec8c`（父 `0fa3510`；lead 已将 7.1-A 基线清单合入）。写作期间其他成员
  将共享树 `HEAD` 推进到 `abd98f8`（7.1-A..D 与 R1–R7 提交），均未触及本片 owned 文件
  （`git log fbcec8c..abd98f8 -- lean/Formal.lean lean/Checks/Incarnation.lean lean/README.md
  scripts/check_handle_refinement.py cosir/tests/r5_semantics.rs lean/Formal/AuthoritySlot.lean
  lean/Checks/AuthoritySlot.lean` 为空）。开工/收尾工作树含其他成员未提交改动
  （`libos/linux/**`、`prima-runtime/src/recovery/requests.rs`、r1/r2/r3/r6/r7 新报告与
  specs 等），**不属于**本片证据，亦未据此声称通过。
- 本片 owned 改动：`lean/Formal/AuthoritySlot.lean`（新）、`lean/Checks/AuthoritySlot.lean`
  （新）、`lean/Formal.lean`（加 import）、`lean/Checks/Incarnation.lean`（补 2 条
  `#print axioms`）、`scripts/check_handle_refinement.py`（3 变异）、`lean/README.md`
  （R5 节）、`cosir/tests/r5_semantics.rs`（新）与本报告。未改 kernel、user、
  `docs/authority/`、`scripts/ci.py`、`Cargo.*`、生成目录或其他成员文件。
- 隔离验收副本（共享树混入他人改动）：基线 `fbcec8c` 经 `git archive` 到
  `/tmp/r5-base`（内核宿主测试）与 `/tmp/r5-verify`（叠加本片 6 个代码文件后跑 Lean/
  cosir/句柄细化）。overlay sha256：

| 文件 | sha256 |
|---|---|
| `lean/Formal/AuthoritySlot.lean` | `565a8e52c5119cc43f08f2156e592ce606d81be518511212c52294a59993ac78` |
| `lean/Formal.lean` | `f988ff3452c52eca4e215b53d4ba8f26df6a39016e44efad6f16f99d0676a914` |
| `lean/Checks/AuthoritySlot.lean` | `1ef60df62e9abd81625d16c05620d7e86168627e765c194700a7e1f69f560725` |
| `lean/Checks/Incarnation.lean` | `ba08bafe0efa11fcc09e2e7a83fbc604389bdce3cc1635ac70a6476890369d2d` |
| `scripts/check_handle_refinement.py` | `92d0eb794ce39cea63d9fea2afc3f804b912ca6672bd214d2edfc5fc30395176` |
| `cosir/tests/r5_semantics.rs` | `63a9064257696ec3b560e0abdd7a6994ed5290bdb54ddc9a37586563c8c1b1c3` |

- 工具链（实跑）：Lean `leanprover/lean4:v4.36.0`（elan 4.2.4，`LEAN_NUM_THREADS=2`）；
  宿主 Rust `nightly-2026-09-17`（`rust-toolchain.toml`）；句柄细化锁
  `lean/refinement/toolchain.lock.json`（sha256
  `3a97f41d5182fe6eba1d4f8dd986e9e6c05205f87fccd43482181bce83e9db7e`，Lean v4.36.0、
  Rust `nightly-2026-11-25`、Aeneas `nightly-2026.12.23-6aaefc2`）。
- 冻结输入哈希与 G7 报告一致：`kernel/src/handle.rs`
  `526cfcbfd073bdaf171d4ea87988704bfd075d1bdb27b7200483750dea1fbd59`；
  `lean/refinement/source.rs` `a55120205f1e089cbcc1a8a3cfa30944882fbca37e411dccf15308f9b68a9f4a`；
  `Refinement/Generated/{Funs,Types}.lean`
  `59621128b4ba10187ebefbba35698c4f0925b6c6b354b136031c7b763db2811a` /
  `e0cf40c612613b40d140af727b31f3c893396d58b32aefe9f8dff567bd65738b`；
  7-H 冻结输入 `cosir/src/a64_compat.rs` `6485a47d…67b66b7`、
  `cosir/tests/a64_compat.rs` `fcce04a3…ac54b0a8`、`arch/aarch64/abi/src/lib.rs`
  `4a3545fe…2bb9133e`、`xtask/src/aarch64.rs` `6d63cebd…73a2e0`；7-H 契约
  `904522bd…c6cec3`、7-H 报告 `84a9d295…b39986c`。
- 参考文档：[COSIR 原语规范](../../authority/cosir-primitives.md)、
  [Lean 映照契约](../../../lean/README.md)、
  [Rattle 提案](../specs/2026-12-23-rattle-design-adoption.md)、
  [G7 映照报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)、
  [G7/G8 映射与复核索引](2026-12-26-stage7-g7-g8-mapping-review.md)、
  [契约对齐报告](2026-12-27-stage7-contract-alignment.md)、
  [九轨缺口审查](2026-12-26-stage7-gap-review.md)、
  [7.1 合并计划](../plans/2026-12-21-stage7-1-consolidation.md)。

## 一、R5 六列证据映射（V0–V5）

列定义沿用[核心保障计划](../plans/2026-12-25-core-assurance.md) §01：**V0** Rust 测试、
**V1** COSIR 轨迹、**V2** Lean 不变量、**V3** Rust 源码细化、**V4** OSTD/硬件假设审计、
**V5** 跨组件验证。每格写证据入口/计数或缺口/不适用理由。行号按 `fbcec8c` 的
`git grep`（共享树漂移不影响符号本身）。

| 条款 / 原语 | COSIR 操作 | 共享 / 平台实现 | Lean 命题与省略项 | V0 | V1 | V2 | V3 | V4 | V5 |
|---|---|---|---|---|---|---|---|---|---|
| §14 Bootstrap / α 投影 | `abstract_ops::bootstrap`/`abstract_state` | `bootstrap.rs` 初始三根 Capability 与 Audit（`create_snapshot` 等） | `Formal.Bootstrap` 8 条（`bootedState_wellformed` 等）；无 `tasks`/vspace/Audit → 未建模 | kernel lib 619 通过（含 `snapshot_contains_exact_initial_authority`） | `lean_backtrace::bootstrap_parity_lean`、`abstract_ops` 单测 | Bootstrap 8 条公理审计（非 Checks 独立文件） | 无（仅 Handle 源细化） | 不适用：平台无关顺序迁移，OSTD 不入模型 | 宿主对拍；QEMU boot 未重跑 → 引用 7-0 报告 |
| §4.1–4.2 Capability 记录与 CDT | `abstract_ops::well_formed`/`derive_capability`、`authority::cap_derive` | `CapabilityRecordTable`/`CapabilityRecord.cap_id`（`bootstrap.rs:5043/6220`）、`validate_authority:4852` | `Formal.Derive` 2、`Forest` 3、`State.WellFormed`；`AuthoritySlot.derive_child_cap_id_ordered`；省略 `created_at` 载荷、并发 | `capability_derivation_enforces_permission_monotonicity`、`cap_id_ordering_stays_monotonic_across_slot_reuse` | `authority/tests` + `r5_semantics::authorization_outcomes_and_state_deltas`（5 项全过） | Derive/Forest 无独立 Checks（由 Formal.lean 构建）；`Checks/AuthoritySlot.lean` 31 条审计 | 无（句柄细化只覆盖 Handle::new/next_generation） | 不适用 | 宿主同输入对照（§三）；QEMU 未重跑 |
| §4.3 位置 / usable / stale token、§4.6 移动 | `authority::send/recv/ns_*`、`locations`/`capabilities` | `positions`（HeldByTask/HeldByKernel/InMessage/InNamespace）、`move_capability:8176`、`cap_view.rs` | `Formal.Location` 8、`Move` 15、`Container` 18；`AuthoritySlot` `authorize_*`；未覆盖 `HeldByKernel`/Process 共享空间/fork 本地别名 | `capability_move_and_drop_preserve_unique_location`、`destroyed_namespace_id_cannot_resurrect_stale_capability` | `authority/tests::namespace_bound_…`、`r5_semantics::drop…` | Move/Container Checks 15/18 审计通过 | 无 | 不适用 | 宿主同输入 |
| §4.4 `cap_derive` | `authority::cap_derive:130`、`abstract_ops::derive_capability:180` | `derive_capability:6220`、`allocate_capability_slot:5043`、`derive_capability_to_holder_in_slot:6310` | `Formal.Derive` + `AuthoritySlot` `derive_ok_*`/`derive_failure_preserves`/`derive_occupied_slot_rejected`/`derive_retired_slot_rejected`；省略 `AuditFull`/每域 headroom/类型检查（§6.2 排除容量） | `capability_derivation_enforces_permission_monotonicity`、`retired_slots_fail_dynamic_and_explicit_allocation_without_mutation`、`logical_cap_id_exhaustion_does_not_consume_a_slot`、`namespace_derivation_exhaustion_leaves_cap_id_and_audit_unchanged` | `authority/tests::derive_checks_authority_rights_and_id_exhaustion_atomically`、`r5_semantics::authorization…`/`allocation_failure…` | AuthoritySlot 31 条；Derive 2（构建通过） | 无 | 不适用 | 宿主同输入（错误类映射见 §二） |
| §4.5 `cap_drop` | `authority::cap_drop:332` | `drop_capability:5591`/`drop_capability_inner:5596`/`retire_capability:5638` | `Formal.Drop` 10（`drop_clears`/`drop_keeps_caps`/`drop_structural_fails`/`drop_wrong_holder_fails`/`drop_does_not_propagate`）；`AuthoritySlot.drop_*`；省略 Gate 预检与订阅终止 | `drop_capability_protects_the_live_structural_root`、`drop_capability_rejects_non_holder_and_unknown_handle` | `r5_semantics::drop_clears_single_position_keeps_child_and_protects_root`、`authority/tests` | Drop 10/10、AuthoritySlot `drop_failure_preserves`/`drop_ok_clears_slot`/`drop_structural_rejected` 审计 | 无 | 不适用 | 宿主同输入；Gate/订阅终止只 V0 |
| §4.5/§11.8 槽位 generation、容器句柄、Task cookie | （COSIR 无槽复用；`CapId` 单调不复用） | `CapabilitySlotTable:1756` `alloc:1803`/`free:1825`/`check:1841`；`Handle::next_generation`（`kernel/src/handle.rs:83`）；`task_cookie` | `Formal.KernelHandle` 12、`KernelHandleTable` 10、`Incarnation` 14（Checks 已 14/14）、`AuthoritySlot` `drop_then_reuse_generation`/`revoke_container_token_rejected`；省略全表最低槽策略/容量/并发 | `stale_handle_is_rejected_after_slot_reuse`、`exhausted_generation_retires_slot_and_never_revives_old_handles`、`handle_table_tests::table_traces…`、`reused_task_id_keeps_queued_and_held_old_target_tokens_stale` | `r5_semantics::cosir_ids_are_not_reused_while_kernel_slots_bump_generation` | Incarnation 14/14、KernelHandleTable 10/10、AuthoritySlot reuse 定理；Rattle 变异 3 种被拒 | **有**：`Refinement/Handle` 5 定理（Charon/Aeneas 抽取）；复放+3 变异+过期输入本片实跑 | 不适用：抽象表示 | 宿主同输入；QEMU 未重跑 |
| §4.7 撤销边界 / 内部子树撤销 | 无用户 `cap_revoke`；`ns_destroy:819` 删除条目位置 | `revoke_capability:8144`、`drop_task_capabilities:8228`、`ns_destroy:6928` | `Formal.Revoke` 36（`revoked_caps_desc`/`revoked_loc_outside`/`revoke_idempotent`/`revoke_preserves_wf` 等）+ `AuthoritySlot.revoke_*`；**`ISSUE-REVOKE-CONTAINER-001` 仍登记** | `revoke_crosses_retired_parent_without_touching_reused_slot`、`revoked_namespace_token_survives_slot_reuse_without_resurrecting_authority`、`revoked_message_token_is_delivered_without_resurrecting_authority`、`revoke_audit_full_preserves_the_subtree_positions_and_events`、`ns_destroy_*` | `r5_semantics::ns_destroy_retires_contained_token_without_touching_children`；`authority/tests` ns 测试 | Revoke 36/36、Drop 10/10、AuthoritySlot `revoke_retires_root_authority`/`revoke_container_token_rejected`/`revoke_preserves_outside`/`revoked_exhausted_slot_capacity` | 无 | 不适用 | 宿主同输入；QEMU test-revoke 未重跑（引用 7-D） |
| §4.8 受控 fork 继承 | `authority::inherit_fork_caps:165` | `check_fork_inner:13038`、`check_fork_inner` 退化到 `fork_tx.rs`、`cap_view.rs` | **Lean 无 fork 继承模型**（未证明项）；`Formal.Incarnation` 仅 cookie/session | kernel lib 619 含 fork 测试（如 `fork_capacity_failure_and_abort_leave_no_partial_process_or_mappings`） | `authority/tests::controlled_fork_inherits_non_derivable_tokens_and_rebinds_self_without_cdt_target_mismatch` | 缺口：无 §4.8 定理 | 无 | 不适用 | 宿主；QEMU 未重跑 |
| §5.1/§7.1–7.5 内存段 | `memseg_refine::{memseg_create:87, map_verified:285, unmap_verified:367, destroy_verified:424}`；**无 `memseg_protect`** | `bootstrap.rs` 映射、`vspace.rs`、`frames.rs` | `Formal.Memseg` 28、`Tlb` 31、`Cow` 25；省略 4 级页树/多页原子/`memseg_protect`/W6 全扫/SMP shootdown | kernel lib 619 含映射/帧测试 | `memseg_refine_tests` + lib 167 项 | Memseg 28/28、Tlb 31/31、Cow 25/25 审计 | 无 | **缺口**：仅模型抽象，不作 OSTD/PTE 审计；QEMU shootdown 未重跑 | QEMU 未重跑（引用 7-D/7-B） |
| §8.1–8.2 Task 生命周期 | `authority::task_destroy:810`；**无 `task_create`/`schedule`/`task_yield`** | `create_task`、`task_destroy`、`scheduler` | `Formal.Incarnation` cookie/valid/spawn；`AuthoritySlot` holder 空间；省略任务表容量/tombstone/调度 | kernel lib 619 含 task 测试 | cosir `task_destroy` 测试；`task_create` 缺口 | 缺口：无 `task_create` 保持性定理 | 无 | 不适用 | 宿主；QEMU 未重跑 |
| §9 Send/Recv | `authority::send:342`/`recv:463`：`enqueue_or_deliver` | `send_message_with_capabilities`、`IPC` 队列 | `Formal.Container` 18、`Subscription` 40；省略队列容量/顺序（`mailboxes VecDeque` 仅 cosir） | kernel lib 619 含 IPC/队列测试 | `authority/tests::{queued_send…, direct_send…, send_rejects…}` | Container 18/18、Subscription 40/40 审计 | 无 | 不适用 | 宿主；QEMU 未重跑 |
| §10 Timer | `events::timer_set:38`/`advance_time:107`/`timer_cancel:135`/`timer_destroy:164` | `timer_set`、`advance_time`、`timer_*` | **Lean 无独立 Timer 模型**（无 `Formal.Timer`）；`Subscription`/`Audit` 部分覆盖事件 | kernel lib 619 含 timer 测试 | `authority/event_tests`（lib 167 项内） | 缺口：Timer 仅 cosir/宿主 | 无 | 不适用 | 宿主；QEMU 未重跑 |
| §11 Namespace | `authority::{ns_bind:522, ns_unbind:563, ns_mount:634, ns_unmount:693, ns_resolve:721, ns_destroy:819}` | `ns_create/bind/unbind/mount/unmount/resolve/destroy`、`ns_entries`、`next_namespace_id` | `Formal.Container` 18（容器双向）；`AuthoritySlot` 撤销容器旧句柄；省略路径唯一/挂载环/`next_namespace_id` 历史扫描 | kernel lib 619 含 ns 测试（含 `ns_destroy_*`） | `authority/tests::{namespace_bound…, namespace_paths…, mount_*}`、`r5_semantics::ns_destroy…` | Container 18/18 + AuthoritySlot revoke 定理 | 无 | 不适用 | 宿主；QEMU 未重跑 |
| §12 异常源 / 订阅 / `exc_resume` | `ops::raise_exception:25`/`exc_resume:130`、`events::exc_*` | `exc.rs`、`fault.rs`、`pending_exc` | `Formal.ExcResume` 5、`Subscription` 40；省略 SRET 帧/异常源类型/恢复提交段的完整建模（见 README 已知不覆盖） | kernel lib 619 含异常测试 | `authority/event_tests`、`ops` 单测、`lean_backtrace::exc_resume_failure_parity_lean` | ExcResume 5（构建）、Subscription 40/40 审计 | 无 | 不适用 | 宿主；QEMU 未重跑 |
| §13 Audit / AuditQuery | `authority::audit:1133`、`audit`/`events_well_formed`/`provenance_well_formed` | `audit.rs`、`audit_append:12066`、`audit_can_append:12058`、Gate 审计 | `Formal.Audit` 21、`AuditQuery` 23；省略载荷完整性/容量/并发 | kernel lib 619 含审计测试（如 `revoke_audit_full_preserves…`） | `authority/tests::provenance_replay_rejects…` | Audit 21/21、AuditQuery 23/23 审计 | 无 | 不适用 | 宿主 |
| §15 设备 MMIO/IOPort/DMA/IRQ | **cosir 无设备对象模型**（缺口） | 设备表、`iommu.rs`、`authorize_device*`、`authorize_ioport` | **无 Lean 模型**（`DmaQuiesce` 仅抽象停止/完成）；省略 IOTLB/CCMD/寄存器/页哨兵/并发 | kernel lib 619 含设备/IOMMU host 测试 | 不适用：未建模 | 缺口：仅 `DmaQuiesce` 17 定理（受控抽象，非设备路径） | 无 | **缺口**：OSTD/IOMMU 硬件假设未在本片审计 | QEMU 未重跑（引用 7-D/7-F/7-G） |
| §21 WaitObject / 定向 upcall | `authority/wait.rs`（create/observe/wait/signal/destroy/alert/upcall_recv） | `gate.rs`、wait 表、upcall 队列 | **Lean 无 WaitObject 模型**（`gate.rs` cosir 私有模型仅 host） | kernel lib 619 含 gate/wait 测试 | `gate`/`wait` 宿主测试与 `stage6_gate` 集成（共 43+3 项通过） | 缺口：无 Lean WaitObject 定理 | 无 | 不适用 | 宿主；QEMU 未重跑 |
| §8.5 跨节点 / 远程 Task | `authority/remote.rs`（`node_create/attach/deliver/destroy`） | 无跨节点实现（POSIR v1 保留） | 无 Lean 模型 | 不适用：v1 未实例化 | cosir remote 单测（lib 167 项） | 不适用：v1 不产生 `InTransit` | 不适用 | 不适用 | 不适用 |
| §2.2/§6.2 配额与失败原子性 | 环境操作不验配额；失败返回 `State` 不变 | `AuditFull`/`CapacityExceeded` 预检；Gate 预检 | `AuthoritySlot.*_failure_preserves`、`Drop`/`Derive`/`Bootstrap` 的失败原子性；容量模型见 `Quota`/`QuotaPool`/`CpuQuota`/`SpaceQuota` | 全部 `unchanged()` 反例；`revoke_audit_full_…`；`capability_slot_capacity_is_enforced_across_domains` | `r5_semantics` 每个负例都断言整状态相等 | AuthoritySlot 失败原子性 + Quota 13、QuotaPool 16、CpuQuota 17、SpaceQuota 44（本轮全部复核） | 无 | 不适用 | 宿主；配额 G7 映射见 §五 |
| §3/§18 W1 身份表示（R5 专项） | cosir `CapId` 单调、`next_cap` u64；`fresh_cap` | `Handle = (index<<32)\|generation`；`CapabilitySlotTable` 槽复用；`CapabilityRecord.cap_id` 单调 | `KernelHandle` 12、`KernelHandleTable` 10、`Incarnation` 14、`AuthoritySlot` 31；整表最低槽/预留区间仅为过近似 | `initial_capability_handles_are_slot_and_generation_encoded`、`stale_handle_is_rejected_after_slot_reuse`、`cap_id_ordering_stays_monotonic_across_slot_reuse`、`logical_cap_id_exhaustion_does_not_consume_a_slot` | `r5_semantics::cosir_ids_are_not_reused_while_kernel_slots_bump_generation` | 上述 67 条定理（12+10+14+31）及全部 Checks 审计通过 | 仅 `Refinement/Handle` 5 条（源抽取）；整表未细化 | 不适用 | Rattle 首轮账本 + 3 变异 + 过期输入（§四） |

## 二、偏差逐项裁决与未证明字段

| 编号 | 差异 | 证据（`fbcec8c`） | 裁决 |
|---|---|---|---|
| R5-D1 | COSIR §3 ID 单调不复用 vs 内核槽位复用+generation | `handle.rs:40-90`；`bootstrap.rs:1756-1860`；`cap_id` 单调 `:5043`、`validate_authority:4894` 用 `cap_id` 验 §4.2 父子序 | **可接受表示差异**（§18 第 1 条授权表索引+generation 表示 opaque ID）。`AuthoritySlot` 证明复用后旧句柄 `stale`、`generation+1`、`capId` 父先于子。未证明整表分配策略/容量（`KernelHandleTable` 为过近似）。 |
| R5-D2 | 错误分类粒度不同：cosir `InvalidCap/NotHeld/RightsExceeded/IdExhausted` vs kernel `NoSuchCapability/StaleHandle/NotHolder/RightsEscalation/CapacityExceeded/AuditFull` | cosir `authority.rs:16-51,93-136`；kernel `bootstrap.rs:4821-4849,1924-1951`；`syscall.rs:495-525,590-608` | **契约允许**：§6.2.1 允许任适用错误；`Stale` 仅细化表示；`AuditFull`/`CapacityExceeded` 属 §2.2 排除的容量。映射表见 §三。 |
| R5-D3 | 检查顺序：kernel `authorize:5558` 先目标存活后 holder；`derive_capability:6220` 先 holder 后目标存活；`drop_capability:5591` 先 holder 后 structural | 两侧源码 + `AuthoritySlot` 分别镜像；cosir `authority.rs:101-136,332-339` | **契约允许**（§6.2：多错任选；稳定 ABI 另定优先级）。报告登记，未改实现。 |
| R5-D4 | 溢出边界差 1 个 CapId：cosir 可发 `u32::MAX` 再 `IdExhausted`；kernel `next_cap_id=u32::MAX` 即 `CapacityExceeded`，最大已发 `u32::MAX-1` | cosir `authority.rs:121-128` + 现有断言 `authority/tests.rs:103-107`；kernel `allocate_capability_slot:5043-5053` + `logical_cap_id_exhaustion_does_not_consume_a_slot:18363` | **登记为细化层溢出策略差异**（§3 要求溢出在细化层显式检查）。两者均无回绕、失败不变；建议在 kernel 注释或契约中写明 `u32::MAX` 为哨兵边界，未改 kernel（非本片 owned）。 |
| R5-D5 | holder 粒度：cosir/Lean `HeldBy(Task)` vs kernel `space_of(task)` Process 能力空间 + `cap_view.rs` 每进程本地句柄/fork 视图 | `bootstrap.rs:12083,12133`；`cap_view.rs`；`authority.rs` held | **未证明项**：Task→space 投影、fork 本地别名与跨空间授权不在此模型。宿主 619 项含相关测试；无 Lean 定理。 |
| R5-D6 | 容量/历史：COSIR 无界追加 `caps`/audit vs kernel `MAX_CAPABILITY_HISTORY=1280`、`MAX_CAPABILITIES_PER_SPACE`、`AuditFull`、`MAX_CAPABILITY_SLOTS=192/256` | `bootstrap.rs:1917-1930,5055-5065,12058-12068`；`revoke_audit_full_preserves_the_subtree_positions_and_events:15838` | **§2.2 排除，但失败原子性是 §6.2 义务**：归于 `capacity` 抽象；预检完备性未由 Lean 证明，仅 host 反例。 |
| R5-D7 | 撤销容器：kernel 删除位置并退休槽位、消息/Namespace 留旧句柄（不再可用）；cosir `ns_destroy` 移除条目位置但保留 Capability 记录；`Formal.Revoke` 保留 `InMessage/InNamespace` 位置并置 `active=false` | `bootstrap.rs:8144-8174,6928-6990`；`authority.rs:819-871`；`lean/Formal/Revoke.lean:177-197`；`revoked_message_token_is_delivered_…` | **已登记偏差 `ISSUE-REVOKE-CONTAINER-001`**：三者都拒绝旧 token 授权（`AuthoritySlot.revoke_container_token_rejected`），但容器状态不等价；W3/W4 容器生命周期等价性仍未证明。 |
| R5-D8 | Task ID 复用与全局 `next_generation` | `bootstrap.rs` `task_cookie:12297`、`check_fork_inner:13038`；`Formal.Incarnation` `spawn` 任意 generation | **开放缺口**：未证明全局计数器单调推出同 id 旧新 generation 必异或 `u32::MAX` 前界；单槽 cookie 模型只覆盖 `oldGen ≠ newGen` 前提。host `reused_task_id_gets_a_new_incarnation_cookie` 仅有限例。 |
| R5-D9 | `ns_destroy` 活动 Capability 偏差与 `Formal.Revoke` 非 HeldBy 保留 | `lean/README.md:12-16`；`Revoke` 36 定理 | **保持登记**：不经由 `AuthoritySlot` 证明提升为内核修复证据。 |
| R5-D10 | cosir/Lean 缺失原语：`task_create`、`memseg_protect`、设备 §15、WaitObject §21、Timer、fork §4.8、远端 §8.5 | §一表 | **未建模/未证明项**，不得从已有模型/测试推断其正确性。 |
| R5-D11 | `cosir/src/a64_compat.rs:37-42` 的 POSIX 命名的负 errno 常量 | R7 审计报告（`2026-12-27-stage7-1-r7-personality-boundary.md`）裁决 | **保留，不改名**（属 7-H 冻结契约 §3 的观察编码，非人格分派；改名需重审 7-H）。本片未改该文件，冻结输入哈希不变。 |

**受影响实现建议（交 lead/owner，不由本片改 kernel）**：
1. 在 `bootstrap.rs` 的 `next_cap_id`/`allocate_capability_slot` 注释写明“`u32::MAX` 为耗尽哨兵，最大已发 ID 为 `u32::MAX-1`”，或在契约 §18 细化要求中登记（R5-D4）。
2. `Authorize` 与 `derive_capability` 的错误优先级差异建议写入 `docs/architecture/interfaces.md` 或对应契约的“错误优先级”行（R5-D3）。
3. `Process` 能力空间/fork 本地别名与 `space_of` 建议在 Lean 映照契约中单列未建模字段（R5-D5），并在未来为 fork §4.8 增补模型。
4. 新 `Checks/AuthoritySlot.lean` 加入 `scripts/ci.py` formal 元组（精确补丁 §四）。

## 三、同输入返回值与状态差异对照

输入夹具与内核 `fresh_state()`/`fixture()` 对应：Caller=7（kernel `INIT_TASK_ID=1` 映射为整数持有人；测试中统一用单一持有人），cap 根/父=Segment 句柄/ID 2，Namespace 根=3，子槽=2 或下一空位，父代次=1，请求权限 `SegMapR`（3）/`Derive`（1）。

| 场景 | 输入 | cosir 结果与状态差 | 内核结果与状态差 | Lean 定理/锚 |
|---|---|---|---|---|
| 授权成功 | live 父、持有、含右 | `cap_derive`→`Ok(new)`；加 1 条 record、1 条 HeldBy、1 条 `CapabilityDerived`，父不变 | `derive_capability`→`Ok(handle)`；slot live、generation 取当前、`capId` 递增、record/history/position/audit 各 +1；`cap_id_ordering_…` 通过 | `AuthoritySlot.authorize_ok`/`derive_ok_handle`/`derive_child_cap_id_ordered` |
| 授权拒绝（错误持有者） | caller=2 对 caller=1 持有的 2 | `Err(NotHeld)`，状态完全不变（`unchanged` 断言） | `ParentNotHeld`/`NotHolder`（Syscall→EACCES），`retired_slots…`/`unchanged` 断言状态相等；`cap_drop` 失败不变 | `authorize_wrong_holder`、`derive_failure_preserves`、`drop_failure_preserves` |
| 目标已死 | 移除 Segment 1 后 | `Err(TargetDead)`，不变 | `Err(TargetDead)`（host `revoke…`/`bootstrap` 测试）；`cap_drop` 仍允许（stale token） | `authorize_dead_target` |
| 缺权限/权限越界 | 子缺 `Derive` 或请求超父 | `MissingRight`/`RightsExceeded`，不变 | `MissingDerive`/`RightsEscalation`（EACCES）；`capability_derivation_enforces_permission_monotonicity` | `authorize_missing_right`、`drop_structural_rejected` 等 |
| 撤销/丢弃 | drop 父 2；drop 根 3（structural）；ns_destroy 含子 5 | drop 父删其唯一位置并留记录；子仍可用可再派生；structural→`StructuralCap` 不变；重复 drop→`NotHeld` 不变；`ns_destroy` 删条目与 5 的位置，6 仍可用；旧 5 不能 authorize/derive（`NotHeld`） | `drop_capability`：位置删、槽退休 generation+1、record 移除、history 保留；子能力不受影响；structural 拒；重复 drop `NoSuchCapability`/`StaleHandle`；`ns_destroy` 移除条目并退休槽，子历史保留；`revoked_namespace_token…` 旧句柄复用后 `StaleHandle` | `Formal.Drop.drop_does_not_propagate`、`AuthoritySlot.drop_ok_clears_slot`/`revoke_retires_root_authority`/`revoke_container_token_rejected` |
| 槽位/ID 复用 | derive→drop→derive 同一槽 | 新 `CapId` 递增（5→6，不复用旧 ID）；旧 ID 无位置，`cap_derive`/`cap_drop`→`NotHeld`，记录保留 | 同一 `index` 复用，generation 1→2；旧句柄 `StaleHandle`，新句柄 `Ok`；`capId` 仍严格递增（`cap_id_ordering_…`） | `Incarnation.free_then_alloc_no_revival`、`AuthoritySlot.drop_then_reuse_generation`、`derive_makes_old_generation_stale` |
| 分配失败（槽占用/已退休） | 请求已 live 的槽；或 `generation=0`；或 `next_cap_id=u32::MAX` | 显式 `derive_capability`：`SlotOccupied`/`OrderViolation`/`NoDeriveRight` 不变；`cap_derive` 在 `next_cap=u32::MAX` 时先 `Ok(u32::MAX)` 再 `IdExhausted` 不变 | `CapacityExceeded`（槽满/退休/历史满/每域满/`cap_id` 哨兵）、`AuditFull`、`NoEnt`/`EACCES` 映射；`retired_slots_fail_…`、`logical_cap_id_exhaustion…` 均断言状态完全相等 | `AuthoritySlot.derive_failure_preserves`、`derive_occupied_slot_rejected`、`derive_retired_slot_rejected`、`derive_capacity_is_atomic`、`revoked_exhausted_slot_capacity` |
| 容器旧 token（撤销后复用） | revoke 根 1 后其槽被新 derive 复用 | （cosir 无 revoke；`ns_destroy` 后旧 ID 无位置 `NotHeld`） | 旧句柄 `StaleHandle`，新句柄 `Live`；消息旧 token 交付不复活授权（host） | `AuthoritySlot.revoke_container_token_rejected`、`Incarnation` 复用拒绝、`revoke_preserves_outside` |

**结论**：授权/撤销/复用/分配失败的**可观察接受/拒绝集合与失败后状态不变性**在 cosir、kernel
与 Lean 模型三者一致；错误名、优先级与身份表示按 R5-D1–D4 规则映射；容器内部状态
（R5-D7）与未建模字段（R5-D5/D8/D10）未声称等价。

## 四、受影响证明重放、变异与 Rattle 账本

### 命令与结果（本片实跑）

| 命令/输入 | 位置 | 退出/观察 |
|---|---|---|
| `elan run leanprover/lean4:v4.36.0 lake build`（`LEAN_NUM_THREADS=2`） | 共享树 + `/tmp/r5-verify` | 均 0；「Build completed successfully (62 jobs)」 |
| `lake env lean Checks/AuthoritySlot.lean` | 共享树 + `/tmp/r5-verify` | 0；31 条 `#print axioms` 仅 `propext`/`Quot.sound`（2 条无公理），**无** `Classical.choice`/`sorryAx`/native |
| `lake env lean Checks/Incarnation.lean` | 同上 | 0；现覆盖 14/14 定理（补齐 `alloc_slot_generation`、`freeSlot_at_live`） |
| `lake env lean Checks/{Drop,Revoke,KernelHandleTable,CpuQuota,SpaceQuota,Quota,QuotaPool,DmaQuiesce,Supervisor}.lean` | 共享树 + `/tmp/r5-verify` | 全部 0；10/36/10/17/44/13/16/17/36 条审计输出（`CpuQuota`/`SpaceQuota` 等无 `sorryAx`/native） |
| `python3 scripts/check_handle_refinement.py` | 共享树 | 0；5 条 `Refinement.Handle` 定理公理审计通过（`propext, Classical.choice, Quot.sound`），输出 `PASS Rust source extraction, generated-code freshness, refinement and axiom audit` |
| `RUSTUP_TOOLCHAIN=nightly-2026-11-25 python3 scripts/check_handle_refinement.py --mutation-test` | 共享树（约 1m07s）；隔离 `/tmp/r5-verify` **未完成**（环境：复制的 refinement `.lake` 缓存包解析停住，已中止） | 0；三条 `PASS source mutation (... ) rejected by Lean proof`：①generation 复位 1 → `Refinement/Handle.lean:38:2` `rfl` 失败；②耗尽时复位 1 → `:38:2` `rfl` 失败；③构造器接受 generation=0 → `:78:2` `split` 失败。日志 `target/handle-refinement-mutation.log`；共享树中该脚本/handle 源/生成物/锁均未被其他成员改动 |
| 过期输入探测：`git archive fbcec8c`→`/tmp/r5-rattle-stale`，叠加本片脚本，向副本 `kernel/src/handle.rs` 追加注释，运行副本脚本 | 隔离 | **1（预期）**：`source/extraction manifest is stale; review and use --regenerate`；生产清单未改 |
| `cargo test --offline --locked -p prima-cosir` | 共享树 + `/tmp/r5-verify` | 0；167 + 43 + 2 + 3 + **5（r5_semantics）** + 8 项全通过 |
| `cargo test --offline --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib` | `/tmp/r5-base`（fg `fbcec8c` 干净副本，编译 1m12s） | 0；`619 passed; 0 failed; 1 ignored`；§二引用的 20 项命名测试与 `handle_table_tests` 全部在列且通过 |
| `python3 scripts/docs.py self-test` | 共享树 | 见 §六（本片运行） |
| QEMU、完整 workspace、`cargo xtask lint`、`docs.py build/check`、提交 | — | **未运行**，交 lead 串行 |

一次命令笔误：曾尝试读取不存在的 `lean/Checks/Location.lean`（Checks 无该文件，退出 1），
不构成仓库失败，未计入证据。

### 提取入口、锁文件、定理依赖与复现

- 提取入口：`lean/refinement/source.rs`（`#[path = "../../kernel/src/handle.rs"]`）经 Charon
  `--start-from crate::make_handle --start-from crate::next_generation --preset=aeneas` →
  `handle.llbc` → Aeneas `-backend lean -namespace RustHandle` 生成
  `Refinement/Generated/{Funs,Types}.lean`；manifest 由脚本校验新鲜度。
- 锁文件：`lean/refinement/toolchain.lock.json`（sha256 `3a97f41d…e83e9db7e`；二进制
  `aeneas`/`charon`/`charon-driver` 哈希由脚本运行前逐一核对）。
- 定理依赖：`source_successor_refines`/`checked_successor_refines`/
  `source_release_generation_refines`/`source_successor_no_revival`/
  `source_constructor_refines` 均依赖 `propext, Classical.choice, Quot.sound`（脚本允许集）；
  新 `AuthoritySlot` 31 条仅 `propext`/`Quot.sound`（无 `Classical.choice`）。
- 复现命令（仓库根 / `lean/`）：
  `cd lean && LEAN_NUM_THREADS=2 elan run leanprover/lean4:v4.36.0 lake build`；
  `elan run leanprover/lean4:v4.36.0 lake env lean Checks/AuthoritySlot.lean`；
  `RUSTUP_TOOLCHAIN=nightly-2026-11-25 python3 scripts/check_handle_refinement.py --mutation-test`；
  `cargo test --offline --locked -p prima-cosir`。

### `scripts/ci.py` formal 元组补丁（由 lead 合入；本片未改）

`fbcec8c` 的 `checks` 元组（`scripts/ci.py:139-143`）已含全部 21 个既有 Checks；本片新增
`AuthoritySlot` 后需替换为：

```python
        checks = ('Audit', 'AuditQuery', 'AuthoritySlot', 'Container', 'Cow', 'CpuQuota',
                  'DmaQuiesce', 'Drop', 'Incarnation', 'KernelHandleTable', 'Memseg', 'Move',
                  'Quota', 'QuotaPool', 'RecoveryDedup', 'RecoveryUnknown', 'RecoveryWAL',
                  'Revoke', 'SpaceQuota', 'Subscription', 'Supervisor', 'Tlb')
```

更新后 `formal` 组为 `lake build` + 22 Checks + 句柄变异（现 3 变异，本地耗时约 1m07s；
CI 预算由 lead 复核）。

收尾时 baseline-handoff 报告已在共享工作树其 owned 文件 `scripts/ci.py` 加入 `'AuthoritySlot'`
并同步 `scripts/test_ci.py` 期望元组（未提交；其报告 `test_ci.py` 41 项 OK、`ci.py formal --plan`
24 步/3600s，本片未重跑该命令）；本片未修改这两个文件，正式登记与提交以 lead 为准。

### Rattle 首轮账本：`handle.next_generation`（7.1 同候选复核）

| 字段 | 记录（候选 `fbcec8c`） |
|---|---|
| 标识与结论 | `handle.next_generation`：抽取函数返回值与 32 位受检加一相符，`generation=u32::MAX` 返回 `None`（调用方永久退役槽位） |
| 输入与契约 | `kernel/src/handle.rs:40` `Handle::new` 拒绝 index/generation 为 0；`:83` `next_generation`；sha256 `526cfcbf…1fbd59`，与 `source-manifest.json` 一致；自 G7 快照（`6a35b06`）未变（`git log` 最近改动为 `6c2186d` 工具链升级前布局提交） |
| 直接依据 | `Refinement/Handle.lean`：`source_successor_refines`、`checked_successor_refines`、`source_release_generation_refines`（以抽象释放成功为前提）、`source_successor_no_revival`、`source_constructor_refines` |
| 信任假设 | Rust 前端 nightly-2026-11-25、Charon `bea3fcc27f…`/Aeneas `nightly-2026.12.23-6aaefc2` 及其 Rust core 模型、Lean v4.36.0 内核、公理审计允许 `propext`/`Classical.choice`/`Quot.sound`；QEMU 不参与 |
| 未覆盖 | 槽位表全部调用点、并发回收、机器码/硬件；辅助函数无独立 COSIR 调用号；`Formal.KernelHandle` 单槽抽象；`scripts/check_handle_refinement.py` 是本条目的检查器（本片扩展变异，已重放） |
| 重放与时效 | **本轮已重放**：正例退出 0、五条定理审计通过、3 种变异均由证明拒绝（日志见上表）、过期输入隔离副本退出 1。输入/生成物/锁/模型/定理哈希与上轮一致，因此结论对本候选有效；检查脚本扩展属变更项，已在本候选重跑并记录。**重审触发**：`kernel/src/handle.rs`、`lean/refinement/source.rs`、生成物、锁文件或 `Refinement/Handle.lean` 任一哈希变化 → 标记待复验并重跑 |

## 五、G7/G8 映射与复核索引（7.1 复核增量）

### 7.1 同候选复核结论

- 在 `fbcec8c`（+本片 owned overlay）上重放：Lean 构建 62 jobs；21 个既有 Checks 中的
  受影响集合（Drop/Revoke/Incarnation/KernelHandleTable/CpuQuota/SpaceQuota/Quota/QuotaPool/
  DmaQuiesce/Supervisor）全部 0；句柄细化正例+3 变异 0/0；cosir 宿主 170+ 项通过；内核
  `prima-x86_64-kernel --lib` 619 通过（1 ignored）；Rattle 首轮账本见 §四。
- **变化项单列并标待复验**（不以旧输入通过替代）：
  1. `scripts/ci.py` formal 元组在 `fbcec8c` 已包含 `CpuQuota`/`Incarnation`/`SpaceQuota`/
     `DmaQuiesce`（G7/G8 报告记录的 `9e5e189` 缺口已由前序提交闭合）；新增
     `Checks/AuthoritySlot.lean` **待 lead 插入元组**，插入前该 Checks 不在 CI formal 组。
  2. 本片更动 `lean/Formal.lean`（+import）、`lean/Checks/Incarnation.lean`（12→14）、
     `scripts/check_handle_refinement.py`（1→3 变异）、`lean/README.md`；需 lead 提交后重算
     `source_identity` 并按 docs/catalog 登记。
  3. `fbcec8c` 之后其他成员已提交的 `abd98f8` 等 7.1-A..D / R1–R7 变更以及收尾时未提交的
     `libos/linux/**`、`prima-runtime/src/recovery/requests.rs`、r1/r2/r3/r6/r7 报告与 specs
     **不属于本片候选**（本片 owned 文件未被这些提交触及）；任何最终 7.1 候选须在合并后
     整体重跑受影响宿主/Lean/QEMU 证据（待复验）。
  4. QEMU 全套（BIOS/domains/aarch64 等）与完整 workspace/lint 本片未跑 → 阶段 1–6
     冻结行为与阶段 7 机器证据**维持待复核**，不声称同候选通过。
- 架构借鉴（Haiku/seL4/Genode）提案仅为参考，不新增 7.1 实验、范围或门槛（沿用 lead 口径）。

### 逐轨索引（R5/G7/G8 对照；细则见 [G7/G8 报告](2026-12-26-stage7-g7-g8-mapping-review.md) §1/§5/§8）

| 轨 / 门 | Lean 假设与生产字段（本轮核对） | 候选 / 复现输入 | 失败反例（保留） | 边界 / 结论 | 组织级独立复核 |
|---|---|---|---|---|---|
| 7-0（G6/G8） | `Checks` 21+1、句柄细化锁与 3 变异；`SpaceQuota`/`CpuQuota` 计数与生产常量不对齐（见 G7） | `fbcec8c`；`ci.py formal` 23 步 + 本片新增 1 Checks | 历史：线程上限、工具路径、缺 qemu-aarch64、G6 非干净 runner | 仍缺十组干净候选/制品/G6 阈值；7.1 同候选完整重跑缺 | **未做** |
| 7-A（G1/G3） | 无专用 Lean 模型；`proxy.rs:299` 与 `Store` 内层宿主 | 宿主 `proxy` 9 项（引用）；本片未重跑 | 旧会话/错误策略负例保留（R5/7-A 报告） | Store ring3 真实到达仍缺；host 619 通过不替代 | **未做** |
| 7-B（G2/G6） | `Tlb` 31、`CpuQuota` 17（无多核并发 tick 假设）；`tlb.rs`/`preempt.rs` 生产字段 | R7 工具 40/13（引用）；本片未跑 60 轮 | 首次 4 核 TLB 确认超时保留未定根因 | 曲线/离散度/门槛未冻结；2/4 核 QEMU 未在本片重跑 | **未做** |
| 7-C（G3/G7） | `CpuQuota` 17、`SpaceQuota` 44、`Quota` 13、`QuotaPool` 16；`CpuQuota`/`SpaceQuota`/`QuotaPool` 全部 Checks 本轮 0；生产 `quota.rs` 常量 | R5 报告命令（引用）；本片仅复核 Lean/映射 | 首次阈值/64 槽先耗尽、4081 字节先于 4096 请求等保留 | 生产首个限制点/QEMU 对账未在本片重跑；`add_committed`/禁用模式未建模 → G7 边界维持 | **未做** |
| 7-D（G4/G7） | `Revoke` 36、`Drop` 10、`Incarnation` 14（本轮补齐 Checks）、`Tlb` 31、`Memseg` 28、`DmaQuiesce` 17、`AuthoritySlot` 31（新）；生产 `bootstrap.rs`/`iommu.rs`/`driver_recovery.rs` | 本片：Incarnation/Revoke/Drop/AuthoritySlot Checks 0；cosir r5 5；kernel 619；`ISSUE-REVOKE-CONTAINER-001` 映射 | `test-revoke` 敏感实验失败 `status=60`、`ns_destroy` 偏差、DMA 失效分别延迟缺夹具等保留 | CCMD/IOTLB 分别延迟 QEMU、管理器死亡最终释放、并发撤销矩阵仍缺；`Revoke` 容器等价未证 | **未做** |
| 7-E（G1/G5） | 无 Lean 模型；R4 仅 host `DynamicApp`/`ServiceReadyGate` | 白名单 v2 与装载证据（引用）；本片未跑 | 绑定失败/TLS 恢复失败记录保留 | 真实动态应用跨驱动死亡续行、QEMU 续行接线仍缺 | **未做** |
| 7-F（G2/G4/G5） | `DmaQuiesce` 17（抽象，无 IOTLB/CCMD/页哨兵）；`Memseg` 28 | 7-D/F/G 报告引用；本片未跑 QEMU | VT-d 读权限错误、旧双域超时等保留 | 真实迟到写、失败终态 QEMU、物理断电持久仍缺 | **未做** |
| 7-G（G3–G5/G7） | `RecoveryWAL` 1162、`RecoveryDedup` 27、`RecoveryUnknown` 11、`Supervisor` 36、`DmaQuiesce` 17、`Incarnation` 14；生产 `recovery/*`、`driver_recovery.rs`、`lib.rs` | G7 报告与 R1–R4 报告引用；本片复核相关 Checks 0 | 五窗口/未知不重放反例、L1–L4 失败记录保留 | `Formal.*` 不建模客户端快进/`Producer` 事务/`receive_store` 有界等待/R4 host 模型；Ready 仅探针完成；组织级复核缺 | **未做** |
| 7-H（G2/G8） | 无新 Lean 定理；冻结 61 观察、`a64_compat::reference_trace()`；`R7` 裁决保留 a64_compat errno 命名 | 冻结输入哈希本轮重算一致（§基线）；`cargo test -p prima-cosir --test a64_compat` 在 170+ 项内通过 | 旧脏树 `target/ci/aarch64` 不得充当候选证据 | 本片未跑 `test-aarch64` QEMU；单核四类机制范围维持 | **未做** |

**整体签署缺口**：九轨正式退出 **0/9**（组织级独立复核未做，本片/任何 harness 内互审均不
冒充）；阶段 7 未签署；阶段 7.1 未启动/未勾选；7.1-R5 关闭仍待：lead 合入 `ci.py` 元组、
提交本片产物、7.1 候选完整重建与 QEMU/lint/workspace 复核、以及**组织级独立复核**。

## 六、失败、反例与限制

- 本片新增/重放中的失败均为**预期拒绝证据**：3 种句柄变异被 Lean 证明拒绝；过期输入
  副本退出 1；均保留日志路径与拒绝位置，未用后续通过改写。
- 初次隔离 `/tmp/r5-verify` 运行句柄细化时因缺少 `.lake/packages` 缓存尝试联网取
  mathlib 失败（退出 1，`GnuTLS recv error`）；补齐指向已锁定工具链包的本地符号链接后
  重试，`lake build` 卡在 `git rev-parse --verify <mathlib rev>` 的包解析（低 CPU 等待），
  本片中止该隔离探测并如实记录：句柄细化正例+3 变异证据来自共享树（对 `kernel/src/handle.rs`、
  `lean/refinement/**` 与脚本均无他人改动）；隔离副本完成 Lean 构建 62 jobs、11 个 Checks、
  cosir 全量宿主测试。属环境/缓存差异，不改写历史失败。
- `docs.py self-test`：本片实跑退出 0（`PASS`）；未运行 `docs.py build/check`（lead 串行）。
- 限制：Lean 模型均为各自抽象/可执行状态机，除 `Refinement/Handle` 外无 Rust 自动提取
  细化；`AuthoritySlot` 不建模 §二列出的容量/Process 空间/fork 视图/并发/审计预检/
  Gate 丢失；UArt/QEMU/硬件证据未在本片重跑；`bootstrap.rs`/cosir 行号以 `fbcec8c` 为准，
  共享树漂移需重查；平台内核和其他成员未提交改动不属本片证据。

## 阶段/profile 影响

不修改阶段 7 九轨退出条件、白名单、profile、预算、门禁或任何勾选；不修改
`docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、
`docs/catalog.json`、`docs/architecture/catalog.md`、`scripts/ci.py` 或生成文件，由 lead
决定登记、catalog 重建与合并。

## 后继关系

补强 [G7 映照报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)、
[G7/G8 映射与复核索引](2026-12-26-stage7-g7-g8-mapping-review.md) 与
[九轨缺口审查](2026-12-26-stage7-gap-review.md) R5/R9，并采用
[R7 人格边界报告](2026-12-27-stage7-1-r7-personality-boundary.md) 对 `a64_compat`
errno 命名的裁决。重审触发：`scripts/ci.py` 元组、`lean/README.md`/`Formal.*`/
`Checks/*`、`scripts/check_handle_refinement.py`、`cosir/**`、`kernel/src/handle.rs`、
`lean/refinement/**` 哈希或内容变化；新候选提交；其它成员内核/用户态改动提交；组织级
独立复核启动或给出反例时。
