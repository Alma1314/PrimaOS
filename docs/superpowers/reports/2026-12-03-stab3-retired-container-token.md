---
id: report-stab3-retired-container-token
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-3：容器内退休 Capability 的统一映照与释放原子性

## 结论与范围

USABLE-0 的撤销残差片：修复 `ISSUE-REVOKE-CONTAINER-001` 的实现路径，并把
“退休 token/容器引用”冻结为可复核契约。

- 撤销派生子树时只删除活动位置、活动记录并释放槽位；消息与 Namespace 条目
  继续保存原句柄。该句柄被视为**退休身份**，由不可变历史
  `(slot, generation)` 识别。
- `ns_unbind` 与消息接收在改动条目前预检审计容量与活动位置；退休身份只清除
  /交付原失效句柄，不重建位置、不产生新的移动事件，也不再出现“先删条目后
  失败”。
- 槽位复用允许：新句柄 generation 递增；容器中的旧身份不能授权、派生或影响
  新句柄的位置。
- 反例覆盖普通子树、Namespace、消息、槽位复用与审计满失败原子性。

契约见[容器内退休 Capability 身份的统一映照](../specs/2026-12-03-stab3-retired-container-token.md)。

## 基线与输入

- 代码基线：`dedbe3d`（STAB-1p）。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-3）、
  [架构与异重复核](../../../archive/reports/2026-11-27-architecture-isa-re-review.md)
  的 `ISSUE-REVOKE-CONTAINER-001` 精确范围。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | 新增 `retired_capability`（槽非 Live + 历史记录存在）；`ns_unbind` 预检后释放/交付；`receive_message` 出队前预检、退休身份免迁移；`ns_unmount`/`ns_destroy`/任务销毁跳过退休身份的重复丢弃事件；`IpcQueue::peek` |
| `kernel/src/gate.rs`、`gate_bench.rs` | 删除 Gate 专用的退休判断，统一走 `retired_capability` |
| 新增 host 反例 | 普通子树撤销 + Namespace 释放 + 槽复用；消息携带退休身份 + 槽复用 + 无关消息继续；审计满时 `ns_unbind` 不改变条目/位置 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS（kernel 591，含 3 个新反例） | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `PRIMA_GATE_CASE=I1 PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features gate-probe -- test-gate` | PASS：两轮各 64 样本 | QEMU BIOS |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs` | QEMU BIOS |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |

反例敏感性（各自临时修改后复现，随后恢复）：

- 令 `ns_unbind` 不识别退休身份：`revoked_namespace_token...` 在释放处以
  `Err(NotFound)` 失败（旧实现的“先清条目后失败”路径）。
- 令消息接收无条件按位置迁移：同一消息反例在接收处以
  `InvalidCapability` 失败。

## 失败、反例与限制

1. **容器位置与位置表的表示差异**：退休身份在容器结构中保存，但不占活动
   位置表；`InNamespace`/`InMessage` 的活动位置只表示未退休 Capability。
   该细化口径已在契约中冻结，未改变抽象 `revoked` 的授权失效语义。
2. **历史容量**：退休身份的可识别性依赖不可变历史；历史容量在铸造时预检，
   不因撤销额外消耗槽位。
3. **未覆盖的容器清理**：`ns_destroy` 对活动 Capability 仍沿用“只删位置、
   不收槽”的既有细化偏差；本片只保证退休身份不重复丢弃、不复活。
4. **未构造并发撤销/接收**：当前模型在单一状态锁内串行；跨 CPU 并发撤销
   与消息交付不在本片探针范围。
5. **未签署 7-D**：本片关闭的是登记的实现偏差，不等于完整撤销退出条件；
   用户可调撤销、会话/DMA 完成点等仍按 DG-2 保留。

## 阶段/profile 影响与后继

不勾选 7-D 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：DG-2 的完整撤销完成点（会话、映射、DMA、未决请求）与跨节点容器引用。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
