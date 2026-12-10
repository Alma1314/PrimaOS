---
id: report-lean-wal-wave11
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-10
lifecycle: current
---

# DG-5 WAL 波次11：记录编码器与五种负载往返

## 结论与范围

波次10 闭合了 CRC32C 与段头编解码，但记录层只有解码（`parseRecord`）和锚用
字节构造，没有 `encode_record` 模型。本波把 host
`prima-runtime/src/recovery.rs::encode_record` 与五种 `WalPayload` 的字节布局
纳入模型，并证明编码后的记录用真 CRC 解析回原 `(total, seq)`。

定理数由 465 增至 **516**（+51）。新增内容全部是追加定义/证明；波次1–10 的
定理名、证明与公理类别不变。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `RecPayload`（`.instance`/`.admit`/`.effect`/`.result`/`.ack`） | 五种 `WalPayload` 变体 |
| `kindByte` / `payloadLen` / `clientCookie` / `dataOf` | kind 字节、负载长、记录头 cookie、Effect/Result 数据 |
| `bodyBytes` | 各负载的字节布局（Instance 12 B、Admit 16 B、Effect 16+data、Result 20+data、Ack 8 B） |
| `encodeRecordHeader` | `encode_record` 的前 36 B：magic、版本、kind、flags、负载长、seq、epoch、4 个零、cookie |
| `encodeRecord` | `encode_record`：header + CRC32C(header + 4 零 + 负载) + 负载 |
| `parseRecord_encode` | `parse_record ∘ encode_record`（含五种负载推论） |

记录头布局：0 magic、4 版本、6 kind、7 flags、8 负载长、12 seq、20 epoch、
24–27 零、28 cookie、36 存储 CRC、40 负载。CRC 输入与 host 的
`crc32c_parts(&bytes[..36], &[0;4], payload)` 一致。

## 本波证明的性质

**编码与读回**

- `encodeHeader_length`（36）、`encode_length`（`40 + payloadLen p`）。
- `encodeHeader_all_lt` / `bodyBytes_all_lt` / `zeros_all_lt`：编码字节界。
- `encode_crc_lt`：CRC 输入字节 < 256 时结果 < `2^32`。
- 通用拼接读：`byteAt_append_left/right`、`readU16/U32/U64_append_left/right`；
  `byteAt_leBytes`、`readU32_leBytes4`。
- header 层读回：`readU32_hdr_0`、`readU16_hdr_4`、`byteAt_hdr_6/7`、
  `readU32_hdr_8`、`readU64_hdr_12`、`readU32_hdr_20`、`readU64_hdr_28`。
- 记录层读回：`readU32_enc_0`、`readU16_enc_4`、`byteAt_enc_6/7`、
  `readU32_enc_8`、`readU64_enc_12`、`readU32_enc_20`、`readU64_enc_28`。
- 边界：`readU32_enc_36`（offset 36 的存储 CRC）、`encode_take36`、
  `encode_drop40`。

**解析判决与圆整**

- `kindByte_ge_one`/`kindByte_le_five`/`kindByte_lt`。
- `recordCrcOk_encode`：编码记录携带自身有效 CRC。
- `headerValid_encode`：在 `flags ≤ 1`、负载长 < `2^32` 且 ≤ `MAX_PAYLOAD_BYTES`
  时 header 合法。
- `shapeValid_instance/admit/effect/result/ack`：五种负载的形状检查（含
  Effect/Result 数据长 ≤ `MAX_DATA_BYTES`、Ack 的 cookie 与 `next_seq` 非零）。
- `parseRecord_encode`：通用圆整，返回 `.ok (40 + payloadLen p) seq`；
  `parseRecord_encode_instance/admit/effect/result/ack` 五种负载推论。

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
- 公理审计共 516 条，与 516 条定理声明一一对应：34 条无公理、261 条仅
  `propext`、209 条 `propext` + `Quot.sound`；无 `Classical.choice`、
  `sorryAx` 或 native 求值。本波 51 条中 16 条仅 `propext`、35 条为
  `propext` + `Quot.sound`。
- `#eval` 锚（波次11）：
  - Instance 记录长度 52；`parseRecord` 得 `some (52, 1)`。
  - Admit 得 `some (56, 7)`；Effect（数据 3 B）得 `some (59, 7)`；
    Result（数据 3 B）得 `some (63, 7)`；Ack 得 `some (48, 7)`。
  - 清零 offset 36 的 CRC → fault 3（`checksum`）。
  - `flags = 2` → fault 6（`other`，header 的 flags 检查拒绝）。

## 边界

仍是**模型证据**，不是精化证明：

1. `encodeRecord` 是纯函数，不建模 host 在 flags 非法、负载超限、Ack 零 cookie
   等输入上的 `Err` 返回；圆整定理带有相应的前置条件，解码侧仍会拒绝。
2. `WalWriter::append` 的容量检查、`used`/`next_seq` 更新与“失败不半写”仍未
   建模；本波只覆盖单条记录的编解码。
3. 负载字段用 `Nat` 表达，偏移/长度不建模机器字回绕；数据字节在圆整中要求
   < 256（CRC 有界性），与 host 的 `u8` 一致。
4. 服务身份匹配、`instance_epoch` 单调发布与 `set_instance_epoch` 重编码、
   真实扇区原子性、`fsync` 顺序、整机断电与跨进程重启仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。

## 后续更正（波次13）

本波部分 `simp` 收尾证明（`headerValid_encode`、五种 `shapeValid_*`、
`parseRecord_encode` 等 12 条）通过 `Bool`/`BEq` 化简引入了
`Classical.choice`，本报告当时的“无 Classical.choice”与分类计数（34/261/209=504，
少于 516）因此有误。波次13 用 `decide`/`rw` 与 `nat_eq_beq`/`nat_ne_beq`
重写了这些收尾证明，审计恢复 choice-free；最终计数见
[波次13 报告](2026-12-10-lean-wal-wave13.md)。
