---
id: report-stage7-1-r2-smp-contention-20261227
kind: report
authority: scoped-implementation-and-measurement-preparation
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R2 多核全局状态与竞争：热点审查、临界区收短、逐任务/无进展诊断与 1/2/4 vCPU 测量清单

## 结论与范围

本片按[阶段 7.1 计划](../plans/2026-12-21-stage7-1-consolidation.md) R2 与
[核心保障计划 02/05](../plans/2026-12-25-core-assurance.md) 完成 R2 的**只读审查**、
**owned 文件内的两处临界区/锁竞争修复**、**诊断扩展**（逐任务归因与最长无进展代理）
和**测量/归因脚本收紧**，并给 lead 串行 QEMU 执行列出固定输入的 1/2/4 vCPU 命令与判据。

**结论边界**：本片只运行宿主 Rust/Python 单测与隔离副本编译检查，**没有运行任何
QEMU、`cargo xtask`、完整 workspace、lint、`docs.py build/check` 或提交**。新诊断
`SMPT|`/`SMPG|` 尚无 QEMU 样本；1/2/4 vCPU 数值基线未采；**未冻结任何性能门槛**；
**R2 保持开放**，不勾选阶段 7/7.1 或九轨。组织级独立复核未做。

**Haiku 边界（lead 2026-12-27 口径）**：Haiku 借鉴提案的 R6 行仅作对照，**不得以
Haiku 或任何内核态实现的数字作为基线或门槛**；沿用 7.1 冻结测法与判据；单客户端均值
不足以关闭；7.1 同一候选上复核阶段 1–6 冻结行为与 Rattle 账本条目（本片未触及那些
路径，若后续候选变化触及则标“待复验”）；架构借鉴不新增实验、范围或退出门槛。

## 基线与输入

- 工作基线 `fbcec8c`（父 `0fa3510`；lead 已把 7.1-A 基线清单与 docs 更新合并提交）。
  开工时共享工作树另有其它成员未跟踪文件 `scripts/stage7_1_diagnose.py`、
  `scripts/test_stage7_1_diagnose.py`（非本片，未触碰）。
- 隔离验收副本：`git archive fbcec8c` 解包到 `/tmp/perf-stage7-1-iso`，仅叠加本片
  owned 文件后运行宿主测试与编译检查（记录见下）。本片 owned 修改/新增：
  `arch/x86_64/kernel/src/sched.rs`、`arch/x86_64/kernel/src/smp_runtime.rs`、
  `scripts/bench_stats.py`、`scripts/test_bench_stats.py`、
  `scripts/smp_curve_variants.py`、`scripts/test_smp_curve_variants.py`、
  `scripts/ipc_perf_analyze.py`、`scripts/test_ipc_perf_analyze.py`，以及本报告与
  R6 契约/报告。未改 `docs/authority/implementation-stages.md`、报告索引、
  `Cargo.toml/lock`、`xtask/src/main.rs`、`protocol.rs`、其它成员 owned 文件。
- overlay sha256（隔离副本实测，见 `/tmp/perf-overlay.sha256`；本报告写作时共享树与
  隔离副本逐项比对一致）：`sched.rs`
  `5b44039dc6760d4e7cd51691baecbe05150080d287f60d4568fba92a8f4f9d98`、`smp_runtime.rs`
  `013d4b1cf0604f7938fb7ad3fc53e627284f30ec7a8fee93f6cb814bb5abbf31`、
  `bench_stats.py` `6fa75a47f29e83293c7ed557bb5bada765a9f0be22eb278753f2ef2aecc6b758`、
  `test_bench_stats.py` `72b7f687e02686bfd3109fb49eef0666bbe4c7d32888937bb393f47849d95eb0`、
  `smp_curve_variants.py` `f1d554007503f4fb03e394c1da551212d62e7aba1b622d55c9d3823ec083f69e`、
  `test_smp_curve_variants.py` `32badd89696d792784974e180be75065ba01d2ec5ffcd2d74aaffd95ec7d1c73`、
  `ipc_perf_analyze.py` `480d4c28c657aa9e4476cc6a359f68972084752ebf5d98f340ab911c0d135f19`、
  `test_ipc_perf_analyze.py` `745d4e57f8bc98102dd9c49f489610729f6fb68457cfbf6361177a50528785aa`。
  提交前以 lead 收尾 `git status`/sha256 为准。
- 承接：[7-B 运行报告](2026-12-20-stage7-7b-smp-runtime.md)、
  [曲线复核](2026-12-26-stage7-7b-smp-curve-review.md)、
  [A/B/C/D 工具与样本](2026-12-27-stage7-r7-smp-results.md)、
  [状态分区设计](../specs/2026-11-27-stage7-smp-state-partition.md)、
  [G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。

## 审查内容与发现

### 锁/关中断/跨核等待总览（只读审查）

| 对象 | 位置 | 现状 | 风险/处理 |
|---|---|---|---|
| `StaticCell` 全局锁 | `arch/x86_64/ostd/src/sync.rs:42,50`、`sync/lock.rs:56` | 每次 `with`/`with_mut` 先关本 CPU IRQ 再 CAS 自旋；争用时走 `run_spin_hook`（运行期安装 `tlb::service_pending`），释放后恢复 IF | 单核低开销；SMP 下同一 `StaticCell` 是全系统串行点；持锁等待远端确认会拉长关中断区间（见 H1） |
| `BOOTSTRAP_STATE` 单锁 | `arch/x86_64/kernel/src/bootstrap.rs`（任务表/能力/命名空间/队列/审计/配额域） | 所有状态检查、IPC 授权/队列、任务状态迁移都在同一把锁 | 调度热路径每次选任务经 `quota::smp::eligible` + `bootstrap::task_status` 多次进出（H2） |
| 每 CPU 调度队列 | `arch/x86_64/kernel/src/sched.rs` `mod queues` | 单 `STATE` 锁保护所有 CPU 的 owner/running/queued/items；空闲 CPU 每轮自旋 `queues::peek` | H3/H4 本片修复；`peek_matching` 仍整体复制队列（≤MAX_TASKS 项），当前队列很短 |
| 锁顺序 | 约定 bootstrap → 队列 | `queues::*` 不调用 bootstrap；`peek_matching` 在释放 STATE 后才调用闭包（注释 `Quota filters ... Never call them under STATE`，`sched.rs:170`）；`flush_pending_children` 顺序为 PENDING → bootstrap::task_status → queues::owner/wake，不嵌套；`switch_to` 为 bootstrap → STATE → bootstrap 顺序非嵌套 | 未发现 bootstrap→STATE 栈式嵌套；但 H1 在持有 bootstrap 时等待跨核确认（不取 STATE，靠锁无关 handler 完成，故不死锁但串行化） |
| 关中断区间 | `idle_for`（空闲循环短暂 `sti; spin_loop; cli`）、`stop::quiesce`（有界自旋内 `service_pending`）、`tlb::publish_wait`/`acquire_serial`/`activate_current`（等待中服务 pending，有界 fail-stop） | 都保证“等确认时本核仍可确认别人的请求”；`stop::quiesce` 与 `publish_wait` 遇超时 fail-stop/返回 false/EAGAIN | 无静默成功；区间长短依赖 IPI 往返（H1） |
| 跨核唤醒 | `syscall.rs` `send_call` 直投 → `sched::wake_enqueue`（STATE 锁） | 唤醒按 owner 入队；`smp-curve-diag` 的 `wake_issued/matched/latency` 只覆盖 SYS_SEND 直投 | 未改语义；新增逐任务归因（SMPT） |
| 跨核结算 | `arch/x86_64/kernel/src/quota.rs::smp`（非本片 owned） | `end()` 在 syscall 出口（`syscall.rs:4440,5401`）与用户态 timer 各一次；`START[cpu].swap(0)` 使每 CPU 每区间只扣一次；`LIVE.with_mut` 内同步 `NOW_NS=max` 与 `charge_interval`；多核区间按域相加；`WAITING` 位图按任务，`resume`/`forget` 清理 | 审查未发现重复扣款路径（swap(0) + 锁内单调推进）；但配额只有域级 `charged`，无逐任务扣费，新增 `SMPT|` 逐任务归因（近似，见限制） |

### 实际热点与处理

| 编号 | 热点 | 证据 | 本片处理 |
|---|---|---|---|
| H1 | **持 `BOOTSTRAP_STATE` 全局锁等待跨核 TLB 确认**：`memseg_map/unmap/protect`、`vspace_access_enable`、`dev_mmio_map/unmap` 在 `BootstrapState` 方法（`with_mut` 闭包内）调用 `tlb::shootdown_range` 或 `unmap_leaf_confirmed`（`bootstrap.rs:7309,7349,9691,10509,10755,10808`；`unmap_leaf_confirmed` 定义 9683）；`publish_wait` 自旋等远端 ACK，期间本 CPU 关中断并持有全系统唯一 bootstrap 锁 | 确认者只跑锁无关 `tlb::service_pending`（IPI / ostd 自旋钩子 / 空闲循环），故不死锁；但整段 IPI 往返内其它 CPU 的 IPC、`task_status`、`task_domain`、syscall 等全部卡在同一把锁上；`dev_mmio_unmap` 逐页 `unmap_leaf_confirmed` 后又对整区间再发一次 `shootdown_range`（同区间双确认） | **非 owned**：当前不改共享文件；给 lead 的整改方向：把“取目标集→清叶→等待确认→归还”改为锁外等待（预留/提交拆分），或至少把 `shootdown_range` 移出 `with_mut`（需重新验证原子性/失败回滚）；diag 的 `tlb_wait_tsc`/`tlb_wait_max` 直接度量该等待 |
| H2 | **选任务热路径反复取 bootstrap 锁**：`pick_next_where`（`sched.rs:1123`）对队首候选调用 `quota::smp::eligible`（`quota.rs:308` → `task_domain` → `bootstrap::gate::with_state` 取 bootstrap 锁 + `LIVE` 锁）并在候选过期时 `bootstrap::task_status` 再取 bootstrap 锁；`idle_for` 同样在 `peek` 后调用 `eligible` | `sched.rs:1123-1140`、`quota.rs:288-299` | **非 owned**（`quota.rs`/`bootstrap.rs`）：建议 lead 评估在任务创建/销毁时维护锁无关的 per-task 域快照（或 `eligible` 快路径用原子标志跳过 bootstrap），并保留现有语义测试；本片只在 D 分解中保留 `lock_wait_tsc` 作为争用下界 |
| H3 | **空闲 CPU 每轮自旋抢全局队列锁**：`idle_for`（`sched.rs:1407`）循环每轮调用 `queues::peek(cpu)`，即使本核队列为空也关中断 CAS 全局 `STATE` | 修改前 `idle_for` 主循环 `queues::peek` 无条件取锁；MTTCG 下空闲 AP 与在跑 CPU 反复争同一缓存行 | **本片修复**：新增无锁长度提示 `LEN_HINT[cpu]`（在 `STATE` 锁内随 `len[cpu]` 以 Release 更新，`sched.rs:63-74`），`idle_for` 仅在 `nonempty_hint(cpu)` 时取锁；陈旧非零只多一次加锁复查，不会丢唤醒 |
| H4 | **每次任务切换重复取队列锁**：`switch_to` 依次 `wake(cur)`、`release(cur)`、`take(next)` 三次取同一 `STATE` 锁；`block_to`/`exit_to`/`fault_to` 各两次 | 修改前 `sched.rs` 切换函数 | **本片修复**：新增 `queues::wake_and_swap` 与 `queues::release_and_take`（`sched.rs:265,276`，共用 `take_locked`），一次持锁完成同样迁移；失败路径语义与原先顺序相同（`take` 失败 → `idle_for`）。`switch_to` 3→1 次、其余 2→1 次 |
| H5 | **per-task 状态分散在十余个 `StaticCell`**（`FRAMES/ROOTS/ROOT_GENERATIONS/KSTACK_TOPS/FS_BASES/GS_BASES/FPU_AREAS/RECV_OUTS/RECV_EXTENDED/PENDING_STATUS/KERNEL_RESUME_FRAMES`），每次 `resume` 多次关中断加锁 | `sched.rs:537-632` 等 | 记录为后续优化候选（合并为单 per-task 槽或按核分片），本片不改，避免扩大回归面 |
| H6 | TLB 目标集保守广播所有在线根（`tlb.rs:277-286` 的 `ponytail:` 注释） | `arch/x86_64/kernel/src/tlb.rs` | 设计取舍，保留；`targets` 计数在脚本按 `batches≤targets≤batches*(cpus-1)` 校验 |
| H7 | `queues::peek_matching` 在 STATE 锁内整体复制队列（≤MAX_TASKS 项） | `sched.rs:175-197` | 队列很短，保留；如后续并发任务增多可改为单次快照+闭包外筛选循环 |

### 诊断扩展（`smp-curve-diag`，默认镜像不编译）

`SMPD|` 的 15 字段保持不变（冻结串口事件与 R7 工具兼容）。新增独立行：

- `SMPT|task=<id>;resumes=<n>;active_tsc=<n>;wake_tsc=<n>;wake_max=<n>`：每个恢复过的任务
  一行（任务号升序，`resumes==0` 不输出）。`active_tsc` 把同 CPU 相邻两次 `resume` 的 TSC
  间隔归给**上一次恢复**的任务（含切换/空闲/任务自身内核时间，见限制）；`wake_tsc/max`
  把跨核唤醒到恢复的延迟归给**被恢复**的任务。
- `SMPG|resume_gap_max=<n>;resume_gap_cpu=<n>;window_tsc=<n>;resumes_total=<n>`：唯一一行。
  `resume_gap_max` 是单 CPU 相邻 `resume` 最大间隔（**最长无进展时间代理**），
  `gap<<2|cpu` 打包单个原子 CAS 取最大保证 gap/cpu 一致；`window_tsc` 为首/末次 resume 差。
- 计数只读原子量、不加锁、不分配；`note_resume` 现接收 `(cpu, task)`（`sched.rs:1711`
  附近调用点随本片更新）。任务号 0 或越界被忽略不 panic。
- 脚本 `bench_stats.py` 严格校验：有 `SMPD|` 必须恰有非空 `SMPT|` 与唯一 `SMPG|`，字段集
  固定、任务号严格递增且 `resumes>0`、`resume_gap_cpu<4`、`resumes_total>=Σresumes`；无
  `SMPD|` 却出现 `SMPT/SMPG` 拒绝；干净/诊断混算仍拒绝。汇总输出新增 `tasks`、`gap`、
  每轮 `task_diag/gap_diag`，以及 `throughput`（以 `forks` 为工作单位的每百万周期工作量、
  每单位周期）与 `speedup_over_1vcpu`。`SMP_ATTRIBUTION_NOTE` 追加逐任务/间隔口径与
  “非门槛”说明。`smp_curve_variants.py` manifest 记录/复核 `task_diag`/`gap_diag`，
  D 变体缺 `SMPT/SMPG` 拒绝。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_bench_stats.py'`（共享树与隔离副本各一次） | 本次 | 均退出 0；`Ran 40 tests … OK` | host 单测 |
| `python3 -B -m unittest discover -s scripts -p 'test_smp_curve_variants.py'`（共享树与隔离副本各一次） | 本次 | 均退出 0；`Ran 13 tests … OK` | host 单测 |
| 隔离副本 `cargo test --locked --offline --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-curve-diag --lib -- --test-threads=1` | 本次（`/tmp/perf-stage7-1-iso`） | 首次 636 passed / 1 failed（新诊断测试对 task=0 计总数的断言错误）；修正 `note_resume` 忽略 task 0 后退出 0，**637 passed / 1 ignored** | host（隔离） |
| 同上 `--features smp-runtime`、`--features smp-stress` | 本次（隔离） | 均退出 0；各 **634 passed / 1 ignored**（仅 3 条既有未使用告警，与本片改动无关） | host（隔离） |
| 隔离副本 `cargo check --locked --offline --manifest-path arch/x86_64/Cargo.toml --target x86_64-unknown-none -p prima-x86_64-kernel --features smp-curve-diag --lib` | 本次（隔离） | 退出 0（无告警） | 裸机编译（非 QEMU） |
| `rustfmt --edition 2024 --check arch/x86_64/kernel/src/sched.rs arch/x86_64/kernel/src/smp_runtime.rs` | 本次 | 退出 0 | 格式 |
| `python3 -B scripts/smp_curve_variants.py --variant D --plan --label demo` | 本次 | 退出 0；feature `smp-curve-diag` | host 只读 |
| `python3 -B scripts/bench_stats.py --smp-curve /tmp/no-such-dir` | 本次 | 退出 2；`no SMPSCURVE-*.log files` | host 反例 |
| QEMU 1/2/4 vCPU 采样（A/D 或 A/B/C/D）与 `test-smp-stress` | **未运行**（由 lead 串行） | — | — |
| 完整 workspace、`cargo xtask lint`、`docs.py build/check`、提交 | 本片**未运行**（由 lead 执行） | — | — |

## lead 串行 QEMU 测量计划（固定输入与判据）

前提同 [R7 清单](2026-12-27-stage7-r7-smp-results.md#lead-串行执行命令矩阵与签名清单)：
干净 worktree/候选、无其它 `cargo`/`xtask`/QEMU 进程、PATH 前置 `/usr/lib/llvm-18/bin`、
记录 commit、`files_sha256`、镜像 sha256、宿主 `lscpu -p=CPU,CORE,SOCKET,ONLINE` 与
`/proc/loadavg`；采样期间不并行其它任务。**任何失败/超时保留原归档与状态，换新 label
重跑，不得覆盖历史轮次。**

固定工作量：`smp-stress` 镜像 4 worker × 4 轮 fork/exec（16 fork、16 exec）+ 每轮 TLB
map/unmap + 固定用户计算；QEMU 参数沿用 `xtask::qemu_args_sched` 冻结 MTTCG
（`-accel tcg,thread=multi -smp {1,2,4}`），单轮超时 180 s；1/2/4 vCPU × 5 轮串行。

| 步骤 | 命令 | 断言与产出 |
|---|---|---|
| (1) 正确性 | `cargo run -q -p xtask --features smp-stress -- test-smp-stress` | 单核 run0 与 2/4 vCPU 各两轮通过；`SMPS|workers=4;rounds=4;ok=1`、`SMP|runtime` 含 `owners=1;shootdowns==confirmed;forks=16;execs=16;wakes>0`、每 CPU `rN>0`；无死锁/丢唤醒/超时。并发 fork/exec/exit 场景同样由 `test-smp-runtime` 覆盖（可按需加跑） |
| (2) 干净曲线（A） | `python3 -B scripts/smp_curve_variants.py --variant A --label "$label" --require-clean` | 15 份 `SMPSCURVE-{1,2,4}-{1..5}.log`；归档 `target/smp-curve-variants/$label/A/` |
| (3) 诊断曲线（D） | `python3 -B scripts/smp_curve_variants.py --variant D --label "$label" --require-clean` | 同上；D 日志必须含 `SMPD|`、`SMPT|`、`SMPG|`（工具拒绝缺失） |
| (4) 归因复核 | `python3 -B scripts/smp_curve_variants.py --summarize target/smp-curve-variants/$label/A --variant A`；对 D 同样；`python3 -B scripts/bench_stats.py --smp-curve target/smp-curve-variants/$label/A --json /tmp/r2-$label-A.json`；对 D 同样 | 退出 0；重算哈希/轮号；输出每轮 cycles、min/median/max、离散度、`throughput`、`speedup_over_1vcpu`、`runtime` 全字段、`diag`、`tasks`、`gap`、`tsc_over_cycles`、`unattributed` |
| (5) 可选 B/C | 沿用 R7 `--variant B/C`（亲和性/外部负载） | 同 CPU 中位数对照；本机 4 物理核限制照旧 |

**R2 要求字段的对应**：吞吐=`cycles` + `throughput.cycles_per_work_unit(_median)` +
`speedup_over_1vcpu`（每轮固定 16 fork/16 exec 工作量）；锁等待=`SMPD|
lock_spins/lock_wait_tsc/tlb_service_tsc`（D）与 `tlb_wait_*`/`activation_wait_*`；最长无
进展=`SMPG| resume_gap_max/resume_gap_cpu/window_tsc` 与 `SMPD| wake_latency_max`、
每任务 `SMPT| wake_max`；逐任务扣费=`SMPT| active_tsc/resumes` 与 `SMP|runtime`
`metered/timers/parked/restored/throttles/charged`（域级）。

**判据边界**：门槛未冻结前只报基线。`SMPD|` 各项不可相加为墙钟，`SMPT|/SMPG|` 覆盖
整轮（首个到末个 resume）而非仅 SMPS 测量窗口，且 `active_tsc` 含空闲/切换时间；
D−A 含插桩开销不扣减；任何差值（如历史上的四核比单核高 25.96%）不能直接断言锁竞争。
若 1/2/4 vCPU 出现丢唤醒、目标未确认即回收、owners≠1、shootdowns≠confirmed、超时或
重复扣款（`throttles/charged` 与 `SMPT` 归因异常），保留失败轮次并回 R2 重审。

## 保留的原始失败与未定根因

- 7-B 首次合并后曲线：第 4 组 4 核启动超时（180 s，最后事件 `cow_ready`）与随后单独
  运行第 5 组 4 核超时（同 180 s、同位置），见
  [7-B 运行报告](2026-12-20-stage7-7b-smp-runtime.md#合并后回归与修复)；不能仅凭串口位置
  确定停滞点，未删除/重算，见同报告“失败、限制与未覆盖”。
- `driver-death-revoke` 4 核首次联合运行在 `app_submitted` 后、`died` 前触发
  `tlb.rs:372` 卸载确认超时（退出 1）。改用原子最大值发布 SEEN/ACK 并在组退出等待中
  `service_pending` 后 2/4 核通过，但**首次超时唯一根因仍记录为未定**，见
  [R3/R4/R6 接管报告](2026-12-27-stage7-r3-r4-r6-takeover.md)。
- 7-B 历史并发缺陷（直投覆盖接收帧丢唤醒、子任务过早运行、APIC ID 0 误判、跨核销毁
  运行中任务等）已在原报告登记修复与复现用例，本片不改其语义，仅在同一队列状态上
  合并锁获取次数。
- [R7 工具报告](2026-12-27-stage7-r7-smp-results.md)的旧 A 样本与 `rev7-1253` 中断归档
  保持单列，不与本轮混算；历史四核 +25.96% 不作为锁竞争证据。

## 失败、反例与限制

- **未运行项**：1/2/4 vCPU QEMU 采样、`test-smp-stress`、完整 workspace、lint、docs
  检查与提交均由 lead 串行；本片不声称跑过。
- **隔离验收**：共享树可能有其它成员未提交改动，宿主结果取自 `/tmp/perf-stage7-1-iso`
  （`git archive fbcec8c` + 本片 owned overlay，哈希见上），未用共享树构建结果。
- **宿主单测首次失败已保留**：`note_resume_attributes_same_cpu_gaps_to_previous_task_...`
  初版断言 `resumes_total` +2，但当时的实现把 task=0 也计入总数（+3）；修正为忽略
  task 0 后通过。
- **诊断口径限制**：`SMPT|/SMPG|` 覆盖整轮（首个到末个 resume），末任务尾段不归属；
  `active_tsc` 把同核间隔归给上一任务，含切换与空闲时间，不是纯用户 CPU 时间；
  `wake_tsc` 只覆盖 `SYS_SEND` 直投跨核唤醒（`wake_matched≤wake_issued`，多次未恢复
  唤醒覆盖为最近一次并归给实际恢复者）；`resume_gap_max` 是“无 resume 进展”代理而非
  单任务期限；插桩开销不扣除；全部仅描述性，非门槛。
- **未修复的共享热点**：H1（持 bootstrap 锁等待 TLB 确认）、H2（选任务路径反复取
  bootstrap 锁）、H5（per-task 状态分散多锁）位于非 owned 文件，本片只提出方向与证据
  位置，需 lead 决定与安排；修复须重新验证原子性、失败回滚、关中断时长与正确性矩阵。
- **门槛与复核**：无门槛冻结；G6 干净 runner 五次采集与组织级独立复核均未做；7.1 候选
  变化触及阶段 1–6 冻结行为或 Rattle 账本条目时须标“待复验”。

## 阶段/profile 影响

无阶段、profile、ABI、白名单、门槛或默认镜像改动；新串口行仅 `smp-curve-diag` 专用
镜像输出，默认/`smp-stress` 事件逐字节不变。R2 保持开放，7-B 保持未勾选，组织级独立
复核与阶段签署未做。

## 后继关系

承接[阶段 7.1 计划](../plans/2026-12-21-stage7-1-consolidation.md) R2、
[缺口审查](2026-12-26-stage7-gap-review.md) 7-B 性能问句与
[G6 协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。lead 串行采集并回填
A/D（或 A/B/C/D）样本后，把实测吞吐、锁等待、最长无进展与逐任务扣费填入新报告，
保留失败与未复现轮次；H1/H2 整改授权与排期由 lead 决定。
