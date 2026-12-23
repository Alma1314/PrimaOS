---
id: report-stab4c-guest-task-quota
kind: report
authority: scoped-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-4c：guest 内 Task 域配额、隔离与线程退出后恢复

## 结论与范围

补齐 STAB-4a 的 Task 维度 guest 证据：在 `shootdown-probe` 收尾新建独立
Task 域，用真实 `thread_create` 打满该域。

- leader + 7 个线程后达到 `MAX_TASKS_PER_SPACE = 8`；下一次创建被
  `CapacityExceeded` 拒绝；
- init 域仍可创建线程（跨域隔离），随后销毁该线程保持干净；
- 销毁域内一个线程后计数回到 7，同一域再次创建成功（退出后对账）。
- 见证 `SMP|shootdown=` 新增 `task_quota=1`；既有字段保持不变。

## 基线与输入

- 代码基线：`56be8b5`（STAB-4b）。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-4）、
  [按能力空间的 Task 与 Capability 准入](../specs/2026-12-03-stab4-space-quota.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `probe_task_quota`（仅 `shootdown-probe`）：新建独立 Task 域、填满 8 个 Task、拒绝、init 域隔离、销毁线程后恢复 |
| `kernel/src/shootdown_probe.rs` | 收尾调用；`Witness.task_quota`；`evidence_ok` 要求为 1 |
| `kernel/src/protocol.rs`、`xtask/src/protocol.rs`、`xtask/src/qemu.rs` | `SMP|shootdown=` 新增 `task_quota`，校验等于 1 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，`task_quota=1` | QEMU BIOS，MTTCG |

反例敏感性：临时移除 `thread_create` 的域 Task 预检后，同一矩阵以
`SMP|FAIL|task-quota-fill` 失败；恢复后四轮全过。

## 失败、反例与限制

1. **域是新建的内核 Task**：`probe_task_quota` 选择空闲 id 后调用内部
   `create_task`，再经 `thread_create` 建立 Process；未覆盖 fork 子共享
   `cap_space` 的族级耗尽。
2. **只验证创建与销毁模型**：任务不进入调度、不运行用户代码；机器证据
   覆盖配额准入与对账，不是调度压力测试。
3. **收尾执行**：配额阶段位于所有 TLB/停核阶段之后，占用 7 个空闲 Task；
   普通镜像不编译该函数。
4. **事件契约变化**：`SMP|shootdown=` 追加 `task_quota`；既有字段与
   STAB-4b 逐字节一致。
5. **未重跑完整 72 轮**：本片只新增 `shootdown-probe` 条件代码，默认镜像
   路径与事件不变；STAB-4a 的完整 72 轮证据仍适用。

## 阶段/profile 影响与后继

不勾选 7-C 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：fork 族级 Task 配额、共享 `cap_space` 压力、页帧/队列/审计维度。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
