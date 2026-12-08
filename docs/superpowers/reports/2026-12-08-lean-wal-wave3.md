---
id: report-lean-wal-wave3
kind: report
authority: scoped-model-evidence
status: validated-with-limits
lifecycle: current
updated: 2026-12-08
---

# DG-5 WAL 波次3：双 bank 控制块、恢复一致性与确认原子性的 Lean 模型

## 结论与范围

`lean/Formal/RecoveryWAL.lean` 新增波次3：在波次2 的 108 条定理之上补 83 条，
共 **191 条**。本波修正波次2 与 [DG-5-2d-3f 契约](../specs/2026-12-05-dg5-wal-ack-switch.md)
及 host 实现（`prima-runtime/src/recovery/switch.rs`、`requests.rs`）之间的三处
**模型偏差**，并补齐确认路径的原子性与水位表上限：

1. **撕裂控制块不再退回槽 0**。波次2 的单 `ControlBlock` 模型在 `valid = false`
   时解析为 `fallbackSlot`；host 契约是**两个 16 B 银行**，撕裂最新银行时必须退回
   **上一已提交银行**，两银行均不可读时 fail-closed。退回槽 0 会重新打开半写的
   压实目标段。波次3 用 `Bank`/`BankPair`/`readControl`/`chooseActive`/`nextBank`/
   `publishBanks` 建模该语义，`torn_newest_falls_back_to_previous` 钉住修正，
   `torn_block_wave2_resolves_to_fallback` 保留波次2 行为作为偏差对照。
2. **恢复时不再静默回收未结算请求**。`requests.rs::restore` 在扫描后逐项检查：
   水位内的 `Complete`/`Unknown` 移除，水位内的 `Admitted`/`EffectPending` 视为段
   自相矛盾并返回 `Corrupt`，不截断、不修复。波次2 的 `reclaimView` 把**所有**低于
   水位的 id 映射为 `notFound`，会静默退休在途请求。波次3 的 `reclaimOk`/
   `restoreChecked` 保留 fail-closed 义务，`restoreChecked_never_retires_unsettled`
   证明成功恢复绝不退休未结算请求。
3. **续发水位不再暴露原始确认值**。`RequestLog::watermark` 返回
   `max(已受理最大序号 + 1, acknowledged)` 且不小于 1；波次2 的
   `restoreView.watermark` 直接给出 `a cookie`（未确认时为 0）。波次3 的
   `resumeWatermark` 建模该规则并证明不倒退、已受理序号恒低于水位。

固定工具链 `leanprover/lean4:v4.35.0` 下 `lake build` 退出 0（26 jobs）；191 条
定理的公理审计为 18 条无公理、131 条仅 `propext`、42 条 `propext` + `Quot.sound`，
**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。

这是模型证据，不是 WAL/持久化实现、Rust 源码细化或 7-G 签署。本波**不绑定**
`PWSW`/`PWLR` 字节、CRC、扇区原子写、`fsync` 顺序或真实掉电；请求表仍按**单一
cookie 的序号视图**建模，多 cookie 同表并发未覆盖；本波不关闭 DG-5，不勾选阶段 7
任何条件。

## 基线与输入

- 源码基线：`c8fde72`（`docs(architecture): record Redox service and driver lessons`），
  工作树在 `lean/` 下无其它在途改动。
- 工具链：`leanprover/lean4:v4.35.0`（`lean/lean-toolchain`）。
- 上位契约：[DG-5-2d-3f 确认水位持久化、原子段切换与崩溃窗口](../specs/2026-12-05-dg5-wal-ack-switch.md)、
  [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)。
- host 实现（只读对照，未修改）：`prima-runtime/src/recovery/switch.rs`
  （`read_control`/`choose_active`/`next_bank`/`compact_and_publish`/`attach_active`）、
  `prima-runtime/src/recovery/requests.rs`（`record_ack`/`restore`/`watermark`/
  `acknowledge`/`open`/`attach`）。
- 前序模型：[DG-5 WAL Lean 模型报告](2026-12-05-lean-wal-recovery.md)（波次1/波次2）、
  [`lean/README.md`](../../../lean/README.md)。
- 本切片 owned 文件：`lean/Formal/RecoveryWAL.lean`、`lean/Checks/RecoveryWAL.lean`、
  `lean/README.md`。未修改 Rust、xtask、kernel、默认镜像或 catalog。

## 实现内容

### 双 bank 控制块（38 条）

- `Bank {active, previous, generation}` 与 `Bank.shape`（`previous ≠ active`、
  `generation ≠ 0`，对应 host `write_bank` 的拒绝条件）。
- `BankBytes`（`zero`/`valid`/`corrupt`）区分“从未写入”“可读已提交”“非零但不可读”，
  使 `readControl` 能复现 host 用 `all_zero` 区分 `Empty` 与 `Torn` 的判定。
- `readControl`：最新有效银行胜出；两银行均不可读时全零为 `empty`、非零为 `torn`；
  两个有效银行代次相等为 `torn`。
- `chooseActive`：有效 → 活动槽；`empty` → 回退槽；`torn` → `none`。
  `chooseActive_torn_never_fallback` 证明撕裂绝不解析为回退槽（回退会复活已确认身份）。
- `nextBank`/`publishBanks`：全零写银行 0 且 `previous = active ^ 1`；已有有效银行
  要求**代次严格递增**（否则拒绝，对应 `BadSequence`）并写**另一个**银行，使最新提交
  在新银行写完前仍然存活；`torn` 拒绝发布。
- `publishSegment`：目标段先重扫校验，失败则不发布控制块；
  `publishSegment_requires_rescan` 证明任何成功发布都以重扫通过为前提。
- `attachBanks`：`torn` → `none`（fail-closed），不回退旧段。

### 恢复时水位一致性（10 条）

- `Entry.settled`：`done`/`unknown` 为已结算，`admitted`/`effected` 为未结算。
- `reclaimOk`：水位内不得存在未结算请求。`reclaimOk_false_of_unsettled` 与
  `reclaimOk_forbids_unsettled` 给出双向刻画。
- `restoreChecked`：扫描失败或一致性检查失败一律 `none`。
  `restoreChecked_none_of_unsettled` 钉住“确认先于结算落段 ⇒ 整体失败”，
  `restoreChecked_never_retires_unsettled` 给出对任意日志成立的安全结论，
  `restoreChecked_agrees_with_restoreView` 说明日志自洽时与波次2 视图一致。

### 续发水位（6 条）

`maxSeq` 取表中最高序号，`resumeWatermark t ack = max (maxSeq t + 1) (max ack 1)`。
证明：不低于确认水位、不低于 1、不低于 `maxSeq + 1`、已受理序号恒低于水位
（客户端从水位续发不会复用活跃身份）、随确认水位单调。

### 确认原子性（11 条）

- `reclaimTable` 物理移除水位以下表项，`lookup_reclaimTable_below/above` 给出投影。
- `ackPrecheck`：cookie 非 0、水位单调、水位内全部已结算（**不部分回收**）。
- `acknowledge`：预检 → 追加 `Ack` 记录 → 更新内存水位并回收。
  `acknowledge_precheck_failure`（预检拒绝不落段）、`acknowledge_append_failure`
  （追加失败不改内存、不回收）、`acknowledge_success`、`acknowledge_retires_below`、
  `acknowledge_durable_matches_memory`（内存水位与持久记录一致；崩溃在追加与内存
  更新之间时重开得到更高水位，属安全方向）。

### 水位表上限与 `open` 代次（18 条）

- `AckSlots`/`findCookie`/`slotValue`/`setSlot`/`recordAck`：`record_ack` 的 0 值与
  回退均视为损坏，新 cookie 需空槽，无空槽即 `TableFull`。
  `recordAck_length` 证明成功不增长度（16 槽上限由初始长度保持），
  `recordAck_table_full` 钉住满表拒绝第 17 个 cookie。
- `publishEpoch requested previous = max requested (previous + 1)`：证明严格大于
  `previous`、不小于请求值、绝不复用已发布代次、连续两次 `open` 严格递增。
- `openLog`/`attachLog`：`open` 追加 `Instance` 并发布新代次，`attach` 不追加、
  不发布；`openLog_keeps_ack` 证明重开保留已确认水位。

## 命令与结果

本会话 shell PATH 未包含 `~/.elan/bin`，实际命令使用 `export PATH="$HOME/.elan/bin:$PATH"`；
工具链由 `elan run leanprover/lean4:v4.35.0` 固定。沙箱线程配额下 `lean` 默认并行
会触发 `failed to create thread`，因此单文件检查与审计使用 `-j 1`；`lake build`
按默认配置运行。

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `cd lean && elan run leanprover/lean4:v4.35.0 lake build`（改动前基线） | 是 | `Build completed successfully (26 jobs)`，exit 0 | 改动前基线 |
| `elan run leanprover/lean4:v4.35.0 lean -j 1 Formal/RecoveryWAL.lean`（迭代） | 是 | 最终无错误、无警告（`warningAsError=true`），exit 0 | 波次3 模块 |
| `cd lean && elan run leanprover/lean4:v4.35.0 lake build`（改动后） | 是 | `Build completed successfully (26 jobs)`，exit 0 | Lean 模型全量 |
| `elan run leanprover/lean4:v4.35.0 lake env lean -j 1 Checks/RecoveryWAL.lean` | 是 | 191 条 `#print axioms` + 全部 `#eval` 锚，exit 0 | 公理/可执行锚 |

公理依赖（191 条）：

```text
18 条：无公理
131 条：[propext]
42 条：[propext, Quot.sound]
0 条：Classical.choice / sorryAx / native 求值
```

可执行锚（节选，`Checks/RecoveryWAL.lean`）：

```text
readControl {first := .valid commitOne, second := .corrupt}
  → ControlRead.valid {active := Slot.one, previous := Slot.zero, generation := 1}
chooseActive {first := .valid commitOne, second := .corrupt} fallbackSlot
  → some Slot.one          -- 退回上一已提交银行，不是槽 0
chooseActive {first := .corrupt, second := .corrupt} fallbackSlot
  → none                   -- fail-closed
publishBanks {commitOne, commitTwo} Slot.one 2
  → none                   -- 代次未严格递增，拒绝发布
reclaimOk (rebuild unsettledLog) 3 → false
reclaimOk (rebuild settledLog) 3   → true
(restoreChecked unsettledLog 5).isSome → false   -- 未结算在水位内：Corrupt
(restoreView unsettledLog 5).map ... → some (3, notFound)  -- 波次2 偏差对照
(acknowledge settledLog ... true).map ... → some (5, 3, 0)  -- 追加一条、水位 3、表清空
(acknowledge unsettledLog ... true).isSome → false        -- 预检拒绝，不落段
(acknowledge settledLog ... false).isSome → false         -- 追加失败，不改内存
recordAck fullSlots 99 1 → none                           -- 16 槽满，TableFull
publishEpoch 1 5 → 6 ；publishEpoch 9 5 → 9
```

## 边界与未覆盖

- **模型证据，非精化证明**。不绑定 `PWSW`/`PWLR` 字节布局、magic/version/CRC、
  扇区原子写、`fsync`/持久化顺序、真实掉电或重复崩溃矩阵；`BankBytes.corrupt`
  把 magic/version/CRC/形状错误合并为单一不可读状态，未区分失败原因。
- **请求表仍是单一 cookie 的序号视图**。host 表键为 `(client_cookie, client_seq)`，
  多 cookie 同表并发、按 cookie 的水位投影与回收、跨 cookie 的 16 项请求表上限
  均未建模；`recordAck` 的 16 槽上限只覆盖水位表，不覆盖 `MAX_TRACKED_REQUESTS`。
- **确认路径不建模段容量**。`acknowledge` 的 `appendOk` 是调用方前置，未建模
  `Wal(Full)` 的真实触发、压实触发与跟踪记录裁剪。
- **恢复一致性检查的粒度**。`restoreChecked` 在单 cookie 视图上检查；host 的
  `acknowledged_next` 对 cookie 0 与未确认 cookie 返回 1，本波以 `max ack 1`
  在续发水位侧表达该下界，`AckTable` 内部仍以 0 表示“未确认”。
- **不覆盖**：`Instance` 段头原地更新、`open` 的 u32 溢出（host `checked_add`
  返回 `BadHeader`）、尾部坏记录丢弃与中部 fail-closed 的区分、服务实际接线、
  跨进程重启与整机断电。
- 本波不关闭 DG-5，不勾选 7-G 或阶段 7 任何条件；未修改 Rust 实现，
  未提交（提交由 team lead 串行处理）。
