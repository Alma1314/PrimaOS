# PrimaOS Audit Remediation Implementation Plan

[设计与验收约束](../specs/2026-08-16-primaos-audit-remediation-design.md) · [原文恢复](../reports/2026-12-21-documentation-body-review.md) · [阶段跟踪](../../authority/implementation-stages.md)

## 已知问题与纠偏计划

下表保留原计划立项时的问题与状态。实际处置以阶段跟踪和对应报告为准。

| ISSUE ID | 问题与影响 | 当时证据 | 工作范围 | 原验收条件 | 立项状态 |
|---|---|---|---|---|---|
| ISSUE-DOC-001 | 原语类别口径、W1–W16 义务与 SegWrite 术语不一致 | 本轮规范审计 | 本轮 | 三份权威文档口径一致；规范无 W1–W14/SegWrite 残留 | In Progress |
| ISSUE-COW-003 | COW 默认父可写、双 Running、双模型手工同步且证据措辞过强 | 源码审查 + MODEL-TEST 边界审计 | 本轮 | 组合状态与新测试通过；无 prove/完整 COW 外推 | In Progress |
| ISSUE-TLB-001 | 非写访问未区分 R/X，失效 API 的 Task/地址语义不一致 | 源码审查 | 本轮 | AccessKind 矩阵、幂等失效与地址测试通过 | In Progress |
| ISSUE-DOC-002 | 已完成计划未归档且含过期帧复用断言 | 历史计划审计 | 本轮 | 两计划 Archived；错误断言不可执行 | In Progress |

## 验证重点

先统一 W1–W16 的术语与不重叠权限，将底层 MemorySegment 操作放在授权检查之后。TLB 使用 AccessKind 区分读、写与执行，翻译和失效都检查地址与存活 Task。

CowSliceState 组合局部模型，统一授权入口和单核运行者。按共享只读、写故障、私有化、恢复、重新调度、销毁和缓存清理的顺序观察状态。拒绝时完整组合状态不变。只有变异测试可以直接破坏子状态，正常调用不能手工同步。私有化的帧集合相离与页数相等不能证明字节已复制。

历史目标限 MODEL-TEST 和已有 BOOT-PROTOCOL-TEST，不支持硬件 shootdown、真实 trap、细化证明或兼容性结论。

## 原任务顺序

- Task 1: 冻结规范口径并登记修复项
- Task 2: 建立不重叠的 Capability rights 与 verified MemorySegment 边界
- Task 3: 修复 TLB AccessKind、地址验证和 Task 生命周期
- Task 4: 引入 CowSliceState、Authority adapter 和单核 schedule
- Task 5: 实现 COW 建立与 fault/current 迁移
- Task 6: 实现私有化、恢复、显式重调度与 Task/TLB 清理
- Task 7: 删除手工同步入口并迁移所有测试与 smoke
- Task 8: 归档历史计划、同步证据并完成最终验证
