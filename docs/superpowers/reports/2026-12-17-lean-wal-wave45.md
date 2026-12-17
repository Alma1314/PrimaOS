---
id: report-lean-wal-wave45
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次45：单遍字节恢复错误优先级与字节查询桥

## 结论与范围

波次44把段字节解码为记录列表后交给 `restoreModel`，与 host 单遍
`scan_segment(bytes, visitor)` 在“先前记录恢复错误 + 后续字节扫描错误”同时
存在时的错误优先级不同。本波建模 host 单遍恢复 `restoreBytesModel`：逐条
解码并立即应用 `recordRqAck`/`applyRqRecord`，visitor 错误立即短路，随后做
尾部截断与确认水位退休检查；并建模字节级 `query` 重扫
（`lastCompleteResultBytes`/`queryBytesModel`）及其与 `queryLog` 的等价性。
新增 35 条定理，定理数 1127 → **1162**。

## 模型

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `RestoreByteFault | request (e : RqErr) | scan (f : FullFault)` | `restore` 扫描回调错误（`RecordError`）与 `WalError` 扫描错误 |
| `restoreBytesAux` / `restoreBytesModel` | 单遍 `scan_segment`+visitor：`record_ack`/`apply_record` 错误短路、序列递增、尾部截断（short/incomplete/checksum+零）、`retireAux` 与 `previous_epoch` |
| `queryBytesScanAux` / `lastCompleteResultBytes` / `queryBytesModel` | `RequestLog::query` 的 Complete 重扫：取最后匹配非 `FLAG_UNKNOWN` Result，缺失 corrupt，尾部/扫描错误处理 |

## 本波证明的性质

- 单遍扫描：`restoreBytesAux_tail_stop`、`_parse_err`、`_badSequence`、`_ok`；
  `restoreBytesAux_encodeMany`、`restoreBytesModel_encodeMany_tailStop`/`_scanErr`
  与 `restoreBytesModel_encode_badSequence` 证明正常/尾部/错误路径。
- **错误优先级**：`precedesAll_head_false`、`restoreBytesModel_visitor_error_preempts_later_scan_error`、
  `restoreBytesModel_dupConflict_preempts_tail`、`_ackRegression_preempts_tail`、
  `_tableFull_preempts_tail`、`_ackTableFull_preempts_tail`、
  `_effectMissing_preempts_tail` 证明 visitor 错误先于后续坏字节（含 badMagic/
  checksum 等）返回 request 错；`restoreStep_ack_zero_cookie`/`_zero_seq`/
  `_regress` 覆盖 Ack 回调错误映射。
- 尾部/退休：`restoreBytesModel_shortTail_retires_complete`（short 尾保留前缀并
  按 Ack 水位退休 Complete）、`_shortTail_unsettled_corrupt`（水位内未结算→
  corrupt）、`restoreBytesModel_attach_agrees`。
- 查询字节桥：`queryBytesScanAux_ok`/`_tail_stop`/`_badSequence`/`_err`、
  `queryBytesScanAux_encodeMany`、`scanMatchList_eq_lastCompleteResult_or`、
  `lastCompleteResultBytes_encodeMany_tailStop`/`_err`、
  `lastCompleteResultBytes_selects_last_ignoring_unknown`（最后匹配且忽略
  `FLAG_UNKNOWN`）、`queryLog_eq_queryBytesModel_canon`（与波次38 `queryLog`
  在规范编码段一致）、`queryBytesModel_complete_missing_corrupt`。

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
- 公理审计共 1162 条，与 1162 条定理声明一一对应：54 无、531 仅 `propext`、
  577 `propext` + `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 35
  条：4 仅 `propext`、31 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次45）：
  - 混合单遍恢复（含 Ack 退休）`[1, 2, 0, 1, 9, 2]`；
  - duplicate admit conflict + bad magic / bad checksum → `[0, 11]`/`[0, 11]`
    （request conflict 优先）；Ack regression + 坏尾 → `[0, 14]`；TableFull
    （admit/ack）+ 坏记录 → `[0, 12]`/`[0, 12]`；
  - short/incomplete/checksum+零尾 + Ack 退休 → `[1, 1, 0, 1, 9, 2]`；
    中部坏记录/checksum 非零尾 → `[0, 107]`/`[0, 102]`；
  - query 最后 Complete `[1, 0, 1, 4]`；FLAG_UNKNOWN 忽略 `[0]`；缺失 `[0]`；
    短尾仍匹配 `[1, 0, 1, 3]`；与 `queryLog` 对比 `[[1,0,1,4],[1,0,1,4]]`。

## 边界

仍是**模型证据**，不是精化证明：

1. `parseRecordExact` 对 Ack 零 cookie/零 watermark 记录按 `.badHeader` 拒绝，
   因此字节单遍路径在进入 `recordRqAck` 前即返回 scan 错误（锚 `[0,105]`）；
   `restoreStep_ack_zero_cookie`/`_zero_seq` 证明 visitor 层对同类 raw 记录的
   `.corrupt` 映射。该差异与 host 的 `parse_record` 先验形状检查一致，已在注释登记。
2. 单遍模型以记录区字节为输入，段头解析/缓冲短错误由 `openLogFromBytesModel`/
   `attachLogFromBytesModel` 组合；未建模服务层接线、物理槽位、外部监督者、
   真实扇区/`fsync`/断电与跨进程重启。
3. 不是 Rust 精化证明；`query` 的字节模型按规范解码/尾部前提证明等价，错误
   细分（`CorruptTail` vs `WalError`）在模型中合并表示。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
