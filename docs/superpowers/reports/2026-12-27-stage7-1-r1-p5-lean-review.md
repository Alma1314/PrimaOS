---
id: report-stage7-1-r1-p5-lean-review-20261227
kind: report
authority: scoped-model-review-and-patch
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# R1 P5 历史归档草案审阅与 Lean 参考模型（隔离交付）

> 本文保留隔离交付时的状态。后续模型接入、主树公理检查及 CI 结果见[主树复验](2026-12-27-stage7-1-r1-master-validation.md)。

## 结论与范围

对 resources 在 `/tmp/r1-p35-iso`（基线 `8979254`）交付的
`docs/superpowers/specs/2026-12-27-stage7-1-r1-p5-history-archive.md`、
同名报告与 `arch/x86_64/kernel/src/bootstrap.rs` 改动逐条核对，并在隔离副本
`/tmp/r1-p5-lean-iso`（`git archive 8979254`）起草：

1. `lean/Formal/AuditArchive.lean`（初稿 23 条，修订后 25 条）+ `lean/Checks/AuditArchive.lean`；
   `lean/Formal.lean` 增加 import；`lean/README.md` 增加 P5 节与映照/边界表。
2. `scripts/ci.py` 与 `scripts/test_ci.py` 的 formal 元组更新建议（隔离副本内已应用，
   共享树由 lead/baseline-handoff 合入）。
3. 审阅结论、Rattle 账本/变异项与未证明字段（下文）。

**范围**：本片只跑宿主/Lean；未改共享工作树、未改 resources 补丁；未运行 QEMU、
完整 workspace、lint、docs.py build/check 或提交。结论是 harness 内审阅，**不是组织级
独立复核**，不勾选阶段/R1/P5。

## 审阅结论（按 lead 清单）

| 核对项 | 结论与证据（资源草案行号） |
|---|---|
| 拒绝无无记录副作用 | 通过（有边界说明）。`compact_retired_history:5297` 先 `verify_sealed_history()?`，再判定 `ArchiveFull`，均在写入前返回且不改活动历史/归档/槽代次/审计；6 项 `p5_*` 断言失败前后状态。**注意**：任务销毁触发处 `let _ = compact...`（`:9787`）静默忽略失败；成功压缩也不追加审计事件（契约声明的内部维护）。建议契约显式写明“失败静默、无 seal 审计事件”，并保留 `verify_sealed_history` 作诊断面。 |
| 审计预留/批量预检 | 实现未改审计路径（`audit_can_append*/reserve/release_reservation`）；`p5_archive_keeps_audit_reservation_and_rejection_semantics:23244` 断言压缩不改 count/reserved、reserve/release 仍成立。**建议**：契约补一句“压缩不消耗/不释放审计预留，也不追加事件”；补 1 项“活动历史满 + 审计域满同时成立时拒绝顺序与既有路径一致”的宿主回归（现有 P5 测试仅覆盖 1280 单独拒绝）。 |
| 1280+16384 拒绝顺序 | 源码 diff 未改任何既有派生/铸造/移动/销毁预检，顺序按构造保持；`p5_archive_full_fallback...:23140` 覆盖归档满后活动 1280 `CapacityExceeded` 且 `state == before`。**缺口**：未显式覆盖与 `AuditFull` 的交互优先级，建议补测。 |
| full Handle 边界 | 通过。`capability_history_record:5181`、`sealed_history_record:5230`、`parent_handle_of:5239`、`handle_used_by_live_chain:5269` 与 `slots.check` 全用完整 Handle（`==` 含 generation）；`p5_slot_reuse_and_old_handles...:23081` 验证同槽两代各命中自身、未注册更高 gen 返回 None。Lean `findRecord_sound`/`findArchived_sound`/`archivedQuery_ok_sound` 证明查询结果必携带被查 full Handle。 |
| 槽复用/旧句柄 | 通过；`audit_trace` 对已退休句柄仍 `InvalidCap`（测试 `:23067`），归档查询不参与授权。补充：`capability_history_len`/`sealed_history_len` 返回原始计数，不调用 `verify`；损坏归档下计数仍显示，需在契约注明“计数非完整性证据”。 |
| 归档满/篡改/截断/不可用 | 基本通过，**一处需改**：`HistoryArchiveError` 仅 `ArchiveFull/Tampered/Truncated`，没有 `Unavailable`；`capability_history_record`/`archived_audit_summary` 在验证失败时返回 `None`，与“句柄不存在”不可区分（测试 `:23202,:23215`）。建议二选一：①把查询改为 `Result<Option<Record>, HistoryArchiveError>`（模型 `archivedQuery_error_explicit/ok_sound` 即此接口）；②契约明确文档化 `None` 的歧义并要求诊断前先调用 `verify_sealed_history()`，且说明“归档不可用=完整性/容量失败”。篡改/截断检测、恢复后查询恢复、拒绝压缩不改状态均有测试。 |
| W13 逻辑追加不可变 | 审计日志完全未改（不删除/不改写/不重排/不追加），符合 W13 原文；能力历史是 §4.2 的 `caps` 逻辑追加表，密封把记录从活动 arena 原样搬到归档并保持 `capability_history_len`/按句柄查询不变（`p5_seals_only...:23054`）。**边界**：跨多轮压缩的归档顺序是封存轮次顺序而非全局 `created_at`/追加顺序（见 Lean `sealList_records` 仅证每轮相对顺序）；契约“保持原顺序”需限定为“每轮活动相对顺序”，或保存原序号并排序/验证。 |
| FNV 非密码学限制 | 契约/报告已声明仅完整性自检、不抗主动碰撞/重放；实现链含全部字段（含完整 Handle/target kind/device kind）。**提醒**：标题“可信密封归档”不应被解读为抗恶意篡改；本地攻击者可同步改写记录+全部摘要+最终摘要而通过校验；无外部锚/MAC。建议正文把“可信”限定为“自检”，并登记为未证明项。 |
| 并发未覆盖 | 契约声明由全局状态锁串行、`&mut` compact 且查询共享锁；本片未审计实际锁层级/关中断，模型单线程；无跨核并发压缩/查询 QEMU 证据。保持“未证明”。 |
| Store 循环依赖 | 实现只在内核静态状态内完成，不调用 Store/VFS/用户态（`compact` 调用点仅 `destroy_task_body`），设计上无归档先重建 Store 的循环；**未**做端到端故障/QEMU 证明。契约已列为限制；保留未证明。 |
| 审计摘要一致性实现 | `chain_audit_counts:5365` 与 `audit_trace_into:5568` 的统计规则目前逐支相同，但为两份重复代码；建议让 `audit_trace_into` 调用 `chain_audit_counts`（或加宿主对拍测试 `audit_summary(live cap) == archived_audit_summary(live cap)`），防止后续漂移。 |
| 触发与容量细节 | `HISTORY_COMPACT_WATERMARK=960` 仅任务销毁后机会式；归档满后不覆盖旧归档；活动历史 1280 + 归档 2560 的总上限受“仍有活链祖先不可密封”影响，长期耗尽点不是简单 3840；契约/报告“预计耗尽点=活动1280+归档2560”建议改为上界并说明分布影响。 |
| `MAX_TRACE_CHAIN` 截断 | `handle_used_by_live_chain:5276-5287` 超过 `MAX_TRACE_CHAIN` 步即 break；受活动历史 ≤1280 的既有不变量约束可达性，但未形式化 Rust 侧“活链祖先全在活动历史”前提；建议加注释/测试或登记为未证明前提。 |
| 性能/测试资源 | `sealed_history_record` 每次查询调用 `verify`（O(已密封)）；`parent_handle_of` 在压缩判定循环内也会触发，最坏 O(活动×归档×链)；`sealed_history_len`/`verify` 逐条重算。报告已声明成本随归档增长；建议在 P6/QEMU 前给出可接受预算法或压缩内先 verify 一次后用不重复校验的内部查找（语义上 verify 已保证快照一致，但需注意并发/锁假设）。 |

## Lean 模型与审阅发现的对应

`Formal.AuditArchive`（修订后 25 定理，公理仅 `propext`/`Quot.sound` 或 0 条，无
`Classical.choice`/`sorryAx`/native）覆盖：校验/容量/截断/篡改分支
（`verify_*`）、失败原子与容量回退（`compact_verify_error_preserves`、
`compact_failure_preserves`、`compact_archive_full_preserves`、
`compact_no_eligible_noop`）、内容保留与不丢记录（`compact_keeps_ineligible`、
`compact_seals_only_eligible`、`compact_keeps_old_archive`、
`compact_keeps_all_active`、`sealList_*`）、审计与授权投影不变
（`compact_audit_unchanged`、`compact_preserves_live_and_auth`）、活链祖先保留
（`live_chain_parent_retained`）、full Handle 隔离与显式错误查询
（`findRecord_sound`、`findArchived_sound`、`archivedQuery_error_explicit`、
`archivedQuery_ok_sound`）以及修订新增的活动命中短路 `checkedQuery_active_hit`、
`checkedQuery_archive_error`（25 条）。模型采用 `archivedQuery : Except Err (Option Record)` 作为对
第 3 条审阅建议的参考接口；未采用 `None` 折叠语义。

## 复现与结果（隔离副本 `/tmp/r1-p5-lean-iso`）

| 命令 | 结果 |
|---|---|
| `cd lean && LEAN_NUM_THREADS=2 elan run leanprover/lean4:v4.36.0 lake build` | 退出 0（64 jobs，含 `Formal.AuditArchive`） |
| `elan run leanprover/lean4:v4.36.0 lake env lean Checks/AuditArchive.lean` | 退出 0；25 条 `#print axioms` 全部仅 `propext`/`Quot.sound`（3 条无公理），无 `Classical.choice`/`sorryAx`/native；`#eval` 锚：压缩 2 条、verify ok、旧 Handle 归档查询返回旧记录、新 gen 归档查询 none、同槽新 gen 活动查找命中/旧句柄活动 none、auditLog `[7,8]`、auditReserved 1 |
| `python3 -B scripts/test_ci.py`（含本片 tuple 建议更新） | 退出 0：Ran 41 tests OK |
| `cd /tmp/r1-p35-iso && CARGO_TARGET_DIR=/tmp/r1-p35-target cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline p5_` | 本片在资源隔离副本重跑：退出 0，6 passed / 0 failed（649 filtered）；仅覆盖 `p5_*` 组，未重跑全量 649/648 |
| `python3 scripts/ci.py formal --plan`（隔离副本） | 25 步（23 Checks + lake build + 句柄变异）/budget 3600 |
| QEMU/完整 workspace/lint/docs build+check/提交 | 未运行；由 lead 串行 |

## 精确文件清单与哈希（隔离副本；待 lead 合入共享树并重核草案行号）

| 路径 | 说明 | sha256 |
|---|---|---|
| `lean/Formal/AuditArchive.lean` | 新，25 定理（修订后） | `39a7ff7d703d09f84377418f9f31be99efb9d2ace270e33e90cd2b70bb185cd9` |
| `lean/Checks/AuditArchive.lean` | 新，25 条公理审计 + 锚（修订后） | `ded0f7b65613de0794a671850511c1b1464cddf8a5eaf204a87a2a9be7e2c0f8` |
| `lean/Formal.lean` | +`import Formal.AuditArchive` | `8272716f0c7e4533ca0e9e335eb9754db4531b84bf9466ed7eb58829c0810f0a` |
| `lean/README.md` | +模块条目与 2026-12-27 R1 P5 节（修订后接口） | `2db8625c084d612c41de945c24b34d296f1b2b7348cfd5d9fe73ece0967b033f` |
| `scripts/ci.py` | formal 元组加 `'AuditArchive'`（建议，owned 归 baseline-handoff） | `8467a7535537452ec361782820c2643983136894820998e8ef86b18b92a059b9` |
| `scripts/test_ci.py` | 期望元组同步（建议） | `79bd37b1d1040a28d73a4bb746f97bcc937af962d538455aaa2c64b554a5b5fc` |

## Rattle 账本与变异建议（P5）

- 现状：resouces P5 改动在 kernel `bootstrap.rs`；尚无 Charon/Aeneas 源抽取条目。本片
  **不声称**源码细化；`handle.next_generation` 账本不受影响（`kernel/src/handle.rs`、
  `lean/refinement/**` 未变）。
- 候选账本条目（若后续抽取纯函数）：`history.sealed_digest`（`sealed_history_digest:1992`
  的滚动摘要核心）、`history.full_handle_lookup`（`sealed_history_record:5230`）、
  `history.live_chain_guard`（`handle_used_by_live_chain:5269`）——固定输入、提取入口、
  锁文件、定理依赖（映射到 `Formal.AuditArchive`）、未覆盖字段、重放命令；已提供
  模型级定理与宿主对拍，可先以宿主变异门控（非 CI 阻断）验证：
  1. 把归档/活动查找从 full Handle 改为仅槽索引 → `p5_slot_reuse_and_old_handles...`
     应失败（模型 `findArchived_sound`/`archivedQuery_ok_sound` 反例）。
  2. 删除活链祖先检查或不可用仍回收 → `p5_seals_only_retired_chains...` /
     `p5_archive_tamper...` 应失败（模型 `live_chain_parent_retained`、
     `compact_failure_preserves`）。
  3. 跳过 `verify_sealed_history()?` 或归档满时删除活动记录 → `p5_archive_full...` /
     `p5_archive_tamper...` 的状态相等断言应失败（模型 `compact_verify_error_preserves`、
     `compact_archive_full_preserves`、`compact_failure_preserves`）。
  4. 压缩中改动 `audit.reserved` 或追加/删除审计事件 → `p5_archive_keeps_audit...`
     应失败（模型 `compact_audit_unchanged`）。
  5. 人工令跨轮归档顺序/EventId 与追加顺序不一致 → 需先补契约与测试，当前模型只证
     每轮相对顺序（`sealList_records`），登记为未证明字段。
- 若 lead 要求把上述 1–4 作为 Rattle 变异门禁，需先在共享候选合入 kernel 补丁 &
  宿主测试稳定，再按既有 `check_handle_refinement.py` 模式逐条固定源码输入与预期
  失败位置；不改变本轮 formal 元组（仅 `'AuditArchive'`）。

## 未证明字段（汇总）

FNV-1a 具体字节编码/碰撞与协同改写；持久化/fsync/掉电；归档权限、保密与外部锚；Store/
VFS 循环依赖的端到端故障；并发（全局锁外及跨核）；跨轮归档顺序与全局 EventId 排序；
`handle_used_by_live_chain` 的 `MAX_TRACE_CHAIN` 截断与链长不变量；审计预留/批量预检
完备性与 `AuditFull` 与历史满的优先级组合；压缩性能/验证开销；`archived_audit_summary`
与 `audit_summary` 的代码去重/对拍；`Drop`/GateDelivered/fork 准备预留与归档的交互；
`capability_history_len`/`sealed_history_len` 不验证完整性；仓库级源抽取/机器码/硬件
与组织级独立复核。

## 阶段/profile 影响

不修改阶段 7/7.1 退出条件、白名单、profile、预算、门禁、阶段跟踪表或生成目录；不勾选
任何阶段项；草案与 Lean 补丁均待 lead/baseline-handoff 在共享树合入、登记、提交与串行
复跑（含 QEMU/W7、完整 workspace、lint、docs.py）。

## 修订复核（`/tmp/r1-p35-patches/code.patch` sha256 `9793531884e4466a15334549976db0663c9fcc6c43fd78bc0e9178134d085aa3`）

资源修订补丁 8 文件已在 `/tmp/r1-p35-iso` 更新（spec/report/bootstrap 等；本片在
`/tmp/r1-p35-target` 重跑 `p5_` 组：退出 0，8 passed / 0 failed，649 filtered）。
逐项核对初次 6 项意见：

1. **查询显式化（已解决）**：新增 `history_record_checked:5204 -> Result<Option<
   CapabilityHistoryRecord>, HistoryArchiveError>`（Ok(Some)/Ok(None)/Err(Tampered/
   Truncated)）；`archived_audit_summary:5469` 改为
   `Result<Option<AuditSummary>, HistoryArchiveError>`；旧 Option 包装仍保留并标注为
   兼容便捷接口（损坏折叠 None 不再用于区分）。测试 `:23269-23292` 断言篡改/截断为
   `Err`、未知句柄 `Ok(None)`（`:23108-23109`）。契约 §活动派生关系/归档回退已更新。
   Lean 增加 `checkedQuery_active_hit`/`checkedQuery_archive_error` 对应活动命中短路与
   活动未命中显式 Err；模型 `archivedQuery_error_explicit/ok_sound` 对应归档查询。
2. **跨轮顺序（已解决）**：契约 `:52-56` 明确每轮保活跃相对顺序、跨轮为封存轮次而非
   全局追加/created_at 顺序、parent 重建与 created_at 保留；限制段 `:142` 复述。
3. **契约文字（已解决）**：`let _ =` 静默忽略任务销毁处压缩失败（`:60-63`）；成功压缩
   不追加审计事件（`:100-102`）；len 不校验完整性（`:37-38`）；总上界受活链祖先不可密封
   影响（`:138-141`）；FNV 本地自检无外部锚/一致改写（`:78-79,:136-137`）。
4. **统计规则对拍（已解决为测试门控）**：`p5_live_and_archived_audit_summary_match_and_
   live_chain_is_protected:23391` 对同一活动链比对 `audit_trace` 与
   `archived_audit_summary` 的 chain_len/minted/derived/moves/created/destroyed/
   target_live；`audit_trace_into:5615` 仍为内联计数、`chain_audit_counts:5406` 独立
   存在，代码未去重，属可选清理/残余漂移风险（测试已约束）。
5. **补充宿主测试（已解决）**：
   - `p5_history_full_and_audit_domain_full_rejection_order_is_stable:23352`：审计域满 +
     历史满先 `AuditFull`、解除审计后 `CapacityExceeded`、两者 `state==before`，满历史
     压缩 `sealed:0` 不变。
   - `p5_archive_keeps_audit_reservation...:23326` 扩展 reserve 存在时压缩不改预留、释放仍成功。
   - `p5_archive_full_fallback...` 扩展归档满 + 16 层不可密封活链交织（资源报告）；
     `handle_used_by_live_chain:5307` 注释可达性并超界保守返回受保护（`:5323-5325`）。
   - 修订后共 8 项 `p5_*` 反例（原 6 + 2）；本片实跑 8 passed。
6. **性能（已改进，详见残差）**：`compact_retired_history:5338` 入口 `verify` 一次，
   判定/父链改用 `parent_handle_of_unchecked:5266`/`sealed_history_record_unchecked:5257`；
   `history_record_checked` 活动命中不校验归档。契约 `:86-91` 给出 O(S + H·(L·C + H))
   预算与显式查询 O(S)。**残余**：`archived_audit_summary` 先 `verify`（`:5473`），随后
   `immutable_record`（`:5556`）对仅存在于归档的句柄经 `capability_history_record` →
   `history_record_checked` 再校验一次，入口并不严格“只校验一次”；属次要性能/文字残差，
   不影响安全性；建议资源后续二选一：`immutable_record` 复用 unchecked 查找，或契约措辞
   改为“入口及归档查找至多两次校验/O(S)”。

**修订后复审结论**：初次 6 项阻塞/建议中 1–5 已由契约+实现+宿主测试消除；第 6 项性能
显著改进并留次要残差。无遗留安全/正确性阻塞。仍需保留的限制：FNV 本地自检/一致改写、
静态内存无持久化、Store 循环依赖未端到端验证、并发未证、无 Rust 源抽取/细化、组织级
独立复核未做、QEMU/W7/完整 workspace/lint/docs 未跑（lead 串行）。修订后 Lean 草案
25 条定理（新增 `checkedQuery_*`）公理审计无 Classical.choice/sorryAx/native。

## 最终交付文件清单（修订后）

| 路径（隔离副本 `/tmp/r1-p5-lean-iso` 与资源补丁） | 说明 |
|---|---|
| `/tmp/r1-p35-patches/code.patch` | resources 修订补丁，sha256 `9793531884e4466a15334549976db0663c9fcc6c43fd78bc0e9178134d085aa3`（8 文件；含 `docs/superpowers/specs/2026-12-27-stage7-1-r1-p5-history-archive.md`、`docs/superpowers/reports/2026-12-27-stage7-1-r1-p5-history-archive.md`、`arch/x86_64/kernel/src/{arena,bootstrap,frames,gate,launch}.rs`、`docs/superpowers/reports/2026-12-27-stage7-1-r1-p3-paged-segment-table.md`） |
| `lean/Formal/AuditArchive.lean` | 新，25 定理（含 `checkedQuery_*`） |
| `lean/Checks/AuditArchive.lean` | 新，25 条 `#print axioms` + `#eval` 锚 |
| `lean/Formal.lean` | 加 `import Formal.AuditArchive` |
| `lean/README.md` | 模块条目 + R1 P5 节（已按修订版接口/行号更新） |
| `scripts/ci.py`、`scripts/test_ci.py` | formal 元组 `'AuditArchive'` 建议（隔离副本已应用，owned 属 baseline-handoff） |
| `docs/superpowers/reports/2026-12-27-stage7-1-r1-p5-lean-review.md` | 本审阅报告（隔离副本内；待 lead 登记/提交） |
| `/tmp/r1-p5-lean-suggest.diff` | 本片 7 文件统一 diff（相对 `8979254`） |
