---
id: report-lean-wal-wave22
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次22：连续追加的拒绝路径

## 结论与范围

波次18 的 `appendAll` 在首个拒绝时返回 `none`、丢弃拒绝原因与拒绝时的状态。
本波新增 `appendAllTry`，返回 `(状态, Option AppendError)`，并证明它与
`appendAll` 的等价关系、成功前缀的组合律与首条拒绝的定位语义。

新增定理（+7）：

1. `appendAllTry_cons_ok`：首条 `appendModel` 成功时转交尾部。
2. `appendAllTry_cons_err`：首条 `appendModel` 拒绝时返回 `(st1, some e)`。
3. `appendAllTry_none_iff`：`appendAllTry ... = (st', none) ↔ appendAll ... = some st'`。
4. `appendAll_none_iff_try`：`appendAll ... = none ↔ ∃ st' e,
   appendAllTry ... = (st', some e)`。
5. `appendAll_append`：`appendAll` 对列表拼接的分解
   （先用 `xs` 的结果，再在 `stx` 上跑 `ys`；失败则 `none`）。
6. `appendAllTry_append_success`：若 `appendAll st xs = some stx`，则
   `appendAllTry st (xs ++ ys) = appendAllTry stx ys`。
7. `appendAllTry_reject_after_success`：成功前缀 `xs` 后首条 `p` 被
   `appendModel` 拒绝（错误 `e`、状态 `stp`）⇒
   `appendAllTry st (xs ++ [p]) = (stp, some e)` 且
   `appendAll st (xs ++ [p]) = none`。

定理数由 607 增至 **614**（+7）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `appendAllTry` | 逐条 `WalWriter::append`，首错即返回 `(state, error)` |
| `appendAllTry_none_iff` / `appendAll_none_iff_try` | 成功/失败与 `appendAll` 一致 |
| `appendAll_append` / `appendAllTry_append_success` | 成功前缀可分离 |
| `appendAllTry_reject_after_success` | 拒绝位置与拒绝时的状态 |

`stp` 即 host `appendModel` 拒绝分支返回的状态：`tooLarge`/`full`/
`payloadError` 分支保持 `stx` 不变，序号耗尽（`badHeader`）分支写入记录并
保留 `nextSeq`（由波次12 的 `append_*` 引理刻画）。

## 本波证明的性质

- `appendAllTry_cons_ok`/`_cons_err`：`change` 展开定义后用
  `appendModel` 等式重写。
- `appendAllTry_none_iff`/`appendAll_none_iff_try`：对 `ps` 归纳，两边同时
  `change` 为对 `appendModel st p` 的匹配，按构造子 `dsimp` 化简，成功分支调用
  归纳假设、拒绝分支 `simp`。
- `appendAll_append`：对 `xs` 归纳，`List.cons_append` 后用两步 `change`
  展开；成功分支直接由归纳假设得到，拒绝分支两边均为 `none`。
- `appendAllTry_append_success`：对 `xs` 归纳；nil 用 `injection` 替换状态，
  cons 用 `cases hmod : appendModel ...` 分派，成功分支调用归纳假设。
- `appendAllTry_reject_after_success`：组合 `appendAllTry_append_success`、
  `appendAllTry_cons_err` 与 `appendAll_append`。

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
- 公理审计共 614 条，与 614 条定理声明一一对应：36 条无公理、292 条仅
  `propext`、286 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 7 条中 6 条仅 `propext`、1 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次22，空日志 400 B、`nextSeq=10`；视图
  `(used, nextSeq, bytes.length, errTag)`，0 成功、1 tooLarge、2 full、
  3 badHeader）：
  - `psTwo` → `(100, 12, 400, 0)`；
  - `[.instance 3 4, 5000 B Effect]` → `(52, 11, 400, 1)`（前缀已写、首错状态）；
  - `[.instance 3 4, 340 B Effect]`（余量不足）→ `(52, 11, 400, 2)`；
  - `flags=2` 首条 → `(0, 10, 400, 3)`；空列表 → `(0, 10, 400, 0)`。

## 边界

仍是**模型证据**，不是精化证明：

1. `appendAllTry` 仍以模型 `WriterState` 为输入；未把拒绝约束到
   prefix-canonical 状态或 `reopen` 场景。
2. 拒绝时的状态语义依赖波次12 的 `appendModel` 模型（错误分支状态不变、
   序号耗尽部分写），未逐错误类型在本波重新分情况。
3. 规范状态零尾假定与任意尾部、损坏/截断尾部、`set_instance_epoch`/`format`
   仍未建模；真实扇区原子性、`fsync`、整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
