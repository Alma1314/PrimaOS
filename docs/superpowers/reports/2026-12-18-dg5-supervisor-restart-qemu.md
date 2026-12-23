---
id: report-dg5-supervisor-restart-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4c：管理器重启注入与预算耗尽（QEMU）

## 结论与范围

在 `supervisor-restart`（`service-supervisor` + `service-group`）feature 下把监督者
从“只检测管理器死亡”推进到**真实销毁旧受管组并按预算重启管理器**：

- 管理器在 `service-group` 下创建受管组后，把仅含 `GroupDestroy` 权利的派生副本
  经新消息 `SERVICEMGR_GROUP_TAG` 移交监督者（不改变默认镜像）；监督者保存该副本
  并用 `ManagerSupervisor`/`SupervisorLoop` 状态机驱动真实动作：管理器 cookie 死亡 →
  `group_destroy` 终止旧组全部成员 → 按 `RestartPolicy` 退避 → 以
  `SYS_TASK_CREATE_RECLAIM` 回收 Dead 槽创建新 epoch 管理器。
- 单次崩溃注入：V5 异步矩阵完成后 C 探针请求管理器自毁；监督者销毁旧组（6 服务、
  tty 与 C 探针共 8 个受管成员全部终止，`TASKCAP id=17;dead=1;root_cleared=1`；
  存活任务从 13 降为 6 = 基础 5 + 新管理器 1），发布 epoch 2 新管理器（任务 id 从
  8 变为回收的 10），新管理器创建自己的受管组并把销毁副本交回监督者；监督者向
  `init` 发送 FINISH 标记帧（epoch 2、restarts 1、新管理器 id 10、监督者 id 5），
  `init` 写入 `Y+760` 后正常退出。
- 重复崩溃/预算耗尽注入：重启出的管理器在创建受管组后、服务重建前被监督者要求
  自毁；预算动作依次发布 epoch 2..6（5 次重启），第 6 次死亡后先销毁其组再
  `Stopped(RestartsExhausted)`，不再发布 epoch 7；FINISH 标记记录 epoch 6 与停止
  原因码 1，`TASKCAP` 只余基础 5 个存活任务且 C 探针已死，无半发布新实例。
- 默认镜像与既有 `service-supervisor`（启动接线、死亡检测）路径保持原行为；
  `test-supervisor`、`test-supervisor-death` 与默认 `test-async` 13 case×2 均通过。

**仍未做**：重启后的新管理器未重建服务栈与名字发布（`init` 的 setup 握手目前只
做一次，`on_manager_ready` 仅以转发的 WAKE 近似，QEMU 未见证重启后完整就绪清零）；
Store 持久段所有权仍属管理器（DG-5-4b-2）；监督者自身崩溃（DG-5-4d）与真实
Effect/Result 中途崩溃/断电未覆盖。DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/protocol.rs` | 新 feature-only 标签：`SERVICEMGR_GROUP_TAG = 0x5E5A…`（管理器→监督者销毁副本）、`SERVICEMGR_TEST_MODE_TAG = 0x5E5B…`（C probe 注入模式转告）、`SERVICEMGR_TEST_CRASH_TAG = 0x5E5C…`（监督者要求重启出的管理器自毁） |
| `prima-user/src/lib.rs` | `supervision` 模块在 `service-supervisor` 下同样编译（供真实监督任务驱动 `ManagerSupervisor`）；默认镜像仍不编译 |
| `prima-user/src/servicemgr.rs` | `service-group` 建组后派生 `GroupDestroy` 副本；`service-supervisor` 同时启用时经 `init_cap`（实际对端为监督者）发送 `SERVICEMGR_GROUP_TAG`；测试退出钩子读取 payload 低 8 位模式并先向监督者发送 `SERVICEMGR_TEST_MODE_TAG`；新增仅 `all(service-supervisor, service-group)` 的 `SERVICEMGR_TEST_CRASH_TAG` 处理：验证发送者 cookie 为监督者后 `task_destroy(self_cap)` 提前自毁 |
| `prima-user/src/supervisor.rs` | 新 `restart` 模块（`all(service-supervisor, service-group)`）：`GuestHost` 实现 `SupervisorHost`（cookie 判活；当前管理器转发的 WAKE 置就绪；`destroy_group` 调 `group_destroy` 成功后清理旧管理器 cap 与栈段；`spawn_manager` 用 `task_create_reclaim` 新建管理器并记录新 cookie/组 epoch）；`SupervisorLoop` 驱动“死亡→销毁→退避→重启”，退避按 100 Hz 物理 tick 取整等待；预算模式在每个重启 epoch 收到新组副本后发送一次 `SERVICEMGR_TEST_CRASH_TAG`；成功/停止时向 `init` 发送带标记 FINISH 帧（`0x5245` 成功 / `0x5B70` 停止，低 48 位含 epoch、管理器 id、监督者 id、restarts 或停止原因码）后停放；旧路径未改 |
| `libos/linux/c/{prima_async_probe.h,stage5_async.c}` | 共用 `prima_async_probe_supervisor_exit(mode)` 发送 `PRIMA_SUPERVISOR_TEST_EXIT_TAG \| mode` 并停放；`PRIMA_SUPERVISOR_DEATH_PROBE`/`PRIMA_SUPERVISOR_RESTART_PROBE`/`PRIMA_SUPERVISOR_BUDGET_PROBE` 分别传 mode 0/1/2 |
| `xtask/Cargo.toml`、`xtask/src/{image,main}.rs` | 新 feature `supervisor-restart = ["service-supervisor", "service-group"]`；新镜像变体 `AsyncSupervisorRestart`/`AsyncSupervisorBudget`（分别 `-DPRIMA_SUPERVISOR_RESTART_PROBE`/`-DPRIMA_SUPERVISOR_BUDGET_PROBE`）；新命令 `test-supervisor-restart` 对两组镜像各跑两轮：断言 13 case 流一致、Y760 成功标记（epoch 2/restarts 1/监督者 id/新管理器 id）与停止标记（epoch 6/原因 1/监督者 id/最后管理器 id 非监督者）、Y792 管理器/监督者 id（8/5）、`TASKCAP` C 探针已死且 restart `tasks=6` / budget `tasks=5` |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -p xtask --features supervisor-restart -- test-supervisor-restart` | PASS：`PASS qemu bios supervisor-restart run=1/2`、`PASS qemu bios supervisor-budget run=1/2`、`PASS DG5SUPERVISORRESTART restart=1 budget=1 runs=2 manager=8->10 supervisor=5 budget_manager=8 last=14 budget_supervisor=5` |
| `cargo run -p xtask --features service-supervisor -- test-supervisor` | PASS：`PASS DG5SUPERVISOR cases=13 runs=2 manager=8 supervisor=5` |
| `cargo run -p xtask --features service-supervisor -- test-supervisor-death` | PASS：`PASS DG5SUPERVISORDEATH cases=13 runs=2 manager=8 supervisor=5 tasks=13` |
| `cargo run -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2`（默认镜像未启用新标签/钩子） |
| `cargo test -p prima-x86_64-kernel` / `cargo test -p prima-x86_64-kernel --features service-supervisor` | PASS：各 636 passed / 0 failed / 1 ignored |
| `cargo test -p prima-user`、`-p prima-runtime`、`-p prima-abi` | PASS：45 / 5 / 9 passed |
| `cargo clippy -p prima-user --features service-supervisor,service-group --all-targets -- -D warnings`、`cargo clippy -p xtask --features supervisor-restart --all-targets -- -D warnings` | PASS |
| `cargo fmt --all -- --check`、`cargo run -p xtask -- lint` | PASS |
| `python3 scripts/docs.py self-test`、`build`、`check`、`check --base 9b5cb82` | PASS |

## 关键语义与反例

- **顺序不可交换**：`ManagerSupervisor` 只有 `on_group_destroyed(true)` 之后才给出
  `SpawnManager`；监督者先确认 `group_destroy` 成功并清理旧管理器/栈，再创建新
  epoch。单次重启前旧组 8 个成员已全部终止（C 探针为组成员，`dead=1`），不存在
  双管理器或旧服务残留。
- **销毁副本最小权利**：管理器只派生 `GroupDestroy` 位（无 `GroupJoin`/`Derive`）并
  经消息移交；监督者只保存该副本用于 `group_destroy`，不加入新成员。
- **重启后的新实例**：`spawn_manager` 使用 `SYS_TASK_CREATE_RECLAIM` 回收 Dead 槽
  （QEMU 见证管理器 id 8→10；预算注入最后为 14），新 cookie 由
  `send_target_cookie` 记录；新管理器的 HELLO 不再转发给 init（避免污染 init 的
  段映射槽），其组销毁副本经发送者 cookie 校验后替换监督者旧副本。
- **有界预算**：重复崩溃从 epoch 2 到 epoch 6 共 5 次重启，随后 6 次死亡触发
  `RestartsExhausted` 停止标记；`TASKCAP tasks=5`（基础任务，无管理器）证明未发布
  第 7 个实例、无半发布绑定。退避由物理 tick 期限实现（10 ms 起翻倍，预算路径合计
  10/20/40/80/160 ms 取整，未阻塞其他任务）。
- **死亡/注入权限**：只有当前管理器 cookie 的消息可触发组副本、模式与转发；
  `SERVICEMGR_TEST_CRASH_TAG` 仅当发送者 cookie 等于管理器 `init_cap` 对端（监督者）
  时才被接受；旧镜像（不含 `service-group`）不产生新消息，既有
  `test-supervisor`/`test-supervisor-death` 输出逐字节保持。
- **旧组清空**：`group_destroy` 成功后监督者释放旧栈段与旧管理器 cap；`TASKCAP`
  的 C 探针 `dead=1;root_cleared=1` 与任务数下降共同证明受管组件全终止。

## 限制

1. **重启后未重建服务/名字发布**：`init` 只在启动时发送一次 setup 握手；重启出的
   新管理器创建受管组、发送 HELLO 与销毁副本后停在接收循环，未重新创建服务端点、
   重注册名字或恢复客户端会话。QEMU 片验证监督者状态机的销毁与重启顺序及预算有界
   停止，不声称“重启后完整可服务”。
2. **就绪点近似**：guest 适配器只在转发当前管理器的 WAKE 时调用 `manager_ready`；
   预算清零由就绪触发的主机测试已有，但 QEMU 中没有逐步就绪后的重置见证。
3. **测试控制面专属**：注入模式 tag、crash tag 与 C 探针宏只在
   `service-supervisor`+`service-group`（`supervisor-restart`）镜像编译；默认镜像与
   长期 ABI 稳定承诺不包含；崩溃发生在消息边界（管理器自毁或监督者要求自毁），未
   注入系统调用/Effect/Result 中途或断电。
4. **组销毁预检边界**：内核要求成员非 `Running`/`Prepared`；本片组的服务均阻塞于
   接收时销毁；并发 Running 成员或预检失败路径未在 QEMU 注入（`GroupDestroyFailed`
   的 host/错误码路径已存在）。
5. **段所有权与监督者崩溃未做**：Store 持久段/卷仍由管理器持有（DG-5-4b-2）；
   监督者自身崩溃（DG-5-4d）、重启中再次创建管理器的失败/延迟与多管理器竞态未验证。
6. **单测试任务/单监督者**：仅 C 探针一个客户端与一个管理器组；旧句柄失效依赖既有
   incarnation 机制，未额外逐句柄断言旧管理器 cap 的全部操作被拒。
7. **默认完整 36/72 套件**：本片代码均 feature-gated；默认 `test-async`、kernel
   636（两种 feature）与 lint 通过，未重复运行完整默认套件（基线见 `7aee81c`
   报告/提交摘要）。

## 阶段影响

DG-5-4c 的监督者重启注入 QEMU 证据落地：真实监督任务用 `SupervisorLoop` 驱动
`ManagerSupervisor`，完成“死亡→组销毁（G1-e 销毁副本移交）→退避→新 epoch 管理器”
顺序与“重启中再次崩溃→预算耗尽有界停止”，旧受管组件全终止且无双重绑定；重启后
服务重建、段所有权迁移、监督者崩溃与断电持久仍缺，DG-5 不关闭、7-G 不勾选。
