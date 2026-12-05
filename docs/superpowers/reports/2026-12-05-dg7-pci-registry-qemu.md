---
id: report-dg7-pci-registry-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-1b-3：真实 QEMU BAR 的资源登记与窗口归属

## 结论与范围

把 DG-7-1b-1 的 `PciResourceRegistry` 接到 DG-7-1b-2 的真实枚举结果：BETA 探针把
bus 0 上 6 个端点的 firmware 已赋值 BAR 全部登记，并在 `virtio-rng-pci` 的 MMIO
BAR（`0xfebf1000`，4 KiB）上验证三条窗口规则：整窗可授权、多一字节拒绝、其他
设备不继承该窗口。

本片只扩探针与 `test-pci` 断言，不改内核、`prima-runtime` 或默认镜像；仍无
MMIO 映射、IRQ、DMA 或 BAR 分配，不勾选 7-F。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-user/src/pci_probe.rs` | 枚举回调里 `insert_function` 全部端点；登记失败打印 `PCI|error=reg`；记录首个 virtio MMIO BAR 与另一个设备地址做归属反例 |
| `xtask/src/main.rs` | `test-pci` 新增 `PCI|bars=`、`PCI|window=1;wdeny=1;wother=0` 断言 |

### 关键语义

- **登记不授予访问**：registry 只回答窗口是否落在该设备已登记的 BAR 内；端口/
  MMIO 授权仍由设备 Capability 执行。
- **地址/设备双重归属**：同一数值窗口对别的设备地址返回 false，避免“数值相同即
  授权”。
- **失败不半发布**：任一 BAR 与已登记窗口重叠或重复设备时枚举中止并打印
  `PCI|error=reg`，不继续发布设备表。

## QEMU 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，`PCI|` 行逐字节相同：

```text
PCI|dev=00:00.0 ven=8086 dev=1237
PCI|dev=00:01.0 ven=8086 dev=7000
PCI|dev=00:01.1 ven=8086 dev=7010
PCI|dev=00:01.3 ven=8086 dev=7113
PCI|dev=00:02.0 ven=1234 dev=1111
PCI|dev=00:03.0 ven=1af4 dev=1005
PCI|count=6
PCI|virtio=1
PCI|bars=6
PCI|vbar=00000000febf1000:0000000000001000
PCI|window=1;wdeny=1;wother=0
PCI|deny=1
PCI|done=1
```

6 条 BAR = IDE 1 条 I/O、VGA 3 条 MMIO、virtio 1 条 I/O + 1 条 4 KiB MMIO；
host bridge、ISA bridge 与 PM 桥没有 BAR。`wother=0` 表示用首个端点
（00:00.0）的地址查询同一窗口被拒绝。

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1366 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，PCI 行一致 | QEMU |

默认镜像与 kernel 字节未变（探针代码仅在 `pci-probe` feature 下编译），故沿用
DG-7-1b-2 的默认 `36 programs, 72 runs` 结果，不重复声称新回归。

## 限制

1. 登记基于 firmware/SeaBIOS 已赋值的 BAR；不做分配、重定位或资源冲突解决。
2. 只有 bus 0；无桥后总线、ECAM/MSI。
3. registry 仍未被内核映射路径使用——MMIO 映射授权（DG-7-1c）尚缺，未验证
   访问非法 MMIO 的拒绝或受控故障。
4. 无 IRQ/DMA/IOMMU。

## 阶段/profile 影响

DG-7-1 的资源登记从 host 替身推进到真实 BAR 数据；DG-7 不关闭、7-F 不勾选。
后继：DG-7-1c MMIO 映射授权（设备 MMIO 能力 + 页对齐窗口映射 + 撤销），或
先补 `dev_ioport_create`/`dev_mmio_create` 的调用者授权收口。
