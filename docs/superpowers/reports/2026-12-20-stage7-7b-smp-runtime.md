---
id: report-stage7-7b-smp-runtime
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: current
updated: 2026-12-20
---

# 7-B 非探针 SMP 运行镜像：2/4 vCPU 启动、并行 fork/exec、运行期 TLB 与扩展曲线

## 结论与范围

本片按[S7-B.1 状态分区设计](../specs/2026-11-27-stage7-smp-state-partition.md)与
[7-B 非探针 SMP 运行契约](../specs/2026-12-20-stage7-7b-smp-runtime.md)完成 7-B 的四项
退出观察：非探针 `smp-runtime` 镜像在 `-smp 2/4` 下正常启动并让每 CPU 运行真实任务；
专用 `smp-stress` 压测镜像在 2/4 vCPU 下完成 4 worker 并行 fork/exec/阻塞唤醒与
`wait4` 回收，内核计数与驱动见证一致；同一镜像的运行期 `memseg_map/unmap`、COW、exec
卸载与退休根路径发出并确认了全部跨 CPU TLB shootdown；并采集了 1/2/4 vCPU 各 5 轮的
guest TSC 曲线样本。

**结论边界**：压测与曲线只覆盖 x86_64 QEMU MTTCG 2/4 vCPU、单 owner CPU 共享 root 的
生产放置约束；不做运行中任务迁移/work stealing，不外推共享根并发写反例或性能门槛冻结。
共享根跨 CPU 失效顺序与缺确认/重复投递/延迟确认反例继续由既有 `shootdown-probe`
矩阵承担；本次没有修改默认镜像布局或默认单核事件。本报告不把 7-C（配额/计费）或组织级
复核作为本片结论。

## 实现

### 特性与启动接线

- `kernel/Cargo.toml`：把原先只在探针镜像可用的 SMP 能力拆成非探针特性
  `percpu-gs`、`percpu-entry`、`percpu-sched`、`tlb-runtime`、`smp-runtime`；探针特性
  （`gs3-probe`/`entry-percpu-probe`/`sched-percpu-probe`/`shootdown-probe` 等）保留为
  附加组合，普通镜像不启用任何 SMP 特性。新增专用测试特性 `smp-stress = ["smp-runtime"]`。
- `prima-x86_64-ostd/Cargo.toml`、`prima-x86_64-ostd/src/entry.rs`：把每 CPU 入口（CPL0/CPL3
  `int 0x80`/`#PF`、快路径 `syscall`/`swapgs`、`USER_RSP`/保存块槽、`resume` 跳板与
  每 CPU `SYSCALL_STACKS`）作为 `percpu-entry` 能力；为异常/断点入口补齐 CPL3→CPL0
  `swapgs`（修复 4 vCPU 下提前 `#PF`/int3 后 GS 基址错乱导致的嵌套故障）。
- `kernel/src/cpu.rs`：每 CPU GS 区与 `current_index()`；非探针 `percpu-entry` 下提供
  32 KiB 每 CPU 快路径内核栈，`install_gs` 初始化每 CPU 入口槽。
- `kernel/src/smp.rs`：AP 启动入口进入 `smp_runtime::ap_enter`（启用 LAPIC、标记在线、
  启用 GS swapgs 与快路径 MSR 后进入每 CPU 调度空闲循环）；APIC ID 0 是合法 BSP，新增
  `APIC_VALID` 位图避免把 ID 0 误判为未登记而让跨核 shootdown 向 BSP 失败。
- `kernel/src/smp_runtime.rs`：新增 `GO` 启动闸门与 `release_aps()`（BSP 完成内核根、
  引导状态、时间域与 TLB 钩子后再放行 AP）；`RuntimeWitness` 汇总在线 CPU、每 CPU 恢复
  次数、运行期 TLB 计数（批次/目标/确认/激活等待/退休根）与 `smp-stress` 的 fork/exec/
  跨核直投唤醒计数，经 `SMP|runtime=` 输出。
- `kernel/src/main.rs`：`smp-runtime` 正常启动路径在 `start_aps` 成功后记录 AP 数并
  在引导状态/任务根/时间域/TLB 就绪后 `activate()`、安装 `set_spin_hook(tlb::service_pending)`
  并 `release_aps()`；`start_aps` 失败按范围裁决 fail-stop（`SMP|FAIL` + PANIC 退出）。
- `kernel/src/syscall.rs`：
  - 阻塞接收改为“先准备保存帧与 `BlockedRecv` 前置，再原子取消息或置阻塞”，修复另一核
    直投写入 payload 后本 CPU 把保存帧 `rax=0` 覆盖导致接收者永久等待的真实丢唤醒。
  - `SYS_TASK_CREATE` 在 `smp-runtime` 下先登记 owner/目标 CPU 与延迟发布表，在创建者
    首次让出/阻塞/退出时按 `flush_pending_children` 实际入队；避免子任务在创建者完成
    `memseg_map` 栈/数据段之前就在另一核取指缺页。
  - `SYS_YIELD`/`SYS_RECV`/`SYS_PROCESS_EXIT`/`SYS_TASK_DESTROY` 的唤醒与销毁接入按
    owner 路由、终止位门控与跨 CPU CS 感知停核屏障；跨核销毁在超时或失败时撤回终止位
    返回 `EAGAIN`，不拆仍在使用的根。
  - `smp-stress` 下对成功 fork/exec/跨核直投唤醒计数，供验收器交叉核对。
- `kernel/src/sched.rs`：每 CPU 就绪队列/owner/唯一运行者守卫、按在线 CPU 负载的创建
  放置、`deferred` 延迟发布、阻塞/唤醒入队、空闲循环的短暂开中断窗口（使物理期限与
  TLB/停核 IPI 能在空闲内核态送达）、`fault_idle`（故障任务无本 CPU 后继时释放运行位
  进入空闲）、`smp-stress` 专用任务表容量 26 以容纳 4 worker + 并行 fork 子任务。
- `kernel/src/tlb.rs`：运行期 shootdown 计数（批次/目标/确认/激活等待/退休根回收），
  不改变确认前不回收、目标先观测后 `invlpg`、有界确认与超时 fail-stop 协议；
  `activate_current` 等待卸载完成并在锁自旋钩子中服务 pending。
- `kernel/src/bootstrap.rs`：`smp-stress` 下任务表 26、能力槽 256（仅专用测试镜像；
  默认仍为 18/192）；`check_fork_inner`、`task_create` 与 `wait4` 路径支持压测镜像的
  并行 fork/exec/回收。普通配置的容量与守卫保持不变。
- `prima-user/src/smp_stress.rs`（新二进制 `prima-smp-stress`，仅 `smp-stress` 镜像
  替代托管 C-probe 槽位）：ring3 创建 4 个真实 worker（1 页代码+1 页栈+共享邮箱页+
  自派生/传递能力），每 worker 4 轮 `SYS_FORK`→子进程 `SYS_EXEC_REPLACE` 单段 RX ELF
  →子进程 `SYS_SEND` 唤醒父进程阻塞 `SYS_RECV`→`SYS_PROCESS_EXIT`→父进程
  `SYS_WAIT4` 回收→`SYS_MEMSEG_MAP`/`UNMAP` 触发运行期 shootdown 并读回校验→固定
  用户态计算循环；驱动核对 4 份完成汇总、读共享邮箱 `done=1`，输出唯一
  `SMPS|workers=4;rounds=4;ok=1;cycles=..` 后按 C-probe 协议报告退出。
- `xtask`：`smp-stress` 特性把预编译 `prima-smp-stress` 装入 C-probe 槽位（默认镜像
  不变）；新增 `test-smp-stress`（2/4 vCPU 各两轮）与 `bench-smp-runtime`
  （1/2/4 vCPU 各 5 轮），新增 `validate_smp_stress`/`smp_curve_cycles` 严格解析
  `SMPS|`、内核计数、`SMP|runtime=` 字段与 `boot_complete`；`SMP_STRESS_TIMEOUT=60s`
  仅用于 SMP 并发/压测命令以吸收 MTTCG 宿主争用。

## 调试中发现并修复的并发缺陷

1. **直投覆盖接收帧（丢唤醒）**：`recv_call` 在目标已置 `BlockedRecv` 后才把 `rax=0`
   写回保存帧，覆盖另一核刚直投的 payload；2 vCPU 压测复现接收者永久空等。改为进入
   阻塞前写好帧与阻塞调用号，在状态锁内“重查或置阻塞”。
2. **子任务过早运行**：`SYS_TASK_CREATE` 子任务刚创建即被放到另一核，而创建者尚未
   执行 `memseg_map` 栈/数据段，子任务在 `memseg_map` 完成前取指/读 GOT 缺页。改为
   `smp-runtime` 下延迟到创建者让出/阻塞/退出时按目标 CPU 入队。
3. **BSP APIC ID 0 被当作未登记**：跨 CPU shootdown 向 CPU0 发 IPI 用 `apic != 0` 判定
   失败。改为独立 `APIC_VALID` 位图。
4. **跨核销毁运行中任务返回 `EACCES`**：SMP 下父子并发使 `task_destroy` 看到目标仍
   `Running`；改为终止位 + CS 感知停核屏障静止后再拆除，超时 `EAGAIN`。
5. **压测驱动自身缺陷（已在确定性夹具中修复）**：`sub rsp, 128` 的 imm8 被符号扩展为
   -128 导致栈向上越界 #PF；exec 后新根不保留旧邮箱/代码页映射而执行旧地址写 #PF；
   压测 runner 的 `wait4` 回收前父进程已阻塞、任务/能力槽耗尽导致 `ENOSPC`；TTY 字节
   经管理器→tty 转发在 4 vCPU 下瞬时队列溢出丢字节/自检行插入见证行。分别改为 96 字节
   栈帧、exec 后仅用寄存器与 exec 栈、逐子进程 `wait4` 回收、专用驱动 26/256 槽位与
   发送重试/逐字节排空/四填充字节先完成 tty 自检。
6. **压力脚本中保留的失败复现**：4 vCPU 手动验证曾因与同机其他 7-C 构建/QEMU 争用
   镜像锁或宿主 CPU 而超时（日志停在 seq11 或 QEMU 报 `Failed to get "write" lock`），
   当时推测与宿主争用有关；复测前应等待同工作区其他写入结束并串行运行 QEMU。

## 命令与结果

| 命令 | 结果 | 证据范围 |
|---|---|---|
| `cargo run -q -p xtask --features smp-runtime -- test-smp-runtime` | 2/4 vCPU 各两轮 PASS；每 CPU 均实际恢复用户任务，`SMP|runtime=` 报 `shootdowns>0;targets>0;confirmed==shootdowns` | QEMU 非探针运行镜像 |
| `cargo run -q -p xtask --features smp-stress -- test-smp-stress` | 2/4 vCPU 各两轮 PASS；`SMPS|workers=4;rounds=4;ok=1;cycles>0`，内核 `forks=16;execs=16;wakes>0`，`shootdowns` 全部确认 | QEMU 非探针运行+专用压测 |
| `cargo run -q -p xtask --features smp-stress -- bench-smp-runtime` | 1/2/4 vCPU 各 5 轮原始样本见下表 | QEMU 非探针运行+压测夹具 |
| `cargo test --workspace` | 退出 0，1516 通过、1 忽略 | host |
| `cargo xtask lint` | 退出 0 | host/静态/裸机编译 |
| `python3 scripts/docs.py` 依次执行 self-test、build、check | 退出 0（另含 check --base 4cccda6） | docs |

### 1/2/4 vCPU 曲线原始样本

驱动观测的 guest TSC 周期（从创建 4 worker 到收齐 4 份完成汇总；同一 `smp-stress`
镜像与 `qemu_args_sched` MTTCG 参数；每配置 5 轮）：

| vCPU | 第 1 轮 | 第 2 轮 | 第 3 轮 | 第 4 轮 | 第 5 轮 | 中位数 |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 6122736123 | 6046020813 | 6094598685 | 6039946311 | 6218465358 | 6094598685 |
| 2 | 6608472906 | 5696932521 | 5639600106 | 5853002421 | 6000465366 | 5853002421 |
| 4 | 6878917458 | 6608348985 | 7052018862 | 7681979802 | 7450241883 | 7052018862 |

以上来自合并后最后一次独立执行 bench-smp-runtime（退出 0，15/15）。
2 核中位数略低于单核，4 核高于单核。两次未完成的运行单列如下，不混合样本。
一次完整通过不排除间歇性超时。

## 合并后回归与修复

合并后首次执行 `cargo run -q -p xtask --features shootdown-probe -- test-shootdown`
退出 1。2 核启动时先出现 `SMP|PASS`，随后 `SMP|FAIL|shootdown-arm-timeout`。
`tlb-runtime` 引入 `percpu-sched` 后，AP 进入调度分支的停放循环，无法到达
`shootdown_probe::ap_run`。现在共享根探针单独进入原有 LAPIC 初始化与 AP 观察路径，
BSP 仅在完整矩阵通过后签发 PASS。调度队列的延迟预留函数只在 smp-runtime 编译。
同命令复测退出 0，2/4 核各两轮通过，旧/新翻译观察次数分别为 1/3，
超时反例与退休保持各 1。见[配额复测](2026-12-20-7c-quota-completion.md)。

曲线与压测共用数值校验，按契约要求 fork 和 exec 各至少 16，驱动恰好 4×4。
拒绝重复字段、未完成启动、缺失确认与多核零唤醒。单核曲线允许无跨核唤醒。
首次合并后曲线复跑在第 4 组 4 核启动时超时（180 秒，最后记录 cow_ready，退出 1），
前 11 次成功不计入完整曲线。该次与完整 BIOS 套件并行。随后单独运行也在第 5 组 4 核超时
（180 秒，退出 1，最后记录仍为 cow_ready）。此前 14 次通过。仅凭该串口位置无法
确定停滞点或排除内核问题，不能将两次超时都归因于并跑。

## 失败、限制与未覆盖

- MTTCG 下 guest 周期受宿主 CPU 争用与本机并发 7-C 构建影响；同一配置样本离散。
  曲线只作为 7-B 可复核基线，不冻结性能门槛、不宣称线性扩展；未做运行中任务迁移/
  work stealing（按设计决定留后继切片）。
- 生产放置遵守 §5.1 单 owner CPU 共享 root，压力主路径的 TLB 失效覆盖不同根的保守
  目标广播、COW/exec/卸载/退休根与真实目标确认；共享根并发写反例继续以
  `shootdown-probe` 矩阵为证据，不把生产压测当作共享根反例。
- `smp-stress` 扩大了任务表/能力槽并替换 C-probe 槽位，仅存在于专用测试特性；默认
  `build` 镜像与普通 `smp-runtime` 镜像不启用 `smp-stress`，其输出/布局保持原样。
- 未覆盖 x2APIC、AP 热插拔/失败重试、AP BIST、>4 CPU、IOMMU/DMA、性能阈值与
  `SYS_TASK_CREATE` 子任务负载均衡以外的迁移策略；7-C 配额维度与组织级复核不在本片。

## 后续静态检查与复测

见[双人格路由与四核直投竞态](2026-12-20-fuchsia-routes-smp.md)。后续证据保留本报告的原始失败与验证范围。
