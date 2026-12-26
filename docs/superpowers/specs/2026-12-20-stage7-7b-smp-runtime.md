---
id: spec-stage7-7b-smp-runtime
kind: specification
authority: scoped-smp-runtime-contract
status: implementation-contract
lifecycle: current
updated: 2026-12-26
---

# 7-B 非探针 SMP 运行配置与运行期并发契约

## 范围与效力

本文件冻结 7-B 的四项退出检查所用的**非探针生产运行配置**、并发不变量、压测/曲线夹具及
证据边界。它承接[S7-B.1 状态分区设计](2026-11-27-stage7-smp-state-partition.md)与
[阶段 7 范围裁决](2026-10-31-stage7-scope-decisions.md)；不替代阶段跟踪器的退出勾选，
不把 `sched-percpu-probe`、`shootdown-probe` 等专用探针镜像当作生产基准。

四项退出条件对应如下：

| 退出项 | 生产配置与观察 |
|---|---|
| 2/4 vCPU 启动 | `smp-runtime` 镜像在 `-smp 2/4` 下正常完成既有启动套件；`SMP\|begin`、`SMP\|aps=..`、`SMP\|PASS`、`SMP\|runtime=` 见证在线 CPU、每 CPU 恢复次数与运行期 TLB 计数 |
| 并行 fork/exec 无丢唤醒 | 专用压测镜像（`smp-stress`）在 2/4 vCPU 下由真实 `SYS_TASK_CREATE` 创建 4 个 worker，各在真实用户根中执行 4 轮 `SYS_FORK`→子进程 `SYS_EXEC_REPLACE` 第二映像→`SYS_SEND` 唤醒父进程阻塞 `SYS_RECV`→子进程 `SYS_PROCESS_EXIT`→父进程 `SYS_WAIT4` 回收；驱动核对共享邮箱并写出唯一 `SMPS\|workers=4;rounds=4;ok=1;cycles=..` |
| TLB shootdown 正确 | 同一非探针镜像的运行期 `memseg_map/unmap`、COW、exec 卸载与退休根路径触发真实跨 CPU shootdown；`SMP\|runtime=` 报告 `shootdowns/targets/confirmed/activations/retired`，`batch>0` 时全部目标确认且无超时（超时 fail-stop）；现有 `shootdown-probe` 共享根正反例矩阵保留为协议反例证据 |
| 扩展性曲线 | 1/2/4 vCPU 使用同一 `smp-stress` 镜像、同一 `qemu_args_sched`（MTTCG）运行 5 轮，记录驱动观测的 guest TSC 周期（从完成 4 worker 的创建和栈映射到收齐 4 份完成汇总），报告原始样本与中位数，不冻结性能门槛 |

## 能力特性分层

生产镜像只启用 `smp-runtime`，其依赖链为：

- `smp-ap = ["smp-probe"]`：ACPI/MADT、LAPIC 映射、AP 跳板与在线握手。
- `percpu-gs`：每 CPU `CpuLocal`（索引、APIC ID、当前 Task、入口槽），`current_index()`
  经 `%gs:0` 读取；普通镜像不启用时保持原行为。
- `percpu-entry`：CPL0/CPL3 `int 0x80`/#PF、`USER_FRAME`、`syscall` 快路径每 CPU 槽与
  每 CPU 快路径栈/`USER_RSP`；`resume` 经每 CPU 跳板进入用户态。
- `percpu-sched`：每 CPU 就绪队列、owner、唯一运行者守卫、队列延迟发布（子任务在创建者
  阻塞/让出后按在线 CPU 负载入队，避免 `SYS_TASK_CREATE` 子任务在栈/数据段映射前过早
  在另一核运行）、阻塞/唤醒按 owner 路由、终止位门控。
- `tlb-runtime`：跨 CPU 失效协议（每 CPU 当前根快照、目标集、单调 ticket、有界确认、
  激活等待与退休根延迟回收）；启动完成后由 BSP `activate()` 启用，并通过
  `set_spin_hook(tlb::service_pending)` 使关闭中断自旋等待锁的 CPU 也能确认失效。

`smp-stress` 仅是**专用测试镜像**附加项：在 `smp-runtime` 上把任务表容量扩至 26、能力槽
扩至 256、启用 `prima-user` 的 `prima-smp-stress` 驱动替代托管 C-probe 槽位，并开放压测
syscall 计数（成功 fork、成功 exec、跨 CPU 直投唤醒）与 `SMPS|` 见证；默认 `build` 镜像
和 `smp-runtime` 普通启动镜像的文件布局、功能位与输出事件不启用它。

## 运行期不变量

1. **AP 启动失败 fail-stop**：`smp-runtime` 镜像中 `start_aps` 失败不得静默降级为 BSP-only；
   记录 `SMP|FAIL` 并以 PANIC 退出，供验收器确定性拒绝。
2. **每 CPU 调度与放置**：一个 Ready 任务只属于一个 owner CPU 队列；`SYS_TASK_CREATE`
   的独立根任务在创建者让出/阻塞后按在线 CPU 负载放置；`SYS_FORK`/`SYS_EXEC_REPLACE`
   子任务随父/调用者 CPU 发布（不迁移、不做 work stealing）；唤醒按目标 owner 路由。
3. **阻塞/直投原子性**：`SYS_RECV` 在登记输出指针并写零元数据后，在接收状态锁内原子地
   完成“取消息或置 `BlockedRecv`”；发送方直投判定以锁内结果为准，并唤醒目标 owner 队列；
   消除接收帧被直投覆盖或发送/阻塞竞态导致的丢唤醒。
4. **终止与跨核销毁**：跨核 `TASK_DESTROY`/进程退出先置终止位并用 CS 感知停核屏障把成员
   停到安全点，再拆除根/能力；超时撤回终止位并返回 `EAGAIN`，不拆可能仍在使用的根。
5. **TLB 失效确认**：写入新叶/换根前清叶并取得目标集；确认前不回收（延迟归还表帧/退休
   根）；所有非空目标集必须确认，超时 panic（fail-stop）；退休根只有在无在线 CPU 当前根
   指向它时才回收；`activate_current` 在根正被卸载时等待并参与服务确认。
6. **锁约束**：`StaticCell` 递归加锁与持锁阻塞/切任务仍禁止；`BOOTSTRAP_STATE` 锁内所需
   的跨 CPU 等待通过自旋钩子服务 pending TLB；压测镜像扩大容量只影响专用镜像，不改变
   默认 18 任务/192 能力槽预算。

## 2026-12-26 调度和回收约束

- SMP 运行队列按入队先后选择，跳过当前任务和受限候选。配额过滤调用会取任务状态锁，
  必须在队列锁外执行。队列以任务槽为单位登记修订号。即使一次唤醒合并到已有队列项，
  也要更新修订号，旧观察仅在 owner、入队状态和修订号仍匹配时才可删除队列项。
- 在线 CPU 的放置权重和队列长度来自同一次队列快照。放置是负载提示，不承诺最优均衡。
- 自毁和 exec 拆下的中间页表帧由执行 CPU 暂存。另一 CPU 切换 CR3 不得归还它们。
  SMP 只在本 CPU 安装目标任务根或确认空闲内核根后清空本地队列，PML4 仍经过独立的全核退休协议。
- 普通运行和压力镜像结束时，`SMP|runtime` 必须带 `owners=1`。锁内检查队列条目唯一、
  队列与位图一致、归属匹配、所有者在线、运行任务有 owner，并核对单运行者违规累计为零。
  这是退出快照和累计违规计数，不是每个时间点的完整状态证明。

## 压测与曲线夹具

- 镜像：`cargo run -p xtask --features smp-stress -- build` 构建 `smp-runtime + smp-stress`。
- 驱动 `user/probes/src/smp_stress.rs`：
  - 在 ring3 创建 1 页共享邮箱段和 4 个 worker；每个 worker 持有自身流程的 1 页代码段、
    1 页栈、接收/发送能力；驱动以阻塞 `SYS_RECV` 收齐 4 个完成汇总，逐个核对创建时的完整发送者 cookie、唯一槽号与邮箱
    `done=1`，写 `SMPS|workers=4;rounds=4;ok=1;cycles=<guest TSC>` 并按 C-probe 协议
    报告退出。
  - 每个 worker 4 轮：`SYS_FORK`，父进程阻塞 `SYS_RECV` 等子进程；子进程 exec 内嵌的
    单段 RX ELF，向父 worker 发送带轮次标记的消息后 `SYS_PROCESS_EXIT`；父进程校验载荷、
    `SYS_WAIT4` 回收子进程，执行 1 次 `memseg_map` 写入/读回/`memseg_unmap`（触发运行期
    shootdown），再执行固定用户态计算循环。最后一次 fork 后才映射邮箱并写入成功值，避免继承可写映射发生 COW。失败分支使用独立失败载荷，
    驱动拒绝并输出失败标记。
- 校验：`xtask::protocol::smp_runtime_summary` 要求 2/4 vCPU 启动见证与
  四个恢复计数（在线核非零、离线核为零）、`shootdowns>0,confirmed==shootdowns`，
  每批至少一个远端目标，累计目标数不得超过批数乘以在线远端核数；`validate_smp_stress` 要求恰好一条
  `SMPS|workers=4;rounds=4;ok=1;cycles>0`、内核计数 `forks>=16/execs>=16` 与多核
  `wakes>0`、以及 `boot_complete|status=ok`；`smp_curve_cycles` 支持 1/2/4 vCPU。
- 命令：`test-smp-runtime`（2/4 vCPU 各两轮）、`test-smp-stress`（先做 1 vCPU 启动背压回归，编号 0 不计入曲线，再做 2/4 vCPU 各两轮）、
  `bench-smp-runtime`（1/2/4 vCPU 各 5 轮原始样本）。
- 边界：TLB 跨共享根失效的正确性由 `shootdown-probe` 的受控共享根正反例矩阵覆盖；生产
  运行镜像只允许单 owner CPU 共享 root（§5.1），故运行期压力主要覆盖不同根的保守广播、
  目标确认、COW/exec/退休根路径与真实阻塞唤醒，不冒充共享根跨 CPU 并发写反例；曲线受
  MTTCG/宿主 CPU 争用影响，仅作为 7-B 可复核基线样本，不据此冻结性能门槛。

## 后继关系

- 实现、命令、原始结果与失败记录见[7-B 报告](../reports/2026-12-20-stage7-7b-smp-runtime.md)。
- 阶段跟踪器维护 7-B 勾选与未覆盖项；7-C/7-D/7-G 等其它子轨不在本契约范围。
