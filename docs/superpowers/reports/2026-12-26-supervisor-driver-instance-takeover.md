---
id: report-supervisor-driver-instance-takeover
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-limits
lifecycle: current
updated: 2026-12-26
---

# 监督者/管理器：驱动任务实例接管、重绑、撤销重叠与预算（宿主片）

## 结论与范围

本片按 [阶段 7 缺口审查](2026-12-26-stage7-gap-review.md) 优先场景 1–5 与
[驱动任务实例监督契约](../specs/2026-12-26-supervisor-driver-instance-supervision.md)
在监督者/管理器侧交付：

- `prima-user::supervision::DriverSupervisor` 纯策略状态机：按完整 Task cookie
  （含 generation）与实例 epoch 识别死亡；死亡或管理器死亡立即阻止旧实例提交/
  接收新请求；设备停止与 DMA 域失效**双确认**后才允许资源复用与新实例绑定；确认
  超时进入 `Isolated` 保留待结算记录，迟到确认仍可结算；同 cookie/旧 epoch 重绑
  拒绝，数值 task id 复用（新代次）不命中新实例，旧资源 epoch token 不命中新绑定；
  撤销在飞跨死亡保留并阻止重绑（显式失败），旧 epoch 请求与迟到完成始终被拒，
  槽位独立使无关域持续进展；重启预算复用 DG-5-4a 默认值（5 次/10 ms 起/10 s，
  **未扩容**），就绪才清零；有界审计 64 条，满后 fail-closed。
- `ManagerSupervisor` 扩展：内置驱动监督状态，`drivers()/drivers_mut()`、
  `accepts_driver_operation(manager_epoch, slot, epoch, cookie)`；管理器死亡立即
  阻塞旧驱动操作但不把组销毁或管理器死亡当作停止/失效确认（不消耗驱动预算）。
- `prima-runtime` `Supervisor::advance_epoch_to(epoch)`：外部（管理器重启）造成
  epoch 前进时同步预算游标，不消耗/不清零连续失败与期限，保持单调与耗尽
  fail-closed。
- `user/services/src/servicemgr.rs`（仅 `feature = "driver-death"`）按已对齐的
  `driver_recovery::takeover` 签名接线：创建 BETA 后绑定 epoch 1；收到 ARMED
  （sender cookie == 旧 cookie）立即判死，takeover 成功且 `proof.reusable()` 时
  按 `reset_confirmed`/`dma_invalidated` 双确认并以管理器自身 cookie 绑定 epoch 2；
  失败走 `poll` 隔离不释放不绑定；BETA 槽 registration/routing 拒绝旧代次并在
  `driver_death_handled` 后放行收尾流程。
- `prima-user/src/lib.rs` 按 driver-death 请求声明
  `#[cfg(any(test, feature = "driver-death"))] pub mod driver_recovery;`。

**未做/未运行**：QEMU（lead 串行）；真实 SMP 跨核并发压力；内核 `iommu.rs` 与
`user/services/src/supervisor.rs` 无代码改动（前者 7-D 已有失效确认门控与 host
测试，后者通过 `ManagerSupervisor::on_manager_death` 自动继承阻碍，由
`SupervisorLoop` host 测试覆盖）；组织级独立复核未做；不勾选 7-D/7-G。

## 基线与输入

- 基线提交：`6a35b06`（开工时工作树干净）。共享工作树在并行推进中混入其他轨道
  未提交改动（`prima-runtime/src/device/quota.rs`、`recovery/client.rs`、
  `user/drivers`、`scripts/*` 等），本片只改 owned 文件：
  - `prima-user/src/lib.rs`（sha256 `221fb778c556254f9c3c3b3f582a78efc25a5b143ac8bc1112703018959aaaa5`，格式化前）
  - `prima-runtime/src/recovery/supervisor.rs`（sha256 `8f49db4ea55a05d238689635d13e0b829a91927af3fd227895e3c2dd90d97c28`）
  - `user/services/src/servicemgr.rs`（sha256 `6cb1e52a47eb16b0dc548b2fbd0f30374842bfc1744ea9ec047f9409899d2004`）
  - 新增 `docs/superpowers/{specs,reports}/2026-12-26-supervisor-driver-instance-*.md`
- 隔离副本：`/tmp/supervisor-takeover` = `git archive 6a35b06` 叠加上述 owned 文件
  + `prima-user/src/driver_recovery.rs`（driver-death owned，sha256
  `ee3846a57398a6b6e5976f80513c8fd74d31c82a955b804dd3cb132f9083fef6`）与
  `prima-user/Cargo.toml`、`user/services/Cargo.toml` 的 driver-death feature 行；
  用于共享树被其他轨道半成品破坏时的宿主验证。
- 设计依据：[DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [监督者状态机](../specs/2026-12-05-dg5-supervisor-state-machine.md)、
  [驱动任务死亡恢复契约](../specs/2026-12-26-driver-task-death-recovery.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `prima-user/src/lib.rs` | supervision 模块 cfg 扩为 `any(test, service-group, service-supervisor, driver-death)`；新增 `DriverSupervisor`/`DriverEvent`/`DriverRefusal`/`DriverOutcome`/`DriverStopReason`/`DriverAudit*` 与 9 项测试（含 `SupervisorLoop` 管理器死亡阻塞+重绑）；`ManagerSupervisor` 新增 `drivers` 字段、`drivers()/drivers_mut()/accepts_driver_operation` 并在 `on_manager_death` 调用 `drivers.on_manager_death`；声明 `pub mod driver_recovery` |
| `prima-runtime/src/recovery/supervisor.rs` | 新增 `Supervisor::advance_epoch_to` 与测试 `external_epoch_advance_keeps_the_budget_and_stays_monotonic` |
| `user/services/src/servicemgr.rs` | `feature="driver-death"` 接线：BETA 绑定 epoch1；ARMED 校验 source cookie→`on_instance_death`→`takeover`→双确认→`bind_instance(epoch2, manager_cookie)`/`on_instance_ready`；失败 `poll` 隔离；BETA 槽注册/转发门控与 `alpha_forwarded` 放行 |

## 命令与结果

原始日志在 `/tmp/st_clippy_*.log` 与 ignored `target/`；以下为必要摘录。

| 命令 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `cargo test -q -p prima-user --lib supervision` | 共享树（早期） | PASS：22 passed（随后扩为 23 passed，含 `--features driver-death`） | host |
| `cargo test -q -p prima-user --lib` | 共享树 | PASS：65 passed / 0 failed | host |
| `cargo test -q -p prima-user --features driver-death --lib` | 共享树 | PASS：65 passed / 0 failed | host |
| `cargo test -q -p prima-runtime --lib recovery::supervisor` | 共享树 | 首次 FAIL（其他轨道未提交 `device/quota.rs`/`recovery/client.rs` 编译错）；隔离副本 PASS 5 passed；其他轨道修复后共享树 PASS 5 passed | host |
| `cargo clippy -q -p prima-user --features driver-death --all-targets -- -D warnings` | 共享树 | 退出 0 | host/静态 |
| `cargo clippy -q -p prima-services --features driver-death --bin prima-servicemgr --bin prima-supervisor -- -D warnings` | 共享树 | 退出 0 | host/静态 |
| `cargo clippy -q -p prima-services --features service-group --bin prima-servicemgr -- -D warnings` | 共享树 | 退出 0 | host/静态 |
| `cargo clippy -q -p prima-services --features service-supervisor --bin prima-supervisor --bin prima-servicemgr -- -D warnings` | 共享树 | 退出 0 | host/静态 |
| `cargo clippy -q -p prima-runtime --lib -- -D warnings` | 隔离副本 | 退出 0 | host/静态 |
| `cargo check -q -p prima-services --bin prima-servicemgr`（默认/service-group/service-supervisor/driver-death） | 共享树 | 全部退出 0 | host/静态 |
| `rustfmt --check --edition 2024 prima-user/src/lib.rs user/services/src/servicemgr.rs prima-runtime/src/recovery/supervisor.rs` | 共享树 | 退出 0 | 格式 |
| `cargo run -q -p xtask --features driver-death -- test-driver-death` | **未运行**（QEMU 由 lead 串行） | — | QEMU |

## QEMU 命令与断言建议（交 lead 串行）

- 主命令：`cargo run -q -p xtask --features driver-death -- test-driver-death`
  （xtask 现期待两轮 `DRVDEATH|` 稳定行严格为
  `probe=1, bind=1, armed=1, died=1, rebind=1, reset=1, read=1, late=1, done=1`
  且退出码 `SUCCESS_EXIT_CODE`）。
- 断言建议：
  1. 两轮 `DRVDEATH|` 行顺序与内容一致（现有 xtask 逻辑）；管理器的
     `driver_death_handled` 放行后应正常 FINISH，不超时。
  2. `DRVDEATHDIAG|` 中 `old_cookie != new_cookie`（旧代次不命中新实例）与
     `retries` 有界；DID 槽位在失效确认后可复用，**不**断言 `old_did != new_did`。
  3. 新实例判据：`proof.reusable()`（`reset_confirmed && dma_invalidated`）与
     `late=1`（旧代次完成被拒）、`read=1`（新实例已知块读回）。
  4. 回归：`cargo run -q -p xtask -- test-async` 与默认
     `cargo run -q -p xtask -- build` 事件的冻结基线应不变（本片无 `driver-death`
     时所有新分支不编译）。
- 可选增强（未实现）：在同一镜像加第二设备域探针，于接管期间验证无关域持续完成
  请求；或在 ARMED 前由测试控制面注入撤销，验证 `RevocationPending` 显式失败。

## 失败、反例与限制

1. **共享树并发编译失败**：首次 `cargo test -p prima-runtime` 因其他轨道未提交的
   `prima-runtime/src/device/quota.rs`（`<` 解析）与 `recovery/client.rs`（未使用
   导入成错误）失败；未改其文件，改用 `/tmp/supervisor-takeover` 隔离副本获得
   host 证据；随后其修复后共享树复跑通过。另有 `driver_recovery.rs:322` const fn
   与 `user/drivers/src/block.rs:357` 编译错由 driver-death 修复后本片
   `--features driver-death` 才通过。
2. **未运行 QEMU**：管理器接线只经 `cargo check`/`clippy`，`test-driver-death`
   的真实 QEMU 证据待 lead；不得把本报告计作 7-G 机器见证。
3. **BETA 探针早期失败会挂起**：仅当收到 ARMED 后才置 `driver_death_handled` 并
   走 takeover；若 BETA 在 `open_bound`/`arm_read` 失败后自毁而未发 ARMED，管理器
   不会结束常规等待（由 xtask 超时暴露），无自动降级收尾。
4. **线性化假设**：host 状态机把并发操作线性化，未证明真实 SMP 跨核时序；跨核
   撤销/重绑重叠以显式拒绝/`Unknown` 收束，未用多 CPU 压测取证。
5. **路由范围**：`driver-death` 下 BETA 名字不再转发到设备路径；接管后的新实例
   是管理器自身（`takeover` 直接驱动设备），客户端经名字路由到新设备实例的完整
   恢复不在本片。
6. **审计容量满**：拒绝与转移在满 64 条后 fail-closed（`AuditFull`），不静默
   丢弃；正常 5 次预算完整循环约 36–37 条，有余量。
7. **未改 `iommu.rs`**：内核 `release_task`/`invalidate_context`/`invalidate_iotlb`
   与失败保留所有权已有 7-D host 测试；本片仅依赖 `Device::open_bound` 返回
   `Again` 作为失效未确认信号。

## 阶段/profile 影响

本片为 7-D/7-G 与 DG-5 的监督/管理器层补充 host 证据；不改变阶段 7 九轨退出条件
或 profile；不勾选 7-D/7-G；组织级独立复核未做。重审触发：驱动所有权、恢复协议、
预算、审计容量或白名单改变时需重跑驱动死亡与监督者矩阵。

## 后继关系

补强 [阶段 7 缺口审查](2026-12-26-stage7-gap-review.md) 优先场景 1、4、5 的监督
决策侧；与 [驱动任务死亡恢复报告](2026-12-26-driver-task-death-recovery.md) 配对；
上位契约 [驱动任务实例监督](../specs/2026-12-26-supervisor-driver-instance-supervision.md)。
