---
id: report-lean-wal-wave15
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-10
lifecycle: current
---

# DG-5 WAL 波次15：任意 N 条递增记录的扫描归纳

## 结论与范围

波次14 显式组合了两条记录，并把“任意 N 条”留作后续。本波用列表归纳给出通用
结论：对任意严格递增的 `(seq, payload)` 列表，`scanAux` 在零尾上精确累计记录数、
已用字节数，并返回最后一条的序号、`tail=false`。定理数由 560 增至 **564**（+4）。

新增内容：

1. `scanAux_encodeMany_some`：从累积状态 `(used, records, some b)` 起扫任意 N 条，
   要求 `b` 小于每条记录的序号。
2. `scanAux_encodeMany_none`：从 `(used, records, none)` 起扫任意 N 条。
3. `scanAux_encodeMany_zero`：从全新状态 `(0, 0, none)` 起扫（波次13/14 的推广）。
4. `scanAux_encodeMany_valid_zero`：把每条记录的 `parseRecord` 前提由记录编码器的
   payload 有效性条件（`flags ≤ 1`、负载长度界、kind/data 字节界、`seq < 2^64`、
   `shapeValid`）经 `parseRecord_encode_append` 自动消解。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `encodeMany epoch flags` | 连续记录的编码拼接（`encode_record` 的列表形式） |
| `totalOf` | 逐条 `40 + payload_len` 的累计 `used` |
| `lastUniv last` | 扫描结束的 `last_seq`（最后一条序号，空表保持初值） |
| `scanAux_encodeMany_some` | `scan` 循环的任意步累积不变式（已有 `last`） |
| `scanAux_encodeMany_none` | `WalWriter::open`/`scan` 的初始 `last = None` |
| `scanAux_encodeMany_zero` | 从 `used=0, records=0` 全量扫描 |
| `scanAux_encodeMany_valid_zero` | 每条 `parse_record(&bytes[offset..])` 成立 |

`hparse` 的前提形式是“该记录后接**任意**尾部都能解析”，与 `scan` 把
`&bytes[offset..]`（含后续记录）交给 `parse_record` 一致；波次13 的
`parseRecord_encode_append` 正好给出这种后缀无关性。

## 本波证明的性质

- `scanAux_encodeMany_some`：对 `rs` 归纳。头部 `(seq0, p0)` 经
  `classify_encode_append` 得到 `.parsed (40+payloadLen p0) seq0`；序号检查
  `decide (seq0 ≤ b)` 因 `b < seq0` 为假；`drop` 掉首条后对尾表用归纳假设，
  新下界取 `seq0`（`List.Pairwise` 头部关系）。结果
  `{records = records + rs.length, used = used + totalOf rs,
  lastSeq = lastUniv (some b) rs, tail = false}`。
- `scanAux_encodeMany_none`：头部检查为常量 `false`；随后调用
  `scanAux_encodeMany_some`（下界 `seq0`）完成。
- `scanAux_encodeMany_zero`：`(0,0,none)` 特化，`Nat.zero_add` 化简。
- `scanAux_encodeMany_valid_zero`：逐条用 `hval` 与 `hshape` 调用
  `parseRecord_encode_append` 得到 `hparse`，再交给 `scanAux_encodeMany_zero`。

零尾的处理沿用波次13：`[]` 走 `.empty`、非空全零走 `.zeroTail`，两者都返回
`tail=false`；因此 `k=0` 与 `k>0` 结果相同。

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
- 公理审计共 564 条，与 564 条定理声明一一对应：36 条无公理、277 条仅
  `propext`、251 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 4 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次15）：
  - 三条记录（Instance、Admit、Ack，序号 1/3/5）+ 8 B 零尾 →
    `some (3, 156, some 5, false)`；无零尾结果相同。
  - `totalOf` = 156；`lastUniv none` = `some 5`。
  - 累积状态 `(used=10, records=7, last=some 0)` + 三条记录 + 3 B 零尾 →
    `some (10, 166, some 5, false)`（10+156=166、7+3=10）。
  - 序号不递增（1,1）→ fault 2（`badSequence`）。

## 边界

仍是**模型证据**，不是精化证明：

1. 仅覆盖全零/空尾部；N 条记录后的非零损坏或短尾仍由波次14 的单记录情形
   代表，未在通用 N 上重证。
2. `hshape`（每条记录的 shape 判定）由调用方提供；本波用
   `parseRecord_encode_append` 消解解析，但没有把
   `shapeValid_*_append` 的负载分支选择内联进列表定理。
3. `visit` 固定为恒真；访问器拒绝（`.err .visit`）在通用列表上未重证。
4. 不建模真实扇区原子性、`fsync`、整机断电或跨进程重启；服务身份匹配、
   `instance_epoch` 重编码仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
