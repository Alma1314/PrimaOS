---
id: report-dg5-group-kernel
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-4b-3c：受管服务组的内核能力与 syscall（G1-c）

## 结论与范围

把 G1-b 的 `GroupTable` 模型接到内核对象与 syscall：

- 新增 `ObjectKind::Group` / `ObjectRef::Group(id)` 与追加权限 `GroupJoin`、`GroupDestroy`
  （D17 末尾追加，位 34/35；既有 0–33 的位号与渲染顺序不变）。
- 新增 `SYS_GROUP_CREATE=91`、`SYS_GROUP_JOIN=92`、`SYS_GROUP_DESTROY=93`；
  `prima-abi` 的生产号表与逐号冻结台账同步。
- `group_create` 铸造 `{Derive, GroupJoin, GroupDestroy}` 根 Capability，追加
  `ObjectCreated` 与 `CapabilityMinted`。
- `group_join` 同时要求组能力 `GroupJoin` 与成员 Task Capability `TaskDestroy`；
  拒绝自身、init、已死与 `Prepared` 成员；成员不可迁移（重复/跨组加入拒绝）。
- `group_destroy` 先做原子预检：任一成员 `Running`/`Prepared`、其 Process 仍有活线程、
  或审计总量不足时整体拒绝，不终止任何成员。通过后按既有 `task_destroy` 路径逐个终止；
  单成员失败时组置为失败并保留成员供清点，不复活已终止成员。
- Task 死亡路径（`destroy_task_body`）调用 `GroupTable::leave`，成员自动离开组。
- 组表存放在按实例分段的静态 arena（与 gate 表同一模式），`BootstrapState` 仍为 13312 B，
  13 KiB 守卫未放宽。

本片**不接管理器/监督者**：没有启动创建组、没有 Destroy 派生副本移交、没有管理器死亡
检测或重启注入；不勾选 7-D/7-G，不改变默认镜像行为。

## 基线与阅读链

- 基线：`a15660e`（工作树另有非本片改动，未纳入）。
- 上位契约：[受管服务组 G1](../specs/2026-12-04-dg5-service-group.md)、
  [外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md)、
  [DG-5 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)。
- 前序实现：[G1-b host 模型](2026-12-04-dg5-group-model.md)。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/rights.rs` | `Right::GroupJoin/GroupDestroy`（追加）、`ObjectKind::Group` 及合法权限集；冻结位序测试扩为 36 项 |
| `kernel/src/group.rs` | `GroupTable` 移到静态 arena（每实例一段）；新增 `begin_destroy`/`finish_destroy`/`fail_destroy`/`live` 与三阶段失败状态 |
| `kernel/src/bootstrap.rs` | `ObjectRef::Group`、组表访问器与 `claim_group_table`、`group_create/join/destroy` 与全局包装、`GroupOpError`、`GroupDestroyed`、`GroupJoined` 审计、Task 死亡 `leave` |
| `kernel/src/syscall.rs` | 91–93 分派、句柄解码/编码与 `group_errno`；销毁后清成员调度槽 |
| `prima-abi/src/lib.rs` | `SYS_GROUP_*` 常量、宏生成的号表与手写冻结台账 |

### 关键语义

- **能力划分**：组根只能由创建者铸造；`Derive` 可派生子集。只有 `GroupDestroy` 的副本
  能销毁组但不能加入成员（`MissingRight`）。
- **原子预检**：预检成本取成员 `destroy_audit_events` 之和加 `MAX_TASKS + 1` 的取消/组事件
  余量，并复用 gate 审计诊断；预检失败不改组、成员、审计或 Task 状态。
- **旧能力不复活**：组销毁后表项移除、id 永不复用；旧 Capability 的 `target_live` 为假，
  `authorize` 返回 `TargetDead`。Capability 槽位仍由持有者显式 drop 或随 Task 退出回收。
- **失败状态**：预检通过后单成员终止失败时，组标记 `failed`；后续 join/destroy 返回确定
  错误，成员快照保留供重启清点。已终止成员不会复活。
- **审计域**：成员终止与组销毁对象事件记入内核域，避免调用者域预算不足时在部分终止后
  追加 panic；`group_create`/`group_join` 的用户事件仍在调用者域预检后追加。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `group_create_mints_a_live_root_capability_with_group_rights` | 根权限、目标存活、`ObjectCreated`/`CapabilityMinted` 各一条 |
| `group_join_requires_both_rights_and_membership_is_immutable` | 重复加入、自身成员、仅 Destroy 副本缺 `GroupJoin` |
| `group_destroy_preflight_is_atomic_and_then_terminates_every_member` | Running 成员时整体拒绝且审计不变；Ready 后成员全部终止、组移除、旧能力 `TargetDead` |
| `group_destroy_leaves_outsiders_and_task_death_removes_membership` | Task 独立死亡自动离开组；非成员不受影响 |
| `two_phase_destroy_blocks_joins_and_preserves_members_on_failure` | 销毁中拒绝新成员；失败状态保留快照、重复销毁确定失败 |
| `finish_destroy_removes_the_slot_and_old_id_never_matches` | 完成后槽位移除、旧 id 不匹配 |

## 命令与结果

以下 Cargo 命令均设 `CARGO_NET_OFFLINE=true`，原始输出只留在 `/tmp/` 与 ignored `target/`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-x86_64-kernel group` | PASS：13 个过滤命中（含 6 个新增组测试） | host |
| `cargo test -p prima-x86_64-kernel` | PASS：624 passed / 0 failed / 1 ignored | host |
| `cargo test --workspace` | PASS：1359 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、57 文件零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo xtask test-async` | PASS：V5 两轮、`P3ASYNC cases=12 runs=2` | QEMU BIOS 冒烟 |

完整 `cargo xtask test` 在本机 580 s 上限内未完成（超时终止，无结果输出）；不改门限、
不把未完成运行计作通过。默认镜像不调用 91–93，本片的行为回归由上述 host 测试覆盖，
`test-async` 只证明加入新号与组表领取后 boot/恢复路径仍可运行。

## 限制

1. **未接管理器/监督者**：没有 G1-d（启动创建组、服务加入、Destroy 副本移交）与
   G1-e（管理器死亡→组销毁→新管理器）；不构成组件透明恢复证据。
2. **Running 成员不被强制停核**：组成员在其它 CPU 上运行时整体拒绝（`EAGAIN`），
   不尝试停核；跨 CPU 组销毁留给后续片与 DG-1/STAB-1 的停核屏障。
3. **并发组操作未取证**：组 syscall 在单个 Bootstrap 状态临界段内串行；多 CPU 同时
   join/destroy 的竞态没有机器反例。
4. **审计失败注入未机器化**：host 覆盖 Running 预检失败；审计耗尽只在代码路径上
   复用既有 gate 诊断，没有单独的组销毁注入探针。
5. **旧 Capability 槽位**：销毁只让目标失活，不主动撤销全部派生副本；槽位随持有者
   drop/Task 退出回收。旧句柄不会命中新组。
6. **容量**：8 组 × 18 成员；组不是 DG-3 配额聚合域。
7. **无 guest 见证**：91–93 尚未被冻结白名单程序调用。

## 阶段/profile 影响

G1 从 host 模型推进到内核能力与 syscall，但无管理器/监督者接线、无 guest 机器见证；
7-G 不勾选、阶段状态与默认镜像不变。后继：G1-d 管理器接入 → G1-e 监督者销毁与重启注入。
