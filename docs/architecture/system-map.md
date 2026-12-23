---
id: guide-system-map
kind: guide
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-23
---

# 系统层次与源码地图

本页解释代码归属，架构约束以[白皮书](../authority/prima-os.md)和[原语规范](../authority/cosir-primitives.md)为准。实现进度只查[阶段跟踪](../authority/implementation-stages.md)。

## 从语义到机器

```mermaid
flowchart TD
  A[原生应用] --> R[prima-runtime]
  C[C 应用 / 静态 musl] --> L[C 适配层]
  R --> U[ring3 服务与协议]
  L --> U
  R --> K[HexArc 机制实现 kernel]
  L --> K
  U --> K
  K --> O[prima-x86_64-ostd 特权与硬件接口]
  O --> H[QEMU x86_64]
  P[POSIR 抽象契约] -. 约束 .-> K
  P -. 有限建模 .-> M[cosir / Lean]
```

这是职责关系图。POSIR 是抽象语义层，COSIR 是具体硬件细化工作，不是两个串行执行的运行时进程。

## crate 与入口

| 模块 | 职责 | 先读源码 | 修改时关注 |
|---|---|---|---|
| cosir | 宿主可执行模型、抽象投影与细化设计实验 | [lib.rs](../../cosir/src/lib.rs)、[state.rs](../../cosir/src/state.rs)、[abstract_ops.rs](../../cosir/src/abstract_ops.rs) | 模型覆盖范围不等于完整内核 |
| prima-kernel-core | 纯策略与值类型 | [公共内核](../../kernel/src/lib.rs) | 句柄代际、授权、队列和调度顺序 |
| prima-hal | 页根交接、页表索引、时间换算 | [接口](../../hal/src/lib.rs) | 本地切换与远端确认分别验证 |
| prima-x86_64-entry / probe | 镜像入口与诊断装配 | [入口](../../arch/x86_64/entry/src/main.rs)、[回调](../../arch/x86_64/probe/src/lib.rs) | BSP 在 AP 启动前一次发布 |
| prima-x86_64-abi | x86_64 异常返回与系统调用帧布局 | [lib.rs](../../arch/x86_64/abi/src/lib.rs) | 仅定义机器布局，特权操作留在 OSTD |
| kernel | 对象、授权、调度、syscall 与页表机制编排 | [main.rs](../../arch/x86_64/entry/src/main.rs)、[bootstrap.rs](../../arch/x86_64/kernel/src/bootstrap.rs)、[syscall.rs](../../arch/x86_64/kernel/src/syscall.rs) | `arch/x86_64/kernel/src` 零 unsafe；容量与失败原子性 |
| arch/aarch64 | 7-H 有界 AArch64 单核机制验证后端：ABI、唯一硬件 `unsafe` 的 ostd、零 `unsafe` 机制库、入口对象与 EL0 探针 | [abi](../../arch/aarch64/abi/src/lib.rs)、[ostd](../../arch/aarch64/ostd/src/boot.rs)、[kernel](../../arch/aarch64/kernel/src/kernel.rs)、[entry](../../arch/aarch64/entry/src/main.rs)、[probe](../../arch/aarch64/probe/src/main.rs) | 独立 workspace/目标；仅 QEMU virt 1 vCPU 四类机制，无完整应用/SMP/设备/融合域 |
| prima-x86_64-ostd | 唯一允许必要 privileged unsafe 的硬件框架 | [entry.rs](../../arch/x86_64/ostd/src/entry.rs)、[arch.rs](../../arch/x86_64/ostd/src/arch.rs)、[mm.rs](../../arch/x86_64/ostd/src/mm.rs)、[sync.rs](../../arch/x86_64/ostd/src/sync.rs)、[IRQ 锁](../../arch/x86_64/ostd/src/sync/lock.rs)、[align.rs](../../arch/x86_64/ostd/src/align.rs) | 每个硬件操作的安全不变量 |
| prima-abi | 原生号段、boot manifest、boot info、trace 布局 | [lib.rs](../../prima-abi/src/lib.rs) | 实验性 ABI，号段只追加、不复用空洞 |
| prima-runtime | 原生 safe API、传输抽象、服务协议、批量执行与 VFS 辅助 | [lib.rs](../../prima-runtime/src/lib.rs)、[transport.rs](../../prima-runtime/src/transport.rs)、[protocol.rs](../../prima-runtime/src/protocol.rs)、[bulk_exec.rs](../../prima-runtime/src/bulk_exec.rs) | 包装检查不替代内核授权 |
| prima-user 与 user/* | 原生 ring3 服务、驱动与应用（含管理器代理会话表）；不承载 personality 语义 | [servicemgr.rs](../../user/services/src/servicemgr.rs)、[service.rs](../../user/services/src/service.rs)、[proxy.rs](../../prima-user/src/proxy.rs) | 按 Task 授权、协议与探针边界 |
| fs/redoxfs（prima-redoxfs） | RedoxFS v8 + Prima v1 格式后端：节点/OFD 映射、内存与远程 Disk、宿主镜像工具 | [lib.rs](../../fs/redoxfs/src/lib.rs)、[nodes.rs](../../fs/redoxfs/src/nodes.rs)、[remote.rs](../../fs/redoxfs/src/remote.rs)、[image.rs](../../fs/redoxfs/src/image.rs) | 保留 Store 授权、根视图与 OFD；默认 RAM，真实盘走 `disk-store` |
| libos/linux（prima-linux） | Linux x86_64 personality：号/errno/stat/dirent、代理 Store 会话、C 适配与 musl 补丁 | [linux.rs](../../libos/linux/src/linux.rs)、[linux_store.rs](../../libos/linux/src/linux_store.rs)、[prima_syscall.c](../../libos/linux/c/prima_syscall.c)、[musl 构建](../../libos/linux/musl/build.sh) | 语义映射范围、探针边界与 Linux 差分证据 |
| libos/windows（prima-windows） | Windows personality：PE32+ 解析/映射计划、平铺重定位与 WIN-M2 ring3 原型 | [pe.rs](../../libos/windows/src/pe.rs)、[load.rs](../../libos/windows/src/load.rs)、[winpe.rs](../../libos/windows/src/winpe.rs) | PE 边界检查、未决 WIN-D 门与参考差分缺口 |
| prima-initgen 与 prima-x86_64-init | 构造 init 可执行输入与原生调用编码 | [lib.rs](../../arch/x86_64/init/src/lib.rs)、[code.rs](../../arch/x86_64/init/src/code.rs) | 与 boot ABI 保持一致 |
| xtask | 镜像打包、QEMU 见证、差分与门禁 | [main.rs](../../xtask/src/main.rs)、[image.rs](../../xtask/src/image.rs)、[protocol.rs](../../xtask/src/protocol.rs) | 预期 trace 与负例不能随意放宽 |
| lean | 独立 Lean 状态、CDT 不变量与证明 | [README](../../lean/README.md)、[Formal.lean](../../lean/Formal.lean) | 保留映照契约与 cosir-only 差异 |

融合内核的目标结构见[现行方案 §2](../superpowers/specs/2026-11-24-heterogeneous-isa-hybrid-execution-design.md#2-总体结构)：
`kernel` 通用机制同源构建，`prima-x86_64-ostd` 提供 ISA 后端及平台适配，`xtask` 打包统一镜像；
共享对象/能力/资源权威状态，本地保存架构编码与 CPU 现场。纯 x86、纯 ARM 和混合配置
使用相同语义并分别验收。该融合结构尚未实现；上图与 `kernel`/`prima-x86_64-ostd` 行为仍描述
现有 x86_64 主路径。`arch/aarch64/` 仅承载 7-H 有界单核机制验证后端（[契约](../superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)、
[报告](../superpowers/reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)），不构成异构融合域、
完整 ARM SMP 或双 personality 应用对等。FCSA/CHI C2C/UCIe/先进封装的准入和相关项目取舍只在方案维护。

## LibOS 分区与依赖

多个 personality 各自成 crate，资产随 crate 放置：Linux 的 C 适配、musl 补丁与差分探针在 `libos/linux/{c,musl,probes}`；Windows 的 PE 夹具在 `libos/windows/probes`。更完整的归属与验证入口见[LibOS 主题](topics/libos.md)。

```text
libos/linux  (prima-linux)   ─┐
libos/windows(prima-windows) ─┴─→ prima-runtime ─→ prima-abi / prima-x86_64-runtime / prima-mapped-access
user/probes → libos/linux（代理客户端）
user/services → prima-user（代理会话表）及可选 libos/windows（winpe-probe）
```

- 中立层 `prima-runtime`/`prima-abi`/`prima-x86_64-ostd`/`kernel` 不解释 personality；`cargo xtask lint` 的 S6-X3 检查会拒绝 personality 策略与 fixture 词。
- 共享批量执行器与容量常量留在中立层；含根策略的代理会话表留在 `prima-user`。
- `libos/*` 不得反向依赖 `prima-user`；内核不识别 Linux 号或 PE。

## 文件系统与块/卷分层

文件系统后端按格式归组在 `fs/<format>/`（当前 `fs/redoxfs`，包名 `prima-redoxfs`）；
中立接口在 `prima-runtime/src/vfs/`，Store 策略、会话与后端选择在 `prima-user`。
块服务与驱动能力在 `prima-runtime::device` 与 `prima-user` 服务中。未来与文件系统无关的
分区、卷管理、软件 RAID 或块加密服务如需独立实现，放入 `storage/<service>/`，位于
文件系统之下、块服务之上；当前没有此类服务，不预建目录或抽象。冗余由通用卷层还是
Btrfs 原生多设备负责须先裁决，不叠加两层。详见 [VFS 主题](topics/vfs.md)。

## 启动路径

`cargo xtask build` 经 `xtask/src/image.rs` 构建 BIOS/UEFI 镜像并打包 ramdisk。manifest 格式定义在 `prima-abi::boot_image`，启动信息在 `prima-abi::boot_abi`；内核按 init 的保留 kind 找到启动镜像，其他服务角色由 ring3 管理器解释。

后续 init/管理器建立服务与应用，服务间通过原生 IPC/共享 Segment 交互。历史 EXO 解耦过程见[启动主题](topics/boot.md)与[运行时主题](topics/runtime.md)。生成镜像、musl 工作副本与下载快照位于 `target/`，不属于源码文档。

## 调用与错误路径

原生调用：应用 → `Runtime`/`SyscallTransport` → 共享 ABI → 内核分派 → 授权/对象迁移 → 硬件框架 → 返回值。C 调用：musl → 补丁/`prima_syscall.c` → 原生机制或 ring3 服务 → C errno/返回值。Linux 风格号不能直接当成 Prima 号。

IPC、文件、网络等语义可跨多次调用；一次 syscall 成功不代表完整 POSIX 操作满足。fork 子任务的 VFS 授权限制就是跨层边界，见[进程主题](topics/process.md)。

## 改动影响检查

| 改动点 | 关联更新 |
|---|---|
| 原语前置/错误/状态迁移 | COSIR 规范、模型、内核、设计、测试与证据 |
| 机器入口/页表/中断 | kernel + prima-x86_64-ostd + 细化边界 + host/QEMU |
| syscall 编号/布局 | prima-abi + 分派 + 原生封装 + C 适配/补丁 + trace |
| ring3 协议 | runtime 协议 + 服务/管理器 + 调用端 + QEMU 校验 |
| 兼容 API | profile/台账 + symbol-trace + C 探针 + Linux 参考范围 |
| 状态/退出证据 | 阶段跟踪 + 报告 + 主题阅读链 |

跨项目复用的锁定来源与许可证见[Asterinas 来源登记](asterinas-provenance.md)，适用边界与执行证据见[移植契约](../superpowers/specs/2026-10-24-asterinas-reuse-design.md)。
