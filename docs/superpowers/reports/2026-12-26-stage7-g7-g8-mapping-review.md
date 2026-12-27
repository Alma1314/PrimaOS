---
id: report-stage7-g7-g8-mapping-review-20261226
kind: report
authority: scoped-formal-mapping-and-independent-review-evidence-index
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# 阶段 7 G7 形式化映射复核与 G8 逐轨独立评审证据索引（R9）

## 结论与范围

本报告回答 [阶段 7 九轨缺口审查](2026-12-26-stage7-gap-review.md) R9（P2）：

1. 按配额、撤销、恢复三方面逐项核对 COSIR/契约条款、Lean 定理与 21 个 `Checks`、生产
   字段/函数、显式假设、机器检查与故障反例，并审计 `CpuQuota`、`Incarnation`、
   `SpaceQuota`、`DmaQuiesce` 四个模型的证明范围与生产路径。
2. 按九轨（7-0、7-A..7-H）汇总当前证据报告、已覆盖判据、缺口、复现命令、重审触发条件，
   并给出供后续外部/组织级独立复核使用的只读问题与检查清单。

**结论边界**：本报告是 harness 内的只读文档/代码核对，**不是组织级独立复核**，不替代
签署前置条件；不勾选任何子轨或阶段 7；不修改实现、契约、阶段跟踪表、索引或生成目录。
本次核对基线为 `9e5e189`（`fix(stage7-g): R3/R4/R6 接管失败续做、动态应用模型与多核撤销矩阵`），
所有行号以 `git show 9e5e189:<path>` 核对（工作树在最终核对时干净）。自 `205877d`
以来已提交 `072211f`（登记第二轮整改报告、契约对齐与映射快照）、`93c84c9`（R5/7-A
实现）、`7921b85`（R7 工具）、`9f0d8c7`（R8 工具）、`9e5e189`（R3/R4/R6 实现与
报告）与 `e4cc9f1`（契约与阶段跟踪更新）。**在 `205877d..9e5e189` 期间 specs 与
`docs/authority/implementation-stages.md` 未变；随后 `e4cc9f1` 已按对齐报告落契约
补丁并补充阶段 7 证据进度**；九轨勾选保持 `[ ]`。
本片未运行 `cargo test`、`lake build`、QEMU、`xtask` 或 `docs.py build/check`；所有
测试/QEMU/Lean 结果均为引用并标注来源。

**关键发现（9e5e189）**

- `scripts/ci.py:139-149` 的 `formal` 元组仍含全部 21 个 `Checks/*.lean`（含
  `CpuQuota`、`Incarnation`、`SpaceQuota`、`DmaQuiesce`）及
  `check_handle_refinement.py --mutation-test`。`Formal.Incarnation` 文件 14 条定理，
  `Checks/Incarnation.lean` 仅 `#print axioms` 12 条；`freeSlot_at_live`、
  `alloc_slot_generation` 未直接列入审计（被已审计的 `free_then_alloc_no_revival`
  使用）。文件计数与 `lean/README.md` 若干数字仍不一致（`QuotaPool` README 15 vs
  文件/Checks 16；`Revoke` 前文 25 vs 后文/文件 36；`Memseg` README 29 vs 28）——
  属文档漂移，以文件与 `Checks` 实际计数为准，不是机器检查失败。
- 四个模型（及其余 `Formal.*`）仍是**抽象参考模型或纯状态机类比**，除
  `Handle::next_generation` 的单槽 Aeneas 细化（`lean/refinement/Refinement/Handle.lean`）
  外没有 Lean 到生产 Rust 的细化证明；模型通过不证明生产路径正确。
- **R3 已从 30cc32e 的固定确认/后置门缺口推进到双确认分离、失败终态与有界续做**：
  `DmaInvalidationEvidence`（`prima-user/src/driver_recovery.rs:287`）具有独立
  `context`/`iotlb: FlushOutcome`（`FlushOutcome:{Pending,Completed,Failed}` `:276`）与
  `released()/flush_incomplete()/context_flushed()/iotlb_flushed()/both_flushed()`
  （`:300-340`）；`confirm_takeover:455` 用 `both_flushed()` 门控并重复调用幂等；
  `GuardSettlement:1294` 记录 `failed_step` 与各步进度，`SETTLEMENT_RETRY_LIMIT=3`
  （`:1303`）与 `settle_guards:1599` 同路径有界续做；`SettlementLedger:1373`/
  `SettlementRecord:1351`/`IsolationOwner:{Manager,ManagerWithWorker,DetachedWorker}`
  （`:1307`）/`SettlementDisposition:{Pending,Reclaiming,Settled,Isolated}`（`:1329`）
  记录旧 epoch、剩余槽位、销毁/drop 计数、责任归属与终态；`WorkerDecision:1661`/
  `worker_activation_decision:1681` 要求仅固定**存活**管理器完整 cookie 的 epoch 2
  许可可激活 worker。报告
  [`2026-12-27-stage7-r3-r4-r6-takeover.md`](2026-12-27-stage7-r3-r4-r6-takeover.md)
  R3 host 节记录 93 passed（`driver_recovery` 25、supervision 33）与 11 个失败点续做；
  **未运行 QEMU/xtask**，真实内核仍只有“旧绑定释放”这一用户态观测（host 分别延迟
  `context`/`iotlb` 不等于硬件分别读取），且失败路径 QEMU 诊断/强制终止 worker 释放
  路径未验证。
- **R4 为 host 协议/状态模型，不是 QEMU 动态 ELF/TLS 机器证据**：`DynamicApp:863`
  记录原应用身份（cookie/TLS/init_count/pending_request/committed）、`RecoveryService:1014`/
  `PersistentRecoveryState:947`/`RecoveredRequest:910`/`RequestOutcome:925` 复用 DG-5
  `ClientRequestId`/请求表语义（回复丢失只返回既有结果、`EffectPending` 回读一致才
  Complete 否则协议 `Unknown` 不重放）、`ServiceIdentityRecord:1003`、
  `ServiceReadiness:1196`/`ServiceReadyGate:1212` 把 `on_instance_ready` 标为 `ProbeEnd`，
  需外部非 worker 请求且 `served_epoch` 匹配才 `ServiceReady`。报告明确未跑 QEMU、未改
  共享接线；QEMU 动态 ELF/TLS 续行与 ServiceReady 见证仍需新增 feature。
- **R6 为 host 2/4 vCPU 策略矩阵，不是 QEMU 多核机器证据**：`lib.rs:521` `MAX_DRIVER_CPUS=4`、
  `CpuRevocationTargets:665`；`DriverSupervisor::begin_revocation_targets:1512`/
  `confirm_revocation_cpu:1581`/`revocation_targets:1669`/`settle_deadline_ms:1679`，
  `confirm_revocation:1625` 在目标 CPU 未全部确认时返回 `RevocationPending`，
  `InvalidCpuTarget` 映射 `Failed`；2/4 核各 6 轮死亡矩阵覆盖 epoch/restarts/backoff/
  settle_deadline/stop_reason、第 6 次 `Stopped{RestartsExhausted}`、预算外 bind
  `Stopped`、最后 CPU 确认前 Bind 拒绝、旧 cookie/旧 epoch 不复活、另一槽持续进展。
  内核逐核 shootdown 属 7-B 未改；跨核运行无 QEMU 证据。
- `Formal.DmaQuiesce` 与生产 `DmaInvalidationEvidence`/`confirm_takeover`/worker/
  `SettlementLedger` 之间仍无细化；`Formal.SpaceQuota` 未覆盖 `add_committed`/禁用模式/
  溢出/容量上限；`Formal.CpuQuota` 未覆盖域 0 豁免/32 槽动态表/区间裁剪/并发；
  `Formal.Incarnation` 未覆盖全局 `next_generation` 单调性证明、表容量/owner 槽/并发；
  `Formal.Supervisor` 不建模 `DriverSupervisor`/`CpuRevocationTargets`/`SettlementLedger`/
  段所有权移交；所有 `Formal.*` 为单线程顺序转移。
- **R5 与 7-A**：报告 [`2026-12-27-stage7-r5-and-7a-auth.md`](2026-12-27-stage7-r5-and-7a-auth.md)
  记录生产块首个限制点 64 租约槽 `LeaseTableFull`（不误记域超限）、降额夹具独立、
  终态恒等式 `charged - released == active`（含转移调整）与责任域追溯/重复退款检测；
  7-A 把 Store `PROXY_ADD` 分支抽为 `prima-user::proxy::store_proxy_add`
  （`prima-user/src/proxy.rs:299`，`user/services/src/service.rs:1656/1687` 调用），以
  同一已注册代理跑合法对照 + 三组单变量负例（来源/策略/同 id 过期代次）比较代理槽/
  owner/根视图差量（能力 drop 仅由 `service.rs` 入口分支源码核对）；宿主 93/93 passed
  （R5 当时默认 87）、`prima-runtime` 109 passed、proxy 9 passed。
  **未运行 QEMU/xtask**；默认 C 客户端不进入 Store `PROXY_ADD`，既有 `S7AUTH` 仅
  管理器层，真实 ring3 内层负例缺夹具；生产 64 槽在同步块服务不可达仅 host 证明。
- **R7**：报告 [`2026-12-27-stage7-r7-smp-results.md`](2026-12-27-stage7-r7-smp-results.md)
  收紧 `SMPSCURVE-<1|2|4>-<run>` 轮号校验、`smp_curve_variants --summarize` 核对
  manifest/见证、新增 `--compare DIR` 校验同候选/单因素/5 轮并输出 B_vs_A/C_vs_B/
  D_vs_A 与 D 分轮分解（禁止相加为墙钟）；host unittest 40/13。**60 份 A/B/C/D 日志
  未运行**，B/C/D 与 D 分解无数值，不冻结门槛；历史/中断样本单列且不得混入。
- **R8**：报告 [`2026-12-27-stage7-r8-candidate-execution.md`](2026-12-27-stage7-r8-candidate-execution.md)
  修复 aarch64 `qemu_sha256` 绑定、覆盖路径版本探测与 `aarch64-target` 制品模式，给出
  候选 C 串行矩阵与 7-H 绑定复核清单；host `test_ci` 41、`test_package_evidence` 10、
  `test_package_cargo_materials` 7，11 组 `--plan` 退出 0；**十组/smoke/QEMU/Lean/
  制品/G6/远端 Actions 未运行**，2/4 vCPU 基线与数值门槛未冻结，本机 G6
  `baseline_eligible=false`。
- **R1/R2**：[`2026-12-26-stage7-recovery-r1-r2.md`](2026-12-26-stage7-recovery-r1-r2.md)
  host 修复 `recovery_skip_target(next_seq, completed)` 实际跨度与 `Producer` 事务化/
  `receive_store` 有界等待（`recovery_client` 10、`recovery_continuation` 3），未运行
  QEMU/完整工作区；工作树/报告已提交但模型未扩展。
- 契约对齐报告 [`2026-12-27-stage7-contract-alignment.md`](2026-12-27-stage7-contract-alignment.md)
  已提交 documented 三处差异（Ready 仅探针完成非服务可用；`DmaInvalidationEvidence`
  为同一用户态观测合取、无 CCMD/IOTLB 分别延迟 QEMU 注入；`GuardSettlement` 原为
  管理器本地进度、管理器死亡接管/终态缺口——R3 已部分补上终态账本与界内续做，但仍
  为 host 模型且无 QEMU 强制终止/管理器死亡最终释放证据）。**`e4cc9f1` 已按对齐
  报告更新两份 specs（并随后按 verifier 复核修正 `DmaInvalidationEvidence` 双字段
  实际语义）；阶段 7 勾选仍未变化**。

## 基线与输入

- 代码/文档基线：`9e5e1896de2ee2211cc4c2625221ee754ddcc12e`。自 `30cc32e` 以来的
  相关提交：`a06fd17`(R1)、`eee2be0`(R5 反例)、`74bc26e`(R8 工具)、`f9811c1`(R2)、
  `288a445`(R1/R2 报告)、`b823224`/`1253b1b`/`01dcd06`/`10378f1`(R3/R4/R6 接管初版与
  忽略规则)、`610e30c`(SMP 轮数透传)、`b4fd77e`(R7 变体工具)、`fc85fc9`/`205877d`
  (缺口复审细化)、`072211f`(登记报告/契约对齐/映射快照)、`93c84c9`(R5/7-A)、
  `7921b85`(R7)、`9f0d8c7`(R8)、`9e5e189`(R3/R4/R6)。
- 工具链（引用）：Lean `leanprover/lean4:v4.36.0`（`lean/lean-toolchain`）；宿主 Rust
  `nightly-2026-09-17`（`rust-toolchain.toml`）；细化锁
  `lean/refinement/toolchain.lock.json`。本片未重跑构建。
- 已核对哈希（`sha256sum`，与 G7 报告/`source-manifest.json` 一致）：
  `kernel/src/handle.rs` `526cfcbfd073bdaf171d4ea87988704bfd075d1bdb27b7200483750dea1fbd59`；
  `lean/refinement/source.rs` `a55120205f1e089cbcc1a8a3cfa30944882fbca37e411dccf15308f9b68a9f4a`；
  `lean/refinement/toolchain.lock.json` `3a97f41d5182fe6eba1d4f8dd986e9e6c05205f87fccd43482181bce83e9db7e`；
  `lean/refinement/Refinement/Generated/{Funs,Types}.lean`
  `59621128...2811a` / `e0cf40c6...65738b`。7-H 冻结输入
  `cosir/src/a64_compat.rs` `6485a47d1a5e19f414d3a81e944dd1ad146d1539d56f53ce216b839fe67b66b7`、
  `cosir/tests/a64_compat.rs` `fcce04a3fa3aa85a326f57de2c39dfa570018df2b1b420ec8cfecc92ac54b0a8`、
  `arch/aarch64/abi/src/lib.rs` `4a3545fec8511a5237320e76b1c5de3b69c73fd2ead16cb39301b2ae2bb9133e`、
  `xtask/src/aarch64.rs` `6d63cebd541a442418f45023b42bf8207fc360bdee599bd6909eeef1f573a2e0`；
  与 [G7 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md) 记录一致。
- 索引状态：`docs/superpowers/reports/README.md:388-392` 与 `docs/catalog.json` /
  `docs/architecture/catalog.md` 已登记五份 2026-12-27 新报告（`contract-alignment`、
  `r3-r4-r6-takeover`、`r5-and-7a-auth`、`r7-smp-results`、`r8-candidate-execution`）；
  `docs/authority/implementation-stages.md` 与 specs 在 `9e5e189` 时未变，随后
  `e4cc9f1` 已更新；catalog 已由 lead 重建并通过 docs 检查。
- 上位依据：[阶段 7 范围裁决](../specs/2026-10-31-stage7-scope-decisions.md) G7/G8 与
  §7.1；[九轨退出条件](../../authority/implementation-stages.md#九轨退出条件)；
  [COSIR 原语规范](../../authority/cosir-primitives.md)；[Lean 映照契约](../../../lean/README.md)；
  [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)；
  [驱动实例监督契约](../specs/2026-12-26-supervisor-driver-instance-supervision.md)；
  [驱动任务死亡截止契约](../specs/2026-12-26-driver-task-death-recovery.md)；
  [客户端身份恢复契约](../specs/2026-12-26-stage7-client-identity-recovery.md)；
  [契约对齐报告](2026-12-27-stage7-contract-alignment.md)。

## 一、G7 逐项映射（行号以 `9e5e189` 核对）

### 1. COSIR 原语与外部约束位置

- **配额**：COSIR §2.2（不在本规范中证明）明确把资源配额、日志空间与可用性排除在
  POSIR 安全结论外，§6.2 失败原子性只覆盖抽象操作；配额维度口径来自
  [DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md) 与
  [7-C 全维度契约](../specs/2026-12-20-7c-quota-full-dimensions.md)。
- **撤销**：§4.2 派生树、§4.5 `cap_drop`、§4.6 位置移动、§4.7 撤销边界（规范第一版
  无用户 `cap_revoke`，探索性）、§6.2 失败原子性、§11.8 `ns_destroy`、§7.2/§7.3
  `memseg_map/unmap`、§8.2 `task_destroy`、§12.4 订阅终止、§13 审计。
  设备/DMA 登记、IOMMU 与驱动实例不在 COSIR 内，来自 7-D 完成点表与
  [7-F 契约](../specs/2026-12-22-stage7-7f-device-persistence.md)。
- **恢复**：COSIR 不定义 WAL、请求去重、监督者或驱动重绑；性质来自
  [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)「请求身份与实例代次」
  「故障窗口与结局」「DG-5-1 监督者协议」「DG-5-4 重启预算」与上述 7-G 补充契约。

### 2. 配额

| 关键性质 | 契约/操作 | Lean 模型、定理与假设 | 生产实现（`9e5e189` 行号） | 机器检查（引用） | 故障反例/限制 |
|---|---|---|---|---|---|
| CPU 周期预算、`used > budget` 才节流本域、另一域可运行、周期补给、累计计费 | DG-3；7-C-S §2 | `Formal.CpuQuota`（`lean/Formal/CpuQuota.lean`，17 定理）：`empty_wellformed`、`chargeA_within_not_throttled`、`chargeA_over_throttled`、`chargeA_leaves_B`、`chargeA_preserves_B_throttle/budget`、`chargeA_accounting`、`throttle_monotone`、`refill_*`（4 条）、`pick_prefers_unthrottled_A`、`throttled_A_other_domain_runs`、`both_throttled_no_candidate`、`throttled_A_refill_recovers`、`non_throttled_within_budget`。假设：两个固定用户域 A/B、离散 `Nat` 计数、无内核域豁免/动态域表/时钟换算/并发 | `kernel/src/quota.rs`：`CPU_PERIOD_NS:2`、`CPU_BUDGET_NS:4`、`MAX_CPU_DOMAINS:6`、`CpuQuota:26`、`used:79`、`throttled:88`（域 0 豁免 :89-91，表满返回 :97）、`charge_interval:103`、`charge:113`、`epoch:156`；`arch/x86_64/kernel/src/quota.rs`：`now_ns:28`、`tick:33`、`throttled:41`、`task_domain:47`、`task_throttled:52`、`probe_cpu_quota:66`；`preempt_tick` `arch/x86_64/kernel/src/preempt.rs:206`（计费/选择过滤见 `:231-234`）；`pick_next_where` `arch/x86_64/kernel/src/sched.rs:1033,1044` | `Checks/CpuQuota.lean` 17 条公理审计（`scripts/ci.py:139-149` formal 元组）；宿主 `kernel/src/quota.rs` 3 项、`arch/x86_64/kernel/src/quota.rs` 6 项；QEMU `test-smp-runtime`/`test-smp-stress` 五轮计费/定时器掩码 1/3/15 与停放/恢复 14/14…23/23（[7-C 收口报告](2026-12-20-7c-quota-completion.md#2026-12-26-每核计费与来宾设备耗尽复测)）；R7 host 工具 40/13 项 | 宿主反例：并发区间相加不推进墙钟、迟到/跨界不重算、32 槽饱和不驱逐活跃预算；QEMU 跨预算 14–24 次、停放/恢复合计 93 次；限制：TSC 间隔含缺页/异常/宿主暂停，非硬实时上界，时钟漂移未测；R7 的 B/C/D 60 份样本与 D 分解未运行，不冻结门槛；模型未逐步细化生产 `CpuQuota` |
| 磁盘已分配空间：预留先全局后每域、内核域跳过每域但占全局、失败不改账、commit ≤ 预留并退余额、abort 释放、free 截断、域退出只回收未提交预留 | 7-C-S §1,§3；DG-3 | `Formal.SpaceQuota`（`lean/Formal/SpaceQuota.lean`，44 定理）：良构 `empty/reserve/commit/abort/free/reclaim_wellformed`；准入拒绝 `reserve_global_rejected`、`reserve_domain_rejected`、`reserve_kernel_skips_domain_limit`、`commit_unknown/over_reserved_rejected`、`abort_unknown_rejected`；账目 `reserve_committed_unchanged`、`reserve_adds_reserved`、`reserve_total_grows`、`commit_success`、`commit_then_commit_rejected`、`abort_success`、`abort_releases_reservation`、`abort_then_commit_rejected`、`free_bounded`、`reclaim_reserved_self/other`、`reclaim_totalReserved`、`reclaim_then_commit_rejected`，加列表引理（`findRes_*`、`sumOver/sumFor_eraseRes_of_find`、`eraseRes_*`、`removeDomain_*`）。假设：抽象三域 A/B/K、`Nat` 无溢出、`IdsUnique` 与 `id < nextId` 良构、无禁用模式/槽耗尽 | `prima-runtime/src/device/quota.rs`：`KERNEL_DOMAIN:26`、`MAX_SPACE_DOMAINS:1251`（16）、`MAX_SPACE_RESERVATIONS:1253`（64）、`SpaceQuotaLimits:1257`、`SpaceQuota:1363`、`reserve:1427`、`commit:1504`、`abort:1527`、`add_committed:1545`、`free:1591`、`reclaim_domain:1611`、`idle_domain:1638`；RedoxFS `fs/redoxfs/src/lib.rs`：`enable_space_quota:288`、`add_committed` 基线 `:304`、`space_quota:311`、`reserve_space:324`、`settle_space:333`、`drop_space:345` | `Checks/SpaceQuota.lean` 44 条审计（CI formal）；宿主 `prima-runtime/tests/dg3_space_quota.rs` 8 项、`fs/redoxfs/tests/space_quota.rs` 4 项（G7 报告引用，本片未重跑）；QEMU `test-storage` `Q7C\|space=1` 2 次（仅模式 0 首次启动，[7-C 收口报告](2026-12-20-7c-quota-completion.md)） | 单域 11>10 拒绝且他域可写、全局 13>12 拒绝且释放不锁存、commit 超额拒绝不改账、重复 commit/abort 拒绝、域退出保留已提交；限制：保守块上界可提前拒绝；重命名/删除的父目录元数据缩小不逐一退费；无额度转移；QEMU 只覆盖模式 0 首次启动单次超额，未注入 16 域/64 预留耗尽；`add_committed`/禁用模式未建模；R5 工作树的终态恒等式/责任域测试属 I/O 账本，不扩展 `SpaceQuota` 模型 |
| 块 I/O 在途字节+请求数：提交前准入、完成/失败/取消退费、租约归零、错误分类 | 7-C-S §4；DG-3-4；驱动死亡契约「盘侧容量边界」 | 仅通用计数 `Formal.Quota`（13 定理）/`Formal.QuotaPool`（16 定理）；**无块租约状态机模型**（租约 id、`admit_block`/`settle_block`、`FailStopped` 未建模） | `prima-runtime/src/device/quota.rs`：`IoQuotaLedger:321`、`admit:399`、`reclaim_domain:505`、`admit_block:1217`、`settle_block:1226`、`KERNEL_DOMAIN:26`；`prima-user/src/disk_service.rs`：`with_io_quota:42`、`admit_block:131`、错误分类 `:139`/`:258-264`、`settle_block:247` | 宿主 `disk_service` 配额反例与 `driver_recovery` 25 项（报告 93 passed 含 driver-death）；QEMU `Q7C\|block=1` 20 次；生产常量 64 租约槽 < 每域 4096 请求（[容量报告](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)）；R5 报告 host `device::quota` 12、`dg3_capacity_reconciliation` 4、`disk_service` 5 项 | 同域拒绝/他域准入、失败/取消释放、请求维独立耗尽、在途归零、不锁存租约表满；限制：生产 4096 请求与全局 16384 在 64 槽下不可达；`disk_service` 对四类配额错误统一 `ctl+20=1`（报告复查仍如此）；按 Task cookie 而非 Process 能力空间计费；超时终态归类待裁决；`DiskBytes` 4081 笔先于 4096 请求；未建模租约状态机；R5 生产首个限制点仅 host 证明（QEMU 未跑） |
| 网络带宽：发送方向在途线字节+报文、SENDTO_BEGIN 快照/退出清理、真实 virtio-net 计量 | 7-C-S §5 | 通用 `Quota`/`QuotaPool` 计数；**无 `NetworkQuota` 模型**（`NetworkCharge`/`payload_bytes`/`is_consistent` 未建模） | `prima-runtime/src/device/quota.rs`：`NetworkQuota:889`、`NetworkCharge:843`、`reserve:964`、`reserve_with_payload:974`、`release:1076`；`prima-user/src/network.rs`、`user/drivers/src/net.rs`、`prima-user/src/net_probe.rs` | QEMU `test-virtio-net` 两轮：既有 `NET\|` 行 + `NET\|qreject=1;qbp=1;qreset=1;qstale=1`、`qsettled=380,320,5`、`qreleased=76,1`、`qinflight=0,0`、`qconsistent=1`（[容量报告](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)）；QEMU `Q7C\|net=1` 2 次（内存 UDP）；宿主 `prima-drivers`/`prima-user` 测试；R5 报告新增 `overdrawn`/终态断言 | 同域 3 字节/1 报文争用、他域可预留、取消后重试、退出无在途；真实 NIC 发送背压；限制：接收方向未计费；TX 最多 4 帧/6104 字节远低于生产 1 MiB/4096；`NetworkCharge: Copy` 复制后重复结算由 `overdrawn`/`is_consistent` 检测而非拒绝；无生产转移 API |
| Task/能力/页/会话/审计等既有配额与全局上限 | DG-3/STAB-4 | `Formal.Quota`（13）/`Formal.QuotaPool`（16）计数守恒与局部隔离；假设抽象统一计数、无生产并发/所有权转移 | DG-3 账本实现与既有探针（7-C/7-D 报告） | 既有 host/QEMU 探针；本片未重跑 | 局部耗尽隔离他域、全局耗尽不伪装域隔离；多域合计可占满全局（公平/保留缺口）；每启动 1280 项能力历史不可回收（DG-5 报告限制） |

### 3. 撤销

| 关键性质 | COSIR 条款与操作 | Lean 模型、定理与假设 | 生产实现（`9e5e189` 行号） | 机器检查（引用） | 故障反例/限制 |
|---|---|---|---|---|---|
| 能力子树撤销/丢弃：根与后代失效、HeldBy 位置删除、子树外不变、原子与幂等、结构能力不可 drop、不传播到子项 | §4.5 `cap_drop`、§4.7 撤销边界（探索）、§6.2 失败原子、§4.2 派生树 | `Formal.Revoke`（36 定理，可执行 `descB` 燃料 `c+1`）：`revoked_caps_desc`、`revoked_loc_outside`、`revoke_fail`、`revoke_idempotent`、`revoke_preserves_wf`、`revoke_sequence_preserves_wf`；`Formal.Drop`（10）：`drop_clears`、`drop_keeps_caps`、`drop_does_not_propagate`、`drop_structural_fails`、`drop_wrong_holder_fails`；`Location` 8、`Move` 15、`Container` 18、`Subscription` 40、`Audit` 21、`AuditQuery` 23。假设：Bootstrap host 参考模型、父 CapId 严格递减、保留 InMessage/InNamespace 位置、无并发/审计载荷/容器生命周期等价性 | `arch/x86_64/kernel/src/bootstrap.rs`：`drop_capability:5591`、`drop_capability_inner:5596`、`retire_capability:5638`、`revoke_capability:8144`、`task_destroy:8935`、`ns_destroy:6928` | 宿主 `bootstrap.rs` 反例（`revoked_message_token_is_delivered_without_resurrecting_authority` 等，见 7-D 报告）、x86_64 workspace 通过（7-D 复测引用）；`Checks/Revoke.lean`、`Checks/Drop.lean` 等在 CI formal 元组；QEMU `test-revoke` 两轮十次死会话回收（7-D） | 重复 drop 幂等、根存活、错误所有者拒绝、消息旧 token 不复活；`ns_destroy` 活动 Capability 只删位置不收槽（**已知偏差 `ISSUE-REVOKE-CONTAINER-001`**，`lean/README.md` 纠偏与有界对齐）；§4.7 无用户 `cap_revoke`；不证明并发撤销 |
| 槽 generation、容器句柄、Task cookie 代次、会话 client 完整 cookie、死亡清出前拒绝新 cookie | §4.5/§11.8 位置保留、STAB-3 退休身份 | `Formal.Incarnation`（`lean/Formal/Incarnation.lean`，14 定理；`Checks/Incarnation.lean` 审计 12）：`alloc_check`、`freed_handle_rejected`、`free_other_slot_preserved`、`free_idempotent`、`free_then_alloc_no_revival`、`container_release_keeps_token`、`spawn_valid`、`reused_task_id_rejects_old_cookie`、`valid_unique_generation`、`register_rejects_new_cookie_while_old_present`、`register_after_death_retires_old_cookie`、`select_client_requires_cookie`；**未直接列入 Checks 的 2 条**：`freeSlot_at_live`、`alloc_slot_generation`。假设：单槽函数表、`spawn` 传入任意新 generation、无表容量/owner 槽/审计/Gate/TLB/DMA/并发 | `arch/x86_64/kernel/src/bootstrap.rs`：`CapabilitySlotTable:1756`、`alloc:1803`、`free:1825`（generation 耗尽置 0 在 `:1833`）、`check:1841`、`task_cookie:12297`、`create_with_entry:1190-1228`（全局 `next_generation` 见 `:1109,:1144,:1198,:1202`）、`check_fork_inner:13038`（`next_generation > u32::MAX` 拒绝在 `:13046`）；`kernel/src/handle.rs:83` `next_generation`；`prima-user/src/sessions.rs`：`MAX_CLIENTS` 值 18（`:5`）、`MAX_OWNERS` 值 32（`:6`）、`MAX_SESSIONS_PER_PROCESS:8`（`:8`）、`client:46`、`register:68`；`user/services/src/service.rs:1473-1509` 死亡会话回收扫描；`prima-user/src/driver_recovery.rs:400` `new_instance_identity`、`:421` `bind_authorized_instance`；`prima-user/src/lib.rs:951` `DriverSupervisor::bind_instance`、`:1512` `begin_revocation_targets`、`:1581` `confirm_revocation_cpu`、`:1625` `confirm_revocation`（目标 CPU 未全确认返回 `RevocationPending`） | `Checks/Incarnation.lean` 12 条公理审计（CI formal）；宿主 `sessions.rs:300 same_task_id_new_generation_requires_dead_client_retirement`、`bootstrap.rs:15914 reused_task_id_gets_a_new_incarnation_cookie`、`handle.rs:129 next_generation_stops_at_exhaustion`；QEMU `test-revoke` 两轮十次死会话回收；7-D 敏感实验失败 `S9REVOKE\|case=session_slots;status=60`；Rattle `check_handle_refinement.py --mutation-test`；R3/R4/R6 host 93 passed（supervision 33、driver_recovery 25）含 2/4 核策略矩阵与旧 cookie/旧 epoch 拒绝 | QEMU 敏感反例证明确实需要退休扫描；`Formal.Incarnation` 受限：生产用全局递增计数器保证同 id 新 generation，模型假设任意不同 gen；生产 `register` 还检查 id 范围/非零 generation/每进程上限/owner 槽（`sessions.rs:64,77,91`）；`freeSlot` 单槽模型不证明整表最小槽策略与保留区间；owner 31 槽耗尽仅 host；R6 为 host 2/4 vCPU 策略矩阵，**不是 QEMU 多核机器证据**；内核逐核 shootdown 未改（7-B）；无多 CPU 同时撤销的机器矩阵 |
| TLB/CPU 映射撤销：清叶→目标集→确认→才回收帧/根；未确认有界失败不跳过 | §7.2/§7.3 `memseg_map/unmap`、§8.2 `task_destroy` | `Formal.Tlb`（31 定理）：每 Task 缓存、命中/未命中、显式失效、新鲜性保持；`Formal.Memseg`（28）：双视图、W6 帧 owner、失败原子性。假设：抽象无 4 级页表/SMP shootdown/真实 PTE | `arch/x86_64/kernel/src/tlb.rs`（`shootdown_range:349`、`service_pending:291`）；诊断 `arch/x86_64/kernel/src/diagnostics/shootdown.rs:110,115`（`retire_safe`/`replace_order`）；`arch/x86_64/probe/src/shootdown_probe.rs:12,17`；bootstrap 映射/回收；监督模型 `lib.rs` `CpuRevocationTargets:665`、`MAX_DRIVER_CPUS:521` | `Checks/Tlb.lean`（31）、`Checks/Memseg.lean`（28）在 CI formal；x86_64 workspace 通过（7-D 复测引用）；QEMU `test-shootdown` 2/4 vCPU 各两轮（7-D 复测引用）；`test-smp-stress` 2/4 vCPU TLB 已确认=发起计数（[7-B 报告](2026-12-20-stage7-7b-smp-runtime.md#补齐空闲回收后的验证)）；R6 host 矩阵 | `retire_safe==1`、`replace_order==rounds` 见证；延迟确认触发保护；限制：2/4 vCPU 仅消费者确认计数，不构成任意并发撤销/提交压力；模型不覆盖 shootdown 与 4 级页表；R6 host 的 `CpuRevocationTargets` 只验证策略门控，真实目标 CPU/内核逐核确认未跑 QEMU |
| DMA/设备：旧 IOVA 拒绝、重复注销 NotFound、复位确认前不释放缓冲、无 IOMMU 时移交不可分配属主标记；独立 worker 接管证据层与旧段结算/隔离终态 | COSIR 不建模；7-D 完成点表「设备/DMA」、7-F 约束、驱动死亡截止契约、监督契约 | `Formal.DmaQuiesce`（17 定理，见 §5.4）：完成匹配/旧代次拒绝/未知请求拒绝、停止阶段、超时保留、`release` 仅 `stopped` 且无 pending、复用 `gen+1` 后旧 gen 完成拒绝。假设：单绑定槽、抽象三阶段、Bool 成员判定、`release` 合并释放与同槽复用；不建模 IOTLB/CCMD 寄存器、页哨兵、DMA 映射表、队列容量、并发、超时数值 | `arch/x86_64/kernel/src/iommu.rs`：`MAX_DOMAINS:17`、`MAX_BINDINGS:18`、`Domain:55`、`Binding:62`、`invalidate:379`、`invalidate_context:394`、`invalidate_iotlb:398`、`bind:438/536`（`AlreadyBound:449-455`）、`release_task:494/607`、`map_dma:541`、`unmap_dma:584`；`bootstrap.rs:9264-9269 release_device_state→iommu::release_task`、`:14437 dev_iommu_bind`、`:3971 task_destroy_errno`；`syscall.rs:1173`（`AlreadyBound/InvalidationPending→Again`）；`prima-user/src/driver_recovery.rs`：`ReuseGate:135`、`FlushOutcome:276`、`DmaInvalidationEvidence:287`、`released:300`、`flush_incomplete:311`、`both_flushed:338`、`confirm_from_evidence:364`、`new_instance_identity:400`、`bind_authorized_instance:421`、`begin_takeover:434`、`confirm_takeover:455`、`CompletionGate:721`、`SegmentSlotState:1282`、`GuardSettlement:1294`、`SETTLEMENT_RETRY_LIMIT:1303`、`IsolationOwner:1307`、`SettlementDisposition:1329`、`SettlementRecord:1351`、`SettlementLedger:1373`、`isolate_settlement:1458`、`reclaim:1558`、`settle_guards:1599`、`WorkerDecision:1661`、`worker_activation_decision:1681`、`worker:2043`；`user/drivers/src/block.rs`：`stop_confirm:18`、`prepare:122`、`activate_with_guards:201`、`adopt_old_guard_caps:345`、`open_bound_quiesced:577`、`close_after_takeover:701`、`close_takeover_guards:724`；`user/services/src/servicemgr.rs`：`DRIVER_DEATH_SLOT:437`、`driver_isolate_guards:497`、`driver_death_spawn_worker:534`、`driver_takeover_on_worker_message:567`、`confirm_takeover:692`、`settle_guards:927`、`DRVTAKEOVER\|reclaimed`:936、`on_instance_ready:956`、`SettlementLedger:1354`、`guards.install:1494`、`begin_takeover:1511`、`wait_old_dead:1541`、`new_instance_identity:1585`、`guards.complete:1622`、`guards.reserve:1641`；`prima-user/src/lib.rs:799 DriverSupervisor`（R3/R6 见下） | `Checks/DmaQuiesce.lean` 17 条审计（CI formal）；宿主 `driver_recovery.rs` 25 项、`lib.rs` supervision 33 项、报告 `prima-user --features driver-death --lib` 93 passed；QEMU `test-iommu` 两轮双盘、`test-storage` 24 条、`test-boot-disk`、`test-driver-death` 两轮 13 条见证（9 `DRVDEATH\|` + 4 `DRVTAKEOVER\|`，[驱动死亡报告](2026-12-26-driver-task-death-recovery.md)）；报告记录 `prima-drivers --features driver-death --lib` 7 passed | 旧 IOVA 返回匹配完成且整页哨兵不变、重复注销 NotFound、复位后再次提交失败；CCMD 卡住保留绑定/BDF 且另一上下文未动；`DmaQuiesce` 锚：未确认 `release=none`、旧 gen 完成后被拒；限制：模型无细化到 Rust/硬件；`DmaInvalidationEvidence` 两项失效在真实用户态仍是同一观测合取（host `flush_incomplete` 分别延迟不代表硬件分别读取），无 QEMU 分别延迟 CCMD/IOTLB 注入；`SettlementLedger` 终态/3 次续做/`DetachedWorker` 归属仅 host，无 QEMU 强制终止 worker/管理器死亡最终释放证据；Ready 仅探针完成；真实迟到 DMA 写入未调度；见 §5.4 |
| 重启重新授权：新实例显式注册、旧 cookie/fd/OPEN 失效；WAL/请求去重/Unknown/Gate 授权丢失 | §4.6 位置移动、§6.2 原子、§13 审计；DG-2/DG-5 | `Formal.Incarnation`（cookie/session 部分）；`Formal.Subscription`（40：失去最后 `ExcSubscribe` 原子终止）；`Formal.Audit/AuditQuery`（44） | `arch/x86_64/kernel/src/gate.rs`（`gate_attach:827`、`gate_wait:1188`、`gate_reply:1415`、`gate_abort:1488`，授权丢失清请求/等待见 7-D 报告）；`bootstrap.rs` 任务销毁、`release_device_state`；`node` Store 恢复；`lib.rs:1501/1512/1625` 撤销在飞/目标 CPU 门控与确认；`ServiceReadyGate:1212` host 模型 | 宿主 gate 授权丢失测试（7-D 报告）；driver-death 宿主 `revocation_in_flight_blocks_bind_and_old_permission_never_revives`、R6 撤销/重绑矩阵；QEMU `test-restart` 14 用例、`test-crash-points` 6 用例、`test-async` 13 用例（7-D/7-G 报告引用）；`Checks/Subscription.lean` 等 | 旧 fd/OPEN 返回 `ESTALE`/失败；新 cookie 不含旧授权；限制：审计载荷完整性与并发未建模；会话 owner 槽耗尽未在 QEMU 验证；R6 host 无真实多核并发执行 |

### 4. 恢复

| 关键性质 | 契约与操作 | Lean 模型、定理与假设 | 生产实现（`9e5e189` 行号） | 机器检查（引用） | 故障反例/限制 |
|---|---|---|---|---|---|
| WAL 追加/前缀/压实双 bank/ACK 水位/重开/字节级扫描与记录编码；请求去重、`Unknown` 不重放、对账 | DG-5 协议；WAL 段访问契约 | `Formal.RecoveryWAL`（1162 定理，波次 1–45）；`Formal.RecoveryDedup`（27：pending/done、重复 begin/complete 拒绝、已完成重放空操作）；`Formal.RecoveryUnknown`（11：仅 unknown→done、查询映射）。假设：手工字节映照/固定容量数值、无断电扇区/fsync/Rust 自动细化 | `prima-runtime/src/recovery/batch.rs:38` `BatchPhase`；`requests.rs:132` `RequestLog`、`admit:470`、`effect:514`、`complete:550`、`unknown:582`、`query:620`、`acknowledge:312`、`compact_into:384`；`switch.rs:33` `SwitchControl`、`compact_and_publish:165`、`attach_active:213`；`reconcile.rs:35`；`client.rs:57` `decide`、`:79` `decide_class`、`:113` `classify_request_page`、`:188` `MAX_RECOVERY_SKIP`、`:196` `recovery_skip_target(next_seq, completed)`、`:236` `QueryTracker`、`:343` `resolve`；`libos/linux/src/linux_store.rs:650 receive_store`、`:1275 resolve_pending`、`:1385/:1706` 快进检查、`:1676 exchange_v2`；`prima-runtime/src/async_batch.rs:194 Producer`、`:216 next_publish`、`:236 commit_publish`、`:250 rollback_publish`、`:273 adopt_completion`；host R4 模型 `driver_recovery.rs:863-1270`（`DynamicApp:863`、`RecoveredRequest:910`、`RequestOutcome:925`、`PersistentRecoveryState:947`、`ServiceIdentityRecord:1003`、`RecoveryService:1014`、`ServiceReadiness:1196`、`ServiceReadyGate:1212`） | `Checks/RecoveryWAL/Dedup/Unknown.lean` 在 CI formal；宿主 `shared_crash_window` 20 项（G7 报告引用）；`recovery_continuation` 3 项；R1/R2 宿主 `recovery_client` 10 项（[R1/R2 报告](2026-12-26-stage7-recovery-r1-r2.md)）；R4 host 模型 4 项新增（总 93 passed、`driver_recovery` 25）；QEMU `test-crash-points` 6 用例两轮、`test-restart` 14、`test-async` 13、`test-manager-recovery` 15、`test-boot-disk`（7-G 报告引用） | `Unknown` 禁止重放；重复 begin/complete 拒绝；日志重放为空操作；五窗口受理前/Effect 后/Result 后查询与副作用；限制：不覆盖整机断电持久、默认 LibOS 客户端恢复会话、Gate 稳定请求身份、多组件并发崩溃/恢复中再崩溃；**未在 Lean 建模**客户端快进/`recovery_skip_target`（R1 已改按实际跨度）、`Producer` 事务化/尾指针/通知失败（R2 已改）、`receive_store` 有界等待（R2 已改）、R4 host 协议模型；R1/R2/R4 均未运行 QEMU，R4 明确非真实动态 ELF/TLS 执行 |
| 监督者重启预算/截止期限/指数退避/epoch 耗尽有界停止、成功后重置连续失败 | DG-5-1 监督者协议；DG-5-4 预算 | `Formal.Supervisor`（36 定理）：`onFailure_restart`、`onFailure_giveUp_state`、`onFailure_exhaustive`、`onFailure_epoch_ge/le_max`、`onFailure_restarts_le`、`onFailure_restart_delay_bounds`、`onSuccess_clears_streak`、`runFailures_budget` 等。假设：纯策略状态机；`delayOf` 用 `Nat` 加 `min(max)` 表达 u32 饱和（`max_delay ≤ u32::MAX` 时与 host 一致）；不创建 Task、不持段、不与内核交互、不建模机器字回绕 | `prima-runtime/src/recovery/supervisor.rs`：`RestartPolicy:17`、`RestartDecision:64`、`GiveUpReason:72`、`Supervisor:83`、`on_success:112`、`advance_epoch_to:120`、`on_failure:129`；`prima-user/src/lib.rs:108 ManagerSupervisor`、`:392 SupervisorLoop`、`:434 tick`、`:799 DriverSupervisor`（`MAX_DRIVER_SLOTS:518`、`MAX_DRIVER_CPUS:521`、`MAX_DRIVER_AUDIT:525`、`CpuRevocationTargets:665`、`pending_settlement:888`、`resources_reusable:897`、`bind_instance:951`、`on_instance_death:1063`、`on_manager_death:1142`、`confirm_device_stopped:1191`、`confirm_dma_invalidated:1215`、`fail_takeover:1279`、`poll:1306`、`on_instance_ready:1338`、`route_request:1370`、`complete_request:1458`、`begin_revocation:1501`、`begin_revocation_targets:1512`、`confirm_revocation_cpu:1581`、`confirm_revocation:1625`、`revocation_targets:1669`、`settle_deadline_ms:1679`） | `Checks/Supervisor.lean` 36 条审计（CI formal）；宿主/QEMU 监督者崩溃、重启预算、段移交失败释放（7-G 报告引用）；`Supervisor::advance_epoch_to` host 测试；R3/R6 host 93 passed 含预算耗尽/撤销目标/审计矩阵 | 退避 10/20/25 后 `GiveUp(RestartsExhausted)`、epoch 停 4；首失败起 100 ms 截止；`u32::MAX` 直接 `GiveUp(EpochExhausted)`；六次失败串最多 3 次重启；限制：真实监督 Task 启动、段所有权交接与失败注入靠 QEMU，无 Lean 模型；`DriverSupervisor` 超时/撤销/预算/审计/`CpuRevocationTargets`/`SettlementLedger` 仅 host 状态机，非 SMP 机器证据 |
| Store 崩溃/恢复配额对账：零引用用户 Segment 回收、审计满/帧释放失败不回收、预算耗尽有界停止 | DG-5 恢复协议；DG-0 资源生命周期；DG-5 回收报告 | **无专门 Lean 模型/定理**（配额模型不含 Segment 引用计数回收；`Formal.Memseg` 抽象帧 owner 不覆盖孤儿回收策略）；仅实现+host 反例 | `bootstrap.rs:10864 orphan_segment_slot`、`:10884/:10888 reclaim_orphaned_segments(_with)`；触发点 `drop_capability_inner`/`revoke_capability`/`drop_task_capabilities`/任务销毁收尾（`:5632`、`:8171`、`:9416`）；`release_device_state` 的 DMA quarantine（`:9266-9268`、`:4345-4354`） | 宿主 `bootstrap.rs:19659 orphan_segment_reclamation_destroys_unreferenced_user_segment`、`:19717 orphan_segment_slot_requires_no_capability_mapping_or_exec_mark`；QEMU `test-crash-points`/`test-restart`/`test-manager-recovery`/`test-async` 回归（DG-5 回收报告） | 修复前第 3 次 Store 重建失败 `EAGAIN`（全局 64 对象配额泄漏）；修复后审计满/释放失败保留对象且不追加无记录事件；限制：每启动 1280 项能力历史不可回收；30 次快速崩溃循环第 6 次重建未完成自报（根因未单独定位）；无断电持久、无默认客户端恢复；管理器本地 `SettlementLedger` 失败/管理器死亡后的旧段归属不在此内核孤儿回收覆盖内（隔离 worker 仍持 DMA 登记/cap） |
| 驱动任务死亡/停止确认/迟到完成拒绝/资源复用 | 7-D 完成点表；7-G 驱动恢复矩阵；7-F 设备约束；驱动死亡截止契约；驱动实例监督契约 | `Formal.DmaQuiesce`（见 §5.4）；`Formal.Incarnation`（cookie）；`Formal.Supervisor`（预算）；**DriverSupervisor/GuardSettlement/SettlementLedger/worker/R4 模型无 Lean 模型** | `prima-user/src/driver_recovery.rs`：`ReuseGate:135`、`DmaInvalidationEvidence:287`、`confirm_from_evidence:364`、`new_instance_identity:400`、`bind_authorized_instance:421`、`begin_takeover:434`、`confirm_takeover:455`、`classify_late_completion:508`、`CompletionGate:721`、`GuardSettlement:1294`、`SettlementLedger:1373`、`settle_guards:1599`、`WorkerDecision:1661`、`worker:2043`、`takeover_expired:1714`；`prima-user/src/lib.rs:799 DriverSupervisor`（R3/R6 方法见上）；`user/services/src/servicemgr.rs:437-978`、`:497/516/534/567/692/927/956/978`、`:1354/1494/1511/1541/1585/1622/1641/3083`；`user/drivers/src/block.rs:122/201/345/577/701/724` | 宿主 `driver_recovery.rs` 25 项、supervision 33 项、报告 93 passed；QEMU `test-driver-death` 两轮 13 条见证（[报告](2026-12-26-driver-task-death-recovery.md)）；`Checks/DmaQuiesce.lean`；R3/R4/R6 报告（host-only） | 旧 IOVA 拒绝、复位后再次提交失败、复用描述符头拒绝旧票据；**9e5e189 已补**：`FlushOutcome` 分离 context/iotlb 门控、`settle_guards` 3 次界内续做、`SettlementLedger` 归属/终态（Manager/ManagerWithWorker/DetachedWorker）、`WorkerDecision` 固定存活管理器许可、R4 host 模型（`ServiceReadyGate` 区分 ProbeEnd/ServiceReady）、R6 host 2/4 核矩阵；**仍缺**：Ready 仍仅探针完成/无外部服务请求（R4 模型未接 QEMU）、CCMD/IOTLB 分别延迟的 QEMU 注入、QEMU 强制终止 worker/管理器死亡最终释放、真实迟到完成/物理在途写排空、R4 真实动态 ELF/TLS 同镜像续行、R6 QEMU 2/4 核矩阵 |

## 五、四个关键模型的证明范围与生产路径对照

### 5.1 `Formal.CpuQuota`

- **模型与检查**：`lean/Formal/CpuQuota.lean` 定义 `State{usedA,usedB,budget,chargedA,chargedB}`、
  `WellFormed := usedA ≤ budget ∧ usedB ≤ budget`、`throttledA/B := budget < used`、
  `chargeA/B`、`refill`。17 条定理全部由 `Checks/CpuQuota.lean` 17 条 `#print axioms`
  审计，已入 `scripts/ci.py:139-149` formal 元组；`lean/README.md` 记 17 条，无 `sorry`。
- **生产对应与已覆盖**：`kernel/src/quota.rs` `throttled`（`:88`）严格条件
  `slot.used > budget_ns`（`:95`）与模型 `budget < usedA` 同构；`charge`（`:113`）单次计入允许
  超额并由 `used > budget` 判定；`refill` 对应新 epoch 时槽 `epoch != epoch` 清零
  （`:142-146`）以及 `used()` 返回 0（`:79-85`）。调度侧 `preempt_tick`
  （`preempt.rs:206`）取 `task_domain`/`tick`（`:231-232`），选择时过滤
  `!task_throttled`（`:234`）对应 `pick`/`throttled_A_other_domain_runs`。`probe_cpu_quota`
  （`arch/x86_64/kernel/src/quota.rs:66`）只验证独立账本，不证明运行期计费；运行期由
  7-C 2026-12-26 的 `metered`/`timers`/停放恢复计数覆盖。
- **未覆盖的生产路径**：
  1. 内核域 0 豁免（`quota.rs:89-91`）未建模（模型只有用户域 A/B）。
  2. 32 槽动态域表、复用过期槽、以及**表满且全部活跃时任何未登记域返回节流**
     （`quota.rs:97`）未建模。
  3. `charge_interval`（`:103-109`）把跨周期区间裁剪到当前 epoch 并只把区间外部分计入
     `charged_ns`；模型只有显式 `refill` 与整段 `chargeA n`。
  4. u64 饱和加减、`epoch` 除零回退、TSC→ns 换算、`task_domain` 能力空间映射。
  5. 并发：`charge_interval` 注释（`:100-102`）要求调用方串行化跨 CPU 墙钟；模型单线程；
     SMP 多核计费掩码仅 QEMU 计数覆盖；R7 `--compare` 只校验样本与描述性统计，不是
     Lean/形式化证明。
- **需要补模型 / 只能靠测试或 QEMU**：动态域表/豁免/区间裁剪可扩展 `Formal.CpuQuota`
  或新增调度器抽象；时钟漂移、缺页与中断开销、真实并发交错只能靠 host 测试与 QEMU
  （或未来细化证明）证明。

### 5.2 `Formal.Incarnation`

- **模型与检查**：`lean/Formal/Incarnation.lean` 14 条定理；`Checks/Incarnation.lean`
  12 条 `#print axioms`，**未直接审计** `freeSlot_at_live`（:58）与
  `alloc_slot_generation`（:78）；这两条被已审计的 `free_then_alloc_no_revival`
  （:105）使用，若有 `sorry` 会在父定理公理链中暴露，但严格列表审计不完整。
  `Checks/Incarnation.lean` 已在 CI formal 元组（`scripts/ci.py:139-149`）。
- **生产对应与已覆盖**：`CapabilitySlotTable::alloc/free/check`
  （`bootstrap.rs:1803/1825/1841`）的单槽 generation 语义与 `freeSlot`/`alloc`/`check`
  同构（包含 generation 耗尽置 0 退役路径 `free:1833`，模型用 `freeSlot_at_live` 只
  表达正常加一，未建模 `u32::MAX` 退休）；`Handle::next_generation`
  （`kernel/src/handle.rs:83`）另有 Aeneas 细化 `Refinement/Handle.lean`（5 条定理，
  含 `source_release_generation_refines` 以抽象释放成功为前提、`source_successor_no_revival`；
  变异与过期输入检查见 §7）。Task cookie `(generation << 32) | id`
  （`bootstrap.rs:12297-12301`）、`create_with_entry`（`:1190-1228`）与
  `task_cookie` 的 live 过滤对应 `spawn`/`valid`；`Sessions::register`（`sessions.rs:68`）
  的旧 cookie 占用拒绝（`:77-82`）与 `client()` 完整 cookie 比较（`:46-55`）对应
  `register_rejects_new_cookie_while_old_present`、`select_client_requires_cookie`；
  死亡扫描 `service.rs:1473-1509` 对应 `clearClient`+`register_after_death_retires_old_cookie`；
  `DriverSupervisor::bind_instance`（`lib.rs:951-1030`）拒绝旧/退休完整 cookie 与 0 cookie，
  `new_instance_identity`（`driver_recovery.rs:400-417`）要求新 worker cookie 同时不同于
  旧实例与管理器，对应 R3/R4/R6 host 测试（93 passed）。
- **未覆盖的生产路径**：
  1. 生产 generation 是 Task 表**全局单调计数器** `next_generation`（`:1109,:1144,:1198,:1202`；
     `check_fork_inner:13038` 检查 `> u32::MAX` 后拒绝创建，`:13046`），模型 `spawn`
     接受任意 `gen` 且定理假设 `oldGen ≠ newGen`；未证明计数器单调性推出同 id 旧新
     generation 不同，也未证明 `u32::MAX` 前界。
  2. Task 表容量 `MAX_TASKS`、tombstone/dead 位与 `is_live`、`remove`/重建流程。
  3. 会话表 `MAX_CLIENTS=18`（`sessions.rs:5`）、`MAX_OWNERS=32`（`:6`）、每进程 8 会话
     （`:8`）、owner 槽 0 保留（`:64`）、`register` 的 id 范围/非零 generation/进程限制/
     owner 分配（`:68-91`），`client()` 还要求 owner 存活且 `owner.cookie == client.process`
     （`:46-55`）。
  4. 单槽模型不证明整表最小槽/保留区间选择策略（`alloc:1803-1821`）。
  5. Gate 授权、审计、TLB/DMA 耦合与并发撤销；`DriverSupervisor` 撤销目标/资源 epoch
     仅由 host 状态机覆盖（R6 `CpuRevocationTargets`，2/4 CPU 参数矩阵，非 QEMU）。
- **需要补模型 / 只能靠测试或 QEMU**：计数器与表容量/owner 槽/并发可补抽象状态机；
  整表 Rust 细化可扩展 Aeneas 范围；QEMU 只覆盖死会话回收敏感反例与 owner 耗尽 host。

### 5.3 `Formal.SpaceQuota`

- **模型与检查**：`lean/Formal/SpaceQuota.lean` 44 条定理（含 19 条列表引理），
  `Checks/SpaceQuota.lean` 44 条 `#print axioms` 全覆盖，在 CI formal 元组
  （`scripts/ci.py:139-149`）。`WellFormed` 约束每非 K 域 `committed+reserved ≤ perDomain`、
  全局 `totalCommitted+totalReserved ≤ globalLimit`、预留 id 唯一且 `< nextId`。
- **生产对应与已覆盖**：`SpaceQuota`（`quota.rs:1363`）`reserve:1427` 先全局
  后每域，内核域 `KERNEL_DOMAIN=0`（`:26`）跳过每域上限；失败路径在修改账目前返回；
  `commit:1504` 仅当 `actual <= reserved` 且回退预留余额；`abort:1527` 释放并计
  `abandoned_reservations`；`free:1591` 按 `min(domain committed, global committed)`
  截断；`reclaim_domain:1611` 只清该域预留、保留已提交；`idle_domain:1638` 复用空域。
  对应定理集合见 §2。
- **未覆盖的生产路径**：
  1. `enabled` 禁用模式与 `SpaceCharge{active:false}`：禁用时 `reserve` 返回 inactive
     `Ok`，`commit`/`abort` 对 inactive 直接 `Ok(())`，模型无此状态。
  2. **`add_committed`（`:1545-1587`）**：无对应模型操作/定理；RedoxFS
     `enable_space_quota` 扫描基线后调用 `add_committed(KERNEL_DOMAIN, baseline)`
     （`fs/redoxfs/src/lib.rs:304`），是生产实际路径。
  3. u64 `checked_add` 溢出到 `GlobalExhausted`/`DomainExhausted`，模型用 `Nat` 无溢出；
     `next_id += 1` 回绕未处理/未建模。
  4. 域槽 16、预留槽 64、`DomainTableFull`/`ReservationTableFull`、`idle_domain`
     复用空域；域表复用会重置旧域统计。
  5. 并发：`SpaceQuota` 以 `&mut` 串行使用（RedoxFS 单线程服务/锁），模型不证明同步；
     无转移 API（与 7-C 契约一致；R5 的 I/O 账本终态恒等式/转移计数不在此模型）。
  6. RedoxFS 计费口径：`block_bound` 保守上界、`Node::blocks()` 元数据、最后 close
     回收时机、重命名/删除不逐一退费、对象创建域快照（7-C-S §3）。
- **需要补模型 / 只能靠测试或 QEMU**：禁用模式、`add_committed`、溢出与容量上限可在模型
  扩充；RedoxFS 事务/块统计和 QEMU `test-storage` 只能靠实现测试与 QEMU；当前 QEMU
  仅模式 0 首次启动 `Q7C|space=1`，未覆盖 16 域/64 预留耗尽与多轮崩溃恢复。

### 5.4 `Formal.DmaQuiesce` 与 `9e5e189` 生产路径

- **模型与检查**：`lean/Formal/DmaQuiesce.lean`：
  `Binding{gen : Nat, phase : active|stopping|stopped, pending : List Nat}`；
  `complete b gen req` 仅当 `gen == b.gen && has req b.pending` 才接受并删除请求；
  `beginStop` 保留 gen/pending；`confirmStop` 仅 `stopping→stopped`；`release` 仅
  `stopped ∧ pending = []` 时返回 `{gen+1, active, []}`。17 条定理全部由
  `Checks/DmaQuiesce.lean` 17 条审计，在 CI formal 元组（`scripts/ci.py:139-149`）。
  `lean/README.md` 明确边界：不建模 IOMMU/IOTLB 硬件、页哨兵、DMA 映射表、设备队列容量、
  并发交错、超时数值与重试计数；`release` 合并释放与同槽复用。
- **内核 IOMMU 路径（`9e5e189`，内核未改）**：
  `arch/x86_64/kernel/src/iommu.rs` 的 `release_task`（`:494-532`）查找域（否则
  `Ok(false)`）；必要时等待 GSTS_TES 并置 `enabled=true`（`:498-510`）；清该 task 绑定的
  上下文表项（`:512-517`）；随后 `if self.enabled { invalidate_context(self)?;
  invalidate_iotlb(self)? }`（`:518-521`）；只有两项均 `Ok` 才清 BDF 绑定（`:522-526`）并
  销毁域页表（`:528-530`）。`invalidate`（`:379-392`）等待忙位清除、写命令、再等忙位并
  `check_global_flush(status, shift)` 要求编码 `01`（`:371-377`）；`invalidate_context`
  检查 CCMD 位 59（`:394-396`），`invalidate_iotlb` 检查 IOTLB 位 57 并带 CAP.DRD/DWD
  drains（`:398-405`）。在 BDF 仍绑定时 `bind` 返回 `AlreadyBound`（`:449-455`），
  syscall 映射为 `Errno::Again`（`syscall.rs:1173`）。`bootstrap.rs:9264-9269`
  `release_device_state` 调用它；失败时映射为 `TaskError::CapacityExceeded` 并提前返回，
  不执行 `dma.remove_task/quarantine_task` 与 `mmio.remove_task`（`:9266-9270`），
  `task_destroy_errno` 把 `CapacityExceeded` 映射为 `EINVAL`（`syscall.rs:3961-3975`）。
  这里没有 `(generation, request)` 完成校验或 pending 请求列表；它对应模型
  “停止/失效确认后才释放绑定”的外层约束，而非 `complete`/`release` 函数。
- **用户态证据/门控（`9e5e189`）**：
  1. `FlushOutcome`（`driver_recovery.rs:276`）区分 `Pending/Completed/Failed`；
     `DmaInvalidationEvidence`（`:287`）含 `old_instance_dead`、`binding_released`、
     `pending_observed`、`context`、`iotlb`；`released()`（`:300`）填两项 `Completed`，
     `flush_incomplete()`（`:311`）保留 `binding_released=false`；
     `context_flushed()`/`iotlb_flushed()`/`both_flushed()`（`:325-340`）要求两项分别
     `Completed` 且绑定已释放。`confirm_from_evidence:364`、`confirm_takeover:455` 用
     `both_flushed()` 与 `stop_readback==0` 门控；重复完整确认在 `AwaitingBind` 幂等
     返回同一 epoch、不重复审计。`begin_takeover:434` 先 `on_instance_death` 阻止旧
     实例；`new_instance_identity:400`/`bind_authorized_instance:421` 拒绝旧/管理器
     自身 cookie；`WorkerDecision:1661`/`worker_activation_decision:1681` 只接受固定
     存活管理器完整 cookie 的 epoch 2 许可（槽复用/旧会话 `ManagerLost`/错误 epoch
     `RefuseEpoch`）。
  2. **证据边界**：真实内核仍只提供“旧任务死 + 同 BDF `dev_iommu_bind` 成功（旧绑定
     释放）”这一用户态观测；`released()` 把两项填 `Completed` 的依据是内核
     `release_task` 仅在两项失效均回报后清绑定。管理器只在核验来源 worker 的 Prepared
     和 guard/pins 后构造它；`pending_observed` 只是重试见到 `Again` 的诊断。
     host 测试分开延迟/失败 `context` 或 `iotlb` 证明门控逻辑与不提前 permit/bind/
     reclaim，**不等于 QEMU 硬件分别读取两项失效结果**；未新增内核寄存器只读 syscall。
  3. **独立 worker 流程**：`worker:2043` 先固定管理器完整 cookie 与消息代次、接收旧页
     隔离列表与启动消息，循环 `Device::open_bound_quiesced`（`block.rs:577`→
     `prepare:122-187`，`dev_iommu_bind:164` 成功才映射 MMIO/停设备并读回，
     `adopt_old_guard_caps:345` 登记旧页诱饵）后发 Prepared；阶段 1 无特性协商/新 DMA
     页/队列/请求。管理器在 `servicemgr.rs:567-980` 处理 Prepared/Done，仅在
     `confirm_takeover:692` 许可且 `bind_instance` 后才发 ACTIVATE；worker 收到后
     `activate_with_guards:201` 激活、判定旧身份迟到完成、读回块 1/0/1/0、
     `close_after_takeover:701`/`close_takeover_guards:724` 关闭/注销 guard 副本，发
     Done。管理器 Done 校验后 `settle_guards:1599`（最多
     `SETTLEMENT_RETRY_LIMIT=3`）调用 `GuardSettlement::reclaim:1558`（注销 caps[0]、
     逐段 destroy+drop，记录 `SegmentSlotState:1282` 与 `failed_step`），输出
     `DRVTAKEOVER|reclaimed=5` 并 `on_instance_ready:956`，随后经 QEMU 调试端口退出
     （`:978`）。
  4. **结算隔离与终态**：`SettlementLedger:1373`/`SettlementRecord:1351` 持久记录旧
     epoch、剩余槽位、已 destroy/drop 计数、最后失败步骤、`IsolationOwner`
     （`Manager`/`ManagerWithWorker`/`DetachedWorker`，`:1307`）与
     `SettlementDisposition`（`Pending/Reclaiming/Settled/Isolated`，`:1329`）；
     `isolate_settlement:1458`/`driver_isolate_guards:497` 在早期失败、Done 未通过、
     续做耗尽或管理器失联时登记隔离终态，不把保留旧段记作已释放。**仍限 host**：
     QEMU 失败路径/终态诊断未运行；管理器死亡时 `DetachedWorker` 终态只记录，不证明
     内核最终释放被阻塞 worker；`SettlementLedger` 为管理器本地内存记录，无持久化/查询
     syscall；`Ready` 仍只表示探针完成（R4 `ServiceReadyGate` host 模型明确区分
     ProbeEnd/ServiceReady，但未接 QEMU/QEMU 动态应用执行）。
- **与模型的对应判断**：`Formal.DmaQuiesce` 的 `complete(gen, req)`/`release` 与
  `DmaInvalidationEvidence`/`confirm_takeover`/worker 阶段机/`SettlementLedger` 之间
  没有细化；内核 `release_task` 的 CCMD/IOTLB 双确认是模型“停止/失效后释放”假设在
  实现中的核心前提，但模型未覆盖寄存器轮询、绑定表保留、DMA 登记/quarantine 与任务
  销毁失败语义。
- **证据与未覆盖**：报告记录 `test-driver-death` 两轮通过（13 条见证有序：9 条
  `DRVDEATH|` + 4 条 `DRVTAKEOVER|`）与 host 93 passed（`driver_recovery` 25、
  supervision 33、`prima-drivers --features driver-death` 7）。仍未覆盖：QEMU 分别
  延迟 CCMD/IOTLB 注入；失败路径 QEMU 串口/终态与强制终止 worker 释放；真实硬件迟到
  写入排空；Ready 外部服务请求/QEMU 动态 ELF/TLS 续行；R6 QEMU 2/4 核撤销重绑矩阵；
  多绑定/多域并发。
- **需要补模型 / 只能靠测试或 QEMU**：把 `StopProof`/`DmaInvalidationEvidence`/
  `DriverSupervisor`/worker 阶段机/`SettlementLedger`/R4 `ServiceReadyGate` 显式建模
  （双确认前置、超时/失败输入、预算/撤销、隔离ownership/终态）；与 `confirm_takeover`/
  块提交路径建立细化或可执行状态机对拍；扩展 `DmaQuiesce` 多绑定/多域/pending 队列与
  超时语义；物理在途写排空、真实 late completion、SMP 并发与硬件 IOMMU 只能靠 QEMU/
  故障注入与未来硬件实验。

## 六、显式假设汇总（按模型）

| 模型 | 显式假设/省略（来自 Lean 文件头与 `lean/README.md`） |
|---|---|
| `CpuQuota` | 两个固定用户域 A/B、离散 `Nat`、无内核域豁免/动态域表/多核 tick/时钟换算 |
| `SpaceQuota` | 三抽象域 A/B/K、`Nat` 无溢出、`IdsUnique` 与 `id<nextId`、无禁用模式/槽耗尽/并发/RedoxFS 块统计；未含 R5 I/O 账本终态恒等式 |
| `DmaQuiesce` | 单绑定槽、三阶段抽象、Bool 成员判定、`release` 合并释放与同槽 `gen+1` 复用；无 IOTLB/CCMD/页哨兵/队列/并发/超时数值；不建模 `DmaInvalidationEvidence`/`FlushOutcome`、`GuardSettlement`/`SettlementLedger`、worker 协议与 R6 CPU 目标门控 |
| `Incarnation` | 单槽函数表、`spawn` 任意新 gen、无容量/owner 槽/审计/Gate/TLB/DMA/并发；不建模 `DriverSupervisor` 资源 epoch/`CpuRevocationTargets` |
| `Revoke`/`Drop`/`Move`/`Container`/`Subscription` | Bootstrap host 参考模型；父 CapId 严格递减、保位置；无并发/审计载荷/容器生命周期等价性；`ISSUE-REVOKE-CONTAINER-001` |
| `Tlb`/`Memseg`/`Cow` | 无 4 级页表/真实 PTE/SMP shootdown/多页原子/授权/异常帧 |
| `Quota`/`QuotaPool` | 统一抽象计数、无生产字段细化/并发/所有权转移 API；R5 新增恒等式在 Rust 账本而非 Lean |
| `RecoveryWAL`/`RecoveryDedup`/`RecoveryUnknown` | 手工字节映照与固定容量数值、无断电扇区/fsync/自动细化；不含客户端快进/`recovery_skip_target`、`Producer` 事务发布/`receive_store` 有界等待与 R4 host 协议模型 |
| `Supervisor` | 纯策略状态机、`Nat` 饱和表示、不创建 Task/不持段/不与内核交互；`DriverSupervisor`/`CpuRevocationTargets`/`SettlementLedger`/管理器死亡后的结算接手不在内 |
| `Audit`/`AuditQuery` | 事件载荷完整性与并发未覆盖 |
| `KernelHandle`/`KernelHandleTable` 与句柄细化 | 单槽/有限表策略；`Handle::next_generation` 细化以抽象释放成功为前提，不覆盖全表选择与机器码 |

## 七、机器检查与证据链（`9e5e189` 核对）

- **Lean Checks**：`scripts/ci.py:139-149` formal 元组列出 21 个 `Checks/*.lean`
  （`Audit` 21、`AuditQuery` 23、`Container` 18、`Cow` 25、`CpuQuota` 17、
  `DmaQuiesce` 17、`Drop` 10、`Incarnation` **12/14**、`KernelHandleTable` 10、
  `Memseg` 28、`Move` 15、`Quota` 13、`QuotaPool` 16、`RecoveryDedup` 27、
  `RecoveryUnknown` 11、`RecoveryWAL` 1162、`Revoke` 36、`SpaceQuota` 44、
  `Subscription` 40、`Supervisor` 36、`Tlb` 31；括号为 `Checks` `#print axioms` 数与
  `Formal` `theorem/lemma` 数）。G7 报告记录本机 `lake build` 退出 0（60 jobs），新增
  `SpaceQuota`/`DmaQuiesce` 公理仅 `propext`/`Quot.sound`；本片未重跑。`lean/README.md`
  的若干计数与实际 `grep` 不一致（`QuotaPool` 15 vs 16；`Memseg` 29 vs 28；`Revoke`
  前文 25 vs 后文/文件 36），属文档漂移，待 lead 校正；不影响本映射的机器检查结论。
- **句柄细化/Rattle**：`scripts/check_handle_refinement.py` 以
  `lean/refinement/toolchain.lock.json` 驱动 Aeneas/Charon，正例审计
  `Refinement/Handle.lean` 5 条定理，`--mutation-test` 把
  `self.generation.checked_add(1)` 改为 `Some(1)` 并期望证明步骤拒绝；G7 报告记录
  正例/变异/过期输入（隔离副本退出 1）结果均符合预期。输入/生成哈希与
  `source-manifest.json` 一致（见「基线与输入」）。变异测试属于 CI formal 步骤
  （`scripts/ci.py:148-149`）。
- **干净候选/证据报告（`9e5e189`）**：
  - [候选部分报告](2026-12-26-stage7-clean-candidate-partial.md) 记录 `3c2cd8b` 六组
    通过（docs/host/lint/formal/domains/linux），formal 23 步含 lake build + 21 Checks
    + 句柄变异；`bios`、`gate`、`gate-audit`、`aarch64`、`smoke` 未在干净候选执行，
    未构包/未 `--verify`，G6 未采集。
  - [缺口审查](2026-12-26-stage7-gap-review.md)记录 205877d 前后的工作区/专项验证
    （driver-death 两轮、iommu-probe、host 79 项等）但各批输入非同一干净候选，不能
    汇总为 CI 结论。
  - [R3/R4/R6 报告](2026-12-27-stage7-r3-r4-r6-takeover.md)（host-only）：93 passed
    `prima-user --features driver-death --lib`（supervision 33、driver_recovery 25）、
    93 default、`prima-drivers --features driver-death --lib` 7、default 6；clippy/
    rustfmt/check 退出 0；**未运行 QEMU/xtask/workspace/docs.py/Lean**。
  - [R5+7-A 报告](2026-12-27-stage7-r5-and-7a-auth.md)：host quota 12、dg3
    11+4+6+4（已按实测更正；`dg3_capacity_reconciliation.rs` 4 项）、
    `disk_service` 5、`prima-user --lib` 93（disk-test 93；R5 当时默认 87）、
    `prima-runtime --lib` 109、`proxy` 9；**未运行 QEMU/xtask/workspace/docs.py**。
  - [R7 报告](2026-12-27-stage7-r7-smp-results.md)：`test_bench_stats` 40、
    `test_smp_curve_variants` 13、`--plan` 退出 0；**60 份 A/B/C/D 日志/B/C/D 样本未运行**。
  - [R8 报告](2026-12-27-stage7-r8-candidate-execution.md)：`test_ci` 41、
    `test_package_evidence` 10、`test_package_cargo_materials` 7、11 组 `--plan` 退出 0；
    **十组/smoke/QEMU/Lean/制品/G6/远端未运行**。
  - [契约对齐报告](2026-12-27-stage7-contract-alignment.md)：仅只读代码/契约核对，无新
    机器证据；三处差异与 spec 补丁建议见该文。
- **宿主/QEMU 计数（引用，不重跑）**：`kernel/src/quota.rs` 3 项、
  `arch/x86_64/kernel/src/quota.rs` 6 项（更正旧 G7 报告“kernel/src/quota.rs 6 项”）、
  `prima-runtime/tests/dg3_space_quota.rs` 8 项、`fs/redoxfs/tests/space_quota.rs` 4 项、
  R3/R4/R6 报告的 93/33/25/7/6 项、R5 报告的 87/93/109/9/12/5 项、R7 40/13 项、R8
  41/10/7 项、R1/R2 `recovery_client` 10 项、`recovery_continuation` 3 项；QEMU
  `test-driver-death` 两轮 13 条见证（报告引用，本片未运行）；x86_64 workspace 通过
  （7-D 复测引用）。
- **`9e5e189` 后状态**：`e4cc9f1` 已更新两份 specs 与阶段跟踪；docs/README 与 catalog
  已登记五份 2026-12-27 新报告。本片未重跑任何构建/测试/QEMU/Lean/docs 检查；verifier
  的只读复核反例已在后续文档修正（R3 失败见证措辞、R5 计数/能力断言）。

## 八、G8 九轨证据索引与独立评审清单

**说明**：下表汇总 `9e5e189` 已提交报告与证据；R3/R4/R6、R5+7-A、R7、R8 的“已覆盖”
均为其报告声明的 host/静态范围，不包含未运行的 QEMU/完整 CI/G6。所有“已覆盖”均保留
原报告范围限制；**本报告不勾选任何条目，组织级独立复核仍是所有轨签署的前置条件**。

### 1. 逐轨索引

#### 7-0 工程底座

- 证据：[干净候选部分验收](2026-12-26-stage7-clean-candidate-partial.md)、
  [CI 回归门](2026-12-26-stage7-ci-regression-gate.md)、
  [CI 加固](2026-12-26-stage7-ci-hardening.md)、
  [R8 十组/smoke/aarch64 预检](2026-12-26-stage7-clean-candidate-gapfix.md)（`74bc26e`）、
  [R8 工具复核/候选 C 矩阵/7-H 绑定清单](2026-12-27-stage7-r8-candidate-execution.md)
  （`9f0d8c7` 实现，报告状态 host-tests-pass-limits）、
  [G6 门槛冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。
- 已覆盖判据：`3c2cd8b` 六组通过（docs、host、lint、formal、domains 17 步、linux
  8 步），formal 含 21 Checks 与句柄变异；`scripts/ci.py` 十组与 `smoke` 定义、证据包
  v2 校验、G6 资格工具修复；R8 修复 aarch64 `qemu_sha256`、覆盖路径版本探测、制品
  模式并新增工作流锁；host `test_ci` 41、`test_package_evidence` 10、
  `test_package_cargo_materials` 7、11 组 `--plan` 退出 0；缺口审查记录工作区专项
  （非干净候选）含 driver-death 两轮/iommu-probe 等。
- 缺口：`bios`、`gate`、`gate-audit`、`aarch64`、`smoke` 未在干净候选执行；十组证据包
  未构建/未 `--verify`；G6 五次干净 runner 基线、2/4 vCPU 基线与数值门槛未冻结（2/4
  vCPU 方法待 7-B 修订）；发布制品/镜像字节绑定未完成；远端 Actions 未运行；R8 的
  候选 C 串行矩阵与 7-H 清单未实跑；本机 G6 `baseline_eligible=false`。
- 复现命令（干净 checkout，PATH 前置 elan/llvm，`LEAN_NUM_THREADS=2`，
  锁定 `PRIMA_LINUX_ELF`）：`python3 -B scripts/ci.py <group> --require-clean`；
  `python3 scripts/package_evidence.py --verify`；`python3 -B scripts/bench_baseline.py
  --runs 1 --out ...`（需按 G6 规格 5 次独立运行）；`cargo xtask lint`、`cargo xtask tcb`；
  `python3 scripts/docs.py self-test/build/check/check --base`。
- 重审触发：任一子轨在候选后改动；`ci.py`/工作流/输入锁/预算调整；镜像或制品字节变化；
  G6 方法/runner/门槛变更；工作树不干净或结果源身份不一致。

#### 7-A 双人格并存

- 证据：[7-A 隔离与白名单](2026-12-19-7a-dual-personality-isolation-whitelist.md)、
  [7-A profile 契约](../specs/2026-12-19-stage7-7a-dual-personality-profile.md)、
  [客户端 identity 服务端授权报告](2026-12-26-stage7-client-identity-recovery-report.md)、
  [R5 容量与 7-A Store 内层授权负例](2026-12-27-stage7-r5-and-7a-auth.md)（含 R5/7-A
  两节，`93c84c9`）、[客户端 identity 契约](../specs/2026-12-26-stage7-client-identity-recovery.md)。
- 已覆盖判据：Linux 与原生独立 ABI/语义状态/根/能力视图与显式共享服务；双白名单；
  管理器拒绝伪造 Linux 视图 `S7AUTH|...errno=13`；配额耗尽（8 OFD、第 9 次 EMFILE）
  后另一侧进展 `S7ISOQ`；故障场景 `S7FOK`/`S7ISO`；Store 内层把
  `SERVICE_SESSION_PROXY_ADD_TAG` 分支抽为宿主可测 `store_proxy_add`（`proxy.rs:299`，
  `service.rs:1656/1687`），同一已注册代理合法对照 + 三组单变量负例（非管理器来源、
  合法来源策略不符、同 id 过期代次）比较代理槽/owner/根视图差量（能力计数不由宿主
  纯逻辑函数统计），`prepare_calls` 不增；proxy 9 passed；既有 Store 独立授权 host 测试。
- 缺口：**绕过管理器直接向 Store 注入不匹配身份/策略**的 QEMU 反例（目前只有 host
  测试）；Store 内层负例未在真实 ring3 Store 运行，`store_proxy_add` `Filtered` 分支
  仍保留 subject 提取前能力检查，缺能力消息由入口丢弃全部能力；默认 C 客户端不进入
  Store `PROXY_ADD` 协议，既有 `S7AUTH` 仅管理器层拒绝；多核另一域持续进展与任意
  窗口外进展未证；QEMU 代理专项未在共享工作树重跑；组织级独立复核未做。
- 复现命令：`cargo test -p prima-user --lib proxy --offline`、`cargo test -p prima-user
  --lib`/`--features disk-test --lib`、`cargo test -p prima-runtime --lib`；
  `cargo run -q -p xtask --features linux-proxy-lean -- test-linux-proxy`、
  `test-abi-routes`、`test-abi-isolation`、`test-abi-whitelist`（需
  `PRIMA_LINUX_ELF`）；`cargo run ... --features linux-probe -- test-linux`；
  `cargo test -p prima-linux --lib --features linux-probe`。
- 重审触发：旧会话/fd/代理身份复活；跨域未授权访问或错误 errno 不稳定；一侧耗尽/
  故障后另一侧停滞；白名单、策略视图、代理授权、Store 注册或 manager cookie 绑定
  变化；Store 内层入口或 `store_proxy_add` 状态差量变化。

#### 7-B x86_64 SMP

- 证据：[7-B 运行镜像](2026-12-20-stage7-7b-smp-runtime.md)、
  [7-B 曲线复核](2026-12-26-stage7-7b-smp-curve-review.md)、
  [7-B 变体工具报告](2026-12-26-stage7-7b-smp-variants.md)（`b4fd77e`）、
  [R7 SMP 对照工具与运行矩阵](2026-12-27-stage7-r7-smp-results.md)（`7921b85`、
  status prepared-for-review）、[7-B 契约](../specs/2026-12-20-stage7-7b-smp-runtime.md)、
  [G6 协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。
- 已覆盖判据：2/4 vCPU 非探针运行镜像；并行 fork/exec 16/16、跨核唤醒计数、
  TLB 已确认批次等于发起批次（221/229/234/233）、压力模型与诊断反例；A 变体 5 轮
  中位数 5,586,925,890 / 5,983,427,772 / 7,037,202,081 周期，4 核较单核 +25.96%，
  样本 max/min ≈1.52；`610e30c` 修正采样轮数参数；R7 收紧 `SMPSCURVE` 轮号（拒绝
  run 0/前导零/缺轮）、`summarize` 核对 manifest/见证、`--compare DIR` 校验同候选/
  单因素/5 轮并输出 B_vs_A/C_vs_B/D_vs_A 与 D 分轮分解；host unittest 40/13 项通过。
- 缺口：**60 份 A/B/C/D 日志未运行**，B（亲和/SMT）、C（宿主负载）、D
  （`smp-curve-diag` 分解）样本与 D 分解未取得，不冻结门槛；A 与首轮 36.1% 曲线条件
  不同不能归因；锁等待/唤醒/TLB/回收分解未填；G6 门槛未冻结、2/4 vCPU 方法待修订；
  历史旧版日志/中断归档（`rev7-1253`）单列且不得混入；C 的负载 CPU 在本机为 SMT
  兄弟，宿主非干净 runner；R6 的 2/4 核撤销/重绑/重复死亡矩阵为 host 策略模型
  （见 7-D/7-G），非 QEMU 2/4 核机器证据。
- 复现命令：`cargo run -q -p xtask --features smp-stress -- test-smp-stress`、
  `test-smp-runtime`、`--features smp-diagnostics -- test-smp-diagnostics`、
  `bench-smp-runtime --runs 5`（A/B/C/D 按 R7 报告清单串行）、
  `python3 scripts/smp_curve_variants.py --summarize <dir>`、
  `python3 scripts/smp_curve_variants.py --compare <dir>`、
  `python3 scripts/bench_stats.py --smp-curve <dir>`、
  `python3 -B -m unittest discover -s scripts -p 'test_bench_stats.py'`、
  `-p 'test_smp_curve_variants.py'`。
- 重审触发：调度/锁顺序/IPI/TLB/配额计费/内核路径改动；宿主负载、CPU 亲和、SMT
  或 QEMU 参数变化；任一超时；曲线或离散度变化导致归因失效；旧日志/中断归档混入新样本。

#### 7-C 核心资源与 I/O 配额

- 证据：[7-C 收口](2026-12-20-7c-quota-completion.md)、
  [7-C 容量边界与设备配额](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)、
  [7-C 全维度契约](../specs/2026-12-20-7c-quota-full-dimensions.md)、
  [G7 映照/Lean 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)（Lean 部分）、
  [R5 容量真实边界与 7-A Store 负例](2026-12-27-stage7-r5-and-7a-auth.md)（R5 节，
  `93c84c9`；status validated-with-limits）。
- 已覆盖判据：CPU 运行期每核计费（`metered`/`timers` 掩码 1/3/15、停放/恢复 14/14…23/23、
  跨预算 14–24 次）；磁盘空间 `Q7C|space=1`（模式 0 首次启动，超额扩展拒绝、他域
  写入、删除退费）；块账本 `Q7C|block=1` 20 次；网络 `Q7C|net=1` 2 次与真实
  virtio-net `NET|q*` 5 行；容量边界宿主：64 租约槽先于 4096 请求/16 MiB（每域
  第 4081 笔字节先触发）、域额度 vs 槽 vs 全局 fail-stop vs 设备队列 `Again`/
  `ResourceExhausted` 分类、跨域预留与单次结算；R5 host：生产首个限制点 64
  `LeaseTableFull`（不误记域超限）、降额夹具独立、超时隔离可追溯、终态恒等式
  `charged - released == active`（含转移调整）、`overdrawn`/重复退款检测、
  `leased` 租金责任域；`device::quota` 12、`dg3_capacity_reconciliation` 4、
  `disk_service` 5 项通过。
- 缺口：生产块常量 4096/16384 在 64 租约槽下不可达（报告已登记，契约/常量未对齐）；
  `disk_service` 四类配额错误仍统一 `ctl+20=1`（分类只经 `driver-death` `ctl+28`）；
  设备超时/复位终态归类待裁决；磁盘空间 QEMU 只覆盖模式 0 首次启动，未注入 16 域/
  64 预留耗尽；网络接收方向、物理 NIC 头/重传/背压未计费，生产网络额度对现有路径
  不可达；`NetworkCharge: Copy` 重复结算由 `overdrawn`/`is_consistent` 检测而非拒绝；
  生产无额度转移 API；块按 Task cookie 不绑定 Process 能力空间；R5 生产限制点仅
  host 证明、QEMU 未重跑；组织级独立复核未做。
- 复现命令：`cargo test -p prima-runtime --lib device::quota`、
  `cargo test -p prima-runtime --test dg3_io_quota --test dg3_block_quota_adapter
  --test dg3_network_quota_adapter --test dg3_capacity_reconciliation`、
  `cargo test -p prima-runtime`（含 `dg3_space_quota` 等）、
  `cargo test -p prima-user --lib`、`cargo test -p prima-user --features disk-test --lib`、
  `cargo test -p prima-drivers`、`cargo test -p prima-redoxfs --test space_quota`；
  `cargo run -q -p xtask --features disk-test -- test-storage`、
  `--features net-probe -- test-virtio-net`、`--features disk-test -- test-boot-disk`；
  `test-smp-runtime`/`test-smp-stress`；Lean `Checks/{CpuQuota,SpaceQuota,Quota,QuotaPool}.lean`。
- 重审触发：配额常量/账本容量/限额/错误分类/结算点变化；新增资源维度或转移 API；
  服务/驱动栈或控制页布局变化；另一域在耗尽期间停滞或重复结算；QEMU 出现未解释的
  占用增长或账目不一致。

#### 7-D 完整选择性撤销

- 证据：[7-D 撤销收口](2026-12-20-7d-revocation-completion.md)、
  [7-D 契约](../specs/2026-12-20-7d-selective-revocation-completion.md)、
  [G7 映照报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)、
  [驱动任务死亡报告](2026-12-26-driver-task-death-recovery.md)、
  [监督者接管报告](2026-12-26-supervisor-driver-instance-takeover.md)、
  [R3/R4/R6 接管失败/动态应用/多核矩阵](2026-12-27-stage7-r3-r4-r6-takeover.md)
  （`9e5e189`；host-only）、[契约对齐报告](2026-12-27-stage7-contract-alignment.md)。
- 已覆盖判据：能力子树撤销跨历史中间代次；死会话槽回收 `test-revoke` 两轮十次与
  敏感失败记录；重启旧句柄/会话失配；`ns_destroy` 令牌退休；DMA 旧 IOVA 拒绝/整页
  哨兵/重复注销 NotFound/复位后提交失败；CCMD 卡住保留资源；双域双盘持续读；
  owner 31 槽耗尽仅 host；监督状态机撤销在飞阻止重绑/旧权限不复活/无关域进展；
  R6 host 2/4 vCPU 矩阵验证 `CpuRevocationTargets` 逐 CPU 确认门控、最后确认前
  `RevocationPending`/Bind 拒绝、`InvalidCpuTarget`、乱序/重复确认、旧 cookie/旧 epoch
  不复活、第 6 次死亡 `Stopped{RestartsExhausted}`、预算外 bind `Stopped`、另一槽持续进展。
- 缺口：R6 仅 host 策略矩阵，**非 QEMU 2/4 vCPU 机器证据**；内核逐核 shootdown 未改；
  2/4 核并发撤销、失效超时与重绑的联合负例（QEMU）未做；物理在途 DMA 写排空；
  owner 槽耗尽未在 QEMU；`ISSUE-REVOKE-CONTAINER-001` 偏差仅登记；无用户撤销 ABI/
  无 Lean Rust 细化；接管证据真实用户态仍为单一绑定释放观测，无 CCMD/IOTLB 分别
  延迟 QEMU 注入；`SettlementLedger` 隔离终态仅 host、无管理器死亡最终释放证据；
  组织级独立复核未做。
- 复现命令：`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`；
  `cargo run -q -p xtask --features revoke-probe -- test-revoke`；
  `--features iommu-probe -- test-iommu`；`--features disk-test -- test-storage`；
  `--features driver-death -- test-driver-death`；
  `cargo test -p prima-user --features driver-death --lib supervision`；
  `python3 scripts/test_ci.py`；
  Lean `Checks/{Revoke,Drop,Incarnation,Tlb,Memseg,DmaQuiesce}.lean`。
- 重审触发：旧权限复活、提前回收、旧句柄/会话/映射/DMA 在重启或撤销后命中新对象；
  无关域停滞；撤销/Namespace/IOMMU 完成点或超时逻辑变化；并发撤销与重绑重叠；
  CPU 目标确认/隔离终态/结算账本改动。

#### 7-E 双人格动态链接

- 证据：[7-E 完成报告](2026-12-22-7e-dynamic-linking-completion.md)、
  [7-E 契约](../specs/2026-12-22-stage7-7e-dynamic-linking-contract.md)、
  [7-E 白名单台账](../compat/2026-12-22-stage7-7e-dynamic-whitelist.md)、
  [客户端 identity 报告](2026-12-26-stage7-client-identity-recovery-report.md)、
  [R3/R4/R6 报告 R4 host 节](2026-12-27-stage7-r3-r4-r6-takeover.md)（`9e5e189`）。
- 已覆盖判据：Linux 未修改动态 ELF 与原生/POSIX 动态应用各正反例、ELF64 ABI 与
  极小共享库、白名单 v2 字节与哈希、绑定失败重装载/TLS 恢复（75/77）、原生变体 3
  跨管理器重启续调用；Linux 装载失败有界重试一次且白名单错误不重试；R4 host 协议/
  状态模型：`DynamicApp` 保持原应用 cookie/TLS/init_count/pending_request/committed、
  `RecoveryService` 请求表复用 DG-5 身份、回复丢失恰一次、`EffectPending` 回读一致才
  Complete 否则协议 `Unknown` 不重放、`ServiceReadyGate` 区分 `ProbeEnd`/`ServiceReady`
  （外部非 worker 请求且 `served_epoch` 匹配）；host 93 passed（`driver_recovery` 25）。
- 缺口：**R4 不是 QEMU 动态 ELF/TLS 机器证据**，未在同一镜像执行真实动态应用跨
  驱动死亡续行；QEMU 续行需新增共享 feature 接线（报告列为计划，未改/未跑）；Linux
  动态应用跨服务/驱动崩溃续执行（仅覆盖装载失败）；通用 exec、上游 musl/glibc `ld.so`、
  SMP 并行装载、完整动态 TLS、任意外来 ELF；组织级独立复核未做。
- 复现命令：`python3 libos/linux/dyn/build.py --out target/7ef/fixtures`；
  `cargo run -q -p xtask -- test-dyn`；
  `PRIMA_LINUX_ELF=<pinned> cargo run -q -p xtask --features linux-probe -- test-linux-dyn`；
  `cargo test -p prima-linux --lib --features linux-probe`；
  `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery`；
  `cargo test -p prima-user --features driver-death --lib driver_recovery`。
- 重审触发：白名单版本/字节/哈希变化；装载器、段权限、重定位、固定地址、TLS 或
  重试逻辑变化；恢复会话/驱动死亡组合；新程序/库纳入白名单；R4 共享接线落地。

#### 7-F IOMMU、用户态驱动与持久化

- 证据：[7-F 报告](2026-12-22-stage7-7f-devices-iommu-persistence.md)、
  [7-F 契约](../specs/2026-12-22-stage7-7f-device-persistence.md)、
  [驱动任务死亡报告](2026-12-26-driver-task-death-recovery.md)（含 2026-12-27 独立
  worker/接管/五段回收）、[监督者接管报告](2026-12-26-supervisor-driver-instance-takeover.md)、
  [R3/R4/R6 报告 R3 host 节](2026-12-27-stage7-r3-r4-r6-takeover.md)（`9e5e189`）、
  [7-G 退出就绪评估](2026-12-18-stage7-g-exit-readiness.md)。
- 已覆盖判据：块/网络用户态驱动；旧 IOVA 拒绝、整页哨兵、复位读回 0、重复注销
  NotFound；从盘启动与跨重启文件 8193 字节持久；24 次存储启动与四个提交窗口；
  设备关闭先停止再逐页注销/解绑；网络迟到票据拒绝；驱动死亡 `test-driver-death`
  两轮 13 行见证（`DRVDEATH`: probe/bind/armed/died/rebind/reset/read/late/done；
  `DRVTAKEOVER`: spawn/permit/bound/reclaimed=5）、报告 93 passed（`driver_recovery` 25、
  supervision 33、drivers 7）；R3 host 覆盖 `FlushOutcome` 分离门控、非零停止读回/
  单项失效延迟失败不 permit/bind/reclaim、重复确认幂等、11 点 `settle_guards` 界内续做
  不重放成功步、持久失败/早期失败登记 `IsolationOwner`/`SettlementDisposition` 终态
  （`DetachedWorker`）、`WorkerDecision` 仅固定存活管理器许可激活。
- 缺口：Ready 仍仅探针完成、无外部服务请求（R4 host 模型未接 QEMU）；真实内核仍
  只有旧绑定释放单一用户态观测，无分别延迟 CCMD/IOTLB 的 QEMU 故障注入；真实迟到
  完成/物理在途写排空未证（旧日志 VT-d 权限错误未归因）；R3 失败路径 QEMU 串口/终态
  与强制终止 worker/管理器死亡最终释放未证；`SettlementLedger` 仅管理器本地内存、
  无持久化/查询 syscall；R4 动态应用/请求续行；无 MSI-X/完整网络栈、非从 RedoxFS
  装载内核、无物理断电；组织级独立复核未做。
- 复现命令：`cargo run -q -p xtask --features disk-test -- test-boot-disk`、
  `test-storage`；`--features iommu-probe -- test-iommu`；`--features net-probe --
  test-virtio-net`；`--features driver-death -- test-driver-death`；
  `cargo test -p prima-drivers`；`cargo test -p prima-drivers --lib --features driver-death`；
  `cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`；
  `cargo test -p prima-user --features driver-death --lib`。
- 重审触发：设备关闭/复位/停止顺序、DMA 登记/注销、IOMMU 失效确认或超时逻辑、
  驱动所有权/重建、接管证据（`FlushOutcome`）许可/结算、迟到完成判定、存储格式/
  持久化保证变化；出现旧页复用、未确认释放、迟到完成命中新请求或旧票据被接受。

#### 7-G 透明恢复与监督

- 证据：[7-G 退出就绪评估](2026-12-18-stage7-g-exit-readiness.md)、
  [监督者接管报告](2026-12-26-supervisor-driver-instance-takeover.md)、
  [驱动任务死亡报告](2026-12-26-driver-task-death-recovery.md)、
  [客户端 identity 报告](2026-12-26-stage7-client-identity-recovery-report.md)、
  [R1/R2 恢复报告](2026-12-26-stage7-recovery-r1-r2.md)（host only）、
  [R3/R4/R6 报告](2026-12-27-stage7-r3-r4-r6-takeover.md)（host-only）、
  [契约对齐报告](2026-12-27-stage7-contract-alignment.md)、
  DG-5 系列报告（`2026-12-18-dg5-*`）、
  [DG-5 协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [监督者状态机](../specs/2026-12-05-dg5-supervisor-state-machine.md)、
  [外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md)、
  [驱动实例监督契约](../specs/2026-12-26-supervisor-driver-instance-supervision.md)、
  [驱动死亡截止契约](../specs/2026-12-26-driver-task-death-recovery.md)、
  [客户端身份契约](../specs/2026-12-26-stage7-client-identity-recovery.md)、
  [G7 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)。
- 已覆盖判据：Store 五窗口（受理前/后、Effect 后、执行后、Result 后）查询/重试与
  两个 Unknown 不重放；管理器重启 15 例（manager 8→10、supervisor 5）；监督者死亡/
  崩溃/重启/释放/Store 重启/预算与段移交失败；驱动死亡独立 worker、身份区分、停止/
  DMA 证据驱动监督许可、五段 reclaim、`DRVTAKEOVER|reclaimed=5` 先于 `DRVDEATH|done=1`
  两轮通过；R1 实际跨度检查/10000 批宿主与 R2 Producer 事务化/有界接收 host 故障
  注入 10 项（未跑 QEMU）；R3 host `FlushOutcome`/双确认分离/3 次界内续做/隔离终态
  与归属/`WorkerDecision`；R4 host `DynamicApp`/`RecoveryService`/回复丢失恰一次/
  `EffectPending` Unknown/`ServiceReadyGate` ProbeEnd→ServiceReady；R6 host 2/4 核
  撤销/重绑/重复死亡预算矩阵（第 6 次 `Stopped{RestartsExhausted}`、最后 CPU 确认前
  Bind 拒绝、旧身份不复活、另一槽持续进展）；`DriverSupervisor` 双确认/隔离/撤销/
  预算/审计 host 93 passed（supervision 33）。
- 缺口：R1/R2 未跑 QEMU/真实 Store（R2 写页/尾指针失败注入有宿主物理限制）；R3
  成功路径已测但失败 QEMU 诊断、管理器死亡后最终释放、分别延迟 CCMD/IOTLB 的 QEMU
  注入与真实迟到 DMA 未证；R4/R6 仅 host 模型，非 QEMU 动态 ELF/TLS 或多核执行，
  QEMU 续行/多核矩阵需共享接线；R6 内核逐核 shootdown 属 7-B 未改/未测；默认 C
  客户端仍普通 `ASYNC_OPEN`；多组件同时崩溃/恢复中再崩溃未覆盖；恢复期间审计对账
  与 1280 项能力历史限制；Ready 仍仅探针完成，预算清零时机未与外部请求绑定；整机
  断电后应用续执行不在范围（文件持久性另归 7-F）；组织级独立复核未做。
- 复现命令：`cargo run -q -p xtask --features store-restart -- test-crash-points`、
  `test-restart`；`--features manager-recovery -- test-manager-recovery`；
  `--features supervisor-store-restart -- test-supervisor-store-restart`；
  `test-supervisor`/`test-supervisor-death`/`test-supervisor-crash`/
  `test-supervisor-restart`/`test-supervisor-release`；
  `--features driver-death -- test-driver-death`；
  `--features linux-proxy-lean -- test-linux-proxy`；
  `cargo test -p prima-runtime --lib recovery::`、
  `cargo test -p prima-runtime --test recovery_continuation`、
  `cargo test -p prima-linux --test recovery_client --offline`、
  `cargo test -p prima-user --features driver-death --lib supervision`；
  Lean `Checks/{RecoveryWAL,RecoveryDedup,RecoveryUnknown,Supervisor}.lean`。
- 重审触发：**重复副作用**（写/刷盘/外部网络重放）、`Unknown` 当成功、回复丢失后
  无对界、旧权限复活、接管先于停止/失效确认、失败时输出成功、预算外继续重启、
  无关域停滞；请求身份/序号/水位、恢复协议、监督者/管理器身份、默认客户端路径、
  段所有权、Ready 定义、结算终态或驱动恢复流程变化。

#### 7-H AArch64 单核机制

- 证据：[7-H 报告](2026-12-22-stage7-7h-aarch64-mechanisms.md)、
  [7-H 契约](../specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)、
  [G7 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)（宿主参考一致性准备）、
  [干净候选部分](2026-12-26-stage7-clean-candidate-partial.md)（aarch64 未跑）、
  [R8 工具复核与 7-H 绑定清单](2026-12-27-stage7-r8-candidate-execution.md)（`9f0d8c7`，
  绑定清单/命令与 QEMU 参数/镜像摘要记录方式/COSIR 参考版本/两轮 61 条判定；未执行 aarch64 QEMU）。
- 已覆盖判据：历史 QEMU 单核（`virt,gic-version=2`、`cortex-a53`、1 vCPU、256M）
  两次命令四轮各 61 条 `A64|` 观察与独立宿主参考 `reference_trace()` 逐行同序一致、
  每轮唯一 `A64DONE|fail=0`；宿主 `cargo test -p prima-cosir --test a64_compat` 2 项；
  冻结输入哈希已核对（见基线）；R8 报告补齐 aarch64 `qemu_sha256`/制品身份/绑定清单。
- 缺口：当前候选 `9e5e189` 未跑 aarch64（本机无已执行 QEMU；旧 `target/ci/aarch64`
  通过记录来自脏树 `6c2186d6`，无 QEMU 版本/输入不能充当候选证据）；只四类机制/单核/
  冻结配置，无完整应用、SMP、设备、持久化、恢复、动态链接或新 Lean 定理；组织级独立
  复核未做。
- 复现命令：`PRIMA_QEMU_AARCH64=<qemu-system-aarch64-8.2.2> cargo run -q -p xtask
  --offline -- test-aarch64`（连续两次，每次内建两轮）或
  `PRIMA_QEMU_AARCH64=... python3 -B scripts/ci.py aarch64 --require-clean`；
  `cargo test --offline --locked -p prima-cosir --test a64_compat`；重算冻结输入 sha256
  与 `cosir::a64_compat::reference_trace()` 输出（只读/隔离编译）。
- 重审触发：任一冻结输入（`a64_compat.rs`、`abi/src/lib.rs`、`xtask/src/aarch64.rs`、
  契约/报告）哈希变化，按 7-H 契约 §6 更新并重新评审，不放宽参考行/轮次；QEMU 版本/
  配置变化；参考流与 `case_name` 集合或顺序约束变化。

### 2. 独立复核应检查的问题（供外部/组织级复核）

> **效力声明**：以下清单供后续**组织级独立复核**使用。本报告、各子轨报告以及团队内
> 任何互审均为 harness 内审查，**不算组织级独立复核**，不满足签署前置条件；复核者应
> 独立于实现与报告撰写过程，逐轨给出结论，九轨分别签署，整体退出检查不得跳过必交付轨。

通用检查（每轨先做）：

1. 确认被审提交为干净 checkout（记录 `git rev-parse HEAD`、`git status --short` 为空
   或明确登记 overlay 与哈希）；不得用脏工作树或分项拼凑声称整套通过。`9e5e189`
   之后的新改动不能计入已签候选。
2. 报告范围与实际观察一致：未运行项标注“未运行”；历史失败保留；不把 host 测试当
   QEMU/组织签署，不把 Lean 抽象模型当生产细化；不把 R3/R4/R6 host 模型当 QEMU 机器证据。
3. 检查冻结输入哈希、工具链版本、QEMU 版本/参数、白名单字节与制品身份；确认没有
   静默改写冻结事件、断言、限额、预算、白名单或 profile。
4. 检查每轨重审触发是否写入报告；出现任一禁用结果（旧权限复活、提前回收、重复
   副作用、无关域停滞）应阻止签署并重审受影响子轨。

逐轨问题（最少）：

- **7-0**：`3c2cd8b` 与 `result.json` 的 `revision`/`dirty`/`files_sha256` 是否一致；
  缺少的 `bios`/`gate`/`gate-audit`/`aarch64`/`smoke` 是否补齐；R8 报告的候选 C 串行
  矩阵是否真正执行并保留失败；aarch64 `qemu_sha256`/制品模式/工作流锁是否实跑；
  证据包 v2 是否可以 `package_evidence.py --verify` 通过；G6 是否有五次干净 runner
  基线、2/4 vCPU 方法与数值门槛是否正式冻结；发布制品/镜像字节绑定是否独立验证；
  `ci.py` formal 元组与工作流矩阵是否仍包含 21 Checks 与 `smoke` 作业。
- **7-A**：白名单与 dual-personality profile 是否冻结；管理器与 Store 是否各自独立
  校验代理身份/策略/主体 TaskSend；R5+7-A 报告的 `store_proxy_add` 三组单变量负例
  是否确实经 `service.rs` 入口（非绕过）且只命中内层；`S7AUTH` 只证明管理器拒绝而非
  Store 独立拒绝，当前表述是否准确；是否存在绕过管理器的直接注入 QEMU 反例（仍缺）；
  `Filtered` 分支/默认 C 客户端不进 Store `PROXY_ADD` 的限制是否如实登记；共享服务
  是否显式且无不安全共享状态。
- **7-B**：2/4 vCPU 原始样本是否可由归档独立重算；A/B/C/D 是否严格单因素、同干净
  候选、分开统计；R7 的 60 份日志是否已运行并填入真实数值；`--compare` 的轮号/
  manifest/见证/5 轮校验是否未被放宽；`SMPD|` 分解与未归因说明是否准确；TLB 确认
  计数是否等于发起且每批至少一个目标；是否存在丢唤醒/重复归属/离线核队列泄漏反例；
  G6 数值门槛是否冻结后才宣称通过；历史/中断样本是否未混入。
- **7-C**：必须逐项核对容量上限与错误分类的**代码事实**：64 租约槽 vs 4096/16384
  常量、4081 字节先于 4096 请求、`disk_service` 的 `ctl+20=1` 是否仍混同、超时终态
  归类是否裁决；Q7C/NET 见证是否真实运行且断言未放宽；R5 终态恒等式/转移调整/
  责任域/重复退款反例是否为生产账本；报告命令表已按实测更正为 `11+4+6+4`；
  磁盘空间 QEMU 是否只覆盖模式 0 首次启动；网络接收/物理 NIC/生产转移
  是否仍未建模；模型假设与未覆盖项是否如实列出。
- **7-D**：每类资源（能力、Namespace、会话、CPU 映射、DMA/设备、未决请求）是否
  有独立完成点与反例；死会话回收的敏感失败是否保留；重启是否可能复活旧句柄/会话；
  IOMMU 失效超时是否保留 BDF/域而不释放；R6 host 2/4 核矩阵是否只被表述为策略
  模型（不得冒充 QEMU 多核/IOTLB 逐核确认）；接管 `DmaInvalidationEvidence` 的
  `context`/`iotlb` 是否被误读为真实硬件分别读取；分别延迟 CCMD/IOTLB QEMU 注入是否
  存在；并发撤销/重绑与 2/4 核机器证据是否仍缺；`ISSUE-REVOKE-CONTAINER-001` 偏差
  是否被如实登记且未宣称等价。
- **7-E**：两条动态路径是否用冻结程序/库/字节；白名单 v2 是否限制段/重定位/TLS/
  依赖；负例与重装载/TLS 恢复是否覆盖；原生变体跨管理器重启是否为同一动态入口；
  R4 报告是否被准确限定为 host 协议/状态模型（不是 QEMU 动态 ELF/TLS 机器证据）；
  QEMU 续行共享接线是否仍未实施；Linux 动态应用跨服务/驱动崩溃与任意 ELF/上游
  `ld.so` 是否明确未覆盖。
- **7-F**：设备关闭是否先停止并确认状态归零再注销；DMA 登记/IOMMU 失效确认是否
  由内核实际结果控制；R3 的 `FlushOutcome`/`confirm_takeover` 门控、非零停止读回、
  `settle_guards` 3 次续做与隔离终态是否在宿主外（QEMU）验证；`SettlementLedger`
  是否仍仅管理器本地内存，管理器死亡 `DetachedWorker` 后最终释放是否未证；真实
  迟到完成、物理在途 DMA、独立驱动任务与断电持久性是否仍缺证。
- **7-G**：DG-5 请求身份/序号/水位与去重规则是否在客户端与服务端一致；五窗口与
  `Unknown` 是否绝不伪造成功；默认 C 客户端与 Rust 代理范围是否准确；R1 修复后
  是否有 QEMU/端到端高序号回归；R2 发布/通知/回复丢失与有界接收是否有 host 之外
  证据；R3 确认来源/顺序/失败续做/终态是否已接 QEMU 并保留失败；R4 host 模型
  （`DynamicApp`/`RecoveryService`/`ServiceReadyGate`）是否未冒充 QEMU 动态续行；
  R6 host 2/4 核矩阵是否未冒充 QEMU；Ready 是否仍被当作服务可用/预算重置证据；
  `DriverSupervisor`/`SupervisorLoop` 是否只是 host 状态机测试；恢复期间配额/审计
  是否可对账。
- **7-H**：冻结输入哈希与 `case_name`/`reference_trace()` 集合是否逐一相等；
  `test-aarch64`/`ci.py aarch64` 是否在当前干净候选串行执行两次共四轮；是否每轮
  仅一条 `A64DONE|fail=0`、`A64|` 行与参考逐行同序相等；半主机退出码 1 是否未被误用；
  是否只声称四类机制单核范围；旧 `target/ci/aarch64` 脏树记录是否未充当候选证据。

### 3. 只读检查清单（供独立复核）

- `git rev-parse HEAD`、`git status --short`、`git log --oneline -20`（记录被审提交与
  工作树状态；脏树需逐文件登记）。
- `sha256sum` 核对：`kernel/src/handle.rs`、`lean/refinement/source.rs`、
  `lean/refinement/toolchain.lock.json`、`lean/refinement/Refinement/Generated/*.lean`、
  `cosir/src/a64_compat.rs`、`cosir/tests/a64_compat.rs`、`arch/aarch64/abi/src/lib.rs`、
  `xtask/src/aarch64.rs`、7-H 契约/报告、动态白名单台账与报告列出的制品；接管报告
  列出的条件哈希。
- 只读取证：`git show <commit>:<path>`；`grep`/阅读 `scripts/ci.py`、`xtask` 断言、
  `target/ci/*/result.json`（ignored 结果目录）、`lean/Formal/*.lean`、
  `lean/Checks/*.lean` 与 `lean/README.md`；`python3 scripts/docs.py pack/search/inspect`
  （离线只读检索）与 Markdown 相对链接检查。
- 如复核者选择重跑：必须在独立干净 checkout 或显式登记 overlay 的隔离副本进行，记录
  commit、overlay 哈希、工具链、QEMU 版本、原始命令与退出码；失败、超时与未运行组
  必须保留并写入复核记录；不得以历史分项复测拼成当前候选全套通过。
- 本报告本身只做只读核对，未执行 build/test/QEMU，不产生新的机器证据。

## 九、命令、失败与证据限制

| 命令/输入（本片实跑，只读） | 退出/结果 | 证据范围 |
|---|---|---|
| `git rev-parse HEAD`、`git status --short`、`git log --oneline` | 基线 `HEAD=9e5e189`；核对时工作树干净；确认五份新报告已入 README/catalog | 版本与文档登记状态（非机器验收） |
| `git show 9e5e189:<path>` + `grep -nE`/`sed`（quota、bootstrap、iommu、sessions、handle、recovery、driver_recovery、lib、servicemgr、block、redoxfs、service、proxy、preempt、sched、tlb、rights、syscall、xtask/qemu、ci.py、Lean README/Checks、五份 2026-12-27 报告） | 符号行号与本报告 §1–§7 一致；核对报告路径/frontmatter/状态与未运行声明 | 映射行号基线 |
| `grep -cE '^(theorem\|lemma) '` 与 `grep -c '^#print axioms'` 对 21 个 `Formal/*.lean`/`Checks/*.lean` | 见 §7；`Incarnation` 14 对 12；其余相等；与 `lean/README.md` 部分计数不一致已登记 | Lean 文件计数；不证明定理内容或公理安全 |
| `sha256sum` 句柄细化输入/生成文件与 7-H 冻结输入 | 与 `source-manifest.json` 及 G7 报告记录一致 | 输入身份；不替代重跑 |
| 读取五份 2026-12-27 新报告（契约对齐、R3/R4/R6、R5+7-A、R7、R8）与 R1/R2 报告 | 已核对范围/结果/限制/未运行项；与提交符号一致（行号以 9e5e189） | 报告引用；本片不重跑 |
| `cargo test`、`lake build`、QEMU、`xtask`、`docs.py build/check` | **未运行**（本片按分工只读） | 无新机器证据；所有通过/失败均引用既有报告 |

**失败、反例与限制**：

- 本片未重跑任何测试/构建/QEMU；§7 与 §8 中所有“通过”均来自既有报告，不能合并为
  当前候选或阶段签署。
- 报告引用保留其原始失败记录：驱动死亡早期制品锁冲突退出 1、旧双域 IOMMU 镜像
  reclaimed 后超时、R3 报告记 11 点失败注入与接管失败路径、R4/R6 矩阵初版失败与修复、
  R5 命令表口径差异、R7 历史/中断归档不混入、R8 本机缺 qemu-system-aarch64/工具路径、
  R1/R2 写页/尾指针注入宿主限制。后续 PASS 不抹去失败记录。
- Lean 模型检查仅为公理审计（`#print axioms`）与源码计数/已有构建报告；不证明定理
  的语义正确性超出模型定义，也不替代独立复核对该模型的审查。
- `Formal.Incarnation` 两条引理未直接列入 Checks；`Formal.DmaQuiesce` 与生产
  `DmaInvalidationEvidence`/`FlushOutcome`/`confirm_takeover`/worker/`SettlementLedger`/
  R4/R6 host 模型之间无细化，`Formal.SpaceQuota` 的 `add_committed`/禁用模式、
  `Formal.CpuQuota` 的动态域表/豁免/区间、`Formal.Supervisor` 的段移交与
  `RecoveryWAL` 之外的客户端快进/发布/接收故障均属未覆盖缺口或仅由 host 测试补强。
- 组织级独立复核未做；九轨勾选保持 `[ ]`，阶段 7 不据此签署；两份 7-G 契约文档仍为
  旧文字（独立 worker/FlushOutcome/SettlementLedger/Ready 等建议补丁见
  [契约对齐报告](2026-12-27-stage7-contract-alignment.md) 与本报告）。

## 阶段/profile 影响

不修改阶段 7 九轨退出条件、勾选、白名单、profile、预算或任何代码/契约/索引文件；
不改变 `docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、
`docs/catalog.json`、`docs/architecture/catalog.md` 或 `docs/lifecycle.json`。本报告仅
作为 R9 的只读映射与独立复核索引输入，待 lead 汇总并决定是否纳入索引；本次内容更新
需 lead 重建 catalog 并执行 docs 检查。

## 后继关系

补强 [阶段 7 九轨缺口审查](2026-12-26-stage7-gap-review.md) R9 与「模型」段、
[G7 映照报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)与
[契约对齐报告](2026-12-27-stage7-contract-alignment.md)，并纳入 `9e5e189` 已提交的
R1/R2（host）、R3/R4/R6（host）、R5+7-A（host）、R7/R8 工具证据与 7-H 绑定清单。
沿用 [九轨退出条件](../../authority/implementation-stages.md#九轨退出条件)、
[范围裁决 G7/G8](../specs/2026-10-31-stage7-scope-decisions.md) 与各轨契约/报告；
不取代任何前序证据。重审触发：任一子轨提交新候选/报告或补齐 QEMU 证据（R3/R4/R6、
R5/R7/R8）、契约修订落地、`scripts/ci.py` 或冻结输入/白名单/阈值变化、QEMU/制品
身份更新，以及旧权限复活、提前回收、重复副作用或无关域停滞出现时。
