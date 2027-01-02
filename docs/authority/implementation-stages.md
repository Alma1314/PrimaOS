---
id: authority-implementation-stages
kind: reference
authority: current-status
status: maintained
lifecycle: current
updated: 2027-01-02
---

# Prima OS 实现阶段

[当前快照](#当前快照) · [证据索引](#证据索引) · [已知问题与当前阻塞](#已知问题与当前阻塞) · [决策日志](#决策日志) · [晋级规则](#阶段晋级规则)

**阶段入口**　[0](#阶段-0--语义基线) · [1](#阶段-1--启动与最小平台层) · [2](#阶段-2--capabilitysegmenttask-与-ipc) · [3](#阶段-3--namespacetimer-与-audit) · [4](#阶段-4--prima-原生运行时与服务) · [5](#阶段-5--posix-源码兼容) · [6](#阶段-6--linux-x86_64-静态-elf) · [7](#阶段-7--扩展与硬化) · [7.1 提案](#阶段-71--联合回归与交付基线) · [后续规划](#阶段-71-之后的候选工作)

> 本表维护进度、阻塞与退出勾选。2026-10-23 的[文档与 Rust 回归](../../archive/reports/2026-10-23-documentation-restructure-report.md)只覆盖当时版本。
> 架构见[白皮书](prima-os.md)，抽象语义见[原语规范](cosir-primitives.md)。
> [文档中心](../README.md) · [主题地图](../architecture/topics/README.md) · [证据规则](../architecture/evidence.md)

## 维护规则

- 本文是当前进度、退出条件、活跃阻塞与证据指针的唯一汇总来源；计划记录当时步骤，报告保存当时结果。
- 阶段状态为未开始、进行中、阻塞或已满足退出条件；设计/技术验收不自动构成组织级签署。
- 勾选前必须有可访问工件及相应范围证据。host、QEMU、Lean、差分不能互相替代；失败与反例留在报告。
- 阶段定义先改白皮书，语义先改原语规范。文档整理不代替 ABI/profile 裁决。

## 当前快照

| 项目 | 当前结论 | 依据与范围 |
|---|---|---|
| 阶段 0–4 | 已满足各自退出条件 | [SPEC-145](../../archive/reports/2026-10-17-stage0-frozen-re-review-spec145.md)、[146](../../archive/reports/2026-10-17-stage1-exit-review-spec146.md)、[147](../../archive/reports/2026-10-17-stage2-exit-review-spec147.md)、[148](../../archive/reports/2026-10-17-stage3-exit-review-spec148.md)、[149](../../archive/reports/2026-10-17-stage4-exit-review-spec149.md)；阶段0限规范文本，各实现/证明范围分别解释 |
| 阶段 5 | **已满足退出条件（2026-10-27，SPEC-152）**；有界 POSIX profile v2 冻结 | [签署报告](../../archive/reports/2026-10-27-stage5-exit-signoff.md)、[冻结 v2](../superpowers/specs/2026-10-25-stage5-profile-v2.md)；D6 A 已选定；M20/M21 保留为签署前评审 |
| 兼容范围 | 逐项读取当前台账，不宣称完整 POSIX/Linux 兼容；v2 的 30 行全部 partial | [compat-state](../superpowers/compat/compat-state.md)、[symbol-trace](../superpowers/compat/symbol-trace.md)、[M20](../../archive/reports/2026-10-23-stage5-m20-compat-final.md) |
| FS-R3 / DRV-4 真实盘 | `disk-store` 经独立 BETA 块服务接入 virtio-blk，数据/提交头双屏障；两轮 24 次 QEMU 通过 | [真实盘报告](../superpowers/reports/2026-12-06-redoxfs-block-persistence.md)；host 1487/0/1、feature host 46、lint 通过；默认 RAM 配置保留，默认 72 轮、异步 13×2 与普通真实盘启动通过；不关闭 7-F/DG-7 |
| 7-F 设备与持久化 | `virtio-net` 用户态驱动、q35 `intel-iommu` 第二级域/非法 DMA 拒绝、单块系统盘启动与跨重启文件持久化均有范围化 host/QEMU 证据；组织级独立复核未做 | [7-F 报告](../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md)；`test-virtio-net`/`test-iommu`/`test-boot-disk` 各两轮、`test-storage` 24 次、kernel 648/0/1、prima-runtime 87/0、lint 通过；无 MSI-X/协议栈/从 RedoxFS 装载内核/物理断电；7-F 勾选保持 `[ ]` |
| 7-H AArch64 机制验证 | QEMU 单核 61 条规范观察两轮与宿主参考模型逐行一致；机制库零 `unsafe`；组织级独立复核未做 | [7-H 报告](../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)；`test-aarch64` 连续两次命令共 4 轮、workspace 1546/0/1、lint/AArch64 clippy 通过；仅四类机制与冻结单核配置，无完整应用/SMP/设备/持久化/恢复、无 Lean 新定理；7-H 勾选保持 `[ ]` |
| 阶段 6 | **已满足退出条件并完成出口签署（2026-12-18，SPEC-153）**；有界Linux profile v1与D12八成员运行冻结 | [出口签署](../superpowers/reports/2026-12-18-stage6-exit-signoff.md)、[统一验收](../../archive/reports/2026-11-02-stage6-process-and-differential.md)、[实现复核/整改](../../archive/reports/2026-11-06-stage6-implementation-review.md)；项目所有者签署（非外部第三方认证），范围限有界profile v1；阶段7由下行启动记录另行授权且九轨未勾选 |
| 当前阶段 7 | **进行中**（2026-11-06 启动）。[九轨退出条件](#九轨退出条件)均未勾选。 | [范围裁决](../superpowers/specs/2026-10-31-stage7-scope-decisions.md) · [阶段 7 证据](#阶段-7-重点证据) · [已知问题](#已知问题与当前阻塞) |
| TCB/容量 | 以对应版本测量为准 | 当前值运行 `cargo xtask tcb`；内核零 unsafe 规则不变 |

## 证据索引

[日历服务和跨核计时](../superpowers/reports/2026-12-27-calendar-service.md)补充可选配置证据，阶段状态不变。

[物理时间 v2](../superpowers/reports/2026-12-27-physical-time-v2.md)记录 103–105、RTC 可选配置及多架构验证范围。未变更阶段判定。

[多架构工作区、公共内核与用户态拆包记录](../superpowers/reports/2026-12-23-multiarch-refactor.md)列出平台构建、验证范围及保留的实现差异。阶段判定不变。

### 阶段 7 重点证据

2026-12-27 [独立驱动接管复测](../superpowers/reports/2026-12-26-driver-task-death-recovery.md)覆盖 R3/R4 的单次接管、隔离页与读回。后续 2/4 核接管窗口内已验证四次私有段销毁、旧能力拒绝与同址重映射。仍需验证跨任务撤销与重复死亡。

2026-12-27 第二轮整改：[R3/R4/R6 接管失败与动态应用 host 模型](../superpowers/reports/2026-12-27-stage7-r3-r4-r6-takeover.md)、[R5 容量与 7-A Store 授权](../superpowers/reports/2026-12-27-stage7-r5-and-7a-auth.md)、[R7 SMP 对照工具](../superpowers/reports/2026-12-27-stage7-r7-smp-results.md)、[R8 候选执行矩阵](../superpowers/reports/2026-12-27-stage7-r8-candidate-execution.md)与[契约对齐](../superpowers/reports/2026-12-27-stage7-contract-alignment.md)已登记；R3/R5/7-A 有宿主反例，R4 原生动态应用接管已在单核和多核通过，R6 重复死亡与预算耗尽、A/B/C/D 60 轮、十组 CI 与 G6 未完成，九轨勾选不变。

[九轨缺口审查与整改顺序](../superpowers/reports/2026-12-26-stage7-gap-review.md)复核至 `6d503f8`。2026-12-27 项目所有者签署已通过的技术分项，包括两工作区宿主测试、lint、工作区检查、7-H 单核 61 条观察双轮，以及 2/4 核各两轮驱动接管期间的私有段撤销、旧 DMA 段回收、原生动态应用续行与请求裁定。历史超时保留，首次 TLB 超时根因未定。G8 组织级独立复核尚缺，整轨退出 0/9。

2026-12-26 [7-E 动态应用恢复](../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md)与
[7-F 设备回收](../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md)补充了有界 ABI 与驱动关闭条件。
原生管理器重启、Linux 重新装载、Virtio 复位和持久化分别判定。通用组件崩溃透明恢复
与组织级独立复核仍未完成，7-E、7-F、7-G 保留未勾选。

| 问题 | 先读 | 需要保留的限制 |
|---|---|---|
| 双人格隔离与启动稳定性 | [7-A 隔离](../superpowers/reports/2026-12-19-7a-dual-personality-isolation-whitelist.md) · [路由诊断](../superpowers/reports/2026-12-20-fuchsia-routes-smp.md) | 耗尽镜像已改为两次共享读取，独立复核待做。E6 单项重跑不能解释整套超时。 |
| 多核与映射 | [7-B 运行与压力测试](../superpowers/reports/2026-12-20-stage7-7b-smp-runtime.md) | 运行期联合核对队列归属、跨核唤醒与 TLB 确认。限受测配置，不推出运行中迁移或性能门槛。 |
| 配额与撤销 | [7-C 计量](../superpowers/reports/2026-12-20-7c-quota-completion.md) · [7-D 失效与回收](../superpowers/reports/2026-12-20-7d-revocation-completion.md) | 区分 host、来宾和模型覆盖，DMA 停止与域级 IOMMU 隔离分别验收。 |
| 存储与恢复 | [块持久化](../superpowers/reports/2026-12-06-redoxfs-block-persistence.md) · [7-G 就绪评估](../superpowers/reports/2026-12-18-stage7-g-exit-readiness.md) | 服务重启、跨启动持久化与掉电恢复分别取证。 |
| 动态链接 | [7-E 有界实现与正反例](../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md) | 自定义有界 ELF64 ABI/极小共享库；非上游 ld.so/glibc，文件映射/动态 TLS/懒绑定未做，组织级独立复核未做。 |
| 设备与持久化 | [7-F 设备/IOMMU/网络/系统盘](../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md) | 仅 QEMU Virtio；无 MSI-X/多队列/用户态 TCP 协议栈/从 RedoxFS 装载内核/物理断电；组织级独立复核未做。 |
| AArch64 机制验证 | [7-H 契约](../superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md) · [7-H 报告](../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md) | 仅 QEMU `virt` 1 vCPU 的能力隔离/内存/抢占调度/IPC 与 61 条观察；无完整应用/SMP/设备/持久化/恢复；组织级独立复核未做。 |

[分批验证记录](#分批验证记录) · [阶段 7 早期工作记录](#阶段-7-早期工作记录) · [全部报告](../superpowers/reports/README.md)

### 验证与整改明细

2026-12-22 [7-H AArch64 单核机制验证：EL1/EL0 能力、内存、抢占调度、IPC 与有界 COMPAT-TEST](../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)：
新增独立 `arch/aarch64` workspace（`prima-aarch64-abi`、含唯一硬件 `unsafe` 的
`prima-aarch64-ostd`、零 `unsafe` 机制库 `prima-aarch64-kernel`、入口对象
`prima-aarch64-entry` 与 EL0 探针），在 QEMU `virt,gic-version=2`/`cortex-a53`/1 vCPU 上
以真实页表/TLB、异常向量、GICv2 PPI 30 定时器与 PL011 验证能力派生/子树撤销、
Segment 创建/映射/解除/销毁/越权拒绝、跨任务 VA 故障隔离、阻塞 IPC 唤醒与
定时器抢占；`cosir::a64_compat` 以独立抽象状态机生成 61 行参考观察，
`cargo xtask test-aarch64` 要求两轮 QEMU 与参考逐行同序相等并恰有
`A64DONE|fail=0`（连续两次命令共 4 轮通过）；workspace 1546/0/1、`cargo xtask
lint` 与 AArch64 clippy 通过。调查中修复初始任务未切 TTBR0 与周期定时器造成的
行序/退出身份竞态（仅 spin 阶段启动定时器）；记录 QEMU 8.2.2 半主机退出码 1 与
本地 ABI 差异。保留限制：仅冻结单核配置与四类机制观察，无完整应用/白名单/
动态链接/SMP/设备/IOMMU/持久化/配额/审计/恢复或 Lean 新证明，参考模型非
POSIX/Linux 兼容模型；**7-H 的组织级独立复核未做，勾选保持 `[ ]`**。

2026-12-22 [7-F 设备与持久化：IOMMU DMA 域、virtio-net 与单块系统盘启动/跨重启持久化](../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md)：
新增零 unsafe 的内核 DMAR 解析与 VT-d 第二级域（`SYS_DEV_IOMMU_BIND=102`、方向相关
叶权限、任务退出清理）、`VirtQueue` 索引队列/256 深度与用户态 `virtio-net` 队列 0/1
驱动（10 页 DMA、背压、复位），以及 `block::Device` 对 MBR 0xDA RedoxFS 根分区的
自动识别和单系统盘启动。`test-virtio-net` 经宿主 socket 对端逐字节交换两帧并两轮
一致；`test-iommu` 在 q35 + `intel-iommu`（`virtio-blk` 设 `iommu_platform=on` 并接受
`VIRTIO_F_ACCESS_PLATFORM`）验证正例读回已知模式、解除登记页的非法 DMA 哨兵页不被
改写；`test-boot-disk` 以单块 virtio-blk 系统盘跨两次 QEMU 启动验证
`FSR3|write=1;bytes=8193;sync=1` 与 `FSR3|reopen=1;bytes=8193;rename=1;mode=1`；
`test-storage` 24 条矩阵与 host 测试复跑通过。保留限制：仅 legacy 单 DRHD、39 位、
8 域/16 绑定；无 MSI-X/中断完成/多队列、用户态 TCP/IP 协议栈、从 RedoxFS 目录树
装载内核、物理断电与组织级独立复核；QEMU `virtio-blk` 对被阻止 DMA 仍可能状态 0
完成，负例以正例字节写入 + 负例哨兵逐字节不变判决；**7-F 勾选保持 `[ ]`**。

2026-12-22 [7-E 双 personality 有界动态链接](../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md)：
Linux 侧新增固定匿名映射/权限收缩与 `/dyn/dhello` 白名单 exec 路径，guest 解释器
映射未修改 `ET_DYN` 应用与 `libdyn.so`、执行 GOT/PLT/TLS 重定位并返回 75；
`test-linux-dyn` 两轮 QEMU 与宿主同字节解释器 stdout 逐字节一致，未列路径
`/dyn/unlisted` 经真实 execve 返回 `ENOENT`。原生/POSIX 侧 C 探针经原生 memseg
原语装载独立变体（返回 77），`test-dyn` 两轮 PASS；四类负例（坏 ELF/坏解释器/
缺失依赖/未定义符号）均确定性拒绝。`cargo test -p prima-linux --lib --features
linux-probe` 23 passed，契约/白名单/实现哈希落地。保留限制：自定义有界 ELF64 ABI
与极小共享库，非上游 musl/glibc `ld.so`；无文件映射、懒绑定/IFUNC/符号版本/
动态 TLS、原生通用 exec 或配额/撤销/恢复/SMP 组合；组织级独立复核未做，7-E 保持 `[ ]`。

2026-12-26 [7-B 并发与资源归属复核](../superpowers/reports/2026-12-20-stage7-7b-smp-runtime.md)：
队列锁外执行配额过滤，合并唤醒使旧丢弃请求失效，延迟页表帧队列按 CPU 分区。
运行期要求队列归属检查，压力驱动逐项核对 worker 身份与共享回执。普通与压力构建分别验证，
服务管理器启动握手在 IPC 排队耗尽时让出重试，单核回归与 2/4 核压力、TLB 正反例纳入 BIOS CI。
保留单 owner 根和不迁移边界。阶段状态未变。

2026-12-20 [7-B 多核运行与压测](../superpowers/reports/2026-12-20-stage7-7b-smp-runtime.md)：
2/4 vCPU 启动、并行 fork/exec、跨核唤醒和 TLB 确认已有 QEMU 记录。
合并后修正共享根探针 AP 提前停放和 BSP 提前 PASS，2/4 核各两轮通过。
4 核曲线曾两次在 cow_ready 后超时，后续复现时已进入调度空闲循环。
[双人格静态授权与 SMP 诊断](../superpowers/reports/2026-12-20-fuchsia-routes-smp.md)记录直投漏写元数据的反例、任务自毁同步和复测范围。
2026-12-21 最终复测中 2/4 核运行、压力和 shootdown 各双轮通过，曲线 15/15。历史串口不足以逐次归因。
当时 7-A 耗尽镜像的实际 Linux 路径与规格有差异，12-26 修复。完整 BIOS 套件 E6 第二轮超时，单独复测两轮通过。
共享根仍采用单 owner CPU，不外推运行中迁移或性能门槛。组织级独立复核未完成。

2026-12-20 [7-D 选择性撤销收口：死会话槽回收机证、重启规则与 Incarnation 模型](../superpowers/reports/2026-12-20-7d-revocation-completion.md)：
新增 Store 测试诊断 tag（仅 `revoke-probe` 构建）与 QEMU `test-revoke`：十轮让独立 Task
打开会话后不发送 `CLOSE` 退出，Store 扫描必须回收 client/owner/async channel，超过每
Process 8 条会话预算后仍可继续注册；临时移除 Store client 退休循环的敏感实验返回
`status=60`/`fail=1`，恢复后两轮 PASS。`sessions.rs` 新增同 Task id 新 generation 的
host 反例（workspace 1512 passed/0 failed/1 ignored），`cargo xtask lint` 通过；
`test-async` 13×2、`test-restart` 14×2、`test-crash-points` 6×2、2/4 vCPU
`test-shootdown` 两轮与 `test-storage` 24 条复跑通过。新增 `Formal.Incarnation` 12 条
定理通过 `Checks/Incarnation.lean` 公理审计（无 `sorryAx`/`native`；整套 `lake build`
当时受 Recovery 线程上限影响，合并后限制为两线程构建通过）。补充冻结 7-D 全部撤销域完成点/结算/重启规则。
2026-12-26 同报告补充历史父链撤销、Namespace 槽回收、任务退出 DMA 隔离、q35 旧地址拒绝及 reset 后停止提交。
QEMU 双域双盘两轮验证另一域不重绑连续读 16 块。owner 槽耗尽仅有 host 证据，未覆盖多 CPU 同时撤销压力。**7-D 的
组织级独立复核未完成，勾选保持 `[ ]`**。

2026-12-26 [7-C 多核计费与设备配额复测](../superpowers/reports/2026-12-20-7c-quota-completion.md)：
每核定时器与系统调用边界按同一墙钟周期合并 CPU 预算。启动和压力校验区分计量、超限、
停放与恢复。存储矩阵新增真实文件扩展拒绝、块租约及内存 UDP 在途额度耗尽检查。
未证明物理设备并行饱和下的公平性，保留独立复核。

2026-12-20 [7-C 配额维度收口：CPU 时间、磁盘空间、块请求与网络带宽（QEMU/宿主/Lean）](../superpowers/reports/2026-12-20-7c-quota-completion.md)：
新增内核 `quota.rs` 周期 CPU 时间账本（100 ms 周期/每域 50 ms，PIT TSC 计费、
`pick_next_where` 局部节流、跨周期补给、内核域豁免）并接入 `preempt_tick`；
`SpaceQuota` 接入真实 RedoxFS 创建/写入/截断/删除/最后 close 退费与 Store 默认启用；
块服务提交/完成接入 `IoQuotaLedger`（账本移静态锁避免 4 页服务栈溢出）；网络服务默认
启用 `NetworkQuota`。host 1511 passed/0 failed/1 ignored（+14 反例）、`cargo xtask lint`
通过；`test-shootdown` 2/4 vCPU 各两轮 witness 含 `cpu_quota=1`；`test-net` 两轮通过；
`test-storage` 24 条 storage 用例通过（真实 virtio-blk）；首次完整 Linux/BIOS 套件
129 条 PASS、仅 W7 因配额代码增大服务 ELF 使帧所有者元数据 2048 触顶而失败；将
`MAX_FRAME_OWNERS` 扩到 2304（物理帧配额不变）后 W7 双轮通过。合并后整套复跑 W7/W7b 均通过，E1–E4、V3 超时，五组单独双轮通过；
`Formal.CpuQuota` 17 定理通过 `Checks/CpuQuota.lean` 公理审计（整套 `lake build`
曾受线程上限影响，合并后 LEAN_NUM_THREADS=2 构建通过）。当时 CPU 仅单核 PIT 钩子、磁盘/块/网络
耗尽仅 host 反例、无生产额度转移与网络接收方向；**7-C 的组织级独立复核未完成，勾选
保持 `[ ]`**。

2026-12-26 [7-A 运行时复核与连续进展](../superpowers/reports/2026-12-19-7a-dual-personality-isolation-whitelist.md)：
完整 cookie 绑定视图，Store 复核会话策略。两种场景均验证原生请求 Linux 视图被拒。
耗尽期间两次 cat-shared，销毁后原生三次共享读取。仅有界机证，独立复核待做。

2026-12-19 [7-A 双 personality 并存：真实白名单、单侧故障与额度耗尽隔离（QEMU/宿主）](../superpowers/reports/2026-12-19-7a-dual-personality-isolation-whitelist.md)：
同一镜像运行 Linux D12 `busybox cat-shared` 与原生/POSIX 冻结 sbase
`cat /shared/note`，各自经 `/linux`、`/native` 策略视图读取 `/shared`；原生侧
占满 Store 每 owner OFD 配额（8/全局 9）时 Linux 侧当时仅完成私有读取（12-20 纠正），管理器销毁
Linux 任务后原生侧继续读共享资源；修复代理 v2 `ASYNC_PROXY_OFFSET` 与直连
`ASYNC_CONFIRM`/查询 tag 的冲突，并为 Linux 代理新增 `local-store` 裁剪的 lean
构建（846→770 页，守住 1024 页 boot 镜像预算）。`test-abi-isolation` 与
`test-abi-whitelist` 两轮通过，`test-linux-proxy` 恢复通过；7-A 仍需组织级独立
复核，勾选保持 `[ ]`；默认客户端、7-E/7-F 与其它额度维度未覆盖。

2026-12-18 [DG-5 恢复路径 Segment 孤儿回收与配额/审计对账（宿主/QEMU）](../superpowers/reports/2026-12-18-dg5-recovery-quota-reclaim.md)：
内核新增零引用用户 Segment 回收（无活动 Capability、无 vspace 映射、无 DMA
登记，排除平台/内核与私有 exec 段；审计容量不足或帧回收失败时保留对象），在
`cap_drop`/`memseg_unmap`/任务销毁后触发，回收崩溃 Store 自建异步通道根段并
追加内核 `ObjectDestroyed`；host 新增孤儿判定与回收状态测试，`cargo test
--workspace`、`test-crash-points`、`test-restart`、`test-manager-recovery`、
`test-async` 两轮通过。调试期能力历史 1280 项预算仍限制同一启动的 Store 重建
次数（未放宽）；默认客户端/驱动/LibOS 恢复与断电持久未做，DG-5 不关闭、7-G 不勾选。

2026-12-18 [阶段 7 子轨 7-G（透明恢复与监督）退出就绪评估](../superpowers/reports/2026-12-18-stage7-g-exit-readiness.md)：
按退出观察映射现有 QEMU/host/Lean 证据与缺口，明确 7-G 仍在默认客户端/驱动/LibOS
恢复、7-E/7-F 动态应用与设备持久化依赖、并发/期限证据及组织级独立复核上未满足，
不勾选 7-G。

2026-12-18 [DG-5 Store 恢复批冻结崩溃点故障注入与结果查询出口（host/QEMU）](../superpowers/reports/2026-12-18-dg5-crash-points-qemu.md)：
`store-restart` feature 的 `BatchPhase` 回调使真实 Store 在受理前、受理后、Effect 后、
执行后、Result 后自毁，管理器以同一持久段替换 Store、探针同 Task cookie 重连；
`test-crash-points` 两轮通过（`DG5CRASHPOINTS cases=6 runs=2`：五窗口与
`crash_points`，查询/重试出口为 NotFound→执行一次、InProgress→执行一次、
Unknown→EAGAIN 不重放且目标不存在/存在、Complete→ESTALE），host 回调顺序单测
与 `test-restart`/`test-manager-recovery`/`test-async` 回归通过；修复管理器 Store
替换未销毁旧栈/数据段的 Segment 泄漏。镜像自包含（完整矩阵由 test-restart 覆盖），
崩溃 Store 异步通道根段随任务死亡仍泄漏 1 个 Segment 对象，64 对象/1280 能力
历史预算未放宽；默认客户端、驱动/LibOS 恢复、断电持久未做，DG-5 不关闭、7-G 不勾选。

2026-12-18 [DG-5 监督者放弃重启时的 Store 段根释放与段移交失败注入（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-release-qemu.md)：
`supervisor-store-restart` 构建下监督者在 `Stopped`（预算耗尽等）对保留的 Store
26 页控制段与 3×128 页卷块根逐个 `memseg_destroy`+`cap_drop`，全部成功才在停止
FINISH 标记 manager 字段置高位 `0x80`；管理器转告测试模式高位失败字节，置位时
重启实例的段移交模拟失败并立即清理新管理器/栈/句柄、交由预算有界停止。
`test-supervisor-release` 两轮通过：budget 镜像 epoch 6/last 14、handoff-fail 镜像
epoch 1/last 8 均 `released=1`，`dead=1;root_cleared=1`；`test-supervisor-store-restart`、
`test-supervisor-restart`、`test-manager-recovery`、clippy/fmt 通过。再派生/Store
重启失败注入、断电与默认客户端未做，DG-5 不关闭、7-G 不勾选。

2026-12-18 [DG-5-4c 管理器重启后的服务重建、稳定名字再授权与客户端重连（QEMU）](../superpowers/reports/2026-12-18-dg5-manager-recovery-qemu.md)：
`manager-recovery`（`supervisor-store-restart` + `prima-user/manager-recovery`）feature
让监督者按 epoch 转发 HELLO、`init` 在收尾循环再派生根 Namespace 副本并重发
`SERVICE_SETUP_TAG`；恢复模式管理器（`TaskSpec.name=epoch`）重建 log/ns/store+tty
（回收 Dead 槽）、从监督者段根重开 Store，Store 探针就绪后撤销旧 `fs`/`svc` 并
重新绑定 `fs` 后才发 `STORE_READY`；受管组外幸存 C 探针重新解析 `fs` 取得新授权，
同 Task cookie 重连，验证重启前未确认 seq9 结果 `QUERY COMPLETE`、旧 OPEN 重放
`ESTALE`、旧 fd 失败、新独占 OPEN 成功并跨重连去重、旧文件读回 `persist` 与确认
水位。`test-manager-recovery` 两轮 15 case 流通过（`TASKCAP id=17;dead=0;
root_cleared=0;tasks=11`），Y+760 标记 `0x5245`/epoch 2/restarts `0xC0`（Store
就绪+恢复完成，预算因管理器就绪清零）且新管理器 id 8→10；`test-async`、
`test-restart`、`test-supervisor-store`、`test-supervisor-store-restart`、
`test-supervisor-restart`、initgen 3、组合 host 45、clippy/fmt/lint 通过。重建
范围仅基础服务+tty，默认客户端接入、驱动/LibOS 恢复、段释放与失败注入、断电持久
未做，DG-5 不关闭、7-G 不勾选。

2026-12-18 [DG-5-4b-2 + 4c 管理器重启后 Store 段根保留与再派生（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-store-restart-qemu.md)：
`supervisor-store-restart`（`service-supervisor`+`service-group`+`store-restart`）
feature 把 Store 段所有权与管理器重启组合：监督者在重启模式创建 epoch 1 管理器
前建 Store 四段根并派生移交，旧组销毁后保留根、向新 epoch 管理器再派生四个
副本；管理器收齐后发送新 `SERVICEMGR_STORE_READY_TAG`，监督者 FINISH 标记
`restarts` 字节高位 `0x80` 签认（值 `0x81`）。`test-supervisor-store-restart`
两轮 14 case 流（含 `recovery_restart` 持久性）通过、旧组清空
（`TASKCAP dead=1;root_cleared=1;tasks=6`）、新管理器 id 8→10；未组合
`store-restart` 的 `test-supervisor-restart` 仍为 `0x01`，`test-supervisor-store`、
`test-restart`、默认 `test-async`、kernel 636、组合 host 测试、clippy/fmt/lint
通过。新管理器尚未重建服务/名字发布或创建 Store 服务，段释放策略与断电未做，
DG-5 不关闭、7-G 不勾选。

2026-12-18 [DG-5-4b-2 Store 持久段所有权迁移到监督者（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-store-qemu.md)：
`supervisor-store`（`service-supervisor`+`store-restart`）feature 下监督者在
创建管理器前创建 Store 26 页控制段与 3×128 页卷块根，只派生
`{Derive,SegMapR,SegMapW}`（无 `SegDestroy`）副本移交管理器并转发给 Store；
Store 任务替换时管理器经新 `SERVICEMGR_STORE_RESEG_TAG` 请求监督者从同一根
再派生四个副本，自身不创建/不保留段根。`test-supervisor-store` 两轮通过
V5 矩阵追加 `recovery_restart`（文件 `persist` 读回、确认水位/完成页/旧句柄
规则）与 `supervisor_store` 所有权签认，15 条 case 流一致、`TASKCAP tasks=13`；
`test-restart`、`test-supervisor`、`test-supervisor-crash`、
`test-supervisor-death`、`test-supervisor-restart`、默认 `test-async`、
kernel 636、组合 feature host 测试、clippy/fmt/lint 通过。与管理器重启
（`service-group`）组合、重启后服务重建/名字发布、放弃重启时的段释放与断电
未做，DG-5 不关闭、7-G 不勾选。

2026-12-18 [DG-5-4d 监督者崩溃注入与显式降级（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-crash-qemu.md)：
`service-supervisor` feature 下 C probe 在异步矩阵 `open` 后经新 feature-only
tag 请求管理器转发监督者崩溃；监督者只接受当前管理器 cookie，把 `init` 回发
凭据移交管理器后 `task_destroy` 自毁。管理器以物理 tick 期限等待监督者 cookie
失效才签认，其余 12 个用例随后在监督者已死亡时继续通过；收尾时管理器改用移交
凭据直发 init，FINISH 帧带 `0xDE6D` 降级标记与管理器/监督者 id（Y+792 为 8/5），
`TASKCAP tasks=12` 证明无替代监督者。`test-supervisor-crash` 两轮 13 case 流
一致通过；`test-supervisor`、`test-supervisor-death`、`test-supervisor-restart`、
默认 `test-async`、kernel 636（两种 feature）、prima-user 45/runtime 多组/abi 9/
initgen 2、clippy/fmt/lint 通过。重启后服务重建/名字发布、段所有权迁移（4b-2）
与断电未做，DG-5 不关闭、7-G 不勾选。

2026-12-18 [DG-5-4c 管理器重启注入与预算耗尽（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-restart-qemu.md)：
`supervisor-restart`（`service-supervisor`+`service-group`）feature 下管理器把仅含
`GroupDestroy` 的组销毁副本移交监督者；监督者以 `SupervisorLoop` 驱动
`ManagerSupervisor`，在管理器 cookie 死亡后 `group_destroy` 终止旧组 8 个成员、
按预算退避并以 `SYS_TASK_CREATE_RECLAIM` 回收 Dead 槽创建新 epoch 管理器。
`test-supervisor-restart` 两组镜像各两轮：单次崩溃后 epoch 2（管理器 id 8→10，
`TASKCAP dead=1;root_cleared=1;tasks=6`）与重复崩溃预算耗尽（epoch 2..6 后
`RestartsExhausted`，`tasks=5`，无第 7 实例）通过，13 case 流一致；`test-supervisor`、
`test-supervisor-death`、默认 `test-async`、kernel 636（两种 feature）、
prima-user 45/runtime 5/abi 9、clippy/fmt/lint 通过。重启后的服务重建/名字发布、
段所有权迁移（4b-2）、监督者崩溃（4d）与断电未做，DG-5 不关闭、7-G 不勾选。

2026-12-18 [DG-5-4b-1 监督者管理器死亡检测（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-death-detection-qemu.md)：
新增 `SYS_RECV_NONBLOCK=101`（非阻塞接收不置 `BlockedRecv`）与 `Runtime::try_receive`；
监督者创建管理器后保存完整 Task cookie，非阻塞排空邮箱转发并以物理 tick 期限休眠，
cookie 不匹配即判定死亡并向 init 发送带 `0xDEAD` 标记的 FINISH 帧（init 写入
Y+760 后正常退出）。`test-supervisor-death` 令 C probe 触发管理器自毁，13 case×2
轮通过并断言 Y760 标记、Y792 管理器/监督者 id（8/5）与 TASKCAP 13 存活/C probe
存活；`test-supervisor`、默认 `test-async`、kernel 636、runtime 5、prima-abi 9、
clippy/fmt 通过。仍未接重启预算/组销毁/管理器重启与段所有权迁移，DG-5 不关闭、
7-G 不勾选。

2026-12-18 [DG-5-4b-1 外部监督任务启动接线（QEMU）](../superpowers/reports/2026-12-18-dg5-supervisor-boot-wiring-qemu.md)：
`service-supervisor` feature 下 `init` 先建独立 `prima-supervisor`（新服务映像 kind
0x108），监督者解析管理器入口、自建栈并 `task_create` 管理器，转发 HELLO/wake/
只读段/finish；boot info 新偏移交付监督者回发凭据与栈段，feature 下显式 reclaim
提前复用 Dead 槽容纳监督者；`test-supervisor` 在 V5 异步矩阵 13 case×2 通过并核验
HELLO 管理器/监督者 id（8/5）与存活任务 13；默认 `test-async` 13×2、kernel 636、
clippy/fmt/lint 通过。监督者尚无死亡预算/组销毁/重启，段所有权未迁移，DG-5 不关闭、
7-G 不勾选。

2026-12-18 [DG-5-4e Store 进程重启、持久段重开与客户端重连（QEMU）](../superpowers/reports/2026-12-18-dg5-store-restart-qemu.md)：
`store-restart` feature 镜像内管理器销毁旧 Store 任务并以同一 26 页控制段与
3×128 页持久卷重建；VFS 代次持久递增、WAL 重开新实例；C 探针用同 Task cookie
重连验证持久 Ack（seq3 NOT_FOUND）、旧结果查询 COMPLETE、旧 OPEN 重发 ESTALE、
旧 fd 失败、重启前文件读回 `persist` 与新批次确认。新增显式
`SYS_TASK_CREATE_RECLAIM=100` 在无空闲 id 时回收 Dead 槽（默认 `task_create`
仍表满 ENOSPC；含 host 测试）。`test-restart` 14 case×2 轮、kernel
636 passed、prima-user 45 passed、clippy/fmt 通过；默认 `test-async` 13×2 通过，
完整默认 36/72 回归见提交摘要。未接监督者/管理器重启，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次45：单遍字节恢复错误优先级与字节查询桥](../superpowers/reports/2026-12-17-lean-wal-wave45.md)：
`restoreBytesAux`/`restoreBytesModel` 与 `queryBytesModel`/`lastCompleteResultBytes`
建模 host 单遍字节恢复（visitor 冲突/表满/Ack 错误先于后续扫描错误、尾部截断
退休检查）与 Complete 字节重扫桥（最后匹配忽略 UNKNOWN、缺失 corrupt，与
`queryLog` 一致）。定理 1127 → 1162（+35）；审计 1162 条：54 无、531 仅
`propext`、577 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，
`sorry` 0；锚含冲突优先 `[0,11]`、Ack 回退 `[0,14]`、TableFull `[0,12]`、尾截断
`[1,1,0,1,9,2]`、query `[1,0,1,4]`。未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次44：整段字节解码与 restore/open/attach 桥](../superpowers/reports/2026-12-17-lean-wal-wave44.md)：
`FullFault`/`decodeScan`/`decodeSegmentModel`/`restoreDecoded`/`openLogFromBytesModel`/
`attachLogFromBytesModel` 建模整段字节解码为 `List DecodedRecord`、尾部截断/错误
分类并组合 restore/openWriter/open/attach。定理 1044 → 1127（+83）；审计 1127
条：54 无、527 仅 `propext`、546 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；锚含五类单条 decode、混合记录 used 228/含 Ack
used 165、short/incomplete/checksum/坏序号错误、create 重开 5→6 与 attach 保持。
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次43：scan_segment 短缓冲、WalWriter 访问器与 RequestLog 只读视图](../superpowers/reports/2026-12-17-lean-wal-wave43.md)：
`scanSegmentModel`、`openWriterModel`/`WalWriterModel` 与 `logWatermark`/
`logAcknowledged`/`logState`/`logCompletedEpoch`/`logUsed` 等访问器建模短缓冲
扫描、tail_truncated 零区与只读水位/状态视图。定理 1004 → 1044（+40）；审计
1044 条：46 无、526 仅 `propext`、472 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；本波 5/9/26。未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次42：switch.rs PWSW 双 bank 控制块与原子切换](../superpowers/reports/2026-12-17-lean-wal-wave42.md)：
`SwitchControl`/`encodeSwitchBank`/`readSwitchBank`/`publishSwitchBank`/
`readSwitchControl`/`chooseSwitchActive`/`nextSwitchBank`/`compactAndPublishModel`/
`attachActiveModel` 建模 PWSW 16 B 双 bank、最新代次/撕裂回退、compact→重扫→
原子发布与 attach 选槽 fail-closed。定理 932 → 1004（+72）；审计 1004 条：41
无、517 仅 `propext`、446 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/
native 0，`sorry` 0；锚含两次发布最新胜出、最新撕裂回退、双撕裂 choose none、
代次不增 `[102,1,...]`、attachActive 槽0/槽1/torn `[101]`。未改 Rust，DG-5
不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次41：RequestLog compact_into 段压实生命周期](../superpowers/reports/2026-12-17-lean-wal-wave41.md)：
`payloadReqId`/`tracksPayload`/`compactTracked`/`compactStep`/`compactAux`/
`compactAckScan`/`compactLogModel` 建模源记录跟踪保留（原 epoch/flags）、目标
create 与序号重排、Ack 水位复制与写记录、源不变及小目标 full/badHeader。定理
894 → 932（+38）；审计 932 条：40 无、488 仅 `propext`、404 `propext`+
`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；锚含 header
`[7,5,768]`、9 recs/2 table/`used=530,nextSeq=10`、小目标 11/12、重开水位保留
退休旧 Complete、Unknown flags=1 保留。未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次40：acknowledge 确认水位生命周期](../superpowers/reports/2026-12-17-lean-wal-wave40.md)：
`logAcknowledge`/`removeBelowAux`/`unresolvedBelow` 建模 `acknowledge` 的零
cookie/回退/相等空操作、未结算原子拒绝、16 客户端表满、先追加 Ack 再更新水位
回收、append full/seq 耗尽保留状态与重开一致性。定理 871 → 894（+23）；审计
894 条：40 无、458 仅 `propext`、396 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；锚含回收 `([1],0,4,225,5,1)`、新 cookie 后
admit Retired、full/seq 耗尽错误 11/12、`restoreModel` 重开 `(0,[(9,2)],1)`。
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次39：RequestLog open/create/attach 生命周期](../superpowers/reports/2026-12-17-lean-wal-wave39.md)：
`createLogModel`/`openLogModel`/`attachLogModel` 与 `publishEpochChecked` 建模
format→Instance→段头代次、单调代次发布与 u32 溢出拒绝、full 保留状态、attach
不发布。定理 843 → 871（+28）；审计 871 条：39 无、444 仅 `propext`、388
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；锚含
create `[0,5,84,2,256,1,5,2,84,5,0]`、open 6→7、attach `[0,5,256,2,1,84,2]`。
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次38：RequestLog 实时请求 API 状态机](../superpowers/reports/2026-12-17-lean-wal-wave38.md)：
`RqLog`/`logAdmit`/`logEffect`/`logComplete`/`logUnknown`/`queryLog` 建模
`requests.rs` 实时 API 的状态检查、`appendModelCap` 真实追加、追加失败保留内存、
effect 幂等、Query 最后匹配与 corrupt。定理 808 → 843（+35）；审计 843 条：39
无、425 仅 `propext`、379 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/
native 0，`sorry` 0；锚含生命周期 used/nextSeq 56/2→115/3→177/4、重复 effect
不增长、满表/Retired/wal full 与 seq 耗尽部分写 `(12,56,true,0,0,2048)`。未改
Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次37：精确记录字段解码与错误分类](../superpowers/reports/2026-12-17-lean-wal-wave37.md)：
`DecodeFault`/`DecodedRecord`/`parseRecordExact` 建模 `parse_record` 的字段提取与
精确错误优先级（badMagic/badVersion/badKind/badHeader/tooLarge/incomplete/checksum），
五种负载编码精确往返并与旧 `parseRecord` 对齐。定理 760 → 808（+48）；审计 808
条：39 无、390 仅 `propext`、379 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；错误 tag badMagic 2…checksum 7、形状错误 5。
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-17 [DG-5 WAL Lean 波次36：请求表精确重建与确认水位恢复模型](../superpowers/reports/2026-12-17-lean-wal-wave36.md)：
`applyRqRecord`/`recordRqAck`/`retireAux`/`restoreModel` 建模 `requests.rs`
记录级恢复的精确错误分类、16 项请求表满、Result flags/代次覆盖与确认水位
回退检查。定理 697 → 760（+63）；审计 760 条：39 无、370 仅 `propext`、351
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；锚含
完整生命周期 `(1, some (7, some 13, some 2, 2), 0, 1)`、Ack 回收
`(0, [(9,2)], 1)`、16/17 条 Admit 的 `tableFull` 错误 2。未改 Rust，
DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次35：校验和尾零区的重开-发布代次生命周期](../superpowers/reports/2026-12-15-lean-wal-wave35.md)：
`openSegment_torn_checksum_zero_publish_reopen`（`checksum`+零尾重开后发布
`Instance`、更新段头代次、再重开 `next+1`）与
`openSegment_torn_checksum_zero_publish_full`（剩余容量 < 52 B 发布被 `.full`
拒绝）。定理 695 → 697（+2）；审计 697 条：36 无、312 仅 `propext`、349
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；锚含
96 B 段 `((5,96), some (2,84,96))`、80 B 段 `.full` 错误码 2。未改 Rust，
DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次34：撕裂尾上的重开-发布代次生命周期](../superpowers/reports/2026-12-15-lean-wal-wave34.md)：
`openSegment_torn_incomplete_publish_reopen`（`incomplete` 尾重开后追加
`Instance`、`setEpochModel` 更新段头、再重开 `next+1`）与
`openSegment_torn_incomplete_publish_full`（剩余容量 < 52 B 时发布 `Instance`
被 `.full` 拒绝且无部分写）。定理 693 → 695（+2）；审计 695 条：36 无、312 仅
`propext`、347 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，
`sorry` 0；锚含 96 B 段 `((5,96), some (2,84,96))`、80 B 段 `.full` 错误码 2。
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次33：撕裂尾恢复稳定性与短尾剩余容量](../superpowers/reports/2026-12-15-lean-wal-wave33.md)：
`openSegment_ok_canon_tail_stable`（撕裂尾重开幂等）、
`openSegment_short_tail_recovered_append_full` 与
`format_appendCap_torn_short_tail_append_full`（短尾重开后剩余容量 < 40 B，
追加返回 `.full` 且不写部分记录）。定理 690 → 693（+3）；审计 693 条：36 无、
312 仅 `propext`、345 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/
native 0，`sorry` 0；锚含二次重开 `(1,32,66)`、短尾追加 `.full` 错误码 2 与
`appendAllCap = none`。未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次32：容量感知拒绝后的重开与扫描](../superpowers/reports/2026-12-15-lean-wal-wave32.md)：
`pairFrom_append_single`；`format_appendCapTry_reject_tooLarge_reopen`/
`_payloadError_reopen`（拒绝不改状态，前缀仍可重开）、
`format_appendCapTry_reject_full_scan`（`.full` 拒绝后容量内扫描不变）、
`format_appendCapTry_reject_seqExhausted_reopen`（序号耗尽部分写后重开
`.err .badHeader`）。定理 685 → 690（+5）；审计 690 条：36 无、312 仅
`propext`、342 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，
`sorry` 0；锚含 tooLarge 重开 `(2,84,200)`、payloadError `(84,2,200,3)`、full
`(132,3,200,2)` 与扫描 `(2,100,some 2,false)`。未改 Rust，DG-5 不关闭、
7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次31：跨带后缀段与撕裂尾的实例代次更新](../superpowers/reports/2026-12-15-lean-wal-wave31.md)：
`setEpochModel_open_canon_suffix`/`setEpochModel_torn_short_tail_reopen`
（带后缀规范段与短撕裂尾段原地更新段头后代次相关重开）、
`format_appendCap_setEpoch_reopen`/`_cons_next` 与
`format_appendCap_torn_short_tail_setEpoch_reopen`（format→追加→更新代次→
重开）、`setEpochModel_canon_suffix_scan`（更新后容量内记录区扫描）。
定理 679 → 685（+6）；审计 685 条：36 无、312 仅 `propext`、337
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；
锚含 `setEpochModel 5` → `(5,192,194)`、重开 `(3,132,194)`、扫描
`(2,100,some 2,false)`、短尾更新 `(1,32,66)`、format 生命周期 `(5,200)`。
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次30：容量内撕裂尾部与带后缀段重开](../superpowers/reports/2026-12-15-lean-wal-wave30.md)：
`openSegment_ok_canon_tail`（容量内撕裂尾：记录前缀 + 零尾 + 后缀保留）、
`openSegment_ok_canon_short_tail`/`_incomplete_tail`/`_checksum_zero_tail`、
`openSegment_badTail_junk`（非 magic 尾 fail-closed）、
`format_appendCap_torn_short_tail_reopen`/`_cons_next`（format→追加后的
撕裂尾重开）。定理 670 → 679（+9）；审计 679 条：36 无、312 仅 `propext`、
331 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；
锚含 64 B 段短尾+后缀重开 `(1,32,66)`、重开后扫描 `(0,0,none,false)`、
badMagic 错误码 1、164 B 段 2 记录+短尾重开 `(3,132,166)`、format→
`appendAllCap 164 psTwo` `(132,3,166)`。未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次29：容量感知拒绝路径与 format 拒绝生命周期](../superpowers/reports/2026-12-15-lean-wal-wave29.md)：
`appendAllCapTry`（独立 capacity 的拒绝模型）、`appendAllCapTry_none_iff`/
`appendAllCap_none_iff_try`、`appendAllCapTry_append_success`/
`appendAllCapTry_reject_after_success` 与四类具体拒绝（tooLarge/full/
payloadError/seqExhausted）；`format_appendCapTry_success` 把成功追加接入
`appendAllCap` 与重开，`format_appendCapTry_reject_full` 证 `.full` 拒绝保留
成功前缀状态且该缓冲仍可重开（后缀保留）。定理 658 → 670（+12）；审计 670 条：
36 无、312 仅 `propext`、322 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；锚含 200 B 缓冲 cap 192 `appendAllCapTry` 成功
`(132,3,200,0)`、`[instance, 120 B Effect]` `.full` `(84,2,200,2)`、242 B 后缀
保留 `(84,2,242,2)`、拒绝后重开 `(2,84,200)`。仅 `.full` 配前缀重开；损坏/
截断尾部未组合；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次28：带后缀段的重开与容量感知 format 生命周期](../superpowers/reports/2026-12-15-lean-wal-wave28.md)：
`openSegment_ok_canon_suffix`（带后缀规范段重开）、`format_appendCap_state`、
`format_appendCap_scan`、`format_appendCap_reopen` 与
`format_appendCap_reopen_cons_next`（format→容量感知追加→扫描/重开，后缀保留
且非空列表 next=`1+(p::qs).length`）。定理 653 → 658（+5）；审计 658 条：
36 无、308 仅 `propext`、314 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；锚含 200 B 缓冲 cap 192 追加 `(132,3,200)`、
重开 `(3,132,200)`、记录区扫描 `(2,100,some 2,false)`。拒绝路径未接入
appendAllCap；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次27：容量参数化追加与缓冲后缀保留](../superpowers/reports/2026-12-15-lean-wal-wave27.md)：
`appendModelCap`/`appendAllCap` 以独立 `capacity` 作容量上界（与 host
`WalWriter::append` 一致），`writeRecord_suffix`/`writeRecord_encodeMany_suffix`
保留容量外后缀，`appendModelCap_eq` 证明与旧模型在缓冲长度=容量时一致；另含
五条分支规范、`appendAllCap_state`、`appendAllCap_scan`/`_valid_scan`。
定理 642 → 653（+11）；审计 653 条：36 无、308 仅 `propext`、309
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；
锚含 200 B 缓冲 `appendAllCap 192 psTwo` → `(132,3,200)`、242 B 缓冲 60 B
Effect 在 cap 192 → `none` 而旧 `appendAll` → `(200,3,242)`。未与 format/open
组合；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次26：具体拒绝分支与重开序号计算](../superpowers/reports/2026-12-15-lean-wal-wave26.md)：
四类拒绝推论 `appendAllTry_reject_tooLarge`/`_full`/`_payloadError`/
`_seqExhausted`（前两类与负载错保持前缀状态，序号耗尽写记录后 `nextSeq` 不变）；
`appendSeq_lastUniv_pairFrom_nil`/`_cons` 与 `format_append_reopen_cons_next`
（空列表 next=1，非空 next=`1+(p::qs).length`）。定理 635 → 642（+7）；审计
642 条：36 无、302 仅 `propext`、304 `propext`+`Quot.sound`，
`Classical.choice`/`sorryAx`/native 0，`sorry` 0；锚含 format 状态
tooLarge `(84,2,192,1)`、full `(84,2,192,2)`、appendSeq 空 `some 1`、`psTwo`
`some 3`。未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次25：原地更新段头实例代次](../superpowers/reports/2026-12-15-lean-wal-wave25.md)：
`setEpochModel` 建模 `WalWriter::set_instance_epoch`；`recordArea_drop_take`
（构造性归纳，修复初版 `List.drop_take` 引入的 `Classical.choice`）、
`recordArea_setEpochModel`、`setEpochModel_err`/`_ok`、
`parseHeader_setEpochModel`、`setEpochModel_open_canon`（规范段更新后
重开 next/used 不变）。定理 629 → 635（+6）；审计 635 条：36 无、297 仅
`propext`、302 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，
`sorry` 0；锚含 epoch 4→5 `(5,192,192)`、重开 `(3,132,192)`、记录区 160、
40 B 缓冲 `none`。`instance` 负载联动与损坏尾部未建模；未改 Rust，DG-5 不关闭、
7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次24：超容量缓冲后缀与 format→追加→重开](../superpowers/reports/2026-12-15-lean-wal-wave24.md)：
`formattedBytes_take`/`recordArea_formatted`/`formattedBytes_length_ge`、
`parseHeader_formatted_ge`/`formatModel_ok_ge`/`format_open_scan_ge`（缓冲大于
声明容量时后缀保留、只处理容量前缀）；`format_append_state` 与
`format_append_reopen`（format 后追加合法 ps 的规范形与重开 next/used）。
定理 621 → 629（+8）；审计 629 条：36 无、294 仅 `propext`、299
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；
锚含 200 B 缓冲 format `(32,1,200)`/open `(1,32,200)`、format→追加 psTwo→重开
`(3,132,192)`。`appendModel` 仍以缓冲长度为容量；未改 Rust，DG-5 不关闭、
7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次23：format、连续追加与扫描生命周期](../superpowers/reports/2026-12-15-lean-wal-wave23.md)：
`formattedBytes`/`formatModel` 建模 `WalWriter::format`（容量校验、清零、写段头、
`used=32,nextSeq=1`）；`formattedBytes_eq`/`_length`、`formatModel_badCapacity`/
`_ok`、`parseHeader_formatted`、`format_open_scan`（重开返回 `(1,32)`）与
`format_append_scan`（格式化状态追加合法 ps 后记录区扫描 `ps.length`/
`sumPayloads`/`lastUniv (pairFrom 1 ps)`）。定理 614 → 621（+7）；审计 621 条：
36 无、294 仅 `propext`、291 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；锚含 format `(32,1,192)`、open `(1,32,192)`、
追加扫描 `(2,100,some 2,false)`、100 B 缓冲 `none`。缓冲大于声明容量未组合；
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次22：连续追加的拒绝路径](../superpowers/reports/2026-12-15-lean-wal-wave22.md)：
新增 `appendAllTry`（返回 `(状态, Option AppendError)`）及 7 条定理：
`appendAllTry_cons_ok`/`_cons_err`、`appendAllTry_none_iff`、
`appendAll_none_iff_try`、`appendAll_append`（拼接分解）、
`appendAllTry_append_success` 与 `appendAllTry_reject_after_success`（成功前缀
后首条拒绝的状态/错误与 `appendAll=none`）。定理 607 → 614（+7）；审计 614 条：
36 无、292 仅 `propext`、286 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；锚含成功 `(100,12,400,0)`、tooLarge
`(52,11,400,1)`、full `(52,11,400,2)`、badHeader `(0,10,400,3)`、空列表
成功。拒绝未限制到前缀规范状态；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次21：重开段与前缀规范状态的桥接](../superpowers/reports/2026-12-15-lean-wal-wave21.md)：
`parseHeader_encode_prefix`（编码段头追加 rest 仍解析回原 h）、
`recordArea_append_canon`、`openSegment_ok_canon`（规范段上
`openSegmentModel` 返回 next/used=32+totalOf 且缓冲不变）与
`reopen_append_scan`（重开状态连续追加合法 ps 后记录区扫描
`rs ++ pairFrom next ps`）。定理 603 → 607（+4）；审计 607 条：36 无、
286 仅 `propext`、285 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/
native 0，`sorry` 0；锚含 `h21={0x1122,4,192}` 段重开 `(3,132,192)`、
追加 `(.ack 9 8)` → `(180,4,192)`、扫描 `(3,148,some 3,false)`。
缓冲大于声明容量与尾部截断清理未组合；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次20：段头前缀下的规范状态与连续追加](../superpowers/reports/2026-12-15-lean-wal-wave20.md)：
把规范状态推广到保留任意前缀 `pre`（段头）：`writeRecord_prefix`/
`writeRecord_prefix_encodeMany`、`append_many_state_pre`、`appendAll_state_pre`
（bytes 为 `pre ++ encodeMany ...`、used 含前缀长度）、`appendAll_scan_pre` 与
`appendAll_valid_scan_pre`（扫描 `bytes.drop pre.length`）。定理 597 → 603（+6）；
审计 603 条：36 无、286 仅 `propext`、281 `propext`+`Quot.sound`，
`Classical.choice`/`sorryAx`/native 0，`sorry` 0；锚含 32 B 前缀 + rec3 状态
（used=188, nextSeq=7）追加 `(.ack 9 7)` → `(236,8,288)`、按前缀取记录区扫描
`(4,204,some 7,false)`。段头尚未接入 `openSegmentModel`；未改 Rust，DG-5 不关闭、
7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次19：payload 级有效性消解追加与扫描前提](../superpowers/reports/2026-12-15-lean-wal-wave19.md)：
引入 `payloadValid`（长度/数据字节/ack 非零等字段约束）并推出
`shapeValid_encode_append`、`payloadError_none_of_valid`、
`parseRecord_encode_valid_append`；`appendAll_valid_scan`（空日志只凭
`flags ≤ 1`+逐条 `payloadValid`+容量+序号上界得到扫描计数/末序号）与
`appendAll_valid_state_scan`（任意合法递增前缀 + 附加段，`hpw` 用
`List.pairwise_append` 合成）。定理 591 → 597（+6）；审计 597 条：36 无、
286 仅 `propext`、275 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/
native 0，`sorry` 0；锚含 `flags=1` 追加 `some (100,12,400)`、`flags=2`
拒绝 `none`、`[.ack 0 5]` 拒绝、`[.ack 5 5]` → `some (48,11,400)`。
`payloadValid` 未与 host 字节来源做机器细化；前缀损坏尾部与部分拒绝中间态
未覆盖；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-15 [DG-5 WAL Lean 波次18：连续 N 次追加与最终扫描](../superpowers/reports/2026-12-15-lean-wal-wave18.md)：
把波次17 的单次 append 推广到任意 N 次：`pairFrom`/`sumPayloads` 配对连续
序号并累计字节，`appendAll` 递归执行 `appendModel`（首个拒绝即停止），
`appendAll_state` 归纳证明每步保持规范形（bytes/used/nextSeq），
`appendAll_scan` 与 `appendAll_fresh_scan` 证明退出后全量扫描记录数为
`rs.length + ps.length`、空日志版由 `pairwise_pairFrom` 自动消解 `hpw`；
另有 `encodeMany_append`/`totalOf_append`/`pairFrom_length`/`totalOf_pairFrom`/
`pairFrom_fst_ge`/`pairFrom_fst_lt`/`pairwise_pairFrom`/`lastUniv_pairFrom`
引理。定理 580 → 591（+11）；审计 591 条：36 无、285 仅 `propext`、
270 `propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；
锚含空日志 400 B（nextSeq=10）追加 `[.instance 3 4, .ack 9 7]` →
`(used=100, nextSeq=12, len=400)`、扫描 `(2,100,some 11,false)`、5000 B 与
340 B Effect 余量不足均 `none`。`hparse` 仍由调用方提供；规范状态假定零尾；
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-11 [DG-5 WAL Lean 波次17：append 与 N 条记录扫描的状态级集成](../superpowers/reports/2026-12-11-lean-wal-wave17.md)：
把波次12 的 `append` 接到波次15/16 的多记录扫描：`writeRecord_encodeMany`
（在 `used` 处写入一条、保留前缀与零尾）、`append_many_state`（规范状态上
`append` 成功的 bytes/used/nextSeq）、`append_scan_step`（append 后全新扫描
多计一条：`records=N+1`、`lastSeq=some nextSeq`、`tail=false`），另有
`length_encodeMany`/`encodeMany_append_single`/`lastUniv_append_single`/
`totalOf_append_single` 列表代数引理。定理 573 → 580（+7）；审计 580 条：
36 无、280 仅 `propext`、264 `propext`+`Quot.sound`，`Classical.choice`/
`sorryAx`/native 0，`sorry` 0；锚含三记录规范状态（156 B，nextSeq=7）append
`(.ack 9 7)` → `(7,204,8)`、新缓冲扫描 `(4,204,some 7,false)`、5000 B Effect
→ tooLarge(1)。`hparse`/`hpw`/`payloadError=none` 由调用方提供；只证单次
append；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-10 [DG-5 WAL Lean 波次16：N 条记录后的任意尾部与逐记录拒绝](../superpowers/reports/2026-12-10-lean-wal-wave16.md)：
把“记录前缀 + 任意尾部”解耦：`scanAux_encodeMany_gen`/`_none_gen` 把扫描
任意 N 条记录 + 任意尾部归约为在累计状态上扫描该尾部；`_badTail`（err
badMagic）、`_shortTail`/`_incompleteTail`（tail=true）、
`_checksumZeroTail`/`_checksumBadTail`（零后缀接受/非零后缀 err checksum）、
`_visit`/`_badSequence`（逐记录访问器/序号拒绝）。定理 564 → 573（+9）；
审计 573 条：36 无、277 仅 `propext`、260 `propext`+`Quot.sound`，
`Classical.choice`/`sorryAx`/native 0，`sorry` 0；锚含三条记录（156 B）后
`1::39*0` → badMagic(1)、`[1]` → `(3,156,some 5,true)`、20 B 零尾 →
`(3,156,some 5,false)`、访问器拒绝 → visit(4)。尾部判决以 `classify`
前提陈述、`checksum` 尾不建模 CRC 计算；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-10 [DG-5 WAL Lean 波次15：任意 N 条递增记录的扫描归纳](../superpowers/reports/2026-12-10-lean-wal-wave15.md)：
把波次14 的双记录推广为任意 N 条严格递增记录：`scanAux_encodeMany_some`（累积
状态，已有 `last=some b`）、`_none`（初始 `last=None`）、`_zero`（0/0 全量）与
`_valid_zero`（逐条 parse 前提由 encoder 有效性 + `parseRecord_encode_append`
消解）。结果为 `records`/`used` 累计、`lastSeq` 为末条序号、`tail=false`。
定理 560 → 564（+4）；审计 564 条：36 无、277 仅 `propext`、251
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；
锚含三条记录 `(3,156,some 5,false)`、累积 `(10,166,some 5,false)`、序号不递增
badSequence(2)。仅全零/空尾；N 条后的损坏/短尾由波次14 代表；真实扇区/`fsync`、
服务身份/epoch 未建模；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-10 [DG-5 WAL Lean 波次14：多记录扫描与损坏/截断尾部](../superpowers/reports/2026-12-10-lean-wal-wave14.md)：
波次13 只覆盖“一条记录 + 零尾”。本波新增 `allZero_encode_append` 与
`classify_encode_append`（记录 + 任意后缀非全零、解析后分类为 `.parsed`），
`scanAux_encode_two_zero`（两条记录 + 零尾：records=2、
used=(40+payloadLen p1)+(40+payloadLen p2)、last=seq2、tail=false，要求
seq1 < seq2），以及 `scanAux_encode_badTail`（记录后非零非 magic 尾部 →
`.err .badMagic`）与 `scanAux_encode_shortTail`（短非零尾部 → `tail=true`）。
定理 555 → 560（+5）；审计 560 条：36 无、277 仅 `propext`、247
`propext`+`Quot.sound`，`Classical.choice`/`sorryAx`/native 0，`sorry` 0；
`#eval` 锚含两条记录 (2,108,some 2,false)、`1::39*0` 尾部 badMagic(1)、
`[1]` 尾部 (1,52,some 1,true) 与序号倒退 badSequence(2)。任意 N 条记录由
归纳重复、真实扇区/`fsync`、服务身份/epoch 未建模；未改 Rust，DG-5 不关闭、
7-G 不勾选。

2026-12-10 [DG-5 WAL Lean 波次13：追加尾部解析与单记录扫描](../superpowers/reports/2026-12-10-lean-wal-wave13.md)：
波次11 的 `parseRecord_encode` 只覆盖恰好一条记录，波次12 的 `append_ok_tail`
只给字节形状。本波补 `headerValid_encode_append` 与五种 `shapeValid_*_append`、
`parseRecord_encode_append`（`parse_record` 忽略尾部后缀）、
`classify_parsed_of`/`allZero_encode_zeros`/`scanAux_encode_zero`（记录 + 全零
未写区精确计一条）与 `append_ok_parse`。同时修复波次11 起 22 条
`[propext, Classical.choice, Quot.sound]` 审计：用 `decide`/`rw` 与
`nat_eq_beq`/`nat_ne_beq` 重写 Bool 收尾（原 `simp` 经 `BEq`/`ReflBEq` 引入
choice），`allZero` 改用 `cons_head_tail` + 首字节证明。定理 539 → 555（+16）；
审计 555 条：36 无、277 仅 `propext`、242 `propext`+`Quot.sound`，
`Classical.choice`/`sorryAx`/native 0，`sorry` 0；`#eval` 锚含非零后缀解析
(52,1)、记录 + 零尾扫描 (1,52,some 1,false) 与 Effect (1,59,some 7,false)。
非零尾随字节的 fail-closed、多记录累积扫描、真实扇区/`fsync`、服务
身份/epoch 未建模；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-10 [DG-5 WAL Lean 波次12：WalWriter::append 容量、错误与状态更新](../superpowers/reports/2026-12-10-lean-wal-wave12.md)：
把 host `WalWriter::append` 的分支与状态更新纳入模型：`WriterState`
(`bytes`/`used`/`nextSeq`)、`writeRecord`（前缀保持、尾部记录 + 旧后缀）、
`payloadError`（flags/Effect/Result 数据/Ack 零值）与 `appendModel`（负载长上限→
容量→编码校验→写入→`used`/`next_seq` 更新）。证明写入的 take/drop/长度、
`append_tooLarge/full/payloadError` 错误不改状态、`append_ok_spec` 与状态投影、
`append_ok_prefix`、`append_ok_tail` 及序号单调；`append_seqExhausted` 复刻 host
在 `nextSeq = u64Max` 时**先写后错**的部分写状态（记录已写、`used` 已推进、
`nextSeq` 不变）。定理 516 → 539（+23）；34 无公理、276 仅 `propext`、217
`propext`+`Quot.sound`，无 `Classical.choice`/`sorryAx`/native，`sorry` 0；
`#eval` 锚覆盖成功（seq=1/used=92/next=2）、Full、Effect 数据超限、Ack 零值、
flags=2 与 `u64Max` 部分写的 used=92。追加尾部扫描（带后缀的 `parseRecord`/
`scanAux`）、真实扇区/`fsync`、服务身份/epoch 重编码未建模；未改 Rust，DG-5
不关闭、7-G 不勾选。

（波次13 更正：本条的“无 Classical.choice”与分类计数（34/276/217=527）漏计了
12 条 `Classical.choice` 依赖；波次13 重写后为 36/277/242（555 条），choice 0。）

2026-12-10 [DG-5 WAL Lean 波次11：记录编码器与五种负载往返](../superpowers/reports/2026-12-10-lean-wal-wave11.md)：
波次10 只覆盖段头编解码，记录层仅有解码。本波把 host `encode_record` 与五种
`WalPayload` 布局纳入模型：`RecPayload` + `bodyBytes`/`payloadLen`/`clientCookie`
生成 40 B 记录头（magic/版本/kind/flags/负载长/seq/epoch/4 零/cookie）、
CRC32C(header+4 零+负载) 与负载；证明 header 与记录两层的逐字段读回、`take 36`、
`drop 40`、offset 36 存储 CRC、`recordCrcOk_encode`、`headerValid_encode` 与五种
`shapeValid_*`，并给出 `parseRecord_encode`（返回 `.ok (40 + payloadLen p) seq`）
及五种负载推论。定理 465 → 516（+51）；34 无公理、261 仅 `propext`、209
`propext`+`Quot.sound`，无 `Classical.choice`/`sorryAx`/native，`sorry` 0；
`#eval` 锚覆盖五种负载往返（52/56/59/63/48）、清零 CRC 的 `checksum` 与
flags=2 的 `.other`。`WalWriter::append` 的容量/used/next_seq 与字节落盘、服务
身份/epoch 重编码、扇区原子性与 `fsync` 未建模；未改 Rust，DG-5 不关闭、
7-G 不勾选。

（波次13 更正：本条的“无 Classical.choice”与分类计数（34/261/209=504）漏计了
12 条 `Classical.choice` 依赖；波次13 重写后为 36/277/242（555 条），choice 0。）

2026-12-10 [DG-5 WAL Lean 波次10：CRC32C 实现与段头编码往返](../superpowers/reports/2026-12-10-lean-wal-wave10.md)：
波次8–9 以 oracle 接受记录/段头校验判决，本波按 host `recovery.rs::crc32c` 建模
位级 Castagnoli CRC（初值全 1、逐字节异或、每字节 8 次反射多项式步骤、末尾取反），
新增 `segmentHeaderCrcOk`/`recordCrcOk` 真实判决与 `encodeSegmentHeader`
（magic/版本/头长/身份/epoch/容量 + 前 28 B CRC）。证明空串 CRC 为 0、
`123456789` → `0xE3069283`、前缀组合 `crcUpdate_append`/`crc32c_append`、字节 < 256
时结果 < 2^32，以及编码长度 32、前 28 B 保持、逐字段读回与
`parseHeader_encode`（编码后用真 CRC 解析回到原 `SegmentHeader`）。定理 436 → 465
（+29）；34 无公理、257 仅 `propext`、174 `propext`+`Quot.sound`，无
`Classical.choice`/`sorryAx`/native，`sorry` 0；`#eval` 锚含 CRC 校验值、编码/解析
往返、损坏字节与清零 CRC 的 `checksum` 拒绝、`recordCrcOk` 拒绝零校验记录。记录
编码器与五种负载字节布局、服务身份匹配/epoch 重编码、扇区原子性与 `fsync` 未建模；
未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-09 [DG-5 监督者重启预算 Lean 模型](../superpowers/reports/2026-12-09-lean-supervisor-restart.md)：
`prima-runtime/src/recovery/supervisor.rs` 的重启策略此前只有 host 单测。新增
`Formal.Supervisor`（36 条定理）：`Policy.new`/`delayOf` 建模退避（base ≤ delay ≤
max、单调、31 次后不翻倍），`Supervisor.onFailure` 按截止期限→预算→epoch→重启
顺序决策，`onFailure_exhaustive` 覆盖全部出口；`onFailure_epoch_ge/_gt_of_restart/
_le_max`、`onFailure_restarts_le` 证明 epoch 单调有界、计数不越预算；
`onFailure_giveUp_when_restarts_spent/_when_epoch_exhausted` 证明耗尽后任何失败只
放弃；`runFailures_budget` 证明任意失败串的已执行重启加剩余预算不超过
`max_restarts`，不存在无限重启。定理 36：8 无公理、18 仅 `propext`、10
`propext`+`Quot.sound`，无 `Classical.choice`/`sorryAx`/native，`sorry` 0；`#eval`
锚逐条复现 host 单测（退避 10/20/25、期限 100 ms、成功重置、epoch 耗尽、六次失败
只重启 3 次）。同时把 `RecoveryWAL` 与本模块加入 `scripts/ci.py` 的 formal 组，
修复 WAL 380 条公理审计此前不在 CI 显式列表的问题。模型只覆盖纯策略，不创建
Task/持段/接内核；`u32` 饱和乘法用 `Nat`+`min(max)` 表达；真实监督启动、段迁移、
崩溃注入与 7-G 恢复仍未做，DG-5 不关闭、7-G 不勾选。

2026-12-09 [DG-5 WAL Lean 波次9：32 B 段头解析与 `open` 段头尺寸更正](../superpowers/reports/2026-12-09-lean-wal-wave9.md)：
波次8 的 `openModel` 把 `WalWriter::open` 的段头偏移写成 40 B；host
`SEGMENT_HEADER_BYTES=32`（40 B 是记录头）。本波更正为
`segmentHeaderBytes=32`/`recordHeaderBytes=40`，`recordArea`/`openModel` 按 32 B
重算并重跑全部波次8 审计与锚（`used` 由 96/40 变为 88/32）。同时新增
`parseHeader` 镜像 `parse_segment_header`（长度、`PWLG`、版本、`header_len`、段头
CRC oracle、`segment_bytes ≥ 32`）与 `openSegmentModel`（段头校验→缓冲长度→
`openModel`），证明 `parseHeader_ok_bounds`、六个段头 fail-closed 出口与组合
`openSegment_spec/ok_spec/used_bounds`；`Fault` 新增 `badVersion`。定理 423 → 436
（+13）；34 无公理、253 仅 `propext`、149 `propext`+`Quot.sound`，无
`Classical.choice`/`sorryAx`/native，`sorry` 0；135 条 `#eval` 锚含段头解码/拒绝与
组合 open 分支。段头 CRC 仍为 oracle，服务身份/epoch 语义与真实扇区/`fsync` 未
建模；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-09 [DG-5 WAL Lean 波次8：字节级尾部丢弃与中部 fail-closed](../superpowers/reports/2026-12-09-lean-wal-wave8.md)：
波次1–7 把日志建模成记录列表，不绑定 `PWLR` 字节。本波把 `recovery.rs::scan` 与
`WalWriter::open` 的字节级控制流纳入模型：`classify` 按 `parse_record` 顺序分类单个
起点，`scanAux` 复刻扫描循环（空区/全零区干净停止；短头、`Incomplete`、尾部校验失败
整体丢弃；bad magic、中部校验失败、序号不递增一律 fail-closed），`openModel` 复刻
容量检查、尾部清零与 `next_seq` 的 checked_add。证明成功解析的总长边界、
`scanAux_empty/zeroTail/short/incomplete/badMagic/other/checksum_zero/checksum_nonzero/
badSequence/visit_false/parsed` 十一个出口、任意记录区的 used/records/last 不变量
（`scanAux_bounds`/`scanAux_progress`），以及 `open` 的 used 界、前缀保持、尾部清零
与 `u64::MAX` 序号耗尽拒绝。定理 380 → 423（+43）；34 无公理、245 仅 `propext`、
144 `propext`+`Quot.sound`，无 `Classical.choice`/`sorryAx`/native，`sorry` 0；`#eval`
锚复现 host 扫描与 open 的关键分支。CRC32C 由 oracle 提供、段头字节与真实扇区
原子性/`fsync` 未建模；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-09 [DG-5 WAL Lean 波次7：确认槽表一致性与数值边界](../superpowers/reports/2026-12-09-lean-wal-wave7.md)：
波次3 起确认水位有函数式 `AckTable` 与 host 16 槽 `recordAck` 两份模型但未桥接。
本波证明 `recordAck` 成功 ⇔ `applyAck` 成功且读数与 `ackOfSlots` 一致，槽表失败
只可能是函数式拒绝或 16 槽已满（`recordAck_agrees`、
`recordAck_none_functional_or_full`）；既有 cookie 槽位不变、新 cookie 落首个空槽、
槽表从不覆盖或清空已占用槽（`recordAck_existing_slot_stable`、
`recordAck_fresh_first_empty`、`recordAck_keeps_cookie_present`）；按日志重放
`foldRecordAck` 与 `applyAcks` 逐步对应，`scanAcks` 可由槽表重放重建
（`scanAcks_eq_applyAcks`、`scanAcks_agrees_slots`）。数值边界：`u64` 续发水位饱和
（`satNext_*`、`resumeWatermarkSat_*`）、追加序号 `checked_add` 耗尽
（`appendSeq_*`）、`open` 的 u32 代次地板（`publishEpochChecked_*`）。定理数
322 → 380（+58）；`-j 1` 单文件检查零错误零警告，`sorry` 0，380 条公理审计与定理
声明一一对应：32 无公理、238 仅 `propext`、110 `propext`+`Quot.sound`，无
`Classical.choice`/`sorryAx`/native。仍是模型证据；缺失 cookie 的 0/1 基数差由
`max … 1` 覆盖，数值边界用 `Nat` 常量表达，槽表无客户端槽位释放路径，
`TableFull` 服务层传播、压实触发、字节级尾部/中部损坏区分、跨进程重启与整机断电
未建模。未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-08 [DG-5 WAL Lean 波次6：请求表槽物理布局](../superpowers/reports/2026-12-08-lean-wal-wave6.md)：
`Formal.RecoveryWAL` 补上波次1–5 登记的槽物理布局缺口，定理数 253 → 325。host 的请求表
是固定数组 `entries: [Option<Entry>; MAX_TRACKED_REQUESTS]`：`admit` 取第一个空槽、
无空槽即 `TableFull`，`apply_record` 重放用同一分配器，`find`/`slot` 返回第一个匹配
下标，`acknowledge` 原地清槽而不移动表项。新增 `Slots`/`toSlots`/`slotAt`/`writeSlot`/
`findSlot`/`freeSlot`/`hasFree`/`usedSlots`/`lookupSlots`/`insertAtFree`/`admitSlots`/
`updateSlots`/`applySlots`/`clearSlots`，并证明：容量与占用（`toSlots_length`、
`usedSlots_toSlots`、`hasFree_toSlots`）、首空槽分配且从不覆盖已占用槽
（`freeSlot_spec`、`insertAtFree_preserves_occupied`）、原地迁移与回收都不移动表项
（`updateSlots_preserves_other`、`findSlot_updateSlots`、`findSlot_clearSlots_other`、
`clearSlots_frees_slot`）、槽模型与列表模型**逐步一致**（`slotsAgree_*`、
`foldl_applySlotsStep_agrees`、`rebuildSlots_agrees`）、重放 fail-closed
（`applySlots_none_of_missing`、`applySlots_table_full`、`admitSlots_foldl_full`）。
可执行锚点：16 条 `Admit` 填满数组、第 17 条使整段重放失败；回收后占用归零且
`hasFree = true`。按项目选项（`autoImplicit=false`、`warningAsError=true`）单文件
`-j 1` 检查零错误零警告，`sorry` 0，322 条公理审计（与定理声明一一对应）仅
`propext`/`Quot.sound`，无
`Classical.choice`/native。沙箱线程配额下 `lake build` 会因 `failed to create thread`
失败，等价验证用 `-j 1`。仍是模型证据而非精化证明；槽下标与 host 数组不声明一一对应
（API 不可观察），`TableFull` 服务层传播、压实触发、确认槽表布局、溢出与真实掉电
未建模；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-08 [DG-5 WAL Lean 波次5：恢复期 fail-closed 与结算迁移对齐](../superpowers/reports/2026-12-08-lean-wal-wave5.md)：
`Formal.RecoveryWAL` 修正波次1–4 相对 host `requests.rs` 的三处偏差，定理数
216 → 253。（1）结算迁移：`complete` 接受 `Admitted` 或 `EffectPending`，`markDone`
原只结算 `effected`/`unknown`，受理后直接完成的日志会重放成 `inProgress`
（`settle_query_from_admitted`）；（2）显式未知：`unknown` 写带 `FLAG_UNKNOWN` 的
`Result` 记录，模型原先无对应构造子、会把显式未知重放成 `complete`——契约禁止的
唯一答案（新增 `Kind.unknown`、`rebuild_unknown_query`、`unknown_requires_effect`、
`settle_after_unknown`）；（3）孤儿记录：`apply_record` 对无 `Admit` 的
`Effect`/`Result` 返回 `Corrupt`，模型原先静默忽略（新增
`orphanFree`/`rebuildChecked`/`restoreStrict`，`foldl_stepChecked` 证明受检重放恰为
良构后缀上的 `rebuild`、否则 `none`，`orphanFree_durablePrefix` 证明良构是前缀性质）。
另登记 `previous_epoch` 只取 `Instance` 记录的差异（`instanceEpoch`、
`lastEpoch_eq_instanceEpoch_of_dominated`、`open_floor_below_result_epoch`）。固定
Lean 4.35.0 `lake build` 26 jobs，`sorry` 0，253 条公理审计仅
`propext`/`Quot.sound`，无 `Classical.choice`/native。仍是模型证据而非精化证明；两处
与 host 的已知差异（`apply_record` 无条件覆盖 `Result`、无 `Instance` 记录时回退段头）
已登记未消除；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-08 [DG-5 WAL Lean 波次4：多 cookie 请求表键重构](../superpowers/reports/2026-12-08-lean-wal-wave4.md)：
`Formal.RecoveryWAL` 的 `Table` 键由裸客户端序号改为完整
`ClientRequestId = (client_cookie, client_seq)`（新增 `ReqId`），波次1–3 的全部
操作按新键原地重写，定理数 191 → 216。修正「同序号即同一请求」的隐含假设：两 cookie
可同时持有同一序号（`two_cookies_same_seq`）；回收、续发水位、确认预检与受理退休
一律按**该表项自己的 cookie** 判定，一个客户端的确认绝不退休或阻塞另一客户端的请求
（`reclaimView_other_cookie`、`ackPrecheck_ignores_other_cookie`、
`resumeWatermark_other_cookie`）；`MAX_TRACKED_REQUESTS = 16` 建模为**全局共享**槽
预算而非按 cookie 配额（`admitBounded_budget_is_global`、
`full_table_rejects_new_cookie`）；cookie `0` 保留（`ackOf_zero_cookie`）；压实为每个
cookie 各写一条 `Ack`。固定 Lean 4.35.0 `lake build` 26 jobs，216 条公理审计仅
`propext`/`Quot.sound`，无 `sorry`/`Classical.choice`。非精化证明；槽的物理布局与
`TableFull` 的服务层传播未建模；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-08 [DG-5 WAL Lean 波次3：双 bank 控制块、恢复一致性与确认原子性](../superpowers/reports/2026-12-08-lean-wal-wave3.md)：
`Formal.RecoveryWAL` 由 108 条增至 191 条，修正波次2 与 DG-5-2d-3f/host 的三处
模型偏差——撕裂控制块不再退回槽 0（双 bank：退回上一已提交银行，两银行不可读则
fail-closed）、恢复时水位内的未结算请求不再被静默回收（`Corrupt` fail-closed）、
续发水位改为 `max(已受理最大序号+1, acknowledged)` 且不小于 1；另补确认原子性
（预检不落段、追加失败不改内存、不部分回收）、16 槽水位表上限与 `open` 的单调实例
代次。固定 Lean 4.35.0 `lake build` 26 jobs，191 条公理审计仅 `propext`/`Quot.sound`，
无 `sorry`/`Classical.choice`。非精化证明，仍是单 cookie 序号视图，未覆盖多 cookie
同表并发；未改 Rust，DG-5 不关闭、7-G 不勾选。

2026-12-06 [FS-R3 / DRV-4 真实盘块服务与跨启动](../superpowers/reports/2026-12-06-redoxfs-block-persistence.md)：
先写入 [Redox 复用评估](../superpowers/specs/2026-12-06-redox-engineering-adoption.md)与
[持久化契约](../superpowers/specs/2026-12-06-redoxfs-block-persistence.md)，在显式 `disk-store`
配置中由独立 BETA Task 持 PCI/MMIO/DMA，Store 经认证共享缓冲使用真实 RedoxFS；每次变更
按数据写→flush→提交头写→flush 应答，失败实例锁止。两轮共 24 次 QEMU 验证 8193 B
跨块写、rename/权限、全新进程读回、四个提交窗口与坏盘/只读盘不改字节；host 三项易失
缓存模型另证写/屏障故障和回执丢失，不能把 cache=none 的 guest 终止等同实机断电。
默认 RAM 配置保留；从数据盘启动、IOMMU、在途 DMA 竞争、受管 Store/WAL 整机恢复及
多应用域块计费未完成，不关闭整个 DG-4/DG-7 或勾选 7-F。默认 72 轮结果见报告。


2026-12-06 [默认 Store/Linux 切换 RedoxFS 与 PVFS 删除](../superpowers/reports/2026-12-06-redoxfs-default-replacement.md)：
承接[稳定发布包核心](../superpowers/reports/2026-12-05-redoxfs-stable-backend.md)，默认 Store、
Linux 本地会话及共享原生/proxy/bulk/WAL 数据面采用 crates.io 0.9.1（格式 8、Prima v1 配置）；
已删除 PVFS 编解码、压实、搬移和适配层。宿主显式生成 LZ4 启动输入，guest 将卷逐块
压缩驻内存并释放暂存映射，再校验挂载；堆为可回收的固定 128 页。V1–V4 各双轮及 Linux Local 11 项双轮差分已取得机器证据；
全工作区 1482/0/1、lint、最后完整调用 36 程序/72 轮及异步/恢复 13 项双轮通过；先前超时与代理基线失败
仍按该报告检查表保留，不能据代码替换关闭 7-F/DG-4。
该报告当时尚缺真实盘；实际块设备写入、flush 与跨 QEMU 重启现由上述 FS-R3/DRV-4
后继补上，实机断电与受管 Store 重启仍未覆盖；继续执行
[迁移计划](../superpowers/plans/2026-12-05-redoxfs-full-replacement.md)。

2026-12-05 [阶段7并行团队批次集成与验收](../superpowers/reports/2026-12-05-stage7-parallel-batch.md)：
7 轨并行（DG-3/DG-4/DG-5/7-G/DRV-3/G6/Lean）；最终只读复核发现并修复 PWSW 撕裂
回槽 0（双 bank 32 B/previous）与实例 epoch 非单调；host 1476/0/1、lint、TCB、
QEMU `test-async` 13×2、`test-blk` 两轮、默认 36/72、Lean 108 定理均通过；
九轨退出均未勾选。

2026-12-05 [DG-5 Store WAL 接线与重连续发](../superpowers/reports/2026-12-05-dg5-store-wal-wiring.md)：
Store 26 页段改为 staging + **双 bank 32 B PWSW**（active/previous/generation/CRC32C）
+ 两个 40960 B WAL 槽；恢复会话按控制块选槽，单 bank 撕裂回退另一有效 bank，二者无效
fail-closed；`RequestLog::open` 强制实例 epoch 单调；近满预压实、`Wal(Full)` 后压实+
原子发布同序号重试；OPEN_RECOVERY 返回持久水位，CONFIRM 先落 Ack；客户端重连后旧序号
`NotFound`/`Retired`。host 19 项；QEMU `test-async` 13 cases × 2 轮 PASS（会话级；
WAL 持久性由 host attach/open 与同启动重启负例证明）。DG-5 不关闭、7-G 不勾选。

2026-12-05 [DG-4 后端接口、PVFS 适配与 NodeId 宽化](../superpowers/reports/2026-12-05-dg4-backend-host-report.md)：
`FileBackend`/`BackendFiles` 与 `NodeId u32`/`BackendObjectId u64`；PVFS 适配、
lookup/truncate 扩展、block 形状与 RedoxFS 映射契约；`node()` 按 PVFS 槽范围收紧，
`into_backend` 在有未关闭 OFD 时拒绝，目录错误对齐 `BadHandle`。host 9/16/5/14 项；
Store 接线、真实磁盘、持久化/fsync 未做，DG-4 不关闭、7-F 不勾选。

2026-12-05 [DG-3 网络配额服务与块适配](../superpowers/reports/2026-12-05-dg3-network-quota-service.md)：
原生网络服务 opt-in 按域线字节/报文配额（默认关闭），块 `admit_block`/`settle_block`，
[域槽回收复用](../superpowers/reports/2026-12-05-dg3-domain-slot-reuse.md) 修正 16/32 域
累计表满，[默认退出语义](../superpowers/reports/2026-12-05-dg3-network-default-exit.md)
保证配额禁用路径不变；host 11+6+4 项、prima-user 31。无内核完成点/QEMU 计量，
7-C 不勾选。

2026-12-05 [7-G 监督者执行器与内核启动证据](../superpowers/reports/2026-12-05-dg5-supervisor-boot-wiring.md)：
`SupervisorHost`/`SupervisorLoop` 执行器 + feature-gated 内核销毁副本/回发凭据与 8 页栈；
kernel 635 测试与 feature clippy 通过；4b-1 真实启动接线补丁清单待 lead 落地，7-G 不勾选。

2026-12-05 [DRV-3 只读/故障/超时/复位矩阵](../superpowers/reports/2026-12-05-drv3-matrix.md) 与
[IRQ/多请求](../superpowers/reports/2026-12-05-drv3-matrix-irq-multi.md)：真实写/flush
准入拒绝、越界写故障、确定性超时、复位旧完成拒绝；IRQ 有界唤醒、深度 2 队列与
`BlockService` 形状。host 8 项；QEMU `test-blk` 两轮 PASS，稳定行 `BLK|multi=1;req=2`、
`BLK|irq=1;iok=1`，设备/时序动态量移入不参与逐字节比较的 `BLKDIAG|`；真实只读盘调用、
块服务/RedoxFS 未做，DRV-3/DG-7 不关闭、7-F 不勾选。

2026-12-05 [G6 按类/resume/lock 包装与冒烟诊断](../superpowers/reports/2026-12-05-g6-baseline-resume-smoke.md)：
`--class`/`--resume`/`--wait-lock`、逐类 manifest 与源变化守卫；N1 实际 QEMU 两轮因采集
期间源变化被判不合格，仅诊断。未采干净 runner/未冻结门槛，7-0 不勾选。

2026-12-05 [DG-5 WAL Lean 模型扩展](../superpowers/reports/2026-12-05-lean-wal-recovery.md)：
`RecoveryWAL` 现 108 条定理，新增 `KIND_ACK` 持久水位、PWSW 两槽/撕裂/attach 与切换
崩溃前缀；108 条公理审计仅 `propext`/`Quot.sound`，无 `sorry`/`Classical.choice`。
非精化证明，DG-5 不关闭、7-G 不勾选。

2026-12-05 [DG-5 WAL 确认持久化、原子段切换与崩溃窗口（host 片）](../superpowers/reports/2026-12-05-dg5-wal-ack-crash-window.md)：
`KIND_ACK=5` 把确认水位写入 WAL，`attach/open` 与压实重建后旧 id 仍 `Retired`/`NotFound`；
`PWSW` 两槽控制块在目标段完整重扫后才发布，撕裂退回旧槽；15 项崩溃窗口 host 反例。
未接服务、跨进程重启与整机断电，QEMU 未跑；DG-5 不关闭、7-G 不勾选。

2026-12-05 [7-G 监督者状态机与管理器重启接线（host 片）](../superpowers/reports/2026-12-05-dg5-supervisor-restart-host.md)：
`ManagerSupervisor` 复用 5 次/10 ms 起翻倍/10 s 预算，死亡→销毁旧组→发布新 epoch；
就绪前反复崩溃消耗预算，spawn 失败与组销毁失败有界停止；8 项 host 测试，`service-group`
关闭时零新增代码，默认镜像事件不变。无监督 Task 内核启动、段所有权迁移、真实 Store
重启与 QEMU 注入；7-G 不勾选。

2026-12-05 [DG-3 磁盘/网络 I/O 配额 host 模型](../superpowers/reports/2026-12-05-dg3-io-quota-host-model.md)：
`prima-runtime::device::IoQuotaLedger` 按域快照磁盘字节/请求数与网络线字节/报文四维，
局部 `DomainExhausted` 与全局 `FailStopped` 分离，短完成按 actual 结算、转移守恒、
异常回收不二次退费；10 项 host 反例。无内核完成点、DMA 或 QEMU 计量；DG-3 不关闭、
7-C 不勾选。

2026-12-05 [G6 1 vCPU 基线采集包装与 Hz 绑定聚合](../superpowers/reports/2026-12-05-g6-baseline-harness.md)：
`scripts/bench_baseline.py` 顺序执行 N1/I1/G5/C1/L1，逐轮保留 cycles 与 Hz，按本轮 Hz
换算 ns 后跨轮聚合；manifest 绑定 commit、命令、输入与归档哈希；artifact 锁忙显式登记，
不删锁/不抢占。仅 host 夹具，未采集干净 runner、未冻结门槛，2/4 vCPU 待 7-B；7-0 不勾选。

2026-12-05 [DG-5 带 WAL 顺序与崩溃点的 Lean 模型](../superpowers/reports/2026-12-05-lean-wal-recovery.md)：
`Formal.RecoveryWAL` 66 条定理覆盖持久前缀、受理/副作用/结果/回复/确认崩溃点、重放去重、
Unknown、epoch 与副作用对象；固定 Lean 4.35.0 `lake build` 26 jobs，公理仅
`propext`/`Quot.sound`。不是 WAL 字节格式或持久化细化，DG-5 不关闭、7-G 不勾选。

2026-12-05 [DG-5 恢复去重与 Unknown 的 Lean 模型](../superpowers/reports/2026-12-05-lean-recovery-dedup.md)：
`Formal.RecoveryDedup` 27 条定理（begin 幂等、complete 至多一次、已完成结果在
begin/complete/重放下稳定、重放幂等、崩溃前缀组合、QUERY 三态映射）；
`Formal.RecoveryUnknown` 11 条（pending→unknown、unknown→done、pending 拒绝结算、
unknown 查询）。公理仅 `propext`/`Quot.sound`。formal CI 现运行 15 个 Checks。
不建模崩溃时 pending→unknown 的选择、并发、WAL 持久化或真实字段；DG-5 不关闭、7-G 不勾选。

2026-12-05 [DG-3 配额守恒的 Lean 模型](../superpowers/reports/2026-12-05-lean-quota-model.md)：
`Formal.Quota` 双域 13 条（准入/释放/转移、全局守恒）；`Formal.QuotaPool` 多域
15 条（任意域数、转移守恒、计数等式）。host 测试
`bootstrap::quota_mapping_tests::quota_limits_match_formal_mapping` 钉住生产常量。
未覆盖并发、审计追加/导出、CPU/设备/磁盘/网络计量与字段精化；DG-3 不关闭、7-A/7-C 不勾选。

2026-12-05 [G6 基准归档聚合工具与五类本机试点](../superpowers/reports/2026-12-05-g6-aggregation-pilot.md)：
`scripts/bench_stats.py` 从已校验日志重算五类基准 p50/p99 并跨运行聚合；
`--limits` 按最差运行比较版本化阈值。N1 五次独立启动、10/10 轮通过；I1/G5/C1/L1
各一次双轮通过。非干净 runner、2/4 vCPU 未测；补采被并行完整套件的 artifact 锁拒绝。
仅工具与本机受限观察，数值门槛未冻结、7-0 不勾选。

2026-12-05 [DRV-3b virtio-blk 写、flush 与越界状态](../superpowers/reports/2026-12-05-drv3b-virtio-blk-write-flush.md)：
写扇区 1/2 的 OUT 链只有状态为设备可写（`used.len=1`），flush 完成后读回双
扇区（`used.len=1025`）并逐字节核对驱动模式；容量之上扇区直接提交给设备，
返回 IOERR 而非静默成功（`BLK|write=1;len=1`、`flush=1;len=1`、
`reread=1;len=1025`、`bound=1;bst=1`）。host 1381、lint、feature clippy、
test-blk 两轮与默认 36 程序/72 轮通过。只读设备、写失败/重置恢复、超时与
块服务未做；DRV-3 不关闭、DG-7 不关闭、7-F 不勾选。

2026-12-05 [DRV-3a virtio-blk 只读扇区见证](../superpowers/reports/2026-12-05-drv3a-virtio-blk-read.md)：
独立 QEMU 调用按 DRV-0 冻结 `virtio-blk-pci`（modern-only `1af4:1042`、
`queue-size=128`、16 MiB 已知模式数据盘、`cache=none`），启动盘不变。探针经
授权端口枚举、映射 16 KiB 窗口、协商 `VIRTIO_F_VERSION_1`，以「16 B 只读头 +
512 B 数据 + 1 B 状态」三描述符链读扇区 0 与 9：`used.len=513`、状态 0、两个
扇区逐字节匹配生成器（`BLK|read=1;len=513;st=0`）；队列深度 128、容量 32768。
`VirtQueue` 跟踪上限由 64 提至 128。host 1381、lint、feature clippy、test-blk
两轮、test-pci 两轮与默认 36 程序/72 轮通过。写/flush、容量边界、错误/超时、
IRQ、多队列与块服务未做；DRV-3/DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-3c 设备可读描述符与混合方向链](../superpowers/reports/2026-12-05-dg7-virtqueue-mixed.md)：
`submit_chain_mixed` 按段设置 `WRITE`；完成校验只累加可写段容量。QEMU
`virtio-rng` 以「只读 8 字节头 + 可写 8 字节尾」完成，`used.len = 8`
（`PCI|mix=1;mlen=8`），既有 `chain`/`vq`/`rst` 行逐字节不变。host 增混合链
方向与计量测试；host 1381、lint、test-pci 两轮与默认 36 程序/72 轮通过。
间接描述符、多队列与设备可读段的协议解析未做；DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-3b virtio 描述符链与整链完成校验](../superpowers/reports/2026-12-05-dg7-virtqueue-chain.md)：
`VirtQueue::submit_chain` 从游标起按 `% size` 分配连续 `WRITE` 描述符链，`next`
连接；完成只认头下标，遍历校验在途/重复/`NEXT` 一致/容量后一次释放整链，
`available()` 为连续空闲数。QEMU `virtio-rng` 以 8+8 双描述符链完成
`id=头`、`len=16`（`PCI|chain=1;clen=16`），既有 `vq`/`rst` 行逐字节不变。
host 增两条链/环回/坏连接测试；host 1380、lint、test-pci 两轮与默认 36 程序/72
轮通过。设备可读描述符、间接描述符、多队列与真实非法完成注入未做；DG-7 不关闭、
7-F 不勾选。

2026-12-05 [DG-7-5a 设备拆除、旧授权失效与重新绑定](../superpowers/reports/2026-12-05-dg7-rebind.md)：
异常源表改为单调 `next_id` 与空槽复用，修复“销毁后槽位不复用、累计 4 源后 IRQ
线无法重建”的缺陷；探针按窗口→IRQ→DMA 顺序拆除并重绑：同 BAR 新窗口重新映射
读得 `device_feature`、同一 IRQ 线新源计数归零、旧句柄全部 `DeadDevice`、DMA
重登记代次递增（`PCI|rbind=1;stale=1;irqrb=1;depoch=1`）。探针内为有序拆除，
非驱动崩溃，无在途 DMA 与硬件静默确认。host 1378、lint、test-pci 两轮与默认
36 程序/72 轮通过；DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-4a virtio 复位、重新协商与旧完成拒绝](../superpowers/reports/2026-12-05-dg7-virtio-reset.md)：
设备 `device_status=0` → `VirtQueue::reset`（清空在途槽、清零 avail/used idx、
代次递增）→ 重新协商 `VIRTIO_F_VERSION_1` → `reprogram` → `DRIVER_OK`。注入一条
迟到的旧代次完成后 `poll` 以 `EINVAL` 拒绝；再次清零队列状态后新请求正常完成
（`PCI|rst=1;rbad=1;reok=1`）。旧完成为驱动注入，不是真实复位竞争；超时状态机与
驱动重绑仍缺。host 1376、lint、test-pci 两轮与默认 36 程序/72 轮通过；DG-7 不关闭、
7-F 不勾选。

2026-12-05 [DG-7-3a virtio 队列校验与背压](../superpowers/reports/2026-12-05-dg7-virtqueue.md)：
受限 `VirtQueue`（队列 0、单描述符、≤64 槽）在驱动侧保证描述符槽在 used 完成被
消费前不复用、used `id`/`len` 在范围内、发布 release / 完成 acquire fence；队列满
返回 `EAGAIN` 而不覆盖。QEMU 探针填满 8/8、第 9 个请求被拒，完成 10 次且零非法
（`PCI|vq=10;vfull=1;vbad=0`）。host 两条队列状态机测试；host 1375、lint、test-pci
两轮与默认 36 程序/72 轮通过。描述符链、非法完成注入与队列重置未做，DG-7 不关闭、
7-F 不勾选。

2026-12-05 [DG-7-2d IRQ 风暴预算与观测](../superpowers/reports/2026-12-05-dg7-irq-budget.md)：
每条设备 IRQ 线每 1 个 PIT tick 最多 256 次硬件投递；超限保持屏蔽、丢弃唤醒并
锁存 storm，`SYS_DEV_IRQ_STATUS`（99）返回 `{delivered, dropped, stormed}`。
所有者 `dev_irq_mask(false)` 清除锁存并记 `IrqStorm` 审计，预算窗口按时间继续，
正常解除掩码不会清零风暴计数。host 纯策略测试覆盖窗口/超限/重开；QEMU 只验证
观测接口与正常路径未被改变，**未注入真实风暴**。host 1373、lint、test-pci 两轮与
默认 36 程序/72 轮通过；DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-2c virtio-rng 队列见证](../superpowers/reports/2026-12-05-dg7-virtio-rng.md)：
BETA 探针用已授权 MMIO 窗口与 DMA 登记驱动 `virtio-rng-pci` 队列 0：只接受
`VIRTIO_F_VERSION_1`，desc/avail/used/data 各一页，读 `queue_size=8`，写 guest
physical 队列地址后 notify，有界轮询 used idx 并取回 16 字节（`rlen=16`）；
完成后复位设备并解除 DMA/MMIO。仅轮询，无 IRQ/MSI、队列校验或背压。host 1372、
lint、test-pci 两轮与默认 36 程序/72 轮通过；DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-2b DMA 缓冲登记](../superpowers/reports/2026-12-05-dg7-dma-register.md)：
`SYS_DEV_DMA_REGISTER/UNREGISTER`（97/98）把已存在的 Segment 区段登记为 DMA 缓冲，
逐帧校验物理连续并返回 guest physical 基址；方向固定、代次单调、同段每属主一条，
重复 `EAGAIN`、登记存活时 `memseg_destroy` 忙碌、非 boot 任务 `EACCES`，任务退出
删除登记。无 IOMMU，不宣称隔离；帧回收仍按显式 `memseg_destroy`。QEMU 探针以
1 页段完成登记/映射写读/解除/销毁。host 1372、lint、test-pci 两轮与默认 36 程序/
72 轮通过；DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-2 IRQ 与 DMA 归属契约](../superpowers/specs/2026-12-05-dg7-irq-dma-contract.md)：
冻结 DRV-0 平台的独占 IRQ 线所有权、合并 pending 与风暴预算；无 IOMMU 的 DMA
缓冲须物理连续、按方向/epoch 独占登记，静默前不得释放，不宣称隔离；连续分配
不复用启动预留池以免平移冻结帧序列。切片 2b DMA 登记、2c virtio-rng 队列见证、
2d 风暴预算。纯设计，未实现。

2026-12-05 [DG-7-1c-d 设备窗口创建授权](../superpowers/reports/2026-12-05-dg7-device-authority.md)：
`dev_ioport_create`/`dev_mmio_create`/`dev_irq_create` 增加执行体来源检查——仅
boot 服务映像段（`USER_SEGMENT_ID_FIRST`）派生的 Task 可铸窗口；INIT 与平台任务
预置，fork/线程不继承，exec 清除；拒绝为 `EACCES`，先于任何对象/审计修改。
管理器继续铸窗口并把 Capability 分派给驱动。host 1371、lint、test-pci 两轮与默认
36 程序/72 轮通过；既有事件/回执逐字节不变。DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-1c-b MMIO 受限映射、撤销与生命周期](../superpowers/reports/2026-12-05-dg7-mmio-map.md)：
`SYS_DEV_MMIO_MAP/UNMAP`（95/96）只映射到调用者自己的根；页对齐/窗口包含/非执行/PCD，
三重重叠判定，16 条记录；`dev_destroy` 在映射存活时 EAGAIN，fork/exec 拒绝，任务销毁
清除记录。QEMU：RAM 窗口读回 ELF magic（机制正例）、BAR 窗口 map/越界拒绝/重复拒绝/
销毁忙碌/解除全部成立；`virtio-rng` 64 位 BAR4 映射后以 4 字节读 common
`device_feature` 得 `0x3000_0000`。早先“设备 BAR 读取为 0”已查明为探针取到 VGA 零
帧缓冲 BAR 且逐字节访问被截断，非平台路由。host 1370、lint、test-pci 两轮与默认
完整 36 程序/72 轮通过。DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-1c-a 设备范围判别与 MMIO 窗口能力](../superpowers/reports/2026-12-05-dg7-mmio-capability.md)：
设备对象改为显式 `DeviceRange`（I/O 端口 / MMIO / IRQ）并把设备表移入 arena，
`BootstrapState` 由 13312 B 降到 13128 B；新增 `SYS_DEV_MMIO_CREATE`（94）铸
`{Derive, DevMMIOR, DevMMIOW, DevDestroy}`，拒绝零长度、非 4 KiB 对齐与地址溢出。
`SYS_DEV_MMIO_MAP/UNMAP`（95/96）、页表映射与 guest 调用者尚未实现；任何活 Task
仍可铸任意物理窗口（授权收口未完成）。host 1367、lint、`test-pci` 两轮与默认完整
36 程序/72 轮通过；DG-7 不关闭、7-F 不勾选。

2026-12-05 [DG-7-1b-3 真实 BAR 资源登记与窗口归属](../superpowers/reports/2026-12-05-dg7-pci-registry-qemu.md)：
BETA 探针把 pc-i440fx bus 0 的 6 条 firmware BAR 登记进 `PciResourceRegistry`
（IDE 1 I/O、VGA 3 MMIO、virtio 1 I/O + 1 MMIO）；`virtio-rng` 的 4 KiB MMIO BAR
`0xfebf1000` 整窗授权、多一字节拒绝、其他设备地址不继承（`wother=0`）。
`test-pci` 两轮 PCI 行一致、host 1366、lint 通过；默认镜像与 kernel 字节未变。
registry 仍未驱动内核映射，无 MMIO/IRQ/DMA，DG-7 不关闭。

2026-12-05 [DG-7-1b-2 真实 QEMU 授权 PCI 枚举](../superpowers/reports/2026-12-05-dg7-pci-qemu-enum.md)：
`SYS_DEV_IOPORT_OUT/IN` 增加 1/4 字节宽度并校验整个访问区间（0 兼容旧调用），
`PortPciConfig` 改用双字访问——实测 QEMU pc-i440fx 忽略配置地址端口的字节写。
BETA 探针经已授权 `0xCF8..0xD00` 能力枚举 bus 0，得 6 个端点（含 `virtio-rng-pci`
1af4:1005）；只覆盖地址端口的窄能力对数据端口 4 字节访问被内核拒绝（`deny=1`）。
`test-pci` 两轮 PCI 行逐字节一致、host 1366、lint、默认完整 36 程序/72 轮通过；
默认镜像与启动事件不变。
无 MMIO 映射、IRQ、DMA、桥后总线或 BAR 分配，DG-7 不关闭、7-F 不勾选。

2026-12-04 [DG-7-1b-1 授权 PCI 端口配置、枚举与资源登记](../superpowers/reports/2026-12-04-dg7-pci-port-host.md)：
`PortPciConfig` 经已授权 `0xCF8..0xD00` 的 `IOPortRange` 做配置机制 #1 访问，越界由
内核拒绝；`enumerate_bus` 扫描多功能端点并跳过桥；`PciResourceRegistry` 拒绝重复设备
与重叠窗口，按设备 BAR 判定 MMIO/I/O 请求，登记原子。新增 4 项 host 测试；workspace
1365、lint 通过。无真实端口/配置空间、MMIO 映射、IRQ/DMA 或 QEMU 证据，DG-7 不关闭。

2026-12-04 [DG-5-4b-3d 管理器受管组接入](../superpowers/reports/2026-12-04-dg5-group-manager.md)：
`prima-runtime` 新增组转发；管理器在 `service-group` feature 下启动建组、端点创建后
join（失败回滚）、派生 Destroy 副本保留。默认启用会使 `caps` 134→136、`caps_peak`
148→150、`audit_used` 1144→1155 并平移 manager 句柄，故默认镜像不启用；feature 镜像
`test-group` 两轮通过并输出 `GROUPPROBE manager=1 joins=all`。默认完整 BIOS 36 程序/
72 轮仍逐字节通过；workspace 1361、lint 通过。无监督者/重启/Destroy 移交，7-G 不勾选。

2026-12-04 [DG-5-4b-3c 受管服务组内核能力与 syscall](../superpowers/reports/2026-12-04-dg5-group-kernel.md)：
新增 `Group` 对象/权限与 `SYS_GROUP_CREATE/JOIN/DESTROY`（91–93）；join 双权限校验、
成员不可迁移；destroy 先原子预检（Running/Prepared/活线程/审计）再走既有 `task_destroy`，
单成员失败置组失败并保留成员，Task 死亡自动离开组。追加权限位 34/35；组表按实例存放
静态 arena，`BootstrapState` 仍 13312 B。新增 6 项 host 测试；workspace 1359、lint、
`test-async` 12 项两轮通过。完整 `cargo xtask test` 本机 580 s 未完成；管理器/监督者
接线、跨 CPU 并发组操作与 guest 见证未覆盖，7-G 不勾选。

2026-12-04 [阶段 7 实现审查与整改](../superpowers/reports/2026-12-04-stage7-implementation-review.md)：
恢复 QUERY/CONFIRM 统一检查活动 opt-in 会话，修复关闭会话 QUERY 写已卸载页导致的
Store 页故障/panic；V5 新增 `recovery_controls`，12 项各两轮通过。压实保留结果原代次
和同实例确认表，续发水位不因回收倒退；PCI 读取失败尝试恢复 BAR，拒绝非二次幂尺寸。
新增五个 host 反例修复前均失败；workspace 1353、lint、完整 BIOS 36 程序/72 轮通过，
不将本片扩展为进程重启/磁盘/真实 PCI 或完整阶段退出证据；九轨勾选不变。

2026-12-04 [DG-5-4b-3b 受管服务组 host 模型](../superpowers/reports/2026-12-04-dg5-group-model.md)：
kernel `GroupTable` 落实组 id 不复用、成员不可变、leave 幂等与两阶段销毁预检；
预检失败不改组/成员，id 耗尽 fail-closed。5 项 host 测试；workspace 1348、lint
通过。未接 syscall/能力/Task 终止/审计。

2026-12-04 [DG-5-4b-3a 受管服务组（G1）](../superpowers/specs/2026-12-04-dg5-service-group.md)：
作者选定 G1 组所有权；冻结组 id 不复用、成员不可变、组根 Join+Destroy 与监督者
Destroy 派生的能力划分、销毁的原子预检/审计/无关影响/失败状态，以及管理器死亡后
监督者仍可销毁。未实现组表/syscall/管理器或监督者接线。

2026-12-04 [DG-5-4b/4c 外部监督、管理器重启与持久段再移交](../superpowers/specs/2026-12-04-dg5-supervisor-restart.md)：
冻结监督者由内核启动、只持管理器创建/销毁与段映射能力；Store 段改由监督者创建并
派生移交；重启前必须终止受管组件（G1 组所有权推荐、G2 未选）；规定重启顺序、
epoch 失效与客户端水位续发。无实现，不改默认镜像。

2026-12-04 [DG-5-2d-3e QUERY 线协议与机器探针](../superpowers/reports/2026-12-04-dg5-query-probe.md)：
冻结 `ASYNC_QUERY` 载荷与 `0..3` 结果状态；服务要求会话无未完成批，`Complete`
把记录页写到数据页 0。V5 recovery 用例在重连重发后查询 seq=1，得记录页
status=0；`test-async` 两轮 cases=11、host 1343、lint 通过。仍无进程重启查询。

2026-12-04 [DG-5-2d-2e 恢复会话去重的首份机器证据](../superpowers/reports/2026-12-04-dg5-recovery-probe.md)：
V5 `recovery` 用例用恢复会话创建 `/tmp/recdedup`，关闭/重连后以同一序号重发，
完成页 status=0 且 fd 相同；若二次执行会 `EEXIST`。`test-async` 两轮
`cases=11` 通过，同实例不重复副作用。未覆盖进程重启/回复丢失/确认回收。

2026-12-04 [DG-5-2d-2d 恢复会话 opt-in 接入批量数据面](../superpowers/reports/2026-12-04-dg5-optin-drain.md)：
新增 `ASYNC_OPEN_RECOVERY` 过渡 tag；该会话的批经请求表 `execute_version_2`
（效果先落段、重复命中、Unknown/Stale/错误映射为确定状态），普通会话不变。
无客户端发送该 tag；host 1341、lint、完整 QEMU 36/72 exit=0 通过，恢复路径本身
未在机器上执行。

2026-12-04 [DG-5-2d-2c 服务 WAL 句柄与客户端确认消息](../superpowers/reports/2026-12-04-dg5-service-wal-handle.md)：
Store 在 `run` 中长期持有 `RequestLog`；新增 `ASYNC_CONFIRM` 客户端确认 tag
（slot/generation/watermark），服务校验会话后调用 `acknowledge`，WAL 不可用返回
`ENOSYS`。默认客户端不发送；批量仍未记录请求。host 1341、lint、完整 QEMU 36/72
（exit=0）通过。

2026-12-04 [DG-7-1a PCI 配置空间与 BAR 中立解析](../superpowers/reports/2026-12-04-dg7-pci-parser.md)：
`PciConfig` 受限读写之上的类型 0 端点解析，支持 32/64 位 MMIO、I/O BAR、
prefetchable 与标准大小探测（探测后恢复原值）；拒绝不存在设备、非端点头、
未对齐/溢出 BAR。4 项 host 测试；workspace 1340、lint 通过。无真实配置空间/
MMIO/IOMMU 接线。

2026-12-04 [DG-5-2d-3d WAL 段压实](../superpowers/reports/2026-12-04-dg5-compaction.md)：
`compact_into` 把仍跟踪的 Admit/Effect/Result 重建到独立目标段并丢弃已回收记录；
EffectPending 可在新段继续结算，小目标显式 `Full` 且源段不变。扫描改为按声明
容量与实际缓冲的较小者。3 项 host 测试；workspace 1336、lint 通过。无段切换/
崩溃安全/自动触发。

2026-12-04 [DG-5-2d-3c 确认水位与请求表项回收](../superpowers/reports/2026-12-04-dg5-ack-retention.md)：
按客户端 cookie 单调记录确认水位，只回收已结算表项并释放槽位；水位内未结算整体
拒绝，旧序号再受理为 `Retired`。3 项 host 测试；workspace 1333、lint 通过。未实现
ACK 线协议、WAL 压实或服务接线。

2026-12-04 [DG-4-2b RedoxFS Disk 适配的 Prima Storage 见证](../superpowers/reports/2026-12-04-dg4-redoxfs-adapter.md)：
独立探针实现 `redoxfs::Disk` 落在 Prima `Storage` 上，经该后端完成创建/写入/重开；
写失败映射 `EIO` 且不发布名字。探针 host 6 项、固定上游补丁裸机核心检查、fmt/
clippy 通过。未接 Store、无用户态堆/对象号宽化/磁盘持久化。

2026-12-04 [DG-5-2d-2b Store 段扩容与 WAL 初始化](../superpowers/reports/2026-12-04-dg5-store-wal-init.md)：
发现会话 staging 占用 Store 段 4096..23680，WAL 改到 24576、段扩为 26 页
（81920 B）；VFS 挂载后全零格式化/否则重开，审计 unsafe 切片附不变量，编译期
断言防止重叠。未记录请求、无回收/重启。host 1330、lint、完整 QEMU 36/72 通过。

2026-12-04 [DG-5-2d-3b-1 非发布挂载与序号水位](../superpowers/reports/2026-12-04-dg5-attach-watermark.md)：
`RequestLog::attach` 不发布实例地重建请求表；`watermark` 按客户端 cookie 返回已受理
最大序号 + 1，未知为 1、`u64::MAX` 饱和。2 项 host 测试；workspace 1330、lint 通过。
OPEN 水位回复与客户端续发未做。

2026-12-04 DG-5 会话重连身份续接（[契约](../superpowers/specs/2026-12-04-dg5-recovery-protocol.md)）：
冻结请求身份只含客户端 Task cookie + 序号，会话 generation/channel 槽位不得进入
`ClientRequestId`；服务重连时须从 WAL 恢复该 cookie 的序号水位并在 OPEN 回复中
返回，客户端从水位续发，禁止重置序号复用旧身份；段丢失时须换新 cookie。
DG-5-2d-3b 实现未做。

2026-12-04 [DG-5-2d-2a Store WAL 段访问与布局](../superpowers/specs/2026-12-04-dg5-wal-segment-access.md)：
冻结 Store 6 页段的 WAL 区域（offset 4096、20480 B）、管理器重发/重启依赖，并选定
“服务内一个审计过的 unsafe 映射切片”方案（字节 trait 与服务堆未选），列出五条安全
不变量和 host/QEMU 举证边界。未实现接线。

2026-12-04 [DG-5-2c-2 段头实例代次发布](../superpowers/reports/2026-12-04-dg5-wal-header-epoch.md)：
`RequestLog::create/open` 在追加 `Instance` 后原地更新段头 epoch 并重算 CRC；
重开测试断言段头与当前实例一致。workspace 1328、lint 通过；仍未接线服务。

2026-12-04 [DG-5-2d-3a 客户端查询决策](../superpowers/reports/2026-12-04-dg5-client-query.md)：
冻结 Complete/InProgress/Unknown/NotFound 对应的返回、有界等待、同 id 重试与放弃；
非幂等 Unknown 与已发送请求的 NotFound 不自动重试。3 项 host 测试；workspace 1328、
lint 通过。未实现 QUERY 协议编号与客户端运行时。

2026-12-04 [DRV-0 设备测试平台输入冻结](../superpowers/specs/2026-12-04-drv0-platform.md)：
固定 QEMU 8.2.2、`pc-i440fx-8.2`、qemu64、128M、SeaBIOS、IDE 启动盘、`-smp 1`
默认；设备 profile 固定 virtio-blk/net/rng 插槽、队列深度、MSI-X/INTx 与独立
16 MiB `cache=none` 数据盘；q35+intel-iommu 为需单独启动验证的候选。无驱动实现，
默认镜像不变。

2026-12-04 [DG-7-0 设备公共契约](../superpowers/specs/2026-12-04-dg7-device-contract.md)：
冻结设备实例 epoch、单一所有者、PCI/BAR 与受限 MMIO、IRQ 通知、DMA/IOMMU 归属、
队列所有权/内存顺序/背压、重置与“停止→DMA 静默→解除映射/释放”顺序；DG-7-1…6
切片列出。平台输入与 IOMMU 模式待 DRV-0，无驱动实现，不签署 7-F。

2026-12-04 [DG-6-0 进程、线程与装载事务契约](../superpowers/specs/2026-12-04-dg6-process-transactions.md)：
冻结真实参考 profile 门、装载准备/提交/发布事务与失败回滚、Linux FS/Windows GS
TLS 边界、最后线程/进程退出与跨线程 close/exit/wait、句柄继承/伪句柄、APC 递送点
与共享 root 唯一修改者；DG-6-1…7 切片列出。无代码变更，不改 WIN-M0–M10 门禁，
不勾选 7-A/7-B/7-C。

2026-12-04 [DG-5-3a 副作用对账首规则](../superpowers/reports/2026-12-04-dg5-reconcile.md)：
`Effect` 无 `Result` 时，单操作独占创建按存储存在性判定 Applied/NotApplied，其余
Unknown；对账不伪造完成页，按 fd 操作缺对象身份仍无法对账。3 项 host 测试；
workspace 1325、lint 通过。谓词未接线服务。

2026-12-04 [DG-5-4a 监督者重启预算状态机](../superpowers/reports/2026-12-04-dg5-restart-budget.md)：
冻结默认 5 次重启、10 ms 起翻倍至 1000 ms、总期限 10 s；成功启动重置、epoch
耗尽 fail-closed。4 项 host 测试；workspace 1322、lint 通过。未创建监督 Task、
未接线管理器重启。

2026-12-04 [DG-5-2d-1 bulk v2 批恢复包装](../superpowers/reports/2026-12-04-dg5-batch-recovery.md)：
一个 bulk v2 批按 `(client_cookie, sequence)` 去重；验证先于受理，Effect/Result
记录请求/完成页，Result 落段失败不回复成功（重试 Unknown）；同实例重复命中
既有完成页，旧实例含 OPEN 返回 StaleHandle。5 项 host 测试；workspace 1318、
lint 通过。未接线 Store、无段分配/QUERY 协议；Gate 投递无稳定 id 显式排除。

2026-12-04 [DG-5-2c 请求表重建与去重](../superpowers/reports/2026-12-04-dg5-request-table.md)：
`RequestLog` 按 `ClientRequestId` 重建 Admit/Effect/Result 状态，重复受理不追加记录，
Effect 无结果为 `Unknown`、仅 Admit 可重放；`query` 输出 Complete/InProgress/
Unknown/NotFound 并从段借用结果；尾部校验失败记录在未写区全零时按尾丢弃，中部
一致性错误 fail-closed。6 项 host 测试；workspace 1313、lint 通过。仍固定 16 项、
未接线服务、无 QUERY 协议。

2026-12-04 [DG-5-2b WAL 追加写入器](../superpowers/reports/2026-12-04-dg5-wal-writer.md)：
`WalWriter` 支持格式化、重开与追加；`Full` 不写部分记录，重开时尾部不完整
记录整体清零并续接序号，中部损坏不修改缓冲。4 项 host 测试覆盖格式化/重开续接、
精确容量满、尾部截断丢弃与内部损坏不变；workspace 1307、lint 通过。仍未接线
服务、无压实/保留窗口，未跑 QEMU。

2026-12-04 [DG-5-2a WAL 段/记录编解码与损坏处理](../superpowers/reports/2026-12-04-dg5-wal-codec.md)：
`prima-runtime::recovery` 落地 DG-5-1 冻结的 `PWLG`/`PWLR` 编解码与 CRC32C；
扫描严格递增 `seq`，尾部不完整记录整体丢弃并报告，中部 magic/版本/校验/序号
错误 fail-closed，全零尾视为未写区。7 项 host 测试覆盖往返、截断、内部损坏、
版本、零尾/垃圾尾、序号与超限。**未接线服务**：无段分配、请求表重建、
`QUERY`/重放或监督者；默认镜像无变化、未跑 QEMU。

2026-12-04 [DG-5-0 用户态组件恢复协议契约](../superpowers/specs/2026-12-04-dg5-recovery-protocol.md)：
冻结 `ClientRequestId=(client_cookie, client_seq)` 与 `ComponentInstance=
(service_name, instance_epoch)`；明确受理前/执行中/副作用后/结果记录前后/回复
丢失各窗口的结局，无法判定副作用时走显式 `Unknown` 而非盲重放；结果查询只按
请求身份、旧句柄与旧 epoch 不复活；作者选定 WAL+结果缓存与最小外部监督任务，
DG-5-1 冻结 `PWLG/PWLR` 段与记录布局、CRC32C 校验、尾部丢弃/中部 fail-closed
与重启重放规则，并规定持久段由监督者持有。旧同步文件协议无请求 id，暂排除在
保证外；无代码变更、不勾选 7-G。

2026-12-04 [DG-3-2 会话/OFD 按内核能力空间配额](../superpowers/reports/2026-12-04-dg3-session-ofd.md)：
内核 `SYS_TASK_INFO` selector 9 返回 `task_domain`；Store 在会话/代理注册时把
owner 绑定到该空间，`OpenFiles` 在表项预留与后端副作用前按空间准入，共享 OFD
在同一空间只计一次。每空间上限 8、全局 8→12——旧协议 fd 4 位上限 15 且 F1
冻结探针要求单进程同时持有 8 个；控制 owner 0 豁免。host 1 项测试覆盖同空间
分组/dup 共享去重/另一空间进展；workspace 1291、lint、完整 `36 programs, 72 runs`、
`test-linux-proxy` 与两轮 `test-linux` 通过。无 guest 内单空间耗尽探针；
DG-3 不整体关闭、7-A/7-C 不勾选。合并后改为 owner 局部句柄、全局 9、每 owner 8，
并保留本片的内核能力空间聚合（每空间 8）；见后继报告与合并说明。

2026-12-04 [DG-3 会话/OFD、页表帧与审计准入后继](../superpowers/reports/2026-12-04-dg3-remaining-quotas.md)：
DG-3-2 每 Process 客户端 8/全局 9 OFD、8 Task 会话与 8 pending fork 预留；
DG-3-3 合并主分支按 VSpace 根归属的实现，128/域、256 全局，接入 Task/map/fork/普通及 held/Gate exec，
沿既有确认后回收降账。审计单域改为 14336、用户合计 15360、内核保留 1024；
修复 Gate 及多行预检/追加漏接，域拒绝无停止诊断，必要调度/结算/退出仍可完成。
新增四项 host 反例，workspace 1289、lint 与 shootdown 2/4 vCPU 各两轮通过（`table_quota=1`）；
完整 `36 programs, 72 runs`、普通 Linux 22 轮、F1/W4 定向、代理与审计 dispatch 双轮、文档检查通过。
CPU/设备计量、跨 Process 能力域聚合、
可信导出与无限期进展未完成；DG-3 不整体关闭，7-A/7-C 不勾选。
与 DG-4-1 及根计费提交整合后的 host 为 1295、lint 通过；合并回归详见报告末节。

2026-12-04 [DG-3-3 页表帧按 VSpace 根归属与每域上限](../superpowers/reports/2026-12-04-dg3-page-table-frames.md)：
页表帧记录所属 VSpace 根，根帧登记所有者域、子表继承根槽位；每域上限 128
（全局 256 的一半），内核域 0 只受全局上限；fork 子根在子 Task 建立后由父域转入
子域，共享内核上级页表只计一次；取帧前预检、根释放回收槽位。host 3 项测试覆盖
每域拒绝、内核豁免与归属转移；workspace 1290、lint、完整 `36 programs, 72 runs`、
`test-sched`/`test-shootdown` `-smp 2/4` 各两轮、`test-linux-proxy` 与两轮
`test-linux` 通过。未登记根归内核域、无 guest 内耗尽探针；DG-3 不整体关闭、
7-A/7-C 不勾选。

2026-12-04 [DG-4-1 文件对象身份与实例代次（FS-R1 host 片）](../superpowers/reports/2026-12-04-dg4-file-object-identity.md)：
新增 `InstanceEpoch`/`FileObjectId`，每个 OFD 记录实例代次；`bind_instance` 使旧
表项全部 `Stale`，对象操作返回 `ESTALE`，旧代次 `close` 只释放槽位、不按同号对象
减引用；Store 每次成功挂载递增代次并回收镜像内旧引用。2 项 host 负例覆盖同号不
命中与旧 close 不误减；workspace 1287、lint、完整 `36 programs, 72 runs`、
`test-linux-proxy` 与 `test-linux` 两轮通过。首次全量套件 W7 run=2 出现一次 30 s
超时，单独重跑与二次全量通过（已登记抖动）。后端 trait、`NodeId` 宽化、RedoxFS
接线与持久化未做，DG-4 不整体关闭、7-F 不勾选。

2026-12-03 [DG-4-0 文件对象身份、实例寿命、打开引用与最小后端接口](../superpowers/specs/2026-12-03-dg4-file-objects.md)：
提案冻结 `FileObjectId=(instance_epoch, backend_object_id)`、旧 epoch 引用失效、
unlink/rename 保留到最后 close、OFD 与节点引用分离、最小后端操作与显式长度/
部分完成错误语义；块单位、数据→提交头顺序、flush/FUA、`fsync`、提交失败实例状态
与断电一致性列为 FS-R3/DRV-4 待冻结。当前 `NodeId=u8`、`Storage` 全写或不变、
无磁盘；本片无代码变更、不勾选 7-F。

2026-12-03 [DG-3-1 审计域预算与内核保留](../superpowers/reports/2026-12-03-dg3-audit-domain-budget.md)：
审计按来源能力空间记账；用户域最多用 15360（全局 16384 减内核保留 1024），内核域
可用到全局上限；全部 append/预检改走当前域，销毁/取消/prepared fork 撤销等回收事务
只受全局上限（内核域 0），事件结构与顺序不变。host 2 项测试覆盖域隔离与保留；
workspace 1285、lint、完整 `36 programs, 72 runs` 通过。多域公平/额度转移、
会话/页表帧与设备计量未实现，DG-3 不整体关闭、7-A/7-C 不勾选。

2026-12-03 [DG-3 配额维度与审计可用性契约](../superpowers/specs/2026-12-03-dg3-quota-audit.md)：
把 Task/Capability/映射页/段帧/队列/会话/审计的单位、归属、准入与局部/全局耗尽
判据整理为现状表，复用 STAB-4a..4f 的耗尽隔离证据；登记页表帧无域归属、会话/OFD
无按域配额、审计无域预算/全局保留、磁盘-I-O-带宽未实现。审计方案列 A（域预算+全局
保留，推荐）/B（可信导出）/C（维持 fail-stop，不满足可用性）待组织级评审。本片为
提案，无代码变更、不勾选 7-A/7-C。

2026-12-03 [DG-2 完整撤销的完成点、结算与重启重新授权](../superpowers/reports/2026-12-03-dg2-complete-revocation.md)：
冻结能力/别名、Namespace、IPC 排队/已交付、Gate 请求、会话/OFD、bulk 批与 CPU/TLB
映射的撤销完成点，规定已提交副作用不回滚与“重启后旧 cookie/句柄不复活”的身份规则；
新增 3 项 host 负例（撤销审计满原子性、撤销后任务退出不重复丢弃容器身份、Task id
复用生成新 cookie）；`lean/README.md` 登记 `Formal.Revoke` 仅覆盖能力子树、容器释放/
Gate/会话/DMA 无模型。死会话槽回收的多轮死亡探针在临时移除 Store 退休扫描后仍通过，
敏感性未复现（已回退，需 Store 侧计数/耗尽探针）。DMA、组件重启与并发撤销未完成，
DG-2 不整体关闭、7-D 不勾选。

2026-12-03 [DG-1 统一时间基座、TLB 期限与注入模型](../superpowers/reports/2026-12-03-dg1-time-base.md)：
新增 `kernel/src/time.rs`（TSC→ns、单调投影、回退/溢出计数）；TLB `publish_wait` 在
已校准镜像叠加 1 s 物理截止、迭代上限保留，`shootdown-probe` 启动校准并新增
“截止先于确认”用例（迭代上限 `u32::MAX`，见证 `ack_deadline=1`，2/4 vCPU 各两轮）；
停核 `quiesce` 同口径接入，sched 镜像校准后见证 `deadline=1`、超时负例仍返回 EAGAIN
（2/4 vCPU 各两轮；未单独证明由截止而非迭代触发）；host 4 项模型测试覆盖频率差、
启动偏移等价、回退/零频与溢出。真实 TSC 回退/频率差/每核偏移无法在 TCG 注入，
tick↔ns 统一、硬件级注入与形式化仍未完成，DG-1 不整体关闭、7-B 不勾选。

2026-12-03 [DG-0 消除 COW↔State 锁序反转](../superpowers/reports/2026-12-03-dg0-lock-order.md)：
DG-0 总表登记的最高优先级锁序偏差落地修复——State 锁内原调用 `cow::root_and_offset`
取 COW 锁的两处（`retire_capability`、`cancel_prepared_children`）改为读无锁原子
偏移快照 `cow::offset_cached()`；`prepare` 发布偏移，未初始化返回 0 与旧语义一致。
锁序现为单向 COW→State→{Frames,Arena,Audit}，ABBA 条件消除；COW 语义/事件不变。
仍需 DG-1 的双核并发负例与形式化锁序证据，不以单机通过替代；不勾选阶段。

2026-12-03 [STAB-2 收口：已知机器失败的修复与完整回归输入](../superpowers/reports/2026-12-03-stab2-closeout.md)：
汇总三项已定位修复——exec 后二次 fork 缺页（并发 exec 段 staged 隔离）、N1 高负载
挂起（阻塞前 pending 信号检查 + 已交付数据取消回滚）、`preempt_ready` 收尾早于
自旋标记落盘（改为等标记，1000 tick 上限 fail-stop）。同一提交链两次完整 BIOS 套件
（256 与修正后 1536）均使 V2 与 N1 各两轮 PASS，未复现历史 30 秒超时；首版仅 W7 因
域限失败，与 STAB-2 无关。V2 原始超时保留为“未复现、指向启动期时序/宿主饥饿，
未单独证明同一根因”；一次本机完整通过不外推长期稳定。STAB-2 技术项在此证据范围
收口，不勾选 7-B/7-C、不构成组织级签署。

2026-12-03 [STAB-4f 按能力空间的共享 Segment 物理帧配额](../superpowers/reports/2026-12-03-stab4f-segment-frames.md)：
把用户可见 Segment 的真实帧纳入按域准入——`SegmentObject.owner_space` 在创建时快照
（用户段归创建者 `task_domain`，平台/boot/exec 内核段归 0 并豁免），
`MAX_SEGMENT_FRAMES_PER_SPACE = 1536`，准入在 `create_segment_object` 取帧前，计数由段表
现算、销毁即降。首版 256 使完整 72 轮 W7 `stage5_exec` 以 121 退出（同域 526+894 页压力
被域限提前拒绝，预期全局 `ENOSPC` 变 `ENOENT`），改 1536 后 W7 两轮通过；完整
`36 programs, 72 runs`、Linux 差分与代理、2/4 vCPU 调度/shootdown 各双轮、host 1276、
lint、docs 通过。审计域预算、句柄/CPU 维度与组织级复核未做，7-C 不勾选。

2026-12-03 [STAB-4e 按能力空间的 IPC 队列配额](../superpowers/reports/2026-12-03-stab4e-ipc-queue-quota.md)：
把用户可见的 IPC 排队消息纳入按域准入——单位是一条排队消息占用的全局队列槽位，归属取
发送方能力空间并在入队时快照；新增 `MAX_QUEUED_MESSAGES_PER_SPACE = 16`（SPEC-106 记
载 init 连续发 12 条端点移交消息，8 槽曾因此丢尾，故下限高于 12），全局 32 槽不变。
域耗尽只拒绝该域、其它域继续进展，消息被接收后本域恢复准入；计数由队列现算不维护
独立计数器。host/lint、2/4 vCPU 调度/shootdown/TLB/GS3/ENTRY/SMP-AP 各双轮、Linux 差分
与代理路径通过；完整 BIOS 72 轮在本机超时，基线对照同点超时、进度逐行一致，属本机既
有时限问题，故完整回归证据不完整。审计域预算与全局保留、CPU/句柄/I-O 维度仍未覆盖，
7-C 不勾选。

2026-12-03 [STAB-1q 根快照与回收生命周期整改](../superpowers/reports/2026-12-03-stab1q-root-snapshot-lifetime.md)：
运行期 shootdown 不再走查未保活的远端页表，保守覆盖在线且已登记根的远端 CPU；
退休槽先独占再检查存活，避免同帧地址/同槽复用的 ABA；空闲入口先切离硬件 CR3，
再清快照与驱动回收。host/lint、2/4 vCPU 调度/shootdown/TLB 各双轮、完整 BIOS
72 轮通过；首批四核超时未定位，宿主 UDP 沙箱限制与重跑范围见报告。统一期限/AP 预抢占、扩展曲线
及用户可达共享根放置仍待后继，7-B 不勾选。

2026-11-27 [Lean 审计对象身份修复](../../archive/reports/2026-11-27-lean-audit-object-identity.md)：
事件、存活表和查询保留完整对象类型，修复 Segment/Namespace 同编号时的历史与存活位混淆；
五条新增通用定理、七个回归与全部主模型通过；不改变阶段、退出勾选或机器 ABI。

2026-11-27 [Lean 连续撤销证明补强](../../archive/reports/2026-11-27-lean-revoke-composition.md)：
新增覆盖 inactive 父链顺序的组合不变量与任意有限撤销序列保持性；主模型、36 条撤销定理
公理检查、Rust host/lint 通过。后继已恢复锁定 Aeneas 工具与依赖，离线 formal
验收（源码细化、新鲜度、公理审计与语义 mutation）通过；
`ISSUE-REVOKE-CONTAINER-001` 仍开放，阶段与退出勾选不变。

2026-11-27 [失效候选提案清理](../../archive/reports/2026-11-27-proposal-cleanup.md)：移除
两份外部 RuxOS 基座库候选正文，保留正式裁决、风险摘要与 Git/哈希恢复；Gate 初期设计
转 historical，融合内核/UNIFICO、Windows 与 holder 路线保留。纯文档清理，不改变阶段或 profile。

2026-11-27 [架构规划修订与异构 ISA 复核](../../archive/reports/2026-11-27-architecture-isa-re-review.md)：
补齐 SMP 入口状态、调度/TLB 准入、统一期限、初次放置与 GS 启用门；纠正 guest 后端迁移模型，
当前融合内核工作设计按共享基座、对象融合、执行融合、集成验收组织，尚未实现；UNIFICO
用作编译布局参考。后继补入统一发布镜像、FCSA/CHI C2C/UCIe/封装平台准入及项目取舍；
当前代码仍为 x86 机制基础，尚无 ARM 后端或融合运行证据。仅文档审查，不新增融合实现/证明证据；
撤销容器偏差 `ISSUE-REVOKE-CONTAINER-001` 保持开放，阶段与勾选不变。

2026-11-10作者要求完整LibOS数据通路改造；[执行计划](../superpowers/plans/2026-11-10-libos-data-path.md)覆盖域内前端、共同服务、批量/异步、背压及多核。2026-11-11[共享批量文件首片](../../archive/reports/2026-11-10-libos-data-path.md)通过完整36组72轮BIOS及host/lint；P2–P6尚未实现，完整改造尚未完成，九轨退出不变。
2026-11-16 [P2a代理会话/受限根视图](../../archive/reports/2026-11-16-stage7-proxy-session.md)完成管理器签发、Store内核元数据绑定、视图约束与代理批量通道的host/lint证据；Linux数据面迁移、fork生命周期、镜像接线及代理QEMU正反例仍未实现，P2继续。
2026-11-17 [P2b-0/P2b-1 Store批量ops](../../archive/reports/2026-11-17-p2b-store-batch-ops.md)冻结op矩阵并实现OPEN/STAT/CLOSE/GETDENTS/LSEEK/STAT_PATH与proxy EMFILE；host/workspace/lint通过，但Linux前端、fork/exit、镜像与QEMU未做，P2未关闭。
2026-11-17 [P2b-2 Linux前端切换](../../archive/reports/2026-11-17-p2b-linux-frontend.md)删除前端Ram/OpenFiles，8个文件op经Session/Local提交；workspace 1166与既有Linux差分22轮通过。真实代理会话、fork/exit、镜像与代理QEMU正反例未做，P2未关闭。
2026-11-17 [P2b-3 fork/exec/exit生命周期](../../archive/reports/2026-11-17-p2b-fork-exit.md)增加PROXY_RESERVE/PUBLISH/RELEASE与Store owner预留、回滚、退出关闭；workspace 1169与既有Linux差分22轮（含M4-fork）通过。真实会话接线、镜像与代理QEMU正反例未做，P2未关闭。
2026-11-18 [P2b-4 镜像接线与两 ABI 场景](../../archive/reports/2026-11-18-p2b-proxy-wiring.md)把Linux personality与原生应用装入同一镜像，管理器在Store就绪后签发会话；`test-linux-proxy`通过且既有Linux差分22轮通过，workspace 1169。代理fork子注册、`/shared`显式授权、伪造/旧incarnation/根逃逸与单侧退出属P2b-5，P2未关闭。
2026-11-18 [P2b-5 代理路径正反例矩阵](../../archive/reports/2026-11-18-p2b-proxy-matrix.md)以两次QEMU启动覆盖Linux私有读、代理fork子注册与exec、`/shared`授权、fork限额及原生策略视图七条负例；用TaskSend能力绑定取代不可满足的内核父系校验并修复代理页槽位复用，workspace 1170、lint与既有Linux差分22轮通过。P2待P2b-6收口，7-A未勾选。
2026-11-18 [P2b-6 P2b 收口](../../archive/reports/2026-11-18-p2b-closeout.md)汇总P2b-0…P2b-5证据并裁决保留`Direct`，完整BIOS套件36程序/72轮通过；P2不签署、7-A未勾选，组织级复核待做，P3–P6未开始。
2026-11-24 [P3-2 C数据面v2](../../archive/reports/2026-11-24-p3-frontend-v2-data-plane.md)把C的read/write/pread/pwrite切到直连5页v2会话，fork/exec统一关闭修复W6/W7b，per-op失败仍推进生产者序号修复V4悬挂；workspace 1181、musl 7、lint与完整72轮通过。随后数据面锁拆分（短表锁快照+在途计数+延迟CLOSE）落盘，控制面锁仍在，P3-2未关闭、7-A未勾选。
2026-11-25 [P3-2 C控制面锁拆分](../../archive/reports/2026-11-25-p3-adapter-control-lock.md)把open/close/dup/fcntl/stat/路径/目录/termios/socket改为短表锁本地段加锁外IPC，在途引用扩展到目录与socket，fork不再持表锁；host 1181、musl 7、lint、V1–V4、W4–W9、代理矩阵与完整72轮通过。工作项3完整，P3-3矩阵与P3-4收口未开始、7-A未勾选。
2026-11-25 [P3-3 v2正反例矩阵](../../archive/reports/2026-11-25-p3-async-matrix.md)新增V5验收镜像与`test-async`，两轮10个case覆盖合并完成、满窗EAGAIN、重放、回退/保留位重置、取消前ECANCELED、两会话公平与单侧退出后继续；认领后取消（单线程不可达）与页改写快照（竞态不可稳定断言）登记为限制；P3-4收口待做、7-A未勾选。
2026-11-25 [P3收口证据包](../../archive/reports/2026-11-25-p3-closeout.md)汇总P3-0…P3-3交付与命令、保留失败历史、登记未覆盖项与复核问题，作为组织级复核输入；P3未签署、不勾选7-A、P4–P6未开始。
2026-11-26 [P4-0 Gate/IPC分段测量基线](../../archive/reports/2026-11-26-p4-baseline.md)固定I1/N1/G5方法与本机两轮基线，G5的queue-deliver约占内核时间48%、deliver-reply约29%；记录宿主争用、TCG限制与静态候选，未改代码、未设门限；P4继续、7-A未勾选。
2026-11-26 [P4-1 Gate递送/恢复分段确认](../../archive/reports/2026-11-26-p4-segmentation.md)把最大两段映射到两次任务切换与FXSAVE/FXRSTOR 512B、CR3、iretq，现有5阶段不足以细分；候选顺序为细分探针、FPU惰性、绑定索引与gate_copy scratch；未改代码、候选未实现。
2026-11-27 [WIN-M2 真实 DLL 导出与发布失败清理](../../archive/reports/2026-11-27-windows-m2-real-dll.md)用真实`winpe-stub.dll`导出表替换手写导入桩，新增发布失败负例并以同一VA重新装载两个子任务；专用QEMU连续8轮逐字节通过、host 1223、lint通过；无Windows参考差分，导入闭包/分节权限/TEB/TLS未覆盖，WIN-M2未通过，不改变阶段7或profile。
2026-11-27 [WIN-M3 部分交付](../../archive/reports/2026-11-27-windows-m3-loader-runtime.md)新增`ModuleSet`多模块按名/按序号/转发解析与TEB/PEB/静态TLS模板宿主模型；ring3三DLL+转发器两轮逐字节通过、host 1234、lint通过；无用户GS，动态TLS/运行期TEB/PEB、API-set清单、`DllMain`、堆/错误与参考差分未覆盖，WIN-M3未通过。

2026-11-27 [P5-0 SMP状态所有权设计](../../archive/reports/2026-11-27-p5-0-state-partition.md)按D15完成每CPU/任务级/全局共享/只读状态分类、AP启动与IPI/TLB分期、锁顺序与六项待决，并把调度当前任务迁到`cpu::local`（BSP初值不变）；host 1236、lint与完整36组72轮BIOS通过；未启动AP、未做`-smp 2/4`，7-B未勾选、P6未开始。[设计](../superpowers/specs/2026-11-27-stage7-smp-state-partition.md)
2026-11-27 [P5-1 ACPI/MADT解析与只读探测](../../archive/reports/2026-11-27-p5-1-acpi-madt-host.md)新增RSDP v0/v2、RSDT/XSDT、MADT纯解析与`smp_probe`（物理直映射读表、CPUID与LAPIC自识别），专用`test-smp`在`-smp 2/4`各两轮通过并复用既有启动校验器，剔除SMP行后两种vCPU数输出逐字节相同；host 1245、lint、默认72轮通过；AP未启动（`online=1`），7-B未勾选。
2026-11-27 [P5-2 AP启动原型](../../archive/reports/2026-11-27-p5-2-ap-bringup.md)`prima-x86_64-ostd::smp`实模式→长模式跳板与INIT-SIPI-SIPI，`test-smp-ap`在`-smp 2/4`各两轮通过（`aps=1/3;online=2/4`），非SMP行逐字节相同并复用既有校验器；host 1247、lint、默认72轮通过；AP仅停放，无调度/IPI/TLB/每CPU TSS，7-B未勾选。
2026-11-27 [P5-3a 每CPU GDT/TSS与共享IDT](../../archive/reports/2026-11-27-p5-3a-percpu-gdt-tss.md)GDT/TSS改为每CPU槽，AP装载本槽并从GDTR/TR读回描述符基址，BSP校验BSP+AP基址互异；`test-smp-ap`在`-smp 2/4`各两轮通过（`percpu=1/3;tss=distinct`）并复用既有校验器；host 1248、lint、默认72轮通过；AP仍`hlt`且IF=0，P5-3未完成、7-B未勾选。
2026-11-27 [P5-3b-1 CPL0入口现场每CPU槽](../../archive/reports/2026-11-27-p5-3b1-entry-percpu.md)把`int 0x80`保存块基址与`#PF`的CR2/error/现场帧改为每CPU槽（`%gs:0`索引），每CPU从CPL0执行`int 0x80`与#PF自检，`test-entry`在`-smp 2/4`各两轮通过（`syscall_ok/ctx_ok/fault_ok/frame_ok`等于vCPU数）且同vCPU两轮逐字节相同；顺带修复AP装载本CPU GDT后CS仍为跳板选择子的缺陷（远返回重装）；host 1255、lint、默认36组72轮通过；CPL3/`syscall`快路径/`resume`与可运行队列未分区，AP未进入用户态，P5-3b未完成、7-B未勾选。
2026-11-28 [P5-3b-2 CPL3入口与快路径每CPU分区](../../archive/reports/2026-11-28-p5-3b2-user-fastpath-percpu.md)把CPL3 `int 0x80`/#PF、`USER_FRAME`、`syscall`快路径（每CPU栈/`USER_RSP`/保存块基址）与`resume`跳板改为每CPU槽，每CPU构造最小用户根从CPL3执行写未映射页#PF、`int 0x80`与`syscall`自检，`test-entry`在`-smp 2/4`各两轮通过（`int80_ok/fast_ok/fault_ok/frame_ok/fast_ctx_ok/fast_rsp_ok`等于vCPU数）且同vCPU两轮逐字节相同；顺带修复AP共享跳板根槽位冲突与跨根VA读取；host 1255、lint、默认72轮通过；AP共享跳板根覆盖叶、可运行队列/创建时放置/阻塞恢复/嵌套故障反例未做，P5-3b未完成、7-B未勾选。
2026-11-28 [P5-3b-3 每CPU队列与真实双核负载](../../archive/reports/2026-11-28-p5-3b3-queue-placement.md)引入每CPU可运行队列、owner与单运行者守卫，AP进入真实调度循环运行真实Task；双核同时驻留屏障、跨核SEND/RECV阻塞唤醒、真实SYS_FORK（子随父CPU）与用户#PF内嵌套CPL0 #PF在`test-sched` `-smp 2/4`各两轮通过且同vCPU两轮逐字节相同（本命令用MTTCG）；顺带修复`ICR_INIT`广播简写会重置已上线AP的缺陷；held-launch放置、exec并发与丢唤醒矩阵未做，7-B未勾选。
2026-11-28 [P5-3b-4 held-launch放置、双核exec与丢唤醒矩阵](../../archive/reports/2026-11-28-p5-3b4-launch-exec-lost-wakeup.md)把`SYS_TASK_START`的held-launch、prepared fork与线程创建接入创建时放置，双核同时`SYS_EXEC_REPLACE`换根后完成4轮跨核阻塞/唤醒；修复`SYS_SEND`直投判定使用锁外快照导致的真实丢唤醒；`test-sched` `-smp 2/4`各两轮通过、host 1257、lint与默认72轮通过；Gate内部创建路径、服务管理器流程、程序级fork/exec矩阵与IPI/TLB未做，7-B未勾选。
2026-11-28 [P5-3b-5 Gate创建路径放置与反向丢唤醒](../../archive/reports/2026-11-28-p5-3b5-gate-placement-reverse-wakeup.md)`SYS_GATE_SPAWN_THREAD`/`SYS_GATE_FORK`子任务按客户owner CPU发布（host单测），exec后新映像增加CPU1→CPU0反向4轮跨核阻塞/唤醒（`reverse_ok=2`）；`test-sched` `-smp 2/4`各两轮通过且同vCPU逐字节相同，host 1257、lint、默认72轮与entry/smp-ap/gs3回归通过；Gate端到端、服务管理器held-launch、程序级fork/exec矩阵与IPI/TLB未做，7-B未勾选。
2026-11-28 [P5-3b-6 程序级fork/exec与后置丢唤醒](../../archive/reports/2026-11-28-p5-3b6-program-fork-exec-post-wakeup.md)pre-exec fork子进程并发exec数据页第二映像，父进程exec后核对换根/停放/owner，再做fork/exec后双向一轮唤醒（`forkexec_ok=2`、`post_ok=2`）；`test-sched` `-smp 2/4`各两轮通过且同vCPU逐字节相同，host 1257、lint、默认72轮与entry/smp-ap/gs3回归通过；exec后二次fork触发用户取指缺页，未采用；Gate端到端与服务管理器流程未做，7-B未勾选。
2026-11-28 [P5-4-1 AP LAPIC窗口与有界定向IPI往返](../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md)补齐AP根的LAPIC映射，独立CPL0探针在`-smp 2/4`各两轮完成每个AP的定向ping/pong与主动丢pong的确认超时反例；保留ICR有界轮询并以host替身验证busy时不覆写命令。AP启动`SMP|`行对基线逐字节相同，整份BIOS日志因ELF布局/引导可用帧变化不相同；TLB shootdown的active-CPU、generation/ticket、确认前帧不复用与运行期失败策略未实现，7-B未勾选。 默认完整回归未取得连续PASS：V2一次启动期超时（聚焦双轮通过），N1在完整与聚焦运行均出现`interrupt=0`后超时，根因未定；未据此签署P5。

阶段7工程后继：[Cargo输入源码/NOTICE材料](../../archive/reports/2026-11-08-stage7-cargo-materials.md)，
[源码/验收证据包及73056ba自身远端](../../archive/reports/2026-11-08-stage7-evidence-package.md)，
[L1 LibOS基准与C1自身远端核验](../../archive/reports/2026-11-08-stage7-libos-benchmark.md)，
[C1 COW与前序整改](../../archive/reports/2026-11-07-stage7-cow-benchmark.md)，
[IPC审计排序整改与I1远端后继](../../archive/reports/2026-11-07-stage7-ipc-audit-order.md)，
[I1授权IPC基线与N1远端核验](../../archive/reports/2026-11-07-stage7-ipc-benchmark.md)，
[N1原生基线与G5远端核验](../../archive/reports/2026-11-07-stage7-native-syscall-benchmark.md)，
[G5用户态Gate基线及普通回归](../../archive/reports/2026-11-07-stage7-gate-user-benchmark.md)，
承接[九组CI通过与Gate内核路径基线](../../archive/reports/2026-11-07-stage7-ci-green-gate-baseline.md)，
承接[首次远端CI与准备整改](../../archive/reports/2026-11-07-stage7-ci-remediation.md)，
承接[CI分组与验收身份](../../archive/reports/2026-11-06-stage7-ci-evidence.md)。
阶段7启动：[7-0首片报告](../../archive/reports/2026-11-06-stage7-start.md)与[执行计划](../superpowers/plans/2026-11-06-stage7-execution.md)。首片不关闭任何子轨退出条件。

| 范围 | 入口 | 如何解释 |
|---|---|---|
| 抽象状态与研究目标 | [规范](cosir-primitives.md)、[白皮书](prima-os.md) | 预期语义与研究假设，不是实现证明 |
| 阶段0–4签署 | 上方 SPEC-145–149 | 以各自退出条件及证据范围为限 |
| 阶段5签署 | [SPEC-152](../../archive/reports/2026-10-27-stage5-exit-signoff.md) | 有界 profile v2 冻结；D1–D10 范围确认；BLK-003 按阶段5范围关闭；不表示完整 POSIX/Linux 兼容 |
| 阶段6签署 | [SPEC-153](../superpowers/reports/2026-12-18-stage6-exit-signoff.md) | 有界 Linux profile v1 与 D12 八成员冻结；S6-D1–D5/X1–X4 按签署范围确认；D11/D13/D14/S6-X3 限定保留；项目所有者签署（非外部第三方认证），不改阶段7状态 |
| 签署后整改 | [SPEC-150](../../archive/reports/2026-10-17-stage1-review-remediation-spec150.md)、[151](../../archive/reports/2026-10-18-stage1-open-issues-spec151.md)、[阶段2 IPC](../../archive/reports/2026-10-18-stage2-ipc-review-remediation.md)、[阶段3](../../archive/reports/2026-10-18-stage3-review-remediation.md)、[1–4复核](../../archive/reports/2026-10-18-stage1-4-implementation-review.md) | 旧签署后的局部修订，不抹去旧报告 |
| 阶段6首轮复核整改（e37c46f） | [RV-1–RV-7审查](../../archive/reports/2026-11-06-stage6-implementation-review.md)、[整改](../../archive/reports/2026-11-06-stage6-review-remediation.md) | 当时登记≤1279交付边界和1024帧预算；修复审计容量/游标、合并D17表并加personality门禁；RV-1上限由下行后继解除，历史发现保留 |
| 阶段0–6跨层整改 | [审查与整改](../../archive/reports/2026-11-06-stage0-6-review-remediation.md) | 共享能力持有者、旧代次容器清理、IPC/Task完整预检、Linux信号/writev与Namespace路径/计数；实际验证及保留边界见报告 |
| RV-1审计承载后继 | [契约](../superpowers/specs/2026-11-06-gate-request-audit-history.md)、[报告](../../archive/reports/2026-11-06-gate-request-audit-history.md) | 请求根历史保存在既有交付审计，解除通用历史槽对交付的累计上限；通用预算/只追加历史/审计fail-stop保持；实际验证范围见报告 |
| OSTD 跨项目复用 | [契约](../superpowers/specs/2026-10-24-asterinas-reuse-design.md)、[验证](../../archive/reports/2026-10-24-asterinas-reuse-report.md)、[来源与许可](../architecture/asterinas-provenance.md) | 对齐/临界区、[POD/缓冲](../superpowers/specs/2026-10-24-asterinas-pod-buffer-design.md)及[一次发布](../superpowers/specs/2026-10-24-asterinas-once-publication-design.md)后继；不等于完整框架 soundness 或 SMP |
| 原生运行时/服务 | [SPEC-130](../../archive/reports/2026-10-16-stage4-closure-report.md)、[握手/路径后继](../../archive/reports/2026-10-24-native-runtime-service-report.md)、[主题包](../architecture/topics/runtime.md) | 原生应用/服务收口不等于 POSIX 完整实现 |
| 阶段5当前子集 | [M20](../../archive/reports/2026-10-23-stage5-m20-compat-final.md)、[M21](../../archive/reports/2026-10-23-stage5-m21-exit-review.md)、下方里程碑表 | 分别记录已覆盖、限制与未签署条件 |
| 阶段5余项/阶段6入口 | [收尾路线图](../superpowers/plans/2026-10-22-stage5-completion-roadmap.md) | 计划；其中旧基线的“未实现”由后继报告限定，不当成当前摘要 |
| S6-M3/M4 进程与差分后继 | [统一验收](../../archive/reports/2026-11-02-stage6-process-and-differential.md) | 87–89、pthread/进程/M3与原始审计双轮通过；完整72/72及有界出口复核通过 |
| 阶段6实现复核 | [独立复核](../../archive/reports/2026-11-06-stage6-implementation-review.md) | 独立复现 host 1118/1119、lint、TCB、Linux同源差分与完整BIOS 72/72；2项中等、4项低风险与1项契约漂移；不改变阶段状态与勾选 |
| S6-M4 上下文/信号/线程 | [P1/P2与专用镜像构建](../../archive/reports/2026-11-01-stage6-context-signals-threads.md) | 83–86、TaskContext、GPR/FXSAVE、Linux信号和共享线程/futex；仅编译/构建，未执行任何测试，非阶段退出 |
| S6-M2/M3 停车装载与LibOS | [受管理装载与真实制品镜像构建](../../archive/reports/2026-11-01-stage6-managed-linux-loader.md) | 79–82、manifest v3、用户态profile草案、六applet差分工程；仅编译/构建，无运行证据，非阶段退出 |
| S6-M2 私有映像容量 | [526页、额度失败与再次exec](../../archive/reports/2026-10-31-stage6-exec-frame-capacity.md) | 私有640页及相关全局预算，普通段仍149页；host/QEMU范围分开，非冻结busybox运行 |
| S6-M2 按需 ELF 输入 | [元数据逐条读取与失败退栈回收](../../archive/reports/2026-10-31-stage6-streamed-elf-input.md) | 原生 exec 移除 1 MiB/首个 4 KiB 程序头限制；W7 稀疏输入仅需两页段数据，非 526 页 busybox 或 Linux 运行 |
| S6-M1 审计停止裸机验证 | [七个边界与停止调用变异](../../archive/reports/2026-10-30-stage6-audit-stop-qemu.md) | 专用配置 14 轮 QEMU 验证耗尽后停止与保存状态；非 Gate/Request 接线或 G1–G3 |
| S6-M1 审计停止控制器 | [首次诊断与全局停止](../../archive/reports/2026-10-30-stage6-audit-fail-stop.md) | 私有等待耗尽不重试，分派/调度/IRQ 停止；host 耗尽测试及既有回归，非 Gate G1–G3 |
| S6-M1 普通控制失败审计 | [原始尝试、身份及返回错误](../../archive/reports/2026-10-31-stage6-gate-control-rejections.md) | 四个入口在参数解码前预检，拒绝只追加尝试事件；host容量极限及G1范围见报告，非75/76或完整G2/G3 |
| S6-M1 Ready 挂接准入 | [未决返回与恢复续体](../../archive/reports/2026-10-31-stage6-gate-admission.md) | 共用准入拒绝旧 IPC/等待/恢复/重启/信号续体；24 个 host 拒绝组合及 ring3 注入反例，非完整 G2/G3 |
| S6-M1 trap 与 G1 | [四个控制入口与两种硬件陷入](../../archive/reports/2026-10-31-stage6-gate-dispatch.md) | 73/74/78/88、原生号先截获、只写rax、信号保留、wait重试与输出失败；75/76及完整G2/G3未完成 |
| S6-M1 门控对象与请求生命周期 | [预留、队列、交付、一次性答复与清理](../../archive/reports/2026-10-31-stage6-gate-lifecycle.md) | 真实内核表上的 attach/trap/wait/reply/abort、FIFO 晋级、客户端销毁与服务者孤儿化；host 反例，未分配 ABI、未接 trap、非 G1–G3 |
| S6-M1 私有等待前置 | [真实登记与不可警报完成](../../archive/reports/2026-10-30-stage6-private-completion-waits.md) | Task cookie/每次阻塞代次、销毁清理、公共/私有预算隔离；host 内核表测试，Gate 尚未接入，非 G1/G2 |
| S6-M1 内存事务前置 | [真实页表预检与 COW 回滚](../../archive/reports/2026-10-30-stage6-user-copy-transactions.md) | 原生输出/IPC/wait 共用全范围预检；真实帧归属耗尽回滚与 W9 跨页 COW；非 Gate 接线/G3 |
| S6-M1 当前评审阻塞收口 | [R1–R6 整改与 D14 原型](../../archive/reports/2026-10-29-stage6-m1-blocker-closure.md) | M1a 协议与候选 A 技术设计评审通过；u64 权限、host 模型、7-A ring3 人格桩 QEMU 双轮；未接线 Gate，非阶段退出 |
| S6-M1 六项决定复审 | [R1–R6 静态预审](../../archive/reports/2026-10-29-stage6-m1-decision-review.md) | 当时六条路线保留，取消/复制/权限/容量协议需修订；静态报告无运行证据；当前收口见上行 |
| 阶段6–7前置裁决 | [D11–D16](../superpowers/specs/2026-10-28-stage6-7-release-decisions.md) | 范围裁决：白名单/`AT_RANDOM`/多 LibOS 顺序/SMP 前置/阶段 7 子轨；不是实现证据，不签署阶段，不启动阶段 6 |
| 阶段6准备性证据 | [装载一致性切片](../../archive/reports/2026-10-28-stage6-loader-slice.md) | host 单测 + 本地静态 busybox 装载演练 + lint/全套件；只证明装载计划与初始栈，不证明任何 Linux 二进制可运行，阶段状态不变 |
| 阶段6机械项与冻结台账 | [冻结台账与装载机械项](../../archive/reports/2026-10-30-stage6-freeze-ledgers.md) | D17 调用号/权限位序冻结、`auxv` 单一键源、当时映像字节窗口、白名单 526 页复核；输入/容量由后继推进；host + lint + BIOS 套件，非 Gate 接线，不勾选退出条件 |
| 历史切片与反例 | [全量目录](../architecture/catalog.md)、[主题阅读链](../architecture/topics/README.md) | 文件不因未进入精选表而失效；必须保留失败与后继 |

2026-10-18 压缩前记录保存在[历史版本](https://github.com/Alma1314/PrimaOS/blob/a434a2f0c515ac3421e999be3c436b7d7c6c5313/Prima%20OS%20%E5%AE%9E%E7%8E%B0%E9%98%B6%E6%AE%B5.md)。本次重构前版本可用 `git show d48d5ef:Prima\ OS\ 实现阶段.md` 查看；[整理报告](../../archive/reports/2026-10-23-documentation-restructure-report.md)记录陈旧摘要的修正依据。

VFS 后继实现与验证见[LibOS 基础重构报告](../../archive/reports/2026-10-23-vfs-libos-foundation-report.md)：原生打开对象、普通文件延迟回收和数据边界修复；不改变阶段出口勾选。

musl 后继实现见[调用边界与 fd/stdio 报告](../../archive/reports/2026-10-24-musl-port-boundary-report.md)：fcntl、fdopen/已有 append、向量 I/O、汇编边界与锁定构建；不改变阶段出口勾选。

内核句柄与 Lean 后继补强见[验证报告](../../archive/reports/2026-10-24-kernel-handle-model-report.md)：generation 耗尽永久退役、权限未知位拒绝、分配失败不推进逻辑 CapId，以及单槽任意后续迁移中的旧句柄不复活证明；证据分层及未覆盖项以报告/Lean 映照为准，不改变阶段签署。

2026-10-31 后继见[有限槽表组合证明](../../archive/reports/2026-10-31-kernel-handle-table-proof.md)：逐槽投影、跨槽隔离、整表良构及任意后续序列旧句柄不复活；10 条一般 Lean 定理与真实 Rust 有界遍历，不构成 Rust 源码 refinement proof，阶段勾选不变。

同日[源码细化后继](../../archive/reports/2026-10-31-rust-handle-source-refinement.md)直接提取生产 Handle::new/next_generation，完成 5 条条件性源码细化定理及 Rust 语义 mutation 拒绝；限构造器和 generation 更新核心，不等于整张 Rust 槽表或完整内核证明。 与主分支阶段6冻结台账的整合验证见同报告末节。

原生运行时与服务后继见[握手/路径重构报告](../../archive/reports/2026-10-24-native-runtime-service-report.md)：Hello 一致性验证、顺序分片、双路径事务重置与单次消费；仍限单客户端/单在途，未改变阶段签署。

Asterinas OSTD 复用后继见[移植报告](../../archive/reports/2026-10-24-asterinas-reuse-report.md)：
对齐工具、StaticCell 原子互斥/IRQ guard、裸入口布局与不返回调度边界；不引入完整上游内核或修改阶段签署。

Asterinas 参考续篇见[POD 与恢复帧报告](../../archive/reports/2026-10-24-asterinas-pod-buffer-report.md)：
字节视图的类型审计、TSS 下沉与恢复帧的溢出/借用/锁边界。验证范围以该报告为准，不改变阶段勾选或前轮超时结论。

Asterinas 一次发布后继见[报告](../../archive/reports/2026-10-24-asterinas-once-publication-report.md)：Once错误/unwind重试、所有权析构及根/镜像描述整体发布；完整验收超时仍未收口，未改变阶段签署。

fork 续执行与进程边界后继见[报告](../../archive/reports/2026-10-24-fork-continuation-report.md)：
COW写保护后同步TLB、分配失败回收、musl子退出与四字节跨页/COW等待输出；没有修改阶段签署。

本批增量见[2026-10-25 缺口补强记录](../../archive/reports/2026-10-25-stage5-gap-closure-report.md)：启动栈空间、syscall保护页、托管退出交接、fork FPU继承及Rust最小工作目标；本次验证范围按报告解释。
[profile v2](../superpowers/specs/2026-10-25-stage5-profile-v2.md)保留提案；D6用户选定的原生单线程std A已验证，整体阶段签署仍待最终评审。

本次后继代码及待办见[阶段0–5工作记录](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)：
本地能力位置/事件组合、Task栈guard、独立fork能力视图、认证VFS/OFD/socket holder、exec新crt、信号/线程/IRQ及D6 A均已取得本轮有界证据。
遵照用户要求先完成实现再统一测试；最终完整68轮通过，历史失败保留。下表按实际范围更新；组织级退出勾选已由 [SPEC-152](../../archive/reports/2026-10-27-stage5-exit-signoff.md)（2026-10-27）签署。

POSIX std后继（2026-10-27）见[工作契约](../superpowers/specs/2026-10-27-posix-std-backend-design.md)与
[本次报告](../../archive/reports/2026-10-27-posix-std-backend-report.md)：独立Prima Unix/musl目标与完整std模块接入；
原A子集和组织级签署边界保留，具体支持范围以R3及台账为准。
[文件I/O与接收归账续做](../../archive/reports/2026-10-27-posix-std-file-io-report.md)已通过单次完整36组72/72轮、workspace1020、lint、三种Rust模式Clippy与compat；V4扩展和I1新归账按契约范围解释。

阶段 1～5 后继复核见[2026-10-31 整改报告](../../archive/reports/2026-10-31-stage1-5-regression-remediation.md)：VFS 空文件内容别名、musl 检查假 PASS 与干净工作树聚焦验收修复；验证结果与限制以报告为准，阶段签署范围不变。

### 分批验证记录

以下按原验证日期保留范围、失败和后继。日期对应当次输入，早期的“未做”或“待验收”只描述当时版本。更新当前结论请使用上方证据索引与各阶段退出表。

#### 2026-12 验证批次

- 2026-12-06 [RedoxFS 默认替换](../superpowers/reports/2026-12-06-redoxfs-default-replacement.md)：Store/Linux Local 与共享数据面采用 0.9.1，PVFS 删除；host 1482/0/1、lint、完整 72 轮、Linux 11×2 与异步/恢复 13×2 通过；代理同干净基线超时、FS-R3 在该报告时点仍未完成（真实盘后继见上行）。
- 2026-12-05 DRV-3b virtio-blk 写/flush/越界：同一独立调用内以两个可读数据描述符写扇区 1/2（`used.len=1`）、`T_FLUSH` 完成、双可写描述符读回 1024 B 与状态（`used.len=1025`）并逐字节核对驱动程序模式，容量之上扇区由设备返回 IOERR（`BLK|write=1;len=1`、`flush=1;len=1`、`reread=1;len=1025`、`bound=1;bst=1`）；只读设备与故障注入未做。
- 2026-12-05 DRV-3a virtio-blk 只读：独立 QEMU 调用（`virtio-blk-pci,disable-legacy=on,queue-size=128`，1af4:1042，16 MiB 已知模式盘、cache=none）内枚举、映射窗口、协商 VERSION_1、建立队列与 DMA，以只读头+512 B 数据+1 B 状态三描述符链读扇区 0/9，`used.len=513`、状态 0、逐字节模式核对成立（`BLK|queue=128`、`cap=32768`、`read=1;len=513;st=0`）；默认镜像与 test-pci 不变；host 1381、lint、feature clippy、test-blk 两轮、test-pci 两轮与默认 36 程序/72 轮通过；写/flush、边界、故障与块服务未做。
- 2026-12-05 DG-7-3c 混合方向链：`submit_chain_mixed` 区分设备只读/可写描述符，完成容量只累加可写段；QEMU `virtio-rng` 只读头+可写尾链完成 `len=8`（`PCI|mix=1;mlen=8`），既有 chain/vq/rst 行不变；host 1381、lint、test-pci 两轮与默认 36 程序/72 轮通过。
- 2026-12-05 DG-7-3b virtio 描述符链：`VirtQueue` 支持 `NEXT` 链（按 `% size` 连续分配/环回、仅头完成、整链容量校验、一次释放整链），背压为从游标起的连续空闲数；QEMU `virtio-rng` 双描述符链完成 `len=16`（`PCI|chain=1;clen=16`），既有 vq/rst 行不变；host 1380、lint、test-pci 两轮与默认 36 程序/72 轮通过。
- 2026-12-05 DG-7-5a 设备拆除与重绑：修复异常源表把高水位计数兼作 id 分配器的缺陷（销毁只留空槽，累计 4 次创建后 IRQ 线永久不可再建），改为单调 `next_id` + 空槽复用；探针见证窗口/IRQ/DMA 释放后同资源可重新授权、旧句柄 `DeadDevice`、DMA 代次递增（`PCI|rbind=1;stale=1;irqrb=1;depoch=1`）；host 1378、lint、test-pci 两轮与默认 36 程序/72 轮通过；真实驱动崩溃与在途 DMA 未验证。
- 2026-12-05 DG-7-4a virtio 复位与旧完成拒绝：`VirtQueue` 增加 reset（清空在途/清零 idx/代次递增）与 reprogram；设备复位→重协商 VERSION_1→DRIVER_OK 后注入旧代次完成被 EINVAL 拒绝，清零后新请求完成（`PCI|rst=1;rbad=1;reok=1`）。host 1376、lint、test-pci 两轮与默认 36 程序/72 轮通过。
- 2026-12-05 DG-7-3a virtio 队列校验与背压：`VirtQueue`（队列 0、单描述符、≤64 槽）校验 used id/len 与槽位复用，发布 release fence、完成 acquire fence；QEMU 填满 8/8 后第 9 个请求 EAGAIN，10 次完成零非法。host 1375、lint、test-pci 两轮与默认 36 程序/72 轮通过。
- 2026-12-05 DG-7-2d IRQ 风暴预算：每线 1 个 PIT tick 内最多 256 次投递（约 25.6 kHz），超限保持屏蔽、丢弃唤醒并锁存 storm；`SYS_DEV_IRQ_STATUS=99` 返回投递/丢弃/storm，解除掩码清除锁存并记 `IrqStorm` 审计。host 1373、lint、test-pci 两轮与默认 36 程序/72 轮通过；真实风暴注入未做。
- 2026-12-05 DG-7-2c virtio-rng 队列见证：BETA 探针经 MMIO 窗口与 DMA 登记接受 `VIRTIO_F_VERSION_1`、编程队列 0（size 8）、notify 并轮询 used，取回 16 字节随机量（`PCI|rng=1;rq=8;rlen=16;rok=1`）；完成后复位设备并按顺序解除 DMA/MMIO。host 1372、lint、test-pci 两轮与默认 36 程序/72 轮通过。
- 2026-12-05 DG-7-2b DMA 缓冲登记：`SYS_DEV_DMA_REGISTER/UNREGISTER`（97/98）把已存在的物理连续 Segment 区段登记为 DMA 缓冲，方向/epoch 固定，重复 EAGAIN、登记存活时销毁忙碌、非 boot 任务 EACCES、任务退出清理；无 IOMMU 不宣称隔离。QEMU 探针登记 1 页段、映射写读、解除后销毁。host 1372、lint、test-pci 两轮与默认 36 程序/72 轮通过。
- 2026-12-05 DG-7-2 IRQ/DMA 契约：冻结 DRV-0 平台的独占线所有权、合并 pending 与风暴预算；无 IOMMU 的 DMA 缓冲须物理连续、按方向/epoch 独占登记，静默前不得释放，不宣称隔离；切片 2b–2e。纯设计。
- 2026-12-05 DG-7-1c-d 设备窗口授权：`dev_ioport_create`/`dev_mmio_create`/`dev_irq_create` 要求执行体来自 boot 服务映像段（`USER_SEGMENT_ID_FIRST`）；INIT 与平台任务预置，`task_create` 按 code Segment 判定，fork/线程不继承、exec 清除；拒绝 EACCES 且无新 Capability/审计事件，管理器继续向驱动分派窗口 Capability。host 1371、lint、test-pci 两轮与默认 36 程序/72 轮通过；事件/回执逐字节不变。
- 2026-12-05 DG-7-1c-b MMIO 映射：窗口能力→自身 vspace 页对齐映射（PCD/非执行）→16 条记录；映射存活时销毁 EAGAIN、fork/exec 拒绝、任务退出清除；QEMU 以 RAM 窗口读回 ELF magic 证机制，BAR 的 map/越界/重复/忙碌/解除成立，`virtio-rng` common `device_feature` 经 4 字节自然宽度读得 `0x3000_0000`（早先的 0 源于取到零帧缓冲 BAR 与逐字节读截断，已纠正）。host 1370、lint、test-pci 两轮与默认 72 轮通过。
- 2026-12-05 DG-7-1c-a MMIO 窗口能力：设备范围显式化为 I/O/MMIO/IRQ 并把设备表移入 arena（State 13312→13128 B），`SYS_DEV_MMIO_CREATE=94` 铸 `{Derive,DevMMIOR,DevMMIOW,DevDestroy}` 并拒绝零长/未对齐/溢出；映射 95/96 未实现。host 1367、lint、test-pci 两轮与默认完整 36 程序/72 轮通过。
- 2026-12-05 DG-7-1b-3 真实 BAR 登记：探针登记 pc-i440fx 6 条 firmware BAR，virtio 4 KiB MMIO BAR 整窗授权、越界拒绝、其他设备不继承；`test-pci` 两轮一致、host 1366、lint 通过；默认镜像/kernel 未变。
- 2026-12-05 DG-7-1b-2 真实 QEMU PCI 枚举：端口 syscall 增加 1/4 字节宽度并校验整个访问区间（0 兼容旧调用），`PortPciConfig` 改用双字访问（QEMU 忽略地址端口的字节写）；BETA 探针在 pc-i440fx 枚举 bus 0 得 6 端点（含 `virtio-rng-pci` 1af4:1005），窄能力对数据端口 4 字节访问被拒（`deny=1`）；`test-pci` 两轮通过、host 1366、lint 与默认完整 36 程序/72 轮通过；默认镜像与事件不变。
- 2026-12-04 DG-5-4b-3b G1 组模型：组 id 不复用、成员不可变、两阶段销毁与预检原子性；host 1348（+5）、lint 通过；未接内核。
- 2026-12-04 DG-5-4b-3a G1 契约：组 id/不可变成员/组根与监督者销毁副本/原子预检与失败状态；G1 已选定，纯设计。
- 2026-12-04 DG-5-2d-3e QUERY 扩展：探针查询 seq=1 得 COMPLETE 记录页、seq=2 得 NOT_FOUND；`test-async` cases=11×2、完整 QEMU 36/72 exit=0。
- 2026-12-04 DG-5-4b/4c 监督/重启契约：内核启动的监督者、Store 段归监督者、G1/G2 终止选项与重启顺序；纯设计。
- 2026-12-04 DG-5-2d-3e QUERY 探针：恢复会话空闲时查询 seq=1 回 COMPLETE 并取回记录页；test-async cases=11×2、host 1343（+1）、lint 通过；依赖活动会话。
- 2026-12-04 DG-5-2d-2e 恢复去重探针：关闭/重连后同序号重发命中记录页，完成页 status 0 且 fd 相同；`test-async` 两轮 cases=11、host 1342、lint 通过；未覆盖重启。
- 2026-12-04 DG-5-2d-2d opt-in 恢复数据面：`ASYNC_OPEN_RECOVERY` 会话经请求表执行，普通路径不变；host 1341、lint、QEMU 36/72 exit=0；无客户端发送该 tag。
- 2026-12-04 DG-5-2d-2c 服务 WAL 句柄：长期持有日志、`ASYNC_CONFIRM` 校验/acknowledge、无 WAL 返回 ENOSYS；host 1341、lint、完整 QEMU 36/72 exit=0；默认客户端不发确认，批量未记录。
- 2026-12-04 DG-7-1a PCI/BAR 解析：类型 0 端点、32/64 位 MMIO 与 I/O BAR 探测、对齐拒绝；host 1340（+4）、lint 通过；无硬件访问。
- 2026-12-04 DG-5-2d-3d WAL 压实：跟踪记录重建、已回收丢弃、EffectPending 保留、小目标 Full 不影响源；host 1336（+3）、lint 通过；无原子切换/服务接线。
- 2026-12-04 DG-5-2d-3c ACK 水位：按 cookie 回收已结算表项、未结算整体拒绝、旧序号 Retired；host 1333（+3）、lint 通过；未接协议/WAL 未压实。
- 2026-12-04 DG-4-2b RedoxFS Disk/Prima Storage 适配见证：探针 6 项 host + 固定上游裸机核心检查通过；未接 Store/无持久化。
- 2026-12-04 DG-5-2d-2b Store WAL 初始化：Store 段 6→26 页，WAL 位于 offset 24576（staging 占 4096..23680），启动格式化/重开，未记录请求；host 1330、lint、完整 QEMU 36/72 与 stage1 通过。
- 2026-12-04 DG-5-2d-3b-1 attach/watermark：不发布重建、按 cookie 恢复序号水位并饱和；host 1330（+2）、lint 通过；OPEN 回复与客户端续发未接。
- 2026-12-04 DG-5 重连身份：冻结身份仅含 Task cookie+序号、服务按 WAL 水位续接、禁止序号重置复用；纯设计。
- 2026-12-04 DG-5-2d-2a WAL 段访问：冻结 offset 4096/20480 B 布局与“审计 unsafe 切片”方案及五条不变量；纯设计，未接线。
- 2026-12-04 DG-5-2c-2 段头代次：重开后在 `Instance` 后更新段头并重算 CRC，段头 epoch 与当前实例一致；host 1328、lint 通过；未接线。
- 2026-12-04 DG-5-2d-3a 客户端查询决策：Complete 返回、InProgress 有界等待、Unknown 仅幂等重试、已发送的 NotFound 放弃；host 1328（+3）、lint 通过；未接线。
- 2026-12-04 DRV-0 平台冻结：QEMU 8.2.2/i440fx/qemu64/128M、virtio-blk/net/rng 插槽与队列、独立测试盘；q35+intel-iommu 候选待单独验证；纯设计。
- 2026-12-04 DG-7-0 设备公共契约：冻结授权/所有权/MMIO/IRQ/DMA/队列/重置与回收义务；纯设计，平台待 DRV-0、无驱动实现。
- 2026-12-04 DG-6-0 进程/线程/装载事务契约：冻结 profile 门、装载发布/回滚、TLS/TEB、退出/继承/APC 与共享 root 唯一修改者；纯设计，不改门禁。
- 2026-12-04 DG-5-3a 对账首规则：单操作独占创建可判 Applied/NotApplied，其余 Unknown，不伪造完成页；host 1325（+3）、lint 通过；未接线。
- 2026-12-04 DG-5-4a 监督者重启预算：默认 5 次/10 ms 起翻倍至 1000 ms/总期限 10 s，成功重置、epoch 耗尽 fail-closed；host 1322（+4）、lint 通过；未接线监督任务。
- 2026-12-04 DG-5-2d-1 bulk v2 批恢复包装：批单位去重、Effect 先于执行、Result 失败不回复成功、旧实例 OPEN 为 StaleHandle；host 1318（+5）、lint 通过；未接线服务。
- 2026-12-04 DG-5-2c 请求表重建与去重：`RequestLog` 重开重建、按 `ClientRequestId` 去重、`Unknown` 只从 EffectPending 进入、表满不半写；扫描补齐尾部校验失败丢弃。host 1313（+6）、lint 通过；未接线服务，DG-5 不关闭。
- 2026-12-04 合并 `codex/dg3-remaining-quotas`：OFD 取 owner 局部句柄/全局 9/每 owner 8，并保留主分支内核能力空间聚合（每空间 8）；页表根计费合并初始根登记与真实回滚/guest `table_quota` 探针；审计单域 14336/用户 15360/内核 1024。host 1303、lint、完整 72 轮、普通 Linux 22 轮、代理、`test-sched`/`test-shootdown`（`table_quota=1`）2/4 vCPU 各两轮、gate-audit dispatch 双轮通过；详见[合并复核](../superpowers/reports/2026-12-04-codex-dg3-merge.md)。
- 2026-12-04：DG-3 会话/OFD（每 owner 8、全局 9、局部句柄映射）、页表帧（128/域）、审计域预算与漏接整改；host 1289、lint、完整 72 轮、普通 Linux 22 轮、代理、SMP 调度/shootdown 2/4 vCPU 各两轮、审计 dispatch 双轮通过；CPU/设备计量、共享能力域聚合及 G7 仍缺，不勾选 7-A/7-C。
- 2026-12-03：STAB-4f 按能力空间的共享 Segment 物理帧配额——`SegmentObject.owner_space` 在创建时快照（用户段归创建者 `task_domain`，平台/boot/exec 内核段归 0 并豁免），`MAX_SEGMENT_FRAMES_PER_SPACE=1536`，准入在 `create_segment_object` 取帧前，计数由段表现算、销毁即降。首版 256 使完整 72 轮 W7 `stage5_exec` 以 121 退出（同域 526+894 页压力被域限提前拒绝，预期全局 `ENOSPC` 变 `ENOENT`），改 1536 后 W7 两轮通过；完整 `36 programs, 72 runs`、test-linux、test-linux-proxy、test-sched/test-shootdown `-smp 2/4` 各两轮、host 1276、lint、docs 通过；7-C 未勾选，DG-3 审计/句柄/CPU 维度与组织级复核未做。

#### 2026-11 验证批次

- 2026-11-28：P5-3b-6 程序级 fork/exec 与后置丢唤醒——pre-exec fork 子进程并发 exec 数据页中的第二映像，父进程 exec 后核对换根、停放与 owner；随后完成 fork/exec 后双向唤醒（`forkexec_ok=2`、`post_ok=2`）；`test-sched` `-smp 2/4` 各两轮通过且同 vCPU 逐字节相同；exec 后二次 fork 触发用户取指缺页，未采用并登记；host 1257、lint、默认 72 轮与 entry/smp-ap/gs3 回归通过；Gate 端到端、服务管理器 held-launch 与 IPI/TLB 未做，7-B 未勾选。
- 2026-11-28：P5-3b-5 Gate 创建路径放置与反向丢唤醒——`SYS_GATE_SPAWN_THREAD`/`SYS_GATE_FORK` 创建的子任务按客户 owner CPU 发布（host 单测规则），exec 后新映像增加 CPU1→CPU0 反向 4 轮跨核阻塞/唤醒（`reverse_ok=2`）；`test-sched` `-smp 2/4` 各两轮通过且同 vCPU 两轮逐字节相同；host 1257、lint、默认 72 轮与 entry/smp-ap/gs3 回归通过；Gate 端到端双核、服务管理器 held-launch、程序级 fork/exec 矩阵与 IPI/TLB 未做，7-B 未勾选。
- 2026-11-28：P5-3b-4 held-launch 放置、双核 exec 与丢唤醒矩阵——`SYS_TASK_START` 的 held-launch、prepared fork、`SYS_THREAD_CREATE`/`SYS_CLONE` 接入创建时放置；双核同时 `SYS_EXEC_REPLACE` 换根后 4 轮跨核阻塞/唤醒；`test-sched` `-smp 2/4` 各两轮通过（`launch_ok=1`、其余新增四项等于活动CPU数，同vCPU两轮逐字节相同）；修复 `SYS_SEND` 直投判定使用锁外快照导致的真实丢唤醒（发送原语返回锁内判定）；host 1257、lint、默认 72 轮与 entry/smp-ap/gs3 探针回归通过；Gate 内部创建路径、服务管理器 held-launch、程序级 fork/exec 矩阵与 IPI/TLB 未做，7-B 未勾选。
- 2026-11-28：P5-3b-3 每 CPU 可运行队列与真实双核负载——每 CPU 队列/owner/单运行者守卫，AP 进入真实调度循环运行真实 Task，双核同时驻留屏障、跨核`SEND`/`RECV`阻塞唤醒、真实`SYS_FORK`（子随父CPU）与用户#PF内嵌套CPL0 #PF在`test-sched` `-smp 2/4`各两轮通过（十项计数等于活动CPU数、同vCPU两轮逐字节相同；本命令用MTTCG）；顺带修复`ICR_INIT`广播简写会重置已上线AP的缺陷；held-launch放置、exec并发与丢唤醒矩阵未做，7-B未勾选。
- 2026-11-27：GS-3 每 CPU GS 区——`CpuLocal` 含索引/APIC ID/当前 Task，`gs3-probe` 下 `current_index()` 经 `%gs:0` 读取，AP 入口安装本区并记录索引、GS 基址、`%gs`/CPUID APIC ID；`test-gs3` 在 `-smp 2/4` 各两轮通过（`index_ok/base_ok/apic_ok/cpuid_ok` 均等于 vCPU 数），host 1254、lint、默认 72 轮通过，GS-1/GS-2 与 P5-2 探针复跑通过；普通镜像不安装 GS 区、AP 仍 parked，7-B 未勾选。
- 2026-11-27：P5-3a 每 CPU GDT/TSS/共享 IDT——GDT/TSS 改为每 CPU 槽，AP 入口装载本槽并从自身 GDTR/TR 读回描述符基址，BSP 校验 BSP+AP 基址互异；专用 `test-smp-ap` 在 `-smp 2/4` 各两轮通过（`percpu=1/3;tss=distinct`）并复用既有启动校验器；host 1248、lint、默认 72 轮通过；AP 仍 `hlt` 且 IF=0，无调度/IPI/TLB，P5-3 整体未完成、7-B 未勾选。
- 2026-11-27：P5-2 AP 启动原型——`prima-x86_64-ostd::smp` 实模式→长模式跳板与 `kernel::smp` INIT-SIPI-SIPI，专用 `test-smp-ap` 在 `-smp 2/4` 各两轮通过（`aps=1/3;online=2/4`），剔除 SMP 行后两种 vCPU 数输出逐字节相同并复用既有启动校验器；host 1247、lint、默认 72 轮通过；AP 仅 `hlt` 停放，无调度/IPI/TLB/每 CPU TSS，7-B 未勾选。
- 2026-11-27：P5-1 ACPI/MADT 解析与只读探测——RSDP v0/v2、RSDT/XSDT、MADT 纯解析加 `smp_probe`（物理直映射读表、CPUID 与 LAPIC 自识别），专用 `test-smp` 在 `-smp 2/4` 各两轮通过并复用既有启动校验器，剔除 SMP 行后两种 vCPU 数输出逐字节相同；host 1245、lint、默认 72 轮通过；**AP 未启动**（`online=1`），7-B 未勾选、P5 未签署、P6 未开始。
- 2026-11-27：P5-0 SMP 状态所有权设计——按 D15 把每 CPU/任务级/全局共享/只读状态分类，给出 AP 启动与 IPI/TLB 分期、锁顺序与六项待决；把调度当前任务从全局静态迁到 `cpu::local`（BSP 初值与 `init()` 不变），越界 CPU 索引拒绝；host 1236、lint、完整 BIOS 36 组 72 轮通过；未启动 AP、未做 `-smp 2/4`，7-B 未勾选，P6 未开始。
- 2026-11-27：WIN-M3 部分交付——导出目标区分函数/转发器，新增按序号查找与 `ModuleSet` 多模块解析（大小写/`.dll` 后缀归一、转发限深 8）；新增 TEB/PEB 冻结子集与静态 TLS 模板宿主模型；ring3 原型改为三 DLL 导入，`winpe-fwd.dll!Fwd` 经转发链落到 `winpe-stub.dll!Stub`，结果 42 只能由三条导入共同取得；专用 QEMU 两轮逐字节通过、host 1234、lint 通过；kernel 无用户 GS，动态 TLS/运行期 TEB/PEB、API-set 清单、`DllMain`、堆/错误与参考差分未覆盖，WIN-M3 未通过。
- 2026-11-27：WIN-M2 补片——真实 `winpe-stub.dll` 导出表解析替换手写导入桩，EXE IAT 绑定真实导出地址并按首选基址 R+X 映射 DLL；新增发布失败负例（held Task 已建立 R+X 代码映射后强制映射失败，销毁 Task、解除暂存映射并验证 VA 已释放，再用同一 VA 成功装载两个子任务）；专用 QEMU 两轮各两次装载、连续 8 轮通过、日志逐字节相同，host 1223、lint 通过；首次含负例运行出现一次未复现的 `task_create_held` 失败并已登记；无 Windows 参考差分、导入闭包/分节权限/TEB/TLS 未覆盖，WIN-M2 未通过。
- 2026-11-26：P4-1 Gate递送/恢复分段确认——把queue-deliver(约48%)与deliver-reply(约29%)映射到两次任务切换、FXSAVE/FXRSTOR 512B、CR3与iretq，确认现有5阶段不足以细分；候选排序先补细分探针，再评估FPU惰性、绑定索引与gate_copy scratch；未改代码、候选未实现。
- 2026-11-26：P4-0 Gate/IPC分段测量基线——I1(64)与N1(128)各两轮、G5(128)两轮5阶段；本机G5的queue-deliver约占内核时间48%、deliver-reply约29%；记录宿主争用与TCG限制、静态候选，未改代码、未设门限；P3仍待组织级复核、7-A未勾选。
- 2026-11-25：P3-4 收口材料——P3-0…P3-3交付清单、汇总命令（host 1181、musl 7、lint、V1–V4、W4–W9、test-async、代理矩阵、完整36组72轮）、失败历史、未覆盖项与复核问题整理为[证据包](../../archive/reports/2026-11-25-p3-closeout.md)；P3未签署、组织级复核未做、7-A未勾选。
- 2026-11-25：P3-3 v2 正反例矩阵——新增V5验收镜像与`test-async`，两轮10个case覆盖合并完成、满窗EAGAIN、重放、回退/保留位重置、取消前ECANCELED、两会话公平与单侧退出后继续；host 1181、musl 7、lint与完整36组72轮BIOS通过；P3-4收口待做、7-A未勾选。
- 2026-11-25：P3-2 C控制面锁拆分——open/close/dup/fcntl/stat/路径与目录变更/termios/socket 改为短表锁本地段加锁外IPC，在途引用扩展到目录与socket，fork不再持表锁，子进程与exec清零继承计数；workspace 1181、musl 7、lint、V1–V4、W4–W9、代理矩阵与完整36组72轮BIOS通过；工作项3完整，P3-2可进入P3-3矩阵取证，7-A未勾选。
- 2026-11-24：P3-2 C数据面v2——musl/C的read/write/pread/pwrite切到直连5页异步会话；修复fork前只关v1页导致v2会话与映射被子进程继承的W6/W7b反例，以及per-op失败未推进生产者序号的V4悬挂；workspace 1181、musl 7、lint、test-process W4–W9、test-vfs V1–V4与完整36组72轮BIOS通过；随后数据面锁拆分（短表锁快照+在途计数+延迟CLOSE，控制面锁仍在）与独立复核整改落盘，P3-2仍未关闭。
- 2026-11-18：LibOS P2b-6收口——P2b-0…P2b-5证据汇总、`Direct`留用裁决，完整36组72轮BIOS套件通过；P2未签署（组织级复核待做），P3–P6未开始。
- 2026-11-18：P2b-5代理正反例矩阵——两次QEMU启动覆盖Linux私有读/代理fork/共享授权/fork限额与原生策略视图七条负例，修正受管fork能力绑定与代理页槽位复用；workspace 1170、lint、`test-linux-proxy`与既有Linux差分22轮通过。P2待P2b-6收口。
- 2026-11-18：P2b-4镜像/会话接线——管理器签发文件与代理会话，Linux personality经真实Remote读Store、原生应用读`/README`；workspace 1169 passed、lint、`test-linux-proxy`与既有Linux差分22轮（含M4-fork）通过；其后由P2b-5补齐代理fork、共享授权与正反例矩阵。
- 2026-11-17 P2b-3 fork/exec/exit生命周期（workspace 1169）、P2b-2前端切换（1166）与P2b-0/P2b-1 Store批量ops（1158）落地。
- 2026-11-16 P2a代理会话与受限根视图；host 1152（1145既有+7新增）、lint、musl 7、既有36组72轮BIOS通过。此前73056ba干净远端九组/97份归档与Cargo材料记录保留

**P2 与工程材料**　[P2b-6收口](../../archive/reports/2026-11-18-p2b-closeout.md)、[P2b-5报告](../../archive/reports/2026-11-18-p2b-proxy-matrix.md)、[P2b-4报告](../../archive/reports/2026-11-18-p2b-proxy-wiring.md)、[P2b-3报告](../../archive/reports/2026-11-17-p2b-fork-exit.md)、[P2b-2报告](../../archive/reports/2026-11-17-p2b-linux-frontend.md)、[P2b-0/P2b-1报告](../../archive/reports/2026-11-17-p2b-store-batch-ops.md)、[P2a报告](../../archive/reports/2026-11-16-stage7-proxy-session.md)；[Cargo输入材料](../../archive/reports/2026-11-08-stage7-cargo-materials.md)、[证据包](../../archive/reports/2026-11-08-stage7-evidence-package.md)；不构成双personality或完整发布验收。

## 已知问题与当前阻塞

2026-11-06复核整改：[RV-1–RV-7首轮](../../archive/reports/2026-11-06-stage6-review-remediation.md)先登记
旧1279次交付上限；作者继续修复后的[审计承载后继](../../archive/reports/2026-11-06-gate-request-audit-history.md)
将请求根完整历史存入原交付事件，解除通用历史槽对交付的累计限制。
通用1280项和审计16384条预算仍保持，审计满全局fail-stop；不构成长时运行保证；阶段7资源/审计隔离仍待对应契约与实现。Task/Capability 已按域准入（STAB-4a）；队列维度已按域准入（STAB-4e，见[报告](../superpowers/reports/2026-12-03-stab4e-ipc-queue-quota.md)），单域不再能独占全局队列槽位；映射页与共享 Segment 物理帧也已按域准入（STAB-4d/4f，见[4f 报告](../superpowers/reports/2026-12-03-stab4f-segment-frames.md)）。审计域预算与全局保留、CPU/句柄/页表帧/磁盘-I-O-网络维度仍待契约与实现。

2026-12-03 DG-0 资源生命周期总表：[契约](../superpowers/specs/2026-12-03-dg0-resource-lifecycle.md)。
以一条 Linux `read` 请求贯穿授权→配额→队列→执行→回复→关闭/撤销/故障，横向整理能力/
Namespace、Task/root/页帧、会话/OFD、共享缓冲、设备/DMA、请求、审计的所有者、身份与代次、
共享计费、准入、发布/撤销/回收与失败，提炼六项真实共性。发现并修复 COW↔State 的 ABBA
条件：`cow::dispatch`/`cow_frame` 在 COW 锁内取 State，而 `retire_capability`/
`cancel_prepared_children` 曾在 State 锁内取 COW；后两处改为读无锁原子偏移快照
`cow::offset_cached()`，锁序现为单向 COW→State→{Frames,Arena,Audit}。仍需补双核并发
负例与形式化锁序证据，不以单机通过替代。另有 OFD 无按域配额、bulk 会话帧归 Store 域、
审计无域预算、页表帧不计费、请求撤销完成点不完整、DMA 与统一时间域未实现等偏差。
本片不勾选阶段。随后[DG-1 时间域契约](../superpowers/specs/2026-12-03-dg1-time-domain.md)
审计 TLB/停核（自旋迭代）与 idle（TSC/PIT）三处等待缺少统一物理期限，冻结单一 TSC
时间域、回退计数、跨核偏移与注入矩阵，切片 DG-1-0..4；时间基座与 TLB/停核期限已按
DG-1-1/2 落地，硬件级注入、tick↔ns 统一与形式化仍缺（见证据索引）。

2026-12-03 DG-2 完整撤销契约：[契约](../superpowers/specs/2026-12-03-dg2-complete-revocation.md)。
冻结能力/别名、Namespace、IPC 排队/已交付、Gate 请求、会话/OFD、bulk 批与 CPU/TLB
映射的撤销完成点，规定已提交副作用不回滚、重启后旧 cookie/句柄不复活；新增撤销审计满、
撤销后任务退出与 Task id 复用 3 项 host 负例，并登记 Lean 只覆盖能力子树的映照边界。
死会话槽回收的多轮死亡探针在临时移除 Store 退休扫描后仍通过，敏感性未复现；DMA（DRV-1）、
组件重启（DG-5）与并发撤销未完成；本片不勾选阶段。

2026-12-03 DG-3 配额与审计可用性契约：[契约](../superpowers/specs/2026-12-03-dg3-quota-audit.md)。
汇总 Task/Capability/映射页/段帧/队列/会话/审计的单位、归属、准入与局部/全局耗尽判据，
复用 STAB-4a..4f 证据；登记页表帧无域归属、会话/OFD 无按域配额、审计无域预算与
设备计量未实现的缺口。审计方案列“域预算+全局保留（推荐）/可信导出/维持 fail-stop”；
作者已选定 A，首片 DG-3-1 落地按域记账与内核保留（用户域上限 15360、内核 1024），
回收/取消事务豁免域预算，全局 fail-stop 不变。2026-12-04 后继完成会话/OFD
（owner 局部句柄、全局 9、每 owner 8，并保留主分支的内核能力空间聚合每空间 8）、
页表帧（按 VSpace 根归属、128/域，fork 根转入子域）与审计漏接整改（单域 14336、
用户合计 15360、内核保留 1024）；详见[后继报告](../superpowers/reports/2026-12-04-dg3-remaining-quotas.md)
与合并说明。CPU/设备、fork 家族聚合、可信导出与多域公平未做，不勾选 7-A/7-C。

2026-12-05 团队并行批次（波次1–3）：DG-5 已从 host WAL 推进到 Store opt-in 接线与
重连续发（QEMU `test-async` 13 cases × 2 轮 PASS）；DG-4 后端/NodeId/PVFS 适配与
DG-3 网络/块配额为 host 片；7-G 监督者执行器与 feature-gated 内核凭据有 host/编译证据，
4b-1 真实启动接线补丁未落地；DRV-3 矩阵/IRQ/多请求经 `test-blk` 两轮；G6 包装与真实
冒烟（源变化不合格）及 Lean `RecoveryWAL` 108 定理已登记。未接内核完成点、真实盘、
持久化或监督者注入的部分照旧登记；不改变九轨关闭状态，不勾选 7-0/7-C/7-F/7-G。
详见上方证据索引与各报告限制。最终只读复核还发现并整改 PWSW 撕裂回槽 0（改为双 bank
32 B/previous）与实例 epoch 非单调（open 发布 `max(requested, previous+1)`），并把
QEMU reconnect 探针限定为会话级；network 默认退出、vfs `into_backend`/目录错误、
IRQ 动态字段等 minor 已修。详见[集成报告](../superpowers/reports/2026-12-05-stage7-parallel-batch.md)。

2026-12-03 DG-4-0 文件对象契约：[契约](../superpowers/specs/2026-12-03-dg4-file-objects.md)。
冻结 `FileObjectId=(instance_epoch, backend_object_id)`、实例寿命与旧 epoch 失效、
OFD 与节点引用分离、最小后端操作与显式长度/部分完成语义；块单位、数据→提交头
顺序、flush/FUA、`fsync`、提交失败实例状态与断电一致性当时列为 FS-R3/DRV-4 待冻结。
身份/OFD 分离已由 [DG-4-1](../superpowers/reports/2026-12-04-dg4-file-object-identity.md)
在当时 host/PVFS 基线落地；后端 trait、身份宽化与默认 RedoxFS 接线已由
[2026-12-06 后继](../superpowers/reports/2026-12-06-redoxfs-default-replacement.md)补上。
真实盘与双屏障的后继契约及两轮机器矩阵见 [FS-R3 / DRV-4](../superpowers/reports/2026-12-06-redoxfs-block-persistence.md)；实机断电、从盘启动、IOMMU 与完整退出证据仍未提供，不勾选 7-F。

2026-11-01 装载后继：[RAM复制、四段/BSS与八页栈](../../archive/reports/2026-11-01-stage6-loader-geometry.md)。前序W7时限失败保留，本轮最终结果不外推为一般性能保证。

| ID / 事项 | 当前口径与限制 | 证据 / 下一步 |
|---|---|---|
| ISSUE-REVOKE-CONTAINER-001 | **已修复（有界）**：撤销只删活动位置/记录并释放槽位，消息/Namespace 保留退休句柄，按不可变历史 `(slot, generation)` 识别；`ns_unbind`/接收/销毁预检后交付或清理，槽位复用不复活旧授权 | [STAB-3 契约](../superpowers/specs/2026-12-03-stab3-retired-container-token.md)、[报告](../superpowers/reports/2026-12-03-stab3-retired-container-token.md)、[原复核](../../archive/reports/2026-11-27-architecture-isa-re-review.md)；7-D 仍未签署 |
| S6-M1 R1–R6 / D14（当前评审范围） | **有界技术范围收口**：G1–G4、七审计边界与D14原探针双轮通过；S6-D2整体复核完成 | [统一验收](../../archive/reports/2026-11-02-stage6-process-and-differential.md)；历史协议/失败及TCG/单CPU限制保留 |
| S6-M2 / 原生W7时限 | **本轮时限验收通过，历史超时因果未闭合**：前序完整60/72等失败及隔离W7双轮30秒超时保留；本轮隔离W7和首次完整回归中的W7均双轮PASS；首次完整71/72仅I1统计不一致，最终源码完整72/72 PASS。初次诊断21.473秒退出33，其中14.542秒才到内核入口；不能将总时限直接归因于exec复制，也不推断全部失败的唯一根因 | [分段采样与strip失败反例](../../archive/reports/2026-11-01-stage6-w7-timing-diagnosis.md)、[本轮统一结果](../../archive/reports/2026-11-01-stage6-gate-copy-lifecycle.md)、[前序失败](../../archive/reports/2026-11-01-stage6-loader-geometry.md)；不放宽门限，不用单次诊断覆盖完整回归 |
| 历史普通启动/V1时限 | **历史因果未解释，当前验收已通过**：2026-11-04完整72/72含默认/V1双轮PASS；以下旧失败保留，非当前验收阻塞。普通失败审计后继整套68/72，默认启动和V1各第1轮30秒超时、各第2轮通过；分别止于cow_ready/authority_ready，未定位原因，不以另一轮通过覆盖失败 | [原始日志与限制](../../archive/reports/2026-10-31-stage6-gate-control-rejections.md)；保持门限和验收输入 |
| S6-M2 装载资源 | **冻结制品范围收口**：640页预算、实际PT_LOAD/BSS/8页栈和D12双轮运行；任意VFS执行不在范围 | [统一验收](../../archive/reports/2026-11-02-stage6-process-and-differential.md)；不外推任意应用 |
| S6-M1 M1b–M1d 接线 | **有界技术范围收口**：G1–G4、七审计边界与D14原探针双轮通过；S6-D2整体复核完成 | [统一验收](../../archive/reports/2026-11-02-stage6-process-and-differential.md)；历史协议/失败及TCG/单CPU限制保留 |
| 阶段7 Gate矩阵时限（本轮观察） | 本轮前两次矩阵分别在G5第1轮、G4第2轮启动至cow_ready后30秒超时；带异常日志的G4聚焦双轮通过。最终完整结果与C1基线按后继报告独立记录，早期超时因果仍未定位，不以重跑PASS宣称修复 | [本轮失败与验证范围](../../archive/reports/2026-11-07-stage7-cow-benchmark.md)；保持原门限，后续需分段诊断及稳定性证据 |
| 7-0 工程底座 | 十组证据包 v2、命令日志校验、超时诊断和 G6 候选筛查已接线。远端复验、正式基线与门槛、镜像字节复现仍待完成 | [本地整改](../superpowers/reports/2026-12-26-stage7-ci-hardening.md) |
| 7-0 监督者恢复回归门 | domains 追加八条监督者/驱动死亡回归（预算显式 1800→3600s），镜像组须有制品身份，formal Checks 扩至 21 个；脚本单测通过，QEMU 耗时与干净候选全组待 lead 验收 | [回归门报告](../superpowers/reports/2026-12-26-stage7-ci-regression-gate.md) |
| 7-0 干净候选部分组 | `3c2cd8b` 干净树通过 docs/host/lint/formal/domains(17)/linux(8) 六组（源身份一致、镜像制品非空）；aarch64 缺 QEMU 与 bios/gate/gate-audit/smoke 未跑；十组证据包未构、不勾选 7-0 | [部分组验收报告](../superpowers/reports/2026-12-26-stage7-clean-candidate-partial.md) |
| 7-C 容量边界与真实设备路径 | 64 租约槽先于域/全局请求上限，块字节第 4081 笔先于 4096；真实 virtio-net 收发接入 NetworkQuota（默认禁用），真实任务 cookie 域覆盖背压/复位/陈旧完成与对账；首轮 QEMU 栈溢出挂起已修复（原位 recover），lead 串行 net-probe 两轮 PASS；不改限额/守卫 | [容量边界与设备配额报告](../superpowers/reports/2026-12-26-7c-capacity-boundaries-device-quota-reconciliation.md) |
| 7-G/7-F 驱动任务死亡 | after_submit_before_harvest 注入点与身份记录、停止+DMA 失效双确认、迟到完成拒绝、盘侧容量分类；driver-death 特性门控探针与宿主 8 项测试通过；lead 串行 QEMU test-driver-death 两轮 PASS（4aebe90）；不放宽预算/限额/守卫 | [驱动死亡报告](../superpowers/reports/2026-12-26-driver-task-death-recovery.md) |
| 7-G/DG-5 监督者驱动实例接管 | DriverSupervisor/ManagerSupervisor 按完整 cookie/epoch 判死、双确认、Isolated 待结算、重绑/撤销重叠、预算 5 次/10s 不扩、审计 64 满 fail-closed；prima-user 64 项与 recovery::supervisor 5 项通过；lead 串行 QEMU test-driver-death 两轮 PASS（4aebe90）；不勾选 7-D/7-G | [接管报告](../superpowers/reports/2026-12-26-supervisor-driver-instance-takeover.md) |
| 7-B SMP 曲线与 G6 工具 | G6 聚合资格工具补删轮/混镜像/错标/旧归档拒绝（37 项测试）；新增 bench_stats 曲线汇总与 smp-curve-diag feature 诊断；lead 单次 A 变体 5 轮复测：1/2/4 vCPU 中位数 5.59/5.98/7.04e9（4 核 +25.96%，旧 +36.1% 未稳定复现，max/min 1.21–1.52）；B/C/D 与门槛未做 | [SMP 曲线复核报告](../superpowers/reports/2026-12-26-stage7-7b-smp-curve-review.md) |
| G7 映照与 7-H 复核准备 | 配额/撤销/恢复→COSIR/Lean/实现/假设/反例映射与未覆盖清单；新增 SpaceQuota 44 定理、DmaQuiesce 17 定理且公理审计通过；Rattle 句柄变异与时效自检；61 条 7-H 冻结观察与宿主参考一致；组织级复核未做 | [G7 映照报告](../superpowers/reports/2026-12-26-g7-mapping-lean-rattle-7h-recheck.md) |
| 7-G/7-E/7-A 客户端身份与恢复 | 默认 Rust Linux 代理接入 ASYNC_OPEN_RECOVERY/水位续发/确认与查询-Unknown 不重放；代理 WAL 身份改为应用 Task cookie；Store 独立校验策略/代理注册/NsResolve/SEG；动态装载仅 EIO/EAGAIN 重试一次；宿主与 lead 串行 QEMU test-linux-proxy/abi-isolation/abi-whitelist/linux/linux-dyn/dyn/manager-recovery/crash-points 通过；不勾选 7-A/7-E/7-G | [客户端身份与恢复报告](../superpowers/reports/2026-12-26-stage7-client-identity-recovery-report.md) |
| 7-0发布输入材料 | 根Cargo图60份原始归档/110份文本候选已校验；bootloader_api、bootloader-boot-config、r-efi三个逐归档文本缺口，嵌套构建图/工具链/独立Rust探针及其它外部输入和镜像字节绑定待完成；不把Cargo图当作镜像链接清单 | [Cargo输入材料与边界](../../archive/reports/2026-11-08-stage7-cargo-materials.md) |
| LibOS P2a 代理会话/根视图 | 管理器签发、Store内核元数据绑定、受限根视图与代理批量通道已实现；host 1152 passed（7项新增）、lint、musl 7及既有36组72轮BIOS回归通过。Linux数据面迁移、fork生命周期、镜像接线和代理路径QEMU正反例未完成，P2未关闭 | [P2a报告](../../archive/reports/2026-11-16-stage7-proxy-session.md)、[P2b/holder切片计划](../superpowers/plans/2026-11-16-p2b-holder-model-slices.md)；72轮不执行代理路径，不能替代双personality验收 |
| 阶段7 L1普通BIOS时限 | 本机首轮T1/F1/V1/V2共7次30秒超时、次轮E1一次，分别17/6轮通过后中断；宿主CPU争用实测但因果未定位。保持门限，e6dce41干净远端36组72轮通过；本机中断不计完整回归PASS | [L1失败与验证范围](../../archive/reports/2026-11-08-stage7-libos-benchmark.md) |
| QEMU 启动超时记录 | 2026-10-23 VFS 多次超时；后继双轮通过。2026-10-24 原生服务首次 W9 无输出超时；OSTD首轮复用的 V1 停于 bootloader 物理映射、W1 完全无输出；当时仅分段覆盖62轮，完整命令未单次全绿。POD后继完整62轮通过，旧超时根因仍未定位；一次发布后继三次完整命令超时及多次后缀超时，最终成功覆盖60/62轮，保留该版本验证缺口；本轮fork后继分段覆盖62/62，完整命令在35轮后W8 run2超时，根因仍未定位；2026-10-25前批及2026-10-27本轮均分别取得单次68轮PASS；本轮另保留I1/N1计数失败和显式验收修订，见后继报告 | [一次发布超时](../../archive/reports/2026-10-24-asterinas-once-publication-report.md)、[OSTD首轮 V1/W1](../../archive/reports/2026-10-24-asterinas-reuse-report.md)、[W9](../../archive/reports/2026-10-24-native-runtime-service-report.md)、[VFS 历史](../../archive/reports/2026-10-23-vfs-libos-foundation-report.md)、[musl 后继](../../archive/reports/2026-10-24-musl-port-boundary-report.md)；[本批完整验收](../../archive/reports/2026-10-25-stage5-gap-closure-report.md)；保留门限/断言/失败证据，不以栈保护或退出整改自动解释全部历史超时 |
| I1接收归账验收（本轮发现跨轮偏差） | 前序有界技术收口及完整72轮PASS保留；本轮首次完整71/72，I1第2轮用户消息总数423→420变化，单轮各自归账成立、非UART出口不变。最终版本完整72/72，I1双轮PASS且消息总数均423；未放宽跨轮判据，首次差异根因仍未唯一确认 | [本轮原始数据与范围](../../archive/reports/2026-11-01-stage6-gate-copy-lifecycle.md)、[历史归账修订](../../archive/reports/2026-10-27-posix-std-file-io-report.md)；不据新失败改写旧签署，不据后继单次PASS倒推因果 |
| 系统调用栈保护边界 | syscall和全部Task中断栈下界guard通过host与本轮启动页表检查；32KiB可用容量、哨兵保留；exec准备缓冲在提交前退栈 | [本轮报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)；stack_guard=1，不构成所有路径峰值证明 |
| BLK-003 | **已按阶段 5 范围关闭（2026-10-27，SPEC-152）**：原生号段 1–72 以 `prima-abi` 为源、52 保留；Prima 命名；错误码只登记实际实现；静态链接；线程共享能力视图；静态 persona/符号护栏。动态装载、Linux 号在用户态 LibOS 的完整映射、第二 personality 转入阶段 6/7 | [签署报告](../../archive/reports/2026-10-27-stage5-exit-signoff.md)、[D1–D10评审工件](../superpowers/specs/2026-10-26-stage5-release-decisions.md) |
| S5-D1 / S5-D6 / S5-X3 | **已签署（SPEC-152）**：profile v2 冻结；D6 A 完成 R1/R2/R3 与 Clippy；S5-X3 限 sbase echo/cat/ls 冻结集 | [签署报告](../../archive/reports/2026-10-27-stage5-exit-signoff.md)、[D6裁决](../superpowers/specs/2026-10-26-rust-d6-scope-decision.md)；阶段6于2026-10-29启动；当前状态见阶段6节 |
| fork 子任务 VFS 授权 | 认证会话/直接IPC/OFD holder、libc execve/envp/CLOEXEC、新C crt与连续exec本轮W6/W7/W7b双轮通过 | [本轮报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)；有界静态映像及RAM VFS，不宣称完整execve |
| ISSUE-FORK-CAPS-001 | 用户选定A的独立视图、受控继承、认证服务交接/发布、OFD/socket holder在本轮host及W6/N1中通过；有界技术范围收口 | [本轮报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)；多线程fork、每LibOS根视图不在范围；共享线程视图待最终语义确认 |
| ISSUE-PTHREAD-CAPS-001（工作决定） | 同 Process 线程共享 leader 能力空间，组织级语义确认仍待完成 | [M15设计](../superpowers/specs/2026-10-23-stage5-m15-process-thread-wait-design.md)、[M15b-2a](../../archive/reports/2026-10-23-stage5-m15b2a-thread-create.md) |
| 信号/线程未覆盖项 | mask/siginfo/EINTR/RESTART/SIGCHLD、硬件故障及取消/分离出口的W4/W9/I1/N1双轮通过 | [本轮报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)；无altstack/实时排队/完整属性及任意异步取消保证；#AC仅host路由 |
| ISSUE-TTYIN-001（有界技术收口） | IRQ4驱动的输入、等待/取消/确认、EINTR/重启、handler嵌套回复本轮I1双轮通过；不再以轮询工作实现概括当前路径 | [本轮报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)；无VTIME、流控或job control，IRQ时序验收边界见报告 |
| ISSUE-START-ARGS-001（有界子集收口） | 已定位256字节预留不足，改为按参数实际尺寸分配；A2独立版本化载体16/8项、长串、空值及UTF-8的Linux参考和QEMU双轮通过 | [本批后继](../../archive/reports/2026-10-25-stage5-gap-closure-report.md)；不外推任意用户程序，无AT_RANDOM等边界保留 |
| ISSUE-CAP-001 | 本地Task/消息/Bound/Mount及Timer/异常/等待/远端组合的位置与溯源host回归通过；Lean位置保持性构建通过；有界模型范围收口 | [本轮报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)、[Lean映照](../../lean/README.md)；不是完整COSIR状态机或机器证明 |
| ISSUE-AUTH-001 | SPEC-146 接受的 image/vspace 细化分叉，不阻断 S1-X2 | 保留与§14完整细化的区别；新装载路径另按阶段5报告取证 |
| ISSUE-IPC-AUDIT-ORDER-001（有界技术收口） | Task发送、异常与Timer通知的Sent先于能力迁移及Ready/Received；精确预算正反例和I1逐条三事件检查通过；无容量扩大或完整细化证明 | [IPC审计排序整改与I1远端后继](../../archive/reports/2026-11-07-stage7-ipc-audit-order.md)；发现及旧范围见[I1报告](../../archive/reports/2026-11-07-stage7-ipc-benchmark.md)，同一会话复核非第三方审查；自身远端后继见[C1报告](../../archive/reports/2026-11-07-stage7-cow-benchmark.md) |
| ISSUE-COW-001/002 | 抽象 COW 的映射/并发责任澄清，不是自动阻断项 | [SPEC-015](../superpowers/specs/2026-08-14-cow-refinement-design.md)；扩大语义时再验证 |

### 已收口问题的后继入口

- ISSUE-START-ARGS-001在M12有界参数载体范围技术收口：[A2后继](../../archive/reports/2026-10-25-stage5-gap-closure-report.md)，保留M12原始失败，不外推任意用户程序或AT_RANDOM。

- ISSUE-FORK-CONTINUATION-001 在当前单核/单线程C/musl续执行范围技术收口：[fork后继](../../archive/reports/2026-10-24-fork-continuation-report.md)，W6/W7/W7b/W8聚焦双轮通过，该历史版本完整命令仍超时；本轮后继已取得完整单次68/68，见[统一报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)。M17b-3/4的原生绕行和失败保留；cap/close隔离及VFS授权仍按各自问题跟踪。

- BLK-001 已关闭；Lean 证明范围见 lean/README。BLK-002 仅形成细化设计，不能外推为机器证明。
- BLK-004 容量门槛已关闭：[C ELF 见证](../../archive/reports/2026-10-18-stage5-c-elf-qemu.md)。
- ISSUE-IPC-001 已由[阶段2整改](../../archive/reports/2026-10-18-stage2-ipc-review-remediation.md)关闭。
- ISSUE-THREAD-CAPACITY-001 已由[M15b-2b](../../archive/reports/2026-10-23-stage5-m15b2b-thread-slots.md)关闭；保留 task_create 满容量负例。
- ISSUE-PTHREAD-CLONE-001 的 clone/join 阻塞由[M16b-3](../../archive/reports/2026-10-23-stage5-m16b3-pthread-join.md)后继收口；M16b-1/2 的失败是历史记录。
- ISSUE-FORK-COW-001 的 COW 机制路径已由[M17b-4](../../archive/reports/2026-10-23-stage5-m17b4-fork-wait.md)取得 W6 见证；包装续执行与能力隔离问题继续单独跟踪，不将它们一并关闭。

## 决策日志

| 日期 | 决定与当前影响 | 来源 |
|---|---|---|
| 2026-12-05（团队批次） | 作者要求团队并行且每个 bot 连续推进；本批按 7 条 owned 文件边界并行（DG-3/DG-4/DG-5/7-G/DRV-3/G6/Lean），共享文件与 QEMU/全量/提交由 lead 串行完成。未改变九轨退出条件、白名单、profile 或勾选 | 用户指令；本批证据索引与各报告 |
| 2026-12-01（驱动编排） | 作者要求把驱动缺口写入计划；细化平台/授权隔离、共同传输、候选块设备、RedoxFS 集成和网卡，随机源/显示输入与实机设备另列。设备 profile、ABI 和技术契约仍逐片冻结；本次无运行证据，不改变九轨退出条件 | [用户态驱动补齐计划](../superpowers/plans/2026-12-01-user-drivers-roadmap.md) |
| 2026-12-01（文件系统选型） | 作者指示近期用 RedoxFS 替换 PVFS、长期考虑 Btrfs；按 FS-R0–R4 迁移并保留授权/根视图/OFD。FS-R0 已取得固定上游的 4 项 host 见证，修补 alloc 导入后裸机核心编译通过；无 Prima 接线/磁盘证据，默认后端仍为 PVFS。G2 平台/磁盘与持久化、配额和恢复仍逐片冻结验收 | [迁移路线](../superpowers/specs/2026-12-01-redoxfs-migration.md)、[FS-R0 前置](../superpowers/reports/2026-12-01-redoxfs-preflight.md) |
| 2026-12-01（Windows 原生路线） | 作者选择“原生win”：兼容 DLL 与 `prima-windows` 直接使用授权 Prima 服务；沿用 M0–M10，后续网络/GUI/生态设计仍为提案；M0/M4 门禁不变，不新增运行证据或阶段 7 必交付项 | [原生 Windows LibOS 扩展路线](../superpowers/specs/2026-12-01-native-windows-libos-expansion.md) |
| 2026-12-01（Linux 扩展方向） | 作者选择“扩展原生 Linux LibOS”，沿用 Gate、用户态 Linux 语义与授权共同服务；动态 ELF→命令行→开发工具/服务/图形的具体路线仍为提案；不新增运行证据，不修改当前阶段、白名单、profile 或退出勾选 | [原生 Linux LibOS 扩展路线](../superpowers/specs/2026-12-01-native-linux-libos-expansion.md) |
| 2026-12-18（签署） | **阶段6出口签署（SPEC-153）**：作者指示“阶段6签署”；确认有界Linux profile v1与D12八成员冻结、S6-D1–D5/X1–X4按签署范围勾选、D11/D13/D14/S6-X3限定保留；项目所有者签署记录（非外部第三方认证）；阶段7状态与九轨勾选不变 | [签署报告](../superpowers/reports/2026-12-18-stage6-exit-signoff.md) |
| 2026-11-06（阶段7启动） | 作者指示“启动阶段7”，状态改为进行中；从7-0共享工件互斥和CI/验收工作包开始，G1–G8逐片冻结，九轨退出均未勾选；阶段6签署范围不扩大 | [启动报告](../../archive/reports/2026-11-06-stage7-start.md)、[执行计划](../superpowers/plans/2026-11-06-stage7-execution.md) |
| 2026-11-04（技术退出） | 阶段6全部余项统一验收完成，冻结有界profile v1，D1–D5及X1–X4勾选；保留历史失败；不启动阶段7、不冒称组织级签署 | [统一验收](../../archive/reports/2026-11-02-stage6-process-and-differential.md) |
| 2026-10-31（阶段7范围） | 作者逐项确认综合交付：Linux + Prima 原生/POSIX、双路径动态链接、x86_64 2/4 vCPU、核心及I/O配额、完整撤销、设备与持久化、冻结端到端协议内的用户态组件透明恢复；AArch64单核机制验证，QEMU正式验收；关键性质须证明，性能先基线后门槛。范围已确认，详细契约待冻结；不启动阶段7，不勾选退出条件 | [16项回答与范围裁决](../superpowers/specs/2026-10-31-stage7-scope-decisions.md) |
| 2026-10-23 | M21 技术出口评审未签署；阶段6 D10 不启动 | [M21](../../archive/reports/2026-10-23-stage5-m21-exit-review.md) |
| 2026-10-27（签署） | **阶段5签署（SPEC-152）**：冻结 profile v2；确认 D1–D10 处置；BLK-003 按阶段5范围关闭；阶段6具备入口但按 D10 不启动。范围限有界 partial profile，不代表完整 POSIX/Linux 兼容 | [签署报告](../../archive/reports/2026-10-27-stage5-exit-signoff.md) |
| 2026-10-31（帧容量） | **S6-M2 有界推进**：私有exec149→640页，补齐全局预算及批量归属回收；526页内容/部分分配失败/四次回滚/大映像再次exec；不勾选阶段条件 | [契约](../superpowers/specs/2026-10-31-stage6-exec-frame-capacity.md)、[实测与失败](../../archive/reports/2026-10-31-stage6-exec-frame-capacity.md) |
| 2026-11-01（复制与生命周期） | **S6-M1/M1c–M1d后继**：75/76、双端root/Segment/COW与复制审计，满队列销毁晋级修复；G1/G2/G2-death/G3及隔离W7各双轮PASS，workspace1095、lint及特性Clippy PASS；最终完整72/72，首次71/72的I1差异保留，不勾选阶段退出 | [报告](../../archive/reports/2026-11-01-stage6-gate-copy-lifecycle.md)、[W7诊断](../../archive/reports/2026-11-01-stage6-w7-timing-diagnosis.md) |
| 2026-10-31（普通失败审计） | **S6-M1 后继**：73/74/78/88共用入口在返回普通错误前记录身份、原始参数和结果，容量不足先停止；host容量极限、G1双轮9条拒绝、workspace1090与lint PASS；完整BIOS68/72，默认/V1各首轮及W7双轮超时保留；阶段退出仍0/4 | [报告](../../archive/reports/2026-10-31-stage6-gate-control-rejections.md) |
| 2026-10-31（挂接准入） | **S6-M1 后继**：Ready 目标的旧 IPC/等待结果、异常恢复、进程状态写回、原生重启与信号续体在 Gate 预留前拒绝；24 个 host 组合、ring3 EAGAIN 与清除后挂接双轮通过；workspace1089、lint PASS，完整BIOS70/72（W7双轮超时）；不勾选阶段条件 | [报告](../../archive/reports/2026-10-31-stage6-gate-admission.md) |
| 2026-10-31（trap接线） | **S6-M1/M1b 后继**：syscall/int80 截获、attach/wait/reply/abort 追加73/74/78/88、96字节输出预检与空队列重试、本地能力视图及信号保留；修复Gate快照引入的原生分派栈回归；workspace1086、lint、G1双轮通过，最终整套71/72（W7一轮超时）；G1和部分失败路径有界验证，完整G2/G3与代理复制待完成；不勾选阶段条件 | [报告](../../archive/reports/2026-10-31-stage6-gate-dispatch.md) |
| 2026-10-31（授权丢失） | **S6-M1/M1b 对象层后继**：最后 Gate/请求服务别名的 drop/move/revoke、Namespace/IPC 转移触发总审计预检与孤儿化；根丢弃后的请求别名回收、空队列服务唤醒释放与容器退役身份取回；host 17 组（新增7组），workspace1083、lint PASS；无 ABI/trap/G1–G3 | [报告与限制](../../archive/reports/2026-10-31-stage6-gate-authority-loss.md) |
| 2026-10-31（门控对象） | **S6-M1/M1b 对象层落地**：Gate/Binding/Request 表、attach 预留、trap 入队与容量等待、出队交付、reply/abort 一次性提交（只写 `rax`）、客户端销毁取消与服务者孤儿化；`GateAttach`/`GateServe` 追加位 31/32；10 组 host 反例，1076 passed、lint PASS；全量BIOS套件本轮因30秒门限未通过（环境争用，见报告）；未分配 73–78、未接 trap、无 QEMU G1–G3 | [报告](../../archive/reports/2026-10-31-stage6-gate-lifecycle.md) |
| 2026-10-31（装载输入） | **S6-M2 有界推进**：原生 exec 逐条读取头部，移除 1 MiB 文件/首个 4 KiB 程序头限制；新增 W7 稀疏输入与源页故障，修复失败回收的内核栈 guard 越界；未勾选阶段条件 | [输入契约](../superpowers/specs/2026-10-31-stage6-streamed-elf-input.md)、[失败与实测](../../archive/reports/2026-10-31-stage6-streamed-elf-input.md) |
| 2026-10-30（裸机审计停止） | **M1b 控制器故障注入补齐**：七个真实执行边界双轮停止、首次诊断与目标状态保持，停止调用变异被拒绝；Gate 接线/G1–G3 仍未完成 | [QEMU 验证报告](../../archive/reports/2026-10-30-stage6-audit-stop-qemu.md) |
| 2026-10-30（审计停止） | **M1b 审计停止控制器接线**：独立首次诊断、持久停止、私有等待及销毁预检、分派/调度/IRQ 入口停止；Gate 完整事务/G1–G3 仍待完成 | [控制器报告](../../archive/reports/2026-10-30-stage6-audit-fail-stop.md) |
| 2026-10-30（私有等待） | **M1b 等待基础落地**：真实 WaitObject/WaitRequest 的预留、不可警报登记、代次完成及任务销毁清理，普通权限/信号/超时出口隔离；Gate attach/trap/reply 与 G1–G3 仍未完成 | [私有等待报告](../../archive/reports/2026-10-30-stage6-private-completion-waits.md) |
| 2026-10-30（内核前置） | **M1b/M1c 内存基础落地**：完整输出权限检查、显式 root 读入、真实 PTE/帧归属 COW 预留回滚；W9 增加 fork 后跨两页输出及父子隔离。Gate 对象/ABI/陷阱仍待接线，不勾选阶段条件 | [内存事务报告](../../archive/reports/2026-10-30-stage6-user-copy-transactions.md) |
| 2026-10-30（整改） | **当前评审阻塞按 M1a 范围收口**：R1–R6 由明确协议与 8 组模型反例响应，候选 A 完成零 Linux 语义技术设计评审；权限位集扩为 u64；D14 ring3 探索双轮通过。尚未接线 Gate、不勾选阶段条件 | [整改评审与实测](../../archive/reports/2026-10-29-stage6-m1-blocker-closure.md)、[协议](../superpowers/specs/2026-10-29-stage6-m1-protocol.md) |
| 2026-10-29（复审） | **阶段 6 继续进行；S6-M1 需修订**：六条路线保留，R1–R6 指出无时限保证、交付后取消/重放风险、跨任务复制与权限位宽缺口、W17/能力闭合和容量预留义务。此次为静态预审；7-A 检查点与 COSIR 正式评审未通过，不勾选任何阶段条件 | [六项决定复审](../../archive/reports/2026-10-29-stage6-m1-decision-review.md) |
| 2026-10-29（裁决） | **D17–D22 关闭**：S6-M1 追加号段 73–78（逐项分配、不重编号 1–72）；v1 答复只写 `rax`；请求者内存用内核代理复制；门控任务 `fork`/`exec` 由 LibOS 答复 `ENOSYS` 留 S6-M4；抽象模型复用 `BlockedWait`＋请求对象；队列满阻塞不丢弃。不勾选 S6-D2 | [机制裁决](../superpowers/specs/2026-10-29-stage6-m1-mechanism-decisions.md) |
| 2026-10-29（启动） | **阶段 6 启动（作者指令）**：状态 未开始→进行中；D10 的实质约束（Linux persona 留用户态、内核只做中立机制）不变；D14 的 7-A 探索原型改为 S6-M1 评审前检查点；首个增量＝D13 `AT_RANDOM` + D12 白名单台账 | [启动报告](../../archive/reports/2026-10-29-stage6-start.md) |
| 2026-10-28（裁决） | **D11–D16 关闭**：D11 动态链接维持阶段 7（7-E）；D12 白名单冻结为 `busybox-static 1.36.1` 六 applet + 2 探针（sha256 固定）；D13 提供公开确定的 `AT_RANDOM`（非机密、无 ASLR/canary 安全主张）；D14 多 LibOS 升 7-A P0 且阶段 6 前先做有界探索原型；D15 SMP 前先做状态按 CPU 分区；D16 阶段 7 拆为 9 条子轨。**不启动阶段 6**，S6-M1 递送仍需架构评审 | [前置裁决](../superpowers/specs/2026-10-28-stage6-7-release-decisions.md) |
| 2026-10-28（实现） | 阶段 6 准备性硬化：ELF 段同余对齐、`PT_LOAD` 上限 4→8、W+X/可执行栈拒绝、初始栈 auxv 收敛并补齐 `AT_EXECFN`；阶段状态不变、未勾选任何条件 | [装载切片报告](../../archive/reports/2026-10-28-stage6-loader-slice.md) |
| 2026-10-27 | 本轮统一技术验收完成：host1016、BIOS单次68/68、Linux参考20项及分层检查通过；profile范围/组织级签署待确认（当日晚由 SPEC-152 签署） | [统一报告](../../archive/reports/2026-10-25-stage0-5-gap-followup.md)、[具体评审工件](../superpowers/specs/2026-10-26-stage5-release-decisions.md) |
| 2026-10-26 | 用户选择D6 A：有原生OS接口的单线程std子集；开始统一验收（当时阶段5未签署，次日由 SPEC-152 签署） | [D6裁决](../superpowers/specs/2026-10-26-rust-d6-scope-decision.md) |
| 2026-10-22/23 | M12–M21 与 S6-A–E 按路线图推进；D2/D3/D5/D8 等工作决定不等于组织级关闭；号段从既有接口追加、Prima 命名 | [路线图](../superpowers/plans/2026-10-22-stage5-completion-roadmap.md)、M15/M17/M19设计 |
| 2026-10-18 | 阶段5先冻结 profile 与 ABI 归属，再扩展 libc；DOC-002 仍属候选、非已评审权威约束 | [修订计划](../superpowers/plans/2026-10-18-stage5-revised-plan.md) |
| 2026-10-17 | 阶段0–4按 SPEC-145–149 各自范围签署，阶段0限文本 | 各退出复核报告 |
| 2026-10-23 文档整理 | 移除重复的过程堆叠，按后继证据修正陈旧摘要；不改退出勾选、不新增技术结论 | [文档整理报告](../../archive/reports/2026-10-23-documentation-restructure-report.md) |

## 阶段 0 — 语义基线

**状态：已满足退出条件（2026-10-17，SPEC-145；规范文本范围）**

### 交付检查

| ID | 交付物 | 状态 | 证据 |
|---|---|---|---|
| S0-D1 | 一致的对象能力状态模型 | [x] 已定义 | [原语规范](cosir-primitives.md) |
| S0-D2 | 操作、错误、全局不变量和非目标 | [x] 已定义 | 规范及 SPEC-145 文本复核 |
| S0-D3 | 研究假设与反例标准 | [x] 已定义 | [白皮书](prima-os.md)§3/§14 |
| S0-D4 | x86_64 状态到 POSIR 的细化草案 | [x] 设计，未完成内核细化证明 | 规范§20与[细化设计](../superpowers/specs/2026-08-07-blk002-refinement-design.md) |

### 退出条件

| ID | 条件 | 满足 | 证据与限制 |
|---|---|---|---|
| S0-X1 | 无已知且未记录的生命周期空洞 | [x] | SPEC-142 未通过 → [SPEC-143](../../archive/reports/2026-10-17-stage0-review-remediation-spec143.md)/[144](../../archive/reports/2026-10-17-stage0-re-review-spec144.md)整改 → [SPEC-145](../../archive/reports/2026-10-17-stage0-frozen-re-review-spec145.md)文本签署；旧“暂不勾选”是前序状态 |
| S0-X2 | 每项操作有明确成功与失败语义 | [x] | SPEC-145 对规范§19清单的文本复核；不等于所有原语已实现或证明 |
| S0-X3 | 形式化工具能够表达并执行状态与迁移 | [x] | [Lean设计](../superpowers/specs/2026-08-18-blk001-lean-formal-model-design.md)、[映照契约](../../lean/README.md)；只覆盖明确子集 |

前序未通过、整改与 CDT 证明链见[语义主题](../architecture/topics/semantics.md)，不将签署外推为完整机器细化。

## 阶段 1 — 启动与最小平台层

**状态：已满足退出条件（2026-10-17，SPEC-146）**

### 交付检查

- [x] S1-D1：QEMU 可重复启动；证据：TEST-001、TEST-002、TEST-003（固定 BIOS profile 连续两次）。
- [x] S1-D2：串口结构化输出与确定性退出；证据：IMPL-001、TEST-001、TEST-002、TEST-003。
- [x] S1-D3：物理内存发现；证据：页帧清单与保留区域测试（SPEC-017）。
- [x] S1-D4：初始页表、GDT/IDT 与 trap 框架；证据：异常和权限测试（SPEC-018）。
- [x] S1-D5：Bootstrap 创建 init Task；证据：SPEC-020 初始对象和 Capability 快照。

### 退出条件

- [x] S1-X1：脚本可无人值守启动并退出 QEMU；证据：TEST-001、TEST-002、TEST-003。
- [x] S1-X2：init 只获得规范定义的初始 Authority。证据：SPEC-061/TEST-008（image Segment、空 Namespace、结构性根、init `Ready→Running`、初始 Audit、`booted`/`AlreadyBooted`、入口范围前置、权限 bitset 去通配符；QEMU 实测 `authority_ready`）。**已勾选（SPEC-146，2026-10-17）**：`0b63bc1` 上复核 `create_state` 的 3 条根/权限/root_ns/Ready→Running/Audit/AlreadyBooted/入口前置；`ISSUE-AUTH-001` 的 §14 image/vspace 偏差按显式细化分叉接受，不阻塞 Authority。
- [x] S1-X3：活动 Segment 与空闲页帧满足唯一归属不变量。证据：SPEC-061/TEST-008（`FrameRegistry` 三分类、带标签取帧、守恒等式 QEMU 实测 `conserved=1`）。**已勾选（SPEC-146，2026-10-17）**：`FrameRegistry` 逐帧 image 向量 + owner 表 + 保留页表帧；`check_conservation`/`check_disjoint`；QEMU `frames_ready` 断言 `conserved=1/disjoint=1`；`ISSUE-FRAME-001/002` 关闭。

**阶段 1 关闭依据**：SPEC-061/TEST-008 的实现与 QEMU 证据 + SPEC-146 复核签署。S1-X2/S1-X3 已勾选；`ISSUE-AUTH-001` 的两条 §14 image/vspace 细化分叉保留为阶段 2/4 缺口，不阻塞 Authority/帧归属条件。

补充整改见 [SPEC-150](../../archive/reports/2026-10-17-stage1-review-remediation-spec150.md) 和 [SPEC-151](../../archive/reports/2026-10-18-stage1-open-issues-spec151.md)；后者关闭 4 项遗留问题。

## 阶段 2 — Capability、Segment、Task 与 IPC

**状态：已满足退出条件（2026-10-17，SPEC-147）**


阶段 2 的实现过程及历史缺口见 SPEC-062–075 报告；签署依据为 [SPEC-147](../../archive/reports/2026-10-17-stage2-exit-review-spec147.md)。带 Capability 的阻塞直投已按[签署后整改](../../archive/reports/2026-10-18-stage2-ipc-review-remediation.md)复验。

### 交付检查

- [x] S2-D1：不可伪造且不复用的句柄表示。**已勾选（SPEC-147，2026-10-17）**：`Handle` encode/decode + generation + 槽索引上界校验；stale/畸形句柄 host 单测。
- [x] S2-D2：Capability 派生、移动、drop 与 stale 检测。**已勾选（SPEC-147，2026-10-17）**：`SYS_CAP_DERIVE`/`SYS_CAP_DROP`、权限收窄、结构性根保护、stale token 可 drop；host 单测。
- [x] S2-D3：Segment create/map/unmap/destroy。**已勾选（SPEC-147，2026-10-17）**：`SYS_MEMSEG_*`、真实 PTE 装/卸、空表帧回收、帧归还、新段清零；`memseg_ready` QEMU。
- [x] S2-D4：Task create/yield/destroy 与单核调度。证据：SPEC-065/TEST-012（完整 §8.1 `SYS_TASK_CREATE`、§8.2 `SYS_TASK_DESTROY`、`SYS_YIELD`；QEMU 实测 `task_ready`）。**已勾选（SPEC-147，2026-10-17）**：`task_ready` 的 create/bad_entry/no_x/deny/destroy/again/map_dead/root_cleared 全部被 xtask 断言。
- [x] S2-D5：Send/Recv、FIFO 邮箱与阻塞恢复。**已勾选（SPEC-147，2026-10-17）**：`SYS_SEND`/`SYS_RECV`、FIFO/直投、接收者绑定授权；`ipc_ready` QEMU。 **2026-10-18 签署后整改**：ISSUE-IPC-001 已修复，ring3 `ipc_ready` 新增带 Cap 的阻塞直投见证；详见[阶段 2 复核报告](../../archive/reports/2026-10-18-stage2-ipc-review-remediation.md)。

### 退出条件

- [x] S2-X1：每项成功和失败路径具有状态转换测试。证据（实现侧）：SPEC-062/063/064/065 的 host 单测 + QEMU 负例注入，调度迁移事件由 SPEC-071/TEST-018 补齐；**已勾选（SPEC-147，2026-10-17）**：`state_audit_ready`（`total=50;to_running=22;to_ready=22;to_blocked=5;to_faulted=1`）。
- [x] S2-X2：两个不可信 Task 只能经授权消息或共享 Segment 交互。**已勾选（SPEC-147，2026-10-17）**：`ipc_ready` 的 `cross=EACCES;send_denied=EACCES` 与 `task_ready` 的 `map_other=EACCES`。
- [x] S2-X3：页帧在对新 Segment 可见前清零。**已勾选（SPEC-147，2026-10-17）**：`memseg_ready.zero=0/zero2=0`；`create_segment_object` 在映射前调用 `mem::zero_frame`。
- [x] S2-X4：stale handle 不会因 ID 复用重新获得 Authority。**已勾选（SPEC-147，2026-10-17）**：generation 释放递增；`stale_handle_is_rejected_after_slot_reuse`；越界解码不 panic。

## 阶段 3 — Namespace、Timer 与 Audit

**状态：已满足退出条件（2026-10-17，SPEC-148）**

**2026-10-18 实现复核整改**：[阶段 3 复核报告](../../archive/reports/2026-10-18-stage3-review-remediation.md)修复 4 项：Mount 图 DFS 栈按边数覆盖，`ns_destroy` 补齐逐条 `NsUnbound`/`NsUnmounted`，对象生命周期 Audit 按准确类型关联，派生链查询上界改为追加式历史容量。新增反例 host 测试；workspace tests、lint、BIOS QEMU 双跑通过。现行 `namespace_ready.unbinds=2`、`state_audit_ready.used=606`；SPEC-148 与 SPEC-151 报告中的旧数值保留为其当时基线。阶段 3 交付/退出条件维持已完成，其证据范围仍为 host/QEMU 有界见证。

### 交付检查

- [x] S3-D1：Namespace bind/unbind/mount/unmount/resolve。**已勾选（SPEC-148，2026-10-17）**：七个操作 + `namespace_ready` 的 binds/unbinds/mounts/unmounts/resolves 计数。
- [x] S3-D2：Mount 环检测与 stale Mount 清理。**已勾选（SPEC-148，2026-10-17）**：DFS + visited 位集；`cycles_rejected=1`/`acyclic_ok=2`；stale Mount 由 `ns_unmount` 清理。
- [x] S3-D3：绝对单调 Timer。**已勾选（SPEC-148，2026-10-17）**：`now` 由 PIT tick 推进；`InvalidTime` 保持状态不变；`timer_ready.now=4`。
- [x] S3-D4：`deadline ≤ now` 时原子立即触发。**已勾选（SPEC-148，2026-10-17）**：`timer_ready.immediate_fired=1`。
- [x] S3-D5：Capability 派生、位置变化与对象生命周期 Audit。**已勾选（SPEC-148，2026-10-17）**：`audit_ready.chain_len=2;derived=1;moves=2;created=1;stale_ok=1`；`SYS_AUDIT` 纯查询。

### 退出条件

- [x] S3-X1：所有 Namespace 解析均终止，活动 Mount 图无环。**已勾选（SPEC-148，2026-10-17）**：路径分量缩短 + DFS/visited；`cycles_rejected=1`/`acyclic_ok=2`。
- [x] S3-X2：每个 Fired Timer 恰有一次对应内核通知。**已勾选（SPEC-148，2026-10-17）**：`timer_ready.exactly_once_ok=1`。
- [x] S3-X3：Audit 能重建 Capability 派生链和位置历史。**已勾选（SPEC-148，2026-10-17）**：`audit_ready.chain_len=2;derived=1;moves=2`；查询不追加事件。
- [x] S3-X4：Task、Namespace、Message 或 Timer 容器销毁不破坏其他对象生命周期。**已勾选（SPEC-148，2026-10-17）**：按 recipient/条目清理；host 单测与 `namespace_ready` 的 c 销毁路径。

## 阶段 4 — Prima 原生运行时与服务

**状态：已满足退出条件（2026-10-17，SPEC-149）** S4-D1 Runtime API/版本协商（SPEC-084/085），S4-D2 ring3 服务管理器（SPEC-103–105、109），S4-D3 三个有状态基础服务（SPEC-106、110–112），S4-D4 用户态驱动/受控 I/O（SPEC-113/114），S4-D5 及 X1–X4 的收口证据见 [SPEC-130](../../archive/reports/2026-10-16-stage4-closure-report.md)。


后续硬化与边界见 [SPEC-149](../../archive/reports/2026-10-17-stage4-exit-review-spec149.md) 和[阶段 1–4 实现复核](../../archive/reports/2026-10-18-stage1-4-implementation-review.md)。

### 交付检查

- [x] S4-D1：原生运行时 API 与版本规则；SPEC-084/085 + SPEC-130。
- [x] S4-D2：init / 服务管理器；SPEC-103–105、109 + SPEC-130。
- [x] S4-D3：日志、Namespace 和基本存储服务；SPEC-106、110–112 + SPEC-130。
- [x] S4-D4：第一条用户态驱动或受控 I/O 路径；SPEC-113/114 + SPEC-130。
- [x] S4-D5：使用消息与共享 Segment 的原生示例应用；[SPEC-129](../../archive/reports/2026-10-16-stage4-native-shared-segment-app-report.md) 的一页起点扩为 [SPEC-130](../../archive/reports/2026-10-16-stage4-closure-report.md) 的 8 KiB 跨页路径，QEMU 两次运行。

### 退出条件

- [x] S4-X1：不依赖 POSIX LibOS 即可自举并运行应用；SPEC-130 的独立 ring3 Rust 原生客户端和 BIOS QEMU 双次启动。
- [x] S4-X2：服务按现行 COSIR §8.1 的最小权限拆分；[SPEC-130](../../archive/reports/2026-10-16-stage4-closure-report.md) 列出初始 Capability、结构性空 Namespace 与运行期额外授予。
- [x] S4-X3：共享 Segment 传 8 KiB 跨页数据；SPEC-130 的执行前取消、越界长度拒绝与恢复重试由客户端/管理器双侧和 QEMU trace 校验。
- [x] S4-X4：驱动从 ring3 向无权映射的客户端数据 VA 写入产生真实 `#PF`，驱动变 `Faulted`，无关客户端随后完成两次校验并到达 `boot_complete`；SPEC-130。

**下游义务登记**：阶段 5 的基座库栈（DOC-002）消费一批内核 ABI 语义，清单与归属见「阶段 5 · 上游前置」表与 BLK-003；这些**不属本阶段交付项**，进入阶段 5 前须逐项评审确认。
## 阶段 5 — POSIX 源码兼容

**状态：已满足退出条件（2026-10-27，SPEC-152）。** 签署范围、验收命令与未覆盖项见[签署报告](../../archive/reports/2026-10-27-stage5-exit-signoff.md)；[M20](../../archive/reports/2026-10-23-stage5-m20-compat-final.md)/[M21](../../archive/reports/2026-10-23-stage5-m21-exit-review.md)保留为签署前评审记录，本节不复制完整兼容矩阵。

### 里程碑证据与边界

| 里程碑 | 已取得的技术证据 | 当前限制 / 后继 |
|---|---|---|
| M0–M4 | [M0盘点](../../archive/reports/2026-10-18-stage5-musl-m0-inventory.md)、[M2边界](../../archive/reports/2026-10-18-stage5-musl-m2-boundary.md)、[M3 musl](../../archive/reports/2026-10-18-stage5-musl-m3-base.md)、[M4文件](../../archive/reports/2026-10-18-stage5-musl-m4-file.md) | 首切片不等于完整 libc；固定初始栈/单文件后端由后继扩展 |
| M5–M7 | [sbase echo](../../archive/reports/2026-10-19-stage5-m5-sbase-echo.md)、[时间](../../archive/reports/2026-10-19-stage5-m6-time.md)、[fd/dup](../../archive/reports/2026-10-19-stage5-m7-fd-table.md) | 冻结用例与 partial 边界；S5-X3 待复核 |
| M8–M11 | [VFS](../../archive/reports/2026-10-20-stage5-m8-user-vfs.md)、[metadata/cwd](../../archive/reports/2026-10-21-stage5-m9-metadata-cwd.md)、[匿名内存](../../archive/reports/2026-10-21-stage5-m10-anon-memory.md)、[树变更](../../archive/reports/2026-10-22-stage5-m11-file-mutation.md) | 固定容量、匿名 arena 与有限文件语义 |
| M12–M13 | [启动/退出](../../archive/reports/2026-10-22-stage5-m12-c-startup.md)、[链接/rename](../../archive/reports/2026-10-22-stage5-m13a-vfs-links.md)、[权限/stdio](../../archive/reports/2026-10-22-stage5-m13b-permissions-stdio.md) | A2有界载体和W7b CLOEXEC本轮通过；无硬链接/持久化 |
| M14 | [TTY原始范围](../../archive/reports/2026-10-23-stage5-m14-tty-input.md)、[本轮IRQ/取消/重启](../../archive/reports/2026-10-25-stage0-5-gap-followup.md) | I1双轮通过；IRQ4/FIFO，有界行规程，无VTIME/流控/job control |
| M15–M16 | [原始线程证据](../../archive/reports/2026-10-23-stage5-m16b3-pthread-join.md)、[本轮线程/futex/取消](../../archive/reports/2026-10-25-stage0-5-gap-followup.md) | W2–W5双轮通过；有限属性/取消/分离出口；共享线程视图待最终范围确认，不承诺完整pthread |
| M17 | [fork/COW原始范围](../../archive/reports/2026-10-23-stage5-m17b4-fork-wait.md)、[本轮完整后继](../../archive/reports/2026-10-25-stage0-5-gap-followup.md) | W6/W7/W7b双轮和Linux参考通过；有界独立视图/OFD、新crt/连续exec；非多线程fork/动态装载 |
| M18 | [原始signal范围](../../archive/reports/2026-10-23-stage5-m18b-sigaction.md)、[本轮mask/EINTR等](../../archive/reports/2026-10-25-stage0-5-gap-followup.md) | W8/W9双轮通过；合并通知/8层现场，无altstack/实时排队，#AC无机器见证 |
| M19 | [loopback UDP N1](../../archive/reports/2026-10-23-stage5-m19-loopback-udp.md) | 仅环回 IPv4/UDP，无 NIC/TCP/DNS |
| VFS / LibOS 基础 | [原始验证](../../archive/reports/2026-10-23-vfs-libos-foundation-report.md)、[本轮会话/OFD](../../archive/reports/2026-10-25-stage0-5-gap-followup.md) | 认证Process holder/fork关闭隔离已验证；阶段5范围不含每LibOS根及多personality。阶段7 P2a已有代理根视图/Store owner原语（host），Linux数据面与QEMU证据待P2b |
| musl 后继补强 | [原始边界报告](../../archive/reports/2026-10-24-musl-port-boundary-report.md)、[本轮验证](../../archive/reports/2026-10-25-stage0-5-gap-followup.md) | 八补丁锁定构建/归档和host5项通过；信号/取消/exec只覆盖本轮有界见证 |
| M20–M21 | [历史出口评审](../../archive/reports/2026-10-23-stage5-m21-exit-review.md)、[本轮技术验收](../../archive/reports/2026-10-25-stage0-5-gap-followup.md) | D6 A已验证；profile v2与D1–D10可审阅，最终范围及组织级签署待确认 |

### 交付检查

以下勾选为 SPEC-152（2026-10-27）的签署结果；"当前子集满足"限于 v2 冻结边界，不外推完整 POSIX 语义。

| ID | 交付物 | 勾选 | 签署处置（SPEC-152；M21 判定保留于评审报告） |
|---|---|---|---|
| S5-D1 | 冻结且版本化 POSIX profile | [x] | [profile v2](../superpowers/specs/2026-10-25-stage5-profile-v2.md) 于 2026-10-27 冻结；v0/v1 为历史契约 |
| S5-D2 | libc适配 | [x] | 有界信号/线程/退出/exec 与本轮 host、Linux 参考、机器双轮通过；边界即 v2 |
| S5-D3 | fd、路径、线程和基础网络子集 | [x] | RAM VFS/OFD、线程、环回 UDP；无持久化/硬链接/NIC/TCP/DNS（见签署报告 unsupported） |
| S5-D4 | 逐API语义映射矩阵 | [x] | [逐入口表](../superpowers/compat/stage5-working-api.md) 与本轮证据对齐；全部 partial 不外推 |
| S5-D5 | Linux差分矩阵 | [x] | 21 项同源参考及完整 BIOS 双轮通过（含 W7/W7b）；有限见证，不证明全部参数组合 |
| S5-D6 | Rust target/core/std | [x] | [D6 A](../superpowers/specs/2026-10-26-rust-d6-scope-decision.md) 的 R1/R2/R3 双轮与 Clippy 通过；B 不在本轮 |
| S5-D7 | persona、符号版本、台账与ABI护栏 | [x] | 静态声明/版本锚点/可见性脚本/拒绝负例通过；无动态版本解析、无内核 persona |

签署范围与最终关闭门见[签署报告](../../archive/reports/2026-10-27-stage5-exit-signoff.md)；[具体评审工件](../superpowers/specs/2026-10-26-stage5-release-decisions.md)记录 D1–D10 的范围来源。

### 上游 ABI 与候选规格归属

BLK-003 已按阶段 5 范围关闭（2026-10-27，SPEC-152）。原生号段以 [prima-abi](../../prima-abi/src/lib.rs)为定义源；1–72的工作映射（52保留、新59–72按本轮host和具体验收程序取证）见[台账](../superpowers/compat/compat-state.md)和[接口说明](../architecture/interfaces.md)，52未分配。候选 DOC-002 的 `0x0xx`、RUXOS 命名与时延目标不自动进入 Prima 契约。

WaitObject/futex、信号、fork/exec、TTY 输入、匿名内存已经有各自的后继技术证据，不能继续以候选阶段的“未实现”表代替当前状态。直接 IPC ≤250ns、动态链接归属、Rust 范围、persona/符号版本及未收口语义按[路线图 D1–D10](../superpowers/plans/2026-10-22-stage5-completion-roadmap.md)与 SPEC-152 的签署范围处置；同步 call/reply 快路径和性能指标不因队列 IPC 通过而完成。

旧 DOC-002 基座库候选与配套走查已按[清理报告](../../archive/reports/2026-11-27-proposal-cleanup.md)
退役；未采纳边界、原审查风险、原路径与 Git/哈希恢复均保留，不再占用当前提案入口。

### 退出条件

| ID | 条件 | 勾选 | 当前依据 |
|---|---|---|---|
| S5-X1 | profile每项API均有映射与可重复测试 | [x] | v2 冻结边界内逐行有映射与测试；不外推逐 API 全部参数 |
| S5-X2 | 每项API标记supported/partial/unsupported | [x] | v2 的 30 行全部 partial；supported 仅 v0 的 2 行；unsupported 清单见签署报告 |
| S5-X3 | 选定开源程序通过冻结测试集 | [x] | echo E1–E6、cat C1、ls L1–L3 双轮 + Linux 参考；集限 sbase echo/cat/ls |

## 阶段 6 — Linux x86_64 静态 ELF

**状态：已满足退出条件并完成出口签署（2026-11-04 技术复核4/4；2026-12-18 出口签署 SPEC-153）。** 按作者完成全部余项的指令实施并统一验收，
[统一验收](../../archive/reports/2026-11-02-stage6-process-and-differential.md)记录完整源码、输入身份、逐调用矩阵、失败/整改和最终运行范围。
普通完整BIOS36组72/72、Linux同ELF11项双轮、G1–G4及七审计停止边界双轮、D14原探针双轮均通过；
普通/Linux特性host1118/1119、lint/特性Clippy、Lean及文档工具通过。2026-12-18
[出口签署（SPEC-153）](../superpowers/reports/2026-12-18-stage6-exit-signoff.md)由项目所有者授权落盘，
严格限于有界 Linux profile v1、D12 八成员与 S6-D1–D5/X1–X4；保留实现复核 RV-1–RV-7、
RV-1 审计承载后继与跨层整改的失败/限制；D13 无 ASLR/可信 canary/密钥声明与 S6-X3 限定范围
按签署报告执行；不是外部第三方认证。阶段7已于2026-11-06另由作者指令启动，见下节且九轨未勾选。

[D12白名单](../superpowers/compat/stage6-static-whitelist.md)八成员及[Linux profile v1](../superpowers/compat/stage6-linux-profile-v1.md)有界冻结；
每行Linux入口为partial，未实现项明确unsupported。D11动态链接留阶段7；D13公开确定AT_RANDOM无机密/ASLR主张。
D14仅单核双人格桩探索与模型，不冒充7-A完整交付。前序构建切片和历史超时/失败按报告链保留；
本轮明确后继其“未执行”状态，不改写历史结果。普通VFS任意大文件exec、实时信号/备用栈、XSAVE/AVX、
完整pid命名空间及完整POSIX/Linux不在本冻结范围。

2026-11-06[复核整改](../../archive/reports/2026-11-06-stage6-review-remediation.md)补齐既有容量边界与实现硬化，
不扩大profile或改变退出勾选。S6-X3的窄口径守卫已接入lint；阶段5原生`clone_call`仍含既有`CLONE_*`
标志适配，不能把“Gate不解释Linux调用”外推为全仓库没有任何Linux形状的适配。此审查遗漏与门禁限制见整改报告。

### 交付检查

- [x] S6-D1：静态 ELF 加载器与 Linux 初始栈。冻结制品真实PT_LOAD/BSS和8页栈双轮运行，argv/env/auxv与失败回收按契约验证。
- [x] S6-D2：OS 中立的 syscall / exception 递送机制。实验性73–89、代理复制/上下文/生命周期、G1–G4及审计停止双轮通过；TCG分段计量不承诺硬件延迟。
- [x] S6-D3：版本化的 Linux LibOS syscall profile。v1按命名观察和partial/unsupported范围冻结。
- [x] S6-D4：所选 profile 必需的 futex、TLS 和进程环境。P1/P2、静态pthread及fork/exec/wait矩阵双轮通过。
- [x] S6-D5：未修改静态 ELF 白名单与测试镜像。D12八成员原始字节在pinned Linux/Prima各项通过，额外M3/M4不扩白名单。

### 退出条件

- [x] S6-X1：白名单中的静态 ELF 无需修改即可运行。D12八成员双轮通过。
- [x] S6-X2：支持的 syscall 与参考 Linux 通过差分测试。v1命名变体与M3/M4矩阵双轮通过。
- [x] S6-X3：HexArc / COSIR 不包含 Linux 专属对象或 syscall 语义。Gate递送路径与COSIR按有界范围复核；既有原生clone适配偏差及本次源码守卫的限定范围见[RV整改](../../archive/reports/2026-11-06-stage6-review-remediation.md#审查纠偏与门禁边界)，不外推为全内核无Linux形状适配的证明。
- [x] S6-X4：未支持 syscall 得到确定且可审计的失败。ENOSYS原号/参数/cookie/结果与一次性终结核对通过。

> 注：候选规格（DOC-002）把 `ld.so` 最小动态链接闭环列为 P0、随阶段 5 交付，而白皮书把“动态链接”列为阶段 7 候选。**已裁决（D11/D4，SPEC-152）**：动态链接留阶段 7 的 7-E，阶段 6 的输入必须无 `PT_INTERP`；不得两处各写一套。

## 阶段 7 — 扩展与硬化

**状态：进行中。** 2026-11-06 由作者指令启动。技术切片与正式退出分开记录，九轨均须独立签署。

[九轨退出条件](#九轨退出条件) · [阶段 7 重点证据](#阶段-7-重点证据) · [早期工作记录](#阶段-7-早期工作记录) · [阶段 7.1 提案](#阶段-71--联合回归与交付基线)

**并行质量工作**　[Rattle 证明复核试点](../superpowers/plans/2026-12-21-post-stage7-roadmap.md)已完成[首轮句柄代次细化重放、变异拒绝与过期检查](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#阶段-7-句柄证明复核账本)，待独立审阅。后续按[提案](../superpowers/specs/2026-12-23-rattle-design-adoption.md)逐项评审，不改变九轨退出条件。

[seL4、Genode、MINIX 3 三项独立提案](../superpowers/plans/2026-12-21-post-stage7-roadmap.md)已列入评估计划，分别对接 7-D、7-C 和 7-F/7-G，尚无新增验收结论。

### 九轨退出条件

[2026-10-31 范围裁决](../superpowers/specs/2026-10-31-stage7-scope-decisions.md)承接 [D16](../superpowers/specs/2026-10-28-stage6-7-release-decisions.md)，确认九轨均为必交付。以 QEMU 为正式验收平台，AArch64 限单核机制验证。顺序可随证据调整，规格、白名单与量化门槛逐片冻结。

D14 人格桩不等同于 7-A 退出。D15 状态分区要求见 [S7-B.1 设计](../superpowers/specs/2026-11-27-stage7-smp-state-partition.md)。复核时连读[范围讨论](../superpowers/specs/2026-10-31-stage7-scope-decisions.md)、[启动报告](../../archive/reports/2026-11-06-stage7-start.md)、[执行计划](../superpowers/plans/2026-11-06-stage7-execution.md)和[实现审查](../superpowers/reports/2026-12-04-stage7-implementation-review.md)。

| ID | 子轨 | 优先级 | 退出条件（摘要） | 勾选 |
|---|---|---|---|---|
| 7-0 | 工程底座（CI、验收分组、基准、发布工件） | P0 | `test/lint/tcb/docs check` 在 CI 通过；5项基准及制品可复核；基线后冻结的性能门槛通过 | [ ] |
| 7-A | Linux + Prima 原生/POSIX 并存 | P0 | 真实白名单、独立语义状态/根/能力视图、显式共享服务；未授权跨域拒绝；单侧故障和耗尽后另一域持续进展（[证据与边界](../superpowers/reports/2026-12-19-7a-dual-personality-isolation-whitelist.md)：隔离与双白名单 QEMU 通过，组织级独立复核未做） | [ ] |
| 7-B | x86_64 SMP（先做状态按 CPU 分区） | P0 | 2/4 vCPU；并行 fork/exec 无丢唤醒；TLB shootdown 正确；[扩展性曲线与验证范围](../superpowers/reports/2026-12-20-stage7-7b-smp-runtime.md) | [ ] |
| 7-C | 核心资源及I/O配额 | P1 | CPU/内存/Task/句柄/队列/审计及磁盘空间/I/O请求/网络带宽逐项计量；超限隔离与生命周期对账（[实现与范围](../superpowers/reports/2026-12-20-7c-quota-completion.md)：全部维度已有实现与范围化证据；首次完整套件仅 W7 帧所有者元数据触顶，扩至 2304 后 W7 双轮通过，合并后整套复跑五组超时、单独复验通过；SMP 运行期按域计费与节流恢复，guest 覆盖磁盘空间、块账本和内存 UDP 耗尽；组织级独立复核未做） | [ ] |
| 7-D | 完整选择性撤销 | P1 | 能力、会话、映射、DMA及未决请求分别定义完成点；旧授权不能再访问或因重启复活，无关域不受影响（[实现与范围](../superpowers/reports/2026-12-20-7d-revocation-completion.md)：死会话槽回收 QEMU 探针与敏感反例、重启旧句柄/会话失配、`Formal.Incarnation`；历史父链与 Namespace 槽回收、q35 VT-d 旧地址拒绝和设备复位、双域双盘持续读、owner 槽耗尽仅 host、无多 CPU 同时撤销压力；组织级独立复核未做） | [ ] |
| 7-E | 双 personality 动态链接 | P2 | Linux未修改动态ELF与Prima原生/POSIX动态应用分别通过冻结程序/库白名单（[有界实现与证据](../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md)：两条路径覆盖正反例、绑定失败后重新装载及 TLS 恢复，原生变体跨管理器重启；自定义有界 ELF64 ABI/极小共享库，非上游 musl/glibc `ld.so`；文件映射/懒绑定/动态 TLS/通用恢复未做；组织级独立复核未做） | [ ] |
| 7-F | IOMMU、用户态驱动与持久化 | P2 | 块设备与网络驱动、DMA隔离、从盘启动、跨重启文件持久化分别验收（[7-F 证据](../superpowers/reports/2026-12-22-stage7-7f-devices-iommu-persistence.md)：四项各有 host/QEMU 范围证据，补充复位确认、迟到票据拒绝和 DMA 逐页回收；无 MSI-X/协议栈/从 RedoxFS 装载内核/物理断电；组织级独立复核未做） | [ ] |
| 7-G | 用户态组件透明恢复 | P2 | 冻结端到端协议内，LibOS/服务/驱动崩溃后应用继续执行，请求不丢失、不重复产生副作用；配额/审计一致（[退出就绪评估](../superpowers/reports/2026-12-18-stage7-g-exit-readiness.md)：动态 Store 五窗口、管理器换代与设备实例恢复分项验证，已补[在途读自毁与独立 worker 接管](../superpowers/reports/2026-12-26-driver-task-death-recovery.md)和 [Rust Linux 代理稳定身份](../superpowers/reports/2026-12-26-stage7-client-identity-recovery-report.md)，[原生动态应用跨驱动死亡续行](../superpowers/reports/2026-12-27-stage7-r3-r4-r6-takeover.md)已覆盖冻结恢复夹具，默认 C 客户端与独立复核仍待补齐） | [ ] |
| 7-H | AArch64 单核机制验证 | P2（后期） | 同一POSIR契约下能力隔离、内存、调度、IPC的对应 `COMPAT-TEST`；不要求完整应用或设备对等（[7-H 契约与证据](../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)：QEMU 单核 61 条规范观察与独立宿主参考两轮逐行一致；仅四类机制/冻结配置，无完整应用、SMP、设备、持久化、恢复或 Lean 新定理；组织级独立复核未做） | [ ] |

顺序：`7-0 → 7-A → 7-B → 7-C/D → 7-G → 7-E/F → 7-H`。D14 按启动记录调整为在 S6-M1 正式架构评审前完成一次 7-A 的**有界探索原型**（单核、≤2 人周、不勾选任何条件）；本轮[ring3 人格桩探索](../../archive/reports/2026-10-29-stage6-m1-blocker-closure.md)已双轮通过，未否定该有界假设；仍不构成完整多 LibOS 或 7-A 退出。若后继原型否定，暂停阶段 6 并回到架构假设评审。SMP 不在白皮书成功标准内，但它是可信度门槛（D15）。

[跨层设计收口计划](../superpowers/plans/2026-12-01-design-gap-closure.md)补充资源生命周期、
多核回收/期限、撤销、配额/审计、持久化与恢复的冻结依赖，并单列实现偏差及验证缺口；
Windows、桌面与产品化仍按各自范围推进。本次只新增计划入口，不新增运行证据或更改退出条件。

[系统可用性计划](../superpowers/plans/2026-12-01-usable-system-roadmap.md)进一步细化稳定机制、
RedoxFS 存储、动态命令行/真实网络、安装管理更新及后续桌面，目标任务为 guest 内安装程序、
交互运行/联网读写、同步退出、重启后继续使用数据；具体技术与应用输入仍逐片冻结，非当前通过结论。

上述顺序是起步假设，非新确认的严格串行计划：7-A耗尽隔离需最小配额先到位，7-G完整恢复
验收需对应7-E/F功能。正式验收平台为QEMU，实机不作退出条件；应用范围为命令行与服务白名单。
关键配额、撤销和恢复性质必须建模并证明，并附实现映照与故障注入证据；量化门槛、白名单、
平台配置和故障协议须按[冻结门](../superpowers/specs/2026-10-31-stage7-scope-decisions.md#8-实现前和签署前的冻结门)进一步确定。
整机重启后的应用续执行不在透明恢复范围，文件持久化义务独立保留。7-0已有宿主工件互斥、
CI分组接线、73056ba自身干净远端九组/97份归档、五类有界单核方法/基线，以及带许可事实的源码/验收证据包首片和根Cargo锁定输入材料；
本机超时仍需稳定性后继；多核与门槛、完整组件映照、逐归档文本缺口、其它外部输入图及镜像字节绑定、真实双personality和其它机制证据仍须独立提供。

独立候选扩展：[Windows LibOS 计划书](../superpowers/plans/2026-10-31-windows-libos-roadmap.md)。
作者已选择控制台与服务优先（PE64、DLL、文件、进程/线程、同步与异常）；技术路线及profile仍为提案，
不替换上述Linux + Prima原生/POSIX组合，也不自动增加第三个阶段7必交付personality。
2026-11-26 起落地的有[M0 有界基线](../superpowers/specs/2026-11-26-windows-m0-baseline.md)、
[M1 PE/ABI 宿主模型](../../archive/reports/2026-11-26-windows-m1-pe-model.md)、
[M2 前置平铺装载模型](../../archive/reports/2026-11-26-windows-m2-preflight.md)、
[M2 ring3 原型](../../archive/reports/2026-11-26-windows-m2-ring3.md)，以及 2026-11-27 的
[M2 真实 DLL 导出与发布失败清理](../../archive/reports/2026-11-27-windows-m2-real-dll.md)与
[M3 部分交付](../../archive/reports/2026-11-27-windows-m3-loader-runtime.md)：参考 Windows、
SDK、程序白名单与 WIN-D1–D7 仍未冻结；ring3 仅以专用 feature 运行有限 PE 子任务（真实
`winpe-stub.dll` 导出与三 DLL 转发），整映像 R+X，无按节权限/TEB/PEB/TLS/API-set 清单/
`DllMain`/堆/错误/参考差分；完整 M0、M2 与 M3 均未通过。2026-11-27
[计划审计](../../archive/reports/2026-11-27-windows-plan-audit.md)列出 3 项阻断与若干
修订建议；[阻断处置](../superpowers/specs/2026-11-27-windows-blocker-decisions.md)
已冻结 M0 前原型通道与 M4 硬门、D3b 内核 GS/`swapgs` 分期与 D4 共享 root v1 契约。
参考宿主定为 WinBoat 托管的真实 Windows guest（探针在 guest 内原生执行；镜像/哈希/
逐 API 行仍未固定）。上述 Windows 切片当时未实现 GS、D4 与 M4+。后续通用 GS 机制见[早期工作记录](#阶段-7-早期工作记录)，其证据不覆盖 Windows TEB/TLS 或 M4+。

文档维护记录：[2026-10-24 生命周期治理与清理](../../archive/reports/2026-10-24-documentation-lifecycle-report.md)仅更新文档与检索工具，不新增 OS 运行证据，不改变上述阶段状态、勾选、profile 或阻塞结论。

研究架构方案：[异构 ISA 融合内核](../superpowers/specs/2026-11-24-heterogeneous-isa-hybrid-execution-design.md)
定义多 ISA 执行体共享对象/权限/资源权威状态及本地硬件状态的协作，按共享基座、对象融合、
执行融合、集成验收推进。共享 ABI、平台和联合细化须先冻结/验证，尚无融合运行证据；
统一镜像适配纯 x86、纯 ARM、混合平台是部署目标，FCSA/CHI C2C/UCIe 与先进封装是
平台设计依据，均未形成 Prima 实现或硬件互操作证据。UNIFICO 仅为编译布局参考。
方案不扩大阶段 7 的 AArch64 单核范围，不自动加入 ARM SMP
或 DBT 必交付项。历史发现与未修复偏差见[复核记录](../../archive/reports/2026-11-27-architecture-isa-re-review.md)。

[2026-10-31 日志附件整理](../../archive/reports/2026-10-31-documentation-log-inline.md)将必要输出内嵌到原证据报告，移除独立日志附件并保留Git恢复路径；不新增运行证据，整理时的退出0/4保持；2026-11-04的技术退出后继见阶段6节，历史失败保留。

### 阶段 7 早期工作记录

本节记录各切片形成时的测试和限制。早期 G1-d 的待办请连读[监督与恢复后继](../architecture/topics/recovery.md)，P5 探针请连读[非探针运行与复测](#阶段-7-重点证据)。

#### 工程基线

- 7-0已取得73056ba自身干净远端九组及97份归档核验；五类有界单核基线、源码/验收证据包及根Cargo输入材料已有结果，G4内核路径独立保留

#### 每 CPU 状态、调度与 IPI

- P5-3a后已落GS-1（`syscall`路径`swapgs`与每任务用户GS）、GS-2（异常/中断/IRQ入口出口`swapgs`及NMI/IST，真实LAPIC自注入NMI矩阵双轮通过）与GS-3（每CPU GS区与经`%gs`的CPU索引，`-smp 2/4`探针四项计数等于vCPU数）
- P5-3b-1（CPL0 `int 0x80`/`#PF`现场改为每CPU槽，`-smp 2/4`探针四项计数等于vCPU数）
- P5-3b-2（CPL3 `int 0x80`/`#PF`/`USER_FRAME`、`syscall`快路径与`resume`跳板改为每CPU槽，每CPU从CPL3自检，`-smp 2/4`六项计数等于vCPU数）
- P5-3b-3（每CPU可运行队列/owner/单运行者、AP真实调度、双核屏障/跨核唤醒/真实fork/嵌套#PF，`test-sched`两轮通过，命令用MTTCG）
- P5-3b-4（held-launch/prepared fork/线程创建放置、双核exec换根与4轮跨核丢唤醒矩阵，修复`SYS_SEND`直投判定丢唤醒；Gate内部创建路径与服务管理器流程未接）
- P5-3b-5（Gate spawn/fork子任务按客户owner CPU发布，host单测；exec后CPU1→CPU0反向4轮跨核阻塞/唤醒，`reverse_ok=2`；Gate端到端、服务管理器流程与程序级fork/exec矩阵未做）
- P5-3b-6（pre-exec fork子进程并发exec第二映像，父进程exec后核对；随后fork/exec后双向唤醒，`forkexec_ok=2`、`post_ok=2`；exec后二次fork缺页未采用；Gate端到端与服务管理器流程未做）；P5-4-1（AP根LAPIC窗口、有界定向IPI传输与丢确认超时探针）与P5-4-2（共享单页窗口、单调ticket广播、目标先观测旧翻译再`invlpg`、有界全目标确认、重复投递只计忽略与受控静默确认超时，`-smp 2/4`双轮逐字节一致，未接调度/COW/fork/exec/exit或帧回收路径，见[报告](../superpowers/reports/2026-12-01-p5-4-2-tlb-shootdown.md)）

#### STAB-2 机器故障与复测

- STAB-2把exec后二次fork的取指缺页定位为并发exec段过早回收（staged位隔离在途段后`test-sched`恢复`refork_ok=2`，见[报告](../superpowers/reports/2026-12-01-stab2-exec-refork-reclaim.md)），并把N1的`interrupt=0`挂起定位为阻塞前信号丢唤醒与已交付数据取消语义（内核阻塞前检查+服务端回滚，高负载下N1输出完整、报文总数有界漂移，见[报告](../superpowers/reports/2026-12-01-stab2-n1-signal-wakeup.md)）；
- 高负载下启动期`preempt_ready`标记缺失已定位为宿主饥饿下探针收尾早于自旋标记写入，收尾改为等标记落盘（干净环境事件逐字节不变，见[报告](../superpowers/reports/2026-12-02-stab2-preempt-marker-settle.md)）；
- STAB-2收口：同一提交链两次完整72轮均使V2/N1各两轮通过、历史30秒超时未复现（首版仅W7因域限失败，与STAB-2无关；V2原始超时根因未单独证明），见[收口报告](../superpowers/reports/2026-12-03-stab2-closeout.md)

#### STAB-1 映射、停核与回收

- STAB-1a已把shootdown目标集/ticket/确认提取为默认编译基础设施（按叶PTE物理地址判定、每CPU根快照随resume更新），见[报告](../superpowers/reports/2026-12-02-stab1a-tlb-protocol.md)；
- STAB-1b已把定向IPI、有界确认与确认前不回收接入`memseg_map/unmap/protect`、`vspace_access_enable`与COW换叶，远程发送仅在`sched-percpu`镜像启用（锁自旋钩子参与确认），单核目标集为空且默认事件不变，共享root真实路径矩阵与并发窗口留1d，见[报告](../superpowers/reports/2026-12-02-stab1b-shootdown-integration.md)；
- STAB-1c把“清叶→目标集→确认→才归还/延迟归还表帧”统一到`memseg_unmap`、自毁、`teardown_vspace`与`exec_teardown`，并补齐用户输出COW换叶的远程失效；fork因拒绝多线程、父root单一运行者仍走本地CR3刷新（放宽前置须补全），见[报告](../superpowers/reports/2026-12-02-stab1c-fork-exec-exit.md)；
- STAB-1d新增`shootdown-probe`受控共享root矩阵：AP采用同一真实任务根，BSP走真实`memseg_unmap/map`，`-smp 2/4`各两轮覆盖旧翻译→新映射、缺确认有界超时、延迟确认、重复投递忽略与换根安全（MTTCG；AP以CPL0自旋确认，不用中断handler），见[报告](../superpowers/reports/2026-12-02-stab1d-shared-root-matrix.md)；
- STAB-1e用`MutationGuard`覆盖卸载的“目标集→清叶→确认”，`activate_current`在根正被卸载时等待并在栅栏后发布，矩阵新增`activate_wait=AP数`（guard释放前目标不得返回执行），见[报告](../superpowers/reports/2026-12-02-stab1e-activation-window.md)；
- STAB-1f把根PML4改为跨CPU延迟回收（无在线CPU当前根指向时才释放），矩阵在AP仍激活根时真实`task_destroy`，要求`retire_safe=1`后才由AP离开触发回收，见[报告](../superpowers/reports/2026-12-02-stab1f-root-retirement.md)；
- STAB-1g建立CS感知停核：外部IRQ入口传入被中断CS，停核ticket只在CPL3来源停放并确认，矩阵让AP进入第二用户根、核验IF与用户标记后`-smp 2/4`各两轮`stop_safe=AP数`；同时把引导根的LAPIC窗口复制进自建内核根（任务根内EOI原先缺映射），见[报告](../superpowers/reports/2026-12-02-stab1g-cs-aware-stop.md)；
- STAB-1h补CS门控反例：目标在CPL0开中断收到停核IPI只EOI不停放，进入CPL3后才停放，`-smp 2/4`各两轮`cs_gate=AP数`，见[报告](../superpowers/reports/2026-12-02-stab1h-cs-gate-negative.md)；
- STAB-1i冻结终止语义：终止位拒绝调度/唤醒，`resume`命中即撤出；`finish_process`在sched镜像先置位并停核屏障，无在线CPU运行成员后才拆除，超时清位并`EAGAIN`，见[报告](../superpowers/reports/2026-12-02-stab1i-termination-quiesce.md)；
- STAB-1j在`test-sched`收尾建立真实跨CPU进程组（leader在CPU1进入CPL3、非leader成员在CPU0真实`SYS_PROCESS_EXIT`），停核屏障按成员位图停放CPU1后拆除并清终止位，新增独立`SMP|stopexit=`行（既有`sched`行逐字节不变），`-smp 2/4`各两轮通过，见[报告](../superpowers/reports/2026-12-02-stab1j-cross-cpu-group-exit.md)；
- STAB-1k用同一受控组验证负例：成员在内核长路径时屏障超时、撤回停核ticket、清位并`EAGAIN`，成员回CPL3后重试才停放与拆除；同时修复迟到IPI误停活任务与sched镜像停核漏EOI（同向量后续IPI被ISR阻塞），`-smp 2/4`各两轮`stopperr`通过，见[报告](../superpowers/reports/2026-12-02-stab1k-quiesce-timeout-eagain.md)；
- STAB-1l把`prepare_task_output`的COW换叶远程失效从“仅本CPU为当前根”改为按目标root始终失效（单核目标集为空），shootdown矩阵新增跨CPU输出COW阶段（AP先装旧只读翻译、真实输出换叶后必须读到新值）；临时回退该行可复现`shootdown-output-stale`，修复后`-smp 2/4`各两轮`output_cow=AP数`，见[报告](../superpowers/reports/2026-12-03-stab1l-output-cow-shootdown.md)；
- STAB-1m强化退休根负例：`task_destroy`后在AP仍持有该根时连续4次驱动回收，要求精确根持续滞留，AP离开后才释放，新增`retire_hold=1`；移除回收守卫会先触发既有`root-freed-early`检查（已登记），`-smp 2/4`各两轮通过，见[报告](../superpowers/reports/2026-12-03-stab1m-retired-root-hold.md)；
- STAB-1n把终止位门控变成负例：置位时发布被拒且目标不执行，清位后同一目标正常运行为控制组，运行中再置位时唤醒不入队（移除`place`/`wake`守卫分别复现`code=1`/`code=5`失败）；`test-sched`增至8行事件，`-smp 2/4`各两轮通过，见[报告](../superpowers/reports/2026-12-03-stab1n-termination-gate.md)；
- STAB-1o验证成员阻塞于`SYS_RECV`时的组退出：屏障必须立即通过并拆除阻塞成员且不恢复执行；负例发现并修复空闲CPU当前任务快照残留（停核屏障误判阻塞成员仍在运行），移除该清零可复现`blkexit`失败；`test-sched`增至9行事件，`-smp 2/4`各两轮通过，见[报告](../superpowers/reports/2026-12-03-stab1o-blocked-member-exit.md)；
- STAB-1p把“替换后激活必见新叶”变成并发激活反例：在目标集走查之后、确认发布之前开窗，AP离开根后在窗口内重新激活并读取替换后的叶；临时把失效移到写叶之前可复现`SMP|FAIL|shootdown-replace-stale`，`-smp 2/4`各两轮`replace_order=AP数`，见[报告](../superpowers/reports/2026-12-03-stab1p-replace-order.md)

#### STAB-3 与 STAB-4 撤销和配额

- STAB-3修复`ISSUE-REVOKE-CONTAINER-001`：撤销只删活动位置/记录与槽位，消息/Namespace保留退休句柄并按其不可变历史`(slot,generation)`识别，`ns_unbind`/接收/销毁预检后交付或清理，槽位复用不复活旧授权；新增普通子树、消息、槽复用与审计满原子性反例，完整72轮/gate I1/sched/shootdown通过，见[契约](../superpowers/specs/2026-12-03-stab3-retired-container-token.md)与[报告](../superpowers/reports/2026-12-03-stab3-retired-container-token.md)；
- STAB-4a按能力空间(`Process.cap_space`)为Task与Capability建立准入（每域8/64），计数由表结构现算，线程创建/fork/`task_create`/派生路径在改动前预检；host反例覆盖单域耗尽隔离与释放后对账，完整72轮、gate I1、sched/shootdown通过；页帧/队列/审计/磁盘-I-O-网络与guest内耗尽探针仍未覆盖，7-C未勾选，见[契约](../superpowers/specs/2026-12-03-stab4-space-quota.md)与[报告](../superpowers/reports/2026-12-03-stab4-space-quota.md)；
- STAB-4b在`shootdown-probe`收尾用活Task域做guest内Capability配额检查（填充/拒绝/跨域隔离/drop后恢复，见证`cap_quota=1`），移除域预检可复现`quota-fill`失败；Task维度仍为host反例，页帧/队列/审计/磁盘-I-O-网络未覆盖，7-C未勾选，见[报告](../superpowers/reports/2026-12-03-stab4b-guest-cap-quota.md)；
- STAB-4c在guest内新建独立Task域，用`thread_create`填满8个Task、验证继续拒绝、init域隔离与线程销毁后恢复（见证`task_quota=1`），移除域预检可复现`task-quota-fill`；fork族级配额、共享`cap_space`压力与页帧/队列/审计维度仍未覆盖，7-C未勾选，见[报告](../superpowers/reports/2026-12-03-stab4c-guest-task-quota.md)；
- STAB-4d把每域映射页纳入准入：以`TaskVspace`条目计上限1536，`memseg_map`/`check_exec`/fork/`task_create`在改叶或分配前检查，fork/COW复制按子根重复计入；host反例覆盖域满拒绝、跨域隔离与解除后恢复，完整72轮、Linux差分（含526页映像与M4-fork）、sched/shootdown通过；guest内耗尽探针、物理帧/COW共享计费、队列与审计维度仍未覆盖，7-C未勾选，见[契约](../superpowers/specs/2026-12-03-stab4-mapped-pages.md)与[报告](../superpowers/reports/2026-12-03-stab4d-mapped-pages.md)；
- STAB-4e把每域的IPC排队消息纳入准入：以一条排队消息占用一个全局队列槽位为单位，归属取发送方能力空间并在入队时快照，上限16（SPEC-106记载init连续发12条端点移交消息，8槽曾因此丢尾，故下限高于12），全局32槽不变；域耗尽只拒绝该域、其它域继续进展，消息被接收后本域恢复准入，计数由队列现算；host反例覆盖域满拒绝、跨域隔离与恢复，guest见证`queue_quota=1`在`shootdown-probe`收尾取得，2/4 vCPU各双轮与Linux差分、代理路径通过，完整72轮本机超时且基线对照同点超时；审计域预算与全局保留、CPU/句柄/物理帧/磁盘-I-O-网络维度仍未覆盖，7-C未勾选，见[契约](../superpowers/specs/2026-12-03-stab4-ipc-queue-quota.md)与[报告](../superpowers/reports/2026-12-03-stab4e-ipc-queue-quota.md)

#### 有界回归与未覆盖项

- 本机以`PRIMA_LINUX_ELF=/usr/bin/busybox`（sha256与D12冻结值一致）跑通完整72轮；上述均受控探针、普通镜像不启用，可运行队列之外的准入规则仍未整体闭合，P5未签署；本机超时限制保留，多核、门槛、材料缺口/其它输入图及镜像包待完成

#### G1 受管组与管理器

- G1-c 已把受管组表接上 `Group` 能力与 `SYS_GROUP_CREATE/JOIN/DESTROY`（91–93），销毁复用既有 Task 路径并做原子预检；
- G1-d 已在 `service-group` feature 下接入管理器（建组、端点 join、Destroy 副本保留），默认镜像保持既有事件与句柄编号不变；监督者启动、Destroy 副本移交与管理器重启仍未实现，7-G 未勾选，见[G1-c 报告](../superpowers/reports/2026-12-04-dg5-group-kernel.md)与[G1-d 报告](../superpowers/reports/2026-12-04-dg5-group-manager.md)。

#### 早期报告入口

[启动与首片报告](../../archive/reports/2026-11-06-stage7-start.md)、
[CI后继报告](../../archive/reports/2026-11-06-stage7-ci-evidence.md)、
[远端CI整改报告](../../archive/reports/2026-11-07-stage7-ci-remediation.md)、
[九组CI与Gate基线](../../archive/reports/2026-11-07-stage7-ci-green-gate-baseline.md)、
[G5用户态基线及回归](../../archive/reports/2026-11-07-stage7-gate-user-benchmark.md)、
[I1 IPC基线及N1远端后继](../../archive/reports/2026-11-07-stage7-ipc-benchmark.md)、
[C1 COW基线及整改自身远端后继](../../archive/reports/2026-11-07-stage7-cow-benchmark.md)、
[L1 LibOS基线与C1自身远端后继](../../archive/reports/2026-11-08-stage7-libos-benchmark.md)、
[源码/验收证据包与73056ba自身远端](../../archive/reports/2026-11-08-stage7-evidence-package.md)、
[Cargo输入源码/NOTICE材料](../../archive/reports/2026-11-08-stage7-cargo-materials.md)、
[执行计划](../superpowers/plans/2026-11-06-stage7-execution.md)、
[共享工件互斥契约](../superpowers/specs/2026-11-06-stage7-artifact-exclusion.md)以及
[GS-1 `syscall` 路径 `swapgs`](../../archive/reports/2026-11-27-p5-gs1-syscall-swapgs.md)、
[GS-2 陷阱 `swapgs` 与 NMI/IST](../../archive/reports/2026-11-27-p5-gs2-trap-swapgs-nmi.md)、
[GS-3 每 CPU GS 区](../../archive/reports/2026-11-27-p5-gs3-percpu-gs-area.md)、
[P5-3b-1 CPL0 入口现场每 CPU 槽](../../archive/reports/2026-11-27-p5-3b1-entry-percpu.md)、
[P5-3b-2 CPL3 入口、快路径与恢复跳板](../../archive/reports/2026-11-28-p5-3b2-user-fastpath-percpu.md)、
[P5-3b-4 held-launch 放置、双核 exec 与丢唤醒矩阵](../../archive/reports/2026-11-28-p5-3b4-launch-exec-lost-wakeup.md)、
[P5-3b-5 Gate 创建路径放置与反向丢唤醒矩阵](../../archive/reports/2026-11-28-p5-3b5-gate-placement-reverse-wakeup.md)、
[P5-3b-6 程序级 fork/exec 与后置丢唤醒矩阵](../../archive/reports/2026-11-28-p5-3b6-program-fork-exec-post-wakeup.md)、
[P5-4-1 AP LAPIC 窗口与有界定向 IPI 往返](../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md)、
[P5-3b-3 每 CPU 队列、放置与真实双核负载](../../archive/reports/2026-11-28-p5-3b3-queue-placement.md)记录实际范围。

## 阶段 7.1 — 联合回归与交付基线

**状态：进行中（未签署；阶段 7 九轨仍 0/9）。** [逐阶段补强计划](../superpowers/plans/2026-12-21-stage7-1-consolidation.md)安排在阶段 7 正式退出与阶段 8 安装接入之间。[九轨剩余缺口与 G6–G8 复验](../superpowers/plans/2026-12-21-stage7-1-consolidation.md#阶段-7-剩余缺口与联合复验)已编入 7.1-A 至 D 及 7.1-R。阶段 7 必交付仍在原轨关闭，签署范围与九轨勾选保持不变。

2027-01-02 [G6 独立复测与未冻结裁决](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#g6-独立复测与未冻结裁决)在 0c88512 重采 75 次，前后 180 条启动输入一致。单、双、四核分别 7、5、11 项超限，合计通过 49/72。保留首次候选值，宿主隔离与数值冻结未通过，7-0 不勾选。默认 BIOS 沙箱内参考失败，沙箱外 72 轮通过。

2027-01-02 [本机三组基准复核](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#本机三组基准复核)在 9c702dd 完成固定亲和性单、双、四核各 25 次，150 轮、240 文件复算，72 项候选及超限反例可复核。宿主仍共享，隔离未确认，数值未冻结，7-0 保持开放。

2027-01-02 [本机暂定正式环境首次采样](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#本机暂定正式环境首次采样)按项目方指定采用本机。c3d11e9 五类单核 25 次通过，50 轮、80 文件复算通过，baseline_eligible=true。原有历史判定保留。仍待隔离和镜像复核、2/4 核方法及数值门槛，7-0 未退出。

2027-01-02 [7-0 发布材料补证](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#7-0-发布材料补证)复核 37f43a7 的两个输入包及缓存。五处 Cargo 缺口中三处有补充候选正文，range-tree 和 seahash 仍缺。最终镜像清单、外部源码构建材料及分发字节绑定待验，7-0 保持开放。

2027-01-02 [37f43a7 逐次启动输入复核](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#37f43a7-逐次启动输入复核)通过干净十组 CI 和独立 smoke。十组核对 235 次启动、267 条启动文件输入、203 条组末记录，默认 BIOS 72 轮逐条配对。仅覆盖本地捕获路径，未签署发布镜像。G6 本机 25 次通过，交接检查仍有历史对照身份及五处差异。九轨勾选不变。

2027-01-02 [68c67df 组末制品字节复核](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#68c67df-组末制品字节复核)通过干净十组 CI 与独立 smoke。十组 203 条组末制品记录全部匹配，旧候选 26 条缺失或不符仍保留。尚未逐轮绑定启动镜像或签署发布物。G6 本机 25 次通过，交接检查仍报对照身份与五项差异，九轨状态不变。

2027-01-02 [4b8f9eb 同候选回归与管理器中断](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#4b8f9eb-同候选回归与管理器中断)在同一干净提交通过十组 CI、smoke、默认 BIOS 72 轮、五个销毁后 drop 前退出点、P6 双配置和驱动接管。四核一轮暂停 30 次、恢复 29 次、任务清位 1 次。G6 本机 50 轮，未冻结。完整交接退出 1，原对照不干净及五项差异，九轨未签署。仍缺普通配置恢复、真实在途跨域写及独立评审等证据。

2027-01-01 [7-A Store 主体与策略复验](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#7-a-store-主体与策略复验)在专用镜像两轮各通过 34 项。host、lint、aarch64、formal 通过。bios 组因 Linux N1 和 R3 对照失败退出 1，允许回环后两项分开复跑通过。未替代整组结果，九轨及交接状态不变。

2027-01-01 [工作包 1 正确性整改与验证](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#工作包-1-正确性整改与验证)双核两轮各确认一次唤醒时间戳覆盖，网络回执改为一次消费，失效中 DMA 域拒绝新授权。同地址只读重绑、管理器新增四个退出点、2/4 核撤销接管及 P6 压力分项通过。历史暂停差额、真实在途跨域写和任意断点恢复未关闭，保留空槽错误语义差异，九轨勾选不变。

2027-01-01 [阶段 7 与 7.1 退出审计](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#阶段-7-与-71-退出审计)暂缓交接。历史对照五项问题仍在，当前工作树与历史候选另有七项不符。宿主与静态检查通过，未新增整套运行或独立签署。

2027-01-01 [双核注册超时根因与有界重发](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#双核注册超时根因与有界重发)更正并关闭 2026-12-31 登记的双核 `entry.rs:329` panic 的根因：留存日志的 `S6PANIC` 原文一致为 `Err(-110)`，归属是 `register_owner` 内部（`connect_v2` 已成功），机理为 `register_proxy`/`open_slot_v2` 的 2 秒墙钟死限在宿主过载下随 guest tick 虚假到期。修复在两处加入有界重发（各 ≤2 次，复用 retire-and-retry 先例），宿主夹具新增三条机理回归（15 项通过），lint、双工作区、`check_workspaces` 通过，修复后双核隔离套件在稳态负载下多轮退出 0。数据路径与 UNKNOWN 语义不变，九轨与联合裁决不变。

2027-01-01 [7.1-C 单镜像联合试跑](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#71-c-单镜像联合试跑)在 `abi-joint` 下完成对照、配额与通道撤销检查，清理账本归零后超时。恢复和旧回复验证仍开放，未签署。

2027-01-01 [7.1-C 同配置五步联合验证](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#同配置五步联合验证通过)在 `abi-joint` 诊断镜像一次启动内连续通过对照、配额、撤销、清理、恢复五步与旧回复隔离（`test-abi-joint` 两轮退出 0，轨迹检查 33 项；已加入 ci.py linux 组）。修复旧回复捕获被替换 Store 跳步完成消息覆盖的问题；该配置改由管理器直接回显客户端 stdout（tty 转发在该配置丢字节并停摆，机制未定位，登记为独立缺口）。abi-joint 非已签署阶段 7 配置，九轨仍 0/9，未签署。

2027-01-01 [双 ABI 堆分配与代理注册复验](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#双-abi-堆分配与代理注册复验)修正下方两条故障登记。精简镜像增加帧归属记录，Store 在会话就绪前建好文件视图，C 客户端确认已裁定请求。单核五窗口及替换后两次 Linux 读取、双核 quota/fault/revoke 分别通过两轮。两种配置仍分开运行，未完成同配置五步、七项风险关闭或独立签署。

2026-12-31 [提交窗口死亡隔离（crash 模式）](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#提交窗口死亡隔离crash-模式)把五步步骤 4 的有界版本编入双 ABI 隔离镜像：默认 C 客户端（stage5-async 崩溃点探针）在 Store 的五个冻结提交窗口各武装崩溃并等待替换，窗口裁定由 C 客户端 `S9ASYNC` 见证（五窗口 + `S9ASYNCDONE|fail=0` + `S7ISOC` 全部通过），Linux 侧随后应在替换后的 Store 上完成读取；`stage7_1_compat_replay` 步骤 4 登记该配置，status 保持 `split_image_partial`，联合判定仍为 `unverified_combination_gap`。配套资源修复：mode 4 的任务表 Dead 槽按 DG-5-4e 复用（仅 `free_id` 耗尽时）与 `MAX_VSPACE_ENTRIES` 2048→2560（五次 Store 替换的真实增长，按先例登记）。`test-abi-crash` 未完整通过：store-restart 构建的 Linux guest 在 exec 装载后发生用户态空指针读并因无 Ready successor fail-stop（同构建 mode 1/3 同点复现，全新 id 亦然；该构建的 Linux guest 路径此前从未被任何测试覆盖），根因未定位，命令未加入 CI，不勾选任何轨道。

2026-12-31 [派生授权撤销隔离（revoke 模式）](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#派生授权撤销隔离revoke-模式)把五步步骤 3 的有界版本编入双 ABI 隔离镜像：原生侧持有八 OFD 派生授权期间 Linux 完成两次读取，PROXY_CLOSE 失效确认后旧槽提交被 Store 以 EACCES 拒绝、余额回填、新 owner 重授权可读，单核三模式各两轮逐字节通过；`stage7_1_compat_replay` 步骤 3 登记该配置，联合判定仍为 `unverified_combination_gap`。撤销由持有者自愿发起且在另一域报告之后，入队后第三方撤销、在途裁定与延迟硬件确认仍开放。双核套件被预存偶发的 Linux 代理 `connect_v2` panic（`entry.rs:329`，退出 35）阻断，干净基线 `ebbc90b` 同点复现 3/3，根因未定位，不改变九轨勾选。

2026-12-31 [注销后的整批接管与配额复测](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#注销后的整批接管与配额复测)补充管理器注销后由接管任务释放全部五段，以及双 ABI 压力解除后重新占满八个 OFD 的证据。修复 Gate 唤醒遗漏入队后，双核隔离对照和启用驱动撤销特性的组合均通过配额与故障复测。仍缺同配置撤销、提交后服务死亡和旧回复隔离的连续验证。

2026-12-31 [管理器死亡与结算移交](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#管理器死亡与结算移交)在独立测试配置验证激活前权限保管和首段释放后的接管。普通配置、其他中断点和同配置五步仍开放。[九轨技术复核](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#九轨技术复核与签署意见)结论为暂不通过，不计作独立签署。

2026-12-31 [R3 与 R4 撤销确认及逐槽结算](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#撤销确认与逐槽结算)将撤销确认纳入管理器的结算前置检查，区分未收到和已释放的能力。记录仍在管理器内存中，死亡移交与五步联合场景仍待验证。

2026-12-31 [R4 结算能力顺序校验](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#r4-结算能力顺序校验)覆盖同槽同代替换与释放后重复调用。管理器死亡后的权责移交、同配置五步和独立复核仍开放，九轨与 R1–R7 状态不变。

2026-12-30 [7.1-A QEMU 入口复核](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#71-a-qemu-入口复核)补齐双架构路径与摘要校验。历史 AArch64 入口差异在两处检出，本机缺少原启动脚本，交接保持开放。

2026-12-30 [7.1-D G6 归档自动复算](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#71-d-g6-归档自动复算)已接入完整交接检查。历史候选 `41e454a` 的 50 轮、80 个文件复核通过，当前工作树与候选不一致且原基线问题仍在，完整检查退出 1。G6 未冻结。

2026-12-29 [R2、R3、R4 联合复测与十组 CI](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#71-r2r3r4-联合复测)：候选 `41e454a` 新增逐槽实际扣费核对、CCMD/IOTLB 写后读前中断和结算身份校验。60 轮曲线、8 轮 P6、10 轮驱动接管、十组 CI、smoke、本机 G6 及证据包验证通过。A 四核耗时中位数比单核高 31.24%。完整交接检查因历史脏基线和三项差异退出 1，原始日志保留。独立复核、正式性能基线、管理器死亡后结算和同配置联合场景等仍开放，九轨与 R1–R7 未关闭。

2026-12-29 [参考镜像复建与 R2 四组曲线](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#7-b-与-71-r2-跨核唤醒计时)：8f38779 两次参考镜像字节相同，原始计时日志保留差异。首次 D 四核两轮发现唤醒计时回绕，3646b72 修复后 A/B/C/D 各 15 轮通过并重算。A 四核 cycles 中位数比单核高 9.70%，预算、逐任务扣费及独立复核仍开放。历史脏基线不能交接。九轨及 R1–R7 状态不变。

2026-12-29 [P6 联合复验与交接检查](../superpowers/reports/2026-12-29-stage7-1-joint-validation.md)保留早期失败及超时。候选 `0d45722` 上标准与受控 P6 各四轮、独立 W7 两轮、干净 CI 十组与独立 smoke 通过，默认 BIOS 36 程序 72 轮通过。G6 单核本地 25 次双轮采样完成，未冻结门槛。清单工具修复后，历史对照仍有形式化计划、ARM 启动入口和 Linux 参考文件三项差异。附加 TLB 确认不证明生产同步等待期间的并发进展。7.1-C 同配置五步、七项风险关闭与独立复核仍缺，停止交接。

2026-12-27 7.1 已开展宿主与静态切片：7.1-A [固定输入清单](../superpowers/reports/2026-12-27-stage7-1-baseline-input-manifest.md)与[失败诊断](../superpowers/reports/2026-12-27-stage7-1-failure-diagnostics.md)、R1 [P0/P1/P2](../superpowers/reports/2026-12-27-stage7-1-r1-p0-capacity-inventory.md)/[P4 与 P3 掩码](../superpowers/reports/2026-12-27-stage7-1-r1-p4-domain-billing-and-p3-mask-patch.md)、R2 [多核竞争](../superpowers/reports/2026-12-27-stage7-1-r2-smp-contention-review.md)/[H1/H2 与回归修正](../superpowers/reports/2026-12-27-stage7-1-r2-h1-h2-remediation.md)、R3 [跨层撤销宿主夹具](../superpowers/reports/2026-12-27-stage7-1-r3-cross-layer-revocation-and-reclaim.md)、R4 [Ready/ServiceReady 与默认客户端](../superpowers/reports/2026-12-27-stage7-1-r4-service-recovery.md)、R5 [COSIR 映射与证明](../superpowers/reports/2026-12-27-stage7-r5-cosir-semantics.md)、R6 [IPC 性能分解](../superpowers/reports/2026-12-27-stage7-1-r6-ipc-perf-decomposition.md)、R7 [边界审计](../superpowers/reports/2026-12-27-stage7-1-r7-personality-boundary.md)与[原生线程分叉迁移](../superpowers/specs/2026-12-27-stage7-1-r7-native-thread-fork.md)、[B/C 联合判据](../superpowers/reports/2026-12-27-stage7-1-bc-state-auth-and-compat-joint.md)、[7.1-D 交接材料准备](../superpowers/reports/2026-12-27-stage7-1-handoff-package.md)及 [boot-disk 栈溢出回归修复](../superpowers/reports/2026-12-27-stage7-1-boot-disk-beta-stack-overflow.md)。

2026-12-27 7.1-R R1 P5 已接入[归档语义审阅与 Lean 参考模型](../superpowers/reports/2026-12-27-stage7-1-r1-p5-lean-review.md)及 25 条定理的公理检查。模型未证明 Rust 实现细化或跨核并发。[主树复验](../superpowers/reports/2026-12-27-stage7-1-r1-master-validation.md)中 R8 剩余八组通过五组，bios、linux、domains 失败，默认套件 W7、W7b 单项复现失败。P6 未复验，R1 保持开放。

2026-12-28 7.1-R R1 主树 QEMU 回归定位与修复：[PagedPool 栈占用与恢复镜像管理器栈溢出](../superpowers/reports/2026-12-28-stage7-1-r1-p3-stack-remediation.md)。P3 按值转交 `SegmentObject` 造成系统调用栈/内核栈溢出（W7/W7b、`test-linux` 首用例三重故障）；改分页池直接存储并新增按引用写入/投影，`set_segment_at` 5,064→1,352 B、`reclaim_orphaned_segments_with` 3,912→1,448 B 等。恢复特性组合下管理器 8 页用户栈溢出进入 `Faulted` 致 `test-manager-recovery`/`test-supervisor-store-restart` 挂起；管理器栈升至 16 页后通过。宿主双工作区、`cargo xtask lint`、`test-smp-stress`、W7/W7b、`test-linux`（11 用例×2 轮）、`test-manager-recovery`、`test-supervisor-store-restart`、`test-supervisor-release` 与默认全量 BIOS 套件（36 程序/72 轮）均通过；`create_segment_object`（11,192 B）等大帧未消除、峰值余量未测，R8 其余分组待复跑，P6 未复验，R1 保持开放。

2026-12-27 最终候选 `b55ad02`（文档 `c35d8e8`）已验证：根/x86_64 workspace、`check_workspaces`、`cargo xtask lint`、tcb；默认 BIOS 全套 36/72、test-rust R1/R2、test-echo E6、Linux `test-linux`/`proxy`/`dyn`、IOMMU/virtio-net/revoke/dyn/async、boot-disk 两轮、SMP stress/runtime/shootdown、2-4 核驱动恢复/接管与撤销、I1 gate 两轮。已修复本轮回归：R2 H1 锁内确认互斥 `0b0fc42`、基线起 block BETA 栈溢出 `c227635`、R6 `send_call` 锁合并 `822b675`。仍开放/未跑：R1 P5 语义裁决与 P3 扩张、R2 A/B/C/D 曲线与门槛、R3 硬件级分别延迟 CCMD/IOTLB 夹具、R4 Linux 动态跨故障夹具、R5/G8 组织级独立复核、R6 扩展用例与数值门槛、7.1-C 同镜像五步组合缺口、7.1-D R8 十组 CI/证据包/Cargo 材料/G6 采集；均未勾选任何阶段或九轨。

|候选工作|对应阶段|交接时需核对|
|---|---|---|
|7.1-A 固定输入与失败诊断|1–7|同一提交的配置矩阵、启动进度、整套与单项结果差异|
|7.1-R [七项架构风险整改](../superpowers/plans/2026-12-21-stage7-1-consolidation.md)|0–7|[资源生命周期](../superpowers/plans/2026-12-25-kernel-resource-management.md)、多核竞争、跨层撤销、服务恢复、COSIR 一致性、IPC 性能、人格边界。B–D 在同一候选提交上逐项复核，七项全部关闭后交接|
|7.1-B 状态与授权复核|1–4|初始授权、帧归属、旧引用、死挂载、定时通知、审计和原生自举|
|7.1-C 兼容性与组合验证|5–7|冻结 profile、双人格、多核、额度耗尽、撤销与服务恢复|
|7.1-D 复建与交接|1–7|干净环境重跑、分层证据、磁盘样本和剩余限制|

### 合并后的完成目标

下列目标合并自[白皮书](prima-os.md)「阶段 7.1 — 联合回归与交付基线（提案）」、[7.1 联合回归计划](../superpowers/plans/2026-12-21-stage7-1-consolidation.md)、[综合路线图](../superpowers/plans/2026-12-21-post-stage7-roadmap.md)、[任务拆分与联合验收](../superpowers/plans/2026-12-25-roadmap-execution.md)、[内核资源管理](../superpowers/plans/2026-12-25-kernel-resource-management.md)与[交付与维护](../superpowers/plans/2026-12-25-delivery-platform.md)。本节是 7.1 完成目标的唯一汇总口径，各文档的细化判据、验收输入与停止条件仍在其原范围适用。

**编号与口径**：本节的 R1–R7 专指 7.1 计划的七项架构风险，与[九轨缺口审查](../superpowers/reports/2026-12-26-stage7-gap-review.md)中 R1–R9 的整改编号同名不同义，引用时须标明归属。2026-12-27 已登记的 R3–R9 整改与契约对齐报告属于阶段 7 原轨缺口闭环（九轨仍 0/9），不构成 7.1-R 的执行证据；7.1-R 须以 7.1-A 固定的阶段 7 退出版本作对照后才启动。

|维度|完成目标|
|---|---|
|对照与基线|阶段 7 九轨正式退出后保留退出版本作对照；7.1-A 固定提交与工作树差异、工具链、feature、镜像与输入哈希、CPU 数、QEMU 参数、磁盘初态、参考端与超时，保留失败轮次，不用延长超时、只选成功轮次或开启诊断后的结果替换原结果|
|七项风险整改|7.1-R 逐项复核关闭 R1–R7：资源生命周期、多核全局状态与竞争、跨层撤销与回收、用户态服务透明恢复、COSIR 与实际内核语义偏离、微内核 IPC 性能、POSIX/Linux 语义侵入内核；其中 R1 按[内核资源管理计划](../superpowers/plans/2026-12-25-kernel-resource-management.md)完成 P0 评审、实施采纳的 P1–P5 并执行 P6 联合复核，仅调大常量不关闭|
|同一候选重建与联合验证|B–D 在同一改造后候选提交上重建各适用配置，复核阶段 1–6 冻结行为与 Rattle 证明账本条目；以 7.1-C 五步联合场景为主，并按[场景甲（配额耗尽与授权隔离）、场景乙（写入提交与旧回复）](../superpowers/plans/2026-12-25-roadmap-execution.md#联合场景与失败判据)补齐注入点与拒绝判据，关键拒绝、回收和恢复均有负例；若只能分镜像完成，保留组合缺口并标为未验证|
|版本与交付|对应候选版本 0.1「开发者预览」，最小复验为从锁定输入重建镜像并重放联合回归；交接时向阶段 8 交付可复建镜像与重建清单、初始授权清单、磁盘与参考样本、失败复现步骤与诊断记录、回归命令和已知限制，供阶段 8 起演练发布|
|交接门与范围边界|七项全部复核关闭后才交接；不扩大 ABI、应用白名单、硬件支持或恢复保证；阶段 7 九轨必交付与 G6–G8 仍归原轨在 7.1 之前完成，7.1 在同一改造后候选上复验受影响证据，架构借鉴与独立提案不新增 7.1 退出门槛；R3、R4 的关闭须先落实[三处验收含义裁定](../superpowers/reports/2026-12-27-stage7-contract-alignment.md)（Ready 仅证明探针结束、DMA 双失效分别确认、管理器死亡后的中断结算责任）；必测项缺失、仅拆分结果、候选仍超时或仍有未解释的越权、数据损坏与提前复用时停止交接，历史偶发失败未复现不得宣称已修复|

## 阶段 7.1 之后的候选工作

[综合路线图](../superpowers/plans/2026-12-21-post-stage7-roadmap.md)汇总原计划、交接条件、候选验收场景和停止条件。以下各阶段均未正式启动，已有原型按原报告范围保留。范围裁决后再登记正式退出复选框。

|拟议阶段|候选交付|需先明确|
|---|---|---|
|8|安装、登录与救援|目标盘保护、身份授权、预置服务与恢复样本|
|9|应用交付与持续运行|SDK、升级回退、联网对端与长期运行指标|
|10|共享桌面与日常使用|显示输入、原生与 Linux 客户端、跨域交互与故障恢复|

[Btrfs 可选后端](../superpowers/plans/2026-12-21-post-stage7-roadmap.md)拟在 7.1 交接后启动，允许用户态 C 实现。阶段 8 先只读再争取单设备可写，阶段 9 验证快照回滚。该扩展尚未启动，不增加阶段退出条件，RedoxFS 仍为默认后端。

系统内开发、Windows、实机与 Zircon 兼容性按各自输入独立评估。单项结果按原范围登记，组合主张需要同一配置下的联合验证。

## 阶段晋级规则

1. 阶段状态由该阶段的退出条件决定，不由提交数量、代码行数或主观完成度决定；
2. 前一阶段未满足退出条件时，后一阶段可以做探索原型，但不能成为“当前已完成阶段”；
3. 失败测试、反例和实现偏差应写入对应报告；仍影响当前阶段的事项进入上方问题表；
4. 关闭阶段时，在签署报告中记录完整命令、工件版本和结果，并从证据索引链接该报告；
5. 架构或语义变化必须先更新权威文档，再重新评估受影响的已关闭检查项。
