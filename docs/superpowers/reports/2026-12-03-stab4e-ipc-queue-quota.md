---
id: report-stab4e-ipc-queue-quota
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-4e：按能力空间的 IPC 队列配额

## 结论与范围

DG-3 的**队列**维度首片：把用户可见的 IPC 排队消息纳入按域准入。

- 单位是「一条排队中的 IPC 消息占用全局队列的一个槽位」，归属取**发送方**能力空间，
  并在**入队时快照**（`IpcMessage.sender_space`）；发送方之后被销毁或换域，不改变
  已排队消息的归属。
- 新增 `MAX_QUEUED_MESSAGES_PER_SPACE = 16`；准入覆盖 `send_message_with_capabilities`
  的**排队路径**，在任何状态修改之前检查本域余额，失败返回既有 `IpcError::QueueFull`
  （映射 `Errno::Again`），不写入任何状态、不追加审计。
- 全局槽位总数 `MAX_MESSAGES = 32` 不变，仍是真正全局故障的界限。
- 计数由队列条目**现算**（`space_queued_messages`），不维护独立计数器：消息被接收或
  随接收方销毁被清理后立即下降，故不会与实际队列状态漂移。
- 直投（接收者已阻塞于 `recv`）不占队列槽位，不计入本域额度；内核 actor 发送的事件
  归内核域 `0`，不受每域上限约束。

契约见[按能力空间的 IPC 队列配额](../specs/2026-12-03-stab4-ipc-queue-quota.md)。

## 基线与输入

- 代码基线：`903e185`（STAB-1q）。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-4）、
  [DG-3 配额与审计可用性](../plans/2026-12-01-design-gap-closure.md)。
- 前序：[STAB-4d 映射页配额](2026-12-03-stab4d-mapped-pages.md)。
- 工具链：`nightly-2026-07-30`（rustc `1a833e165`）；QEMU 8.2.2，BIOS。
- 完整 BIOS 输入 `/usr/bin/busybox` 的 SHA-256 为
  `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`，
  与 [D12 台账](../compat/stage6-static-whitelist.md)一致。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `MAX_QUEUED_MESSAGES_PER_SPACE`；`IpcMessage.sender_space` 归属快照（`capability_count` 由 `usize` 收窄为 `u32`，使 `IpcMessage` 尺寸不变）；`space_queued_messages` 现算；`queued_message_headroom` 与 `send_message_with_capabilities` 排队路径的域余额预检；`probe_queue_quota`（仅 `shootdown-probe` 镜像） |
| `kernel/src/shootdown_probe.rs` | `Witness.queue_quota` 与 `evidence_ok` 的对应断言；收尾处调用 guest 见证 |
| `kernel/src/protocol.rs` | 见证行新增 `queue_quota=` 字段 |
| `xtask/src/protocol.rs`、`xtask/src/qemu.rs` | 解析并校验 `queue_quota=1`；PASS 行同步 |
| 新增 host 反例 | `queue_quota_isolates_domains_and_reconciles_after_receive`：域 2 填满自身额度后被拒且不改状态，另一域继续进展，接收后本域恢复准入；`queue_ownership_is_snapshotted_at_enqueue`：发送方换域后已排队消息归属不变 |

### 结构体尺寸

`BootstrapState` 恰好顶在 13 KiB 守卫上限（实测 13312 B，零余量），`IpcQueue` 内联 32 份
`IpcMessage`。新增归属快照字段会使结构体增长，故把 `capability_count` 由 `usize` 收窄为
`u32`（其上界为 `MAX_MESSAGE_CAPABILITIES = 2`），使 `IpcMessage` 保持 48 B 不变。
实测 `BootstrapState` 仍为 13312 B，守卫断言通过。

## 命令与结果

Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行；完整输出保留在 `/tmp/`，不入库。

| 命令/输入 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1275 passed / 0 failed / 1 ignored（kernel 598，含 2 项新反例） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，见证含 `queue_quota=1`；同 vCPU 两轮日志逐字节一致 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features smp-ap -- test-smp-ap` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS |
| `cargo run -q -p xtask --features gs3-probe -- test-gs3` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS |
| `cargo run -q -p xtask --features entry-percpu-probe -- test-entry` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux` | PASS：P1/P2/M4/M4-fork/M3 双轮，pinned/applets/probes 全匹配 | QEMU BIOS + Linux 宿主参考 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux-proxy` | PASS：`abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7` | QEMU BIOS + 差分 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | **未取得完整 PASS**：W8/W9/W7/W7b/W4/W5 与 I1 run=1 通过后本机超时（SIGTERM）。基线对照（暂存本改动）**同样**在同点超时、进度逐行一致（均 107 行 / 101 PASS），故为本机既有 QEMU 时限问题，非本次改动引入 | QEMU BIOS，**不完整** |
| `python3 scripts/docs.py self-test`、`build`、`check`、`check --base 903e185` | PASS | 文档 |

反例敏感性：临时移除 `send_message_with_capabilities` 的域余额预检后，
`queue_quota_isolates_domains_and_reconciles_after_receive` 立即失败
（`Ok(false)` 而非 `Err(QueueFull)`）；恢复后通过。

## 失败、反例与限制

1. **限额初值过小会打断既有服务建端点**：初值取 8 时，SPEC-106 记载 `init` 进入 ring3 后
   **连续不让出**地发 12 条建端点移交消息（6 条无 cap 唤醒 + 6 条带 cap），历史上 8 槽曾
   因此丢尾——父 Namespace 恰在其列，使服务表里五条端点全部建不出来。故限额取 **16**，
   下限高于 12，上限为全局槽位的一半。W8/W9/W7/W7b/W4/W5 与 Linux 差分、代理路径在
   取 16 后全部通过。
2. **guest 见证的域构造需避开既有能力计数口径**：探针首版用 `made2` 作接收域，失败于
   `queue-quota-cap`。分项诊断显示 `made2` 域的能力余额已满（`space_capability_headroom`
   为 false）。该域的能力计数受 `space_capability_count` 对 holder 的二次 `space_of`
   解析影响（能力位置记录的是空间 id，计数时再按 task id 解析一次），是**既有**口径问题，
   非本片引入；本片未改该计数。探针最终改为选取「自成一域且无能力占用」的 Task 作接收方。
3. **guest 见证的任务槽位**：shootdown 镜像内任务槽位（`MAX_TASKS = 18`）在探针收尾时
   已近满，`task_create` 新建 Task 失败（`queue-quota-id`）。探针改为复用已存在的自成一域
   Task，不再新建。
4. **完整 72 轮 BIOS 套件未取得完整 PASS**：见上表。本机时限问题，基线对照一致。完整
   回归证据因此**不完整**，不得据此声称阶段 7 的 BIOS 全套件通过。
5. **错误码不区分局部与全局耗尽**：域耗尽与全局槽位耗尽都返回 `IpcError::QueueFull`
   （`Errno::Again`）。两者的区别在**行为**上：域耗尽只拒绝该域，全局耗尽拒绝所有域。
   差异化错误码留待 ABI 决策。
6. **只覆盖发送方归属**：接收方的收件箱深度未受限；跨域共享的队列归属留后续片。
7. **直投与内核事件不计量**：直投不占队列槽位；内核 actor 事件归内核域 `0`，只受全局
   槽位限制，故用户域的额度决策不会阻断内核事件投递。
8. **未覆盖**：审计域预算与全局保留、磁盘/I-O/网络带宽、Gate 请求队列、跨域转移与借用。
9. **不签署 7-C**：7-C 的「CPU/内存/Task/句柄/队列/审计及磁盘空间/I/O请求/网络带宽
   逐项计量」中，队列维度已具本片的**有界证据**，审计与 I/O 维度仍未覆盖；本片不构成
   阶段退出签署。

## 阶段/profile 影响与后继

- 不勾选 7-C 或任何阶段退出条件；不改变默认 profile、默认 `-smp 1` 事件与 syscall ABI。
- 「队列」维度的域级计量与超限隔离已有界证据；审计域预算与全局保留、CPU 计量、
  句柄配额与 I/O/网络维度留后续片。
- 本片不构成阶段 7 的组织级签署；完整 BIOS 72 轮套件在本机未取得完整 PASS（见限制 4）。
- 当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
