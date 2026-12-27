---
id: report-stage7-1-r6-ipc-perf-20261227
kind: report
authority: scoped-implementation-and-measurement-preparation
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R6 微内核 IPC 性能：路径分解、I1 独立重算脚本、已有样本核对与扩展测法缺口

## 结论与范围

本片按[阶段 7.1 计划](../plans/2026-12-21-stage7-1-consolidation.md) R6 与
[核心保障计划 02](../plans/2026-12-25-core-assurance.md)（微内核 IPC 性能）交付：
（1）对现行 I1 授权 IPC 往返路径的**切换 / 复制 / 排队 / 争用**代码级分解；
（2）新脚本 `scripts/ipc_perf_analyze.py` 与单测，**独立**重算 I1 v0.2 归档日志的
吞吐、P50/P99、复制字节与直投/阻塞/切换计数，并逐行校验无丢失、无越权；
（3）[扩展测法契约](../specs/2026-12-27-stage7-1-r6-ipc-perf-decomposition.md)固定
空消息、小消息+共享缓冲、多客户端饱和、背压解除与 2/4 vCPU 布局的输入与判据；
（4）用本机一份既有 I1 归档（脏树、非基线资格）演示重算并记录真实数值。

**结论边界**：**R6 保持开放**。空消息往返、小消息与共享缓冲、多客户端饱和及背压解除
尚无探针/QEMU 证据；2/4 vCPU 的 I1 方法须先按 G6 修订；**数值门槛未冻结**；**单客
户端均值/单用例通过不足以关闭 R6**；未运行 QEMU/xtask/lint/docs 检查，未提交；
不勾选阶段 7/7.1 或九轨，组织级独立复核未做。

**Haiku 边界（lead 2026-12-27 口径）**：Haiku 借鉴提案的 R6 行仅作对照（内核网络栈/
内核驱动换吞吐），**不得以 Haiku 或任何内核态实现的数字作为基线或门槛**；沿用 7.1
冻结测法与 R6 判据；单客户端均值不足以关闭；同一候选上复核阶段 1–6 冻结行为与 Rattle
账本条目（本片未触及）；架构借鉴不新增实验/范围/退出门槛。

## 基线与输入

- 工作基线 `fbcec8c`（父 `0fa3510`）；隔离副本 `/tmp/perf-stage7-1-iso`
  （`git archive fbcec8c` + owned overlay）。
- 本片 owned 修改/新增：`scripts/ipc_perf_analyze.py`、
  `scripts/test_ipc_perf_analyze.py`、上述契约与本报告；另在 R2 报告登记了同片对
  `sched.rs`/`smp_runtime.rs`/`bench_stats.py`/`smp_curve_variants.py` 的诊断扩展，
  与本片共用隔离副本验收。未改 `xtask/src/qemu.rs`、`diagnostics/ipc_bench.rs`、
  `syscall.rs`、`bootstrap.rs`、`protocol.rs` 等共享文件。
- 复算样本（只读、外部既有）：`target/g6-baseline/7zero-1798217214/run-01/I1/`
  `round-1.log`、`round-2.log`（`summary.json`: label `20261225T164654Z`，source
  revision `e283e8aa1d4d64e1e6864c2bc5518329d898a446`，`dirty=true`，
  `qualification.baseline_eligible=false`、`checkout_clean=false`；本地 1 次运行×2 轮）。
  **该归档不满足 G6 基线资格**，不得作为冻结基线或门槛，只作描述性演示与脚本对拍。
- 承接：[I1 方法 v0.2](../specs/2026-11-07-stage7-ipc-benchmark.md)、
  [G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)、
  [7-B 报告](2026-12-20-stage7-7b-smp-runtime.md)、
  [R2 报告](2026-12-27-stage7-1-r2-smp-contention-review.md)。

## IPC 路径分解（代码级）

### 切换（switching）

- I1 探针（`arch/x86_64/kernel/src/diagnostics/ipc_bench.rs:15-92`）两个未绑定 Gate 的
  Task：客户端每轮 `SYS_SEND` 请求 → `SYS_RECV_META` 等答复；服务端 `SYS_RECV_META`
  阻塞 → 校验序号 → `SYS_SEND` 答复。每往返 2 次发送 + 2 次阻塞接收（`direct=128;
  queued=0;blocks=128` 共 64 往返），单核协作调度、`int 0x80` 进出 CPL3。测得窗口
  （`user_timestamp` 取完整 u64 端点）含 4 次 CPL 跨越、2 次任务切换（`block_current`/
  `switch_to`，`sched.rs`）、服务端序号校验与答复准备，不扣协议/计时开销。
- 每次系统调用进出还伴随 `SretFrame` 保存/恢复、`TSS.rsp0`/CR3/FS 装载等（见
  `sched::resume`），属于未单独拆分的固有切换成本。

### 复制（copying）

- **payload 是单字**：`SYS_SEND` 的 payload 在参数寄存器，直投时由发送方系统调用把
  payload 写入接收者保存帧的 `rax`（`syscall.rs:3613` `set_frame_rax`，8 字节）。
- **接收元数据写**：`RECV_META`（format=1）把 5 qword（40 字节：cap0/cap1/count/
  sender/sender+gen、msg id）写到用户 out 缓冲：进入接收时先 `prepare_task_output`
  预检并写零 40 字节（`syscall.rs:3754-3755`、`write_recv_out` 3690-3709）；直投完成时
  再写 40 字节（3610）。无 cap 时 `expose_user_handle` 循环为空。
- **排队消息**：仅非直投入队时复制整个 `IpcMessage`（`bootstrap.rs:1502-1513` 构造 +
  `ipc.send`）；I1 的 128 条消息全部直投（`queued=0`），不经过队列复制。
- **共享缓冲**：现行 I1 不测共享页/大消息复制；用户态复制与内核写字节须分开计量
  （见契约的 `I1-small-shared-buf`）。

### 排队（queuing）

- 全局队列容量 `MAX_MESSAGES=32`、每发送域 `MAX_QUEUED_MESSAGES_PER_SPACE=16`、
  单消息最多携带 `MAX_MESSAGE_CAPABILITIES=2`（`bootstrap.rs:1418-1431`）；队列满或
  域额度耗尽返回 `QueueFull`（`bootstrap.rs:9479-9486`）。直投要求接收者已
  `BlockedRecv`，否则入队并置 Ready（`bootstrap.rs:9478,9521-9558`）。
- 每次直投还会追加审计 `MessageSent → TaskStateChanged(Ready) → MessageReceived`
  （`bootstrap.rs:9516-9541`），预检审计预算（`audit_can_append`/`preflight_gate_cap_loss`）。
- I1 覆盖的仅是“阻塞接收 + 直投”路径；队列排队、背压 `EAGAIN`/`QueueFull` 与排空
  恢复没有任何性能样本（契约 `I1-backpressure`/`I1-multi-client`）。

### 争用（contention）

- 发送路径 `send_call`（`syscall.rs:3539-3637`）在进入内核后的授权/状态检查里依次
  取全局 `BOOTSTRAP_STATE` 锁：`authorize`（3558）→ `task_of_cap`（3559）→
  `is_blocked_recv_global`（3563）→ `send_message_with_capabilities`（3588；函数内部
  再次 `authorize`，`bootstrap.rs:9446`）→ 直投分支 `take_pending_global`（3607）。
  之后还经 `sched` 的多个 `StaticCell`（RECV_OUTS/RECV_EXTENDED/FRAMES）与
  `IPC_PATHS` 锁；`percpu-sched` 镜像下再取调度队列 `STATE` 锁（`wake_enqueue` 3620）。
- 接收路径 `recv_call`（`syscall.rs:3741-3806`）：`prepare_recv_out`（页表预检
  3661-3675）→ `set_recv_extended/set_recv_out` → `write_recv_out(None)` →
  `receive_message_nonblock` → 空时写保存帧、`mark_blocked_call`、`receive_message`
  （再取一次 bootstrap 锁）→ `block_current`。每次阻塞接收至少 2 次 bootstrap 锁进出
  加多次 per-task StaticCell 锁。
- 单核 I1 不产生锁争用样本；SMP 下这些 bootstrap 锁与 R2 报告的 H1/H2 同属全局串行点。
  跨核唤醒延迟由 `smp-curve-diag` 的 `wake_*` 覆盖（另一镜像，非 I1）。

### 瓶颈判断与优化边界（未改内核代码）

- 可执行的 I1 v0.2 路径里，最明显的可优化项是 **`send_call` 单次发送 5 次独立获取
  同一全局 bootstrap 锁**（其中授权与目标核对重复出现在 `send_call` 与
  `send_message_with_capabilities` 内部）。把授权/目标/阻塞快照/发送合并为一次 bootstrap
  临界区需要改 `syscall.rs`/`bootstrap.rs`（**非 perf owned**），且须保持审计事件顺序
  （§6.3、v0.2 的 `Sent→Ready→Received`）与错误码优先级、失败原子性不变；本片只提出
  方向，未实施、未测收益。
- 争用/切换成本在单核 TCG 下占主导（4 次 int80 + 2 次切换 + 审计追加），但本片**不
  把均值归因到具体内核缺陷**；分解脚本先给可复算的吞吐/复制/计数基线。

## 实现内容（脚本与测试）

`scripts/ipc_perf_analyze.py`（schema 1，kind `ipc-perf-decomposition`，method
`i1-v0.2`）**不导入** `bench_stats.py`，独立实现：

- 严格头校验（唯一 `S7IPC|`，字段/身份低 32 位 `client=2`/`service=1` 且高 32 位非零、
  `direct=128;queued=0;blocks=128;verified=1`、hz>0）与逐行（64 行、15 列、索引、
  请求 `64-index`、答复 `65536+request`、零携带能力、认证发送者、消息 ID 严格递增、
  时间戳非零/单调、end≥begin）校验；拒绝 panic 标记、缺行/重行/错列/越权字段。
- 每轮 nearest-rank p50/p99、median、min/max/total；吞吐：`cycles_per_roundtrip`、
  `roundtrips_per_mcycle`，以及用该轮自身 hz 换算的 `user_total_ns` 与
  `user_total_roundtrips_per_second`（不跨轮合并原始样本）。
- 切换/投递计数：`direct_deliveries`、`queued_deliveries`、`blocking_receives`、
  `messages_received` 及每往返均值（来自已校验头路径计数）。
- 复制字节（固定推导口径，非线路观测）：用户端回执行 64×64 B + 64×48 B = 7,168 B；
  内核元数据/负载写 128×(40+40+8) = 11,264 B；合计每往返 288 B（18,432 B/轮）。
- 跨轮聚合只聚合每轮 p50/p99/median 的中位数/最小/最大；输出固定
  `thresholds.status="unfrozen"` 与限制清单。
- 单测 `scripts/test_ipc_perf_analyze.py`：合法日志独立重算并与 `bench_stats.py`
  p50/p99 对拍；缺头/重头/错身份/错路径计数/缺行/重号/错 payload/非递增时间戳/非递增
  消息 ID/非零携带能力/panic/错前缀等变异逐一拒绝；跨轮聚合不合并原始样本；CLI 写
  JSON、非法输入退出 2 且门槛字段保持未冻结。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_ipc_perf_analyze.py'`（共享树与隔离副本） | 本次 | 退出 0；`Ran 4 tests … OK` | host 单测 |
| `python3 -B scripts/ipc_perf_analyze.py target/g6-baseline/7zero-1798217214/run-01/I1/round-1.log target/g6-baseline/7zero-1798217214/run-01/I1/round-2.log --json /tmp/perf-i1-decomp.json` | 本次（只读既有归档） | 退出 0；见下表 | host 只读复算（脏树历史样本，非基线资格） |
| `python3 -B scripts/bench_stats.py <同一两份日志> --ns` | 本次 | 退出 0；p50 `3,286,143/3,696,945`、p99 `14,884,842/13,285,293`，与新脚本逐项一致 | host 对拍 |
| QEMU I1 新采样（干净候选、5 次独立运行） | **未运行**（由 lead 串行） | — | — |
| 扩展用例探针（空消息/共享缓冲/多客户端/背压）与 2/4 vCPU 方法 | **未实现/未运行** | 仅契约定义 | — |
| 完整 workspace、lint、docs 检查、提交 | 本片**未运行** | — | — |

### 既有归档样本复算（描述性，非冻结基线）

来源见“基线与输入”（脏树 `e283e8a`、1 次调用 2 轮、`baseline_eligible=false`）。
原始 cycles 保留在 `/tmp/perf-i1-decomp.json`（ignored `/tmp`），报告只嵌摘要：

| 轮 | hz | p50 cycles | p99 cycles | median cycles | min / max cycles | cycles/往返 | 往返/百万周期 | user_total ns 总和 | p50/p99 ns |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|
| round-1 | 2,091,474,948 | 3,286,143 | 14,884,842 | 3,289,198.5 | 2,381,358 / 14,884,842 | 3,688,650.33 | 0.2711 | 112,874,228 | 1,571,208 / 7,116,911 |
| round-2 | 2,089,158,683 | 3,696,945 | 13,285,293 | 3,697,197 | 2,887,584 / 13,285,293 | 4,128,803.11 | 0.2422 | 126,483,163 | 1,769,585 / 6,359,159 |

跨轮（只聚合每轮统计量，不合并原始样本）：p50 中位数 3,491,544 cycles、p99 中位数
14,085,067.5 cycles；cycles/往返中位数 3,908,726.72；复制字节 18,432 B/轮（288 B/往返：
用户回执 7,168 B + 内核元数据/负载 11,264 B）；切换/投递计数每往返 2.0 次直投、2.0 次
阻塞接收（128/64）、排队 0。

观察（仅描述）：p99 约为 p50 的 4.5 倍（单轮最大 14.88M cycles ≈ 7.1 ms），说明存在
长尾；本片没有证明长尾来源（TCG 翻译/定时中断/宿主噪声均可能），不得据此断言内核缺陷
或作为门槛。该样本为 debug 构建 + 非隔离宿主 + 脏树，历史 G6 报告已有相同声明。

## 缺失覆盖与保持开放的 R6 项

| R6 判据 | 现状 | 结论 |
|---|---|---|
| 空消息往返 | 仅契约 `I1-empty`；无探针/样本 | 缺测，保持开放 |
| 小消息与共享缓冲 | 仅 I1 单字 payload；共享页复制未测 | 缺测，保持开放 |
| 多客户端饱和 | 仅单客户端；无 N 客户端/队列深度/越权拒绝样本 | 缺测，保持开放 |
| 背压解除 | 无队列耗尽→`EAGAIN`→排空恢复样本 | 缺测，保持开放 |
| 2/4 vCPU 跨核布局 | 按 G6 须先提交方法修订，未启用 | 未验证，保持开放 |
| 独立重算吞吐/P50/P99/复制字节/切换次数 | 脚本已实现并覆盖 I1 v0.2 | 仅 I1 单用例具备 |
| 预定门槛 | 未冻结 | 门槛未定，保持开放 |
| 无丢失/越权 | I1 校验覆盖消息 ID/序号/零携带能力/身份/回执对；扩展用例未测 | I1 范围成立 |

## lead 串行 QEMU 计划（I1 基线与分解）

在干净候选/独立 worktree、无其它 cargo/QEMU 进程、PATH 前置 LLVM 18、记录 commit/
镜像哈希/宿主 loadavg 与拓扑后串行执行：

```sh
# 1) I1 基线采集：5 次独立运行，每次两轮（bench_baseline 逐轮归档原始串口与 cycles）
python3 -B scripts/bench_baseline.py --class I1 --runs 5 --label "$label" --require-clean
#    等价单次命令（bench_baseline 内部）：PRIMA_GATE_CASE=I1 cargo run -q -p xtask \
#      --features gate-probe -- test-gate   （编译期需同值 PRIMA_GATE_CASE，ci.environment 基础环境）
# 2) 逐轮独立重算（新脚本）：任一轮非法/缺失即退出 2
python3 -B scripts/ipc_perf_analyze.py \
  target/g6-baseline/"$label"/I1/run-*/round-*.log --json "/tmp/r6-$label-decomp.json"
# 3) 对拍通用聚合器
python3 -B scripts/bench_stats.py target/g6-baseline/"$label"/I1/run-*/round-*.log --ns \
  --json "/tmp/r6-$label-benchstats.json"
```

- 断言：每轮 `S7IPC|` 唯一且字段精确、64 行全部满足序号/身份/payload/零能力/消息 ID
  递增/时间戳单调；两工具 p50/p99 每轮逐项一致；失败/超时/锁忙轮次保留原样，换新
  label 重跑，不覆盖历史。`baseline_eligible` 仍要求干净 checkout、5 次独立运行、版本
  探测成功等，本片不冻结数值门槛。
- 扩展四个用例与 2/4 vCPU 布局待探针/方法修订后按契约加入；在此之前 R6 不能关闭。

## 失败、反例与限制

- **未运行项**：QEMU I1 新采样、扩展用例、完整 workspace、lint、docs 检查与提交均由
  lead 串行；本片不声称跑过。
- **既有样本资格**：复算所用归档来自脏树 `e283e8a`、1 次运行、`baseline_eligible=false`；
  数字仅证明脚本可重算和样本可读，不是基线或门槛，也不能与其它候选拼接。
- **口径限制**：`ipc_perf_analyze.py` 的复制字节由冻结协议布局与已校验路径计数推导，
  非线路观测；`user_total` 含两端用户协议与 4 次 CPL 跨越/2 次切换，不拆内核指令成本；
  扩展用例与 SMP 布局未覆盖；脚本不导入 `bench_stats.py`，二者对拍只覆盖 I1 v0.2。
- **单客户端均值不足**：即使未来 I1 均值通过，也不能替代多客户端饱和、背压解除与
  默认/多核布局证据；门槛冻结与组织级独立复核仍是关闭前置条件。
- **优化后续**：`send_call` 多次获取 bootstrap 锁的共享文件优化已按 lead 批准实施
  （见下文 2026-12-27 后续节），收益未测，R6 仍保持开放。

## 2026-12-27 后续：send_call 锁合并与 I1/SMP 复验

R6 `send_call` 预检合并 `send_call` 段于 `822b675` 合入（bootstrap
`send_preflight_authorized` 单次取锁完成 authorize/task_of_cap/is_blocked_recv，
`syscall.rs::send_call` 其余路径不变）；宿主默认 642 项、`smp-curve-diag` 660 项、
完整 `cargo xtask lint` 通过。最终候选 `b55ad02` 上 QEMU 复验：`test-gate` 选择
`PRIMA_GATE_CASE=I1` 两轮 64 样本 PASS（`S7IPC round=1/2`，日志
`/tmp/s71-final-gate-i1.log`）；`test-smp-stress` 1 核曲线 + 2/4 核各两轮 PASS
（`/tmp/s71-final-smp-stress.log`）；默认 BIOS 全套 36/72 与 2/4 核驱动恢复/撤销
矩阵通过。扩展用例（空消息/共享缓冲/多客户端饱和/背压解除/2-4 vCPU 布局）与数值
门槛仍未测/未冻结，R6 不关闭。

## 阶段/profile 影响

无阶段、profile、ABI、白名单、门槛或默认镜像改动；新脚本只读归档，不产生镜像或事件。
R6 保持开放；7-0/7-B 等九轨勾选不变；组织级独立复核未做。

## 后继关系

承接[阶段 7.1 计划](../plans/2026-12-21-stage7-1-consolidation.md) R6、
[核心保障计划 02](../plans/2026-12-25-core-assurance.md) 与
[G6 协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)；扩展测法见
[本片契约](../specs/2026-12-27-stage7-1-r6-ipc-perf-decomposition.md)。lead 完成干净候选
I1 基线采集后回填数值与失败记录；扩展探针与 `send_call` 锁合并等共享文件改动由 lead
协调后续切片，完成后重新评审门槛并复验。
