---
id: spec-dg3-io-quota-host-model
kind: specification
authority: scoped-design-contract
status: working-contract-scoped-validation
lifecycle: current
updated: 2026-12-05
---

# DG-3-4：磁盘/网络 I/O 配额的 host 记账契约

## 问题与范围

[DG-3 配额契约](2026-12-03-dg3-quota-audit.md#后继冻结口径2026-12-04)冻结了磁盘空间、
I/O 请求与带宽的单位、归属和准入原则，但设备完成点依赖 DRV-1/3（块）与 DRV/NET。
在真实驱动、内核接线和 QEMU 计量就绪前，需要一个**最小、可测试的 host 记账模型**，
把“受理 → 在途 → 完成/失败/取消/回收 → 转移”的状态机与局部/全局耗尽判据固定下来，
供后继块与网络服务复用，而不是先放置永远为零的生产计数器。

本契约覆盖：

- 按域（owner）快照的在途用量：磁盘字节、磁盘请求数（IOPS）、网络线字节、网络报文数；
- 网络应用有效字节的单独记录（不占配额）；
- 准入、原子拒绝、完成结算、失败/取消退费、异常退出回收、显式额度转移；
- 局部耗尽与全局 fail-stop 的区分。

非目标：不实现文件系统已分配块配额（DG-4）、不实现物理周期补给/公平调度、
不新增 syscall/ABI、不改内核配额路径、不接入 DMA/IRQ/设备队列、不改
`prima-user` 驱动或 `blk_probe`。

## 状态与决定

- **状态**：scoped working contract；host 模型已实现并有反例，未接线，不构成
  DG-3-4 或 7-C 的完成声明。
- **决定对象**：`prima-runtime/src/device/quota.rs` 与公开导出
  `prima_runtime::device::{IoQuotaLedger, IoQuotaLimits, IoRequest, IoActual, IoLease,
  IoDimension, IoQuotaError, IoStats, KERNEL_DOMAIN, MAX_IO_DOMAINS, MAX_IO_LEASES}`。
- 生产容量、每域数值和补给周期尚未冻结；`MAX_IO_DOMAINS=16`、`MAX_IO_LEASES=64`
  只是 host 反例的边界，不是 ABI 或容量承诺。

## 成功与失败契约

### 维度与单位

| 维度 | 单位 | 归属 | 说明 |
|---|---|---|---|
| `DiskBytes` | 在途磁盘传输字节 | 受理时快照的发起域 | 不是文件系统已分配块；块分配属 DG-4 |
| `DiskRequests` | 一次已受理请求计 1 | 同上 | IOPS 预算，与字节预算独立 |
| `NetWireBytes` | 在途网络线字节（含头/重传） | 同上 | 调用者在准入时给出线量 |
| `NetPackets` | 一个在途网络报文 | 同上 | 与线字节预算独立 |
| `net_payload_bytes` | 应用有效字节 | 同上 | **只记录、不占配额**，与契约“线量/有效字节分别记录”一致 |

内核域 `KERNEL_DOMAIN = 0` 不受 `per_domain` 上限，但仍计入全局用量。用户域 id ≥ 1。

### 状态迁移

- `admit(domain, request)`：先检查 fail-stop，再对**全部维度**做全局预检（任一不足即
  `GlobalExhausted` 并锁存 fail-stop），再做每域预检（内核域跳过；不足即
  `DomainExhausted`），最后才分配租约并记账。任一失败不产生部分扣费。
- `complete(lease, actual)`：校验 `actual` 每维不超过受理预留（否则 `InvalidActual`，
  状态不变），退还全部预留，按实际量累计 `completed_requests` 与 settled 统计。
  短写/短读只结算实际量。
- `fail(lease)` / `cancel(lease)`：退还全部预留，只记对应计数；不结算字节。
- `reclaim_domain(domain)`：域异常退出时回收该域全部在途租约，退还配额并记
  `abandoned_requests`；不计完成/失败，其它域不受影响。
- `transfer_lease(lease, to)`：显式转移在途归属。接收域（非内核）必须对请求每个维度
  都有余量；不足则 `DomainExhausted`，双方账目不变。成功时原域用量下降、目标域上升，
  全局用量不变（守恒）。完成结算计入转移后的域；已受理统计留在原域。

租约只能结算/退费一次；二次调用返回 `UnknownLease`。

### 错误与判据

| 错误 | 含义 | 是否锁存 fail-stop | 其它域进展 |
|---|---|---|---|
| `DomainExhausted { domain, dimension }` | 局部耗尽，全局仍有余额 | 否 | 必须继续 |
| `GlobalExhausted { dimension }` | 真正全局不足 | 是，后续新请求 `FailStopped` | 不再受理新请求 |
| `FailStopped` | 已锁存全局故障 | — | — |
| `DomainTableFull` / `LeaseTableFull` | host 模型槽位不足 | 否 | 模型限制，不是设备配额 |
| `UnknownLease { id }` | 租约已结算/回收 | 否 | — |
| `InvalidActual` | 实际量超过预留 | 否 | 状态不变 |
| `EmptyRequest` | 请求不占任何配额 | 否 | — |

全局检查先于每域检查：全局满不得被报告成局部隔离成功；局部拒绝不得置 fail-stop，
释放后同域必须恢复。

### 与既有配额的归属边界

- Task、Capability、映射页、Segment 帧、IPC 队列、Gate：仍由内核 STAB-4a..4f 计数，
  本账本不替换、不重复登记。
- 文件系统已分配块（磁盘空间）：DG-4/FS-R3 的前置，本模型只数设备在途 I/O 字节。
- 共享缓冲内存：按分配者计入既有内存维度；本模型不另计。
- 真实完成点、DMA、超时与设备重置：DRV-1/3（块）、DRV/NET（网络）；本模型没有这些
  完成点，也不声称计量。

## 实现与跨层影响

- 新增 `prima-runtime/src/device/quota.rs`，`device.rs` 仅增加 `mod quota` 与公开导出。
- 纯 `no_std`、零 `unsafe`、固定数组、无分配；不调用任何 syscall。
- 全局用量与每域用量分别维护，退费同时递减；域槽/租约槽耗尽与配额耗尽使用不同错误。
- **域槽回收**：域槽满时，准入复用“全部维度在途用量为零”的闲置槽，并重置该槽的
  per-domain stats；`reclaim_domain` 后用量归零即可被复用。只有全部槽都有非零在途
  用量时才返回 `DomainTableFull`。全局累计统计不随槽复用丢失。
- 未修改能力模型、任务模型、VFS、内核或用户驱动。ABI 不变。

## 验证与反例

host 集成测试 `prima-runtime/tests/dg3_io_quota.rs`（10 项）：

1. 磁盘/网络各维度独立扣费与结算；短完成只结算实际字节；有效字节单独记录。
2. 单域耗尽只拒绝该域、不锁存，另一域继续；释放后原域恢复。
3. 全局耗尽返回 `GlobalExhausted` 并锁存；释放后仍 `FailStopped`，不复用为隔离成功。
4. 转移守恒（全局不变）、接收域余量校验、失败原子、内核域接收豁免、原句柄按新域结算。
5. 异常退出回收全部在途、记 abandoned、不重复退费，两个域均可继续。
6. 内核域绕过每域上限但消耗全局。
7. 拒绝请求零扣费（字节够而 IOPS 不够时整次拒绝）。
8. 实际量超预留返回 `InvalidActual` 且租约仍在途，之后可正常结算。
9. 网络报文上限与线字节上限独立。
10. 失败/取消各退费一次，二次操作 `UnknownLease`。

这些是 host 证据，不替代 QEMU 设备矩阵、真实 DMA 完成点或生产计量。

## 兼容偏差与后继

- 未实现按有界物理周期的扣费与补给；当前只做在途上限。带宽/IOPS 的周期性预算需
  NET/DRV 提供时钟与背压后再冻结。
- 重传字节必须计入准入线量；`actual` 不得超过预留，超额重传需要新的准入。复制/重传
  的跨请求计费未建模。
- 超时而无 DMA 完成点“静默不退”的规则未建模；只有完成/失败/取消/域回收四种出口。
- 未提供借用、预留、跨域公平；多域仍可合计填满全局（与 DG-3 已知缺口一致）。
- 生产接线、数值冻结与 QEMU/Lean 证据归 DRV-1/3、DRV/NET 与 DG-3-5；本契约不勾选
  7-A/7-C，不改变阶段状态。
