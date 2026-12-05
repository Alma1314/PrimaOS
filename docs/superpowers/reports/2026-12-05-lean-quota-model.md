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
域间转移和全局守恒；13 条定理，`lake build` 通过，`Checks/Quota.lean` 审计全部定理依赖。
这是模型证据，不是 Rust 源码细化、完整 DG-3 配额实现或 G7 签署；不勾选 7-A/7-C。

未覆盖：三域以上、并发准入、CPU/设备/磁盘/网络计量、审计追加/导出、进展公平、
期限与生产结构字段的逐步映照。`transfer` 只是参考语义，当前内核没有一一对应的
单一额度转移原语。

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
| `elan run leanprover/lean4:v4.35.0 lake build` | 是 | `Build completed successfully (22 jobs)`，含 `Formal.Quota` 与入口 | Lean 模型 |
| `elan run leanprover/lean4:v4.35.0 lake env lean Checks/Quota.lean` | 是 | 13 条定理全部打印依赖；6 条 `#eval` 锚输出符合预期 | Lean 公理审计 |
| `lake env lean` 下逐条修正投影/`ite` 引理 | 是 | 首版 3 类构建错误，修正后通过（见下节） | Lean 构建 |

公理依赖：

```text
empty_wellformed: [propext]
admitA_success / releaseA_success / transfer_success / transfer_keeps_global: 无公理
transfer_conserves / only_admit_grows_global / release_does_not_create: [propext, Quot.sound]
admitA_preserves / admitB_preserves / releaseA_preserves / releaseB_preserves /
transfer_preserves: [propext, Classical.choice, Quot.sound]
```

无 `sorryAx`、无 native 求值依赖。`Classical.choice` 出现在保持性证明的分情况路径，
不是未完成证明；已在 README 与本节如实登记。

## 失败与限制

- 首版 `omega` 未能化简记录字段投影，改为显式 `change` 后通过。
- `if_pos`/`if_neg` 在固定 Lean 版本已弃用，改用 `ite_eq_left`/`ite_eq_right`；
  警告即错误，这是构建门禁的结果。
- 模型只有两个域；多域守恒需要列表/Finset 级引理，本片未做。
- 没有并发交错、原子性中间态或失败后的重试语义；`Option` 只表达单次提交原子性。
- 生产资源的上限/字段未逐项绑定；“双域 + 全局”是计数形状，不是具体资源的已证明细化。
- 审计预算是追加式消耗，本模型的通用 `release` 不能表达其全部规则。

## 阶段/profile 影响

不改变阶段 7 九轨退出、DG-3 关闭状态、profile 或兼容台账。为 G7
“配额守恒”提供有界模型覆盖；生产映照、并发与公平性仍开放。

## 后继关系

- 模型入口：[lean/README.md](../../../lean/README.md#2026-12-05-quota-配额计数切片)。
- 后继应补：多域列表级守恒、与 `Process.cap_space`/`FrameRegistry`/`OpenFiles`/
  队列/审计字段的逐步映照，以及并发准入的负例。
- 相关：[DG-3 配额与审计契约](../specs/2026-12-03-dg3-quota-audit.md)、
  [DG-3 会话/OFD 与页表帧后继](2026-12-04-dg3-remaining-quotas.md)。
