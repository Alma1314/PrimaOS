---
id: report-stage7-parallel-batch
kind: report
authority: scoped-integration-and-validation
status: verified-with-limits
lifecycle: historical
updated: 2026-12-05
---

# 阶段7并行团队批次：7 轨 host/接线/模型与 lead 集成验收

## 结论与范围

本批由作者指示「使用 team 功能并行快速推进阶段7」「每个 bot 多往后推进」，按 7 条
互不相交的 owned 文件边界并行执行，lead 负责共享文件、QEMU、全量与提交：

- DG-5 恢复：WAL `KIND_ACK`/`PWSW`、Store opt-in 接线、重连续发与 QEMU 探针；
- DG-4 文件对象：`FileBackend`/`BackendObjectId`、`NodeId u32`、PVFS 适配、
  lookup/truncate、RedoxFS 映射契约；
- DG-3 配额：磁盘/网络 host 账本、网络服务 opt-in 配额、块适配、域槽复用；
- 7-G 监督者：host 状态机/执行器、feature-gated 内核销毁副本与凭据铸造；
- DRV-3：只读/写故障/超时/复位矩阵、IRQ 有界唤醒、深度 2 队列与 `BlockService` 形状；
- G6：1 vCPU 采集包装、按类/resume/lock 与真实冒烟诊断；
- G7/DG-5 形式化：`RecoveryWAL` 108 条定理与公理审计。

本报告是**有界集成与验收证据**，不是 7-A/7-C/7-F/7-G 或 DG-3/DG-4/DG-5/DRV-3 的
关闭声明；九轨退出勾选均未改变。

## 基线与方法

- 基线：`8168ce462a68ef2f2d2581b59bc6b0f2135c9251`（本批开工时工作树干净）。
- 团队：7 名成员各自仅改 owned 文件；共享的 `Prima OS 实现阶段.md`、docs catalog、
  `xtask/src/main.rs`、`Cargo.toml/lock`、QEMU 与提交均由 lead 串行处理。
- 在途改动曾使共享树暂时不可编译；成员按指示用 `git archive 8168ce4` + 仅叠加
  owned 文件做 host 验证，报告分别写明隔离证据与限制。
- lead 集成补丁（跨 owned、不改语义）：
  1. `libos/linux/src/linux.rs` 去掉 `NodeId` 宽化后的 `as u8`；
  2. `prima-user/src/service.rs` 三处 `vfs::NodeId::from(staged.start)`；
  3. `prima-runtime/src/bulk_exec.rs:247` 去掉 `u32::from(info.id)` 的 clippy 无操作转换；
  4. `kernel/Cargo.toml` 增加默认关闭的 `service-supervisor` feature；
  5. xtask 增加 `test-async` 第 13 个 expected、`test-blk` 新见证行与 `cases=13` 汇总。

## 轨道交付与证据入口

| 轨道 | 主要交付 | 证据与限制 |
|---|---|---|
| DG-5 WAL | `KIND_ACK=5` 持久水位、双 bank `PWSW` 原子切换、epoch 单调、Store 26 页段 opt-in 接线、重连续发；QEMU `recovery_reconnect` | [host 19 项](2026-12-05-dg5-store-wal-wiring.md)、[QEMU test-async](2026-12-05-dg5-wal-ack-crash-window.md)；未接监督者/断电 |
| DG-4 后端 | `FileBackend`/`BackendFiles`、`NodeId u32`/`BackendObjectId u64`、PVFS 适配、lookup/truncate、RedoxFS 映射契约 | [接口报告](2026-12-05-dg4-backend-host-report.md)、[PVFS/扩展](2026-12-05-dg4-backend-ops-host.md)；Store/真实盘/持久化未做 |
| DG-3 配额 | 四维 I/O 账本、网络服务 opt-in 配额、块 `admit/settle`、16/32 域槽复用 | [host 模型](2026-12-05-dg3-io-quota-host-model.md)、[网络](2026-12-05-dg3-network-quota-service.md)、[域槽](2026-12-05-dg3-domain-slot-reuse.md)；无内核完成点/QEMU 计量 |
| 7-G 监督者 | `ManagerSupervisor`/`SupervisorHost`、内核 feature-gated Destroy 副本与凭据 | [host 状态机](2026-12-05-dg5-supervisor-restart-host.md)、[启动证据](2026-12-05-dg5-supervisor-boot-wiring.md)；4b-1 启动接线未落地 |
| DRV-3 | RO 驱动侧拒绝、越界写故障、确定性超时、复位旧完成拒绝、IRQ 有界唤醒、深度 2 队列、`BlockService` | [矩阵](2026-12-05-drv3-matrix.md)、[IRQ/多请求](2026-12-05-drv3-matrix-irq-multi.md)；无真实只读盘调用/块服务进程 |
| G6 | `bench_baseline.py` 按类/resume/lock、manifest/聚合夹具；真实 N1 冒烟诊断 | [包装](2026-12-05-g6-baseline-harness.md)、[冒烟](2026-12-05-g6-baseline-resume-smoke.md)；源变化，不作基线 |
| Lean | `RecoveryWAL` 108 条定理、108 条公理审计 | [报告](2026-12-05-lean-wal-recovery.md)；非精化证明 |

## 独立复核

- 首轮只读复核（波次1）：无 blocker；发现 `bulk_exec` clippy（已修）、blk `grd/rej`
  自证与第二次 reset 顺序、vfs `NodeId` 槽范围、recovery 旧注释/generation 单调、
  quota 域槽不回收；均已按 owned 文件修正或在报告中收窄措辞。
- 最终只读复核（波次2/3）发现并整改：
  1. **Blocker**：PWSW 撕裂恒回槽 0；首次 0→1 后第二次压实目标为槽 0，撕裂会打开
     半写目标/空槽并丢较新 Ack 水位。改为**双 bank 32 B 控制块**（每 bank 含
     active/previous/generation/CRC32C）：发布写非活动 bank，读取选最高有效代次；
     单 bank 撕裂时回退另一有效 bank，二者均无效则 fail-closed。Store 布局同步为
     32 B，并补 0→1→target0 撕裂负例。
  2. **Major**：`RequestLog::open` 未强制实例 epoch 单调，同启动重启后旧
     `result_epoch` 可等于新实例，旧 OPEN 被当作 Duplicate。现在发布
     `max(调用方值, previous+1)`，并补同启动重启 `StaleHandle` 负例。
  3. **Major（证据）**：QEMU `recovery_reconnect` 的 close/open 不重读 WAL
     （`store_wal_open` 仅在挂载时），只证明活动服务进程内的会话级控制面；原
     “未持久确认会回 COMPLETE”措辞已收回，WAL 持久性由 host `attach/open`
     与重启负例证明。
  4. **Minor**：network `release_owner` 默认禁用路径、vfs `into_backend` 未关闭
     OFD 拒绝与目录错误对齐、DRV-3 IRQ 动态字段拆到 `BLKDIAG|` 诊断行、quota
     域槽回收复用，均已修正并补 host 反例。

## 命令与结果

命令均在仓库根执行；原始日志仅在 `/tmp/` 与 ignored `target/`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1476 passed / 0 failed / 1 ignored（22 suites，修复后） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机 deny(unsafe_code)、零 unsafe、S6-X3 | 构建/静态 |
| `cargo xtask tcb` | PASS：trusted 3088 / mechanism 51618（5.64%）、trusted unsafe 121 | 度量 |
| `cargo xtask test-async` | PASS：13 cases × 2 轮，含 `recovery_reconnect`（复核整改后重跑） | QEMU BIOS |
| `cargo run -p xtask --features blk-probe -- test-blk` | PASS：两轮；稳定 `BLK|multi=1;req=2`、`BLK|irq=1;iok=1`，动态量在 `BLKDIAG|` | QEMU 独立块设备 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -p xtask --features linux-probe -- test` | PASS：36 programs / 72 runs，exit 0 | QEMU 默认 + Linux 差分 |
| Lean `lake build` + `Checks/RecoveryWAL.lean` | PASS：26 jobs；108 定理公理审计 | 模型 |
| `python3 scripts/docs.py self-test/build/check/check --base 8168ce4` | PASS：595 documents；catalog/ID/topics/local links/anchors | 文档 |

测试 `test-async`/`test-blk` 前按 artifact 缓存规则显式重建 `prima-user`/`prima-linux`
并清理 `target/x86_64-unknown-none/debug/deps/artifact/prima-{user,linux}-*`；构建需
`llvm-ar`（本机 `/usr/lib/llvm-18/bin`）。

## 失败与限制

1. 首次 `cargo test --workspace` 出现 1 次 `sched::tests::clear_task_resets_root_kstack_and_frame`
   失败；单独复跑、kernel 串行套件与第二次全量均通过，按并行测试隔离偶发失败登记，
   未据此放宽门限。
2. `test-async` 首版 `recovery_reconnect` 复用 seq1/2，命中前面 recovery 用例的旧结果，
   返回 status=5；后改用 seq3/4（`CREDITS=4` 窗口内最大安全专用块），13 cases 全过。
   最终复核又发现 PWSW 撕裂回槽 0 与 epoch 非单调，分别以双 bank 32 B/previous
   与 `max(requested, previous+1)` 修复；修复后 test-async 两轮重跑通过。
   该探针只证明活动服务进程内的会话级控制面，WAL 持久性由 host `attach/open`
   与同启动重启负例证明。
3. G6 真实 N1 冒烟在采集期间源变化，manifest 正确判不合格；仅保留诊断，不冻结门槛。
4. 7-G 4b-1 真实监督 Task 启动需要 `prima-abi`/kernel user/initgen/image/xtask/Cargo
   接线，未在本批落地；当前只有 host 与 feature-gated 内核证据。
5. DRV-3 尚无真实 `read-only=on` 独立 QEMU 调用、块服务进程、RedoxFS 或 IOMMU；
   `test-blk-ro` 断言建议保留在报告，未运行。
6. DG-3 无内核完成点/QEMU 计量；DG-4 Store 接线、真实盘、`fsync`/断电未做；DG-5
   未接监督者与跨进程重启；G6 未采干净 runner、未冻结数值门槛、2/4 vCPU 待 7-B。
7. 本批不改变九轨退出条件，不勾选 7-0/7-A/7-B/7-C/7-D/7-E/7-F/7-G/7-H。
8. 聚焦复核（双 bank/epoch）无 blocker；指出公开的 `attach_active` 是同实例
   attach（不推进 epoch），若被当作重启入口会重现旧 OPEN 的 Duplicate 问题。
   当前 Store 重启只走 `store_wal_open`→`RequestLog::open`（`max(requested,
   previous+1)`），未使用该入口；`attach_active` 的文档已明确限定为同实例，
   重启证据以 `open` 与同启动负例为准。
9. 布局断言已改为由 `MAX_CLIENTS` 计算 staging 末址（不再硬编码 18）；
   旧 16 B 单校验控制块仍无独立迁移版本判别（当前因 `segment_bytes` 不匹配
   间接失败），登记为后继；32 B 双 bank 与 WAL 槽当前不重叠。

## 提交与后继

本批按轨道提交（DG-4/DG-5 因 NodeId/service 交叉依赖合并为一个提交）：

| 提交 | 轨道 |
|---|---|
| `cb1d26e` | DG-4/DG-5 后端接口、NodeId 宽化与 WAL 持久水位 |
| `6d532c5` | DG-3 网络/块 I/O 配额与域槽复用 |
| `ee47e05` | DRV-3 只读/故障/超时/复位与 IRQ 多请求矩阵 |
| `799a48e` | 7-G 监督者状态机、执行器与 feature-gated 内核凭据 |
| `e7e4d06` | G6 1 vCPU 基线采集包装与冒烟诊断 |
| `27e1702` | DG-5 WAL Lean 模型扩展（108 定理） |

本文件、tracker/topic 路由与 catalog 由随后的 docs 提交登记。

后继：DRV-3 真实只读盘/块服务、DG-4 Store/R2 接线与持久化、DG-5 监督者/跨进程
恢复、G6 干净 runner 与 2/4 vCPU 基线、7-G 4b-1 启动接线。
