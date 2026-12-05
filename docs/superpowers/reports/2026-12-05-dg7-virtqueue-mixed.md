---
id: report-dg7-virtqueue-mixed
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-3c：设备可读描述符与混合方向链

## 结论与范围

在 [描述符链](2026-12-05-dg7-virtqueue-chain.md) 的 `WRITE` 链之上增加方向区分：

- `submit_chain_mixed` 接受 `(address, len, writable)`；设备只读段不置 `VIRTQ_DESC_F_WRITE`；
- 完成校验只把可写段的长度累加进容量，`used.len` 不得超过可写总量；
- `submit_chain` 保持全可写的既有语义，内部复用同一分配/发布路径。

QEMU 用 `virtio-rng` 提交「只读 8 字节头 + 可写 8 字节尾」的混合链，设备只写回
可写段，`used.len = 8`。既有的 `PCI|chain=`、`PCI|vq=`、`PCI|rst=` 行不变。

不覆盖间接描述符、多队列与设备可读段的协议解析（如 virtio-blk 请求头）。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/device/virtqueue.rs` | `submit_chain_mixed`、方向位写入、按可写段累加完成容量 |
| `prima-user/src/pci_probe.rs` | `virtio-rng` 混合链请求与 `PCI|mix=` 行 |
| `xtask/src/main.rs` | `test-pci` 新增 `PCI|mix=` 断言 |

### 语义

- **标志**：可写段置 `WRITE`；设备只读段标志为 0；非末项一律附加 `NEXT`。
- **完成**：遍历链时只对带 `WRITE` 的描述符累加容量；`used.len` 超过可写总量即
  `EINVAL`，链不消费。
- **兼容**：`submit_chain` 等价于每段 `writable = true`，既有测试与
  `virtio-rng` 全可写链结果逐字节不变。

## 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，新增行逐字节一致：

```text
PCI|mix=1;mlen=8
```

`mlen=8` 证明 `used.len` 只计可写段的 8 字节，而不是整链的 16 字节。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `mixed_chain_counts_only_device_writable_bytes` | 只读段无 `WRITE` 位、末段可写无 `NEXT`、完成 8 字节、`len=9` 被拒 |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1381 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，含 `PCI|mix=` 行 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 只验证方向位与完成计量；设备可读段的协议内容（virtio-blk 请求头等）未实现。
2. 链仍要求连续槽位，无间接描述符与多队列。
3. QEMU 混合链不跨环尾；环回由 host 测试覆盖。

## 阶段/profile 影响

DG-7-3 现覆盖全可写链与混合方向链；间接描述符、多队列与真实非法完成注入仍缺，
DG-7 不关闭、7-F 不勾选。
