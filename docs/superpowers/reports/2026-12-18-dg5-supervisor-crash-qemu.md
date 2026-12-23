---
id: report-dg5-supervisor-crash-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4d：监督者崩溃注入与显式降级（QEMU）

## 结论与范围

在 `service-supervisor` feature 的转发监督者上补上**监督者自身崩溃**的注入与
显式降级路径：

- 异步矩阵运行到 `open` 之后，C probe 经新 feature-only tag
  `SERVICE_SUPERVISOR_CRASH_PROBE_TAG` 请求管理器注入监督者崩溃；管理器校验
  C probe cookie 后把 `SERVICEMGR_SUPERVISOR_CRASH_TAG` 转发给监督者，并以物理
  tick 期限等待监督者 Task cookie 失效，确认后向 C probe 签认
  `supervisor_crash` 用例。
- 监督者只接受来自当前管理器 cookie 的崩溃请求：先派生管理器发送凭据，把自身
  的 `init` 回发凭据以 `SERVICEMGR_INIT_FALLBACK_TAG` **移交**给管理器，再
  `task_destroy(self_cap)` 自毁；不重启、不创建替代监督者。管理器保存该回发凭据
  作为显式降级路径（仅在原监督者发送失败时启用）。
- 监督者死亡后其余 12 个异步矩阵用例继续在管理器与六个服务存活的情况下通过
  （`supervisor_crash` 行出现在 `merged` 等后续用例之前，全部 `status=0`）。
- 矩阵结束管理器原路向监督者发送唤醒/共享段/FINISH 失败（目标已死），改用移交
  的 init 回发凭据直发三者，并在 FINISH 帧高 16 位保持 `0x5E59`、bits 32..47
  写入 `0xDE6D` 降级标记（bits 16..23 管理器 id、bits 8..15 监督者 id）。`init`
  将最终帧存入 Y+760 后正常退出，QEMU 两轮见证该显式降级标记、Y+792 的
  管理器/监督者 id（8/5）及 `TASKCAP tasks=12`（比正常监督者启动少 1，证明无
  第 14 个替代监督者任务）。
- 默认镜像与既有 `test-supervisor`、`test-supervisor-death`、
  `test-supervisor-restart`、`test-async` 路径保持原行为（新 tag/分支仅在
  `service-supervisor` 构建的可达注入路径出现）。

**仍未做**：监督者崩溃后的自动恢复不在契约内（显式排除）；重启后的新管理器服务
重建/名字发布（4c leftover）、Store 持久段所有权迁移（4b-2）、真实崩溃点（系统
调用/Effect/Result 中途）与断电未覆盖。DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/protocol.rs` | 新 feature-only tag：`SERVICE_SUPERVISOR_CRASH_PROBE_TAG = 0x5F4E…`（C probe→管理器）、`SERVICEMGR_SUPERVISOR_CRASH_TAG = 0x5E5D…`（管理器→监督者）、`SERVICEMGR_INIT_FALLBACK_TAG = 0x5E5E…`（监督者临终移交 init 回发凭据）与 `SERVICEMGR_DEGRADED_MARKER = 0xDE6D`（降级 FINISH 标记） |
| `prima-user/src/supervisor.rs` | 转发循环在派发前校验崩溃 tag 的发送者 cookie 等于管理器 cookie；命中时派生管理器 `TaskSend` 凭据、以新 tag 连同 `init_cap` 移交给管理器、调用 `task_destroy(self_cap)` 自毁并停放；不创建替代任务 |
| `prima-user/src/servicemgr.rs` | 保存监督者 cookie 与降级回发凭据（`fallback_init`/`fallback_init_task`）；处理 C probe 崩溃请求：转发监督者、以 100 Hz 物理 tick 期限轮询 `task_cookie(init_id)` 直至失效（上限 200 tick）、经既有 `c_send` 向 C probe 签认；收尾时若向监督者发送唤醒失败且已有移交凭据，则直发 init 的唤醒/只读共享段/FINISH，FINISH 帧带 `0xDE6D`、管理器 id 与监督者 id |
| `libos/linux/c/{prima_abi.h,prima_async_probe.h,stage5_async.c}` | 新 `PRIMA_SUPERVISOR_CRASH_PROBE_TAG`；`PRIMA_SUPERVISOR_CRASH_PROBE` 下 `prima_async_probe_supervisor_crash` 发送请求并等待管理器签认，`supervisor_crash` 用例插在 `open` 与 `merged` 之间；退出仍走普通 close/unlink 以便管理器按正常收尾条件输出降级 FINISH |
| `xtask/src/{image,main}.rs` | 新镜像变体 `AsyncSupervisorCrash`（`stage5-async-supervisor-crash.elf`，`-DPRIMA_SUPERVISOR_CRASH_PROBE`）与 `build_images_for_async_supervisor_crash`；新命令 `test-supervisor-crash` 两轮断言 13 个异步 case、`supervisor_crash` 在 `merged` 之前且 `status=0`、Y+760 FINISH 标记（`0xDE6D` + 管理器/监督者 id）、Y+792 HELLO id 与 `TASKCAP tasks=12`，并检查两轮 case 流一致 |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -q -p xtask --features service-supervisor -- test-supervisor-crash` | PASS：`PASS qemu bios supervisor-crash run=1/2`、`PASS DG5SUPERVISORCRASH cases=13 runs=2 manager=8 supervisor=5 tasks=12` |
| `cargo run -q -p xtask --features service-supervisor -- test-supervisor` | PASS：`PASS DG5SUPERVISOR cases=13 runs=2 manager=8 supervisor=5` |
| `cargo run -q -p xtask --features service-supervisor -- test-supervisor-death` | PASS：`PASS DG5SUPERVISORDEATH cases=13 runs=2 manager=8 supervisor=5 tasks=13` |
| `cargo run -q -p xtask --features supervisor-restart -- test-supervisor-restart` | PASS：restart/budget 各两轮，`PASS DG5SUPERVISORRESTART restart=1 budget=1 runs=2 manager=8->10 supervisor=5 budget_manager=8 last=14 budget_supervisor=5` |
| `cargo run -q -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2`（默认镜像不含新 tag/分支） |
| `cargo test -p prima-x86_64-kernel` / `cargo test -p prima-x86_64-kernel --features service-supervisor` | PASS：各 636 passed / 0 failed / 1 ignored |
| `cargo test -p prima-runtime -p prima-user -p prima-abi -p prima-initgen`（及 `prima-user --features service-supervisor`） | PASS（全部 0 failed；prima-user 45，prima-runtime 六个测试二进制度 84+4+11+6+9+5，prima-abi 9，prima-initgen 2） |
| `cargo clippy -p prima-user --features service-supervisor --all-targets -- -D warnings`、`--features service-supervisor,service-group`、`--features store-restart`、`cargo clippy -p xtask --features service-supervisor --all-targets -- -D warnings` | PASS |
| `cargo fmt --all -- --check`、`cargo run -q -p xtask -- lint` | PASS：fmt、clippy -D warnings、kernel bare-metal `deny(unsafe_code)`、57 文件零 `unsafe`、S6-X3 边界 |
| `python3 scripts/docs.py self-test`、`build`、`check`、`check --base 71b819a` | PASS |

## 关键语义与反例

- **确认真实死亡再继续**：管理器只在 `task_cookie(init_id)` 不再等于监督者
  cookie 后才向 C probe 回送 `supervisor_crash;status=0`；C probe 得到签认后才
  运行 `merged` 及后续用例，因此所有后续用例都发生在监督者已死之后。若未等待，
  后续发送仍可能被存活监督者正常转发，降级标记不会出现。
- **显式降级凭据只移交不派生**：监督者的 `init` 回发凭据原本仅有 `TaskSend`
  （无 `Derive`），遇崩溃时直接作为消息 cap 移交管理器（cap 能力不扩大）；管理器
  仅在向监督者的唤醒发送失败后启用该凭据，正常路径仍经监督者转发且 FINISH 载荷
  逐字节不变。
- **显式降级标记**：降级 FINISH 帧以 `0xDE6D` 取代正常空载荷，并携带管理器与
  监督者 id；QEMU 断言与 Y+792 HELLO 的 id（8/5）一致，防止把监督者崩溃误判为
  正常收尾。
- **不再重启**：监督者自毁后 `TASKCAP tasks=12`（正常监督者镜像为 13），且
  管理器/服务存活、C probe 正常退出；崩溃路径没有任何创建替代监督者或管理器的
  调用。
- **消息注入权限**：崩溃 tag 只接受当前管理器 cookie（监督者侧）与已创建
  C probe cookie（管理器侧）的消息；测试 tag 仅在 feature 构建编译。
- **旧路径冻结**：`test-supervisor`、`test-supervisor-death`、
  `test-supervisor-restart` 与默认 `test-async` 均重新通过，事件计数与载荷未改。

## 限制

1. **不自动恢复监督者**：契约明确排除监督者崩溃后的恢复；仅提供显式降级
   （移交回发凭据 + 带标记收尾），不重建监督者或管理器。
2. **重启后的服务重建/名字发布仍缺**：4c 片的新 epoch 管理器只建组/发 HELLO
   与销毁副本，未重建服务栈、重注册名字或恢复客户端会话；本片不改变该状态。
3. **段所有权未迁移**：Store 持久段/卷根仍由管理器持有（DG-5-4b-2 未做）。
4. **测试控制面专属**：崩溃注入 tag、`PRIMA_SUPERVISOR_CRASH_PROBE` 与降级
   FINISH 标记只在 `service-supervisor` feature 的测试镜像/分支中出现；崩溃发生
   在消息边界（监督者收到转发请求后自毁），未注入系统调用/Effect/Result 中途或
   物理断电；`supervisor-restart`（含 `service-group`）模式未实现崩溃注入分支。
5. **单管理器/单客户端/单轮注入**：只有一次监督者崩溃注入与一个 C probe；
   manager 确认等待上限为 200 个 100 Hz tick（超过时签认失败会使用例失败，不会
   静默继续）；多客户端与并发请求未覆盖。
6. **默认完整 36/72 套件**：本片代码均 feature-gated；默认 `test-async`、
   kernel 636（两种 feature）、host 测试与 lint 通过，未重复运行完整默认套件
   （基线见 `7aee81c` 报告/提交摘要）。

## 阶段影响

DG-5-4d 的监督者崩溃注入与显式降级 QEMU 证据落地：监督者自毁后已运行组件继续
服务剩余矩阵，管理器用移交凭据带显式标记收尾，无自动重启；重启后服务重建、
段所有权迁移与断电持久仍缺，DG-5 不关闭、7-G 不勾选。
