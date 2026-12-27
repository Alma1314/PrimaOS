---
id: report-stage7-r3-r4-r6-takeover-20261227
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: historical
updated: 2026-12-27
---

# 阶段 7 缺口整改：R3 接管失败路径与结算续做、R4 动态应用续行、R6 多核联合矩阵

## 1347262 后复验：块设备 DMA 权限、原生动态 ELF 与多核接管

2026-12-27 在 `1347262` 后的本地工作树分批执行。先复核设备和旧接管镜像，再加入动态应用与 SMP 联合路径。各组均使用 PATH 前置 LLVM 18 的环境，命令退出 0。保留下文历史超时与宿主模型边界。

### VT-d 告警定位

旧失败轮的 `old_dma` 第三项为 2535424，即 `0x26b000`，与 `vtd_iova_to_slpte` 报错 IOVA 一致。该项是 Virtio 块队列独占的 used ring 页。页表项 `0x26b002` 只有设备写权限，失败访问为读。按实际访问将这页改为双向 DMA，描述符和 available ring 仍仅允许设备读。未修改内核权限翻译、域绑定、网络队列或非法 DMA 测试。两种驱动接管命令遇到 VT-d 页表或地址翻译错误均判退，即使 guest 退出码正确。独立 IOMMU 负例仍允许预期故障。

### 动态应用如何跨过故障窗口

`driver-death-dyn` 仅给专用 BETA 二进制链接 7-E 的 `dyn_core.c`、`stage5_dyn.c` 和单线程 C 桥接代码。沿用原生恢复变体与 `libdyn.so`。装载器在真实入口第一次调用共享库得到 70 后进入回调，在回调内执行 R4 请求序列。恢复后重新查询内核任务 cookie。完成未决请求、丢回复查重与不确定写裁定之后，回到原 ELF 调用栈，第二次共享库调用必须得到 7，入口总结果必须为 77。沿用原生适配器在 IPC 前切换 FS、返回时恢复 DSO TLS 的约定。要求回调恰好一次、FS 恢复及映射清理成功，才发送 `elf_tls_restored=1`。xtask 将此事件限定在 `adjudicated` 之后、`done` 之前。普通 R4 仍为协议对照组。

构建目录内 `readelf -d` 确认 `DT_NEEDED=libdyn.so`，`readelf -l` 确认共享库含 TLS 段。此次 `sha256sum` 所得 `recovery-dynapp.elf` 为 `3ebc03a8b84ec9c5e5210d4edaf5649a9ba2b1139910305ef2d2b18db10b113c`，`native-libdyn.so` 为 `f3fea015b9e2fbdba7110e0b3e3c664fc6929b5bc8928bc1786692446900c10f`。这些是本地夹具摘要，未作跨机器复现。

### 复现矩阵

按 `cargo run -q -p xtask --features <特性> -- <命令>` 执行。多核接管用 q35、Intel IOMMU、MTTCG，检查 AP 在线数和原有接管序列。表内 ACK 为管理器在接管窗口成功发送的独立客户端应答，逐轮按正增量验收，不设固定吞吐量。

| 特性 | 命令 | 实测 |
|---|---|---|
| `driver-death` | `test-driver-death` | 旧路径两轮通过，无 VT-d 翻译错误 |
| `iommu-probe` | `test-iommu` | 独立非法 DMA 与隔离专项两轮通过 |
| `driver-death-r4` | `test-driver-death-r4` | 单核 ACK 1、2 |
| `driver-death-r4,smp-runtime` | `test-driver-death-r4` | 2 核 ACK 3、6，4 核 10、17 |
| `driver-death-dyn` | `test-driver-death-r4` | 单核 ACK 1、1 |
| `driver-death-dyn,smp-runtime` | `test-driver-death-r4` | 2 核 ACK 4、3，4 核 15、13 |
| `smp-stress` | `test-smp-stress` | 单核预检及 2/4 核各两轮通过，每轮 16 次 fork、16 次 exec。此组独立执行 |

`cargo test --workspace` 987 项，`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` 677 项，`cargo test -p prima-user --features driver-death-r4 --lib` 94 项通过。`python3 scripts/check_workspaces.py`、`cargo xtask lint`、`cargo clippy -p prima-services --features driver-death-dyn --target x86_64-unknown-none --bin prima-beta --bin prima-servicemgr -- -D warnings` 通过。首次构建缺少生成头文件引用的 `dyn_core.h` 搜索路径，补齐后重建。特性 Clippy 首次报告嵌套条件，合并后通过。

### 设备接管期间的内存撤销与 TLB 确认

`cargo run -q -p xtask --features driver-death-revoke -- test-driver-death-r4` 同时启用真实原生 ELF 和 SMP。管理器确认旧驱动死亡后给独立客户端发送请求。该任务只接受已固定管理器代次的消息，在自己的地址空间执行四轮操作。每轮验证写入和读回、仍有映射时销毁被拒、解除映射后销毁成功、分配新段后旧能力在空闲 VA 上仍被拒。最后验证新段可映射且清零，释放剩余资源。管理器按完整客户端身份认领回执，xtask 校验 `died → revoked=4 → probe_done` 顺序与唯一性，防止旧计数或窗口外回执冒充成功。

首次联合运行退出 1。2 核两轮通过，4 核首次在 `app_submitted` 后、`died` 之前触发 `tlb.rs:372` 的卸载确认超时，此时尚未下发四轮撤销请求。代码复核发现两个需要防护的窗口。现在 TLB 失效完成后以原子最大值发布 SEEN 和 ACK，避免迟到的轮询路径覆盖较新确认。组退出等待期间也服务本核待处理失效，避免另一核等待本核 ACK。保留原物理期限、自旋上限和超时停机，未在缺确认时回收。宿主回归验证 1、2、1 顺序不会回退且不能提前确认 3。首次 panic 缺少逐核现场，不能据后继通过确定唯一原因。

整改后同一联合命令退出 0，2 核两轮 ACK 4、6，4 核两轮 17、16。另执行 `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` 退出 0，2/4 核各两轮均通过迟到确认、重复投递、缺确认超时和退休根安全检查。联合测试四轮均通过旧授权拒绝、同址重新映射、五个旧 DMA 段回收、原生 ELF 恢复与副作用计数检查。`cargo test -p prima-user --features driver-death-revoke --lib` 94 项通过，`cargo clippy -p prima-services --features driver-death-revoke --target x86_64-unknown-none --bin prima-beta --bin prima-servicemgr -- -D warnings` 退出 0。

**边界。** 每轮一次驱动死亡和重新绑定。AP 在线不能证明具体任务跨核重叠。本次撤销对象为独立任务的私有内存段，未在同一压力镜像注入跨任务能力树撤销、重复死亡、重启预算耗尽、CCMD/IOTLB 独立超时或物理迟到写。应用是冻结的原生恢复夹具，未覆盖任意 Linux 动态程序。未运行完整 BIOS、远端 CI 或 G6。R6 与整轨签署仍开放。

## R4 同镜像接管复验（0f979db 后工作树）

**单核 QEMU 的 R4 专项双轮通过。** 下文保留首轮 host 范围与后续 60 秒超时。此次只更新同镜像探针结论，R3 设备失败注入和 R6 多核联合验证仍待完成。

- 先在原栈预算复现停在 `app_up=1`，设备打开后的诊断未到达。调试构建的 `run_r4` 单个栈帧已预留 `0x2528` 字节，设备激活另有块缓冲。仅将 R4 旧驱动与接管 worker 的用户栈从 4 页调至 8 页后，已观察到绑定、读回、五段回收和请求裁定，随后因 `other_during_takeover=0` 判退。未测得精确峰值。此时仍观察到 VT-d 读权限告警，保留该问题，不据超时推断其因果，未放宽 DMA 权限。
- 单核 `pick_next_where` 从低编号选择就绪任务，管理器反复 yield 与 worker 交替时，高编号客户端可能一直得不到执行机会。R4 管理器在接管收包为空时等待一个物理 tick，再回到原期限检查。未改通用调度、接管预算或 QEMU 超时。
- 只计身份匹配且 ACK 发送成功的 ping。以转发在途读为窗口起点，探针结束为终点。xtask 验证窗口增量为正且不超过总量减起点，宿主反例覆盖零增量、虚高与回退。该计数仅证明管理器已发送应答，未证明独立资源域配额或所有调度下的长期公平性。
- PATH 前置 LLVM 18，执行 `cargo run -q -p xtask --features driver-death-r4 -- test-driver-death-r4` 退出 0。两轮窗口内 ACK 分别为 2、1，均通过 12 条基础见证和 15 条 R4 见证，服务代次 2、Ready 请求 4、副作用合计 4。应用是 BETA 独立任务，TLS 身份为模拟字段，丢回复与 Unknown 由协议注入，不能签署真实动态 ELF 续行或物理迟到 DMA。
- `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` 分别通过 985、676 项。`python3 scripts/check_workspaces.py` 和 `cargo clippy -p prima-services --features driver-death-r4 --bin prima-beta --bin prima-servicemgr -- -D warnings` 均退出 0。
- `cargo run -q -p xtask --features driver-death -- test-driver-death` 退出 0，原接管路径两轮通过。随后默认 lint 暴露 `block.rs` 未启用特性时的未使用导入，改用特性函数内限定路径。`cargo test -p prima-drivers --features driver-death --lib` 退出 0，7 项通过。上述 QEMU 与工作区测试早于此处纯导入调整。
- 修正导入后 `cargo xtask lint` 退出 0。未运行完整 BIOS 矩阵或远端 CI。

## 首轮结论与范围

本报告针对[九轨缺口审查](2026-12-26-stage7-gap-review.md) 的 R3、R4、R6 三项整改，
基线 `205877d`。已完成 **R3（host 片）**、**R4（host 协议/状态片）** 与 **R6（host 2/4
vCPU 撤销/重绑/重复死亡矩阵）**。所有新证据均为宿主（host）测试或代码核对，**未运行
QEMU、`cargo xtask`、完整 workspace、`docs.py build/check`、Lean 或组织级独立复核**；
**不勾选 7-D/7-F/7-G**，不放宽任何配额、预算、白名单或守卫。

R3 只改变 `driver-death` 特性构建的路径与共享纯逻辑类型；默认镜像不编译
`driver_recovery`/`supervision` 的 driver-death 分支，既有冻结事件与镜像 kind
不变（未新增镜像 kind；未改 `protocol.rs`、Cargo manifest、xtask）。

## R3：接管失败路径、双确认与结算续做

### 改动文件与摘要

| 文件 | 摘要 |
|---|---|
| `prima-user/src/driver_recovery.rs` | (1) `DmaInvalidationEvidence` 新增 `FlushOutcome::{Pending,Completed,Failed}` 与独立的 `context`/`iotlb` 字段及 `released()`/`flush_incomplete()`/`both_flushed()`：两项失效必须分别回报完成且旧绑定已释放；`confirm_takeover` 用 `both_flushed()` 门控，并新增重复调用幂等分支（已 `AwaitingBind` 且可复用时返回同一 epoch，无新事件/审计）。(2) `GuardSettlement` 记录 `failed_step`（0=注销，1/3/5/7/9=段 0..4 销毁，2/4/6/8/10=段 0..4 drop），新增 `unregistered()/remaining()/destroyed_count()/dropped_count()/slot_state()/failed_step()`；`reclaim` 不再重复已成功步骤，失败时保留剩余槽位。(3) 新增 `SegmentSlotState`、`IsolationOwner::{Manager,ManagerWithWorker,DetachedWorker}`、`SettlementDisposition::{Pending,Reclaiming,Settled,Isolated}`、`SettlementRecord`、`SettlementLedger`（`outstanding_epoch()` 覆盖隔离态）、`isolate_settlement`、`SETTLEMENT_RETRY_LIMIT = 3` 与同路径有界续做 `settle_guards`：暂时失败在界内续做完成记 `Settled`；耗尽记终态 `Isolated`（归属、剩余占用、已成功步骤、失败点），已 `Settled`/已 `Isolated` 的重复调用不发起系统调用；外部显式续做释放全部槽位后只登记 `Settled`。(4) 新增 `WorkerDecision` 与 `worker_activation_decision`：只有委托发送能力固定的**存活**管理器（完整 cookie 含 generation）发出的 epoch 2 许可才激活；同 id 新代次槽复用被忽略，旧会话/固定管理器死亡返回 `ManagerLost`，错误代次 `RefuseEpoch`；worker 激活等待循环接入该门控并输出 `DRVTAKEOVERDIAG|manager_lost=`/`epoch_refused=` 终态诊断后保留设备隔离（`mem::forget` + idle）。 |
| `user/services/src/servicemgr.rs` | `driver-death` 分支：(1) 由 `DmaInvalidationEvidence::released(pending_seen)` 构造证据。(2) `confirm_takeover` 成功后才输出 `DRVDEATH|rebind=1`、`DRVDEATH|reset=1`、`DRVTAKEOVER|permit=1` 成功见证；失败输出 `reset=0`/`permit_refused` 且不输出这些成功见证（成功路径见证顺序与 xtask 期望列表保持一致）。(3) 新增 `SettlementLedger` 与 `driver_isolate_guards`：Done 验证通过后用 `settle_guards`（最多 3 次自动续做）结算管理器 1 次注销 + 5 次销毁 + 5 次 drop；重试耗尽或 Done 未通过时登记 `Isolated` 终态与归属（`Manager` 或 `ManagerWithWorker(worker_cookie)`）并输出 `DRVTAKEOVERDIAG|settle_state/owner/remaining/destroyed/dropped/step`，不再以清状态代替记录；早期失败分支（begin/clock/old_alive/no_namespace/spawn/identity/old_dma/guard_cap/domain_reserve/go/pin/guard_not_ready/pin_mismatch/bind_refused/permit_refused/activation_failed/prepare_failed/timeout）同样登记隔离终态，不产生成功见证。 |
| `user/drivers/src/block.rs` | 抽取 `close_takeover_guards(rt, guards)`（`driver-death`）：逐段注销后 drop，成功步骤只执行一次，失败返回错误并保留未完成槽位；`close_after_takeover` 改用它。 |
| `prima-user/src/lib.rs` | 仅 supervision/driver_recovery 相关：更新既有测试的证据构造；新增 `manager_death_before_worker_activation_blocks_epoch_two_and_keeps_pending_settlement`。 |
| `docs/superpowers/reports/2026-12-27-stage7-r3-r4-r6-takeover.md` | 本报告（新建）。 |

### 注入覆盖与通过判据（host 测试）

命令：`cargo test -p prima-user --features driver-death --lib --offline`（退出 0，
86 passed / 0 failed）、`cargo test -p prima-drivers --lib --features driver-death --offline`
（退出 0，7 passed）、`cargo test -p prima-drivers --lib --offline`（退出 0，6 passed）。
新增/相关测试名与条件、期望：

- `driver_recovery::tests::non_zero_stop_readback_and_single_flush_delay_or_failure_block_permit`：
  停止读回非零（0xff）时 `confirm_takeover` 返回 `StopUnconfirmed`、监督者保持
  `Quiescing`、`pending_settlement == Some(1)`、不可复用、`ReuseGate` 拒绝绑定；迟到
  停止确认后只结算一次。上下文/IOTLB 失效分别只延迟一项或失败（`flush_incomplete`
  的 5 种组合）时返回 `DmaUnconfirmed`、无 Bind 事件、绑定拒绝、门控不通过；即使
  `binding_released` 为真但单项未 `Completed`（4 种组合）仍不通过；两项齐备后许可 epoch 2。
- `driver_recovery::tests::late_confirmation_after_isolation_and_duplicate_calls_are_idempotent`：
  隔离超时后重复 `poll` 只报告一次；停止先到而 DMA 缺一项仍保持隔离、不许可；重复不完整
  确认不增加审计；迟到完整确认在隔离态只结算一次；重复完整确认返回同一 epoch、审计数
  不变、直接重复 `confirm_device_stopped`/`confirm_dma_invalidated` 返回 `None`。
- `driver_recovery::tests::manager_reclaim_transient_failure_resumes_within_bound_and_duplicate_call_is_noop`：
  对管理器 11 个位置（1 次注销 + 5 次销毁 + 5 次 drop）逐点各失败一次，`settle_guards`
  在同路径界内续做成功（`Settled`，`remaining=0`，`destroyed=5`，`dropped=5`，`attempts=2`），
  传输层恰好 12 次调用（1 次失败 + 11 次成功），已成功步骤不重放；已结算后重复调用不再
  发起系统调用（传输层对完成后额外调用 panic）。
- `driver_recovery::tests::manager_reclaim_persistent_failure_isolates_with_ownership_and_follow_up_settles`：
  对 11 个位置逐点持续失败超过上限时，结果 `Isolated`、`owner=Manager`、`attempts==3`、
  `last_failed_step==Some(k)`、`outstanding_epoch()==Some(1)`；逐点核对 `unregistered/
  destroyed/dropped/remaining` 与每槽 `slot_state`（`Held`/`DestroyedPendingDrop`/
  `Released`），不记作已释放（如段 0 销毁成功而 drop 失败时段占用与句柄分别计数）；
  重复调用不增加调用；外部显式续做释放全部槽位后重复入口只登记 `Settled`。
- `driver_recovery::tests::worker_activation_requires_pinned_live_manager_and_rejects_reused_slot`：
  精确固定且存活的管理器 epoch 2 许可可激活；同数值 id 新 generation 的复用槽、缺失
  发送者、非本协议载荷被忽略；固定管理器已死亡（旧会话迟到消息）返回 `ManagerLost`
  不激活；错误 epoch 返回 `RefuseEpoch`；`Abort` 始终有效。
- `driver_recovery::tests::manager_loss_before_activation_records_detached_worker_ownership`：
  激活前管理器失联时登记 `Isolated`、`epoch=1`、`owner=DetachedWorker(worker_cookie)`、
  5 段全部 `Held`、`outstanding_epoch()==Some(1)`；自动结算入口不把它记作已释放也不越界重试。
- `supervision::tests::manager_death_before_worker_activation_blocks_epoch_two_and_keeps_pending_settlement`：
  worker 已绑定 epoch 2 但未收到激活许可时管理器死亡：旧 worker 立即被阻止
  （`route_request == Dead`、`accepts_driver_operation` 为假）、`pending_settlement == Some(2)`、
  资源不可复用；组销毁与双确认后发布 epoch 3；旧 worker 完整 cookie 绑定返回
  `DuplicateInstance`；旧管理器 epoch/旧 worker 身份不能操作新实例。
- `block::tests::takeover_guards::worker_unregister_or_drop_failure_reports_error_and_retains_remaining_guards`：
  worker 5 段注销与 drop 共 10 个位置逐点失败分别返回错误并保留失败及之后槽位（之前
  已成功的段释放）；成功路径 10 次调用恰好一次释放全部。

静态与格式命令（均退出 0）：
`cargo clippy -p prima-user --features driver-death --all-targets --offline -- -D warnings`、
`cargo clippy -p prima-drivers --features driver-death --all-targets --offline -- -D warnings`、
`cargo clippy -p prima-services --features driver-death --bin prima-servicemgr --bin prima-supervisor --offline -- -D warnings`、
`cargo check -p prima-services --features driver-death --offline`（仅 `prima-beta` 既有
不可达/未使用变量警告）、`rustfmt --edition 2024 --check prima-user/src/driver_recovery.rs prima-user/src/lib.rs user/services/src/servicemgr.rs user/drivers/src/block.rs`。

### 失败反例与修复

1. 新测试初版把 `SettlementRecord.attempts` 期望为 2，实现只记录失败次数（1）；
   已改为在成功分支也登记本次尝试号，语义为“已做尝试次数”，重跑通过。
2. `DmaInvalidationEvidence` 增加字段后，`prima-user/src/lib.rs` 监督测试的 4 处结构体
   字面量编译失败（E0063）；已改为 `released()`/`flush_incomplete()` 构造。
3. `block.rs` 新测试中 `Capability::from_raw` 返回 `Result`（E0308）；改为 `.ok()` 后通过。
4. clippy `manual_is_multiple_of` 报 `block.rs` 测试中的 `index % 2 == 0`；改为
   `index.is_multiple_of(2)` 后通过。

### 契约差异与修订建议（不静默改规范）

1. 原[驱动任务死亡契约](../specs/2026-12-26-driver-task-death-recovery.md)仍记载管理器
   自身接管、以 poll 推进超时；实现已改为独立 worker、显式失败转换与（本次）双确认
   分离/终态登记。建议修订契约记载：`DmaInvalidationEvidence` 的上下文与 IOTLB 两项
   分别建模、`SettlementLedger` 的隔离终态与归属、同路径有界续做上限、worker 激活门控
   （固定存活管理器实例 + epoch 2）。
2. 真实内核仍只提供“旧绑定释放”这一用户态观测；host 测试通过分别延迟/失败 `context`
   与 `iotlb` 证明门控逻辑，但**不能**证明 QEMU 硬件上两项失效各自独立回报的时序。
   需在契约中注明该证据边界；如要机器级分别读取寄存器，需内核/协议新增只读观测入口
   （本片未改共享文件，留作后继）。
3. `Ready` 语义仍待 R4 裁定；本片未改变 `on_instance_ready` 的调用点。

### 未覆盖与限制

- 未运行 QEMU/xtask：`DRVDEATH|`/`DRVTAKEOVER|` 失败路径的串口诊断与新终态行只在
  宿主模型和 `cargo check`/`clippy` 层面核对；成功路径见证顺序与 xtask 期望列表一致
  （`died, spawn, rebind, reset, permit, bound, read, late, reclaimed=5, done`）。
  `confirm_takeover` 成功前的早期失败不输出 `rebind/reset/permit/reclaimed/done`；
  若双确认已完成而随后绑定或激活失败，仍会先输出真实中间事件 `rebind/reset/permit`
  （激活前还有 `bound`），随后以失败诊断登记隔离终态且绝不输出 `reclaimed/done`；
  QEMU 实跑由 lead 串行执行。
- 管理器任务被销毁后，被阻塞的 worker 与旧段在真实内核中的最终释放依赖任务销毁/
  监督者收尾；host 只登记归属 `DetachedWorker` 与终态，未在 QEMU 验证强制终止 worker
  的释放路径。
- 共享工作树含其他轨道未提交改动（`prima-runtime/src/device/quota.rs`、
  `prima-user/src/disk_service.rs`、`proxy.rs`、`scripts/*`、`user/services/src/service.rs`）；
  本片 host 验收在共享树执行，未用隔离副本重跑。合入后应在干净候选复跑。
- 未做组织级独立复核；不更新阶段跟踪勾选。

### 下一步（R4/R6）

见下文 R4 与 R6 小节（均已完成 host 片；QEMU 机器证据待 lead 串行）。

## R4：动态应用同一镜像续行与请求结局（host 协议/状态片）

### 范围与关键限制（先读）

R4 的交付是 `driver_recovery.rs` 内新增的**宿主可验证协议/状态模型**与测试：
`DynamicApp`、`RecoveryService`/`PersistentRecoveryState`/`RecoveredRequest`、
`RequestOutcome`、`ServiceIdentityRecord`、`ServiceReadiness`/`ServiceReadyGate`。
它把“存活动态应用—在途读触发驱动死亡—R3 接管—替代服务 epoch 2—原身份查询—新请求”
串成一条可重复的 host 轨迹，并按 DG-5 请求表状态区分 Complete/InProgress/Unknown。
**它不是 QEMU 中真实动态 ELF/TLS 装载器的执行轨迹**：本环境未运行 QEMU/xtask，默认
镜像与既有冻结事件未改，也未新增镜像 kind。QEMU 侧的同镜像动态应用续行需要下述
共享接线（见“共享文件精确补丁建议与 QEMU 计划”），在 lead 落下前 7-E/7-G 的联合
机器证据仍为缺夹具，不能以本 host 模型替代。

### 模型语义

- **原应用身份连续性**：`DynamicApp { cookie, tls_value, init_count, pending_request,
  committed_block, committed_value }`。应用启动 `DYN_TLS_INITIAL=5`、`init_count=1`，
  经共享库调用累加 TLS；驱动死亡前后应用实例不重启，恢复后核对 cookie/TLS/初始化
  计数/未决请求 ID/已提交状态均保持预期（`init_count` 仍为 1，无二次初始化）。
- **替代服务与身份序号**：`ServiceIdentityRecord { epoch, instance_cookie, mapping_seq,
  lease_seq, audit_seq, other_domain_completions }`；`RecoveryService::restart` 只保留
  持久请求表、块内容与独立副作用计数，服务 epoch/实例 cookie 换代；旧 epoch 记录
  保留但不被新请求使用。
- **请求结局**：请求表沿用 `prima_runtime::recovery::{ClientRequestId, RequestState}`；
  `Admitted → InProgress`，`EffectPending → Unknown{None}`（未落盘结果），显式
  `Unknown{Some(status)}`，`Complete{status}` 只按既有结果返回。`executions` 与
  `side_effects` 独立计数：查询/重试/裁定不增加执行次数，`side_effects` 仅在写副作用
  真正落到块存储时加一。
- **不确定写裁定**：`adjudicate_effect_pending` 仅在目标块回读与效果内容一致时按
  可查询事实判已生效并补记 Complete；回读缺失或与效果不一致时登记协议 `Unknown`，
  不重放副作用。
- **Ready 语义**：`ServiceReadyGate::new()` 恒从 `ProbeEnd` 开始；`on_instance_ready`/
  `done=1` 不改变它（只证明探针结束）。只有探针结束后由**外部客户端**（请求 cookie
  非零且不等于替代实例 cookie，排除 worker 自读）、由替代服务 epoch 2 完成的新请求
  才转入 `ServiceReady` 并记录唯一一条 `ReadinessEvidence`（请求 ID、served_epoch、
  副作用数、映射/租约/审计序号）；旧 epoch、零 cookie、worker 自读均不计入，后续
  请求不替换首条证据。

### 测试（host）

命令：`cargo test -p prima-user --features driver-death --lib --offline`（本片当前运行
93 passed / 0 failed，含下列 4 项新增；总数含其他轨道并存测试）。

- `driver_recovery::tests::dynamic_app_survives_driver_death_and_continues_with_replacement_service`：
  原应用 cookie、TLS 累积（5→69）、初始化计数=1、未决读 R1=(app_cookie,2) 与已提交写
  W0=(app_cookie,1)=0xC0FFEE 跨驱动死亡保持；驱动槽 0 死亡进入 R3 接管（`begin_takeover`
  → 双确认 → `bind_authorized_instance`/`bind_instance` epoch 2），期间另一域（槽 1）
  完成计数 +2；替代服务 epoch 2、实例 cookie 不同、mapping_seq/lease_seq 1→2、审计
  序号增加、另一域完成数记录；原应用按原身份查询 R1 为 `InProgress`、同 id 重试一次
  得到块 1 内容且 `executions=1`/`served_epoch=2`；W0 只返回既有结果不重执行；原应用
  提交不同内容新请求 R2=(app_cookie,3) 写块 5=0xBEEF_0001，由 epoch 2 处理，
  `executions=1`、`side_effects=2`（W0+R2；读无副作用）、块内容与身份序号逐项断言；
  最后确认 Ready 门：`on_instance_ready` 后仍 `ProbeEnd`，worker 自读/旧 epoch 请求
  不计入，外部客户端 R2 完成后才 `ServiceReady` 并带完整证据字段。
- `driver_recovery::tests::lost_reply_query_returns_existing_result_once_without_second_side_effect`：
  写 W1 生效且结果落盘后回复丢失；原身份重试 `admit` 返回 `Existing(Complete)`，
  `resubmit`/`query` 重复返回同一结果，`executions=1`、`side_effects=1`；同身份不同
  内容为 `Conflict` 且不产生第二次写；服务重启到 epoch 3 后仍只返回既有结果。
- `driver_recovery::tests::effect_before_result_persisted_is_adjudicated_from_facts_or_unknown_never_replayed`：
  写已生效（`side_effects=1`）但结果落盘前中断即重启：查询/重试先返回 `Unknown` 不
  重放；回读与效果一致时裁定 `Complete` 且副作用/执行计数仍为 1；回读缺失（None）
  或回读不一致（Some(0) vs 0xEE33）时登记 `Unknown{Some(status)}`，后续查询/重试
  保持 Unknown，副作用计数仍为 1。
- `driver_recovery::tests::ready_after_takeover_is_probe_end_until_external_client_request_completes`：
  worker 自读、旧服务 epoch、零 cookie 的请求都不能把 `ProbeEnd` 变成 `ServiceReady`；
  外部应用请求由 epoch 2 完成才转入并固定首条证据（含映射/租约/审计序号），后续请求
  不替换证据。

### 失败反例与修复

- `dynamic` 模型中没有发现逻辑失败；实现了反例断言以防止：`resubmit` 对 EffectPending/
  Unknown 写重放（测试 C 断言不重放）、不同内容同身份覆盖（Conflict + 失败应用）、
  worker 自读充当外部请求（Ready 门拒绝）、重启后副作用重复计数（side_effects 保持 1）。
- 测试编写时移除了一个多余的 `request_op` 包装函数（与 `request_id` 重复），避免
  无意义 API。

### Ready 语义裁定与契约修订建议

- **当前实现（含本次 R3 改动）仍是探针语义**：`Done` 后设备已关闭、worker 空闲、
  BETA 槽不注册/不转发，管理器调用 `on_instance_ready` 后立即写调试端口退出；不存在
  Ready 后外部客户端请求的 QEMU 证据。`on_instance_ready` 目前仍会 `budget.on_success`
  清零连续失败，但该调用点早于服务可用性。
- **建议修订**（与[contract alignment 报告](2026-12-27-stage7-contract-alignment.md)一致，
  由 lead 落入规格）：将 `on_instance_ready` 明确为“探针完成”事件；新增“服务可用”
  事件/调用点，要求满足 `ServiceReadyGate` 的条件（Ready 后外部客户端请求经当前服务
  epoch 完整身份完成，含请求 ID、副作用与资源序号证据）后才允许清零连续失败计数或
  对外宣告服务可用；在此之前报告和见证不得把 `DRVDEATH|done=1`/退出 16 写为服务恢复。

### 共享文件精确补丁建议与 QEMU 计划（交 lead 串行）

1. **文档索引**：`docs/superpowers/reports/README.md` 阶段 7 列表加本报告链接（见 R3
   消息的同一行），并执行 `python3 scripts/docs.py build` / `check`。
2. **QEMU 同镜像动态应用续行（如需机器证据，建议新增 feature，不改默认镜像）**：
   - `prima-user/Cargo.toml` 新增 `driver-death-r4 = ["driver-death"]`；
     `user/services/Cargo.toml` 新增 `driver-death-r4 = ["prima-user/driver-death-r4"]`；
     `xtask/Cargo.toml` 新增 `driver-death-r4 = ["prima-services/driver-death-r4"]`。
   - `user/services/src/beta.rs`（owned 可后续补）在 `driver-death-r4` 下注册替代服务
     端点并在 worker 激活后保留设备/服务循环（不关闭设备、不退出），用管理器转发；
     `user/services/src/servicemgr.rs` 在 `driver-death-r4` 下把 BETA 槽路由到新 epoch 2
     实例，并在 `ServiceReadyGate` 收到外部应用请求后才输出服务可用见证。
   - 动态应用侧：在 `driver-death-r4` 镜像中加入存活动态应用任务（复用 7-E 原生动态
     装载夹具或 `libos/linux/dyn` 变体，需 `xtask/src/image.rs` 增补程序清单）；应用
     在驱动死亡前记录 cookie/TLS/初始化计数/未决请求 ID/已提交状态，在恢复后按原身份
     查询并由替代服务处理内容不同的新请求，输出带服务 epoch/请求 ID/副作用/映射/租约/
     审计/另一域完成数的见证。
   - `xtask/src/qemu.rs` 新增两轮校验命令（如 `test-driver-death-r4`）检查上述见证与
     旧身份/旧 epoch 拒绝、Unknown 不重放、Ready 门；不得修改既有 `test-driver-death`
     的 13 条见证顺序或默认镜像事件。
   - 上述共享接线未在本片修改或运行；在落地前 R4 的机器证据为空，只有本报告的 host
     模型与测试。

### 未覆盖与限制（R4）

- 未在 QEMU 执行真实动态 ELF/TLS 装载器跨驱动死亡的续行；host 模型用 `DynamicApp`
  字段模拟同一镜像存活应用身份，不构成 7-E 机器证据。`DynamicApp` 字段跨死亡前后
  相等是模型保持断言，`ServiceIdentityRecord` 的 `mapping_seq/lease_seq` 是构造输入；
  只有请求表 Conflict/EffectPending→Unknown/不重放/served_epoch/ProbeEnd→ServiceReady
  等协议语义断言具判别力，报告不得把它们读作真实 TLS/设备序号续行证据。
- 未修改 `prima-runtime/src/recovery`、`libos/linux/src/linux_store.rs` 或默认 C 客户端；
  回复丢失/Unknown 的 host 协议语义模型复用 `ClientRequestId`/`RequestState` 名称，
  但不声称默认 C 客户端已接入完整 DG-5 查询/对账链路（沿用 R2 报告限制）。
- 映射/租约/审计序号与另一域完成数在 host 模型中作为记录的计数/序号，未在 QEMU
  真实设备上逐项采集；QEMU 采集需上述接线。

## R6：2/4 vCPU 撤销、重绑、重复死亡联合矩阵与预算耗尽（host）

### 改动文件与摘要

| 文件 | 摘要 |
|---|---|
| `prima-user/src/lib.rs`（仅 supervision 相关） | 新增 `MAX_DRIVER_CPUS = 4` 与 `CpuRevocationTargets`（目标 mask、确认 mask、逐 CPU 确认计数；`confirm` 拒绝非目标/越界/重复，`all_confirmed`/`reuse_allowed`）；`DriverSlot` 增加 `revoke_targets`；新增 `DriverSupervisor::begin_revocation_targets`、`confirm_revocation_cpu`、`revocation_targets`、`settle_deadline_ms`，`confirm_revocation` 在目标 CPU 未全部确认时返回 `RevocationPending`；`bind_instance`/`confirm_revocation` 清除目标集合；`DriverRefusal::InvalidCpuTarget` 映射为 `DriverOutcome::Failed`。既有无目标 `begin_revocation` 行为不变。 |
| `docs/superpowers/reports/2026-12-27-stage7-r3-r4-r6-takeover.md` | 本报告（R6 小节）。 |

### 测试（host，2/4 vCPU 参数矩阵）

命令与结果：`cargo test -p prima-user --features driver-death --lib --offline` → 退出 0，
**93 passed / 0 failed**（`--lib supervision` 过滤 33 passed）；`cargo test -p prima-user
--lib --offline` → 93 passed（默认无 feature 构建同样通过）；`cargo clippy -p prima-user
--features driver-death --all-targets --offline -- -D warnings` → 退出 0；
`cargo check -p prima-services --features driver-death --offline` → 退出 0（仅 `prima-beta`
既有警告）；`cargo clippy -p prima-services --features driver-death --bin prima-servicemgr
--bin prima-supervisor --offline -- -D warnings` → 退出 0；`rustfmt --edition 2024 --check`
四个 owned 文件 → 退出 0。

- `supervision::tests::smp_two_and_four_vcpu_revocation_rebind_repeated_death_matrix_is_bounded`：
  对 `cpus=2` 与 `cpus=4` 各跑 6 轮死亡（首轮 epoch 1 已就绪；后续绑定新代次但**不调用**
  `on_instance_ready`，模拟成功就绪前重复终止）。每轮记录 `SmpRoundRecord { cpus, epoch,
  restarts, backoff_ms, settle_deadline_ms, stop_reason }`：
  - 撤销使用 `begin_revocation_targets(cpus)`；`revocation_targets` 目标 mask 为
    `(1<<cpus)-1`，确认前 `all_confirmed()/reuse_allowed()` 为假，旧请求
    `accepts_request` 为假且首轮显式 `route_request -> RevocationPending`。
  - `on_instance_death` 后 `settle_deadline_ms == now + DEFAULT_SETTLE_TIMEOUT_MS`
    （1000 ms）且 `pending_settlement == Some(epoch)`；一轮（epoch 2）验证
    `poll(deadline-1)=None`、`poll(deadline)=Isolated` 只报一次、隔离期间不可复用、迟到
    确认仍完成结算并清除期限；各轮 `restarts` 依次为 1..5（第 6 轮保持 5），`Bind`
    退避依次为 `10,20,40,80,160` ms；第 6 轮 `confirm_dma_invalidated` 返回
    `Stopped{RestartsExhausted}`，`phase==Stopped`、`stop_reason==RestartsExhausted`。
  - 每轮先确认 `cpus-1` 个目标 CPU（含重复确认幂等 `Ok(false)`、`acks==1`、确认 mask/
    pending mask 断言）；**最后确认前** `bind_instance(next)` 返回
    `RevocationPending`、`accepts_request(next)` 为假；首轮验证非目标/越界 CPU 返回
    `InvalidCpuTarget` 且确认集合不变。最后一个 CPU 确认后 `all_confirmed()/reuse_allowed()`
    为真，`confirm_revocation` 成功，才允许 `bind_instance(next)`。
  - 同一数值 task id、新 generation 的新实例绑定后：旧 cookie `accepts_request` 为假、
    旧 service epoch 资源 token `accepts_resource(..., old_epoch)` 为假、新 epoch 资源
    token 为真；首轮显式断言旧 cookie `route_request`/`complete_request` 返回
    `StaleCookie`、旧 epoch 返回 `StaleEpoch`、旧 epoch 迟到 `confirm_revocation_cpu`
    返回 `StaleEpoch` 且不触碰新实例。
  - 另一域（槽 1）在确认等待窗口、隔离窗口与停止后持续 `route_request`/`complete_request`，
    每轮 `progress(1)` 递增；预算外（`Stopped` 后）`bind_instance(7)` 返回 `Stopped`、
    重复死亡/确认无新审计，审计统计 `RestartScheduled=5`、`Stopped=1`。
- `supervision::tests::smp_cross_core_targets_confirm_out_of_order_and_late_revocation_is_old_only`：
  `CpuRevocationTargets` 对 2/4 核验证乱序确认（从最后一个 CPU 开始）、重复确认幂等、
  非目标/越界 CPU 拒绝、确认全部前 `all_confirmed()/reuse_allowed()` 为假、最后确认才为真，
  `new(0)`/`new(5)` 返回 None；监督者侧重：部分确认时 `confirm_revocation` 返回
  `RevocationPending`，最后确认后才成功；`begin_revocation_targets(...,0)` 返回
  `InvalidCpuTarget`；对已退休旧实例的迟到 4 核撤销与逐 CPU 确认期间新实例请求持续被接受，
  第二目标在飞时返回 `RevocationPending`；普通无目标撤销的 `confirm_revocation_cpu`
  返回 `InvalidCpuTarget`；`InvalidCpuTarget.outcome()==Failed`。

### 失败反例与修复

1. 矩阵初版在每轮重绑后调用 `on_instance_ready`，导致预算 `on_success` 每轮清零，
   `restarts` 始终为 1 而与预期递增 2 不符（失败点 `left 1 right 2`）；改为模拟
   “成功就绪前重复终止替代实例”不调用 `on_instance_ready`，预算按 5 次连续失败递减到
   `RestartsExhausted`。成功就绪清零预算仍由既有 `readiness_resets_the_driver_budget_and_deadline`
   覆盖，未放宽预算。
2. 矩阵中过密的拒绝断言耗尽 `MAX_DRIVER_AUDIT=64`，出现 `Err(AuditFull)`（失败点
   `left Err(AuditFull) right Err(StaleCookie)`）；未改审计容量，改为关键拒绝（旧 cookie/
   旧 epoch/越界 CPU/首轮 BindNotReady）只在首轮显式触发，其余轮以无审计的
   `accepts_request`/`accepts_resource`/目标集合查询断言，保持每轮在 64 条审计内。
3. clippy 报 `collapsible_if`（`begin_revocation_inner` 目标安装）与 `needless_range_loop`
   （记录数组遍历）；改写为组合 `if let` 与 `iter().enumerate()` 后通过。

### 未覆盖与限制（R6）

- 本矩阵是对 CPU 数（2/4）的**宿主策略模型**，不是 QEMU 多核执行；未运行 QEMU/xtask，
  未在 2/4 vCPU 机器上采集逐核 IOTLB 失效中断/确认或真实 `-smp` 配置下的驱动死亡。
- 内核侧逐核 shootdown 目标与确认实现属 7-B（`arch/x86_64/kernel/src/tlb.rs` 等，未改）；
  本片只在监督者/恢复模型中加入 `CpuRevocationTargets` 的逐 CPU 确认门控。真实目标 CPU
  是否被内核逐个确认、最后确认前的页复用保护仍未由本片机器验证。
- 另一域持续进展由 `DriverSupervisor` 槽 1 的 `route_request`/`complete_request` 计数
  记录，非第二个真实设备/驱动任务实例。
- 不勾选 7-B/7-D/7-G；组织级独立复核未做。

### 共享文件精确补丁建议与可复核 QEMU 运行计划（交 lead 串行）

1. **无需改 Cargo/protocol/kernel 即可复跑宿主矩阵**：
   `cargo test -p prima-user --features driver-death --lib supervision --offline`
   （期望 33 passed）。
2. **QEMU 2/4 核联合复核（建议，未实施）**：现有 `test-driver-death` 以默认 QEMU 参数
   （单 vCPU）运行。建议在 `xtask/src/qemu.rs` 的 `test_driver_death` 中新增可选的
   `-smp 2` / `-smp 4` 两轮变体（或新命令 `test-driver-death-smp`），保持既有 13 条
   `DRVDEATH|`/`DRVTAKEOVER|` 顺序与默认镜像事件不变；每轮额外断言：
   - 驱动死亡与重绑期间逐 CPU 的 IOTLB 失效确认计数（需内核/探针新增只读诊断输出或沿用
     7-B 的 shootdown 诊断），最后确认前不出现 `permits/bound/reclaimed`；
   - 另一域（例如并发 IPC/文件请求）在故障窗口内完成序号增长；
   - 第六次死亡后 `Stopped{RestartsExhausted}` 且有界退出，无第 6 次重启；
   - 旧 cookie/旧 epoch 请求在槽位复用后仍被拒绝。
   运行命令示例（待 lead 修改 xtask 后）：`cargo run -q -p xtask --features driver-death
   -- test-driver-death-smp`（2 核、4 核各两轮串行）。在补丁与运行完成前，R6 的 QEMU
   机器证据为空，只有上述 host 矩阵。

### 综合验证汇总（本轮实跑，host）

| 命令 | 退出码/结果 | 范围 |
|---|---|---|
| `cargo test -p prima-user --features driver-death --lib --offline` | 0；93 passed / 0 failed（含 R3/R4/R6 新增 + 其他轨道并存测试） | host |
| `cargo test -p prima-user --lib --offline` | 0；93 passed / 0 failed | host |
| `cargo test -p prima-user --features driver-death --lib supervision --offline` | 0；33 passed | host |
| `cargo test -p prima-user --features driver-death --lib driver_recovery --offline` | 0；25 passed | host |
| `cargo test -p prima-drivers --lib --features driver-death --offline` | 0；7 passed | host |
| `cargo test -p prima-drivers --lib --offline` | 0；6 passed | host |
| `cargo clippy -p prima-user --features driver-death --all-targets --offline -- -D warnings` | 0 | 静态 |
| `cargo clippy -p prima-drivers --features driver-death --all-targets --offline -- -D warnings` | 0 | 静态 |
| `cargo clippy -p prima-services --features driver-death --bin prima-servicemgr --bin prima-supervisor --offline -- -D warnings` | 0 | 静态 |
| `cargo check -p prima-services --features driver-death --offline` | 0（仅 `prima-beta` 既有不可达/未使用变量警告） | 静态 |
| `rustfmt --edition 2024 --check prima-user/src/driver_recovery.rs prima-user/src/lib.rs user/services/src/servicemgr.rs user/drivers/src/block.rs` | 0 | 格式 |
| `cargo run -q -p xtask --features driver-death -- test-driver-death` | **未运行**（QEMU 由 lead 串行） | QEMU |
| `docs.py self-test/build/check`、完整 workspace、Lean | **未运行**（共享树含其他轨道未提交改动；由 lead 串行） | 文档/整仓 |

证据范围说明：共享工作树为 `205877d` 加其他成员未提交改动；上述 host 结果在该共享树
取得，未用 `git archive` 隔离副本复跑。合入后须在干净候选重跑 host 与 QEMU 矩阵。


## R4 补充：同镜像动态应用续行的 `driver-death-r4` QEMU 路径（实现与共享接线）

### 实现范围（本次新增，仍只改 owned 文件）

新增本地特性门控 `driver-death-r4`（不启用时默认镜像与既有 `driver-death`
`test-driver-death` 13 条见证路径不变、无新镜像 kind）：

| 文件 | 内容 |
|---|---|
| `prima-user/src/driver_recovery.rs` | 新本地角色 `DYNAMIC_APP_NAME`/`OTHER_DOMAIN_NAME`；R4 本地消息 tag `0xDD20..0xDD2E` 与载荷编解码（请求/执行、结果/回复含 20 位值与 4 位独立副作用计数、service open、cookie 分片、事件、ping/ack）；`r4_write_pattern`/`r4_block_value`；probe 侧 `run_r4`（旧 BETA 实例等待管理器指令：执行已提交写/读、ArmRead 后发事件+ARMED 自毁）、`dynamic_app`（同一存活任务维护 cookie/TLS 累加 5→69/初始化计数=1/未决请求 seq2/已提交值 0xC0FFE；恢复后核对身份与原请求，重试原读、读回已提交块、提交不同内容新请求 seq4=0xBEEF1/写块 5，回复丢失 seq5、Unknown 不重放/事实裁定 seq6，保持存活不退出）、`other_domain`（另一域持续 ping 完成）、`serve_r4_worker`（worker 激活读回后仅释放旧隔离诱饵登记，保持新设备/队列存活作为 epoch 2 替代服务，按管理器 EXEC 驱动真实设备读写并用 `RecoveryService` 请求表去重/裁定，STOP 时关闭设备）；测试 `r4_payloads_roundtrip_and_keep_legacy_tags_distinct`。 |
| `user/services/src/beta.rs` | `driver-death-r4` 下按 `name_raw` 分派 `DYNAMIC_APP_NAME`→`dynamic_app`、`OTHER_DOMAIN_NAME`→`other_domain`、`TAKEOVER_WORKER_NAME`→`worker`，普通 BETA 角色→`run_r4`；非 r4 构建原样调用 `run`。 |
| `user/drivers/src/block.rs` | `Device::release_takeover_guards`（仅释放 5 个旧隔离诱饵的注销/drop，不释放新实例设备/页/队列）。 |
| `user/services/src/servicemgr.rs` | `DriverTakeover::Serving`；`DriverR4State` 与角色创建（服务建好后用 BETA 代码段创建动态应用与另一域任务，derive 管理器→任务发送权与旧 BETA 发送权）；主循环 R4 消息处理：旧探针事件→基础 `DRVDEATH|probe/bind/armed` 见证，应用请求转发（旧 BETA 或替代服务 worker），另一域 ping 计数，应用事件→`DRVDEATHR4|` 见证；AwaitingDone 接收 R4 service open（校验 activated/read_ok/late_ok/released/did/qgen/新页互异非旧页 + 监督许可），`settle_guards` 回收旧段，`on_instance_ready` 记 `probe_done=1`（仅探针结束），发送 app cookie 分片 + RESUME；Serving 转发结果、模拟 seq5 回复丢失、STOP/STOPPED，`ServiceReadyGate` 仅在外部客户端 seq4 新请求完成后置 `service_ready=1`；结束输出 `DRVDEATHR4DIAG|` 汇总并按成败写调试端口 16/17。 |

稳定见证（单写者管理器；两轮应一致，按前缀分别校验顺序）：
- `DRVDEATH|`/`DRVTAKEOVER|`：`probe=1, bind=1, armed=1, died=1, spawn=1, rebind=1,
  reset=1, permit=1, bound=1, read=1, late=1, reclaimed=5`（无 `done=1`，由 R4 done 取代）。
- `DRVDEATHR4|`：`app_up=1, app_committed=1, app_submitted=1, probe_done=1, app_checked=1,
  old_request=1, committed_ok=1, new_request=1, service_ready=1, reply_lost=1,
  existing_result=1, uncertain_unknown=1, unknown_no_replay=1, adjudicated=1, done=1`。
- 诊断 `DRVDEATHR4DIAG|key=value`：角色/实例 cookie、service_epoch=2、side_effects=4
  （旧服务 1 + 替代服务独立计数 3）、mapping_seq=2、lease_seq、audit_seq、
  other_completions/other_during_takeover、ready_state=1、ready_seq=4、ready_epoch=2、
  service_effects=2、ready_audit_seq；`DRVTAKEOVERDIAG|r4_roles=1`。

### 隔离副本验证（共享 Cargo 尚未加 feature；未改共享文件）

隔离副本 `/tmp/r4-iso` = `git archive HEAD` + 四个 owned 文件 + 临时
`prima-user`/`user/services` Cargo feature 行（见下）。结果：
- `cargo test -p prima-user --features driver-death-r4 --lib --offline` → 退出 0，94 passed / 0 failed（含新 payload 测试）。
- `cargo clippy -p prima-user --features driver-death-r4 --all-targets --offline -- -D warnings` → 0。
- `cargo clippy -p prima-services --features driver-death-r4 --bin prima-servicemgr --bin prima-supervisor --bin prima-beta --offline -- -D warnings` → 0。
- `cargo check -p prima-services --features driver-death-r4 --offline` → 0。
- 同隔离副本无 r4：`cargo clippy -p prima-user --features driver-death --all-targets --offline -- -D warnings` → 0；`cargo clippy -p prima-services --features driver-death --bin prima-servicemgr --offline -- -D warnings` → 0。

共享工作树（尚未含 Cargo feature 行）：`cargo test -p prima-user --features driver-death --lib --offline` → 0，94 passed；`cargo test -p prima-drivers --lib --features driver-death --offline` → 0，7 passed。**未运行 QEMU/xtask/docs.py**；按当前工作树在未加 feature 前运行 `clippy -D warnings` 会报 `unexpected_cfgs: driver-death-r4`（加入下列 Cargo feature 后消失，已在隔离副本验证）。

### 共享文件精确补丁（交 lead）

1) `prima-user/Cargo.toml`（`[features]` 内 `driver-death` 行后）：
```
driver-death-r4 = ["driver-death"]
```
2) `user/services/Cargo.toml`（`[features]` 内 `driver-death` 行后）：
```
driver-death-r4 = ["prima-user/driver-death-r4"]
```
3) `xtask/Cargo.toml`（`[features]` 内 `driver-death` 行后）：
```
driver-death-r4 = ["prima-services/driver-death-r4"]
```
4) `xtask/src/main.rs` 在 `"test-driver-death"` 分支后新增：
```rust
        "test-driver-death-r4" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "driver-death-r4") {
                return Err(
                    "test-driver-death-r4 requires --features driver-death-r4 at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            qemu::test_driver_death_r4(&images.bios)
        }
```
5) `xtask/src/qemu.rs` 新增函数 `test_driver_death_r4`（与 `test_driver_death` 相同的
q35+intel-iommu+blk0 参数拼接，两轮）：
```rust
pub(crate) fn test_driver_death_r4(image: &Path) -> Result<(), String> {
    let disk = ensure_blk_test_disk()?;
    let base_expected = [
        "DRVDEATH|probe=1", "DRVDEATH|bind=1", "DRVDEATH|armed=1", "DRVDEATH|died=1",
        "DRVTAKEOVER|spawn=1", "DRVDEATH|rebind=1", "DRVDEATH|reset=1",
        "DRVTAKEOVER|permit=1", "DRVTAKEOVER|bound=1", "DRVDEATH|read=1",
        "DRVDEATH|late=1", "DRVTAKEOVER|reclaimed=5",
    ];
    let r4_expected = [
        "DRVDEATHR4|app_up=1", "DRVDEATHR4|app_committed=1", "DRVDEATHR4|app_submitted=1",
        "DRVDEATHR4|probe_done=1", "DRVDEATHR4|app_checked=1", "DRVDEATHR4|old_request=1",
        "DRVDEATHR4|committed_ok=1", "DRVDEATHR4|new_request=1",
        "DRVDEATHR4|service_ready=1", "DRVDEATHR4|reply_lost=1",
        "DRVDEATHR4|existing_result=1", "DRVDEATHR4|uncertain_unknown=1",
        "DRVDEATHR4|unknown_no_replay=1", "DRVDEATHR4|adjudicated=1",
        "DRVDEATHR4|done=1",
    ];
    let failure_diags = [
        "clock_unavailable=1", "old_alive=1", "begin_refused=1", "spawn_failed=1",
        "identity_invalid=1", "go_failed=1", "permit_refused=1", "worker_failed=1",
        "bind_refused=1", "activate_failed=1", "not_done=1", "takeover_timeout=1",
        "destroy_failed=1", "reset=0", "r4_roles_failed=1", "r4_old_failed=1",
        "r4_app_failed=1", "r4_service_invalid=1", "r4_not_done=1", "r4_service_timeout=1",
    ];
    let mut base_baseline: Option<Vec<String>> = None;
    let mut r4_baseline: Option<Vec<String>> = None;
    for run in 1..=2 {
        let mut args = qemu_args(image);
        // 与 test_driver_death 相同的 -machine q35 / blk0 addr=04.0,iommu_platform=on 拼接
        let machine = args.iter().position(|a| a == "-machine").ok_or("missing -machine")?;
        args[machine + 1] = OsString::from("q35");
        let index = args.iter().position(|a| a == "-drive").ok_or("missing boot drive")?;
        args.splice(index..index, [
            OsString::from("-device"), OsString::from("intel-iommu"),
            OsString::from("-drive"),
            OsString::from(format!("id=data0,if=none,format=raw,cache=none,file={}", disk.display())),
            OsString::from("-device"),
            OsString::from("virtio-blk-pci,id=blk0,drive=data0,addr=04.0,disable-legacy=on,queue-size=128,iommu_platform=on"),
        ]);
        let output = run_captured_with(args, RECOVERY_TIMEOUT)?;
        validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)
            .map_err(|error| with_output(error, &output))?;
        let pick = |prefixes: &[&str]| -> Vec<String> {
            output.stdout.lines().map(str::trim)
                .filter(|line| prefixes.iter().any(|p| line.starts_with(p)))
                .map(str::to_owned).collect()
        };
        let base = pick(&["DRVDEATH|", "DRVTAKEOVER|"]);
        let r4 = pick(&["DRVDEATHR4|"]);
        if base != base_expected { return Err(format!("run {run} base trace {base:?}")); }
        if r4 != r4_expected { return Err(format!("run {run} r4 trace {r4:?}")); }
        match &base_baseline {
            Some(prev) if prev != &base => return Err(format!("run {run} base differs")),
            None => base_baseline = Some(base), _ => {}
        }
        match &r4_baseline {
            Some(prev) if prev != &r4 => return Err(format!("run {run} r4 differs")),
            None => r4_baseline = Some(r4), _ => {}
        }
        for line in output.stdout.lines() {
            let line = line.trim();
            if let Some(token) = failure_diags.iter().find(|token| line.contains(*token)) {
                return Err(format!("run {run} diagnostic failure {token}: {line}"));
            }
        }
        let mut diag = std::collections::HashMap::new();
        for line in output.stdout.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("DRVDEATHR4DIAG|")
                && let Some((key, value)) = rest.split_once('=')
                && let Ok(number) = value.parse::<u64>()
            { diag.insert(key.to_owned(), number); }
        }
        let get = |key: &str| diag.get(key).copied()
            .ok_or_else(|| format!("run {run} missing R4 diag {key}"));
        let (app, worker, old) = (get("app_cookie")?, get("worker_cookie")?, get("old_cookie")?);
        if app == 0 || worker == 0 || old == 0 || app == worker || app == old || worker == old {
            return Err(format!("run {run} R4 identities not distinct: {app}/{worker}/{old}"));
        }
        if get("service_epoch")? != 2 || get("side_effects")? != 4
            || get("mapping_seq")? != 2 || get("lease_seq")? < 1
            || get("audit_seq")? < 1 || get("other_during_takeover")? < 1
            || get("ready_state")? != 1 || get("ready_seq")? != 4
            || get("ready_epoch")? != 2 || get("service_effects")? != 2
        {
            return Err(format!("run {run} R4 diag mismatch: {diag:?}"));
        }
        println!("PASS driver-death-r4 run={run}");
    }
    Ok(())
}
```
无需改 `xtask/src/image.rs`（应用/另一域/替代服务复用 BETA 代码段角色，无新镜像 kind）。

可复跑命令（lead 串行，先清 artifact 缓存避免旧服务副本）：
```
cargo build -p prima-user --target x86_64-unknown-none --bins
cargo build -p prima-services --target x86_64-unknown-none --bins
rm -rf target/x86_64-unknown-none/debug/deps/artifact/prima-user-*
rm -rf target/x86_64-unknown-none/debug/deps/artifact/prima-services-*
cargo run -q -p xtask --features driver-death-r4 -- test-driver-death-r4
cargo run -q -p xtask --features driver-death -- test-driver-death
```
期望：前者两轮 `PASS driver-death-r4 run=1/2`（退出 0），后者既有 13 条见证顺序和退出码不变。未运行前不得把 R4 QEMU 机器证据记为通过。

**lead 首次 QEMU 实跑（2026-12-27）**：共享 Cargo 特性链合入后首次运行时发现
`user/services` 的 `driver-death-r4` 需同时启用本包 `driver-death`，否则 `beta.rs`
的 `cfg(all(...))` 编译不到 R4 分派，镜像实际回到默认启动。修正特性链并显式重建
`prima-services` 后，`test-driver-death-r4` 输出到达
`DRVTAKEOVERDIAG|r4_roles=1`、`DRVDEATH|probe=1`、`DRVDEATHR4|app_up=1` 后 60 s 超时
（退出 1），缺 `DRVDEATH|bind=1` 及后续见证；stderr 有 `vtd_iova_to_slpte` 对
`dev=00:04:00 iova=0x267000` 的翻译错误。该路径**尚未通过 QEMU**，需继续定位；同时
`--features driver-death-r4` 实际编译到服务 R4 代码后 `clippy -D warnings` 报
`prima-beta` 的既有 unreachable/unused 与 `prima-servicemgr` 两处 too_many_arguments，
待修，不能把隔离副本中未编译到 R4 分支的 clippy 结果当作通过。

### 本次 R4 QEMU 路径的限制

- 仅隔离副本编译/clippy/host 测试通过；**真实 QEMU 行为未验证**，首次实跑可能暴露调度/任务 ID 容量/时序问题（尤其另一域 `other_during_takeover > 0`、任务创建预算与 worker 激活后仍保持设备打开的路径）；未改内核/协议/默认镜像。
- “动态应用”是同一镜像中由管理器创建的存活独立任务（BETA ELF 角色），维护模拟的动态装载身份字段（cookie/TLS 累加/初始化计数=1/未决请求/已提交值），**不是** 7-E 真实动态 ELF/共享库/TLS 装载器执行轨迹；真实动态链接的 QEMU 续行仍需把该角色替换为 7-E 装载夹具。
- 回复丢失/Unknown 为本地协议注入（管理器丢弃 seq5 首结果并通知重试；worker 对 seq6 先只记 EffectPending 返回 Unknown，再按真实设备块回读裁定），不是任务在 effect 与 result 之间真实崩溃后由新 epoch 重放；副作用计数由旧服务 1 + 替代服务独立计数 3 核对，未覆盖整机断电/真实总线迟到写。
- `Ready` 证据：`probe_done=1` 仍在 `on_instance_ready`（探针结束）处输出；`service_ready=1` 仅在 `ServiceReadyGate` 收到探针结束后外部客户端 seq4 新请求完成证据后输出。预算清零仍在 `on_instance_ready`（已有契约修订建议，本片未改）。
- 任务 ID/内存预算未放宽；若 `r4_roles_failed` 或任务容量不足，需要 lead 实跑后按诊断决定是否延后创建其他角色或复用 ALPHA，而不是增大 `MAX_TASKS`。
