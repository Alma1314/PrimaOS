---
id: report-stage7-1-handoff-package-20261227
kind: report
authority: scoped-handoff-preparation-and-check-tooling
status: handoff-material-prepared-qemu-not-run
lifecycle: historical
updated: 2026-12-27
---

# 7.1-D 交接材料与复建清单：版本 0.1「开发者预览」准备

## 结论与范围

本片制作 7.1-D 交接材料与复建清单（可复建镜像与重建清单、初始授权清单、磁盘与参考样本、
失败复现步骤与诊断记录、回归命令与已知限制、版本 0.1「开发者预览」材料），交付交接核对
工具 `scripts/stage7_1_handoff.py` 与宿主单测 `scripts/test_stage7_1_handoff.py`（7 项通过，
覆盖 R8 十组+smoke、schema v2 证据包、Cargo 材料包、G6 资格规则）。**本片未运行 QEMU、
完整 CI、Lean 或远端 Actions，未在最终候选 `C` 上执行交接核对；不勾选阶段 7、7.1 或任何
九轨退出条件，不冻结版本命名/发布渠道/支持时长，不声明正式基线或数值门槛。** 交接门与
组织级独立复核由项目所有者另做。

## 基线与输入

- 代码提交 `a485f9b`（父 `fbcec8c`、`0fa3510`）：`test-echo` 单项选择器已由 lead 合入
  `xtask/src/main.rs`，诊断脚本与
  [7.1-A 基线清单](2026-12-27-stage7-1-baseline-input-manifest.md)、
  [失败诊断](2026-12-27-stage7-1-failure-diagnostics.md) 已提交并登记。
- 基线固定输入以 `target/ci/stage7-1/baseline-manifest-0fa3510.json`（sha256
  `d7bbc8e3bf238f82de9a2d102520f98734dca942d7290afa520b299a0caa82df`）为准：锁定工具链
  （Rust `nightly-2026-09-17`，Lean `leanprover/lean4:v4.36.0` / Rust `nightly-2026-11-25` /
  Aeneas `nightly-2026.12.23-6aaefc2`）、输入锁（`scripts/ci-inputs.lock.json` sha256
  `01b8d59b...`、musl 快照锁 sha256 `cbc1c0f6...`、sbase commit `c546c3a5...`、busybox ELF
  sha256 `dbac288c...`、Linux 参考 deb sha512 `aac8e72f...`/vmlinuz sha256 `cee36e26...`）。
  `a485f9b` 只新增 `main.rs` 选择器与已登记脚本/报告/目录，`verify --skip-source` 仍退出 0，
  基线输入与计划未变。
- 本片新增 owned 文件仅 `scripts/stage7_1_handoff.py`、`scripts/test_stage7_1_handoff.py`
  与本报告。验证时共享工作树含其它成员未提交的 `arch/x86_64/kernel/src/iommu.rs`、
  `lean/Checks/Incarnation.lean`、`scripts/check_handle_refinement.py`，本片宿主单测只跑
  Python 且使用临时 Git 夹具，不依赖这些文件；未触碰它们。

## 交接材料

### 1. 可复建镜像与重建清单

- 输入与工具链：见基线清单 `locked`/`inputs`/`qemu_binaries`；PATH 前置
  `$HOME/.elan/bin:/usr/lib/llvm-18/bin`，`PRIMA_QEMU_AARCH64=/tmp/rev7-a64/usr/bin/qemu-system-aarch64`
  （sha256 `b488eab6...`；或由 CI 安装 `qemu-system-arm`），`LEAN_NUM_THREADS=2`。
- 重建与验收矩阵：按 [R8 候选矩阵](2026-12-27-stage7-r8-candidate-execution.md)十组
  （`host`、`lint`、`docs`、`linux`、`gate`、`gate-audit`、`bios`、`domains`、`formal`、
  `aarch64`）加包外 `smoke`，严格串行；缺输入用 `python3 -B scripts/ci.py <group> --prepare
  --require-clean`（仅准备步联网），已备输入用 `--require-clean`。每组完成后立即按其脚本
  反查 `result.json` 的 `source`/`log_identity`/`traces` 与 `artifacts` 磁盘摘要。
- 可复建镜像与制品身份：默认 BIOS/UEFI/ramdisk、各探针子目录镜像、AArch64 内核与探针、磁盘
  初态均记录在基线清单 `artifacts`（158 项）与 `disks`；AArch64 内核/探针摘要
  `ba99a909651db99e...` / `7b6d58565722ea44...` 需在候选重建后重新核对（cargo 未重链接时
  手工 `sha256sum` 并写入签署材料）。两套干净环境重建比对制品与逐项解释非确定性属阶段 8
  演练（[交付与维护计划](../plans/2026-12-25-delivery-platform.md) §18）；7.1-D 最小复验是
  从锁定输入重建镜像并重放联合回归。

### 2. 初始授权清单（来源：`arch/x86_64/kernel/src/bootstrap.rs`，`a485f9b`）

| 初始根对象 | 物理槽/句柄 | 权限集（const 名） | 对象 ID |
|---|---|---|---|
| Image Segment | 槽 1，generation 1（`IMAGE_CAP_SLOT`，`IMAGE_CAP_HANDLE`） | `IMAGE_RIGHTS` = {Derive, SegMapR, SegMapX, SegDestroy} | `IMAGE_SEGMENT_ID = 1` |
| Namespace | 槽 2，generation 1（`NAMESPACE_CAP_SLOT`，`NAMESPACE_CAP_HANDLE`） | `NAMESPACE_RIGHTS` = {Derive, NsResolve, NsBind, NsUnbind, NsMount, NsUnmount, NsDestroy} | `INIT_NAMESPACE_ID = 1` |
| Init Task | 槽 3，generation 1（`TASK_CAP_SLOT`，`TASK_CAP_HANDLE`） | `TASK_RIGHTS` = {Derive, TaskSend, TaskManageVSpace, TaskDestroy} | `INIT_TASK_ID = 1` |

- `INITIAL_CAPABILITY_COUNT = 3`；`MANAGER_TASK_RIGHTS` = {Derive, TaskSend,
  TaskManageVSpace, TaskDestroy}（`task_create` 产物根 cap）；`GROUP_ROOT_RIGHTS` =
  {Derive, GroupJoin, GroupDestroy}；`PLATFORM_TASK_RIGHTS` = {Derive, TaskManageVSpace}
  （平台区域映射）。
- 来宾见证：默认 BIOS 启动 `PRIMA|v=1|seq=9|event=bootstrap_ready` 的 `data=` 记录
  `caps=3;image_cap=0x100000001;namespace_cap=0x100000002;task_cap=0x100000003;...` 与三组
  rights 名，可对照 `target/prima-os/<name>.log`；服务进程/驱动的授权表、各镜像新增根与
  保留资源、删声明负例属 **7.1-B**（阶段跟踪表 7.1-B 行），不在本片登记。
- 数值容量常量（元数据槽、域配额、追加历史）属 7.1-R R1 范围，不在此清单冻结。

### 3. 磁盘与参考样本

| 样本 | 位置（ignored `target/`） | 初始/生成方式 | 摘要或核对 |
|---|---|---|---|
| 冻结数据盘（DRV-0） | `prima-os/blk-data.img` | 32,768 扇区 × 512 B，`blk_sector_byte` 模式，每次 blk 运行重建 | 清单 `disks`（sha256 `eb8ec8d8...`） |
| 存储测试盘 | `prima-os/storage/disk-{1,2}-{0..4}.img`、`invalid-{1,2}.img`、`readonly-{1,2}.img` | `prima_initgen::rootfs::disk_test_image(mode)` 每轮重新播种；`FSR3\|` 期望行见 `xtask/src/qemu.rs::test_storage` | 清单 `disks.storage_dir`（48 项）与 `artifacts` |
| 磁盘启动盘 | `prima-os/boot-disk/system-{1,2}.img` | `test-boot-disk` 跨启动写入/重打开样本 | 清单 `artifacts` |
| IOMMU 对等盘 | `prima-os/iommu-peer.img` | 探针夹具 | 清单 `disks`（sha256 `e17f5521...`） |
| Linux 参考内核 | `linux-ref/linux-image-6.8.0-31-generic_6.8.0-31.31_amd64.deb`、`unpack/boot/vmlinuz-6.8.0-31-generic` | 锁定下载与解包，D12 busybox ELF 锁定 | deb sha512 `aac8e72f...`、vmlinuz sha256 `cee36e26...` |
| 参考 initramfs 与日志 | `linux-ref/stage6-initramfs.cpio.gz`、`libos-bench-initramfs.cpio.gz`、`stage6-reference.log`、`libos-bench-reference.log` | 参考 guest 生成，供 Linux 差分与 G6 L1 参考侧 | 清单 `rows.linux_reference.state.files` |
| G6 参考侧 | — | N1/I1/G5/C1 走 `PRIMA_GATE_CASE`；L1 参考日志 `target/prima-os/S7LIBOS-reference.log` 只报 cycles | 清单 `rows.linux_reference.state.g6.commands` |

### 4. 失败复现步骤与诊断记录

见 [7.1-A 失败诊断报告](2026-12-27-stage7-1-failure-diagnostics.md)：`scripts/stage7_1_diagnose.py`
`classify`/`ci-run` 五段进度分类；历史 E6（2026-12-20，71/72，第二轮 30s 超时空输出，原因
未知）与 V1（`full-suite-errors.log`，超时前止于 `PRIMA seq=31 preempt_ready`）保留；A–E
串行复现矩阵（原整套 `ci.py bios --require-clean`、E6 单项 `test-echo E6` 10 次、宿主并发
变体、`PRIMA_QEMU_DEBUG_LOG` 诊断开关、失败留档）。纪律：原期限 30s 不改、不选成功轮、
不用诊断/并发结果替换原结果、保留失败目录；未复现记样本数与原因未知。

### 5. 回归命令、交接核对与已知限制

- 完整回归：R8 矩阵的 `python3 -B scripts/ci.py <group> --require-clean`（十组+smoke）→
  证据包 `package_evidence.py --repo . --revision $C --evidence-root ... --output ...` 与
  `--verify` → Cargo 材料包 `package_cargo_materials.py --output ...` 与 `--verify` →
  G6 本地冒烟 `python3 -B scripts/bench_baseline.py --runs 5 --require-clean --out target/ci/g6`。
- 交接核对（本片新增，读工件、不跑 QEMU）：先在干净候选 `C` 收集清单，再运行：

```sh
python3 -B scripts/stage7_1_manifest.py collect --out target/ci/stage7-1/manifest-$C.json
python3 -B scripts/stage7_1_handoff.py check --repo . --candidate "$C" \
  --candidate-manifest target/ci/stage7-1/manifest-$C.json \
  --baseline-manifest target/ci/stage7-1/baseline-manifest-0fa3510.json \
  --ci-root target/ci \
  --evidence-package target/gapfix-evidence/$C/prima-source-evidence-$C.tar.gz \
  --cargo-package target/gapfix-evidence/$C/prima-cargo-materials-$C.tar.gz \
  --g6-manifest target/ci/g6/manifest.json
```

  工具逐组选择唯一 `status=passed`、`revision=C`、`dirty=false` 的运行目录（多通过运行须
  `--select group=<run-id>`），核对步骤日志/轨迹身份、镜像组非空制品身份、十组（含 smoke）
  的 `source.files_sha256` 一致，并保留各组失败运行计数与首错；证据包要求 schema v2、十组、
  `images=0`/`image_release_eligible=false`/`binary_images_included=false`；Cargo 材料包核对
  源提交、`notice_text_gaps` 计数与两标志为 false；G6 核对 N1/I1/G5/C1/L1、每命令两轮、每类
  ≥5 次通过、`runner_clean_claimed=false`，`baseline_eligible=true` 默认判失败（仅
  `--allow-ci-runner-baseline` 供人工 CI runner 复核），报告恒记
  `formal_baseline_claimed=false`、`thresholds_frozen=false`。
- 已知限制：本机 `baseline_eligible` 必为 false（缺 GitHub `ImageVersion`）；2/4 vCPU 基线
  不可采集（需 7-B 方法与 G6 修订）；`PRIMA_QEMU_AARCH64` 缺省时 aarch64 输入报错；`target/`
  现有制品是既有构建输出，非候选重建证明；未运行组（远端 Actions、完整 BIOS 十组在当前
  候选上）保持未跑登记。

### 6. 版本 0.1「开发者预览」材料（不冻结命名/渠道/时长）

- 对应关系：7.1 对应候选版本 0.1「开发者预览」；交付范围为「阶段 7.1 准备可复建设备与输入
  清单，8 起演练发布」；最小复验为从锁定输入重建镜像并重放联合回归（交付与维护计划 §18、
  综合路线图「阶段 7.1 联合回归与交付基线」、任务拆分与联合验收 7.1 行/18A）。
- 版本号与 Cargo 包版本、磁盘格式、ABI 版本独立；正式命名、发布渠道、支持时长、维护责任
  另行裁决。发布物清单要求（镜像、救援介质、SDK、摘要/签名、SBOM、许可证与 NOTICE、支持
  矩阵、已知问题、回滚说明）在阶段 8 起演练；本版证据包的 `pending_binary_materials`
  如实保留二进制组件/NOTICE、外部对应源码与构建材料、镜像字节绑定三项未完成。
- 第一阶段联合场景须先核对相同构建输入能否复跑；只能分镜像完成时保留组合缺口，不扩大
  应用/设备范围；Haiku/seL4/Genode 架构借鉴只作对照，不新增 7.1 实验、范围或退出门槛。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `python3 -B -m unittest discover -s scripts -p 'test_stage7_1_handoff.py'` | 本次实跑 | 退出 0；`Ran 7 tests ... OK`（合成十组+smoke、缺失/多通过/篡改/制品缺失、schema v2 包构建与核对、G6 资格正反例、CLI 退出码） | host 单测 |
| `python3 -B scripts/stage7_1_manifest.py verify target/ci/stage7-1/baseline-manifest-0fa3510.json --skip-source`（`a485f9b` 工作树，带 `PRIMA_QEMU_AARCH64`） | 本次实跑 | 退出 0；基线输入与计划未因 `a485f9b` 变化 | 清单复核 |
| R8 十组+smoke、证据包/Cargo 包构建、G6 采集、`stage7_1_handoff.py check` 实跑 | 未运行（QEMU/候选由 lead 串行） | `target/ci` 目前无 `revision=a485f9b` 的通过运行；工具会如实报 missing | 未跑 |

## 失败、反例与限制

1. 交接核对工具只做本地工件校验；未在最终候选 `C` 上实跑，`target/ci` 现有运行来自更早
   提交/工作树，不构成候选证据。单测覆盖：缺组、同组多通过未 `--select`、日志身份不符、
   镜像组缺制品身份、十组源摘要不一致、失败运行保留计数、v2 证据包构建与修订不符、坏包、
   Cargo 包坏输入、G6 次数不足/轮次错误/`runner_clean_claimed=true`/`baseline_eligible=true`
   （未允许时）均判失败；证据包非 v2 与缺组由 `package_evidence.verify` 契约与
   `check_evidence_package` 标志检查判定，不静默通过。
2. 证据包 `image_release_eligible=false`、`binary_images_included=false` 与三项
   `pending_binary_materials` 保留；本片不构建二进制发布包或 NOTICE 完整包。
3. 初始授权清单只列 `bootstrap.rs` 的固定 const 与服务分工权限名；镜像级根/保留资源差异、
   删声明负例、服务/驱动授权表仍是 7.1-B 待办，未声称已核。
4. 磁盘样本来自 ignored `target/`，内容可复生但目录会被后续运行改写；`blk-data.img` 与
   `storage/` 每轮重建，复核应在运行前对比摘要。
5. Cargo 材料包的完整构建需离线 registry 缓存与 `cargo metadata`，本片只以 `--verify` 规则
   与坏包反例单测覆盖工具侧核对；未在候选上构建。

## 阶段/profile 影响

仅新增交接核对脚本、宿主单测与本报告；不改变 OS 机制、ABI、profile、白名单、预算、时限
或阶段退出条件；不勾选 7-0/7.1/阶段 7，不冻结 0.1 版本命名/渠道/支持时长，不声明正式基线。
新报告需由 docs-review/lead 登记 `docs/superpowers/reports/README.md` 并重建 catalog 后
`docs.py check` 才通过。

## 后继关系

承接 [7.1-A 基线清单](2026-12-27-stage7-1-baseline-input-manifest.md)、
[失败诊断](2026-12-27-stage7-1-failure-diagnostics.md)、
[R8 候选矩阵](2026-12-27-stage7-r8-candidate-execution.md) 与
[G6 冻结协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)；为 7.1-D 干净候选复建验收
（task 12）提供核对命令、断言与限制登记口径。
