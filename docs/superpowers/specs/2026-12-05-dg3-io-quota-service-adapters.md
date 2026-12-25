---
id: spec-dg3-io-quota-service-adapters
kind: specification
authority: scoped-design-contract
status: working-contract-scoped-validation
lifecycle: current
updated: 2026-12-05
---

# DG-3-4：网络服务配额与块 I/O 适配契约

## 问题与范围

[DG-3 host 记账契约](2026-12-05-dg3-io-quota-host-model.md)只冻结了账本语义，尚未进入
服务路径。本契约把同一单位/归属/局部-全局判据接到：

1. `prima-user/src/network.rs` 的原生 UDP 服务：按 Process 域计网络线字节与报文；
2. `prima-runtime/src/device/quota.rs` 的块请求适配：按受理域计在途磁盘字节与请求数。

默认服务行为不变：网络配额由调用方显式启用；块适配是新接口，未被任何驱动调用。
不改内核、ABI、`blk_probe`、服务管理器的默认构造或启动事件。

## 状态与决定

- **状态**：scoped working contract；host 测试已覆盖，未接真实设备/QEMU。
- **网络 opt-in**：`Network::new()` 构造禁用配额的 `NetworkQuota`；
  `Network::with_network_quota(IoQuotaLimits)` 或 `enable_network_quota` 显式启用。
  没有新增 Cargo feature（Cargo.toml 不在本切片归属内），opt-in 是运行时构造选择。
- **网络账号容量**：`MAX_SERVICE_QUOTA_DOMAINS = 32`，与 `MAX_OWNERS` 对齐；每次发送
  至多一个在途预留，由 `Sending` 自带回执，不需要通用租约表。
- **全局策略（服务局部）**：网络服务的全局耗尽只拒绝本次预留，**不锁存进程级
  fail-stop**。ring3 服务没有停机权威，全局满时其它域必须能完成在途发送、执行退出
  清理，并在容量释放后继续；否则一个域的压力会永久锁死无关域。错误仍区分
  `GlobalExhausted` 与 `DomainExhausted`，但服务线协议沿用既有 `ENOSPC`。
  内核面向的锁存语义保留在 `IoQuotaLedger`，两者不混用。
- **块适配**：`IoQuotaLedger::admit_block/settle_block` 固定提交与完成映射；不改变
  既有 `IoQuotaLedger` 的锁存/转移语义。

## 成功与失败契约

### 网络服务

| 事件 | 计量 |
|---|---|
| `SENDTO_BEGIN`（len ≤ 64、目标端口非零） | 以 `SENDTO_BEGIN` 所属 Process cookie 为域，预留 `wire_bytes = len`、`packets = 1`；先于自动 bind 等副作用；拒绝返回 `ENOSPC` 且不产生发送状态 |
| `SENDTO_END` 且数据完整、目标队列可入 | 入队即完成点：释放在途预留并结算实际 `len` 字节与 1 报文 |
| `SENDTO_END` 数据不完整 / 队列满 | 释放预留，返回既有 `EINVAL` / `ENOSPC` |
| `SENDTO_END` 无接收者（当前静默丢弃） | 释放预留，不记已发送量 |
| `drop_client` / `release_owner` 撤销在途发送 | 释放该发送的预留；异常退出不泄漏配额 |
| `RECVFROM` / 接收交付 | 本片不向接收域收费；同一报文不重复计全局量。方向分离留待真实 NET |

同域多个 Task 共用 Process cookie 额度；完成或失败后额度立即可复用。内核域 0
在本服务不会出现（Process cookie 校验非零），适配器仍按全局账本规则豁免其每域上限。

### 块 I/O 适配

| API | 语义 |
|---|---|
| `admit_block(domain, bytes)` | `DiskBytes = bytes`、`DiskRequests = 1`；域在提交时快照 |
| `settle_block(lease, Completed(actual))` | 实际字节须 ≤ 预留；短完成只结算 `actual`；超过预留返回 `InvalidActual` 且租约保持 |
| `settle_block(lease, Failed/Cancelled)` | 释放预留，记失败/取消，不结算字节 |
| 设备复位/超时无完成 | **不调用** `settle_block`；由拆除路径显式 `cancel` 或 `reclaim_domain` 回收，符合“超时未 DMA 不静默退费” |

`Completed` 的 `actual`：读请求用设备写回长度，写请求用已提交数据长度；不得用
设备 `used.len`（写完成常为 0）冒充写字节数。

### 归属与边界

- 网络归属是认证 Process cookie（`ensure_owner` 保存的进程身份），不是 Task cookie；
  发送在 `BEGIN` 快照，客户端死亡/进程退出按快照释放。
- 块归属在 `admit_block` 时快照；本适配不提供中途转移。
- Task/Capability/映射页/Segment/IPC/Gate 配额、磁盘已分配块（DG-4）与真实设备
  完成点均不在本契约内。

## 实现与跨层影响

- `prima-runtime/src/device/quota.rs`：新增 `NetworkQuota`、`NetworkCharge`、
  `NetworkQuotaUsage`、`MAX_SERVICE_QUOTA_DOMAINS`、`BlockIoOutcome` 与
  `IoQuotaLedger::{admit_block, settle_block}`；`IoQuotaLimits::ZERO` 供禁用态占位。
- `prima-runtime/src/device.rs`：新增公开导出。
- `prima-user/src/network.rs`：`Network` 增加默认禁用的 `quota` 字段；`Sending` 保存
  预留回执；BEGIN/END、`drop_client`、`release_owner` 接入；新增 opt-in 构造与三个
  只读访问器。
- 未改 `prima-user/src/servicemgr.rs` 的 `NetState::new()`，默认路径与既有冻结事件不变。
- 栈影响：`Network` 增加约 1.4 KiB 配额表，`Sending[18]` 增加约 0.6 KiB；管理器入口帧超过
  20 KiB，8 页（32 KiB）栈在 `read_image_directory` 调用期溢出，已随启动修复扩为 16 页
  （64 KiB；监督者栈同步），并由 QEMU 滴定确认。

## 验证与反例

- `prima-user` 网络服务测试：
  - 默认 `Network::new()` 配额禁用；
  - 单域在途耗尽只拒该域，另一域发送成功，完成后同域恢复；
  - 全局线字节耗尽拒绝无关域的新发送，但非配额操作与该域已有在途发送继续，
    容量释放后新发送恢复（不锁存）；
  - 进程退出与客户端丢弃释放在途预留。
- `prima-runtime` 适配器测试：
  - `NetworkQuota` 禁用空操作、局部/全局区分、报文与线字节独立、内核域豁免、
    全局拒绝不锁存；
  - `admit_block/settle_block` 短完成结算、失败/取消各退费一次、超预留拒绝、
    设备复位按域回收。
- 真实网络/块设备、驱动接线与 QEMU 证据不在本片；不得把 host 结果外推为设备隔离。

## 兼容偏差与后继

- 网络服务全局策略偏离内核面向账本的“锁存 fail-stop”，按服务可用性要求改为
  不锁存拒绝；若组织级要求服务也停机，需显式裁决并改测试。
- 数值（每域/全局字节与报文）未冻结；真实链路字节含协议头/重传，当前内存服务
  只有应用长度。
- 接收方向、共享缓冲内存、重传与背压未计费。
- 块适配尚未接入 `blk_probe`/块服务；接线建议见
  [块适配报告](../reports/2026-12-05-dg3-block-quota-adapter.md)。
- 不勾选 7-C；不改变阶段状态。
