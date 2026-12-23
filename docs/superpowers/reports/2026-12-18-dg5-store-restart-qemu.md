---
id: report-dg5-store-restart-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4e：Store 进程重启、持久段重开与客户端重连（QEMU）

## 结论与范围

在 `store-restart` feature 下补上此前缺失的**真实服务进程替换**证据：

- Store 任务被销毁后，由管理器以同一持久段重建；26 页控制段（状态 / staging /
  PWSW / 两个 WAL 槽）与三个 128 页卷块（RedoxFS 卷）均由管理器保留根能力，
  新 Store 实例映射**同一物理段**，VFS 持久代次递增后重开既有卷，WAL 经
  `RequestLog::open` 发布新实例代次。
- 管理器重启路径保留 Store 栈/数据根并在替换时释放旧句柄；新增显式
  `SYS_TASK_CREATE_RECLAIM`（100）在任务表无空闲 id 时回收 Dead 槽（复用现有
  incarnation 机制，旧 token 仍 stale）；默认 `SYS_TASK_CREATE` 语义不变，表满
  仍返回 `ENOSPC`。
- 客户端 probe 用**同一 Task cookie**重连：确认水位跨重启仍生效（seq 3 为
  `NOT_FOUND`）、旧结果记录可查询（seq 4 `COMPLETE`）、旧 epoch 的 OPEN 重发
  返回 `ESTALE`、旧 fd 数值在新建 OpenFiles 中不解析、新序号可继续，且重启前
  写入的 `/tmp/restart-persist` 在新实例中以新批次读回 `persist`。
- 记录格式、WAL 槽内压实与持久卷同时跨进程重启；默认镜像不编译本路径。

**仍未做**：外部监督任务、管理器重启、Store 段所有权迁移到监督者、真实崩溃
注入（只验证批次之间的任务销毁/重建，不注入事务中途崩溃）、断电/`fsync`
持久。DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-abi/src/lib.rs`、`kernel/src/syscall.rs`、`prima-runtime/src/{syscall,task}.rs` | 新 syscall `SYS_TASK_CREATE_RECLAIM = 100`（台账/FROZEN 98→99、`name(101)` 断言）及 `Runtime::task_create_reclaim`；仅显式调用方使用 |
| `kernel/src/bootstrap.rs` | `TaskTable::restore`；`reclaimable_dead_task`（跳过等待者并优先无 cap 引用，近似 `ensure_thread_slot`）；`task_create_mode` 仅 `reclaim_dead=true` 时在 `next_free_id()` 为空回收 Dead 槽，失败路径恢复 Dead 记录；`task_create` 默认保持表满 `CapacityExceeded`；新增 host 测试 `task_create_reclaims_a_dead_slot_only_when_no_free_id_remains`（默认仍 `CapacityExceeded`，reclaim 变体进入真实取帧并返回 host `NoMemory`） |
| `prima-user/Cargo.toml`、`xtask/Cargo.toml` | 新 feature `store-restart`（仅测试镜像启用；默认 feature 关闭） |
| `prima-user/src/service.rs` | 持久卷 3×128 页映射到 `0x0000_0B00_0100_0000`；`SERVICE_STORE_VOLUME_TAG` 映射块；状态页偏移 16 存卷头 magic + VFS 实例代次；`persistent_store_disk` 首次从 `ROOTFS_SEED` 展开并写代次 1，已有卷按持久代次 +1 以 `MemoryDisk<&'static mut [u8]>` 重开，不重新 mkfs；`SERVICE_SEG_TAG` 仅在三个卷块全部映射后挂载；编译期断言卷字节数等于 `prima_redoxfs::memory::VOLUME_BYTES` |
| `prima-user/src/servicemgr.rs` | 保留 Store 控制段根与三卷块根（`store_segment`/`store_volume`），发送 `RW_DERIVE` 派生副本（`memseg_map` 需要 Derive）；重启控制 tag（仅 feature）授权给已授权的 C probe 任务 cookie：销毁旧 Store 任务并释放其 manager/栈/数据根与 registry 端点，清 `created_slot[STORE_SLOT]` 后经 `create_service(..., reclaim_dead=true)` 重建、再次派发三卷块与控制段，并以 `status=1/2` 回复成功/失败；重连会话由原有注册/转发路径自动指向新端点 |
| `prima-runtime/src/protocol.rs` | `SERVICE_RECOVERY_RESTART_TAG = 0x5F3A…`、`SERVICE_STORE_VOLUME_TAG = 0x5F3B…` |
| `libos/linux/c/prima_abi.h`、`prima_async_probe.h`、`stage5_async.c` | 仅 `PRIMA_STORE_RESTART_PROBE` 编译 `recovery_restart` 用例与 helper：重启前同步路径写文件；发重启请求并等管理器 ACK；清旧本地 Store/async token 后以同 Task cookie 重开恢复会话；依次验证 Ack 持久、旧结果查询、旧 OPEN 重发 `ESTALE`、旧 fd 失败、确认水位 6、新 OPEN、打开重启前文件并 `READ_AT` 7 字节 `persist`、确认水位 9 |
| `xtask/src/image.rs`、`xtask/src/main.rs` | feature 时给 async C 探针加 `-DPRIMA_STORE_RESTART_PROBE`；新增 `test-restart`（要求 `--features store-restart`），断言 14 个 case × 2 轮且 case 流逐字节一致 |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -p xtask --features store-restart -- test-restart` | PASS：`PASS qemu bios V5 run=1/2`、`PASS DG5RESTART cases=14 runs=2`（两轮逐字节一致） |
| `cargo run -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2`（默认镜像未启用新 tag/用例） |
| `cargo test -p prima-x86_64-kernel` | PASS：636 passed / 0 failed / 1 ignored（含新增死槽复用测试） |
| `cargo test -p prima-user --features store-restart` | PASS：45 passed / 0 failed |
| `cargo clippy -p prima-x86_64-kernel --all-targets -- -D warnings` | PASS |
| `cargo clippy -p prima-user --features store-restart --all-targets -- -D warnings` | PASS |
| `cargo clippy -p prima-user --all-targets -- -D warnings` | PASS |
| `cargo fmt --all -- --check` | PASS |
| `cargo run -p xtask -- lint` | PASS：clippy -D warnings、kernel bare-metal `deny(unsafe_code)`、零 unsafe、S6-X3 边界 |
| `cargo test -p prima-abi` | PASS：9 passed |
| `cargo run -p xtask -- test` | PASS：`PASS full BIOS suite: 36 programs, 72 runs`、`PASS stage1 boot slice`（默认事件与计数不变，退出 0） |

## 关键语义与反例

- **不重复执行**：重启后重发 seq 4（含 OPEN 的历史结果）得到 `ESTALE` 而非
  `EEXIST`/成功二次创建；只有 `Effect` 之前/之后的窗口语义仍由既有 host
  `dg5_crash_window` 覆盖。
- **持久确认**：seq 3 在重启前已 `CONFIRM`，重启后 `QUERY=NOT_FOUND`，证明
  `KIND_ACK` 不只是内存表项。
- **持久结果**：seq 4 的 4096 B 完成页在新进程 `QUERY=COMPLETE` 且 `status=0`。
- **持久卷**：重启前同步写 `/tmp/restart-persist` → 重启后以新恢复批次
  `OPEN` + `READ_AT` 取回 7 字节 `persist`。
- **旧句柄不复活**：旧完成页中的 fd 数值在新实例的新批次 `WRITE_AT` 中失败；
  新实例的 OPEN 重新分配句柄。
- **WAL 容量**：40 KiB 槽仅容纳约 4 个同时跟踪的批（每批 Effect+Result 各
  4096 B 页）；测试在重启后确认水位 6 触发压实，使后续批次可继续。未确认时
  余量不足会以 `EAGAIN` 显式失败，不静默丢弃。

## 限制

1. **监督者未接入**：Store 持久段仍由管理器持有并派生移交，尚未迁移到
   DG-5-4b-2 的监督者所有权；管理器自身崩溃/重启（DG-5-4c）未验证。
2. **测试专用控制面**：重启请求 tag 与卷块 tag 只在 `store-restart` feature
   的镜像中产生/处理；默认镜像不编译，不构成长期 ABI。
3. **崩溃点粒度**：只验证批次边界（两批之间）的进程销毁重建；未注入
   Admit/Effect/Result 落段中途、压实切换中途或真实断电。
4. **`SYS_TASK_CREATE_RECLAIM` 死槽复用**：仅新号和 feature 重启路径调用；无空闲
   id 时才回收 Dead 记录；优先选无 cap 引用且非等待者的记录，否则退到最小 Dead
   槽并依赖 incarnation cookie 使旧 token stale。默认 `SYS_TASK_CREATE` 对含 Dead
   记录的表满仍返回 ENOSPC；默认镜像不调用新号。
5. **客户端重连责任**：C probe 显式丢弃旧 `store_cap`/`async_cap` 并重开恢复
   会话；通用 C 客户端未自动提供 Store 重启重连 API。旧本地 fd 若被客户端
   继续使用，可能在新建 OpenFiles 中撞到复用数值，协议要求客户端重新打开。
6. **卷存储**：持久卷为内存段原生字节，不承诺扇区原子写或断电持久；
   `disk-store` 构建不启用本路径（feature 互斥由 cfg 限定）。
7. **单一测试任务**：仅 C probe 一个客户端、一次重启；多客户端并发、重启
   中再次崩溃、监督者崩溃、保留窗口外 NotFound 与物理槽位布局未覆盖。
8. **默认镜像回归**：36 programs/72 runs 与 stage1 全过，默认 `task_ready`
   `tasks=12/caps=136` 与 `TASKCAP` 事件逐字节保持；新 syscall 与 feature 路径未进入默认
   镜像。

## 阶段影响

DG-5-4e 从“同进程会话重连”推进到**真实 Store 任务替换 + 同段重开 + 客户端
重连**的 QEMU 证据，并把任务表 Dead 槽复用补齐为可重复重建机制。监督者启动/
管理器重启、段所有权迁移、崩溃注入矩阵与断电仍缺；DG-5 不关闭、7-G 不勾选。
