---
id: report-dg4-pvfs-backend-host
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# 波次 2A：PVFS 后端适配与 `OpenFiles` 兼容 host 报告

## 结论与范围

为 DG-4 的 [`FileBackend`](../specs/2026-12-05-dg4-backend-interface.md) 增加 PVFS 适配层
`PvfsBackend<S: Storage>`，并证明它与现有 `OpenFiles` 数据路径语义一致：

- 身份：`NodeId` ↔ `BackendObjectId` 显式映射；旧实例代次 `Stale`；
- `open`/`close` 的 `open_refs` 增删与孤儿回收与 `OpenFiles` 相同；
- 读写在目录/符号链接/`/dev/null` 上的错误与完成语义不变；
- 同一初始镜像经 `OpenFiles` 与 `BackendFiles<PvfsBackend>` 执行同样的
  open/write/seek/read/close，最终镜像逐字节一致；
- host 覆盖短读（EOF）、容量失败、存储失败、重开换代次、独立 OFD 游标与引用上限。

这是 host 证据：**未接 Store**、未改默认路径、无 RedoxFS、真实磁盘、持久化、`fsync`
或断电一致性；DG-4 不关闭，不勾选 7-F/7-A。

## 基线与 overlay

- 源码基线：`8168ce4`（master）；共享树含其他成员在途改动。
- 隔离副本：`git archive 8168ce4 | tar -x -C /tmp/dg4-backend-iso`，叠加波次 1 与本片
  owned 文件及 lead 的两处跨 crate 集成补丁。本片 overlay sha256：

```text
efe6b2d2829fd7cb9281112e0a78d24e300b8eb8c96cf7c5369f7a106ebf13dd  prima-runtime/src/vfs.rs
e5d52a4f42c58b0db47af206dae7893e6d301e5764bcb645af00b1534a3ea407  prima-runtime/src/vfs/backend.rs
737165a2be063f5d614e058fbd537b10541dcdb6f944f460a098734f846789eb  prima-runtime/src/vfs/handles.rs
d19a1128c7b86297fa240c8f5372302c56afb97313e2ca950b14140f30a47891  prima-runtime/src/vfs/pvfs.rs
a2a9318b97cdffeff952e127faebdf2ce6feff50466ec111654803ec7e58699e  prima-runtime/src/vfs/tests.rs
657e0191a5152d078e861152cdf1711e5862f0cf6d399993bde9dd619f70e3da  prima-runtime/tests/dg4_backend.rs
977372b19eca7096a99987bac09bcc340166604625414c32ba6906fbca118c58  prima-runtime/tests/dg4_pvfs_backend.rs
```

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/vfs/pvfs.rs`（新） | `PvfsBackend`：`FileBackend` 的 PVFS 实现；`new`/`mount`/`storage(_mut)`/`into_storage`/`epoch` |
| `prima-runtime/src/vfs/backend.rs` | `BackendFiles::seek`（绝对游标）、`into_backend`（仅在无未关闭 OFD 时取回后端，否则退回本表） |
| `prima-runtime/src/vfs.rs` | 导出 `PvfsBackend` |
| `prima-runtime/tests/dg4_pvfs_backend.rs`（新） | 7 项 host 测试 |

语义映射：

- `identity`：`vfs::metadata`；已回收槽 `NoEnt`；越界对象号 `NoEnt`，不截断。
- `open`：`open_refs` 饱和 → `TooManyOpen`，失败不改节点（与 `finish_open` 一致）。
- `read`/`write`：复用 `vfs::read`/`vfs::write`；**目录读/写返回 `BadHandle`**（与
  `OpenFiles` 一致）、符号链接读 `Invalid`、直接写 `NotDir`、`/dev/null` 读 `0`、写丢弃
  并报告全长。较早版本曾返回 `NotDir`，最终复核已对齐并用 host 反例覆盖。
- `close`：减引用，`ORPHAN_PARENT` 且归零时转 `FREE_PARENT` 并清空内容。
- PVFS 存储是“全写或不变”，不产生部分写；容量不足 `NoSpace`、存储失败 `Io`，
  均不报告完成量。多步压实/搬迁中途失败可能已改动镜像，不外推为存储级原子性。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `pvfs_backend_matches_open_files_open_write_read_close` | 同镜像经 `OpenFiles` 与 `BackendFiles<PvfsBackend>` 执行同样操作，最终字节逐字相等；两种身份表示同号 |
| `pvfs_backend_short_read_at_eof_reports_partial_then_zero` | 短读返回实际字节，EOF 返回 0，游标停在末尾 |
| `pvfs_backend_storage_failure_does_not_report_completion_or_move_cursor` | 内容区写失败 → `Io`；游标/节点大小/内容不变，不伪装短写 |
| `pvfs_backend_capacity_failure_is_explicit_nospace` | 超容量 → `NoSpace`，游标不变，读仍是空 |
| `pvfs_backend_reopen_epoch_rejects_old_identity_without_hitting_same_number` | 重开换代次 + 回收旧引用；旧身份 read/write/close 全 `Stale`；新代次同号对象正常 |
| `pvfs_backend_two_ofds_keep_independent_cursors` | 同一对象两个 OFD 独立游标 |
| `pvfs_backend_open_reference_limit_matches_open_files` | 255 个引用后第 256 个 → `TooManyOpen` |

## 命令与结果

均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime`（共享树） | PASS：lib 135、dg3 10、dg4_backend 8、dg4_pvfs_backend 7、dg5 15 | host |
| `cargo test -p prima-runtime`（隔离副本） | PASS：lib 133、dg4_backend 8、dg4_pvfs_backend 7 | host |
| `rustfmt --edition 2024 --check <owned 7 files>` | PASS（exit 0） | host |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings`（隔离副本，含下述 bulk_exec 一行） | PASS | host |
| `cargo check --workspace`（隔离副本，含 lead 两处补丁 + bulk_exec 一行） | PASS | 构建 |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings`（共享树） | **FAIL**：`bulk_exec.rs:247` `useless_conversion`（owned 外） | host |

## 失败历史与未闭合项

- 共享树的 clippy 仍被 `prima-runtime/src/bulk_exec.rs:247`
  `u32::from(info.id)` 阻断（`NodeId = u32` 后成为无操作转换）；建议改为
  `info.id.to_le_bytes()`。该文件不在本片 owned 内，未修改；隔离副本应用后 clippy PASS。
- 隔离副本首次 `cargo check -p prima-user` 曾分别暴露 `libos/linux/src/linux.rs:793`
  与 `prima-user/src/service.rs` 的 u8/u32 不匹配；lead 已在共享树修复，本片未回退。

## 限制

1. **未接 Store**：默认路径仍是 `OpenFiles` 直接操作 `vfs`；`PvfsBackend` 只在测试中使用。
2. **无 RedoxFS/真实磁盘**：适配器只覆盖 PVFS RAM 镜像。
3. **无持久化/`fsync`/断电**：完成量只表示镜像内可见。
4. **不产生短写**：PVFS 的“全写或不变”是后端实现选择；短写语义由 `BackendFiles` 与
   故障注入后端见证，不等同于真实设备部分完成。
5. **无并发/多实例**：host 单线程。
6. **路径/授权不在后端**：适配层只接收已解析对象号。

## 后续修订（同窗口最终复核）

- 目录读/写错误由 `NotDir` 对齐为 `BadHandle`，与 `OpenFiles` 一致；符号链接与 null 行为
  已补 host 反例。
- `BackendFiles::into_backend` 现仅在无未关闭 OFD 时返回后端，否则退回本表；
  代次切换改用 `PvfsBackend::bind_instance` + `recover_open_files`。
- 最终 overlay 哈希、测试数量与命令结果以
  [波次 3 报告](2026-12-05-dg4-backend-ops-host.md)为准。

## 阶段/profile 影响

为 R2 提供可替换的数据路径适配点，但 Store 接线、默认后端切换与持久化未做：DG-4 不关闭，
不勾选 7-F/7-A，不改变 P2/P3 复核状态。QEMU、全量与提交由 lead 串行执行。
