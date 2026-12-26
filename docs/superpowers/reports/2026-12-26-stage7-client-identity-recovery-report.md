---
id: report-stage7-client-identity-recovery
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: current
updated: 2026-12-26
---

# 阶段 7 客户端稳定身份、有界恢复、服务端独立授权与动态装载重试（宿主证据）

## 结论与范围

本片按[九轨缺口审查](2026-12-26-stage7-gap-review.md)的优先场景第 2 行与 7-A/7-E/7-G
问句，在 owned 文件内交付默认 Rust Linux 代理客户端的稳定 `ClientRequestId` 恢复路径、
Store 代理身份修正、服务端独立策略/授权拒绝、以及 Linux 装载后的有界请求恢复重试。
补充契约见[客户端身份与有界恢复](../specs/2026-12-26-stage7-client-identity-recovery.md)，上位为
[DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)与
[7-E 动态链接契约](../specs/2026-12-22-stage7-7e-dynamic-linking-contract.md)。

**证据范围是宿主单元测试、宿主编译检查与 bare-metal 编译检查，以及在 lead 隔离工作树
`/tmp/lead-capq` 内实跑的八项 QEMU（`test-linux-proxy`、`test-abi-isolation`、
`test-abi-whitelist`、`test-linux`、`test-linux-dyn`、`test-dyn`、`test-manager-recovery`、
`test-crash-points`，均两轮一致）；其余 QEMU、完整 workspace、lint 汇总与文档
build/check 未运行。** 首次 `test-linux-proxy` QEMU 失败及根因/修复记录在本报告
“失败与修复记录”；共享工作树中并行成员有未完成改动，宿主验收在隔离 overlay
`/tmp/client-identity` 完成。**不勾选 7-A/7-E/7-G**，不修改阶段退出条件、预算或白名单，
也不声称组织级独立复核已完成。

## 基线与输入

- 基线提交：`6a35b06dca7fbab22573cc1f5e1191f31d54293f`（master 工作树开工时干净）。
- 实现期间共享工作树出现其他成员未提交修改（`prima-runtime/src/device/quota.rs` 等），
  因此宿主验收使用 `git archive 6a35b06` 到 `/tmp/client-identity` 后仅叠加本片 owned
  文件；未将共享树状态记为通过。基线副本与 overlay 哈希：

| 文件 | SHA-256 |
|---|---|
| `prima-runtime/src/recovery.rs` | `b0606be95b25d1a66898a9d36d4a681efac034e576c1c86ff4dcb9c3c4a4ed9b` |
| `prima-runtime/src/recovery/client.rs` | `635d6095896180a1f10fce1538d21ce6ffa9b009ee3bad3abb9f365f3cb4de15` |
| `prima-user/src/proxy.rs` | `e6c1b1fe882b227a6be631360c315f7d441f80861b8e18cb709e01a0f1f0e880` |
| `user/services/src/service.rs` | `4189c5abfd48b33e259889efdc47e4a9fd3f26d56ca81ef4d772b69c8f76a5ff` |
| `libos/linux/src/linux_store.rs` | `24e4f046632fcd8d7c4f8661dc82ffa7713973608a34cd6c41e1e0b549359d6c` |
| `libos/linux/src/dynamic.rs` | `3c52cd88ba3ba5c5c09e618cff7a64f9fcd6dc5df57b7c12a3a5e21de8f45a83` |
| `libos/linux/src/linux_process.rs` | `d6920053dfa9e4092bc4264198affd321a774a8d0645c309cb71381c5c128129` |

- QEMU 输入（仅编译/测试引用，未执行 QEMU）：`PRIMA_LINUX_ELF` 指向
  `target/ci-inputs/busybox/usr/bin/busybox`，SHA-256
  `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`（D12）。
- 参考报告：[7-E 动态链接完成](2026-12-22-7e-dynamic-linking-completion.md)、
  [7-F 设备与持久化](2026-12-22-stage7-7f-devices-iommu-persistence.md)、
  [7-A 双人格隔离](2026-12-19-7a-dual-personality-isolation-whitelist.md)、
  [DG-5 管理器恢复](2026-12-18-dg5-manager-recovery-qemu.md)、
  [DG-5 监督者/Store 重启](2026-12-18-dg5-supervisor-store-restart-qemu.md)；profile 契约见
  [7-A profile](../specs/2026-12-19-stage7-7a-dual-personality-profile.md)。

## 实现内容

| 路径 | 修改 | 作用 |
|---|---|---|
| `prima-runtime/src/recovery/client.rs`、`recovery.rs` | 导出 `EffectClass`、`classify_request_page`、`QueryTracker`、`RecoveryStep`、`Resolution`、`decide_class`、`resolve`、身份与水印辅助函数 | 默认客户端有界查询/对账/`Unknown` 规则；写、刷盘、外部网络副作用在 `Unknown` 下不自动重放；对账 `Applied`/`NotApplied` 不伪造成功；`InProgress` 最多 8 次轮询后仅同 id 串行重试一次；查询失败不重放；`NotFound` 按确认水位区分受理前与窗口越过；续发不回退且快进上限 1024 |
| `user/services/src/service.rs` | `AsyncChannel.identity`；`async_request` 身份校验与确认/查询/WAL 使用身份；`retire` 清身份；直接 v1/v2 路径改用会话策略视图；策略注册校验；NS 能力与持久段来源/类型校验；代理注册改调 Store 独立复核；`EffectPending` 重试时显式记录 `Unknown` 以便确认水位回收（查询仍为 UNKNOWN） | 代理 WAL 身份改为管理器认证的应用 Task cookie，槽位复用不命中旧结果；错误授权即使绕过管理器也被 Store 拒绝；直接会话不再用服务根替代策略视图；未决副作用可回收且不伪造成功 |
| `prima-user/src/proxy.rs` | `valid_session_policy`、`authorize_proxy_add` 与宿主测试 | Store 侧独立拒绝跨策略、伪造 TaskSend 目标、无 generation 或非管理器绑定 |
| `libos/linux/src/linux_store.rs` | `Remote` 默认客户端：`ASYNC_OPEN_RECOVERY`、水位续发、`skip_to` 有界快进、完成后 `ASYNC_CONFIRM`、非阻塞接收与 Store 存活性检测、`recover_store` 重新注册会话/代理条目并保留序号、`resolve_pending` 查询/有界轮询/同 id 重试/`Unknown` 明确失败、查询结果页读取、`accept_store` 有界等待 | 回复丢失或 Store 死亡后同一身份查询/对账；有证据（`Complete`）才成功；写/刷盘类 `Unknown` 返回 `-EIO` 且不重放；重复 id 由 Store 返回既有结果；失败回复与会话重置不当作成功 |
| `libos/linux/src/dynamic.rs`、`linux_process.rs` | `should_retry_load`（仅 `-EIO/-EAGAIN`，上限 1 次）；exec 镜像替换后的旧 fd 关闭/会话重开有界重试 | Linux 路径装载后的 Store 请求恢复有界，不越过已完成的 `/dyn/dhello` 白名单与 ELF 校验 |

设计取舍与不变量：

- 未改变任何冻结 wire 标签或记录格式；复用既有 `ASYNC_OPEN_RECOVERY`/`ASYNC_QUERY`/
  `ASYNC_CONFIRM` 与 WAL 字段。默认 Rust 代理客户端现在默认使用恢复会话并发送确认，
  这是行为变化，记录于补充契约并留待 QEMU 复核；C 探针/直接客户端路径未改。
- 服务端 `client_cookie` 对代理会话取值由代理 Task cookie 修正为应用 Task cookie，
  与 DG-5“客户端 Task 实例 cookie”及 7-A“管理器认证主体”一致；C 探针使用直接会话，
  身份值不变。
- 无内核、预算、白名单、AUT 能力或共享段布局放宽；未新增依赖、feature 或共享文件声明。

## 命令与结果

均在隔离副本 `/tmp/client-identity` 执行；原始日志位于 `/tmp/ci-*.log`。

| 命令/输入 | 退出码 | 结果摘要 | 证据范围 |
|---|---|---|---|
| `cargo test -p prima-runtime --lib --offline` | 0 | 94 passed / 0 failed（含新增 9 项恢复客户端测试） | host |
| `cargo test -p prima-user --lib --offline` | 0 | 47 passed / 0 failed（含新增 `store_independently_rejects_wrong_policy_and_foreign_subjects`） | host |
| `cargo test -p prima-linux --lib --offline` | 0 | 24 passed / 0 failed（含新增 `load_recovery_retry_is_bounded_and_never_retries_whitelist_errors`） | host |
| `PRIMA_LINUX_ELF=.../busybox cargo test -p prima-linux --lib --features linux-probe --offline` | 0 | 25 passed / 0 failed | host |
| `cargo check -p prima-services --offline` | 0 | 通过 | host/静态 |
| `cargo check -p prima-services --features store-restart,manager-recovery,revoke-probe,disk-test --offline` | 0 | 通过 | host/静态 |
| `PRIMA_LINUX_ELF=... cargo check -p prima-linux --no-default-features --features linux-probe --target x86_64-unknown-none --offline` | 0 | 通过（lean 代理裸机构建） | bare-metal 静态 |
| `cargo check -p prima-services --target x86_64-unknown-none --features store-restart,manager-recovery,revoke-probe --offline` | 0 | 通过 | bare-metal 静态 |
| `rustfmt --edition 2024 --check <7 个 owned 文件>` | 0 | 通过 | 格式（仅 owned 文件） |
| `python3 scripts/docs.py self-test` | 0 | `PASS docs self-test: Markdown, metadata, search, determinism, lifecycle, Git recovery, change guards`；未运行 build/check，由 lead 执行 | 文档 |
| `PATH=/usr/lib/llvm-18/bin:$PATH PRIMA_LINUX_ELF=/tmp/lead-capq/target/ci-inputs/busybox/usr/bin/busybox cargo run --offline -q -p xtask --features linux-proxy-lean -- test-linux-proxy`（`/tmp/lead-capq` = HEAD `7f38d1a` + 本片 7 个 owned 文件；修复自代理后） | 0 | `PASS S7PROXY abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7`；首次含 `S7NA ... status=1` 的失败保留在 `/tmp/lead-client-proxy.log` | QEMU |
| 同上 `test-abi-isolation` | 0 | `PASS qemu bios abi-isolation mode=quota/fault run=1/2`、`PASS S7ISOLATION quota=1 fault=1 runs=2` | QEMU |
| 同上 `test-abi-whitelist`（`--features linux-proxy-lean`） | 0 | `PASS qemu bios abi-whitelist run=1/2`、`PASS S7WHITELIST linux=cat-shared native=sbase_cat shared=1 runs=2` | QEMU |
| `cargo run --offline -q -p xtask --features linux-probe -- test-linux`（lead，同环境） | 0 | 两轮 `PASS S6LINUX round=1/2` 与 `pinned=1 applets=6 probes=2 ...` | QEMU |
| 同上 `test-linux-dyn` | 0 | 两轮 `PASS 7ELINUX round=1/2 whitelist=1 dynamic_elf=1 ldso=1 tls=1 negatives=4 retry=1 host_match=1` | QEMU |
| `cargo run --offline -q -p xtask -- test-dyn`（lead，同环境） | 0 | 两轮 `PASS qemu bios DYN run=1/2`、`PASS 7EDYN path=native cases=6 runs=2` | QEMU |
| `cargo run --offline -q -p xtask --features manager-recovery -- test-manager-recovery` | 0 | 两轮 `PASS qemu bios manager-recovery run=1/2`、`PASS DG5MANAGERRECOVERY cases=15 runs=2 manager=8->10 supervisor=5` | QEMU |
| `cargo run --offline -q -p xtask --features store-restart -- test-crash-points` | 0 | 两轮 `PASS qemu bios crash-points run=1/2`、`PASS DG5CRASHPOINTS cases=6 runs=2` | QEMU |

未运行：`cargo fmt --all`、`cargo test --workspace`、`cargo xtask lint`、其余 QEMU 命令
（`test-async`、`test-restart`、`test-supervisor-store-restart`）、`docs.py build/check`、
Lean/形式模型检查。原因：共享工作树含其他成员未完成改动，其余 QEMU/串行汇总由 lead
或干净候选全组执行。

## QEMU 与联合验收命令/断言建议（由 lead 执行）

环境：仓库根执行，PATH 前置 `/usr/lib/llvm-18/bin`；
`PRIMA_LINUX_ELF=$PWD/target/ci-inputs/busybox/usr/bin/busybox`
（SHA-256 `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`）。
本片 owned 改动无需 lead 合入任何共享文件即可编译；下表既含最小回归集，也含需要共享
文件（非 owned）的专项扩展。

| 命令（仓库根） | 特征/输入 | 预期见证（沿用现有断言，不改写） | 受本片行为变化影响 |
|---|---|---|---|
| `cargo run -q -p xtask --features linux-proxy-lean -- test-linux-proxy` | lean 代理镜像 | `PASS S7PROXY abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7`；每轮 `S6EXIT\|case=cat;status=0`、`M4-fork`、`cat-shared`、`fork-limit` 与 `S7NEGDONE\|fail=0` | **是**：Linux 侧 `prima-linux-proxy` 的 v2 `Remote` 全部批改走恢复会话+WAL+确认；原生侧 v1 负例不变 |
| `cargo run -q -p xtask --features linux-proxy-lean -- test-abi-isolation` | 同上 | `PASS S7ISOLATION quota=1 fault=1 runs=2`；每轮 `S7AUTH\|caller=native;view=linux;errno=13`、`S7QEX\|side=native;errno=24;held=8;status=0`、`S7ISOQ\|case=quota;exhausted=native;other=linux;progress=1;status=0`、`S7LX\|read=1;proxy=1;status=0`、`S7QOK\|read=1;status=0`、`S7FOK\|side=native;reads=3;status=0`、`S7ISO\|mode=fault;fault=linux;survivor=native;progress=1;status=0` | **是**：Linux 侧恢复会话+确认；故障模式销毁 Linux 任务后 Store 回收恢复通道 |
| `cargo run -q -p xtask --features linux-proxy-lean -- test-abi-whitelist` | 同上 | `PASS S7WHITELIST linux=cat-shared native=sbase_cat shared=1 runs=2`；两轮 `S6EXIT\|case=cat-shared;status=0`、`S7LX\|read=1;proxy=1;status=0`、shared `\n`、`S7WHL\|linux=1;native=1;shared=1;proxy=1;status=0` | **是**：Linux 侧恢复会话+确认 |
| `cargo run -q -p xtask --features linux-probe -- test-linux` | 需 `PRIMA_LINUX_ELF` | 既有 `PASS S6REF cases=11 pinned_guest=1 same_elf=1` 与两轮 `PASS S6LINUX round={1,2} ...` | 否（`prima-linux` + 进程内 `Local` store；仅 `linux_process::exec` 有界重试循环影响，应为原字节） |
| `cargo run -q -p xtask --features linux-probe -- test-linux-dyn` | 需 `PRIMA_LINUX_ELF` | 两轮 `PASS 7ELINUX round=1/2 whitelist=1 dynamic_elf=1 ldso=1 tls=1 negatives=4 host_match=1`；`entry=75`、`retry=1`、`S6EXIT\|case=DYN;status=0` | 否（`LINUX_DYN` 不在 proxy 选择内，走 `Local`；动态白名单未改） |
| `cargo run -q -p xtask -- test-dyn` | 默认镜像 | 两轮 `PASS qemu bios DYN run=1/2`、`PASS 7EDYN path=native cases=5 runs=2`、`entry=77`、`retry=1` | 否（原生 C 探针不经过 Rust `Remote`） |
| `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` | 组合镜像 | 两轮 `PASS DG5MANAGERRECOVERY cases=15 runs=2 manager=8->10 supervisor=5`、`S9ASYNC\|case=manager_restart_dynamic_tls;status=0`、`dead=0;root_cleared=0;tasks=11` | 中性（C 直接客户端仍普通 `ASYNC_OPEN`；仅 EffectPending 显式 Unknown 结算与直接策略视图修正） |
| `cargo run -q -p xtask --features store-restart -- test-crash-points` | 崩点镜像 | 两轮 `PASS qemu bios crash-points run=1/2`；`S9ASYNC\|case=crash_before_admit/after_admit/after_effect/after_exec/after_result;status=0` 与 `crash_points_dynamic_tls` | 中性：`after_effect` 重试后仍回 `EAGAIN`；服务端把 EffectPending 显式结算为 Unknown，查询仍 UNKNOWN |
| `cargo run -q -p xtask -- test-async` | 默认 | `PASS P3ASYNC cases=13 runs=2` | 否（C 直接客户端） |
| `cargo run -q -p xtask --features store-restart -- test-restart` | store-restart | `PASS DG5RESTART cases=14 runs=2` | 否（C 直接客户端） |
| `cargo run -q -p xtask --features supervisor-store-restart -- test-supervisor-store-restart` | 组合 | `PASS DG5SUPERVISORSTORERESTART cases=14 runs=2 manager=8->10 supervisor=5 tasks=6` | 否（C 直接客户端） |

需要 lead 合入的共享文件/xtask 改动（非 owned，本片未改；仅为补齐剩余 QEMU 专项）：

1. **默认 Rust 代理客户端跨 Store 重启的端到端 QEMU 场景**：需在
   `user/services/src/servicemgr.rs`（`store-restart` 的 `SERVICE_RECOVERY_RESTART_TAG`
   当前只接受 `restart_probe_cookie`，约 1036–1041 行）允许 Linux 代理服务 cookie 触发
   Store 销毁/重建并保留段根，且在 `xtask/src/main.rs` + `linux_proxy.rs` 增加命令（例如
   `test-linux-proxy-restart`）编排两轮：Linux 代理发出 WRITE/OPEN 后 Store 被杀重建，
   客户端以同一应用 cookie 重连并查询/确认，断言无第二次写副作用、旧 fd 重放 `ESTALE`、
   新独占 OPEN 成功、原 `S7PROXY` 正例仍成立；未放宽冻结事件。
2. **驱动任务死亡下的动态应用续执行**：现有 `test-manager-recovery` 只覆盖管理器/Store
   重启；需合并共享树 `driver-death` 专项并在 `xtask/src/{image,main}.rs` 增加组合镜像
   （`manager-recovery` + 驱动死亡注入），断言 `S9ASYNC|case=manager_restart_dynamic_tls;status=0`、
   `entry=77`、FS 恢复与 supervisor 任务计数不变；C 侧联动在 `libos/linux/dyn/stage5_dyn.c`
   （非 owned）。
3. **7-A 绕管理器注入与多核另一域进展**：需在 `user/probes/src/native_probe.rs` 或新探针
   注入伪造 `SERVICE_SESSION_PROXY_ADD_TAG` / `SERVICE_NS_CAP_TAG` 至 Store（断言 `EACCES`
   且无 `/linux` 创建）；并在 `xtask/src/qemu.rs`/`linux_proxy.rs` 对隔离场景加 `-smp 4`
   与并发原生读取循环，记录域/授权差异行。

## 失败与修复记录（保留首次 QEMU 失败）

1. **首次 `test-linux-proxy` QEMU 失败（已修）**：lead 在 `/tmp/lead-capq`（HEAD
   `7f38d1a` + 本片 7 个 owned 文件）运行 `test-linux-proxy` 退出 35（panic），
   见证 `S7NA|abi=native;path=/README;hex=;read=0;status=1`、
   `S7NEGDONE|fail=1`、`S7ABI|linux=1;native=1;proxy=1;status=1`；Linux 侧
   `cat`/`M4-fork` 与 `S6EXIT` 均为 `status=0`。根因：原生直连应用通过
   `Remote::connect` + `register_owner(1, self_cap)` 作为**自己的代理**注册，故
   `proxy_cookie == app_cookie`；本片在 `proxy::authorize_proxy_add` 与
   `recovery::proxy_identity` 中新增了 `app_cookie != proxy_cookie` 条件，错误拒绝
   了该合法自代理注册（Store 返回 `EACCES`），原生 `/README` 无法打开。修复：移除
   `app_cookie != proxy_cookie` 限制（身份仍取应用 Task cookie；原生自代理即自身
   cookie），更新对应宿主测试断言。修正后 `/tmp/lead-capq` 中实跑通过：
   - `test-linux-proxy`：退出 0，`PASS S7PROXY abi=2 boots=2 linux=cat,fork,shared,limit
     native=/README proxy=1 shared_store=1 negatives=7`；
   - `test-abi-isolation`：退出 0，`PASS S7ISOLATION quota=1 fault=1 runs=2`（quota/fault
     各两轮）；
   - `test-abi-whitelist`：退出 0，`PASS S7WHITELIST linux=cat-shared native=sbase_cat
     shared=1 runs=2`。
   首次失败与日志 `/tmp/lead-client-proxy.log` 保留，原断言未放宽；修复后宿主四包测试
   仍为 94/47/24/25 通过。

## 失败、反例与限制

- **八项 QEMU 已运行**：`test-linux-proxy`、`test-abi-isolation`、`test-abi-whitelist`、
  `test-linux`、`test-linux-dyn`、`test-dyn`、`test-manager-recovery`、`test-crash-points`
  已在 lead 隔离工作树实跑通过；`test-async`、`test-restart`、
  `test-supervisor-store-restart` 尚未运行，须由干净候选全组补齐。默认 Rust Linux 代理
  客户端切换为恢复会话并发送确认的最大回归风险已由前三项 QEMU 覆盖，但完整回归仍需
  干净候选。
- **自代理注册规则**：原生直接应用可作自己的代理（`proxy_cookie == app_cookie`）；
  Store 只拒绝无活会话、策略不匹配、无 generation、伪造 TaskSend 目标与 legacy 根策略。
- **C 默认客户端未改**：`libos/linux/c/prima_bulk.h` 的 `prima_async_open()` 仍发送普通
  `ASYNC_OPEN`，未发确认/查询；C 直接客户端与 `stage5_async.c` 探针保持冻结行为，不在
  本片“默认客户端稳定身份”证据内。若要把 C 默认客户端也切到恢复会话，需要
  `prima_async_open_recovery`、水位快进与确认的共享 C 改动，并重跑异步矩阵。
- **服务端代码无宿主测试目标**：`user/services` 为 `test=false` 二进制，`service.rs` 的
  授权/视图/身份改动只经过编译检查与 `proxy.rs` 纯函数测试，QEMU 行为待 lead 验证。
- **恢复范围有限**：`Remote` 恢复假设管理器存活（Store 重启）；管理器死亡会销毁受管
  Linux 代理服务。快进按序号线性消耗且上限 `MAX_RECOVERY_SKIP = 1024`，更大序号返回
  `EAGAIN/-11`；水位线上低 32 位限制沿用既有登记。只覆盖单客户端同步批，不含多批并发
  恢复、多进程同时 Store 死亡与 `reserve/publish/release` 控制消息中途死亡的完整恢复。
- **驱动任务死亡动态场景未实现**：依赖非 owned 的 `driver-death`/`supervisor` 服务管理器
  与 C 探针/xtask；本片只提供 `should_retry_load` 有界重试与原报告限制说明，不声称完成
  该 QEMU 场景。
- **对账仍为首规则**：`reconcile_version_2` 仍只支持单操作独占创建；默认客户端只使用其
  “不伪造成功”的约束，未把 `Applied`/`NotApplied` 暴露为成功。

## 阶段/profile 影响

- 不更新 `docs/authority/implementation-stages.md`、报告索引、目录或阶段勾选：7-A/7-E/7-G
  保持 `[ ]`，组织级独立复核未做；本报告不改变任何 profile、白名单、预算或阶段定义。
- 既有冻结 QEMU 事件在 C/直接路径未变；Rust Linux 代理客户端默认恢复会话与确认被记录为
  待 QEMU 复核的行为变化。

## 后继关系

本片补充[九轨缺口审查](2026-12-26-stage7-gap-review.md)优先场景第 2 行与 7-A/7-E 问句，
不取代前序 [7-E](2026-12-22-7e-dynamic-linking-completion.md)、
[7-A](2026-12-19-7a-dual-personality-isolation-whitelist.md) 或
[7-G 就绪评估](2026-12-18-stage7-g-exit-readiness.md)结论；QEMU 命令、共享文件专项与阶段
签署由 lead 在干净候选上串行补齐。
