---
id: report-dg5-client-query
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-3a：客户端查询决策（host 片）

## 结论与范围

冻结服务重连后的客户端查询决策，并交付纯函数 `decide`：

| 查询结果 | 决策 |
|---|---|
| `Complete` | 返回既有结果 |
| `InProgress` | 有界等待后再次查询 |
| `Unknown` | 幂等操作以同一 id 重试；非幂等放弃，交上层裁决 |
| `NotFound` | 仅从未发送过该请求时重试；已发送过则放弃 |

本片不改线协议、不实现 `QUERY` 编号或客户端重连；`decide` 未被服务或客户端调用。
DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/client.rs`（新） | `ClientAction`（`Return`/`WaitBounded`/`RetrySameRequest`/`Abandon`）、`decide` |
| `prima-runtime/src/recovery.rs` | 导出决策入口 |

### 关键语义

- **查询不等于重放**：`InProgress` 不得触发并发重放；`Unknown` 只对幂等操作允许
  同 id 重试。
- **保留窗口错误**：已发送请求的 `NotFound` 不是“未执行”，而是保留窗口被越过；
  自动重试会破坏去重保证。
- **旧句柄不复活**：本函数只决定请求层动作；客户端仍须重新解析名字、取得新授权，
  旧 fd/句柄不得复用。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `completed_results_are_returned_and_in_progress_never_replays` | Complete → Return；InProgress → WaitBounded |
| `unknown_is_retried_only_for_idempotent_requests` | 非幂等 Unknown → Abandon；幂等 → RetrySameRequest |
| `not_found_depends_on_whether_the_request_was_ever_sent` | 未发送 → 重试；已发送 → Abandon |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：33 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1328 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：决策未接入客户端或服务。

## 限制

1. **未接线**：无 `QUERY` 协议编号、负载上限或客户端运行时调用。
2. **幂等性由调用方声明**：本模块不推断操作是否幂等；声明错误会破坏保证。
3. **有界等待数值未冻结**：等待上限/重试次数留给客户端协议。
4. **不覆盖撤销/重启**：旧授权与旧句柄仍按 DG-2 重新授权。
5. **`NotFound` 依赖客户端如实记录是否发送过**；伪造状态不在保证内。

## 阶段/profile 影响

DG-5 的查询决策从契约变为可执行纯函数，但无协议接线；DG-5 不关闭、不勾选 7-G。

## 后继关系

- `QUERY` 协议编号、负载上限与服务侧实现。
- 客户端重连运行时与同 id 重试的端到端 QEMU 证据。
