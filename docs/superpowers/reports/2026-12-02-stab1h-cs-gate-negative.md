---
id: report-stab1h-cs-gate-negative
kind: report
authority: scoped-qemu-matrix
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1h：停核 CS 门控负例与内核来源重试

## 结论与范围

STAB-1 的第八片：为 1g 的 CS 判定补直接反例——目标 CPU 在 **CPL0** 开中断
接收停核 IPI 时必须**不停放**，只 EOI 后返回；进入 CPL3 后同一机制才停放。

实现：
- 内核来源分支在返回前写 LAPIC EOI，使发送方可重试；
- 1g 已让任务根继承 LAPIC 窗口，故内核来源即便运行在任务根下也能安全 EOI；
- 矩阵在 AP 根上开中断，BSP 请求并投递停核 IPI，核验收到 IPI 但未停放、
  `cpl3` 计数仍为零，随后再进入用户根验证停放。

## 基线与输入

- 代码基线：`4f93892`（STAB-1g）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1g 报告](2026-12-02-stab1g-cs-aware-stop.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/stop.rs` | 内核来源 EOI 后返回；CPL3 来源不停放 |
| `kernel/src/shootdown_probe.rs` | `STAGE_KERNEL_STOP` 门控反例；`cs_gate` 见证 |
| `kernel/src/protocol.rs`、`xtask` | 协议字段与校验 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：全部 crate | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮；`cs_gate` 等于 AP 数 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

## 失败、反例与限制

1. **仍未接入 `terminate_process`**：当前放置策略把线程/子任务固定在调用者
   CPU，普通进程退出的远程目标只在受控/Gate 管理放置下出现；接入前需冻结
   跨 CPU 任务放置与终止语义。
2. **内核态停点**：内核来源只返回并等待重试；阻塞在内核等待的成员不会自行
   返回用户，需要退出标志/唤醒协议，未在本片实现。
3. **停核终态**：CPL3 停放不 EOI、不复用向量；仅用于终止集合。
4. **MTTCG 环境**：只覆盖 2/4 vCPU BIOS。
5. **未跑完整 72 轮**。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：冻结放置/终止语义并把停核前置到组退出；覆盖阻塞内核成员；完整回归。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
