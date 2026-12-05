---
id: design-dg7-mmio-authorization
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-05
---

# DG-7-1c：MMIO 窗口授权与受限映射

## 范围

[DG-7 设备契约](2026-12-04-dg7-device-contract.md) 的 MMIO 部分：设备 MMIO 窗口的
Capability、页对齐受限映射、撤销与生命周期义务。上位证据为
[DG-7-1b-2 真实枚举](../reports/2026-12-05-dg7-pci-qemu-enum.md) 与
[DG-7-1b-3 真实 BAR 登记](../reports/2026-12-05-dg7-pci-registry-qemu.md)。

本文件冻结实现语义，不实现驱动、不接入 IRQ/DMA/IOMMU、不分配 BAR、不勾选 7-F。

## 现状与缺口

- 设备表只有 `IoPortRange`，端口字段为 `u16`；`DeviceKind::MmioRegion` 已定义但未实现。
- 无 MMIO 映射路径；`vspace::map_4k` 的叶标志没有缓存属性位。
- 无“设备窗口绑定页表”的撤销/生命周期记录。

## 设备窗口能力

- 设备范围改为显式判别：
  `DeviceRange::{IoPort { base: u16, count: u16 }, Mmio { base: u64, len: u64 },
  Irq { line: u8, source: u32 }}`；`DeviceKind` 由范围推出。
- `SYS_DEV_MMIO_CREATE(base_phys, len)`（新号 94）：`len > 0` 且 `base_phys`、`len`
  均 4 KiB 对齐；铸 `{Derive, DevMMIOR, DevMMIOW, DevDestroy}` 根 Capability（MMIO
  使用独立读写位，不与 `DevIORead`/`DevIOWrite` 混用）。
  越界/未对齐返回 `EINVAL`，与 `dev_ioport_create` 相同的表现层失败映射。
- **窗口创建授权（1c-d）**：`dev_ioport_create`、`dev_mmio_create` 与
  `dev_irq_create` 除“调用者是活动 Task”外，还要求该 Task 的执行体来自不可变
  boot 服务映像段（`USER_SEGMENT_ID_FIRST`）。该判定由内核在 `task_create` 时按
  code Segment 来源设置：INIT 与平台任务预置，boot 映像派生的服务/端点/程序继承；
  fork/线程不继承，`exec` 显式清除。拒绝映射 `EACCES`。
  服务管理器本身是 boot 映像任务，继续铸窗口并把窗口 Capability 经
  `SERVICE_DEV_CAP_TAG` 分派给驱动；驱动不直接铸窗口。

## 受限映射

`SYS_DEV_MMIO_MAP(dev_cap, offset, va, len, write)`（新号 95）只映射到**调用者自己的**
vspace，不接收任务 Capability：

1. 设备须为 `Mmio` 且 `cap` 由调用者持有、未失效；`write` 需要 `DevMMIOW`，
   只读映射需要 `DevMMIOR`。
2. `offset`、`va`、`len` 均 4 KiB 对齐，`len > 0`，且 `offset + len ≤ 设备 len`；
   不满足即 `EINVAL`/`ERANGE`，不做任何页表写入。
3. `va` 与 `[va, va + len)` 必须位于用户地址窗口；与调用者现有逻辑映射或另一条
   MMIO 映射有任一字节重叠即 `EEXIST`。
4. 叶映射为 user、可写性按 `write`、**永不可执行**；带 `PCD`（不使用缓存）。
   中间层按既有 `map_4k` 规则补 U/S。
5. 失败原子：先统计并预取页表页，任一失败回滚新帧且不发布映射记录；全部页表写入
   成功后才追加记录。
6. 记录 `MmioMapping { task, device_id, va, pages }`，全局容量 16（arena，不放大
   `BootstrapState`）；容量不足 `ENOSPC`。

`SYS_DEV_MMIO_UNMAP(dev_cap, va)`（新号 96）：记录须属于调用者且设备 id 相符；
清除叶映射、`invlpg` 并按既有 TLB 协议使其他 CPU 失效，完成后移除记录。
无记录为幂等 no-op。

## 生命周期与撤销

> 现内核 errno 集没有 `EBUSY`；忙碌拒绝统一沿用既有 `Busy` 语义映射为 `EAGAIN`。
> 若之后引入 `EBUSY`，这三个分支应改为 `EBUSY` 并重测。

- `dev_destroy`：任一记录仍引用该设备时返回 `EAGAIN`，要求先解除映射；成功后设备表
  与审计路径同现状。
- Task 销毁：删除该 Task 的全部记录；页表随根拆除，无逐页额外动作。
- `exec` 替换根：存在记录时返回 `EAGAIN`（先解除映射）；不隐式复制窗口。
- `fork`：存在记录时返回 `EAGAIN`；不把设备窗口复制给子进程，也不登记子进程记录。
- 映射记录是撤销与“销毁前解除”义务的唯一依据；不依赖页表反查。

## 注入与验收矩阵

| 注入 | 层 | 观察 | 切片 |
|---|---|---|---|
| `offset+len` 超出设备窗口 / 未对齐 | host | `EINVAL`，无页表写入、无记录 | 1c-b |
| 只读映射写入 | QEMU | 写保护 `#PF` | 1c-b |
| 映射窗口外访问 | QEMU | 未映射 `#PF` | 1c-b |
| 与已有映射重叠 | host | `EEXIST` | 1c-b |
| 映射仍存活时 `dev_destroy` | host | `EAGAIN`，设备仍在 | 1c-b |
| 映射仍存活时 `fork`/`exec` | host | `EAGAIN` | 1c-b |
| Task 销毁后设备可销毁 | host | 记录清除、`dev_destroy` 成功 | 1c-b |
| 设备 MMIO 乱序/非法访问 | QEMU | 由驱动协议与页表权限决定；内核不做逐访问拦截 | 1c-c |
| 非 boot 映像任务铸 I/O/MMIO/IRQ 窗口 | host | `EACCES`，无设备/能力/审计变化 | 1c-d |
| boot 映像服务经管理器分派窗口 | QEMU | `test-pci` 探针仍铸窗口并映射 | 1c-d |

## 实现切片

| 切片 | 交付 | 依赖 |
|---|---|---|
| 1c-a 设备范围判别与 MMIO 能力 | `DeviceRange` 重构、`SYS_DEV_MMIO_CREATE`、host 测试 | 本契约 |
| 1c-b 受限映射与撤销 | `SYS_DEV_MMIO_MAP/UNMAP`、PCD 叶、记录 arena、fork/exec/destroy 义务、host + QEMU | 1c-a |
| 1c-c 驱动见证 | BETA 探针经窗口映射以 4 字节自然宽度读 `virtio-rng` common `device_feature`、只读/越界反例 | 1c-b |
| 1c-d 窗口创建授权 | 以执行体来源（boot 服务映像段）限定窗口铸造；fork/线程/exec 不继承；host + QEMU | 1c-a |

## 非目标与未决

- 无 IOMMU/DMA/MSI、无共享窗口、无 PAT 变体、无缓存策略选择。
- 驱动可见的寄存器宽度/顺序仍是协议义务；页表只保证窗口边界。
- 授权以**执行体来源**判定，尚未引入独立的 DeviceAuthority Capability 对象；
  按服务粒度收回/转移授权根与窗口所有权登记仍留给 DG-7-2/后续切片。
