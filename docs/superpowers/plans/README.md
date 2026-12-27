---
id: plans-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-27
---

# Plans 索引

[文档中心](../../README.md) · [主题地图](../../architecture/topics/README.md) · [规格](../specs/README.md) · [报告](../reports/README.md) · [兼容台账](../compat/README.md)

实施时按[任务拆分与联合验收](2026-12-25-roadmap-execution.md)查找代码位置、执行顺序、已有命令和失败判据。

| 查阅范围 | 页内跳转 |
|---|---|
| 阶段导航 | [阶段 6–7](#阶段-67路线与切片) · [阶段 5](#阶段-5) · [阶段 1](#阶段-1) · [阶段 0–1 细化 / 审计](#阶段-01-细化--审计) |
| 专题与复核 | [跨阶段](#跨阶段) · [兼容性验证](#兼容性验证) |

复核阶段 1–7 的交接质量，先读[阶段 7.1 联合回归计划](2026-12-21-stage7-1-consolidation.md)。阶段 7 交接见[九轨剩余缺口与联合复验](2026-12-21-stage7-1-consolidation.md#阶段-7-剩余缺口与联合复验)。后续分期见[阶段 7 后综合路线图](2026-12-21-post-stage7-roadmap.md)。按工作包回到原计划核对技术依赖和失败记录。

18 个方向的专项计划见 [内核与可靠性](2026-12-25-core-assurance.md) · [系统服务](2026-12-25-system-services.md) · [应用与发行](2026-12-25-delivery-platform.md)。

专项 04 的分步评审见[内核资源管理与容量审计](2026-12-25-kernel-resource-management.md)。

按任务选择：[跨层设计与资源](../../architecture/topics/resources.md) · [组件恢复](../../architecture/topics/recovery.md) · [设备与驱动](../../architecture/topics/devices.md)。
Windows 的 [M0–M10 计划](2026-10-31-windows-libos-roadmap.md)与[后续扩展路线](../specs/2026-12-01-native-windows-libos-expansion.md)分别阅读，门禁及当前实现以原契约和阶段跟踪为准。

本目录保存任务拆分、依赖和预期验收。计划不是运行证据；旧文中的未开始、候选、工具链和阶段快照按当时基线解释。**当前阶段/阻塞只查[阶段跟踪](../../authority/implementation-stages.md)**，实际结果读[报告索引](../reports/README.md)，按子系统检索用[主题包](../../architecture/topics/README.md)。

阶段 7 范围以[综合交付裁决](../specs/2026-10-31-stage7-scope-decisions.md)为准；Windows 路线需连读[计划审计](../../../archive/reports/2026-11-27-windows-plan-audit.md)及[阻塞裁决](../specs/2026-11-27-windows-blocker-decisions.md)，不能从旧索引“未启动”推断现状。阶段 5 已由 [SPEC-152](../../../archive/reports/2026-10-27-stage5-exit-signoff.md)签署，旧完成路线图不再承担当前进度。

VFS 五步短计划已合入[设计的历史执行顺序](../specs/2026-10-23-vfs-libos-foundation-design.md#执行顺序历史记录)；早期大计划压缩、合并与原文恢复见[首次整理](../../../archive/reports/2026-11-27-documentation-consolidation.md)及[后续整理](../reports/2026-12-20-documentation-consolidation.md)。deprecated 计划保留纠偏关系，禁止照旧执行。

## 阶段 6–7（路线与切片）

| 日期 | 文档 |
|---|---|
| 2026-12-20 | [Fuchsia 借鉴与 Zircon 兼容实验（提案）](2026-12-20-fuchsia-adoption-roadmap.md) |
| 2026-12-05 | [RedoxFS 稳定版全面替换 PVFS](2026-12-05-redoxfs-full-replacement.md) · [真实盘闭环](2026-12-05-redoxfs-full-replacement.md#真实盘闭环执行顺序) |
| 2026-12-01 | [系统可用性与命令行任务闭环计划](2026-12-01-usable-system-roadmap.md) |
| 2026-12-01 | [跨层设计缺口收口计划](2026-12-01-design-gap-closure.md) |
| 2026-12-01 | [用户态驱动补齐与磁盘网络闭环计划](2026-12-01-user-drivers-roadmap.md) |
| 2026-11-26 | [P4 Gate/IPC 路径收窄执行切片](2026-11-26-p4-path-narrowing.md) |
| 2026-11-18 | [P3 有界异步批量切片计划](2026-11-18-p3-async-slices.md) |
| 2026-11-16 | [P2b 与 holder 模型依赖切片计划](2026-11-16-p2b-holder-model-slices.md) |
| 2026-11-10 | [LibOS 数据通路完整改造计划](2026-11-10-libos-data-path.md) |
| 2026-11-06 | [阶段7执行计划：工程底座与九轨冻结顺序](2026-11-06-stage7-execution.md) |
| 2026-10-31 | [Windows LibOS 计划书：PE64 控制台与服务兼容路径](2026-10-31-windows-libos-roadmap.md) |
| 2026-10-27 | [阶段 6–7 细化提案：从 Linux 静态 ELF 到多 LibOS 并存](2026-10-27-stage6-7-refinement.md) |

## 阶段 5

| 日期 | 文档 |
|---|---|
| 2026-10-22 | [阶段 5 收尾与阶段 6 入口实施路线图](2026-10-22-stage5-completion-roadmap.md) |
| 2026-10-18 | [阶段 5 修订计划：从原生机制到 POSIX 源码兼容](2026-10-18-stage5-revised-plan.md) |
| 2026-10-18 | [阶段 5：musl 移植计划](2026-10-18-musl-port-plan.md) |

## 阶段 1

| 日期 | 文档 |
|---|---|
| 2026-09-16 | [Stage 1 closure: frame ownership + initial Authority Implementation Plan](2026-09-16-stage1-closure.md) |
| 2026-08-04 | [Prima OS 阶段 1 启动闭环 Implementation Plan](2026-08-04-stage1-boot-slice.md) |

## 阶段 0–1 细化 / 审计

| 日期 | 文档 |
|---|---|
| 2026-09-05 | [PF error-code capture + write-protect semantics (slice C continuation) Implementation Plan](2026-09-05-pf-error-code-semantics.md) |
| 2026-08-17 | [物理内存发现（S1-D3）](../specs/2026-08-17-physmem-discovery-design.md#历史计划与自审) |
| 2026-08-17 | [页表、GDT、IDT 与 trap（S1-D4）](../specs/2026-08-17-page-gdt-idt-trap-design.md#历史计划与自审) |
| 2026-08-16 | [PrimaOS Audit Remediation Implementation Plan](2026-08-16-primaos-audit-remediation.md) |
| 2026-08-15 | [tlb_refine Implementation Plan](2026-08-15-tlb-refine.md) |
| 2026-08-14 | [COW fork 组合协议细化实现计划](2026-08-14-cow-refinement-slice.md) |
| 2026-08-13 | [exc_resume Security Remediation Implementation Plan](2026-08-13-exc-resume-security-remediation.md) |
| 2026-08-12 | [MemorySegment Refinement Remediation Implementation Plan](2026-08-12-memseg-refinement-remediation.md) |
| 2026-08-12 | [BLK-002 细化续：MemorySegment 页表↔vspace 细化实现计划](2026-08-12-memseg-pagewalk-refinement-slice.md)（deprecated；纠偏入口见正文） |
| 2026-08-07 | [exc_resume 初建与纠偏（并入历史设计）](../specs/2026-08-07-exc-resume-design.md#初建计划与纠偏) |
| 2026-08-07 | [BLK-002 x86_64 细化草案实现计划](2026-08-07-blk002-refinement-slice.md) |

## 跨阶段

| 日期 | 文档 |
|---|---|
| 2026-12-23 | [多架构重构实施与验收计划（提案）](2026-12-23-multiarch-refactor.md) |
| 2026-08-18 | [BLK-001 Lean 4 形式化模型工件 Implementation Plan](2026-08-18-blk001-lean-formal-model.md) |

## 兼容性验证

| 日期 | 文档 |
|---|---|
| 2026-09-15 | [Linux trace + bounded COMPAT-TEST (cow-write-fault) Implementation Plan](2026-09-15-linux-trace-compat.md) |

新增/维护规则与模板统一见[维护手册](../../architecture/documentation-maintenance.md)；生成目录并校验后与正文一起交付。
