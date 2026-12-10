---
id: report-lean-wal-wave14
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-10
lifecycle: current
---

# DG-5 WAL 波次14：多记录扫描与损坏/截断尾部

## 结论与范围

波次13 证明了“一条记录 + 全零未写区”的扫描结果，以及记录后任意后缀不影响
`parseRecord`。本波把扫描组合到两条记录，并给出记录后损坏/截断尾部的行为：

1. `allZero_encode_append`：记录后接任意后缀都不是全零区（首字节 `0x50`）。
2. `classify_encode_append`：已解析记录 + 任意后缀的 `classify` 为 `.parsed`。
3. `scanAux_encode_two_zero`：两条记录 + 零尾，`records=2`、
   `used=total1+total2`、`lastSeq=seq2`、`tail=false`（要求 `seq1 < seq2`）。
4. `scanAux_encode_badTail`：记录后接非零、非 magic 的尾部时第二段扫描
   返回 `.err .badMagic`。
5. `scanAux_encode_shortTail`：记录后接短（< 40 B）非零尾部时返回
   `records=1`、`tail=true`（尾部截断）。

定理数由 555 增至 **560**（+5）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `allZero_encode_append` | `scan` 的 `allZero` 全零区判定 |
| `classify_encode_append` | `classify` 的 `.parsed` 分支 |
| `scanAux_encode_two_zero` | `scan` 连续两条记录后停止于零尾 |
| `scanAux_encode_badTail` | 记录后 `badMagic` 的 fail-closed |
| `scanAux_encode_shortTail` | 记录后短尾部的 `tail_truncated` |

`scanAux_encode_two_zero` 的两个 `parseRecord` 前提由调用方给出（通常用波次13
的 `parseRecord_encode_append`）；本波只证明扫描组合本身，不重复解析条件。

## 本波证明的性质

- `allZero_encode_append`：`encodeRecord ... ++ rest` 的 `allZero` 为 `false`
  （用首字节 `0x50` 与 `cons_head_tail`，不使用依赖
  `Classical.choice` 的 `List.all_eq_*`）。
- `classify_encode_append`：`bs ≠ []`、非全零、长度 ≥ 40、magic 正确且
  `parseRecord = .ok (40+payloadLen) seq` 时 `classify = .parsed ...`。
- `scanAux_encode_two_zero`：第一步 `scanAux_parsed` 读第一条记录，`drop` 到
  第二条；`last = some seq1` 且 `seq1 < seq2` 通过递增检查；第二步同样解析；
  余区 `[]` 走 `.empty`、非空全零走 `.zeroTail`，最终
  `{records=2, used=total1+total2, lastSeq=some seq2, tail=false}`。
- `scanAux_encode_badTail`：第一条记录解析后，尾部分类为 `.badMagic`，
  `scanAux` 返回 `.err .badMagic`（fail-closed，不截断）。
- `scanAux_encode_shortTail`：尾部分类为 `.short`，返回
  `{records=1, used=total, lastSeq=some seq, tail=true}`。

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
- 公理审计共 560 条：36 条无公理、277 条仅 `propext`、247 条
  `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、native 求值均为 0。
- `#eval` 锚（波次14）：
  - 两条记录（Instance + Admit）无零尾 → `some (2, 108, some 2, false)`。
  - 两条记录 + 8 B 零尾 → `some (2, 108, some 2, false)`。
  - 记录后 `1 :: 39*0`（非零、非 magic、长度 40）→ fault 1（`badMagic`）。
  - 记录后 `[1]`（短非零尾部）→ `some (1, 52, some 1, true)`。
  - 第二条记录 seq 未递增（2,2）→ fault 2（`badSequence`）。

## 边界

仍是**模型证据**，不是精化证明：

1. 仅显式组合两条记录；任意 N 条由重复该步骤归纳，未在 Lean 中做通用 N。
2. `badTail`/`shortTail` 以调用方提供的 `classify` 前提陈述，未内联具体的
   `readU32`/长度证明（锚与波次8 分类引理覆盖具体字节）。
3. 不建模真实扇区原子性、`fsync`、整机断电或跨进程重启。
4. 服务身份匹配、`instance_epoch` 重编码仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
