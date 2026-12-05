---
id: report-stage7-g6-baseline-resume-smoke
kind: report
authority: scoped-implementation-and-validation
status: measured-with-limits
lifecycle: historical
updated: 2026-12-05
---

# G6 按类/resume/lock 等待增强与真实冒烟（源变化不合格）

## 结论与范围

`scripts/bench_baseline.py` 增加按类独立 manifest、断点 resume、显式锁等待与中断可续采；
host 夹具在隔离副本中 26 项通过。按 lead 协调做了真实冒烟尝试：显式重建 artifact 后，
N1 实际执行了两轮 QEMU（原始 cycles/Hz 已归档），但采集期间其他切片的源码仍在变化，
manifest 按规则判 `failed`（`source changed during collection`），因此**该轮仅是诊断数据，
不是基线、不进入聚合**。后续 I1/G5/C1/L1 按 lead 指示停止重试，等待最终冻结树窗口。

本报告不冻结门槛、不勾选 7-0、不声称干净 runner；2/4 vCPU 仍等待 7-B 非探针配置。

## 基线与输入

- 版本：`8168ce4`；共享树 `dirty=true`，采集期间持续被其他切片修改；本报告不声称
  共享树通过。
- host 夹具在隔离副本 `/tmp/g6-baseline`（`git archive 8168ce4` + 仅叠加 owned 文件）：

| 叠加文件 | SHA-256 |
|---|---|
| `scripts/bench_stats.py` | `f7d46669f12dc523f543a84d1103ce849d275d147f70a01e22f8790d91ea7a8c` |
| `scripts/test_bench_stats.py` | `f3e8df2bc0edbc6bcd8f64d56ae4d6307ea6d72e2034f7aee26be0f467cbc058` |
| `scripts/ci.py` | `8de2f76ef39f9448fed18f8fa9c7ef34e9a7c9ec83a6639cbe1a566f4700ab44` |
| `scripts/bench_baseline.py` | `8f10b8e0a4cdd26e078c31cc38b8bf21c8ace6d93dc7f575d21bd37a9b877b4e` |

- 冒烟输入：`scripts/ci-inputs.lock.json`（sha256 `01b8d59b…1284`）；L1 准备使用
  `/usr/bin/busybox`，elf sha256 `dbac288c…d6ac14` 与锁定值一致（L1 本轮未运行）。
- artifact 重建（针对缓存复用）：显式构建 `prima-user`/`prima-linux`
  （`x86_64-unknown-none`），清 `target/x86_64-unknown-none/debug/deps/artifact/
  prima-{user,linux}-*`，再构建 `xtask`；最后成功一次耗时 23.08s（`CARGO_INCREMENTAL=0`）。
  宿主 PATH 需补 Rust sysroot 的 `lib/rustlib/x86_64-unknown-linux-gnu/bin` 以提供
  `llvm-ar`，否则 musl sysroot 构建失败。

## 实现或审查内容

- `--class CLASS`：单类采集，默认输出 `target/g6-baseline/<label>/<class>/`，每类独立
  manifest/summary；plan 输出 `outdir/selection/resume/wait_lock`。
- `--resume`：校验 schema/kind、cases、runs、vCPU 与 `revision+files_sha256`；源变化即
  拒绝（实测在 `smoke-2026-12-05b` 上返回 2）。已完成 `(run,class)` 跳过；失败 attempt
  保留，重试写入 `run-NN/CLASS-retryK/`，不覆盖旧证据。
- `--wait-lock SECONDS`：每命令前轮询共享锁；记录 `waited_seconds`、budget、preflight
  与 `lock_after`。包装不持有/删除/释放锁，xtask 仍按命令获取与释放。
- `--allow-source-change`：默认关闭；开启时记录 `source_after` 与 `source_stable=false`、
  `baseline_eligible=false`，把结果标为 smoke-only。仅夹具验证，本轮真实冒烟未使用。
- 中断：命令组被杀后 finalize manifest 为 `interrupted` 并可 resume；锁忙/不可读失败关闭。
- 每轮保留原始串口、cycles 与 Hz；ns 仅为按该轮 Hz 的派生视图。

## 命令与结果

host 命令均在隔离副本执行；QEMU 冒烟在共享树执行。

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 scripts/test_bench_stats.py` | 是 | `Ran 26 tests ... OK`（新增 class plan、resume、锁超时/释放、源漂移旗标） | host 夹具 |
| `python3 scripts/test_ci.py` | 是 | `Ran 14 tests ... OK` | host CI runner |
| `python3 -m py_compile` 四脚本 | 是 | 退出 0 | host 语法 |
| `--class N1 --plan` | 是 | cases `[N1]`、selection `class`、outdir 以 `/N1` 结尾 | host 计划 |
| artifact 重建四步 | 是 | 成功；23.08s；artifact 副本重建 | 宿主构建 |
| `--class N1 --runs 1 --label smoke-2026-12-05` | 是 | exit 101：`service.rs:2097` 在途类型错误，无 QEMU | 构建失败 |
| `--class N1 --runs 1 --label smoke-2026-12-05b` | 是 | exit 1：缺 `llvm-ar`；补 PATH 后 `--resume` 因源变化被拒（exit 2） | 构建失败 |
| `--class N1 --runs 1 --label smoke-2026-12-05c` | 是 | exit 101：artifact 链接 `undefined hidden symbol`；清理 + 非增量重建后消失 | 构建失败 |
| `--class N1 --runs 1 --label smoke-2026-12-05d` | 是 | QEMU 两轮完成；manifest `failed`：source changed during collection | QEMU，诊断，不合格 |

N1 在 `smoke-2026-12-05d` 的两轮原始结果（cycles；ns 按该轮 Hz 派生；manifest `failed`，
仅供诊断，不进入任何聚合或门槛）：

| 轮 | Hz | p50 cycles | p99 cycles | p50 ns | p99 ns |
|---|---|---|---|---|---|
| 1 | 2,080,793,409 | 174,447 | 539,658 | 83,836 | 259,352 |
| 2 | 2,087,495,608 | 172,032 | 424,116 | 82,410 | 203,169 |

四份失败 manifest 均保留在 `target/g6-baseline/smoke-2026-12-05{,b,c,d}/N1/`（ignored），
未删除、未回填。lead 指示停止继续开新 label；五类冒烟等待最终冻结树窗口。

## 失败、反例与限制

- 真实 QEMU 只完成 N1 两轮，且因采集期间源码变化不合格；I1/G5/C1/L1 未运行。
- 三次构建失败分别来自他人在途编译错误、缺 `llvm-ar`、artifact 链接状态；都不是基准
  方法结论。清理 artifact 与 `CARGO_INCREMENTAL=0` 后构建恢复，但未再执行新冒烟。
- `--resume` 源变化拒绝是预期失败关闭；没有在稳定树上验证真实续采。
- 非干净 runner、工作树 dirty、未隔离宿主负载；不得据此冻结门槛或宣称 7-0。
- 2/4 vCPU 未运行，依赖 7-B 非探针 SMP 配置。

## 阶段/profile 影响

不改 OS 机制、ABI、探针、profile、九轨退出或兼容台账；7-0 未勾选。

## 后继关系

- [G6 基线采集包装与 Hz 绑定聚合](2026-12-05-g6-baseline-harness.md)：波次 1 包装与隔离夹具。
- [G6 门槛冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)：证据资格、聚合、门禁。
- 待 lead 冻结所有 bot 后的窗口：用新 label 串行 N1/I1/G5/C1/L1 各 1 次独立启动
  （L1 用 `/usr/bin/busybox`），再决定是否进入 5 次独立运行基线；本报告不预判结果。
