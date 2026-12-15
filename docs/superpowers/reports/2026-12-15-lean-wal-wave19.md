---
id: report-lean-wal-wave19
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次19：payload 级有效性消解追加与扫描前提

## 结论与范围

波次17/18 的 `append_scan_step`/`appendAll_scan`/`appendAll_fresh_scan` 把
`hparse`（逐记录 `parseRecord` 结果）与 `payloadError = none`、
`¬ maxPayloadBytes < payloadLen p` 留给调用方。本波引入 payload 级谓词
`payloadValid`，由它统一推出这三类前提：`shapeValid`、
`payloadError_none_of_valid`、`parseRecord_encode_valid_append`，并把恒
（canonical）状态与空日志两条扫描路径都改为只用 payload 有效性与 `flags ≤ 1`。

新增定理（+6）：

1. `shapeValid_encode_append`：`payloadValid p` ⇒ 对任意 `rest`，
   `shapeValid (encodeRecord seq epoch flags p ++ rest) = true`（按五种
   `RecPayload` 构造子分派到既有的 `shapeValid_*_append`）。
2. `payloadError_none_of_valid`：`flags ≤ 1` 且 `payloadValid p` ⇒
   `payloadError flags p = none`（effect/result 数据长度上界、ack 非零
   cookie/nextSeq）。
3. `pairFrom_mem_snd`：`(seq, p) ∈ pairFrom n ps ⇒ p ∈ ps`。
4. `parseRecord_encode_valid_append`：`flags ≤ 1`、`payloadValid p`、
   `seq < 2⁶⁴` ⇒ `parseRecord recordCrcOk (encodeRecord ... ++ rest)
   = .ok (40 + payloadLen p) seq`（由 `parseRecord_encode_append` 与
   `kindByte_lt` 推出）。
5. `appendAll_valid_scan`：空日志（全零缓冲、`used=0`、起始序号 `n0`）连续追加
   合法 payload 列表 `ps`，只需 `flags ≤ 1`、`sumPayloads ps ≤ k`、
   逐条 `payloadValid`、`n0 + ps.length ≤ u64Max`；最终扫描记录数
   `ps.length`、used `sumPayloads ps`、末序号 `lastUniv none (pairFrom n0 ps)`、
   `tail=false`。
6. `appendAll_valid_state_scan`：任意规范状态（`encodeMany rs ++ 零尾`、
   `used = totalOf rs`），当 `rs` 自身递增、序号小于 `st.nextSeq` 且合法、`ps`
   逐条合法时，追加后扫描 `rs ++ pairFrom st.nextSeq ps`（`hpw` 由
   `List.pairwise_append` 组合 `hrsPw`、`pairwise_pairFrom` 与跨段序号界得到）。

定理数由 591 增至 **597**（+6）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `payloadValid` | writer 写入的 payload 在字节/字段层面可编码（长度、数据字节、ack 非零） |
| `shapeValid_encode_append` / `payloadError_none_of_valid` | `parseRecord`/`appendModel` 的头部形状与负载检查恒过 |
| `parseRecord_encode_valid_append` | 编码后的记录可被解析器读回（长度 + 序号） |
| `appendAll_valid_scan` / `appendAll_valid_state_scan` | 合法负载连续追加后重开的扫描计数与末序号 |

`payloadValid p` 展开为 `payloadLen p ≤ maxPayloadBytes ∧ (∀ b ∈ dataOf p,
b < 256) ∧` 按构造子的字段约束：`effect`/`result` 的 `data.length ≤
maxDataBytes`，`ack` 的 `cookie/nextSeq < 2⁶⁴` 且均非零，其余为 `True`。

## 本波证明的性质

- `shapeValid_encode_append` 只按 `p` 的构造子匹配既有五条
  `shapeValid_*_append`；尾部 `rest` 对头部形状无关。
- `payloadError_none_of_valid` 展开 `payloadError` 后以 `¬ 1 < flags` 去掉
  badHeader 分支，再对 effect/result 用数据上界去 tooLarge、对 ack 用非零消去
  badHeader。
- `parseRecord_encode_valid_append` 先取 `shapeValid_encode_append`，再由
  `payloadLen ≤ maxPayloadBytes = 4116 < 2³²` 得 32 位界限；其余条件由
  `payloadValid` 与 `kindByte_lt` 直接给出。
- `appendAll_valid_scan` 实例化 `appendAll_fresh_scan`：
  `hparse` 由 `pairFrom_mem_snd` 取父列表成员、`pairFrom_fst_lt` 与
  `u64Max < 2⁶⁴` 得序号界后调用 `parseRecord_encode_valid_append`。
- `appendAll_valid_state_scan` 实例化 `appendAll_scan`：`rs` 与附加段分别由
  `hrsValid`/`payloadValid` 与 `pairFrom_*` 消解 `hparse`；`hpw` 用
  `List.pairwise_append.mpr` 合并 `hrsPw`、`pairwise_pairFrom` 与
  `hrsSeq`/`pairFrom_fst_ge` 给出的跨段严格递增。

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
- 公理审计共 597 条，与 597 条定理声明一一对应：36 条无公理、286 条仅
  `propext`、275 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 6 条中 1 条仅 `propext`、5 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次19，空日志 400 B、`nextSeq=10`）：
  - `flags=1` 追加 `[.instance 3 4, .ack 9 7]` → `some (100, 12, 400)`；
  - `flags=2` 同列表 → `none`（badHeader 拒绝）；
  - `[.ack 0 5]` → `none`（零 cookie）；`[.ack 5 5]` → `some (48, 11, 400)`。

## 边界

仍是**模型证据**，不是精化证明：

1. `payloadValid` 是模型侧谓词，未与 host 的字节来源（`&[u8]`）做机器细化
   对拍；`∀ b ∈ dataOf p, b < 256` 在 host 由类型保证，此处显式作为前提。
2. `appendAll_valid_state_scan` 仍要求 `rs` 前缀本身合法、递增且序号小于
   `st.nextSeq`；不覆盖前缀包含损坏/截断尾部的情况。
3. 规范状态假定零尾；部分拒绝下的中间状态（`appendAll` 首个拒绝即 `none`）
   与拒绝原因分类不在本波范围。
4. 不建模真实扇区原子性、`fsync`、整机断电或跨进程重启；服务身份匹配、
   `instance_epoch` 重编码仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
