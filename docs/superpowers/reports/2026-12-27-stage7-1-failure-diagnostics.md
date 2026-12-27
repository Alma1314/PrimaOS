---
id: report-stage7-1-failure-diagnostics-20261227
kind: report
authority: scoped-diagnostic-tooling-and-reproduction-procedure
status: host-tests-pass-qemu-not-run
lifecycle: historical
updated: 2026-12-27
---

# 7.1-A 整套与单项失败诊断：进度分类工具、历史失败样本与复现矩阵

## 结论与范围

本片交付 7.1-A 失败诊断的工具与流程：`scripts/stage7_1_diagnose.py` 从已保留日志中区分
**构建结束 / 进程启动 / 首字节 / 最后来宾事件 / 退出**五段进度，`scripts/test_stage7_1_diagnose.py`
覆盖分类规则（7 项宿主单测通过）；给出 lead 在**原套件、原期限（30s）、无插桩配置**下
串行复跑的精确命令、单项选择器补丁（需 lead 合入共享 `xtask/src/main.rs`）和修订对照规则。
**本片未运行 QEMU、完整套件或单项复现**；历史 E6 超时未由本片复现，原因仍标未知；
历史失败样本原样保留，不用任何诊断结果替换原结果。

## 基线与输入

- 提交基线 `fbcec8c`（父 `0fa3510`，代码与 `0fa3510` 相同；含 lead 登记的 7.1 完成目标口径
  与 [7.1-A 基线清单报告](2026-12-27-stage7-1-baseline-input-manifest.md)）。
- 本片新增 owned 文件：`scripts/stage7_1_diagnose.py`、`scripts/test_stage7_1_diagnose.py` 与
  本报告；未改共享文件、阶段表、索引或既有脚本。
- 分类依据来自 `xtask/src/qemu.rs` 的现有失败输出格式（`with_output`/超时错误里的
  `stdout:`/`stderr:` 段、`unexpected QEMU exit code: expected 33, got N`、来宾
  `PRIMA|v=1|seq=N|event=...` 与各标签行）和 `xtask/src/main.rs` 的
  `full-suite-errors.log` 块格式；未新增或放宽任何超时、期望或工具链设置。

## 实现或审查内容

`scripts/stage7_1_diagnose.py`（只读日志，不起 QEMU）：

- `classify <log>`：把一段日志拆为 `stdout:`/`stderr:` 段，输出
  `build_end`（cargo `Finished`/`Compiling` 行，`xtask` 全套错误文件内不出现）、
  `process_start`（超时/退出码证据或 `Running \`...\`` 行）、`first_byte`（首个非空输出行）、
  `last_guest_event`（首个/最后 `<TAG>|...` 行，解析 `seq=` 与 `event=`，计数）、
  `exit`（`host_timeout@Ns`、`nonzero_exit expected/actual`、`no_numeric_exit`、
  `spawn_failed`、`validation_failed`、`passed`、`unknown`）；支持
  `full-suite-errors.log` 的多块拆分（块首 `NAME: ... failed:`）。
- `ci-run <run-dir|result.json>`：读取 `scripts/ci.py` 的 `result.json`，逐步输出状态、
  退出码、耗时、`remaining_seconds_at_start`、日志/轨迹身份是否与记录一致，并分类日志；
  超时步附 `timeout_tail` 末尾。用于确认“无输出失败”是宿主超时、QEMU 自身 30s 超时还是
  组预算耗尽。
- 判定规则表：

| 观察 | 分类含义 | 不能推断 |
|---|---|---|
| `build_end` 缺席且 `process_start` 出现 | 失败发生在构建完成后的运行阶段 | 具体构建产物来源需由 `result.json.artifacts` 反查 |
| `process_start` 出现、`first_byte` 缺席 | QEMU 已启动并在等待，来宾未输出任何字节 | 不能区分内核前段死循环与串口未初始化 |
| `first_byte` 有但无 `<TAG>|` 事件 | 仅引导器（`INFO :`）输出，内核未到串口见证 | 不能定位内核具体停点 |
| 有来宾事件 | 记录最后 `seq`/`event`，可对照 `qemu::protocol` 期望顺序 | 事件之后卡在何处仍未知；多核停点需 `smp-diagnostics` 快照 |
| `exit=host_timeout@30s` | xtask 单轮门限触发，QEMU 被终止 | 非组预算 124 超时；两者不可混记 |

## 历史失败样本（保留原记录，原因未知）

| 样本 | 来源与范围 | 观察 | 结论 |
|---|---|---|---|
| E6 第二轮超时 | [Fuchsia 路由与 SMP 后继](2026-12-20-fuchsia-routes-smp.md)（2026-12-20）：`cargo xtask test` 退出 1，71/72 通过 | 仅 E6 第二轮 30 秒超时，stdout/stderr 为空，无来宾进度；临时单测入口沿用镜像锁、`check_stage5_linux_echo`、`ECHO_CASES` 的 E6、`build_images_for_echo` 与 `test_program_twice`，两轮通过，临时入口未保留 | 原失败未覆盖；空输出原因未确认，**保持未知** |
| V1 首轮 30 秒超时 | ignored `target/prima-os/full-suite-errors.log`（2026-12-26 18:34，之前未提交工作树的整套运行产物；[缺口审查](2026-12-26-stage7-gap-review.md)仅记“V1 首轮超时退出非零，独立复测通过”） | 本片 `classify` 输出：`V1: exit=host_timeout@30s build_end=False qemu_started=True first_byte=True guest_events=47 last_event=PRIMA:seq=31:preempt_ready stderr=0B` | 有完整来宾进度直到 `seq=31 preempt_ready` 后超时；产生该文件的精确代码状态与宿主负载未登记，根因未知，不作为当前候选结论 |
| E6 通过样本 | ignored `target/prima-os/E6.log`（2026-12-26 18:20）；`target/review-stage6-bios.log` 记 `PASS qemu bios E6 run=1/2` | 分类：`first_byte` 为引导器 `INFO :` 行，`guest_events>0`，首末为标准 `PRIMA:`/`FAULT` 见证 | 说明同机后续 E6 可完整运行；不证明历史偶发失败已修复 |

历史 E6 事件样本数为 1 个失败轮次（当次整套 72 轮中的 1 轮，无重复样本可统计频率）；
环境差异：该次运行前 Linux R3 参考程序在沙箱内返回 EPERM、获准在沙箱外执行后跑整套；未记录
宿主并发、QEMU 版本、内存压力或磁盘 I/O 状态，**无法据此断言成因**。后续未复现时按
“样本数 + 环境差异 + 原因未知”登记，不宣称已修复。

## 给 lead 的复现与对照矩阵（严格串行）

前置：`fbcec8c` 或最终干净候选 `C` 上 `git status --porcelain` 为空；导出
`PATH="$HOME/.elan/bin:/usr/lib/llvm-18/bin:$PATH"`；无其它 QEMU/xtask 持锁；每轮原始
日志与 `result.json` 留在 ignored `target/` 或 `/tmp/s71-diag/<时间>`，**不删除失败目录**。

| 步骤 | 配置（每次只变一个因素） | 精确命令 | 记录与判读 |
|---|---|---|---|
| A 原整套 | 原套件、原期限、无插桩 | `python3 -B scripts/ci.py bios --require-clean`（组内 4 步：smp-runtime、smp-stress、shootdown-probe、默认 `xtask test`；预算 2400s） | 每组完成后 `python3 -B scripts/stage7_1_diagnose.py ci-run target/ci/bios/<run-id>`；查看每步日志身份的 `log_ok` 与 `analysis` 五段。若默认 `xtask test` 步失败，保留该 run 目录与 `target/prima-os/full-suite-errors.log` 副本 |
| B 原单项 | 原套件同代码路径，只选 E6；原 30s、无插桩 | 先由 lead 合入下方 `test-echo` 补丁并提交；再串行 10 次：`rustup run nightly-2026-09-17 cargo run --locked -p xtask -- test-echo E6` | 每次保存输出到 `/tmp/s71-diag/e6-<i>.log`，逐次 `python3 -B scripts/stage7_1_diagnose.py classify /tmp/s71-diag/e6-<i>.log`；记录成功/超时轮数、每轮 `seconds`（`xtask` 输出未给耗时，以 `/usr/bin/time -f '%e' -o /tmp/s71-diag/e6-<i>.time` 或日志 mtime 记）与最后来宾事件。任一超时即保留并停止“偶发”统计，按 A/B 对照 |
| C 宿主并发对照 | 在 B 基础上只改宿主负载 | 同 B 命令，分别在：(1) 空闲宿主；(2) 与 `sudo` 无关的本地负载，如 `for i in $(seq 8); do (while :; do :; done) & done` 后运行并在结束时 `kill %1..%8`（记 `nproc` 与负载进程数）；(3) 仅改 `CARGO_BUILD_JOBS=14 PRIMA_MUSL_JOBS=14` 重编一次再运行 | 只记录分类差异（如 `first_byte`/`last_guest_event` 是否更早出现、是否超时）；这些是诊断变体，**不计入也不替换** A/B 原结果 |
| D 诊断开关对照 | 在 B 基础上只开既有诊断开关 | `PRIMA_QEMU_DEBUG_LOG=/tmp/s71-diag/qemu-debug.log rustup run nightly-2026-09-17 cargo run --locked -p xtask -- test-echo E6`（`qemu_args` 追加 `-d int,cpu_reset -D <path>`，见基线清单 `xtask.x86_64.debug_env`） | 仅用于定位停点；开关本身改变时序与 I/O，其结果**不得**替换原配置结果。也可在专门配置用 `cargo run -p xtask --features smp-diagnostics -- test-smp-diagnostics`（4 vCPU RAM 快照，非 E6 路径） |
| E 整套失败留档 | 任一步 A/B 失败 | 不重跑掩盖；从 `result.json` 记 `status/error/remaining_seconds_at_start/seconds`；复制 `full-suite-errors.log` 与对应 `target/prima-os/<name>.log` 到 `/tmp/s71-diag/`；对每个块运行 `classify` | 在报告中登记首发失败块、五段进度、是否复现、样本数与未覆盖项 |

**纪律**：原配置未通过时保留失败；只有原期限（30s）和无插桩结果可进入对照结论；不得延长
超时、只选成功轮次，或用诊断开关/并发变体/单项替代整套；未复现时写“样本数 N，原因未知”，
不得写“已修复”。历史 E6 的临时单测入口不重建；单项选择只用合入的 `test-echo`（复用
`image::ECHO_CASES`、`build_images_for_echo`、`test_program_twice`，与整套同一代码路径，
不另写期望）。

### 需 lead 合入的 `xtask/src/main.rs` 选择器（共享文件，本片未改）

在 `"test-net"` 分支（约 `xtask/src/main.rs:376`）之后、`"test-process"`（约 385）之前插入；
并在 `usage()` 字符串（约 2376/2410）追加 `test-echo [E1..E6]`，其余不改：

```rust
        // 7.1-A 诊断单项选择：按名只跑 ECHO_CASES 中的正式用例，复用原构建与两轮校验。
        "test-echo" => {
            let name = match rest.as_slice() {
                [name] => name.as_str(),
                _ => return Err(usage()),
            };
            let case = image::ECHO_CASES
                .iter()
                .find(|case| case.name == name)
                .ok_or_else(usage)?;
            image::build_images_for_echo(case.args)
                .and_then(|images| test_program_twice(images, case.name, case.stdout))
        }
```

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_stage7_1_diagnose.py'` | 本次实跑 | 退出 0；`Ran 7 tests ... OK`（含真实历史 V1 失败文件与 E6.log 的分类断言） | host 单测 |
| `python3 -B scripts/stage7_1_diagnose.py classify target/prima-os/full-suite-errors.log` | 本次实跑 | 退出 0；`V1: exit=host_timeout@30s build_end=False qemu_started=True first_byte=True guest_events=47 last_event=PRIMA:seq=31:preempt_ready stderr=0B` | 历史失败分类 |
| `python3 -B scripts/stage7_1_diagnose.py classify target/prima-os/E6.log` | 本次实跑 | 退出 0；`first_byte` 为 `INFO : Framebuffer info...`，60 条来宾标签行，含 `PRIMA:seq=1:boot_start` 起的事件 | 历史通过样本 |
| `python3 -B scripts/stage7_1_manifest.py verify target/ci/stage7-1/baseline-manifest-0fa3510.json --skip-source`（带 `PRIMA_QEMU_AARCH64`） | 本次实跑（`fbcec8c` 工作树） | 退出 0；`PASS stage7-1-manifest ...`，基线输入/计划未因 `fbcec8c` 变化 | 基线清单复核 |
| A–E 复现矩阵（含 `ci.py bios`、`test-echo`、并发/诊断开关） | 未运行（QEMU 由 lead 串行） | `target/ci/` 当前无 `bios` 运行目录 | 未跑 |

## 失败、反例与限制

1. 本片只做只读分析与宿主单测；未运行任何 QEMU、整套、单项或并发变体。E6 历史超时在
   本片样本数为 0 次复现尝试，根因仍未知；单测只验证分类规则对历史文本的判定。
2. `test-echo` 选择器须由 lead 合入 `xtask/src/main.rs` 后 B/C/D 才能执行；合入前不存在
   正式单项入口（历史临时单测入口未保留，本片不重建）。
3. `full-suite-errors.log` 来自 2026-12-26 未登记代码状态的工作树运行，不能归属到
   `0fa3510`/`fbcec8c`；本片只用它验证分类工具与保留失败，未把它算作候选证据。
4. 分类基于文本标记，无逐行时间戳：只能判定顺序停点，不能给出各阶段耗时；多核停点需要
   单独的 `smp-diagnostics` 配置，不属 E6 单核 BIOS 路径。
5. 历史 2026-12-20 E6 事件的宿主并发、QEMU 版本与 I/O 状态没有原始记录，环境差异只能
   按报告文字登记；后续 A–E 运行需由 lead 记录 `environment`（`result.json` 已含工具版本
   与 CPU 型号）。
6. 诊断开关 `PRIMA_QEMU_DEBUG_LOG` 会在 QEMU 参数中追加 `-d int,cpu_reset -D`，改变
   运行时序；并发变体改变宿主调度。两者均只作定位，不替换原配置结果。

## 阶段/profile 影响

仅新增诊断脚本、宿主单测与本报告；不改 OS 机制、ABI、profile、白名单、预算、时限或阶段
退出条件。阶段 7 九轨仍 0/9，7.1 仍为提案；本片不勾选任何退出条件，不替代组织级独立复核。
新报告需由 docs-review/lead 登记 `docs/superpowers/reports/README.md` 并重建 catalog。

## 后继关系

承接 [7.1-A 基线清单](2026-12-27-stage7-1-baseline-input-manifest.md) 的固定输入与
[7.1 联合回归计划](../plans/2026-12-21-stage7-1-consolidation.md) §7.1-A；历史失败来源为
[Fuchsia 路由与 SMP 后继](2026-12-20-fuchsia-routes-smp.md) 与
[九轨缺口审查](2026-12-26-stage7-gap-review.md)。lead 执行 A–E 后按实际结果补登报告，不
预填通过结论。
