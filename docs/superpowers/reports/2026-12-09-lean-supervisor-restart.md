---
id: report-lean-supervisor-restart
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-09
lifecycle: current
---

# DG-5 监督者重启预算：Lean 模型

## 结论与范围

`prima-runtime/src/recovery/supervisor.rs` 的重启策略此前只有 host 单测：连续失败
最多重试 `max_restarts` 次，退避从 `base_delay_ms` 翻倍至 `max_delay_ms`，总期限
从本轮首次失败起算，`u32` epoch 耗尽即放弃且不回绕。本片新增
`Formal.Supervisor`（36 条定理），把它建模为可执行函数并证明预算、期限、epoch 与
单调性性质。模型只覆盖纯策略，不创建 Task、不持段、不与内核交互。

同时把 `RecoveryWAL` 与本模块的 `Checks` 加入 formal CI 组（`scripts/ci.py`）：
此前 `lake build` 只保证证明编译，380 条 WAL 公理审计与本次监督者审计并不在 CI
的显式检查列表中。

## 模型

| Lean | host `supervisor.rs` |
|---|---|
| `Policy` / `Policy.new` / `cap` | `RestartPolicy::new` 把 `max_delay_ms` 提升到至少 `base_delay_ms` |
| `delayOf` | `base.saturating_mul(1 << min(restarts, 31)).min(max_delay)` |
| `Supervisor` / `Supervisor.new` | 当前 epoch、连续重启数、本轮首次失败时间 |
| `Supervisor.onSuccess` | 成功启动重置计数与期限，采用新 epoch |
| `Supervisor.onFailure` | 截止期限 → 重启预算 → epoch 检查 → 退避重启；首次失败时间先落状态 |
| `runFailures` / `countRestarts` | 连续失败串的决策轨迹与重启计数 |

`onFailure` 的顺序与 host 一致：`first_failure_ms.get_or_insert(now)` 先写入，
随后 `now.saturating_sub(first) >= deadline`、`restarts >= max_restarts`、
`running_epoch.checked_add(1)` 依次检查；模型用 `Nat` 截断减法表达
`saturating_sub`，用 `min(base * 2^r, max)` 表达饱和乘法后取上界。

## 本片证明的性质

**退避**

- `delayOf_le_max` / `delayOf_ge_base` / `delayOf_nondec`：退避不小于 base、不超过
  max，并随连续重启数单调不降。
- `delayOf_zero`：成功启动后的首次失败延迟等于 base。
- `delayOf_shift`：连续重启数达到 31 后不再翻倍（host 的移位上限）。

**决策与状态**

- `onFailure_deadline` / `onFailure_restartsExhausted` / `onFailure_epochExhausted` /
  `onFailure_restart`：三类放弃与重启的精确条件。
- `onFailure_exhaustive`：任意失败都落在放弃或重启之一，没有遗漏出口。
- `onFailure_restart_state` / `onFailure_giveUp_state` / `onFailure_firstFailure` /
  `onFailure_policy`：状态只按 host 语义变化；放弃只写首次失败时间，不改
  epoch/计数。
- `onFailure_restart_restarts` / `onFailure_giveUp_restarts`：重启恰增 1，放弃不变。

**预算、期限与 epoch**

- `onFailure_epoch_ge` / `onFailure_epoch_gt_of_restart` / `onFailure_epoch_le_max`：
  epoch 单调、重启严格递增、从不越过 `u32::MAX`。
- `onFailure_restarts_le`：预算内的重启不会把计数推过 `max_restarts`。
- `onFailure_giveUp_when_restarts_spent` / `onFailure_giveUp_when_epoch_exhausted`：
  预算已用尽或 epoch 已耗尽时，任何失败都只放弃。
- `onFailure_restart_delay_bounds` / `onFailure_restart_epoch_bounds`：重启的退避与
  epoch 都在声明范围内。
- `onSuccess_next_restart` / `onSuccess_clears_streak`：成功启动清空计数与期限，下一
  次失败重新从 base 退避。

**任意失败串**

- `runFailures_restarts_le` / `runFailures_epoch_le` / `runFailures_epoch_ge`：
  任意失败序列保持计数上限与 epoch 单调有界。
- `runFailures_budget`：已执行重启数加剩余预算不超过 `max_restarts`——不存在
  无限重启。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/Supervisor.lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/Supervisor.lean
```

- 两个单文件检查均 exit 0、**零错误零警告**；`sorry` 0。
- 公理审计（36 条，与定理声明一一对应）：8 条无公理、18 条仅 `propext`、10 条
  `propext` + `Quot.sound`；无 `Classical.choice`、`sorryAx` 或 native 求值。
- `#eval` 锚逐条复现 host 单测：
  - 策略 `(3, 10, 25, 10000)`、epoch 1：失败 0/1/2 得 `Restart 2/10`、`Restart
    3/20`、`Restart 4/25`；失败 3 得 `GiveUp(RestartsExhausted)`，epoch 停在 4。
  - 退避序列 `[10, 20, 25, 25, 25, 25]`。
  - 策略 `(100, 10, 20, 100)`：失败 0/40 重启，失败 100 得
    `GiveUp(DeadlineExceeded)`（期限从首次失败 0 起算）。
  - 成功后失败 500 重新得到 `Restart 3/10`。
  - epoch `u32::MAX` 得 `GiveUp(EpochExhausted)`。
  - 六次失败串只执行 3 次重启，最终 epoch 4。

## 边界

本片是**模型证据**，不是精化证明，也不构成真实监督 Task。`u32` 乘法饱和用
`Nat` 加 `min(max)` 表达；当 `max_delay ≤ u32::MAX` 时与 host 的
`saturating_mul` 一致，但不建模机器字回绕。`on_success` 接受调用方给出的任意
epoch（host 同样如此），本片只证明失败驱动的 epoch 单调。真实监督者启动、段所有权
迁移、崩溃注入、重启后请求不丢失/不重复与配额/审计一致性仍按 7-G 的其他证据链
解释；本片不关闭 DG-5、不勾选 7-G。
