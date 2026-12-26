---
id: report-stage7-clean-candidate-gapfix-20261226
kind: report
authority: scoped-ci-tooling-and-command-matrix
status: host-tests-pass-limits
lifecycle: historical
updated: 2026-12-27
---

# R8 十组证据包、smoke、aarch64 预检与干净候选串行矩阵

## 结论与范围

本报告对应[九轨缺口审查](2026-12-26-stage7-gap-review.md) R8（P1）的工具与文档准备，
不执行完整 CI、QEMU、Lean 或远端 Actions，也不勾选阶段 7-0 或任何子轨。

审阅并补齐的内容：

- `scripts/ci.py`：`aarch64` 组缺少 `qemu-system-aarch64` 时在输入复验/`prepare` 阶段
  显式失败，不再依赖后续 xtask 报错；`aarch64` 的 `inputs` 记录 QEMU 路径与目标三元组。
  十组（host/lint/docs/bios/linux/gate/gate-audit/domains/formal/aarch64）与额外
  `smoke` 的定义、`IMAGE_GROUPS`、`BUDGETS`、`input_identity`、`prepare` 逐项复核。
- `.github/workflows/ci.yml`：矩阵保持契约十组不变；新增独立 `smoke` 作业，以
  `python3 scripts/ci.py smoke --prepare --require-clean` 运行并把 `target/ci/` 作为
  `evidence-smoke-*` 上传，作为证据包十组之外的额外 smoke 覆盖。
- `scripts/package_evidence.py`：复核十组证据包 schema v2 规则（aarch64 必含、smoke
  不属于打包十组、镜像组必须含 `target/prima-os/` 制品身份、命令日志/源身份校验）；
  未发现需修改的功能缺口，新增宿主测试锁定。`scripts/package_cargo_materials.py`
  复核后未改动。
- `scripts/test_ci.py`：新增 7 项宿主测试（共 38 项），覆盖缺组、错误源/日志身份、
  预算表完整性、smoke 组计划/制品门控/工作流作业、aarch64 缺 QEMU 显式失败与正例、
  aarch64 准备步骤、G6 baseline 资格不可放松；原有 31 项保留。
- 关于 `smoke` 的归属：按[证据包契约](../specs/2026-11-08-stage7-evidence-package.md)
  与[CI 契约](../specs/2026-11-06-stage7-ci-evidence.md)，证据包恰好十组且 smoke 不在
  打包十组内；本片让 smoke 由 CI 独立作业与 lead 本地额外步骤覆盖，而不是塞进十组包。

**未覆盖**：本片未产生新的干净候选全组结果、未构建/复核真实十组证据包与 Cargo 材料包、
未采集 G6 基线、未冻结数值门槛、未重跑 QEMU/Lean/远端 Actions，也未做组织级独立复核。
[部分组报告](2026-12-26-stage7-clean-candidate-partial.md) 的 `3c2cd8b` 六组结果保持
其原证据范围。

## 基线与输入

- 基线 master HEAD `30cc32e`；本片开工时共享工作树已混入其它成员未提交改动，故最终
  宿主验收在 `git archive 30cc32e` 的 `/tmp/ci-gapfix-r8` 隔离副本上叠加本片 owned 文件
  运行（结果见下表）。
- 本机环境未找到 `qemu-system-aarch64`（`PATH` 只有 `qemu-system-x86_64`），未安装
  `qemu-system-arm`；这是当前宿主机 `aarch64` 组不可运行的明确限制。CI 工作流
  `aarch64` 作业安装的 `qemu-system-arm` 在 Ubuntu 24.04 提供 `qemu-system-aarch64`。
- 变更文件 SHA-256（隔离副本与工作树一致）：

```
a6c7f4f371ca67d434ae411bb3ba067db212ce553167a4ba3a3e94bd4efff905  scripts/ci.py
0b9eac29aa74544d0e0947d1a0ee98d6476b3a24dc78d09e33a41dbf214ee582  scripts/test_ci.py
a0a37c16b2d8d04ccb8e0176aa38a0159cccd54f52cf95af7d8adcb9a2d57181  .github/workflows/ci.yml
7ff95bc68aa68d4bcf28470623eb12810b1667dcec8edf1c1c64ba5205c2ff73  scripts/package_evidence.py（未改）
```

## 实现或审查内容

### `scripts/ci.py`

- 新增 `aarch64_qemu()`：优先使用 `PRIMA_QEMU_AARCH64`（必须存在且为普通文件，与
  xtask `locate_qemu` 同语义），否则在 `PATH` 查找 `qemu-system-aarch64`；缺失时抛出
  明确 `ValueError`（含安装或设置环境变量的提示）。
- `input_identity('aarch64', root)` 调用该预检并返回
  `{'aarch64': {'qemu': <路径>, 'target': 'aarch64-unknown-none-softfloat'}}`；
  `run_group` 在首条非准备命令前做输入核验，故缺 QEMU 时立即 `failed`、`steps=[]`，
  不会静默跳过或以旧证据通过。
- `prepare('aarch64')` 先做同一预检，避免缺 QEMU 时先下载工具链；随后安装 Rust 工具链、
  `cargo fetch --locked` 与 `rustup target add --toolchain <channel> aarch64-unknown-none-softfloat`。
  复核 `arch/aarch64/Cargo.lock` 仅含路径依赖，无需额外 fetch。
- 十组/额外 smoke 复核：`GROUPS` 11 项 = `pack.GROUPS` 十项 + `smoke`；`IMAGE_GROUPS`
  为 `bios/linux/gate/gate-audit/domains/smoke`；`BUDGETS` 未改（host/lint/aarch64 900、
  docs 300、bios 2400、linux 1800、gate/gate-audit 1200、domains/formal 3600、smoke 600）。
  `input_identity` 仍只对镜像组/formal/linux 校验锁定输入，aarch64 记录 QEMU 与目标。
- `smoke` 命令计划保持两条：`cargo run --locked -p xtask -- test-process W5` 与
  `cargo run --locked -p xtask -- compat`，均为 `env={}`；属于镜像组，通过时必须记录
  本组期间新产生/改写的 `target/prima-os/*.img|*.elf` 身份。

### `.github/workflows/ci.yml`

- `acceptance` 矩阵仍为契约十组、`max-parallel: 2`、`timeout-minutes: 90`、
  `--prepare --require-clean`、`baseline` 输入默认 `false` 且 G6 采集条件仍为
  `matrix.group == 'linux' && inputs.baseline`（命令 `--runs 5 --require-clean --out target/ci/g6`）。
- 新增 `smoke` 作业（独立于矩阵，避免破坏十组矩阵与证据包定义）：第 1 层 checkout、
  apt 获取（含三次重试）安装 `clang llvm lld make gcc libc6-dev binutils qemu-system-x86`、
  Rust 与 musl/sbase 缓存、`python3 scripts/ci.py smoke --prepare --require-clean`、
  `if: always()` 上传 `target/ci/` 为 `evidence-smoke-<run>-<attempt>`，超时 60 分钟。
  常规 push/PR 同样运行 smoke，不采集 G6、不产生十组包内证据。

### `scripts/package_evidence.py` 与 `scripts/package_cargo_materials.py`

- 复核确认：v2 包 `GROUPS` 为十组（含 aarch64、不含 smoke），每步必须有 `log_identity`
  且与日志长度/SHA-256 一致，源身份必须与指定 commit 的 `git archive` 快照一致，
  镜像类打包组（bios/linux/gate/gate-audit/domains，不含 smoke）必须至少一条
  `target/prima-os/` 制品身份；aarch64 无制品身份要求。v1 历史包仅按九组规则复核。
- `package_cargo_materials.py` 复核未改：仅覆盖根工作区 Cargo 锁定输入与 NOTICE 候选，
  `image_release_eligible=false`、`binary_images_included=false`；与证据包分别构建/复核。

### `scripts/test_ci.py` 新增锁定

- `test_smoke_extra_group_plan_and_artifact_gate`：smoke 计划两条命令、`env={}`、
  不属于 `pack.GROUPS`、无新制品身份判失败、产生新镜像后通过。
- `test_group_budgets_are_frozen_and_domains_doubling_is_explicit`（扩展）：精确预算表
  不变、预算覆盖全部组且为正整数、`pack.GROUPS == ci.GROUPS - {'smoke'}` 且恰好十组、
  `ci.IMAGE_GROUPS` 精确集合。
- `test_aarch64_plan_and_missing_qemu_fails_explicitly`：计划三步；缺
  `qemu-system-aarch64` 时 `input_identity` 与 `run_group` 均显式失败且 `steps=[]`；
  `PRIMA_QEMU_AARCH64` 指向不存在文件失败；指向有效文件时记录输入并要求命令可运行。
- `test_aarch64_preparation_requires_qemu_and_installs_target`：缺 QEMU 时 `prepare`
  不调用任何子进程即失败；存在时按序执行工具链安装、`cargo fetch --locked`、
  `rustup target add`，不构建 bootloader。
- `PackageGateTests`（2 项）：逐一删除十个组均被拒；混入 smoke 清单被拒；源
  revision/files_sha256/dirty 错误、命令日志篡改、`domains` 空制品身份被拒；aarch64
  空制品身份可打包且 `--verify` 等价。真实构建/复核往返在夹具上验证。
- `G6EligibilityTests`（2 项）：五次干净、稳定、带 runner 镜像与 CPU/工具版本的运行才
  标 `baseline_eligible=true`；4 次、无版本、源漂移（含显式允许漂移仅留 smoke）、
  脏 checkout、`require_clean` 脏树拒绝均不得标合格；`runner_clean_claimed` 恒为
  false。`test_workflow_gate_counterexamples_are_rejected` 增加 smoke 命令去掉
  `--prepare`、smoke 步骤加条件、smoke 证据名改动三类反例；工作流校验强化为
  `baseline` 必须位于 `workflow_dispatch` 下且默认 `false`。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_ci.py'`（隔离副本 `/tmp/ci-gapfix-r8`：`git archive 30cc32e` + 本片文件） | 本次实跑 | 退出 0；`Ran 38 tests ... OK`（原 31 + 新增 7） | host 单测 |
| `python3 -B -m unittest discover -s scripts -p 'test_package_evidence.py'`（隔离副本） | 本次实跑 | 退出 0；`Ran 10 tests ... OK` | host 单测 |
| `python3 -B -m unittest discover -s scripts -p 'test_package_cargo_materials.py'`（隔离副本） | 本次实跑 | 退出 0；`Ran 7 tests ... OK` | host 单测 |
| `python3 -B scripts/ci.py <group> --plan`（11 个组逐一，静态计划） | 本次实跑 | 均退出 0；预算/步数：host 900/9、lint 900/3、docs 300/3、bios 2400/4、linux 1800/8、gate 1200/9、gate-audit 1200/7、domains 3600/17、formal 3600/23、smoke 600/2、aarch64 900/3 | 静态计划，不产生 PASS 证据 |
| `git archive 30cc32e` 隔离副本 + owned 文件 overlay | 本次实跑 | 隔离副本与工作树 SHA-256 一致（见上） | 隔离基线 |
| 十组真实运行、额外 smoke、完整证据包/Cargo 材料包、G6 采集 | 本次未运行 | 见下文串行矩阵，由 lead 串行执行 | 未跑 |

## 给 lead 的串行执行矩阵

先决条件：`git status --porcelain` 为空，`git rev-parse HEAD` 为待验收候选提交 `C`。
以下命令均在仓库根目录；`PATH="$HOME/.elan/bin:/usr/lib/llvm-18/bin:$PATH"`（formal
需要 elan 与 LLVM；不改变任何门限）。已缓存本机锁定输入时用 `--require-clean`；
新 runner/缓存缺失时用 `--prepare --require-clean`（准备阶段允许联网，验收命令离线）。
每次运行写 `target/ci/<group>/<run-id>/result.json`，须检查 `status=passed`、
`source.revision=C`、`dirty=false`、`source.files_sha256` 十组一致，且失败记录保留。

| 组 | 命令 | 预算 s | 步数 | 预期产物/检查 |
|---|---|---|---|---|
| host | `python3 -B scripts/ci.py host --require-clean` | 900 | 9 | result.json + 00..08.log；含 test_ci/test_package_evidence/test_package_cargo_materials/bench_stats |
| lint | `python3 -B scripts/ci.py lint --require-clean` | 900 | 3 | result.json + 3 日志 |
| docs | `python3 -B scripts/ci.py docs --require-clean` | 300 | 3（PR 且有 `PRIMA_CI_BASE` 时 4） | result.json + 日志 |
| bios | `python3 -B scripts/ci.py bios --require-clean` | 2400 | 4 | 镜像/ELF 制品身份非空 + guest 轨迹；默认镜像最后 |
| linux | `python3 -B scripts/ci.py linux --require-clean` | 1800 | 8 | busybox/kernel 输入身份、镜像制品身份与 guest 轨迹 |
| gate | `python3 -B scripts/ci.py gate --require-clean` | 1200 | 9 | 9 配置串行双轮；镜像制品身份与轨迹 |
| gate-audit | `python3 -B scripts/ci.py gate-audit --require-clean` | 1200 | 7 | 7 审计站点；镜像制品身份 |
| domains | `python3 -B scripts/ci.py domains --require-clean` | 3600 | 17 | 监督者/驱动死亡等；制品身份与轨迹 |
| formal | `python3 -B scripts/ci.py formal --require-clean` | 3600 | 23 | lake build + 21 个 `Checks/*.lean` + 句柄变异；inputs 记录 aeneas/lake 依赖 |
| aarch64 | `python3 -B scripts/ci.py aarch64 --require-clean` | 900 | 3 | 需 `qemu-system-aarch64`（或 `PRIMA_QEMU_AARCH64`）；当前宿主机缺该工具，显式失败，需具备 QEMU 8.2.2 的环境；记录 `inputs.aarch64` 与两条 `aarch64-run*.log` 轨迹 |
| smoke（包外额外） | `python3 -B scripts/ci.py smoke --require-clean` | 600 | 2 | `test-process W5` + `compat`；镜像制品身份非空；不进入十组证据包 |

证据包构建与复核（十组必须来自同一候选 `C` 且仅含通过的 result.json；先清理/挑选
运行目录，避免 `target/ci` 下旧失败结果造成重复组）：

```sh
C=$(git rev-parse HEAD)
mkdir -p target/gapfix-evidence/$C/root
for g in host lint docs bios linux gate gate-audit domains formal aarch64; do
  # lead 逐组核对 status=passed 后复制选中的 target/ci/$g/<run-id> 到目标组目录
  cp -a target/ci/$g/<passed-run-id> target/gapfix-evidence/$C/root/$g
done
python3 -B scripts/package_evidence.py --repo . --revision "$C" \
  --evidence-root target/gapfix-evidence/$C/root \
  --output target/gapfix-evidence/$C/prima-source-evidence-$C.tar.gz
python3 -B scripts/package_evidence.py --repo . --verify \
  target/gapfix-evidence/$C/prima-source-evidence-$C.tar.gz
```

预期输出示例：`PASS source-evidence revision=$C groups=10 traces=<N> images=0`；
包内 `image_release_eligible=false`、`image_bytes_verified=false`，不包含镜像字节。构建
前应复制完整运行目录（result.json、日志、`traces/`）；缺任一组、混入 smoke、源身份/
日志身份不符或镜像组空制品身份都会失败。

Cargo 材料包构建/复核（根工作区 Cargo 图，不含镜像字节/工具链/外部输入）：

```sh
python3 -B scripts/package_cargo_materials.py --output target/gapfix-evidence/$C/prima-cargo-materials-$C.tar.gz
python3 -B scripts/package_cargo_materials.py --verify target/gapfix-evidence/$C/prima-cargo-materials-$C.tar.gz
```

## G6 基线采集与门槛复核

- 正式基线须在锁定、干净的 runner 上采集：手动触发 Bounded acceptance
  （`workflow_dispatch`，`baseline=true`）并在同一候选 `C` 上等待 `linux` 作业完成；
  该作业仅在 `matrix.group == 'linux' && inputs.baseline` 时执行
  `python3 -B scripts/bench_baseline.py --runs 5 --require-clean --out target/ci/g6`
  并随证据上传。常规 push/PR 成功不等于基线采集成功。
- 本机采集仅作候选/冒烟：本机没有 GitHub runner 的 `ImageVersion`，`bench_baseline`
  的 `baseline_eligible` 会因缺少 runner 镜像/工具元数据为 `false`；不得把本机结果
  写成正式基线。只有自动资格检查同时满足五次/类、全部成功、源干净稳定、记录
  runner 镜像与 CPU 型号、rustc/cargo/qemu 版本探测成功时 `baseline_eligible` 才为
  `true`，仍须人工复核 runner 隔离、镜像身份与方法适用范围。
- 2/4 vCPU 基线尚不可采集：按 [G6 协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)
  需先由 7-B 提供非探针 SMP 运行配置并修订方法，不得给单核样本贴 SMP 标签。
- 数值门槛未冻结。待基线报告与门槛工件（schema 1）评审后，用
  `scripts/bench_stats.py --limits FILE` 比较各运行最大 p50/p99（最差运行，非中位数），
  超限退出 1、输入/门槛格式错误退出 2，并保留至少一个失败负例；不得以常规 CI 通过
  或单次采集代替门槛冻结。本片未运行上述任何 G6 采集。

## 失败、反例与限制

1. 当前宿主机缺 `qemu-system-aarch64`，`aarch64` 组不能在本机完成；本片新增的显式
   预检只保证失败明确、不静默跳过。需安装 `qemu-system-arm`（或设置
   `PRIMA_QEMU_AARCH64`）后在具备 QEMU 8.2.2 的环境重跑并登记。
2. 本片未运行真实 QEMU、Lean、远端 Actions、完整 CI、证据包或 G6 采集；所有 PASS
   仅为宿主 Python 单测与静态计划，不构成候选全组通过。
3. [部分组报告](2026-12-26-stage7-clean-candidate-partial.md) 已记录 `3c2cd8b`
   六组通过及 formal 首轮 PATH 缺 elan 的失败；该失败保留，不由本片重写。
   该候选仍缺 `bios`、`gate`、`gate-audit`、`smoke`、`aarch64`，十组证据包未构建。
4. 工作流 `smoke` 作业与 `aarch64` 预检为本片新增接线；CI 契约（2026-11-06）与阶段
   跟踪表中的对应描述需由 lead/docs-review 同步（本片不改未 owned 契约/索引/跟踪表/
   catalog）。`docs.py` 的 catalog 需由 lead 重新构建；新报告须由 docs-review/lead
   加入 `docs/superpowers/reports/README.md` 索引，否则 `docs.py check` 会报未入索引。
5. 证据包不含镜像字节；`package_evidence.py` 的 `image_bytes_verified=false` 与
   `package_cargo_materials.py` 的 scope 限制保持原样，不宣称镜像可发布或组织级复核。

## 阶段/profile 影响

仅改动 CI 分组工具、工作流 smoke 作业、宿主单测与本报告；不改变 OS 机制、ABI、profile、
白名单、预算数值、QEMU 门限或阶段退出条件；7-0 不勾选，阶段 7 不宣告退出；组织级
独立复核未做。

## 后继关系

承接[阶段 7 九轨缺口审查](2026-12-26-stage7-gap-review.md) R8，补强
[干净候选部分组验收](2026-12-26-stage7-clean-candidate-partial.md)、
[CI 回归门](2026-12-26-stage7-ci-regression-gate.md) 与
[十组证据包整改](2026-12-26-stage7-ci-hardening.md)；对应契约为
[CI 契约](../specs/2026-11-06-stage7-ci-evidence.md)、
[证据包契约](../specs/2026-11-08-stage7-evidence-package.md)、
[Cargo 材料契约](../specs/2026-11-08-stage7-cargo-materials.md) 与
[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。后续由 lead 在整改
提交后按上述串行矩阵执行十组、额外 smoke、证据包/材料包构建复核与 G6 采集，并保留
前序失败记录；未取得全组结果与门槛冻结前不推进 7-0。
