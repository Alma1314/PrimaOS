---
id: report-lean-wal-wave13
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-10
lifecycle: current
---

# DG-5 WAL 波次13：追加尾部解析与单记录扫描（choice-free 审计修复）

## 结论与范围

波次11 的 `parseRecord_encode` 只对恰好一条记录的缓冲成立，波次12 的
`append_ok_tail` 只给出“记录 + 旧后缀”的字节形状；host `scan` 实际把带后缀的
`&bytes[offset..]` 交给 `parse_record`。本波补上后缀无关性并接到扫描器：

1. `headerValid_encode_append` / 五种 `shapeValid_*_append`：记录后接任意 `rest`
   时判决仍为真。
2. `parseRecord_encode_append`：`parse_record` 只看记录本身，尾部后缀不影响
   结果。
3. `classify_parsed_of` / `allZero_encode_zeros` / `scanAux_encode_zero`：
   “一条追加记录 + 全零未写区”经 `scanAux` 精确计为一条记录。
4. `append_ok_parse`：`WalWriter::append` 成功后，新尾部第一条记录可解析。

同时修复了波次11/12 遗留的审计缺陷：部分 `simp` 收尾通过 `Bool`/`BEq`
化简引入了 `Classical.choice`（波次11 起 12 条，波次13 新增 10 条，共 22 条）。
本波用 `decide`/`rw` 与 `nat_eq_beq`/`nat_ne_beq` 重写这些收尾，审计恢复
choice-free。

定理数由 539 增至 **555**（+16：14 条本波性质 + 2 条 `==`/`!=` 桥接）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `readU32_body_effect` / `readU32_body_result` / `readU64_body_ack` | Effect/Result/Ack 负载字段读回 |
| `headerValid_encode_append` / `shapeValid_*_append` | `parse_record` 对 `&bytes[offset..]` 的 header/shape 判定 |
| `parseRecord_encode_append` | `parse_record` 忽略尾部后缀 |
| `classify_parsed_of` | `classify` 的 `.parsed` 分支 |
| `allZero_encode_zeros` | 记录首字节非零，记录 + 零尾不是全零区 |
| `scanAux_encode_zero` | `scan` 单条记录 + 零未写区：records=1、tail=false |
| `append_ok_parse` | `append` 成功后的 `parse_record(rest)` |
| `nat_eq_beq` / `nat_ne_beq` | `==`/`!=` 归约为 `decide`，避免 `ReflBEq` 实例 |

## 本波证明的性质

- `headerValid_encode_append`：`flags ≤ 1`、负载长界下，记录 + 任意 `rest`
  的 header 合法。
- `shapeValid_instance/admit/effect/result/ack_append`：五种负载的记录 + `rest`
  形状合法；Effect/Result 的数据长 ≤ `MAX_DATA_BYTES`，Ack 的 cookie/序号非零。
- `parseRecord_encode_append`：在波次11 的前提下，`parseRecord` 对
  `encodeRecord ... ++ rest` 返回 `.ok (40 + payloadLen p) seq`。
- `classify_parsed_of`：`bs ≠ []`、非全零、长度 ≥ 40、magic 正确且
  `parseRecord = .ok total seq` 时 `classify = .parsed total seq`。
- `scanAux_encode_zero`：对 `encodeRecord ... ++ List.replicate k 0` 从
  `(used=0, records=0, last=none)` 起扫，返回
  `{records=1, used=40+payloadLen p, lastSeq=some seq, tail=false}`（k=0 走
  `.empty`，k>0 走 `.zeroTail`）。
- `append_ok_parse`：`appendModel` 成功（含 `hlarge`/`hcap` 前检）后，
  `parseRecord recordCrcOk (st'.bytes.drop st.used)` 返回新记录。

## 审计缺陷与修复

`#print axioms` 显示波次11/12 的部分证明依赖
`[propext, Classical.choice, Quot.sound]`：`headerValid_encode`、五种
`shapeValid_*`、`parseRecord_encode` 等，原因是 `simp` 收尾用
`beq_self_eq_true` 一类 `BEq`/`LawfulBEq` 引理（其 `ReflBEq` 实例带入
`Classical.choice`）。当时的人工分类计数与总数不符（516 条中只计了 504；
539 条中只计了 527），报告中的“无 Classical.choice”因此不成立。

修复方式：

- `nat_eq_beq (a b : Nat) : (a == b) = decide (a = b)`（`rfl`）与
  `nat_ne_beq`：把 Bool 比较归约为 `decide`，绕开 `ReflBEq`。
- 把 `headerValid`/`shapeValid` 的收尾从 `simp [..]` 改为：先把每个
  `decide ... = true` / `(x == y) = true` 条件证明为独立事实，`rw` 成字面
  `true`，再 `decide`/`rfl` 收尾。
- `allZero_encode_zeros` 原用 `List.all_eq_false`（其本身依赖
  `Classical.choice`）；改为 `cons_head_tail` + 首字节 `0x50 == 0 = false` 的
  直接证明。
- 修复后 555 条审计全部为无公理 / 仅 `propext` / `propext`+`Quot.sound`，
  `Classical.choice` 0 条。波次11/12 报告已加更正说明。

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
- 公理审计共 555 条：36 条无公理、277 条仅 `propext`、242 条
  `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、native 求值均为 0。
- `#eval` 锚（波次13）：
  - `parseRecord recordCrcOk (encodeRecord 1 2 0 (.instance 3 4) ++ [9,9])` →
    `some (52, 1)`（非零尾部后缀不影响解析）。
  - `scanAux ... (encodeRecord 1 2 0 (.instance 3 4) ++ replicate 8 0)` →
    `some (1, 52, some 1, false)`。
  - 无零尾（k=0）同样得到 `some (1, 52, some 1, false)`。
  - Effect 记录（数据 3 B）+ 5 B 零尾 → `some (1, 59, some 7, false)`。

## 边界

仍是**模型证据**，不是精化证明：

1. `parseRecord_encode_append` 允许任意后缀被忽略；但 `scan` 对“非零、非 magic
   的尾随字节”仍按既有 `classify` 语义 fail-closed，本波未重新证明该负例。
2. `scanAux_encode_zero` 只覆盖“一条记录 + 全零未写区”，不覆盖多条记录连续
   追加的扫描累积（可由后续波次组合）。
3. `append_ok_parse` 依赖 `appendModel` 成功前检（`hlarge`/`hcap`）与调用方
   提供的 `shapeValid`（带旧后缀）；不建模真实扇区、`fsync` 或服务层错误处理。
4. 服务身份匹配、`instance_epoch` 重编码、跨进程重启仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
