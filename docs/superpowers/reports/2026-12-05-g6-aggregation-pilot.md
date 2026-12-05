---
id: report-stage7-g6-aggregation-pilot
kind: report
authority: scoped-implementation-and-validation
status: measured-with-limits
lifecycle: historical
updated: 2026-12-05
---

# G6 基准归档聚合工具与 N1 本机试点

## 结论与范围

`scripts/bench_stats.py` 已能从已由 xtask 校验的 S7 串口日志独立重算五类基准的
nearest-rank p50/p99，并跨运行聚合；`--limits` 按各运行的最大 p50/p99 比较版本化
阈值，超限退出 1、输入错误退出 2。9 项 host 测试通过。

用真实 `virtio` 之外的 N1 原生 syscall 基准做本机试点：5 次独立 `test-gate`、每次两轮，
10/10 轮通过。本报告只证明工具端到端可用并留下本机受限观察，**不是**干净 runner 基线，
不冻结任何数值门槛，不勾选 7-0，也不是第三方审查或组织签署。

只测 N1；I1/G5/C1/L1 与 2/4 vCPU 未运行。2/4 vCPU 还依赖 7-B 提供非探针 SMP 配置。

## 基线与输入

- 源码：`3bb2464`；工具提交 `4c13496`、`161bc01`。
- 宿主：AMD Ryzen 5 3500U，8 逻辑核；非锁定 runner，未隔离后台负载。
- QEMU 8.2.2，`pc-i440fx-8.2`、`tcg,thread=single`、`qemu64`、1 vCPU、128M、BIOS、dev 构建。
- 工具链：`nightly-2026-07-30`；musl sysroot 由 `libos/linux/musl/build.sh` 构建。
- 探针：`PRIMA_GATE_CASE=N1`，未绑定 Gate，Task 2 执行 128 次 `SYS_TASK_ID` int80。
- 原始日志：`/tmp/g6-n1-local/`，不入库。

首轮尝试因宿主 PATH 缺 `llvm-ar` 在 musl sysroot 构建阶段失败；补入 Rust 工具链的
`lib/rustlib/x86_64-unknown-linux-gnu/bin` 后重跑。这是环境准备失败，未改代码。

## 命令与结果

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `PRIMA_GATE_CASE=N1 cargo run -p xtask --features gate-probe -- test-gate` ×5 | 是 | 10/10 轮 PASS，每轮 128 样本；10 次校准 Hz 在 2.068–2.119 GHz | QEMU，本机受限 |
| `python3 scripts/bench_stats.py /tmp/g6-n1-local/run*-r*.log` | 是 | 10 个运行成功解析并聚合 | host 工具 |
| `python3 scripts/test_bench_stats.py` | 是 | `Ran 9 tests ... OK` | host 测试 |
| `python3 scripts/docs.py build/check` | 是 | PASS | 文档 |

聚合（原始 cycles）：

```text
runs=10
user_total p50: median=63829.5 min=61551 max=75243
user_total p99: median=193399.5 min=152712 max=274701
```

按每轮自身 Hz 换算的 ns：

```text
p50 ns: 29344 29379 30115 30120 30401 30441 33156 33357 35394 36055
        median=30421
p99 ns: 72893 78604 80090 87712 90185 93768 104242 105134 130767 131591
        median=91976.5
```

p50 最大值约为中位数的 1.18 倍，p99 最大值约为中位数的 1.43 倍。这组离散度只能说明
本机噪声幅度，不能作为冻结门槛；门槛下限必须高于干净 runner 的实测跨运行离散度。

## 失败、反例与限制

- 非干净 runner，未固定 CPU 频率或隔离宿主负载；结果只作文档内受限观察。
- 只运行 N1；G5 的分段字段、C1 的帧身份、I1 的双端元数据与 L1 的 Linux 参考尚未用真实
  归档验证。
- 未测 2/4 vCPU：默认镜像停放 AP，基准不得使用 `sched-percpu-probe` 等探针镜像冒充生产路径。
- 未冻结阈值：`--limits` 只用合成夹具验证过通过与超限路径。
- 校准 Hz 每轮不同；工具保留原始 cycles 与每轮 hz，不把不同 Hz 的样本混算成 ns 总体。

## 阶段/profile 影响

不改 OS 机制、ABI、profile、九轨退出条件或兼容台账；7-0 仍未勾选。
本报告仅补强 G6 工具链与受限本机观察。

## 后继关系

- [G6 门槛冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)：证据资格、聚合、
  门禁形态与暂定默认口径。
- [阶段 7 执行计划](../plans/2026-11-06-stage7-execution.md) S7-0.3。
- 后续：在干净 runner 采集五类基准 1 vCPU 基线；2/4 vCPU 先等 7-B 非探针 SMP 配置。
