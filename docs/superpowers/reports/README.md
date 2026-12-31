---
id: reports-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-31
---

# Reports 索引

[日历服务和跨核计时](2026-12-27-calendar-service.md)

[物理时间 v2 实施与回归](2026-12-27-physical-time-v2.md)

[文档中心](../../README.md) · [主题地图](../../architecture/topics/README.md) · [规格](../specs/README.md) · [计划](../plans/README.md) · [兼容台账](../compat/README.md)

| 查阅范围 | 页内跳转 |
|---|---|
| 阶段导航 | [阶段 5](#阶段-5) · [阶段 7](#阶段-7进行中) · [阶段 7.1](#阶段-71) · [阶段 6](#阶段-6有界技术退出复核通过) · [阶段 4](#阶段-4) · [阶段 3](#阶段-3) |
|  | [阶段 2 / Framekernel](#阶段-2--framekernel) · [阶段 1](#阶段-1) · [阶段 0 / 模型](#阶段-0--模型) |
| 专题与复核 | [按问题进入](#按问题进入) · [DG-5 WAL 形式化与监督](#dg-5-wal-形式化与监督) · [RedoxFS 全面替换](#redoxfs-全面替换) · [近期阅读链](#近期阅读链) · [OSTD / 跨项目代码复用](#ostd--跨项目代码复用) |
|  | [跨阶段 / 文档体系](#跨阶段--文档体系) · [跨阶段 / 双人格](#跨阶段--双人格) · [跨阶段 / 架构评估](#跨阶段--架构评估) · [跨阶段 / 兼容性](#跨阶段--兼容性) · [跨阶段 / 文档治理](#跨阶段--文档治理) |
|  | [跨阶段 / 其他](#跨阶段--其他) |
| 按批次定位 | [12-22 7-H AArch64 机制](#2026-12-22-7-h-aarch64-机制验证) · [12-22 7-F 设备与持久化](#2026-12-22-7-f-设备与持久化) · [12-20 Fuchsia 借鉴 A 与 B2](#2026-12-20-fuchsia-借鉴-a-与-b2) · [12-20 7-B](#2026-12-20-7-b) · [12-20 7-D](#2026-12-20-7-d) · [12-20 7-C](#2026-12-20-7-c) · [12-19 7-A](#2026-12-19-7-a) |
|  | [12-18 阶段签署](#2026-12-18-阶段签署) · [12-18 恢复](#2026-12-18-恢复) · [12-06 后端替换](#2026-12-06-后端替换) · [12-05 并行批次](#2026-12-05-并行批次) |

本页按主题导航，不复制各报告的测试计数或“待完成”快照。**当前状态只查[阶段跟踪](../../authority/implementation-stages.md)**；报告按其版本、失败、后继关系和未覆盖项解释，新日期不自动取代旧结论。历史 P2/P3/Windows/SMP 逐片报告应连读至后继，不将中间待办当作当前状态。

## 按问题进入

| 问题 | 阅读入口 |
|---|---|
| 多架构工作区与共享内核 | [实现、回归和保留差异](2026-12-23-multiarch-refactor.md) |
| 所有权、配额、审计与撤销 | [资源生命周期](../../architecture/topics/resources.md)：契约、首片、后继与合并口径 |
| WAL、请求去重、查询与监督 | [组件恢复](../../architecture/topics/recovery.md)：host、会话重连与进程重启边界 |
| PCI、DMA、驱动与存储 I/O | [设备与驱动](../../architecture/topics/devices.md)：平台冻结、解析模型与机器证据边界 |
| 文档清理与导航维护 | [2026-11-27 合并压缩](../../../archive/reports/2026-11-27-documentation-consolidation.md) → [2026-12-04 索引与主题整理](2026-12-04-documentation-routing-cleanup.md) → [计划合并与模板清理](2026-12-20-documentation-consolidation.md) → [正文复核与恢复清单](2026-12-21-documentation-body-review.md) → [早期计划合并](2026-12-31-documentation-cleanup.md) |

## 2026-12-22 7-H AArch64 机制验证

- [7-H AArch64 单核机制验证：EL1/EL0 能力、内存、抢占调度、IPC 与有界 COMPAT-TEST](2026-12-22-stage7-7h-aarch64-mechanisms.md)

## 2026-12-22 7-E

- [7-E 双 personality 有界动态链接：ELF 解释器、共享库绑定、TLS、白名单与正反例](2026-12-22-7e-dynamic-linking-completion.md)，含 12-26 绑定失败重试与动态应用跨管理器重启

## 2026-12-22 7-F 设备与持久化

- [7-F：IOMMU DMA 域、virtio-net 与系统盘启动/持久化](2026-12-22-stage7-7f-devices-iommu-persistence.md)，含 12-26 迟到完成、复位与显式关闭

## 2026-12-20 Fuchsia 借鉴 A 与 B2

- [双人格静态授权、四核超时和任务自毁同步](2026-12-20-fuchsia-routes-smp.md)

## 2026-12-20 7-B

- [7-B 非探针 SMP 运行镜像：2/4 vCPU、队列与帧归属、运行期 TLB 和扩展曲线](2026-12-20-stage7-7b-smp-runtime.md)

## 2026-12-20 7-D

- [7-D 选择性撤销收口：死会话槽回收机证、重启规则与 Incarnation 模型](2026-12-20-7d-revocation-completion.md)

## 2026-12-20 7-C

- [7-C 配额与复测：每核计费、节流恢复及来宾磁盘与网络耗尽](2026-12-20-7c-quota-completion.md)

## 2026-12-19 7-A

- [7-A 双 personality 并存：真实白名单、单侧故障与额度耗尽隔离（含 12-26 运行时复核与连续进展）](2026-12-19-7a-dual-personality-isolation-whitelist.md)

## 2026-12-18 阶段签署

- [阶段 6 出口签署（SPEC-153）](2026-12-18-stage6-exit-signoff.md)

## 2026-12-18 恢复

- [DG-5 恢复路径 Segment 孤儿回收与配额/审计对账（宿主/QEMU）](2026-12-18-dg5-recovery-quota-reclaim.md)
- [DG-5 Store 恢复批冻结崩溃点故障注入与结果查询出口（host/QEMU）](2026-12-18-dg5-crash-points-qemu.md)
- [阶段 7 子轨 7-G（透明恢复与监督）退出就绪评估与 12-26 动态应用、设备恢复矩阵](2026-12-18-stage7-g-exit-readiness.md)
- [DG-5 监督者放弃重启时的 Store 段根释放与段移交失败注入（QEMU）](2026-12-18-dg5-supervisor-release-qemu.md)
- [DG-5-4c 管理器重启后的服务重建、稳定名字再授权与客户端重连（QEMU）](2026-12-18-dg5-manager-recovery-qemu.md)
- [DG-5-4b-2 + 4c 管理器重启后 Store 段根保留与再派生（QEMU）](2026-12-18-dg5-supervisor-store-restart-qemu.md)
- [DG-5-4b-2 Store 持久段所有权迁移到监督者（QEMU）](2026-12-18-dg5-supervisor-store-qemu.md)
- [DG-5-4d 监督者崩溃注入与显式降级（QEMU）](2026-12-18-dg5-supervisor-crash-qemu.md)
- [DG-5-4c 管理器重启注入与预算耗尽（QEMU）](2026-12-18-dg5-supervisor-restart-qemu.md)
- [DG-5-4b-1 监督者管理器死亡检测（QEMU）](2026-12-18-dg5-supervisor-death-detection-qemu.md)
- [DG-5-4b-1 外部监督任务启动接线（QEMU）](2026-12-18-dg5-supervisor-boot-wiring-qemu.md)
- [DG-5-4e Store 进程重启、持久段重开与客户端重连（QEMU）](2026-12-18-dg5-store-restart-qemu.md)

## DG-5 WAL 形式化与监督

从[初始模型扩展](2026-12-05-lean-wal-recovery.md)进入。按研究问题选择波次，数字链接指向完整证明报告。监督预算另见[监督者重启模型](2026-12-09-lean-supervisor-restart.md)。

| 问题 | 波次（按依赖演进顺序） |
|---|---|
| 双 bank、请求键、结算与槽布局 | [3](2026-12-08-lean-wal-wave3.md) · [4](2026-12-08-lean-wal-wave4.md) · [5](2026-12-08-lean-wal-wave5.md) · [6](2026-12-08-lean-wal-wave6.md) · [7](2026-12-09-lean-wal-wave7.md) |
| 尾部损坏、段头尺寸纠偏、CRC32C 与编码 | [8](2026-12-09-lean-wal-wave8.md) · [9](2026-12-09-lean-wal-wave9.md) · [10](2026-12-10-lean-wal-wave10.md) · [11](2026-12-10-lean-wal-wave11.md) |
| 追加、扫描、审计修复与尾部拒绝 | [12](2026-12-10-lean-wal-wave12.md) · [13](2026-12-10-lean-wal-wave13.md) · [14](2026-12-10-lean-wal-wave14.md) · [15](2026-12-10-lean-wal-wave15.md) · [16](2026-12-10-lean-wal-wave16.md) |
| 连续追加、规范状态与拒绝路径 | [17](2026-12-11-lean-wal-wave17.md) · [18](2026-12-15-lean-wal-wave18.md) · [19](2026-12-15-lean-wal-wave19.md) · [20](2026-12-15-lean-wal-wave20.md) · [21](2026-12-15-lean-wal-wave21.md) · [22](2026-12-15-lean-wal-wave22.md) |
| 格式化、后缀保留、代次与容量 | [23](2026-12-15-lean-wal-wave23.md) · [24](2026-12-15-lean-wal-wave24.md) · [25](2026-12-15-lean-wal-wave25.md) · [26](2026-12-15-lean-wal-wave26.md) · [27](2026-12-15-lean-wal-wave27.md) |
| 容量受限的格式化、重开与撕裂尾 | [28](2026-12-15-lean-wal-wave28.md) · [29](2026-12-15-lean-wal-wave29.md) · [30](2026-12-15-lean-wal-wave30.md) · [31](2026-12-15-lean-wal-wave31.md) · [32](2026-12-15-lean-wal-wave32.md) |
| 尾部稳定性、代次发布、请求表重建与解码 | [33](2026-12-15-lean-wal-wave33.md) · [34](2026-12-15-lean-wal-wave34.md) · [35](2026-12-15-lean-wal-wave35.md) · [36](2026-12-17-lean-wal-wave36.md) · [37](2026-12-17-lean-wal-wave37.md) |
| 请求、确认、压实和双 bank 切换 | [38](2026-12-17-lean-wal-wave38.md) · [39](2026-12-17-lean-wal-wave39.md) · [40](2026-12-17-lean-wal-wave40.md) · [41](2026-12-17-lean-wal-wave41.md) · [42](2026-12-17-lean-wal-wave42.md) |
| 短缓冲、整段解码与单遍错误优先级 | [43](2026-12-17-lean-wal-wave43.md) · [44](2026-12-17-lean-wal-wave44.md) · [45](2026-12-17-lean-wal-wave45.md) |

## 2026-12-06 后端替换

[FS-R3 / DRV-4 真实盘持久化与跨启动](2026-12-06-redoxfs-block-persistence.md)

- [默认 Store/Linux 切换 RedoxFS 与 PVFS 删除](2026-12-06-redoxfs-default-replacement.md)

## 2026-12-05 并行批次

| 日期 | 报告 |
|---|---|
| 2026-12-05 | [阶段7并行团队批次集成与验收](2026-12-05-stage7-parallel-batch.md) |
| 2026-12-05 | [DG-3 磁盘/网络 I/O 配额 host 模型](2026-12-05-dg3-io-quota-host-model.md) |
| 2026-12-05 | [DG-3 网络服务配额](2026-12-05-dg3-network-quota-service.md) |
| 2026-12-05 | [DG-3 块 I/O 适配](2026-12-05-dg3-block-quota-adapter.md) |
| 2026-12-05 | [DG-3 域槽回收复用](2026-12-05-dg3-domain-slot-reuse.md) |
| 2026-12-05 | [DG-3 网络默认退出语义](2026-12-05-dg3-network-default-exit.md) |
| 2026-12-05 | [DG-4 后端接口与 NodeId 宽化](2026-12-05-dg4-backend-host-report.md) |
| 2026-12-05 | [DG-4 PVFS 适配](2026-12-05-dg4-pvfs-backend-host.md) |
| 2026-12-05 | [DG-4 块形状适配](2026-12-05-dg4-block-backend-host.md) |
| 2026-12-05 | [DG-4 lookup/truncate 与槽范围](2026-12-05-dg4-backend-ops-host.md) |
| 2026-12-05 | [DG-5 WAL 确认与段切换](2026-12-05-dg5-wal-ack-crash-window.md) |
| 2026-12-05 | [DG-5 Store WAL 接线与重连续发](2026-12-05-dg5-store-wal-wiring.md) |
| 2026-12-05 | [7-G 监督者状态机 host 片](2026-12-05-dg5-supervisor-restart-host.md) |
| 2026-12-05 | [7-G 执行器与内核启动证据](2026-12-05-dg5-supervisor-boot-wiring.md) |
| 2026-12-05 | [DRV-3 只读/故障/超时/复位矩阵](2026-12-05-drv3-matrix.md) |
| 2026-12-05 | [DRV-3 IRQ/多请求](2026-12-05-drv3-matrix-irq-multi.md) |
| 2026-12-05 | [G6 1 vCPU 采集包装](2026-12-05-g6-baseline-harness.md) |
| 2026-12-05 | [G6 冒烟诊断](2026-12-05-g6-baseline-resume-smoke.md) |
| 2026-12-05 | [DG-5 WAL Lean 模型扩展](2026-12-05-lean-wal-recovery.md) |

## RedoxFS 全面替换

[稳定版核心与镜像工具](2026-12-05-redoxfs-stable-backend.md) →
[全面替换计划](../plans/2026-12-05-redoxfs-full-replacement.md)。当前状态查阶段跟踪。

## 近期阅读链

| 日期 | 报告/链入口 |
|---|---|
| 2026-12-05 | [DRV-3b virtio-blk 写、flush 与越界状态](2026-12-05-drv3b-virtio-blk-write-flush.md) |
| 2026-12-05 | [DRV-3a virtio-blk 只读扇区见证](2026-12-05-drv3a-virtio-blk-read.md) |
| 2026-12-05 | [DG-5 恢复请求去重的最小 Lean 模型](2026-12-05-lean-recovery-dedup.md) |
| 2026-12-05 | [DG-3 配额计数的最小 Lean 模型（双域/多域）](2026-12-05-lean-quota-model.md) |
| 2026-12-05 | [G6 基准归档聚合工具与五类本机试点](2026-12-05-g6-aggregation-pilot.md) |
| 2026-12-05 | [DG-7-3c 设备可读描述符与混合方向链](2026-12-05-dg7-virtqueue-mixed.md) |
| 2026-12-05 | [DG-7-3b virtio 描述符链与整链完成校验](2026-12-05-dg7-virtqueue-chain.md) |
| 2026-12-05 | [DG-7-5a 设备拆除、旧授权失效与重新绑定](2026-12-05-dg7-rebind.md) |
| 2026-12-05 | [DG-7-4a virtio 复位、重新协商与旧完成拒绝](2026-12-05-dg7-virtio-reset.md) |
| 2026-12-05 | [DG-7-3a virtio 队列校验与背压](2026-12-05-dg7-virtqueue.md) |
| 2026-12-05 | [DG-7-2d IRQ 风暴预算与观测](2026-12-05-dg7-irq-budget.md) |
| 2026-12-05 | [DG-7-2c virtio-rng 队列见证](2026-12-05-dg7-virtio-rng.md) |
| 2026-12-05 | [DG-7-2b DMA 缓冲登记](2026-12-05-dg7-dma-register.md) |
| 2026-12-05 | [DG-7-1c-d 设备窗口创建授权](2026-12-05-dg7-device-authority.md) |
| 2026-12-05 | [DG-7-1c-b MMIO 受限映射、撤销与生命周期](2026-12-05-dg7-mmio-map.md) |
| 2026-12-05 | [DG-7-1c-a 设备范围判别与 MMIO 窗口能力](2026-12-05-dg7-mmio-capability.md) |
| 2026-12-05 | [DG-7-1b-3 真实 QEMU BAR 资源登记与窗口归属](2026-12-05-dg7-pci-registry-qemu.md) |
| 2026-12-05 | [DG-7-1b-2 真实 QEMU 授权 PCI 枚举](2026-12-05-dg7-pci-qemu-enum.md) |
| 2026-12-04 | [DG-7-1b-1 授权 PCI 端口配置、枚举与资源登记（host 片）](2026-12-04-dg7-pci-port-host.md) |
| 2026-12-04 | [DG-5-4b-3d 管理器受管组接入（G1-d，opt-in）](2026-12-04-dg5-group-manager.md) |
| 2026-12-04 | [DG-5-4b-3c 受管服务组内核能力与 syscall（G1-c）](2026-12-04-dg5-group-kernel.md) |
| 2026-12-04 | [阶段 7 实现审查：恢复准入、WAL 身份与 PCI 失败清理](2026-12-04-stage7-implementation-review.md) |
| 2026-12-04 | [文档索引去重与跨层主题补齐](2026-12-04-documentation-routing-cleanup.md) |
| 2026-12-04 | [DG-5-4b-3b 受管服务组 host 模型（G1-b）](2026-12-04-dg5-group-model.md) |
| 2026-12-04 | [DG-5-2d-3e QUERY 线协议与机器探针](2026-12-04-dg5-query-probe.md) |
| 2026-12-04 | [DG-5-2d-2e 恢复会话去重的首份机器证据](2026-12-04-dg5-recovery-probe.md) |
| 2026-12-04 | [DG-5-2d-2d 恢复会话 opt-in 接入批量数据面](2026-12-04-dg5-optin-drain.md) |
| 2026-12-04 | [DG-5-2d-2c 服务 WAL 句柄与客户端确认消息](2026-12-04-dg5-service-wal-handle.md) |
| 2026-12-04 | [DG-7-1a PCI 配置空间与 BAR 中立解析（host 模型）](2026-12-04-dg7-pci-parser.md) |
| 2026-12-04 | [DG-5-2d-3d WAL 段压实（host 片）](2026-12-04-dg5-compaction.md) |
| 2026-12-04 | [DG-5-2d-3c 确认水位与请求表项回收（host 片）](2026-12-04-dg5-ack-retention.md) |
| 2026-12-04 | [DG-4-2b RedoxFS Disk 适配的 Prima Storage 见证（host 片）](2026-12-04-dg4-redoxfs-adapter.md) |
| 2026-12-04 | [DG-5-2d-2b Store 段扩容与 WAL 初始化](2026-12-04-dg5-store-wal-init.md) |
| 2026-12-04 | [DG-5-2d-3b-1 非发布挂载与序号水位（host 片）](2026-12-04-dg5-attach-watermark.md) |
| 2026-12-04 | [DG-5-2c-2 段头实例代次发布（host 片）](2026-12-04-dg5-wal-header-epoch.md) |
| 2026-12-04 | [DG-5-2d-3a 客户端查询决策（host 片）](2026-12-04-dg5-client-query.md) |
| 2026-12-04 | [DG-5-3a 副作用对账首规则（host 片）](2026-12-04-dg5-reconcile.md) |
| 2026-12-04 | [DG-5-4a 监督者重启预算状态机（host 片）](2026-12-04-dg5-restart-budget.md) |
| 2026-12-04 | [DG-5-2d-1 bulk v2 批恢复包装（host 片）](2026-12-04-dg5-batch-recovery.md) |
| 2026-12-04 | [DG-5-2c 请求表重建与去重（host 片）](2026-12-04-dg5-request-table.md) |
| 2026-12-04 | [DG-5-2b WAL 追加写入器（host 片）](2026-12-04-dg5-wal-writer.md) |
| 2026-12-04 | [codex/dg3-remaining-quotas 合并与 DG-3 口径复核](2026-12-04-codex-dg3-merge.md) |
| 2026-12-04 | [DG-5-2a WAL 段/记录编解码与损坏处理（host 片）](2026-12-04-dg5-wal-codec.md) |
| 2026-12-04 | [DG-3 会话/OFD、页表帧与审计准入后继](2026-12-04-dg3-remaining-quotas.md) |
| 2026-12-04 | [DG-3-2 会话/OFD 按内核能力空间配额](2026-12-04-dg3-session-ofd.md) |
| 2026-12-04 | [DG-3-3 页表帧按 VSpace 根归属与每域上限](2026-12-04-dg3-page-table-frames.md) |
| 2026-12-04 | [DG-4-1 文件对象身份与实例代次（FS-R1 host 片）](2026-12-04-dg4-file-object-identity.md) |
| 2026-12-03 | [DG-3-1 审计域预算与内核保留（方案 A 首片）](2026-12-03-dg3-audit-domain-budget.md) |
| 2026-12-03 | [DG-2 完整撤销的完成点、结算与重启重新授权](2026-12-03-dg2-complete-revocation.md) |
| 2026-12-03 | [DG-1 统一时间基座、TLB 期限与注入模型](2026-12-03-dg1-time-base.md) |
| 2026-12-03 | [DG-0 消除 COW↔State 锁序反转](2026-12-03-dg0-lock-order.md) |
| 2026-12-03 | [STAB-2 收口：已知机器失败的修复与完整回归输入](2026-12-03-stab2-closeout.md) |
| 2026-12-03 | [STAB-4f 按能力空间的共享 Segment 物理帧配额](2026-12-03-stab4f-segment-frames.md) |
| 2026-12-03 | [STAB-4e 按能力空间的 IPC 队列配额](2026-12-03-stab4e-ipc-queue-quota.md) |
| 2026-12-03 | [STAB-1q 根快照、回收槽 ABA 与空闲换根整改](2026-12-03-stab1q-root-snapshot-lifetime.md) |
| 2026-12-03 | [STAB-4d 按能力空间的映射页配额](2026-12-03-stab4d-mapped-pages.md) |
| 2026-12-03 | [STAB-4c guest 内 Task 域配额、隔离与线程退出后恢复](2026-12-03-stab4c-guest-task-quota.md) |
| 2026-12-03 | [STAB-4b guest 内 Capability 域配额、隔离与恢复](2026-12-03-stab4b-guest-cap-quota.md) |
| 2026-12-03 | [STAB-4a 按能力空间的 Task/Capability 准入与耗尽隔离](2026-12-03-stab4-space-quota.md) |
| 2026-12-03 | [STAB-3 容器内退休 Capability 的统一映照与释放原子性](2026-12-03-stab3-retired-container-token.md) |
| 2026-12-03 | [STAB-1p 叶替换与目标集之间的并发激活](2026-12-03-stab1p-replace-order.md) |
| 2026-12-03 | [STAB-1o 阻塞在内核等待的成员与组退出](2026-12-03-stab1o-blocked-member-exit.md) |
| 2026-12-03 | [STAB-1n 终止位对发布与唤醒的门控](2026-12-03-stab1n-termination-gate.md) |
| 2026-12-03 | [STAB-1m 退休根在 CPU 仍持有时的滞留负例](2026-12-03-stab1m-retired-root-hold.md) |
| 2026-12-03 | [STAB-1l 跨任务输出 COW 的远程失效](2026-12-03-stab1l-output-cow-shootdown.md) |
| 2026-12-02 | [STAB-1k 内核长路径成员的屏障超时与 EAGAIN 重试](2026-12-02-stab1k-quiesce-timeout-eagain.md) |
| 2026-12-02 | [STAB-1j 跨 CPU 进程组成员的退出与停核](2026-12-02-stab1j-cross-cpu-group-exit.md) |
| 2026-12-02 | [STAB-1i 进程组退出的终止标志与停核屏障](2026-12-02-stab1i-termination-quiesce.md) |
| 2026-12-02 | [STAB-1h 停核 CS 门控负例与内核来源重试](2026-12-02-stab1h-cs-gate-negative.md) |
| 2026-12-02 | [STAB-1g CS 感知的远程停核](2026-12-02-stab1g-cs-aware-stop.md) |
| 2026-12-02 | [STAB-1f 跨 CPU 根 PML4 延迟回收](2026-12-02-stab1f-root-retirement.md) |
| 2026-12-02 | [STAB-1e 卸载期间的根激活窗口闭合](2026-12-02-stab1e-activation-window.md) |
| 2026-12-02 | [STAB-1d 受控共享 root 的真实路径 shootdown 矩阵](2026-12-02-stab1d-shared-root-matrix.md) |
| 2026-12-02 | [STAB-1c fork/exec/exit 与用户输出路径接入 TLB shootdown](2026-12-02-stab1c-fork-exec-exit.md) |
| 2026-12-02 | [STAB-1b 真实映射与 COW 路径接入 TLB shootdown](2026-12-02-stab1b-shootdown-integration.md) |
| 2026-12-02 | [STAB-1a TLB shootdown 协议基础设施与每 CPU 根快照](2026-12-02-stab1a-tlb-protocol.md) |
| 2026-12-02 | [STAB-2 抢占探针收尾等待自旋标记落盘](2026-12-02-stab2-preempt-marker-settle.md) |
| 2026-12-01 | [STAB-2 N1 信号丢唤醒与已交付数据取消语义](2026-12-01-stab2-n1-signal-wakeup.md) |
| 2026-12-01 | [STAB-2 exec 后二次 fork 缺页根因与并发 exec 段回收修复](2026-12-01-stab2-exec-refork-reclaim.md) |
| 2026-12-01 | [P5-4-2 有界单页 TLB shootdown 协议探针](2026-12-01-p5-4-2-tlb-shootdown.md) |
| 2026-12-01 | [FS-R0 RedoxFS 前置验证、no_std 导入修补与迁移边界](2026-12-01-redoxfs-preflight.md) |
| 2026-11-28 | [P5-4-1 AP LAPIC 窗口与有界定向 IPI 往返](../../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md) |
| 2026-11-28 | [P5-3b-6 程序级 fork/exec 与后置丢唤醒矩阵](../../../archive/reports/2026-11-28-p5-3b6-program-fork-exec-post-wakeup.md) |
| 2026-11-28 | [P5-3b-5 Gate 创建路径放置与反向丢唤醒矩阵](../../../archive/reports/2026-11-28-p5-3b5-gate-placement-reverse-wakeup.md) |
| 2026-11-28 | [P5-3b-4 held-launch 放置、双核 exec 与丢唤醒矩阵](../../../archive/reports/2026-11-28-p5-3b4-launch-exec-lost-wakeup.md) |
| 2026-11-28 | [P5-3b-3 每 CPU 队列、创建时放置与真实双核负载](../../../archive/reports/2026-11-28-p5-3b3-queue-placement.md) |
| 2026-11-28 | [P5-3b-2 CPL3 入口、快路径与恢复跳板每 CPU 分区](../../../archive/reports/2026-11-28-p5-3b2-user-fastpath-percpu.md) |
| 2026-11-27 | [文档整理、合并与压缩](../../../archive/reports/2026-11-27-documentation-consolidation.md) |
| 2026-11-27 | [P5-3b-1 CPL0 每 CPU 入口现场探针](../../../archive/reports/2026-11-27-p5-3b1-entry-percpu.md) |
| 2026-11-27 | [Lean 审计对象身份修复](../../../archive/reports/2026-11-27-lean-audit-object-identity.md) |
| 2026-11-27 | [Lean 连续撤销证明补强](../../../archive/reports/2026-11-27-lean-revoke-composition.md) |
| 2026-11-27 | [失效候选提案清理与 Git 恢复](../../../archive/reports/2026-11-27-proposal-cleanup.md) |
| 2026-11-27 | [架构规划修订与异构 ISA 复核记录](../../../archive/reports/2026-11-27-architecture-isa-re-review.md)；后继：[融合内核方案](../specs/2026-11-24-heterogeneous-isa-hybrid-execution-design.md) |
| 2026-11-11 | [LibOS数据通路共享批量首片](../../../archive/reports/2026-11-10-libos-data-path.md) |
| 2026-11-16 | [P2a代理会话与受限根视图](../../../archive/reports/2026-11-16-stage7-proxy-session.md) |
| 2026-11-17 | [P2b-0/P2b-1 Store批量数据面](../../../archive/reports/2026-11-17-p2b-store-batch-ops.md) |
| 2026-11-17 | [P2b-2 Linux前端切换](../../../archive/reports/2026-11-17-p2b-linux-frontend.md) |
| 2026-11-17 | [P2b-3 fork/exec/exit生命周期](../../../archive/reports/2026-11-17-p2b-fork-exit.md) |
| 2026-11-18 | [P2b-4 镜像接线与两 ABI 场景](../../../archive/reports/2026-11-18-p2b-proxy-wiring.md) |
| 2026-11-18 | [P2b-5 代理路径正反例矩阵](../../../archive/reports/2026-11-18-p2b-proxy-matrix.md) |
| 2026-11-18 | [P2b-6 P2b 收口](../../../archive/reports/2026-11-18-p2b-closeout.md) |
| 2026-11-18 | [P3-0 异步批量契约与状态机](../../../archive/reports/2026-11-18-p3-async-state-machine.md) |
| 2026-11-18 | [P3-1 Store v2 会话](../../../archive/reports/2026-11-18-p3-store-v2.md) |
| 2026-11-19 | [P3-2 前端 v2 接线](../../../archive/reports/2026-11-19-p3-frontend-v2.md) |
| 2026-11-24 | [P3-2 C 数据面 v2 与 fork 反例修复](../../../archive/reports/2026-11-24-p3-frontend-v2-data-plane.md) |
| 2026-11-24 | [P3-2 C 适配层数据面锁拆分](../../../archive/reports/2026-11-24-p3-adapter-lock-split.md) |
| 2026-11-25 | [P3-2 C 适配层控制面锁拆分](../../../archive/reports/2026-11-25-p3-adapter-control-lock.md) |
| 2026-11-25 | [P3-3 v2 正反例矩阵](../../../archive/reports/2026-11-25-p3-async-matrix.md) |
| 2026-11-25 | [P3 收口证据包](../../../archive/reports/2026-11-25-p3-closeout.md) |
| 2026-11-26 | [P4-0 Gate/IPC 分段测量基线](../../../archive/reports/2026-11-26-p4-baseline.md) |
| 2026-11-26 | [P4-1 Gate 递送/恢复分段确认](../../../archive/reports/2026-11-26-p4-segmentation.md) |
| 2026-11-26 | [P4-2a G5 细分采样探针](../../../archive/reports/2026-11-26-p4-segmentation-probe.md) |
| 2026-11-26 | [P4 收口证据包](../../../archive/reports/2026-11-26-p4-closeout.md) |
| 2026-11-26 | [WIN-M1 PE/ABI 宿主模型](../../../archive/reports/2026-11-26-windows-m1-pe-model.md) |
| 2026-11-26 | [WIN-M2 前置平铺装载模型](../../../archive/reports/2026-11-26-windows-m2-preflight.md) |
| 2026-11-26 | [WIN-M2 ring3 原型](../../../archive/reports/2026-11-26-windows-m2-ring3.md) |
| 2026-11-27 | [WIN-M2 真实 DLL 导出与发布失败清理](../../../archive/reports/2026-11-27-windows-m2-real-dll.md) |
| 2026-11-27 | [WIN-M3 部分交付](../../../archive/reports/2026-11-27-windows-m3-loader-runtime.md) |
| 2026-11-27 | [Windows LibOS 计划审计](../../../archive/reports/2026-11-27-windows-plan-audit.md) |
| 2026-11-27 | [P5-3a 每 CPU GDT/TSS 与共享 IDT](../../../archive/reports/2026-11-27-p5-3a-percpu-gdt-tss.md) |
| 2026-11-27 | [GS-1 `syscall` 路径 `swapgs` 与每任务用户 GS](../../../archive/reports/2026-11-27-p5-gs1-syscall-swapgs.md) |
| 2026-11-27 | [GS-2 陷阱 `swapgs` 与 NMI/IST](../../../archive/reports/2026-11-27-p5-gs2-trap-swapgs-nmi.md) |
| 2026-11-27 | [GS-3 每 CPU GS 区与经 `%gs` 的 CPU 索引](../../../archive/reports/2026-11-27-p5-gs3-percpu-gs-area.md) |
| 2026-11-27 | [P5-2 AP 启动原型](../../../archive/reports/2026-11-27-p5-2-ap-bringup.md) |
| 2026-11-27 | [P5-1 ACPI/MADT 解析与只读探测](../../../archive/reports/2026-11-27-p5-1-acpi-madt-host.md) |
| 2026-11-27 | [P5-0 SMP 状态所有权设计](../../../archive/reports/2026-11-27-p5-0-state-partition.md) |
| 2026-10-25 | [阶段0–5缺口后继](../../../archive/reports/2026-10-25-stage0-5-gap-followup.md) |

本目录保存**实现报告与审查/复核证据**：记录实际命令、结果、计数、反例和证据边界。历史报告保留其写作时的结论，后续复核可能改变适用范围。

> 本索引按阶段/主题分组，文件日期用于历史定位。新增文档同步更新本页和相关主题路由，再运行 `python3 scripts/docs.py build` / `check`。统一入口见[文档中心](../../README.md)。

## OSTD / 跨项目代码复用

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-asterinas-once-publication-report.md](../../../archive/reports/2026-10-24-asterinas-once-publication-report.md) | Asterinas 参考续篇：一次初始化与启动发布验证 |
| 2026-10-24 | [2026-10-24-asterinas-pod-buffer-report.md](../../../archive/reports/2026-10-24-asterinas-pod-buffer-report.md) | Asterinas 参考续篇：POD 与恢复帧缓冲边界 |
| 2026-10-24 | [2026-10-24-asterinas-reuse-report.md](../../../archive/reports/2026-10-24-asterinas-reuse-report.md) | Asterinas 复用与 OSTD 临界区验证 |

## 跨阶段 / 文档体系

阶段0–6本轮后继：[跨阶段实现审查与整改](../../../archive/reports/2026-11-06-stage0-6-review-remediation.md)，线程共享能力、旧代次容器清理、IPC/Task事务预算及Linux信号/向量I/O边界；实际验证与限制见报告。

文档维护：[日志附件内嵌整理](../../../archive/reports/2026-10-31-documentation-log-inline.md)，131个日志／命令输出附件的关键证据迁入13份原报告，完整旧附件保留Git恢复路径；不新增OS验证或改变阶段结论。

源码细化：[生产 Rust 句柄方法→Lean](../../../archive/reports/2026-10-31-rust-handle-source-refinement.md)，Charon/Aeneas 自动提取、生成物新鲜度、5 条一般定理与真实 Rust mutation；范围限构造/后继值，翻译器为可信边界。 主分支整合复核见该报告末节。

形式化后继：[有限能力槽表组合证明](../../../archive/reports/2026-10-31-kernel-handle-table-proof.md)，10 条一般 Lean 定理、整表任意序列无复活、真实 Rust 三槽六步回归；不宣称 Rust 源码细化证明。

2026-11-25 形式化后继：[Lean TLB 缓存最小参考模型](../../../archive/reports/2026-11-25-lean-tlb-refine.md)，`Formal.Tlb` 的 31 条定理通过固定版本 `lake build`、公理仅 `propext`/`Quot.sound`；抽象页表与守卫边界、7-B/7-H 不勾选、无源码细化均见正文。

2026-11-25 形式化后继：[Lean Memseg 双视图与帧归属最小模型](../../../archive/reports/2026-11-25-lean-memseg-refine.md)，`Formal.Memseg` 的 29 条定理通过固定版本 `lake build`、公理仅 `propext`/`Quot.sound`；四级树、多页原子与 `StillMapped` 枚举的抽象边界见正文。

2026-11-25 形式化后继：[Lean Cow 组合最小模型](../../../archive/reports/2026-11-25-lean-cow-refine.md)，`Formal.Cow` 的 25 条定理通过固定版本 `lake build`、公理仅 `propext`；COW 建立/写故障/私有化/调度/销毁覆盖，capability、异常源与 TLB 失效为抽象边界。

2026-11-25 形式化后继：[Lean Revoke 撤销域最小模型](../../../archive/reports/2026-11-25-lean-revoke.md)，`Formal.Revoke` 的 25 条定理通过固定版本 `lake build`、4 条无公理其余仅 `propext`/`Quot.sound`；子树判定为可执行有界 `Bool` 遍历（`WellFormed` 下完备），Bootstrap 子树失效、HeldBy 删除与非 HeldBy 保留为抽象边界。

2026-11-25 形式化后继：[Lean cap_drop 最小模型](../../../archive/reports/2026-11-25-lean-drop.md)，`Formal.Drop` 的 10 条定理通过可执行 `#eval` 锚与固定版本 `lake build`，公理仅 `propext`/`Quot.sound`；单位置删除、不传播与 structural 守卫覆盖，订阅终止与审计事件为边界。

2026-11-25 形式化后继：[Lean Move 位置迁移与 W3 唯一位置最小模型](../../../archive/reports/2026-11-25-lean-move.md)，`Formal.Move` 的 15 条定理通过可执行 `#eval` 锚与固定版本 `lake build`，7 条无公理其余仅 `propext`；转移表、原子更新、从/到与直投 `MsgId` 记录、删除与跨节点不移动覆盖，W4 容器双向一致与审计事件为边界。

2026-11-25 形式化后继：[Lean W4 容器/位置双向一致最小模型](../../../archive/reports/2026-11-25-lean-container.md)，`Formal.Container` 的 18 条定理通过可执行 `#eval` 锚与固定版本 `lake build`，1 条无公理其余仅 `propext`/`Quot.sound`；HeldBy/InMessage/InNamespace 双向一致与四个耦合更新的 W3+W4 保持覆盖，列表级重复/路径唯一、生命周期与审计事件为边界。
2026-11-25 形式化后继：[Lean §12.4/W15 订阅生命周期最小模型](../../../archive/reports/2026-11-25-lean-subscription.md)，`Formal.Subscription` 的 39 条定理通过固定版本 `lake build`，2 条无公理其余仅 `propext`/`Quot.sound`；关系步骤与可执行函数桥接覆盖订阅表、usable 见证、subscribe/unsubscribe、失去最后授权 Cap 的原子终止与源销毁，lastness 检查器、活性与审计事件为边界。
2026-11-25 形式化后继：[Lean §13.1/W13 审计日志核心最小模型](../../../archive/reports/2026-11-25-lean-audit.md)，`Formal.Audit` 的 19 条定理通过固定版本 `lake build`，2 条无公理其余仅 `propext`；信封、追加式日志、严格递增 ID、位置历史、created_at、Task 状态与对象创建事件覆盖，载荷完整性与 audit 查询为边界。
2026-11-25 形式化后继：[Lean §13.2 audit 查询最小模型](../../../archive/reports/2026-11-25-lean-audit-query.md)，`Formal.AuditQuery` 的 20 条定理通过固定版本 `lake build`，仅 `propext`/`Quot.sound`；父链成员健全/长度上界、`WellFormed` 下燃料完备性、InvalidCap/NotHeld、结果字段与已销毁目标覆盖，完整载荷为边界。

阶段 1～5 的当前后继整改：[VFS 内容别名与 musl 检查护栏](../../../archive/reports/2026-10-31-stage1-5-regression-remediation.md)，保留历史签署及其限制。

独立审查：[实现质量独立审查](../../../archive/reports/2026-10-27-implementation-quality-review.md)，host 全门禁实测（1018 测试、lint、TCB 6.42%、docs check）、R1 双轮启动通过，并复现 musl 审计的 locale 依赖缺陷；不改阶段签署。

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-27 | [2026-10-27-implementation-quality-review.md](../../../archive/reports/2026-10-27-implementation-quality-review.md) | 实现质量独立审查：门禁可复现性与结构负债（公开缺陷：musl 审计 locale 依赖） |
| 2026-10-24 | [2026-10-24-documentation-lifecycle-report.md](../../../archive/reports/2026-10-24-documentation-lifecycle-report.md) | 文档生命周期治理与过时材料清理 |
| 2026-10-23 | [2026-10-23-documentation-restructure-report.md](../../../archive/reports/2026-10-23-documentation-restructure-report.md) | 文档体系重构与验收报告 |

## 阶段 5

**出口签署（2026-10-27）**：[阶段 5 出口签署 SPEC-152](../../../archive/reports/2026-10-27-stage5-exit-signoff.md)，冻结有界 profile v2、确认 D1–D10 处置、按阶段 5 范围关闭 BLK-003；签署复跑与两处夹具修复记录在该报告，历史失败保留。

POSIX std最新续做：[文件I/O与接收归账](../../../archive/reports/2026-10-27-posix-std-file-io-report.md)，单次36组72/72轮、workspace1020、lint与三模式Clippy通过；初始69/70失败保留，底层支持仍有界。

本批增量：[启动、栈保护、退出与 Rust 工作目标](../../../archive/reports/2026-10-25-stage5-gap-closure-report.md)。

本轮进程后继：[fork 续执行与进程边界整改记录](../../../archive/reports/2026-10-24-fork-continuation-report.md)。

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-musl-port-boundary-report.md](../../../archive/reports/2026-10-24-musl-port-boundary-report.md) | musl 移植补强：调用边界与 fd/stdio 验证 |
| 2026-10-23 | [2026-10-23-vfs-libos-foundation-report.md](../../../archive/reports/2026-10-23-vfs-libos-foundation-report.md) | VFS / LibOS 基础重构验证报告 |
| 2026-10-22 | [2026-10-22-stage5-m11-file-mutation.md](../../../archive/reports/2026-10-22-stage5-m11-file-mutation.md) | 阶段 5 M11：文件树变更（`mkdir`/`rmdir`/`unlink`） |
| 2026-10-22 | [2026-10-22-stage5-m12-c-startup.md](../../../archive/reports/2026-10-22-stage5-m12-c-startup.md) | 阶段 5 M12：C 启动栈与退出清理（envp/auxv、自动关闭 fd） |
| 2026-10-22 | [2026-10-22-stage5-m13a-vfs-links.md](../../../archive/reports/2026-10-22-stage5-m13a-vfs-links.md) | 阶段 5 M13a：符号链接/readlink/rename/fchdir、内容区压实 |
| 2026-10-22 | [2026-10-22-stage5-m13b-permissions-stdio.md](../../../archive/reports/2026-10-22-stage5-m13b-permissions-stdio.md) | 阶段 5 M13b：节点 mode、chmod/fchmod/umask、readv 与 stdio 文件 API |
| 2026-10-23 | [2026-10-23-stage5-m19-loopback-udp.md](../../../archive/reports/2026-10-23-stage5-m19-loopback-udp.md) | 阶段 5 M19：用户态 loopback IPv4/UDP、socket/端口/数据报 |
| 2026-10-23 | [2026-10-23-stage5-m14-tty-input.md](../../../archive/reports/2026-10-23-stage5-m14-tty-input.md) | 阶段 5 M14：fd 0 tty 输入、canonical/raw、termios 子集 |
| 2026-10-23 | [2026-10-23-stage5-m15a-waitobject.md](../../../archive/reports/2026-10-23-stage5-m15a-waitobject.md) | 阶段 5 M15a-1：WaitObject 创建/观察/信号/立即等待/销毁 |
| 2026-10-23 | [2026-10-23-stage5-m15a2-waitobject-blocking.md](../../../archive/reports/2026-10-23-stage5-m15a2-waitobject-blocking.md) | 阶段 5 M15a-2：BlockedWait/唤醒/超时/结果注入 |
| 2026-10-23 | [2026-10-23-stage5-m15b1-process-metadata.md](../../../archive/reports/2026-10-23-stage5-m15b1-process-metadata.md) | 阶段 5 M15b-1：Process/Thread 元数据 |
| 2026-10-23 | [2026-10-23-stage5-m15b2a-thread-create.md](../../../archive/reports/2026-10-23-stage5-m15b2a-thread-create.md) | 阶段 5 M15b-2a：共享能力空间的 thread_create（QEMU 容量阻塞） |
| 2026-10-23 | [2026-10-23-stage5-thread-capacity-investigation.md](../../../archive/reports/2026-10-23-stage5-thread-capacity-investigation.md) | ISSUE-THREAD-CAPACITY-001 调查：扩容破坏 task_ready 见证 |
| 2026-10-23 | [2026-10-23-stage5-m15b2b-thread-slots.md](../../../archive/reports/2026-10-23-stage5-m15b2b-thread-slots.md) | 阶段 5 M15b-2b：线程槽位回收、W2 端到端唤醒 |
| 2026-10-23 | [2026-10-23-stage5-m16a-futex.md](../../../archive/reports/2026-10-23-stage5-m16a-futex.md) | 阶段 5 M16a：futex WAIT/WAKE（用户态表 + WaitObject） |
| 2026-10-23 | [2026-10-23-stage5-m16b1-clone-basis.md](../../../archive/reports/2026-10-23-stage5-m16b1-clone-basis.md) | 阶段 5 M16b-1：clone/线程退出内核基础与 musl clone.s 阻塞 |
| 2026-10-23 | [2026-10-23-stage5-m16b2-musl-clone.md](../../../archive/reports/2026-10-23-stage5-m16b2-musl-clone.md) | 阶段 5 M16b-2：musl clone.s 补丁、pthread_create 成功、join 唤醒待解 |
| 2026-10-23 | [2026-10-23-stage5-m16b3-pthread-join.md](../../../archive/reports/2026-10-23-stage5-m16b3-pthread-join.md) | 阶段 5 M16b-3：clear_child_tid、pthread create/join、共享内存可见性 |
| 2026-10-23 | [2026-10-23-stage5-m17b1-wait4-model.md](../../../archive/reports/2026-10-23-stage5-m17b1-wait4-model.md) | 阶段 5 M17b-1：wait4 状态机模型（阻塞/唤醒/回收/ECHILD） |
| 2026-10-23 | [2026-10-23-stage5-m17b2-cow-primitives.md](../../../archive/reports/2026-10-23-stage5-m17b2-cow-primitives.md) | 阶段 5 M17b-2a：COW 页表克隆/写故障原语 |
| 2026-10-23 | [2026-10-23-stage5-m17b2-cow-fork.md](../../../archive/reports/2026-10-23-stage5-m17b2-cow-fork.md) | 阶段 5 M17b-2b：general COW、fork syscall、W6 部分通过 |
| 2026-10-23 | [2026-10-23-stage5-m17b3-zombie-wait.md](../../../archive/reports/2026-10-23-stage5-m17b3-zombie-wait.md) | 阶段 5 M17b-3：fork 僵尸保留、唤醒回收（W6 未接入） |
| 2026-10-23 | [2026-10-23-stage5-m17b4-fork-wait.md](../../../archive/reports/2026-10-23-stage5-m17b4-fork-wait.md) | 阶段 5 M17b-4：fork/wait 打通（W6 双轮） |
| 2026-10-23 | [2026-10-23-stage5-m17c1-elf-plan.md](../../../archive/reports/2026-10-23-stage5-m17c1-elf-plan.md) | 阶段 5 M17c-1：静态 ELF 解析与初始栈（host） |
| 2026-10-23 | [2026-10-23-stage5-m18a-signal-kill.md](../../../archive/reports/2026-10-23-stage5-m18a-signal-kill.md) | 阶段 5 M18a：kill 默认终止与 wait4 信号状态（W8） |
| 2026-10-23 | [2026-10-23-stage5-m18b-sigaction.md](../../../archive/reports/2026-10-23-stage5-m18b-sigaction.md) | 阶段 5 M18b：sigaction/handler/sigreturn（W9） |
| 2026-10-23 | [2026-10-23-stage5-m17c3-exec.md](../../../archive/reports/2026-10-23-stage5-m17c3-exec.md) | 阶段 5 M17c-3：exec_replace（W7） |
| 2026-10-23 | [2026-10-23-stage5-m17c4-execve-vfs.md](../../../archive/reports/2026-10-23-stage5-m17c4-execve-vfs.md) | 阶段 5 M17c-4：VFS 镜像 exec（W7b） |
| 2026-10-23 | [2026-10-23-stage5-m20-compat-final.md](../../../archive/reports/2026-10-23-stage5-m20-compat-final.md) | 阶段 5 M20：兼容矩阵定稿 |
| 2026-10-23 | [2026-10-23-stage5-m21-exit-review.md](../../../archive/reports/2026-10-23-stage5-m21-exit-review.md) | 阶段 5 M21：出口评审（未签署） |
| 2026-10-21 | [2026-10-21-stage5-m10-anon-memory.md](../../../archive/reports/2026-10-21-stage5-m10-anon-memory.md) | 阶段 5 M10：匿名内存与保护（`mmap`/`munmap`/`mprotect` + 内核 `memseg_protect`） |
| 2026-10-21 | [2026-10-21-stage5-m9-metadata-cwd.md](../../../archive/reports/2026-10-21-stage5-m9-metadata-cwd.md) | 阶段 5 M9：`statx` 元数据、`chdir`/`getcwd` 与 sbase `cat`/`ls` |
| 2026-10-20 | [2026-10-20-stage5-m8-user-vfs.md](../../../archive/reports/2026-10-20-stage5-m8-user-vfs.md) | 阶段 5 M8：用户态 VFS/rootfs、通用 fd 与多级路径 |
| 2026-10-19 | [2026-10-19-stage5-m7-fd-table.md](../../../archive/reports/2026-10-19-stage5-m7-fd-table.md) | 阶段 5 M7：完整本地 fd 表、`dup` 与 `getpid` |
| 2026-10-19 | [2026-10-19-stage5-m6-time.md](../../../archive/reports/2026-10-19-stage5-m6-time.md) | 阶段 5 M6：POSIX 时间首切片（clock_gettime / nanosleep） |
| 2026-10-19 | [2026-10-19-stage5-m5-sbase-echo.md](../../../archive/reports/2026-10-19-stage5-m5-sbase-echo.md) | 阶段 5 · M5 首切片：sbase `echo` E1–E6 |
| 2026-10-18 | [2026-10-18-stage5-task16-qemu.md](../../../archive/reports/2026-10-18-stage5-task16-qemu.md) | 阶段 5：服务后 Task 16 的 QEMU 见证 |
| 2026-10-18 | [2026-10-18-stage5-ptload-wx.md](../../../archive/reports/2026-10-18-stage5-ptload-wx.md) | 阶段 5：`PT_LOAD` 写段/BSS 私有装载与 W^X |
| 2026-10-18 | [2026-10-18-stage5-native-abi-check.md](../../../archive/reports/2026-10-18-stage5-native-abi-check.md) | 阶段 5：原生 ABI 版本握手见证 |
| 2026-10-18 | [2026-10-18-stage5-musl-m4-file.md](../../../archive/reports/2026-10-18-stage5-musl-m4-file.md) | 阶段 5 / M4：文件与 fd 生命周期（首切片） |
| 2026-10-18 | [2026-10-18-stage5-musl-m3-base.md](../../../archive/reports/2026-10-18-stage5-musl-m3-base.md) | 阶段 5 · musl M3：SSE/FPU 契约与静态 musl 基座 |
| 2026-10-18 | [2026-10-18-stage5-musl-m2-boundary.md](../../../archive/reports/2026-10-18-stage5-musl-m2-boundary.md) | 阶段 5 · musl M2：C 系统边界与 per-task FS base |
| 2026-10-18 | [2026-10-18-stage5-musl-m0-inventory.md](../../../archive/reports/2026-10-18-stage5-musl-m0-inventory.md) | 阶段 5：musl M0 依赖盘点 |
| 2026-10-18 | [2026-10-18-stage5-main-return-status.md](../../../archive/reports/2026-10-18-stage5-main-return-status.md) | 阶段 5：同源 C `main` 返回码见证 |
| 2026-10-18 | [2026-10-18-stage5-kickoff.md](../../../archive/reports/2026-10-18-stage5-kickoff.md) | 阶段 5 启动：首个新 Task 容量与 profile 草案 |
| 2026-10-18 | [2026-10-18-stage5-entry-analysis.md](../../../archive/reports/2026-10-18-stage5-entry-analysis.md) | 阶段 5 准入分析：POSIX 源码兼容 |
| 2026-10-18 | [2026-10-18-stage5-capacity-watermarks.md](../../../archive/reports/2026-10-18-stage5-capacity-watermarks.md) | 阶段 5：服务后静态容量水位 |
| 2026-10-18 | [2026-10-18-stage5-c-tty-write.md](../../../archive/reports/2026-10-18-stage5-c-tty-write.md) | 阶段 5 片 C：tty 字节流、`write(1/2)` 与同源 `_exit` 见证 |
| 2026-10-18 | [2026-10-18-stage5-c-start-stack.md](../../../archive/reports/2026-10-18-stage5-c-start-stack.md) | 阶段 5：C Task 初始栈见证 |
| 2026-10-18 | [2026-10-18-stage5-c-elf-qemu.md](../../../archive/reports/2026-10-18-stage5-c-elf-qemu.md) | 阶段 5：首个 C ELF 的服务后 QEMU 见证 |

## 阶段 7（进行中）

- [阶段 7 R1/R2 恢复缺口整改与宿主故障注入证据](2026-12-26-stage7-recovery-r1-r2.md)
- [R7 7-B SMP 曲线 B/C/D 变体工具、隔离归档与耗时分解清单](2026-12-26-stage7-7b-smp-variants.md)
- [R8 十组证据包、smoke、aarch64 预检与干净候选串行矩阵](2026-12-26-stage7-clean-candidate-gapfix.md)
- [阶段 7 G7 形式化映射复核与 G8 逐轨独立评审证据索引（R9）](2026-12-26-stage7-g7-g8-mapping-review.md)
- [阶段 7 R3/R4/R6 接管失败路径、动态应用续行与多核联合矩阵](2026-12-27-stage7-r3-r4-r6-takeover.md)
- [阶段 7 R5 容量真实边界与 7-A Store 内层授权负例](2026-12-27-stage7-r5-and-7a-auth.md)
- [R7 A/B/C/D 1/2/4 核五轮对照工具与 lead 运行矩阵](2026-12-27-stage7-r7-smp-results.md)
- [R8 十组证据包、smoke、制品与 G6 候选执行矩阵](2026-12-27-stage7-r8-candidate-execution.md)
- [三处验收含义差异裁定与契约对齐](2026-12-27-stage7-contract-alignment.md)

[阶段 7 九轨缺口审查与整改顺序](2026-12-26-stage7-gap-review.md)复核至 `6d503f8`。2026-12-27 项目所有者签署已通过的技术分项，包括两工作区宿主测试、lint、工作区检查、7-H 单核 61 条观察双轮，以及 2/4 核各两轮驱动接管期间的私有段撤销、旧 DMA 段回收、原生动态应用续行与请求裁定。历史超时保留，首次 TLB 超时根因未定。G8 组织级独立复核尚缺，整轨退出 0/9。

2026-12-26 [7-0 十组证据包与基准采集整改](2026-12-26-stage7-ci-hardening.md)。

2026-12-26 [7-0 监督者恢复回归门与失败阻断补强](2026-12-26-stage7-ci-regression-gate.md)。

2026-12-26 [7-C 容量边界、真实 virtio-net 配额与对账](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)。

2026-12-26 [7-G/7-F 驱动任务在途 I/O 死亡、安全停止与迟到完成拒绝（含独立任务接管复测）](2026-12-26-driver-task-death-recovery.md)。

2026-12-26 [DG-5/7-G 监督者与管理器驱动实例监督、重绑与预算（宿主片）](2026-12-26-supervisor-driver-instance-takeover.md)。

2026-12-26 [7-B SMP 曲线隔离复测清单、耗时归因诊断与 G6 资格工具复核](2026-12-26-stage7-7b-smp-curve-review.md)。

2026-12-26 [G7 映照、Lean SpaceQuota/DmaQuiesce 补强、Rattle 试点与 7-H 同候选复核准备](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)。

2026-12-26 [客户端稳定身份、有界恢复、服务端独立授权与动态装载重试（宿主与 QEMU 复核）](2026-12-26-stage7-client-identity-recovery-report.md)。

2026-12-26 [阶段 7 干净候选 3c2cd8b 部分 CI 组验收](2026-12-26-stage7-clean-candidate-partial.md)。

2026-11-08发布输入后继：[根Cargo图依赖源码与NOTICE材料](../../../archive/reports/2026-11-08-stage7-cargo-materials.md)，
68包/60份原始归档、110份文本候选与3处逐归档缺口；191成员包的锁定校验和、独立复核/确定性、
host/lint及两套打包测试通过，不构成完整镜像材料或新的QEMU/Lean证据。

2026-11-08工程首片：[源码/验收证据包及73056ba自身干净远端](../../../archive/reports/2026-11-08-stage7-evidence-package.md)，
九组/97份归档核验与历史Git源码绑定、许可事实、154成员包的确定性及篡改/混版/失败反例通过；
本地host/lint通过，不包含镜像字节，完整二进制发布材料与镜像包仍待完成。

2026-11-08继续：[L1端到端LibOS基准与C1自身远端后继](../../../archive/reports/2026-11-08-stage7-libos-benchmark.md)，
8933a5c干净远端九组/94份归档核验；五类单核方法/基线齐备；实现提交e6dce41自身干净远端九组/97份归档、普通36组72轮及L1专项通过，
本机两轮超时中断保留；多核、门槛及发布检查仍待完成。

2026-11-08后继：[C1 COW基准与整改自身远端核验](../../../archive/reports/2026-11-07-stage7-cow-benchmark.md)，
a40c487干净远端九组/92份归档、本地C1九配置18轮与完整回归；五类基准已有四类有界单核基线，阶段7仍进行中。

2026-11-07后继：[IPC审计排序整改与I1远端核验](../../../archive/reports/2026-11-07-stage7-ipc-audit-order.md)，
Task/异常/Timer投递排序及精确预算反例本地通过；I1加强逐条三事件检查，2e3b95f远端九组/92份归档通过。
新整改仍待自身远端；其余两类基准、多核、门槛与发布检查继续待完成。

2026-11-07后继：[I1授权IPC往返与N1远端核验](../../../archive/reports/2026-11-07-stage7-ipc-benchmark.md)，
N1提交38f92bb远端九组/90份归档通过，I1方法与本地验证按该报告范围解释。

2026-11-07继续：[N1原生syscall基线与G5远端后继](../../../archive/reports/2026-11-07-stage7-native-syscall-benchmark.md)，
fe83e59干净远端九组及88份归档核验通过；N1本地七配置14轮、host1137、lint与普通72轮通过。
原生syscall与Gate已有有界单核基线，其余三类、多核、门槛与发布检查仍待完成。

2026-11-07继续：[G5用户态Gate往返基线与普通回归](../../../archive/reports/2026-11-07-stage7-gate-user-benchmark.md)，
faf551a合入master后远端九组通过，86份归档及探针身份核对通过；G5本地六配置双轮、host1136、
lint/特性Clippy与普通36组72轮通过。Gate一类取得有界单核user-wrapper基线，其余四类/多核/门槛待完成。

2026-11-07后继：[九组CI通过与可复核Gate基线](../../../archive/reports/2026-11-07-stage7-ci-green-gate-baseline.md)，
1921757的干净远端九组通过；后继补齐逐步原始串口与探针子目录制品身份，本地Gate五配置双轮及host/lint通过。
G4为最终iret前的内核路径数据，不能代替五项基准、完整用户态往返或性能门槛。

2026-11-07：[首次远端CI与bootloader准备整改](../../../archive/reports/2026-11-07-stage7-ci-remediation.md)，
首次九组中docs/formal通过，七组在嵌套依赖缺失处失败；本地修复与验证按报告范围解释。
五类基准名称已获作者确认，具体方法/门槛、修复后远端九组和发布检查继续待完成。

2026-11-06：[启动与7-0共享工件互斥](../../../archive/reports/2026-11-06-stage7-start.md)。作者已指示启动，
首片提供跨进程镜像资源互斥；验证范围与剩余冻结门见报告，不关闭任何子轨退出条件。
后继[CI分组、锁定输入与验收身份](../../../archive/reports/2026-11-06-stage7-ci-evidence.md)记录九组工作流接线、
本地实跑与失败链，远端CI和性能基准仍待完成。

## 阶段 7.1

按[联合计划](../plans/2026-12-21-stage7-1-consolidation.md)核对范围与停止条件。这里的 R1–R7 指七项架构风险。阶段 7 的 R1–R9 整改编号见[九轨审查](2026-12-26-stage7-gap-review.md)。签署与阻塞以[阶段跟踪](../../authority/implementation-stages.md)为准。

### 联合实跑与交接

- [7.1 P6 主树联合实跑与交接检查（含双架构 QEMU 入口复核、41e454a 十组 CI、G6 归档自动复算、句柄证明账本、R2 逐槽扣费、R3 失效中断及 R4 撤销确认、逐槽结算、管理器死亡移交及九轨技术复核）](2026-12-29-stage7-1-joint-validation.md)
- [7.1-A 固定输入与运行清单：基线 `0fa3510` 工作树记录](2026-12-27-stage7-1-baseline-input-manifest.md)
- [7.1-A 整套与单项失败诊断：五段进度分类、复现矩阵与 `test-echo` 选择器](2026-12-27-stage7-1-failure-diagnostics.md)
- [7.1-B/C 状态授权复核、冻结输入重放与联合场景判据](2026-12-27-stage7-1-bc-state-auth-and-compat-joint.md)
- [7.1-D 交接材料与复建清单：版本 0.1「开发者预览」准备](2026-12-27-stage7-1-handoff-package.md)
- [7.1-D 最终候选与交接登记：候选 `b55ad02`](2026-12-27-stage7-1-d-clean-candidate-registration.md)

### R1 资源生命周期

- [7.1-R R1 P0 容量审计、设计评审与 P1/P2 宿主切片](2026-12-27-stage7-1-r1-p0-capacity-inventory.md)
- [7.1-R R1 P4 域 id 复用计费与 P3 双 exec 掩码补丁](2026-12-27-stage7-1-r1-p4-domain-billing-and-p3-mask-patch.md)
- [7.1-R R1 P3 分页段表：128 槽 PagedPool 接入与空页回收](2026-12-27-stage7-1-r1-p3-paged-segment-table.md)
- [7.1-R R1 P5 可信密封归档：滚动链摘要、压缩水位与显式错误返回](2026-12-27-stage7-1-r1-p5-history-archive.md)
- [7.1-R R1 P5 归档语义审阅与 Lean 参考模型](2026-12-27-stage7-1-r1-p5-lean-review.md)
- [7.1-R R1 主树复验与 R8 剩余八组](2026-12-27-stage7-1-r1-master-validation.md)
- [7.1-R R1 P3/P5 主树 QEMU 回归：PagedPool 栈占用与恢复镜像管理器栈溢出](2026-12-28-stage7-1-r1-p3-stack-remediation.md)
- [7.1-R R1 P6 联合场景夹具：同镜像多核预算停止与迟到完成见证](2026-12-27-stage7-1-r1-p6-joint-fixture.md)

### R2–R7 架构风险与故障复验

- [7.1-R R2 多核竞争审查、调度临界区缩短与 SMP 归因](2026-12-27-stage7-1-r2-smp-contention-review.md)
- [7.1-R R2 H1/H2 针对性整改：锁外 TLB 确认与配额快速路径](2026-12-27-stage7-1-r2-h1-h2-remediation.md)
- [7.1-R R3 跨层撤销与回收：逐类定义、宿主故障注入与 QEMU 缺口](2026-12-27-stage7-1-r3-cross-layer-revocation-and-reclaim.md)
- [7.1-R R4 用户态服务透明恢复：Ready/ServiceReady、默认 C 客户端与宿主负例](2026-12-27-stage7-1-r4-service-recovery.md)；0705262 默认套件首跑 W7b 未用函数已修、`ipc_ready` 51/135/144 按 8 批 CONFIRM/ACK 分解登记；d01a560 默认套件容量 `audit_used` 1155→1235 按 16 条新消息(+64)与 16 次新阻塞(+16)分解登记（lead 重跑默认套件）
- [阶段 7.1-R5 COSIR 条款、内核实现与 Lean 命题映射及偏差裁决](2026-12-27-stage7-r5-cosir-semantics.md)
- [7.1-R R6 微内核 IPC 性能分解、独立重算与固定输入](2026-12-27-stage7-1-r6-ipc-perf-decomposition.md)
- [7.1-R R7 人格边界审计、S6-X3 守卫加强与迁移建议](2026-12-27-stage7-1-r7-personality-boundary.md)
- [7.1 复验：`test-boot-disk` BETA 块服务栈溢出回归诊断与修复](2026-12-27-stage7-1-boot-disk-beta-stack-overflow.md)

## 阶段 6（有界技术退出复核通过）

2026-11-06继续：[Gate请求根的审计承载历史](../../../archive/reports/2026-11-06-gate-request-audit-history.md)承接RV-1，
将请求根完整历史放入原交付审计、解除1279次累计交付上限；通用能力预算与审计fail-stop保持。
本次运行证据和限制以该报告为准，首轮边界登记保留。

2026-11-06：[阶段 6 实现复核](../../../archive/reports/2026-11-06-stage6-implementation-review.md)：
独立复现 host 1118/1119、lint 41 文件零 unsafe、TCB 5.15%、Linux 同源 11 项双轮差分与完整
BIOS 72/72；记录 2 项中等（单次启动约 1279 次 Gate 交付上限、18 槽审计扫描）、4 项低风险与
1 项契约漂移（外部帧 768/1024）；不改变阶段状态与勾选。

2026-11-06：[实现复核](../../../archive/reports/2026-11-06-stage6-implementation-review.md)记录RV-1–RV-7；
[整改后继](../../../archive/reports/2026-11-06-stage6-review-remediation.md)登记交付上限与1024帧契约修订，补齐家族审计容量、
游标检查、D17单表与窄口径personality门禁；验证范围及既有原生clone适配器的审查纠偏见后继报告。

2026-11-02：[进程、线程信号及逐调用差分后继](../../../archive/reports/2026-11-02-stage6-process-and-differential.md)：
87–89、pthread/进程/逐调用见证及原始审计已双轮差分通过；host、lint、G1–G4与七边界通过；最终完整72/72及有界出口复核通过，profile v1冻结。下列切片保留各自当时范围。

2026-11-01继续：[独立上下文、Linux信号和共享线程/futex](../../../archive/reports/2026-11-01-stage6-context-signals-threads.md)：
83–86、TaskContext、GPR/FXSAVE答复、P1/P2原始ELF与八项差分工程，专用BIOS/UEFI构建成功；
编译通过，未执行任何测试/QEMU，剩余M4和整体验收不变。

2026-11-01续做：[受管理装载与Linux专用镜像](../../../archive/reports/2026-11-01-stage6-managed-linux-loader.md)：
79–82、用户态personality、六applet差分harness与manifest v3，已编译并构建BIOS/UEFI，
未执行任何测试，不宣称Linux白名单已经运行或profile冻结。

2026-11-01：[计量探针、内核映射跨度与运行时 Gate 封装](../../../archive/reports/2026-11-01-stage6-measurement-and-boot-span.md)：
本轮仅完成部分代码与编译检查；按“全部完成后统一测试”要求尚未执行测试。整阶段目标未完成，
未关闭 M1e/S6-D2 或任何退出条件；当前进度不以此报告替代阶段跟踪。

2026-11-01：[Gate代理复制与生命周期](../../../archive/reports/2026-11-01-stage6-gate-copy-lifecycle.md)实现75/76，补齐G2/G3矩阵并修正满队列错误晋级、补齐孤儿trap原始审计；workspace1095、lint与G1/G2/G3各双轮PASS，最终完整72/72，首次71/72的I1差异保留；
[W7分段诊断](../../../archive/reports/2026-11-01-stage6-w7-timing-diagnosis.md)记录BIOS读盘/执行阶段与临时strip失败。最终统一回归及限制以报告为准，不改写前序失败。

2026-11-01：[RAM复制、四段几何与八页栈](../../../archive/reports/2026-11-01-stage6-loader-geometry.md)，S6-M2后继；workspace1091、lint和Linux参考通过，完整BIOS60/72；单次QEMU诊断26.63秒完成geometry=1，隔离W7双轮仍超时；合成入口，不代表冻结busybox运行。

2026-10-31：[原生 Gate 控制失败尝试审计](../../../archive/reports/2026-10-31-stage6-gate-control-rejections.md)，73/74/78/88 的拒绝共用记录身份、原始参数和错误；workspace1090、lint、G1双轮9条拒绝PASS，完整BIOS68/72（默认/V1各首轮及W7双轮30秒超时）；不扩大至75/76或完整G2/G3。

2026-10-31：[Ready 挂接准入整改](../../../archive/reports/2026-10-31-stage6-gate-admission.md)，拒绝待领取原生返回及恢复续体，24 个 host 拒绝组合与 ring3 注入反例双轮通过；workspace1089、lint PASS，完整BIOS70/72（W7双轮30秒超时）；完整 G2/G3、代理复制与失败尝试审计仍待完成。

2026-10-31：[trap 与四个控制入口及 G1](../../../archive/reports/2026-10-31-stage6-gate-dispatch.md)，原生73/74/78/88、syscall/int80截获、只写rax、信号保留与wait输出事务；修复原生分派栈回归，最终BIOS71/72、W7一轮超时仍保留；75/76与完整G2/G3未完成。

2026-10-31：[最后服务授权丢失钩子](../../../archive/reports/2026-10-31-stage6-gate-authority-loss.md)，drop/move/revoke、Namespace/IPC 转移共用总预算与孤儿化提交；请求根丢弃后的别名回收，host 证据，非 G1–G3。

2026-10-31：[S6-M1/M1b 内核门控对象与请求生命周期](../../../archive/reports/2026-10-31-stage6-gate-lifecycle.md)，attach 预留、trap 入队/容量等待、出队交付、一次性答复、客户端销毁与服务者孤儿化在真实内核状态表上落地并有 10 组 host 反例；未分配 73–78、未接管 trap 入口、无 QEMU G1–G3。

主分支整合：[按需输入、私有容量与冻结台账](../../../archive/reports/2026-10-31-stage6-main-merge.md)，明确长度窗口冲突的取舍与整合验证范围。

2026-10-31：[S6-M2 大映像帧容量与预算](../../../archive/reports/2026-10-31-stage6-exec-frame-capacity.md)，私有exec≤640页、526页合成文件与失败回收验证；不代表冻结busybox或LibOS运行。

2026-10-31：[S6-M2 ELF 输入流式读取、源页故障与退栈回收](../../../archive/reports/2026-10-31-stage6-streamed-elf-input.md)。范围限原生 exec 输入与有界 W7 见证；私有149页上限由容量后继推进，Gate/LibOS 仍未完成。

阶段6于2026-11-04满足有界技术退出条件4/4；交付5/5完成。历史切片的未完成结论按当时范围保留，当前状态只查阶段跟踪。
本节收录阶段 6 的实现证据与准备性证据。

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-11-01 | [2026-11-01-stage6-gate-copy-lifecycle.md](../../../archive/reports/2026-11-01-stage6-gate-copy-lifecycle.md) | 75/76代理复制、队列清理与G2/G3验收 |
| 2026-11-01 | [2026-11-01-stage6-w7-timing-diagnosis.md](../../../archive/reports/2026-11-01-stage6-w7-timing-diagnosis.md) | W7总预算分段、BIOS输入成本及临时strip反例 |
| 2026-10-31 | [2026-10-31-stage6-gate-control-rejections.md](../../../archive/reports/2026-10-31-stage6-gate-control-rejections.md) | S6-M1 原生控制拒绝与容量极限审计 |
| 2026-10-31 | [2026-10-31-stage6-gate-admission.md](../../../archive/reports/2026-10-31-stage6-gate-admission.md) | S6-M1 Ready 目标未决返回与恢复续体准入整改 |
| 2026-10-31 | [2026-10-31-stage6-gate-dispatch.md](../../../archive/reports/2026-10-31-stage6-gate-dispatch.md) | S6-M1/M1b trap、四个控制入口与 G1 有界见证 |
| 2026-10-31 | [2026-10-31-stage6-gate-lifecycle.md](../../../archive/reports/2026-10-31-stage6-gate-lifecycle.md) | S6-M1/M1b 内核门控对象与请求生命周期：预留/队列/交付/答复/清理事务、`AuditFull` 停止与 10 组 host 反例；未分配 ABI、未接 trap、非 G1–G3 |
| 2026-10-30 | [2026-10-30-stage6-freeze-ledgers.md](../../../archive/reports/2026-10-30-stage6-freeze-ledgers.md) | S6-M2 机械项：D17 调用号/权限位序冻结台账、单一 `auxv` 键源、映像长度窗口；更正"整块 copy-in"旧判断，非 Gate 接线 |
| 2026-10-30 | [2026-10-30-stage6-audit-stop-qemu.md](../../../archive/reports/2026-10-30-stage6-audit-stop-qemu.md) | 审计停止裸机验证：七个执行边界的专用 QEMU 注入与停止调用变异拒绝；非 G1–G3 |
| 2026-10-30 | [2026-10-30-stage6-audit-fail-stop.md](../../../archive/reports/2026-10-30-stage6-audit-fail-stop.md) | M1b 审计停止控制器：首次诊断、不可恢复标记、分派/调度/IRQ 接线；非 G1–G3 |
| 2026-10-30 | [2026-10-30-stage6-private-completion-waits.md](../../../archive/reports/2026-10-30-stage6-private-completion-waits.md) | M1b 私有等待基础：真实对象登记、不可警报、代次完成、销毁与独立预算；Gate 尚未接入，非 G1/G2 |
| 2026-10-30 | [2026-10-30-stage6-user-copy-transactions.md](../../../archive/reports/2026-10-30-stage6-user-copy-transactions.md) | M1b/M1c 内存前置：真实页表全范围输出预检、COW 预留回滚；原生输出/IPC/wait 接入，W9 跨页 COW，非 Gate G3 |
| 2026-10-29 | [2026-10-29-stage6-m1-blocker-closure.md](../../../archive/reports/2026-10-29-stage6-m1-blocker-closure.md) | R1–R6 协议收口、候选 A 技术设计评审、u64 权限及 8 组 host 反例；D14 ring3 人格桩 QEMU 双轮，非 Gate 接线/阶段退出 |
| 2026-10-29 | [2026-10-29-stage6-m1-decision-review.md](../../../archive/reports/2026-10-29-stage6-m1-decision-review.md) | S6-M1 六项决定复审：保留路线，R1–R6 需修订；静态预审，非架构通过 |
| 2026-10-29 | [2026-10-29-stage6-start.md](../../../archive/reports/2026-10-29-stage6-start.md) | 阶段 6 启动与首个 S6-M2 增量：确定性 `AT_RANDOM` |
| 2026-10-28 | [2026-10-28-stage6-loader-slice.md](../../../archive/reports/2026-10-28-stage6-loader-slice.md) | 阶段 6 装载一致性切片（启动前）：静态 ELF 装载与初始 auxv，含未完成清单 |

## 阶段 4

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-native-runtime-service-report.md](../../../archive/reports/2026-10-24-native-runtime-service-report.md) | 原生运行时与服务重构验证 |
| 2026-10-17 | [2026-10-17-stage4-manifest-index-report.md](../../../archive/reports/2026-10-17-stage4-manifest-index-report.md) | SPEC-132：从 manifest 顺序确定 init 服务索引 |
| 2026-10-17 | [2026-10-17-stage4-init-dynamic-handles-report.md](../../../archive/reports/2026-10-17-stage4-init-dynamic-handles-report.md) | SPEC-131：init 自检读取动态 Capability 句柄 |
| 2026-10-17 | [2026-10-17-stage4-exit-review-spec149.md](../../../archive/reports/2026-10-17-stage4-exit-review-spec149.md) | SPEC-149：阶段 4 退出条件复核与签署 |
| 2026-10-17 | [2026-10-17-exo3m-kernel-service-witness-retirement-report.md](../../../archive/reports/2026-10-17-exo3m-kernel-service-witness-retirement-report.md) | SPEC-138 / EXO-3M：内核服务 witness 组装退役 |
| 2026-10-17 | [2026-10-17-exo3l-shared-trace-only-report.md](../../../archive/reports/2026-10-17-exo3l-shared-trace-only-report.md) | SPEC-136 / EXO-3L：共享 trace 成为唯一记录通道 |
| 2026-10-17 | [2026-10-17-exo3k-shared-trace-bytes-report.md](../../../archive/reports/2026-10-17-exo3k-shared-trace-bytes-report.md) | SPEC-135 / EXO-3K：共享页原始 trace 字节流 |
| 2026-10-17 | [2026-10-17-exo3j-raw-trace-validation-report.md](../../../archive/reports/2026-10-17-exo3j-raw-trace-validation-report.md) | SPEC-133 / EXO-3J：原始 trace 进入 QEMU 验收 |
| 2026-10-16 | [2026-10-16-stage4-native-shared-segment-app-report.md](../../../archive/reports/2026-10-16-stage4-native-shared-segment-app-report.md) | SPEC-129：原生应用的消息控制与共享 Segment 数据路径 |
| 2026-10-16 | [2026-10-16-stage4-closure-report.md](../../../archive/reports/2026-10-16-stage4-closure-report.md) | SPEC-130：阶段 4 原生应用、最小权限与故障隔离收口 |
| 2026-10-16 | [2026-10-16-exo3i-raw-trace-debug-channel-report.md](../../../archive/reports/2026-10-16-exo3i-raw-trace-debug-channel-report.md) | SPEC-128 / EXO-3I：原始 trace 调试通道 |
| 2026-10-16 | [2026-10-16-exo3h-servicemgr-trace-report.md](../../../archive/reports/2026-10-16-exo3h-servicemgr-trace-report.md) | SPEC-127 / EXO-3H：`servicemgr_ready` 迁移到通用 trace |
| 2026-10-16 | [2026-10-16-exo3g-service-selected-trace-report.md](../../../archive/reports/2026-10-16-exo3g-service-selected-trace-report.md) | SPEC-126 / EXO-3G：`service_selected_ready` 迁移到通用 trace |
| 2026-10-16 | [2026-10-16-exo3f-service-negotiated-trace-report.md](../../../archive/reports/2026-10-16-exo3f-service-negotiated-trace-report.md) | SPEC-125 / EXO-3F：`service_negotiated_ready` 迁移到通用 trace |
| 2026-10-16 | [2026-10-16-exo3e-service-reply-trace-report.md](../../../archive/reports/2026-10-16-exo3e-service-reply-trace-report.md) | SPEC-124 / EXO-3E：`service_reply_ready` 迁移到通用 trace |
| 2026-10-16 | [2026-10-16-exo3d-generic-trace-runtime-hello-report.md](../../../archive/reports/2026-10-16-exo3d-generic-trace-runtime-hello-report.md) | SPEC-123 / EXO-3D：通用 trace 通道 + `runtime_hello_ready` 迁移 |
| 2026-10-16 | [2026-10-16-exo3c-protocol-tag-decoupling-report.md](../../../archive/reports/2026-10-16-exo3c-protocol-tag-decoupling-report.md) | SPEC-122 / EXO-3C：协议 tag 不再进入内核 witness |
| 2026-10-16 | [2026-10-16-exo2d-manifest-boot-abi-report.md](../../../archive/reports/2026-10-16-exo2d-manifest-boot-abi-report.md) | SPEC-121 / EXO-2D：通用 entry ABI + 用户态 manifest |
| 2026-10-16 | [2026-10-16-exo2c-init-loader-report.md](../../../archive/reports/2026-10-16-exo2c-init-loader-report.md) | SPEC-120 / EXO-2C：init 机器码迁移到 ramdisk 的 ring3 opaque ELF |
| 2026-10-15 | [2026-10-15-stage4-user-driver-ioport-report.md](../../../archive/reports/2026-10-15-stage4-user-driver-ioport-report.md) | SPEC-114：第一个 ring3 用户态驱动（`prima-driver`，S4-D4 第二步） |
| 2026-10-15 | [2026-10-15-stage4-service-storage-segment-report.md](../../../archive/reports/2026-10-15-stage4-service-storage-segment-report.md) | SPEC-112：日志/存储服务持内核 MemorySegment 落数据（S4-D3 收口） |
| 2026-10-15 | [2026-10-15-stage4-device-ioport-capability-report.md](../../../archive/reports/2026-10-15-stage4-device-ioport-capability-report.md) | SPEC-113：设备 `IOPortRange` 对象与受控 I/O 端口路径（S4-D4 内核侧） |
| 2026-10-15 | [2026-10-15-exo5-mechanism-baseline-review.md](../../../archive/reports/2026-10-15-exo5-mechanism-baseline-review.md) | DOC-008 / EXO-5：机制基线再评估（审查记录） |
| 2026-10-15 | [2026-10-15-exo3b-witness-expectations-report.md](../../../archive/reports/2026-10-15-exo3b-witness-expectations-report.md) | SPEC-119 / EXO-3B：witness 期望值移出内核 |
| 2026-10-15 | [2026-10-15-exo3a-kernel-name-decoupling-report.md](../../../archive/reports/2026-10-15-exo3a-kernel-name-decoupling-report.md) | SPEC-118 / EXO-3A：内核不再解释服务名 |
| 2026-10-15 | [2026-10-15-exo2b-exo4a-report.md](../../../archive/reports/2026-10-15-exo2b-exo4a-report.md) | SPEC-117 / EXO-2B + EXO-4A：共享映像格式与设备可见撤销 |
| 2026-10-15 | [2026-10-15-exo2a-name-free-service-directory-report.md](../../../archive/reports/2026-10-15-exo2a-name-free-service-directory-report.md) | SPEC-116 / EXO-2A：无服务名的映像目录 |
| 2026-10-15 | [2026-10-15-exo1-boot-image-report.md](../../../archive/reports/2026-10-15-exo1-boot-image-report.md) | SPEC-115 / EXO-1：通用 boot image（ramdisk）装载 |
| 2026-10-14 | [2026-10-14-stage4-three-base-services-report.md](../../../archive/reports/2026-10-14-stage4-three-base-services-report.md) | SPEC-106 报告：S4-D3 三个基础服务（日志 / Namespace / 基础存储）接入 ring3 服务表 |
| 2026-10-14 | [2026-10-14-stage4-stateful-service-protocol-report.md](../../../archive/reports/2026-10-14-stage4-stateful-service-protocol-report.md) | SPEC-110：有状态服务请求协议（三服务语义下沉） |
| 2026-10-14 | [2026-10-14-stage4-stack-segment-creation-sink-report.md](../../../archive/reports/2026-10-14-stage4-stack-segment-creation-sink-report.md) | SPEC-108 报告：服务**栈段创建**下沉到 ring3 服务管理器 |
| 2026-10-14 | [2026-10-14-stage4-servicemgr-migration-body-report.md](../../../archive/reports/2026-10-14-stage4-servicemgr-migration-body-report.md) | SPEC-104（主体）报告：注册表/按名解析/路由转发迁入 ring3 servicemgr |
| 2026-10-14 | [2026-10-14-stage4-servicemgr-endpoint-creation-report.md](../../../archive/reports/2026-10-14-stage4-servicemgr-endpoint-creation-report.md) | SPEC-105 报告：ring3 服务管理器**表驱动创建端点** |
| 2026-10-14 | [2026-10-14-stage4-service-image-segment-report.md](../../../archive/reports/2026-10-14-stage4-service-image-segment-report.md) | SPEC-109：单一服务映像段（代码段移交下沉到 ring3 服务管理器） |
| 2026-10-14 | [2026-10-14-stage4-ring3-servicemgr-task-report.md](../../../archive/reports/2026-10-14-stage4-ring3-servicemgr-task-report.md) | SPEC-103 报告：ring3 服务管理器任务的引入（迁移第一片） |
| 2026-10-14 | [2026-10-14-stage4-peer-id-entry-report.md](../../../archive/reports/2026-10-14-stage4-peer-id-entry-report.md) | SPEC-104（前置片）报告：对端 task id 的入口 ABI |
| 2026-10-14 | [2026-10-14-stage4-namespace-service-proxy-report.md](../../../archive/reports/2026-10-14-stage4-namespace-service-proxy-report.md) | SPEC-111：Namespace 服务代理内核解析（S4-D3 收口） |
| 2026-10-14 | [2026-10-14-stage4-destroy-stack-snapshot-report.md](../../../archive/reports/2026-10-14-stage4-destroy-stack-snapshot-report.md) | SPEC-107 报告：销毁路径 vspace 栈快照治本（滚动拆除取代栈上 VA 快照） |
| 2026-10-13 | [2026-10-13-stage4-string-service-names-report.md](../../../archive/reports/2026-10-13-stage4-string-service-names-report.md) | SPEC-101 报告：字符串服务名与端点名的运行期指派（闭合 SPEC-095 §5.1） |
| 2026-10-12 | [2026-10-12-stage4-runtime-service-registry-report.md](../../../archive/reports/2026-10-12-stage4-runtime-service-registry-report.md) | SPEC-095 报告：运行期服务注册表（闭合 SPEC-093 §5.2） |
| 2026-10-12 | [2026-10-12-stage4-cap-slot-separation-report.md](../../../archive/reports/2026-10-12-stage4-cap-slot-separation-report.md) | Capability 槽位区间分离（`ISSUE-CAP-002`） |
| 2026-10-12 | [2026-10-12-stage4-alpha-independent-stack-report.md](../../../archive/reports/2026-10-12-stage4-alpha-independent-stack-report.md) | SPEC-094 报告：`ALPHA` 端点独立栈段（闭合 SPEC-093 §5.1） |
| 2026-10-11 | [2026-10-11-stage4-vspace-arena-report.md](../../../archive/reports/2026-10-11-stage4-vspace-arena-report.md) | SPEC-091 报告：逻辑 vspace 存储移出 `BootstrapState`（arena 化） |
| 2026-10-11 | [2026-10-11-stage4-service-manager-report.md](../../../archive/reports/2026-10-11-stage4-service-manager-report.md) | SPEC-090 报告：服务管理器（init 按名解析并路由，阶段 4 S4-D2 前置） |
| 2026-10-11 | [2026-10-11-stage4-multi-endpoint-service-report.md](../../../archive/reports/2026-10-11-stage4-multi-endpoint-service-report.md) | SPEC-092 报告：独立第二服务端点（init 按名路由到不同任务） |
| 2026-10-11 | [2026-10-11-stage4-malformed-handle-bounds-report.md](../../../archive/reports/2026-10-11-stage4-malformed-handle-bounds-report.md) | SPEC-089 报告：畸形句柄越界（阶段 4 缺陷修复，`ISSUE-CAP-001`） |
| 2026-10-11 | [2026-10-11-stage4-independent-service-images-report.md](../../../archive/reports/2026-10-11-stage4-independent-service-images-report.md) | SPEC-093 报告：独立第二服务端点（独立二进制映像 + 独立物理栈段） |
| 2026-10-10 | [2026-10-10-stage4-service-negotiation-report.md](../../../archive/reports/2026-10-10-stage4-service-negotiation-report.md) | SPEC-088 报告：服务端解析与协商（阶段 4 S4-D2 前置） |
| 2026-10-10 | [2026-10-10-stage4-ring3-runtime-hello-report.md](../../../archive/reports/2026-10-10-stage4-ring3-runtime-hello-report.md) | SPEC-085 报告：独立 ring3 原生客户端与 IPC Hello 握手 |
| 2026-10-10 | [2026-10-10-stage4-mm-vspace-fixes-report.md](../../../archive/reports/2026-10-10-stage4-mm-vspace-fixes-report.md) | SPEC-086 报告：阶段 4 期内的 mm/vspace 正确性与性能修复批次 |
| 2026-10-10 | [2026-10-10-stage4-init-client-handshake-report.md](../../../archive/reports/2026-10-10-stage4-init-client-handshake-report.md) | SPEC-087 报告：init ↔ 存活 ring3 客户端双向握手 |
| 2026-09-25 | [2026-09-25-stage4-runtime-api-prototype-report.md](../../../archive/reports/2026-09-25-stage4-runtime-api-prototype-report.md) | SPEC-084 报告：阶段 4 原生运行时 API 初始实现 |

## 阶段 3

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-18 | [2026-10-18-stage3-review-remediation.md](../../../archive/reports/2026-10-18-stage3-review-remediation.md) | 阶段 3 实现复核与整改（2026-10-18） |
| 2026-10-17 | [2026-10-17-stage3-exit-review-spec148.md](../../../archive/reports/2026-10-17-stage3-exit-review-spec148.md) | SPEC-148：阶段 3 退出条件复核与签署 |
| 2026-10-10 | [2026-10-10-stage3-audit-trace-restore-report.md](../../../archive/reports/2026-10-10-stage3-audit-trace-restore-report.md) | SPEC-083 实现恢复报告：`audit(cap)` 在 master 上落地（§13.2） |
| 2026-09-25 | [2026-09-25-stage3-timer-report.md](../../../archive/reports/2026-09-25-stage3-timer-report.md) | 切片 AK 报告：阶段 3 第二片 —— Timer（§10 全量） |
| 2026-09-25 | [2026-09-25-stage3-namespace-report.md](../../../archive/reports/2026-09-25-stage3-namespace-report.md) | 切片 AJ 报告：阶段 3 第一片 —— Namespace 路径操作（§11 全量） |
| 2026-09-25 | [2026-09-25-stage3-audit-trace-report.md](../../../archive/reports/2026-09-25-stage3-audit-trace-report.md) | 切片 AL 报告：阶段 3 第三片 —— `audit(cap)` 审计查询（§13.2） |

## 阶段 2 / Framekernel

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-kernel-handle-model-report.md](../../../archive/reports/2026-10-24-kernel-handle-model-report.md) | 内核句柄、权限与 Lean 模型补强 |
| 2026-10-18 | [2026-10-18-stage2-ipc-review-remediation.md](../../../archive/reports/2026-10-18-stage2-ipc-review-remediation.md) | 阶段 2 实现复核与 IPC 整改 |
| 2026-10-17 | [2026-10-17-stage2-exit-review-spec147.md](../../../archive/reports/2026-10-17-stage2-exit-review-spec147.md) | SPEC-147：阶段 2 退出条件复核与签署 |
| 2026-09-25 | [2026-09-25-framekernel-skeleton-report.md](../../../archive/reports/2026-09-25-framekernel-skeleton-report.md) | 切片 AE 报告：framekernel 分层与 unsafe 收敛（SPEC-076） |
| 2026-09-25 | [2026-09-25-framekernel-mm-pod-report.md](../../../archive/reports/2026-09-25-framekernel-mm-pod-report.md) | 切片 AF 报告：物理内存与页表 POD 收敛（SPEC-077） |
| 2026-09-25 | [2026-09-25-framekernel-global-state-report.md](../../../archive/reports/2026-09-25-framekernel-global-state-report.md) | 切片 AG 报告：内核全局状态 safe 化（SPEC-078） |
| 2026-09-25 | [2026-09-25-framekernel-entry-inversion-report.md](../../../archive/reports/2026-09-25-framekernel-entry-inversion-report.md) | 切片 AH 报告：trap/syscall 入口回调反转 + IDT/GDT 下沉（SPEC-079） |
| 2026-09-25 | [2026-09-25-framekernel-closure-report.md](../../../archive/reports/2026-09-25-framekernel-closure-report.md) | 切片 AI 报告：收口与 TCB 量化（SPEC-080） |
| 2026-09-24 | [2026-09-24-stage2-self-built-cr3-report.md](../../../archive/reports/2026-09-24-stage2-self-built-cr3-report.md) | 切片 X 报告：自建内核 CR3 与镜像逐页映射（ISSUE-AUTH-001） |
| 2026-09-24 | [2026-09-24-stage2-scheduler-state-audit-report.md](../../../archive/reports/2026-09-24-stage2-scheduler-state-audit-report.md) | 切片 Z 报告：调度路径的 `TaskStateChanged` 与审计容量（ISSUE-TASK-003） |
| 2026-09-24 | [2026-09-24-stage2-reclaim-predicate-tightening-report.md](../../../archive/reports/2026-09-24-stage2-reclaim-predicate-tightening-report.md) | 切片 AC 报告：内核回收判据收紧（SPEC-074） |
| 2026-09-24 | [2026-09-24-stage2-kernel-reclaim-report.md](../../../archive/reports/2026-09-24-stage2-kernel-reclaim-report.md) | 切片 AA 报告：§8.2 内核回收路径（`KernelActor`，无 `task_cap`） |
| 2026-09-24 | [2026-09-24-stage2-faulted-state-machine-report.md](../../../archive/reports/2026-09-24-stage2-faulted-state-machine-report.md) | 切片 Y 报告：`TaskStatus::Faulted` 状态机与 §12.5 迁移入口（ISSUE-TASK-001） |
| 2026-09-24 | [2026-09-24-stage2-exc-resume-report.md](../../../archive/reports/2026-09-24-stage2-exc-resume-report.md) | 切片 AB 报告：§12.10 `exc_resume` 用户化（`KernelActor` 代调） |
| 2026-09-24 | [2026-09-24-stage2-audit-storage-refactor-report.md](../../../archive/reports/2026-09-24-stage2-audit-storage-refactor-report.md) | 切片 AD 报告：审计存储重构（SPEC-075） |
| 2026-09-23 | [2026-09-23-stage2-image-frame-vector-report.md](../../../archive/reports/2026-09-23-stage2-image-frame-vector-report.md) | 切片 W 报告：image Segment 的真实逐帧向量（ISSUE-FRAME-001） |
| 2026-09-17 | [2026-09-17-stage2-task-self-destroy-report.md](../../../archive/reports/2026-09-17-stage2-task-self-destroy-report.md) | 切片 V 报告：Task 自毁与延迟帧归还（ISSUE-TASK-002） |
| 2026-09-17 | [2026-09-17-stage2-task-lifecycle-report.md](../../../archive/reports/2026-09-17-stage2-task-lifecycle-report.md) | 切片 T 报告：Task create/yield/destroy 用户原语与单核调度 |
| 2026-09-17 | [2026-09-17-stage2-platform-cap-handover-report.md](../../../archive/reports/2026-09-17-stage2-platform-cap-handover-report.md) | 切片 U 报告：平台段 Capability 按属主移交（ISSUE-AUTH-002 剩余项） |
| 2026-09-16 | [2026-09-16-stage2-opening-report.md](../../../archive/reports/2026-09-16-stage2-opening-report.md) | 切片 Q 报告：阶段 2 启动——句柄编码、Capability 生命周期、Segment 原语 |
| 2026-09-16 | [2026-09-16-stage2-ipc-user-surface-report.md](../../../archive/reports/2026-09-16-stage2-ipc-user-surface-report.md) | 切片 S 报告：IPC 用户化与两 ring3 任务共享 Segment |
| 2026-09-16 | [2026-09-16-stage2-bringup-segment-migration-report.md](../../../archive/reports/2026-09-16-stage2-bringup-segment-migration-report.md) | 切片 R 报告：bring-up 13 区域迁移为真实 Segment 对象 |
| 2026-08-16 | [2026-08-16-framekernel-gap-analysis.md](../../../archive/reports/2026-08-16-framekernel-gap-analysis.md) | Prima OS × Framekernel 差距分析报告 |

## 阶段 1

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-18 | [2026-10-18-stage1-open-issues-spec151.md](../../../archive/reports/2026-10-18-stage1-open-issues-spec151.md) | SPEC-151：阶段 1 遗留 Open ISSUE 整改（AUTH-003/004、AUDIT-007、CAP-004） |
| 2026-10-18 | [2026-10-18-stage1-4-implementation-review.md](../../../archive/reports/2026-10-18-stage1-4-implementation-review.md) | 阶段 1–4 实现复核（阶段 5 输入） |
| 2026-10-17 | [2026-10-17-stage1-review-remediation-spec150.md](../../../archive/reports/2026-10-17-stage1-review-remediation-spec150.md) | SPEC-150：阶段 1 补充复核与整改 |
| 2026-10-17 | [2026-10-17-stage1-exit-review-spec146.md](../../../archive/reports/2026-10-17-stage1-exit-review-spec146.md) | SPEC-146：阶段 1 退出条件复核与签署 |
| 2026-09-16 | [2026-09-16-stage1-closure-report.md](../../../archive/reports/2026-09-16-stage1-closure-report.md) | 切片 P 报告：阶段 1 退出条件——帧唯一归属与初始 Authority 物化 |

## 阶段 0 / 模型

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-17 | [2026-10-17-stage0-thirdparty-organizational-review-verdict.md](../../../archive/reports/2026-10-17-stage0-thirdparty-organizational-review-verdict.md) | 阶段 0 第三方组织级复核结论（未通过） |
| 2026-10-17 | [2026-10-17-stage0-third-party-review-remediation.md](../../../archive/reports/2026-10-17-stage0-third-party-review-remediation.md) | SPEC-137：阶段 0 范畴外复核发现项整改 |
| 2026-10-17 | [2026-10-17-stage0-review-remediation-spec143.md](../../../archive/reports/2026-10-17-stage0-review-remediation-spec143.md) | SPEC-143：阶段 0 第三方组织级复核发现项整改（29 项） |
| 2026-10-17 | [2026-10-17-stage0-review-remediation-spec141.md](../../../archive/reports/2026-10-17-stage0-review-remediation-spec141.md) | SPEC-141：阶段 0 第二轮组织级复核发现项整改（11 项） |
| 2026-10-17 | [2026-10-17-stage0-review-remediation-spec140.md](../../../archive/reports/2026-10-17-stage0-review-remediation-spec140.md) | SPEC-140：阶段 0 对抗式复核发现项整改（12 项） |
| 2026-10-17 | [2026-10-17-stage0-re-review-spec144.md](../../../archive/reports/2026-10-17-stage0-re-review-spec144.md) | SPEC-144：SPEC-143 复核残修（3 项） |
| 2026-10-17 | [2026-10-17-stage0-organizational-review-remediation.md](../../../archive/reports/2026-10-17-stage0-organizational-review-remediation.md) | SPEC-139：组织级阶段 0 审查发现项整改（9 项） |
| 2026-10-17 | [2026-10-17-stage0-frozen-re-review-spec145.md](../../../archive/reports/2026-10-17-stage0-frozen-re-review-spec145.md) | SPEC-145：阶段 0 冻结基线复核与签署 |
| 2026-10-17 | [2026-10-17-stage0-4-gap-audit.md](../../../archive/reports/2026-10-17-stage0-4-gap-audit.md) | 阶段 0–4 缺口复核包 |
| 2026-10-17 | [2026-10-17-s0x2-coverage-increment-doc007.md](../../../archive/reports/2026-10-17-s0x2-coverage-increment-doc007.md) | SPEC-134：S0-X2 逐操作覆盖报告（DOC-007 增量复核） |
| 2026-10-14 | [2026-10-14-cosir-dual-personality-gap-analysis.md](../../../archive/reports/2026-10-14-cosir-dual-personality-gap-analysis.md) | COSIR/POSIR 双人格底座差距分析 |
| 2026-10-14 | [2026-10-14-cosir-dual-personality-adoption-review.md](../../../archive/reports/2026-10-14-cosir-dual-personality-adoption-review.md) | COSIR/POSIR 双人格扩展候选采纳审核 |
| 2026-10-13 | [2026-10-13-stage0-bootstrap-taskcreated-report.md](../../../archive/reports/2026-10-13-stage0-bootstrap-taskcreated-report.md) | 阶段 0 / 内核 Audit 修复：bootstrap init Task 的创建事件（ISSUE-EXC-010） |
| 2026-10-13 | [2026-10-13-lean-cdt-invariant-report.md](../../../archive/reports/2026-10-13-lean-cdt-invariant-report.md) | 形式化推进（参考 seL4）：Lean 模型的能力派生树（CDT）不变量与保持性证明 |
| 2026-10-13 | [2026-10-13-lean-cdt-forest-report.md](../../../archive/reports/2026-10-13-lean-cdt-forest-report.md) | 形式化推进（参考 seL4）：Lean 证成能力派生树的森林性（无环） |
| 2026-10-13 | [2026-10-13-cosir-cdt-parent-report.md](../../../archive/reports/2026-10-13-cosir-cdt-parent-report.md) | cosir 侧补能力派生树 `parent` 并建模 CDT（关 ISSUE-FORMAL-001） |
| 2026-10-12 | [2026-10-12-stage0-code-review.md](../../../archive/reports/2026-10-12-stage0-code-review.md) | 阶段 0（语义基线）代码评审报告 |
| 2026-09-13 | [2026-09-13-spec058-lifecycle-unification.md](../../../archive/reports/2026-09-13-spec058-lifecycle-unification.md) | SPEC-058 统一修订记录：对象生命周期 19 项 Open ISSUE |
| 2026-09-13 | [2026-09-13-s0x2-operation-coverage.md](../../../archive/reports/2026-09-13-s0x2-operation-coverage.md) | S0-X2 逐操作覆盖报告（修订后复核） |
| 2026-09-13 | [2026-09-13-s0x1-independent-lifecycle-review.md](../../../archive/reports/2026-09-13-s0x1-independent-lifecycle-review.md) | S0-X1 独立规格审查报告：对象生命周期 |
| 2026-09-13 | [2026-09-13-s0x1-fix-reverification.md](../../../archive/reports/2026-09-13-s0x1-fix-reverification.md) | S0-X1 修复独立复核报告：SPEC-056 九项生命周期修复的对抗式再验证 |
| 2026-08-17 | [2026-08-17-capability-derivation-model-gap.md](../../../archive/reports/2026-08-17-capability-derivation-model-gap.md) | Capability 派生 / 位置 / 溯源建模缺口备忘 |

## 跨阶段 / 双人格

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-14 | [2026-10-14-dual-personality-holder-model-h0-review.md](../../../archive/reports/2026-10-14-dual-personality-holder-model-h0-review.md) | 双人格 Holder 模型 H0 评审报告 |

## 跨阶段 / 架构评估

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-17 | [2026-10-17-kernel-primitives-comparative-review.md](../../../archive/reports/2026-10-17-kernel-primitives-comparative-review.md) | Prima OS 内核原语对照评估 |

## 跨阶段 / 兼容性

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-09-15 | [2026-09-15-linux-trace-compat-report.md](../../../archive/reports/2026-09-15-linux-trace-compat-report.md) | 切片 P 报告：Linux trace 与有界差分（`cow-write-fault`） |

## 跨阶段 / 文档治理

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-08-13 | [2026-08-13-task-6-historical-artifact-consistency.md](../../../archive/reports/2026-08-13-task-6-historical-artifact-consistency.md) | Task 6 Historical Artifact Consistency Report |

## 跨阶段 / 其他

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-13 | [2026-10-13-task-create-capability-audit-report.md](../../../archive/reports/2026-10-13-task-create-capability-audit-report.md) | Task Capability 审计与派生链（ISSUE-EXC-011）+ 审计存储扩容 |
| 2026-10-13 | [2026-10-13-ipc-capability-move-audit-report.md](../../../archive/reports/2026-10-13-ipc-capability-move-audit-report.md) | IPC 携带 Capability 的位置变化审计（ISSUE-EXC-012） |
| 2026-10-13 | [2026-10-13-exc-source-destroy-report.md](../../../archive/reports/2026-10-13-exc-source-destroy-report.md) | 异常源销毁 `exc_source_destroy`（§12.6 补齐） |

- [POSIX std 后端：目标、ABI、标准入口及验证](../../../archive/reports/2026-10-27-posix-std-backend-report.md)
