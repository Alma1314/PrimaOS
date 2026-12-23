---
id: report-stab1e-activation-window
kind: report
authority: scoped-host-and-qemu-matrix
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1e：卸载期间的根激活窗口闭合

## 结论与范围

STAB-1 的第五片：闭合 1d 明确保留的“目标集取得后、PTE 清除前有新 CPU 进入
该根”窗口。

`memseg_unmap` 与任务拆除路径在**计算目标集之前**取得 `MutationGuard`：它持有
单批串行并把根发布到 `MUTATION_ROOT`，覆盖“计算目标集 → 清叶 → 确认”，确认后
才归还或延迟归还表帧。调度恢复写 CR3 后改调 `tlb::activate_current`：先以
`SeqCst` 栅栏发布本 CPU 根，再在该根正被卸载时等待（等待期间仍服务失效请求），
不会带着旧翻译进入用户代码。

映射/保护/COW 改叶仍先写叶后计算目标集；激活方在写叶前进入时其根已发布，
随后才执行用户代码。`activate_current` 的栅栏保证该发布在用户执行前可见。

## 基线与输入

- 代码基线：`6a817b0`（STAB-1d）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1d 矩阵](2026-12-02-stab1d-shared-root-matrix.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/tlb.rs` | `MUTATION_ROOT`、`MutationGuard`、`begin_mutation`；`activate_current` 发布+栅栏+等待；`publish_wait` 与串行管理拆分 |
| `kernel/src/bootstrap.rs` | `unmap_leaf_confirmed` 全程持有 guard；确认后才归还/延迟表帧 |
| `kernel/src/sched.rs` | 单核与每 CPU `resume` 写 CR3 后改用 `activate_current` |
| `kernel/src/shootdown_probe.rs` | 新增激活等待阶段：BSP 持 guard，AP 重新进入必须阻塞到确认完成 |
| `xtask` | 协议字段 `activate_wait` 与校验 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：全部 crate | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮；新增 `activate_wait` 等于 AP 数 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

激活等待证据：BSP 持有 guard 时，AP 已在 `activate_current` 中登记
`AP_ACTIVATING`；固定观察窗内 `AP_ACTIVATED` 必须仍为 0，guard 释放后才完成并
读到当前映射。

## 失败、反例与限制

1. **guard 只覆盖卸载族**：映射/保护/COW 依赖“先写叶、后取目标集 + 激活栅栏”，
   未持有 guard；若未来引入在写叶期间才发布根的路径，必须改用 guard。
2. **用户输出 COW 仍是写后取目标集**：`prepare_user_write` 的换叶路径未纳入
   guard；同 root 的新 CPU 在写叶后激活不会带旧翻译，但尚未给出专门反例。
3. **等待期间持串行**：激活方在 guard 期间等待；若卸载确认本身需要该激活方
   参与，由 `service_pending` 在等待中应答，超时为 fail-stop。
4. **锁序**：guard 在 `bootstrap` 锁内取得，确认期间不再取 `bootstrap` 锁；
   COW 路径在取根/任务查询后才开始，未发现反序。
5. **MTTCG 环境**：矩阵只覆盖 `tcg,thread=multi` 的 2/4 vCPU BIOS。
6. **未跑完整 72 轮**；本片两轮一致不替代全量回归。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
7-B 仍缺进程组停核准入、完整并发销毁窗口、扩展性曲线与独立签署。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
