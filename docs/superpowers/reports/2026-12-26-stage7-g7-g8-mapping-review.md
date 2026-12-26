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

1. 按配额、撤销、恢复三方面逐项核对 COSIR/契约条款、Lean 定理与 `Checks`、生产字段/函数、
   显式假设、机器检查与故障反例，并单独审计 `CpuQuota`、`Incarnation`、`SpaceQuota`、
   `DmaQuiesce` 四个模型的证明范围是否覆盖生产路径，以及 R3 的停止/失效确认来源。
2. 按九轨（7-0、7-A..7-H）汇总当前证据报告、已覆盖判据、缺口、复现命令、重审触发条件，
   并给出供后续外部/组织级独立复核使用的只读问题与检查清单。

**结论边界**：本报告是 harness 内的只读文档/代码核对，**不是组织级独立复核**，不替代
签署前置条件；不勾选任何子轨或阶段 7；不修改实现、契约、阶段跟踪表、索引或生成目录。
基线为 `30cc32e`（开工时 `git status --short` 仅 `.gitignore`）。写作期间 lead 推进了
`b4fd77e`（R7）、`eee2be0`（R5）、`a06fd17`（R1）、`74bc26e`（R8）四个提交，共享工作树
另有 R2/R3 未提交改动；本报告的符号行号**以 `git show 30cc32e:<path>` 核对**，基线后
变化在文中单独标注，其余映射在相关切片提交后须重查。本片未运行 `cargo test`、
`lake build`、QEMU、`xtask` 或 `docs.py build/check`，所有测试/QEMU/Lean 结果均为引用
并标注来源。

**关键发现**

- `scripts/ci.py` 的 `formal` 元组（`30cc32e` 第 141–149 行）已含全部 21 个
  `Checks/*.lean`（含 `CpuQuota`、`Incarnation`、`SpaceQuota`、`DmaQuiesce`）及
  `check_handle_refinement.py --mutation-test`，此前 G7 报告的“CI 元组缺 4 个 Checks”
  已由 `1819af3` 关闭。但 `Formal.Incarnation` 文件有 14 条定理，`Checks/Incarnation.lean`
  仅 `#print axioms` 12 条；`freeSlot_at_live`、`alloc_slot_generation` 两个辅助引理未
  直接列入审计（它们被已审计的 `free_then_alloc_no_revival` 使用）。
- 四个模型（以及其余 `Formal.*`）都是**抽象参考模型或纯状态机类比**，除
  `Handle::next_generation` 的单槽 Aeneas 细化（`lean/refinement/Refinement/Handle.lean`）
  外没有 Lean 到生产 Rust 的细化证明；模型通过不证明生产路径正确。
- **R3 缺口在基线 `30cc32e` 仍成立**：`driver_recovery::takeover` 在完成旧任务死亡等待、
  重绑、复位读回和已知块读回**之后**才构造 `ReuseGate`，并传入固定值
  `confirm_device_stopped(0)`、`confirm_dma_invalidated(true, true)`，三处返回值被
  `let _ =` 忽略（`prima-user/src/driver_recovery.rs:634-637`）；`TakeoverResult.proof`
  即来自这个后置门（`:668`）。服务管理器在 `takeover` 返回后才向 `DriverSupervisor`
  报双确认并绑定管理器自身 cookie（`user/services/src/servicemgr.rs:862-894`）。设备
  停止读回（`Device::reset_confirmed()`）与内核 IOMMU 失效确认（`bind` 不再返回
  `Error::Again`）是真实控制流证据，但没有分别作为结果送入 `ReuseGate`/监督状态机；
  `dma_invalidated=true` 是字面量。写作时 R3 成员正在改这些文件（未提交），本报告
  不预判其结果。
- `Formal.DmaQuiesce` 的 `complete(gen, req)`/`release` 状态机没有一一对应的生产函数；
  最接近的 Rust 对象是纯用户态 `CompletionGate`/`ReuseGate` 与
  `prima-user::supervision::DriverSupervisor`（均只有宿主状态机测试），内核
  `iommu.rs` 的 `release_task` 检查的是 CCMD/IOTLB 失效确认与绑定保留，不含
  `(generation, request)` 完成校验。
- `Formal.SpaceQuota` 未覆盖生产 `SpaceQuota::add_committed`（RedoxFS 启用配额时扫描
  既有对象基线会调用，`fs/redoxfs/src/lib.rs:304`）、禁用模式、u64 溢出分支、16 域/
  64 预留容量与 `idle_domain` 复用；`Formal.CpuQuota` 未覆盖内核域 0 豁免、32 槽
  动态表/回收、跨周期区间裁剪和并发计费；`Formal.Incarnation` 未覆盖生产全局
  `next_generation` 单调计数器、固定表容量/owner 槽/每进程会话上限、tombstone 与
  并发；`Formal.Supervisor` 不建模 Task 创建与持久段所有权移交，Store 崩溃后的零引用
  Segment 回收无 Lean 模型；所有 `Formal.*` 均为单线程顺序转移，不建模并发交错。
- 基线后新提交影响：`a06fd17`（R1）已把 `recovery_skip_target(next_seq, completed)`
  改为按实际跨度检查并新增 3 个宿主测试（含 10000 批循环），但基线 `30cc32e` 的
  `recovery_skip_target(next_seq)` 仍是缺口报告所述绝对序号检查；R1 尚无独立报告和
  QEMU 全回归记录。`eee2be0`（R5）增加账本反例测试但未见对应报告提交；`b4fd77e`
  （R7）只提交 B/C/D 变体工具与准备报告，B/C/D 未运行。`74bc26e`（R8）提交
  [十组证据包/smoke/aarch64 预检报告](2026-12-26-stage7-clean-candidate-gapfix.md)、
  `ci.py` 缺 `qemu-system-aarch64` 预检、独立 `smoke` 作业与宿主测试，明确未运行完整
  CI/QEMU。R2/R3/R4/R6 在核对时未提交。

## 基线与输入

- 代码/文档基线：`30cc32e6b2d81b27c4a2f579f7916492bc1c4a98`（`docs(stage7): 更新九轨
  缺口复审与 R1–R9 验收判据`）。工作期间 `HEAD` 推进到
  `74bc26e`（`feat(stage7-0): R8 补齐 aarch64 预检、独立 smoke 作业与串行矩阵`）；
  `git status --short` 出现 R2/R3 对 `libos/linux/src/linux_store.rs`、
  `prima-runtime/src/async_batch.rs`、`prima-user/src/{driver_recovery,lib}.rs`、
  `user/drivers/src/block.rs`、`user/services/src/{beta,servicemgr}.rs` 等的未提交修改，
  lead 另有已暂存的索引/主题/计划文件更新。这些未提交改动不进入本报告证据；
  `driver_recovery.rs` 的 R3 行号以 `30cc32e` 为准。
- 工具链（引用）：Lean `leanprover/lean4:v4.36.0`（`lean/lean-toolchain`）；宿主 Rust
  `nightly-2026-09-17`（`rust-toolchain.toml`）；细化锁
  `lean/refinement/toolchain.lock.json`。本片未重跑构建。
- 已核对哈希（`sha256sum`，与 G7 报告/`source-manifest.json` 一致）：
  `kernel/src/handle.rs` `526cfcbfd073bdaf171d4ea87988704bfd075d1bdb27b7200483750dea1fbd59`；
  `lean/refinement/source.rs` `a55120205f1e089cbcc1a8a3cfa30944882fbca37e411dccf15308f9b68a9f4a`；
  `lean/refinement/toolchain.lock.json` `3a97f41d5182fe6eba1d4f8dd986e9e6c05205f87fccd43482181bce83e9db7e`；
  `lean/refinement/Refinement/Generated/{Funs,Types}.lean`
  `59621128...1a` / `e0cf40c6...8b`。7-H 冻结输入
  `cosir/src/a64_compat.rs`、`cosir/tests/a64_compat.rs`、`arch/aarch64/abi/src/lib.rs`、
  `xtask/src/aarch64.rs`、7-H 契约与报告哈希均与
  [G7 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md) 记录一致。
- 上位依据：[阶段 7 范围裁决](../specs/2026-10-31-stage7-scope-decisions.md) G7/G8 与
  §7.1；[九轨退出条件](../../authority/implementation-stages.md#九轨退出条件)；
  [COSIR 原语规范](../../authority/cosir-primitives.md)；[Lean 映照契约](../../../lean/README.md)；
  [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)；
  [驱动实例监督契约](../specs/2026-12-26-supervisor-driver-instance-supervision.md)；
  [驱动任务死亡截止契约](../specs/2026-12-26-driver-task-death-recovery.md)；
  [客户端身份恢复契约](../specs/2026-12-26-stage7-client-identity-recovery.md)。

## 一、G7 逐项映射（行号以 `30cc32e` 核对）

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

| 关键性质 | 契约/操作 | Lean 模型、定理与假设 | 生产实现（`30cc32e` 行号） | 机器检查（引用） | 故障反例/限制 |
|---|---|---|---|---|---|
| CPU 周期预算、`used > budget` 才节流本域、另一域可运行、周期补给、累计计费 | DG-3；7-C-S §2 | `Formal.CpuQuota`（`lean/Formal/CpuQuota.lean`，17 定理）：`empty_wellformed`、`chargeA_within_not_throttled`、`chargeA_over_throttled`、`chargeA_leaves_B`、`chargeA_preserves_B_throttle/budget`、`chargeA_accounting`、`throttle_monotone`、`refill_*`（4 条）、`pick_prefers_unthrottled_A`、`throttled_A_other_domain_runs`、`both_throttled_no_candidate`、`throttled_A_refill_recovers`、`non_throttled_within_budget`。假设：两个固定用户域 A/B、离散 `Nat` 计数、无内核域豁免/动态域表/时钟换算/并发 | `kernel/src/quota.rs`：`CPU_PERIOD_NS:2`、`CPU_BUDGET_NS:4`、`MAX_CPU_DOMAINS:6`、`CpuQuota:26`、`used:79`、`throttled:88`（域 0 豁免 :89-91，表满返回 :97）、`charge_interval:103`、`charge:113`、`epoch:156`；`arch/x86_64/kernel/src/quota.rs`：`now_ns:28`、`tick:33`、`throttled:41`、`task_domain:47`、`task_throttled:52`、`probe_cpu_quota:66`；`preempt_tick` `arch/x86_64/kernel/src/preempt.rs:206`（计费 :231-232，选择过滤 :234）；`pick_next_where` `arch/x86_64/kernel/src/sched.rs:1033,1044` | `Checks/CpuQuota.lean` 17 条公理审计（在 `scripts/ci.py:141` formal 元组）；宿主 `kernel/src/quota.rs` 3 项（并发区间、迟到/跨界样本、32 槽饱和回收）与 `arch/x86_64/kernel/src/quota.rs` 6 项；QEMU `test-smp-runtime`/`test-smp-stress` 五轮计费/定时器掩码 1/3/15 与停放/恢复 14/14…23/23（[7-C 收口报告](2026-12-20-7c-quota-completion.md#2026-12-26-每核计费与来宾设备耗尽复测)） | 宿主反例：并发区间相加不推进墙钟、迟到/跨界不重算、32 槽饱和不驱逐活跃预算；QEMU 跨预算 14–24 次、停放/恢复合计 93 次；限制：TSC 间隔含缺页/异常/宿主暂停，非硬实时上界，时钟漂移未测，模型未逐步细化生产 `CpuQuota` |
| 磁盘已分配空间：预留先全局后每域、内核域跳过每域但占全局、失败不改账、commit ≤ 预留并退余额、abort 释放、free 截断、域退出只回收未提交预留 | 7-C-S §1,§3；DG-3 | `Formal.SpaceQuota`（`lean/Formal/SpaceQuota.lean`，44 定理）：良构 `empty/reserve/commit/abort/free/reclaim_wellformed`；准入拒绝 `reserve_global_rejected`、`reserve_domain_rejected`、`reserve_kernel_skips_domain_limit`、`commit_unknown/over_reserved_rejected`、`abort_unknown_rejected`；账目 `reserve_committed_unchanged`、`reserve_adds_reserved`、`reserve_total_grows`、`commit_success`、`commit_then_commit_rejected`、`abort_success`、`abort_releases_reservation`、`abort_then_commit_rejected`、`free_bounded`、`reclaim_reserved_self/other`、`reclaim_totalReserved`、`reclaim_then_commit_rejected`，加列表引理（`findRes_*`、`sumOver/sumFor_eraseRes_of_find`、`eraseRes_*`、`removeDomain_*`）。假设：抽象三域 A/B/K、`Nat` 无溢出、`IdsUnique` 与 `id < nextId` 良构、无禁用模式/槽耗尽 | `prima-runtime/src/device/quota.rs`：`KERNEL_DOMAIN:26`、`MAX_SPACE_DOMAINS:1059`（16）、`MAX_SPACE_RESERVATIONS:1061`（64）、`SpaceQuotaLimits:1065`、`SpaceQuota:1171`、`reserve:1235`、`commit:1312`、`abort:1335`、`add_committed:1353`、`free:1399`、`reclaim_domain:1419`、`idle_domain:1446`；RedoxFS `fs/redoxfs/src/lib.rs`：`enable_space_quota:288`、`add_committed` 基线 :304、`space_quota:311`、`reserve_space:324`、`settle_space:333`、`drop_space:345` | `Checks/SpaceQuota.lean` 44 条审计（CI formal）；宿主 `prima-runtime/tests/dg3_space_quota.rs` 8 项、`fs/redoxfs/tests/space_quota.rs` 4 项（G7 报告引用，本片未重跑）；QEMU `test-storage` `Q7C|space=1` 2 次（仅模式 0 首次启动，[7-C 收口报告](2026-12-20-7c-quota-completion.md)） | 单域 11>10 拒绝且他域可写、全局 13>12 拒绝且释放不锁存、commit 超额拒绝不改账、重复 commit/abort 拒绝、域退出保留已提交；限制：保守块上界可提前拒绝；重命名/删除的父目录元数据缩小不逐一退费；无额度转移；QEMU 只覆盖模式 0 首次启动单次超额，未注入 16 域/64 预留耗尽；`add_committed`/禁用模式未建模 |
| 块 I/O 在途字节+请求数：提交前准入、完成/失败/取消退费、租约归零、错误分类 | 7-C-S §4；DG-3-4；驱动死亡契约「盘侧容量边界」 | 仅通用计数 `Formal.Quota`（13 定理）/`Formal.QuotaPool`（16 定理）；**无块租约状态机模型**（租约 id、`admit_block`/`settle_block`、`FailStopped` 未建模） | `IoQuotaLedger:287`、`admit:365`、`reclaim_domain:453`、`admit_block:1025`、`settle_block:1034`、`KERNEL_DOMAIN:26`；`prima-user/src/disk_service.rs`（配额接入；见 `30cc32e` 原文件） | 宿主 `disk_service` 配额反例与 `driver_recovery` 8 项（64 槽先耗尽、域额度 vs 槽、全局 fail-stop、设备队列 vs 超时）；QEMU `Q7C|block=1` 20 次；生产常量 64 租约槽 < 每域 4096 请求（[容量报告](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)） | 同域拒绝/他域准入、失败/取消释放、请求维独立耗尽、在途归零、不锁存租约表满；限制：生产 4096 请求与全局 16384 在 64 槽下不可达；`disk_service` 对四类配额错误统一 `ctl+20=1`（基线）；按 Task cookie 而非 Process 能力空间计费；超时终态归类待裁决；`DiskBytes` 4081 笔先于 4096 请求；未建模租约状态机 |
| 网络带宽：发送方向在途线字节+报文、SENDTO_BEGIN 快照/退出清理、真实 virtio-net 计量 | 7-C-S §5 | 通用 `Quota`/`QuotaPool` 计数；**无 `NetworkQuota` 模型**（`NetworkCharge`/`payload_bytes`/`is_consistent` 未建模） | `prima-runtime/src/device/quota.rs`：`NetworkQuota:755`、`NetworkCharge:709`（`30cc32e` 行号以基线为准）、`reserve:822`、`reserve_with_payload:832`、`release:930`；`prima-user/src/network.rs`、`user/drivers/src/net.rs`、`prima-user/src/net_probe.rs`（`30cc32e` 版本） | QEMU `test-virtio-net` 两轮：既有 `NET|` 行 + 新增 `NET|qreject=1;qbp=1;qreset=1;qstale=1`、`qsettled=380,320,5`、`qreleased=76,1`、`qinflight=0,0`、`qconsistent=1`（[容量报告](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)）；QEMU `Q7C|net=1` 2 次（内存 UDP）；宿主 `prima-drivers`/`prima-user` 测试 | 同域 3 字节/1 报文争用、他域可预留、取消后重试、退出无在途；真实 NIC 发送背压；限制：接收方向未计费；TX 最多 4 帧/6104 字节远低于生产 1 MiB/4096；`NetworkCharge: Copy` 复制后重复结算不被账本检测；无生产转移 API |
| Task/能力/页/会话/审计等既有配额与全局上限 | DG-3/STAB-4 | `Formal.Quota`（13）/`Formal.QuotaPool`（16）计数守恒与局部隔离；假设抽象统一计数、无生产并发/所有权转移 | DG-3 账本实现与既有探针（7-C/7-D 报告） | 既有 host/QEMU 探针；本片未重跑 | 局部耗尽隔离他域、全局耗尽不伪装域隔离；多域合计可占满全局（公平/保留缺口）；每启动 1280 项能力历史不可回收（DG-5 报告限制） |

### 3. 撤销

| 关键性质 | COSIR 条款与操作 | Lean 模型、定理与假设 | 生产实现（`30cc32e` 行号） | 机器检查（引用） | 故障反例/限制 |
|---|---|---|---|---|---|
| 能力子树撤销/丢弃：根与后代失效、HeldBy 位置删除、子树外不变、原子与幂等、结构能力不可 drop、不传播到子项 | §4.5 `cap_drop`、§4.7 撤销边界（探索）、§6.2 失败原子、§4.2 派生树 | `Formal.Revoke`（36 定理，可执行 `descB` 燃料 `c+1`）：`revoked_caps_desc`、`revoked_loc_outside`、`revoke_fail`、`revoke_idempotent`、`revoke_preserves_wf`、`revoke_sequence_preserves_wf`；`Formal.Drop`（10）：`drop_clears`、`drop_keeps_caps`、`drop_does_not_propagate`、`drop_structural_fails`、`drop_wrong_holder_fails`；`Location` 8、`Move` 15、`Container` 18、`Subscription` 40、`Audit` 21、`AuditQuery` 23。假设：Bootstrap host 参考模型、父 CapId 严格递减、保留 InMessage/InNamespace 位置、无并发/审计载荷/容器生命周期等价性 | `arch/x86_64/kernel/src/bootstrap.rs`：`drop_capability:5591`、`drop_capability_inner:5596`、`retire_capability:5638`、`revoke_capability:8144`、`task_destroy:8935`、`ns_destroy`（偏差见下）；`prima-user/src/scheduler` 无关 | 宿主 `bootstrap.rs` 反例（`revoked_message_token_is_delivered_without_resurrecting_authority` 等，见 7-D 报告）、x86_64 workspace 618 通过（7-D 复测引用）；`Checks/Revoke.lean`、`Checks/Drop.lean` 等在 CI formal 元组；QEMU `test-revoke` 两轮十次死会话回收（7-D） | 重复 drop 幂等、根存活、错误所有者拒绝、消息旧 token 不复活；`ns_destroy` 活动 Capability 只删位置不收槽（**已知偏差 `ISSUE-REVOKE-CONTAINER-001`**，`lean/README.md` 纠偏与有界对齐）；§4.7 无用户 `cap_revoke`；不证明并发撤销 |
| 槽 generation、容器句柄、Task cookie 代次、会话 client 完整 cookie、死亡清出前拒绝新 cookie | §4.5/§11.8 位置保留、STAB-3 退休身份 | `Formal.Incarnation`（`lean/Formal/Incarnation.lean`，14 定理；`Checks/Incarnation.lean` 审计 12）：`alloc_check`、`freed_handle_rejected`、`free_other_slot_preserved`、`free_idempotent`、`free_then_alloc_no_revival`、`container_release_keeps_token`、`spawn_valid`、`reused_task_id_rejects_old_cookie`、`valid_unique_generation`、`register_rejects_new_cookie_while_old_present`、`register_after_death_retires_old_cookie`、`select_client_requires_cookie`；**未直接列入 Checks 的 2 条**：`freeSlot_at_live`、`alloc_slot_generation`。假设：单槽函数表、`spawn` 传入任意新 generation、无表容量/owner 槽/审计/Gate/TLB/DMA/并发 | `arch/x86_64/kernel/src/bootstrap.rs`：`CapabilitySlotTable:1756`、`alloc:1803`、`free:1825`、`check:1841`、`task_cookie:12297`、`create_with_entry:1190-1228`（全局 `next_generation` 见 :1109,:1144,:1198,:1202,:12610）、`check_fork_inner:13046`（`next_generation > u32::MAX` 拒绝）；`kernel/src/handle.rs:83` `next_generation`；`prima-user/src/sessions.rs`：`MAX_CLIENTS:5`（18）、`MAX_OWNERS:6`（32）、`MAX_SESSIONS_PER_PROCESS:8`、`client:46`、`register:68`；`user/services/src/service.rs:1471-1505` 死亡会话回收扫描 | `Checks/Incarnation.lean` 12 条公理审计（CI formal）；宿主 `sessions.rs:300 same_task_id_new_generation_requires_dead_client_retirement`、`bootstrap.rs:15914 reused_task_id_gets_a_new_incarnation_cookie`、`handle.rs:129 next_generation_stops_at_exhaustion`；QEMU `test-revoke` 两轮十次死会话回收；7-D 敏感实验移除退休循环失败 `S9REVOKE|case=session_slots;status=60`（失败保留，恢复后 PASS）；Rattle `check_handle_refinement.py --mutation-test`（见 §7） | QEMU 敏感反例证明确实需要退休扫描；`Formal.Incarnation` 受限：生产用全局递增计数器保证同 id 新 generation，模型假设任意不同 gen；生产 `register` 还检查 id 范围/非零 generation/每进程上限/owner 槽；`freeSlot` 单槽模型不证明整表最小槽策略与保留区间；owner 31 槽耗尽仅 host；无多 CPU 同时撤销矩阵 |
| TLB/CPU 映射撤销：清叶→目标集→确认→才回收帧/根；未确认有界失败不跳过 | §7.2/§7.3 `memseg_map/unmap`、§8.2 `task_destroy` | `Formal.Tlb`（31 定理）：每 Task 缓存、命中/未命中、显式失效、新鲜性保持；`Formal.Memseg`（28）：双视图、W6 帧 owner、失败原子性。假设：抽象无 4 级页表/SMP shootdown/真实 PTE | `arch/x86_64/kernel/src/tlb.rs`（`shootdown_range:349`、`service_pending:291`，当前树较 `f61d479` 有改动）；诊断 `arch/x86_64/kernel/src/diagnostics/shootdown.rs:110,115`（`retire_safe`/`replace_order`）；`arch/x86_64/probe/src/shootdown_probe.rs:12,17`；bootstrap 映射/回收 | `Checks/Tlb.lean`（31）、`Checks/Memseg.lean`（28）在 CI formal；`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` 618 通过 1 忽略（7-D 复测引用）；QEMU `test-shootdown` 2/4 vCPU 各两轮（7-D 复测引用）；`test-smp-stress` 2/4 vCPU TLB 已确认=发起计数（[7-B 报告](2026-12-20-stage7-7b-smp-runtime.md#补齐空闲回收后的验证)） | `retire_safe==1`、`replace_order==rounds` 见证；延迟确认触发保护；限制：2/4 vCPU 仅消费者确认计数，不构成任意并发撤销/提交压力；模型不覆盖 shootdown 与 4 级页表 |
| DMA/设备：旧 IOVA 拒绝、重复注销 NotFound、复位确认前不释放缓冲、无 IOMMU 时移交不可分配属主标记 | COSIR 不建模；7-D 完成点表「设备/DMA」、7-F 约束、驱动死亡截止契约 | `Formal.DmaQuiesce`（17 定理，见 §5.4）：完成匹配/旧代次拒绝/未知请求拒绝、停止阶段、超时保留、`release` 仅 `stopped` 且无 pending、复用 `gen+1` 后旧 gen 完成拒绝。假设：单绑定槽、抽象三阶段、Bool 成员判定、`release` 合并释放与同槽复用；不建模 IOTLB/CCMD 寄存器、页哨兵、DMA 映射表、队列容量、并发、超时数值 | `arch/x86_64/kernel/src/iommu.rs`：`MAX_DOMAINS:17`、`MAX_BINDINGS:18`、`Domain:55`、`Binding:62`、`invalidate:379`、`invalidate_context:394`、`invalidate_iotlb:398`、`bind:438/536`、`release_task:494/607`、`map_dma:541`、`unmap_dma:584`；`bootstrap.rs:9264-9265 release_device_state→iommu::release_task`；`prima-user/src/driver_recovery.rs`（`ReuseGate:132`、`CompletionGate:249`、`takeover:547`、固定确认值 :634-637）；`prima-user/src/lib.rs:712 DriverSupervisor` | `Checks/DmaQuiesce.lean` 17 条审计（CI formal）；宿主 x86_64 workspace 618 通过（7-D 复测引用）；`test-iommu` 两轮双盘、`test-storage` 24 条、`test-boot-disk`、`test-driver-death` 两轮 `DRVDEATH|` 9 行（[驱动死亡报告](2026-12-26-driver-task-death-recovery.md#lead-串行-qemu-验收2026-12-26)） | 旧 IOVA 返回匹配完成且整页哨兵不变、重复注销 NotFound、复位后再次提交失败；CCMD 卡住保留绑定/BDF 且另一上下文未动；`DmaQuiesce` 锚：未确认 `release=none`、旧 gen 完成后被拒；限制：模型无细化到 Rust/硬件；R3 固定确认值/后置门控见 §5.4；无 IOMMU 平台只保留 guest-physical DMA 语义 |
| 重启重新授权：新实例显式注册、旧 cookie/fd/OPEN 失效；WAL/请求去重/Unknown/Gate 授权丢失 | §4.6 位置移动、§6.2 原子、§13 审计；DG-2/DG-5 | `Formal.Incarnation`（cookie/session 部分）；`Formal.Subscription`（40：失去最后 `ExcSubscribe` 原子终止）；`Formal.Audit/AuditQuery`（44） | `arch/x86_64/kernel/src/gate.rs`（授权丢失清请求/等待，见 7-D 报告）；`bootstrap.rs` 任务销毁、`release_device_state`；`node` Store 恢复 | 宿主 gate 授权丢失测试（7-D 报告）；QEMU `test-restart` 14 用例、`test-crash-points` 6 用例、`test-async` 13 用例（7-D/7-G 报告引用）；`Checks/Subscription.lean` 等 | 旧 fd/OPEN 返回 `ESTALE`/失败；新 cookie 不含旧授权；限制：审计载荷完整性与并发未建模；会话 owner 槽耗尽未在 QEMU 验证 |

### 4. 恢复

| 关键性质 | 契约与操作 | Lean 模型、定理与假设 | 生产实现（`30cc32e` 行号） | 机器检查（引用） | 故障反例/限制 |
|---|---|---|---|---|---|
| WAL 追加/前缀/压实双 bank/ACK 水位/重开/字节级扫描与记录编码；请求去重、`Unknown` 不重放、对账 | DG-5 协议；WAL 段访问契约 | `Formal.RecoveryWAL`（1162 定理，波次 1–45）；`Formal.RecoveryDedup`（27：pending/done、重复 begin/complete 拒绝、已完成重放空操作）；`Formal.RecoveryUnknown`（11：仅 unknown→done、查询映射）。假设：手工字节映照/固定容量数值、无断电扇区/fsync/Rust 自动细化 | `prima-runtime/src/recovery/batch.rs:38` `BatchPhase`（BeforeAdmit/AfterAdmit/AfterEffect/AfterExecution/AfterResult）；`requests.rs:132` `RequestLog`、`admit:470`、`effect:514`、`complete:550`、`unknown:582`、`query:620`、`acknowledge:312`、`compact_into:384`；`switch.rs:33` `SwitchControl`、`compact_and_publish:165`、`attach_active:213`；`reconcile.rs:35`；`client.rs:57` `decide`、`:79` `decide_class`、`:113` `classify_request_page`、`:223` `QueryTracker`、`:330` `resolve`；`libos/linux/src/linux_store.rs:581 receive_store`、`:1383 exchange_v2` | `Checks/RecoveryWAL/Dedup/Unknown.lean` 在 CI formal；宿主 `shared_crash_window` 20 项（G7 报告引用）；QEMU `test-crash-points` 6 用例两轮、`test-restart` 14、`test-async` 13、`test-manager-recovery` 15、`test-boot-disk`（7-G 报告引用） | `Unknown` 禁止重放；重复 begin/complete 拒绝；日志重放为空操作；五窗口受理前/Effect 后/Result 后查询与副作用；限制：不覆盖整机断电持久、默认 LibOS 客户端恢复会话、Gate 稳定请求身份、多组件并发崩溃/恢复中再崩溃；**未建模**客户端快进上限 `MAX_RECOVERY_SKIP`/`recovery_skip_target`（R1）、`Producer::try_publish`/尾指针/通知失败（R2）、`receive_store` 无总期限轮询（R2） |
| 监督者重启预算/截止期限/指数退避/epoch 耗尽有界停止、成功后重置连续失败 | DG-5-1 监督者协议；DG-5-4 预算 | `Formal.Supervisor`（36 定理）：`onFailure_restart`、`onFailure_giveUp_state`、`onFailure_exhaustive`、`onFailure_epoch_ge/le_max`、`onFailure_restarts_le`、`onFailure_restart_delay_bounds`、`onSuccess_clears_streak`、`runFailures_budget` 等。假设：纯策略状态机；`delayOf` 用 `Nat` 加 `min(max)` 表达 u32 饱和（`max_delay ≤ u32::MAX` 时与 host 一致）；不创建 Task、不持段、不与内核交互、不建模机器字回绕 | `prima-runtime/src/recovery/supervisor.rs`：`RestartPolicy:17`、`RestartDecision:64`、`Supervisor:83`、`on_success:112`、`advance_epoch_to:120`、`on_failure:129`；`prima-user/src/lib.rs:434 tick`（`ManagerSupervisor`/`SupervisorLoop`）；`prima-user/src/lib.rs:712 DriverSupervisor`（独立纯状态机，无 Lean 模型） | `Checks/Supervisor.lean` 36 条审计（CI formal）；宿主/QEMU 监督者崩溃、重启预算、段移交失败释放（7-G 报告引用）；`Supervisor::advance_epoch_to` host 测试（监督者接管报告） | 退避 10/20/25 后 `GiveUp(RestartsExhausted)`、epoch 停 4；首失败起 100 ms 截止；`u32::MAX` 直接 `GiveUp(EpochExhausted)`；六次失败串最多 3 次重启；限制：真实监督 Task 启动、段所有权交接与失败注入靠 QEMU，无 Lean 模型 |
| Store 崩溃/恢复配额对账：零引用用户 Segment 回收、审计满/帧释放失败不回收、预算耗尽有界停止 | DG-5 恢复协议；DG-0 资源生命周期；DG-5 回收报告 | **无专门 Lean 模型/定理**（配额模型不含 Segment 引用计数回收；`Formal.Memseg` 抽象帧 owner 不覆盖孤儿回收策略）；仅实现+host 反例 | `bootstrap.rs:10864 orphan_segment_slot`、`:10884/:10888 reclaim_orphaned_segments(_with)`；触发点 `drop_capability_inner`/`memseg_unmap`/`drop_task_capabilities`/任务销毁收尾 | 宿主 `bootstrap.rs:19717 orphan_segment_slot_requires_no_capability_mapping_or_exec_mark`、`:19659 orphan_segment_reclamation_destroys_unreferenced_user_segment`；QEMU `test-crash-points`/`test-restart`/`test-manager-recovery`/`test-async` 回归（DG-5 回收报告） | 修复前第 3 次 Store 重建失败 `EAGAIN`（全局 64 对象配额泄漏）；修复后审计满/释放失败保留对象且不追加无记录事件；限制：每启动 1280 项通用能力历史不可回收；30 次快速崩溃循环第 6 次重建未完成自报（根因未单独定位）；无断电持久、无默认客户端恢复 |
| 驱动任务死亡/停止确认/迟到完成拒绝/资源复用 | 7-D 完成点表；7-G 驱动恢复矩阵；7-F 设备约束；驱动死亡截止契约；驱动实例监督契约 | `Formal.DmaQuiesce`（见 §5.4）；`Formal.Incarnation`（cookie）；`Formal.Supervisor`（预算）；**DriverSupervisor 无 Lean 模型** | `prima-user/src/driver_recovery.rs`：`ReuseGate:132`、`CompletionGate:249`、`takeover:547`（固定确认 :634-637）；`prima-user/src/lib.rs:712 DriverSupervisor`（`on_instance_death:973`、`confirm_device_stopped:1101`、`confirm_dma_invalidated:1125`、`advance_after_confirmations:1148`、`bind_instance:863`、`poll:1188`、`on_instance_ready:1208`、`route_request:1236`、`begin_revocation:1360`、`confirm_revocation:1396`）；`user/services/src/servicemgr.rs:851-904`；`user/drivers/src/block.rs:394-403`（基线 `open_bound`/`stop`/`reset_confirmed`） | 宿主 `driver_recovery.rs` 8 项、`prima-user/src/lib.rs` 驱动监督 10 项（`:1922`、`:1997`、`:2035`、`:2084`、`:2165`、`:2199`、`:2261`、`:2316`、`:2345` 等）；QEMU `test-driver-death` 两轮 `DRVDEATH|` 9 行（[报告](2026-12-26-driver-task-death-recovery.md#lead-串行-qemu-验收2026-12-26)）；`Checks/DmaQuiesce.lean` | 旧 IOVA 拒绝、复位后再次提交失败、复用描述符头拒绝旧票据；**R3 限制**：QEMU 只证明死亡、重绑、复位读回、已知块读回与合成旧完成拒绝；固定确认值/后置门控/监督顺序不能由该证据推出；真实迟到完成、物理在途写排空未覆盖 |

## 五、四个关键模型的证明范围与生产路径对照

### 5.1 `Formal.CpuQuota`

- **模型与检查**：`lean/Formal/CpuQuota.lean` 定义 `State{usedA,usedB,budget,chargedA,chargedB}`、
  `WellFormed := usedA ≤ budget ∧ usedB ≤ budget`、`throttledA/B := budget < used`、
  `chargeA/B`、`refill`。17 条定理全部由 `Checks/CpuQuota.lean` 17 条 `#print axioms`
  审计，已入 `scripts/ci.py:141` formal 元组；`lean/README.md` 记 17 条，无 `sorry`。
- **生产对应与已覆盖**：`kernel/src/quota.rs` `throttled`（:88）严格条件
  `slot.used > budget_ns`（:95）与模型 `budget < usedA` 同构；`charge`（:113）单次计入允许
  超额并由 `used > budget` 判定；`refill` 对应新 epoch 时槽 `epoch != epoch` 清零
  （:142-146）以及 `used()` 返回 0（:79-85）。调度侧 `preempt_tick`
  （`preempt.rs:206`）取 `task_domain`/`tick`（:231-232），选择时过滤
  `!task_throttled`（:234）对应 `pick`/`throttled_A_other_domain_runs`。`probe_cpu_quota`
  （`arch/x86_64/kernel/src/quota.rs:66`）只验证独立账本，不证明运行期计费；运行期由
  7-C 2026-12-26 的 `metered`/`timers`/停放恢复计数覆盖。
- **未覆盖的生产路径**：
  1. 内核域 0 豁免（`quota.rs:89-91`）未建模（模型只有用户域 A/B）。
  2. 32 槽动态域表、复用过期槽、以及**表满且全部活跃时任何未登记域返回节流**
     （`quota.rs:97`）未建模。
  3. `charge_interval`（:103-109）把跨周期区间裁剪到当前 epoch 并只把区间外部分计入
     `charged_ns`；模型只有显式 `refill` 与整段 `chargeA n`。
  4. u64 饱和加减、`epoch` 除零回退、TSC→ns 换算、`task_domain` 能力空间映射。
  5. 并发：`charge_interval` 注释（:100-102）要求调用方串行化跨 CPU 墙钟；模型单线程；
     SMP 多核计费掩码仅 QEMU 计数覆盖。
- **需要补模型 / 只能靠测试或 QEMU**：动态域表/豁免/区间裁剪可扩展 `Formal.CpuQuota`
  或新增调度器抽象；时钟漂移、缺页与中断开销、真实并发交错只能靠 host 测试与 QEMU
  （或未来细化证明）证明。

### 5.2 `Formal.Incarnation`

- **模型与检查**：`lean/Formal/Incarnation.lean` 14 条定理；`Checks/Incarnation.lean`
  12 条 `#print axioms`，**未直接审计** `freeSlot_at_live`（:58）与
  `alloc_slot_generation`（:78）；这两条被已审计的 `free_then_alloc_no_revival`
  （:105）使用，若有 `sorry` 会在父定理公理链中暴露，但严格列表审计不完整。
  `Checks/Incarnation.lean` 已在 CI formal 元组（`:142`）。
- **生产对应与已覆盖**：`CapabilitySlotTable::alloc/free/check`
  （`bootstrap.rs:1803/1825/1841`）的单槽 generation 语义与 `freeSlot`/`alloc`/`check`
  同构（包含 generation 耗尽置 0 退役路径 `free:1833`，模型用 `freeSlot_at_live` 只
  表达正常加一，未建模 `u32::MAX` 退休）；`Handle::next_generation`
  （`kernel/src/handle.rs:83`）另有 Aeneas 细化 `Refinement/Handle.lean`（5 条定理，
  含 `source_release_generation_refines` 以抽象释放成功为前提、`source_successor_no_revival`；
  变异与过期输入检查见 §7）。Task cookie `(generation << 32) | id`
  （`bootstrap.rs:12297-12301`）、`create_with_entry`（:1190-1228）与
  `task_cookie` 的 live 过滤对应 `spawn`/`valid`；`Sessions::register`（`sessions.rs:68`）
  的旧 cookie 占用拒绝（:80-82）与 `client()` 完整 cookie 比较（:46-55）对应
  `register_rejects_new_cookie_while_old_present`、`select_client_requires_cookie`；
  死亡扫描 `service.rs:1471-1505` 对应 `clearClient`+`register_after_death_retires_old_cookie`。
- **未覆盖的生产路径**：
  1. 生产 generation 是 Task 表**全局单调计数器** `next_generation`（:1109,:1198,:1202；
     `check_fork_inner:13046` 检查 `> u32::MAX` 后拒绝创建，返回 `CapacityExceeded`），
     模型 `spawn` 接受任意 `gen` 且定理假设 `oldGen ≠ newGen`；未证明计数器单调性推出
     同 id 旧新 generation 不同，也未证明 `u32::MAX` 前界。
  2. Task 表容量 `MAX_TASKS`、tombstone/dead 位与 `is_live`、`remove`/重建流程。
  3. 会话表 `MAX_CLIENTS=18`、`MAX_OWNERS=32`、每进程 8 会话、owner 槽 0 保留、
     `key`/`parent` 预留；`register` 的 id 范围/非零 generation/进程限制/owner 分配，
     `client()` 还要求 owner 存活且 `owner.cookie == client.process`（:53）。
  4. 单槽模型不证明整表最小槽/保留区间选择策略（`alloc:1803-1821`）。
  5. Gate 授权、审计、TLB/DMA 耦合与并发撤销。
- **需要补模型 / 只能靠测试或 QEMU**：计数器与表容量/owner 槽/并发可补抽象状态机；
  整表 Rust 细化可扩展 Aeneas 范围；QEMU 只覆盖死会话回收敏感反例与 owner 耗尽 host。

### 5.3 `Formal.SpaceQuota`

- **模型与检查**：`lean/Formal/SpaceQuota.lean` 44 条定理（含 19 条列表引理），
  `Checks/SpaceQuota.lean` 44 条 `#print axioms` 全覆盖，在 CI formal 元组（`:143`）。
  `WellFormed` 约束每非 K 域 `committed+reserved ≤ perDomain`、全局
  `totalCommitted+totalReserved ≤ globalLimit`、预留 id 唯一且 `< nextId`。
- **生产对应与已覆盖**：`SpaceQuota`（`quota.rs:1171`）`reserve:1235` 先全局
  （:1248-1257）后每域（:1266-1286），内核域 `KERNEL_DOMAIN=0`（:26）跳过每域上限；
  失败路径在修改账目前返回；`commit:1312` 仅当 `actual <= reserved`（:1319）且回退
  预留余额；`abort:1335` 释放并计 `abandoned_reservations`；`free:1399` 按
  `min(domain committed, global committed)` 截断；`reclaim_domain:1419` 只清该域预留、
  保留已提交。对应定理集合见 §2。
- **未覆盖的生产路径**：
  1. `enabled` 禁用模式与 `SpaceCharge{active:false}`：禁用时 `reserve` 返回 inactive
     `Ok`，`commit`/`abort` 对 inactive 直接 `Ok(())`（:1242-1244,:1313-1315,:1336-1338），
     模型无此状态。
  2. **`add_committed`（:1353-1395）**：无对应模型操作/定理；RedoxFS
     `enable_space_quota` 扫描基线后调用 `add_committed(KERNEL_DOMAIN, baseline)`
     （`fs/redoxfs/src/lib.rs:304`），是生产实际路径。
  3. u64 `checked_add` 溢出到 `GlobalExhausted`/`DomainExhausted`（:1248-1284），模型
     用 `Nat` 无溢出；`next_id += 1` 回绕未处理/未建模。
  4. 域槽 16、预留槽 64、`DomainTableFull`/`ReservationTableFull`、`idle_domain`
     复用空域（:1258-1289,:1446-1450）；域表复用会重置旧域统计。
  5. 并发：`SpaceQuota` 以 `&mut` 串行使用（RedoxFS 单线程服务/锁），模型不证明同步；
     无转移 API（与 7-C 契约一致）。
  6. RedoxFS 计费口径：`block_bound` 保守上界、`Node::blocks()` 元数据、最后 close
     回收时机、重命名/删除不逐一退费、对象创建域快照（7-C-S §3）。
- **需要补模型 / 只能靠测试或 QEMU**：禁用模式、`add_committed`、溢出与容量上限可在模型
  扩充；RedoxFS 事务/块统计和 QEMU `test-storage` 只能靠实现测试与 QEMU；当前 QEMU
  仅模式 0 首次启动 `Q7C|space=1`，未覆盖 16 域/64 预留耗尽与多轮崩溃恢复。

### 5.4 `Formal.DmaQuiesce` 与 R3 确认来源

- **模型与检查**：`lean/Formal/DmaQuiesce.lean`：
  `Binding{gen : Nat, phase : active|stopping|stopped, pending : List Nat}`；
  `complete b gen req` 仅当 `gen == b.gen && has req b.pending` 才接受并删除请求；
  `beginStop` 保留 gen/pending；`confirmStop` 仅 `stopping→stopped`；`release` 仅
  `stopped ∧ pending = []` 时返回 `{gen+1, active, []}`。17 条定理全部由
  `Checks/DmaQuiesce.lean` 17 条审计，在 CI formal 元组（`:141`）。`lean/README.md`
  明确边界：不建模 IOMMU/IOTLB 硬件、页哨兵、DMA 映射表、设备队列容量、并发交错、
  超时数值与重试计数；`release` 合并释放与同槽复用。
- **与生产实现的对应**（以 `30cc32e`）：
  1. **内核 IOMMU**：`arch/x86_64/kernel/src/iommu.rs` 的 `release_task`（:494-532）
     清除该 task 的全部 context 项后调用 `invalidate_context`（:394-396）与
     `invalidate_iotlb`（:398-405）；`invalidate`（:379-392）等待忙位清除并
     `check_global_flush` 校验 CCMD/CCMD 全局失效与 IOTLB 全局失效结果，超时返回错误
     并在返回前保留 bindings/domain（:511-531）；`bind` 在旧 BDF 仍绑定时返回
     `AlreadyBound`/`Error::Again`（:449-455）。`bootstrap.rs:9264-9265`
     `release_device_state` 调用它。这里**没有** `(generation, request)` 完成校验或
     pending 请求列表；它对应模型“停止/失效确认后才释放绑定”的外层约束，而非
     `complete`/`release` 函数。
  2. **用户态纯门控**：`prima-user/src/driver_recovery.rs` `ReuseGate`（:132）有
     `confirm_device_stopped`（:176，要求 readback 0）、`confirm_dma_invalidated`
     （:186，要求两项 true）、`bind_new`（:200，要求 `proof.reusable()`、epoch 递增、
     cookie 不同）、`accepts_submission`（:220，旧实例永拒）；`CompletionGate:249`
     用完整 `instance_cookie` + `queue_generation` + `head` + `pending/harvested`。
     这是模型最接近的 Rust 对应物，但两者仅为纯函数，`grep` 显示其全部生产使用仅
     限于 `takeover` 与 `TakeoverResult`（`driver_recovery.rs:616,634`）；不进入真实
     块提交/收割路径。
  3. **监督状态机**：`prima-user/src/lib.rs:712` `DriverSupervisor` 有
     `Quiescing/Isolated/AwaitingBind/Stopped`、`stop_confirmed`/`dma_confirmed`、
     `on_instance_death`/`confirm_*`/`advance_after_confirmations`/`bind_instance`/
     `poll`/`on_instance_ready`/`route_request` 等；与 `Formal.DmaQuiesce` 的阶段
     和双确认相似，但状态/预算/撤销/审计更复杂，**无 Lean 模型也无 Rust 细化**，
     只有 host 测试（§4 表所列 10 项）。
- **R3 确认来源（基线 `30cc32e`）逐项**：
  - 旧任务死亡：`takeover:554-570` 轮询 `runtime.task_cookie(old_id)` 直到不再等于
    `old_cookie`（真实内核状态）。
  - DMA 域失效：`takeover:573-590` 循环 `Device::open_bound`（`block.rs:394`），
    旧绑定未释放/失效未确认时返回 `Error::Again` 并保留重试（重试上限
    `REBIND_RETRIES=10_000`，:394）。因此重绑成功**间接依赖**内核
    `iommu::release_task` 的失效确认（bind 不再 `AlreadyBound`），但 `proof.dma_invalidated`
    没有取自该结果。
  - 设备停止：`takeover:599` `let reset_confirmed = device.reset_confirmed();`，
    来自基线 `block.rs`：`open_inner` 调 `crate::dma::stop` 成功后才置 true
    （`block.rs:112-113`），`stop()` 也按 `result.is_ok()`（:399-403）；`dma::stop`
    写 `device_status=0` 并轮询读回 0。这是真实设备读回结果。
  - 迟到完成：`takeover:616-622` 用新实例 `CompletionGate` 观察一个**由旧
    `old_cookie`/固定 `queue_generation=1`/`old_head` 构造的合成 `RequestIdentity`**，
    输出 `late=1`；QEMU 未注入真实迟到完成（Virtio used 元素不带软件票据，
    `driver_recovery.rs:17-19` 自述限制）。
  - 复用门控：`takeover:634-637` **在重绑与读回之后**构造 `ReuseGate::new(1, old_cookie)`，
    依次调用 `confirm_device_stopped(0)`、`confirm_dma_invalidated(true, true)`、
    `bind_new(2, new_cookie)`，全部 `let _ =` 忽略返回值；`TakeoverResult.proof`
    （:668）取自这个门。即停止/DMA 确认进入证明的是**固定值**，不是上述真实结果。
  - 服务管理器顺序：`servicemgr.rs:860` 先 `driver_supervisor.on_instance_death(1,1,old_cookie,now)`；
    `:862` 调 `takeover`；`:869-894` 在 `takeover` 已重绑并读回后才据
    `result.proof` 调 `confirm_device_stopped`/`confirm_dma_invalidated`，再以
    **管理器自身 cookie** 调 `bind_instance(..,2,manager_cookie,..)` 与
    `on_instance_ready`；失败分支 `:896-901` 仅 `poll(deadline)` 隔离。因此
    `DriverSupervisor` 的“双确认前不可复用/不可绑定”状态机性质在 QEMU 路径中
    **不是执行门控**，而是事后记录；此前 `on_instance_death` 仅阻止监督器账本内的
    旧实例请求，`Device::open_bound` 与块提交不查询该状态机。
  - 结论：QEMU 两轮 `DRVDEATH|` 9 行证明的是：该 QEMU 配置下旧任务死亡、旧绑定释放
    后重绑、复位读回、已知块读回、合成旧完成被拒、关闭成功；**不能**证明真实停止/
    失效失败时的提前释放/重绑阻止、监督许可先于重绑、真实迟到完成拒绝或失败注入
    下的“无新提交”。R3 整改需把这些真实返回值接入门控并调整调用顺序；写作时 R3
    正在修改 `driver_recovery.rs`/`servicemgr.rs`/`block.rs`/`beta.rs`（未提交）。
- **需要补模型 / 只能靠测试或 QEMU**：把 `StopProof`/`DriverSupervisor` 显式建模
  （包含双确认作为前置条件、超时/失败输入、预算/撤销）；将模型与 `takeover`/块提交
  路径建立细化或至少建立可执行状态机对拍；多绑定/多域、pending 队列与超时重试语义
  扩展 `DmaQuiesce`；物理在途写排空、真实 late completion、SMP 并发与硬件 IOMMU
  只能靠 QEMU/故障注入（以及未来硬件实验）。

## 六、显式假设汇总（按模型）

| 模型 | 显式假设/省略（来自 Lean 文件头与 `lean/README.md`） |
|---|---|
| `CpuQuota` | 两个固定用户域 A/B、离散 `Nat`、无内核域豁免/动态域表/多核 tick/时钟换算 |
| `SpaceQuota` | 三抽象域 A/B/K、`Nat` 无溢出、`IdsUnique` 与 `id<nextId`、无禁用模式/槽耗尽/并发/RedoxFS 块统计 |
| `DmaQuiesce` | 单绑定槽、三阶段抽象、Bool 成员判定、`release` 合并释放与同槽 `gen+1` 复用；无 IOTLB/CCMD/页哨兵/队列/并发/超时数值 |
| `Incarnation` | 单槽函数表、`spawn` 任意新 gen、无容量/owner 槽/审计/Gate/TLB/DMA/并发 |
| `Revoke`/`Drop`/`Move`/`Container`/`Subscription` | Bootstrap host 参考模型；父 CapId 严格递减、保位置；无并发/审计载荷/容器生命周期等价性；`ISSUE-REVOKE-CONTAINER-001` |
| `Tlb`/`Memseg`/`Cow` | 无 4 级页表/真实 PTE/SMP shootdown/多页原子/授权/异常帧 |
| `Quota`/`QuotaPool` | 统一抽象计数、无生产字段细化/并发/所有权转移 API |
| `RecoveryWAL`/`RecoveryDedup`/`RecoveryUnknown` | 手工字节映照与固定容量数值、无断电扇区/fsync/自动细化；不含客户端快进、发布失败/回复丢失 |
| `Supervisor` | 纯策略状态机、`Nat` 饱和表示、不创建 Task/不持段/不与内核交互；DriverSupervisor 不在内 |
| `Audit`/`AuditQuery` | 事件载荷完整性与并发未覆盖 |
| `KernelHandle`/`KernelHandleTable` 与句柄细化 | 单槽/有限表策略；`Handle::next_generation` 细化以抽象释放成功为前提，不覆盖全表选择与机器码 |

## 七、机器检查与证据链（`30cc32e` 核对）

- **Lean Checks**：`scripts/ci.py:141-149` formal 元组列出 21 个 `Checks/*.lean`
  （`Audit` 21、`AuditQuery` 23、`Container` 18、`Cow` 25、`CpuQuota` 17、
  `DmaQuiesce` 17、`Drop` 10、`Incarnation` **12/14**、`KernelHandleTable` 10、
  `Memseg` 28、`Move` 15、`Quota` 13、`QuotaPool` 16、`RecoveryDedup` 27、
  `RecoveryUnknown` 11、`RecoveryWAL` 1162、`Revoke` 36、`SpaceQuota` 44、
  `Subscription` 40、`Supervisor` 36、`Tlb` 31；括号为文件 `theorem/lemma` 数与
  `#print axioms` 数）。G7 报告记录本机 `lake build` 退出 0（60 jobs），新增
  `SpaceQuota`/`DmaQuiesce` 公理仅 `propext`/`Quot.sound`；本片未重跑。注意
  `lean/README.md` 记 `QuotaPool` 15 条而文件 grep 16 条（文档计数差异，待 lead 核对，
  不影响本映射）。
- **句柄细化/Rattle**：`scripts/check_handle_refinement.py` 以
  `lean/refinement/toolchain.lock.json` 驱动 Aeneas/Charon，正例审计
  `Refinement/Handle.lean` 5 条定理，`--mutation-test` 把
  `self.generation.checked_add(1)` 改为 `Some(1)` 并期望证明步骤拒绝；G7 报告记录
  正例/变异/过期输入（隔离副本退出 1）结果均符合预期。输入/生成哈希本次已核对与
  `source-manifest.json` 一致（见「基线与输入」）。变异测试属于 CI formal 步骤
  （`scripts/ci.py:148`）。
- **干净候选**：[候选报告](2026-12-26-stage7-clean-candidate-partial.md) 记录
  `3c2cd8b` 上 `docs/host/lint/formal/domains/linux` 六组通过，`formal` 23 步含
  lake build + 21 Checks + 句柄变异；`domains` 17 步含 `test-driver-death` 等。
  未跑 `bios`、`gate`、`gate-audit`、`aarch64`、`smoke`，未构包/未执行
  `package_evidence.py --verify`，G6 未采集；本片未重跑任何组。
- **宿主/QEMU 计数（引用，不重跑）**：`kernel/src/quota.rs` 3 项、
  `arch/x86_64/kernel/src/quota.rs` 6 项、`prima-runtime/tests/dg3_space_quota.rs`
  8 项、`fs/redoxfs/tests/space_quota.rs` 4 项、`driver_recovery.rs` 8 项、
  `prima-user` 驱动监督 10 项（含 `SupervisorLoop` 管理器死亡项）、x86_64 workspace
  618 通过 1 忽略、`sessions.rs:300` 死会话测试、`bootstrap.rs:15914` cookie 复用
  测试、`handle.rs:129` 代次耗尽测试。G7 报告所记旧计数“kernel/src/quota.rs 6 项”
  与实际文件（3 项）不符，6 项属于 `arch/x86_64/kernel/src/quota.rs`，本报告已按
  当前文件更正。
- 基线后变化（观察到但未并入上述行号）：`a06fd17`（R1）把
  `recovery_skip_target` 改为 `(next_seq, completed)` 实际跨度语义，新增
  `prima-runtime/tests/recovery_continuation.rs` 3 项（`ten_thousand_fault_free_batches_never_hit_the_skip_bound`、
  `high_sequence_small_spans_pass_and_oversized_skip_is_refused_without_rewind`、
  `bounded_skip_is_chunked_within_the_session_credit_window`），并更新
  `linux_store.rs` 调用点；未见对应报告提交/QEMU 回归记录。`eee2be0`（R5）在
  `device/quota.rs` 等加入 5 项反例测试与分类/预留检查，未见对应报告。`b4fd77e`（R7）
  新增 `docs/superpowers/reports/2026-12-26-stage7-7b-smp-variants.md` 与
  `scripts/smp_curve_variants.py`，明确 B/C/D 未运行。`74bc26e`（R8）提交
  `2026-12-26-stage7-clean-candidate-gapfix.md`、`scripts/ci.py` 的 aarch64 预检、
  独立 `smoke` 作业与 `scripts/test_ci.py` 扩项；报告自述未运行完整 CI/QEMU/Lean/
  远端 Actions。

## 八、G8 九轨证据索引与独立评审清单

**说明**：下表汇总当前仓库内已提交或已引用报告；R2/R3 未提交改动不计为证据，R8
报告已由 `74bc26e` 提交但仅含工具/文档准备与宿主测试。所有“已覆盖”均保留原报告
范围限制；本报告不勾选任何条目，组织级独立复核仍是所有轨签署的前置条件。

### 1. 逐轨索引

#### 7-0 工程底座

- 证据：[干净候选部分验收](2026-12-26-stage7-clean-candidate-partial.md)、
  [CI 回归门](2026-12-26-stage7-ci-regression-gate.md)、
  [CI 加固](2026-12-26-stage7-ci-hardening.md)、
  [R8 十组/smoke/aarch64 预检](2026-12-26-stage7-clean-candidate-gapfix.md)（`74bc26e`，
  工具/文档准备）、[G6 门槛冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。
- 已覆盖判据：`3c2cd8b` 六组通过（docs、host、lint、formal、domains 17 步、linux
  8 步），formal 含 21 Checks 与句柄变异；`scripts/ci.py` 十组与 `smoke` 定义、
  证据包 v2 校验、G6 资格工具修复；`test_ci.py` 31/38 项（报告口径）与
  `test_package_evidence.py` 10 项。
- 缺口：`bios`、`gate`、`gate-audit`、`aarch64`、`smoke` 未在干净候选执行；十组
  证据包未构建/未 `--verify`（R8 仅做宿主测试与静态矩阵复核）；G6 五次干净 runner
  基线、2/4 vCPU 基线与数值门槛未冻结；发布制品/镜像字节绑定未完成；远端 Actions
  未运行；R8 工具更新已提交但需在干净候选实跑验证。
- 复现命令（干净 checkout，PATH 前置 elan/llvm，`LEAN_NUM_THREADS=2`，
  锁定 `PRIMA_LINUX_ELF`）：`python3 -B scripts/ci.py <group> --require-clean`；
  `python3 scripts/package_evidence.py --verify`；`python3 -B scripts/bench_baseline.py
  --runs 1 --out ...`（需按 G6 规格 5 次独立运行）；`cargo xtask lint`、`cargo xtask tcb`；
  `python3 scripts/docs.py self-test/build/check/check --base`。
- 重审触发：任一子轨在候选后改动；`ci.py`/工作流/输入锁/预算调整；镜像或制品
  字节变化；G6 方法/runner/门槛变更；工作树不干净或结果源身份不一致。

#### 7-A 双人格并存

- 证据：[7-A 隔离与白名单](2026-12-19-7a-dual-personality-isolation-whitelist.md)、
  [7-A profile 契约](../specs/2026-12-19-stage7-7a-dual-personality-profile.md)、
  [客户端 identity 服务端授权报告](2026-12-26-stage7-client-identity-recovery-report.md)、
  [客户端 identity 契约](../specs/2026-12-26-stage7-client-identity-recovery.md)。
- 已覆盖判据：Linux 与原生独立 ABI/语义状态/根/能力视图与显式共享服务；双白名单；
  管理器拒绝伪造 Linux 视图 `S7AUTH|...errno=13`；配额耗尽（8 OFD、第 9 次 EMFILE）
  后另一侧进展 `S7ISOQ`；故障场景 `S7FOK`/`S7ISO`；Store 独立授权宿主测试
  `store_independently_rejects_wrong_policy_and_foreign_subjects`。
- 缺口：**绕过管理器直接向 Store 注入不匹配身份/策略**的 QEMU 反例（目前只有 host
  测试）；多核另一域持续进展与任意窗口外进展未证；组织级独立复核未做。
- 复现命令：`cargo run -q -p xtask --features linux-proxy-lean -- test-linux-proxy`、
  `test-abi-routes`、`test-abi-isolation`、`test-abi-whitelist`（需
  `PRIMA_LINUX_ELF`）；`cargo run ... --features linux-probe -- test-linux`；
  `cargo test -p prima-user --lib`、`cargo test -p prima-linux --lib --features linux-probe`。
- 重审触发：旧会话/fd/代理身份复活；跨域未授权访问或错误 errno 不稳定；一侧耗尽/
  故障后另一侧停滞；白名单、策略视图、代理授权、Store 注册或 manager cookie 绑定
  变化。

#### 7-B x86_64 SMP

- 证据：[7-B 运行镜像](2026-12-20-stage7-7b-smp-runtime.md)、
  [7-B 曲线复核](2026-12-26-stage7-7b-smp-curve-review.md)、
  [7-B 变体工具报告](2026-12-26-stage7-7b-smp-variants.md)（基线后 `b4fd77e` 提交，
  仅工具/清单）、[7-B 契约](../specs/2026-12-20-stage7-7b-smp-runtime.md)、
  [G6 协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。
- 已覆盖判据：2/4 vCPU 非探针运行镜像；并行 fork/exec 16/16、跨核唤醒计数、
  TLB 已确认批次等于发起批次（221/229/234/233）、压力模型与诊断反例；A 变体 5 轮
  中位数 5,586,925,890 / 5,983,427,772 / 7,037,202,081 周期，4 核较单核 +25.96%，
  样本 max/min ≈1.52。
- 缺口：B（亲和/SMT）、C（宿主负载）、D（`smp-curve-diag` 分解）**未运行**；A 与
  首轮 36.1% 曲线条件不同不能归因；锁等待/唤醒/TLB/回收分解未填；G6 门槛未冻结；
  R6 的 2/4 核撤销/重绑/重复死亡矩阵另属 7-D/7-G。
- 复现命令：`cargo run -q -p xtask --features smp-stress -- test-smp-stress`、
  `test-smp-runtime`、`--features smp-diagnostics -- test-smp-diagnostics`、
  `bench-smp-runtime`（`--features smp-stress` 或 `smp-curve-diag`，按 A/B/C/D 清单
  串行归档）、`python3 scripts/bench_stats.py --smp-curve <dir>`、
  `python3 -B -m unittest discover -s scripts -p 'test_bench_stats.py'`。
- 重审触发：调度/锁顺序/IPI/TLB/配额计费/内核路径改动；宿主负载、CPU 亲和、SMT
  或 QEMU 参数变化；任一 30/180 秒超时；曲线或离散度变化导致归因失效。

#### 7-C 核心资源与 I/O 配额

- 证据：[7-C 收口](2026-12-20-7c-quota-completion.md)、
  [7-C 容量边界与设备配额](2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md)、
  [7-C 全维度契约](../specs/2026-12-20-7c-quota-full-dimensions.md)、
  [G7 映照/Lean 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)（Lean 部分）。
  基线后 `eee2be0`（R5）提交了账本反例测试，报告尚未提交。
- 已覆盖判据：CPU 运行期每核计费（`metered`/`timers` 掩码 1/3/15、停放/恢复 14/14…23/23、
  跨预算 14–24 次）；磁盘空间 `Q7C|space=1`（模式 0 首次启动，超额扩展拒绝、他域
  写入、删除退费）；块账本 `Q7C|block=1` 20 次；网络 `Q7C|net=1` 2 次与真实
  virtio-net `NET|q*` 5 行；容量边界宿主：64 租约槽先于 4096 请求/16 MiB（每域
  第 4081 笔字节先触发）、域额度 vs 槽 vs 全局 fail-stop vs 设备队列 `Again`/
  `ResourceExhausted` 分类、跨域预留与单次结算。
- 缺口：生产块常量 4096/16384 在 64 租约槽下不可达（报告已登记，契约/常量未对齐）；
  `disk_service` 四类配额错误仍统一 `ctl+20=1`；设备超时/复位终态归类待裁决；磁盘
  空间 QEMU 只覆盖模式 0 首次启动，未注入 16 域/64 预留耗尽；网络接收方向、物理
  NIC 头/重传/背压未计费，生产网络额度对现有路径不可达；`NetworkCharge: Copy`
  重复结算不由账本检测；生产无额度转移 API；块按 Task cookie 不绑定 Process 能力
  空间；R5 报告/验收待提交；组织级独立复核未做。
- 复现命令：`cargo test -p prima-runtime --lib device::quota`、
  `cargo test -p prima-runtime`（含 `dg3_space_quota` 等）、
  `cargo test -p prima-user --lib`、`cargo test -p prima-user --features disk-test --lib`、
  `cargo test -p prima-drivers`、`cargo test -p prima-redoxfs --test space_quota`（如适用）；
  `cargo run -q -p xtask --features disk-test -- test-storage`、
  `--features net-probe -- test-virtio-net`、`--features disk-test -- test-boot-disk`；
  `test-smp-runtime`/`test-smp-stress`（CPU）；Lean `Checks/{CpuQuota,SpaceQuota,Quota,QuotaPool}.lean`。
- 重审触发：配额常量/账本容量/限额/错误分类/结算点变化；新增资源维度或转移 API；
  服务/驱动栈或控制页布局变化；另一域在耗尽期间停滞或重复结算；QEMU 出现未解释的
  占用增长或账目不一致。

#### 7-D 完整选择性撤销

- 证据：[7-D 撤销收口](2026-12-20-7d-revocation-completion.md)、
  [7-D 契约](../specs/2026-12-20-7d-selective-revocation-completion.md)、
  [G7 映照报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)。
- 已覆盖判据：能力子树撤销跨历史中间代次；死会话槽回收 `test-revoke` 两轮十次与
  敏感失败记录；重启旧句柄/会话失配；`ns_destroy` 令牌退休；DMA 旧 IOVA 拒绝/整页
  哨兵/重复注销 NotFound/复位后提交失败；CCMD 卡住保留资源；双域双盘持续读；
  owner 31 槽耗尽仅 host。
- 缺口：2/4 核并发撤销、失效超时与重绑的联合负例（R6 未做）；物理在途 DMA 写
  排空；owner 槽耗尽未在 QEMU；`ISSUE-REVOKE-CONTAINER-001` 偏差仅登记；
  无用户撤销 ABI/无 Lean Rust 细化；组织级独立复核未做。
- 复现命令：`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`；
  `cargo run -q -p xtask --features revoke-probe -- test-revoke`；
  `--features iommu-probe -- test-iommu`；`--features disk-test -- test-storage`；
  `python3 scripts/test_ci.py`；Lean `Checks/{Revoke,Drop,Incarnation,Tlb,Memseg,DmaQuiesce}.lean`。
- 重审触发：旧权限复活、提前回收、旧句柄/会话/映射/DMA 在重启或撤销后命中新对象；
  无关域停滞；撤销/Namespace/IOMMU 完成点或超时逻辑变化；并发撤销与重绑重叠。

#### 7-E 双人格动态链接

- 证据：[7-E 完成报告](2026-12-22-7e-dynamic-linking-completion.md)、
  [7-E 契约](../specs/2026-12-22-stage7-7e-dynamic-linking-contract.md)、
  [7-E 白名单台账](../compat/2026-12-22-stage7-7e-dynamic-whitelist.md)、
  [客户端 identity 报告](2026-12-26-stage7-client-identity-recovery-report.md)。
- 已覆盖判据：Linux 未修改动态 ELF 与原生/POSIX 动态应用各正反例、ELF64 ABI 与
  极小共享库、白名单 v2 字节与哈希、绑定失败重装载/TLS 恢复（75/77）、原生变体 3
  跨管理器重启续调用；Linux 装载失败有界重试一次且白名单错误不重试。
- 缺口：Linux 动态应用跨服务/驱动崩溃续执行（仅覆盖装载失败）；**同一动态应用跨
  驱动任务死亡**（R4）；通用 exec、上游 musl/glibc `ld.so`、SMP 并行装载、完整
  动态 TLS、任意外来 ELF；组织级独立复核未做。
- 复现命令：`python3 libos/linux/dyn/build.py --out target/7ef/fixtures`；
  `cargo run -q -p xtask -- test-dyn`；
  `PRIMA_LINUX_ELF=<pinned> cargo run -q -p xtask --features linux-probe -- test-linux-dyn`；
  `cargo test -p prima-linux --lib --features linux-probe`；
  `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery`。
- 重审触发：白名单版本/字节/哈希变化；装载器、段权限、重定位、固定地址、TLS 或
  重试逻辑变化；恢复会话/驱动死亡组合；新程序/库纳入白名单。

#### 7-F IOMMU、用户态驱动与持久化

- 证据：[7-F 报告](2026-12-22-stage7-7f-devices-iommu-persistence.md)、
  [7-F 契约](../specs/2026-12-22-stage7-7f-device-persistence.md)、
  [驱动任务死亡报告](2026-12-26-driver-task-death-recovery.md)、
  [监督者接管报告](2026-12-26-supervisor-driver-instance-takeover.md)、
  [7-G 退出就绪评估](2026-12-18-stage7-g-exit-readiness.md)。
- 已覆盖判据：块/网络用户态驱动；旧 IOVA 拒绝、整页哨兵、复位读回 0、重复注销
  NotFound；从盘启动与跨重启文件 8193 字节持久；24 次存储启动与四个提交窗口；
  设备关闭先停止再逐页注销/解绑；网络迟到票据拒绝；驱动死亡 `test-driver-death`
  两轮 9 行（死亡、重绑、复位、读回、合成 late、关闭）。
- 缺口：R3 确认来源固定值/后置门控/监督顺序（见 §5.4，未解决前不能视为满足“确认
  后复用”判据）；真实迟到完成与物理在途写排空；独立驱动任务创建与重新授权（R4）；
  无 MSI-X/完整网络栈、非从 RedoxFS 装载内核、无物理断电；组织级独立复核未做。
- 复现命令：`cargo run -q -p xtask --features disk-test -- test-boot-disk`、
  `test-storage`；`--features iommu-probe -- test-iommu`；`--features net-probe --
  test-virtio-net`；`--features driver-death -- test-driver-death`；
  `cargo test -p prima-drivers`；`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`。
- 重审触发：设备关闭/复位/停止顺序、DMA 登记/注销、IOMMU 失效确认或超时逻辑、
  驱动所有权/重建、迟到完成判定、存储格式/持久化保证变化；出现旧页复用、未确认
  释放、迟到完成命中新请求或旧票据被接受。

#### 7-G 透明恢复与监督

- 证据：[7-G 退出就绪评估](2026-12-18-stage7-g-exit-readiness.md)、
  [监督者接管报告](2026-12-26-supervisor-driver-instance-takeover.md)、
  [驱动任务死亡报告](2026-12-26-driver-task-death-recovery.md)、
  [客户端 identity 报告](2026-12-26-stage7-client-identity-recovery-report.md)、
  DG-5 系列报告（`2026-12-18-dg5-*`）、
  [DG-5 协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [监督者状态机](../specs/2026-12-05-dg5-supervisor-state-machine.md)、
  [外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md)、
  [驱动实例监督契约](../specs/2026-12-26-supervisor-driver-instance-supervision.md)、
  [驱动死亡截止契约](../specs/2026-12-26-driver-task-death-recovery.md)、
  [客户端身份契约](../specs/2026-12-26-stage7-client-identity-recovery.md)、
  [G7 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)。基线后 `a06fd17`（R1）
  提交代码与测试，未见报告/QEMU 回归。
- 已覆盖判据：Store 五窗口（受理前/后、Effect 后、执行后、Result 后）查询/重试与
  两个 Unknown 不重放；管理器重启 15 例（manager 8→10、supervisor 5）；监督者死亡/
  崩溃/重启/释放/Store 重启/预算与段移交失败；驱动死亡接管（限制见 R3）；Rust
  Linux 代理稳定应用 cookie、水位续发、`ASYNC_CONFIRM`、对账不伪造成功；服务端
  独立授权/代理校验；`DriverSupervisor` 双确认/隔离/撤销重叠/预算/审计宿主测试；
  R1 修复后的实际跨度检查与 10000 批宿主测试（基线后）。
- 缺口：R1 的 QEMU/端到端高序号回归未记录；**R2** 发布位置、尾指针更新、通知与
  回复丢失故障注入及 `receive_store` 有界等待；**R3** 停止/DMA 失效真实结果驱动
  复用与监督许可顺序（§5.4）；**R4** 独立驱动任务创建/重新授权与动态应用同镜像续跑；
  Linux 代理恢复只覆盖 Store 重启（管理器死亡即销毁代理服务）；默认 C 客户端仍普通
  `ASYNC_OPEN`；多组件同时崩溃/恢复中再崩溃未覆盖；恢复期间审计对账与 1280 项
  能力历史限制；整机断电后应用续执行不在范围（文件持久性另归 7-F）；组织级独立
  复核未做。
- 复现命令：`cargo run -q -p xtask --features store-restart -- test-crash-points`、
  `test-restart`；`--features manager-recovery -- test-manager-recovery`；
  `--features supervisor-store-restart -- test-supervisor-store-restart`；
  `test-supervisor`/`test-supervisor-death`/`test-supervisor-crash`/
  `test-supervisor-restart`/`test-supervisor-release`；
  `--features driver-death -- test-driver-death`；
  `--features linux-proxy-lean -- test-linux-proxy`；
  `cargo test -p prima-runtime --lib recovery::`、`cargo test -p prima-user --lib supervision`；
  Lean `Checks/{RecoveryWAL,RecoveryDedup,RecoveryUnknown,Supervisor}.lean`。
- 重审触发：**重复副作用**（写/刷盘/外部网络重放）、`Unknown` 当成功、回复丢失后
  无对界、旧权限复活、接管先于停止/失效确认、失败时输出成功、预算外继续重启、
  无关域停滞；请求身份/序号/水位、恢复协议、监督者/管理器身份、默认客户端路径、
  段所有权或驱动恢复流程变化。

#### 7-H AArch64 单核机制

- 证据：[7-H 报告](2026-12-22-stage7-7h-aarch64-mechanisms.md)、
  [7-H 契约](../specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)、
  [G7 报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)（宿主参考一致性准备）、
  [干净候选部分](2026-12-26-stage7-clean-candidate-partial.md)（aarch64 未跑）。
- 已覆盖判据：历史 QEMU 单核（`virt,gic-version=2`、`cortex-a53`、1 vCPU、256M）
  两次命令四轮各 61 条 `A64|` 观察与独立宿主参考 `reference_trace()` 逐行同序一致、
  每轮唯一 `A64DONE|fail=0`；宿主 `cargo test -p prima-cosir --test a64_compat` 2 项；
  冻结输入哈希已核对（见基线）。
- 缺口：当前候选 `3c2cd8b`/`30cc32e` 未重跑（本机无 `qemu-system-aarch64`）；只四类
  机制/单核/冻结配置，无完整应用、SMP、设备、持久化、恢复、动态链接或新 Lean 定理；
  组织级独立复核未做。
- 复现命令：`PRIMA_QEMU_AARCH64=<qemu-system-aarch64-8.2.2> cargo run -q -p xtask
  --offline -- test-aarch64`（连续两次，每次内建两轮）；`cargo test --offline
  --locked -p prima-cosir --test a64_compat`；重算冻结输入 sha256 与
  `cosir::a64_compat::reference_trace()` 输出（只读/隔离编译）。
- 重审触发：任一冻结输入（`a64_compat.rs`、`abi/src/lib.rs`、`xtask/src/aarch64.rs`、
  契约/报告）哈希变化，按 7-H 契约 §6 更新并重新评审，不放宽参考行/轮次；QEMU 版本/
  配置变化；参考流与 `case_name` 集合或顺序约束变化。

### 2. 独立复核应检查的问题（供外部/组织级复核）

> **效力声明**：以下清单供后续**组织级独立复核**使用。本报告、各子轨报告以及团队内
> 任何互审均为 harness 内审查，**不算组织级独立复核**，不满足签署前置条件；复核者应
> 独立于实现与报告撰写过程，逐轨给出结论，九轨分别签署，整体退出检查不得跳过必交付轨。

通用检查（每轨先做）：

1. 确认被审提交为干净 checkout（记录 `git rev-parse HEAD`、`git status --short` 为空
   或明确登记 overlay 与哈希）；不得用脏工作树或分项拼凑声称整套通过。
2. 报告范围与实际观察一致：未运行项标注“未运行”；历史失败保留；不把 host 测试当
   QEMU/组织签署，不把 Lean 抽象模型当生产细化。
3. 检查冻结输入哈希、工具链版本、QEMU 版本/参数、白名单字节与制品身份；确认没有
   静默改写冻结事件、断言、限额、预算、白名单或 profile。
4. 检查每轨重审触发是否写入报告；出现任一禁用结果（旧权限复活、提前回收、重复
   副作用、无关域停滞）应阻止签署并重审受影响子轨。

逐轨问题（最少）：

- **7-0**：`3c2cd8b` 与 `result.json` 的 `revision`/`dirty`/`files_sha256` 是否一致；
  缺少的 `bios`/`gate`/`gate-audit`/`aarch64`/`smoke` 是否补齐；证据包 v2 是否可以
  `package_evidence.py --verify` 通过；G6 是否有五次干净 runner 基线、2/4 vCPU 方法
  与数值门槛是否正式冻结；发布制品/镜像字节绑定是否独立验证；`ci.py` formal 元组
  与工作流矩阵是否仍包含 21 Checks 与 `smoke` 作业。
- **7-A**：白名单与 dual-personality profile 是否冻结；管理器与 Store 是否各自独立
  校验代理身份/策略/主体 TaskSend；是否存在绕过管理器的直接注入 QEMU 反例；
  `S7AUTH` 只证明管理器拒绝而非 Store 独立拒绝，当前证据是否被准确表述；配额/故障
  场景是否只覆盖有限窗口；共享服务是否显式且无不安全共享状态。
- **7-B**：2/4 vCPU 原始样本是否可由归档独立重算；A/B/C/D 是否严格单因素、分开
  统计；`SMPD|` 分解与未归因说明是否准确；TLB 确认计数是否等于发起且每批至少一个
  目标；是否存在丢唤醒/重复归属/离线核队列泄漏反例；G6 数值门槛是否冻结后才宣称通过。
- **7-C**：必须逐项核对容量上限与错误分类的**代码事实**：64 租约槽 vs 4096/16384
  常量、4081 字节先于 4096 请求、`disk_service` 的 `ctl+20=1` 是否仍混同、超时终态
  归类是否裁决；Q7C/NET 见证是否真实运行且断言未放宽；磁盘空间 QEMU 是否只覆盖
  模式 0 首次启动；网络接收/物理 NIC/生产转移是否仍未建模；模型假设与未覆盖项
  是否如实列出；R5 新测试是否提交并有报告。
- **7-D**：每类资源（能力、Namespace、会话、CPU 映射、DMA/设备、未决请求）是否
  有独立完成点与反例；死会话回收的敏感失败是否保留；重启是否可能复活旧句柄/会话；
  IOMMU 失效超时是否保留 BDF/域而不释放；并发撤销/重绑与 2/4 核压力是否仍缺证；
  `ISSUE-REVOKE-CONTAINER-001` 偏差是否被如实登记且未宣称等价。
- **7-E**：两条动态路径是否用冻结程序/库/字节；白名单 v2 是否限制段/重定位/TLS/
  依赖；负例与重装载/TLS 恢复是否覆盖；原生变体跨管理器重启是否为同一动态入口；
  Linux 动态应用跨服务/驱动崩溃与任意 ELF/上游 `ld.so` 是否明确未覆盖。
- **7-F**：设备关闭是否先停止并确认状态归零再注销；DMA 登记/IOMMU 失效确认是否
  由内核实际结果控制；`test-driver-death` 的 `ReuseGate` 固定值与事后监督确认是否
  已修复（否则不得接受“确认后复用”结论）；真实迟到完成、物理在途 DMA、独立驱动
  任务与断电持久性是否仍缺证。
- **7-G**：DG-5 请求身份/序号/水位与去重规则是否在客户端与服务端一致；五窗口与
  `Unknown` 是否绝不伪造成功；默认 C 客户端与 Rust 代理范围是否准确；R1 修复后
  是否有 QEMU/端到端高序号回归；R2 发布/通知/回复丢失与有界接收是否有故障注入；
  R3 确认来源与顺序是否修复；R4 独立驱动任务与动态应用同镜像续跑是否完成；
  `DriverSupervisor`/`SupervisorLoop` 是否只是 host 状态机测试；恢复期间配额/审计
  是否可对账。
- **7-H**：冻结输入哈希与 `case_name`/`reference_trace()` 集合是否逐一相等；
  `test-aarch64` 是否在当前候选串行执行两次共四轮；是否每轮仅一条 `A64DONE|fail=0`、
  `A64|` 行与参考逐行同序相等；半主机退出码 1 是否未被误用；是否只声称四类机制
  单核范围。

### 3. 只读检查清单（供独立复核）

- `git rev-parse HEAD`、`git status --short`、`git log --oneline -20`（记录被审提交与
  工作树状态；脏树需逐文件登记）。
- `sha256sum` 核对：`kernel/src/handle.rs`、`lean/refinement/source.rs`、
  `lean/refinement/toolchain.lock.json`、`lean/refinement/Refinement/Generated/*.lean`、
  `cosir/src/a64_compat.rs`、`cosir/tests/a64_compat.rs`、`arch/aarch64/abi/src/lib.rs`、
  `xtask/src/aarch64.rs`、7-H 契约/报告、动态白名单台账与报告列出的制品。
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
| `git status --short`、`git rev-parse HEAD`、`git log --oneline`（开工与写作期间多次） | 开工 `30cc32e`、仅 `.gitignore` 改动；写作期间 `HEAD` 到 `a06fd17` 且共享树有 R2/R3/R8 未提交改动/未跟踪报告 | 版本与工作树状态（非机器验收） |
| `git show 30cc32e:<path>` + `grep -nE`（quota、bootstrap、iommu、sessions、handle、recovery、driver_recovery、servicemgr、block、redoxfs、service、preempt、sched、tlb 等） | 符号行号与本报告 §1–§7 一致 | 映射行号基线 |
| `grep -cE '^(theorem|lemma) '` 与 `grep -c '^#print axioms'` 对 21 个 `Formal/*.lean`/`Checks/*.lean` | 见 §7 表；`Incarnation` 14 对 12；其余相等 | Lean 文件计数；不证明定理内容或公理安全 |
| `sha256sum` 句柄细化输入/生成文件与 7-H 冻结输入 | 与 `source-manifest.json` 及 G7 报告记录一致 | 输入身份；不替代重跑 |
| `grep` 检查 `scripts/ci.py` formal 元组、`refinement/Handle.lean`、`check_handle_refinement.py`、`xtask` 命令与测试名 | 与报告所述一致；`kernel/src/quota.rs` 3 项（更正 G7 报告 6 项） | 静态核对 |
| `cargo test`、`lake build`、QEMU、`xtask`、`docs.py build/check` | **未运行**（本片按分工只读） | 无新机器证据；所有通过/失败均引用既有报告 |

**失败、反例与限制**：

- 本片未重跑任何测试/构建/QEMU；§7 与 §8 中所有“通过”均来自既有报告，不能合并为
  当前候选或阶段签署。
- 基线后共享工作树有他人未提交改动；本报告行号固定在 `30cc32e`，`a06fd17` 之后的
  修复仅在「关键发现」「七」与各轨索引中按提交号标注，未逐行复核全部新代码。
- Lean 模型检查仅为公理审计（`#print axioms`）与源码计数/已有构建报告；不证明定理
  的语义正确性超出模型定义，也不替代独立复核对该模型的审查。
- `Formal.Incarnation` 两条引理未直接列入 Checks；`Formal.DmaQuiesce` 与生产
  `takeover`/`DriverSupervisor` 的断链、`Formal.SpaceQuota` 的 `add_committed`、
  `Formal.CpuQuota` 的动态域表/豁免、`Formal.Supervisor` 的段移交与 `RecoveryWAL`
  之外的客户端/发布故障均属未覆盖缺口，不是本报告的判断错误，需由对应子轨整改或
  显式登记范围。
- 组织级独立复核未做；九轨勾选保持 `[ ]`，阶段 7 不据此签署。

## 阶段/profile 影响

不修改阶段 7 九轨退出条件、勾选、白名单、profile、预算或任何代码/契约/索引文件；
不改变 `docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、
`docs/catalog.json`、`docs/architecture/catalog.md` 或 `docs/lifecycle.json`。本报告仅
作为 R9 的只读映射与独立复核索引输入，待 lead 汇总并决定是否纳入索引。

## 后继关系

补强 [阶段 7 九轨缺口审查](2026-12-26-stage7-gap-review.md) R9 与「模型」段，以及
[G7 映照报告](2026-12-26-g7-mapping-lean-rattle-7h-recheck.md)（本报告按其记录复算
计数、核对哈希与当前行号，并补入 R3 确认来源与四模型生产路径断链的逐项分析）。
沿用 [九轨退出条件](../../authority/implementation-stages.md#九轨退出条件)、
[范围裁决 G7/G8](../specs/2026-10-31-stage7-scope-decisions.md) 与各轨契约/报告；
不取代任何前序证据。重审触发：任一子轨提交新候选/报告、基线后 R1/R5/R7/R8 提交
后的重跑或 R2/R3/R4/R6 修复落地、
`scripts/ci.py` 或冻结输入/白名单/阈值变化、QEMU/制品身份更新，以及旧权限复活、
提前回收、重复副作用或无关域停滞出现时。
