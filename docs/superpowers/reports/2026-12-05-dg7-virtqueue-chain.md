---
id: report-dg7-virtqueue-chain
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-3b：virtio 描述符链与整链完成校验

## 结论与范围

在 [队列校验](2026-12-05-dg7-virtqueue.md) 的单描述符队列之上增加 `NEXT` 链：

- `VirtQueue::submit_chain` 从游标起分配一条**连续**（按 `% size` 环回）的
  `WRITE` 描述符链，`next` 指向下一槽；整链要么全部分配，要么返回 `EAGAIN`；
- 完成只认**头描述符**；中间槽、自环/坏连接、重复访问与 `len` 超过整链容量都
  返回 `EINVAL`，且不推进消费计数；
- 完成头描述符时一次释放整条链；`available()` 改为从游标起的最长连续空闲数。

QEMU 见证用 `virtio-rng` 提交两个 8 字节描述符的链，设备写回 `len=16` 并只以头
下标完成。既有的 `PCI|vq=`、`PCI|rst=` 行逐字节不变。

不覆盖设备可读（非 `WRITE`）描述符、间接描述符、多队列、MSI 与真实非法完成注入。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/device/virtqueue.rs` | `next_desc` 游标、`chain_len` 头表、`submit_chain`、整链 `poll` 校验与释放 |
| `prima-user/src/pci_probe.rs` | `virtio-rng` 双描述符链请求与 `PCI|chain=` 行 |
| `xtask/src/main.rs` | `test-pci` 新增 `PCI|chain=` 断言 |

### 语义

- **分配**：`[head, head+count)` 按 `% size` 环回；任一槽在途即 `EAGAIN`，不写任何
  描述符、不推进游标。
- **描述符**：`addr/len/WRITE` 与非末项的 `NEXT+next`；末项不置 `NEXT`。
- **完成**：used `id` 必须是链头（`chain_len > 0`）；遍历链时校验槽在途、无重复、
  `NEXT` 标志与末项一致、`next < size`，并累加容量；`used.len` 不得超过总容量。
  校验全部通过后才释放整链并推进 `used_seen`。
- **背压**：`available()` 是从当前游标起可用的连续槽数，即单次可提交的最大链长。

## 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，新增行逐字节一致：

```text
PCI|chain=1;clen=16
```

- `chain=1`：两个 8 字节描述符的链被设备接受，完成 `id` 等于头下标。
- `clen=16`：`used.len` 为整链写入总量，而非单描述符长度。

**限制说明**：QEMU 链从游标 0 开始，不跨环尾；环回与坏连接由 host 测试覆盖。
`virtio-rng` 只写数据缓冲，因此链中全部描述符都是 `WRITE`。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `descriptor_chain_completes_as_one_request_and_releases_every_slot` | 双描述符链以头完成、`len` 为总长、整链释放；中间槽完成被拒 |
| `descriptor_chains_wrap_reject_bad_links_and_never_partially_allocate` | 链跨环尾、自环拒绝、超容量 `len` 拒绝、冲突链整体 `EAGAIN` 不写描述符 |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1380 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，含 `PCI|chain=` 行 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 只支持 `WRITE` 描述符链；设备可读头部（如 virtio-blk 请求头）需要相反的
   `WRITE` 位语义，留给协议切片。
2. 链分配要求连续槽位；空闲碎片化时即使总数足够也可能 `EAGAIN`，是确定的背压。
3. 不支持间接描述符与多队列。
4. 非法完成仍由驱动侧注入 used 环模拟，不是真实设备错误完成。

## 阶段/profile 影响

DG-7-3 的描述符链已有 host + QEMU 证据；设备可读描述符、间接描述符、多队列与
真实非法完成注入仍缺，DG-7 不关闭、7-F 不勾选。
