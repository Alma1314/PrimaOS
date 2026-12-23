# COW fork 组合协议细化实现计划

> Status: Completed / Archived
>
> 本文件是 2026-08-14 的历史实施计划，不再是当前可执行指令。当前治理与后继要求以 `docs/superpowers/specs/2026-08-16-primaos-audit-remediation-design.md` 和 `Prima OS 实现阶段.md` 为权威。
>
> Evidence: SPEC-015
>
> Implementation commits: `518670e`, `43d940b`, `18aac5f`, `1357a4d`, `a65fce6`, `5827d75`, `54f932f`
>
> Deprecated assumptions: “证明完整 COW fork”、无条件“无需新增内核机制”、副本复用原物理帧、测试手工同步双状态。

[原设计](../specs/2026-08-14-cow-refinement-design.md) · [历史全文与恢复版本](../reports/2026-12-21-documentation-body-review.md) · [阶段跟踪](../../authority/implementation-stages.md)

## 历史实施顺序与边界

1. 以 TaskId 对齐页表与异常模型，比较状态快照。原计划手工同步两套状态的假设已被[审计整改设计](../specs/2026-08-16-primaos-audit-remediation-design.md)纠正。
2. 先测试 probe_write 纯查询的三种结果，再执行 write_fault，并用 cow_state_consistent 检查映射、异常与 Task 的对应关系。
3. 主路径从共享只读映射开始，经过写故障、用户态私有化、恢复与重试。核对父子写入隔离，不能用复用原物理帧模拟真实复制的正确性。
4. 保留四个观察边界。R1 检查两个写者分别触发故障，互斥仍需协调。R2 检查恢复子任务不改父任务。R3 检查私有化后父任务写自己的页。R4 区分用户态组合与纯内核自动复制，有限样例不能证明不可表达性。
5. 原计划以 host 单测与 smoke 记录 SPEC-015；历史强主张和提交身份见页首。真实故障递送、数据复制及并发交错需独立证据。

## Explicit Non-Goals

- 不修改 `ops.rs`、`memseg_refine.rs`、`pagewalk.rs`、`state.rs` 的既有语义，不新增 POSIR 一等原语。
- 不实现真实 IDT/trap/访问指令/真实内存复制；`write_fault` 是 host 近似。
- 不实现用户态调度策略或并发仲裁原语；R1 只记录"互斥需用户态协调"这一边界。
- 不横跨另一硬件架构；不把 host 结果提升为真实内核或形式化证据。
