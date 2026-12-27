---
id: report-stage7-r7-smp-results-20261227
kind: report
authority: scoped-tooling-and-measurement-preparation
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# R7 7-B SMP 对照：A/B/C/D 工具复核、判据、已有样本核对与 lead 串行清单

## 结论与范围

本片按[阶段 7 缺口审查](2026-12-26-stage7-gap-review.md) R7 与
[变体工具清单](2026-12-26-stage7-7b-smp-variants.md)复核并补齐 A/B/C/D 对照工具与判据：
（1）`scripts/bench_stats.py` 严格校验 `SMPSCURVE-<1|2|4>-<run>.log` 名称与轮号（拒绝 run 0、
前导零、缺轮/重号），按数值轮序汇总，防止旧单核压力样本或重复轮混入；
（2）`scripts/smp_curve_variants.py --summarize` 除哈希外再核对 manifest 每轮 `cpus/run` 与
`runtime`/`diag` 见证同归档日志一致；
（3）新增 `--compare DIR`，校验 `DIR/{A,B,C,D}` 来自同一干净候选（revision、
`files_sha256`、inputs、QEMU 配置、宿主拓扑一致，A/B/C 镜像哈希一致，D 镜像因插桩另行记录）、
每配置 5 轮、单因素配置合法，并输出每轮 cycles、中位数、最小至最大范围、离散度、描述性异常轮，
以及 B 对 A、C 对 B、D 对 A 的同 vCPU 中位数差/比/变化率、范围是否重叠和 D 的分轮分解；
D 的跨核累计等待**只分轮列出、绝不相加为墙钟时间**，未归因剩余单列。
（4）本报告给出 lead 串行 4 变体 × 1/2/4 vCPU × 5 轮 = 60 份日志的精确命令矩阵、回填模板与
签名清单，并单独登记本机查到的历史/中断样本。

**结论边界**：本片只运行聚焦 host Python unittest 与只读 `--plan`/错误路径检查，
**没有运行任何 QEMU、`cargo`、`cargo xtask`、构建、lint 或 `docs.py`**，也没有提交。
新候选的 60 份日志**未运行**；B/C/D 都未取得本轮样本；报告不填写任何真实性能数字，
不冻结数值门槛，不据历史 A 变体四核慢 25.96% 断言锁竞争。已有旧日志与中断归档与当前候选
不同版且不完整，已单列且不和新候选混算。本报告不是组织级独立复核或阶段签署。

## 基线与输入

- 基线 HEAD `205877d`。共享工作树当时已有其它成员未提交改动（`scripts/ci.py`、`scripts/test_ci.py`、
  `prima-user/**` 等，不属于本片）；本片只改 owned 文件：
  `scripts/bench_stats.py`、`scripts/test_bench_stats.py`、`scripts/smp_curve_variants.py`、
  `scripts/test_smp_curve_variants.py` 与本报告。`xtask/**`、kernel、`scripts/bench_baseline.py`、
  `scripts/ci.py`、`Cargo` 文件、docs 索引/目录/阶段跟踪表未改。
- 本片 4 个脚本文件 sha256（当前工作树）：
  `bench_stats.py` `9879309ff45148d28bc1bf099543da36ab072ea820949638d76979914621cf40`、
  `test_bench_stats.py` `be81b60a63209ba17a0d80232517b1fa8aa30ed988477d008391fdf7d1f9ce7d`、
  `smp_curve_variants.py` `0401930ecb39652d86a5813f5960f95d46c4b8293f00daa7fd9ebb05bbee22cc`、
  `test_smp_curve_variants.py` `21bb3c826ade835ddd50bd829522de0cf26a8aa386bc4238f8b79b2a986f4372`。
- 准备时宿主（只读 `--plan` 探测）：8 逻辑 CPU / 4 物理核（SMT 对 `0/1 2/3 4/5 6/7`，
  socket 0，AMD Ryzen 5 3500U）、QEMU 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.18)、Python 3.12.3；
  共享工作树 `/proc/loadavg` 实测 `2.50 2.95 2.92 2/1608 114810`，并观察到宿主自有
  Windows KVM `qemu-system-x86_64`（KVM，与 PrimaOS 采样无关）和同机其它代理活动。
  采样时需记录同一宿主拓扑与 loadavg；宿主机非专用干净 runner 是已知限制。
- 承接契约与报告：[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)、
  [7-B 运行报告](2026-12-20-stage7-7b-smp-runtime.md)、
  [曲线复核](2026-12-26-stage7-7b-smp-curve-review.md)、
  [变体工具与清单](2026-12-26-stage7-7b-smp-variants.md)。
- 隔离校验：`git archive HEAD scripts rust-toolchain.toml` 解包到 `/tmp/r7-gapfix2-isolated`，
  仅叠加本片 4 个脚本后两份 host 测试均通过（见命令表），说明结果不依赖共享工作树中
  其它成员的未提交修改。

## 实现或复核内容

### 变体与单因素配置（复核确认）

| 变体 | feature | 相对 A 的唯一变化 | 默认宿主放置（`--plan` 实测） |
|---|---|---|---|
| A | `smp-stress` | 无（干净基线） | 无 `taskset`、无外部负载 |
| B | `smp-stress` | QEMU 构建+运行命令树经 `taskset` 限到每物理核一个逻辑 CPU | `taskset -c 0,2,4,6`（无负载） |
| C | `smp-stress` | 在 B 亲和性上增加固定忙循环 | `taskset -c 0,2,4,6` + 负载 CPU `[1,3,5,7]` × 1 进程 |
| D | `smp-curve-diag` | 仅 `smp-curve-diag` 插桩（含 `smp-stress`），与 A 同放置 | 无 `taskset`、无外部负载 |

`xtask/Cargo.toml` 的 `smp-stress`/`smp-curve-diag` 与 `bench-smp-runtime --runs` 透传已存在
（基线 `610e30c`）；工具调用 `rustup run <toolchain> cargo run --locked -q -p xtask --features
<feature> -- bench-smp-runtime --runs 5`，xtask 按 `run=1..5` 外循环、`smp=[1,2,4]` 内循环
各跑一次 QEMU 并写 `target/prima-os/SMPSCURVE-<smp>-<run>.log`。

### `bench_stats.py` 轮号与归档名收紧

- `SMP_CURVE_FILE` 由 `([124])-(\d+)` 收紧为 `([124])-([1-9]\d*)`，且文件名必须匹配该模式；
  非 `SMPSCURVE-<1|2|4>-<run>=1..>.log`（如 `SMPSCURVE-1-0.log`、前导零 `-01`）一律
  `FormatError`。`run=0` 是 `test-smp-stress` 的单核启动压力样本，不是曲线轮次。
- `smp_rounds` 按数值轮号排序并要求每 vCPU 配置轮号恰为 `1..N`；缺轮、重号或改名会被拒绝，
  避免 `bench_stats.py --smp-curve target/prima-os` 误把旧新样本或 run 0 混入。
- 既有 `SMPD|` 固定 15 字段全集校验、干净/诊断不得混入同一汇总、每轮 `runtime`/`diag`
  逐轮列表、`breakdown`、`tsc_over_cycles` 与 `unattributed` 说明保持不变。

### `smp_curve_variants.py` 归档校验与 `--compare`

- `summarize()` 现在除重算日志哈希、variant/feature、轮次齐全外，还核对 manifest 每轮
  `cpus`/`run` 与文件名一致、manifest 保存的 `runtime`/`diag` 与重读归档日志完全一致；
  返回值附带 `source`、`inputs`、`qualification`、`host_before/after`、`load_processes`、
  起止时间与耗时，供跨变体核对。
- 新增 `compare(archives, expected_runs=5)` 与 CLI `--compare DIR`（`DIR/{A,B,C,D}`，
  `--runs` 可改预期轮数）：
  - 每份归档走 `summarize`（哈希、轮号、单因素日志内容、状态 passed）；
  - 配置校验：`runs` 等于预期（默认 5）、`vcpus=[1,2,4]`、`single_factor`/feature 符合变体；
    A/D 无亲和性与负载；B/C 亲和性按该归档记录的宿主拓扑校验在线且每物理核一个逻辑 CPU；
    B 无负载；C 负载 CPU 在线、非空、与亲和性不交；B 与 C 亲和性必须相同（C 只加负载）；
  - 同候选校验：四份 `source.dirty=false`，`revision`、`files_sha256`、`inputs`、`qemu`、
    宿主拓扑完全一致；A/B/C 三份镜像 sha256 一致（同一 `smp-stress` 构建），D 因
    `smp-curve-diag` 镜像哈希本就不同，只要求完整记录（绑定同一源码/输入，不要求同镜像）；
  - 每变体每 vCPU 输出：`by_run`（轮号→cycles）、`samples_sorted`、`min`、`median`、`max`、
    `max_over_min`、`spread_percent`（`100*(max-min)/median`）、`anomaly_rounds`；
  - 异常轮定义：同一变体/vCPU 内落在 Tukey `1.5*IQR` 之外的轮次，**仅作描述，不是通过门槛**
    （`anomaly_rule` 明示，不冻结数值）；
  - 同 vCPU 比较 `B_vs_A`、`C_vs_B`、`D_vs_A`：中位数差 `delta_cycles`、比 `ratio`、变化率
    `percent`、双方 `[min,max]` 范围与 `ranges_overlap`（只描述范围是否相交）；
  - `d_breakdown` 逐 vCPU 给出逐轮 `diag`、`breakdown`、`tsc_over_cycles`、runtime 的
    `activations/retired` 与 `unattributed`；根输出 `overlap_rule` 与 `attribution_note` 明确：
    D 的 `SMPD|` 是可能跨核重叠的累计等待，**不得相加当墙钟时间或从 cycles 直接扣减**，
    D−A 差值含插桩开销与宿主噪声且不扣除，未被计数器解释的剩余记未归因；
  - `caveats` 明列：B−A 是放置/亲和性（整命令树被限制，不等于单独 SMT）；C−B 在本机
    4 物理核宿主上是 SMT 兄弟线程的外部负载，混合外部负载与兄弟争用；D−A 是插桩差且不扣开销；
    5 轮串行中位数与范围只作描述；任何差值不证明内核锁竞争；不冻结性能门槛。
- CLI 只读路径：`--plan` 不写盘；`--summarize`/`--compare` 缺目录/损坏归档退出 2；
  二者不能和运行选项混用。归档非空拒绝覆盖，失败/超时/被锁阻塞/中断保留原状态与日志，
  重跑须换新 label（本片未改这些既有规则）。

### 未解释开销与归因规则（写入判据）

- **B−A**：同 vCPU 中位数差只表示“亲和性/放置”这一单因素变化下的观测差，不能拆成 SMT 单独贡献。
- **C−B**：同 vCPU 中位数差只表示“在 B 上增加外部负载”的观测差；4 物理核宿主上混合 SMT 兄弟争用，
  需在报告照实登记；如需独立物理核负载须在 ≥8 物理核宿主重采并记录 `lscpu`/显式 CPU 掩码。
- **D−A**：同 vCPU 中位数差为插桩观测差（含未扣除开销与宿主噪声），**单列为未解释开销差**；
  `SMPD|` 各项只按逐轮原始值和 `TSC 字段/cycles` 比值报告，**禁止求和**。只有各项与同轮
  cycles 同量级时才可描述为主要等待来源，否则保留未归因。
- 历史 A 单次调用四核中位数比单核高 25.96%、max/min 1.21–1.52（见曲线复核）来自非隔离宿主
  且只采 A，不作为锁竞争证据；本轮 New A/B/C/D 需同 commit 齐跑后才可做同配置对照。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_bench_stats.py'` | 本次（改动前） | 退出 0；`Ran 39 tests … OK` | host 基线 |
| `python3 -B -m unittest discover -s scripts -p 'test_smp_curve_variants.py'` | 本次（改动前） | 退出 0；`Ran 10 tests … OK` | host 基线 |
| 同上两条（改动后，共享工作树） | 本次 | 均退出 0；`Ran 40 tests … OK`、`Ran 13 tests … OK`（新增轮号反例 1 项、compare 2 项、Tukey 异常轮 1 项） | host |
| 隔离副本 `/tmp/r7-gapfix2-isolated`（`git archive HEAD scripts rust-toolchain.toml` + 本片 4 脚本）重跑两条 | 本次 | 均退出 0；`Ran 40 tests … OK`、`Ran 13 tests … OK` | host 隔离 |
| `python3 -B scripts/smp_curve_variants.py --variant {A,B,C,D} --plan --label demo` | 本次 | 各退出 0；A `smp-stress` 无亲和/负载；B `taskset -c 0,2,4,6`；C 同 B 亲和 + 负载 `[1,3,5,7]`；D `smp-curve-diag` 无亲和/负载；`argv` 末尾 `bench-smp-runtime --runs 5` | host 只读 |
| `python3 -B scripts/smp_curve_variants.py --variant D --affinity 0,2,4,6 --plan` | 本次 | 退出 2；拒绝 D 传亲和性 | host 反例 |
| `python3 -B scripts/smp_curve_variants.py --compare /tmp/no-such-r7`、`--summarize /tmp/no-such-r7` | 本次 | 均退出 2；`missing manifest.json` | host 反例 |
| `python3 -B -c` 读取 `target/prima-os/SMPSCURVE-*.log`（只读核对） | 本次 | 旧 15 份样本见下节；新 `SMPSCURVE-1-0.log` 等见下节 | host 只读 |
| QEMU 60 份 A/B/C/D 日志（4 变体 × 1/2/4 vCPU × 5 轮） | **未运行**（由 lead 串行执行） | — | — |
| 构建、`cargo xtask`、`cargo test`、lint、`docs.py`、提交 | 本片**未运行**（由 lead 执行） | — | — |

## 结果字段与填写方法（真实数字待 lead 采样后填入）

采样后以 `/tmp/r7-<label>-compare.json`（`--compare` 输出）为准回填，不手工重算中位数；
不得删改失败归档或用重跑覆盖历史失败。下面所有单元格在采样前保持空白/未运行。

### 方法

- 相同 vCPU 内比较，不跨 vCPU 推导；每个变体每个 vCPU 必须恰有 5 轮 `1..5`。
- B 对 A（亲和性/放置）、C 对 B（背景负载）、D 对 A（插桩）都使用同 vCPU 中位数作为点比较，
  同时必须列出 5 轮原始 cycles、最小至最大范围、`max_over_min`、`spread_percent` 与异常轮；
  并标注两范围是否重叠。差值不直接推断内核因果；D 的计数器不相加。
- 配置校验以 `--compare` 退出 0 为准；若任一校验失败，按“失败/未运行登记”登记并按限制重采。

### 变体原始样本与离散度模板

标头须填实：commit `<rev>`、label `<label>`、`files_sha256 <sha>`、A/B/C 镜像
`prima-os-bios.img sha256 <sha_abc>`、D 镜像 `<sha_d>`、A/B/C/D 宿主 loadavg 前后与拓扑。

| 变体 | vCPU | 第 1 轮 | 第 2 轮 | 第 3 轮 | 第 4 轮 | 第 5 轮 | min | median | max | max_over_min | spread% | 异常轮（描述性） |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| A | 1 | | | | | | | | | | | |
| A | 2 | | | | | | | | | | | |
| A | 4 | | | | | | | | | | | |
| B | 1 | | | | | | | | | | | |
| B | 2 | | | | | | | | | | | |
| B | 4 | | | | | | | | | | | |
| C | 1 | | | | | | | | | | | |
| C | 2 | | | | | | | | | | | |
| C | 4 | | | | | | | | | | | |
| D | 1 | | | | | | | | | | | |
| D | 2 | | | | | | | | | | | |
| D | 4 | | | | | | | | | | | |

### 同 vCPU 对照模板（B vs A / C vs B / D vs A）

| 比较 | vCPU | 基准中位数 | 变体中位数 | delta cycles | ratio | percent | 基准范围 | 变体范围 | 范围重叠 | 单列说明 |
|---|---:|---:|---:|---:|---:|---:|---|---|---|---|
| B vs A | 1/2/4 | | | | | | | | | 亲和性/放置；不拆 SMT |
| C vs B | 1/2/4 | | | | | | | | | 外部负载；本机含 SMT 兄弟争用 |
| D vs A | 1/2/4 | | | | | | | | | 插桩差/未解释开销；不扣开销 |

### D 变体逐轮分解模板（禁止相加为墙钟时间）

每格填同 vCPU 的 5 轮逐轮值（或“轮号→值”），保持原始单位；另填 `TSC 字段/cycles` 比值。
`未归因` 列写明未被这些计数器解释的 cycles 剩余，不强行量化。

| vCPU | 轮 | 共享锁等待 `lock_spins/lock_wait_tsc/tlb_service_tsc` | 跨核唤醒 `wake_issued/wake_matched/wake_latency_tsc/wake_latency_max` | TLB 确认/串行/换根等待 `tlb_wait_tsc/tlb_wait_max/tlb_serial_tsc/activation_wait_tsc/activation_wait_max/activation_waits` + `activations/retired` | 页表帧回收 `reclaim_tsc/reclaimed` | 各 TSC/cycles 比值 | 未归因说明 |
|---|---|---|---|---|---|---|---|
| 1 | 1..5 | | | | | | |
| 2 | 1..5 | | | | | | |
| 4 | 1..5 | | | | | | |

### 失败/未运行登记模板

| 变体/轮次 | 状态（未运行/failed/timed_out/blocked/interrupted） | 退出码/原因 | 归档路径（target/smp-curve-variants/<label>/<variant>/） | 处理（保留原样/新 label 重跑） |
|---|---|---|---|---|
| | | | | |

## 已有本机样本与归档核对（不并入新候选）

| 材料 | 观察 | 与当前候选差异/可用性 |
|---|---|---|
| `target/smp-curve-variants/rev7-1253/A/` | `manifest.json` `status=running`、`rounds=[]`、`source.revision=1253b1b`、`dirty=true`、`started=2026-12-27T05:23:44Z`；仅 `command.log` 3 条 `PASS SMP-CURVE`（1-1=5426441223、2-1=5493518310、4-1=6742107288），无 `summary.json`、无本轮归档日志 | **中断的部分归档**（无进程在跑，未最终化）；不同 revision 且脏树；`--summarize` 会因 status 非 passed 拒绝。不删除、不重算、不并入新候选；lead 可用新 label 重采 |
| `target/prima-os/SMPSCURVE-{1,2,4}-{2..5}.log` | mtime 2026-12-26T06:34–06:37Z；cycles 1 vCPU `7300534248/6406698207/6353573541/6326381397`、2 vCPU `8332345770/5935543446/5872092051/6628248522`、4 vCPU `8214879351/8528024085/8647758168/9712529631`，与[7-B 运行报告](2026-12-20-stage7-7b-smp-runtime.md)历史表一致；`SMP|runtime` 仅 15 键（缺 `metered/timers/parked/restored/throttles/charged`） | **历史旧版样本**：无提交绑定、字段集与当前不同；首轮 1-1/2-1/4-1 已于 2026-12-27 被覆盖，无法组成完整 5 轮；不得并入新归档或充当本轮 A 基线 |
| `target/prima-os/SMPSCURVE-{1,2,4}-1.log`（2026-12-27T05:24Z） | 来自上述 `rev7-1253` 脏树中断 A 运行的首轮：5426441223 / 5493518310 / 6742107288；`runtime` 21 键 | 中断样本，每配置仅 1 轮；不完整、不并入 |
| `target/prima-os/SMPSCURVE-1-0.log`（2026-12-27T05:13Z） | cycles 5827414131；`test-smp-stress` 单核启动压力样本（无 AP），非曲线轮次 | 收紧后的 `bench_stats.py` 以 run 0 拒绝；与正式曲线分开。`/tmp/rev7-smp` 是同次压力测试 stdout，无 manifest/提交绑定 |
| `/tmp/rev7-smp-A`（0 字节）、`/tmp/rev7-smp-host`（内核 host 测试输出） | 草稿/测试输出，不是归档 | 不可作为 R7 样本 |

**结论**：本机没有可复用的同候选 A/B/C/D 归档；60 份新样本（4×15）全部**未运行**。
若 lead 已有其它位置的旧 A 五轮（含历史 0534b93 单次调用），同样因版本/镜像/宿主条件不同只可单列，
不得与新 B/C/D 做差；建议同 commit 重跑四条变体。

## lead 串行执行命令矩阵与签名清单

### 前置条件与通用环境

1. 干净 checkout 或在**干净 worktree**（含本片提交与 `610e30c`）；在采样期间不并行运行其它
   `cargo`/构建/测试/QEMU/文档任务；共享工作树有其它成员未提交改动时不要直接采样。
2. `git status --short` 必须为空（`--require-clean` 会再次拒绝脏树）；确认
   `pgrep -a 'cargo|rustc|qemu-system|xtask'` 无其它 PrimaOS 任务（本机宿主自有 Windows KVM
   `qemu-system-x86_64` 若存在，照实记录 loadavg；它不是本工具启动的），
   `pgrep -af 'while True: pass'` 无残留 C 负载忙循环。
3. `PATH=/usr/lib/llvm-18/bin:$PATH`；`taskset` 可用；`lscpu`/`qemu-system-x86_64 --version` 可读；
   `target/prima-os-artifacts.lock` 未被占用（忙时工具记 `blocked` 且不删锁）。
4. 环境变量：工具经 `ci.environment` 自动设置 `LC_ALL=C`、`LANG=C`、`CARGO_BUILD_JOBS=2`、
   `PRIMA_MUSL_JOBS=2`、`CARGO_NET_OFFLINE=true`、`RUSTUP_TOOLCHAIN=nightly-2026-09-17`、
   `LAKE_NO_CACHE=true`、`MATHLIB_NO_CACHE_ON_UPDATE=1` 并剥离选择器变量；继承调用者 `PATH`
   （lead 需前置 LLVM 18）。无需 `PRIMA_LINUX_ELF`。QEMU 每轮超时固定 180 秒
   （`SMP_STRESS_TIMEOUT`，无环境变量覆盖）；整条命令默认 3600 秒（`--timeout` 可调）。
5. 四条命令在同一 label 下依次串行；A→B→C→D 顺序建议。每条约 15 次 QEMU + 1 次 `cargo run`
   构建（`--locked`）；工具先打印 `PASS`/`FAILED` 与 manifest 路径，退出 0 仅当 15 轮全部有效
   且镜像身份齐全。若任一命令非 0（failed/timed_out/blocked/interrupted）：保留
   `target/smp-curve-variants/<label>/<variant>/`（manifest、command.log、可用的 `diagnostic/`），
   **不得删除/改写旧归档**；换新 `--label` 重跑该变体（或全套）并在“失败/未运行登记”记录旧 label。
   `--compare` 不要求四份 label 相同，但要求 revision/files_sha256/inputs/qemu/拓扑一致；
   重跑后若 revision/files 变化须整体重采，不可拼候选。

### 精确命令矩阵

| 变体 | feature | 宿主放置/负载 | 输出目录（相对仓库根） | 命令（在同环境串行执行） |
|---|---|---|---|---|
| 预检 | — | 只读计划；不写盘 | 无 | `for v in A B C D; do python3 -B scripts/smp_curve_variants.py --variant "$v" --plan --label "$label" > "/tmp/r7-$label-plan-$v.json"; done` |
| A | `smp-stress` | 无 taskset、无负载 | `target/smp-curve-variants/<label>/A/` | `python3 -B scripts/smp_curve_variants.py --variant A --label "$label" --require-clean` |
| B | `smp-stress` | `taskset -c 0,2,4,6`，无负载 | `target/smp-curve-variants/<label>/B/` | `python3 -B scripts/smp_curve_variants.py --variant B --label "$label" --require-clean` |
| C | `smp-stress` | `taskset -c 0,2,4,6` + 忙循环 CPU `1,3,5,7` 各 1 | `target/smp-curve-variants/<label>/C/` | `python3 -B scripts/smp_curve_variants.py --variant C --label "$label" --require-clean` |
| D | `smp-curve-diag` | 无 taskset、无负载 | `target/smp-curve-variants/<label>/D/` | `python3 -B scripts/smp_curve_variants.py --variant D --label "$label" --require-clean` |
| 逐变体复核 | — | 重读归档校验哈希/轮号/变体并输出 summary | stdout | `python3 -B scripts/smp_curve_variants.py --summarize "target/smp-curve-variants/$label/$v" --variant "$v" > "/tmp/r7-$label-summary-$v.json"` |
| 跨变体复核 | — | 校验 60 份同候选并输出同 vCPU 对照与 D 分解 | stdout | `python3 -B scripts/smp_curve_variants.py --compare "target/smp-curve-variants/$label" --runs 5 > "/tmp/r7-$label-compare.json"` |
| 独立统计入口（可选） | — | 直接重读某一变体目录（该变体 15 份） | `/tmp/...json` | `python3 -B scripts/bench_stats.py --smp-curve "target/smp-curve-variants/$label/$v" --json "/tmp/r7-$label-benchstats-$v.json"` |

完整串行脚本（在锁定候选的干净 worktree/仓库根执行）：

```sh
cd /home/alma/projects/PrimaOS
export PATH=/usr/lib/llvm-18/bin:$PATH
label=$(date -u +%Y%m%dT%H%M%SZ)
git rev-parse HEAD
git status --short
cat /proc/loadavg
lscpu -p=CPU,CORE,SOCKET,ONLINE
command -v taskset
pgrep -a 'cargo|rustc|qemu-system|xtask' || true
pgrep -af 'while True: pass' || true
for v in A B C D; do
  python3 -B scripts/smp_curve_variants.py --variant "$v" --plan --label "$label" \
    > "/tmp/r7-$label-plan-$v.json"
done
# 串行执行；每条含构建 + 15 次 QEMU（run 1..5，内层 1/2/4 vCPU），单轮 QEMU 180s 上限
python3 -B scripts/smp_curve_variants.py --variant A --label "$label" --require-clean
python3 -B scripts/smp_curve_variants.py --variant B --label "$label" --require-clean
python3 -B scripts/smp_curve_variants.py --variant C --label "$label" --require-clean
python3 -B scripts/smp_curve_variants.py --variant D --label "$label" --require-clean
pgrep -af 'while True: pass' || true   # 确认 C 负载无残留
for v in A B C D; do
  python3 -B scripts/smp_curve_variants.py --summarize \
    "target/smp-curve-variants/$label/$v" --variant "$v" \
    > "/tmp/r7-$label-summary-$v.json" || echo "VERIFY FAIL $v"
done
python3 -B scripts/smp_curve_variants.py --compare \
  "target/smp-curve-variants/$label" --runs 5 \
  > "/tmp/r7-$label-compare.json" || echo "COMPARE FAIL"
for v in A B C D; do
  python3 -B scripts/bench_stats.py --smp-curve \
    "target/smp-curve-variants/$label/$v" \
    --json "/tmp/r7-$label-benchstats-$v.json" || echo "BENCH_STATS FAIL $v"
done
```

说明：C 变体在 4 物理核宿主上默认负载 CPU `[1,3,5,7]` 是 QEMU 亲和核的 SMT 兄弟；
若在 ≥8 物理核宿主执行，先用 `--plan` 核对 `affinity.cpus` 与 `load.cpus`，必要时显式传
`--affinity`/`--load-cpus` 并在报告记录。归档目录只含 15 份 `SMPSCURVE-*.log` 与
manifest/summary/command.log，不含整机日志；原始日志留在 ignored `target/`，报告只嵌关键数值。

### 回填步骤与签名清单（给 lead）

1. 用 `/tmp/r7-<label>-compare.json` 填“变体原始样本与离散度”“同 vCPU 对照”和 D 分解表；
   核对 `candidate.revision` 等于候选提交、`files_sha256` 与四份 manifest 一致；
   记录 A/B/C/D 的 `host.loadavg_before/after` 与 `host.topology`。
2. 将任何失败/超时/阻塞/中断轮次和旧归档写入“失败/未运行登记”；历史样本不得填入本轮表。
3. 签署前逐项勾选（只勾实际核验项，未运行不得写通过）：

| 复核项 | 通过条件 | lead 记录（日期/证据路径） |
|---|---|---|
| 候选绑定 | 四份 manifest 同一干净 revision、相同 `files_sha256`/inputs/QEMU 配置/宿主拓扑；A/B/C 镜像 sha256 相同，D 镜像单独记录 | |
| 轮号与摘要 | 每变体 15 份，轮号恰为 `1..5`×{1,2,4}，重读哈希/见证与 manifest 一致；`--summarize` 四份均退出 0 | |
| 跨变体比较 | `--compare` 退出 0；读取 B_vs_A、C_vs_B、D_vs_A 同 vCPU 中位数/范围/重叠与异常轮 | |
| 离散度与异常轮 | 每配置列出 5 轮原始 cycles、min/median/max、max_over_min、异常轮（Tukey 仅描述，不作门槛） | |
| D 分解口径 | 仅逐轮原始值与 TSC/cycles 比值；未相加为墙钟；未归因与插桩开销单列；不据 D−A 直接断言锁竞争 | |
| 失败与旧样本 | 失败/超时/阻塞/中断均保留并登记；已有旧日志与 `rev7-1253` 中断归档未混入新候选 | |
| 阶段/文档 | 本报告已写入真实回填值；阶段跟踪与证据索引由 lead 更新；7-B 保持未勾选，组织级独立复核另办 | |

## 失败、反例与限制

- **未运行项**：60 份 A/B/C/D QEMU 日志、构建、`cargo xtask`、`cargo test`、lint、`docs.py`
  与提交均由 lead 承担；本片不声称跑过。7-B 的 B/C/D 对照、D 分解数值和曲线离散度仍未取得。
- **工具反例覆盖**：host 测试覆盖非法轮号/run 0/前导零/缺轮（`test_smp_curve_rejects_bad_round_numbering`）、
  跨变体重号/缺轮/删日志/哈希不符/混杂/标签错（既有 summarize 测试）、以及 `--compare` 的
  revision、镜像、runs、B/C 亲和性、脏树、B 带负载、缺失变体归档拒绝与 D 镜像按设计不同、
  Tukey 异常轮描述性用例。
- **C 变体放置限制**：本机仅 4 物理核（8 逻辑），B 默认掩码已每核一个逻辑 CPU，C 的剩余
  逻辑 CPU `[1,3,5,7]` 是 SMT 兄弟线程，因此 C−B 混合外部负载与兄弟争用而非独立物理核争用；
  要分离两者须在 ≥8 物理核宿主重采并记录拓扑。
- **宿主噪声限制**：共享宿主同时存在 Windows KVM 虚拟机及同机任务，`--require-clean` 只保证
  checkout 干净，不保证 runner 空闲；A/D 观测可能带宿主噪声，需同次齐跑四条变体并用
  loadavg/范围/异常轮呈现，不把差值直接归因内核锁。G6 的干净 runner 基线要求仍未满足，
  这 60 份日志不能抵扣 G6 五类基准采样。
- **D 插桩边界**：`SMPD|` 各计数器只覆盖插桩路径、跨核可重叠、不扣插桩开销、`wake_matched<=wake_issued`、
  `lock_wait_tsc` 是等待下界；工具拒绝相加，报告只按逐轮比值描述；本轮未重新编译/运行 D 镜像，
  钩子编译状态沿用前片记录。
- **fail-closed 收紧影响**：`bench_stats.py --smp-curve target/prima-os` 现会拒绝 `SMPSCURVE-1-0.log`
  等非曲线 name/run（退出 2）；这是预期行为，正式统计应指向各变体归档目录（仅含 15 份规范名日志）。
- **组织级复核**：本片未做独立评审、未冻结任何性能门槛、未改阶段/profile/白名单/默认配置。

## 阶段/profile 影响

无阶段/profile/白名单/默认镜像/门槛改动。7-B 保持未勾选；R7 剩余工作为 lead 串行采集
60 份同候选用例并回填本报告，再由 lead 更新阶段跟踪与证据索引。组织级独立复核仍是签署前置条件。

## 后继关系

承接[阶段 7 缺口审查](2026-12-26-stage7-gap-review.md) R7、
[7-B 曲线复核](2026-12-26-stage7-7b-smp-curve-review.md)与
[变体工具清单](2026-12-26-stage7-7b-smp-variants.md)；lead 完成串行采样后在本文填入真实样本、
中位数、范围、异常轮、B/C/D 同 vCPU 对照与 D 分轮分解，并保留任何失败/未运行归档；本报告
不构成阶段 7 或 7-0/7-B 的签署证据。
