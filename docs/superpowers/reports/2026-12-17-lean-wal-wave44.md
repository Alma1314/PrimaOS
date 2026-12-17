---
id: report-lean-wal-wave44
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次44：整段字节解码与 restore/open/attach 桥

## 结论与范围

波次37只建模单条 `parse_record` 的字段解码与错误分类；波次43的
`scanSegmentModel` 只返回 `ScanInfo` 而不解码记录。本波把整段记录区字节解码为
`List DecodedRecord`（含零尾、short/incomplete/checksum+零尾撕裂尾与中部错误
分类），并组合 `restoreModel`、`openWriterModel`、`openLogModel`、
`attachLogModel`，形成字节级 `openLogFromBytesModel`/`attachLogFromBytesModel`
桥。新增 83 条定理，定理数 1044 → **1127**。

## 模型

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `FullFault` / `DecodeScanOut` / `decodeScanAux` / `decodeScan` | `scan` + `parse_record` 整段扫描：解码记录列表、`ScanInfo`、尾部截断与错误 |
| `decodedMany` / `decodedToRaw` / `restoreDecoded` | 解码记录列表映射为 `RawRec` 后经 `restoreModel` 重建请求表/确认水位/previous_epoch |
| `DecodeSegOut` / `decodeSegmentModel` | `parseHeader` + 记录区（`min(segment_bytes,len)`）整段解码 |
| `LogBytesOut` / `openLogFromBytesModel` / `attachLogFromBytesModel` | 段字节 → decode → `openWriterModel` → `openLogModel`/`attachLogModel` 组合与错误映射 |

## 本波证明的性质

- 单条往返：`parseRecordExact_encode_any`、`recordTotal_encode_append`、
  `encode_take_recordTotal`、`decodeScanAux_encode_cons`、`decodeScan_encode_*`
  （零尾/short/incomplete/checksum+零/checksum+非零），以及 `encodablePayload`
  相关前提/边界。
- 规范多记录：`decodeScanAux_encodeMany_some`/`_none`、
  `decodeScan_encodeMany_zero/shortTail/incompleteTail/checksumZeroTail/
  checksumBadTail/fault`、`decodeSegmentModel_encodeMany`，证明规范
  `encodeMany` 列表解码后记录字段/顺序、`records/used/lastSeq/tail` 与输入一致；
  `decodeSegmentModel_matches_scanSegment_canon`/`_shortTail` 与波次43扫描
  info 对照。
- 错误/尾部：`decodeScanAux_zero`/`_short`/`_badSequence`/`_incomplete`/
  `_checksum_zero`/`_checksum_err`/`_err`、`decodeScan_encode_badSequence`、
  `decodeScan_mid_badMagic`/`_badVersion`/`_badKind`/`_badHeader`/`_tooLarge`；
  `decodeSegmentModel_headerError`/`_spec`/`_shortBuffer`/`_fault`。
- 恢复/开启/挂载桥：`restoreDecoded_eq_restoreModel`、`map_decodedToRaw_decodedMany`、
  `restoreDecoded_decodedMany`、`openWriterModel_encodeMany_canon`；
  `openLogFromBytesModel_spec`/`_ok`/`_headerError`/`_shortBuffer`/`_scanError`/
  `_writerError`/`_openError`/`_epochOverflow`/`_full`/`_seqExhausted`/`_canon`；
  `attachLogFromBytesModel_spec`/`_ok`/`_headerError`/`_shortBuffer`/`_restoreError`/
  `_scanError`/`_writerError`/`_noPublish`/`_canon`；
  `createLogModel_decode` 与 `wave44_lifecycle_*`/`wave44_ack_*` 端到端闭式定理。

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
- 公理审计共 1127 条，与 1127 条定理声明一一对应：54 无、527 仅 `propext`、
  546 `propext` + `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 83
  条：8 无、1 仅 `propext`、74 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次44）：
  - 单条五类（Instance/Admit/Effect/Result/Ack）`decodeSegmentModel`/`decodeScan`
    成功，输出 seq/epoch/flags/payload 摘要、used、tail；
  - 规范混合记录解码 `[1,4,4,228,4,0,...]`（4 条、used 228、lastSeq 4、tail 0）
    与含 Ack 记录 `[1,3,3,165,3,0,...]` 及 `restoreDecoded`/`restoreModel`
    恢复水位；
  - 撕裂/错误：short/incomplete/checksum+零尾 `tail=1` 保留前序记录；checksum
    非零尾、badMagic/badVersion/badKind/badHeader/tooLarge、坏序号等错误码；
  - `createLogModel` 生成字节重开解码、torn tail 清零 + `tailTruncated=1`、
    `openLogFromBytesModel` 发布 epoch 5→6、attach 保持 epoch=5 且无新记录。

## 边界

仍是**模型证据**，不是精化证明：

1. `decodeScan` 先完整解码记录列表再交给 `restoreModel`，未在扫描回调层逐步交错
   `record_ack`/`apply_record` 错误短路（若同时存在后续扫描错误与先前恢复错误，
   错误优先级可能与 host 单遍 visitor 不同）；正常/规范与单独错误路径已证。
2. `openLogFromBytesModel`/`attachLogFromBytesModel` 的错误类型把部分扫描/写入器
   错误合并为 `LogErr` 分类；`RequestLog::query` 仍扫 `RqLog.recs` 而无字节重扫；
   固定槽位物理布局/服务层接线未建模。
3. 真实扇区原子性、`fsync`、断电/跨进程重启、外部监督者不在范围；不是 Rust
   精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
