---
id: report-lean-wal-wave9
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-09
lifecycle: current
---

# DG-5 WAL 波次9：32 B 段头解析、`open` 段头尺寸更正

## 结论与范围

波次8 的 `openModel` 直接扫描记录区，未建模 `parse_segment_header`，并把 `open` 的
段头偏移写成 40 B——host 的 `SEGMENT_HEADER_BYTES = 32`，40 B 是记录头
（`RECORD_HEADER_BYTES`）。本波做两件事：

1. **更正**：把记录头常量改名为 `recordHeaderBytes = 40`，新增
   `segmentHeaderBytes = 32`；`recordArea` 与 `openModel` 改为丢弃 32 B 段头、
   容量下限改为 32，并重跑全部波次8 审计与 `#eval` 锚（锚值相应变化，见下）。
2. **补段头模型**：新增 `parseHeader` 镜像 `parse_segment_header`（长度、`PWLG`
   magic、版本、段头长度字段、段头 CRC 判决、`segment_bytes ≥ 32`），以及
   `openSegmentModel`，把段头校验与 `openModel` 组合成完整的 `WalWriter::open`
   控制流。

定理数由 423 增至 **436**（+13）。波次8 的定理名、证明与公理类别不变；只有
`openModel` 相关常量与锚值改变。CRC 仍由 oracle 提供：记录校验 `crcOk`、段头校验
`headerCrc`。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `recordHeaderBytes` / `segmentHeaderBytes` | `RECORD_HEADER_BYTES = 40` / `SEGMENT_HEADER_BYTES = 32` |
| `parseHeader` | `parse_segment_header`：长度、magic `PWLG`、版本、`header_len == 32`、CRC、`segment_bytes ≥ 32` |
| `SegmentHeader` | `service_name`（offset 8）、`instance_epoch`（16）、`segment_bytes`（24） |
| `openSegmentModel` | `WalWriter::open`：先解析段头，再检查 `bytes.len ≥ segment_bytes`，最后扫描 `bytes[32..segment_bytes]` |
| `openModel` | 波次8 的扫描/尾部清零/`next_seq` 部分（现在接收 32 B 段头） |

`parseHeader` 的检查顺序与 host 一致；所有失败都映射到既有 `Fault`，新增
`badVersion`（host `WalError::BadVersion`）。`segment_bytes` 小于 32 时返回
`BadHeader`，与 `encode_segment_header`/`parse_segment_header` 的地板一致。

## 本波证明的性质

**段头解析出口**

- `parseHeader_short`：缓冲不足 32 B → `BadHeader`。
- `parseHeader_badMagic` / `parseHeader_badVersion` /
  `parseHeader_badHeaderLen`：magic、版本、`header_len` 字段错误分别 fail-closed。
- `parseHeader_badCrc`：段头 CRC 判决失败 → `Checksum`。
- `parseHeader_badSegmentBytes`：`segment_bytes < 32` → `BadHeader`。
- `parseHeader_ok`：所有字段合法且 CRC 通过时，头部字段精确解码为
  `⟨readU64 8, readU32 16, readU32 24⟩`。
- `parseHeader_ok_bounds`：成功解析蕴含 `32 ≤ segment_bytes`。

**组合 open**

- `openSegment_headerError`：段头错误原样传播。
- `openSegment_badLength`：`bytes.len < segment_bytes` → `BadHeader`。
- `openSegment_spec`：段头合法且缓冲足够时，`openSegmentModel` 精确等于
  `openModel recordCrc segment_bytes bs`。
- `openSegment_ok_spec`：组合后的成功结果给出 `used = 32 + info.used`、`next`、
  以及尾部清零表达式；`hcap` 由 `parseHeader_ok_bounds` 与长度检查构造。
- `openSegment_used_bounds`：`32 ≤ used ≤ segment_bytes`。

## 更正与重测

波次8 把 `openModel` 的段头偏移写成 40 B，属于模型—host 映射错误；host
`WalWriter::open` 从 `SEGMENT_HEADER_BYTES = 32` 开始扫描。更正后：

- `recordArea capacity bs = (bs.take capacity).drop 32`；
- `openModel` 的容量下限为 32；
- 波次8 `open` 锚由 `(next=2, used=96)` / `(next=1, used=40)` 变为
  `(next=2, used=88)` / `(next=1, used=32)`（100 B 缓冲、32 B 段头前缀）；
- 波次8 报告已加更正说明；全部 436 条审计与 135 条 `#eval` 锚重跑通过。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/RecoveryWAL.lean
```

- 两个单文件检查 exit 0、零错误零警告；`sorry` 0。
- 公理审计（436 条，与 436 条定理声明一一对应）：34 条无公理、253 条仅
  `propext`、149 条 `propext` + `Quot.sound`；无 `Classical.choice`、`sorryAx`
  或 native 求值。
- `#eval` 锚（段头部分）：
  - 合法头 → `some (17, 4, 100)`（service/epoch/segment_bytes）。
  - 31 B 缓冲 → fault 5（BadHeader）；坏 magic → 1；坏版本 → 7；`header_len=31`
    → 5；坏段头 CRC → 3；`segment_bytes=31` → 5。
  - `openSegmentModel`：合法段头 + 有效记录（100 B）→
    `(next=2, used=88, len=100, allZero=false)`；坏段头 CRC → 3；声明 200 B 而
    缓冲 100 B → 5。
  - 波次8 记录扫描/清零锚不变（除 `open` 的 32 B 前缀与 used 值）。

## 边界

仍是**模型证据**，不是精化证明：

1. 段头 CRC 用 `headerCrc` oracle；不建模 CRC32C 计算或字节级写入。
2. `service_name` 与 `instance_epoch` 只解码，不建模服务身份匹配、epoch 单调或
   `set_instance_epoch` 的重编码。
3. `openSegmentModel` 把段头解析结果交给 `openModel`，但 `openModel` 不重新解析
   段头；host `scan_segment` 会再次解析同一缓冲，此处假定两次解析一致（同一缓冲、
   无并发写）。
4. 偏移/长度/序号用 `Nat`，不建模机器字回绕；真实扇区原子性、`fsync` 顺序、整机
   断电、跨进程重启与 `TableFull` 服务层传播仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
