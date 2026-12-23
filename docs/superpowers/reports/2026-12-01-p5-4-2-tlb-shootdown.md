---
id: report-p5-4-2-tlb-shootdown
kind: report
authority: scoped-qemu-evidence
status: verified-scoped
lifecycle: current
updated: 2026-12-01
---

# P5-4-2：有界单页 TLB shootdown 协议探针

## 结论与范围

在 P5-4-1 定向 IPI 传输之上落盘首个可审计的失效协议：BSP 改写一张被所有 AP 根共享的
测试叶 PTE，以单调 ticket 广播定向 IPI；目标在 handler 内先读到旧翻译、执行 `invlpg`、
再读到新翻译，然后确认。BSP 有界轮询全部目标的确认后才进入下一轮，同代次重投递只计
忽略，受控静默确认反例必须以超时结束。`-smp 2/4` 各两轮通过，同 vCPU 两轮完整串口
输出逐字节相同。

本报告是有界 QEMU 技术证据，不是 P5-4、7-B 或阶段签署。协议未接入调度、COW、
fork/exec/exit 或帧回收路径；地址范围/大页失效、PCID、跨 CPU 共享用户 root 和运行期
fail-stop 均未实现。

## 基线与输入

- 代码基线：`eed144f`，开始时工作区干净；本次改动未提交。
- 上位：[S7-B.1 §5.3/§5.4](../specs/2026-11-27-stage7-smp-state-partition.md#54-p5-4-2-单页-shootdown-协议与探针边界)、
  [阶段 7 执行计划 S7-B.1](../plans/2026-11-06-stage7-execution.md)。
- 前序：[定向 IPI 传输](../../../archive/reports/2026-11-28-p5-4-1-directed-ipi.md)、
  [P5-3b-6 程序级 fork/exec](../../../archive/reports/2026-11-28-p5-3b6-program-fork-exec-post-wakeup.md)。
- 工具链：`nightly-2026-07-30`；QEMU 8.2.2、`pc-i440fx-8.2`、`qemu64`、128 MiB、
  TCG 单线程，沿用 `qemu_args_smp`。
- 运行日志不入库，保留于 `target/prima-os/TLB-*.log`。

## 实现内容

| 路径 | 行为与边界 |
|---|---|
| `kernel/src/tlb_probe.rs` | 共享测试窗口（PML4 槽 508）与两帧 A/B；单调 ticket、目标 `seen/ack/pre/post` 槽、重复计数；handler 在 `invlpg` 前后各一次 volatile 读；BSP 两轮 A→B/B→A 广播、有界全目标确认、重复投递与静默确认反例 |
| `kernel/src/smp.rs` | AP 根创建前映射测试窗口，使 AP 根复制同一上级页表项；AP 触摸测试页建立旧翻译后发布就绪位并 `sti/hlt` 等待；`online_mask` 对 tlb-probe 开放 |
| `kernel/src/irq.rs` | `tlb-probe` 借用 IRQ15 现有 DPL0 门；与 `ipi-probe` 以 `compile_error!` 互斥 |
| `kernel/src/main.rs`、`protocol.rs` | GS 自识别见证后运行探针，输出 `SMP|tlb=` 行；失败输出原因并以失败码退出 |
| `xtask` | 新增 `tlb-probe` feature、`test-tlb` 命令与 `validate_tlb` 逐字段校验 |

协议要点：ticket 取全局 `fetch_add`；目标只处理 `ticket > seen`，相等或更旧只计重复；
确认以 Release 写 `ack = ticket`；完成条件为全部目标 `ack ≥ ticket`（迟到/旧确认不满足
新 ticket）；任一目标缺确认即返回超时错误，不静默成功。探针只在确认后进入下一轮，
未完成 ticket 的被失效帧不复用/回收。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS，2/4 vCPU 各两轮，exit=0；同 vCPU 双轮逐字节一致 | QEMU BIOS，CPL0 单页失效与超时反例 |
| `cargo test -p prima-x86_64-kernel --features tlb-probe tlb_probe` | PASS，3 项，exit=0 | host；代次单调、迟到确认与新 ticket 完成 |
| `cargo run -q -p xtask --features smp-ap -- test-smp-ap` | PASS，2/4 vCPU 各两轮，exit=0 | QEMU BIOS，AP 启动回归 |
| `cargo run -q -p xtask --features gs3-probe -- test-gs3` | PASS，2/4 vCPU 各两轮，exit=0 | QEMU BIOS，GS 自识别回归 |
| `cargo test --workspace` | PASS，1258 passed、0 failed、1 ignored，exit=0 | host（默认 feature；探针用例另以 feature 单跑） |
| `cargo xtask lint` | PASS：fmt、clippy、裸机构建、零 unsafe（52 文件）、S6-X3，exit=0 | host/静态 |

关键见证：

```text
SMP|tlb=cpus=2;rounds=2;invalidated=2;stale_pre=2;fresh_post=2;duplicate_ignored=1;ack_timeout=1;PASS
SMP|tlb=cpus=4;rounds=6;invalidated=6;stale_pre=6;fresh_post=6;duplicate_ignored=1;ack_timeout=1;PASS
```

日志 SHA-256：`TLB-2-{1,2}` 均为
`b44804151c8677d4aab789efaf2196410de875428287068c6bc3610db545974b`；
`TLB-4-{1,2}` 均为 `abced63597122ea9cc97e70b3eea840fd3153945d807fb2abfceed07e865bd75`。

### 既有路径差分

`smp-ap` 与 `gs3` 镜像不编译 tlb-probe，改动前后 `SMP-AP` 日志哈希与 P5-4-1 记录值
一致：`SMPAP-2-*` = `ad37b7f3178f9b23108744fc179cb3c16eeae03c3b556771398c234b667cd395`，
`SMPAP-4-*` = `0a4cf827aecb927f1fe8695ba63e7f76e90ef6ed0e475c0aecc6a8f90e0db5b1`。
`GS3-2-*`、`GS3-4-*` 同 vCPU 双轮逐字节一致。默认镜像、默认 QEMU 参数和 profile 未变。

## 失败、反例与限制

1. **CPL0 探针范围**：未与用户态、调度或共享用户 root 混跑；测试页是 BSP 所有、AP 只读
   的内核窗口，不能代表用户地址空间撤销。
2. **单一在途 ticket**：每轮广播前所有目标均已确认上一轮；没有并发第二个发起方、锁顺序
   竞争或迟到确认与新请求交错的多请求压力。代次比较只由 host 单测覆盖迟到/旧确认。
3. **重复投递反例**：只对一个目标重发同 ticket，要求 `duplicate_ignored=1` 且失效计数不增；
   未覆盖多目标重复与 IPI 乱序。
4. **超时反例**：目标确实执行失效但不确认；未实跑“关闭目标 LAPIC”或丢 IPI 的硬件反例。
   ICR 与确认均有迭代上限，不承诺物理时间界。
5. **复用边界**：探针以“确认后才进入下一轮”体现确认前不复用，但没有真实的帧回收/再分配
   路径可注入；运行期回收点接线属 STAB-1。
6. **范围与缓存**：单页 4 KiB、无地址范围/大页、无 PCID/ASID、无 MMIO/PCD 属性；继承
   P5-2 的 WB 映射，不宣称真机缓存语义。
7. **文档状态值**：沿用既有 `verified-scoped`，仅覆盖上述已验证范围，未新增状态分类。

## 阶段/profile 影响与后继

P5-4 仍未完成：运行期映射变更与回收路径、地址范围失效、失败策略接线和并发发起方尚缺。
普通镜像不编译 `tlb-probe`；默认参数、profile 与阶段退出勾选不变。后继按
[STAB-1](../plans/2026-12-01-usable-system-roadmap.md) 把协议接入统一映射/COW/fork/exec/exit
路径，并处理 exec 后二次 fork 缺页与 V2/N1 超时。当前结论以
[阶段跟踪](../../authority/implementation-stages.md)为准。
