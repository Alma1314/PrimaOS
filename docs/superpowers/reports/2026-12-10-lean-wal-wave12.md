---
id: report-lean-wal-wave12
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-10
lifecycle: current
---

# DG-5 WAL 波次12：`WalWriter::append` 容量、错误与状态更新

## 结论与范围

波次11 闭合了单条记录的 `encode_record`/`parse_record` 往返，但 `WalWriter`
只是字节级 `open` 模型（波次8–9），没有 append。本波把 host
`prima-runtime/src/recovery.rs::WalWriter::append` 的分支顺序、写入位置与状态更新
纳入模型，定理数由 516 增至 **539**（+23）。

模型忠实保留一个 host 行为：序号耗尽（`next_seq == u64::MAX`）时，host 已经
把记录写入缓冲并推进 `used`，随后 `checked_add(1)` 失败返回 `BadHeader`，且
`next_seq` 赋值未发生。本波用 `append_seqExhausted` 明确证明这种“先写后错”的
部分写状态，而不是把它当作无副作用的错误。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `WriterState {bytes, used, nextSeq}` | `WalWriter {bytes, capacity, used, next_seq}`（容量取 `bytes.length`） |
| `writeRecord` | `encode_record` 写入 `bytes[used..capacity]`：前缀保持、记录 + 旧后缀 |
| `payloadError` | `encode_record` 内的 `flags & !FLAG_UNKNOWN`、Effect/Result `MAX_DATA_BYTES`、Ack 零 cookie/序号校验 |
| `appendModel` | `append`：负载长 > `MAX_PAYLOAD_BYTES` → 容量 → 编码校验 → 写入 → `used`/`next_seq` |

分支顺序与 host 一致：`payload_len > MAX_PAYLOAD_BYTES`（`TooLarge`）、
`used + needed > capacity`（`Full`）、`encode_record` 的 payload 校验
（`BadHeader`/`TooLarge`）、写入、`used += total`、`next_seq = seq + 1`。

## 本波证明的性质

**写入助手**

- `writeRecord_take`：`(writeRecord bytes rec start).take start = bytes.take start`。
- `writeRecord_drop`：`.drop start = rec ++ bytes.drop (start + rec.length)`。
- `writeRecord_length`：`start + rec.length ≤ bytes.length` 时长度不变。
- `take_length_eq`：范围内 `(bytes.take start).length = start`。

**错误分支（状态不变）**

- `append_tooLarge`：负载长超限 → `.err .tooLarge st`。
- `append_full`：容量不足 → `.err .full st`。
- `append_payloadError`：编码校验失败 → `.err e st`。
- `payloadError_badFlags` / `effectTooLarge` / `resultTooLarge` /
  `ackZeroCookie` / `ackZeroSeq`：具体拒绝原因（Effect/Result 数据超限、
  Ack 零值、flags 非法）。

**成功分支**

- `append_ok_spec`：给定三项前检通过且 `nextSeq < u64Max`，结果精确为
  `.ok nextSeq {bytes := writeRecord ..., used := used + 40 + payloadLen,
  nextSeq := nextSeq + 1}`。
- `append_ok_fields`、`append_ok_bytes`、`append_ok_used`、`append_ok_nextSeq`、
  `append_ok_seq`：成功结果的状态投影。
- `append_ok_prefix`：追加不改变已用前缀。
- `append_tail_record` / `append_ok_tail`：新增尾部等于
  `encodeRecord ... ++ 旧后缀(used + total)`。
- `append_ok_nextSeq_gt`：`nextSeq` 严格增大。

**序号耗尽（部分写）**

- `append_seqExhausted`：`nextSeq = u64Max` 时返回 `.err .badHeader`，但状态为
  `bytes = writeRecord ...`、`used = used + 40 + payloadLen`、`nextSeq = u64Max`。
  这与 host 的“先写后错”一致，后续扫描会看到一条已写入但未推进序号的记录。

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
- 公理审计共 539 条，与 539 条定理声明一一对应：34 条无公理、276 条仅
  `propext`、217 条 `propext` + `Quot.sound`；无 `Classical.choice`、
  `sorryAx` 或 native 求值。本波 23 条中 15 条仅 `propext`、8 条为
  `propext` + `Quot.sound`。
- `#eval` 锚（波次12，`st0` 为 100 B 零缓冲、`used=40`、`nextSeq=1`）：
  - Instance 追加 → `some (1, 92, 2)`（seq/used/next）。
  - `used=90` → 容量不足 → 2（`full`）。
  - 5000 B 缓冲 + 4097 B Effect 数据 → 1（`tooLarge`）。
  - Ack cookie 0 → 3（`badHeader`）；flags=2 → 3。
  - `nextSeq = u64Max` → `used=92`（记录已写）且错误码 3（`badHeader`）。

## 边界

仍是**模型证据**，不是精化证明：

1. 追加尾部的扫描集成（带旧后缀的 `parseRecord`/`scanAux`）未建模；本波只证明
   `append_ok_tail` 的字节形状，证明“记录已在尾部”留待后继波次。
2. `appendModel` 假定 `bytes.length` 就是 host 的 `capacity`；不建模真实存储、
   `fsync` 顺序或扇区原子性。
3. 负载字段用 `Nat`，偏移/长度不建模机器字回绕；`payloadError` 是 host
   `encode_record` 校验的纯函数抽象。
4. 序号耗尽的“先写后错”已按 host 建模，但应用/服务层如何处理该 Err 后的段状态
   （重开、截断或丢弃）未建模。
5. 服务身份匹配、`instance_epoch` 重编码与跨进程重启仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。

## 后续更正（波次13）

本报告的审计计数（34/276/217=527，少于 539）沿用了波次11 的两处 `Bool` 化简
带来的 `Classical.choice` 依赖（12 条），当时“无 Classical.choice”的结论不成立。
波次13 重写了相关收尾证明并恢复 choice-free 审计；最终计数见
[波次13 报告](2026-12-10-lean-wal-wave13.md)。
