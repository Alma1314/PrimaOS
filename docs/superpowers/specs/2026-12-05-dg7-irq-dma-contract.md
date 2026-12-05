---
id: design-dg7-irq-dma-contract
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-05
---

# DG-7-2：IRQ 与 DMA 归属契约（DRV-0 平台）

## 范围

[DG-7-0 设备契约](2026-12-04-dg7-device-contract.md) 的 IRQ/DMA 部分在
[DRV-0 冻结平台](2026-12-04-drv0-platform.md)（pc-i440fx、无 IOMMU、8259 线、
virtio）上的具体化。冻结中断所有权/通知/风暴预算与 DMA 缓冲归属/无 IOMMU 策略；
不实现具体 virtio 协议（DG-7-3）、不实现 MSI/MSI-X 或 IOMMU，不勾选 7-F。

## 现状审计

| 项 | 现有实现 | 缺口 |
|---|---|---|
| IRQ 所有权 | `dev_irq_create(line)` 拒绝重复线（`EEXIST`），设备对象与异常源成对铸造；`dev_irq_mask` 掩码/解除 | 共享线协议、MSI/MSI-X |
| IRQ 通知 | `irq.rs` 一次性屏蔽、合并 pending、`exc_raise` 投递；解除掩码时重投 pending | 风暴预算与超限报告 |
| IRQ 唤醒 | 异常邮箱/直接唤醒路径已有 boot 见证 | 未覆盖设备风暴与错误完成 |
| DMA | 无 | 缓冲登记、连续分配、方向/epoch、静默回收 |

## IRQ

- **单一所有者**：一条物理线同一时刻只绑定一个 `Device(InterruptLine)` 与一个
  异常源；第二次创建返回 `EEXIST`。所有权随设备 Capability 转移；`dev_destroy`
  释放线，旧 Capability 按对象代次失效，重新绑定发布新对象代次。
- **通知不丢失**：硬件入口先屏蔽该线并置合并 pending 位，再完成 EOI 与邮箱投递；
  邮箱暂时不可接收时保留 pending，解除掩码时重投。同线重复中断合并，不重复唤醒。
- **顺序**：屏蔽 → 设备级确认/服务 → 解除掩码；内核在 dispatch 内完成 PIC EOI，
  驱动不得依赖未完成的 EOI。
- **风暴预算（2d）**：每线在固定时间窗内的投递次数上限；超限时保持屏蔽、记录
  审计并向所有者报告 `storm` 状态，恢复须显式 `dev_irq_mask(false)`。预算只约束
  唤醒率，不改变单次投递语义。
- **未冻结**：共享线、MSI/MSI-X、级别/边沿差异的具体接线留给 DRV-1/2；本契约
  首片只保证独占线。

## DMA（无 IOMMU）

DRV-0 平台无 IOMMU。**不宣称 DMA 隔离**：设备看到的是真实 guest physical 地址，
能访问内核未屏蔽的全部物理内存。缓冲登记只保证内核侧归属、独占与生命周期。

- **缓冲身份**：`DmaBuffer = (id, generation, owner_space, pages, phys, direction,
  epoch)`；`direction ∈ {ToDevice, FromDevice, Both}`，创建时固定，不允许静默改向。
- **物理连续**：缓冲必须是物理连续页。2b 的登记入口接受**调用者已创建的
  Segment 区段**，逐帧校验物理连续；不连续返回 `EINVAL`。专用连续 run 分配器
  留到驱动需要多页缓冲时引入；**不在启动期预留池**（避免平移 boot 帧序列与冻结
  事件）。
- **地址**：登记返回 guest physical 基址、页数与登记代次；缓冲由调用者用既有
  `memseg_map` 映射到自己的页对齐 VA。数值相同的物理地址不建立授权，只有登记
  记录与 Capability 生效。
- **独占**：同一 Segment 每个属主只允许一条登记（重复即 `EAGAIN`）；登记存活时
  `memseg_destroy` 返回忙碌，须先解除登记。未释放前不得复用地址。
- **方向**：设备只应按登记方向访问；内核不做逐访问拦截，方向是驱动与设备的协议
  义务，越向访问由驱动审计/设备行为暴露。
- **生命周期**：停止设备 → 屏蔽并确认 IRQ → 等待或取消在途 DMA → 确认设备静默 →
  解除映射 → 释放缓冲。驱动崩溃后由监督者/资源服务按 epoch 回收；**静默未确认
  前不得释放**。2b 只提供登记/释放原语，设备侧静默门在 2c 设备绑定时收紧。
- **任务退出**：内核删除该 Task 的缓冲登记与 vspace 映射；Segment 的帧回收仍按
  既有显式 `memseg_destroy` 生命周期，2b 不移交该模型。不改变“静默前不得复用
  物理内存”的驱动义务。

## 注入与验收矩阵

| 注入 | 层 | 观察 | 切片 |
|---|---|---|---|
| 重复创建同一 IRQ 线 | host | `EEXIST`；首次绑定不变 | 现状 |
| 销毁后重绑 | host | 旧 cap 失效、新对象代次 | 现状 |
| 风暴/超预算 | host + QEMU | 保持屏蔽、有界、报告、可显式恢复 | 2d |
| 非连续区段登记 | host | `EINVAL`，无登记记录 | 2b |
| 重复登记 / 登记存活时销毁 Segment | host | `EAGAIN`/忙碌 | 2b |
| 非 boot 映像任务登记 | host | `EACCES` | 2b |
| 登记后映射写读 | QEMU | 物理地址页对齐、写读回环；解除登记后可销毁 | 2b |
| 非静默复用物理内存 | QEMU | 拒绝/审计（2c 设备绑定后） | 2c |

## 实现切片

| 切片 | 交付 | 依赖 |
|---|---|---|
| 2a 本契约 | IRQ 语义、DMA 无 IOMMU 策略、连续分配与静默义务 | DG-7-0、DRV-0 |
| 2b DMA 缓冲登记（已交付） | `SYS_DEV_DMA_REGISTER/UNREGISTER`（97/98）、已存在 Segment 区段的物理连续校验、方向/epoch、独占、任务退出清理、host + QEMU | 2a |
| 2c virtio-rng 队列见证（已交付） | 单页 desc/avail/used/data 缓冲、只接受 `VIRTIO_F_VERSION_1`、notify、有界轮询 used、16 字节随机量；复位后按登记顺序释放 | 2b |
| 2d IRQ 风暴预算（已交付） | 每线 1 tick/256 次窗口、超限保持屏蔽并丢弃唤醒、storm 锁存与 `dev_irq_status`、解除掩码清除锁存并审计 | 2a |
| 2e 报告 | 命令、结果、无 IOMMU/无 MSI 限制 | 2b–2d |

## 非目标与未决

- 不实现 IOMMU、MSI/MSI-X、共享 IRQ、桥后总线；q35+intel-iommu 候选另测。
- 不主张设备只能访问登记的缓冲；无 IOMMU 的限制必须随驱动一起登记。
- 队列所有权、内存顺序与背压细节留给 DG-7-3；本契约只给出 DMA 缓冲的归属边界。
