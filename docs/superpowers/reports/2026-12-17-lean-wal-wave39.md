---
id: report-lean-wal-wave39
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次39：RequestLog open/create/attach 生命周期

## 结论与范围

波次38完成了实时请求 API；本波建模 `prima-runtime/src/recovery/requests.rs`
的 `RequestLog::create`、`open` 与 `attach`：格式化/恢复请求表、单调 checked
实例代次发布、追加 `Instance`（负载写 `previous_epoch` 与 `next_seq`）与段头
代次更新，以及 attach 不发布。新增 28 条定理，定理数 843 → **871**。

## 模型

| Lean | host `requests.rs` |
|---|---|
| `createLogModel` | `RequestLog::create`：`formatModel` → 追加 `.instance 0 nextSeq` → `setEpochModel` 发布段头代次 |
| `openLogModel` / `OpenLogOut` | `RequestLog::open`：`restoreModel` → `publishEpochChecked`（`checked_add` 溢出拒绝）→ 追加 `.instance previous nextSeq` → `setEpochModel published` |
| `attachLogModel` | `RequestLog::attach`：恢复请求表与确认水位，`epoch := previous`，不追加 `Instance`、不修改段头字节 |

## 本波证明的性质

- **Create**：`createLogModel_ok` 证明成功创建后 `epoch = instanceEpoch`、空表/
  空确认、单条 `Instance(0,1)`、`used = 84`、`nextSeq = 2`，段头
  `instanceEpoch = instanceEpoch` 且 `openSegmentModel` 重开得到
  `nextSeq = 2 / used = 84`；`createLogModel_badCapacity`（容量 <32 或缓冲不足）
  返回 `.wal .badHeader`；`createLogModel_full`（32..83 容量）返回 `.wal .full`；
  `createLogModel_restore_previous` 证明创建记录经 `restoreModel` 的
  previous_epoch 为发布代次。
- **Open**：`openLogModel_success_fields`/`openLogModel_success_header` 证明发布
  代次、表/确认、`recs` 增一条 `Instance`、writer used/nextSeq 更新与段头代次
  改写；`openLogModel_publishes_month` 证明 `published > previous` 且
  `requested ≤ published`（不复用旧代次）；`openLogModel_epoch_overflow`
  证明 `previous = u32Max` 时返回 `.wal .badHeader` 且不写/不更新段头；
  `openLogModel_full_preserves` 证明剩余 < 52 B 时 `.wal .full` 保留表/确认/旧
  记录且不改段头；`openLogModel_previous_uses_instance_max` 证明取 `Instance`
  记录最大代次、无 `Instance` 回退段头；`openLogModel_seqExhausted` 证明
  `nextSeq = u64Max` 的部分写与错误；`openLogModel_reopen_next` 证明成功 open
  后再次 `openSegmentModel` 得到 `nextSeq+1`、`used+52` 与 new previous。
  `openLogModel_restore_error` 把恢复错误传播为 `.request e`。
- **Attach**：`attachLogModel_ok` 证明与 `restoreModel` 相同的表/确认/记录、
  `epoch = previous`、`capacity = header.segmentBytes`、writer 不变；
  `attachLogModel_no_publish` 证明不追加/不改字节；`attachLogModel_error` 原样
  传播恢复错误；`attachLogModel_previous_uses_instance_max` 覆盖旧 `Instance`
  最大代次与段头回退。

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
- 公理审计共 871 条，与 871 条定理声明一一对应：39 无、444 仅 `propext`、
  388 `propext` + `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 28
  条：19 仅 `propext`、9 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次39）：
  - create 空段 256（epoch=5）：`[0, 5, 84, 2, 256, 1, 5, 2, 84, 5, 0]`
    （epoch 5、used 84、nextSeq 2、容量 256、recs 1、段头 5、重开 `[2,84]`、
    末记录 `(epoch,flags)=(5,0)`）；
  - create 容量 31 → badHeader `12`；容量 60 → full `11`；
  - open 旧 previous=5、requested=1：发布 6，再开得 7
    `[0, 6, 136, 3, 2, 6, 7, 188, 4, 3, 7]`；requested=9 →
    `[0, 9, 136, 3, 2, 9]`；
  - open 剩余 44 < 52 → full `[111, 5, 84, 2, 1, 5]`（表/段头未改）；
  - open previous=`u32Max` → badHeader `[112, 4294967295, 84, 2, 1, 4294967295]`；
  - attach 旧 Instance max=5（header 7）：`[0, 5, 256, 2, 1, 84, 2]`；
    无 Instance 回退 header=9：`[0, 9, 256, 0, 1, 84, 2]`；restore 冲突 `[101]`。

## 边界

仍是**模型证据**，不是精化证明：

1. `openLogModel` 的输入请求列表是已解码 `RawRec` 列表与 `WalWriter::open` 结果；
   尚未把任意段字节扫描（含撕裂尾部丢弃）直接接到 `restoreModel`，
   `parseRecordExact` 到记录列表的字节桥、`wal_writer::open` 的 `tail_truncated`
   字段与访问器留待后续波次。
2. `acknowledge`/`Ack` 追加、`compact_into`、`switch.rs` 的 `PWSW` 双 bank
   控制块、`compact_and_publish` 与 `attach_active` 尚未建模。
3. 真实扇区原子性、`fsync`、断电/跨进程重启不在范围；固定槽位索引、服务层
   接线未覆盖；不是 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
