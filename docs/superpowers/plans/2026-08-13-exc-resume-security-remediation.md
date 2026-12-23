# exc_resume Security Remediation Implementation Plan

[设计与验收约束](../specs/2026-08-12-refinement-audit-remediation-design.md) · [原文恢复](../reports/2026-12-21-documentation-body-review.md) · [阶段跟踪](../../authority/implementation-stages.md)

## 已知问题与纠偏计划

下表保留原计划立项时的问题与状态。阶段一、阶段二指这次整改的内部顺序。实际处置以阶段跟踪和对应报告为准。

| ISSUE ID | 问题与影响 | 当时证据 | 工作范围 | 原验收条件 | 立项状态 |
|---|---|---|---|---|---|
| ISSUE-EXC-001 | exc_resume 未检查 Capability、持有者、活跃状态和订阅 | MODEL-TEST 缺口 | 阶段二 | 每项授权 mutation 原子失败 | Open |
| ISSUE-EXC-002 | 恢复帧没有实际字节编码，RIP/RSP/CS/SS/RFLAGS 未完整验证 | MODEL-TEST 缺口 | 阶段二 | wire-format 与字段 mutation tests 通过 | Open |
| ISSUE-EXC-003 | 成功恢复未清零用户帧、保存 kernel frame 或追加 Audit | MODEL-TEST 缺口 | 阶段二 | 成功提交顺序和重复消费测试通过 | Open |
| ISSUE-EXC-004 | §12.9/§12.10、旧设计与实现接口矛盾 | REFINEMENT-DESIGN 不一致 | 阶段二 | 三份文档与最终接口一致 | Open |

## 验证重点

前置为[内存整改](2026-08-12-memseg-refinement-remediation.md)的独立复核。先验证 source 和 frame 两条能力、持有者、订阅与可恢复性，再按 16 字节对齐、0xA0 字节小端格式解码。旧版 0x88、裸对象 ID 和 resume_vaddr 路径仅作纠偏对照。

逐项变异 RIP、RSP、CS、SS、RFLAGS、偏移、异常种类与 pending 记录。任何拒绝均比较完整 State。成功时仅清零帧区间、保存内核帧并追加审计；重复调用应返回 NoPendingException 且不再改变状态。原模型的不可恢复分配失败不属于 ResumeError。

## 原任务顺序

- Task 1: 登记阶段二 ISSUE 并建立可比较状态
- Task 2: 定义固定 SretFrame wire format
- Task 3: 通过 Capability 授权 `exc_resume`
- Task 4: 解码并验证恢复帧
- Task 5: 原子消费、kernel frame 和 Audit
- Task 6: 同步规范和证据边界
- Task 7: 阶段二总验收与独立审查

## Explicit Non-Goals

- 不修改 `kernel/src/main.rs`，不接入 IDT/trap/`iretq`。
- 不实现完整 Capability 派生、移动、撤销系统。
- 不实现通用 subscription 生命周期或 Audit 查询。
- 不增加 ARM/RISC-V frame。
- 不让 schedule 模拟寄存器加载或清空 kernel frame。
- 不把 host 模型测试提升为真实内核或形式化证据。
