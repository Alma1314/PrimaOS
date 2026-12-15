---
id: report-lean-wal-wave18
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次18：连续 N 次追加与最终扫描

## 结论与范围

波次17 只证了单次 `append` 后多计一条记录。本波把追加推广到任意 N 次：
`pairFrom` 将 payload 列表与从 `nextSeq` 起的连续序号配对，`appendAll` 递归执行
`appendModel`，归纳证明全部成功时状态保持规范形（`encodeMany` 前缀 + 缩短零尾、
`used` 为累计字节、`nextSeq` 递增 N），并把最终缓冲接到波次15 的扫描与序号引理。

新增定理（+11）：

1. `encodeMany_append`：`encodeMany (xs ++ ys) = encodeMany xs ++ encodeMany ys`。
2. `totalOf_append`：`totalOf (xs ++ ys) = totalOf xs + totalOf ys`。
3. `pairFrom_length`：`(pairFrom n ps).length = ps.length`。
4. `totalOf_pairFrom`：`totalOf (pairFrom n ps) = sumPayloads ps`（`sumPayloads`
   为 `40 + payloadLen` 之和，与起始序号无关）。
5. `pairFrom_fst_ge` / `pairFrom_fst_lt`：成员序号满足 `n ≤ seq < n + ps.length`。
6. `pairwise_pairFrom`：`pairFrom` 生成的序号列表严格递增。
7. `lastUniv_pairFrom`：非空时末序号为 `some (n + ps.length - 1)`，空时保留初值。
8. `appendAll_state`：规范状态上连续追加 `ps` 全部成功，输出最终 `st'` 的
   bytes/used/nextSeq（归纳于 `ps`，每步调用 `append_many_state`）。
9. `appendAll_scan`：追加后对新缓冲全量扫描 = 记录数 `rs.length + ps.length`、
   used 为新累计、`lastSeq` 为新列表末序号、`tail=false`。
10. `appendAll_fresh_scan`：空日志（全零缓冲、`used=0`、起始序号 `n0`）连续追加
    `ps` 后扫描得到 `ps.length` 条记录、`used = sumPayloads ps`、末序号
    `some (n0 + ps.length - 1)`（`hpw` 由 `pairwise_pairFrom` 自动消解）。

定理数由 580 增至 **591**（+11）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `pairFrom` / `sumPayloads` | 连续 `append` 的序号分配与累计字节 |
| `appendAll` | 多次 `WalWriter::append` 的连续状态迁移（首个拒绝即停止） |
| `appendAll_state` | 每个成功追加后的 bytes/used/next_seq 规范形 |
| `appendAll_scan` / `appendAll_fresh_scan` | 退出后 `WalWriter::open`/`scan` 的记录数与末序号 |

`appendAll_state` 的前提：`sumPayloads ps ≤ k`（容量足够，逐步推出每步
`40 + payloadLen p ≤ k` 与剩余容量）、`∀ p ∈ ps, payloadError flags p = none`、
`¬ maxPayloadBytes < payloadLen p`（逐条）、`st.nextSeq + ps.length ≤ u64Max`
（逐步推出每步 `nextSeq < u64Max`，无序号耗尽部分写）。

## 本波证明的性质

- `appendAll_state` 对 `ps` 归纳：cons 步由 `append_many_state` 得到一次 append
  的状态与规范形，把 `rs` 扩为 `rs ++ [(st.nextSeq, p)]`、容量减为
  `k - (40 + payloadLen p)` 后调用归纳假设；bytes 用 `encodeMany_append` 与
  `List.append_assoc` 对齐，zeros 用 `(k - L) - S = k - (L + S)`，used 由
  `totalOf` 的加法性与 `hn1` 对齐，nextSeq 由 `hn2`/`hn1` 与 `List.length_cons`
  算术闭合。
- `appendAll_scan` 取 `appendAll_state` 的最终 bytes 后调用波次15
  `scanAux_encodeMany_zero`（`hparse`/`hpw` 由调用方提供）。
- `appendAll_fresh_scan` 以空 `rs` 实例化 `appendAll_state`，再用
  `scanAux_encodeMany_zero` 与 `pairwise_pairFrom`，最后用 `pairFrom_length`/
  `totalOf_pairFrom` 化简记录数与 used。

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
- 公理审计共 591 条，与 591 条定理声明一一对应：36 条无公理、285 条仅
  `propext`、270 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 11 条中 5 条仅 `propext`、6 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次18，空日志 400 B、`nextSeq=10`，追加
  `[.instance 3 4, .ack 9 7]`）：
  - `appendAll` → `some (100, 12, 400)`（used/nextSeq/bytes.length）；扫描 →
    `(2, 100, some 11, false)`；`totalOf (pairFrom 10 psTwo)` = 100；
    `lastUniv none (pairFrom 10 psTwo)` = `some 11`。
  - `[.instance 3 4, 5000 B Effect]` 与余量不足的 `[.instance 3 4, 340 B Effect]`
    均返回 `none`（首个拒绝即停止）。

## 边界

仍是**模型证据**，不是精化证明：

1. `appendAll_scan`/`appendAll_fresh_scan` 的 `hparse` 由调用方提供；可按波次
   13/15 的方式由 payload 有效性 + `parseRecord_encode_append` 消解，本波未在
   定理内联（空日志版已自动消解 `hpw`）。
2. `payloadError flags p = none` 作为前提；具体拒绝原因由波次12 的
   `payloadError_*` 覆盖，未在本定理内分情况。
3. 规范状态假定零尾（全零空闲区）；任意尾部字节与部分拒绝下的中间状态不在
   本波范围；`appendAll` 只记录“首个拒绝即 none”。
4. 不建模真实扇区原子性、`fsync`、整机断电或跨进程重启；服务身份匹配、
   `instance_epoch` 重编码仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
