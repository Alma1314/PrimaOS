---
id: report-stage7-1-joint-validation-20261229
kind: report
authority: scoped-implementation-and-validation
status: reviewed-with-open-findings
lifecycle: historical
updated: 2026-12-29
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
