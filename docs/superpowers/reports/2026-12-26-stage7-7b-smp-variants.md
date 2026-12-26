---
id: report-stage7-7b-smp-variants-20261226
kind: report
authority: scoped-tooling-and-measurement-preparation
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# R7 7-B SMP 曲线 B/C/D 变体工具、隔离归档与耗时分解清单

## 结论与范围

本片按[阶段 7 缺口审查](2026-12-26-stage7-gap-review.md) R7 与
[7-B 曲线复核](2026-12-26-stage7-7b-smp-curve-review.md)交付工具与清单：
（1）`scripts/bench_stats.py --smp-curve` 汇总输出补齐每配置原始 `samples`、离散度、
相对 1 vCPU 比值/delta、每轮 `runtime` 与完整 `SMPD|` 分解及未归因说明，并严格校验
`SMPD|` 字段全集、拒绝干净/诊断样本混入同一汇总；
（2）新建 `scripts/smp_curve_variants.py`，把 A/B/C/D 单因素执行、亲和性/外部负载记录、
镜像/输入哈希与原始样本归档、反例拒绝和归档重算汇总集中到可复现入口；
（3）给出 lead 串行执行清单与结果填写模板。

**结论边界**：本片只跑 host Python unittest 与只读计划检查，**没有运行任何 QEMU、
`cargo xtask`、构建或 lint**。B（taskset/SMT）、C（外部 CPU 负载）、D（`smp-curve-diag`
分解）**均未运行**；已有 A 变体 5 轮样本是不同 commit 下的单次调用，不与本片新归档
合并。本报告不冻结任何性能门槛，不改阶段条件，不把诊断样本当干净曲线，也不声称
组织级独立复核。结果章节保留给 lead 串行采样后填写真实数字。

## 基线与输入

- 基线 `30cc32e`；共享工作树中本片仅改 owned 文件：
  `scripts/bench_stats.py`、`scripts/test_bench_stats.py`，新增
  `scripts/smp_curve_variants.py`、`scripts/test_smp_curve_variants.py` 与本报告。
  `scripts/bench_baseline.py`、`xtask/**`、kernel、`scripts/ci.py`、docs 索引、
  阶段跟踪表与 `Cargo.lock` 未改。`smp-curve-diag` 特性与钩子在基线已存在
  （`xtask/Cargo.toml` 第 38 行 `smp-curve-diag = ["smp-stress", "kernel/smp-curve-diag"]`，
  `bench-smp-runtime` 的 `cfg!(feature = "smp-stress")` 检查由包含关系满足）。
- 准备时宿主：8 个逻辑 CPU / 4 物理核（SMT 对 `0/1 2/3 4/5 6/7`）、AMD Ryzen 5 3500U、
  QEMU 8.2.2、Python 3.12.3；共享工作树 `/proc/loadavg` 实测 `2.26 2.57 3.43`。
- 隔离校验：`git archive 30cc32e scripts rust-toolchain.toml` 解包到 `/tmp/r7-isolated`，
  仅叠加本片 4 个 scripts 文件后运行两份 host 测试均通过（见命令表）。
- 本片文件 sha256（当前工作树）：
  `bench_stats.py` `1f203b7d9be2758e4914e6ff74685bfdfd98674cc5c79570d58f1263f5c0995e`、
  `test_bench_stats.py` `afd9c768523b8e4fd465ec1e1c1523c91f93065b093a3f5bbc0f4a1798c545b7`、
  `smp_curve_variants.py` `81558c248c4cd78d118771585e6532d3571c0adea69b157043b5bde27c769668`、
  `test_smp_curve_variants.py` `d400252c0125ddedf43b0aa98d818038597ab56119785aeb12441cf320caddce`。

## 实现或审查内容

### `bench_stats.py --smp-curve` 汇总扩展

- 每配置新增 `samples`（与 `cycles` 同值，原始样本不并合）、`rounds`（按归档路径排序的
  每轮 `path/cpus/cycles/runtime/diag`）、`runtime`（runtime 见证每字段逐轮列表）、
  `diag`（完整 `SMPD|` 15 字段逐轮列表，干净曲线为 `null`）、`breakdown`（分组逐轮值，
  见下）、`tsc_over_cycles`（TSC 计数器/该轮 cycles 比值）与 `unattributed` 说明；
  根输出加 `attribution_note`。既有 `cycles/min/max/median/max_over_min/
  median_over_1vcpu/median_delta_percent` 与 A 解析保持。
- 分解分组（`SMP_BREAKDOWN`）：共享锁等待=`lock_spins/lock_wait_tsc/tlb_service_tsc`；
  跨核唤醒=`wake_issued/wake_matched/wake_latency_tsc/wake_latency_max`；
  TLB 失效确认等待=`tlb_wait_tsc/tlb_wait_max/tlb_serial_tsc/activation_wait_tsc/
  activation_wait_max/activation_waits` 加 runtime 的 `activations/retired`；
  页表帧回收=`reclaim_tsc/reclaimed`。TSC 比值覆盖 `lock_wait_tsc/tlb_service_tsc/
  tlb_wait_tsc/tlb_serial_tsc/activation_wait_tsc/reclaim_tsc/wake_latency_tsc`。
- 未归因说明照录诊断口径局限：`lock_wait_tsc` 只计自旋钩子触发后的间隔（不含未争用锁
  持有与不走 ostd 钩子的锁）；`wake_latency_tsc` 只覆盖 `SYS_SEND` 直投跨核唤醒
  （`wake_matched <= wake_issued`）；TLB/回收只覆盖被插桩调用点；插桩开销不扣除；
  计数器跨核可重叠且 `wake_latency_tsc` 与其他核等待重叠，因此**不相加为单一已归因
  总量**，cycles 中未被这些逐轮计数器解释的剩余一律记为未归因（unattributed）。
- 拒绝条件：`SMPD|` 字段集合必须恰为 `curve_diag::render` 的固定 15 字段（缺字段/多字段/
  重复前缀拒绝）；同一 `--smp-curve` 目录中不得同时出现干净样本与 `SMPD|` 样本；
  runtime 见证必须含 `activations`/`retired`。既有 A 解析与反例测试保留，新增
  `test_smp_curve_summarizes_diag_breakdown_per_round`、
  `test_smp_curve_rejects_mixed_clean_and_diagnostic_samples` 与坏 witness 列表中的
  缺字段/多字段/重复前缀用例。

### `smp_curve_variants.py` 单因素执行与归档

| 变体 | feature | 相对 A 的唯一变化 | 默认宿主放置（manifest 记录） |
|---|---|---|---|
| A | `smp-stress` | 基线（无绑定、无外部负载） | 无 `taskset` |
| B | `smp-stress` | QEMU 命令树经 `taskset` 限到每物理核一个逻辑 CPU | `taskset -c 0,2,4,6`（按 `lscpu` 取每核最小逻辑 CPU，至少 4 物理核，否则拒绝） |
| C | `smp-stress` | 在 B 亲和性上，于其余逻辑 CPU 固定忙循环 | `taskset -c 0,2,4,6` + 每核 `1,3,5,7` 各 1 个 `python3 -c 'while True: pass'`（`--load-procs` 可调） |
| D | `smp-curve-diag` | 仅诊断插桩，与 A 同条件（无绑定/无负载） | 无 `taskset` |

- 执行命令均为 `rustup run <toolchain> cargo run --locked -q -p xtask --features <feature> -- bench-smp-runtime`（B/C 前缀 `taskset -c <mask>`；`--locked` 与 `bench_baseline.py` 一致）。`--plan` 只打印计划不写盘。
- 外部负载：`taskset -c <cpu>` 启动忙循环，逐个读取 `os.sched_getaffinity(pid)` 并轮询确认
  观测亲和性等于目标 CPU（修复了刚 spawn 时与 `taskset` 设置掩码的竞态），记录 pid、
  观测亲和性、`/proc/<pid>/cgroup`，退出前按进程组 `SIGKILL` 并回收；启动失败清理已建
  进程并把 manifest 记为 failed。
- manifest（schema 1，`kind=smp-curve-variants`）绑定：label、variant、单因素说明、
  feature、runs、vCPUs、affinity（CPU 列表/前缀/作用域）、load（CPU 列表/进程数/程序）、
  实际 argv、声明的 QEMU 参数模板（注明来自 xtask `qemu_args_sched` 声明、非运行时观测）
  与每轮 180 秒超时、`ci.source_identity`（revision/dirty/files_sha256）、
  `rust-toolchain.toml` 与 `scripts/ci-inputs.lock.json` 哈希、三份镜像
  （`prima-os-bios.img`/`prima-os-ramdisk.img`/`prima-kernel-boot.elf`）sha256 与大小、
  宿主拓扑/QEMU 版本/运行前后 loadavg、self cgroup、`command.log` 哈希与尾部、15 条
  （或 `--runs N`）逐轮记录的 `path/source/cpus/run/size/sha256/cycles/runtime/diag`、
  失败时 `diagnostic/` 保留新鲜部分日志（不计入 rounds）。`summary.json` 保存汇总。
- 拒绝与不静默规则：out 目录非空拒绝（无覆盖、无静默 `--resume`）；目录末级若为
  A/B/C/D 且与 `--variant` 不符拒绝；B/C 亲和性必须在线、互异物理核、不少于 4 个；
  C 负载 CPU 必须在线且与亲和性不交；A/D 传 `--affinity/--load-cpus` 拒绝；B/C 缺
  `taskset` 拒绝；`--require-clean` 脏树拒绝；artifact lock 忙记 `blocked` 且不删锁；
  运行前已存在且运行后未刷新的日志按 `stale evidence refused` 拒绝，缺轮按
  `did not produce a file` 拒绝；D 缺 `SMPD|` 与 A/B/C 出现 `SMPD|` 均拒绝；
  D 归档重算拒绝缺轮、重复轮、哈希不符、删除日志、未列入 manifest 的额外日志、
  目录/manifest/期望 variant 标签不符与干净/诊断混杂（`summarize DIR [--variant V]`）。
  失败、超时、被锁阻塞与中断均保留原状态与日志；重跑须换新 label。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_bench_stats.py'` | 本次 | 退出 0；`Ran 39 tests … OK`（原有 37 + 新增 2，既有 A 解析与反例保留） | host |
| `python3 -B -m unittest discover -s scripts -p 'test_smp_curve_variants.py'` | 本次 | 退出 0；`Ran 9 tests … OK` | host |
| 隔离副本 `/tmp/r7-isolated`（`git archive 30cc32e` + 本片 4 文件）重跑上述两命令 | 本次 | 两份均 `OK`（39 / 9） | host 隔离 |
| `python3 -B scripts/smp_curve_variants.py --variant B --plan --label demo` | 本次 | 退出 0；特征 `smp-stress`，affinity `[0, 2, 4, 6]`，前缀 `taskset -c 0,2,4,6`，load `null` | host 只读 |
| `python3 -B scripts/smp_curve_variants.py --variant C --plan --label demo` | 本次 | 退出 0；affinity `[0,2,4,6]`，load CPUs `[1,3,5,7]` | host 只读 |
| `python3 -B scripts/smp_curve_variants.py --variant D --plan --label demo` | 本次 | 退出 0；feature `smp-curve-diag`，无 affinity/load | host 只读 |
| `python3 -B scripts/smp_curve_variants.py --variant D --affinity 0,2,4,6 --plan` | 本次 | 退出 2；拒绝为 D 传亲和性 | host 反例 |
| `python3 -B scripts/smp_curve_variants.py --summarize /tmp/no-such-archive` | 本次 | 退出 2；缺 manifest 拒绝 | host 反例 |
| `start_load([0, 2], 1)` 宿主短时冒烟（非测试负载） | 本次 | 观测亲和性 `[0]`/`[2]`，cgroup 非空，`stop` 后 `stopped=true` | host 只读旁证 |
| QEMU B/C/D 采样（含 A 同 commit 对照） | **未运行**（由 lead 串行执行） | — | — |

## lead 串行执行清单

前提：本片 scripts 由 lead 提交后，在一份干净 checkout/worktree 上串行执行（建议独立
worktree 与独立 target，PATH 前置 `/usr/lib/llvm-18/bin`）。确认无其它
`cargo`/`xtask`/`qemu-system` 进程、`git status --short` 干净、`/proc/loadavg` 接近
空载；A/B/C/D 使用**同一 commit 同一镜像**（manifest 会记录 revision 与镜像 sha256，
事后核对四份 manifest 的镜像哈希一致；若不一致按限制登记，不合并样本）。工具自动
记录宿主拓扑、loadavg 与 cgroup；B/C 需 `taskset` 可用。

```sh
cd /home/alma/projects/PrimaOS
label=$(date -u +%Y%m%dT%H%M%SZ)
# 先只读确认计划（不写盘）：预期 B/C 用 0,2,4,6，C 负载 1,3,5,7
python3 -B scripts/smp_curve_variants.py --variant B --plan --label "$label"
python3 -B scripts/smp_curve_variants.py --variant C --plan --label "$label"
python3 -B scripts/smp_curve_variants.py --variant D --plan --label "$label"
# 串行执行（每条约 15 次 QEMU，单轮 QEMU 180 秒上限，外层 3600 秒）
python3 -B scripts/smp_curve_variants.py --variant A --label "$label" --require-clean
python3 -B scripts/smp_curve_variants.py --variant B --label "$label" --require-clean
python3 -B scripts/smp_curve_variants.py --variant C --label "$label" --require-clean
python3 -B scripts/smp_curve_variants.py --variant D --label "$label" --require-clean
# 归档路径：target/smp-curve-variants/"$label"/{A,B,C,D}/
# 独立复核（逐变体）：重算并校验哈希/variant/轮次，不修改归档
for v in A B C D; do
  python3 -B scripts/smp_curve_variants.py --summarize \
    "target/smp-curve-variants/$label/$v" --variant "$v" >/tmp/r7-"$label"-"$v".json || echo "VERIFY FAIL $v"
done
```

- 隔离负载要求：采样期间不并行运行任何构建、测试、文档或另一 QEMU；C 变体的固定负载
  只能由工具启动，执行前后确认无残留忙循环（`pgrep -af 'while True: pass'`）。宿主仅
  4 物理核时，C 的“其余逻辑 CPU”是 QEMU 所用物理核的 SMT 兄弟核（见限制）。
- 不静默重跑规则：任一命令退出非零（`failed`/`timed_out`/`blocked`/`interrupted`）时
  保留 `target/smp-curve-variants/<label>/<variant>/` 下 manifest、command.log 与
  `diagnostic/`；若要重试，换新 `--label`（或改 `--out` 到同名 variant 的新父目录），
  旧失败目录保持原样并在报告失败表中登记；不得删除/改写旧日志或用成功重跑覆盖历史。
- 变体顺序与对照：建议同一 label 下依次 A→B→C→D（工具每次独立调用 xtask 构建，镜像
  哈希记录在 manifest）；若沿用 `/tmp/lead-capq`（commit `0534b93`）的旧 A 五轮，
  必须写明它与新 commit 的 B/C/D 条件不同，不能直接做差，最好同 commit 重跑 A。
- 结果填写模板（真实数字由 lead 采样后填入，勿预先填）：

```markdown
### 变体结果（commit <rev>，label <label>，镜像 bios sha256 <sha>）

| 变体 | vCPU | 原始 samples（升序） | min | median | max | max_over_min | 相对 A 1 vCPU 中位数 |
|---|---:|---|---:|---:|---:|---:|---:|
| A | 1 | | | | | | 1.000x |
| A | 2 | | | | | | |
| A | 4 | | | | | | |
| B | 1/2/4 | | | | | | |
| C | 1/2/4 | | | | | | |
| D | 1/2/4 | | | | | | |

宿主与放置：拓扑/SMT、loadavg 前后、亲和性、负载 pid/cgroup 是否与计划一致；
B−A = 亲和性/SMT 放置差；C−B = 外部负载差；D−A = 插桩差（开销未扣）。

### D 变体耗时分解（逐轮原始值见 summary.json）

| vCPU | lock_spins / lock_wait_tsc / tlb_service_tsc | wake_issued / wake_matched / wake_latency_tsc / wake_latency_max | tlb_wait_tsc / tlb_wait_max / tlb_serial_tsc | activation_wait_tsc / activation_wait_max / activations / retired | reclaim_tsc / reclaimed | TSC 计数器/cycles | 未归因说明 |
|---|---|---|---|---|---|---|---|

### 失败/未运行登记

| 变体/轮次 | 状态 | 退出码/原因 | 归档路径 | 处理 |
|---|---|---|---|---|
```

## 失败、反例与限制

- **未运行项**：B/C/D 与本片重跑 A 均未执行，QEMU 采样、构建、lint、完整 workspace
  与 docs 检查由 lead 执行；本报告不声称跑过这些命令。已有 A 五轮的原日志留在
  `/tmp/lead-capq/target/prima-os/SMPSCURVE-*.log`，不并入新归档。
- **C 变体放置限制（照实登记）**：本机仅 4 物理核，B 的默认掩码已用尽每核一个逻辑 CPU，
  因此 C 的“其余逻辑 CPU”`[1,3,5,7]` 是 QEMU 所用核心的 SMT 兄弟线程，不是互不共享
  执行资源的独立物理核。C−B 因此混合“外部负载 + SMT 兄弟争用”；在更多物理核的宿主上
  默认补集将是独立逻辑 CPU。若需严格“其余物理核”，须在至少 8 物理核宿主执行并记录
  `lscpu` 与显式 `--affinity/--load-cpus`。
- **声明的 QEMU 参数**：manifest 中的 QEMU 参数模板来自 xtask `qemu_args_sched` 代码
  声明，包装器无法直接观测 xtask 传给 QEMU 的 argv；实际镜像身份以三份文件哈希与日志
  witness 绑定。若需运行时 argv 观测需另加非本片范围的手段。
- **诊断边界**：`SMPD|` 各计数器只覆盖插桩路径、可能有跨核重叠且不扣插桩开销；
  `wake_matched <= wake_issued`；`lock_wait_tsc` 是争用等待下界而非全部锁持有时间；
  未归因部分不强行量化，只按逐轮计数器与 cycles 的比值报告。D 不得与 A/B/C 混入同一
  汇总目录（工具在解析、汇总与归档重算三层拒绝）。
- **证据边界**：共享工作树运行结果已用 `/tmp/r7-isolated` 基线叠加副本复核；两份测试
  均只覆盖 host 逻辑，不替代 QEMU 实测。7-B 保持 `[ ]`；不冻结门槛、不改阶段条件或
  白名单。

## 阶段/profile 影响

无阶段/profile/白名单/门槛改动。本片只补 R7 所需测量工具与清单；7-B 的 B/C/D 对照与
耗时分解待 lead 串行采样后写入本报告“变体结果/耗时分解”章节，并由 lead 更新阶段
跟踪与证据索引。组织级独立复核仍为签署前置条件，未做。

## 后继关系

承接[阶段 7 缺口审查](2026-12-26-stage7-gap-review.md) R7、
[7-B 曲线复核](2026-12-26-stage7-7b-smp-curve-review.md)（A 五轮与诊断钩子）及
[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。lead 完成采样后在本
报告填写真实样本、离散度、B/C/D 对照与 `SMPD|` 分解，并保留任何失败/超时归档；本报告
不构成阶段 7 或 7-0/7-B 的签署证据。
