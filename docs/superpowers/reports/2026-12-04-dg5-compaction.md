---
id: report-dg5-compaction
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-3d：WAL 段压实（host 片）

## 结论与范围

新增 `RequestLog::compact_into(target)`：把当前仍在请求表中的记录重建到独立的
目标段，丢弃已确认/已回收的请求，保留 Admit/Effect/Result 顺序与结果负载。

- 源段不变；目标段用当前实例代次重建（含一条 `Instance`）。
- 已从表中回收的 `ClientRequestId` 不再写入目标段。
- `Admitted`/`EffectPending`/`Complete`/`Unknown` 均保留并可继续结算/查询。
- 目标容量不足返回 `WalError::Full`，目标段可能已部分写入，调用方不得使用。
- `scan_segment` 调整为扫描 `min(segment_bytes, buffer_len)`：缓冲区可大于声明
  容量（整块内存），也可小于容量（流式/测试），不再因整块缓冲大于段容量拒绝。

本片**不含段切换/崩溃安全提交点、自动触发或服务接线**；调用方必须自行保证目标
段完整后再发布。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/requests.rs` | `compact_into`、`tracks` 辅助 |
| `prima-runtime/src/recovery.rs` | `scan_segment` 按声明容量与实际缓冲的较小者扫描 |

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `compaction_drops_acknowledged_records_and_keeps_the_rest` | 已确认记录丢弃；Complete 结果负载保留；未结算 Admit 保留；目标更短 |
| `compaction_preserves_effect_pending_and_allows_settlement` | Effect 无 Result 保留为 Unknown，可在新段继续结算 |
| `compaction_to_a_small_target_fails_without_touching_the_source` | 小目标 `Full`，源段长度与查询结果不变 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：41 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1336 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：服务仍未调用压实；默认镜像无变化。

## 限制

1. **无原子切换**：目标段写完前不可发布；两段切换、提交标记与崩溃恢复未实现。
2. **不自动触发**：何时压实、保留哪些请求由调用方决定；当前保留整个请求表。
3. **确认水位未持久**：重开后近似“全保留”；回收效果依赖客户端重新确认。
4. **容量预检非原子**：部分写入失败时目标段作废，源段不受影响。
5. **无并发写者**：源与目标均须串行。
6. **未接服务**：Store 尚未记录请求，故压实未进入镜像路径。

## 阶段/profile 影响

DG-5 的 WAL 字节回收从“仅表项”推进到可重建目标段，但段切换与崩溃安全未完成；
DG-5 不关闭、不勾选 7-G。

## 后继关系

- 两段式压实 + 提交/切换协议与崩溃注入。
- 服务在段满前按确认水位触发压实。
- Store bulk v2 接入 WAL 后联调。
