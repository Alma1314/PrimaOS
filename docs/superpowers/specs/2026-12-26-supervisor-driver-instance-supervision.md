---
id: design-supervisor-driver-instance-supervision
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-31
---

# DG-5 / 7-G：监督者与管理器对驱动任务实例的独立监督、重绑与预算

> 2026-12-31 范围说明。下文管理器本地结算限制适用于原配置。另有仅供故障注入的 `driver-manager-loss` 和 `driver-manager-settle` 实验，预先将五个段的 Derive 与 SegDestroy 副本交给独立结算任务。见[权限、死亡时点与未覆盖范围](../reports/2026-12-29-stage7-1-joint-validation.md#管理器死亡与结算移交)。实验未改变本契约既有批准范围。

## 问题与范围

[阶段 7 缺口审查](../reports/2026-12-26-stage7-gap-review.md) 优先场景 1–5 要求：
驱动任务在设备已收到请求、尚未收割完成时死亡，监督者/管理器必须识别死亡并阻止
旧实例继续提交或接收新请求；只有**设备停止**与 **DMA 域失效**两项确认到达后才
允许资源复用与新实例绑定；新实例重新授权与绑定后旧句柄、会话与代次失效，数值
task id 复用不得命中新实例；重复故障在既有重启预算内达到有界停止并审计；跨核
撤销、重绑与恢复重叠时旧操作不得触达已复用资源，无关域持续进展。

本契约扩展 [DG-5 恢复协议](2026-12-04-dg5-recovery-protocol.md)、
[外部监督与管理器重启](2026-12-04-dg5-supervisor-restart.md) 与
[监督者状态机](2026-12-05-dg5-supervisor-state-machine.md) 的管理器/监督者层，
不改变其身份、预算数值或阶段条件。设备侧注入点与内核 DMA 失效完成点由
[驱动任务死亡恢复契约](2026-12-26-driver-task-death-recovery.md) 冻结；
本契约只冻结监督决策与重绑门控。不实现内核启动接线、不做组织级复核、不勾选
7-D/7-G。

## 状态与决定

- **驱动槽位与实例身份** `(slot, instance_epoch, task_cookie)`：
  - `slot` 0..`MAX_DRIVER_SLOTS`（4）由布局选择；管理器 BETA 槽固定为 1。
  - `task_cookie` 为内核 Task cookie（低 32 位 task id，高 32 位 generation），
    **完整 64 位比较**；数值 id 复用（新代次）永不命中旧实例，同 cookie 重绑定
    返回 `DuplicateInstance`。
  - `instance_epoch` 每槽单调；管理器重启造成的外部推进（epoch+1）不消耗也不
    清零驱动预算（`Supervisor::advance_epoch_to`），后续失败从新 epoch 递增。
- **阶段** `Unbound → Running → Quiescing → (Isolated) → AwaitingBind → Running`；
  任一路径进入 `Stopped` 后不再绑定。`Quiescing`/`Isolated` 均拒绝旧实例请求与
  迟到完成，`Isolated` 只表示确认超时且待结算记录继续保留，允许迟到确认完成
  结算。
- **死亡观测**：`observe_cookie(slot, observed: Option<u64>, now_ms)` 以完整
  cookie 比较，`None` 或不同代次即判死；`on_instance_death(slot, epoch, cookie, now)`
  只接受当前 `Running` 绑定的精确 epoch+cookie，迟到通知（旧 epoch/cookie）被忽略。
- **管理器死亡**：`ManagerSupervisor::on_manager_death` 立即调用
  `DriverSupervisor::on_manager_death(now)` 阻止所有旧驱动实例并安排下一 epoch；
  **不**把组销毁当作停止或 DMA 失效确认。`accepts_driver_operation(manager_epoch,
  slot, epoch, cookie)` 要求管理器存活且 epoch 匹配**与**驱动实例匹配。
- **双确认门控**：`confirm_device_stopped(slot, epoch)` 与
  `confirm_dma_invalidated(slot, epoch)` 各自仅对当前退场实例 epoch 生效、重复
  幂等且不重复审计。两项齐备前 `resources_reusable` 为假、`bind_instance` 返回
  `BindNotReady`；齐备后且无预算放弃时产生 `DriverEvent::Bind { epoch: next,
  delay_ms }`。放弃预算时齐备后产生 `Stopped { reason }`。
- **超时隔离**：`poll(slot, now_ms)` 超过确认期限（默认 1000 ms）从 `Quiescing`
  进入 `Isolated` 并只报告一次；资源保留、`pending_settlement` 保留退场 epoch，
  不释放、不绑定；客户端对请求得到 `Unknown`（`DriverRefusal::outcome`）。
- **预算**：复用 `RestartPolicy::defaults()`（5 次、10 ms 起翻倍、上限 1000 ms、
  总期限 10 s），每槽独立且**不扩容**；绑定本身不清零。`on_instance_ready` 只记录
  探针结束（`probe_end`，不调用 `budget.on_success`），在 `driver-death` 探针路径中
  **不表示服务可用**。唯一预算清零点为 `on_service_ready(slot, epoch, cookie,
  client_cookie, now_ms)`：要求 Running 且精确 `(epoch, cookie)`、已 `probe_end`、
  `client_cookie` 非零且不等于实例/worker cookie；首次外部完成记录 `ServiceReady`
  审计并调用 `budget.on_success`，重复调用被拒且无新审计；worker 自读、零 cookie、
  旧 epoch 与重复完成拒绝；审计满 fail-closed 到 `Stopped{AuditFull}`。绑定、死亡
  与管理器死亡清空 `probe_end`/`service_ready`。R4 路径在 `ServiceReadyGate` 转入
  `ServiceReady` 时调用 `on_service_ready`，`driver_r4_finish` 要求
  `supervisor.service_ready(slot)` 并输出 `DRVDEATHR4DIAG|ready_budget=1`；被拒时
  记 `r4_service_ready_refused=1` 且判退。在此之前不得把 `DRVDEATH|done=1` 写作
  服务恢复或预算重置依据。
  `RestartDecision::GiveUp` 原因映射为
  `DriverStopReason::{RestartsExhausted, DeadlineExceeded, EpochExhausted}`；
  放弃后重复死亡/确认/绑定均被拒绝。
- **撤销与重绑重叠**：`begin_revocation(slot, epoch, cookie)` 接受当前退场实例或
  已退休实例的精确身份（运行中当前实例亦可被撤销，撤销在飞时其请求被拒）；撤销
  在飞标记**跨死亡保留**，期间 `bind_instance` 返回 `RevocationPending`（显式
  失败），旧 epoch/cookie 请求与迟到完成始终被拒；`confirm_revocation` 精确匹配
  后清除，才允许绑定。迟到撤销只作用于旧代次，不触碰已绑定新实例。
  跨核目标由 `begin_revocation_targets(slot, epoch, cookie, cpus)` 登记
  `CpuRevocationTargets`（`MAX_DRIVER_CPUS = 4`，target/confirmed mask 与逐 CPU
  ack 计数）；`confirm_revocation_cpu` 拒绝非目标、越界或重复确认；目标 CPU 未
  全部确认前 `confirm_revocation` 返回 `RevocationPending`、`reuse_allowed` 与
  绑定均不放行，最后确认后清除目标集合。旧 epoch 的迟到 CPU 确认返回
  `StaleEpoch` 且不触碰新实例。
- **旧句柄/会话/资源归属**：`accepts_resource(slot, epoch, cookie, resource_epoch)`
  要求完整实例身份且 `resource_epoch == epoch`；跨代资源 token 不命中新绑定。
  会话/句柄在服务层必须携带实例 epoch+cookie 与资源 epoch。
- **无关域进展**：槽位相互独立；槽 A 的死亡、隔离、撤销或重绑不改动槽 B 的
  请求接受与完成计数 `progress(slot)`。
- **有界审计**：`MAX_DRIVER_AUDIT = 64`；每次被接受的状态转移与拒绝各写一条
  `DriverAudit { kind, slot, epoch }`，重复确认不写；审计满后拒绝新转移/绑定
  并返回 `AuditFull`（`DriverOutcome::Failed`），不静默丢弃历史。

## 成功与失败契约

| 调用 | 成功 | 失败/拒绝 |
|---|---|---|
| `bind_instance(slot, epoch, cookie, now)` | 仅 `Unbound` 且 `epoch == next_epoch`，或 `AwaitingBind` 且双确认、无撤销、`epoch == next_epoch`、cookie 非零且不同于当前与退休 cookie | `InvalidSlot`/`StaleEpoch`/`RevocationPending`/`BindNotReady`/`StaleCookie`/`DuplicateInstance`/`Stopped`/`AuditFull` |
| `route_request(slot, epoch, cookie)` | 仅 `Running` 且完整身份匹配且无当前 epoch 撤销在飞 | `Dead`/`Isolated`/`BindNotReady`/`StaleEpoch`/`StaleCookie`/`Stopped`/`Unbound`/`AuditFull` |
| `complete_request(slot, epoch, cookie)` | 仅 `Running` 且完整身份匹配；计数 `progress` | 迟到完成 `Quiescing`/`Isolated`/`StaleEpoch`/`StaleCookie`/`Dead`/`Stopped` |
| `observe_cookie` / `on_instance_death` | 返回 `Quiesce` 或（预算放弃）记录 `Stopped` 原因 | 旧 epoch/cookie 通知忽略（`None`） |

`DriverRefusal::outcome`：`Quiescing`/`Isolated → Unknown`，`BindNotReady → Retry`，
其余拒绝 `→ Failed`；任何拒绝都不报告成功。

## 管理器与监督者接线（feature `driver-death`，默认关闭）

- `prima-user/src/lib.rs` supervision 模块在 `any(test, service-group,
  service-supervisor, driver-death)` 下编译；`DriverSupervisor` 不依赖驱动 crate。
- `user/services/src/servicemgr.rs`（仅 `feature = "driver-death"`）：
  - 创建 BETA（槽 1）后以 `send_target_cookie` 取得完整 cookie，
    `bind_instance(1, 1, cookie, now)` + `on_instance_ready`（当前探针语义）。
  - 收到 `DRIVER_DEATH_ARMED_TAG`（高 16 位 `0xDD01`，校验 sender cookie 等于旧
    cookie）后立即 `on_instance_death(1, 1, cookie, now)` 并 `begin_takeover`；
    以专用名字创建独立 worker 等待旧任务死亡与阶段 1 Prepared，构造
    `DmaInvalidationEvidence` 后经 `confirm_takeover` 双确认得到
    `Bind { epoch: 2 }` 才下发许可；绑定 epoch 2 使用 worker 的新完整 cookie，
    不得使用管理器自身 cookie。Done 后校验读回、执行 `settle_guards`，成功才
    输出 `done=1` 并调用 `on_instance_ready`。
  - 任一步失败或超时：调用 `fail_takeover`/`poll(deadline)` 进入 `Isolated`
    或 `Stopped`，由 `SettlementLedger` 登记归属、占用与剩余槽，保留待结算记录，
    不确认、不释放、不绑定；AwaitingDone 超时对 worker 调用
    `on_instance_death(2, worker_cookie)` 后 `fail_takeover`。
  - BETA 槽注册仅接受已绑定代次 cookie；`driver-death` 下不再向 BETA 槽转发旧
    实例请求，并在处理 ARMED 后放行 `alpha_forwarded` 等待（BETA 探针在握手前
    自毁，不发送注册/done）。
  - 隔离资源与结算进度当前仅在管理器本地内存；管理器死亡不会自动移交给新
    管理器，也不触发自动续做，新管理器不得假定旧资源已释放（详见
    [驱动任务死亡恢复契约](2026-12-26-driver-task-death-recovery.md)“隔离资源与
    结算责任”）。
- `user/services/src/supervisor.rs`：不新增消息或状态；`SupervisorLoop` 驱动
  `ManagerSupervisor::on_manager_death` 时自动阻止旧驱动操作，组销毁后仍需显式
  双确认才允许重绑（host 测试覆盖）。
- 默认镜像（`driver-death` 关闭）不编译上述分支，既有启动事件与句柄逐字节不变。

## 验证与反例

- host：`prima-user` `--features driver-death` 93 项（supervision 33，
  `driver_recovery` 25，含 2/4 核撤销目标、重绑与重复死亡预算矩阵、失败续做与
  隔离终态、worker 激活门控）；`DriverSupervisor` 数值 id 复用（同 id 新代次）
  不命中新实例、旧资源 epoch 不命中、审计满 fail-closed。
- host：`prima-runtime` `Supervisor::advance_epoch_to` 保持预算且单调、耗尽
  fail-closed。
- QEMU（lead 串行）：`cargo run -q -p xtask --features driver-death --
  test-driver-death` 两轮稳定校验 9 条 `DRVDEATH|` 与 4 条 `DRVTAKEOVER|` 严格
  顺序。新实例判据为 `(epoch=2, worker 新完整 cookie)` + 双确认；DID 槽位可在
  确认后复用，不断言 DID 数值不同。真实 2/4 vCPU QEMU 并发矩阵、动态应用同镜像
  QEMU 续行、物理在途写排空与多驱动并发未由本主机状态机单独证明。

## 兼容偏差与后继

1. host 状态机由调用方线性化（内核对象锁串行假设）；不声称 SMP 机器证据，
   跨核并发重叠只给出显式拒绝/Unknown 结局。
2. `accepts_resource` 只覆盖监督层 epoch 门控；完整句柄/会话撤销仍由服务层
   （DG-2）与内核对象完成点承担。
3. 超时隔离不自动销毁资源，也不在无确认时停止预算之外的重试；资源释放依赖
   后续确认或显式降级，符合“保留隔离资源与待结算记录”。
4. `driver-death` 接管后新实例是管理器创建的独立 worker 任务（新完整 cookie），
   不是管理器自身；BETA 名字不再转发到设备路径，恢复后的客户端请求路由与同镜像
   动态应用续行需单独机器证据。
5. 不勾选 7-D/7-G；组织级独立复核未做。
