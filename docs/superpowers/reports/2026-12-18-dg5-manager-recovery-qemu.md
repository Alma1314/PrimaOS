---
id: report-dg5-manager-recovery-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4c：管理器重启后的服务重建、稳定名字再授权与客户端重连（QEMU）

## 结论与范围

在 `supervisor-store-restart` 基础上新增 feature 组合
`manager-recovery = ["supervisor-store-restart", "prima-user/manager-recovery"]`
（prima-user 侧隐含 `service-group` + `service-supervisor` + `store-restart`），
把上一片的“移交层再派生”推进为端到端恢复：

- 监督者按 epoch 转发每次管理器 HELLO；`init` 在收尾循环再次收到 HELLO 时派生
  根 Namespace 副本并重发 `SERVICE_SETUP_TAG`，使新 epoch 管理器可重建服务与发布名字。
- 恢复模式管理器（`TaskSpec.name = epoch`，非零）跳过旧共享段协商流程，复用
  `create_service`（回收 Dead 槽）重建 log/ns/store 与 tty，按监督者派生的四段根
  重新启动 Store，并在 Store 处理完段与探针后撤销旧 `fs`/`svc` 绑定、把自身发送
  凭据重新绑定到根 Namespace 的 `fs`，随后才向监督者发送 `STORE_READY`。
- 受管组外的幸存 C 探针任务通过 `TASK_INFO(8)` + `SYS_NS_RESOLVE("fs")` 取得
  面向新管理器的发送凭据与新授权；同 Task cookie 重连新 Store，查询旧完成结果、
  拒绝旧句柄、去重同序号并读回旧文件内容。
- 监督者仅在 Store 重建/名字发布且客户端恢复完成两者都到达后发送 FINISH 标记；
  `restarts` 字节为 `0xC0`（0x80 监督者 Store 就绪 + 0x40 客户端恢复完成；低 6 位
  重启计数因管理器就绪触发预算成功清零而为 0）。

`test-manager-recovery` 两轮通过（15 条 `S9ASYNC` 流一致）；默认 `test-async` 与
`test-restart`、`test-supervisor-store`、`test-supervisor-store-restart`、
`test-supervisor-restart` 行为不变；`xtask lint`、组合 feature host 测试与 fmt 通过。

**仍未做**：恢复模式只重建 log/ns/store/tty（alpha/beta/driver 未重建）；幸存客户端
仍为 feature-only C 探针（默认 LibOS 客户端未接入恢复会话）；监督者放弃重启时的段
释放、段移交/再派生失败注入、断电持久、多客户端与并发崩溃、Gate 请求身份未覆盖。
DG-5 不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/protocol.rs` | 新 tag `SERVICE_RECOVERY_FINISHED_TAG = 0x5F50…`（幸存客户端→管理器）与 `SERVICEMGR_RECOVERY_READY_TAG = 0x5E63…`（管理器→监督者） |
| `libos/linux/c/prima_abi.h` | 增加 `PRIMA_SYS_NS_RESOLVE=26` 与 `PRIMA_RECOVERY_FINISHED_TAG` |
| `prima-initgen/src/lib.rs`、`code.rs` | `Manifest.manager_recovery`：仅 feature 镜像生成额外的收尾循环 HELLO 分支——保存新管理器 send cap 到 Y+784（不覆盖 Y+792 初始 HELLO 见证），发 WAKE 并经 `SYS_CAP_DERIVE` 派生根 Namespace 副本发送 `SERVICE_SETUP_TAG`；新增两页内生成的 host 测试 |
| `prima-user/src/servicemgr.rs` | `recovery_mode = _name_raw != 0`；恢复模式仅创建基础服务（log/ns/store）与 tty 且以 `task_create_reclaim` 回收 Dead 槽；共享段缺失时跳过仅首次协商的 `segment` 分支但继续 `probe_sent` 段交接；Store 探针应答后撤销旧 `fs`/`svc` 绑定并发布新 `fs` 绑定+解析授权，延后 `STORE_READY_TAG`；接受恢复会话注册（`recovery_authorized`）并记录客户端 cookie；转发 `SERVICE_RECOVERY_FINISHED_TAG`；`USER_SEG_VA` 见证写改用 `segment.is_some()` 守卫；恢复模式抑制旧 CIO 见证；C 探针在 feature 下使用根 Namespace 为父且不入受管组 |
| `prima-user/src/supervisor.rs` | `GuestHost` 增 `recovery_done`；`spawn_manager_from` 增 `task_name`（首实例 0，重启实例 = epoch）；feature 下每次管理器 HELLO 都转发并刷新 Y+784；`STORE_READY_TAG` 同时置 `ready`；处理 `SERVICEMGR_RECOVERY_READY_TAG`；FINISH 条件要求 `store_ready && recovery_done`，组合 feature 下 `restarts = (count & 0x3f) \| 0xc0` |
| `prima-user/src/tty.rs` | `manager-recovery` 构建下抑制旧 `TTYIN|`/`TTYOUT|` 见证输出（保留字节流与 `STAGE5_TTY_ACK_TAG`），避免重启后首两字节与探针行交错 |
| `libos/linux/c/prima_async_probe.h`、`stage5_async.c` | 新宏 `PRIMA_MANAGER_RECOVERY_PROBE`：`prima_async_probe_resolve_new_manager`（轮询根 Namespace 的 `fs` 解析并更新发送凭据）、`prima_async_probe_confirm`、`prima_async_probe_manager_recovery`（重启前未确认 seq9 OPEN + seq10 WRITE；重启后查询 seq3 NOT_FOUND/seq9 COMPLETE、重放 seq9 得 ESTALE、旧 fd 写失败、新 `mgr-after` 独占创建、重连去重同 fd、读回 `mgr-persist`、确认水位 15）与收尾 `prima_async_probe_manager_recovery_done` |
| `xtask/Cargo.toml`、`xtask/src/{image,main}.rs` | 新 feature `manager-recovery`、镜像 `AsyncManagerRecovery`（`stage5-async-manager-recovery.elf`，同时定义 `PRIMA_STORE_RESTART_PROBE` 与 `PRIMA_MANAGER_RECOVERY_PROBE`）及命令 `test-manager-recovery`：两轮断言 13 基础用例 + `recovery_restart` + `manager_restart`、Y+760 标记（marker `0x5245`/epoch 2/restarts `0xC0`/监督者 id）、新管理器 id ≠ 旧管理器与监督者、`TASKCAP dead=0;root_cleared=0;tasks=11` 与跨轮 case 流一致 |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` | PASS：`PASS DG5MANAGERRECOVERY cases=15 runs=2 manager=8->10 supervisor=5`；两轮均 `dead=0;root_cleared=0;tasks=11` |
| `cargo run -q -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2` |
| `cargo run -q -p xtask --features supervisor-store-restart -- test-supervisor-store-restart` | PASS：`PASS DG5SUPERVISORSTORERESTART cases=14 runs=2 manager=8->10 supervisor=5 tasks=6` |
| `cargo run -q -p xtask --features supervisor-restart -- test-supervisor-restart` | PASS：`PASS DG5SUPERVISORRESTART restart=1 budget=1 runs=2 manager=8->10 supervisor=5 budget_manager=8 last=14 budget_supervisor=5` |
| `cargo run -q -p xtask --features supervisor-store -- test-supervisor-store` | PASS：`PASS DG5SUPERVISORSTORE cases=15 runs=2 manager=8 supervisor=5 tasks=13` |
| `cargo run -q -p xtask --features store-restart -- test-restart` | PASS：`PASS DG5RESTART cases=14 runs=2` |
| `cargo test -p prima-initgen` | PASS：3 passed（含新 `manager_recovery_generates_within_two_pages`） |
| `cargo test -p prima-user --features manager-recovery` | PASS：45 passed / 0 failed |
| `cargo clippy -p prima-user --features manager-recovery --all-targets -- -D warnings`、`cargo clippy -p xtask --features manager-recovery --all-targets -- -D warnings` | PASS |
| `cargo fmt --all -- --check`、`cargo run -q -p xtask -- lint` | PASS：fmt、clippy -D warnings、kernel bare-metal `deny(unsafe_code)`、57 文件零 `unsafe`、S6-X3 边界 |

## 关键语义与反例

- **服务重建与绑定发布顺序**：新管理器在收到 `SERVICE_SETUP_TAG` 后重建基础服务；
  Store 未处理完监督者派生的段与探针前不发布 `fs`，也不发送 `STORE_READY`；因此
  监督者 FINISH 不会先于实际可服务实例出现。
- **重新授权而非复活旧授权**：旧管理器的任务与组已销毁；新管理器在根 Namespace 中
  撤销旧 `fs`/`svc` 并绑定新的发送凭据。幸存客户端必须重新解析 `fs` 才拿到指向新
  管理器的 TaskSend；旧发送凭据目标已失效，不能送达新实例。恢复会话注册还要求
  发送者存活、实例已发布并记录其 Task cookie。
- **结果保持与旧句柄失效**：重启前未确认的 seq9 完成结果在管理器+Store 重启后仍可
  `QUERY` 为 `COMPLETE` 且 fd 一致；重放同一 OPEN 批得到 `ESTALE` 而非再次执行；
  旧 fd 在新实例中的写请求返回非零错误；已确认的 seq3 仍为 `NOT_FOUND`（持久水位）。
- **去重与数据持久**：重启后新实例创建 `/tmp/mgr-after` 的独占 OPEN 在重连后同序号
  重发返回记录页（同 fd、未二次执行）；重启前写入 `/tmp/mgr-persist` 的 7 字节
  在重启后异步打开读回 `persist`。
- **回归冻结**：`manager-recovery` 外的构建路径保持原 init 生成字节（hash 测试）、
  默认/旧 feature 测试行为与断言通过；`tty` 见证仅在该 feature 下抑制，其他镜像
  仍输出原 TTYIN/TTYOUT/CIO 行。

## 限制

1. **重建范围有限**：恢复模式只重建 log/ns/store 与 tty；alpha/beta/driver 未重建，
   网络/块设备等 7-F/DRV 组件恢复不在本片。
2. **客户端仍为 feature-only 探针**：默认 C/LibOS 客户端仍未默认使用恢复会话；
   C 探针以 `PRIMA_MANAGER_RECOVERY_PROBE` 专用代码驱动，`/tmp` 路径与 seq 布局是
   固定测试编排。`S9ASYNC` 行在重启前依赖 epoch1 tty，恢复后输出也经重建 tty。
3. **授权模型边界**：新授权的可验证依据是根 Namespace 中按发布顺序重建的 `fs`
   绑定与内核认证的发送者 cookie；这是单一受管客户端场景的策略，不是通用多租户
   准入/撤销策略。旧 `svc` 绑定在恢复时被移除但不再重建。
4. **测试控制面**：`restarts` 的 `0x80/0x40` 高位、`manager_restart` 用例与
   FINISH 收尾约定均为 feature-only 测试控制面，不构成长期 ABI。
5. **未覆盖的恢复义务**：监督者放弃重启/预算耗尽时的 Store 段根显式释放与失败
   注入、段移交/再派生失败、Store 重启失败、并发组件崩溃、多客户端、整机断电与
   真实盘提交仍未做；Gate 请求稳定 id 与外部对端仍按冻结协议排除。
6. **默认完整回归**：改动均 feature-gated；本轮运行了上述 5 个恢复/异步 QEMU 命令、
   lint、initgen 3、组合 feature host 45；未重复默认 36/72 全量套件（基线见
   `0f6739f` 提交摘要）。

## 阶段影响

DG-5-4c 的“新 epoch 重建服务栈、重新注册 Namespace 名字并发布新服务 epoch、幸存
客户端同请求身份查询/续发”缺口在基础服务范围内取得 QEMU 两轮证据；段释放策略、
失败注入、默认客户端接入、驱动/LibOS 范围与断电持久仍缺，DG-5 不关闭、7-G 不勾选。
