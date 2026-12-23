---
id: report-stab1n-termination-gate
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-1n：终止位对发布与唤醒的门控

## 结论与范围

STAB-1 的第十四片：把 1i 的“终止任务拒绝调度/唤醒”从代码断言变成受控负例。

`test-sched` 在组退出正例与超时负例之后新增阶段：

1. 建一个新组，先置终止位再发布。发布必须失败（`place_rejected=1`），
   期间 CPU1 不得出现该任务（`not_run=1`）。
2. 清位后发布同一个任务；它必须在 CPU1 正常执行并报告（`control=1`）。
3. 对运行中的任务再次置位并尝试唤醒；队列入队计数不得增长
   （`wake_skip=1`）。

见证行 `SMP|termgate=` 独立于既有三行。

## 基线与输入

- 代码基线：`0658ef8`（STAB-1m）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1i 终止标志与停核屏障](2026-12-02-stab1i-termination-quiesce.md)、
  [1j 跨 CPU 组退出](2026-12-02-stab1j-cross-cpu-group-exit.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/sched_probe.rs` | `start_termgate`：发布拒绝、静默期、控制组、唤醒拒绝；`TermGateWitness`；阶段化 `victim_idle` 快照（后续阶段复用 CPU1） |
| `kernel/src/sched.rs` | BSP 空闲循环推进 `advance_termgate`，三阶段都收敛才收尾 |
| `kernel/src/protocol.rs`、`main.rs` | `SMP|termgate=` 行；sched 收尾要求四组见证 |
| `xtask/src/protocol.rs` | `validate_sched` 由 7 行改为 8 行并校验 termgate |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo test -p prima-x86_64-kernel --lib --features sched-percpu-probe terminating_mask` | PASS：1 | host（仅该用例） |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮，termgate 四项均为 1 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

反例敏感性（各自临时移除守卫后复现，随后恢复）：

- 移除 `queues::place` 的终止检查 → `termgate ... failed=2147483649;code=1;FAIL`，
  最终 `SMP|sched=FAIL|termgate`。
- 移除 `queues::wake` 的终止检查 → `wake_skip=0;failed=2147483653;code=5;FAIL`。

## 失败、反例与限制

1. **事件契约变化**：`test-sched` 由 7 行事件变为 8 行；前七条与 1k 逐字节
   一致，termgate 追加在 stopperr 之后。
2. **唤醒拒绝只在“运行中”目标上验证**：目标 owner 已置且不在队列；非终止
   情形的“唤醒会入队”没有在同一状态上做对照（会制造双运行，不做）。
3. **`resume` 的终止检查未单独触发**：发布/唤醒门控已阻止任务进入执行；
   强制绕过队列把终止任务送上 CPU 的路径没有探针入口。
4. **每阶段 `victim_idle` 改为结论时快照**：后续阶段复用 CPU1，finalize 时
   再读取会失真；这是本片顺带修正的见证口径。
5. **`-smp 4` 只有 CPU0/CPU1 承载本阶段**；未跑完整 72 轮（本机缺
   `PRIMA_LINUX_ELF`）。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：构造“阻塞在内核等待的成员”在组退出时的停点用例；等管理放置允许
迁移后，用用户可达路径重测。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
