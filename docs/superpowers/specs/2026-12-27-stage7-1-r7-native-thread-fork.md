---
id: spec-stage7-1-r7-native-thread-fork
kind: specification
authority: scoped-migration-contract
status: validated-with-limits
lifecycle: current
updated: 2026-12-27
---

# 7.1-R R7 原生线程分叉契约（SYS_CLONE = 48 人格策略迁回 LibOS）

## 问题与范围

本规格是[阶段 7.1 计划](../plans/2026-12-21-stage7-1-consolidation.md) R7
「POSIX/Linux 语义侵入内核」的迁移契约：把平台内核
`arch/x86_64/kernel/src/syscall.rs` 中 `clone_call` 对 Linux `CLONE_*` 位图和
Linux 参数顺序的解释迁回 LibOS/C 适配器，内核只保留通用的原生线程分叉机制。
R7 审计清单、证据与限制见
[人格边界审计报告](../reports/2026-12-27-stage7-1-r7-personality-boundary.md)；
S6-X3 的限定范围见[阶段 6 出口签署](../reports/2026-12-18-stage6-exit-signoff.md)。

**状态与效力**：本文件是 7.1-R 迁移契约，迁移已实施（提交 `4bca03a`；修改
`syscall.rs`、`prima-abi/src/lib.rs`、`libos/linux/c/prima_abi.h`、
`libos/linux/c/prima_syscall.c`、`libos/linux/musl/patches/clone.s`）并通过宿主检查
与 lead 串行 QEMU 验证（候选 `bd3b0f6`：默认 BIOS 36 程序/72 轮含 W4 pthread、
`test-rust` R1/R2、`test-linux`、`test-linux-proxy`、`test-linux-dyn` 均退出 0；
证据与限制见[人格边界审计报告](../reports/2026-12-27-stage7-1-r7-personality-boundary.md)）。
S6-X3 守卫已删除 `clone_call`/`LEGACY_CLONE_FLAGS` 例外。本文件不替代 lead 对 R7
关闭的裁决与组织级独立复核，也不修改 D17 调用号账本、D12 白名单、S6-X3 其他限定范围、
profile 或任何阶段退出条件。

**非目标**：不新增调用号、不改变 `SYS_THREAD_CREATE`/`SYS_THREAD_EXIT` 语义、不扩大
Linux 线程/信号/进程兼容范围、不改变被 Gate 绑定的 Linux 客户端路径（该路径使用
`libos/linux/src/linux_thread.rs` 的 Gate Task 线程模型，不调用本系统调用），也不新增
Linux `clone` 变体支持。

## 状态与决定

- 决策来源：team-lead 2026-12-27 对 R7 子片（提交 `517059b`）的裁决——同意方向与机制
  （保留原生线程分叉能力、`SYS_CLONE=48` 不改号、Linux `CLONE_*` 解码留在用户态），
  要求先落本契约文本，待 recovery 的 R4 子片提交后串行实施；实施中确认 musl
  `patches/clone.s::__clone` 是第二个直接 trap 48 的用户态调用点，lead 授权一并修改并
  更正调用点表述；契约正文由 lead 审阅落盘。lead 复核提交 `4bca03a` 后在候选
  `bd3b0f6` 上串行通过 R7 相关 QEMU 验证，并授权收紧 S6-X3 守卫。
- 关闭口径：R7 是否关闭、阶段 7/7.1 与九轨/七项勾选由 lead 与后续组织级复核决定；
  本文只记录迁移契约与已验证范围。
- 范围外：`SERVICE_FILE_*` 用户态协议状态码与 COSIR `a64_compat` 的 7-H 冻结 errno
  命名不属本契约。

## 成功与失败契约

### 调用与编号

- 保留 D17 账本 `SYS_CLONE = 48`，不重编号、不改名；该号语义为**原生线程分叉**，
  不再是 Linux `clone`。`prima-abi` 的 `NUMBERS` 台账与冻结号测试保持不变。
- 参数按原生 syscall 寄存器 ABI：`clone(attrs, stack_top, parent_tid, child_tid, tls)`；
  成功返回子任务 id（低 32 位有效），失败返回负 errno 二补码（既有原生错误编码）。

### 行为

- 把调用者保存的用户现场复制为新线程：与调用者同 Process/root，共享信号归属；
  子线程从返回点继续执行、`rax = 0`、`rsp = stack_top`。
- `attrs` 为原生属性位，唯一定义于 `prima-abi/src/lib.rs`（`prima-abi::syscall`）：
  - `THREAD_FORK_SET_TLS = 1 << 0`：用参数 `tls` 作为子线程 FS 基址；基址须为
    低半区规范地址（`< 2^47`），否则 `EINVAL`。未置位时子线程继承调用者 FS 基址。
  - `THREAD_FORK_WRITE_PARENT_TID = 1 << 1`：把子任务 id（u32）写入 `parent_tid`。
  - `THREAD_FORK_WRITE_CHILD_TID = 1 << 2`：把子任务 id（u32）写入 `child_tid`。
  - `THREAD_FORK_CLEAR_CHILD_TID = 1 << 3`：把 `child_tid` 登记为子线程退出时清零并
    唤醒的 clear_tid 字。
- 未知属性位返回 `EINVAL`，且在创建线程、写 tid 或修改状态之前拒绝（失败不改状态）。
- 对应 tid 指针为 0 时该写操作无效果；需要写出的指针在创建前做既有
  `prepare_wait_status` 预检，预检失败不创建线程。
- 线程/能力/地址空间资源不足返回既有 `ENOSPC`（创建失败）或 `EAGAIN`（写占位冲突）
  等原生错误；不新增 Linux 专属 errno 分支。
- 并发/生命周期沿用既有原生线程模型：子线程在创建成功后发布到调用者所在 CPU 调度
  队列；`CLONE_CHILD_CLEARTID` 等价效果由 `THREAD_FORK_CLEAR_CHILD_TID` 显式请求，
  沿用 `bootstrap::set_clear_child_tid` 与 `SYS_THREAD_CLEAR_TID` 退出路径。

### 人格边界

- Linux `clone` 的调用号、flags 解释、允许组合与拒绝码属于 LibOS 用户态策略，存在
  两个用户态翻译点：
  - `libos/linux/c/prima_syscall.c::prima_clone`（经 C 适配层转发的 Linux 56 号）：
    校验 Linux flags 后，将 `SETTLS/PARENT_SETTID/CHILD_SETTID/CHILD_CLEARTID`
    映射为原生 `THREAD_FORK_*` 属性位再调用 `PRIMA_SYS_CLONE`。
  - `libos/linux/musl/patches/clone.s::__clone`（musl `pthread_create`/`clone()` 直接
    trap 原生 48 的路径）：在 syscall 前校验 Linux flags（允许掩码 `0x17d0f00`，
    要求 `VM|THREAD=0x10100`，非法返回 `-EINVAL(-22)`）并将同样的四个位映射为
    `THREAD_FORK_*` 属性位；仍只 trap 48。
  仅被适配层策略性接受的 Linux `FS/FILES/SIGHAND/SYSVSEM/DETACHED` 位不再传入内核。
- 内核不得出现 Linux `CLONE_*` 名或位值（`0x100…0x100_0000`），不得按人格选择
  errno；Gate 绑定的 Linux 客户端经用户态 Gate Task 线程路径处理，不进入本系统调用。
- 迁移合入后，`prima-abi/src/lib.rs` 的 `SYS_CLONE` 文档注释改为原生线程分叉与
  `THREAD_FORK_*` 属性说明，不再写“Linux `clone` 语义”。

## 实现与跨层影响

- `prima-abi/src/lib.rs`：在 `pub mod syscall`（不进入 `syscall_numbers!` 台账）新增
  `THREAD_FORK_SET_TLS=1`、`THREAD_FORK_WRITE_PARENT_TID=2`、
  `THREAD_FORK_WRITE_CHILD_TID=4`、`THREAD_FORK_CLEAR_CHILD_TID=8`；更新 `SYS_CLONE`
  文档注释。`prima-abi.h` 同步 `PRIMA_THREAD_FORK_*` 宏（同值）。
- `arch/x86_64/kernel/src/syscall.rs::clone_call`：删除 11 个 `CLONE_*` 常量及
  `CLONE_VM|CLONE_THREAD` 必选检查；以 `THREAD_FORK_ALLOWED` 位掩码校验 `attrs`，
  其余线程创建、FS 基址、`prepare_wait_status`、`set_clear_child_tid` 与 tid 写出
  逻辑按新属性位保持。
- `libos/linux/c/prima_syscall.c`：把 `prima_linux_flags_to_prima` 拆为独立允许位
  与线程位校验（拒绝未知 flags、缺 `VM|THREAD`、空栈，返回 `-EINVAL`）及
  `prima_linux_thread_fork_attrs(flags)` 映射；`prima_clone` 用映射后的属性位调用
  `PRIMA_SYS_CLONE`，保留父/子 tid 写出的适配层逻辑。注意全零属性位是合法组合，
  不得作为失败条件。
- `libos/linux/musl/patches/clone.s`：`__clone` 在 trap 48 前校验 Linux flags
  （允许掩码 `0x17d0f00`、要求 `VM|THREAD=0x10100`，否则返回 `-22`）并按
  `SETTLS/PARENT_SETTID/CHILD_SETTID/CHILD_CLEARTID → 1/2/4/8` 计算 `attrs`；
  patch 文件名与锁文件不变，`audit_disassembly` 仍只允许 `clone.lo:[48]`，musl
  缓存按 patch 内容变化重建（生成物仍在 ignored `target/`）。
- `SYS_CLONE` 的用户态调用点有两处：`libos/linux/c/prima_syscall.c::prima_clone`
  与 `libos/linux/musl/patches/clone.s::__clone`；Gate Linux 路径
  （`libos/linux/src/linux_thread.rs`）不经此调用。
- 已收紧 `xtask/src/lint.rs` 与 `scripts/stage7_r7_boundary_audit.py`：删除
  `LEGACY_CLONE_FLAGS`/`clone_call` 例外与 `clone-adapter-scope` 分类，`personality_hits`
  不再接受适配器参数，使中性层 `CLONE_*` 一律拒绝；守卫输出改为
  `PASS S6-X3 personality boundary`。审计脚本 `findings=0`，`clone-adapter-scope` 归零。

## 验证与反例

宿主检查与 lead 串行 QEMU 验证已执行并记录于 R7 审计报告（候选 `bd3b0f6`）；
未执行项保留为未覆盖范围，不标 PASS：

| 范围 | 命令/输入 | 通过判据 |
|---|---|---|
| 宿主 workspace | `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`python3 scripts/check_workspaces.py` | 0 failed；既有 W4/pthread 相关用例保持 |
| 守卫与边界审计（宿主） | `cargo test -p xtask --no-default-features --lib`、`python3 scripts/test_stage7_r7_boundary_audit.py`、`python3 scripts/stage7_r7_boundary_audit.py` | 守卫测试含收紧后的 `CLONE_*` 负例；`findings=0` 且 `clone-adapter-scope=0` |
| 原生自举（无 POSIX） | `cargo run -q -p xtask -- test-rust R1`、`test-rust R2` | 原生日志行匹配既有 `RUST|…|ok=1`（lead QEMU 候选 `bd3b0f6` 通过） |
| 冻结 POSIX/W4 pthread | `cargo run -q -p xtask -- test`（或单项 `test-process W4`） | 36 程序/72 轮与 W4 musl clone 路由通过（lead QEMU 候选 `bd3b0f6` 通过） |
| D12 差分与 ENOSYS/一次性终结 | `PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux` | `S6REF cases=11` 与两轮 `S6LINUX … audit=1`；未支持调用仍 `-38` 且审计一次（lead QEMU 候选 `bd3b0f6` 通过） |
| 双人格/代理与动态 | `test-linux-proxy`、`test-abi-isolation`、`test-abi-whitelist`、`test-linux-dyn` | 既有白名单与反例通过；Gate Linux 线程路径不受影响（lead QEMU 候选 `bd3b0f6` 通过相关项） |
| 静态 lint | `cargo xtask lint` | fmt/clippy/裸机构建/零 unsafe/收紧后的 S6-X3 守卫（由 lead 最终候选执行） |

反例要求：未知原生属性位在无状态变更下返回 `EINVAL`；非法 FS 基址、坏 tid 指针、
非线程 Linux flags 组合在适配器或内核预检拒绝且不创建线程；任何中性层出现
`CLONE_*` 或 Linux flags 位值被守卫与审计脚本拒绝；不得以运行成功替代上述负例。

## 兼容偏差与后继

- 迁移前 `clone_call` 是 S6-X3 登记的窄口径偏差（见
  [阶段 6 出口签署](../reports/2026-12-18-stage6-exit-signoff.md) 与
  [R7 审计报告](../reports/2026-12-27-stage7-1-r7-personality-boundary.md)）；迁移与
  验证完成后该偏差已消除，S6-X3 守卫不再保留 `clone_call` 例外。本契约不改变既有
  偏差登记文本，只记录迁移结果与边界。
- R7 审计报告已更新（分类计数、宿主/QEMU 结果与限制）；阶段 7、7.1 与九轨/七项
  退出条件与勾选不由本文决定，也不替代组织级独立复核。
- 重审触发：本契约字段/属性位或错误语义变化；`SYS_CLONE` 调用者或 Gate Linux 线程
  路径变化；`prima-abi` 号段/错误编码或 S6-X3 守卫规则变化；出现新的 Linux flags
  传入内核或原生线程分叉调用方。
- 相关文档：[7.1 计划](../plans/2026-12-21-stage7-1-consolidation.md)、
  [阶段 7 范围裁决](2026-10-31-stage7-scope-decisions.md)、
  [7-E 动态链接完成报告](../reports/2026-12-22-7e-dynamic-linking-completion.md)、
  [Haiku 借鉴边界](2026-12-27-haiku-architecture-adoption.md)（仅边界反例，不扩大
  动态链接/白名单）。
