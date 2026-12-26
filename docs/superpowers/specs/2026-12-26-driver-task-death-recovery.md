---
id: design-driver-task-death-recovery
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-26
---

# 7-G / 7-F：驱动任务在途 I/O 死亡、安全停止与迟到完成拒绝契约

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
- **设备停止确认**：复位必须写 `device_status = 0` 并在有界轮询内读回 0
  （`dma::stop`，10,000 次）；`Device::reset_confirmed()` 只在既有初始化复位读回
  0 或显式 `stop` 成功确认后为真。未确认前 `Drop`/关闭不释放 DMA 页，由任务退出
  路径保留。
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
  实例判据；身份判据是 `(epoch, 完整 cookie)` 与内核已完成释放的证据。QEMU 场景
  中接管方为管理器自身（boot 服务映像任务，具有 `device_authority`），避免额外
  Task id 预算与镜像接线；管理器以 epoch 2 + 自身 cookie 绑定。
- **重启预算**：沿用 `DriverSupervisor` 的 5 次/10 ms 起/1 s 上限/10 s 期限与
  epoch 耗尽 fail-closed；本片不新增或放宽预算。确认超时进入 `Isolated` 保留资源
  与待结算记录，由调用方有界审计。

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
- **接管 helper** `driver_recovery::takeover(runtime, old_id, old_cookie, old_head,
  old_domain_id) -> Option<TakeoverResult>`：有界等待旧 cookie 不再存活；循环
  `Device::open_bound` 遇 `Error::Again`（旧失效未确认/销毁在途）即保留重试；成功
  即旧绑定已释放且复位已读回 0；读取块 0 全页已知模式；构造 `CompletionGate`
  判定旧代次完成被拒；关闭设备。`TakeoverResult` 给出 `proof`/`reuse_gate`/
  `late_verdict`/`reused_read_ok`/`closed` 与动态诊断量。
- **稳定见证（`DRVDEATH|`，两轮逐字节一致，严格按序）**：
  `probe=1`、`bind=1`、`armed=1`、`died=1`、`rebind=1`、`reset=1`、`read=1`、
  `late=1`、`done=1`。did/cookie/epoch/head/qgen/重试次数/审计序列只进
  `DRVDEATHDIAG|`。xtask 命令 `test-driver-death`（q35 + intel-iommu + blk0
  `addr=04.0,iommu_platform=on`，两轮，校验退出码与上述 9 行）。
- **代码落点**：`prima-user/src/driver_recovery.rs`（新）、`prima-user/src/disk_service.rs`、
  `user/drivers/src/block.rs`（`arm_read`/`reset_confirmed`/`queue_full`/
  `queue_generation`/`PendingRead`）、`user/services/src/beta.rs`；
  `prima-user/src/lib.rs` 模块声明、Cargo feature 与 `xtask` 命令由 lead/
  supervisor-takeover 在各自 owned 文件合入。内核与协议文件不改。

## 验证与反例

- host（本片实跑，隔离副本）：`driver_recovery` 8 项（身份/注入、旧代次回复、
  复用门、迟到完成、生产 64 槽先耗尽、夹具域额度、全局 fail-stop、设备队列 vs
  超时）与 `disk_service` 旧代次/重放拒绝 1 项；`prima-drivers` 3 项。
- QEMU `test-driver-death`：由 lead 串行执行；本片不把计划中的 QEMU 运行标 PASS。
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
