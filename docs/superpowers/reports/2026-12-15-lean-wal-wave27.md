---
id: report-lean-wal-wave27
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次27：容量参数化追加与缓冲后缀保留

## 结论与范围

此前 `appendModel` 以 `st.bytes.length` 作为容量上界；host `WalWriter::append`
检查的是段头声明的 `capacity = header.segment_bytes`，缓冲可大于容量并带后缀。
本波引入显式容量参数模型 `appendModelCap`/`appendAllCap`：容量检查用独立
`capacity`，写入时保留容量外的后缀；`appendModelCap_eq` 证明当
`capacity = st.bytes.length` 时与旧模型一致。

新增定理（+11）：

1. `writeRecord_suffix`：写入落在 `before` 内时，`before ++ suf` 的后缀不变
   （结果 = `writeRecord before ... ++ suf`）。
2. `writeRecord_encodeMany_suffix`：在规范缓冲（记录 + 零尾）后带后缀时，
   写入一条记录得到新规范缓冲并保留后缀。
3. `appendModelCap_eq`：`appendModelCap st.bytes.length ... = appendModel ...`。
4. `appendCap_tooLarge` / `appendCap_full` / `appendCap_payloadError` /
   `appendCap_ok_spec` / `appendCap_seqExhausted`：四类分支与成功分支的规范性
   （容量判定用 `capacity`）。
5. `appendAllCap_state`：带后缀规范状态 `((pre ++ encodeMany rs) ++ 零尾(k)) ++
   suf`（`used = pre.length + totalOf rs`、`capacity = pre.length + totalOf rs +
   k`）上连续追加合法 `ps`，最终状态 bytes/used/nextSeq 保持后缀与规范前缀。
6. `appendAllCap_scan`：对 `(st'.bytes.take capacity).drop pre.length` 扫描得到
   记录数、used 与末序号（`tail=false`），即只扫描容量内记录区。
7. `appendAllCap_valid_scan`：同上的 payload 有效版本，`hparse`/`hpw` 由
   `payloadValid`/`parseRecord_encode_valid_append`/`List.pairwise_append` 消解。

定理数由 642 增至 **653**（+11）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `appendModelCap` / `appendAllCap` | `WalWriter::append` 的 `used + needed > capacity` 判定 |
| `writeRecord_suffix` / `writeRecord_encodeMany_suffix` | 只写容量内，容量外后缀不变 |
| `appendModelCap_eq` | 缓冲长度等于容量时的兼容性 |
| `appendAllCap_state` / `appendAllCap_scan` / `_valid_scan` | 带后缀段连续追加与容量内记录区扫描 |

## 本波证明的性质

- `writeRecord_suffix`：`take start (before ++ suf) = before.take start`（`start ≤
  before.length`）与 `drop (start + rec.length) (before ++ suf) = before.drop ... ++
  suf`（`List.drop_append_of_le_length`），随后由 `List.append_assoc` 对齐。
- `writeRecord_encodeMany_suffix`：套用 `writeRecord_suffix` 后复用波次17 的
  `writeRecord_encodeMany`。
- `appendAllCap_state`：对 `ps` 归纳；cons 步用 `appendCap_ok_spec` 与
  `writeRecord_prefix`（前缀）/`writeRecord_encodeMany_suffix`（后缀）得到新规范
  字节，`hcap` 保持 `capacity = pre.length + totalOf rs' + k'`（算术由
  `totalOf_append_single` 与 `omega`），再调归纳假设。
- `appendAllCap_scan`：最终 bytes 的前段（`pre ++ records ++ zeros`）长度恰为
  `capacity`，由 `List.take_append_of_le_length`/`take_of_length_le` 截取前段、
  `List.drop_left` 去 `pre`，最后用 `scanAux_encodeMany_zero`。
- `appendAllCap_valid_scan`：与波次19/20 相同的 payload 有效性消解。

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
- 公理审计共 653 条，与 653 条定理声明一一对应：36 条无公理、308 条仅
  `propext`、309 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 11 条中 6 条仅 `propext`、5 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次27）：
  - 200 B 缓冲（192 容量 + 8 后缀）format 后 `appendAllCap 192 psTwo` →
    `(132, 3, 200)`（后缀保留）；
  - 242 B 缓冲（192 容量 + 50 后缀）追加 `[.instance 3 4, 60 B Effect]`：
    `appendAllCap 192` → `none`（容量 192 不足），而旧 `appendAll`（按缓冲长度
    242）→ `(200, 3, 242)`，体现显式容量的差异。

## 边界

仍是**模型证据**，不是精化证明：

1. `appendAllCap` 未与 `formatModel`/`openSegmentModel` 组合为新的生命周期定理；
   容量参数显式传入，`format_append_state` 等既有定理仍用缓冲长度容量版本。
2. `appendAllCap` 只证成功路径，未配 `appendAllTry` 式拒绝状态记录。
3. 损坏/截断尾部、`instance` 负载与服务身份联动、真实扇区原子性与 `fsync`、
   整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
