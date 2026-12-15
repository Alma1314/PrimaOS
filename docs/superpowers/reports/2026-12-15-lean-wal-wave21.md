---
id: report-lean-wal-wave21
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次21：重开段与前缀规范状态的桥接

## 结论与范围

波次20 引入了保留任意前缀 `pre` 的规范状态，但尚未与 `openSegmentModel`
（段头解析 + 记录区扫描）连接。本波证明：对
`bs = encodeSegmentHeader h ++ encodeMany epoch flags rs ++ 零尾(k)` 且
`bs.length = h.segmentBytes` 的规范段，`openSegmentModel` 在段头合法且记录
前缀递增/可解析时返回 `next = appendSeq (lastUniv none rs)`、
`used = 32 + totalOf rs` 且缓冲不变（无尾部截断）；随后可用
`appendAll_valid_scan_pre` 追加合法负载并扫描。

新增定理（+4）：

1. `parseHeader_encode_prefix`：在编码段头后追加任意 `rest`，真实
   `segmentHeaderCrcOk` 下 `parseHeader` 仍返回原 `h`（读字段只依赖前 32 B）。
2. `recordArea_append_canon`：`bs` 长度为 `h.segmentBytes` 时
   `recordArea h.segmentBytes bs = encodeMany rs ++ 零尾(k)`。
3. `openSegment_ok_canon`：上述段上 `openSegmentModel recordCrcOk
   segmentHeaderCrcOk bs = .ok next (32 + totalOf rs) bs`
   （`next = appendSeq (lastUniv none rs)`，`tail=false` 时缓冲不变）。
4. `reopen_append_scan`：重开结果上以
   `{ bytes := bs, used := 32 + totalOf rs, nextSeq := next }` 连续追加合法
   `ps`，最终记录区扫描返回 `rs ++ pairFrom next ps` 的记录数、`totalOf` 与
   `lastUniv`，`tail=false`。

定理数由 603 增至 **607**（+4）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `parseHeader_encode_prefix` | `parse_segment_header` 只看前 32 B |
| `recordArea_append_canon` | `scan_segment` 的记录区起点（段头后） |
| `openSegment_ok_canon` | `WalWriter::open` 的 `used`/`next_seq` 与不修改缓冲 |
| `reopen_append_scan` | 重开后继续 `append` 再扫描 |

`reopen_append_scan` 的前提：段头字段宽度内且 `segmentBytes` 有界
（`parseHeader_encode h` 同款）；容量等式保证 `bs` 恰为段长；
`appendSeq (lastUniv none rs) = some next`；`rs` 逐条 `payloadValid` 且
`seq < 2⁶⁴`、序号小于 `next`、严格递增；`ps` 逐条合法、`flags ≤ 1`、
`sumPayloads ps ≤ k`、`next + ps.length ≤ u64Max`。

## 本波证明的性质

- `parseHeader_encode_prefix`：用 `readU32/U16/U64_append_left` 把每次读取
  化到编码段头本身，CRC 用 `List.take_append_of_le_length` 截取前 32 B 后
  复用 `segmentHeaderCrcOk_encode`；其余字段复用波次10 的
  `read*_encode_*` 与 `Nat.mod_eq_of_lt`。
- `recordArea_append_canon`：`List.take_of_length_le` 取整段，再用
  `List.drop_left` 去掉 32 B 段头。
- `openSegment_ok_canon`：`parseHeader_encode_prefix` + `hfit`（由容量等式）
  调 `openSegment_ok_spec`；扫描由 `recordArea_append_canon` +
  `scanAux_encodeMany_zero` 得 `tail=false`，`simpa` 化简 `if tail`。
- `reopen_append_scan`：`rs` 的 `hparse` 由 `payloadValid` +
  `parseRecord_encode_valid_append` 推出，再把 `{bytes, used, nextSeq}` 作为
  前缀规范状态调用 `appendAll_valid_scan_pre`（`pre = encodeSegmentHeader h`）。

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
- 公理审计共 607 条，与 607 条定理声明一一对应：36 条无公理、286 条仅
  `propext`、285 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 4 条均依赖 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次21，`h21 = {0x1122, 4, 192}`，段 = 编码头 ++ `pairFrom 1
  psTwo`（100 B）++ 60 B 零尾）：
  - `openSegmentModel` → `some (3, 132, 192)`（next/used/length）；
  - 重开状态（`used=132, nextSeq=3`）追加 `(.ack 9 8)` →
    `some (180, 4, 192)`；记录区扫描 → `(3, 148, some 3, false)`。

## 边界

仍是**模型证据**，不是精化证明：

1. 段长假定 `bs.length = h.segmentBytes`；缓冲大于声明容量（`bs.drop capacity`
   尾巴）与 `tail_truncated` 清理路径未与 `openSegmentModel` 组合。
2. 重开前记录区假定为严格递增、合法负载且无损坏/截断尾部；尾部截断与中部
   损坏场景只有波次8/16 的扫描判决，未接入 `reopen_append_scan`。
3. `set_instance_epoch`/`format` 尚未建模；服务身份匹配与整机断电/跨进程
   重启、真实扇区原子性与 `fsync` 不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
