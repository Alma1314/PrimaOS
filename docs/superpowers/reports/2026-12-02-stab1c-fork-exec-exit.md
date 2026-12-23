---
id: report-stab1c-fork-exec-exit
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1c：fork/exec/exit 与用户输出路径接入 TLB shootdown

## 结论与范围

STAB-1 的第三片：把“清叶 → 目标集 → 确认 → 才归还/延迟归还表帧”统一到
任务拆除与换根路径，并把用户输出 COW 换叶的远程失效补齐。

- `memseg_unmap`、`task_destroy_self`、`teardown_vspace`、`exec_teardown`
  共用一个 `unmap_leaf_confirmed`：先取得目标集，`unmap_4k` 只暂存表帧，
  远程确认后才立即归还或进入延迟队列。
- `prepare_task_output` 与 `write_user_word` 的 COW 换叶在本地 `invlpg`
  后对共享 root 的其它 CPU 发起失效。
- `fork` 未新增远程失效：`check_fork` 拒绝多线程进程，父 root 只有一个运行者，
  `clone_root_cow` 的父页写保护由本地 CR3 重载刷新即可；`exec` 同样拒绝
  多线程，旧 root 拆除走统一 helper。

默认镜像仍只有 BSP，目标集为空；不改变启动事件与表帧归还位置。

## 基线与输入

- 代码基线：`060b4e2`（STAB-1b）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1b 报告](2026-12-02-stab1b-shootdown-integration.md)、
  [1a 后继说明](2026-12-02-stab1a-tlb-protocol.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | 新增 `unmap_leaf_confirmed`；`memseg_unmap` 复用；`task_destroy_self`、`teardown_vspace`、`exec_teardown` 在表帧归还/延迟前确认 |
| `kernel/src/syscall.rs` | `prepare_task_output` 的 COW 提交回调在活动 root 上追加远程失效 |
| `kernel/src/sched.rs` | `write_user_word` 的无效化回调追加远程失效（目标 root 可能属于共享它的线程） |
| `kernel/src/tlb.rs` | 测试用显式在线集入口，避免并行 host 测试修改全局在线位图 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-x86_64-kernel --lib` | PASS：588 passed / 1 ignored | host |
| `cargo test --workspace` | PASS：全部 crate | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机 `deny(unsafe_code)`、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：`-smp 2/4` 各两轮，计数同 1a/1b | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

## 失败、反例与限制

1. **仍无共享 root 的实际远程失效见证**：现有 `test-sched` 的线程共享 root，
   但探针未在两个 CPU 同时运行时修改同一用户叶；真实旧翻译/权限/卸载矩阵留 1d。
2. **进程退出不先停放远程线程**：`terminate_process` 先销毁 worker 模型，再拆
   leader 的 root；本片保证确认后不提前复用表帧，但不保证 worker 在被拆根前
   停止执行。其后续故障路径与准入规则留 1d/7-G。
3. **目标集仍是快照**：计算目标集与清叶之间若有 CPU 新进入该 root 并缓存旧翻译，
   可能漏发；换根写 CR3 会刷新非全局翻译，但本片不证明该并发窗口。
4. **fork 的父页写保护不做远程失效**：依赖“fork 拒绝多线程 + 单一运行者”；
   若将来放宽该前置，必须补全 root 失效。
5. **大页不参与**；协议仍只覆盖 4 KiB 叶。
6. **未跑完整套件**：未取得 `cargo xtask test` 72 轮结果。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认 boot 事件与默认 `-smp 1`。
后继 1d：固定 `-smp 2/4` 构造共享 root 的并发映射/保护/卸载，覆盖迟到、重复、
缺确认、并发换根/销毁，并给出完整回归与稳定性结论。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
