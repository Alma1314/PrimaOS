---
id: specifications-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-04
---

# Specs 索引

2026-12-04：[DG-5-4b-3a 受管服务组（G1）](2026-12-04-dg5-service-group.md)；
作者选定 G1：管理器把受管服务 Task 放入不可变成员的组，监督者持 Destroy 派生副本，
重启前原子销毁整组；冻结组 id 不复用、销毁预检/审计/失败原子性与管理器死亡后仍可
销毁的规则。未实现组表/syscall/管理器或监督者接线。

2026-12-04：[DG-5-4b/4c 外部监督、管理器重启与持久段再移交](2026-12-04-dg5-supervisor-restart.md)；
选定监督者的启动来源与最小能力、Store 段归监督者所有并派生移交、重启前的受管组件
终止（G1 组所有权推荐/G2 逐个枚举未决）、重启顺序与客户端水位续发；不实现监督
任务或内核接线，不勾选 7-G。

2026-12-04：[DG-5-2d-2a Store WAL 段访问与布局](2026-12-04-dg5-wal-segment-access.md)；
冻结 Store 26 页段的 WAL 区域（offset 24576、81920 B）与“审计过的 unsafe 切片”
方案（备选字节 trait/服务堆未选），列安全不变量与 QEMU/host 证据边界。未实现接线。

2026-12-04：[DRV-0 设备测试平台与协议输入冻结](2026-12-04-drv0-platform.md)；
固定 QEMU 8.2.2、`pc-i440fx-8.2`/qemu64/128M/SeaBIOS、`-smp 1` 默认、IDE 启动盘、
virtio-blk/net/rng 的插槽/队列/IRQ 模式与测试数据盘；IOMMU 的 q35 候选需单独启动
验证。无驱动实现，不改默认镜像。

2026-12-04：[DG-7-0 设备公共契约](2026-12-04-dg7-device-contract.md)；
冻结设备实例 epoch、单一所有者、PCI/BAR 与 MMIO 授权、IRQ 通知、DMA/IOMMU
归属、队列所有权与内存顺序、背压、重置与“停止设备→DMA 静默→解除映射/释放”
回收义务；清单 DG-7-1…6。平台输入待 DRV-0，未实现驱动，不签署 7-F。

2026-12-04：[DG-6-0 进程、线程与装载事务契约](2026-12-04-dg6-process-transactions.md)；
冻结真实参考 profile 门、装载“准备/提交/发布”事务、TLS/TEB、最后线程/进程退出、
句柄继承/伪句柄、APC 递送点与共享 root 唯一修改者；列出 DG-6-1…7 切片。
不实现装载器/线程/APC/`swapgs`，不改 WIN-M0–M10 门禁，不勾选 7-A/7-B/7-C。

2026-12-04：[DG-5-0 用户态组件恢复的请求身份、故障窗口与协议框架](2026-12-04-dg5-recovery-protocol.md)；
冻结 `ClientRequestId=(client_cookie, client_seq)`、组件实例 epoch、故障窗口与
`Unknown` 出口、去重/结果查询；作者已选定 WAL+结果缓存与最小外部监督任务，
DG-5-1 冻结段/记录布局、损坏处理与重启算法。不实现恢复，不勾选 7-G。

2026-12-03：[DG-4-0 文件对象身份、实例寿命、打开引用与最小后端接口](2026-12-03-dg4-file-objects.md)；
以 `FileObjectId =(instance_epoch, backend_object_id)` 冻结对象身份与实例失效规则，
分离 OFD 与节点引用，列出最小后端操作与错误语义；块单位、数据→提交头顺序、
flush/FUA、`fsync`、提交失败实例状态与断电一致性列为 FS-R3/DRV-4 待冻结。
R1 身份/OFD 分离已落地（host + QEMU）；后端 trait、RedoxFS 接线与持久化未实现，
不勾选 7-F。

2026-12-04 后继：[DG-3 配额维度与审计可用性](2026-12-03-dg3-quota-audit.md)；
补每客户端会话/OFD（owner 局部句柄、全局 9、每 owner 8）、每域页表帧与独立
审计预算，并保留主分支的内核能力空间 OFD 聚合（每空间 8）；区分局部拒绝与
真正全局 fail-stop；固定 CPU/设备后继的单位、归属与完成点依赖，未实现相应
时间/设备计量。[实现与限制](../reports/2026-12-04-dg3-remaining-quotas.md)
与[合并说明](../reports/2026-12-04-codex-dg3-merge.md)不替代 7-A/7-C 签署。

2026-12-03：[DG-2 完整撤销——撤销域、完成点与重启重新授权](2026-12-03-dg2-complete-revocation.md)；
冻结能力/别名、Namespace、IPC 排队/已交付、Gate 请求、会话/OFD、bulk 批与
CPU/TLB 映射各自的完成点，规定已提交结算与“重启后旧 cookie/句柄不复活”；
DMA 与并发撤销、死会话机证登记未决。不新增用户可调撤销，不勾选 7-D。

2026-12-03：[DG-1 统一单调物理时间域与期限约定](2026-12-03-dg1-time-domain.md)；
审计 TLB、停核、idle 三处等待缺少统一物理期限；规定等待为“确认完成或物理截止或迭代
backstop”，未确认不得回收帧/根。已实现 `time.rs` 时间基座与 TLB 物理截止（探针
`ack_deadline=1`），停核同口径接入；真实 TSC 回退/频率差/每核偏移、tick↔ns 统一与
停核镜像校准仍未决。不替代 COSIR 抽象 now，不宣称硬实时。

2026-12-03：[DG-0 资源生命周期总表与一条文件请求的责任链](2026-12-03-dg0-resource-lifecycle.md)；
用 Linux `read` 纵向贯穿授权→配额→队列→执行→回复→关闭/撤销/故障，并横向列出
能力/Namespace、Task/root/页帧、会话/OFD、共享缓冲、设备/DMA、请求、审计的所有者、
身份与代次、共享计费、准入、发布/撤销/回收与失败；提炼“`(槽位,generation)` 身份”、
“预留→发布→提交/回滚”、“归属快照”、“现算计费”、“完成点分离”与“文件权威在服务”六项共性。
登记锁序 ABBA（COW↔State）、OFD/共享计费/审计预算/DMA/统一时间域等偏差；设计梳理，
不改变行为、不勾选阶段。

2026-12-03：[按能力空间的 Segment 物理帧配额](2026-12-03-stab4-segment-frames.md)；
冻结 DG-3 内存维度共享物理帧片：归属取创建时快照的 `owner_space`，上限 1536 帧/域
（须高于 W7 exec 探针同域 1420 页的冻结压力用法），内核创建段豁免；准入在取帧前，
计数由段表现算，销毁后立即下降。与映射页口径互补（物理帧只计一次，地址空间页按根计）。
不覆盖跨域转移、页表帧、审计/队列/磁盘-I-O-网络，不签署 7-C。

2026-12-03：[按能力空间的 IPC 队列配额](2026-12-03-stab4-ipc-queue-quota.md)；
冻结 DG-3 队列维度首片的单位/归属/准入/对账：以一条排队消息占用一个全局队列槽位为单位，
归属取发送方能力空间并在入队时快照，上限 16（SPEC-106 记载 init 连续发 12 条端点移交
消息，8 槽曾因此丢尾，故下限高于 12），全局 32 槽不变；域耗尽只拒绝该域，消息被接收
后本域恢复准入，计数现算。不覆盖审计域预算、接收方收件箱深度、磁盘-I-O-网络，
不签署 7-C。

2026-12-03：[按能力空间的映射页准入](2026-12-03-stab4-mapped-pages.md)；
冻结 DG-3 内存维度首片：按 `TaskVspace` 条目计每域映射页，上限 1536；
fork/COW 复制按子根重复计入；准入在改叶/分配前检查。不覆盖物理帧归属、
页表帧、队列/审计、磁盘-I-O-网络，不签署 7-C。

2026-12-03：[按能力空间的 Task 与 Capability 准入](2026-12-03-stab4-space-quota.md)；
冻结 DG-3 首片的单位/归属/准入/对账：域为 `Process.cap_space`，Task 上限 8、
Capability 上限 64，计数现算；耗尽只影响该域，释放后恢复。不覆盖页帧/队列/
审计/磁盘-I-O-网络，不签署 7-C。

2026-12-03：[容器内退休 Capability 身份的统一映照](2026-12-03-stab3-retired-container-token.md)；
冻结 `ISSUE-REVOKE-CONTAINER-001` 的实现口径：撤销只删活动位置/记录并释放槽位，
消息/Namespace 保留退休句柄并按不可变历史识别；释放预检、槽位复用不复活授权。
不新增用户可调撤销，不签署 7-D。

2026-12-02：[Impossible OS 工程实践借鉴提案](2026-12-02-impossible-os-engineering-adoption.md)；
建议沿既有 STAB、CLI/LIN、WIN、7-0 与 COSMIC 切片推进稳定性回归、应用输入、失败诊断和环境矩阵。
保留用户态边界、Windows 参考门与原验收基线；本次不新增运行证据或改变阶段/profile。

2026-12-01：[RedoxFS 替换 PVFS 与长期 Btrfs 路线](2026-12-01-redoxfs-migration.md)；
作者选定近期迁向 RedoxFS、长期考虑 Btrfs。按上游/宿主前置、接口与权限映照、Prima RAM
接线、磁盘提交与默认切换分片；默认后端和持久化声明须等待相应机器验收，G2 等门未整体关闭。

2026-12-01：[原生 Windows LibOS 扩展路线](2026-12-01-native-windows-libos-expansion.md)；
作者选择原生兼容 DLL、`prima-windows` 与授权共同服务，沿用 M0–M10，并建议后继网络、GUI、
组件环境、图形与生态切片。具体设计仍为提案，不解除 M0/M4 门禁或增加阶段 7 必交付项。

2026-12-01：[原生 Linux LibOS 扩展路线](2026-12-01-native-linux-libos-expansion.md)；
作者已选择扩展 `prima-linux`，沿用 Gate 与授权共同服务。具体技术设计仍为提案：
从原样动态 ELF、命令行闭环推进到开发工具、网络服务、共享桌面及发行版范围；
LIN-N0 先冻结首片制品与缺口，不扩大阶段 7 白名单或现有 profile。

2026-12-01：[COSMIC 共享桌面与跨 LibOS 图形接入提案](2026-12-01-cosmic-shared-desktop-proposal.md)；
建议以共同 COSMIC/Wayland 会话接入原生、Linux 及后继 Windows 应用，逐域授权并隔离语义状态。
包含移植路线、缓冲/输入/数据交换、故障边界与验收门；§3.1–3.4 补充 FlowOS 的统一启动、应用目录、运行环境集成及分层资源测量参考。
尚未批准或实现，不改变阶段 7，阶段 8/9 仅为建议。

2026-11-27：[失效候选提案清理](../reports/2026-11-27-proposal-cleanup.md)；旧 DOC-002 RuxOS 基座库规格及走查已退役，原路径/身份/版本/哈希由生命周期台账保留；当前依据改查阶段 5 正式裁决与 profile，融合内核等当前工作设计保留。

2026-11-27：[异构 ISA 融合内核方案](2026-11-24-heterogeneous-isa-hybrid-execution-design.md)；定义统一镜像三种配置、通用机制/ISA/平台分层、FCSA/CHI C2C/UCIe/封装准入及共享对象、同步、调度与回收；项目对照集中说明借鉴边界。按共享基座→对象融合→执行融合→集成验收实施；工作设计，尚无融合运行/证明证据。

2026-11-27：[Windows阻断处置](2026-11-27-windows-blocker-decisions.md)；M0保持开放并设M4硬门（参考Windows仍为外部依赖），D3b采用内核GS/`swapgs`分期并与P5解耦，D4共享root v1契约冻结；实现与参考差分未做。

2026-11-27：[S7-B.1 SMP状态所有权与按CPU分区设计](2026-11-27-stage7-smp-state-partition.md)；工作设计（未冻结），只覆盖D15的分类、分期与锁顺序，未启动AP、未声称SMP。

2026-11-10：[LibOS数据通路工作契约](2026-11-10-libos-data-path.md)；完整范围按依赖分片，未完成项和验证边界见正文。

2026-11-16：LibOS数据通路新增P2a代理会话与受限根视图契约；Linux数据面迁移与镜像/QEMU验收仍待P2b。

2026-11-17：LibOS数据通路契约新增P2b-0线协议、op矩阵、错误映射与fixture冻结文本；
P2b-1 已完成 Store 批量执行与 host 编解码测试，QEMU 证据待 P2b-5。

2026-11-26：[WIN-M0 有界基线](2026-11-26-windows-m0-baseline.md)：作者要求推进 Windows LibOS 后，只冻结 M1 的 PE32+/宿主/ABI 输入；参考 Windows、SDK、程序白名单与 WIN-D1–D7 仍待定，不构成 M0 通过。

2026-10-27 待最终范围评审：[静态persona与版本护栏](2026-10-26-static-program-contract-design.md)、[阶段5具体评审工件](2026-10-26-stage5-release-decisions.md)。D6用户已选择A。

用户已选择受控继承A（本轮有界技术验收通过）：[fork能力继承](2026-10-25-fork-authority-decision.md)。

本次后继工作契约：[Capability位置模型](2026-10-25-capability-location-model-design.md)、[Task栈/wait/差分边界](2026-10-25-process-boundary-followup-design.md)；[统一技术证据](../reports/2026-10-25-stage0-5-gap-followup.md)已取得，不代替范围冻结和阶段签署。

2026-10-25 工作增量：[启动/保护/退出/Rust 设计](2026-10-25-stage5-gap-closure-design.md)、[profile v2 提案](2026-10-25-stage5-profile-v2.md)。均不代替组织级评审。

本目录保存**设计/规格工件**：它们说明预期语义、接口与实现方案，不代表实现完成。当前实现状态以 [`Prima OS 实现阶段.md`](../../../Prima%20OS%20实现阶段.md) 和实现报告为准。

> 本索引按阶段/主题分组，文件日期用于历史定位。新增文档同步更新本页和相关主题路由，再运行 `python3 scripts/docs.py build` / `check`。统一入口见[文档中心](../../README.md)。

## OSTD / 跨项目代码复用

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-asterinas-once-publication-design.md](2026-10-24-asterinas-once-publication-design.md) | Asterinas 参考续篇：一次初始化与启动信息发布 |
| 2026-10-24 | [2026-10-24-asterinas-pod-buffer-design.md](2026-10-24-asterinas-pod-buffer-design.md) | Asterinas 参考续篇：POD 与恢复帧缓冲边界 |
| 2026-10-24 | [2026-10-24-asterinas-reuse-design.md](2026-10-24-asterinas-reuse-design.md) | Asterinas 复用与 OSTD 同步契约 |

## 跨阶段 / 文档体系

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-23 | [2026-10-23-documentation-system-design.md](2026-10-23-documentation-system-design.md) | 文档系统设计与维护契约 |

## 阶段 6–7（阶段6有界技术退出，阶段7启动）

2026-11-06阶段7首片：[共享镜像工件互斥契约](2026-11-06-stage7-artifact-exclusion.md)，仅限7-0宿主工具；
[启动报告](../reports/2026-11-06-stage7-start.md)记录实际验证，九轨退出不因启动勾选。
后继[CI分组与验收身份契约](2026-11-06-stage7-ci-evidence.md)及[实现报告](../reports/2026-11-06-stage7-ci-evidence.md)
覆盖九组接线、输入准备和本地证据；不声称远端CI已通过。
2026-11-07[远端整改](../reports/2026-11-07-stage7-ci-remediation.md)补充bootloader嵌套输入准备契约，
并在[范围裁决§7.2](2026-10-31-stage7-scope-decisions.md#72-先基线后门槛)登记作者确认的五类基准名称；
具体采样方法、基线与数值门槛仍待冻结。
同日后继：[逐步串口归档与Gate内核路径基线契约](2026-11-07-stage7-gate-baseline.md)，
复用G4的1000样本双轮，明确pre-iret边界；[实跑报告](../reports/2026-11-07-stage7-ci-green-gate-baseline.md)
区分1921757远端九组通过与新增归档器的本地证据，仍不关闭G6或7-0。
Cargo输入材料后继：[锁定依赖源码与NOTICE材料](2026-11-08-stage7-cargo-materials.md)，
原始注册表归档/锁校验、Git manifest绑定、递归文本候选及缺口、解析条件保留；
[实跑报告](../reports/2026-11-08-stage7-cargo-materials.md)明确根图超集与最终镜像组件的边界。

发布材料首片：[源码与验收证据包契约](2026-11-08-stage7-evidence-package.md)，
历史Git快照与九组清单内容绑定、原始归档哈希及真实许可文本；
[本次实跑与边界](../reports/2026-11-08-stage7-evidence-package.md)明确不包含镜像字节或完整二进制发布材料。

端到端LibOS测量后继：[L1真实服务/VFS/授权复制read](2026-11-08-stage7-libos-benchmark.md)，
64样本双轮、同ELF Linux参考；[本地验证与C1自身远端后继](../reports/2026-11-08-stage7-libos-benchmark.md)记录本机超时中断与实现提交自身干净远端证据。

COW测量后继：[C1用户写保护故障与复制](2026-11-07-stage7-cow-benchmark.md)，64个新页双轮；
[实现与验证](../reports/2026-11-07-stage7-cow-benchmark.md)说明观察器成本及抽象用户态协议边界。

IPC测量后继：[I1授权IPC用户往返](2026-11-07-stage7-ipc-benchmark.md)，64样本双轮、认证身份与逐消息审计；
[实现及N1远端核验](../reports/2026-11-07-stage7-ipc-benchmark.md)限定为单核无cap直投。

原生测量后继：[N1原生syscall用户往返](2026-11-07-stage7-native-syscall-benchmark.md)，
128样本双轮、SYS_TASK_ID int80、未绑定Gate；[本地基线与G5远端结果](../reports/2026-11-07-stage7-native-syscall-benchmark.md)。

用户端点后继：[G5用户态Gate调用往返测量](2026-11-07-stage7-gate-user-benchmark.md)，
128样本双轮，用户区间必须覆盖五个内核点，独立S7记录；[实际基线及回归](../reports/2026-11-07-stage7-gate-user-benchmark.md)
不构成其它四类、多核或数值门槛交付。

2026-11-06：[Gate请求根的审计承载历史](2026-11-06-gate-request-audit-history.md)：解除每次交付对1280项通用历史槽的重复占用，保留不可变溯源及原审计fail-stop；不扩大profile或启动阶段7。

2026-11-02：[受管COW进程、映像替换及原始审计读取](2026-11-02-stage6-gate-process.md)，87–89；用户态亲缘/wait与M3/M4矩阵，不代替运行证据。

2026-11-01继续：[Gate独立上下文](2026-11-01-stage6-gate-context.md)、
[Linux信号续体](2026-11-01-stage6-linux-signals.md)、[同Gate共享线程](2026-11-01-stage6-gate-threads.md)、
[Linux clone/futex](2026-11-01-stage6-linux-futex.md)。83–86与P1/P2实现契约，不代替运行或退出评审。

2026-11-01：[受管理的停车、装载与TLS](2026-11-01-stage6-managed-launch.md)，
79–82、Prepared初始停车、串行VM事务和boot manifest v3；实现契约，不代替运行验收或阶段签署。

2026-10-31 作者逐项确认：[阶段 7 综合交付范围裁决](2026-10-31-stage7-scope-decisions.md)——Linux + Prima 原生/POSIX、双路径动态链接、x86_64 2/4 vCPU、核心及I/O配额、完整撤销、限定端到端协议的透明恢复、用户态驱动/IOMMU/持久化；AArch64仅单核机制验证。范围已确认，技术规格和量化门槛待冻结；不启动阶段7，不新增运行或证明证据。

2026-10-31：[S6-M2 大映像帧容量与预算](2026-10-31-stage6-exec-frame-capacity.md)，私有exec≤640页、526页合成文件与失败回收验证；不代表冻结busybox或LibOS运行。

2026-10-31：[S6-M2 按需 ELF 输入与故障回滚](2026-10-31-stage6-streamed-elf-input.md)。范围限原生 exec 输入与有界 W7 见证；149 页上限和 Gate/LibOS 仍未完成。

2026-10-28 裁决：[阶段 6–7 前置裁决（D11–D16）](2026-10-28-stage6-7-release-decisions.md)——白名单冻结、`AT_RANDOM` 兼容字段、多 LibOS 升 7-A 并先做探索原型、SMP 前状态分区、阶段 7 拆九条子轨。裁决不启动阶段 6，也不签署任何阶段。

2026-10-29 阶段 6 启动后的第一份机制设计：[S6-M1 同步 syscall 门控递送](2026-10-29-stage6-m1-delivery-design.md)——能力化同步请求/答复、一次性答复、内核代理复制与零 Linux 语义的历史提案输入；当前实现与退出查阶段跟踪及统一验收，不把当时“未实现/候选号段”视为当前状态。

同日六项机制裁决：[S6-M1 递送机制 D17–D22](2026-10-29-stage6-m1-mechanism-decisions.md)——追加号段 73–78、答复只写 `rax`、内核代理复制、`fork`/`exec` 留 S6-M4、模型采 `BlockedWait`+请求对象、队列满时阻塞。**仍不勾选 S6-D2**。 后继[六项决定复审](../reports/2026-10-29-stage6-m1-decision-review.md)保留路线，要求修订 R1–R6；提案未冻结，不能据原裁决推断有界等待或已可接线。

## 阶段 5

本轮进程后继：[fork 续执行、COW 提交与等待写回](2026-10-24-fork-continuation-design.md)。

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-musl-port-boundary-design.md](2026-10-24-musl-port-boundary-design.md) | musl 静态移植：调用边界、fd 控制与可重放构建 |
| 2026-10-23 | [2026-10-23-vfs-libos-foundation-design.md](2026-10-23-vfs-libos-foundation-design.md) | VFS 打开对象与 LibOS 适配边界 |
| 2026-10-22 | [2026-10-22-stage5-m11-file-mutation-design.md](2026-10-22-stage5-m11-file-mutation-design.md) | 阶段 5 / M11：文件树变更（设计） |
| 2026-10-22 | [2026-10-22-stage5-m12-c-startup-exit-design.md](2026-10-22-stage5-m12-c-startup-exit-design.md) | 阶段 5 / M12：C 启动、退出与 fd 清理（设计） |
| 2026-10-22 | [2026-10-22-stage5-m13a-vfs-links-design.md](2026-10-22-stage5-m13a-vfs-links-design.md) | 阶段 5 / M13a：符号链接、rename 与 fchdir（设计） |
| 2026-10-22 | [2026-10-22-stage5-m13b-permissions-stdio-design.md](2026-10-22-stage5-m13b-permissions-stdio-design.md) | 阶段 5 / M13b：权限位、umask 与 stdio 文件 API（设计） |
| 2026-10-23 | [2026-10-23-stage5-m19-loopback-udp-design.md](2026-10-23-stage5-m19-loopback-udp-design.md) | 阶段 5 / M19：用户态 loopback IPv4/UDP 子集（设计） |
| 2026-10-23 | [2026-10-23-stage5-m14-tty-input-design.md](2026-10-23-stage5-m14-tty-input-design.md) | 阶段 5 / M14：tty 输入与最小 console（设计） |
| 2026-10-23 | [2026-10-23-stage5-m15-process-thread-wait-design.md](2026-10-23-stage5-m15-process-thread-wait-design.md) | 阶段 5 / M15：Process/Thread/ShareGroup 与 WaitObject（D3 提案） |
| 2026-10-23 | [2026-10-23-stage5-m17-fork-exec-design.md](2026-10-23-stage5-m17-fork-exec-design.md) | 阶段 5 / M17：fork/execve/wait4（D3 提案） |
| 2026-10-23 | [2026-10-23-stage5-m17c2-exec-syscall.md](2026-10-23-stage5-m17c2-exec-syscall.md) | 阶段 5 / M17c-2：execve syscall 契约 |
| 2026-10-21 | [2026-10-21-stage5-m10-anon-memory-design.md](2026-10-21-stage5-m10-anon-memory-design.md) | 阶段 5 / M10：匿名内存与保护（设计） |
| 2026-10-20 | [2026-10-20-stage5-user-vfs-design.md](2026-10-20-stage5-user-vfs-design.md) | 阶段 5 / M8：用户态 VFS/rootfs、通用 fd 与多级路径（设计） |
| 2026-10-20 | [2026-10-20-stage5-profile-v1.md](2026-10-20-stage5-profile-v1.md) | 阶段 5 POSIX profile v1（delta，提案） |
| 2026-10-18 | [2026-10-18-stage5-profile-v0.md](2026-10-18-stage5-profile-v0.md) | 阶段 5 POSIX profile v0（冻结） |

## 阶段 4

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-native-runtime-service-design.md](2026-10-24-native-runtime-service-design.md) | 原生运行时与服务：握手和分片事务边界 |
| 2026-10-13 | [2026-10-13-stage4-string-service-names-design.md](2026-10-13-stage4-string-service-names-design.md) | SPEC-101 设计：字符串服务名与端点名的运行期指派（闭合 SPEC-095 §5.1） |
| 2026-10-13 | [2026-10-13-stage4-ring3-service-manager-design.md](2026-10-13-stage4-ring3-service-manager-design.md) | SPEC-102 设计：把服务管理器迁到 ring3 Rust（服务机制收敛） |
| 2026-10-12 | [2026-10-12-stage4-runtime-service-registry-design.md](2026-10-12-stage4-runtime-service-registry-design.md) | SPEC-095 设计：运行期服务注册表（闭合 SPEC-093 §5.2） |
| 2026-10-12 | [2026-10-12-stage4-alpha-independent-stack-design.md](2026-10-12-stage4-alpha-independent-stack-design.md) | SPEC-094 设计：`ALPHA` 端点独立栈段（闭合 SPEC-093 §5.1） |
| 2026-10-11 | [2026-10-11-stage4-vspace-arena-design.md](2026-10-11-stage4-vspace-arena-design.md) | SPEC-091 设计：逻辑 vspace 存储移出 `BootstrapState`（arena 化） |
| 2026-10-11 | [2026-10-11-stage4-service-manager-design.md](2026-10-11-stage4-service-manager-design.md) | SPEC-090 设计：服务管理器（init 按名解析并路由） |
| 2026-10-11 | [2026-10-11-stage4-multi-endpoint-service-design.md](2026-10-11-stage4-multi-endpoint-service-design.md) | SPEC-092 设计：独立第二服务端点（init 按名路由到不同任务） |
| 2026-10-11 | [2026-10-11-stage4-independent-service-images-design.md](2026-10-11-stage4-independent-service-images-design.md) | SPEC-093 设计：独立第二服务端点（独立二进制映像 + 独立物理栈段） |
| 2026-10-10 | [2026-10-10-stage4-service-negotiation-design.md](2026-10-10-stage4-service-negotiation-design.md) | SPEC-088 设计：服务端解析与协商（阶段 4 S4-D2 前置） |
| 2026-10-10 | [2026-10-10-stage4-ring3-runtime-hello-design.md](2026-10-10-stage4-ring3-runtime-hello-design.md) | SPEC-085 设计：阶段 4 独立 ring3 原生客户端与 IPC Hello 握手 |
| 2026-10-10 | [2026-10-10-stage4-init-client-handshake-design.md](2026-10-10-stage4-init-client-handshake-design.md) | SPEC-087 设计：init ↔ 存活 ring3 客户端双向握手 |
| 2026-09-25 | [2026-09-25-stage4-runtime-api-design.md](2026-09-25-stage4-runtime-api-design.md) | SPEC-084 设计：阶段 4 Prima 原生运行时 API 与版本规则 |

## 阶段 3

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-09-25 | [2026-09-25-stage3-timer-design.md](2026-09-25-stage3-timer-design.md) | 切片 AK 设计：阶段 3 第二片 —— Timer（§10 全量） |
| 2026-09-25 | [2026-09-25-stage3-namespace-design.md](2026-09-25-stage3-namespace-design.md) | 切片 AJ 设计：阶段 3 第一片 —— Namespace 路径操作（§11 全量） |
| 2026-09-25 | [2026-09-25-stage3-audit-trace-design.md](2026-09-25-stage3-audit-trace-design.md) | 切片 AL 设计：阶段 3 第三片 —— `audit(cap)` 审计查询（§13.2） |

## 阶段 2 / Framekernel

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-10-24 | [2026-10-24-kernel-handle-model-design.md](2026-10-24-kernel-handle-model-design.md) | 内核句柄耗尽与 Lean 迁移模型 |
| 2026-09-25 | [2026-09-25-framekernel-skeleton-design.md](2026-09-25-framekernel-skeleton-design.md) | 切片 AE 设计：framekernel 分层与 unsafe 收敛（SPEC-076） |
| 2026-09-25 | [2026-09-25-framekernel-mm-pod-design.md](2026-09-25-framekernel-mm-pod-design.md) | 切片 AF 设计：物理内存与页表 POD 收敛（SPEC-077） |
| 2026-09-25 | [2026-09-25-framekernel-global-state-design.md](2026-09-25-framekernel-global-state-design.md) | 切片 AG 设计：内核全局状态 safe 化（SPEC-078） |
| 2026-09-25 | [2026-09-25-framekernel-entry-inversion-design.md](2026-09-25-framekernel-entry-inversion-design.md) | 切片 AH 设计：trap/syscall 入口回调反转 + IDT/GDT 下沉（SPEC-079） |
| 2026-09-25 | [2026-09-25-framekernel-closure-design.md](2026-09-25-framekernel-closure-design.md) | 切片 AI 设计：收口与 TCB 量化（SPEC-080） |
| 2026-09-24 | [2026-09-24-stage2-self-built-cr3-design.md](2026-09-24-stage2-self-built-cr3-design.md) | 切片 X 设计：自建内核 CR3 与镜像逐页映射（ISSUE-AUTH-001） |
| 2026-09-24 | [2026-09-24-stage2-scheduler-state-audit-design.md](2026-09-24-stage2-scheduler-state-audit-design.md) | 切片 Z 设计：调度路径的 `TaskStateChanged` 与审计容量（ISSUE-TASK-003） |
| 2026-09-24 | [2026-09-24-stage2-reclaim-predicate-tightening-design.md](2026-09-24-stage2-reclaim-predicate-tightening-design.md) | 切片 AC 设计：内核回收判据收紧（SPEC-074） |
| 2026-09-24 | [2026-09-24-stage2-kernel-reclaim-design.md](2026-09-24-stage2-kernel-reclaim-design.md) | 切片 AA 设计：§8.2 内核回收路径（`KernelActor`，无 `task_cap`） |
| 2026-09-24 | [2026-09-24-stage2-faulted-state-machine-design.md](2026-09-24-stage2-faulted-state-machine-design.md) | 切片 Y 设计：`TaskStatus::Faulted` 状态机与 §12.5 迁移入口（ISSUE-TASK-001） |
| 2026-09-24 | [2026-09-24-stage2-exc-resume-design.md](2026-09-24-stage2-exc-resume-design.md) | 切片 AB 设计：§12.10 `exc_resume` 用户化（`KernelActor` 代调） |
| 2026-09-24 | [2026-09-24-stage2-audit-storage-refactor-design.md](2026-09-24-stage2-audit-storage-refactor-design.md) | 切片 AD 设计：审计存储重构（SPEC-075） |
| 2026-09-23 | [2026-09-23-stage2-image-frame-vector-design.md](2026-09-23-stage2-image-frame-vector-design.md) | 切片 W 设计：image Segment 的真实逐帧向量（ISSUE-FRAME-001） |
| 2026-09-17 | [2026-09-17-stage2-task-self-destroy-design.md](2026-09-17-stage2-task-self-destroy-design.md) | 切片 V 设计：Task 自毁与延迟帧归还（ISSUE-TASK-002） |
| 2026-09-17 | [2026-09-17-stage2-task-lifecycle-design.md](2026-09-17-stage2-task-lifecycle-design.md) | 切片 T 设计：Task create/yield/destroy 用户原语与单核调度（S2-D4） |
| 2026-09-17 | [2026-09-17-stage2-platform-cap-handover-design.md](2026-09-17-stage2-platform-cap-handover-design.md) | 切片 U 设计：平台段 Capability 按属主移交（ISSUE-AUTH-002 剩余项） |
| 2026-09-16 | [2026-09-16-stage2-ipc-user-surface-design.md](2026-09-16-stage2-ipc-user-surface-design.md) | 切片 S 设计：IPC 用户化与两 ring3 任务共享 Segment |
| 2026-09-16 | [2026-09-16-stage2-handles-caps-segments-design.md](2026-09-16-stage2-handles-caps-segments-design.md) | 切片 Q 设计：阶段 2 启动——句柄编码、Capability 生命周期、Segment 原语 |
| 2026-09-16 | [2026-09-16-stage2-bringup-segment-migration-design.md](2026-09-16-stage2-bringup-segment-migration-design.md) | 切片 R 设计：bring-up 13 区域迁移为真实 Segment 对象 |

## 阶段 1

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-09-16 | [2026-09-16-stage1-closure-design.md](2026-09-16-stage1-closure-design.md) | 切片 P 设计：阶段 1 退出条件——帧唯一归属与初始 Authority 物化 |
| 2026-09-05 | [2026-09-05-pf-error-code-semantics-design.md](2026-09-05-pf-error-code-semantics-design.md) | 切片 C(续)设计：#PF error-code 捕获与写保护语义分类 |
| 2026-08-17 | [2026-08-17-physmem-discovery-design.md](2026-08-17-physmem-discovery-design.md) | 物理内存发现（physmem discovery）设计 |
| 2026-08-17 | [2026-08-17-page-gdt-idt-trap-design.md](2026-08-17-page-gdt-idt-trap-design.md) | 页表/GDT/IDT/trap 框架设计（S1-D4，切片 B） |
| 2026-08-04 | [2026-08-04-stage1-boot-slice-design.md](2026-08-04-stage1-boot-slice-design.md) | Prima OS 阶段 1 启动闭环设计 |

## 阶段 0–2 / 形式化与细化

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-08-18 | [2026-08-18-blk001-lean-formal-model-design.md](2026-08-18-blk001-lean-formal-model-design.md) | BLK-001 形式化模型工件：Lean 4 可执行模型 + cosir 对拍 |
| 2026-08-16 | [2026-08-16-primaos-audit-remediation-design.md](2026-08-16-primaos-audit-remediation-design.md) | PrimaOS 审计缺陷修复设计 |
| 2026-08-15 | [2026-08-15-tlb-refine-design.md](2026-08-15-tlb-refine-design.md) | TLB 细化（tlb_refine）设计 |
| 2026-08-14 | [2026-08-14-cow-refinement-design.md](2026-08-14-cow-refinement-design.md) | COW fork 组合协议细化：cow_refine 验证层设计 |
| 2026-08-12 | [2026-08-12-refinement-audit-remediation-design.md](2026-08-12-refinement-audit-remediation-design.md) | PrimaOS 细化审查纠偏设计 |
| 2026-08-12 | [2026-08-12-memseg-pagewalk-refinement-design.md](2026-08-12-memseg-pagewalk-refinement-design.md) | BLK-002 细化续：MemorySegment 页表 ↔ vspace 细化 |
| 2026-08-07 | [2026-08-07-exc-resume-design.md](2026-08-07-exc-resume-design.md) | exception 恢复细化：exc_resume 原语设计 |
| 2026-08-07 | [2026-08-07-blk002-refinement-design.md](2026-08-07-blk002-refinement-design.md) | BLK-002 细化草案：x86_64 MachineState → POSIR State |

## 跨阶段 / 兼容性验证

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-09-15 | [2026-09-15-linux-trace-compat-design.md](2026-09-15-linux-trace-compat-design.md) | 切片 P 设计：Linux trace 与有界 COMPAT-TEST（`cow-write-fault`） |

## 跨阶段 / 架构专题

| 日期 | 文档 | 标题 |
|---|---|---|
| 2026-11-27 | [2026-11-24-heterogeneous-isa-hybrid-execution-design.md](2026-11-24-heterogeneous-isa-hybrid-execution-design.md) | PrimaOS 异构 ISA 融合内核方案（工作设计） |
| 2026-10-15 | [2026-10-15-exokernel-alignment-design.md](2026-10-15-exokernel-alignment-design.md) | Exokernel 对齐：规划与实现逻辑优化设计（提案） |
| 2026-10-14 | [2026-10-14-dual-personality-holder-model-design.md](2026-10-14-dual-personality-holder-model-design.md) | 双人格 Holder 模型设计草案：AddressSpace / CapTable / ShareGroup / Thread |


## 2026-10-26 未验收工作增量

- [Rust D6范围裁决](2026-10-26-rust-d6-scope-decision.md)：用户已选择A；原生单线程std的R2双轮及Clippy通过，不代替阶段签署。
- [事件/位置模型组合](2026-10-26-event-authority-model-design.md)：Timer、异常、等待、远端数据的host回归及Lean有界位置证明构建已通过；机器统一验收仍进行中。

- [POSIX std 后端：目标、ABI、标准入口及验证](2026-10-27-posix-std-backend-design.md)

同日当前收口：[S6-M1 协议](2026-10-29-stage6-m1-protocol.md)定义真实等待、固定服务授权、不可警报等待、全地址空间代理复制、预留及全局 fail-stop；[整改证据](../reports/2026-10-29-stage6-m1-blocker-closure.md)记录候选 A 技术设计评审与 D14 有界探索。模型可执行，机器 ABI 仍未冻结、未接线。


Rust 源码细化入口：[句柄构造与 generation 核心](2026-10-31-rust-handle-refinement-design.md)，限两个实际方法的自动提取/细化，不等于完整内核证明。
