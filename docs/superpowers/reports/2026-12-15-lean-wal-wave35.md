---
id: report-lean-wal-wave35
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次35：校验和尾零区的重开-发布代次生命周期

## 结论与范围

波次34 覆盖 `incomplete` 撕裂尾上的 `open → append(Instance) → setEpochModel
→ reopen` 流程；本波补 `checksum` 尾零区（`classify recordCrcOk junk =
.checksum total` 且 `allZero (junk.drop total) = true`）的对应定理：容量足够时
发布成功并再重开得到 `next + 1`，剩余容量 `< 52 B` 时发布 `Instance` 被
`.full` 拒绝且无部分写。

新增定理（+2）：

1. `openSegment_torn_checksum_zero_publish_reopen`：`checksum`+零尾段重开得到
   `ok next used recovered`；`junk.length ≥ 52` 且 `next < u64Max` 时追加
   `Instance { previous_epoch := prev, next_seq := next }`、`setEpochModel` 更新
   段头，最终字节重开为 `.ok (next + 1) (32 + totalOf rs') finalBytes`。
2. `openSegment_torn_checksum_zero_publish_full`：`junk.length < 52` 时
   `appendModelCap` 返回 `.err .full`（状态保持），`appendAllCap = none`。

定理数由 695 增至 **697**（+2）。

## 模型

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `openSegment_torn_checksum_zero_publish_reopen` | 校验失败尾+零区清零后 open，发布 `Instance` 并更新段头代次 |
| `openSegment_torn_checksum_zero_publish_full` | 恢复后剩余容量 < 52 B 时发布返回 `Full` |

## 本波证明的性质

- 重开用 `openSegment_ok_canon_checksum_zero_tail`；后续追加、`lastUniv`/
  `appendSeq` 计算、段头更新与新记录解析/递增前提与波次34 相同，仅把尾判决
  由 `incomplete` 换成 `checksum total` + `allZero (junk.drop total) = true`。
- 失败分支的 `full` 由 `hcap` 与 `junk.length < 52` 直接推出。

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
- 公理审计共 697 条，与 697 条定理声明一一对应：36 条无公理、312 条仅
  `propext`、349 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 2 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次35）：
  - 96 B 段（32 B 头 + 48 B 坏校验记录 + 16 B 零尾）：重开→发布→更新代次
    `((5,96), some (2,84,96))`；
  - 80 B 段（48 B 坏校验记录，无零尾）：发布被拒 `.full`（错误码 2）、状态
    `(32,80)` 不变、`appendAllCap = none`。

## 边界

仍是**模型证据**，不是精化证明：

1. 只覆盖 `checksum`+全零尾与 `incomplete` 两类尾；`short` 尾发布只由波次33/34
   的通用 `.full` 引理覆盖（成功路径因长度 < 40 B 不存在）。
2. `previous_epoch` 的真实来源（`Restored.last_epoch`/段头回退）、请求表重建、
   `Ack` 与压实未在本波接线。
3. 真实扇区原子性、`fsync`、整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
