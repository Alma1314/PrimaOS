---
id: report-lean-wal-wave24
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次24：超容量缓冲后缀与 format→追加→重开

## 结论与范围

波次23 假定缓冲恰为段长、且追加后未显式重开。本波补上两点：容量范围内
格式化/重开对超出声明容量的缓冲后缀保持不变（`formattedBytes_*_ge`、
`formatModel_ok_ge`、`format_open_scan_ge`）；以及 format→连续追加→重开
（`format_append_state`、`format_append_reopen`）给出追加后缓冲的规范形与
`openSegmentModel` 的 next/used。

新增定理（+8）：

1. `formattedBytes_take`：`formattedBytes` 按段长截取 = 编码段头 ++ 零尾
   （与后缀无关）。
2. `recordArea_formatted`：格式化缓冲的记录区为全零（段长 - 32 字节）。
3. `formattedBytes_length_ge`：`segmentBytes ≤ bs.length` 时格式化不改变长度。
4. `parseHeader_formatted_ge`：无 `bs.length` 上界，格式化缓冲的
   `parseHeader`（真实 CRC）仍返回原 `h`。
5. `formatModel_ok_ge`：容量在 `[32, bs.length]` 时 `formatModel` 接受，
   状态 bytes 为 `formattedBytes`（保留后缀）、`used=32`、`nextSeq=1`。
6. `format_open_scan_ge`：同条件下 `openSegmentModel` 返回
   `.ok 1 32 (formattedBytes ...)`（空段、缓冲含后缀不变）。
7. `format_append_state`：段长恰为缓冲长度时 format 后连续追加合法 `ps`，
   最终状态 `bytes = encodeSegmentHeader h ++ (encodeMany (pairFrom 1 ps) ++
   零尾(segmentBytes - 32 - sumPayloads ps))`、`used = 32 + totalOf (pairFrom 1
   ps)`、`nextSeq = 1 + ps.length`。
8. `format_append_reopen`：上述追加后缓冲经 `openSegmentModel` 返回
   `.ok next (32 + totalOf (pairFrom 1 ps)) st'.bytes`，
   `next` 满足 `appendSeq (lastUniv none (pairFrom 1 ps)) = some next`。

定理数由 621 增至 **629**（+8）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `formattedBytes_take` / `recordArea_formatted` | `format` 清零范围与记录区起点 |
| `formatModel_ok_ge` / `format_open_scan_ge` | 缓冲大于声明容量时 `format`/`open` 只改/看容量前缀 |
| `format_append_state` | format 后 `append` 的 bytes/used/next_seq |
| `format_append_reopen` | 追加后的 `WalWriter::open` 结果 |

## 本波证明的性质

- `formattedBytes_take`：`++` 左结合下 `formattedBytes = (编码头 ++ 零尾) ++
  后缀`；前段长度 = `segmentBytes`，由 `List.take_append_of_le_length` 与
  `List.take_of_length_le` 取整前段。
- `recordArea_formatted` 在 `formattedBytes_take` 后用 `List.drop_left` 去掉
  32 B 段头。
- `parseHeader_formatted_ge` 先 `List.append_assoc` 结合为
  `encodeSegmentHeader h ++ rest`，调用 `parseHeader_encode_prefix`。
- `format_open_scan_ge`：`parseHeader_formatted_ge` + 长度不变给 `hfit`；
  扫描用 `recordArea_formatted` + `scanAux_encodeMany_zero`（空记录表 +
  零尾）得到 `records=0,used=0,lastSeq=none,tail=false`，再调
  `openSegment_ok_spec`。
- `format_append_state` 以 `appendAll_state_pre`（`pre = encodeSegmentHeader h`、
  `rs=[]`、`k = segmentBytes - 32`）归纳得到规范形，前提 `payloadError = none`
  与长度上界由 `payloadValid` 推出（`payloadError_none_of_valid`）。
- `format_append_reopen` 由 `format_append_state` 取最终 bytes，按
  `rs = pairFrom 1 ps` 调 `openSegment_ok_canon`：`hparse` 由 `payloadValid` 与
  `seq < 1 + ps.length ≤ u64Max < 2⁶⁴` 推出，`hpw` 用 `pairwise_pairFrom`。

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
- 公理审计共 629 条，与 629 条定理声明一一对应：36 条无公理、294 条仅
  `propext`、299 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 8 条均依赖 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次24）：
  - 200 B 缓冲（192 B 容量 + 8 B 后缀，前缀填 9）：`formatModel` →
    `some (32, 1, 200)`；`openSegmentModel` → `some (1, 32, 200)`（后缀保留）；
  - 192 B 缓冲 format → 追加 `psTwo` → 重开 → `some (3, 132, 192)`
    （next=3、used=132、长度 192）。

## 边界

仍是**模型证据**，不是精化证明：

1. 缓冲大于声明容量时只证明 `format`/`open`；`appendModel` 仍以缓冲长度为
   上界（模型没有独立 capacity 字段），带后缀缓冲的追加容量语义尚未建模。
2. `format_append_reopen` 的 `next` 作为前提给出
   （`appendSeq ... = some next`），未在定理内计算具体末序号。
3. `appendAllTry` 拒绝路径未接入 format/reopen 场景；`set_instance_epoch`
   未建模；服务身份匹配、真实扇区原子性、`fsync`、整机断电与跨进程重启
   不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
