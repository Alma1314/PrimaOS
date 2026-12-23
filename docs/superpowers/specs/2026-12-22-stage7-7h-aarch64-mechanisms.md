---
id: spec-stage7-7h-aarch64-mechanisms
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-22
---

# 阶段 7 子轨 7-H：AArch64 单核机制验证契约

## 1. 范围与效力

本文件冻结 7-H 的首个可复核切片：在 QEMU AArch64 `virt` 单核（1 vCPU）上以真实
EL1/EL0、页表/TLB、异常向量与 GICv2 通用定时器验证**同一 POSIR 契约**下的四类机制：
能力隔离、Segment/页表内存、抢占调度与能力门控 IPC。验证程序是冻结的 EL0 探针
与 61 条规范观察行；宿主 `cosir::a64_compat` 独立重放同一场景并产生参考观察，
由 `cargo xtask test-aarch64` 做逐行差分（本文件称**有界 COMPAT-TEST**）。

上位为[阶段 7 范围裁决](2026-10-31-stage7-scope-decisions.md) S7-SCOPE-05/06/13
与 7-H 行（同一 POSIR 契约、单核机制验证、不要求完整应用或设备对等）及
[阶段 6/7 裁决](2026-10-28-stage6-7-release-decisions.md) D16。本切片**不**宣称：

- 完整 POSIX/Linux 应用兼容、双 personality 应用白名单或动态链接；
- x86_64 与 AArch64 的 ABI 对等、SMP、异构融合域或多 ISA 镜像；
- 配额/撤销/审计/Namespace、COW、设备/IOMMU/DMA、持久化或透明恢复；
- 完整 `REFINEMENT-PROOF`、`KERNEL-TRACE` 或组织级独立复核。

范围化实现与 QEMU 证据见
[7-H 实现报告](../reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)。
**7-H 勾选保持 `[ ]`**：需组织级独立复核与更完整范围另行签署。

## 2. 平台与启动冻结

| 项 | 冻结值 |
|---|---|
| 验收平台 | QEMU `qemu-system-aarch64` 8.2.2：`-machine virt,gic-version=2 -cpu cortex-a53 -smp 1 -m 256M`，正式 QEMU 平台范围仅此单核配置 |
| 内核镜像 | ELF64 AArch64，链接于 `0x4008_0000`，由 QEMU `-kernel` 装载；入口 `_start`；`EL2` 启动时仅设 `HCR_EL2.RW` 后 `eret` 到 `EL1h` |
| 用户镜像 | 独立 ELF64 探针链接于 `0x8000_0000`，内核自带极小 ELF64 解析/装载器复制 PT_LOAD，映射用户栈 `0x8E00_0000..+16 KiB` |
| 物理内存 | 帧池 `0x4200_0000..0x5000_0000`（4 KiB 帧，位图空/满；分配清零、释放校验）；内核/BSS 位于 `0x4008_0000` 起 |
| 页表 | 4 KiB 粒度、39 位 VA、3 级（L1 1 GiB block / L2 2 MiB / L3 4 KiB）；内核身份映射 L1[0] 设备块与 L1[1] 内核/帧池块，用户映射限于 `0x8000_0000..0xC000_0000`（L1[2] 起） |
| 任务隔离 | 每任务独立 L1 根与独立用户数据/栈帧；切换写 `TTBR0_EL1` 并 `tlbi vmalle1`（无 ASID 优化）；用户页 `UXN/PXN/AP` 区分 R/RW/RX，内核块 `UXN=1`、EL0 不可访问 |
| 异常/设备 | 2 KiB 对齐 16 项向量表；PL011 `0x0900_0000`；GICv2 distributor `0x0800_0000`、CPU interface `0x0801_0000`；EL1 物理定时器 PPI 30 |
| 定时器 | 普通验证阶段比较中断关闭；仅 `ROLE_SPIN` 任务创建时启动（20 ms 周期），最后一个 spin 任务释放时关闭；用于验证真实抢占而不扰动确定性阶段 |
| 退出 | ARM 半主机 `SYS_EXIT(ADP_Stopped_ApplicationExit)`；QEMU 8.2.2 本机半主机实测退出码为 1，验收以正常终止 + 完整观察流 + 单一 `A64DONE\|fail=0` 判决，超时/信号终止失败 |
| 构建目标 | `aarch64-unknown-none-softfloat`（无 FP/SIMD 上下文保存）；独立 workspace `arch/aarch64/` 由根 workspace `exclude`，`xtask` 顺序构建探针与入口镜像 |

## 3. POSIR 机制映射与本地 ABI

调用寄存器：`x8`=调用号、`x0..x5`=参数、`x0`=返回值；错误复用既有负 errno 二补码
（`ENOENT=-2`、`EAGAIN=-11`、`EACCES=-13`、`EFAULT=-14`、`EINVAL=-22`、`ENOSPC=-28`、
`ENOSYS=-38`）。共享调用号沿用既有号段（`SYS_ECHO=1`、`SYS_TASK_ID=7`、`SYS_YIELD=8`、
`SYS_CAP_DERIVE=11`、`SYS_CAP_DROP=12`、`SYS_MEMSEG_CREATE=13`、`SYS_MEMSEG_MAP=14`、
`SYS_MEMSEG_UNMAP=15`、`SYS_MEMSEG_DESTROY=16`、`SYS_SEND=17`、`SYS_RECV=18`、
`SYS_TASK_CREATE=19`、`SYS_TASK_DESTROY=20`、`SYS_PROCESS_EXIT=54`、`SYS_TASK_INFO=63`、
`SYS_RECV_NONBLOCK=101`）；`SYS_A64_REPORT=1001` 仅用于把探针观察交给内核规范化为
`A64|<case>|status=<i64>` 行，不是 POSIR 操作或冻结跨平台 ABI。

| POSIR 机制 | AArch64 切片语义 | 与 x86 ABI 的已登记差异 |
|---|---|---|
| 能力 | `cap_derive(parent, rights)`：仅交付父权限子集、按对象类型校验（Task 仅 `Derive/TaskSend/TaskManageVSpace/TaskDestroy`，Segment 仅 `Derive/SegMapR/W/X/SegDestroy`）；缺 `Derive` 或越权 `EACCES`，非法位/空集 `EINVAL`，非持有者 `EACCES`，失效/撤销句柄 `ENOENT`；`cap_drop` 递归撤销该派生子树（不代表 `ns_destroy`/会话/DMA 撤销） | 能力表为进程内全局单调 id，不复用槽位；错误映射与既有 `auth_errno`/`derive_errno`/`drop_errno` 语义对齐 |
| Segment/内存 | `memseg_create(pages, access)` 分配并清零物理帧，根权限 `Derive\|SegDestroy\|access`；`memseg_map(seg_cap, task_cap, offset, va, pages, access)` 要求段 `Derive`、请求为段允许访问子集且 cap 含对应 `SegMap*`、任务 cap 含 `TaskManageVSpace`、范围/对齐/页内偏移合法且不与现有映射重叠；`unmap` 全部页必须已映射；`destroy` 要求 `SegDestroy` 且无活动映射；映射/解除真实改页表并全量 TLB 失效 | AArch64 版 `SYS_TASK_CREATE(role)` 由内核装载冻结探针 ELF（无请求结构体/初始 caps 布局）；`memseg_unmap` 直接以 `TaskManageVSpace` cap 为目标；无 `protect`/COW/共享段/跨任务地址空间继承 |
| 任务与调度 | 单核确定性轮转：新建任务 `Ready`（不抢占当前）；`yield` 置 Ready 后取当前之后下一个 Ready；阻塞 `recv` 置 `BlockedRecv`；定时器 IRQ 在存在 Ready 任务时抢占当前；`task_destroy` 清理目标页表/用户帧/映射引用与所持 cap（禁止目标为自身）；`process_exit` 清理后调度下一 Ready；任务 id 单调不复用，退出后留 Dead 身份使旧 Task cap 目标已死（`EACCES`） | 无 x86 的 held/launch/task cookie、GC/进程线程模型与优先级；定时器仅在 spin 探针阶段启用；无 FPU/向量上下文保存 |
| IPC | `send(receiver_id, send_cap, payload)` 先要求发送者持有指向该 receiver 且含 `TaskSend` 的 cap（解引用错误 `EINVAL`/`EACCES`/`ENOENT`），不匹配 receiver 或目标已死 `EACCES`；邮箱单槽，满 `EAGAIN`；接收者阻塞 `recv` 时直接交付并唤醒，否则排队；`recv` 返回值/阻塞等待，`recv_nonblock` 空返回 `EAGAIN` | `SYS_RECV` 不带 out 元数据缓冲；消息仅 64 位 payload，不支持随消息传递 capability；无信号中断/取消、Gate/代理或队列配额 |
| 异常隔离与审计观察 | EL0 数据/指令中止由内核记录并终止当前任务，不破坏其他任务地址空间；`A64\|fault_isolated` 与邻居后续观察共同证明隔离；帧池终态余额必须回到初值（`frames_balanced`） | 不接异常订阅/upcall/信号；观察行是测试夹具规范化输出，不替代生产 `KERNEL-TRACE` 或审计系统 |

## 4. 规范观察与有界 COMPAT-TEST

### 4.1 语法与义务

每条观察严格为 `A64|<case>|status=<十进制有符号整数>`，按执行顺序输出；全部任务
结束后输出唯一 `A64DONE|fail=<0|1>`。`status` 为调用返回值归一化（成功句柄/映射
记 0，错误为负 errno，读写/任务 id/对端 id 为观察值，布尔观察为 0/1）。冻结 61 个
case 名称与编号位于 `arch/aarch64/abi/src/lib.rs` 的 `case_name` 表，覆盖：

- 能力：派生成功/子集/越权/错类型/空权限、子树撤销与父/子失效、重复
  drop、根存活、跨 owner 句柄拒绝；
- 内存：创建/零页/非法权限、映射/重叠/未对齐/越界/只读越权/派生缺映射
  权、用户页读写真实值、解除/重复解除/映射时销毁/销毁后旧句柄拒绝、隔离秘密
  值、故障隔离、邻居继续与清理、帧守恒；
- 任务/调度/IPC 与基线：非法号、派生 peer id、无 `TaskSend` 与错 receiver 拒绝、
  排队/阻塞/唤醒后 payload 与跨 owner handle 拒绝、非阻塞空队列、spin 任务定时器
  抢占后邻居进展、任务销毁/退出后旧 cap 拒绝、子任务自报 id 等；
- 其余为 boot/echo/帧守恒等基线观察。

### 4.2 参考模型与判决

`cosir::a64_compat::reference_trace()` 以独立的抽象状态机（能力表、Segment 页帧、
任务映射表、就绪/阻塞调度与邮箱）重放同一冻结场景并生成期望行；它不依赖
AArch64 代码，也不把 AArch64 串口输出硬编码为期望。`cargo xtask test-aarch64`：

1. 顺序以 `aarch64-unknown-none-softfloat` 构建 `prima-aarch64-probe` 与
   `prima-aarch64-entry` 内核 ELF，`PRIMA_AARCH64_PROBE` 注入冻结探针字节；
2. 在冻结 QEMU 配置上运行两轮；每轮要求正常终止（非信号、未超时）、恰有一条
   `A64DONE|fail=0`，且全部 `A64|` 行与参考模型**逐行同序相等**；
3. 两轮观察行彼此相等；原始串口只写 ignored `target/prima-os/aarch64-run*.log`。

故障注入与本片反例：跨任务 VA 未映射触发真实 EL0 data abort 并由内核隔离；越权
派生/映射/IPC、失效句柄、销毁后旧引用、重叠/越界/未对齐映射均返回确定性 errno；
`test-aarch64` 曾因定时器全程开启观测到行序/退出身份竞态，后以“仅 spin 阶段启动
定时器”修复并保持两轮逐行一致（见报告）。宿主侧 `cosir/tests/a64_compat.rs` 对
参考流做确定性、语法与关键拒绝断言；这是模型测试，不替代 QEMU 证据。

## 5. 架构差异、未覆盖项与证据边界

**差异映照**：x86_64 启动由 bootloader 提供 `BootInfo`/页表/跳板，AArch64 由 QEMU
ELF 入口自建 BSS/向量表/页表并降级 EL2；x86 递送用 `int 0x80` + GDT/IDT/TSS/CR3，
AArch64 用 `svc #0` + VBAR/ESR/FAR/TTBR0/VBAR；x86 定时器与 SMP 路径不在本片，
AArch64 使用 GICv2 + EL1 物理定时器，单核且无 ASID、无 per-CPU 状态、无 SMP TLB
shootdown；x86 syscall ABI 含 out 元数据/cap 传递/Gate/配额，AArch64 仅实现上表
四类机制子集；AArch64 无 FP/SIMD 上下文保存，不覆盖浮点应用或带向量寄存器的探针。
**未覆盖**：完整应用/白名单/双 personality、动态链接、文件系统/VFS/设备/网络/
IOMMU/DMA/持久化、配额与审计容量、完整撤销域（Namespace/会话/请求）、透明恢复、
COW/共享内存/内存映射文件、多核/异构融合/实机板卡/非 QEMU 设备、性能门槛与
组织级独立复核；未新增 Lean 定理或 `REFINEMENT-PROOF`，现有 Lean 模型不覆盖本片
页表/调度实现。所有结论仅在上述冻结单核 QEMU 配置与 61 条观察范围内成立。

## 6. 变更规则与工件

修改机制语义（权限/错误码/调度顺序/观察语法/平台参数/定时器策略）必须先更新本
契约并重跑 `test-aarch64`、`cargo test --workspace`、`cargo xtask lint`、
AArch64 clippy 与文档检查；不得通过放宽参考行、跳过轮次或隐藏失败维持通过。
范围化报告为
[2026-12-22-stage7-7h-aarch64-mechanisms.md](../reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)；
源码入口：`arch/aarch64/{abi,ostd,kernel,entry,probe}`、`cosir/src/a64_compat.rs`、
`xtask/src/aarch64.rs`。
