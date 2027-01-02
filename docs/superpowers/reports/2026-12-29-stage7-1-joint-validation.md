---
id: report-stage7-1-joint-validation-20261229
kind: report
authority: scoped-implementation-and-validation
status: reviewed-with-open-findings
lifecycle: historical
updated: 2027-01-02
---

# 7.1 P6 主树联合实跑与交接检查

## 结论与范围

[联合计划](../plans/2026-12-21-stage7-1-consolidation.md)仍开放。承接[原夹具](2026-12-27-stage7-1-r1-p6-joint-fixture.md)与[栈修复](2026-12-28-stage7-1-r1-p3-stack-remediation.md)，本轮在主树运行 P6，记录首次失败和后续变化。未签署任何轨道。

## 基线与输入

基于 `567ead5` 和工作区已有的 C 探针改动。宿主 x86_64，rustc 1.100.0-nightly (923c95cdf)，QEMU 8.2.2，q35、qemu64、128 MiB、MTTCG、intel-iommu、05.0 临时 null-co 数据盘，单轮 180 秒。初次构建缺 llvm-ar，后续将 `/usr/lib/llvm-18/bin` 加入 PATH。非干净候选。

## 实现与判据

- `cargo xtask test-r1-p6` 启用诊断镜像。W7 在同一子进程内反复四次检查受压 exec 回滚，配额重试使用相同页数，段销毁后释放句柄。延迟钩子在真实失效后、确认前自旋一次，记录是否命中。DMA 注入只由授权子任务的释放路径消费。
- 归档拒绝诊断将单次压缩的剩余额度设为零，要求返回 ArchiveFull，核对活动记录数、密封校验及审计长度。真实满容量仍由宿主测试覆盖。活动与密封历史合计用于跨重启比较。
- 异步公平性同伴发布失败也释放屏障。独立管理器恢复要求 15 条有序成功记录和唯一结束标记。联合探针复用动态 TLS 入口。AArch64 时间负例由平台 ABI 命名，保留错误编码。
- `scripts/stage7_1_handoff.py check --complete` 要求清单对、CI、证据包、Cargo 包和 G6。部分检查显示缺项数。完整模式还校验干净源码、CI 计划和跨材料源码摘要。拒绝空输入、重复选择和异版本、重复成功、越界或失败的 G6。空的 BIOS 失败清单按 xtask 零失败写法处理，不能单独证明通过。

## 命令与结果

- `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`python3 scripts/check_workspaces.py`、`cargo xtask lint`、`cargo xtask tcb`、`cargo xtask build --arch aarch64` 均退出 0。AArch64 首次构建因联合测试占用制品锁退出 1，串行重试通过。未运行 AArch64 QEMU。
- `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features r1-p6-probe --lib` 退出 0，675 项通过，1 项忽略。
- `python3 -B -m unittest discover -s scripts -p 'test_stage7*.py'` 首次 77 项中空失败日志、AArch64 错误符号两项失败。修订后 80 项通过。分别对 scripts 下的 stage7_1_state_auth_check.py、stage7_1_compat_replay.py、stage7_1_r1_p6_joint.py 运行 `python3 -B 脚本 --check` 均退出 0。兼容回放仍为 unverified_combination_gap。
- `python3 -B scripts/stage7_1_handoff.py check --complete --candidate $(git rev-parse HEAD) --ci-root target/ci` 退出 1。基线提交缺十组和 smoke 的干净成功记录，另缺五项输入，工作区不干净且无法核对 CI 源码摘要，共 18 项问题。

## 失败、反例与限制

`cargo xtask test-r1-p6` 的等价直接入口 `cargo run -q -p xtask --features r1-p6-probe -- test-r1-p6` 双核首轮在 fair 阶段 panic，sched.rs:1257，QEMU 返回 35。修复同伴发布失败路径后再次运行，QEMU 正常退出但校验器拒绝 R1P6FAIL。未证明原 panic 的唯一根因。该轮配额、分配回滚和预算通过，W7、TLB、DMA、重启失败，residue=2。

补齐销毁后的句柄释放后，主树双核首轮 QEMU 返回 33，校验退出 1。子进程返回 42，W7 后空闲帧减少 8，owner 增加 8。延迟命中为 0。DMA 旧绑定拒绝重绑且新子进程可重绑，但总量不平。fair、death、Store 重启走完，动态 TLS 管理器恢复返回 1。预算与受限归档拒绝通过，residue=4。此轮 BIOS SHA-256 为 `d82c052dd69a2f480748d677269c1a5253d59702f7814160e5e6344872ce2b4c`。计数不足以定位帧归属差额，不据此释放仍可能被引用的 COW 帧。

独立 `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` 退出 0，15 项两轮，管理器 8→10、监督者 5。与联合镜像的任务、资源历史和 CPU 配置不同。

## 复验输入与重审条件

后续 P6 在工作树已跟踪源码的临时副本运行，复用固定 musl-1.2.5 源码快照，离线重建。保留每轮失败，增加六段压力前提、工作者在延迟窗口内的采样，并分别在 CCMD、IOTLB 命令成功后扣留软件确认。后者不能证明硬件真实超时。BIOS SHA-256 为 `d3b1bd680dc60dc0700c47c2b23c199b7df26f155507cfb6fdcedf121a9c81a7`，C 探针 SHA-256 为 `66952ad3cf54e20fde04e063dbd02cd6f1cd17f8799126f4d4c72eb2a015f8b8`。

镜像、帧或槽预算、失效策略、调度和恢复协议变化时重跑原配置与联合矩阵。未核准 G6 门槛，未完成 R2/R6 曲线、R5/G8 独立复核、7.1-C 五步同镜像、7.1-D 干净候选交付。九轨仍为 0/9。

## 矩阵实跑与对照

|本轮命令|退出与观察|
|---|---|
|`cargo xtask test`|1，68 轮 QEMU 通过，含默认 W7 和 W7b 两轮。Linux N1 宿主参考失败、T1 两轮均在 cow_ready 后 30 秒超时、R3 宿主回环 UDP 绑定 EPERM。未放宽超时。|
|`target/prima-os/net-linux`，`cargo xtask test-rust R3`|沙箱外各 0，N1 输出全项 1、err=0，R3 宿主与两轮 QEMU 通过。|
|`cargo xtask test --case T1`|0，单独两轮通过。整套失败仍保留，与隔离构建并行时存在宿主负载差异，未确认超时根因。|
|`cargo xtask test-r1-p6`|1，隔离副本，2304 条 owner 上限。2 核两轮、4 核第一轮均 R1P6FAIL，4 核第二轮在 budget 后 180 秒超时。四轮均仅分配到 4 个 149 页段。前三轮 worker_progress=16，但延迟窗口进展未证实。两阶段分别拒绝退出，原 BDF 重绑被拒，dma_retry=0。Store 恢复返回 2，失败点在创建 restart-persist。|
|`cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features r1-p6-pressure --lib`|0，675 通过，1 忽略。只验证对照配置的宿主实现。|

标准矩阵之后，握手文件由唯一读者读完即 unlink。依据[资源计划](../plans/2026-12-25-kernel-resource-management.md)的 W7 受控复现要求，增加显式 `r1-p6-pressure` 配置。仅此配置把 owner 表和关联的回收栈上限增加 2×149 项至 2602 个 owner，单域上限、保留、物理内存和原矩阵门槛不变。对照数据不能替代 2304 项配置。

第一版对照 `cargo run --locked -q -p xtask --features r1-p6-pressure -- test-r1-p6` 在隔离副本运行。第一轮 2 核在预算阶段 sched.rs:1302 panic，4 核超时。均已建成六段，探针额外创建第七段时返回的错误不符合其预期，子进程退出 140。动态 TLS 里的恢复回调返回 0。按冻结 W7 顺序修订为第六段后直接测试大映像失败。重建后管理器通过 recovery_client cookie 识别幸存客户端，P6 改用 RECOVERY_FINISHED 通知，再由监督者收到现任管理器的 RECOVERY_READY 后进入预算测试。独立 DG-5 仍在该回执后收尾。

## 最后一次联合复验

前一版对照最终两轮双核均在 sched.rs:1302 panic，两轮四核均超时。修改六段后的执行顺序和恢复回执后，主树对照与临时副本标准配置各自重建，仍各跑 2/4 核两轮。两者有并行时段，不能用于性能比较。默认 BIOS 整套运行早于最后一次 P6 专用修改，未作为最终同候选签署证据。

|配置|BIOS SHA-256|C 探针 SHA-256|
|---|---|---|
|标准 2304|`6964dae8aa5bfd7505b375f72e536478e3a6b19f1d6bfcf92b6dc8ee14833c1f`|`98cfee292c0098205cb15c4f66bed12cdebad7dbd3e4e2a28fe6810393cee804`|
|诊断 2602|`f57d1f81be2f60801749b767f99a5f50636badcc2c6645dda8db74dcf0cb3ce3`|`e97a1e08c2755c2be60a24100b0fdf52d48ea99f6ec62212e584f39ae9eeda0a`|

诊断配置命令仍为 `cargo run --locked -q -p xtask --features r1-p6-pressure -- test-r1-p6`，退出 1。四轮压力数均为 6，子进程均返回 42，回收后空闲帧 −7、owner +7。两轮双核均输出 R1P6FAIL，Store 与管理器恢复、预算、分配回滚、两阶段 DMA 拒绝通过，quota_exhaust=0、dma_retry=0、residue=4。两轮四核均在 180 秒超时，最后一步为 cancel。延迟命中仅见于四核第一轮，未证明窗口内进展。延迟窗口采样可能漏掉短窗口，不能据此推断工作者饥饿。需追踪帧归属差异、失效目标选择及超时，禁止仅凭退出码或同伴完成总数签署。

标准配置 `cargo xtask test-r1-p6` 退出 1。双核两轮和四核第二轮均输出 R1P6FAIL，四核第一轮最后记录为 budget，180 秒超时。四轮均在第五个压力段返回 −28，W7 提前结束，未执行大映像重试。四轮均未命中延迟，恢复回调均返回 0。三个完整结果的 Store 重启、管理器重启、预算停止和归档拒绝均为 1，worker_progress=16、other_during_delay=0、dma_retry=0、residue=3。residue 统计未对平的检查次数，不能直接解读为泄漏帧数。失败行中的 w7_repeat=4 和 domains=3 是计划参数，不表示实际完成的次数或已验证的域数。独立成功项不抵消失败或超时。

最终双工作区测试、lint 和工作区检查退出 0。上述记录仅适用于本轮工作区和列明的诊断配置，不具有干净候选、硬件基线或独立复核资格。

## 后续修复与候选复验

保留以上失败记录。内核与探针修复见 `e94f6a1`，材料工具修复见 `0fdab35`。后者清理测试时误删了目录复用选项，CI host 第 9 步的 9 个用例均在 setUp 报 FileExistsError。`0d45722` 恢复该选项，单独重跑 9 项通过。以下候选为 `0d457228d201a5857eec6c178cebbdbd6fd3a70e`，清单源文件摘要 `b28f164c3e2329a69bc018e53e24a93a5f7be420959fcb9d3e77e2b6703eb853`。未更改超时或调高普通内核配额。

### 失败原因与复验边界

- 标准联合镜像长期保留 Store 根段。压力阶段仅将 ELF 输入中间两段映射为首段的只读别名，节约 298 帧。六个压力段各有 149 个独立数据帧，目标保持 526 页和 8 页栈。卸压后先撤别名再重建独立段，恢复全部标记和句柄，再做缺页拒绝和完整 exec/re-exec 校验。2602 项对照始终使用独立源页。两者均剩 139 项，四次 ENOSPC 各要求 owner 触顶计数只增加一次，返回后 owner、空闲帧严格回到原值。标准压力窗口的 ELF 源字节与独立 W7 有差异。
- 标准配置在域余量 344 页时先撞全局登记表，返回 −28。对照在域余量 46 页时先撞域额度，返回 −2。两者都检查物理余量、释放一段和等量重试。每次读取计数器不再重做二次复杂度的不交性检查，完整守恒与不交性检查仍为最终通过条件。
- 两个写时复制入口按实际分配标记 owner，交换删除保留标记，段销毁后复用槽位不继承标记。仅统计调用者仍映射的段。W7、TLB、DMA 首次结算与再绑定四个检查点的新增保留量分别为 8、8、10、20 帧，最后两项共用 DMA 基点。每次要求原始空闲减少量和 owner 增量分别等于实测保留量。residue=0 表示无未解释的差额，不表示活段不占帧。
- 正常同步失效完成后另发远端失效。指定 CPU 执行 invlpg 后暂缓确认，工作者在窗口内完成 16 次创建、映射、解除和销毁。父任务回收子任务后销毁目标段须返回 EACCES，远端确认后才可销毁。普通回收和孤儿回收均检查挂起段。此为专用镜像的附加屏障，没有改变生产 TLB 锁顺序，未证明正常同步票据的等待期间也能执行这些操作。
- 两种配置均先跑通 2/4 vCPU 各两轮，再加入逐次 owner 触顶检查重跑。标准矩阵第二次运行期间只变动了宿主打包测试的目录复用选项。受控复验 BIOS SHA-256 为 `cfbae621449e74a80d61baf7594cfc9bed747a76d5636af4f700d7b33caef419`，探针为 `5cc96426759958c4ee47260e9e3df66133d2b73e8e03ef428691f12df241fd6c`。独立 `cargo xtask test-process W7` 两轮通过。历史超时未在本轮 P6 复现，串行调度与计数器开销同时变化，不能将全部历史超时归因于单一修复。

干净候选上再跑 `cargo xtask test-r1-p6` 四轮和 `cargo xtask test-process W7` 两轮均通过。标准 BIOS SHA-256 为 `908b387b658c420450edbc5f927ef48141458ea05523af1b902532a9122f6288`，C 探针哈希与对照相同。受控命令 `cargo run --locked -q -p xtask --features r1-p6-pressure -- test-r1-p6` 四轮退出 0。两种 feature 的 x86_64 kernel lib 单测各 676 通过、1 忽略。候选上 `python3 -B -m unittest discover -s scripts -p 'test_stage7*.py'` 80 项通过，stage7_1_state_auth_check.py、stage7_1_compat_replay.py、stage7_1_r1_p6_joint.py 分别执行 --check 均退出 0。

### 同一候选的机器与宿主证据

下表使用 `python3 -B scripts/ci.py <组名> --require-clean`，逐组执行，退出均为 0。每组核对 result.json 中的提交、源摘要、实际命令、退出状态、步骤日志及跟踪文件身份。环境 PATH 包含 /usr/lib/llvm-18/bin 和 ~/.elan/bin。AArch64 使用 Ubuntu qemu-system-arm 8.2.2 的临时解包文件，PRIMA_QEMU_AARCH64 指向加载本地运行库的脚本。网络测试允许绑定本地 UDP 端口。

|组|通过步骤|范围|
|---|---:|---|
|host|9|根与 x86_64 工作区、SMP 压力宿主、Python 与材料负例|
|lint|3|工作区检查、lint、tcb|
|docs|3|自测、生成、一致性|
|bios|4|SMP 运行与压力、shootdown、默认 36 程序 72 轮；T1、N1、R3 各两轮通过|
|linux|8|静态与动态、路由、隔离、白名单、代理、LibOS 测量|
|gate|9|入口与专用场景|
|gate-audit|7|入口、返回、调度和中断七处注入|
|domains|17|跨域、撤销、IOMMU、恢复、网络、存储、监督者、驱动死亡|
|formal|25|lake build、23 项 Checks、句柄细化变异测试|
|aarch64|3|接口、lint、QEMU 62 项两轮|
|smoke（包外）|2|W5、compat|

- 从 target/ci 各组选择唯一匹配该干净提交的通过轮次，复制到忽略目录的 runs 子目录。调用 package_evidence.package 和 verify 后再以 `python3 -B scripts/package_evidence.py --verify target/ci/stage7-1/0d45722/evidence.tar.gz` 复核，退出 0。十组 120 份跟踪，SHA-256 为 `c45162852ea5c150f9e0e2b507ee82a23af382963fdce1dc5b3be44751eb8780`，不含二进制镜像。
- 初次 Cargo 材料打包拒绝非根成员。现按 Git 中的工作区清单核对 x86_64 八个成员，明确收录 vendor/redoxfs 的清单和 LICENSE，拒绝其他未登记路径。`python3 -B scripts/package_cargo_materials.py --output target/ci/stage7-1/0d45722/cargo.tar.gz` 和相同路径的 `--verify` 均退出 0，SHA-256 为 `f9ae971c007149b8878d1c383227bafe157f10ad161bc88c230314b6f393b21c`。140 个包中 115 个来自 registry。bootloader-boot-config、bootloader_api、r-efi、range-tree、seahash 的发布归档仍缺许可证或 NOTICE 候选文本。材料索引不证明镜像链接关系或发行合规。
- `python3 -B scripts/bench_baseline.py --runs 5 --label local-0d45722 --linux-elf "$PWD/target/ci-inputs/busybox/usr/bin/busybox" --require-clean` 退出 0。N1、I1、G5、C1、L1 各 5 次独立调用、每次 2 轮，25 次通过，0 次失败。再调用 bench_baseline.summarize 从每类 10 份归档核对摘要并重算，与 manifest 全部相等。清单 SHA-256 为 `ec5e6de42f1175e3c5c563c5ff2233493dd50ce1744a40bf23469acbfe40b54d`。单核本机，baseline_eligible=false，未声称独立 runner、2/4 核方法或冻结阈值。

### 交接复核

在干净候选上用 stage7_1_manifest.py collect 和 verify 生成并复核清单，均退出 0。保留历史对照 `0fa3510` 的 dirty 事实。首次完整检查退出 1，四项差异。清单工具把 qemu_args 的第一个 args.extend 当成调试参数，实际是可选 rtc-utc 分支。修正工具在候选之外先运行，只读取 PRIMA_QEMU_DEBUG_LOG 分支，包含负例的 9 项清单单测通过。调试参数恢复为 -d int,cpu_reset -D，超时常量未变化。用修正工具对同一候选重新采集、复核及执行以下检查，退出 1，剩余三项。工具修正和本说明晚于上述机器候选，不能将该候选的 CI 结果记到后续提交。

```sh
d=target/ci/stage7-1/0d45722
python3 -B scripts/stage7_1_handoff.py check --complete \
  --candidate 0d457228d201a5857eec6c178cebbdbd6fd3a70e \
  --candidate-manifest "$d/corrected.json" \
  --baseline-manifest target/ci/stage7-1/baseline-manifest-0fa3510.json \
  --ci-root target/ci --evidence-package "$d/evidence.tar.gz" \
  --cargo-package "$d/cargo.tar.gz" \
  --g6-manifest target/g6-baseline/local-0d45722/manifest.json --json
```

1. groups.formal 从 23 步变为 25 步，增加 AuditArchive、AuthoritySlot。新步骤通过，未删减以迁就旧清单。
2. inputs.aarch64 的启动脚本和旧可执行文件路径、哈希不同。实核脚本调用的 ELF SHA-256 为 `b488eab6024f00b2485256042f7d817732b8fc280f8d0a01b8728cb604699ad5`，与旧清单相同。保留入口差异。
3. rows.linux_reference.files 中 stage6 与 libos-bench 的两个 initramfs 和两份参考日志变动。候选初末清单比较同样检出该组变化。xtask/src/linux.rs 从新建目录用 busybox cpio newc 打包，归档有 mtime。Stage6 串口含关机时刻，LibOS 样本含逐次周期数。旧清单仅存身份，无法据此证明全部变化都来自时钟。功能验证通过不证明生成文件逐字节相同。

[联合计划](../plans/2026-12-21-stage7-1-consolidation.md)仍要求已签署的阶段 7 配置、同配置原生与 Linux 五步联验、R1–R7 逐项关闭、冻结性能口径与独立复核。P6 和拆分 CI 无法替代这些条件。未签署阶段 7 或 7.1，未授权向阶段 8 交接。

## 阶段 7 句柄证明复核账本

按 [Rattle §5.1](../specs/2026-12-23-rattle-design-adoption.md) 在 `b6034d2` 的 Git 归档中重放，使用本地缓存和锁定的二进制。与 `8f38779` 的相关输入相同。未修改生产源码、定理或检查器。

| 项目 | 实测及边界 |
|---|---|
| handle.next_generation | [Rust 方法](../../../kernel/src/handle.rs)经[提取入口](../../../lean/refinement/source.rs)返回 u32 受检加一。宿主 `cargo test --locked -p prima-kernel-core next_generation_stops_at_exhaustion` 退出 0，命中 1 项，覆盖 1、MAX−1、MAX，分别返回 Some(2)、Some(MAX)、None |
| 新鲜度 | [源码和生成物摘要](../../../lean/refinement/source-manifest.json)及[工具链锁](../../../lean/refinement/toolchain.lock.json)。Rust nightly-2026-11-25、Aeneas nightly-2026.12.23-6aaefc2、Lean 4.36.0。隔离目录执行 `python3 scripts/check_handle_refinement.py --regenerate` 退出 0。环境的 diff 不支持 -r，改用 cmp 逐文件核对 Funs、Types 和清单，均相同 |
| 证明 | [source_successor_refines](../../../lean/refinement/Refinement/Handle.lean) 对任意源句柄成立。source_release_generation_refines 另要求[抽象释放](../../../lean/Formal/KernelHandle.lean)成功。5 条定理审计通过，公理限 propext、Classical.choice、Quot.sound |
| 反例 | `python3 scripts/check_handle_refinement.py --mutation-test` 退出 0。无条件重置和仅耗尽时重置为 1 均进入 Lean，Handle.lean:38 的 source_successor_refines 无法用 rfl 证明。构造器接受零代次在第 78 行 source_constructor_refines 失败 |
| 待复验 | 只在隔离副本向 kernel/src/handle.rs 追加注释，执行 `python3 scripts/check_handle_refinement.py` 退出 1，命中 source/extraction manifest is stale。该副本标为待复验。生产输入、模型、生成物、锁或证明改变须重放，规范变化须另审 |
| 信任边界 | 依赖 Rust 前端、Charon/Aeneas、core 模型和 Lean 内核。未证明所有调用点、真实槽表、并发回收、机器码或硬件行为。未完成独立审阅 |

复现时将 `git archive b6034d2 lean kernel/src/handle.rs scripts/check_handle_refinement.py` 解到空目录，链接已按[原报告](../../../archive/reports/2026-10-31-rust-handle-source-refinement.md)准备的 target/aeneas、lean/.lake 与 lean/refinement/.lake，以本轮工具链锁为准。在该目录运行上表 Python 命令，最后才注入过期注释。宿主测试在完整仓库执行。

## 7-0 与 7.1-D 参考镜像和交接输入

`8f38779` 将 xtask 的参考归档改为从指定文件按调用顺序生成 newc，固定 inode、权限、属主、时间与对齐，gzip 使用 -n。运行前设置 PRIMA_LINUX_ELF 为仓库下 target/ci-inputs/busybox/usr/bin/busybox 的绝对路径。按以下顺序执行两次，第一遍从相同 xtask 代码的工作树开始，第二遍在提交后执行，四次命令均退出 0。

- `cargo run -q -p xtask --features linux-probe -- test-linux` 每次参考 11 项、Prima 11 项各两轮。stage6-initramfs.cpio.gz 两次 SHA-256 均为 `6e4cf47cc711d08eea637b0b0dc11175ecb73f541c4cebc98e2dde5d8a798147`。
- `cargo run -q -p xtask --features libos-bench -- test-libos-bench` 每次参考端 64 个样本、Prima 两轮各 64。libos-bench-initramfs.cpio.gz 两次均为 `9552b120b465e41986527fa7054cb37d3ace79b531941411a895316f615fdb4d`。

两个归档分别逐字节相同。两份串口日志分别去掉关机时刻和 S7LTIME 的起止数字后相同，原始哈希仍不同。留存 target/p71-replay/{1,2}。只覆盖本机此次重建，未重生成 cow_write_fault 入库基线。交接比较保留原始差异，增加 BusyBox 身份、缺失分组与错误内容检查。完整模式另拒绝脏基线、未解析输入或缺少参考文件。历史 0fa3510 脏基线仍不能通过交接。

## 7-B 与 7.1-R2 跨核唤醒计时

承接[多核竞争复核](2026-12-27-stage7-1-r2-smp-contention-review.md)和[锁修正](2026-12-27-stage7-1-r2-h1-h2-remediation.md)。`8f38779` 四组共 60 轮及原比较器均退出 0。核对 D 四核第 2、3 轮，任务 17、16 的 wake_max 分别为 18446744073709538386、18446744073709528726，超过各自累计值。旧版先取 now 再交换待处理时间戳，期间发布的新值可能晚于 now，wrapping_sub 会产生此类结果。无法从旧日志唯一还原交错。保留 target/smp-curve-variants/local-8f38779，撤回其 D 组延迟作为有效数据的资格。

`3646b72` 只在 smp-curve-diag 中先领取时间戳再读带 LFENCE 的 TSC，后续发布留给下一次恢复。空槽或逆序不计入匹配，计数是下界。检查器新增全局和逐任务极值一致性、匹配数和高位回绕检查，复查旧包在 D 四核第 2 轮拒绝。另行核对 parked 与 restored 时，早期自查曾假定必须相等，旧包 7 轮相差 1。现行 xtask stress 契约为 0 < restored ≤ parked，采样点并不保证全部结算。保留差额，不据此证明无遗留。

按 A、B、C、D 顺序串行运行，分别取未绑定、绑定 0/2/4/6、同绑定且在 1/3/5/7 各加一个忙循环、未绑定且启用诊断。每组 1/2/4 vCPU 各 5 轮，默认超时。命令中的 label 分别为 local-8f38779 与 local-3646b72。

```sh
for v in A B C D; do
  python3 -B scripts/smp_curve_variants.py --variant "$v" --label "$label" --runs 5 --require-clean
done
python3 -B scripts/smp_curve_variants.py --compare "target/smp-curve-variants/$label" --runs 5
```

修复版四组和 compare 均退出 0。各组另执行 `python3 -B scripts/bench_stats.py --smp-curve "target/smp-curve-variants/$label/$v" --json "/tmp/p71-fixed-$v.json"`，退出 0。由每轮 cycles 用 statistics.median 重算与归档、bench_stats 全部一致。

| 组 | 1 核 cycles 中位数 | 2 核 | 4 核 | 4 核相对本组单核 |
|---|---:|---:|---:|---:|
| A | 6548982573 | 6141707943 | 7184458428 | +9.70% |
| B | 6601293825 | 6296594556 | 6216759192 | −5.83% |
| C | 12356733963 | 11190665934 | 11846830611 | −4.13% |
| D | 6227563209 | 6254379936 | 7492755270 | +20.32% |

60 轮均为 16 fork、16 exec、owners=1、shootdowns=confirmed。A 单核第 4 轮、B 双核第 4 轮、C 四核第 2 轮 parked 比 restored 多 1，其余相同。D 组每轮 24 条任务记录，双核第 3 轮 issued 比 matched 多 1，原因未单独定位，其余相等。以下诊断为 TSC，锁等待按各核累计，恢复间隔覆盖整轮，不等于任务饥饿时长。

| D vCPU | lock_wait_tsc 中位数 | 最大恢复间隔 | 最大匹配唤醒延迟 | 域 charged 范围 |
|---|---:|---:|---:|---:|
| 1 | 0 | 1466099187 | 0 | 1474247328–1497073642 |
| 2 | 25142085402 | 3874157931 | 782913936 | 1671190026–1924481110 |
| 4 | 55300719033 | 5986070265 | 248802834 | 2052804843–2318183671 |

本次无回绕异常。任务 active_tsc 包含空闲与切换，不能推导逐任务实际扣费。四核基线慢于单核，插桩额外开销未扣除。未冻结数值预算，不据此关闭 R2 或签署 7-B。

本轮验证均退出 0。参考归档变更后执行 `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`python3 scripts/check_workspaces.py`、`cargo xtask lint`。诊断变更后执行 `python3 -B -m unittest discover -s scripts -p 'test*py'`（203 项）、`cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-curve-diag`（678 通过、1 忽略）、`cargo xtask lint`、`cargo run -q -p xtask --features smp-stress -- test-smp-stress`（2/4 核各两轮）。旧候选十组 CI 和 G6 不转记到新版本。尚无签署的阶段 7 对照，未执行同配置五步联合验收。

## 7.1-R2、R3、R4 联合复测

本节以 `19cc630` 为改动前版本。首次候选 `957f57a` 的 60 轮曲线、P6 两种配置和三种驱动接管配置均通过。复查发现原始 SMPQ 有逐槽金额，汇总 JSON 遗漏该字段，且计时钩子与任务 0 共用计数。保留首轮，修正后在干净提交 `41e454a` 重建。

### 计费核对与性能

仅在 smp-curve-diag 镜像中，于 LIVE 锁内按任务槽累计每次 charge_interval 的完整 stop−start 纳秒，独立记录显式 tick。按同一锁下的快照输出 SMPQ 与 runtime charged。xtask 检查字段顺序、重复、溢出与总额，bench_stats 和 smp_curve_variants 重算并逐槽核对归档。相同金额在两个槽之间转移的篡改也会被拒绝。数值按任务编号累计，复用槽位不区分代次。计时钩子未细分给任务，不能由总额守恒推出所有计费区间无重叠。

沿用上节命令，label 为 local-41e454a，执行顺序 D、A、B、C。原始记录位于 target/smp-curve-variants/local-41e454a。每种配置 5 轮，四组、compare、逐组 bench_stats 和独立中位数核对均退出 0。

| 组 | 1 核 cycles 中位数 | 2 核 | 4 核 | 4 核相对单核 |
|---|---:|---:|---:|---:|
| A | 6881754747 | 6987470175 | 9031336650 | +31.24% |
| B | 6693610665 | 6877198146 | 7470696891 | +11.61% |
| C | 12510091587 | 11560442271 | 13759533438 | +9.99% |
| D | 5899446357 | 5814249714 | 7160513388 | +21.38% |

60 轮各完成 16 fork 和 16 exec，owners=1，shootdowns=confirmed。A 四核第 2 轮和 C 双核第 3 轮 parked 比 restored 多 1。D 组每轮有 24 条 SMPT，26 个任务槽连同 t0 和 ticks 的金额逐轮对平，t0 为零。双核第 3、5 轮 issued 比 matched 多 1，最近一次唤醒覆盖、逆序时间戳和观察窗口结束尚未区分。未将其判为丢唤醒或已定位根因。单、双、四核最大恢复间隔分别为 1460591265、4160381841、6606243903 TSC，锁等待累计值中位数分别为 0、25236897336、55765584504。A 四核相对单核的耗时增幅从前次 9.70% 变为 31.24%，无冻结预算，不声称可扩展性达标。

### 设备失效与结算

承接[撤销复核](2026-12-27-stage7-1-r3-cross-layer-revocation-and-reclaim.md)、[恢复复核](2026-12-27-stage7-1-r4-service-recovery.md)及[契约裁定](2026-12-27-stage7-contract-alignment.md)。P6 的 CCMD 与 IOTLB 注入点从读完确认后前移至真实寄存器写出后、首次读完成状态前。返回 InvalidationPending 时保留 DID 和 BDF。再次进入时先等空闲，再发新命令并校验实际失效粒度。宿主负例检查延迟路径没有读取完成、忙转空闲和错误粒度拒绝。QEMU 证明软件未收到确认时拒绝提前复用，设备模型内部可能已同步完成，未模拟真实硬件延长忙状态。

驱动结算按 slot、epoch 核对身份。重复成功需要注销、五项销毁和 drop 完成，且无遗留失败。隔离调用不能覆写其他代次或降级已结算记录。宿主负例覆盖错代、错槽和空替代记录。只约束存活管理器内的单条账本，管理器死亡后的销毁权移交仍开放。

各命令均退出 0。以 `cargo run --locked -q -p xtask --features "$feature" -- "$command"` 重放。

| feature | command | 覆盖 |
|---|---|---|
| r1-p6-probe、r1-p6-pressure 分别运行 | test-r1-p6 | 每配置 2/4 核各两轮，合计 8 轮 |
| driver-death-r4,smp-runtime | test-driver-death-r4 | 2/4 核各两轮 |
| driver-death-revoke | test-driver-death-r4 | 2/4 核各两轮，动态 ELF |
| driver-death-dyn | test-driver-death-r4 | 单核两轮，原生动态 ELF |

`python3 -B -m unittest discover -s scripts -p 'test*py'` 204 项通过。以 `cargo test --locked -p xtask` 和 `cargo test --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-curve-diag` 复测通过（后者 679 通过、1 忽略）。首轮工作树 `cargo test --locked -p prima-user --features driver-death-r4` 101 项通过，内核 r1-p6-probe、r1-p6-pressure 各 677 通过、1 忽略。三个 stage7_1 脚本 state_auth_check、compat_replay、r1_p6_joint 分别执行 --check 均退出 0，分项结果不能替代同镜像五步联合验收。

### 十组 CI、G6 和未通过的交接检查

本机干净候选 `41e454a9df5a6194336707365171d701b2ea9789`，files_sha256 为 `c6967be877772b40da20161ed8939787733e7fa1fc2e75158ad6c82252e15537`。沿用前文 LLVM、Lean、QEMU 和固定 Linux 输入。串行执行 `python3 -B scripts/ci.py "$group" --require-clean`，host 9 步、lint 3、docs 3、aarch64 3、formal 25、bios 4、linux 8、gate 9、gate-audit 7、domains 17 共 88 步均退出 0，另跑 smoke 2 步退出 0。默认 BIOS 36 个程序、72 轮，N1 和 R3 均两轮通过。未延长超时。本轮无真实 QEMU 超时，未据此宣称历史偶发超时已彻底修复。

- 以 `d=target/ci/stage7-1/41e454a` 保存输入输出。前文清单 collect、verify 和十组证据打包验证通过，120 个 trace。执行 `python3 -B scripts/package_cargo_materials.py --output "$d/cargo.tar.gz"` 及同脚本 --verify，均退出 0。140 个包含 115 个 registry 包。bootloader-boot-config 0.11.17、bootloader_api 0.11.17、r-efi 6.0.0、range-tree 0.1.1、seahash 4.1.0 仍缺随包声明正文。两包均未包含可发布镜像。
- `python3 -B scripts/bench_baseline.py --runs 5 --label local-41e454a --linux-elf "$PWD/target/ci-inputs/busybox/usr/bin/busybox" --require-clean` 退出 0。N1、I1、G5、C1、L1 各 5 次，每次两轮。独立调用 bench_baseline.summarize 从 50 轮归档重算，各项与 manifest 一致，artifacts 重算 80 项一致，保留失败数 0。baseline_eligible=false，不具备指定 runner 的签署或 2/4 核方法审批，不能冻结 G6。
- 复用前文 `stage7_1_handoff.py check --complete`，候选改为上述完整提交，候选清单为 `$d/end.json`，证据和 Cargo 使用该目录同名包，G6 指向 `target/g6-baseline/local-41e454a/manifest.json`。退出 1。历史 0fa3510 清单为脏树，另有 groups.formal、inputs.aarch64、rows.linux_reference.files 三项差异，原因和限制见前文。候选 initial 与 end 的内核包、内核及两份 initramfs 哈希一致，两个原始串口日志不同。未替换历史基线，未排除变化字段。
- 仍缺正式阶段 7 退出对照、G6–G8 所需门槛与独立评审、R1–R7 逐项关闭、Linux 动态应用同实例跨故障和原生 A/Linux B 同配置五步场景。compat_replay 明确返回 unverified_combination_gap。以上各项继续阻止交接。后续仅登记证据的文档提交不继承候选的整套机器验证。

### 7.1-D G6 归档自动复算

2026-12-30 在 `067de29` 的工作树加入交接复算。完整模式按采集目录核对文件集合、大小与 SHA-256，拒绝符号链接，按成功运行及重试编号核对命令日志、L1 参考日志和两轮串口文件。逐轮重读串口，核对种类、样本数、Hz、cycles 和 ns，再核对各项汇总。部分模式仍只检查 G6 清单资格。文件一致性检查不能证明采集机身份或独立运行的真实性。

- `python3 -B -m unittest discover -s scripts -p 'test*py'` 退出 0，206 项通过。负例包括文件内容改变、缺失归档、错用另一运行的路径、错误频率、命令摘要、缺轮与汇总偏差。根与 x86_64 工作区 `cargo test --workspace`、`python3 scripts/check_workspaces.py`、`cargo xtask lint` 均退出 0。
- 复用上节 `41e454a` 全部输入执行 `python3 -B scripts/stage7_1_handoff.py check --complete` 并加 `--json`，G6 五项各五次两轮，`verified_artifacts=80`。整体退出 1，共 10 项问题。历史脏基线与三项差异仍在，另有当前源码与候选清单不符（含 AArch64 输入）、工作树非干净、CI/G6/证据包/Cargo 包四项源码摘要不符。保留全部拒绝条件。本次只复算历史归档，未重采 QEMU 或冻结门槛。

### 7.1-A QEMU 入口复核

2026-12-30 在 `33c45b5` 工作树补齐双架构 QEMU 入口校验。清单比较核对路径和 SHA-256，默认 verify 即使跳过宿主版本探测也重新读取已登记入口。完整交接拒绝缺少任一架构入口、摘要格式错误或 AArch64 入口与 CI 输入不一致的清单。若入口是脚本，摘要仅覆盖脚本自身，不推断下游 ELF 身份。

- 在 `target/ci/stage7-1/` 下选取 `baseline-manifest-0fa3510.json` 和 `41e454a/end.json`，从仓库根运行 `python3 -B scripts/stage7_1_manifest.py compare` 加两份清单路径，退出 1。除源码与已登记三项差异，新增 `qemu_binaries.qemu-system-aarch64`，与 `inputs.aarch64` 指向同一入口变化。两份历史清单的 x86_64 入口与本机摘要一致。
- 同脚本 `verify target/ci/stage7-1/41e454a/end.json` 退出 1，检出工作树与源码版本变化及 AArch64 两处差异。本机缺少该临时启动脚本，PATH 也找不到对应程序。未重跑 QEMU，未更换历史对照。
- 上节 Python 全套 207 项、两套 Rust 工作区、工作区检查和 lint 均退出 0。负例覆盖同路径换摘要、缺入口和跨字段不一致。

## R4 结算能力顺序校验

2026-12-31 在 `362c545` 加工作树改动上复验。此前只按槽位与代次匹配，另一组已注销并释放五项的记录也能被当作原记录的重复成功。现在管理器在建账时固定五个句柄的顺序与 generation，drop 后仅保留数值用于比较。隔离和结算均核对身份。宿主用两套模拟传输验证反序替换无法更改归属、触发回收或冒充已完成，原记录仍允许幂等确认。

以下命令退出 0。

- `cargo test -p prima-user --features driver-death` 通过 102 项，`python3 -m unittest discover -s scripts -p 'test_stage7*.py'` 通过 85 项。
- `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`python3 scripts/check_workspaces.py`、`cargo xtask lint`。
- `PRIMA_QEMU_AARCH64="$PWD/target/ci-inputs/arm-qemu/usr/bin/qemu-system-aarch64" cargo xtask test --arch aarch64` 两轮各 62 项。直接使用 8.2.2 可执行文件，历史入口差异仍保留。

`python3 scripts/stage7_1_handoff.py check --complete --candidate $(git rev-parse HEAD) --ci-root target/ci` 缺项检查退出 1。未提供清单对、证据包、Cargo 包与 G6 清单，也没有匹配当前改动的干净候选 CI。管理器内存中的身份不能跨任务验证，不提供死亡移交。未复验同配置五步，未签署。

### x86_64 回归进度

`cargo run -p xtask --features driver-death-r4 -- test-driver-death-r4` 与 `cargo xtask test` 首轮退出 1，PATH 缺少 llvm-ar，Linux 网络参考检查也失败。加入 `/usr/lib/llvm-18/bin` 后，驱动接管单核两轮通过，退出 0。沙箱内 BIOS 套件退出 1，65 轮通过，Linux N1、R3 参考检查失败（R3 绑定回环 UDP 返回 EPERM），V2、W7、W7b 首轮均超出 30 秒。保留原时限，沙箱外完整复测在记录时尚未结束，不能据此关闭回归。

## 撤销确认与逐槽结算

基于 `a3aa0ed` 的工作区。原先只有 xtask 核对死亡、撤销、探针结束三条见证的唯一顺序。启用 `driver-death-revoke` 时，管理器现在确认旧实例死亡后开启窗口，仅接受指定另一域任务代次的一次成功回复。提前、重复、失败或打开服务时仍缺失确认，均阻止正常结算。已有失败标志时禁止经 ServiceReady 重置预算。该场景只覆盖另一域四轮私有段撤销，不证明在途请求撤销或 DMA 双失效。

隔离记录新增五槽快照。`settle_slots` 从低位起每槽两位，0 未收到、1 持有、2 已销毁待 drop、3 已释放。只收到第 3 号槽时，其余四槽均不得报释放。宿主逐一注入注销、五次销毁及五次 drop 失败，核对记录与实际槽位。快照不包含可用能力，不能跨管理器续做。

### 工作区验证

- `cargo test --workspace` 1018 项、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` 720 项、`cargo test -p prima-user --features driver-death` 104 项均退出 0。`python3 scripts/check_workspaces.py` 与 `python3 -m unittest discover -s scripts -p 'test_stage7*.py'`（85 项）退出 0。
- 首次 `cargo xtask lint` 因新增测试按下标遍历触发 Clippy，改为 enumerate 后 lint 和驱动测试均通过。以下 x86 命令将 `/usr/lib/llvm-18/bin` 置于 PATH 开头。
- `PRIMA_QEMU_AARCH64="$PWD/target/ci-inputs/arm-qemu/usr/bin/qemu-system-aarch64" cargo xtask test --arch aarch64` 两轮各 62 项通过。
- `python3 scripts/stage7_1_handoff.py check --complete --candidate $(git rev-parse HEAD) --ci-root target/ci` 退出 1，missing=5、problems=18。基线工作区含改动，缺少匹配干净候选的 CI 和交付材料，未签署。
- 沙箱外运行 `cargo xtask test` 退出 0，36 个程序共 72 轮通过，含 N1、R3 参考检查与 V2、W7、W7b。沿用原超时，本轮未复现历史超时，根因仍未确定。
- BIOS 运行期间另两项命令因镜像锁退出 1，未进入 QEMU。等待锁释放后串行重跑，`cargo run -p xtask --features driver-death-revoke -- test-driver-death-r4` 退出 0，2 核两轮另一域窗口内完成 14、17 次，4 核两轮 10、9 次。`cargo xtask test-r1-p6` 退出 0，2 核和 4 核各两轮通过。两种镜像的结果不能合算为同配置五步验证。

## 管理器死亡与结算移交

测试源为 `git archive 7e1df5544c7d95fc6b6f8b5e81aaa481a07947f5` 加本节所述工作区改动。使用单独构建目录，以免影响下文干净候选。诊断配置扩展了[驱动死亡契约](../specs/2026-12-26-driver-task-death-recovery.md)的实验范围，默认配置不启用。没有把新增角色写成已批准的生产授权。

### 权限和时序

旧管理器把五个旧段的 Derive 与 SegDestroy 副本交给独立结算任务。worker 仅获原有读写和派生权限。结算任务从委托的发送能力固定管理器完整 cookie，核对消息发送者代次，记录 worker 完整身份、五个本地能力及各槽物理页。两个故障窗口分别运行。

- **激活前**。旧管理器绑定 worker 后自毁，未发 ACTIVATE。worker 非阻塞检查消息和管理器代次，核对仍登记的五个旧页，向结算任务逐槽回传地址。结算任务核对来源、顺序、管理器消失和未释放计数，验证派生读取权返回 Denied、派生销毁权成功。仅释放验证用副本，旧段仍隔离。
- **部分回收后**。先验证设备停止、失效、读回、旧完成拒绝、worker 解除登记及新旧页不重叠。管理器注销额外登记，销毁并 drop 第一个段后发送检查点并自毁。结算任务验证死亡后仅 drop 自己持有的首槽副本，再按原有有界重试规则销毁其余四段并 drop。零余额仅指这五个旧段句柄。未把管理器死亡认作硬件确认，未报告 ServiceReady。
- **监督者审计满**。原逻辑在 Stopped 时遗漏待结算代次。现在只要仍有实例且缺停止或 DMA 确认，查询保留原代次，组销毁不清除它。双确认后预算耗尽的正常停止仍无待结算项。

限制包括检查点发出前的任意断点、消息缺失时结算任务的阻塞接收、结算任务再次死亡、跨重启恢复和普通服务镜像接线。没有证明任意指令处的恰好一次恢复，也不能将这两个窗口外推为五步联合验收。

### 故障注入与回归

初版结算任务轮询触发 `custody_invalid`、`takeover_timeout` 和 `activation_timeout`，未释放五个旧段。后改为按协议阻塞接收并限制消息条数，未增加 QEMU 时限。宿主测试覆盖首段重复销毁、后继首槽 drop 首次失败后续做、错误见证次序及审计耗尽等情形。下列最终命令均退出 0。

| 命令 | 结果 |
|---|---|
| `cargo test --locked -p prima-user --features driver-manager-settle` | 106 项 |
| `cargo test --locked --workspace` | 1021 项 |
| `cargo clippy --workspace --all-targets -- -D warnings` 和 `cargo clippy -p prima-user --features driver-manager-settle --all-targets -- -D warnings` | 通过 |
| `cargo run --locked -p xtask --features driver-manager-loss -- test-driver-manager-loss`，另加 `,smp-runtime` 复测 | 1、2、4 核各两轮，隔离五段并确认保管权 |
| `cargo run --locked -p xtask --features driver-manager-settle -- test-driver-manager-loss`，另加 `,smp-runtime` 复测 | 1、2、4 核各两轮，先释放一段、后继释放四段、余额为零 |
| `cargo run --locked -p xtask --features driver-death-revoke -- test-driver-death-r4` | 2、4 核各两轮正常接管 |

### 五步场景的组合失败

隔离副本开发期间以固定 busybox 作为 PRIMA_LINUX_ELF。首次命令因同一目录的镜像锁被占用而未运行，改为串行。以下均为诊断，退出 1。

1. `cargo run --locked -p xtask --features linux-proxy-lean,shootdown-probe,driver-death-revoke -- test-abi-isolation` 默认单核在 `shootdown-cpu-count` 拒绝。
2. 临时将 Linux 捕获入口改为双核 `qemu_args_sched(image, 2)`。出现 `SMP|PASS`，但[入口](../../../arch/x86_64/entry/src/main.rs)在失效探针完成后直接退出 QEMU，未进入用户态。已撤销该诊断改动。
3. 去掉 `shootdown-probe` 的对照轮记录原生持有 8 个 OFD、第 9 次返回 errno 24。Linux 到达代理服务后 120 秒超时，未确认另一域进展。该轮本身不含延迟确认，不满足步骤 3。

[五步联合计划](../plans/2026-12-21-stage7-1-consolidation.md)仍需在进入用户态的配置中实现可控失效延迟，串联同一服务的双域压力、在途撤销、提交后丢回复与清理对账。保留已有独立探针的退出语义。

## 九轨技术复核与签署意见

签署人 **OpenAI Codex（实现参与者）**，2026-12-31。签署结论为**暂不通过阶段退出及交接**。按项目方要求记录本次技术判断。未获得组织级独立签署材料，不代签 G8。依据[九轨退出条件](../../authority/implementation-stages.md#九轨退出条件)和[G7、G8 评审索引](2026-12-26-stage7-g7-g8-mapping-review.md)逐项区分已有证据和待复核范围。

| 轨道 | 复核意见 |
|---|---|
| 7-0 | 本地基准不能冻结指定 runner 的性能门槛，源证据包不授予二进制发布资格。 |
| 7-A | 双 ABI 白名单和隔离探针单独核查。组合轮未证实压力下 Linux 完成相同负载。 |
| 7-B | 分开检查 SMP 运行时、压力和 TLB 专用镜像。后者直接退出，不能证明用户态失效窗口。 |
| 7-C | 配额拒绝、退还与历史占用需要分别核对。五个旧段余额不能替代整域账本。 |
| 7-D | 保留停止、失效和销毁三个时点。私有段撤销不覆盖服务中已排队的派生授权。 |
| 7-E | 仅认可冻结程序与库的动态装载样本。未扩大 Linux 动态应用跨故障覆盖。 |
| 7-F | 新测试只覆盖虚拟设备登记与旧段权限。盘启动、重启持久性、网络驱动需按原报告分别复核。 |
| 7-G | 两个移交窗口通过。仍缺普通配置接线、其他中断点及恢复后的完整请求和余额核对。 |
| 7-H | 仅核对 AArch64 单核机制见证，不据此推导多核、驱动或应用兼容性。 |

## 干净候选 7e1df55 的交付检查

本节只覆盖 `7e1df5544c7d95fc6b6f8b5e81aaa481a07947f5`，源码摘要 `50c908338db7b62058b0c12dbd95128cf5818fa38d53dfe719096bed3e95daf0`。上文新增结算管理任务及本报告在该提交之后，未计入该候选的 CI 和交付包。

- 在工作区仍干净时，用 `python3 -B scripts/ci.py <group> --require-clean` 串行运行 host、lint、docs、aarch64、formal、bios、linux、gate、gate-audit、domains 和单独 smoke，全部退出 0。BIOS 36 个程序共 72 轮。使用本地缓存、LLVM 18、Lean 两线程、仓库 target/ci-inputs 内的 arm-qemu/usr/bin/qemu-system-aarch64 与 busybox/usr/bin/busybox。
- `d=target/ci/stage7-1/7e1df55`。用 `stage7_1_manifest.py collect` 保存 initial.json 和 end.json，末次 verify 退出 0。十组通过记录复制到 `$d/runs`。用 `package_evidence.py --revision 7e1df55 --evidence-root "$d/runs" --output "$d/evidence.tar.gz"` 构建，复核通过，120 条轨迹，SHA-256 为 `dc966510a00abf21e3f91ca5dce9c76a29a1d2a4a6f0a6c17be829bf27405334`。用 `package_cargo_materials.py --output "$d/cargo.tar.gz"` 构建，复核通过，140 个包，仍缺 5 份声明正文，SHA-256 为 `f041e5c1d747264816c44154206376488a609468b70ce06ca5808e26a2a13db8`。两包均无镜像。
- `python3 -B scripts/bench_baseline.py --runs 5 --label local-7e1df55 --linux-elf "$PRIMA_LINUX_ELF" --require-clean` 退出 0。N1、I1、G5、C1、L1 各 5 次、每次两轮，交接复算通过。保留 `baseline_eligible=false`，未冻结阈值。
- 运行下列命令退出 1，缺失输入为零。保留原对照的五项问题。对照源码不干净，formal 步骤集合、AArch64 输入、AArch64 QEMU 可执行文件记录和 Linux 参考文件存在差异。未把本次候选替换为自身对照。

```sh
d=target/ci/stage7-1/7e1df55
python3 -B scripts/stage7_1_handoff.py check --complete \
  --candidate 7e1df5544c7d95fc6b6f8b5e81aaa481a07947f5 \
  --candidate-manifest "$d/end.json" \
  --baseline-manifest target/ci/stage7-1/baseline-manifest-0fa3510.json \
  --ci-root target/ci --evidence-package "$d/evidence.tar.gz" \
  --cargo-package "$d/cargo.tar.gz" \
  --g6-manifest target/g6-baseline/local-7e1df55/manifest.json --json
```

## 注销后的整批接管与配额复测

基于 `9de7754` 的工作树。保留前述失败记录和签署结论。本轮没有生成新候选或重用旧包作通过证据。

管理器完成原有停止、失效与 worker 释放检查并注销额外登记后，发送已经销毁并关闭的连续段数。只有绑定的管理器实例可以发送检查点，接管者确认其死亡后跳过已完成的销毁，仍关闭全部本地副本。宿主逐一覆盖 0 至 5 段，在每个前缀内分别注入注销、销毁和关闭失败，失败不返回检查点，原持有者可以续做。QEMU 只注入 0 和 1 两个位置。零余额只指五个旧段句柄。未验证检查点丢失、任意指令间死亡、接管者死亡或普通服务部署。

原生客户端先读取共享文件，改用同一文件占满八个 Store OFD。Linux 在压力窗口读两次后，原生关闭全部句柄，重新打开八个并确认第九次依然返回 EMFILE，逐个关闭后再读。S7QBASE 和 S7QBAL 记录的是客户端成功打开与关闭的差额，未观测全局资源表。隔离测试在 linux-proxy-lean 与 smp-runtime 同时启用时使用双核多线程 TCG，并核验 AP 轨迹。其他 Linux 命令维持单核。

使用 LLVM 18 和 target/ci-inputs/busybox/usr/bin/busybox。首次启动缺少 llvm-ar，在 PATH 加入 /usr/lib/llvm-18/bin 后重跑。以下命令退出 0。

- `cargo run --locked -p xtask --features driver-manager-handoff -- test-driver-manager-loss` 及追加 `,smp-runtime` 的变体，1、2、4 核各两轮，管理器释放 0，接管者释放 5，余额 0。切回 `driver-manager-settle` 单核两轮，分别为 1 和 4。
- `cargo run --locked -p xtask --features linux-proxy-lean -- test-abi-isolation` 单核配额与故障各两轮。该故障是 Linux 客户端退出，不能证明提交后服务退出。
- `cargo test --locked --workspace` 1021 项，追加 `--manifest-path arch/x86_64/Cargo.toml` 720 项。`cargo test --locked -p prima-user --features driver-manager-settle` 107 项，`cargo test --locked -p xtask --features linux-proxy-lean isolation_` 4 项。
- `cargo xtask lint`、`cargo clippy -p prima-user --features driver-manager-settle --all-targets -- -D warnings`、`python3 scripts/check_workspaces.py` 和 `python3 scripts/stage7_1_compat_replay.py --check`。

### 双核 Gate 唤醒回归

用 `cargo run --locked -p xtask --features linux-proxy-lean,driver-death-revoke -- test-abi-isolation`，另以 `linux-proxy-lean,smp-runtime` 对照。两者均在 AP 上线、原生持有八个 OFD、Linux 首次收到 Gate 请求并输出 S6TASK 后超时，退出 1。保留每轮 120 秒时限。

Gate 完成等待只改变任务状态，多核调度器从所属 CPU 队列选取任务。现在陷入唤醒服务、回复或中止唤醒客户端、门控孤儿清理唤醒等待方时都补做入队。回复路径先提交返回帧并退役请求。首次修复后组合配置配额两轮通过，故障第一轮退出 1，串口出现 `S7LXP|phaseS7AUTH|caller=native;view=linux;errno=13`。存活端现在等到管理器确认故障后另起一行，原有整行顺序判据不变。

最终两条双核命令均退出 0，各自配额和故障各两轮。每轮均校验 AP 上线和完整有序的客户端记录。组合镜像编入驱动撤销特性，但未发起驱动撤销操作。未注入排队后的授权撤销、延迟失效确认、提交后回复前服务死亡或旧回复重投。仍保留五步组合缺口。整批接管与单核结果取自此次 Gate 修复前的专项运行。

最终默认回归 `cargo xtask test` 在沙箱内退出 1，70 轮通过，Linux N1 参考端返回 err=1，R3 参考端返回 EPERM。允许本机回环套接字后原命令完整重跑退出 0，36 个程序共 72 轮通过。此结果覆盖默认 BIOS 套件，未覆盖全部 CI 组。

## 派生授权撤销隔离（revoke 模式）

基于 `ebbc90b` 的工作区改动，非干净候选。五步联合场景步骤 3 的有界版本进入双 ABI 隔离镜像：原生探针建立派生代理授权并保持八个 OFD，Linux 一侧在该窗口内完成两次 cat-shared；管理器在 Linux 报告后放行，探针随后撤销授权并核对失效确认、旧授权拒绝、余额回填与重新授权。

### 实现与判据

- 新增镜像 kind `ABI_ISOLATION_REVOKE = 0x10C`（`0x10B` 已被 CALENDAR 占用，首版误用导致管理器把探针按日历条目处理、场景退化为 mode 0，已改值）与探针名 `abir`。服务管理器按 mode 3 编排：初始仅创建探针，探针 stage 1 后创建 Linux 侧（沿用 `lxqt` 两次 cat-shared 行为），Linux 报告后放行，探针 stage 2 结束并输出 `S7ISO|mode=revoke;held=8;revoked=1;other=linux;progress=1;status=`。
- `Remote` 新增 `close_slot`（发送 `SERVICE_SESSION_PROXY_CLOSE_TAG`，等待 FORK_ACK 作为失效确认，释放本地控制页以解除 Store 侧延迟销毁，随后排空本任务队列中可能残留的过期 COMPLETE）与 `probe_unbound`（无本地绑定的原始提交，拒绝必须来自 Store）。撤销释放的 external owner 同时是 client 记录有效性的前提，撤销后以第二次 connect 重建 client 会话再执行旧授权探测与新授权注册。
- 见证序列（xtask 逐行判定，每模式两轮逐字节一致）：`S7AUTH` → `S7RBASE|slot=0;read=1` → `S7RHELD|errno=24;held=8` → Linux 两次共享读与 `S7LX` → `S7RREV|slot=0;ack=0` → `S7ROLD|errno=13;status=0`（旧槽提交被 Store 以 EACCES 拒绝，撤销前有效的序号也不例外）→ `S7RBAL|refill=8;errno=24;held=0`（撤销释放的句柄回到全局池）→ `S7RNEW|slot=0;read=1;status=0`（新 owner 标签重授权后可读）。新注册复用槽 0；旧槽位引用不得复活旧授权，由 EACCES 拒绝见证。
- `scripts/stage7_1_compat_replay.py` 步骤 3 登记新增该同镜像配置；status 保持 `split_image_partial`，联合五步判定仍为 `unverified_combination_gap`。

### 命令与结果

- `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`cargo test -p prima-user --features driver-death`（105 项）、`python3 scripts/check_workspaces.py`、`cargo xtask lint`（fmt、clippy、零 unsafe、S6-X3 均 PASS）、`python3 -B -m unittest discover -s scripts -p 'test*py'`（OK）、`python3 scripts/stage7_1_compat_replay.py --check`（SELFTEST PASS 13）均退出 0。
- `PRIMA_LINUX_ELF=固定 busybox cargo run --locked -p xtask --features linux-proxy-lean -- test-abi-isolation` 退出 0：quota、fault、revoke 各两轮通过；fmt 前后各复验一次，结果一致。
- `--features linux-proxy-lean,smp-runtime`（双核）与 `--features linux-proxy-lean,driver-death-revoke` 组合在本轮未取得完整通过：见下节失败登记。revoke 模式的双核证据未取得。

### 失败、反例与限制

- 双核隔离套件被预存偶发缺陷阻断：Linux 代理在 `libos/linux/src/entry.rs:329` 的 `connect_v2().unwrap()` 处 panic（S6PANIC，QEMU 退出 35），阻断后续轮次。同一二进制在低负载时段双核 quota 两轮通过、fault 完整见证输出后同点失败；宿主负载升至约 13–14（8 核）后两次配置均稳定在首轮失败。干净基线 `ebbc90b` 工作树复现 3/3，与本工作区行为一致——非本轮改动引入，根因未定位。`connect_v2` 失败以 panic 终结而非受控退出，登记为健壮性缺口；保持原时限与判据，不据此宣称修复或勾选任何轨道。
- 有界范围：撤销由授权持有者自愿发起，且发生在另一域报告之后；入队后执行前的第三方撤销、在途批量请求的裁定、延迟硬件式失效确认仍归五步联合场景与 shootdown/驱动夹具；驱动撤销未并入双 personality 镜像。撤销时请求队列为空（bulk 提交在 Store 内联完成），不能据此推断在途撤销语义。

## 提交窗口死亡隔离（crash 模式）

五步联合场景步骤 4 的有界版本进入双 ABI 隔离镜像：默认 C 客户端（stage5-async 崩溃点探针，`abic`）在同一双 personality 镜像中于 Store 的五个冻结提交窗口（受理前、受理后、Effect 后、执行后、Result 后）各武装一次崩溃并等待管理器替换 Store，五窗口完成后退出；Linux 侧随后在替换后的 Store 上完成两次 cat-shared。窗口裁定（NOT_FOUND/IN_PROGRESS/UNKNOWN/COMPLETE）由 C 客户端自身 `S9ASYNC` 见证承载。

### 实现与判据

- 新增镜像 kind `ABI_ISOLATION_CRASH = 0x10D` 与探针名 `abic`（xtask `test-abi-crash`，要求 `linux-proxy-lean,store-restart`）。隔离 manifest 以 extras 通道追加打包 TTY（C 客户端 stdout 的管理器转发目标）与默认 C 客户端镜像；`run_isolation_round`/crash 轮共用 `run_isolation_image`。
- 服务管理器按 mode 4 编排：创建 C 客户端（先建任务、再绑定/解析 rootfs，创建前多占 cap 槽会越过上限）并登记授权 cookie（`view` 据此下发服务根策略，与普通 C 探针同权）；C 客户端退出报告（`STAGE5_C_PROBE_TAG`）触发 Process 终止、栈/私有数据段显式销毁与授权通道回收（泄漏 Segment 对象或 cap 槽会让后续 Linux 创建越限挂起），置位 stage 1 后创建 Linux 侧，使共享读取落在最后一次替换后的 Store 上；Linux 报告后输出 `S7ISO|mode=crash;windows=5;client=c;other=linux;progress=1;status=` 并以退出码 16/17 结束。
- 内核资源修复一：18 槽任务表的 Dead 记录占位不复用（`find` 不筛状态），mode 4 五次 Store 替换 + C 客户端退出把表推到 17 条，唯一表外 id 因崩溃自毁残留的 Segment 帧被判 busy，`free_id` 耗尽 → `task_create` 返回 ENOSPC(28)。修复：mode-4 Linux 创建走 `reclaim_dead=true`（DG-5-4e 变体，仅在 `free_id` 耗尽时复用 Dead 槽，默认语义不变），`launch.rs` 的 held 装载路径同步改用 `task_create_reclaim`；`reclaimable_dead_task` 优先选无资源残留的干净槽，busy 槽仅为 fallback。
- 内核资源修复二：`MAX_VSPACE_ENTRIES` 2048→2560。mode 4 五次 Store 替换（每次重建重挂代码/数据段与监督者派生段副本）加 C 客户端会话后 guest 装载前实测逻辑映射条目 1648~1729，busybox `cat` 映像+栈 534 页，2048 余量不足。五次替换是场景设计行为，计数为真实增长而非泄漏（`teardown_vspace` 确有 remove）；按既有扩容先例登记，未放宽任何单类容量检查。
- `scripts/stage7_1_compat_replay.py` 步骤 4 登记新增该配置；status 保持 `split_image_partial`，联合五步判定仍为 `unverified_combination_gap`。

### 命令与结果

- 已验证部分（诊断运行中逐条观察）：五窗口 `S9ASYNC|case=crash_before_admit/…/crash_after_result;status=0` ×5 与 `crash_points_dynamic_tls;status=0`、`S9ASYNCDONE|fail=0`、`S7ISOC|case=crash;windows=5;client=c;exit=0;status=0` 全部出现；Linux 代理 `S7LXP|phase=boot/mode/task/connect/session/proxy/serve` 全链就绪，guest 任务创建与 exec 镜像装载成功。
- `cargo test --workspace`、内核工作区测试、`python3 scripts/check_workspaces.py`、lint、`python3 scripts/stage7_1_compat_replay.py --check`（SELFTEST PASS 13）通过；`PRIMA_LINUX_ELF=固定 busybox cargo run --locked -p xtask --features linux-proxy-lean -- test-abi-isolation` 退出 0（quota/fault/revoke 各两轮逐字节通过，含 2560 扩容与 held reclaim 的单核回归）。

### 失败、反例与限制

- `test-abi-crash` 未取得完整通过：guest（busybox cat）在启动探测（set_robust_list/rseq/getrandom/clock_gettime 返回 ENOSYS）后、首次共享读取前发生用户态空指针读（cr2=0x0, err=0x4），fault 后调度器无 Ready successor（其余任务全部阻塞等待 guest），内核在 `cow.rs` fail-stop panic（QEMU 退出 35）。本机连续 7 轮确定性复现。
- 同一 fault 在 `linux-proxy-lean,store-restart` 构建的 mode 1/3 隔离轮同样复现（全新任务 id 亦然），而同代码在 `linux-proxy-lean` 构建（本机与 CI 均验证）完整通过；内核不含任何 store-restart 条件编译——fault 与本模式编排及任务槽复用无关，属 store-restart 构建的 Linux guest 装载后新组合缺陷。此前没有任何测试（含 CI）覆盖 store-restart 构建的 Linux guest 路径（`test-restart`/`test-crash-points` 均为纯探针镜像），基线 `25b0ebb` 在同构建下 guest 装载即 ENOSPC（资源修复前的更早失败点）。根因未定位，如实登记；`test-abi-crash` 未加入 CI 命令清单，不据此宣称步骤 4 联合验证完成或勾选任何轨道。
- 有界范围：崩溃由 C 客户端自行武装且窗口为冻结注入点，非真实异步死亡时序；回复丢失窗口的查询裁定由 C 客户端见证承载，未经 Linux 侧交叉验证；入队后执行前的第三方死亡、延迟硬件式确认仍归五步联合场景与 R4 夹具。

## 双 ABI 堆分配与代理注册复验

2027-01-01（本机时间），基于 `cd23cf5` 的工作树，沿用固定 BusyBox、QEMU 8.2.2 和原时限。以下记录修正前两节对故障位置及镜像内容的判断。初次构建缺少 llvm-ar，后续将 `/usr/lib/llvm-18/bin` 加入 PATH，设置 `PRIMA_LINUX_ELF=$PWD/target/ci-inputs/busybox/usr/bin/busybox`。镜像命令串行执行，并发尝试因产物锁退出 1 后重跑。

### 复现与修复

- 原 `test-abi-crash` 退出 1。QEMU 的最后一次用户页故障位于 BusyBox `0x4c6aa5`，指令读取空的 r12，寄存器所指字符串包括 `cannot create search path array` 和 `Cannot allocate memory`。修正镜像后，带 store-restart 的 quota 仍在相同启动阶段失败。临时诊断在帧注册表 `owner_count == MAX_FRAME_OWNERS` 处命中 2304 上限，随后撤掉诊断。大型镜像配置 `large-frame-registry` 由 linux-proxy-lean 打开，预留一个持久卷块大小的额外归属记录（128 项，共 2432），回收栈随之增长 1024 字节。默认构建、P6 标准与压力配置、域配额和拒绝检查保持原值。此处解决已测镜像的容量不足，未改变 BusyBox 在其他内存不足情形下的行为。
- 原镜像同时打包两份 0x10d 且没有 TTY。现在由默认 C 客户端替代同编号的原生探针，另打包 TTY，按纯字节流转发，避免 CIO/TTY 自检插入首条见证。此时五窗口已通过，第一次 Linux 打开仍返回 EAGAIN。C 客户端原先只确认到水位 3，现核对完 UNKNOWN、ENOENT、COMPLETE 与 ESTALE 后确认水位 8，允许压实日志时回收本客户端序号 1–7 的记录。未跳过任何窗口或重试未裁定的副作用。
- 双核原配置退出 1，`phase=session` 后在 `register_owner` 得到 -110。此前记录将该行误归于 `connect_v2`。Store 在验证管理器和策略后、发布会话就绪前建立并缓存文件视图，代理注册无需承担首次建树开销。原有策略验证、200 tick 等待预算和 QEMU 时限保留。连接或注册失败走管理器失败报告，输出 `S7ERR`，隔离判据拒绝夹带该错误的成功轨迹。未单独测量建树各操作耗时，也未证明所有宿主负载下都不会超时。

### 验证范围

以下命令均从仓库根目录执行。使用 `cargo run --locked -p xtask --features <特性> -- <命令>`。按配置记录，开发轮次不合并成同一候选的完整 CI 结果。

|特性|命令|结果|
|---|---|---|
|linux-proxy-lean,store-restart|test-abi-crash|退出 0，两轮均有五窗口、S9ASYNCDONE、S7ISOC、两次 shared 读取与退出、S7ISO|
|linux-proxy-lean,store-restart|test-abi-isolation|退出 0，quota、fault、revoke 各两轮。该轮采用 2432 条记录，随后将扩容限定到大型镜像并补充代理失败报告|
|linux-proxy-lean,smp-runtime|test-abi-isolation|退出 0，双核 quota、fault、revoke 各两轮，校验 AP|

- `cargo xtask test-process W7` 两轮通过。根及 x86_64 工作区 `cargo test --workspace`、`python3 scripts/check_workspaces.py`、`cargo xtask lint` 均退出 0。另以 `cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features large-frame-registry` 验证扩容配置，662 项通过，1 项忽略。带 linux-proxy-lean,store-restart 的 xtask isolation 过滤测试 4 项通过。
- Linux CI 增加上表三条命令。首次脚本测试的命令数和组合特性解析断言失败，更新后 `python3 -B -m unittest discover -s scripts -p 'test*py'` 通过 207 项。`python3 -B scripts/stage7_1_compat_replay.py --check` 退出 0，五步判定仍为 `unverified_combination_gap`。
- C 客户端退出后才启动 Linux 读取，未验证跨替换同时在途、迟到回复或同配置五步。未把本轮局部复验计作完整 CI、正式基线或九轨签署。

## 7.1-C 单镜像联合试跑

2027-01-01，沿用上节固定 BusyBox。冻结输入对照 `test-linux`（linux-probe，11 例各两轮）和 `test-abi-whitelist`（linux-proxy-lean，两轮）通过。新增专用 `abi-joint` 构建，运行 `cargo run --locked -p xtask --features abi-joint -- test-abi-joint`，退出 1。该入口未加入 CI。

一次启动内，原生与 Linux 先分别读取，再由原生持有 8 个 OFD，第 9 个返回 EMFILE，Linux 再次读取成功。专用 Store 队列延后一个 CLOSE，关闭通道后该请求被拒绝，保留映射时重新打开返回 EAGAIN，解除映射后重新打开成功。随后旧槽拒绝、重新授权和余额复测通过。这里延迟的是客户端解除映射，未验证跨核硬件确认。

首次清理后超时，改为显式销毁临时串口设备后，账本显示一个待回收页。修正代理表项移除后未重试销毁的问题，复跑得到 `S7JLEDGER|phase=1;active=0;pending=0;manager=0`，WAL 从 84 增至 17004 字节。账本只统计 Store 文件、会话、代理和缓冲区及管理器文件会话。随后 120 秒超时，未见第四步首条窗口见证。第五步设计在客户端重放保留的完成消息及来源信息，尚未执行，也不证明内核延迟投递。轨迹检查器的缺项、重复、乱序宿主测试通过。五步仍未通过，未复跑最终工作树的完整回归。

### 同配置五步联合验证通过

2027-01-01 续：定位并修复上节两处故障后，`cargo run --locked -p xtask --features abi-joint -- test-abi-joint`（`PRIMA_LINUX_ELF` 固定 BusyBox）两轮退出 0，`PASS S7JOINT run=1|run=2 checks=33`，串口日志 `target/prima-os/S7JOINT-{1,2}.log`。同一次启动内五步连续完成：对照（`S7RBASE` 与 Linux cat-shared 各两次读取）、配额（`S7RHELD|errno=24;held=8`，Linux 继续读）、撤销（`S7JQUEUE`/`S7RREV`/`S7ROLD|errno=13`/`S7RBAL|refill=8`/`S7RNEW`，`S7ISO|mode=revoke`）、清理（`S7JCLEAN`，账本 `phase=1` 三项归零）、恢复（五个提交窗口 `S9ASYNC` 各 status=0，每个窗口一次 Store 替换，`S9ASYNCDONE|fail=0`，`S7ISOC|exit=0`）、旧回复（`S7JLATE|old=6;new=8;same_slot=1;sender_changed=1;rejected=1;fresh=1`），Linux 在替换后 Store 上读取，账本 `phase=2` 归零。

- **恢复轮停摆与 stdout 丢字节**：C 崩溃客户端 stdout 逐字节经管理器转发 tty 服务。实测第一条 case 行仅 17 字节落串口后其余丢失，且第五窗口前整场停摆（两轮复现，120 秒超时）。17 ≈ 每空间队列上限（`MAX_QUEUED_MESSAGES_PER_SPACE = 16`）加在途一条，疑似 tty 服务停摆后管理器阻塞其满队列；停摆机制未定位。修复仅限 `abi-joint` 诊断配置：管理器在自身消息循环内直接把该字节流写串口（`servicemgr.rs`），默认配置的 tty 转发不变。登记为独立健壮性缺口。
- **第五步旧回复捕获被覆盖**：替换后的 Store 在新会话上从 head=0 重新发布序数；客户端有界零页跳步以同一客户端序号（6）驱动序数 5，替换 Store 合成的跳步完成消息 payload 与保留的旧回复完全相同，使 `joint_sender` 被覆盖为替换后 Store 的 cookie（实测两者同为 `0x1800000005`，旧回复真实发送者为 `0x1700000011`），发送者变更检查失真，probe 返回 58。修复：捕获点只保留第一条合格消息（`prima_async_probe.h`）；后续窗口的跳步完成不得覆盖重启前 Store 发出的保留回复。

限制：`abi-joint` 为专用诊断构建，不是已签署的阶段 7 配置；`test-abi-joint` 已加入 `ci.py` linux 组与 `test_ci.py` 期望，compat_replay 的联合裁决保持 `unverified_combination_gap` 不变（签署配置、九轨与 R1–R7 仍开放）。第五步回放由客户端重放保留的完成消息并依赖内核盖戳的发送者 cookie（generation 在高 32 位）做拒绝判定，不证明内核延迟投递。tty 转发停摆缺口未在默认配置复现，其机制不在本报告范围内。

## 双核注册超时根因与有界重发

2027-01-01，定位 2026-12-31 登记的双核隔离套件阻断缺陷（撤销模式小节「失败、反例与限制」第一条）并修复。本节不改变九轨勾选与 `unverified_combination_gap` 裁决。

### 症状与根因

- 会话留存的历史日志（`/tmp/abi-iso-smp*.log`、`/tmp/abi-iso-combo.log`，共六份）的 `S6PANIC` 原文完全一致：`panicked at libos/linux/src/entry.rs:329:56: called \`Result::unwrap()\` on an \`Err\` value: -110`，且 panic 前串口已打印 `S7LXP|phase=session`。
- 更正登记归属：当日布局的 `entry.rs:329` 是 `register_owner().unwrap()`，不是 `connect_v2().unwrap()`——`connect_v2`（含 `open_session`/`accept_store`，仅有 spin 上限、无墙钟死限）已成功返回；失败发生在其后的 `register_owner` 内部。
- `-110` 即 `STORE_TIMEOUT`：`register_proxy` 与 `open_slot_v2` 经 `WaitBudget` 等待回复，死限为 `STORE_RECV_TIMEOUT_TICKS = 200`（100 Hz 物理tick，2 秒）。宿主过载（构建并跑，负载约 13–14/8 核）下 TCG guest 的物理 tick 随宿主墙钟推进，而 guest CPU 进度可被宿主调度停摆数秒——死限按墙钟到期时管理器→Store 往返仍在途，产生虚假超时。低负载时段同二进制通过、负载升高后首轮稳定失败，与该机理一致。

### 修复

`libos/linux/src/linux_store.rs`，复用 `open_slot_v2` 既有「EAGAIN 后 retire 重试一次」的丢失回复先例，把同样的歧义处理补到两处确认的虚假超时源头：

- `register_proxy`：等待超时（`STORE_TIMEOUT`）后有界重发 `SERVICE_SESSION_PROXY_REGISTER`（新增 `STORE_REGISTER_RESENDS = 2`，每次重发重新派生 subject/reply 能力并在发送失败时丢弃，新增 `send_proxy_register` 辅助函数）。安全性：迟到的首个 ACK 仍按序被下一次等待消费（status=0 即成功）；Store 在 ACK 发送失败时已回收预留（`service.rs` 既有回滚）；重发撞上已登记会话得 EAGAIN，但首个 ACK 先被消费。死 Store 仍走 `STORE_DEAD → recover_store`；持续沉默耗尽预算后仍显式返回 `-110`。
- `open_slot_v2`：`receive_store` 超时后有界重发 OPEN_RECOVERY（新增 `STORE_OPEN_RESENDS = 2`），重置 `retried_after_close` 让既有的 retire-and-retry 路径消化重复 OPEN 的 EAGAIN；迟到的 OPEN 回复被后续等待消费，水印/代次相同，不产生歧义。
- 数据路径（`exchange_v2` 的门铃/COMPLETE 等待、query、confirm）与 `receive_store` 的其余调用点不改：`Unknown` 语义禁止重放，其恢复仍走既有的 query/same-id-retry 机制。

### 宿主回归

`libos/linux/tests/recovery_client.rs`（宿主模拟，不做 QEMU 声明）：新增三条回归并按新语义更新一条既有测试，15 项全部通过。

- 新增 `stalled_registration_reply_is_recovered_by_a_bounded_re_register`：首个注册回复被扣留越过 tick 死限（stall 80 yield；预算自首个 32-spin 边界起算，首次超时在 spin 64 ≈ 512 tick），经一次重发收敛，`proxy_registers == 2`。
- 新增 `delayed_registration_reply_is_consumed_after_a_re_register`：超长扣留（400 yield）下客户端靠新回复收敛，迟到回复不使会话失步（其后被丢弃）。
- 新增 `persistent_registration_silence_still_fails_after_the_bounded_budget`：持续沉默时三次转发后仍显式返回 `Err(-110)`，无无限重试。
- 既有 `lost_open_reply_is_retired_and_the_next_request_progresses` 改名为 `lost_open_reply_is_recovered_in_place_and_the_next_request_progresses`：单次丢失的 OPEN 回复现在原地恢复（重发撞上活跃会话得 EAGAIN，retire-and-retry 开新代次），不再向调用方暴露一次超时；持续性静默仍失败的断言由 silent-store 数据路径测试继续覆盖。
- mock transport 新增 `stall_proxy_register_yields`/`silent_proxy_register` 两个注入点与 `proxy_registers` 计数。

### 命令与结果

- `cargo test -p prima-linux --test recovery_client`：15 项通过。
- `cargo xtask lint`（fmt、clippy、零 unsafe、S6-X3）退出 0；`cargo test --workspace`（根，54 个二进制）与 `cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`（15 个二进制）退出 0；`python3 scripts/check_workspaces.py` 退出 0。
- 双核回归：修复后构建在宿主负载约 18–20（8 核、12 个 sha256sum hog）下运行 `PRIMA_LINUX_ELF=固定 BusyBox cargo run --locked -p xtask --features linux-proxy-lean,smp-runtime -- test-abi-isolation`，连续四轮退出 0（quota/fault/revoke 各两轮/轮）。修复前同一稳态负载下亦未在八轮内复现历史 panic——该症状需构建级突发负载，宿主模拟回归覆盖其机理；不做「已复现已修复」的等价宣称，按机理修复与负例覆盖登记。

### 限制与边界

- `register_proxy`/`send_proxy_register` 把 send 失败（含瞬时 `QueueFull`）一律映射为 `-13`，未区分拒绝与瞬态；本轮证据只确认 `-110`，该合并保持原状，登记为后续可收紧点。
- 稳态 CPU 负载下未复现历史 panic；修复效果以宿主注入的机理回归和双核套件通过为依据，不宣称复现等价。
- `abi-joint`、`test-abi-crash`、tty 转发停摆、`unverified_combination_gap` 等既有缺口与裁决不变。

## 阶段 7 与 7.1 退出审计

2027-01-01，结论为暂缓交接。审计对象是 `552bd98` 加工作树的 Linux Store、恢复客户端测试与文档差异。按[九轨退出条件](../../authority/implementation-stages.md#九轨退出条件)、[冻结门](../specs/2026-10-31-stage7-scope-decisions.md)和[联合计划](../plans/2026-12-21-stage7-1-consolidation.md)复核。以下列出尚需提交的证据，缺证据不推定机制失效。本次未新跑 QEMU、Lean 或全套 CI，不代签 G8。

|轨道|已有证据及剩余工作|
|---|---|
|7-0|历史十组和 smoke 通过。按 [G6 协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)在锁定干净 runner 复测五项，冻结数值并判定回归。复核制品来源与五份缺失声明，区分源材料与可发布镜像。|
|7-A|五步诊断已有压力下另一域读取。补核 ring3 错误主体和策略到达 Store 内层后的拒绝、状态不变与合法对照。|
|7-B|保留 60 轮中 parked/restored、issued/matched 差一的观察。区分观测截断和唤醒遗漏，关联逐核失效确认、停核与用户态恢复。双核注册重发的宿主回归不解释这些差异。|
|7-C|生产模型 64 租约槽先于 4096 请求额度触顶。区分槽满和额度拒绝，复验重复网络回执、他域保留及全域退出对账。|
|7-D|已有排队拒绝和双失效分项检查。补核并发第三方撤销、远核和设备确认前禁止复用、确认后一次回收及新代重绑。|
|7-E|冻结装载样本已有证据。核定 Linux 动态应用跨故障的协议范围，范围内追踪同一任务、TLS 和请求结局，范围外单列。|
|7-F|同候选重验迟到写与新域数据、设备静默和失效顺序、磁盘启动及重启后文件逐字节一致性。|
|7-G|C 客户端五窗口已有诊断证据。补普通配置管理器死亡接管与中间结算点、请求副作用次数和完整配额审计对账。TTY 转发停摆仅在诊断路径观察到。|
|7-H|未发现新增必做机制。固定 AArch64 输入及 QEMU 身份，复核单核 61 条双轮参考对照。|

[G7/G8 索引](2026-12-26-stage7-g7-g8-mapping-review.md)仍须对应最终候选逐项复核配额、撤销和恢复的证明假设、生产字段与负例，完成九轨独立评审和整体签署。九轨保持 0/9。

7.1-A 尚无签署退出对照。7.1-R 需在固定对照上分别归档 R1 生命周期与 P6 压力、R2 多核差异、R3 跨层回收、R4 恢复结算、R5 COSIR 与实现映照、R6 IPC 复制排队切换和争用曲线、R7 人格边界复查。R7 的 clone 属性迁移已有实现。7.1-B 需在同候选重放授权、资源、阶段 1–6 及证明账本。7.1-C 的 33 项见证包含客户端旧回复回放，未观测内核延迟递送。7.1-D 需在干净环境重建并核对清单、镜像、磁盘、授权、失败复现与限制。

本次命令与结果如下。

- `python3 -m unittest discover -s scripts -p 'test_stage7_1*.py'` 退出 0，80 项。`cargo test -p prima-linux --test recovery_client` 退出 0，15 项。
- `python3 scripts/stage7_1_state_auth_check.py --check` 和 `python3 scripts/stage7_1_compat_replay.py --check` 为宿主与静态检查，退出 0。后者在脚本中固定检查 `unverified_combination_gap`，不能自动判定 guest 联合通过。
- 原样重放[历史候选交付命令](#干净候选-7e1df55-的交付检查)退出 1，缺失输入 0，G6 复核 80 个文件，问题共 12 条。原五项为对照不干净、formal 步骤、AArch64 输入及 QEMU、Linux 参考文件漂移。另七项为当前检出与历史清单、Linux 计划、干净状态及 CI、G6、证据包、Cargo 包摘要不符。后七项不能归为历史候选新增故障。未用候选自身替换对照。

## 工作包 1 正确性整改与验证

2027-01-01，以 `552bd98` 加工作树差异在本机验证。沿用既有 Linux Store 与恢复客户端改动。测试期间分项构建，各轮只覆盖当时编入的路径，不登记为同一干净候选。未放宽超时，未签署或变更阶段。

### 多核计数与远端确认

依据 [7-B 运行期契约](../specs/2026-12-20-stage7-7b-smp-runtime.md)，仅在 `smp-curve-diag` 增加 SMPW。发布唤醒时间戳时以原子交换辨识旧样本覆盖，领取后区分逆序和有效延迟。对账要求发出数等于匹配、被覆盖、逆序与尚未领取之和。配额暂停数等于恢复、退出清位与仍在等待之和。xtask 拒绝差额，离线汇总保留每轮分项，历史无 SMPW 不推定各项为零。采样跨多个原子量，仍在变化的快照可能被拒绝。

`test-smp-stress` 双核两轮各发出 68、匹配 67、覆盖 1、逆序与待领取 0。暂停与恢复分别为 16/16、15/15。四核两轮各发出和匹配 136，暂停与恢复为 18/18、22/22。四轮各完成 16 fork、16 exec。这解释本次双核采样差额，不追认旧包原因，不证明全部 IPC 唤醒无遗漏。历史暂停差一未复现。TLB 专用镜像另外验证延迟及重复确认、停核与回收顺序。

### 资源配额与排队撤销

[7-C 配额规格](../specs/2026-12-20-7c-quota-full-dimensions.md)规定的生产常量不变。块账本宿主回归分别验证 64 个租约槽满与降额夹具的域拒绝。生产并发不能触达 4096 请求门槛，槽满可同时拒绝另一域，未改变磁盘线上错误归类。

网络回执移除 Copy 和 Clone，读属性改借用，完成或取消消费回执，服务按身份取走在途项。修复前复制同域回执可消耗另一笔等额预留。改造首两次根测试在容量对账与禁用配额测试中先后报 E0382。把重复消费移为编译拒绝用例，补同域等额独立结算与释放，禁用路径用两张回执。影响 Rust 调用方，不改变线上 ABI。此约束不防止调用方遗弃回执或交错使用不同账本。

[7-D 撤销规格](../specs/2026-12-20-7d-selective-revocation-completion.md)的排队消息不撤回。宿主用第三个任务持有父授权，在接收前后两种串行顺序撤销，检查错误主体拒绝、消息中独立授权可用、旧子授权不可用及同槽重授权。首测期待 StaleHandle 而收到 NoSuchCapability。规格摘要未区分空槽，实际 authorize 在空槽返回 NoSuchCapability，复用后返回 StaleHandle。按两时点分开验证并保留此口径差异，未改变错误语义。未模拟真并发 Store 第三方撤销。

### DMA 与管理器恢复

[7-F 设备契约](../specs/2026-12-22-stage7-7f-device-persistence.md)下，失效失败保留 DID 和 BDF，以前同任务仍可经 ensure_domain 取回旧域。现绑定失效失败或开始释放即标记 closing，拒绝新映射和其他 BDF 准入，保留重试释放通路。宿主分别注入 CCMD 与 IOTLB 失败，验证对端仍可用、双确认才回收一次。修正夹具第二个 BDF 与上下文数组下标不一致。

q35 + intel-iommu 双盘探针保留原未映射拒绝。新增旧授权下准备请求参数，注销后同地址重新登记为设备只读，写入不同哨兵再发布旧写请求。要求设备完成、整页不变，后续合法读、复位、重开及对端 16 次读取均通过。同任务同域的延迟发布不证明已在硬件中飞行的写入或跨域物理页复用安全。

[驱动恢复契约](../specs/2026-12-26-driver-task-death-recovery.md)下增加专用管理器退出点。注销后原管理器每完成 2、3、4、5 对销毁与 drop 就交接并退出，接管者分别继续 3、2、1、0 段且余额为零。每个配置独立单核双轮。与前文 0 和 1 段检查点合计覆盖六个前缀。未覆盖销毁与 drop 之间、发送检查点之前的任意死亡或普通服务配置。

### 复验记录

从根目录使用固定 nightly 与 LLVM 18。下表各行执行 `cargo run --locked -p xtask --features <特性> -- <命令>`，QEMU 8.2.2，使用本地测试盘。

|特性|命令|结果|
|---|---|---|
|smp-curve-diag|test-smp-stress|退出 0，单核预跑及 2/4 核各两轮|
|shootdown-probe|test-shootdown|退出 0，2/4 核各两轮|
|driver-death-revoke|test-driver-death-r4|退出 0，2/4 核各两轮，接管期间另一域分别进展 12、10、9、10 次|
|iommu-probe|test-iommu|退出 0，新增 rebind_readonly=1 两轮|
|driver-manager-prefix-2、-3、-4、-5 分别启用|test-driver-manager-loss|四次退出 0，单核共八轮|
|r1-p6-pressure|test-r1-p6|退出 0，2/4 核各两轮，延迟期间他域进展，提前复用 0，DMA 重试、配额耗尽、回滚和余额检查通过，残留 0|
|revoke-probe|test-revoke|退出 0，死会话探针两轮|
|net-probe|test-virtio-net|首次工件锁忙，随后沙箱拒绝本机对端绑定，两次均退出 1。允许本机回环后原命令退出 0，两轮通过|

宿主最终回归均退出 0。运行 `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`cargo test -p prima-user --features driver-manager-settle`（107 项）、`cargo test --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-curve-diag`（682 通过、1 忽略）、`python3 -B scripts/check_workspaces.py` 与 `cargo xtask lint`。新增检查器拒绝未对账、重复和溢出快照。首次 `python3 -B -m unittest discover -s scripts -p 'test*.py'` 两项失败，Linux 组实际 12 步，旧预期 11 步且测试筛选漏掉 abi-joint。修正测试后 207 项通过，未删 CI 任务。未执行完整默认 BIOS、全部 CI、Lean 或独立评审。

## 7-A Store 主体与策略复验

2027-01-01，基于 `552bd98` 与未提交的整改工作树。本节补充[退出审计](#阶段-7-与-71-退出审计)的 7-A 和 7-H 证据。未建立干净退出对照，不签署九轨。

### 两层拒绝与合法对照

原有 S7AUTH 验证管理器拒绝 Linux 视图，不能单独证明 Store 内层授权。新增注入仅在 `abi-joint` 的撤销场景对已登记原生探针生效。管理器保留原生 TaskSend，第一次把命名任务改为管理器自身，第二次仅把原生策略改为 Linux。Store 从真实消息及内核 cookie 独立判别不一致项，要求进入 Unauthorized 分支，逐槽比对代理、客户端与 owner 数组，再在诊断 ACK 中标识观察到的错误。客户端只接受绑定 Store 发回的对应 EACCES 且不带能力。未覆盖所有服务内存、任意第三方并发或生产镜像。

固定 `PRIMA_LINUX_ELF=target/ci-inputs/busybox/usr/bin/busybox`（绝对路径，SHA-256 `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`），LLVM 18。首次普通 EACCES 版及增加分项 ACK 后的 `cargo run --locked -p xtask --features abi-joint -- test-abi-joint` 各退出 0，各两轮。最终每轮 34 项，依次含 `S7JAUTH|subject=13;policy=13;unchanged=1`、`S7RBASE|slot=0;read=1;status=0`，三次账本归零，旧回复仍为客户端回放。最终两份串口输出 SHA-256 均为 `370c8636196ea5a7da4c646634fd0dbf2669fb6305f5ad2499a9b32f84fb56be`。

`cargo test --locked -p xtask --features abi-joint joint_rejects` 退出 0，覆盖缺项、重复和乱序。`python3 -B -m unittest discover -s scripts -p 'test_stage7_1*.py'` 80 项通过，`python3 scripts/stage7_1_state_auth_check.py --check` 与 `python3 scripts/stage7_1_compat_replay.py --check` 通过。后者保留 `unverified_combination_gap`，诊断配置尚未签署。

### CI 输入与复验

首次 `python3 scripts/ci.py <组名>` 的 host、lint 退出 0。aarch64 未发现模拟器、formal 未发现 elan、bios 未发现 llvm-ar，各退出 1。指定仓库缓存的 `PRIMA_QEMU_AARCH64=target/ci-inputs/arm-qemu/usr/bin/qemu-system-aarch64`（绝对路径，8.2.2，SHA-256 `b488eab6024f00b2485256042f7d817732b8fc280f8d0a01b8728cb604699ad5`）后 aarch64 退出 0。两轮各 62 项，其中 COSIR 冻结参考 61 项，xtask 另在第四行插入平台时钟 `A64|mono_ns|status=0`。加入 ~/.elan/bin 后 formal 运行到第 25 步，期间源码变化，CI 退出 1，整组作废。

固定代码并将 LLVM 18 和 elan 加入 PATH 后，依次重跑 host（9 步）、lint（3 步）、aarch64（3 步）、formal（25 步），均退出 0。formal 包括句柄实现提取、新鲜度、变异和公理审计，未证明整个 Rust 系统。bios 的 smp-runtime、smp-stress、shootdown 三步通过，第四步默认套件记录 70 轮 QEMU 通过，Linux N1 对照 err=1、R3 对照在 posix.rs:88 本机 UDP bind 返回 EPERM，组退出 1。允许本机回环后，单独运行 `cargo xtask test-net`、`cargo xtask test-rust R3` 各退出 0，Linux 对照和各自 QEMU 双轮通过。分项复跑不覆盖原整组失败。未放宽超时。

G6 锁定 runner 数值冻结、G8 独立签署、干净退出版本及其交接复建仍缺。7-B 的历史暂停差额、7-D/F 真实在途跨域写及 7-G 任意中断结算等仍沿用工作包 1 的限制。未改变签署和阶段状态。

## 4b8f9eb 同候选回归与管理器中断

2027-01-02。候选 `4b8f9ebe739857cf77937d7d75b7e7a0f3a6470a` 包含前节整改提交 `4d7103e`，工作树干净，源码摘要 `f7bdc38808af93a9d058866dd9d04ed63c1e0a71735587089304c243ac88fd67`。以下为宿主、Lean 和本机 QEMU 证据。候选不充当自己的退出对照。

### 五个销毁与释放之间的检查点

按[驱动恢复契约](../specs/2026-12-26-driver-task-death-recovery.md)与[联合计划](../plans/2026-12-21-stage7-1-consolidation.md)补 7-G 和 7.1-R4。原有 0–5 对完整销毁与 drop 检查点没有覆盖二者之间。专用 `driver-manager-pending-drop` 在注销成功且第 n 段销毁成功后，保留原管理器该槽的能力，向既有接管任务发送已销毁段数，再退出。接管方核对固定管理器身份并确认死亡，跳过已完成的销毁，仍须 drop 自己的全部五份能力。`released_before` 计已销毁对象，`pending_drop_slot` 是原管理器尚未 drop 的零基槽号。

- `cargo test -p prima-user --features driver-manager-settle` 退出 0，108 项。五个位置均检查销毁失败不发成功检查点、接管方 drop 失败后续做及系统调用顺序。首次 xtask 测试及 gate 第 6 步遇到 E0505，轨迹过滤闭包借用了动态期望序列，比较时又移动了它。改用借用迭代器，`cargo test -p xtask --features driver-manager-pending-drop checkpoint_trace` 退出 0，覆盖缺行、错槽及普通与中断轨迹混用。
- `cargo run --locked -p xtask --features driver-manager-pending-drop -- test-driver-manager-loss` 及分别追加 `,driver-manager-prefix-2` 到 `,driver-manager-prefix-5` 的四个配置全部退出 0。单核每配置两轮，接管方分别续做 4、3、2、1、0 次销毁，剩余能力均为 0。要求没有提前的 ServiceReady 或普通成功见证。这里验证了明确发送检查点后管理器退出，未证明发送之前的突发死亡、普通配置接管或旧管理器全局配额对账。

### 多核对账与恢复

下列各项运行 `cargo run --locked -p xtask --features <特性> -- <命令>`，均退出 0。原始分项留在忽略目录 `target/ci/stage7-1/4b8f9eb/diagnostics`。

| 特性和命令 | 观察 |
|---|---|
| `r1-p6-probe` 和 `r1-p6-pressure` 各运行 `test-r1-p6` | 2/4 核各两轮，共 8 轮。延迟确认期间他域进展，提前复用与残留均为零，DMA 重试、分配回滚、额度耗尽、Store 与管理器恢复通过 |
| `driver-death-revoke` 运行 `test-driver-death-r4` | 2/4 核各两轮，动态 ELF 与 TLS 见证通过，接管期间另一域分别进展 17、13、9、9 次。该测试应用不是任意 Linux 动态程序 |
| `smp-curve-diag` 运行 `test-smp-stress` | 单核预跑，2/4 核各两轮，每轮 16 fork 和 16 exec。双核发出/匹配为 70/69、66/66，前者时间戳覆盖 1。四核为 135/135、137/137。四轮均无逆序或待领取时间戳 |

双核暂停与恢复为 14/14、16/16，四核为 24/24、30/29。四核第二轮 `SMPW` 显示 forgotten=1、waiting=0。核对 `sched::clear_task` 和 `quota::smp::forget`，清理任务时仅在原等待位存在时累计一次，30 次暂停可由 29 次恢复和 1 次清位对账。该轮 SMPS-4-2.log SHA-256 为 `2df25e36073140c571864339d691337df2b679c899bfce3c28e0e8de26d016ec`。离线 `bench_stats.parse_smp_curve_log` 初次拒绝 SMPS 文件名，调用时只将逻辑路径前缀传为 SMPSCURVE，保留原始字节和核数轮次，四份通过。未将压力日志当作完整性能曲线，未推断旧包差额原因。

`python3 -B scripts/stage7_1_r1_p6_joint.py --check`、`stage7_1_state_auth_check.py --check`、`stage7_1_compat_replay.py --check` 各退出 0，R7 边界扫描 159 个文件未报发现。宿主和静态检查不代替 QEMU 或独立评审，签署配置的联合结论仍是 `unverified_combination_gap`。

### 十组与材料复核

沿用固定 nightly、LLVM 18、Lean 及上节的缓存 AArch64 模拟器与 BusyBox。执行 `python3 -B scripts/ci.py <组名> --require-clean`。linux 和 smoke 使用 `python3 scripts/ci.py <组名>`，事后同样核对结果中的提交、dirty=false 和源码摘要。首轮 gate 编译失败见上文，gate-audit 首轮跨越提交，源码变化退出 1，两组均从头复跑。bios 和 domains 使用可绑定本机回环的环境。未修改原期限。

| 通过组 | 步数 | 范围 |
|---|---:|---|
| host / lint / docs | 9 / 3 / 3 | 工作区测试、静态检查与文档 |
| bios / aarch64 | 4 / 3 | 多核运行、压力、失效确认及默认 BIOS 36 程序 72 轮，包括 N1 和 R3。AArch64 双轮各 61 条参考和 1 条平台时钟 |
| linux / gate / gate-audit | 12 / 9 / 7 | 单双核隔离、五窗口、双轮各 34 项联合轨迹、白名单、Gate 与审计 |
| domains / formal | 17 / 25 | IOMMU、网卡、磁盘启动、存储、监督恢复及驱动死亡，Lean 与句柄变异检查 |
| smoke | 2 | 单独 W5 和 compat，不入十组包 |

磁盘启动两轮均重开 8193 字节文件并核对重命名与模式，存储中断、无效盘和只读盘检查通过。结果限本地 QEMU 测试盘，不外推至物理掉电或真实在途跨域 DMA 写入。

取 `d=target/ci/stage7-1/4b8f9eb`，十组各复制唯一同提交干净通过目录至 `$d/runs/<组名>`。用 `python3 -B scripts/package_evidence.py --revision 4b8f9eb --evidence-root "$d/runs" --output "$d/evidence.tar.gz"` 和 `python3 -B scripts/package_cargo_materials.py --output "$d/cargo.tar.gz"` 构建，分别以 `--verify` 复核，均退出 0。两包均不含镜像。

- 证据包 138 条轨迹，SHA-256 `971c7ea7c788363db7ec2a21d6d08c71e00cff48e878c60086d7992b46e5e701`。
- Cargo 材料包 140 个包，SHA-256 `92cc0c7dbd37ab75ad38cd75263fc02995a461f05ea910a641527912f2813d2a`。归档仍缺 bootloader-boot-config 和 bootloader_api 0.11.17、r-efi 6.0.0、range-tree 0.1.1、seahash 4.1.0 五份声明正文候选，未用其他包文本补齐。

### 性能与交接停止条件

运行 `python3 -B scripts/bench_baseline.py --runs 5 --label local-4b8f9eb --linux-elf "$PWD/target/ci-inputs/busybox/usr/bin/busybox" --require-clean` 退出 0。每项五次独立调用，每次双轮，25 次通过，失败 0。下表为本机单核 user_total 的每轮分位数再取中位数，单位 ns。未指定受控 runner 镜像，`baseline_eligible=false`。最高的 p50 最大值与中位数之比为 N1 的 1.67。按 [G6 协议](../specs/2026-12-05-stage7-g6-freeze-protocol.md)不据此冻结数值或外推 2/4 核。

|项目|p50 中位数|p99 中位数|
|---|---:|---:|
|N1|37000.5|136435.5|
|I1|2138735.5|7452831.5|
|G5|3168823.5|4644297.5|
|C1|309684.5|2722554|
|L1|20356018|32477407|

使用 `scripts/stage7_1_manifest.py collect --out` 保存 initial.json 和 end.json，分别在采集时 verify 通过。结束时重新 verify 初始清单退出 1，仅 `rows.linux_reference.files` 不同。逐文件比对发现本轮前后变化的是 stage6-reference.log 和 libos-bench-reference.log，deb、vmlinuz 和两个 initramfs 的摘要没变。保留两份清单，未归一化日志。

```sh
d=target/ci/stage7-1/4b8f9eb
python3 -B scripts/stage7_1_handoff.py check --complete \
  --candidate 4b8f9ebe739857cf77937d7d75b7e7a0f3a6470a \
  --candidate-manifest "$d/end.json" \
  --baseline-manifest target/ci/stage7-1/baseline-manifest-0fa3510.json \
  --ci-root target/ci --evidence-package "$d/evidence.tar.gz" \
  --cargo-package "$d/cargo.tar.gz" \
  --g6-manifest target/g6-baseline/local-4b8f9eb/manifest.json --json
```

在该候选检出时退出 1，缺失输入 0，G6 复核 80 个文件。六项问题均指向原对照或其与候选的差异。

1. 历史对照没有干净的源码身份。不能用本次候选替换对照。
2. linux 组增加两种隔离配置、test-abi-crash 和 test-abi-joint。
3. formal 组增加 AuditArchive 和 AuthoritySlot。
4. inputs.aarch64 的模拟器从历史临时目录改为仓库缓存。
5. qemu_binaries 同样记录入口路径变化。两处二进制的 SHA-256 均为 `b488eab6024f00b2485256042f7d817732b8fc280f8d0a01b8728cb604699ad5`。
6. 历史 Linux 参考与本轮末次清单相比，两个 initramfs 和两个参考日志均不同。此处与本轮自身前后对比范围不同。

本次十组通过没有解决历史对照、正式性能冻结、制品与镜像绑定、真实在途跨域写、未发送检查点的责任接管、生产配置联合重放和 G8 独立评审。九轨勾选不变，7.1-R 未整体关闭，不交接阶段 8。

## 68c67df 组末制品字节复核

2027-01-02。候选 `68c67df82a582dc82397b7a4eed5178ac1ec47b9` 仅改宿主 CI、证据包工具和测试。参照[证据包契约](../specs/2026-11-08-stage7-evidence-package.md)和[十组 CI](../specs/2026-11-06-stage7-ci-evidence.md)，保留原 v2 包格式和镜像发布限制。不同组会改写同名文件。在上轮 `4b8f9eb` 回归与采样结束后，按摘要从现存输出找回匹配字节，使用下述外部复核命令检查旧包退出 1，203 条中 177 条匹配，26 条缺失或不符。原始清单未改写。

新增可选 `--retain-artifacts`。每组成功结束前将登记文件复制到本地 `target/ci-artifacts/<sha256>`，核对长度和摘要再原子替换，重用前也重算摘要。留存失败则组失败。目录位于 CI 上传树之外，不随证据包分发。两组脚本测试 `python3 -B scripts/test_ci.py`（42）和 `python3 -B scripts/test_package_evidence.py`（11）退出 0，覆盖同名改写、复制失败、同长度篡改、缺件和符号链接。

在干净候选依次运行 `python3 -B scripts/ci.py <组> --require-clean --retain-artifacts`，host、lint、docs、aarch64、formal、gate、gate-audit、linux、bios、domains 均退出 0。BIOS 和 domains 在允许本机回环的环境运行。默认 BIOS 36 程序 72 轮，Linux 联合场景 34 项双轮，domains 17 步。各组结果目录按组复制至下述 runs 目录后执行，均退出 0。

```sh
d=target/ci/stage7-1/68c67df
python3 -B scripts/package_evidence.py --revision 68c67df --evidence-root "$d/runs" --output "$d/evidence.tar.gz"
python3 -B scripts/package_evidence.py --verify "$d/evidence.tar.gz" --artifact-cache target/ci-artifacts
python3 -B scripts/package_cargo_materials.py --output "$d/cargo.tar.gz"
python3 -B scripts/package_cargo_materials.py --verify "$d/cargo.tar.gz"
```

十组共 138 份跟踪记录。外部复核逐项匹配 linux 84、domains 47、bios 46、gate 13、gate-audit 13，共 203 条、137 个不同摘要。证据包 SHA-256 为 `db7232456bba3dea70c495d0f3709868006b26e948477a1ea6a0588e6c97b5cc`。Cargo 材料 140 包，仍有 5 项许可文本候选缺口。两个包均不含镜像。

**范围**：只证明清单中的组末文件有匹配字节。未变化的 AArch64 缓存产物本次没有新记录。中间步骤被覆盖的镜像、每轮实际启动输入、写入前的可变磁盘和发布物完整性均未由此证明。复核不改变 `image_release_eligible=false`，不代替独立评审。

独立 smoke 同参数退出 0，另对其 14 条记录逐项重算长度和 SHA-256，全部匹配。按上节性能和交接命令将候选换为本节完整提交、目录与标签换为 `68c67df` 和 `local-68c67df`，保留原 `0fa3510` 对照。G6 退出 0，五项各五次、共 50 轮，失败 0，80 个文件复核成功，`baseline_eligible=false`。末次清单 verify 通过，源码摘要 `c955953b69a6665e52706997437810fb0e14405f892e136734ddc138beb5a7d9`。

完整交接检查退出 1，缺失输入 0。仍有六项问题，分别是历史对照缺干净身份、linux 与 formal 计划变化、AArch64 输入及 QEMU 身份记录差异、Linux 参考文件差异。未更换对照，未冻结数值门槛。上节记录的在途写、检查点前接管、生产联合重放与 G8 仍开放。

## 37f43a7 逐次启动输入复核

2027-01-02。干净候选 `37f43a7fde2b64fab910a64765e86cf23e72d9eb`，源码摘要 `90806dfb45debe9ec475e0608e575fd5eeb8eff6bbff061134e0858672071324`。承接[上一轮组末核对](#68c67df-组末制品字节复核)。同名镜像在组内会改写，缓存内核也可能完全不改写。此次保持原命令、轮数和超时，在 xtask 持有制品锁时，按实际 QEMU 参数顺序留存文件，在成功创建子进程后将 PID 与输入身份写入该步骤的命令日志。通过日志中的顺序区分同一步的多次启动，PID 只在本次宿主运行范围内有意义。

### 验收和负例

开发树第一次 AArch64 lint 因新函数未格式化而退出 1。执行 `cargo fmt --all` 后复跑通过。宿主 `cargo test --locked -p xtask` 通过 272 项，`python3 -B scripts/test_ci.py` 与 `python3 -B scripts/test_package_evidence.py` 分别通过 42、13 项。测试覆盖同名可写盘改写前后的独立副本、缓存内核、双盘、参考内核与 initrd、缺失记录、越界路径、未知盘格式及等长字节篡改。对旧候选 68c67df 的 v2 包新增 `--boot-cache target/ci-artifacts` 复核退出 1，首个缺失位置为 aarch64/02.log。旧包的组末结果保持有效。

在新候选依次对 aarch64、host、lint、docs、formal、gate、gate-audit、linux、bios、domains 执行 `python3 -B scripts/ci.py <组> --require-clean --retain-artifacts`，全部退出 0。BIOS 与 domains 允许运行本机回环通信。各组原始结果按组复制至 runs 后执行下列命令，均退出 0。

```sh
d=target/ci/stage7-1/37f43a7
python3 -B scripts/package_evidence.py --revision 37f43a7 --evidence-root "$d/runs" --output "$d/evidence.tar.gz"
python3 -B scripts/package_evidence.py --verify "$d/evidence.tar.gz" --artifact-cache target/ci-artifacts --boot-cache target/ci-artifacts
python3 -B scripts/package_cargo_materials.py --output "$d/cargo.tar.gz"
python3 -B scripts/package_cargo_materials.py --verify "$d/cargo.tar.gz"
```

|组|启动次数|文件输入条数|本轮观察|
|---|---:|---:|---|
|aarch64|2|2|缓存内核双轮各 62 项，内核摘要相同|
|bios|85|85|默认 72 次，另有 runtime 4、单核曲线 1、压力 4、shootdown 4|
|domains|62|92|含附加磁盘和多次重启|
|gate|18|18|九步双轮|
|gate-audit|14|14|七站点双轮|
|linux|54|56|两次参考 Linux 使用内核加 initrd，双 ABI 联合测试每轮 34 项|
|合计|235|267|134 个不同的文件摘要|

十组 v2 包 SHA-256 为 `09653c0bba55de4a359980ab0193e4ff2d8cfa95b7ea0eb7acf046c6c82785b4`。138 份跟踪记录、203 条组末制品记录与表中全部输入均复核成功。Cargo 材料 140 包，仍缺 5 项许可文本候选。

对 bios/03.log 另行按日志顺序配对，每个 PASS qemu bios 前恰有一条未消费启动记录，结束无剩余。首次按第四字段取程序名把无名称默认项的 run=1 和 run=2 拆开。改按最后的 ` run=` 分隔，得到 36 对，每对记录的路径、大小和摘要一致。对 domains/07.log 检查两轮系统盘，每轮首次启动写入并同步 8193 字节，二次启动重新打开、改名和检查模式均通过。两轮写前与重启时 SHA-256 前缀分别为 `55a4be776308 → 54d0e62f651c`、`f1e144b5c04e → 71c462c9494d`。

**范围**：复核的是本地捕获路径启动前的文件副本。不能据此证明 QEMU 实际读取的每一字节，也未覆盖固件、交互启动、其他进程在采集与打开文件间改写或缺失整套日志后的独立重建。逐次检查只核实已有记录、输入布局和指定步骤最低次数。完整的 72 轮配对是本轮附加检查。两包均不分发镜像，发布物对应关系和独立评审仍开放。

### 同候选交接检查

独立 smoke 同参数退出 0，单独重算三次启动的三个输入及 14 条组末身份均匹配。运行 `python3 -B scripts/test_<名称>.py` 的 stage7_1_handoff、stage7_1_manifest、stage7_1_diagnose、stage7_1_state_auth_check、stage7_1_compat_replay、stage7_1_r1_p6_joint 和 stage7_r7_boundary_audit 七套宿主测试全部退出 0，共 85 项。

```sh
python3 -B scripts/bench_baseline.py --runs 5 --label local-37f43a7 --linux-elf "$PWD/target/ci-inputs/busybox/usr/bin/busybox" --require-clean
python3 -B scripts/stage7_1_manifest.py collect --out "$d/end.json"
python3 -B scripts/stage7_1_manifest.py verify "$d/end.json"
python3 -B scripts/stage7_1_handoff.py check --complete \
  --candidate 37f43a7fde2b64fab910a64765e86cf23e72d9eb --candidate-manifest "$d/end.json" \
  --baseline-manifest target/ci/stage7-1/baseline-manifest-0fa3510.json \
  --ci-root target/ci --evidence-package "$d/evidence.tar.gz" --cargo-package "$d/cargo.tar.gz" \
  --g6-manifest target/g6-baseline/local-37f43a7/manifest.json --json
```

前三条退出 0。G6 本机五项各五次通过，80 个文件复核通过，`baseline_eligible=false`。交接检查退出 1，缺失输入 0。历史对照缺少干净源码身份，另有 groups.linux、groups.formal、inputs.aarch64、qemu_binaries.qemu-system-aarch64 和 rows.linux_reference.files 五处差异。未替换历史对照或跳过检查。正式 G6、G8、在途跨域写、检查点前接管和生产联合重放仍开放。

## 7-0 发布材料补证

沿用上节干净候选 37f43a7 的原包与本机缓存。依照 [Cargo 材料契约](../specs/2026-11-08-stage7-cargo-materials.md)保留原包五处归档缺口，另用当前工作树工具生成独立复核包。以下三条命令均退出 0。

```sh
python3 -B scripts/release_review.py target/ci/stage7-1/37f43a7 --output target/review737.tar.gz
python3 -B scripts/release_review.py target/ci/stage7-1/37f43a7 --verify target/review737.tar.gz
PYTHONPATH=scripts python3 -B -m unittest test_release_review test_package_cargo_materials test_package_evidence
```

复核包 SHA-256 为 `29251e378549165e5798154db1b011dc9b8114bad9c8af06eb917d7f3994cee7`。review.json 绑定两个输入包的大小、摘要、同一干净源身份和补充文本来源。逐项重验 203 条组末记录及 235 次启动的 267 条输入，范围沿用上节。25 项测试通过，包括不同候选、错误路径或提交、仅同名 AUTHORS 的拒绝用例。

- bootloader_api 和 bootloader-boot-config 0.11.17 的候选正文取自同版本 bootloader 归档的 LICENSE-MIT 和 LICENSE-APACHE。核对仓库、声明、提交 ec8a8b4b59bd94f3c0280adc1bcdae530251b003 及各自子目录。仍需复核根许可对子目录的适用性。
- r-efi 6.0.0 原归档 AUTHORS 包含许可正文和作者信息，按已核对摘要提取全文。
- range-tree 0.1.1 的归档未声明上游仓库，crates.io API 返回 403。seahash 4.1.0 的上游提交 94b632aeac099031c373599313d5b5f0acbbaec0 根目录无 LICENSE，直接读取返回 404。两项仅有 MIT 声明，未推测版权人。

工具只输出本机复核材料。仍缺最终镜像逐组件清单及完整 NOTICE、外部对应源码和构建材料、实际分发镜像与验收字节的对应关系。无签名或发布授权，image_release_eligible=false。

## 本机暂定正式环境首次采样

依据 [G6 本机配置](../specs/2026-12-05-stage7-g6-freeze-protocol.md#暂定正式环境采用本机)，干净提交 c3d11e9bc30731aec711128634fb3767e49a6e72 在 prima-local-zorin18-v1 执行以下命令，均退出 0。56 项宿主测试含变更模拟器摘要后拒绝交接的反例。

```sh
PYTHONPATH=scripts python3 -B -m unittest test_ci test_stage7_1_handoff
python3 -B scripts/bench_baseline.py --local-acceptance --require-clean --runs 5 --label local-c3d11e9 --linux-elf "$PWD/target/ci-inputs/busybox/usr/bin/busybox"
PYTHONPATH=scripts python3 -B -c 'import stage7_1_handoff as h; s,p=h.check_g6("target/g6-baseline/local-c3d11e9/manifest.json",verify_archive=True); print(s,p); assert not p and s["baseline_eligible"] and s["verified_artifacts"] == 80'
```

manifest.json SHA-256 为 `6d07ab3f37f8eac076f6bf2308e4db25257af3149f86b7e7f5c711c78685183b`。五类各五次，单核 TCG 共 50 轮，失败 0 次，归档复算 80 文件通过。以下为每类十轮 user_total 分位数的跨轮统计，单位 cycles，L1 仅列 Prima 侧。

| 类别 | p50 最小 / 中位 / 最大 | p99 最小 / 中位 / 最大 | p99 最大与中位之比 |
|---|---|---|---|
| N1 | 66444 / 80598.0 / 133077 | 165522 / 234990.0 / 523131 | 2.23 |
| I1 | 2731491 / 3671010.0 / 4677057 | 13383657 / 14333455.5 / 19075203 | 1.33 |
| G5 | 5385555 / 6329557.5 / 8794254 | 9454515 / 10404366.0 / 15631518 | 1.50 |
| C1 | 585375 / 651987.0 / 694134 | 4751082 / 5478154.5 / 11751747 | 2.15 |
| L1 | 39016635 / 41725372.5 / 51054003 | 49065450 / 64384750.5 / 83120436 | 1.29 |

本轮 baseline_eligible=true，交接检查未使用 CI 例外。宿主隔离与镜像覆盖仍需复核，未签署正式基线，未冻结数值或多核方法，未重新执行十组 CI。

## 本机三组基准复核

[方法修订](../specs/2026-12-05-stage7-g6-freeze-protocol.md#本地-124-vcpu-分组采集修订)先提交于 dafeec6。开发期双核 N1 第一轮在 SMP|PASS、cow_ready 后超出原 30 秒时限。普通启动会发布两个任务至 BSP 队列并取出初始任务，基准入口此前跳过该步骤。复用启动放置逻辑，并在每 CPU 恢复路径补齐 G5 的入口、返回时间戳。双核 N1、I1、G5、C1、L1 随后各两轮通过。保留原超时，未证明该次停顿的精确指令位置。

干净 9c702dd7d03650f4a18e37fd6e8071c500f56f22 在暂定正式本机串行执行，三个采集命令各退出 0。独立复算使用后继工具。原始归档在 target/g6-baseline，启动字节在 target/ci-artifacts。

```sh
for c in 4 2 1; do
  taskset -c 0,2,4,6 python3 -B scripts/bench_baseline.py --local-acceptance --require-clean --runs 5 --cpus "$c" --label "pinned-9c702dd-$c" --linux-elf "$PWD/target/ci-inputs/busybox/usr/bin/busybox"
done
python3 -B scripts/g6_limits.py target/g6-baseline/pinned-9c702dd-{1,2,4} --limits scripts/g6-candidate.json --verify-origin
```

**宿主隔离复核。** 采集开始和结束均核对亲和性 0、2、4、6，SMT 兄弟对为 0–1、2–3、4–5、6–7。当前控制组 cpu.max 为 max 100000，采集前后抽查 nr_throttled 与 throttled_usec 均为零。系统 isolated 为空，根 cpuset 有效集合 0–7，当前进程无权写根 cgroup.subtree_control。未改宿主全局调度。不能证明 CPU 独占、期间没有其它任务、兄弟线程或中断干扰。三组自动候选资格通过，runner_clean_claimed=false。

三组 rustup --version 在沙箱打印版本后因 wait-timeout 写入 EPERM 异常退出 -6。沙箱外复核 rustup 1.29.4、rustc 1.100.0-nightly、cargo 1.100.0-nightly 均退出 0。原始错误未删，比较时只归一化该错误中的 PID 和回溯帧地址。三组必需的 rustc、cargo、QEMU 直接探测均成功。

共 75 次，150 轮 Prima、15 次独立 Linux 参考启动，复算 240 个归档文件及 180 条启动输入。每对 Prima 启动字节一致，双核、四核分别逐轮验证 AP 上线。Linux 参考核对 64 个样本及退出状态并复算 cycles。只证明固定 BSP 任务端点在 AP 在线配置下的代价，不推导并行吞吐。此前 c3d11e9 未固定亲和性的数据单列。

下表为每组十轮 user_total 周期，按最小 / 中位 / 最大列示。每个最大值与中位数的比值用于观察离散度。[候选工件](../../../scripts/g6-candidate.json)另含 G5 分段及三份清单摘要。每轮 Hz 与换算值由对应清单绑定。

| vCPU | 基准 | p50 | p99 | 最大 / 中位（p50、p99） |
|---|---|---|---|---|
| 1 | N1 | 66108 / 73794.0 / 85344 | 151347 / 209023.5 / 303681 | 1.16、1.45 |
| 1 | I1 | 2190678 / 2728330.5 / 2903901 | 11050641 / 12469002.0 / 16686936 | 1.06、1.34 |
| 1 | G5 | 4215414 / 4954194.0 / 5761686 | 6187587 / 7386172.5 / 11000115 | 1.16、1.49 |
| 1 | C1 | 535269 / 604065.0 / 711102 | 4565190 / 5176983.0 / 6213690 | 1.18、1.20 |
| 1 | L1 | 34680744 / 35281375.5 / 36961575 | 40940340 / 44074789.5 / 53452161 | 1.05、1.21 |
| 2 | N1 | 123060 / 152323.5 / 182007 | 2042670 / 2145391.5 / 2374239 | 1.19、1.11 |
| 2 | I1 | 3431085 / 3905475.0 / 4183221 | 16577295 / 18922155.0 / 21444738 | 1.07、1.13 |
| 2 | G5 | 6253233 / 6588088.5 / 7067403 | 8036826 / 9932013.0 / 12311019 | 1.07、1.24 |
| 2 | C1 | 659022 / 763875.0 / 899892 | 5204808 / 5873584.5 / 8889762 | 1.18、1.51 |
| 2 | L1 | 40298370 / 41664136.5 / 43063734 | 47281479 / 52349325.0 / 77844333 | 1.03、1.49 |
| 4 | N1 | 163254 / 183907.5 / 197736 | 949032 / 2465064.0 / 3723300 | 1.08、1.51 |
| 4 | I1 | 5039769 / 5170935.0 / 5437845 | 21757575 / 23036685.0 / 24931473 | 1.05、1.08 |
| 4 | G5 | 8234247 / 8616604.5 / 8886843 | 11666487 / 13246674.0 / 16328865 | 1.03、1.23 |
| 4 | C1 | 848862 / 902181.0 / 944706 | 6403068 / 7093390.5 / 7753809 | 1.05、1.09 |
| 4 | L1 | 45333792 / 45671157.0 / 46626321 | 69261717 / 96763873.5 / 114929808 | 1.02、1.19 |

以每项实测最大值为候选下界，未加裕量。来源复算退出 0，72 项一致。临时副本中四核 G5 user_total p99 上限由 16328865 减至 16328864，普通比较退出 1 且仅该项超限。删除同一指标 p50 时退出 2。三组各在十轮合成 N1 的最后一轮注入延迟，门槛均检出，未混入正常采样。PYTHONPATH=scripts python3 -B -m unittest test_ci test_bench_stats test_stage7_1_handoff 共 103 项通过。cargo test --workspace、x86_64 workspace 测试、python3 scripts/check_workspaces.py 和 cargo xtask lint 均退出 0。来源复算不证明新样本会通过，数值尚未正式冻结。

## G6 独立复测与未冻结裁决

首批候选值已随 0c88512 提交，以下复测使用干净 0c885124f96048b2f32b5397c9549b152c6b1c58，未修改候选。默认 cargo xtask test 首次在沙箱内退出 1，完成 70 轮，Linux N1 网络参考 err=1，R3 Linux 参考在 posix.rs:88 报 EPERM。保留错误记录，在沙箱外用原时限重跑退出 0，36 程序 72 轮通过。该网络参考与 G6 N1 不同。

为复核上节 rustup 探测错误，独立采样也在沙箱外执行。三组 rustup 探测正常，首批与复测的沙箱条件有差异。三组采集各退出 0，最后的候选门禁退出 1。

```sh
for c in 4 2 1; do
  taskset -c 0,2,4,6 python3 -B scripts/bench_baseline.py --local-acceptance --require-clean --runs 5 --cpus "$c" --label "repeat-0c88512-$c" --linux-elf "$PWD/target/ci-inputs/busybox/usr/bin/busybox"
done
python3 -B scripts/g6_limits.py target/g6-baseline/repeat-0c88512-{1,2,4} --limits scripts/g6-candidate.json
```

复测每配置 25 次均完成，共 150 轮 Prima、15 次 Linux 参考启动、240 个归档文件。按 CPU 数、相对命令日志路径、启动序号和输入顺序对齐两批 PRIMA_BOOT_INPUTS，比较 option、path、size 和完整 SHA-256。150 条 drive、15 条 kernel、15 条 initrd 全部相同。复测后抽查宿主控制组 nr_throttled 与 throttled_usec 仍为零。未观测独占或全部后台负载，不能由启动输入一致推定波动原因。

| vCPU | 复测 manifest.json SHA-256 | 通过 | 超限 |
|---|---|---|---|
| 1 | `4803551412950327175f8204b400ae3ed3e7f2d7aa3a52916ec873bf091b0b37` | 17 | 7 |
| 2 | `bf7b12541b6611783e46321405587031f72e13a8294eed12494f73b3fcfa9838` | 19 | 5 |
| 4 | `9717eb4087793041f27c393e4cbbcfe42ab5470dc0605a8476e6873b447a7fef` | 13 | 11 |

以下只列超限项，比较每组十轮各分位数的最大值，单位 cycles。

| vCPU | 基准 | 指标 | 分位数 | 候选上限 | 复测 | 超出 |
|---|---|---|---|---|---|---|
| 1 | C1 | user_total | p50 | 711102 | 868896 | 22.19% |
| 1 | C1 | user_total | p99 | 6213690 | 6748056 | 8.60% |
| 1 | G5 | kernel_0 | p99 | 1034649 | 1091328 | 5.48% |
| 1 | G5 | user_return | p99 | 85806 | 108129 | 26.02% |
| 1 | I1 | user_total | p50 | 2903901 | 3047688 | 4.95% |
| 1 | L1 | user_total | p99 | 53452161 | 67150125 | 25.63% |
| 1 | N1 | user_total | p99 | 303681 | 307167 | 1.15% |
| 2 | G5 | kernel_1 | p99 | 6276606 | 6378498 | 1.62% |
| 2 | G5 | kernel_total | p99 | 11235021 | 11808510 | 5.10% |
| 2 | I1 | user_total | p50 | 4183221 | 5177298 | 23.76% |
| 2 | L1 | user_total | p99 | 77844333 | 125209770 | 60.85% |
| 2 | N1 | user_total | p99 | 2374239 | 3419661 | 44.03% |
| 4 | C1 | user_total | p50 | 944706 | 1493142 | 58.05% |
| 4 | C1 | user_total | p99 | 7753809 | 10174752 | 31.22% |
| 4 | G5 | kernel_0 | p99 | 2478651 | 2950563 | 19.04% |
| 4 | G5 | kernel_1 | p99 | 7347270 | 9002532 | 22.53% |
| 4 | G5 | kernel_total | p99 | 15625764 | 18927216 | 21.13% |
| 4 | G5 | user_return | p99 | 148407 | 155190 | 4.57% |
| 4 | G5 | user_total | p99 | 16328865 | 19310403 | 18.26% |
| 4 | I1 | user_total | p99 | 24931473 | 29645427 | 18.91% |
| 4 | L1 | user_total | p50 | 46626321 | 47828403 | 2.58% |
| 4 | L1 | user_total | p99 | 114929808 | 122900379 | 6.94% |
| 4 | N1 | user_total | p50 | 197736 | 260967 | 31.98% |

**裁决**：49/72 项通过，23 项超限。两批程序输入相同仍发生超限，现有最差值无法稳定覆盖重复测量。保留首次候选及失败样本，不以复测峰值反向放宽上限，不宣布性能回退或正式冻结。后续应先在相同沙箱条件及可核实的宿主隔离条件下复核离散度，再单独评审裕量和独立验证集。7-0 保持开放。
