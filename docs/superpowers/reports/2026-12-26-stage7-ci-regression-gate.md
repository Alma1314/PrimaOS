---
id: report-stage7-ci-regression-gate
kind: report
authority: scoped-implementation-and-validation
status: measured-with-limits
lifecycle: historical
updated: 2026-12-26
---

# 7-0 CI 回归门：监督者恢复矩阵与失败阻断补强

## 结论与范围

在 [CI 分组与验收身份契约](../specs/2026-11-06-stage7-ci-evidence.md) 与
[源码验收证据包契约](../specs/2026-11-08-stage7-evidence-package.md) 的既有十组划分内，
把已有监督者恢复专项回归接入 `domains` 组，并补齐制品/输入/归档/G6 baseline
门控的失败阻断反例测试：

- `domains` 在原有九条命令后追加七条现有 xtask 专项回归（监督者正常路径、死亡检测、
  监督者崩溃降级、重启注入与预算耗尽、Store 段根所有权、重启后再派生、段移交失败
  释放）。`domains` 组预算由 1800s 显式改为 3600s（见下文理由，其余九组预算不变）。
- `scripts/ci.py` 要求镜像组通过时必须记录至少一个本组新产生或改写的镜像/ELF 身份；
  未产生制品身份判失败，防止“通过但无法对应制品”的清单。
- `scripts/package_evidence.py` 对新包（schema v2）要求镜像类组各至少一条
  `target/prima-os/` 制品身份；v1 历史包复核规则不变。日志/轨迹对应、篡改拒绝与
  组集合规则沿用既有检查并新增反例测试。
- `test_ci.py` 以文本解析核对工作流：矩阵十组与契约十组一致、权限仅
  `contents: read`、Action 引用固定 commit、无 `continue-on-error`/shell 兜底、
  运行命令保留 `--prepare --require-clean`、G6 采集仅在 `linux` 组且由默认关闭的
  `baseline` 输入控制并保留 `--runs 5 --require-clean --out target/ci/g6`。并为上述
  每条门控加入被改坏时必报错的负例。

本次只跑脚本单测；QEMU、远端 CI 与真正候选全组验收未由本片执行（由 lead 串行负责）。
不勾选 7-0、不改变任何阶段退出条件，也未做组织级独立复核。

## 基线与输入

- 基线提交 `6a35b06`。开工时 `git status --short` 干净；收尾时共享工作树已混入
  其它成员未完成改动（`prima-runtime/src/device/quota.rs`、`prima-user/src/lib.rs`、
  `lean/Formal/SpaceQuota.lean`），本片未改动它们。
- 隔离宿主验收：`git archive 6a35b06` 解包到 `/tmp/ci-gates-6a35b06`，叠加本片
  owned 文件后运行 `python3 -B -m unittest discover -s scripts`（78 项）。
- overlay SHA-256（隔离副本与工作树一致）：

```
d63d5389a8b75e739dc301623aebf1a4546be2112a406867418855560f7e5f78  scripts/ci.py
7ff95bc68aa68d4bcf28470623eb12810b1667dcec8edf1c1c64ba5205c2ff73  scripts/package_evidence.py
4be0a01ca9f24ccf33a3ef2930c65aeee42dfe6a138685793aa7cff03affda7b  scripts/test_ci.py
5e1fcaf4be115fa4338ac6ac2dc6d29c4ec7f7e37f67c34d7c20e744b2669efe  scripts/test_package_evidence.py
```

- 既有监督者证据沿用各轨原报告与
  [7-G 退出就绪评估](2026-12-18-stage7-g-exit-readiness.md)；本片不重跑其 QEMU 断言。

## 实现内容

### `domains` 追加的监督者专项回归

| 命令（`cargo run --locked -p xtask --features F -- VERB`） | 语义 | 纳入判断 |
|---|---|---|
| `service-supervisor test-supervisor` | 正常路径不误报死亡（13 case×2 轮） | 纳入：死亡检测的对照组，防止误判死亡 |
| `service-supervisor test-supervisor-death` | 管理器自毁→监督者 cookie 判死并合成 `0xDEAD` FINISH | 纳入（缺口审查点名） |
| `service-supervisor test-supervisor-crash` | 监督者崩溃后矩阵继续、管理器显式 `0xDE6D` 降级 | 纳入：独立故障模式，同 feature 无额外构建组合 |
| `supervisor-restart test-supervisor-restart` | 单次重启与预算耗尽（epoch 2..6，第 6 次死亡停止） | 纳入（缺口审查点名） |
| `supervisor-store test-supervisor-store` | 监督者持有 Store 四段根，Store 重启经再派生 | 纳入：段所有权窗口 |
| `supervisor-store-restart test-supervisor-store-restart` | 管理器重启后保留并再派生 Store 四段根 | 纳入：段所有权与重启组合窗口 |
| `supervisor-store-restart test-supervisor-release` | 预算耗尽与段移交失败注入（handoff-fail）有界停止并释放段根 | 纳入（缺口审查点名段移交失败） |

七条均为 `env={}`；`--features` 选择器由新增测试核对存在于 `xtask/Cargo.toml`。
本片不新增 CI 分组：证据包契约要求恰好十组，新增分组会改动未 owned 的契约与
包 schema；将现有回归并入同为镜像组的 `domains` 保持十组与上传路径 `target/ci/`。

### 分组预算变化理由

`domains` 1800s → 3600s（`test_ci.py` 固定整张预算表，其余组不变）。新增四条
feature 构建组合（`service-supervisor`、`supervisor-restart`、`supervisor-store`、
`supervisor-store-restart`）与 16 次 QEMU 启动（六条各 2 轮，restart/release 各含
两镜像共 4 轮）。本片未运行 QEMU，无法给出实测耗时；翻倍留出裕量并仍低于工作流
90 分钟作业上限（准备+运行+上传）。未改动单命令/单轮 QEMU 30 秒门限、输入校验或
`max-parallel: 2`。

### 制品、输入、归档与 G6 门控核对

- `ci.run_group`：失败步骤不发布任何制品（既有）；新增镜像组（bios/linux/gate/
  gate-audit/domains/smoke）通过时必须至少有一条本组期间新增/改写的
  `target/prima-os/` 下 `*.img`/`*.elf`（含一层子目录）身份记录，否则失败。输入
  身份在首条非准备命令前核验、全部命令后再核验，源身份前后比对（既有）。
- `package_evidence.validate_run`：继续要求每步 `log_identity` 与命令日志一致
  （v2）、trace 身份一致、制品路径限定 `target/prima-os/` 且无重复；新增镜像类
  打包组（bios/linux/gate/gate-audit/domains，不含未打包的 smoke）至少一条制品
  身份，v1 历史包复核不施加该新规。`pack.IMAGE_GROUPS == ci.IMAGE_GROUPS & GROUPS`
  由测试绑定，`GROUPS == ci.GROUPS - {'smoke'}` 既有断言保留。
- 工作流 G6：`Collect G6 candidates` 条件为 `matrix.group == 'linux' &&
  inputs.baseline`，`baseline` 仅 `workflow_dispatch` 输入且默认 `false`，命令含
  `--runs 5 --require-clean --out target/ci/g6`，结果随 `target/ci/` 上传；常规
  push/PR 不触发采集。工作流本身未改动。

### 新增失败阻断反例测试

- `test_ci.py`：镜像组无制品身份失败、失败步骤写入新镜像仍不发布制品、输入身份
  在首命令前失败则不执行命令、命令全部退出 0 后输入复验失败仍判失败；对 `domains`
  16 步计划逐条注入失败，断言任一失败即整组失败且后续步骤不运行；工作流九类
  篡改（continue-on-error、G6 条件去掉 baseline、runs=1、去掉 require-clean、写权限、
  未固定 Action、缺组、baseline 默认 true、shell `|| true` 兜底）均被拒绝。
- `test_package_evidence.py`：v2 镜像组空制品清单拒绝（v1 legacy 仍可复核）、非
  `target/prima-os/` 路径/回退路径/重复制品/非法哈希拒绝、v2 缺 `log_identity`
  拒绝。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p test_ci.py`（隔离副本） | 本次实跑 | PASS，31 项 | 宿主脚本单测 |
| `python3 -B -m unittest discover -s scripts -p test_package_evidence.py`（隔离副本） | 本次实跑 | PASS，10 项 | 宿主脚本单测 |
| `python3 -B -m unittest discover -s scripts`（隔离副本） | 本次实跑 | PASS，78 项 | 宿主脚本单测 |
| `python3 -B scripts/ci.py domains --plan` | 本次实跑 | 退出 0；budget=3600；16 步，新增七步 `env={}` 且 `--locked` | 静态计划 |
| `git archive 6a35b06` + overlay SHA-256 | 本次实跑 | 见上 | 隔离基线 |
| 监督者死亡/重启/释放等 QEMU 断言 | 引用 [7-G 报告](2026-12-18-stage7-g-exit-readiness.md)及各 DG-5 报告 | 本轮未重跑 | QEMU（历史） |
| 远端十组工作流、G6 数值采集 | 本次未运行 | — | 未跑 |

## 失败、反例与限制

1. `domains` 新耗时未实测：3600s 预算为结构估算；若 lead 实跑超时，须按真实耗时
   记录失败与调整理由，不得静默放宽 QEMU 单轮门限。
2. 镜像组非空制品要求依赖 xtask 每次写镜像/ELF 到 `target/prima-os/`（含一层
   子目录）；若某镜像组改为复用未改写文件会判失败，需改构建或显式登记。
3. 工作流检查为文本解析（无 PyYAML 依赖），覆盖结构关键点而非完整 YAML 语义。
4. `smoke` 仍在 `ci.py` 但不在远端矩阵与证据包十组内，本片未改变这一划分。
5. G6 数值门槛、2/4 vCPU 基线与干净 runner 五次采集仍未冻结；常规 CI 通过不能
   代替基准冻结。
6. 契约修订未落入未 owned 的规格文件：需 lead 将下游条款写入
   `2026-11-06-stage7-ci-evidence.md`（`domains` 预算 3600s、镜像组须含制品身份、
   domains 追加七条监督者回归）与 `2026-11-08-stage7-evidence-package.md`（v2 镜像
   组至少一条制品身份，v1 不变）。

## 阶段/profile 影响

仅 CI 分组命令、预算、证据校验与宿主测试改动；不改 OS、ABI、profile、白名单或
退出条件。7-0 不勾选；子片 2（干净候选全组 CI/制品/归档/证据包验收）须待前七轨
完成与 lead 集成提交后、由 lead 串行执行 QEMU 与全量验证再登记。

## 后继接入：driver-death 回归与 formal 新 Checks

前七轨交接后（基于 `40279f9` 工作树）在本片 owned 文件补两处：

- `domains` 追加 `driver-death` feature 的 `test-driver-death`（q35+intel-iommu+blk0
  两轮 `DRVDEATH|` 见证），共 17 步，预算 3600s 不变；`test_ci.py` 逐条失败阻断与
  选择器存在性测试同步。
- `formal` 的 Checks 元组按 formal-mapping 交接补入 `CpuQuota`、`Incarnation`、
  `SpaceQuota`、`DmaQuiesce`（共 21 个），`test_ci.py` 改为精确有序断言。运行前需
  `cd lean && lake build` 生成新 olean；`Checks/Incarnation.lean` 只审计
  `Formal/Incarnation.lean` 14 条中的 12 条（缺口已由 formal-mapping 报告登记）。

本次实跑：`python3 -B -m unittest discover -s scripts -p test_ci.py` PASS 31 项；
`ci.py domains --plan` 17 步、`ci.py formal --plan` 列出 21 个 `Checks/*.lean`。
QEMU 与 Lean 构建未由本片运行。
