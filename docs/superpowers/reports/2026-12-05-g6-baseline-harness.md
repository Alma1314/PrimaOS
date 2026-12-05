---
id: report-stage7-g6-baseline-harness
kind: report
authority: scoped-implementation-and-validation
status: locally-validated
lifecycle: historical
updated: 2026-12-05
---

# G6 1 vCPU 基线采集包装与 Hz 绑定聚合夹具

## 结论与范围

新增 `scripts/bench_baseline.py`：按冻结顺序 N1、I1、G5、C1、L1 串行调用既有 xtask
命令，逐轮归档原始串口、保留 cycles 与每轮 Hz，并以每轮自身 Hz 换算 ns 后跨轮聚合；
manifest 绑定 commit、命令、输入哈希与归档哈希，且不声称干净 runner 资格。
`scripts/bench_stats.py` 增加 `--ns` 派生视图、最差运行比值等字段；
`scripts/ci.py` 集中命名工件锁路径与忙标记。

本报告只验证 host 工具与合成夹具：**未运行任何 QEMU 命令，未采集干净 runner 基线，
未冻结数值门槛，未勾选 7-0**。2/4 vCPU 基线仍等待 7-B 提供非探针 SMP 配置。
真实五类基线采集、完整 workspace、lint 与提交由 lead 串行执行。

## 基线与输入

- 仓库版本：`8168ce4`。共享工作树当时被其他切片的在途改动暂时编译失败，本报告
  **不声称共享树通过**；host 验证改在隔离副本 `/tmp/g6-baseline`
  （`git archive 8168ce4 | tar -x`）中进行，只叠加下列本片 owned 文件：

| 叠加文件 | SHA-256 |
|---|---|
| `scripts/bench_stats.py` | `f7d46669f12dc523f543a84d1103ce849d275d147f70a01e22f8790d91ea7a8c` |
| `scripts/test_bench_stats.py` | `ae1664396da0f9ce6bae361805b21726389cfa512430cf166134c0d472a06e76` |
| `scripts/ci.py` | `8de2f76ef39f9448fed18f8fa9c7ef34e9a7c9ec83a6639cbe1a566f4700ab44` |
| `scripts/bench_baseline.py` | `2bb872ad7ab1c461e04d967bc8040cafc7679138c9a1e3b13cf88cc767906e7e` |

- 本片改动自身未提交（另有本报告与 spec 的两行说明）；工作树同时包含其他团队切片的
  未提交 Rust 改动，本报告不对其作任何结论。上表是波次 1 的验证状态；波次 2 更新后的
  overlay 哈希见[后继报告](2026-12-05-g6-baseline-resume-smoke.md)。
- 工具链：`nightly-2026-07-30`（由 `rust-toolchain.toml` 读取，未在本片运行 cargo）。
- 宿主 Python：3.12.3；仅 host 测试与夹具，无 QEMU/guest 证据。
- 输入绑定来源：`scripts/ci-inputs.lock.json`（busybox ELF
  `dbac288c…d6ac14`）；包装在 L1 缺席、输入缺失或哈希不匹配时以退出 2 失败。
- 上位契约：[G6 门槛冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)、
  [执行计划 S7-0.3](../plans/2026-11-06-stage7-execution.md)。

## 实现或审查内容

- `scripts/bench_baseline.py`（新建）
  - 顺序计划：N1/I1/G5/C1 使用 `--features gate-probe -- test-gate` +
    `PRIMA_GATE_CASE`；L1 使用 `--features libos-bench -- test-libos-bench` +
    `PRIMA_LINUX_ELF`；均经 `rustup run <pinned> cargo run --locked`。
  - 每轮保留原始串口归档（`round-1.log`、`round-2.log`；L1 另存 reference）以及
    `hz`、`samples`、cycles 分位数；ns 由 `bench_stats.ns_metrics` 按该轮 Hz 派生。
  - 新鲜度：命令前记录日志大小/mtime；命令成功但日志缺失或未改写即失败，拒绝复用旧证据。
  - 锁：预检与命令输出都识别 `target/prima-os-artifacts.lock` 忙；显式登记为 `blocked`
    并停止，不删锁、不截断、不抢占、不静默重试；失败/超时保留已改写日志为诊断副本。
  - manifest：`schema=1, kind=g6-baseline`，含 source（revision/dirty/files_sha256）、
    config（1 vCPU、TCG 单线程、每命令两轮）、commands、inputs、lock、qualification
    （`checkout_clean`、`runner_clean_claimed=false`）、逐轮 cycles/ns、归档哈希与 summary。
  - 采集后从归档独立重算 cycles 与 ns 聚合；源在采集中变化或 `--require-clean` 下脏树均失败。
- `scripts/bench_stats.py`
  - `--ns`：`ns_metrics` 与 `aggregate_ns` 只在每轮自身 Hz 下换算 p50/p99，再跨轮取
    中位数/最小/最大/最差比；cycles 统计原样保留，不把换算值当作新样本，也不混合 Hz。
  - cycles 与 ns 聚合均增加 `*_max_over_median` 相对离散度；`--limits` 仍比较最差运行。
- `scripts/ci.py`：新增 `ARTIFACT_LOCK`、`ARTIFACT_BUSY` 与 `artifacts_busy()`，供包装复用。

## 命令与结果

以下命令均在隔离副本 `/tmp/g6-baseline`（基线 `8168ce4` + 上表叠加）执行。

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 scripts/test_bench_stats.py` | 是 | `Ran 20 tests ... OK`（新增 ns/最差运行/包装夹具共 8 项） | host 单元/集成夹具 |
| `python3 scripts/test_ci.py` | 是 | `Ran 14 tests ... OK` | host CI runner 测试 |
| `python3 -m py_compile` 四个脚本 | 是 | 退出 0 | host 语法检查 |
| `python3 scripts/bench_baseline.py --plan` | 是 | 输出五条命令，顺序 N1/I1/G5/C1/L1；L1 带 `libos-bench` 与 ELF 环境 | host 计划，不执行命令 |
| `python3 scripts/bench_stats.py A B --ns`（合成 N1，同 cycles、Hz 1000/2000） | 是 | 两轮 ns 分别 `73,000,000`/`36,500,000`；跨轮 ns 中位数 `54,750,000`；cycles p50 仍为 73 | host 合成夹具 |
| `python3 scripts/docs.py self-test` | 是 | `PASS docs self-test ...` | 文档工具 |

包装夹具覆盖：成功采集归档 4 轮并按各自 Hz 聚合；阈值最差运行（上限 200 对 p50
中位 173 / 最差 273 判失败，273 通过）；缺轮日志判失败；预检锁忙直接 `blocked` 且
锁文件字节不变；命令报 `workspace artifacts busy` 记 `blocked` 并停止；脏树
`--require-clean` 不启动。

## 失败、反例与限制

- 仅隔离副本上的 host 测试与合成夹具；**没有真实 QEMU 轮次、没有干净 runner 基线、
  没有跨宿主离散度**。共享工作树因其他切片在途改动未编译，本片未运行 workspace、lint 或
  任何 QEMU 命令。
- 包装默认每命令两轮、默认 5 次独立运行，但本片未实际执行；不得把 `--plan` 或 host 测试
  当作采集完成。
- 锁忙处理只验证了“拒绝并登记”，未验证在同一锁上排队；这是有意保持“不抢占”。
- 新鲜度检测面向合作写入者的大小/mtime 快照；命令内部未落盘或原子替换的中间文件不在保证内。
- 未运行完整 workspace、lint、`cargo xtask test` 或 2/4 vCPU；2/4 vCPU 依赖 7-B 非探针配置。
- 数值门槛仍未填写；门槛下限必须来自干净 runner 实测跨运行离散度。

## 阶段/profile 影响

不改 OS 机制、ABI、探针、profile、九轨退出条件或兼容台账；不勾选 7-0。
G6 冻结协议已补一行采集包装说明，状态仍为 design-proposal、数值待定。

## 后继关系

- [G6 按类/resume/lock 等待增强与真实冒烟受阻记录](2026-12-05-g6-baseline-resume-smoke.md)：
  每类 manifest、断点续采、显式锁等待与共享树编译受阻记录。
- [G6 基准归档聚合工具与五类本机试点](2026-12-05-g6-aggregation-pilot.md)：工具试点与本机受限观察。
- [G6 门槛冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)：证据资格、聚合、门禁形态。
- 后续：lead 在干净 runner 串行运行本包装五类 1 vCPU 基线；2/4 vCPU 先由 7-B 提供非探针
  SMP 运行配置，再做方法修订与采集。
