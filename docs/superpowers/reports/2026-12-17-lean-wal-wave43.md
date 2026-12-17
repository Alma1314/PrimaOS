---
id: report-lean-wal-wave43
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次43：scan_segment 短缓冲、WalWriter 访问器与 RequestLog 只读视图

## 结论与范围

本波补齐 `recovery.rs::scan_segment` 的短缓冲语义、`WalWriter::open` 的
`tail_truncated`/`used`/`capacity`/`next_seq`/`bytes` 访问器模型，以及
`requests.rs` 的 `acknowledged`/`watermark`/`state`/`completed_epoch`/`used`/
`capacity`/`segment_bytes` 只读视图。新增 40 条定理，定理数 1004 → **1044**。

## 模型

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `ScanSegOut` / `scanSegmentModel` | `scan_segment`：`parseHeader` 后扫描 `bytes[32..min(segment_bytes,len)]`；短缓冲只扫实际字节 |
| `WalWriterModel` / `openWriterModel` | `WalWriter::open`：解析段头、拒绝超声明容量缓冲、扫描、`appendSeq` 耗尽拒绝、`tail_truncated` 标记与撕裂尾零区、`used/capacity/next_seq/bytes` 访问器 |
| `logAcknowledged` / `logWatermark` / `logState` / `logCompletedEpoch` / `logUsed` / `logCapacity` / `logSegmentBytes` | `RequestLog::acknowledged/watermark/state/completed_epoch/used/capacity/segment_bytes` |

## 本波证明的性质

- **Scan segment**：`scanSegmentModel_headerError`、`_spec`、`_shortBuffer_ok`/
  `_shortBuffer_err`（`len < segment_bytes` 时按实际长度扫描而非 BadHeader）、
  `_bounds`（used 界）、`_short_tail_true`、`_matches_openSegment`（长缓冲时与
  `openSegmentModel` 的扫描信息一致）。
- **WalWriter**：`openWriterModel_none_headerError`/`_none_badLength`/
  `_none_scanError`/`_none_seqExhausted`；`openWriterModel_ok_spec`（tail=true 零区、
  tail=false 原字节/保留后缀、used=32+used、nextSeq/capacity）与
  `_ok_matches_openSegmentModel`；访问器 `writerTailTruncated_open_true/false`、
  `writerUsed_eq`、`writerCapacity_eq_header`、`writerNextSeq_eq`、
  `writerBytes_tail_true_zeros`/`_tail_false_unchanged`。
- **RequestLog 访问器**：`logAcknowledged_zero`、`logAcknowledge_after_ack`；
  `logWatermark_ge_ack`/`_ge_maxSeq`/`_ge_one`/`_no_entries`/`_after_admit`/
  `_no_rewind_after_ack`（经 `rqMaxSeq`/`satNext`）；`logState_none_iff`/`_some_iff`/
  `_after_complete`/`_after_unknown`；`logCompletedEpoch_none_of_absent`/
  `_after_complete`/`_after_unknown`/`_none_of_unsettled`；`logUsed_eq`/`_after_ack`、
  `logCapacity_eq`、`logSegmentBytes_eq`；辅助 `rqMaxSeq_mem_ge`。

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
- 公理审计共 1044 条，与 1044 条定理声明一一对应：46 无、526 仅 `propext`、
  472 `propext` + `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 40
  条：5 无、9 仅 `propext`、26 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次43）：
  - scanSegmentModel 正常/含后缀/短缓冲/坏头/撕裂尾：
    `[1,17,4,160,1,56,1,0]`、`[1,17,4,160,1,56,1,0]`、
    `[1,18,5,108,1,56,1,1]`、`[0,1]`、`[1,18,5,108,1,56,1,1]`；
  - openWriterModel 正常/后缀/tail=true/短缓冲/坏头/seq 耗尽：
    `[1,88,2,160,0,160,1]`、`[1,88,2,160,0,164,0]`、
    `[1,88,2,108,1,108,1]`、`[0]`、`[0]`、`[0]`；
  - RequestLog 访问器：空 watermark/acknowledge 成功/状态与代次与 used 锚
    输出（如 `[1,1,6,6,0,1,80,512,512]`、complete 状态 2/epoch 52、
    `[32,512,512]`）。

## 边界

仍是**模型证据**，不是精化证明：

1. `scanSegmentModel` 复用现有 `scanAux` 的字节模型，尚未把扫描出的记录字段
   直接解码为 `List RawRec` 并接入 `restoreModel`/`openLogModel`（记录解码单条由
   波次37 给出，整段解码桥留待后续）。
2. 扫描 visitor 的 `record_ack`/`apply_record` 错误短路与 `scan_segment` 回调
   语义未在整段模型中组合；`RequestLog` 的写入/配置服务接线、旧同步协议、
   Gate 请求排除与真实 `fsync`/扇区/断电不在范围；不是 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
