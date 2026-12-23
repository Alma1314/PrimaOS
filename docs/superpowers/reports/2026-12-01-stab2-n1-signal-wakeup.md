---
id: report-stab2-n1-signal-wakeup
kind: report
authority: scoped-qemu-evidence
status: verified-scoped
lifecycle: current
updated: 2026-12-01
---

# STAB-2：N1 信号丢唤醒与已交付数据取消语义

## 结论与范围

定位并修复 [P5-4-1](../../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md) 登记、[STAB-2](../plans/2026-12-01-usable-system-roadmap.md)
保留的 Linux N1（loopback UDP 信号探针）在高负载下挂起问题。失败形态是
`NET|...;fork=1;interrupt=0` 之后 QEMU 超时：第一次 `recvfrom` 没有按 `EINTR`
被 `SIGUSR1` 打断，而是吞掉了 30 ms 后才到达的 `cancel` 报文；第二次
`recvfrom` 再无数据到达，永久阻塞。根因分两层：

1. **内核丢唤醒**：可投递信号若在任务进入阻塞接收**之前**到达，只进入 pending；
   `interrupt_for_upcall` 只唤醒已处于 `BlockedRecv/BlockedWait` 的目标。目标随后
   进入阻塞接收，pending 信号不会再次唤醒它。高负载下用户态任务被拉长，这个窗口
   被放大。
2. **用户态服务取消语义**：若数据已由 net 服务交付给挂起的接收，客户端适配层收
   到 `EINTR` 后查询取消（`CANCEL`）得到“已交付”，于是把这条数据当作**本次**
   `recvfrom` 的结果返回。这同时丢掉 `EINTR` 语义和报文的正确归属。

修复后高负载下 12/12 轮 N1 用户输出完整（`interrupt=1;cancel=1;restart=1`）。
修复后新增的“交付重放”使跨轮 IPC 报文总数可变化至多 2 条，验证器按有界模型扩展
（见下），丢消息仍由接收阻塞平衡与 NET 输出兜底。

**不是阶段签署。** 本报告是 QEMU/宿主测试范围证据；完整 `cargo xtask test`
72 轮未取得，高负载下启动期 `preempt_ready` 标记偶发失败已另见
[收尾等待标记落盘](2026-12-02-stab2-preempt-marker-settle.md)，7-B 不勾选。

## 基线与输入

- 代码基线：`cdd6aa7`（STAB-2 exec 段回收修复），本切片未提交时开始。
- 上位：[STAB-2](../plans/2026-12-01-usable-system-roadmap.md)、
  [P5-4-1 定向 IPI 证据](../../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md)、
  [S7-B.1](../specs/2026-11-27-stage7-smp-state-partition.md)。
- QEMU：`pc-i440fx-8.2`、`qemu64`、128 MiB，默认单核镜像（`test-net` 既有配置）。
- 宿主饥饿注入：10 个忙循环 + `nice -n 10` 运行测试（load average 9–16，8 核）。
- **诊断期临时把 `xtask::qemu::TEST_TIMEOUT` 从 30 s 放宽到 120 s**，以便高负载下
  区分“慢”与“挂起”；该常量已恢复 30 s，提交不含此改动。30 s 门限下高负载会因
  启动阶段整体变慢而超时（属环境噪声）。

## 复现与诊断证据链

1. 无负载时 `test-net` 稳定通过（10/10 轮）；10 个忙循环下 30 s 门限 12/12 轮超时，
   其中完整打印到用户负载的轮次停在 `NET|...;fork=1;interrupt=0`。
2. 临时放宽到 120 s 后，同一高负载配置下 5/6 轮仍在 `interrupt=0` 后**永久挂起**
   （120 s 不足以完成），排除“只是慢”。
3. 读代码确认两条独立窗口：
   - `kernel/src/syscall.rs` 的 `recv_call` 在空队列时直接 `block_current()`；信号
     若在进入该调用前已 pending，`crate::signal::set_pending`（kill 路径）不会唤醒
     尚未阻塞的目标，`bootstrap::interrupt_for_upcall` 只对已阻塞状态生效。
   - `libos/linux/c/prima_syscall.c` 的 `prima_net_request` 在 `EINTR` 时发
     `PRIMA_NET_OP_CANCEL`；服务端 `prima-user/src/network.rs` 原来在数据已交付时
     返回 `Ok(0)`，客户端据此返回数据而不是 `EINTR`。之后第二次 `recvfrom` 等待新
     报文，永远等不到被第一次调用吞掉的那条。
4. 高负载改变了两个定时（30 ms 后 kill、再 30 ms 后发送报文）与宿主调度下 QEMU
   恢复顺序，使“数据先于取消到达”的竞态可稳定命中。

## 修复内容

| 路径 | 行为 |
|---|---|
| `kernel/src/bootstrap.rs` | `receive_message` 的空队列分支在置 `BlockedRecv` **之前**、持 `BOOTSTRAP_STATE` 锁检查可投递信号（`crate::signal::pending`，已按屏蔽掩码过滤）；非零则返回新错误 `IpcError::Interrupted`，不进入睡眠。与 kill 路径“置 pending（信号锁）→ `interrupt_for_upcall`（本锁）”串行，单核无睡眠窗口。 |
| `kernel/src/syscall.rs` | `ipc_errno` 把 `IpcError::Interrupted` 映射为 `Errno::Interrupted`；系统调用返回路径的 `maybe_deliver_signals` 照常投递 handler。 |
| `prima-user/src/network.rs` | `CANCEL` 遇到“数据已交付但客户端尚未读取”的快照时，把报文放回 socket 队头并把 `Receiving` 置空，返回取消成功（`1`）。客户端因此走正常 `EINTR` + 下一次接收重新交付的路径，报文不丢、归属正确。原“返回 0 由客户端接手”的语义删除。 |
| `xtask/src/protocol.rs` | `validate_timed_ipc` 扩展为“接收平衡精确、报文总数有界漂移”；见下节。 |

适配层 `prima_syscall.c` **未改动**：`EINTR` 分支在 `CANCEL` 恒返回成功后自然回到
原来的 `EINTR` 返回路径。内核修复保证“信号早于阻塞”时接收直接 `EINTR` 而不是
先阻塞再吞报文。

## 验证器模型扩展

修复让一条合法的状态转移第一次可达：数据先交付给挂起接收，随后取消把它回滚，
下一次接收再交付同一条报文。该轮因此比未竞态轮多一条交付回复。原来
`validate_timed_ipc` 要求两轮报文总数严格相等，实际观测为 `(59,458,469)` 对
`(58,458,469)`（总数差 1，接收平衡同为 11）。

扩展后的模型：两轮 `blocks - direct`（阻塞接收与直投的对应关系）必须**精确相等**；
报文总数允许漂移，上界为 N1 的 timed 信号数（2）。这不是豁免项，而是把“交付重放”
显式建模：丢消息会改变接收平衡或使总数漂出该界，且 N1 的 `NET|ok=1` 逐字节输出
仍作独立兜底。单测覆盖漂移 0/1/2 接受、漂移 3、平衡变化与下溢拒绝。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo run -q -p xtask -- test-net`（无负载） | PASS：双轮 | QEMU BIOS，30 s 门限 |
| `cargo run -q -p xtask -- test-net`（10 忙循环，诊断 120 s 门限） | 修复前 5/6 轮 `interrupt=0` 后挂起；修复后 12/12 轮 N1 输出完整，9 轮全 PASS、3 轮 `preempt_ready` 失败 | QEMU BIOS，宿主饥饿 |
| 同负载对照（去掉内核 pending 检查） | 12 轮：2 轮 `preempt_ready` 失败、1 轮 120 s 收尾超时，N1 均完成 | QEMU BIOS |
| `cargo test -p prima-user --lib network::tests` | PASS：3 | host |
| `cargo test -p prima-x86_64-kernel --lib -- bootstrap::tests::receive_message_does_not_block_when_signal_is_already_pending` | PASS | host |
| `cargo test -p xtask timed_ipc` | PASS：1（新模型正反例） | host |
| `cargo test --workspace` | PASS：1260、0 failed（25 个测试二进制） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 unsafe（52 文件）、S6-X3 | host/静态 |
| `cargo run -q -p xtask -- test-process` / `test-tty` / `test-async` / `test-rust` | PASS（W4–W7、I1、V5、R1–R3 各双轮） | QEMU BIOS，默认镜像 |

修复后的关键用户输出：

```text
NET|pair=1;zero=1;large=1;drop=1;reuse=1;badfam=1;fork=1;interrupt=1;cancel=1;restart=1;closed=1|ok=1;err=0
```

## 失败、反例与限制

1. **`preempt_ready` 高负载偶发失败**：启动期见证的 `mark1/mark2` 出现
   `0/0`、`1/0`、`0/2`（期望 `1/2`），QEMU 仍在 120 s 内完成并打印完整 NET 行。
   同负载对照（去掉内核 pending 检查）出现 `0/2` 2 轮和 1 轮收尾超时，说明与本次
   内核修复**无直接因果**。机制已定位为探针收尾早于自旋标记写入，修复见
   [收尾等待标记落盘](2026-12-02-stab2-preempt-marker-settle.md)。
2. **完整套件未取得**：未运行完整 `cargo xtask test` 72 轮；聚焦 process/tty/
   async/rust 与 net 双轮通过。不以聚焦通过替代套件通过。
3. **诊断门限**：高负载结论来自临时 120 s 门限；30 s 门限下高负载轮次会启动超时，
   不能据此声称“30 s 下高负载通过”。测试常量已恢复。
4. **适配层取消语义变更**：`CANCEL` 对已交付未读数据从“返回 0 由客户端接手”改为
   “回滚队头并返回 1”。适配层 `!(cancelled & 1) && state->ready` 分支因此不可达，
   保留为防御；服务端单测已更新并覆盖回滚后重新交付。若未来有其它客户端依赖旧
   `0` 语义，需登记。
5. **验证器有界漂移**：报文总数允许至多 2 条漂移，依据是 N1 的两次 timed 信号。
   若程序增加 timed 信号次数，该上界必须同步更新，否则会把合法重放判为失败。
6. **单核内核修复窗口**：`receive_message` 的检查与 `block_recv_task` 在同一
   `BOOTSTRAP_STATE` 锁内完成，与 kill 路径的“置 pending 后请求该锁”串行，单核
   无窗口。SMP 下 `set_pending` 用信号模块自己的锁，仍可能交错；N1 运行在默认
   单核镜像，跨核信号唤醒的丢唤醒矩阵不在本片范围（P5-3b 系列另行覆盖）。
7. **服务端队列顺序**：回滚把快照放回 `head - 1`，前提是交付与取消之间该 socket
   没有其它交付（服务端单线程 pump 一次只交付一条）；若未来并行 pump，需要改为
   携带序号回滚。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认 boot 事件或默认 `-smp 1`；
默认镜像不编译任何探针 feature。本片关闭 P5-4-1 登记的“N1 `interrupt=0` 后挂起”
（在当前探针与单核范围），并显式登记高负载 `preempt_ready` 偶发失败的复现输入、
无因果对照与未决状态。后继：`preempt_ready` 标记高负载失败根因；V2 超时的同族
定位；完整 `cargo xtask test` 72 轮；STAB-1 的 shootdown/COW/帧回收接线。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
