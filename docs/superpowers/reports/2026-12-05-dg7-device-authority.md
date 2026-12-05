---
id: report-dg7-device-authority
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-1c-d：设备窗口创建授权

## 结论与范围

按 [DG-7-1c 契约](../specs/2026-12-05-dg7-mmio-authorization.md) 收口窗口铸造：
`dev_ioport_create`、`dev_mmio_create`、`dev_irq_create` 除活动 Task 外，还要求
调用者的执行体来自**不可变 boot 服务映像段**（`USER_SEGMENT_ID_FIRST`）。
INIT 与平台任务在建表时预置；`task_create` 以 code Segment 是否该映像段判定；
fork/线程创建的新记录默认无权限；`exec` 显式清除。拒绝映射 `EACCES`。

服务管理器本身就是该 boot 映像任务，继续按既有 `SERVICE_DEV_CAP_TAG` 把窗口
Capability 分派给驱动；驱动不直接铸窗口。任意 ring3 运行期任务不再能凭数值铸
任意物理 I/O/MMIO/IRQ 窗口。

本切片不引入新 Capability 对象或审计事件，故既有启动事件/回执逐字节保持不变。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `TaskRecord.device_authority`；`device_authority(caller)` 守卫；三个 `dev_*_create` 拒绝 `NotAuthorized`；`task_create` 按 `code_seg_id == USER_SEGMENT_ID_FIRST` 授权；INIT 预置、平台任务 2 预置；`commit_exec` 清除 |
| `kernel/src/syscall.rs` | `DeviceError::NotAuthorized` → `EACCES` |
| host 测试 | `device_window_creation_requires_boot_image_authority` |

### 语义

- **授权来源**：boot 服务映像段由内核在 bring-up 时创建（SPEC-109 单一映像段），
  用户无法写入或替换；服务、端点、stage5 程序的代码均是该段的子区间。
- **不继承**：fork 与线程创建走 `create_task_record`（默认无权限）；`exec` 的映像
  来自调用者提供的段，提交时清除权限。管理器可以继续用既有窗口 Capability 让
  线程/驱动使用已铸窗口，但不能从线程或 exec 后重新铸窗。
- **失败原子**：权限检查先于设备表/能力/审计修改，拒绝不留下任何对象或事件。
- **管理器分派**：管理器（boot 映像任务）仍可铸窗口并转移给服务；驱动侧的最小
  权限模型不变。

## QEMU 与 host 见证

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，PCI 行一致；BETA 探针仍铸窗口、映射并读寄存器 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0；stage1 boot slice 通过 | QEMU（默认镜像） |
| `cargo test --workspace` | PASS：1371 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |

默认套件的事件断言全部逐字节通过，说明本切片未改变既有启动事件/回执。

## 限制

1. 授权以**执行体来源**判定，不是独立的 DeviceAuthority Capability；不能按服务
   粒度单独收回或转移铸造权。
2. boot 映像内所有服务/程序共享同一信任级；用户任务若获得该映像段 Capability，
   仍可能创建带权限的任务。设备所有权（同一设备单驱动）未实现。
3. 服务的非 leader 线程不继承铸造权（只可使用既有窗口）；当前树内无此路径。
4. 仍无 IRQ/DMA/IOMMU 归属与回收矩阵；DG-7-2 未开始。

## 阶段/profile 影响

DG-7-1c 的映射、寄存器见证与窗口铸造授权均已落地；DG-7 的 IRQ/DMA/队列/
重置与恢复矩阵仍缺，DG-7 不关闭、7-F 不勾选。后继：DG-7-2 IRQ 归属与 DMA
静默/回收，或按服务粒度引入显式授权根与窗口所有权登记。
