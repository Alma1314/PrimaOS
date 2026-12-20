---
id: report-7d-revocation-completion
kind: report
authority: scoped-implementation-and-validation
status: evidence-complete-review-pending
lifecycle: current
updated: 2026-12-20
---

# 7-D 选择性撤销收口：死会话槽回收机证、重启规则与 Incarnation 模型

## 结论与范围

本片在 `stage7-7d`（基于 `stage7-7c` 的 `929b0db`，含 7-A 与 7-C）上，按
[阶段 7 范围](../specs/2026-10-31-stage7-scope-decisions.md) 的 7-D 义务与
[DG-2 契约](../specs/2026-12-03-dg2-complete-revocation.md) 补齐 DG-2 登记的最后
机器证据与生命周期形式模型：

- 新增 Store 测试控制面 `SERVICE_SESSION_DIAG_TAG`（仅 `revoke-probe` feature 构建），
  在每轮消息扫描之后返回 `(clients, owners, active_direct_channels)` 占用；
- 新增 QEMU 验收命令 `test-revoke`：独立 Task 打开会话后不发送 `CLOSE` 退出，
  Store 必须在下一轮扫描回收 client/owner/async channel；十轮循环超过每 Process
  8 条会话预算，证明回收后仍可继续注册且旧 cookie 未复活；
- 新增 `Formal.Incarnation`（12 条定理）覆盖能力槽 generation、退休容器句柄、
  Task cookie 代次与会话 client 选择的“重启不复活旧授权”；
- 新增 `prima-user/src/sessions.rs` host 负例：同一 Task id 新 generation 在旧 client
  未清出前注册被拒，清出后新 cookie 可注册且旧 cookie 不可选取；
- 补充冻结 7-D 全部撤销域的完成点、结算与限制（
  [补充契约](../specs/2026-12-20-7d-selective-revocation-completion.md)）。

**不勾选 7-D**：组织级独立复核未做；DMA 无 IOMMU/每域授权映射（7-F/DRV-1）；
`ns_destroy` 活动 cap 不收槽偏差保留；无多 CPU 同时撤销压力与 owner 槽耗尽机证。
主工作树中另一智能体的 7-B 未提交改动未被读取、覆盖或合并；本片只在隔离
worktree `stage7-7c` 所在目录的分支 `stage7-7d` 中提交。

## 实现内容

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/protocol.rs` | 新增 `SERVICE_SESSION_DIAG_TAG` 注释与常量；仅诊断构建处理 |
| `prima-user/Cargo.toml`、`xtask/Cargo.toml` | 新增 `revoke-probe` feature（默认关闭） |
| `prima-user/src/service.rs` | Store 在认证会话分支处理 diag：扫描后返回 client/owner/active direct channel 计数；仅 `revoke-probe` 编译 |
| `libos/linux/c/prima_abi.h`、`libos/linux/c/prima_async_probe.h` | `PRIMA_SESSION_DIAG` 与 `prima_async_probe_revoke`：主 Task 保留会话，循环派生独立 Task 打开会话后 abandon/退出（不 CLOSE），轮询 diag 直到占用回到基线；十轮超过每 Process 限制 |
| `libos/linux/c/stage5_revoke.c` | 专用 `test-revoke` 镜像入口，输出 `S9REVOKE|case=session_slots;status=…` 与 `S9REVOKEDONE` |
| `xtask/src/image.rs`、`xtask/src/main.rs` | `Stage5Program::Revoke` 镜像、`build_images_for_revoke`、`test-revoke` 两轮 QEMU 验证与跨轮 case 流一致检查 |
| `prima-user/src/sessions.rs` | 新增 host 反例 `same_task_id_new_generation_requires_dead_client_retirement` |
| `lean/Formal/Incarnation.lean`、`lean/Checks/Incarnation.lean` | 12 条生命周期定理、公理审计与 `#eval` 锚 |
| `docs/superpowers/specs/2026-12-20-7d-selective-revocation-completion.md` | 7-D 全维度完成点、结算、重启与限制冻结 |

### 完整撤销域对照（现有 + 本片证据）

| 域 | 实现/现有证据 | 本片新增或复跑 |
|---|---|---|
| 派生能力/别名 | `revoke_capability` 子树、槽 generation、退休句柄历史 | `Formal.Incarnation` `alloc_check`/`freed_handle_rejected`/`free_then_alloc_no_revival` |
| Namespace 引用 | STAB-3 host 负例；`ns_destroy` 偏差登记 | 补充契约保留偏差说明 |
| IPC 消息 | `revoked_message_token_*`、`task_exit_after_revocation_*` | 契约结算表与 `Formal.Incarnation` 容器释放 |
| Gate 请求 | `gate.rs` 授权丢失/终止/审计原子 host 测试 | 契约映射；未改 Gate 代码 |
| 会话/OFD | Store 死亡扫描、`close_owner`、`sessions.rs` 旧 cookie 测试 | `test-revoke` 十轮回收 + 敏感实验；host 新反例；`test-restart` 旧 fd/OPEN 失效复跑 |
| bulk/恢复请求 | 取消/恢复控制、`async_batch` | `test-async` 与 `test-crash-points` 复跑 |
| CPU/TLB 映射 | `tlb.rs`/`stop.rs` 确认后才回收 | `test-shootdown` 2/4 vCPU 各两轮复跑 |
| DMA/设备 | `Device::drop` reset 确认前保留 DMA 缓冲；块服务固定队列 | `test-storage` 24 条真实 virtio-blk 复跑；契约登记无 IOMMU 限制 |
| 重启重新授权 | DG-5 重启/管理器/Store 证据 | `Formal.Incarnation` cookie/client 定理；`test-restart` 复跑 |
| 已提交结算 | DG-5 崩溃窗口与取消 | `test-crash-points` 6 用例两轮、`test-async` 13 用例两轮复跑 |
| 审计 | 追加式 fail-stop | 沿用 DG-2/DG-3 证据 |

## 命令与结果

原始输出仅在 `/tmp/7d_*.log` 与 ignored `target/`；以下为必要摘录。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1512 passed / 0 failed / 1 ignored（较 7-C 1511 多 1 个新 host 反例） | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机 `deny(unsafe_code)`、零 unsafe（58 文件）、S6-X3 | host/静态 |
| `cargo run -q -p xtask --features revoke-probe -- test-revoke` | PASS：`PASS qemu bios REVOKE run=1/2`、`PASS 7DREVOKE cases=1 runs=2` | QEMU |
| 同一探针的敏感实验（临时移除 Store client 退休循环） | 失败：`S9REVOKE|case=session_slots;status=60`、`S9REVOKEDONE|fail=1`，xtask 报缺少 status=0；恢复后重跑 PASS | QEMU 反例 |
| `cargo run -q -p xtask -- test-async` | PASS：`P3ASYNC cases=13 runs=2` | QEMU |
| `cargo run -q -p xtask --features store-restart -- test-restart` | PASS：`DG5RESTART cases=14 runs=2` | QEMU |
| `cargo run -q -p xtask --features store-restart -- test-crash-points` | PASS：`DG5CRASHPOINTS cases=6 runs=2` | QEMU |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：2/4 vCPU 各两轮，`retire_safe`/`replace_order` 等 witness 保持 | QEMU |
| `cargo run -q -p xtask --features disk-test -- test-storage` | PASS：24 条 storage 用例（含两轮真实 virtio-blk 与 invalid/readonly） | QEMU |
| `elan run leanprover/lean4:v4.35.0 lake build Formal.Incarnation` | PASS：模块构建 | Lean |
| `elan run leanprover/lean4:v4.35.0 lake env lean Checks/Incarnation.lean` | PASS：12 条定理审计；`#eval` 输出 `true/false/false/2/false/true/true/false/true/false/true/false` | Lean |
| `lake build`（整套） | FAIL（环境）：`Formal.RecoveryDedup`/`Formal.RecoveryWAL` 报 `failed to create thread: Resource temporarily unavailable`（既有环境线程上限，非本片改动）；未声称整套 Lean 全绿 | Lean（部分） |

`test-revoke` QEMU 关键截取：

```text
PASS qemu bios REVOKE run=1
PASS qemu bios REVOKE run=2
PASS 7DREVOKE cases=1 runs=2
```

敏感实验输出：

```text
S9REVOKE|case=session_slots;status=60
S9REVOKEDONE|fail=1
ERROR 7-D revoke run 1 missing witness "S9REVOKE|case=session_slots;status=0"/"S9REVOKEDONE|fail=0"
```

`Formal.Incarnation` 定理与公理：

- `alloc_check`、`freed_handle_rejected`、`free_other_slot_preserved`、`free_idempotent`、
  `free_then_alloc_no_revival`、`container_release_keeps_token`、`spawn_valid`、
  `reused_task_id_rejects_old_cookie`、`valid_unique_generation`、
  `register_rejects_new_cookie_while_old_present`、
  `register_after_death_retires_old_cookie`、`select_client_requires_cookie`。
- 公理依赖：无 `sorryAx`/`native`；`freed_handle_rejected`/`free_idempotent` 使用
  `propext`、`Classical.choice`、`Quot.sound`，`free_then_alloc_no_revival` 与
  `register_after_death_retires_old_cookie` 使用 `propext`/`Quot.sound`，其余仅
  `propext`。模型不覆盖子树遍历、审计、owner 配额、Gate、TLB/DMA 硬件或 Rust 逐步细化。

## 失败与修复记录

1. **`test-revoke` 失败路径超过 30 s QEMU 超时（已修）**：首版失败轮询为
   `40000 × 10` 次 diag+8 yields，在去退休的敏感实验中 QEMU 30 s 超时而非返回
   探针状态；将轮询上限降至 `64`（每次仍 yield 8）后，同一敏感实验在轮内返回
   `status=60`、`fail=1`，正常路径仍两轮 PASS。未放宽 QEMU 超时或断言。
2. **敏感实验后恢复**：临时在 `prima-user/src/service.rs` 给 client 退休条件加
   `&& false` 以验证探针敏感性；实验后已从备份恢复并重跑 `test-revoke` 与 workspace
   测试，最终 diff 不含该临时条件。
3. **Lean 整套构建环境失败（未归因本片）**：`Formal.Incarnation` 模块构建与
   `Checks/Incarnation.lean` 审计通过；整套 `lake build` 仍因既有
   `Formal.RecoveryDedup`/`Formal.RecoveryWAL` 线程创建失败中止，报告不声称整套通过。

## 限制与未覆盖

- 会话 QEMU 证据覆盖 client 条目、direct async channel 段与每 Process 会话预算的
  回收/复用；**owner（Process）槽耗尽复用**仅由 host `Sessions` 测试与同一扫描循环
  代码覆盖，未在 QEMU 中耗尽 31 个 owner 槽或跨进程强制死亡。
- 无多 CPU 同时撤销/提交压力：内核状态锁串行；2/4 vCPU 证据是 TLB 映射失效与
  消费者确认，不是任意并发撤销矩阵。
- DMA 仅覆盖当前服务自持固定设备队列/缓冲与 reset 确认前保留；无 IOMMU、无每域
  DMA 授权映射或设备直通撤销（7-F/DRV-1）。
- `ns_destroy` 活动 Capability 只删位置、不回收槽位的既有细化偏差保留（STAB-3 非目标）。
- 未新增用户可调 `cap_revoke`；未撤回已提交副作用；未复验 7-B 每 CPU 调度下的
  并发撤销；未做整机断电持久。
- 组织级独立复核未完成；7-D 保持 `[ ]`。

## 阶段与证据影响

- 新增补充契约与报告进入 `docs/superpowers/{specs,reports}/`，更新
  `Prima OS 实现阶段.md` 证据索引与 7-D 行说明（勾选保持 `[ ]`）。
- 更新 `docs/architecture/topics/capability-ipc.md`、`resources.md`、`recovery.md`、
  `lean/README.md` 与两份 README 索引；`scripts/docs.py build/check` 通过。

## 2026-12-20 合并后复测

旧检查只要求成功子串和两次相同输出，可能接受两轮都含冲突记录的串口流。
现在每轮必须恰好依次出现一次 session_slots 成功与 fail=0 结束记录，
并继续拒绝 panic。新增重复、矛盾、数值后缀反例。
`cargo run -q -p xtask --features revoke-probe -- test-revoke` 退出 0，
`PASS 7DREVOKE cases=1 runs=2`。在 lean 目录执行
`LEAN_NUM_THREADS=2 ~/.elan/bin/lake build` 退出 0（29 jobs），含缓存重放。
此前线程上限失败保留，未增加并发撤销或设备直通证据。
