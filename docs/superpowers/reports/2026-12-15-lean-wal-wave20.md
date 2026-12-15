---
id: report-lean-wal-wave20
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次20：段头前缀下的规范状态与连续追加

## 结论与范围

波次17–19 把 writer 状态抽象为记录区本身（`bytes = encodeMany rs ++ 零尾`、
`used = totalOf rs`），但 host `WalWriter` 的缓冲以 32 B 段头开头、`used`
从 32 起算。本波把规范状态推广到保留任意前缀 `pre`（段头）：
`writeRecord` 写入、单步 `appendModel` 与任意 N 次 `appendAll` 都保持
`pre ++ 记录区` 结构，扫描按 `bytes.drop pre.length` 取记录区。

新增定理（+6）：

1. `writeRecord_prefix`：`writeRecord (pre ++ bs) rec (pre.length + start)
   = pre ++ writeRecord bs rec start`（无边界前提）。
2. `writeRecord_prefix_encodeMany`：前缀下在 `pre.length + totalOf rs` 处写入
   一条记录，得到 `pre ++ encodeMany (rs ++ [q]) ++ 缩短零尾`。
3. `append_many_state_pre`：前缀规范状态上 `appendModel` 成功，精确给出新
   bytes/used/nextSeq（used 为 `pre.length + totalOf`）。
4. `appendAll_state_pre`：前缀规范状态上连续追加 `ps` 全部成功，最终状态为
   `pre ++ encodeMany (rs ++ pairFrom st.nextSeq ps) ++ 零尾`、
   used 为 `pre.length + totalOf ...`、nextSeq 加 `ps.length`。
5. `appendAll_scan_pre`：对 `st'.bytes.drop pre.length` 全量扫描得到记录数、
   used 与末序号。
6. `appendAll_valid_scan_pre`：同上的 payload 有效版本，由波次19 的
   `payloadValid`/`parseRecord_encode_valid_append` 消解 `hparse`，`hpw` 由
   `List.pairwise_append` 合成。

定理数由 597 增至 **603**（+6）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `writeRecord_prefix` | 在 `used`（含段头偏移）处写入一条记录，前缀不变 |
| `append_many_state_pre` / `appendAll_state_pre` | 段缓冲上的 `append` 状态更新 |
| `appendAll_scan_pre` / `appendAll_valid_scan_pre` | 段记录区（`bytes[32..]`）的扫描 |

段缓冲约定：`st.bytes = pre ++ encodeMany rs ++ 零尾(k)`、
`st.used = pre.length + totalOf rs`；`pre` 可取 `encodeSegmentHeader h`
（长度 32），此时 `pre.length + totalOf` 即 host 的段内 `used`。

## 本波证明的性质

- `writeRecord_prefix`：`take (pre.length + start)` 经 `List.take_append` 化为
  `pre ++ bs.take start`；`drop (pre.length + start + rec.length)` 经
  `List.drop_length_add_append` 化为 `bs.drop (start + rec.length)`；两侧用
  `List.append_assoc` 对齐。
- `append_many_state_pre`：容量检查用 `length_append` 与 `length_encodeMany`
  展开 `pre ++ 记录区`；写入用 `writeRecord_prefix_encodeMany`；used 用
  `totalOf_append_single` 与 `Nat.add_assoc`。
- `appendAll_state_pre`：对 `ps` 归纳，cons 步复用 `append_many_state_pre`，
  bytes 用 `encodeMany_append`，zeros 用 `(k - L) - S = k - (L + S)`。
- `appendAll_scan_pre` / `appendAll_valid_scan_pre`：最终 bytes 经
  `List.drop_left` 去前缀后调用 `scanAux_encodeMany_zero`；`hparse`/`hpw`
  消解方式同波次19。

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
- 公理审计共 603 条，与 603 条定理声明一一对应：36 条无公理、286 条仅
  `propext`、281 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 6 条均依赖 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次20，32 B 前缀 + `rec3` + 100 B 零尾，`used=32+156=188`、
  `nextSeq=7`）：追加 `(.ack 9 7)` → `some (236, 8, 288)`；按前缀 32 取出
  记录区扫描 → `(4, 204, some 7, false)`；记录区长度 256。

## 边界

仍是**模型证据**，不是精化证明：

1. 段头尚未与 `encodeSegmentHeader`/`parseHeader` 连接：本波把 `pre` 视为
   任意保留前缀，`openSegmentModel` 结果到前缀规范状态的桥接留给后续波次。
2. `appendAll_valid_scan_pre` 仍要求 `rs` 前缀合法、递增且序号小于
   `st.nextSeq`；损坏/截断前缀尾部不覆盖。
3. 规范状态假定零尾；部分拒绝中间态与拒绝原因分类不在本波范围。
4. 不建模真实扇区原子性、`fsync`、整机断电或跨进程重启；服务身份匹配、
   `instance_epoch` 重编码仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
