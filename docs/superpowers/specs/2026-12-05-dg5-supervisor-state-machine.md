---
id: design-dg5-supervisor-state-machine
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-18
---

# DG-5-4c：监督者状态机与管理器重启顺序（host 片）

## 问题与范围

[外部监督与重启契约](2026-12-04-dg5-supervisor-restart.md) 冻结了监督者的启动、
段所有权、受管组终止与重启顺序，但未给出可执行的状态机；[重启预算 host 片](../reports/2026-12-04-dg5-restart-budget.md)
只交付了纯预算。本片冻结 7-G/DG-5-4c 的**监督者决策状态机**：管理器死亡（显式
通知或周期心跳检查）→ 按预算重启/放弃 → 重启前销毁旧受管组 → 发布新管理器 epoch，
并规定每一步失败时的有界出口。

本片只交付 host 可验证逻辑，不实现监督 Task 的内核启动接线、段所有权迁移、真实
Store 重启或客户端重连；不改变默认镜像，不勾选 7-G。上位契约见
[恢复协议](2026-12-04-dg5-recovery-protocol.md)、[受管服务组](2026-12-04-dg5-service-group.md)。

## 状态与决定

- **预算复用**：直接复用 DG-5-4a 的 `RestartPolicy`/`Supervisor`（默认 5 次、
  10 ms 起翻倍、上限 1000 ms、总期限 10 s），不新造第二套预算。
- **成功点收紧为“就绪”**：仅分发新管理器 Task 成功**不**清零预算；只有新管理器
  完成服务重建与名字发布（`on_manager_ready`）才视为成功并清零连续失败与期限。
  否则“启动即崩溃”会在每次成功 spawn 后重置计数而无限循环。该收紧是在 DG-5-4a
  “成功启动清零”之上的监督层细化，不改变预算规则本身。
- **阶段**：`Running`（管理器存活，可能尚未就绪）→ `Destroying`（管理器已死亡，
  旧组销毁待确认）→ `AwaitingSpawn`（组已清空，等待新管理器）→ `Running`；任一
  不可恢复错误进入 `Stopped`（显式降级，不再重启）。
- **死亡观测**：`on_manager_death(epoch, now, signal)` 接受显式通知；`poll(now)` 在
  存活期限（默认 1000 ms）内无心跳时合成超时死亡。携带非当前 epoch 的迟到通知被
  忽略。
- **死亡触发即失效**：管理器一旦死亡，当前 epoch 立即不被 `accepts` 接受；重启
  只在组销毁确认成功后发布新 epoch。

## 成功与失败契约

监督者向调用方返回动作，调用方执行真实 Task/组操作并把结果回灌：

| 事件 | 触发 | 调用方义务 |
|---|---|---|
| `DestroyGroup { epoch }` | 当前管理器死亡（通知或超时） | 用组销毁能力终止全部成员，回报 `on_group_destroyed(bool)` |
| `SpawnManager { epoch, delay_ms }` | 旧组确认清空且预算允许重启 | 退避后创建新管理器 Task，回报 `on_manager_spawned(epoch, now)` |
| `Stopped { reason }` | 预算耗尽、期限耗尽、epoch 耗尽或销毁失败 | 不发布任何绑定；进入显式降级 |

- **顺序不可交换**：新 epoch 只可能在 `on_group_destroyed(true)` 之后发布，避免双
  管理器/双服务绑定。
- **成员无残留**：销毁成功后成员记账清零；销毁失败时保留成员快照并停止，
  **不得**假定组已清空。成员只能加入当前存活的管理器。
- **spawn 失败**：新管理器 Task 创建失败按连续失败继续预算（不重置），在
  `AwaitingSpawn` 下重试或耗尽后 `Stopped`；失败尝试从不发布绑定。
- **停止原因**：`RestartsExhausted`/`DeadlineExceeded`/`EpochExhausted` 沿用预算；
  `GroupDestroyFailed` 为本顺序新增的确定错误。停止后重复死亡事件被忽略，不复活。
- **旧 epoch 失效**：`accepts(epoch)` 只在管理器处于 `Running` 且 epoch 匹配时为真；
  停止后对旧 epoch 的死亡通知、就绪回报与 spawn 回报全部拒绝。
- **容量**：host 记账每组至多 32 名成员；成员 id 0 与重复加入被拒绝。内核组容量
  （8 组 × 18 成员）不受此记账影响。

## 实现与跨层影响

- `prima-user/src/lib.rs` 新增 `supervision` 模块，以 `cfg(any(test, feature = "service-group"))`
  编译：默认镜像（非测试、feature 关闭）不包含该模块任何代码，既有启动事件与
  句柄编号逐字节不变。
- `prima-user/src/servicemgr.rs` 在 `service-group` 下创建 `ManagerSupervisor`，并把
  每个成功创建的端点记为成员（创建路径接入）。镜像内没有独立监督 Task、时钟源或
  重启执行者，故死亡/重启决策目前只有 host 证据；服务正常终止在内核 Task 死亡路径
  自动离开组，host 记账的 `remove_member` 已提供但当前管理器无运行时逐个销毁路径。
- 不新增 feature、二进制或 Cargo 依赖；不改 kernel/`prima-runtime`。

## 验证与反例

host 证据覆盖：单次崩溃重启、重启中（就绪前）再次崩溃耗尽预算、期限耗尽、组
销毁失败保留快照、spawn 连续失败、周期检查发现心跳超时与迟到心跳、旧 epoch 通知
与句柄被拒、以及初始实例的成员记账。测试见[实现报告](../reports/2026-12-05-dg5-supervisor-restart-host.md)。

计划/未覆盖：真实监督 Task 的内核启动、QEMU 中的崩溃注入、段所有权迁移、Store
重启与客户端重连；不得把 host 状态机计作 7-G 的机器见证。

## 兼容偏差与后继

1. **真实监督任务已驱动本状态机（重启 feature）**：`service-supervisor` feature
   已有真实监督 Task 完成启动接线与死亡检测（见
   [启动接线报告](../reports/2026-12-18-dg5-supervisor-boot-wiring-qemu.md)、
   [死亡检测报告](../reports/2026-12-18-dg5-supervisor-death-detection-qemu.md)）；
   在 `supervisor-restart`（`service-supervisor`+`service-group`）下监督者以
   `SupervisorLoop` 真实驱动 `ManagerSupervisor`：cookie 死亡→`destroy_group`→退避
   →`spawn_manager` 发布新 epoch（见
   [重启注入报告](../reports/2026-12-18-dg5-supervisor-restart-qemu.md)）。限制：
   时间源为物理 tick；`manager_ready` 仅以转发的 WAKE 近似；`init` 一次性 setup
   握手使重启后的新管理器未重建服务/发布名字，就绪点清零仍只有 host 逐步证据。
2. **段所有权未迁移**：Store 持久段仍由管理器创建并直接移交，重启后段会丢失；
   监督者持有并派生移交属 DG-5-4b-2。
3. **QEMU 重启注入为 feature-only 测试控制**：单次崩溃与重启前重复崩溃（预算耗尽）
   已在 `test-supervisor-restart` 观察；崩溃点限于任务消息边界自毁，未覆盖系统调用/
   Effect/Result 中途崩溃、重启后服务重建与监督者崩溃（4d）。
4. **预算成功点细化**：见上文；达到就绪后再次崩溃会按 DG-5-4a 重置预算，因此
   “稳定运行→崩溃”循环不受本预算次数约束，只有“就绪前反复崩溃”有界。这是沿用
   已冻结预算的已知限制，后续若要覆盖需在预算层另裁。
5. 不勾选 7-G；不改变 P2/P3 组织级复核状态。
