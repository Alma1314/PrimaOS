---
id: report-lean-wal-wave5
kind: report
authority: scoped-model-evidence
status: validated-with-limits
lifecycle: current
updated: 2026-12-08
---

# DG-5 WAL 波次5：恢复期 fail-closed 与结算迁移对齐的 Lean 模型

## 结论与范围

`lean/Formal/RecoveryWAL.lean` 修正波次1–4 相对 host `requests.rs` 的三处模型偏差，
定理数由波次4 的 216 条增至 **253 条**（+37）。三处都是**原地修正**（不新增并行
命名空间），因此波次1–4 的结论保持原义。

> 口径注记（波次6 收尾时补）：本文的 216/253 是当时 `Checks/RecoveryWAL.lean` 的
> `#print axioms` **审计行数**，与定理声明数不等——审计中有 4 条重复、缺 1 条。
> 波次6 收尾已补齐缺失并去重，现口径为「审计条目 = 定理声明 = 322」。公理依赖结论
> （仅 `propext`/`Quot.sound`）不受影响。

| # | 偏差 | host | 修正前（波次1–4） |
|---|---|---|---|
| 1 | 结算迁移 | `complete` 接受 `Admitted` **或** `EffectPending` | `markDone` 只结算 `effected`/`unknown`，受理后直接完成的日志重放成 `inProgress` |
| 2 | 显式未知 | `unknown` 写带 `FLAG_UNKNOWN` 的 `Result` 记录 | `Kind` 无对应构造子，显式未知重放成 `complete`——契约禁止的唯一答案 |
| 3 | 孤儿记录 | `apply_record` 对无 `Admit` 的 `Effect`/`Result` 返回 `Corrupt` | `stepTable` 静默忽略，损坏日志被重建成「忘记已完成副作用」的表 |

第 2 条最严重：契约要求「无法证明副作用是否发生时返回明确的未知并保留记录，
不得伪造完成页」，而波次1–4 的重放会把一条显式 `Unknown` 记录变成 `complete`。

## 结算迁移对齐

`markDone` 现在从 `admitted`/`effected`/`unknown` 三态结算到 `done`，`done` 仍不被
重写（host API 对第二次结果返回 `Conflict`，已完成请求只服务查询）。

- `settle_query_from_admitted` / `settle_query_from_effected`：两态结算后 `QUERY`
  都得到 `complete`。
- `markDone_keeps_done`：已有结果不被后续 `Result` 记录改写。
- `markUnknown_keeps_done`：显式 `Unknown` 记录不覆盖已完成结果。

可执行锚点：`rebuild [admit, result]` 现为 `complete 0 9`（波次1–4 为 `inProgress`）。

## 显式 `Unknown` 记录

新增 `Kind.unknown (status : Nat)` 与 `unknownRecord`，接入 `stepTable`
（→ `markUnknown`）、`effectsStep`（不改副作用账本）与 `scanAcksStep`。

- `rebuild_unknown_query`：`admit → effect → unknown` 重放后 `QUERY` 为 `unknown`，
  绝不是 `complete`。
- `unknown_requires_effect`：无 `Effect` 的 `Unknown` 记录不迁移状态，对应
  `RequestLog::unknown` 对 `Admitted` 返回 `BadState`。
- `settle_after_unknown`：显式未知仍可被后续 `Result` 结算。
- `unknown_keeps_effects`：`Unknown` 记录不写副作用账本。

## 孤儿记录 fail-closed

`needsEntry`/`orphanStep`/`orphanFreeAux`/`orphanFree` 定义「需要既有表项的记录
必须能找到该表项」，`stepChecked`/`rebuildChecked` 是拒绝孤儿记录的重放。

核心引理 `foldl_stepChecked` 证明受检重放**恰好**是良构后缀上的 `rebuild`、
否则为 `none`——两份语义不会漂移：

- `rebuildChecked_eq` / `rebuildChecked_of_orphanFree` / `rebuildChecked_none_of_orphan`。
- `rebuildChecked_some_iff`：成功恢复的表就是 `rebuild log`。
- `orphanFreeAux_append` / `orphanFree_prefix` / `orphanFree_durablePrefix` /
  `rebuildChecked_durablePrefix`：良构是**前缀性质**，崩溃保留的良构前缀仍可恢复。
- `rebuildChecked_none_of_unadmitted`（及 `…_effect` / `…_result`）：无 `Admit` 的
  `Effect`/`Result` 使整段恢复失败，与 `apply_record` 返回 `Corrupt` 一致。
- `rebuildChecked_crashPrefix`：六个崩溃点前缀均良构，受检重放与 `rebuild` 一致。

`restoreStrict` 把孤儿检查与波次3 的水位一致性检查合取：

- `restoreStrict_none_of_orphan` / `restoreStrict_none_of_unsettled`：任一义务不满足
  即整体失败。
- `restoreStrict_agrees_with_restoreChecked`：良构日志上严格恢复等于波次3 的受检
  恢复——新义务只会**减少**成功结局。
- `restoreStrict_implies_rebuildChecked` / `restoreStrict_never_retires_unsettled`。

## `previous_epoch` 只取 `Instance` 记录

host `restore` 的 `last_epoch` 只对 `WalPayload::Instance` 记录取最大值（无则回退段
头），`open` 发布 `max(requested, last_epoch + 1)`；模型的 `lastEpoch` 对**所有**记录
取最大值。新增 `instanceEpoch` 并证明：

- `instanceEpoch_append` / `instanceEpoch_le_lastEpoch` / `lastEpoch_le_of_bound`。
- `lastEpoch_eq_instanceEpoch_of_dominated`：当每条记录的代次都不超过某条 `Instance`
  记录的代次（host 唯一能写出的形状）时，`lastEpoch` 就是 host 的 `previous_epoch`。
- `instanceEpoch_ignores_result` / `open_floor_below_result_epoch`：非 `Instance` 记录
  不抬高 `previous_epoch`，因此尾部若存在代次高于最后一条 `Instance` 的记录，host 的
  `open` 下限会低于该记录的代次——模型不得声称 `publishEpoch requested (lastEpoch log)`
  对这类日志就是 host 的下限。
- `instanceEpoch_append_instance`：追加 `Instance` 记录会抬高它。

可执行锚点：`instanceEpoch settledLog = 0` 而 `lastEpoch settledLog = 1`，直观显示
两者在无 `Instance` 记录的日志上并不相等（host 此时回退段头代次，段头未建模）。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake build
elan run leanprover/lean4:v4.35.0 lake env lean Checks/RecoveryWAL.lean
```

- `lake build`：`Build completed successfully (26 jobs)`，exit 0，
  `warningAsError=true` 下无警告。
- `sorry` 计数：`Formal/RecoveryWAL.lean` 与 `Checks/RecoveryWAL.lean` 均为 0。
- 公理审计（253 条）：19 条无公理、189 条仅 `propext`、45 条 `propext` +
  `Quot.sound`；**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。
- 可执行锚印证三处修正：
  - `rebuild [admit, result]` → `complete 0 9`（受理后直接结算）。
  - `rebuild [admit, effect, unknown]` → `unknown`；`rebuild [admit, unknown]` →
    `inProgress`。
  - `rebuildChecked [effect]` → `none`、`rebuildChecked [admit, result(其它 id)]` →
    `none`、`rebuildChecked settledLog` → `some`（良构）；`restoreStrict` 对孤儿日志
    返回 `none`、对良构日志返回 `complete 0 9`。

## 边界

本波仍是**模型证据**，不是精化证明。不绑定 `PWSW`/`PWLR` 字节、CRC、扇区原子写、
`fsync`/持久化顺序或真实掉电。仍未建模：槽的物理布局、`TableFull` 在服务层的传播、
压实触发时机、序号 `u64` 溢出、`open` 的 u32 溢出、段头代次回退、尾部坏记录丢弃与
中部 fail-closed 的区分、跨进程重启与整机断电。

本波新登记两处**模型与 host 的已知差异**，均未在本波消除：

1. host `apply_record` 对 `Result` 记录**无条件**覆盖状态（含已 `Complete` 的表项），
   模型保留「`done` 不被重写」。这只在 live API 无法产生的日志上分歧
   （`complete` 对已完成请求返回 `Conflict`），契约要求「有 Result 的请求只服务查询」，
   模型取更强的一侧。
2. host 恢复时的 `previous_epoch` 在无 `Instance` 记录时回退段头代次，模型未建模段头。

本波不关闭 DG-5，不勾选 7-G。
