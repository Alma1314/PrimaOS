---
id: report-lean-wal-wave41
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次41：RequestLog compact_into 段压实生命周期

## 结论与范围

本波建模 `prima-runtime/src/recovery/requests.rs::compact_into` 与段压实流程：
创建新目标段（`RequestLog::create`，沿用源 `serviceName`/当前 `instance_epoch`，
容量为 `target.len()`）、按源表 `tracks` 过滤保留 `Admit/Effect/Result` 记录、
按源顺序重排新段序号并保留原记录 epoch/flags、丢弃未跟踪与源 `Ack` 记录、复制
确认水位并写入 `nextSeq > 1` 的 `Ack` 记录。新增 38 条定理，定理数 894 →
**932**。

## 模型

| Lean | host `requests.rs` |
|---|---|
| `payloadReqId` / `tracksPayload` | `tracks(ClientRequestId)` 的 payload 身份提取与查找 |
| `compactTracked` / `compactStep` / `compactAux` | 扫描源记录：跳过 Instance/Ack/未跟踪项；跟踪项先 `appendModelCap`（原 epoch/flags）再 `applyRqRecord` |
| `compactAckRec` / `compactAckStep` / `compactAckScan` | 复制 `acks` 中 `cookie ≠ 0 ∧ nextSeq > 1` 的 Ack 记录（新段 epoch、flags=0） |
| `compactLogModel` | 构造目标 header → `createLogModel` → `compactAux` → `compactAckScan`，返回新 `RqLog` 且复制 `acks` |

## 本波证明的性质

- 过滤/保留：`compactStep_untracked` 跳过未跟踪记录（含 `compactAux_skip_instance`、
  `_skip_ack`、`_skip_untracked_admit`）；`compactStep_tracked`、
  `compactTracked_ok_fields`/`_ok_spec` 证明跟踪记录的追加与表更新，保留原
  `RawRec`（epoch/flags 不变）；`compactTracked_append_err`/`_apply_err` 与
  `compactAux_cons_err`/`_append_failure` 传播错误。
- 顺序与统计：`compactAux_two_tracked_order` 证明保留记录按源顺序进入目标；
  `compactAux_admit_tracked_used`、`compactAux_singleton_tracked_fields`、
  `compactAux_cons_ok`、`compactAux_skip` 覆盖 writer used/nextSeq/表/保留列表；
  `compactStep_hdr_invariant`/`appendCap_preserves_hdr` 证明追加不改目标段头，
  `compactAux_parseHeader`/`compactAckScan_parseHeader` 保持段头可解析。
- Ack 与重开：`compactAckStep_skips`、`_write_fields`、`_append_err`、
  `compactAckScan_kept_prefix`、`compactAckScan_empty_tracks_ack_example` 证明
  `nextSeq > 1` 写入、`nextSeq = 1`/cookie 0 跳过；`compactLogModel_ok_fields`/
  `_success_fields` 汇总目标 header、recs、table、used/nextSeq、acks 复制与错误
  传播；`restoreModel_compact_reopen_watermark_retired_example` 证明重开保留确认
  水位并退休旧 Complete。
- 失败与源不变：`compactLogModel_small_target`、`_insufficient_capacity_example`
  证明小目标返回 full/badHeader；`compactLogModel_source_unchanged` 证明源
  `RqLog` 字段不变；`compactAux_result_flags_example`/
  `compactAux_untracked_and_ack_dropped_example` 覆盖原 flags/未跟踪/丢弃。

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
- 公理审计共 932 条，与 932 条定理声明一一对应：40 无、488 仅 `propext`、
  404 `propext` + `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 38
  条：30 仅 `propext`、8 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次41）：
  - 大目标压实：目标 header `[7, 5, 768]`，recs 按源顺序重排为 9 条（含原
    epoch/flags 保真），table 2 条，stats `(used=530, nextSeq=10, ...)`，acks 4 条；
  - 小目标错误：full tag `11`、badHeader tag `12`，源字段保留（`[11,2,11,5,4]`/
    `[12,2,11,5,4]`）；
  - 重开：旧 Complete `(9,1)` 退休，水位保留 `[(9,2),(10,3)]` 与剩余表项；
  - Unknown flags=1 Result 保留 `(epoch=3, flags=1)`；
  - 空 tracked 表仅复制 `nextSeq>1` Ack（跳过 `nextSeq=1`），新段 `[9,6,512]`
    与三条 recs（Instance + 两条 Ack）。

## 边界

仍是**模型证据**，不是精化证明：

1. 源记录列表来自 `RqLog.recs`（解码视图），未重新扫描源字节；`AckList` 不建模
   16 槽物理序号；目标 `target.len()` 的 `u32` 截断边界未单独证明。
2. `switch.rs` 的 `PWSW` 双 bank 控制块、`compact_and_publish` 审计/重扫与
   `attach_active`、`RequestLog::open` 的任意字节扫描/撕裂尾桥与
   `tail_truncated` 字段访问器仍未建模。
3. 真实扇区原子性、`fsync`、断电/跨进程重启不在范围；不是 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
