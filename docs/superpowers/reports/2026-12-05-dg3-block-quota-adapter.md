---
id: report-dg3-block-quota-adapter
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-limits
lifecycle: historical
updated: 2026-12-05
---

# DG-3-4：块 I/O 配额适配接口报告

## 结论与范围

在 `prima-runtime/src/device/quota.rs` 增加 `IoQuotaLedger::admit_block` 与
`settle_block`，把块请求的提交、短完成、失败/取消、设备复位回收映射到既有 host
账本；新增 4 项 host 反例。未修改 `prima-user/src/blk_probe.rs` 或任何驱动/内核路径。

本报告同时给出把适配接口接到块服务的精确建议；接线本身和 QEMU 证据由 lead 决定。
契约见 [服务适配契约](../specs/2026-12-05-dg3-io-quota-service-adapters.md)。

## 基线与输入

- 源码基线：`8168ce462a68ef2f2d2581b59bc6b0f2135c9251`。
- 隔离副本 `/tmp/dg3-wave2`（`git archive 8168ce4` + 本波次 overlay），共享树并发改动
  不进入证据；不声称共享树整体通过。
- overlay 文件 SHA-256：
  - `prima-runtime/src/device/quota.rs` `344ab1b4bf41c77c1c5ad2699606fb437e3e3168e69676c43474c7162c67356d`
  - `prima-runtime/src/device.rs` `50748aed102c3896ae6f682e1e4707f0345b678786c83e03df0397518771862b`
  - `prima-runtime/tests/dg3_block_quota_adapter.rs` `b76cce27fd0f74a7d37d9f2a4c902da0ef910d953017f148aaff85e42703f215`
  - 同波次网络文件另见 [网络报告](2026-12-05-dg3-network-quota-service.md)。
- 工具链 `nightly-2026-07-30`。

## 实现内容

```rust
pub enum BlockIoOutcome { Completed(u64), Failed, Cancelled }

impl IoQuotaLedger {
    pub fn admit_block(&mut self, domain: u64, bytes: u64) -> Result<IoLease, IoQuotaError>;
    pub fn settle_block(&mut self, lease: IoLease, outcome: BlockIoOutcome) -> Result<(), IoQuotaError>;
}
```

- `admit_block` 等价于 `admit(domain, IoRequest::disk(bytes))`：在途磁盘字节加 `bytes`，
  请求数加 1，域在提交时快照。
- `Completed(actual)` 走 `complete`：`actual` 不得超过预留，短完成只结算实际量；
  超过返回 `InvalidActual` 且租约保持。
- `Failed`/`Cancelled` 走 `fail`/`cancel`：释放预留，不结算字节；二次结算
  `UnknownLease`。
- 设备复位/超时且无 DMA 完成时不调用 `settle_block`；用 `cancel` 或
  `reclaim_domain` 显式回收，保持“超时未 DMA 不静默退费”。
- 所有全局/局部/latch 语义沿用 `IoQuotaLedger`，未新增第二套计数器。

## 命令与结果

在 `/tmp/dg3-wave2` 内执行，原始输出在 `/tmp/dg3w2_final_tests.log` 等。

| 命令 | 结果 | 证据范围 |
|---|---|---|
| `cargo test -p prima-runtime -p prima-user` | PASS：`dg3_block_quota_adapter` 4 passed、0 failed；其余同波次测试全过 | host |
| `cargo fmt --all -- --check` | PASS | host |
| `cargo clippy -p prima-runtime -p prima-user --all-targets -- -D warnings` | PASS | host/编译 |
| `python3 scripts/docs.py self-test` | PASS | 文档 |

块适配 4 项反例：短完成只结算实际字节；失败/取消各退费一次；超预留拒绝且状态不变；
设备复位按域回收全部在途请求后两域都可重新提交。

## 接线建议（未执行，行号以报告时点为准）

`prima-user/src/blk_probe.rs`（DRV-3 成员仍在改动，行号可能漂移；以下按函数定位）：

1. **提交点**：`submit_request`（约 943）在 `queue.submit_chain_mixed`（约 970）与
   `notify` 之前，按认证客户端域调用
   `ledger.admit_block(domain, 16 + Σdata.len + 1)`；准入失败则不提交、不通知，返回
   服务层 `ENOSPC`。若链提交随后失败，调用 `settle_block(lease, Cancelled)`。
   `drive_queue`（约 659）的 `submit_chain_mixed`（约 736）与 `submit_read`（约 1022）
   同理。
2. **完成点**：`await_completion`（约 1203）返回 `Done { len, status }` 时，
   `status == 0` 用 `Completed(actual)`；`actual` 读请求取设备写回长度，写请求取已提交
   数据长度（不能用写完成常为 0 的 `used.len`）。`status != 0` 用 `Failed`。
3. **复位/超时**：`exercise_timeout_and_reset`（约 1233）在 `queue.reset` 成功后，对
   该队列全部在途租约 `Cancelled`，或按服务域 `reclaim_domain`；固定预算
   `Timeout` 无设备完成时不退费，等拆除路径回收。
4. **归属**：域取已认证的客户端/Process cookie 并在提交时快照；完成路径不按当前
   Task 重新推导。
5. **容量**：每块服务实例一个账本；不要与网络服务的 `NetworkQuota` 共用。

未修改 `blk_probe`；以上仅为建议，具体错误映射与配额数值需 DRV-3/块服务裁决。

## 限制

- 只有 host 账本测试；无真实 virtio-blk 提交/完成、DMA、超时或 QEMU 证据。
- 没有生产数值、每域容量或持久化配额。
- 未覆盖多请求队列并发下的租约跟踪；接线时必须给每条在途请求保存 `IoLease`。
- 磁盘已分配块（DG-4）与文件系统提交语义不在本适配内。
- 不勾选 7-C；DG-3-4 未完成，未提交。

## 后继关系

本报告与[网络服务接线报告](2026-12-05-dg3-network-quota-service.md)同属 DG-3-4 服务
路径；生产接线依赖 DRV-1/3（块）与数值裁决，修改单位、完成点或复位回收语义时必须
重审契约并重跑矩阵。
