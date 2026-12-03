---
id: report-dg3-session-ofd
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-3-2：会话/OFD 按内核能力空间配额

## 结论与范围

落实 [DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md) 的会话/OFD 维度，按作者
2026-12-04 选定的**内核能力空间映射**：

- 内核 `SYS_TASK_INFO` 新增 selector 9，返回目标 Task 的 `task_domain`
  （有 Process 取 `cap_space`，线程共享；否则按 Task id）。它是配额归属，不是
  授权凭据。
- Store 在会话与代理注册时把客户端 owner 槽位绑定到该空间；`OpenFiles` 在保留
  表项与任何后端副作用**之前**按空间准入，共享 OFD 在同一空间只计一次。
- 全局句柄 8→12，每能力空间 8；内核控制路径 owner 0 不绑定空间、不受限。
- 未知空间（查询失败）归入 `u32::MAX` 同一受限组；会话注册路径查询失败则拒绝
  注册，不退回无限额。

本片为 host + QEMU 证据；没有 guest 内单空间耗尽探针。DG-3 仍不整体关闭
（设备计量与审计可信导出未做），不勾选 7-A/7-C。

## 基线与输入

- 代码基线：`f44d870`（DG-3-3）。
- 契约：[DG-3 配额维度与审计可用性](../specs/2026-12-03-dg3-quota-audit.md)。
- 决策：2026-12-04 作者选择“按内核能力空间映射”，而非按服务 owner 或扩容会话。
- 既有行为：F1 冻结探针 `stage5_fd` 要求单进程同时持有 8 个服务端句柄
  （`held == 8`），退出后 `open_handles == 0`。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/syscall.rs` | `SYS_TASK_INFO` selector 9 → `bootstrap::task_domain(target)`（与 1..=3/6 同一 target 解析） |
| `prima-runtime/src/task.rs` | `Runtime::task_space(TaskId)` |
| `prima-runtime/src/vfs/handles.rs` | `owner_space[32]`、`space_limit`、`set_owner_space`/`set_space_limit`；`space_mask`（同空间 owner 位并集）、`count_for_owners`（共享 OFD 只计一次）；`open_in` 先做空间准入 |
| `prima-user/src/service.rs` | 会话 ADD 与代理 ADD/PUBLISH 绑定 owner 空间；owner 槽位释放时清除；`space_limit = 8`；容量 12 |
| `prima-runtime/src/protocol.rs` | `SERVICE_FILE_HANDLES` 8→12（服务端 fd 3..14） |
| `libos/linux/c/prima_abi.h`、`stage5_fd.c` | 仅注释更新（句柄范围 3..14；F1 仍是单空间 8 句柄的冻结见证） |

### 归属与准入语义

- **绑定点**：会话注册取 `send_target_cookie(reply)` 对应的 Task；代理注册取
  app Task；fork 子会话在 PUBLISH 后取子 Task 的空间。owner 槽位释放
  （`owners[i] = None` / `release_external`）时同步清空绑定。
- **计数**：`space_mask(owner)` 汇集同一空间的 owner 位；`count_for_owners` 对
  表项集合去重，因此同一空间内 dup/fork 的多个 owner 位只算一个 OFD。
- **共享 OFD 双计**：fork 子空间继承父 OFD 的 owner 位，父子两个空间各计一次
  （与映射页按子根重复计入口径一致）。
- **准入顺序**：空间配额检查先于表项预留与 `fs::open_in` 的 create/truncate；
  失败返回 `TooManyOpen`，服务映射为直接路径 `EAGAIN`、代理路径 `EMFILE`。
- **控制路径**：owner 0 是管理器/遗留控制上下文，不绑定空间；其打开不受每空间
  上限，只受全局 12。

## 容量冲突与裁决

首版按“全局 8、每空间 4”实现，完整套件在 F1 失败：`stage5_fd` 单进程需要
同时持有 8 个句柄，第 5 个打开被拒使探针以状态 1 退出，`EVENT_STAGE5_CAPACITY`
第三参数由 0 变 1。F1 是冻结行为，不为新配额放宽断言。按以下约束重定：

1. 每空间上限必须 ≥8（F1 单空间同时持有 8）。
2. 全局必须 >8（单空间不能独占）。
3. 旧文件协议把 fd 编码在 4 位（`fd & 0xf`，最大 15），服务端 fd 从 3 起，
   故全局句柄最多 12（fd 3..14）。

最终取全局 12、每空间 8。F1 输出与事件逐字节保持不变。

## 新增 host 测试

`capability_space_open_limit_groups_owners_and_exempts_unbound_control`：

- 同空间两个 owner 合计上限为 2：owner 0 打开 2 个后，owner 1 第 3 个被拒。
- `fork_owner` 后同一空间计数仍为 2（共享 OFD 只计一次）。
- 另一空间可继续打开；未绑定 owner（space 0）不受每空间上限。
- 父 owner 关闭共享 OFD 后，只要子 owner 位仍在，名额不释放；最后 owner 关闭
  后才可再打开。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1291 passed / 0 failed / 1 ignored（kernel 611、runtime 66） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`（含 F1、F1 输出未变） | QEMU BIOS |
| `... test-linux-proxy` | PASS：`abi=2 boots=2 ... negatives=7` | QEMU |
| `... test-linux` | PASS：两轮全部 case 与 pinned/applets/probes/pthread/fork_exec/syscall_matrix | QEMU |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base f44d870` | PASS | 文档 |

## 失败历史与适配

1. **每空间 4 使 F1 失败**：首次完整套件 `F1 stage5 capacity trace mismatch`，
   探针状态 1。原因如上；改为全局 12、每空间 8 后完整 72 轮通过，未修改 F1
   断言或输出。
2. **`test-linux` 一次 30 s 超时**：代理矩阵与 Linux 差分连续运行后，首次
   `test-linux` 在 QEMU 30 s 截止被终止（host 参考已通过）。单独重跑两轮全部
   通过；判定为本机超时抖动，已登记，不以重跑覆盖门限。
3. **`SYS_TASK_INFO` selector 9 的授权**：与既有 selector 1..3/6 一样接受
   Task id 参数且不做能力检查，只返回资源域编号；它不授予任何对象访问权。
   若未来要求隐藏拓扑，需要另立带能力的查询。

## 限制

1. **无 guest 内单空间耗尽探针**：只有 host 负例与完整 QEMU 回归；完整套件
   每次会话注册都会调用 selector 9，覆盖了绑定路径，但未在 guest 内构造第 9 个
   打开被拒并观察另一进程进展。
2. **owner 0 豁免**：内核控制/管理器路径不受每空间上限；若管理器代表客户端
   批量打开，需要显式控制路径配额。
3. **全局 12 受旧协议限制**：fd 4 位编码决定了最大 15，服务端 fd 从 3 起；
   要扩大需改文件协议字段布局与所有适配层。
4. **共享 OFD 双计**：父子空间各计一次，父子同时持有期间空间计量总和可高于
   实际 OFD 表项数；这是按空间的保守计费。
5. **空间 id 可复用**：`task_domain` 是 Process `cap_space`（Task id 空间），
   旧空间释放后同号新进程共享同一 id；与 STAB-4 其它域配额同一口径，会话/OFD
   在槽位释放时清空绑定。
6. **单 owner 假设**：当前 Store 每个 Process 复用一个 owner 槽位，线程共享；
   若未来一个空间出现多个 owner，计数已按空间并集去重，但 fork 继承与发布
   时序仍需复核。

## 合并后继

2026-12-04 与 `codex/dg3-remaining-quotas` 合并：该分支把 `HandleId` 改为 owner
局部号并映射全局 OFD 槽，全局 8→9、每 owner 8，线 fd 仍 3..10；本片的内核能力
空间归属作为 owner 之上的聚合保留（每空间 8、selector 9 绑定）。因此本报告正文的
“全局 12、无局部句柄”是合并前基线证据；最终口径以
[DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md)、
[codex 后继报告](2026-12-04-dg3-remaining-quotas.md) 与
[合并说明](2026-12-04-codex-dg3-merge.md) 为准。

## 阶段/profile 影响

DG-3 的会话/OFD 维度落地：单内核能力空间不能独占全局打开表，共享 OFD 按空间
去重，fork 继承按父子空间计费。DG-3 仍不整体关闭：设备计量与审计可信导出未做；
不勾选 7-A/7-C，不改变 P2/P3 组织级复核状态。

## 后继关系

- guest 内单空间 OFD 耗尽/跨空间进展探针。
- 若需要更大全局容量，评估文件协议 fd 字段扩容（影响 C 适配层与管理器中继）。
- 设备计量随 DRV-1/3；审计独立公平配额与可信导出。
