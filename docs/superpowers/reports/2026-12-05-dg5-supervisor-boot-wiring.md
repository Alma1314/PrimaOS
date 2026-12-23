---
id: report-dg5-supervisor-boot-wiring
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# 7-G/DG-5-4b-1 + 4c：真实监督者启动与重启（执行器、内核证据、接线补丁）

## 结论与范围

本波次交付可在 host 证明的“监督者执行循环”和内核侧关键假设证据，并给出完整的
启动接线补丁；完整 4b-1 被**非 owned 启动结构**阻塞：

- `prima-user::supervision::SupervisorLoop` + `SupervisorHost`：把第一波的纯策略接到
  宿主动作，覆盖“死亡→销毁旧组→预算内重启→新 epoch”与有界失败；6 项 host 测试。
- 内核 host 证据：组创建者（管理器）死亡后，组、成员与监督者持有的独立
  `GroupDestroy` 副本仍在，监督者仍可原子销毁全部成员；创建者旧能力不再授权。
- 内核 `service-supervisor` feature 下铸造监督者的回发凭据与独立栈段（默认关闭，
  默认路径零变化）。
- **未做**：真实监督 Task 的启动接线、QEMU 崩溃注入、段所有权（4b-2）、Store 重启
  与客户端重连。原因与精确补丁见下文。不勾选 7-G。

## 基线与输入

- 基线：`8168ce4`（开工时共享树干净；随后共享树被他人在途改动占用的处理沿用
  lead 协调：隔离副本验证）。overlay（仅本片 owned 文件）：

| 文件 | sha256 |
|---|---|
| `prima-user/src/lib.rs` | `988a5a4322aef7e3373cd149f3dba05975d600baca71b12d661986dc54489791` |
| `prima-user/src/servicemgr.rs` | `39fc629defb3f49ebee1be344f69c230cc677ddbf97e31243e50c6b07f6e5814` |
| `kernel/src/bootstrap.rs` | `79c4cb623a339fb766db2a9b638d3aa49e3bc13b1cf7117446c0983b3c6a553c` |

- 工具链 `nightly-2026-07-30`；Cargo 命令均 `CARGO_NET_OFFLINE=true`，在
  `/tmp/prima-sv3`（`git archive 8168ce4` + 上表 overlay）运行；原始日志在
  `/tmp/prima-sv3-*.log`。
- 上位契约：[监督者状态机](../specs/2026-12-05-dg5-supervisor-state-machine.md)、
  [外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md)、
  [受管服务组](../specs/2026-12-04-dg5-service-group.md)；前序：
  [第一波实现](2026-12-05-dg5-supervisor-restart-host.md)、
  [G1-c 内核](2026-12-04-dg5-group-kernel.md)、[G1-d 管理器](2026-12-04-dg5-group-manager.md)。

## 实现

### A. 执行循环（`prima-user/src/lib.rs`）

- `SupervisorHost`：`manager_alive`、`manager_ready`、`destroy_group`、
  `spawn_manager(epoch)`。guest 适配器映射到现有公开 Runtime 调用；host 用脚本化 mock。
- `SupervisorLoop::tick(now_ms)` 每次至多一个宿主动作并返回
  `Running{epoch}` / `Restarting{epoch,delay}` / `Restarted{epoch,delay}` /
  `Stopped{reason}`：
  1. 存活 → 刷心跳；`manager_ready` 才 `on_manager_ready`（清零预算）。
  2. 死亡 → `on_manager_death` → 立即销毁旧组；成功则挂起下一次 spawn，失败
     `Stopped{GroupDestroyFailed}` 且保留成员快照。
  3. 挂起 spawn 的下一 tick 尝试创建；失败按同一预算续算，耗尽
     `Stopped{RestartsExhausted}`；成功发布新 epoch，旧 epoch 不再 accepted。
- 新增 `StopReason::UnexpectedState`：不可能的状态输入显式停止，不静默继续。
- 新增 `ManagerSupervisor::restarts()` 供测试观察预算重置。

### B. 内核证据与 feature 构建（`kernel/src/bootstrap.rs`）

- host 测试 `a_supervisor_destroy_copy_still_destroys_the_group_after_the_creator_dies`：
  管理器（task 2）建组并加入服务（task 4），把 Destroy 副本交给监督者（task 3）；
  管理器死亡后组与成员仍在、旧根能力不再授权，监督者副本成功终止成员、移除组表项，
  再次使用返回确定错误。
- `service-supervisor` feature（默认关闭）：
  - `SUPERVISOR_SEND_CAP_SLOT=68`（`Task(1)`+`TaskSend`）与
    `SUPERVISOR_STACK_CAP_SLOT=69`（8 页独立栈），落在服务段槽 62..67 与
    Namespace 根区间 136 之间，不推进 usercap 固定块。
  - `prepare_task_create_caps` 在服务段之后铸造上述两条 cap；无 feature 时零代码。
- 监督者代码不单铸段：复用服务映像段（`SERVICE_IMAGE_MGR_CAP`）的监督者条目。

## 阻塞分析与精确补丁（交 lead 落地）

内核机制已足够，**不需要新 syscall 或新内核策略**：`task_create` 对调用者无
init 特判（只校验调用者持代码/Namespace 能力）；`TASK_INFO` 可按 id 轮询存活；
`SYS_WAIT_DESTROY` 可等待目标销毁；组销毁只要求 `GroupDestroy` 派生副本，且组不随
创建者死亡消失（见上测试）。剩余全部是启动/镜像/ABI 接线：

1. `kernel/Cargo.toml`：新增 `service-supervisor = []`（已在本片代码以该名 cfg）。
2. `prima-abi/src/lib.rs` `boot_abi`：在 `OFF_TASK_CREATE_ROOT_NS_RIGHTS` 之后追加
   `OFF_SUPERVISOR_SEND_CAP = OFF_TASK_CREATE_ROOT_NS_RIGHTS + 8`、
   `OFF_SUPERVISOR_STACK_CAP = OFF_SUPERVISOR_SEND_CAP + 8`（`AREA_LEN=0x700` 余量充足）。
3. `kernel/src/user.rs` `install_boot_info`：写入
   `SUPERVISOR_SEND_CAP_HANDLE` 与 `SUPERVISOR_STACK_CAP_HANDLE` 到上述偏移。
4. `prima-runtime/src/protocol.rs`：新增 `SERVICE_IMAGE_KIND_SUPERVISOR = 0x108`
   （现有最大 0x107）。
5. `prima-initgen/src/lib.rs`：`ManifestIndices` 增 `supervisor_index`，由 image 传入。
6. `prima-initgen/src/code.rs`：在管理器创建块（约 1464 行）**之前**插入监督者创建：
   - code cap = `OFF_SERVICE_IMAGE_CAP`，offset/pages/entry 取 supervisor 条目；
   - `initial_cap0 = OFF_SUPERVISOR_SEND_CAP`（目标 init/TaskSend），
     `initial_cap1 = OFF_SERVICE_IMAGE_MGR_CAP`（移交给监督者，供其派生管理器代码令牌）；
   - 以 `OFF_SUPERVISOR_STACK_CAP` 映射监督者栈（复用现有 memseg_map 序列）。
   随后由监督者创建管理器（推荐），或采用“init 仍建首任管理器、监督者只重启”的
   暂存方案（须额外给管理器一条到监督者的发送凭据并转交 Destroy 副本，IPC 改动更多）。
7. `prima-user/Cargo.toml`：`service-supervisor = ["service-group"]` 与
   `[[bin]] prima-supervisor`（`src/supervisor.rs`, `test=false, bench=false`）。
8. `xtask/Cargo.toml` + `xtask/src/image.rs`：feature 贯通；把
   `CARGO_BIN_FILE_PRIMA_USER_prima-supervisor` 以 kind 0x108 加入服务映像段，并把
   index 传给 `build_init_elf`；`xtask/src/main.rs` 增加 `test-supervisor` 门禁。
9. 管理器契约（`prima-user/src/servicemgr.rs`，后续补丁）：初始 `initial_cap0` 指向
   监督者；管理器现有 `peer_raw`/`init_id` 逻辑无需改，HELLO 与 Destroy 副本自然发往
   监督者；监督者可用自己的 init 回发凭据转发存活见证，或按 feature 更新 xtask 断言。
   建议监督者创建管理器时以“自身 TaskSend 派生”为 `initial_cap0`（`r8` 自动为监督者
   id），代码令牌由 `SERVICE_IMAGE_MGR_CAP` 派生，栈由 `memseg_create` 自建。

## QEMU 断言建议（4c，lead 执行）

在 `test-supervisor`（BIOS 双轮）中由监督者用持有的管理器 Task 能力触发
`SYS_TASK_DESTROY`（模拟崩溃），观察：

| 观察 | 断言 |
|---|---|
| 单次崩溃 | 新管理器 epoch = 旧 +1；旧管理器 `task_status=Dead`；组内旧服务全部 `Dead`；新服务 id 与旧不同 |
| 无双重绑定 | 任一时刻仅一个存活管理器 id；同一稳定名字只解析到新实例；旧 epoch 句柄/`accepts` 拒绝 |
| 退避 | 连续失败可见 10/20/40/80/160 ms 级间隔；总期限 ≤ 10 s |
| 就绪前重复崩溃 | 第 5 次重启后第 6 次死亡不再发布新 epoch，打印确定失败（`RestartsExhausted`） |
| 组销毁失败注入 | 不发布新管理器，保留成员快照并显式失败 |
| 默认镜像 | feature 关闭跑既有 36 程序/72 轮，事件逐字节不变 |
| 监督者自身崩溃 | 已运行组件继续、不再重启（本波次仍显式排除） |

建议新增 trace 事件 `EVENT_SUPERVISOR`（字段：decision、epoch、destroyed 成员数、
reason），由监督者写入；xtask 按 epoch 单调、成员 Dead、无重复 id 判定。所有新事件
只在 feature 镜像出现，默认镜像不新增。

## 命令与结果（隔离副本）

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-x86_64-kernel` | PASS：635 passed / 0 failed / 1 ignored（含新增监督者组测试） | host（隔离） |
| `cargo check -p prima-x86_64-kernel --features service-supervisor` | PASS（隔离副本临时加 feature；仓库未改 Cargo） | feature 构建 |
| `cargo clippy -p prima-x86_64-kernel --features service-supervisor --all-targets -- -D warnings` | PASS | feature 静态 |
| `cargo test -p prima-user` | PASS：40 passed（26 基线 + 8 第一波 + 6 执行器） | host（隔离） |
| `cargo clippy -p prima-user --features service-group --all-targets -- -D warnings` | PASS | feature 静态 |
| `cargo fmt --all -- --check` | PASS | 格式（隔离） |

**未运行**：QEMU、真实监督 Task、workspace/lint 全量、任何提交；由 lead 串行执行。

## 失败、反例与限制

1. **4b-1 启动接线被 owned 边界阻塞**：新 bin/Cargo/initgen/image/prima-abi/
   `kernel/src/user.rs` 均非本片 owned，只能给补丁；当前树中监督者无法被创建。
   本片已实现的执行器与内核铸造代码在 feature 打开后可编译，但不能单独启动。
2. **无 QEMU 证据**：崩溃注入、退避时序、无双重绑定均为断言建议，不计通过。
3. **段所有权未迁移（4b-2）**：Store 持久段仍由管理器创建并直接移交，重启后丢失；
   监督者持有/派生移交与 Store 重启、客户端重连为后继。
4. **死亡检测实现选择**：首片建议轮询 `task_cookie`（公开、无需授权，目标 id 经
   `peer_raw` 已知）；`SYS_WAIT_DESTROY` 已有内核支持但缺 Runtime 包装（如需，补
   `prima-runtime` 的 `wait_destroy` 一行包装，非本片 owned）。
5. **“就绪”定义**：沿用第一波，管理器完成服务重建并发布名字才算成功；就绪后再次
   崩溃按 DG-5-4a 重置预算，稳定→崩溃循环不受次数约束（已冻结预算的已知限制）。
6. **内核审计/容量**：feature 打开新增 2 条 cap 与 8 页栈，会改变 feature 镜像的
   caps/audit 基线；默认镜像零变化，feature 基线须一次性登记（与 G1-d 同类）。

## 阶段/profile 影响

监督逻辑从纯策略推进到可执行循环并有内核关键假设证据，但真实启动与注入仍缺；
默认镜像、7-G 勾选与既有 QEMU 事件不变。

## 后继关系

- lead 应用上述补丁后：新增 `prima-supervisor` 源与 `test-supervisor`，跑 QEMU 断言。
- DG-5-4b-2：监督者持有 Store 段并派生移交。
- DG-5-4e：Store 重启、请求表重建、客户端水位续发。
