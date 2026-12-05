---
id: report-dg3-network-quota-service
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-limits
lifecycle: historical
updated: 2026-12-05
---

# DG-3-4：原生网络服务按域配额接线报告

## 结论与范围

在 `prima-user/src/network.rs` 的原生 UDP 服务路径接入按 Process 域的网络线字节/报文
配额。配额默认禁用，`Network::new()`、`servicemgr` 的默认构造、线协议和冻结启动事件
均不变；调用方通过 `Network::with_network_quota(limits)` 显式启用。

host 测试覆盖四个要求场景：单域耗尽隔离、跨域持续进展、完成/释放后恢复、全局耗尽
拒绝但**不锁死无关域**。没有真实网卡或 QEMU 证据，不勾选 7-C。契约见
[服务适配契约](../specs/2026-12-05-dg3-io-quota-service-adapters.md)。

## 基线与输入

- 源码基线：`8168ce462a68ef2f2d2581b59bc6b0f2135c9251`。
- 共享工作树有其他成员的并发改动，全部 host 命令在隔离副本
  `/tmp/dg3-wave2`（`git archive 8168ce4` + 下列 overlay）执行；不声称共享树整体通过。
- overlay 文件 SHA-256：
  - `prima-user/src/network.rs` `b27f090bf493b119fd71e60aa53214b9252fa6b7561c7cd4606a400624e52627`
  - `prima-runtime/src/device/quota.rs` `344ab1b4bf41c77c1c5ad2699606fb437e3e3168e69676c43474c7162c67356d`
  - `prima-runtime/src/device.rs` `50748aed102c3896ae6f682e1e4707f0345b678786c83e03df0397518771862b`
  - `prima-runtime/tests/dg3_io_quota.rs` `77b4fb1fa166af8721f83d4ccb3ae09a64fd7de8e3da2570ce2c70563e3fa2ff`
  - `prima-runtime/tests/dg3_network_quota_adapter.rs` `95b15f48f6b926d3fbea62feba73fe87bf1832af7fabbf3cb190dd4da8fbee24`
  - `prima-runtime/tests/dg3_block_quota_adapter.rs` `b76cce27fd0f74a7d37d9f2a4c902da0ef910d953017f148aaff85e42703f215`
- 工具链 `nightly-2026-07-30`。

## 实现内容

| 路径 | 行为 |
|---|---|
| `prima-runtime/src/device/quota.rs` | 新增 `NetworkQuota`/`NetworkCharge`/`NetworkQuotaUsage`：32 域紧凑账本，只有网络线字节/报文两维；全局检查先于每域；禁用态空操作 |
| 同上 | 全局耗尽只拒绝本次预留，不锁存进程级 fail-stop；错误仍区分 `GlobalExhausted`/`DomainExhausted` |
| `prima-user/src/network.rs` | `Network` 增加默认禁用的 `quota`；`Sending` 保存 `NetworkCharge` |
| 同上 | `SENDTO_BEGIN` 在自动 bind 前按 `self.owners[owner]`（Process cookie）预留 `len` 线字节 + 1 报文；拒绝返回 `ENOSPC` 且无发送状态 |
| 同上 | `SENDTO_END` 入队即完成并结算；短数据/队列满/无接收者释放预留 |
| 同上 | `drop_client`、`release_owner` 释放在途发送预留；新增 opt-in 构造与只读访问器 |

未改 `servicemgr.rs`、内核、ABI 或其它服务。接收方向不收费：同一报文不重复计入
全局量，真实 NET 的收发分向计费留待后续。

## 命令与结果

在 `/tmp/dg3-wave2` 内执行，原始输出在 `/tmp/`（`dg3w2_final_tests.log`、
`dg3w2_clippy.log`、`dg3w2_fmt.log`）。

| 命令 | 结果 | 证据范围 |
|---|---|---|
| `cargo test -p prima-runtime -p prima-user` | PASS：runtime lib 133、dg3_io 10、network adapter 5、block adapter 4；prima-user lib 30，0 failed | host |
| `cargo fmt --all -- --check` | PASS | host |
| `cargo clippy -p prima-runtime -p prima-user --all-targets -- -D warnings` | PASS：exit 0 | host/编译 |
| `python3 scripts/docs.py self-test` | PASS | 文档 |

`prima-user` 的 30 项中含本片 4 项网络配额测试：

- `network_quota_is_opt_in_and_disabled_by_default`
- `per_domain_network_quota_isolates_cross_domain_progress_and_recovers`
- `global_network_quota_exhaustion_does_not_lock_unrelated_domains`
- `process_exit_and_client_drop_release_staged_network_charge`

## 接线建议（未执行）

`prima-user/src/servicemgr.rs:560` 当前为 `let mut net = NetState::new();`。数值冻结后
可改为：

```rust
let mut net = NetState::with_network_quota(prima_runtime::device::IoQuotaLimits::new(
    [0, 0, PER_DOMAIN_WIRE_BYTES, PER_DOMAIN_PACKETS],
    [0, 0, GLOBAL_WIRE_BYTES, GLOBAL_PACKETS],
));
```

`PER_*`/`GLOBAL_*` 尚未冻结；默认 `new()` 保持现状。`Network` 是管理器栈上的局部值，
本片为其增加约 2 KiB（配额表约 1.4 KiB + 18 个发送回执约 0.6 KiB）；管理器栈为 8 页，
**必须由 lead 在 QEMU 中确认无栈溢出**，host 测试不能证明栈预算。

## 限制

- 无真实网卡、协议栈、重传、背压或 QEMU 证据；线字节只是内存数据报应用长度。
- 全局策略是服务局部的不锁存拒绝，与内核面向账本的锁存 fail-stop 不同；若组织级
  要求网络服务也停机，需显式裁决。
- 局部/全局在线上都映射 `ENOSPC`；区分只在适配器错误与用量统计中可见。
- 未计接收方向、共享缓冲内存或跨请求重传；多域仍可合计填满全局。
- 未提交、未 QEMU；不勾选 7-A/7-C，DG-3-4 未完成。

## 后继关系

本报告承接 [DG-3 host 记账](2026-12-05-dg3-io-quota-host-model.md)，与
[块适配报告](2026-12-05-dg3-block-quota-adapter.md)同属服务接线波次。真实网络接线
依赖 DRV/NET 与数值裁决；修改归属、收费点或全局策略时必须重审契约并重跑矩阵。
