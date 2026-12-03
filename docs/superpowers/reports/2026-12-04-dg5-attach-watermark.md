---
id: report-dg5-attach-watermark
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-3b-1：非发布挂载与序号水位（host 片）

## 结论与范围

为服务重连补齐两个 host API：

- `RequestLog::attach(bytes)`：按段头实例代次重建请求表，**不追加 `Instance`、不改
  段头**；供同一实例内逐请求挂载。尾部不完整记录仍按 `WalWriter::open` 丢弃。
- `RequestLog::watermark(client_cookie)`：返回该客户端已受理最大序号 + 1；未知客户端
  返回 1；`u64::MAX` 饱和而不回绕。

这落实 DG-5 冻结的“服务从 WAL 恢复水位、客户端从水位续发”前置。线协议（OPEN 回复
携带水位）与客户端续发仍未实现，DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery/requests.rs` | `open` 抽出 `restore`；新增 `attach` 与 `watermark` |

### 关键语义

- **attach 不发布**：新记录沿用段头代次；服务需新 epoch 时必须走 `open`。
- **水位跨实例**：请求表重建包含旧实例记录，水位按 cookie 统计全部记录。
- **饱和**：序号耗尽返回 `u64::MAX`，调用方必须换新客户端实例，禁止回绕复用。
- `attach` 每次重扫整段，暂不保留长生命周期实例；服务接线时若成热点再优化。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `attach_rebuilds_without_publishing_or_moving_the_header` | 重建状态、段头 epoch 不变、`attach` 自身不写记录、新记录沿用段头代次 |
| `watermark_tracks_the_highest_sequence_per_client_cookie` | 多 cookie 水位、未知 cookie=1、`u64::MAX` 饱和、重开恢复 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：35 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1330 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

## 限制

1. **未接线**：服务未调用 `attach`/`watermark`；OPEN 回复尚无水位字段。
2. **线性扫描**：`attach` 与水位查询每次 O(n)。
3. **固定 16 项表**：无回收/压实。
4. **水位只覆盖已登记请求**：未 Admit 的客户端序号不可知，需客户端从已发布尾续发。
5. **旧同步协议/Gate 仍排除**。

## 阶段/profile 影响

无默认镜像事件变化；DG-5 不关闭、不勾选 7-G。

## 后继关系

- DG-5-2d-3b-2：OPEN 回复携带水位、客户端从水位续发。
- DG-5-2d-2b：服务内 WAL 适配器与 Store bulk v2 接线。
