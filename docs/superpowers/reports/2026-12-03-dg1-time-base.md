---
id: report-dg1-time-base
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-03
---

# DG-1：统一时间基座、TLB 期限与注入模型

## 结论与范围

落实 [DG-1 时间域契约](../specs/2026-12-03-dg1-time-domain.md) 的 DG-1-1/2/3：

- 新增 `kernel/src/time.rs`：TSC→ns 纯转换（`u128` 中间量）、单调投影、回退/溢出
  计数、`calibrated`；host 4 项模型测试。
- TLB `publish_wait` 在**已校准镜像**叠加物理截止（1 s），迭代上限保留；未校准
  （默认镜像）行为不变。
- `shootdown-probe` 启动时间校准并新增“截止先于确认”用例：迭代上限取
  `u32::MAX`，只能由物理截止返回未确认；见证 `ack_deadline=1`。
- 停核 `quiesce` 按同口径接入；`sched-percpu-probe` 镜像启动校准，超时负例
  见证新增 `deadline=1`（时间源可用、期限路径启用），`-smp 2/4` 各两轮通过。
  该见证不单独证明由截止而非迭代触发。

本片是**实现与模型证据**：真实 TSC 回退、频率差、每核偏移无法在本机 TCG 注入，
tick↔ns 统一与形式化仍未完成。不勾选 7-B。

## 基线与输入

- 代码基线：DG-1 契约提交 `88d5242`。
- 契约：[DG-1 时间域](../specs/2026-12-03-dg1-time-domain.md)。
- 上位：[跨层设计缺口收口计划](../plans/2026-12-01-design-gap-closure.md)（DG-1）。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/time.rs`（新） | `ns_from_cycles`、`Clock`（单次读 `hz`，循环内只读 TSC，单调、回退计数）、`ACK_DEADLINE_NS`、`QUIESCE_DEADLINE_NS`、`calibrated` |
| `kernel/src/tlb.rs` | `publish_wait` 在时间源可用时叠加物理截止；新增 `probe_deadline`（时间源可用且 `limit=u32::MAX` 时返回被截断的 ticket） |
| `kernel/src/stop.rs` | `quiesce` 同口径叠加 `QUIESCE_DEADLINE_NS`；未校准退化为迭代 |
| `kernel/src/shootdown_probe.rs` | 新增 `ack_deadline` 见证与“截止先于确认”用例（抑制 ACK → 物理截止返回 → 解除后补确认） |
| `kernel/src/sched_probe.rs` | 停核超时负例见证新增 `deadline`（时间源可用） |
| `kernel/src/protocol.rs` | `SMP|shootdown` 追加 `ack_deadline`；`SMP|stopperr` 追加 `deadline` |
| `kernel/src/main.rs` | shootdown 与 sched 镜像在矩阵前启动时间校准；失败即 `*-time-domain` |
| `xtask/src/protocol.rs`、`qemu.rs` | 解析并断言 `ack_deadline=1`、`deadline=1`；PASS 行追加字段 |

### 行为与事件变化登记

- **新增字段**：`SMP|shootdown` 在 `queue_quota` 后追加 `ack_deadline`；此前字段的
  名称、顺序与值不变。`xtask` 解析器同步新增，未知字段仍拒绝。
- **探针用例**：shootdown 镜像新增一次 1 s 物理截止等待；仅该 feature 镜像。
- **新增字段**：`SMP|stopperr` 在 `code` 后追加 `deadline`；既有字段不变。
- **时间校准**：shootdown 与 sched 镜像在矩阵前轮询 PIT 校准 TSC（不开中断），约
  两个 PIT 周期；默认镜像不启动。
- **默认镜像**：未校准，TLB/停核等待仍走迭代上限；完整 72 轮事件应逐字节不变。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1280 passed / 0 failed（kernel 含 4 项时间模型测试） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，见证含 `ack_deadline=1` | QEMU，`-smp 2/4` |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮，`eagain=1 deadline=1` | QEMU，`-smp 2/4` |
| `PRIMA_LINUX_ELF=/usr/bin/busybox … test` | PASS：`full BIOS suite: 36 programs, 72 runs`；exit=0 | QEMU BIOS |

## 失败与限制

1. **真实硬件注入未取得**：TSC 回退、频率差、每核偏移在 TCG 下无稳定注入手段；
   本片只提供公式级模型证据（host），不宣称真实硬件上已验证。
2. **tick↔ns 未统一**：既有物理等待（`expire_physical_waits`）仍以 PIT tick 为
   期限单位；TLB/停核用 TSC ns。两者混算会引入未冻结误差，保留为未决。
3. **停核期限见证有限**：sched 镜像已校准并见证 `deadline=1`，超时负例仍返回
   EAGAIN；但未单独证明该次超时由物理截止而非迭代上限触发。
4. **每核偏移未校准**：依赖 Invariant TSC 同步假设；未实现 AP 上线时的偏移投影。
5. **期限值未冻结**：1 s 是实现常量，不是性能门槛；校准误差与调度延迟界未量化。
6. **无形式化**：时间转换与期限只有单元测试，无模型证明。

## 阶段/profile 影响

DG-1 的时间基座、TLB 期限与截止见证落地；停核机器证据、tick↔ns 统一与硬件级
注入仍未完成，DG-1 不整体关闭。不勾选 7-B、不改变 P5 签署状态。

## 后继关系

- 停核镜像校准与 idle 唤醒矩阵。
- 物理等待的 tick↔ns 统一（需等待/ABI 语义裁决）。
- 上位：[跨层设计缺口收口计划](../plans/2026-12-01-design-gap-closure.md)。
