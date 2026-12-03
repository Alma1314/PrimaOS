---
id: report-dg5-ack-retention
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-3c：确认水位与请求表项回收（host 片）

## 结论与范围

在请求表上落实客户端确认水位：

- `acknowledge(cookie, next_seq)` 按 cookie 单调记录水位，只回收 `seq < next_seq`
  的 `Complete`/`Unknown` 表项并释放槽位。
- 水位内仍有未结算请求（Admit/Effect）时整体拒绝（`BadState`），不部分回收。
- 回收后同一 cookie 的旧序号再受理返回 `Retired`，不执行；查询不再命中。
- 水位按 cookie 独立，仅存于本实例内存；服务重启后由客户端重连重新确认。

本片**不压缩 WAL 字节**、不实现 ACK 线协议或服务接线；段容量问题仍未解决。
DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/requests.rs` | `MAX_ACKNOWLEDGED_CLIENTS=16`、`RequestError::Retired`、`acknowledge`/`acknowledged`/`acknowledged_for`；`admit` 先拒绝已确认序号 |

### 关键语义

- **两个水位不同**：`watermark()` 是已受理最大序号 + 1（客户端续发点）；
  `acknowledged()` 是客户端确认的下一序号（可丢弃点）。
- **不半回收**：先校验水位内全部已结算，再统一改表；失败不释放任何槽位。
- **不持久**：重开后确认水位回到 1；客户端必须重新确认，否则旧记录仍在表中。
- **WAL 字节不回收**：段文件仍单调增长；压实/保留窗口另片。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `acknowledge_retires_completed_entries_and_rejects_reuse` | 回收 2 项、旧序号 `Retired`、新序号可受理 |
| `acknowledge_refuses_to_retire_unresolved_requests_atomically` | 水位内含未结算请求整体拒绝，状态与段长度不变 |
| `acknowledge_is_monotonic_and_scoped_per_cookie` | 水位回退 `Conflict`、按 cookie 隔离、已确认序号拒绝复用 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：38 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1333 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

## 限制

1. **未接线**：服务/客户端不发 ACK；水位只由 host 调用。
2. **不持久**：服务重启后确认状态丢失，依赖客户端重新确认；重开后旧条目仍在。
3. **表容量上限 16 个客户端水位**：超出返回 `TableFull`。
4. **WAL 未压实**：段满仍会先于表满发生；需要两段/压实与崩溃安全提交点。
5. **协议违规**：客户端确认后又查询/重试旧序号，服务返回 `NotFound`/`Retired`；
   这是显式失败，不是重复执行，但会丢失可观察结果。
6. **无并发写者**：调用方必须串行。

## 阶段/profile 影响

DG-5 的回收语义从契约变为可执行 host 状态机，但服务仍不记录请求；DG-5 不关闭、
不勾选 7-G。

## 后继关系

- ACK 线协议（客户端在完成/重连时上报确认水位）。
- 两段式压实与崩溃安全切换。
- Store bulk v2 路径接入 WAL 与水位。
