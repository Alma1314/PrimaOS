---
id: report-dg7-pci-parser
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-7-1a：PCI 配置空间与 BAR 中立解析（host 模型）

## 结论与范围

在 `prima-runtime::device` 增加 PCI **中立解析**：

- `PciConfig` 只暴露受限的 32 位配置读写；实现者（内核/服务）负责授权与副作用。
- `PciFunction::probe` 读取厂商/设备/类别/头类型，按 PCI 标准探测 6 个 BAR：
  保存原值 → 写全 1 → 读掩码 → 恢复。
- 支持 32/64 位 MMIO、I/O BAR、prefetchable；64 位 BAR 消耗下一个槽位。
- 拒绝：`vendor=0xffff`（不存在）、非类型 0 头、非 2 的幂/未对齐/溢出、I/O 基址
  超出 16 位；原值为 0 的 BAR 视为未赋值/不可用。

本片是 **host 模型**：不访问真实配置空间、不映射 MMIO、不实现 IOMMU/MSI/中断，
不改变驱动或内核路径。DG-7 不关闭、不勾选 7-F。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/device/pci.rs`（新） | `PciConfig`、`PciFunction`、`PciBar`、`PciError`、BAR 探测与校验 |
| `prima-runtime/src/device.rs` | 导出 PCI 类型 |

### 关键语义

- **探测可恢复**：每个 BAR 的原值在探测后写回；调用方不得在探测期间并发访问。
- **不猜授权**：解析结果只是资源描述；BAR 数值不是访问权，映射/IRQ/DMA 仍须
  内核授权。
- **未赋值跳过**：原值为 0 的 BAR 不进入 `bars`；不能假定 firmware 已分配。
- **拒绝而非截断**：非法类型位/对齐/容量返回 `BadBar`，不“凑合映射大页”。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `parses_a_32_bit_memory_bar_and_restores_it` | 32 位 MMIO 基址/大小/prefetchable，原值恢复 |
| `parses_a_64_bit_bar_and_consumes_the_next_slot` | 64 位 BAR 合成大小、高字不当作独立 BAR、原值恢复 |
| `parses_io_bars_and_rejects_misalignment_and_bridge_headers` | I/O BAR；未对齐 `BadBar`；类型 1 头拒绝 |
| `absent_device_and_port_io_writes_are_rejected` | `vendor=0xffff` 为 `Absent`；越界读写为 `Config` |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime device` | PASS：4 passed | host |
| `cargo test --workspace` | PASS：1340 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：解析器尚未接入驱动或配置空间。

## 限制

1. **无真实访问**：没有 PCI 配置端口/ECAM 授权或枚举；没有设备发现路径。
2. **仅类型 0**：桥/卡总线头、扩展 ROM、Capability 链未解析。
3. **原值 0 跳过**：地址 0 的合法 BAR 也会被当作未赋值。
4. **无 MMIO/DMA/IRQ**：映射、IOMMU、MSI-X 与队列均未实现。
5. **无并发保护**：探测期间不得有并发配置访问。
6. **未接 DRV-0 设备 profile**：QEMU 拓扑与槽位尚未在机器上核对。

## 阶段/profile 影响

DG-7-1 的第一步从契约推进到可测试的资源解析，但无驱动/内核授权接线；DG-7 不
关闭、不签署 7-F。

## 后继关系

- DG-7-1b：受限配置空间访问（内核/`prima-x86_64-ostd` 授权）与真实 QEMU 枚举。
- DG-7-1c：BAR 映射授权与非法 MMIO 拒绝。
- DG-7-2：IRQ/DMA/IOMMU 归属。
