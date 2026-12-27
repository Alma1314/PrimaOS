---
id: report-stage7-1-d-clean-candidate-registration-20261227
kind: report
authority: scoped-candidate-and-handoff-registration
status: registration-complete-ci-matrix-not-run
lifecycle: historical
updated: 2026-12-27
---

# 7.1-D 最终候选与交接登记：候选 `b55ad02`

## 结论与范围

本报告对 lead 指定的最终干净候选 `b55ad02` 完成 7.1-D 候选/交接登记：收集候选固定输入
清单并与基线 `0fa3510` 对比，运行交接核对工具并逐项登记各轨原轨证据、候选差异、复验结论
与未覆盖范围，并给出需 lead 补跑的 CI 组。**本片只读取 `/tmp/s71-*.log`、`target/ci`
结果与仓库状态；未运行 QEMU、完整 CI、Lean 或远端 Actions**（QEMU 与构建由 lead 串行执行，
其退出码以 lead 通报为准，本片只核对日志中的 `PASS` 行）。R8 十组 CI 的 `result.json`、
schema v2 证据包、Cargo 材料包与 G6 采集在本候选上**尚未生成**，交接核对按实报缺失。
**不勾选阶段 7、7.1 或任何九轨退出条件，不声明正式基线、数值门槛或组织级独立复核。**

## 基线与候选输入

- 基线固定输入：`0fa3510` 工作树，
  `target/ci/stage7-1/baseline-manifest-0fa3510.json`（sha256 `d7bbc8e3...`），见
  [7.1-A 基线清单](2026-12-27-stage7-1-baseline-input-manifest.md)。
- 最终候选：`b55ad02`（`style(stage7.1-r2): 清理 deferred_tlb clippy 告警`）。收集时刻
  工作树 HEAD 为 `c6c1c0d`（`docs(stage7.1): 登记最终候选 b55ad02 验证结果与剩余开放项`）；
  `b55ad02..c6c1c0d` 仅含 `docs/authority/implementation-stages.md`、`docs/catalog.json`、
  `docs/superpowers/reports/2026-12-27-stage7-1-r6-ipc-perf-decomposition.md` 三个 docs 文件
  （`c35d8e8`、`c6c1c0d`），代码树与 `b55ad02` 相同。源码差异 `0fa3510..b55ad02`：
  78 个文件、+17131/−1381。
- 候选清单：`target/ci/stage7-1/candidate-manifest-b55ad02.json`（ignored，sha256
  `1ee0ed3c19a8a5221c5e824faabd63c2828f46544a042e3af07c7b4e5c9f64d6`），
  `source.revision=c6c1c0d`、`dirty=true`、`status=[M scripts/stage7_1_handoff.py,
  M scripts/test_stage7_1_handoff.py]`（两处为登记期间对交接工具的相对路径修复，见下；
  候选代码本身未被修改）、`files_sha256=311b54e752834117a11cd4a25673f87c0a3edf176a7073601241ba569ab458a6`。
  `stage7_1_manifest.py verify` 在写入本报告前退出 0。
- `stage7_1_manifest.py compare 基线 候选`（退出 1，差异如下，均已登记为候选漂移）：
  - `source.{revision,status,diff_sha256,files_sha256}`：候选推进与登记期工具改动，正常漂移；
  - `groups.formal`：formal 组 23→24 步（R5 新增 `Checks/AuthoritySlot.lean`，
    `scripts/ci.py`/`test_ci.py` 已加入并在 `fbcec8c` 之后的集成中提交），预算 3600s 不变；
  - `rows.linux_reference.files`：`target/linux-ref/stage6-initramfs.cpio.gz` 与
    `stage6-reference.log` 摘要改变（大小同前：1,479,301 / 4,202 字节），由候选验证期间的
    `test-linux` 重新生成；锁定内核 deb/vmlinuz 摘要未变，`test-linux` 日志含
    `PASS S6REF cases=11 pinned_guest=1 same_elf=1`。
  - `locked`、`inputs`（含 musl/sbase/busybox/linux/aeneas 哈希、`ci_lock_sha256`）、
    `xtask`（QEMU 参数/超时/退出码/ECHO_CASES）与基线一致。
- 交接核对命令与结果（工具修正在本地工作树未提交）：
  `python3 -B scripts/stage7_1_handoff.py check --repo . --candidate c6c1c0d47068d917219098002a1ff48b73e44321 --candidate-manifest target/ci/stage7-1/candidate-manifest-b55ad02.json --baseline-manifest target/ci/stage7-1/baseline-manifest-0fa3510.json --ci-root target/ci`
  → 退出 1，`FAIL handoff-check candidate=c6c1c0d... problems=13`：11 组
  `no passed run for revision=c6c1c0d... dirty=false`（host/lint/docs/bios/linux/gate/
  gate-audit/domains/formal/aarch64/smoke 全部缺失；`target/ci` 中既有运行不属于候选，
  保留失败计数 host 2、lint 1、linux 2、formal 2）+ 上列 `groups.formal` 与
  `rows.linux_reference.files` 两处已登记漂移。工具修正：`check()` 将 `--repo` 解析为
  绝对路径（此前 `--repo .` 会让清单中的绝对 `PRIMA_LINUX_ELF` 路径误报）
  `scripts/test_stage7_1_handoff.py` 增至 8 项通过。
- 候选验证提交链（`0fa3510..b55ad02`）：R1 `a629d45/434dcad/2749bd7/67fa8f3`；R2
  `3e79bdd/abd98f8/0b0fc42/a7654b5/b55ad02`；R3 `926ab06`；R4
  `75815d2/76a6134/d01a560/bd3b0f6`；R5 `e8baa9d/3169361/62fbc75`；R6 `abd98f8/822b675`；
  R7 `517059b/4bca03a/870ccbb`；7.1-B `05bea35`；7.1-C `eaa1eee`；7.1-A `fbcec8c/a485f9b`；
  7.1-D `4d52e0f`；boot-disk 修复 `c227635`。

## 逐项登记：原轨证据、候选差异、复验结论、未覆盖范围

| 轨道 | 原轨证据（报告/工具） | 候选差异（相对基线） | 本候选复验结论 | 未覆盖范围 |
|---|---|---|---|---|
| 7.1-A 固定输入 | [基线清单](2026-12-27-stage7-1-baseline-input-manifest.md)、[失败诊断](2026-12-27-stage7-1-failure-diagnostics.md)；`stage7_1_manifest.py`/`stage7_1_diagnose.py` 单测 8+7 | formal 23→24 步（AuthoritySlot）；linux 参考生成物摘要变化；其余锁定输入不变 | 清单 verify PASS、compare 已登记漂移；lead 日志：默认 BIOS 36 程序/72 轮、单轮 E6 两轮均过（`/tmp/s71-final-default.log`、`s71-test-echo-e6.log`） | 诊断 A–E 完整矩阵（原整套经 `ci.py bios`、E6 串行 10 次、并发/诊断开关变体）未在该候选上按矩阵执行；历史 2026-12-20 E6 原因仍未知 |
| R1 固定容量与资源生命周期 | `2026-12-27-stage7-1-r1-p0-capacity-inventory.md`、`r1-p4-domain-billing-and-p3-mask-patch.md`；提交 `a629d45/434dcad/2749bd7` | P0 容量审计、P1 紧急保留帧、P2 分页对象池原型、P3 双 exec 掩码清零、P4 域 id 复用退役计费 | 宿主 workspace 日志通过（见下）；**任务 #3 登记时仍 in_progress，未关闭，P5/P6 联合复核未完成** | P5 实施、P6 联合复核、冻结期限/长期重启预算验证；不得以调大常量关闭 |
| R2 多核全局状态与竞争 | `2026-12-27-stage7-1-r2-smp-contention-review.md`、`r2-h1-h2-remediation.md`；`bench_stats.py`/`smp_curve_variants.py`；提交 `3e79bdd/0b0fc42/a7654b5/b55ad02` | 锁外 TLB 确认、配额 epoch 快路径、bootstrap 锁内 TLB 确认互斥恢复、deferred_tlb 顺序、SMPT/SMPG 诊断（SMPD 15 字段不变） | lead 日志：`test-smp-stress` 2/4 核各两轮、`test-smp-runtime`、`test-shootdown` 均 PASS（`/tmp/s71-final-smp-stress.log`、`s71-test-smp-runtime.log`、`s71-test-shootdown.log`）；H1 回归 QEMU 2/4 核记录在 `a7654b5` | 1/2/4 vCPU A/B/C/D 60 轮曲线未在候选重采，扩展目标与 R7 阈值未冻结；首次 TLB 超时根因未定 |
| R3 跨层撤销与回收 | `2026-12-27-stage7-1-r3-cross-layer-revocation-and-reclaim.md`；提交 `926ab06` | 内核 `iommu.rs` 释放注入 seam、`driver_recovery.rs` 宿主联合测试；recovery 对齐口径 | lead 日志：`test-driver-death`、`test-iommu`、`test-shootdown`、`test-revoke`、`test-driver-death-r4`（driver-death-revoke）均 PASS | CCMD/IOTLB 分别延迟的 QEMU 夹具缺失；管理器死亡/部分回收结算无存活主体，保留为开放缺口 |
| R4 用户态服务透明恢复 | `2026-12-27-stage7-1-r4-service-recovery.md`；提交 `75815d2/76a6134/d01a560/bd3b0f6` | Ready/ServiceReady 与预算清零点分离；默认 C 客户端稳定请求身份、查询对账、Unknown 不重放、COMPLETE head 校验；audit_used +80 登记 | lead 日志：`test-driver-death-r4` 1 核、2/4 核（`s71-final-r4-smp.log`、`s71-final-revoke.log`、`s71-r4-dyn.log`）、`test-linux*` 均 PASS | Linux 动态应用跨故障缺机器夹具；ACK/QUERY 无序号回显；管理器死亡结算无续做主体；7-G 不关闭 |
| R5 COSIR 与内核语义 | `2026-12-27-stage7-r5-cosir-semantics.md`、报告 `2026-12-27-stage7-1-...`（semantics）；提交 `e8baa9d/3169361/62fbc75` | `AuthoritySlot.lean`（31 定理）、`Checks/AuthoritySlot.lean`、`Incarnation.lean` 12→14 审计、句柄细化 3 变异、`cosir/tests/r5_semantics.rs`；formal 组新增一步 | 原轨隔离验证（`fbcec8c` 基线）通过并在本候选提交；候选本机日志未见 formal/Lean 重放 | 候选上的 `lake build` + 22 Checks + 3 变异重放未由 lead 通报；组织级独立复核未做 |
| R6 微内核 IPC 性能 | `2026-12-27-stage7-1-r6-ipc-perf-decomposition.md`（报告+契约）、`scripts/ipc_perf_analyze.py`；提交 `abd98f8/822b675` | 调度队列临界区缩短、`SYS_SEND` 预检合并单次 bootstrap 锁、I1 独立重算工具 | lead 日志：gate I1 PASS（`/tmp/s71-final-gate-i1.log`，S7IPC 两轮 64 样本）；原轨 `fbcec8c` 副本 Python 单测通过 | 候选上 `bench_baseline.py --class I1 --runs 5` + `ipc_perf_analyze.py` 复算未跑；门槛未冻结；Haiku 数字不作基线 |
| R7 POSIX/Linux 语义边界 | `2026-12-27-stage7-1-r7-personality-boundary.md`、契约 `2026-12-27-stage7-1-r7-native-thread-fork.md`；提交 `4bca03a/517059b/870ccbb` | `SYS_CLONE=48` → 原生 `THREAD_FORK_*`，Linux flags 校验/映射移回 `libos/linux` C 与 musl `clone.s` 补丁；S6-X3 守卫去掉 `clone_call` 例外 | lead 日志：默认 BIOS 36/72（含 W4 pthread）、`test-rust R1/R2`、`test-linux`/`-proxy`/`-dyn` PASS；`/tmp/s71-boundary-audit.log`：`files=156 findings=0 classified={'path-literal': 54, 'errno-symbol': 118}`；lint 含 S6-X3 PASS | 组织级独立复核未做；`SERVICE_FILE_*` 冻结数值与 COSIR/AArch64 errno 命名未改 |
| 7.1-B 状态与授权复核 | `2026-12-27-stage7-1-bc-state-auth-and-compat-joint.md`；`scripts/stage7_1_state_auth_check.py`（18 项）；提交 `05bea35` | 宿主状态授权检查器与三反例（失败返回删名、确认前页帧交付、重复返还额度） | 原轨隔离验证通过；候选日志未单列该脚本重跑 | 镜像级初始授权差异、删声明负例、服务/驱动授权表需 QEMU；宿主检查器不替代机器证据 |
| 7.1-C 兼容与联合场景 | 同上报告；`scripts/stage7_1_compat_replay.py`（17 项）；提交 `eaa1eee` | profile v2 30 行 partial 映射；sbase E1–E6/C1/L1–L3 字节与退出；D12 8 成员/11 案；ENOSYS 闭合负例 | 原轨隔离验证通过；五步联合场景判 `unverified_combination_gap` | 无单一阶段 7 镜像覆盖双人格/配额、延迟确认撤销、服务恢复/旧回复/槽位复用；场景甲/乙仅宿主检查器；QEMU 命令待 lead 串行 |
| 7.1-D 复建与交接 | `2026-12-27-stage7-1-handoff-package.md`；`stage7_1_handoff.py`（8 项）、`stage7_1_manifest.py`（8 项）、`stage7_1_diagnose.py`（7 项） | 本报告登记；交接工具相对路径修正 | 基线/候选清单与对比已生成；交接核对如实报 11 组 missing | R8 十组+smoke `result.json`、schema v2 证据包、Cargo 材料包、G6 采集、aarch64 QEMU 均未生成 |

## lead 串行验证日志核对（本片只读 `/tmp`，未重跑）

| 范围 | 日志 | 本片核对的成功标记 |
|---|---|---|
| workspace 两工作区 | `/tmp/s71-workspace2.log`、`s71-x86-workspace2.log` | 各 suite `test result: ok`（含 x86 kernel `642 passed; 0 failed; 1 ignored` 等） |
| check_workspaces / tcb | `/tmp/s71-check-workspaces.log`、`s71-tcb.log` | `Finished dev profile`；`TCB separate user runtime lines=40 unsafe=2`、`ratio=5.02%`、`PASS tcb metric`（仅观察） |
| lint | `/tmp/s71-lint4.log` | `PASS fmt --all --check`、`PASS clippy -D warnings`、`PASS kernel builds under deny(unsafe_code)`、零点 unsafe 73 文件、`PASS S6-X3 personality boundary` |
| 默认 BIOS 全套 | `/tmp/s71-final-default.log` | `PASS full BIOS suite: 36 programs, 72 runs`；含 `PASS qemu bios W7b/W4/I1/A1/C1/E6` 两轮 |
| E6 单项 | `/tmp/s71-test-echo-e6.log` | `PASS qemu bios E6 run=1/2` |
| test-rust | `/tmp/s71-test-rust-r1.log`、`s71-test-rust-r2.log` | `PASS qemu bios R1/R2 run=1/2` |
| Linux/Linux 人格 | `/tmp/s71-test-linux.log`、`s71-test-linux-proxy.log`、`s71-test-linux-dyn.log` | `PASS S6REF cases=11 pinned_guest=1 same_elf=1`、S6LINUX 两轮 11 案、`PASS S7PROXY ... negatives=7`、`PASS 7ELINUX round=1/2 ... negatives=4 retry=1 host_match=1` |
| R4 驱动接管 | `/tmp/s71-r4.log`、`s71-r4-dyn.log`、`s71-final-r4-smp.log`、`s71-final-revoke.log`、`s71-r4-fix*.log` | `PASS driver-death-r4` 1 核（elf=true，`other_during_takeover=1`）、2/4 核 `elf=true`（4/3/17/16）；1 核 `elf=true` 见 `s71-r4-dyn.log`；2/4 核 `elf=false` 见 `s71-final-r4-smp.log`（5/4/13/14） |
| 专项 | `/tmp/s71-final-smp-stress.log`、`s71-test-smp-runtime.log`、`s71-test-shootdown.log`、`s71-test-iommu.log`、`s71-test-virtio-net.log`、`s71-test-revoke.log`、`s71-test-dyn.log`、`s71-test-async.log`、`s71-driver-death.log`、`s71-final-boot-disk.log` | 各 `PASS` 行（SMP-STRESS 2/4 核两轮、SMP-RUNTIME、SHOOTDOWN、`iommu run=1/2`、`virtio-net run=1/2`、`7DREVOKE cases=1 runs=2`、`7EDYN path=native cases=6 runs=2`、`P3ASYNC cases=13 runs=2`、`driver-death run=1/2`、boot-disk 两轮 `write/reopen/rename/mode`） |
| gate I1 | `/tmp/s71-final-gate-i1.log` | `PASS S7IPC round=1/2 samples=64 ... user-total_ns=...` |
| 边界审计 | `/tmp/s71-boundary-audit.log` | `R7 BOUNDARY files=156 findings=0 classified={'path-literal': 54, 'errno-symbol': 118}` |

退出码为 lead 通报全部为 0；本片未重跑，不把日志 `PASS` 行等同于独立复核。

## 保留的失败轮次（原样保留，不改写为 PASS）

| 失败样本 | 日志 | 观察与后续 |
|---|---|---|
| `0705262` 默认套件 | `/tmp/s71-test-default-0705262-fail.log`、`s71-full-suite-errors-0705262-fail.log` | `FAIL default run=1/2: ipc_ready queued/direct/blocks are 51/135/144, expected 51/119/128`；随后 `FAIL W7b: exec crt prima compile`（`prima_syscall.c:764`）。`0705262` 声称允许 smp 快速路径辅助函数未用，基线计数未同步 |
| `d01a560` 容量高水位 | `/tmp/s71-test-default-d01a560-fail-capacity.log`、`s71-test-default-d01a560-fail.log` | `FAIL default run=1/2: stage5 capacity high-water mismatch`，`CAPACITY|...;audit_used=1235;audit_limit=16384`；`bd3b0f6` 登记 CONFIRM/ACK +80 后修正基线 |
| `bd3b0f6` 2 核 TLB panic | `/tmp/s71-r4-smp.log`、`s71-r4-revoke.log` | `ERROR unexpected QEMU exit code: expected 33, got 35`；`PRIMA|seq=12|event=panic`；`SMP|stage=panic-addr=0xfffffe8000000100`；`[panic] arch/x86_64/kernel/src/tlb.rs:404`；`0b0fc42` 恢复锁内 TLB 确认互斥并修正 deferred_tlb 顺序后候选 2/4 核复验通过 |
| 基线起 `test-boot-disk` 失败 | `/tmp/s71-test-boot-disk.log`、`s71-test-boot-disk-r2.log` | `ERROR expected one recovered system disk read`，来宾止于 `FSR3|mount_error=1`；[栈溢出报告](2026-12-27-stage7-1-boot-disk-beta-stack-overflow.md)；`c227635` 降低块激活栈帧后 `s71-final-boot-disk.log` 两轮通过 |
| 历史 E6 超时（2026-12-20） | [Fuchsia 路由与 SMP 后继](2026-12-20-fuchsia-routes-smp.md) | 71/72，第二轮 30s 超时空输出；本候选 `test-echo E6` 两轮通过（1 个样本配置），未据此宣称已修复；原因仍未知 |
| 历史 V1 超时（2026-12-26） | ignored `target/prima-os/full-suite-errors.log` | `host_timeout@30s ... last_event=PRIMA:seq=31:preempt_ready`；未归属候选；见[失败诊断](2026-12-27-stage7-1-failure-diagnostics.md) |

## 需 lead 补跑的 CI 组（按 R8 串行矩阵，交接核对当前报缺）

干净候选（`b55ad02` 或含本次登记提交的后续干净提交 `C`）上仍需通过 `scripts/ci.py` 生成
`result.json` 的 11 组（缺一不能组证据包），建议顺序与要点：

1. `host`（9 步/900s，含 `test_ci.py` 现 41 项、bench/打包测试与新清单/诊断/交接脚本单测
   未接入本组——若需纳入须先改 `ci.py` 步数并登记）；2. `lint`（3/900）；3. `docs`（3/300，
   需先登记本报告与索引）；4. `linux`（8/1800，绑定 busybox）；5. `gate`（9/1200，9 配置
   串行双轮，含其余 8 个配置）；6. `gate-audit`（7/1200）；7. `bios`（4/2400，含
   smp-runtime/smp-stress/shootdown-probe 与默认 `xtask test`）；8. `domains`（17/3600）；
   9. `formal`（**现 24 步**/3600，含 `Checks/AuthoritySlot.lean` 与 3 变异，需复核预算）；
   10. `aarch64`（3/900，需 `PRIMA_QEMU_AARCH64>` 并绑定 QEMU sha）；11. 包外 `smoke`
   （2/600）。随后生成 schema v2 证据包与 Cargo 材料包、运行本地 G6（`--runs 5`，本地
   `baseline_eligible` 必 false）并重跑
   `stage7_1_handoff.py check --candidate $C --candidate-manifest ... --baseline-manifest ... --ci-root target/ci --evidence-package ... --cargo-package ... --g6-manifest target/ci/g6/manifest.json`
   直至无 missing/drift 未登记项。尚未执行：远端 Actions、gate 其余配置/gate-audit/domains
   全组/smoke 的 CI 组形式，以及组织级独立复核。

## 已知限制

1. 候选清单收集时工作树含本片对 `scripts/stage7_1_handoff.py`/`test_stage7_1_handoff.py`
   的未提交相对路径修正（单测 8 项通过），并位于 `b55ad02` 的两个 docs-only 后代上；
   候选代码树与 `b55ad02` 相同。写入本报告后 `files_sha256` 会再次变化，复核用
   `verify --skip-source` 或重新 `collect`。
2. `rows.linux_reference.files` 漂移来自候选运行重新生成的 ignored 参考产物（initramfs/
   reference.log），不是锁定输入；锁定的 Linux 内核 deb/vmlinuz 与 busybox 哈希未变。
3. 交接核对工具只校验已有工件；当前 CI 矩阵未运行，`FAIL` 是如实缺失而非工具失败；工具不
   判定阶段或九轨状态，不声明正式基线/门槛；G6 的 2/4 vCPU 基线仍不可采集。
4. R1 任务 #3 在登记时仍为 in_progress，其余 R 轨任务虽已交付，报告内开放缺口（延迟确认
   双夹具、管理器死亡结算、Linux 动态应用机器夹具、60 轮曲线、I1 五运行复算、联合场景
   组合缺口等）均保持开放，未因本登记关闭。
5. 本片未重跑 lead 的 `/tmp` 日志命令，只核对 `PASS` 行与日志标题；退出码以 lead 通报为准。

## 阶段/profile 影响

仅登记候选与交接状态并新增本报告（及交接工具相对路径修正）；不改变 OS 机制、ABI、profile、
白名单、预算、时限或阶段退出条件；不勾选 7-0/7.1/阶段 7 或版本 0.1 任何发布门槛；不冻结
版本命名、发布渠道、支持时长或数值门槛。新报告需由 docs-review/lead 登记
`docs/superpowers/reports/README.md` 并重建 catalog。

## 后继关系

为 7.1-D 干净候选复建的登记记录，承接 [7.1-D 交接材料](2026-12-27-stage7-1-handoff-package.md)、
[R8 候选矩阵](2026-12-27-stage7-r8-candidate-execution.md) 与各轨 2026-12-27 报告；
lead 补齐 CI 矩阵/证据包/Cargo 包/G6 后，重跑 `stage7_1_handoff.py check` 更新本表。
