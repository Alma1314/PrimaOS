---
id: report-dg5-group-model
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-4b-3b：受管服务组 host 模型（G1-b）

## 结论与范围

在 kernel crate 新增纯 `GroupTable` 模型，落实 G1 契约的成员/身份/两阶段销毁语义：

- 组 id 单调、永不复用；槽位可复用但旧 id 不命中新组；`u32` 耗尽 fail-closed。
- 成员不可变：一个 Task 至多属于一个组；重复/跨组加入拒绝；组员满拒绝。
- Task 死亡 `leave` 幂等，仅影响所在组。
- `destroy` 先调用调用方预检；预检失败时组、成员与表项不变；通过才标记销毁并返回
  成员快照。

本片**不接 syscall/Task 生命周期**：真实终止、能力校验、审计与组能力尚未实现；
不改变默认镜像。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/group.rs`（新） | `GroupTable`、`GroupError`、`MAX_GROUPS=8`、`MAX_GROUP_MEMBERS=18`；create/join/leave/destroy/contains/members |
| `kernel/src/lib.rs` | `pub mod group` |

### 关键语义

- **两阶段销毁**：模型不自行判断审计/等待者可终止；由调用方预检，模型只在通过后
  移除组。
- **成员不可迁移**：不提供 move/reparent API；错误路径不改任何成员。
- **失败原子**：预检失败不标记 destroyed、不清成员、不释放槽位。
- **id 耗尽**：`checked_add` 失败时不分配槽位。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `create_join_destroy_returns_members_and_never_reuses_the_id` | 成员快照、旧 id `NotFound`、新组 id 递增、槽位复用不命中旧 id |
| `membership_is_immutable_and_capacity_bounded` | 重复/跨组加入拒绝、18 员上限、未知组 |
| `failed_preflight_leaves_every_member_and_the_group_intact` | 预检失败不改组与成员 |
| `task_death_removal_is_idempotent_and_group_scoped` | leave 幂等且只影响所在组 |
| `group_id_exhaustion_fails_closed` | `u32::MAX` 不分配、不回绕 |

## 命令与结果

以下命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-x86_64-kernel group` | PASS：5 个组测试（+2 既有过滤） | host |
| `cargo test --workspace` | PASS：1348 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（57 文件）、S6-X3 | host + 构建 |

**未运行 QEMU**：模型未被内核路径调用。

## 限制

1. **未接线**：无组 syscall、能力、审计、Task 终止或管理器加入。
2. **无真实预检**：审计/等待者/在途请求的可终止性由后续内核片实现。
3. **固定容量**：8 组 × 18 成员；满时显式错误。
4. **无组能力**：组根/监督者 Destroy 副本尚未实现。
5. **无配额聚合**：组不是 DG-3 计费域。
6. **成员列表快照**：销毁与成员死亡竞态在接线片处理。

## 阶段/profile 影响

G1 从契约推进到可测试的成员/销毁模型，但无内核行为变化；DG-5 不关闭、不勾选 7-G。

## 后继关系

- G1-c：内核组表、能力与 create/join/destroy syscall。
- G1-d：管理器创建组并加入服务。
- G1-e：监督者持 Destroy 副本与重启注入。
