---
id: report-stab2-closeout
kind: report
authority: scoped-evidence-package
status: prepared-for-review
lifecycle: current
updated: 2026-12-03
---

# STAB-2 收口：已知机器失败的修复与完整回归输入

## 结论与范围

汇总 STAB-2 三项已知机器失败的诊断、修复与回归，并补上此前各片缺失的完整
72 轮证据：

- **exec 后二次 fork 取指缺页**：根因是并发 exec 段过早回收，已用 staged 位修复。
- **N1 高负载挂起**：根因是阻塞前信号丢唤醒与“已交付数据”取消语义，已修复。
- **启动期 `preempt_ready` 标记缺失/收尾偏早**：探针改为等自旋标记落盘。

三次完整套件运行中，V2 与 N1 各两轮均通过，**未复现**历史上的 30 秒超时；但
V2 原始超时的根因未单独证明（见限制）。本报告收口 STAB-2 的**技术证据范围**，
不勾选 7-B/7-C，不构成组织级签署，不将一次本机通过外推为长期稳定。

## 基线与输入

- 代码基线：STAB-2 三片（`20a98e2` → `21a3ba0` → preempt 修复）之上，
  含 STAB-1/STAB-3/STAB-4 各片。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-2）、
  [S7-B.1 §5.1](../specs/2026-11-27-stage7-smp-state-partition.md#51-ap-用户态调度准入与初次放置)。
- 原始失败登记：[P5-4-1 定向 IPI](../../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md)、
  [P5-3b-6 程序级 fork/exec](../../../archive/reports/2026-11-28-p5-3b6-program-fork-exec-post-wakeup.md)。

## 已定位缺陷与修复

| 问题 | 根因 | 修复 | 聚焦证据 |
|---|---|---|---|
| exec 后再次 fork 父/子同点取指缺页 | 两 CPU 并发 `SYS_EXEC_REPLACE` 时，先提交者调用 `reclaim_exec_segments()` 回收了另一 CPU **仍在构造**的私有段；帧被复用为零页 | staged 位隔离在途 exec 段，提交时清除，失败只丢弃本次段 | `test-sched` `-smp 2/4` 各两轮，`refork_ok` |
| N1 高负载 `interrupt=0` 永久阻塞 | 信号在任务进入阻塞接收前到达只进 pending，不再唤醒；客户端把已交付数据当作本次结果 | 内核阻塞前检查 pending 信号；服务端取消时回滚已交付数据 | 高负载 12/12 轮，`interrupt=1;cancel=1;restart=1` |
| `preempt_ready` 标记 `0/0|1/0|0/2` | 探针达阈值即收尾，宿主饥饿下任务在自旋首条写指令前被抢占，收尾读到 0 | 收尾等待自旋标记落盘（有 1000 tick 上限 fail-stop） | 干净环境事件逐字节不变；高负载 300 s 6/6 |

## 完整回归（本次新增）

同一提交链上两次完整 BIOS 套件：

| 运行 | 命令 | 结果 | V2 | N1 |
|---|---|---|---|---|
| 首版配额（256） | `PRIMA_LINUX_ELF=/usr/bin/busybox … test` | exit=1，**仅 W7** 因 Segment 帧域限失败；其余全部通过 | `run=1/2` PASS | `run=1/2` PASS |
| 配额修正（1536） | 同上 | exit=0：`full BIOS suite: 36 programs, 72 runs` | `run=1/2` PASS | `run=1/2` PASS |

首版 W7 失败与 STAB-2 无关，根因与修复见
[STAB-4f 报告](2026-12-03-stab4f-segment-frames.md)。两次运行都覆盖了历史上
V2 第一轮与 N1 第二轮的 30 秒超时点，均未复现。

## 失败、反例与限制

1. **V2 原始超时的根因未单独证明**：原失败输出停在启动期 `preempt_ready`
   （seq=31）、尚未进入 V2 用户负载；preempt 收尾修复改变了该窗口的时序，但
   P5-4-1 所述的宿主饥饿扰动未被单独注入复现。结论保留为“未复现、指向启动期
   时序/宿主饥饿，未证明同一根因”。
2. **一次（本机两次）完整通过不等于长期稳定**：STAB-6 的循环数/时长/预算尚未
   冻结，不宣称长时间无超时。
3. **宿主相关失败分开记录**：沙箱内 R3 宿主 UDP `EPERM` 属环境权限，不是内核
   回归；本证据在具备宿主 UDP 的配置下取得。
4. **N1 报文数有界漂移**：交付重放使跨轮 IPC 报文总数可变化至多 2 条，验证器按
   有界模型扩展；丢消息由接收阻塞平衡与 NET 输出兜底，未证明零漂移。
5. **原始失败记录不被覆盖**：P5-4-1 的 V2/N1 超时、沙箱权限失败与各修复片的
   中间失败均保留在原报告。

## 阶段/profile 影响

STAB-2 三项技术缺陷已修复并有聚焦与完整回归；V2 原始超时保留为“未复现且根因
未单独证明”。不勾选 7-B/7-C、不改变 P5 签署状态或阶段 7 九轨。

## 后继关系

- 稳定性长时验证：STAB-6。
- 多核完整项与扩展曲线：7-B / P5。
- 上位计划：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)。
