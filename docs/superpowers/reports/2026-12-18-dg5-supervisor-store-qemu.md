---
id: report-dg5-supervisor-store-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4b-2：Store 持久段所有权迁移到监督者（QEMU）

## 结论与范围

在 `supervisor-store`（`service-supervisor` + `store-restart`）feature 下把 Store
的持久段所有权从管理器迁移到外部监督者：

- 监督者在创建管理器**之前**以 `SYS_MEMSEG_CREATE` 创建 Store 的 26 页控制段
  （状态 / staging / PWSW / 两个 WAL 槽）与三个 128 页卷块（RedoxFS 卷），保留
  原始根 Capability（含 `SegDestroy`），不映射、不读写段内容。
- 监督者只派生 `{Derive, SegMapR, SegMapW}` 的仅映射副本（无 `SegDestroy`），
  经 `SERVICEMGR_STORE_SEGMENT_TAG`（低 8 位 0=控制段、1..3=卷块）移交管理器；
  管理器不保留根，直接把收到的副本按 `SERVICE_SEG_TAG` / `SERVICE_STORE_VOLUME_TAG`
  移交给 Store，Store 映射到既有 VA 并挂载。
- Store 进程重启时管理器经 `SERVICEMGR_STORE_RESEG_TAG` 请求监督者从保留根
  **重新派生**四个副本并同步等待全部到达，再用这些副本重建 Store 任务；管理器
  自身不创建、不保留任何 Store 段根。
- QEMU `test-supervisor-store` 运行完整 V5 异步矩阵并追加 `recovery_restart`
  （Store 任务替换后同段重开：确认水位、完成页查询、旧 epoch OPEN `ESTALE`、
  旧 fd 失效与重启前文件 `persist` 读回）与 `supervisor_store` 所有权签认：
  12 个基础 case、`recovery_restart` 与 `supervisor_store` 均 `status=0`，
  Y+792 管理器/监督者 id 为 8/5，`TASKCAP tasks=13`，两轮 case 流逐字节一致。
- 默认镜像以及 `test-restart`（仅 `store-restart`）、`test-supervisor`/
  `test-supervisor-crash`/`test-supervisor-death`/`test-supervisor-restart` 路径
  保持原行为（新分支仅在 `service-supervisor`+`store-restart` 组合编译）。

**仍未做**：管理器/服务整体重启后的新管理器服务重建与名字发布（4c leftover）；
监督者放弃重启时的段释放策略与失败注入；管理器自身死亡后监督者重开段（4b-2
与 4c 组合）；断电/`fsync` 持久与真实盘。DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/protocol.rs`、`libos/linux/c/prima_abi.h` | 新 tag：`SERVICEMGR_STORE_SEGMENT_TAG = 0x5E60…`（监督者→管理器仅映射副本，低 8 位 0=控制段 1..3=卷块）、`SERVICEMGR_STORE_RESEG_TAG = 0x5E61…`（管理器→监督者请求再派生）、`SERVICE_SUPERVISOR_STORE_PROBE_TAG = 0x5F4F…`（C probe 所有权见证查询） |
| `prima-user/src/supervisor.rs` | `store-restart` 下 `run_relay` 在 `spawn_manager` 前 `create_store_roots` 创建 26 页控制段与 3×128 页卷块（`RW`）；`send_store_segments` 对每个根 `cap_derive({Derive,SegMapR,SegMapW})` 并经管理器 `TaskSend` 凭据发送；只接受来自当前管理器 cookie 的 `STORE_RESEG_TAG` 并再次派生同一批根 |
| `prima-user/src/servicemgr.rs` | 组合 feature 下保存 `supervisor_store_received`/`supervisor_store_restart_reseg`；主循环接收 `STORE_SEGMENT_TAG` 校验监督者 cookie 并写入既有 `store_segment`/`store_volume` 槽（重复/未知索引丢弃）；初始移交与 Store 重建均**直接转移**这些仅映射副本（不 `cap_derive`、不保留根）；`SERVICE_RECOVERY_RESTART_TAG` 先 `fetch_supervisor_store_segments` 发送 `STORE_RESEG_TAG` 并阻塞等待四个副本（校验来源 cookie），成功后用同一 Store 重建路径并签认；`SERVICE_SUPERVISOR_STORE_PROBE_TAG` 仅对 C probe cookie 回复两项所有权标志都成立的签认 |
| `libos/linux/c/{prima_abi.h,prima_async_probe.h,stage5_async.c}` | 新 `PRIMA_SUPERVISOR_STORE_PROBE_TAG` 与 `prima_async_probe_supervisor_store` helper（发送查询、校验管理器 cookie 的签认）；`PRIMA_SUPERVISOR_STORE_PROBE` 下在 `recovery_restart` 之后、`close` 之前插入 `supervisor_store` 用例；该镜像同时启用 `PRIMA_STORE_RESTART_PROBE` |
| `xtask/Cargo.toml`、`xtask/src/{image,main}.rs` | 新 feature `supervisor-store = ["service-supervisor", "store-restart"]`；新镜像变体 `AsyncSupervisorStore`（`stage5-async-supervisor-store.elf`，同时定义 `PRIMA_STORE_RESTART_PROBE` 与 `PRIMA_SUPERVISOR_STORE_PROBE`）；新命令 `test-supervisor-store` 两轮断言 13 个基础 case、`recovery_restart`、`supervisor_store` 均 `status=0`、Y+792 id（8/5）、`TASKCAP tasks=13`、case 流跨轮一致 |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -q -p xtask --features supervisor-store -- test-supervisor-store` | PASS：`PASS qemu bios supervisor-store run=1/2`、`PASS DG5SUPERVISORSTORE cases=15 runs=2 manager=8 supervisor=5 tasks=13` |
| `cargo run -q -p xtask --features store-restart -- test-restart` | PASS：`PASS DG5RESTART cases=14 runs=2`（仅 `store-restart` 路径不变） |
| `cargo run -q -p xtask --features service-supervisor -- test-supervisor` | PASS：`PASS DG5SUPERVISOR cases=13 runs=2 manager=8 supervisor=5` |
| `cargo run -q -p xtask --features service-supervisor -- test-supervisor-crash` | PASS：`PASS DG5SUPERVISORCRASH cases=13 runs=2 manager=8 supervisor=5 tasks=12` |
| `cargo run -q -p xtask --features service-supervisor -- test-supervisor-death` | PASS：`PASS DG5SUPERVISORDEATH cases=13 runs=2 manager=8 supervisor=5 tasks=13` |
| `cargo run -q -p xtask --features supervisor-restart -- test-supervisor-restart` | PASS：`PASS DG5SUPERVISORRESTART restart=1 budget=1 runs=2 manager=8->10 supervisor=5 budget_manager=8 last=14 budget_supervisor=5` |
| `cargo run -q -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2`（默认镜像不变） |
| `cargo test -p prima-x86_64-kernel` | PASS：636 passed / 0 failed / 1 ignored |
| `cargo test -p prima-user --features service-supervisor,store-restart` | PASS：45 passed / 0 failed |
| `cargo clippy -p prima-user --features service-supervisor,store-restart --all-targets -- -D warnings`、`cargo clippy -p xtask --features supervisor-store --all-targets -- -D warnings` | PASS |
| `cargo fmt --all -- --check`、`cargo run -q -p xtask -- lint` | PASS：fmt、clippy -D warnings、kernel bare-metal `deny(unsafe_code)`、57 文件零 `unsafe`、S6-X3 边界 |
| `python3 scripts/docs.py self-test`、`build`、`check`、`check --base 6177d73` | PASS |

## 关键语义与反例

- **所有权在监督者而非管理器**：段根由监督者在管理器 Task 创建前铸出，监督者
  不映射内容，只持有根并派生 `{Derive, SegMapR, SegMapW}`（无 `SegDestroy`）
  副本；管理器收到后直接转移给 Store，不保留根、不调用 `memseg_create` 创建
  Store 段（组合 feature 下 `STORE_SEGMENT_PAGES`/`STORE_VOLUME_CHUNK_PAGES`
  常量不再被管理器使用）。
- **重启再派生同一根**：Store 任务替换时管理器没有可复用的根，必须发送
  `STORE_RESEG_TAG`；监督者校验发送者 cookie 为当前管理器后从**同一批根**
  重新派生。`recovery_restart` 中重启前写入的 `/tmp/restart-persist` 以新批次
  读回 `persist`，确认水位 3 仍 `NOT_FOUND`、完成页 seq 4 仍 `COMPLETE`、旧
  OPEN 重发 `ESTALE`、旧 fd 失败，证明四段仍是原物理段且字节未丢。
- **显式所有权签认**：C probe 在 `recovery_restart` 之后经
  `SERVICE_SUPERVISOR_STORE_PROBE_TAG` 查询，管理器仅在“初始四副本来自监督者”
  与“重启前收到监督者再派生的四副本”两者均为真时返回 0；否则返回非零并使
  `supervisor_store` 用例失败。
- **默认与单 feature 路径冻结**：`test-restart`、`test-supervisor`、
  `test-supervisor-crash`、`test-supervisor-death`、`test-supervisor-restart`
  与默认 `test-async` 均重新通过；组合 feature 之外不编译新 tag 分支。
- **能力转移合法性**：监督者移交的是持有者跨 Task 移动的 Capability（发送即
  转移位置），不依赖扩大权限；管理器转发后自身无对应句柄。重复或未知索引副本
  由管理器显式 `cap_drop`，不泄漏。

## 限制

1. **未与管理器重启组合**：`supervisor-store` 使用转发监督者（无 `service-group`）
   路径；`supervisor-restart`（管理器崩溃→销毁旧组→重启新 epoch）尚未创建/
   再派生 Store 段，也未在重启后的管理器重建 Store 服务与名字发布（4c leftover）。
2. **Store 重启仅覆盖任务替换**：`recovery_restart` 由 C probe 请求在批次边界
   销毁并重建 Store 任务，未注入 Admit/Effect/Result 中途崩溃或断电；
   映射失败/再派生失败的错误路径只回 `status=2`，QEMU 未注入失败案例。
3. **段释放策略未实现**：监督者保留根直至自身退出；契约要求“只在监督者放弃
   重启后释放”，当前没有显式释放/销毁路径或放弃重启的机器证据。
4. **仅映射副本的边界面**：派生权限集为 `{Derive, SegMapR, SegMapW}`（内核
   `memseg_map` 需要 `Derive`，故保留映射派生必需位），不含 `SegDestroy`；
   管理器理论上可继续派生地图子集，但未尝试写内容或扩大权限；未做内核侧
   “禁止非 Store 服务读取他人段”的独立负例（由所有权转移与无根句柄结构保证）。
5. **单客户端/单监督者/单轮布局**：只有 C probe 一个客户端与固定 26+3×128 页
   布局；多客户端并发重启、卷块数量变化与真实磁盘持久不在本片。
6. **默认完整回归**：本片改动均在 feature 组合下；默认 `test-async`、kernel
   636、组合 feature host 测试与 lint 通过，未重复运行完整默认 36/72 套件
   （基线见 `7aee81c` 报告/提交摘要）。

## 阶段影响

DG-5-4b-2 的 Store 持久段所有权迁移与重启再派生 QEMU 证据落地：监督者在管理器
之前创建并持有控制段与卷块根，只移交仅映射副本，Store 任务替换时从同一根
重开且内容保留；重启后服务重建/名字发布、监督者放弃重启的段释放、与管理器
重启的组合以及断电持久仍缺，DG-5 不关闭、7-G 不勾选。
