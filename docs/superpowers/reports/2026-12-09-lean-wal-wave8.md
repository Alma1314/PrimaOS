---
id: report-lean-wal-wave8
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-09
lifecycle: current
---

# DG-5 WAL 波次8：字节级尾部丢弃与中部 fail-closed；`open` 重开模型

> 更正（2026-12-09 波次9）：本报告最初把 `WalWriter::open` 的段头长度当作 40 B；
> host `SEGMENT_HEADER_BYTES = 32`（40 B 是记录头）。`recordArea` 与 `openModel`
> 已按 32 B 修正并重跑全部审计与锚，锚值相应由 `used=96/40` 变为 `88/32`。定理
> 编号与依赖类别不变；更正与段头解析模型见
> [波次9报告](2026-12-09-lean-wal-wave9.md)。

## 结论与范围

波次1–7 的 `Formal.RecoveryWAL` 把日志建模成记录列表，明确不绑定 `PWLR` 字节、
CRC 或“尾部不完整 vs 中部损坏”的区分。本波把 `prima-runtime/src/recovery.rs`
的字节级扫描与重开语义纳入模型：`classify` 按 host `parse_record` 的检查顺序分类
一个记录区起点，`scanAux` 复刻 `scan` 的循环（全零空闲区干净停止、尾部撕裂记录
整体丢弃、其它损坏 fail-closed），`openModel` 复刻 `WalWriter::open` 的容量检查、
尾部清零、`next_seq` 与缓冲保留。定理数由 380 增至 **423**（+43，其中 2 条为扫描
不变量辅助引理）。

CRC32C 数值本身不在模型内：`crcOk : List Nat → Bool` 是校验和判决的 oracle，本波
证明的是“判决之后”的字节级控制流，不证明 CRC 计算。段头字节也不在本波范围：
`openModel` 从记录区开始，段头解析由既有的 `parse_segment_header` host 测试覆盖。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `headerValid` / `shapeValid` / `parseRecord` | `parse_record` 的检查顺序：magic/版本/kind/flags/负载长度、长度不足、校验和、kind 专属负载形状 |
| `classify` | `scan` 的分支顺序：空区、全零、短头、bad magic、`parse_record` 结果 |
| `scanAux` | 扫描循环：尾部 `Incomplete`/尾部 `Checksum` 丢弃、中部错误 `Err`、序号严格递增、visitor 失败传播 |
| `ScanInfo` / `ScanRes` / `Fault` | `ScanInfo`（records/used/tail/last_seq）与 `WalError` 的失败类别 |
| `recordArea` / `zeroFrom` | `&bytes[32..capacity]` 与 `bytes[used..capacity].fill(0)` |
| `openModel` | `WalWriter::open`：容量/缓冲检查、扫描、tail 清零、`next_seq` 的 `checked_add` 与空日志取 1 |

`classify` 的顺序与 host 一致：先判 `[]`，再判全零空闲区，再判 `len < 40`，再判
magic；只有这些都不命中时才调用 `parseRecord`。因此一段非空的全零区（哪怕不足
40 B）是干净空闲区而不是截断尾部。

尾部 CRC 失败的处理也与 host 一致：`rest.drop total` 全零（空切片也算全零）时才
按尾部丢弃并置 `tail_truncated`；余区有任何非零字节即 `Err(Checksum)`。`openModel`
只在 `tail_truncated` 时清零 `[used, capacity)`，其余情况下缓冲逐字节不变。

## 本波证明的性质

**解析与分类**

- `parseRecord_ok_bounds` / `classify_parsed_bounds`：成功解析的记录总长满足
  `40 ≤ total ≤ 剩余字节数`，扫描主递归的递减度量由此闭合。
- `classify_nil` / `classify_zeroTail_of` / `classify_short_of` /
  `classify_badMagic_of`：空区、全零区、短头与坏 magic 的精确分类条件。
- `allZero_nil` / `allZero_cons` / `allZero_replicate` / `allZero_append`：全零判定
  的基本性质，供空闲区与清零区使用。

**单步扫描出口**

- `scanAux_empty` / `scanAux_zeroTail`：干净停止，records/used/last 不变，
  `tail=false`。
- `scanAux_short` / `scanAux_incomplete`：尾部截断，`tail=true`，不消费记录。
- `scanAux_badMagic` / `scanAux_other`：中部损坏 fail-closed，返回错误。
- `scanAux_checksum_zero`：完整长度但校验失败、其后全零 → 按尾部丢弃。
- `scanAux_checksum_nonzero`：其后存在非零字节 → `Err(Checksum)`，不截断。
- `scanAux_badSequence`：序号不严格递增 → `Err(BadSequence)`。
- `scanAux_visit_false`：visitor 拒绝 → `Err(Visit)`。
- `scanAux_parsed`：成功记录消耗 `total` 字节、records 加一、last 变为该序号，
  再扫描 `rest.drop total`。

**扫描不变量（任意记录区）**

- `scanAux_bounds`：`used` 与 `records` 单调不减、最终 `used` 不超过
  `起点 + 区长度`，且 `used` 不变 ⇔ `records` 不变（每条记录至少 40 B）。
- `scanAux_progress`：无消费时 `lastSeq` 保持不变；一旦消费，初始 `some l` 会变成
  更大的 `some l'`。辅助 `scanBounds_same` / `scanProgress_same` 固定出口状态。
- 推论：`scanAux_ok_used_mono`、`scanAux_ok_records_mono`、`scanAux_ok_used_bound`、
  `scanAux_used_eq_iff_records_eq`、`scanAux_last_of_no_progress`、
  `scanAux_last_strict`。

**`open` 重开**

- `openModel_badCapacity`：容量小于 40 B 或缓冲短于声明容量 → `BadHeader`。
- `openModel_scanError`：扫描错误原样传播，调用方 fail-closed。
- `openModel_nextExhausted`：末条序号为 `u64::MAX` 时 `checked_add` 耗尽 →
  `BadHeader`，不写回绕序号。
- `openModel_ok_spec` / `openModel_ok_noTail_bytes`：成功重开的 `used` 为
  `40 + info.used`，`next` 来自 `appendSeq`；无尾部截断时缓冲逐字节不变。
- `openModel_used_bounds`：`40 ≤ used ≤ capacity`。
- `openModel_prefix_unchanged`：`out.take used = (bs.take capacity).take used`，
  即重开只可能改写尾部，已扫描前缀不动。
- `openModel_tail_suffix_zero`：发生尾部清零且缓冲长度等于容量时，
  `out.drop used` 全零。
- `zeroFrom_length` / `zeroFrom_take` / `zeroFrom_drop_allZero`：清零区的长度、
  前缀保持与清零后缀。
- `appendSeq_some_positive`：重开得到的下一序号至少为 1。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/RecoveryWAL.lean
```

- 两个单文件检查均 exit 0、**零错误零警告**；`sorry` 0。
- 公理审计（423 条，与 423 条定理声明一一对应）：34 条无公理、245 条仅
  `propext`、144 条 `propext` + `Quot.sound`；**无 `Classical.choice`、`sorryAx`
  或 native 求值**。
- 消除 `Classical.choice` 的两个工具链坑：本版 Lean 中 `simp`（完整 simp）与
  `omega` 在**合取目标**上会对非算术量使用经典选择；`omega` 在上下文含 **iff
  假设**时也会引入选择。本波用显式 `constructor`/`cases`/`subst` 替代 `simp`，
  omega 只处理已拆分的单个算术目标，并在使用 IH 前 `clear` 掉不再需要的 iff
  分量，逐条重核全部依赖。
- `#eval` 锚：
  - `classify`：`[] → empty`、`[0,0,0] → zeroTail`、40 B 全零 → `zeroTail`、
    `[1,0,0] → short`、首字节 1 的 40 B → `badMagic`；有效记录头 →
    `parsed 56 1`；坏校验和 → `checksum 56`。
  - 扫描：全零区 → `(0,0,none,false)`；`[1,0,0]` → `(0,0,none,true)`；坏 magic →
    fault 1；有效记录 + 零尾 → `(1,56,some 1,false)`；截断到 50 B → `(0,0,none,true)`；
    校验失败且无尾随 → `(0,0,none,true)`；校验失败且尾随非零 → fault 3（Checksum）；
    序号 2 后接 1 → fault 2（BadSequence）。
  - `open`：容量 20 或空缓冲 → fault 5（BadHeader）；有效记录（32 B 段头前缀）
    → `(next=2, used=88, len=100, allZero=false)`；46 B 撕裂记录 + 零填充且坏校验
    → `(next=1, used=32, len=100, allZero=true)`；完整坏校验记录后有非零字节 →
    fault 3；记录区首字节坏 magic → fault 1。
  - `zeroFrom [1,2,3,4] 2 = [1,2,0,0]`；`allZero ((zeroFrom [1,2,3] 1).drop 1)` 为
    `true`。

## 边界

本波仍是**模型证据**，不是精化证明。新登记的限制：

1. `crcOk` 是校验和判决的 oracle，不建模 CRC32C 计算、字段置零方式或位级错误
   传播；`headerValid`/`shapeValid` 也不重算 CRC。
2. 段头（`PWLG`）与 `encode_segment_header`/`parse_segment_header` 不在 `openModel`
   内；模型从记录区开始，并假定调用方已按 host 顺序校验段头。容量检查（`≥ 32`、
   `缓冲 ≥ capacity`）已建模；段头解析由[波次9报告](2026-12-09-lean-wal-wave9.md)
   的 `parseHeader`/`openSegmentModel` 覆盖。
3. 偏移、长度、序号用 `Nat` 表达，`readU16/U32/U64` 是数学解码；不建模 usize/u64
   机器回绕。`next_seq` 耗尽由 `appendSeq` 的 `u64Max` 上界承担（与波次7 一致）。
4. `visit : Nat → Bool` 把 host 的 per-record 接受/拒绝抽象成按序号的布尔判决；
   visitor 的具体副作用、错误码映射与服务层重试未建模。
5. 尾部 CRC 失败且余区为空的最后一条完整记录会被判为尾部丢弃（host 的
   `bytes[end..].all(zero)` 对空切片为真）；真实扇区撕裂、写入原子性、`fsync`
   顺序与整机断电仍未建模。
6. `TableFull` 服务层传播、压实触发、跨进程重启、真实 Store/FileObject 与 Rust
   细化证明仍不在本波范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
