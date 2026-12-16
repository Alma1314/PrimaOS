---
id: report-lean-wal-wave32
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次32：容量感知拒绝后的重开与扫描

## 结论与范围

波次29 的 `appendAllCapTry` 只给出拒绝返回的状态与错误；本波补齐拒绝后状态的
可见性：拒绝前不改状态的分支（tooLarge/payloadError）保留成功前缀且可重开；
`.full` 拒绝后容量内记录区扫描与成功前缀一致；序号耗尽分支先写记录再报
`BadHeader`，其缓冲重开返回 `.err .badHeader`（末记录序号为 `u64Max`，无法
续发）。另补 `pairFrom_append_single` 连接 `pairFrom` 与列表追加。

新增定理（+5）：

1. `pairFrom_append_single`：`pairFrom n (xs ++ [p]) = pairFrom n xs ++
   [(n + xs.length, p)]`。
2. `format_appendCapTry_reject_tooLarge_reopen`：format 后追加 `xs ++ [p]` 且
   `maxPayloadBytes < payloadLen p` ⇒ `appendAllCapTry` 返回前缀状态 `stx` 与
   `.tooLarge`、`appendAllCap = none`，且 `stx.bytes` 重开为 `next` 与
   `32 + totalOf (pairFrom 1 xs)`。
3. `format_appendCapTry_reject_payloadError_reopen`：同上，`p` 未超限、容量足够
   且 `payloadError flags p = some e` ⇒ 返回 `stx` 与 `e`，前缀状态仍可重开。
4. `format_appendCapTry_reject_full_scan`：`p` 超出段容量 ⇒ `.full` 拒绝保留
   前缀 `stx`，且容量内记录区扫描为 `records = xs.length`、
   `used = sumPayloads xs`、`lastSeq = lastUniv none (pairFrom 1 xs)`、
   `tail = false`。
5. `format_appendCapTry_reject_seqExhausted_reopen`：格式后 `1 + xs.length =
   u64Max`、`p` 负载合法且容量足够 ⇒ 写入序号 `u64Max` 的记录后返回
   `(stx', .badHeader)`、`appendAllCap = none`，且 `stx'.bytes` 重开为
   `.err .badHeader`。

定理数由 685 增至 **690**（+5）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `format_appendCapTry_reject_tooLarge_reopen` / `_payloadError_reopen` | `TooLarge`/负载错误不写记录，重开看到成功前缀 |
| `format_appendCapTry_reject_full_scan` | `Full` 不写部分记录，扫描只覆盖成功前缀 |
| `format_appendCapTry_reject_seqExhausted_reopen` | `seq.checked_add(1)` 耗尽：先写后错，重开因 `next_seq` 无法前进 fail-closed |

## 本波证明的性质

- tooLarge 定理直接复用 `format_appendCap_reopen` 与
  `appendAllCapTry_reject_tooLarge`。
- payloadError 定理由 `format_appendCap_state` 的 `used` 式与 `payloadError`
  拒绝得到前缀状态，再用 `openSegment_ok_canon_suffix` 重开（`hparse` 由
  `payloadValid` 与 `pairFrom_fst_lt` 消解）。
- full 扫描用 `format_appendCap_state` 的规范字节、`appendCap_full` 与前缀截取，
  扫描结果由 `scanAux_encodeMany_zero` 给出。
- seqExhausted 定理用 `appendCap_seqExhausted` 与
  `appendAllCapTry_append_success` 得部分写状态；用
  `writeRecord_encodeMany_suffix`/`writeRecord_prefix` 写出新规范字节，
  `pairFrom_append_single` + `lastUniv_append_single` 得
  `lastUniv = some u64Max`，再 `appendSeq_none_at_max` 与
  `openModel_nextExhausted` 返回 `.err .badHeader`。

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
- 公理审计共 690 条，与 690 条定理声明一一对应：36 条无公理、312 条仅
  `propext`、342 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 5 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次32，200 B 缓冲 = 192 容量 + 8 后缀）：
  - format 后 `[instance, 5000 B Effect]` `.tooLarge` 拒绝 → 前缀重开
    `(2, 84, 200)`；
  - `[instance, .ack 0 5]` payloadError → `(84, 2, 200, 3)`，前缀重开
    `(2, 84, 200)`；
  - `psTwo ++ [120 B Effect]` `.full` 拒绝 → `(132, 3, 200, 2)`，容量内扫描
    `(2, 100, some 2, false)`。

## 边界

仍是**模型证据**，不是精化证明：

1. `.seqExhausted` 只证重开错误，不给出部分写后的扫描细节；且无短路径 `#eval`
   锚（需要 `xs.length = u64Max - 1`）。
2. 拒绝后的撕裂尾部/实例代次更新组合、`appendAllCap` 的非 format 通用拒绝扫描
   未做。
3. `instance` 负载/服务身份联动、`instance_epoch` 校验、真实扇区原子性/
   `fsync`、整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
