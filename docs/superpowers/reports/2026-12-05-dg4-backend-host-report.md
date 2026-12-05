---
id: report-dg4-backend-host
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-4-1b：最小后端接口与对象身份宽化 host 报告

## 结论与范围

在 `prima-runtime` 的 `vfs` 层冻结最小文件后端接口，并完成对象身份宽化：

- 新增 `FileBackend`（`instance`/`identity`/`open`/`read`/`write`/`close`）与参考 OFD
  适配 `BackendFiles`：显式长度、短读/短写、失败不伪报成功、旧实例代次 `Stale`、
  身份与 OFD 分离；
- `NodeId` 由 `u8` 宽化为 `u32`，新增 `BackendObjectId(u64)`，
  `FileObjectId` 改为 `(InstanceEpoch, BackendObjectId)`；
- PVFS 行为与默认镜像保持不变；现有 host 语义测试全部通过。

契约见[最小后端接口契约](../specs/2026-12-05-dg4-backend-interface.md)；上位契约见
[DG-4-0](../specs/2026-12-03-dg4-file-objects.md) 与
[RedoxFS 迁移](../specs/2026-12-01-redoxfs-migration.md)，身份落地片见
[DG-4-1 报告](2026-12-04-dg4-file-object-identity.md)。

本报告只是 host 证据：**未接 Store**、未实现 RedoxFS、无块设备/持久化/`fsync`/断电
一致性；DG-4 不关闭，不勾选 7-F/7-A。

## 基线与隔离

- 源码基线：`8168ce4`（master）。共享工作树同时包含其他成员的在途改动；本片只修改
  owned 文件，跨 crate 集成由 lead 处理。
- 工具链：仓库锁定 `nightly-2026-07-30`；所有 Cargo 命令以 `CARGO_NET_OFFLINE=true` 运行。
- 隔离副本：`git archive 8168ce4 | tar -x -C /tmp/dg4-backend-iso`，再叠加 owned 文件。
  overlay 的 sha256：

```text
5f4dbe37e6efc95e09b102255259c5bcf475c0bc97d46b8a8b235f7873bbebf4  prima-runtime/src/vfs.rs
7169619527396873d27ec26f3c0ba9775520acda8cda653d0eefaeec6238b364  prima-runtime/src/vfs/backend.rs
737165a2be063f5d614e058fbd537b10541dcdb6f944f460a098734f846789eb  prima-runtime/src/vfs/handles.rs
a2a9318b97cdffeff952e127faebdf2ce6feff50466ec111654803ec7e58699e  prima-runtime/src/vfs/tests.rs
657e0191a5152d078e861152cdf1711e5862f0cf6d399993bde9dd619f70e3da  prima-runtime/tests/dg4_backend.rs
```

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/vfs/backend.rs` | `FileBackend` 语义冻结；`BackendFiles<B, N>` 参考 OFD 适配 |
| `prima-runtime/src/vfs.rs` | `NodeId` u8→u32；`BackendObjectId(u64)`；`FileObjectId{instance, object}`；镜像编解码保持 1 字节父号/计数；目录记录仍用 u16 节点字段 |
| `prima-runtime/src/vfs/handles.rs` | OFD 同时记录宽身份与本地 PVFS 节点号；身份/代次检查不变 |
| `prima-runtime/src/vfs/tests.rs` | 既有身份负例适配 `object.node()` 访问器 |
| `prima-runtime/tests/dg4_backend.rs` | 8 项 host 测试（新建） |

### 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `reopen_publishes_new_epoch_and_old_identity_is_stale` | 重开换代次；旧 `FileObjectId` 的 read/write/close 全 `Stale`；同号对象解析到新代次 |
| `backend_object_id_holds_u64_while_pvfs_slot_range_is_explicit`（波次 3 扩展） | `BackendObjectId` 容纳 `u64::MAX`；`FileObjectId::node()` 按 PVFS 槽范围（0..31 有值，32/255/256/u32::MAX/u64::MAX 为 None），u32 类型转换单独测试 |
| `identity_is_backend_scoped_and_two_ofds_keep_independent_cursors` | 同一对象两个 OFD 共享身份、游标独立；后端引用计数 2→0 |
| `short_read_reports_actual_bytes_without_claiming_completion` | 短读返回实际字节并只推进实际量 |
| `partial_write_reports_and_advances_only_written_bytes` | 部分写完返回 `Ok(n)`，游标/内容仅前移 n |
| `failed_write_reports_error_and_leaves_position_and_data_unchanged` | 写失败返回 `Err`，游标与对象内容不变，不伪装成短写 |
| `stale_epoch_rejects_handles_before_backend_calls_and_frees_slot_on_close` | 旧代次在后端调用前被拒；旧 close 只释放槽位；新代次重新打开正常 |
| `full_table_refuses_open_before_backend_side_effect` | 表满先拒绝，后端 open 无副作用 |

## 命令与结果

### 共享工作树（本片 owned 文件）

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `CARGO_NET_OFFLINE=true cargo test -p prima-runtime` | PASS：lib 135、dg3 10、dg4_backend 8、dg5 15，0 failed | host |
| `rustfmt --edition 2024 --check <owned 5 files>` | PASS（exit 0） | host |
| `cargo fmt --all -- --check` | 本片验证时 PASS（exit 0）；此后其他成员在途文件使全树检查失败，owned 文件仍单独通过 | host |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings` | **FAIL**：`bulk_exec.rs:247` `u32::from(info.id)` 成为无操作转换（owned 外，见下） | host |
| `cargo check --workspace`（lead 执行并报告） | PASS，见下“集成修复” | 构建 |
| `cargo test -p prima-user`（lead 执行并报告） | PASS：34 项（含 supervision 8） | host |

### 隔离副本

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime` | PASS：lib 133、dg4_backend 8，0 failed（基线不含共享树其他在途测试） | host |
| 叠加两处 lead 集成补丁与下述 bulk_exec 一行补丁后：`cargo check --workspace` | PASS（15.89 s） | 构建 |
| 同上：`cargo clippy -p prima-runtime --all-targets -- -D warnings` | PASS | host |

## 集成修复与失败历史

`NodeId` 宽化改变了跨 crate 可见的公共类型，以下由 lead 在共享树完成并已落地，登记为
**lead 集成修复**，不属于本片 owned 文件：

1. `libos/linux/src/linux.rs`：中性 stat 记录 `id: u32::from_le_bytes(...) as u8` 改为
   直接赋值（去掉 `as u8`）。
2. `prima-user/src/service.rs`：三处 staged 起点改为
   `let start = vfs::NodeId::from(staged.start);`。

隔离验证中先行失败并定位的正是上述两处（`libos/linux/src/linux.rs` 类型不匹配；
`prima-user/src/service.rs` 7 处 u8/u32 不匹配），未修改共享树中的这些文件。

**仍未闭合的一处（owned 外）**：`prima-runtime/src/bulk_exec.rs:247`

```rust
out[0..4].copy_from_slice(&u32::from(info.id).to_le_bytes());
```

`NodeId = u32` 后 `u32::from` 触发 `clippy::useless_conversion`，在 `-D warnings` 下失败。
建议改为 `out[0..4].copy_from_slice(&info.id.to_le_bytes());`（仍写 u32 LE，字节语义
不变）。隔离副本应用该一行后 clippy PASS；在它落地前共享树的 clippy 验收不通过。
已报告 lead 协调归属。

## 行为与事件变化登记

- **PVFS 镜像不变**：v3 头部计数与节点父号仍各 1 字节，节点表/内容布局不变；真实取值
  仍在冻结范围，编解码做范围校验。
- **中性线协议不变**：目录记录节点仍为 u16（高字节 0），`FileInfo.id` 仍编码 u32；
  PVFS 数值不变，默认镜像的目录/stat 观察不变。
- **默认启动路径不变**：未接 Store、未改挂载/服务调用；`OpenFiles` 仍按本地节点号调用
  `vfs`，身份检查与旧代次 `close` 语义保持 DG-4-1 行为。
- **源码级 API 变更**：`NodeId` 宽度、`FileObjectId` 字段 `node: u8` → `object: u64`、
  新增 `BackendObjectId`/`FileBackend`/`BackendFiles`。仓库内无外部构造
  `FileObjectId` 的调用点；跨 crate 集成见上一节。

## 限制

1. **未接后端**：PVFS 仍是唯一实现，Store 直接调用 `vfs` 函数；`FileBackend` 尚无生产
   实现者。
2. **无 RedoxFS**：`BackendObjectId` 为 R2 预留；未接 RedoxFS、用户态堆或预算。
3. **无持久化/`fsync`/断电模型**：返回完成量只表示实例内可见；跨重启对象身份、在途
   请求身份与队列化提交未实现（FS-R3/DRV-4）。
4. **短写/满盘/提交失败**：仅 host 注入见证接口语义，未接真实设备故障矩阵。
5. **操作集窄**：lookup/readdir/create/unlink/rename/truncate/sync 不在本片 trait 内，
   由 R2 按实际使用扩展。
6. **`NodeId` 仍为 u32**：PVFS 对象数仍受 `MAX_NODES = 32`；超过 16 位的对象号上线
   需要新线协议版本，未冻结。
7. **`BackendFiles` 不是生产打开表**：无 owner/能力空间配额、无 fork 共享；这些仍由
   `OpenFiles` 与 DG-3 后继负责。
8. **无并发**：host 单线程，不验证多实例或并发提交。

## 阶段/profile 影响

DG-4 的数据路径接口与身份宽化落地，但 Store 接线、RedoxFS、块提交与持久化未做：
DG-4 不关闭，不勾选 7-F/7-A，不改变 P2/P3 组织级复核状态。QEMU、完整 workspace 与
提交由 lead 串行执行；本报告不声称这些由本片运行。

## 后续修订（2026-12-05 波次 3）

独立复核发现 `FileObjectId::node()` 原先只检查 u32 类型宽度，会把 32..=u32::MAX 误报为
PVFS 节点；已收紧为 PVFS 槽范围并补充 32/255/256/u32::MAX 边界测试。`FileBackend` 同时
增加 `lookup`/`truncate`。实现、overlay 哈希与命令以
[波次 3 报告](2026-12-05-dg4-backend-ops-host.md)为准，本报告的哈希是波次 1 时点快照。

## 后继关系

- DG-4-2c：用户态堆、Store 后端切换与 RedoxFS 对象号映射。
- DG-4-2d：原生/Linux 文件语义与完整 QEMU 回归。
- FS-R3/DRV-4：块单位/对齐、数据→提交头顺序、flush/FUA、`fsync`、短写/满盘、提交
  失败实例状态与断电一致性。
