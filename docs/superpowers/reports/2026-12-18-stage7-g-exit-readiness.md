---
id: report-stage7-g-exit-readiness
kind: report
authority: scoped-exit-readiness-assessment
status: prepared-for-review
updated: 2026-12-26
lifecycle: current
---

# 阶段 7 子轨 7-G（透明恢复与监督）退出就绪评估

## 12-18 基线结论与范围（12-26 增量见文末）

本报告只整理 7-G 的退出材料与缺口，**不勾选 7-G、不构成阶段出口签署**。按
[阶段 7 范围裁决](../specs/2026-10-31-stage7-scope-decisions.md) 与
[阶段 6–7 前置裁决](../specs/2026-10-28-stage6-7-release-decisions.md)，7-G 的
完整验收包含动态应用、块设备与网络驱动的恢复，依赖 7-E/7-F 尚未完成的功能；且
阶段退出需要组织级独立复核，不能由实现方在 harness 内自签。

在**冻结的端到端协议范围**内，本仓库已有服务/管理器/监督者的故障窗口、监督者
重启预算与受管组终止、持久段所有权与再派生、崩溃点注入、客户端重连/去重/查询、
失败注入与资源回收证据；**未完成**默认 Linux/Prima LibOS 客户端恢复会话接入、
驱动（virtio-blk/net）恢复、动态应用恢复、Gate 投递稳定请求 id、整机断电持久，
以及上述范围的独立组织复核。因此 7-G 保持未签署。

## 退出观察与证据映射

| 7-G 退出观察 | 现有证据（范围） | 未满足/未覆盖 |
|---|---|---|
| 用户态崩溃后受影响应用继续执行 | `test-manager-recovery`：管理器死亡后监督者按预算新 epoch，重建 log/ns/store+tty、重绑 `fs`，受管组外幸存 C 探针重解析授权并完成查询/重试/文件读回（`restarts=0xC0`）；`test-supervisor-crash`：监督者崩溃后剩余矩阵继续、显式 `0xDE6D` 降级（不自动恢复监督者）；`test-supervisor-restart`/`budget`：管理器单次重启与预算耗尽有界停止 | 重建仅基础服务+tty；默认 Linux/Prima LibOS 应用、驱动与多客户端并发崩溃未恢复；7-E 动态应用、7-F 驱动崩溃依赖未满足 |
| 冻结请求不丢失、不重复副作用 | `shared_crash_window` host 20 测试（受理/Effect/执行/Result/确认/回复各窗口与段切换）；`test-crash-points` QEMU 五窗口：`NotFound`→重试一次、`InProgress`→重试一次、`Unknown`/`EAGAIN` 不重放且目标存在性区分、`Complete`→旧 OPEN `ESTALE`；`test-restart`：同段重启、持久卷读回、旧 fd 失效、重连去重；恢复会话 `QUERY`/`CONFIRM` 拒绝矩阵 | 默认客户端不发送请求 id/确认；Gate 投递线无稳定请求 id，显式排除；外部对端未参与协议时排除；多操作批中按 fd 操作的文件身份记录与对账未实现 |
| 无关域继续进展 | `test-supervisor-crash` 矩阵在监督者自毁后继续；`test-manager-recovery` 受管组外探针存活并恢复；监督者/受管组与 Store 四段根隔离；`test-supervisor-release` 段移交失败时有界停止并释放根 | 并发/多客户端同时崩溃与恢复期间再崩溃（除管理器重启预算用例）未做；恢复对其它服务的调度公平性未测 |
| 配额与审计可对账 | DG-3 Quota/QuotaPool/Audit 模型与 host/guest 探针；DG-5 管理器替换销毁旧 Store 栈/数据段、内核零引用用户 Segment 回收（`test-crash-points`/`test-restart`/`test-manager-recovery`/`test-async` 回归）；监督者停止时显式销毁 Store 四段根并在标记置 `0x80`；FS-R3 持久卷与审计 fail-stop 保留 | 每启动 1280 项通用能力历史为不可回收上限，多次 Store 重建会耗尽（已登记；预算未放宽）；恢复事件审计顺序/双管理器竞态、按 fd 句柄配额与跨域统计未全量冻结；断电持久属 7-F |

## 形式化模型、实现映照与故障注入

| 性质 | Lean 模型 | 实现映照 | 边界 |
|---|---|---|---|
| WAL 记录/恢复/去重/确认/压实/双 bank 切换 | `Formal.RecoveryWAL`、`RecoveryDedup`、`RecoveryUnknown` | `prima-runtime/src/recovery/{recovery,requests,batch,switch}.rs`；`lean/README.md` 波次1–45 | 模型—字节编码/服务接线为手工映照；无 Rust refinement 自动证明；不覆盖断电扇区/fsync |
| 监督者重启预算（次数/退避/期限/epoch） | `Formal.Supervisor` 36 定理 | `prima-runtime/src/recovery/supervisor.rs`；`prima-user/src/supervisor.rs` 状态机与 QEMU 注入 | 纯策略模型；任务创建、段所有权与内核交互不在模型内；真实监督/管理器流程由 QEMU 报告佐证 |
| 配额计数守恒 | `Formal.Quota`、`Formal.QuotaPool` | DG-3 域配额与 STAB-4a–4f guest/host 探针 | 计数模型抽象；未证明内核完整细化或所有资源维度 |
| 撤销/丢弃/位置/容器/订阅/审计 | `Formal.Revoke`、`Drop`、`Move`、`Container`、`Subscription`、`Audit`、`AuditQuery` | `kernel/src/bootstrap.rs` 与 host/guest 负例；见 `lean/README.md` | 已知 `ISSUE-REVOKE-CONTAINER-001` 仅模型—内核有界对齐；审计载荷完整性/并发未建模 |
| 故障窗口与恢复出口 | host 20 反例 + QEMU 五窗口 `BatchPhase` 回调注入 | `prima-runtime/src/recovery/batch.rs`、`prima-user/src/service.rs`、`prima_async_probe.h`、`xtask` | 模型/测试只覆盖冻结协议操作与单个组件实例；多组件并发与整机断电排除 |

`scripts/ci.py` 的 formal 元组逐文件构建并审计 `Checks/*.lean`；最新 WAL 波次 45
报告记录 1162 条左右定理与公理依赖分类，`Formal.Supervisor` 36 条；无
`Classical.choice`/`sorryAx`/native 公理，`sorry` 0。公理审计与模型构建不等同
7-G 或任何阶段的签署证据。

## 冻结协议与证据链

- [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [WAL 段访问](../specs/2026-12-04-dg5-wal-segment-access.md)、
  [外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md)、
  [受管服务组](../specs/2026-12-04-dg5-service-group.md)。
- 2026-12-18 QEMU 证据链：监督者启动/死亡/崩溃/重启预算、受管组销毁、Store 段
  所有权与再派生、管理器重启服务重建与客户端重连、监督者放弃重启段根释放与
  段移交失败注入、Store 冻结崩溃点注入、恢复路径 Segment 孤儿回收；索引见
  [reports/README](../reports/README.md#2026-12-18-恢复) 与
  [阶段跟踪](../../authority/implementation-stages.md)。
- 主题入口：[recovery](../../architecture/topics/recovery.md)。

## 12-18 时点的缺口与未决（后续变化见文末）

1. **7-E 动态应用**：Linux/Prima 动态链接白名单应用尚未接入恢复验收；默认
   LibOS 客户端不使用恢复会话、请求 id 与确认水位。
2. **7-F 驱动与持久化**：用户态块设备/网络驱动、IOMMU/DMA 隔离、从盘启动与
   整机跨重启文件持久化未完成；驱动崩溃恢复依赖这些能力。
3. **默认客户端与 Gate**：普通客户端、Gate 请求 wire 稳定 id、按 fd 操作文件
   身份记录、对账扩展与外部对端协议参与未实现。
4. **并发与期限**：多客户端/多组件同时崩溃、恢复期间撤销、恢复期限数值冻结与
   双管理器竞态仍需单独机器证据；当前只验证单组件实例故障与预算内重复崩溃。
5. **资源边界**：每启动 1280 项能力历史与 64 个 Segment 对象预算未放宽；零引用
   Segment 回收已补齐 Store 崩溃泄漏，但能力历史耗尽仍限制重建次数。
6. **组织级独立复核**：需独立于实现过程复核模型映照、故障注入覆盖与未覆盖项，
   当前仓库内证据不满足该门槛。

## 阶段/profile 影响

不改变阶段 7 任何子轨勾选；7-G 维持 `[ ]`。本报告作为后续组织级复核与 7-E/F
完成后补齐恢复矩阵的入口；不替代契约或阶段跟踪器。

## 2026-12-26 动态应用与设备恢复矩阵

工作树基于 `4516654`。沿用 [DG-5 协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
[7-E 受信任变体](../specs/2026-12-22-stage7-7e-dynamic-linking-contract.md)和
[7-F 设备约束](../specs/2026-12-22-stage7-7f-device-persistence.md)。
在 x86_64 QEMU 中执行 `cargo run -q -p xtask --features <feature> -- <命令>`，
使用 LLVM 18 和 `PRIMA_LINUX_ELF=/usr/bin/busybox`。各行是独立镜像。

| feature / 命令 | 故障与判定 |
|---|---|
| store-restart / test-crash-points | 退出 0，两轮各 6 例。同一个原生动态入口跨五次 Store 自毁。按顺序检查受理前、受理后、Effect 后、执行后和 Result 后的查询与副作用，两个 Unknown 均禁止重放。仅当共享库 TLS 两次调用合计 77 且适配器 FS 恢复时通过。重复、缺失、乱序或额外用例均失败。 |
| manager-recovery / test-manager-recovery | 退出 0，两轮各 15 例，管理器 8 → 10，监督者 5。同一动态适配器执行管理器换代，保留监督者 FINISH、旧句柄失效、重连、去重和文件读回检查。 |
| disk-test / test-boot-disk | 退出 0，两组盘各两次启动。真实 BETA 块服务通知 virtqueue 后不收割首个分区读，原请求在同一配额租约下重建驱动并重读一次。结算成功且活动租约归零后，每次仅一条 `G7\|read_recovered=1`，首次写入并同步 8193 字节，次启动重新打开并验证重命名和权限。 |
| iommu-probe / test-iommu | 退出 0，两轮 q35 双域。写测试块并刷盘，保留期望值，销毁设备对象，沿用任务的 BDF 绑定。新实例再次拒绝非法 DMA 并逐字节读回 4096 字节。宿主检查全盘，另一域完成 16 次读。此处模拟上层未收到结果，无法由最终盘面推断写入次数。 |
| net-probe / test-virtio-net | 退出 0，两轮。对端已收到帧 0，发送完成未收割。超时后停止并释放旧队列，重新打开同 MAC 设备。复用描述符头时拒绝旧票据，逐字节交换帧 1 和 2。 |

首次块重建在旧实例回收后超时，改用同一块缓冲区。网络首测在 MAC 输出后超时，
仅 net-probe 的 BETA 栈从 4 页改为 8 页后通过。未直接测量栈峰值。
负载下动态五窗口、管理器与 IOMMU 曾触发 30 秒宿主看门狗，后者第二轮已输出
`peer_after=16`。三项专用看门狗改为 60 秒；普通启动、系统盘、来宾轮询和重启预算保持原值。

驱动对象均由幸存任务重建，未杀死 BETA 或跨任务移交 DMA 权限。动态应用与设备
尚未在同一镜像中组合。默认 LibOS、Gate 稳定请求身份、恢复审计全量对账、
非协作网络对端、物理设备与组织级独立复核仍无充分证据，7-G 保留未勾选。


本地回归退出 0。根与 x86_64 工作区分别运行 `cargo test --workspace` 和
`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`。
`cargo test -p prima-user --features disk-test` 通过 48 例，含读超时可重发、
写与刷盘不可重发的边界。另运行 `cargo xtask lint`、`python3 scripts/check_workspaces.py`
与 `python3 scripts/test_ci.py`（21 例）。CI domains 加入动态五窗口检查。
未重跑默认完整 BIOS 套件和 24 次启动的独立存储矩阵。
