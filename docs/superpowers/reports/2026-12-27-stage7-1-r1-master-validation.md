---
id: report-stage7-1-r1-master-validation-20261227
kind: report
authority: scoped-validation
status: reviewed-with-open-findings
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R1 主树复验与 R8 剩余八组

基线为 master `2b80f04`，工作树加入 [P5 归档模型与语义审阅](2026-12-27-stage7-1-r1-p5-lean-review.md)、formal 登记与文档。未改 Rust 运行路径。以下为本地工作树结果，未使用 `--require-clean`，不签署阶段或 R1。未运行 [P6 联合夹具](2026-12-27-stage7-1-r1-p6-joint-fixture.md)，其历史挂起仍待核实。

## 归档与宿主

- 在 `lean/` 使用 Lean 4.36.0 运行 `lake build Formal.AuditArchive` 和 `lake env lean Checks/AuditArchive.lean` 均退出 0。25 条定理中 3 条无公理，20 条只用 propext，2 条使用 propext 和 Quot.sound。模型未证明 Rust 归档实现细化或多核行为。formal 末步的源提取和变异检查仅针对 Handle。
- `python3 scripts/test_ci.py`（41 项）、`python3 scripts/check_workspaces.py`、`cargo test --workspace --offline`、`cargo xtask lint` 均退出 0。
- `cargo test --workspace --manifest-path arch/x86_64/Cargo.toml --offline` 首轮退出 101，8 项 P5 通过，`sched::tests::fs_bases_are_per_task_and_cleared_with_task` 读到 None。分别设置 `RUST_TEST_THREADS=1` 和 `8` 后均退出 0，内核库各 659 通过、1 忽略。未确定首次失败根因。

## 默认 BIOS

`cargo xtask test` 退出 1，记录 66 次 QEMU 通过和 4 项失败。单项重跑不计入整套通过数。

| 失败项 | 单项复核 |
|---|---|
| Linux N1 参考程序 | 沙箱内 UDP 检查失败，沙箱外 `target/prima-os/net-linux` 退出 0，全部标志通过。N1 来宾两轮在原套件中均通过。 |
| R3 | Linux 参考程序绑定回环 UDP 返回 EPERM。沙箱外 `cargo xtask test-rust R3` 的参考与两轮 QEMU 均通过。 |
| W7、W7b | `cargo xtask test-process W7` 和 `cargo xtask test-process W7b` 分别退出 1，均复现第一轮 QEMU 返回 0，预期 33。 |

## R8 分组

运行 `python3 scripts/ci.py <组名>`。首次部分组未找到 llvm-ar，AArch64 缺少模拟器路径，formal 遇到 CI 互斥锁。下表采用串行复跑结果，PATH 加入 LLVM 18 与 elan 的 bin 目录，AArch64 用 PRIMA_QEMU_AARCH64 指向本机 QEMU 8.2.2。失败组在首个失败处停止，后续步骤未覆盖。

| 组 | 退出码 | 结果 |
|---|---:|---|
| gate | 0 | 9/9 |
| gate-audit | 0 | 7/7 |
| smoke | 0 | 2/2 |
| aarch64 | 0 | 3/3 |
| formal | 0 | 25/25，含 AuditArchive |
| bios | 1 | 第 1 步 SMP runtime 两轮双核、四核通过，第 2 步 test-smp-stress 中 QEMU 返回 0，预期 33 |
| linux | 1 | 第 1 步 test-linux 中 QEMU 返回 0，预期 33 |
| domains | 1 | 前 5 步通过，第 6 步 test-manager-recovery 首轮 60 秒超时 |

上述三个失败组与 W7、W7b 的最后编号事件均为 `seq=11 cow_ready`。编号事件不足以确定故障位置或共同根因。当前结果不支持关闭这些问题。
