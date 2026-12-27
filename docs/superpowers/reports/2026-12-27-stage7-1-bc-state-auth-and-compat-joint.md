---
id: report-stage7-1-bc-state-auth-compat-20261227
kind: report
authority: scoped-state-auth-review-and-compat-replay
status: host-tests-pass-qemu-not-run
lifecycle: historical
updated: 2026-12-27
---

# 7.1-B 状态授权复核与 7.1-C 兼容冻结输入重放及联合场景判据

## 结论与范围

本报告交付阶段 7.1 的 B、C 两条轨道：

- **7.1-B 状态与授权复核**：按 cosir、kernel、x86_64 OSTD 三层对照抽象转换、实际对象表
  变化、失效确认和硬件假设；以 [Lean 字段映照](../../../lean/README.md)核对授权集合、
  可观察返回、容器可清理性和资源余额，并列出模型未表示的字段。三个指定反例
  （失败返回却删除名称、失效确认前页帧交付另一域、同一完成事件重复返还额度）由
  **宿主检查器与局部夹具**验证可被发现，且夹具不在发布/镜像输入中。
- **7.1-C 兼容性与组合验证**：静态重放阶段 5/6 冻结输入（profile v2 30 行 partial
  映射与缺口、sbase E1–E6/C1/L1–L3 参数与逐字节输出及退出码、D12 八成员与 11 案的
  有界差分清单、ENOSYS 原号与一次性终结锚点）；给出五步联合场景、场景甲（配额耗尽
  与授权隔离）、场景乙（写入提交与旧回复）的注入点与拒绝判据宿主检查器；选定能覆盖
  各步骤的阶段 7 已签署配置并登记组合缺口。
- **剩余缺口**：逐行登记阶段 7 剩余缺口表的原轨证据、候选差异、本片复验结论和未覆盖
  范围，保留原轨失败与超时记录。

**结论边界**：本片全部新证据是 **宿主（host）Python 静态/模型检查**，未运行 QEMU、
`cargo`、`cargo xtask`、完整 workspace、lint、Lean、`docs.py build/check` 或 git 提交；
不勾选任何九轨退出条件、阶段 7 或 7.1，不替代组织级独立复核。QEMU 命令、feature、
输入/镜像身份与断言列在“交给 lead 的串行 QEMU 矩阵”，实际结果只能在 lead 执行后
回填。**五步联合场景没有单一阶段 7 镜像同时覆盖第 1–5 步，组合缺口保持
“未验证”**；分轨/分镜像结果不得拼接为端到端通过。

## 基线与输入

- 开工基线 `0fa3510`（`docs(stage7): 记录九轨分项签署并将剩余缺口纳入阶段 7.1 复验计划`）；
  工作期间 lead 将待提交 docs 与 7.1-A 清单提交为 `fbcec8c`，随后将 7.1-B 宿主检查器
  提交为 `05bea35`，另有 `4d52e0f`（7.1-D 交接工具）与 `75815d2`（R4 Ready/ServiceReady
  分离）。本报告代码行号以 `0fa3510` 为准；写入时共享工作树还有其它成员未提交改动
  （`arch/x86_64/kernel/src/{arena,frames,iommu,mem,sched,smp_runtime}.rs`、
  `prima-user/src/driver_recovery.rs`、`libos/linux/src/linux_store.rs`、`lean/Checks`+
  `lean/Formal*`、`scripts/bench_stats.py` 等），**不属于本片，也未被本片纳入证据**。
- 本片 owned 文件（新文件，SHA-256）：

  | 文件 | SHA-256 |
  |---|---|
  | `scripts/stage7_1_state_auth_check.py` | `5c572ec0b7088b772f6c605df1b96386d213819914b8f11c7d5c22a915bac86e` |
  | `scripts/test_stage7_1_state_auth_check.py` | `503bd67347e167b2346fffa571cd94b69c5719070a72d3e76fcea02878e00c1f` |
  | `scripts/stage7_1_compat_replay.py` | `b3a1367c3765cd79742f2c2e84abddc5c4e1132e0984a02cc3c27cc5c4d88a50` |
  | `scripts/test_stage7_1_compat_replay.py` | `6ddb9a930cc61ec93820a24f37a465cb41529a68bf695960dc63559f7208d44d` |

- 隔离验收：`git archive 0fa3510` 解包至 `/tmp/joint-7.1c-iso`，叠加上述 4 个 owned
  文件后运行宿主单测与 `--check` 全部通过（避免共享工作树其它成员改动干扰）。
- 冻结输入身份：`scripts/ci-inputs.lock.json` sha256
  `01b8d59b94c5e8b47223f855b6dc2133a2455e6db3dd5131afe0d6b6ff671284`；sbase commit
  `c546c3a5724c81cee9a11d816a38ccdf17472129`、`target/sbase/LICENSE` sha256
  `eb0b719b3327af6c4b480cd21f7944e944a5ddf571c04572eb8d025f52e056c6`；d12 busybox ELF
  `target/ci-inputs/busybox/usr/bin/busybox` sha256
  `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`（与锁和
  [D12 台账](../compat/stage6-static-whitelist.md)一致）。`target/ci-inputs/busybox` 仅作输入身份核对。
  7.1-A 清单（`target/ci/stage7-1/baseline-manifest-0fa3510.json`）为准；本片未重新生成
  候选镜像摘要。
- 参考文件（只读）：`docs/superpowers/reports/2026-12-26-stage7-gap-review.md`、
  `2026-12-27-stage7-contract-alignment.md`、`2026-12-27-stage7-r3-r4-r6-takeover.md`、
  `2026-12-27-stage7-r5-and-7a-auth.md`、`2026-12-27-stage7-r7-smp-results.md`、
  `2026-12-27-stage7-r8-candidate-execution.md`、`2026-12-20-stage7-7b-smp-runtime.md`、
  `2026-12-19-7a-dual-personality-isolation-whitelist.md`、`2026-12-22-7e-dynamic-linking-completion.md`、
  `2026-12-20-7c-quota-completion.md`、`2026-12-20-7d-revocation-completion.md`、
  `2026-12-22-stage7-7f-devices-iommu-persistence.md`、`2026-12-06-redoxfs-block-persistence.md`、
  `2026-12-22-stage7-7h-aarch64-mechanisms.md`、`docs/superpowers/compat/compat-state.md`
  与 `stage6-static-whitelist.md`。

## 实现或审查内容

### 7.1-B 分层对照：抽象转换、对象表、失效确认与硬件假设

| 层 | 抽象转换 | 实际对象表变化 | 失效确认 | 硬件假设 / 边界 |
|---|---|---|---|---|
| **cosir**（`cosir/src/authority.rs`、`state.rs`） | `cap_derive`(:130) 插入 child（`parent=Some`）；`cap_drop`(:332) 仅清单位置；`ns_bind`(:522) 写 `bindings`+`relocate`+`push_audit`；`ns_unbind`(:563) 删条目并迁回 `HeldBy(caller)`；`ns_mount`/`ns_unmount`(:634/:693)；`ns_resolve`(:721) 派生；`ns_destroy`(:819) | `State.capabilities`/`locations`/`bindings`/`tasks`/`namespaces`/`segments` 增加或迁移一项；`push_audit`(:696) 追加事件（模型无容量上限） | 模型**不表示** CPU/TLB 失效确认与多核；`send`/`recv`(:342/:463) 的消息位置迁移为单步原子更新 | 无硬件/并发；失败原子性由调用前顺序保证，但 `push_audit` 无上限故“审计满”不可表示 |
| **kernel**（`arch/x86_64/kernel/src/bootstrap.rs`） | `drop_capability`(:5591) 退休单个 token（保存历史）；`revoke_capability`(:8144) 撤销 `parent` 子树并退休；`ns_bind(:6602)/ns_unbind(:6673)/ns_mount(:6724)/ns_unmount(:6804)/ns_resolve(:6834)/ns_destroy(:6928)`；`drop_task_capabilities`(:8228) | `slots`/`records`/`positions`/`ns_entries`/`cap_history`/`namespaces`/`frames` 的槽位与 generation 记录；`ns_unbind` 先 `audit_can_append(2)` 再清条目，位置失败前不落盘（STAB-3，测试 :15750）；`ns_bind`/`ns_mount`/`ns_destroy` 均先预检审计与槽位 | CPU TLB：`tlb.rs` `publish_wait`(:417) 等待 `targets_range` 中所有目标的 ACK（`record_invalidation`:335 取 `fetch_max` 防迟到覆盖），`MutationGuard`(:373) 在 guard 生命期内“计算目标→清叶→确认→归还”，`acquire_serial`(:493) 期间服务 pending；DMA：`iommu.rs` `release_task`(:494 内部实现，pub :607) 先清上下文，`invalidate_context`/`invalidate_iotlb` 仅在两者均 `Ok` 后清 BDF 绑定并销毁域（:519-520）；`invalidate`(:379) 等忙位清且检查状态位 `01` | 假设 x86_64 单机、LAPIC IPI、`invlpg`/CR3 切换、页表根映射有效；VT-d 全局失效命令需硬件回报完成位；MTTCG 2/4 vCPU 由 7-B 报告覆盖但真实硬件未测 |
| **prima-x86_64-ostd**（`arch/x86_64/ostd/src`） | 只提供安全包装的特权原语：`arch.rs` `read_cr3`/`write_cr3`(:180/:194)、`invlpg`(:271)、`cli`/`sti`/`wait_for_interrupt`(:405/:414/:423)、`outb`/`inb`(:24/:38)；`smp.rs` AP 启动模板 `template`/`far_jumps`(:141/:151)；`sync.rs` `StaticCell`(:23) IRQ-safe 自旋锁与 `set_spin_hook` | 不直接维护能力/命名空间/配额对象表；`StaticCell` 串行化全局可变状态；`mm.rs` 穿透映射原语（`read/write_u64`、`write_bytes`） | 不产生确认；仅把 `invlpg`/CR3 写/MOV 与 IPI 发送（LAPIC）呈现为 safe API；TLB 确认状态由 kernel `tlb.rs` 维护 | 契约明示“信任调用方、不宣称 sound”（`ostd/src/lib.rs`）；AP 模板不建立 per-CPU GDT/TSS、不处理 x2APIC；`StaticCell` 闭包不得递归/阻塞；映射访问要求已映射且独占 |

**单核对照→并存/多核配置**：

- 单核：`check_invariants`/`lean_view` 以 1 个目标 CPU 完成“解除映射→确认 0→重新分配”，
  检查 `capabilities/locations/bindings` 与余额；对应既有 7-H AArch64 单核 61 行参考流
  （本片只读，未重跑）。
- 并存：7-A 双人格镜像（`linux-proxy-lean`）中 native 与 Linux 共享同一 Store 服务但
  各自有独立策略视图；授权集合按会话策略 + 代理 cookie + 主体 TaskSend 目标/代际校验，
  host 负例见 `store_entry_tests`（R5/7-A 报告，未在本片重跑）。
- 多核：检查器以 2/4 vCPU 目标集合测试乱序确认（先确认最高 CPU）、重复确认幂等、
  非目标 CPU 返回 `InvalidCpuTarget`、最后确认前 `allocate_frame` 以
  `InvalidationPending` 拒绝；对应 `tlb.rs`/`tlb` ticket `fetch_max` 与 R6 host 矩阵。
  角色与局限：宿主模型只检查门控逻辑，不等同 QEMU 上逐核 ACK 时序或硬件回报。

### Lean 字段映照对照：授权集合、可观察返回、容器可清理性、资源余额

| 观察面 | Lean 字段/命题（`lean/Formal`、`lean/README.md`） | cosir / kernel 实际字段 | 本片检查/结论 | 模型未表示/未证明 |
|---|---|---|---|---|
| 授权集合 | `State.caps : Nat → Option Capability`；`Capability{owner,obj,rights,active,parent}`；`WellFormed`（父 < 子、同对象、父活动） | `State.capabilities`；kernel `slots`+`records`+`positions`（含 generation/历史） | 检查器以同样五字段构造 `cap_derive`/`revoke`/`drop` 并校验 CDT；映射锚点存在（7 个模块） | kernel 的 generation/退休历史、CapId 与物理槽双层编号、位置表在 Lean 中仅部分 Move/Container 建模；并发 |
| 可观察返回 | `excResume` 失败原子性、`derive` 失败锚、`revoke` 失败/幂等 | kernel 错误映射（`NsError::AuditFull→NoSpace` 等）；cosir `AuthorityError` | 失败返回前后快照必须相等；反例 1 检测为 `failure_atomicity` | 实际 syscall errno 映射与内核错误分类未在 Lean 表示；审计容量无 Lean 字段 |
| 容器可清理性 | `Formal.Container` W4：Task 活动性、Message caps、Namespace entries 双向一致；`MountTargetDead` | `ns_entries`/`positions`/`retired_capability`；destroy 清理条目并保留 stale 挂载语义 | 检查器校验 `in_namespace ↔ binding` 双向一致、撤销保留 InNamespace 但不留 HeldBy、`ns_destroy` 清空、`MountTargetDead` 判定 | 消息/Namespace 列表级唯一性、对象生命周期销毁、审计事件、`ns_destroy` 活动 cap 不收槽实现偏差未证明 |
| 资源余额 | `Formal.Quota/QuotaPool` 双/多域准入、释放、转移守恒；`Formal.Memseg` 抽象帧类别 | `IoQuotaLedger`（`charged == released + active`、`admitted == terminal + active`）；`FrameRegistry` owner/check_conservation/check_disjoint | 检查器复现 64 租约槽先满（`LeaseTableFull`）与降额 `DomainExhausted`；重复结算由不变量拒绝；帧所有者/待确认集合检查 | CPU/磁盘空间/网络计量、设备在途完成、DMA 完成与迁移、并发与公平性未由 Lean 证明；quota 生产常量是数值锚不是精化证明 |

### 7.1-B 三个反例与夹具结果

`scripts/stage7_1_state_auth_check.py --check` 输出（退出 0）：

```text
PASS host-only fixture scan files=6 token=stage7_1_state_auth_check
PASS lean mapping anchors modules=7
PASS control failed unbind keeps entry
PASS counterexample failed-return-name-deleted rejected=['failure_atomicity']
PASS single-core control and 2/4-vcpu pending allocation refusal
PASS counterexample premature-frame-delivery rejected
PASS counterexample duplicate-quota-refund rejected
PASS production quota scene {'production_lease_slots': 64, 'production_domain_requests': 4096, 'fixture_domain_requests': 1, 'first_refusal': 'LeaseTableFull', 'reduced_refusal': 'DomainExhausted'}
```

对应实现事实与注入：

1. **失败返回却已删除名称**：kernel `ns_unbind`（`bootstrap.rs:6673`）先
   `audit_can_append(2)` 再清条目，且有回归
   `ns_unbind_audit_full_preserves_the_namespace_entry`(:15750)；夹具在审计剩余 1 时
   先删条目再返回 `AuditFull`，检查器以 `failure_atomicity` 拒绝（对照路径不改变状态）。
2. **失效确认前页帧交付另一域**：kernel `tlb.rs` `MutationGuard`/`publish_wait` 要求
   所有目标 ACK 后才允许归还/复用；检查器 `Frame.owner/targets/confirmed` 在只确认
   部分 CPU 时 `allocate_frame` 返回 `InvalidationPending`；绕过检查的注入留下未确认
   target 并赋予 `domain-B`，以 `premature_frame_delivery` 拒绝；2/4 vCPU 乱序确认与
   重复确认幂等通过。
3. **同一完成事件重复返还额度**：`IoQuotaLedger::settle_block` 对已移除租约返回
   `UnknownLease`（`prima-runtime/src/device/quota.rs`）；夹具第二次结算仍扣减
   `used`/累加 `released`，违反 `charged == released + active` 与
   `admitted == terminals + active`，以 `quota_balance` 拒绝；故障注入日志不进入
   发布镜像（`assert_host_only` 扫描 `xtask/src/image.rs`、`xtask/src/main.rs`、
   `Cargo.toml`、`prima-initgen/Cargo.toml`、`scripts/ci.py` 及 workspace members，
   均无夹具 token；负例测试验证一旦释放输入引用该 token 即报错）。

### 7.1-C 冻结输入重放结果

#### profile v2（30 行全 partial；SHA-256 `cf4900991f05…`）

脚本直接从 `docs/superpowers/specs/2026-10-25-stage5-profile-v2.md` 解析，校验恰为
30 个预期 ID 且全部 `partial`；每行拆出“已有用例”和“未覆盖参数/限制”，并关联一份
原报告路径（文件不存在会标为缺证据；当前无缺证据行）。逐行内容如下（完整解析 JSON
可用 `--json` 输出；本表由同一解析结果生成）：

| ID | API / 后端 | 已有用例（证据列） | 未覆盖参数/限制 | 原报告 |
|---|---|---|---|---|
| P5-ABI-01 | ABI check → 原生37 | 1.0握手、保留位/拒绝例已纳入本轮host/机器见证 | profile版本不改变原生ABI | `archive/reports/2026-10-27-stage5-exit-signoff.md` |
| P5-BOOT-01 | argc/argv/envp/auxv → ring3 创建栈 | 默认、E1–E6、A2 | 16/8项，单串255B、总载体一页，无 AT_RANDOM | `archive/reports/2026-10-22-stage5-m12-c-startup.md` |
| P5-PROC-01 | main/_exit/exit_group → 管理器或Process退出54 | 默认/F1/W6 | 低8位正常退出，信号退出另行编码；fork子清理自身holder，托管出口先停驻后销毁 | `archive/reports/2026-10-27-stage5-exit-signoff.md` |
| P5-PROC-02 | getpid/getppid → 原生59 | F1/W4/W6 | 线程返回共同Process id；无进程组/session | `archive/reports/2026-10-23-stage5-m15b1-process-metadata.md` |
| P5-PROC-03 | fork → 原生64预备/服务认证交接/发布 | W6/N1 | 单线程COW、FPU、独立cap视图；用户选择受控继承A；活动TTY/net等待返回EAGAIN | `archive/reports/2026-10-24-fork-continuation-report.md` |
| P5-PROC-04 | waitpid/wait4 → 原生53 | W6/W8/W9 | 四字节POSIX status、pid>0/-1、阻塞/WNOHANG、ECHILD/EINTR；无rusage | `archive/reports/2026-10-24-fork-continuation-report.md` |
| P5-PROC-05 | execve/原生内存exec → 静态ELF+69交接 | W7/W7b | ≤4 PT_LOAD、16 argv/envp各128B、CLOEXEC、新crt；声明拒绝返回ENOEXEC；完整C文件仍受rootfs容量限制；无PIE/解释器 | `archive/reports/2026-10-23-stage5-m17c3-exec.md` |
| P5-IO-01 | write/writev → tty或VFS分片 | 默认/F1 | fd0..18，TTY多IPC不原子；队列满重试；非NULL坏指针不保证恢复，无通用EPIPE/非阻塞保证 | `archive/reports/2026-10-20-stage5-m8-user-vfs.md` |
| P5-IO-02 | read/readv → tty或VFS分片 | F1/V1/I1 | 短传输即停，向量边界预检；非NULL坏指针仍可终止任务 | `archive/reports/2026-10-20-stage5-m8-user-vfs.md` |
| P5-FD-01 | close/dup/dup2/dup3/fcntl → 本地fd表/Process OFD holder | F1/W6/W7b/N1 | GETFD/SETFD/DUPFD/CLOEXEC/GETFL，SETFL仅APPEND不变；fork独立关闭、exec提交后关闭CLOEXEC | `archive/reports/2026-10-19-stage5-m7-fd-table.md` |
| P5-FS-01 | open/openat → 认证会话/用户态VFS | V1/V2/V3/W6 | 64B路径、16B名称、32节点/2920B内容区；子fork会话预备后发布；无多LibOS根隔离 | `archive/reports/2026-10-20-stage5-m8-user-vfs.md` |
| P5-FS-02 | lseek → OFD offset | F1/V1 | SET/CUR/END，dup共享；无pread/pwrite | `archive/reports/2026-10-20-stage5-m8-user-vfs.md` |
| P5-FS-03 | getdents64/opendir/readdir → VFS目录视图 | L1–L3 | 8字节目录记录对齐，无稳定cookie承诺 | `archive/reports/2026-10-21-stage5-m9-metadata-cwd.md` |
| P5-FS-04 | stat/lstat/fstat/fstatat/statx → 元数据翻译 | M1/V2/V3 | 有限字段，无真实时间戳/dev/mount同步语义 | `archive/reports/2026-10-21-stage5-m9-metadata-cwd.md` |
| P5-FS-05 | chdir/fchdir/getcwd → 适配层cwd | M1/V2 | 词法路径、有限dirfd视图，不保证全部符号链接cwd语义 | `archive/reports/2026-10-21-stage5-m9-metadata-cwd.md` |
| P5-FS-06 | mkdir/mkdirat/unlink/unlinkat/rmdir → VFS树变更 | D1/V1 | 普通打开文件延迟回收，非空目录等错误依现行映射；无硬链接/持久化 | `archive/reports/2026-10-22-stage5-m11-file-mutation.md` |
| P5-FS-07 | rename/renameat/symlink/symlinkat/readlink/readlinkat → VFS | V2 | 同VFS、有限链接深度和容量；无renameat2/linkat | `archive/reports/2026-10-22-stage5-m13a-vfs-links.md` |
| P5-FS-08 | chmod/fchmod/fchmodat/umask → 单用户mode | V3 | 仅owner读写位/0777，非完整uid/gid/ACL模型 | `archive/reports/2026-10-22-stage5-m13b-permissions-stdio.md` |
| P5-LIB-01 | malloc/free/realloc、格式化/字符串 → musl | 默认/A1 | 有限brk/mmap arena，无SSP/安全熵保证 | `archive/reports/2026-10-19-stage5-m5-sbase-echo.md` |
| P5-LIB-02 | fopen/fdopen/fread/fwrite/fseek/fclose → musl+fd | V3/F1 | fdopen追加要求既有APPEND，freopen/setvbuf/错误注入未完整验收 | `archive/reports/2026-10-22-stage5-m13b-permissions-stdio.md` |
| P5-TIME-01 | clock_gettime/nanosleep/clock_nanosleep → 39/40/72 | T1/W9 | PIT校准单CPU物理100Hz时钟与阻塞期限，相对EINTR rem；无wall-clock；抽象44保持独立 | `archive/reports/2026-10-19-stage5-m6-time.md` |
| P5-MM-01 | brk/mmap/munmap/mprotect → 匿名arena+Segment | A1/W6 | 96页mmap/有限brk，PROT_NONE真实禁用、恢复改权保留COW；无文件/SHARED映射 | `archive/reports/2026-10-21-stage5-m10-anon-memory.md` |
| P5-THREAD-01 | pthread_create/join/self/detach/cancel、clone → 48/66及musl | W2/W4/W5 | 共享Process cap视图、TLS/FPU及栈出口；冻结属性子集；不承诺任意异步取消清理/完整pthread属性 | `archive/reports/2026-10-23-stage5-m15b2b-thread-slots.md` |
| P5-THREAD-02 | futex WAIT/WAKE → WaitObject/原子word等待67 | W3/W4 | 每Task waiter、物理期限和EINTR；无PI/robust/requeue | `archive/reports/2026-10-23-stage5-m16a-futex.md` |
| P5-SIGNAL-01 | kill/tkill/tgkill → 受授权原生通知65 | W8/W9 | 自进程/受控子Task及SIGCHLD；无任意广播/完整权限/进程组/停止继续 | `archive/reports/2026-10-23-stage5-m18a-signal-kill.md` |
| P5-SIGNAL-02 | libc sigaction/sigprocmask/sigpending/sigsuspend、sigreturn → 65 | W9 | 64槽合并、8层现场、mask/siginfo、故障、EINTR/SA_RESTART；无altstack/实时排队；#AC无机器见证 | `archive/reports/2026-10-23-stage5-m18b-sigaction.md` |
| P5-TTY-01 | read/ioctl/tcgetattr/tcsetattr → COM1 IRQ/行规程 | I1 | canonical/raw/EOF、IRQ4、FIFO/认证序号/取消/确认、受授权ISIG通知；无VTIME/流控/job control/可变控制字符 | `archive/reports/2026-10-23-stage5-m14-tty-input.md` |
| P5-NET-01 | socket/bind/getsockname/sendto/recvfrom/close → loopback UDP | N1 | 4端点/4×64B报文、Process holder、逐Task事务/快照、EINTR/重启/取消；无NIC/TCP/DNS/poll | `archive/reports/2026-10-23-stage5-m19-loopback-udp.md` |
| P5-RUST-01 | x86_64-prima core/alloc → 原生Runtime+应用allocator | R1 | 工作target，单线程静态PIE，探针arena不单独回收allocation | `archive/reports/2026-10-27-stage5-exit-signoff.md` |
| P5-RUST-02 | restricted std → 原生stdio/time/thread PAL与内存API | R2 | stdout/stderr、Instant、sleep/yield；stdin/spawn=Unsupported、System=NULL；无lang_start/文件/网络/进程OS后端；D6用户已选A | `archive/reports/2026-10-27-stage5-exit-signoff.md` |

#### sbase E1–E6 / C1 / L1–L3 冻结用例

脚本从 `xtask/src/image.rs` 的 `ECHO_CASES`/`CAT_CASES`/`LS_CASES` 解析并与冻结值
逐项比对（参数、stdout 字节、期望退出码 0；同时校验 `main.rs` 的全套循环和
`check_stage5_linux_echo`/`check_stage5_linux_cat_ls` 检查 `Some(0)` 与 `!= case.stdout`）：

| 用例 | argv | stdout 字节（Python 表示） | 期望退出码 |
|---|---|---|---|
| E1 | `echo` | `"\n"` | 0 |
| E2 | `echo -n` | `""` | 0 |
| E3 | `echo hello` | `"hello\n"` | 0 |
| E4 | `echo -n hello` | `"hello"` | 0 |
| E5 | `echo a b c` | `"a b c\n"` | 0 |
| E6 | `echo -- -n` | `"-- -n\n"` | 0 |
| C1 | `cat etc/motd` | `"welcome\n"` | 0 |
| L1 | `ls etc` | `"hostname\nmotd\n"` | 0 |
| L2 | `ls .` | `"README\ndev\netc\nf\ntiny.elf\ntmp\nusr\n"` | 0 |
| L3 | `ls etc/motd` | `"etc/motd\n"` | 0 |

**E6 说明**：参数为 `echo -- -n`，输出 `-- -n\n`，总套件/单项都应退出 0；既有路由报告与
7.1 计划保留的 E6 第二次超时且无输出记录见“失败与限制”，本片未以重跑成功替换原失败。

#### D12 八成员有界差分与 ENOSYS / 原号 / 一次性终结

- D12 台账解析出恰 8 个成员：`true`、`echo hello`、`cat <file>`、`ls <dir>`、`uname`、
  `sort`、`探针 P1（自写）`、`探针 P2（自写）`；观察表 8 行。`libos/linux/src/linux.rs`
  的 `CASES: [&str; 11]` 前 8 项与 D12 成员精确对应（`true, echo, cat, ls, uname, sort,
  P1, P2`），后 3 项为 `M4, M4-fork, M3`；busybox 冻结 sha256 与锁、缓存实际文件及
  D12 文档一致（size 2,124,608 B）；`xtask/src/stage6.rs` 含
  `D12 frozen busybox SHA-256 mismatch` 守卫；P1/P2 源文件 `libos/linux/probes/p1.S`、
  `p2.S` 存在。
- 未支持调用与原号：`prima_syscall.c` 默认 `return -PRIMA_ERRNO_ENOSYS;`、错误码 38
  (`PRIMA_ERRNO_ENOSYS`)、注释“未列出的号一律 -ENOSYS”；`matrix.c` 以
  `0x7fffffff` 和六参数 `-1` 断言 `-38`；`stage5_probe.c` 对 3/4/5/6 参数原号 `999`
  断言 ENOSYS；`linux.rs` 测试 `unsupported_raw_numbers_and_foreign_cookie_never_touch_parameters`
  断言未支持号返回 `-38` 且不触碰参数。
- 一次性终结检查（`xtask/src/stage6.rs` 镜像到宿主 `check_enosys_closure`）：
  `S6NOSYS`/`S6AUDIT` 必须同 cookie/同原号计数相等、value=-38、六参数、cookie 已登记；
  `S6EXIT` 状态 0、`unsupported` 与观测数相等、`failures==audited`、`trapped >= delivered`、
  `trapped == replied+aborted+orphaned+cancelled`、`delivered == requests`、
  `orphaned == 0`、唯一结束标记与完整案例矩阵。宿主负例（值错、参数 5 个、缺审计、
  重复/缺失终结、状态非 0、未登记 cookie）均被拒绝。**真实 `parse_prima_cases` 在
  QEMU 路径只由 lead 运行 `test-linux` 复核，本片未执行。**

### 五步联合场景、配置覆盖与组合缺口

| 步骤 | 行为 | 阶段 7 已签署配置（原轨证据） | 本片判定 | 组合缺口 / 备注 |
|---|---|---|---|---|
| 1 对照 | 原生 A 与 Linux B 各自授权访问同一服务 | `linux-proxy-lean`：`test-abi-whitelist`（Linux busybox `cat-shared` 与原生 sbase `/shared/note` 共读显式共享文件）、`test-linux-proxy`（双 ABI 代理矩阵 `shared_store=1 negatives=7`） | 分镜像已覆盖（原轨双轮通过） | 与步骤 2 同属双人格镜像；未与 3–5 同镜像 |
| 2 压力 | A 达到冻结额度，B 继续相同负载 | `linux-proxy-lean`：`test-abi-isolation` 配额窗口（native 持 8 OFD，第 9 次 `EMFILE=24`，Linux 两次读取，释放后重试） | 仅覆盖 **Store per-owner OFD 8/全局 9**；不是块 4096 请求 / 64 租约槽或网络 4 帧窗口 | 需块/网络维度的 Q=>Q+1 注入（仅宿主账本/降额夹具）；无 A 被撤销后 B 的同一镜像证据 |
| 3 撤销 | 入队后执行前撤销 A 派生授权，延迟一个失效确认 | `shootdown-probe` `test-shootdown`（2/4 vCPU 延迟确认、重复投递、缺确认超时、退休根）；`driver-death-revoke` `test-driver-death-r4`（2/4 核四轮私有段撤销/旧能力拒绝/新段清零）；host `prima-user` supervision 矩阵 | 分布在不同镜像：没有“Store 派生授权/在途队列请求 + 延迟确认 + 双人格”同镜像 | 保留组合缺口；host 检查器只验证门控逻辑 |
| 4 恢复 | 干净轮次：已授权请求提交后回复前用户态服务退出 | `driver-death-r4` `test-driver-death-r4`（旧 BETA 自毁、替代 epoch 2、原请求查询、新请求、回复丢失/Unknown 裁定）；`driver-death` `test-driver-death`；`store-restart` `test-crash-points`；`disk-test` `test-storage` | 分镜像已覆盖本步骤的原轨路径；默认 C 客户端未证明进入完整 DG-5 查询 | R4 的 seq5/seq6 为协议注入，不是字面旧回复投递；未与 Linux B 同镜像 |
| 5 清理 | 恢复后交付旧回复并复用槽位，销毁测试域 | `driver-death-r4`（旧/新身份区分、旧 epoch 拒绝、Ready 约束）；host supervision（同 id 新 generation 拒绝旧 cookie/epoch）；`revoke-probe` `test-revoke`（10 轮会话槽回收，旧 cookie 不复活） | 仅宿主矩阵/协议注入覆盖旧回复与新请求隔离；真实内核槽复用、字面旧回复投递 QEMU 证据缺 | 保留组合缺口 |

**联合结论：`joint_five_step = unverified_combination_gap`。** 阶段 7 不存在同时运行
Linux 双人格 + OFD/块/网络配额耗尽 + 派生授权/在途请求延迟确认撤销 + 服务退出恢复与
旧回复/槽位复用的单一已签署镜像；因此五步端到端只能标为未验证，不能由各分项通过
拼接。磁盘重启核对独立于上述五步：`disk-test` `test-boot-disk`（同一候选盘两次全新
QEMU，8193 字节写入/同步/重开/重命名/模式）与 `test-storage`（24 次全新 QEMU，四提交
窗口/坏盘/只读盘）是原轨命令，应由 lead 在同候选重跑；本片静态回放其输入与判据。

### 场景甲/乙注入点与拒绝判据（宿主检查器 + 原轨配置）

**场景甲（配额耗尽与授权隔离）**：

| 环节 | 注入点/观察 | 通过条件 | 拒绝条件（负例） |
|---|---|---|---|
| 固定预算 | 运行前登记 Q、每域与全局额度，保留初始账本 | 生产常量（64 租约槽、4096 请求/16 MiB 每域、16384/64 MiB 全局）；降额夹具仅把每域请求调为 1 | 把降额配置冒称生产首限；QD 与域拒绝混淆 |
| A 持有 Q、第 Q+1 | 禁提前完成；提交 Q+1；B 提交对照 | A 第 65 笔 `LeaseTableFull`（生产），降额第 2 笔 `DomainExhausted`；B 在独立额度/全局余量下完成 | Q+1 被接受、无拒绝/背压事件、把全局槽满误记单域超限 |
| 释放重试 | 结算一笔后重试；随后清队列 | 释放后重试成功；账本 `is_consistent`（charged == released + active，admitted == terminal + active） | 重复完成再次退款（必须 `UnknownLease` 且状态不变）、余额不等 |
| 撤销与独立性 | 撤销 A 授权后重放旧引用；核对 B 文件/额度 | 旧引用失败；B 状态与额度不变；按类别对账，在途/缓存单列 | 旧引用成功、B 被阻塞或账本改变、未解释差额 |

原轨配置锚点：`disk-test`（块账本及 `Q7C|block=1` 注入，降额每域 1）、`net-probe`
（`NET|...;qreject/qbp/qreset/qstale/qsettled/qreleased/qinflight/qconsistent`，4 帧
6104 字节窗口先触顶）、`linux-proxy-lean` `test-abi-isolation`（8 OFD 配额窗口）。
宿主检查器 `check_scenario_a` 与 `stage7_1_state_auth_check.production_quota_scene`
验证上述判据且对 Q+1 接受、B 阻塞、撤销后旧引用成功、重复退款、余额不一致等负例均
报错（17+18 项宿主测试通过）。限制：块/网络 Q 仅宿主与降额夹具；无 QEMU 联合撤销
A 派生授权与 B 进展证据。

**场景乙（写入提交与旧回复，四轮）**：

| 注入点 | 外部观察 | 通过条件 | 拒绝条件（负例） |
|---|---|---|---|
| 无故障 | 一次提交、一次有效完成、重开内容匹配 | commits=1、valid_completions=1、reopen 匹配 | 重复提交、客户端重复成功 |
| 接收后、提交前 | 确认无提交后按协议重试 | commit_evidence=false、retry_allowed=true、不得报告成功 | 缺提交证据报告成功、禁止/丢失重试 |
| 提交后、回复前 | 重启后按原身份查询同一请求 | committed=true、不重执行、按原 (cookie,seq) 查询；仅同文件内容不得作去重依据；结果未知保留 Pending/Unknown 且不重放 | 重复执行、内容相等冒充去重、未知提交报成功或重放 |
| 新实例就绪后投递旧回复 | 新请求状态、配额、缓冲归属 | old_reply_id ≠ new_request_id、新请求状态保持、无重复释放/错误撤权 | 旧回复完成新请求、重复归还、错误撤权 |

原轨配置：`driver-death-r4` `test-driver-death-r4`（seq4 新请求、seq5 回复丢失查重、
seq6 效果未决/裁定；副作用计数=4）、`store-restart` `test-crash-points`（6 案双轮）、
`disk-test` `test-storage` 四提交窗口、`disk-test` `test-boot-disk` 跨重启、host
`prima-user --features driver-death --lib driver_recovery`、`prima-linux --test
recovery_client --offline`（10 项）。宿主检查器 `check_scenario_b` 验证四轮正例和
逐轮负例。限制：R4 未覆盖默认 C 客户端完整 DG-5 查询，也无字面旧回复投递到新请求的
QEMU 证据。

### 交给 lead 的串行 QEMU 矩阵

前置：仓库根目录；`export PATH="$HOME/.elan/bin:/usr/lib/llvm-18/bin:$PATH"`；
`PRIMA_LINUX_ELF="$PWD/target/ci-inputs/busybox/usr/bin/busybox"`；严格串行，不并发
QEMU；xtask 制品缓存重建按迁移记录
（`cargo build -p prima-user --target x86_64-unknown-none --bins`、
`cargo build -p prima-services --target x86_64-unknown-none --bins` 后删除
`target/x86_64-unknown-none/debug/deps/artifact/prima-{user,services}-*`）。
每次运行后记录镜像/输入身份（`sha256sum target/prima-os/*.img`、对应内核/探针 ELF、
`target/ci-inputs/busybox/usr/bin/busybox`，以及 `target/ci/<group>/<run>/result.json`
的 `source.files_sha256`、`inputs`）——**本片未产生候选镜像摘要**。

| 覆盖 | feature 与命令（`cargo run -q -p xtask --features <feature> -- <cmd>`） | 关键断言 / 期望见证 |
|---|---|---|
| 阶段 5 全 BIOS | `linux-probe -- test` | 36 程序 72 轮；E1–E6/C1/L1–L3 每项 `PASS qemu bios <case> run=1/2`，stdout 逐字节、退出 0；Linux 参考 21 项；`PASS full BIOS suite: 36 programs, 72 runs` |
| 阶段 6 D12 差分 | `linux-probe -- test-linux` | 11 案两轮同 ELF；`PASS S6LINUX round=1/2 case=<c> stdout=1 stderr=1 exit=1 audit=1`；终行 `pinned=1 applets=6 probes=2 pthread=1 fork_exec=1 syscall_matrix=1`；S6NOSYS/S6AUDIT/S6COUNTS 闭合 |
| 步骤 1–2 | `linux-proxy-lean -- test-abi-whitelist` / `test-abi-isolation` / `test-linux-proxy` | `S7WHITELIST ... shared=1 runs=2`（含 `S6EXIT\|case=cat-shared;status=0`、`S7LX\|read=1;proxy=1;status=0`、`ECHO\|status=0;len=7;hash=2429839738`、`S7WHL\|linux=1;native=1;shared=1;proxy=1;status=0`）；`S7ISOLATION quota=1 fault=1 runs=2`（`S7QEX\|side=native;errno=24;held=8;status=0`、`S7ISOQ\|case=quota;exhausted=native;other=linux;progress=1;status=0`、`S7QOK\|read=1;status=0`；故障 `S7FOK\|side=native;reads=3;status=0`）；`S7PROXY abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 shared_store=1 negatives=7` |
| 步骤 3（撤销/延迟确认） | `shootdown-probe -- test-shootdown`；`driver-death-revoke -- test-driver-death-r4`（2/4 vCPU） | 2/4 核各两轮：迟到确认、重复投递、缺确认超时、退休根安全；四轮旧能力重映射被拒、新段清零、`died → revoked=4 → probe_done` 唯一；任一确认缺失/失败必须判退，不得把最终状态当通过 |
| 步骤 4–5（恢复） | `driver-death-r4 -- test-driver-death-r4`（含 `,smp-runtime` 2/4 核与 `driver-death-dyn` 变体按原轨报告） | 两轮 `PASS driver-death-r4`；`DRVDEATH/DRVTAKEOVER` 12 条与 `DRVDEATHR4` 15 条顺序；诊断 `service_epoch=2;side_effects=4;mapping_seq=2;ready_state=1;ready_seq=4;ready_epoch=2;service_effects=2;other_during_takeover≥1`；无 failure diag；`driver-death -- test-driver-death` 保 13 条原见证 |
| 步骤 5/会话槽 | `revoke-probe -- test-revoke` | `PASS 7DREVOKE cases=1 runs=2`；`S9REVOKE\|case=session_slots;status=0`、`S9REVOKEDONE\|fail=0` |
| 磁盘重启 | `disk-test -- test-boot-disk`；`disk-test -- test-storage` | `FSR3\|write=1;bytes=8193;sync=1` 与 `FSR3\|reopen=1;bytes=8193;rename=1;mode=1` 两轮；storage 两轮 24 条 `PASS storage`（正常写/重开、四提交窗口、坏盘/只读盘）；原盘字节不改 |
| 其他原轨联动 | `store-restart -- test-crash-points`；`net-probe -- test-virtio-net`；`iommu-probe -- test-iommu` | `DG5CRASHPOINTS cases=6 runs=2`；NET 两轮逐字节 + 背压/复位；IOMMU 正例读回与哨兵页逐字节不变（`deny=1;same=1`） |
| 宿主补充 | `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`cargo test -p prima-user --features driver-death --lib`、`cargo test -p prima-linux --test recovery_client --offline`、`python3 -B scripts/stage7_1_manifest.py verify ...` | 记录测试数；宿主测试不替代 QEMU；`recovery_client` 10 项 |

### 交付层口径（0.1 开发者预览与架构借鉴）

- 按 lead 补充，7.1 候选版本 0.1「开发者预览」的最小复验是**从锁定输入重建镜像并重放
  联合回归**；版本号与 Cargo/磁盘格式/ABI 独立。本报告不冻结命名/渠道，也不把版本号
  写成新退出门槛；最小复验命令与输入身份沿用上表与 7.1-A 清单。
- Haiku/seL4/Genode 架构借鉴提案只作参考/反例，不新增 7.1 实验、范围或门槛；
  `R3` 不借鉴其核内驱动回收模型，`R4` 不以其替代 DG-5/7-G，`R6` 不以核内实现数字
  为基线，`R7` 不扩大动态链接/白名单。

## 阶段 7 剩余缺口逐行登记（原轨证据 / 候选差异 / 复验结论 / 未覆盖）

**候选差异基线说明**：代码基线 `0fa3510`；`fbcec8c` 仅 docs 与 7.1-A 清单；`05bea35`
仅新增本片 7.1-B 两个脚本；`4d52e0f`/`75815d2` 为并行 7.1-D/R4 提交，本片未复核其
内容。写入时共享工作树还有未提交改动；所有“候选差异”为**未定位到本片的差异**，
不据此宣称候选行为已变或已修复。

| 来源 · 7.1 工作包 | 原轨证据（既有报告/命令） | 候选差异（本片所见） | 本片复验结论（宿主/静态） | 未覆盖范围 · lead 输入 |
|---|---|---|---|---|
| 7-D 撤销 · R3、B | `shootdown-probe` 2/4 核延迟确认/重复/超时/退休根；`driver-death-revoke` 四轮私有段撤销与原生 ELF 续行；R3 host `DmaInvalidationEvidence`/`SettlementLedger`；仍缺“分别延迟 CCMD 和 IOTLB 确认、旧授权拒绝、另一域进展、确认后新代重绑” | 基线后无本片代码改动；7.1-B 仅宿主检查器 | 宿主检查器验证确认门控反例（确认前交付另一域被拒）；**不**新增硬件证据 | 真实 CCMD/IOTLB 单独延迟、独立域完成序号、同镜像联合；`driver-death-revoke`/`test-shootdown` 由 lead 复跑 |
| 7-F 设备与持久化 · R3、C、D | `test-iommu`、`test-virtio-net`、`test-boot-disk`、`test-storage` 24 项与 8193 字节跨重启；R5 块/网络账本 host 反例；旧报告曾留 storage 第四窗口超时（并发编译）及 VT-d 告警 | 基线后无本片代码改动；`iommu.rs` 工作树有他人未提交修改，未纳入 | 静态回放 D12/ENOSYS 与场景乙判据；磁盘读写判据由 lead 命令复核 | 真实迟到写、设备停止/失效失败注入、跨启动同候选逐字节核对、物理掉电不承诺 |
| 7-G 恢复 · R4、C | `driver-death-r4` 单镜像续行（`driver-death-dyn`/`-r4`）/`driver-death`/`store-restart` 崩溃点；[契约对齐](2026-12-27-stage7-contract-alignment.md) 裁定 Ready 仅探针结束、DMA 双失效与结算责任；R4 首次 60 s 超时/栈/VT-d 告警保留 | HEAD 含 `75815d2`（Ready/ServiceReady 分离）早于本片基线主张；未复核；工作树 `driver_recovery.rs` 有未提交改动 | 场景乙四轮正负判据宿主检查通过；未执行 QEMU | 默认 C 客户端完整 DG-5 查询/对账、管理器死亡后结算接手、Ready 后外部请求；`driver-death-r4`/`test-crash-points` 由 lead 重跑 |
| 7-E 动态链接 · R4、C | 两条白名单与四类负例两轮；`driver-death-dyn` 原生动态 ELF 跨死亡续行；未覆盖 Linux 动态应用跨故障续行，不扩大双路径装载白名单 | 基线后无本片代码改动 | 未新增动态链接宿主证据；D12/冻结输入与 7-E 独立 | Linux 动态应用身份/TLS/请求结局；原生动态续行由 lead 复跑 `driver-death-dyn` 镜像 |
| 7-B 多核 · R2、A、C | 2/4 vCPU `test-smp-runtime`/`test-smp-stress` 各两轮；四核首次 `tlb.rs:372` 卸载确认超时后修正确认发布/停核等待，根因唯一性未定；A/B/C/D 60 轮清单未运行 | 基线后工作树 `smp_runtime.rs`/`sched.rs` 有他人未提交修改；未纳入 | 2/4 核门控宿主模型通过；不替代逐核机器轨迹 | 逐核 TLB 请求/确认/停核时序、首次超时根因、60 份样本；lead 按 R7 矩阵串行跑 `bench-smp-runtime --runs 5` 四变体 |
| 7-C 配额 · R1、C | `disk-test` 降额与 Q7C | 块账本 64 槽 vs 4096 请求、网络 4 帧 6104 字节先于配额；W7 修 `MAX_FRAME_OWNERS` 后仅 focused 复跑；R5 报告列生产首限/域拒绝/重复结算 host 反例 | 宿主 `production_quota_scene` 与场景甲判据通过；注明降额夹具≠生产配置 | 生产同步块服务仅 1 在途、64 槽/4096 请求 QEMU 不可达；他域保留量、退出余额、网络复制回执 host-only；`test-storage`/`test-virtio-net` |
| 7-A 双人格 · R5、B、C | `linux-proxy-lean` 双白名单、隔离配额/故障、代理矩阵；Store 内层 `store_entry_negatives_hit_inner_auth_without_state_delta`；默认 C 客户端不进入代理协议，QEMU 仅测管理器拒绝 | 基线后无本片代码改动 | 仅静态核对调用链与冻结输入；场景甲 OFD 配额映射至 `test-abi-isolation` | ring3 直接向 Store 送达错误来源/策略/代次的 QEMU 内层负例；单镜像撤销 A 与 B 进展；lead 复跑 `test-abi-*`/`test-linux-proxy` |
| 7-0 与 G6 · R6、D | R8 工具复核（十组/smoke/制品/证据包/G6 资格）与候选 C 串行矩阵；G6 数值门槛未冻结、2/4 vCPU 基线未采集；本地 `baseline_eligible=false` | 基线后无本片代码改动；7.1-A 清单记录 `0fa3510` 工作树 | 未运行 CI/G6；本片只静态重放 5/6 冻结输入 | 同一干净候选十组、独立 smoke、制品追溯与 G6 五项采样/门槛；由 lead 串行 |
| 7-H 单核机制 · A、D | AArch64 两轮 `PASS 7H AARCH64 cases=61 runs=2`，QEMU/内核/探针 sha 已记录；单核四类机制范围 | 基线后无本片代码改动 | 未重跑 AArch64；映射锚点（Lean 模块）存在 | 组织级独立复核、同候选重绑定；`PRIMA_QEMU_AARCH64=... cargo xtask test --arch aarch64` 由 lead 执行 |
| G7、G8 · R5、D | `lean/README.md` 映射与 21 个 Checks、句柄变异测试；[G7/G8 复核索引](2026-12-26-stage7-g7-g8-mapping-review.md) 未取得组织级记录 | 基线后 `lean/Formal*` 有他人未提交 AuthoritySlot | 本片宿主 `check_lean_mapping` 仅验证 7 个模块锚点存在；未运行 `lake`/Lean | 新模块 Lean 字段映照（DMA 完成、资源移交、并发交错未建模）、组织级独立复核 |

### 按来源阶段补强（1–7）对照

| 来源阶段 / 补强项 | 原轨证据 | 候选差异 | 本片复验结论 | 未覆盖 |
|---|---|---|---|---|
| 1 启动与平台：初始授权/根/映射/页帧冷启动两次、删除声明的负例 | 7.1-A 清单记录工具链/镜像初态；原轨 stage1 signoff | 无本片差异 | 仅冻结输入身份核对（busybox/sbase/锁）；未跑冷启动 | 默认与扩展镜像两次冷启动差异、删去声明负例验证检查器；lead 按 7.1-A 清单 |
| 2 能力/内存/IPC：消息与名称容器、撤销复用槽、旧引用/新域页零数据 | STAB-3、DG-2/7-D 报告；Lean Container/Revoke | 无本片差异 | 7.1-B 三反例宿主检查通过（名称失败原子性、帧门控、槽位 Quota）；不替代机器 | 消息容器撤销复用、真实页内容零数据、跨节点；QEMU/独立复核缺 |
| 3 命名/时间/审计：MountTargetDead、卸载、同名重绑、期限等于当前时间、审计容量 | SPEC-081、STAB-3；`ns_unbind_audit_full...` | 无本片差异 | 检查器验证 `MountTargetDead` 判定与 ns_destroy 清理；未覆盖 Timer/Audit | 死挂载卸载/重绑、Timer 触发/通知/消费/销毁、审计容量边界 |
| 4 原生运行时与服务：无 POSIX 配置自举、并存复用输入、取消/旧回复 | 7-A/7-D/7-E/7-G 报告 | `75815d2`/工作树改动未纳入 | 场景乙判据/冻结输入静态重放 | 跨页越界、执行前取消、旧会话回复、服务实际授权；待 lead QEMU |
| 5 POSIX 源码 v2 30 行 partial | profile v2、SPEC-152、`compat-state.md` | 无本片差异 | 30 行全 partial 解析 + 证据/缺口/报告映射；sbase E1–E6/C1/L1–L3 参数/字节/退出码与参考检查锚点核对 | 逐行未覆盖参数需机器/新 evidence；E6 原失败与超时须保留，lead 重跑 `test` 对照 |
| 6 Linux 静态 ELF：D12 八成员、ENOSYS 原号、一次性终结、D13 | D12 台账、统一报告、`stage6.rs` | 无本片差异 | 8 成员/11 案/冻结 busybox sha 一致；ENOSYS 锚点与闭合负例通过（宿主镜像） | 同候选 pinned Linux/Prima 有界差分重跑、新增跨层分支审查；D13 不作可信熵 |
| 7 扩展与硬化：额度耗尽+撤销+延迟确认+服务恢复+另一域进展 | 7-A/7-B/7-C/7-D/7-E/7-F/7-G 分项报告 | 无本片差异 | 五步联合判定 `unverified_combination_gap`；甲/乙判据宿主检查通过 | 同镜像联合轨迹、Q=>Q+1 生产首限、CCMD/IOTLB 独立延迟、真实旧回复/槽位复用 |

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B scripts/stage7_1_state_auth_check.py --check`（工作树与 `/tmp/joint-7.1c-iso`） | 本次 | 退出 0；8 行 `PASS`（见上）；三反例被拒、控制路径通过、host-only 扫描 6 文件无引用 | host 模型 |
| `python3 -B -m unittest discover -s scripts -p 'test_stage7_1_state_auth_check.py'`（工作树与隔离副本） | 本次 | 退出 0；`Ran 18 tests ... OK` | host 单测 |
| `python3 -B scripts/stage7_1_compat_replay.py --check`（工作树与隔离副本） | 本次 | 退出 0；`PASS profile v2 rows=30 all-partial`、`frozen sbase cases=10 exit=0`、`D12 members=8 cases=11`、busybox sha/size、ENOSYS 锚点与负例、`joint five-step verdict=unverified_combination_gap` | host 静态 |
| `python3 -B -m unittest discover -s scripts -p 'test_stage7_1_compat_replay.py'`（工作树与隔离副本） | 本次 | 退出 0；`Ran 17 tests ... OK` | host 单测 |
| `git archive 0fa3510` 解包至 `/tmp/joint-7.1c-iso` + 4 个 owned 文件 | 本次 | 两份 unittest 与两个 `--check` 全部退出 0；隔离副本无 `target/ci-inputs` 时 D12 busybox 以 lock sha 校验并记 `busybox=missing`（不推断缓存存在） | 隔离宿主 |
| `target/ci-inputs/busybox/usr/bin/busybox`、`target/sbase`、`scripts/ci-inputs.lock.json` 摘要 | 本次只读 | 与冻结值一致（sha/size/commit/license 见“基线与输入”） | 输入身份 |
| QEMU 全部命令（见 lead 矩阵）、`cargo`/`xtask`/完整 workspace/lint/Lean/`docs.py build/check` | **未运行** | 仅引用原轨报告结果；不得据本表写成已执行 | QEMU/整仓/Lean/文档 |

## 失败、反例与限制

**本片开发中修复的检查器问题（保留）**：

1. `stage7_1_state_auth_check` 首版把 `fresh_model` 初始 cap 4 指向与父不同对象，触发
   `cdt_wellformed`；改为同对象父子。`op_revoke` BFS/结构性根处理及 `ns_destroy` 对
   `ns:2` 键错误修正；`check_invariants` 不再把已销毁对象上的活跃 cap 记录误报为不变量
   失败（改由访问时 `TargetDead` 表达）。两次 unittest 失败后修复，最终 18 项通过。
2. `stage7_1_compat_replay` 首版 D12 成员解析把 `sort` 行保留为 `sort\`（stdin→stdout）`；
   规范化后 8 成员匹配。`check_enosys_closure` 正例计数初版 `trapped=3` 与终态和不等，
   改为 2 并补齐 `cases_completed`；负例均按预期拒绝。隔离副本中 `busybox` 不存在导致
   测试硬断言 `sha256=dbac...` 失败；改为始终校验锁/台账哈希，仅缓存存在时报告
   `present sha256=...`，缓存缺失记 `missing`。

**原轨失败、超时与未复现项（照实保留，不得被本片宿主通过覆盖）**：

- 路由与 SMP 后继报告（7.1 计划引用）：普通验收曾 71/72；E6 第二轮超时且无输出，单独
  重跑两轮成功；隔离用例超时后带观测重跑通过。原配置失败未替换、原因未复现仍标未知。
- 7-B：首轮 4 核 `test-driver-death-r4` 在 `app_submitted` 后、`died` 前触发
  `tlb.rs:372` 卸载确认超时（尚未下发四轮撤销），修正 `fetch_max` 确认发布与停核等待
  后通过；唯一根因未定。2/4 核 ACK 计数记录为 4、6 与 17、16（另一版本 17、16/4、6），
  逐轮验收为窗口正增量，不设固定吞吐量。
- 7-C：`test-storage` 首次在 `seq=11 (cow_ready)` 后 30 s 挂起（`IoQuotaLedger` 放栈，
  4 页服务栈溢出），改静态 Spinlock 后 24 条通过；首轮完整 `test` 129 条 PASS 但 W7
  两轮失败（`MAX_FRAME_OWNERS=2048`），扩至 2304 后仅 focused W7 双轮复跑，整套未在
  修复后重跑；Lean `lake build` 因线程资源失败仅 `Formal.CpuQuota` 与 Check 通过。
- 7-D：敏感实验临时移除 Store client 退休循环后 `S9REVOKE|case=session_slots;status=60`
  与 `S9REVOKEDONE|fail=1`，恢复后重跑通过；`lake build` 整套受环境线程资源失败。
- 7-E：初版代理 v2 tag 冲突（`ASYNC_PROXY_OFFSET=6` 与直连 `ASYNC_CONFIRM` 重叠）致
  代理停于 `S7LXP|phase=session`，改 `0x30` 后通过；lean 代理页数 846→770；一次整仓
  workspace/lint 受无关未完成文件阻挡，未记 `PASS`。
- 7-F：`test-storage` 首次第四窗口重开 30 s 超时停在 `cow_ready`（并行编译），限并发
  串行重跑通过；`test-storage` 首版栈挂起（同 7-C）；IOMMU 负例初版被设备语义掩盖，
  改为正例已知字节 + 哨兵页逐字节判决。
- 7-G/R4：0f979db 首次 60 s 超时停在 `app_up=1`、`other_during_takeover=0`，栈 4→8 页
  与管理器 tick 等待修正；1347262 首次 `DRVDEATH|app_up=1` 后超时并伴 VT-d 对
  `00:04:00 iova=0x267000 write=0 slpte=0x267002` 告警，根因定位为块 used ring 页读权限
  后修正 DMA 权限；均保留原记录。
- 7-H：AArch64 初次缺 QEMU、SMP 初次缺 `llvm-ar` 均退出 1；补齐串行后通过；旧
  `target/ci/aarch64` 脏树记录不作候选证据。
- 阶段 6：首轮统一执行 11 案单次启动在 `uname` 审计输出时 30 s 超时，改为每案例独立
  启动双轮；首轮普通/特性 workspace 失败（Task 18 与调度别名）修正后通过；sbase 缺
  缓存导致 E1–E6/C1–L1–L3 首次失败，恢复锁定快照后通过。

**本片限制**：

- 所有 7.1-B/C 新判据是宿主模型/静态解析；未验证真实内核/硬件失效、QEMU 多核时序、
  Linux 动态应用续行、默认 C 客户端 DG-5 查询或物理持久化。
- 宿主检查器不复刻完整 Rust/C 实现：kernel 的 generation/退休历史、审计容量、帧页零
  数据、DMA 完成与并发不在模型内；`check_enosys_closure` 是 `stage6.rs` 判据的宿主镜像，
  非实际 QEMU 解析器。`lean_view` 只比较所列字段，不代表 Lean 细化证明。
- 五步联合场景、场景甲/乙的 QEMU 注入只能由 lead 串行执行；分镜像结果保持组合缺口
  未验证，不得拼接成端到端通过。报告未填写任何未运行的 QEMU 结果或镜像哈希。
- 共享工作树混入其他成员未提交修改，隔离副本仅含 `0fa3510` 基线 + 本片 owned 文件，
  用于宿主验收；不据此推断当前 HEAD 或脏树行为。

## 阶段/profile 影响

不改阶段 7 九轨退出条件、勾选、白名单、profile、预算、守卫或任何共享文件；不修改
`docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、
`docs/catalog.json`、`docs/architecture/catalog.md`、`Cargo.toml`、`Cargo.lock`、
`rust-toolchain.toml`、`xtask/src/main.rs`、`prima-abi` 或其它成员 owned 文件；
新报告索引/目录由 lead 登记。本片不勾选阶段 7、7.1 或任何九轨退出条件，不构成组织级
独立复核，不把 0.1「开发者预览」命名冻结为新门槛。

## 后继关系

补充[九轨缺口审查](2026-12-26-stage7-gap-review.md)【联合场景与对照组】/【待关闭项与
取证方法】、[7.1 联合回归计划](../plans/2026-12-21-stage7-1-consolidation.md)【7.1-B/
7.1-C/候选退出条件】、[任务拆分与联合验收](../plans/2026-12-25-roadmap-execution.md)
【场景甲/乙】及 [契约对齐](2026-12-27-stage7-contract-alignment.md)。重审触发：候选
镜像/探针变化、R3/R4 实现或契约变化、出现旧权限复活/提前回收/重复副作用/无关域停滞、
QEMU 分镜像通过但联合场景仍无同镜像证据时保持本报告“组合缺口未验证”结论。
