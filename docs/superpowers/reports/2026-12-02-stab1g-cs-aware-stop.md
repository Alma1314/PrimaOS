---
id: report-stab1g-cs-aware-stop
kind: report
authority: scoped-qemu-matrix
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1g：CS 感知的远程停核

## 结论与范围

STAB-1 的第七片：建立“停止并确认组内远程 CPU 不再执行用户代码”的最小机制，
为进程组退出前的停核准入提供机器证据。

- 外部 IRQ 入口把**被中断 CS** 作为第二参数交给分派器。
- 停核请求按 CPU 发布单调 ticket；专用向量 `0x2e`（IRQ14）只在 CPL3 来源
  执行停放，内核来源返回并由发送方重试。
- 停放路径：EOI 不做（停核是终态且用户根未必映射 LAPIC 窗口）→ 切到内核根
  → 撤出当前根快照 → 回收退休根 → `hlt`；被中断的用户现场不再恢复。
- 矩阵：第二个真实任务根 R2，AP 进入 CPL3（IF=1）并用用户代码写入“已进入
  CPL3”标记与 RFLAGS；BSP 核验后发送停核 IPI，全部 AP 必须确认停放。

## 基线与输入

- 代码基线：`b94e871`（STAB-1f）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1f 报告](2026-12-02-stab1f-root-retirement.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `prima-x86_64-ostd/src/entry.rs` | 外部 IRQ handler 签名改为 `(line, interrupted_cs)`；入口从硬件帧偏移 128 读 CS |
| `kernel/src/stop.rs` | 停核 ticket、CPL3 判定、停放入口（新增） |
| `kernel/src/irq.rs` | 停核向量与 shootdown 排空路由 |
| `kernel/src/smp.rs` | `stop_cpu`；`inherit_lapic_window` 把 LAPIC 窗口 PML4 项复制进自建内核根 |
| `kernel/src/main.rs` | 构造内核根后继承 LAPIC 窗口 |
| `kernel/src/shootdown_probe.rs` | 第二个用户根、CPL3 标记与 RFLAGS 校验、排空 pending IPI、停核矩阵 |
| `xtask` | 协议字段 `stop_safe` 与校验 |

**发现并修复**：自建内核根原先只复刻镜像/直映射/栈，克隆出的任务根不含 LAPIC
窗口，CPL0 IRQ handler 在任务根上 EOI 会访问未映射地址。现在引导根中已建立的
LAPIC 窗口项被复制进内核根，任务根继承后可在 handler 内 EOI。

另一个实测约束：之前 shootdown 阶段在 IF=0 下投递的 IPI 积存在 IRR；AP 进入
CPL3 后若以未路由/未 EOI 的方式交付，ISR 优先级会阻塞更低向量的停核 IPI。
矩阵在进入用户前于 AP 根下短暂开中断，由 `tlb::irq_ack` EOI 并排空。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：全部 crate | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮；新增 `stop_safe` 等于 AP 数 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

## 失败、反例与限制

1. **停核是终态**：handler 不写 LAPIC EOI，CPU 停在本 CPU `hlt` 循环；同向量
   不再复用，也不支持停止后再唤醒。用于终止流程，不是通用抢占/迁移机制。
2. **尚未接入 `terminate_process`**：发送方在目标处于内核（尤其等待
   `bootstrap` 锁）时不会得到确认；从持锁的销毁路径直接等待会死锁。接入前须
   把“预检/释放锁/停核/重取锁/拆除”重排，或定义内核态安全停点。
3. **被中断内核栈被放弃**：停放不恢复现场；目标任务必须已在终止集合内。
4. **CPL3 判定依赖入口 CS 偏移**：入口栈布局改变必须同步测试；当前由矩阵和
   现有 IRQ 探针覆盖。
5. **MTTCG 环境**：停核矩阵只覆盖 `tcg,thread=multi` 的 2/4 vCPU BIOS。
6. **未跑完整 72 轮**。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：把停核重排进进程组退出（预检后释放 `bootstrap` 锁）、覆盖目标处于内核
的停点或拒绝语义、并发销毁与全量回归。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
