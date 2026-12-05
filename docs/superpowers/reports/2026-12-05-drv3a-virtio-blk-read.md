---
id: report-drv3a-virtio-blk-read
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DRV-3a：virtio-blk 只读扇区见证

## 结论与范围

按 [DRV-0 冻结平台](../specs/2026-12-04-drv0-platform.md) 的独立设备测试调用，
首次在真实 QEMU 内读取一个 virtio-blk 数据盘：

- 独立 QEMU 调用：`virtio-blk-pci`（`disable-legacy=on`，实测 `1af4:1042`）、
  `queue-size=128`、`cache=none`、16 MiB 已知模式 raw 数据盘；启动盘与默认 72 轮
  镜像不变；
- 经授权端口枚举 PCI、映射现代 16 KiB MMIO 窗口、协商 `VIRTIO_F_VERSION_1`、
  建立队列 0 与 4 个单页 DMA 缓冲；
- 以「16 B 请求头（设备只读）+ 512 B 数据（可写）+ 1 B 状态（可写）」三描述符
  链提交 `VIRT_IO_BLK_T_IN`，轮询完成并逐字节核对扇区 0 与 9 的已知模式。

只覆盖只读、单请求、轮询完成；写/flush、容量边界、错误/超时、中断、多队列与
块服务接入未做。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-user/src/blk_probe.rs` | 独立探针：枚举、窗口、协商、队列、DMA、三描述符读请求与模式校验 |
| `prima-user/src/beta.rs`、`lib.rs`、`Cargo.toml` | `blk-probe` 构建特性，BETA 启动早期运行 |
| `xtask/src/qemu.rs` | 16 MiB 测试盘生成器、独立 `run_bios_blk_capture` |
| `xtask/src/main.rs` | `test-blk` 命令与两轮断言 |
| `prima-runtime/src/device/virtqueue.rs` | `MAX_TRACKED_DESCRIPTORS` 64→128（DRV-0 blk 深度）；链遍历去重改为按槽标记 |

### 请求形状

- 头：`type=0`（IN）、`reserved=0`、`sector`（u64 LE），16 B，设备只读；
- 数据：512 B，设备可写，提交前填 `0xCC`，完成后必须是测试盘模式；
- 状态：1 B，设备可写，提交前 `0xFF`，完成后必须为 0；
- `used.len = 512 + 1 = 513`，由混合链只计可写段容量校验。

测试盘每扇区：前 8 字节为 `sector ^ 0xa5a5_5a5a_1234_5678`（LE），其余字节为
`sector * 31 + index`。生成器与探针各自实现同一公式，属独立对照。

## 见证

`cargo run -p xtask --features blk-probe -- test-blk` 两轮，`BLK|` 行逐字节一致：

```text
BLK|probe=1
BLK|id=1af4:1042
BLK|bar=00000000fe000000:0000000000004000
BLK|queue=128
BLK|cap=32768
BLK|read=1;len=513;st=0;stage=10
BLK|done=1
```

- `queue=128`：设备队列深度与 DRV-0 一致；QEMU 默认 256，必须在设备串上显式
  `queue-size=128` 才落在此跟踪范围内。
- `cap=32768`：16 MiB / 512 B。
- `read=1;len=513;st=0`：两个扇区的完成长度、状态字节与数据模式全部成立。

**限制说明**：只读且每次一个在途请求；完成来自轮询而非 IRQ；测试盘由 xtask 每次
运行重新生成，未覆盖跨次持久化。

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`；镜像构建需要 `llvm-ar` 在 `PATH`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1381 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo clippy -p prima-user --features blk-probe --all-targets -- -D warnings` | PASS | 探针静态检查 |
| `cargo run -p xtask --features blk-probe -- test-blk` | PASS：两轮，`BLK|` 行一致 | QEMU（独立设备调用） |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，既有 `PCI|` 行不变 | QEMU（回归） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 无写、flush、只读属性与容量边界/溢出检查；DRV-3 未完成。
2. 无请求超时状态机、错误完成注入或设备重置；错误路径只返回探针失败。
3. 使用轮询而非 IRQ；未接 DG-7-2 的线所有权与风暴预算。
4. 未接入块服务、RedoxFS 或持久化；默认启动路径不含该设备。
5. 驱动侧描述符跟踪上限为 128；net 的 256 深度需另片扩展。

## 阶段/profile 影响

DRV-3 的只读路径已有独立 QEMU 证据；写/flush、边界与故障矩阵、块服务集成与
持久化仍缺。DRV-3 不关闭，DG-7 不关闭、7-F 不勾选。
