---
id: report-stage7-recovery-r1-r2
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: historical
updated: 2026-12-27
---

# 阶段 7 R1/R2 恢复缺口整改与宿主故障注入证据

## 结论与范围

本报告记录[九轨缺口复审](2026-12-26-stage7-gap-review.md)中 R1（P0，正常请求受绝对快进
上限误拒）与 R2（P0，发布/尾指针/通知/回复失败后的序号失配与无期限等待）的实现和宿主
测试证据。契约依据为[客户端身份与恢复补充契约](../specs/2026-12-26-stage7-client-identity-recovery.md)
及上位 [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)。

**证据范围仅限宿主单元测试、宿主集成故障注入测试、宿主编译检查与 owned 文件格式检查。**
R1 提交为 `a06fd17`，R2 提交为 `f9811c1`。未运行 QEMU、`cargo xtask ...`、
`cargo test --workspace`、`cargo xtask lint` 或 `docs.py build/check`。本报告不构成阶段
退出条件勾选、不修改默认镜像冻结事件，也不声称组织级独立复核。R1/R2 仍待干净候选及
QEMU/真 Store 场景复核。

## 基线与输入

- 任务基线：master HEAD `30cc32e`（阶段 7 缺口复审与 R1–R9 验收判据提交）。
- 交付提交：R1 `a06fd17`；R2 `f9811c1`。
- 实现范围（owned 文件）：
  - `prima-runtime/src/recovery/client.rs`（R1）
  - `prima-runtime/src/async_batch.rs`（R1/R2）
  - `libos/linux/src/linux_store.rs`（R1/R2）
  - `prima-runtime/tests/recovery_continuation.rs`（R1/R2 适配）
  - `libos/linux/tests/recovery_client.rs`（R2 新增）
- 共享工作树实现期间存在其他成员并行修改；本片成员只运行聚焦 host 测试，未把共享树
  状态记作干净候选通过。team-lead 在提交前复跑 R2 四项测试并完成串行提交
  `a06fd17`、`f9811c1`。
- 工具链：仓库固定 nightly（`rust-toolchain.toml`），测试均为 host x86_64 debug 配置。

## 实现内容

### R1：按实际快进距离检查上限

- `recovery_skip_target(next_seq, completed)` 改为先求 `target = next_seq - 1`：当
  `target <= completed`（零跨度/不回退）直接返回目标；否则仅当
  `target - completed <= MAX_RECOVERY_SKIP`（1024）时返回目标，真正超限返回 `None`。
- `exchange_v2` 与 `resolve_pending`（RetrySameId 路径）传入当前槽位的 `completed`
  水位；超限时返回 `EAGAIN`（-11）且不改动 `completed`/`next_seq` 水位。
- `skip_to` 增加防御检查：`target < completed` 返回 `EINVAL`（-22），跨度超过上限返回
  `EAGAIN`；分块仍为 `ASYNC_CREDITS`（4），`start + CREDITS` 使用饱和加法。
- 保留原边界语义：从 0 快进恰好 1024 通过、1025 拒绝；高序号 `1026/1025` 的零跨度及
  高序号小跨度通过。

### R2：发布事务化、失败后恢复与有界接收

- **Producer 事务化**（`async_batch.rs`）：移除会提前推进 `published` 的 `try_publish`；
  新增 `next_publish()`（只预览不推进）、`commit_publish(tail)`（仅窗口内推进）、
  `rollback_publish(tail)`（拒绝/未投递时回退）与 `adopt_completion(head)`（窗口内对账，
  超出窗口拒绝），并暴露 `published()`/`completed()`。
- **发布与等待路径**（`linux_store.rs`）：
  - `exchange_v2` 在写数据页、写 tail 成功后才提交 Producer；写页/tail 失败直接返回，
    Producer 位置不变。通知前提交；`send_store` 失败时回退提交，下一请求复用同一
    ordinal，不与序号失配。
  - 等待结果区分 `Complete`、`Rejected(errno)`、`Unavailable(errno)`：显式 Store 拒绝
    回退 ordinal（EACCES/ESTALE 同时丢弃本地槽位以便重建恢复会话）；回复丢失/超时进入
    `resolve_pending` 查询，绝不盲目重发写请求；Store 死亡保留 `recover_store` 路径并清理
    本地槽位状态。
  - `skip_to` 校验 `producers.published() == completed == start`；通知前提交，拒绝或
    Store 死亡回退，超时/丢回复采用已公告 tail 并返回明确错误，确保下一块或下一请求不会
    ordinal 失配。
  - `resolve_pending` 查询失败按 `on_query_failure` 走放弃出口，不转为重放；`Unknown`
    写入返回 `-5`（EIO），序号前移至下一请求且不回退；只读 `Unknown`/`InProgress` 至多
    同 id 重试一次。`InProgress` 耗尽轮询后重发同一 tail 触发 Store drain；空闲会话同
    id 重试先关闭并重开新 generation（仍受实际跨度上限约束）。重试失败/超时/拒绝前移
    序号，并对已公告 ordinal 在窗口内本地对账，后续请求可进展。
  - `open_slot_v2` 遇到活跃会话 `EAGAIN`（OPEN 回复丢失后 Store 已打开）时，经
    `raw_close_slot` 退役旧会话后重试一次 OPEN，避免永久卡在 `EAGAIN`。
- **有界接收**：`receive_store` 与 `register_proxy` 共用 `WaitBudget`。每 32 次空轮询先
  检查 Store（及注册等待中的 manager）存活，死亡返回 `STORE_DEAD`；否则按物理 100 Hz
  ticks 设置单次接收/等待总期限 200 ticks（约 2 秒），超时返回 `-110`（ETIMEDOUT）；
  物理时钟不可用时回退到 250,000 次空轮询上限。`open_slot_v2`、`query_slot`、
  `confirm_slot`、`skip_to`、`close_slot_v2`、`resolve_pending`/同 id 重试均通过
  `receive_store` 或有界等待受此限制。查询次数上限（`MAX_QUERY_POLLS = 8`）不再能被
  单次无限接收绕过。

## 故障注入点与测试映射

`libos/linux/tests/recovery_client.rs` 使用真实 `Remote::connect_v2`/`Store` 接口与宿主
模拟传输（在固定 async 页 VA 上用 `mmap` 映射页、模拟 manager/Store v2 恢复协议与
`ClientRequestId` 执行计数）。映射如下：

| 注入点/验收点 | 测试 | 预期/验证 |
|---|---|---|
| 发布前预览不推进、提交/回退边界、窗口外对账拒绝 | `async_batch::tests::publish_peek_does_not_advance_and_failed_attempts_reuse_the_ordinal` | 下一 ordinal 复用，不越窗 |
| 写入页/尾指针后通知失败 | `notification_failure_does_not_desync_the_next_request` | 首请求显式错误且不执行；下一请求同 ordinal 成功一次，副作用仅 1 次 |
| COMPLETE 回复丢失 | `reply_loss_is_resolved_by_query_without_repeating_the_effect` | 有界超时后查询 `Complete`，副作用仅 1 次 |
| 已发布 tail 但 Store 暂不完成（stall） | `stalled_reply_uses_bounded_in_progress_polls_and_one_same_id_retry` | 8 次 `InProgress` 轮询后有界同 id 重试；执行恰好 1 次 |
| Store 存活但静默无回复 | `live_silent_store_times_out_with_an_explicit_error_and_next_request_progresses` | 约 2 秒期限返回 `-110`（测试内 tick 界 <2000），Store 存活；后续请求进展，旧页至多执行 1 次 |
| Unknown 写入 | `unknown_write_is_not_replayed_and_next_request_progresses` | 首请求 `Err(-5)`，无重放；后续请求使用新序号进展，副作用各 1 次 |
| 只读 Unknown 同 id 重试 | `unknown_read_retries_the_same_id_once_without_repeating_the_effect` | 重开 generation 后同 id 仅重试一次，不重复执行，返回失败页 |
| 查询本身超时 | `query_timeout_is_explicit_without_replay_and_next_request_progresses` | 查询超时返回 `-110`，不重放；下一请求进展，副作用各 1 次 |
| OPEN 回复丢失 | `lost_open_reply_is_retired_and_the_next_request_progresses` | 首 OPEN 超时 `-110`；旧活跃会话被 `raw_close_slot` 退役，重试 OPEN 成功 |
| 真实 Remote 高序号连续批（R1） | `normal_batches_continue_past_the_absolute_skip_bound_on_real_remote` | 1..=1100 连续成功（含 1026、1100），每批执行 1 次 |
| 真实 Remote 超限快进（R1） | `oversized_skip_is_refused_on_real_remote_without_executing_or_rewinding` | 水位 5000、本地完成 0 时两次返回 `-11`，无执行且不回退 |
| 10000 批无故障状态机（R1） | `ten_thousand_fault_free_batches_never_hit_the_skip_bound` 等 `recovery_continuation` 3 项 | 连续 10000 批零跨度通过；高序号小跨度通过；超限拒绝且水位不回退；1024 跨度按 4 分块 |

## 命令与结果

以下命令为成员在本片 owned 文件与共享工作树上实际执行的聚焦 host 命令；原始输出不入库。

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `cargo test -p prima-runtime --lib recovery::client --offline` | 本次实跑（R1 提交前） | 退出 0；10 passed / 0 failed（含更新后的距离边界与高序号用例） | host 单测 |
| `cargo test -p prima-runtime --test recovery_continuation --offline` | 本次实跑（R1/R2 后） | 退出 0；3 passed / 0 failed | host 状态机 |
| `cargo test -p prima-runtime --lib --offline` | 本次实跑（R2 后） | 退出 0；109 passed / 0 failed | host 单测 |
| `cargo test -p prima-linux --lib --offline` | 本次实跑（R1/R2 后） | 退出 0；24 passed / 0 failed | host 单测 |
| `cargo test -p prima-linux --test recovery_client --offline` | 本次实跑（R2 后） | 退出 0；10 passed / 0 failed（约 0.06s） | host 集成/故障注入 |
| `cargo check -p prima-linux --lib --offline` | 本次实跑（R1 后） | 退出 0 | 宿主编译 |
| `cargo check -p prima-linux --tests --offline` | 本次实跑（R2 后） | 退出 0，无 warning | 宿主编译 |
| `rustfmt --edition 2024 --check <owned 文件>` | 本次实跑（R2 后） | 退出 0（`FORMAT_OK`） | 格式 |
| `git diff --check -- <owned 文件>` | 本次实跑（R2 后） | 退出 0（`DIFF_CHECK_OK`） | 格式 |
| team-lead 提交前复跑（`prima-runtime --lib` 109、`recovery_continuation` 3、`prima-linux --lib` 24、`recovery_client` 10） | 提交 `f9811c1` 前的 lead 记录 | 全部通过并提交 | host |

未运行项及原因：`cargo xtask test`、`cargo run -p xtask -- ...`（QEMU 串行/镜像编排由
lead 执行，且本片未修改默认镜像冻结事件）；`cargo test --workspace`、`cargo xtask lint`、
`cargo xtask tcb`、`docs.py build/check`、Lean/形式检查均未运行。原因：共享工作树存在
其他成员并行改动，且 lead 要求本片只跑聚焦 host 测试、不运行构建/文档检查。

## 失败、反例与限制

- **质量与失败记录**：本片聚焦测试无产品回归失败。编写新测试时曾出现两次测试预期错误并
  已修正：一是 `commit_publish` 在窗口内允许一次推进多个 ordinal（skip 分块），测试改为
  使用超出窗口的 tail 验证拒绝；二是在 skip 分块测试中误在未提交前逐 ordinal 断言
  `next_publish()`，改为提交前只断言起始 ordinal。两项均为测试代码修正，不改变协议常量
  或既有行为；R1 边界测试保留并更新为距离语义。
- **写页/尾指针失败注入限制**：宿主 `Runtime::write_user_bytes` 直接访问宿主映射内存而
  不经过 `SyscallTransport`，无法在集成测试中产生该层 I/O 错误；因此页/tail 写失败路径
  由代码顺序保证（写页、写 tail 先于 `commit_publish`，任一失败直接返回且 Producer 不
  推进）以及 `async_batch` 事务单元测试覆盖。`recovery_client` 集成测试注入的是页/tail
  更新完成后的通知失败、Store 拒绝、回复丢失、静默超时与查询超时。
- **静默超时语义**：`-110`（ETIMEDOUT）为明确失败出口；`Unknown` 写入返回 `-5`（EIO）。
  Store 存活且静默时，后续请求可进展，但被放弃序号对应的旧页在 Store 恢复后最多执行一次
  （不会被同 id 或新序号盲目重放两次）；这是 `Unknown` 副作用的显式限制，未伪造成功。
- **跳过上限与恢复范围**：Store 重启后若水位远高于本地已完成且跨度超过
  `MAX_RECOVERY_SKIP = 1024`，仍明确拒绝（-11），不会无限等待或回退旧序号；`Remote`
  恢复假设 Manager 存活，跨 Store 重启的高序号恢复仍受限。重开 generation 的同 id 重试
  也受此跨度上限约束。
- **OPEN 回复丢失/陈旧会话**：`raw_close_slot` 与 OPEN 重试均为有界尽最大努力清理；若
  Store 本身不可用仍返回明确错误，未把该路径声称为 QEMU 已验证。`close_slot_v2` 收到
  超时会返回明确错误且保留本地映射，下一次请求再按 Store 响应处理。
- **证据范围**：`recovery_client` 是 host 模拟 Store/Manager 的协议级测试，不证明真实
  QEMU Store 的并发/调度、真实 WAL 持久化或驱动任务死亡续执行；未改默认镜像冻结事件，
  不勾选任何阶段退出条件。
- **契约文字提案（未改 spec）**：建议在
  [客户端身份与恢复补充契约](../specs/2026-12-26-stage7-client-identity-recovery.md)
  “有界规则”中把“快进跨度上限 `MAX_RECOVERY_SKIP = 1024`”明确为“目标相对当前已完成/
  本地水位的实际快进跨度（目标 ordinal 减本地 completed）”，避免被读成绝对序号上限。
  该提案由 lead 在文档片处理。

## 阶段/profile 影响

- 不修改阶段退出条件、九轨勾选、profile、白名单、预算、wire 标签或默认镜像冻结事件；
  `report-stage7-gap-review-20261226` 的 R1/R2 缺口由本片证据补强，但阶段 7 仍不签署。
- 仅修改 owned 实现与新增测试文件；未改 `prima-runtime/src/protocol.rs`、
  `libos/linux/c/prima_bulk.h`、`xtask/**`、`Cargo.lock` 或文档索引/阶段跟踪表。

## 后继关系

- 前序发现：[阶段 7 九轨缺口审查](2026-12-26-stage7-gap-review.md)。
- 实现契约：[客户端身份与有界恢复补充契约](../specs/2026-12-26-stage7-client-identity-recovery.md)、
  [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)。
- 后续复核：需由 lead 在干净候选上运行 R1/R2 相关 QEMU/工作区/文档检查与组织级独立
  复核；若出现旧序号复用、重复副作用、无关域停滞或超时后无法进展，应立即重审本片结论。
