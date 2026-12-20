---
id: topic-capability-ipc
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-20
---

# Capability、句柄、Task 与 IPC

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../../Prima%20OS%20实现阶段.md)

## 解决的问题与检索词

句柄怎样防 stale 重新授权？cap 位置、派生与移动如何一致？阻塞接收的带 cap 直投是否有见证？

检索别名：cap, rights, handle, generation, holder, send, recv, FIFO, 能力, 消息。

## 权威章节与阅读顺序

原语规范§4、§5.2–5.3、§8–9、W1–W4/W9/W10。

先确认阶段跟踪与契约，再按下面链读取设计、计划和报告。历史工件中未开始/未实现的表述只属于其当时基线。

阶段2开局/用户 IPC/task lifecycle → SPEC-147 退出复核 → 2026-10-18 IPC 签署后整改。后者修复并验证带 Capability 的 BlockedRecv 直投，读取旧报告时应一起读取。

## 契约、计划与证据入口

- [COSIR 原语规范.md](../../../COSIR%20%E5%8E%9F%E8%AF%AD%E8%A7%84%E8%8C%83.md)
- [2026-09-16-stage2-handles-caps-segments-design.md](../../superpowers/specs/2026-09-16-stage2-handles-caps-segments-design.md)
- [2026-09-16-stage2-ipc-user-surface-design.md](../../superpowers/specs/2026-09-16-stage2-ipc-user-surface-design.md)
- [2026-09-17-stage2-task-lifecycle-design.md](../../superpowers/specs/2026-09-17-stage2-task-lifecycle-design.md)
- [2026-09-16-stage2-opening-report.md](../../superpowers/reports/2026-09-16-stage2-opening-report.md)
- [2026-09-16-stage2-ipc-user-surface-report.md](../../superpowers/reports/2026-09-16-stage2-ipc-user-surface-report.md)
- [2026-09-17-stage2-task-lifecycle-report.md](../../superpowers/reports/2026-09-17-stage2-task-lifecycle-report.md)
- [2026-10-17-stage2-exit-review-spec147.md](../../superpowers/reports/2026-10-17-stage2-exit-review-spec147.md)
- [2026-10-18-stage2-ipc-review-remediation.md](../../superpowers/reports/2026-10-18-stage2-ipc-review-remediation.md)
- [2026-10-13-ipc-capability-move-audit-report.md](../../superpowers/reports/2026-10-13-ipc-capability-move-audit-report.md)

- [内核句柄与 Lean 补强设计](../../superpowers/specs/2026-10-24-kernel-handle-model-design.md)
- [实现、证明与回归报告](../../superpowers/reports/2026-10-24-kernel-handle-model-report.md)

- [2026-11-25-lean-revoke.md](../../superpowers/reports/2026-11-25-lean-revoke.md)

## 源码定位

- [handle.rs](../../../kernel/src/handle.rs)
- [rights.rs](../../../kernel/src/rights.rs)
- [bootstrap.rs](../../../kernel/src/bootstrap.rs)
- [syscall.rs](../../../kernel/src/syscall.rs)
- [sched.rs](../../../kernel/src/sched.rs)
- [capability.rs](../../../prima-runtime/src/capability.rs)
- [ipc.rs](../../../prima-runtime/src/ipc.rs)
- [task.rs](../../../prima-runtime/src/task.rs)

- [KernelHandle.lean](../../../lean/Formal/KernelHandle.lean)

- [Revoke.lean](../../../lean/Formal/Revoke.lean)

## 测试与观察入口

- [test_support.rs](../../../kernel/src/test_support.rs)
- [protocol.rs](../../../xtask/src/protocol.rs)

测试命令与证据分类见[开发手册](../development.md)和[证据规则](../evidence.md)。路径指向模块内联测试或探针入口，不保证所有分支都已覆盖。

- [Revoke.lean（Checks）](../../../lean/Checks/Revoke.lean)

## 限制与修改注意

原生 Task 不等同于 POSIX Process。共享能力空间是阶段5的额外工作决定，见 process 主题。规范第一版 cap_drop 不隐含选择性撤销；探索实现不能反过来默改抽象基线。

内核句柄的有界 generation/永久退役模型独立于 CDT：`freed_handle_never_live` 覆盖单槽任意后续迁移序列；不证明完整 Rust 内核、整表分配、权限或硬件。范围以 [Lean 映照契约](../../../lean/README.md)为准。

2026-11-25 [Revoke 撤销域最小模型](../../superpowers/reports/2026-11-25-lean-revoke.md)在 `Formal.Revoke` 中建模 Bootstrap 子树的失效、HeldBy 删除、非 HeldBy 保留与原子/幂等；子树判定为可执行有界 `Bool` 遍历（`descB`，`WellFormed` 下完备），公理仅 `propext`/`Quot.sound`，不改变“第一版无 cap_revoke”的抽象基线与 7-D 退出条件。

2026-11-25 [cap_drop 最小模型](../../superpowers/reports/2026-11-25-lean-drop.md)把 §4.5 的单位置删除、不传播、记录/位置保持与 structural 守卫纳入可执行 `Formal.Drop`；它与 `Formal.Revoke`（子树失效）正交，订阅终止与审计事件仍不覆盖。

2026-11-25 [Move 位置迁移最小模型](../../superpowers/reports/2026-11-25-lean-move.md)把 §4.6 转移表（send/recv/task_create/ns_* / 删除）、原子更新、直投 `MsgId`、跨节点不移动与 W3 表示层唯一纳入可执行 `Formal.Move`；W4 容器双向一致与审计事件仍不覆盖。

2026-11-25 [W4 容器一致性最小模型](../../superpowers/reports/2026-11-25-lean-container.md)把 `HeldBy` 的 Task 活动性、`InMessage` ↔ 消息 caps、`InNamespace` ↔ Namespace entries 的双向一致与 send/recv/bind/unbind 的 W3+W4 保持纳入可执行 [Formal.Container](../../../lean/Formal/Container.lean)；[公理审计](../../../lean/Checks/Container.lean)仅 `propext`/`Quot.sound`。列表级重复/路径唯一、生命周期与审计事件仍不覆盖。

2026-11-26 [P4-0 Gate/IPC 分段基线](../../superpowers/reports/2026-11-26-p4-baseline.md)用 I1/N1/G5 两轮样本固定 Gate 递送与恢复的阶段占比（本机 `queue-deliver` 约 48%、`deliver-reply` 约 29%）；这是测量输入，不是性能门槛或实现证据，P4 切片见[计划](../../superpowers/plans/2026-11-26-p4-path-narrowing.md)。

2026-11-25 [§12.4/W15 订阅生命周期最小模型](../../superpowers/reports/2026-11-25-lean-subscription.md)在 [Formal.Subscription](../../../lean/Formal/Subscription.lean) 中建模订阅表、usable `ExcSubscribe` 见证、subscribe/unsubscribe、失去最后授权 Cap 的原子终止与源销毁；[公理审计](../../../lean/Checks/Subscription.lean)仅 `propext`/`Quot.sound`。关系步骤与可执行函数经桥接；不证明 lastness 检查器、活性或审计事件。

2026-11-25 [§13.1/W13 审计日志核心最小模型](../../superpowers/reports/2026-11-25-lean-audit.md)在 [Formal.Audit](../../../lean/Formal/Audit.lean) 中建模信封、追加式日志、严格递增 EventId、Capability 位置历史、created_at 与受审计 move/drop/mint；[公理审计](../../../lean/Checks/Audit.lean)仅 `propext`/`Quot.sound`。载荷完整性与 audit 父链查询不覆盖。

2026-11-25 [§13.2 audit 查询最小模型](../../superpowers/reports/2026-11-25-lean-audit-query.md)在 [Formal.AuditQuery](../../../lean/Formal/AuditQuery.lean) 中建模 parent 链、created_at 列表、位置历史、对象事件与 InvalidCap/NotHeld 错误语义；[公理审计](../../../lean/Checks/AuditQuery.lean)仅 `propext`/`Quot.sound`。`WellFormed` 下燃料完备性已证；完整载荷不覆盖。


2026-12-20 [7-D 选择性撤销收口](../../superpowers/reports/2026-12-20-7d-revocation-completion.md)
在 Store 仅 `revoke-probe` 构建中加入会话占用诊断 tag 与 `test-revoke` 十轮 QEMU 探针：
独立 Task 打开会话后不发送 `CLOSE` 退出，死亡扫描必须回收 client、owner 计数与直接异步
通道段并允许超过每 Process 8 条预算的后续注册；临时移除 client 退休循环的敏感实验
返回 `status=60`/`fail=1`，恢复后两轮通过。新增 `Formal.Incarnation` 12 条定理覆盖
能力槽 generation 递增、退休容器句柄不授权、同 Task id 新代次拒绝旧 cookie、会话选择
要求完整 cookie 及死亡清出前拒绝新 cookie/清出后旧 cookie 不可选取；公理审计无
`sorryAx`/`native`。补充契约见
[7-D 选择性撤销冻结](../../superpowers/specs/2026-12-20-7d-selective-revocation-completion.md)。
仍不新增用户可调 `cap_revoke`；owner 槽耗尽仅 host 覆盖、无多 CPU 同时撤销压力、
DMA 仅服务自持固定队列且无 IOMMU/每域映射、`ns_destroy` 活动 cap 不收槽偏差保留；
7-D 组织级独立复核未完成，勾选保持 `[ ]`。
