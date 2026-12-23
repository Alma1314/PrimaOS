---
id: report-dg7-pci-qemu-enum
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-1b：授权 PCI 配置端口的真实 QEMU 枚举

## 结论与范围

把 DG-7-1a/1b-1 的中立解析接到真实 QEMU：ring3 `BETA` 端点经内核受控端口路径
枚举 bus 0，识别 i440fx 平台设备与 `virtio-rng-pci` 的 `1af4:1005`，并用窄能力
（仅地址端口）验证数据端口的 4 字节访问被内核拒绝。

本片新增**4 字节端口访问**（内核 + `prima-x86_64-ostd` + `prima-runtime`），因为实测
QEMU pc-i440fx 不保证配置地址寄存器的子双字写。默认镜像与既有字节路径不变；
仍无 MMIO/IRQ/DMA、无桥后总线、无 BAR 分配，不勾选 7-F。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-x86_64-ostd/src/arch.rs` | `outl`/`inl`（CPL0 端口双字访问） |
| `kernel/src/bootstrap.rs` | `dev_ioport_out/in` 增加 `width`（1 或 4）；授权改为校验**整个** `[port, port+width)`；新增 `DeviceError::InvalidWidth` |
| `kernel/src/syscall.rs` | `SYS_DEV_IOPORT_OUT` 读 `args[3]`、`SYS_DEV_IOPORT_IN` 读 `args[2]` 为宽度（0 兼容旧调用方按 1）；`InvalidWidth → EINVAL` |
| `prima-runtime/src/device.rs` | 字节方法显式传 1；新增 `dev_ioport_out32`/`dev_ioport_in32` |
| `prima-runtime/src/device/pci.rs` | `PortPciConfig` 改为地址端口写双字 + 数据端口读写双字；`enumerate_bus` 改为**回调逐项交付**，调用方不再需要整张设备表 |
| `prima-user/src/pci_probe.rs` | `pci-probe` feature 下的探针：铸 COM1/配置端口能力、枚举并逐行打印、窄能力负例、销毁 |
| `prima-user/src/beta.rs` | 在 `BETA` 端点入口调用探针 |
| `xtask` | feature `pci-probe`、`run_bios_pci_capture`（插入 `virtio-rng-pci`）、`test-pci` 两轮 |

### 关键语义

- **整区间授权**：4 字节访问要求 `[port, port+3]` 全部落在设备窗口内；只覆盖
  地址端口（`0xCF8..0xCFC`）的能力不能读写数据端口 `0xCFC`。
- **宽度显式**：仅接受 1/4 字节，其余在授权与硬件访问前拒绝；旧的 0 视作 1。
- **探针放在 BETA**：平台自毁夹具要求首个服务 ELF（ALPHA）在 `TASK4_CODE_OFFSET`
  （0x1800）保留未被 PT_LOAD 覆盖的洞；探针加入 ALPHA 会填洞并使启动在
  `prepare_task_create` 返回 `NoBootImage`（已实测复现）。
- **无大栈帧**：`enumerate_bus` 回调化后探针不再在 2 页服务栈上分配
  `[Option<PciDevice>; 32]`（约 7.5 KiB）。

## 过程中确认的机器事实

1. **QEMU 8.2.2 / pc-i440fx 忽略配置地址端口的字节写**：经 QEMU monitor 直接
   `o /b 0xcf8 0x0c` 后读回 0x00；`o /4 0xcf8 0x80000000` 后 `i /4 0xcfc`
   返回 `0x12378086`。主机侧此前只模拟逐字节写，故 DG-7-1b-1 的字节拆分在真实
   硬件上不可用。
2. 首版探针的 7.5 KiB 设备表会压穿服务栈（与“服务栈 2 页”已知坑一致），改为
   回调后消失。

## QEMU 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，`PCI|` 行逐字节相同：

```text
PCI|probe=1
PCI|dev=00:00.0 ven=8086 dev=1237
PCI|dev=00:01.0 ven=8086 dev=7000
PCI|dev=00:01.1 ven=8086 dev=7010
PCI|dev=00:01.3 ven=8086 dev=7113
PCI|dev=00:02.0 ven=1234 dev=1111
PCI|dev=00:03.0 ven=1af4 dev=1005
PCI|count=6
PCI|virtio=1
PCI|deny=1
PCI|done=1
```

`1af4:1005` 只能来自 `test-pci` 显式插入的 `virtio-rng-pci`；`deny=1` 来自窄能力
对 `0xCFC` 双字读写的两次内核拒绝。

## 新增/修改 host 测试

| 测试 | 覆盖 |
|---|---|
| `kernel::bootstrap::tests::dev_ioport_access_rejects_unknown_width_and_partially_covered_ranges` | 宽度 3/2 拒绝、`0xCFE+4` 与 `0xD00` 越界、窄窗口 `0xCFC+4` 拒绝（均在硬件访问前） |
| `prima-runtime` 既有 10 项 device 测试 | 传输替身改按宽度 1/4 建模；`PortPciConfig` 全流程仍通过 |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime device` | PASS：10 passed | host |
| `cargo test -p prima-x86_64-kernel dev_ioport` | PASS：3 passed | host |
| `cargo test --workspace` | PASS：1366 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、57 文件零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，PCI 行一致 | QEMU |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0；stage1 boot slice 通过 | QEMU（默认镜像） |

## 限制

1. 仅 bus 0、配置机制 #1；不扫桥后总线，无 ECAM/MSI。
2. 只登记 firmware 已赋值 BAR，不分配/重定位；`PciResourceRegistry` 仍不与 MMCONFIG
   或 IOMMU 交互。
3. 无 MMIO 映射、IRQ 绑定、DMA/IOMMU；设备型号策略与 virtio 协议仍缺。
4. 探针依赖“任何活任务可 `dev_ioport_create`”的既有 §15.5 细化；调用者授权
   （谁可创建设备）仍未收紧，DG-7 的授权收口要继续。
5. q35 + intel-iommu、q35 ECAM 与真实磁盘/网卡拓扑未验证。

## 阶段/profile 影响

DG-7-1 从 host 模型推进到真实 QEMU 枚举；默认镜像、既有启动事件与字节端口语义
不变。DG-7 不关闭、不签署 7-F。后继：DG-7-1c MMIO 映射授权（需新映射能力与
BAR→VA 授权），或先补调用者授权与 q35 平台核对。
