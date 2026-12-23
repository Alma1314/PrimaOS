---
id: topic-memory
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-21
---

# 页帧、映射、TLB 与 COW

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../../Prima%20OS%20实现阶段.md)

## 解决的问题与检索词

抽象帧所有权与真实映射如何对应？权限变化和 TLB 刷新在哪里？匿名映射与 fork COW 各验证什么？

检索别名：MemorySegment, memseg, vspace, pagewalk, TLB, COW, mmap, mprotect, W^X。

## 权威章节与阅读顺序

原语规范§5.1–5.2、§7、W6/W7/W8、§12.8–12.9、§20.5。

先确认阶段跟踪与契约，再按下面链读取设计、计划和报告。历史工件中未开始/未实现的表述只属于其当时基线。

host memseg/pagewalk、COW、TLB 设计实验 → 阶段1/2 实际页表与帧管理 → M10 匿名内存保护 → M17b-2 COW 页表原语/故障接线 → M17b-4 W6。host 细化实验与内核 COW 执行不能合并为同一证据。2026-11-25 的 [Lean TLB 最小模型](../../superpowers/reports/2026-11-25-lean-tlb-refine.md)、[Memseg 双视图最小模型](../../superpowers/reports/2026-11-25-lean-memseg-refine.md)与 [Cow 组合最小模型](../../superpowers/reports/2026-11-25-lean-cow-refine.md)是参考语义，不替代对应宿主测试的 host 见证，也不构成四级页表、SMP 或 7-C 配额证据。

旧 MemorySegment 设计/计划明确由 2026-08-12 细化审查纠偏设计限定证据与术语；2026-08-13 历史工件一致性报告记录了这次校准。host W8 支持仅限 unmap 入口页 guard，不代表完整 W8 抽象投影。

S6-M2 的[大映像帧契约](../../superpowers/specs/2026-10-31-stage6-exec-frame-capacity.md)
与[失败/容量证据](../../superpowers/reports/2026-10-31-stage6-exec-frame-capacity.md)扩展
私有exec向量及全局预算，验证526页、失败回收与大映像再次exec；普通段仍≤149页，
不代表完整VFS、冻结busybox、Gate或LibOS运行。

## 契约、计划与证据入口

- [Theseus 架构借鉴评估](../../superpowers/specs/2026-12-20-theseus-architecture-adoption.md)：`MappedRegion` / `VSpaceRoot` / 锁层级的类型层候选（§3）；仍为提案，不替代现有页表、帧与 COW 契约。
- [SMP 状态分区与 STAB-1q 生命周期约束](../../superpowers/specs/2026-11-27-stage7-smp-state-partition.md#55-stab-1q运行期目标选择与退休槽独占)
- [STAB-1q 根快照、回收槽 ABA 与空闲换根整改](../../superpowers/reports/2026-12-03-stab1q-root-snapshot-lifetime.md)
- [COSIR 原语规范.md](../../../COSIR%20%E5%8E%9F%E8%AF%AD%E8%A7%84%E8%8C%83.md)
- [2026-08-12-memseg-pagewalk-refinement-design.md](../../superpowers/specs/2026-08-12-memseg-pagewalk-refinement-design.md)
- [2026-08-12-memseg-pagewalk-refinement-slice.md](../../superpowers/plans/2026-08-12-memseg-pagewalk-refinement-slice.md)
- [2026-08-14-cow-refinement-design.md](../../superpowers/specs/2026-08-14-cow-refinement-design.md)
- [2026-08-14-cow-refinement-slice.md](../../superpowers/plans/2026-08-14-cow-refinement-slice.md)
- [2026-08-15-tlb-refine-design.md](../../superpowers/specs/2026-08-15-tlb-refine-design.md)
- [2026-08-15-tlb-refine.md](../../superpowers/plans/2026-08-15-tlb-refine.md)
- [2026-10-21-stage5-m10-anon-memory-design.md](../../superpowers/specs/2026-10-21-stage5-m10-anon-memory-design.md)
- [2026-10-21-stage5-m10-anon-memory.md](../../superpowers/reports/2026-10-21-stage5-m10-anon-memory.md)
- [2026-10-23-stage5-m17b2-cow-primitives.md](../../superpowers/reports/2026-10-23-stage5-m17b2-cow-primitives.md)
- [2026-10-23-stage5-m17b4-fork-wait.md](../../superpowers/reports/2026-10-23-stage5-m17b4-fork-wait.md)

- [2026-08-12-refinement-audit-remediation-design.md](../../superpowers/specs/2026-08-12-refinement-audit-remediation-design.md)
- [2026-08-12-memseg-refinement-remediation.md](../../superpowers/plans/2026-08-12-memseg-refinement-remediation.md)
- [2026-08-13-task-6-historical-artifact-consistency.md](../../superpowers/reports/2026-08-13-task-6-historical-artifact-consistency.md)

对齐、StaticCell 锁与调度跳转的移植范围见[启动主题](boot.md#契约计划与证据入口)。

## 源码定位

- [frames.rs](../../../arch/x86_64/kernel/src/frames.rs)
- [tlb.rs](../../../arch/x86_64/kernel/src/tlb.rs)
- [mem.rs](../../../arch/x86_64/kernel/src/mem.rs)
- [vspace.rs](../../../arch/x86_64/kernel/src/vspace.rs)
- [cow.rs](../../../arch/x86_64/kernel/src/cow.rs)
- [mm.rs](../../../arch/x86_64/ostd/src/mm.rs)
- [memseg_refine.rs](../../../cosir/src/memseg_refine.rs)
- [pagewalk.rs](../../../cosir/src/pagewalk.rs)
- [tlb_refine.rs](../../../cosir/src/tlb_refine.rs)
- [Tlb.lean](../../../lean/Formal/Tlb.lean)
- [Memseg.lean](../../../lean/Formal/Memseg.lean)
- [Cow.lean](../../../lean/Formal/Cow.lean)
- [cow_refine.rs](../../../cosir/src/cow_refine.rs)
- [prima_syscall.c](../../../libos/linux/c/prima_syscall.c)

- [align.rs](../../../arch/x86_64/ostd/src/align.rs)
- [sync.rs](../../../arch/x86_64/ostd/src/sync.rs)
- [lock.rs](../../../arch/x86_64/ostd/src/sync/lock.rs)

## 测试与观察入口

- [memseg_refine_tests.rs](../../../cosir/src/memseg_refine_tests.rs)
- [pagewalk_tests.rs](../../../cosir/src/pagewalk_tests.rs)
- [tlb_refine_tests.rs](../../../cosir/src/tlb_refine_tests.rs)
- [Tlb.lean（Checks）](../../../lean/Checks/Tlb.lean)
- [Memseg.lean（Checks）](../../../lean/Checks/Memseg.lean)
- [Cow.lean（Checks）](../../../lean/Checks/Cow.lean)
- [cow_refine_tests.rs](../../../cosir/src/cow_refine_tests.rs)
- [stage5_mem.c](../../../libos/linux/c/stage5_mem.c)
- [stage5_proc.c](../../../libos/linux/c/stage5_proc.c)

测试命令与证据分类见[开发手册](../development.md)和[证据规则](../evidence.md)。路径指向模块内联测试或探针入口，不保证所有分支都已覆盖。

## 限制与修改注意

匿名 mmap 是受限 arena，不能宣称文件映射/MAP_SHARED 等已实现。M17 COW 原工作路径与 fork 续执行后继的范围须分别读取下方报告。涉及帧池/映射容量的改动要保留 ENOSPC、清零、失败回滚与回收见证。

## POD 与借用缓冲后继

恢复缓冲的 checked slice 与临界区见[启动主题](boot.md#pod-与借用缓冲后继)。检查用户地址时仍须单独确认页权限、映射寿命和故障处理。

## 启动信息的一次发布（OSTD 后继）

读取根描述时先检查发布顺序，再核对映射与帧归属。 Once 接口、实现与验证边界见[启动信息的一次发布](boot.md#启动信息的一次发布ostd-后继)。

## fork / 等待写回整改后继

[工作契约](../../superpowers/specs/2026-10-24-fork-continuation-design.md)与
[实际验证](../../superpowers/reports/2026-10-24-fork-continuation-report.md)接续 M17b 的续执行失败链：
clone_root_cow 的构造/写保护/同步刷新顺序，分配失败回收、NX 保留、wait_status_bytes 的四字节边界、
跨页/COW 输出以及 musl 子进程退出。`cargo xtask test-process [W6|W7|W7b|W8]` 使用原双轮验收。
没有新增抽象原语、SMP、fd close 隔离或子任务完整 VFS 授权；历史失败不删除。

## S6-M1 输出与复制的内核前置

[M1 协议](../../superpowers/specs/2026-10-29-stage6-m1-protocol.md)与
[真实页表事务证据](../../superpowers/reports/2026-10-30-stage6-user-copy-transactions.md)给出
显式 root 读入、完整页权限预检和全部 COW 帧先预留/失败归还的路径。
`PreparedUserWrite` 不能跨调度或映射变更保存；原生输出、IPC 接收和 wait 写回共用该路径。
内存原语不承担 Gate 请求授权/Task 代次检查，G1–G3 与服务接线仍待完成。
测试见 [vspace.rs](../../../arch/x86_64/kernel/src/vspace.rs) 与
[W9 跨页 COW 探针](../../../libos/linux/c/stage5_sigaction.c)。

## DG-3 现有资源配额后继

分别核对映射页、共享物理帧和页表帧，尤其注意释放请求与实际归还之间的延迟。 契约、整改顺序与 7-C 验证范围见[资源主题](resources.md#契约与执行入口)。

7-H 的 AArch64 机制验证以独立每任务 3 级页表、用户权限位与真实 EL0 故障隔离验证 Segment 创建/映射/解除/销毁，见[7-H 契约](../../superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)与[报告](../../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)；不含 COW/共享内存/文件映射或配额。
