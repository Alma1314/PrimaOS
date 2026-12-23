---
id: report-stab4-space-quota
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-4a：按能力空间的 Task/Capability 准入与耗尽隔离

## 结论与范围

DG-3 的首个实现切片：为 Task 与 Capability 两项建立按能力空间计的准入，
并把“单域耗尽不拖垮其他域、释放后对账”变成可复核反例。

- 域单位是 `Process.cap_space`；线程与 fork 子共享，尚无 Process 的用户
  Task 记到创建者所在域，内核创建路径不入用户域。
- 新增 `MAX_TASKS_PER_SPACE = 8`、`MAX_CAPABILITIES_PER_SPACE = 64`；准入
  在状态/帧分配前检查，失败返回既有 `CapacityExceeded`。
- 计数不维护独立计数器，由 Task/Process/位置表现算；drop、撤销与线程退出
  后立即下降，同域恢复准入。
- 覆盖线程创建、fork、用户 `task_create`、`derive_capability*`、
  `mint_root_capability*` 与 `ns_resolve` 派生。

契约见[按能力空间的 Task 与 Capability 准入](../specs/2026-12-03-stab4-space-quota.md)。

## 基线与输入

- 代码基线：`764b46b`（STAB-3）。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-4）、
  [DG-3 配额与审计可用性](../plans/2026-12-01-design-gap-closure.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `MAX_TASKS_PER_SPACE`/`MAX_CAPABILITIES_PER_SPACE`；`space_task_count`/`space_capability_count` 现算；派生/铸造/`ns_resolve` 目标域预检；`thread_create`、`fork`、用户 `task_create` 的 Task/继承 Capability 预检 |
| 新增 host 反例 | Capability 配额耗尽隔离 + drop 后对账；Task 配额耗尽隔离 + 线程退出后对账；全局槽位容量改用 9 个域共同填满，验证单域上限先于全局上限 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS（kernel 593，含 3 个新/改写反例） | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs` | QEMU BIOS |
| `PRIMA_GATE_CASE=I1 PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features gate-probe -- test-gate` | PASS：两轮各 64 样本 | QEMU BIOS |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |

反例敏感性（各自临时移除后复现，随后恢复）：

- 移除 `derive_capability_to_holder` 的域预检：`capability_quota...` 在
  64 上限断言处失败。
- 移除 `thread_create` 的域 Task 预检：`task_quota...` 在“7 个线程后触顶”
  处失败（继续创建直到全局 `MAX_TASKS`）。

## 失败、反例与限制

1. **耗尽证据目前是 host 模型**：完整 QEMU 套件证明新限额不破坏既有启动
   与程序，但没有新增“在 guest 内主动打满一个域”的探针；机器级耗尽隔离
   仍待专用探针。
2. **只计 Task 与 HeldBy Capability**：消息/Namespace 容器、内核 actor
   持有项与跨域共享缓冲不计入用户域；其归属留给后续 DG-3 切片。
3. **不区分局部与全局耗尽**：两者都返回 `CapacityExceeded`；错误码/策略
   差异需要 ABI 决策。
4. **限额为保守值**：未在 guest 内测量各域峰值；8/64 通过完整 72 轮回归，
   调整须重跑同一套件并登记。
5. **未覆盖内存页帧、IPC 队列、审计预算、磁盘/I-O/网络带宽**；这些维度
   仍是 7-C 的开放工作，本片不签署 7-C。

## 阶段/profile 影响与后继

不勾选 7-C 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：guest 内域耗尽探针与页帧/队列/审计维度计量、跨域共享缓冲归属、
全局保留与局部耗尽的错误区分。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
