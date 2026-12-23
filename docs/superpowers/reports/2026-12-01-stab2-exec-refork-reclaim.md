---
id: report-stab2-exec-refork-reclaim
kind: report
authority: scoped-qemu-evidence
status: verified-scoped
lifecycle: current
updated: 2026-12-01
---

# STAB-2：exec 后二次 fork 缺页根因（并发 exec 段过早回收）与修复

## 结论与范围

定位并修复 [P5-3b-6](../../../archive/reports/2026-11-28-p5-3b6-program-fork-exec-post-wakeup.md) 登记的
“exec 后再次 fork，父/子在同一指令处取指缺页”问题。根因**不在 fork/TLB**：
两个 CPU 并发执行 `SYS_EXEC_REPLACE` 时，先完成的一次提交会调用
`reclaim_exec_segments()`，把所有“尚未被 vspace 引用”的私有 exec 段当作垃圾回收；
另一个 CPU **仍在构造、尚未提交**的 exec 段因此被提前释放，其帧随后被分配器当作
页表帧清零复用。映射这些帧的任务继续取指，看到的是全零页并触发缺页。

修复以“staged”位隔离在途 exec 段：构造期不可回收，提交时清除，失败时只丢弃本次
段。恢复 exec 后 fork 的正向探针（`refork_ok`），`test-sched` 2/4 vCPU 各两轮通过，
同 vCPU 双轮逐字节一致。本报告是 QEMU 范围证据；未取得完整 `cargo xtask test`
72 轮通过，V2/N1 超时问题仍未处理。

## 基线与输入

- 代码基线：`20a98e2`（P5-4-2），诊断与修复均未提交时开始。
- 上位：[S7-B.1 §5.1](../specs/2026-11-27-stage7-smp-state-partition.md#51-ap-用户态调度准入与初次放置)、
  [STAB-2](../plans/2026-12-01-usable-system-roadmap.md)、
  [DG 收口 §4](../plans/2026-12-01-design-gap-closure.md)。
- QEMU：`pc-i440fx-8.2`、`qemu64`、128 MiB、`tcg,thread=multi`（`test-sched` 既有配置）。
- 原始 `-d int,in_asm` 日志仅保存在 `/tmp/`，不入库。

## 诊断证据链

1. 在 exec 新映像末尾恢复一次普通 `SYS_FORK` 后，`test-sched` 稳定失败：
   用户态缺页 `err=0x4`（U=1、P=0、读），随后 `cow::dispatch` 的
   `pick_next` 因无 Ready 后继 panic。
2. QEMU `-d int` 给出权威现场：`cpl=3 IP=0x800000037b`，`CR2` 与 `RAX`
   （fork 返回值）相等（0x0/0xb/0xa 随运行变化）。该地址正是 fork 返回后的
   `test rax,rax`。
3. 现场页表走查显示故障根的 PML4→PDPT→PD→PT 链全部 present/user，
   代码叶为 RX（`0x10d825`），**翻译本身正确**。
4. QEMU `-d in_asm` 显示同一虚拟地址先后出现两个翻译块：先是被正确翻译的
   `48 85 c0 ...`（父进程执行并报告），随后同一 VA 被重新翻译为**全零字节**；
   零字节即 `add [rax],al`，解释 `CR2 == RAX`。结论：代码帧内容在 fork 前后
   被整页清零，而映射仍在。
5. 清零来源是页表帧初始化：并发 exec 的另一方在 `commit_exec` 末尾调用
   全局 `reclaim_exec_segments()`，按“未被 vspace 引用”回收私有 exec 段。
   此时本 CPU 的 exec 段已分配、正在拷贝/映射，但尚未提交引用，故被误回收；
   帧回到分配器后作为页表帧被 `zero_table` 清零。

## 修复内容

| 路径 | 行为 |
|---|---|
| `kernel/src/bootstrap.rs` | 新增 `EXEC_STAGED` 位图（与私有 exec 段索引对齐，恒在全局状态锁内更新）。`allocate_exec_segment` 置位；`commit_exec` 在回收扫描前清除本段；`reclaim_exec_segments` 跳过所有 staged 段 |
| `kernel/src/bootstrap.rs` | 新增 `discard_exec_segment(segment)`：只释放指定 staged 段（帧、能力与审计），不触碰其它在途 exec；`adopt_exec_segment` 采纳时清除 staged |
| `kernel/src/syscall.rs` | `prepare_exec_image` 失败时带回本次段 id；`exec_call`/held 路径回滚改为 `discard_exec_segment(segment)`，不再做全局回收 |
| `kernel/src/sched_probe.rs`、`protocol.rs`、`xtask` | 恢复 exec 后再次 fork 的用户探针；父进程让出并等待本 CPU 的子进程返回；新增 `refork_ok` 见证与严格校验 |

提交成功后新段已被 vspace 引用，回收扫描本就不会释放；修复的关键是**构造期**
不可被他人回收，且失败路径只丢弃自己的段。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：2/4 vCPU × 2 轮，同 vCPU 双轮逐字节一致 | QEMU BIOS，MTTCG，exec 后 fork |
| `cargo test -p prima-x86_64-kernel --features sched-percpu-probe sched_probe::tests` | PASS：5 | host（含新见证与映像布局） |
| `cargo test -p xtask --features sched-percpu-probe smp_tests` | PASS：6 | host（含 `refork_ok` 正反例） |
| `cargo test --workspace` | PASS：1258 passed、0 failed、1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy、裸机构建、零 unsafe（52 文件）、S6-X3 | host/静态 |
| `cargo run -q -p xtask -- test-process` | PASS：W9 × 2 | QEMU BIOS，默认镜像 |
| `cargo run -q -p xtask -- test-rust` | PASS：R2 × 2 | QEMU BIOS |
| `cargo run -q -p xtask -- test-async` | PASS：V5 × 2，10 cases | QEMU BIOS |
| `cargo xtask test-vfs V2` / `V1` | PASS：各 2 轮 | QEMU BIOS |
| `cargo run -q -p xtask --features tlb-probe` `test-tlb` | PASS：2/4 vCPU × 2 | QEMU BIOS，P5-4-2 回归 |
| `cargo run -q -p xtask --features gs3-probe` / `smp-ap` | PASS：各 2/4 vCPU × 2 | QEMU BIOS 回归 |
| `cargo xtask test` | 570 秒超时终止，**未取得完整 72 轮结果** | 不计为套件通过 |

关键见证：

```text
SMP|sched=cpus=2;online=2;...;post_ok=2;refork_ok=2;PASS
SMP|sched=cpus=2;online=4;...;post_ok=2;refork_ok=2;PASS
```

日志 SHA-256：`SCHED-2-{1,2}` 均为
`63baa8c5d059aa9c532af175d8b35b9e3b73cccdbee808b3ebe44e23c8ef6b9f`；
`SCHED-4-{1,2}` 均为
`868085fd89c99258f7f282eaca077b5bd2bd5efe0ddf48d073cb61ee66b66504`。

## 失败、反例与限制

1. **根因归属**：观测到的缺页不是 fork 或 TLB 缺陷，而是并发 exec 段过早回收。
   修复后 exec 后 fork 通过，但未重放 P5-3b-6 当时的具体探针脚本；结论基于
   当前可复现探针与 QEMU `in_asm` 证据。
2. **完整套件未完成**：`cargo xtask test` 在本机 570 秒内未结束，本轮不宣称
   72 轮通过；聚焦的 process/rust/async/vfs 与 SMP 命令均通过。
3. **V2/N1 超时未处理**：与本次缺页无直接关联，仍按 STAB-2 其余项保留。
4. **staged 段泄漏边界**：若任务在 exec 构造中途被销毁，其 staged 段当前不被
   回收（无 owner 跟踪）。探针不构造该路径；运行期 exec 需在任务销毁路径补
   显式丢弃。
5. **回收粒度仍为全局扫描**：修复只阻止“他人回收在途段”，未改变已提交且未
   引用段的整体扫描语义；段引用计数与跨 CPU 并发提交压力仍待后续证据。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件或默认 `-smp 1`。
本修复关闭 P5-3b-6 登记的“exec 后二次 fork 取指缺页”未决项（在当前探针范围），
并补上并发 exec 的机器正例。后继：STAB-2 其余已知失败（N1 信号挂起已另见
[N1 信号丢唤醒与已交付数据取消语义](2026-12-01-stab2-n1-signal-wakeup.md)）、
`reclaim_exec_segments` 的 owner/引用计数化、任务中途销毁的 staged 清理。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
