---
id: report-dg4-backend-ops-host
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# 波次 3：FileBackend lookup/truncate 与 PVFS 槽范围 host 报告

## 结论与范围

在 DG-4 数据路径接口上完成两项收口：

1. **独立复核修正**：`FileObjectId::node()` 原先只检查 u32 类型宽度，会把
   `32..=u32::MAX` 误报为 PVFS 节点。现按 PVFS 槽范围（`0..MAX_NODES`）返回
   `Some`/`None`；`TryFrom<BackendObjectId> for NodeId` 明确只做类型宽度转换。补
   `0/31/32/255/256/u32::MAX/u64::MAX` 边界测试。
2. **R2 操作扩展**：`FileBackend` 增加 `lookup` 与 `truncate`（路径解析与 ftruncate
   实际需要），`PvfsBackend` 映射到既有 `vfs::lookup`/`vfs::resize`，并补 host 负例。

默认 API 与默认行为不变：未接 Store、未改 `OpenFiles` 调用路径、未加依赖、未改
service.rs/其他切片。只读/写/关闭/身份语义继续由
[波次 2A 报告](2026-12-05-dg4-pvfs-backend-host.md)的逐字节 parity 证据覆盖。

契约见[最小后端接口契约](../specs/2026-12-05-dg4-backend-interface.md)。DG-4 不关闭，
不勾选 7-F/7-A。

## 基线与 overlay

- 源码基线：`8168ce4`；共享树含其他成员在途改动。
- 隔离副本：`git archive 8168ce4 | tar -x -C /tmp/dg4-backend-iso`，叠加 owned 文件、
  lead 的两处 NodeId 集成补丁，以及 lead 已落地的 bulk_exec `info.id.to_le_bytes()`。
- 本片 overlay sha256：

```text
5e22cee90243c7bb8486db731bf60c6e0e771beddebcc2e482ed969565f26105  prima-runtime/src/vfs.rs
6df1f9be17bf229efb13661ffbdb08dd7a5d4b2539fc96d56a8a613633a4a05b  prima-runtime/src/vfs/backend.rs
737165a2be063f5d614e058fbd537b10541dcdb6f944f460a098734f846789eb  prima-runtime/src/vfs/handles.rs
a21229aa46e4a15c1a36c8dab05e2a32d6f7090dd419d014e08c09cc88e60b26  prima-runtime/src/vfs/pvfs.rs
a2a9318b97cdffeff952e127faebdf2ce6feff50466ec111654803ec7e58699e  prima-runtime/src/vfs/tests.rs
e2986a25c8d7b3d47b3b0de61148e0a4684cae7987e82f363059834639aa946d  prima-runtime/tests/dg4_backend.rs
98e99666e99806b2233bdc46117d56fd54e065a191e6ec6ade19beb689f29667  prima-runtime/tests/dg4_pvfs_backend.rs
8647f043bb6ab76b97b25cc4eb76b42b26524bf36353dc18281458c849ba8425  prima-runtime/tests/dg4_block_backend.rs
```

## 实现

| 位置 | 内容 |
|---|---|
| `vfs.rs::FileObjectId::node` | 仅当对象号 `< MAX_NODES` 返回 PVFS 节点；不截断更大的号 |
| `vfs.rs::TryFrom<BackendObjectId> for NodeId` | 文档明确只检查 u32 类型宽度 |
| `vfs/backend.rs::FileBackend` | 新增 `lookup`（目录+名字→身份，缺失 `Ok(None)`）与 `truncate`（精确长度、增长补零） |
| `vfs/backend.rs::BackendFiles::truncate` | 经 OFD 身份校验后调用后端；不改游标 |
| `vfs/backend.rs::BackendFiles::into_backend` | 仅在所有 OFD 关闭时返回后端；否则 `Err(self)`，不静默丢弃引用 |
| `vfs/pvfs.rs::PvfsBackend` | 对象号先按 PVFS 槽范围检查（越界 `NoEnt`）；`lookup` 复用 `vfs::lookup`；`truncate` 复用 `vfs::resize`；目录读/写返回 `BadHandle`；`bind_instance` 发布新代次 |
| `tests/dg4_backend.rs` | 边界测试改为 0/31/32/255/256/u32::MAX/u64::MAX；`into_backend` 未关闭 OFD 拒绝反例 |
| `tests/dg4_pvfs_backend.rs` | 新增 lookup/truncate/越界对象、目录 BadHandle、符号链接错误形状、代次失效测试 |

### lookup 语义

- 名字存在 → `Ok(Some(FileObjectId))`，代次为当前实例；缺失 → `Ok(None)`。
- 父不是目录 → `NotDir`；空名/超过 `MAX_NAME` → `Invalid`；旧代次 → `Stale`。
- 后端对象号在槽表外（≥ `MAX_NODES`）→ `NoEnt`。
- 不做视图/授权检查；受限根与符号链接仍由 Store 在调用前后处理。

### truncate 语义

- 精确长度：缩小截断、增长补零；不改调用方 OFD 游标。
- 非普通文件 → `Invalid`；超过内容容量 → `NoSpace`；存储失败 → `Io` 且大小不变。
- 与 `OpenFiles::resize` 在相同镜像/操作序列下逐字节一致（parity 测试）。
- 访问权限由调用方按打开时 access 检查；后端不重新解释 mode。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `pvfs_backend_rejects_object_ids_outside_slot_table` | 对象号 32/255/256/u32::MAX/u64::MAX 的 identity/open → `NoEnt` |
| `pvfs_lookup_resolves_child_and_missing_is_none` | 命中返回正确身份；缺失 `Ok(None)`；与 `vfs::resolve` 同号 |
| `pvfs_lookup_rejects_bad_names_non_dirs_and_out_of_slot` | 空名/超长名 `Invalid`、非目录 `NotDir`、槽外 `NoEnt`、旧代次 `Stale` |
| `pvfs_backend_truncate_shrinks_and_grows_with_zero_fill` | 缩小保留前缀；增长补零且大小更新 |
| `pvfs_backend_truncate_matches_open_files_resize` | `BackendFiles::truncate` 与 `OpenFiles::resize` 最终镜像逐字节一致 |
| `pvfs_backend_truncate_rejects_non_file_capacity_and_failure` | 目录 `Invalid`、超容量 `NoSpace`、增长失败 `Io` 且大小不变 |
| `pvfs_backend_truncate_rejects_stale_epoch` | 重开换代次后旧身份 truncate → `Stale` |
| `into_backend_refuses_while_any_ofd_is_open` | 未关闭 OFD 时 `into_backend` 退回本表，引用计数不丢；关闭后可取回 |
| `pvfs_backend_directory_read_write_match_open_files_bad_handle` | 目录 read/write 与 `OpenFiles` 同为 `BadHandle` |
| `pvfs_backend_symlink_read_is_invalid_and_write_is_notdir` | 符号链接 read `Invalid`、直接写 `NotDir` |
| `backend_object_id_holds_u64_while_pvfs_slot_range_is_explicit`（更新） | 槽边界与 u32 类型边界分开断言 |

## 命令与结果

均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime --test dg4_backend --test dg4_pvfs_backend --test dg4_block_backend`（共享树） | PASS：9 / 16 / 5 | host |
| `cargo test -p prima-runtime`（共享树） | 复核修正后一次重跑被**并发编辑**的 `prima-runtime/src/recovery/switch.rs`（非本片 owned，E0618）阻断；本片此前的完整套件为 PASS（lib 135、dg3 4/6/11/5、dg4 8/5/14、dg5 18） | host |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings`（共享树） | 同上被 `recovery/switch.rs` 阻断；此前 PASS | host |
| `rustfmt --edition 2024 --check <owned 8 files>` | PASS（exit 0） | host |
| `cargo test -p prima-runtime`（隔离副本） | PASS：lib 133、dg4_backend 9、dg4_block 5、dg4_pvfs 16 | host |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings`（隔离副本） | PASS | host |
| `cargo check --workspace`（隔离副本，含 lead 补丁） | PASS | 构建 |

未运行 QEMU、完整 workspace 测试或提交；按 lead 的冻结窗口要求由 lead 串行执行。

## 失败历史

1. **复核 minor**：`node()` 原实现只查 u32 界，32..=u32::MAX 会返回 `Some`；测试只覆盖
   31 与 u64::MAX。已按 PVFS 槽范围收紧并补边界。
2. **测试夹具路径**：新增 lookup/truncate 测试最初在根目录 `/d`、`/f` 创建条目，
   根为 0555 只读 → `Access`。改为 `/tmp/...` 后通过；这是测试夹具错误，不是实现缺陷。
3. **最终复核 minor（同窗口）**：`into_backend` 原先静默丢弃未关闭 OFD（泄漏后端引用），
   注释“仍留在本表”不实；现改为仅在所有 OFD 关闭时返回后端，否则退回本表，并补反例。
   同时 PVFS 目录读/写由 `NotDir` 对齐为 `OpenFiles` 的 `BadHandle`，符号链接错误形状
   与 null 行为补测；报告措辞已收窄。
4. **并发阻断（非本片）**：复核修正后共享树 `prima-runtime/src/recovery/switch.rs` 被
   其他成员在途编辑，`cargo check` 报 E0618；本片未改该文件，隔离副本验证全绿。
5. 波次 2 曾出现块边界短读期望错误（2 vs 4），已在
   [块 witness 报告](2026-12-05-dg4-block-backend-host.md)登记并修正。

## 未完成接线与建议（冻结窗口）

- **Store 接线**：`PvfsBackend`/`BackendFiles` 尚未被服务使用；R2 需要在服务层
  解析路径后把对象号交给后端，并让 `OpenFiles` 与后端 OFD 协调。涉及
  `prima-user/src/service.rs`（非本片 owned），需单独派单并冻结事件对账。
- **readdir/getattr/create/unlink/rename/sync**：不在本片 trait 内。readdir 需与 R2
  线协议一起冻结中性名字/记录 ABI；sync 依赖 FS-R3 持久化点。create/unlink/rename
  尚未被第二实现塑形。
- **QEMU**：本片未新增 QEMU 断言；建议 R2 接线后用既有文件任务（读、写、目录枚举、
  truncate）做事件逐项对账，并保持默认镜像事件不变。
- **xtask/Cargo/initgen**：本片不需要改动（无新依赖、feature、二进制或启动输入）；
  R2 若引入后端选择开关，应通过 feature/profile 由 lead 统一接线。
- **持久化/断电**：未实现、未验证；不得以 host 证据外推。

## 限制

1. 后端仍未接 Store；默认路径仍是 `OpenFiles` 直接操作 `vfs`。
2. 无 RedoxFS、真实磁盘、持久化、flush/`fsync`、提交顺序或断电模型。
3. lookup 不做授权/视图检查，必须由 Store 组合使用，不能单独作为安全边界。
4. `into_backend` 只做“无未关闭 OFD”检查；不自动 close。换实例的正确流程是
   `bind_instance` + `recover_open_files`（旧 OFD 变 `Stale`），再在无打开项时取回后端。
4. PVFS 的 truncate/增长在存储失败时可能已改动镜像（多步写），OFD 不推进但存储级
   原子性不承诺；FS-R3 冻结设备语义。
5. 无并发/多实例/性能证据。

## 阶段/profile 影响

完成 DG-4 数据路径 + lookup/truncate 的 host 契约与 PVFS 参考实现，但 Store 接线、
RedoxFS、块提交与持久化未做：DG-4 不关闭，不勾选 7-F/7-A，不改变 P2/P3 复核状态。
