---
id: report-lean-wal-wave28
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次28：带后缀段的重开与容量感知 format 生命周期

## 结论与范围

波次27 引入显式容量追加但未与 format/open 组合，且 `openSegment_ok_canon`
只接受长度恰为段长的缓冲。本波补上带后缀的规范段重开
（`openSegment_ok_canon_suffix`），并把 format → `appendAllCap` → 扫描/重开
串成容量感知的生命周期（缓冲可大于 `segmentBytes`，后缀保留）。

新增定理（+5）：

1. `openSegment_ok_canon_suffix`：规范段
   `(encodeSegmentHeader h ++ encodeMany rs ++ 零尾(k)) ++ suf` 上
   `openSegmentModel` 返回 `.ok next (32 + totalOf rs) <同一缓冲>`，
   `next = appendSeq (lastUniv none rs)`（`parseHeader` 只看前 32 B、记录区只看
   容量前缀，后缀不影响结果）。
2. `format_appendCap_state`：`formatModel bs h`（`segmentBytes ≤ bs.length`）
   后以 `capacity = h.segmentBytes` 连续追加合法 `ps`，最终状态 bytes 为
   `((编码头 ++ (encodeMany (pairFrom 1 ps) ++ 零尾(cap - 32 - sumPayloads ps))) ++
   bs.drop cap)`、`used = 32 + totalOf (pairFrom 1 ps)`、`nextSeq = 1 + ps.length`。
3. `format_appendCap_scan`：同上追加后对
   `(st'.bytes.take h.segmentBytes).drop 32` 扫描得到 `ps.length` 条记录、
   `used = sumPayloads ps`、`lastSeq = lastUniv none (pairFrom 1 ps)`、`tail=false`。
4. `format_appendCap_reopen`：同上追加后 `openSegmentModel st'.bytes` 返回
   `.ok next (32 + totalOf (pairFrom 1 ps)) st'.bytes`（`next` 由
   `appendSeq (lastUniv none (pairFrom 1 ps)) = some next` 给出）。
5. `format_appendCap_reopen_cons_next`：非空追加列表（`p :: qs`）时 `next` 自动
   为 `1 + (p :: qs).length`。

定理数由 653 增至 **658**（+5）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `openSegment_ok_canon_suffix` | 缓冲大于声明容量时 `open` 只看容量内记录区 |
| `format_appendCap_state` | `format` 后按显式容量 `append`（后缀保留） |
| `format_appendCap_scan` | 容量内记录区扫描 |
| `format_appendCap_reopen` / `_cons_next` | 追加后的 `WalWriter::open`（含 `next_seq`） |

## 本波证明的性质

- `openSegment_ok_canon_suffix`：`parseHeader_encode_prefix`（`List.append_assoc`
  结合）给段头解析；记录区经 `List.take_append_of_le_length`/
  `take_of_length_le` 截取容量前缀、`List.drop_left` 去 32 B 头后调用
  `scanAux_encodeMany_zero`；由 `openSegment_ok_spec` 得缓冲不变（`tail=false`）。
- `format_appendCap_state`/`_scan`：`formatModel_ok_ge` 给出 `used=32,nextSeq=1` 的
  状态，`formattedBytes` 写成 `((编码头 ++ encodeMany []) ++ 零尾) ++ 后缀` 后
  调用 `appendAllCap_state`/`appendAllCap_valid_scan`（`pre = encodeSegmentHeader h`、
  `k = segmentBytes - 32`、`suf = bs.drop segmentBytes`）；`hcap'` 用
  `encodeSegmentHeader_length` 与 `omega` 建立。
- `format_appendCap_reopen`：`format_appendCap_state` 给出最终 bytes 后，
  `hparse` 由 `payloadValid` 与序号上界推出，调用
  `openSegment_ok_canon_suffix`（`suf = bs.drop segmentBytes`）；`_cons_next`
  用 `appendSeq_lastUniv_pairFrom_cons` 消解 `next`。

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
- 公理审计共 658 条，与 658 条定理声明一一对应：36 条无公理、308 条仅
  `propext`、314 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 5 条均依赖 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次28，200 B 缓冲 = 192 容量 + 8 后缀，`h21 = {0x1122,4,192}`）：
  - format 后 `appendAllCap 192 psTwo` → `(132, 3, 200)`；
  - 追加后 `openSegmentModel` → `(3, 132, 200)`（后缀保留、next=3）；
  - 追加后容量内记录区扫描 → `(2, 100, some 2, false)`。

## 边界

仍是**模型证据**，不是精化证明：

1. `appendAllTry` 式拒绝路径未接入容量感知 `appendAllCap`/format 生命周期。
2. 损坏/截断尾部（`tail_truncated` 清零）未与 `openSegment_ok_canon_suffix`
   组合；`instance` 负载与服务身份联动、真实扇区原子性/`fsync`、整机断电/
   跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
