---
id: report-dg5-supervisor-boot-wiring-qemu
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
updated: 2026-12-18
lifecycle: current
---

# DG-5-4b-1：外部监督任务启动接线（QEMU）

## 结论与范围

在 `service-supervisor` feature 下补齐真实外部监督任务的**启动接线**：

- `init` 先创建独立的 ring3 监督任务（服务映像段新条目 `SERVICE_IMAGE_KIND_SUPERVISOR =
  0x108`，固定映像 `prima-supervisor`），再把服务映像段交给它；监督者从映像目录
  解析管理器 ELF 入口、自建 8 页栈并 `task_create` 管理器，随后转发管理器的
  HELLO、wake、段和 finish 消息给 `init`。
- 内核 `service-supervisor` 启动凭据（监督者回发凭据与 8 页栈段）通过 boot info
  新偏移交给 `init`；监督者只持启动管理器所需的凭据与只读服务映像段，结构性根
  Namespace 只给 `Derive|NsResolve`。
- QEMU `test-supervisor` 在完整 V5 异步会话矩阵上验证 13 个 case 两轮通过，同时
  核验：`init` 收到的 HELLO 低 8 位等于共享 trace 中管理器 `self_id`（8）、
  bits 16..23 为监督者 Task id（5）、`TASKCAP` 存活任务为 13（默认 12 + 监督者）。
- 默认镜像不编译监督者条目或凭据路径；默认 init 生成字节/指纹保持不变。

**仍未做**：监督者尚未观察管理器死亡、未持 `GroupDestroy` 副本、未运行重启预算/
时钟，也无管理器重启（DG-5-4c）；Store 持久段所有权仍属管理器，未迁移到监督者
（DG-5-4b-2）；监督者自身崩溃（4d）、真实崩溃注入与断电/`fsync` 仍未覆盖。DG-5
不关闭、7-G 不勾选。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-abi/src/lib.rs` | `boot_abi` 新增 `OFF_SUPERVISOR_SEND_CAP` 与 `OFF_SUPERVISOR_STACK_CAP` |
| `kernel/src/user.rs` | `service-supervisor` 下把监督者回发凭据与栈段句柄写入 boot info；默认布局不变 |
| `kernel/src/bootstrap.rs` | `service-supervisor` 下 `SYS_TASK_CREATE_RECLAIM` 提前复用可回收 Dead 槽（监督者在管理器之前多占一个 Task，固定 18 槽表仍容纳既有服务）；`dead_backup` 按实际复用的槽判断；默认 `task_create`/`task_create_reclaim` 语义不变 |
| `prima-runtime/src/protocol.rs` | 新增 `SERVICE_IMAGE_KIND_SUPERVISOR = 0x108` |
| `prima-initgen/src/{lib,code,syscall}.rs` | `Manifest` 增加可选 `supervisor_index`；有监督者时创建块改为创建监督者（发送/栈凭据槽、根权限 `Derive|NsResolve`、调用 `SYS_TASK_CREATE_RECLAIM`），HELLO 循环保存收到的管理器 cap 到既有回执槽，客户端请求根权限恢复；`supervisor_index=None` 生成字节与既有哈希完全一致 |
| `prima-user/src/supervisor.rs`、`prima-user/Cargo.toml` | 新独立映像 `prima-supervisor`：目录解析管理器入口、派生自身 `TaskSend` 与服务映像副本、创建/映射管理器栈、建立转发循环（HELLO 附带监督者 id 位、wake/只读段/finish 原样转发） |
| `xtask/Cargo.toml`、`xtask/src/image.rs`、`xtask/src/linux_proxy.rs`、`xtask/src/main.rs` | `service-supervisor` feature 加入监督者映像条目与 init 下标；新增 `test-supervisor`（要求该 feature），运行 V5 异步矩阵两轮并校验 Y 页 HELLO、共享 trace `EVENT_SERVICEMGR` 的 `self_id` 与 `TASKCAP tasks=13` |

## 验证

| 命令 | 结果 |
|---|---|
| `cargo run -p xtask --features service-supervisor -- test-supervisor` | PASS：`PASS qemu bios supervisor run=1/2`、`PASS DG5SUPERVISOR cases=13 runs=2 manager=8 supervisor=5`（两轮 case 流一致） |
| `cargo run -p xtask -- test-async` | PASS：`PASS P3ASYNC cases=13 runs=2`（默认镜像不含监督者） |
| `cargo test -p prima-x86_64-kernel` / `cargo test -p prima-x86_64-kernel --features service-supervisor` | PASS：各 636 passed / 0 failed / 1 ignored |
| `cargo test -p prima-initgen` | PASS：2 passed（默认生成哈希不变） |
| `cargo test -p prima-user` | PASS：45 passed |
| `cargo test -p prima-abi` | PASS：9 passed |
| `cargo clippy -p prima-x86_64-kernel --features service-supervisor --all-targets -- -D warnings`、`cargo clippy -p xtask --features service-supervisor --all-targets -- -D warnings` | PASS |
| `cargo run -p xtask -- lint` | PASS：fmt、clippy -D warnings、kernel bare-metal `deny(unsafe_code)`、零 unsafe、S6-X3 边界 |

## 关键语义与反例

- **管理器由监督者创建**：管理器 `initial_cap0` 是监督者从自身 `self_cap` 派生的
  `TaskSend`，故其 `peer_raw` 指向监督者；管理器 HELLO 先到监督者，监督者附带
  管理器 task cap 与自身 id 位转发给 `init`，`init` 将其存入既有管理器回执槽后
  仍按原路径派生客户端/端点凭据并发送 setup。
- **监督者最小权限**：只持回发凭据、只读服务映像段、启动管理器用的派生凭据与
  管理器 task cap；结构性根 Namespace 只需 `Derive|NsResolve` 供 `task_create`
  作为父项，不持绑定/挂载/销毁，也不持设备、Store、会话或服务授权。
- **任务表容量**：监督者先于管理器创建会多占一个 Task；`service-supervisor` 下
  显式 reclaim 请求提前复用 Dead 槽（监督者取 id 5），使管理器仍为 8、客户端 9、
  六个服务 10..15、tty 16、C 探针 17，既有服务顺序与异步会话槽位不变。
- **默认路径冻结**：`supervisor_index=None` 的 init 生成字节哈希、boot info 既有
  偏移、默认 `SYS_TASK_CREATE` 表满 `ENOSPC` 与默认服务行为均未改变。

## 限制

1. **仅启动接线**：监督者创建管理器后只做消息转发，不轮询死亡、不持销毁预算/
   时钟、不销毁旧组、不重启管理器；DG-5-4c/4d 与 7-G 仍未完成。
2. **段所有权未迁移**：Store 控制段与持久卷仍由管理器创建/持有（`store-restart`
   片为同段重建），尚未迁移到监督者（DG-5-4b-2）。
3. **最小 Namespace 例外**：内核 `task_create` 要求父 Namespace 具 `Derive`；
   监督者结构性根因此有 `Derive|NsResolve` 两条权限，但不具备其他 Namespace 权限。
4. **feature 专用**：监督者条目、boot info 凭据与 early reclaim 仅在
   `service-supervisor` 构建出现；默认镜像和 `store-restart` 语义不变。`test-supervisor`
   复用 V5 异步矩阵而不走默认严格服务 trace 校验（管理器 cap 句柄与存活任务数因
   监督者而不同）。
5. **错误路径最小**：监督者解析/创建/转发失败时进入空闲自旋，无串口诊断；仅验证
   成功启动与完整服务栈。
6. **单客户端/单轮**：仅一个管理器、一组服务与两轮逐字节一致启动；未覆盖重启中
   再次崩溃、管理器/监督者死亡、多客户端与断电。

## 阶段影响

DG-5-4b-1 的真实监督任务启动接线与 QEMU 启动证据落地，7-G 仍缺管理器重启、
受管组销毁接入监督者、监督者崩溃处理与段所有权迁移；DG-5 不关闭、7-G 不勾选。
