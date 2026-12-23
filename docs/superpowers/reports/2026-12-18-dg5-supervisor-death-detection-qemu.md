---
id: report-dg5-supervisor-death-detection-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4b-1：监督者管理器死亡检测（QEMU）

## 结论与范围

在 `service-supervisor` feature 下给外部监督任务补上管理器**死亡检测**：

- 监督者在创建管理器后保存其完整 Task cookie，并周期性以
  `SYS_TASK_INFO(1, manager_id)` 比较 cookie；任务销毁或 id 复用导致 cookie
  不匹配即判定死亡。
- 为同时转发引导消息与检测死亡，新增非阻塞接收 syscall
  `SYS_RECV_NONBLOCK = 101`（冻结台账 99→100 项）；监督者非阻塞取空邮箱不会
  被置为 `BlockedRecv`，无待办时用物理 tick 期限等待（约 10 ms）休眠，避免忙轮询
  拖慢或干扰抢占见证。默认 `SYS_RECV`/`SYS_RECV_META` 语义与参数保持原样。
- 检测到死亡后，监督者向 `init` 发送沿用既有 FINISH 帧格式（init 只看高 16 位）
  的标记帧：低 48 位编码 `0xDEAD` 与监督者 task id；init 将其写入既有回执槽
  `Y+760` 后正常收尾陷入内核，不新增 init 生成代码。
- `test-supervisor-death` 用专用镜像触发管理器在异步矩阵完成后自毁：C probe
  发送 feature-only 测试 tag（仅接受 C probe cookie）；管理器把共享段交给监督者
  转发后 `task_destroy(self_cap)`，C probe 停放；监督者检测 cookie 死亡并合成
  `Y760 = 0x5e59_dead_0000_05xx` 帧。V5 异步矩阵 13 case×2 轮及死亡见证均通过。

**仍未做**：监督者尚无重启预算/时钟驱动的死亡超时、`GroupDestroy` 副本、旧组
销毁与创建新管理器 epoch（DG-5-4c）；Store 段所有权未迁移（DG-5-4b-2）；监督者
崩溃处理（4d）与真实崩溃/断电注入未覆盖。DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-abi/src/lib.rs`、`prima-runtime/src/{syscall,ipc}.rs`、`kernel/src/{syscall,bootstrap}.rs` | 新 syscall `SYS_RECV_NONBLOCK = 101`（台账/FROZEN 99→100、`name(102)` 断言）；`receive_message_nonblock` 空队列不置 `BlockedRecv`；`Runtime::try_receive` 把 `EAGAIN` 映射为 `Ok(None)` |
| `prima-user/src/supervisor.rs` | 创建管理器后取 `send_target_cookie`；主循环先非阻塞排空邮箱转发，再比较 `task_cookie` 与期望 cookie；死亡时向 init 发送 `SERVICEMGR_FINISH_TAG \| 0xDEAD<<32 \| supervisor_id<<8` 并阻塞；无待办用 `physical_time_enable`/`physical_ticks`/`wait_physical_deadline` 约每 tick 轮询一次 |
| `prima-runtime/src/protocol.rs`、`libos/linux/c/{prima_abi.h,prima_async_probe.h,stage5_async.c}`、`prima-user/src/servicemgr.rs` | feature-only 死亡测试控制：tag `SERVICE_SUPERVISOR_TEST_EXIT_TAG = 0x5F4D…` 仅由 C probe 发送；测试镜像里 C probe 在 `S9ASYNCDONE` 后发送 tag 并停放；管理器校验 C probe cookie，先向监督者发 wake+只读共享段再自毁（不发送正常 FINISH） |
| `prima-user/Cargo.toml`、`xtask/Cargo.toml`、`xtask/src/{image,main}.rs` | feature 贯通 `prima-user/service-supervisor`；新增 `AsyncSupervisorDeath` 镜像变体（`-DPRIMA_SUPERVISOR_DEATH_PROBE`）与 `test-supervisor-death` 命令：断言 13 case×2 轮、Y760 FINISH 高 16 位 + `0xDEAD` + 监督者 id、Y792 HELLO 管理器/监督者 id、`TASKCAP id=17;dead=0;root_cleared=0;tasks=13`（C probe 存活、管理器已死）且两轮一致 |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -p xtask --features service-supervisor -- test-supervisor-death` | PASS：`PASS qemu bios supervisor-death run=1/2`、`PASS DG5SUPERVISORDEATH cases=13 runs=2 manager=8 supervisor=5 tasks=13` |
| `cargo run -p xtask --features service-supervisor -- test-supervisor` | PASS：`PASS DG5SUPERVISOR cases=13 runs=2 manager=8 supervisor=5`（正常路径监督者不误报死亡） |
| `cargo run -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2`（默认镜像未启用新 syscall 调用/测试钩子） |
| `cargo test -p prima-x86_64-kernel` / `cargo test -p prima-x86_64-kernel --features service-supervisor` | PASS：各 636 passed / 0 failed / 1 ignored |
| `cargo test -p prima-abi` | PASS：9 passed（含新增 syscall 台账/名称断言） |
| `cargo test -p prima-runtime`、`-p prima-initgen`、`-p prima-user --features service-supervisor` | PASS：5 / 2 / 45 passed |
| `cargo clippy -p prima-x86_64-kernel --features service-supervisor --all-targets -- -D warnings`、`cargo clippy -p xtask --features service-supervisor --all-targets -- -D warnings`、`cargo clippy -p prima-user --all-targets -- -D warnings` | PASS |
| `cargo fmt --all -- --check`、`cargo run -p xtask -- lint` | PASS |

## 关键语义与反例

- **真死亡判定**：监督者以创建时拿到的完整 cookie 对比 `task_cookie(manager_id)`；
  管理器自毁后 `TASK_INFO` 返回 `ENOENT` 或不同 incarnation，二者都判死；不会把
  任务 id 复用误当成仍存活。
- **正常路径不误报**：管理器正常发送 FINISH 后继续保持存活，`test-supervisor`
  两轮仍只看到未标记的 FINISH（`Y760 = 0x5e59_0000_0000_0000`）与 13 个存活任务。
- **邮箱不丢**：死亡前管理器已发送 wake/seg；监督者先排空邮箱转发再判定死亡，
  确保 init 已映射共享段并收到结束帧，内核能正常输出完整 Y 页并退出。
- **非阻塞接收不污染调度**：空队列的 `SYS_RECV_NONBLOCK` 不把调用者置为
  `BlockedRecv`（首版复用 `SYS_RECV_META args[1]` 曾破坏 init 生成代码的阻塞
  RECV，已改成独立 syscall 并恢复原 ABI 参数不变）。
- **默认路径不变**：新 syscall 只由 feature 监督者调用；默认镜像的初始化、
  `SYS_RECV`/`SYS_RECV_META` 及测试钩子不编译/不出现。

## 限制

1. **只检测不重启**：检测到死亡后监督者仅向 init 记录带标记 FINISH 并阻塞；
   无 `ManagerSupervisor` 预算决策、退避、`GroupDestroy`、旧成员清点、新 epoch
   创建与旧句柄拒绝（DG-5-4c 仍未完成）。
2. **无死亡通知机制**：采用周期轮询 cookie（约每 10 ms tick），不是 upcall；
   最大检测延迟约一个 tick，未冻结超时/期限策略。
3. **测试控制面专属**：`SERVICE_SUPERVISOR_TEST_EXIT_TAG`、C probe 停放与管理器
   自毁钩子只在 `service-supervisor` feature 镜像编译，默认镜像与新 ABI 稳定性
   承诺不包含；真实崩溃只在任务运行边界触发，未注入 Effect/Result 中途。
4. **未验证监督者崩溃**（4d）、管理器重启中的再次死亡、段所有权迁移（4b-2）、
   断电/`fsync` 与多客户端。
5. **默认完整 36/72 套件**：本片改动均 feature-gated；默认 `test-async` 与
   kernel/host/lint/docs 通过，未重复运行完整 36 程序/72 轮回归。

## 阶段影响

监督者从“只建管理器并转发引导消息”推进到“轮询管理器 cookie 检测真实死亡并向
init 记录带标记收尾”；7-G 仍缺重启、受管组销毁与段所有权迁移，DG-5 不关闭、
7-G 不勾选。
