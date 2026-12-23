---
id: report-stab1i-termination-quiesce
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1i：进程组退出的终止标志与停核屏障

## 结论与范围

STAB-1 的第九片：冻结“终止中任务不再进入用户态”的语义，并把 1g/1h 的停核
前置到进程组退出。

- 新增每 Task 终止位图。置位后：调度候选与唤醒/发布都拒绝该 Task；
  `resume` 在恢复前检查，命中则撤出当前 CPU 并进入空闲循环（不再恢复用户现场）。
- `finish_process` 在 `sched-percpu` 镜像中先取成员位图、置终止位，调用
  停核屏障：反复向当前运行成员的 CPU 发停核 IPI，直到没有在线 CPU 的当前任务
  属于该组；超时则清位并返回 `EAGAIN`，不进入拆除。
- 屏障通过后才调用原有 `terminate_process`；表帧/根回收继续由 1b/1c/1e/1f
  的确认与退休协议保护，结束后清终止位。

默认镜像不置终止位，行为不变。

## 基线与输入

- 代码基线：`7fb3bd6`（STAB-1h）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1g 停核](2026-12-02-stab1g-cs-aware-stop.md)、
  [1h 门控负例](2026-12-02-stab1h-cs-gate-negative.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/sched.rs` | 终止位图、`mark/clear/is_terminating`；队列唤醒/发布拒绝；`pick_next`/空闲消费跳过；`resume` 终止检查与 `park_terminating`；`clear_task` 清位 |
| `kernel/src/stop.rs` | 进程组模式 `request_members`、成员判定与 `quiesce`；sched 镜像停放进入空闲循环 |
| `kernel/src/bootstrap.rs` | `process_members(leader)` 只读成员位图 |
| `kernel/src/syscall.rs` | `finish_process` 的置位→停核屏障→拆除→清位事务 |
| `kernel/src/irq.rs`、`lib.rs`、`smp.rs` | 停核模块与向量在 `sched-percpu` 镜像启用 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS（一次早轮出现 1 个未复现失败，见限制 5） | host |
| `cargo test -p prima-x86_64-kernel --lib --features sched-percpu-probe terminating_mask` | PASS：1 | host（仅该用例） |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：停核/门控计数不变 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

## 失败、反例与限制

1. **放置限制使远程成员证据有限**：线程/子任务固定在调用者 CPU，现有
   `test-sched` 不构造“另一 CPU 上运行成员”的退出场景；本片验证了事务、
   终止位与同核路径，跨 CPU 停止组合仍需 Gate/管理放置用例。
2. **停核屏障是轮询而非逐目标 ticket**：以“无在线 CPU 的当前任务命中成员位”
   为完成条件；被 block 的成员本来就不在 CPU 上，由 `resume` 检查兜底。
3. **内核长路径**：内核来源只 EOI/返回；若成员长期不经过 `resume`（无退出点），
   屏障超时并以 `EAGAIN` 拒绝退出，不静默拆除。
4. **终止位跨任务复用**：`clear_task` 清位；若将来跳过该路径回收 Task，必须
   另行清位。
5. **一次未复现的 host 失败**：整仓测试首轮 `gs_bases_are_per_task_and_cleared_with_task`
   失败；单测通过，随后三次完整 kernel 测试全绿，原因未定位，保留记录。
6. **host 特性测试**：`cargo test -p prima-x86_64-kernel --lib --features sched-percpu-probe`
   全量在宿主触发 `fault_frame` 的 `rdmsr` SIGSEGV，属既有 host 限制；本片只用
   单用例验证终止位，不宣称该组合的 host 全量通过。
7. **未跑完整 72 轮**。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：构造 Gate/管理放置下跨 CPU 成员的退出用例；把屏障超时与服务管理器重试
语义对齐；完整回归。当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
