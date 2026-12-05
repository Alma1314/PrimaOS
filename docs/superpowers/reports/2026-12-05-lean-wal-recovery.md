---
id: report-lean-wal-recovery
kind: report
authority: scoped-model-evidence
status: validated-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-5 WAL 顺序与崩溃点的最小 Lean 模型

## 结论与范围

新增 `lean/Formal/RecoveryWAL.lean`：把 DG-5-1 的持久日志前缀、append-only
顺序、受理/副作用/结果/回复/确认崩溃点、重放去重、`Unknown`、实例 epoch 与副作用
对象纳入最小参考模型。固定工具链 `leanprover/lean4:v4.35.0` 在基线 `8168ce4` 的隔离
副本上加本切片 overlay 后 `lake build` 退出 0（26 jobs）；66 条定理的公理审计只有
`propext`、`Quot.sound` 或无公理，**无 `Classical.choice`、`sorryAx` 或 native
求值依赖**。

这是模型证据，不是 WAL/持久化实现、Rust 源码细化或 7-G 签署。本片**不绑定** WAL
字节格式、CRC、`fsync`/持久化顺序、真实掉电、段切换或并发客户端；不关闭 DG-5，
不勾选阶段 7 任何条件。

> 2026-12-05 波次2 扩展（`KIND_ACK` 持久水位、压实视图、`PWSW` 两槽切换）见文末；
> 定理总数由 66 增至 108，新增证据、限制与 refinement 缺口清单在那里登记。

## 基线与输入

- 源码基线：`8168ce4`（`docs: 登记 DG-3/DG-5 形式化与 G6 工具证据`）。
- 工具链：`leanprover/lean4:v4.35.0`（`lean/lean-toolchain`）。
- 上位契约：[DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md) 的
  DG-5-1 记录格式/重启恢复算法/确认回收，[请求表重建报告](2026-12-04-dg5-request-table.md)，
  [阶段 7 范围与 G7](../specs/2026-10-31-stage7-scope-decisions.md#71-必须证明的关键性质)。
- 前序模型：[RecoveryDedup 报告](2026-12-05-lean-recovery-dedup.md)、
  [`lean/README.md`](../../../lean/README.md)。
- 本切片 owned 文件：`lean/Formal/RecoveryWAL.lean`（新建）、`lean/Formal.lean`、
  `lean/README.md`。未修改 Rust、xtask、阶段跟踪或 catalog。

## 实现内容

- `Record {epoch,id,kind}` / `Log`：`Kind` 为 `launch`/`admit`/`effect`/`result`，
  对应 DG-5-1 的 `Instance`/`Admit`/`Effect`/`Result`。载荷（op、arg_hash、status、
  value、effect bytes）抽象为 `Nat`；`seq u64` 不在结构里，列表位置即段内顺序。
- `append` 只在尾部增长；`durablePrefix log n = log.take n` 表示崩溃后保留的前缀。
  `append_prefix`/`append_getLast`/`append_length`/`durablePrefix_append` 钉住前缀
  与尾部位置。
- 请求表 `Entry`：`admitted`（有 Admit、无 Effect）、`effected`（有 Effect、无
  Result）、监督者 `unknown`、`done`。`stepTable` 把一条记录投影到表：
  重复 Admit 不新增、首个 Effect 才提升、重复 Effect/Result 不改表、已完成不被覆盖。
  `rebuild` 从日志重建，`replayTable` 在已恢复表上重放后缀。
- `query`：缺失 → `notFound`，`admitted` → `inProgress`，`effected`/`unknown` →
  `unknown`，`done` → `complete(status,value)`。因此“副作用已发生、结果未记录”
  在查询上即 `Unknown`，与 DG-5 出口一致。
- 副作用对象：函数账本 `Effects = Nat → Option Nat`，键为 `ClientRequestId`。
  `applyEffect` 为 first-write-wins；重复 id 不产生第二条副作用。
  `effectsOf` 从日志折叠出账本，`replayEffects` 在既有账本上重放。
- epoch：`lastEpoch`/`nextEpoch` 从日志取最大实例代次并加一；`startInstance` 追加
  `launch` 记录。证明新 epoch 严格大于历史所有记录。
- 确认水位：`AckTable = Nat → Nat`（cookie → watermark）。`raiseAck` 拒绝低于当前
  水位的值；`raiseAcks` 为确认序列。`confirm` 不追加日志记录，`recoverAck` 在恢复时
  清零，表示确认只在服务内存、客户端须重连确认。
- 崩溃点：`CrashPoint.preAdmit/postAdmit/postEffect/postResult/postReply/postConfirm`
  对应 DG-5 注入矩阵的受理、执行、结果、回复丢失、确认窗口；`crashPrefix` 给出每个
  窗口的持久前缀（固定 Admit op=1/arg_hash=7、Effect payload=42、Result
  status=0/value=9 的实例锚）。

66 条定理；主要结论按主题（完整名单见模块）：

- 顺序/前缀：`append_prefix`、`append_getLast`、`append_length`、
  `durablePrefix_length`、`durablePrefix_append`、`replayTable_append`、
  `rebuild_append`、`crash_prefix_recovery`。
- 去重/稳定性：`lookup_admitEntry_*`、`lookup_markEffected_*`、
  `lookup_markUnknown_*`、`lookup_markDone_*`、`stepTable_preserves_done`、
  `replayTable_preserves_done`。
- 查询一致性：`query_absent`、`query_admitted`、`query_effected`、
  `query_unknownEntry`、`query_done`、`done_query_epoch_agnostic`、
  `markUnknown_query`、`settle_query`、`query_stable_done`、六个
  `crash_*_query`。
- 副作用不重复：`applyEffect_keeps_existing`、`applyEffect_idempotent`、
  `applyEffect_preserves_some`、`effectsStep_preserves_some`、`effectsOf_append`、
  `replayEffects_append`、`effects_of_mem`、`effectsOf_allApplied`、
  `effectsOf_idempotent`、`crash_postEffect_effects`、
  `crash_postEffect_replay_no_duplicate`。
- epoch：`epoch_le_lastEpoch`、`nextEpoch_fresh`、`nextEpoch_gt`、
  `lastEpoch_append_eq`、`nextEpoch_append_ge`、`startInstance_epoch_strict`、
  `startInstance_fresh`。
- 确认水位：`raiseAck_success`、`raiseAck_nondec`、`raiseAcks_nondec`、
  `confirm_keeps_log`、`confirm_keeps_durable_prefix`、`recoverAck_zero`。

## 命令与结果

共享工作树在验证期间有其它成员在途改动。按 team lead 的隔离验证规则，下列结果来自
`git archive 8168ce4` 的独立副本，只叠加本切片三个文件；不声称整棵共享树通过。
本会话的 shell PATH 未包含 `~/.elan/bin`，因此实际命令使用绝对路径
`~/.elan/bin/elan`；工具链仍是 `leanprover/lean4:v4.35.0`。

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `mkdir -p /tmp/lean-wal-overlay && git archive 8168ce4 \| tar -x -C /tmp/lean-wal-overlay` + 复制 3 个 overlay 文件 | 是 | 隔离副本建立 | 基线/overlay |
| `cd /tmp/lean-wal-overlay/lean && ~/.elan/bin/elan run leanprover/lean4:v4.35.0 lake build` | 是 | `Build completed successfully (26 jobs)`，exit 0 | Lean 模型 |
| `~/.elan/bin/elan run leanprover/lean4:v4.35.0 lake env lean /tmp/lean-wal-audit.lean` | 是 | 66 条 `#print axioms` + 16 个 `#eval`，exit 0 | Lean 公理/可执行锚 |
| `cd lean && ~/.elan/bin/elan run leanprover/lean4:v4.35.0 lake build`（共享树子目录） | 是 | `Build completed successfully (26 jobs)`，exit 0 | 仅 `lean/` 子目录 |
| `python3 scripts/docs.py self-test` | 是 | `PASS docs self-test: Markdown, metadata, search, determinism, lifecycle, Git recovery, change guards`，exit 0 | 文档治理（未跑 `docs.py build`） |

Overlay 文件与 sha256（工作树内容）：

```text
aa29796d885183bed4944eeb214686e69983b6576a2c313cf23295a14ab413d6  lean/Formal/RecoveryWAL.lean
4c60696170c04d0e82ad62b8896ac60bb02fb262c5124c637b6376b4b0a3a4ce  lean/Formal.lean
cf441a226a6ff002781af67c6071b36291e93aebb5c5e97098cc1f4b8e2bda2a  lean/README.md
```

公理依赖（66 条）：

```text
6 条：无公理
50 条：[propext]
10 条：[propext, Quot.sound]
0 条：Classical.choice / sorryAx / native 求值
```

`#eval` 锚与观察：

```text
preAdmit → notFound
postAdmit → inProgress
postEffect → unknown
postResult/postReply/postConfirm → complete 0 9
effectsOf postEffect 1 → some 42
effectsOf (postEffect ++ postEffect) 1 → some 42（重放不重复）
effectsOf postEffect 2 → none
lastEpoch postResult → 3；nextEpoch → 4；startInstance 后 lastEpoch → 4
raiseAck 当前 2、目标 5 → some 5；当前 5、目标 2 → none
raiseAcks [(1,3),(1,7),(2,1)] → some (7,1)
raiseAcks [(1,7),(1,3)] → none（后置较低水位被拒绝）
```

波次1 时 `Checks/RecoveryWAL.lean` 不在 owned 范围，故当时公理审计使用仓库外临时文件
`/tmp/lean-wal-audit.lean`（由模块内 66 个 `theorem` 名生成）。波次2 起该审计已入库为
`lean/Checks/RecoveryWAL.lean`，覆盖 108 条定理；上表保留波次1 的实际命令记录。

## 失败、反例与限制

- 首版构建失败并已修复：`Kind.instance` 的构造子名与 Lean `instance` 关键字冲突，
  改为 `Kind.launch`；`lookup_admitEntry_other` 在 `cases` 后不需要再 `rw`；
  `mark*_other` 的 `subst` 分支需对 `Entry` 再分情况；`replayEffects_of_allApplied`
  需要把 `effectsStep e r` 与 `e` 的账本假设对齐。最终构建通过。
- **不是精化证明**：模型是日志/表/账本的参考语义，未与
  `prima-runtime/src/recovery` 的 Rust 字段和操作做逐步模拟关系证明。
- **不绑定字节与持久化顺序**：没有 `PWLG`/`PWLR` 头、CRC32C、尾部坏记录丢弃、
  中部 fail-closed、`fsync`/FUA、段头更新、段切换或整机断电模型。
- **不建模并发**：单服务、单客户端顺序；无并发写者、多客户端、多组件同时崩溃、
  恢复中再次崩溃或撤销并发。
- **请求表限制**：没有真实 `RequestLog` 容量、`Conflict` 参数比较、结果页借用、
  保留窗口、`Retired`、回收/压实或多批查询。
- **副作用限制**：函数账本只说明每个 `ClientRequestId` 至多一个抽象值；没有真实
  Store/FileObject 身份、按 fd 操作、部分写入、Applied/NotApplied 对账或外部对端。
- **epoch 限制**：只证明数值严格递增；没有 u32 耗尽 fail-closed、管理器发布、
  持久段所有权或监督者。
- **确认限制**：`confirm` 只是“不写日志”的占位；没有 `ASYNC_CONFIRM` 线协议校验、
  活跃会话/生成位检查、表项回收或重连确认的真实接线。
- 未运行 `cargo test`/`cargo xtask lint`/QEMU/`docs.py build`；这些不是本切片证据，
  由 lead 的串行集成执行。`docs.py self-test` 另行运行并登记于下。

## 阶段/profile 影响

不改变阶段 7 九轨、DG-5 关闭状态、profile 或兼容台账。为 G7“恢复请求去重及状态
一致性”补充了持久前缀/崩溃点/epoch/副作用对象的有界参考模型；进程重启、监督者、
WAL 字节持久化与实现映照仍开放。7-G 不勾选。

## 后继关系

- 模型入口：[`lean/README.md`](../../../lean/README.md) 的
  `Formal.RecoveryWAL` 节（字段/操作映照与省略）。
- 同批 `recovery-wal` 的 Rust host 实现是独立实现证据；本模型未修改其文件，也不据
  其通过反推精化证明。
- 后继应补：与 `prima-runtime/recovery` 的字段/操作逐步映照、段切换与崩溃安全
  提交点、真实 `ASYNC_CONFIRM`/`QUERY` 语义、并发与监督者故障矩阵；
  `Checks/RecoveryWAL.lean` 已在波次2 入库。
- 相关：[DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [请求表重建报告](2026-12-04-dg5-request-table.md)、
  [前序 Lean 去重报告](2026-12-05-lean-recovery-dedup.md)。

## 波次2扩展：`KIND_ACK`、压实视图与 `PWSW` 两槽切换（2026-12-05）

### 结论与范围

在既有 `Formal.RecoveryWAL` 上增加本波 [DG-5-2d-3f 契约](../specs/2026-12-05-dg5-wal-ack-switch.md)
的机制：`KIND_ACK` 持久确认水位、压实后旧 id `Retired`/`NotFound`、`PWSW` 两槽
控制块的发布/attach/撕裂前缀。新增 42 条定理，总数 108；固定工具链在基线
`8168ce4` 的隔离副本上 `lake build` exit 0（26 jobs），公理审计 exit 0。
仍不绑定 Rust 字节/CRC/fsync、不接线服务、不覆盖跨进程重启或整机断电；DG-5 不
关闭、7-G 不勾选。

### 新增模型

- `Kind.ack cookie nextSeq` / `ackRecord`：对应 `KIND_ACK=5`；`applyAck` 拒绝
  0 cookie、0 水位与回退水位（fail-closed 语义），`scanAcks` 按日志顺序折叠。
  `scanAcks_append_ack_success` 证明追加 Ack 后目标 cookie 水位等于新值，且所有
  cookie 水位不减。
- `recoverAcks .open/.attach`：两者共用 `scanAcks`；`open_preserves_ack`/
  `attach_preserves_ack`/`recoverAcks_watermark` 证明重开/attach 保留水位。
- `reclaimView` / `viewQuery` / `restoreView`：`seq < watermark` 的请求在视图中
  `NotFound`；`AdmitResult.retired`/`admitView` 证明已确认旧 id 再受理返回
  `Retired` 且视图不变，不会成为新的 `pending`。
- `compactTarget` / `compactTarget_preserves_ack` / `compactTarget_retired`：
  压实目标携带 Ack 水位；目标重开后旧 seq 查询 `NotFound`、再受理 `Retired`。
  `rebuild_append_ack`/`effectsOf_append_ack` 证明 Ack 不改变请求表与副作用账本。
- `Slot` / `ControlBlock` / `SwitchState` / `staged` / `commitControl` /
  `tornBlock` / `publish` / `chooseSlot` / `attach`：两段槽、控制块发布、撕裂退回。
  `attach_published` 选择新目标段；`attach_staged_old` 证明发布前仍用旧段；
  `attach_torn` 证明撕裂控制块退回 slot 0；`attach_valid_missing` 证明有效控制块
  但目标段不存在时 `attach = none`（fail-closed，不回退）；`publish_keeps_old_slot`
  证明旧段保留。
- `SwitchCrash` 四前缀（发布前/写入目标后/控制块撕裂/发布后）：
  `switchCrash_afterStage_attach`、`switchCrash_torn_attach`、
  `switchCrash_published_attach` 分别钉住活动段；`switchCrash_retired` 证明在两种
  可能的活动段（旧段/压实目标）上，低于旧确认水位的 id 仍 `NotFound`/`Retired`，
  即切换崩溃前缀不把旧已确认身份复活为 `New`。

### 命令与结果

按 team lead 的隔离验证规则，证据来自 `git archive 8168ce4` 的独立副本，仅叠加
本切片三个文件；不声称整棵共享树通过。

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `mkdir -p /tmp/lean-wal-overlay3 && git archive 8168ce4 \| tar -x -C /tmp/lean-wal-overlay3` + 4 个 overlay | 是 | 隔离副本建立 | 基线/overlay |
| `cd /tmp/lean-wal-overlay3/lean && ~/.elan/bin/elan run leanprover/lean4:v4.35.0 lake build` | 是 | `Build completed successfully (26 jobs)`，exit 0 | Lean 模型 |
| `~/.elan/bin/elan run leanprover/lean4:v4.35.0 lake env lean Checks/RecoveryWAL.lean` | 是 | 108 条 `#print axioms` + 20 个 `#eval`，exit 0 | Lean 公理/可执行锚 |
| `python3 scripts/docs.py self-test` | 是 | PASS，exit 0 | 文档治理（未跑 `docs.py build`） |

按 lead 的冻结集成窗口约定，本片**未运行** QEMU、`cargo xtask`、Cargo workspace、
lint 或 `docs.py build`；这些由 lead 串行执行。本片未 commit。

Overlay 文件与 sha256（波次2 完成时工作树内容）：

```text
451764bb4c166cd7a96a55a16629c3509f23fc2dd0ea4c7427151c0b2540c14d  lean/Formal/RecoveryWAL.lean
4c60696170c04d0e82ad62b8896ac60bb02fb262c5124c637b6376b4b0a3a4ce  lean/Formal.lean
264c031ba0b1772b45228c8fd8c66493e0d4e526452b40dec6775af039f06d98  lean/README.md
52231be679e6ec3f25332b61a3862c306305ab2ed6875a87d5e9276337b639c6  lean/Checks/RecoveryWAL.lean
```

公理依赖（108 条）：

```text
10 条：无公理
81 条：[propext]
17 条：[propext, Quot.sound]
0 条：Classical.choice / sorryAx / native 求值
```

`#eval` 锚（节选，均符合预期）：

```text
scanAcks ackLog 在 cookie 5 → some 3
追加回退 Ack(5,2) → none（fail-closed）
追加 Ack(6,1) → some (5→3, 6→1)
restoreView ackLog 5：watermark=3，seq=2 查询 notFound，再受理 retired
restoreView ackLog 5：seq=9 受理 accepted，查询 notFound（表中无此项）
compacted（Ack 5→3）：watermark=3，seq=2 查询 notFound，再受理 retired
attach：发布前/写入目标后/控制块撕裂 → 旧段；发布后 → 压实目标；有效控制块但
  目标槽为空 → none
effectsOf ackLog 2 → some 42；effectsOf (ackLog ++ ackLog) 2 → some 42
```

### 失败与限制

- 首版构建把 `Kind.ack` 加入后需要补齐所有 `kind` 分支的穷尽匹配；压实目标的
  水位改写曾漏用 `hrvwm` 变量，已修复。最终构建通过。
- **目标段重扫与撕裂尾部是抽象前置**：`publish` 接受“已写完整并重扫通过”的
  `seg`；模型不表达真实目标段尾部撕裂检测、重扫失败或扇区原子性。
- **`PWSW` 仅抽象字段**：没有 16 B 布局、magic/version/checksum、CRC32C、真实
  两槽字节或控制块半写；`generation` 只是字段，未证明发布预算/回绕。
- **单 cookie 投影**：`restoreView`/`admitView` 按一个 cookie 的序号视图建模；
  真实表键是 `(cookie, seq)`，多 cookie 同表、16 槽上限与并发未覆盖。
- **不物理删除**：`reclaimView`/`compactTarget` 是查询/日志语义视图；不建模真实
  记录裁剪、结果页借用、段容量 `Full`、旧段清理与保留期限。
- **不接线服务**：没有 `ASYNC_CONFIRM`/`QUERY` 线协议校验、活跃会话检查、自动
  压实触发、跨进程重启或整机断电；`confirm` 仍是内存占位。
- **“旧授权不复活”范围**：只证明旧 `ClientRequestId` 的 `Retired`/`NotFound`
  与切换路径不回落；不建模 Gate/会话/能力授权本身。

### Refinement 缺口清单（未证明项）

1. `Kind.ack` ↔ Rust `WalPayload::Ack` 的字节编码/解析、CRC、version 与未知 kind
   fail-closed。
2. `scanAcks` ↔ `RequestLog::restore` 的 Ack 合并、16 槽上限、回退/0 值损坏
   fail-closed、以及扫描顺序。
3. `reclaimView` ↔ 真实表项回收、结果页借用、`Retired` 出口与
   `watermark = max(表内最大序号+1, acknowledged)` 的精确关系。
4. `compactTarget` ↔ `compact_into` 的跟踪记录过滤、目标容量失败、源/目标串行
   与段字节布局。
5. `Slot`/`ControlBlock`/`attach` ↔ `SwitchControl::read_control/choose_active/
   attach_active` 的真实 16 B 控制块、校验、槽位字节与 generation。
6. `publish` ↔ `compact_and_publish` 的目标重扫、撕裂尾部拒绝、控制块写入顺序
   与失败保持旧值。
7. Lean `Log` 与 Rust `WalWriter` 字节状态之间没有模拟关系；服务接线、并发、
   跨进程重启与断电持久化均未证明。

### 阶段/profile 影响与后继

不改变阶段 7 九轨、DG-5 关闭状态、profile 或兼容台账；7-G 不勾选。后继应补
上述 refinement 缺口、真实 `ASYNC_CONFIRM`/`QUERY` 接线与段切换 QEMU/断电注入
（由 lead 串行执行）。`Checks/RecoveryWAL.lean` 已入库并覆盖全部 108 条。

相关：[DG-5-2d-3f 契约](../specs/2026-12-05-dg5-wal-ack-switch.md)、
[host 崩溃窗口报告](2026-12-05-dg5-wal-ack-crash-window.md)、
[`lean/README.md`](../../../lean/README.md)。
