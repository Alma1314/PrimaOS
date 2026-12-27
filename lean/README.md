---
id: lean-model-mapping
kind: reference
authority: model-mapping
status: maintained
lifecycle: current
updated: 2026-12-27
---

# 形式化模型与内核映照（Lean）

2026-11-27 映照纠偏：`Formal.Revoke.revoked` 使全部后代失效但保留消息/Namespace
位置，内核 `retire_capability` 则删除位置并退休槽位；两者没有容器生命周期等价性证明。
`ISSUE-REVOKE-CONTAINER-001` 与[复核报告](../archive/reports/2026-11-27-architecture-isa-re-review.md)
登记该具体偏差。以下 Revoke 定理仍只证明其参考模型，不把已有构建通过升级为内核修复证据。

> 证据边界：本切片（BLK-001）以 **MODEL-TEST** 支撑 bootstrap / exc_resume / derive 的可执行状态模型，
> 并以 **REFINEMENT-DESIGN**（独立 Lean 证明通道）支撑 §4.2 **能力派生树（CDT）不变量**的保持性。
> **不宣称** `REFINEMENT-PROOF`（内核 C 级细化）、`KERNEL-TRACE`、`COMPAT-TEST`、机器证明，或真实硬件保证。
> 2026-10-31 的独立 `refinement/` 包新增两个生产 Rust 方法到单槽模型的条件性源码细化证明，范围见文末；它不改变以上 CDT/整内核边界。
> 2026-11-25 的 `Formal.Tlb` 切片把 cosir `tlb_refine` 的最小参考语义纳入模型（每 Task 缓存、命中/未命中、显式失效与新鲜性），抽象边界见文末；它不改变 CDT/句柄边界，也不构成 SMP、TLB shootdown 或四级页表证明。
> 2026-11-25 的 `Formal.Memseg` 切片把 cosir `memseg_refine` 的最小参考语义纳入模型（双视图一致、权限收窄、帧 owner 转移与失败原子性），抽象边界见文末；它不构成四级树、多页原子映射或 W6 全量扫描证明。
> 2026-11-25 的 `Formal.Cow` 切片把 cosir `cow_refine` 的最小参考语义纳入模型（COW 建立、写故障、私有化、单运行任务与销毁），抽象边界见文末；它不构成 capability 授权、异常源/恢复帧或 TLB 失效证明。
> 2026-11-25 的 `Formal.Revoke` 切片把 Prima OS §6.2 撤销域（Bootstrap 宿主）的最小参考语义纳入模型（子树失效、HeldBy 删除、无关域不变、原子与幂等），抽象边界见文末。撤销判定现为**可执行**有界 `Bool` 链遍历（`descB`，燃料 `c + 1`），不再依赖经典可判定性；仍不构成 7-D 或 Rust 细化证明。
> 2026-11-25 的 `Formal.Drop` 切片把 COSIR §4.5 `cap_drop` 的规范层语义纳入可执行模型（单位置删除、不传播、记录保留、structural 保护），与 `Formal.Revoke` 正交，见文末。
> 2026-11-25 的 `Formal.Move` 切片把 COSIR §4.6 的位置变化纳入可执行模型（转移表、单位置原子更新、原位置/新位置与直投 `MsgId` 记录、删除到 `None`、跨节点不移动、W3 表示层唯一），抽象边界与 W4 容器侧缺口见文末。
> 2026-11-25 的 `Formal.Container` 切片把 COSIR W4 的容器双向一致纳入可执行模型（`HeldBy` 的 Task 活动性、`InMessage` ↔ 消息 caps、`InNamespace` ↔ Namespace entries），并证明 send/recv/bind/unbind 的原子耦合更新保持 W3+W4；函数式容器表示使“列表无重复/路径唯一”由构造满足，见文末。
> 2026-11-25 的 `Formal.Subscription` 切片把 §12.4/W15 订阅生命周期纳入模型（订阅表、usable `ExcSubscribe` 见证、subscribe/unsubscribe、失去最后授权 Cap 时的原子终止与源销毁）；既有关系步骤与可执行函数通过桥接定理对齐，并带 `#eval` 锚，见文末。
> 2026-11-25 的 `Formal.Audit` 切片把 §13.1/W13 审计日志核心纳入模型（信封、追加式日志、由位置推导的严格递增 EventId、位置历史、created_at、对象创建事件与受审计操作），其后的 `audit` 查询由 `Formal.AuditQuery` 最小建模（`WellFormed` 下父链燃料完备性已证），事件载荷完整性仍不覆盖，见文末。
> 本文是 Lean 模型与 cosir host / 内核句柄模型之间的**唯一权威映照契约**。新增内核句柄模型是独立命名空间，不扩充下述 CDT `State`，也不将模型证明提升为 Rust 内核的细化证明。

## 模块与入口

- `Formal.State`（`Formal/State.lean`）：`Object`/`Capability`（含 §4.2 派生树字段 `parent`）/`State`/`capDerive`/`WellFormed`（**能力派生树不变量**，非恒真）/`initTaskId = 1`。
- `Formal.Bootstrap`（`Formal/Bootstrap.lean`）：`alpha`/`emptyState`/`bootedState`/`bootstrap` + 8 条定理（其中 `bootedState_wellformed` 为**非平凡**证明）。
- `Formal.ExcResume`（`Formal/ExcResume.lean`）：`excResume` + 5 条定理（含**非平凡** `exc_resume_preserves_wellformed`）。
- `Formal.Derive`（`Formal/Derive.lean`）：§4.4 `cap_derive` 对应物 `derive` + `derive_preserves_wellformed`（**非平凡**）+ `no_self_parent`（CDT 无自环）+ 5 条 `native_decide` 可执行锚。
- `Formal.Forest`（`Formal/Forest.lean`）：`parentOf`/`ancestry` + **`ancestry_lt`（森林性/无环：父链 `k ≥ 1` 步严格递减，§4.2 头号结论）**（**非平凡**）+ `ancestry_no_cycle` + 3 条 `native_decide` 可执行锚。
- `Formal.KernelHandle`（`Formal/KernelHandle.lean`）：有界 generation、槽分配/释放、退役、任意迁移序列中的旧句柄不复活（见下节）。
- `Formal.KernelHandleTable`（`Formal/KernelHandleTable.lean`）：有限槽表操作的逐槽投影、良构保持、跨槽隔离和整表任意序列无复活（2026-10-31 增量，见下节）。
- `Formal.Tlb`（`Formal/Tlb.lean`）：每 Task TLB 缓存、页表命中/未命中、单地址失效、全量刷新、任务移除，以及显式失效后的陈旧性边界与新鲜性保持（2026-11-25 增量，见下节）。
- `Formal.Memseg`（`Formal/Memseg.lean`）：每 Task 页表/视图双视图、W6 帧 owner 划分、map/unmap/create/destroy/destroyTask/spawn 的守卫与成功状态，以及失败原子性（2026-11-25 增量，见下节）。
- `Formal.Cow`（`Formal/Cow.lean`）：COW 对的建立/写故障/私有化、单运行任务、让出/调度与销毁，以及组合不变量 `RunningOk`/`FaultedOk`/`CowPairOk`（2026-11-25 增量，见下节）。
- `Formal.Revoke`（`Formal/Revoke.lean`）：选择性撤销的子树失效、HeldBy 位置删除、非 HeldBy 保留、无关域不变、原子守卫与幂等（2026-11-25 增量，见下节）。
- `Formal.Drop`（`Formal/Drop.lean`）：`cap_drop` 的单位置删除、不传播到派生子项、记录与 CDT 保持、structural 守卫与幂等（2026-11-25 增量，见下节）。
- `Formal.Move`（`Formal/Move.lean`）：§4.6 位置迁移表、原子 `applyMove`、原/新位置与直投 `MsgId` 事件、删除到 `None`、跨节点不移动、W3 表示层唯一位置（2026-11-25 增量，见下节）。
- `Formal.Container`（`Formal/Container.lean`）：W4 的 Task/Message/Namespace 容器与 `locations` 双向一致、W3+W4 组合不变量 `WorldOk`、四个耦合原子操作（send/recv/bind/unbind）的保持性与空世界锚（2026-11-25 增量，见下节）。
- `Formal.Subscription`（`Formal/Subscription.lean`）：§12.4/W15 订阅表与 usable `ExcSubscribe` 见证、subscribe/unsubscribe、drop/send 失去最后授权 Cap 的原子终止、源销毁，以及 W15 保持；可执行函数与关系步骤桥接（2026-11-25 增量，见下节）。
- `Formal.Audit`（`Formal/Audit.lean`）：§13.1 事件信封与追加式日志、W13 严格递增 ID、Capability 位置历史、`created_at`、Task 状态与对象创建事件，以及受审计 move/drop/mint 的一步原子追加（2026-11-25 增量，见下节）。
- `Formal.AuditQuery`（`Formal/AuditQuery.lean`）：§13.2 `audit(cap)` 参数化查询——父链（root→cap）、created_at 列表、位置历史、目标对象事件、`InvalidCap`/`NotHeld` 错误语义，以及 `WellFormed` 下的父链燃料完备性（2026-11-25 增量，见下节）。
- `Formal.Quota`（`Formal/Quota.lean`）：DG-3 配额计数的双域参考模型——准入、释放、域间转移与全局计数守恒（2026-12-05 增量，见文末）。
- `Formal.QuotaPool`（`Formal/QuotaPool.lean`）：任意域数的准入/释放与全局计数守恒；`globalUsed = total used` 作为不变量维护（2026-12-05 增量，见文末）。
- `Formal.RecoveryDedup`（`Formal/RecoveryDedup.lean`）：DG-5 请求表的 pending/done 生命周期、重复 begin/complete 拒绝与已完成日志重放空操作（2026-12-05 增量，见文末）。
- `Formal.RecoveryUnknown`（`Formal/RecoveryUnknown.lean`）：DG-5 的 `Unknown` 状态、只允许 unknown → done 的结算，以及查询映射（2026-12-05 增量，见文末）。
- `Formal.Supervisor`（`Formal/Supervisor.lean`）：DG-5 监督者重启预算的可执行模型——截止期限、重启次数上限、epoch 耗尽与指数退避（2026-12-09 增量，见文末）。
- `Formal.SpaceQuota`（`Formal/SpaceQuota.lean`）：7-C 磁盘已分配空间配额的 reserve/commit/abort/free/reclaim 参考模型与列表演绎（2026-12-26 增量，见文末）。
- `Formal.AuditArchive`（`Formal/AuditArchive.lean`）：R1 P5 能力历史密封归档参考模型——活动历史/归档分离、全 Handle 查表、滚动摘要校验、失败原子性、活链祖先保留与审计不变；25 条定理，公理仅 `propext`/`Quot.sound`（2026-12-27 增量，见文末）。
- `Formal.DmaQuiesce`（`Formal/DmaQuiesce.lean`）：7-D/7-G DMA 停止确认、在途完成按 `(generation, request)` 校验、确认后同槽 `gen+1` 复用的最小模型（2026-12-26 增量，见文末）。
- `Formal.AuthoritySlot`（`Formal/AuthoritySlot.lean`）：R5 授权/派生/丢弃/撤销的槽位+代次实现模型——`(slot, generation)` 句柄、单调 `capId`、失败分类与失败原子性、槽位复用与 revoke 容器旧 token 拒绝；31 条定理，公理仅 `propext`/`Quot.sound`（2026-12-27 增量，见文末）。
- `Formal.RecoveryWAL`（`Formal/RecoveryWAL.lean`）：DG-5 的持久日志前缀、append-only 顺序、受理/结果/确认/回复崩溃点、重放去重、`Unknown`、epoch 与副作用对象（2026-12-05 增量，见文末）；波次2 增 `KIND_ACK` 持久水位、压实视图与 `PWSW` 切换；波次3 修正双 bank 控制块读取选择、恢复时水位一致性、续发水位与确认原子性；波次4–6 重构多 cookie 表键、恢复期 fail-closed/结算迁移与请求表槽物理布局；波次7 桥接确认槽表与函数式水位表并闭合 `u64`/`u32` 数值边界；波次8 建模字节级扫描分类（全零空闲区、尾部撕裂丢弃、中部 fail-closed）与 `WalWriter::open` 重开（尾部清零、下一序号、前缀保留）；波次9 更正 32 B 段头尺寸并加入 `parseHeader`/`openSegmentModel`（2026-12-09 增量，见文末）；波次10–45 补齐位级 CRC32C、记录编码器、`WalWriter::append`、后缀无关解析、双记录扫描、任意 N 条递增记录的扫描归纳、N 条记录后的任意尾部/逐记录拒绝、append→多记录扫描的状态级集成、连续 N 次追加的最终扫描、payload 级有效性消解、段头前缀下的规范状态、重开段桥接、连续追加拒绝路径、format 生命周期、超容量缓冲/format→追加→重开、段头实例代次更新、具体拒绝分支/重开序号计算、容量参数化追加/后缀保留、带后缀重开/容量感知 format 生命周期、容量感知拒绝路径/format 拒绝生命周期、容量内撕裂尾部重开、跨带后缀/撕裂尾的实例代次更新与容量感知拒绝后的重开/扫描与撕裂尾恢复稳定性/短尾剩余容量与撕裂尾上的重开-发布代次生命周期与校验和尾零区发布生命周期与请求表/确认水位精确恢复模型与记录字段精确解码/错误分类与实时请求 API 状态机及 open/create/attach 生命周期（2026-12-10/11/15/17 增量，见文末）。
- `Formal.lean`（入口）：`import` 上述模块，使 `lake build` 覆盖全部 `Formal.*`；含 `smokeState` 冒烟 `#eval`。

7-G 退出就绪映射（2026-12-18）见
[7-G 退出就绪评估](../docs/superpowers/reports/2026-12-18-stage7-g-exit-readiness.md)：
它把 `Formal.Quota/QuotaPool`、`Revoke`、`RecoveryWAL`、`RecoveryDedup`、
`RecoveryUnknown`、`Supervisor`、`Audit/AuditQuery` 与实现路径、QEMU/host 故障注入
和未覆盖项对齐；该评估不新增 Lean 定理，不改变证据等级，也不勾选 7-G。

## 构建与复现

`lean-toolchain` 固定 `leanprover/lean4:v4.36.0`；模型只用 Lean 自带库，无外部 Git package。Lake 对库模块启用 `autoImplicit=false` 与 `warningAsError=true`，拒绝未声明隐式变量与含警告的证明构建。已安装该版本后，模型构建本身不需要下载第三方依赖。在 `lean/` 运行：

```sh
elan run leanprover/lean4:v4.36.0 lake build
```

通常 elan shim 下 `lake build` 也会读取固定版本。若 PATH 直接指向其他版本的二进制，则使用上面的显式命令，不能只凭文件内容声称实际使用了固定版本。本次升级重新构建全部既有模块，移除旧版本弃用定理名，不改变 CDT 迁移定义。

`refinement/` 与主模型统一使用 `leanprover/lean4:v4.36.0`；Aeneas/Charon 与 mathlib4 锁定版本见 `refinement/toolchain.lock.json` 与 `refinement/lake-manifest.json`，其构建与审计由 `scripts/check_handle_refinement.py` 驱动。

## 内核句柄模型（独立于 CDT）

[设计](../docs/superpowers/specs/2026-10-24-kernel-handle-model-design.md)与[证据报告](../archive/reports/2026-10-24-kernel-handle-model-report.md)记录内核 generation 回绕、权限未知位及失败提交顺序的补强。`Formal.KernelHandle` 只证明其中的**单物理槽 generation 生命周期**，权限修复由 Rust 测试验证。

| Lean KernelHandle | Rust 内核 | 映照限制 |
|---|---|---|
| `Slot.generation : Nat` | `SlotEntry.generation : u32` | `WellFormed limit` 限定 ≤ limit；生产实例 limit=`maxGeneration=2^32-1`，0 为退役 |
| `Slot.inUse : Bool` | `SlotEntry.in_use : bool` | 单个固定物理槽；不建模整张表或最小槽选择 |
| `allocate` | `CapabilitySlotTable::alloc` / `reserve` 经 `slot_free` | 只分配 generation 非 0 且非活动的槽；Rust 另有索引/保留区间检查 |
| `release limit s handle` | `CapabilitySlotTable::free` / `Handle::next_generation` | 成功时 < limit 则加一，否则退役；无效/不活动/不匹配返回 none，Rust 返回 false 且不提交 |
| `check s generation` | `CapabilitySlotTable::check(handle) == Live` | 假定是同一合法非零槽索引，只表达 generation/活动条件，不区分 Free 与 Stale |
| `Step` / `Reachable` | 任意次分配、释放、无状态变化的失败/其他槽操作 | 模型不允许任意外部写表、重置或恢复旧快照；不是从 Rust 自动提取的状态机 |

一般性定理（均非 `native_decide`）：分配与释放保持 `WellFormed`；任意序列保持范围；退役为吸收状态；释放产生 `Invalidated`，该谓词对任意 `Reachable` 序列保持；`freed_handle_never_live` 得出释放后的旧 generation 永不 Live。六条 `native_decide` 锚只求值末两代、退役、重复释放和错误 generation。

本模型不复用 CDT CapId；内核的逻辑 `CapabilityRecord.cap_id` 与物理槽 generation 仍是两层编号。单槽模块不覆盖 encode/decode 的位运算证明、CapId/历史提交、权限位集、holder/location、对象存活、整表分配策略、并发、硬件或完整内核安全性。有限表组合证明见后继增量，最低槽/保留区间选择策略仍未证明。Rust 的末代/退役/全表耗尽/固定槽测试为映照实例，**不是自动双向差分或 Rust refinement proof**。下方原有“5 条实质证明”计数只属于 CDT 通道，不包含本模块。

## 证据边界

| 维度 | 本切片覆盖 | 不覆盖（后续切片） |
|---|---|---|
| 模型对象 | `bootstrap`（空态→booted 态）、`excResume`（授权检查）、`derive`（§4.4 能力派生） | 细化层模型（`tlb_refine`、`memseg_refine`、`cow_refine`）已有最小参考模型，见文末 |
| 证据等级 | `MODEL-TEST`（Lean `#eval`/`theorem` 参考 + cosir host 对拍）+ `REFINEMENT-DESIGN`（独立 Lean 证明通道：CDT 不变量保持性） | `REFINEMENT-PROOF`（内核 C 级细化）、`KERNEL-TRACE`、`COMPAT-TEST`、机器证明 |
| 目标 | 可执行状态迁移、**非平凡良构谓词（CDT 不变量）及其保持性**、失败原子性 | 真实硬件、CR3/PTE、TLB、多核、帧字节复制 |

## 映照契约（Lean ↔ cosir 逐字段）

| Lean（Formal 命名空间） | cosir Rust | 说明 |
|---|---|---|
| `State.booted : Bool` | `state::State.booted : bool` | POSIR bootstrap 标志 |
| `State.caps : Nat → Option Capability` | `state::State.capabilities : HashMap<CapId, Capability>` | 能力表：cap 部分函数 ↔ HashMap。空态两侧一致；**booted 态两侧亦一致**——均铸 §14 三条无父根 Capability（CapId 1/2/3） |
| `Capability.owner/obj/rights/active` | `state::Capability.owner/object/rights/active` | 字段形态对应（`rights` 两侧均为 32 位位掩码，位值一致） |
| `Capability.parent : Option Nat` | `state::Capability.parent : Option<CapId>` | §4.2 派生树的父 CapId（`none` = 铸造根），seL4 CDT 对应物。内核（`CapRecord.parent`，`arch/x86_64/kernel/src/bootstrap.rs` 的 `CapabilityRecord`、`derive_capability`/`CapabilityDerived`）、Lean、cosir（**2026-10-13 补入**）**三方一致**；cosir 侧由 `abstract_ops::well_formed`/`derive_capability` 表达，`lean_backtrace::cdt_parity_lean` 对拍 |
| `Object.segment/task/excSource/namespace` | `state::CapObject::Segment/Task/ExceptionSource/Namespace` | 对象引用和类型（名称差异） |
| `initTaskId = 1` | `abstract_ops::init_task_id() = 1` | init Task 恒定量 ID |
| （**不建模**，Lean `State` 无 `tasks` 字段） | `state::Task.root_ns_cap : CapId` | §5.2/§14 步骤 7 结构性根 Namespace Capability（W5）；Lean 侧只以三条根 Cap 的 `owner/obj` 隐含表示归属，**无该字段**（cosir-only） |
| （**不建模**，Lean 无 MachineState） | `machine::MachineState.image_frames`/`image_virtual_base` | §14 步骤 4 image 逐页 `vspace` 的投影输入；**cosir-only** |
| （**不建模**，Lean `State` 无 `audit`/`now`/`next_event`） | `state::AuditEvent{id,at,actor,kind}`、`state::Actor`、`state::State.now`/`next_event` | §13.1 事件信封与 §4 时间/序号、§6.1 `Actor`；**cosir-only**（Lean 不建模 Audit） |
| `Capability.parent`（Lean/cosir 均已建模） | `state::Capability.parent` | §4.2 根性（`parent = None`）**两侧均可表示**（`WellFormed`/`well_formed` 已用，`cdt_parity_lean` 对拍）；§4.6 位置迁移与 W3/W4 已由 `Formal.Move`/`Formal.Container` 建模（函数式容器），W13 的 `created_at → 铸造事件` 仍**不可表示**（cosir/Lean 共同边界未消） |
| `WellFormed : Prop` | `abstract_ops::well_formed` | **能力派生树不变量（非恒真）**：每条派生能力的 `parent < c`、父存在/活动/同对象（§4.2）。cosir 侧对应 `well_formed`（2026-10-13 补入），由 `cdt_parity_lean` 在 booted 态与派生后各断言一次 |

## 对拍机制

- **Lean 侧为参考语义**：模块中的 `theorem`（`by rfl`）与入口 `Formal.lean` 的 `#eval` 冒烟给出可执行、可检查的参考结果。
- **Rust 侧对拍**：`cosir/tests/lean_backtrace.rs` 把同一输入在 cosir host 模型跑一遍，断言与 Lean 语义一致：
  - `bootstrap_parity_lean`：α 投影保真（`α(booted) ≠ α(pre_bootstrap)`）、init task 存在，**逐条断言 §14 三条根 Capability**（数量=3、CapId 1/2/3 的对象与 rights，对应 Lean `bootstrap_empty_mints_{image,namespace,task}_cap`），并**钉住 cosir 侧的 §14 步骤 4/7 投影**（image 逐页 `vspace` 的基址/条数、`Task.root_ns_cap == 2`）——这两项 Lean 未建模，见下表与「已知不覆盖」。
  - `exc_resume_failure_parity_lean`：caller 无源能力 → `Err(InvalidExcSource)` 且状态完全不变，对应 Lean `excResume … = none` 的失败原子性。
  - `cdt_parity_lean`（**关 `ISSUE-FORMAL-001`**）：§4.2/§4.4 CDT 对拍——三条根 Cap 无父、`well_formed(booted)` 成立（对应 Lean `bootedState_wellformed`）；`derive_capability` 派生后子指父、同对象、`well_formed` 保持（对应 `derive_preserves_wellformed`）；父链严格递减并终止于根（对应 `ancestry_lt`/`ancestry_no_cycle`）；四条失败锚（父 ≥ 子 / 无父 / 缺 `CapDerive` / 槽占用）对应 Lean `derive` 的 4 条 `native_decide` 锚。
- 两端一致即本轮 `MODEL-TEST` 通过；一致性不升级为 refinement 结论。
- **定理性质（如实声明）**：Lean 侧现有 5 条**实质证明**（**非** `by rfl`/`trivial`，`WellFormed` 亦**非恒真**）——`bootedState_wellformed`（逐 CapId 展开 `initCaps` 三分支证三条根 Cap 满足 CDT 不变量）、`exc_resume_preserves_wellformed`（成功返回原状态、失败返回 `none`）、`derive_preserves_wellformed`（§4.4 派生保持良构，按「新槽位 / 旧槽位」两路，用到 `parent < newId` 与空槽前提）、`parentOf_lt`（§4.2 单步下降）、**`ancestry_lt`（森林性：沿父链 `k ≥ 1` 步 CapId 严格递减 ⇒ 无环，§4.2 头号结论，对 `k` 归纳）**；`no_self_parent`/`ancestry_no_cycle` 为其直接推论。其余定理（§14 三条根 Cap 具体值、`bootstrap` 幂等、投影保真、`exc_resume` 失败各路径、`derive` 的 5 条 `native_decide` 锚）仍是**具体实例的定义展开或求值**——它们钉住可执行语义，但不单独构成普适不变量。Lean `State` 仍是**最小可表达能力子集**（**无 `tasks` 字段**，init 以三条指向 Segment/Namespace/Task 的根 Capability 表示），`excResume` 只建模授权检查、**不建模 §12.10 的成功提交段**；`derive` 只建模 §4.4 的单步派生、**不建模 §4.5 撤销与在途消息**。
- **CDT 覆盖边界**：`WellFormed` 现表达 §4.2 的「父 `<` 子、父存在/活动、父子同对象」三条，且**无环性已由 `ancestry_lt` 独立证成**（不止于不变量中的局部「父 `<` 子」）；**未**表达「子权限 ⊆ 父权限」（该性质作为 `derive` 的前置条件，在保持性定理中携带，见 `Formal/Derive.lean` 注释），§4.6 的位置转移表、单位置原子更新与从/到记录已由 `Formal.Move` 最小建模，W3 在表示层（`locations` 为 `Option`）与 carrier 视图唯一性上成立；W4 的 Task 活动性、`InMessage` 与 `InNamespace` 双向一致已由 `Formal.Container` 建模（函数式容器表示），列表级重复/路径唯一与对象生命周期仍未表达。§4.7 撤销边界（**规范第一版无 `cap_revoke`**）的 Bootstrap 子集已由 `Formal.Revoke` 给出最小参考模型；§4.5 `cap_drop` 的单位置、不传播与 structural 守卫已由 `Formal.Drop` 最小建模，订阅终止与审计事件仍不覆盖。

## 已知不覆盖（后续切片）

- **上下文与共享线程（2026-11-01）**：83–89、受管COW进程/映像替换/审计读取、TaskContext、整帧/FXSAVE答复与同Gate共享root
  未纳入Lean/COSIR Gate模型；[协议与构建报告](../archive/reports/2026-11-01-stage6-context-signals-threads.md)
  不从既有W17/句柄/CDT证明推出该新协议正确。Linux信号、futex与探针属于用户态；新增Rust检查已在[统一验收](../archive/reports/2026-11-02-stage6-process-and-differential.md)中执行，不扩大Lean证明范围。

- **受管理的初始装载（2026-11-01）**：内核`TaskRecord.launch_held`、`Prepared`初始停车、
  79–82机器入口、原子Gate挂接/发布、目标TLS与boot manifest v3未纳入Lean或COSIR Gate可执行模型。
  该细化与既有prepared fork分开标记，契约见[受管理装载](../docs/superpowers/specs/2026-11-01-stage6-managed-launch.md)。
  新增Rust检查已在[统一验收](../archive/reports/2026-11-02-stage6-process-and-differential.md)中执行；不从现有句柄/CDT/位置定理推导该完整协议正确。

- ~~`tlb_refine`：非一致刷新 / 显式 `invalidate_va` / `flush_all`~~ **最小模型已纳入（2026-11-25，见文末）**：抽象页表与地址/任务守卫取代四级页表、帧所有权和真实 CR3；多核 shootdown 与平台 TLB 行为仍不覆盖。
- ~~`memseg_refine`：MemorySegment host 四级索引树与 W6/W7 双视图~~ **最小模型已纳入（2026-11-25，见文末）**：四级树、页表帧归属扫描、多页原子映射与 `StillMapped` 枚举被抽象成函数式表与调用方守卫；`cow_refine` 见 2026-11-25 Cow 节。
- ~~`cow_refine`：COW 组合序列（H1 承载体，见 cosir `cow_refine.rs`）~~ **最小模型已纳入（2026-11-25，见文末）**：capability 授权、异常源/订阅、SRET 恢复帧、`exc_resume` 校验与 TLB 失效被抽象成前置或省略；细化层三个宿主的“后续切片”清单至此全部有最小参考模型。
- **§14 步骤 4/7（image vspace 与结构性根）**：§20.3「init 能力集恰好等于 §14 初始 Authority」的**能力部分已兑现**（三条根 Capability 两侧一致）；**cosir 侧已投影** §14 步骤 4 的 image 逐页 `vspace`（由 `MachineState.image_frames`/`image_virtual_base` 生成 `PageMapping{backing}`）与步骤 7 的结构性根（`Task.root_ns_cap = 2`），并由 `bootstrap_parity_lean` 钉住。**Lean 侧未建模**这两项（`State` 无 `tasks` 字段、无 MachineState）；该分歧已在映照契约表如实标注（cosir-only）。
- **`raise_exception` 的 Audit（§12.5/§13.1）**：**cosir 侧已补齐**（2026-10-12）——`AuditEvent` 新增 `ExceptionRaised`（§12.5 动作 1）与 `TaskStateChanged`（§13.1），`ops::raise_exception` 按 §12.5 顺序追加；同日续片（`ISSUE-EXC-008`）再把 `AuditEvent` 重构为 §13.1 **信封 `{id, at, actor, kind}`** 并补 `State.now`/`next_event` 与 §6.1 `Actor`。**Lean 侧不建模 `audit`**（`State` 无该字段/无时间），故无对拍项、此分歧为 cosir-only。原bootstrap探针的now初值仍为0；2026-10-26 authority事件组合新增advance_time/Timer，本轮host回归已通过，Lean仍无时间/audit。
- **§14 步骤 9 的 bootstrap 初始 Audit（`ISSUE-EXC-009`，2026-10-13）**：**cosir 侧已补齐**——`abstract_ops::abstract_state(booted)` 写入第一组 Audit：`Bootstrapped` → 两个 `ObjectCreated`（image Segment、init Namespace，`segment` 标志区分同 id 对象）→ init Task 的**创建**事件。顺序与形态镜像真实内核（`arch/x86_64/kernel/src/bootstrap.rs`）；init Task 用 §13.1 的 `TaskCreated`（**创建非迁移**，故不误用 `TaskStateChanged`）。三条根 Capability **不发 `CapMinted`**（§13.1 该事件用于运行时铸造路径，内核亦不发）。**Lean 侧不建模 `audit`**，故 cosir-only、无对拍项。
- ~~**能力派生树（CDT）在 cosir 侧未建模（Lean-ahead 分歧）**~~ **已闭合（2026-10-13，SPEC-099）**：cosir `state::Capability` 已补 `parent : Option<CapId>`，新增 `abstract_ops::well_formed`/`derive_capability`，`lean_backtrace::cdt_parity_lean` 对拍 Lean 的 CDT 定理（关 `ISSUE-FORMAL-001`）。**Lean 仍不覆盖**：审计事件载荷完整性（W13 日志核心见 `Formal.Audit` 节，查询与 `WellFormed` 下父链完备性见 `Formal.AuditQuery` 节）、W4 的列表级重复/路径唯一与对象生命周期；§12.4/W15 订阅生命周期见 `Formal.Subscription` 节，§4.6 位置迁移与 W3 表示层唯一见 2026-11-25 `Formal.Move` 节，W4 双向一致见 `Formal.Container` 节，§4.5 单位置 drop 见 `Formal.Drop` 节，§4.7 撤销的 Bootstrap 子集见 `Formal.Revoke` 节（规范第一版仍不提供 `cap_revoke`）。
  cosir 新增本地 Task/消息/Namespace Bound 的位置、drop 与溯源状态面，见[工作契约](../docs/superpowers/specs/2026-10-25-capability-location-model-design.md)与[分层验证记录](../archive/reports/2026-10-25-stage0-5-gap-followup.md)。
  原 `Capability.owner` 仅映照创建时拥有者，移动不改它；当前授权改查 `State.locations`。
  2026-10-26新增位置/载体更新的有界Lean证明，2026-10-27 lake build通过，见下节；完整消息/Namespace及事件迁移仍没有Lean保持性证明。CDT显式ID helper不升级为完整用户授权操作。
- 以上内容在本切片**仅登记为待办**，不标为已完成。


## 2026-10-26 映照增量与2026-10-27验证范围

[工作契约](../docs/superpowers/specs/2026-10-26-event-authority-model-design.md)扩展cosir组合状态。
本节明确取代上文关于“State无位置、rights16位、excResume查询owner”的旧映照描述；历史证明结论仍只对应各报告版本。
本轮workspace 1016项与lake build（10 jobs）通过；只声明下表及既有对拍覆盖的字段，不外推完整组合状态或机器细化。

| Lean | cosir | 边界 |
|---|---|---|
| Object.timer/node/waitObject | CapObject::Timer/Node/WaitObject | 只增加引用构造子，不含对象状态 |
| Capability.rights UInt32 | Capability.rights u32 | 保留原bit0..14，新增bit15..22；非机器ABI位值 |
| State.locations | State.locations | HeldBy/InMessage/InNamespace，owner保持创建投影；Bootstrap三根位置一致 |
| excResume位置守卫 | ops::exc_resume的held检查 | 最小Lean模型仍不验证源类型/权限/帧/pending或成功提交；不能作为完整恢复证明 |
| derive登记新HeldBy | 内部显式ID derive/helper | 新位置复制父HeldBy、非持有父则不产生位置；完整用户授权仍属于authority操作 |
| TokenLocation.Snapshot.carriers | messages.caps/bindings/held位置的载体投影 | 仅逐token的存在关系；不表示FIFO顺序/对象存活 |
| transfer/dropToken + Consistent | relocate/remove_location的原子更新核心 | 保持双索引一致、唯一载体、历史记录不变、当前持有者及结构根守卫；任务/目标合法性由外层操作预检 |

Formal.Location已被Formal.lean导入，保持性和唯一载体证明通过lake build；不再声称位置完全未建模。
Timer/异常fan-out/WaitObject/upcall/远端数据的cosir host回归已通过；Lean不证明这些迁移。
原memseg/tlb/cow/GPU/设备/调度的范围限制继续有效；本次不自动升级REFINEMENT-PROOF或完整W1–W17。

本轮cosir authority模型21项Miri检查通过；它属于host解释执行证据，不扩展本页Lean定理或机器细化范围。


## 2026-10-29 门控探索的映照边界

[S6-M1 协议](../docs/superpowers/specs/2026-10-29-stage6-m1-protocol.md)与
[整改报告](../archive/reports/2026-10-29-stage6-m1-blocker-closure.md)新增 host-only
`cosir::gate`/`gate_memory` 组合模型；复用真实 `BlockedWait`/WaitObject 双向注册和 W17 检查，
Gate/Request 是外围实验对象，未加入冻结的 `CapObject`，也没有新增 Lean 构造子或定理。
模型私有 token 与服务者检查不等于真实 CapTable 派生/移动/drop 已接线；跨任务页复制只证明
host 私有/COW 页预检和提交，不证明硬件页表、TLB、调度、分配失败或共享可写页。

内核与 Runtime 的机器权限载体扩为 u64，既有有效权限仍限 bit0–30，所有未知高位被拒绝；
GateAttach/GateServe 仅有协议中的 bit31/32 目标，尚未发布。上表 COSIR u32 / Lean UInt32
属于独立抽象权限命名空间，保持原样。本轮 Rust 测试不扩展任何 Lean 证明覆盖，未重新运行 Lean。


## 2026-10-31 有限内核槽表组合证明

[设计增量](../docs/superpowers/specs/2026-10-24-kernel-handle-model-design.md#2026-10-31-有限槽表组合增量)与[本次证据](../archive/reports/2026-10-31-kernel-handle-table-proof.md)将单槽结果组合到 `Formal.KernelHandleTable`；不改变 CDT 模型和阶段 6 机制。

| Lean | Rust 映照与边界 |
|---|---|
| `Table size = Fin size → Slot` | `CapabilitySlotTable.entries`，生产 size=`MAX_CAPABILITY_SLOTS`；不含 `peak_live` 计数 |
| `Handle size` | 已解码且索引在范围内的 `(index, generation)`；保留零槽拒绝，不证明 u64 位编码及越界解码 |
| `allocateAt` | `alloc` 成功选择的槽，或 `slot_free` 守卫后的 `reserve`；允许任意可用非零槽，因此是安全性质的过近似，不证明最低槽和内部保留区间选择策略 |
| `releaseAt limit` | `free` 对单个活动匹配槽的更新；limit 生产取 `2^32-1`，无效操作为 none、无状态提交 |
| `Step` / `Reachable` | 串行分配、固定保留、释放和失败停留的任意长度交错；不含直接改表或恢复旧快照 |
| 表 `WellFormed` | 每槽满足既有 generation 上界/退役不活动约束；不等价于完整 Authority 不变量 |
| `check` | `CapabilitySlotTable::check == SlotState::Live`，不区分拒绝时的 Free 与 Stale |

10 条一般定理证明：操作只改目标槽；每条表迁移/序列可投影为每个槽的合法单槽迁移/序列；任意序列保持整表良构；分配返回 Live；其他槽句柄的校验结果不变；退役沿任意序列保持；一次成功释放后，旧完整句柄在任意后续整表操作中永不 Live。
三条 `native_decide` 仅为零槽分配/释放拒绝、其他槽保持 Live 的实例，不用于上述一般证明。

复现：在 `lean/` 执行固定版本 `lake build`，再运行：

```sh
elan run leanprover/lean4:v4.36.0 lake env lean Checks/KernelHandleTable.lean
```

此文件审计全部 10 条一般定理的公理依赖；本次仅有 Lean 标准 `propext`/`Quot.sound`，无 `sorryAx` 或 native 求值依赖。
Rust 的 `arch/x86_64/kernel/src/handle_table_tests.rs` 遍历三槽、深度六的实际分配/固定保留/释放序列，注入末两代与退休状态，并检查不串槽、旧句柄不复活和失败无修改。它是有限 host 见证，不是自动抽取/双向差分或 Rust 源码 refinement proof；Lean 本身的序列长度不受六步限制。


## 2026-10-31 Rust 源码细化：构造与 generation 核心

[契约](../docs/superpowers/specs/2026-10-31-rust-handle-refinement-design.md)与[实测报告](../archive/reports/2026-10-31-rust-handle-source-refinement.md)建立第一条自动源码链。`refinement/source.rs` 直接引用生产 `kernel/src/handle.rs`；Charon 从 Rust MIR 提取 LLBC，Aeneas 生成 `refinement/Refinement/Generated/{Types,Funs}.lean`，再由 `refinement/Refinement/Handle.lean` 证明与既有模型的关系。

| 源码/提取物 | 映照与证明范围 |
|---|---|
| `Handle::new` → `RustHandle.handle.Handle.new` | 对任意 U32 index/generation，准确拒绝零分量，成功值保持输入 |
| `Handle::next_generation` → 同名生成方法 | `.val` 投影与 `<2^32-1` 时加一、否则永久退役 0 一致 |
| `generationAfter : Option U32 → Nat` | Some g→g.val，None→0，对应实际 free 使用的 `next_generation().unwrap_or(0)` 的值；**未**自动提取 free 的守卫、写槽等其余源码 |
| `source_release_generation_refines` | 任意成功模型 release 的 generation 与提取函数返回值投影一致 |
| `source_successor_no_revival` | 以提取返回值建立释放态，再沿任意**模型**序列，旧非零 generation 不再 Live；后续真实 Rust 整表操作尚无逐步细化定理 |

生成函数采用 Aeneas 的 Result/Option/U32，BitVec 范围不是未经约束的 Nat。5 条普适定理由 `Checks.lean` 审计，只有标准 `propext`、`Classical.choice`、`Quot.sound` 依赖。Rust→LLBC→Lean 翻译器、Rust core 的 Aeneas 模型和工具链仍在 TCB；没有证明它们自身正确或两个 Rust 编译器版本的输出等价。

从仓库根运行：

```sh
python3 scripts/check_handle_refinement.py
python3 scripts/check_handle_refinement.py --mutation-test
```

每次重新提取，并核对工具锁、生产文件/入口 hash 和生成文件字节，拒绝陈旧工件；随后构建细化证明与审计公理。`--regenerate` 仅供评审后的源码变化，更新工件后仍须证明。mutation 在临时 Rust 中改为 Some(1)，要求**重新生成后的 Lean 定理**失败，正式源码不变。

本地缺少工具或依赖时，在仓库根执行一次准备，再运行完整 formal 检查（含 mutation）：

```sh
python3 scripts/ci.py formal --prepare-inputs
python3 scripts/ci.py formal
```

准备命令需要联网，校验锁定发布包和二进制 SHA256，恢复 `target/aeneas/` 与独立
Lake 包的依赖缓存；检查命令使用离线配置。工具与缓存均不入库。

这是独立 Lake 包，使用 `toolchain.lock.json`/`lake-manifest.json` 固定依赖；安装与缓存准备见报告。原无外部依赖的 `lean/` 普通 `lake build` 不包含此包；默认脚本不下载工具或依赖。当前生产构建仍使用原 pinned Rust，抽取工具链单独安装。

本增量在上述两个方法/后继值上将证据推进至**受信任翻译边界下的源码级细化**；原 CDT、有限表模型的遗漏不因此消失。下一步仍需自动提取整表读写/选槽和检查过程，并建立真实 Rust 状态到 `KernelHandleTable` 的模拟关系。尚不覆盖编解码、整表所有操作、LLVM/二进制、并发或完整内核安全性。

## 2026-11-25 TLB 缓存映照切片

[BLK-001 计划](../docs/superpowers/plans/2026-08-18-blk001-lean-formal-model.md)把 `tlb_refine` 列为后续任务；
本次在 `Formal.Tlb` 建模 cosir `tlb_refine.rs` 的最小参考语义，未修改 Rust 源码或既有定理。

| Lean | cosir / Rust | 边界 |
|---|---|---|
| `TlbState = TaskId → VAddr → Option CachedXlat` | `TlbState.per_task : BTreeMap<TaskId, Tlb>` | 只表达点查询/更新；不建模迭代顺序或容量 |
| `CachedXlat.framePhys/accessRead/accessWrite/accessExec` | `CachedXlat.frame_phys/access` + `ACCESS_R/W/X` | 权限是三个独立布尔，不是 8 位掩码或 u64 ABI |
| `validAddr` | `validate_page_vaddr`（对齐 + canonical） | 抽象成任意守卫；不证明位运算、四级索引或 canonical 半区 |
| `taskExists` | `tasks` 与 `memory.tasks` 双重存在检查 | 合成一个守卫；不区分调度表与页表表项 |
| `pt : TaskId → VAddr → Option CachedXlat` | `PageTable` 四级树 + `translate` | 抽象页表；不建模 PML4/PDPT/PD/PT、帧所有权或 `check_invariants` |
| `translate` 命中/未命中/失败 | `tlb_refine::translate` | 未命中填充、未映射不填充、失败不改状态一致 |
| `invalidateVa` / `flushAll` / `removeTask` | `invalidate_va` / `flush_all` / `remove_task` | 守卫顺序与错误面一致；`remove_task` 无存在性前置 |
| `FreshFor` | （无显式类型；测试断言） | 新增证明谓词：缓存项与页表一致 |

31 条普适定理（非 `native_decide`），全部只依赖 `propext`/`Quot.sound`（`funext` 引入后者）：

- 点更新：`insert_same`/`insert_other`；失效/刷新/移除分别清除目标，其他 Task 与其他地址不变（`*_other_task`、`*_other_va`）。
- 幂等：重复失效、刷新、任务移除不再改变状态。
- 守卫与错误面：成功/非法地址/未知任务各返回预期结果；失败路径原样返回输入 TLB（`invalidate_*`、`flush_*`、`translate_*`）。
- 命中与填充：命中返回缓存值且不改状态；未命中读抽象页表并填充；未映射返回 `notMapped` 且不填充。
- **陈旧性边界（核心）**：`translate_after_invalidate`——在有效地址与存活任务下，单地址失效后的下一次翻译完全由当前页表决定，不复用旧缓存。
- **新鲜性保持**：`invalidate_fresh_for`、`flush_fresh_for`、`removeTask_fresh_for`、`translate_miss_fresh`——干净缓存经失效、刷新、移除和页表填充后仍与页表一致。
- 任务隔离：`insert_preserves_other_task`；`translate` 的唯一状态变化是 `insert`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Tlb.lean
```

`Checks/Tlb.lean` 对全部 31 条定理打印公理依赖；本次只有 `propext`/`Quot.sound`，无 `sorryAx` 或 native 求值依赖。`#eval` 锚覆盖命中陈旧帧、失效后新帧、单地址/单任务作用域、刷新/移除清空、三类错误面与权限位矩阵。

边界：不覆盖四级页表与 canonical/对齐的位级证明、帧所有权与 `check_invariants`、容量与替换策略、真实 CR3/INVLPG/INVPCID、TLB shootdown、多核顺序或内存模型、硬件页表遍历与 SMP。
`tlb_refine_tests.rs` 的 Rust 测试是独立的 host 见证，不是自动抽取、双向差分或 Rust 源码 refinement proof。
本切片不改变阶段状态、7-B/7-H 勾选、profile 或既有 COW/Gate 边界。

## 2026-11-25 Memseg 双视图与帧归属切片

[BLK-001 计划](../docs/superpowers/plans/2026-08-18-blk001-lean-formal-model.md)把 `memseg_refine` 列为后续任务；
本次在 `Formal.Memseg` 建模 cosir `memseg_refine.rs` 的最小参考语义，未修改 Rust 源码或既有定理。

| Lean | cosir / Rust | 边界 |
|---|---|---|
| `TaskCtx.table : VAddr → Option Pte`、`vspace : VAddr → Option Mapping` | `TaskCtx.table` 四级树 + `vspace : BTreeMap` | 抽象为函数；不建模树结构与表帧归属检查 |
| `Pte`（present/user/writable/nx/frame/mapping） | `pagewalk::Pte` | 只保留 W7 检查的字段；帧由 `Segment.frames` 经 `nth?` 决定 |
| `Segment.frames/allowed` | `Segment.frames/allowed_access` | 顺序列表；不建模分配器顺序或清零 |
| `Access.valid/sub` | `access & !0x07 == 0`、`allowed & access == access` | 三个 Bool，不是 u8 位掩码 |
| `State.frameUniverse/free/owner` | `FrameAllocator.universe/free` + 段/表帧扫描 | W6 用单值 `owner` 函数表达唯一归属；`free ↔ owner = free` |
| `mapEntry/unmapEntry` | `map_verified/unmap_verified`（单页） | 单页原语；多页原子循环不在模型 |
| `createSegment/destroySegment` | `memseg_create/destroy_verified` | 帧集由调用方选择（过近似）；`StillMapped` 是调用方 Bool 守卫 |
| `destroyTask/spawnTask` | `destroy_task_memory/spawn_task` | 表帧一帧；不建模 `new_owned_task_table` 的分配失败 |

29 条普适定理（非 `native_decide`），只依赖 `propext`/`Quot.sound`：

- 双视图：`viewsAgree_map`/`viewsAgree_unmap` 同时更新表与视图后仍一致；`mapEntry_success_views`/`unmapEntry_success_views` 把该结论接到成功返回的新 Task。
- 权限：成功映射的 PTE 由 `makePte` 从段帧与 access 构造；`makePte_ok` 证明 present/user/W/NX、帧偏移与 `access ⊆ allowed`。
- W6 转移：`createSegment_owned`/`createSegment_other_frame` 证明选中帧变为 `Owner.segment sid` 且离开 free、其他帧不变；`destroySegment_freed`/`destroySegment_removed` 证明归还与段移除；`destroyTask_freed` 归还表帧；`spawnTask_ok` 把一帧从 free 转为 `Owner.table`。
- 守卫与原子性：`mapEntry_no_task`/`_invalid_access`/`_invalid_segment`/`_overlap`、`unmapEntry_entry`/`_not_mapped`、`createSegment_fail_*`、`destroySegment_still` 都原样返回输入状态；`mapEntry_ok`/`unmapEntry_ok`/`createSegment_ok`/`destroySegment_ok`/`destroyTask_ok` 钉住成功后的精确状态。
- entry 保护：`unmapEntry_entry` 先于 `notMapped` 拒绝 entry 页。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Memseg.lean
```

`Checks/Memseg.lean` 对 29 条定理打印公理依赖；只有 `propext`/`Quot.sound`，无 `sorryAx`/native。`#eval` 锚覆盖创建/销毁的 owner 转移、map 成功与五类错误、unmap 的 entry/未映射、spawn 表帧转移与任务销毁归还。

边界：不覆盖四级页表树与 `check_frame_ownership`、多页原子 map/unmap、地址对齐/canonical、`next_seg` 溢出、分配器顺序、帧清零、`StillMapped` 视图枚举（抽象为 guard）或真实 CR3 操作。
`memseg_refine_tests.rs` 的 Rust 测试是独立 host 见证，不是自动抽取、双向差分或 Rust 源码 refinement proof。
本切片不改变阶段状态、7-B/7-C/7-H 勾选、profile 或既有 COW/Gate 边界。

## 2026-11-25 Cow 组合切片

[BLK-001 计划](../docs/superpowers/plans/2026-08-18-blk001-lean-formal-model.md)把 `cow_refine` 列为后续任务；
本次在 `Formal.Cow` 建模 cosir `cow_refine.rs` 的最小参考语义，复用 `Formal.Memseg` 的 `Access`/`Segment`/`Mapping`/`setAt`，未修改 Rust 源码或既有定理。

| Lean | cosir / Rust | 边界 |
|---|---|---|
| `State.segments/tasks/current/pending/cows` | `CowSliceState.memory/ops/tlb/current/cow_mappings` | 只保留任务状态、当前任务、待处理故障和 COW 对；capability/订阅/TLB 省略 |
| `Task.status : ready/running/faulted` | `TaskStatus`（Ready/Running/Faulted） | 不建模 Dead/僵尸与 wait |
| `Mapping`（复用） | `PageMapping`/`SegmentRef` | 不含 backing/frame 冗余字段 |
| `establishCow` | `establish_cow` | 父 RW→R、子新增 R、COW 对追加；授权/第三方共享检查为前置 |
| `access` | `access` | 未映射→present=false；无权限→present=true；故障置 Faulted、清 current、记 pending |
| `privatize` | `privatize_cow` | 要求 Faulted、非 current、同 va 写故障、旧映射只读；换成私有段 RW 并回 Ready |
| `schedule`/`yieldTask`/`destroyTask`/`destroySegment` | 同名 | `stillMapped` 仍为调用方守卫 |
| `RunningOk`/`FaultedOk`/`CowPairOk` | `check_invariants` 的对应合取 | 帧级全不交检查只保留“映射帧不同” |

25 条普适定理（非 `native_decide`），只依赖 `propext`（两条无公理）：

- COW 建立：`establishCow_ok` 钉住精确状态，`establishCow_cows` 钉住追加的对，`readOnly_write` 证明新映射写位为 false；三类冲突/缺任务返回原状态。
- 访问：`access_read_allowed`（读只读页允许且状态不变）、`access_write_fault`（写只读页→present=true/writable=true、任务 Faulted、current 清空）、`access_unmapped_fault`（present=false）、`access_rejects_*`（非 current/无任务返回原状态）。
- 私有化：`privatize_ok` 钉住状态，`privatized_task` 证明任务回 Ready、pending 清除、COW 列表不变；`privatize_wrong_va`/`_not_faulted` 原状态失败。
- 调度：`schedule_ok`/`schedule_busy`/`yieldTask_ok`；销毁：`destroyTask_ok`/`_removed`/`_keeps_other`/`_rejects_faulted`、`destroySegment_still`/`_ok`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Cow.lean
```

`Checks/Cow.lean` 对 25 条定理打印公理依赖；只有 `propext`（两条无公理），无 `sorryAx`/native。`#eval` 锚覆盖建立/冲突、读允许、写故障（present=true）、未映射故障、非当前拒绝、私有化回 Ready、调度忙/空闲、销毁任务/段守卫。

边界：不覆盖 capability 权限/持有者、异常源与订阅、SRET 恢复帧与 `exc_resume`、帧级全不交检查、TLB 失效、COW 对过滤的成员性质、Dead 任务/wait，或真实 CR3 操作。
`cow_refine` 的 Rust 测试（71 项）是独立 host 见证，不是自动抽取、双向差分或 Rust 源码 refinement proof。
本切片不改变阶段状态、7-B/7-C/7-D/7-H 勾选、profile 或既有 COW/Gate 边界。

## 2026-11-25 Revoke 撤销域切片

[Prima OS §6.2 实现注记](../docs/authority/prima-os.md)给出 Bootstrap 宿主的撤销域定义（对应 COSIR §4.7 撤销边界）；
本次在 `Formal.Revoke` 建模其最小参考语义，复用 `Formal.State` 的 `Capability`/`Location`/`WellFormed`，未改 Rust。

| Lean | Bootstrap 宿主 / 说明 | 边界 |
|---|---|---|
| `Desc s root c` | 由 `parent` 指针可达（含 root），用于规范陈述 | 传递闭包；不含位置/消息节点 |
| `descB n s root c` / `descAt` | 可执行、燃料有界的 `Bool` 链遍历（`descAt` 用 `c + 1` 步） | 穷尽性依赖 `WellFormed` 的父 `<` 子 |
| `revoked s root` | 子树 token 置 Inactive、删 HeldBy、保留记录与 parent | `InMessage`/`InNamespace` 位置不动 |
| `revoke s root holder` | `revoke_capability`：仅接受 HeldBy(holder) 的根 | 非 HeldBy 根返回原状态 |
| `ActiveWellFormed` | 仅约束 active cap 的 CDT 不变量 | 撤销后父子同 inactive，原 `WellFormed` 不适用于该形状 |
| 原子性/幂等 | 单次操作全树生效；二次撤销无效果 | 并发/跨节点不在范围 |

`descB` 对任意燃料**健全**（`descB_sound`），在 `WellFormed` 下燃料 `c + 1` **完备**（`descB_complete`）；根始终自成员（`descB_self`，无需 `WellFormed`）。

25 条定理（4 条无公理，其余仅 `propext`/`Quot.sound`，**无 `Classical.choice`**）：

- 判定：`descB_self`/`descAt_self`（根自成员）、`descB_succ`/`descB_mono`（燃料单调）、`descB_sound`（健全）、`desc_ge_root`（后代 CapId ≥ 根）、`descB_complete`/`descAt_sound`/`descAt_complete`（`WellFormed` 下等价）。
- 子树：`desc_trans`（传递闭包）、`not_desc_parent`（根外节点的父也在根外）。
- 失效：`revoked_caps_desc`（子树 cap active=false）、`revoked_loc_desc_held`（HeldBy 删除）、`revoked_loc_desc_message`/`_namespace`（非 HeldBy 位置保留）。
- 隔离：`revoked_caps_outside`/`revoked_loc_outside`（域外不变）、`revoked_parent`（记录/parent 保留）。
- 操作：`revoke_fail`/`revoke_success`（守卫）、`revoked_loc_root`（根 HeldBy 删除，无需 `WellFormed`）、`revoke_idempotent`（二次失败且状态不变）。
- 不变量：`wellFormed_active`（原 `WellFormed` ⇒ `ActiveWellFormed`）、`revoke_preserves_active_wf`（撤销保持仅约束 active 的 CDT 不变量）。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Revoke.lean
```

`Checks/Revoke.lean` 打印 25 条定理的公理依赖；4 条无公理，其余仅 `propext`/`Quot.sound`，无 `Classical.choice`/`sorryAx`/native。`revoked`/`revoke` 为普通可执行定义，`#eval` 锚覆盖成功/失败守卫、根与子项失效、HeldBy 删除、`InMessage` 保留、域外不变与二次撤销失败。**子树定理在 `WellFormed` 下陈述**（燃料 `c + 1` 的完备性依赖父 CapId 严格递减）；该前提在 `revoked_loc_root`/`revoke_*`/`revoked_parent` 与表外隔离性质中不需要。

边界：不覆盖并发/移动竞争、跨节点 `InTransit`、在途消息/命名空间的收回、审计容量预演与事件、对象销毁回收、`cap_drop` 的完整授权语义，或 Rust 源码细化。
Bootstrap `revoke_capability` 的 Rust 证据（SPEC-022/023）与 host 测试是独立实现证据，不是本模型的自动对拍。
本切片不改变阶段状态、7-D 或其它轨道的退出勾选。

### 2026-11-27 连续撤销证明补强

[修复报告](../archive/reports/2026-11-27-lean-revoke-composition.md)记录前述单步
定理的衔接缺口：输出 `ActiveWellFormed` 不能重新满足输入 `WellFormed`。
新增 `ParentOrdered`（包括 inactive 记录的父 ID 递减）与
`RevokeWellFormed = ParentOrdered ∧ ActiveWellFormed`，证明原 `WellFormed` 蕴含它，
并由 `revoke_sequence_preserves_wf` 证明任意有限撤销序列保持它。
燃料完备性新增 `_ordered` 入口可用于撤销后的状态，原定理入口和执行语义保留。
`Checks/Revoke.lean` 现覆盖全部 36 条命名定理，仅标准 `propext`/`Quot.sound` 或无公理；
含撤销后不满足旧 `WellFormed` 的反例与连续撤销回归。上述 25 条计数属于 11-25 基线。
本补强不解决 `ISSUE-REVOKE-CONTAINER-001`，不扩大内核/并发证明范围。

### 2026-12-03 DG-2 撤销完成点的映照边界

[DG-2 契约](../docs/superpowers/specs/2026-12-03-dg2-complete-revocation.md)冻结了
能力/容器、IPC 请求、Gate、会话、CPU 映射与 DMA 的撤销完成点。`Formal.Revoke`
只覆盖其中的**能力子树失效**，其余以实现测试独立举证；下表登记映射与缺口，
不把 host 负例当作模型对拍。

| 撤销完成点 | Lean 覆盖 | 实现证据 | 缺口 |
|---|---|---|---|
| 子树失效、HeldBy 删除、记录/parent 保留 | `Formal.Revoke`（36 条定理） | `revoke_capability` host 测试 | — |
| 消息/Namespace 位置保留 | `revoked_loc_message`/`_namespace` | STAB-3 退休身份 | 模型保留原位置，实现改不可变历史 `(slot, generation)` 识别；无等价性证明 |
| 退休身份释放（`ns_unbind`/接收/销毁） | 无 | STAB-3 host 反例 | 未建模容器消费、审计预检与事件 |
| IPC 已提交/已交付结算 | 无 | `revoked_message_token_*` | 未建模消息所有权与接收 |
| Gate 请求终止与帧不恢复 | 无 | `last_gate_authority_loss_*` | 未建模 Gate 状态机、等待与审计预算 |
| 任务退出丢弃容器引用 | 无（`Formal.Drop` 仅单位置） | DG-2-1 新增反例 | 未建模多消息/多容器清理 |
| 会话 cookie / 重启 generation | 无 | `sessions.rs`、DG-2-1 cookie 反例 | 未建模 |
| TLB 确认前不回收 | 无 | DG-1/STAB-1 QEMU | 未建模 |
| DMA 撤销 | 无 | 未实现 | 未建模；依赖 DRV-1 |

因此 DG-2 的“模型到实现映照”是**有界登记**：能力子树有 Lean 参考模型，容器退休
身份、请求、会话与重启只有实现证据。不声称并发撤销、跨节点或完整内核细化已证明。

## 2026-11-25 Drop 切片

COSIR §4.5 的 `cap_drop`：删除调用者单个 `HeldBy` 位置，不传播、不删记录、
structural 根受保护。复用 `Formal.TokenLocation` 的 `Snapshot`/`dropToken`，只加
规范层性质，未改 Rust。

| Lean | cosir / Rust | 边界 |
|---|---|---|
| `drop s caller c` | `cap_drop` / `TokenLocation::dropToken` | 单位置；订阅终止见 `Formal.Subscription` 节，不含审计事件 |
| `drop_clears` | `locations c := none` | 只清目标 |
| `drop_does_not_propagate` | §4.5“丢弃父不撤销已派生子项” | 子位置/记录保留 |
| `drop_structural_fails` | structural 根保护 | — |
| `drop_preserves_wellformed` | caps 不变 | CDT parent 结构不变 |

10 条定理（公理仅 `propext`/`Quot.sound`）：structural/错误持有者守卫、清位置、
保其他位置与记录、不传播、父子独立、CDT 保持、Consistent 保持、二次 drop 失败。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Drop.lean
```

`#eval` 锚覆盖：派生子项 drop 成功、structural 根与错误持有者拒绝、目标位置清空、
父记录保留、子记录保留。`Checks/Drop.lean` 显示 10 条定理公理仅 `propext`/`Quot.sound`。

边界：不覆盖审计事件、`cap_drop` 的跨位置移动竞争，也不与 `Formal.Revoke`
的实现同构（Revoke 是子树失效，Drop 是单位置；规范明确二者正交）。

## 2026-11-25 Move 位置迁移切片

COSIR §4.6 规定 Capability 只能在列出的原子操作内改变位置，且每次变化记录原位置
与新位置（删除为 `None`，直投记录 `MsgId`）。本次在 `Formal.Move` 建模该转移表，
复用 `Formal.TokenLocation` 的 `Snapshot`/`Consistent`/`replace`，未改 Rust。

| Lean | §4.6 / cosir | 边界 |
|---|---|---|
| `queuedSend` / `directSend` / `recvDeliver` | 排队 send、直投 send、邮箱 recv | 位置三元组抽成 `Transition` |
| `taskCreate` / `nsBind` / `nsUnbind` | 注入、绑定、解绑 | 不含派生/路径解析 |
| `deletion src` | `cap_drop`/`task_destroy`/`ns_unmount`/容器或消息销毁 | `dst = none` |
| `applyMove s c t` | 单位置原子更新 | 源不匹配返回 `none` |
| `Transition {src, dst, msgId}` | 原/新位置与直投 `MsgId` 记录 | 事件即转移记录 |
| `crossNodeSend` | 跨节点 send v1 不移动 | 非空 `transferred` 失败 |

15 条定理（7 条无公理，其余仅 `propext`）：

- 操作：`applyMove_requires_source`（源守卫）、`applyMove_dest`（新位置）、`applyMove_event`（事件即转移）、`applyMove_keeps_caps`（记录不变）。
- 一致性：`applyMove_preserves_consistency`、`carriers_after_move`（carrier 视图恰在新位置；删除时无 carrier）。
- 唯一性：`w3_unique_location`（函数式 `locations` 至多一个位置）、`carriers_after_move`。
- 转移表：`queuedSend_dest`、`directSend_msgId`、`recvDeliver_msgId`、`nsBind_dest`、`deletion_sink`。
- 跨节点：`crossNodeSend_no_move`（位置不变）、`crossNodeSend_empty_ok`、`crossNodeSend_nonportable_fails`（非空 `transferred` 失败）。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Move.lean
```

`#eval` 锚覆盖：排队 send 成功/源不匹配失败、新位置与 carrier 同步、直投 `MsgId`、
recv 交付、删除位置与 carrier 清除、`CapRecord` 不变、跨节点非空失败且位置不变、
空 `transferred` 成功。

边界：`Formal.Location` 在 v1 不含 `InTransit`（§4.6/W3），模型由构造排除了该位置；
W4 容器双向一致随后由 2026-11-25 `Formal.Container` 节补上，订阅终止见 `Formal.Subscription` 节；审计事件仍不覆盖。
`applyMove` 的原子性由单步函数表示，没有时序/并发模型中“中间不可观察”的形式化。

## 2026-11-25 Container 切片（W4）

COSIR W4 要求位置与容器双向一致：`HeldBy(t)` 要求 Task `t` 活动；`InMessage(m)`
当且仅当活动 Message `m` 的 caps 含该 token；`InNamespace(n,p)` 当且仅当活动
Namespace `n` 的条目 `p` 引用该 token。本次在 `Formal.Container` 建模容器与
`locations` 的双向义务，并证明 §4.6 的四个耦合更新保持 W3+W4，未改 Rust。

| Lean | W4 / §4.6 | 边界 |
|---|---|---|
| `Task`/`Message`/`Namespace` | 容器对象与活动位 | caps/entries 用函数表示 |
| `W4Ok` | 三条双向子句（Task 活动性、消息 caps、Namespace entries） | 含容器活动性 |
| `WorldOk` | `Consistent`（W3）+ `W4Ok` | carrier 与容器联合不变量 |
| `queuedSend` | `HeldBy → InMessage` 且消息 caps 加入 token | 需活动消息 |
| `recvFrom` | `InMessage → HeldBy(receiver)` 且移除 caps | 需活动接收 Task |
| `bindNs` / `unbindNs` | `HeldBy ↔ InNamespace`，路径占用则失败 | 需活动 Task/Namespace |
| `emptyWorld_ok` | 空世界满足 W3+W4 | 非空锚由 `#eval` 场景覆盖 |

18 条定理（1 条无公理，其余仅 `propext`/`Quot.sound`）：

- 更新投影：`replace_loc_self`/`_other`、`messageAdd_self`/`_other`、`messageRemove_self`/`_other`、`namespaceSet_self`/`_other`、`setMessage_self`/`_other`、`setNamespace_self`/`_other`。
- 构造：`inNamespace_inj`（条目蕴含 n/p 相等）。
- 保持：`queuedSend_preserves`、`recvFrom_preserves`、`bindNs_preserves`、`unbindNs_preserves`（位置与容器同步更新下 W3+W4 保持）。
- 锚：`emptyWorld_ok`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Container.lean
```

`#eval` 锚覆盖：send 成功/源或消息不匹配失败、位置与消息 caps 同步、recv 移除
caps 且新 `HeldBy` 要求活动 Task、bind 同步 Namespace 条目、bind→unbind 回到
调用者、无此 Namespace 失败、Task 容器不变。

边界：消息 caps 与 Namespace entries 用函数表示，因此“消息列表无重复”与“同一路径
至多一个 Capability”由构造满足，未对 `List` 版本证明；消息/Namespace 对象生命周期、
容器销毁、审计事件与 Rust 细化不覆盖；订阅终止见 `Formal.Subscription` 节。`WorldOk` 不含 `Formal.State` 的
CDT 不变量，需与 `WellFormed` 独立组合。

## 2026-11-25 Subscription 切片（§12.4 / W15）

订阅是异常源的内部状态：每个 Task 一个 bit（因此“每 Task 每源至多一个活跃订阅”
由表示保证）。W15 要求订阅者是有活动 Task，且持有至少一个指向该源、可用、含
`ExcSubscribe` 的 Capability；失去最后一个此类 Capability 时订阅同终止。本次在
`Formal.Subscription` 以关系步骤（携带源/Capability 见证）加可执行函数（桥接到步骤）建模生命周期，未改 Rust。

| Lean | §12.4 / W15 | 边界 |
|---|---|---|
| `Source {active, subscribers}` | 订阅位 + 源活动性 | 每 Task 一 bit |
| `UsableFor w holder source capId` | 持有 + active + right + 指向源 | `ExcSubscribe` bit 为模型本地 0x80 |
| `W15` | 订阅者活动 Task + usable 见证 | — |
| `SubscribeStep` / `UnsubscribeStep` | subscribe/unsubscribe 一步 | 关系 + 可执行 `excSubscribe`/`excUnsubscribe` |
| `DropLastStep` / `SendLastStep` | 失去最后授权 Cap 时位置与订阅同步终止 | “最后”为调用方前置，未证明检查器 |
| `DestroySourceStep` | 源销毁移除全部订阅 | 通知投递不建模 |

39 条定理（2 条无公理，其余仅 `propext`/`Quot.sound`）：

- 更新投影：`setSource_self`/`_other`、`addSubscriber_self`/`_other`/`_active`、`clearSubscriber_self`/`_other`/`_active`、`endSub_self`/`_other`、`endSubCap_excSource`。
- 见证迁移：`usableFor_snap`（同一源的见证跨位置删除保持）、`usableFor_snap_of_ne`（其他源）、`w15_active`/`w15_witness`。
- 生命周期：`SubscribeStep_adds`/`_preserves`、`UnsubscribeStep_clears`/`_preserves`、`DropLastStep_clears`/`_preserves`、`SendLastStep_clears`/`_preserves`、`DestroySourceStep_removes`/`_preserves`。
- 可执行：`excSubscribe`/`excUnsubscribe`/`dropSubCap`/`sendSubCap`/`destroySource` 的成功结果通过 `*_step` 桥接到关系；`excSubscribe_preserves`/`_adds`、`excUnsubscribe_preserves`/`_clears`、`dropSubCap_preserves`/`_clears`、`sendSubCap_preserves`/`_clears`、`destroySource_preserves`/`_removes`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Subscription.lean
```

`#eval` 锚覆盖：subscribe 成功/无权限/非持有者/重复订阅失败、成功加位、退订清位、
drop/send 失去最后一个授权 Cap 时位置与订阅同步、源销毁移除；关系步骤仍保留作
规范陈述，并由 `*_step` 桥接。证据为 `lake build` 与公理审计。

边界：`dropSubCap`/`sendSubCap` 仅用于指向源的 Capability；“这是最后一个授权 Cap”
仍是调用方前置，不证明检查器，也不建模仍有其他授权 Cap 时的存续活性（liveness）。
不覆盖审计事件（`ExcSubscribed`/`ExcUnsubscribed`）、源 kind/`KindMismatch`、通知
投递、源销毁通知、并发或 Rust 细化；`W15` 与 `Container.WorldOk`/CDT `WellFormed`
为独立不变量。

## 2026-11-25 Audit 切片（§13.1 / W13）

§13.1 要求每次成功状态修改追加带唯一递增 `EventId` 的事件，信封为
`{id, at, actor, kind}`；位置变化记录旧/新位置（删除为 `None`），历史只追加。
本次在 `Formal.Audit` 建模日志核心与受审计操作，未改 Rust。

| Lean | §13.1 / W13 | 边界 |
|---|---|---|
| `Event {id, when, actor, kind}` | 事件信封 | 事件类为最小子集 |
| `Log {first, entries}` | 追加式日志；`id = first + i` | `next_event = first + length` |
| `ids_strict` | W13 严格递增（由表示保证） | 非不变量维护 |
| `capHistory` | Capability 位置历史（`CapMoved`/`CapDropped`） | 只按 CapId 过滤 |
| `created_at`（`State.withCreated`） | 铸造事件 ID | 派生/跨节点来源不含 |
| `auditedMove` / `auditedDrop` / `auditedMint` | 位置/创建事件的一步追加 | 不含载荷完整校验 |
| `auditedTaskState` / `auditedObjectCreate/Destroy` | Task 迁移与对象创建事件 | 通知/审计查询不建模 |

19 条定理（2 条无公理，其余仅 `propext`，`ids_strict` 另含 `Quot.sound`）：

- 日志：`append_entries`（追加式）、`append_prefix`（旧日志为前缀）、`append_nextEvent`、`append_event_old`（旧事件不变）、`ids_strict`。
- 位置历史：`capHistory_append_moved`/`_dropped`（历史追加一条）、`capHistory_append_moved_other`（其他 Cap 不变）。
- 受审计操作：`auditedMove_spec`（位置+日志+历史+created/objects 不变）、`auditedDrop_spec`、`auditedMint_created`/`_other_created`/`_event`、`auditedTaskState_event`/`_keeps_world`、`auditedObjectCreate_event`/`_live`、`auditedObjectDestroy_event`/`_dead`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Audit.lean
```

本切片无 `#eval` 锚（日志以列表与函数记录表示，未选执行入口）；证据为
`lake build` 与公理审计。

边界：EventId 由日志位置推导，故 W13 严格递增是表示性质而非跨实现的分配器证明；
事件载荷只覆盖已用到的字段，未逐类断言 §13.1 的授权 Cap/权限/目标对象；`audit`
（§13.2）的父链完备性见 `Formal.AuditQuery` 节；内容摘要、时钟推进、跨节点
`transport_msg`、拒绝事件与 Rust 细化均不覆盖。审计日志与
`Container.WorldOk`/`Subscription.W15`/CDT `WellFormed` 为独立不变量。

## 2026-11-25 AuditQuery 切片（§13.2）

§13.2 `audit(cap)` 是纯查询：返回 root→cap 的 parent 链、链上各 Capability 的
铸造/派生事件、该 Capability 的位置历史、目标对象创建/销毁事件；目标对象已销毁
不构成失败。本次在 `Formal.AuditQuery` 建模查询与错误语义，未改 Rust。

| Lean | §13.2 | 边界 |
|---|---|---|
| `parentChain fuel w c` | 燃料有界的 parent 行走（含记录） | `WellFormed` 下燃料 `c+1` 完备 |
| `auditChain s capId` | 反转后的 root→cap 链 | 长度 ≤ `capId + 1` |
| `audit s caller capId` | 返回 `Except AuditError AuditTrace` | 纯查询，无状态输出 |
| `AuditError.invalidCap`/`notHeld` | 未知 CapId vs 未被调用者持有 | 目标可已销毁 |
| `AuditTrace.creations` | 链上每个 Cap 的 `created_at` | 派生事件的完整载荷不含 |
| `AuditTrace.positions` | `capHistory` 原样 | 与 §4.6 事件对齐 |
| `AuditTrace.objectHistory` | 目标对象的创建/销毁事件 | 按完整对象类型与编号过滤（11-27 修复） |

20 条定理（全部无 `sorryAx`，仅 `propext`/`Quot.sound`）：

- 父链：`parentChain_head`、`parentChain_sound`（成员都有 CapRecord）、`parentChain_length_le`（长度 ≤ 燃料）、`auditChain_sound`、`auditChain_length_le`（≤ `capId + 1`）、`auditChain_last`（末端为查询 CapId）。
- 完备性：`lastParentNone_getLast`、`lastParentNone_cons_of_tail`、`parentChain_nonempty`、`parentChain_succ_of_done`（完成的链不受额外燃料影响）、`parentChain_done_add`、`parentChain_complete`（`WellFormed` + 燃料 `c+1` ⇒ 末项无父）、`auditChain_root_parent_none`（链首/根无父）。
- 错误/成功：`audit_invalid`（无记录 → `InvalidCap`）、`audit_not_held`/`audit_not_held_other`（未由调用者 HeldBy → `NotHeld`）、`audit_ok_held`（成功 ⇒ 记录存在且 `HeldBy(caller)`）。
- 结果：`audit_ok_fields`（链、created_at、位置历史、对象事件与模型定义一致）、`audit_dead_target_ok`（目标已销毁仍成功）、`audit_ok_creation_mem`（created 列表项对应链成员与 `created_at`）。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/AuditQuery.lean
```

本切片无 `#eval` 锚；证据为 `lake build` 与公理审计。

边界：父链完备性以 `WellFormed`（W2：父 `<` 子）为前提；非良构状态、`origin`/跨节点
代理根、内容摘要、完整 §13.1 事件载荷、时钟推进、拒绝事件与 Rust 细化不覆盖；查询
结果与 `WorldOk`/`W15` 为独立模型，未证明联合查询正确性。

## 2026-11-27 Audit 对象身份修复

[修复报告](../archive/reports/2026-11-27-lean-audit-object-identity.md)纠正 11-25
Audit/AuditQuery 模型的类型丢失：COSIR 各类 ID 独立分配，Segment(1) 与 Namespace(1)
不能共享历史或存活位。`AuditKind.objectCreated/objectDestroyed` 的参数、
`Audit.State.objects` 的键、对象创建/销毁操作与 `objectEvents` 查询参数现均为
`Formal.Object`，移除非单射的 `objectId : Object → Nat`，`audit` 直接按 `cap.obj` 查询。
这是 Lean 模型参数类型修正，不是机器 ABI 或 Rust API 变更。

新增跨对象存活位隔离、查询事件健全性/双向成员对应、成功 audit 结果隔离共五条定理；
Audit 现 21 条、AuditQuery 现 23 条，前述 19/20 条为 11-25 基线。
`Checks/AuditQuery.lean` 含七个回归，覆盖同编号异类对象、同类异编号、无匹配、
无关事件排除、跨类型销毁，以及两个 bootstrap 根 Cap 的查询；保留原 EventId 与信封。
只覆盖当前 `Formal.Object` 枚举，Device、完整载荷及联合不变量仍不覆盖。

## 2026-12-04 DG-3 配额映照边界

[DG-3 后继](../docs/superpowers/reports/2026-12-04-dg3-remaining-quotas.md)新增的
`FrameRegistry.table_root/root_domains`（前序为 `table_spaces`）/每域 128 表帧、`OpenFiles.owner_limit`/owner 局部句柄
映射、会话与 pending fork 预留上限、审计域累积预算均**没有 Lean 对应字段或定理**。
`Formal.Memseg` 的 `Owner.table` 只表达表帧的 W6 类别与抽象释放，不包含费用域、
多级页表分配/回滚、TLB 确认或全局/局部配额判据；`Formal.Audit` 也不因此证明
域预算、内核保留或进展公平性。OFD holder 位与句柄复用不是能力模型的自动推论。
本次证据只来自报告所列 host/QEMU 检查；计数形状随后由 `Formal.Quota` 部分覆盖，
但完整生产映照与公平性证明继续开放。

## 2026-12-05 Quota 配额计数切片

[DG-3](../docs/superpowers/specs/2026-12-03-dg3-quota-audit.md)要求逐资源计量、共享计费、超限隔离与生命周期守恒。
`Formal.Quota` 给出**双域 + 一个全局计数**的最小参考模型：`admitA/admitB` 在
“本域余量且全局余量”同时满足时增加使用量，`releaseA/releaseB` 在回退不越界时减少，
`transfer` 把已计费单位从 A 移到 B 且不改全局总数。`WellFormed` 同时约束两个域与全局上限。

13 条定理：

- 成功结果：`admitA_success`、`releaseA_success`、`transfer_success` 钉住精确字段变化。
- 不变量：`admitA_preserves`、`admitB_preserves`、`releaseA_preserves`、
  `releaseB_preserves`、`transfer_preserves` 保持 `WellFormed`；`empty_wellformed` 是零态锚。
- 守恒与增长：`transfer_conserves`（A+B 总和不变）、`transfer_keeps_global`（全局不变）、
  `only_admit_grows_global`（非空准入是唯一全局增长）、`release_does_not_create`
  （释放不增加全局）。

`Checks/Quota.lean` 审计全部 13 条：成功/守恒类仅 `propext`/`Quot.sound` 或无公理；
保持类另含 `Classical.choice`（来自分情况证明，不是 `sorryAx`），已如实登记。

映照边界：

| Lean | 生产实现 | 限制 |
|---|---|---|
| `usedA/limitA`、`usedB/limitB` | 能力空间的 Task/Capability、映射页、IPC 队列计数；OFD/会话预留 | 只表达两个域；生产域数动态，未证明列表级守恒 |
| `globalUsed/globalLimit` | IPC 队列 32、OFD 9、页表帧 256 等全局上限 | 具体资源未逐项建模，未绑定真实结构字段 |
| `admit/release` | `stab4` 创建/映射/发送前准入与销毁/接收/退出释放 | 未证明与 Rust 代码逐步精化；并发准入未建模 |
| `transfer` | 共享对象/额度转移的参考语义 | 当前内核没有一一对应的单一转移原语，不能当作已实现 |
| 审计预算 | `audit` 域预算与内核保留 | 追加式消耗、导出/保留策略与公平性未建模 |

不覆盖：三域以上、并发、CPU/设备/磁盘/网络计量、审计导出、进展公平与期限。
本切片不关闭 DG-3、G7 或 7-A/7-C，也不改变任何阶段勾选。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Quota.lean
```

### 2026-12-05 多域扩展：`Formal.QuotaPool`

`Formal.Quota` 只覆盖两个域。`Formal.QuotaPool` 用 `used : List Nat` 表示任意域数，
`limit` 为每域上限，`globalUsed` 与 `total used` 在每条成功迁移后保持一致；
`allLe used limit` 表达每域不超限。`admit`/`release` 按索引更新一个域并同步全局计数。

15 条定理：

- 索引与求和：`getAt_le_total`（任一域用量不超过总和）、`getAt_allLe`（任一域不超限）、
  `total_setAt`（单域替换后的总和公式）、`getAt_setAt_other`（另一索引替换不影响查询）。
- 列表更新：`allLe_setAt`（替换值合法则每域仍不超限）。
- 状态：`empty_wellformed`、`admit_total`（总和恰增 n）、`admit_preserves`、
  `release_total`（总和恰减 n）、`release_preserves`。
- 转移：`transfer_success`、`transfer_total`（A+B 总和不变）、`transfer_keeps_global`
  （全局计数不变）、`transfer_preserves`（目标无余量或同域时拒绝）。
- 全局：`only_admit_grows_global`（非空准入是唯一增长）、`release_does_not_create`。

`Checks/QuotaPool.lean` 审计全部 15 条，依赖仅为 `propext`/`Quot.sound`，
无 `Classical.choice`、`sorryAx` 或 native 求值。`#eval` 覆盖合法准入/释放/转移、
域上限拒绝、全局上限拒绝、同域拒绝、转移超额与越界索引。

生产常量锚（`arch/x86_64/kernel/src/bootstrap.rs`、`arch/x86_64/kernel/src/frames.rs`，由 host 测试
`bootstrap::quota_mapping_tests::quota_limits_match_formal_mapping` 钉住）：
Task/空间 8、Capability/空间 64、映射页/空间 1536、段帧/空间 1536、IPC 队列/空间 16、
IPC 全局 32、页表帧/空间 128/全局 256、表根 64、审计全局 16384/内核保留 1024/
单域 14336。这些是数值锚，不是字段或操作的精化证明。

边界：不建模并发、审计追加语义、CPU/设备/磁盘/网络计量或具体内核字段；
`used` 列表长度也不与真实能力空间表绑定。
本切片不关闭 DG-3/G7。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/QuotaPool.lean
```

### 2026-12-05 恢复去重：`Formal.RecoveryDedup`

`Table = List (Nat × Entry)`，`Entry` 为 `pending` 或 `done result`。`begin` 仅在 id
不存在时插入 pending；`complete` 仅把 pending 改为 done，已完成结果不可覆盖；
`replay` 对日志逐项调用 `complete`，已完成项跳过。

27 条定理：

- 查询：`lookup_cons_same`/`lookup_cons_other`；`query_absent`（NotFound）、`query_pending`（InProgress）、`query_done`（Complete result）、`query_begin_new`、`query_complete_result`、`query_replay_done`（重放后查询仍返回已完成结果）。
- begin：`begin_success`（原表无该 id 且新表为 pending）、`begin_twice`（再次 begin 失败）、
  `begin_other`（其他 id 查询不变）。
- complete：`complete_of_pending`（pending 必可完成）、`complete_success`（原为 pending、
  新为 done result）、`complete_done_none`、`complete_twice`（第二次完成失败）、
  `complete_absent`（无 pending 不能完成）、`lookup_complete_other`（其他 id 查询不变）、
  `complete_preserves_absent`（缺失项保持缺失）。
- 稳定性与重放：`completed_stable_begin`（其他 id 的 begin 不改变已完成项）、
  `complete_preserves_done`（其他 id 的完成不改变已完成项）、
  `replay_preserves_done`（任意日志重放后已完成结果不变）、
  `replay_done_noop`（日志项在表中都已是同一结果时 replay 为空操作）、
  `replay_preserves_absent`（缺失项重放后仍缺失）、
  `complete_none_after_replay`（原先不能完成的结果重放后仍不能完成）、
  `replay_append`（先重放前缀再重放后缀等于一次重放整段日志）、
  `replay_idempotent`（同一日志重放两次等于一次）、
  `replay_after_crash`（崩溃前重放前缀后，再重放整段等于只重放剩余后缀）。

`Checks/RecoveryDedup.lean` 审计全部 27 条，仅依赖 `propext`/`Quot.sound`，
无 `Classical.choice`、`sorryAx` 或 native 求值。

边界：不建模 WAL 字节/CRC、崩溃点与持久前缀的选择、持久化/fsync、`Unknown` 重试
窗口、服务重启 epoch、并发客户端、真实副作用或 `RequestLog` 字段；`replay` 只覆盖
已提交为 done 的日志项，冲突结果被跳过而非检测。本切片不关闭 DG-5/7-G。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/RecoveryDedup.lean
```

### 2026-12-05 Unknown 状态：`Formal.RecoveryUnknown`

`Entry = pending | done result | unknown`。`markUnknown` 只把 pending 改为 unknown；
`settle` 只把 unknown 改为 done，pending 不能直接结算。`Query` 为
`notFound | inProgress | unknown | complete result`。

11 条定理：

- 查询投影：`lookup_cons_same`/`lookup_cons_other`。
- 状态迁移：`mark_unknown_success`（原 pending、新 unknown）、`settle_success`
  （原 unknown、新 done result）、`settle_pending_none`（pending 不能直接结算）。
- 查询：`query_absent`、`query_pending`、`query_unknown`、`query_done`、
  `query_after_mark`、`query_after_settle`。

`Checks/RecoveryUnknown.lean` 审计全部 11 条，仅依赖 `propext`/`Quot.sound`，
无 `Classical.choice`、`sorryAx` 或 native 求值。

边界：不建模崩溃时哪些 pending 应转为 unknown、并发标记/结算、WAL 持久化、
真实副作用或 `RequestLog` 字段；`markUnknown` 是监督者动作的参考语义。
本切片不关闭 DG-5/7-G。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/RecoveryUnknown.lean
```

### 2026-12-05 WAL 顺序与崩溃点：`Formal.RecoveryWAL`

前两片只给出请求表和 `Unknown` 的状态机，没有持久前缀、崩溃点、epoch 或副作用
对象。本片把 DG-5-1 的日志顺序与重启恢复纳入最小参考模型：`Record` 对应
`Instance`/`Admit`/`Effect`/`Result` 记录，`Log` 为 append-only 列表，列表位置即
段内顺序（**不绑定** `seq u64`、`PWLR` 字节布局或 CRC）。崩溃只保留
`durablePrefix log n`；恢复从该前缀重建请求表与副作用账本，再重放其余记录。

请求表 `Entry` 为 `admitted`（Admit 无 Effect）、`effected`（Effect 无 Result）、
监督者显式 `unknown`、`done`。`query` 映射：缺失 → `notFound`，admitted →
`inProgress`，effected 与 unknown → `unknown`，done → `complete`。所以
“副作用已发生、结果未记录”的窗口在查询上就是 `Unknown`，与 DG-5 的出口一致。

| Lean | DG-5-1 / host `RequestLog` | 说明与限制 |
|---|---|---|
| `Record {epoch,id,kind}` / `Log` | `Instance`/`Admit`/`Effect`/`Result` 记录 | `kind` 载荷（op/arg_hash/status/value/effect bytes）抽象为 `Nat`；不建模字节、校验和、段头 |
| 列表位置 | `seq u64` 段内单调序号 | 顺序由 append 列表位置表示；不证明 u64 续接、溢出或段切换 |
| `append` / `durablePrefix` | `WalWriter::append` / 重启扫描到的已提交前缀 | `append_prefix`、`append_getLast`、`append_length`；尾部坏记录丢弃与中部 fail-closed 未建模 |
| `admitEntry` / `markEffected` / `markDone` | `RequestLog` 的 `admit`/`effect`/`complete` | 重复 Admit、重复 Effect、已完成结果再次 Result 均不改表；不建模 `Conflict` 参数比较 |
| `Entry` / `Query` | `RequestState` / `QueryResult` | admitted → `InProgress`，effected 与 unknown → `Unknown`，done → `Complete`；`Retired`/保留窗口未建模 |
| `effectsStep` / `Effects` / `effectsOf` | 实际副作用对象与 `Effect` 重放 | 以 `ClientRequestId → Option value` 的函数账本表示，天然每 id 至多一个副作用；不绑定 Store/FileObject 身份或部分写入 |
| `lastEpoch` / `nextEpoch` / `startInstance` | `Instance` 记录、`instance_epoch` | 每次启动 epoch 严格大于历史记录；不建模 u32 耗尽、段头原地更新或管理器发布 |
| `raiseAck` / `raiseAcks` | `ASYNC_CONFIRM` 的每 cookie 水位 | 低于当前水位被拒绝且不改变；任意成功序列水位单调；不建模表项回收、`Retired` 或 reclamation |
| `confirm` / `recoverAck` | 内存占位；持久水位见下节 `KIND_ACK` | 旧的“仅内存、重开清零”只适用未接确认持久化的旧片；`open`/`attach`/压实切换路径由 `scanAcks` 恢复水位 |
| `CrashPoint` / `crashPrefix` | 注入矩阵中的受理/副作用/结果/回复/确认窗口 | `preAdmit`、`postAdmit`、`postEffect`、`postResult`、`postReply`、`postConfirm` 的固定载荷锚；不建模 fsync 顺序或真实掉电 |

66 条定理（波次1 的证据；波次2 将其扩展到 108 条，公理审计见
`Checks/RecoveryWAL.lean`）：

- 顺序与前缀：`append_prefix`、`append_getLast`、`append_length`、
  `durablePrefix_length`、`durablePrefix_append`；`replayTable_append`、
  `rebuild_append`，以及 `crash_prefix_recovery`（恢复持久前缀再重放剩余记录 =
  直接重建整段日志）。
- 重放与去重：`stepTable_preserves_done`、`replayTable_preserves_done`（已完成
  结果在任意后续记录重放后保持）；`lookup_admitEntry_*`、`lookup_markEffected_*`、
  `lookup_markUnknown_*`、`lookup_markDone_*` 钉住重复/跨 id 的投影。
- 查询一致性：`query_absent`/`query_admitted`/`query_effected`/
  `query_unknownEntry`/`query_done`、`done_query_epoch_agnostic`（按
  `ClientRequestId` 查询，不因记录 epoch 不同而改变）、`markUnknown_query`、
  `settle_query`、`query_stable_done`；六个崩溃点的
  `crash_preAdmit_query`…`crash_postConfirm_query`。
- 副作用不重复：`applyEffect_keeps_existing`、`applyEffect_idempotent`、
  `effectsOf_append`、`replayEffects_append`、`effects_of_mem`、
  `effectsOf_idempotent`（`effectsOf (log ++ log) = effectsOf log`，重放整段不产生
  第二个副作用）、`crash_postEffect_replay_no_duplicate`。
- epoch：`epoch_le_lastEpoch`、`nextEpoch_fresh`、`nextEpoch_gt`、
  `lastEpoch_append_eq`、`nextEpoch_append_ge`、`startInstance_epoch_strict`、
  `startInstance_fresh`。
- 确认水位：`raiseAck_success`、`raiseAck_nondec`、`raiseAcks_nondec`、
  `confirm_keeps_log`、`confirm_keeps_durable_prefix`、`recoverAck_zero`。

公理依赖：66 条中 6 条无公理、50 条仅 `propext`、10 条 `propext` + `Quot.sound`；
**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/RecoveryWAL.lean
```

边界：本片是**模型证据**，不是精化证明，不绑定 WAL 字节格式、CRC、fsync/持久化
顺序、真实掉电、段切换或重复崩溃矩阵；不建模并发客户端、真实 `RequestLog` 字段、
资源回收/压实、Gate 投递、外部对端或副作用的部分写入。`confirm` 只是“不写日志”
的占位，真实 `ASYNC_CONFIRM` 校验未建模。本片不关闭 DG-5，不勾选 7-G。

### 2026-12-05 波次2：`KIND_ACK` 持久水位、压实视图与 `PWSW` 两槽切换

[DG-5-2d-3f 契约](../docs/superpowers/specs/2026-12-05-dg5-wal-ack-switch.md) 把确认水位
从内存改为段内持久，并冻结两段压实的原子发布/恢复。`Formal.RecoveryWAL` 在原有
崩溃窗口模型上新增该机制的最小参考语义，不改 Rust。

| Lean | DG-5-2d-3f / host `switch.rs`、`requests.rs` | 说明与限制 |
|---|---|---|
| `Kind.ack cookie nextSeq` / `ackRecord` | `KIND_ACK=5`；`client_cookie` + `next_seq` | 记录头/负载字节、CRC、version 不建模；0 cookie/0 水位由 `applyAck` 拒绝 |
| `scanAcks` / `recoverAcks .open/.attach` | 重开扫描并入水位表；`attach`/`open` 都保留水位 | 以日志顺序折叠；不建模 16 槽上限、实际 `TableFull` 失败或段头字节 |
| `applyAck` / `scanAcks_append_ack_success` | 同一 cookie 水位单调；回退/0 值 fail-closed | 证明追加后的水位不减且目标 cookie 等于新值；不建模真实损坏日志的中部 fail-closed |
| `reclaimView` / `viewQuery` / `restoreView` | 扫描后移除 `seq < watermark` 的已结算项 | 函数式查询视图，不物理删除记录；单 cookie 投影（真实表键为 `(cookie, seq)`） |
| `AdmitResult.retired` / `admitView` | 已确认旧序号再受理返回 `Retired` | 证明 retired 不改表、旧 id 不会被当作 `New` 重新受理 |
| `compactTarget` / `compactTarget_preserves_ack` | `compact_into` 在目标段写回水位 | 目标按“源日志前缀 + Ack”建模，不是字节压实；不建模跟踪记录裁剪或容量失败 |
| `compactTarget_retired` | 目标段重开后旧 id `Retired`/`NotFound` | 证明目标 `restoreView` 水位为压实水位，旧 seq 查询 `NotFound`、再受理 `Retired` |
| `Slot` / `ControlBlock` / `SwitchState` | `PWSW` 16 B 控制块与两段槽 | `active`、`generation`、`valid` 抽象；无 magic/version/CRC 或真实扇区原子性 |
| `staged` / `commitControl` / `publish` | 先写目标段并重扫，再写控制块 | `publish` 以“目标有效 + 控制块有效”为前提；撕裂目标尾部与重扫校验抽象为调用方前置 |
| `tornBlock` / `chooseSlot` / `attach` | 控制块全零/撕裂退回 slot 0 | 有效控制块但目标段打不开时 `attach = none`（fail-closed），不回退旧段 |
| `publish_keeps_old_slot` | 切换后旧段可解析但不再活动 | 旧段字节保留；保留期限/物理销毁/清理未建模 |
| `switchCrash_retired` | 切换崩溃前缀不复活旧身份 | 发布前/后、控制块撕裂、发布后四种前缀都保持旧 seq `Retired`/`NotFound`；不建模真实掉电 |

本波新增 42 条定理（总计 108 条）：

- `KIND_ACK` 与扫描：`scanAcks_nil`、`scanAcks_append`、`applyAck_success`、
  `applyAck_nondec`、`scanAcks_append_ack`、`scanAcks_append_ack_success`。
- 压实视图与回收：`reclaimView_below`、`reclaimView_at_or_above`、
  `viewQuery_lookup`、`viewQuery_reclaimView_below`、
  `viewQuery_reclaimView_at_or_above`、`admitView_retired`、
  `admitView_retired_no_new`、`restoreView_of_scan`、
  `restoreView_retired_identity`、`restoreView_above`、
  `compactTarget_retired`、`compactTarget_preserves_ack`、
  `rebuild_append_ack`、`effectsOf_append_ack`。
- 持久水位恢复：`open_preserves_ack`、`attach_preserves_ack`、
  `recoverAcks_same`、`recoverAcks_watermark`。
- 两槽切换：`chooseSlot_valid`、`chooseSlot_torn`、`staged_slots_target`、
  `staged_keeps_other_slot`、`attach_staged_old`、`attach_torn`、
  `attach_published`、`attach_valid_missing`、`publish_keeps_old_slot`、
  `publish_control`、`switchStart_chooseSlot`、`switchStart_attach`、
  `switchCrash_afterStage_attach`、`switchCrash_torn_attach`、
  `switchCrash_published_attach`、`switchCrash_retired`。

公理依赖（108 条）：10 条无公理、81 条仅 `propext`、17 条 `propext` +
`Quot.sound`；**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/RecoveryWAL.lean
```

边界：本波仍是**模型证据**，不是精化证明。不绑定 `PWSW`/`PWLR` 字节、CRC、
扇区原子写、`fsync`/持久化顺序或真实掉电；目标段重扫通过、16 槽上限、物理压实与
旧段清理都是抽象前置或未建模。请求表按单一 cookie 的序号视图建模，未覆盖多 cookie
同表并发、服务实际接线、跨进程重启或整机断电。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-08 波次3：双 bank 控制块、恢复一致性与确认原子性

波次2 的模型与 [DG-5-2d-3f 契约](../docs/superpowers/specs/2026-12-05-dg5-wal-ack-switch.md)
及 host 实现（`prima-runtime/src/recovery/switch.rs`、`requests.rs`）存在三处偏差，
波次3 修正并补齐确认路径的原子性与水位表上限，共 83 条新定理（总计 191 条）。

**偏差 1：撕裂控制块退回槽 0。** 波次2 用单个 `ControlBlock` 的 `valid` 位建模，
`valid = false` 时 `chooseSlot` 解析为 `fallbackSlot`。host 契约是**两个 16 B 银行**：
发布只写“非最新”银行，撕裂最新银行时读者退回**上一已提交银行**，两银行均不可读
则 fail-closed。退回槽 0 会重新打开半写的压实目标段（2026-12-05 并行批次的只读
复核已在 host 侧修复该行为）。波次3 的 `Bank`/`BankPair`/`readControl`/`chooseActive`/
`nextBank`/`publishBanks` 建模该语义；波次2 的单 bank 定义与定理保留为历史锚，
`torn_block_wave2_resolves_to_fallback` 明确登记其偏差。

| Lean | host `switch.rs` | 说明与限制 |
|---|---|---|
| `Bank {active, previous, generation}` / `Bank.shape` | `SwitchControl` / `write_bank` 拒绝条件 | `previous ≠ active`、`generation ≠ 0`；字节、magic、version、CRC 不建模 |
| `BankBytes.zero/valid/corrupt` | `read_bank` 的全零与无效形式 | magic/version/CRC/形状错误合并为单一不可读状态，不区分失败原因 |
| `readControl` | `read_control` | 最新有效银行胜出；全零 → `empty`；非零无可读银行或两银行代次相等 → `torn` |
| `chooseActive` | `choose_active` | `torn` → `none`，绝不回退；回退会复活已确认身份 |
| `nextBank` / `publishBanks` | `next_bank` / `compact_and_publish` | 代次必须严格递增（否则 `BadSequence`）；写另一个银行；`torn` 拒绝发布 |
| `publishSegment` | 目标段重扫校验后才写银行 | 重扫失败（`CorruptTail`）不发布控制块 |
| `attachBanks` | `attach_active` | `torn` → `none`，不回退旧段 |

**偏差 2：恢复时静默回收未结算请求。** `requests.rs::restore` 在扫描后逐项检查：
水位内的 `Complete`/`Unknown` 移除，水位内的 `Admitted`/`EffectPending` 视为段自相
矛盾并返回 `Corrupt`（不截断、不修复）。波次2 的 `reclaimView` 把**所有**低于水位的
id 映射为 `notFound`，会静默退休在途请求。波次3 的 `reclaimOk`/`restoreChecked`
保留 fail-closed 义务，`restoreChecked_never_retires_unsettled` 对任意日志成立。

**偏差 3：续发水位暴露原始确认值。** `RequestLog::watermark` 返回
`max(已受理最大序号 + 1, acknowledged)` 且不小于 1（未确认客户端从 1 续发）；
波次2 的 `restoreView.watermark` 直接给出 `a cookie`（未确认为 0）。波次3 的
`resumeWatermark` 建模该规则并证明不倒退、已受理序号恒低于水位。

| Lean | host `requests.rs` | 说明与限制 |
|---|---|---|
| `Entry.settled` / `reclaimOk` | `restore` 的扫描后一致性检查 | 水位内未结算 ⇒ 整体 `Corrupt` |
| `restoreChecked` | `restore` 的失败出口 | 扫描失败或一致性失败一律 `none`，不产生部分视图 |
| `maxSeq` / `resumeWatermark` | `watermark` | `max(maxSeq + 1, max ack 1)`；不建模 `u64::MAX` 序号耗尽 |
| `reclaimTable` | `acknowledge` 的 `*slot = None` | 物理移除水位以下表项 |
| `ackPrecheck` / `acknowledge` | `acknowledge` | 预检（cookie 非 0、单调、**不部分回收**）→ 追加 `Ack` → 更新内存；`appendOk` 为调用方前置，不建模 `Wal(Full)` 触发 |
| `AckSlots` / `recordAck` | `record_ack` / `MAX_ACKNOWLEDGED_CLIENTS = 16` | 0 值与回退为损坏；新 cookie 需空槽，无空槽 `TableFull`；成功不增长度 |
| `publishEpoch` / `openLog` / `attachLog` | `open` / `attach` | `max(requested, previous + 1)`，绝不复用已发布代次；`open` 追加 `Instance`，`attach` 不追加、不发布 |

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/RecoveryWAL.lean
```

公理依赖（191 条）：18 条无公理、131 条仅 `propext`、42 条 `propext` + `Quot.sound`；
**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。

边界：本波仍是**模型证据**，不是精化证明。不绑定 `PWSW`/`PWLR` 字节、CRC、扇区
原子写、`fsync`/持久化顺序或真实掉电；请求表仍按**单一 cookie 的序号视图**建模，
host 表键 `(client_cookie, client_seq)` 的多 cookie 同表并发、按 cookie 的水位投影与
回收、`MAX_TRACKED_REQUESTS = 16` 的请求表上限均未覆盖；`open` 的 u32 溢出、尾部坏
记录丢弃与中部 fail-closed 的区分、服务接线、跨进程重启与整机断电未建模。
本波不关闭 DG-5，不勾选 7-G。

### 2026-12-08 波次4：多 cookie 请求表键重构

波次1–3 的 `Table` 以**裸客户端序号**为键（`List (Nat × Entry)`），隐含「同一序号
即同一请求」。host 的请求表以完整 `ClientRequestId = (client_cookie, client_seq)`
为键（`requests.rs`），每个 cookie 有独立确认水位，且 `MAX_TRACKED_REQUESTS = 16`
的槽数组由**所有 cookie 共享**——单 cookie 视图无法表达其中任何一条。

波次4 做**原地键重构**：新增 `ReqId {cookie, seq}`，`Table := List (ReqId × Entry)`，
波次1–3 的全部操作（`lookup`/`admitEntry`/`markEffected`/`markUnknown`/`markDone`/
`stepTable`/`rebuild`/`query`/副作用账本）按新键重写。定理数 191 → **216**（+25）。
未采用并行命名空间方案：两份模型会各自漂移，而键类型是根因。

| Lean | host `requests.rs` | 修正前 |
|---|---|---|
| `ReqId` / `Table := List (ReqId × Entry)` | `ClientRequestId` | 键为裸序号，同序号即同一请求 |
| `reclaimView t a` / `reclaimOk t a` | `client_seq < acknowledged_next(acknowledged, client_cookie)` | 用单一水位判断/检查所有表项 |
| `reclaimTable t cookie watermark` | `acknowledge` 的 `*slot = None` | 按序号回收，会清掉其它 cookie 的表项 |
| `maxSeq t cookie` / `resumeWatermark t a cookie` | `watermark(client_cookie)` 先按 cookie 过滤 | 全表最大序号抬高每个 cookie 的续发点 |
| `ackPrecheck` | `acknowledge` 的水位内结算检查 | 其它 cookie 的未结算表项会误拒本 cookie 的确认 |
| `admitView` / `retired` / `ackOf` | `admit` 的 `client_seq < acknowledged_for(client_cookie)` | 按单一水位判退休；cookie 0 保留未建模 |
| `admitBounded` / `maxTrackedRequests` | `MAX_TRACKED_REQUESTS = 16` 全局槽数组 | 未建模 |

只有换成对键后才能陈述的性质：`two_cookies_same_seq`（两 cookie 同序号共存）、
`settle_one_cookie_keeps_other`、`reclaimView_other_cookie`、
`lookup_reclaimTable_other_cookie`、`ackPrecheck_ignores_other_cookie`
（另一客户端的未结算请求不阻塞本客户端确认——波次3 的单水位预检会误拒）、
`resumeWatermark_other_cookie`、`acknowledge_keeps_other_cookie`、
`admitBounded_budget_is_global` / `full_table_rejects_new_cookie`
（16 槽是全局预算而非按 cookie 配额）、`reserved_cookie_retired`、
`compactAcks_single_cookie`（压实为每个 cookie 各写一条 `Ack`）。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/RecoveryWAL.lean
```

公理依赖（216 条）：19 条无公理、154 条仅 `propext`、43 条 `propext` + `Quot.sound`；
**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。

边界：仍是**模型证据**而非精化证明。共享槽预算已建模，但槽的物理布局、`TableFull`
在服务层的传播与压实触发时机未建模；`admitBounded` 只建模「有无空槽」的判定，
不建模 host 先写段再改内存的顺序。序号 `u64` 溢出、`open` 的 u32 溢出、尾部坏记录
丢弃与中部 fail-closed 的区分、跨进程重启与整机断电仍未建模。本波不关闭 DG-5，
不勾选 7-G。

### 2026-12-08 波次5：恢复期 fail-closed 与结算迁移对齐

波次1–4 相对 host `requests.rs` 仍有三处偏差，本波**原地修正**（不新增并行命名
空间），定理数 216 → **253**（+37）。

| # | 偏差 | host | 修正前 |
|---|---|---|---|
| 1 | 结算迁移 | `complete` 接受 `Admitted` **或** `EffectPending` | `markDone` 只结算 `effected`/`unknown`，受理后直接完成的日志重放成 `inProgress` |
| 2 | 显式未知 | `unknown` 写带 `FLAG_UNKNOWN` 的 `Result` 记录 | `Kind` 无对应构造子，显式未知重放成 `complete`——契约禁止的唯一答案 |
| 3 | 孤儿记录 | `apply_record` 对无 `Admit` 的 `Effect`/`Result` 返回 `Corrupt` | `stepTable` 静默忽略，损坏日志被重建成「忘记已完成副作用」的表 |

- 结算：`markDone` 现从 `admitted`/`effected`/`unknown` 结算到 `done`，`done` 仍不
  被重写（`settle_query_from_admitted`、`settle_query_from_effected`、
  `markDone_keeps_done`、`markUnknown_keeps_done`）。
- 显式未知：新增 `Kind.unknown` / `unknownRecord`，接入 `stepTable`、`effectsStep`、
  `scanAcksStep`（`rebuild_unknown_query`、`unknown_requires_effect`、
  `settle_after_unknown`、`unknown_keeps_effects`）。
- 孤儿记录：`needsEntry`/`orphanStep`/`orphanFreeAux`/`orphanFree`/
  `stepChecked`/`rebuildChecked`；`foldl_stepChecked` 证明受检重放**恰好**是良构后缀
  上的 `rebuild`、否则 `none`，两份语义不会漂移；`orphanFree_prefix` /
  `orphanFree_durablePrefix` / `rebuildChecked_durablePrefix` 证明良构是前缀性质；
  `restoreStrict` 把孤儿检查与波次3 的水位一致性检查合取，
  `restoreStrict_agrees_with_restoreChecked` 证明新义务只会减少成功结局。
- `previous_epoch`：host 只对 `Instance` 记录取最大代次，模型 `lastEpoch` 对所有记录
  取最大值；新增 `instanceEpoch` 及 `instanceEpoch_append`、`instanceEpoch_le_lastEpoch`、
  `lastEpoch_le_of_bound`、`lastEpoch_eq_instanceEpoch_of_dominated`、
  `instanceEpoch_ignores_result`、`open_floor_below_result_epoch`、
  `instanceEpoch_append_instance`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/RecoveryWAL.lean
```

公理依赖（253 条）：19 条无公理、189 条仅 `propext`、45 条 `propext` + `Quot.sound`；
**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**；`sorry` 计数 0。

边界：仍是**模型证据**而非精化证明。本波登记两处与 host 的**已知差异**且未消除：
（1）host `apply_record` 对 `Result` 记录无条件覆盖状态（含已 `Complete` 的表项），
模型保留「`done` 不被重写」——只在 live API 无法产生的日志上分歧，契约要求「有 Result
的请求只服务查询」，模型取更强一侧；（2）host 在无 `Instance` 记录时把
`previous_epoch` 回退到段头代次，模型未建模段头。槽的物理布局、`TableFull` 服务层
传播、压实触发时机、序号 `u64` 溢出、`open` 的 u32 溢出、尾部坏记录丢弃与中部
fail-closed 的区分、跨进程重启与整机断电仍未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-08 波次6：请求表槽物理布局

波次1–5 把请求表建模为无序 `List (ReqId × Entry)` 加**计数**上限（`admitBounded`）。
host 的请求表是固定数组 `entries: [Option<Entry>; MAX_TRACKED_REQUESTS]`：表项占用
槽下标，`admit` 取**第一个空槽**、无空槽即 `TableFull`，`apply_record` 重放用同一
分配器，`find`/`slot` 返回**第一个**匹配下标，`acknowledge` 原地清空匹配槽而不移动
任何表项。本波新增槽模型并证明它与列表模型逐步一致，定理数 253 → **325**（+72）。

| Lean | host `requests.rs` |
|---|---|
| `SlotRow` / `Slots` / `toSlots` | `entries: [Option<Entry>; 16]` |
| `slotAt` / `writeSlot` | 下标读写 |
| `findSlot` / `freeSlot` / `hasFree` | `find`/`slot`、`position(\|e\| e.is_none())` |
| `insertAtFree` / `admitSlots` | 首空槽分配与 `TableFull` |
| `updateSlots` / `applySlots` / `applySlotsStep` | `apply_record` 的原地迁移与重放 |
| `clearSlots` / `usedSlots` | `acknowledge` 原地清槽、占用槽数 |

- 容量与占用：`toSlots_length`、`usedSlots_toSlots`、`hasFree_toSlots`、
  `toSlots_full_of_budget`、`toSlots_room_of_below`、各操作的 `*_length`。
- 首空槽与不移动：`freeSlot_spec`、`findSlot_spec`、`lookupSlots_of_findSlot`、
  `insertAtFree_preserves_occupied`、`updateSlots_preserves_other`、
  `findSlot_updateSlots`、`findSlot_writeSlot_free`、`findSlot_clearSlots_other`。
- 回收原地释放槽位：`lookupSlots_clearSlots_below/_other/_above`、
  `clearSlots_frees_slot`、`lookupSlots_clearSlots_toSlots`（与 `reclaimTable` 读起来
  完全一致）。
- 与列表模型逐步一致：`SlotsAgree`、`slotsAgree_*`、`foldl_applySlotsStep_agrees`、
  `rebuildSlots_agrees`——槽数组重放成功时读起来与 `rebuild` 完全一样。
- 重放 fail-closed：`applySlots_none_of_missing`、`applySlots_table_full`、
  `admitSlots_foldl_full`、`admitSlots_duplicate`。

复现（沙箱线程配额下 `lake build` 会因 `failed to create thread` 失败，用 `-j 1`
等价验证）：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean
elan run leanprover/lean4:v4.36.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/RecoveryWAL.lean
```

公理依赖（322 条，与 `Formal/RecoveryWAL.lean` 的 322 条定理声明一一对应）：
29 条无公理、225 条仅 `propext`、68 条 `propext` + `Quot.sound`；
**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**；`sorry` 计数 0。

审计口径修正（波次6 收尾）：首次提交时 `Checks/RecoveryWAL.lean` 有 325 行 `#print axioms`，
其中 4 条（`reclaimOk_of_all_settled`、`reclaimOk_forbids_unsettled`、`maxSeq_ge_mem`、
`resumeWatermark_gt_admitted`）在波次3 与波次4 两个主题分组中各出现一次，另有 1 条
`restoreView_other_cookie_kept` 未被审计。已补齐缺失项并去掉重复项，现审计条目与定理
声明一一对应、无重复无遗漏；公理依赖结论不变（仍只有 `propext`/`Quot.sound`）。
波次4/波次5 报告中的 216/253 为当时的**审计行数**口径。

边界：仍是**模型证据**而非精化证明。槽下标在服务 API 上不可观察，`SlotsAgree` 只约束
「容量 + 每个 id 读到的表项」，**不声明**模型数组与 host 数组下标一一对应（模型表头插、
host 首空槽追加）；下标级性质在槽模型内部成立并已证明。`applySlots` 的 `Result` 迁移
沿用波次5 决定（`done` 不被重写）。`TableFull` 服务层传播、压实触发时机、确认槽表
物理布局、序号 `u64` 溢出、`open` 的 u32 溢出、尾部坏记录丢弃与中部 fail-closed 的区分、
跨进程重启与整机断电仍未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-09 波次7：确认槽表与函数式水位表一致；数值边界 fail-closed

波次3–6 把确认水位建模成两份：无界函数式 `AckTable`（`scanAcks`/`applyAck`）与
host 固定 16 槽的 `recordAck`。波次3 只证了槽模型自身性质，没有桥接两者。本波补上
桥接，并闭合 host 显式处理的数值边界，定理数 322 → **380**（+58）。

| Lean | host `requests.rs` / `recovery.rs` |
|---|---|
| `slotCookie` / `findCookie_*` | 槽 cookie 读取与 `position` 查找 |
| `ackOfSlots` | `acknowledged_next` 的函数式视图（缺失 cookie 读 0） |
| `recordAck_agrees` | 槽表成功 ⇔ 函数式成功且读数一致 |
| `recordAck_none_functional_or_full` | 槽表失败 = 函数式拒绝 ∨ 16 槽已满 |
| `recordAck_existing_slot_stable` / `_fresh_first_empty` | 既有 cookie 槽位不变；新 cookie 落首个空槽 |
| `recordAck_keeps_cookie_present` | 成功从不覆盖或清空已占用槽（槽表无释放路径） |
| `applyAcks` / `foldRecordAck` / `ackOps` | 按日志顺序重放 `Ack` 记录 |
| `scanAcks_eq_applyAcks` / `scanAcks_agrees_slots` | 槽数组重放成功时读数与 `scanAcks` 一致 |
| `satNext` / `resumeWatermarkSat` | `watermark` 的 `saturating_add(1)` |
| `appendSeq` | `next_seq.checked_add(1)` 耗尽拒绝 |
| `publishEpochChecked` | `open` 的 `previous_epoch.checked_add(1)` 与代次地板 |

- 槽桥接：`recordAck_agrees`、`recordAck_none_functional_or_full`、
  `recordAck_nondec`、`recordAck_keeps_other_values`、`recordAck_full_general`；
  重放对应 `foldRecordAck_agrees`、`foldRecordAck_none_of_applyAcks_none`、
  `scanAcks_agrees_slots`。
- `u64` 饱和：`satNext_ge/gt/bounded/at_max/never_zero`；
  `resumeWatermarkSat_ge_ack/at_least_one/ge_maxSeq/gt_admitted/bounded/at_exhaustion`；
  `appendSeq_none_at_max/some_gt/some_le/none_iff`。
- `u32` 代次：`publishEpochChecked_none_at_max/none_iff/some_gt/some_ge_requested/
  never_reuses/bounded/eq`。

复现（沙箱线程配额下用 `-j 1`）：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean
elan run leanprover/lean4:v4.36.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/RecoveryWAL.lean
```

公理依赖（380 条，与 380 条定理声明一一对应）：32 条无公理、238 条仅 `propext`、
110 条 `propext` + `Quot.sound`；**无 `Classical.choice`、`sorryAx` 或 native 求值**；
`sorry` 0。初版两个查找引理复用完整 `simp` 引入过 `Classical.choice`，改为显式
`simp only`/`ite_true` 后消除并重核全部条目。

边界：仍是**模型证据**而非精化证明。`ackOfSlots` 把缺失 cookie 读 0，host
`acknowledged_next` 返回 1，差异由 `resumeWatermarkSat` 的 `max … 1` 覆盖；数值边界
用 `Nat` 加 `u32Max`/`u64Max` 常量表达，不建模机器字回绕；`publishEpochChecked`
假定 u32 入参。槽表没有释放客户端槽位的路径（与 host 一致），满后新 cookie 只有
`TableFull`；淘汰策略、`TableFull` 服务层传播、压实触发、字节级尾部/中部损坏区分、
跨进程重启与整机断电仍未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-09 波次8：字节级尾部丢弃、中部 fail-closed 与 `open` 重开

波次1–7 把日志当记录列表，明确不绑定 `PWLR` 字节与“尾部/中部损坏”的区分。本波把
host `recovery.rs::scan`/`WalWriter::open` 的字节级控制流纳入模型，定理数
380 → **423**（+43，含 2 条辅助引理）。

| Lean | host `recovery.rs` |
|---|---|
| `headerValid` / `shapeValid` / `parseRecord` | `parse_record` 的检查顺序（CRC 判决由 `crcOk` oracle 提供） |
| `classify` | `scan` 的分支顺序：空区、全零、短头、bad magic、解析结果 |
| `scanAux` | 扫描循环：尾部截断丢弃、中部错误、序号严格递增、visitor 失败 |
| `recordArea` / `zeroFrom` | `&bytes[32..capacity]` 与 `bytes[used..capacity].fill(0)` |
| `openModel` | `WalWriter::open`：容量检查、扫描、尾部清零、`next_seq` |

- 单步出口：`scanAux_empty/zeroTail`（干净、`tail=false`）、`scanAux_short/incomplete`
  （尾部丢弃）、`scanAux_badMagic/other`（fail-closed）、`scanAux_checksum_zero`
  （余区全零才丢弃）、`scanAux_checksum_nonzero`（中部校验错误）、
  `scanAux_badSequence`、`scanAux_visit_false`、`scanAux_parsed`。
- 不变量：`scanAux_bounds`（used/records 单调、上界、`used` 不变 ⇔ 无消费）、
  `scanAux_progress`（无消费保持 last；消费后 last 严格增大）；推论
  `scanAux_ok_*`、`scanAux_used_eq_iff_records_eq`、`scanAux_last_*`。
- `open`：`openModel_badCapacity/scanError/nextExhausted/ok_spec/noTail_bytes/
  used_bounds/prefix_unchanged/tail_suffix_zero`；`zeroFrom_*` 与
  `appendSeq_some_positive`。
- 复现与报告：[波次8 报告](../docs/superpowers/reports/2026-12-09-lean-wal-wave8.md)。
  公理依赖（423 条）：34 无、245 仅 `propext`、144 `propext`+`Quot.sound`；无
  `Classical.choice`/`sorryAx`/native，`sorry` 0。

边界：`crcOk` 是 oracle，不证明 CRC32C 计算；段头字节不在 `openModel` 内（波次9
补 `parseHeader`/`openSegmentModel`）；偏移/长度/序号用 `Nat` 表达，不建模机器字
回绕；真实扇区原子性、`fsync` 顺序与整机断电未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-09 波次9：32 B 段头解析与 `open` 段头尺寸更正

波次8 的 `openModel` 把段头偏移写成 40 B；host `SEGMENT_HEADER_BYTES = 32`
（40 B 是记录头）。本波更正为 `segmentHeaderBytes = 32` / `recordHeaderBytes = 40`，
并补段头模型，定理数 423 → **436**（+13）。

| Lean | host `recovery.rs` |
|---|---|
| `recordHeaderBytes` / `segmentHeaderBytes` | `RECORD_HEADER_BYTES=40` / `SEGMENT_HEADER_BYTES=32` |
| `parseHeader` | `parse_segment_header`：长度、`PWLG`、版本、`header_len`、CRC oracle、`segment_bytes ≥ 32` |
| `openSegmentModel` | `WalWriter::open`：段头校验 → 缓冲长度 → `openModel` |

- 段头出口：`parseHeader_short/badMagic/badVersion/badHeaderLen/badCrc/
  badSegmentBytes/ok/ok_bounds`；`Fault` 新增 `badVersion`。
- 组合：`openSegment_headerError/badLength/spec/ok_spec/used_bounds`；成功时
  `used = 32 + info.used`。
- 更正：波次8 `open` 锚由 `used=96/40` 改为 `88/32`，记录扫描/清零语义不变；
  全部 436 条审计与 135 条 `#eval` 锚重跑通过。
- 报告：[波次9 报告](../docs/superpowers/reports/2026-12-09-lean-wal-wave9.md)。
  公理依赖（436 条）：34 无、253 仅 `propext`、149 `propext`+`Quot.sound`；无
  `Classical.choice`/`sorryAx`/native，`sorry` 0。

边界：段头 CRC 仍是 oracle；`service_name`/`instance_epoch` 只解码；`openModel`
不重新解析段头（host `scan_segment` 会），假定同一缓冲无并发写。本波不关闭 DG-5，
不勾选 7-G。

### 2026-12-10 波次10：CRC32C 实现与段头编码往返

波次8–9 把记录/段头校验判决交给 oracle；本波按 host `recovery.rs::crc32c` 建模
位级 Castagnoli CRC（初值全 1、逐字节异或、每字节 8 次反射多项式步骤、末尾取反），
并把 `encode_segment_header` 纳入模型，定理数 436 → **465**（+29）。

| Lean | host `recovery.rs` |
|---|---|
| `crcPoly` / `crcBit` / `crcBits` / `crcByte` / `crcUpdate` / `crc32c` | `crc32c`：反射多项式 `0x82F63B78`，每字节 8 步，末尾取反 |
| `segmentHeaderCrcOk` / `recordCrcOk` | `parse_segment_header`（前 28 B）与 `parse_record`（前 36 B + 4 个零 + 负载）的真实判决 |
| `leBytes` / `encodeSegmentBase` / `encodeSegmentHeader` | `encode_segment_header`：magic/版本/头长/服务身份/epoch/容量 + 前 28 B CRC |
| `parseHeader_encode` | 编码后用真 CRC 解析回到原 `SegmentHeader` |

- CRC：`crc32c_nil`（空串 0）、`crc32c_check`（`123456789` → `0xE3069283`）、
  `crcUpdate_append`/`crc32c_append`、`crc32c_lt`（字节 < 256 ⇒ 结果 < 2^32）。
- 编码读回：`readU32_encode_0`、`readU16_encode_4/6`、`readU64_encode_8`、
  `readU32_encode_16/24/28`；`encodeSegmentHeader_length/take28`、
  `segmentHeaderCrcOk_encode`。
- 圆整：`parseHeader_encode` 在字段宽度与 `segment_bytes ≥ 32` 下给出 `.ok h`。
- 复现与报告：[波次10 报告](../docs/superpowers/reports/2026-12-10-lean-wal-wave10.md)。
  公理依赖（465 条）：34 无、257 仅 `propext`、174 `propext`+`Quot.sound`；无
  `Classical.choice`/`sorryAx`/native，`sorry` 0。

边界：`recordCrcOk` 已是真实函数，但记录编码器与五种负载字节布局仍未建模；CRC
用 `Nat` 位运算（假设字节 < 256），不建模机器字回绕；服务身份匹配、epoch 单调
重编码、扇区原子性与 `fsync` 未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-10 波次11：记录编码器与五种负载往返

波次10 闭合了段头编解码，但记录仍只有解码侧模型。本波把 host `encode_record`
与五种 `WalPayload` 负载布局纳入模型，定理数 465 → **516**（+51）。

| Lean | host `recovery.rs` |
|---|---|
| `RecPayload`（instance/admit/effect/result/ack） | 五种 `WalPayload` 变体 |
| `encodeRecordHeader` / `encodeRecord` | `encode_record`：magic/版本/kind/flags/负载长/seq/epoch/4 零/cookie，随后 CRC + 负载 |
| `bodyBytes` / `payloadLen` / `clientCookie` / `kindByte` | 负载字节布局与长度、cookie、kind 字节 |
| `parseRecord_encode`（及五种推论） | `parse_record ∘ encode_record` 返回原 total 与 seq |

- 编码读回：header 与整记录两个层面的 `readU32/U16/U64` 逐字段证明，含
  `take 36`、`drop 40` 与 offset 36 的存储 CRC。
- 判决：`recordCrcOk_encode`（编码自带有效 CRC）、`headerValid_encode`、
  五种 `shapeValid_*`。
- 圆整：`parseRecord_encode` 在 flags ≤ 1、负载长界与负载字节 < 256 下给出
  `.ok (40 + payloadLen p) seq`；五种负载各有推论。
- 反例锚：清零 CRC → `checksum`；flags=2 → `.other`。
- 复现与报告：[波次11 报告](../docs/superpowers/reports/2026-12-10-lean-wal-wave11.md)。
  公理依赖（516 条）：34 无、261 仅 `propext`、209 `propext`+`Quot.sound`；无
  `Classical.choice`/`sorryAx`/native，`sorry` 0。

边界：`WalWriter::append` 的容量/used/next_seq 更新与字节落盘仍未建模；服务身份
匹配、epoch 重编码、扇区原子性与 `fsync` 未建模；编码器是纯函数，未建模 host
在 flags 非法/负载超限时的 `Err` 返回（解码侧仍会拒绝）。本波不关闭 DG-5，
不勾选 7-G。

### 2026-12-10 波次12：`WalWriter::append` 容量、错误与状态更新

波次11 闭合了单条记录的编解码，本波把 host `WalWriter::append` 的分支与状态更新
纳入模型，定理数 516 → **539**（+23）。

| Lean | host `recovery.rs` |
|---|---|
| `WriterState {bytes, used, nextSeq}` | `WalWriter` 的段缓冲、已用长度与下一序号 |
| `writeRecord` | 把编码记录写到 `bytes[used..]`，前缀/后缀保持 |
| `payloadError` | `encode_record` 内的 flags/Effect/Result 数据/Ack 零值校验 |
| `appendModel` | `append`：负载长上限→容量→编码校验→写入→`used`/`next_seq` 更新 |

- 写入：`writeRecord_take/drop/length`（前缀不变、尾部为记录 + 旧后缀、总长不变）。
- 错误：`append_tooLarge`/`append_full`/`append_payloadError` 返回原状态；
  `payloadError_badFlags/effectTooLarge/resultTooLarge/ackZeroCookie/ackZeroSeq`
  给出具体拒绝原因。
- 成功：`append_ok_spec` 及 `append_ok_fields/bytes/used/nextSeq/seq`、
  `append_ok_prefix`、`append_tail_record/append_ok_tail`、
  `append_ok_nextSeq_gt`。
- 序号耗尽：`append_seqExhausted` 忠实复刻 host 的**先写后错**——返回
  `.err .badHeader`，但状态里记录已写入、`used` 已推进、`nextSeq` 保持 `u64Max`。
- 复现与报告：[波次12 报告](../docs/superpowers/reports/2026-12-10-lean-wal-wave12.md)。
  公理依赖（539 条）：34 无、276 仅 `propext`、217 `propext`+`Quot.sound`；无
  `Classical.choice`/`sorryAx`/native，`sorry` 0。

边界：追加后的尾部扫描（带旧后缀的 `parseRecord`/`scanAux` 集成）留待后继；
不建模真实扇区/`fsync`、服务身份与 epoch 重编码；`appendModel` 假定缓冲长度即容量。
本波不关闭 DG-5，不勾选 7-G。

### 2026-12-10 波次13：追加尾部解析与单记录扫描

波次11 的 `parseRecord_encode` 只覆盖恰好一条记录；本波证明记录后接任意后缀时
header/shape/parse 结果不变，并把“一条追加记录 + 全零未写区”接到 `scanAux`，
定理数 539 → **555**（+16）。

| Lean | host `recovery.rs` |
|---|---|
| `readU32_body_effect/result`、`readU64_body_ack` | 负载字段读回 |
| `headerValid_encode_append` / `shapeValid_*_append` | `parse_record(&bytes[offset..])` 的 header/shape |
| `parseRecord_encode_append` | `parse_record` 忽略尾部后缀 |
| `classify_parsed_of` / `allZero_encode_zeros` / `scanAux_encode_zero` | 单条记录 + 零尾的扫描结果 |
| `append_ok_parse` | `append` 成功后新尾部第一条记录可解析 |
| `nat_eq_beq` / `nat_ne_beq` | `==`/`!=` 归约为 `decide`，避免 `ReflBEq` 的 choice |

- 扫描：`scanAux_encode_zero` 返回 `records=1`、`used=40+payloadLen p`、
  `lastSeq=some seq`、`tail=false`（k=0 走 `.empty`，k>0 走 `.zeroTail`）。
- 审计修复：波次11 起的 22 条 `simp` 收尾经 `BEq`/`ReflBEq` 引入
  `Classical.choice`；改用 `nat_eq_beq` + 逐条件 `decide`/`rw` 后全部消除。
- 复现与报告：[波次13 报告](../docs/superpowers/reports/2026-12-10-lean-wal-wave13.md)。
  公理依赖（555 条）：36 无、277 仅 `propext`、242 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：非零后缀解析 `(52,1)`；记录 + 零尾 `(1,52,some 1,false)`；
  Effect `(1,59,some 7,false)`。

边界：非零尾随字节仍按既有 `classify` 语义 fail-closed（未在本波重证）；多记录
连续追加的扫描累积未做；真实扇区/`fsync`、服务身份/epoch 重编码未建模。本波
不关闭 DG-5，不勾选 7-G。

### 2026-12-10 波次14：多记录扫描与损坏/截断尾部

波次13 只覆盖“一条记录 + 零尾”。本波把扫描组合到两条记录，并为记录后的
非零/短尾部给出 fail-closed 与 tail_truncated 的见证，定理数 555 → **560**（+5）。

| Lean | host `recovery.rs` |
|---|---|
| `allZero_encode_append` | 记录 + 任意后缀不是全零区 |
| `classify_encode_append` | 已解析记录 + 后缀 → `classify = .parsed` |
| `scanAux_encode_two_zero` | 两条记录 + 零尾：records=2、used=total1+total2 |
| `scanAux_encode_badTail` | 记录后非零非 magic 尾部 → `.err .badMagic` |
| `scanAux_encode_shortTail` | 记录后短非零尾部 → `.ok` 且 `tail=true` |

- 双记录：`scanAux_encode_two_zero` 要求 `seq1 < seq2`；两条 `parse` 事实经
  `classify_encode_append` 进入 `scanAux_parsed`，尾部 `[]`/全零分别走
  `.empty`/`.zeroTail`。
- 损坏尾部：`classify recordCrcOk junk = .badMagic` 时第二段扫描返回
  `.err .badMagic`。
- 截断尾部：`classify ... = .short` 时返回 `records=1`、`tail=true`。
- 复现与报告：[波次14 报告](../docs/superpowers/reports/2026-12-10-lean-wal-wave14.md)。
  公理依赖（560 条）：36 无、277 仅 `propext`、247 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：两条记录 `(2,108,some 2,false)`；`1::39*0` 尾部 → 1（badMagic）；
  `[1]` 尾部 → `(1,52,some 1,true)`；序号倒退 → 2（badSequence）。

边界：只显式组合两条记录（任意 N 由归纳重复）；`badTail/shortTail` 假定尾部
分类前提；真实扇区/`fsync`、服务身份/epoch 重编码未建模。本波不关闭 DG-5，
不勾选 7-G。

### 2026-12-10 波次15：任意 N 条递增记录的扫描归纳

波次14 只显式组合两条记录。本波用列表归纳证明任意 N 条严格递增记录的扫描结果，
定理数 560 → **564**（+4）。

| Lean | host `recovery.rs` |
|---|---|
| `encodeMany` | 连续记录的编码拼接 |
| `totalOf` | 逐条 `40 + payload_len` 的累计 `used` |
| `lastUniv` | 扫描结束的 `last_seq` |
| `scanAux_encodeMany_some` | `scan` 循环的任意步累积不变式（已有 `last`） |
| `scanAux_encodeMany_none` | 初始 `last = None` 的扫描 |
| `scanAux_encodeMany_zero` | 从 `used=0, records=0` 全量扫描 |
| `scanAux_encodeMany_valid_zero` | 每条记录由 encoder 有效性 + `parseRecord_encode_append` 消解 |

- 结果：`records = records + rs.length`、`used = used + totalOf rs`、
  `lastSeq = lastUniv last rs`、`tail = false`（零尾/空尾）。
- `some` 版本要求已有 `last = some b` 且 `b` 小于所有序号；归纳步用
  `List.Pairwise` 头部关系把下界推进到首条 `seq`。
- `valid_zero` 把逐条 `parseRecord` 前提由 `flags ≤ 1`、负载长度界、
  kind/data 字节界、`seq < 2^64` 与 `shapeValid` 经
  `parseRecord_encode_append` 自动消解。
- 复现与报告：[波次15 报告](../docs/superpowers/reports/2026-12-10-lean-wal-wave15.md)。
  公理依赖（564 条）：36 无、277 仅 `propext`、251 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：三条记录 + 8 B 零尾 → `(3,156,some 5,false)`；`totalOf` 156；
  `lastUniv none` = `some 5`；累积 `(10,7,some 0)` → `(10,166,some 5,false)`；
  序号不递增 → 2（badSequence）。

边界：仅全零/空尾；N 条后的损坏/短尾仍由波次14 的单记录情形代表；`visit`
恒真；真实扇区/`fsync`、服务身份/epoch 重编码未建模。本波不关闭 DG-5，
不勾选 7-G。

### 2026-12-10 波次16：N 条记录后的任意尾部与逐记录拒绝

波次15 的成功路径要求全零尾且所有记录被访问。本波把“记录前缀 + 任意尾部”
解耦，定理数 564 → **573**（+9）。

| Lean | host `recovery.rs` |
|---|---|
| `scanAux_encodeMany_gen` / `_none_gen` | 记录区 + 任意尾部的归约（累积/初始状态） |
| `scanAux_encodeMany_badTail` | 记录后 `badMagic` → `.err .badMagic` |
| `scanAux_encodeMany_shortTail` / `_incompleteTail` | 记录后短/不完整尾 → `tail=true` |
| `scanAux_encodeMany_checksumZeroTail` / `_checksumBadTail` | 记录后校验失败：零后缀接受、非零后缀 fail-closed |
| `scanAux_encodeMany_visit` / `_badSequence` | 逐记录访问器/序号拒绝 |

- `gen`：扫描 `encodeMany rs ++ tail` 等价于在
  `(used+totalOf rs, records+rs.length, lastUniv .. rs)` 上扫描 `tail`；
  访问器任意但须接受每条记录。
- 尾部判决：先用 `none_gen` 归约，再应用既有
  `scanAux_badMagic/short/incomplete/checksum_zero/checksum_nonzero`。
- 逐记录拒绝：首条记录外提后应用 `scanAux_visit_false`/`scanAux_badSequence`，
  序号检查以显式前提传入。
- 复现与报告：[波次16 报告](../docs/superpowers/reports/2026-12-10-lean-wal-wave16.md)。
  公理依赖（573 条）：36 无、277 仅 `propext`、260 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚（三条记录 156 B）：`1::39*0` 尾部 → 1（badMagic）；`[1]` 尾部 →
  `(3,156,some 5,true)`；20 B 零尾 → `(3,156,some 5,false)`；访问器拒绝
  序号 3 → 4（visit）。

边界：尾部判决以 `classify` 前提陈述，未内联通用字节证明；`checksum` 尾部
不建模 CRC 计算本身；成功路径仍限空/全零尾；真实扇区/`fsync`、服务身份/epoch
未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-17 波次45：单遍字节恢复错误优先级与字节查询桥

本波建模 host 单遍 `scan_segment(bytes, visitor)` 恢复与字节级 Complete 查询重扫，
定理数 1127 → **1162**（+35）。

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `RestoreByteFault`/`restoreBytesAux`/`restoreBytesModel` | 单遍解码+应用 `recordRqAck`/`applyRqRecord`，visitor 错误短路，尾部截断与退休检查 |
| `queryBytesScanAux`/`lastCompleteResultBytes`/`queryBytesModel` | Complete 重扫取最后匹配非 UNKNOWN Result，缺失 corrupt |

- visitor 错误优先级：先前 `Conflict`/`Ack` 回退/`TableFull`/缺失 Effect 先于后续
  badMagic/checksum 坏字节返回 request 错（一般定理 + 具体例）；尾部截断仍做
  确认退休与未结算 fail-closed；字节 query 与 `queryLog` 在规范段一致，最后匹配
  忽略 FLAG_UNKNOWN，缺失 corrupt。
- 复现与报告：[波次45 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave45.md)。
  公理依赖（1162 条）：54 无、531 仅 `propext`、577 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 4/31。
- 锚：混合恢复 `[1,2,0,1,9,2]`；冲突优先 `[0,11]`；Ack 回退 `[0,14]`；
  TableFull `[0,12]`；尾截断 `[1,1,0,1,9,2]`；query `[1,0,1,4]` 与 `[0]` 缺失。

边界：`parseRecordExact` Ack 零 cookie/水位按出现顺序先报 scan badHeader，visitor
层 raw 记录 `.corrupt` 映射另证；模型输入为记录区字节，服务接线/槽位/监督者/
扇区/`fsync`/断电未建模；不是 Rust 精化证明。未改 Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次44：整段字节解码与 restore/open/attach 桥

本波把记录区字节整段解码为 `List DecodedRecord` 并接入 restore/open/attach，
定理数 1044 → **1127**（+83）。

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `FullFault`/`DecodeScanOut`/`decodeScan`/`decodeSegmentModel` | `scan`+`parse_record` 整段：记录列表、ScanInfo、尾部/错误分类 |
| `decodedMany`/`decodedToRaw`/`restoreDecoded` | 解码记录经 `restoreModel` 重建请求表/确认水位/previous_epoch |
| `LogBytesOut`/`openLogFromBytesModel`/`attachLogFromBytesModel` | 字节→decode→openWriter→open/attach 组合与错误映射 |

- 单条五类编码往返；规范 `encodeMany` 记录列表解码 `records/used/lastSeq/tail`
  一致并与 `scanSegmentModel` 对照；short/incomplete/checksum+零尾 tail=true、
  中部 badMagic/badVersion/badKind/badHeader/tooLarge/badSequence 错误；
  createLogModel 字节重开、torn tail 零区+tailTruncated、open 发布 epoch、attach
  不发布端到端闭式证明。
- 复现与报告：[波次44 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave44.md)。
  公理依赖（1127 条）：54 无、527 仅 `propext`、546 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 8/1/74。
- 锚：五类单条 decode；混合记录 `[1,4,4,228,4,0,...]` 与含 Ack
  `[1,3,3,165,3,0,...]`；short/incomplete/checksum 与错误码；create bytes
  重开 epoch 5→6、attach 保持 5。

边界：decode 先整段解码再 restoreModel，未在单遍 visitor 中交错错误短路（同时
出现后续扫描错误与先前恢复错误时优先级可能与 host 不同）；部分错误类型合并；
query 扫 recs 未重扫字节；服务接线/固定槽位/监督者/扇区/`fsync`/断电未建模。
未改 Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次43：scan_segment 短缓冲、WalWriter 访问器与 RequestLog 只读视图

本波补齐短缓冲扫描、`tail_truncated`/WalWriter 访问器与 RequestLog 只读视图，
定理数 1004 → **1044**（+40）。

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `ScanSegOut` / `scanSegmentModel` | `scan_segment`：parseHeader 后扫描 `bytes[32..min(segment_bytes,len)]` |
| `WalWriterModel` / `openWriterModel` / `writer*` | `WalWriter::open` 的 tail_truncated、撕裂尾零区、used/capacity/nextSeq/bytes |
| `logAcknowledged` / `logWatermark` / `logState` / `logCompletedEpoch` / `logUsed` 等 | RequestLog 只读访问器与水位公式 |

- 短缓冲接受扫描、open 短缓冲拒绝 BadHeader 的差异；tail=true 清零与 tail=false
  保留后缀；与 openSegmentModel 扫描/开段结果一致；watermark ≥ ack/最大序号/1、
  ack 后不降、state/completedEpoch 与 used/capacity/segmentBytes 投影。
- 复现与报告：[波次43 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave43.md)。
  公理依赖（1044 条）：46 无、526 仅 `propext`、472 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 5/9/26。
- 锚：scanSegmentModel 五类结果；openWriterModel 六类结果（含 tail=true
  `[1,88,2,108,1,108,1]` 与短缓冲/坏头/耗尽 none）；RequestLog 访问器锚。

边界：扫描尚未整段解码为 `List RawRec` 并接入 `restoreModel`/`openLogModel`（单条
解码见波次37）；visitor 错误短路未组合；服务接线/旧同步协议/Gate 排除/扇区/
`fsync`/断电未建模。未改 Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次42：switch.rs PWSW 双 bank 控制块与原子切换

本波建模 `switch.rs` 的 16 B 双 bank 控制块、代次选择、原子发布与 attach_active，
定理数 932 → **1004**（+72）。

| Lean | host `switch.rs` |
|---|---|
| `switchMagic`/`encodeSwitchBank`/`readSwitchBank`/`publishSwitchBank` | PWSW 16 B bank 编解码与 32 B 双 bank 更新 |
| `readSwitchControl`/`chooseSwitchActive`/`nextSwitchBank` | 空/有效/撕裂、最新代次胜出、最新 bank 撕裂回退上一提交 bank |
| `compactAndPublishModel`/`SwitchPublishOut`/`SwitchErr` | 校验 activeSlot/控制块/代次严格递增 → compact → 重扫拒绝撕裂尾 → 发布 |
| `SwitchSlot`/`attachActiveModel` | 空控制块回退槽0、valid 选活动槽、torn fail-closed、不发布新 epoch |

- 编解码往返、各字段/CRC 拒绝、bank 保留与读回；控制块空白/单/双 bank/等代次
  torn/最新损坏回退；发布 first bank0（previous=active^1）与 second bank1（写另一
  bank）及 newest wins；compact 失败/代次不增/torn/尾部撕裂拒绝均不发布；
  attach_active 选槽与 no-new-epoch 证明。
- 复现与报告：[波次42 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave42.md)。
  公理依赖（1004 条）：41 无、517 仅 `propext`、446 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 1/29/42。
- 锚：空控制块 `([0],0,0)`；两次发布读回最新与 previous；最新撕裂回退
  `([1,1,0,1],1,...)`；双撕裂 choose none；非法控制 `[1,1,1,0]`；compact 成功
  发布与代次不增 `[102,1,...]`/torn `[101,1,2]`；attachActive 空槽0/valid 槽1/
  torn `[101]`。

边界：控制块为 32 B 列表抽象，重扫错误使用合并 `SwitchErr`；旧槽销毁、监督者、
服务接线、任意字节 open/撕裂尾桥、扇区/`fsync`/断电未建模。未改 Rust，DG-5
不关闭、7-G 不勾选。

### 2026-12-17 波次41：RequestLog compact_into 段压实生命周期

本波建模 `RequestLog::compact_into`：创建目标段、按 `tracks` 过滤保留记录、
重排序号并保留原 epoch/flags、复制确认水位与 Ack 记录，定理数 894 → **932**
（+38）。

| Lean | host `requests.rs` |
|---|---|
| `payloadReqId` / `tracksPayload` / `compactTracked` / `compactStep` / `compactAux` | 源记录扫描与跟踪保留（原 epoch/flags），跳过 Instance/Ack/未跟踪项 |
| `compactAckStep` / `compactAckScan` | 复制 `cookie ≠ 0 ∧ nextSeq > 1` 的 Ack 记录 |
| `compactLogModel` | 目标 header（serviceName/epoch/capacity）→ create → compactAux → ack scan |

- 顺序、used/nextSeq、表经 `applyRqRecord` 更新、段头保持不变、错误传播、源
  log 不变与小目标 full/badHeader 均证明；`restoreModel_compact_reopen_watermark_retired_example`
  证明重开保留水位并退休旧 Complete；Unknown flags=1 原样保留。
- 复现与报告：[波次41 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave41.md)。
  公理依赖（932 条）：40 无、488 仅 `propext`、404 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 30/8。
- 锚：大目标 header `[7,5,768]`、9 条 recs、2 条 table、`used=530/nextSeq=10`、
  4 acks；小目标 tag 11/12 且源不变；重开 old Complete 退休水位保留；空表仅复制
  `nextSeq>1` Ack。

边界：源为 `RqLog.recs` 解码视图，未重扫字节；`AckList` 不建模物理槽；目标
`u32` 截断未证；`switch.rs` 控制块/`compact_and_publish`/`attach_active`、
`open` 任意字节扫描与 `tail_truncated` 未接；扇区/`fsync`/断电未建模。未改
Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次40：acknowledge 确认水位生命周期

本波建模 `RequestLog::acknowledge` 的拒绝、追加、回收与重开一致性，定理数
871 → **894**（+23）。

| Lean | host `requests.rs` |
|---|---|
| `belowSeq` / `removeBelowAux` / `unresolvedBelow` | 水位以下过滤与未结算检测 |
| `logAcknowledge` / `finishAcknowledge` | 零 cookie、单调回退、相等空操作、未结算原子拒绝、16 槽表满、先追加 Ack 再改内存与回收 |
| `restoreModel_ack_only_example` / `restoreModel_ack_reopen_example` | Ack 记录/序列重开保留水位并退休旧 Complete |

- 拒绝分支保持表/水位/st/recs 不变；成功路径 `removed = 旧长-新长`、
  `used+48`、`nextSeq+1`、水位更新与表项精确过滤 `logAcknowledge_success_retained_iff`。
- append full 保持 st 也不变；seq 耗尽部分写 used+48 但 nextSeq 不变且表/水位
  不变；任意 append 错误保留 writer 返回状态且内存不变。
- 复现与报告：[波次40 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave40.md)。
  公理依赖（894 条）：40 无、458 仅 `propext`、396 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 1/14/8。
- 锚：成功回收 Complete `([1], 0, 4, 225, 5, 1)`；新 cookie `([0], 0, 1, 48, 2, 1)`
  后续 admit Retired；full/seq 耗尽错误 tag 11/12；`restoreModel` 重开
  `some (0, [(9,2)], 1)`。

边界：`AckList` 不建模物理槽顺序；访问器组合、`compact_into`、`switch.rs`、
字节扫描/撕裂尾与 `tail_truncated` 未接；扇区/`fsync`/断电未建模。未改 Rust，
DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次39：RequestLog open/create/attach 生命周期

本波建模 `RequestLog::create/open/attach` 与 `publishEpochChecked` 代次发布，
定理数 843 → **871**（+28）。

| Lean | host `requests.rs` |
|---|---|
| `createLogModel` | format → 追加 `Instance(0,1)` → `setEpochModel` 发布段头代次 |
| `openLogModel` / `OpenLogOut` | restore → `checked_add` 代次发布 → 追加 `Instance(previous,nextSeq)` → 更新段头 |
| `attachLogModel` | restore 后 epoch=previous，不追加、不改段头 |

- create 成功 used=84/nextSeq=2、重开 `[2,84]`；容量 31 badHeader、容量 60 full。
- open 发布 `max(requested, previous+1)`；旧 previous=5 时 requested=1 发布 6
  再开得 7、requested=9 发布 9；剩余 <52 B full 保留状态与段头；`u32Max` 溢出
  badHeader；`u64Max` 部分写错误；`Instance` 最大代次/段头回退。
- attach 保留表/确认/记录与字节不变、epoch=旧 Instance max 或 header 回退。
- 复现与报告：[波次39 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave39.md)。
  公理依赖（871 条）：39 无、444 仅 `propext`、388 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 19/9。
- 锚：create `[0,5,84,2,256,1,5,2,84,5,0]`；open 6→7
  `[0,6,136,3,2,6,7,188,4,3,7]`；attach `[0,5,256,2,1,84,2]`。

边界：open 输入是已解码记录与 writer open 结果，尚未接任意字节扫描/撕裂尾与
`tail_truncated`；Ack 追加、压实、切换未建模；扇区/`fsync`/断电未建模。未改
Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次38：RequestLog 实时请求 API 状态机

本波把 `requests.rs` 的 `admit/effect/complete/unknown/query` 实时状态机与
真实字节追加接到一起，定理数 808 → **843**（+35）。

| Lean | host `requests.rs` |
|---|---|
| `RqLog` / `LogErr` / `LiveOut` | `RequestLog` 的 writer、请求表、确认表和记录列表组合 |
| `logAdmit` / `logEffect` / `logComplete` / `logUnknown` | 先做状态/表满/冲突/Retired 检查，再经 `appendModelCap` 落段并同步更新内存 |
| `queryLog` / `RqQuery` / `QueryLiveOut` | `query` 的 NotFound/InProgress/Unknown/Complete（取最后匹配非 UNKNOWN Result）与 corrupt |

- 追加失败保留 table/acks/recs，保留 `appendModelCap` 返回的 writer 状态
  （含 seq 耗尽部分写）；成功追加同时更新 st/table/recs。
- effect 幂等（同 hash 不追加）、终态拒绝、unknown 仅 `EffectPending`、表满与
  Retired 规则逐条证明；Query 多结果取最后匹配与忽略 `FLAG_UNKNOWN`。
- 复现与报告：[波次38 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave38.md)。
  公理依赖（843 条）：39 无、425 仅 `propext`、379 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0；本波 35 条全部仅 `propext`。
- 锚：生命周期 used/nextSeq 56/2→115/3→177/4；重复 effect used 不变；unknown
  仅 `EffectPending`；满表/Retired/wal full 错误 tag；seq 耗尽部分写 `(12,56,true,0,0,2048)`。

边界：`RqLog` 字节初值/段头未构造，尚未接 `open/create/attach` 整段恢复、
`acknowledge`、`compact_into`、`switch.rs`；query 扫 `recs` 不直接扫字节；
固定槽位、服务接线、扇区/`fsync`/断电未建模；未改 Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次37：精确记录字段解码与错误分类

本波把 host `parse_record` 的字段提取与精确错误分类建模，定理数 760 → **808**
（+48）。

| Lean | host `recovery.rs` |
|---|---|
| `DecodeFault` | `WalError` 对应解析分支：incomplete/badMagic/badVersion/badKind/badHeader/tooLarge/checksum |
| `DecodedRecord` / `ExactParseOut` / `parseRecordExact` | `parse_record` 的 `RecordRef` 与检查顺序（含真实 CRC32C 与形状） |
| `decodeRecordPayload` | 五种负载的字节字段提取与形状校验 |

- `parseRecordExact_encode_*` 证明五种负载编码后精确往返字段与总长；
  `parseRecordExact_encode_matches_parseRecord` 与旧 `parseRecord` 对齐；
  `parseRecordExact_ok_bounds` 给出总长界。
- 8 条前置错误定理与 12 条形状错误定理逐分支覆盖 Rust `parse_record` 的
  错误优先级和长度/数据上限/Ack 非零约束。
- 复现与报告：[波次37 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave37.md)。
  公理依赖（808 条）：39 无、390 仅 `propext`、379 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：五种负载 `some (...)` 解码往返；错误 tag badMagic 2、badVersion 3、
  badKind 4、badFlags 5、tooLarge 6、checksum 7、incomplete 1、形状错误 5。

边界：成功/错误证明为分支定理，未做任意字节完整等价；尚未接线字节级
`restoreModel`、`RequestLog::open/create/attach`、实时 API、确认/压实与切换；
真实扇区/`fsync`、跨进程重启未建模。未改 Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-17 波次36：请求表精确重建与确认水位恢复模型

本波把 `requests.rs` 的记录级恢复逻辑按精确字段与错误分类建模，定理数
697 → **760**（+63）。

| Lean | host `requests.rs` |
|---|---|
| `RqState` / `RqEntry` / `RqTable` / `RqErr` | `RequestState` / `Entry` / 16 槽请求表（列表抽象，不建模槽索引） |
| `applyRqRecord` | `apply_record`：Admit 重复/冲突/表满，Effect 缺失/打开/终态，Result flags/代次覆盖 |
| `recordRqAck` / `AckList` | `record_ack`：零 cookie/零水位/回退损坏与 16 客户端表满 |
| `retireAux` / `retireFilter` | `restore` 扫描后按确认水位移除已结算条目，未结算 `Corrupt` |
| `restoreModel` / `previousEpochOf` | 记录级扫描恢复、`Instance` 最大代次与段头回退 |

- `applyRqRecord_*` 精确分支；重复 `Admit` 冲突、缺 `Admit` 的 `Effect`/`Result`
  损坏、结果 flags 0/1 写 Complete/Unknown 与 `resultEpoch`；重复 `Result`
  覆盖语义与旧抽象 `markDone` 的差异按波次5登记保留。
- `recordRqAck_*` 与 `acknowledgedNext_*` 建模确认水位单调与表满；`retireAux_*`
  证明全部已结算时恰好过滤为 `retireFilter`，水位内未结算整体 fail-closed。
- `restoreModel_closed_*` 闭式覆盖完整重放、冲突、孤儿、Ack 回收/未结算、
  段头回退、结果覆盖与 Unknown flags。
- 复现与报告：[波次36 报告](../docs/superpowers/reports/2026-12-17-lean-wal-wave36.md)。
  公理依赖（760 条）：39 无、370 仅 `propext`、351 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：完整生命周期 `(1, some (7, some 13, some 2, 2), 0, 1)`；Ack 回收
  `(0, [(9,2)], 1)`；16/17 条 Admit 长度 16、错误 2（tableFull）。

边界：输入为已解码 `RecPayload`，未接字节字段提取、`open/create/attach`
段级组合、实时请求 API、`acknowledge` 追加、压实与 `switch.rs`；列表不建模槽位
索引；真实扇区/`fsync`、跨进程重启未建模。未改 Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-15 波次35：校验和尾零区的重开-发布代次生命周期

本波把波次34 的发布流程推广到 `checksum`+全零尾段，定理数 695 → **697**（+2）。

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `openSegment_torn_checksum_zero_publish_reopen` | 校验失败尾清零后 open → append(Instance) → set_instance_epoch → 再 open |
| `openSegment_torn_checksum_zero_publish_full` | 剩余容量 < 52 B 时发布 Instance 返回 Full |

- 复现与报告：[波次35 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave35.md)。
  公理依赖（697 条）：36 无、312 仅 `propext`、349 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：96 B 段重开→发布→更新代次→再重开 `((5,96), some (2,84,96))`；
  80 B 段（48 B 坏校验记录）追加 `Instance` 被拒 `.full`。

边界：未接 `previous_epoch` 来源、请求表重建/`Ack`/压实；未改 Rust，
DG-5 不关闭、7-G 不勾选。

### 2026-12-15 波次34：撕裂尾上的重开-发布代次生命周期

本波模拟 `RequestLog::open` 在 `incomplete` 撕裂尾上的段级流程，定理数
693 → **695**（+2）。

| Lean | host `recovery.rs` / `requests.rs` |
|---|---|
| `openSegment_torn_incomplete_publish_reopen` | open 清零尾 → append(Instance) → set_instance_epoch → 再 open |
| `openSegment_torn_incomplete_publish_full` | 剩余容量 < 52 B 时发布 Instance 返回 Full |

- 复现与报告：[波次34 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave34.md)。
  公理依赖（695 条）：36 无、312 仅 `propext`、347 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：96 B 段重开→发布→更新代次→再重开 `((5,96), some (2,84,96))`；
  80 B 段（48 B incomplete 尾）追加 `Instance` 被拒 `.full`。

边界：只覆盖 `incomplete` 尾；未接请求表重建/`Ack`/压实；未改 Rust，
DG-5 不关闭、7-G 不勾选。

### 2026-12-15 波次33：撕裂尾恢复稳定性与短尾剩余容量

本波补撕裂尾重开后的稳定性与短尾恢复后容量后果，定理数 690 → **693**（+3）。

| Lean | host `recovery.rs` |
|---|---|
| `openSegment_ok_canon_tail_stable` | 撕裂尾第一次 open 后的字节再次 open 结果不变 |
| `openSegment_short_tail_recovered_append_full` / `format_appendCap_torn_short_tail_append_full` | `.short` 尾恢复后剩余容量 < 40 B，追加 `.full` 无部分写 |

- 复现与报告：[波次33 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave33.md)。
  公理依赖（693 条）：36 无、312 仅 `propext`、345 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：64 B 段短尾二次重开 `(1,32,66)`；恢复后追加 `instance 3 4` → `.full`
  （错误码 2）、状态 `(32,66)` 不变、`appendAllCap = none`。

边界：未覆盖 `incomplete`/`checksum` 尾的剩余容量与 `RequestLog::open` 的
`Instance` 发布失败路径；未改 Rust，DG-5 不关闭、7-G 不勾选。

### 2026-12-15 波次32：容量感知拒绝后的重开与扫描

本波补拒绝路径的可见性：前缀状态可重开、容量内扫描不变、序号耗尽重开
fail-closed，定理数 685 → **690**（+5）。

| Lean | host `recovery.rs` |
|---|---|
| `pairFrom_append_single` | `pairFrom` 与单条追加 |
| `format_appendCapTry_reject_tooLarge_reopen` / `_payloadError_reopen` | 不写记录的拒绝，前缀仍可 open |
| `format_appendCapTry_reject_full_scan` | `.full` 拒绝后容量内扫描只含成功前缀 |
| `format_appendCapTry_reject_seqExhausted_reopen` | 序号耗尽先写后错，重开 `.err .badHeader` |

- 复现与报告：[波次32 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave32.md)。
  公理依赖（690 条）：36 无、312 仅 `propext`、342 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：tooLarge 重开 `(2,84,200)`；payloadError `(84,2,200,3)`/`(2,84,200)`；
  full `(132,3,200,2)` 与扫描 `(2,100,some 2,false)`。

边界：`.seqExhausted` 无可执行短锚；未与撕裂尾/代次更新组合；未改 Rust，
DG-5 不关闭、7-G 不勾选。

### 2026-12-15 波次31：跨带后缀段与撕裂尾的实例代次更新

本波把 `WalWriter::set_instance_epoch` 推广到带后缀规范段与短撕裂尾段，定理数
679 → **685**（+6）。

| Lean | host `recovery.rs` |
|---|---|
| `setEpochModel_open_canon_suffix` / `setEpochModel_torn_short_tail_reopen` | 带后缀段/撕裂尾段原地更新段头后重开 |
| `format_appendCap_setEpoch_reopen` / `_cons_next` | format→追加→更新代次→open |
| `format_appendCap_torn_short_tail_setEpoch_reopen` | 撕裂尾 + 更新代次 + 重开 |
| `setEpochModel_canon_suffix_scan` | 更新后容量内记录区扫描 |

- 段头解析复用 `parseHeader_encode_prefix`，改写用 `setEpochModel_ok`，
  `drop 32` 后由波次28/30 的重开引理闭合；生命周期复用
  `format_appendCap_state` 与 `payloadValid` 消解。
- 复现与报告：[波次31 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave31.md)。
  公理依赖（685 条）：36 无、312 仅 `propext`、337 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：192 B 段+后缀更新 → `(5,192,194)`、重开 `(3,132,194)`、扫描
  `(2,100,some 2,false)`；短尾更新 `(1,32,66)`；format 生命周期 `(5,200)`。

边界：撕裂尾更新只覆盖 `.short`；未与 `appendAllCapTry` 拒绝组合；`instance`
负载/服务身份联动、`instance_epoch` 校验与真实扇区/`fsync` 未建模。本波不关闭
DG-5，不勾选 7-G。

### 2026-12-15 波次30：容量内撕裂尾部与带后缀段重开

本波把撕裂尾部放进容量受限段（尾占满容量内剩余空间、后缀保留），定理数
670 → **679**（+9）。

| Lean | host `recovery.rs` |
|---|---|
| `openSegment_ok_canon_tail` | 容量内撕裂尾清零、记录前缀与后缀保留 |
| `openSegment_ok_canon_short_tail` / `_incomplete_tail` / `_checksum_zero_tail` | 短尾/不完整/校验零区尾判决 |
| `openSegment_badTail_junk` | 非 magic 尾 fail-closed |
| `format_appendCap_torn_short_tail_reopen` / `_cons_next` | format→追加后撕裂尾重开 |

- `zeroFrom_prefix_append` 与 `scanAux_encodeMany_tail_of_scan` 是核心辅助；
  `openSegment_ok_canon_tail` 复用波次16 尾部扫描判定与
  `openSegment_ok_spec` 的 `zeroFrom` 结果。
- 复现与报告：[波次30 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave30.md)。
  公理依赖（679 条）：36 无、312 仅 `propext`、331 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：64 B 段短尾+后缀重开 `(1,32,66)`、重开后扫描 `(0,0,none,false)`、
  badMagic 错误码 1、164 B 段重开 `(3,132,166)`、format→`appendAllCap`
  `(132,3,166)`。

边界：未与 `appendAllCapTry` 拒绝/`set_instance_epoch` 组合；`instance` 负载/
服务身份联动、真实扇区/`fsync` 与整机断电未建模。本波不关闭 DG-5，不勾选
7-G。

### 2026-12-15 波次29：容量感知拒绝路径与 format 拒绝生命周期

本波补上容量感知追加的拒绝模型 `appendAllCapTry` 并把 format 生命周期与拒绝
组合，定理数 658 → **670**（+12）。

| Lean | host `recovery.rs` |
|---|---|
| `appendAllCapTry` | `WalWriter::append` 序列遇到错误时返回状态与错误 |
| `appendAllCapTry_none_iff` / `_append_success` / `_reject_after_success` | 成功等价 `appendAllCap`、前缀后拒绝 |
| `appendAllCapTry_reject_tooLarge` / `_full` / `_payloadError` / `_seqExhausted` | 四类具体拒绝（capacity 判定） |
| `format_appendCapTry_success` / `format_appendCapTry_reject_full` | format 后成功/`.full` 拒绝与重开 |

- 通用引理镜像波次22（`appendModel` → `appendModelCap capacity`），拒绝的
  `appendAllCap = none` 侧用 `appendAllCap_none_iff_try` 闭合。
- `format_appendCapTry_success` 由 `format_appendCap_reopen` +
  `appendAllCapTry_none_iff` 得。
- `format_appendCapTry_reject_full` 由 `format_appendCap_state` 取前缀状态
  `stx`、`appendCap_full` 列 `.full`，并用 `openSegment_ok_canon_suffix`
  重开 `stx.bytes`（后缀保留）。
- 复现与报告：[波次29 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave29.md)。
  公理依赖（670 条）：36 无、312 仅 `propext`、322 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：200 B 缓冲 cap 192 `appendAllCapTry` 成功 `(132,3,200,0)`；
  `[instance, 120 B Effect]` → `(84,2,200,2)`（`.full`）；242 B 缓冲
  `(84,2,242,2)`；拒绝后重开 `(2,84,200)`。

边界：仅 `.full` 拒绝配前缀重开，其余拒绝只证状态/错误保持；损坏/截断尾部、
`instance` 负载/服务身份联动、真实扇区/`fsync` 与整机断电未建模。本波不关闭
DG-5，不勾选 7-G。

### 2026-12-15 波次28：带后缀段的重开与容量感知 format 生命周期

本波补上带后缀规范段的重开并把 format→`appendAllCap`→扫描/重开串起来，定理数
653 → **658**（+5）。

| Lean | host `recovery.rs` |
|---|---|
| `openSegment_ok_canon_suffix` | 缓冲大于声明容量时 `open` 只看容量内记录区 |
| `format_appendCap_state` | format 后按显式容量追加（后缀保留） |
| `format_appendCap_scan` / `_reopen` / `_reopen_cons_next` | 容量内扫描与 `open`（含 `next_seq`） |

- `openSegment_ok_canon_suffix`：`parseHeader_encode_prefix` + 容量前缀截取 +
  `List.drop_left` + `scanAux_encodeMany_zero`，由 `openSegment_ok_spec` 得缓冲不变。
- `format_appendCap_state`/`_scan` 调 `appendAllCap_state`/`appendAllCap_valid_scan`
  （`pre = encodeSegmentHeader h`、`k = segmentBytes - 32`、`suf = bs.drop segmentBytes`）。
- `format_appendCap_reopen` 调 `openSegment_ok_canon_suffix`；`_cons_next` 用
  `appendSeq_lastUniv_pairFrom_cons` 得 `next = 1 + (p :: qs).length`。
- 复现与报告：[波次28 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave28.md)。
  公理依赖（658 条）：36 无、308 仅 `propext`、314 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：200 B 缓冲 cap 192 `psTwo` → `(132,3,200)`；重开 `(3,132,200)`；
  记录区扫描 `(2,100,some 2,false)`。

边界：`appendAllTry` 式拒绝未接入 `appendAllCap`/format 生命周期；损坏/截断
尾部、`instance` 负载/服务身份联动、真实扇区/`fsync` 与整机断电未建模。本波
不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次27：容量参数化追加与缓冲后缀保留

本波用独立 `capacity` 建模 host 的容量判定并保留容量外后缀，定理数 642 →
**653**（+11）。

| Lean | host `recovery.rs` |
|---|---|
| `appendModelCap` / `appendAllCap` | `used + needed > capacity` 判定 |
| `writeRecord_suffix` / `writeRecord_encodeMany_suffix` | 只写容量内，后缀不变 |
| `appendModelCap_eq` | 缓冲长度=容量时与旧 `appendModel` 一致 |
| `appendAllCap_state` / `_scan` / `_valid_scan` | 带后缀段连续追加与容量内扫描 |

- `appendAllCap_state` 归纳于 `ps`，cons 步由 `appendCap_ok_spec` 与
  `writeRecord_prefix`/`writeRecord_encodeMany_suffix` 得到新规范字节，容量关系
  `capacity = pre.length + totalOf rs' + k'` 由 `totalOf_append_single` 维持。
- `appendAllCap_scan` 取 `bytes.take capacity` 去 `pre` 后调用
  `scanAux_encodeMany_zero`。
- 复现与报告：[波次27 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave27.md)。
  公理依赖（653 条）：36 无、308 仅 `propext`、309 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：200 B 缓冲 cap 192 `psTwo` → `(132,3,200)`；242 B 缓冲 60 B Effect：
  `appendAllCap 192` → `none`，旧 `appendAll` → `(200,3,242)`。

边界：`appendAllCap` 未与 format/open 组合、只证成功路径；损坏/截断尾部、
`instance` 负载/服务身份联动、真实扇区/`fsync` 与整机断电未建模。本波不关闭
DG-5，不勾选 7-G。

### 2026-12-15 波次26：具体拒绝分支与重开序号计算

本波把拒绝路径落到四类具体分支并计算重开 `next`，定理数 635 → **642**（+7）。

| Lean | host `recovery.rs` |
|---|---|
| `appendAllTry_reject_tooLarge` / `_full` / `_payloadError` | 状态不变并返回对应错误 |
| `appendAllTry_reject_seqExhausted` | 写记录但 `next_seq` 不前进，返回 `BadHeader` |
| `appendSeq_lastUniv_pairFrom_nil` / `_cons` | `open` 的 `next_seq`：空 1、非空 `n + length` |
| `format_append_reopen_cons_next` | 非空追加列表重开 `next = 1 + (p :: qs).length` |

- 四类拒绝由 `append_tooLarge`/`append_full`/`append_payloadError`/
  `append_seqExhausted` 与 `appendAllTry_reject_after_success` 组合；
  `appendSeq_lastUniv_pairFrom_cons` 用 `lastUniv_pairFrom` 与 `Nat.sub_add_cancel`。
- 复现与报告：[波次26 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave26.md)。
  公理依赖（642 条）：36 无、302 仅 `propext`、304 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：format 状态 tooLarge `(84,2,192,1)`、full `(84,2,192,2)`；
  `appendSeq (lastUniv none (pairFrom 1 []))` = `some 1`，`psTwo` = `some 3`。

边界：拒绝状态语义依赖波次12 模型；`format_append_reopen_cons_next` 仅非空列表；
带后缀缓冲追加容量、损坏尾部、`instance` 负载/服务身份联动、真实扇区/`fsync`
与整机断电未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次25：原地更新段头实例代次

本波建模 `WalWriter::set_instance_epoch`，定理数 629 → **635**（+6）。

| Lean | host `recovery.rs` |
|---|---|
| `setEpochModel` | 解析段头、改 `instance_epoch`、重编码写回 |
| `setEpochModel_err` / `_ok` | 解析失败/成功重写前 32 B |
| `parseHeader_setEpochModel` | 写回段头仍通过 CRC 并可解析 |
| `recordArea_setEpochModel` / `setEpochModel_open_canon` | 记录区与重开结果不变 |

- `recordArea_drop_take` 内联构造性归纳证明 `(l.take j).drop i =
  (l.drop i).take (j - i)`；初版引用 `List.drop_take` 引入 `Classical.choice`，
  替换后恢复 choice-free 审计。
- `setEpochModel_open_canon` 对规范段（`encodeSegmentHeader h ++ encodeMany rs
  ++ 零尾`）给出新段头下 `openSegmentModel` 的 `next`/`used` 与旧缓冲相同。
- 复现与报告：[波次25 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave25.md)。
  公理依赖（635 条）：36 无、297 仅 `propext`、302 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚（`h21={0x1122,4,192}` 规范段）：epoch 4→5 → `(5,192,192)`；重开 →
  `(3,132,192)`；`recordArea 192` 长度 160；40 B 全零缓冲 → `none`。

边界：`instance` 负载与服务身份联动未建模；只覆盖无尾部截断规范段；带后缀缓冲
的追加容量语义、`appendAllTry` 接入 format/reopen、真实扇区/`fsync` 与整机
断电未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次24：超容量缓冲后缀与 format→追加→重开

本波补上缓冲大于声明容量时的 `format`/`open` 语义与 format→追加→重开，定理数
621 → **629**（+8）。

| Lean | host `recovery.rs` |
|---|---|
| `formattedBytes_take` / `recordArea_formatted` | 容量前缀与记录区起点 |
| `formatModel_ok_ge` / `format_open_scan_ge` | 超容量缓冲只改/看容量前缀，后缀保留 |
| `format_append_state` | format 后追加的 bytes/used/nextSeq 规范形 |
| `format_append_reopen` | 追加后的 `openSegmentModel` 结果 |

- `formattedBytes_take`：`(编码头 ++ 零尾) ++ 后缀` 取前段；`recordArea_formatted`
  用 `List.drop_left` 去 32 B 头。
- `parseHeader_formatted_ge` 用 `List.append_assoc` 结合后调
  `parseHeader_encode_prefix`；`format_open_scan_ge` 扫描空记录 + 零尾得
  `records=0,used=0,lastSeq=none,tail=false`。
- `format_append_state` 调 `appendAll_state_pre`；`format_append_reopen` 调
  `openSegment_ok_canon`，`hparse` 由 `payloadValid`/序号上界推出。
- 复现与报告：[波次24 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave24.md)。
  公理依赖（629 条）：36 无、294 仅 `propext`、299 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：200 B 缓冲（192 容量 + 8 后缀）format → `(32,1,200)`、open →
  `(1,32,200)`；192 B format→追加 `psTwo`→重开 → `(3,132,192)`。

边界：`appendModel` 仍以缓冲长度为容量，带后缀缓冲的追加容量语义未建模；
`format_append_reopen` 的 `next` 作为前提；`appendAllTry` 未接入 format/reopen；
`set_instance_epoch`、服务身份/epoch、真实扇区/`fsync` 与整机断电未建模。
本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次23：format、连续追加与扫描生命周期

本波建模 `WalWriter::format` 并串起 format → open → 连续追加 → 扫描，定理数
614 → **621**（+7）。

| Lean | host `recovery.rs` |
|---|---|
| `formattedBytes` / `formatModel` | `WalWriter::format`（容量校验、清零、写段头） |
| `formattedBytes_eq` / `formattedBytes_length` | 清零范围与后缀保留 |
| `parseHeader_formatted` / `format_open_scan` | 格式化后重开返回 `(1,32)` |
| `format_append_scan` | 格式化状态追加合法 ps 后扫描 |

- `formatModel` 在容量 `< 32` 或缓冲短于段长时返回 `none`（`formatModel_badCapacity`），
  否则状态为 `{bytes := 编码头 ++ 零尾(cap-32), used := 32, nextSeq := 1}`
  （`formatModel_ok`）。
- `format_append_scan` 以格式化状态作为前缀规范状态（`pre = encodeSegmentHeader h`、
  `rs=[]`、`k = segmentBytes - 32`）调用 `appendAll_valid_scan_pre`。
- 复现与报告：[波次23 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave23.md)。
  公理依赖（621 条）：36 无、294 仅 `propext`、291 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚（`h21={0x1122,4,192}`、192 B 缓冲）：format → `(32,1,192)`；open →
  `(1,32,192)`；追加 `psTwo` 后扫描 → `(2,100,some 2,false)`；100 B 缓冲 → `none`。

边界：缓冲假定恰为段长；追加后未显式重开为 `openSegmentModel`；`appendAllTry`
拒绝路径未接入 format/reopen；`set_instance_epoch`、服务身份/epoch、真实扇区/
`fsync` 与整机断电未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次22：连续追加的拒绝路径

波次18 的 `appendAll` 首错即 `none`、丢弃原因与状态；本波新增 `appendAllTry`
返回 `(状态, Option AppendError)`，定理数 607 → **614**（+7）。

| Lean | host `recovery.rs` |
|---|---|
| `appendAllTry` | 逐条 `append`，首错即返回 `(state, error)` |
| `appendAllTry_none_iff` / `appendAll_none_iff_try` | 成功/失败与 `appendAll` 一致 |
| `appendAll_append` / `appendAllTry_append_success` | 成功前缀可分离 |
| `appendAllTry_reject_after_success` | 拒绝位置与拒绝时的状态 |

- `appendAllTry_cons_ok`/`_cons_err` 按首条 `appendModel` 结果分派；
  `appendAllTry_none_iff`/`appendAll_none_iff_try` 对 `ps` 归纳证明与
  `appendAll` 的对应；`appendAll_append` 对 `xs` 归纳给出拼接分解。
- `appendAllTry_reject_after_success`：成功前缀 `xs` 后首条 `p` 被拒绝 ⇒
  `appendAllTry st (xs ++ [p]) = (stp, some e)` 且 `appendAll ... = none`。
- 复现与报告：[波次22 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave22.md)。
  公理依赖（614 条）：36 无、292 仅 `propext`、286 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚（空日志 400 B、`nextSeq=10`）：`psTwo` → `(100,12,400,0)`；5000 B Effect
  → `(52,11,400,1)`；340 B Effect 余量不足 → `(52,11,400,2)`；`flags=2` →
  `(0,10,400,3)`；空列表 → `(0,10,400,0)`。

边界：`appendAllTry` 以模型状态为输入，拒绝未约束到前缀规范/重开状态；
拒绝状态语义依赖波次12 的 `appendModel` 分支；规范状态零尾、任意尾部、
`set_instance_epoch`/`format` 与真实扇区/`fsync`、服务身份/epoch 未建模。
本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次21：重开段与前缀规范状态的桥接

本波把 `openSegmentModel` 接到波次20 的前缀规范状态，定理数 603 → **607**（+4）。

| Lean | host `recovery.rs` |
|---|---|
| `parseHeader_encode_prefix` | `parse_segment_header` 只看前 32 B |
| `recordArea_append_canon` | 记录区起点（段头后） |
| `openSegment_ok_canon` | `WalWriter::open` 的 `used`/`next_seq` 与不改缓冲 |
| `reopen_append_scan` | 重开后继续 `append` 再扫描 |

- `recordArea_append_canon`：`bs.length = h.segmentBytes` 时记录区即
  `encodeMany rs ++ 零尾(k)`；`openSegment_ok_canon` 返回
  `.ok next (32 + totalOf rs) bs`（`next = appendSeq (lastUniv none rs)`，
  `tail=false` 缓冲不变）。
- `reopen_append_scan`：以重开状态调用 `appendAll_valid_scan_pre`，前缀
  `pre = encodeSegmentHeader h`；`rs` 的 `hparse` 由 `payloadValid` 消解。
- 复现与报告：[波次21 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave21.md)。
  公理依赖（607 条）：36 无、286 仅 `propext`、285 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：`h21={0x1122,4,192}` 段重开 `(3,132,192)`；重开状态追加
  `(.ack 9 8)` → `(180,4,192)`；记录区扫描 `(3,148,some 3,false)`。

边界：缓冲大于声明容量与 `tail_truncated` 清理路径未组合；重开前记录区假定
合法递增、无损坏/截断尾部；`set_instance_epoch`/`format` 未建模；真实扇区/
`fsync`、服务身份/epoch 未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次20：段头前缀下的规范状态与连续追加

波次17–19 把 writer 状态抽象为记录区本身；本波加入保留前缀 `pre`（32 B 段头）
并让写入/连续追加保持 `pre ++ 记录区`，定理数 597 → **603**（+6）。

| Lean | host `recovery.rs` |
|---|---|
| `writeRecord_prefix` / `writeRecord_prefix_encodeMany` | 在含段头偏移的 `used` 处写入记录 |
| `append_many_state_pre` / `appendAll_state_pre` | 段缓冲上的 `append` 状态更新 |
| `appendAll_scan_pre` / `appendAll_valid_scan_pre` | 段记录区（`bytes.drop pre.length`）扫描 |

- 状态约定：`bytes = pre ++ encodeMany rs ++ 零尾(k)`、
  `used = pre.length + totalOf rs`；`appendAll_state_pre` 归纳于 `ps`，
  cons 步复用 `append_many_state_pre`。
- `writeRecord_prefix` 无需边界前提；扫描经 `List.drop_left` 去前缀后调用
  `scanAux_encodeMany_zero`。
- 复现与报告：[波次20 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave20.md)。
  公理依赖（603 条）：36 无、286 仅 `propext`、281 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：32 B 前缀 + `rec3` + 100 B 零尾（`used=188,nextSeq=7`）追加
  `(.ack 9 7)` → `(236,8,288)`；记录区扫描 `(4,204,some 7,false)`；
  记录区长度 256。

边界：段头尚未与 `encodeSegmentHeader`/`parseHeader`、`openSegmentModel` 桥接；
前缀假定合法递增且序号小于 `nextSeq`；规范状态假定零尾；真实扇区/`fsync`、
服务身份/epoch 未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次19：payload 级有效性消解追加与扫描前提

波次17/18 把 `hparse`、`payloadError = none` 与负载长度上界留给调用方。本波
用 payload 级谓词 `payloadValid` 统一推出这些前提，定理数 591 → **597**（+6）。

| Lean | host `recovery.rs` |
|---|---|
| `payloadValid` | writer 负载可编码的字节/字段层面约束 |
| `shapeValid_encode_append` / `payloadError_none_of_valid` | 头部形状与负载检查恒过 |
| `parseRecord_encode_valid_append` | 编码记录可被 `parseRecord` 读回 |
| `appendAll_valid_scan` / `appendAll_valid_state_scan` | 合法负载连续追加后扫描计数与末序号 |

- `payloadValid p`：`payloadLen p ≤ maxPayloadBytes`、`∀ b ∈ dataOf p, b < 256`，
  按构造子追加 `effect`/`result` 数据长度上界与 `ack` 非零/范围约束。
- `appendAll_valid_scan`：空日志只需 `flags ≤ 1`、`sumPayloads ps ≤ k`、逐条
  `payloadValid`、`n0 + ps.length ≤ u64Max`；`appendAll_valid_state_scan` 允许
  任意合法递增前缀 `rs`（序号 < `st.nextSeq`），`hpw` 由
  `List.pairwise_append` 组合前缀、附加段与跨段序号界。
- 复现与报告：[波次19 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave19.md)。
  公理依赖（597 条）：36 无、286 仅 `propext`、275 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：`flags=1` 追加 `psTwo` → `some (100,12,400)`；`flags=2` → `none`；
  `[.ack 0 5]` → `none`；`[.ack 5 5]` → `some (48,11,400)`。

边界：`payloadValid` 是模型谓词、未与 host 字节来源做机器细化；不覆盖损坏/
截断前缀尾部与部分拒绝中间态；规范状态假定零尾；真实扇区/`fsync`、服务身份/
epoch 未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-15 波次18：连续 N 次追加与最终扫描

波次17 只证单次 append；本波用 `pairFrom`/`sumPayloads`/`appendAll` 把追加
推广到任意 N 次并接到多记录扫描，定理数 580 → **591**（+11）。

| Lean | host `recovery.rs` |
|---|---|
| `pairFrom` / `sumPayloads` | 连续 append 的序号分配与累计字节 |
| `appendAll` | 多次 `WalWriter::append` 的连续状态迁移（首个拒绝即停止） |
| `appendAll_state` | 每步成功追加后的 bytes/used/nextSeq 规范形 |
| `appendAll_scan` / `appendAll_fresh_scan` | 退出后扫描的记录数与末序号 |

- `appendAll_state`：对 payload 列表归纳，cons 步由 `append_many_state` 得到
  一次 append 状态，扩 `rs`、减容量后调用归纳假设；前提为
  `sumPayloads ps ≤ k`、逐条 `payloadError = none` 与 `¬ maxPayloadBytes <
  payloadLen p`、`st.nextSeq + ps.length ≤ u64Max`。
- `appendAll_scan`：最终缓冲全量扫描 = `rs ++ pairFrom` 的 `length`/`totalOf`/
  `lastUniv`、`tail=false`；`appendAll_fresh_scan` 从空日志起步，`hpw` 由
  `pairwise_pairFrom` 自动消解。
- 复现与报告：[波次18 报告](../docs/superpowers/reports/2026-12-15-lean-wal-wave18.md)。
  公理依赖（591 条）：36 无、285 仅 `propext`、270 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：空日志 400 B、`nextSeq=10` 追加 `[.instance 3 4, .ack 9 7]` →
  `(used=100, nextSeq=12, len=400)`，扫描 `(2,100,some 11,false)`；
  `totalOf (pairFrom 10 psTwo)` 100、末序号 `some 11`；5000 B 与余量不足
  340 B Effect → `none`。

边界：`hparse` 仍由调用方提供（空日志版 `hpw` 自动消解）；`payloadError = none`
作前提；规范状态假定零尾；真实扇区/`fsync`、服务身份/epoch 未建模。本波不关闭
DG-5，不勾选 7-G。

### 2026-12-11 波次17：append 与 N 条记录扫描的状态级集成

波次12 的 `append` 与波次15/16 的 N 条扫描此前只经 `append_ok_parse` 在
单条记录处相接。本波把 `appendModel` 接到多记录扫描，定理数 573 → **580**（+7）。

| Lean | host `recovery.rs` |
|---|---|
| `length_encodeMany` / `encodeMany_append_single` | 编码拼接与累计字节 |
| `writeRecord_encodeMany` | 在 `used` 处写入一条记录、保留前缀与零尾 |
| `append_many_state` | `appendModel` 成功分支的 bytes/used/nextSeq |
| `append_scan_step` | append 后全量扫描多计一条记录 |

- 规范状态：`bytes = encodeMany rs ++ 零尾(k)`、`used = totalOf rs`、
  `nextSeq` 为下一条序号；`k ≥ 40+payloadLen p` 保证容量。
- `writeRecord_encodeMany`：`take totalOf ++ (记录 ++ drop)`，`drop` 经
  `List.drop_length_add_append`/`List.drop_replicate` 化为缩短的零尾。
- `append_scan_step`：`∃ st'`，`appendModel st epoch flags p = .ok st.nextSeq st'`，
  `st'.used = totalOf (rs ++ [q])`、`st'.nextSeq = st.nextSeq+1`，且新缓冲的
  全新扫描返回 `records = N+1`、`lastSeq = some nextSeq`、`tail=false`。
- 复现与报告：[波次17 报告](../docs/superpowers/reports/2026-12-11-lean-wal-wave17.md)。
  公理依赖（580 条）：36 无、280 仅 `propext`、264 `propext`+`Quot.sound`；
  `Classical.choice`/`sorryAx`/native 0，`sorry` 0。
- 锚：规范状态三记录 156 B、`nextSeq=7`，append `(.ack 9 7)` →
  `(7,204,8)`；新缓冲扫描 → `(4,204,some 7,false)`；`totalOf` 204；
  5000 B Effect → 1（tooLarge）。

边界：`hparse`/`hpw` 与 `payloadError = none` 由调用方提供（可按波次13/15
消解）；只证单次 append，多次追加需对 append 序列归纳；规范状态假定零尾；
真实扇区/`fsync`、服务身份/epoch 未建模。本波不关闭 DG-5，不勾选 7-G。

### 2026-12-09 监督者重启预算：`Formal.Supervisor`

`prima-runtime/src/recovery/supervisor.rs` 的重启策略此前只有 host 单测，没有 Lean 模型。
本片新增 `Formal.Supervisor`（36 条定理），把 `RestartPolicy`/`Supervisor::on_failure`
建模为可执行函数：

| Lean | host `supervisor.rs` |
|---|---|
| `Policy.new` / `cap` | `RestartPolicy::new` 把 `max_delay_ms` 提升到至少 `base_delay_ms` |
| `delayOf` | `base.saturating_mul(1 << min(restarts, 31)).min(max_delay)` |
| `Supervisor.onFailure` | 截止期限 → 重启预算 → epoch 检查 → 退避重启 |
| `Supervisor.onSuccess` | 成功启动重置连续失败计数与本轮期限 |
| `runFailures` / `countRestarts` | 连续失败串的决策轨迹与重启计数 |

- 退避：`delayOf_le_max`、`delayOf_ge_base`、`delayOf_nondec`、`delayOf_zero`、
  `delayOf_shift`（到达 31 次后不再翻倍）。
- 决策：`onFailure_deadline`、`onFailure_restartsExhausted`、
  `onFailure_epochExhausted`、`onFailure_restart`，以及状态形状
  `onFailure_restart_state`、`onFailure_giveUp_state`、`onFailure_firstFailure`、
  `onFailure_policy`；`onFailure_exhaustive` 覆盖全部出口。
- 预算与单调：`onFailure_epoch_ge`、`onFailure_epoch_gt_of_restart`、
  `onFailure_epoch_le_max`、`onFailure_restarts_le`、
  `onFailure_giveUp_when_restarts_spent`、`onFailure_giveUp_when_epoch_exhausted`；
  `onSuccess_next_restart` 证明成功启动后退避回到 base。
- 任意失败串：`runFailures_restarts_le`、`runFailures_epoch_le`、
  `runFailures_epoch_ge`，以及 **`runFailures_budget`**——已用重启次数加剩余预算
  永不超过 `max_restarts`，不存在无限重启。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/Supervisor.lean
elan run leanprover/lean4:v4.36.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/Supervisor.lean
```

公理依赖（36 条）：8 条无公理、18 条仅 `propext`、10 条 `propext` + `Quot.sound`；
无 `Classical.choice`/`sorryAx`/native，`sorry` 0。`#eval` 锚逐条复现 host 单测：
退避 10/20/25 后 `GiveUp(RestartsExhausted)` 且 epoch 停在 4；首个失败起 100 ms
截止；成功后回到 10 ms；`u32::MAX` 直接 `GiveUp(EpochExhausted)`；六次失败串只
执行 3 次重启。

边界：模型只覆盖纯策略，不创建 Task、不持段、不与内核交互；`u32` 乘法饱和用
`Nat` 加 `min(max)` 表达（当 `max_delay ≤ u32::MAX` 时与 host 饱和乘法一致），
不建模机器字回绕。真实监督 Task 启动、段所有权迁移、崩溃注入与恢复仍按 7-G 的
其他证据链解释；本片不关闭 DG-5、不勾选 7-G。

## 2026-12-20 7-C CPU 时间配额与磁盘/块/网络账本边界

[7-C 全部维度收口](../docs/superpowers/reports/2026-12-20-7c-quota-completion.md)
新增 `Formal.CpuQuota`（[Formal/CpuQuota.lean](Formal/CpuQuota.lean)）：两个用户域
共享周期与每域预算，`chargeA/chargeB` 计费并累计实际时间；`throttledA/B` 为
`budget < used`；`refill` 清零周期用量；`pick` 在未节流域间选择候选。

17 条定理（`Checks/CpuQuota.lean` 公理审计全部通过，无 `sorryAx`）：

- 边界与计费：`chargeA_within_not_throttled`、`chargeA_over_throttled`、
  `chargeA_accounting`、`throttle_monotone`、`non_throttled_within_budget`。
- 跨域隔离：`chargeA_leaves_B`、`chargeA_preserves_B_throttle`、
  `chargeA_preserves_B_budget`、`throttled_A_other_domain_runs`、
  `both_throttled_no_candidate`、`pick_prefers_unthrottled_A`。
- 补给：`refill_clears_usage`、`refill_preserves_budget_and_charges`、
  `refill_wellformed`、`refill_not_throttled`、`throttled_A_refill_recovers`。
- 零态：`empty_wellformed`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake env lean Formal/CpuQuota.lean
elan run leanprover/lean4:v4.36.0 lake env lean Checks/CpuQuota.lean
```

映照边界：生产 `arch/x86_64/kernel/src/quota.rs` 的静态账本、TSC→ns 换算、`task_domain`
归属、周期 epoch 补给和调度器过滤实现同一状态机，但本模型未做逐步细化/并发
交错；`Formal.CpuQuota` 只表达两个用户域的预算与选择，不含内核域豁免、动态域表
与多核并发 tick。磁盘空间/块请求/网络带宽由 `Quota`/`QuotaPool` 的通用计数形状
部分覆盖，没有独立预算周期或生产字段细化。本切片不勾选 7-C 或替代组织级复核。


## 2026-12-20 7-D Incarnation 生命周期与死会话校验模型

[7-D 选择性撤销收口](../docs/superpowers/reports/2026-12-20-7d-revocation-completion.md)
新增 [Formal/Incarnation.lean](Formal/Incarnation.lean) 与
[Checks/Incarnation.lean](Checks/Incarnation.lean)：能力槽 `alloc`/`freeSlot` 的
generation 递增与退休句柄拒绝、容器释放不改表、Task cookie `(generation, id)` 复用
不复活旧 cookie、会话 client 表按完整 cookie 选择且旧 client 未清出前拒绝同一 id 的
新 cookie、死亡清出后新 cookie 可注册而旧 cookie 不可选取。

12 条定理（`Checks/Incarnation.lean` 审计无 `sorryAx`/`native`）：

- 槽生命周期：`alloc_check`、`freed_handle_rejected`、`free_other_slot_preserved`、
  `free_idempotent`、`free_then_alloc_no_revival`、`container_release_keeps_token`。
- Task 代次：`spawn_valid`、`reused_task_id_rejects_old_cookie`、`valid_unique_generation`。
- 会话选择：`register_rejects_new_cookie_while_old_present`、
  `register_after_death_retires_old_cookie`、`select_client_requires_cookie`。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build Formal.Incarnation
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Incarnation.lean
```

公理依赖：`freed_handle_rejected`/`free_idempotent` 使用 `propext`、
`Classical.choice`、`Quot.sound`；`free_then_alloc_no_revival` 与
`register_after_death_retires_old_cookie` 使用 `propext`/`Quot.sound`；其余仅
`propext`。`#eval` 锚覆盖槽复用后旧句柄拒绝、Task id 复用旧 cookie 失效、死亡清出
前后会话选择。边界：模型不覆盖子树遍历（见 `Formal.Revoke`）、审计容量、owner 槽
配额、Gate 请求、TLB/DMA 硬件确认或 Rust 逐步细化；整套 `lake build` 在本机仍受既有
`RecoveryDedup`/`RecoveryWAL` 线程创建上限环境失败影响，未声称整套通过。本切片不
勾选 7-D 或替代组织级复核。


## 2026-12-26 G7 补强：磁盘空间配额与 DMA 停止/完成模型

按[阶段 7 九轨缺口审查](../docs/superpowers/reports/2026-12-26-stage7-gap-review.md)的
「模型」段补齐两个缺口：磁盘空间配额此前只有通用计数形状的部分覆盖；DMA 完成、
停止确认与复用此前没有模型。

### `Formal.SpaceQuota`（7-C，44 条定理）

对应 `prima-runtime/src/device/quota.rs::SpaceQuota` 的 reserve/commit/abort/free/
reclaimDomain 语义：全局额度先于每域额度、内核域 `K` 跳过每域上限但占全局、失败
不改账目、commit 仅结算不超过预留的实际字节、abort 释放预留并计一次 abandoned、
free 按已提交量截断、reclaim 只撤销该域未提交预留而保留已提交对象。域表抽象为
A/B/K 三个固定域。

- 良构与守恒：`empty_wellformed`、`reserve_wellformed`、`commit_wellformed`、
  `abort_wellformed`、`free_wellformed`、`reclaim_wellformed`。
- 准入拒绝：`reserve_global_rejected`、`reserve_domain_rejected`、
  `reserve_kernel_skips_domain_limit`、`commit_unknown_rejected`、
  `commit_over_reserved_rejected`、`abort_unknown_rejected`。
- 账目效果：`reserve_committed_unchanged`、`reserve_adds_reserved`、
  `reserve_total_grows`、`commit_success`、`commit_then_commit_rejected`、
  `abort_success`、`abort_releases_reservation`、`abort_then_commit_rejected`、
  `free_bounded`、`reclaim_reserved_self`、`reclaim_reserved_other`、
  `reclaim_totalReserved`、`reclaim_then_commit_rejected`。
- 列表辅助引理（`findRes_*`、`sumOver_eraseRes_of_find`、`sumFor_eraseRes_of_find`、
  `eraseRes_*`、`removeDomain_*`）均在 `Checks/SpaceQuota.lean` 审计。

公理依赖仅 `propext`/`Quot.sound`（无 `sorry`/`Classical.choice`/`native`）。
边界：不建模禁用模式、域槽/预留槽用尽、并发、u64 溢出分支、`Node::blocks()` 或
Rust 逐步细化；三个域是抽象，16 域上限与槽复用策略由 host 反例覆盖。

### `Formal.DmaQuiesce`（7-D/7-G，17 条定理）

对应 7-D/7-F 的 DMA 停止确认与 7-G 驱动重建行为：`complete` 仅当 `gen == b.gen`
且 `has req pending` 时接受并移除请求，否则原样拒绝；`beginStop` 保留 gen 与在途
请求；`confirmStop` 仅 `stopping → stopped`；`release` 仅 `stopped` 且无在途请求
时把同一槽位以 `gen + 1` 重新交给 `active` 新实例。

- 完成校验：`complete_accepts_matching`、`complete_rejects_stale_generation`、
  `complete_rejects_unknown_request`、`complete_preserves_generation_and_phase`。
- 停止与超时：`beginStop_retains`、`beginStop_idempotent`、
  `confirmStop_requires_stopping`、`confirmStop_active_rejected`、
  `confirmStop_stopped_rejected`、`stop_timeout_retains_resources`。
- 释放与复用：`release_requires_stopped_and_drained`、`release_rejects_active`、
  `release_rejects_stopping`、`release_rejects_pending`、`release_wellformed`、
  `stale_completion_rejected_after_release`、
  `stale_completion_rejected_after_release_new_slot`。

公理依赖仅 `propext`/`Quot.sound`（无 `sorry`/`Classical.choice`/`native`）。
边界：不建模 IOMMU/IOTLB 硬件、物理页哨兵、DMA 映射表、设备队列容量、并发 CPU
交错、超时数值与重试计数；`release` 合并释放与同槽复用；真实请求/完成路径由
host 与 QEMU 证据（7-D/7-F/7-G 报告）覆盖，不由本模型细化。

复现：

```sh
cd lean
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/SpaceQuota.lean
elan run leanprover/lean4:v4.36.0 lake env lean Checks/DmaQuiesce.lean
```

2026-12-26 本机 `LEAN_NUM_THREADS=2` 整套 `lake build` 退出 0（60 jobs；此前
RecoveryDedup/RecoveryWAL 线程上限失败为环境问题，本次通过）。`Checks/CpuQuota.lean`
与 `Checks/Incarnation.lean` 仍未列入 `scripts/ci.py` 的 `formal` 元组（见 G7 报告）；
本切片新增两份 Checks 同样需由 lead 列入。本模型不勾选 7-C/7-D/7-G/7-H 或阶段 7。


## 2026-12-27 R5：COSIR 授权语义与内核槽位实现对齐模型

R5 要求对照 COSIR 条款、共享/平台实现与 Lean 命题。新增 `lean/Formal/AuthoritySlot.lean`
（namespace `Formal.AuthoritySlot`，31 条定理）建模内核 COSIR §4/§6.2 授权的具体表示：
`Handle = (slot, generation)` 物理槽可复用而 generation 释放递增、`u32::MAX` 后置 0 永久退役；
`Entry` 含 holder/targetAlive/rights/单调 `capId`/`parentCap`，对应 `CapabilitySlotTable`、
`CapabilityRecord` 与 `CapabilityHistoryRecord` 的授权投影。`authorize`/`derive`/`drop`/`revoke`
的返回分类 `Err = noSuch | stale | notHolder | targetDead | missingRight | rightsEscalation |
structural | capacity`。

- 授权：`authorize_ok`/`authorize_free`/`authorize_stale`/`authorize_dead_target`/
  `authorize_wrong_holder`/`authorize_missing_right`（单一失败类与成功结果）。
- 分配与失败原子性：`derive_ok_handle`/`derive_ok_marks_slot`/`derive_ok_preserves_other`、
  `derive_failure_preserves`、`derive_capacity_is_atomic`、`derive_occupied_slot_rejected`、
  `derive_retired_slot_rejected`、`derive_child_cap_id_ordered`。
- 丢弃与槽位复用：`drop_failure_preserves`、`drop_ok_clears_slot`、`drop_structural_rejected`、
  `derive_makes_old_generation_stale`、`drop_then_reuse_generation`（旧句柄 stale、新句柄
  generation+1 且可授权）、`retireEntry_*`（耗尽退休）。
- 撤销域与容器旧 token：`retireWhere_outside`/`retireWhere_live_false`/`retireWhere_retires`、
  `revoke_success`、`revoke_retires_root_authority`、`revoke_container_token_rejected`、
  `revoke_preserves_outside`、`revoked_exhausted_slot_capacity`。

公理审计 `Checks/AuthoritySlot.lean` 覆盖全部 31 条，依赖仅 `propext`/`Quot.sound`
（无 `Classical.choice`/`sorryAx`/native）。同时 `Checks/Incarnation.lean` 补齐
`freeSlot_at_live`、`alloc_slot_generation`，现覆盖 `Formal.Incarnation` 全部 14 条。

**映照边界与已裁决偏差**（行号按 `fbcec8c` 的 `git grep`）：

| 项 | 内核（`arch/x86_64/kernel/src/bootstrap.rs`） | 模型/裁决 |
|---|---|---|
| 授权检查顺序 | `authorize:5558` 槽→目标存活→holder→权限；`derive_capability:6220` 槽→holder→目标存活→Derive→子集→类型 | 模型分别镜像两者；COSIR §6.2 允许多个适用错误任选，属可接受优先级差异 |
| 槽位复用身份 | `CapabilitySlotTable:1756/1803/1825` 槽复用、generation 递增、0 退休；`cap_id` 单调 (`allocate_capability_slot:5043`) | COSIR §3 opaque ID 交由 §18 细化表示；旧句柄复用后 stale、单调 `cap_id` 保 §4.2 父子序；整表最低槽策略与 192/256 容量未建模 |
| 溢出边界 | `next_cap_id == u32::MAX` 时 `checked_add(1)` 失败返回 `CapacityExceeded`，最大已发 ID 为 `u32::MAX-1` | cosir host `fresh_cap` 可发 `u32::MAX` 后再 `IdExhausted`；两者此后都拒绝且状态不变，差 1 个边界 ID，属细化层溢出策略，未解释安全含义 |
| 错误名 | `NoSuchCapability`/`StaleHandle`/`NotHolder`/`MissingRight`/`TargetDead`/`RightsEscalation`/`StructuralCap`/`CapacityExceeded`/`AuditFull` | cosir `InvalidCap`/`NotHeld`/`MissingRight`/`TargetDead`/`RightsExceeded`/`StructuralCap`/`IdExhausted`；`Stale` 仅细化层（无 ID 复用）；`AuditFull` 属 §2.2 排除的日志容量 |
| 持有者空间 | `space_of:12083` 将 Task 映射到 Process 能力空间；`cap_view.rs` 每进程本地句柄与 fork 视图 | COSIR `HeldBy(TaskId)`、Lean 单 holder；Process 共享空间与 fork 本地别名未建模（未证明项） |
| 容量与审计 | `MAX_CAPABILITY_HISTORY=1280`、`AuditFull` 预检、`revoke_audit_full_preserves_*` host 反例、`MAX_CAPABILITIES_PER_SPACE` | §2.2 排除容量；失败原子性由内核预检+host 测试覆盖，模型将容量折叠为 `capacity`，不证明预检完备 |
| 容器/撤销 | `revoke_capability:8144`/`drop_task_capabilities:8228`/`ns_destroy:6928` 删除位置并退休槽位；消息/Namespace 保留旧句柄但不可授权 | 模型 `revoke_container_token_rejected`：保留句柄为 stale/noSuch；`Formal.Revoke` 保留 `InMessage/InNamespace` 位置并置 `active=false`。两者授权均拒绝，但容器状态不等价，`ISSUE-REVOKE-CONTAINER-001` 仍登记 |
| 未建模 | 审计事件与 gate 丢失预检、`drop_capability_inner:5596`、`positions`/fork 视图、并发/SMP | 属未证明项，不由此模型升级为 Rust 细化 |

复现（`lean/`，`LEAN_NUM_THREADS=2`）：

```sh
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/AuthoritySlot.lean
elan run leanprover/lean4:v4.36.0 lake env lean Checks/Incarnation.lean
```

`scripts/check_handle_refinement.py --mutation-test` 扩展为三种变异：generation 复位 1、
耗尽时复位 1、构造器接受 generation=0；三者均由 `Refinement/Handle.lean` 证明步骤拒绝
（退出 0）。R5 报告记录了完整命令、退出码、过期输入拒绝与未覆盖项；本模型不勾选
7-D/7-H 或阶段 7，不构成组织级独立复核。附：本机 2026-12-27 计数为 `QuotaPool` 16/16、
`Memseg` 28/28、`Revoke` 36/36（历史正文中的 15/29/25 计数仅保留为当时记录）。

## 2026-12-27 R1 P5：能力派生历史密封归档参考模型

`lean/Formal/AuditArchive.lean`（namespace
`Formal.AuditArchive`，25 条定理）与 `Checks/AuditArchive.lean`。模型把实现投影为：
`Record{handle (完整 slot+generation), capId, parent, payload}`；`State{active, sealed,
claimed, digest, liveHandles, liveChains, auditLog, auditReserved, authTable}`；
`verify` 检查容量（`claimed > max`）、`sealed.length = claimed`、逐条链摘要与最终摘要；
`eligible` 要求完整 Handle 不在 `liveHandles` 且不在任一 `liveChains`；`compact` 成功后
只把 `active.filter eligible` 滚动封入 `sealed`，活动表保留剩余相对顺序，失败返回原
状态且不改审计/预留；`archivedQuery`/`findRecord`/`findArchived` 按完整 Handle 查找。

- 校验完整性：`verify_intact`、`verify_claimed_too_large`、`verify_length_mismatch`、
  `verify_entries_digest_mismatch`、`verify_final_digest_mismatch`。
- 失败原子与容量：`compact_verify_error_preserves`、`compact_failure_preserves`、
  `compact_archive_full_preserves`、`compact_no_eligible_noop`。
- 内容保留：`compact_keeps_ineligible`、`mem_sealable_of_eligible`、
  `compact_seals_only_eligible`、`sealList_records`、`compact_keeps_old_archive`、
  `compact_keeps_all_active`、`sealList_consistent`。
- 审计/授权不变：`compact_audit_unchanged`、`compact_preserves_live_and_auth`。
- 活链与全句柄：`live_chain_parent_retained`、`findRecord_sound`、
  `findArchived_sound`、`archivedQuery_error_explicit`、`archivedQuery_ok_sound`。
- 显式查询接口：`checkedQuery_active_hit`（活动历史命中短路，对应
  `history_record_checked` 先查活动历史）、`checkedQuery_archive_error`（活动未命中且归档
  校验失败时显式 `Err`）。

公理审计 `Checks/AuditArchive.lean` 覆盖全部 25 条：依赖仅 `propext`/`Quot.sound`
（3 条无公理），无 `Classical.choice`/`sorryAx`/native。

**实现映照与审阅边界**

| `arch/x86_64/kernel/src/bootstrap.rs` | 模型与边界 |
|---|---|
| `MAX_SEALED_HISTORY`、`MAX_CAPABILITY_HISTORY`、`HISTORY_COMPACT_WATERMARK`、触发 `let _ = self.compact_retired_history()` | 模型以 `maxArchive` 参数与候选判定抽象；960 水位与静默忽略失败由契约/宿主证据覆盖，未作为 Lean 前提 |
| `SealedHistoryRecord`、`sealed_history_digest`、`verify_sealed_history` | 模型用抽象 `Hash` 与 `entriesDigestOk/chainDigest`；FNV-1a 字节布局、碰撞/主动篡改与一致改写不证明（契约已限定为本地自检） |
| `compact_retired_history`、`handle_used_by_live_chain`、`parent_handle_of_unchecked` | `verify_*`/`compact_*`/`live_chain_parent_retained` 覆盖原子性、容量与活链祖先保留；超 `MAX_TRACE_CHAIN` 保守返回受保护由实现注释/契约登记，模型以外部 `liveChains` 投影 |
| `history_record_checked`、`sealed_history_record_unchecked`、`capability_history_record`、`sealed_history_len`、`capability_history_len` | 修订后显式 `Result<Option<Record>, HistoryArchiveError>` 对应模型 `archivedQuery_error_explicit/archivedQuery_ok_sound`；活动命中短路对应 `checkedQuery_active_hit`/`checkedQuery_archive_error`。`GateDelivered` 根回退与旧 Option 包装的歧义语义未建模（契约已注明） |
| `archived_audit_summary`、`chain_audit_counts`、`audit_trace_into` | 显式 `Result<Option<AuditSummary>, HistoryArchiveError>` 对应模型；`audit_trace_into` 仍保留独立内联计数但新增宿主对拍（`p5_live_and_archived_audit_summary_match...`）约束，去重为可选清理；模型只覆盖摘要的链/计数规则抽象，不细化事件载荷 |
| 跨轮密封顺序 | 模型仅证每轮活跃相对顺序保留（`sealList_records`）；契约已明确跨轮为封存轮次顺序而非全局 `created_at`/追加顺序，`created_at` 保留 |
| 审计预留/预检与拒绝顺序 | `compact_audit_unchanged`、`compact_failure_preserves`、`compact_archive_full_preserves`；修订后宿主机覆盖 reserve 存在时压缩、历史满 + 审计域满顺序（先 `AuditFull` 再 `CapacityExceeded`）与状态不变；预检完备性未形式化 |
| 性能/成本 | 压缩入口先校验一次，内部使用不重复校验查找；`archived_audit_summary` 经 `immutable_record` 对归档句柄仍会二次校验（契约“入口校验一次”对此路径略强，登记为次要性能残差）；显式查询 O(S) |
| 未证明字段 | FNV 抗碰撞与具体编码/一致改写、持久化/掉电、Store/VFS 依赖、并发（单状态锁外）、Rust 细化/源抽取、归档权限/保密/外部锚、`GateDelivered` 与 fork 预留/Drop 交互、`MAX_TRACE_CHAIN` 超长链可达性、摘要统计代码去重、`archived_audit_summary` 权限契约与组织级独立复核 |

复现（`lean/`，`LEAN_NUM_THREADS=2`）：

```sh
elan run leanprover/lean4:v4.36.0 lake build
elan run leanprover/lean4:v4.36.0 lake env lean Checks/AuditArchive.lean
```

`scripts/ci.py formal` 在 Audit 与 AuditQuery 之间检查 AuditArchive。
