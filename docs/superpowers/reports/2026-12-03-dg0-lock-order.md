---
id: report-dg0-lock-order
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-03
---

# DG-0：消除 COW↔State 锁序反转

## 结论与范围

[DG-0 总表](../specs/2026-12-03-dg0-resource-lifecycle.md)登记的最高优先级偏差是
锁序 ABBA：COW 故障路径在 `COW_CTX` 锁内调用内核 State（`cow::dispatch` →
`bootstrap::task_segment_at`、`cow_frame` → `bootstrap::platform_append_frame`），
而 `retire_capability` / `cancel_prepared_children` 在 State 锁内调用
`cow::root_and_offset` 取 COW 锁。双核并发“用户写故障”与“撤销/取消 prepared fork”
可能互相等待。

本片只消除 State→COW 一侧：这两处需要的只是运行期恒定的直映射偏移，改为读无锁
原子快照 `cow::offset_cached()`。锁序现为单向 **COW → State → {Frames,
SegmentArena, Audit}**，ABBA 条件消除。COW 语义、错误与事件不变。本片不勾选阶段，
不取代双核负例与形式化锁序证据。

## 基线与输入

- 代码基线：DG-0 文档提交前的工作树（STAB-4f 之后）。
- 契约：[DG-0 资源生命周期总表](../specs/2026-12-03-dg0-resource-lifecycle.md)。
- 上位：[跨层设计缺口收口计划](../plans/2026-12-01-design-gap-closure.md)（DG-0/1）。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/cow.rs` | 新增 `COW_OFFSET: AtomicU64`；`prepare` 在发布上下文后 `store(offset)`；新增 `offset_cached()`（Acquire 读，未初始化返回 0） |
| `kernel/src/bootstrap.rs` | `retire_capability` 与 `cancel_prepared_children` 的 `cow::root_and_offset().map_or(0, …)` 改为 `cow::offset_cached()` |

语义保持：

- 未 `prepare` 前 `offset_cached()` 为 0，与旧 `root_and_offset().map_or(0, …)`
  一致；
- 偏移在运行期恒定，`prepare` 后发布一次；`rebase_root` 不改该字段；
- COW 路径仍取 State（COW→State），只是 State 侧不再反向取 COW；叶子单元
  （Frames/Arena/Audit）不回调，环路消失。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1276 passed / 0 failed / 1 ignored（kernel 599） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox … test` | PASS：`full BIOS suite: 36 programs, 72 runs`；exit=0 | QEMU BIOS |
| `… test-linux` | PASS：P1/P2/M4/M4-fork/M3 双轮，pinned/applets/probes 全匹配 | QEMU + 差分 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，`output_cow` 等见证等于活动 CPU 数 | QEMU，`-smp 2/4` |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU，`-smp 2/4` |

## 失败与限制

1. **一次未复现的 host 并行失败**：首次 `cargo test -p prima-x86_64-kernel` 并行运行时
   `sched::tests::gs_bases_are_per_task_and_cleared_with_task` 失败；单独复跑与
   全量复跑均通过。该测试不经过 COW/State 调用点，判断为测试间共享全局状态的
   并行干扰，未作为本片修复目标；再次出现需单独调查。
2. **无定向双核死锁负例**：ABBA 是时序窗口，未构造出稳定复现的并发注入；本片
   以“消除反向获取”而非“跑出死锁”论证。仍需 DG-1 的双核并发矩阵与形式化锁序。
3. **COW→State 仍存在**：COW 故障路径取 State 是有意为之；只要没有反向获取，
   单向不构成环。今后新增“State 闭包内调用 COW”会重新引入风险，需在审查中拦截。
4. **锁序未形式化**：依赖约定与代码审查，没有锁序断言或模型证据。
5. **QEMU 全部通过不等于长期稳定**：一批完整套件与 2/4 vCPU 矩阵只覆盖当次运行，
   未以单机通过外推。

## 阶段/profile 影响

DG-0 的锁序偏差由“ABBA 风险”降为“缺双核负例与形式化”；不勾选 7-B/7-C，不
改变 P5 签署状态或阶段 7 九轨。

## 后继关系

- DG-1：统一期限/时间域与双核回收矩阵，补锁序负例。
- 上位：[跨层设计缺口收口计划](../plans/2026-12-01-design-gap-closure.md)。
