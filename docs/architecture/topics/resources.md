---
id: topic-resources
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-26
---

# 资源生命周期、配额与撤销完成点

返回[主题地图](README.md) · [当前阶段](../../authority/implementation-stages.md)

## 解决的问题与检索词

资源由谁拥有、在哪个域计费？准入失败是否已产生副作用？撤销授权、结算请求和释放物理资源分别在哪里完成？

检索别名：DG-0, DG-1, DG-2, DG-3, STAB-3, STAB-4, owner_space, cap_space, quota, OFD, audit, 生命周期, 配额, 撤销。

## 契约与执行入口

先读[阶段 7 范围裁决](../../superpowers/specs/2026-10-31-stage7-scope-decisions.md)与[缺口收口计划](../../superpowers/plans/2026-12-01-design-gap-closure.md)，再沿下表选择具体契约。DG 编号是跨层工作包，不是新的阶段或完成标记。

| 问题 | 契约 | 实现、纠偏与限制入口 |
|---|---|---|
| 所有者、身份、准入、发布、回收和锁序 | [DG-0 生命周期责任链](../../superpowers/specs/2026-12-03-dg0-resource-lifecycle.md) | [COW↔State 锁序整改](../../superpowers/reports/2026-12-03-dg0-lock-order.md) |
| 物理期限与确认前不回收 | [DG-1 时间域](../../superpowers/specs/2026-12-03-dg1-time-domain.md) | [时间基座与注入模型](../../superpowers/reports/2026-12-03-dg1-time-base.md)；实际 root/TLB 路径另读 [memory](memory.md) |
| 授权失效、在途结算和重启授权 | [DG-2 完整撤销](../../superpowers/specs/2026-12-03-dg2-complete-revocation.md) | [完成点与结算报告](../../superpowers/reports/2026-12-03-dg2-complete-revocation.md)；容器残差另读 [STAB-3](../../superpowers/reports/2026-12-03-stab3-retired-container-token.md) |
| 资源维度、共享收费和审计保留 | [DG-3 配额契约](../../superpowers/specs/2026-12-03-dg3-quota-audit.md) | [审计首片](../../superpowers/reports/2026-12-03-dg3-audit-domain-budget.md) → [会话/OFD、页表与审计后继](../../superpowers/reports/2026-12-04-dg3-remaining-quotas.md) → [主分支合并与口径复核](../../superpowers/reports/2026-12-04-codex-dg3-merge.md) → [I/O 配额 host 模型](../../superpowers/reports/2026-12-05-dg3-io-quota-host-model.md) → [网络服务配额](../../superpowers/reports/2026-12-05-dg3-network-quota-service.md)、[块适配](../../superpowers/reports/2026-12-05-dg3-block-quota-adapter.md)、[域槽复用](../../superpowers/reports/2026-12-05-dg3-domain-slot-reuse.md)、[默认退出语义](../../superpowers/reports/2026-12-05-dg3-network-default-exit.md) → [7-C 全部维度收口](../../superpowers/reports/2026-12-20-7c-quota-completion.md)（[补充契约](../../superpowers/specs/2026-12-20-7c-quota-full-dimensions.md)） |

## 按资源补读

- Task/Capability 准入：[STAB-4a](../../superpowers/reports/2026-12-03-stab4-space-quota.md)；guest 耗尽、隔离与恢复分别见 [Capability](../../superpowers/reports/2026-12-03-stab4b-guest-cap-quota.md)和 [Task](../../superpowers/reports/2026-12-03-stab4c-guest-task-quota.md)。
- 内存计量：分别读[映射页](../../superpowers/reports/2026-12-03-stab4d-mapped-pages.md)、[共享段物理帧](../../superpowers/reports/2026-12-03-stab4f-segment-frames.md)、[按根归属的页表帧](../../superpowers/reports/2026-12-04-dg3-page-table-frames.md)，不要把三个单位合并。
- 消息和文件资源：[IPC 队列](../../superpowers/reports/2026-12-03-stab4e-ipc-queue-quota.md)、[能力空间 OFD 聚合首片](../../superpowers/reports/2026-12-04-dg3-session-ofd.md)，再读上表的 DG-3 后继/合并链。
- 文件对象寿命与持久化读 [vfs](vfs.md)，服务请求与重启读 [recovery](recovery.md)，DMA 静默和设备计费依赖读 [devices](devices.md)。
- 状态归属视角：[Theseus 架构借鉴评估](../../superpowers/specs/2026-12-20-theseus-architecture-adoption.md)建议在资源生命周期表之外补 state spill 账本；仍为提案，不替代 DG-0。

## 源码与测试定位

| 职责 | 路径（含模块内测试） |
|---|---|
| 准入、撤销与审计 | [bootstrap.rs](../../../arch/x86_64/kernel/src/bootstrap.rs)、[gate_audit.rs](../../../arch/x86_64/kernel/src/gate_audit.rs)、[syscall.rs](../../../arch/x86_64/kernel/src/syscall.rs) |
| 页表域账、时间与跨核确认 | [frames.rs](../../../arch/x86_64/kernel/src/frames.rs)、[time.rs](../../../arch/x86_64/kernel/src/time.rs)、[shootdown_probe.rs](../../../arch/x86_64/probe/src/shootdown_probe.rs) |
| 文件引用与会话归属 | [handles.rs](../../../prima-runtime/src/vfs/handles.rs)、[sessions.rs](../../../prima-user/src/sessions.rs)、[service.rs](../../../user/services/src/service.rs) |
| 机器输出校验 | [protocol.rs](../../../xtask/src/protocol.rs)、[qemu.rs](../../../xtask/src/qemu.rs) |

## 证据边界与修改注意

上表指向报告记录，不是本页重新执行的测试。按资源确认 owner、共享计费单位、拒绝时点与释放完成点；局部耗尽和真正全局 fail-stop 分别验收。数值上限只在具体契约中维护。

CPU 时间、磁盘/I/O/网络计量及审计可信导出不能从已存在的内存/句柄配额推导完成；共享能力空间聚合须连读 DG-3 合并链。2026-12-20 补充契约与报告已接入 CPU 周期时间、RedoxFS 已分配空间、块请求与网络默认配额，[后续验证](../../superpowers/reports/2026-12-20-7c-quota-completion.md)补充每核定时器计费和 guest 空间、块租约、内存 UDP 耗尽。网络接收方向、物理设备并行饱和与生产额度转移仍在范围外；组织级复核未做，仍不勾选 7-C。Lean 覆盖范围以 [Lean 映照](../../../lean/README.md)为准，host、guest 探针和定理不能互相替代；本页不签署 7-C/7-D。


2026-12-20 [7-D 选择性撤销收口](../../superpowers/reports/2026-12-20-7d-revocation-completion.md)
补齐死会话槽回收的 Store 侧计数诊断（仅 `revoke-probe`）与 `test-revoke` 十轮 QEMU
敏感探针，复跑 2/4 vCPU `test-shootdown`、`test-restart`、`test-crash-points` 与
`test-storage`，新增 `Formal.Incarnation` 覆盖槽 generation/退休容器/Task 与会话
cookie 不复活（12 定理）。DMA 完成点在本实现中为块服务自持固定 virtio-blk 队列的
`Device::drop` reset 确认前保留缓冲；无 IOMMU/每域 DMA 授权映射（7-F/DRV-1）。会话
证据覆盖 client/direct channel 槽回收，owner 槽耗尽仍为 host 范围；`ns_destroy` 活动
cap 不收槽偏差保留；组织级独立复核未做，7-D 仍不勾选。契约见
[7-D 冻结](../../superpowers/specs/2026-12-20-7d-selective-revocation-completion.md)。
