---
id: report-stab2-preempt-marker-settle
kind: report
authority: scoped-qemu-evidence
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-2：抢占探针收尾等待自旋标记落盘

## 结论与范围

修复 [N1 信号报告](2026-12-01-stab2-n1-signal-wakeup.md) 登记的高负载启动期
`preempt_ready` 标记缺失（`mark1/mark2` 出现 `0/0`、`1/0`、`0/2`，期望 `1/2`）。
根因在探针收尾条件：`preempt_tick` 只累计每任务被抢占次数，达到阈值即收尾；宿主
饥饿时 PIT 中断连续注入，任务可能在执行自旋代码首条写指令前就被抢占，收尾时数据
帧仍为 0。这不是内核地址空间或 TLB 缺陷：同负载对照已确认与 N1 修复无关。

修复后干净环境的 `preempt_ready` 行**逐字节不变**（`ticks=4;pre1=2;pre2=2` 与全部
地址/标记相同）；高负载 300 s 门限下 6/6 轮通过，标记失败在本实验未再出现。本片
是探针可靠性修复，不勾选任何阶段退出条件。

## 基线与输入

- 代码基线：`21a3ba0`（STAB-2 N1 信号修复），本片未提交时开始。
- 上位：[STAB-2](../plans/2026-12-01-usable-system-roadmap.md)、
  [N1 信号报告](2026-12-01-stab2-n1-signal-wakeup.md)。
- QEMU：`pc-i440fx-8.2`、`qemu64`、128 MiB，默认单核镜像。
- 宿主饥饿注入：10 个忙循环 + `nice -n 10`（load average 8–16，8 核）。
- 诊断期临时把 `xtask::qemu::TEST_TIMEOUT` 从 30 s 放宽到 120/300 s，均已恢复。

## 复现与诊断

1. 高负载下 `test-net` 偶发 `preempt_ready markers (0/0|1/0|0/2)` 失败，QEMU 仍能
   完成并打印完整 NET 行；干净环境 10/10 轮不出现。
2. 同负载对照（去掉 N1 的内核 pending 检查）同样出现 `0/2` 与收尾超时，排除
   “N1 修复引入”。
3. 机制：两任务自旋代码是 `mov rax, SPIN_DATA_VA; mov [rax], id; jmp $`，只写一次
   标记。`preempt_tick` 在 `PREEMPTS[任务] >= 2` 且两任务都达标时立即 `finish()`；
   若中断在写指令前连续命中，`witness()` 读到的数据帧仍为 `prepare_spin` 清零的 0。
   失败值 `0/0`（两任务都未写）与该机制一致。

## 修复内容

| 路径 | 行为 |
|---|---|
| `kernel/src/preempt.rs` | 新增 `PREEMPT_SETTLE_LIMIT = 1000`；`preempt_tick` 收尾条件改为 `finish_ready(抢占计数, 标记, ticks)`：两任务各被抢占至少 2 次，**且**两任务标记已落盘（`1`/`2`），或 tick 达到上限（fail-stop，由校验器拒绝，不无限运行）。 |
| `kernel/src/preempt.rs` | 提取 `spin_probe()`（数据帧与标记）供收尾检查与 `witness()` 共用，避免两处页表翻译逻辑漂移；`finish_ready` 为纯函数并新增 host 单测。 |

正常时序下任务第一次运行就写标记，收尾条件立即满足，故干净环境的事件数值与顺序
不变；只有“标记尚未落盘”的高负载时序会多轮转几次。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo run -q -p xtask -- test-net` | PASS：双轮；`preempt_ready` 行与修复前逐字节相同 | QEMU BIOS，30 s 门限 |
| 高负载 `test-net`（10 忙循环，120 s 诊断门限） | 12 轮：10 轮全 PASS，2 轮整体超时（其中一轮已到 `cancel=1`，无标记失败） | QEMU BIOS，宿主饥饿 |
| 高负载 `test-net`（同负载，300 s 诊断门限） | PASS：6/6 轮 | QEMU BIOS，宿主饥饿 |
| `cargo test -p prima-x86_64-kernel --lib preempt::tests` | PASS：9（含新收尾判定正反例） | host |
| `cargo test --workspace` | PASS：1261、0 failed（25 个测试二进制） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 unsafe（52 文件）、S6-X3 | host/静态 |

关键对比（干净环境，逐字节相同）：

```text
preempt_ready|status=ok|data=ticks=4;pre1=2;pre2=2;root1=0x55000;root2=0x5e000;...
;kstack2_top=0x100001df000;data1=0x66000;data2=0x69000;mark1=0x1;mark2=0x2
```

## 失败、反例与限制

1. **修复范围是探针收尾，不是被测机制**：仍按原条件验证两任务各自地址空间、
   CR3/内核栈与互异数据帧；本片只保证“见证采集前标记已落盘”，不改变被证明的
   抢占性质。
2. **上限 fail-stop**：若标记在 1000 tick 内仍未落盘，探针照常收尾并让校验器拒绝，
   而不是无限运行；该路径未在高负载下实际触发（本实验均在上限前完成）。
3. **120 s 高负载仍可能整体超时**：宿主饥饿下 QEMU 墙钟时间可能超过 120 s，与
   标记逻辑无关；300 s 门限下同负载 6/6 通过。测试常量已恢复 30 s，不能据此声称
   30 s 下高负载通过。
4. **干净环境数值逐字节不变**：仅对本次构建与 QEMU 配置成立；若未来自旋代码、
   启动顺序或 `PREEMPT_THRESHOLD` 变化，需重新核对事件数值。
5. **诊断门限**：高负载结论来自临时放宽的门限，提交不含门限改动。
6. **未定位的剩余启动期慢**：高负载下偶发无输出的启动超时（历史 P5-4-1 亦记录）
   仍属宿主环境噪声，未作为本片修复目标。
7. **未跑完整套件**：未取得完整 `cargo xtask test` 72 轮结果。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认 boot 事件、默认 `-smp 1`。
干净环境 `preempt_ready` 事件逐字节不变，高负载下的收尾延后仅影响探针自身轮转次数。
后继：V2 超时的同族定位、宿主饥饿下启动期整体慢的分离、完整 72 轮套件、STAB-1
的 shootdown/COW/帧回收接线。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
