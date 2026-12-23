# 全量文档目录

> 自动生成：`python3 scripts/docs.py build`。勿手改。
> 范围：仓库根目录、docs/、lean/ 的 Markdown 源文档；本生成页不自索引。

返回[文档入口](../README.md) · [主题地图](topics/README.md) · [机器目录](../catalog.json)

按用途选择分类，长表可跳到对应月份。日期取自目录元数据，可能是维护日期。生命周期描述文档的维护方式，不能据此判断批准、实现或验收状态。

## 分类导航

| 分类 | 总数 | 当前维护 | 历史留存 | 已弃用 | 月份 |
|---|---:|---:|---:|---:|---|
| [参考资料](#参考资料) | 9 | 9 | 0 | 0 | — |
| [架构与开发指南](#架构与开发指南) | 5 | 5 | 0 | 0 | — |
| [子系统主题](#子系统主题) | 14 | 14 | 0 | 0 | — |
| [规格与设计](#规格与设计) | 158 | 94 | 63 | 1 | [2026-12](#规格与设计-2026-12) · [2026-11](#规格与设计-2026-11) · [2026-10](#规格与设计-2026-10) · [2026-09](#规格与设计-2026-09) · [2026-08](#规格与设计-2026-08) |
| [执行计划](#执行计划) | 30 | 15 | 14 | 1 | [2026-12](#执行计划-2026-12) · [2026-11](#执行计划-2026-11) · [2026-10](#执行计划-2026-10) · [2026-09](#执行计划-2026-09) · [2026-08](#执行计划-2026-08) |
| [证据与复核](#证据与复核) | 447 | 206 | 241 | 0 | [2026-12](#证据与复核-2026-12) · [2026-11](#证据与复核-2026-11) · [2026-10](#证据与复核-2026-10) · [2026-09](#证据与复核-2026-09) · [2026-08](#证据与复核-2026-08) |
| [兼容性](#兼容性) | 5 | 5 | 0 | 0 | — |
| [台账](#台账) | 1 | 1 | 0 | 0 | — |
| [导航索引](#导航索引) | 8 | 8 | 0 | 0 | — |
| [写作模板](#写作模板) | 4 | 4 | 0 | 0 | — |
| [协作规则](#协作规则) | 1 | 1 | 0 | 0 | — |

[已移除文档与恢复入口](#已移除文档)

## 参考资料

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [Prima OS 实现阶段](../../Prima%20OS%20%E5%AE%9E%E7%8E%B0%E9%98%B6%E6%AE%B5.md) | current | maintained |
| 2026-12-23 | [许可证：GPLv3 与本仓库的许可分布](licensing.md) | current | maintained |
| 2026-12-21 | [Prima OS：架构与研究白皮书](../../Prima%20OS.md) | current | maintained |
| 2026-12-21 | [证据范围与结论规则](evidence.md) | current | maintained |
| 2026-12-08 | [形式化模型与内核映照（Lean）](../../lean/README.md) | current | maintained |
| 2026-12-07 | [接口、号段与版本边界](interfaces.md) | current | maintained |
| 2026-12-06 | [阶段 5 当前工作 API 与符号调用边界](../superpowers/compat/stage5-working-api.md) | current | partial |
| 2026-11-26 | [术语与检索别名](glossary.md) | current | maintained |
| 2026-10-25 | [Asterinas 来源与修改](asterinas-provenance.md) | current | maintained |

## 架构与开发指南

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [开发、构建与验证手册](development.md) | current | maintained |
| 2026-12-23 | [系统层次与源码地图](system-map.md) | current | maintained |
| 2026-12-21 | [文档编写、复查与废弃操作手册](documentation-maintenance.md) | current | maintained |
| 2026-12-21 | [PrimaOS 操作系统对照研究指南](os-references.md) | current | maintained |
| 2026-11-27 | [AI 检索与上下文组装协议](ai-retrieval.md) | current | maintained |

## 子系统主题

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [启动、硬件与可信边界](topics/boot.md) | current | maintained |
| 2026-12-23 | [设备授权、用户态驱动与 I/O](topics/devices.md) | current | maintained |
| 2026-12-23 | [LibOS 布局、personality 边界与验证入口](topics/libos.md) | current | maintained |
| 2026-12-21 | [Capability、句柄、Task 与 IPC](topics/capability-ipc.md) | current | maintained |
| 2026-12-21 | [POSIX/Linux 兼容与 Windows LibOS 候选](topics/compatibility.md) | current | maintained |
| 2026-12-21 | [页帧、映射、TLB 与 COW](topics/memory.md) | current | maintained |
| 2026-12-21 | [Namespace、Timer 与 Audit](topics/namespace-time-audit.md) | current | maintained |
| 2026-12-21 | [进程、线程、fork、exec 与信号](topics/process.md) | current | maintained |
| 2026-12-21 | [用户态组件恢复、WAL 与监督](topics/recovery.md) | current | maintained |
| 2026-12-21 | [抽象语义与形式化](topics/semantics.md) | current | maintained |
| 2026-12-21 | [等待、唤醒、futex、时间与 TTY](topics/synchronization.md) | current | maintained |
| 2026-12-21 | [用户态 VFS、文件描述符与路径](topics/vfs.md) | current | maintained |
| 2026-12-20 | [资源生命周期、配额与撤销完成点](topics/resources.md) | current | maintained |
| 2026-12-20 | [原生运行时、ring3 服务与用户态 I/O](topics/runtime.md) | current | maintained |

## 规格与设计

### 规格与设计 2026-12

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [PrimaOS 多架构工程与公共内核重构设计](../superpowers/specs/2026-12-23-multiarch-refactor.md) | current | proposed |
| 2026-12-22 | [阶段 7 子轨 7-E：双 personality 有界动态链接契约](../superpowers/specs/2026-12-22-stage7-7e-dynamic-linking-contract.md) | current | partial |
| 2026-12-22 | [阶段 7-F 设备与持久化：IOMMU 域、virtio-net 与系统盘启动契约](../superpowers/specs/2026-12-22-stage7-7f-device-persistence.md) | current | contract |
| 2026-12-22 | [阶段 7 子轨 7-H：AArch64 单核机制验证契约](../superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md) | current | partial |
| 2026-12-21 | [COSIR 原语规范：平台无关抽象语义](../../COSIR%20%E5%8E%9F%E8%AF%AD%E8%A7%84%E8%8C%83.md) | current | maintained |
| 2026-12-20 | [RedoxFS 替换 PVFS 与长期 Btrfs 路线](../superpowers/specs/2026-12-01-redoxfs-migration.md) | current | proposed |
| 2026-12-20 | [Redox 工程资产与架构借鉴评估](../superpowers/specs/2026-12-06-redox-engineering-adoption.md) | current | proposed |
| 2026-12-20 | [7-C：核心资源及 I/O 配额的全部维度口径（补充冻结）](../superpowers/specs/2026-12-20-7c-quota-full-dimensions.md) | current | partial |
| 2026-12-20 | [7-D：选择性撤销全部维度的完成点、结算与重启规则（补充冻结）](../superpowers/specs/2026-12-20-7d-selective-revocation-completion.md) | current | partial |
| 2026-12-20 | [Fuchsia 架构借鉴与 Zircon LibOS 立项评估](../superpowers/specs/2026-12-20-fuchsia-architecture-adoption.md) | current | proposed |
| 2026-12-20 | [7-B 非探针 SMP 运行配置与运行期并发契约](../superpowers/specs/2026-12-20-stage7-7b-smp-runtime.md) | current | contract |
| 2026-12-20 | [Theseus OS 架构借鉴评估（提案）](../superpowers/specs/2026-12-20-theseus-architecture-adoption.md) | current | proposed |
| 2026-12-19 | [阶段 7 子轨 7-A：双 personality profile、视图与隔离契约](../superpowers/specs/2026-12-19-stage7-7a-dual-personality-profile.md) | current | contract |
| 2026-12-18 | [DG-5-0：用户态组件恢复的请求身份、故障窗口与协议框架](../superpowers/specs/2026-12-04-dg5-recovery-protocol.md) | current | contract |
| 2026-12-18 | [DG-5-4b/4c：外部监督、管理器重启与持久段再移交](../superpowers/specs/2026-12-04-dg5-supervisor-restart.md) | current | contract |
| 2026-12-18 | [DG-5-4c：监督者状态机与管理器重启顺序（host 片）](../superpowers/specs/2026-12-05-dg5-supervisor-state-machine.md) | current | contract |
| 2026-12-07 | [DG-4-0：文件对象身份、实例寿命、打开引用与最小后端接口](../superpowers/specs/2026-12-03-dg4-file-objects.md) | current | partial |
| 2026-12-07 | [FS-R3 / DRV-4：RedoxFS 用户态块服务与持久化](../superpowers/specs/2026-12-06-redoxfs-block-persistence.md) | current | contract |
| 2026-12-06 | [DG-4-1b：最小文件后端接口与对象身份宽化](../superpowers/specs/2026-12-05-dg4-backend-interface.md) | current | partial |
| 2026-12-06 | [DG-4：RedoxFS 后端适配契约（R2 映射，Store 未接线）](../superpowers/specs/2026-12-05-dg4-redoxfs-backend-adapter.md) | current | contract |
| 2026-12-05 | [DG-3-4：磁盘/网络 I/O 配额的 host 记账契约](../superpowers/specs/2026-12-05-dg3-io-quota-host-model.md) | current | contract |
| 2026-12-05 | [DG-3-4：网络服务配额与块 I/O 适配契约](../superpowers/specs/2026-12-05-dg3-io-quota-service-adapters.md) | current | contract |
| 2026-12-05 | [DG-5-2d-3g：Store WAL 双槽接线与重连续发水位（opt-in）](../superpowers/specs/2026-12-05-dg5-store-wal-wiring.md) | current | contract |
| 2026-12-05 | [DG-5-2d-3f：确认水位持久化、原子段切换与崩溃窗口（host 契约）](../superpowers/specs/2026-12-05-dg5-wal-ack-switch.md) | current | contract |
| 2026-12-05 | [DG-7-2：IRQ 与 DMA 归属契约（DRV-0 平台）](../superpowers/specs/2026-12-05-dg7-irq-dma-contract.md) | current | contract |
| 2026-12-05 | [DG-7-1c：MMIO 窗口授权与受限映射](../superpowers/specs/2026-12-05-dg7-mmio-authorization.md) | current | contract |
| 2026-12-05 | [DRV-3c/d：virtio-blk 故障矩阵、IRQ 有界唤醒与多请求归属契约](../superpowers/specs/2026-12-05-drv3-matrix-contract.md) | current | contract |
| 2026-12-05 | [7-0 G6 门槛冻结协议（数值待定）](../superpowers/specs/2026-12-05-stage7-g6-freeze-protocol.md) | current | proposed |
| 2026-12-04 | [DG-0：资源生命周期总表与一条文件请求的责任链](../superpowers/specs/2026-12-03-dg0-resource-lifecycle.md) | current | proposed |
| 2026-12-04 | [DG-3：配额维度与审计可用性](../superpowers/specs/2026-12-03-dg3-quota-audit.md) | current | partial |
| 2026-12-04 | [DG-5-4b-3a：受管服务组（G1）](../superpowers/specs/2026-12-04-dg5-service-group.md) | current | contract |
| 2026-12-04 | [DG-5-2d-2a：Store WAL 段访问与布局](../superpowers/specs/2026-12-04-dg5-wal-segment-access.md) | current | contract |
| 2026-12-04 | [DG-6-0：进程、线程与装载事务契约](../superpowers/specs/2026-12-04-dg6-process-transactions.md) | current | contract |
| 2026-12-04 | [DG-7-0：设备公共契约](../superpowers/specs/2026-12-04-dg7-device-contract.md) | current | contract |
| 2026-12-04 | [DRV-0：设备测试平台与协议输入冻结](../superpowers/specs/2026-12-04-drv0-platform.md) | current | contract |
| 2026-12-03 | [阶段 7 S7-B.1：SMP 状态所有权与按 CPU 分区设计](../superpowers/specs/2026-11-27-stage7-smp-state-partition.md) | current | proposed |
| 2026-12-03 | [DG-1：统一单调物理时间域与期限约定](../superpowers/specs/2026-12-03-dg1-time-domain.md) | current | partial |
| 2026-12-03 | [DG-2：完整撤销——撤销域、完成点与重启重新授权](../superpowers/specs/2026-12-03-dg2-complete-revocation.md) | current | partial |
| 2026-12-03 | [容器内退休 Capability 身份的统一映照](../superpowers/specs/2026-12-03-stab3-retired-container-token.md) | current | contract |
| 2026-12-03 | [按能力空间的 IPC 队列配额](../superpowers/specs/2026-12-03-stab4-ipc-queue-quota.md) | current | contract |
| 2026-12-03 | [按能力空间的映射页准入](../superpowers/specs/2026-12-03-stab4-mapped-pages.md) | current | contract |
| 2026-12-03 | [按能力空间的 Segment 物理帧配额](../superpowers/specs/2026-12-03-stab4-segment-frames.md) | current | contract |
| 2026-12-03 | [按能力空间的 Task 与 Capability 准入](../superpowers/specs/2026-12-03-stab4-space-quota.md) | current | contract |
| 2026-12-02 | [Impossible OS 工程实践借鉴提案](../superpowers/specs/2026-12-02-impossible-os-engineering-adoption.md) | current | proposed |
| 2026-12-01 | [VFS 打开对象与 LibOS 适配边界](../superpowers/specs/2026-10-23-vfs-libos-foundation-design.md) | current | contract |
| 2026-12-01 | [COSMIC 共享桌面与跨 LibOS 图形接入提案](../superpowers/specs/2026-12-01-cosmic-shared-desktop-proposal.md) | current | proposed |
| 2026-12-01 | [原生 Linux LibOS 扩展路线](../superpowers/specs/2026-12-01-native-linux-libos-expansion.md) | current | proposed |
| 2026-12-01 | [原生 Windows LibOS 扩展路线](../superpowers/specs/2026-12-01-native-windows-libos-expansion.md) | current | proposed |

### 规格与设计 2026-11

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-11-27 | [文档系统设计与维护契约](../superpowers/specs/2026-10-23-documentation-system-design.md) | current | maintained |
| 2026-11-27 | [S6-M1 递送设计：OS 中立的同步 syscall 门控（proposal）](../superpowers/specs/2026-10-29-stage6-m1-delivery-design.md) | historical | proposed |
| 2026-11-27 | [PrimaOS 异构 ISA 融合内核方案](../superpowers/specs/2026-11-24-heterogeneous-isa-hybrid-execution-design.md) | current | proposed |
| 2026-11-27 | [Windows 计划审计阻断处置：M0 通道、D3b 用户 GS、D4 共享 root](../superpowers/specs/2026-11-27-windows-blocker-decisions.md) | current | contract |
| 2026-11-26 | [7-0 CI分组、锁定输入与验收身份契约](../superpowers/specs/2026-11-06-stage7-ci-evidence.md) | current | proposed |
| 2026-11-26 | [WIN-M0 有界基线：PE64 宿主模型与未决冻结门](../superpowers/specs/2026-11-26-windows-m0-baseline.md) | current | partial |
| 2026-11-18 | [LibOS 数据通路改造与批量文件协议首片](../superpowers/specs/2026-11-10-libos-data-path.md) | current | contract |
| 2026-11-08 | [7-0 C1 用户写保护故障与 COW 测量](../superpowers/specs/2026-11-07-stage7-cow-benchmark.md) | current | proposed |
| 2026-11-08 | [7-0 Cargo 锁定输入源码与 NOTICE 材料](../superpowers/specs/2026-11-08-stage7-cargo-materials.md) | current | proposed |
| 2026-11-08 | [7-0 源码与验收证据包首片](../superpowers/specs/2026-11-08-stage7-evidence-package.md) | current | proposed |
| 2026-11-08 | [7-0 L1 端到端 LibOS read 基准](../superpowers/specs/2026-11-08-stage7-libos-benchmark.md) | current | proposed |
| 2026-11-07 | [阶段 7 范围裁决：双 personality、系统硬化与 AArch64 机制验证](../superpowers/specs/2026-10-31-stage7-scope-decisions.md) | current | proposed |
| 2026-11-07 | [7-0原始串口证据与Gate内核路径基线](../superpowers/specs/2026-11-07-stage7-gate-baseline.md) | current | proposed |
| 2026-11-07 | [7-0 G5用户态Gate调用往返测量](../superpowers/specs/2026-11-07-stage7-gate-user-benchmark.md) | current | proposed |
| 2026-11-07 | [7-0 I1 授权 IPC 用户往返测量](../superpowers/specs/2026-11-07-stage7-ipc-benchmark.md) | current | proposed |
| 2026-11-07 | [7-0 N1原生syscall用户往返测量](../superpowers/specs/2026-11-07-stage7-native-syscall-benchmark.md) | current | proposed |
| 2026-11-06 | [S6-M1 协议收口：候选 A、单服务者与不可警报等待](../superpowers/specs/2026-10-29-stage6-m1-protocol.md) | current | proposed |
| 2026-11-06 | [S6-M2/M3：受管理的停车、装载与 TLS](../superpowers/specs/2026-11-01-stage6-managed-launch.md) | current | contract |
| 2026-11-06 | [Gate请求根的审计承载历史](../superpowers/specs/2026-11-06-gate-request-audit-history.md) | current | contract |
| 2026-11-06 | [阶段7首片：共享镜像工件互斥契约](../superpowers/specs/2026-11-06-stage7-artifact-exclusion.md) | current | proposed |
| 2026-11-02 | [S6-M4：受管进程复制和映像替换](../superpowers/specs/2026-11-02-stage6-gate-process.md) | current | contract |
| 2026-11-01 | [S6-M1 递送机制的六项裁决（D17–D22）](../superpowers/specs/2026-10-29-stage6-m1-mechanism-decisions.md) | current | contract |
| 2026-11-01 | [S6-M2：大映像帧向量与有界资源预算](../superpowers/specs/2026-10-31-stage6-exec-frame-capacity.md) | current | contract |
| 2026-11-01 | [S6-M4：独立授权的 Gate 用户上下文](../superpowers/specs/2026-11-01-stage6-gate-context.md) | current | contract |
| 2026-11-01 | [S6-M4：同一 Gate 下受管理的共享 root 线程](../superpowers/specs/2026-11-01-stage6-gate-threads.md) | current | contract |
| 2026-11-01 | [S6-M4：用户态 clone、TLS 与 futex 等待](../superpowers/specs/2026-11-01-stage6-linux-futex.md) | current | contract |
| 2026-11-01 | [S6-M4：用户态 Linux 信号与 P1 续体](../superpowers/specs/2026-11-01-stage6-linux-signals.md) | current | contract |

### 规格与设计 2026-10

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-10-31 | [内核句柄耗尽与 Lean 迁移模型](../superpowers/specs/2026-10-24-kernel-handle-model-design.md) | current | proposed |
| 2026-10-31 | [阶段 6–7 前置裁决（D11–D16）](../superpowers/specs/2026-10-28-stage6-7-release-decisions.md) | current | contract |
| 2026-10-31 | [Rust 句柄源码到 Lean 的首个细化切片](../superpowers/specs/2026-10-31-rust-handle-refinement-design.md) | current | partial |
| 2026-10-31 | [S6-M2：按需读取原生 exec 的 ELF 输入](../superpowers/specs/2026-10-31-stage6-streamed-elf-input.md) | current | contract |
| 2026-10-30 | [fork 续执行、COW 提交与等待写回](../superpowers/specs/2026-10-24-fork-continuation-design.md) | current | contract |
| 2026-10-27 | [Capability 位置与溯源 host 模型补齐](../superpowers/specs/2026-10-25-capability-location-model-design.md) | current | contract |
| 2026-10-27 | [fork 隔离所需的能力继承裁决](../superpowers/specs/2026-10-25-fork-authority-decision.md) | current | contract |
| 2026-10-27 | [阶段 5 进程与栈边界后继](../superpowers/specs/2026-10-25-process-boundary-followup-design.md) | current | contract |
| 2026-10-27 | [POSIX profile v2（冻结）](../superpowers/specs/2026-10-25-stage5-profile-v2.md) | current | contract |
| 2026-10-27 | [位置模型与 Timer、异常、等待和远端数据通路的组合](../superpowers/specs/2026-10-26-event-authority-model-design.md) | current | contract |
| 2026-10-27 | [S5-D6：Rust 目标与 std 范围裁决](../superpowers/specs/2026-10-26-rust-d6-scope-decision.md) | current | contract |
| 2026-10-27 | [阶段 5 出口的具体评审工件](../superpowers/specs/2026-10-26-stage5-release-decisions.md) | current | contract |
| 2026-10-27 | [静态程序的 persona 与适配层版本护栏](../superpowers/specs/2026-10-26-static-program-contract-design.md) | current | proposed |
| 2026-10-27 | [Prima POSIX std 后端](../superpowers/specs/2026-10-27-posix-std-backend-design.md) | current | contract |
| 2026-10-25 | [阶段 5 缺口补强：启动、栈保护、退出及 Rust 最小目标](../superpowers/specs/2026-10-25-stage5-gap-closure-design.md) | current | contract |
| 2026-10-24 | [Asterinas 参考续篇：启动信息的一次发布](../superpowers/specs/2026-10-24-asterinas-once-publication-design.md) | current | contract |
| 2026-10-24 | [Asterinas 参考续篇：POD 类型边界与恢复帧所有权](../superpowers/specs/2026-10-24-asterinas-pod-buffer-design.md) | current | contract |
| 2026-10-24 | [Asterinas 代码复用与 OSTD 同步契约](../superpowers/specs/2026-10-24-asterinas-reuse-design.md) | current | contract |
| 2026-10-24 | [musl 静态移植：调用边界、fd 控制与可重放构建](../superpowers/specs/2026-10-24-musl-port-boundary-design.md) | current | partial |
| 2026-10-24 | [原生运行时与服务：握手和分片事务边界](../superpowers/specs/2026-10-24-native-runtime-service-design.md) | current | contract |
| 2026-10-23 | [阶段 5 / M14：tty 输入与最小 console 设计](../superpowers/specs/2026-10-23-stage5-m14-tty-input-design.md) | historical | record |
| 2026-10-23 | [阶段 5 / M15：Process/Thread/ShareGroup 与 WaitObject 设计（D3 提案）](../superpowers/specs/2026-10-23-stage5-m15-process-thread-wait-design.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17：fork/execve/wait4 设计（D3 提案）](../superpowers/specs/2026-10-23-stage5-m17-fork-exec-design.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17c-2：execve 的 syscall 契约（设计）](../superpowers/specs/2026-10-23-stage5-m17c2-exec-syscall.md) | historical | record |
| 2026-10-23 | [阶段 5 / M19：用户态 loopback IPv4/UDP 子集设计](../superpowers/specs/2026-10-23-stage5-m19-loopback-udp-design.md) | historical | record |
| 2026-10-22 | [阶段 5 / M11：文件树变更（`mkdir`/`rmdir`/`unlink`）设计](../superpowers/specs/2026-10-22-stage5-m11-file-mutation-design.md) | historical | record |
| 2026-10-22 | [阶段 5 / M12：C 启动、退出与 fd 清理基座设计](../superpowers/specs/2026-10-22-stage5-m12-c-startup-exit-design.md) | historical | record |
| 2026-10-22 | [阶段 5 / M13a：符号链接、rename 与 fchdir 设计](../superpowers/specs/2026-10-22-stage5-m13a-vfs-links-design.md) | historical | record |
| 2026-10-22 | [阶段 5 / M13b：权限位、umask 与 stdio 文件 API 设计](../superpowers/specs/2026-10-22-stage5-m13b-permissions-stdio-design.md) | historical | record |
| 2026-10-21 | [阶段 5 / M10：匿名内存与保护（设计）](../superpowers/specs/2026-10-21-stage5-m10-anon-memory-design.md) | historical | record |
| 2026-10-20 | [阶段 5 POSIX profile v1（delta，M8/M9/M10/M11/M12 提案）](../superpowers/specs/2026-10-20-stage5-profile-v1.md) | historical | record |
| 2026-10-20 | [阶段 5 / M8：用户态 VFS/rootfs、通用 fd 与多级路径（设计）](../superpowers/specs/2026-10-20-stage5-user-vfs-design.md) | historical | record |
| 2026-10-18 | [阶段 5 POSIX profile v0（冻结）](../superpowers/specs/2026-10-18-stage5-profile-v0.md) | historical | record |
| 2026-10-15 | [Exokernel 对齐：规划与实现逻辑优化设计（提案）](../superpowers/specs/2026-10-15-exokernel-alignment-design.md) | historical | record |
| 2026-10-14 | [双人格 Holder 模型设计草案：AddressSpace / CapTable / ShareGroup / Thread](../superpowers/specs/2026-10-14-dual-personality-holder-model-design.md) | historical | record |
| 2026-10-13 | [SPEC-102 设计：把服务管理器迁到 ring3 Rust（服务机制收敛）](../superpowers/specs/2026-10-13-stage4-ring3-service-manager-design.md) | historical | record |
| 2026-10-13 | [SPEC-101 设计：字符串服务名与端点名的运行期指派（闭合 SPEC-095 §5.1）](../superpowers/specs/2026-10-13-stage4-string-service-names-design.md) | historical | record |
| 2026-10-12 | [SPEC-094 设计：`ALPHA` 端点独立栈段（闭合 SPEC-093 §5.1）](../superpowers/specs/2026-10-12-stage4-alpha-independent-stack-design.md) | historical | record |
| 2026-10-12 | [SPEC-095 设计：运行期服务注册表（闭合 SPEC-093 §5.2）](../superpowers/specs/2026-10-12-stage4-runtime-service-registry-design.md) | historical | record |
| 2026-10-11 | [SPEC-093 设计：独立第二服务端点（独立二进制映像 + 独立物理栈段）](../superpowers/specs/2026-10-11-stage4-independent-service-images-design.md) | historical | record |
| 2026-10-11 | [SPEC-092 设计：独立第二服务端点（init 按名路由到不同任务）](../superpowers/specs/2026-10-11-stage4-multi-endpoint-service-design.md) | historical | record |
| 2026-10-11 | [SPEC-090 设计：服务管理器（init 按名解析并路由）](../superpowers/specs/2026-10-11-stage4-service-manager-design.md) | historical | record |
| 2026-10-11 | [SPEC-091 设计：逻辑 vspace 存储移出 `BootstrapState`（arena 化）](../superpowers/specs/2026-10-11-stage4-vspace-arena-design.md) | historical | record |
| 2026-10-10 | [SPEC-087 设计：init ↔ 存活 ring3 客户端双向握手](../superpowers/specs/2026-10-10-stage4-init-client-handshake-design.md) | historical | record |
| 2026-10-10 | [SPEC-085 设计：阶段 4 独立 ring3 原生客户端与 IPC Hello 握手](../superpowers/specs/2026-10-10-stage4-ring3-runtime-hello-design.md) | historical | record |
| 2026-10-10 | [SPEC-088 设计：服务端解析与协商（阶段 4 S4-D2 前置）](../superpowers/specs/2026-10-10-stage4-service-negotiation-design.md) | historical | record |

### 规格与设计 2026-09

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-09-25 | [切片 AI 设计：收口与 TCB 量化（SPEC-080）](../superpowers/specs/2026-09-25-framekernel-closure-design.md) | historical | record |
| 2026-09-25 | [切片 AH 设计：trap/syscall 入口回调反转 + IDT/GDT 下沉（SPEC-079）](../superpowers/specs/2026-09-25-framekernel-entry-inversion-design.md) | historical | record |
| 2026-09-25 | [切片 AG 设计：内核全局状态 safe 化（SPEC-078）](../superpowers/specs/2026-09-25-framekernel-global-state-design.md) | historical | record |
| 2026-09-25 | [切片 AF 设计：物理内存与页表 POD 收敛（SPEC-077）](../superpowers/specs/2026-09-25-framekernel-mm-pod-design.md) | historical | record |
| 2026-09-25 | [切片 AE 设计：framekernel 分层与 unsafe 收敛（SPEC-076）](../superpowers/specs/2026-09-25-framekernel-skeleton-design.md) | historical | record |
| 2026-09-25 | [切片 AL 设计：阶段 3 第三片 —— `audit(cap)` 审计查询（§13.2）](../superpowers/specs/2026-09-25-stage3-audit-trace-design.md) | historical | record |
| 2026-09-25 | [切片 AJ 设计：阶段 3 第一片 —— Namespace 路径操作（§11 全量）](../superpowers/specs/2026-09-25-stage3-namespace-design.md) | historical | record |
| 2026-09-25 | [切片 AK 设计：阶段 3 第二片 —— Timer（§10 全量）](../superpowers/specs/2026-09-25-stage3-timer-design.md) | historical | record |
| 2026-09-25 | [SPEC-084 设计：阶段 4 Prima 原生运行时 API 与版本规则](../superpowers/specs/2026-09-25-stage4-runtime-api-design.md) | historical | record |
| 2026-09-24 | [切片 AD 设计：审计存储重构（SPEC-075）](../superpowers/specs/2026-09-24-stage2-audit-storage-refactor-design.md) | historical | record |
| 2026-09-24 | [切片 AB 设计：§12.10 `exc_resume` 用户化（`KernelActor` 代调）](../superpowers/specs/2026-09-24-stage2-exc-resume-design.md) | historical | record |
| 2026-09-24 | [切片 Y 设计：`TaskStatus::Faulted` 状态机与 §12.5 迁移入口（ISSUE-TASK-001）](../superpowers/specs/2026-09-24-stage2-faulted-state-machine-design.md) | historical | record |
| 2026-09-24 | [切片 AA 设计：§8.2 内核回收路径（`KernelActor`，无 `task_cap`）](../superpowers/specs/2026-09-24-stage2-kernel-reclaim-design.md) | historical | record |
| 2026-09-24 | [切片 AC 设计：内核回收判据收紧（SPEC-074）](../superpowers/specs/2026-09-24-stage2-reclaim-predicate-tightening-design.md) | historical | record |
| 2026-09-24 | [切片 Z 设计：调度路径的 `TaskStateChanged` 与审计容量（ISSUE-TASK-003）](../superpowers/specs/2026-09-24-stage2-scheduler-state-audit-design.md) | historical | record |
| 2026-09-24 | [切片 X 设计：自建内核 CR3 与镜像逐页映射（ISSUE-AUTH-001）](../superpowers/specs/2026-09-24-stage2-self-built-cr3-design.md) | historical | record |
| 2026-09-23 | [切片 W 设计：image Segment 的真实逐帧向量（ISSUE-FRAME-001）](../superpowers/specs/2026-09-23-stage2-image-frame-vector-design.md) | historical | record |
| 2026-09-17 | [切片 U 设计：平台段 Capability 按属主移交（ISSUE-AUTH-002 剩余项）](../superpowers/specs/2026-09-17-stage2-platform-cap-handover-design.md) | historical | record |
| 2026-09-17 | [切片 T 设计：Task create/yield/destroy 用户原语与单核调度（S2-D4）](../superpowers/specs/2026-09-17-stage2-task-lifecycle-design.md) | historical | record |
| 2026-09-17 | [切片 V 设计：Task 自毁与延迟帧归还（ISSUE-TASK-002）](../superpowers/specs/2026-09-17-stage2-task-self-destroy-design.md) | historical | record |
| 2026-09-16 | [切片 P 设计：阶段 1 退出条件——帧唯一归属与初始 Authority 物化](../superpowers/specs/2026-09-16-stage1-closure-design.md) | historical | record |
| 2026-09-16 | [切片 R 设计：bring-up 13 区域迁移为真实 Segment 对象](../superpowers/specs/2026-09-16-stage2-bringup-segment-migration-design.md) | historical | record |
| 2026-09-16 | [切片 Q 设计：阶段 2 启动——句柄编码、Capability 生命周期、Segment 原语](../superpowers/specs/2026-09-16-stage2-handles-caps-segments-design.md) | historical | record |
| 2026-09-16 | [切片 S 设计：IPC 用户化与两 ring3 任务共享 Segment](../superpowers/specs/2026-09-16-stage2-ipc-user-surface-design.md) | historical | record |
| 2026-09-15 | [切片 P 设计：Linux trace 与有界 COMPAT-TEST（`cow-write-fault`）](../superpowers/specs/2026-09-15-linux-trace-compat-design.md) | historical | record |
| 2026-09-05 | [切片 C(续)设计：#PF error-code 捕获与写保护语义分类](../superpowers/specs/2026-09-05-pf-error-code-semantics-design.md) | historical | record |

### 规格与设计 2026-08

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-08-18 | [BLK-001 形式化模型工件：Lean 4 可执行模型 + cosir 对拍](../superpowers/specs/2026-08-18-blk001-lean-formal-model-design.md) | historical | record |
| 2026-08-17 | [页表/GDT/IDT/trap 框架设计（S1-D4，切片 B）](../superpowers/specs/2026-08-17-page-gdt-idt-trap-design.md) | historical | record |
| 2026-08-17 | [物理内存发现（physmem discovery）设计](../superpowers/specs/2026-08-17-physmem-discovery-design.md) | historical | record |
| 2026-08-16 | [PrimaOS 审计缺陷修复设计](../superpowers/specs/2026-08-16-primaos-audit-remediation-design.md) | historical | record |
| 2026-08-15 | [TLB 细化（tlb_refine）设计](../superpowers/specs/2026-08-15-tlb-refine-design.md) | historical | record |
| 2026-08-14 | [COW fork 组合协议细化：cow_refine 验证层设计](../superpowers/specs/2026-08-14-cow-refinement-design.md) | historical | record |
| 2026-08-12 | [BLK-002 细化续：MemorySegment 页表 ↔ vspace 细化](../superpowers/specs/2026-08-12-memseg-pagewalk-refinement-design.md) | deprecated | record |
| 2026-08-12 | [PrimaOS 细化审查纠偏设计](../superpowers/specs/2026-08-12-refinement-audit-remediation-design.md) | historical | record |
| 2026-08-07 | [BLK-002 细化草案：x86_64 MachineState → POSIR State](../superpowers/specs/2026-08-07-blk002-refinement-design.md) | historical | record |
| 2026-08-07 | [exception 恢复细化：exc_resume 原语设计](../superpowers/specs/2026-08-07-exc-resume-design.md) | historical | record |
| 2026-08-04 | [Prima OS 阶段 1 启动闭环设计](../superpowers/specs/2026-08-04-stage1-boot-slice-design.md) | historical | record |

## 执行计划

### 执行计划 2026-12

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [PrimaOS 多架构重构实施与验收计划](../superpowers/plans/2026-12-23-multiarch-refactor.md) | current | proposed |
| 2026-12-21 | [阶段 7 之后的综合路线图](../superpowers/plans/2026-12-21-post-stage7-roadmap.md) | current | proposed |
| 2026-12-21 | [阶段 7.1 — 阶段 1–7 联合回归与交付基线](../superpowers/plans/2026-12-21-stage7-1-consolidation.md) | current | proposed |
| 2026-12-20 | [RedoxFS 稳定版全面替换 PVFS](../superpowers/plans/2026-12-05-redoxfs-full-replacement.md) | current | partial |
| 2026-12-20 | [Fuchsia 借鉴实施计划与 Zircon 兼容实验](../superpowers/plans/2026-12-20-fuchsia-adoption-roadmap.md) | current | proposed |
| 2026-12-01 | [Windows LibOS 计划书：PE64 控制台与服务兼容路径](../superpowers/plans/2026-10-31-windows-libos-roadmap.md) | current | partial |
| 2026-12-01 | [阶段7执行计划：工程底座与九轨冻结顺序](../superpowers/plans/2026-11-06-stage7-execution.md) | current | partial |
| 2026-12-01 | [跨层设计缺口收口计划](../superpowers/plans/2026-12-01-design-gap-closure.md) | current | proposed |
| 2026-12-01 | [系统可用性与命令行任务闭环计划](../superpowers/plans/2026-12-01-usable-system-roadmap.md) | current | proposed |
| 2026-12-01 | [用户态驱动补齐与磁盘网络闭环计划](../superpowers/plans/2026-12-01-user-drivers-roadmap.md) | current | proposed |

### 执行计划 2026-11

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-11-27 | [Prima OS 阶段 1 启动闭环 Implementation Plan](../superpowers/plans/2026-08-04-stage1-boot-slice.md) | historical | record |
| 2026-11-27 | [BLK-001 Lean 4 形式化模型工件 Implementation Plan](../superpowers/plans/2026-08-18-blk001-lean-formal-model.md) | historical | record |
| 2026-11-27 | [LibOS 数据通路完整改造计划](../superpowers/plans/2026-11-10-libos-data-path.md) | current | partial |
| 2026-11-26 | [P4 Gate/IPC 路径收窄执行切片](../superpowers/plans/2026-11-26-p4-path-narrowing.md) | current | partial |
| 2026-11-25 | [P3 有界异步批量切片计划](../superpowers/plans/2026-11-18-p3-async-slices.md) | current | partial |
| 2026-11-17 | [P2b 与 holder 模型依赖切片计划](../superpowers/plans/2026-11-16-p2b-holder-model-slices.md) | current | partial |

### 执行计划 2026-10

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-10-28 | [阶段 6–7 细化提案：从 Linux 静态 ELF 到多 LibOS 并存](../superpowers/plans/2026-10-27-stage6-7-refinement.md) | current | partial |
| 2026-10-22 | [阶段 5 收尾与阶段 6 入口实施路线图](../superpowers/plans/2026-10-22-stage5-completion-roadmap.md) | historical | record |
| 2026-10-18 | [阶段 5：musl 移植计划](../superpowers/plans/2026-10-18-musl-port-plan.md) | historical | record |
| 2026-10-18 | [阶段 5 修订计划：从原生机制到 POSIX 源码兼容](../superpowers/plans/2026-10-18-stage5-revised-plan.md) | historical | record |

### 执行计划 2026-09

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-09-16 | [Stage 1 closure: frame ownership + initial Authority Implementation Plan](../superpowers/plans/2026-09-16-stage1-closure.md) | historical | record |
| 2026-09-15 | [Linux trace + bounded COMPAT-TEST (cow-write-fault) Implementation Plan](../superpowers/plans/2026-09-15-linux-trace-compat.md) | historical | record |
| 2026-09-05 | [PF error-code capture + write-protect semantics (slice C continuation) Implementation Plan](../superpowers/plans/2026-09-05-pf-error-code-semantics.md) | historical | record |

### 执行计划 2026-08

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-08-16 | [PrimaOS Audit Remediation Implementation Plan](../superpowers/plans/2026-08-16-primaos-audit-remediation.md) | historical | record |
| 2026-08-15 | [tlb_refine Implementation Plan](../superpowers/plans/2026-08-15-tlb-refine.md) | historical | record |
| 2026-08-14 | [COW fork 组合协议细化实现计划](../superpowers/plans/2026-08-14-cow-refinement-slice.md) | historical | record |
| 2026-08-13 | [exc_resume Security Remediation Implementation Plan](../superpowers/plans/2026-08-13-exc-resume-security-remediation.md) | historical | record |
| 2026-08-12 | [BLK-002 细化续：MemorySegment 页表↔vspace 细化实现计划](../superpowers/plans/2026-08-12-memseg-pagewalk-refinement-slice.md) | deprecated | record |
| 2026-08-12 | [MemorySegment Refinement Remediation Implementation Plan](../superpowers/plans/2026-08-12-memseg-refinement-remediation.md) | historical | record |
| 2026-08-07 | [BLK-002 x86_64 细化草案实现计划](../superpowers/plans/2026-08-07-blk002-refinement-slice.md) | historical | record |

## 证据与复核

### 证据与复核 2026-12

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [多架构工作区、公共内核与用户态拆包记录](../superpowers/reports/2026-12-23-multiarch-refactor.md) | historical | partial |
| 2026-12-22 | [7-E 双 personality 有界动态链接：ELF 解释器、共享库绑定、TLS、白名单与正反例](../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md) | current | partial |
| 2026-12-22 | [阶段 7-F：IOMMU DMA 域、virtio-net 与系统盘启动/持久化](../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md) | current | verified |
| 2026-12-22 | [7-H AArch64 单核机制验证：EL1/EL0 能力、内存、抢占调度、IPC 与有界 COMPAT-TEST](../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md) | current | partial |
| 2026-12-21 | [Fuchsia 借鉴 A 与 B2，双人格静态授权及四核直投竞态](../superpowers/reports/2026-12-20-fuchsia-routes-smp.md) | current | verified |
| 2026-12-21 | [文档正文复核、重复内容合并与历史恢复](../superpowers/reports/2026-12-21-documentation-body-review.md) | historical | verified |
| 2026-12-20 | [7-C 配额维度收口：CPU 时间、磁盘空间、块请求与网络带宽（QEMU/宿主/Lean）](../superpowers/reports/2026-12-20-7c-quota-completion.md) | current | partial |
| 2026-12-20 | [7-D 选择性撤销收口：死会话槽回收机证、重启规则与 Incarnation 模型](../superpowers/reports/2026-12-20-7d-revocation-completion.md) | current | partial |
| 2026-12-20 | [历史计划合并、启动模板压缩与 WAL 导航整理](../superpowers/reports/2026-12-20-documentation-consolidation.md) | historical | verified |
| 2026-12-20 | [7-B 非探针 SMP 运行镜像：2/4 vCPU 启动、并行 fork/exec、运行期 TLB 与扩展曲线](../superpowers/reports/2026-12-20-stage7-7b-smp-runtime.md) | current | verified |
| 2026-12-19 | [7-A 双 personality 并存：真实白名单、单侧故障与额度耗尽隔离（QEMU/宿主）](../superpowers/reports/2026-12-19-7a-dual-personality-isolation-whitelist.md) | current | partial |
| 2026-12-18 | [DG-5：Store 恢复批冻结崩溃点故障注入与结果查询出口（host/QEMU）](../superpowers/reports/2026-12-18-dg5-crash-points-qemu.md) | current | verified |
| 2026-12-18 | [DG-5-4c：管理器重启后的服务重建、稳定名字再授权与客户端重连（QEMU）](../superpowers/reports/2026-12-18-dg5-manager-recovery-qemu.md) | current | verified |
| 2026-12-18 | [DG-5：恢复路径 Segment 孤儿回收与配额/审计对账（宿主/QEMU）](../superpowers/reports/2026-12-18-dg5-recovery-quota-reclaim.md) | current | verified |
| 2026-12-18 | [DG-5-4e：Store 进程重启、持久段重开与客户端重连（QEMU）](../superpowers/reports/2026-12-18-dg5-store-restart-qemu.md) | current | verified |
| 2026-12-18 | [DG-5-4b-1：外部监督任务启动接线（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-boot-wiring-qemu.md) | current | verified |
| 2026-12-18 | [DG-5-4d：监督者崩溃注入与显式降级（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-crash-qemu.md) | current | verified |
| 2026-12-18 | [DG-5-4b-1：监督者管理器死亡检测（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-death-detection-qemu.md) | current | verified |
| 2026-12-18 | [DG-5：监督者放弃重启时的 Store 段根释放与段移交失败注入（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-release-qemu.md) | current | verified |
| 2026-12-18 | [DG-5-4c：管理器重启注入与预算耗尽（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-restart-qemu.md) | current | verified |
| 2026-12-18 | [DG-5-4b-2：Store 持久段所有权迁移到监督者（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-store-qemu.md) | current | verified |
| 2026-12-18 | [DG-5-4b-2 + 4c：管理器重启后 Store 段根保留与再派生（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-store-restart-qemu.md) | current | verified |
| 2026-12-18 | [阶段 6 出口签署（SPEC-153）](../superpowers/reports/2026-12-18-stage6-exit-signoff.md) | current | verified |
| 2026-12-18 | [阶段 7 子轨 7-G（透明恢复与监督）退出就绪评估](../superpowers/reports/2026-12-18-stage7-g-exit-readiness.md) | current | partial |
| 2026-12-17 | [DG-5 WAL 波次36：请求表精确重建与确认水位恢复模型](../superpowers/reports/2026-12-17-lean-wal-wave36.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次37：精确记录字段解码与错误分类](../superpowers/reports/2026-12-17-lean-wal-wave37.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次38：RequestLog 实时请求 API 状态机](../superpowers/reports/2026-12-17-lean-wal-wave38.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次39：RequestLog open/create/attach 生命周期](../superpowers/reports/2026-12-17-lean-wal-wave39.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次40：acknowledge 确认水位生命周期](../superpowers/reports/2026-12-17-lean-wal-wave40.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次41：RequestLog compact_into 段压实生命周期](../superpowers/reports/2026-12-17-lean-wal-wave41.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次42：switch.rs PWSW 双 bank 控制块与原子切换](../superpowers/reports/2026-12-17-lean-wal-wave42.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次43：scan_segment 短缓冲、WalWriter 访问器与 RequestLog 只读视图](../superpowers/reports/2026-12-17-lean-wal-wave43.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次44：整段字节解码与 restore/open/attach 桥](../superpowers/reports/2026-12-17-lean-wal-wave44.md) | current | verified |
| 2026-12-17 | [DG-5 WAL 波次45：单遍字节恢复错误优先级与字节查询桥](../superpowers/reports/2026-12-17-lean-wal-wave45.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次18：连续 N 次追加与最终扫描](../superpowers/reports/2026-12-15-lean-wal-wave18.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次19：payload 级有效性消解追加与扫描前提](../superpowers/reports/2026-12-15-lean-wal-wave19.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次20：段头前缀下的规范状态与连续追加](../superpowers/reports/2026-12-15-lean-wal-wave20.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次21：重开段与前缀规范状态的桥接](../superpowers/reports/2026-12-15-lean-wal-wave21.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次22：连续追加的拒绝路径](../superpowers/reports/2026-12-15-lean-wal-wave22.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次23：format、连续追加与扫描生命周期](../superpowers/reports/2026-12-15-lean-wal-wave23.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次24：超容量缓冲后缀与 format→追加→重开](../superpowers/reports/2026-12-15-lean-wal-wave24.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次25：原地更新段头实例代次](../superpowers/reports/2026-12-15-lean-wal-wave25.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次26：具体拒绝分支与重开序号计算](../superpowers/reports/2026-12-15-lean-wal-wave26.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次27：容量参数化追加与缓冲后缀保留](../superpowers/reports/2026-12-15-lean-wal-wave27.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次28：带后缀段的重开与容量感知 format 生命周期](../superpowers/reports/2026-12-15-lean-wal-wave28.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次29：容量感知拒绝路径与 format 拒绝生命周期](../superpowers/reports/2026-12-15-lean-wal-wave29.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次30：容量内撕裂尾部与带后缀段重开](../superpowers/reports/2026-12-15-lean-wal-wave30.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次31：跨带后缀段与撕裂尾的实例代次更新](../superpowers/reports/2026-12-15-lean-wal-wave31.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次32：容量感知拒绝后的重开与扫描](../superpowers/reports/2026-12-15-lean-wal-wave32.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次33：撕裂尾恢复稳定性与短尾剩余容量](../superpowers/reports/2026-12-15-lean-wal-wave33.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次34：撕裂尾上的重开-发布代次生命周期](../superpowers/reports/2026-12-15-lean-wal-wave34.md) | current | verified |
| 2026-12-15 | [DG-5 WAL 波次35：校验和尾零区的重开-发布代次生命周期](../superpowers/reports/2026-12-15-lean-wal-wave35.md) | current | verified |
| 2026-12-11 | [DG-5 WAL 波次17：append 与 N 条记录扫描的状态级集成](../superpowers/reports/2026-12-11-lean-wal-wave17.md) | current | verified |
| 2026-12-10 | [DG-5 WAL 波次10：CRC32C 实现与段头编码往返](../superpowers/reports/2026-12-10-lean-wal-wave10.md) | current | verified |
| 2026-12-10 | [DG-5 WAL 波次11：记录编码器与五种负载往返](../superpowers/reports/2026-12-10-lean-wal-wave11.md) | current | verified |
| 2026-12-10 | [DG-5 WAL 波次12：`WalWriter::append` 容量、错误与状态更新](../superpowers/reports/2026-12-10-lean-wal-wave12.md) | current | verified |
| 2026-12-10 | [DG-5 WAL 波次13：追加尾部解析与单记录扫描（choice-free 审计修复）](../superpowers/reports/2026-12-10-lean-wal-wave13.md) | current | verified |
| 2026-12-10 | [DG-5 WAL 波次14：多记录扫描与损坏/截断尾部](../superpowers/reports/2026-12-10-lean-wal-wave14.md) | current | verified |
| 2026-12-10 | [DG-5 WAL 波次15：任意 N 条递增记录的扫描归纳](../superpowers/reports/2026-12-10-lean-wal-wave15.md) | current | verified |
| 2026-12-10 | [DG-5 WAL 波次16：N 条记录后的任意尾部与逐记录拒绝](../superpowers/reports/2026-12-10-lean-wal-wave16.md) | current | verified |
| 2026-12-09 | [DG-5 WAL 波次6：请求表槽物理布局的 Lean 模型](../superpowers/reports/2026-12-08-lean-wal-wave6.md) | current | verified |
| 2026-12-09 | [DG-5 监督者重启预算：Lean 模型](../superpowers/reports/2026-12-09-lean-supervisor-restart.md) | current | verified |
| 2026-12-09 | [DG-5 WAL 波次7：确认槽表一致性与数值边界](../superpowers/reports/2026-12-09-lean-wal-wave7.md) | current | verified |
| 2026-12-09 | [DG-5 WAL 波次8：字节级尾部丢弃与中部 fail-closed；`open` 重开模型](../superpowers/reports/2026-12-09-lean-wal-wave8.md) | current | verified |
| 2026-12-09 | [DG-5 WAL 波次9：32 B 段头解析、`open` 段头尺寸更正](../superpowers/reports/2026-12-09-lean-wal-wave9.md) | current | verified |
| 2026-12-08 | [DG-5 WAL 波次3：双 bank 控制块、恢复一致性与确认原子性的 Lean 模型](../superpowers/reports/2026-12-08-lean-wal-wave3.md) | current | verified |
| 2026-12-08 | [DG-5 WAL 波次4：多 cookie 请求表键重构的 Lean 模型](../superpowers/reports/2026-12-08-lean-wal-wave4.md) | current | verified |
| 2026-12-08 | [DG-5 WAL 波次5：恢复期 fail-closed 与结算迁移对齐的 Lean 模型](../superpowers/reports/2026-12-08-lean-wal-wave5.md) | current | verified |
| 2026-12-07 | [FS-R3 / DRV-4：真实盘块服务、提交屏障与跨启动恢复](../superpowers/reports/2026-12-06-redoxfs-block-persistence.md) | current | verified |
| 2026-12-06 | [RedoxFS 稳定版、共享路径/OFD 接线与磁盘镜像工具](../superpowers/reports/2026-12-05-redoxfs-stable-backend.md) | current | partial |
| 2026-12-06 | [默认 Store / Linux 切换 RedoxFS 与 PVFS 删除](../superpowers/reports/2026-12-06-redoxfs-default-replacement.md) | current | partial |
| 2026-12-05 | [DG-3-4：块 I/O 配额适配接口报告](../superpowers/reports/2026-12-05-dg3-block-quota-adapter.md) | historical | verified |
| 2026-12-05 | [DG-3：域槽回收复用修正报告](../superpowers/reports/2026-12-05-dg3-domain-slot-reuse.md) | historical | verified |
| 2026-12-05 | [DG-3-4：磁盘/网络 I/O 配额 host 模型报告](../superpowers/reports/2026-12-05-dg3-io-quota-host-model.md) | historical | verified |
| 2026-12-05 | [DG-3：网络服务默认退出语义修正报告](../superpowers/reports/2026-12-05-dg3-network-default-exit.md) | historical | verified |
| 2026-12-05 | [DG-3-4：原生网络服务按域配额接线报告](../superpowers/reports/2026-12-05-dg3-network-quota-service.md) | historical | verified |
| 2026-12-05 | [DG-4-1b：最小后端接口与对象身份宽化 host 报告](../superpowers/reports/2026-12-05-dg4-backend-host-report.md) | current | verified |
| 2026-12-05 | [波次 3：FileBackend lookup/truncate 与 PVFS 槽范围 host 报告](../superpowers/reports/2026-12-05-dg4-backend-ops-host.md) | current | verified |
| 2026-12-05 | [波次 2B：块传输形状后端 witness host 报告](../superpowers/reports/2026-12-05-dg4-block-backend-host.md) | current | verified |
| 2026-12-05 | [波次 2A：PVFS 后端适配与 `OpenFiles` 兼容 host 报告](../superpowers/reports/2026-12-05-dg4-pvfs-backend-host.md) | current | verified |
| 2026-12-05 | [DG-5-2d-3g：Store WAL 双槽接线与重连续发水位（host/隔离）](../superpowers/reports/2026-12-05-dg5-store-wal-wiring.md) | current | verified |
| 2026-12-05 | [7-G/DG-5-4b-1 + 4c：真实监督者启动与重启（执行器、内核证据、接线补丁）](../superpowers/reports/2026-12-05-dg5-supervisor-boot-wiring.md) | current | verified |
| 2026-12-05 | [7-G/DG-5-4c：监督者状态机与管理器重启接线（host 片）](../superpowers/reports/2026-12-05-dg5-supervisor-restart-host.md) | current | verified |
| 2026-12-05 | [DG-5-2d-3f：确认水位持久化、原子段切换与崩溃窗口（host 片）](../superpowers/reports/2026-12-05-dg5-wal-ack-crash-window.md) | current | verified |
| 2026-12-05 | [DG-7-1c-d：设备窗口创建授权](../superpowers/reports/2026-12-05-dg7-device-authority.md) | current | verified |
| 2026-12-05 | [DG-7-2b：DMA 缓冲登记](../superpowers/reports/2026-12-05-dg7-dma-register.md) | current | verified |
| 2026-12-05 | [DG-7-2d：IRQ 风暴预算与观测](../superpowers/reports/2026-12-05-dg7-irq-budget.md) | current | verified |
| 2026-12-05 | [DG-7-1c-a：设备范围判别与 MMIO 窗口能力](../superpowers/reports/2026-12-05-dg7-mmio-capability.md) | current | verified |
| 2026-12-05 | [DG-7-1c-b：MMIO 受限映射、撤销与生命周期](../superpowers/reports/2026-12-05-dg7-mmio-map.md) | current | verified |
| 2026-12-05 | [DG-7-1b：授权 PCI 配置端口的真实 QEMU 枚举](../superpowers/reports/2026-12-05-dg7-pci-qemu-enum.md) | current | verified |
| 2026-12-05 | [DG-7-1b-3：真实 QEMU BAR 的资源登记与窗口归属](../superpowers/reports/2026-12-05-dg7-pci-registry-qemu.md) | current | verified |
| 2026-12-05 | [DG-7-5a：设备拆除、旧授权失效与重新绑定](../superpowers/reports/2026-12-05-dg7-rebind.md) | current | verified |
| 2026-12-05 | [DG-7-4a：virtio 复位、重新协商与旧完成拒绝](../superpowers/reports/2026-12-05-dg7-virtio-reset.md) | current | verified |
| 2026-12-05 | [DG-7-2c：virtio-rng 队列见证](../superpowers/reports/2026-12-05-dg7-virtio-rng.md) | current | verified |
| 2026-12-05 | [DG-7-3b：virtio 描述符链与整链完成校验](../superpowers/reports/2026-12-05-dg7-virtqueue-chain.md) | current | verified |
| 2026-12-05 | [DG-7-3c：设备可读描述符与混合方向链](../superpowers/reports/2026-12-05-dg7-virtqueue-mixed.md) | current | verified |
| 2026-12-05 | [DG-7-3a：virtio 队列校验与背压](../superpowers/reports/2026-12-05-dg7-virtqueue.md) | current | verified |
| 2026-12-05 | [DRV-3d：virtio-blk IRQ 观测、有界唤醒与多请求归属](../superpowers/reports/2026-12-05-drv3-matrix-irq-multi.md) | current | partial |
| 2026-12-05 | [DRV-3c：virtio-blk 只读、写故障、超时与复位矩阵](../superpowers/reports/2026-12-05-drv3-matrix.md) | current | partial |
| 2026-12-05 | [DRV-3a：virtio-blk 只读扇区见证](../superpowers/reports/2026-12-05-drv3a-virtio-blk-read.md) | current | verified |
| 2026-12-05 | [DRV-3b：virtio-blk 写、flush 与越界状态](../superpowers/reports/2026-12-05-drv3b-virtio-blk-write-flush.md) | current | verified |
| 2026-12-05 | [G6 基准归档聚合工具与五类本机试点](../superpowers/reports/2026-12-05-g6-aggregation-pilot.md) | historical | verified |
| 2026-12-05 | [G6 1 vCPU 基线采集包装与 Hz 绑定聚合夹具](../superpowers/reports/2026-12-05-g6-baseline-harness.md) | historical | verified |
| 2026-12-05 | [G6 按类/resume/lock 等待增强与真实冒烟（源变化不合格）](../superpowers/reports/2026-12-05-g6-baseline-resume-smoke.md) | historical | verified |
| 2026-12-05 | [DG-3 配额计数的最小 Lean 模型](../superpowers/reports/2026-12-05-lean-quota-model.md) | current | verified |
| 2026-12-05 | [DG-5 恢复请求去重的最小 Lean 模型](../superpowers/reports/2026-12-05-lean-recovery-dedup.md) | current | verified |
| 2026-12-05 | [DG-5 WAL 顺序与崩溃点的最小 Lean 模型](../superpowers/reports/2026-12-05-lean-wal-recovery.md) | current | verified |
| 2026-12-05 | [阶段7并行团队批次：7 轨 host/接线/模型与 lead 集成验收](../superpowers/reports/2026-12-05-stage7-parallel-batch.md) | historical | verified |
| 2026-12-04 | [codex/dg3-remaining-quotas 合并与 DG-3 口径复核](../superpowers/reports/2026-12-04-codex-dg3-merge.md) | current | verified |
| 2026-12-04 | [DG-3-3：页表帧按 VSpace 根归属与每域上限](../superpowers/reports/2026-12-04-dg3-page-table-frames.md) | current | verified |
| 2026-12-04 | [DG-3：会话/OFD、页表帧与审计准入后继](../superpowers/reports/2026-12-04-dg3-remaining-quotas.md) | historical | verified |
| 2026-12-04 | [DG-3-2：会话/OFD 按内核能力空间配额](../superpowers/reports/2026-12-04-dg3-session-ofd.md) | current | verified |
| 2026-12-04 | [DG-4-1：文件对象身份与实例代次（FS-R1 host 片）](../superpowers/reports/2026-12-04-dg4-file-object-identity.md) | current | verified |
| 2026-12-04 | [DG-4-2b：RedoxFS Disk 适配的 Prima Storage 见证（host 片）](../superpowers/reports/2026-12-04-dg4-redoxfs-adapter.md) | current | verified |
| 2026-12-04 | [DG-5-2d-3c：确认水位与请求表项回收（host 片）](../superpowers/reports/2026-12-04-dg5-ack-retention.md) | current | verified |
| 2026-12-04 | [DG-5-2d-3b-1：非发布挂载与序号水位（host 片）](../superpowers/reports/2026-12-04-dg5-attach-watermark.md) | current | verified |
| 2026-12-04 | [DG-5-2d-1：bulk v2 批恢复包装（host 片）](../superpowers/reports/2026-12-04-dg5-batch-recovery.md) | current | verified |
| 2026-12-04 | [DG-5-2d-3a：客户端查询决策（host 片）](../superpowers/reports/2026-12-04-dg5-client-query.md) | current | verified |
| 2026-12-04 | [DG-5-2d-3d：WAL 段压实（host 片）](../superpowers/reports/2026-12-04-dg5-compaction.md) | current | verified |
| 2026-12-04 | [DG-5-4b-3c：受管服务组的内核能力与 syscall（G1-c）](../superpowers/reports/2026-12-04-dg5-group-kernel.md) | current | verified |
| 2026-12-04 | [DG-5-4b-3d：管理器受管组接入（G1-d）](../superpowers/reports/2026-12-04-dg5-group-manager.md) | current | verified |
| 2026-12-04 | [DG-5-4b-3b：受管服务组 host 模型（G1-b）](../superpowers/reports/2026-12-04-dg5-group-model.md) | current | verified |
| 2026-12-04 | [DG-5-2d-2d：恢复会话 opt-in 接入批量数据面](../superpowers/reports/2026-12-04-dg5-optin-drain.md) | current | verified |
| 2026-12-04 | [DG-5-2d-3e：QUERY 线协议与机器探针](../superpowers/reports/2026-12-04-dg5-query-probe.md) | current | verified |
| 2026-12-04 | [DG-5-3a：副作用对账首规则（host 片）](../superpowers/reports/2026-12-04-dg5-reconcile.md) | current | verified |
| 2026-12-04 | [DG-5-2d-2e：恢复会话去重的首份机器证据](../superpowers/reports/2026-12-04-dg5-recovery-probe.md) | current | verified |
| 2026-12-04 | [DG-5-2c：请求表重建与去重（host 片）](../superpowers/reports/2026-12-04-dg5-request-table.md) | current | verified |
| 2026-12-04 | [DG-5-4a：监督者重启预算状态机（host 片）](../superpowers/reports/2026-12-04-dg5-restart-budget.md) | current | verified |
| 2026-12-04 | [DG-5-2d-2c：服务持有 WAL 句柄与客户端确认消息](../superpowers/reports/2026-12-04-dg5-service-wal-handle.md) | current | verified |
| 2026-12-04 | [DG-5-2d-2b：Store 段扩容与 WAL 初始化](../superpowers/reports/2026-12-04-dg5-store-wal-init.md) | current | verified |
| 2026-12-04 | [DG-5-2a：WAL 段/记录编解码与损坏处理（host 片）](../superpowers/reports/2026-12-04-dg5-wal-codec.md) | current | verified |
| 2026-12-04 | [DG-5-2c-2：段头实例代次发布（host 片）](../superpowers/reports/2026-12-04-dg5-wal-header-epoch.md) | current | verified |
| 2026-12-04 | [DG-5-2b：WAL 追加写入器（host 片）](../superpowers/reports/2026-12-04-dg5-wal-writer.md) | current | verified |
| 2026-12-04 | [DG-7-1a：PCI 配置空间与 BAR 中立解析（host 模型）](../superpowers/reports/2026-12-04-dg7-pci-parser.md) | current | verified |
| 2026-12-04 | [DG-7-1b-1：授权 PCI 端口配置、枚举与资源登记（host 片）](../superpowers/reports/2026-12-04-dg7-pci-port-host.md) | current | verified |
| 2026-12-04 | [文档索引去重与跨层主题补齐](../superpowers/reports/2026-12-04-documentation-routing-cleanup.md) | historical | verified |
| 2026-12-04 | [阶段 7 实现审查：恢复会话准入、WAL 身份与 PCI 失败清理](../superpowers/reports/2026-12-04-stage7-implementation-review.md) | historical | verified |
| 2026-12-03 | [DG-0：消除 COW↔State 锁序反转](../superpowers/reports/2026-12-03-dg0-lock-order.md) | current | verified |
| 2026-12-03 | [DG-1：统一时间基座、TLB 期限与注入模型](../superpowers/reports/2026-12-03-dg1-time-base.md) | current | verified |
| 2026-12-03 | [DG-2：完整撤销的完成点、结算与重启重新授权](../superpowers/reports/2026-12-03-dg2-complete-revocation.md) | current | verified |
| 2026-12-03 | [DG-3-1：审计域预算与内核保留（方案 A 首片）](../superpowers/reports/2026-12-03-dg3-audit-domain-budget.md) | current | verified |
| 2026-12-03 | [STAB-1l：跨任务输出 COW 的远程失效](../superpowers/reports/2026-12-03-stab1l-output-cow-shootdown.md) | current | verified |
| 2026-12-03 | [STAB-1m：退休根在 CPU 仍持有时的滞留负例](../superpowers/reports/2026-12-03-stab1m-retired-root-hold.md) | current | verified |
| 2026-12-03 | [STAB-1n：终止位对发布与唤醒的门控](../superpowers/reports/2026-12-03-stab1n-termination-gate.md) | current | verified |
| 2026-12-03 | [STAB-1o：阻塞在内核等待的成员与组退出](../superpowers/reports/2026-12-03-stab1o-blocked-member-exit.md) | current | verified |
| 2026-12-03 | [STAB-1p：叶替换与目标集之间的并发激活](../superpowers/reports/2026-12-03-stab1p-replace-order.md) | current | verified |
| 2026-12-03 | [STAB-1q：根快照、回收槽 ABA 与空闲换根整改](../superpowers/reports/2026-12-03-stab1q-root-snapshot-lifetime.md) | current | verified |
| 2026-12-03 | [STAB-2 收口：已知机器失败的修复与完整回归输入](../superpowers/reports/2026-12-03-stab2-closeout.md) | current | partial |
| 2026-12-03 | [STAB-3：容器内退休 Capability 的统一映照与释放原子性](../superpowers/reports/2026-12-03-stab3-retired-container-token.md) | current | verified |
| 2026-12-03 | [STAB-4a：按能力空间的 Task/Capability 准入与耗尽隔离](../superpowers/reports/2026-12-03-stab4-space-quota.md) | current | verified |
| 2026-12-03 | [STAB-4b：guest 内 Capability 域配额、隔离与恢复](../superpowers/reports/2026-12-03-stab4b-guest-cap-quota.md) | current | verified |
| 2026-12-03 | [STAB-4c：guest 内 Task 域配额、隔离与线程退出后恢复](../superpowers/reports/2026-12-03-stab4c-guest-task-quota.md) | current | verified |
| 2026-12-03 | [STAB-4d：按能力空间的映射页配额](../superpowers/reports/2026-12-03-stab4d-mapped-pages.md) | current | verified |
| 2026-12-03 | [STAB-4e：按能力空间的 IPC 队列配额](../superpowers/reports/2026-12-03-stab4e-ipc-queue-quota.md) | current | verified |
| 2026-12-03 | [STAB-4f：按能力空间的共享 Segment 物理帧配额](../superpowers/reports/2026-12-03-stab4f-segment-frames.md) | current | verified |
| 2026-12-02 | [STAB-1a：TLB shootdown 协议基础设施与每 CPU 根快照](../superpowers/reports/2026-12-02-stab1a-tlb-protocol.md) | current | verified |
| 2026-12-02 | [STAB-1b：真实映射与 COW 路径接入 TLB shootdown](../superpowers/reports/2026-12-02-stab1b-shootdown-integration.md) | current | verified |
| 2026-12-02 | [STAB-1c：fork/exec/exit 与用户输出路径接入 TLB shootdown](../superpowers/reports/2026-12-02-stab1c-fork-exec-exit.md) | current | verified |
| 2026-12-02 | [STAB-1d：受控共享 root 的真实路径 shootdown 矩阵](../superpowers/reports/2026-12-02-stab1d-shared-root-matrix.md) | current | verified |
| 2026-12-02 | [STAB-1e：卸载期间的根激活窗口闭合](../superpowers/reports/2026-12-02-stab1e-activation-window.md) | current | verified |
| 2026-12-02 | [STAB-1f：跨 CPU 根 PML4 延迟回收](../superpowers/reports/2026-12-02-stab1f-root-retirement.md) | current | verified |
| 2026-12-02 | [STAB-1g：CS 感知的远程停核](../superpowers/reports/2026-12-02-stab1g-cs-aware-stop.md) | current | verified |
| 2026-12-02 | [STAB-1h：停核 CS 门控负例与内核来源重试](../superpowers/reports/2026-12-02-stab1h-cs-gate-negative.md) | current | verified |
| 2026-12-02 | [STAB-1i：进程组退出的终止标志与停核屏障](../superpowers/reports/2026-12-02-stab1i-termination-quiesce.md) | current | verified |
| 2026-12-02 | [STAB-1j：跨 CPU 进程组成员的退出与停核](../superpowers/reports/2026-12-02-stab1j-cross-cpu-group-exit.md) | current | verified |
| 2026-12-02 | [STAB-1k：内核长路径成员的屏障超时与 EAGAIN 重试](../superpowers/reports/2026-12-02-stab1k-quiesce-timeout-eagain.md) | current | verified |
| 2026-12-02 | [STAB-2：抢占探针收尾等待自旋标记落盘](../superpowers/reports/2026-12-02-stab2-preempt-marker-settle.md) | current | verified |
| 2026-12-01 | [P5-4-2：有界单页 TLB shootdown 协议探针](../superpowers/reports/2026-12-01-p5-4-2-tlb-shootdown.md) | current | verified |
| 2026-12-01 | [FS-R0 RedoxFS 上游前置验证与裸机编译修补](../superpowers/reports/2026-12-01-redoxfs-preflight.md) | current | verified |
| 2026-12-01 | [STAB-2：exec 后二次 fork 缺页根因（并发 exec 段过早回收）与修复](../superpowers/reports/2026-12-01-stab2-exec-refork-reclaim.md) | current | verified |
| 2026-12-01 | [STAB-2：N1 信号丢唤醒与已交付数据取消语义](../superpowers/reports/2026-12-01-stab2-n1-signal-wakeup.md) | current | verified |

### 证据与复核 2026-11

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-11-28 | [文档整理、合并与压缩记录](../superpowers/reports/2026-11-27-documentation-consolidation.md) | historical | verified |
| 2026-11-28 | [P5-3b-2：CPL3 入口、`syscall` 快路径与恢复跳板的每 CPU 分区](../superpowers/reports/2026-11-28-p5-3b2-user-fastpath-percpu.md) | current | verified |
| 2026-11-28 | [P5-3b-3：每 CPU 可运行队列、创建时放置、唯一运行者与真实双核负载](../superpowers/reports/2026-11-28-p5-3b3-queue-placement.md) | current | verified |
| 2026-11-28 | [P5-3b-4：held-launch 放置、prepared fork/线程发布、双核 exec 与丢唤醒矩阵](../superpowers/reports/2026-11-28-p5-3b4-launch-exec-lost-wakeup.md) | current | verified |
| 2026-11-28 | [P5-3b-5：Gate 创建路径放置与反向跨核丢唤醒矩阵](../superpowers/reports/2026-11-28-p5-3b5-gate-placement-reverse-wakeup.md) | current | verified |
| 2026-11-28 | [P5-3b-6：程序级 fork/exec 与 fork/exec 后双向丢唤醒矩阵](../superpowers/reports/2026-11-28-p5-3b6-program-fork-exec-post-wakeup.md) | current | verified |
| 2026-11-28 | [P5-4-1：AP LAPIC 窗口与有界定向 IPI 往返](../superpowers/reports/2026-11-28-p5-4-1-directed-ipi.md) | historical | verified |
| 2026-11-27 | [Lean `Formal.AuditQuery`：§13.2 `audit(cap)` 查询最小模型](../superpowers/reports/2026-11-25-lean-audit-query.md) | current | verified |
| 2026-11-27 | [Lean `Formal.Audit`：§13.1 事件信封与 W13 日志核心最小模型](../superpowers/reports/2026-11-25-lean-audit.md) | current | verified |
| 2026-11-27 | [架构规划修订与异构 ISA 复核记录](../superpowers/reports/2026-11-27-architecture-isa-re-review.md) | historical | partial |
| 2026-11-27 | [Lean 审计对象类型丢失修复](../superpowers/reports/2026-11-27-lean-audit-object-identity.md) | historical | verified |
| 2026-11-27 | [Lean 撤销不变量的连续操作闭合修复](../superpowers/reports/2026-11-27-lean-revoke-composition.md) | historical | verified |
| 2026-11-27 | [P5-0：SMP 状态所有权设计与 CPU 本地状态基座](../superpowers/reports/2026-11-27-p5-0-state-partition.md) | current | partial |
| 2026-11-27 | [P5-1：ACPI/MADT 解析与 2/4 vCPU 只读探测](../superpowers/reports/2026-11-27-p5-1-acpi-madt-host.md) | current | verified |
| 2026-11-27 | [P5-2：AP 启动原型（INIT-SIPI-SIPI 到长模式）](../superpowers/reports/2026-11-27-p5-2-ap-bringup.md) | current | verified |
| 2026-11-27 | [P5-3a：每 CPU GDT/TSS 与共享 IDT](../superpowers/reports/2026-11-27-p5-3a-percpu-gdt-tss.md) | current | verified |
| 2026-11-27 | [P5-3b-1：CPL0 `int 0x80`/#PF 每 CPU 入口现场探针](../superpowers/reports/2026-11-27-p5-3b1-entry-percpu.md) | current | verified |
| 2026-11-27 | [GS-1：`syscall` 路径 `swapgs` 与每任务用户 GS（受控探针）](../superpowers/reports/2026-11-27-p5-gs1-syscall-swapgs.md) | current | verified |
| 2026-11-27 | [GS-2：异常/中断/IRQ 入口出口 `swapgs` 与 NMI/IST](../superpowers/reports/2026-11-27-p5-gs2-trap-swapgs-nmi.md) | current | verified |
| 2026-11-27 | [GS-3：每 CPU GS 区与经 `%gs` 的 CPU 索引](../superpowers/reports/2026-11-27-p5-gs3-percpu-gs-area.md) | current | verified |
| 2026-11-27 | [失效候选提案清理与 Git 恢复](../superpowers/reports/2026-11-27-proposal-cleanup.md) | historical | verified |
| 2026-11-27 | [WIN-M2 补片：真实 DLL 导出与发布失败清理](../superpowers/reports/2026-11-27-windows-m2-real-dll.md) | current | verified |
| 2026-11-27 | [WIN-M3 部分：多模块导入、静态 TLS 布局与三 DLL ring3 原型](../superpowers/reports/2026-11-27-windows-m3-loader-runtime.md) | current | partial |
| 2026-11-27 | [Windows LibOS 计划书审计（2026-11-27）](../superpowers/reports/2026-11-27-windows-plan-audit.md) | current | partial |
| 2026-11-26 | [P4-0：Gate/IPC 分段测量基线与候选](../superpowers/reports/2026-11-26-p4-baseline.md) | current | verified |
| 2026-11-26 | [P4 收口：Gate/IPC 测量、候选评估与回归证据包](../superpowers/reports/2026-11-26-p4-closeout.md) | current | partial |
| 2026-11-26 | [P4-2a：G5 细分采样探针与阶段分解](../superpowers/reports/2026-11-26-p4-segmentation-probe.md) | current | verified |
| 2026-11-26 | [P4-1：Gate 递送/恢复分段确认与候选](../superpowers/reports/2026-11-26-p4-segmentation.md) | current | partial |
| 2026-11-26 | [WIN-M1：PE32+ 解析与 Win64 ABI 宿主模型](../superpowers/reports/2026-11-26-windows-m1-pe-model.md) | current | verified |
| 2026-11-26 | [WIN-M2 前置：PE32+ 平铺装载宿主模型](../superpowers/reports/2026-11-26-windows-m2-preflight.md) | current | verified |
| 2026-11-26 | [WIN-M2 ring3 原型：原样 PE32+ 子任务执行](../superpowers/reports/2026-11-26-windows-m2-ring3.md) | current | verified |
| 2026-11-25 | [P3-2：C 适配层数据面锁拆分与在途引用](../superpowers/reports/2026-11-24-p3-adapter-lock-split.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Container`：W4 容器/位置双向一致最小模型](../superpowers/reports/2026-11-25-lean-container.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Cow`：COW 组合最小参考模型（BLK-001 后续切片）](../superpowers/reports/2026-11-25-lean-cow-refine.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Drop`：`cap_drop` 规范层最小模型（§4.5）](../superpowers/reports/2026-11-25-lean-drop.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Memseg`：双视图与帧归属最小参考模型（BLK-001 后续切片）](../superpowers/reports/2026-11-25-lean-memseg-refine.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Move`：§4.6 位置迁移与 W3 唯一位置最小模型](../superpowers/reports/2026-11-25-lean-move.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Revoke`：选择性撤销域最小参考模型（7-D 抽象前瞻）](../superpowers/reports/2026-11-25-lean-revoke.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Subscription`：§12.4 / W15 订阅生命周期最小模型](../superpowers/reports/2026-11-25-lean-subscription.md) | current | verified |
| 2026-11-25 | [Lean `Formal.Tlb`：TLB 缓存最小参考模型（BLK-001 后续切片）](../superpowers/reports/2026-11-25-lean-tlb-refine.md) | current | verified |
| 2026-11-25 | [P3-2：C 适配层控制面锁拆分（工作项 3 完成）](../superpowers/reports/2026-11-25-p3-adapter-control-lock.md) | current | verified |
| 2026-11-25 | [P3-3：直连 v2 会话 QEMU 正反例矩阵](../superpowers/reports/2026-11-25-p3-async-matrix.md) | current | verified |
| 2026-11-25 | [P3 收口：有界异步批量证据包与复核输入](../superpowers/reports/2026-11-25-p3-closeout.md) | current | partial |
| 2026-11-24 | [P3-2：C 适配层数据面 v2（fork 反例修复）](../superpowers/reports/2026-11-24-p3-frontend-v2-data-plane.md) | current | verified |
| 2026-11-19 | [P3-2：前端 v2 接线（Rust 侧交付，C 数据面受阻）](../superpowers/reports/2026-11-19-p3-frontend-v2.md) | current | verified |
| 2026-11-18 | [P2b-6：P2b 收口](../superpowers/reports/2026-11-18-p2b-closeout.md) | current | partial |
| 2026-11-18 | [P2b-5：代理路径正反例矩阵](../superpowers/reports/2026-11-18-p2b-proxy-matrix.md) | current | verified |
| 2026-11-18 | [P2b-4：镜像接线、管理器签发会话与两 ABI 场景](../superpowers/reports/2026-11-18-p2b-proxy-wiring.md) | current | verified |
| 2026-11-18 | [P3-0：异步批量契约与状态机](../superpowers/reports/2026-11-18-p3-async-state-machine.md) | current | verified |
| 2026-11-18 | [P3-1：Store v2 会话](../superpowers/reports/2026-11-18-p3-store-v2.md) | current | verified |
| 2026-11-17 | [P2b-3：fork/exec/exit 文件生命周期迁移](../superpowers/reports/2026-11-17-p2b-fork-exit.md) | historical | verified |
| 2026-11-17 | [P2b-2：Linux 前端切换到 Store 批量数据面](../superpowers/reports/2026-11-17-p2b-linux-frontend.md) | historical | verified |
| 2026-11-17 | [P2b-0/P2b-1：Linux Store 批量数据面](../superpowers/reports/2026-11-17-p2b-store-batch-ops.md) | historical | verified |
| 2026-11-16 | [P2a：管理器签发代理会话与受限根视图](../superpowers/reports/2026-11-16-stage7-proxy-session.md) | current | verified |
| 2026-11-11 | [LibOS 数据通路改造：共享批量文件首片](../superpowers/reports/2026-11-10-libos-data-path.md) | historical | verified |
| 2026-11-08 | [7-0 C1 COW 基准与 IPC 整改自身远端后继](../superpowers/reports/2026-11-07-stage7-cow-benchmark.md) | historical | verified |
| 2026-11-08 | [7-0 IPC 审计排序整改与 I1 远端后继](../superpowers/reports/2026-11-07-stage7-ipc-audit-order.md) | historical | verified |
| 2026-11-08 | [7-0 根Cargo图依赖源码与NOTICE材料](../superpowers/reports/2026-11-08-stage7-cargo-materials.md) | historical | verified |
| 2026-11-08 | [7-0 源码/验收证据包与73056ba主分支CI后继](../superpowers/reports/2026-11-08-stage7-evidence-package.md) | historical | verified |
| 2026-11-08 | [7-0 L1 端到端 LibOS 基准与 C1 自身远端后继](../superpowers/reports/2026-11-08-stage7-libos-benchmark.md) | historical | verified |
| 2026-11-07 | [7-0 CI分组、锁定输入与验收身份](../superpowers/reports/2026-11-06-stage7-ci-evidence.md) | historical | verified |
| 2026-11-07 | [7-0九组CI通过与可复核Gate内核路径基线](../superpowers/reports/2026-11-07-stage7-ci-green-gate-baseline.md) | historical | verified |
| 2026-11-07 | [7-0首次远端CI：嵌套bootloader输入准备整改](../superpowers/reports/2026-11-07-stage7-ci-remediation.md) | historical | partial |
| 2026-11-07 | [7-0 G5用户态Gate往返基线与普通回归](../superpowers/reports/2026-11-07-stage7-gate-user-benchmark.md) | historical | verified |
| 2026-11-07 | [7-0 I1授权IPC往返基线与N1远端后继](../superpowers/reports/2026-11-07-stage7-ipc-benchmark.md) | historical | verified |
| 2026-11-07 | [7-0 N1原生syscall基线与G5远端后继](../superpowers/reports/2026-11-07-stage7-native-syscall-benchmark.md) | historical | verified |
| 2026-11-06 | [RV-1后继：解除Gate交付的通用能力历史上限](../superpowers/reports/2026-11-06-gate-request-audit-history.md) | historical | verified |
| 2026-11-06 | [阶段0–6实现审查与跨阶段整改](../superpowers/reports/2026-11-06-stage0-6-review-remediation.md) | historical | verified |
| 2026-11-06 | [阶段 6 实现复核（2026-11-06）](../superpowers/reports/2026-11-06-stage6-implementation-review.md) | current | partial |
| 2026-11-06 | [阶段6实现复核整改（RV-1–RV-7）](../superpowers/reports/2026-11-06-stage6-review-remediation.md) | historical | verified |
| 2026-11-06 | [阶段7启动与首个7-0工程增量](../superpowers/reports/2026-11-06-stage7-start.md) | historical | verified |
| 2026-11-04 | [阶段6：进程、线程信号、逐调用差分与统一验收](../superpowers/reports/2026-11-02-stage6-process-and-differential.md) | current | verified |
| 2026-11-01 | [阶段6续做：独立上下文、Linux信号及共享线程/futex](../superpowers/reports/2026-11-01-stage6-context-signals-threads.md) | historical | partial |
| 2026-11-01 | [S6-M1 / M1c–M1d：代理复制与 G2/G3 生命周期验收](../superpowers/reports/2026-11-01-stage6-gate-copy-lifecycle.md) | historical | verified |
| 2026-11-01 | [S6-M2：RAM 复制、四段装载几何与八页栈](../superpowers/reports/2026-11-01-stage6-loader-geometry.md) | historical | verified |
| 2026-11-01 | [阶段6续做：停车装载、用户态LibOS与冻结制品镜像](../superpowers/reports/2026-11-01-stage6-managed-linux-loader.md) | historical | partial |
| 2026-11-01 | [阶段 6：计量、内核映射跨度与原生 Gate 封装（未完成整阶段）](../superpowers/reports/2026-11-01-stage6-measurement-and-boot-span.md) | historical | partial |
| 2026-11-01 | [W7：30秒预算的分段定位](../superpowers/reports/2026-11-01-stage6-w7-timing-diagnosis.md) | historical | partial |

### 证据与复核 2026-10

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-10-31 | [阶段 6 准备性切片：静态 ELF 装载一致性与初始 auxv](../superpowers/reports/2026-10-28-stage6-loader-slice.md) | current | verified |
| 2026-10-31 | [S6-M1 当前评审阻塞整改、COSIR 技术评审与 7-A 有界探索](../superpowers/reports/2026-10-29-stage6-m1-blocker-closure.md) | historical | verified |
| 2026-10-31 | [阶段 6 启动与首个 S6-M2 增量：确定性 `AT_RANDOM`](../superpowers/reports/2026-10-29-stage6-start.md) | current | verified |
| 2026-10-31 | [S6-M1 审计耗尽：首次诊断与全局停止控制器](../superpowers/reports/2026-10-30-stage6-audit-fail-stop.md) | historical | verified |
| 2026-10-31 | [S6-M1 审计停止控制器：裸机耗尽与停止边界验收](../superpowers/reports/2026-10-30-stage6-audit-stop-qemu.md) | historical | verified |
| 2026-10-31 | [S6-M1 内核私有等待：登记、信号隔离与代次完成](../superpowers/reports/2026-10-30-stage6-private-completion-waits.md) | historical | verified |
| 2026-10-31 | [S6-M1 接线前置：真实页表输出预检与 COW 事务](../superpowers/reports/2026-10-30-stage6-user-copy-transactions.md) | historical | verified |
| 2026-10-31 | [文档日志附件整理：关键证据内嵌 Markdown](../superpowers/reports/2026-10-31-documentation-log-inline.md) | historical | verified |
| 2026-10-31 | [内核有限能力槽表的 Lean 组合证明](../superpowers/reports/2026-10-31-kernel-handle-table-proof.md) | historical | verified |
| 2026-10-31 | [Rust 句柄源码到 Lean 模型的细化证明](../superpowers/reports/2026-10-31-rust-handle-source-refinement.md) | historical | verified |
| 2026-10-31 | [阶段 1～5 复核与整改](../superpowers/reports/2026-10-31-stage1-5-regression-remediation.md) | historical | verified |
| 2026-10-31 | [S6-M2：526 页映像、额度失败与大映像再次 exec](../superpowers/reports/2026-10-31-stage6-exec-frame-capacity.md) | historical | verified |
| 2026-10-31 | [S6-M1 Ready 目标挂接准入整改](../superpowers/reports/2026-10-31-stage6-gate-admission.md) | historical | verified |
| 2026-10-31 | [S6-M1/M1b 最后服务授权丢失钩子](../superpowers/reports/2026-10-31-stage6-gate-authority-loss.md) | historical | verified |
| 2026-10-31 | [S6-M1 原生 Gate 控制失败尝试审计](../superpowers/reports/2026-10-31-stage6-gate-control-rejections.md) | historical | verified |
| 2026-10-31 | [S6-M1/M1b trap 接线与 G1 裸机见证](../superpowers/reports/2026-10-31-stage6-gate-dispatch.md) | historical | verified |
| 2026-10-31 | [S6-M1/M1b 内核门控对象与请求生命周期](../superpowers/reports/2026-10-31-stage6-gate-lifecycle.md) | historical | verified |
| 2026-10-31 | [阶段6主分支整合：输入、容量与冻结台账](../superpowers/reports/2026-10-31-stage6-main-merge.md) | historical | verified |
| 2026-10-31 | [S6-M2：按需 ELF 输入与 exec 失败退栈回收](../superpowers/reports/2026-10-31-stage6-streamed-elf-input.md) | historical | verified |
| 2026-10-30 | [S6-M2 机械项：冻结台账、单一 `auxv` 键源与映像长度窗口](../superpowers/reports/2026-10-30-stage6-freeze-ledgers.md) | historical | verified |
| 2026-10-29 | [S6-M1 六项决定复审：保留最小路线，纠正安全与活性主张](../superpowers/reports/2026-10-29-stage6-m1-decision-review.md) | historical | partial |
| 2026-10-27 | [阶段 0–5 缺口后继工作记录与统一验收](../superpowers/reports/2026-10-25-stage0-5-gap-followup.md) | historical | verified |
| 2026-10-27 | [实现质量独立审查（2026-10-27）](../superpowers/reports/2026-10-27-implementation-quality-review.md) | historical | partial |
| 2026-10-27 | [POSIX std 后端实现与验证](../superpowers/reports/2026-10-27-posix-std-backend-report.md) | historical | verified |
| 2026-10-27 | [POSIX std 后继：文件I/O与IPC接收归账](../superpowers/reports/2026-10-27-posix-std-file-io-report.md) | historical | verified |
| 2026-10-27 | [阶段 5 出口签署（SPEC-152）](../superpowers/reports/2026-10-27-stage5-exit-signoff.md) | current | verified |
| 2026-10-25 | [fork 续执行与进程边界整改验证](../superpowers/reports/2026-10-24-fork-continuation-report.md) | historical | partial |
| 2026-10-25 | [阶段 5 缺口补强验证记录](../superpowers/reports/2026-10-25-stage5-gap-closure-report.md) | historical | verified |
| 2026-10-24 | [Asterinas 参考续篇：一次初始化与启动发布验证](../superpowers/reports/2026-10-24-asterinas-once-publication-report.md) | historical | partial |
| 2026-10-24 | [Asterinas 参考续篇：POD 与恢复帧缓冲验证](../superpowers/reports/2026-10-24-asterinas-pod-buffer-report.md) | historical | verified |
| 2026-10-24 | [Asterinas 复用与 OSTD 临界区验证报告](../superpowers/reports/2026-10-24-asterinas-reuse-report.md) | historical | verified |
| 2026-10-24 | [文档生命周期治理与过时材料清理报告](../superpowers/reports/2026-10-24-documentation-lifecycle-report.md) | historical | verified |
| 2026-10-24 | [内核句柄、权限与 Lean 模型补强](../superpowers/reports/2026-10-24-kernel-handle-model-report.md) | historical | verified |
| 2026-10-24 | [musl 移植补强：调用边界与 fd/stdio 验证](../superpowers/reports/2026-10-24-musl-port-boundary-report.md) | historical | verified |
| 2026-10-24 | [原生运行时与服务重构验证](../superpowers/reports/2026-10-24-native-runtime-service-report.md) | historical | verified |
| 2026-10-23 | [文档体系重构与验收报告](../superpowers/reports/2026-10-23-documentation-restructure-report.md) | historical | maintained |
| 2026-10-23 | [阶段 5 / M14：tty 输入与最小 console 实现报告](../superpowers/reports/2026-10-23-stage5-m14-tty-input.md) | historical | record |
| 2026-10-23 | [阶段 5 / M15a-1：WaitObject 无阻塞切片实现报告](../superpowers/reports/2026-10-23-stage5-m15a-waitobject.md) | historical | record |
| 2026-10-23 | [阶段 5 / M15a-2：WaitObject 阻塞/唤醒/超时实现报告](../superpowers/reports/2026-10-23-stage5-m15a2-waitobject-blocking.md) | historical | record |
| 2026-10-23 | [阶段 5 / M15b-1：Process/Thread 元数据实现报告](../superpowers/reports/2026-10-23-stage5-m15b1-process-metadata.md) | historical | record |
| 2026-10-23 | [阶段 5 / M15b-2a：共享能力空间的线程创建实现报告](../superpowers/reports/2026-10-23-stage5-m15b2a-thread-create.md) | historical | record |
| 2026-10-23 | [阶段 5 / M15b-2b：线程槽位回收与 W2 端到端报告](../superpowers/reports/2026-10-23-stage5-m15b2b-thread-slots.md) | historical | record |
| 2026-10-23 | [阶段 5 / M16a：futex WAIT/WAKE 子集实现报告](../superpowers/reports/2026-10-23-stage5-m16a-futex.md) | historical | record |
| 2026-10-23 | [阶段 5 / M16b-1：clone/线程退出的内核基础与 musl 阻塞点](../superpowers/reports/2026-10-23-stage5-m16b1-clone-basis.md) | historical | record |
| 2026-10-23 | [阶段 5 / M16b-2：musl clone 路由与 pthread 进展](../superpowers/reports/2026-10-23-stage5-m16b2-musl-clone.md) | historical | record |
| 2026-10-23 | [阶段 5 / M16b-3：pthread 创建/join 打通与 clear_child_tid](../superpowers/reports/2026-10-23-stage5-m16b3-pthread-join.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17b-1：wait4 状态机模型实现报告](../superpowers/reports/2026-10-23-stage5-m17b1-wait4-model.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17b-2b：general COW 与 fork syscall（W6 部分通过）](../superpowers/reports/2026-10-23-stage5-m17b2-cow-fork.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17b-2a：COW 页表原语实现报告](../superpowers/reports/2026-10-23-stage5-m17b2-cow-primitives.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17b-3：fork 子进程僵尸保留与唤醒回收](../superpowers/reports/2026-10-23-stage5-m17b3-zombie-wait.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17b-4：fork/wait 打通（W6）](../superpowers/reports/2026-10-23-stage5-m17b4-fork-wait.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17c-1：静态 ELF 解析与初始栈（host 证据）](../superpowers/reports/2026-10-23-stage5-m17c1-elf-plan.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17c-3：exec_replace 打通（W7）](../superpowers/reports/2026-10-23-stage5-m17c3-exec.md) | historical | record |
| 2026-10-23 | [阶段 5 / M17c-4：VFS 镜像 → fork → exec_replace（W7b）](../superpowers/reports/2026-10-23-stage5-m17c4-execve-vfs.md) | historical | record |
| 2026-10-23 | [阶段 5 / M18a：最小信号（kill 默认终止）与 wait4 信号状态](../superpowers/reports/2026-10-23-stage5-m18a-signal-kill.md) | historical | record |
| 2026-10-23 | [阶段 5 / M18b：sigaction + handler 递送 + sigreturn](../superpowers/reports/2026-10-23-stage5-m18b-sigaction.md) | historical | record |
| 2026-10-23 | [阶段 5 / M19：用户态 loopback IPv4/UDP 子集实现报告](../superpowers/reports/2026-10-23-stage5-m19-loopback-udp.md) | historical | record |
| 2026-10-23 | [阶段 5 / M20：兼容矩阵定稿](../superpowers/reports/2026-10-23-stage5-m20-compat-final.md) | historical | record |
| 2026-10-23 | [阶段 5 / M21：出口评审（未签署）](../superpowers/reports/2026-10-23-stage5-m21-exit-review.md) | historical | record |
| 2026-10-23 | [阶段 5 / ISSUE-THREAD-CAPACITY-001 调查记录](../superpowers/reports/2026-10-23-stage5-thread-capacity-investigation.md) | historical | record |
| 2026-10-23 | [VFS / LibOS 基础重构验证报告](../superpowers/reports/2026-10-23-vfs-libos-foundation-report.md) | historical | verified |
| 2026-10-22 | [阶段 5 / M11：文件树变更（`mkdir`/`rmdir`/`unlink`）](../superpowers/reports/2026-10-22-stage5-m11-file-mutation.md) | historical | record |
| 2026-10-22 | [阶段 5 / M12：C 启动栈与退出清理（M12a/M12b）](../superpowers/reports/2026-10-22-stage5-m12-c-startup.md) | historical | record |
| 2026-10-22 | [阶段 5 / M13a：符号链接、rename 与 fchdir 实现报告](../superpowers/reports/2026-10-22-stage5-m13a-vfs-links.md) | historical | record |
| 2026-10-22 | [阶段 5 / M13b：权限位、umask 与 stdio 文件 API 报告](../superpowers/reports/2026-10-22-stage5-m13b-permissions-stdio.md) | historical | record |
| 2026-10-21 | [阶段 5 / M10：匿名内存与保护（`mmap`/`munmap`/`mprotect` + 内核 `memseg_protect`）](../superpowers/reports/2026-10-21-stage5-m10-anon-memory.md) | historical | record |
| 2026-10-21 | [阶段 5 / M9：`statx` 元数据、`chdir`/`getcwd` 与 sbase `cat`/`ls`](../superpowers/reports/2026-10-21-stage5-m9-metadata-cwd.md) | historical | record |
| 2026-10-20 | [阶段 5 / M8：用户态 VFS/rootfs、通用 fd 与多级路径](../superpowers/reports/2026-10-20-stage5-m8-user-vfs.md) | historical | record |
| 2026-10-19 | [阶段 5 · M5 首切片：sbase `echo` E1–E6](../superpowers/reports/2026-10-19-stage5-m5-sbase-echo.md) | historical | record |
| 2026-10-19 | [阶段 5 M6：POSIX 时间首切片（clock_gettime / nanosleep）](../superpowers/reports/2026-10-19-stage5-m6-time.md) | historical | record |
| 2026-10-19 | [阶段 5 M7：完整本地 fd 表、`dup` 与 `getpid`](../superpowers/reports/2026-10-19-stage5-m7-fd-table.md) | historical | record |
| 2026-10-18 | [阶段 1–4 实现复核（阶段 5 输入）](../superpowers/reports/2026-10-18-stage1-4-implementation-review.md) | historical | record |
| 2026-10-18 | [SPEC-151：阶段 1 遗留 Open ISSUE 整改（AUTH-003/004、AUDIT-007、CAP-004）](../superpowers/reports/2026-10-18-stage1-open-issues-spec151.md) | historical | record |
| 2026-10-18 | [阶段 2 实现复核与 IPC 整改](../superpowers/reports/2026-10-18-stage2-ipc-review-remediation.md) | historical | record |
| 2026-10-18 | [阶段 3 实现复核与整改（2026-10-18）](../superpowers/reports/2026-10-18-stage3-review-remediation.md) | historical | record |
| 2026-10-18 | [阶段 5：首个 C ELF 的服务后 QEMU 见证](../superpowers/reports/2026-10-18-stage5-c-elf-qemu.md) | historical | record |
| 2026-10-18 | [阶段 5：C Task 初始栈见证](../superpowers/reports/2026-10-18-stage5-c-start-stack.md) | historical | record |
| 2026-10-18 | [阶段 5 片 C：tty 字节流、`write(1/2)` 与同源 `_exit` 见证](../superpowers/reports/2026-10-18-stage5-c-tty-write.md) | historical | record |
| 2026-10-18 | [阶段 5：服务后静态容量水位](../superpowers/reports/2026-10-18-stage5-capacity-watermarks.md) | historical | record |
| 2026-10-18 | [阶段 5 准入分析：POSIX 源码兼容](../superpowers/reports/2026-10-18-stage5-entry-analysis.md) | historical | record |
| 2026-10-18 | [阶段 5 启动：首个新 Task 容量与 profile 草案](../superpowers/reports/2026-10-18-stage5-kickoff.md) | historical | record |
| 2026-10-18 | [阶段 5：同源 C `main` 返回码见证](../superpowers/reports/2026-10-18-stage5-main-return-status.md) | historical | record |
| 2026-10-18 | [阶段 5：musl M0 依赖盘点](../superpowers/reports/2026-10-18-stage5-musl-m0-inventory.md) | historical | record |
| 2026-10-18 | [阶段 5 · musl M2：C 系统边界与 per-task FS base](../superpowers/reports/2026-10-18-stage5-musl-m2-boundary.md) | historical | record |
| 2026-10-18 | [阶段 5 · musl M3：SSE/FPU 契约与静态 musl 基座](../superpowers/reports/2026-10-18-stage5-musl-m3-base.md) | historical | record |
| 2026-10-18 | [阶段 5 / M4：文件与 fd 生命周期（首切片）](../superpowers/reports/2026-10-18-stage5-musl-m4-file.md) | historical | record |
| 2026-10-18 | [阶段 5：原生 ABI 版本握手见证](../superpowers/reports/2026-10-18-stage5-native-abi-check.md) | historical | record |
| 2026-10-18 | [阶段 5：`PT_LOAD` 写段/BSS 私有装载与 W^X](../superpowers/reports/2026-10-18-stage5-ptload-wx.md) | historical | record |
| 2026-10-18 | [阶段 5：服务后 Task 16 的 QEMU 见证](../superpowers/reports/2026-10-18-stage5-task16-qemu.md) | historical | record |
| 2026-10-17 | [SPEC-133 / EXO-3J：原始 trace 进入 QEMU 验收](../superpowers/reports/2026-10-17-exo3j-raw-trace-validation-report.md) | historical | record |
| 2026-10-17 | [SPEC-135 / EXO-3K：共享页原始 trace 字节流](../superpowers/reports/2026-10-17-exo3k-shared-trace-bytes-report.md) | historical | record |
| 2026-10-17 | [SPEC-136 / EXO-3L：共享 trace 成为唯一记录通道](../superpowers/reports/2026-10-17-exo3l-shared-trace-only-report.md) | historical | record |
| 2026-10-17 | [SPEC-138 / EXO-3M：内核服务 witness 组装退役](../superpowers/reports/2026-10-17-exo3m-kernel-service-witness-retirement-report.md) | historical | record |
| 2026-10-17 | [Prima OS 内核原语对照评估](../superpowers/reports/2026-10-17-kernel-primitives-comparative-review.md) | historical | record |
| 2026-10-17 | [SPEC-134：S0-X2 逐操作覆盖报告（DOC-007 增量复核）](../superpowers/reports/2026-10-17-s0x2-coverage-increment-doc007.md) | historical | record |
| 2026-10-17 | [阶段 0–4 缺口复核包](../superpowers/reports/2026-10-17-stage0-4-gap-audit.md) | historical | record |
| 2026-10-17 | [SPEC-145：阶段 0 冻结基线复核与签署](../superpowers/reports/2026-10-17-stage0-frozen-re-review-spec145.md) | historical | record |
| 2026-10-17 | [SPEC-139：组织级阶段 0 审查发现项整改（9 项）](../superpowers/reports/2026-10-17-stage0-organizational-review-remediation.md) | historical | record |
| 2026-10-17 | [SPEC-144：SPEC-143 复核残修（3 项）](../superpowers/reports/2026-10-17-stage0-re-review-spec144.md) | historical | record |
| 2026-10-17 | [SPEC-140：阶段 0 对抗式复核发现项整改（12 项）](../superpowers/reports/2026-10-17-stage0-review-remediation-spec140.md) | historical | record |
| 2026-10-17 | [SPEC-141：阶段 0 第二轮组织级复核发现项整改（11 项）](../superpowers/reports/2026-10-17-stage0-review-remediation-spec141.md) | historical | record |
| 2026-10-17 | [SPEC-143：阶段 0 第三方组织级复核发现项整改（29 项）](../superpowers/reports/2026-10-17-stage0-review-remediation-spec143.md) | historical | record |
| 2026-10-17 | [SPEC-137：阶段 0 范畴外复核发现项整改](../superpowers/reports/2026-10-17-stage0-third-party-review-remediation.md) | historical | record |
| 2026-10-17 | [阶段 0 第三方组织级复核结论（未通过）](../superpowers/reports/2026-10-17-stage0-thirdparty-organizational-review-verdict.md) | historical | record |
| 2026-10-17 | [SPEC-146：阶段 1 退出条件复核与签署](../superpowers/reports/2026-10-17-stage1-exit-review-spec146.md) | historical | record |
| 2026-10-17 | [SPEC-150：阶段 1 补充复核与整改](../superpowers/reports/2026-10-17-stage1-review-remediation-spec150.md) | historical | record |
| 2026-10-17 | [SPEC-147：阶段 2 退出条件复核与签署](../superpowers/reports/2026-10-17-stage2-exit-review-spec147.md) | historical | record |
| 2026-10-17 | [SPEC-148：阶段 3 退出条件复核与签署](../superpowers/reports/2026-10-17-stage3-exit-review-spec148.md) | historical | record |
| 2026-10-17 | [SPEC-149：阶段 4 退出条件复核与签署](../superpowers/reports/2026-10-17-stage4-exit-review-spec149.md) | historical | record |
| 2026-10-17 | [SPEC-131：init 自检读取动态 Capability 句柄](../superpowers/reports/2026-10-17-stage4-init-dynamic-handles-report.md) | historical | record |
| 2026-10-17 | [SPEC-132：从 manifest 顺序确定 init 服务索引](../superpowers/reports/2026-10-17-stage4-manifest-index-report.md) | historical | record |
| 2026-10-16 | [SPEC-120 / EXO-2C：init 机器码迁移到 ramdisk 的 ring3 opaque ELF](../superpowers/reports/2026-10-16-exo2c-init-loader-report.md) | historical | record |
| 2026-10-16 | [SPEC-121 / EXO-2D：通用 entry ABI + 用户态 manifest](../superpowers/reports/2026-10-16-exo2d-manifest-boot-abi-report.md) | historical | record |
| 2026-10-16 | [SPEC-122 / EXO-3C：协议 tag 不再进入内核 witness](../superpowers/reports/2026-10-16-exo3c-protocol-tag-decoupling-report.md) | historical | record |
| 2026-10-16 | [SPEC-123 / EXO-3D：通用 trace 通道 + `runtime_hello_ready` 迁移](../superpowers/reports/2026-10-16-exo3d-generic-trace-runtime-hello-report.md) | historical | record |
| 2026-10-16 | [SPEC-124 / EXO-3E：`service_reply_ready` 迁移到通用 trace](../superpowers/reports/2026-10-16-exo3e-service-reply-trace-report.md) | historical | record |
| 2026-10-16 | [SPEC-125 / EXO-3F：`service_negotiated_ready` 迁移到通用 trace](../superpowers/reports/2026-10-16-exo3f-service-negotiated-trace-report.md) | historical | record |
| 2026-10-16 | [SPEC-126 / EXO-3G：`service_selected_ready` 迁移到通用 trace](../superpowers/reports/2026-10-16-exo3g-service-selected-trace-report.md) | historical | record |
| 2026-10-16 | [SPEC-127 / EXO-3H：`servicemgr_ready` 迁移到通用 trace](../superpowers/reports/2026-10-16-exo3h-servicemgr-trace-report.md) | historical | record |
| 2026-10-16 | [SPEC-128 / EXO-3I：原始 trace 调试通道](../superpowers/reports/2026-10-16-exo3i-raw-trace-debug-channel-report.md) | historical | record |
| 2026-10-16 | [SPEC-130：阶段 4 原生应用、最小权限与故障隔离收口](../superpowers/reports/2026-10-16-stage4-closure-report.md) | historical | record |
| 2026-10-16 | [SPEC-129：原生应用的消息控制与共享 Segment 数据路径](../superpowers/reports/2026-10-16-stage4-native-shared-segment-app-report.md) | historical | record |
| 2026-10-15 | [SPEC-115 / EXO-1：通用 boot image（ramdisk）装载](../superpowers/reports/2026-10-15-exo1-boot-image-report.md) | historical | record |
| 2026-10-15 | [SPEC-116 / EXO-2A：无服务名的映像目录](../superpowers/reports/2026-10-15-exo2a-name-free-service-directory-report.md) | historical | record |
| 2026-10-15 | [SPEC-117 / EXO-2B + EXO-4A：共享映像格式与设备可见撤销](../superpowers/reports/2026-10-15-exo2b-exo4a-report.md) | historical | record |
| 2026-10-15 | [SPEC-118 / EXO-3A：内核不再解释服务名](../superpowers/reports/2026-10-15-exo3a-kernel-name-decoupling-report.md) | historical | record |
| 2026-10-15 | [SPEC-119 / EXO-3B：witness 期望值移出内核](../superpowers/reports/2026-10-15-exo3b-witness-expectations-report.md) | historical | record |
| 2026-10-15 | [DOC-008 / EXO-5：机制基线再评估（审查记录）](../superpowers/reports/2026-10-15-exo5-mechanism-baseline-review.md) | historical | record |
| 2026-10-15 | [SPEC-113：设备 `IOPortRange` 对象与受控 I/O 端口路径（S4-D4 内核侧）](../superpowers/reports/2026-10-15-stage4-device-ioport-capability-report.md) | historical | record |
| 2026-10-15 | [SPEC-112：日志/存储服务持内核 MemorySegment 落数据（S4-D3 收口）](../superpowers/reports/2026-10-15-stage4-service-storage-segment-report.md) | historical | record |
| 2026-10-15 | [SPEC-114：第一个 ring3 用户态驱动（`prima-driver`，S4-D4 第二步）](../superpowers/reports/2026-10-15-stage4-user-driver-ioport-report.md) | historical | record |
| 2026-10-14 | [COSIR/POSIR 双人格扩展候选采纳审核](../superpowers/reports/2026-10-14-cosir-dual-personality-adoption-review.md) | historical | record |
| 2026-10-14 | [COSIR/POSIR 双人格底座差距分析](../superpowers/reports/2026-10-14-cosir-dual-personality-gap-analysis.md) | historical | record |
| 2026-10-14 | [双人格 Holder 模型 H0 评审报告](../superpowers/reports/2026-10-14-dual-personality-holder-model-h0-review.md) | historical | record |
| 2026-10-14 | [SPEC-107 报告：销毁路径 vspace 栈快照治本（滚动拆除取代栈上 VA 快照）](../superpowers/reports/2026-10-14-stage4-destroy-stack-snapshot-report.md) | historical | record |
| 2026-10-14 | [SPEC-111：Namespace 服务代理内核解析（S4-D3 收口）](../superpowers/reports/2026-10-14-stage4-namespace-service-proxy-report.md) | historical | record |
| 2026-10-14 | [SPEC-104（前置片）报告：对端 task id 的入口 ABI](../superpowers/reports/2026-10-14-stage4-peer-id-entry-report.md) | historical | record |
| 2026-10-14 | [SPEC-103 报告：ring3 服务管理器任务的引入（迁移第一片）](../superpowers/reports/2026-10-14-stage4-ring3-servicemgr-task-report.md) | historical | record |
| 2026-10-14 | [SPEC-109：单一服务映像段（代码段移交下沉到 ring3 服务管理器）](../superpowers/reports/2026-10-14-stage4-service-image-segment-report.md) | historical | record |
| 2026-10-14 | [SPEC-105 报告：ring3 服务管理器**表驱动创建端点**](../superpowers/reports/2026-10-14-stage4-servicemgr-endpoint-creation-report.md) | historical | record |
| 2026-10-14 | [SPEC-104（主体）报告：注册表/按名解析/路由转发迁入 ring3 servicemgr](../superpowers/reports/2026-10-14-stage4-servicemgr-migration-body-report.md) | historical | record |
| 2026-10-14 | [SPEC-108 报告：服务**栈段创建**下沉到 ring3 服务管理器](../superpowers/reports/2026-10-14-stage4-stack-segment-creation-sink-report.md) | historical | record |
| 2026-10-14 | [SPEC-110：有状态服务请求协议（三服务语义下沉）](../superpowers/reports/2026-10-14-stage4-stateful-service-protocol-report.md) | historical | record |
| 2026-10-14 | [SPEC-106 报告：S4-D3 三个基础服务（日志 / Namespace / 基础存储）接入 ring3 服务表](../superpowers/reports/2026-10-14-stage4-three-base-services-report.md) | historical | record |
| 2026-10-13 | [cosir 侧补能力派生树 `parent` 并建模 CDT（关 ISSUE-FORMAL-001）](../superpowers/reports/2026-10-13-cosir-cdt-parent-report.md) | historical | record |
| 2026-10-13 | [异常源销毁 `exc_source_destroy`（§12.6 补齐）](../superpowers/reports/2026-10-13-exc-source-destroy-report.md) | historical | record |
| 2026-10-13 | [IPC 携带 Capability 的位置变化审计（ISSUE-EXC-012）](../superpowers/reports/2026-10-13-ipc-capability-move-audit-report.md) | historical | record |
| 2026-10-13 | [形式化推进（参考 seL4）：Lean 证成能力派生树的森林性（无环）](../superpowers/reports/2026-10-13-lean-cdt-forest-report.md) | historical | record |
| 2026-10-13 | [形式化推进（参考 seL4）：Lean 模型的能力派生树（CDT）不变量与保持性证明](../superpowers/reports/2026-10-13-lean-cdt-invariant-report.md) | historical | record |
| 2026-10-13 | [阶段 0 / 内核 Audit 修复：bootstrap init Task 的创建事件（ISSUE-EXC-010）](../superpowers/reports/2026-10-13-stage0-bootstrap-taskcreated-report.md) | historical | record |
| 2026-10-13 | [SPEC-101 报告：字符串服务名与端点名的运行期指派（闭合 SPEC-095 §5.1）](../superpowers/reports/2026-10-13-stage4-string-service-names-report.md) | historical | record |
| 2026-10-13 | [Task Capability 审计与派生链（ISSUE-EXC-011）+ 审计存储扩容](../superpowers/reports/2026-10-13-task-create-capability-audit-report.md) | historical | record |
| 2026-10-12 | [阶段 0（语义基线）代码评审报告](../superpowers/reports/2026-10-12-stage0-code-review.md) | historical | record |
| 2026-10-12 | [SPEC-094 报告：`ALPHA` 端点独立栈段（闭合 SPEC-093 §5.1）](../superpowers/reports/2026-10-12-stage4-alpha-independent-stack-report.md) | historical | record |
| 2026-10-12 | [Capability 槽位区间分离（`ISSUE-CAP-002`）](../superpowers/reports/2026-10-12-stage4-cap-slot-separation-report.md) | historical | record |
| 2026-10-12 | [SPEC-095 报告：运行期服务注册表（闭合 SPEC-093 §5.2）](../superpowers/reports/2026-10-12-stage4-runtime-service-registry-report.md) | historical | record |
| 2026-10-11 | [SPEC-093 报告：独立第二服务端点（独立二进制映像 + 独立物理栈段）](../superpowers/reports/2026-10-11-stage4-independent-service-images-report.md) | historical | record |
| 2026-10-11 | [SPEC-089 报告：畸形句柄越界（阶段 4 缺陷修复，`ISSUE-CAP-001`）](../superpowers/reports/2026-10-11-stage4-malformed-handle-bounds-report.md) | historical | record |
| 2026-10-11 | [SPEC-092 报告：独立第二服务端点（init 按名路由到不同任务）](../superpowers/reports/2026-10-11-stage4-multi-endpoint-service-report.md) | historical | record |
| 2026-10-11 | [SPEC-090 报告：服务管理器（init 按名解析并路由，阶段 4 S4-D2 前置）](../superpowers/reports/2026-10-11-stage4-service-manager-report.md) | historical | record |
| 2026-10-11 | [SPEC-091 报告：逻辑 vspace 存储移出 `BootstrapState`（arena 化）](../superpowers/reports/2026-10-11-stage4-vspace-arena-report.md) | historical | record |
| 2026-10-10 | [SPEC-083 实现恢复报告：`audit(cap)` 在 master 上落地（§13.2）](../superpowers/reports/2026-10-10-stage3-audit-trace-restore-report.md) | historical | record |
| 2026-10-10 | [SPEC-087 报告：init ↔ 存活 ring3 客户端双向握手](../superpowers/reports/2026-10-10-stage4-init-client-handshake-report.md) | historical | record |
| 2026-10-10 | [SPEC-086 报告：阶段 4 期内的 mm/vspace 正确性与性能修复批次](../superpowers/reports/2026-10-10-stage4-mm-vspace-fixes-report.md) | historical | record |
| 2026-10-10 | [SPEC-085 报告：独立 ring3 原生客户端与 IPC Hello 握手](../superpowers/reports/2026-10-10-stage4-ring3-runtime-hello-report.md) | historical | record |
| 2026-10-10 | [SPEC-088 报告：服务端解析与协商（阶段 4 S4-D2 前置）](../superpowers/reports/2026-10-10-stage4-service-negotiation-report.md) | historical | record |

### 证据与复核 2026-09

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-09-25 | [切片 AI 报告：收口与 TCB 量化（SPEC-080）](../superpowers/reports/2026-09-25-framekernel-closure-report.md) | historical | record |
| 2026-09-25 | [切片 AH 报告：trap/syscall 入口回调反转 + IDT/GDT 下沉（SPEC-079）](../superpowers/reports/2026-09-25-framekernel-entry-inversion-report.md) | historical | record |
| 2026-09-25 | [切片 AG 报告：内核全局状态 safe 化（SPEC-078）](../superpowers/reports/2026-09-25-framekernel-global-state-report.md) | historical | record |
| 2026-09-25 | [切片 AF 报告：物理内存与页表 POD 收敛（SPEC-077）](../superpowers/reports/2026-09-25-framekernel-mm-pod-report.md) | historical | record |
| 2026-09-25 | [切片 AE 报告：framekernel 分层与 unsafe 收敛（SPEC-076）](../superpowers/reports/2026-09-25-framekernel-skeleton-report.md) | historical | record |
| 2026-09-25 | [切片 AL 报告：阶段 3 第三片 —— `audit(cap)` 审计查询（§13.2）](../superpowers/reports/2026-09-25-stage3-audit-trace-report.md) | historical | record |
| 2026-09-25 | [切片 AJ 报告：阶段 3 第一片 —— Namespace 路径操作（§11 全量）](../superpowers/reports/2026-09-25-stage3-namespace-report.md) | historical | record |
| 2026-09-25 | [切片 AK 报告：阶段 3 第二片 —— Timer（§10 全量）](../superpowers/reports/2026-09-25-stage3-timer-report.md) | historical | record |
| 2026-09-25 | [SPEC-084 报告：阶段 4 原生运行时 API 初始实现](../superpowers/reports/2026-09-25-stage4-runtime-api-prototype-report.md) | historical | record |
| 2026-09-24 | [切片 AD 报告：审计存储重构（SPEC-075）](../superpowers/reports/2026-09-24-stage2-audit-storage-refactor-report.md) | historical | record |
| 2026-09-24 | [切片 AB 报告：§12.10 `exc_resume` 用户化（`KernelActor` 代调）](../superpowers/reports/2026-09-24-stage2-exc-resume-report.md) | historical | record |
| 2026-09-24 | [切片 Y 报告：`TaskStatus::Faulted` 状态机与 §12.5 迁移入口（ISSUE-TASK-001）](../superpowers/reports/2026-09-24-stage2-faulted-state-machine-report.md) | historical | record |
| 2026-09-24 | [切片 AA 报告：§8.2 内核回收路径（`KernelActor`，无 `task_cap`）](../superpowers/reports/2026-09-24-stage2-kernel-reclaim-report.md) | historical | record |
| 2026-09-24 | [切片 AC 报告：内核回收判据收紧（SPEC-074）](../superpowers/reports/2026-09-24-stage2-reclaim-predicate-tightening-report.md) | historical | record |
| 2026-09-24 | [切片 Z 报告：调度路径的 `TaskStateChanged` 与审计容量（ISSUE-TASK-003）](../superpowers/reports/2026-09-24-stage2-scheduler-state-audit-report.md) | historical | record |
| 2026-09-24 | [切片 X 报告：自建内核 CR3 与镜像逐页映射（ISSUE-AUTH-001）](../superpowers/reports/2026-09-24-stage2-self-built-cr3-report.md) | historical | record |
| 2026-09-23 | [切片 W 报告：image Segment 的真实逐帧向量（ISSUE-FRAME-001）](../superpowers/reports/2026-09-23-stage2-image-frame-vector-report.md) | historical | record |
| 2026-09-17 | [切片 U 报告：平台段 Capability 按属主移交（ISSUE-AUTH-002 剩余项）](../superpowers/reports/2026-09-17-stage2-platform-cap-handover-report.md) | historical | record |
| 2026-09-17 | [切片 T 报告：Task create/yield/destroy 用户原语与单核调度](../superpowers/reports/2026-09-17-stage2-task-lifecycle-report.md) | historical | record |
| 2026-09-17 | [切片 V 报告：Task 自毁与延迟帧归还（ISSUE-TASK-002）](../superpowers/reports/2026-09-17-stage2-task-self-destroy-report.md) | historical | record |
| 2026-09-16 | [切片 P 报告：阶段 1 退出条件——帧唯一归属与初始 Authority 物化](../superpowers/reports/2026-09-16-stage1-closure-report.md) | historical | record |
| 2026-09-16 | [切片 R 报告：bring-up 13 区域迁移为真实 Segment 对象](../superpowers/reports/2026-09-16-stage2-bringup-segment-migration-report.md) | historical | record |
| 2026-09-16 | [切片 S 报告：IPC 用户化与两 ring3 任务共享 Segment](../superpowers/reports/2026-09-16-stage2-ipc-user-surface-report.md) | historical | record |
| 2026-09-16 | [切片 Q 报告：阶段 2 启动——句柄编码、Capability 生命周期、Segment 原语](../superpowers/reports/2026-09-16-stage2-opening-report.md) | historical | record |
| 2026-09-15 | [切片 P 报告：Linux trace 与有界差分（`cow-write-fault`）](../superpowers/reports/2026-09-15-linux-trace-compat-report.md) | historical | record |
| 2026-09-13 | [S0-X1 修复独立复核报告：SPEC-056 九项生命周期修复的对抗式再验证](../superpowers/reports/2026-09-13-s0x1-fix-reverification.md) | historical | record |
| 2026-09-13 | [S0-X1 独立规格审查报告：对象生命周期](../superpowers/reports/2026-09-13-s0x1-independent-lifecycle-review.md) | historical | record |
| 2026-09-13 | [S0-X2 逐操作覆盖报告（修订后复核）](../superpowers/reports/2026-09-13-s0x2-operation-coverage.md) | historical | record |
| 2026-09-13 | [SPEC-058 统一修订记录：对象生命周期 19 项 Open ISSUE](../superpowers/reports/2026-09-13-spec058-lifecycle-unification.md) | historical | record |

### 证据与复核 2026-08

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-08-17 | [Capability 派生 / 位置 / 溯源建模缺口备忘](../superpowers/reports/2026-08-17-capability-derivation-model-gap.md) | historical | record |
| 2026-08-16 | [Prima OS × Framekernel 差距分析报告](../superpowers/reports/2026-08-16-framekernel-gap-analysis.md) | historical | record |
| 2026-08-13 | [Task 6 Historical Artifact Consistency Report](../superpowers/reports/2026-08-13-task-6-historical-artifact-consistency.md) | historical | record |

## 兼容性

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-22 | [7-E 双 personality 动态链接冻结白名单（有界）](../superpowers/compat/2026-12-22-stage7-7e-dynamic-whitelist.md) | current | partial |
| 2026-12-18 | [Linux LibOS profile v1（有界冻结）](../superpowers/compat/stage6-linux-profile-v1.md) | current | contract |
| 2026-11-03 | [阶段 6 Gate 原生机器入口台账](../superpowers/compat/stage6-gate-native-abi.md) | current | proposed |
| — | [阶段 5 兼容状态台账与历史基线](../superpowers/compat/compat-state.md) | current | record |
| — | [阶段 5 符号 ↔ 系统调用追溯（musl 1.2.5 / echo）](../superpowers/compat/symbol-trace.md) | current | record |

## 台账

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-11-06 | [阶段 6 静态 ELF 白名单（D12 冻结）](../superpowers/compat/stage6-static-whitelist.md) | current | contract |

## 导航索引

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [Prima OS](../../README.md) | current | maintained |
| 2026-12-23 | [PrimaOS 文档中心](../README.md) | current | maintained |
| 2026-12-23 | [Plans 索引](../superpowers/plans/README.md) | current | maintained |
| 2026-12-23 | [Reports 索引](../superpowers/reports/README.md) | current | maintained |
| 2026-12-23 | [Specs 索引](../superpowers/specs/README.md) | current | maintained |
| 2026-12-21 | [兼容性台账索引](../superpowers/compat/README.md) | current | maintained |
| 2026-12-21 | [PrimaOS](../../llms.md) | current | maintained |
| 2026-12-04 | [按子系统检索](topics/README.md) | current | maintained |

## 写作模板

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-21 | [执行计划模板](templates/plan.md) | current | template |
| 2026-10-31 | [实现/验证/整改报告模板](templates/report.md) | current | template |
| 2026-10-24 | [决策记录模板](templates/decision.md) | current | template |
| 2026-10-24 | [设计/接口规格模板](templates/spec.md) | current | template |

## 协作规则

[返回分类导航](#分类导航)

| 日期 | 文档 | 生命周期 | 检索分类 |
|---|---|---|---|
| 2026-12-23 | [Repository Guidelines](../../AGENTS.md) | current | maintained |

## 已移除文档

恢复版本、原因和替代入口见 [生命周期台账](../lifecycle.json)。
用 `python3 scripts/docs.py inspect <旧路径>` 查询；已移除正文不参与全文搜索。

- `docs/superpowers/plans/2026-07-30-implementation-stage-tracker.md`：初建阶段跟踪的执行脚本；仍断言无代码、非 Git 和旧 Windows 路径。维护规则已由阶段跟踪与治理契约承接，不含运行证据。
- `docs/superpowers/plans/2026-07-30-cosir-primitive-fixes.md`：一次性早期修文步骤；Faulted/跨节点规则已发生后继修订，不能继续执行旧替换块。现行语义与签署材料保留。
- `docs/superpowers/plans/2026-10-23-documentation-restructure-plan.md`：已完成的文档搭建步骤，与维护手册重复；验收报告单独保留。
- `docs/superpowers/reports/2026-10-14-dual-personality-handoff.md`：明确声明非证据的会话交接快照；旧的下一阶段描述已失效，采纳审核与 H0 原始评审保留。
- `docs/architecture/primaos-architecture-qa.md`：重复的对话整理，含单文件存储、缺 stdin/exec 等过时实现摘要；无独立契约或实验效力。
- `docs/superpowers/specs/2026-10-11-baselib-stack-spec-v1.1.md`：外部 RuxOS 候选不再承担当前设计；SPEC-152 与正式 profile/裁决承接有界范围，未采纳 ABI/性能/排期和走查风险在清理报告保留，原文可按 Git/哈希恢复。
- `docs/superpowers/specs/2026-10-11-baselib-stack-walkthrough.md`：外部 RuxOS 候选不再承担当前设计；SPEC-152 与正式 profile/裁决承接有界范围，未采纳 ABI/性能/排期和走查风险在清理报告保留，原文可按 Git/哈希恢复。
- `docs/architecture/getting-started.md`：阅读顺序、角色最小上下文与交付入口合入文档中心；没有独立契约或运行证据。
- `docs/architecture/README.md`：重复目录导航；手册与模板入口已由文档中心及维护手册承接，所链接正文继续保留。
- `docs/superpowers/README.md`：重复工件类型/权威/追溯与维护说明；合并到文档中心、AI检索协议及维护手册，四类档案索引保留。
- `docs/superpowers/plans/2026-10-23-vfs-libos-foundation-plan.md`：五步一次性操作顺序已完整合入既有VFS设计；没有独立决定或实跑，原报告的失败和范围不变。
- `docs/superpowers/plans/2026-08-07-exc-resume-slice.md`：初建 host 状态机的一次性步骤，无独立实跑。九类测试目标、旧帧与授权缺陷、纠偏和后继入口并入异常恢复历史设计。
- `docs/superpowers/plans/2026-12-06-redoxfs-block-persistence.md`：真实盘五步执行顺序与后端主计划重复。将基线、接线顺序和验收边界并入主计划，原契约和实跑报告独立保留。
- `docs/superpowers/plans/2026-08-17-physmem-discovery.md`：S1-D3 的切片顺序、验收目标和作者自审已并入原设计的历史附录。没有单独运行记录。
- `docs/superpowers/plans/2026-08-17-page-gdt-idt-trap.md`：S1-D4 的切片顺序、验收目标和作者自审已并入原设计的历史附录。没有单独运行记录。