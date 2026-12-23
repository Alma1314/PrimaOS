---
id: report-stab1k-quiesce-timeout-eagain
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1k：内核长路径成员的屏障超时与 EAGAIN 重试

## 结论与范围

STAB-1 的第十一片：验证 1i 的“停核屏障超时 → 清位 → `EAGAIN`”负例，并修复
负例暴露的两处真实缺口。

场景：`test-sched` 在 1j 正例之后建立第二个进程组。leader（victim）在 CPU1
进入 CPL3 后调用会**在内核长路径等待**的探针 syscall（中断关闭），非 leader
成员（exiter）在 CPU0 调用 `SYS_PROCESS_EXIT`：

1. `finish_process` 置终止位并停核；victim 在 CPL0，IPI 只能滞留，屏障超时，
   撤回停核 ticket、清终止位并返回 `EAGAIN`。
2. exiter 核对 errno 为 `EAGAIN`，释放内核长路径；victim 返回 CPL3 并报告。
3. exiter 重试 `SYS_PROCESS_EXIT`；本次屏障在 CPL3 停放 victim，进程拆除、
   终止位清除。

新增独立 `SMP|stopperr=` 行；1j 的 `SMP|stopexit=` 与 `SMP|sched=` 行字节不变。

## 修复的两个缺口

- **超时后的迟到停核会误停活任务**：屏障超时前发出的 IPI 在内核长路径期间
  滞留；若退出已放弃（终止位清除），目标回到 CPL3 时仍会被该请求停放。
  `quiesce` 现在在返回前撤回 ticket（推进 `SEEN`），迟到投递只 EOI/返回；
  IPI 重发间隔由 64 次自旋改为 4096，自旋上限由 20M 降为 `QUIESCE_SPINS`
  = 2M（20M 在 MTTCG 下超出 30s 运行窗口）。正例仍第一发即停放。
- **sched 镜像的停核漏 EOI**：1g 把停放定义为终态、不写 EOI；但 sched 镜像
  的落点是空闲循环，CPU 会被再次调度。未 EOI 使 0x2e 向量留在 LAPIC ISR，
  同一向量的后续停核 IPI 永不投递——本片的第二次退出一度因此无法停放。
  sched 镜像现在在停放前 EOI；生产/`shootdown-probe` 的终态停放保持不 EOI。

## 基线与输入

- 代码基线：`a44803f`（STAB-1j）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1i 终止标志与屏障](2026-12-02-stab1i-termination-quiesce.md)、
  [1j 跨 CPU 组退出](2026-12-02-stab1j-cross-cpu-group-exit.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/stop.rs` | `withdraw`（超时/成功后撤回 ticket）、IPI 间隔、`QUIESCE_SPINS`、sched 停放前 EOI |
| `kernel/src/syscall.rs` | `finish_process` 使用 `QUIESCE_SPINS` |
| `kernel/src/sched_probe.rs` | 超时负例：hold/back/again 三调用、两阶段驱动、`SMP|stopperr=` 见证与每阶段停核计数快照 |
| `kernel/src/protocol.rs`、`main.rs` | `stopperr` 行输出；sched 收尾要求三组见证 |
| `xtask/src/protocol.rs`、`qemu.rs` | `validate_sched` 由 6 行改为 7 行并校验 stopperr |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS（kernel lib 588 passed / 1 ignored） | host |
| `cargo test -p prima-x86_64-kernel --lib --features sched-percpu-probe exit_code_keeps` | PASS：1 | host（仅该用例） |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮，stopexit 与 stopperr 均为 `stopped=1` | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：计数不变 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

`-smp 2` 与 `-smp 4` 的 stopperr 行分别为 `online=2`/`online=4`，其余字段一致。

## 失败、反例与限制

1. **事件契约再次变化**：`test-sched` 由 6 行事件（1j）变为 7 行——stopexit、
   sched、stopperr、PASS；前五条与 1j 逐字节一致，stopperr 追加在 sched 之后。
   `validate_sched` 与单测同步更新。
2. **仍是管理放置构造**：两阶段进程组都由 BSP 在探针收尾建立并显式分置
   CPU，不是用户可达的迁移路径。
3. **探针页不入模型**：两个组的代码/栈直接 `vspace::map_4k`；组根退休后这些
   页帧不归还（每次启动有界泄漏，已登记）。
4. **“迟到 IPI 不再误停”依赖内核长路径中断关闭**：若成员在内核路径中开中断，
   停核 IPI 会在内核来源被 EOI 消费；撤回逻辑不覆盖“投递与撤回恰好并发”的
   极窄窗口，未构造该竞态。
5. **`EAGAIN` 编码只在核内核对**：`eagain=1` 表示与 `Errno::Again` 的编码相等；
   `code` 字段仅作诊断，校验器不约束其数值。
6. **`QUIESCE_SPINS` 是探针墙钟取舍**：2M 次自旋约一秒上界，不构成生产 SLA。
7. **`-smp 4` 仍只有 CPU0/CPU1 承载负载**；未跑完整 72 轮。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：用用户可达的迁移/管理放置路径重测；构造“撤回与投递并发”的反例；
把探针组建立迁到 `memseg_*` 记账。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
