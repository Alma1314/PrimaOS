# MemorySegment Refinement Remediation Implementation Plan

[设计与验收约束](../specs/2026-08-12-refinement-audit-remediation-design.md) · [原文恢复](../reports/2026-12-21-documentation-body-review.md) · [阶段跟踪](../../authority/implementation-stages.md)

## 已知问题与纠偏计划

下表保留原计划立项时的问题与状态。阶段一、阶段二指这次整改的内部顺序。实际处置以阶段跟踪和对应报告为准。

| ISSUE ID | 问题与影响 | 当时证据 | 工作范围 | 原验收条件 | 立项状态 |
|---|---|---|---|---|---|
| ISSUE-MEM-001 | pagewalk 接受未对齐/非 canonical 地址，high-half 投影缺少符号扩展 | MODEL-TEST 暴露缺口 | 阶段一 | 地址别名、对齐、高低半测试通过 | Open |
| ISSUE-MEM-002 | 地址、页数、offset、usize 转换和 SegId 递增可能溢出 | MODEL-TEST 暴露缺口 | 阶段一 | 每个溢出返回稳定错误且状态不变 | Open |
| ISSUE-MEM-003 | α 未验证物理帧、offset 和 PTE 权限位 | REFINEMENT-DESIGN 不完整 | 阶段一 | 七项独立 mutation 均被拒绝 | Open |
| ISSUE-MEM-004 | allocator 未实施严格有限集合语义 | MODEL-TEST 暴露缺口 | 阶段一 | 重复、外部帧、重复归还均显式失败 | Open |
| ISSUE-MEM-005 | memseg_create 错误要求预存 Segment 映射权 | 与 POSIR §7.1 不一致 | 阶段一 | 删除 seg_cap_rights 参数 | Open |
| ISSUE-MEM-006 | SPEC-014/PASS 可能被外推为真实页表细化 | MODEL-TEST + REFINEMENT-DESIGN | 阶段一 | 三份权威文档和 harness 文案一致 | Open |

## 验证重点

先在 pagewalk 入口检查对齐、canonical 地址和高半区符号扩展，再检查区间、偏移及 ID 运算。用变异测试分别破坏物理帧、offset、权限和分配器集合，验证 α 能识别差异。销毁前预检，错误返回时比较完整 RefineState。创建段不能以预先持有该段映射权为前提。

SPEC-014 限 host MODEL-TEST 与 REFINEMENT-DESIGN。W8 仅涉及 unmap 的入口页保护，其他遗漏见[历史一致性复核](../../../archive/reports/2026-08-13-task-6-historical-artifact-consistency.md)。原计划要求独立复核通过后再进入恢复帧整改。

## 原任务顺序

- Task 1: 登记审查问题和证据等级
- Task 2: 拒绝地址别名并检查全部区间运算
- Task 3: 强化 α 的物理叶关系
- Task 4: 实施 FrameAllocator 有限集合语义
- Task 5: 对齐 `memseg_create` 与 POSIR
- Task 6: 校准 SPEC-014 与研究主张
- Task 7: 阶段一总验收与独立审查门
