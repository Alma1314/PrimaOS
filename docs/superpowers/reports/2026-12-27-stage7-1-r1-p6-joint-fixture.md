---
id: report-stage7-1-r1-p6-joint-fixture-20261227
kind: report
authority: scoped-host-fixture-and-shared-patch
status: host-tests-pass-qemu-not-run
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R1 P6 单一镜像联合场景夹具、宿主模型与共享补丁（隔离副本）

## 结论与范围

本片按 lead 裁决为 R1 P6 准备**单一 QEMU 镜像**（feature `r1-p6-probe`，非默认
镜像）联合场景夹具，在隔离副本 `/tmp/r1-p6-iso`（`git archive 8979254`）落盘，
**未触碰共享工作树**。已交付：

- 宿主联合模型/负例/见证校验器 `scripts/stage7_1_r1_p6_joint.py` 与 12 项测试；
- 联合 C 探针草稿 `user/probes/src/r1_p6_probe.c`；
- feature-gated 内核诊断钩子 `arch/x86_64/kernel/src/r1_p6.rs` 与
  `arch/x86_64/kernel/src/{lib,tlb,frames,bootstrap,iommu,syscall}.rs`、entry、
  xtask feature/image/main/qemu/protocol 的共享补丁
  `patches/shared-modified.patch`（默认构建/冻结事件不启用）；
- 共享补丁范围/接口/QEMU 矩阵说明 `patches/README.md`。

**证据范围**：宿主 Python `--check` 与 unittest 通过；**未运行** `cargo`、QEMU、
完整 workspace、lint、Lean 或 `docs.py`，C 探针与共享补丁**未编译、未在 QEMU
验证**；host-only 结果不能关闭 R1/P6，也不勾选阶段或任何子项。

## 基线与输入

- 隔离基线：`git archive 8979254` → `/tmp/r1-p6-iso`；对比基线
  `/tmp/r1-p6-base`（同 archive，未修改）。共享工作树另有未提交改动，未被读取或
  触碰。
- 新增/修改文件（隔离副本内）：见文末哈希表。
- resources 对齐：阈值与断言采用其确认口径（P3 段槽 64→128/SlotMask、P5 密封
  历史为待候选更新项，不硬编码；`MAX_FRAME_OWNERS=2304`、表帧 256/128、
  `EMERGENCY_FRAMES=16`、`free/8>=16` 启用、审计 16384/保留1024/域14336、
  历史 1280）；SNAP 追加 `sealed_history_len` / `segment_pool_live` /
  `pages_in_use` / `retired_slots` 待 P3/P5 候选接入；当前 8979254 检测
  `slot_mask=False`、`sealed_history=False`。

## 同镜像场景设计与共享补丁范围

- 镜像：xtask 新 feature `r1-p6-probe = ["smp-runtime", "manager-recovery",
  "kernel/r1-p6-probe"]`；正常启动服务/管理器/监督者/Store 重启链路 +
  `Stage5Program::R1P6` 编译 `user/probes/src/r1_p6_probe.c` 到 C-probe 槽位；
  `qemu_args_sched`（MTTCG）2/4 vCPU 各两轮，日志
  `target/prima-os/R1P6-{smp}-{round}.log`，超时沿用 180 s。
- 单轮顺序（探针同级见证）：W7 6×149 压力段 + 大映像部分失败回滚/四次重复 →
  配额耗尽/释放重试/分配失败注入 → 2/4 vCPU 延迟 ACK + 他域分配释放进展/无提前
  复用/保留不越过 → DMA 失效失败保留旧绑定/无假成功/重试单次结算 → Store/manager
  重启与预算/审计历史线性/fail-closed → 唯一 `R1P6|...;ok=1`。
- 测试专用控制入口：feature 下 syscall 号 `0x1F00`（不写入 prima-abi、默认镜像
  不含），命令 SNAP(0..8/12 smp)/ARM_TLB_DELAY/CLEAR_TLB_DELAY/ARM_ALLOC_FAIL/
  CLEAR_ALLOC/ARM_DMA_UNQUIESCED/CLEAR_DMA；未 arm 零行为。
- 共享补丁范围：`patches/README.md` + `patches/shared-modified.patch`（13 个已
  跟踪文件，+ 新文件 `r1_p6.rs`/`r1_p6_probe.c`）；kernel 零 unsafe、硬件特权
  不离开 ostd；默认镜像/冻结事件不启用该 feature。
- 与 resources P3/P5 冲突处理：资源侧 owned `frames.rs`/`arena.rs` 提供
  `set_test_alloc_fail(nth)` / `PagedPoolStore::test_snapshot` 等 hook；本片
  `r1_p6.rs`/`bootstrap.rs` 仅做最小 cfg 插入，rebase 时不删除其断言；SNAP 字段
  待 P3/P5 后追加。

## 宿主模型/负例结果（本次实跑，隔离副本）

| 命令 | 退出/观察 | 证据范围 |
|---|---|---|
| `cd /tmp/r1-p6-iso && python3 -B scripts/stage7_1_r1_p6_joint.py --check` | 退出 0；`PASS anchors EMERGENCY_FRAMES=16 owners=2304 tables=256 segments=1536 audit=16384/1024 history=1280 seg_slots=64 slot_mask=False sealed_history=False`；`PASS joint smp=2/4 R1P6|...;ok=1`；拒绝 8 种见证负例与场景负例 | host 模型 |
| `python3 -B -m unittest discover -s scripts -p 'test_stage7_1_r1_p6_joint.py'` | 退出 0；`Ran 12 tests ... OK` | host 单测 |
| `python3 -B scripts/stage7_1_r1_p6_joint.py --json /tmp/r1-p6-host-summary.json` | 退出 0；写出规范 2/4 vCPU R1P6 见证摘要 | host 模型 |

宿主模型覆盖：保留阈值 127/128/144/160 边界、普通数据不越过保留/页表可取保留
且不绕域配额、W7 6×149 + 534 大映像 owner 元数据失败/前缀回滚/四次重复零泄漏、
2/4 vCPU 延迟确认+他域 progress=8/无提前复用、DMA 失效失败/无 permit/单次重试、
分配失败多点逆序回滚、Store/manager 重启 3/5 轮、审计/历史增量线性、预算耗尽
fail-closed/无跨域残留、无关工作者 progress=12；负例拒绝缺失/重复/乱序/
R1P6FAIL/非零 residue/提前复用/字段为 0/smp 不符。

规范见证（宿主模型）：
`R1P6|smp=2;domains=3;reserve_ok=1;w7_rollback=1;w7_repeat=4;alloc_fail_rollback=1;quota_exhaust=1;release_retry=1;tlb_delay=1;other_during_delay=1;premature_reuse=0;dma_unquiesced=1;dma_retry=1;store_restart=1;manager_restart=1;budget_fail_closed=1;audit_linear=1;balance_ok=1;residue=0;worker_progress=12;pool_pages_reclaimed=1;slot_reuse_masks_clear=1;staged_subset_private=1;archive_full_fallback=1;snapshot_stable=1;ok=1`
（smp=4 同形）。

## 交给 lead 的 QEMU 命令、输入与断言

- 合入 `patches/shared-modified.patch` 与新文件 `r1_p6.rs`/`r1_p6_probe.c`
  （以及 `scripts/stage7_1_r1_p6_joint.py`、测试）后：
  `cargo run -q -p xtask --features r1-p6-probe -- test-r1-p6`
  - 2/4 vCPU 各两轮；`smp=2/4`；日志 `target/prima-os/R1P6-{smp}-{round}.log`；
    期望每轮恰一条 `R1P6|...;ok=1`，字段顺序见上；`R1P6FAIL|`、缺字段、重复、
    乱序、`residue!=0`、`premature_reuse!=0`、任一致命字段 0、smp 不符均判退。
  - 输入身份：候选 `8979254` + 本补丁哈希；工具链 `nightly-2026-09-17`；
    musl 快照/ sbase 锁（C 探针经现有 C 构建路径）；记录 R1P6 镜像与内核 ELF
    sha256 每轮；无需 PRIMA_LINUX_ELF（W7 为 C 源构建夹具，若构建引用总线
    路径则按实际记录）。
  - 默认回归：`cargo xtask test` 与既有冻结事件必须逐字节不变（lead 串行）。
- 宿主补充：`python3 -B scripts/stage7_1_r1_p6_joint.py --check` 与 unittest。

## 失败、反例与未覆盖（照实登记）

- **C 探针草稿未编译/未运行**：`r1_p6_probe.c` 依赖 xtask 新编译臂和
  async probe helper 前置状态；`phase_dma` 目前仅测试框架（IOMMU 绑定/销毁注入
  和 `device_authority` 授权需首次编译/QEMU 确认；若 C-probe 未被授予，将按
  lead 批准提出 feature-only 诊断授权精确补丁，不放宽默认守卫）；
  `phase_restart` 对 manager-recovery 前置序列与预算模式需实跑校正；
  `smp` 通过 CTL SNAP 12 读在线 CPU 数（内核补丁已加）。
- **内核补丁未编译**：`r1_p6.rs` 依赖 `frames::witness()/test_owner_count()`、
  `bootstrap::r1_p6_snapshot` 等插入点；`tlb.rs` 延迟 ACK 函数依赖 feature
  编译路径；`iommu.rs` 注入点在 `release_task_with` 清上下文后、释放绑定前
  （保留绑定/域，重试成功）；需 cargo 编译/QEMU 验证，预计与 resources P3/P5
  补丁按语义 rebase（不删其断言）。
- **W7 位置可能偏移**：单镜像加入 manager/supervisor 使 boot owner 基线可能与
  既有 W7 不同；若 6×149 后失败点偏移，保留候选测量、不调大常量，按 lead 裁决
  处理。
- **宿主模型局限**：并非内核逐步精化；P3 分页池/密封历史字段在 8979254 未存在，
  宿主只置标记并在 P3/P5 候选后重跑脚本；`--check` 通过不替代同镜像 QEMU。
- 未运行 QEMU、`cargo`、完整 workspace、lint、Lean、`docs.py`；不勾选阶段 7、
  7.1、九轨或 R1/P6；未改共享树/阶段表/目录/白名单/预算。

## 文件与哈希（隔离副本 `/tmp/r1-p6-iso`）

| 文件 | SHA-256 |
|---|---|
| `scripts/stage7_1_r1_p6_joint.py` | `569e92ef0de0684cc8f704c6645207029546d212bde9221bcbc07fb089942ddf` |
| `scripts/test_stage7_1_r1_p6_joint.py` | `56e49aa307dcc55795e67cd22879601ecbc37b4fa642781972257bf2936adbae` |
| `user/probes/src/r1_p6_probe.c`（草稿，见证输出已对齐） | `05c8d2ac1588601486b67bd95775d00214988a9726a4fbd16896e91d700f2eeb` |
| `arch/x86_64/kernel/src/r1_p6.rs` | `0157373956e5a121b676116f134242270f84ff30822eb436eadc3da609832df2` |
| `patches/README.md` | `0e1f7655d3ffa68858fef3cc5a1f0683fa130ac4f303eea137305522fbcd35ac` |
| `patches/shared-modified.patch` | `2454b5f5f8924576cb875e8b35aa577e851df24696e4a3293605b47a766556fc` |

## 后继关系

补充 [R1 P0 报告](2026-12-27-stage7-1-r1-p0-capacity-inventory.md)【P6 联合复核
准备】、[内核资源管理计划](../plans/2026-12-25-kernel-resource-management.md) P6、
[联合场景计划](../plans/2026-12-25-roadmap-execution.md) 场景甲/乙。待 lead 合入
共享补丁并串行执行 `test-r1-p6` 2/4 vCPU 各两轮后，以实际日志/镜像摘要更新本
报告；同镜像 QEMU 通过前 R1 P6 保持未验证。

## 合并后编译校验与剩余风险（新增，2026-12-27）

- 合并基线：clean `git archive 8979254` + resources 修订版
  `/tmp/r1-p35-patches/code.patch`（sha256
  `9793531884e4466a15334549976db0663c9fcc6c43fd78bc0e9178134d085aa3`）+ 本片 P6
  适配覆盖；合并副本 `/tmp/r1-p6-final`；未触碰共享树。
- 编译/宿主命令（均在 `/tmp/r1-p6-final`，独立 `CARGO_TARGET_DIR=/tmp/r1-p6-target-final*`，
  `CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=2`，PATH 前置
  `$HOME/.elan/bin:/usr/lib/llvm-18/bin`）：

  | 命令 | 退出/结果 |
  |---|---|
  | `cargo check --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-entry --features r1-p6-probe --target x86_64-unknown-none --offline` | 0；无警告（feature 编译通过） |
  | `cargo check --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-entry --target x86_64-unknown-none --offline` | 0；默认 feature 无警告 |
  | `cargo test --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --lib --offline` | 0；`656 passed; 0 failed; 1 ignored`（含 resources P3/P5 断言） |
  | `cargo test --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features r1-p6-probe --lib --offline` | 0；`671 passed; 0 failed; 1 ignored` |
  | `cargo check --locked -p xtask --features r1-p6-probe --offline` | 0；仅既有 xtask manifest `unused dependency prima-linux` 警告 |
  | `cargo check --locked -p xtask --offline` | 0；同上既有 manifest 警告 |
  | 独立隔离 musl 构建（`PRIMA_MUSL_JOBS=2 python3 libos/linux/musl/build.py`，iso target，未写共享 target）；然后 clang C 探针编译（与 image.rs 相同 flags、`-DPRIMA_ASYNC_PROBE -DPRIMA_STORE_RESTART_PROBE -DPRIMA_MANAGER_RECOVERY_PROBE`、musl-prefix 在 `/tmp/r1-p6-final/target/musl-prefix`） | 0；`/tmp/r1-p6-probe-final.elf` 130,640 B |
  | `python3 -B scripts/stage7_1_r1_p6_joint.py --check`；`python3 -B -m unittest discover -s scripts -p 'test_stage7_1_r1_p6_joint.py'`（合并后 P3/P5 候选） | 均退出 0；anchors 检出 `seg_slots=128 slot_mask=True sealed_history=True`；12 项通过 |

- 合并适配：`bootstrap.rs` snapshot 改用 resources 的 `owner_entries()` /
  `audit_reserved_len()` / `segment_pool_stats()` / `sealed_history_len()` /
  `verify_sealed_history()`；`frames.rs` 删除本片重复 alloc hook，改用 resources
  `set_test_alloc_fail/clear_test_alloc_fail`；保留 resources P3/P5 全部断言。
- 已知剩余风险（不隐藏）：(1) C 探针虽编译通过但未 QEMU 验证；已按
  stage5_async.c 顺序在 phase_restart 补齐 open/merged/full/replay/rewind/
  reserved/cancel/fair/death/recovery/controls/reconnect/recovery_restart/
  manager_recovery 前置调用，并创建 `/tmp/r1-p6-async` 同步文件；watermarks、
  请求身份、提交次数与审计/配额实跑可达性仍需 QEMU 确认，未确认前不写作通过；
  (2) supervisor 预算耗尽协调已加 feature-only 路径（仅 r1-p6-probe 编译）：
  supervisor RestartsExhausted 时通过 Runtime::r1_p6_ctl(8) 设置内核停止标志并
  有界等待探针 ACK（SNAP 16），不立即 FINISH；探针通过 CTL SNAP 15 轮询到标志后，
  经 feature-only 内核诊断 EMIT（COM1，特权 I/O 仍只在 ostd）直接输出最终 R1P6
  行（此时管理器已退出，tty 中继不可用），再写 ACK，supervisor 走原 FINISH/收尾；
  同时新增 `prima_async_probe_supervisor_budget_signal()` 信号助手与
  `PRIMA_SUPERVISOR_BUDGET_PROBE/PRIMA_R1_P6_PROBE` 宏。默认 supervisor/镜像
  不编译该分支，预算/守卫不变；该实跑路径仍待 QEMU 首次验证（预算耗尽后探针存活、
  EMIT 串口字节顺序与退出码）；
  (3) C-probe 任务来自 boot 服务映像段（task_create `code_seg_id ==
  USER_SEGMENT_ID_FIRST` 路径）应具有 device_authority；fork 子任务默认
  device_authority=false，已加 feature-only `r1_p6::dma_task_allowed` 诊断授权
  钩子（由 ARM_DMA_UNQUIESCED 显式记录子任务 id，仅 r1-p6-probe 编译，默认守卫
  不变）以让 DMA 子任务可合法 `SYS_DEV_IOMMU_BIND`，首次 QEMU 需核对 pid/TaskId
  对应与授权生效；(4) W7 失败点可能因 manager/supervisor 基线 owner 占用偏移；
  (5) resources 新补丁之后语义/性能修订若再变，按 hook 名 rebase 并重跑本片检查。
