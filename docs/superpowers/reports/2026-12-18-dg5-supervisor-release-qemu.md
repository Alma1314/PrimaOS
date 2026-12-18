---
id: report-dg5-supervisor-release-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5：监督者放弃重启时的 Store 段根释放与段移交失败注入（QEMU）

## 结论与范围

落实 [监督/重启契约](../specs/2026-12-04-dg5-supervisor-restart.md) 的
“段释放只在监督者放弃重启后发生”与“任一重启步骤失败即有界停止、不半发布”：

- 监督者在 `SupervisorTick::Stopped`（预算耗尽/期限/组销毁失败等）时，对保留的
  Store 26 页控制段与 3×128 页卷块根逐个 `memseg_destroy` 并 `cap_drop`；仅当
  四段全部销毁成功时在停止 FINISH 标记的 manager 字段置高位 `0x80`（低 7 位仍是
  最后管理器 id，非 `store-restart` 构建保持原字节）。
- 新增 feature-only 测试注入：管理器转告监督者的测试模式携带高位失败字节；
  当失败位 1 设置时，监督者重启实例的 Store 段移交被模拟失败——已创建的新管理器
  与栈/句柄被销毁、`spawn_manager` 返回 false，交由重启预算记账，最终有界停止并
  释放四段根，不留下半启动管理器。
- 新命令 `test-supervisor-release`（`--features supervisor-store-restart`）两轮覆盖
  `budget` 镜像（管理器反复自毁耗尽 5 次重启预算，epoch 6、旧管理器 8、最后管理器
  14）与 `handoff-fail` 镜像（首次重启段移交失败后预算耗尽，模型 epoch 停留在 1、
  最后管理器仍为 epoch 1 的 8，无新管理器发布），两者停止标记均 `released=1`。

默认 `test-async`/旧 feature 测试与既有断言不变；组合 feature clippy/fmt 通过。
**仍未做**：Store 重启前的监督者再派生（`SERVICEMGR_STORE_RESEG_TAG`）失败注入、
Store 挂载/重启失败注入、多客户端与断电持久；DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-user/src/supervisor.rs` | `GuestHost` 在 `store-restart` 下新增 `test_fail: u8` 与 `release_store_roots()`；`spawn_manager` 在段移交前检查失败位 1，模拟失败时销毁新管理器/栈/句柄并返回 false；`SERVICEMGR_TEST_MODE_TAG` 解析低 8 位 mode 与 bits 8..15 失败字节；`Stopped` 分支先释放四段根，再把成功 bit7 写入停止标记 manager 字段 |
| `prima-user/src/servicemgr.rs` | 管理器把 `SERVICE_SUPERVISOR_TEST_EXIT_TAG` 的 payload 低 16 位（mode + 失败字节）转告监督者 |
| `libos/linux/c/prima_abi.h`、`prima_async_probe.h`、`stage5_async.c` | 新 macro `PRIMA_SUPERVISOR_HANDOFF_FAIL_PROBE`：探针退出模式 `(1<<8)\|1`（普通重启 + 段移交失败注入） |
| `xtask/src/image.rs`、`xtask/src/main.rs` | 新镜像 `AsyncSupervisorHandoffFail`（`stage5-async-supervisor-handoff-fail.elf`）与 `test-supervisor-release`：按顺序构建并运行 budget 与 handoff-fail 两个镜像各两轮，断言停止标记 marker `0x5B70`、epoch/manager 高位 `0x80`、原因 1、`TASKCAP dead=1;root_cleared=1`、budget 的 `tasks=5`、跨轮稳定且无 panic |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -q -p xtask --features supervisor-store-restart -- test-supervisor-release` | PASS：`DG5SUPERVISORRELEASE kind=budget runs=2 manager=8 last=14 supervisor=5 released=1`、`kind=handoff-fail runs=2 manager=8 last=8 supervisor=5 released=1` |
| `cargo run -q -p xtask --features supervisor-store-restart -- test-supervisor-store-restart` | PASS：`DG5SUPERVISORSTORERESTART cases=14 runs=2 manager=8->10 supervisor=5 tasks=6` |
| `cargo run -q -p xtask --features supervisor-restart -- test-supervisor-restart` | PASS：`DG5SUPERVISORRESTART restart=1 budget=1 runs=2 manager=8->10 supervisor=5 budget_manager=8 last=14 budget_supervisor=5`（非 `store-restart` 构建标记不变） |
| `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` | PASS：`DG5MANAGERRECOVERY cases=15 runs=2 manager=8->10 supervisor=5` |
| `cargo fmt --all -- --check`、`cargo clippy -p xtask --features supervisor-store-restart --all-targets -- -D warnings`、`cargo clippy -p prima-user --features service-supervisor,service-group,store-restart --all-targets -- -D warnings` | PASS |

## 关键语义与反例

- **释放时机**：`release_store_roots()` 只在 `Stopped` 分支调用；管理器存活、重启退避
  与正常就绪路径都不销毁段根。`memseg_destroy` 或 `cap_drop` 任一失败即不置位
  `0x80`，测试按失败处理。
- **失败注入的有界停止**：`handoff-fail` 镜像的首次重启失败发生在创建新管理器之后、
  段移交之前；新任务/栈/句柄被立即清理并返回失败，预算状态机对每次失败计数，最终
  以 `RestartsExhausted` 停止；停止标记 epoch 字段停留在成功发布过的 epoch 1 表明
  没有半发布的新 epoch。
- **既有路径冻结**：失败字节与释放位仅在 `store-restart` feature 下参与；非该
  feature 的 `test-supervisor-restart` 预算标记（epoch 6、last 14、reason 1）与
  所有既有断言语义保持不变。

## 限制

1. **注入范围有限**：仅模拟“重启实例段移交失败”（创建后立刻失败并回滚）。未注入
   `SERVICEMGR_STORE_RESEG_TAG` 再派生失败、Store 重启/挂载失败或四段根销毁失败；
   失败注入位与停止标记高位是 feature-only 测试控制面。
2. **预算计数语义**：`handoff-fail` 中 `ManagerSupervisor.epoch()` 未推进（管理器
   从未成功发布），停止标记 epoch=1 而 `last_manager` 为 epoch 1 管理器 id；失败
   次数由状态机计数，未单独在标记中输出。
3. **单组件与断电**：仍是单管理器/单客户端；段根内容未读写，监督者只持派生权限；
   断电/真实盘持久与监督者放弃重启后的服务/客户端确定性错误路径未纳入本片。
4. **默认完整回归**：本轮运行上述 QEMU 组合与 clippy/fmt；未重复默认 36/72 全量套件
   （基线见 `0f6739f`/`6e150d8` 提交摘要）。

## 阶段影响

监督者放弃重启时显式释放 Store 段根取得 QEMU 证据，并覆盖一种重启步骤失败的
有界停止与清理；再派生/Store 重启失败注入、默认客户端与驱动/LibOS 恢复、断电
仍缺，DG-5 不关闭、7-G 不勾选。
