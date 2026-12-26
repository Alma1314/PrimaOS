---
id: topic-boot
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-26
---

# 启动、硬件与可信边界

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../authority/implementation-stages.md)

## 解决的问题与检索词

谁建立初始 Authority？init 如何获得 boot info？unsafe 应放在哪里？启动见证与帧守恒在哪里检查？

检索别名：bootstrap, framekernel, GDT, IDT, trap, CR3, EXO, TCB, SMP, LAPIC, IPI, AArch64, GICv2, TTBR0。

## 权威章节与阅读顺序

多架构重构的当前路径见[实现记录](../../superpowers/reports/2026-12-23-multiarch-refactor.md)。评审请参阅[设计提案](../../superpowers/specs/2026-12-23-multiarch-refactor.md)和[实施计划](../../superpowers/plans/2026-12-23-multiarch-refactor.md)。AArch64 现有范围以 [7-H 契约](../../superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)和[报告](../../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)为准。

原语规范§14、§18–20；白皮书§12；阶段1与 stage2/framekernel 证据。

先确认阶段跟踪与契约，再按下面链读取设计、计划和报告。历史工件中未开始/未实现的表述只属于其当时基线。

stage1 boot 设计/计划 → SPEC-146 退出复核 → SPEC-150/151 后续整改。Framekernel skeleton/entry inversion → closure；EXO-2D 是后续通用 manifest 与 boot ABI 证据。

设备测试平台、PCI/BAR、MMIO/IRQ/DMA 和驱动回收另读 [devices](devices.md)；启动成功与设备隔离、磁盘持久化分别取证。

单块系统盘（MBR 引导分区 + 0xDA RedoxFS 根分区）经 virtio-blk 独立启动与跨重启持久化见 [7-F 报告](../../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md)；内核仍从系统盘引导分区装载，未从 RedoxFS 目录树装载内核。

## 契约、计划与证据入口

- [用户态驱动补齐计划](../../superpowers/plans/2026-12-01-user-drivers-roadmap.md)：平台/PCI/MMIO/IRQ/DMA 与隔离→Virtio 传输→块设备、RedoxFS 和网络；显示输入与实机扩展另列。具体 profile 待冻结，不是设备验收证据。
- [COSIR 原语规范.md](../../authority/cosir-primitives.md)
- [2026-08-04-stage1-boot-slice-design.md](../../superpowers/specs/2026-08-04-stage1-boot-slice-design.md)
- [2026-08-04-stage1-boot-slice.md](../../superpowers/plans/2026-08-04-stage1-boot-slice.md)
- [2026-09-25-framekernel-skeleton-design.md](../../superpowers/specs/2026-09-25-framekernel-skeleton-design.md)
- [2026-09-25-framekernel-entry-inversion-design.md](../../superpowers/specs/2026-09-25-framekernel-entry-inversion-design.md)
- [2026-09-25-framekernel-closure-report.md](../../../archive/reports/2026-09-25-framekernel-closure-report.md)
- [2026-10-17-stage1-exit-review-spec146.md](../../../archive/reports/2026-10-17-stage1-exit-review-spec146.md)
- [2026-10-18-stage1-open-issues-spec151.md](../../../archive/reports/2026-10-18-stage1-open-issues-spec151.md)
- [2026-10-16-exo2d-manifest-boot-abi-report.md](../../../archive/reports/2026-10-16-exo2d-manifest-boot-abi-report.md)

OSTD 后继补强：[Asterinas 移植契约](../../superpowers/specs/2026-10-24-asterinas-reuse-design.md)与
[验证报告](../../../archive/reports/2026-10-24-asterinas-reuse-report.md)限定对齐工具、StaticCell IRQ-safe 锁与调度跳转；
来源与许可见 [来源与许可](../asterinas-provenance.md)。候选组件不等于已迁入。

## 源码定位

- [平台分派](../../../xtask/src/dispatch.rs)、[工作区检查](../../../scripts/check_workspaces.py)
- [x86_64 工作区](../../../arch/x86_64/Cargo.toml)、[AArch64 工作区](../../../arch/aarch64/Cargo.toml)
- [公共内核](../../../kernel/src/lib.rs)、[HAL](../../../hal/src/lib.rs)
- [入口](../../../arch/x86_64/entry/src/main.rs)、[探针装配](../../../arch/x86_64/probe/src/lib.rs)、[内核回调](../../../arch/x86_64/kernel/src/diagnostics.rs)
- [bootstrap.rs](../../../arch/x86_64/kernel/src/bootstrap.rs)
- [gdt.rs](../../../arch/x86_64/kernel/src/gdt.rs)
- [idt.rs](../../../arch/x86_64/kernel/src/idt.rs)
- [arch.rs](../../../arch/x86_64/ostd/src/arch.rs)
- [x86_64 帧布局](../../../arch/x86_64/abi/src/lib.rs)
- [entry.rs](../../../arch/x86_64/ostd/src/entry.rs)
- [lib.rs](../../../arch/x86_64/init/src/lib.rs)
- [lib.rs](../../../prima-abi/src/lib.rs)
- [image.rs](../../../xtask/src/image.rs)

- [align.rs](../../../arch/x86_64/ostd/src/align.rs)
- [sync.rs](../../../arch/x86_64/ostd/src/sync.rs)
- [lock.rs](../../../arch/x86_64/ostd/src/sync/lock.rs)

## 测试与观察入口

- [protocol.rs](../../../xtask/src/protocol.rs)
- [qemu.rs](../../../xtask/src/qemu.rs)
- [lint.rs](../../../xtask/src/lint.rs)

测试命令与证据分类见[开发手册](../development.md)和[证据规则](../evidence.md)。路径指向模块内联测试或探针入口，不保证所有分支都已覆盖。

## 限制与修改注意

arch/x86_64/kernel/src 必须零 unsafe，必要特权操作放在 prima-x86_64-ostd 并说明不变量。Authority 退出条件已接受的 image/vspace 细化分叉不等于完整§14 细化证明。BIOS 验收不能外推为 UEFI 执行已验收。

## POD 与借用缓冲后继

[Asterinas POD/恢复帧契约](../../superpowers/specs/2026-10-24-asterinas-pod-buffer-design.md)和
[本轮证据](../../../archive/reports/2026-10-24-asterinas-pod-buffer-report.md)覆盖
[pod.rs](../../../arch/x86_64/ostd/src/pod.rs) 的类型审计、TSS 布局及恢复缓冲的 checked slice / 临界区。
仍不提供完整用户内存权限验证或 fault-safe 拷贝；原始 VA 接口的契约边界保留。

## 启动信息的一次发布（OSTD 后继）

[契约](../../superpowers/specs/2026-10-24-asterinas-once-publication-design.md)与
[验证报告](../../../archive/reports/2026-10-24-asterinas-once-publication-report.md)限定 Once 的错误/unwind 重试、
IRQ-safe 初始化和析构，以及 user::KernelRootInfo 的根/镜像描述整体发布。
get 无等待；set 争用返回原值；递归初始化仍禁止。self_root_ready.published_once 来自重复构建与帧计数不变见证。
检索：Once、get_or_try_init、KernelRootInfo、published_once；实现见
[sync.rs](../../../arch/x86_64/ostd/src/sync.rs)、[user.rs](../../../arch/x86_64/kernel/src/user.rs)、
[trace 校验](../../../xtask/src/protocol.rs)。该机制未替换所有 boot 标志或证明 SMP。

## 阶段7工程底座后继

[Impossible OS 工程实践借鉴提案](../../superpowers/specs/2026-12-02-impossible-os-engineering-adoption.md)
建议沿 7-0/STAB 补齐失败现场和独立环境矩阵，保留既有 TCG 基线；KVM/UEFI 接线与诊断字段待各片冻结，
不把可选环境未执行计为通过，也不扩大 guest 调试权限。应用与桌面部分见提案对应章节。

[工件互斥](../../superpowers/specs/2026-11-06-stage7-artifact-exclusion.md)、
[CI分组契约](../../superpowers/specs/2026-11-06-stage7-ci-evidence.md)及
[本地验收身份报告](../../../archive/reports/2026-11-06-stage7-ci-evidence.md)限定宿主工具范围。
入口为[scripts/ci.py](../../../scripts/ci.py)，用法见[开发手册](../development.md#ci分组与验收身份)。
九轨退出、远端CI和性能基准以阶段跟踪器为准；这些工具不实现OS配额、SMP或透明恢复。

## SMP 与定向 IPI

先读 [S7-B.1 状态分区设计](../../superpowers/specs/2026-11-27-stage7-smp-state-partition.md)
与其 §5.1 活动 root 限制、§5.3 传输探针边界，再读
[AP 启动失败链](../../../archive/reports/2026-11-27-p5-2-ap-bringup.md)和
[P5-4-1 定向 IPI 报告](../../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md)。
实现入口为 [smp.rs](../../../arch/x86_64/kernel/src/smp.rs)、[ipi_probe.rs](../../../arch/x86_64/probe/src/ipi_probe.rs)
与 [IRQ 分派](../../../arch/x86_64/kernel/src/irq.rs)；验收命令为
`cargo run -p xtask --features ipi-probe -- test-ipi`。该命令只证明 CPL0 的定向往返与
有界缺确认处理，不证明 TLB shootdown、帧回收或运行期跨核唤醒。

2026-12-20 的 7-B 运行配置把非探针 `smp-runtime`（每 CPU GS/入口/队列/运行期 TLB）
接入正常启动与调度，并配套专用 `smp-stress` 并行 fork/exec/TLB 压测及 1/2/4 vCPU
曲线。契约见[7-B 非探针 SMP 运行契约](../../superpowers/specs/2026-12-20-stage7-7b-smp-runtime.md)，
实现、命令与曲线见[7-B 报告](../../superpowers/reports/2026-12-20-stage7-7b-smp-runtime.md)。
2026-12-26 起运行时要求队列归属检查 `owners=1`。压测驱动逐项验证 worker cookie 和邮箱。
中间页表帧延迟回收队列按 CPU 分区，根帧仍走 TLB 退休协议。
故障定位见[四核直投复现与 B2](../../superpowers/reports/2026-12-20-fuchsia-routes-smp.md)。
`--features smp-diagnostics -- test-smp-diagnostics` 专门核对每核进度、缺失与故障注入。
验收入口为 `cargo run -p xtask --features smp-runtime -- test-smp-runtime`、
`--features smp-stress -- test-smp-stress` 与 `bench-smp-runtime`；生产运行期镜像不
替代 `sched-percpu-probe`/`shootdown-probe` 的受控共享根反例矩阵，后者仍用于验证
共享根跨 CPU 失效顺序与负例。

## AArch64 单核机制验证（7-H）

[7-H 契约](../../superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md) 与
[实现报告](../../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)冻结 QEMU
`virt,gic-version=2` 单核（`cortex-a53`, 1 vCPU, 256M）上的 EL1/EL0 有界机制验证：
`arch/aarch64/ostd` 承担唯一硬件 `unsafe`（`_start`/EL2→EL1、向量表与现场保存恢复、
39 位 3 级页表/TTBR0/TLB、GICv2 PPI 30 定时器、PL011 与半主机退出），
`arch/aarch64/kernel` 为零 `unsafe` 机制库（帧位图、每任务页表、能力派生/子树撤销、
Segment 映射、确定性轮转/阻塞/定时器抢占、IPC、EL0 故障隔离），
`arch/aarch64/probe`/`entry` 为冻结 EL0 探针与镜像入口对象；`cosir/src/a64_compat.rs`
为独立宿主参考模型，`cargo xtask test-aarch64` 做 61 条规范观察逐行差分并要求两轮一致。
范围仅能力隔离/内存/调度/IPC，不含完整应用、动态链接、SMP/异构融合、设备/持久化、
配额/恢复或组织级独立复核；7-H 勾选保持 `[ ]`。源码定位：
[abi](../../../arch/aarch64/abi/src/lib.rs)、[ostd](../../../arch/aarch64/ostd/src/boot.rs)、
[kernel](../../../arch/aarch64/kernel/src/kernel.rs)、[probe](../../../arch/aarch64/probe/src/main.rs)、
[参考模型](../../../cosir/src/a64_compat.rs)、[xtask](../../../xtask/src/aarch64.rs)。
