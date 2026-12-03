---
id: report-dg5-restart-budget
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-4a：监督者重启预算状态机（host 片）

## 结论与范围

冻结 DG-5 监督者的重启预算并交付纯策略状态机：

- 默认最多 5 次重启；退避 10 ms 起翻倍、上限 1000 ms；总期限 10 s，从本轮
  首次失败起算；成功启动清零计数与期限。
- 每次重启发布新 epoch；epoch 耗尽 fail-closed（`EpochExhausted`），不回绕。
- 放弃原因区分 `RestartsExhausted`/`DeadlineExceeded`/`EpochExhausted`。

本片**不创建 Task、不持段、不与内核交互**；监督任务接线、管理器终止顺序与服务
恢复注入属后续片。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/supervisor.rs`（新） | `RestartPolicy`（默认值与上限归一）、`Supervisor`（`on_failure`/`on_success`/`running_epoch`/`restarts`）、`RestartDecision`、`GiveUpReason` |
| `prima-runtime/src/recovery.rs` | 导出监督策略类型 |

### 关键语义

- **期限起点**：本轮第一次失败的时间；成功启动重置，不跨成功累计。
- **检查顺序**：期限先于次数；`u32` epoch 用 `checked_add`，不静默回绕。
- **退避**：`base << 连续失败次数` 饱和乘法后取上限；左移次数封顶 31。
- **放弃后**：`running_epoch` 保持最后一次成功/发布的 epoch，不发布新绑定。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `backoff_doubles_caps_and_gives_up_after_the_restart_budget` | 10/20/25 ms 退避、次数耗尽放弃、放弃后 epoch 不变 |
| `total_deadline_is_measured_from_the_first_failure_in_the_streak` | 首次失败后 100 ms 触发 `DeadlineExceeded` |
| `a_successful_start_resets_the_streak_and_keeps_epochs_monotonic` | 成功后计数/期限重置，退避重新开始，epoch 递增 |
| `epoch_exhaustion_fails_closed_without_wrapping` | `u32::MAX` 时 `EpochExhausted`，不回绕 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：27 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1322 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：策略未接线任何镜像。

## 限制

1. **未接线**：无监督 Task、管理器重启、退避实际等待或持久段移交。
2. **默认值为暂定**：10 ms/1000 ms/5 次/10 s 未经机器测量；调整必须保持有界。
3. **时间来源由调用方提供**：本模块只接受单调毫秒；tick↔ns 与每核时间域统一
   仍属 DG-1 未决。
4. **单实例**：不支持多管理器并发；终止旧受管组件与双绑定防护未实现。
5. **监督者自身故障**不在自动恢复范围，未实现看护。

## 阶段/profile 影响

DG-5 的监督预算从契约数值变为可执行状态机，但没有接管任何服务；DG-5 不关闭、
不勾选 7-G，默认镜像无变化。

## 后继关系

- DG-5-4b：内核启动时建立最小外部监督任务并接线管理器重启。
- DG-5-4c：重复崩溃、预算耗尽与半发布注入。
- DG-5-2d-2：持久段由监督者持有并移交。
