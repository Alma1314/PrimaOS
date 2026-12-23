---
id: report-stab1d-shared-root-matrix
kind: report
authority: scoped-qemu-matrix
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1d：受控共享 root 的真实路径 shootdown 矩阵

## 结论与范围

STAB-1 的第四片：新建 `shootdown-probe` 专用镜像，让 BSP 用一个真实
`task_create_held` 根 R 承载两页 Segment，受控地让每个 AP 把 CR3 切到 R 并
记录本 CPU 当前根。AP 在 CPL0 读一次共享页建立旧翻译，BSP 再走真实
`memseg_unmap` → `memseg_map` 改叶；AP 确认路径后读到新帧。

矩阵同时覆盖：缺确认（抑制 ACK，发送方有界超时）、延迟确认（解除抑制后补
确认）、重复投递（不发布新 ticket 的重投只计一次忽略）、并发换根（AP 离开 R
时不进目标集，换回 R 后读到新映射）。

固定 `-smp 2/4` 各两轮逐字节通过；使用 MTTCG（每 vCPU 一个宿主线程），因为
目标 AP 在自旋内确认，单线程 TCG 会饿死一侧。AP 全程 CPL0、IF=0，不经过
调度器、用户态或 IRQ15 handler。

## 基线与输入

- 代码基线：`444977c`（STAB-1c）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1b 报告](2026-12-02-stab1b-shootdown-integration.md)、
  [1c 报告](2026-12-02-stab1c-fork-exec-exit.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/shootdown_probe.rs` | 建共享根与两页 Segment；AP 切根/记录/读旧值；BSP 走真实映射、缺确认、重复与换根矩阵 |
| `kernel/src/tlb.rs` | 探针用的抑制确认、延迟确认等待、重复投递计数与有界 `probe_issue`；真实 `issue` 仍为 fail-stop |
| `kernel/src/smp.rs` | AP 在发布在线位前启用本 CPU LAPIC 并进入矩阵 |
| `kernel/src/main.rs`、`kernel/src/protocol.rs` | 镜像接线与 `SMP|shootdown=` 见证 |
| `xtask` | `test-shootdown` 命令、MTTCG 运行器与字段校验 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：全部 crate | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮；`stale_pre`/`fresh_post`/`late_ack`/`duplicate_ignored`/`switch_safe` 等于 AP 数，`ack_timeout=1` | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数字节不变 | QEMU BIOS |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

## 失败、反例与限制

1. **AP 不用中断确认**：AP 在 CPL0、IF=0，由自旋内 `service_pending` 确认；
   真实调度镜像的 IRQ15 handler 路径仍由 P5-4-2 证据覆盖，本矩阵不重复证明。
2. **仅一个共享 VA/两页 Segment**：未覆盖多 VA 并发、大页或跨 Segment 交错。
3. **换根矩阵不是“在途换根”**：AP 在 BSP 发起卸载前离开 R；未构造目标集
   取得后、IPI 到达前换根的窗口。
4. **进程组退出仍不停放远程线程**：1c 的确认前不回收保证表帧重用安全，
   但 worker 在拆根前停止执行的准入规则未在本片证明。
5. **MTTCG 环境**：结论只覆盖 `tcg,thread=multi` 的 2/4 vCPU QEMU BIOS；
   与默认 `-smp 1`、单线程 TCG 及实机无关。
6. **未跑完整 72 轮**；本片自身两轮一致，不替代全量回归。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
1d 完成后 STAB-1 的协议与真实路径接入均有受控证据；7-B 仍需准入规则、
并发换根/销毁窗口、扩展性曲线与完整回归。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
