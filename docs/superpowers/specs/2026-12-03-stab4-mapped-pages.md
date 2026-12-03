---
id: design-stab4-mapped-pages
kind: specification
authority: scoped-implementation-contract
status: implementation-contract
lifecycle: current
updated: 2026-12-03
---

# 按能力空间的映射页准入

## 范围

DG-3 的内存维度首片：冻结用户可见地址空间页的**单位、归属、准入与对账**。
只覆盖 `TaskVspace` 逻辑映射条目；物理帧共享/COW 计费、页表帧与 DMA 映射
不在本契约内。

## 单位与归属

- **单位**：一个 Task 在其根中的一页映射（`TaskVspace` 条目）。
- **域**：`task_domain(task)`——有 Process 时取 `cap_space`；没有 Process 的
  用户创建 Task 记到创建者域；内核创建 Task 以自身 id 成域。
- **共享**：fork/COW 把映射复制到子根时，按子根再次计入同一域；共享物理帧
  不在本片折抵。这是地址空间/页表压力的配额，不是物理帧账本。

## 限额

`MAX_MAPPED_PAGES_PER_SPACE = 1536`。取值允许一个 526 页的静态 Linux 映像
与其 fork 子同域共存，并保留余量；全局 `MAX_VSPACE_ENTRIES = 2048` 仍是
独立上限。

## 准入

在改叶、分配页表帧或创建 Task 记录之前检查：

- `memseg_map`：目标域现有条目 + `page_count` 不超限；
- `check_exec`/exec：域条目减去调用者将被替换的旧条目，再加新页数不超限；
- `fork`：域条目 + 将被复制的父映射数不超限；
- 用户 `task_create`：创建者域条目 + 代码页数不超限。

超限返回既有 `CapacityExceeded`；域耗尽与全局表满暂不区分错误码。

## 对账

计数由 `TaskVspace` 现算。`memseg_unmap`、exec 替换、Task 销毁与根拆除删除
条目后，域计数立即下降；测试覆盖解除一页后 `check_exec` 恢复准入。

## 非目标

- 不建立物理帧所有权/共享费用；COW 共享帧按每根映射重复计。
- 不覆盖页表帧、IPC 队列、审计事件、磁盘/I-O/网络。
- 不实现跨域转移、全局保留或局部/全局耗尽错误区分。
- 不签署 7-C；不改变默认 profile 或 `-smp 1` 事件。
