---
id: report-lean-wal-wave7
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-09
lifecycle: current
---

# DG-5 WAL 波次7：确认槽表一致性与数值边界

## 结论与范围

波次3 起，确认水位在模型里有两份表示：无界的函数式 `AckTable`
（`scanAcks`/`applyAck`）与 host 固定数组
`acknowledged: [(u64, u64); MAX_ACKNOWLEDGED_CLIENTS]` 的槽模型
（`recordAck`）。波次3 只证明了槽模型自身的长度、零值和满表性质，没有说明两者
语义一致。本波补上桥接，并闭合 host 显式处理的三个数值边界：`u64` 续发水位饱和、
追加序号的 `checked_add` 耗尽、`open` 的 u32 代次地板。

定理数由 322 条增至 **380 条**（+58）。其中 32 条无公理、238 条仅 `propext`、
110 条 `propext` + `Quot.sound`；**无 `Classical.choice`、`sorryAx` 或 native 求值
依赖**，`sorry` 计数 0。审计条目与定理声明一一对应（380 = 380）。

## 模型

| Lean | host |
|---|---|
| `slotCookie` / `findCookie_*` | 槽的 cookie 读取与 `record_ack` 的 `position` 查找 |
| `ackOfSlots` | `acknowledged_next`（缺失 cookie 读作 0；cookie 0 固定 0） |
| `recordAck_shape` / `recordAck_agrees` | `record_ack` 与函数式 `applyAck` 的成功对应 |
| `recordAck_none_functional_or_full` | `record_ack` 失败 ⇔ 函数式拒绝，或 16 槽已满 |
| `recordAck_existing_slot_stable` / `_fresh_first_empty` | 既有 cookie 槽位不变；新 cookie 落**首个空槽** |
| `recordAck_keeps_cookie_present` | 成功的 `record_ack` 从不把已占用槽写回空槽 |
| `applyAcks` / `foldRecordAck` / `ackOps` | 按日志顺序重放 `Ack` 记录 |
| `scanAcks_eq_applyAcks` / `scanAcks_agrees_slots` | `scanAcks` 的槽数组重放读数与函数式一致 |
| `satNext` / `resumeWatermarkSat` | `watermark` 的 `saturating_add(1)` |
| `appendSeq` | `WalWriter::append` 的 `next_seq.checked_add(1)` |
| `publishEpochChecked` | `open` 的 `previous_epoch.checked_add(1)` 与 `max(requested, previous+1)` |

## 本波证明的性质

**确认槽表与函数式表的桥接**

- `recordAck_agrees`：只要 `record_ack` 成功，函数式 `applyAck` 也成功，且结果正是
  槽数组的函数式读法 `ackOfSlots`。
- `recordAck_none_functional_or_full`：`record_ack` 失败时，要么函数式表也拒绝
  （零值/回退），要么既无该 cookie 也无空槽——后者就是 `TableFull`。物理表只会比
  函数式表更严格，不会更宽松。
- `recordAck_existing_slot_stable` / `recordAck_fresh_first_empty`：既有 cookie 的槽
  下标不变；新 cookie 取首个空槽，写入后 `findCookie` 与 `slotValue` 指向该槽。
- `recordAck_keeps_other_values` / `recordAck_nondec`：抬升一个 cookie 不改变其它
  cookie 的水位，所有水位单调不降。
- `recordAck_keeps_cookie_present`：成功的 `record_ack` 从不覆盖、也不清空已占用
  槽；槽表没有“释放客户端槽位”的路径，与 host 相同。
- `recordAck_full_general`：既无目标 cookie 又无空槽时对任意非零输入都返回
  `TableFull`，不会静默覆盖。
- `foldRecordAck_agrees` / `foldRecordAck_none_of_applyAcks_none`：逐步重放保持
  对应；函数式重放失败时槽数组重放也失败（fail-closed 方向）。
- `scanAcks_eq_applyAcks` / `scanAcks_agrees_slots`：日志扫描与槽数组折叠是同一
  语义；槽数组重放成功时 `scanAcks` 读到的正是该槽表的函数式视图。

**数值边界 fail-closed**

- `satNext_ge` / `satNext_gt` / `satNext_bounded` / `satNext_at_max` /
  `satNext_never_zero`：饱和后继在未到 `u64::MAX` 时严格增加，到顶后停在
  `u64::MAX`，且永不为 0（不回绕）。
- `resumeWatermarkSat_ge_ack` / `_at_least_one` / `_ge_maxSeq` /
  `_gt_admitted` / `_bounded` / `_at_exhaustion`：续发水位仍覆盖已受理序号与确认
  水位；未耗尽时严格高于任何已受理序号；耗尽时等于 `u64::MAX`，它是“换客户端
  实例”的信号，而不是可再用的下一个序号。
- `appendSeq_none_at_max` / `appendSeq_some_gt` / `appendSeq_some_le` /
  `appendSeq_none_iff`：追加序号只增、不超过 `u64::MAX`，在最大值处返回 `none`
  （host `BadHeader`），不会回绕成 1。
- `publishEpochChecked_none_at_max` / `_none_iff` / `_some_gt` /
  `_some_ge_requested` / `_never_reuses` / `_bounded` / `_eq`：`previous_epoch`
  到 `u32::MAX` 时 `open` 拒绝；否则发布严格更大的 `max(requested, previous+1)`，
  绝不复用已发布代次，且在输入为 u32 时结果不越过 `u32::MAX`。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/RecoveryWAL.lean
```

- 两个单文件检查均 exit 0、**零错误零警告**；沙箱线程配额下 `lake build` 仍可能因
  `failed to create thread` 失败，用 `-j 1` 等价验证。
- `sorry` 计数：`Formal/RecoveryWAL.lean` 与 `Checks/RecoveryWAL.lean` 均为 0。
- 公理审计（380 条，与定理声明一一对应）：32 条无公理、238 条仅 `propext`、
  110 条 `propext` + `Quot.sound`；无 `Classical.choice`、`sorryAx` 或 native 求值。
  初版复用完整 `simp` 的两个查找引理引入了 `Classical.choice`，改为显式
  `simp only`/`ite_true` 后消除，并重新核对全部 380 条。
- 可执行锚印证：
  - `ackOfSlots [(11,3),(22,7)] 11 = 3`、`… 22 = 7`、未知 cookie 读作 0。
  - `recordAck [(11,3),(0,0)] 33 4` 写入空槽；`recordAck fullSlots 99 1 = none`。
  - 水位回退记录使槽折叠失败：`foldRecordAck (some emptyAckSlots) [(11,1),(11,0)]`
    为 `none`。
  - `foldRecordAck … (ackOps ackLog)` 与 `scanAcks ackLog` 对 cookie 5 都读到 3。
  - `satNext 0 = 1`、`satNext (u64Max-1) = u64Max`、`satNext u64Max = u64Max`；
    `appendSeq (some (u64Max-1)) = some u64Max`、`appendSeq (some u64Max) = none`；
    `publishEpochChecked 1 (u32Max-1) = some u32Max`、
    `publishEpochChecked 1 u32Max = none`。

## 边界

本波仍是**模型证据**，不是精化证明。不绑定 `PWSW`/`PWLR` 字节、CRC、扇区原子写、
`fsync`/持久化顺序或真实掉电。

本波新登记的边界：

1. `ackOfSlots` 把缺失 cookie 读作 0（与波次1/2 的 `AckTable` 约定一致），host
   `acknowledged_next` 直接返回 1；桥接定理经 `resumeWatermarkSat` 的 `max … 1`
   覆盖该差异，未另建 1 基函数。
2. 模型用 `Nat` 加 `u32Max`/`u64Max` 常量表达边界，不建模机器字宽回绕；host 的
   溢出实际由 `checked_add`/`saturating_add` 承担，本波证明的是这两个操作的数学
   语义。`publishEpochChecked` 假定 `requested ≤ u32Max`（host 入参是 u32）。
3. 槽表仍然**没有释放客户端槽位**的路径，与 host 一致；长期运行中 16 个 cookie
   用满后新的 cookie 只能得到 `TableFull`，回收/淘汰策略未建模。
4. `TableFull` 在服务层的传播、压实触发时机、尾部坏记录与中部 fail-closed 的
   字节级区分、跨进程重启与整机断电仍未建模。

本波不关闭 DG-5，不勾选 7-G。
