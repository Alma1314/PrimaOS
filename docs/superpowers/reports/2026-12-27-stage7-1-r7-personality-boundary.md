---
id: report-stage7-1-r7-personality-boundary-20261227
kind: report
authority: scoped-boundary-audit-and-static-evidence
status: evidence-complete-review-pending
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R7 人格边界审计：POSIX/Linux 语义侵入内核与源码守卫（静态/宿主）

## 结论与范围

本报告对共享内核（`kernel/`、`hal/`）、x86_64 与 AArch64 平台内核、Gate 与 COSIR 做
R7 要求的静态边界审计：系统调用号、errno、路径和 `clone` 特例。结论分三层：

1. **已确认的宿主结果**：S6-X3 源码守卫已按 R7 加强（扩展 Linux 调用名集合、加入
   AArch64 中性层目录、新增跨层注入负例）；另加一个可复跑的边界审计脚本，对 156 个
   中性层源文件分类检查，未分类命中为 0。注入越层依赖的负例被两个检查器拒绝。
2. **审计裁决**：Gate 递送路径与 COSIR 不解释 Linux 调用号，也不选择 Linux errno；
   共享/平台内核没有 POSIX 文件系统路径策略，没有 Linux 调用号表。内核保留的
   `Errno` 负值编码、ELF 初始栈/`auxv` 键号、信号槽位与 wait 状态编码、有界线程/进程
   机制属于已登记原生 ABI 机制；库层（LibOS/C 适配器）负责 Linux 号、flags、结构布局
   与 errno 翻译。COSIR `a64_compat` 与 AArch64 内核中的 POSIX 命名 errno 常量是
   7-H 冻结观察契约的负值编码，不是人格分派。
3. **迁移实施（宿主与 lead QEMU 通过；守卫已收紧）**：lead 已授权并落盘 7.1-R 原生线程
   分叉迁移（提交 `4bca03a`）：`arch/x86_64/kernel/src/syscall.rs::clone_call` 只认原生
   `THREAD_FORK_*` 属性位，`SYS_CLONE=48` 不改号；Linux flags 校验与映射迁回用户态两处
   ——C 适配器 `libos/linux/c/prima_syscall.c::prima_clone` 与 musl patch
   `libos/linux/musl/patches/clone.s::__clone`（后者是审计时遗漏的第二个直接 trap 48
   的调用点，实施中发现并获 lead 授权修正）。契约见
   [原生线程分叉规格](../specs/2026-12-27-stage7-1-r7-native-thread-fork.md)。宿主检查通过，
   lead 在候选 `bd3b0f6` 上串行 QEMU 验证 R7 相关项通过；S6-X3 守卫已删除
   `clone_call`/`LEGACY_CLONE_FLAGS` 例外（隔离副本待 lead 合入），中性层 `CLONE_*`
   一律拒绝。R7 是否关闭与阶段/九轨勾选由 lead 与组织级复核决定，本文不勾选。

**性质边界**：本文是 harness 内的源码审计、宿主测试记录与 lead 串行 QEMU 结果的引用，
**不是组织级独立复核**；不勾选阶段 7、7.1 或任何九轨/七项退出条件，不修改契约正文、
阶段跟踪表、报告索引、生成目录、白名单或预算。本成员未直接运行 QEMU、
`cargo xtask lint`、`docs.py build/check`、Lean 或远端 CI；QEMU 结果引用 lead 在候选
`bd3b0f6` 的串行汇报，最终 lint/候选验证由 lead 执行。

## 基线与输入

- 代码基线：审计文件在 `0fa3510..HEAD`（`HEAD=05bea35`）之间无提交变化
  （`git log --oneline 0fa3510..HEAD -- arch/x86_64/kernel/src/syscall.rs prima-abi/src/lib.rs libos/linux`
  为空）；行号以 `HEAD=05bea35` 为准。写作期间共享工作树持续出现其他成员未提交改动
  （`arch/x86_64/kernel/src/{arena,frames,iommu,mem,sched,smp_runtime,quota}.rs`、
  `kernel/src/quota.rs`、`prima-user/src/{driver_recovery,lib}.rs`、
  `user/services/src/servicemgr.rs`、`libos/linux/src/linux_store.rs` 与
  `libos/linux/c/{prima_bulk.h,prima_syscall.c}`、Lean、`scripts/` 与各自报告），
  **不纳入**本报告证据；写作末段复跑守卫与审计仍为 0 未分类命中。
- 隔离验证副本：`git archive HEAD` 到 `/tmp/r7-boundary-base`，叠加本轨道三个文件后运行；
  overlay SHA-256：
  - `xtask/src/lint.rs` = `9510aa15707a3734414a70e4cae57f01b879c7c0705d1d23b8185445f5ca676a`
  - `scripts/stage7_r7_boundary_audit.py` = `7b6c50642c9d7b21a9b5d6811758fec60a06263d8c5180cd7728db32298a2c0e`
  - `scripts/test_stage7_r7_boundary_audit.py` = `0012b5cc22924d538cc10c82133c8ec90fa7f537e6fa5b050937e84fed11ddd7`
- 工具链：`cargo 1.100.0-nightly (495c385e2 2026-09-16)`、`rustc 1.100.0-nightly (923c95cdf 2026-09-16)`，
  `PATH` 前置 `$HOME/.elan/bin:/usr/lib/llvm-18/bin`。宿主测试未使用 `PRIMA_LINUX_ELF`；
  未构建或启动任何镜像。
- 参照契约与输入：[7.1 联合回归计划](../plans/2026-12-21-stage7-1-consolidation.md)、
  [阶段跟踪](../../authority/implementation-stages.md)、
  [阶段 7 范围裁决](../specs/2026-10-31-stage7-scope-decisions.md)、
  [阶段 6 出口签署（S6-X3 限定范围）](2026-12-18-stage6-exit-signoff.md)、
  [7-A 双人格白名单](2026-12-19-7a-dual-personality-isolation-whitelist.md)、
  [7-E 动态链接完成](2026-12-22-7e-dynamic-linking-completion.md)、
  [阶段 7 缺口审查](2026-12-26-stage7-gap-review.md)、
  [三处验收含义裁定](2026-12-27-stage7-contract-alignment.md)、
  [Haiku 借鉴边界](../specs/2026-12-27-haiku-architecture-adoption.md)、
  [7-H 冻结机制契约](../specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)、
  [核心保障计划（06 安全）](../plans/2026-12-25-core-assurance.md)、
  [D12 静态白名单](../compat/stage6-static-whitelist.md)、
  [阶段 5 兼容台账](../compat/compat-state.md)。

## 审查清单（位置、分支、通用机制、契约边界、裁决）

| # | 位置（HEAD 行号） | 人格专用分支或机制证据 | 通用机制替代/对应 | 契约边界 | 裁决 |
|---|---|---|---|---|---|
| 1 | `arch/x86_64/kernel/src/syscall.rs:2618-2698` `clone_call`；分发 `:5317-5318` | 原实现直接定义 11 个 Linux `CLONE_*` 位（0x100…0x100_0000），要求 `CLONE_VM\|CLONE_THREAD`，参数顺序按 Linux（S6-X3 登记偏差）；用户态有两处直接/间接使用：`libos/linux/c/prima_syscall.c::prima_clone`（Linux 56 号转发）与 `libos/linux/musl/patches/clone.s::__clone`（pthread_create/clone() 直接 trap 48） | 已迁移为原生线程分叉机制：保留“复制调用者现场、共享 root/信号归属、可选 TLS/父/子 tid 写出与 clear_tid”，第一参数改为 `THREAD_FORK_*` 原生属性位（1/2/4/8）；Linux flags 校验（掩码 `0x17d0f00`、必选 `VM\|THREAD=0x10100`、非法 `-22`）与映射留在两处用户态翻译点 | 原生线程分叉 ABI（`SYS_CLONE=48` 不改号）；见[原生线程分叉规格](../specs/2026-12-27-stage7-1-r7-native-thread-fork.md) | **迁移已落盘并通过宿主与 lead QEMU（`bd3b0f6`）；守卫已收紧，R7 关闭由 lead/组织复核决定** |
| 2 | `arch/x86_64/kernel/src/syscall.rs:316-337` `Errno`，`:339-342` `encode_errno`，`:353-368` `errno_name` | 数值取 Linux x86_64 errno（ENOENT=2、EAGAIN=11、EACCES=13、EFAULT=14、EEXIST=17、ENOTDIR=20、EINVAL=22、ENOSPC=28、ENOSYS=38、EINTR=4、ECHILD=10、ENOEXEC=8）；内核内部无按人格选 errno 的分支 | 统一负 errno 二补码错误编码（内核与原生运行时 `prima-runtime/src/error.rs`、`prima-abi` 共享）；用户态 Linux 号/errno 翻译在 C 适配器与 `libos/linux` | 共享原生 ABI 错误编码（profile v0 / 7-H §3 冻结）；错误名与 Linux 同名只为兼容数值，不是“内核选择 Linux errno” | **保留机制**；建议在原生 ABI 契约中明写“负值即共享错误 ABI，Linux errno 归属 LibOS” |
| 3 | `arch/x86_64/kernel/src/exec.rs:25-35,325-485`；`prima-abi/src/lib.rs:405-470` `auxv` | 初始栈 `argc/argv/envp/auxv` 布局、16 字节对齐、`AT_PHDR…AT_EXECFN` 键号与 Linux x86_64 `asm/auxvec.h` 一致；`AT_RANDOM=25` 为公开常量 | 通用 ELF64 exec 初始栈 ABI：内核只按常量写入键值，不解释键含义；两条装载路径（内核 exec 与 servicemgr C 装载）共用 `prima_abi::auxv`，避免各自字面量漂移 | `prima-abi/src/lib.rs:413-414` 明记“ELF 装载 ABI 事实，不是内核的 Linux 语义（S6-X3）”；D13 规定 `AT_RANDOM` 非熵/非安全承诺 | **保留机制（契约已注明）**；不新增内核 Linux 语义 |
| 4 | `arch/x86_64/kernel/src/signal.rs:6-14`；`syscall.rs:2179-2208` `signal_call`、`:2211-2219` `sigaction_call`、`:2291-2440` `upcall_control`、`:1517-1541` `wait4_call`；`sched.rs:700-708` `wait_status_bytes` | 信号槽 1..31，`sig==9` 无条件终止；`upcall_control` 动作位为本项目自定义值（`NO_DEFER=1/RESET_ACTION=2/RESTART=4/IGNORE_DEFAULT=8/WITH_INFO=16/IPC_RESTART_IN_USER=32`，非 Linux `SA_*` 值）；`wait4` 选项位 0=WNOHANG；wait 状态按 POSIX 形式编码（`exit<<8` / `sig&0x7f`） | 有界原生 process/thread/signal/wait 机制：进程/线程归属、信号槽路由、等待与状态写回；Linux `rt_sigaction` 结构布局与号段由 C 适配器/用户态翻译，clone flags 翻译见 #1 两个用户态点；Gate 路径另行拦截，不进入本机制 | 阶段 5 原生 ABI 子集（`compat-state.md` §5–§9、W4/W6/W8/W9）；POSIX 形状的槽号/状态编码为冻结原生子集，不是 Linux 系统调用分派 | **保留机制**；不作为新增人格分支 |
| 5 | `arch/x86_64/kernel/src/syscall.rs:5157-5164` `serve`；`gate.rs:1-8,210-380`；`gate_audit.rs` | 被 Gate 绑定的客户端在一切原生号之前被拦截；内核只搬运不透明 `number`/6 参数与不透明结果，不比较调用号、不选 Linux errno；`gate_errno` 只把 Gate 内部错误映射到原生 `Errno` | 通用 Gate 递送与审计机制；Linux 号/参数解释与 `-ENOSYS` 产生在用户态 `libos/linux/src/entry.rs`、`linux.rs` | S6-X3 限定范围（Gate 递送路径无新增 Linux 对象/系统调用语义）；S6-X4 以原号/参数/cookie/结果审计 | **无人格分支（干净）** |
| 6 | `kernel/src/gate.rs:1-76`（共享 Gate 状态与错误）；`kernel/src/{handle,rights,quota,sched,tlb,namespace}.rs`；`hal/src/*` | 无 Linux 号、errno 名、绝对路径或 `CLONE_*`；共享 Gate `Error` 为 `Denied/Capacity/Busy/Stale/AuditFull`；`namespace` 的 `.`/`..` 保留分量是 COSIR §3.1 通用 `Path` 语法 | 通用能力/队列/路径数据类型；`encode_errno` 仅出现在平台分发层，共享层不选 errno | 共享内核机制不识别 OS personality | **干净（无分支）** |
| 7 | `cosir/src/a64_compat.rs:1-42`（`ENOENT=-2`、`EAGAIN=-11`、`EACCES=-13`、`EFAULT=-14`、`EINVAL=-22`、`ENOSPC=-28`） | 宿主机 7-H COMPAT-TEST 参考模型用 POSIX 命名常量表达负 errno 观察值；模块自述“不是 POSIX/Linux 兼容模型”；无调用号分派、路径或 clone | 模型只对齐 7-H 冻结观察编码（负 errno 二补码）与共享原生错误数值；符号名来自 7-H 契约文本 | 7-H 契约 `2026-12-22-stage7-7h-aarch64-mechanisms.md` §3 冻结 `ENOENT=-2…ENOSPC=-28` 观察；改名或重编码须重审 7-H 契约 | **接受（7-H 冻结观察编码）**；标注为契约边界，不是 Linux 人格策略；不在 7.1 范围改名 |
| 8 | `arch/aarch64/abi/src/lib.rs:28-34`；`arch/aarch64/kernel/src/kernel.rs` | 与 #7 相同的 POSIX 命名 errno 常量；调用号为与 `prima-abi` 相同的原生调用号段及本地 `SYS_A64_REPORT=1001`；无 Linux 号、路径、clone | 7-H 本地机制 ABI；负 errno 与共享原生错误编码一致 | 7-H 冻结契约；S6-X3 守卫已扩展扫描 AArch64 中性层 | **接受（7-H 冻结编码）**；无人格分支 |
| 9 | `prima-abi/src/lib.rs:180-383,526-628` 调用号账本；`program_contract.rs:1-7` | 原生调用号 1..102（D17 冻结测试）+ `SYS_A64_REPORT` 不在 prima-abi；无 Linux 号/errno 表；`POSIX_STATIC=1` 仅为用户程序 ELF note 自声明 | 原生 syscall 账本与用户程序声明；`program_contract` 自述“不授予权限、不创建内核 persona”，由宿主工具与用户侧装载器校验 | D17 账本冻结；`SYS_CLONE=48` 名称/号保留，但其语义归属见 #1 | **干净**；#1 迁移不应改号，只换属性位编码 |
| 10 | `arch/x86_64/runtime/src/lib.rs:1-56`；`arch/x86_64/ostd/src/entry.rs` | 用户态 syscall 递送仅 `syscall` 指令与 CPL 检查；`int 0x80`/`syscall` 入口与硬件向量为体系结构机制，无调用号表 | 通用入口/现场帧机制 | S6-X3 扫描包含 `runtime` 与 `ostd` | **干净（无分支）** |
| 11 | `prima-runtime/src/protocol.rs:637-663` | `SERVICE_FILE_*` 状态常量数值取 Linux x86_64 errno（注释称 profile v0 冻结）；位于共享用户态服务协议 crate，不在内核/Gate/COSIR | 共享服务协议状态码；人格到 errno 的映射在用户态客户端/服务边界完成；内核不解释这些值 | profile v0 冻结的线协议数值；改值需协议契约修订 | **相邻观察（非内核）**：不作 R7 内核入侵项；若未来发协议 v2，可改中性命名并保留数值 |
| 12 | `prima-runtime/src/vfs.rs:164-189,956,1094,1162` | 共享 VFS 返回中性 `VfsError`，注释引用 Linux 行为（尾随 `/`、同路径 rename）；`TooManyOpen` 由 personality 选 errno/status；无内核 errno 分派 | 用户态共享 VFS 逻辑；映射由人格层选择 | 用户态共享服务层，不在 R7 内核四层范围 | **相邻观察（非内核）**；不作为内核人格分支 |
| 13 | `kernel/src/namespace.rs:22-100,358-368`；`arch/x86_64/kernel/src/bootstrap.rs:15551,15557,16275,17125,17169,17206,17312`；`arch/x86_64/kernel/src/user.rs:380` | 仅出现通用 Namespace `Path` 测试夹具（`/a`、`a/../b`、`mnt/sub`、`lib/x` 等），无 `/proc`、`/dev`、`/tmp`、`/shared` 等 POSIX 文件系统路径策略 | 通用路径语法与测试夹具 | COSIR §3.1 `Path`；测试代码 | **干净（无路径策略）** |
| 14 | `arch/x86_64/kernel/src/exec.rs:918-919` | 忽略测试 `plan_accepts_operator_supplied_static_linux_elf` 仅用 `PRIMA_ELF_SAMPLE` 验证通用 ELF 装载器 | 通用 ELF64 计划/装载 | 测试代码；不增加运行时分支 | **干净** |
| 15 | `xtask/src/lint.rs` 与 `scripts/stage7_r7_boundary_audit.py`（见下） | 守卫自身是回归护栏，不是人格实现 | 见「检查器改动与负例」 | S6-X3 窄口径源码守卫；R7 加强并删除 clone 例外，但不外推为形式化证明 | **已加强并收紧（无 clone 例外）** |

**路径审查方法**：边界扫描脚本提取非注释的字符串字面量，匹配绝对或含 `/` 的路径形状；
中性层基线仅剩 Namespace/协议测试夹具与 `#[path]`/`include_bytes!` 构建路径（脚本已排除
后者），无生产代码 POSIX 路径。

## 人格策略迁回 LibOS：已实施迁移（宿主与 lead QEMU 已复验）

只涉及 #1 一个真实人格专用分支；#2–#4 是通用原生机制，只需保留边界说明，不迁移。
lead 于 2026-12-27 裁决同意方向（R4 提交后放行），授权本成员在 lead 监督下修改
`arch/x86_64/kernel/src/syscall.rs`、`prima-abi/src/lib.rs`、
`libos/linux/c/{prima_abi.h,prima_syscall.c}`；实施中发现 `libos/linux/musl/patches/clone.s::__clone`
也是直接 trap 48 的用户态调用点，lead 再次授权纳入本次迁移。契约正文见
[原生线程分叉规格](../specs/2026-12-27-stage7-1-r7-native-thread-fork.md)。以下是设计、
实施差异、宿主证据、lead 串行 QEMU 结果与守卫收紧验证。

### 通用契约建议（原生线程分叉机制）

> 系统调用 48 保持 `SYS_CLONE` 名称与号（D17 账本不变），语义为**原生线程分叉**：把调用者
> 保存的用户现场复制为调用者进程的新线程，共享调用者的 root 与信号归属；`rsp` 置为参数
> 1（新栈顶），子线程返回 `rax=0`。参数 0 为原生属性位图，仅定义：`THREAD_FORK_SET_TLS`
> （用参数 4 作 FS 基址，须 <2^47）、`THREAD_FORK_WRITE_PARENT_TID`（向参数 2 写子任务 id）、
> `THREAD_FORK_WRITE_CHILD_TID`（向参数 3 写子任务 id）、`THREAD_FORK_CLEAR_CHILD_TID`
> （把参数 3 登记为线程退出的 clear_tid 字）。未知位返回 `EINVAL`。内核不得出现 Linux
> `CLONE_*` 名或位值，不选择 Linux 专属 errno。Linux `clone` flags 的解释、允许组合与
> 拒绝码属于 LibOS/C 适配器策略；被 Gate 绑定的 Linux 客户端经用户态 Gate Task 线程路径
> 处理，不调用该系统调用。

### 内核补丁草图（`arch/x86_64/kernel/src/syscall.rs`，已按授权实施）

```rust
// 替换 clone_call：删除 11 个 CLONE_* 常量与 VM|THREAD 必选检查；
const THREAD_FORK_SET_TLS: u64 = 1 << 0;
const THREAD_FORK_WRITE_PARENT_TID: u64 = 1 << 1;
const THREAD_FORK_WRITE_CHILD_TID: u64 = 1 << 2;
const THREAD_FORK_CLEAR_CHILD_TID: u64 = 1 << 3;
const THREAD_FORK_ALLOWED: u64 = THREAD_FORK_SET_TLS
    | THREAD_FORK_WRITE_PARENT_TID
    | THREAD_FORK_WRITE_CHILD_TID
    | THREAD_FORK_CLEAR_CHILD_TID;
if attrs & !THREAD_FORK_ALLOWED != 0 { return encode_errno(Errno::Invalid); }
// 其余创建、TLS、prepare_wait_status、set_clear_child_tid、写 tid 的逻辑按 attrs 位保持；
// 删除与 Linux 参数顺序的注释，改述为原生属性；行为对用户态两处调用点（C 适配器与 musl clone.s）等价。
```

### LibOS/用户态适配层改动（`libos/linux`，已按授权实施）

- `prima-abi/src/lib.rs`：在 `pub mod syscall` 新增 `THREAD_FORK_{SET_TLS=1,WRITE_PARENT_TID=2,WRITE_CHILD_TID=4,CLEAR_CHILD_TID=8}`
  与冻结值测试；`SYS_CLONE` 注释改为原生线程分叉（不再写“Linux `clone` 语义”）。
- `libos/linux/c/prima_abi.h`：新增 `PRIMA_THREAD_FORK_*` 宏（同值）。
- `libos/linux/c/prima_syscall.c`：把 `prima_linux_flags_to_prima` 拆为
  `prima_linux_clone_flags_allowed(flags)`（允许掩码同 `0x17d0f00`、要求 `VM|THREAD`，
  空栈在 `prima_clone` 拒绝，返回 `-EINVAL`）与 `prima_linux_thread_fork_attrs(flags)`
  映射（`SETTLS→1`、`PARENT_SETTID→2`、`CHILD_SETTID→4`、`CHILD_CLEARTID→8`）；
  全零 attrs 是合法组合，不作为失败条件；`prima_clone` 以 attrs 作为 `PRIMA_SYS_CLONE`
  参数 0，保留父/子 tid 写出的适配层逻辑。
- `libos/linux/musl/patches/clone.s`：`__clone` 在 trap 48 前校验 Linux flags
  （允许掩码 `0x17d0f00`、要求 `VM|THREAD=0x10100`，否则返回 `-22`）并映射同一四个位到
  attrs 1/2/4/8；仍只 `mov $48,%al; syscall`，`build.py audit_disassembly` 仍见
  `clone.lo:[48]`；patch 文件名/锁文件不变，musl 缓存按内容变化自动重建（生成物在
  ignored `target/`）。
- **调用点更正**（旧文本误称唯一调用者）：`SYS_CLONE` 有两个用户态调用点 ——
  `libos/linux/c/prima_syscall.c::prima_clone`（Linux 56 号转发路径）与
  `libos/linux/musl/patches/clone.s::__clone`（musl `pthread_create`/`clone()` 直接
  trap 48）；`libos/linux/src/linux_thread.rs:1` 自述 Gate 路径不使用原生 clone 适配器，
  因此不触碰 Gate Linux 人格路径。
- 已收紧 S6-X3 守卫：删除 `LEGACY_CLONE_FLAGS` 与 `clone_call` 例外（`personality_hits`
  不再接受适配器参数），`CLONE_*` 在中性层一律拒绝；审计脚本删除
  `clone-adapter-scope` 分类并归零。

### 迁移实现与宿主证据（隔离基线 `3e79bdd` + 5 文件 overlay）

收紧守卫验证副本以 `git archive bd3b0f6` 为基线（迁移已含于 `4bca03a`，QEMU 通过于
`bd3b0f6`），叠加 3 个 overlay 文件：`xtask/src/lint.rs` =
`6084c5a640639801d0706343c0bdf2f9b29e9a280092e9e11a23021b642a9342`、
`scripts/stage7_r7_boundary_audit.py` =
`ffbad5e0df3f7526d1fdd4f8189328bcb5cbafc472503756438a702d218d58e1`、
`scripts/test_stage7_r7_boundary_audit.py` =
`a1de0873bedc87246acb94642598c7b58f0c1719d5d9151403a1b0ca761c6cb7`；隔离
`CARGO_TARGET_DIR=/tmp/r7-tighten-target` 下见下表收紧后三行。

隔离副本 `/tmp/r7-migration-base` 由 `git archive 3e79bdd` 加 5 个改动文件构成，SHA-256：
`syscall.rs`=`e240b45bfe82273ba0fda7d64e616c70ed18eeca77905f0317dbc589fa547e82`、
`prima-abi/src/lib.rs`=`848768e952c4623eb0caef51dea332303052f30420e715be4272716d237b9ae4`、
`prima_abi.h`=`adc91fffc62367e2961dd4ead27d542cbec65cc0682c6242e1720683ddb0cd12`、
`prima_syscall.c`=`4d700165a4083d188f5a1b131fd06ae7cf7baa0dbd7e025c6e3c8b51f40f7a77`、
`clone.s`=`17d493d4e2024aee5f753324bb3e58dacb20a82ce72748bacd0347780ab0c211`。
共享工作树同期有他人未提交 `bootstrap.rs` 改动导致根 x86_64 全 workspace 编译失败（与本迁移
无关）；以下结果均来自隔离副本（同一 `CARGO_TARGET_DIR=/tmp/r7-migration-target`）或未受影响的
宿主检查。

| 命令 | 退出/结果 | 证据范围 |
|---|---|---|
| `cargo test --locked -p prima-abi`（隔离） | 0；10 passed | host（ABI 常量/账本） |
| `cargo test --locked -p prima-runtime`（隔离） | 0；8 passed（5+3） | host |
| `cargo test --locked -p prima-linux --lib`（隔离） | 0；24 passed | host |
| `cargo test --locked -p prima-linux --test recovery_client --offline`（隔离） | 0；12 passed | host |
| `cargo test --locked -p xtask --no-default-features --lib`（隔离 `bd3b0f6` + 收紧守卫/审计 overlay） | 0；18 passed（含 `clone_call` 内 `CLONE_VM` 仍拒绝的负例） | host |
| `python3 scripts/test_stage7_r7_boundary_audit.py`（隔离） | 0；5 tests OK，`SELFTEST PASS cases=13` | host（收紧后审计） |
| `python3 scripts/stage7_r7_boundary_audit.py`（隔离） | 0；`R7 BOUNDARY files=156 findings=0 classified={'path-literal': 54, 'errno-symbol': 118}`（`clone-adapter-scope` 已删除） | host（收紧后审计） |
| `cargo test --locked --workspace`（隔离根工作区） | 0（各 crate 汇总含 247/167/110/97/43/39/35/24/20/18/12/11/10… passed，0 failed） | host |
| `cargo test --locked --workspace --manifest-path …/arch/x86_64/Cargo.toml`（隔离） | 0（kernel lib 642 passed、1 ignored；entry/probe 等 45/5/4/2 passed；0 failed） | host |
| `(arch/x86_64) cargo build --locked -p prima-x86_64-entry --target x86_64-unknown-none`（隔离） | 0（裸机内核构建） | 宿主交叉构建 |
| `cargo check --locked --manifest-path …/arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-runtime`（隔离） | 0（含 `percpu-sched` 分支编译；单试 `percpu-sched` 因既有 `smp-ap` 门控失败，与本迁移无关） | 宿主交叉检查 |
| `python3 libos/linux/musl/build.py`（工作树，patch 内容变化触发重建） | 0；`PASS musl static sysroot (jobs=2)`，内含 `audit_archive`（`clone.lo:[48]`） | host（musl 锁定构建） |
| `python3 libos/linux/musl/build.py --check` | 0；`PASS musl locked snapshot and archive; cache=hit` | host（缓存/审计） |
| `cd libos/linux/musl && python3 test_port.py` | 0；7 tests OK（含 `test_adapter.c` 用 `cc -Wall -Wextra -Werror` 编译并运行） | host（C 适配器） |
| 自写 `/tmp` C harness 包含 `prima_syscall.c` | 编译/运行退出 0：拒绝 0/仅 VM/仅 THREAD/未知位；全允许位映射到 1/2/4/8、仅 VM|THREAD 映射为全零 | host（适配器映射） |
| `clang --target=x86_64-unknown-none -c clone.s` + 链接主程序调用 | 汇编退出 0；host 运行退出 0：`flags=0`、仅 VM、仅 THREAD、含未知位均返回 `-22` | host（asm 负例） |
| 对 `objdump -d target/musl-build/obj/src/thread/x86_64/clone.lo` 检查 | 反汇编与预期一致（校验掩码/映射/`mov $0x30,%al`+`syscall`） | host（静态检查） |

### lead 串行 QEMU 结果（候选 `bd3b0f6`）与复现命令

lead 在迁移提交 `4bca03a` 之后的候选 `bd3b0f6` 上串行执行并汇报：默认 BIOS 全套
36 程序/72 轮（含 W4 pthread）、`test-rust` R1/R2、`test-linux`（两轮，含
pthread/fork_exec/syscall_matrix）、`test-linux-proxy`、`test-linux-dyn` 均退出 0。
这些 QEMU 结果由 lead 执行并引用其汇报，本成员未自行运行 QEMU；原始日志由 lead
保留，以下命令与断言用于复现：

```sh
# 1) 默认 test：含 W4 pthread 与全部冻结 C/POSIX 用例（36 程序/72 轮 + 21 Linux 参考）
cargo run -q -p xtask -- test
# 断言：PASS qemu bios run=1/run=2；W4 两轮通过（musl clone 路由/start/join）；无 FAIL 行

# 2) 原生自举（无 POSIX）
cargo run -q -p xtask -- test-rust R1
cargo run -q -p xtask -- test-rust R2
# 断言：RUST|core=1;alloc=1;std=0;native=1;pal=0|ok=1 与 ...std=1;native=1;pal=1|ok=1 两轮逐字节

# 3) D12 八成员差分 + ENOSYS/一次性终结（11 例含 6 applet + P1/P2 探针 + M3/M4）
PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox \
  cargo run -q -p xtask --features linux-probe -- test-linux
# 断言：PASS S6REF cases=11 pinned_guest=1 same_elf=1；
#       两轮 PASS S6LINUX round=1/2 ... stdout=1 stderr=1 exit=1 audit=1；
#       每例 S6NOSYS -38 与 S6AUDIT 一一对应、S6COUNTS 守恒（无 FAIL/panic/超时）

# 4) 双人格代理与动态链接（Gate Linux 路径不被 clone 迁移影响）
PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox \
  cargo run -q -p xtask --features linux-proxy-lean -- test-linux-proxy
PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox \
  cargo run -q -p xtask --features linux-proxy-lean -- test-abi-isolation
PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox \
  cargo run -q -p xtask --features linux-proxy-lean -- test-abi-whitelist
PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox \
  cargo run -q -p xtask --features linux-probe -- test-linux-dyn
# 断言：既有 7 反例/proxy 事件（S7PROXY … negatives=7）、S7ISOLATION quota=1 fault=1 runs=2、
#       S7WHITELIST … runs=2、7ELINUX whitelist=1 dynamic_elf=1 ldso=1 tls=1 negatives=4 retry=1 host_match=1

# 5) 可选：门控内核回归与静态 lint
cargo run -q -p xtask --features linux-probe -- test-gate   # 如与 Gate 路径一并复验
cargo xtask lint
```

注意：musl patch 内容变化后，`cargo xtask test/build` 会触发 `target/musl-prefix` 重建；
这是内容寻址缓存行为，生成物不入 Git，提交前需确认 `git status` 只有 5 个源文件与文档。
保留任一失败轮次；QEMU 通过后已收紧 S6-X3 守卫，脚本/测试/报告在隔离副本更新后由 lead
合入并做最终候选 lint/验证。

## 检查器改动与负例（已落盘于本轨道 owned 文件）

- `xtask/src/lint.rs`（`personality_hits` / `check_personality_boundary`）：
  - 新增 `PERSONALITY_DIRS`（18 个目录），在原 S6-X3 目录外加入
    `arch/aarch64/{abi,kernel,ostd,entry,probe}/src`，使第二架构平台内核同样受源码守卫。
  - `LINUX_CALLS` 由 14 个扩展到 104 个 Linux 调用名（`SYS_EXECVE`、`SYS_GETDENTS64`、
    `SYS_STATX`、`SYS_EPOLL_WAIT` 等）；保留与原生账本同名的 `SYS_CLONE`/`SYS_WAIT4`
    为合法原生名（新增测试断言）。未放宽任何既有规则或例外。
  - 新增宿主测试 `personality_boundary_scan_rejects_injected_cross_layer_sources`：在临时
    目录构造与真实扫描相同的目录树，分别注入 `__NR_read`、`linux_errno`、`CLONE_VM`
    （含 `arch/x86_64/kernel/src/syscall.rs` 内原适配器位置）、`SYS_OPENAT`（COSIR）、
    `FUTEX_WAIT`（runtime）与 AArch64 中性层依赖，断言 `check_personality_boundary` 返回
    `S6-X3 personality policy` 错误；移除注入后通过。R7 迁移后 `personality_hits` 不再
    接受 `native_clone_adapter` 参数，`clone_call` 例外已删除，守卫输出改为
    `PASS S6-X3 personality boundary`。
  - 既有测试同步断言 `SYS_EXECVE`/`SYS_GETDENTS64`/`SYS_OPENAT`/`SYS_EPOLL_WAIT` 被拒，
    `fn clone_call(` 内的 `CLONE_VM` 也被拒，原生同名 `SYS_CLONE`/`SYS_WAIT4` 仍允许。
- `scripts/stage7_r7_boundary_audit.py`（新）：按 R7 四类（Linux 调用号/clone、errno 符号、
  路径字面量、`linux*{syscall,errno,dispatch}`）扫描同一 18 个中性目录；显式列出
  契约边界分类（7-H 冻结 errno 文件、Namespace/协议测试夹具），`CLONE_*` 一律拒绝，
  `clone-adapter-scope` 分类已删除；未分类命中退出 1。`--self-test` 对 13 个合成正反例
  （含跨层注入与 `clone_call` 内 `CLONE_VM` 拒绝）判定。
- `scripts/test_stage7_r7_boundary_audit.py`（新）：5 项 `unittest`，含真实仓库零未分类命中、
  各类越层注入被拒（含 `syscall.rs::clone_call`）、7-H 冻结 errno 边界仍分类、中性构造
  （原生 `SYS_CLONE`/`SYS_WAIT4`、Gate 不透明号、`#[path]` 属性）不误报。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `git log -2 --oneline`、`git status --short`、`git log --oneline 0fa3510..HEAD -- <audited>` | 本次 | 基线 `05bea35`；审计文件自 `0fa3510` 无改动；工作树含他人未提交改动（列出，不纳入） | 版本/工作树 |
| `cargo test -p xtask --no-default-features --lib`（共享工作树） | 本次 | 退出 0，18 passed（新增注入负例在内） | host（当前工作树） |
| 同上，在 `/tmp/r7-boundary-base`（`git archive HEAD` + 三文件 overlay，sha256 见上） | 本次 | 退出 0，18 passed | host（隔离基线） |
| `python3 scripts/test_stage7_r7_boundary_audit.py`（工作树与隔离副本） | 本次 | 各退出 0，5 tests OK，含 `SELFTEST PASS cases=13` | host（静态扫描） |
| `python3 scripts/stage7_r7_boundary_audit.py`（工作树与隔离副本） | 本次 | 退出 0：`R7 BOUNDARY files=156 findings=0 classified={'path-literal': 54, 'clone-adapter-scope': 34, 'errno-symbol': 118}`（初版）；收紧后隔离副本：`classified={'path-literal': 54, 'errno-symbol': 118}` | host（静态扫描） |
| `rustfmt --edition 2024 --check xtask/src/lint.rs` | 本次 | 退出 0 | 格式（仅 owned 文件） |
| `cargo clippy -p xtask --no-default-features --lib -- -D warnings` | 本次 | 退出 0 | host 静态检查（仅 owned 模块） |
| `python3 scripts/docs.py self-test` | 本次 | 退出 0：PASS | 文档自测（未运行 build/check） |
| QEMU（`test`/`test-rust`/`test-linux`/`test-linux-proxy`/`test-linux-dyn` 等） | lead 串行候选 `bd3b0f6` 汇报通过（见上「lead 串行 QEMU 结果」） | 由 lead 执行；本成员未运行 | 引用 lead QEMU 证据 |
| `cargo xtask lint`、Lean、`docs.py build/check` | **未运行**（本成员） | 由 lead 最终候选执行 | 无新机器证据 |

日志保存在 `/tmp/r7-*.log`（不入库）。

### 交 lead 的建议命令（串行，保留失败轮次）

| R7 检查项 | 建议命令 | 判据/说明 |
|---|---|---|
| S6-X3 源码守卫（加强版，无 clone 例外） | `cargo xtask lint` | 输出 `PASS S6-X3 personality boundary`；同时覆盖 AArch64 中性层 |
| 越层依赖负例（宿主） | `cargo test -p xtask --no-default-features --lib lint::tests::personality_boundary_scan_rejects_injected_cross_layer_sources` 与 `python3 scripts/test_stage7_r7_boundary_audit.py` | 注入的 5+10 类越层依赖被拒且临时树清理后通过 |
| 全量边界审计 | `python3 scripts/stage7_r7_boundary_audit.py` | `findings=0`；`clone-adapter-scope` 分类已删除，仅剩 7-H `errno-symbol` 与测试夹具 `path-literal` |
| 无 POSIX 原生自举 | `cargo run -q -p xtask -- test-rust R1`；`cargo run -q -p xtask -- test-rust R2` | 原生 persona（`NATIVE`/adapter 0），无 musl/POSIX 适配；`RUST\|core=1;alloc=1;std=0;native=1;pal=0\|ok=1` 与 `std=1;native=1;pal=1` |
| 冻结 POSIX 用例 | `cargo run -q -p xtask -- test`（可选单项 `test-echo`/`test-vfs`/`test-process`） | 36 程序/72 轮、21 组 Linux 参考；保留 E1–E6/C1/L1–L3 各自退出码与输出字节 |
| D12 八成员差分 | `PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux` | `S6REF cases=11 pinned_guest=1 same_elf=1` 与两轮 `S6LINUX round=… stdout=1 stderr=1 exit=1 audit=1` |
| 未支持调用 ENOSYS/一次性终结 | 同上（`xtask/src/stage6.rs::parse_prima_cases`） | 每例 `S6NOSYS` 原号/`-38` 与 `S6AUDIT` 一一对应，`S6COUNTS` 满足 `trapped=Σ其余终态`、`delivered=requests`、`aborted=unsupported`、`orphaned=0`；缺失/重复/篡改审计行判失败 |
| 7-A 双白名单与代理回归 | `cargo run -q -p xtask --features linux-proxy-lean -- test-abi-isolation`、`test-abi-whitelist`、`test-linux-proxy` | 既有两个白名单与七反例；确认 Gate Linux 路径不受 clone 迁移影响 |
| 宿主全集 | `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`python3 scripts/check_workspaces.py` | 由 lead 串行 |

## 失败、反例与限制

- **本地测试首次失败（已修，保留过程）**：新增注入测试首跑在“适配器外 `CLONE_VM`”用例
  失败，原因是断言错误信息包含 `injected.rs`，而该用例文件名为 `other.rs`；改为断言
  实际注入文件名后通过。产品行为与检查器判定未变。
- **克隆迁移状态（保留发现过程）**：初版审计报称唯一 `SYS_CLONE` 调用者是
  `libos/linux/c/prima_syscall.c`，实施时发现 `libos/linux/musl/patches/clone.s::__clone`
  也直接 `mov $48,%al; syscall` 并把 Linux flags 传入（pthread_create/clone() 路径）；
  若只改 C 适配器与内核，W4 pthread 会收到 `EINVAL`。已向 lead 报告并获得补充授权，
  在 clone.s 增加同样的 flags 校验/映射（仍只 trap 48）；本报告与规格已更正调用点为
  两处。宿主检查（含 musl 重建与 `audit_archive`、`test_port.py`、隔离全 workspace、
  C 与汇编负例）通过；lead 在候选 `bd3b0f6` 上串行 QEMU 验证 R7 相关项通过（默认 BIOS
  36 程序/72 轮含 W4 pthread、`test-rust` R1/R2、`test-linux` 两轮、`test-linux-proxy`、
  `test-linux-dyn` 退出 0）。QEMU 验证后 S6-X3 守卫已删除 `clone_call` 例外（隔离副本
  待 lead 合入）；R7 是否关闭由 lead/组织级复核决定，不在本报告勾选。
- **宿主检查过程中的两处非迁移失败**：共享工作树因他人未提交 `bootstrap.rs` 改动使
  x86_64 全 workspace 编译失败（隔离副本通过，见「迁移实现与宿主证据」）；单试
  `--features percpu-sched` 因既有 `smp-ap` 特性门控缺 `crate::smp` 失败，改
  `--features smp-runtime` 检查通过，与本迁移无关。
- **守卫范围限制**：S6-X3 守卫与边界脚本是 token/字面量级静态检查，不是形式化证明：
  不识别纯数字分派表（如 `match nr { 0 => …, 1 => … }`）、宏展开生成的名字、extern/
  FFI 绑定的外部符号或运行时动态构造；`--self-test` 仅证明已列类的正反例。AArch64 覆盖
  `abi/kernel/ostd/entry/probe` 五个 role 的 `src`；其他文件或测试夹具不在扫描范围。
- **7-H errno 命名**：COSIR `a64_compat` 与 AArch64 内核中的 POSIX 命名常量由 7-H 冻结
  契约规定；若要求中性命名须重审 7-H 契约（不在 7.1 范围）。共享 `prima-runtime` 的
  `SERVICE_FILE_*` 冻结数值属用户态协议，未改动。
- **未运行项**：本成员没有直接运行 QEMU、`cargo xtask lint`、Lean、远端 CI 或
  `docs.py build/check` 证据；QEMU 结果引用 lead 串行汇报（候选 `bd3b0f6`），最终 lint
  与候选验证由 lead 执行；不替代真实运行或组织级独立复核。
- **Haiku 借鉴边界（按 lead 口径）**：[Haiku 架构借鉴评估](../specs/2026-12-27-haiku-architecture-adoption.md)
  中 `libroot` 混用 POSIX/BeOS 与 `runtime_loader` 私有 `_kern_*` 仅作为人格与信任边界
  反例；装载器阶段顺序仅对照 7-E 已有有界 ABI。本报告不扩大动态链接、符号版本、`dlopen`
  或白名单，不改变 D12/S6-X3，不新增 7.1 退出门槛。
- **流程限制**：本报告为 harness 内静态/宿主证据，不是组织级独立复核；共享工作树包含
  他人未提交改动，隔离副本仅验证本轨道 overlay，不能代表合并后整套通过。

## 阶段/profile 影响

- 不修改阶段 7、7.1 或九轨/七项退出条件与勾选，不更新
  `docs/authority/implementation-stages.md`、报告索引或生成目录（由 lead 登记）。
- D12 白名单/profile v0/v1、S6-X3 其他限定范围、D13 `AT_RANDOM`、D17 调用号账本保持
  不变；本地源码守卫仅加强（新增 AArch64 目录与 Linux 调用名，并删除已迁移的
  `clone_call` 例外，令中性层 `CLONE_*` 一律拒绝），未放宽或豁免既有规则。
- 新增可复跑脚本与宿主测试；是否接入 `scripts/ci.py` 由 lead/handoff 决定。

## 后继关系

承接[7.1 计划](../plans/2026-12-21-stage7-1-consolidation.md) R7 与[九轨缺口审查](2026-12-26-stage7-gap-review.md)
第 6 行（静态 Linux ELF 审查）及 [S6-X3 限定范围](2026-12-18-stage6-exit-signoff.md)；
迁移契约见[原生线程分叉规格](../specs/2026-12-27-stage7-1-r7-native-thread-fork.md)。
重审触发：`clone_call`/适配器/clone.s 迁移或收紧守卫变更、AArch64 或共享内核
出现新调用号/errno/path 标记、S6-X3 守卫或 D12/profile 契约改变、新人格或新动态装载
路径引入、组织级独立复核发现边界反例。
