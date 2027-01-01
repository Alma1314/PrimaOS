---
id: topic-libos
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2027-01-01
---

# LibOS 布局、personality 边界与验证入口

2027-01-01 [7-A Store 主体与策略复验](../../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#7-a-store-主体与策略复验)在早期试跑后补齐诊断镜像五步及 Store 内层拒绝对照。当前每轮 34 项，旧回复由客户端回放，未签署。

2027-01-01 [7.1-C 单镜像联合试跑](../../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#71-c-单镜像联合试跑)在 `abi-joint` 下完成对照、配额与通道撤销检查，清理账本归零后超时。恢复和旧回复验证仍开放，未签署。

[双 ABI 堆分配与代理注册复验](../../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#双-abi-堆分配与代理注册复验)记录 Linux CI 隔离回归。固定 BusyBox 后，使用 `linux-proxy-lean,store-restart` 运行 `test-abi-crash`，核对五个提交窗口、C 客户端退出与 Linux 两次共享读取。使用同一构建及 `linux-proxy-lean,smp-runtime` 分别运行 `test-abi-isolation`，核对单核与双核的配额、故障和撤销。

[双 ABI 配额复测](../../superpowers/reports/2026-12-29-stage7-1-joint-validation.md#注销后的整批接管与配额复测)在原生侧增加压力前共享读取及解除后八个 OFD 的重新分配检查。单核入口仍为 `linux-proxy-lean` 的 `test-abi-isolation`，追加 `smp-runtime` 选择双核并校验 AP。

[P6 联合实跑](../../superpowers/reports/2026-12-29-stage7-1-joint-validation.md)沿用动态 TLS 恢复夹具。异步公平性探针在同伴发布失败时唤醒等待线程并返回失败，管理器恢复门检查完整有序的 15 项结果和结束标志。

[独立日历服务](../../superpowers/reports/2026-12-27-calendar-service.md)覆盖可选 REALTIME、BOOTTIME 与受控网络授时。

Linux 时间适配改用 39/103/104，有限 futex 超时使用 105，UTC 镜像通过用户态管理器读日历。见 [v3 时间增量](../../superpowers/specs/2026-12-27-stage5-profile-v3-time.md)与[回归报告](../../superpowers/reports/2026-12-27-physical-time-v2.md)。

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../authority/implementation-stages.md)

## 架构重构后的模块边界

[服务包](../../../user/services/Cargo.toml)按 `windows-pe-probe` 装配 Windows 原型，[探针包](../../../user/probes/Cargo.toml)构建原生 Linux 代理对照程序。Windows 暂存区使用 [mapped-access](../../../mapped-access/src/lib.rs) 的独占切片接口。重新核对 ELF、PE 或服务包依赖时运行 [工作区检查](../../../scripts/check_workspaces.py) 及原有专项，兼容范围仍按原 profile 判定。

## 文件后端输入后继

2026-12-06 Linux Local 使用与 Store 相同的 RedoxFS 后端及显式宿主种子；原 syscall/profile
范围未扩张。路径/OFD 与 WAL host 测试移到真实后端，默认机器回归的结果和限制见
[替换报告](../../superpowers/reports/2026-12-06-redoxfs-default-replacement.md)；不把本地 RAM 卷当作 FS-R3 或完整代理验收。

2026-12-06 磁盘后端替换同时修正独立 Linux 启动器的私有 RW PT_LOAD/BSS 映射；
`libos/linux/src/entry.rs` 为共用入口，`proxy_main.rs` 编译时固定代理模式，排除本地初始化调用。
默认 Store/Linux Local、代理栈预算和实际验收失败见[替换报告](../../superpowers/reports/2026-12-06-redoxfs-default-replacement.md)。

## 解决的问题与检索词

新增或修改一个 OS personality 应该动哪个 crate？Linux 与 Windows 的源码、探针和构建资产分别在哪？哪些逻辑必须留在中立层，哪些只能留在服务侧？如何用现有 xtask 入口验证？

检索别名：libos, personality, prima-linux, prima-windows, winpe, PE64, musl, C adapter, 多 LibOS, S6-X3, COSMIC, Wayland, 共享桌面, FlowOS。

## 权威章节与阅读顺序

白皮书§4.3/§7（LibOS 边界与多 LibOS 模型）、[仓库约束](../../../AGENTS.md)与[系统地图](../system-map.md)。先查[阶段跟踪](../../authority/implementation-stages.md)确认 personality 是否属于当前阶段必交付，再读计划/规格与报告链；计划里的“未实现”属于当时基线。

Windows 已选定原生 LibOS 路线，仍是阶段 7 组合之外的独立扩展，不替换 Linux + Prima 原生/POSIX，也不构成第三个必交付 personality。其 M0 尚未通过。

[异构 ISA 融合内核方案](../../superpowers/specs/2026-11-24-heterogeneous-isa-hybrid-execution-design.md)
定义共享内核权威状态与各 ISA 本地硬件状态的分工；personality/guest ABI 留在用户态，
统一镜像按纯 x86/纯 ARM/混合平台选择参与执行体，FCSA/CHI C2C/UCIe/先进封装须经
平台准入。方案集中说明 Stramash、Popcorn、Barrelfish、Helios 与 UNIFICO 的借鉴边界；
UNIFICO 用于编译布局参考。该方案尚未实现，既有 Linux/Windows 证据不外推为融合或 ARM SMP 能力。

## 原生 Linux 扩展路线

[Impossible OS 工程实践借鉴提案](../../superpowers/specs/2026-12-02-impossible-os-engineering-adoption.md)
建议由首批真实应用固定依赖与任务输入，再推进兼容及 SDK；沿 CLI-0/LIN-N0、WIN-M0 和 DEV-1 实施，
保留原样二进制、适配程序与自有示例的区别，不解除参考差分门或新增平行兼容台账。

[原生 Linux LibOS 扩展路线](../../superpowers/specs/2026-12-01-native-linux-libos-expansion.md)
记录作者选择扩展 `prima-linux` 的方向，继续由 Gate、用户态 Linux 语义与授权共同服务承载。
LIN-N0 先固定原样动态 ELF/解释器/libc 和差距，再进入动态装载、命令行、开发工具、网络服务与图形闭环。
具体设计仍为提案；阶段 7 双路径动态链接与既有白名单不变，后续发行版目标不自动成为当前退出条件。

## 原生 Windows 扩展路线

[原生 Windows LibOS 扩展路线](../../superpowers/specs/2026-12-01-native-windows-libos-expansion.md)
记录作者选定原生兼容 DLL、`prima-windows` 与授权共同服务，运行不依赖 Linux personality。
既有 WIN-M0–M10 负责控制台/服务，后继 WIN-X 切片建议扩展网络、GUI、组件环境和图形。
M0/M4 门禁、D4 与 GS 运行期要求保持；具体设计尚待逐片冻结，不表示完整 NT ABI 或驱动兼容。

## 共享桌面候选

[COSMIC 共享桌面与跨 LibOS 图形接入提案](../../superpowers/specs/2026-12-01-cosmic-shared-desktop-proposal.md)
建议原生、Linux 及后继 Windows 图形前端经独立认证的 Wayland 连接接入同一用户态桌面。
缓冲、输入、剪贴板/文件交换、配额和故障边界须分别冻结；Windows 图形和 Xwayland 独立验收。
提案 §3.1–3.4 说明如何参考 FlowOS 的统一启动、应用目录和运行环境组织；成熟 Linux 组件仍需独立移植/兼容评估。
COSMIC 原提案的阶段 8/9 编号保留为历史建议。[综合路线图](../../superpowers/plans/2026-12-21-post-stage7-roadmap.md)改为阶段 10 集成桌面，仍待裁决。PE 与 Linux 现有证据不覆盖 GUI。

## 7-A 双路径并存证据

[静态授权表与契约偏差](../../superpowers/reports/2026-12-20-fuchsia-routes-smp.md)覆盖三组 manifest。
使用 `--features linux-proxy-lean -- test-abi-routes` 核对 ramdisk、派生与预算。运行时仍由管理器和 Store 执行授权。

[7-A 契约](../../superpowers/specs/2026-12-19-stage7-7a-dual-personality-profile.md)与
[隔离/白名单报告](../../superpowers/reports/2026-12-19-7a-dual-personality-isolation-whitelist.md)
记录双侧 stdout、原生 ECHO 哈希、管理器签认和隔离事件顺序。同一镜像内 Linux D12 busybox `cat-shared` 与原生/POSIX 冻结 sbase
`cat /shared/note` 分别经 `/linux`、`/native` 策略视图读取显式共享 Store；
[运行时授权复核](../../superpowers/reports/2026-12-19-7a-dual-personality-isolation-whitelist.md)覆盖原生侧请求 Linux 视图得到 EACCES。
原生侧占满每 owner OFD 配额时 Linux 侧连续两次完成共享读取，管理器销毁 Linux 任务后
原生侧连续三次打开、读取并关闭共享文件。代理 v2 tag 偏移改为 `0x30` 以免与直连确认/查询 tag
冲突；Linux 代理以 `local-store` feature 裁剪进程内 RedoxFS/Local 以满足既有
boot service 1024 页预算。7-A 仍未签署，默认 LibOS 客户端与 7-E/7-F 范围不变。

## 7-E 有界动态链接证据

[7-E 契约](../../superpowers/specs/2026-12-22-stage7-7e-dynamic-linking-contract.md)、
[完成报告](../../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md)与
[动态白名单](../../superpowers/compat/2026-12-22-stage7-7e-dynamic-whitelist.md)
记录双 personality 首片动态链接：Linux guest 解释器经 `/dyn/dhello` 白名单
exec 路径装载未修改 `ET_DYN` 制品，原生/POSIX C 探针经 memseg 原语装载独立变体；
两端共享 `dyn_core.c` 的 ELF/重定位/TLS/白名单核心并保留四类反例。
`test-dyn` 两轮 QEMU 通过，`test-linux-dyn` 以宿主执行同一解释器字节作参考并
两轮逐字节比对；非固定匿名映射仍保持 profile v1 的 W^X 拒绝。限制是自定义有界
ELF64 ABI 与极小共享库，不含上游 musl/glibc `ld.so`、文件映射、懒绑定/IFUNC、
动态 TLS、并发装载或通用恢复/配额组合。后续[驱动接管专项](../../superpowers/reports/2026-12-27-stage7-r3-r4-r6-takeover.md)复用原生恢复 ELF 与共享库，在 1/2/4 核验证回调期间驱动死亡后的续行与初始执行 TLS。7-E 组织级独立复核未做，勾选保持 `[ ]`。

## crate 与资产归属

[RedoxFS 迁移路线](../../superpowers/specs/2026-12-01-redoxfs-migration.md)保持文件系统后端与
Linux/Windows personality 分离，复用授权 Store；格式切换不自动扩展各自兼容范围。

| 位置 | crate / 资产 | 职责 | 不放入 |
|---|---|---|---|
| `libos/linux/` | `prima-linux`（lib + `prima-linux` bin，`linux-probe` feature） | Linux 号/errno/stat/dirent、代理 Store 会话、C 适配层、musl 补丁与差分探针 | 内核授权判断；其他 personality 的策略 |
| `libos/windows/` | `prima-windows`（`winpe-probe` feature） | PE32+ 解析/映射计划、平铺重定位/IAT、WIN-M2 ring3 原型与 WINPE 探针 | 完整 Win32/CRT 已实现的宣称；未冻结的 NT ABI |
| `prima-user/` | 原生服务与程序 | servicemgr、store/log/ns/tty/driver、代理会话表、原生探针 | personality 语义解释与 fixture 根策略 |
| `prima-runtime/` | 原生 API 与中立协议 | `bulk_exec`、`protocol` 容量常量、vfs、transport | personality 策略与 fixture 名称（S6-X3 门禁） |

依赖方向：`libos/* → prima-runtime → prima-abi/prima-x86_64-ostd`；`prima-user → libos/linux`（仅代理客户端）与可选的 `libos/windows`（`winpe-probe`）。禁止 `libos/* → prima-user` 的反向依赖。

共享逻辑的放置判据：能被多个 personality 复用、且不含 personality 词与根策略的代码放 `prima-runtime`（如批量执行器、容量常量）；服务侧会话与策略留在 `prima-user`。把含 Linux fixture 的代理表移入中立层会触发 `cargo xtask lint` 的 S6-X3 检查。

[阶段 7 实现审查](../../superpowers/reports/2026-12-04-stage7-implementation-review.md)修复共同 Store 恢复控制面准入、WAL 身份/水位和 PCI 解析失败路径。C 侧只增加已冻结的 CONFIRM 常量与 V5 探针；未扩大 Linux/Windows profile，普通 async 数据面协议保持原范围。

## 源码定位

- [prima-linux manifest](../../../libos/linux/Cargo.toml)、[linux.rs](../../../libos/linux/src/linux.rs)、[linux_store.rs](../../../libos/linux/src/linux_store.rs)、[C 适配层](../../../libos/linux/c/prima_syscall.c)、[musl 构建](../../../libos/linux/musl/build.sh)
- [prima-windows manifest](../../../libos/windows/Cargo.toml)、[pe.rs](../../../libos/windows/src/pe.rs)、[load.rs](../../../libos/windows/src/load.rs)、[winpe.rs](../../../libos/windows/src/winpe.rs)
- [批量执行器](../../../prima-runtime/src/bulk_exec.rs)、[协议常量](../../../prima-runtime/src/protocol.rs)、[代理会话表](../../../prima-user/src/proxy.rs)、[服务管理器](../../../user/services/src/servicemgr.rs)
- [xtask features](../../../xtask/Cargo.toml)、[镜像构建](../../../xtask/src/image.rs)、[S6-X3 检查](../../../xtask/src/lint.rs)

## 构建与验证入口

- `cargo test --workspace`：crate 内联测试，含 PE/ABI、Linux 语义与 S6-X3 personality 边界。
- `PRIMA_WINPE_PROBE=1 cargo run -p xtask --features windows-pe-probe -- test-winpe`：两轮 QEMU，WIN-M2 见证。
- `PRIMA_LINUX_ELF=<pinned busybox> cargo run -p xtask --features linux-probe -- test-linux`；同族还有 `test-linux-proxy` 与 `test-libos-bench`。双白名单与隔离场景用 `--features linux-proxy-lean -- test-abi-whitelist` / `test-abi-isolation`（lean 代理不嵌入 Local RedoxFS）。缺少冻结输入时保持未验证，不用 host 测试替代。
- `cargo xtask test`：完整 BIOS 36 程序/72 轮，含 Linux 同源参考与 C 探针。
- `cargo xtask test-musl [--host-only]`、`cargo xtask lint`、docs 自检。

## 契约、计划与证据

- [阶段 7 范围裁决](../../superpowers/specs/2026-10-31-stage7-scope-decisions.md)：Linux + Prima 原生/POSIX 为已确认组合。[LibOS 数据通路](../../superpowers/specs/2026-11-10-libos-data-path.md)与 [VFS/LibOS 基础](../../superpowers/specs/2026-10-23-vfs-libos-foundation-design.md)限定共享服务与前端职责。
- [Linux profile v1](../../superpowers/compat/stage6-linux-profile-v1.md)：逐行 partial 的冻结范围；不表示完整 Linux/POSIX 兼容。
- Windows：[路线计划](../../superpowers/plans/2026-10-31-windows-libos-roadmap.md) → [WIN-M0 基线](../../superpowers/specs/2026-11-26-windows-m0-baseline.md) → [WIN-M1 PE/ABI](../../../archive/reports/2026-11-26-windows-m1-pe-model.md) → [WIN-M2 前置平铺](../../../archive/reports/2026-11-26-windows-m2-preflight.md) → [WIN-M2 ring3](../../../archive/reports/2026-11-26-windows-m2-ring3.md)。

## 限制与修改注意

- Windows 尚无参考 Windows 差分；M2 已有真实 DLL 导出、M3 有多模块原型，不能推出真实应用兼容。WIN-D3b/D4 的方向与 v1 契约已决，运行期 TEB/TLS、完整 M2/M3 及其余冻结项仍按阻断处置和报告处理。
- Linux 现有限制以 profile v1 和阶段 7 报告为准；未修改动态 ELF 仅有上节 7-E 有界白名单首片，通用动态 ELF 与完整 POSIX 不在本主题承诺内。
- 本页是布局与路由，不是实现状态或签署证据；新增 personality 先写规格与冻结门，再动 crate，并保留旧 QEMU 事件或逐条登记变化。

## DG-3 现有资源配额后继

对照同一能力空间内的多个客户端，区分 owner 局部额度、共享额度与 fork 家族聚合。 契约、整改顺序与 7-C 验证范围见[资源主题](resources.md#契约与执行入口)。

## 动态 ELF 与管理器恢复

Linux 和原生动态探针在符号绑定失败后从新区域装载。原生受信任变体在共享库调用之间执行管理器恢复并验证 TLS，不扩大 Linux profile v1。见[范围与证据](../../superpowers/reports/2026-12-22-7e-dynamic-linking-completion.md)。

原生变体 3 也覆盖 Store 五个崩溃窗口。设备重建另用专用镜像验证。见[7-G 恢复矩阵](../../superpowers/reports/2026-12-18-stage7-g-exit-readiness.md)。
