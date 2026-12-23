---
id: report-stab1j-cross-cpu-group-exit
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1j：跨 CPU 进程组成员的退出与停核

## 结论与范围

STAB-1 的第十片：把 1i 的“置终止位 → 停核屏障 → 拆除”放到真实跨 CPU 成员上。

- 探针在原 `test-sched` 全部阶段完成后，建立一个独立 Process：leader（victim）
  发布到 CPU1 并进入 CPL3 自旋，非 leader 线程（exiter）发布到 CPU0 调用真实
  `SYS_PROCESS_EXIT`。
- `finish_process` 取成员位图、置终止位、`stop::quiesce` 向 CPU1 发停核 IPI；
  victim 在 CPL3 被停放，CPU1 撤出用户根并进入空闲循环；随后进程组拆除、
  成员调度登记清除、终止位清除。
- 见证计数：`stopped=1`（CPU1 成员停核一次）、`victim_ran=1`、`teardown=1`、
  `cleared=1`、`victim_idle=1`、`failed=0`、`code=0`。

未覆盖停核屏障超时（`EAGAIN`）负例；默认镜像不含本场景。

## 基线与输入

- 代码基线：`d2165eb`（STAB-1i）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1i 终止标志与屏障](2026-12-02-stab1i-termination-quiesce.md)、
  [1g CS 感知停核](2026-12-02-stab1g-cs-aware-stop.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `probe_rehome_as_leader`：把线程从所在 Process 摘出并建独立 Process（探针辅助） |
| `kernel/src/stop.rs` | `MEMBER_STOPS`/`member_stops(cpu)`：sched 镜像按成员位图停放的计数 |
| `kernel/src/sched_probe.rs` | 退出场景：独立 root、victim/exiter 机器码与入口、`advance_exit`/`check_exit`/`exit_witness`；`MAGIC_STOP_RUN`/`MAGIC_EXIT_FAIL` |
| `kernel/src/sched.rs` | BSP 空闲循环在 `complete()` 后先推进组退出，收敛后才收尾 |
| `kernel/src/protocol.rs` | 新增独立 `SMP|stopexit=` 行（既有 `SMP|sched=` 不变） |
| `kernel/src/main.rs` | sched 收尾同时要求两组见证 |
| `xtask/src/protocol.rs`、`qemu.rs` | `validate_sched` 接受并校验 stopexit 行；运行摘要加 `stopexit=cross-cpu` |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS（kernel lib 588 passed / 1 ignored） | host |
| `cargo test -p prima-x86_64-kernel --lib --features sched-percpu-probe exit_code_keeps` | PASS：1 | host（仅该用例） |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮，均含 `SMP|stopexit=...;PASS` | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：计数不变（`stop_safe`/`cs_gate=AP数`） | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

`-smp 2` 与 `-smp 4` 的 stopexit 行分别为 `online=2`/`online=4`，其余字段一致。

## 失败、反例与限制

1. **用户放置规则无法自然产生跨 CPU 成员**：线程/子任务随父/调用者 CPU 发布，
   现有用户态路径没有迁移。本片由 BSP 在全部原阶段完成后用探针辅助建立共享
   root 的 Process 并显式分置 CPU0/CPU1——模拟“管理放置”，不是用户可达路径。
2. **探针映射不入模型**：新 root 的代码/两栈经 `vspace::map_4k` 直接映射，未登记
   bootstrap `vspace`；根退休时这些页帧与下层表帧不归还。探针每次启动只跑一次，
   泄漏有界；真实管理放置路径应走 `memseg_*` 记账。
3. **只验证正向路径**：victim 在 CPL3 被停。屏障超时（成员长期处于内核来源）
   →`EAGAIN`→清位重试的负例未构造。
4. **“停放后不再恢复”只有间接证据**：停核是终态且 CPU1 进入空闲循环，见证用
   `victim_idle=1` 与 `stopped` 计数，未构造“恢复被拒绝”的独立观察。
5. **事件变更显式登记**：既有 `SMP|sched=` 行逐字节不变；新增独立
   `SMP|stopexit=` 行，`test-sched` 校验由 5 行改为 6 行（begin、discovery、
   AP、stopexit、sched、PASS）。
6. **`-smp 4` 仍只有 CPU0/CPU1 承载负载**，其余 AP 在线停放。
7. **未跑完整 72 轮**。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：构造停核屏障超时/`EAGAIN` 负例；把探针组建立迁到 `memseg_*` 记账路径；
在 Gate/管理放置规则允许迁移后，用用户可达路径重测。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
