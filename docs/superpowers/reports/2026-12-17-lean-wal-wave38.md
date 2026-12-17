---
id: report-lean-wal-wave38
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次38：RequestLog 实时请求 API 状态机

## 结论与范围

波次36–37建立了请求表精确恢复与记录字段解码。本波建模
`prima-runtime/src/recovery/requests.rs` 的实时 API：`admit`、`effect`、
`complete`、`unknown` 与 `query`，把状态校验、表满/冲突/Retired 规则、真实
字节追加（经 `appendModelCap`）与追加失败时的内存不变性接在一起。新增 35 条
定理，定理数 808 → **843**。

## 模型

| Lean | host `requests.rs` |
|---|---|
| `LogErr` (`request`/`wal`)、`RqLog` | `RequestError` 与 `RequestLog` 的 writer/请求表/确认表/记录列表组合 |
| `logAdmit` / `AdmitOutcome` | `admit`：Retired、重复 id Existing/Conflict、16 项表满、先追加 Admit 再改表 |
| `logEffect` | `effect`：仅 `Admitted` 追加，`EffectPending` 同 `crc32c` 幂等否则 Conflict，终态冲突 |
| `logComplete` | `complete`：仅 `Admitted`/`EffectPending` 允许，写 Result 与 `resultEpoch` |
| `logUnknown` | `unknown`：仅 `EffectPending` 允许，写 `FLAG_UNKNOWN`、空数据、`resultHash=0` |
| `queryLog` / `RqQuery` / `QueryLiveOut` | `query`：NotFound/InProgress/Unknown/Complete，Complete 扫描记录列表取最后匹配的非 UNKNOWN Result；缺失报 corrupt |

## 本波证明的性质

- **Admit**：`logAdmit_retired`、`logAdmit_existing`、`logAdmit_conflict`、
  `logAdmit_tableFull` 分别覆盖水位内拒绝、同 op/arg 重复不追加、参数冲突与
  16 项表满；`logAdmit_success_fields` 证明成功追加后表项等于
  `newAdmitEntry`、记录列表增长、writer used/nextSeq 更新；`logAdmit_append_full_preserves`
  与 `logAdmit_append_err_preserves` 证明追加错误不触碰请求表/确认表/记录列表，
  且保留 `appendModelCap` 返回的 writer 状态；`logAdmit_seqExhausted_partial_write`
  复现 seq 耗尽的部分写。
- **Effect**：`logEffect_missing_badState`、`logEffect_complete_conflict`、
  `logEffect_unknown_conflict`、`logEffect_pending_same_idempotent`（同 hash
  不追加不改状态/used）、`logEffect_pending_conflict`、`logEffect_admitted_success`/
  `logEffect_admitted_pending`、`logEffect_append_full_preserves`。
- **Complete/Unknown**：`logComplete_missing_badState`、`logComplete_terminal_conflict`、
  `logComplete_success_admitted`/`_pending`、`logComplete_append_full_preserves`；
  `logUnknown_missing_badState`/`_admitted_badState`/`_terminal_conflict`/`_success`。
- **Query**：`logQuery_notFound`、`logQuery_inProgress`、`logQuery_effectPending_unknown`、
  `logQuery_explicit_unknown`、`logQuery_complete_finds_result`、
  `logQuery_complete_ignores_unknown_flag`、`logQuery_complete_last_match`（最后匹配
  结果生效）、`logQuery_complete_missing_corrupt`；辅助 `lastCompleteResult_single`
  与 `_two_matches`。
- 验证：`lake build` 成功；Formal/Checks 单文件检查 exit 0、零错误零警告；
  `sorry` 0。公理审计共 843 条：39 无、425 仅 `propext`、379 `propext` +
  `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 35 条全部仅
  `propext`。

- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。

## 验证锚（波次38）

- admit→effect→complete 生命周期：`([0], 1, 1, 56, 2, 0)`；Query 分别
  NotFound `(0,0,[])`、InProgress `(1,0,[])`、Unknown `(2,0,[])`、Complete
  `(3,5,[4,5])`；写入字节与 `encodeRecord` 相等。
- 重复同数据 effect：used/记录数/nextSeq 均不变 `(115, 115, 2, 3)`。
- unknown：仅 `effectPending` 成功 `([], 1, 3, 175, 4, 0)`；`admitted` 返回
  `[98,3]`（badState）；终态返回 `[98,1]`（conflict）；显式 Unknown 查询
  `(2, 1, [3])`。
- 重复 admit：同参数 `([1,2,5], 1, 3, 177, 4, 0)`（Existing Complete 5，无增长）；
  不同 op `[98,1]`；水位内 `[98,5]`（retired）；16 条满表 `[98,2]`（tableFull）。
- Query Complete：多结果取最后 `(3, 5, [7, 8])`；只有 UNKNOWN flag 结果
  `[9]` 时 `(9, 0, [])`（corrupt）。
- 容量不足：admit `[98,11]`（wal full，表/记录不变）；effect `[98,11]` 保留
  已受理状态。seq 耗尽 admit：`(12, 56, true, 0, 0, 2048)`（部分写但 nextSeq
  仍为 `u64Max`，表/记录为空）。

## 边界

仍是**模型证据**，不是精化证明：

1. `RqLog.st` 的字节初值与段头不在本模块构造；尚未把 `parseRecordExact` 接到
   `restoreModel`/`RequestLog::open/create/attach` 的整段恢复生命周期。
2. `acknowledge` 与 `Ack` 追加、`compact_into`、`switch.rs` 的 `PWSW` 控制块、
   `compact_and_publish` 与 `attach_active` 尚未建模。
3. `query` 的 payload 扫描在已接受记录列表 `recs` 上进行，不直接重扫字节；
   `RecordRef` 与字节一致性由后续波次连接；固定槽位索引、服务层接线、真实
   扇区原子性、`fsync`、断电/跨进程重启仍未覆盖；不是 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
