---
id: report-dg7-pci-port-host
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-7-1b-1：授权 PCI 端口配置、枚举与资源登记（host 片）

## 结论与范围

在 `prima-runtime::device` 增加三块 host 侧基础设施：

- **`PortPciConfig`**：基于已授权 `Device(IOPortRange)`（覆盖 `0xCF8..0xD00`）的
  配置机制 #1 访问。每次 32 位访问拆成地址端口 4 字节写 + 数据端口 4 字节读写；
  内核按区间校验每次字节端口 I/O，越界/拒绝经既有 errno 路径转为 `PciError::Config`。
- **`enumerate_bus`**：扫描 bus 上的类型 0 端点，先功能 0，再按头类型多功能位扫描
  功能 1..8；不存在与桥/非端点头跳过，解析错误整体返回，设备表不会半发布。
- **`PciResourceRegistry`**：登记 firmware 已赋值的 BAR，拒绝重复设备、同设备内
  重叠与跨设备重叠；`authorize_memory`/`authorize_io` 只回答请求窗口是否完全落在
  **该设备**已登记的 BAR 内，不自行授予访问权。

本片是 **host 模型**：不访问真实端口/配置空间，不新增内核授权路径，不映射 MMIO，
不实现 IRQ/DMA/IOMMU；不改变默认镜像或 QEMU 验收。DG-7 不关闭、不签署 7-F。

## 基线与阅读链

- 上位：[DG-7 设备契约](../specs/2026-12-04-dg7-device-contract.md)、
  [DRV-0 平台冻结](../specs/2026-12-04-drv0-platform.md)、
  [用户态驱动计划](../plans/2026-12-01-user-drivers-roadmap.md)。
- 前序：[DG-7-1a PCI/BAR 中立解析](2026-12-04-dg7-pci-parser.md)。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/device/pci.rs` | `PciAddress`、`PortPciConfig`、`enumerate_bus`、`PciResourceRegistry`、`PciError::{Capacity, ResourceConflict}` |
| `prima-runtime/src/device.rs` | 导出新类型与 `enumerate_bus` |

### 关键语义

- **地址编码**：`0x8000_0000 | bus<<16 | dev<<11 | func<<8 | (offset & 0xFC)`；非对齐
  或越界偏移在发起任何端口 I/O 前返回 `None`。
- **授权仍在内核**：`PortPciConfig` 只持调用方移交的区间 Capability；端口越界由内核
  拒绝，用户态不自行放行。
- **枚举规则**：功能 0 不存在即跳过整个设备；多功能位为 1 才扫描功能 1..7；桥/非
  类型 0 头跳过，其他 BAR 错误整体失败。
- **登记不授予访问**：registry 只做重叠/容量/归属判定；真正 MMIO/端口授权仍由设备
  Capability 执行。登记是原子的：任一 BAR 冲突时不写入任何条目。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `port_config_access_encodes_addresses_and_probes_over_authorized_io` | 地址端口编码、字节级读改、`PciFunction::probe` 全流程、非对齐/越界零 I/O |
| `port_config_maps_kernel_denial_to_config_error` | 授权区间拒绝 → `PciError::Config` |
| `enumeration_scans_multi_function_devices_and_skips_bridges` | 多功能扫描、桥跳过、设备顺序 |
| `resource_registry_rejects_overlap_and_authorizes_only_registered_windows` | 跨设备重叠拒绝且原子、窗口内外授权、I/O 与 MMIO 分离、重复设备、相邻窗口、release |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime device` | PASS：10 passed（含 4 个新增） | host |
| `cargo test --workspace` | PASS：1365 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、57 文件零 `unsafe`、S6-X3 | 构建/静态 |

**未运行 QEMU**：没有真实端口访问或驱动接线。

## 限制

1. **无真实访问**：没有向内核申请 `0xCF8..0xD00` 的区间 Capability，也没有真实配置空间。
2. **单总线、单机制**：仅扫描传入 bus 的功能 0..7，不含桥后总线、ECAM 或 MSI。
3. **不分配 BAR**：registry 只登记 firmware 已赋值窗口，不做地址分配/重定位。
4. **prefetchable 不参与重叠判定**：所有 MMIO 窗口同一地址空间，保守拒绝。
5. **无 MMIO 映射/IRQ/DMA**：DG-7-1c/2 仍未实现。
6. **未接 DRV-0 profile**：QEMU 设备拓扑尚未在机器上核对。

## 阶段/profile 影响

DG-7-1 的资源登记与受限配置访问从契约推进到可测试 host 代码；无驱动/内核/QEMU
行为变化，不勾选 7-F。后继：DG-7-1b 真实 QEMU 枚举（驱动取得区间 Capability）与
DG-7-1c MMIO 映射授权。
