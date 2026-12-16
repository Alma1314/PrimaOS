---
id: report-lean-wal-wave36
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次36：请求表精确重建与确认水位恢复模型

## 结论与范围

波次35覆盖段级撕裂尾上的 `open → append(Instance) → setEpochModel → reopen`
生命周期。本波首次把 `prima-runtime/src/recovery/requests.rs` 的记录级恢复
逻辑按精确字段与错误分类建模：`apply_record`、`record_ack`、扫描恢复
`restoreScanAux`、扫描后退回检查 `retireAux` 与 `previous_epoch` 段头回退。
新增 63 条定理（含辅助引理），定理数 697 → **760**。

模型保留 Rust 实际语义中的细节：`Result` 覆盖已有条目（包括已 `done` 的条目，
与旧抽象 `markDone` 的“保持已完成”不同，差异沿用波次5登记）、`FLAG_UNKNOWN`
决定 `Complete`/`Unknown` 与 `result_epoch` 写入、重复 `Admit` 的 `Conflict`、
缺少 `Admit` 的 `Effect`/`Result` 报 `Corrupt`、16 项表满 `TableFull`、确认水位
零 cookie/零水位/回退报 `Corrupt`、16 个客户端确认表满。

## 模型

| Lean | host `requests.rs` |
|---|---|
| `RqState` / `RqEntry` / `RqTable` | `RequestState` / `Entry` / 16 槽 `entries`（列表抽象，未建模槽索引顺序） |
| `applyRqRecord` | `apply_record`：Admit/Effect/Result/Ack/Instance 分支与 `RqErr` 分类 |
| `AckList` / `findAck` / `setAck` / `recordRqAck` | `record_ack` 与 16 槽 `acknowledged` 水位表 |
| `acknowledgedNext` / `retiredRq` / `retireAux` / `retireFilter` | `acknowledged_for` 与 `restore` 的扫描后退回检查 |
| `restoreStep` / `restoreScanAux` / `finishRestore` / `restoreModel` | `RequestLog::restore` 的记录级扫描、`previous_epoch` 取最大 `Instance` 代次或段头回退 |

## 本波证明的性质

- `applyRqRecord` 精确分支：`applyRqRecord_admit_new`/`_existing_same`/
  `_existing_conflict`/`_full`；`_effect_missing`/`_effect_open`/
  `_effect_complete`/`_effect_unknown`；`_result_missing`/`_result_present`/
  `_result_flags0`/`_result_flags1`；`applyRqRecord_update_find` 与
  `updateRq_length`/`findRq_update_same`/`_other` 更新性质。
- 确认表：`recordRqAck_zero_cookie`/`_zero_seq` 拒绝；`_regress` 拒绝水位回退；
  `_same_ok`/`_new_ok` 写入并更新水位；`_full` 在第 17 个客户端拒绝；`_same_updates_watermark`/
  `_new_adds_watermark`。
- 退回检查：`retireAux_filter` 证明全部已结算的退回条目恰好被过滤为
  `retireFilter`；`retireAux_unsettled_retired_corrupt` 证明水位内未结算
  `Admitted`/`EffectPending` 整体 fail-closed；`finishRestore_ok`/
  `finishRestore_corrupt`、`previousEpochOf_zero`/`_nonzero` 与扫描组合。
- 闭式生命周期（`restoreModel_closed_*`）：完整
  `admit → effect → result`、重复 `Admit` 冲突、无 `Admit` 副作用损坏、`Ack`
  回收已 `Complete` 条目、`Ack` 覆盖未结算条目损坏、`Instance` 代次与零代次
  段头回退、重复 `Result` 覆盖、`FLAG_UNKNOWN` 结果为 `Unknown`。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake build Formal.RecoveryWAL
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/RecoveryWAL.lean
```

- `lake build` 成功；两个单文件检查 exit 0、零错误零警告；`sorry` 0。
- 公理审计共 760 条，与 760 条定理声明一一对应：39 条无公理、370 条仅
  `propext`、351 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 63 条：3 无、58 仅 `propext`、2 `propext` +
  `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次36）：
  - 完整生命周期恢复 `some (1, some (7, some 13, some 2, 2), 0, 1)`（表 1 条、
    状态 Complete、无确认、段头回退代次 1）；
  - 重复 `Admit` 冲突错误 1、无 `Admit` 的 `Effect` 损坏错误 4；
  - `Ack` 回收 `Complete` → `some (0, [(9, 2)], 1)`；`Ack` 覆盖未结算 `Admit`
    → 错误 4；
  - `Instance(5)` 代次 5、零代次回退 7；
  - 重复 `Result` 覆盖为 `some (7, none, some 2, 2)`；`FLAG_UNKNOWN` 为
    `some (7, some 13, some 3, 3)`；
  - 16 条 `Admit` 后表长 16，第 17 条返回 `tableFull` 错误 2。

## 边界

仍是**模型证据**，不是精化证明：

1. `RqTable` 以列表表达条目，不建模固定槽位索引、插入空槽顺序或
   `find/slot` 的物理布局；`RqErr` 合并了 WAL 错误（`Wal(...)`）之外的状态错误。
2. `restoreModel` 的记录输入是已解码 `RecPayload`，尚未接字节级 `parse_record`
   字段提取；`RequestLog::open/create/attach`、盘上段头/记录编码组合、
   `admit/effect/complete/unknown/query` 实时 API、`acknowledge` 追加、
   `compact_into` 与 `switch.rs` 控制块留待后续波次。
3. `previous_epoch` 只建模 `Instance` 记录最大代次与段头回退，未接
   `WalWriter::open` 的尾部清零/发布组合。
4. 真实扇区原子性、`fsync`、整机断电/跨进程重启不在范围；不构成 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
