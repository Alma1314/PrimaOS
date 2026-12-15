---
id: report-lean-wal-wave25
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次25：原地更新段头实例代次

## 结论与范围

本波建模 host `WalWriter::set_instance_epoch`：解析当前段头（真实 CRC），把
`instance_epoch` 改新值并重编码 32 B 段头写回，记录区不变；证明结果段头可被
`parseHeader` 读回、记录区视图不变，以及规范段上重开结果 `next`/`used` 不变。

新增定理（+6）：

1. `recordArea_drop_take`：`recordArea capacity bs =
   (bs.drop 32).take (capacity - 32)`（内联构造性归纳，无 `Classical.choice`）。
2. `recordArea_setEpochModel`：新段头前缀重写后 `recordArea` 不变。
3. `setEpochModel_err`：`parseHeader` 失败时 `setEpochModel = none`。
4. `setEpochModel_ok`：`parseHeader = .ok h` 时返回
   `(encodeSegmentHeader {h with instanceEpoch := newEpoch} ++ bs.drop 32,
   {h with instanceEpoch := newEpoch})`。
5. `parseHeader_setEpochModel`：新缓冲的 `parseHeader`（真实 CRC）返回新段头。
6. `setEpochModel_open_canon`：规范段上（`encodeSegmentHeader h ++
   encodeMany rs ++ 零尾`）`setEpochModel` 结果与旧缓冲的
   `openSegmentModel` 具有相同 `next`/`used`，仅段头 `instanceEpoch` 更新。

定理数由 629 增至 **635**（+6）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `setEpochModel` | `WalWriter::set_instance_epoch`（解析、改 epoch、重编码写回） |
| `setEpochModel_err` / `_ok` | 解析失败返回错误；成功重写前 32 B |
| `parseHeader_setEpochModel` | 写回后的段头仍通过 CRC 并可解析 |
| `recordArea_setEpochModel` / `setEpochModel_open_canon` | 记录区与重开扫描结果不变 |

## 本波证明的性质

- `recordArea_drop_take`：内联证明 `(l.take j).drop i =
  (l.drop i).take (j - i)`，对列表归纳、`i`/`j` 分情况，只用构造性 `simp`
  （初版直接引用 `List.drop_take` 引入 `Classical.choice`，已替换并重测审计）。
- `recordArea_setEpochModel`：两侧用 `recordArea_drop_take` 化为
  `(bs.drop 32).take ...`，前缀 `drop 32` 经 `List.drop_left` 得 `bs.drop 32`。
- `parseHeader_setEpochModel`：直接调用 `parseHeader_encode_prefix` 与新段头
  字段界限；`hmin` 来自 `parseHeader_ok_bounds`。
- `setEpochModel_open_canon`：从规范段用 `parseHeader_encode_prefix` 得旧
  `parseHeader`，应用 `setEpochModel_ok` 并用 `List.drop_left` 化简
  `bs.drop 32`，然后对新段头调用 `openSegment_ok_canon`；容量等式由
  `encodeSegmentHeader_length` 与 `omega` 对齐。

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
- 公理审计共 635 条，与 635 条定理声明一一对应：36 条无公理、297 条仅
  `propext`、302 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 6 条中 3 条仅 `propext`、3 条为
  `propext` + `Quot.sound`。
- 失败与修复：初版 `recordArea_drop_take` 使用 `List.drop_take` 产生
  `Classical.choice`（`recordArea_setEpochModel` 传递依赖），改为内联构造性
  归纳证明后两条恢复 choice-free。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次25，`h21 = {0x1122, 4, 192}` 的 192 B 规范段）：
  - `setEpochModel seg21 5` → `some (5, 192, 192)`（epoch/segmentBytes/len）；
  - 结果重开 → `some (3, 132, 192)`（与旧段相同 next/used/len）；
  - 结果 `recordArea 192` 长度 160；
  - 40 B 全零缓冲 → `none`（段头解析失败）。

## 边界

仍是**模型证据**，不是精化证明：

1. 写回后仅保证与新段头的解析/记录区一致；`instance_epoch` 与 append 记录中
   `instance` 负载的联动、服务身份匹配未建模。
2. `setEpochModel_open_canon` 只覆盖无尾部截断的规范段；损坏/截断尾部场景与
   `set_instance_epoch` 的组合未做。
3. 带后缀缓冲的追加容量语义（`appendModel` 仍以缓冲长度为容量）、
   `appendAllTry` 拒绝路径接入 format/reopen、真实扇区原子性与 `fsync`、整机
   断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
