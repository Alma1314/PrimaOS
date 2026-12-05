---
id: report-lean-recovery-dedup
kind: report
authority: scoped-model-evidence
status: validated-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-5 恢复请求去重的最小 Lean 模型

## 结论与范围

新增 `lean/Formal/RecoveryDedup.lean`：以 `Table = List (Nat × Entry)` 建模 DG-5
请求生命周期的 pending/done 状态。`begin` 仅在 id 不存在时插入 pending；`complete`
只把 pending 改为 done；`replay` 对已完成的日志项为空操作。27 条定理，`lake build`
与 `Checks/RecoveryDedup.lean` 通过。

这是模型证据，不是 WAL/持久化实现、Rust 源码细化或 7-G 签署；不勾选阶段条件。

未覆盖：WAL 字节/CRC、崩溃点、fsync/持久化、`Unknown` 重试窗口、服务重启 epoch、
并发客户端、真实副作用对象或 `RequestLog` 字段。`replay` 只覆盖已提交为 done 的
日志项；结果冲突被跳过而非检测。

## 基线与输入

- 源码基线：`895cd30` 之前的模型工作树；不改 Rust。
- 工具链：`leanprover/lean4:v4.35.0`。
- 上位：[DG-5 恢复协议契约](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [DG-5 请求表重建与去重](2026-12-04-dg5-request-table.md)、
  [阶段 7 G7](../specs/2026-10-31-stage7-scope-decisions.md#71-必须证明的关键性质)。
- 映照契约：[lean/README.md](../../../lean/README.md)。

## 实现内容

- `Entry = pending | done result`；`Table` 为 `(id, Entry)` 列表。
- `lookup`：按键查询。
- `begin`：不存在则插入 pending；已存在返回 `none`，不产生第二次受理。
- `complete`：只允许 pending → done；已完成、缺失或非 pending 返回 `none`。
- `replay`：按日志逐项尝试 `complete`，失败项跳过。

27 条定理覆盖：查询投影、begin 幂等、complete 至多一次、缺失不能完成/保持缺失、
其他 id 查询不变、已完成项在 begin/complete/任意重放下稳定、已完成日志重放为空操作、
先重放前缀再重放后缀等于一次重放整段日志、同一日志重放幂等、崩溃前前缀重放后再重放
整段等于只重放剩余后缀，以及 `QUERY` 的 NotFound/InProgress/Complete 映射。

## 命令与结果

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `elan run leanprover/lean4:v4.35.0 lake build` | 是 | `Build completed successfully (24 jobs)` | Lean 模型 |
| `elan run leanprover/lean4:v4.35.0 lake env lean Checks/RecoveryDedup.lean` | 是 | 27 条定理打印依赖；16 个 `#eval` 锚符合预期 | Lean 公理审计 |
| `python3 scripts/test_ci.py` | 是 | `Ran 13 tests ... OK`，formal 计划含本检查 | CI 计划 |

公理依赖：

```text
lookup_* / begin_* / complete_absent / complete_of_pending /
completed_stable_begin / replay_append / query_absent / query_pending /
query_done / query_begin_new / query_complete_result / query_replay_done:
[propext]
complete_success / complete_done_none / complete_twice /
lookup_complete_other / replay_done_noop / complete_preserves_done /
replay_preserves_done / complete_preserves_absent / replay_preserves_absent /
complete_none_after_replay / replay_idempotent / replay_after_crash:
[propext, Quot.sound]
```

无 `Classical.choice`、`sorryAx` 或 native 求值依赖。

### Unknown 状态后继 `Formal.RecoveryUnknown`

`Entry` 增加 `unknown`：`markUnknown` 只把 pending 改为 unknown，`settle` 只把
unknown 改为 done；pending 不能直接结算。`Query` 增加 `unknown` 结果。11 条定理覆盖
两条迁移、pending 拒绝结算、四种查询结果与迁移后的查询；依赖仅 `propext`/`Quot.sound`。
未建模崩溃时 pending→unknown 的选择、并发标记/结算与真实 `RequestLog` 字段。

## 失败与限制

- 首版 `complete_success`/`lookup_complete_other` 的归纳未泛化递归目标，改为
  `generalizing` 后通过。
- 模型只有一层“结果值”，没有请求参数、失败状态或 Effect/Result 两类记录之分。
- 没有持久化顺序、断电/掉电点或 WAL 损坏；这些仍由 host/QEMU 证据承担。
- `RecoveryUnknown` 只把 `markUnknown` 当作监督者动作的参考语义；崩溃时哪些
  pending 转为 unknown、并发与持久化仍未建模。
- `replay_append`/`replay_after_crash` 给出组合律，但哪段是持久前缀、崩溃点如何
  选择前缀仍未与 WAL/fsync 绑定。
- 与 `RequestLog`/`replay_verified` 的字段映照只是概念对应，不是精化证明。

## 阶段/profile 影响

不改变阶段 7 九轨、DG-5 关闭状态、profile 或兼容台账。为 G7“恢复请求去重及状态
一致性”提供有界参考模型；持久化、epoch 与副作用对账仍开放。

## 后继关系

- 模型入口：[lean/README.md](../../../lean/README.md)。
- 后继应补：带 WAL 顺序/崩溃点的模型、`Unknown` 查询语义、epoch 与副作用对象，
  以及与 `prima-runtime/recovery` 字段/操作的逐步映照。
- 相关：[DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [请求表重建报告](2026-12-04-dg5-request-table.md)。
