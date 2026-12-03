---
id: report-dg5-batch-recovery
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-1：bulk v2 批恢复包装（host 片）

## 结论与范围

冻结并实现 DG-5 的首个服务接入单位：**一个 bulk v2 批是一个逻辑请求**，
`ClientRequestId = (client_cookie, batch sequence)`。

- 协议验证先于受理；非法批不写日志、不执行，仍返回 `EINVAL`。
- `Effect` 记录验证后的 4096 B 请求页，`Result` 记录执行后的完成页；回复只在
  `Result` 落段后发出。
- 同 id 且请求页一致的重试不执行第二次；仅 `Admit` 可执行一次；`Effect` 无
  `Result` 为 `Unknown`，多操作批不自动重放。
- `Result` 落段失败时副作用可能已发生，返回 `ResultNotRecorded`，不得回复成功。
- 结果来自旧实例且批内含 `OPEN` 时返回 `StaleHandle`（服务映射 `ESTALE`）；
  旧 fd 不复活，不含 `OPEN` 的历史结果仍可查询。

本片仍**未接线 Store 服务**：无段分配/移交、`QUERY` 线协议或崩溃注入；请求表
固定 16 项。Gate 请求因投递 wire 无稳定请求 id 显式排除。DG-5 不关闭、不勾选
7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/batch.rs`（新） | `execute_version_2`、`RecoveredBatch`、`BatchError`、`BULK_BATCH_OP`；先验证后受理，Effect/Result 记录请求/完成页 |
| `prima-runtime/src/recovery/requests.rs` | 请求表记录结果所属实例代次；`completed_epoch` 区分同实例重试与旧实例查询 |
| `prima-runtime/src/recovery.rs` | 导出批包装；模块文档更新 |

### 关键语义

- **Effect 先于执行**：副作用开始前请求页已落段；执行后写 `Result`。
- **不半写回复**：Result 落段失败时调用方收到错误，重试命中 `EffectPending`
  → `Unknown`。
- **句柄不可跨实例复活**：`OPEN` 的完成页在旧实例下不再作为可直接使用的 fd 返回。
- **重复提交页面**：客户端重试必须重新提交原请求页；完成页与请求页的哈希不同，
  参数不一致按 `Conflict` 拒绝，不做“同号合并”。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `duplicate_batch_hits_the_recorded_page_without_second_effect` | 首次执行；同实例重复提交返回既有完成页，`EXCL` 创建未被二次执行 |
| `open_batch_from_a_previous_instance_reports_a_stale_handle` | 旧实例完成且含 `OPEN` → `StaleHandle`，完成页保留历史状态 |
| `admitted_only_batch_is_executed_once_but_effect_pending_is_unknown` | 仅 Admit 可执行一次；Effect 无 Result → `Unknown` 且不执行 |
| `result_logging_failure_never_claims_success_and_retry_is_unknown` | 精确容量下 Result `Full`；副作用已发生但返回错误，重试 `Unknown` |
| `invalid_batch_is_not_admitted_or_executed` | 序号不符不写日志、不执行，请求表无该 id |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：23 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1318 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：包装未被服务调用，默认镜像事件不变。

## 限制

1. **未接线**：Store 的 bulk v2/异步路径仍直接调用 `bulk_exec`；无段分配、移交或
   服务崩溃注入。
2. **固定容量 16 项**：无回收/压实；长运行会先于段满耗尽表。
3. **批内部分副作用**：崩溃发生在批执行中途时按 `Unknown` 结算，不尝试回滚或
   逐操作对账；对账属 DG-5-3。
4. **请求页哈希**：客户端须保留并重发原请求页；完成页重发会被判为参数冲突。
5. **Gate 未覆盖**：投递 wire 无稳定请求 id，须先扩展协议。
6. **无 `QUERY` 线协议**：查询只在 host API 中可用。
7. **结果线性扫描**：每次查询重扫整段。

## 阶段/profile 影响

DG-5 从通用请求表推进到第一个可恢复服务操作单位，但服务仍未调用；DG-5 不关闭、
不勾选 7-G，默认镜像无变化。

## 后继关系

- DG-5-2d-2：Store 的 WAL 段分配/移交与容量。
- DG-5-2d-3：`QUERY` 协议编号、负载上限与客户端重连。
- DG-5-3：副作用对账与批内部分完成。
- Gate 投递请求 id 的 wire 扩展。
