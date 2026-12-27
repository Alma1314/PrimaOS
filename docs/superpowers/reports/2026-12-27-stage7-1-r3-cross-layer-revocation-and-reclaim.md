---
id: report-stage7-1-r3-cross-layer-revocation-and-reclaim-20261227
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R3：跨层撤销与回收（逐类定义、宿主故障注入与 QEMU 缺口）

## 结论与范围

本文对应 **7.1-R 的 R3「跨层撤销与回收」**（不是[九轨缺口审查](2026-12-26-stage7-gap-review.md)
中同名不同义的 R3 接管整改）。交付内容：

1. 逐类给出能力、会话、在途 IPC、映射、DMA 的停止准入、失效确认与最终释放点
   （下表；契约正文仍由 lead 按[三处裁定](2026-12-27-stage7-contract-alignment.md)维护）。
2. 在 owned 文件补齐宿主故障注入：
   - `arch/x86_64/kernel/src/iommu.rs`：把 `release_task` 的 CCMD/IOTLB 两次全局失效
     抽成可分别注入的私有闭合步骤，新增 2 项 kernel host 测试，覆盖**分别延迟/失败**
     上下文失效与 IOTLB 失效时保留 BDF 绑定与域页表、同 BDF 重绑 `AlreadyBound`、
     两项齐备后只释放一次、无关域上下文与叶子映射不变、绑定刷新失败同样保留保留；
   - `prima-user/src/driver_recovery.rs`：新增 2 项宿主联合测试，覆盖远核撤销确认
     延迟期间拒绝旧授权和重绑、并发撤销跨死亡保留、迟到完成/旧资源 epoch 失效、
     无关槽持续进展、设备静默超时隔离、停止与 DMA 确认乱序锁存及确认后仅结算一次。
3. 逐项核对三处裁定的 R3 部分与 Haiku/seL4 参考边界；保留首次 TLB 确认超时失败
   记录与根因未定说明，并给出 lead 串行执行的 QEMU 命令、feature 与见证断言。

**证据范围与限制（先读）**：本文只有**宿主测试与静态代码核对**；**未运行 QEMU、
`cargo xtask`、完整 workspace、`cargo xtask lint`、`docs.py build/check`、Lean 或
组织级独立复核**。用户态没有分别查询上下文失效与 IOTLB 失效的 syscall；真实内核仅
向用户态提供“旧任务消失且同 BDF `dev_iommu_bind` 成功（旧绑定已释放）”这一合取
观测。本文新增的是内核状态机/用户态门控的宿主注入夹具，**不构成** QEMU 硬件分别
延迟 CCMD/IOTLB 的读数，也不构成两项硬件失效分别读取的证据。**没有 QEMU 硬件级
分别延迟夹具：该验收项登记为缺证据，不是已通过。** 不勾选阶段 7/7.1 或任何子轨，
不放宽预算、守卫、配额或白名单；不修改默认镜像、既有冻结事件、协议或 Cargo 清单。

## 基线与输入

- 基线提交：`fbcec8c`（父 `0fa3510`，lead 公告的 7.1-A 基线清单提交；开工时
  HEAD `0fa3510`）。
- 隔离副本 `/tmp/reclaim-r3-iso` = `git archive fbcec8c`，tar 流 sha256
  `d68dd465fd0bb099199603c6e82cd082675a5d332d7c42bbaa56aeecc735421e`。
- 仅叠加本轨道 owned 文件（sha256）：

  | 文件 | sha256 |
  |---|---|
  | `arch/x86_64/kernel/src/iommu.rs` | `c9c057e284ee09b426df5c411fee04cd24593badbd35bad147079011804fb741` |
  | `prima-user/src/driver_recovery.rs` | `52e429c00c83458cc8619d89069c9280f52c09274dc68b866e66e8b7367ed8b3` |

- 共享工作树写作期间含其他轨道未提交改动（`frames.rs`、`mem.rs`、`sched.rs`、
  `prima-user/src/lib.rs`、`lean/`、`scripts/` 等），**不纳入**本文证据；隔离副本
  不含这些改动。共享树直接运行相同测试仅作补充记录（见命令表）。
- 工具链为仓库固定 nightly；PATH 前置 `$HOME/.elan/bin:/usr/lib/llvm-18/bin`；
  x86_64 工作区位于 `arch/x86_64/Cargo.toml`。
- 上游契约/报告：
  [驱动任务死亡恢复契约](../specs/2026-12-26-driver-task-death-recovery.md)、
  [监督者驱动实例契约](../specs/2026-12-26-supervisor-driver-instance-supervision.md)、
  [7-D 选择性撤销完成点](../specs/2026-12-20-7d-selective-revocation-completion.md)、
  [三处验收含义裁定](2026-12-27-stage7-contract-alignment.md)、
  [7-D 撤销报告](2026-12-20-7d-revocation-completion.md)、
  [7-F 设备报告](2026-12-22-stage7-7f-devices-iommu-persistence.md)、
  [R3/R4/R6 接管报告](2026-12-27-stage7-r3-r4-r6-takeover.md)、
  [驱动程序死亡报告](2026-12-26-driver-task-death-recovery.md)。

## 逐类停止准入、失效确认与最终释放点

“停止准入”指撤销/死亡/故障发生后，旧主体不得再提交新操作或新引用；“失效确认”指
必须取得何种完成证据； “最终释放点”指资源何时且只一次归还、由谁持有销毁权。

| 类别 | 停止准入（不再接受新操作） | 失效确认 | 最终释放点与责任 | 旧引用防复活 / 独立授权 |
|---|---|---|---|---|
| 能力与派生授权 | `revoke_capability`、`cap_drop`、Task 销毁、Gate/Request 授权丢失；子树活动位置/记录删除，消息与 Namespace 中条目保留为**退休句柄**不占活动位置；审计空间不足在改动前 `AuditFull` | 内核对象锁内同步完成；槽位释放时 generation 递增并写入不可变历史；退休句柄无活动位置 | 槽位仅在记录/位置删除且历史写入后释放；Segment 槽另需无活动 cap、无 CPU 映射、无 DMA 登记、审计可写才由 `orphan_segment_slot`/`reclaim_orphaned_segments` 回收 | 槽位复用后旧句柄按 `(slot,generation)` 返回 `StaleHandle`；`Formal.Incarnation` 的 `freed_handle_rejected`/`free_then_alloc_no_revival`；只撤销目标子树，其它独立授权继续可调用（STAB-3 host 反例） |
| 会话/OFD | `CLOSE`、客户端死亡、Store 每轮消息前扫描发现完整 `task_cookie` 失配、会话 generation 失配、Store 重启；旧 client 未清出前拒绝同 Task id 新 cookie 注册 | 扫描后清理 client、直接/代理异步通道段与映射、`close_owner`；仅最后 owner 关闭才减 OFD 引用 | client/owner 槽、reply cap、通道段与映射在清退步骤释放；槽位复用必须新完整 cookie；`test-revoke` 十轮超过每 Process 8 会话预算证明可继续注册 | 旧 cookie 不能选择新会话（`sessions.rs` `same_task_id_new_generation_requires_dead_client_retirement`）；旧 fd/OPEN 返回 `ESTALE`（`test-restart`）；主会话与无关域未被回收 |
| 在途 IPC / Gate 请求 | 已入队消息不撤回（入队即提交）；发送者撤销只把其中 cap 变退休身份。Gate/Request cap 丢失、客户/服务 Task 销毁、撤销、移动、绑定、命名空间或 IPC 带走授权时，受影响 `Queued`/`Capacity`/`Delivered` 请求终止并唤醒等待者 | Gate/Request token 以 `(slot,generation)` 判定；授权丢失产生 `GateTerminated`/取消；已编辑的客户端状态不回溯回滚 | 请求 token 退休、等待者唤醒；消息容器只能被对应释放操作消费一次；服务者已提交副作用保留 | 别名残留不能维持服务授权；槽位复用旧句柄不匹配且不重复 `CapabilityDropped`；`gate.rs` host 反例（`last_gate_authority_loss_covers_*`）与 `revoked_message_token_*` |
| CPU/TLB 映射 | `memseg_unmap`、换叶/换根、Task 销毁、页表回收：自目标地址空间清叶并记录目标 CPU 集合，期间不再发布可访问旧翻译 | 每个目标 CPU 分别确认（2/4 vCPU）；延迟/迟到确认以原子最大值发布 SEEN/ACK（不回退）；缺确认有界失败不回收；`DriverSupervisor` 侧 `CpuRevocationTargets` 拒绝非目标/越界/重复确认，未全确认前 `confirm_revocation`/绑定均拒绝 | 只有全部目标确认后才归还帧/根，槽位按 generation 判定；确认前禁止复用 | 本片 `driver_recovery` 宿主测试：两核目标 CPU 0 已确认、CPU 1 延迟时 `bind_instance` 持续 `RevocationPending`，确认后新实例绑定；旧 epoch 迟到 CPU 确认返回 `StaleEpoch` 且不触碰新实例；另一槽 `progress` 在撤销/隔离窗口内递增 |
| DMA 与设备（IOMMU 域） | 设备停止：写 `device_status=0` 并在 10,000 次有界轮询内读回 0；非零读回或设备静默不得记停止；块驱动在途探测/失败先停止再释放，未确认则保留页与映射；`driver-death` 路径先 `begin_takeover` 阻止旧提交/请求 | 内核 `release_task`：先清该任务上下文表项，再分别执行 CCMD 与 IOTLB 全局失效，要求忙位清除后再检查 CCMD.CAIG(bit59)/IOTLB.IAIG(bit57)==`01`；**两项都成功后**才清 BDF 绑定并销毁域页表；任一项失败/超时 → `release_device_state` 的 `?` 提前返回错误、旧任务存活、DMA 登记与 MMIO **不移除**（静态核对 `bootstrap.rs` 的 `release_device_state`/`task_destroy` 路径；本片未改共享 `bootstrap.rs`，未新增该层宿主注入）、同 BDF 重绑 `AlreadyBound`。用户态只有“旧任务消失且同 BDF `dev_iommu_bind` 成功”的合取观测 | 确认后：内核清绑定、域页表（`release_task` 一次；重复调用 `Ok(false)` 不再失效/销毁），`release_device_state` 再移除 DMA 登记与 MMIO；管理器在 Done 校验通过后按 `GuardSettlement` 顺序做 1 次旧登记注销 + 5 次 `memseg_destroy` + 5 次 `cap_drop`，每成功步骤只做一次，失败保留进度；`settle_guards` 最多 3 次同路径续做，耗尽登记 `Isolated`（归属/剩余槽/已销毁/dropped/失败步骤），不记作已释放；隔离 worker 只持 `Derive|SegMapR|SegMapW`，`SegDestroy` 仅在管理器 | 本片 `iommu.rs` 宿主测试：分别失败 CCMD（IOTLB 不尝试）或 IOTLB（CCMD 已成功）时绑定/域保留、同 BDF 重绑 `AlreadyBound`；两项确认后只释放一次、第二次调用不触发失效；无关任务域上下文与叶映射保持；新分配域页表为零，旧 IOVA 无叶。`driver_recovery` 测试：停止读回非零/静默超时进入 `Isolated`，两项失效齐备后仅结算一次，迟到完成与旧资源 epoch 被拒，另一槽继续完成请求 |

**契约澄清建议（lead 落盘，非本片修改）**：

- 停止确认与 DMA 失效确认**顺序不限**，各自对退场 epoch 只锁存一次；本片宿主测试
  验证“DMA 先确认、停止后到”与“停止先确认、仅 CCMD 完成”两类次序。
- `confirm_takeover` 返回 `Ok(epoch)` 仅表示停止与 DMA 双确认成立并发布 `Bind` 许可；
  若并发撤销在飞，`DriverPhase` 可进入 `AwaitingBind` 但 `bind_instance` 必返回
  `RevocationPending`（`accepts_request` 为假）。管理器不得在 `bind_instance` 成功前
  发送 `ACTIVATE` 或分配/使用新 DMA 页（现有 `servicemgr` 顺序即先 bind 后 ACTIVATE，
  bind 失败输出 `bind_refused` 并隔离）。建议在监督契约中点明该两段式门控，避免把
  `permit` 见证读成“已允许激活”。
- 管理器死亡/部分回收失败：`GuardSettlement`/`SettlementLedger` 只在管理器本地内存；
  管理器死亡不会把记录或旧 cap 交给新管理器，也不触发自动续做。`Isolated` 资源属于
  “占用/待结算”，不得计为已释放；新管理器不得假定旧资源已释放；当前没有存活主体能
  查询或续做（确定性清理只能来自整机重启或后续流程）。本片与 recovery 轨道对齐后
  确认 R4 不引入持久化/移交，按此默认口径保留为开放缺口。

## 三处裁定的 R3 部分落实与边界

1. **Ready/探针结束 vs 服务可用**：
   - `driver_recovery.rs` 的 `ServiceReadyGate` 默认 `ProbeEnd`；`on_instance_ready`/
     `done=1` 不改变它；只有探针结束后由外部（非 worker 自读、非零 cookie、非旧
     epoch）客户端经替代服务 epoch 完成新请求才转 `ServiceReady` 并固定首条证据。
     现有宿主测试 `ready_after_takeover_is_probe_end_until_external_client_request_completes`
     与 `dynamic_app_survives_driver_death_and_continues_with_replacement_service` 覆盖。
   - 基线 `fbcec8c` 的 `DriverSupervisor::on_instance_ready` 仍提前调用
     `budget.on_success`；与 recovery 对齐后，由 **recovery（R4）** 负责
     `prima-user/src/lib.rs`/`servicemgr` 共享改动：把 `on_instance_ready` 注释与
     语义明确为探针结束、不提前清零连续失败，并新增服务可用事件（外部非 worker
     客户端经当前服务 epoch 完成新请求）才清零预算。本片不改共享文件，也不把
     `DRVDEATH|done=1` 写作服务恢复。
2. **DMA 双失效分别确认**：
   - `DmaInvalidationEvidence { old_instance_dead, binding_released, pending_observed,
     context: FlushOutcome, iotlb: FlushOutcome }` 分别建模两项，`both_flushed()` 为
     上下文与 IOTLB 各自 `Completed` 且旧绑定释放；`confirm_takeover` 只接受
     `both_flushed()`；`released()` 依赖内核 `release_task` 仅在两项确认后释放绑定。
   - **限制照实记录**：用户态无分别查询接口；`released()` 是一次合取观测，不是两项
     硬件失效分别被读取的证据；`pending_observed` 只记录 `Error::Again` 重试诊断。
     本片内核宿主夹具通过 `release_task_with` 分别注入两项成功/失败/延迟，验证状态
     机保留与一次回收；`driver_recovery` 宿主用 `flush_incomplete` 分别延迟/失败
     单项。**没有 QEMU 硬件级夹具：缺证据**（见下文建议补丁与 QEMU 清单）。
3. **管理器死亡/部分回收后的结算责任与隔离归属**：
   - 归属与进度由 `IsolationOwner::{Manager, ManagerWithWorker(cookie),
     DetachedWorker(cookie)}` 与 `SettlementRecord`/`SettlementLedger` 表达；
     部分失败 11 个位置逐点注入、重复入口不重放、隔离后外部显式续做只登记
     `Settled` 均有宿主证据。
   - 管理器死亡后无持久化/移交：`manager_loss_before_activation_records_detached_worker_ownership`
     验证 `DetachedWorker` 终态、5 段仍 `Held`、自动结算入口不越界重试且不记已释放。
     与 recovery 对齐结果：R4 不持久化/不移交 `GuardSettlement`、不把旧 cap 交给
     监督者/Store；新管理器不得假定旧资源释放。保留为未解决缺口，不计已释放。

## 参考边界与反例

- [seL4 借鉴提案](../specs/2026-12-25-sel4-architecture-adoption.md)仅作 7-D/7.1
  撤销问题参考，不新增退出门槛。
- [Haiku 借鉴提案](../specs/2026-12-27-haiku-architecture-adoption.md)的 R3 部分仅作
  **反例**：共享 area 依赖引用计数（释放不等于可撤销）、核内驱动无域级 IOMMU 隔离；
  **不借鉴其回收模型**；确认前禁止复用、确认后仅回收一次仍按原契约验证。
- **停止条件**（任一出现立即停止交接并保留失败记录）：旧授权复活、未确认静默/失效
  即归还资源、提前复用或重复回收、数据错误。本片宿主测试未观察到上述反例；QEMU
  硬件分别延迟缺夹具，不据此宣称已覆盖。

## 实现摘要

| 文件 | 改动 |
|---|---|
| `arch/x86_64/kernel/src/iommu.rs` | `invalidate` 抽出纯 `invalidate_with(read, write, ...)` 便于分项脚本化；新增私有 `State::release_task_with`（生产 `release_task` 以 `invalidate_context`/`invalidate_iotlb` 委托，默认镜像行为不变），供宿主分别注入 CCMD/IOTLB 结果；新增 `delayed_context_or_iotlb_keeps_binding_and_domain_and_reclaims_once` 与 `bind_invalidation_timeout_reserves_binding_and_keeps_domain`。无 `unsafe`、无硬件访问新增、无新 Cargo feature。 |
| `prima-user/src/driver_recovery.rs` | 新增 `r3_delayed_remote_core_confirmation_blocks_rebind_and_late_events_are_old_only` 与 `r3_silent_device_with_delayed_dma_isolates_then_settles_once_on_late_confirm`；不改现有公共类型/tag/字段。 |
| `docs/superpowers/reports/2026-12-27-stage7-1-r3-cross-layer-revocation-and-reclaim.md` | 本报告（新建）。 |

默认镜像与既有冻结事件未变：未改 `protocol.rs`、Cargo 清单、`xtask`、`bootstrap.rs`、
`syscall.rs`、`lib.rs` 或其它成员 owned 文件；`release_task` 的调用序列与
`invalidate_with` 与原实现一致（先等忙清除、写 `busy|command`、再等忙清除、检查
全局失效编码）。

## 命令与结果

原始输出仅在 `/tmp/reclaim-r3-*.log`，不入库。

| 命令/输入 | 实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `git archive fbcec8c` + 两 owned 文件 overlay（sha256 见基线） | 本片实跑 | tar `d68dd4…421e`；overlay 见上表 | 隔离副本 |
| `cargo test -p prima-x86_64-kernel --manifest-path arch/x86_64/Cargo.toml --offline --lib iommu`（隔离副本） | 本片实跑 | 退出 0；7 passed / 0 failed（原 5 + 新 2） | host |
| `cargo test -p prima-x86_64-kernel --manifest-path arch/x86_64/Cargo.toml --offline --lib`（隔离副本） | 本片实跑 | 退出 0；621 passed / 0 failed / 1 ignored | host |
| `cargo clippy -p prima-x86_64-kernel --manifest-path arch/x86_64/Cargo.toml --all-targets --offline -- -D warnings`（隔离副本） | 本片实跑 | 退出 0 | 静态 |
| `cargo test -p prima-user --features driver-death --lib --offline`（隔离副本） | 本片实跑 | 退出 0；96 passed / 0 failed（含新 2 项） | host |
| `cargo test -p prima-user --lib --offline` / `--features driver-death-r4 --lib --offline`（隔离副本） | 本片实跑 | 各退出 0；96 passed / 0 failed | host |
| `cargo clippy -p prima-user --features driver-death --all-targets --offline -- -D warnings`（隔离副本） | 本片实跑 | 退出 0 | 静态 |
| `cargo test -p prima-drivers --features driver-death --lib --offline`（隔离副本） | 本片实跑 | 退出 0；7 passed / 0 failed | host |
| `rustfmt --edition 2024 --check arch/x86_64/kernel/src/iommu.rs prima-user/src/driver_recovery.rs`（隔离副本） | 本片实跑 | 退出 0 | 格式 |
| `python3 scripts/docs.py self-test` | 本片实跑 | 退出 0（`PASS docs self-test`） | 文档 |
| 共享树 `cargo test -p prima-user --features driver-death --lib driver_recovery --offline` | 本片实跑（补充） | 退出 0；28 passed（共享树当时含其他轨道未提交改动） | host（补充，不替代隔离副本） |
| `cargo run -q -p xtask --features driver-death -- test-driver-death` 等 QEMU 命令 | **未运行**（QEMU 由 lead 串行） | 无新 QEMU 证据 | QEMU |
| 完整 workspace、`cargo xtask lint`、`docs.py build/check`、Lean | **未运行** | 共享树含其他轨道改动；由 lead 串行 | 整仓/文档/Lean |
| 组织级独立复核 | 未进行 | 不替代 | 复核 |

## 失败、反例与修复记录

1. 新 kernel 宿主夹具初版把上下文/页表数组留在按值返回的结构体里，指针在结构体
   移动后失效，首个 CCMD 失败断言读到原上下文 `[140557875531777, 257]` 而非
   `[0, 0]`；改为 `Box` 固定字段地址后重跑通过。
2. 新 `bind_invalidation_timeout...` 测试初版触发 `unused_assignments`（假寄存器只经
   指针读）；补一条断言寄存器保持 `CCMD_ICC`（同时验证失败未改写命令）后 clippy
   `-D warnings` 通过。
3. 新宿主测试初版断言 `route_request(old)` 在重绑后迟到旧撤销期间返回
   `RevocationPending`，实际先按 epoch 返回 `StaleEpoch`（`route_request` 先校验
   epoch，`complete_request` 先判撤销在飞）；按实现意图更正期望并保留两类拒绝。
   DMA 证据测试中先传入 `released`（虽停止读回非零但 DMA 确认已锁存），随后
   单 CCMD 证据在停止确认到达时合法完成双确认；将该语义拆为独立“乱序确认”用例，
   并在隔离主用例中移除提前锁存的 `released` 证据，避免掩盖。
4. 保留历史失败：2026-12-27 联合 4 vCPU 首次实跑（见[R3/R4/R6 接管报告](2026-12-27-stage7-r3-r4-r6-takeover.md)）
   在 `app_submitted` 后、`died` 前于 `tlb.rs:372` 触发卸载确认超时；当时未下发
   撤销请求，首次 panic 缺逐核现场，**根因未定**。后续以原子最大值发布 SEEN/ACK
   并在组退出等待期间服务本核待处理失效后 2/4 核各两轮通过，但原失败记录保留、
   不宣称根因已定位。
5. 本片未观察到旧授权复活、提前复用/重复回收或数据错误反例；QEMU 硬件级分别延迟
   CCMD/IOTLB 未执行，缺证据。

## 给 lead 的 QEMU 命令、feature 与见证断言

以下命令由 lead 串行执行；执行前按既有流程显式重建 `prima-user`/`prima-services`
并清理对应 artifact 缓存（避免旧服务副本）。任一命令未运行前不得记为通过。

1. 既有成功路径回归（验证 `iommu.rs` 重构未改默认行为）：

   ```
   cargo run -q -p xtask --features driver-death -- test-driver-death
   ```

   - feature：`driver-death`；两轮退出 0；`DRVDEATH|`/`DRVTAKEOVER|` 严格 13 行顺序：
     `probe=1, bind=1, armed=1, died=1, spawn=1, rebind=1, reset=1, permit=1,
     bound=1, read=1, late=1, reclaimed=5, done=1`；`failure_diags` 全不出现。
2. 设备/IOMMU 层（双域与旧地址拒绝、无关域进展）：

   ```
   cargo run -q -p xtask --features iommu-probe -- test-iommu
   ```

   - feature：`iommu-probe`；两轮退出 0；`IOMMU|` 行严格顺序：
     `peer_did=1;before=1`, `probe=1`, `id=1af4:1042`, `bind=1;did=2`,
     `read=1;st=0`, `deny=1;same=1`, `progress=1;reset=1`, `reclaimed=1`,
     `reconcile=1`, `done=1`, `peer_after=16`；磁盘字节符合既有校验。
3. 映射层远核延迟确认（2/4 vCPU）：

   ```
   cargo run -q -p xtask --features shootdown-probe -- test-shootdown
   ```

   - feature：`shootdown-probe`；2/4 核各两轮退出 0；沿用 `xtask/src/protocol.rs`
     `validate_shootdown` 断言：迟到确认、重复投递、缺确认超时与退休根安全检查
     全部通过（最后确认前不复用）。
4. 跨层撤销联合路径（驱动死亡窗口内私有段撤销，2/4 vCPU）：

   ```
   cargo run -q -p xtask --features driver-death-revoke -- test-driver-death-r4
   ```

   - feature：`driver-death-revoke`；2/4 核各两轮退出 0；见证顺序要求
     `DRVDEATH|died=1` → `DRVDEATHR4|revoked=4` → `DRVDEATHR4|probe_done=1`
     （即 `died → revoked=4 → probe_done` 唯一有序），且
     `revoked=4` 中每轮旧能力重映射被拒、解除映射后销毁成功；四轮
     `service_ready=1` 仅在新请求 seq4 完成后出现（Ready 探针/服务可用分离）。
5. 会话层补充（已有机制回归）：

   ```
   cargo run -q -p xtask --features revoke-probe -- test-revoke
   ```

   - feature：`revoke-probe`；两轮退出 0；每轮恰好依次出现
     `S9REVOKE|case=session_slots;status=0` 与 `S9REVOKEDONE|fail=0`。
6. **分别延迟 CCMD/IOTLB 的 QEMU 硬件级夹具（当前缺，未实施）**：

   - 需要共享改动（由 lead 串行合入）：kernel Cargo feature（建议
     `iommu-delay-ccmd = []`、`iommu-delay-iotlb = []`，默认关闭，绝不出现在默认
     镜像）、`release_task` 中 feature-gated 返回 `InvalidationPending`/
     `MappingFailed` 以模拟选定失效超时，以及 `servicemgr` 在限定该 fixture 的
     feature 下于 `old_alive` 后有界失败退出（当前 `old_alive` 后主循环继续，
     `test-driver-death` 会 60 s 超时而非给出结构化失败），再加 xtask 命令/断言。
     以上均不在本片修改范围。
   - 预期见证断言（对两个 feature 分别执行两轮）：退出码为失败（或专用 fixture
     的成功退出码），串口出现 `DRVDEATHDIAG|destroy_failed=1` 与
     `DRVDEATHDIAG|old_alive=1`；**不出现** `DRVTAKEOVER|permit=1`、
     `DRVTAKEOVER|bound=1`、`DRVTAKEOVER|reclaimed=5`、`DRVDEATH|rebind=1`、
     `DRVDEATH|reset=1`、`DRVDEATH|done=1`；且同 BDF 重绑持续 `Error::Again`/旧任务
     存活（无新提交）。在合入并实跑前，此项在报告中保持**缺 QEMU 证据**，不得用
     本文宿主注入替代。

## 未覆盖与限制

- 仅宿主证据：内核 `release_task_with` 用闭合注入模拟两项失效，不读取真实 VT-d
  寄存器；QEMU 硬件级分别延迟 CCMD/IOTLB 缺夹具/缺证据；`binding_released` 单次
  合取观测不得写作两项硬件失效分别读取。
- “失效失败时旧任务存活、销毁返回错误、DMA 登记与 MMIO 保留”在本片为
  `iommu.rs` 状态机宿主测试（保留绑定/域）加 `bootstrap.rs` 提前返回路径的静态核对；
  未在 `bootstrap.rs` 加宿主故障注入（共享文件，仅 lead/owner 可改），也未有该
  失败路径的 QEMU 证据。
- 物理总线在途写排空、真实迟到 DMA 写入、跨 CPU 同时撤销与重绑竞争仍未在 QEMU
  注入；宿主只验证门控/身份/页集合不受新旧页复用。
- 能力/会话/在途 IPC/映射层的定义与证据引用既有 7-D/7-E 报告与 host/QEMU 结果，
  本片未重跑那些 QEMU 命令，也未修改这些层的实现（跨层撤销职责只读核对与契约
  澄清建议）。
- 管理器死亡/部分回收失败后的结算无持久化/移交，`Isolated` 资源仍占用且无查询
  终态；新管理器不得假定旧资源已释放；recovery（R4）确认不改变此缺口。
- Ready 服务可用预算清零分离由 recovery 在共享文件落盘；本片未修改 `lib.rs`/
  `servicemgr`，也未运行其后的 QEMU。
- 组织级独立复核未完成；不勾选 7-D/7-F/7-G/7.1 或任何子轨。

## 阶段/profile 影响

不修改阶段 7 九轨退出条件、勾选、白名单、profile、预算、配额、任何共享代码或
生成文件；不改变 `docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、
`docs/catalog.json` 或 `docs/architecture/catalog.md`（由 lead 登记本报告与重建目录）。
本报告不构成 7.1-R R3 关闭或阶段签署证据。

## 后继关系

补充[三处验收含义裁定](2026-12-27-stage7-contract-alignment.md)、
[7-D 撤销报告内“跨层撤销与设备隔离复测”](2026-12-20-7d-revocation-completion.md)、
[R3/R4/R6 接管报告](2026-12-27-stage7-r3-r4-r6-takeover.md)与
[阶段 7.1 合并完成目标](../../authority/implementation-stages.md#合并后的完成目标)
的 R3 行。重审触发：`release_task`/`DmaInvalidationEvidence`/`GuardSettlement`
语义变化、管理器死亡结算移交或持久化落地、分别延迟 CCMD/IOTLB 的 QEMU 夹具可用、
或出现旧授权复活/未确认回收/提前复用/重复回收/数据错误反例。
