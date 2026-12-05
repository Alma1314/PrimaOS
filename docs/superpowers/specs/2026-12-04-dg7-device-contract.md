---
id: design-dg7-device-contract
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-04
---

# DG-7-0：设备公共契约

## 范围

[DG-7](../plans/2026-12-01-design-gap-closure.md) 的中立设备契约：平台、设备/IOMMU、
PCI/BAR 授权、MMIO/IRQ、DMA 归属、队列所有权与内存顺序、背压、重置与错误。上位为
[用户态驱动补齐计划](../plans/2026-12-01-user-drivers-roadmap.md) 的 DRV-0–4 与
[阶段 7 范围](2026-10-31-stage7-scope-decisions.md) S7-F.1。

本文件冻结与设备型号无关的**授权与所有权语义**。具体 QEMU 版本、machine、PCI 拓扑、
IOMMU 模式、设备 ID、transport、IRQ 模式、队列深度与磁盘缓存模式由 DRV-0 固定；
本文不替代 DRV-0 输入，不分配新 syscall/ABI，不实现驱动，不勾选 7-F。
virtio-blk/net/rng/gpu/input 的协议子集仍由 DRV-1–7 各自冻结。

## 现状审计

| 项 | 现有实现 | 缺口 |
|---|---|---|
| 设备能力 | `Device(IOPortRange)` 与 COM1 端口的受控访问、范围拒绝与故障隔离 | 无通用 PCI、MMIO、IRQ、DMA 或 IOMMU 授权 |
| 设备发现 | ACPI/MADT 只读探测；无 PCI 枚举 | 设备与 BAR 未登记为可授权资源 |
| 中断 | 8259/PIT、LAPIC/AP/IPI；无 MSI | 设备 IRQ 的归属、通知与丢失防护未定义 |
| DMA | 无 | 缓冲归属、IOMMU 域、静默与回收顺序未定义 |
| 设备恢复 | 服务/驱动崩溃按进程故障；DG-5 未接线 | 重置、队列代次、旧授权不复活未实现 |
| 平台输入 | DRV-0 未冻结 | 型号/拓扑/IOMMU 仍待固定，不能外推 |

## 授权与所有权

- **设备实例身份** `DeviceInstance = (device_id, instance_epoch)`：重置/重新绑定发布
  新 epoch；旧 epoch 的 MMIO 映射、IRQ 绑定、队列与 DMA 域全部失效，不按数值命中。
- **一个设备同一时刻只有一个驱动所有者**；共享设备必须有显式协议与共同服务，不能
  由两个域各自映射同一 BAR 后“约定不冲突”。
- 设备访问不是授权凭据：BAR/MMIO/IRQ/DMA 资源由内核或授权服务登记后，以
  Capability/Segment 授予；数值相同不建立授权。
- 内核不识别 virtio 或具体型号；型号策略、协议解析与错误码留在用户态驱动。
- 驱动退出/崩溃时，先停止设备并确认 DMA 静默，再回收映射、IRQ 与缓冲；审计记录
  回收完成点。

## PCI 与 BAR

- PCI 配置空间读取/写入必须经授权入口；未授权路径不能直接访问配置端口或 MMIO。
- 枚举登记的 BAR 记录基址、长度、类型（MMIO/IO）与可预取属性；映射只能覆盖声明的
  窗口，越界访问必须被拒绝而非“映射大页凑合”。
- I/O 端口与 MMIO 分别授权；I/O 端口范围按 DRV-0 的平台决定，不能从 PCI 能力表
  推断出额外权限。
- BAR 重新映射/尺寸变更需重新授权；旧映射按 epoch 失效。

## MMIO 与 IRQ

- MMIO 映射带读写/执行语义与宽度约束；设备寄存器按协议要求的宽度与顺序访问，
  软件不得依赖缓存、合并或宽松内存序。
- 访问非法 MMIO（未映射、越界、权限不符）必须确定拒绝或触发受控故障；不得静默
  读写相邻资源。
- 设备 IRQ 绑定到单一所有者；中断通知不得丢失唤醒，屏蔽/解除与队列状态变更须
  形成可观察顺序。
- 级别触发与 MSI/MSI-X 的差异由 DRV-1/2 冻结；共享 IRQ 只在显式协议下允许，
  且各所有者独立确认。
- 中断风暴/错误完成计入预算；超限时停止设备并报告，不能无限占用 CPU。

## DMA 与 IOMMU

- DMA 只能访问已登记并固定方向的缓冲；缓冲记录所有者、长度、方向与 epoch。
- 有 IOMMU 时，每个驱动域使用独立地址空间；设备只能命中该域已映射的缓冲。
- 无 IOMMU 时，必须使用弹跳缓冲/受控分配或把“设备可访问全部物理内存”作为显式
  限制登记；不得声称隔离。
- **回收顺序**：停止设备 → 屏蔽/确认 IRQ → 等待或取消在途 DMA → 确认设备静默 →
  解除 IOMMU 映射 → 释放缓冲。任何一步失败都不能复用该内存。
- 驱动崩溃后不得直接复用其 DMA 缓冲；监督者/资源服务按 epoch 回收并记录。

## 队列所有权、内存顺序与背压

- 生产者/消费者索引的所有权在初始化时冻结；一侧不得写对方的索引或描述符。
- 描述符边界、环回、重复与非法完成必须校验；队列代次/epoch 在重置后递增，旧代次
  完成不得被接受。
- 发布新描述符/尾指针使用 release 语义，读取使用 acquire；完成路径先读状态/长度，
  再释放描述符。不得依赖编译器或 CPU 的隐式顺序。
- 队列满返回确定错误（或明确背压信号），不得覆盖未消费项；等待唤醒不得丢失。
- 先完成后等待、循环描述符、越界描述符与错误完成必须有反例。

## 重置、错误与恢复

- 重置使队列、在途请求与旧 epoch 绑定全部失效；重置完成后重新协商并发布新 epoch。
- 设备错误、超时与非法完成返回确定状态；驱动不得用静默重试掩盖。
- 恢复只在设备已安全停止、DMA 静默、旧授权回收后进行；DG-5 的透明恢复仅覆盖
  已冻结操作，设备恢复矩阵由 DRV-8 单独验收。
- 停止设备并确认 DMA 静默之前，不得清除映射或释放缓冲；该义务不因完整透明恢复
  后置而豁免。

## 注入与验收矩阵

| 注入 | 层 | 观察 | 切片 |
|---|---|---|---|
| 非法 MMIO/端口/BAR 越界 | host + QEMU | 拒绝或受控故障；相邻资源不变 | DG-7-1 |
| 未授权 PCI 配置访问 | host + QEMU | 拒绝；无设备状态改变 | DG-7-1 |
| IRQ 归属冲突/风暴/丢唤醒 | host + QEMU | 单所有者；有界；无丢唤醒 | DG-7-2 |
| DMA 越界/未映射/方向错误 | host + QEMU | IOMMU 拒绝或弹跳缓冲；不越域 | DG-7-2/3 |
| 队列满、环回/越界描述符、非法完成 | host + QEMU | 确定错误；不覆盖未消费项 | DG-7-3 |
| 重置与在途请求竞争 | host + QEMU | 旧 epoch 完成拒绝；新 epoch 可用 | DG-7-4 |
| 销毁前 DMA 未静默 | host + QEMU | 阻止释放；审计记录 | DG-7-2/4 |
| 驱动崩溃后重新绑定 | QEMU（DRV-8） | 旧授权不复活；DMA 静默后回收 | DG-7-5 |

## 实现切片

| 切片 | 交付 | 依赖 |
|---|---|---|
| DG-7-0 本契约 | 授权、所有权、MMIO/IRQ/DMA、队列、重置与回收义务 | 设计输入 |
| DG-7-1a PCI/BAR 中立解析（已交付 host） | `PciConfig` 受限读写、类型 0 端点、32/64 位与 I/O BAR 探测、对齐/容量拒绝；不访问硬件 | DRV-0 |
| DG-7-1b-1 授权端口配置与资源登记（已交付 host） | 基于已授权 `IOPortRange` 的 `0xCF8` 配置访问、bus/功能枚举、BAR 重叠与归属判定；不新增内核授权、不访问硬件 | DG-7-1a |
| DG-7-1b-2 真实 QEMU 枚举（已交付） | `SYS_DEV_IOPORT_OUT/IN` 增加 1/4 字节宽度与整区间授权；`PortPciConfig` 改双字访问；BETA 探针在 pc-i440fx 上枚举 bus 0、识别 `virtio-rng-pci`，窄能力拒绝数据端口（[报告](../reports/2026-12-05-dg7-pci-qemu-enum.md)）；无 MMIO/IRQ/DMA | DG-7-1b-1、DRV-0 |
| DG-7-1b-3 真实 BAR 登记与窗口归属（已交付） | 探针把 6 条真实 BAR 登记进 `PciResourceRegistry`；virtio 4 KiB MMIO BAR 整窗授权、多一字节拒绝、其他设备不继承（[报告](../reports/2026-12-05-dg7-pci-registry-qemu.md)）；registry 尚未驱动内核映射 | DG-7-1b-2 |
| DG-7-1c-a MMIO 窗口能力（已交付） | 设备范围判别与设备表移入 arena；`SYS_DEV_MMIO_CREATE=94` 铸 `{Derive,DevMMIOR,DevMMIOW,DevDestroy}`，4 KiB 对齐/溢出拒绝（[契约](2026-12-05-dg7-mmio-authorization.md)）；映射 95/96 未实现 | 契约 |
| DG-7-1c-b 受限映射与撤销（已交付） | `SYS_DEV_MMIO_MAP/UNMAP`、PCD 叶、16 条记录、三重重叠判定、fork/exec/destroy 义务；QEMU 生命周期/负例成立，设备 BAR 内容读取为 0 已登记（[报告](../reports/2026-12-05-dg7-mmio-map.md)） | 1c-a |
| DG-7-1c-c 驱动见证（部分） | RAM 窗口读回 ELF magic；`virtio-rng` common config `device_feature` 经 4 字节自然宽度读得 `0x3000_0000`；只读映射写故障未注入 | 1c-b |
| DG-7-1c-d 窗口创建授权（已交付） | I/O/MMIO/IRQ 窗口铸造按执行体来源限定为 boot 服务映像；fork/线程/exec 不继承；管理器继续向驱动分派窗口 Capability | 1c-a |
| DG-7-1 PCI/BAR 与 MMIO 授权 | 枚举、资源登记、受限映射与非法访问拒绝 | DG-7-1a、DG-7-1b-1/2、DRV-0、DRV-1 |
| DG-7-2 IRQ 与 DMA 归属 | 中断通知、IOMMU 域/弹跳、静默与回收顺序 | DRV-1 |
| DG-7-3 队列与传输校验（部分） | `VirtQueue` 队列 0：槽位复用/完成范围/背压、release/acquire fence；QEMU 8 槽填满与复用两槽。DG-7-3b：`NEXT` 链（连续分配、环回、仅头完成、整链长度校验与释放），QEMU `virtio-rng` 双描述符链 `len=16`（[报告](../reports/2026-12-05-dg7-virtqueue-chain.md)）；DG-7-3c：设备只读段与混合方向链，`used.len` 只计可写段（`virtio-rng` 混合链 `len=8`，[报告](../reports/2026-12-05-dg7-virtqueue-mixed.md)）。间接描述符、多队列与真实非法完成注入未做 | DRV-2 |
| DG-7-4 重置与错误（部分） | 设备复位 → 队列 reset/代次递增/reprogram → 重新协商；旧代次完成拒绝与新请求恢复；真实复位竞争与超时状态机未做 | DRV-2/3 |
| DG-7-5 崩溃与恢复矩阵（部分） | DG-7-5a：异常源单调 id 与空槽复用，IRQ 线销毁后可重绑且旧句柄不复活；窗口与 DMA 重绑见证（[报告](../reports/2026-12-05-dg7-rebind.md)）。驱动真实崩溃、在途 DMA 与 DRV-8 集成未做 | DG-5、DRV-8 |
| DG-7-6 报告 | 命令、结果、失败与无 IOMMU 等限制 | 各实现片 |

## 偏差与未决

1. DRV-0 已冻结测试平台与设备 profile；pc-i440fx bus 0 已实测枚举（
   [报告](../reports/2026-12-05-dg7-pci-qemu-enum.md)），桥后总线与 IOMMU 模式未验证。
2. 配置访问为机制 #1 双字端口；无 MSI、IOMMU 或 DMA 实现。MMIO 窗口与受限映射已
   交付，窗口铸造按 boot 服务映像来源授权（1c-d）；MMIO 须按自然宽度访问。
   独立的 DeviceAuthority Capability 与按服务粒度的窗口所有权登记未实现。
3. 无 IOMMU 平台是否允许设备访问全部物理内存必须显式登记，不能默认隔离。
4. 共享 IRQ/共享设备的协议未冻结；首片只保证单一所有者。
5. 设备恢复只在 DG-5/DRV-8 的冻结范围内承诺；整机断电不由此覆盖。
6. AArch64 或非 PCI transport 不在首片范围。

## 非目标

- 不实现具体 virtio 队列/协议、网络协议栈、显示合成或随机熵。
- 不新增内核设备型号策略或把驱动放进内核。
- 不主张无 IOMMU 平台的 DMA 隔离；不签署 7-F。
