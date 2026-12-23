---
id: report-dg7-virtio-rng
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-2c：virtio-rng 队列见证

## 结论与范围

第一个真实 virtio 设备事务：BETA 探针经已授权的 MMIO 窗口与
[DMA 登记](../specs/2026-12-05-dg7-irq-dma-contract.md)驱动 `virtio-rng-pci`
队列 0。接受 `VIRTIO_F_VERSION_1`，用四个单页 DMA 缓冲分别放 desc/avail/used/data，
把 guest physical 地址写入 common config，`DRIVER_OK` 后发布描述符、notify 并
轮询 used ring，取回 16 字节随机量。完成后复位设备并按
“复位 → 解除 DMA → 解除 MMIO → 销毁窗口”回收。

不接 IRQ/MSI（轮询完成），不覆盖队列满/多描述符/重置竞争；DG-7-3 的队列校验
与背压仍缺。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-x86_64-ostd/src/mm.rs` | `read_u16`/`write_u16`（MMIO 半字） |
| `prima-runtime/src/memory.rs` | `read_user_u8/u16`、`write_user_u8/u16/u32`；对齐/溢出拒绝的 host 测试 |
| `prima-user/src/pci_probe.rs` | `virtio_rng`：状态协商、4 页 DMA（方向固定）、队列编程、notify、轮询 used |
| `xtask/src/main.rs` | `test-pci` 新增 `PCI|rng=` 断言 |

### 语义与顺序

1. PCI 命令寄存器置 MEM+BUS MASTER；`base`/`size` 来自已枚举的 64 位 BAR4。
2. `device_status=0` 复位 → `ACKNOWLEDGE|DRIVER`；读高 32 位特征确认
   `VIRTIO_F_VERSION_1`（bit 32），只接受该特征；写 `FEATURES_OK` 并回读确认。
3. `queue_select=0`，读 `queue_size`（QEMU 8.2 `virtio-rng-pci` 为 8）；
   desc/avail 方向 `ToDevice`、used/data 方向 `FromDevice`，各一页。
4. `queue_desc/avail/used` 写 guest physical；`queue_enable=1`；`DRIVER_OK`。
5. 描述符 0 指向 data（`WRITE` 标志，len 16）；avail idx=1；release fence 后
   写 notify（队列 0 偏移 0）。
6. 有界轮询 used idx == 1（2,000,000 次），acquire fence 后读 used len。
7. 复位设备，再依次解除 DMA 登记、解除 MMIO 映射并销毁窗口。

## 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，PCI 行逐字节相同：

```text
PCI|rng=1;rq=8;rlen=16;rok=1
```

- `rng=1`：`FEATURES_OK` 回读成立。
- `rq=8`：队列 0 的 `queue_size`。
- `rlen=16`：设备经 DMA 写入 used ring 的长度（等于请求长度）。
- `rok=1`：used idx 前移且长度匹配。

随机字节内容不打印，避免两轮比较依赖熵源。

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1372 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，含 `PCI|rng=` 行 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 仅轮询完成；无 MSI/MSI-X、无中断通知与风暴预算（2d）。
2. 单队列、单描述符、固定 16 字节；队列满、环绕、非法完成与背压未覆盖（DG-7-3）。
3. 无 IOMMU，DMA 缓冲直接暴露物理地址；不宣称隔离。
4. 复位后未验证设备 DMA 静默的硬件指示，只按“复位 → 解除”顺序回收。
5. 仅接受 `VIRTIO_F_VERSION_1`；其他特征、共享队列与多设备未验证。

## 阶段/profile 影响

DG-7-2 的 DMA 登记与一个真实 virtio 事务已有机器证据；IRQ 风暴预算、队列校验、
重置竞争与驱动崩溃恢复仍未做，DG-7 不关闭、7-F 不勾选。
