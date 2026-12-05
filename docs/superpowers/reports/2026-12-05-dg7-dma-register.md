---
id: report-dg7-dma-register
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-2b：DMA 缓冲登记

## 结论与范围

按 [DG-7-2 契约](../specs/2026-12-05-dg7-irq-dma-contract.md) 落地 DMA 缓冲登记：
`SYS_DEV_DMA_REGISTER`（97）/`SYS_DEV_DMA_UNREGISTER`（98）。调用者把**已创建的
Segment 区段**登记为 DMA 缓冲；内核逐帧校验物理连续，固定方向，发布单调代次，
返回 guest physical 基址。无 IOMMU，故不宣称隔离——设备看到的是真实物理地址。

登记存活时 `memseg_destroy` 返回忙碌；同一 Segment 每个属主只允许一条登记；
非 boot 映像任务（沿用 1c-d 授权）返回 `EACCES`；任务退出删除登记。缓冲的
vspace 映射仍由调用者用既有 `memseg_map` 建立。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-abi/src/lib.rs` | 97/98 常量与冻结台账 |
| `kernel/src/bootstrap.rs` | `DmaDirection`/`DmaRegistration`/`DmaRegistrations`（arena，8 条）、`dev_dma_register/unregister`、连续校验、`memseg_destroy` 忙碌门、`teardown_vspace` 清理 |
| `kernel/src/syscall.rs` | 97/98 分派、`dma_errno`、回执 `{phys, pages, epoch}`；回执写失败回滚登记 |
| `prima-runtime/src/device.rs` | `DmaDirection`、`DmaBuffer`、`dev_dma_register/unregister` |
| `prima-user/src/pci_probe.rs` | BETA 探针：1 页段登记 → 重复/销毁忙碌反例 → 映射写读 → 解除 → 销毁 |

### 关键语义

- **物理连续**：登记接受已存在的 Segment 区段，逐帧比较 `frame[i] == base + i*4K`；
  不连续 `EINVAL`。专用连续 run 分配器未引入；1 页缓冲天然满足，多页缓冲须由
  调用者用连续段。
- **方向固定**：0=ToDevice、1=FromDevice、2=Both；登记后不可改向，非法值 `EINVAL`。
- **独占**：同一 Segment 每个属主一条登记，重复 `EAGAIN`；登记存活时销毁 Segment
  返回 `EACCES`（沿用 `StillMapped`），须先解除登记。
- **epoch**：登记单调递增；重新登记发布新代次，旧代次记录在解除/退出后失效。
- **任务退出**：`teardown_vspace` 删除该属主登记；Segment 帧仍按显式
  `memseg_destroy` 生命周期回收，本片不移交该模型。

## 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，新增行逐字节一致：

```text
PCI|dma=1;ddup=1;dbusy=1;drd=1;dunreg=1;ddrop=1
```

- `dma=1`：1 页 Segment 登记成功，`phys` 非零且 4 KiB 对齐，`pages=1`。
- `ddup=1`：同段重复登记被拒（`EAGAIN`）。
- `dbusy=1`：登记存活时 `memseg_destroy` 被拒。
- `drd=1`：`memseg_map` 后写读 64 位魔数一致。
- `dunreg=1`：解除登记成功；`ddrop=1`：随后 `memseg_destroy` 成功。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `dma_registration_requires_authority_and_contiguous_segments` | 连续两页登记与物理基址、重复 `EAGAIN`、销毁忙碌、解除后再解除 `ENOENT`、非 boot 任务 `EACCES`、带空洞段 `EINVAL`、越界与非法方向 |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1372 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，含 `PCI|dma=` 行 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 无专用连续分配器：多页缓冲要求调用者已有连续 Segment；不连续即拒绝。
2. 无 IOMMU/弹跳缓冲，设备可访问登记之外的物理内存；不宣称隔离。
3. 方向是驱动/设备协议义务，内核不逐访问拦截。
4. 设备静默门尚未绑定到设备（2c）；当前依赖驱动释放顺序，任务退出只删登记。
5. 无 MSI、IRQ 预算与队列协议；DG-7-2 未关闭。

## 阶段/profile 影响

DMA 缓冲的登记、方向、独占与销毁顺序已有 host + QEMU 证据；下一步 2c 用该登记
搭建 virtio-rng 队列并读随机字节，随后 2d 补 IRQ 风暴预算。DG-7 不关闭、7-F
不勾选。
