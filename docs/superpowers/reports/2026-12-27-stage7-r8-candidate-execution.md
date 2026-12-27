---
id: report-stage7-r8-candidate-execution-20261227
kind: report
authority: scoped-ci-tooling-review-and-serial-execution-matrix
status: host-tests-pass-limits
lifecycle: historical
updated: 2026-12-27
---

# 阶段 7 R8 工具复核、候选 C 串行执行矩阵与 7-H 绑定清单

## 结论与范围

本报告复核 [九轨缺口审查](2026-12-26-stage7-gap-review.md) R8（7-0 候选验收）的十组/
smoke 工具、输入与制品身份、schema v2 证据包、Cargo 材料包和 G6 资格规则，并给出 lead
在最终干净候选提交 `C` 上逐项执行的串行矩阵与 7-H 候选绑定复核清单。**本片未运行完整
CI、十组、QEMU、Lean 或远端 Actions，也不勾选 7-0 或任何子轨。**

复核发现三处可修复的 aarch64 身份缺口（`scripts/ci.py`），已补最小修复和 3 项宿主测试；
`scripts/package_evidence.py`、`scripts/package_cargo_materials.py`、`bench_baseline.py`、
`bench_stats.py` 与 `.github/workflows/ci.yml` 复核后无需改动（后者新增一条宿主锁）。
十组与 smoke 定义、预算、`prepare`/`require-clean`、schema v2 打包、制品身份、G6 资格与
失败保留规则与[CI 契约](../specs/2026-11-06-stage7-ci-evidence.md)、
[证据包契约](../specs/2026-11-08-stage7-evidence-package.md)、
[Cargo 材料契约](../specs/2026-11-08-stage7-cargo-materials.md)、
[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)一致。

## 基线与输入

- 基线 HEAD `205877d`；R8 工具准备提交为 `74bc26e`（十组+smoke、aarch64 预检、工作流
  smoke 作业与首版串行矩阵，见[工具准备报告](2026-12-26-stage7-clean-candidate-gapfix.md)）。
- 工具链 `nightly-2026-09-17`；formal 锁 `leanprover/lean4:v4.36.0`、Rust
  `nightly-2026-11-25`（`lean/refinement/toolchain.lock.json`）。
- 本片改动仅限 owned 文件：`scripts/ci.py`、`scripts/test_ci.py` 与本报告。验证时共享
  工作树混有其它成员未提交的 `prima-user/src/driver_recovery.rs`，故按团队隔离做法在
  `git archive 205877d` 副本 `/tmp/r8-evidence-ci` 叠加本片文件运行宿主单测与静态计划：
  - `scripts/ci.py` SHA-256 `0ec0030ad62793ae4e53ce33c4975afcd215ba3ce4f46412b3e83abcf8a6a130`
  - `scripts/test_ci.py` SHA-256 `aaa94812d9af97051dc3e5683934728a46914e8d2561467e42fc337cdf4951a9`
- 本机环境限制（供 lead 准备，不改变任何门槛）：默认 `PATH` 缺 `elan`/`lake`/`llvm-ar`
  （实际位于 `$HOME/.elan/bin`、`/usr/lib/llvm-18/bin`，需前置）；`qemu-system-x86_64`
  位于 `$HOME/.local/bin`；`PATH` 无 `qemu-system-aarch64`。`/tmp` 有
  `/tmp/qemu-system-arm_1%3a8.2.2+ds-0ubuntu1.20_amd64.deb`（Package `qemu-system-arm`
  Version `1:8.2.2+ds-0ubuntu1.20`，SHA-256
  `b3fbe4e40b54dc14556aacb781bf67e9585721d17ebb52090e1062ac09cb71cc`），已解包到
  `/tmp/rev7-a64/usr/bin/qemu-system-aarch64`（SHA-256
  `b488eab6024f00b2485256042f7d817732b8fc280f8d0a01b8728cb604699ad5`，可执行，`ldd`
  无缺失库）。本片未执行该二进制（连 `--version` 也未运行）。
- 已有忽略输入缓存可见：`target/ci-inputs/busybox/usr/bin/busybox`、`target/linux-ref`、
  `target/musl-1.2.5`、`target/sbase`、`target/aeneas`、`lean/refinement/.lake/packages`；
  是否仍与锁一致由 `ci.py` 输入复验判定，不据目录存在推断通过。

## 实现或审查内容

| 复核项 | 现状与位置 | 本轮处理 |
|---|---|---|
| 十组与 smoke | `ci.GROUPS` 11 项 = `pack.GROUPS` 十项 + `smoke`；`IMAGE_GROUPS` 含 `smoke`；工作流矩阵恰十组、`smoke` 独立作业上传 `evidence-smoke-*` | 复核一致；新增工作流锁：`aarch64` 矩阵行必须安装 `qemu-system-arm`（含反例），不改工作流 |
| 输入身份 | `input_identity` 对镜像组/linux/formal 校验锁、musl/sbase、busybox/内核、aeneas/依赖；`aarch64` 先经 `aarch64_qemu()` 预检（`PRIMA_QEMU_AARCH64` 或 `PATH`），缺 QEMU 在首批命令前失败（`steps=[]`）且 `prepare` 在下载前失败 | **修复两处**：`aarch64` 输入加入 `qemu_sha256` 绑定实际 QEMU 字节；`tool_identity` 对 `qemu-system-aarch64` 使用覆盖路径探测版本（此前设置 `PRIMA_QEMU_AARCH64` 时 `environment.tools` 只记 `[Errno 2]`） |
| 预算与超时 | `BUDGETS` 精确冻结：host/lint/aarch64 900、docs 300、bios 2400、linux 1800、gate/gate-audit 1200、domains/formal 3600、smoke 600；超时步码 124、记 `remaining_seconds_at_start` 与末 4096 字节 `timeout_tail` | 复核一致，未放宽 |
| prepare/require-clean | 每组首条命令前做输入复验；`--prepare` 准备步允许联网且正式命令仍离线/`--locked`；`--require-clean` 脏树立即 `failed`、`steps=[]`；命令后源变更拒绝 PASS | 复核一致；aarch64 准备 `cargo fetch --locked` 后 `rustup target add`，不构建 bootloader |
| schema v2 打包 | `package_evidence.GROUPS` 恰十组（含 aarch64、不含 smoke）；v2 包要求每组一份通过 `result.json`、每步 `log_identity` 与日志长度/SHA-256 一致、`source` 等于指定 commit 的 `git archive` 快照（`revision`/`dirty=false`/`files_sha256`）、trace 身份一致、契约 v1 历史九组包仍可复核 | 复核无缺口，未改脚本；宿主测试 10 项通过 |
| 制品身份 | `outputs()` 扫描 `target/prima-os` 的 `*.img`/`*.elf` 及一层子目录；镜像组通过时必须至少一条本组新产生/改写的制品身份，失败步不发布新制品 | **修复**：追加 `aarch64-target/*/release/prima-aarch64-kernel` 与 `prima-aarch64-probe` 模式，使真实 aarch64 构建在变化时记入 `result.json.artifacts`；不把 aarch64 列入必需制品组（cargo 无重建时 mtime 不变，清单可为空） |
| Cargo 材料包 | `package_cargo_materials.py` schema 1，根 workspace 图与 `Cargo.lock` 精确匹配，锁输入须等于 commit blob，注册表 `.crate` 校验锁 SHA-256 并从原始归档取声明/文本，缺文本登记 `notice_text_gaps`，`--verify` 重导全部声明与 NOTICE，`image_release_eligible=false`、`binary_images_included=false` | 复核无缺口，未改；宿主测试 7 项通过 |
| G6 资格与失败保留 | `bench_baseline.CASES=(N1,I1,G5,C1,L1)` 串行；每次运行两轮（`rounds_per_command=2`，仅接受归档轮 1/2）；`baseline_eligible` 要求 `status=passed`、`runs>=5`、非脏、源稳定、未放宽漂移、记录 runner 镜像与 CPU 型号且 rustc/cargo/qemu 探测成功；`runner_clean_claimed` 恒 false；失败/超时/中断尝试留在 `runs` 与归档，`--resume` 拒绝源/输入/环境变化 | 复核无缺口；**新增测试**锁定 5 次运行/每类两轮/默认 N1,I1,G5,C1,L1 顺序与 5 次默认，以及单轮缺日志时失败且不合格 |

`scripts/bench_baseline.py`、`scripts/bench_stats.py`、`scripts/test_bench_stats.py` 不在本片
owned 范围；只读复核确认其门槛比较取各运行最差 p50/p99、负例与退出码 0/1/2 已有宿主
测试锁定，无需向 lead 提交脚本外补丁。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_ci.py'`（隔离副本 `/tmp/r8-evidence-ci`：`git archive 205877d` + owned 文件；工作树亦跑出相同结果） | 本次实跑 | 退出 0；`Ran 41 tests ... OK`（原 38 + 新增 3） | host 单测 |
| `python3 -B -m unittest discover -s scripts -p 'test_package_evidence.py'`（隔离副本） | 本次实跑 | 退出 0；`Ran 10 tests ... OK` | host 单测 |
| `python3 -B -m unittest discover -s scripts -p 'test_package_cargo_materials.py'`（隔离副本） | 本次实跑 | 退出 0；`Ran 7 tests ... OK` | host 单测 |
| `python3 -B scripts/ci.py <group> --plan`（11 组逐一，隔离副本） | 本次实跑 | 均退出 0；步数/预算：host 9/900、lint 3/900、docs 3/300、bios 4/2400、linux 8/1800、gate 9/1200、gate-audit 7/1200、domains 17/3600、formal 23/3600、smoke 2/600、aarch64 3/900 | 静态计划，不产生 PASS 证据 |
| `python3 -B scripts/bench_baseline.py --plan`（隔离副本及工作树） | 本次实跑 | 退出 0；cases `N1,I1,G5,C1,L1`，runs 5，gate 类 `PRIMA_GATE_CASE`，L1 `PRIMA_LINUX_ELF` | 静态计划 |
| 十组真实运行、smoke、证据包/材料包构建、G6 采集、aarch64 QEMU | 本次未运行 | 见下文矩阵，由 lead 在干净 `C` 串行执行 | 未跑 |

## 给 lead 的候选 C 串行执行矩阵

**先决条件**：`git rev-parse HEAD = C`，`git status --porcelain` 为空，无其它 QEMU/xtask
占用 `target/prima-os-artifacts.lock`；以下命令均在仓库根目录执行：

```sh
cd /home/alma/projects/PrimaOS
export PATH="$HOME/.elan/bin:/usr/lib/llvm-18/bin:$PATH"
export LEAN_NUM_THREADS=2
export PRIMA_QEMU_AARCH64=/tmp/rev7-a64/usr/bin/qemu-system-aarch64
C=$(git rev-parse HEAD)
test -z "$(git status --porcelain)" || { echo dirty; exit 1; }
unset PRIMA_CI_BASE   # 本地非 PR 基比较，docs 保持 3 步
```

已缓存锁定输入时用 `--require-clean`；缺输入（或新 runner）时对该组改用
`python3 -B scripts/ci.py <group> --prepare --require-clean`（仅准备步联网，验收命令仍
离线/`--locked`）。**严格串行**，不在组间并行 QEMU；aarch64 依赖上面的
`PRIMA_QEMU_AARCH64`；`linux` 须在 G6 之前（绑定 busybox）。

| 顺序/组 | 命令 | 预算 s | 步数 | 预期日志/result.json 检查 |
|---|---|---|---|---|
| 1 host | `python3 -B scripts/ci.py host --require-clean` | 900 | 9 | `status=passed`、9 步全通过；含 `scripts/test_ci.py`（41 项）、`test_bench_stats.py`、两个打包测试、musl/sbase host 检查 |
| 2 lint | `python3 -B scripts/ci.py lint --require-clean` | 900 | 3 | `check_workspaces.py`、`xtask lint`、`xtask tcb` 全通过（TCB 仅观察） |
| 3 docs | `python3 -B scripts/ci.py docs --require-clean` | 300 | 3 | `docs.py self-test/build/check`；新报告需先由 docs-review/lead 入 `reports/README.md` 并重建 catalog，否则 `check` 失败应保留记录 |
| 4 linux | `python3 -B scripts/ci.py linux --require-clean` | 1800 | 8 | `inputs` 记录 `ci_lock_sha256/musl/sbase/linux`；制品非空；guest 轨迹非空（`3c2cd8b` 历史为 33 条）；为 G6 锁定 busybox |
| 5 gate | `python3 -B scripts/ci.py gate --require-clean` | 1200 | 9 | 9 配置（无 selector、G2、G2-death、G3、G4、G5、N1、I1、C1）串行双轮；制品非空 |
| 6 gate-audit | `python3 -B scripts/ci.py gate-audit --require-clean` | 1200 | 7 | 7 审计站点；制品非空 |
| 7 bios | `python3 -B scripts/ci.py bios --require-clean` | 2400 | 4 | smp-runtime/smp-stress/shootdown-probe 后默认 `xtask test`（默认镜像最后）；制品非空 |
| 8 domains | `python3 -B scripts/ci.py domains --require-clean` | 3600 | 17 | 17 条既有/监督者/驱动死亡回归；`inputs` 含 `ci_lock_sha256/musl/sbase`；制品非空 |
| 9 formal | `python3 -B scripts/ci.py formal --require-clean` | 3600 | 23 | `inputs.formal` 与 `formal_dependencies` 已记录；lake build + 21 个 `Checks/*.lean` + `check_handle_refinement.py --mutation-test` |
| 10 aarch64 | `python3 -B scripts/ci.py aarch64 --require-clean` | 900 | 3 | `inputs.aarch64={qemu,qemu_sha256,target}`；`environment.tools['qemu-system-aarch64'].exit_code=0` 且含版本；第 03 步（index 02）轨迹 `traces/02/aarch64-run{1,2}.log`；见 7-H 清单 |
| 11 smoke（包外） | `python3 -B scripts/ci.py smoke --require-clean` | 600 | 2 | `test-process W5` + `compat`；制品非空；**不进入十组证据包** |

**每组完成后立即检查并做制品反查**（后续镜像组会覆盖同名文件，故不可延后）：

```sh
python3 - "$C" <group> <selected-run-id> <<'PY'
import hashlib, json, sys
from pathlib import Path
rev, group, run = sys.argv[1:4]
directory = Path('target/ci') / group / run
data = json.loads((directory / 'result.json').read_text())
assert data['status'] == 'passed' and data['source']['revision'] == rev and data['source']['dirty'] is False
for step in data['steps']:
    assert step['status'] == 'passed' and step['exit_code'] == 0
    raw = (directory / step['log']).read_bytes()
    assert step['log_identity'] == {'size': len(raw), 'sha256': hashlib.sha256(raw).hexdigest()}
    for trace in step['traces']:
        blob = (directory / trace['path']).read_bytes()
        assert {'size': len(blob), 'sha256': hashlib.sha256(blob).hexdigest()} == \
            {k: trace[k] for k in ('size', 'sha256')}, trace['path']
if group in {'bios', 'linux', 'gate', 'gate-audit', 'domains', 'smoke'}:
    assert data['artifacts'], group
for artifact in data['artifacts']:  # 立即对 target/ 磁盘反查
    blob = Path(artifact['path']).read_bytes()
    assert len(blob) == artifact['size'] and hashlib.sha256(blob).hexdigest() == artifact['sha256'], artifact['path']
print('OK', group, run, data['source']['files_sha256'],
      'steps', len(data['steps']), 'artifacts', len(data['artifacts']),
      'traces', sum(len(s['traces']) for s in data['steps']))
PY
```

- `selected-run-id` 取 `target/ci/<group>/` 下唯一 `status=passed`、`revision=C`、
  `dirty=false` 的目录；若同组有多个通过/id 混有旧结果，必须在报告中明确写出所选
  run-id。失败运行目录（`target/ci/<group>/<failed-id>`）**保留**，记录 run-id、失败步与
  错误；修复原因后重跑该组产生新 run-id，不得删除或改写旧失败记录，也不得用不完整组
  拼包。
- 十组结束后核对十个所选 `result.json` 的 `source.files_sha256` 完全相同（上一条输出逐组
  打印）；并确认 `aarch64` 的 `inputs.aarch64.qemu_sha256` 等于所用 QEMU 文件、`environment`
  含 QEMU/rustc 版本。若 aarch64 `artifacts` 为空（cargo 未重链接），立即记录
  `sha256sum target/prima-os/aarch64-target/aarch64-unknown-none-softfloat/release/prima-aarch64-{kernel,probe}`
  作为 7-H 绑定材料。

**证据包构建与复核**（先选好每组唯一通过 run，复制完整运行目录；`target/ci` 下其它旧
结果/失败记录不得进入证据根）：

```sh
mkdir -p target/gapfix-evidence/$C/root
for g in host lint docs bios linux gate gate-audit domains formal aarch64; do
  cp -a target/ci/$g/<selected-run-id> target/gapfix-evidence/$C/root/$g
done
python3 -B scripts/package_evidence.py --repo . --revision "$C" \
  --evidence-root target/gapfix-evidence/$C/root \
  --output target/gapfix-evidence/$C/prima-source-evidence-$C.tar.gz
python3 -B scripts/package_evidence.py --repo . --verify \
  target/gapfix-evidence/$C/prima-source-evidence-$C.tar.gz
```

预期 `PASS source-evidence revision=$C groups=10 traces=<N> images=0`；包内
`image_release_eligible=false`、`binary_images_included=false`、`image_bytes_verified=false`，
不含镜像字节。缺任一十组、混入 `smoke`/未知组、重复组、`dirty`/`revision`/`files_sha256`
不符、命令日志或 trace 身份不符、镜像组空制品身份均拒绝；输出文件已存在时独占发布拒绝
（不覆盖，换路径）。

**Cargo 材料包**（干净 `C` 上构建/复核；不含镜像字节/工具链/外部输入）：

```sh
python3 -B scripts/package_cargo_materials.py --output target/gapfix-evidence/$C/prima-cargo-materials-$C.tar.gz
python3 -B scripts/package_cargo_materials.py --verify target/gapfix-evidence/$C/prima-cargo-materials-$C.tar.gz
```

预期 `PASS cargo-materials packages=<N> registry=<M> notice_text_gaps=<G> images=0`；
`notice_text_gaps` 须如实登记，不当作无缺口。

**G6 基线采集**（仅本机候选/冒烟；不替代正式基线）：

```sh
python3 -B scripts/bench_baseline.py --runs 5 --require-clean --out target/ci/g6
```

- 前置：`target/ci/g6` 不存在或为空；`target/ci-inputs/busybox/usr/bin/busybox` 已由
  `linux` 准备；无其它 QEMU/xtask 持锁；命令严格串行。失败/中断重新采集用
  `--resume --out target/ci/g6`（保留失败尝试，拒绝源/输入/环境变化）；不要删除锁或
  旧尝试。
- 预期：退出 0，`target/ci/g6/manifest.json` 与 `summary.json` 生成；`status=passed`、
  `config.cases=[N1,I1,G5,C1,L1]`、`config.runs=5`、`config.rounds_per_command=2`、
  `config.vcp_us=1`；`runs` 含 25 条通过记录，每条 `rounds` 为轮 1/2 且已解析；
  `qualification.checkout_clean=true`、`source_stable=true`、`runner_clean_claimed=false`；
  `qualification.baseline_eligible` 在本机因缺少 GitHub `ImageVersion` 必为 `false`
  （不得写成正式基线）。正式基线只能手动触发 Bounded acceptance（`workflow_dispatch`
  `baseline=true`）在干净 runner 的 `linux` 作业采集（`target/ci/g6` 随
  `evidence-linux-*` 上传），且 `baseline_eligible=true` 后仍须人工复核 runner 隔离、
  镜像身份与方法适用范围。
- 2/4 vCPU 基线按 G6 协议尚不可采集（须先由 7-B 提交非探针 SMP 运行配置并修订方法），
  不得给单核样本贴 SMP 标签。

**五项门槛复核步骤**（N1/I1/G5/C1/L1 各一次，数值门槛未冻结）：

1. 资格核对：逐类确认所选运行的 `source`、`inputs`、`environment`（runner 镜像/CPU 型号、
   rustc/cargo/qemu 版本）、每轮归档路径与 SHA-256 匹配 `manifest.artifacts`；确认无静默
   丢冷样本、无合并不同轮原始样本、TCG/KVM/实机分开存放。
2. 归档重算：对每类取 5 次运行 × 2 轮归档（`target/ci/g6/run-0{1..5}/<CASE>/round-{1,2}.log`；
   L1 的 `S7LIBOS-reference.log` 单独归档、只报 cycles，不并入 Prima 统计），执行
   `python3 -B scripts/bench_stats.py <10 个轮日志> --ns --json target/ci/g6/<CASE>-stats.json`，
   与 `manifest.summary[<CASE>]` 的 `aggregate`/`aggregate_ns` 独立比对；cycles 为记录
   样本，ns 按各轮自身 Hz 换算后聚合，不把不同 Hz 混成同一分布。
3. 门槛工件：按类写 schema 1 `{"schema":1,"kind":"<native|ipc|gate|cow|libos>","metrics":{...}}`；
   指标名：native/ipc/cow/libos 为 `user_total`，gate 为 `user_entry`、`kernel_0..kernel_3`、
   `user_return`、`user_total`、`kernel_total`；每项给正整数 `p50_max`/`p99_max`，不得低于
   基线最差观测（各运行 p50/p99 的最大值），p99 独立上限；单核回归比例覆盖实测跨运行
   离散度；不得用中位数替代最差运行。
4. 比较执行：`python3 -B scripts/bench_stats.py <该类10个轮日志> --limits <limits-<kind>.json>`；
   退出 0 通过、1 超限、2 输入/门槛格式错误；记录每项实际值、门槛与比较结果。
5. 负例：至少保留一个失败负例（收紧某上限使其低于观测，或注入延迟/扰动样本）证明退出 1，
   另验证未知指标/错误 kind/缺字段退出 2；负例不进入基线通过统计。缺门槛、缺样本、缺
   身份或读取失败一律判失败，不静默跳过。

## 7-H 候选绑定复核清单

本清单只列出签署候选需登记/复核的材料；**本片未运行 aarch64 QEMU，不填写通过结论**。
旧 `target/ci/aarch64/` 的通过记录来自 `6c2186d6` 脏树（`inputs={}`、无 QEMU 版本、无
制品身份），**不得**充当候选 `C` 的证据。

- **命令**：`PRIMA_QEMU_AARCH64=/tmp/rev7-a64/usr/bin/qemu-system-aarch64 python3 -B
  scripts/ci.py aarch64 --require-clean`（三步：`cargo check --locked -p prima-abi -p
  prima-runtime --target aarch64-unknown-none-softfloat`、`cargo xtask lint --arch aarch64`
  （经 `.cargo/config.toml` 别名走 `prima-dispatch`）、`cargo xtask test --arch aarch64`）。
- **QEMU 身份与参数**：`result.json.inputs.aarch64.qemu` 路径与 `qemu_sha256`（本机解包
  二进制预期 `b488eab6024f00b2485256042f7d817732b8fc280f8d0a01b8728cb604699ad5`，来自 deb
  `1:8.2.2+ds-0ubuntu1.20`）；`environment.tools['qemu-system-aarch64'].exit_code=0` 且
  `version` 含 QEMU 8.2.2 版本串。QEMU 参数由 `xtask/src/aarch64.rs` 冻结：
  `-machine virt,gic-version=2 -cpu cortex-a53 -smp 1 -m 256M -display none -nic none
  -serial stdio -monitor none -no-reboot -semihosting-config enable=on,target=native -kernel
  <kernel>`，stdin 为空，stdout/stderr 捕获，30 秒超时；QEMU 以信号终止或超时失败；半主机
  退出码 1 在本环境为已知契约行为，判决依赖完整观察流与唯一 `A64DONE|fail=0`。
- **镜像摘要**：内核/探针为 `target/prima-os/aarch64-target/aarch64-unknown-none-softfloat/
  release/prima-aarch64-kernel` 与 `prima-aarch64-probe`（ELF Machine=Aarch64 由 xtask
  校验）。本片修复后若组内重建，`result.json.artifacts` 记录两者大小/SHA-256；若 cargo
  未重链接导致 `artifacts` 为空，lead 须在组后立即 `sha256sum` 两文件并写入签署材料，
  独立复核者可用候选 `C` 的 `git archive` 与锁定的 `nightly-2026-09-17` 重建核对。
- **COSIR 参考版本**：参考流来自候选 `C` 的 `cosir/src/a64_compat.rs` 的
  `reference_trace()`，固定 61 行；建议在签署材料登记该文件在 `C` 的 blob 哈希。参考模型
  本身由 `host` 组的 `cargo test --locked --workspace`（含 `cosir` 的 `a64_compat` 测试）
  覆盖；实现与参考必须同属候选 `C`，证据包 `source.tar` 与 `package_evidence.py --verify`
  复核该快照。
- **两轮 61 条同序匹配与唯一结束标记**：核对第 03 步（index 02）日志含
  `PASS aarch64 qemu round=1 cases=61`、`PASS aarch64 qemu round=2 cases=61`、
  `PASS 7H AARCH64 cases=61 runs=2`；从归档轨迹 `traces/02/aarch64-run1.log` 与
  `aarch64-run2.log`（身份见 `result.json`）分别抽取 `A64|` 开头的 61 行，核对两轮逐行
  同序相等且与候选参考流逐行同序相等、每轮恰有一条 `A64DONE|fail=0` 且无其他结束标记；
  漏项、乱序、仅比总数、多/少结束标记、参考与镜像非同一候选均判退。
- **独立复核前置**：按[缺口审查](2026-12-26-stage7-gap-review.md)与
  [7-H 报告](2026-12-22-stage7-7h-aarch64-mechanisms.md)，组织级独立复核仍是 7-H 勾选的
  前置条件；本团队/lead 的候选复验和本清单只提供可复核材料，不替代独立复核，不勾选
  7-H。

## 失败、反例与限制

1. 本片未运行完整 CI、十组、smoke、QEMU、Lean、G6 采集、证据包/材料包构建或远端
   Actions；所有 PASS 仅为主机 Python 单测（41+10+7）与静态 `--plan`，不构成候选或
   远端通过。
2. 共享工作树验证时混入其它成员未提交改动，故宿主结果取自 `git archive 205877d` 隔离
   副本；在工作树（不含/含其它成员改动）跑 `test_ci.py` 均得到 41 项通过，但候选验收
   仍须在干净提交 `C` 上重新串行执行。
3. 本机 `PATH` 默认缺 `elan`/`lake`/`llvm-ar`，缺 `qemu-system-aarch64`；正式
   `formal`/`lint` 与 `aarch64` 须按矩阵设置 PATH 与 `PRIMA_QEMU_AARCH64`。全部输入缓存
   是否仍匹配锁定摘要由 `ci.py` 复验，缺输入须 `--prepare`（联网），不在本片执行。
4. 本机无 GitHub runner `ImageVersion`，本地 `bench_baseline` 的 `baseline_eligible` 必为
   `false`；2/4 vCPU 基线待 7-B 方法与 `G6` 修订；数值门槛未冻结，不能以本地采集或单项
   通过签署 7-0。
5. 工作流 `Collect G6 candidates` 步骤超时 50 分钟、作业上限 90 分钟未在本轮实测；首次
   干净基线上若超时，须按既有规则保留失败并按契约评审预算，不放宽单命令/单轮 30 秒
   门限或静默重试。
6. 新报告需由 docs-review/lead 登记 `docs/superpowers/reports/README.md` 并重建 catalog/
   `docs.py check`；本片未改 docs 索引、目录、阶段跟踪表、xtask、Cargo 或其它成员文件。
7. `aarch64` 组不要求制品身份（非 `IMAGE_GROUPS`），且本机 cargo 可能复用未变化的
   镜像而让 `artifacts` 为空；7-H 镜像摘要须按上述清单显式记录/复核。

## 阶段/profile 影响

仅改动 CI 分组工具的 aarch64 输入/版本/制品身份记录、对应宿主测试本文档；不改变 OS
机制、ABI、profile、白名单、预算数值、QEMU 门限、证据包约束或阶段退出条件；不勾选
7-0 或 7-H，不宣告阶段 7 退出；组织级独立复核未做。

## 后继关系

承接[九轨缺口审查](2026-12-26-stage7-gap-review.md) R8 与 7-H 待复核项，补强
[R8 工具准备报告](2026-12-26-stage7-clean-candidate-gapfix.md)、
[干净候选部分组验收](2026-12-26-stage7-clean-candidate-partial.md)、
[7-H AArch64 机制验证](2026-12-22-stage7-7h-aarch64-mechanisms.md)；对应契约为
[CI 契约](../specs/2026-11-06-stage7-ci-evidence.md)、
[证据包契约](../specs/2026-11-08-stage7-evidence-package.md)、
[Cargo 材料契约](../specs/2026-11-08-stage7-cargo-materials.md) 与
[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)。后续由 lead 在最终
提交 `C` 按上述矩阵串行取证并保留失败记录，再由 docs-review/verifier 复核与登记评审
索引；未取得十组、smoke、制品复核、G6 基线与门槛前不推进 7-0/7-H 签署。
