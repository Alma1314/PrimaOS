---
id: report-dg7-virtqueue
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-3a：virtio 队列校验与背压

## 结论与范围

新增受限 `VirtQueue`（`prima-runtime/src/device/virtqueue.rs`）：只做队列 0、
单描述符请求、最多 64 个槽。它在驱动侧落实 DG-7-0 的队列义务：

- **槽位复用**：描述符槽在其 used 完成被消费前不得复用；队列满返回 `EAGAIN`，
  不覆盖未消费项。
- **完成校验**：used 环的 `id` 必须在队列范围内且对应已提交描述符，`len` 不得超过
  描述符长度，`used idx` 跃迁不得超过队列大小；非法完成返回 `EINVAL` 且不推进
  消费计数。
- **顺序**：发布 avail idx 前 release fence，读取 used 完成前 acquire fence。

BETA 探针用该队列对 `virtio-rng` 做单请求、填满（8/8）、第 9 个请求拒绝、
全部完成后复用两个槽，共 10 次完成且无非法完成。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/device/virtqueue.rs` | `VirtQueue`/`Completion`、队列 0 编程、`submit`/`poll`/`notify`、槽位与完成校验、host 测试 |
| `prima-runtime/src/device.rs` | 导出 `VirtQueue`/`Completion`/`MAX_TRACKED_DESCRIPTORS` |
| `prima-user/src/pci_probe.rs` | 单请求 + 填满/拒绝/回收/复用两槽；`PCI|vq=` 见证 |
| `xtask/src/main.rs` | `test-pci` 新增 `PCI|vq=` 断言 |

### 语义

- `submit(device_addr, len)`：`len > 0`；槽位 = `avail_idx % queue_size`；若该槽仍在
  flight 返回 `EAGAIN`。写描述符（`WRITE` 标志）、avail 环项，置 in-flight，
  release fence 后发布 `avail_idx + 1`。
- `poll()`：读 used idx；跃迁为 0 返回 `None`，大于队列大小即 `EINVAL`。按
  `used_seen % size` 取完成项，校验 `id < size`、槽仍 in-flight、`len ≤ 描述符 len`；
  通过后清 in-flight 并推进 `used_seen`。
- **背压**：`available()` 暴露空闲槽；`submit` 满时拒绝而不是覆盖。
- 队列大小超过 64 时构造失败（`EINVAL`），避免无界内部记录。

## 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，新增行逐字节一致：

```text
PCI|vq=10;vfull=1;vbad=0
```

- `vfull=1`：8 个槽全部占用后第 9 个提交被 `EAGAIN` 拒绝。
- `vq=10`：8 个填入请求 + 2 个复用槽请求全部完成。
- `vbad=0`：所有完成的 `id` 在范围内、互不重复、`len == 16`。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `submit_validates_completions_and_refuses_slot_reuse_while_in_flight` | 两槽填满、第三提交 `EAGAIN`、完成消费后槽复用、越界 `id` 拒绝 |
| `completion_longer_than_the_descriptor_is_rejected` | `len` 超过描述符长度拒绝 |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1375 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，含 `PCI|vq=` 行 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 只支持队列 0 与单描述符；`NEXT` 链、循环/越界链校验、`EVENT_IDX` 与队列重置未做。
2. 队列上限 64 个被跟踪槽；更大队列须扩容内部记录。
3. 槽位按 avail 顺序复用：若队首槽仍在 flight，即使其它槽空闲也返回 `EAGAIN`
   （保守背压，不覆盖在途描述符）。
4. QEMU 设备的完成按序发生；乱序完成的复用路径只有 host 状态机测试，未在机器上
   强制乱序。
5. 未接 IRQ/MSI 完成通知；轮询仍是有界的（2,000,000 次/请求）。

## 阶段/profile 影响

DG-7-3 的队列满、完成范围与槽位复用已有 host + QEMU 证据；描述符链、非法完成
注入、重置竞争与驱动崩溃恢复仍未做，DG-7 不关闭、7-F 不勾选。
