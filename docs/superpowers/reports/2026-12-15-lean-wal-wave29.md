---
id: report-lean-wal-wave29
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次29：容量感知拒绝路径与 format 拒绝生命周期

## 结论与范围

波次27/28 的容量感知追加只证成功路径（`appendAllCap`），未记录第一次拒绝时的
状态与错误。本波补上容量感知拒绝模型 `appendAllCapTry`（镜像波次22
`appendAllTry`，容量判定改用独立 `capacity`），给出状态/错误保持、成功 iff、
追加拆分与四类具体拒绝分支；并把 format 生命周期与拒绝组合：成功路径与
`appendAllCap`/重开一致，`.full` 拒绝返回前缀状态且该前缀缓冲仍可重开。

新增定理（+12）：

1. `appendAllCapTry_cons_ok` / `appendAllCapTry_cons_err`：单步成功进入剩余
   列表、单步失败返回错误状态与错误。
2. `appendAllCapTry_none_iff`：`appendAllCapTry ... = (st', none) ↔
   appendAllCap ... = some st'`。
3. `appendAllCap_none_iff_try`：`appendAllCap ... = none ↔ ∃ st' e,
   appendAllCapTry ... = (st', some e)`。
4. `appendAllCapTry_append_success`：成功前缀后，`appendAllCapTry (xs ++ ys)`
   等于从前缀状态继续。
5. `appendAllCapTry_reject_after_success`：成功前缀后单条 `p` 以 `e` 拒绝 ⇒
   `appendAllCapTry` 返回 `(stp, some e)` 且 `appendAllCap = none`。
6. `appendAllCapTry_reject_tooLarge` / `_full` / `_payloadError` /
   `_seqExhausted`：四类具体拒绝分支（容量判定用 `capacity`；序号耗尽保留
   部分写状态）。
7. `format_appendCapTry_success`：format 后以合法 `ps` 走 `appendAllCapTry`
   返回 `(st', none)`，与 `appendAllCap = some st'` 及
   `openSegmentModel` 的 next/used 一致（后缀保留）。
8. `format_appendCapTry_reject_full`：format 后成功追加 `xs`，再追加 `p` 因
   容量不足拒绝 ⇒ `appendAllCapTry ... (xs ++ [p]) = (stx, some .full)`、
   `appendAllCap = none`，且 `stx.bytes` 经 `openSegmentModel` 重开得到前缀的
   `next` 与 `used`（缓冲后缀保留）。

定理数由 658 增至 **670**（+12）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `appendAllCapTry` | `WalWriter::append` 序列遇到 `Full`/`TooLarge` 等错误时返回当前状态与错误 |
| `appendAllCapTry_*` 通用引理 | 拒绝点状态与错误保持、成功序列等价于 `appendAllCap` |
| `appendAllCapTry_reject_full` | 容量不足 `WalError::Full` 不写部分记录，前缀可重开 |
| `format_appendCapTry_success` / `_reject_full` | `format` 后追加成功/拒绝的 `open` 结果 |

## 本波证明的性质

- 通用引理与波次22 同构，Induction 中把 `appendModel` 换为 `appendModelCap
  capacity`；`appendAllCapTry_reject_after_success` 的 `appendAllCap = none`
  侧改由 `appendAllCap_none_iff_try` 的逆方向闭合（无需额外拆分引理）。
- 四类具体拒绝由 `appendCap_tooLarge`/`_full`/`_payloadError`/`_seqExhausted`
  得到 `appendModelCap = .err e stp`，再调用 `appendAllCapTry_reject_after_success`。
- `format_appendCapTry_success` 调波次28 `format_appendCap_reopen` 得
  `appendAllCap = some st'`，再用 `appendAllCapTry_none_iff` 闭合。
- `format_appendCapTry_reject_full`：`format_appendCap_state` 给出前缀状态
  `stx`（`used = segmentHeaderBytes + totalOf (pairFrom 1 xs)`），
  `appendCap_full` 在 `capacity < stx.used + (40 + payloadLen p)` 下列出
  `.full`；`appendAllCapTry_append_success` + `_cons_err` 得拒绝元组，
  `appendAllCap_none_iff_try` 得 `none`；`stx.bytes` 经
  `openSegment_ok_canon_suffix`（`suf = bs.drop h.segmentBytes`、payload
  有效性由 `parseRecord_encode_valid_append` 与 `pairwise_pairFrom` 消解）
  重开为前缀的 `next`/`used`。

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
- 公理审计共 670 条，与 670 条定理声明一一对应：36 条无公理、312 条仅
  `propext`、322 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 12 条中 3 条仅 `propext`、9 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次29，200 B 缓冲 = 192 容量 + 8 后缀，`h21 = {0x1122,4,192}`）：
  - format 后 `appendAllCapTry 192 psTwo` → `(132, 3, 200, 0)`（无错误）；
  - 追加 `[.instance 3 4, 120 B Effect]` → `(84, 2, 200, 2)`（`.full`，
    前缀 used=84、buffer 200 含后缀）；
  - 242 B 缓冲同列表 → `(84, 2, 242, 2)`（50 B 后缀保留）；
  - 上述拒绝后的 `stx.bytes` 重开 → `(2, 84, 200)`；
  - 追加 `[.instance 3 4, 5000 B Effect]` → `(84, 2, 200, 1)`（`.tooLarge`）。

## 边界

仍是**模型证据**，不是精化证明：

1. 仅 `.full` 拒绝配了前缀重开扫描；`.tooLarge`/`.payloadError`/`.seqExhausted`
   只证状态与错误保持（后者含部分写），未配重开扫描。
2. 损坏/截断尾部（`tail_truncated` 清零）未与带后缀重开或拒绝后前缀重开组合；
   `instance` 负载与服务身份联动、真实扇区原子性/`fsync`、整机断电/跨进程重启
   不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
