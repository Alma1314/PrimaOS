---
id: design-stab4-space-quota
kind: specification
authority: scoped-implementation-contract
status: implementation-contract
lifecycle: current
updated: 2026-12-03
---

# 按能力空间的 Task 与 Capability 准入

## 范围

DG-3 的首个实现切片。冻结用户可见资源中 Task 与 Capability 两项的
**单位、归属、准入与对账**，并给出单域耗尽不拖垮另一域的可复核路径。
内存页帧、IPC 队列、审计域预算与全局保留、磁盘/I/O/网络计量不在本契约内。

## 单位与归属

- **域**：`Process.cap_space`。线程与 fork 子沿用父的 `cap_space`；尚无
  `Process` 的用户创建 Task 记到创建者所在域。内核路径（`creator =
  KERNEL_ACTOR`）创建的 Task 不计入用户域，沿用全局 `MAX_TASKS` 界限。
- **Task 计数**：域内 `is_live` 的 Task 数，含 leader、线程与共享
  `cap_space` 的 fork 子。
- **Capability 计数**：位置为 `HeldByTask`/`HeldByKernel` 且其持有者
  `space_of(holder)` 等于该域的活动位置数。消息与 Namespace 容器、内核
  actor 的持有项本切片不计入用户域，留待容器归属切片。

## 限额

| 维度 | 限额 | 常量 |
|---|---|---|
| Task / 域 | 8 | `MAX_TASKS_PER_SPACE` |
| Capability / 域 | 64 | `MAX_CAPABILITIES_PER_SPACE` |

限额高于现有启动与默认程序观测需求，完整 BIOS 套件作为“不放宽既有回归”
的机器见证；数值调整须重跑同一套件并在报告中登记。

## 准入

在**任何状态或硬件资源修改之前**检查域余额：

- 线程创建（`thread_create`）检查调用者所在域的 Task 余额。
- `fork` 的准入检查同时覆盖新 Task 与继承 Capability 的域余额。
- 用户 `task_create` 检查调用者域的 Task 余额；其 manager Capability
  按调用者域检查。
- `derive_capability*`、`mint_root_capability*`、`ns_resolve` 派生检查
  目标持有者域的 Capability 余额。

余额不足返回既有 `CapacityExceeded`。全局表容量仍独立检查；本切片不区分
“域耗尽”与“全局耗尽”的错误码，差异化留待 ABI 决策。

## 对账

本切片不维护独立计数器，计数由 Task 表、Process 表与位置表现算：

- 线程/fork 子退出或销毁后，域 Task 数立即下降；
- Capability drop/revoke/容器释放后，域 Capability 数立即下降；
- 释放后同一域恢复准入。

## 非目标

- 不覆盖页帧、VMA、IPC 队列、审计事件、磁盘/I-O/网络带宽。
- 不实现跨域转移、借用、预留或全局保留额度。
- 不实现审计导出、域预算或真正全局故障的区分策略。
- 不签署 7-C；不改变默认 profile 或 `-smp 1` 事件。
