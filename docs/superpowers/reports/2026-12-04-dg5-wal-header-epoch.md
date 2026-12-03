---
id: report-dg5-wal-header-epoch
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2c-2：段头实例代次发布（host 片）

## 结论与范围

补齐 DG-5-2c 登记的限制：`RequestLog::create`/`open` 在追加 `Instance` 记录后，
原地更新段头 `instance_epoch` 并重算 CRC32C。重开后段头代次与当前实例一致，
不再停留在格式化时的值。

顺序为“先追加 `Instance`、后更新段头”：若两步之间崩溃，日志仍保有已提交的实例
记录，下次重开按最大 epoch 续接并修复段头；不把未完成的启动当作成功。

本片不改请求表语义、不接线服务；DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery.rs` | `WalWriter::set_instance_epoch`：解析、改写并重编码段头 |
| `prima-runtime/src/recovery/requests.rs` | `create`/`open` 在 `Instance` 后发布段头代次；重开测试断言段头 epoch=2 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：33 passed / 0 failed | host |
| `cargo test --workspace` | PASS：1328 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

## 限制

1. **未接线**：服务仍未创建/持有 WAL 段。
2. **无并发写者**：段头更新与记录追加要求串行调用。
3. **崩溃窗口**：追加 `Instance` 后、写段头前崩溃会使段头短暂落后；重开自动修复，
   不承诺两步原子。

## 阶段/profile 影响

无默认镜像事件变化；DG-5 不关闭、不勾选 7-G。
