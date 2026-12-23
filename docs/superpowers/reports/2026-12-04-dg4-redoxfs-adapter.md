---
id: report-dg4-redoxfs-adapter
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-4-2b：RedoxFS Disk 适配的 Prima Storage 见证（host 片）

## 结论与范围

在独立探针中增加 FS-R2 的 Disk 适配见证：实现 `redoxfs::Disk` 直接落在 Prima 的
偏移式 `Storage` trait 上，证明：

- 块号经 `BLOCK_SIZE` 换算为偏移，越界/溢出返回 `EIO`；
- `Storage::read/write` 的“全写或不变”被映射为 `EIO`，不伪报部分成功；
- 创建、写入、重开、读回经同一个 Prima 存储后端；
- 写失败事务不发布名字，重开后确认不存在。

同时保留 FS-R0 的固定上游与 no_std alloc 补丁检查。**未接 Store、未实现用户态堆、
未宽化对象号、未接块设备或持久化**；DG-4 不关闭、不勾选 7-F。

## 实现

| 路径 | 内容 |
|---|---|
| `archive/tools/redoxfs-probe/Cargo.toml` | 增加 `prima-runtime` 路径依赖；仍为独立 workspace，不进启动镜像 |
| `archive/tools/redoxfs-probe/migration.rs` | `PrimaMemory` 实现 `Storage`；`PrimaDisk` 实现 `Disk`；2 项新测试 |
| `archive/tools/redoxfs-probe/check.py` | 临时 harness 把 `../../prima-runtime` 重写为绝对路径，保留 `--locked` 依赖身份核对 |

### 新增测试

| 测试 | 覆盖 |
|---|---|
| `prima_storage_disk_supports_create_write_and_reopen` | 经 Prima Storage 创建/写入/重开/读回 |
| `prima_storage_write_failure_is_eio_and_does_not_publish_names` | 存储写失败 → `EIO`，名字不发布，重开确认 |

## 命令与结果

均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --manifest-path archive/tools/redoxfs-probe/Cargo.toml --features host --offline` | PASS：6 passed | host |
| `python3 archive/tools/redoxfs-probe/check.py --upstream <pinned checkout>` | PASS：patched RedoxFS bare-metal core + host witnesses | host + `x86_64-unknown-none` 核心编译 |
| `cargo clippy --manifest-path archive/tools/redoxfs-probe/Cargo.toml --features host --tests --offline -- -D warnings` | PASS | host |
| `cargo fmt --manifest-path archive/tools/redoxfs-probe/Cargo.toml -- --check` | PASS | host |

## 限制

1. **未接 Store**：PVFS 仍是默认后端；RedoxFS 只在独立探针中运行。
2. **无用户态堆/预算**：Prima 目标的 no_std 接入仍需受管堆与 OOM/额度语义。
3. **对象号未宽化**：`NodeId = u8` 与线协议仍按 PVFS；RedoxFS 对象身份映射未冻结。
4. **无块设备/持久化**：RAM 镜像重开不是跨启动持久化，更不是断电一致性。
5. **无并发/多实例**：探针单线程。
6. **补丁仍是前置条件**：裸机核心使用固定补丁；正式接入须携带同版补丁或上游修复。

## 阶段/profile 影响

DG-4 的 R2 Disk 适配取得 host 见证，但默认后端、Store 与持久化未变；DG-4 不关闭、
不勾选 7-F/7-A。

## 后继关系

- DG-4-2c：用户态堆/预算与 Store 后端切换。
- DG-4-2d：原生/Linux 文件语义与完整 QEMU 回归。
- FS-R3：块设备、写排序、flush/`fsync` 与故障矩阵。
