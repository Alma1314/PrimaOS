---
id: report-dg3-io-quota-host-model
kind: report
authority: scoped-implementation-and-validation
status: host-tests-pass-limits
lifecycle: historical
updated: 2026-12-05
---

# DG-3-4：磁盘/网络 I/O 配额 host 模型报告

## 结论与范围

在 `prima-runtime/src/device/quota.rs` 新增纯 host 的 I/O 配额账本，覆盖磁盘在途字节、
磁盘请求数、网络线字节、网络报文数四个维度，以及网络有效字节的单独记录。实现受理、
原子拒绝、完成结算、失败/取消退费、异常退出回收和显式转移；局部耗尽与全局 fail-stop
使用不同错误和锁存语义。

本文是 host 测试证据，**不是** DG-3-4、7-A/7-C 或生产计量的完成声明：没有内核接线、
设备完成点、DMA、QEMU、真实磁盘/网卡或 Lean 证据。契约见
[host 配额契约](../specs/2026-12-05-dg3-io-quota-host-model.md)；上位冻结口径见
[DG-3 配额契约](../specs/2026-12-03-dg3-quota-audit.md#后继冻结口径2026-12-04)。

## 基线与输入

- 源码基线：`8168ce462a68ef2f2d2581b59bc6b0f2135c9251`（master）。
- 工具链：仓库锁定 `nightly-2026-07-30`（`cargo 1.99.0-nightly (3efb1f477 2026-07-17)`）。
- 验证方式：共享工作树在验证期间被 DG-4 的 vfs `NodeId`/`FileObjectId` 未完成宽化
  暂时编译失败，故所有 host 命令改为 **隔离副本**：
  `git archive 8168ce4 | tar -x -C /tmp/dg3-io-quota`，再叠加下列 owned 文件。
  **不声称共享工作树整体通过。**
- overlay 文件与 SHA-256（隔离副本内复算一致）：
  - `prima-runtime/src/device/quota.rs`（新增）`a5ce65e994629cd08fc94af471f289b0f51d53339dd4983b6ede8a522d899e5d`
  - `prima-runtime/src/device.rs`（修改）`1886b257297dd5efe9686c2d7460d8d4d8c8fa8910231634f902d49e58d1c502`
  - `prima-runtime/tests/dg3_io_quota.rs`（新增）`77b4fb1fa166af8721f83d4ccb3ae09a64fd7de8e3da2570ce2c70563e3fa2ff`
  - `docs/superpowers/specs/2026-12-05-dg3-io-quota-host-model.md`、报告本文件
- 共享树中其它成员的未提交改动（`vfs/backend.rs`、`tests/dg5_crash_window.rs`、
  `scripts/*` 等）未触碰，也未进入隔离副本。

## 实现或审查内容

| 路径 | 行为 |
|---|---|
| `prima-runtime/src/device/quota.rs`（新增） | `IoQuotaLedger` 按域快照记账；`admit` 全维度原子预检；`complete` 按 `IoActual` 结算并退还；`fail`/`cancel` 各退费一次；`reclaim_domain` 回收异常退出；`transfer_lease` 校验接收域余量后原子转移，全局用量守恒 |
| 同上 | 内核域 0 跳过每域上限但仍计全局；`DomainExhausted`（不锁存）与 `GlobalExhausted`+`FailStopped`（锁存）区分；`DomainTableFull`/`LeaseTableFull` 明确为模型槽位限制而非设备配额 |
| `prima-runtime/src/device.rs` | 仅增加 `mod quota;` 与公开导出 |
| `prima-runtime/tests/dg3_io_quota.rs`（新增） | 10 项 host 反例 |

未建立第二套生产计数器：账本独立存在，未被任何服务或内核路径调用。Task/Capability/
映射页/Segment/IPC/Gate 仍由既有内核配额负责；磁盘空间属 DG-4。ABI 未改。

## 命令与结果

以下命令均在隔离副本 `/tmp/dg3-io-quota` 内执行，使用 `CARGO_NET_OFFLINE=true`；
原始输出留在 `/tmp/`（`dg3_iso_test.log`、`dg3_iso_clippy.log`、`dg3_iso_fmt.log`、
`dg3_iso_docs.log`）。

| 命令（cwd=`/tmp/dg3-io-quota`） | 本次结果 | 证据范围 |
|---|---|---|
| `cargo test -p prima-runtime` | PASS：lib 133 passed、0 failed；`dg3_io_quota` 10 passed、0 failed | host |
| `cargo fmt --all -- --check` | PASS：exit 0 | host |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings` | PASS：exit 0，无警告 | host/编译 |
| `python3 scripts/docs.py self-test` | PASS | 文档 |

共享工作树在并发 DG-4 改动期间曾出现 `cargo fmt --all` 与整包测试失败（vfs/backend
缺失、类型不匹配、DG-5/DG-4 测试未完成）；这些不属于本片，未修改或删除相关文件，
也不作为本片证据。隔离副本的上述结果是在基线 `8168ce4` 加本片 overlay 上取得的。

## 失败、反例与限制

host 反例（`tests/dg3_io_quota.rs`）：

1. 磁盘与网络四维独立扣费；短完成只结算实际字节；网络有效字节不占配额。
2. 单域耗尽只拒绝该域且不锁存 fail-stop，其它域继续，释放后原域恢复。
3. 全局耗尽锁存 fail-stop；释放后仍拒绝新请求，不把全局故障伪装为隔离成功。
4. 转移在接收域有余量时守恒全局用量；不足时双方账目不变；内核接收豁免本地上限；
   转移后的完成计入新归属域。
5. 异常退出一次回收全部在途租约并记 abandoned，不重复退费，两个域仍可继续。
6. 内核域超过每域上限仍可受理，但消耗全局。
7. 字节够而 IOPS 不够时整次请求拒绝，零部分扣费。
8. 实际量超过预留返回 `InvalidActual`，租约保持，随后可正常结算。
9. 报文上限与线字节上限相互独立。
10. 失败/取消各退费一次，二次操作返回 `UnknownLease`。

限制：

- 只有完成/失败/取消/域回收四种出口；没有“超时且无 DMA 完成”的静默不退状态。
- 未实现按物理周期的带宽/IOPS 补给与公平调度；当前是纯在途上限。
- 重传线量必须在准入时给出；`actual` 不得超过预留，超额重传需重新准入。
- 未提供借用/预留/跨域仲裁；多域仍可合计填满全局（与 DG-3 既有缺口一致）。
- 容量常量与每域数值仅为 host 反例，不是生产配置。
- 没有 QEMU、真实块/网卡、内核完成点或 Lean 模型证据。

## 阶段/profile 影响

- DG-3-4 未完成：仅 host 记账模型，未接 DRV-1/3 或 DRV/NET。
- 7-C 与 7-A 均不勾选；不修改阶段退出条件、`Prima OS 实现阶段.md` 或目录生成物。
- 不改变现有全局 fail-stop；不声称审计、CPU 时间配额或磁盘空间配额有新增实现。

## 后继关系

本片承接 [DG-3 后继报告](2026-12-04-dg3-remaining-quotas.md) 中“设备计量依赖 DRV”的
缺口，只固定服务侧单位/归属/状态机。生产接线、数值冻结与 QEMU/Lean 证据分别归
DRV-1/3（块）、DRV/NET（网络）、DG-4（磁盘空间）与 DG-3-5；修改单位、归属、转移
语义或全局/局部判据时必须重审本契约并重跑相应矩阵。
