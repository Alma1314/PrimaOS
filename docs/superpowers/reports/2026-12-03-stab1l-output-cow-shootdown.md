---
id: report-stab1l-output-cow-shootdown
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-1l：跨任务输出 COW 的远程失效

## 结论与范围

STAB-1 的第十二片：修复并验证“输出目标根不在本 CPU、但仍在其它 CPU 上活动”
时的 COW 换叶漏失效。

- `prepare_task_output` 的失效回调原先只在 `sched::current_root() == Some(root)`
  时调用 `shootdown_range`；跨任务输出（如门/会话写入对端缓冲区）在目标根由
  另一 CPU 活动时不会发送任何失效，对端会继续命中旧的只读翻译。
- 现在本地 `invlpg` 仍只在本 CPU 是当前根时执行，远程失效按目标 root 始终
  执行；单核目标集为空，默认镜像行为不变。
- `shootdown-probe` 新增跨 CPU 输出 COW 阶段：AP 仍以共享根 R 为当前根，
  先读输出页装入只读 COW 翻译；BSP 走真实 `prepare_task_output` 换叶并写入
  新值；AP 必须读到新值。

## 基线与输入

- 代码基线：`5d787aa`（STAB-1k）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1b 真实映射路径](2026-12-02-stab1b-shootdown-integration.md)、
  [1c fork/exec/exit 与用户输出](2026-12-02-stab1c-fork-exec-exit.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/syscall.rs` | `prepare_task_output` 始终按目标 root 远程失效；本地 `invlpg` 仍限于当前根 |
| `kernel/src/shootdown_probe.rs` | 输出段/COW 叶、`STAGE_OUTPUT_READ`/`STAGE_OUTPUT`、`AP_OUTPUT_PRE`/`AP_OUTPUT`、见证 `output_cow`；登记 held 任务的 sched root 以复用真实输出辅助 |
| `kernel/src/protocol.rs`、`xtask/src/protocol.rs`、`qemu.rs` | 见证行新增 `output_cow`，校验要求等于 AP 数 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS（25 组全部 ok） | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，`output_cow=1/3` | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

反例敏感性：临时把失效回调恢复为“仅当前根”后，同一矩阵以
`SMP|FAIL|shootdown-output-stale` 失败；恢复修复后四轮全过。

## 失败、反例与限制

1. **测试路径是受控构造**：跨任务输出在用户可达路径上要求同一 root 的成员
   分处不同 CPU；当前放置规则（线程/子任务随调用者 CPU）下不可达。矩阵由
   BSP 直接调用真实 `prepare_task_output` 构造，验证内核辅助而非系统调用入口。
2. **只覆盖只读 COW 叶的单页输出**；多页输出逐页失效由同一回调覆盖，未单独
   构造跨页用例。
3. **保护/映射仍先写叶再取目标集**：对叶子替换，PTE 槽地址不变且写入后的
   激活必见新叶，因此没有复用 `MutationGuard`；该论证未用并发激活反例单独
   验证。
4. **`output_cow` 见证是“读到新值”**：同时核对了叶已可写；未验证 AP 写入
   新帧后的持久性（下一次销毁即拆除）。
5. **`-smp 4` 只有 CPU0/CPU1 承载本阶段**；未跑完整 72 轮（本机缺
   `PRIMA_LINUX_ELF`，Linux personality 用例不在本地覆盖范围）。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：等管理放置允许跨 CPU 共享 root 后，用用户可达路径重测输出/门写入；
构造并发激活下的保护/映射顺序反例。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
