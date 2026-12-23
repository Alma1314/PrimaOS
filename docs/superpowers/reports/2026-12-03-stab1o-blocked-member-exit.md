---
id: report-stab1o-blocked-member-exit
kind: report
authority: scoped-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-1o：阻塞在内核等待的成员与组退出

## 结论与范围

STAB-1 的第十五片：验证成员阻塞在内核等待（不在任何 CPU 上运行）时的组退出，
并修复负例暴露的停核屏障谓词缺口。

- leader 在 CPU1 调 `SYS_RECV` 进入 `BlockedRecv`；确认其离开 CPU 后，非 leader
  成员在 CPU0 调 `SYS_PROCESS_EXIT`。
- 屏障必须立即通过（没有 CPU 运行成员），拆除必须销毁阻塞成员且不得恢复执行；
  见证 `SMP|blkexit=`：`blocked=1;teardown=1;cleared=1;victim_idle=1;not_resumed=1`。

## 发现的缺口与修复

**空闲 CPU 的任务快照残留**：`block_current`/`exit_current`/`park_current` 进入
`idle_for` 时不更新 CPU 本地当前任务，空闲 CPU 仍报告阻塞前的任务 id。停核屏障
把它当作“正在运行成员”，对一次真正阻塞的退出误判为超时并返回 `EAGAIN`。
`idle_for` 入口现在清零当前任务快照（与 `park_terminating` 一致），覆盖阻塞、
退出与停放三条路径。

**探针侧修正**：
- 新阶段复用已销毁 Task id 时清空 `EXEC_CPU` 观察值，避免静默期/唯一运行者误判。
- 失败上报的 exiter 改为阻塞自己（`SYS_RECV`）；原先 `SYS_YIELD` 会被重新选回
  同一 CPU，BSP 仍无法收尾打印失败见证。
- 失败原因判定把 `blkexit` 放在 `termgate` 之前。

## 基线与输入

- 代码基线：`9e9924b`（STAB-1n）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1i 终止屏障](2026-12-02-stab1i-termination-quiesce.md)、
  [1k 超时负例](2026-12-02-stab1k-quiesce-timeout-eagain.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/sched.rs` | `idle_for` 入口清当前任务快照 |
| `kernel/src/sched_probe.rs` | 退出代码新增 Block 模式（victim 阻塞于 `SYS_RECV`）、`start_blkexit`/`check_blkexit`、`BlkExitWitness`、复用 id 观察清理、失败尾部改为阻塞 |
| `kernel/src/protocol.rs`、`main.rs` | `SMP|blkexit=` 行；收尾要求五组见证；失败原因顺序 |
| `xtask/src/protocol.rs` | `validate_sched` 由 8 行改为 9 行并校验 blkexit |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮，blkexit 五项均为 1 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

反例敏感性：临时移除 `idle_for` 的清零后，矩阵以
`blkexit ... teardown=0;victim_idle=0;failed=1;code=<EAGAIN>;FAIL` 失败；
恢复后四轮全过。

## 失败、反例与限制

1. **只覆盖 `BlockedRecv`**：成员经 `SYS_RECV` 阻塞；其它内核等待形态
   （阻塞等待对象、被抢占后阻塞）未逐一构造。
2. **没有并发唤醒**：阻塞期间没有发送者；唤醒拒绝已由 1n 在运行中目标上验证。
3. **事件契约变化**：`test-sched` 由 8 行变为 9 行；前八条与 1n 逐字节一致，
   blkexit 追加在 termgate 之后。
4. **探针组仍为管理构造**：用户可达的跨 CPU 共享 root 受放置规则限制。
5. **`-smp 4` 只有 CPU0/CPU1 承载本阶段**；未跑完整 72 轮（本机缺
   `PRIMA_LINUX_ELF`）。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：构造其它内核等待形态与并发唤醒的退出用例。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
