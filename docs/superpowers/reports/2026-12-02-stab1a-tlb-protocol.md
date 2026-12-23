---
id: report-stab1a-tlb-protocol
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-02
---

# STAB-1a：TLB shootdown 协议基础设施与每 CPU 根快照

## 结论与范围

STAB-1 的第一片：把跨 CPU 单页失效的目标集、ticket 与确认判定提取为默认镜像
编译的基础设施，并在每次写 CR3 恢复任务后记录每 CPU 当前根。本片**不发 IPI、
不接入任何映射/COW/fork/exec/exit 路径**，也不改变默认镜像事件；接入与跨 CPU
证据留给 1b/1c/1d。

目标集不是只比较 CR3，而是比较**叶 PTE 的物理地址**：共享上级页表（如 BSP 根
与 AP 根共享的窗口槽）与共享 root 的线程都会被覆盖。这一判定在 host 单测中固定；
真实跨 CPU 生效在 1b 接入后验证。

## 基线与输入

- 代码基线：`9f0176a`（STAB-2 抢占探针收尾），本片未提交时开始。
- 上位：[STAB-1](../plans/2026-12-01-usable-system-roadmap.md)、
  [P5-4-2 单页 shootdown 探针](2026-12-01-p5-4-2-tlb-shootdown.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/tlb.rs` | 新增默认编译模块：每 CPU `CURRENT_ROOT/CURRENT_TASK` 快照、`record_current`、`targets_from`（纯函数）与 `targets`（按每 CPU 当前根走查叶 PTE 物理地址）、`next_ticket`、`should_service`/`acked`/`ticket_complete` |
| `kernel/src/vspace.rs` | 新增 `leaf_entry_phys(root, va, map)`：沿 4 KiB 表链返回叶 PTE 物理地址；大页/缺层返回 `None` |
| `kernel/src/sched.rs` | 单核与每 CPU 两条 `resume` 路径在写 CR3 后调用 `tlb::record_current`（仅更新原子快照，不改变调度行为） |
| `kernel/src/tlb_probe.rs` | 三个协议纯函数改为引用 `crate::tlb`，删除本地重复定义；探针行为不变 |

`tlb.rs` 在 1b/1c 接入调用点前带模块级 `dead_code` 豁免，接入后删除；报告中
登记该豁免。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-x86_64-kernel --lib tlb::` | PASS：3（目标集、ticket 单调、代次/确认） | host |
| `cargo test -p prima-x86_64-kernel --lib --features tlb-probe tlb_probe::tests` | PASS：3 | host |
| `cargo build -p prima-x86_64-kernel --target x86_64-unknown-none` | PASS：0 warning | 裸机构建 |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，P5-4-2 回归 |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，P5-3b 回归 |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

默认镜像事件未变化：本片只新增未接入的纯逻辑与两个原子写。

## 失败、反例与限制

1. **未接入 IPI**：`targets` 尚无调用方；跨 CPU 实际失效与确认、有界等待在 1b
   接入后才成立。本片不宣称任何运行期 shootdown 生效。
2. **快照时点**：`record_current` 只在 `resume` 写 CR3 后更新。CPU 在内核态或
   中断中操作其它根、以及 AP 停放/WFI 时，快照停留在“最近一次恢复的根”。1b
   必须在发起 shootdown 前校准这一假设（例如目标核是否可能正在切换根）。
3. **大页不参与**：`leaf_entry_phys` 遇大页返回 `None`，目标集不包含这些 CPU；
   单页协议只覆盖 4 KiB 叶。若未来映射大页并需失效，必须另行扩展。
4. **目标集依赖每 CPU 快照可信**：若某 CPU 的快照落后，可能漏发或错发；1b 的
   矩阵需覆盖“目标 CPU 正换根”的窗口。
5. **dead_code 豁免**：模块级豁免是 1a 的显式临时状态，接入后必须移除。
6. **未跑完整套件**：未取得完整 `cargo xtask test` 72 轮结果。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认 boot 事件、默认 `-smp 1`。
后继：1b 将 `memseg_map/unmap/protect`、`vspace_access_enable` 与 COW 的 PTE 修改
统一到“改叶 → 目标集 → IPI → 有界确认 → 才释放表帧”，并移除 `dead_code` 豁免；
1c 接入 fork/exec/exit；1d 给出 2/4 vCPU 的迟到/重复/缺确认与并发换根/销毁矩阵。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
