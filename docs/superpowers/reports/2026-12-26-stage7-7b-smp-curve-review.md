---
id: report-stage7-7b-smp-curve-review-20261226
kind: report
authority: scoped-tooling-and-measurement-preparation
status: measured-with-limits
lifecycle: historical
updated: 2026-12-26
---

# 7-B SMP 曲线隔离复测清单、耗时归因诊断与 G6 资格工具复核

## 结论与范围

本片按[阶段 7 缺口审查](2026-12-26-stage7-gap-review.md)的 7-B 问句与
[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)交付三件事：
（1）在 owned 的 G6 聚合/资格工具中补齐反例拒绝，并用宿主测试覆盖删一轮、混入另一镜像样本、
错标 `label` 与旧归档拒绝；（2）为 1/2/4 vCPU 曲线增加固定输入的测量清单与 `bench_stats.py`
分析入口，记录 commit、feature、host、QEMU 参数、轮次、原始样本、中位数与比值；
（3）在 `smp_runtime.rs` 增加 feature-gated 的耗时分解诊断（`smp-curve-diag`），并给出
需要 lead 合入的非 owned 接线与钩子。

**结论边界**：本次没有运行任何 QEMU 采样，也没有修改默认镜像、`smp-stress` 镜像或冻结
串口事件。旧报告的四核相对单核 +36.1% 在本轮**既未复现也未否定**；共享锁等待、跨核唤醒、
TLB 失效确认等待、页表帧回收的占比仍待诊断镜像实测。7-B 不勾选，未冻结任何性能门槛，
组织级独立复核未做。

## 基线与输入

- 开工基线 `6a35b06`（工作树干净）；准备期间 lead 提交 `65b7811`，本片 owned 文件与其
  无冲突；共享工作树的其它成员改动未纳入本片。
- 旧曲线引用（历史，不代表本轮复测）：1/2/4 vCPU 中位数分别为
  `6,353,573,541`、`5,935,543,446`、`8,647,758,168` TSC 周期，四核较单核 +36.1%，
  见[7-B 运行报告](2026-12-20-stage7-7b-smp-runtime.md#补齐空闲回收后的验证)。
- 准备时本机环境：8 个逻辑 CPU（AMD Ryzen 5 3500U）、QEMU 8.2.2、Python 3.12.3、
  `/proc/loadavg` 实测 `13.22 12.14 9.16`（其它成员编译/测试并行），因此 QEMU 采样必须
  在隔离宿主负载下由 lead 串行执行。
- 隔离校验副本：`git archive 6a35b06` 解包到 `/tmp/smp-perf-check`，仅叠加本片 owned 文件；
  为编译验证临时加入本片提议的 feature 钩子（未写回仓库）。overlay 与当前工作树一致：
  `scripts/bench_baseline.py` `173b05e9eb9d8be9a655e3972c2eaf0d27e9ca11614a998d50029d249d5318fb`、
  `scripts/bench_stats.py` `c1092ed96d1efe0ffdfa4beaa0d4241c8154a8f6876094d25655a6923fafd170`、
  `scripts/test_bench_stats.py` `94879bda6ee7641d61009eff724acf50c185bec577246cc187aa46cf14815687`、
  `arch/x86_64/kernel/src/smp_runtime.rs` `de1ce1549980800d6d5949be66bf877e1ddf6dcd4edc39dff9b6dbe22ff84c37`。

## 实现或审查内容

### G6 聚合/资格工具复核与收紧（owned）

| 反例 | 复核前行为 | 现在行为与测试 |
|---|---|---|
| 删一轮 | 归档文件缺失在 `summarize` 报 `OSError` 失败；但 manifest 中 passed 记录只剩一轮或重复轮号时，`resume` 抛未捕获 `FormatError`，以 traceback 退出 | `passed_records` 要求恰为轮次 1、2 并抛 `InputError`（干净退出 2）；归档文件缺失仍使 `resume` 状态 `failed` 且摘要清空；测试 `test_deleted_or_duplicated_round_is_rejected_on_resume` |
| 混入另一镜像样本 | 日志分类只看头前缀；五类头的 identity 字段（`number=7`、`boundary`、`verified`、`direct=128` 等）与重复头未复核；`summarize` 未核对归档日志 kind 与类一致 | `bench_stats` 按方法规格严格匹配头身份并拒绝重复头；`bench_stats.py` 拒绝混类聚合；`run_case` 拒绝 `kind` 与 case 不符；`summarize` 拒绝归档 kind 与类不符；测试 `test_rejects_wrong_image_or_relabelled_headers`、`test_cli_rejects_mixing_samples_from_another_image`、`test_collect_rejects_round_log_from_another_image`、`test_summarize_rejects_archived_log_from_another_benchmark` |
| 错标 label | `--resume --out DIR --label OTHER` 不比较 manifest 的 `label`；日志头字段错标被接受 | `check_resume` 比较显式 `--label` 与既有 manifest `label`，不一致拒绝；头错标归入上一行；测试 `test_resume_rejects_relabeled_manifest`、`test_rejects_wrong_image_or_relabelled_headers` |
| 旧归档必须拒绝 | 仅测试缺失日志与归档哈希不符 | 新增“运行前已存在且执行期间未被刷新”的旧日志必须失败（`stale evidence refused`）；哈希不符仍拒绝；测试 `test_pre_existing_round_logs_are_refused_as_stale`、`test_smoke_is_ineligible_and_resume_checks_environment_and_rounds` |

`baseline_eligible` 门控保持原样：要求 `status=passed`、`runs>=5`、checkout 干净、
运行期间源码稳定、未用 `--allow-source-change`、有 `runner_image`/`cpu_model` 且
`rustc`/`cargo`/`qemu-system-x86_64` 探测成功。新增测试确认 5 轮但无版本探测时
仍为 `false`（`test_five_runs_without_versions_or_clean_runner_stay_ineligible`）。
不冻结门槛，不把 `baseline_eligible` 当组织级资格。

### SMP 曲线分析入口（`bench_stats.py --smp-curve DIR`）

- 扫描 `SMPSCURVE-*.log`，要求每个日志恰有一条 `SMPS|workers=4;rounds=4;ok=1;cycles>0`
  与一条 `SMP|runtime=` 见证；校验 `cpus∈{1,2,4}`、`online==(1<<cpus)-1`、`owners=1`、
  `shootdowns==confirmed`、`forks>=16`、`execs>=16`、多核 `wakes>0`，文件名
  `SMPSCURVE-<smp>-<run>.log` 的 vCPU 数与来宾 `cpus` 一致，拒绝重复 `SMPD|`。
- 输出每配置的原始 `cycles` 列表、`min`/`max`/`median`、`max_over_min`，以及相对 1 vCPU
  中位数的 `median_over_1vcpu` 与 `median_delta_percent`；同时保留每轮 `runtime` 见证字段
  与可选 `SMPD|` 诊断字段，便于按轮核对而非并合原始样本。
- 测试：`test_smp_curve_parses_witness_and_summarizes_ratio`、
  `test_smp_curve_rejects_bad_or_mislabeled_witnesses`。

### 耗时归因诊断（`smp_runtime.rs` 新增 `smp-curve-diag` 特性）

- 新增 `#[cfg(feature = "smp-curve-diag")] pub(crate) mod curve_diag`，仅依赖既有
  `smp-stress`；默认镜像与既有 `smp-stress`/`smp-diagnostics` 构建不编译该模块，
  冻结串口事件不变。
- `release_aps()` 在该特性下把锁自旋钩子替换为 `curve_diag::spin_hook`，仍调用
  `tlb::service_pending()`；记录每 CPU 争用自旋次数、相邻自旋间隔（等待下界）、
  钩子内服务 TLB 的时间。
- 提供 `note_tlb_wait`（`publish_wait` 确认等待）、`note_tlb_serial`（TLB 串行权等待）、
  `note_activation_wait`（换根等待在途卸载）、`note_reclaim`（退休根表帧释放）、
  `note_wake`/`note_resume`（跨核唤醒到目标 CPU 进入 `resume` 的延迟）、`render`/`emit`
  （收尾输出一行 `SMPD|...`，仅裸机 `target_os="none"` 且非 `test` 时写 COM1）。
- **待 lead 合入的非 owned 内容**（已用 SendMessage 发送精确 diff，暂存
  `/tmp/smp-perf-hooks.diff`；隔离副本已编译验证）：
  1. `arch/x86_64/kernel/Cargo.toml` 加 `smp-curve-diag = ["smp-stress"]`；
     `arch/x86_64/entry/Cargo.toml` 加
     `smp-curve-diag = ["smp-stress", "prima-x86_64-kernel/smp-curve-diag"]`；
     `xtask/Cargo.toml` 加 `smp-curve-diag = ["smp-stress", "kernel/smp-curve-diag"]`。
  2. `tlb.rs`：在 `activate_current` 等待循环、`drain_retired_slot` 的 `release(frame)`、
     `publish_wait` 确认循环、`acquire_serial` 自旋外包 `#[cfg(feature = "smp-curve-diag")]`
     的 TSC 采样并调用对应 `note_*`。
  3. `sched.rs`：`resume()` 开头调用 `curve_diag::note_resume(cpu)`。
  4. `syscall.rs`：跨核直投唤醒处按 `sched::owner(receiver)` 且非本 CPU 调用
     `curve_diag::note_wake(target)`。
- **局限（照实登记）**：`lock_wait_tsc` 只计入自旋钩子触发后的相邻等待间隔，不含未争用锁
  的持有时间与未走 ostd 自旋钩子的锁；`wake_latency` 只覆盖 `SYS_SEND` 直投跨核唤醒，
  同一目标多次未恢复唤醒只保留最近一次（`wake_matched <= wake_issued`）；`reclaim_tsc`
  只覆盖 `release(frame)` 本身；诊断插桩有可观测开销，**诊断样本不计入正式曲线，也不扣除
  开销**。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_bench_stats.py'` | 本次 | 退出 0；`Ran 37 tests … OK`（新增 9 项） | host |
| `python3 -B scripts/bench_baseline.py --class N1 --plan --label fixture` | 本次 | 退出 0；命令计划含 `gate-probe`/`test-gate`、`nightly-2026-09-17` | host |
| `rustfmt --edition 2024 --check arch/x86_64/kernel/src/smp_runtime.rs` | 本次 | 退出 0 | 格式检查 |
| 隔离副本 `cargo check --locked --offline --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-curve-diag --lib` | 本次（`/tmp/smp-perf-check`） | 退出 0 | host 编译 |
| 隔离副本 `cargo check --locked --offline --manifest-path arch/x86_64/Cargo.toml --target x86_64-unknown-none -p prima-x86_64-kernel --features smp-curve-diag --lib` | 本次 | 退出 0；包含 `write_serial` 裸机分支 | 裸机编译（非 QEMU） |
| 隔离副本 `cargo test --locked --offline --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-curve-diag --lib curve_diag` | 本次 | 退出 0；1 passed（`curve_diag_line_renders_every_counter_in_order`） | host |
| QEMU 曲线采样（`bench-smp-runtime` / 诊断变体） | **未运行**（由 lead 串行执行） | — | — |

## 测量清单（QEMU 采样由 lead 串行执行）

固定参数：commit 以实跑时 `git rev-parse HEAD` 为准并记录；feature `smp-stress`（干净曲线）
或 `smp-curve-diag`（归因诊断，需先合入上一节的非 owned 内容）；每配置 5 轮，按顺序
1、2、4 vCPU 重复，两次独立命令（`inv1`/`inv2`）分别归档；单轮 QEMU 超时 180 秒
（`SMP_STRESS_TIMEOUT`）。QEMU 参数固定为：

```
-machine pc-i440fx-8.2 -accel tcg,thread=multi -cpu qemu64 -smp <N> -m 128M \
-display none -monitor none -serial stdio -no-reboot -nic none \
-device isa-debug-exit,iobase=0xf4,iosize=0x04 \
-drive format=raw,file=target/prima-os/prima-os-bios.img -boot order=c,strict=on
```

镜像为 `target/prima-os/prima-os-bios.img`（每轮前由 xtask 重建并覆盖；归档其
`prima-os-ramdisk.img`/`prima-kernel-boot.elf` 的 sha256）。采样前须确认无其它
cargo/xtask/QEMU 进程、记录 `git status --short` 与 `/proc/loadavg`；任何非零退出或
180 秒超时保留原日志与失败状态，不静默重跑覆盖。参考命令：

```sh
cd /home/alma/projects/PrimaOS
label=$(date -u +%Y%m%dT%H%M%SZ); run=/tmp/smp-curve-$label; mkdir -p "$run"
{ date -u +%FT%TZ; git rev-parse HEAD; git status --short; cat /proc/loadavg;
  lscpu -e=CPU,CORE,SOCKET,ONLINE; qemu-system-x86_64 --version; } > "$run/env.txt"
# 串行等待：确认 pgrep -a 'qemu-system|cargo' 无其它任务且 loadavg 降至空载后再执行
PATH=/usr/lib/llvm-18/bin:$PATH \
  cargo run -q -p xtask --features smp-stress -- bench-smp-runtime \
  2>&1 | tee "$run/inv1.log"
sha256sum target/prima-os/prima-os-bios.img target/prima-os/prima-os-ramdisk.img \
  target/prima-os/prima-kernel-boot.elf > "$run/images-inv1.sha256"
mkdir "$run/inv1" && cp target/prima-os/SMPSCURVE-*.log "$run/inv1/"
python3 scripts/bench_stats.py --smp-curve "$run/inv1" --json "$run/inv1.json"
# 第二次独立调用：重复到 $run/inv2 与 $run/inv2.json
```

归因诊断命令相同，仅把 feature 换成 `--features smp-curve-diag`，归档到
`inv1-diag`；`bench_stats.py --smp-curve` 会自动附带每轮 `SMPD|` 字段。必须与干净曲线
分开统计。每次只改一个因素，保留全部原始失败/未复现样本：

| 变体 | 单次改变的因素 | 观察用途 |
|---|---|---|
| A 干净曲线（隔离负载、未绑定 CPU） | 基线 `smp-stress` | 判断 4 vCPU +36.1% 是否稳定复现 |
| B 干净曲线 + `taskset -c <每物理核一个逻辑 CPU>` | 仅宿主调度/SMT 放置（QEMU 参数与镜像不变） | 宿主调度与 SMT 争用贡献 |
| C 干净曲线 + 其余核固定外部 CPU 负载 | 仅宿主噪声（记录负载与 cgroup/亲和性） | 宿主噪声敏感性；不与 A/B 合并 |
| D `smp-curve-diag`（A 同条件） | 仅诊断插桩 | 锁等待、TLB 确认/串行/换根等待、回收、唤醒延迟分解 |

分解口径：共享锁等待=`lock_spins`/`lock_wait_tsc`/`tlb_service_tsc`；跨核唤醒=
`wake_issued`/`wake_matched`/`wake_latency_tsc`/`wake_latency_max`；TLB 失效确认等待=
`tlb_wait_tsc`/`tlb_wait_max`/`tlb_serial_tsc`/`activation_wait_tsc`/`activation_wait_max`
及 `runtime` 的 `activations`/`retired`；页表帧回收=`reclaim_tsc`/`reclaimed`；
宿主噪声由 B/C 与 A 的差值及宿主日志判定。只有 D 的各项与 A 的总时长同量级时才可称
主要来源，否则照实报告未归因部分。

## lead 串行 A 变体复测（2026-12-26，单次调用 5 轮）

在隔离 worktree（`/tmp/lead-capq`，`HEAD=0534b93`，独立 target，PATH 含 LLVM 18）
执行一次 `cargo run -q -p xtask --features smp-stress -- bench-smp-runtime`（15 次
QEMU，1/2/4 vCPU × 5 轮；退出 0，全部 `PASS SMP-CURVE`）。宿主非专用干净 runner：
同时存在 Windows KVM 宿主与其它代理活动（采样前 `/proc/loadavg` 5.22 8.38 11.07），
未做 taskset/cgroup 隔离，也未做第二次独立调用；因此不是 G6 冻结基线：

| vCPU | 5 轮 cycles（原始样本，升序） | 中位数 | 相对 1 vCPU 中位数 | max/min |
|---|---|---|---|---|
| 1 | 5,228,863,038 / 5,507,153,736 / 5,586,925,890 / 5,673,109,113 / 6,326,633,733 | 5,586,925,890 | 1.000x | 1.210 |
| 2 | 5,369,716,191 / 5,783,425,990 / 5,983,427,772 / 6,931,131,564 / 7,788,186,819 | 5,983,427,772 | 1.071x（+7.10%） | 1.450 |
| 4 | 5,517,920,583 / 6,415,432,044 / 7,037,202,081 / 7,929,293,715 / 8,361,397,842 | 7,037,202,081 | 1.260x（+25.96%） | 1.515 |

观察与限制：

- 4 核中位数仍高于 1 核（+25.96%），但旧报告的 +36.1% 未被稳定复现；单次调用内
  max/min 达 1.21–1.52，宿主噪声明显，不能据此归因于内核锁或冻结门槛。
- 只采集 A 变体；B（taskset/SMT）、C（固定外部负载）、D（`smp-curve-diag` 分解）
  均未运行，锁等待/唤醒/TLB 确认/帧回收的占比仍未取得。原始日志留在
  `/tmp/lead-capq/target/prima-os/SMPSCURVE-*.log` 与 `/tmp/lead-smp-curve.log`
  （不入库）；`bench_stats.py --smp-curve` 输出保留 `/tmp/lead-smp-curve.json`。

## 失败、反例与限制

- **未复现项**：本片工具准备阶段未运行 QEMU；lead 后续仅完成 A 变体单次调用（见上节），
  B/C/D 变体与各耗时因素占比仍未取得；不得把旧中位数或旧单轮样本当作本轮复测通过。
- **工具边界**：`bench_stats.py` 严格头身份按现行五份方法规格字段校验；若未来规格
  变更字段，须同步更新 `HEADER_PATTERNS` 并保留旧样本的旧模式解析。G6 仍无干净
  runner 的五次采集，`baseline_eligible` 只是自动筛查，不冻结门槛。
- **诊断边界**：见上一节的计数器局限；诊断写串口与采样有开销，只用于相对分解，
  不用于性能门槛或与干净曲线混合统计；`SMPD|` 只在 `smp-curve-diag` 镜像出现。
- **证据边界**：本片 QEMU 采样、完整 workspace、`cargo xtask lint`、`docs.py build/check`
  与提交由 lead 串行执行；本报告不声称执行过上述命令。7-B 保持 `[ ]`；组织级独立
  复核未做；未修改任何阶段退出条件、门槛、白名单或默认/profile 配置。

## 后继关系

承接[阶段 7 缺口审查](2026-12-26-stage7-gap-review.md)性能与 7-B 问句、
[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)及
[7-B 运行报告](2026-12-20-stage7-7b-smp-runtime.md)。lead 完成 A–D 采样后，把原始样本、
中位数、比值与 `SMPD|` 分解写回新报告并更新阶段证据索引；`ci-gates` 接收本片工具改动
与“不冻结门槛”的边界。本报告不构成阶段 7 或 7-0/7-B 的签署证据。
