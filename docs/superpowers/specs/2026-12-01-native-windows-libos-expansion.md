---
id: design-native-windows-libos-expansion
kind: specification
authority: scoped-design-proposal
status: proposal
lifecycle: current
updated: 2026-12-01
---

# 原生 Windows LibOS 扩展路线

PrimaOS 扩展 `prima-windows`，通过原生兼容 DLL、用户态 Windows 语义服务和授权的共同服务
运行原样 Windows 应用。先完成既有 PE64 控制台与服务路线，再按应用依赖扩展图形、网络、
运行库和安装环境；每次发布都有固定的参考 Windows、制品和兼容范围。

## 1. 路线决定与效力

作者在 2026-12-01 讨论 Windows 完整兼容后明确选择“原生win”。本路线据此采用
`Windows 应用 → 原生 Windows LibOS → Prima 机制/服务`，不以 Linux personality
或 Windows 客体作为应用运行的必经环境。原生 Linux 扩展继续独立推进，两者复用中立机制。

“原生”描述宿主接入方式。首轮仍是原样 PE32+ AMD64 与冻结 Win32 导入兼容，
不等于已选择完整 Windows Native NT syscall ABI、原版系统 DLL 或驱动兼容。
用户选择确认路线；下述后继切片、API 集、技术接口和性能门槛仍为提案。

上位来源为[白皮书 §7](../../authority/prima-os.md#7-运行时与多-libos-模型)、
[Windows 控制台/服务计划](../plans/2026-10-31-windows-libos-roadmap.md)、
[WIN-M0 基线](2026-11-26-windows-m0-baseline.md)和
[阻断处置](2026-11-27-windows-blocker-decisions.md)。本文补充原生路线选择及 M10 后的
扩展方向，不重编号 WIN-M0–M10，不覆盖其冻结门，不改变阶段 7 组合或退出条件。

既有 WinBoat/KVM Windows guest 继续只作为真实参考环境，探针在 guest 内原生执行；
这与 Prima 应用运行采用原生 LibOS 不冲突。M0 的镜像、环境、程序和逐 API 输入仍待齐备。

## 2. 分层与授权边界

```text
原样 PE64 EXE 与应用 DLL
           ↓ Windows 函数 ABI
兼容 DLL / 装载器 / 进程内运行时
           ↓ 版本化受保护请求
prima-windows：对象、句柄、进程、同步与 I/O 语义
           ↓ 已授权的中立协议
文件 / 网络 / 终端 / 时钟 / 显示等共同服务
           ↓
Prima 内核机制与 prima-x86_64-ostd 硬件支持
```

兼容 DLL 处理 Win64 参数、局部状态和错误转换；超出寄存器数量的参数与嵌套 UTF-16
结构通过有界请求块传输。自有请求号不冒充 NT syscall 号，未知操作不能落入原生分派。
局部计算不必往返服务；共享对象和生命周期由域内语义服务协调。

Windows 对象和安全策略留在 `libos/windows/`。内核只提供通用 Task、地址空间、
Capability、IPC、等待、异常及硬件上下文，不识别 `HANDLE`、注册表路径或 Windows API。
中立协议放 `prima-runtime`，共同资源服务与管理职责放 `prima-user`，保持 S6-X3 和内核零 unsafe。

句柄经进程局部表映射到对象、访问权和授权引用；复制/继承不能扩大底层权限。
命名对象按声明的实例/会话边界解析，跨应用域共享须显式授权。Windows 管理员、
token 或 ACL 的兼容状态不赋予域外资源。应用不能通过直接发原生请求绕过兼容层授权。

Windows 的共享打开、删除和锁约束须在共同资源服务或所有相关入口共同遵守的协调层执行；
若对 Linux/原生客户端尚无等效约束，先限制共享范围并登记偏差，不能宣称跨 personality
完全一致。共享文件内容并不自动建立 Windows 文件对象语义。

## 3. 复用与版本范围

原生路线优先复用现有 PE/ABI 模型、停车发布、Gate、共享服务、等待和资源生命周期。
不要求先完成 Linux LibOS，也不要求把全部 Windows 实现重写为 Rust。

选定 Wine 组件只有在 WIN-D2 冻结后才可复用：固定源码与构建身份，识别 PE/Unix 部分、
运行时和协调服务依赖，将所需宿主接口接入 Prima 并重新取证。不能直接装载若干 Wine DLL
就假定其依赖已满足。本次不选定或引入第三方代码，初期自有薄层的既有决定继续有效。

每个兼容版本固定参考 Windows build/更新、架构、区域、文件系统、权限、CPU 与服务配置，
以及应用、CRT、DLL/API-set 映射和动态查找闭包。API-set 路由、错误码、字符串及结构边界
以逐 API 契约约束。增加程序时重新审计运行时探测与间接依赖，不以静态导入表作为完整证明。

## 4. 既有 WIN-M 路线的近期交付

现有 M0–M10 的依赖和验收继续由[计划 §6](../plans/2026-10-31-windows-libos-roadmap.md#6-工作包依赖与预期验收)
负责。本节只明确原生扩展需承接的缺口，不建立第二份阶段状态表。

1. **参考与首片输入**：完成 M0 的真实 Windows 环境、程序/库哈希、逐 API 期望与独立评审。
   当前 M0 开放，M4+ 用户可见语义实现的硬门不因本次路线选择解除。
2. **PE/DLL 与运行时**：在 M2/M3 范围落实按节权限、发布前状态、API-set、DLL 初始化/
   卸载、运行期 TEB/PEB、静态/动态 TLS、堆、LastError、命令行与环境。重定位、初始化或
   资源分配失败须回滚，不能发布半初始化进程或保留永久 W+X。
3. **文件、句柄及执行语义**：M0 签署后按 M4–M7 实现文件、进程线程、同步、APC 与 SEH。
   遵守 D4 共享 root、参数快照和请求寿命契约，冻结其残余问题；不把 POSIX signal 当 APC，
   不将 WaitAll 实现成逐个占有后阻塞。
4. **真实任务闭环**：按 M8–M10 验证控制台和选定服务、并存隔离、配额、撤销及明确范围的
   恢复，发布有界 profile。尽早设计参数回显、标准输出/错误与退出码的差分切片；其中
   涉及文件/句柄可观察语义的部分仍受 M0 门禁，不新增绕过门禁的里程碑。

必须连读[计划审计](../../../archive/reports/2026-11-27-windows-plan-audit.md)、阻断处置与
[M2 真实 DLL](../../../archive/reports/2026-11-27-windows-m2-real-dll.md)、
[M3 部分交付](../../../archive/reports/2026-11-27-windows-m3-loader-runtime.md)。当前 ring3 原型有多 DLL
和转发导入见证；其宿主 TEB/TLS 模型不能作为 Windows 运行期兼容证据。

[GS-1](../../../archive/reports/2026-11-27-p5-gs1-syscall-swapgs.md)、
[GS-2](../../../archive/reports/2026-11-27-p5-gs2-trap-swapgs-nmi.md)和
[GS-3](../../../archive/reports/2026-11-27-p5-gs3-percpu-gs-area.md)已有各自受控探针证据，
不能再将其概括为“从未实现 swapgs”。这些证据也不等于普通运行期与 Windows TEB/TLS 已接通；
仍须完成用户/内核 GS 与 CPU 本地状态的联合调度恢复规则、GS-4，以及适用的 GS-5 验收。
多核活动映射修改与帧回收同时依赖对应 TLB 一致性机制。

## 5. 控制台与服务之后的扩展

下列 WIN-X 编号仅标识建议工作包，未启动、不代表正式阶段；各包冻结自己的输入与退出门。
可以提前研究依赖，集成前须具备实际需要的 M 系列能力和共同服务，不以全部包自动成为必交付。

| 工作包 | 能力与依赖 | 完成任务的验收 |
|---|---|---|
| WIN-X1 网络与异步 I/O | Winsock、重叠 I/O、IOCP、取消；依赖句柄、线程与等待 | 固定客户端/服务完成并发收发、断连、取消和退出；每次完成可对账，无重复副作用或缓冲提前回收 |
| WIN-X2 桌面与 2D | USER32/GDI、消息循环、输入、字体与 DPI，逐步加入剪贴板/IME/无障碍；依赖运行时、线程、异常和显示服务 | 原样 GUI 程序编辑、交互、保存与退出；窗口/线程消息、同步重入、焦点和关闭竞争有正反例 |
| WIN-X3 安装与组件环境 | 按目标补注册表、COM/OLE/RPC、安装器与运行库；依赖文件、身份、服务及所需 X1/X2 | 固定软件安装、执行实际任务、升级、卸载并核对数据；COM 线程模型、组件激活和失败状态分别验证 |
| WIN-X4 图形与媒体 | 所需 DirectX/OpenGL/Vulkan、音视频与设备接口；依赖图形/音频后端及 GPU 同步 | 固定渲染/媒体任务输出正确，设备与内存隔离、超时和资源回收通过；CPU 绘图不代替 GPU 证据 |
| WIN-X5 版本与生态扩大 | 按需求加入 .NET、WOW64/32 位、更多应用与 Native NT ABI | 每个目标单独冻结依赖；分别验证运行时、位宽/ABI、安装与实际任务，不从 x64 Win32 推导全部支持 |

X2 接入[COSMIC 共享桌面提案](2026-12-01-cosmic-shared-desktop-proposal.md)：
Windows 层维护 HWND、窗口过程、线程消息队列和 GUI 语义，经图形适配层生成 Wayland
交互；COSMIC 提供共同显示与窗口管理。Windows 句柄和 HWND 不能作为桌面授权身份，
跨域输入、捕获、剪贴板及文件交换遵守桌面认证与显式授权。

X4 可评估成熟图形实现，但是否采用、宿主依赖和 Vulkan/驱动能力另行冻结，
不把复用项目名称当作已获得 DirectX 支持。X5 的原版系统 DLL 和直接 NT syscall
需要独立版本化 ABI 与环境设计。Windows 内核驱动、内核反作弊及任意系统组件兼容
均未纳入本路线的默认承诺，若确有需求另立设计与验收。

## 6. 证据、发布与下一步

同一应用 EXE 和应用 DLL 在真实 Windows 与 Prima 运行；兼容 DLL、管理服务和平台输入
各自登记身份。比较返回值、NTSTATUS/LastError、字节输出、文件结果、对象/线程事件与
生命周期；对地址、句柄数值和并发顺序采用事先冻结的关系谓词。Wine 测试可以复用为
输入，但实际参考结果来自 Windows，不能以 Wine 或自建成功桩代签。

host 测试、QEMU 运行、参考差分、模型证明和源码映照分别记录范围。负例覆盖坏 PE、
坏指针、共享 root 变更、句柄代次、越权、资源耗尽、线程退出、取消/完成竞争、WaitAll
部分消费和异常展开；选定恢复协议另验去重与状态恢复。运行成功、完成任务和持续稳定
是不同验收层次，打开主界面不能替代任务完成。

共享服务故障后的恢复仅承诺已冻结的操作，不能自动重放写入、网络发送或安装操作。
长期运行还须解决容量、资源回收和审计保留/耗尽边界；不得取消现有能力校验或审计保证。

下一工作沿用 WIN-M0/M3：本地先整理制品/导入工具、现有原型差距及按节权限/运行时
所需机制；取得参考环境后补逐 API 观察和 M0 评审，再进入相应语义实施。
不为“原生”另起一套加载器、句柄框架或平行 M0，也不要求用户为已选定方向重复确认。

行为变更运行 workspace 测试、`cargo xtask lint` 和适用的 Windows/GS/调度探针；
boot/协议变更增加完整 QEMU 回归。发布时维护对应 profile、两份兼容台账、报告索引和
[阶段跟踪](../../authority/implementation-stages.md)。本次只有路线记录，不新增运行证据。

重审触发包括：扩大 Windows build/架构/API、引入第三方实现、改变 GS/异常或共享 root
协议、增加跨实例共享、修改持久化/恢复点、采用新 GPU/设备后端或支持直接 NT syscall。
每次重审保留既有失败与限制，不以较新的文档日期自动覆盖旧契约。
