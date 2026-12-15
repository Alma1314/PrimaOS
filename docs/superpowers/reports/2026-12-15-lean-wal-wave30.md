---
id: report-lean-wal-wave30
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次30：容量内撕裂尾部与带后缀段重开

## 结论与范围

波次16 给出任意尾部扫描判决（`.short`/`.incomplete`/`.checksum` 全零尾
⇒ `tail=true`，`.badMagic` ⇒ fail-closed），波次28 只处理无尾部的规范段。
本波把撕裂尾部放进容量受限的段（尾区占满容量内剩余空间、容量外保留后缀），
证明 `openSegmentModel` 重开后擦除尾部、保留记录前缀与后缀、返回正确
`next`/`used`，并给出 `.badMagic` 撕裂尾的 fail-closed 结果与 format→容量感知
追加→尾部撕裂后的重开生命周期。

新增定理（+9）：

1. `zeroFrom_prefix_append`：`zeroFrom (pre ++ rest) pre.length =
   pre ++ 重复 rest.length 个 0`。
2. `scanAux_encodeMany_tail_of_scan`：尾部扫描结果 `tail=true` 从累计状态
   转移到 `junk` 本身（`used = totalOf rs`、`records = rs.length`、
   `lastSeq = lastUniv none rs`）。
3. `openSegment_ok_canon_tail`：一般撕裂尾核心——容量内为
   `encodeMany epoch flags rs ++ junk` 且其长度恰为 `segmentBytes`，后缀为
   `suf`；重开返回 `.ok next (32 + totalOf rs)`，字节为
   `((编码段头 ++ encodeMany rs ++ 重复 junk.length 个 0) ++ suf)`。
4. `openSegment_ok_canon_short_tail` / `_incomplete_tail` /
   `_checksum_zero_tail`：分别由 `classify recordCrcOk junk = .short` /
   `.incomplete` / `.checksum total` 且 `allZero (junk.drop total) = true`
   经波次16 扫描引理得到尾部 `tail=true`。
5. `openSegment_badTail_junk`：`classify recordCrcOk junk = .badMagic` 时
   `openSegmentModel` 返回 `.err .badMagic`（撕裂尾 fail-closed）。
6. `format_appendCap_torn_short_tail_reopen`：format（容量 `h.segmentBytes`，
   缓冲可带后缀）→ `appendAllCap` 追加合法 `ps` → 剩余零区被短撕裂尾
   `junk`（长度 = 剩余容量）替换 → 重开得 `.ok next (32 + totalOf (pairFrom
   1 ps))`，字节为记录前缀 + 零尾 + 保留后缀。
7. `format_appendCap_torn_short_tail_reopen_cons_next`：非空追加列表时
   `next = 1 + (p :: qs).length`。

定理数由 670 增至 **679**（+9）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `openSegment_ok_canon_tail` | `WalWriter::open` 对容量内撕裂尾清零并保留后缀 |
| `openSegment_ok_canon_short_tail` / `_incomplete_tail` / `_checksum_zero_tail` | 短尾/不完整记录/校验失败后零区的尾部判决 |
| `openSegment_badTail_junk` | 容量内非 magic 尾 fail-closed (`badMagic`) |
| `format_appendCap_torn_short_tail_reopen` / `_cons_next` | format→追加后崩溃留下的撕裂尾重开 |

## 本波证明的性质

- `openSegment_ok_canon_tail`：段头由 `parseHeader_encode_prefix` 解析；
  `bs.take segmentBytes` 截出容量内段并 `List.drop_left` 去 32 B 头；扫描用
  `scanAux_encodeMany_none_gen` 把尾部扫描转到 `totalOf rs`/`rs.length` 状态，
  再代入尾部前提 `htail`；由 `openSegment_ok_spec` 得 `zeroFrom` 清零结果，
  `zeroFrom_prefix_append` 与 `bs.drop segmentBytes = suf` 化为
  `pre ++ 重复 junk.length 个 0 ++ suf`。
- 三个尾部推论通过 `scanAux_encodeMany_shortTail` / `_incompleteTail` /
  `_checksumZeroTail` 与 `scanAux_encodeMany_tail_of_scan` 获得 `htail`。
- `openSegment_badTail_junk` 用 `scanAux_encodeMany_badTail` 得
  `ScanRes.err .badMagic`，再经 `openSegment_spec` 与 `openModel_scanError`。
- `format_appendCap_torn_short_tail_reopen`：`format_appendCap_state` 取追加
  状态，`hcap` 由 `junk.length` 等式与 `sumPayloads` 上界推出，其余同波次28
  的 payload 有效性消解，再套 `openSegment_ok_canon_short_tail`。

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
- 公理审计共 679 条，与 679 条定理声明一一对应：36 条无公理、312 条仅
  `propext`、331 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 9 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次30）：
  - 64 B 段（`h30 = {0x1122,4,64}`）：32 B 非零短尾 + 2 B 后缀
    `[7,8]` 重开 → `(1, 32, 66)`；重开后记录区扫描 → `(0,0,none,false)`；
  - 72 B 段 40 B 非零尾 → `.badMagic`（错误码 1）；
  - 164 B 段（`h164`）2 条记录 + 32 B 短尾 + 2 B 后缀重开 →
    `(3, 132, 166)`；format→`appendAllCap 164 psTwo` → `(132,3,166)`。

## 边界

仍是**模型证据**，不是精化证明：

1. 撕裂尾只覆盖 `.short`/`.incomplete`/`.checksum` 全零尾与 `.badMagic`；
   `tail=true` 后写回擦除范围止于声明容量，容量外后缀保持不变但未与后续
   `appendAllCapTry` 拒绝路径串联。
2. `set_instance_epoch` 未与带后缀/撕裂尾重开组合；`instance` 负载与服务身份
   联动、真实扇区原子性/`fsync`、整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
