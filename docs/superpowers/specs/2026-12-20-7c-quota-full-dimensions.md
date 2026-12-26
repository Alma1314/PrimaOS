---
id: spec-7c-quota-full-dimensions
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-26
---

# 7-C：核心资源及 I/O 配额的全部维度口径（补充冻结）

本文件补充 [DG-3 配额与审计契约](2026-12-03-dg3-quota-audit.md) 与
[DG-3-4 host 账本/服务适配](2026-12-05-dg3-io-quota-host-model.md)
中仍标为“未实现”的 CPU 时间、磁盘已分配空间、块 I/O 请求和网络带宽生产接线，
并冻结其单位、归属、准入、回收与限制。**它不勾选 7-C，不代替组织级独立复核**；
范围化实现与验证结果见[报告](../reports/2026-12-20-7c-quota-completion.md)。

## 1. 维度与生产上限

| 维度 | 单位 | 归属（快照点） | 生产实现与上限 | 回收/对账 |
|---|---|---|---|---|
| CPU 时间 | 实际用户态执行纳秒 | 运行 Task 的 `task_domain`（能力空间） | `kernel/src/quota.rs`：100 ms 周期、每域 50 ms；内核域 0 只记账不节流 | 周期滚动时按需把该域用量归零；无独立计数表，Charge 与 tick 同点 |
| 磁盘已分配空间 | RedoxFS `Node::blocks() × 4096` 字节 | 对象创建域（`owners` inode→domain 快照；既有种子对象基线归内核域 0） | `prima-runtime/src/device/quota.rs::SpaceQuota` + `prima-redoxfs::RedoxBackend`：每域 192 块（768 KiB）、全局 384 块（1.5 MiB 卷） | 创建/扩展前预留保守上界，提交后按实际块结算；截断/最后 close 回收退费；失败/取消释放预留 |
| 块 I/O 请求 | 在途磁盘传输字节 + 请求数（一次提交计 1） | 块服务客户端 Task cookie（提交时快照） | `Disk service`（BETA）在设备提交前 `admit_block`，每域 16 MiB/4096 请求、全局 64 MiB/16384 请求 | 设备完成按实际字节 `Completed`，错误 `Failed` 退费；复位/无完成点不静默退费（由拆除/域回收路径） |
| 网络带宽 | 在途线字节 + 报文数；应用有效字节只记录不占配额 | 认证 Process cookie（`SENDTO_BEGIN` 快照） | `prima-user/src/network.rs` 默认启用 `NetworkQuota`：每域 1 MiB/4096 报文、全局 4 MiB/16384 报文 | 入队 `SENDTO_END` 完成结算；失败/取消/退出释放；接收方向尚未计费 |
| Task / Capability / 映射页 / 段物理帧 / IPC 队列 / 页表帧 / 会话-OFD / 审计 | 见 DG-3 | 见 DG-3 | 既有 STAB-4a..4f、DG-3 后继 | 见既有契约 |

## 2. CPU 时间配额

- **接入点**：`kernel/src/preempt.rs::preempt_tick` 在每次校准后的 PIT tick 读取 TSC 差值
  （`time::ns_from_cycles`），调用 `quota::tick(domain, delta_ns)`；超限域的任务被
  `sched::pick_next_where` 过滤，另一未节流域的任务继续运行。所有过滤只影响选择，
  不丢弃 Ready 任务。默认镜像沿用 PIT。
- **SMP 运行路径**：`smp-runtime` 在 BSP 校准 TSC 后放行 AP。多核在各 CPU 上使用
  xAPIC 周期定时器并屏蔽 PIC IRQ0，单核仍用 PIT。各核分别保存进入用户态的计时起点，
  在 CPL3 时钟中断及两种系统调用入口结算，恢复或系统调用返回时重新开始。
  以同一校准基准的时间决定周期，多个 CPU 的执行量按能力空间累加。延迟到达的旧周期
  样本只增累计量，跨界样本只将当前周期的部分计入当前预算。
- **补给与调度**：固定 100 ms 周期，`used > 50 ms` 才节流。查询在新周期即视为可用，
  首次重新计费时更新域槽。域 0 免限。32 个槽全活跃时不挤占已有预算，新用户域暂缓，
  到期槽可复用。普通调度和空闲调度跳过耗尽域，时钟或系统调用返回时将耗尽任务的
  用户帧保存并重新排队。此处不提前发布创建者尚未完成映射的子任务。
- **验收**：`shootdown-probe` 的 `cpu_quota=1` 仅检查独立账本。运行期要求
  `metered`（有非零用户域计费的 CPU）和 `timers`（收到定时器中断的 CPU）均等于
  在线掩码，累计纳秒 `charged>0`。压力镜像还要求真实超额事件 `throttles>0`，
  且 `0 < restored <= parked`。销毁任务清除待恢复标记。中断粒度允许短时超支，
  未对跨机时钟偏移、用户缺页处理及其他中断开销做精确拆账。

## 3. 磁盘已分配空间配额

- **归属**：`create_kind` 为新 inode 记录创建域（`RedoxBackend::set_charge_domain`）；
  后续写入/截断按该 inode 快照归属，别的域修改共享对象不重复计费。启用配额时扫描
  既有对象块数作为内核域基线；未登记对象按内核域计。
- **准入/结算**：写入/截断增长/创建在改动事务前按保守块上界
  `block_bound(bytes)` 预留；成功后读取实际 `Node::blocks()` 增量结算，未用余额退回；
  写入或截断事务失败释放预留。截断缩小按实际减少块退费；`unlink` 在最后一个打开
  引用 `close` 且节点被回收后退费（仍被打开时先记待回收，不提前释放）。
- **偏差/限制**：保守上界可能提前拒绝接近边界的写（报告已登记）；仅创建/写入路径
  计入父目录元数据增长，重命名/删除导致的目录元数据缩小不逐一退费；没有生产额度
  转移 API；`Node::blocks()` 是 RedoxFS 自身计费口径，不外推为其它文件系统。

## 4. 块 I/O 请求配额

- **接入**：`prima-user/src/disk_service.rs` 在 `READ/WRITE/FLUSH/SIZE` 提交前按
  `client` cookie 预留（读写 4096+16 字节、其余 16 字节、请求数 1）；`Device::execute`
  成功后按实际传输字节 `Completed`，错误按 `Failed` 退费。账本放在静态 `Spinlock`
  上，避免 4 页服务栈溢出（首版放栈上导致 storage 启动挂起，失败保留在报告）。
- **归属偏差**：块服务当前只看到客户端 Task cookie，未绑定 Process 能力空间；
  与网络/Store 按 Process/能力空间计费不同，待后续认证元数据扩展。

## 5. 网络带宽配额

- 默认 `servicemgr` 以 `Network::with_network_quota` 构造网络服务；发送 `SENDTO_BEGIN`
  预留线字节/报文，`SENDTO_END` 入队结算，失败/退出释放。全局耗尽只拒绝本次预留、
  不锁存进程级 fail-stop（既有服务局部策略），局部/全局在线上均映射 `ENOSPC`。
- 限制：只计发送方向与内存数据报应用长度，不含真实 NIC 协议头/重传/接收方向。

## 6. 生命周期与转移

- **成功**：预留 → 提交实际量（≤预留，超出返回 `InvalidActual` 且账目不变）。
- **失败/取消**：释放预留，记失败/取消/abandoned，不重复退费；二次结算
  `UnknownReservation`/`UnknownLease`。
- **销毁/退出**：SpaceQuota `free` 不会跨域借用；块账本 `reclaim_domain` 回收未完成
  租约；网络 `release_owner`/`drop_client` 释放在途发送；CPU 随周期滚动归零。
- **转移**：`IoQuotaLedger::transfer_lease` 已在 host 模型验证守恒与接收域余量；
  生产块/网络服务当前不提供中途转移 API；`SpaceQuota` 不提供转移（对象归属固定）。
- **全局 vs 局部**：CPU/空间/块账本保持局部耗尽只拒绝该域、另一域进展；块账本
  `GlobalExhausted` 按既有 `IoQuotaLedger` 锁存 fail-stop，网络服务按既有局部策略
  不锁存，均与对应契约一致。

## 7. 形式化

[`Formal.CpuQuota`](../../../lean/Formal/CpuQuota.lean) 覆盖周期预算边界、单域节流
不影响另一域、调度候选选择、周期补给和累计计费；17 条定理通过
`Checks/CpuQuota.lean` 公理审计（仅 `propext`/`Quot.sound`，其中一条含
`Classical.choice`）。这是抽象账本模型，未逐步映照 `kernel/src/quota.rs` 或调度器；
磁盘/网络/块账本仍只有既有 `Quota`/`QuotaPool` 参考模型，未新增定理。

## 8. 设备耗尽验收与退出判断

`disk-test` 的有效镜像每次启动须看到唯一 `Q7C|block=1`，模式 0 首次启动还须按序
看到 `Q7C|space=1` 与 `Q7C|net=1`，并通过原有持久化、重启、断电与错误介质检查。

- BETA 在连接时对实际账本注入预留，核对字节与请求数分别拒绝、另一域获准和结算后
  重试。在测试配置将每域请求上限降为 1，生产值 4096 高于 64 个租约槽，不能靠并发
  触发该上限。注入不提交设备。生产块操作从共享控制页只读取一次操作码，按同一快照
  预留、执行和结算。
- Store 通过真实 RedoxFS 与 virtio-blk 验证超额扩展拒绝、文件大小和账目不变、
  跨域写入、删除退费及原域重建。
- 来宾内存 UDP 服务使用独立实例和合成 cookie，测试每域 3 字节、1 报文，在途发送
  耗尽后同域第二客户端收到 ENOSPC，另一域可发送，取消后重试，退出后无在途余额。

仍不覆盖真实 NIC 收包、设备并行队列饱和、生产额度中途转移和组织级独立复核。
7-C 保持 `[ ]`。

## 9. 2026-12-26 容量边界与真实设备路径补充

在**不放宽现有生产常量、租约槽或守卫**的前提下，[容量边界与设备配额对账报告](../reports/2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)
登记并宿主验证以下边界：

- 生产块账本 `MAX_IO_LEASES=64` 是当前在途并发硬上限：生产常量下第 65 笔先报
  `LeaseTableFull`（不锁存，结算即恢复），早于每域 16 MiB/4096 与全局
  64 MiB/16384；忽略租约槽时每域字节在第 4081 笔先于 4096 请求上限。
  请求维度 4096/16384 仅按容量模型与 `disk-test` 降额验证，不把请求上限当作可达并发。
- `disk_service` 当前对 `DomainExhausted`/`GlobalExhausted`/`LeaseTableFull`/`FailStopped`
  统一回 `ctl+20=1`，客户端无法区分局部限额、全局停机与账本容量；错误码细分与
  超时/复位终态归类留 7-C/7-D 后续契约裁决。
- 真实 virtio-net 发送/接收路径接入同一 `NetworkQuota` 准入/结算点（默认禁用）；
  `net_probe` 以真实 Task cookie 为域覆盖背压、复位释放、陈旧完成拒绝、应用字节
  记录与 `is_consistent` 对账。生产网络上限（在途 1 MiB/4096、全局 4 MiB/16384）
  对当前内存服务与 4 槽 virtio-net 路径不可达；真实设备先耗尽的是 TX 缓冲槽
  （`Again`），配额拒绝为 `ResourceExhausted`。QEMU 见证由 lead 串行验证后登记，
  多域隔离与真实设备 RX 配额拒绝仍仅宿主模型覆盖。

7-C 的退出勾选与组织级独立复核门槛保持不变。
