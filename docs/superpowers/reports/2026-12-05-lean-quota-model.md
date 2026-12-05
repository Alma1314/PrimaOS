---
id: report-lean-quota-model
kind: report
authority: scoped-model-evidence
status: validated-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-3 配额计数的最小 Lean 模型

## 结论与范围

新增 `lean/Formal/Quota.lean`：双域 + 一个全局计数的最小参考模型，覆盖准入、释放、
域间转移和全局守恒；13 条定理。随后新增 `Formal.QuotaPool`，把 `used` 扩展为任意
域数列表，维护 `globalUsed = total used` 并证明准入/释放的守恒，11 条定理。
`lake build` 与两份 `Checks` 均通过。这是模型证据，不是 Rust 源码细化、完整 DG-3
配额实现或 G7 签署；不勾选 7-A/7-C。

未覆盖：并发准入、CPU/设备/磁盘/网络计量、审计追加/导出、进展公平、期限与生产结构
字段的逐步映照。域间转移只在双域模型中；`transfer` 只是参考语义，当前内核没有一一
对应的单一额度转移原语。

## 基线与输入

- 源码基线：`3bb2464` 之后的工作树；本报告不依赖未提交 Rust 改动。
- 工具链：`leanprover/lean4:v4.35.0`（`lean/lean-toolchain`）。
- 上位：[DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md)、
  [DG-3 后继报告](2026-12-04-dg3-remaining-quotas.md)、
  [阶段 7 G7](../specs/2026-10-31-stage7-scope-decisions.md#71-必须证明的关键性质)。
- 映照契约：[lean/README.md](../../../lean/README.md#2026-12-05-quota-配额计数切片)。

## 实现内容

- `Quota` 字段：`usedA/limitA/usedB/limitB/globalUsed/globalLimit`。
- `WellFormed`：两个域与全局使用量均不超过各自上限；`empty` 为零态。
- `admitA/admitB`：本域余量与全局余量同时满足才提交，否则 `none`。
- `releaseA/releaseB`：回退量不超过本域与全局已用量才提交。
- `transfer`：A 的已计费单位移到 B，全局计数不变；B 无余量则拒绝。
- 13 条定理：3 条成功结果、6 条不变量（含零态）、4 条守恒/增长性质。

没有修改 Rust 内核、ABI、profile 或默认镜像。

## 命令与结果

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `elan run leanprover/lean4:v4.35.0 lake build` | 是 | `Build completed successfully (23 jobs)`，含 `Formal.Quota`/`QuotaPool` 与入口 | Lean 模型 |
| `elan run leanprover/lean4:v4.35.0 lake env lean Checks/Quota.lean` | 是 | 13 条定理全部打印依赖；6 条 `#eval` 锚输出符合预期 | Lean 公理审计 |
| `elan run leanprover/lean4:v4.35.0 lake env lean Checks/QuotaPool.lean` | 是 | 15 条定理全部打印依赖；10 条 `#eval` 锚输出符合预期 | Lean 公理审计 |
| `lake env lean` 下逐条修正投影/`ite` 引理 | 是 | 首版 3 类构建错误，修正后通过（见下节） | Lean 构建 |

公理依赖：

```text
empty_wellformed: [propext]
admitA_success / releaseA_success / transfer_success / transfer_keeps_global: 无公理
transfer_conserves / only_admit_grows_global / release_does_not_create: [propext, Quot.sound]
admitA_preserves / admitB_preserves / releaseA_preserves / releaseB_preserves /
transfer_preserves: [propext, Classical.choice, Quot.sound]
```

`QuotaPool` 的 15 条定理全部只依赖 `propext`/`Quot.sound`，无 `Classical.choice`：

```text
QuotaPool: 15/15 propext/Quot.sound only
```

无 `sorryAx`、无 native 求值依赖。`Classical.choice` 只出现在双域 `Quota` 的保持性
证明分情况路径，不是未完成证明；已在 README 与本节如实登记。

### 多域扩展 `Formal.QuotaPool`

- `used : List Nat` 每个元素一个域用量；`limit` 为每域上限；`globalUsed = total used`
  是不变量的一部分。
- `getAt_le_total`、`getAt_allLe`、`total_setAt`、`allLe_setAt` 给出索引/替换/求和的
  基本引理；`admit_total`/`release_total` 证明总和恰增/减 n；两项保持性证明维护
  `allLe`、全局上限与计数等式；`only_admit_grows_global`/`release_does_not_create`
  给出增长来源。
- 转移：`getAt_setAt_other`、`transfer_success`、`transfer_total`、
  `transfer_keeps_global`、`transfer_preserves`；同域、目标无余量或超额返回 none，
  全局计数与 A+B 总和不变。
- 15 条定理仅依赖 `propext`/`Quot.sound`，无 `Classical.choice`。
- 不含并发与具体资源字段；`used` 列表长度不绑定真实能力空间表。

## 失败与限制

- 首版 `omega` 未能化简记录字段投影，改为显式 `change` 后通过。
- `if_pos`/`if_neg` 在固定 Lean 版本已弃用，改用 `ite_eq_left`/`ite_eq_right`；
  警告即错误，这是构建门禁的结果。
- 生产内核没有与 `transfer` 一一对应的单一额度转移原语；模型只给出参考语义。
- 没有并发交错、原子性中间态或失败后的重试语义；`Option` 只表达单次提交原子性。
- 生产资源的上限/字段未逐项绑定；计数形状不是具体资源的已证明细化。
- 审计预算是追加式消耗，本模型的通用 `release` 不能表达其全部规则。

## 阶段/profile 影响

不改变阶段 7 九轨退出、DG-3 关闭状态、profile 或兼容台账。为 G7
“配额守恒”提供有界模型覆盖；生产映照、并发与公平性仍开放。

## 后继关系

- 模型入口：[lean/README.md](../../../lean/README.md#2026-12-05-quota-配额计数切片)。
- 后继应补：与 `Process.cap_space`/`FrameRegistry`/`OpenFiles`/队列/审计字段的
  逐步映照，以及并发准入与转移的负例。
- 相关：[DG-3 配额与审计契约](../specs/2026-12-03-dg3-quota-audit.md)、
  [DG-3 会话/OFD 与页表帧后继](2026-12-04-dg3-remaining-quotas.md)。
