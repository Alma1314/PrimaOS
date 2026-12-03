---
id: design-drv0-platform
kind: specification
authority: scoped-platform-freeze
status: accepted-scoped
lifecycle: current
updated: 2026-12-04
---

# DRV-0：设备测试平台与协议输入冻结

## 范围

[用户态驱动补齐计划](../plans/2026-12-01-user-drivers-roadmap.md) DRV-0：固定设备测试的
QEMU 版本、machine、CPU/vCPU、内存、固件、PCI 拓扑、IOMMU、设备型号/ID、transport、
IRQ 模式、队列数与深度、块单位、网络后端与磁盘缓存模式。本文只冻结测试输入，不实现
PCI/MMIO/IRQ/DMA 或驱动，不改变默认启动镜像与既有 QEMU 验收事件。

## 固定输入

| 项 | 冻结值 | 说明 |
|---|---|---|
| QEMU | 8.2.2（Debian `1:8.2.2+ds-0ubuntu1.18` 或同版本上游） | 启动记录 `--version`；升级需重跑 DRV 矩阵 |
| Host arch | x86_64 | AArch64 不在首片 |
| 基础 machine | `pc-i440fx-8.2` | 与现有默认镜像一致，不先改 chipset |
| 基础 CPU | `qemu64`；`-accel tcg,thread=single` | TCG 时序不是性能证据 |
| 内存 | 128 MiB | 设备测试盘不占用 guest RAM 预算 |
| 固件 | SeaBIOS 默认 | 不引入 UEFI/OVMF |
| 默认 vCPU | `-smp 1`；SMP 探针 `2/4` | 与现有矩阵一致 |
| 启动盘 | 现有 raw BIOS 镜像，IDE | 不改默认启动路径 |
| 调试退出 | `isa-debug-exit,iobase=0xf4,iosize=0x04` | 既有退出码协议 |
| 网络（默认镜像） | `-nic none` | 无网卡时行为不变 |
| 显示 | `-display none -monitor none -serial stdio` | 串口为唯一观察通道 |

## 设备测试 profile

设备测试使用**独立** QEMU 调用与独立数据盘，不并入默认 72 轮镜像事件，除非逐项登记。

### DRV-0-a：无 IOMMU 基线

- machine/CPU/内存/固件与基础 profile 相同；启动盘不变。
- PCI 设备（i440fx 插槽固定）：
  - `virtio-blk-pci,id=blk0,drive=data0,addr=04.0`，modern transport（非 transitional）。
  - `virtio-net-pci,id=net0,netdev=net0,addr=05.0`，modern transport。
  - `virtio-rng-pci,id=rng0,addr=06.0`。
- 数据盘：`-drive id=data0,if=none,format=raw,cache=none,file=<test-data.img>`；
  镜像 16 MiB，由测试夹具以已知模式生成；不与启动盘共用文件。
- 块单位：512 B 扇区；virtio-blk 队列 0，深度 128，单队列。
- virtio-net：1 个接收/发送队列对，深度 256；MAC `52:54:00:12:34:56`。
- IRQ：优先 MSI-X；驱动未启用时回退 INTx，运行时记录实际模式与 GSI；两者不得混用。
- 网络后端：
  - 连通性冒烟：`-netdev user,id=net0`（地址 10.0.2.0/24，DHCP 10.0.2.15）。
  - 字节级核对：`-netdev socket,id=net0,listen=127.0.0.1:<固定端口>`，由 host 夹具
    连接并核对报文；端口在夹具中固定并记录。
- **明确限制**：无 IOMMU，设备可访问 guest 物理内存；本 profile 只能证明授权/协议
  正确性，不证明 DMA 隔离。

### DRV-0-b：IOMMU 候选

- `-machine q35` + `-device intel-iommu`；CPU/内存/固件同基线。
- 与 i440fx 是不同的 chipset/ACPI 路径，**必须单独通过启动验证**后才可用于 DRV-1
  隔离证据；未通过前所有 IOMMU/DMA 隔离主张保持未验证。
- virito 设备插槽、队列与数据盘参数同 DRV-0-a；具体 `addr` 在 q35 上重新记录。
- TCG 下 `intel-iommu` 的行为须以实际故障注入为准，不按文档推断。

## 协议与验收边界

- 设备型号名、transport 与现代/transitional 选择以启动日志中的 PCI ID 为准；
  不以 `/usr/share/qemu` 或文档推断。
- 队列深度必须是 2 的幂；首片固定 128（blk）/256（net），修改必须重跑越界与环回
  负例。
- 设备测试不得 passthrough 宿主设备；不得依赖宿主随机源或网络状态产生验收结论。
- 磁盘 `cache=none` 只冻结测试数据盘；启动盘与默认镜像语义不变。
- 9p/virtiofs、GPU/3D、USB、热插拔、多队列与中断合并不在首片。

## 注入与核对

| 项 | 输入 | 核对 |
|---|---|---|
| PCI 枚举 | DRV-0-a/b | 记录 vendor/device、BAR、slot、IRQ 模式 |
| 块读写 | 已知模式数据盘 | 跨扇区/边界字节逐字节核对；只读拒绝 |
| 块 flush | DRV-0-a | 请求顺序与完成语义；失败可观察 |
| 网络字节 | socket 后端 + 夹具 | 收发/丢包/重置/背压；报文逐字节核对 |
| 随机源 | rng 设备 | 不可用/短完成/非法完成的错误路径；不把输出当安全熵 |
| IOMMU | DRV-0-b | 未映射/越界 DMA 拒绝；无 IOMMU 时显式登记无隔离 |

## 非目标

- 不实现 PCI/MMIO/IRQ/DMA/驱动。
- 不改变默认镜像的启动盘、网卡或事件输出。
- 不把无 IOMMU profile 的结果当作 DMA 隔离证据。
- 不覆盖 AArch64、宿主 passthrough 或图形/输入设备。
