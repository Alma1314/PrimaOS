---
id: report-dg5-group-manager
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-4b-3d：管理器受管组接入（G1-d）

## 结论与范围

在 G1-c 内核能力之上接入管理器：

- `prima-runtime::group` 新增 `group_create`/`group_join`/`group_destroy` 转发与 host 测试。
- 管理器在启动时创建一个受管组，把每个经 `create_service` 成功创建的端点 Task 加入组；
  join 失败则该端点整体回滚，不留下组外服务。
- 管理器派生 `{GroupDestroy}` 副本并保留，等待 G1-e 监督者接入后移交。
- 建组失败时确定性停机，不静默退化为“无组管理器”。

管理器接入由 **`service-group` feature** 控制（`prima-user`/`xtask`），默认镜像**不启用**：
组根与 Destroy 副本会占用管理器 Capability 槽、增加审计事件并平移后续用户句柄，直接
改变既有 `caps`/`task_ready` 与句柄编号证据。默认关闭使 36 程序/72 轮的冻结输出保持不变；
待 G1-e 监督者能实际销毁组时再一次性启用并登记基线变化。

本片不实现监督者、管理器重启或真实组销毁；不勾选 7-D/7-G。

## 基线与阅读链

- 基线：`160d5d4`（G1-c）。
- 上位契约：[受管服务组 G1](../specs/2026-12-04-dg5-service-group.md)、
  [外部监督与重启](../specs/2026-12-04-dg5-supervisor-restart.md)。
- 前序：[G1-c 内核能力](2026-12-04-dg5-group-kernel.md)、
  [G1-b host 模型](2026-12-04-dg5-group-model.md)。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/group.rs`（新） | `Runtime::group_create/group_join/group_destroy`；句柄与 errno 转发测试 |
| `prima-runtime/src/syscall.rs`、`lib.rs` | 91–93 号别名与模块导出 |
| `prima-user/src/servicemgr.rs` | feature 下启动建组、派生 Destroy 副本；`create_service` 在 `task_create` 成功后 join，失败回滚端点 |
| `prima-user/Cargo.toml`、`xtask/Cargo.toml` | `service-group` feature 贯通 |
| `xtask/src/main.rs` | `test-group`：要求 feature 已启用，复用 V5 恢复矩阵作为管理器建组/入组的机器见证 |

### 语义

- **fail-closed**：feature 开启时 `group_create` 失败即 `idle()`；端点 join 失败则销毁
  新 Task、释放栈段与私有数据段并返回失败，不在组外发布服务。
- **不改变服务生命周期**：组只记录成员；本片不调用 `group_destroy`，组随管理器进程存活。
- **Destroy 副本**：`cap_derive(root, {GroupDestroy})`，不持 Join，留给监督者；未移交前
  由管理器持有。

## 失败与取舍：默认启用被回退

先把管理器接入默认镜像后，完整 BIOS 套件出现 37 组失败，全部来自同一原因：

- `task_ready`/`TASKCAP` 的 `caps`/`caps_after` 从 **134 → 136**（组根 + Destroy 副本），
  `caps_peak` 148 → 150。
- `CAPACITY` 的 `audit_used` 从 **1144 → 1155**（建组 2 条、派生 1 条、8 次 join）。
- 后续 `service_reply` 的 manager 用户句柄由 `0x10000001d` 平移到 `0x10000001f`。

这些是真实、可解释的容量/句柄变化，但会改写既有 QEMU 证据。按“默认逐字节冻结”的
约定，没有改写基线；改为 `service-group` feature 与 `test-group` 见证，默认路径保持原值。
一次把 134/148/1144 基线改到 136/150/1155 的尝试在句柄校验处同样失败，已回退。

## 命令与结果

以下 Cargo 命令均设 `CARGO_NET_OFFLINE=true`，原始输出只留 `/tmp/` 与 ignored `target/`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime group` | PASS：3 个过滤命中（含 2 个新增转发测试） | host |
| `cargo test --workspace` | PASS：1361 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、57 文件零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo clippy -p prima-user --bins --features service-group -- -D warnings` | PASS | feature 构建 |
| `cargo run -q -p xtask --features service-group -- test-group` | PASS：V5 两轮、`P3ASYNC cases=12 runs=2`、`GROUPPROBE manager=1 joins=all` | QEMU BIOS（feature 镜像） |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo xtask test` | PASS：`full BIOS suite: 36 programs, 72 runs` | 默认镜像，事件未变 |

`test-group` 通过意味着：建组未停机、所有 `create_service` 端点都成功 join；任一失败都会
阻止端点创建，V5 的 open/merged/full/replay/… 用例不可能全过。

## 限制

1. **默认未启用**：普通镜像仍是“无组管理器”；组语义只在 `service-group` 构建中生效。
2. **无销毁**：没有监督者，也没有调用 `group_destroy`；组和成员关系持续到管理器退出。
3. **Destroy 副本未移交**：仅由管理器持有，不构成监督者能力证据。
4. **无管理器重启**：崩溃/重复崩溃/预算耗尽仍属 G1-e。
5. **审计/容量代价已量化但未进默认基线**：feature 构建下 caps +2、audit +11、句柄平移；
   G1-e 启用时须一次性登记。
6. **无跨 CPU 组并发**：与 G1-c 相同，组 syscall 在单状态临界段内串行。

## 阶段/profile 影响

G1-d 以 opt-in feature 交付；默认镜像、阶段 7 勾选与既有 QEMU 事件不变。后继：G1-e
（监督者启动、Destroy 副本移交、管理器死亡→组销毁→新管理器），届时再决定默认启用
与基线更新。
