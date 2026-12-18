---
id: report-dg5-crash-points-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5：Store 恢复批冻结崩溃点故障注入与结果查询出口（host/QEMU）

## 结论与范围

按 [DG-5 恢复契约](../specs/2026-12-04-dg5-recovery-protocol.md) 的故障窗口表，把
bulk v2 批恢复的五个边界暴露为可在测试构建中命中的崩溃点，并在 QEMU 中让真实
Store 任务在对应位置自毁、管理器以同一持久段重建 Store、客户端以同一 Task cookie
重连后核对查询与重试出口：

- `prima-runtime::recovery` 新增 `BatchPhase`（`BeforeAdmit`/`AfterAdmit`/
  `AfterEffect`/`AfterExecution`/`AfterResult`，稳定编号 1..5）与
  `execute_version_2_with_checkpoint`；原 `execute_version_2` 保持签名并传空回调。
- `store-restart` feature 构建的 Store 通过新测试控制 tag
  `SERVICE_STORE_CRASH_POINT_TAG=0x5F51…` 接受下一恢复批的崩溃点编号（会话内
  直接消息，带 ACK），命中回调时 `task_destroy` 自毁；默认构建不编译该路径。
- 探针覆盖五个冻结窗口：受理前崩溃后 `QUERY NOT_FOUND` 且同 id 重试只执行一次；
  受理后副作用前崩溃 `QUERY IN_PROGRESS`、重试执行一次；Effect 后执行前崩溃
  `QUERY UNKNOWN`、重试返回 `EAGAIN` 且目标不存在；执行后结果前崩溃
  `QUERY UNKNOWN`、重试不重放且目标存在；Result 后回复前崩溃 `QUERY COMPLETE`、
  旧 OPEN 重放返回 `ESTALE`。
- 修复管理器 Store 替换路径只 `cap_drop` 旧栈/数据段而不销毁的问题：每次重启现先
  `memseg_destroy` 再 `cap_drop`，否则重复重启会耗尽全局 64 个 Segment 对象配额。

覆盖范围仅 `store-restart` feature 的专用崩溃点镜像；默认镜像与既有事件不变。
DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/batch.rs`、`recovery.rs` | 新增 `BatchPhase`（含 `code()` 1..=5）与 `execute_version_2_with_checkpoint`；五个窗口边界回调一次；原函数委托空回调 |
| `prima-user/src/service.rs` | `store-restart` 下静态崩溃点状态；会话内消息设置并 ACK；`async_drain` 的恢复分支在回调命中时自毁并停放；默认构建为空回调 |
| `prima-user/src/servicemgr.rs` | Store 替换时对旧栈/数据段先 `memseg_destroy` 再 `cap_drop` |
| `prima-runtime/src/protocol.rs`、`libos/linux/c/prima_abi.h` | 新测试控制 tag `SERVICE_STORE_CRASH_POINT_TAG` / `PRIMA_STORE_CRASH_POINT` |
| `libos/linux/c/prima_async_probe.h`、`stage5_async.c` | `PRIMA_CRASH_POINT_PROBE`：自包含五窗口探针；崩溃后轮询旧 Store cookie 失效，经管理器 `PRIMA_RECOVERY_RESTART` 重建并 `ASYNC_OPEN_RECOVERY` 重连；每窗打印 `S9ASYNC|case=crash_*;status=0` |
| `xtask/src/image.rs`、`main.rs` | 新镜像 `AsyncCrashPoints`（`stage5-async-crash-points.elf`）与 `test-crash-points`（需 `store-restart`）；镜像只运行 fixture 同步写与崩溃窗口序列，两轮断言窗格行、`crash_points`、`S9ASYNCDONE|fail=0` 与跨轮 case 流一致 |
| `prima-redoxfs/tests/shared_crash_window.rs` | 新 host 测试验证五相位按序触发且编号 1..5、无效输入不触发任何窗口；既有 host 崩溃窗口语义测试保持 |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -q -p xtask --features store-restart -- test-crash-points` | PASS：`DG5CRASHPOINTS cases=6 runs=2`（5 个窗口行 + `crash_points`，两轮 case 流一致、无 panic） |
| `cargo test -p prima-redoxfs --features host --test shared_crash_window` | PASS：20 passed |
| `cargo test -p prima-redoxfs --features host`、`cargo test -p prima-runtime` | PASS |
| `cargo run -q -p xtask --features store-restart -- test-restart` | PASS：`DG5RESTART cases=14 runs=2` |
| `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` | PASS：`DG5MANAGERRECOVERY cases=15 runs=2 manager=8->10 supervisor=5` |
| `cargo run -q -p xtask -- test-async` | PASS：`P3ASYNC cases=13 runs=2` |
| `cargo fmt --all`、`cargo clippy -p xtask --features store-restart`、`cargo clippy -p prima-user --features store-restart,manager-recovery --tests` | PASS |

## 失败、反例与限制

- **已修复：Store 重启泄漏栈/数据段**。完整 13 用例矩阵后执行窗口序列时，第 3 次
  Store 重建无法创建异步会话段（`ASYNC_OPEN_RECOVERY` 持续 `EAGAIN`）。根因是
  管理器替换 Store 时只 `cap_drop` 旧栈/数据段而未 `memseg_destroy`，每次重启
  泄漏 2 个 Segment 对象，累积触及全局 `MAX_SEGMENT_OBJECTS=64`。替换路径现先销毁
  再释放；`test-restart`、`test-manager-recovery` 与 `test-async` 回归通过。
- **完整矩阵叠加五窗口的预算边界（未放宽）**。修复段泄漏后，完整 13 用例矩阵 +
  `recovery_restart` 之后再执行五窗口仍在第 5 窗口无法重连（`reopen` 持续
  `ENOENT`，新 Store 未完成 ID 自报）。根因未单独证明，最可能是每启动 1280 项
  通用能力历史在矩阵与多次重建后耗尽，使新 Store 无法完成自报所需派生；本片未
  放宽该预算，改为让崩溃点镜像只运行 fixture 与五窗口自包含序列，完整异步矩阵
  仍由 `test-restart` 两轮覆盖。
- **崩溃 Store 的异步通道根段未回收（后继已修复）**：通道根段由 Store 自建；
  任务自毁时根 cap 随任务销毁，本片当时内核不回收无任何引用的用户 Segment，故
  每次崩溃泄漏 1 个 5 页 Segment 对象（5 页帧）。五窗口在 64 对象预算内通过；
  后继 [恢复路径 Segment 孤儿回收](2026-12-18-dg5-recovery-quota-reclaim.md)
  已在内核补零引用回收并回归本片与既有切片。
- 崩溃点控制面与自毁路径只在 `store-restart` feature 构建存在；默认客户端不发送
  请求 id/确认，Gate/驱动/LibOS 恢复、断电持久未在范围内。

## 阶段/profile 影响

不改变阶段 7 九轨退出条件或 profile 边界；不勾选 7-G。新增证据仅为受控 feature
镜像的 QEMU 窗口验证与 host 回调单测，不能替代组织级独立复核。

## 后继关系

补强 [DG-5 恢复契约](../specs/2026-12-04-dg5-recovery-protocol.md) 的注入矩阵与
[Store 进程重启报告](2026-12-18-dg5-store-restart-qemu.md)；与
[管理器重启客户端重连报告](2026-12-18-dg5-manager-recovery-qemu.md) 合并阅读时
须区分：本片崩溃点是 Store 任务替换（管理器存活），管理器死亡后重建仍由该片覆盖。
