---
id: report-stage7-1-baseline-input-manifest-20261227
kind: report
authority: scoped-baseline-input-manifest
status: host-tests-pass-baseline-recorded
lifecycle: historical
updated: 2026-12-27
---

# 7.1-A 固定输入与运行清单：基线 `0fa3510` 工作树记录

## 结论与范围

本片交付 7.1-A 固定输入运行清单：可执行脚本 `scripts/stage7_1_manifest.py`、宿主单测
`scripts/test_stage7_1_manifest.py` 与基线 `0fa3510` 工作树的清单记录。清单记录提交与工作树
差异（含待提交 docs）、工具链、feature、镜像与输入哈希、CPU 数、QEMU 参数、磁盘初态、
参考端与超时；默认 BIOS、专用探针、Linux 参考、AArch64 分行，宿主/静态工具单列一行。
**本片只跑宿主 Python 单测与清单收集/复核，未运行 QEMU、完整 CI、Lean 或远端 Actions；
不勾选阶段 7、7.1 或任何九轨退出条件。**

## 基线与输入

- 基线提交 `0fa3510087fb25014a4df8369eaea861058bff5b`（subject
  `docs(stage7): 记录九轨分项签署并将剩余缺口纳入阶段 7.1 复验计划`）。开工时工作树含 lead
  尚未提交的两项 docs 修改与本人两项新增未跟踪脚本，**原样记录，不清理**：
  `M docs/authority/implementation-stages.md`、`M docs/catalog.json`、
  `?? scripts/stage7_1_manifest.py`、`?? scripts/test_stage7_1_manifest.py`。
  `git diff --binary HEAD` SHA-256 `df43ea253b083023b6346b91d941d8c8d8380b23d95428034eb3d3af86d20f31`
  （diffstat：2 files changed, 69 insertions(+), 8 deletions(-)）；源文件摘要
  `files_sha256=5d5af9a85d797f5e599bd450f43b9c0b6aad625af6fd010081b6749e3a21b1b4`
  （`ci.source_identity` 覆盖已跟踪文件与未跟踪非忽略文件，因此含本片两个新脚本；提交本身
  不含它们）。
- 宿主与工具链（清单 `environment`，PATH 前置 `$HOME/.elan/bin:/usr/lib/llvm-18/bin`，
  `PRIMA_QEMU_AARCH64=/tmp/rev7-a64/usr/bin/qemu-system-aarch64`）：8 vCPU
  (AMD Ryzen 5 3500U)、Linux 7.0.0-56-generic x86_64 glibc 2.39、Python 3.12.3；
  rustup 1.29.4、rustc/cargo 1.100.0-nightly (2026-09-16)（`nightly-2026-09-17`）、
  clang/llvm-ar 18.1.3、cc 13.3.0；`qemu-system-x86_64` 8.2.2 (Debian
  `1:8.2.2+ds-0ubuntu1.18`) 位于 `~/.local/bin`、`qemu-system-aarch64` 8.2.2 (Debian
  `1:8.2.2+ds-0ubuntu1.20`) 位于 `/tmp/rev7-a64/usr/bin`（sha256
  `57ecc59345c309fc22e6b9f8cc3c6762203aa54bf79ac2b4309a37b53abaa56a` /
  `b488eab6024f00b2485256042f7d817732b8fc280f8d0a01b8728cb604699ad5`）；elan 4.2.4、
  git 2.43.0、make 4.3、objdump 2.42。
- 锁定工具链与输入：`rust-toolchain.toml`（channel `nightly-2026-09-17`，profile minimal，
  components `rust-src,llvm-tools-preview,rustfmt,clippy`，targets
  `x86_64-unknown-none,x86_64-unknown-uefi`）；`lean/refinement/toolchain.lock.json`
  （Lean `leanprover/lean4:v4.36.0`、Rust `nightly-2026-11-25`、Aeneas release
  `nightly-2026.12.23-6aaefc2`，charon rev
  `bea3fcc27f625ee05ffe2a1acd1d761e8d2f32b9`）；`scripts/ci-inputs.lock.json` sha256
  `01b8d59b94c5e8b47223f855b6dc2133a2455e6db3dd5131afe0d6b6ff671284`；musl 快照锁 sha256
  `cbc1c0f641f42aff96af29d7952bf2d6056e445c5a38d24a24b9716a5408f441`（commit
  `0784374d...`，license sha256 `f9bc4423...`）；
  sbase commit `c546c3a5724c81cee9a11d816a38ccdf17472129`；busybox ELF sha256
  `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`；Linux 参考 deb
  sha512 `aac8e72f...`、vmlinuz sha256 `cee36e261749483e951c8229eb1aeeb768af6c28f493421a52b3916885ce913f`。
  `ci.input_identity` 对 11 组全部成功（`aarch64` 需 `PRIMA_QEMU_AARCH64`）。

## 实现或审查内容

新增 `scripts/stage7_1_manifest.py`（schema 1，kind `stage7-1-baseline-manifest`）：

- **复用正式选择逻辑，不另写预期**：每组命令/feature/env/cwd 直接取 `ci.commands(group)`，
  预算取 `ci.BUDGETS`，镜像组标记取 `ci.IMAGE_GROUPS`，输入身份取 `ci.input_identity(group)`，
  工具版本取 `ci.tool_identity(ci.environment(root))`，源摘要取 `ci.source_identity(root)`，
  G6 基线命令取 `bench_baseline.planned_commands`（N1、I1、G5、C1、L1 及 gate 类
  `PRIMA_GATE_CASE`、L1 `PRIMA_LINUX_ELF` 与期望日志名）。
- **QEMU 参数、超时与 BIOS 用例来自 xtask 源码锚点**：`xtask/src/qemu.rs` 的
  `qemu_args`/`qemu_args_smp`/`qemu_args_sched`、`Duration` 常量（`TEST_TIMEOUT=30`、
  `RECOVERY_TIMEOUT=60`、`SMP_STRESS_TIMEOUT=180`、`LINUX_TIMEOUT=120`）、退出码
  `SUCCESS_EXIT_CODE=33`/`PANIC_EXIT_CODE=35`、`BLK_TEST_SECTORS=32768`、诊断开关
  `PRIMA_QEMU_DEBUG_LOG`（`-d int,cpu_reset -D <path>`）；`xtask/src/aarch64.rs` 的
  `run_qemu_once` 参数、`TIMEOUT=30`、`TARGET`、`DONE_OK=A64DONE|fail=0`；`xtask/src/image.rs`
  的 `ECHO_CASES` E1–E6（E6 argv `echo -- -n`，stdout `-- -n\n`）。锚点或冻结 token 缺失时
  收集失败而非静默跳过（有单测）。
- **子命令**：`collect [--root] [--out] [--stamp] [--no-host]` 生成 JSON；`verify` 复核源
  身份、锁定输入、组计划、xtask 常量与 Linux 参考文件摘要；`compare A B` 输出变化段并在
  漂移时退出 1（供 7.1-D 候选差异登记）。

清单记录项：`source`（revision/subject/dirty/status/diff_sha256/diff_stat/files_sha256）、
`environment`（PATH、工具版本、CPU 型号/数、平台、清除的 selector 列表、toolchain、jobs）、
`locked`、`inputs`（逐组）、`groups`（逐组 budget/步骤）、`xtask`（QEMU 参数/超时/用例）、
`rows`（default_bios、dedicated_probes、host_static、linux_reference 含 G6 与参考文件、
aarch64）、`disks`（`prima-os-bios/uefi/ramdisk.img`、`blk-data.img`、`iommu-peer.img` 及
`target/prima-os/storage/` 目录项）、`artifacts`（`ci.outputs` 扫描的 158 个镜像/ELF 大小与
sha256）、`qemu_binaries`。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_stage7_1_manifest.py'` | 本次实跑（工作树） | 退出 0；`Ran 8 tests ... OK` | host 单测 |
| `python3 -B scripts/stage7_1_manifest.py collect --stamp 2026-12-27T00:00:00Z --out target/ci/stage7-1/baseline-manifest-0fa3510.json` | 本次实跑 | 退出 0；输出 sha256 `d7bbc8e3bf238f82de9a2d102520f98734dca942d7290afa520b299a0caa82df`（ignored `target/`） | 基线清单 |
| `python3 -B scripts/stage7_1_manifest.py verify target/ci/stage7-1/baseline-manifest-0fa3510.json` | 本次实跑（写入本报告之前） | 退出 0；`PASS stage7-1-manifest revision=0fa3510087fb25014a4df8369eaea861058bff5b files=5d5af9a8... dirty=True` | 清单复核 |
| 同上 `verify --skip-source`（写入本报告之后） | 本次实跑 | 退出 0；源摘要差异仅来自新增本报告（见限制 7），inputs/locked/groups/xtask 不变 | 输入/计划复核 |
| QEMU、完整 CI、Lean、远端 Actions | 未运行 | — | — |

**清单矩阵节选**（完整值见 ignored JSON；本表只列组预算/步数，命令正文以 `ci.commands` 为准）：

| 行 | 组（预算 s/步数） | 输入身份 | 备注 |
|---|---|---|---|
| 默认 BIOS | `bios` 2400/4（smp-runtime、smp-stress、shootdown-probe、默认 `xtask test`） | musl+sbase 已核 | 默认 QEMU：`-machine pc-i440fx-8.2 -accel tcg,thread=single -cpu qemu64 -smp 1 -m 128M -display none -monitor none -serial stdio -no-reboot -nic none -device isa-debug-exit,iobase=0xf4,iosize=0x04 -drive format=raw,file=<img> -boot order=c,strict=on`；SMP 变体替换 `-smp`，调度/压力变体替换为 `tcg,thread=multi`；门限 TEST 30s / SMP_STRESS 180s / RECOVERY 60s / LINUX 120s；退出码 33 通过、35 panic |
| 专用探针 | `gate` 1200/9、`gate-audit` 1200/7、`domains` 3600/17、`smoke` 600/2 | musl+sbase 已核 | 9 个 gate 配置（无 selector、G2、G2-death、G3、G4、G5、N1、I1、C1）与 7 个审计站点由 `ci.commands` 给出；smoke 在十组证据包之外 |
| 宿主/静态 | `host` 900/9、`lint` 900/3、`docs` 300/3、`formal` 3600/23 | formal 的 Aeneas/Charon 与依赖 rev、`target/aeneas` 二进制已核 | Lean v4.36.0、Rust nightly-2026-11-25；`LEAN_NUM_THREADS` 由 CI 环境控制，本机未设 |
| Linux 参考 | `linux` 1800/8 | busybox ELF 与 Linux deb/vmlinuz 已核 | `PRIMA_LINUX_ELF=<root>/target/ci-inputs/busybox/usr/bin/busybox`；参考端文件见下；G6 L1 参考日志 `target/prima-os/S7LIBOS-reference.log` |
| AArch64 | `aarch64` 900/3（check、lint、`xtask test --arch aarch64`） | QEMU 路径与 sha256 已绑定 | `-machine virt,gic-version=2 -cpu cortex-a53 -smp 1 -m 256M -display none -nic none -serial stdio -monitor none -no-reboot -semihosting-config enable=on,target=native -kernel <kernel>`，超时 30s；半主机退出码 1 为已知行为，判决看 `A64DONE|fail=0` 与 61 行参考流 |

**磁盘初态与参考样本**（本次记录，全部位于 ignored `target/`）：

| 文件 | 大小 | sha256（前 16 位） |
|---|---|---|
| `target/prima-os/prima-os-bios.img` | 6,784,000 | `bbe7d55eb254f869` |
| `target/prima-os/prima-os-uefi.img` | 6,356,992 | `7b52bee01999cd07` |
| `target/prima-os/prima-os-ramdisk.img` | 1,182,488 | `ad3dcbf9b4f5d820` |
| `target/prima-os/blk-data.img`（DRV-0，每次 blk 运行重建） | 16,777,216 | `eb8ec8d844db8057` |
| `target/prima-os/iommu-peer.img` | 69,632 | `e17f55219fa63e63` |
| `target/prima-os/storage/`（48 项：14 个 `.img` 与 34 个 `.log`，每轮重建） | — | 清单逐项记录 |
| `target/linux-ref/linux-image-6.8.0-31-generic_6.8.0-31.31_amd64.deb` | 14,687,796 | `fd2ed023c84163e6` |
| `target/linux-ref/unpack/boot/vmlinuz-6.8.0-31-generic` | 14,928,264 | `cee36e261749483e` |
| `target/linux-ref/stage6-initramfs.cpio.gz` | 1,479,301 | `4f1a792be0cfb426` |
| `target/linux-ref/libos-bench-initramfs.cpio.gz` | 1,108,486 | `2b6ce032e91e581c` |
| `target/linux-ref/stage6-reference.log` | 4,202 | `95fe01194fd07bf7` |
| `target/linux-ref/libos-bench-reference.log` | 5,372 | `e0c11263453742b0` |
| `target/prima-os/aarch64-target/aarch64-unknown-none-softfloat/release/prima-aarch64-kernel` | 213,904 | `ba99a909651db99e` |
| 同上 `prima-aarch64-probe` | 69,608 | `7b6d58565722ea44` |

`artifacts` 共 158 项（各探针子目录镜像与 stage5–7 ELF），摘要见清单；它们是本次收集前的
既有构建输出，**不证明**由 `0fa3510` 重新构建，候选复建后须重新核对。

## 失败、反例与限制

1. 基线工作树为 dirty（lead 待提交的两项 docs 修改 + 本片两个未跟踪新脚本），清单按原样
   记录；未替 lead 清理或提交。`files_sha256` 包含未跟踪脚本，候选 `C` 提交后的摘要会不同。
2. 本机默认 PATH 不含 `elan`/`llvm-ar`（位于 `$HOME/.elan/bin`、`/usr/lib/llvm-18/bin`），
   且无 `qemu-system-aarch64`；未设 `PRIMA_QEMU_AARCH64` 时 `inputs.aarch64` 如实记录
   `ValueError` 而非推断通过（有单测覆盖“错误不被静默当成哈希”）。正式远端 CI 由工作流
   安装 `qemu-system-arm`，与本机路径不同。
3. QEMU 参数/超时/ECHO_CASES 通过源码锚点解析；xtask 源码重构导致锚点失配时收集失败
   （单测 `test_missing_anchor_raises_instead_of_guessing`），需更新脚本后再记录。
4. 清单命令中的 `PRIMA_LINUX_ELF` 与部分路径为收集时仓库根的绝对路径（`ci.commands` 行为）；
   跨主机复核只比较锁定哈希字段，不比较绝对路径。
5. 本片未运行任何 QEMU/CI/Lean；`target/ci/stage7-1/*.json` 位于 ignored `target/`，报告只
   嵌摘要哈希。
6. 新宿主单测尚未加入 `scripts/ci.py` host 组（该组 9 步与预算 900s 属冻结计划，且 R8 报告
   按 9 步登记）；是否纳入由 lead 决定，本片不改 CI 步数。
7. `files_sha256` 是收集时刻的工作树快照；本报告在清单收集后写入，因此对当前工作树重跑
   完整 `verify` 会报 `source.files_sha256`/`source.status` 差异（仅新增本报告）。核对
   固定输入与计划用 `verify --skip-source`；需要包含报告的新快照时重新 `collect`。

## 7.1 交付层目标与本清单的对应

按 lead 补充（对应 [交付与维护计划](../plans/2026-12-25-delivery-platform.md) §18、
[综合路线图](../plans/2026-12-21-post-stage7-roadmap.md)「阶段 7.1 联合回归与交付基线」、
[任务拆分与联合验收](../plans/2026-12-25-roadmap-execution.md) 7.1 行与 18A）：

- 7.1 对应候选版本 0.1「开发者预览」；交付范围为「阶段 7.1 准备可复建设备与输入清单，
  8 起演练发布」；最小复验为从锁定输入重建镜像并重放联合回归。版本号只用于讨论，与
  Cargo 包版本、磁盘格式和 ABI 版本独立，正式命名、发布渠道、支持时长与维护责任另裁决，
  本片不自行冻结。
- 本清单已覆盖可复建设备与输入：锁定工具链/输入哈希（`locked`、`inputs`）、镜像与磁盘
  初态（`artifacts`、`disks`）、参考样本（`rows.linux_reference.state`）、回归命令与预算
  （`groups`、`rows`）及 QEMU 参数/超时/诊断开关（`xtask`）。重建清单、初始授权清单、
  失败复现步骤与诊断记录、版本 0.1 材料在后续 7.1-D 报告中补齐。
- 第一轮联合场景须核对相同构建输入能否复跑；只能分镜像完成时保留组合缺口，不增加应用
  或设备范围；Haiku/seL4/Genode 等架构借鉴提案只作参考，不新增 7.1 实验、范围或退出门槛。

## 阶段/profile 影响

仅新增清单脚本、宿主单测与本报告；不改变 OS 机制、ABI、profile、白名单、预算、QEMU
门限或阶段退出条件。阶段 7 九轨仍 0/9，7.1 仍为提案；交接门与组织级独立复核未做。新报告
需由 docs-review/lead 登记 `docs/superpowers/reports/README.md` 并重建 catalog 后
`docs.py check` 才通过。

## 后继关系

为 7.1-A 失败诊断、7.1-R 对照与 7.1-D 候选/交接提供基线固定输入；对应计划为
[7.1 联合回归计划](../plans/2026-12-21-stage7-1-consolidation.md) §7.1-A 与
[阶段跟踪表](../../authority/implementation-stages.md)「合并后的完成目标」。
