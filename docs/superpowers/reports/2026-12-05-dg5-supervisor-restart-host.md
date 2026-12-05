---
id: report-dg5-supervisor-restart-host
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# 7-G/DG-5-4c：监督者状态机与管理器重启接线（host 片）

## 结论与范围

在既有 `service-group` feature 边界内交付可 host 验证的监督者状态机：

- `prima-user::supervision::ManagerSupervisor`：死亡观测（通知/周期心跳）、复用
  DG-5-4a 预算、`DestroyGroup → SpawnManager(新 epoch)` 顺序、组销毁失败的有界
  停止、旧 epoch 失效与成员无残留。
- 管理器创建路径在 feature 下把 epoch 与每个成功端点接入该模型；默认构建不编译
  该模块，既有启动事件逐字节不变。
- host 测试覆盖：单次崩溃重启、就绪前再次崩溃耗尽预算、期限耗尽、组销毁失败、
  spawn 连续失败、周期检查、旧 epoch 拒绝、成员记账。

**未做**：监督 Task 的内核启动接线、段所有权迁移、真实 Store 重启、客户端重连与
任何 QEMU 崩溃注入。**不勾选 7-G。**

## 基线与输入

- 基线：`8168ce4`（本片开始时共享工作树干净）。
- 共享工作树随后被 DG-4 的 `NodeId`/`FileObjectId` 未完成宽化与 DG-3 在途改动
  弄成暂时不可编译（非本片文件）。按 lead 协调，host 验证改用隔离副本：
  `git archive 8168ce4` 解包到 `/tmp/prima-sv-check`，只叠加本片 owned 文件。
  **不声称共享工作树或完整 workspace 通过。**
- overlay 文件（相对仓库根）与 sha256：

| 文件 | sha256 |
|---|---|
| `prima-user/src/lib.rs` | `05c05b70c8e29ae1058a9f8265213a0d3adce7545413faa29ec3d0b97f0e04f6` |
| `prima-user/src/servicemgr.rs` | `39fc629defb3f49ebee1be344f69c230cc677ddbf97e31243e50c6b07f6e5814` |

- 工具链 `nightly-2026-07-30`；以下 Cargo 命令均设 `CARGO_NET_OFFLINE=true`。
- 上位契约：[监督者状态机](../specs/2026-12-05-dg5-supervisor-state-machine.md)、
  [外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md)、
  [受管服务组](../specs/2026-12-04-dg5-service-group.md)、
  [恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)；前序：
  [重启预算](2026-12-04-dg5-restart-budget.md)、[G1-d 管理器接入](2026-12-04-dg5-group-manager.md)。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-user/src/lib.rs` | `supervision` 模块（`cfg(any(test, feature = "service-group"))`）：`ManagerSupervisor`、`SupervisorEvent`、`StopReason`、`DeathSignal`、`Phase`；复用 `prima_runtime::recovery::Supervisor` 预算 |
| `prima-user/src/servicemgr.rs` | feature 下创建 `ManagerSupervisor`；基础服务、tty、场景客户端与 C 探针四处 `create_service` 成功后 `add_member`；无 feature 时零新增代码/变量 |

关键语义：

- **死亡即失效**：`on_manager_death` 先转入 `Destroying`，当前 epoch 的 `accepts`
  立即为假；迟到（旧 epoch）死亡通知返回 `None`。
- **先销毁后发布**：`on_group_destroyed(true)` 清空成员后才返回
  `SpawnManager{epoch, delay_ms}`；销毁失败返回 `Stopped{GroupDestroyFailed}` 并
  保留成员快照。
- **成功点 = 就绪**：`on_manager_spawned` 只发布 epoch，不清零预算；
  `on_manager_ready` 才清零。就绪前反复崩溃会耗尽 5 次预算。
- **spawn 失败有界**：`on_spawn_failed` 继续同一预算，最多再给 4 次 spawn，然后
  `Stopped{RestartsExhausted}`；从不发布绑定。
- **周期检查**：`poll(now)` 在默认 1000 ms 无心跳时合成超时死亡；死亡后心跳与
  轮询均被忽略。

## 新增 host 测试

`prima-user/src/lib.rs` 内 `supervision::tests`（8 项）：

| 测试 | 覆盖 |
|---|---|
| `initial_manager_owns_the_first_epoch_and_accepts_members` | 初始 epoch 1、成员幂等/去零、移除 |
| `a_single_manager_crash_destroys_the_group_then_restarts_the_next_epoch` | 单次崩溃：销毁→清空无残留→新 epoch 2、旧 epoch 失效、就绪 |
| `a_crash_before_the_restarted_manager_is_ready_consumes_the_budget` | 就绪前反复崩溃：5 次重启后第 6 次失败 `RestartsExhausted`，停止后不再重启 |
| `a_restart_streak_that_outlives_the_deadline_stops_with_bounded_failure` | 自定义 100 ms 期限：第 3 次失败 `DeadlineExceeded`，组无残留 |
| `a_failed_group_destruction_keeps_members_and_stops_without_restart` | 销毁失败保留成员快照、`GroupDestroyFailed`、不 spawn |
| `spawn_failures_consume_the_same_budget_without_publishing_bindings` | spawn 连续失败再给 4 次后耗尽，epoch 未发布 |
| `periodic_checks_detect_a_missed_heartbeat_and_ignore_late_ones` | 心跳超时合成死亡；死后心跳/轮询忽略 |
| `stale_epoch_signals_and_handles_are_rejected_after_a_restart` | 重启后旧 epoch 的 accepts/ready/death 全部拒绝 |

## 命令与结果

均在隔离副本 `/tmp/prima-sv-check`（基线 `8168ce4` + 上表 overlay）运行；原始输出
只在 `/tmp/prima-sv-*.log`，不入库。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-user` | PASS：34 passed / 0 failed（26 基线 + 8 新增） | host（隔离） |
| `cargo test -p prima-user --features service-group` | PASS：34 passed / 0 failed | host + feature（隔离） |
| `cargo clippy -p prima-user --features service-group --all-targets -- -D warnings` | PASS（exit 0） | feature 构建（隔离） |
| `cargo fmt --all -- --check` | PASS（exit 0） | 格式（隔离） |
| `cargo build -p prima-user --bin prima-servicemgr --target x86_64-unknown-none` | PASS（feature 关闭可构建） | 构建（隔离） |
| `cargo build -p prima-user --bin prima-servicemgr --target x86_64-unknown-none --features service-group` | PASS | feature 构建（隔离） |

**未运行**：QEMU、完整 workspace、`cargo xtask lint`、真实崩溃注入；由 lead 串行
执行。共享工作树在验证期间不可编译，未用作证据。

**集成后续（lead 实跑，本次未由本人重跑）**：共享树恢复编译后，lead 报告
`cargo check --workspace` 通过、`cargo test -p prima-user` 34 项通过（含本片
`supervision` 8 项）。恢复过程包含两处 lead 跨 crate 集成补丁，不属于本片 owned，
本片未回退、也未修改：
`libos/linux/src/linux.rs:793` 去掉 `as u8`；`prima-user/src/service.rs` 三处
`NodeId::from(staged.start)`（DG-4 `NodeId` 宽化）。

## 失败、反例与限制

1. **共享树暂时不可编译**：验证期间 DG-4/DG-3 的在途改动令 `prima-runtime` 报
   `NodeId`/`FileObjectId` 类型错误。本片未修改这些文件，改用隔离副本；集成时
   需 lead 在其基线就绪后重跑。
2. **无真实监督任务/时钟**：镜像内无第二监督 Task，也没有统一到毫秒的单调时钟；
   死亡检测与重启只由 host 测试驱动，管理器进程内只做创建记账。内核启动接线
   （DG-5-4b-1）与 DG-1 时间域是前置。
3. **段所有权未迁移**：Store 持久段仍由管理器创建并直接移交，重启后段会丢失；
   监督者持有/派生移交属 DG-5-4b-2。
4. **无真实重启注入**：崩溃/重复崩溃/预算耗尽的 QEMU 观察属后续机器片；本报告
   不构成 7-G 的机器见证。
5. **预算成功点细化**：就绪后再次崩溃按 DG-5-4a 重置预算，“稳定→崩溃”循环不受
   次数约束；只有“就绪前反复崩溃”有界。沿用已冻结预算的已知限制。
6. **成员移除未接运行时**：当前管理器无逐个销毁已发布服务的路径（Task 死亡由内核
   组自动离组），`remove_member` 仅有 host 测试；`GroupDestroyFailed` 之外的
   spawn 失败原因也未细分。
7. **默认路径不变是结构性保证**：模块以 `cfg(any(test, feature = "service-group"))`
   排除；feature 关闭的 guest 构建不含其代码，feature 构建的记账调用不触发 syscall
   或事件。未做逐字节镜像比对（boot image 由 lead 生成）。

## 阶段/profile 影响

7-G/DG-5-4c 从“只有预算”推进到“可执行决策状态机 + 创建路径记账”，但仍无监督
Task 启动、段所有权、真实重启或客户端重连；默认镜像、阶段 7 勾选与既有 QEMU 事件
不变，7-G 不勾选。

## 后继关系

- DG-5-4b-1：内核启动建立最小监督 Task 并接线管理器创建/死亡（持有预算与组销毁）。
- DG-5-4b-2：Store 持久段由监督者持有并派生移交。
- DG-5-4c 机器片：QEMU 崩溃/重复崩溃/预算耗尽注入与无双重绑定观察。
- DG-5-4e：Store 重启、请求表重建、客户端水位续发与旧句柄不复活。
