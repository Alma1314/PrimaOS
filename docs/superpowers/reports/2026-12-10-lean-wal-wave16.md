---
id: report-lean-wal-wave16
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-10
lifecycle: current
---

# DG-5 WAL 波次16：N 条记录后的任意尾部与逐记录拒绝

## 结论与范围

波次15 覆盖任意 N 条递增记录 + 全零尾，但要求所有记录被访问。本波把扫描的
“记录前缀 + 任意尾部”解耦，并给出 N 条记录后的尾部判决与逐记录拒绝：

1. `scanAux_encodeMany_gen`：从累积状态 `(used, records, some b)` 扫描任意 N 条
   记录 + **任意尾部**，等价于在累计状态上直接扫描该尾部（访问器任意，
   要求每条记录被访问器接受）。
2. `scanAux_encodeMany_none_gen`：同上，初始 `last = none`。
3. 尾部判决：`scanAux_encodeMany_badTail`（`.badMagic` → `.err .badMagic`）、
   `scanAux_encodeMany_shortTail`（`.short` → `tail=true`）、
   `scanAux_encodeMany_incompleteTail`（`.incomplete` → `tail=true`）、
   `scanAux_encodeMany_checksumZeroTail`（`.checksum` + 其后全零 → `tail=true`）、
   `scanAux_encodeMany_checksumBadTail`（`.checksum` + 非零后缀 → `.err .checksum`）。
4. 逐记录拒绝：`scanAux_encodeMany_visit`（首条记录序号被访问器拒绝 →
   `.err .visit`）与 `scanAux_encodeMany_badSequence`（首条记录序号不递增 →
   `.err .badSequence`）。

定理数由 564 增至 **573**（+9）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `scanAux_encodeMany_gen` | `scan` 对“记录区 + 任意尾部”的归约（累积状态） |
| `scanAux_encodeMany_none_gen` | `WalWriter::open` 初始扫描的同一归约 |
| `scanAux_encodeMany_badTail` | 记录后 `badMagic` 的 fail-closed |
| `scanAux_encodeMany_shortTail` / `_incompleteTail` | 记录后短尾/不完整尾 → `tail_truncated` |
| `scanAux_encodeMany_checksumZeroTail` / `_checksumBadTail` | 记录后校验失败：零后缀截断接受、非零后缀 fail-closed |
| `scanAux_encodeMany_visit` | `visit` 拒绝某记录 → `.err .visit` |
| `scanAux_encodeMany_badSequence` | 记录序号不递增 → `.err .badSequence` |

`scanAux_encodeMany_gen` 的结果状态为
`{used + totalOf rs, records + rs.length, lastUniv (some b) rs}` 上的
`scanAux ... tail`；尾部判决随后由既有 `scanAux_badMagic`/`scanAux_short`/
`scanAux_incomplete`/`scanAux_checksum_zero`/`scanAux_checksum_nonzero` 给出。

## 本波证明的性质

- `scanAux_encodeMany_gen`：对 `rs` 归纳。头部经 `classify_encode_append` 得到
  `.parsed`，序号检查用 `b < seq0` 排除，访问器检查用 `hvisit seq0`；`scanAux_parsed`
  推进到累计状态后对尾表用归纳假设（下界推进为首条 `seq`）。`nil` 时两侧都是
  直接扫描 `tail`。
- `scanAux_encodeMany_none_gen`：头部序号检查为常量 `false`；之后调用
  `scanAux_encodeMany_gen`（下界 `seq0`）。
- 尾部判决：先用 `none_gen` 把整段归约为对尾部的扫描，再对累计状态应用对应的
  `scanAux_*` 引理；成功尾部保留累计的 `records`/`used`/`lastSeq` 并置
  `tail=true`。
- 逐记录拒绝：`scanAux_encodeMany_visit`/`_badSequence` 把首条记录外提后直接
  应用 `scanAux_visit_false`/`scanAux_badSequence`；序号检查以显式前提传入，
  避免对 `Option` 做依赖分支。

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
- 公理审计共 573 条，与 573 条定理声明一一对应：36 条无公理、277 条仅
  `propext`、260 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 9 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次16，三条记录 Instance/Admit/Ack，序号 1/3/5，共 156 B）：
  - 记录后 `1 :: 39*0`（非零、非 magic、长度 40）→ fault 1（`badMagic`）。
  - 记录后 `[1]`（短非零尾部）→ `some (3, 156, some 5, true)`。
  - 记录后 20 B 零尾 → `some (3, 156, some 5, false)`。
  - 访问器拒绝序号 3（`visit = seq ≠ 3`）→ fault 4（`visit`）。

## 边界

仍是**模型证据**，不是精化证明：

1. 尾部判决以 `classify` 前提陈述（`badMagic`/`short`/`incomplete`/`checksum`），
   未在通用 N 上内联具体的 `readU32`/长度证明；波次8 分类引理与锚覆盖具体字节。
2. `checksum` 尾部只建模“校验判决 + 其后是否全零”，不建模 CRC32C 计算本身
   （CRC 已在波次10 位级建模，但未接回通用列表）。
3. 成功路径仍要求尾部为空/全零；N 条记录后接更多**有效记录**的复用 `gen`
   归约，但本波未给出其综合结论。
4. 不建模真实扇区原子性、`fsync`、整机断电或跨进程重启；服务身份匹配、
   `instance_epoch` 重编码仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
