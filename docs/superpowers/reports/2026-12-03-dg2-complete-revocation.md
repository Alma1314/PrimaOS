---
id: report-dg2-complete-revocation
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-03
---

# DG-2：完整撤销的完成点、结算与重启重新授权

## 结论与范围

落实 [DG-2 契约](../specs/2026-12-03-dg2-complete-revocation.md) 的 DG-2-0..2：

- 冻结撤销域与完成点：能力/别名、Namespace、IPC 排队/已交付消息、Gate 请求、
  服务会话/OFD、bulk 批、CPU/TLB 映射、DMA（未决）与审计；规定“已提交操作结算”
  与“重启重新授权”的身份规则。
- 审计确认这些完成点在代码中已存在：STAB-3 容器退休身份、DG-1/STAB-1 TLB
  确认前不回收、Gate 授权丢失终止请求、Store 按 `task_cookie` 退休会话。
- 新增 3 项 host 负例：撤销审计满原子性、撤销后任务退出丢弃容器身份一次、
  Task id 复用生成新 cookie。
- 在 `lean/README.md` 登记模型到实现的**有界映照**：`Formal.Revoke` 只覆盖能力
  子树；容器释放、Gate、会话、重启与 DMA 只有实现证据。

本片是**契约与 host 证据**：没有新增 QEMU 机证；DMA、死会话槽回收机证、
组件重启与并发撤销仍未完成。不勾选 7-D。

## 基线与输入

- 代码基线：`bda77fa`（DG-1）。
- 契约：[DG-2 完整撤销](../specs/2026-12-03-dg2-complete-revocation.md)。
- 上位：[跨层设计缺口收口计划](../plans/2026-12-01-design-gap-closure.md)（DG-2）、
  [阶段 7 范围](../specs/2026-10-31-stage7-scope-decisions.md)（G4/S7-D.1）。
- 既有输入：[DG-0 资源生命周期](../specs/2026-12-03-dg0-resource-lifecycle.md)、
  [STAB-3 容器退休身份](2026-12-03-stab3-retired-container-token.md)、
  [DG-1 时间与 TLB 期限](2026-12-03-dg1-time-base.md)、
  [P3 收口](../../../archive/reports/2026-11-25-p3-closeout.md)。

## 撤销域审计（落表依据）

| 撤销域 | 现有实现 | 完成点 | 证据 |
|---|---|---|---|
| 能力/别名 | `revoke_capability` 删活动位置/记录、释放槽；消息/Namespace 保留退休句柄 | 位置/记录删除 + generation 递增 | STAB-3 host 反例 |
| Namespace | `ns_unbind`/`ns_unmount`/`ns_destroy` | 清条目；活动 cap 只删位置（偏差） | STAB-3；本片不再改 |
| IPC 消息 | 入队即已提交；撤销只使其中句柄退休；接收不重建授权 | 接收出队；销毁随接收者丢弃 | `revoked_message_token_*` |
| Gate 请求 | `gate_cap_loss_plan`/`commit_gate_cap_loss`、`gate_on_task_destroy`、`gate_finish` | 全部未决请求终止、等待释放、帧按来源处理 | `last_gate_authority_loss_*`、`service_death_*` |
| 会话/OFD | Store 轮询按 `task_cookie` 退休 channel、`close_owner` | cookie 失配即退休；最后 owner 关闭才减引用 | `service.rs`、`sessions.rs` 测试 |
| bulk 批 | `async_batch::cancel` 仅未认领批 | 认领后不可撤销 | P3 收口 |
| CPU/TLB | DG-1/STAB-1 清叶→目标集→确认→回收 | 确认前不回收 | DG-1/STAB-1 |
| DMA | 未实现 | — | 依赖 DRV-1 |

## 新增实现与负例

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs`（测试） | `revoke_audit_full_preserves_the_subtree_positions_and_events`：容量差一条时撤销返回 `AuditFull`，记录、位置、槽与事件不变 |
| 同上 | `task_exit_after_revocation_drops_retired_message_tokens_once`：退休身份随接收者销毁只清消息，不重复 `CapabilityDropped`、不复活 |
| 同上 | `reused_task_id_gets_a_new_incarnation_cookie`：id 复用 generation 递增，旧 `task_cookie` 不匹配任何活动 Task |
| `docs/superpowers/specs/2026-12-03-dg2-complete-revocation.md`（新） | 撤销域/完成点/结算/重启/注入矩阵 |
| `lean/README.md` | DG-2 映照边界表：仅能力子树有 Lean 模型 |

### 行为与事件变化登记

- **无默认镜像事件变化**：新增仅为 host 单元测试；内核撤销实现未改。
- **无审计事件变化**：负例断言既有事件；不新增/重排事件。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1283 passed / 0 failed / 1 ignored（kernel 606，含 3 项新负例） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `cargo run -q -p xtask -- test-async`（实验探针，未采用） | 多轮 death 两轮 PASS；临时移除直连退休扫描后仍两轮 PASS，敏感性未复现；已 `git restore` 回退 | QEMU BIOS |
| `cargo run -q -p xtask -- test-async`（恢复后基线） | PASS：`cases=10 runs=2` | QEMU BIOS |
| `python3 scripts/docs.py self-test` / `build` / `check` | PASS：self-test；505 文档；`check --base bda77fa` 通过 | 文档 |

## 失败与限制

1. **无新增通过的 QEMU 机证**：本片只新增 host 负例；Gate/TLB 的机器证据引用
   既有报告。死会话多轮探针的敏感性实验未采用（见第 3 条），恢复后
   `test-async` 两轮基线通过。
2. **DMA 未实现**：映射与在途传输的撤销完成点未定义（DG-7/DRV-1）。
3. **死会话槽回收未取得敏感机证**：P3 `death` 只证明存活会话继续，不观察 Store
   槽回收。本片尝试把探针扩为 16 轮“死亡→新 incarnation→存活批”，并临时移除
   Store 的直连会话退休扫描后重跑 `test-async`，两轮仍通过——该探针不能单独
   敏感地证明槽回收（Task slot 未形成可观察冲突）。实验已回退，代码未改；
   需要 Store 侧槽计数或耗尽型探针。
4. **无并发负例**：内核撤销与提交在单锁内串行；跨 CPU 用户可调撤销不开放。
5. **`ns_destroy` 活动 cap 不收槽**：STAB-3 已登记的细化偏差保留，本片只冻结语义。
6. **重启只有身份规则**：Task/会话 cookie 不复活由 host 测试与 `sessions.rs` 覆盖；
   组件自动重启/恢复/去重属 DG-5，未实现。
7. **模型映照有界**：Lean 只证明能力子树参考语义；容器退休身份释放、Gate、会话、
   TLB、DMA 无模型，不以 host 负例替代。

## 阶段/profile 影响

DG-2 的契约、完成点审计与 host 负例落地；DMA、会话机证、组件重启与并发撤销未完成，
DG-2 不整体关闭。不勾选 7-D，不改变 P5 签署或阶段退出状态。

## 后继关系

- 死会话槽回收的 QEMU 负例（Store 侧槽复用/耗尽观察）。
- DMA 撤销完成点（DRV-1/DG-7）。
- 组件重启与重新授权协议（DG-5/P6）。
- 并发撤销与形式化（DG-1 的双核负例、Lean 容器/请求模型）。
