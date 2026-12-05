---
id: report-drv3b-virtio-blk-write-flush
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DRV-3b：virtio-blk 写、flush 与越界状态

## 结论与范围

在 [只读见证](2026-12-05-drv3a-virtio-blk-read.md) 之上扩展同一独立设备调用：

1. 以两个 512 B 设备可读数据描述符写扇区 1/2（`VIRTIO_BLK_T_OUT`）；
2. 发送 `VIRTIO_BLK_T_FLUSH` 并在其后读回；
3. 读回扇区 1/2，逐字节核对驱动写入模式（`VIRTIO_BLK_T_IN`，双数据描述符）；
4. 请求容量之上的扇区，设备必须以非 0 状态拒绝。

写、flush 的 `used.len` 都是 1（只有状态字节是设备可写）；双扇区读的
`used.len = 1024 + 1 = 1025`。既有的 `BLK|read=`、`queue=`、`cap=` 行不变。

不覆盖只读设备、写失败/重置恢复、超时、跨 QEMU 持久化与块服务接入。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-user/src/blk_probe.rs` | `written_byte` 模式、`submit_request`（头 + ≤2 数据段 + 状态）、写/flush/读回/越界四段 |
| `xtask/src/main.rs` | `test-blk` 新增四条断言 |

### 请求与完成

| 操作 | 头类型 | 数据段 | 期望状态 | 期望 `used.len` |
|---|---|---|---|---|
| 写扇区 1/2 | 1 (OUT) | 2 × 512 B 设备可读 | 0 | 1 |
| Flush | 4 | 无 | 0 | 1 |
| 读回扇区 1/2 | 0 (IN) | 2 × 512 B 设备可写 | 0 | 1025 |
| 越界读 | 0 (IN) | 1 × 512 B 设备可写 | 非 0 | 不约束 |

头始终是设备可读段；状态始终是设备可写段。越界请求不经过探针的
`sector < capacity` 预检，直接提交给设备，观察其错误状态（QEMU 返回 IOERR=1）。

## 见证

`cargo run -p xtask --features blk-probe -- test-blk` 两轮，`BLK|` 行逐字节一致：

```text
BLK|write=1;st=0;len=1
BLK|flush=1;len=1
BLK|reread=1;len=1025
BLK|bound=1;bst=1
BLK|done=1
```

写后读回的两个扇区与 `written_byte(sector, index)` 全 512 字节匹配；测试盘在
每次 QEMU 运行前由 xtask 重新生成，故两轮结果确定。

**限制说明**：写/flush 成功只证明该次设备调用内的完成语义与数据一致，不是
跨重启持久化证据；`cache=none` 下写直达文件，未测故障介质。

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`；镜像构建需要 `llvm-ar` 在 `PATH`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1381 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo clippy -p prima-user --features blk-probe --all-targets -- -D warnings` | PASS | 探针静态检查 |
| `cargo run -p xtask --features blk-probe -- test-blk` | PASS：两轮，`BLK|` 行一致 | QEMU（独立设备调用） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 未使用只读设备验证写拒绝；未注入写失败或设备重置。
2. 无请求超时状态机；轮询有界，超时只表现为探针失败。
3. 仍是单次在途请求、轮询完成、无 IRQ 与多队列。
4. 未接入块服务或 RedoxFS；`cache=none` 只冻结测试盘语义。

## 阶段/profile 影响

DRV-3 现有只读、写、flush、双扇区读回与越界状态证据；只读设备、故障注入、
超时/重置矩阵与块服务集成仍缺。DRV-3 不关闭，DG-7 不关闭、7-F 不勾选。
