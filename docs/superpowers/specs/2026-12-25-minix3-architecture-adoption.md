---
id: design-minix3-architecture-adoption
kind: specification
authority: architecture-adoption-proposal
status: proposal
lifecycle: current
updated: 2026-12-25
---

# MINIX 3 借鉴提案：用户态驱动监督与故障恢复

## 范围与效力

依据[系统对照研究](../../architecture/os-references.md)选取[MINIX 3 重启服务案例](https://www.minix3.org/docs/Implementing.MINIX.On.The.Single.Chip.Cloud.Computer.pdf#page=23)作为参考。以 PrimaOS [原语规范](../../authority/cosir-primitives.md)和[阶段范围](../../authority/implementation-stages.md)为准。[综合路线图](../plans/2026-12-21-post-stage7-roadmap.md)已列入评估，尚未执行试验，不引入上游代码或修改 ABI、原语和退出条件。

## P1 用户态驱动恢复与服务监督（阶段 7-F、7-G 与 8）

使用独立 Virtio 测试盘和单个带身份的写请求，跟踪监督者、块驱动和客户端。记录故障发现、旧实例隔离、设备静默、新实例获权、队列重建和客户端恢复。按 Singularity 的协议检查思路列出提交、取消、完成和迟到回复的允许顺序。

### P1 对照研究：Singularity

为提交、取消和完成定义带类型的 IPC 消息及状态转换表。用错误载荷类型检验编译期约束，再用类型正确但次序非法的重复完成检验运行时拒绝路径。分别记录两类检查对通信协议契约的覆盖。

## 故障注入与停止条件

|注入位置|通过条件|
|---|---|
|提交前驱动退出|旧实例不能再次提交，未提交请求按既有协议重试或明确失败|
|设备仍可能访问缓冲时超时|隔离旧实例，未确认 DMA 停止前不得复用缓冲或让新实例接管同一队列|
|写入已提交、回复尚未送达|根据提交记录核对结果，不能凭超时盲目重放。结果无法判定时停止透明恢复并报告未决请求|
|重启后收到旧回复|拒绝旧身份或旧代次，不能完成新请求或重复释放资源|

宿主模型检查每条状态转换。QEMU 核对提交次数、设备完成记录、文件内容与客户端观察，单看最终字节无法识别重复写。阶段 8 再验证监督失败后进入救援路径。服务重启、应用透明继续和物理断电恢复分别取证。

## 重审与证据

先复核[前序报告](../reports/2026-12-18-stage7-g-exit-readiness.md)的配置与限制。若操作语义、观察字段或故障模型变化，重新核对映射。按[证据规则](../../architecture/evidence.md)记录候选提交、输入、正反例和遗漏项。观察不足时保留最小复现并标为待验证。
