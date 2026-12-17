---
id: report-lean-wal-wave37
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次37：精确记录字段解码与错误分类

## 结论与范围

波次36建模了请求表与确认水位的恢复语义，但输入是已解码的记录负载。本波补
`prima-runtime/src/recovery.rs::parse_record` 的字段解码与精确错误分类
（旧 `parseRecord` 只返回总长与 `seq`，把错误合并为 `.other`），新增
`DecodeFault`、`DecodedRecord`、`ExactParseOut`、`decodeRecordPayload` 与
`parseRecordExact`，并证明五种负载的编码往返及逐分支错误定理。新增 48 条定理
（含 15 条字段读回辅助引理），定理数 760 → **808**。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `DecodeFault` | `WalError` 中与记录解析对应的分支：`Incomplete/BadMagic/BadVersion/BadKind/BadHeader/TooLarge/Checksum` |
| `DecodedRecord` | `RecordRef`：`seq`、`instance_epoch`、`flags` 与 `WalPayload` |
| `ExactParseOut` / `parseRecordExact` | `parse_record`：顺序检查长度、magic、version、kind、flags、负载上限、总长、真实 CRC32C 与按 kind 形状/字段提取 |
| `decodeRecordPayload` | 五种 kind 的负载字段提取与形状校验 |

## 本波证明的性质

- 往返：`decodeRecordPayload_encode_{instance,admit,effect,result,ack}` 与
  `parseRecordExact_encode`/`_encode_{instance,admit,effect,result,ack}` 证明满足
  字段宽度、数据字节与形状前提时，`parseRecordExact (encodeRecord seq epoch flags p)`
  返回原 `seq/epoch/flags/payload` 与 `40 + payloadLen p`。
- 兼容：`parseRecordExact_encode_matches_parseRecord` 证明成功解码时旧
  `parseRecord recordCrcOk` 对 `bs.take total` 返回同一 `total`/`seq`；
  `parseRecordExact_ok_bounds` 给出总长界 `40 ≤ total ≤ bs.length`。
- 前置错误：`parseRecordExact_incomplete_short`、`_badMagic`、`_badVersion`、
  `_badKind`、`_badFlags`、`_tooLarge`、`_incomplete_total`、`_checksum`
  逐分支对应 Rust 的检查优先级（其中 CRC 检查先于形状检查）。
- 形状错误：`parseRecordExact_badHeader_{instance_len,instance_cookie,admit_len,
  effect_short,effect_tooLarge,effect_len,result_short,result_tooLarge,result_len,
  ack_len,ack_cookie,ack_seq}` 覆盖五种 kind 的长度、数据上限、长度一致性与
  Ack 非零 cookie/nextSeq 约束。
- 字段读回辅助：`readU16_leBytes2`、`readU64_leBytes8`、`readU32/U64_body_*`、
  `drop16_body_effect`、`drop20_body_result` 等。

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
- 公理审计共 808 条，与 808 条定理声明一一对应：39 条无公理、390 条仅
  `propext`、379 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 48 条：20 仅 `propext`、28 `propext` +
  `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次37）：
  - instance `encodeRecord 1 2 0 (.instance 3 4)` →
    `some (1, 2, 0, 1, [3, 4], 52)`；
  - admit → `some (7, 0, 0, 2, [9, 5, 1, 0, 171], 56)`；
  - effect → `some (7, 0, 0, 3, [9, 5, 171, 3], 59)`；
  - result → `some (7, 0, 0, 4, [9, 5, 0, 171, 3], 63)`；
  - ack → `some (7, 0, 0, 5, [9, 5], 48)`；
  - 错误 tag：badMagic 2、badVersion 3、badKind 4、badFlags 5、tooLarge 6、
    checksum 7、incomplete 1、长度不足/总长不足 1、形状错误 5。

## 边界

仍是**模型证据**，不是精化证明：

1. `parseRecordExact` 使用真实 `recordCrcOk`，但只验证成功编码记录的往返与
   错误分支的前提式定理；不主张任意字节的完整语义等价证明。
2. 尚未把 `parseRecordExact` 接到字节级 `restoreModel`/`RequestLog::open`
   的整段扫描；`RequestLog::open/create/attach`、实时请求 API、
   `acknowledge`、`compact_into` 与 `switch.rs` 控制块仍未建模。
3. 不建模固定槽位索引、`Block/`服务层接线、真实扇区原子性、`fsync` 与
   整机断电/跨进程重启；不是 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
