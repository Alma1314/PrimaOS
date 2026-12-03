---
id: design-stab4-segment-frames
kind: specification
authority: scoped-implementation-contract
status: implementation-contract
lifecycle: current
updated: 2026-12-03
---

# 按能力空间的 Segment 物理帧配额

## 范围

DG-3 的内存维度**共享物理帧**片：冻结用户可见 Segment 的物理帧的**单位、归属、
准入与对账**。本片只覆盖活跃 `SegmentObject` 持有的真实帧；地址空间页由
[映射页契约](2026-12-03-stab4-mapped-pages.md)计量，两者互补而不互相折抵。

Task/Capability 准入见[空间配额契约](2026-12-03-stab4-space-quota.md)，IPC 队列见
[队列配额契约](2026-12-03-stab4-ipc-queue-quota.md)。审计域预算、全局保留、磁盘/
I-O/网络计量不在本契约内。

## 单位与归属

- **单位**：一个活跃 Segment 的**一帧物理内存**。一个 Segment 的 `frame_count()`
  即其占用单位数。
- **域**：`SegmentObject.owner_space`，在**创建时快照**，取创建者的 `task_domain`
  （有 Process 时取 `cap_space`；无 Process 的用户 Task 取创建者域）。之后创建者
  销毁或换域，不改变物理帧归属；帧随 Segment 销毁归还。
- **共享**：同一 Segment 被映射进多个 Task 或经能力转发共享时，**只计一次**物理
  内存——所有者是持有帧的 Segment 对象。接收方映射带来的地址空间压力另由映射页
  配额计量，这是两种维度的分工。
- **内核段**：平台段、boot 服务映像与 exec 私有段的创建者是 `KERNEL_ACTOR`，
  归属内核域 0，**不占**任何用户域额度；用户域 id 均 ≥ 1。

## 限额

`MAX_SEGMENT_FRAMES_PER_SPACE = 1536`，与映射页上限一致。

取值依据：

- **下限**：既有 W7 `stage5_exec` 探针的冻结用法是同一 fork 族在一个域内先建
  526 页大映像（4 段），再建 6 个 149 页压力段（894 页）以在**全局**配额处强制
  部分分配；合计 1420 页。域上限必须高于 1420，否则域限会提前拒绝，把探针预期的
  全局 `ENOSPC` 变成 `ENOENT`——即改变已冻结的失败语义。
- **上限**：全局可用物理帧约 29695，单域 1536 页（约 5%）远小于全局，单域无法
  独占全部共享内存；全局 `MAX_SEGMENT_OBJECTS = 64`、单段 `MAX_SEGMENT_FRAMES =
  149` 与外部向量预算仍是独立界限。
- 调整须重跑同一套件并在报告中登记；不得仅为收紧数值而改写冻结探针。

## 准入

在**取任何帧之前**检查创建者域的余额：

- `memseg_create` 经 `create_segment_object`：创建者域现有帧 + `page_count` 超过
  限额即拒绝，返回既有 `MemsegError::CapacityExceeded`。
- 用户 `task_create`、平台 bring-up、boot 服务映像与 exec 私有段同理经过该内核，
  但后三者创建者为 `KERNEL_ACTOR`，归内核域并**豁免**每域上限。
- 检查位于 `open_segment` 与帧分配之前，失败不写入帧注册表、不改段表；既有全局
  容量与帧上限检查保持不变。

本片**不区分**「本域耗尽」与「全局帧耗尽」的错误码，两者都是 `CapacityExceeded`。

## 对账

本片**不维护独立计数器**：域占用由段表现算——遍历 `0..segment_count` 的活跃
Segment，按 `owner_space` 求和 `frame_count()`。`memseg_destroy`、平台段回收与
exec 段替换把对象标为不活跃后，该域计数立即下降，无需额外对账步骤，也不会与
实际帧归属漂移。

## 非目标

- 不做跨域转移、借用、预留或额度继承。
- 不限制 Segment **对象数**（全局 `MAX_SEGMENT_OBJECTS` 不变）；不重计页表帧、
  内核栈或 COW 私有页（它们各自有既有限额，后续切片另行计量）。
- 不给 exec 私有段与 boot 服务映像计入用户域——它们由内核创建并受全局上限约束。
- 不覆盖审计事件、IPC 队列、磁盘/I-O/网络带宽。
- 不签署 7-C；不改变默认 profile 或 `-smp 1` 事件。
