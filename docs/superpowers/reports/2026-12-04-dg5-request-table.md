---
id: report-dg5-request-table
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2c：请求表重建与去重（host 片）

## 结论与范围

在 [DG-5-2b 写入器](2026-12-04-dg5-wal-writer.md) 之上实现 DG-5-1 重启恢复算法的
请求表部分：

- `RequestLog` 固定跟踪最多 16 个 `ClientRequestId`，按 Admit→Effect→Result 状态机
  写入 WAL；重复受理不写第二条记录，返回既有状态。
- 重开时扫描并重建状态：Admit 无 Effect 为可重放；Effect 无 Result 为 `Unknown`
  （可幂等重放后结算）；Result 为 `Complete`，只服务查询。
- `query` 输出 `Complete(status, payload)`/`InProgress`/`Unknown`/`NotFound`；结果
  负载直接从段借用，不复制进表。
- 扫描收紧：尾部**校验失败**的完整长度记录在其后未写区全零时同样按尾部丢弃并
  清零；其后仍有非零记录则仍 fail-closed。这是 DG-5-1“尾部不完整/校验失败整体
  丢弃”的实现补齐，DG-5-2a 当时只覆盖不完整尾部。

本片仍**不接线服务**：无段分配、持久介质、`QUERY` 协议编号或客户端重连；请求表
容量固定，满即拒绝新请求。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/requests.rs`（新） | `RequestLog`、`RequestState`、`AdmitOutcome`、`QueryResult`、`RequestError`；`create`/`open`/`admit`/`effect`/`complete`/`unknown`/`state`/`query` |
| `prima-runtime/src/recovery.rs` | `pub mod` 形态接入；`WalWriter::bytes` 只读访问；`scan` 对尾部校验失败按尾丢弃（`declared_record_len`） |

### 关键语义

- **去重**：重复 `ClientRequestId` 且 op/参数一致时不追加记录，返回既有状态；参数
  不同返回 `Conflict`。客户端重试应由 `admit`/`query` 命中结果，而不是再次
  `complete`。
- **不盲重放**：`Unknown` 只允许从 `EffectPending` 进入；仅有 Admit 的请求应安全
  重放，不得标记未知。已完成请求拒绝再次结算。
- **表满不半写**：容量检查在追加之前；`TableFull` 时段长度不变、不得留下部分记录。
- **重开必发新实例代次**：扫描后追加 `Instance`（前代次与下一序号），再接受请求。
- **损坏边界**：Effect/Result 找不到对应 Admit 即 `Corrupt`；尾部可丢弃，中部一致
  性错误不截断、不格式化。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `reopened_log_dedupes_and_returns_the_recorded_result` | 重开重建 Complete、重复受理返回既有状态、参数不同 Conflict、代次递增、查询读回结果 |
| `effect_without_result_reopens_as_unknown_and_can_be_settled` | Effect 无 Result → `Unknown`；同内容幂等重放后结算为 Complete |
| `corrupted_result_tail_reverts_to_the_last_committed_state` | 尾部 Result 校验失败按尾丢弃，状态回退到 EffectPending，查询 `Unknown` |
| `duplicate_admit_and_full_table_do_not_append_records` | 重复受理与表满均不改变段长度，表满返回 `TableFull` |
| `unknown_requires_an_effect_record` | Admit 状态调用 `unknown` 为 `BadState` 且不写记录；Effect 后可 Unknown |
| `unadmitted_effect_is_reported_as_corruption` | 日志出现无 Admit 的 Effect 时重开 fail-closed |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：18 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1313 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：模块未被镜像中的服务调用，默认镜像事件不变。

## 限制

1. **未接线**：无服务调用、段分配、持久介质或客户端 `QUERY` 协议。
2. **固定容量**：16 项请求后拒绝新请求；无回收/压实/保留窗口，长运行会先于段满
   耗尽表。
3. **结果查询线性扫描**：每次 `query` 重扫整段；段增大后需索引或结果缓存。
4. **无并发写者**：调用方必须串行；未实现锁或段所有权仲裁。
5. **代次发布未更新段头**：只在日志追加 `Instance`，段头 `instance_epoch` 仍是
   格式化时的值；监督者/服务接线时决定是否原地更新。
6. **查询语义未冻结到线协议**：`InProgress` 的有界等待、错误码与负载上限待
   DG-5-2d。

## 阶段/profile 影响

DG-5 从编码/追加扩展到可重建请求表，但仍未被任何服务使用；DG-5 不关闭、不勾选
7-G，默认镜像无变化。

## 后继关系

- DG-5-2d：Store 接入、独立 WAL 段分配/移交、`QUERY` 协议与客户端重连。
- DG-5-3：副作用对账与 `Unknown` 出口。
- 压实/保留窗口与结果缓存；并发写者与段所有权。
