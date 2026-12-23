# tlb_refine Implementation Plan

> Status: Completed / Archived
>
> 本文件是 2026-08-15 的历史实施计划，不再是当前可执行指令。当前治理与后继要求以 `docs/superpowers/specs/2026-08-16-primaos-audit-remediation-design.md` 和 `Prima OS 实现阶段.md` 为权威。
>
> Evidence: SPEC-016
>
> Implementation commits: `570fc60`, `9ea01ad`, `23603ea`, `45a90e3`
>
> Deprecated assumptions: `proving T1`、`for_write: bool`、硬件 TLB 外推和独立状态手工同步。

[原设计](../specs/2026-08-15-tlb-refine-design.md) · [历史全文与恢复版本](../reports/2026-12-21-documentation-body-review.md) · [阶段跟踪](../../authority/implementation-stages.md)

## 历史实施顺序与边界

1. 以每 Task 独立缓存模拟翻译与显式失效。映射变化不自动刷新缓存，先记录只读翻译，再替换映射，对照刷新前后的写入结果。
2. 七种 host 用例覆盖首次填充、重映射后命中旧权限、失效后重新遍历、按 Task 隔离、未映射不填充、未刷新时保留旧帧和 Task 不存在。主程序 smoke 只观察其中的陈旧只读缓存场景。
3. SPEC-016 的证据限于 MODEL-TEST。[后继整改](../specs/2026-08-16-primaos-audit-remediation-design.md)改用 Read、Write、Execute 三种 AccessKind，检查存活 Task，通过 CowSliceState 组合状态。硬件 TLB、跨核确认和根退休另查[内存主题](../../architecture/topics/memory.md)。
