---
id: design-stage7-7f-device-persistence
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-26
---

# 阶段 7-F 设备与持久化：IOMMU 域、virtio-net 与系统盘启动契约

## 范围与既有基线

本文件落实[阶段 7 范围裁决](2026-10-31-stage7-scope-decisions.md)的 7-F 出口条件，并在
[DRV-0 平台冻结](2026-12-04-drv0-platform.md)、[DG-7-0 设备契约](2026-12-04-dg7-device-contract.md)、
[DG-7-2 IRQ/DMA 契约](2026-12-05-dg7-irq-dma-contract.md)、[DRV-3 矩阵契约](2026-12-05-drv3-matrix-contract.md)
与 [FS-R3 / DRV-4 持久化契约](2026-12-06-redoxfs-block-persistence.md) 之上补齐：

1. q35 + `intel-iommu` 的第二级翻译域与 DMA 缓冲映射（DRV-1/DRV-0-b 验证）；
2. 用户态 `virtio-net` 驱动队列 0/1 的收发、背压与复位（DRV-5）；
3. 单块系统盘启动：引导分区与 RedoxFS 根分区位于同一盘，块服务识别根分区（从盘启动）；
4. 跨重启文件持久化在既有 FS-R3 两启动矩阵之外增加系统盘变体。

本文冻结接口与观察语义，不新增第三 personality，不改变默认 `pc-i440fx` 无 IOMMU 配置的
DMA 语义，不勾选 7-F 的组织级签署。

## 1. IOMMU 域与 DMA 缓冲

### 平台与发现

- 验证输入固定为 `-machine q35` + `-device intel-iommu`（QEMU 8.2.2，默认 `aw-bits=39`、
  `dma-translation=on`）；主机地址宽度由 ACPI DMAR 表头给出。设备与数据盘参数沿用 DRV-0
  （`virtio-blk-pci` 1af4:1042、`addr=04.0`、`disable-legacy=on`、`queue-size=128`）。
- 内核启动早期解析 RSDP/RSDT/XSDT 找到 DMAR 表：校验表头与校验和，仅支持一个 legacy
  DRHD（Type 0）：记录 64 位寄存器基址、`include_pci_all` 标志与 8 字节设备范围
  （endpoint 的 `bus << 8 | devfn`，忽略 IOAPIC 与多路径范围）。无 DMAR、无 DRHD 或
  表损坏时 IOMMU 状态保持 unavailable，不分配任何帧，无 IOMMU 平台的行为逐字节不变。
- 内核把 DRHD 寄存器页以 4 KiB 窗口映射到自建内核根（PCD、不可执行），并将该 PML4
  项复刻进自建内核根与后续任务根。内核零 `unsafe`，寄存器访问经 `prima_ostd::mm`。

### 域、上下文与页表

- 根表（4 KiB）按 bus 索引；总线上下文表（4 KiB，按需分配）按 `devfn` 索引。
- 上下文表项：低 64 位 `P=1`、`TT=00`（多级第二级翻译）、`SLPTPTR` 指向任务域页表；
  高 64 位 `AW=001`（39 位）与 `DID`（bits 8..23）。每个驱动任务一个域，按 7-D 的后续实现，DID 对应活动域槽位，
  旧上下文和 IOTLB 失效确认后才可回收，最多 8 个域与 16 条绑定。
- 第二级页表为 39 位三级：level3 → level2 → level1（4 KiB 叶）。中间项为 `R|W`；叶
  权限由登记方向固定：`ToDevice` 仅设备可读（R），`FromDevice` 仅设备可写（W），
  `Both` 为 `R|W`。页表结构错误、未映射地址或方向不符的 DMA 由 IOMMU 拒绝。
- 仅 `device_authority` 的 boot 服务映像任务可调用绑定；BDF 必须在 DMAR 设备范围内
  （`include_pci_all` 或范围为空时不限制），同一 BDF 只能绑定一次。绑定失败不改变
  现有权限。
- 启用顺序：写 `RTADDR` → `GCMD.SRTP` → 写上下文表项 → `GCMD.TE` 并等待 `GSTS.TES`
  → 全局上下文/`IOTLB` 失效；后续上下文或页表变化执行全局失效，保证旧翻译不可命中。

### 新 syscall 与生命周期

| 号 | 名称 | 参数/返回 | 说明 |
|---|---|---|---|
| 102 | `SYS_DEV_IOMMU_BIND` | `args[0]=bdf`；成功返回 `domain_id` | 仅 boot 服务映像执行体；无 IOMMU/越界/不在范围 → `EINVAL`，重复绑定 → `EAGAIN`，容量/页表失败 → `ENOSPC` |

- `dev_dma_register` 在 IOMMU 平台为已登记 Segment 的每一页建立叶映射（IOVA 与 guest
  physical 恒等，仍由登记记录与能力建立授权）；映射失败回滚登记并返回
  `DmaError::CapacityExceeded`。无 IOMMU 平台不改变返回值。
- `dev_dma_unregister` 清除叶项并刷新 `IOTLB`；随后 Segment 的帧才可回收。
- 任务销毁清理该任务的 DMA 登记、上下文表项与域页表，并释放其页表帧；页表结构在
  回收前逐级 walk 取得，不依赖额外旁路记录。无失效确认时沿用 7-D 隔离规则。
- 块与网络驱动停止提交后写状态 0，最多读取 10000 次等待设备确认。仅在确认后按页
  注销 DMA、解除已成功建立的 CPU 映射、销毁段并释放能力，最后解除 MMIO 和设备。
  部分初始化失败只清理已取得的资源。任一步失败时停止释放，显式关闭返回错误，
  析构不重复执行失败的关闭流程，未释放资源留给任务退出路径。

## 2. 用户态 virtio-net 驱动（DRV-5）

- 设备固定为现代 `virtio-net-pci`（1af4:1041、`disable-legacy=on`、`addr=05.0`、
  MAC `52:54:00:12:34:56`、缺省队列深度 256）；BAR 窗口至少覆盖 common(0x0)、ISR、
  device(0x2000)、notify(0x3000)。队列 0 为 receiveq、队列 1 为 transmitq；通知地址
  由 common `queue_notify_off` 与 PCI notify multiplier（QEMU 8.2 为 4）计算。
- 特性协商要求 `VIRTIO_F_VERSION_1` 与 `VIRTIO_NET_F_MAC`，可选接受
  `VIRTIO_NET_F_STATUS`；不协商合并收包、校验和或 GSO 卸载。每帧使用 12 字节零头。
- 固定 10 页 DMA 登记：每队列 desc/avail/used 三页、两页接收缓冲（2048 字节槽）、
  两页发送缓冲（2048 字节槽）。接收使用单可写描述符，发送使用“头 + 帧”两描述符
  链；每页槽位与长度边界在驱动内校验。队列提交在环满时返回 `Error::Again`，不覆盖
  未消费项；等待完成使用有界轮询（期间周期性让出 CPU），无丢失唤醒或无限等待。
- 复位顺序：写设备状态 0 → 验证读回 0 → 重新协商特性/校验 `FEATURES_OK` → 两队列
  `reset`（递增代次）并 `reprogram` → 发布 `DRIVER_OK` 并重新提交接收缓冲；旧代次
  描述符与在途完成作废。
- 验收：`test-virtio-net` 以 `-netdev socket,id=net0,connect=127.0.0.1:<port>` 连接
  宿主受控对端。先交换序号 0 的帧，收到回复后用零预算让 TX 等待超时，保留未消费完成。
  必须拒绝继续等待和提交；复位确认并重编程后才允许新提交。票据由队列页能力、
  不回绕的发送序号与描述符头组成。复用相同头时，旧票据必须在读取完成环之前被拒绝。
  随后正常发送两帧 64 字节 Ethernet 帧（EtherType 0x88b5 与固定负载/序号），
  对端逐字节核对后回送两帧，guest 逐字节核对；填满队列得到 `bp=1;n=128`，复位后新帧
  交换成功。两轮 QEMU 的 `NET|` 稳定行必须一致。成功完成、非法完成、队列满、复位与
  无中断轮询分别记录；MSI-X/IRQ 完成与多队列不在本片。
- 不在本片：用户态 TCP/IP 协议栈、DHCP/DNS、链路断开重连与驱动透明恢复；既有 loopback
  UDP 服务（`test-net`）保持独立范围，端口与字节证据不能互代。

## 3. 系统盘与从盘启动

- 系统盘为单块 raw 盘：LBA 0 为既有 bootloader BIOS 镜像的 MBR，其引导分区与 FAT
  分区保持 bootloader 布局；从 1 MiB 对齐处追加一个 RedoxFS 卷，MBR 第 3 分区项
  （索引 2）类型 `0xDA`、起始 LBA 与扇区数指向该卷。MBR 签名与既有两项不改。
- `test-boot-disk` 以单一 `virtio-blk-pci` 设备附加系统盘并移除 IDE 启动盘；SeaBIOS
  从该 virtio-blk 盘装载引导分区与 ramdisk，内核启动后块服务经同一 virtio-blk 设备
  访问根分区。
- 块设备 `Device` 在启动完成后读取 LBA 0 的 4 KiB：若存在合法 MBR 且有类型 `0xDA`
  的分区（容量为 4 KiB 倍数、未越过设备容量），则设备容量改为该分区容量、扇区号
  以分区起始 LBA 为基址；否则保持从 LBA 0 开始的原始卷语义。原始 RedoxFS 数据镜像
  （`disk_test_image` / `create-rootfs`）与无分区表设备行为不变。
- 验收：每轮创建全新系统盘，以 `disk-test` 的特征 + 模式 0 卷灌入 RedoxFS 根分区；
  两个全新 QEMU 进程先后从同一系统盘启动：首个写入 8193 字节并 `rename`/`sync`
  （`FSR3|write=1;bytes=8193;sync=1`），第二个逐字节核对长度/权限/名字
  （`FSR3|reopen=1;bytes=8193;rename=1;mode=1`）。既有 `test-storage` 的 24 条
  跨启动/坏盘/只读/提交窗口用例继续作为原始数据盘范围的持久化证据。
- 明确边界：内核与服务 ELF 仍由系统盘引导分区装载，未实现从 RedoxFS 目录树直接装载
  内核；分区表由宿主镜像夹具写入，不是 guest 内安装器或通用分区服务；未覆盖物理
  断电、宿主断电或任意扇区撕裂。

## 4. 非目标与组织级签署

- 不新增 MSI/MSI-X、中断完成、IRQ 重映射、多队列或设备虚拟化（SR-IOV）。
- 不把单 DRHD、bus<16、固定 8 域/16 绑定写成通用硬件能力，也不覆盖非 Virtio 实机。
- 不关闭 DG-4/DG-7 总门，不宣称 7-G 驱动透明恢复；默认镜像仍使用无设备 RAM 配置。
- 9 条子轨均需组织级独立签署；本片只提供 7-F 的可复核实现与范围证据，勾选状态由
  [阶段跟踪](../../authority/implementation-stages.md) 统一维护。

## 7-G 单实例恢复约束（2026-12-26）

- 单客户端块服务仅对已提交、轮询超时的读保留原序号和配额，最多重读一次。
  旧设备复位确认、DMA 释放、固定 PCI 槽位重新打开且分区起点、容量与只读属性一致
  才能重读。写与刷盘超时不得自行重放。排除热拔插和同几何参数换盘。
- 系统盘测试对首个分区读在通知设备后以零轮询预算注入超时，每次启动须恢复一次。
  IOMMU 探针另用测试盘的第 1 块写入并刷盘，设备重建后只读对账并复验非法 DMA 拒绝。
- 网络超时后销毁旧队列并重新打开同 MAC 设备，不自动重发。新队列首笔请求必须能
  拒绝旧页能力对应的票据。外部收件确认只由受控 socket 对端提供。
