---
id: spec-stage7-1-r1-p5-history-archive
kind: specification
authority: scoped-design-contract
status: implementation-contract
lifecycle: current
updated: 2026-12-27
---

# 7.1-R R1 P5 契约：能力派生历史与可信密封归档

## 范围与上位关系

本契约落实[内核资源管理计划](../plans/2026-12-25-kernel-resource-management.md) P5 的
用户裁决「活动派生关系与历史分离 + 可信归档」：[P0 容量审计报告](../reports/2026-12-27-stage7-1-r1-p0-capacity-inventory.md)
指出能力历史 1280 条只追加、反复重建 Store 会线性耗尽。[COSIR 原语规范](../../authority/cosir-primitives.md)
§13.2 的父链可重建要求与[7-G 评估](../reports/2026-12-18-stage7-g-exit-readiness.md)
的历史增长风险均继续适用；本契约不改变阶段退出条件、ABI、syscall、协议常量或默认
镜像冻结事件。

## 活动派生关系

- **活动派生关系**由存活 Capability 记录（`InitialCapability` 与
  `CapabilityRecordTable`）及其 `parent: Option<Handle>` 链构成。它只描述当前仍由
  持有者使用、可被 `audit(cap)` 查询的授权链。
- **累计历史**是 `CAPABILITY_HISTORY_ARENA` 中已提交、随后退休的 `CapInfo` 不可变
  记录；它不是活动资源。`cap_history_count` 只统计仍在活动历史区段（未密封）的条目。
- 查询边界：
  - `audit_trace`/`audit_summary` 只接受**当前持有**的存活 Capability（沿用既有
    `InvalidCaller`/`InvalidCap`/`NotHeld` 顺序）；已退休句柄仍以 `InvalidCap` 拒绝。
  - `history_record_checked(handle) -> Result<Option<CapabilityHistoryRecord>,
    HistoryArchiveError>` 是显式查询接口：按**完整 Handle**（槽索引 + generation）检索
    活动历史 → 已校验密封归档 → 审计 `GateDelivered` 根；`Ok(Some)` 命中、`Ok(None)`
    不存在（含错误 generation/槽复用）、`Err(Tampered/Truncated)` 归档完整性失败，
    **不得**把篡改/截断与不存在都折叠为 `None`。旧 `capability_history_record(handle)`
    保留为兼容便捷包装（`checked().ok().flatten()`，损坏时为 `None`）。
    `capability_history_len()` 返回累计条目数（活动 + 已密封 + GateDelivered），
    **不校验归档完整性**；`sealed_history_len()` 同样只计数值，不校验完整性。

## 密封条件（压缩判定）

一条活动历史记录可在一次压缩中被密封，当且仅当：

1. `slots.check(record.handle) != SlotState::Live`（该完整句柄不是任何存活槽身份；
   槽复用产生新 generation，旧句柄仍视为退休）；
2. 没有任何存活 Capability（类型化活动表 `records` 中的记录）的父链以该 Handle
   为祖先节点。父链解析沿用 `audit_trace_into` 的不可变记录与 `CapabilityDerived`
   审计回退规则；活链上的任一祖先都必须保留在活动历史或活动表中。
3. Gate 递送请求根保留在审计 `GateDelivered{root}` 中（不改写、不删除），其别名派生
   记录按 1/2 判定；不因归档丢失根能力。

密封以记录为单位、**每轮**保持被密封记录在该轮活动历史中的相对顺序；未密封记录
压缩到表头（保持相对顺序），尾部槽清空。**跨轮顺序**：归档区的整体顺序是各次压缩
的轮次顺序，而不是全局 `created_at`/原始追加顺序；查询不依赖归档下标顺序——父子链
按 `parent` 指针重建，原 `created_at` 字段随记录保留（若需全局顺序须另存序号，本
契约不要求）。**触发点**：

- 显式内核维护入口 `BootstrapState::compact_retired_history()`（宿主测试与内核内部
  可调用）；
- 内核任务/域退出路径中的内部维护调用（仅在任务销毁完成后尝试，且活动历史达到
  水位 960 才尝试）；**任务销毁处的机会式压缩失败被静默忽略**（`let _ = ...`），
  不改变任务销毁本身的结果或审计事件；不调用用户态 Store/VFS/服务，不依赖任何
  用户态进程存活。

## 可信密封归档

- 归档为**内核自有静态存储**（每个 `BootstrapState` 实例独立区段，与现有 arena 同
  模式；内核 1 段、host 并行测试多段），容量 `MAX_SEALED_HISTORY = 2 * 1280 = 2560` 条。
  每条保存完整 `CapabilityHistoryRecord` 字段（handle、cap_id、parent、holder、
  rights、target、target_generation、created_at）与滚动链摘要，故父子链、对象 ref 与
  所有权属性可从归档原样重建。
- 完整性校验：对第 `i` 条密封记录计算 `digest_i = FNV-1a_64(digest_{i-1}, record_i
  全字段)`，`digest_0 = FNV-1a_64(offset_basis, "prima-sealed-history-v1")`；实例保存
  最终摘要与已密封条数。`verify_sealed_history()` 从零重算并逐条比对，可区分：
  - `Truncated`：声称条数超出容量或应有槽为空/缺失；
  - `Tampered`：任意字段或链摘要被改写，或最终摘要不符；
  - `ArchiveFull`：归档容量不足。
  FNV-1a 仅作**本地完整性自检**，不是密码学安全或抗恶意篡改证明：没有外部锚点，
  能同时改写记录与滚动摘要的一致改写不会被发现（见限制）。
- **归档不可用/已满/校验失败的回退**：压缩前先校验既有归档；任一项失败时
  `compact_retired_history()` 返回确定性错误且**不修改活动历史、不删除记录、不改变
  任何槽代次**。显式归档查询（`history_record_checked`/`archived_audit_summary`）
  返回 `Err(Tampered/Truncated)`，不静默当作不存在；兼容 Option 包装在高层的
  `None` 不得用于区分损坏与缺失。归档满时不密封、不回退覆盖旧归档，活动历史照旧在
  1280 处由原预检拒绝。
- **性能预算**：`compact_retired_history()` 入口只校验归档一次（O(S)，S=已密封条数
  ≤2560），其后的密封判定/父链解析使用不重复校验的内部查找；每次压缩
  O(S + H·(L·C + H))，H=活动历史≤1280、L=活动记录槽≤192、C=活链长度≤MAX_TRACE_CHAIN。
  显式归档查询每次 O(S) 校验；`history_record_checked` 在活动历史命中时不校验归档。
  活链祖先保护条件可能使可达密封条数小于 H；达到 `MAX_TRACE_CHAIN` 步数（合法状态
  不可达，见实现注释）时按“仍受保护”保守处理，不密封。
- **无循环依赖**：归档介质与压缩决策完全在内核静态状态内完成，不依赖 Store、VFS 或
  任何用户态服务；Store 自身重建时其退出的任务/域即可由内核密封，不存在"需要归档
  先重建 Store"的循环。归档不持久化到盘（见限制），回退为保留活动历史并 fail-closed。

## 审计摘要与拒绝语义

- 审计日志（`AUDIT_ARENA` 16384、内核保留 1024、单域 14336/域与全局 `MAX-1024`、
  `reserve`/`release_reservation` 与所有 `audit_can_append*` 预检）**不变**：不删除、
  不改写、不重排审计事件；**成功压缩不追加审计事件**（内部保留维护，无用户可见
  副作用）；压缩在存在审计预留（`reserved > 0`）时亦不修改预留计数，之后
  `release_reservation` 仍成功。
- **审计摘要**：`AuditSummary` 小投影与 `audit_trace_into` 对存活 Capability 的统计
  语义不变（存活链的祖先不会被密封，条件 2）；新增
  `archived_audit_summary(handle) -> Result<Option<AuditSummary>, HistoryArchiveError>`
  对已归档（或退休/活动）Handle 由密封/活动历史重建链（沿 parent 指针，经已校验
  归档后使用不重复校验的内部查找）并按同一审计统计规则返回摘要：`Ok(Some)` 摘要、
  `Ok(None)` 未知/超长链、`Err` 归档损坏。活动 `audit_trace_into` 与该函数使用同一
  `chain_audit_counts` 统计规则，并由宿主对拍测试（活动链 live/archived 摘要计数
  一致）约束；查询只读，不改变审计或历史。
- **拒绝不产生无记录副作用**：任何派生/铸造/移动/销毁路径仍在修改状态前按原顺序
  预检能力历史容量（活动 `cap_history_count + k <= 1280`）、审计容量与域预算、槽与
  ID 容量；被拒绝时 `BootstrapState` 全字段（含活动历史、归档、审计预留）保持不变。
  压缩仅在成功时原子地搬运活动记录并更新归档摘要；失败保持原状态。
- **拒绝顺序不变**：1280 活动历史预检与 16384/1024/14336 审计预检的先后关系与错误
  返回值（`CapacityExceeded`/`AuditFull`）逐路径保持；归档绝不用于绕过预检。

## 并发、权限与观测

- 内核通过全局状态锁串行化 `BootstrapState` 读写；压缩需要 `&mut BootstrapState`，
  `audit_summary`/`capability_history_record` 等查询在共享锁内完成，故查询与压缩互斥，
  查询看到压缩前或压缩后的完整快照，不会读到半搬运记录。
- 归档查询不新增用户权限：现有 `audit_summary` syscall 路径仍要求调用者持有存活
  Capability；`archived_audit_summary` 是内核/诊断（宿主测试）接口，不暴露新 syscall。
- 观测：`sealed_history_len()`、`verify_sealed_history()`、`capability_history_len()`
  分别给出归档条数、完整性结果与累计条数；宿主反例与报告记录每轮净增长与预计耗尽点。

## 验证与非目标

- 宿主反例：长链；仅丢弃父项（子仍活→不可密封、父链可重建）；全部退休后密封并可
  从归档重建原授权链；槽位复用与旧句柄不命中；Store 重建式多轮累计超过 1280 仍可
  准入；归档满时不压缩且 1280 拒绝顺序与状态不变；归档篡改/截断被检测且查询拒绝；
  拒绝操作后状态逐字段不变。
- QEMU（由 lead 串行）：`test-process W7` 两轮、默认套件；关键拒绝前后审计计数不变、
  `audit` 摘要字段与既有冻结见证逐字节一致。
- **明确限制/未证明项**：可信归档只是**本地完整性自检**——FNV-1a 链无外部锚点，不抗
  主动碰撞/重放，也不能发现同时改写记录与滚动摘要的一致改写；归档在静态内存，掉电
  丢失，不持久化/不导出；归档容量 2560 条 + 活动 1280 条为总上界，且受“活链祖先不可
  密封”影响：长期存活/长祖先链会把部分活动名额钉在不可密封记录上，实际可回收余量
  低于 1280，预计耗尽点=归档 2560 + 活动 1280（之后 fail-closed，不覆盖/不删除）；
  任务销毁处机会式压缩失败静默忽略（不改变销毁结果）；`capability_history_len`/
  `sealed_history_len` 为不校验完整性的计数；跨轮归档顺序为封存轮次而非全局追加顺序；
  归档介质/权限隔离、跨核并发归档（当前仅状态锁内）、归档篡改者模型、持久化与恢复、
  Compaction 的 Lean 细化证明均未覆盖，需求评审与形式化验证由对应轨道另行登记。
  本契约不改变阶段 7/7.1 退出条件。
