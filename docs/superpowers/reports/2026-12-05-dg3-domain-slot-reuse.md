---
id: report-dg3-domain-slot-reuse
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-limits
lifecycle: historical
updated: 2026-12-05
---

# DG-3：域槽回收复用修正报告

## 结论与范围

修复独立复核 minor：`device/quota.rs` 的域槽表只增不减，累计 16 个不同域后新域
恒返回 `DomainTableFull`，即使全部域在途用量为零。现在：

- `IoQuotaLedger` 在槽满时复用**全部维度在途用量为零**的闲置槽；`reclaim_domain`
  释放配额后该域立即成为可复用闲置槽。只有所有槽都有非零在途用量才是真正的
  `DomainTableFull`。
- 同一规则应用到 `NetworkQuota` 的 32 槽表（复用在途线字节/报文均为零的槽）。
- **stats 语义**：per-domain stats 在 `reclaim_domain` 后保留到该槽被复用；复用时
  旧域 stats 重置（`domain_stats(旧域) == None`），全局累计统计始终保留历史
  （含 `abandoned_requests`）。
- 公共 API 签名与 `admit`/`complete`/`fail`/`cancel`/`transfer_lease` 语义不变；
  只修正槽生命周期与 `DomainTableFull` 的触发条件。
- DMA/IRQ 新维度按 lead 冻结指令不在本片实现，未进入本树。

## 基线与输入

- 源码基线：`8168ce462a68ef2f2d2581b59bc6b0f2135c9251`。
- 隔离副本 `/tmp/dg3-freeze`（`git archive 8168ce4` + 本波 overlay）；不声称共享树
  整体通过。
- overlay SHA-256：
  - `prima-runtime/src/device/quota.rs` `3fb0664875173623e43f18db04dccd1b5962ec96cf8a548c5fa06f5f39c3a771`
  - `prima-runtime/src/device.rs` `50748aed102c3896ae6f682e1e4707f0345b678786c83e03df0397518771862b`
  - `prima-user/src/network.rs` `b27f090bf493b119fd71e60aa53214b9252fa6b7561c7cd4606a400624e52627`
  - `prima-runtime/tests/dg3_io_quota.rs` `02117cef82be5424a9567b471cc70cebf0ef237cc8e8b775a653ee74228851f0`
  - `prima-runtime/tests/dg3_network_quota_adapter.rs` `72eb2758566843ca7f2d737423cda7a1ac06258aa73a656d9c6346f16f52a8a7`

## 实现内容

| 路径 | 行为 |
|---|---|
| `IoQuotaLedger::slot_for` | 已有域 → 追加空槽 → 复用 `used` 全零的闲置槽；否则 `DomainTableFull` |
| `IoQuotaLedger::install_domain` | 仅在 `index == domain_count` 时增长计数；复用槽时重置 per-domain stats，全局统计不变 |
| `IoQuotaLedger::transfer_lease` | 接收域同样走 `slot_for`/`install_domain`，表满但有空闲槽时可转移 |
| `NetworkQuota::reserve` | 表满时复用 `wire_bytes == 0 && packets == 0` 的槽；修正复用时不误增 `domain_count` |
| `tests/dg3_io_quota.rs` | 新增 16 域用满→复用、全在途表满→`reclaim_domain` 后新域成功、stats 保留/重置反例 |
| `tests/dg3_network_quota_adapter.rs` | 新增 32 域用满→闲置复用反例 |

未改 `admit` 的全局/每域检查顺序、fail-stop 锁存、计量单位或块/网络适配接口。

## 命令与结果

在 `/tmp/dg3-freeze` 内执行，原始输出在 `/tmp/dg3freeze_tests3.log`、
`/tmp/dg3freeze_fmt2.log`、`/tmp/dg3freeze_clippy2.log`。

| 命令 | 结果 | 证据范围 |
|---|---|---|
| `cargo test -p prima-runtime -p prima-user` | PASS：runtime lib 133、dg3_io 11、network adapter 6、block adapter 4；prima-user 30，0 failed | host |
| `cargo fmt --all -- --check` | PASS | host |
| `cargo clippy -p prima-runtime -p prima-user --all-targets -- -D warnings` | PASS | host/编译 |
| `python3 scripts/docs.py self-test` | PASS | 文档 |

关键反例：

- 16 个域依次受理并完成 → 第 17 个域 `admit` 成功，`domain_count` 仍为 16；
  被复用槽的旧域 `domain_stats == None`，新域 stats 从零开始，`global_stats`
  保留 16 次完成。
- 16 个域各有一条在途租约 → 第 17 域 `DomainTableFull`；`reclaim_domain(1)` 后
  第 17 域成功；复用前旧域 stats 的 `abandoned_requests == 1` 可读，复用后旧域
  stats 消失、全局 abandoned 仍为 1。
- 32 个网络域依次预留并完成 → 第 33 个域预留成功，旧域用量视图消失。

## 限制

- 仅 host 证据，无 QEMU/内核接线。
- 域槽是固定数组；复用只解决“历史不同域累计”导致的假表满，不提高容量上限。
- per-domain stats 在槽复用后不可恢复；需要长期审计时必须依赖全局累计或外部记录。
- DMA/IRQ 维度按冻结指令留待后续，不在本树；CPU 时间配额仍无真实钩子。
- 未 commit、未 QEMU；不勾选 7-C，DG-3-4 未完成。

## 后继关系

本修正补强 [host 记账契约](../specs/2026-12-05-dg3-io-quota-host-model.md)的域槽生命周期，
不改变 [网络](../reports/2026-12-05-dg3-network-quota-service.md)与
[块](../reports/2026-12-05-dg3-block-quota-adapter.md)适配语义。冻结窗口内不再开新片。
