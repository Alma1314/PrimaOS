---
id: report-stab1b-shootdown-integration
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1b：真实映射与 COW 路径接入 TLB shootdown

## 结论与范围

STAB-1 的第二片：把 1a 的目标集/ticket/确认接口接入真实 PTE 修改路径，
包括 `memseg_map`、`memseg_unmap`、`memseg_protect`、`vspace_access_enable`
与两条 COW 换叶路径。`unmap` 改为**确认后才归还变空的页表帧**。

默认镜像 `ONLINE` 只有 BSP，目标集为空，不发 IPI、不改变启动事件与计数；
`unmap` 的表帧仍在同一位置归还。远程发送只在 `smp-ap` 镜像编译，实际启用
仅在 `sched-percpu-probe` 启动完成后（`tlb::activate` 与锁自旋钩子）。

本片不产生“共享 root 下跨 CPU 真实失效”的 QEMU 见证：现有 `test-sched`
中 `memseg_map` 的目标是不活动根，fork 子进程使用独立用户页表，故目标集为空。
该矩阵与迟到/重复/缺确认、并发换根/销毁留 1d。完整 72 轮未跑。

## 基线与输入

- 代码基线：`2ef2e04`（STAB-1a）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [DG-1](../plans/2026-12-01-design-gap-closure.md)、
  [P5-4-2 单页探针](2026-12-01-p5-4-2-tlb-shootdown.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/tlb.rs` | 在线位图、定向发送、每 CPU 请求/已服务/确认、区间目标集、`service_pending`、`shootdown_range`、`issue`；超时为 fail-stop；移除模块级 `dead_code` 豁免 |
| `prima-x86_64-ostd/src/sync/lock.rs` | 可选锁自旋钩子；核在 `sched-percpu-probe` 下安装 `tlb::service_pending`，使关中断等锁的 CPU 仍能确认 |
| `kernel/src/smp.rs` | `ONLINE` 收敛到 `tlb`；记录 LAPIC 窗口与每 CPU APIC ID；AP 在发布在线位前启用本 CPU LAPIC；新增定向 shootdown 发送 |
| `kernel/src/irq.rs` | `sched-percpu-probe` 镜像把 IRQ15/vector `0x2f` 路由到 `tlb::interrupt`（与 ipi/tlb 专用探针互斥） |
| `kernel/src/sched.rs` | 空闲循环进入时撤出根快照，循环内服务待处理请求 |
| `kernel/src/bootstrap.rs` | `memseg_map`/`protect`/`vspace_access_enable` 改叶后同步失效；`memseg_unmap` 先取目标集、暂存表帧，确认后归还 |
| `kernel/src/cow.rs` | `cow_region` 与通用 `resolve_cow` 换叶后同步失效 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-x86_64-kernel --lib tlb::` | PASS：5（目标集、区间共享叶、空集、ticket、代次确认） | host |
| `cargo test --workspace` | PASS：全部 crate；kernel lib 588 passed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机 `deny(unsafe_code)`、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：`-smp 2/4` 各两轮，计数与 1a 一致 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

默认镜像启动事件未变化：单核早退使 `targets_range` 不逐页走查，`issue` 不触碰
SERIAL/ticket/IPI。

## 失败、反例与限制

1. **无真实远程解析见证**：`test-sched` 的映射目标是尚未运行的根；线程共享 root
   的窗口未在本片构造。真实共享 root 下的旧翻译/权限/卸载与并发换根矩阵在 1d。
2. **单批全局串行**：一个 `SERIAL` 保护单批在途；确认等待期内其它 CPU 的映射
   操作会串行化。目标核在关中断等锁时靠自旋钩子服务，非锁自旋路径仍可能延迟确认；
   超时按 fail-stop 处理。
3. **目标集基于快照**：`targets_range` 与服务开始期间目标可能换根或进入空闲。
   换根写 CR3 会刷新非全局翻译，进入空闲会被服务或撤出后续目标集；本片不证明
   1d 的并发窗口。
4. **COW 写复制路径未覆盖**：`prepare_user_write` 的按页 invalidate 仅作用于
   当前任务根；共享 root 线程的该路径与 fork/exec/exit 换叶留 1c。
5. **大页不参与**：协议仍只覆盖 4 KiB 叶。
6. **只启用受控镜像**：`tlb-probe`/`ipi-probe` 继续使用各自 handler；三者不能同时
   借用 IRQ15。普通镜像不启用远程发送。
7. **未跑完整套件**：未取得 `cargo xtask test` 72 轮与完整 2/4 vCPU 稳定性结果。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认 boot 事件与默认 `-smp 1`。
后继：1c 接入 fork/exec/exit 与 `prepare_user_write`；1d 给出共享 root 的
2/4 vCPU 迟到/重复/缺确认、并发换根/销毁与确认前帧不复用矩阵，并补完整回归。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
