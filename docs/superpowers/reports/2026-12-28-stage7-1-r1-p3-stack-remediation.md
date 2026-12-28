---
id: report-stage7-1-r1-p3-stack-remediation-20261228
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: current
updated: 2026-12-28
---

# 7.1-R R1 P3/P5 主树 QEMU 回归定位：PagedPool 栈占用与恢复镜像管理器栈溢出

## 结论与范围

承接 [P3 分页段表实施](2026-12-27-stage7-1-r1-p3-paged-segment-table.md)（仅宿主证据、QEMU 未运行）与[主树复验](2026-12-27-stage7-1-r1-master-validation.md)的失败登记，本片在主树复测并定位三处回归：

1. 默认套件 `W7`/`W7b` 第二轮失败（QEMU 退出码 0，预期 33）：`exec` 路径在 `BootstrapState::set_segment_at` 触发内核栈溢出并三重故障。
2. `test-linux` 首个用例 `true` 失败（QEMU 退出码 0）：同一调用链在 `PagedPoolStore` 的 `Option<SegmentObject>::insert` 处耗尽系统调用栈。
3. `test-manager-recovery` 与 `test-supervisor-store-restart` 超时挂起：管理器用户栈 32 KiB 溢出，管理器进入 `Faulted`，监督者持续轮询等待其就绪。

修复限于内核 PagedPool 的栈拷贝（`arena.rs`/`bootstrap.rs`）与恢复镜像的管理器用户栈页数（`supervisor.rs`）；同时工作树保留此前已单测的 7.1-A 诊断/兼容回放脚本修订。未修改 ABI、冻结协议、阶段退出条件或任何勾选；**R1 保持开放，7.1 未签署，九轨仍 0/9**。

## 复现与定位

基线与工作树：基线 `f2064f3`（含 `2b80f04` 的 P3/P5/P6 改动）；以下为本地工作树结果，不使用 `--require-clean`。

| 失败项 | 复现现象 | 现场证据 |
|---|---|---|
| `W7`、`W7b` | `cargo xtask test-process W7`（及 `W7b`）首轮 QEMU 返回 0；串口停在 `EXEC` / `EXECVE\|read=1` | QEMU `-d int,cpu_reset`：`#PF`（写、非存在）IP `0x1000014e89f` 位于 `BootstrapState::set_segment_at` 的 `memcpy` 调用，CR2=栈底保护页 `0x1000024dff8`，随后 `#DF`/`#GP` 三重故障 |
| `test-linux` | `PRIMA_LINUX_ELF=… cargo run -q -p xtask --features linux-probe -- test-linux` 第一用例 `true` QEMU 返回 0 | `#PF` IP `0x1000010a817` 位于 `Option::<SegmentObject>::insert`，SP/CR2 落在 `SYSCALL_STACK` 保护页边界（距底不足 0x20） |
| `test-manager-recovery`、`test-supervisor-store-restart` | QEMU 60 s/30 s 超时；串口停在 `seq=11 cow_ready`，无用户输出 | `-d int`：管理器 Task 8 在用户态 `#PF`（`e=0x6`，写非存在）RIP `0xb000001153a`，SP `0xb00000f8fc8`，CR2 `0xb00000f8fe0`；管理器栈为 `ENDPOINT_STACK_VA - 7×4 KiB = 0xb00000f9000` 起的 8 页，CR2 已在栈底下方 0x20；随后 Task 8 状态 `Faulted`，监督者持续 `TASK_INFO`/`TIME_TICKS` 轮询 |

栈帧根因（反汇编 `linux-probe` 内核 ELF 实测）：`SegmentObject` 为 1,240 B（内联 `SegmentFrames::Vector` 1,208 B）。P3 的 `PagedPoolStore` 以 `Option<T>` 存储且以值接口传对象，Rust 在 `Option::insert`、`Some(*value)`、`match value` 与返回值处生成多份整对象临时值：

| 函数/闭包 | 修复前栈帧 | 修复后（默认内核构建） |
|---|---:|---:|
| `create_segment_object` | 11,192 B | 11,192 B（未改返回值复制链，仍为大帧） |
| `allocate_exec_segment` | 6,328 B | 6,328 B（大帧仍在） |
| `prepare_exec_image` / `prepare_exec_stack` | 6,328 B / 5,624 B | 未改（syscall 既有帧） |
| `set_segment_at` | 5,064 B | 1,352 B |
| `update_index_ref` 闭包 | 2,584 B | 1,336 B |
| `reclaim_orphaned_segments_with` | 3,912 B | 1,448 B |
| `memseg_destroy` | 4 KiB+ | 1,528 B |
| `platform_append_frame` | 4 KiB+ | 200 B |

管理器用户栈根因：`supervisor.rs` 固定 `STACK_PAGES = 8`（32 KiB），管理器 `run()` 在 `manager-recovery` 等特性组合下帧增长到越界；溢出后 `cow::dispatch` 将任务置为 `Faulted` 而非终止，监督者因此永久等待就绪握手。该失败只在恢复特性组合出现，`test-supervisor` 与 `test-supervisor-restart` 在各自正确特性下仍通过。

## 修复内容

| 文件 | 修改 |
|---|---|
| `arch/x86_64/kernel/src/arena.rs` | `PagedPoolStore` 由 `[[Option<T>; …]]` 改为直接存 `T`，新增 `PoolValue`（`Copy + EMPTY`）与页内 `page_used` 位图；新增 `update_index_ref`/`activate_at_ref`/`with_index_mut`，`commit_ref` 直接写槽；`update_index`/`activate_at` 保留为按值包装；`get_index`/`project_index`/`release` 语义保持 |
| `arch/x86_64/kernel/src/bootstrap.rs` | 新增 `segment_at_property` 借用投影；`set_segment_at` 改为 `value.as_ref()` + 按引用写入；`segment_slot_writable`、`space_segment_frames`、`platform_append_frame`、`orphan_segment_slot`、`reclaim_orphaned_segments_with`、`memseg_destroy`、`reclaim_exec_segments`、`discard_exec_segment`、`adopt_exec_segment`、`allocate_exec_segment` 改为投影/`segment_index`/原地修改，避免复制 `SegmentObject`；`SegmentObject` 实现 `PoolValue::EMPTY` |
| `user/services/src/supervisor.rs` | `STACK_PAGES` 8 → 16（管理器用户栈 32 KiB → 64 KiB），并注明恢复特性组合下帧越界的回归原因 |
| `scripts/stage7_1_diagnose.py` 等 4 文件 | 保留工作树已有修订：诊断器新增 `reference_failure` 分类；兼容回放校验适配 `test_program_rounds` 双轮入口并兼容旧 `test_program_twice`；对应单测加固。未改阶段状态或契约 |

## 验证结果

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace --offline` | 退出 0 | 根 workspace 宿主测试 |
| `cargo test --manifest-path arch/x86_64/Cargo.toml --offline` | 退出 0：kernel lib 659 passed / 1 ignored，entry 45 passed | x86_64 workspace 宿主测试 |
| `cargo xtask lint` | 退出 0（含 `cargo fmt --check`、`tcb`、S6-X3） | 静态边界 |
| `python3 scripts/test_stage7_1_diagnose.py`；`python3 scripts/test_stage7_1_compat_replay.py` | 8 passed；18 passed | 7.1 脚本单测 |
| `cargo xtask test-process W7` | `PASS qemu bios W7 run=1/2` | QEMU 默认特性，2 轮 |
| `cargo xtask test-process W7b` | `PASS qemu bios W7b run=1/2` | QEMU 默认特性，2 轮 |
| `cargo run -q -p xtask --features smp-stress -- test-smp-stress` | 退出 0：SMP-CURVE + 2/4 vCPU 共 4 轮 `SMP-STRESS` | QEMU A/B/C/D 压力 |
| `PRIMA_LINUX_ELF=… cargo run -q -p xtask --features linux-probe -- test-linux` | 退出 0：`S6REF cases=11`，`S6LINUX` 两轮各 11 用例（true/echo/cat/ls/uname/sort/P1/P2/M4/M4-fork/M3） | QEMU 有界 Linux profile |
| `cargo run -q -p xtask --features manager-recovery -- test-manager-recovery` | 退出 0：两轮，`DG5MANAGERRECOVERY cases=15 runs=2 manager=8->10 supervisor=5` | QEMU 恢复组合 |
| `cargo run -q -p xtask --features supervisor-store-restart -- test-supervisor-store-restart` | 退出 0：两轮，`DG5SUPERVISORSTORERESTART cases=14 runs=2 manager=8->10 supervisor=5 tasks=6` | QEMU 恢复组合 |
| `cargo run -q -p xtask --features supervisor-store-restart -- test-supervisor-release` | 退出 0：budget 与 handoff-fail 各两轮，`released=1` | QEMU 预算/段移交失败 |
| `cargo xtask test` | 退出 0：`PASS full BIOS suite: 36 programs, 72 runs`、`PASS stage1 boot slice`（含 W7/W7b 在内的全部默认用例两轮通过） | QEMU 默认 BIOS 全量回归 |

**未完成/未覆盖**：`test-smp-runtime`、`test-shootdown`、`test-linux-dyn`/`test-linux-proxy` 及 R8 其余分组未在本轮重跑；P6 未复验；R1 关闭所需的持续运行/重启预算与 P6 联合夹具仍缺。`create_segment_object`（11,192 B）与 `allocate_exec_segment`（6,328 B）等大帧未消除，本轮仅证明所测路径在现有 32 KiB 系统调用栈/内核栈内通过，**未测得峰值余量**，后续若再增加内联大值或调用深度可能复发。

## 限制与关系

- 本报告只记录本地工作树与 QEMU 实测，不签署阶段、不勾选 R1/九轨，也不替代组织级独立复核；改动尚未 git commit。
- 栈溢出失败轮次保留在 `target/prima-os/*.log`（被忽略目录），报告只引用关键地址/寄存器与计数；完整原始串口可由上述命令复现。
- 管理器栈扩容只改变恢复特性镜像的管理器用户栈页数；不改变 ABI、服务表、帧配额契约或默认镜像栈策略，不推导其他服务栈预算充足。
- 前序关系：[P3 报告](2026-12-27-stage7-1-r1-p3-paged-segment-table.md)、[主树复验](2026-12-27-stage7-1-r1-master-validation.md)、[P5 审阅](2026-12-27-stage7-1-r1-p5-lean-review.md)；状态以[阶段跟踪表](../../authority/implementation-stages.md)为准。
