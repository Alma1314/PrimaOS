---
id: report-stab4b-guest-cap-quota
kind: report
authority: scoped-qemu-regression
status: verified-scoped
lifecycle: current
updated: 2026-12-03
---

# STAB-4b：guest 内 Capability 域配额、隔离与恢复

## 结论与范围

补齐 STAB-4a 的 host-only 限制：在 `shootdown-probe` 镜像收尾阶段用**活的
Task 域**执行一次真实的 Capability 配额检查。

- 对目标域连续派生直到 `CapacityExceeded`，要求域计数恰为
  `MAX_CAPABILITIES_PER_SPACE`（64）；
- 再派生必须继续被拒；同时 init 域仍可派生（跨域隔离）；
- 从目标域丢弃一个位置后再次派生成功（恢复与对账）。
- 见证 `SMP|shootdown=` 新增 `cap_quota=1`；既有 14 个字段保持不变。

## 基线与输入

- 代码基线：`70f462f`（STAB-4a）。
- 上位：[USABLE-0 路线](../plans/2026-12-01-usable-system-roadmap.md)（STAB-4）、
  [按能力空间的 Task 与 Capability 准入](../specs/2026-12-03-stab4-space-quota.md)。

## 实现内容

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `probe_capability_quota`（仅 `shootdown-probe`）：填充、拒绝、跨域隔离、drop 后恢复；不改变普通镜像 |
| `kernel/src/shootdown_probe.rs` | 收尾阶段对 `made2.task_id` 活域执行检查；`Witness.cap_quota`；`evidence_ok` 要求为 1 |
| `kernel/src/protocol.rs`、`xtask/src/protocol.rs`、`xtask/src/qemu.rs` | `SMP|shootdown=` 新增 `cap_quota`，校验等于 1 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS | host |
| `cargo test -p xtask` | PASS：235 | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，`cap_quota=1` | QEMU BIOS，MTTCG |

反例敏感性：临时移除 `derive_capability_to_holder` 的域预检后，同一矩阵以
`SMP|FAIL|quota-fill` 失败；恢复后四轮全过。

## 失败、反例与限制

1. **只覆盖 Capability 维度**：Task 配额与线程退出对账仍是 host 反例；
   guest 内尚未打满 Task 域。
2. **域是活 Task 而非 Process**：探针使用 held Task id 作为域持有者
   （无 Process 的 `space_of` 回退），未覆盖 `cap_space` 共享线程组。
3. **收尾执行**：配额阶段放在所有 TLB/停核阶段之后，避免 64 个位置影响
   前序槽位预算；正常镜像不编译该函数。
4. **事件契约变化**：`SMP|shootdown=` 追加 `cap_quota` 字段；前 14 个字段
   与 STAB-1p 逐字节一致。
5. **未重跑完整 72 轮**：本片只新增 `shootdown-probe` 条件代码，默认镜像
   事件与路径不变；STAB-4a 的完整 72 轮证据仍适用。

## 阶段/profile 影响与后继

不勾选 7-C 或任何阶段退出条件；不改变 profile、默认事件与默认 `-smp 1`。
后继：guest 内 Task 域耗尽、Process 共享 `cap_space` 与页帧/队列/审计维度。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
