---
id: report-lean-wal-wave34
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次34：撕裂尾上的重开-发布代次生命周期

## 结论与范围

本波把 `RequestLog::open` 的段级写入流程建模在 `incomplete` 撕裂尾上：重开后
清零恢复规范字节（`used`/`next_seq` 已知），以恢复状态追加 `Instance` 记录
（容量足够时），再由 `setEpochModel` 原地更新段头代次，最终缓冲再次重开得到
`next + 1` 与更新后的段头；容量不足（剩余 < 52 B）时追加 `Instance` 返回
`.full` 且不写部分记录。

新增定理（+2）：

1. `openSegment_torn_incomplete_publish_reopen`：`incomplete` 尾段重开得到
   `ok next used recovered`；若剩余容量 `junk.length ≥ 52` 且有 `next < u64Max`，
   `appendAllCap` 在恢复状态上成功写入 `Instance { previous_epoch := prev,
   next_seq := next }`，`setEpochModel newEpoch` 更新段头后，最终字节重开为
   `.ok (next + 1) (32 + totalOf (pairFrom 1 ps ++ [(next, instance)])) finalBytes`。
2. `openSegment_torn_incomplete_publish_full`：同一重开状态下若
   `junk.length < 52`，则 `appendModelCap` 返回 `.err .full`（状态保持），
   `appendAllCap = none`。

定理数由 693 增至 **695**（+2）。

## 模型

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `openSegment_torn_incomplete_publish_reopen` | `WalWriter::open` 清零撕裂尾后 `append(Instance)` 与 `set_instance_epoch`，再重开 |
| `openSegment_torn_incomplete_publish_full` | 恢复后剩余容量不足 52 B 时发布 `Instance` 返回 `Full` |

## 本波证明的性质

- 重开用 `openSegment_ok_canon_incomplete_tail`；追加用 `appendAllCap_state`
  （`payloadValid`/`payloadError` 由 `instance` 常量字段与 `flags ≤ 1` 消解）；
  `lastUniv_append_single` + `appendSeq` 得 `next' = next + 1`；段头更新用
  `setEpochModel_open_canon_suffix`，`pairwise_pairFrom` 与成员拆分给新记录的
  `hparse`/`hpw`。
- 容量不足时 `hcap` 给出 `segmentBytes = 32 + totalOf + junk.length`，由
  `40 + payloadLen instance = 52` 与 `junk.length < 52` 得 `full`。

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
- 公理审计共 695 条，与 695 条定理声明一一对应：36 条无公理、312 条仅
  `propext`、347 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 2 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次34）：
  - 96 B 段（32 B 头 + 64 B `incomplete` 尾）：重开 `(1,32,96)` → 追加
    `Instance`（`prev=7,next=1`）→ `setEpochModel 5` → `(epoch=5,len=96)`，
    再次重开 `(2,84,96)`；
  - 80 B 段（48 B `incomplete` 尾，剩余 < 52 B）：重开后可追加被拒 `.full`
    （错误码 2）、状态 `(32,80)` 不变、`appendAllCap = none`。

## 边界

仍是**模型证据**，不是精化证明：

1. 只覆盖 `incomplete` 尾；`checksum` 零尾/`short` 尾的发布路径与
   `previous_epoch` 的真实来源（上一实例扫描最大值）未组合。
2. `RequestLog::open` 的请求表重建、`watermark`、`Ack` 与压实未在本波接线。
3. 真实扇区原子性、`fsync`、整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
