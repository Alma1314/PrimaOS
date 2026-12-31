---
id: design-driver-task-death-recovery
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-31
---

# 7-G / 7-F：驱动任务在途 I/O 死亡、安全停止与迟到完成拒绝契约

> 2026-12-31 范围说明。下文管理器本地结算限制适用于原配置。另有仅供故障注入的 `driver-manager-loss` 和 `driver-manager-settle` 实验，预先将五个段的 Derive 与 SegDestroy 副本交给独立结算任务。见[权限、死亡时点与未覆盖范围](../reports/2026-12-29-stage7-1-joint-validation.md#管理器死亡与结算移交)。实验未改变本契约既有批准范围。

## 范围与基线

本文件冻结[阶段 7 九轨缺口审查](../reports/2026-12-26-stage7-gap-review.md)「优先联合
验收场景」第一行的注入点、身份记录、通过判据与必须拒绝的结果：

> 设备已收到请求，驱动尚未收割完成时终止任务 → 监督者识别死亡，阻止旧实例继续
> 提交，确认设备停止与映射失效后再复用资源；必须拒绝：未确认停止就释放 DMA 页，
> 或迟到完成命中新请求。

上位契约：[DG-5 恢复协议](2026-12-04-dg5-recovery-protocol.md)（身份、实例代次、
`Unknown` 出口与重启预算）、[7-F 设备与持久化契约](2026-12-22-stage7-7f-device-persistence.md)
（IOMMU 域、`dev_dma_register/unregister`、任务销毁清理与设备复位确认）、
[DG-7-2 IRQ/DMA 契约](2026-12-05-dg7-irq-dma-contract.md) 与
[DRV-3 矩阵契约](2026-12-05-drv3-matrix-contract.md)。本片只覆盖单个驱动任务在
真实 QEMU q35 + intel-iommu + virtio-blk 路径上的死亡与接管机制，**不**修改既有
重启预算、撤销/白名单或配额限额，不勾选 7-F/7-G，也不替代组织级独立复核。

非目标：内核侧驱动恢复策略（内核只提供已交付的任务销毁、IOMMU 释放与 DMA 登记
机制）；跨核并发撤销矩阵；多个驱动同时死亡；设备热拔插；非 Virtio 实机；物理
IOMMU 硬件。监督者纯策略见 `prima-user::supervision::DriverSupervisor`
（supervisor-takeover 轨道，本片复用其 `DriverEvent::{Quiesce,Bind,Isolated,Stopped}`
与双确认门控，不新增预算）。

## 注入点与身份记录（冻结）

- **注入点 `after_submit_before_harvest`**：驱动已把块请求链写入 avail 环并 `notify`
  设备（设备已收到请求），但尚未轮询 used 完成、状态字节仍为 `0xff` 时终止驱动
  任务。设备提交与收割必须分成两个可观察步骤；禁止把「已提交未收割」算成功或
  自动重发。
- **驱动实例身份** `DriverInstance`：
  - `instance_epoch: u32`：管理器单调发布；首次 1，重绑 2，不复用旧值；
  - `task: TaskIdentity { task_id, generation }`，`cookie = task_id | generation<<32`，
    与内核 `TASK_INFO` cookie 同构；数值 id 复用但代次不同是不同实例；
  - `bdf: u16`（默认 `0x20` = 00:04.0）与 `domain_id: u16`（内核 IOMMU DID）；
  - `quota_domain: u64` 与 `audit_seq: u64`（配额归属与审计序号）。
- **请求身份** `RequestIdentity { instance_cookie, queue_generation, head }`：完成只
  按当前实例 cookie、当前队列代次与当前在途头描述符匹配；`queue_generation` 由
  `VirtQueue::reset` 递增。`InFlightRequest` 附带 `op/block/request_seq/quota_lease`。
- **测试控制载荷（仅 `driver-death` 构建）**：BETA 在注入点后向管理器发送本地
  tag `DRIVER_DEATH_ARMED_TAG = 0xDD01_0000_0000_0000`，`bits 0..16 = head`、
  `bits 16..32 = old_did`；常量定义在 `prima-user/src/driver_recovery.rs`，
  **不加入** `prima-runtime/src/protocol.rs`，默认镜像与既有冻结事件逐字节不变。

## 完成点与复用门控（必须拒绝）

- **内核完成点**：任务销毁（自毁或外部销毁）都经
  `release_device_state → iommu::release_task`。只有上下文表项清空且 `CCMD`/`IOTLB`
  全局失效**分别回报完成**后才释放 BDF 绑定、域页表与 DMA 登记；失效超时则保留
  资源并让销毁返回错误，新 `dev_iommu_bind` 返回 `EAGAIN`（`AlreadyBound`）。
  因此「旧绑定可以重新绑定」是映射失效已确认的必要证据；超时期间必须保留隔离
  资源，不得释放、不得绑定新实例。
- **用户态 DMA 失效证据**：`DmaInvalidationEvidence { old_instance_dead,
  binding_released, pending_observed, context: FlushOutcome, iotlb: FlushOutcome }`
  使用 `FlushOutcome::{Pending, Completed, Failed}` 分别记录上下文表项清空与
  IOTLB 全局失效回报。`context_flushed()` 要求 `old_instance_dead &&
  binding_released && context == Completed`，`iotlb_flushed()` 同理要求
  `iotlb == Completed`，`both_flushed()` 为两者合取；`confirm_takeover` 只接受
  `both_flushed()`。真实内核只向用户态提供“旧任务已消失且新任务同 BDF
  `dev_iommu_bind` 成功（旧绑定已释放）”这一合取观测：`released(pending_observed)`
  据此把两项设为 `Completed`，依赖内核 `release_task` 仅在 CCMD 与 IOTLB 失效
  分别回报完成后才清除绑定；`flush_incomplete(context, iotlb, pending_observed)`
  用于 host 上分别延迟/失败一项的注入，不代表硬件分别读取。`pending_observed` 只
  记录重试期间是否出现过 `Error::Again`，不得作为成功前提或单独失败判据。分别
  延迟 CCMD 或 IOTLB 的 QEMU 故障注入仍待可用夹具；在此之前不得把单次
  `binding_released` 观测写作两项硬件失效分别被读取的证据。
- **失效失败**：内核 `release_device_state` 返回错误时旧任务保持存活、DMA 登记与
  MMIO 不移除；管理器不得生成终止/许可，且必须保持旧资源隔离。阶段 1 的
  `dev_iommu_bind`/停止读回发生在监督许可之前，但不进行特性协商、DMA 页分配、
  队列编程或设备请求；监督 `bind_instance`、ACTIVATE 与设备激活只在双确认与
  许可后发生。
- **设备停止确认**：复位必须写 `device_status = 0` 并在有界轮询内读回 0
  （`dma::stop`，10,000 次）；`Device::reset_confirmed()` 只在既有初始化复位读回
  0 或显式 `stop` 成功确认后为真；`stop_confirm`/`stop_readback` 保留实际读回字节
  供阶段 1 与 Done 校验。未确认前 `Drop`/关闭不释放 DMA 页，由任务退出路径保留。
- **Ready 定义**：本契约中的 `DRVDEATH|done=1` / `on_instance_ready` 仅表示单次
  探针的接管、读回、关闭与旧段结算全部成功；设备此时已关闭、端点未注册、进程随后
  退出，**不表示服务可用**。外部客户端在 Ready 后经新实例完成请求的证据、以及据此
  重置连续失败计数的条件，属 7-G 服务可用性验收，不在本探针见证范围内。
  `on_instance_ready` 只记录探针结束（`probe_end`），不调用 `budget.on_success`；
  唯一预算清零点是 `on_service_ready(slot, epoch, cookie, client_cookie, now_ms)`：
  要求当前 Running 实例精确身份且已 `probe_end`、`client_cookie` 非零且不等于实例/
  worker cookie，首次外部完成记录 `ServiceReady` 审计并调用 `budget.on_success`；
  worker 自读、零 cookie、旧实例与重复完成均拒绝且不产生新审计，审计满 fail-closed
  到 `Stopped{AuditFull}`。绑定、死亡与管理器死亡清空 `probe_end`/`service_ready`。
  报告不得把 `done=1` 写作服务恢复或预算重置依据。
- **复用门控** `ReuseGate`：旧实例提交永远被拒（`RejectOldInstance`）；新实例只有
  在 `reset_confirmed && dma_invalidated` 均成立、epoch 严格递增、完整 cookie 不
  等于旧实例时才可绑定并接受提交（`bind_new`）；失败变体为
  `StopUnconfirmed`/`StaleEpoch`/`DuplicateInstance`/`InvalidCookie`。
- **迟到完成判定** `CompletionGate::observe`：旧实例 cookie → `RejectStaleGeneration`；
  旧队列代次 → `RejectStaleQueueGeneration`；未知头 → `RejectUnknownHead`；重复 →
  `RejectDuplicate`；仅当前实例、当前代次、当前在途头 → `Accept`。迟到完成不得
  消耗新请求或把旧结果返回给新客户端。
- **旧代次回复**：块服务按完整发送者 cookie（含 generation）与 `seq == 当前+1`
  校验；同 task id 旧代次 → `RejectStaleGeneration`，跳号/重放 →
  `RejectStaleSequence`，不推进序号、不触碰新请求。
- **新实例身份**：DID 槽位可在失效确认后复用，故**不得**以「DID 不同」作为新
  实例判据；身份判据是 `(epoch, 完整 cookie)` 与内核已完成释放的证据。接管由
  管理器以专用名字创建的独立 worker 任务执行（新完整 cookie，区别于旧实例与
  管理器）；管理器自身 cookie 不得作为新实例绑定。`worker_activation_decision`
  仅在固定存活管理器完整 cookie + epoch 2 时允许激活；任务槽复用、旧会话或错误
  epoch 被拒并保留设备隔离。worker 只持 `Derive | SegMapR | SegMapW` 用于双向
  DMA 隔离登记，旧段 `SegDestroy` 归管理器。
- **重启预算**：沿用 `DriverSupervisor` 的 5 次/10 ms 起/1 s 上限/10 s 期限与
  epoch 耗尽 fail-closed；本片不新增或放宽预算。确认超时进入 `Isolated` 保留资源
  与待结算记录，由调用方有界审计。`confirm_takeover` 要求双项目分别完成并幂等；
  `fail_takeover` 在 `Quiescing` 进入 `Isolated`、在 `AwaitingBind` 进入
  `Stopped`。
- **隔离资源与结算责任**：五个旧 DMA Segment 的派生能力由旧驱动移交给管理器，
  仅管理器持 `SegDestroy`；管理器以 `GuardSettlement` 记录 `(1 次注销, 5 次段
  销毁, 5 次能力 drop)` 进度，仅在 Done 校验通过后结算，部分失败保留进度且重复
  步骤不重放。`settle_guards` 在 `SETTLEMENT_RETRY_LIMIT = 3` 内有界自动续做，
  耗尽或 Done 未通过时由 `SettlementLedger`/`isolate_settlement` 登记 `Isolated`
  终态、归属（管理器或管理器+worker cookie）、占用与剩余槽，输出诊断，不输出
  成功见证。隔离期间资源属于“占用/待结算”，不得计为已释放。当前进度仅在管理器
  本地内存；管理器死亡不会把记录或旧 cap 移交给新管理器，也不触发自动续做，
  新管理器不得假定旧资源已释放；持久化/移交/可查询终态落地前不得宣称可结算或
  可查询。失败路径不得输出成功，须在有限时间内以明确失败结束。

## 盘侧容量边界（不得混淆、不得放宽）

三条上限互相独立，结局与错误码必须分列：

| 边界 | 生产值 | 触发条件 | 错误/类别 |
|---|---|---|---|
| 每域请求额度 | `SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS = 4096`（字节 16 MiB） | 同域在途请求数达限 | `IoQuotaError::DomainExhausted{DiskRequests}`，类别 1 |
| 账本租约槽 | `MAX_IO_LEASES = 64` | 同域在途达 64 | `IoQuotaError::LeaseTableFull`，类别 4 |
| 设备队列 | 128 描述符；每块请求 3 描述符（读/写），flush 2 | 无连续空闲链 | `Error::Again` 且 `Device::queue_full()`，类别 6 |
| 全局额度 | `GLOBAL_REQUESTS = 16384` | 多域合计达限 | `GlobalExhausted`，类别 2，随后 `FailStopped` 类别 3 |

冻结结论：生产限额下 `64 < 4096 < 16384`，且 64 个在途请求最多占 64 × 4112 B，
远小于 16 MiB 域字节上限（无视 64 槽时每域字节上限也到第 4081 笔才触发，仍晚于
租约槽），所以**单账本首先耗尽的是 64 个租约槽**，`DomainExhausted` 在生产值下
不可由准入路径直接观察；只有 `disk-test` 的同步夹具把每域限额调为 1 时才可观察
域额度拒绝。同步单客户端在途请求至多 1，设备队列（128 槽至少容纳 42 条块请求链）
不会被该路径填满；队列耗尽由 host 状态机测试与分类函数证明，不改变设备队列
大小或配额限额。`driver-death` 构建把类别码写到本地控制页 `ctl+28`
（0 受理/1 域额度/2 全局额度/3 fail-stop/4 租约槽满/5 域表满/6 队满/7 轮询超时/
8 设备错误/9 非法输入），**不**改既有 `ctl+20` 失败位与 `ctl+24` 容量。无需新增
协议常量。

## 特性门控、见证与跨层影响

- **feature `driver-death`**（prima-user `["dep:prima-drivers"]` → prima-services →
  xtask，默认关闭）。默认构建不编译探针，既有 `test-storage`/`test-iommu`/
  `test-boot-disk`/`test-virtio-net` 见证逐字节不变。
- **BETA 探针** `prima_user::driver_recovery::run`（`beta.rs` 握手前、类似既有
  probe）：`Device::open_bound(0x20)` → `Device::arm_read(block=1)`（提交+notify，
  不轮询，状态 `0xff`）→ 输出稳定行 → 管理器 ARMED 消息 → `task_destroy(self_cap)`
  自毁（内核必走 `release_device_state`，旧驱动没有机会执行清理）。
- **独立接管 worker 协议**：管理器等待旧任务死亡期间先调用 `begin_takeover`，
  再以专用名字 `TAKEOVER_WORKER_NAME` 创建独立 worker；worker 以新完整 cookie
  完成阶段 1 的 `open_bound_quiesced`、复位读回与隔离诱饵登记后发送 `Prepared`；
  管理器核对旧任务死亡、五点隔离页与发送者身份，把真实内核释放观测
  （`DmaInvalidationEvidence::released`，两项 `Completed`）送入证据；host 故障
  注入可用 `flush_incomplete` 分别延迟/失败 `context`/`iotlb`，
  经 `confirm_takeover` 双确认与监督许可后才发送 `ACTIVATE`；worker 按
  `worker_activation_decision` 只接受固定存活管理器完整 cookie + epoch 2 的激活，
  在 `activate_with_guards` 中建新队列、读回已知块，再 `close_takeover_guards`
  注销并 drop 五段隔离登记，最后发送 `Done`。管理器在 Done 后核对读回并执行
  `settle_guards`，成功才输出 `done=1` 并调用 `on_instance_ready`。失败转换、
  隔离终态与归属见上文“隔离资源与结算责任”。
- **稳定见证（两轮逐字节一致，严格按序）**：`DRVDEATH|` 九条
  `probe=1`、`bind=1`、`armed=1`、`died=1`、`rebind=1`、`reset=1`、`read=1`、
  `late=1`、`done=1`，插入四条 `DRVTAKEOVER|`：`spawn=1`（died 后）、
  `permit=1`（reset 后）、`bound=1`（permit 后）、`reclaimed=5`（late 后、done 前）。
  did/cookie/epoch/head/qgen/重试次数/审计序列只进 `DRVDEATHDIAG|`；隔离与结算
  诊断进 `DRVTAKEOVERDIAG|`。xtask 命令 `test-driver-death`（q35 + intel-iommu +
  blk0 `addr=04.0,iommu_platform=on`，两轮，校验退出码与 13 行严格顺序）。
- **代码落点**：`prima-user/src/driver_recovery.rs`、
  `user/drivers/src/block.rs`（`arm_read`/`reset_confirmed`/`queue_full`/
  `queue_generation`/`PendingRead`/`close_takeover_guards`）、
  `user/services/src/beta.rs`、`user/services/src/servicemgr.rs`、
  `prima-user/src/lib.rs` 模块与监督状态机、Cargo feature 与 `xtask` 命令。
  内核与协议文件不改；默认镜像与既有冻结事件不变。

## 验证与反例

- host（当前证据见 [R3/R4/R6 整改报告](../reports/2026-12-27-stage7-r3-r4-r6-takeover.md)）：
  `prima-user --features driver-death` 93 项通过（含 R3 失败路径/结算续做、
  R4 动态应用 host 模型、R6 2/4 核撤销与预算矩阵），`prima-drivers` 带/不带
  feature 分别 7/6 项通过；这些是宿主状态机与隔离副本证据，不替代 QEMU。
- QEMU `test-driver-death`：由 lead 串行在干净候选执行并登记两轮结果；本契约
  不把计划中的主机测试或未运行的 QEMU 运行标 PASS。
- 必须拒绝的反例（host 已覆盖判定）：未确认停止/DMA 时绑定新实例；旧实例继续
  提交；旧 cookie/旧代次/未知头/重复完成命中新请求；旧队列代次完成；未确认
  失效前释放或重绑。QEMU 的硬件迟到完成辨别依赖 IOMMU 失效确认与新页模式校验，
  不依赖设备报告的软件代次。

## 兼容偏差、限制与后继

- Virtio used 元素不含软件票据/代次；真实总线在途写排空与跨 CPU 同时撤销重绑
  不在本片，沿用 7-F/7-D 限制。
- 孤立副本验证时共享工作树含其他轨道未提交改动；合入后须以干净候选复跑。
- 未做组织级独立复核；不更新阶段跟踪勾选；不改变 7-C/7-D/7-G 白名单或 profile。
- 若出现旧权限复活、未确认释放、迟到完成命中新请求或无关域停滞，立即重审本契约
  与对应子轨并保留前次失败。
