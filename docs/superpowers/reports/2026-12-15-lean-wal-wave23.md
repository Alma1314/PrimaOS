---
id: report-lean-wal-wave23
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次23：format、连续追加与扫描生命周期

## 结论与范围

本波把 host `WalWriter::format` 纳入模型并串起 format → open → 连续追加 → 扫描：
`formattedBytes` 清零容量范围内字节并写入编码段头（保留超出容量后缀），
`formatModel` 校验容量并返回初始状态（`used=32`、`nextSeq=1`）；随后证明
`parseHeader`/`openSegmentModel` 对格式化缓冲给出 `(1, 32)`，以及从格式化状态
连续追加合法负载后记录区扫描的记录数/used/末序号。

新增定理（+7）：

1. `formattedBytes_eq`：`bs.length = h.segmentBytes` 时格式化结果即
   `encodeSegmentHeader h ++ 零尾(segmentBytes - 32)`。
2. `formattedBytes_length`：合法容量下格式化不改变缓冲长度。
3. `formatModel_badCapacity`：容量 < 32 或缓冲短于段长时 `formatModel = none`。
4. `formatModel_ok`：合法容量与长度时 `formatModel = some { bytes := 编码头 ++
   零尾, used := 32, nextSeq := 1 }`。
5. `parseHeader_formatted`：格式化缓冲的 `parseHeader`（真实 CRC）返回原 `h`。
6. `format_open_scan`：格式化缓冲经 `openSegmentModel` 返回
   `.ok 1 32 <同一缓冲>`（空段、无尾部截断）。
7. `format_append_scan`：format 返回状态上连续追加合法 `ps`（`flags ≤ 1`、
   `sumPayloads ps ≤ segmentBytes - 32`、`1 + ps.length ≤ u64Max`），记录区扫描
   得到 `records = ps.length`、`used = sumPayloads ps`、
   `lastSeq = lastUniv none (pairFrom 1 ps)`、`tail=false`。

定理数由 614 增至 **621**（+7）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `formattedBytes` / `formatModel` | `WalWriter::format`（容量校验、清零、写段头、`used=32,next_seq=1`） |
| `formattedBytes_eq` / `formattedBytes_length` | 容量范围内清零 + 段头写入，后缀保留 |
| `parseHeader_formatted` / `format_open_scan` | 格式化后 `parse_segment_header`/`scan_segment` |
| `format_append_scan` | 格式化后 `append` 序列与扫描 |

## 本波证明的性质

- `formattedBytes_eq`：`bs.drop capacity = []`（由 `bs.length = capacity` 经
  `List.drop_eq_nil_of_le`）化为编码头加零尾。
- `formatModel_ok`：容量否定由 `hmin`/`hlen` 算术得到，`formattedBytes_eq`
  改写 bytes 后定义相等。
- `format_open_scan`：改写为规范段（`rs=[]`、`k=segmentBytes-32`）后调用
  `openSegment_ok_canon`，`encodeMany 0 0 []`/`totalOf []` 经 `simp` 化简。
- `format_append_scan`：把格式化状态作为前缀规范状态（`pre =
  encodeSegmentHeader h`、`rs=[]`、`k=segmentBytes-32`）调用
  `appendAll_valid_scan_pre`，最后用 `pairFrom_length`/`totalOf_pairFrom` 化简。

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
- 公理审计共 621 条，与 621 条定理声明一一对应：36 条无公理、294 条仅
  `propext`、291 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 7 条中 2 条仅 `propext`、5 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次23，`h21 = {0x1122, 4, 192}`，192 B 缓冲填 9）：
  - `formatModel` → `some (32, 1, 192)`（used/nextSeq/length）；
  - 格式化缓冲 `openSegmentModel` → `some (1, 32, 192)`；
  - 格式化状态追加 `psTwo` 后记录区扫描 → `(2, 100, some 2, false)`；
  - 100 B 缓冲（短于段长 192）`formatModel` → `none`。

## 边界

仍是**模型证据**，不是精化证明：

1. 段缓冲假定 `bs.length = h.segmentBytes`；缓冲大于声明容量（`formattedBytes`
   保留后缀）与 `openSegmentModel`/`appendAll` 的组合未做。
2. `format_append_scan` 只证扫描结果，未把追加后的缓冲显式重开为
   `openSegmentModel`；`appendAllTry` 拒绝路径未接入 format/reopen 场景。
3. `set_instance_epoch` 未建模；服务身份匹配、真实扇区原子性、`fsync`、
   整机断电与跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
