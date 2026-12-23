---
id: report-dg4-file-object-identity
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-4-1：文件对象身份与实例代次（FS-R1 host 片）

## 结论与范围

落实 [DG-4-0 契约](../specs/2026-12-03-dg4-file-objects.md) 的对象身份与 OFD 分离：

- 新增 `FileObjectId = (InstanceEpoch, NodeId)`；每个打开对象记录该身份，句柄
  操作先校验 owner，再校验实例代次。
- `OpenFiles::bind_instance` 发布新代次时，既有表项全部成为旧实例引用：对象
  操作返回 `VfsError::Stale`（服务映射 `ESTALE`），`close` 只释放槽位、不按同号
  对象减引用。
- Store 在每次成功挂载时递增并发布代次，随后从镜像回收旧打开引用。

本片只覆盖 PVFS 测试后端与 host/QEMU 证据；不引入独立后端 trait，不宽化
`NodeId`，不实现 RedoxFS 接线、块设备、flush/`fsync` 或跨重启持久化。DG-4
不整体关闭，不勾选 7-F/7-A。

## 基线与输入

- 代码基线：`eb835a7`（DG-4-0 契约）。
- 契约：[DG-4-0](../specs/2026-12-03-dg4-file-objects.md)。
- 既有语义：unlink/rename 延迟回收、dup/fork 共享 OFD 与 owner 位、v3 RAM 镜像
  的 `open_refs` 恢复（见 [VFS 基础报告](../../../archive/reports/2026-10-23-vfs-libos-foundation-report.md)）。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/vfs.rs` | `InstanceEpoch(u32)`、`FileObjectId{instance, node}`；`VfsError::Stale` |
| `prima-runtime/src/vfs/handles.rs` | `OpenFile.object` 取代裸 `NodeId`；`OpenFiles` 绑定实例代次；`bind_instance`/`instance`/`object`；`owned`（仅 owner）与 `get`（owner + 代次）；`close` 对旧代次只释放槽位 |
| `prima-user/src/service.rs` | 每次成功挂载递增 `instance_epoch` 并 `bind_instance`，随后 `recover_open_files`；`Stale` 映射 `SERVICE_FILE_ESTALE` |
| `libos/linux/src/linux_store.rs` | `Stale` 映射 Linux `ESTALE`（116） |
| `prima-runtime/src/vfs/tests.rs` | 2 项新 host 负例（见下） |

### 新增 host 测试

1. `instance_epoch_invalidates_old_ofds_without_hitting_same_numbered_objects`：
   同一存储发布新代次后，旧 OFD 的 info/read/seek/resize/read_at/write_at/
   read_directory 全部 `Stale`；新实例重新解析得到同一数值节点，旧句柄仍不命中，
   新句柄正常读写。
2. `stale_handle_close_releases_slot_without_decrementing_new_instance_references`：
   重挂后 `recover_open_files` 清零旧引用；新 OFD 引用同号对象时，旧代次 `close`
   只释放槽位，`open_refs` 保持不变。

### 行为与事件变化登记

- **线协议不变**：`HandleId` 仍是服务内部索引；`NodeId`/`FileInfo.id` 仍是
  `u8` 后端对象号，不作为授权凭据。
- **默认镜像事件不变**：每次启动只发生一次挂载，表为空；`bind_instance` 与
  无条件 `recover_open_files` 与旧路径（空表才恢复）结果相同。
- **重挂语义收紧**：若同一 Store 服务再次收到段并成功挂载，旧表项按契约失效；
  旧实现的“表非空则保留”被移除。当前管理器只发送一次段，默认镜像不触发该路径。

## 命令与结果

以下命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1287 passed / 0 failed / 1 ignored（kernel 608） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs` | QEMU BIOS |
| `... test-linux-proxy` | PASS：`abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7` | QEMU |
| `... test-linux` | PASS：两轮 10 case + pinned/applets/probes/pthread/fork_exec/syscall_matrix 全 1 | QEMU |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base eb835a7` | PASS | 文档 |

## 失败历史与适配

1. **首次全量套件的 W7 run=2 超时**：首次运行完整套件时 `W7 run 2` 在 30 s
   QEMU 截止被终止，套件报 `1 failed groups/checks`；日志显示内核启动到
   `cow_ready` 正常、`EXEC|...|ok=1`，无断言或事件差异。单独重跑
   `test-process W7` 两轮通过，第二次完整套件 `72 runs` 通过。判定为本机
   30 s 截止抖动，未改代码；已在此登记。
2. **无条件恢复**：移除 `files.is_empty()` 守卫后，重挂路径会先发布新代次再
   `recover_open_files`。这是契约要求的“旧代次失效”，不是掩盖旧引用的放宽；
   旧代次 `close` 不写存储，故恢复不会与新实例减引用竞争。

## 限制

1. **无独立后端 trait**：只有 PVFS 一个后端，直接复用已成型 `vfs` 函数；RedoxFS
   接线时再按契约的最小操作表提炼，避免单实现抽象。
2. **对象号宽度未变**：`NodeId = u8`、`MAX_NODES = 32` 仍截断上游对象号；宽化
   与线协议版本在 R2/RedoxFS 冻结。
3. **代次是进程内计数**：跨重启的对象身份与 `ESTALE` 需要持久化实例标识和
   随请求携带的身份，未实现（FS-R3）。
4. **无热卸载**：Store 只在挂载时换代次；运行期实例故障仍按“丢弃实例、重新
   打开”的既有边界处理。
5. **在途请求未携带身份**：当前文件服务同步执行，没有队列化请求可打身份标签。
6. **无 guest 内陈旧句柄场景**：默认镜像不重挂，陈旧路径只有 host 证据；Linux
   `Local` 存储从 `format` 开始且从不重挂，因此不会观察 `Stale`。
7. **错误码复用**：`Stale` 与服务既有会话 `ESTALE`（116）同码，二者语义不同但
   在各自查错路径上可区分。

## 阶段/profile 影响

DG-4 的 R1 身份/OFD 分离落地，DG-4 不整体关闭：R2（RAM 接线与 RedoxFS Disk
适配）、R3（块提交、flush/`fsync`、故障矩阵）与 DRV-4 未做。不勾选 7-F/7-A，
不改变 P2/P3 组织级复核状态。

## 后继关系

- FS-R2：用户态堆与 RedoxFS Disk 适配、后端对象号宽化、原生/Linux 文件回归。
- FS-R3/DRV-4：块单位与对齐、数据→提交头顺序、flush/FUA、`fsync`、短写/满盘、
  提交失败实例状态与断电一致性。
- 第二个后端出现时再引入后端 trait 与跨实例负例扩展（跨重启、故障注入）。
