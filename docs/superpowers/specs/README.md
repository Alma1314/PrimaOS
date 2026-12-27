---
id: specifications-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-27
---

# Specs 索引

[文档中心](../../README.md) · [主题地图](../../architecture/topics/README.md) · [计划](../plans/README.md) · [报告](../reports/README.md) · [兼容台账](../compat/README.md)

| 查阅范围 | 页内跳转 |
|---|---|
| 阶段导航 | [阶段 6–7](#阶段-67阶段6有界技术退出阶段7启动) · [阶段 5](#阶段-5) · [阶段 4](#阶段-4) · [阶段 3](#阶段-3) · [阶段 2 / Framekernel](#阶段-2--framekernel) |
|  | [阶段 1](#阶段-1) · [阶段 0–2 / 形式化与细化](#阶段-02--形式化与细化) |
| 专题与复核 | [跨层生命周期、配额与恢复](#跨层生命周期配额与恢复) · [设备、存储与应用路线](#设备存储与应用路线) · [其它设计与范围入口](#其它设计与范围入口) · [OSTD / 跨项目代码复用](#ostd--跨项目代码复用) · [跨阶段 / 文档体系](#跨阶段--文档体系) |
|  | [跨阶段 / 兼容性验证](#跨阶段--兼容性验证) · [跨阶段 / 架构专题](#跨阶段--架构专题) · [形式化与运行时后继](#形式化与运行时后继) |
| 按批次定位 | [12-22 7-H AArch64 机制](#2026-12-22-7-h-aarch64-机制验证) · [12-22 7-F 设备与持久化](#2026-12-22-7-f-设备与持久化) · [12-20 7-C 配额](#2026-12-20-7-c-配额) · [12-05 并行批次](#2026-12-05-并行批次) |

本目录保存预期语义、接口与设计约束。先读各文档的 status、适用范围及后继修订；规格不表示实现完成。**当前阶段、退出条件与阻塞只查[阶段跟踪](../../authority/implementation-stages.md)**，实跑结果查[报告索引](../reports/README.md)。本页按问题路由，不重复维护实现进度、测试计数或待办快照。

按任务进入：[资源生命周期、配额与撤销](../../architecture/topics/resources.md) · [组件恢复与监督](../../architecture/topics/recovery.md) · [设备与驱动](../../architecture/topics/devices.md) · [全部主题](../../architecture/topics/README.md)。新增文档同步本页、主题路由并运行文档校验；规则见[维护手册](../../architecture/documentation-maintenance.md)，总入口见[文档中心](../../README.md)。

## 2026-12-27 物理时间

[POSIX profile v3 时间增量](2026-12-27-stage5-profile-v3-time.md)（待评审）

[物理时间、期限与 Unix 时间映射提案](2026-12-27-physical-time-v2.md)（待评审）

## 2026-12-27 阶段 7.1 迁移与测量契约

| 日期 | 文档 |
|---|---|
| 2026-12-27 | [7.1-R R6 微内核 IPC 性能分解契约](2026-12-27-stage7-1-r6-ipc-perf-decomposition.md) |
| 2026-12-27 | [7.1-R R7 原生线程分叉契约（SYS_CLONE = 48）](2026-12-27-stage7-1-r7-native-thread-fork.md) |
| 2026-12-27 | [7.1-R R1 P5 可信密封归档契约（活动派生与历史分离）](2026-12-27-stage7-1-r1-p5-history-archive.md) |

## 2026-12-27 架构借鉴提案

[Haiku](2026-12-27-haiku-architecture-adoption.md)

## 2026-12-25 架构借鉴提案

[seL4](2026-12-25-sel4-architecture-adoption.md) · [Genode](2026-12-25-genode-architecture-adoption.md) · [MINIX 3](2026-12-25-minix3-architecture-adoption.md)

## 2026-12-22 7-H AArch64 机制验证

| 日期 | 文档 |
|---|---|
| 2026-12-22 | [7-H AArch64 单核机制验证契约](2026-12-22-stage7-7h-aarch64-mechanisms.md) |

## 2026-12-22 7-E 动态链接

| 日期 | 文档 |
|---|---|
| 2026-12-22 | [7-E 双 personality 有界动态链接契约](2026-12-22-stage7-7e-dynamic-linking-contract.md) |

## 2026-12-22 7-F 设备与持久化

| 日期 | 文档 |
|---|---|
| 2026-12-22 | [阶段 7-F 设备与持久化：IOMMU 域、virtio-net 与系统盘启动契约](2026-12-22-stage7-7f-device-persistence.md) |

## 2026-12-20 7-C 配额

| 日期 | 文档 |
|---|---|
| 2026-12-20 | [7-C 核心资源及 I/O 配额全部维度补充冻结](2026-12-20-7c-quota-full-dimensions.md) |
| 2026-12-20 | [7-D 选择性撤销全部维度完成点、结算与重启规则](2026-12-20-7d-selective-revocation-completion.md) |

## 2026-12-05 并行批次

| 日期 | 文档 |
|---|---|
| 2026-12-05 | [DG-3 磁盘/网络 I/O 配额 host 契约](2026-12-05-dg3-io-quota-host-model.md) |
| 2026-12-05 | [DG-3 网络/块配额服务适配契约](2026-12-05-dg3-io-quota-service-adapters.md) |
| 2026-12-05 | [DG-4 最小后端接口与身份宽化](2026-12-05-dg4-backend-interface.md) |
| 2026-12-05 | [DG-4 RedoxFS 后端映射契约](2026-12-05-dg4-redoxfs-backend-adapter.md) |
| 2026-12-05 | [DG-5 Store WAL 接线契约](2026-12-05-dg5-store-wal-wiring.md) |
| 2026-12-05 | [DG-5 监督者状态机](2026-12-05-dg5-supervisor-state-machine.md) |
| 2026-12-05 | [DG-5 WAL 确认水位与段切换](2026-12-05-dg5-wal-ack-switch.md) |
| 2026-12-05 | [DRV-3 只读/故障/超时/复位矩阵契约](2026-12-05-drv3-matrix-contract.md) |

## 跨层生命周期、配额与恢复

| 日期 | 文档 |
|---|---|
| 2026-12-26 | [阶段 7 补充契约：默认客户端稳定请求身份、有界恢复与服务端独立授权](2026-12-26-stage7-client-identity-recovery.md) |
| 2026-12-26 | [7-G / 7-F：驱动任务在途 I/O 死亡、安全停止与迟到完成拒绝契约](2026-12-26-driver-task-death-recovery.md) |
| 2026-12-26 | [DG-5 / 7-G：监督者与管理器对驱动任务实例的独立监督、重绑与预算](2026-12-26-supervisor-driver-instance-supervision.md) |
| 2026-12-20 | [Theseus OS 架构借鉴评估（提案）](2026-12-20-theseus-architecture-adoption.md) |
| 2026-12-20 | [7-B 非探针 SMP 运行配置与运行期并发契约](2026-12-20-stage7-7b-smp-runtime.md) |
| 2026-12-19 | [阶段 7 子轨 7-A：双 personality profile、视图与隔离契约](2026-12-19-stage7-7a-dual-personality-profile.md) |
| 2026-12-05 | [DG-7-2：IRQ 与 DMA 归属契约（DRV-0 平台）](2026-12-05-dg7-irq-dma-contract.md) |
| 2026-12-05 | [DG-7-1c：MMIO 窗口授权与受限映射](2026-12-05-dg7-mmio-authorization.md) |
| 2026-12-04 | [DG-5-4b-3a：受管服务组（G1）](2026-12-04-dg5-service-group.md) |
| 2026-12-04 | [DG-5-4b/4c：外部监督、管理器重启与持久段再移交](2026-12-04-dg5-supervisor-restart.md) |
| 2026-12-04 | [DG-5-2d-2a：Store WAL 段访问与布局](2026-12-04-dg5-wal-segment-access.md) |
| 2026-12-04 | [DG-7-0：设备公共契约](2026-12-04-dg7-device-contract.md) |
| 2026-12-04 | [DG-6-0：进程、线程与装载事务契约](2026-12-04-dg6-process-transactions.md) |
| 2026-12-04 | [DG-5-0：用户态组件恢复的请求身份、故障窗口与协议框架](2026-12-04-dg5-recovery-protocol.md) |
| 2026-12-03 | [DG-4-0：文件对象身份、实例寿命、打开引用与最小后端接口](2026-12-03-dg4-file-objects.md) |
| 2026-12-03 | [DG-3：配额维度与审计可用性](2026-12-03-dg3-quota-audit.md) |
| 2026-12-03 | [DG-2：完整撤销——撤销域、完成点与重启重新授权](2026-12-03-dg2-complete-revocation.md) |
| 2026-12-03 | [DG-1：统一单调物理时间域与期限约定](2026-12-03-dg1-time-domain.md) |
| 2026-12-03 | [DG-0：资源生命周期总表与一条文件请求的责任链](2026-12-03-dg0-resource-lifecycle.md) |
| 2026-12-03 | [按能力空间的 Segment 物理帧配额](2026-12-03-stab4-segment-frames.md) |
| 2026-12-03 | [按能力空间的 IPC 队列配额](2026-12-03-stab4-ipc-queue-quota.md) |
| 2026-12-03 | [按能力空间的映射页准入](2026-12-03-stab4-mapped-pages.md) |
| 2026-12-03 | [按能力空间的 Task 与 Capability 准入](2026-12-03-stab4-space-quota.md) |
| 2026-12-03 | [容器内退休 Capability 身份的统一映照](2026-12-03-stab3-retired-container-token.md) |

## 设备、存储与应用路线

| 日期 | 文档 |
|---|---|
| 2026-12-04 | [DRV-0：设备测试平台与协议输入冻结](2026-12-04-drv0-platform.md) |
| 2026-12-02 | [Impossible OS 工程实践借鉴提案](2026-12-02-impossible-os-engineering-adoption.md) |
| 2026-12-01 | [RedoxFS 替换 PVFS 与长期 Btrfs 路线](2026-12-01-redoxfs-migration.md) |
| 2026-12-01 | [原生 Windows LibOS 扩展路线](2026-12-01-native-windows-libos-expansion.md) |
| 2026-12-01 | [原生 Linux LibOS 扩展路线](2026-12-01-native-linux-libos-expansion.md) |
| 2026-12-01 | [COSMIC 共享桌面与跨 LibOS 图形接入提案](2026-12-01-cosmic-shared-desktop-proposal.md) |

## 其它设计与范围入口

[Fuchsia 架构借鉴与 Zircon LibOS 立项评估（提案）](2026-12-20-fuchsia-architecture-adoption.md) · [Theseus 架构借鉴评估（提案）](2026-12-20-theseus-architecture-adoption.md) · [Redox 资产复用与架构借鉴评估（提案）](2026-12-06-redox-engineering-adoption.md) · [FS-R3 / DRV-4 真实盘契约](2026-12-06-redoxfs-block-persistence.md) · [Rattle 设计借鉴提案](2026-12-23-rattle-design-adoption.md)

| 日期 | 文档 |
|---|---|
| 2026-12-23 | [Rattle 设计借鉴提案：契约分层、信任边界账本与面向 Agent 的证明纪律](2026-12-23-rattle-design-adoption.md) |
| 2026-11-24 | [PrimaOS 异构 ISA 融合内核方案](2026-11-24-heterogeneous-isa-hybrid-execution-design.md) |
| 2026-11-27 | [Windows 计划审计阻断处置：M0 通道、D3b 用户 GS、D4 共享 root](2026-11-27-windows-blocker-decisions.md) |
| 2026-11-27 | [阶段 7 S7-B.1：SMP 状态所有权与按 CPU 分区设计](2026-11-27-stage7-smp-state-partition.md) |
| 2026-11-10 | [LibOS 数据通路改造与批量文件协议首片](2026-11-10-libos-data-path.md) |
| 2026-11-26 | [WIN-M0 有界基线：PE64 宿主模型与未决冻结门](2026-11-26-windows-m0-baseline.md) |
| 2026-10-26 | [静态程序的 persona 与适配层版本护栏](2026-10-26-static-program-contract-design.md) |
| 2026-10-26 | [阶段 5 出口的具体评审工件](2026-10-26-stage5-release-decisions.md) |
| 2026-10-25 | [fork 隔离所需的能力继承裁决](2026-10-25-fork-authority-decision.md) |
| 2026-10-25 | [Capability 位置与溯源 host 模型补齐](2026-10-25-capability-location-model-design.md) |
| 2026-10-25 | [阶段 5 进程与栈边界后继](2026-10-25-process-boundary-followup-design.md) |
| 2026-10-25 | [阶段 5 缺口补强：启动、栈保护、退出及 Rust 最小目标](2026-10-25-stage5-gap-closure-design.md) |
| 2026-10-25 | [POSIX profile v2（冻结）](2026-10-25-stage5-profile-v2.md) |

相关历史纠偏与清理：

- [DG-3：会话/OFD、页表帧与审计准入后继](../reports/2026-12-04-dg3-remaining-quotas.md)
- [codex/dg3-remaining-quotas 合并与 DG-3 口径复核](../reports/2026-12-04-codex-dg3-merge.md)
- [失效候选提案清理与 Git 恢复](../../../archive/reports/2026-11-27-proposal-cleanup.md)
- [阶段 0–5 缺口后继工作记录与统一验收](../../../archive/reports/2026-10-25-stage0-5-gap-followup.md)

## OSTD / 跨项目代码复用

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-asterinas-once-publication-design.md](2026-10-24-asterinas-once-publication-design.md) | Asterinas 参考续篇：一次初始化与启动信息发布 |
| 2026-10-24 | [2026-10-24-asterinas-pod-buffer-design.md](2026-10-24-asterinas-pod-buffer-design.md) | Asterinas 参考续篇：POD 与恢复帧缓冲边界 |
| 2026-10-24 | [2026-10-24-asterinas-reuse-design.md](2026-10-24-asterinas-reuse-design.md) | Asterinas 复用与 OSTD 同步契约 |

## 跨阶段 / 文档体系

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-23 | [2026-10-23-documentation-system-design.md](2026-10-23-documentation-system-design.md) | 文档系统设计与维护契约 |

## 阶段 6–7（阶段6有界技术退出，阶段7启动）

范围裁决、历史候选与工作契约须连读对应报告；旧文中的“未启动”“未冻结”“待验证”仅描述其基线。S6-M1 机制裁决需结合六项决定复审与协议整改，不从单份候选推断可接线或已签署。

| 日期 | 文档 |
|---|---|
| 2026-12-05 | [7-0 G6 门槛冻结协议（数值待定）](2026-12-05-stage7-g6-freeze-protocol.md) |
| 2026-11-06 | [阶段7首片：共享镜像工件互斥契约](2026-11-06-stage7-artifact-exclusion.md) |
| 2026-11-06 | [阶段7启动与首个7-0工程增量](../../../archive/reports/2026-11-06-stage7-start.md) |
| 2026-11-06 | [7-0 CI分组、锁定输入与验收身份契约](2026-11-06-stage7-ci-evidence.md) |
| 2026-11-06 | [7-0 CI分组、锁定输入与验收身份](../../../archive/reports/2026-11-06-stage7-ci-evidence.md) |
| 2026-11-07 | [7-0首次远端CI：嵌套bootloader输入准备整改](../../../archive/reports/2026-11-07-stage7-ci-remediation.md) |
| 2026-10-31 | [阶段 7 范围裁决：双 personality、系统硬化与 AArch64 机制验证](2026-10-31-stage7-scope-decisions.md#72-先基线后门槛) |
| 2026-11-07 | [7-0原始串口证据与Gate内核路径基线](2026-11-07-stage7-gate-baseline.md) |
| 2026-11-07 | [7-0九组CI通过与可复核Gate内核路径基线](../../../archive/reports/2026-11-07-stage7-ci-green-gate-baseline.md) |
| 2026-11-08 | [7-0 Cargo 锁定输入源码与 NOTICE 材料](2026-11-08-stage7-cargo-materials.md) |
| 2026-11-08 | [7-0 根Cargo图依赖源码与NOTICE材料](../../../archive/reports/2026-11-08-stage7-cargo-materials.md) |
| 2026-11-08 | [7-0 源码与验收证据包首片](2026-11-08-stage7-evidence-package.md) |
| 2026-11-08 | [7-0 源码/验收证据包与73056ba主分支CI后继](../../../archive/reports/2026-11-08-stage7-evidence-package.md) |
| 2026-11-08 | [7-0 L1 端到端 LibOS read 基准](2026-11-08-stage7-libos-benchmark.md) |
| 2026-11-08 | [7-0 L1 端到端 LibOS 基准与 C1 自身远端后继](../../../archive/reports/2026-11-08-stage7-libos-benchmark.md) |
| 2026-11-07 | [7-0 C1 用户写保护故障与 COW 测量](2026-11-07-stage7-cow-benchmark.md) |
| 2026-11-07 | [7-0 C1 COW 基准与 IPC 整改自身远端后继](../../../archive/reports/2026-11-07-stage7-cow-benchmark.md) |
| 2026-11-07 | [7-0 I1 授权 IPC 用户往返测量](2026-11-07-stage7-ipc-benchmark.md) |
| 2026-11-07 | [7-0 I1授权IPC往返基线与N1远端后继](../../../archive/reports/2026-11-07-stage7-ipc-benchmark.md) |
| 2026-11-07 | [7-0 N1原生syscall用户往返测量](2026-11-07-stage7-native-syscall-benchmark.md) |
| 2026-11-07 | [7-0 N1原生syscall基线与G5远端后继](../../../archive/reports/2026-11-07-stage7-native-syscall-benchmark.md) |
| 2026-11-07 | [7-0 G5用户态Gate调用往返测量](2026-11-07-stage7-gate-user-benchmark.md) |
| 2026-11-07 | [7-0 G5用户态Gate往返基线与普通回归](../../../archive/reports/2026-11-07-stage7-gate-user-benchmark.md) |
| 2026-11-06 | [Gate请求根的审计承载历史](2026-11-06-gate-request-audit-history.md) |
| 2026-11-02 | [S6-M4：受管进程复制和映像替换](2026-11-02-stage6-gate-process.md) |
| 2026-11-01 | [S6-M4：独立授权的 Gate 用户上下文](2026-11-01-stage6-gate-context.md) |
| 2026-11-01 | [S6-M4：用户态 Linux 信号与 P1 续体](2026-11-01-stage6-linux-signals.md) |
| 2026-11-01 | [S6-M4：同一 Gate 下受管理的共享 root 线程](2026-11-01-stage6-gate-threads.md) |
| 2026-11-01 | [S6-M4：用户态 clone、TLS 与 futex 等待](2026-11-01-stage6-linux-futex.md) |
| 2026-11-01 | [S6-M2/M3：受管理的停车、装载与 TLS](2026-11-01-stage6-managed-launch.md) |
| 2026-10-31 | [阶段 7 范围裁决：双 personality、系统硬化与 AArch64 机制验证](2026-10-31-stage7-scope-decisions.md) |
| 2026-10-31 | [S6-M2：大映像帧向量与有界资源预算](2026-10-31-stage6-exec-frame-capacity.md) |
| 2026-10-31 | [S6-M2：按需读取原生 exec 的 ELF 输入](2026-10-31-stage6-streamed-elf-input.md) |
| 2026-10-28 | [阶段 6–7 前置裁决（D11–D16）](2026-10-28-stage6-7-release-decisions.md) |
| 2026-10-29 | [S6-M1 递送设计：OS 中立的同步 syscall 门控（proposal）](2026-10-29-stage6-m1-delivery-design.md) |
| 2026-10-29 | [S6-M1 递送机制的六项裁决（D17–D22）](2026-10-29-stage6-m1-mechanism-decisions.md) |
| 2026-10-29 | [S6-M1 六项决定复审：保留最小路线，纠正安全与活性主张](../../../archive/reports/2026-10-29-stage6-m1-decision-review.md) |

## 阶段 5

本轮进程后继：[fork 续执行、COW 提交与等待写回](2026-10-24-fork-continuation-design.md)。

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-musl-port-boundary-design.md](2026-10-24-musl-port-boundary-design.md) | musl 静态移植：调用边界、fd 控制与可重放构建 |
| 2026-10-23 | [2026-10-23-vfs-libos-foundation-design.md](2026-10-23-vfs-libos-foundation-design.md) | VFS 打开对象与 LibOS 适配边界 |
| 2026-10-22 | [2026-10-22-stage5-m11-file-mutation-design.md](2026-10-22-stage5-m11-file-mutation-design.md) | 阶段 5 / M11：文件树变更（设计） |
| 2026-10-22 | [2026-10-22-stage5-m12-c-startup-exit-design.md](2026-10-22-stage5-m12-c-startup-exit-design.md) | 阶段 5 / M12：C 启动、退出与 fd 清理（设计） |
| 2026-10-22 | [2026-10-22-stage5-m13a-vfs-links-design.md](2026-10-22-stage5-m13a-vfs-links-design.md) | 阶段 5 / M13a：符号链接、rename 与 fchdir（设计） |
| 2026-10-22 | [2026-10-22-stage5-m13b-permissions-stdio-design.md](2026-10-22-stage5-m13b-permissions-stdio-design.md) | 阶段 5 / M13b：权限位、umask 与 stdio 文件 API（设计） |
| 2026-10-23 | [2026-10-23-stage5-m19-loopback-udp-design.md](2026-10-23-stage5-m19-loopback-udp-design.md) | 阶段 5 / M19：用户态 loopback IPv4/UDP 子集（设计） |
| 2026-10-23 | [2026-10-23-stage5-m14-tty-input-design.md](2026-10-23-stage5-m14-tty-input-design.md) | 阶段 5 / M14：tty 输入与最小 console（设计） |
| 2026-10-23 | [2026-10-23-stage5-m15-process-thread-wait-design.md](2026-10-23-stage5-m15-process-thread-wait-design.md) | 阶段 5 / M15：Process/Thread/ShareGroup 与 WaitObject（D3 提案） |
| 2026-10-23 | [2026-10-23-stage5-m17-fork-exec-design.md](2026-10-23-stage5-m17-fork-exec-design.md) | 阶段 5 / M17：fork/execve/wait4（D3 提案） |
| 2026-10-23 | [2026-10-23-stage5-m17c2-exec-syscall.md](2026-10-23-stage5-m17c2-exec-syscall.md) | 阶段 5 / M17c-2：execve syscall 契约 |
| 2026-10-21 | [2026-10-21-stage5-m10-anon-memory-design.md](2026-10-21-stage5-m10-anon-memory-design.md) | 阶段 5 / M10：匿名内存与保护（设计） |
| 2026-10-20 | [2026-10-20-stage5-user-vfs-design.md](2026-10-20-stage5-user-vfs-design.md) | 阶段 5 / M8：用户态 VFS/rootfs、通用 fd 与多级路径（设计） |
| 2026-10-20 | [2026-10-20-stage5-profile-v1.md](2026-10-20-stage5-profile-v1.md) | 阶段 5 POSIX profile v1（delta，提案） |
| 2026-10-18 | [2026-10-18-stage5-profile-v0.md](2026-10-18-stage5-profile-v0.md) | 阶段 5 POSIX profile v0（冻结） |

## 阶段 4

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-native-runtime-service-design.md](2026-10-24-native-runtime-service-design.md) | 原生运行时与服务：握手和分片事务边界 |
| 2026-10-13 | [2026-10-13-stage4-string-service-names-design.md](2026-10-13-stage4-string-service-names-design.md) | SPEC-101 设计：字符串服务名与端点名的运行期指派（闭合 SPEC-095 §5.1） |
| 2026-10-13 | [2026-10-13-stage4-ring3-service-manager-design.md](2026-10-13-stage4-ring3-service-manager-design.md) | SPEC-102 设计：把服务管理器迁到 ring3 Rust（服务机制收敛） |
| 2026-10-12 | [2026-10-12-stage4-runtime-service-registry-design.md](2026-10-12-stage4-runtime-service-registry-design.md) | SPEC-095 设计：运行期服务注册表（闭合 SPEC-093 §5.2） |
| 2026-10-12 | [2026-10-12-stage4-alpha-independent-stack-design.md](2026-10-12-stage4-alpha-independent-stack-design.md) | SPEC-094 设计：`ALPHA` 端点独立栈段（闭合 SPEC-093 §5.1） |
| 2026-10-11 | [2026-10-11-stage4-vspace-arena-design.md](2026-10-11-stage4-vspace-arena-design.md) | SPEC-091 设计：逻辑 vspace 存储移出 `BootstrapState`（arena 化） |
| 2026-10-11 | [2026-10-11-stage4-service-manager-design.md](2026-10-11-stage4-service-manager-design.md) | SPEC-090 设计：服务管理器（init 按名解析并路由） |
| 2026-10-11 | [2026-10-11-stage4-multi-endpoint-service-design.md](2026-10-11-stage4-multi-endpoint-service-design.md) | SPEC-092 设计：独立第二服务端点（init 按名路由到不同任务） |
| 2026-10-11 | [2026-10-11-stage4-independent-service-images-design.md](2026-10-11-stage4-independent-service-images-design.md) | SPEC-093 设计：独立第二服务端点（独立二进制映像 + 独立物理栈段） |
| 2026-10-10 | [2026-10-10-stage4-service-negotiation-design.md](2026-10-10-stage4-service-negotiation-design.md) | SPEC-088 设计：服务端解析与协商（阶段 4 S4-D2 前置） |
| 2026-10-10 | [2026-10-10-stage4-ring3-runtime-hello-design.md](2026-10-10-stage4-ring3-runtime-hello-design.md) | SPEC-085 设计：阶段 4 独立 ring3 原生客户端与 IPC Hello 握手 |
| 2026-10-10 | [2026-10-10-stage4-init-client-handshake-design.md](2026-10-10-stage4-init-client-handshake-design.md) | SPEC-087 设计：init ↔ 存活 ring3 客户端双向握手 |
| 2026-09-25 | [2026-09-25-stage4-runtime-api-design.md](2026-09-25-stage4-runtime-api-design.md) | SPEC-084 设计：阶段 4 Prima 原生运行时 API 与版本规则 |

## 阶段 3

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-09-25 | [2026-09-25-stage3-timer-design.md](2026-09-25-stage3-timer-design.md) | 切片 AK 设计：阶段 3 第二片 —— Timer（§10 全量） |
| 2026-09-25 | [2026-09-25-stage3-namespace-design.md](2026-09-25-stage3-namespace-design.md) | 切片 AJ 设计：阶段 3 第一片 —— Namespace 路径操作（§11 全量） |
| 2026-09-25 | [2026-09-25-stage3-audit-trace-design.md](2026-09-25-stage3-audit-trace-design.md) | 切片 AL 设计：阶段 3 第三片 —— `audit(cap)` 审计查询（§13.2） |

## 阶段 2 / Framekernel

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-kernel-handle-model-design.md](2026-10-24-kernel-handle-model-design.md) | 内核句柄耗尽与 Lean 迁移模型 |
| 2026-09-25 | [2026-09-25-framekernel-skeleton-design.md](2026-09-25-framekernel-skeleton-design.md) | 切片 AE 设计：framekernel 分层与 unsafe 收敛（SPEC-076） |
| 2026-09-25 | [2026-09-25-framekernel-mm-pod-design.md](2026-09-25-framekernel-mm-pod-design.md) | 切片 AF 设计：物理内存与页表 POD 收敛（SPEC-077） |
| 2026-09-25 | [2026-09-25-framekernel-global-state-design.md](2026-09-25-framekernel-global-state-design.md) | 切片 AG 设计：内核全局状态 safe 化（SPEC-078） |
| 2026-09-25 | [2026-09-25-framekernel-entry-inversion-design.md](2026-09-25-framekernel-entry-inversion-design.md) | 切片 AH 设计：trap/syscall 入口回调反转 + IDT/GDT 下沉（SPEC-079） |
| 2026-09-25 | [2026-09-25-framekernel-closure-design.md](2026-09-25-framekernel-closure-design.md) | 切片 AI 设计：收口与 TCB 量化（SPEC-080） |
| 2026-09-24 | [2026-09-24-stage2-self-built-cr3-design.md](2026-09-24-stage2-self-built-cr3-design.md) | 切片 X 设计：自建内核 CR3 与镜像逐页映射（ISSUE-AUTH-001） |
| 2026-09-24 | [2026-09-24-stage2-scheduler-state-audit-design.md](2026-09-24-stage2-scheduler-state-audit-design.md) | 切片 Z 设计：调度路径的 `TaskStateChanged` 与审计容量（ISSUE-TASK-003） |
| 2026-09-24 | [2026-09-24-stage2-reclaim-predicate-tightening-design.md](2026-09-24-stage2-reclaim-predicate-tightening-design.md) | 切片 AC 设计：内核回收判据收紧（SPEC-074） |
| 2026-09-24 | [2026-09-24-stage2-kernel-reclaim-design.md](2026-09-24-stage2-kernel-reclaim-design.md) | 切片 AA 设计：§8.2 内核回收路径（`KernelActor`，无 `task_cap`） |
| 2026-09-24 | [2026-09-24-stage2-faulted-state-machine-design.md](2026-09-24-stage2-faulted-state-machine-design.md) | 切片 Y 设计：`TaskStatus::Faulted` 状态机与 §12.5 迁移入口（ISSUE-TASK-001） |
| 2026-09-24 | [2026-09-24-stage2-exc-resume-design.md](2026-09-24-stage2-exc-resume-design.md) | 切片 AB 设计：§12.10 `exc_resume` 用户化（`KernelActor` 代调） |
| 2026-09-24 | [2026-09-24-stage2-audit-storage-refactor-design.md](2026-09-24-stage2-audit-storage-refactor-design.md) | 切片 AD 设计：审计存储重构（SPEC-075） |
| 2026-09-23 | [2026-09-23-stage2-image-frame-vector-design.md](2026-09-23-stage2-image-frame-vector-design.md) | 切片 W 设计：image Segment 的真实逐帧向量（ISSUE-FRAME-001） |
| 2026-09-17 | [2026-09-17-stage2-task-self-destroy-design.md](2026-09-17-stage2-task-self-destroy-design.md) | 切片 V 设计：Task 自毁与延迟帧归还（ISSUE-TASK-002） |
| 2026-09-17 | [2026-09-17-stage2-task-lifecycle-design.md](2026-09-17-stage2-task-lifecycle-design.md) | 切片 T 设计：Task create/yield/destroy 用户原语与单核调度（S2-D4） |
| 2026-09-17 | [2026-09-17-stage2-platform-cap-handover-design.md](2026-09-17-stage2-platform-cap-handover-design.md) | 切片 U 设计：平台段 Capability 按属主移交（ISSUE-AUTH-002 剩余项） |
| 2026-09-16 | [2026-09-16-stage2-ipc-user-surface-design.md](2026-09-16-stage2-ipc-user-surface-design.md) | 切片 S 设计：IPC 用户化与两 ring3 任务共享 Segment |
| 2026-09-16 | [2026-09-16-stage2-handles-caps-segments-design.md](2026-09-16-stage2-handles-caps-segments-design.md) | 切片 Q 设计：阶段 2 启动——句柄编码、Capability 生命周期、Segment 原语 |
| 2026-09-16 | [2026-09-16-stage2-bringup-segment-migration-design.md](2026-09-16-stage2-bringup-segment-migration-design.md) | 切片 R 设计：bring-up 13 区域迁移为真实 Segment 对象 |

## 阶段 1

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-09-16 | [2026-09-16-stage1-closure-design.md](2026-09-16-stage1-closure-design.md) | 切片 P 设计：阶段 1 退出条件——帧唯一归属与初始 Authority 物化 |
| 2026-09-05 | [2026-09-05-pf-error-code-semantics-design.md](2026-09-05-pf-error-code-semantics-design.md) | 切片 C(续)设计：#PF error-code 捕获与写保护语义分类 |
| 2026-08-17 | [2026-08-17-physmem-discovery-design.md](2026-08-17-physmem-discovery-design.md) | 物理内存发现（physmem discovery）设计 |
| 2026-08-17 | [2026-08-17-page-gdt-idt-trap-design.md](2026-08-17-page-gdt-idt-trap-design.md) | 页表/GDT/IDT/trap 框架设计（S1-D4，切片 B） |
| 2026-08-04 | [2026-08-04-stage1-boot-slice-design.md](2026-08-04-stage1-boot-slice-design.md) | Prima OS 阶段 1 启动闭环设计 |

## 阶段 0–2 / 形式化与细化

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-08-18 | [2026-08-18-blk001-lean-formal-model-design.md](2026-08-18-blk001-lean-formal-model-design.md) | BLK-001 形式化模型工件：Lean 4 可执行模型 + cosir 对拍 |
| 2026-08-16 | [2026-08-16-primaos-audit-remediation-design.md](2026-08-16-primaos-audit-remediation-design.md) | PrimaOS 审计缺陷修复设计 |
| 2026-08-15 | [2026-08-15-tlb-refine-design.md](2026-08-15-tlb-refine-design.md) | TLB 细化（tlb_refine）设计 |
| 2026-08-14 | [2026-08-14-cow-refinement-design.md](2026-08-14-cow-refinement-design.md) | COW fork 组合协议细化：cow_refine 验证层设计 |
| 2026-08-12 | [2026-08-12-refinement-audit-remediation-design.md](2026-08-12-refinement-audit-remediation-design.md) | PrimaOS 细化审查纠偏设计 |
| 2026-08-12 | [2026-08-12-memseg-pagewalk-refinement-design.md](2026-08-12-memseg-pagewalk-refinement-design.md) | BLK-002 细化续：MemorySegment 页表 ↔ vspace 细化 |
| 2026-08-07 | [2026-08-07-exc-resume-design.md](2026-08-07-exc-resume-design.md) | exception 恢复细化：exc_resume 原语设计 |
| 2026-08-07 | [2026-08-07-blk002-refinement-design.md](2026-08-07-blk002-refinement-design.md) | BLK-002 细化草案：x86_64 MachineState → POSIR State |

## 跨阶段 / 兼容性验证

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-09-15 | [2026-09-15-linux-trace-compat-design.md](2026-09-15-linux-trace-compat-design.md) | 切片 P 设计：Linux trace 与有界 COMPAT-TEST（`cow-write-fault`） |

## 跨阶段 / 架构专题

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-12-23 | [2026-12-23-multiarch-refactor.md](2026-12-23-multiarch-refactor.md) | 多架构工程与公共内核重构设计（提案） |
| 2026-11-27 | [2026-11-24-heterogeneous-isa-hybrid-execution-design.md](2026-11-24-heterogeneous-isa-hybrid-execution-design.md) | PrimaOS 异构 ISA 融合内核方案（工作设计） |
| 2026-10-15 | [2026-10-15-exokernel-alignment-design.md](2026-10-15-exokernel-alignment-design.md) | Exokernel 对齐：规划与实现逻辑优化设计（提案） |
| 2026-10-14 | [2026-10-14-dual-personality-holder-model-design.md](2026-10-14-dual-personality-holder-model-design.md) | 双人格 Holder 模型设计草案：AddressSpace / CapTable / ShareGroup / Thread |


## 形式化与运行时后继

下表保留原历史增量入口；实际验收与后继范围从各文档和阶段跟踪读取。

| 日期 | 文档 |
|---|---|
| 2026-10-26 | [S5-D6：Rust 目标与 std 范围裁决](2026-10-26-rust-d6-scope-decision.md) |
| 2026-10-26 | [位置模型与 Timer、异常、等待和远端数据通路的组合](2026-10-26-event-authority-model-design.md) |
| 2026-10-27 | [Prima POSIX std 后端](2026-10-27-posix-std-backend-design.md) |
| 2026-10-29 | [S6-M1 协议收口：候选 A、单服务者与不可警报等待](2026-10-29-stage6-m1-protocol.md) |
| 2026-10-29 | [S6-M1 当前评审阻塞整改、COSIR 技术评审与 7-A 有界探索](../../../archive/reports/2026-10-29-stage6-m1-blocker-closure.md) |
| 2026-10-31 | [Rust 句柄源码到 Lean 的首个细化切片](2026-10-31-rust-handle-refinement-design.md) |
