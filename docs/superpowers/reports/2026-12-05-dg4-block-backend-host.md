---
id: report-dg4-block-backend-host
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# 波次 2B：块传输形状后端 witness host 报告

## 结论与范围

用**测试替身**（固定块大小的内存“设备” + 块进度后端）见证 `FileBackend` 能承载真实块层
会出现的部分完成语义：

- 短写：单次块传输上限 → `FileBackend::write` 返回实际字节，OFD 只推进实际量；
- 中途失败：已有进展后失败返回短写；零进展才返回 `Err`；
- 短读：块边界后返回实际字节；
- 身份/epoch：重开换代次后旧身份 `Stale`；`BackendObjectId` 保留大于 `u32` 的对象号。

这是接口承载能力的 host witness，**不是** RedoxFS、真实块设备、持久化、`fsync` 或断电
证据。RedoxFS 映射契约见
[RedoxFS 后端适配契约](../specs/2026-12-05-dg4-redoxfs-backend-adapter.md)；接口语义见
[最小后端接口契约](../specs/2026-12-05-dg4-backend-interface.md)。DG-4 不关闭，不勾选
7-F/7-A。

## 基线与 overlay

- 源码基线：`8168ce4`；本片只新增 host 测试文件，生产代码与波次 2A 相同。
- 本片新增文件 sha256：

```text
b7aa95e5f55a4e63d87d97dbfeb7bca02477e05deedaf160650b87562f8edaab  prima-runtime/tests/dg4_block_backend.rs
```

## 测试替身语义

| 组件 | 行为 |
|---|---|
| `BlockDisk` | 32 字节内存镜像；固定 4 字节块；`max_transfer` 产生短传输；`bad_offset` 在拷贝前返回 `Io` |
| `BlockBackend` | 单对象（对象号 `0x1_0000_0001`）；按块循环传输；有进展后失败 → `Ok(完成量)`，零进展 → `Err`；`reopen` 换代次并清空引用 |
| `BackendFiles` | 复用已交付的 OFD 适配：错误不推进游标，短完成按实际量推进 |

## host 测试

| 测试 | 覆盖 |
|---|---|
| `block_short_transfer_reports_partial_write_and_advances_only_written` | 单次上限 3 → 首写 `Ok(3)`；后续从实际游标补齐，块边界再触发短写 |
| `block_failure_after_progress_reports_short_write_not_error` | 首块成功后第二块失败 → `Ok(4)`，只持久化前 4 字节 |
| `block_failure_before_any_progress_reports_error_and_leaves_state` | 首块即失败 → `Err(Io)`，游标 0，镜像全零 |
| `block_short_read_stops_at_actual_transfer` | 块内/跨块短读返回实际字节，游标只前移实际量 |
| `block_reopen_epoch_stales_old_identity_while_image_bytes_survive` | 换代次后旧 identity/read/write `Stale`；新代次同对象读到进程内保留的数据；对象号超过 `u32` 不截断、不映射 PVFS 节点 |

## 命令与结果

均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime`（共享树） | PASS：lib 135、dg3_block_quota 4、dg3_io_quota 10、dg3_network_quota 5、dg4_backend 8、dg4_block_backend 5、dg4_pvfs_backend 7、dg5 15 | host |
| `cargo test -p prima-runtime`（隔离副本） | PASS：lib 133、dg4_backend 8、dg4_block_backend 5、dg4_pvfs_backend 7 | host |
| `rustfmt --edition 2024 --check <owned files>` | PASS | host |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings`（隔离副本，含 owned 外一行） | PASS | host |
| `cargo check --workspace`（隔离副本，含 lead 两处补丁 + owned 外一行） | PASS | 构建 |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings`（共享树） | **FAIL**：`bulk_exec.rs:247` `useless_conversion`（owned 外，见波次 1 报告） | host |

## 失败历史

首次运行 `block_short_read_stops_at_actual_transfer` 时，期望第二次读 `Ok(2)`，实际
`Ok(4)`：从块内偏移 2 继续时先补齐当前块 2 字节，再在新块传 2 字节，总计 4。这是测试
期望错误而非实现缺陷；已按块边界修正期望并复跑通过，保留记录。

## 限制

1. **测试替身**：`BlockDisk`/`BlockBackend` 只在测试中，不是生产后端、块驱动或 RedoxFS。
2. **无真实设备/持久化**：内存镜像重开只在进程内；无 flush、`fsync`、提交头或断电模型。
3. **无事务/缓存**：没有 RedoxFS 事务、关闭通知或孤儿语义。
4. **单对象/单线程**：不覆盖并发、多实例或容量压力。
5. **部分完成假设**：上游是否报告部分字节仍需 R2 实测；不报告时必须按无完成量错误处理。

## 阶段/profile 影响

只增加接口承载能力的 host 证据；RedoxFS 接线、块设备、Store 切换与持久化均未做。
DG-4 不关闭，不勾选 7-F/7-A，不改变 P2/P3 复核状态。QEMU、全量与提交由 lead 串行执行。
