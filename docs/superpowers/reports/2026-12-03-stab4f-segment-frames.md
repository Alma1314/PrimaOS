---
id: report-stab4f-segment-frames
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-4f：按能力空间的共享 Segment 物理帧配额

## 结论与范围

DG-3 的内存维度**共享物理帧**片：把用户可见 Segment 的真实帧纳入按域准入。

- 归属取 `SegmentObject.owner_space`，在**创建时快照**为创建者的 `task_domain`。
  创建者之后销毁或换域不改变已分配帧的归属；帧随 Segment 销毁归还。
- 新增 `MAX_SEGMENT_FRAMES_PER_SPACE = 1536`（与映射页上限一致）；准入在
  `create_segment_object` 的**取帧之前**（`open_segment` 与帧分配前），失败返回
  既有 `MemsegError::CapacityExceeded`。
- 内核创建路径（平台段、boot 服务映像、exec 私有段）归内核域 `KERNEL_ACTOR`，
  豁免每域上限；全局 `MAX_SEGMENT_OBJECTS` / `MAX_SEGMENT_FRAMES` 不变。
- 计数由段表**现算**（`space_segment_frames`），不维护独立计数器；销毁后立即下降。

契约见[按能力空间的 Segment 物理帧配额](../specs/2026-12-03-stab4-segment-frames.md)。

## 基线与输入

- 代码基线：`552f6db`（STAB-4e）。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-4）、
  [DG-3 配额与审计可用性](../plans/2026-12-01-design-gap-closure.md)。
- 前序：[STAB-4d 映射页配额](2026-12-03-stab4d-mapped-pages.md)、
  [STAB-4e IPC 队列配额](2026-12-03-stab4e-ipc-queue-quota.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `MAX_SEGMENT_FRAMES_PER_SPACE`；`SegmentObject::owner_space` 创建时快照；`space_segment_frames`/`segment_frame_headroom`；`create_segment_object` 取帧前按域准入 |
| 段对象构造点 | 内核创建路径与既有测试字面量补 `owner_space`（内核域或既有测试域），保持原行为 |
| 新增 host 反例 | 以 149 帧段填满 1536；同域 `create_segment_object` 返回 `CapacityExceeded`、另一域通过、内核域豁免；销毁一个段后同域恢复相应额度 |

## 失败历史（保留）

- 首版取 `MAX_SEGMENT_FRAMES_PER_SPACE = 256`，完整 72 轮在 **W7 run 1/2** 失败：
  `stage5 capacity trace mismatch: [Record { id: 7, args: [17, 90, 1, 1, 1] }]`，
  即 `stage5_exec` 以退出码 121 终止。根因是 `large_child` 在**同一 fork 域**内
  建 526 页大映像后又建 6 个 149 页压力段（共 1420 页）以触发全局帧耗尽；256 的
  域限在第三/四个大段处提前拒绝，把预期的全局 `ENOSPC` 变成 `ENOENT`。改为
  1536（与映射页上限一致，高于 1420）后 W7 两轮通过。冻结探针未改写。

## 反例敏感性

临时移除 `create_segment_object` 中的 `segment_frame_headroom` 准入后重跑，新反例
在“同域创建被拒绝”断言处失败（实际下降到 `Err(NoMemory)`）；恢复后通过。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1276 passed / 0 failed / 1 ignored（kernel 599，含新反例） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-process W7` | PASS：W7 两轮（首版 256 下失败，见失败历史） | QEMU BIOS |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`；退出码 0 | QEMU BIOS |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux` | PASS：P1/P2/M4/M4-fork/M3 双轮，pinned/applets/probes 全匹配 | QEMU BIOS + Linux 差分 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux-proxy` | PASS：`abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7` | QEMU BIOS + 差分 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |

## 限制

- 本片只覆盖活跃 Segment 的真实帧；页表帧、内核栈、COW 私有页与 DMA 映射仍由
  各自既有限额约束，不在本契约。
- 不区分「本域耗尽」与「全局帧耗尽」的错误码；两者都是 `CapacityExceeded`。
- 未实现跨域转移/借用；共享段的接收方映射只由 STAB-4d 的地址空间口径计量。
- 不签署 7-C；不改变默认 profile 或 `-smp 1` 事件。

## 阶段/profile 影响

DG-3 内存维度新增共享物理帧口径；不勾选 7-C、不改变 P3/P4 组织级复核状态或
阶段 7 九轨。

## 后继关系

- 下一候选：审计域预算（需先冻结“不丢必要审计”与导出裁决）或句柄/OFD 维度。
- 上位计划：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)。
