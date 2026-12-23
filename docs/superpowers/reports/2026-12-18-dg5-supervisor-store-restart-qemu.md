---
id: report-dg5-supervisor-store-restart-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4b-2 + 4c：管理器重启后 Store 段根保留与再派生（QEMU）

## 结论与范围

把上一片 `supervisor-store`（监督者持有 Store 26 页控制段与 3×128 页卷块根）
与管理器重启（`supervisor-restart`：受管组销毁 + 新 epoch 管理器）组合到
`supervisor-store-restart`（`service-supervisor` + `service-group` + `store-restart`）：

- 监督者在重启模式下同样在创建 epoch 1 管理器前创建 Store 四段根并派生仅映射
  副本移交；旧 epoch 1 的 V5 矩阵包含 `recovery_restart`，其中 Store 任务替换经
  `SERVICEMGR_STORE_RESEG_TAG` 向监督者请求再派生并通过全部持久性断言。
- 管理器每收齐四个监督者派生副本即向监督者发送新签认
  `SERVICEMGR_STORE_READY_TAG`；监督者在 `destroy_group` 后仍保留 Store 段根
  （不销毁、不释放），为新 epoch 创建管理器时经 `spawn_manager` 重新派生并移交
  四个副本。
- 监督者在测试模式 1 发送的 FINISH 标记中，`restarts` 字节高位 `0x80` 表示
  新管理器已收齐再派生的四个 Store 段副本（值 `0x81` = 1 次重启 + 已就绪）；
  未组合 `store-restart` 的 `test-supervisor-restart` 保持原值 `0x01`。
- QEMU `test-supervisor-store-restart` 两轮通过：14 条 case 流（13 基础用例 +
  `recovery_restart`）一致、旧受管组 8 个成员全部终止（`TASKCAP id=17;dead=1;
  root_cleared=1;tasks=6`）、epoch 2 新管理器 id 8→10、Y+760 标记
  `0x5245` + epoch 2 + restarts `0x81` + 监督者 id 5。
- 既有 `test-supervisor-restart`、`test-supervisor-store`、`test-restart`、
  默认 `test-async` 路径行为不变；默认镜像不编译新分支。

**仍未做**：新 epoch 管理器仍未重建服务栈/重新注册名字（4c leftover）；新管理器
虽持四个段副本但未创建 Store 服务，因此重启后没有客户端重新访问 Store 数据的
端到端证据；监督者放弃重启时的段释放策略、失败注入与断电持久未覆盖。DG-5 不
关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/protocol.rs` | 新 tag `SERVICEMGR_STORE_READY_TAG = 0x5E62…`：管理器收齐监督者派生的四个 Store 段副本后向监督者签认 |
| `prima-user/src/servicemgr.rs` | 组合 feature 下新增 `store_ready_sent`；`SERVICEMGR_STORE_SEGMENT_TAG` 收下四个槽（`store_segment` + 三个 `store_volume`）均非空时向 `init_id/init_cap` 发送一次 `STORE_READY_TAG`；其余初始移交/重启再派生路径沿用上一片实现 |
| `prima-user/src/supervisor.rs` | `restart` 模块 `GuestHost` 在 `store-restart` 下保存 `store_roots` 与 `store_ready`；`restart::run` 在 epoch 1 创建管理器前 `create_store_roots` 并在创建后 `send_store_segments`；`spawn_manager` 为新 epoch 再派生（失败时销毁新管理器/栈并返回 `false`）、`destroy_group` 保留段根且清零 `store_ready`；消息循环处理当前管理器 cookie 的 `STORE_RESEG_TAG`（再派生）与 `STORE_READY_TAG`（置位）；测试模式 1 的 FINISH 标记要求 `store_ready` 且 `restarts` 字节置 `0x80`（未组合时不置位） |
| `xtask/Cargo.toml`、`xtask/src/{image,main}.rs` | 新 feature `supervisor-store-restart = ["supervisor-restart", "store-restart"]`；新镜像 `AsyncSupervisorStoreRestart`（`stage5-async-supervisor-store-restart.elf`，同时定义 `PRIMA_STORE_RESTART_PROBE` 与 `PRIMA_SUPERVISOR_RESTART_PROBE`）；新命令 `test-supervisor-store-restart` 两轮断言 13 基础用例 + `recovery_restart`、Y+760 重启标记（marker `0x5245`/epoch 2/restarts `0x81`/监督者 id）、Y+792 id（管理器 8、监督者 5）、新管理器 id ≠ 旧管理器、`TASKCAP dead=1;root_cleared=1;tasks=6` 与跨轮 case 流一致 |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -q -p xtask --features supervisor-store-restart -- test-supervisor-store-restart` | PASS：`PASS qemu bios supervisor-store-restart run=1/2`、`PASS DG5SUPERVISORSTORERESTART cases=14 runs=2 manager=8->10 supervisor=5 tasks=6` |
| `cargo run -q -p xtask --features supervisor-restart -- test-supervisor-restart` | PASS：`PASS DG5SUPERVISORRESTART restart=1 budget=1 runs=2 manager=8->10 supervisor=5 budget_manager=8 last=14 budget_supervisor=5`（无 `store-restart` 时 restarts 仍为 `0x01`） |
| `cargo run -q -p xtask --features supervisor-store -- test-supervisor-store` | PASS：`PASS DG5SUPERVISORSTORE cases=15 runs=2 manager=8 supervisor=5 tasks=13` |
| `cargo run -q -p xtask --features store-restart -- test-restart` | PASS：`PASS DG5RESTART cases=14 runs=2` |
| `cargo run -q -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2` |
| `cargo test -p prima-x86_64-kernel` | PASS：636 passed / 0 failed / 1 ignored |
| `cargo test -p prima-user --features service-supervisor,store-restart,service-group` | PASS：45 passed / 0 failed |
| `cargo clippy -p prima-user --features service-supervisor,store-restart,service-group --all-targets -- -D warnings`、`cargo clippy -p xtask --features supervisor-store-restart --all-targets -- -D warnings`、`cargo clippy -p xtask --features supervisor-restart --all-targets -- -D warnings` | PASS |
| `cargo fmt --all -- --check`、`cargo run -q -p xtask -- lint` | PASS：fmt、clippy -D warnings、kernel bare-metal `deny(unsafe_code)`、57 文件零 `unsafe`、S6-X3 边界 |
| `python3 scripts/docs.py self-test`、`build`、`check`、`check --base 57c9f06` | PASS |

## 关键语义与反例

- **段根跨管理器死亡保留**：`destroy_group` 只销毁旧受管组、旧栈与旧管理器 cap，
  不触碰 `store_roots`；`spawn_manager` 每次创建新 epoch 都从同一批根重新派生
  `{Derive, SegMapR, SegMapW}` 副本，旧管理器/旧 Store 不持根。
- **新 epoch 就绪签认**：新管理器收齐四个副本后才发 `STORE_READY_TAG`，监督者
  只有在 `store_ready` 为真时才发 FINISH 标记并置 `restarts` 高位；若任一副本未
  送达，标记不会出现（QEMU 超时/断言失败），不会误报半发布。
- **旧路径字节冻结**：未组合 `store-restart` 的 `test-supervisor-restart` 仍两轮
  通过且 `restarts=0x01`；`test-supervisor-store`（无 `service-group`）的
  `STORE_READY` 消息由转发监督者忽略；`test-restart` 与默认 `test-async` 不变。
- **epoch 1 持久性仍成立**：组合镜像的 `recovery_restart` 在管理器自毁前运行，
  验证监督者再派生同一段后 Store 重开与持久数据/水位/旧句柄规则。
- **发送者校验**：`STORE_RESEG_TAG`/`STORE_READY_TAG` 只在发送者 cookie 等于
  当前管理器 cookie 时被监督者接受；段副本仍只在管理器 cookie 匹配时接收。

## 限制

1. **新 epoch 未重建服务**：epoch 2 管理器仅建组、发 HELLO/销毁副本、收下四个
   Store 段副本并签认，不重建服务任务、不重新注册 Namespace 名字，也不创建
   Store 服务；重启后没有客户端重新访问 Store 数据的端到端证据（4c leftover）。
2. **仅移交层组合**：本片证明段根保留、再派生与就绪签认，不证明新管理器已把
   副本交回 Store 或恢复会话；新管理器的四个副本在测试结束时仍由管理器持有。
3. **测试控制面**：`STORE_READY_TAG` 高位标记与 `PRIMA_SUPERVISOR_RESTART_PROBE`
   仅 feature 构建产生；`restarts` 字节高位 `0x80` 是组合 feature 标记，不构成
   长期 ABI。
4. **释放与失败注入未做**：放弃重启/预算耗尽时监督者仍未显式释放段根；段移交
   失败、Store 重启失败与再派生失败未被 QEMU 注入（仅在发送失败时 idle/销毁
   新管理器）。
5. **单管理器/单客户端/单轮布局**：只有一次管理器重启与固定 26+3×128 页布局；
   多客户端并发、断电/`fsync` 与真实盘持久不在本片。
6. **默认完整回归**：改动均 feature-gated；默认 `test-async`、kernel 636、
   组合 feature host 测试与 lint 通过，未重复运行完整默认 36/72 套件（基线见
   `7aee81c` 报告/提交摘要）。

## 阶段影响

DG-5-4b-2 与 4c 在移交层组合落地：监督者跨管理器死亡保留 Store 段根并在新
epoch 创建后从同一根再派生，新管理器收齐签认；服务重建/名字发布、客户端重连、
段释放策略与断电持久仍缺，DG-5 不关闭、7-G 不勾选。
