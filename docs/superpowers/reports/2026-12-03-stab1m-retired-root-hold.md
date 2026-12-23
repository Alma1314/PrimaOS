---
id: report-stab1m-retired-root-hold
kind: report
authority: scoped-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-1m：退休根在 CPU 仍持有时的滞留负例

## 结论与范围

STAB-1 的第十三片：强化 1f 的退休根负例——不只检查销毁后“尚未回收”，而是在
AP 仍以该根为当前根时反复驱动回收，根必须持续滞留；最后一个 CPU 离开后才
允许释放。

- `tlb::is_retired(frame)`：探针可精确断言某个根仍在退休队列。
- `shootdown-probe` 在 `task_destroy` 后先核对根已退休，再连续 4 次调用
  `drain_retired_roots`，每次都必须仍滞留；AP 离开后再驱动回收，要求队列空且
  该根不再滞留。
- 见证新增 `retire_hold=1`。

## 基线与输入

- 代码基线：`82ec875`（STAB-1l）。
- 上位：[STAB-1 路线](../plans/2026-12-01-usable-system-roadmap.md)、
  [1f 根延迟回收](2026-12-02-stab1f-root-retirement.md)、
  [1e 激活窗口](2026-12-02-stab1e-activation-window.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/tlb.rs` | `is_retired(frame)`（`shootdown-probe`） |
| `kernel/src/shootdown_probe.rs` | 4 次滞留驱动、精确根断言、`retire_hold` 见证 |
| `kernel/src/protocol.rs`、`xtask/src/protocol.rs`、`qemu.rs` | 见证行新增 `retire_hold`，校验要求为 1 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，`retire_hold=1` | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：计数不变 | QEMU BIOS |
| `cargo run -q -p xtask -- test-net` | PASS：双轮 | QEMU BIOS，默认镜像 |

反例敏感性：临时把 `drain_retired_roots` 的“当前根引用”判断改为恒假后，矩阵
立即以 `SMP|FAIL|shootdown-root-freed-early` 失败（`retire_root` 内的首次
回收即触发既有早释放检查，先于本片新增的重复回收检查）；恢复判断后四轮全过。
因此新增的 4 次滞留检查针对“销毁当时未释放、之后的驱动误释放”这类延迟缺口。

## 失败、反例与限制

1. **只验证“仍被 CPU 持有”的滞留**：没有构造“永久不离开”的终态；本片用
   AP 受控停在根上并反复驱动，离开是显式阶段。
2. **总守卫被完全移除时先触发既有检查**：新增检查并未在“全坏实现”上首先
   报错，已如实登记。
3. **`-smp 4` 只有 CPU0/CPU1 承载本阶段**；未跑完整 72 轮（本机缺
   `PRIMA_LINUX_ELF`，Linux personality 用例不在本地覆盖范围）。

## 阶段/profile 影响与后继

不勾选 7-B 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：构造“CPU 永不离开根”的长期持有观察与用户可达的根生命周期用例。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
