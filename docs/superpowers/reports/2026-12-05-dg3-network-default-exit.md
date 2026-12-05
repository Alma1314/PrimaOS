---
id: report-dg3-network-default-exit
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-limits
lifecycle: historical
updated: 2026-12-05
---

# DG-3：网络服务默认退出语义修正报告

## 结论与范围

修复 lead 最终复核 minor：`prima-user/src/network.rs::release_owner` 在配额禁用时也会
清除在途 `sending`，改变了 `Network::new()` 的默认进程退出语义。现在只有
`NetworkCharge::is_active()` 为真的预留才会在 `release_owner` 中被释放并清除
`sending`；配额禁用路径与既有行为一致（在途发送仍由 `drop_client`/`SENDTO_END`
处理）。

未改公共 API、配额启用路径的收费点或其它服务。仅 host 测试；无 QEMU/commit。

## 基线与输入

- 源码基线：`8168ce462a68ef2f2d2581b59bc6b0f2135c9251`。
- 隔离副本 `/tmp/dg3-final`（`git archive 8168ce4` + 本波 overlay）；不声称共享树
  整体通过。
- overlay SHA-256：
  - `prima-user/src/network.rs` `dca5400f87d438a04faaff8600b07fcdb79d03453130df965362da93305266e5`
  - `prima-runtime/src/device/quota.rs` `3fb0664875173623e43f18db04dccd1b5962ec96cf8a548c5fa06f5f39c3a771`
  - `prima-runtime/src/device.rs` `50748aed102c3896ae6f682e1e4707f0345b678786c83e03df0397518771862b`
  - 测试文件同 [域槽复用报告](2026-12-05-dg3-domain-slot-reuse.md)。

## 实现内容

| 路径 | 行为 |
|---|---|
| `Network::release_owner` | 仅 `send.charge.is_active() && domain == cookie` 时 `quota.release` 并清 `sending` |
| 配额禁用路径 | 不触碰 `sending`；既有 owner/socket 清理与 `reclaim` 不变 |
| 配额启用路径 | 仍在进程退出时回收该域在途预留，避免泄漏 |

新增测试：

- `quota_disabled_process_exit_keeps_existing_staging_semantics`：`Network::new()` 下
  BEGIN 后在途发送仍存在，`release_owner` 不清除；随后 DATA/END 仍可正常完成，
  配额全局在途保持 `(0, 0)`。
- 既有 `process_exit_and_client_drop_release_staged_network_charge` 增加断言：
  启用配额时 `release_owner` 回收后 `sending` 被清除。

## 命令与结果

在 `/tmp/dg3-final` 内执行，原始输出在 `/tmp/dg3final_tests.log` 等。

| 命令 | 结果 | 证据范围 |
|---|---|---|
| `cargo test -p prima-runtime -p prima-user` | PASS：runtime lib 133、dg3_io 11、network adapter 6、block adapter 4；prima-user 31，0 failed | host |
| `cargo fmt --all -- --check` | PASS | host |
| `cargo clippy -p prima-runtime -p prima-user --all-targets -- -D warnings` | PASS | host/编译 |
| `python3 scripts/docs.py self-test` | PASS | 文档 |

## 限制

- host 证据；无 QEMU、真实网络或服务管理器接线。
- 配额禁用时进程退出仍不主动清除在途 `sending`（沿用既有服务语义）；若未来要求
  退出即清，需要单独契约并更新默认行为证据。
- 未 commit；不勾选 7-C，DG-3-4 未完成。

## 后继关系

本修正补强[网络服务接线报告](2026-12-05-dg3-network-quota-service.md)的默认路径承诺，
不改配额启用语义。冻结窗口内不再开新片。
