---
id: report-lean-wal-wave26
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次26：具体拒绝分支与重开序号计算

## 结论与范围

波次22 的 `appendAllTry_reject_after_success` 以任意 `appendModel = .err e stp`
为输入。本波给出四类具体拒绝分支的推论（状态保持或序号耗尽部分写）；并计算
`pairFrom 1 ps` 末序号经 `appendSeq` 的具体结果，从而把
`format_append_reopen` 的 `next` 前提在非空追加列表上消解为
`1 + (p :: qs).length`。

新增定理（+7）：

1. `appendAllTry_reject_tooLarge`：成功前缀后负载超过 `maxPayloadBytes` ⇒
   `appendAllTry` 返回原前缀状态与 `.tooLarge`，`appendAll = none`。
2. `appendAllTry_reject_full`：容量不足 ⇒ 原前缀状态与 `.full`。
3. `appendAllTry_reject_payloadError`：`payloadError flags p = some e` ⇒
   原前缀状态与 `e`。
4. `appendAllTry_reject_seqExhausted`：`nextSeq` 耗尽 ⇒ 返回写入记录后的状态
   （`bytes`/`used` 前进、`nextSeq` 不变）与 `.badHeader`，`appendAll = none`。
5. `appendSeq_lastUniv_pairFrom_nil`：空列表末序号为空 ⇒ `appendSeq ... = some 1`。
6. `appendSeq_lastUniv_pairFrom_cons`：`n + (p :: ps).length - 1 < u64Max` ⇒
   `appendSeq (lastUniv none (pairFrom n (p :: ps))) = some (n + (p :: ps).length)`。
7. `format_append_reopen_cons_next`：`format_append_reopen` 在非空追加列表上的
   版本，`next` 自动取 `1 + (p :: qs).length`。

定理数由 635 增至 **642**（+7）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `appendAllTry_reject_tooLarge` | `WalError::TooLarge`，状态不变 |
| `appendAllTry_reject_full` | `WalError::Full`，不写部分记录 |
| `appendAllTry_reject_payloadError` | 负载错误（如 `BadHeader`/`TooLarge`）状态不变 |
| `appendAllTry_reject_seqExhausted` | 序号耗尽：写记录后返回 `BadHeader`，`next_seq` 不前进 |
| `appendSeq_lastUniv_pairFrom_*` / `format_append_reopen_cons_next` | `open` 的 `next_seq`（空列表 1、非空 `1 + N`） |

## 本波证明的性质

- 四类拒绝推论均由波次12 的 `append_tooLarge`/`append_full`/`append_payloadError`/
  `append_seqExhausted` 得到 `appendModel stx ... = .err e stp`，再调用
  `appendAllTry_reject_after_success`。
- `appendSeq_lastUniv_pairFrom_nil` 由 `pairFrom`/`lastUniv`/`appendSeq` 定义化简。
- `appendSeq_lastUniv_pairFrom_cons`：用 `lastUniv_pairFrom` 化为
  `appendSeq (some (n + len - 1))`，由 `h` 走 `some (s + 1)` 分支；减法算术由
  `List.length_cons` + `omega` 得 `1 ≤ n + len` 后用 `Nat.sub_add_cancel` 闭合。
- `format_append_reopen_cons_next`：将 `appendSeq_lastUniv_pairFrom_cons 1` 的
  结果作为 `hnext` 传给波次24 的 `format_append_reopen`。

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
- 公理审计共 642 条，与 642 条定理声明一一对应：36 条无公理、302 条仅
  `propext`、304 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 7 条中 5 条仅 `propext`、2 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次26，192 B format 状态 `used=32,nextSeq=1`）：
  - 追加 `[.instance 3 4, 5000 B Effect]` 的 `appendAllTry` →
    `(84, 2, 192, 1)`（`instance` 后 used=84，`.tooLarge`）；
  - 追加 `[.instance 3 4, 120 B Effect]` → `(84, 2, 192, 2)`（`.full`）；
  - `appendSeq (lastUniv none (pairFrom 1 []))` → `some 1`；
  - `appendSeq (lastUniv none (pairFrom 1 psTwo))` → `some 3`。

## 边界

仍是**模型证据**，不是精化证明：

1. 拒绝分支的“状态保持”由模型 `appendModel` 语义决定；未与真实 `WalWriter`
   做机器细化，也未覆盖 `payloadError` 的所有 payload 类型（沿用波次12 引理）。
2. `format_append_reopen_cons_next` 只覆盖非空追加列表；空列表由
   `appendSeq_lastUniv_pairFrom_nil = some 1` 单独给出。
3. 带后缀缓冲的追加容量语义（`appendModel` 仍以缓冲长度为容量）、损坏/截断
   尾部、`instance` 负载与服务身份联动、真实扇区原子性/`fsync`、整机断电与
   跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
