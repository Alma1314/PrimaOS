---
id: report-g7-mapping-lean-rattle-7h-recheck-20261226
kind: report
authority: scoped-model-mapping-and-tooling-pilot
status: prepared-for-review
lifecycle: current
updated: 2026-12-26
---

# G7 映照、Lean/Rattle 补强与 7-H 同候选复核准备

## 结论与范围

本片按[阶段 7 九轨缺口审查](2026-12-26-stage7-gap-review.md)的「模型」段与 7-H 问句，
交付四项材料，**不勾选任何子轨或阶段 7**，审查均在 harness 内完成，不替代组织级独立复核：

1. **G7 逐项映射**：配额/撤销/恢复关键性质 → 契约条款与操作 → Lean 模型/定理及假设 →
   实现字段/函数（附符号行号）→ 机器检查 → 故障反例；并单独列出未覆盖的 DMA 完成、
   资源移交、并发交错和模型省略项。
2. **缺口补强**：新增 `Formal.SpaceQuota`（磁盘空间配额 reserve/commit/abort/free/
   reclaim，44 条定理）与 `Formal.DmaQuiesce`（DMA 停止确认、按 `(generation, request)`
   校验完成、确认后同槽 `gen+1` 复用，17 条定理），各带 `Checks/*.lean`。两者
   `#print axioms` 仅 `propext`/`Quot.sound`，无 `sorry`/`Classical.choice`/`native`；
   整套 `lake build` 退出 0。
3. **Rattle 试点首轮**：复核 `Handle::next_generation` 细化证明、宿主测试、源码变异
   拒绝、证据新鲜度哈希与过期输入拒绝。
4. **7-H 同候选复核准备**：核对 61 条冻结观察名称集合与独立宿主参考模型
   `cosir::a64_compat::reference_trace()` 一致，记录冻结输入哈希与串行 QEMU 重跑材料。
   QEMU 未在本片运行，由 lead 串行执行。

## 基线与输入

- 开工时 `git status --short` 干净，`HEAD=6a35b06`。工作期间其他成员提交并将 `HEAD`
  推进到 `f61d479`，共享工作树含他人未提交改动（`prima-runtime/src/device/quota.rs`、
  `prima-user/*`、`arch/x86_64/kernel/src/smp_runtime.rs` 等）。本片只改自己的 owned 文件：
  `lean/Formal.lean`、`lean/README.md`、`lean/Formal/{SpaceQuota,DmaQuiesce}.lean`、
  `lean/Checks/{SpaceQuota,DmaQuiesce}.lean` 与本报告；未触碰 `scripts/ci.py`、
  `cosir/**`、`scripts/check_handle_refinement.py`、`lean/refinement/toolchain.lock.json`
  或其他成员文件。
- 实现行号按 `f61d479` 的 `git grep`（符号名为准；共享树若再变需重查）。Lean 工具链
  `leanprover/lean4:v4.36.0`（`lean/lean-toolchain`；elan 4.2.4）；宿主 Rust 工具链
  `nightly-2026-09-17`（`rust-toolchain.toml`）；细化提取锁
  `lean/refinement/toolchain.lock.json`（Aeneas nightly-2026.12.23-6aaefc2，Rust
  nightly-2026-11-25）。

### 关键输入摘要（sha256）

| 文件 | sha256 |
|---|---|
| `kernel/src/handle.rs` | `526cfcbfd073bdaf171d4ea87988704bfd075d1bdb27b7200483750dea1fbd59` |
| `lean/refinement/source.rs` | `a55120205f1e089cbcc1a8a3cfa30944882fbca37e411dccf15308f9b68a9f4a` |
| `lean/refinement/toolchain.lock.json` | `3a97f41d5182fe6eba1d4f8dd986e9e6c05205f87fccd43482181bce83e9db7e` |
| `Refinement/Generated/Funs.lean` | `59621128b4ba10187ebefbba35698c4f0925b6c6b354b136031c7b763db2811a` |
| `Refinement/Generated/Types.lean` | `e0cf40c612613b40d140af727b31f3c893396d58b32aefe9f8dff567bd65738b` |
| `cosir/src/a64_compat.rs` | `6485a47d1a5e19f414d3a81e944dd1ad146d1539d56f53ce216b839fe67b66b7` |
| `cosir/tests/a64_compat.rs` | `fcce04a3fa3aa85a326f57de2c39dfa570018df2b1b420ec8cfecc92ac54b0a8` |
| `arch/aarch64/abi/src/lib.rs` | `4a3545fec8511a5237320e76b1c5de3b69c73fd2ead16cb39301b2ae2bb9133e` |
| `xtask/src/aarch64.rs` | `6d63cebd541a442418f45023b42bf8207fc360bdee599bd6909eeef1f573a2e0` |
| 7-H 契约 | `904522bdfdee7d8f02ffc0bfd0174b5b70c5ed05e6963ff8b4660ea5e0c6cec3` |
| 7-H 报告 | `84a9d29505e19bc14eaa39423cecb2ba820c710cf18dae795d16b071db39986c` |

上述 handle 哈希与 `lean/refinement/source-manifest.json` 记录一致；7-H 参考流（61 行）
摘要 `ba4d55e40612c589e3f77bf77f20b7d671fb19b1e3129b96bcac4ece75b52010` 仅作本次
核对记录（不入库）。证据均为宿主/Lean 范围；无实机、无组织级独立复核。

## 一、G7 逐项映射

### A. 配额（7-C / DG-3）

COSIR 原语规范 §2.2/§6.2 明确把资源配额、日志空间与可用性排除在 POSIR 安全结论外，
因此配额条款来自 [DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md) 与
[7-C 全维度契约](../specs/2026-12-20-7c-quota-full-dimensions.md)（下称 7-C-S），
不是 COSIR 操作。

| 关键性质 | 契约/操作 | Lean 模型与定理（含假设） | 实现字段/函数（`f61d479`） | 机器检查 | 故障反例 |
|---|---|---|---|---|---|
| CPU 周期预算与局部节流：`used > budget` 才停本域，另一域可运行；下一周期补给；内核域 0 豁免 | DG-3「局部耗尽」；7-C-S §2 | `Formal.CpuQuota`（17 定理）：`chargeA_over_throttled`、`chargeA_within_not_throttled`、`chargeA_leaves_B`、`throttled_A_other_domain_runs`、`refill_not_throttled`、`throttled_A_refill_recovers`、`non_throttled_within_budget`。假设：两个用户域 A/B、离散抽象计数、无内核域豁免/动态域表/多核并发 tick | 常量 `kernel/src/quota.rs:2,4`；`CpuQuota` `:26`；`throttled :88`；`charge_interval :103`；`charge :113`；`tick/throttled/task_domain/task_throttled` `arch/x86_64/kernel/src/quota.rs:33,41,47,52`；`preempt_tick` `preempt.rs:206,234`；`pick_next_where` `sched.rs:1033` | 宿主 `kernel/src/quota.rs` 6 项与 `probe_cpu_quota :66`；`cargo xtask lint`；QEMU `test-shootdown`/`test-smp-runtime` 的 `metered`/计时器掩码/停放恢复计数（[7-C 报告 2026-12-26](2026-12-20-7c-quota-completion.md#2026-12-26-每核计费与来宾设备耗尽复测)）；本片未重跑 QEMU | 恰在预算边界允许、再 +1 ns 节流本域；另一域不受影响；TSC 跨周期只计当前周期部分；QEMU 五轮 1/2/4 vCPU 计费掩码与停放恢复（14/14…23/23）；**失败/限制**：静态 `cpu_quota=1` 探针不证明运行期计费（7-C 2026-12-20 限制），2026-12-26 补运行期见证；TSC 含缺页/宿主暂停，非硬实时上界 |
| 磁盘已分配空间：预留先全局后每域、内核域跳过每域但占全局、失败不改账、commit ≤ 预留并退余额、abort 释放、free 截断、域退出只撤销未提交预留 | 7-C-S §1,§3；DG-3 配额域归属 | 新增 `Formal.SpaceQuota`（44 定理）：`reserve_wellformed`、`reserve_global_rejected`、`reserve_domain_rejected`、`reserve_kernel_skips_domain_limit`、`reserve_adds_reserved`、`reserve_total_grows`；`commit_wellformed`、`commit_over_reserved_rejected`、`commit_success`、`commit_then_commit_rejected`；`abort_wellformed`、`abort_releases_reservation`、`abort_then_commit_rejected`；`free_bounded`、`free_wellformed`；`reclaim_reserved_self`、`reclaim_reserved_other`、`reclaim_wellformed`、`reclaim_then_commit_rejected`；内部列表引理见 Checks。假设：抽象三域 A/B/K、`IdsUnique` 与 `id < nextId` 良构、Nat 运算（不建模 u64 溢出/禁用模式/域槽与预留槽用尽） | `SpaceQuota` `prima-runtime/src/device/quota.rs:1034`；limits `:928`；`MAX_SPACE_DOMAINS=16 :922`、`MAX_SPACE_RESERVATIONS=64 :924`；`reserve :1098`、`commit :1175`、`abort :1198`、`free :1262`、`reclaim_domain :1282`；RedoxFS 接线 `fs/redoxfs/src/lib.rs:288,316,329,337,346` | 宿主 `prima-runtime/tests/dg3_space_quota.rs` 8 项、`fs/redoxfs/tests/space_quota.rs` 4 项（7-C 报告）；QEMU `test-storage` `Q7C\|space=1` 2 次（仅模式 0 首次启动） | 单域 11>10 拒绝且他域可写；全局 13>12 拒绝且释放后不锁存；commit actual>reserved 拒绝且账目不变；重复 commit/abort 拒绝；域退出保留已提交对象、只回收未提交；**限制**：保守上界可能早拒，重命名/删除父目录元数据缩小不逐一退费，无额度转移，QEMU 未注入 16 域/64 预留耗尽 |
| 块 I/O 在途字节+请求数：提交前准入、完成/失败/取消退费、租约归零 | 7-C-S §4；DG-3-4 | 仅通用计数 `Formal.Quota`（13 定理）/`Formal.QuotaPool`（16 定理）；**假设/缺口**：无块租约状态机模型（租约 id、完成/失败语义由实现与宿主反例覆盖） | `IoQuotaLedger :286`；`admit :364`、`reclaim_domain :452`、`admit_block :888`、`settle_block :897`；`disk_service.rs:9,128,131,235,236` | host `disk_service` 配额反例；QEMU `Q7C\|block=1` 20 次；`cargo test -p prima-user --features disk-test --lib` 48 例（7-G 报告） | 字节上限拒绝同域、他域可准入；失败/取消释放；单独触发请求数上限；在途字节/请求/租约归零；**限制**：生产每域 4096 > 64 租约槽，同步服务在途 1，只有宿主可触达上限；按 Task cookie 计费未绑定 Process 能力空间 |
| 网络带宽：发送方向在途线字节+报文、SENDTO_BEGIN 快照、退出清理 | 7-C-S §5 | 同通用 `Quota`/`QuotaPool` 计数；无 `NetworkQuota` 预留状态机模型 | `reserve :738`、`reserve`（Network）`:822`、`release :930`；`device/quota.rs:876` 内核域分支；`prima-user/src/network.rs`（他人未提交改动区） | QEMU `Q7C\|net=1` 2 次（内存 UDP，合成客户端身份）；默认 `test-net` 回归（7-C 报告） | 同域两客户端争用 3 字节/1 报文；另一域可预留；取消后重试；进程退出无在途余额；**限制**：接收方向、真实 NIC 头/重传/背压未计费，未走管理器 IPC/物理 NIC |
| Task/能力/页/会话/审计等既有配额与全局上限 | DG-3/STAB-4 契约 | `Formal.QuotaPool`（任意域计数守恒，`admit_preserves`、`release_preserves`、`transfer_keeps_global`）、`Formal.Quota`（`transfer_conserves`、`only_admit_grows_global`）；假设抽象统一计数、无所有权转移生产 API/并发 | DG-3 账本实现与 host/guest 探针（7-C、7-G 报告引用）；本片不改 | 7-C/7-G 既有 host + QEMU 探针；本片未重跑 | 局部耗尽隔离他域、全局耗尽不伪装域隔离；多域合计可占满全局（公平/保留缺口）；每启动 1280 项能力历史不可回收（DG-5 报告限制） |

### B. 撤销（7-D / DG-2 / STAB-3）

| 关键性质 | COSIR 条款与操作 | Lean 模型与定理（含假设） | 实现字段/函数（`f61d479`） | 机器检查 | 故障反例 |
|---|---|---|---|---|---|
| 能力子树撤销/丢弃：根与后代失效、HeldBy 位置删除、子树外不变、原子与幂等、CDT/顺序保持；结构能力不可 drop；不传播到子项 | §4.5 `cap_drop`、§4.7 撤销边界（探索）、§6.2 失败原子、§4.2 派生树 | `Formal.Revoke`（36 定理）：`revoked_caps_desc`、`revoked_loc_outside`、`revoke_fail`、`revoke_idempotent`、`revoke_preserves_wf`、`revoke_sequence_preserves_wf`；`Formal.Drop`（10）：`drop_clears`、`drop_keeps_caps`、`drop_does_not_propagate`、`drop_structural_fails`、`drop_wrong_holder_fails`；`Location`（8）、`Move`（15）、`Container`（18）、`Subscription`（40）、`Audit`（21）、`AuditQuery`（23）。假设：Bootstrap host 参考模型、父 CapId 严格递减（燃料 `c+1` 完备）、保留 InMessage/InNamespace 位置、无并发/审计载荷/容器生命周期等价性 | `revoke_capability` `bootstrap.rs:8144`；`retire_capability :5638`；`drop_capability :5591`、`drop_capability_inner :5596`；`ns_destroy`（偏差，见限制） | host `bootstrap.rs` 反例（`revoked_message_token_is_delivered_without_resurrecting_authority :15772` 等）、`kernel/src/*` tests；QEMU `test-revoke`、`test-async`、`test-restart`（7-D 报告）；本片未重跑 | 重复 drop 幂等、根存活、错误所有者拒绝；消息中旧 token 交付不复活授权；`ns_destroy` 活动 Capability 只删位置不收槽（**已知偏差 `ISSUE-REVOKE-CONTAINER-001`**，见 `lean/README.md` 纠偏）；§4.7 无用户可调 `cap_revoke`；不证明并发撤销 |
| 槽 generation、退休容器句柄、Task cookie 代次、会话 client 完整 cookie 校验、死亡清出前拒绝新 cookie | §4.5/§11.8 容器位置保留、STAB-3 退休身份 | `Formal.Incarnation`（14 条定理声明，Checks 审计 12 条）：`alloc_check`、`freed_handle_rejected`、`free_then_alloc_no_revival`、`container_release_keeps_token`、`spawn_valid`、`reused_task_id_rejects_old_cookie`、`register_rejects_new_cookie_while_old_present`、`register_after_death_retires_old_cookie`、`select_client_requires_cookie`；**未列入 Checks 的辅助定理**：`freeSlot_at_live`、`alloc_slot_generation`。假设：单槽函数表、无子树遍历/审计容量/owner 槽配额/Gate/TLB/DMA/并发 | `alloc` `bootstrap.rs:1803`、`free :1825`；`Handle::next_generation` `kernel/src/handle.rs:83`；`Sessions::register` `prima-user/src/sessions.rs:68`；`user/services/src/service.rs` 会话退休扫描 | 宿主 `sessions.rs:300` `same_task_id_new_generation_requires_dead_client_retirement`；QEMU `test-revoke` 两轮十次死会话回收；`Formal.Incarnation` Checks 审计；**本片发现 `Checks/CpuQuota.lean` 与 `Checks/Incarnation.lean` 未列入 `scripts/ci.py` formal 元组**（见下） | QEMU 敏感实验（临时移除 client 退休循环）失败 `S9REVOKE\|case=session_slots;status=60`、`S9REVOKEDONE\|fail=1`（失败记录保留，恢复后重跑 PASS）；**限制**：owner 31 槽耗尽仅 host，未在 QEMU 耗尽；无多 CPU 同时撤销矩阵 |
| TLB/CPU 映射撤销：清叶→目标集→确认→才回收帧/根；未确认有界失败不跳过 | §7.2/§7.3 `memseg_map/unmap`、§8.2 `task_destroy` | `Formal.Tlb`（31 定理）：每 Task 缓存、命中/未命中、显式失效、新鲜性保持；`Formal.Memseg`（28）：双视图、W6 帧 owner、失败原子性。假设：模型抽象无 4 级页表/SMP shootdown/真实 PTE | `tlb.rs:223,275,354`；`stop.rs`；`bootstrap.rs` 映射/回收；`test-shootdown` 2/4 vCPU | 宿主 618+ 测试（x86_64 workspace，7-D 2026-12-26）；QEMU `test-shootdown` 2/4 vCPU 各两轮（7-D 复测引用）；本片未重跑 | `retire_safe`/`replace_order` 见证；延迟确认触发保护；**限制**：2/4 vCPU 仅消费者确认，不构成任意并发撤销/提交压力；模型不覆盖 shootdown 与 4 级页表 |
| DMA/设备：旧 IOVA 拒绝、重复注销 NotFound、reset 确认前不释放缓冲、无 IOMMU 时移交不可分配属主标记 | COSIR 不建模设备/DMA 登记；7-D 完成点表「设备/DMA」、7-F 设备约束 | **此前无模型**；本片新增 `Formal.DmaQuiesce`（17 定理）：`complete_accepts_matching`、`complete_rejects_stale_generation`、`complete_rejects_unknown_request`、`complete_preserves_generation_and_phase`、`beginStop_retains`、`beginStop_idempotent`、`confirmStop_requires_stopping`、`confirmStop_active_rejected`、`confirmStop_stopped_rejected`、`stop_timeout_retains_resources`、`release_requires_stopped_and_drained`、`release_rejects_active/stopping/pending`、`release_wellformed`、`stale_completion_rejected_after_release(_new_slot)`。假设：单个绑定槽、抽象 `active/stopping/stopped`、Bool 成员判定、`release` 合并释放与同槽 `gen+1` 复用；不建模 IOTLB/CCMD 寄存器、页哨兵、DMA 映射表、队列容量、并发、超时数值 | `iommu.rs:536 bind`、`:541 map_dma`、`:584 unmap_dma`、`:607 release_task`；`MAX_DOMAINS=8`、`MAX_BINDINGS=16`（`iommu.rs:19-20`）；`bootstrap.rs` DMA 登记/页表回收（7-D 2026-12-26 复测） | host x86_64 workspace 618 通过（7-D 复测引用）；QEMU `test-iommu` 两轮双盘、`test-storage` 24 条、`test-boot-disk`（7-G 报告）；本片未重跑；新 `Checks/DmaQuiesce.lean` 公理审计 | 旧 IOVA 请求返回匹配完成且整页哨兵不变、重复注销 NotFound、复位确认后再提交失败；CCMD 卡住时目标域/BDF 未交还且另一上下文未动；`DmaQuiesce` 锚：stop 未确认 `release` 为 none、旧 gen 完成复用后被拒；**限制**：模型不覆盖物理设备/IOMMU 硬件、并发交错或 Rust 细化；无 IOMMU 平台只保留既有 guest-physical DMA 语义 |
| 重启重新授权：新实例显式注册、旧 cookie/fd/OPEN 失效；WAL/请求去重/Unknown/Gate 授权丢失 | §4.6 位置移动、§6.2 原子、§13 审计；DG-2/DG-5 | `Formal.Incarnation`（cookie/session 部分）；`Formal.Subscription`（40：失去最后 `ExcSubscribe` 原子终止）；`Formal.Audit/AuditQuery`（44） | `gate.rs` 授权丢失 host 测试（7-D 报告）；`test-restart` 14 用例、`test-crash-points` 6 用例、`test-async` 13 用例 | QEMU 复跑（7-D 报告引用）；本片未重跑 | 旧 fd/OPEN 返回 `ESTALE`/失败；新 cookie 不含旧授权；**限制**：审计载荷完整性与并发未建模；会话 owner 槽耗尽未在 QEMU 验证 |

### C. 恢复（7-G / DG-5）

| 关键性质 | 契约与操作 | Lean 模型与定理（含假设） | 实现字段/函数（`f61d479`） | 机器检查 | 故障反例 |
|---|---|---|---|---|---|
| WAL 追加/前缀/压实双 bank/ACK 水位/重开/字节级扫描与记录编码；请求去重与 `Unknown` 不重放 | DG-5 协议；[WAL 段访问](../specs/2026-12-04-dg5-wal-segment-access.md) | `Formal.RecoveryWAL`（1162 定理，波次 1–45）；`Formal.RecoveryDedup`（27：pending/done 生命周期、重复 begin/complete 拒绝）；`Formal.RecoveryUnknown`（11：仅 unknown→done、查询映射）。假设：手工映照字节编码/字段边界，模型内固定容量/数值参数，无断电扇区/fsync/Rust 自动细化 | `prima-runtime/src/recovery/{recovery,requests,batch,switch,client,reconcile}.rs`；`BatchPhase` `batch.rs:38`；Store 崩溃点注入（控制面仅 feature 构建） | 宿主 `shared_crash_window` 20 项；QEMU `test-crash-points` 6 用例两轮、`test-restart` 14 用例、`test-async` 13 用例、`test-manager-recovery` 15 用例、`test-boot-disk`（7-G 2026-12-26 报告）；本片未重跑 | `Unknown` 禁止重放；重复 begin/complete 拒绝；日志重放为空操作；五窗口：受理前/Effect 后/Result 后查询与副作用；**限制**：不覆盖整机断电持久、默认 LibOS 客户端恢复会话、Gate 稳定请求身份、多组件并发崩溃/恢复中再崩溃；`Checks/RecoveryWAL.lean` 在 `scripts/ci.py` formal 元组内 |
| 监督者重启预算/截止期限/指数退避/epoch 耗尽有界停止，成功后重置连续失败 | DG-5 监督者协议（§DG-5-1）；[外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md) | `Formal.Supervisor`（36 定理）：`onFailure_restart`、`onFailure_giveUp_state`、`onFailure_exhaustive`、`onFailure_epoch_ge/le_max`、`onFailure_restarts_le`、`onFailure_restart_delay_bounds`、`onSuccess_clears_streak`、`runFailures_budget` 等。假设：纯策略状态机；`delayOf` 用 `Nat` 加与 `min(max)` 表达 u32 饱和（`max_delay ≤ u32::MAX` 时与 host 一致）；不创建 Task、不持段、不与内核交互、不建模机器字回绕 | `Supervisor` `prima-runtime/src/recovery/supervisor.rs:83`；`on_success :112`；`on_failure :119`；`prima-user/src/lib.rs:397` tick | `Checks/Supervisor.lean` 公理审计（无 `Classical.choice`/`sorryAx`/native）；宿主/QEMU 监督者崩溃、重启预算、段移交失败释放（7-G 引用）；本片未重跑 | 退避 10/20/25 后 `GiveUp(RestartsExhausted)`、epoch 停 4；首失败起 100 ms 截止；`u32::MAX` 直接 `GiveUp(EpochExhausted)`；六次失败串最多 3 次重启；**限制**：真实监督 Task 启动、段所有权交接与失败注入靠 QEMU 报告，无 Lean 模型 |
| Store 崩溃/恢复配额对账：零引用用户 Segment 回收、审计满/帧释放失败不回收、预算耗尽有界停止 | DG-5 恢复协议；[资源生命周期](../specs/2026-12-03-dg0-resource-lifecycle.md)；[DG-5 回收报告](2026-12-18-dg5-recovery-quota-reclaim.md) | **无专门 Lean 模型/定理**（配额模型不含 Segment 引用计数回收；`Formal.Memseg` 抽象帧 owner 不覆盖孤儿回收策略）；仅实现+host 反例 | `orphan_segment_slot` `bootstrap.rs:10864`；`reclaim_orphaned_segments(_with)` `:10884,10888`；触发点 `drop_capability_inner`/`memseg_unmap`/`drop_task_capabilities`/任务销毁收尾 | host `orphan_segment_slot_requires_no_capability_mapping_or_exec_mark :19717`、`orphan_segment_reclamation_destroys_unreferenced_user_segment :19659`；QEMU `test-crash-points`/`test-restart`/`test-manager-recovery`/`test-async` 回归（DG-5 报告） | 修复前第 3 次 Store 重建失败 `EAGAIN`（全局 64 对象配额泄漏）；修复后审计满/释放失败保留对象且不追加无记录事件；**限制**：每启动 1280 项通用能力历史不可回收，30 次快速崩溃循环第 6 次重建未完成自报（根因未单独定位）；无断电持久、无默认客户端恢复 |
| 驱动任务死亡/停止确认/迟到完成拒绝/资源复用 | 7-D 完成点表；7-G 驱动恢复矩阵；[7-F 设备约束](../specs/2026-12-22-stage7-7f-device-persistence.md) | 本片 `Formal.DmaQuiesce`（见 B 节 DMA 行）：旧代次完成在 `release` 后必须被拒、未确认不得释放；假设同上，不含多绑定/并发/超时 | `iommu.rs:536,541,584,607`；驱动对象重建仅存于 7-G 2026-12-26 报告引用的探针（幸存任务重建，不杀 BETA/跨任务移交 DMA 权限）；`bootstrap.rs:10864` 等回收 | 7-G 2026-12-26 `test-iommu`/`test-boot-disk`/`test-virtio-net`/动态五窗口；本片未重跑 QEMU；新 `Formal.DmaQuiesce` 17 定理与 Checks 审计 | 旧 IOVA 拒绝、复位后再次提交失败、复用描述符头拒绝旧票据；**限制**：驱动重建发生于幸存任务内，未杀死 BETA 或跨任务移交 DMA；动态应用与设备未在同一镜像组合；模型不解 IOTLB 硬件/并发 |

### 未覆盖、模型省略与显式缺口

- **DMA 完成与停止确认**：旧模型空白；本片新 `Formal.DmaQuiesce` 仅覆盖单一绑定槽内的
  generation 校验、停止阶段与确认后 `gen+1` 复用。不覆盖 IOMMU 寄存器/IOTLB/CCMD
  硬件、物理页哨兵、DMA 映射表与多点绑定、设备队列容量、超时数值/重试计数、Rust 细化
  或并发 CPU 交错；真实路径仍以 7-D/7-F/7-G 的 host 与 QEMU 证据为准。
- **资源移交**：`Formal.Supervisor` 不创建 Task、不持段，不建模监督者/管理器间段所有权
  移交（含移交失败有界停止）；`Formal.Revoke` 保留容器位置而内核退休槽位的偏差
  `ISSUE-REVOKE-CONTAINER-001` 仍只做了有界对齐；Store 崩溃后的零引用 Segment 回收
  没有 Lean 定理；1280 项能力历史预算未放宽也未形式化。
- **并发交错**：所有 `Formal.*` 模型都是单线程顺序转移或单步投影，不证明并发准入、
  撤销与提交重叠、跨 CPU tick、TLB shootdown、DMA 完成与重绑并发、弱内存；2/4 vCPU
  QEMU 证据只覆盖 TLB 消费者确认与每核计费/停放恢复计数，不代表任意并发矩阵。
- **`lean/README.md` 已列省略项**（本片不夸大）：CPU 多核并发 tick/内核域豁免/动态域表
  （`CpuQuota`）；生产字段细化与额度转移（`Quota`/`QuotaPool`）；`SpaceQuota` 抽象三域、
  无槽耗尽/u64 溢出/禁用模式/RedoxFS 块统计；`RecoveryWAL` 手工映照、无断电扇区/fsync；
  审计载荷完整性与并发（`Audit`/`AuditQuery`）；`KernelHandle` 单槽、不证明整表选择策略；
  `Memseg` 无 4 级页树/多页原子映射；`Tlb` 无 shootdown/4 级页表；`Cow` 无授权/异常帧；
  `Container`/`Move`/`Subscription` 的运行期并发、CAP 传递与 `created_at` 语义等边界见
  [Lean 映照契约](../../../lean/README.md)。
- **CI 审计缺口（本片发现）**：`scripts/ci.py` 的 `formal` 元组（`f61d479` 第 140 行）未含
  `CpuQuota`、`Incarnation`，也未含本片新增的 `SpaceQuota`、`DmaQuiesce`。因此
  `Checks/CpuQuota.lean`（17 定理）与 `Checks/Incarnation.lean`（仅 12 条；`Formal/Incarnation.lean`
  还有未被 Checks 列出的 `freeSlot_at_live`、`alloc_slot_generation` 两个辅助定理）当前
  不在 CI 审计链内。已在给 lead 的交接中提供精确元组替换内容；本片不改 `scripts/ci.py`。

## 二、Lean 补强与检查结果

| 项 | 内容（本次实跑） | 退出/观察 |
|---|---|---|
| 新模型 | `lean/Formal/SpaceQuota.lean`（44 定理）、`lean/Formal/DmaQuiesce.lean`（17 定理）；`lean/Formal.lean` 追加两个 `import` | 编译通过 |
| 公理审计 | `Checks/SpaceQuota.lean`、`Checks/DmaQuiesce.lean`；两文件输出均无 `sorryAx`/`Classical.choice`/`native`；依赖仅 `propext`/`Quot.sound`（部分无公理） | 两命令均退出 0；日志 `/tmp/formal_check_spacequota.log`、`/tmp/formal_check_dma.log` |
| 整套构建 | `cd lean && LEAN_NUM_THREADS=2 elan run leanprover/lean4:v4.36.0 lake build` | 退出 0，「Build completed successfully (60 jobs)」；日志 `/tmp/formal_lake_build4.log`。此前 7-C/7-D 报告中的线程创建上限失败为环境问题，本次通过，不改写其历史结论 |
| `#eval` 锚 | `SpaceQuota` 域拒绝/全局拒绝/内核域跳过每域、commit/abort/free/reclaim；`DmaQuiesce` 完成匹配/旧代次拒绝、停止前不可 release、确认后 `gen=2`、旧 gen 完成被拒 | 锚输出见 `/tmp/formal_lake_build4.log` 对应 `Formal/SpaceQuota.lean`、`Formal/DmaQuiesce.lean` 的 `info:` 行 |

供 lead 加入 `scripts/ci.py` formal 元组的精确内容（本片未改共享文件）：

```python
        checks = ('Audit', 'AuditQuery', 'Container', 'Cow', 'CpuQuota', 'DmaQuiesce', 'Drop',
                  'Incarnation', 'KernelHandleTable', 'Memseg', 'Move', 'Quota', 'QuotaPool',
                  'RecoveryDedup', 'RecoveryUnknown', 'RecoveryWAL', 'Revoke', 'SpaceQuota',
                  'Subscription', 'Supervisor', 'Tlb')
```

## 三、Rattle 试点首轮（`Handle::next_generation`）

| 字段 | 记录 |
|---|---|
| 标识与结论 | `handle.next_generation`：抽取函数的返回值与 32 位受检加一相符；`generation=MAX` 返回 `None` |
| 输入与契约 | `kernel/src/handle.rs:83` 代次字段；`Handle::new` 拒绝 index/generation 为 0（`:40` 起）；`next_generation` 在 `u32::MAX` 返回 `None`，调用方永久退役槽位。构造器合法性与槽位释放条件分开记录 |
| 直接依据 | `lean/refinement/Refinement/Handle.lean`：`source_successor_refines`（生成函数定义级对应）、`checked_successor_refines`（受检加一与 0 退休标记）、`source_release_generation_refines`（**以抽象释放成功为前提**）、`source_successor_no_revival`（释放后旧 gen 永不 Live）、`source_constructor_refines` |
| 信任假设 | Rust 前端（pinned nightly-2026-11-25）、Charon/Aeneas 及其 Rust core 模型、Lean 4.36.0 内核与公理审计范围（允许 `propext`/`Classical.choice`/`Quot.sound`）；QEMU 不参与此定理 |
| 未覆盖 | 具体槽位表全部调用点、并发回收、机器码与硬件行为；辅助函数无独立 COSIR 调用号；抽象来自 `Formal.KernelHandle` 单槽模型 |
| 重放与时效 | 输入哈希与 `source-manifest.json` 一致（见上表）；`git log` 显示 `kernel/src/handle.rs`/`lean/refinement` 自上一切片未变；未重跑前只引用原报告历史结论 |

本次实跑：

| 命令 | 结果与退出 | 关键观察 |
|---|---|---|
| `cargo test --offline --locked -p prima-kernel-core next_generation_stops_at_exhaustion` | 退出 0：`1 passed; 0 failed; 1 ignored; 36 filtered out` | 实际命中 `1 → Some(2)`、`u32::MAX−1 → Some(u32::MAX)`、`MAX → None` |
| `PATH=$HOME/.elan/bin:$PATH python3 scripts/check_handle_refinement.py` | 退出 0 | 5 条定理全部审计通过（依赖 `propext, Classical.choice, Quot.sound`）；输出 `PASS Rust source extraction, generated-code freshness, refinement and axiom audit` |
| 同上 `--mutation-test` | 退出 0（日志 `/tmp/formal_handle_mut.log`） | 变异 `self.generation.checked_add(1)` → `Some(1)` 被证明步骤拒绝：`target/handle-refinement-mutation.log` 记 `error: Refinement/Handle.lean:38:2: Tactic rfl failed`（LHS `next_generation h` 不等于 `Result.ok (h.generation.checked_add 1#u32)`）；脚本打印 `PASS source mutation (generation reset to 1) rejected by Lean proof` |
| 过期输入（隔离副本）：`git archive 6a35b06` 到 `/tmp/rattle-stale` + 在副本 `kernel/src/handle.rs` 追加注释 + 符号链接 `target`，运行副本脚本 | **退出 1（预期拒绝）** | `source/extraction manifest is stale; review and use --regenerate`；生产清单未改 |

记录反例：正例通过、变异被**证明义务**（而非工具缺失）拒绝、过期输入被清单守卫拒绝。
本试点为 harness 内复核，不改变 `scripts/ci.py` 门禁或阶段勾选。

## 四、7-H 同候选复核准备

### 冻结观察与独立宿主参考模型一致性（本次宿主实跑）

- 以 `include!` 方式在 `/tmp` 编译 `cosir/src/a64_compat.rs` 的副本（仅把文件头 `//!`
  注释改为 `//`，源文件 sha256 见上；副本哈希不同仅因注释替换），运行
  `reference_trace()`：输出 **61 行**，首行 `A64|boot|status=0`、末行
  `A64|frames_balanced|status=0`；全部行匹配 `A64|<case>|status=-?<int>`，case 名唯一。
- 对照 `arch/aarch64/abi/src/lib.rs` 的 `case_name` 表：61 个名称、无重复；与参考流
  case 集合**完全一致**（缺失/多余均为空）。顺序差异符合契约：`case_name` 按数值编号，
  参考流按执行顺序。
- 宿主测试 `cargo test --offline --locked -p prima-cosir --test a64_compat`：退出 0，
  `2 passed; 0 failed`（确定性/语法/关键拒绝断言）。
- 契约冻结的 `A64DONE|fail=0` 由内核/探针输出，不在 `reference_trace()` 内；`xtask`
  要求每轮恰一条且逐行同序相等。

### 重跑核对材料（QEMU 由 lead 串行）

1. **同候选前提**：`git rev-parse HEAD` 记录同一提交、`git status --porcelain` 为空（或
   明确登记 overlay 清单）；重算上表 sha256 与 `cosir/src/a64_compat.rs`、
   `arch/aarch64/abi/src/lib.rs`、`xtask/src/aarch64.rs` 一致。若任何冻结输入变化，
   按 7-H 契约 §6 更新契约并重新评审，不放宽参考行/轮次。
2. **命令**（需 `qemu-system-aarch64` 8.2.2 或环境变量 `PRIMA_QEMU_AARCH64` 指向该版本；
   `cargo run -q -p xtask --offline -- test-aarch64` 连续执行两次，每次内建两轮）：

```sh
PRIMA_QEMU_AARCH64=<qemu-system-aarch64-8.2.2> cargo run -q -p xtask --offline -- test-aarch64
```

3. **通过判据**：每次输出 `PASS aarch64 qemu round=1 cases=61`、`round=2 cases=61`、
   `PASS 7H AARCH64 cases=61 runs=2`；每轮串口（ignored `target/prima-os/aarch64-run{1,2}.log`）
   恰有一条 `A64DONE|fail=0`、全部 `A64|` 行与参考逐行同序相等且跨轮相等；超时（30 s）
   或信号终止失败。QEMU 8.2.2 半主机退出码实测为 1，不作为通过/失败证据（契约冻结）。
4. **本片未运行 QEMU**；以上为材料，不构成 7-H 证据汇总。**harness 内复核不替代组织级
   独立复核**；7-H 勾选保持 `[ ]`。

## 五、命令、退出码与限制汇总

| 命令 | 退出 | 观察/范围 |
|---|---|---|
| `git status --short`（开工） | 0 | 干净，`6a35b06` |
| `lake build`（`lean/`，`LEAN_NUM_THREADS=2`，v4.36.0） | 0 | 60 jobs；含新模块 |
| `Checks/SpaceQuota.lean`、`Checks/DmaQuiesce.lean` | 0 / 0 | 无 `sorryAx`/`Classical.choice`/`native`；仅 `propext`/`Quot.sound` |
| `cargo test --offline --locked -p prima-kernel-core next_generation_stops_at_exhaustion` | 0 | 1 passed |
| `check_handle_refinement.py`（正例 / `--mutation-test`） | 0 / 0 | 新鲜度+公理审计通过；变异在 `Refinement/Handle.lean:38` 拒绝 |
| 过期输入隔离副本脚本 | 1（预期） | `source/extraction manifest is stale` |
| `cargo test --offline --locked -p prima-cosir --test a64_compat` | 0 | 2 passed |
| `/tmp` 独立编译 `a64_compat.rs` 副本运行 `reference_trace()` | 0 | 61 行，名称集合与 `case_name` 一致 |
| `python3 scripts/docs.py self-test` | 0 | PASS；未运行 `docs.py build/check`（lead 串行） |
| QEMU、workspace 全套、lint、提交 | 未运行 | 由 lead 串行执行；本片不声称通过 |

**失败、反例与限制**：Rattle 变异与过期输入失败均保留为预期拒绝证据；7-C/7-D 报告的
历史失败（线程创建上限、W7 帧所有者、`test-revoke` 敏感实验、`test-storage` 挂起等）
不改写。本片 Lean 模型的证明均为 harness 内运行，未与 Rust 实现做自动细化；新增
`Formal.SpaceQuota`/`DmaQuiesce` 不提升任何证据等级，不证明生产路径正确。共享工作树
在开工后混入他人提交与未提交改动；本片读取了部分未提交实现文件仅作符号/行号定位，
未修改、未声称其通过本片验收。实现行号以 `f61d479` 为准，若工作树继续变化须重查。

## 阶段/profile 影响

不改变阶段 7 九轨退出条件、白名单、profile、预算或任何勾选；7-C/7-D/7-G/7-H 与阶段 7
保持 `[ ]`。不修改 `docs/authority/implementation-stages.md`、`reports/README.md` 或
生成目录；由 lead 决定是否更新索引与阶段证据链。

## 后继关系

补强[阶段 7 九轨缺口审查](2026-12-26-stage7-gap-review.md)「模型」段与 7-H 问句；沿用
[7-H 契约](../specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)、
[7-H 报告](2026-12-22-stage7-7h-aarch64-mechanisms.md)、
[7-C 报告](2026-12-20-7c-quota-completion.md)、
[7-D 报告](2026-12-20-7d-revocation-completion.md)、
[DG-5 回收报告](2026-12-18-dg5-recovery-quota-reclaim.md) 与
[Rattle 提案](../specs/2026-12-23-rattle-design-adoption.md)；不取代任何前序证据，
不构成组织级独立复核。重审触发：冻结输入/工具链变化、`scripts/ci.py` 元组更新、
新 Lean 切片或 QEMU 同候选重跑结果变化。
