---
id: report-stage7-7b-smp-runtime
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: current
updated: 2026-12-26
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

## 2026-12-26 并发与资源归属复核

基线 31b9ea4，承接[四核停滞与直投修复](2026-12-20-fuchsia-routes-smp.md)。
以下问题来自代码审查和本次试验，不能追认为历史停滞的唯一原因。

### 竞争窗口

- 抢占过滤在队列锁内查询配额，而 `quota::task_domain` 可取 bootstrap 锁，与规定的
  bootstrap → 队列顺序相反。现在先复制本核候选再过滤。放置时不再逐 CPU 重新取锁读取长度。
  运行镜像按 FIFO 选择合格任务，避免始终选最小 id 造成的偏向。
- 旧路径在锁外读取非 Ready，随后跨核唤醒遇到已入队项时可能合并，最后旧观察删掉该项。
  现在连合并唤醒都更新修订号，丢弃前在锁内复核。宿主测试重放该交错并检查错核、重复和离线归属。
- 原有中间页表帧全局队列只在换根后清理，却未区分是哪颗 CPU 完成换根。改为每 CPU
  独立队列和锁，宿主测试确认清空 CPU1 不影响 CPU0。每队列 6145 个 u64 槽，
  四核配置较单队列多 147480 字节帧号存储，另有计数和锁。单核仍只有一个队列。

### 失效与复测边界

原汇总分支成功和失败使用相同载荷，驱动未核对邮箱。首轮补校验后，2 核虽已完成
16 次 fork 和 16 次 exec，却只看到失败字节和缺少 SMPS，正确拒绝。首轮未记录确切失败码。
随后让 worker 在最后一次 fork 后凭派生段能力映射邮箱，避免写时复制影响回执，
失败分支发送不同载荷。驱动按创建时的 cookie、槽位和邮箱同时核对，接收错误立即失败。
这改变了测量窗口内的工作量，早期曲线仅留作历史记录。

启用 smp-stress 的宿主测试最初在 fault_frame_defaults_to_zero 触发 SIGSEGV。
测试构建现在沿用模拟 BSP，裸机仍读 GS。随后三项单核假设不适用于压力配置：
允许不同任务同时 Running，仍拒绝同任务二次运行；额外 8 个任务槽需逐个测满；
压力结构实测 17080 字节，单独固定该上限。普通构建保留原 13 KiB 检查，启动栈未扩容。

### 复核命令和口径

下列本地命令 PATH 前置 /usr/lib/llvm-18/bin。四核
`cargo run -q -p xtask --features smp-diagnostics -- test-smp-diagnostics` 退出 0。
正常与强制接收元数据竞态分别完成 16 次 fork、16 次 exec 和 234 批 shootdown。
放行前和 AP1 调度前的停滞注入均按预期在 30 秒超时，按各 CPU 标记区分。
延迟确认注入看到目标掩码 0x1、确认掩码 0x0 并按预期终止。诊断后又在
`idle_for` 确认已换内核根的位置冲刷本地队列，避免没有后续用户任务时滞留。
五种注入结果对应此次空闲路径补充前的版本。

`cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、
`python3 scripts/check_workspaces.py`、`python3 scripts/test_ci.py`（17 项）通过。
CI host 组新增压力配置内核测试。此轮未执行默认全量 BIOS 套件，后续复测见下。远端 Actions 未执行。

### 补齐空闲回收后的验证

- `cargo test --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-stress --lib -- --test-threads=1`
  及把特性替换为 `smp-runtime` 的同一命令均退出 0，各 626 通过、1 忽略。包括合并唤醒、
  错误 owner 和远端队列隔离测试。`cargo xtask lint` 退出 0。
- `cargo run -q -p xtask --features smp-stress -- test-smp-stress` 退出 0。
  四轮均有四个独立 worker 回执、各 CPU 恢复计数大于零、`owners=1`。
  唤醒为内核统计的所有跨核直投，包含管理器和 tty 通信，不专指 worker 汇总。

| vCPU | 轮次 | fork / exec | 跨核唤醒 | TLB 已确认批次 / 发起批次 | 累计目标数 |
|---|---|---|---|---|---|
| 2 | 1 | 16 / 16 | 69 | 221 / 221 | 221 |
| 2 | 2 | 16 / 16 | 69 | 229 / 229 | 229 |
| 4 | 1 | 16 / 16 | 138 | 234 / 234 | 667 |
| 4 | 2 | 16 / 16 | 137 | 233 / 233 | 668 |

### 单核启动背压与联合回归

补齐空闲回收后，普通 2/4 核各两轮通过，首次重新执行
`cargo run -q -p xtask --features smp-stress -- bench-smp-runtime` 在首个单核样本
180 秒超时（退出 1），串口最后一个事件为 `cow_ready`。独立镜像复现时两次采样
RIP 均在 `idle_for`。临时诊断显示入队/出队各 44，无守卫违规或过期丢弃，
管理器与服务等待接收；快路径跟踪显示驱动只发出一次端口应答，管理器等待两次。
临时诊断已移除。此次观察不能反推历史四核超时的原因。

管理器向基础服务发出 6 条移交消息、10 条操作请求，另有驱动的 4 条消息。
接收者尚未排空队列时，突发发送可能超过单发送空间 16 条的配额。原路径忽略
发送错误并标记已发。现对这两组握手的 `EAGAIN` 让出后原位重试，最多让出 32 次。
失败发送不转移能力，已成功消息不重放。未改变内核配额。长期耗尽、永久错误或
接收服务失效时，调用方仍可能等待缺失的回复，本次不证明任意故障下活性。

内核和宿主同时校验离线核恢复数为零，每批失效至少有一个目标，累计目标数
不超过批数乘以远端核数。双核 3 批与 2 或 4 个目标均为拒绝样例。
BIOS CI 先运行普通、压力和 shootdown 三组，再运行默认套件。压力命令新增
单核样本 0，专门覆盖没有 AP 并行排空队列的启动路径，与正式曲线分开。
`python3 scripts/test_ci.py` 18 项通过。

修复后重新执行同一曲线命令，退出 0。表中为 guest TSC 周期，起点在创建和映射完成后，
终点为收到四份独立回执。采样前段与宿主编译和测试有重叠，未与其他 QEMU 套件并行。

| vCPU | 样本 1 | 样本 2 | 样本 3 | 样本 4 | 样本 5 | 中位数 |
|---|---|---|---|---|---|---|
| 1 | 6181850661 | 7300534248 | 6406698207 | 6353573541 | 6326381397 | 6353573541 |
| 2 | 5731349631 | 8332345770 | 5935543446 | 5872092051 | 6628248522 | 5935543446 |
| 4 | 9504836418 | 8214879351 | 8528024085 | 8647758168 | 9712529631 | 8647758168 |

15 轮均完成，四核中位数高于单核。仅证明受测负载持续完成，不证明加速、长期公平性或消除全部共享锁竞争。

15 条运行期记录合计 240 次 fork、240 次 exec、1036 次跨核唤醒，
2264 批失效全部确认（累计 4441 个目标），每轮 `owners=1`。另行执行以下回归均退出 0：

- `cargo run -q -p xtask --features smp-stress -- test-smp-stress` 单核样本 0 完成，
  2/4 核各两轮，共 417 次跨核唤醒，918 批失效全部确认。
- `cargo run -q -p xtask --features smp-runtime -- test-smp-runtime` 两种核数各两轮。
- `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` 两种核数各两轮，
  包括迟到确认、重复确认、超时、换根与退休保护。
- 重新运行上述两个工作区、两种 SMP 内核配置、工作区检查与 lint 均通过。

默认 `cargo xtask test` 在沙箱内退出 1，70 次 QEMU 运行通过（含 N1 两轮）。
两项失败均在 Linux 主机参考程序，N1 套接字测试返回错误，R3 报
`PermissionDenied` 并跳过对应镜像。沙箱外单独执行 `env -i target/prima-os/net-linux`
退出 0（11 项均为 1，ok=1，err=0），`cargo xtask test-rust R3` 退出 0，
Linux 参考与 QEMU 两轮均通过。未将分项复测计为全套单次成功。
