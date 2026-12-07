---
id: design-redox-engineering-adoption
kind: specification
authority: engineering-adoption-proposal
status: proposal
lifecycle: current
updated: 2026-12-07
---

# Redox 工程资产与架构借鉴评估

## 来源与效力

作者要求考察 Redox 可直接使用或借鉴的部分，随后要求先写文档并完成真实盘闭环，
并将架构借鉴建议归档。本评估对照 Prima 的用户态服务、Capability 与多 LibOS 边界；
[FS-R3 / DRV-4](2026-12-06-redoxfs-block-persistence.md) 的已实现范围与限制见
[实施报告](../reports/2026-12-06-redoxfs-block-persistence.md)，其余资产和下述架构建议
仍为候选。归档与合并不等于批准实施，不新增依赖、profile 或阶段承诺。
上游观察来自官方 book 与 GitHub 镜像，正式取用前须固定
提交、许可、依赖图和本地补丁，不能把滚动镜像等同于经过编译验证的输入。

## 复用顺序与边界

| 资产 | 方式与收益 | 接入边界 |
|---|---|---|
| RedoxFS | 默认 Store/Linux Local 使用 0.9.1；显式 `disk-store` 已接真实块服务，范围见实施报告 | 保留 Prima 路径授权、根视图、OFD、实例 epoch 与失败隔离；默认配置仍为 RAM |
| relibc tests | 选取 openat/fdopendir/renameat/fstatat、信号与 pthread 测试 | 先核对测试前提，在 Prima/musl 与固定 Linux 参考分别执行，不把上游输出当契约 |
| smoltcp | 直接使用协议栈，借鉴 smolnetd 的用户态组织 | smoltcp 是独立项目；设备收发、时钟、资源配额、socket 所有权和取消仍由 Prima 接入 |
| drivers | 按需取 virtio-net、NVMe、USB、显示等协议代码 | 替换 Redox syscall/libredox/event/pcid，不直接导入整个 virtio-core |
| orbclient | default-features=false 下的软件 Renderer/Color 用于早期 framebuffer | Window 接口依赖 Orbital/SDL；不等于 Wayland/COSMIC 移植 |
| Cookbook | 参考具体程序的交叉编译参数与补丁 | 不整体替换 xtask/initgen，不假定 Redox 包可作为 Linux 原样 ELF 直接运行 |
| relibc/redox-rt | 借鉴平台分层、进程/信号实现与运行时边界 | 暂不整体替换现有 musl；Linux 动态路线继续优先运行固定上游解释器/libc |

## 架构借鉴的目标与边界

最值得借鉴的是 Redox 将用户态资源服务组织成完整系统的方式。Prima 已有对象能力、
Namespace、协议协商、共享缓冲与服务会话，吸收重点是这些机制的一致组合，保留
OS 中立机制、多 LibOS 与显式授权的分层。Redox 自身也有基于句柄和命名空间的能力控制，
不能把比较简化为“Redox 无能力、Prima 有能力”。

Prima 继续用显式 Capability 和服务协议连接各层；不把 Redox scheme 的内核文件转发
接口引入 HexArc，不把 UID 检查、路径前缀或对象号当作 Prima 授权凭据。下述为建议与
未来验收方向，不修订现有 ABI、服务契约或阶段出口，也不宣称 Redox 的具体实现已经
解决所有取消、公平、持久化或恢复问题。

### 1. 统一服务处理请求与事件的规则

Redox 的 [scheme 操作模型](https://github.com/redox-os/book/blob/master/src/scheme-operation.md)
将客户端操作转为服务请求，并让服务借助 event 接口等待多个来源的事件。值得吸收的是
请求和事件有共同的处理惯例，降低每个服务自行组织消息循环的成本。

Prima 已有 [原生握手与分片事务](2026-10-24-native-runtime-service-design.md)，以及
[会话与异步数据通路的后继链](../../architecture/topics/runtime.md)。应从现有机制中
收敛请求完成、队列满、等待与唤醒、关闭和取消的规则；不同服务仍保留各自语义。
先解决真实使用方的重复逻辑，不预建通用异步框架，不覆盖既有 v2 会话契约。

[真实盘报告“发现、失败与整改”第 5 项](../reports/2026-12-06-redoxfs-block-persistence.md)
记录了通用 yield 调度到非协作任务后阻塞启动的案例。定向交接解决当前 Store/BETA 链路，
不能据此认定任意服务组合的公平性已经成立。后续验收应覆盖满队列背压、完成与唤醒竞争、
关闭时的在途请求，以及无关任务持续占用 CPU 时的前进性，并区分 host 与 QEMU 证据。

### 2. 显式启动依赖与服务就绪

Redox 的 [启动流程](https://github.com/redox-os/book/blob/master/src/boot-process.md)
通过 initfs 建立最小环境，启动必要驱动与文件系统，再进入完整系统。可借鉴其分阶段
构造系统的方式；更严格的就绪与失败规则是 Prima 需要自行定义的契约。

Prima 的 [servicemgr](../../../prima-user/src/servicemgr.rs) 已有设备连接和探针启动条件。
后续应将这些条件收敛为明确依赖，区分“任务已创建”“协议握手完成”“业务可用”，并规定
等待期限和失败传播。例如块服务完成初始化后才允许 Store 挂载，挂载完成后才发布文件服务。
不通过将服务名或启动次序写回内核实现这一点。

验收方向是延迟、缺失或失败的依赖不会被误报为就绪；依赖失败时下游得到确定结果，
独立服务仍能推进；成功启动的依据是业务操作可用，而不仅是某个进程已经运行。

### 3. 设备发现和资源分配与具体驱动分工

Redox 的 [pcid](https://github.com/redox-os/drivers/blob/master/pcid/src/main.rs)
集中枚举 PCI 设备、解析 BAR 和设备能力，并提供与具体驱动交互的入口。
Prima 可沿用[设备与驱动阅读链](../../architecture/topics/devices.md)已有的分责方向：
管理器负责设备选择、资源归属和 Capability 授予，驱动负责具体设备协议。

当前受控设备接入已有授权和登记机制，不应将候选的集中管理服务写成已完成。后续接入
真实网卡或第二种存储设备时，再归拢重复的发现与绑定逻辑；设备描述不能替代访问授权。
驱动仅持有所需的配置空间、MMIO、IRQ、DMA 资源能力，不能由此获得任意设备的访问权。

验收方向是跨设备资源请求被拒、重复绑定有确定结果、初始化失败不会发布可用设备。
驱动退出后的释放仍须满足既有复位、DMA 静默和回收契约；集中管理本身不建立 IOMMU 隔离。

### 4. 按设备类别统一服务接口

Redox 的 [driver-block](https://github.com/redox-os/drivers/blob/master/storage/driver-block/src/lib.rs)
集中磁盘公共接口、分区与 scheme 服务逻辑，将底层读写留给具体设备实现。
Prima 可在接入第二种块设备时，从现有块服务中提取实际公共部分，使 Store 面向块服务
契约，而不是依赖某个硬件型号；不提前建立覆盖所有设备的插件体系。

公共块契约需要明确容量、块大小、对齐、读写完成长度、flush、错误和故障后的处理，
保留本项目已有持久化边界。所查 Redox `Disk` trait 主要列块大小、容量和读写，不能
直接替代 Prima 的同步屏障契约。网络、显示分别按自身资源模型定义类别接口。

验收方向是替换块设备后无需修改 Store 业务逻辑，公共负例能复用，并继续通过
短传输、越界、只读、屏障失败与旧代次完成等适用检查。多请求、公平性和吞吐需另行取证。

### 5. 一致的服务发现与连接体验

Redox 的 [scheme 架构](https://github.com/redox-os/book/blob/master/src/schemes.md)
为多种资源提供共同的命名、打开和句柄访问方式。Prima 可将这个优点落实为共同的
连接惯例：经 Namespace 发现服务，协商协议并取得 Capability，随后经对象或会话访问。
命名负责发现，具体授权由 Capability 和会话规则承担，避免客户端了解每种服务的内部接线。

现有 [ns.rs](../../../prima-user/src/ns.rs)、[protocol.rs](../../../prima-runtime/src/protocol.rs)
与 [sessions.rs](../../../prima-user/src/sessions.rs) 是复用基础。后续文件、网络、显示服务
应按需要采用一致的连接与失败处理，不将所有资源强制解释为文件，也不绕过每次操作
所需的权利、撤销、epoch 和会话有效性检查。

验收方向是不可见或未授权服务不能建立连接，版本不匹配被明确拒绝；名称更新与已打开
会话的关系、服务重启后的旧引用行为均按各自契约测试，不默认承诺透明恢复。

## 建议顺序与实施触发

| 顺序 | 范围 | 进入实现前的条件 |
|---|---|---|
| 优先 | 请求/事件处理规则、启动依赖与就绪 | 从现有真实服务组合提取最小切片，核对会话、调度与恢复契约，冻结所改行为及负例 |
| 随设备扩展 | 设备管理分工、设备类别接口 | 接入真实网卡或第二种块设备时，复用既有 DG-7/DRV 契约和已出现的公共逻辑 |
| 随服务扩展 | 一致的发现、协商和连接惯例 | 在新服务中复用现有 Namespace/协议/会话，记录必要差异，避免建立平行协议栈 |

上述顺序是工程建议，不是新的阶段表。任何实现仍需独立明确权限、失败、兼容影响和
证据范围，并按现有路线更新相关规范及[阶段跟踪](../../../Prima%20OS%20实现阶段.md)。
本次仅归档建议，没有新增这些机制的运行证据，也没有比较两项目的性能或整体安全性。

## 取用实现的限制

设备协议实现须逐项比较：本次查看的 virtio-blkd 镜像仅列读写请求，错误路径存在 assert；
不能替代本项目已做的 flush、超时、复位与非法完成验证。上游 Rust 实现不是 Prima 安全
契约或证明的替代品。后续引入按最小实际缺口进行，不预建通用兼容层。

## 官方来源与后继

- [relibc 测试清单](https://github.com/redox-os/relibc/blob/master/tests/Makefile.tests.mk)
- [smolnetd 依赖](https://github.com/redox-os/netstack/blob/master/Cargo.toml)、[smoltcp](https://github.com/smoltcp-rs/smoltcp)
- [drivers](https://github.com/redox-os/drivers/blob/master/Cargo.toml)、[virtio-core 依赖](https://github.com/redox-os/drivers/blob/master/virtio-core/Cargo.toml)、[virtio-blkd](https://github.com/redox-os/drivers/blob/master/storage/virtio-blkd/src/scheme.rs)
- [PCI 管理器](https://github.com/redox-os/drivers/blob/master/pcid/src/main.rs)、[块设备公共层](https://github.com/redox-os/drivers/blob/master/storage/driver-block/src/lib.rs)
- [orbclient 模块边界](https://github.com/redox-os/orbclient/blob/master/src/lib.rs)
- [Cookbook](https://github.com/redox-os/cookbook)、[启动流程](https://github.com/redox-os/book/blob/master/src/boot-process.md)、[scheme](https://github.com/redox-os/book/blob/master/src/scheme-operation.md)
- [资源命名与 scheme](https://github.com/redox-os/book/blob/master/src/schemes.md)、[安全与能力模型](https://github.com/redox-os/book/blob/master/src/security.md)

真实盘实施按[执行计划](../plans/2026-12-06-redoxfs-block-persistence.md)；证据与剩余范围
归实施报告，当前进度只由[阶段跟踪](../../../Prima%20OS%20实现阶段.md)维护。
