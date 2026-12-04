---
id: topic-namespace-time-audit
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-04
---

# Namespace、Timer 与 Audit

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../../Prima%20OS%20实现阶段.md)

## 解决的问题与检索词

挂载图如何终止和拒绝环？Timer 立即触发/取消/恰一次通知怎么测试？审计查询是否修改状态？

检索别名：ns_bind, ns_mount, ns_resolve, timer, audit, mount, 命名, 审计。

## 权威章节与阅读顺序

原语规范§10–11、§13、W11–W13。

先确认阶段跟踪与契约，再按下面链读取设计、计划和报告。历史工件中未开始/未实现的表述只属于其当时基线。

stage3 namespace/timer/audit 设计与实现 → audit 恢复 → SPEC-148 签署 → 2026-10-18 mount DFS、销毁审计与派生链容量整改。旧报告中的计数保留为历史，不当成当前常量。

## 契约、计划与证据入口

- [COSIR 原语规范.md](../../../COSIR%20%E5%8E%9F%E8%AF%AD%E8%A7%84%E8%8C%83.md)
- [2026-09-25-stage3-namespace-design.md](../../superpowers/specs/2026-09-25-stage3-namespace-design.md)
- [2026-09-25-stage3-timer-design.md](../../superpowers/specs/2026-09-25-stage3-timer-design.md)
- [2026-09-25-stage3-audit-trace-design.md](../../superpowers/specs/2026-09-25-stage3-audit-trace-design.md)
- [2026-09-25-stage3-namespace-report.md](../../superpowers/reports/2026-09-25-stage3-namespace-report.md)
- [2026-09-25-stage3-timer-report.md](../../superpowers/reports/2026-09-25-stage3-timer-report.md)
- [2026-10-10-stage3-audit-trace-restore-report.md](../../superpowers/reports/2026-10-10-stage3-audit-trace-restore-report.md)
- [2026-10-17-stage3-exit-review-spec148.md](../../superpowers/reports/2026-10-17-stage3-exit-review-spec148.md)
- [2026-10-18-stage3-review-remediation.md](../../superpowers/reports/2026-10-18-stage3-review-remediation.md)

## 源码定位

- [namespace.rs](../../../kernel/src/namespace.rs)
- [bootstrap.rs](../../../kernel/src/bootstrap.rs)
- [preempt.rs](../../../kernel/src/preempt.rs)
- [namespace.rs](../../../prima-runtime/src/namespace.rs)
- [transport.rs](../../../prima-runtime/src/transport.rs)

## 测试与观察入口

- [protocol.rs](../../../xtask/src/protocol.rs)
- [namespace.rs](../../../kernel/src/namespace.rs)

测试命令与证据分类见[开发手册](../development.md)和[证据规则](../evidence.md)。路径指向模块内联测试或探针入口，不保证所有分支都已覆盖。

## 限制与修改注意

Namespace 是能力命名，不直接提供 POSIX 文件语义。抽象 Timer now 与阶段5 POSIX PIT ticks 是不同时间通路。有限 QEMU 见证不等于模型中的所有生命周期已被机器证明。

2026-11-25 [§13.1/W13 审计日志核心最小模型](../../superpowers/reports/2026-11-25-lean-audit.md)在 [Formal.Audit](../../../lean/Formal/Audit.lean) 中建模信封、追加式日志、严格递增 EventId、Capability 位置历史、created_at 与受审计 move/drop/mint；[公理审计](../../../lean/Checks/Audit.lean)仅 `propext`/`Quot.sound`。载荷完整性与 audit 父链查询不覆盖。

2026-11-25 [§13.2 audit 查询最小模型](../../superpowers/reports/2026-11-25-lean-audit-query.md)在 [Formal.AuditQuery](../../../lean/Formal/AuditQuery.lean) 中建模 parent 链、created_at 列表、位置历史、对象事件与 InvalidCap/NotHeld 错误语义；[公理审计](../../../lean/Checks/AuditQuery.lean)仅 `propext`/`Quot.sound`。`WellFormed` 下燃料完备性已证；完整载荷不覆盖。

## DG-3 现有资源配额后继

[DG-3 契约](../../superpowers/specs/2026-12-03-dg3-quota-audit.md) →
[会话/OFD、页表与审计后继](../../superpowers/reports/2026-12-04-dg3-remaining-quotas.md) →
[合并口径复核](../../superpowers/reports/2026-12-04-codex-dg3-merge.md)。
owner 局部句柄、能力空间聚合与 fork 家族聚合分别解释；上限与计量单位从契约读取，
不在主题页复制。完整阅读链和跨资源限制见 [resources](resources.md)；本页不签署 7-C。
