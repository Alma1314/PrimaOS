---
id: report-stage7-contract-alignment-20261227
kind: report
authority: scoped-contract-alignment-assessment
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# 阶段 7 三处验收含义差异裁定与契约对齐建议（R9 / 7-G）

## 结论与范围

本报告回答[九轨缺口审查](2026-12-26-stage7-gap-review.md)「先裁定三处影响验收含义的差异」：

1. **Ready 语义**：当前 `on_instance_ready` 只证明接管探针在单次在途读场景完成读回、关闭设备并
   回收旧段，**不证明服务可用**；调用后进程立即经 QEMU 调试端口退出，无外部客户端在 Ready 后
   发起并完成新请求。不得据此认定服务恢复，也不得据此认定连续失败/预算清零的时机正确。
2. **DMA 失效确认层**：用户态没有分别查询上下文失效与 IOTLB 失效的接口。`DmaInvalidationEvidence`
   的 `old_instance_dead` 与 `binding_released` 是管理器依据已完成的流程（先等待旧 cookie 消失、
   再收到通过身份校验的 worker 的 Prepared）填入的真值，`context_flushed()`/`iotlb_flushed()`
   读取同一个合取；`pending_observed` 仅是 worker 在 `Error::Again` 重试期间观察到的诊断位。
   内核 `release_task` 在两条失效**都**成功前不清除 BDF 绑定，因此重绑成功在代码路径上是两失效
   齐备的必要证据；但未分别延迟其中一项做 QEMU 故障注入验证。
3. **中断后结算责任**：`GuardSettlement` 只在**管理器同一进程内**保存注销/销毁/drop 进度，
   且 `reclaim` 只由管理器在接收到全部校验通过的 Done 后调用一次；失败时仅由管理器本地的
   `guards` 保留剩余 cap 并可显式重入。管理器死亡后没有任何存活主体能重新找到这些槽：新管理器
   没有旧 `GuardSettlement` 或旧 cap 句柄，隔离 worker 没有 `SegDestroy` 权限；隔离资源仍占用
   segment/DMA/内存，不能记作已释放。现有 host 测试仅覆盖“调用方显式再次调用 `reclaim`”。

**结论边界**：本报告是 harness 内的只读文档/代码核对，**不是组织级独立复核**；不勾选任何
子轨或阶段 7；不修改契约正文、实现、阶段跟踪表、索引或生成目录。契约修订由 lead 落盘；
下文给出精确补丁建议。未运行 `cargo`、QEMU、`xtask`、`lake`、`docs.py build/check` 或
`git commit`；所有通过/失败结论均为引用既有报告或静态核对。

**基线与工作树**：以 `HEAD = 205877d` 为准，本文所有行号均以 `git show 205877d:<path>`
核对。写作期间共享工作树出现其他成员未提交改动（`prima-user/src/{driver_recovery,lib}.rs`、
`prima-runtime/src/device/quota.rs`、`user/drivers/src/block.rs`、`user/services/src/servicemgr.rs`、
`scripts/{ci,test_ci,bench_stats,smp_curve_variants,test_bench_stats,test_smp_curve_variants}.py`、
未跟踪 `prima-runtime/tests/dg3_capacity_reconciliation.rs`、报告
`2026-12-27-stage7-r8-candidate-execution.md` 与本报告），**不纳入**本文证据；这些改动不属于
`205877d`，其正确性待提交后重核。

## 一、Ready：探针结束还是服务可用

### 当前实现事实（`205877d`）

- 独立 worker 在激活后读回块 1/0/1/0，调用 `Device::close_after_takeover`
  （`user/drivers/src/block.rs:701-713`：复位、释放五个新 DMA 页、解映射 MMIO、销毁窗口、注销并
  drop 5 个隔离 guard 副本），随后以 `done_payload(activated, read_ok, closed, verdict, did, qgen)`
  上报并 `idle`（`prima-user/src/driver_recovery.rs:1442-1464`）。
- 管理器 `AwaitingDone` 分支校验 `done`（activated/reset_confirmed/read_ok/late_ok/closed/
  did/gate/qgen/五个新页非零互异且不重叠），再调用 `guards.reclaim(runtime)`；仅当
  `reclaimed && supervisor.on_instance_ready(DRIVER_DEATH_SLOT, 2, worker_cookie, now)` 才输出
  `DRVDEATH|done=1`（`user/services/src/servicemgr.rs:841-879`）。随后无条件写 QEMU 调试端口
  `0xf4`：成功 16、失败 17（`:894-898`；`xtask/src/qemu.rs:13` `SUCCESS_EXIT_CODE=33=16<<1|1`），
  即进程/QEMU 立即结束。
- BETA 探针在握手前自毁，未注册服务名；`driver-death` 下 BETA 槽禁止注册与请求转发
  （`user/services/src/servicemgr.rs:3160-3195` 的 `driver_death_beta`/slot 检查）。恢复后的
  worker 不注册端点、不进入请求路由。设备在 Ready 调用时已关闭。
- `DriverSupervisor::on_instance_ready` 的文档字符串写“新实例完成就绪（可服务）：视为成功启动，
  清零连续失败与期限”；实现除校验 `Running` 与精确 `(epoch, cookie)`、写入 `Ready` 审计外，
  只调用 `entry.budget.on_success(epoch)`（`prima-user/src/lib.rs:1255-1283`）。启动时 BETA
  刚绑定即被调用一次 `on_instance_ready`（`user/services/src/servicemgr.rs:2918-2925`），说明
  当前调用点语义也混有“已完成绑定/探测”的含义。

### 裁定

- **Ready 当前只证明探针结束（接管、读回、关闭、五段清账成功），不证明服务可用。** 设备已关闭，
  worker 空闲，端点未注册，进程立即退出；没有“Ready 后外部客户端发起并通过替代服务完成新请求”
  的观察。
- 因此当前 `done=1`/退出 0 不能推出：
  1. 客户端请求可被新实例处理；
  2. 服务在 Ready 时仍存在；
  3. 连续失败计数应在此时清零（`on_success` 提前于可用性）。

### 若 Ready 要表示服务可用，所需外部证据

1. 明确新实例/服务的版本身份 `(manager_epoch, driver instance epoch=2, worker cookie)` 与对外
   名称/路由绑定；端点注册或服务转发必须指向该完整身份，而不是管理器自身或旧 BETA。
2. Ready 之后由**外部客户端**（非 worker 自读；独立 task cookie）提交一个或一组请求并收到
   对应回复；读回与至少一个有副作用/可校验写入分别记录。
3. 记录请求的稳定身份（`client_cookie`/`seq` 或 DG-5 请求身份）、执行尝试次数、服务返回值、
   审计序号，证明请求由 epoch 2 实例处理且副作用恰一次。
4. 对照负例：旧 cookie、旧 epoch、旧资源 token 在 Ready 后被拒绝；管理器/监督者账本中
   `route_request`/`complete_request` 对 epoch 2 完整身份接受、对旧身份拒绝。
5. 预算清零证据：`on_instance_ready`（或替代的 `on_service_ready`）应发生在服务可用之后，
   或契约明确把 Ready 降级为“探针完成”并另设服务就绪事件；在后者落地前不得把 `done=1`
   记作“重启预算应在此时重置”的证据。

### 契约差异与修订建议（spec 由 lead 更新）

- [`2026-12-26-driver-task-death-recovery.md`](../specs/2026-12-26-driver-task-death-recovery.md)
  第 116–128 行（“接管 helper”“稳定见证”）仍描述管理器直接调用 `takeover(...)`、`done=1`
  见证与“关闭设备”；未定义 Ready 语义。第 78–81 行仍称“QEMU 场景中接管方为管理器自身……
  管理器以 epoch 2 + 自身 cookie 绑定”，与独立 worker 实现冲突。
- [`2026-12-26-supervisor-driver-instance-supervision.md`](../specs/2026-12-26-supervisor-driver-instance-supervision.md)
  第 57–60 行把“成功点收紧为 `on_instance_ready`（绑定本身不清零）”，但未说明
  `driver-death` 探针路径的 Ready 不代表服务可用；第 92–108 行仍写管理器调用
  `takeover(...)` 并以管理器自身 cookie 绑定。
- **建议补丁（driver-task-death-recovery.md）**：在“完成点与复用门控”末尾新增：
  > **Ready 定义**：本契约中的 `DRVDEATH|done=1` / `on_instance_ready` 仅表示单次探针的
  > 接管、读回、关闭与旧段结算全部成功；设备此时已关闭、端点未注册、进程随后退出，
  > **不表示服务可用**。外部客户端在 Ready 后经新实例完成请求的证据、以及据此重置连续失败
  > 计数的条件，属 7-G 服务可用性验收，不在本探针见证范围内。
- **建议补丁（supervisor-driver-instance-supervision.md）**：把“成功点收紧为
  `on_instance_ready`”改为区分“探针完成（`on_instance_ready`，当前实现）”；服务可用需外部
  请求证据并另设就绪事件或延后清零；并在第 92–108 行改写为独立 worker 接线（见第二节补丁）。
- 证据限制：现有 `test-driver-death` 两轮（报告
  [`2026-12-26-driver-task-death-recovery.md`](2026-12-26-driver-task-death-recovery.md)
  「01dcd06 接管、读回与五段结算复核」）只证明探针路径；报告本身也写明“管理器调用 Ready 后
  退出探针，不能推断后续服务能力”。

## 二、DMA 失效确认层：证据依据与失败路径

### 现有类型与取值依据（`205877d`）

- `DmaInvalidationEvidence { old_instance_dead, binding_released, pending_observed }`
  （`prima-user/src/driver_recovery.rs:274-288`）；`context_flushed()` 与 `iotlb_flushed()` 都返回
  `old_instance_dead && binding_released`。模块注释（`:265-272`）明确：用户态没有分别查询两项
  失效结果的 syscall，两者来自同一观测“旧任务已死且 `dev_iommu_bind` 成功返回（旧绑定已释放）”。
- 管理器在收到 worker `Prepared` 载荷后构造该结构：`old_instance_dead: true`、
  `binding_released: true` 为**字面量**，`pending_observed` 取载荷位 `pending_seen`
  （`user/services/src/servicemgr.rs:663-667`）。载荷解码 `decode_prepared` 含
  `(readback, domain_id, retries, pending_observed)`（`prima-user/src/driver_recovery.rs:464-489`），
  worker 填入 `pending_seen`/`retries`/实际停止读回与新 DID（`:1298-1356`）。
- 字面量为真的流程前提：
  1. 管理器在 ARMED 消息来源 cookie 等于旧 BETA cookie 时先 `begin_takeover`，再
     `wait_old_dead` 直到旧完整 cookie 不再存活（`user/services/src/servicemgr.rs:1405-1436`）；
     `old_instance_gone` 只接受 `NotFound` 或同槽不同非零代次，其他错误/同 cookie 视为未死
     （`prima-user/src/driver_recovery.rs:874-882`）。失败即 `old_alive`，不创建 worker。
  2. worker 必须由管理器创建且新 cookie 同时区别于旧实例与管理器（`:1447-1476`），管理器再校验
     ARMED 的旧页物理地址与 guard cap 完整性、`reserve` 一个 DID 槽，然后下发启动与旧页地址。
  3. worker 只在 `Device::open_bound_quiesced` 返回 `Ok` 后才发送 Prepared
     （`prima-user/src/driver_recovery.rs:1298-1356`）；`open_bound_quiesced` 先 `prepare`：
     `dev_iommu_bind` 成功后才映射 MMIO 并写 `device_status=0`/读回（`user/drivers/src/block.rs:122-187`）。
     失败返回 `Error::Again` 时 worker 记录 `pending_seen=true` 并重试（上限 10,000），其他错误
     发送 `prepare_failed`。
  4. 管理器验证 Prepared 的发送者 `source_cookie == worker_cookie`，且先收到 guard 报告与 pins
     全部一致（`:573-656`），之后才调用 `confirm_takeover`。

### 沿内核释放路径核对成功前提（`205877d`）

- 任务销毁（自毁/外部销毁）走 `release_device_state → iommu::release_task`
  （`arch/x86_64/kernel/src/bootstrap.rs:9264-9272`；调用点 `:8995`、`:9096`、`:9281`）。
- `release_task`（`arch/x86_64/kernel/src/iommu.rs:494-532`）：
  1. 找到该 task 的域，否则 `Ok(false)`（无失效确认）；若已存在该 task 的 BDF 绑定但
     `enabled==false`，先等待全局命令完成再置 `enabled=true`（`:498-510`）。
  2. 清该 task 绑定的上下文表项（写 0）（`:512-517`）。
  3. `if self.enabled { invalidate_context(self)?; invalidate_iotlb(self)?; }`（`:518-521`）。
  4. 两步都 `Ok` 后才清 BDF 绑定槽（`:522-526`）并销毁域页表（`:528-530`）；
     任一步返回 `Err` 则提前返回，**绑定与域保留**。
- 失效确认的内核判据：`invalidate` 等待忙位清除、写命令后再次等忙位清除，再
  `check_global_flush(status, shift)` 要求对应编码 `01`；否则 `MappingFailed`
  （`iommu.rs:371-405`）。`invalidate_context` 检查 CCMD 位 59，`invalidate_iotlb` 检查 IOTLB
  位 57（并带 CAP.DRD/DWD drains）；`state.enabled` 为假时 `invalidate_iotlb` 直接 `Ok`
  （由 `release_task` 的 `if self.enabled` 避免在未启用时误判）。
- 失败后果：`release_device_state` 把任何 `IommuError` 映射为 `TaskError::CapacityExceeded`
  并提前返回（`bootstrap.rs:9265`），因此不执行 `dma.remove_task`/`quarantine_task` 与
  `mmio.remove_task`（`:9266-9270`）；`task_destroy_self` 返回错误（`syscall.rs:3961-3975`
  映射 `CapacityExceeded → EINVAL`），旧任务仍在（BETA `destroy_self` 只输出
  `destroy_failed` 并空转，`driver_recovery.rs:1177-1183`），随后管理器 `wait_old_dead` 超时
  输出 `old_alive`，不会生成 permit/bound/reclaim。
- 新绑定：旧绑定未释放时 `bind` 在 BDF 检查直接返回 `AlreadyBound`（`iommu.rs:449-455`），
  syscall 映射为 `Errno::Again`（`arch/x86_64/kernel/src/syscall.rs:1173`），用户态得到
  `Error::Again`；DID 槽只在失效确认后销毁并取消占用（`ensure_domain` 注释与实现
  `iommu.rs:418-436`），与“DID 不同不是身份判据”一致。

### 分别延迟上下文失效或 IOTLB 失效

- 内核代码路径保证：任一项失败/超时 → `release_task` 返回 `Err` → 绑定保留 →
  `dev_iommu_bind` 返回 `Again` → `open_bound_quiesced` 重试或失败；管理器收不到合格 Prepared，
  不调用 `confirm_takeover`，不产生 `Bind` 许可，不 `bind_instance`，不发送 ACTIVATE，不调用
  `guards.reclaim`。因此**在代码路径上**单独延迟任一项不能完成接管。
- 未验证之处：当前没有内核故障注入入口可分别卡住 CCMD 或 IOTLB；host 测试仅构造
  `DmaInvalidationEvidence`（`binding_released=false`）验证门控拒绝
  （`driver_recovery.rs:1940-1960`、`prima-user/src/lib.rs:2520` 等），未在 QEMU 中分别延迟两项。
  需登记为缺夹具/缺证据，而不是已通过。

### 无提前 permit / bound / 回收的核对

- 时序（`205877d`）：worker 阶段 1 可先 `dev_iommu_bind` 到自己的域（旧绑定释放之后、监督许可
  之前）、登记旧页隔离诱饵、写停止并读回，但不协商特性、不分配 DMA 页、不编队列、不发请求
  （`block.rs:122-187`、`:345-355`；`driver_recovery.rs:1221-1226`）。随后管理器只在
  `stop_readback==0` 且 `flush` 为真时 `confirm_takeover` 才得到 `Bind{epoch:2}`，之后才
  `bind_authorized_instance` + `supervisor.bind_instance`（输出 `DRVTAKEOVER|bound=1`）并发送
  ACTIVATE（`servicemgr.rs:657-759`）；worker 仅收到 epoch 2 的 ACTIVATE 后 `activate_with_guards`
  （`driver_recovery.rs:1361-1386`）。`guards.reclaim` 在 Done 校验通过之后（`servicemgr.rs:853-875`）。
- 结论：监督层 permit、`bind_instance`、设备激活和新页分配、旧段回收均在失效证据到达之后；
  唯一发生在许可前的是 worker 自身对新域的 BDF 绑定/停止读回与隔离诱饵登记（旧域已释放且未
  激活设备）。该区别应写入契约，避免把“重绑（kernel bind）”与“监督绑定/设备激活”混为同义。

### 契约差异与修订建议

- 契约（driver-task-death-recovery.md 第 57–62 行）只写“只有上下文表项清空且 CCMD/IOTLB 全局
  失效分别回报完成后才释放 BDF 绑定……‘旧绑定可以重新绑定’是映射失效已确认的必要证据”，
  未定义三字段证据类型与其推断性质，也未写失败时旧任务仍存活/销毁返回错误、DMA 登记与 MMIO
  不清理。
- 契约第 63–66 行“设备停止确认”只引用 `dma::stop` 与 `Device::reset_confirmed()`；实现以
  `stop_confirm`（`block.rs:18-29`，同序列并带回真实读回字节）和 `stop_readback()`（`:463-465`）
  取得阶段 1 读回，并在 Done 校验中使用。
- 契约第 67–70 行 `ReuseGate` 未描述 `confirm_from_evidence`/`new_instance_identity`/
  `bind_authorized_instance` 与“管理器自身 cookie 不得作为新实例”。
- **建议补丁（driver-task-death-recovery.md「完成点与复用门控」）**：
  > 用户态 `DmaInvalidationEvidence { old_instance_dead, binding_released, pending_observed }`
  > 的 `context_flushed()`/`iotlb_flushed()` 均等于 `old_instance_dead && binding_released`：
  > 这是对“旧任务已消失且新任务同 BDF `dev_iommu_bind` 成功”的合取观测，依赖内核
  > `release_task` 仅在 CCMD 与 IOTLB 失效分别回报完成后清除绑定。用户态无法分别读取两项
  > 结果；`pending_observed` 只记录重试期间是否出现过 `Error::Again`，不得作为成功前提或
  > 单独失败判据。分别延迟 CCMD 或 IOTLB 的故障注入须留待可用夹具后验收；在此之前不得把
  > 单次 `binding_released` 观测写作两项硬件失效分别被读取的证据。
  >
  > 失效失败时 `release_device_state` 返回错误、旧任务保持存活、DMA 登记与 MMIO 不移除；
  > 管理器不得生成终止/许可，且必须保持旧资源隔离。
  >
  > 阶段 1 的 `dev_iommu_bind`/停止读回发生在监督许可之前，但不进行特性协商、DMA 页分配、
  > 队列编程或设备请求；监督 `bind_instance`、ACTIVATE 与设备激活只在双确认与许可后发生。
- 在 supervisor-driver-instance-supervision.md「管理器与监督者接线」（第 92–108 行）把
  `takeover(...)`/管理器自身绑定替换为独立 worker 流程，并注明 `begin_takeover` 先于等待死亡、
  `confirm_takeover` 才投递双确认、`fail_takeover` 在 Quiescing 进入 `Isolated`、在
  `AwaitingBind` 进入 `Stopped`（`lib.rs:1196-1219`）、管理器超时对 AwaitingDone 调用
  `on_instance_death(2, worker_cookie)` 后 `fail_takeover`（`servicemgr.rs:1323-1357`）。

## 三、中断后结算责任与隔离资源归属

### 当前实现（`205877d`）

- **进度保存**：`GuardSettlement { caps: [Option<Capability>; 5], phase: Collecting|Registered|
  Releasing, destroyed: [bool; 5] }`（`driver_recovery.rs:807-811`）。cap 迁移用受限权限
  `guard_rights = Derive|SegMapR|SegMapW|SegDestroy`（`:1129`，对应
  `kernel/src/rights.rs` 位序 0/1/2/4）由旧探针派生并发送给管理器；管理器将 5 个 cap 装入
  `GuardSettlement`（`servicemgr.rs:1389-1403`），并用 `reserve` 以 caps[0] 注册一个管理器域
  占用 DID 槽（`:1493-1499`）；worker 仅得到 `RW_DERIVE = Derive|SegMapR|SegMapW`（`:307`、`:1513`）
  用于隔离页登记，无 `SegDestroy`。
- **成功回收链**：仅当 Done 校验 `done && guards.reclaim(runtime).is_ok()`（`servicemgr.rs:841-875`）
  才输出 `reclaimed=5` 与 `done=1`。`reclaim`（`driver_recovery.rs:851-871`）先对 Registered
  执行 caps[0] `dev_dma_unregister`，进入 Releasing；随后逐槽：未销毁则 `memseg_destroy(cap)?`
  并置 `destroyed=true`，然后 `cap_drop(cap)?` 并清槽。中途失败保留后续槽与当前槽（若销毁已
  成功仅补 drop），重入不会重复销毁。
- **中断点与责任主体**：
  - 注销失败（Manager 的 caps[0] 注册）：`phase` 仍为 `Registered`，下次重入重试注销。
  - 销毁失败：该槽保留，`destroyed` 为假，下次重试销毁；若因 worker 隔离 guard 登记仍存在，
    内核 `memseg_destroy` 因 `dma.any_for_segment` 返回 `StillMapped`（`bootstrap.rs:10917-10930`）。
  - 销毁成功、drop 失败：槽保留且 `destroyed=true`，下次只补 drop。
  - 11 个故障位（1 注销 + 5 销毁 + 5 drop）仅由 host 测试逐点注入并**显式再次调用** `reclaim`
    验证（`driver_recovery.rs:1860-1880`；报告 79 项通过）。
- **谁能重新找到剩余槽**：只有持有该 `GuardSettlement` 局部变量的管理器主循环
  （`servicemgr.rs:1271`、`:870`）。生产路径没有失败后重试：`reclaimed=false` → `not_done` →
  `on_instance_death(2, worker_cookie)` + `fail_takeover`，`state=None`，随后写失败退出码 17
  （`:874-898`）。没有持久化进度、没有跨任务句柄移交、内核也没有按旧实例枚举/查询残留
  DMA 登记或 Segment 的 syscall。
- **隔离态**：worker 在收到 ABORT、激活失败或激活前失联时 `core::mem::forget(device)`
  （`driver_recovery.rs:1366-1368`、`:1378-1380`、`:1466-1467`），保持其域绑定、MMIO 映射、
  隔离诱饵登记与 cap 存活；管理器失败走 `fail_takeover` 保留 `Quiescing/Isolated` 记录与
  `GuardSettlement`（`lib.rs:1196-1219`），不回收、不确认、不绑定。`pending_settlement(slot)`
  仅在 `DriverSupervisor` 内存中返回退场 epoch（`lib.rs:806-813`）。
- **管理器死亡**：`ManagerSupervisor::on_manager_death` 调用
  `DriverSupervisor::on_manager_death`（`lib.rs:258`、`:1059-1093`），阻止旧驱动操作、置
  Quiescing、推进 `next_epoch`，但不把组销毁或管理器死亡当作停止/失效确认；host 测试验证
  新管理者在双确认后可重绑（`lib.rs:2368`、`:2452`）。但新的管理器实例没有旧 `GuardSettlement`
  caps，也没有旧 `pending_settlement`；旧管理器任务若真正死亡，其持有的 guard caps 会被
  `drop_task_capabilities` 退休（`bootstrap.rs:9373`），只有在无任何映射、无 DMA 登记、
  无 live cap 时 `orphan_segment_slot`/`reclaim_orphaned_segments` 才会回收 Segment
  （`:10864-10914`）。隔离 worker 仍持有自己的 guard caps 与 DMA 诱饵登记，因此这些旧页不会
  被孤儿回收；且 worker 无 `SegDestroy`，无法主动销毁；当前没有用户态主体能查询其占用或完成
  后续处置。内核的 `DmaRegistrations::quarantine_task`（`u32::MAX` 接管，`:4345-4354`）只在
  `release_task` 成功返回 `false`（未启用翻译）时触发，失效失败或管理器死亡不触发。

### 裁定

- **销毁权**在管理器（guard caps 含 `SegDestroy`）；**隔离登记与设备窗口**在 worker（无销毁权）；
  **进度状态**仅在管理器本地内存。
- 一旦管理器死亡或重入前退出，**没有任何存活主体能重新找到并续做剩余槽**；内核孤儿回收被
  worker 的 DMA 登记与 cap 阻挡。隔离资源应记为“占用/待结算”，不得记为已释放；当前不存在
  可查询终态或自动处置路径（确定性清理只能来自整机重启或让 worker 任务死亡后由内核孤儿回收
  接管，后者无已实现流程）。
- 成功路径（单次 Done + 完整 reclaim）已有两轮 QEMU 证据；**失败续做和管理器死亡接手没有同一
  路径自动续做证据**，只有 host 显式重入与状态机 host 测试。

### 契约差异与修订建议

- 契约仅写“确认超时进入 `Isolated` 保留资源与待结算记录，由调用方有界审计”（两契约各自
  末尾），未定义：谁可重新找到槽、销毁权归属、管理器死亡后的接手者、隔离资源的占用口径、
  可查询终态、后续处置条件与超时上限。
- **建议补丁（两份契约新增“隔离资源与结算责任”节）**：
  > - 五个旧 DMA Segment 的派生能力由旧驱动任务移交给管理器；仅管理器持有 `SegDestroy`，
  >   隔离 worker 只持 `Derive | SegMapR | SegMapW` 用于双向隔离登记。管理器以
  >   `GuardSettlement` 记录 `(unregister, destroy[5], drop[5])` 进度；仅状态机在 Done 校验
  >   全部通过后才执行，部分失败保留进度且重入不得重复已成功步骤。
  > - 隔离期间资源属于“占用/待结算”，不得计为已释放。必须登记其归属（管理器 cap 记录 +
  >   worker 隔离登记/窗口）、占用的 Segment/DMA/内存资源、可查询终态（待定义查询接口或
  >   持久化记录）与后续处置条件（重入、管理器死亡移交或整机重启）。
  > - 当前实现中进度仅保存在管理器本地内存；管理器死亡不会把 `GuardSettlement` 或旧 cap
  >   移交给新管理器，也不触发自动续做；新管理器不得假定旧资源已释放。解决该缺口（持久化
  >   结算记录/由监督者或 Store 持有 cap/内核按实例 epoch 查询与回收）落地前，不得宣称
  >   管理器死亡后隔离资源可结算或可查询。
  > - Ready/成功见证必须要求 `reclaim` 完全成功；失败路径不得输出成功，须保留可追账状态并
  >   在有界时间内以明确失败结束（当前探针退出码 17）。

## 四、对九轨判据与 R9 的影响（不勾选）

- 7-D/7-F/7-G 的关闭判据仍缺：Ready 后外部客户端请求、分别延迟 CCMD/IOTLB 的 QEMU 注入、
  管理器死亡/部分回收失败的结算续做与隔离终态。当前证据只支持“单次在途读、一次换代、成功
  清理”的成功路径。
- G7 映射须把三处差异写入假设/未覆盖项：`Formal.DmaQuiesce` 的 `complete/release` 不细化到
  `DmaInvalidationEvidence`/内核 CCMD/IOTLB 路径；`Formal.Supervisor` 不建模管理器本地结算
  进度与隔离资源归属；`DriverSupervisor` 无 Lean 模型。机器检查通过不能替代上述契约对齐。
- 组织级独立复核仍未进行；本文不勾选任何子轨或阶段 7。

## 待回填与依赖

- 工作树中未提交的接管/结算改动（`prima-user/src/driver_recovery.rs`、`lib.rs` 正在新增
  `FlushOutcome`/`SettlementLedger` 等）不属于 `205877d`，待 takeover-recovery 提交后须重核
  本报告三项裁定与行号，尤其是 `DmaInvalidationEvidence` 的替代类型与 `GuardSettlement` 的
  终态/重试策略。写作期间新出现的工作树报告
  `2026-12-27-stage7-r3-r4-r6-takeover.md` 自述 R3 host 片已改 `FlushOutcome`/`SettlementLedger`/
  `WorkerDecision`（R3）与 R4 host 协议/状态片 `DynamicApp`/`RecoveryService`/`ServiceReadyGate`
  （把 `on_instance_ready` 标为 `ProbeEnd`、`ServiceReady` 需外部非 worker 请求经当前服务 epoch
  完成；host 91 passed，未跑 QEMU，R6 待追加）；该报告与改动均未提交，本文不将其视为已提交
  证据；其自述的“真实内核仍只提供绑定释放单一用户态观测、host 分别注入不代表硬件分别读取”与
  第二节裁定一致，`ServiceReadyGate` 与本报告第一节 Ready 裁定一致。
- 其他成员报告未落地或未入索引时，由对应提交后回填：R5（capacity-auth）、R6/R4 续行（若未
  随提交落地）、R7/B/C/D 矩阵运行（smp-measure）、R8 新报告
  `2026-12-27-stage7-r8-candidate-execution.md` 尚待 `docs/superpowers/reports/README.md` 与
  catalog 由 lead 登记。本报告不编造其结果。

## 命令、失败与证据限制

| 命令/输入（只读） | 结果 | 证据范围 |
|---|---|---|
| `git rev-parse HEAD`、`git status --short`、`git log --oneline` | `HEAD=205877d`；写作期间出现其他成员未提交改动（见基线） | 版本与工作树状态 |
| `git show 205877d:<path>` + `grep/sed` | 核对 `driver_recovery.rs`、`servicemgr.rs`、`lib.rs`、`block.rs`、`iommu.rs`、`bootstrap.rs`、`syscall.rs`、`xtask/qemu.rs`、两份契约与相关报告行号 | 静态代码/契约核对 |
| 运行 `cargo`/QEMU/`xtask`/`lake`/`docs.py build/check` | **未运行** | 无新机器证据；所有通过数均引用既有报告 |

**限制**：只读核对；未进行硬件/内核故障注入；未验证未提交工作树改动；文中行号以
`205877d` 为准，后续提交可能偏移。两份契约的正文修订由 lead 执行，本文只提供建议补丁。

## 阶段/profile 影响

不修改阶段 7 九轨退出条件、勾选、白名单、profile、预算、任何代码/契约/索引或生成文件；
不改变 `docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、
`docs/catalog.json` 或 `docs/architecture/catalog.md`。本报告仅作为 R9 契约对齐输入。

## 后继关系

补充[九轨缺口审查](2026-12-26-stage7-gap-review.md)「先裁定三处影响验收含义的差异」与
「本轮接管改动的复审边界」，并作为
[G7 形式化映射与 G8 独立评审索引](2026-12-26-stage7-g7-g8-mapping-review.md) 的契约对齐输入。
沿用 `205877d` 已提交实现、[驱动任务死亡恢复契约](../specs/2026-12-26-driver-task-death-recovery.md)、
[驱动实例监督契约](../specs/2026-12-26-supervisor-driver-instance-supervision.md) 与
[驱动死亡报告](2026-12-26-driver-task-death-recovery.md)。重审触发：独立 worker/Ready/双确认/
结算实现或契约变化，`GuardSettlement` 续做或管理器死亡移交落地，CCMD/IOTLB 故障注入夹具
可用，或出现未确认停止即复用、隔离资源被提前释放/二次销毁、旧权限复活等反例。
