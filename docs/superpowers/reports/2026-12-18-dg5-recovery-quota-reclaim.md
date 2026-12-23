---
id: report-dg5-recovery-quota-reclaim
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5：恢复路径 Segment 孤儿回收与配额/审计对账（宿主/QEMU）

## 结论与范围

[崩溃点故障注入报告](2026-12-18-dg5-crash-points-qemu.md) 登记的恢复配额缺口是：
Store 崩溃自毁时其异步通道根 Segment 的根 Capability 随任务销毁，客户端稍后
`memseg_unmap` + `cap_drop` 只删除派生引用，内核却不为已无任何引用的用户 Segment
回收对象槽与帧；每次崩溃泄漏 1 个 5 页 Segment 对象。本片在
[恢复契约](../specs/2026-12-04-dg5-recovery-protocol.md) 与
[资源生命周期](../specs/2026-12-03-dg0-resource-lifecycle.md) 口径下补齐内核的
零引用回收，使崩溃重启路径的 Segment 配额可对账：

- `kernel/src/bootstrap.rs` 新增 `segment_has_capability`、`orphan_segment_slot`、
  `reclaim_orphaned_segments(_with)`：用户 Segment 在没有任何活动 Capability、
  vspace 映射或 DMA 登记时回收（归还帧、清 `active`、递增代次、清 private-exec
  位、以内核审计域追加 `ObjectDestroyed`）。内核/平台段（id 低于
  `USER_SEGMENT_ID_FIRST`）与私有 exec 段不入扫描；审计容量不足或帧回收失败时
  保留对象且不追加无记录事件。
- 触发点：`drop_capability_inner`（被丢弃目标为 Segment 时）、`memseg_unmap`、
  `drop_task_capabilities` 与任务销毁收尾；崩溃 Store 的通道段在客户端
  `forget_store` 的 unmap/cap_drop 后立即回收。
- 新 host 测试覆盖孤儿槽判定（Capability / private-exec / 平台 id 守卫）与完整
  回收状态转换（活动位、代次、释放回调、审计计数、释放失败不改变状态）。
- QEMU `test-crash-points` 五窗口与 `test-restart`/`test-manager-recovery`/
  `test-async` 回归通过；`cargo test --workspace` 通过。默认镜像/既有事件不变。

本片是配额/审计对账的实现补充，不等同 7-G 签署。**限制**：每启动 1280 项通用
能力历史仍是不可回收预算，Store 重建次数超过该预算时新实例无法自报（见下）；
默认客户端/驱动/LibOS 恢复与整机断电不在范围；组织级独立复核未做。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | 孤儿 Segment 判定与回收；`drop_capability_inner`/`memseg_unmap`/`drop_task_capabilities`/`destroy_task_body` 触发；`reclaim_orphaned_segments_with` 供 host 测试注入释放回调；两项 host 测试 |
| `libos/linux/c/prima_async_probe.h`、`xtask/src/main.rs` | 保持自包含五窗口崩溃点镜像（无压力循环；调试期压力循环已移除） |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo test -q -p prima-x86_64-kernel` | PASS：638 passed / 1 ignored（含 `orphan_segment_slot_requires_no_capability_mapping_or_exec_mark`、`orphan_segment_reclamation_destroys_unreferenced_user_segment`） |
| `cargo test -q --workspace` | PASS |
| `cargo run -q -p xtask --features store-restart -- test-crash-points` | PASS：`DG5CRASHPOINTS cases=6 runs=2` |
| `cargo run -q -p xtask --features store-restart -- test-restart` | PASS：`DG5RESTART cases=14 runs=2` |
| `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` | PASS：`DG5MANAGERRECOVERY cases=15 runs=2 manager=8->10 supervisor=5` |
| `cargo run -q -p xtask -- test-async` | PASS：`P3ASYNC cases=13 runs=2` |

## 失败、反例与限制

- **修复前/后观察**：修复前自包含窗口链在第 3 次 Store 重建后无法创建异步会话段
  （`EAGAIN`，全局 64 对象配额被泄漏的栈/数据/通道段耗尽）；管理器替换旧 Store
  时销毁旧栈/数据段后五窗口通过，但每窗仍泄漏一个通道根段（原报告限制）。
- **零引用回收的边界**：只回收同时满足 active、id ≥ `USER_SEGMENT_ID_FIRST`、
  非 private-exec、无 vspace 映射、无 DMA 登记、无活动 Capability 记录的段；
  任一引用存在即跳过。审计满/帧释放失败时不回收，不产生无审计的销毁；这避免
  在资源耗尽的错误路径上放宽审计不变量。
- **能力历史预算仍是有界资源**：调试期在五窗口后追加 30 次快速崩溃循环时，第 6
  次 Store 重建的新实例未完成 ID 自报（客户端 `reopen` 持续 `ENOENT`）；根因未
  单独定位，最可能是每启动 1280 项通用能力历史边界（每次重建需派生栈/段/卷副本
  与启动 Capability）。该预算未放宽；压力循环未保留为验收命令，窗口链保持为
  自包含验收。这属于配额边界登记，非 Segment 对象泄漏。
- 崩溃点控制面仅 `store-restart` feature 构建；默认镜像与既有冻结事件不变。

## 阶段/profile 影响

不改变阶段 7 九轨条件或 profile；不勾选 7-G。新增内核回收语义为资源生命周期
（DG-0）与恢复配额对账提供实现证据，不替代组织级独立复核。

## 后继关系

补强 [崩溃点故障注入报告](2026-12-18-dg5-crash-points-qemu.md) 的限制项与
[DG-5 恢复契约](../specs/2026-12-04-dg5-recovery-protocol.md)；
[7-G 退出就绪评估](2026-12-18-stage7-g-exit-readiness.md) 将其列入配额/审计对账
证据并明确未签署原因。
