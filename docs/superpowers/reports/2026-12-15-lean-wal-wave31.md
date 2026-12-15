---
id: report-lean-wal-wave31
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次31：跨带后缀段与撕裂尾的实例代次更新

## 结论与范围

波次25 的 `setEpochModel_open_canon` 只覆盖无后缀、无尾部的规范段；波次30
引入容量内撕裂尾与后缀。本波把 `WalWriter::set_instance_epoch` 推广到带后缀
规范段与短撕裂尾段，证明原地改写 32 B 段头后后缀保留、重开 `next`/`used`
不变（撕裂尾仍被清零），并把 `format → appendAllCap → set_instance_epoch →
open` 串成生命周期。

新增定理（+6）：

1. `setEpochModel_open_canon_suffix`：带后缀规范段
   `((encodeSegmentHeader h ++ (encodeMany rs ++ 零尾 k)) ++ suf)` 上
   `setEpochModel ... newEpoch` 返回新段头 `h'`（仅 `instanceEpoch` 更新）与
   保后缀缓冲；新缓冲 `openSegmentModel` 返回 `.ok next (32 + totalOf rs)`
   且字节不变。
2. `setEpochModel_torn_short_tail_reopen`：短撕裂尾段
   `((encodeSegmentHeader h ++ (encodeMany rs ++ junk)) ++ suf)`
   （`classify junk = .short`）更新代次后重开返回记录前缀 + 零尾（新段头）+
   后缀，`next`/`used` 与旧段一致。
3. `format_appendCap_setEpoch_reopen`：format（容量 `h.segmentBytes`，缓冲可带
   后缀）→ `appendAllCap` 追加合法 `ps` → `setEpochModel` → 重开得
   `.ok next (32 + totalOf (pairFrom 1 ps))` 与更新后的缓冲。
4. `format_appendCap_setEpoch_reopen_cons_next`：非空追加列表时
   `next = 1 + (p :: qs).length`。
5. `format_appendCap_torn_short_tail_setEpoch_reopen`：format→追加后剩余零区
   被短撕裂尾替换、再更新代次并重开，记录前缀与后缀保留、撕裂尾清零。
6. `setEpochModel_canon_suffix_scan`：更新代次后的带后缀规范段，对容量内记录区
   扫描得到记录数、`used` 与末序号（`tail=false`），与段头代次无关。

定理数由 679 增至 **685**（+6）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `setEpochModel_open_canon_suffix` | `WalWriter::set_instance_epoch` 对带后缀段原地更新段头 |
| `setEpochModel_torn_short_tail_reopen` / `setEpochModel_canon_suffix_scan` | 更新代次后重开/扫描与代次无关、后缀保留 |
| `format_appendCap_setEpoch_reopen` / `_cons_next` | format→追加→更新代次→open 生命周期 |
| `format_appendCap_torn_short_tail_setEpoch_reopen` | 追加后撕裂尾 + 更新代次 + 重开 |

## 本波证明的性质

- `setEpochModel_open_canon_suffix` / `setEpochModel_torn_short_tail_reopen`：
  `parseHeader_encode_prefix` 给旧段头解析，`setEpochModel_ok` 得新缓冲
  `encodeSegmentHeader h' ++ bs.drop 32`；`bs.drop 32` 经 `List.append_assoc`
  与 `List.drop_left` 化简；后半由波次28 `openSegment_ok_canon_suffix` 或波次30
  `openSegment_ok_canon_short_tail` 直接给出（`encodeSegmentHeader_length` 对齐
  容量等式，`h'` 的 epoch 界限来自 `hnew`）。
- 生命周期定理由 `format_appendCap_state` 取 `st'` 的规范字节，再套
  `setEpochModel_open_canon_suffix`（或撕裂尾版本）；payload 有效性沿用波次28
  的 `payloadValid` 消解，`next` 由 `_cons_next` 用
  `appendSeq_lastUniv_pairFrom_cons` 化为 `1 + (p :: qs).length`。
- `setEpochModel_canon_suffix_scan`：`recordArea_setEpochModel` 给记录区不变，
  原记录区经容量前缀截取与 `List.drop_left` 化为 `encodeMany rs ++ 零尾 k`，
  再调 `scanAux_encodeMany_zero`。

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
- 公理审计共 685 条，与 685 条定理声明一一对应：36 条无公理、312 条仅
  `propext`、337 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 6 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次31，192 B 规范段 `h21` + 2 B 后缀 `[7,8]`）：
  - `setEpochModel ... 5` → `(5, 192, 194)`（epoch/segmentBytes/len）；
  - 更新后重开 → `(3, 132, 194)`；记录区扫描 → `(2, 100, some 2, false)`；
  - 64 B 段短尾+后缀更新后重开 → `(1, 32, 66)`；
  - format 200 B 缓冲（cap 192 + 8 后缀）→ `appendAllCap psTwo` →
    `setEpochModel 5` → `(5, 200)`，重开 `(3, 132, 200)`。

## 边界

仍是**模型证据**，不是精化证明：

1. 撕裂尾更新只覆盖 `.short`；`.incomplete`/`.checksum` 零尾更新与
   `appendAllCapTry` 拒绝后更新代次未组合。
2. `instance` 负载与服务身份联动、`instance_epoch` 校验（而非仅更新）、真实
   扇区原子性/`fsync`、整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
