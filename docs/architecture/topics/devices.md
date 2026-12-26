---
id: topic-devices
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-26
---

# 设备授权、用户态驱动与 I/O

返回[主题地图](README.md) · [当前阶段](../../authority/implementation-stages.md)

## 解决的问题与检索词

PCI/BAR 解析是否授予硬件访问？MMIO、IRQ、DMA 和队列由谁拥有？何时可以释放缓冲？设备测试输入与默认启动镜像有什么关系？

检索别名：DG-7, DRV-0, PCI, BAR, MMIO, IRQ, DMA, IOMMU, virtio, driver, 设备, 驱动, 块服务, 网卡。

## 契约、计划与证据入口

[Redox 架构借鉴候选](../../superpowers/specs/2026-12-06-redox-engineering-adoption.md)说明设备管理与具体驱动的分工、设备类别接口及实施触发；仍为提案，已有授权与回收边界以下列契约为准。

| 阅读顺序 | 来源 | 作用 |
|---|---|---|
| 1 | [阶段 7 范围裁决](../../superpowers/specs/2026-10-31-stage7-scope-decisions.md)、[用户态驱动计划](../../superpowers/plans/2026-12-01-user-drivers-roadmap.md) | 正式范围与 DRV-0–8 依赖；产品任务另查[可用性计划](../../superpowers/plans/2026-12-01-usable-system-roadmap.md) |
| 2 | [DG-7 设备公共契约](../../superpowers/specs/2026-12-04-dg7-device-contract.md) → [DG-7-1c MMIO 授权](../../superpowers/specs/2026-12-05-dg7-mmio-authorization.md) → [DG-7-2 IRQ/DMA 契约](../../superpowers/specs/2026-12-05-dg7-irq-dma-contract.md) | 设备身份、授权、队列、重置、DMA 静默与回收义务；MMIO 窗口能力与映射语义；无 IOMMU 的 IRQ 所有权、DMA 缓冲与连续分配 |
| 3 | [DRV-0 平台输入冻结](../../superpowers/specs/2026-12-04-drv0-platform.md) | QEMU、拓扑、数据盘、网络后端；无 IOMMU 基线与 IOMMU 候选分开解释 |
| 4 | [PCI/BAR 解析报告](../../superpowers/reports/2026-12-04-dg7-pci-parser.md) → [授权端口配置与资源登记](../../superpowers/reports/2026-12-04-dg7-pci-port-host.md) → [真实 QEMU 枚举](../../superpowers/reports/2026-12-05-dg7-pci-qemu-enum.md) | host 资源描述、已授权 `0xCF8` 访问、重叠/归属判定与 pc-i440fx 实测枚举；尚非 MMIO/IRQ/DMA 授权 |
| 5 | [DG-4 文件对象与持久化](../../superpowers/specs/2026-12-03-dg4-file-objects.md)、[RedoxFS 迁移](../../superpowers/specs/2026-12-01-redoxfs-migration.md) | 块完成、flush 与文件持久化的接口；FS-R 与 DRV 汇合处 |

FS-R 的前置证据依次读 [RedoxFS 预检](../../superpowers/reports/2026-12-01-redoxfs-preflight.md)和 [Storage 适配见证](../../superpowers/reports/2026-12-04-dg4-redoxfs-adapter.md)。宿主创建/重开和核心编译不能代替 guest 磁盘或跨 QEMU 启动证据。

[阶段 7 审查后继](../../superpowers/reports/2026-12-04-stage7-implementation-review.md)补 PCI 探测失败后的恢复尝试和三类 BAR 非二次幂尺寸拒绝；均为 host 故障注入，不代表已接真实配置空间。
[真实 QEMU 枚举](../../superpowers/reports/2026-12-05-dg7-pci-qemu-enum.md)已用配置机制 #1 的 32 位端口访问在 pc-i440fx 上枚举 bus 0 并识别 `virtio-rng-pci`；[真实 BAR 登记](../../superpowers/reports/2026-12-05-dg7-pci-registry-qemu.md)进一步在同一平台登记 6 条 firmware BAR 并验证整窗/越界/跨设备归属。[MMIO 映射与撤销](../../superpowers/reports/2026-12-05-dg7-mmio-map.md)已实现页对齐窗口映射、PCD 叶、销毁/fork/exec 忙碌义务与 RAM 窗口正例；`virtio-rng` common config 的 `device_feature` 经 4 字节自然宽度读得 `0x3000_0000`（逐字节读会被截成低字节，已登记）。[窗口创建授权](../../superpowers/reports/2026-12-05-dg7-device-authority.md)要求执行体来自 boot 服务映像，fork/线程/exec 不继承；管理器继续向驱动分派窗口 Capability。[DMA 缓冲登记](../../superpowers/reports/2026-12-05-dg7-dma-register.md)接受物理连续的 Segment 区段，固定方向与 epoch，登记存活时禁止销毁；无 IOMMU，不宣称隔离。[virtio-rng 队列见证](../../superpowers/reports/2026-12-05-dg7-virtio-rng.md)经登记缓冲完成一次真实读请求（队列 8、16 字节、轮询 used）。[IRQ 风暴预算](../../superpowers/reports/2026-12-05-dg7-irq-budget.md)给每线加 1 tick/256 次窗口，超限保持屏蔽并锁存 storm，`dev_irq_status` 可读投递/丢弃；真实风暴注入仍缺。[virtio 队列校验](../../superpowers/reports/2026-12-05-dg7-virtqueue.md)实现单描述符队列 0 的槽位复用、完成范围与背压，QEMU 填满 8 槽并复用两槽。[复位路径](../../superpowers/reports/2026-12-05-dg7-virtio-reset.md)重协商、递增队列代次并拒绝旧代次完成。[描述符链](../../superpowers/reports/2026-12-05-dg7-virtqueue-chain.md)已支持 `NEXT` 连续分配/环回、仅头完成与整链长度校验，`virtio-rng` 双描述符链写回 `len=16`；[混合方向链](../../superpowers/reports/2026-12-05-dg7-virtqueue-mixed.md)区分设备只读/可写段，`used.len` 只计可写段（`virtio-rng` 混合链 `len=8`）。间接描述符与多队列仍缺。仍无桥后总线与 MSI。[拆除与重绑](../../superpowers/reports/2026-12-05-dg7-rebind.md)修复异常源表“高水位计数兼作 id”的缺陷（单调 `next_id` + 空槽复用），见证窗口/IRQ/DMA 释放后同资源可重新授权、旧句柄返回 `DeadDevice`、DMA 代次递增；真实驱动崩溃与在途 DMA 静默未验证。[DRV-3a 块读](../../superpowers/reports/2026-12-05-drv3a-virtio-blk-read.md)在独立 QEMU 调用内以 modern-only `virtio-blk-pci`（1af4:1042、queue-size 128）、16 MiB 已知模式盘和 `cache=none`，用只读头+512 B 数据+1 B 状态链读扇区 0/9：`used.len=513`、状态 0、逐字节模式匹配；写、flush 与越界随后补齐（[DRV-3b](../../superpowers/reports/2026-12-05-drv3b-virtio-blk-write-flush.md)）：双描述符写扇区 1/2、flush 后读回逐字节核对，越界扇区由设备返回 IOERR；只读设备、故障注入、IRQ 与块服务未做。
[DRV-3c 矩阵](../../superpowers/reports/2026-12-05-drv3-matrix.md)补齐只读盘驱动侧写/flush 拒绝、越界写设备错误、确定性超时与复位后旧完成拒绝；[DRV-3d IRQ/多请求](../../superpowers/reports/2026-12-05-drv3-matrix-irq-multi.md)增加 IRQ 有界唤醒、深度 2 队列与最小 `BlockService` 形状。两者仍是独立 `test-blk` 探针的 host 证据（QEMU 由 lead 串行运行）；该批次未覆盖真实只读盘调用、块服务进程接线、RedoxFS 与多队列。块服务接线与坏盘负例见下节。

### 7-F 设备、IOMMU 与系统盘启动

[7-F 契约](../../superpowers/specs/2026-12-22-stage7-7f-device-persistence.md) 与
[实施报告](../../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md)
补齐 7-F 的四项观察：`virtio-net` 用户态驱动（`test-virtio-net`，宿主 socket 对端逐字节
交换两帧、队列满 `n=128` 与复位）、q35 + `intel-iommu` 第二级翻译域与非法 DMA 哨兵页
拒绝（`test-iommu`；`virtio-blk` 需 `iommu_platform=on` 并接受 `VIRTIO_F_ACCESS_PLATFORM`）、
单块系统盘（MBR 引导分区 + 0xDA RedoxFS 根分区）独立启动及跨重启文件持久化
（`test-boot-disk`）。仍不覆盖 MSI-X/中断完成、多队列、用户态 TCP/IP 协议栈、从
RedoxFS 目录树装载内核、物理断电与组织级独立复核；7-F 勾选保持 `[ ]`。

### 真实盘与跨启动验证

[FS-R3 / DRV-4 真实盘契约](../../superpowers/specs/2026-12-06-redoxfs-block-persistence.md)
与[实施报告](../../superpowers/reports/2026-12-06-redoxfs-block-persistence.md)接续 RAM 替换：
`disk-store` 下 Store 经独立 BETA 块服务访问 virtio-blk，数据与提交头分别同步；
`disk-test` 提供跨 QEMU 启动、提交窗口与只读/坏盘负例。默认 RAM、专用真实盘和
完整 personality/profile 验收分别解释，进度只查阶段跟踪。

## 源码与测试定位

- [device.rs](../../../prima-runtime/src/device.rs)、[pci.rs](../../../prima-runtime/src/device/pci.rs)：中立 PCI 解析、授权端口配置访问、枚举与 BAR 资源登记及内联 host 测试。
- [iommu.rs](../../../arch/x86_64/kernel/src/iommu.rs)、[acpi.rs](../../../arch/x86_64/kernel/src/acpi.rs)：DMAR 解析、VT-d 第二级域/页表与页表帧回收（内核零 `unsafe`）。
- [net 协议](../../../prima-runtime/src/device/net.rs)、[net 驱动](../../../user/drivers/src/net.rs)、[net_probe.rs](../../../prima-user/src/net_probe.rs)：modern virtio-net 队列 0/1 驱动与真实 QEMU 字节级探针；[iommu_probe.rs](../../../prima-user/src/iommu_probe.rs)：IOMMU 绑定/非法 DMA 探针。
- [virtqueue.rs](../../../prima-runtime/src/device/virtqueue.rs)、[block 协议](../../../prima-runtime/src/device/block.rs)、[block 驱动](../../../user/drivers/src/block.rs)：索引队列/256 深度与 notify 偏移；MBR 0xDA 根分区视图、系统盘启动与非法 DMA 辅助。
- [driver.rs](../../../user/drivers/src/driver.rs)：既有受控串口驱动；[servicemgr.rs](../../../user/services/src/servicemgr.rs)：绑定与授权责任位置。
- [arch/x86_64/ostd/src](../../../arch/x86_64/ostd/src)：必要特权硬件操作边界；[xtask/src/qemu.rs](../../../xtask/src/qemu.rs)：既有 QEMU 入口，不假定已有完整 DRV 验收矩阵。

## 限制与修改注意

报告中的 PCI 解析是 host 模型，未接真实 PCI/MMIO/IRQ/DMA；BAR 数值不是访问权。DRV-0 固定输入不等于平台已在机器上验证；无 IOMMU profile 不证明 DMA 隔离，q35 候选须单独启动取证。具体限制以契约和对应报告为准。

停止设备、确认 DMA 静默后才回收映射与缓冲；驱动重启不得接受旧 epoch 完成。设备配额读 [resources](resources.md)，故障重启读 [recovery](recovery.md)，文件服务和持久化读 [vfs](vfs.md)。受控 COM1、loopback UDP 或 RAM 文件重开均不能签署通用设备、真实网卡、持久化或 7-F。

## DMA 停止、迟到完成与回收

显式关闭检查复位确认及每页注销、解映射与释放。网卡在消费完成环前验证发送票据，宿主对端覆盖超时、复位、同编号复用和新帧进展。见[范围与证据](../../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md)。
