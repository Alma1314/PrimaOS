---
id: report-documentation-cleanup-20261231
kind: report
authority: documentation-cleanup-evidence
status: validated-with-limits
lifecycle: historical
updated: 2026-12-31
---

# 早期模型与启动计划整理

以干净提交 `2c51133f6c211d60f66e68ff0aeeedfc007d2525` 为基线。按[治理契约](../specs/2026-10-23-documentation-system-design.md)复核原文、入站链接、主题和裸路径。保留原设计、失败、独立审查、签署与历史计数。没有改变阶段判据或增加运行证据。

[文档中心](../../README.md)与[报告索引](README.md#阶段-71)将阶段 7 九轨与 7.1 联合复核分开导航，避免混用两组风险编号。

## 退役清单

下表文件原位于 `docs/superpowers/plans/`。各节保留原计划的时间与范围。此前的[正文复核](2026-12-21-documentation-body-review.md)仍记录更早版本的摘要。

| 旧文件 | 承接章节 | 取舍 |
|---|---|---|
| `2026-08-07-blk002-refinement-slice.md` | [Bootstrap 初建](../specs/2026-08-07-blk002-refinement-design.md#bootstrap-初建) | 启动模型顺序与自审要点并入初建设计，去掉工作树和模板检查说明。 |
| `2026-08-12-memseg-refinement-remediation.md` | [MemorySegment 整改](../specs/2026-08-12-refinement-audit-remediation-design.md#memorysegment-整改) | 内存六项问题、验证条件与执行顺序并入第一阶段纠偏设计。 |
| `2026-08-13-exc-resume-security-remediation.md` | [异常恢复整改](../specs/2026-08-12-refinement-audit-remediation-design.md#异常恢复整改) | 恢复帧四项问题、前置复核及非目标并入同一纠偏设计。 |
| `2026-08-14-cow-refinement-slice.md` | [COW 组合模型](../specs/2026-08-16-primaos-audit-remediation-design.md#cow-组合模型) | 模型边界、实现提交与失效假设并入组合状态审计设计。 |
| `2026-08-15-tlb-refine.md` | [TLB 缓存模型](../specs/2026-08-16-primaos-audit-remediation-design.md#tlb-缓存模型) | 七个缓存用例与历史提交并入审计设计，保留访问种类纠偏。 |
| `2026-08-16-primaos-audit-remediation.md` | [组合状态审计](../specs/2026-08-16-primaos-audit-remediation-design.md#组合状态审计) | 四项审计问题和八步整改顺序与设计合读。 |
| `2026-09-05-pf-error-code-semantics.md` | [缺页错误码捕获](../specs/2026-09-05-pf-error-code-semantics-design.md#缺页错误码捕获) | 历史入口偏移、译码规则与写保护见证条件并入原设计。 |
| `2026-08-12-memseg-pagewalk-refinement-slice.md` | [页表模型的旧假设](../specs/2026-08-12-refinement-audit-remediation-design.md#页表模型的旧假设) | 旧方案的索引结构、授权时点与 W8 反例并入纠偏设计。 |
| `2026-09-16-stage1-closure.md` | [切片 P 执行记录](../specs/2026-09-16-stage1-closure-design.md#切片-p-执行记录) | 帧归属与初始权限的实施顺序、历史计数和验收边界并入原设计。 |

## 原文恢复与检查

九个退役路径的原身份、SHA-256 和承接文档见[生命周期台账](../../lifecycle.json)。用 `git show 2c51133f6c211d60f66e68ff0aeeedfc007d2525:docs/superpowers/plans/<旧文件名>` 读取原文。外部书签需按表迁移。

首次检查发现本报告残留旧页表计划链接，已修正。最终运行 `python3 scripts/docs.py` 的 `self-test`、`build`、`check` 与 `check --base 2c51133`，均退出 0。检查覆盖目录、链接、元数据和删除恢复，未运行操作系统验收。
