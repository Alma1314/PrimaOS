---
id: topic-recovery
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-26
---

# 用户态组件恢复、WAL 与监督

返回[主题地图](README.md) · [当前阶段](../../authority/implementation-stages.md)

## 解决的问题与检索词

请求执行后回复丢失如何处理？重连能否复用请求身份？谁保留服务状态、终止旧组件并重启管理器？

检索别名：DG-5, STAB-5, WAL, RequestLog, ClientRequestId, QUERY, Unknown, ASYNC_OPEN_RECOVERY, supervisor, ServiceGroupId, 去重, 水位, 恢复。

## 契约与阅读顺序

1. [阶段 7 范围](../../superpowers/specs/2026-10-31-stage7-scope-decisions.md)与[缺口收口计划](../../superpowers/plans/2026-12-01-design-gap-closure.md)：确认组件、故障窗口与端到端操作范围。
2. [DG-5 请求身份、WAL 与恢复协议](../../superpowers/specs/2026-12-04-dg5-recovery-protocol.md)：身份、实例代次、受理/副作用/结果窗口及 Unknown 出口。
3. [Store WAL 段访问](../../superpowers/specs/2026-12-04-dg5-wal-segment-access.md)：当前布局、安全不变量与映射权限；结合下表的段扩容报告理解早期布局修订。
4. [外部监督与重启顺序](../../superpowers/specs/2026-12-04-dg5-supervisor-restart.md) → [受管服务组 G1](../../superpowers/specs/2026-12-04-dg5-service-group.md)：持久段归属、旧组终止、重新授权和发布顺序。
5. [Theseus 架构借鉴评估](../../superpowers/specs/2026-12-20-theseus-architecture-adoption.md)：服务清单与依赖图、状态归属账本、计划内热替换候选；仍为提案，不替代 DG-5 协议与现有证据。

## 实现与证据链

| 路径 | 按顺序读取 | 需要区分的观察 |
|---|---|---|
| 日志与请求状态 | [编解码](../../superpowers/reports/2026-12-04-dg5-wal-codec.md) → [追加写入](../../superpowers/reports/2026-12-04-dg5-wal-writer.md) → [请求表重建](../../superpowers/reports/2026-12-04-dg5-request-table.md) → [批恢复包装](../../superpowers/reports/2026-12-04-dg5-batch-recovery.md) | host 状态机与字节缓冲测试，不等于服务重启 |
| Store 接线 | [段扩容与初始化](../../superpowers/reports/2026-12-04-dg5-store-wal-init.md) → [WAL 句柄与确认消息](../../superpowers/reports/2026-12-04-dg5-service-wal-handle.md) → [opt-in 批数据面](../../superpowers/reports/2026-12-04-dg5-optin-drain.md) | 普通会话与恢复会话分开解释；接线存在不等于客户端已触发 |
| 首份机器证据 | [重连重发去重](../../superpowers/reports/2026-12-04-dg5-recovery-probe.md) → [QUERY 探针](../../superpowers/reports/2026-12-04-dg5-query-probe.md) → [Store 进程重启与重连（QEMU）](../../superpowers/reports/2026-12-18-dg5-store-restart-qemu.md) → [崩溃点故障注入与查询出口（QEMU）](../../superpowers/reports/2026-12-18-dg5-crash-points-qemu.md) → [恢复路径 Segment 孤儿回收与配额对账](../../superpowers/reports/2026-12-18-dg5-recovery-quota-reclaim.md) | 前两片为同实例会话重连；重启片在 `store-restart` feature 镜像中销毁并重建 Store 任务，持久段/卷/WAL 与同 Task cookie 重连；崩溃点片在同一替换通道上让 Store 在受理/Effect/执行/Result 边界自毁，查询与重试出口分窗验证（自包含镜像，完整矩阵由 test-restart 覆盖）；孤儿回收片补内核零引用用户 Segment 回收使崩溃通道段配额对账，未接监督者/管理器重启 |
| 保留与回收 | [挂载与水位](../../superpowers/reports/2026-12-04-dg5-attach-watermark.md) → [确认水位与表项回收](../../superpowers/reports/2026-12-04-dg5-ack-retention.md) → [段压实](../../superpowers/reports/2026-12-04-dg5-compaction.md) → [确认持久化与原子段切换](../../superpowers/reports/2026-12-05-dg5-wal-ack-crash-window.md) → [Store 服务接线与重连续发](../../superpowers/reports/2026-12-05-dg5-store-wal-wiring.md) | OPEN 水位回复、确认发送与段切换分别核对；Store 接线与重连为 host 片，QEMU、跨进程重启与断电未做 |
| 失败决策 | [客户端查询决策](../../superpowers/reports/2026-12-04-dg5-client-query.md)、[副作用对账](../../superpowers/reports/2026-12-04-dg5-reconcile.md) | Unknown 不能盲目重放，查询状态不自动证明外部副作用 |
| 监督与旧组件清理 | [重启预算模型](../../superpowers/reports/2026-12-04-dg5-restart-budget.md) → [服务组 host 模型](../../superpowers/reports/2026-12-04-dg5-group-model.md) → [组内核能力与 syscall](../../superpowers/reports/2026-12-04-dg5-group-kernel.md) → [管理器接入](../../superpowers/reports/2026-12-04-dg5-group-manager.md) → [监督者状态机 host 片](../../superpowers/reports/2026-12-05-dg5-supervisor-restart-host.md) → [执行器与内核启动证据](../../superpowers/reports/2026-12-05-dg5-supervisor-boot-wiring.md) → [监督者启动接线（QEMU）](../../superpowers/reports/2026-12-18-dg5-supervisor-boot-wiring-qemu.md) → [监督者死亡检测（QEMU）](../../superpowers/reports/2026-12-18-dg5-supervisor-death-detection-qemu.md) → [管理器重启注入与预算耗尽（QEMU）](../../superpowers/reports/2026-12-18-dg5-supervisor-restart-qemu.md) → [监督者崩溃注入与显式降级（QEMU）](../../superpowers/reports/2026-12-18-dg5-supervisor-crash-qemu.md) → [Store 段所有权迁移（QEMU）](../../superpowers/reports/2026-12-18-dg5-supervisor-store-qemu.md) → [Store 段根跨管理器重启保留与再派生（QEMU）](../../superpowers/reports/2026-12-18-dg5-supervisor-store-restart-qemu.md) → [管理器重启后服务重建、名字再授权与客户端重连（QEMU）](../../superpowers/reports/2026-12-18-dg5-manager-recovery-qemu.md) → [监督者放弃重启时段根释放与段移交失败注入（QEMU）](../../superpowers/reports/2026-12-18-dg5-supervisor-release-qemu.md) | 前段为 host/内核能力；feature 启动片由监督者创建/转发管理器引导流量，死亡检测片以 `SYS_RECV_NONBLOCK` 轮询 cookie 检测管理器自毁并合成带标记收尾；restart 片在 `supervisor-restart` 镜像中移交 GroupDestroy 副本，监督者销毁旧组（G1-e）、按预算重启新 epoch 并在就绪前重复崩溃时耗尽停止；crash 片注入监督者自毁，剩余矩阵用例继续通过，监督者临终移交 init 回发凭据并由管理器带 `0xDE6D` 标记直发 FINISH，无替代监督者；store 片在 `supervisor-store` 镜像中由监督者在管理器之前持有 Store 控制段与卷块根、只移交仅映射副本并在 Store 重启时从同一根再派生；store-restart 片组合管理器重启，监督者跨死亡保留段根并向新 epoch 再派生、以 `restarts` 高位签认收齐；manager-recovery 片在同一重启上让 init 再移交 Namespace、新管理器重建 base 服务+tty 并把 `fs` 重绑到新实例，受管组外探针重新解析后完成查询/ESTALE/去重/文件读回；release 片在预算耗尽停止时释放四段根并在停止标记置 `0x80`，并注入重启实例段移交失败验证有界停止与清理；驱动/LibOS 恢复、默认客户端、再派生/Store 重启失败注入仍未完成 |

[阶段 7 审查后继](../../superpowers/reports/2026-12-04-stage7-implementation-review.md)修复恢复控制面准入、压实结果代次/内存确认表和回收后的续发水位；V5 `recovery_controls` 验证关闭、普通与重置会话的 QUERY/CONFIRM 拒绝。压实修复仍为 host 范围，确认表不因本片成为持久记录。

## 源码与测试定位

- [recovery.rs](../../../prima-runtime/src/recovery.rs)：WAL 编解码与扫描；[requests.rs](../../../prima-runtime/src/recovery/requests.rs)：请求表、查询与保留。
- [batch.rs](../../../prima-runtime/src/recovery/batch.rs)、[client.rs](../../../prima-runtime/src/recovery/client.rs)、[reconcile.rs](../../../prima-runtime/src/recovery/reconcile.rs)：批处理包装、客户端决策与对账。
- [supervisor.rs](../../../prima-runtime/src/recovery/supervisor.rs)、[group.rs](../../../arch/x86_64/kernel/src/group.rs)：预算与组模型；[bootstrap.rs](../../../arch/x86_64/kernel/src/bootstrap.rs)、[syscall.rs](../../../arch/x86_64/kernel/src/syscall.rs)：组能力与 91–93 接线；[servicemgr.rs](../../../user/services/src/servicemgr.rs)、[supervisor.rs](../../../user/services/src/supervisor.rs)：管理器组接线与监督者重启驱动位置。
- [bulk.rs](../../../prima-runtime/src/bulk.rs)、[service.rs](../../../user/services/src/service.rs)：线协议与 Store 服务；[prima_async_probe.h](../../../libos/linux/c/prima_async_probe.h)、[protocol.rs](../../../xtask/src/protocol.rs)：V5 探针与校验。

## 证据边界与修改注意

本页引用已有报告，未新增运行证据。`cargo xtask test-async` 的恢复用例与默认 BIOS 套件的回归范围不同；具体命令、输入和失败读原报告。

### 按故障范围选择 QEMU 用例

会话重连、Store 替换、管理器重启和整机跨启动分别取证。

| 用例 | 观察与限制 |
|---|---|
| `test-restart` |  Store 任务替换的 QEMU 证据（feature 专用控制面，管理器持有持久段根） |
| `test-supervisor-restart` | 监督者销毁旧受管组并按预算重启/耗尽停止的 QEMU 证据 |
| `test-supervisor-crash` | 监督者崩溃后剩余组件继续与显式降级收尾的 QEMU 证据（不自动恢复监督者） |
| `test-supervisor-store` | 监督者持有 Store 控制段/卷块根、只移交仅映射副本并在 Store 重启时从同一根再派生的 QEMU 证据 |
| `test-supervisor-store-restart` | 该所有权跨管理器死亡保留并向新 epoch 再派生的移交层证据 |
| `test-manager-recovery` | 让 init 再次移交根 Namespace、新管理器重建 log/ns/store+tty、Store 就绪后撤销旧 `fs`/`svc` 并重新绑定 `fs`，受管组外探针重新解析后同 Task cookie 重连并完成查询旧结果、旧 OPEN `ESTALE`、旧 fd 拒绝、新独占 OPEN 重连去重、旧文件读回与持久确认水位（`restarts=0xC0` 需 Store 就绪与客户端恢复完成） |
| `test-supervisor-release` | 在预算耗尽停止时显式销毁 Store 四段根并在停止标记置 `0x80`，且以失败注入覆盖重启实例段移交失败的有界停止与清理 |
| `test-crash-points` | 五个冻结崩溃窗口的 QEMU 查询/重试出口证据（受理前 `NotFound`、受理后 `InProgress`、Effect/执行后 `Unknown` 不重放区分目标存在性、Result 后 `Complete`/`ESTALE`），并修复 Store 替换未销毁旧栈/数据段的泄漏，内核零引用用户 Segment 回收补齐崩溃 Store 异步通道根段的配额对账 |

64 Segment/1280 能力历史预算未放宽（[7-G 退出就绪评估](../../superpowers/reports/2026-12-18-stage7-g-exit-readiness.md) 记录未签署原因与依赖）。重建范围仅基础服务+tty，默认客户端接入、驱动/LibOS 恢复、再派生/Store 重启失败注入与断电持久仍未做。内存 WAL 与持久卷不等于磁盘提交；受管组不是配额聚合域；旧句柄不能因重启复活。当前证据不能据此签署 7-G，外部副作用和未知结果仍按冻结操作范围解释。修改身份、水位、段布局或重启顺序时，连读 [resources](resources.md)、[vfs](vfs.md)及失败链。


2026-12-20 [7-D 选择性撤销收口](../../superpowers/reports/2026-12-20-7d-revocation-completion.md)
用 `test-revoke` 确认会话死亡回收的 QEMU 敏感性（Store 诊断计数 + 十轮超过每 Process
8 条预算的死 Task 重建），并复跑 `test-restart`（14 用例两轮，旧 fd/OPEN `ESTALE`）、
`test-crash-points`（6 用例两轮，五窗口结算）与 `test-async`（13 用例两轮）。新增
`Formal.Incarnation` 覆盖重启后旧 Task cookie、旧会话 cookie 与槽位复用不复活授权；
owner 槽耗尽、多 CPU 同时撤销与整机断电持久未纳入。7-D 仍不勾选。

## 动态应用恢复边界

管理器恢复探针从原生动态入口触发重启，检查共享库 TLS 延续。Linux 的重新装载只覆盖绑定失败，不证明 Linux 服务崩溃透明恢复。见[范围与证据](../../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md)。

原生变体 3 也覆盖 Store 五个崩溃窗口。设备重建另用专用镜像验证。见[7-G 恢复矩阵](../../superpowers/reports/2026-12-18-stage7-g-exit-readiness.md)。
