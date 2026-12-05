---
id: report-dg7-virtio-reset
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-4a：virtio 复位、重新协商与旧完成拒绝

## 结论与范围

在 [队列校验](2026-12-05-dg7-virtqueue.md) 之上补设备复位路径：`VirtQueue`
新增 `reset`（清空在途槽、清零 avail/used idx、递增代次）与 `reprogram`
（重写三个环地址并启用，队列大小变化即拒绝）。BETA 探针执行：

1. 设备 `device_status = 0`；
2. 队列 `reset` → 重新协商 `VIRTIO_F_VERSION_1` → `reprogram` → `DRIVER_OK`；
3. 向 used 环注入一条**迟到的旧代次完成**（`id` 在范围内但未提交）→ `poll`
   返回 `EINVAL`；
4. 再次清零队列状态并提交一个新请求 → 正常完成。

不覆盖真实设备复位竞争、超时错误状态、驱动崩溃重绑；DG-7-5 仍独立。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/device/virtqueue.rs` | `common/phys` 字段、`generation`、`reset`、`reprogram`、host 复位测试 |
| `prima-user/src/pci_probe.rs` | 协商函数复用；复位→重协商→旧完成注入→新请求 |
| `xtask/src/main.rs` | `test-pci` 新增 `PCI|rst=` 断言 |

### 语义

- **reset**：仅当设备已停止时调用；丢弃全部 in-flight 标记，清零 avail/used idx，
  `generation += 1`。旧代次的完成不再对应任何 in-flight 槽。
- **reprogram**：重新选择队列 0、校验 `queue_size` 未变、写入 desc/avail/used
  guest physical、使能队列。大小变化视为 `EINVAL`。
- **旧完成拒绝**：`poll` 校验 `id < size` **且**该槽仍 in-flight。复位后即使 `id`
  在范围内，未提交槽的完成也返回 `EINVAL` 且不推进消费计数。
- **恢复**：再次 `reset` 清零 idx 与在途状态后，新描述符可正常发布并完成。

## 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，新增行逐字节一致：

```text
PCI|rst=1;rbad=1;reok=1
```

- `rst=1`：设备复位、队列 reset/reprogram、重新协商与 `DRIVER_OK` 全部成立。
- `rbad=1`：复位后注入的旧代次完成被拒绝（`EINVAL`）。
- `reok=1`：清零队列状态后的新请求完成，`id`/`len` 匹配。

**限制说明**：旧完成由驱动直接写入 used 环模拟，不是真实设备在复位竞争窗口中
产生的完成。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `reset_discards_stale_completions_and_rearms_the_queue` | 旧代次在途完成拒绝、reset 清空与 generation 递增、新请求完成 |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1376 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，含 `PCI|rst=` 行 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 未制造真实设备复位与在途完成的竞争；旧完成注入由驱动完成。
2. 无显式请求超时状态机；轮询仍有界但超时只表现为未完成。
3. `generation` 只用于驱动/审计区分轮次，不是内核持久 epoch。
4. 驱动崩溃、重新绑定与旧授权失效仍属 DG-7-5。

## 阶段/profile 影响

DG-7-4 的复位、重协商与旧完成拒绝已有 host + QEMU 证据；真实竞争、错误完成
注入与恢复矩阵仍未做，DG-7 不关闭、7-F 不勾选。
