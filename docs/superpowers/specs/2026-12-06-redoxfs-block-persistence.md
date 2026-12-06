---
id: design-redoxfs-block-persistence
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-07
---

# FS-R3 / DRV-4：RedoxFS 用户态块服务与持久化

## 范围与决定

作者于 2026-12-06 要求先写文档并完成真实盘闭环。承接
[默认替换](../reports/2026-12-06-redoxfs-default-replacement.md)、
[迁移](2026-12-01-redoxfs-migration.md)、[文件对象](2026-12-03-dg4-file-objects.md)、
[设备契约](2026-12-04-dg7-device-contract.md)、
[DRV-3](2026-12-05-drv3-matrix-contract.md) 与
[DRV-0 平台](2026-12-04-drv0-platform.md)。

真实盘配置 `disk-store` 复用独立 BETA Task 作为块服务，Store 继续运行共同的
RedoxFS 路径/OFD 实现。管理器分派双方 TaskSend 与两页共享 Segment 的映射能力（含当前 memseg_map 所需的 Derive）；只有块服务
持有 PCI/MMIO/DMA。默认无设备 RAM 配置保留，真实盘配置挂载失败不得回退到种子或 mkfs。
这不是新增 OS personality、syscall 或阶段签署。

## 成功与失败契约

- 单队列、单客户端、单在途；每次传输一个 4096 B 文件系统块，对应八个 512 B 扇区。
  容量以设备扇区数乘 512，算术溢出、未对齐和跨容量请求在提交前拒绝。
- 两页缓冲的数据页与控制页分开；请求绑定认证 Task cookie、递增序号和固定映射。
  操作是 read/write/flush/size，完成发布先写结果再 release 发布序号，读取方 acquire。
  未知操作、伪造发送者、重复序号不执行设备 I/O。
- Store 有界等待共享完成，不消费其普通服务消息；设备完成有界轮询。超时/非法完成
  锁止通道/设备，不重发、不复用在途缓冲；设备静默确认之前不回收 DMA。
- 设备必须提供 VERSION_1、FLUSH；只读设备明确拒绝写。发布 DRIVER_OK 前协商所需特征。
- RedoxFS 本地补丁为 Disk 增加 sync 屏障：事务数据/树/分配器写完 → sync →
  写新提交头 → sync → 发布内存头并返回成功。RAM 的 sync 是显式空操作；真实块
  适配映射到 T_FLUSH，宿主文件适配映射到 sync_data。
- 写/短传输/flush/提交头错误不能返回成功，OFD 不前移；实例锁止，必须丢弃并以新
  epoch 重开。失败可能已有副作用，结果为不确定，调用方不得自动重放。
- 同步 API 保证当前实例先前成功操作的数据与元数据经过设备屏障；不发布新的
  Linux/Windows fsync 兼容范围。每个成功变更已同步提交，不另建延迟写缓存。
- 未知格式、坏头或 I/O 错误明确失败；不修复恶意盘、不回退旧格式、不自动格式化。

## 块通道 v1 布局

所有多字节字段为 little-endian；这是用户态服务协议，不是新增机器 syscall。

| 消息高 16 位 | 来源→目标 | 低 32 位 | Capability 槽 |
|---|---|---|---|
| 0xBD10 CONNECT | 管理器→BETA | Store TaskId | cap0：两页 Segment 根；cap1：Store TaskSend |
| 0xBD11 ATTACH | 管理器→Store | BETA TaskId | cap0：BETA TaskSend；cap1：Segment 的 Derive/RW 副本 |
| 0xBD12 REQUEST | Store→BETA | 从 1 开始的 u32 请求序号 | 无；绑定连接时的内核 cookie |

缓冲第一页面为 4096 B 数据，第二页起的控制字段：0 请求序号 u32、4 操作 u32、
8 FS 块号 u64、16 完成序号 u32、20 状态 u32（0 成功/1 错误）、24 设备容量字节 u64。
操作编号 READ=1、WRITE=2、FLUSH=3、SIZE=4；后两项块号必须为零。中间消息保留位
与控制页余部不承载授权。序号耗尽不回绕；新连接必须重新分派通道，旧完成不得复用。
设备在途完成有 2,000,000 次轮询预算；客户共享完成最多 100,000 次定向交接检查，
不消费 Store 邮箱。这里限定轮询/调度次数，不作为墙钟实时保证。

Store 取回健康 Disk 可按原通道继续并换文件系统 epoch；设备/通道锁止后，单纯换 epoch
不能清除故障，本片只验证整机重启重建通道，不提供故障服务的原地重绑。当前设备完成
采用有界轮询，不宣称 MSI-X/IRQ 完成或多队列。

## 实现与验证

复用 prima-runtime 的 VirtQueue 和设备能力；平台设备访问留在用户态，kernel 零 unsafe。
原始盘与日志仅放 target/ 或 /tmp/；数据盘不与 BIOS 启动盘共用。

| 输入 | 观察与判决 |
|---|---|
| 带易失写缓存的 host Disk | 数据/头双屏障；任一写/屏障失败不假成功，失败实例不重试 |
| 数据落盘前、数据屏障后、头写入后、头屏障后崩溃 | 丢弃易失缓存后重开，旧或完整新状态，无半发布数据；旧 epoch 拒绝 |
| 真实 virtio 数据盘 | Store 经独立块服务创建并写入跨块文件；flush 完成后结束 QEMU |
| 同一数据盘下一次全新 QEMU | 不重播种子，逐字节核对文件、rename 与元数据 |
| 非法盘、只读盘、故障 | 明确失败；坏盘字节不被格式化，错误不被成功见证掩盖 |

QEMU cache=none、TCG、无 IOMMU 的证据不外推为实机断电、电源保护或 DMA 隔离。
host 故障模型与 QEMU 跨启动分别登记，不互相替代；DG-5 的受管进程透明重启不是本片出口。

## 契约修订与限制

本片修订 DG-4 操作表对介质错误的失败原子性口径：参数、权限和容量预检拒绝仍无副作用；
数据/提交头 I/O 或屏障错误可能发生在副作用之后，尤其提交头已落盘但完成回执丢失时，
不能保证 rename/write 返回错误意味着磁盘完全未变。此时结果不确定、实例锁止，重开后按
新路径/对象状态对账；不得自动重放。此修订不把成功写入降为异步可见，也不改变无副作用
拒绝的前置检查。磁盘格式仍为 v8；本地 Disk trait 扩展与补丁须登记来源。

未显式提供 sync 的 Disk 适配返回不支持，不能静默视为已持久化；RAM 适配显式使用
空屏障。通用 DiskIo 的 Write::flush 不是持久介质屏障，本片不为它制造持久化承诺。

运行配置使用已存在的普通 raw 文件：先用 prima-redoxfs-image 的 create-rootfs 显式创建，
再以 `cargo run -p xtask --features disk-store -- run-storage <image>` 接入。
`disk-test` 仅用于 `test-storage` 的见证与提交窗口终止，不能用于普通启动。

## 普通启动整改：能力授权的定向 CPU 交接

专用提交矩阵通过后，普通配置触发协作调度反例：通用 yield 可能运行一个不再主动
让出的 Ready 测试任务，Store 与 BETA 无法继续。不能延长超时或放松验收掩盖。

扩展现有 SYS_YIELD=8 的显式模式：args[1]=`0x5052494D41594C44`（YIELD_TO_MODE），
args[0]=目标 TaskSend Capability，其余零；不分配新 syscall。未声明该模式的所有旧调用
仍按原 Ready 选择规则运行，不解释旧寄存器余值。授权先于目标状态检查：必须是调用者
持有且含 TaskSend 的活 Task 能力；非法/无权拒绝且不切换，目标非 Ready 返回 EAGAIN，
自己为无操作；SMP 专用配置只允许同 owner CPU。交接只转让当前 CPU，不阻塞或授予权限。

管理器给 BETA 的 CONNECT 增加 cap1=Store TaskSend。Store 发请求后以 BETA TaskSend
定向交接；BETA release 发布完成后以 Store TaskSend 交还 CPU。不读取 Store 普通邮箱，
不引入通用抢占或 personality 策略。等待次数仍有界；跨 CPU、被破坏的对端和持续恶意
无协作任务的全局公平不在本片承诺内。机器矩阵另检查 Segment 能力不能用于定向交接。
