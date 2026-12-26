---
id: report-7c-quota-completion
kind: report
authority: scoped-implementation-and-validation
status: evidence-complete-review-pending
lifecycle: current
updated: 2026-12-26
---

# 7-C 配额维度收口：CPU 时间、磁盘空间、块请求与网络带宽（QEMU/宿主/Lean）

## 结论与范围

在隔离 worktree `stage7-7c`（基于 `229891f`，避免触碰并行 7-B 的共享树改动）中，
为 7-C 补齐此前仅存在于 host 模型或设计的最后维度，并把它们接到生产路径：

- **CPU 时间配额**：新增 `kernel/src/quota.rs`（100 ms 周期 / 每域 50 ms 预算，
  TSC→ns 计费、周期隐式补给、内核域豁免），接入 `preempt.rs` 真实 PIT 抢占与
  `sched::pick_next_where` 过滤；`test-shootdown` 2/4 vCPU witness 新增 `cpu_quota=1`。
- **磁盘已分配空间配额**：`SpaceQuota` 进入 `prima-runtime` 并接入 `RedoxBackend`
  的创建/写入/截断/删除/关闭路径；Store 服务默认以每域 192 块、全局 384 块启用。
- **块 I/O 请求配额**：`disk_service`（BETA）提交前 `admit_block`、完成后
  `settle_block`，默认每域 16 MiB/4096 请求、全局 64 MiB/16384 请求。
- **网络带宽配额**：`servicemgr` 默认以 `Network::with_network_quota` 启动内存网络
  服务（每域 1 MiB/4096 报文，全局 4 MiB/16384 报文）。
- **Lean 模型**：新增 `Formal.CpuQuota`（17 条定理）及 `Checks/CpuQuota.lean`。
- 固定在既有配额映射 host 测试中的 CPU 常量；新增 host 反例：`dg3_space_quota`
  8 项、`kernel::quota` 6 项。

**不勾选 7-C**，不替代组织级独立复核；范围化口径见
[补充配额契约](../specs/2026-12-20-7c-quota-full-dimensions.md)。主树 `PrimaOS`
中另一智能体的 7-B 未提交改动未被读取/覆盖/合并，本片只在 `stage7-7c` 分支提交。

## 实现内容

| 路径 | 行为 |
|---|---|
| `kernel/src/quota.rs` | `CpuQuota` 周期预算、边界 `used > budget` 才节流、epoch 补给、内核域 0 豁免；`tick`/`throttled` 静态账本；`probe_cpu_quota` 同时校验纯账本与真实静态路径 |
| `kernel/src/preempt.rs` | `preempt_tick` 用 TSC 差值把真实耗时计入当前任务域；用 `pick_next_where` 跳过已节流域，保留任务于队列 |
| `kernel/src/sched.rs` | 新增 `pick_next_where`/队列 `peek_matching`，只过滤不丢任务；默认路径由 `pick_next` 委托 |
| `kernel/src/shootdown_probe.rs`、`kernel/src/protocol.rs`、`xtask/src/protocol.rs`、`xtask/src/qemu.rs` | QEMU witness 新增必等于 1 的 `cpu_quota` 字段；2/4 vCPU 各两轮 |
| `prima-runtime/src/device/quota.rs`、`device.rs` | `SpaceQuota`/`SpaceCharge`/`SpaceQuotaLimits`/`SpaceUsage`：预留/提交/中止、退费、域槽与预留槽复用、域退出回收未提交预留 |
| `prima-redoxfs/src/lib.rs`、`nodes.rs` | `enable_space_quota` 基线入账；`set_charge_domain`；创建/写入/截断前预留、事务后按 `Node::blocks()` 结算；unlink 在最后 close 后退费；rename 覆盖目标同样处理 |
| `prima-runtime/src/vfs/nodes.rs`、`handles.rs`、`prima-user/src/service.rs` | `NodeBackend::set_charge_domain`；`OpenFiles` 按 owner 绑定能力空间设置域；Store 挂载启用空间配额；`mutate_staged`/`pair_staged` 设置域 |
| `prima-user/src/disk_service.rs`、`prima-user/src/beta.rs`、`prima-runtime/src/protocol.rs` | 块请求配额账本放静态 `Spinlock`（避免 4 页服务栈溢出）；提交/完成/失败接入；默认上限常量 |
| `prima-user/src/servicemgr.rs` | 网络服务默认启用 `NetworkQuota` |
| `kernel/src/frames.rs` | `MAX_FRAME_OWNERS` 2048→2304（+256 所有者条目，`MAX_RECYCLED_FRAMES` 同步至 2304+256）；物理帧全局配额不变，用于容纳配额代码后的 boot 服务映像增长并让 W7 的 6×149 pressure 后 large exec 仍按预期 ENOSPC 并回滚 |

## 命令与结果

原始输出仅留 `/tmp/7c_*.log` 与 ignored `target/`；下表为必要摘录。

| 命令 | 结果 | 证据范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1511 passed、0 failed、1 ignored（基线 1497 + 14 新测试） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机 `deny(unsafe_code)`、58 文件零 unsafe、S6-X3 | host/静态 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：2/4 vCPU 各两轮，witness 含 `cpu_quota=1`（其余既有字段保持 1/rounds） | QEMU，MTTCG |
| `cargo run -q -p xtask -- test-net` | PASS：Linux stage5 loopback UDP 参考 + `qemu bios N1 run=1/2`，网络默认配额开启下通过 | QEMU |
| `cargo run -q -p xtask --features disk-test -- test-storage` | PASS：2 轮 × mode 0..4 × boot 1/2 与 invalid/readonly 共 24 条 `PASS storage ...`，块服务配额与 Store 空间配额均启用；`FSR3` 输出与既有期望一致 | QEMU + 真实 virtio-blk |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | **首次全量** 除 W7 外全部 PASS（129 条 `PASS`；默认/E1–E6/A2–R3）；W7 两轮均失败。修复 `MAX_FRAME_OWNERS` 后 focused `test-process W7` 两轮 PASS；未把修复后整套全量重复运行记为通过 | QEMU BIOS + Linux 差分（范围见“全量回归记录”） |
| `elan run leanprover/lean4:v4.35.0 lake env lean Formal/CpuQuota.lean` + `Checks/CpuQuota.lean` | PASS：17 条定理；无 `sorryAx`；`#eval` 锚输出 `A/B/B/A/51`；一条定理含 `Classical.choice` | Lean |
| `lake build` | `Formal.CpuQuota` 已构建；本轮环境对既有 `Formal.RecoveryDedup`/`RecoveryWAL` 报 `failed to create thread: Resource temporarily unavailable`（系统线程资源，非本片改动），未取得整套 lake 全绿 | Lean（部分） |

QEMU 关键摘录（`test-shootdown` 两轮之一）：

```text
PASS SHOOTDOWN smp=2 round=1 ... table_quota=1 cpu_quota=1 ack_deadline=1
PASS SHOOTDOWN smp=4 round=1 ... table_quota=1 cpu_quota=1 ack_deadline=1
```

Host 新增反例范围：

- `prima-runtime/tests/dg3_space_quota.rs`（8）：禁用空操作、单域耗尽/他域隔离/退费恢复、
  全局耗尽不锁存、提交量不超过预留且单次结算、内核域豁免但占全局、退费不借用他域、
  域退出只回收未提交预留并保留已提交对象、域槽/预留槽复用与不同表满错误。
- `prima-redoxfs/tests/space_quota.rs`（4，真实 RedoxFS 块）：创建/写入计费与另一域
  隔离、失败写入无半写、打开对象 unlink 延迟到最后 close 退费、截断缩小退费与增长
  超限拒绝、目录创建计费与 remove 释放。
- `kernel/src/quota.rs`（6）：预算边界与局部节流、周期补给、内核域豁免、同周期单次
  节流事件、零增量/未知域安全、冻结常量与 live 探针。

## 失败与修复记录

1. **`test-storage` 在 seq=11 (`cow_ready`) 后挂起（已修，保留）**：首版把
   `IoQuotaLedger`（约 6 KiB）作为 `disk_service::Server` 字段放栈上，BETA 服务仅
   4 页栈；启用 `disk-test` 后服务无法完成启动握手，init 等待服务响应直至 30 s
   超时。二分到 `beta.rs` 的 `with_io_quota` 后确认，改为模块静态
   `spinning_top::Spinlock<Option<IoQuotaLedger>>`，`Server` 只保留布尔标志；修复后
   `test-storage` 24 条全部通过。期间曾临时在 `kernel/src/main.rs` 加入串口诊断标记定位挂起点，
   定位后已全部还原（最终 diff 无调试输出）。
2. **`lake build` 线程资源失败（环境，未归因本片）**：`Formal.CpuQuota` 单独构建与
   `Checks/CpuQuota.lean` 校验完成；既有 `RecoveryDedup`/`RecoveryWAL` 在并行环境
   报 `failed to create thread: Resource temporarily unavailable`。未声称整套 Lean
   全绿，待后续干净环境重跑。
3. **Clippy 两处修正（已修）**：`u64::from(BLOCK_SIZE)` 冗余转换、`manual_checked_ops`
   （周期除法）与常量断言位置；均按规则修正，未放宽 `-D warnings`。
4. **W7 `stage5 capacity trace mismatch`（已修，保留）**：首次完整回归仅 W7 两轮失败：
   `EXEC|...;large=0;...;err=37120`，`large_child` 在第 6 个 149 页 pressure Segment
   分配时 `memseg_create` 返回 `-ENOSPC`；临时内核诊断显示 `allocate_for_segment`
   在 `owner_count=2048` 触顶而物理空闲帧仍为 27377。根因是本片配额代码使 boot 服务
   ELF 增大（`prima-store` 文本/数据约 +27 KiB，其它服务也有增长），占用约 20 余帧
   所有者元数据，耗尽了 2048 上限为 W7 预留的余量，使第 6 个 pressure 未创建完成就
   触发元数据上限（映射为 `NoMemory`）。将 `MAX_FRAME_OWNERS` 扩到 2304（物理帧
   配额不变，`MAX_RECYCLED_FRAMES` 自动随动）后 focused `test-process W7` 两轮均
   `PASS qemu bios W7 run=1/2`；`cargo test --workspace`、`cargo xtask lint` 与
   `test-shootdown` 复跑通过。全量套件其余 128 条 PASS 在修复前源码已取得，但修复后
   未整套再跑，作为明确限制保留。

## 2026-12-20 的限制与未覆盖（后续复测见文末）

- CPU 配额接入仅单核 PIT 抢占（默认启动/运行路径）；AP/APIC 定时器及 7-B 每 CPU
  调度接入沿用 `quota::tick` 接口但未在本片机器验证；QEMU witness 通过独立账本与
  静态账本接口检查判据（独立探针不证明运行期计费），未跑长时多域 CPU 饥饿压力/数值门槛。
- 磁盘空间：只有 host 真实 RedoxFS 块耗尽反例；QEMU storage 仅验证启用后既有读写/
  崩溃恢复不回归，未注入单域空间耗尽。保守预留上界可能早拒；重命名/删除的父目录
  元数据缩小未逐项退费；无额度转移。
- 块 I/O：按客户端 Task cookie 计费（未绑定 Process 能力空间）；无 QEMU 耗尽反例，
  storage 仅覆盖成功/失败路径回归；设备复位/超时依赖拆除路径回收，未新增注入。
- 网络带宽：只计发送方向的内存数据报应用长度；接收方向、真实 NIC 头/重传与背压未计；
  服务局部全局策略为不锁存拒绝（既有口径）。
- 多域公平/预留、额度转移生产 API、审计可信导出不在本片。
- 全量回归：默认/E1–E6/A2–R3 等 129 条在首次完整命令通过；W7 的帧所有者元数据
  容量修复后仅 focused W7 双轮复验，未重复整套 30+ 分钟全量；不对其它既过项声称
  修复后逐字节全量重跑。
- 组织级独立复核未完成；7-C 保持 `[ ]`。

## 全量回归记录

- 首次完整命令 `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test`
  输出 129 条 `PASS`（含 Linux 参考、默认 BIOS 两轮、E1–E6、A2/T1/F1/V1–V4/N1/W1–W9/W6/W7b/I1/M1/D1/A1/C1/L1–L3/R1–R3 等），唯一失败组为 W7 两轮。
  失败已由第 4 条修复，随后 `cargo run -q -p xtask --features linux-probe -- test-process W7`
  两轮输出 `PASS qemu bios W7 run=1/2`。整套命令未在修复后再次完整运行，故不宣称
  “修复后完整 72 轮全绿”；失败历史与本轮范围保留如上。

## 阶段与证据影响

- 新增契约与报告进入当前文档目录；更新 `Prima OS 实现阶段.md` 7-C 行的证据链接与
  证据索引（勾选保持 `[ ]`，原因：组织级独立复核与上述限制）。
- 更新 `docs/architecture/topics/resources.md` 的入口与限制说明。
- Lean 映射新增 CPU 配额切片说明（`lean/README.md`）。

## 2026-12-20 合并后复测

合并后 `shootdown-probe` 继承了每 CPU 调度能力，AP 提前停放，首次复测
`shootdown-arm-timeout`，且 BSP 已提前打印 PASS。分离 AP 入口并延后成功标记后，
`cargo run -q -p xtask --features shootdown-probe -- test-shootdown` 退出 0，
2/4 vCPU 各两轮均报告 cap/task/queue/table/cpu 五项 quota 为 1，ack_deadline 为 1。
验收拒绝重复字段覆盖失败、提前或重复 PASS。详见[7-B 复测](2026-12-20-stage7-7b-smp-runtime.md)。
在 lean 目录执行 `LEAN_NUM_THREADS=2 ~/.elan/bin/lake build` 退出 0（29 jobs，含缓存重放）。
以上不代表 AP 定时器计费已经验证。

合并后使用 LLVM 18（将 /usr/lib/llvm-18/bin 加入 PATH），运行
`PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test`。
首次环境缺 llvm-ar 且 R3 宿主操作受限；补齐 PATH 并在沙箱外重跑后退出 1，
W7、W7b 各两轮通过，E1–E4 与 V3 各有启动超时（30 秒），其余组通过。
在独立副本中将同命令入口临时限于 ECHO_CASES 前四项和 V3，调用原镜像构建函数与
`test_program_twice`，无其他 QEMU 并跑，退出 0，十轮通过。未改超时或放宽验证，
未取得单次完整全绿。全套启动时尚未修复共享根探针，普通镜像不启用该特性。

## 2026-12-26 每核计费与来宾设备耗尽复测

基于 `4a19c55`。此前的 `cpu_quota=1` 来自独立账本，不证明每核实际计费。
本轮在 `smp-runtime` 的 BSP/AP 放行路径安装同一计时入口，多核使用各自周期
xAPIC，单核使用 PIT。使用 BSP 校准的 TSC 基准，要求 QEMU 各核共享可比较的时钟。
各 CPU 保存各自的起点，系统调用入口与 CPL3 时钟中断结算，返回用户或恢复时重设
起点。一次旧样本不得把共享周期回退，跨界区间只有落入当前周期的部分占新预算。
普通选择与空闲选择均在队列锁外查配额。超额时先保留用户返回帧，保留 Ready
状态与原 owner，避免将异步停放误作创建者主动发布未完成映射的子任务。

对 `cargo run -q -p xtask --features smp-stress -- test-smp-stress`，
首次扩充内核输出时宿主按未知字段拒绝 `metered`，未放宽未知字段规则。同步协议后
通过，增加跨周期拆账、系统调用返回节流及恢复检查后再次退出 0。下表为最后一轮命令
的原始计数（随后仅将放置计数中的下标遍历改为直接遍历，以满足特性构建 Clippy）。

| vCPU | 轮次 | 计费 / 定时器掩码 | 累计计费 ns | 跨预算次数 | 停放 / 恢复 |
|---|---|---|---|---|---|
| 1 | 0 | 1 / 1 | 1540620270 | 14 | 14 / 14 |
| 2 | 1 | 3 / 3 | 1953415598 | 16 | 15 / 15 |
| 2 | 2 | 3 / 3 | 1974670815 | 19 | 19 / 19 |
| 4 | 1 | 15 / 15 | 2512067584 | 24 | 22 / 22 |
| 4 | 2 | 15 / 15 | 2858089466 | 24 | 23 / 23 |

五轮各有四个独立 worker 完成四轮 fork/exec，合计 93 次停放、93 次恢复。
跨预算与停放不要求一一对应，任务可能主动阻塞、退出或在下一周期才重获调度。
计费掩码仅在非零域出现正增量时置位，定时器掩码也包含内核空闲时收到的中断。
这不是硬实时上界，TSC 间隔可能包含缺页、其他异常处理及宿主暂停，未测物理机时钟漂移。

### 主机验证

`cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、
`python3 scripts/check_workspaces.py`、`cargo xtask lint`、`python3 scripts/test_ci.py`
（19 项）退出 0。另运行 `cargo test -p prima-user --features disk-test --lib`（47 通过）
和 `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-stress --lib -- --test-threads=1`
（626 通过、1 忽略）。特性构建的 `cargo clippy` 对同一内核、服务包使用
`--lib -- -D warnings`，修正上述遍历后均退出 0。反例包括多核同域合并、迟到与跨界样本、
域槽用尽后回收，以及缺失、重复或失败的配额见证。未增加 Lean 定理。

### 运行期和故障注入

- `cargo run -q -p xtask --features smp-runtime -- test-smp-runtime` 退出 0。
  双核两轮停放并恢复 16、18 次，四核 24、22 次。各轮计费和定时器掩码分别为 3、15，
  所有在线 CPU 都有正的恢复计数。
- `cargo run -q -p xtask --features smp-diagnostics -- test-smp-diagnostics` 退出 0。
  正常与接收元数据竞态均完成，放行前和 AP1 调度前的注入分别在 30 秒超时，
  延迟 TLB 确认按预期触发保护。故障诊断结果不计入完成工作量。

### 设备配额的来宾范围

`cargo run -q -p xtask --features disk-test -- test-storage` 退出 0。第一版通过 24 项后，
发现块请求操作码在预留与执行时各读取一次，共享控制页变化可能造成计费与执行不一致。
改为仅取一次快照，并补充请求数耗尽，再次通过 24 项。每轮包含 5 种模式的两次启动、
无效介质和只读介质，合计两轮。下列结果由宿主严格核对数量、顺序与值。

| 见证 | 次数 | 实际覆盖 |
|---|---|---|
| `Q7C\|block=1` | 20 | BETA 连接后在已安装的块账本上按客户端 cookie 预留至字节上限，验证同域拒绝和另一域可准入，失败/取消释放，再独立触发请求数拒绝，最终在途字节、请求和租约归零 |
| `Q7C\|space=1` | 2 | 模式 0 首次启动时在挂载的 RedoxFS 上尝试超额扩展，核对 NoSpace、文件大小和账目不变，另一域写入、原域删除和重建、清理后域用量为零 |
| `Q7C\|net=1` | 2 | 同一来宾内调用独立的内存 UDP 服务实例，两个同域客户端争用 3 字节与 1 个报文的额度，另一域可预留，取消后重试，进程退出后无在途余额 |

块账本注入不会向硬件提交模拟的超大请求。生产每域 4096 请求高于 64 个租约槽，
同步服务不能直接触发该阈值，故仅 `disk-test` 调为 1。网络使用合成客户端身份，
未通过管理器 IPC 或物理 NIC。磁盘测试显式选择两个创建域。真实设备并行饱和、
接收方向、生产额度转移和独立复核仍未覆盖。CI 的 domains 组追加存储矩阵，
该组本地预算从 600 秒调为 1800 秒，未修改单个 QEMU 超时或放宽成功条件。

### 默认镜像回归

为允许 N1、R3 的宿主参考程序使用本地套接字，在沙箱外运行
`PATH=/usr/lib/llvm-18/bin:$PATH cargo xtask test`，退出 0，
`PASS full BIOS suite: 36 programs, 72 runs`。此结果对应默认镜像，
不替代上面的 SMP 与存储配置。未触发远端 Actions。
