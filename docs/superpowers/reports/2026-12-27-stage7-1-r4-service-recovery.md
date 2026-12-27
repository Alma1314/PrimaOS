---
id: report-stage7-1-r4-service-recovery-20261227
kind: report
authority: scoped-implementation-and-validation
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R4 用户态服务透明恢复：Ready/ServiceReady、请求去重、默认 C 客户端与宿主负例

## 结论与范围

本报告记录 7.1-R R4（用户态服务透明恢复）的两个子片：

1. **子片 1（已由 lead 提交 `75815d2`）**：落实[三处验收含义裁定](2026-12-27-stage7-contract-alignment.md)
   的 Ready/ServiceReady 分离与预算清零时机。`DriverSupervisor::on_instance_ready` 仅记录接管探针
   结束（`Ready` 审计、不表示服务可用、不清零连续失败预算）；新增 `on_service_ready`：仅当探针
   结束后由**外部非 worker 客户端**（非零且不等于当前实例/worker cookie）经当前服务 epoch 完成
   新请求时才清零预算。R4 管理器协调路径在 `ServiceReadyGate` 转 ServiceReady 时调用它；启动时
   绑定 epoch 1 立即调用 `on_instance_ready` 的误用已移除。
2. **子片 2（本报告主体）**：
   - Rust Linux 代理默认客户端（`libos/linux/src/linux_store.rs`）在 `skip_to`/`exchange_v2`/
     `retry_same_id` 等待 `ASYNC_COMPLETE` 时重读当前会话控制页 `head`，防止重放/重复/旧
     `COMPLETE` 仅凭消息就完成未推进的请求。
   - **默认 C 客户端**（`libos/linux/c/prima_bulk.h`，非探针构建）接入稳定请求身份
     `(Task cookie, async_next_seq)`、恢复会话 `ASYNC_OPEN_RECOVERY`、水位续发/有界快进（1024）、
     完成后 `ASYNC_CONFIRM`、`QUERY` 查询与 `Unknown`/`NotInProgress`/`NotFound` 裁定：写、刷盘、
     外部副作用在无法证明结局时返回明确 `-EIO` 且序号前移不重用，绝不盲目重放；仅只读
     `READ/READ_AT` 在 `Unknown` 下允许同 id 重试一次。`PRIMA_ASYNC_PROBE` 探针构建保留普通
     `ASYNC_OPEN`（见“限制”）：仅探针构建保留，生产默认走恢复会话；探针显式覆盖普通与恢复两种
     会话，冻结的 `test-async` 探针序列不变。
   - 新增宿主负例：重放旧 `COMPLETE`、重复 `COMPLETE`、崩溃窗口结局与重复完成不追加记录。

**证据范围**：宿主测试、宿主 C 适配层编译运行、guest-like `clang` 编译检查，以及在隔离副本
`/tmp/rec-r4-iso`（`git archive abd98f8` + 本片 6 个 overlay）中的复跑。**未运行 QEMU、`xtask`、
`cargo test --workspace`、`cargo xtask lint`、`docs.py build/check`、Lean 或组织级独立复核**；
QEMU 命令与断言见文末，由 lead 串行执行。**不勾选 7-G 或任何阶段/九轨条件**，不放宽预算、守卫、
白名单或恢复保证；7.1 候选交付口径为版本 0.1“开发者预览”，本片不扩大恢复保证。

## 基线与输入

- 子片 1 提交：`75815d28a06b4377c6a98199ff176596be997acc`（父 `fbcec8c`）。
- 隔离副本基线：`abd98f8adefa6c6744e555dfa8e419b126084ea7`（含子片 1；共享树另有其他成员
  未提交改动，均不在本片 overlay 内）。隔离副本路径 `/tmp/rec-r4-iso`，原始日志
  `/tmp/rec-r4-iso-host.log`，overlay 哈希 `/tmp/rec-r4-overlays.sha256`：

| overlay 文件 | SHA-256 |
|---|---|
| `libos/linux/c/prima_bulk.h` | `d330c222c33a8253b10d57387b73d7516a0ebfd7115d18307b8d2bbe4d9f1f23` |
| `libos/linux/c/prima_syscall.c` | `04d9736a545b140331bc8dbc83f77dd66579c1259470b0dc37b02fe49c631d91` |
| `libos/linux/musl/test_adapter.c` | `ec2cc3bef66a2e04eede7721ca4570ab5267e812e0ab85f674397b91200b25d3` |
| `libos/linux/src/linux_store.rs` | `f7d7b2fbc579e690234e50fb5216a8dd8d78dd39061078a033dcc6e121919f18` |
| `libos/linux/tests/recovery_client.rs` | `695df48e4b08e7b41a1641b28e7c319dcccf1e007b56a81a838544973ded082c` |
| `prima-runtime/src/recovery/requests.rs` | `6e927f4f7005935eb0d41356034be2be99abb517129a4e080b746c86dc8a3c61` |

- 工具链：仓库固定 nightly；宿主 `cc` 用于 `test_adapter.c`；guest-like 编译检查使用
  `clang -target x86_64-unknown-none ... -Werror` 与 `target/musl-prefix/include`。
- 契约与前序：[DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)、
  [客户端身份与有界恢复](../specs/2026-12-26-stage7-client-identity-recovery.md)、
  [驱动任务死亡恢复](../specs/2026-12-26-driver-task-death-recovery.md)、
  [驱动实例监督](../specs/2026-12-26-supervisor-driver-instance-supervision.md)、
  [R1/R2 恢复](2026-12-26-stage7-recovery-r1-r2.md)、
  [R3/R4/R6 接管](2026-12-27-stage7-r3-r4-r6-takeover.md)、
  [契约对齐裁定](2026-12-27-stage7-contract-alignment.md)、
  [R3 跨层撤销与回收](2026-12-27-stage7-1-r3-cross-layer-revocation-and-reclaim.md)。

## 按 7-G 冻结协议列出受测组件与支持配置

| 组件/层 | 冻结协议范围 | 支持配置（已有/本片） | 现有证据与边界 |
|---|---|---|---|
| Store（共享服务） | bulk v2 批 `ClientRequestId=(client_cookie, client_seq)`；WAL Admit/Effect/Result/ACK；恢复会话 opt-in；QUERY/CONFIRM | 直接会话与代理会话；`store-restart` 五崩溃窗口；`manager-recovery`；`supervisor-*`；默认镜像 WAL 初始化 | QEMU：`test-crash-points`、`test-manager-recovery`、`test-restart` 等（既有）；本片新增宿主负例 |
| Rust Linux 代理默认客户端 | 恢复会话、水位续发、有界查询/同 id 重试、`Unknown` 写不重放、`ASYNC_CONFIRM` | `linux-proxy-lean` 等（`Remote` v2） | QEMU 既有 `test-linux-proxy`/`test-abi-isolation`/`test-abi-whitelist`；本片加控制页 head 校验与宿主负例 |
| C 默认客户端（Prima/POSIX libc `read/write/pread/pwrite`） | 同请求身份、水位、查询、对账、`Unknown` 与副作用分类 | 非探针生产默认路径改为恢复会话；`PRIMA_ASYNC_PROBE` 探针构建保留普通 OPEN | 本片宿主纯函数与 guest-like 编译；**生产恢复路径未运行 QEMU**（见限制/QEMU 命令） |
| 驱动（virtio-blk BETA 任务死亡） | 设备停止 + DMA 失效双确认、独立 worker、监督许可、旧段结算 | `driver-death`、`driver-death-r4`、`driver-death-dyn`、`driver-death-revoke`（1/2/4 vCPU） | QEMU 既有（接管报告）；子片 1 接好 ServiceReady 预算清零；本片未运行 QEMU |
| 驱动（virtio-net） | 旧票据拒绝与重建（既有 net-probe） | `net-probe` 独立镜像 | 不在本片改动；沿用既有证据 |
| 其它共享服务（Log/NS/TTY/Console） | DG-5 首片列出；管理器重启时基础服务重建 | `manager-recovery`/`supervisor-store-restart` 等镜像 | 本片未改；DG-5 恢复数据面仍只有 Store |
| Gate 请求 | 投递线无稳定请求 id | — | 显式排除（DG-5 偏差 2/7），本片未改 |
| LibOS 动态装载（Linux） | 装载/镜像切换后 Store 请求有界重试 1 次；白名单/ELF 校验永不重试 | `test-linux-dyn`、`test-dyn` | 装载与 TLS 已有两轮 QEMU；**跨故障续行缺夹具**（见下节） |
| 原生动态应用 | 原生恢复 ELF 同任务跨驱动死亡续行 + TLS 恢复 | `driver-death-dyn`（1/2/4 vCPU 各两轮，接管报告） | 对照证据；非本片新跑 |
| 原生/直接 C 客户端探针 | 普通会话 + 恢复会话控制面 | `test-async`、`test-restart`、`test-crash-points` 等 | 探针路径字节不变；本片以 `PRIMA_ASYNC_PROBE` 保留普通默认打开 |

## 实现内容

### 子片 1（`75815d2`，摘要）

- `prima-user/src/lib.rs`：`DriverSupervisor::on_instance_ready` 仅记录探针结束（`Ready`、`probe_end`），
  不调用 `budget.on_success`；新增 `on_service_ready(slot, epoch, cookie, client_cookie, now_ms)` 与
  `service_ready(slot)`；新增审计 `DriverAuditKind::ServiceReady`；`bind_instance`/死亡/管理器死亡清空
  `probe_end`/`service_ready`；探针结束后外部非 worker 客户端完成新请求才清零连续失败预算。
- `user/services/src/servicemgr.rs`：R4 的 `driver_r4_maybe_service_ready` 调用
  `supervisor.on_service_ready(DRIVER_DEATH_SLOT, 2, worker_cookie, app_cookie)`，失败记
  `r4_service_ready_refused=1` 并判退；`driver_r4_finish` 成功条件新增 `supervisor.service_ready(slot)`
  并输出 `DRVDEATHR4DIAG|ready_budget=1`；移除启动时对 epoch 1 绑定立即调用 `on_instance_ready` 的误用。
- 宿主测试：更新 `readiness_resets_the_driver_budget_and_deadline`；新增
  `probe_end_without_external_request_exhausts_the_budget`（每轮探针结束但无外部请求→5 次
  `RestartsExhausted`，停止后绑定拒绝）。

### 子片 2（本报告）

| 路径 | 改动 |
|---|---|
| `libos/linux/src/linux_store.rs` | 新增 `Remote::slot_head`（读当前会话控制页 `head`）；`skip_to`、`exchange_v2`、`retry_same_id` 等待循环把 `ASYNC_COMPLETE` 的 `head` 与控制页 `head` 同时与目标序号比较。重放/重复/过期 `COMPLETE` 不再能仅凭消息完成未推进的请求。 |
| `libos/linux/c/prima_bulk.h` | 新增纯函数 `prima_async_ack_watermark`（OPEN_RECOVERY ACK 位 16..47 水位）、`prima_async_continue_sequence`（不回退的 max 续发）、`prima_async_skip_allowed`（实际跨度 ≤1024）、`prima_async_page_readonly`（仅 `READ/READ_AT` 只读）。`prima_async_open_tag` 在 `PRIMA_ASYNC_OPEN_RECOVERY` 时以 `max(async_next_seq, 水位)` 续发。`prima_bulk_transfer` 非探针默认以 `ASYNC_OPEN_RECOVERY` 打开。重写 `prima_async_transfer_batch`：按 `async_next_seq` 分配稳定 `client_seq`；新会话按目标 ordinal 零页快进（分块 ≤ credits，跨度上限 1024）；等待 `COMPLETE` 时同时核对控制页 `head`；成功后发送 `ASYNC_CONFIRM(seq+1)`；回复丢失/Store 不可用/被拒时以同一 id `QUERY`：`Complete` 用数据页 0 结果页，`InProgress` 有界 8 次轮询后同一 doorbell 重试一次，`Unknown` 仅只读以新 generation 同 id 重试一次、写/刷盘/外部副作用返回 `-EIO` 且序号前移不重用，`NotFound`（已发送且未确认）同 id 重试一次否则前移，查询本身失败不重放并清本地 Store 令牌等待下次重新登记。新增 `prima_async_reopen_recovery`/`prima_async_forget_store`/`prima_async_control_ack`/`prima_async_wait_head`/`prima_async_skip_to`。 |
| `libos/linux/c/prima_syscall.c` | 仅 `struct prima_session` 末尾新增 `uint64_t async_next_seq;`（跨重开保留的稳定请求序号；lead 明确批准单字段）。 |
| `libos/linux/musl/test_adapter.c` | 新增纯函数断言：水位解码、max 续发不回退、skip 允许/拒绝边界（1025/1026）、只读分类（READ/READ_AT 通过；WRITE/WRITE_AT/多操作混合/空批/错版本拒绝）。 |
| `libos/linux/tests/recovery_client.rs` | Mock 新增 `stale_complete_before_execute`（同 slot 旧 head 的 `COMPLETE`，Store 控制 head 不推进、批尚未执行）与 `duplicate_complete`；新增测试 `replayed_old_completion_cannot_complete_an_unexecuted_request`、`duplicate_completion_reply_does_not_repeat_or_perturb_the_next_request`。 |
| `prima-runtime/src/recovery/requests.rs` | 新增 `crash_windows_have_distinct_outcomes_and_duplicate_completion_appends_nothing`：提交前退出 NotFound/可首次执行；受理后副作用前 InProgress；副作用后结果前 Unknown（并显式结算 Unknown 状态）；结果已记录重开只返回既有结果一次、重复 `complete` 返回 Conflict 且 `used()` 不增长、旧结果保留原 epoch。 |

## 命令与结果

### 隔离副本 `/tmp/rec-r4-iso`（基线 `abd98f8` + 6 个 overlay，全部实跑）

| 命令/输入 | 退出码/结果 | 证据范围 |
|---|---|---|
| `cargo test -p prima-runtime --lib recovery --offline` | 0；47 passed / 0 failed（63 filtered） | host 单测/状态机 |
| `cargo test -p prima-runtime --test recovery_continuation --offline` | 0；3 passed / 0 failed | host 状态机 |
| `cargo test -p prima-linux --lib --offline` | 0；24 passed / 0 failed | host 单测 |
| `cargo test -p prima-linux --test recovery_client --offline` | 0；12 passed / 0 failed（含新增 2 项） | host 模拟传输协议/故障注入 |
| `cargo test -p prima-user --features driver-death-r4 --lib --offline` | 0；97 passed / 0 failed（含子片 1 新增测试） | host 监督状态机 |
| `cc -O2 -Wall -Wextra -Werror libos/linux/musl/test_adapter.c -o /tmp/... && run` | 0；`ADAPTER_OK` | 宿主 C 适配层（无 IPC 纯函数） |
| `clang -target x86_64-unknown-none -O2 -std=c11 -Werror -ffreestanding -fno-stack-protector -DPRIMA_WITH_LIBC -fPIC -nostdlib -nostdinc -mgeneral-regs-only -isystem <musl-prefix>/include -I libos/linux/c -c libos/linux/c/prima_syscall.c`（无/有 `-DPRIMA_ASYNC_PROBE`） | 0 / 0 | guest-like 编译检查（未链接镜像） |

### 共享树补充命令（工作树含其他成员未提交改动，仅作聚焦验证）

| 命令 | 退出码/结果 |
|---|---|
| `cargo test -p prima-user --features driver-death --lib --offline` | 0；97 passed |
| `cargo clippy -p prima-linux --all-targets --offline -- -D warnings` | 0 |
| `cargo clippy -p prima-runtime --all-targets --offline -- -D warnings` | 0 |
| `cargo check -p prima-services --features driver-death-r4 --offline` | 0 |
| `cargo clippy -p prima-services --features driver-death-r4 --bin prima-servicemgr --offline -- -D warnings` | 0 |
| `rustfmt --edition 2024 --check libos/linux/src/linux_store.rs libos/linux/tests/recovery_client.rs prima-runtime/src/recovery/requests.rs prima-user/src/lib.rs user/services/src/servicemgr.rs` | 0 |

未运行项（由 lead 串行执行）：`cargo run -q -p xtask --features ... -- test-*`（全部 QEMU）、
`cargo xtask test`、`cargo xtask lint`、`cargo test --workspace`（两工作区）、`python3 scripts/docs.py build/check`、
`python3 scripts/check_workspaces.py`、Lean/`lake build`、`git commit`。原始日志保留 `/tmp/rec-r4-iso-host.log`。

## 失败、反例与限制

1. **C 探针构建保留普通 OPEN（经 lead 确认）**：`PRIMA_ASYNC_PROBE` 构建（`test-async`、`test-crash-points`、
   `manager-recovery`、`supervisor-*` 等专项探针镜像）的默认 fixture 写入保留普通 `ASYNC_OPEN`，因为既有
   探针按 ordinal 0/1 硬编码 `client_seq` 1/2 并假设普通会话不写 WAL；若默认路径改为恢复会话会与冻结探针
   序列冲突（分析：首写 seq 1 入 WAL 并确认水位 2，随后 `prima_async_probe_recovery` 手写 seq 1 会命中
   `Retired`/`Conflict`）。**仅探针构建保留；生产默认（非探针构建，如 echo/vfs/sbase/普通 C 程序）走恢复
   会话与稳定请求身份**；探针自身显式覆盖普通与恢复两种会话（`prima_async_probe_recovery` 等）。不得把该
   保留写成生产默认未迁移。
2. **C 默认客户端恢复路径未经 QEMU 验证（主要剩余风险）**：`prima_async_transfer_batch` 重写后只经过
   宿主纯函数/编译检查；其运行时依赖 Store WAL 在默认镜像已初始化（`rust` 代理恢复会话已在
   `test-linux-proxy` 等两轮通过，但 C 路径不同）、`ASYNC_CONFIRM` 往返与默认 C 应用的 Store 会话行为。
   QEMU 首跑若失败须按诊断定位，不得以宿主检查替代。另：C 适配层 `prima_receive_meta` 为阻塞接收，无
   有界超时（DG-5 期限在 Rust 客户端与探针按 wait budget 实现；C 端依赖 Store 死亡返回错误）；`CONFIRM`
   同步等待 ACK，若 Store 在 COMPLETE 后、CONFIRM ACK 前死亡可能阻塞（非探针常规镜像无该注入）；`ACK`
   （doorbell 拒绝/查询/确认）不含序号与 generation，前一次控制调用丢失后的迟到 ACK 无法被完全区分，
   沿用冻结线协议未改（仅 `COMPLETE` 用控制页 head 二次确认）；新会话快进跨度上限 1024，长会话恢复后
   超限返回 `-EAGAIN`（与 Rust 已登记限制一致）。
3. **Rust 客户端剩余限制**：`ASYNC_ACK`（拒绝、QUERY、CONFIRM）线上没有序号/generation 回显，未改冻结
   协议；本次只修复 `COMPLETE` 的验证。查询回复迟到/重复时的错配风险登记为限制而非已修。
4. **驱动恢复与结算缺口（契约对齐裁定第 3 项，未解决）**：[契约对齐报告](2026-12-27-stage7-contract-alignment.md)
   指出 `GuardSettlement`/`SettlementLedger` 仅保存在管理器进程本地内存；管理器死亡或部分回收失败时，
   没有存活主体能重新找到旧 cap 并续做（隔离 worker 无 `SegDestroy`，新管理器不持有旧 cap，内核孤儿回收
   被 worker 的 DMA 登记与 cap 阻挡）。本片不持久化/不移交结算记录，也不让监督者/Store 持有旧 cap；
   隔离资源按“占用/待结算”登记，回收权在过期前仅管理器，管理器死亡后**未解决**，只能整机重启或待后续
   设计（可查询终态接口、持久化/移交方案仍缺）。与 reclaim 对齐：`driver_recovery.rs` 归 reclaim 修改，
   本片未改；接管消息接口与 `SettlementLedger`/`IsolationOwner` 沿用既有公共类型。新管理器不得假定旧
   资源已释放。
5. **Linux 动态应用跨故障缺机器夹具**：7-E 已证明 Linux 动态 ELF 装载、依赖白名单、解释器与 TLS
   （`test-linux-dyn` 两轮），但“同一 Linux 动态应用实例跨用户态故障（Store/管理器/驱动）保持任务
   身份、TLS 与请求结局并续行”的夹具与 QEMU 证据**缺失**：Linux 动态装载路径只做装载/镜像切换后的
   一次有界 Store 请求重试，管理器死亡带走受管 Linux 代理服务（补充契约已登记）；原生对照
   `driver-death-dyn` 已跨驱动死亡续行（1/2/4 vCPU 两轮，见接管报告）。两者不能互相替代；补
   Linux 跨故障夹具需要共享镜像/探针/xtask 改动（非本片 owned），标记未验证。范围外探索（单列）：
   若未来扩展，需要新增冻结 Linux 动态应用角色、在故障前后记录应用 cookie/TLS/初始化计数/未决请求，
   并沿用 DG-5 请求表核对结局；不扩大 `/dyn/dhello` 白名单，不承诺 glibc/musl `ld.so` 或任意动态程序。
6. **Haiku 架构参考边界**：`docs/superpowers/specs/2026-12-27-haiku-architecture-adoption.md` 的
   `launch_daemon`/`registrar` 仅作为服务就绪、逻辑身份与退避策略的对照；Haiku 无请求身份对账、
   设备静默与 DMA 失效双确认，也不保证 `Unknown` 终态，不能替代 DG-5/7-G 契约与现有证据。7.1 候选
   交付口径为版本 0.1“开发者预览”（交付层另见 delivery-platform §18），本片不扩大恢复保证。
7. **共享工作树**：宿主聚焦测试在共享树取得（含其他成员未提交改动），另在隔离副本
   `/tmp/rec-r4-iso`（`abd98f8` + 本片 overlay）复跑全部聚焦命令通过；二者差异不在本片文件。

## 给 lead 的 QEMU 命令与见证断言（串行执行，未运行）

先显式重建服务/探针并清理 artifact 缓存（避免复用旧二进制）：
```
cargo build -p prima-user --target x86_64-unknown-none --bins
cargo build -p prima-services --target x86_64-unknown-none --bins
rm -rf target/x86_64-unknown-none/debug/deps/artifact/prima-user-*
rm -rf target/x86_64-unknown-none/debug/deps/artifact/prima-services-*
```

| 命令（仓库根，PATH 前置 `/usr/lib/llvm-18/bin:$HOME/.elan/bin`） | 断言/预期 |
|---|---|
| `cargo run -q -p xtask --features driver-death-r4 -- test-driver-death-r4` | 两轮退出 0；`DRVDEATH`/`DRVTAKEOVER` 12 条基础见证与 `DRVDEATHR4` 15 条见证顺序不变（含 `probe_done=1` → `service_ready=1` → `done=1`）；`DRVDEATHR4DIAG` 中 `service_epoch=2`、`side_effects=4`、`ready_state=1`、`ready_seq=4`、`ready_epoch=2`、`service_effects=2`、**新增 `ready_budget=1`**；不得出现 `r4_service_ready_refused=1`、`r4_not_done=1` 等 failure diag |
| 同上加 `--features driver-death-r4,smp-runtime`（2/4 vCPU，`test_driver_death_r4` 按 cpus 参数调用） | 每轮 `PASS driver-death-r4 run=1/2 cpus=... elf=false`，`other_during_takeover>0`，`ready_budget=1` |
| `cargo run -q -p xtask --features driver-death-dyn -- test-driver-death-r4` | 两轮多出 `DRVDEATHR4` 的 `elf_tls_restored=1`（位于 `adjudicated=1` 后、`done=1` 前），`elf=true`，`ready_budget=1` |
| `cargo run -q -p xtask --features driver-death-revoke -- test-driver-death-r4` | 两轮多出 `DRVDEATHR4` 的 `revoked=4`（位于 `app_submitted=1` 后、`probe_done=1` 前），`ready_budget=1` |
| `cargo run -q -p xtask --features driver-death -- test-driver-death` | 既有 13 条 `DRVDEATH`/`DRVTAKEOVER` 见证顺序与退出码不变（子片 1 未改探针路径见证；probe-only 不输出 ServiceReady） |
| `cargo run -q -p xtask -- test-async` | `PASS P3ASYNC cases=13 runs=2`；探针构建保留普通 OPEN，冻结探针序列字节不变（若此处失败，先核 `PRIMA_ASYNC_PROBE` 是否定义在 `stage5_async` 编译单元） |
| `cargo run -q -p xtask -- test-echo`（或默认 `cargo xtask test` 中任一默认 C 程序，如 echo/vfs） | **本片最大未测风险**：非探针默认 C 客户端 `read/write` 首次以 `ASYNC_OPEN_RECOVERY` 打开并发送 `ASYNC_CONFIRM`；要求原有 `S6EXIT`/echo/vfs 见证全部不变、无挂起/超时（Store 必须已挂载 WAL） |
| `PRIMA_LINUX_ELF=$PWD/target/ci-inputs/busybox/usr/bin/busybox cargo run -q -p xtask --features linux-proxy-lean -- test-linux-proxy` | `PASS S7PROXY abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7`（Rust 默认客户端 `slot_head` 校验不影响既有正例/负例） |
| `PRIMA_LINUX_ELF=... cargo run -q -p xtask --features linux-probe -- test-linux-dyn` | 两轮 `PASS 7ELINUX round=1/2 whitelist=1 dynamic_elf=1 ldso=1 tls=1 negatives=4 retry=1 host_match=1`（Linux 动态装载白名单未改；跨故障仍缺夹具） |
| `cargo run -q -p xtask -- test-dyn` | 两轮 `PASS 7EDYN path=native ...`（原生动态对照未改） |

若 `test-driver-death-r4` 输出 `DRVDEATHR4|service_ready=1` 缺失但 `probe_done=1` 存在，应检查
`driver_r4_maybe_service_ready` 的 `on_service_ready` 返回值（审计满或 event 顺序）；不得以改见证列表
或放宽预算绕过。失败轮次、原始日志与诊断由 lead 保留在 `/tmp`/`target`，并回填本报告或后继报告。

## 阶段/profile 影响

- 不修改阶段 7/7.1 九轨勾选、退出条件、profile、白名单、预算、守卫或共识 B 设计；不扩大 ABI 与应用白名单；
  不声称组织级独立复核。
- 新文档与报告索引/目录/阶段表由 lead 登记；本报告只追加新的 2026-12-27 报告文件，未改
  `docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、`docs/catalog.json` 或
  `docs/architecture/catalog.md`。
- 重审触发：C 默认客户端恢复路径 QEMU 首跑出现挂起/重复副作用/旧回复命中；Ready/ServiceReady 预算清零
  语义或接管见证顺序改变；管理器死亡结算/移交设计落地；Linux 动态应用跨故障夹具新增；冻结线协议
  `ACK`/`QUERY` 回复增加序号或 generation 字段。

## 后继关系

补充[R1/R2 恢复](2026-12-26-stage7-recovery-r1-r2.md)与[R3/R4/R6 接管](2026-12-27-stage7-r3-r4-r6-takeover.md)
的 R4 部分，落实[契约对齐裁定](2026-12-27-stage7-contract-alignment.md)第 1 项（Ready/ServiceReady 与
预算清零），登记第 3 项（管理器死亡结算责任）仍未解决；与
[R3 跨层撤销与回收](2026-12-27-stage7-1-r3-cross-layer-revocation-and-reclaim.md)共享
`driver_recovery.rs` 类型但不修改该文件。QEMU 机器证据与阶段签署由 lead 在干净候选串行补齐。

## 0705262 默认套件首跑失败：W7b 未用函数与 ipc_ready 计数（2026-12-27 后续）

lead 在干净候选 `0705262259fcb8f041719b0dcc3a02371d37a923`（含 R7 clone 迁移）运行默认
`cargo xtask test`，失败 3 项：W7b C 编译与 default run=1/2 的 `ipc_ready` 计数。原始失败日志保留
`/tmp/s71-test-default.log` 与 `target/prima-os/full-suite-errors.log`，不掩盖、不改写历史失败。

### 1) W7b：`prima_async_page_readonly` 未使用

失败行：`libos/linux/c/prima_bulk.h:152:12: error: unused function 'prima_async_page_readonly'
[-Werror,-Wunused-function]`（exec crt prima compile）。根因：子片 2 在
`prima_async_transfer_batch` 中以 `int readonly = !writing;` 计算只读类别，未调用新增的纯函数
`prima_async_page_readonly`；`test_adapter.c` 调用了它所以宿主适配层测试不暴露，而真实适配层 TU 在
`-Wunused-function` 下失败。修复：在构造请求页后改为 `readonly = prima_async_page_readonly(page);`
（对生成的单操作 READ/READ_AT/WRITE/WRITE_AT 页与原 `!writing` 等价，行为与 IPC 计数不变），使该
函数在所有编译配置被引用。未改 `prima_async_probe.h`（其第 303/377 行在额外 `-Wall -Wextra` 下的
既有未使用变量不属于 R4，也未出现在本次失败中）。

复验（隔离副本 `/tmp/r4-default-fix-iso` = `git archive 0705262` + 该头文件修复，头文件
SHA-256 `a0127d631f61afe378811a0759d9325f955e425e4c6c094a1eafeae67a7691a0`；均退出 0）：
`cc -O2 -Wall -Wextra -Werror libos/linux/musl/test_adapter.c -o /tmp/... && run` → `ISO_ADAPTER_OK`；
`clang -target x86_64-unknown-none -O2 -std=c11 -Wall -Wextra -Werror -ffreestanding
-fno-stack-protector -DPRIMA_WITH_LIBC [-DPRIMA_ASYNC_PROBE（附 -Wno-unused-variable 以跳过上述既有警告）]
-fPIC -nostdlib -nostdinc -mgeneral-regs-only -isystem <musl-prefix>/include -I libos/linux/c
-c libos/linux/c/prima_syscall.c` → 无/有探针宏均 0。修复后未运行 `cargo xtask test`（QEMU 由 lead 重跑）。

### 2) default run=1/2：`ipc_ready` 51/135/144（期望 51/119/128）

**根因与计数分解（已逐项核对，无重复/无泄漏/无越权，属于 R4 默认 C 客户端恢复会话的预期消息）**：
默认探针 `libos/linux/c/stage5_probe.c` 的 `file_api_probe()` 在 int3 快照 `ipc_ready` 之前通过
默认 C 客户端（非探针构建，`prima_bulk_transfer` 走 `ASYNC_OPEN_RECOVERY`）执行了 **8 个文件异步批**：
1. `write(fd, "abcdef", 6)`（成功）
2. `read(fd, buffer, 4)`（成功）
3. `read(fd, buffer, 8)`（短读 2）
4. `read(fd, buffer, 1)`（EOF 返回 0）
5. `write(fd, "g", 1)`（成功）
6. `read(fd, buffer, 8)`（读 7）
7. `write(read_only, "x", 1)`（fd 只读；服务在完整结果页内返回拒绝状态，批仍完成）
8. `read(read_only, buffer, 3)`（成功）
每批成功/有结果页返回后，新客户端各发送一次 `ASYNC_CONFIRM | gen<<40 | slot<<32 | seq+1`
并阻塞等待 Store 的 `ACK`（seq 1..8，水位 2..9 单调；确认失败被忽略但不伪造结果）。内核 IPC 计数
中，每一轮确认新增：CONFIRM 在 Store 空闲阻塞时投递 → direct +1；客户端阻塞等待 ACK → blocks +1；
Store 的 ACK 直投阻塞客户端 → direct +1；Store 处理完回到接收等待 → blocks +1。8 轮共
**+16 direct、+16 blocks**；CONFIRM 均命中阻塞的 Store，`queued` 保持 51。无 QUERY（无丢回复/超时；
8 批均直接等到 COMPLETE，含第 7 批的拒绝结果页），无同 id 重试、无重复 CONFIRM（每批只经
`waited == 0` 成功分支发送一次），所有 ACK 由 `prima_async_control_ack` 同步消费（无残留 queued，
`CAPACITY` 的 `messages_queued=1`/`messages_peak=14` 与旧基线一致），CONFIRM 使用同一认证会话的
Store 发送能力且由 Store 校验活动恢复会话/slot/generation/身份，无越权路径；会话 OPEN/CLOSE 消息数
与旧普通会话一一对应（仅 OPEN 换成 OPEN_RECOVERY，未增减）。该新增是默认客户端接入稳定请求身份
与确认水位的冻结协议行为，无需修改实现来隐藏计数；由 lead 更新共享冻结期望与契约基线。

**给 lead 的精确共享文件改动（本成员未改共享/契约文件）**：
1. `xtask/src/protocol.rs`：
   - 第 291 行 `validate_output_impl(output, Some((51, 119, 128)))` → `Some((51, 135, 144))`；
     可在第 288–290 行注释追加一行：
     `// R4 default C client recovery session adds one ASYNC_CONFIRM/ACK pair per file batch (+16 direct/blocks over the 8 batches in stage5 file_api_probe); queued unchanged.`
   - 第 4835 行 `VALID` 固定串中 `queued=51;direct=119;blocks=128` → `queued=51;direct=135;blocks=144`。
   - 第 5025 行 `VALID.replace(";direct=119;", ";direct=0;")` → `VALID.replace(";direct=135;", ";direct=0;")`。
   - 第 5027 行 `assert!(error.contains("expected 51/119/128"), "{error}");` → 期望 `"expected 51/135/144"`。
   - 可选：第 3247 行校验文案可补充 “and default C client recovery confirm round-trips”；不要求改。
2. `docs/superpowers/specs/2026-11-10-libos-data-path.md`：
   - 第 60 行基线 `queued/direct/blocks=51/119/128` → `queued/direct/blocks=51/135/144`。
   - 在第 64 行后新增登记段（不改写旧基线/旧报告；容量句子保持原样）：
     `R4 默认 C 客户端恢复会话接入后，默认探针的 8 个文件批（stage5_probe.c 的 file_api_probe：write 6/1、
     write 只读 fd 拒绝、read 4/8/1/8/3）各发送一次 ASYNC_CONFIRM 并等待 ACK；每轮新增 2 条直投与 2 次
     阻塞接收（CONFIRM 直投阻塞的 Store、ACK 直投阻塞的客户端；客户端等 ACK 与 Store 回空闲各计一次），
     合计 +16 direct/+16 blocks；queued 仍 51（CONFIRM 均在 Store 阻塞时到达），无 QUERY/重试、无重复、
     无残留、无越权。旧基线 51/119/128 保留于 [2026-11-10 数据路径报告](../../../archive/reports/2026-11-10-libos-data-path.md)
     （归档）；新断言仍须严格逐值验证，不得改为范围断言。`
3. 本报告登记：在 `docs/superpowers/reports/README.md` 中 R4 报告条目摘要追加
   `；0705262 默认套件首跑 W7b 未用函数已修、ipc_ready 51/135/144 按 8 批 CONFIRM/ACK 分解登记（lead 跑 QEMU 复验）`。
   由 lead 执行 `docs.py build/check`。

## d01a560 默认套件重跑：capacity `audit_used` 1155→1235（2026-12-27 后续）

`d01a560ccf44b833fe0f9b64db7a1e40ef00b764` 重跑默认套件后，W7b 与 `ipc_ready 51/135/144` 已过；剩余 2 轮
`stage5 capacity high-water mismatch`：实际 `CAPACITY|caps_live=135;caps_peak=149;caps_limit=192;
segment_slots=42;segment_limit=64;messages_queued=1;messages_peak=14;messages_limit=32;audit_used=1235;audit_limit=16384`，
期望 `audit_used=1155`（其余字段一致）。原始失败日志保留 `/tmp/s71-test-default-d01a560-fail-capacity.log`
与 `target/prima-os/full-suite-errors.log`。

**分解（合法协议新增，无重复/泄漏/额外消息/越权，不需要改代码）**：
- 子片 2 的 8 个文件批各新增 `ASYNC_CONFIRM`（client→Store，零能力）与 `ACK`（Store→client，零能力）两条
  直投消息，共 **16 条新消息**（与 `ipc_ready` direct 由 119→135 的 +16 一一对应；`queued` 仍 51，均命中
  阻塞接收者）。每条直投消息在 `bootstrap.rs` 的发送/直投路径产生 4 条审计：
  `MessageSent`（发送线性化）、`MessageReceived`（直投 take_pending）、
  `TaskStateChanged(→Ready)`（`set_pending_task` 唤醒 `BlockedRecv` 接收者）、
  `TaskStateChanged(→Running)`（被唤醒任务再次调度）；16×4=64。
- 新增阻塞接收 16 次（与 `ipc_ready` blocks 128→144 的 +16 对应：每轮客户端等 ACK 阻塞一次 + Store 回空闲
  阻塞一次），每次 `block_recv_task` 追加 `TaskStateChanged(→BlockedRecv)`，16×1=16。
- 合计 64+16=**+80**（1155→1235）。与同轮 `state_audit_ready`（`total=507` 相对 R4 前增加 48 条
  TaskStateChanged：16 Ready + 16 Running + 16 BlockedRecv；`used=1235`）一致。
- 两向消息均零能力，无 `CapabilityMoved`/`CapabilityMinted`；无 `TaskCreated`/`TaskImageLoaded`/
  `MessageDropped` 等额外审计；`messages_queued=1`、`messages_peak=14` 与旧基线相同（无残留/积压）；
  CONFIRM/ACK 仅使用同一认证恢复会话的 Store 发送能力，Store 校验活动会话/slot/generation/身份；无 QUERY、
  重试或重复 CONFIRM。`caps_live=135`、`caps_peak=149`、`segment_slots=42` 与 xtask 原期望一致，未新增
  capability/segment。

**给 lead 的精确共享更新（本成员未改共享/契约文件；隔离基线 `d01a560` 的 C 编译与 `test_adapter` 已验证）**：
1. `xtask/src/protocol.rs`：
   - 第 916 行 `validate_stage5_capacity` 固定串 `audit_used=1155` → `audit_used=1235`。
   - 第 4711 行 `stage5_capacity_requires_ring3_and_kernel_evidence` 的 fixture 串
     `audit_used=1155` → `audit_used=1235`（同函数其余断言不变，仍逐值严格比较）。
2. `docs/superpowers/specs/2026-11-10-libos-data-path.md`：
   - 容量句（当前第 62–63 行）同步到当前实测基线：`容量观测为live135、peak149、`
     `segment_slots42、audit1235；上限192/64/16384保持。`
   - 在 R4 登记段（当前第 66–72 行）末尾追加：
     `该 8 轮确认往返同时新增 16 条零能力直投消息（8 CONFIRM + 8 ACK）与 16 次新进入阻塞接收：`
     `每条直投新增 MessageSent、MessageReceived、唤醒 TaskStateChanged(→Ready)、调度`
     `TaskStateChanged(→Running) 共 4 条审计（16×4=64），每次新阻塞新增 TaskStateChanged(→BlockedRecv)`
     `（16 条），合计 audit_used +80（1155→1235）；无 CapabilityMoved/Minted、无额外任务/镜像/丢弃事件，`
     `messages_queued=1/messages_peak=14 不变。`
3. 报告登记：R4 报告条目摘要追加 `；d01a560 默认套件容量 audit_used 1155→1235 按 8 批 CONFIRM/ACK 的 16 条新消息(+64)与 16 次新阻塞(+16)分解登记（lead 重跑默认套件）`。

**隔离验证（基线 `d01a560ccf44b833fe0f9b64db7a1e40ef00b764`，`/tmp/r4-capacity-iso` = `git archive d01a560`，无代码
改动；均退出 0）**：`cc -O2 -Wall -Wextra -Werror libos/linux/musl/test_adapter.c -o /tmp/... && run` →
`ISO_D01A560_ADAPTER_OK`；guest-like `clang -target x86_64-unknown-none -O2 -std=c11 -Wall -Wextra -Werror
-ffreestanding -fno-stack-protector -DPRIMA_WITH_LIBC -fPIC -nostdlib -nostdinc -mgeneral-regs-only
-isystem <musl-prefix>/include -I libos/linux/c -c libos/linux/c/prima_syscall.c`（无/有
`-DPRIMA_ASYNC_PROBE`；后者附 `-Wno-unused-variable` 跳过 `prima_async_probe.h` 既有 warning）→ 0/0。
未运行 QEMU/`cargo xtask test`（由 lead 重跑）。
