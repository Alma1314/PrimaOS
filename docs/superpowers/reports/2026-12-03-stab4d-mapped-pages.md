---
id: report-stab4d-mapped-pages
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-4d：按能力空间的映射页配额

## 结论与范围

DG-3 的内存维度首片：把用户地址空间页纳入按域准入。

- 域单位沿用 `task_domain`（`cap_space` / 创建者域）；每 Task 每页映射计一页，
  fork/COW 复制到子根后按子根再次计入同一域。
- 新增 `MAX_MAPPED_PAGES_PER_SPACE = 1536`；准入覆盖 `memseg_map`、`check_exec`
  （减去被替换的旧页）、`fork`（加上将被复制的父映射）与用户 `task_create`
  （代码页）。
- 计数由 `TaskVspace` 现算；解除映射、exec 替换与 Task 销毁后立即下降。
- 526 页静态 Linux 映像及其 fork 子（1052 页）在限额内，`test-linux` 机器
  回归通过。

契约见[按能力空间的映射页准入](../specs/2026-12-03-stab4-mapped-pages.md)。

## 基线与输入

- 代码基线：`b7ce28c`（STAB-4c）。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-4）、
  [DG-3 配额与审计可用性](../plans/2026-12-01-design-gap-closure.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `MAX_MAPPED_PAGES_PER_SPACE`；`task_domain`/`space_mapped_pages`/`mapped_page_headroom`；`memseg_map`、`check_exec_inner`、`check_fork_inner`、用户 `task_create` 的分配前准入 |
| 新增 host 反例 | 两个单线程 Process 共享 `cap_space`，域内另一 Task 填满 1536 页；`check_exec` 拒绝该域、另一域通过；解除一页后恢复准入 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS（kernel 594，含新反例） | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`36 programs, 72 runs` | QEMU BIOS |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux` | PASS：P1/P2/M4/M4-fork/M3 双轮，pinned/applets/probes 全匹配 | QEMU BIOS |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮（含配额见证） | QEMU BIOS，MTTCG |

反例敏感性：临时禁用 `check_exec` 的域页检查后，新反例在“域满时拒绝”处
失败（得到 `Ok(())`）；恢复后通过。

## 失败、反例与限制

1. **按根重复计费**：fork/COW 复制的映射按子根再次计入；这是地址空间配额，
   不是物理帧账本；共享帧归属与 COW 计费留待后续。
2. **只覆盖映射条目**：页表帧、内核栈、IPC 队列、审计事件与设备 DMA 不在
   本片。
3. **无 guest 内主动耗尽探针**：本片耗尽证据为 host 反例；QEMU 证据是
   526 页 Linux 映像、fork 与完整套件不回归。
4. **限额为保守值**：1536 未由 guest 峰值测量推导，调整须重跑同一套件。
5. **错误码不区分局部/全局**：两者均为 `CapacityExceeded`。
6. **不签署 7-C**：磁盘/I-O/网络带宽、队列与审计维度仍未覆盖。

## 阶段/profile 影响与后继

不勾选 7-C 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：guest 内映射页耗尽探针、物理帧/COW 共享计费、IPC 队列与审计域预算。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
