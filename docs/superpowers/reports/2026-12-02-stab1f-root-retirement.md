---
id: report-stab1f-root-retirement
kind: report
authority: scoped-host-and-qemu-matrix
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1f：跨 CPU 根 PML4 延迟回收

## 结论与范围

STAB-1 的第六片：闭合“拆除完成后回收根 PML4 帧，但某个 CPU 的 CR3 仍指向
该帧”的窗口。逐页表帧已有确认前不回收（1b/1c/1e），根帧本身此前仍在
`teardown_vspace`/`task_destroy_self`/exec 结束时直接归还。

新增退休根列表：`retire_root(frame)` 把根放入有界槽位，只有当**没有任何在线
CPU 的当前根仍等于该帧**时才 `release_table_frame`。`drain_retired_roots` 在
`activate_current`（写 CR3 并发布后）与空闲循环调用，可并发安全；容量 16，
耗尽按 fail-stop。

替换点：`teardown_vspace`、`task_destroy_self`、`commit_exec` 的旧根。
新建后从未激活的根（创建/exec 回滚）仍直接归还。

矩阵扩展：AP 仍激活共享根时，BSP 用真实 `task_destroy` 拆除任务与映射；
`retired_root_count()` 必须非零（根未提前回收），AP 全部离开后必须归零。

## 基线与输入

- 代码基线：`cc67b7a`（STAB-1e）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1e 激活窗口](2026-12-02-stab1e-activation-window.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/tlb.rs` | 退休根槽位、`retire_root`、`drain_retired_roots`、探针计数 |
| `kernel/src/bootstrap.rs` | 三处根帧回收改为退休；表帧仍在确认后回收 |
| `kernel/src/sched.rs` | 空闲循环 drain |
| `kernel/src/shootdown_probe.rs` | 销毁/离开阶段与 `retire_safe` 见证 |
| `xtask` | 协议字段 `retire_safe` 与校验 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：全部 crate | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮；`retire_safe=1` | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

## 失败、反例与限制

1. **退休根可能滞留**：若某个 CPU 永远不离开该根（例如在内核死循环），根帧
   保持占用而非被错误回收；容量耗尽为 fail-stop。未构造该负例。
2. **进程组停核准入仍缺**：本片保证根/表帧不被过早复用，但不保证被拆任务的
   远程 CPU 在拆根前停止执行；其后继故障路径仍待 7-B/7-G。
3. **退休检查依赖当前根快照**：CPU 在 `resume` 外手工写 CR3 的探针/测试路径
   必须自行 drain；普通路径只经 `activate_current`。
4. **未证明所有根释放点**：仅替换三处已知活动根；新建未发布根仍直接归还。
5. **MTTCG 环境**：矩阵只覆盖 `tcg,thread=multi` 的 2/4 vCPU BIOS。
6. **未跑完整 72 轮**。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：进程组停核准入（停止并确认组内远程 CPU 后再拆模型/根）、完整并发销毁
反例与全量回归。当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
