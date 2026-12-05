---
id: design-drv3-matrix-contract
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-05
---

# DRV-3c/d：virtio-blk 故障矩阵、IRQ 有界唤醒与多请求归属契约

## 范围

[DG-7-0 设备契约](2026-12-04-dg7-device-contract.md) 的「重置、错误与恢复」以及
[IRQ/DMA 契约](2026-12-05-dg7-irq-dma-contract.md) 的「超时进入明确故障状态」在
[DRV-0 冻结平台](2026-12-04-drv0-platform.md) `virtio-blk` 上的具体化，服务
[用户态驱动计划](../plans/2026-12-01-user-drivers-roadmap.md) 的 DRV-3 验收项：
只读拒绝、写失败/越界、请求超时与设备重置；波次 2（DRV-3d）追加 PCI INTx 观测与物理有界唤醒、
队列深度 >1 的多在途请求归属及最小块服务形状。实现限定在独立 `test-blk` 探针内；
不实现中断完成专用向量处理、MSI/MSI-X、多队列或 RedoxFS 接入。

## 只读策略

- 设备 offered features 低 32 位的 `VIRTIO_BLK_F_RO`（bit 5）为只读判据，在协商后
  经 `device_feature_select = 0` / `device_feature` 读取。
- RO 设备上驱动**在提交前**拒绝 `VIRTIO_BLK_T_OUT` 与 `VIRTIO_BLK_T_FLUSH`；不向
  设备发送写类请求，不触碰请求状态字节（保持 `0xFF`），不静默重试。
- 读请求不受影响；容量越界读仍提交给设备并以非 0 状态拒绝。
- 准入判定必须发生在**真实写/flush 提交路径**：对每条写类请求用设备 offered
  features 调用守卫，仅在其拒绝时不提交并置 `rej`。不接受用合成 RO 位单独计算
  的「正控制」——那不能证明守卫接入了真实路径。
- 探针以 `BLK|ro=<0/1>;rej=<0/1>` 给出设备是否声明 RO 与本次运行是否发生真实
  驱动侧拒绝。可写盘 `rej=0`；真实 RO 拒绝必须由 `read-only=on` 的独立 QEMU 调用
  或 host 单测共同提供（见报告）。

## 写故障注入

- 在可写盘上向容量边界之外的扇区提交 `T_OUT`：设备必须以非 0 状态（QEMU 为
  `IOERR = 1`）拒绝，且请求本身正常完成，不得悬挂或被驱动静默重试。
- 越界写的 `used.len` 不作约束（与既有越界读一致）；`BLK|wfault=1;fst=<状态>`
  记录结果。
- 驱动侧只读拒绝（无请求提交、状态字节不变）与设备侧写拒绝（请求完成、状态
  非 0）在见证上可区分。

## 有界超时

- 每条请求使用显式轮询预算；一次无完成的轮询扣减预算，耗尽后进入终态
  `Timeout`，不再轮询、不再重试。
- 正常请求预算 2,000,000 次；超时注入请求预算 100,000 次，且在提交后**不通知**
  设备，使「不会产生完成」成为确定性前提，而不是依赖时序竞态。
- 超时是终态；迟到的完成不得使请求复活。

## 复位与旧请求

- 复位顺序：`device_status = 0` → `VirtQueue::reset`（清空在途、清零 avail/used
  idx、代次递增）→ 重新协商 `VIRTIO_F_VERSION_1` → `reprogram` → `DRIVER_OK`。
  **任何** `queue.reset`（包括注入旧完成后的清理）都必须先停设备；不得在
  `DRIVER_OK` 状态下复位队列。
- 在途请求随复位进入终态 `Reset`；旧代次完成（id 在范围内但槽已不在途）必须
  由 `poll` 以 `InvalidResponse` 拒绝，且不推进消费计数。
- 清空注入的 used 状态后，新代次的新请求必须完成并能读回已知模式；旧请求不复活。
- 见证 `BLK|reset=<0/1>;rvie=<0/1>;reok=<0/1>` 分别为复位成功、旧完成被拒、
  新代次恢复。

## IRQ 观测与有界唤醒

- 中断线取自 PCI 配置 0x3c 的低字节（BIOS 分配的 INTx）；仅对 1..=15 且非 2 的线
  尝试 `dev_irq_create` + `dev_irq_subscribe` + `dev_irq_unmask`。
- 在解除掩码前读一次 virtio ISR 字节，清除此前轮询完成留下的电平，使本次投递可
  归因于本请求。
- 等待使用已校准的物理时钟 `wait_physical_deadline`，每次最多 10 ms，总预算
  `IRQ_WAIT_TICKS = 50`（约 500 ms）；平台不提供物理时钟时退回有界轮询。**不得**
  使用无期限的 `receive`/`EXC_WAIT`。
- 完成仍由 used 环消费；IRQ 到达不是完成的前提。`del` 记录窗口内硬件投递次数，
  `irq` 记录对象/订阅是否建立，`iok` 记录请求是否完成。驱动不因 IRQ 缺失静默重试。
- 内核在每次投递后屏蔽该线；探针不重复解除掩码，避免电平中断风暴。拆除顺序：
  屏蔽 → 销毁 IRQ 设备 → 丢弃 Capability。
- 订阅可能向任务邮箱排入一条内核异常消息；探针不读取它，交由调用方服务循环忽略。

## 多请求队列与完成归属

- 支持同一队列上至少两个在途请求：各请求使用独立的头/数据/状态缓冲，先全部提交
  再统一通知一次。
- 最小块服务形状 `BlockService` 以 `(token, generation, head, op)` 登记归属；完成
  按头描述符与队列代次匹配，**完成顺序由设备决定**，不假设提交序。
- 旧代次完成、未知头与重复完成被拒绝且不改变归属；复位丢弃全部在途归属；设备
  非 0 状态作为完成状态返回，由调用者分类为设备错误。
- 该形状只覆盖请求归属、完成与错误分类，不含 RedoxFS、持久化、缓存、重试或多队列。

## 见证与冻结

- 新线追加在既有 `BLK|bound=` 与 `BLK|done=` 之间；既有 `probe/id/bar/queue/cap/
  read/write/flush/reread/bound/done` 行在标准可写盘调用中逐字节不变。
- 波次 2 追加稳定行 `BLK|multi=<0/1>;req=<完成数>` 与
  `BLK|irq=<0/1>;iok=<0/1>`。完成顺序、INTx 线与投递/tick 计数是环境/时序动态量，
  只写入不以 `BLK|` 开头的诊断行 `BLKDIAG|...`，不参与两轮逐字节比较。
- 稳定行只允许确定性字段；若把动态量放进 `BLK|` 行，逐字节比较会在跨环境时
  不稳定，必须拆分。
- `BLK|done=1` 在可写盘要求写/flush/读回与越界写故障全部成立；在只读盘要求
  驱动侧拒绝且从未走设备写路径；两者都要求多请求归属成立与该次读完成。
- host 单测覆盖纯状态机的完成、超时、复位作废与只读守卫；QEMU 证据单独记录。

## 未决与非目标

- 不实现块服务、RedoxFS、IRQ/中断完成、多队列、MSI 或 IOMMU。
- 复位测试中的「在途请求」是已发布但未通知的驱动侧在途请求，不是真实设备在
  复位竞争窗口中的完成；真实竞争与驱动崩溃重绑仍属 DG-7-4/DRV-8。
- 本契约不勾选 7-F，不关闭 DRV-3 或 DG-7。
