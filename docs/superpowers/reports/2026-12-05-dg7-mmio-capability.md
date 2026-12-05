---
id: report-dg7-mmio-capability
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-1c-a：设备范围判别与 MMIO 窗口能力

## 结论与范围

按 [DG-7-1c 契约](../specs/2026-12-05-dg7-mmio-authorization.md) 落地第一片：
设备对象改为显式 `DeviceRange`（I/O 端口 / MMIO / IRQ），设备表移入 arena 以腾出
`BootstrapState` 空间；新增 `SYS_DEV_MMIO_CREATE`（94）铸 MMIO 窗口 Capability，
拒绝非页对齐、零长度与地址加长度溢出。

本片**只铸能力**：没有 `SYS_DEV_MMIO_MAP/UNMAP`（95/96）、没有页表映射、没有 PCD
叶，也没有 guest 调用者。故不产生新的 QEMU 窗口证据，不勾选 7-F。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `DeviceRange::{IoPort,Mmio,Irq}`、`DeviceObject::{kind,covers,covers_mmio,irq}`；`DeviceTable` 移入 `DEVICE_ARENA`；`dev_mmio_create`；`DeviceError::InvalidRange`；`DEVICE_MMIO_RIGHTS` |
| `kernel/src/syscall.rs` | `SYS_DEV_MMIO_CREATE` 分派；`InvalidRange → EINVAL` |
| `prima-abi/src/lib.rs` | 调用号 94 与冻结台账同步 |
| `prima-runtime/src/device.rs` | `Runtime::dev_mmio_create(base, len)` |

### 关键语义

- **种类由范围推出**：审计与能力引用用 `DeviceObject::kind()`，不再用
  `irq.is_some()` 猜 I/O 设备；`covers()` 只对 I/O 窗口为真，`covers_mmio()` 只对
  MMIO 窗口为真且校验 `checked_add`。
- **权限分离**：MMIO 使用 `DevMMIOR`/`DevMMIOW`（既有 `DeviceKind::MmioRegion`
  的允许集），不与端口 `DevIORead`/`DevIOWrite` 混用。
- **构造约束**：`len == 0 → EmptyRange`；`base`/`len` 非 4 KiB 对齐或和不溢出失败
  → `InvalidRange`；均在取槽/铸能力前拒绝。
- **空间腾挪**：`DeviceTable` 从 `BootstrapState` 内联移入 arena，`BootstrapState`
  由 13312 B 降到 13128 B；设备条目可放 `DeviceRange` 而不再撞 13 KiB 守卫。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `dev_mmio_create_mints_a_page_aligned_window_and_rejects_bad_ranges` | 窗口能力种类/范围/子窗口；越界、零长、未对齐与溢出拒绝；端口路径不认 MMIO；权限集 |

既有 I/O 端口与 IRQ 测试改用 `DeviceRange` 断言，行为不变。

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1367 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，PCI 行一致 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0；stage1 boot slice 通过 | QEMU（默认镜像） |

## 已知反例与纠正

- 首版 `DEVICE_MMIO_RIGHTS` 复用 `DevIORead/DevIOWrite`，被 `rights::well_typed`
  拒绝，`dev_mmio_create` 返回 `CapacityExceeded`（错误映射掩盖了真正原因）。
  按 `ObjectKind::Device(MmioRegion)` 的允许集改为 `DevMMIOR/DevMMIOW` 后通过。
- 首版测试断言“未对齐的子窗口不可覆盖”与 `covers_mmio` 的“仅判包含”语义不符；
  已改为只断言包含/越界，对齐留给映射片（1c-b）。

## 限制

1. 无映射/解除映射：`SYS_DEV_MMIO_MAP/UNMAP` 未实现，窗口能力当前无消费者。
2. 无 guest 证据：默认镜像与 `test-pci` 不调用 94，只有 host 测试。
3. **授权债务**：与 `dev_ioport_create` 一样只校验活动 Task，任何进程仍可铸任意
   物理窗口；设备授权收口未完成。
4. 无 IOMMU/DMA/MSI/缓存策略选择。

## 阶段/profile 影响

DG-7-1c 设计冻结并交付能力片；DG-7 不关闭、7-F 不勾选。后继 1c-b：页对齐映射、
PCD 叶、记录 arena 与 fork/exec/destroy 义务；其后 1c-c 用 `virtio-rng` BAR 做
guest 见证。
