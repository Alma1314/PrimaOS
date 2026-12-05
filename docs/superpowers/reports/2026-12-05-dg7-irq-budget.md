---
id: report-dg7-irq-budget
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-7-2d：IRQ 风暴预算与观测

## 结论与范围

按 [DG-7-2 契约](../specs/2026-12-05-dg7-irq-dma-contract.md) 给每条设备 IRQ 线
加时间窗预算：每 1 个 PIT tick（约 10 ms）最多 256 次硬件投递（约 25.6 kHz，
高于 COM1 最高字节率）。超预算后保持屏蔽、丢弃唤醒并锁存 `storm`，不再投递
异常；所有者显式 `dev_irq_mask(false)` 清除 storm 锁存并记审计，速率仍由时间窗
约束，窗口过期后自然恢复。

新增 `SYS_DEV_IRQ_STATUS`（99）返回 `{delivered, dropped, stormed}`，供驱动在
静默期诊断。单次投递语义不变；预算只约束唤醒率。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/irq.rs` | 每线 `LineBudget`（窗口/计数/投递/丢弃/storm）、`advance` 纯策略、`account`、`recover`、`status`；dispatch 超预算不置 pending |
| `kernel/src/syscall.rs` | 99 分派；解除掩码时清除 storm 并记审计 |
| `kernel/src/bootstrap.rs` | `AuditEvent::IrqStorm` 与 `note_irq_storm`（审计满时静默，不阻止恢复） |
| `prima-abi/src/lib.rs` | 99 常量与冻结台账 |
| `prima-runtime/src/device.rs` | `IrqStatus`、`dev_irq_status` |
| `prima-user/src/pci_probe.rs` | line 11 建 IRQ 对象并读观测，打印 `PCI|irq=` |

### 语义

- **窗口策略**：`now - window >= 1 tick` 时重开窗口并计 1；否则计数加 1。
  定时器未校准（`ticks == 0`）时不做预算。
- **超限**：`count > 256` 时 `dropped += 1`、锁存 `stormed`、返回“不投递”；
  硬件线已由 dispatch 屏蔽，不置 pending，因此不产生异常唤醒。
- **恢复**：`dev_irq_mask(false)` 清除 storm 锁存并记 `IrqStorm` 审计；**不重置**
  窗口与计数，避免正常解除掩码把风暴预算清零。窗口自然过期后恢复投递。
- **观测**：`dev_irq_status` 返回累计投递/丢弃与当前 storm 锁存。
- **SMP**：IRQ 上下文无锁，窗口重置与计数在跨 CPU 时是近似值，但有界性与
  不阻塞中断的性质成立。

## 见证

`cargo run -p xtask --features pci-probe -- test-pci` 两轮，新增行逐字节一致：

```text
PCI|irq=1;irqdrop=0;irqstorm=0
```

- 探针对 virtio 的 line 11 建 `InterruptLine` 设备与异常源，`dev_irq_status`
  返回零投递/零丢弃/无 storm，随后销毁设备与 Capability。
- **未在 QEMU 注入真实风暴**：默认 TTY 路径保持原有中断投递；风暴阈值由
  host 纯策略测试覆盖，机器侧只验证观测接口与正常路径不被预算改变。

## host 测试

| 测试 | 覆盖 |
|---|---|
| `budget_window_suppresses_past_the_limit_and_resets_on_the_next_window` | 窗口内累计、超过 256 判超限、下一窗口重新计 1 |

## 命令与结果

以下命令均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1373 passed / 0 failed | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | 构建/静态 |
| `cargo run -p xtask --features pci-probe -- test-pci` | PASS：两轮，含 `PCI|irq=` 行 | QEMU（探针） |
| `cargo xtask test` | PASS：`36 programs, 72 runs`，exit=0 | QEMU（默认镜像） |

## 限制

1. 无真实 QEMU 风暴注入；阈值只有 host 纯策略证据。TTY/COM1 正常速率远低于预算。
2. 预算约束的是异常唤醒投递，不阻止所有者自己反复解除掩码；CPU 占用仍由
   所有者循环决定。
3. SMP 计数为近似值；共享 IRQ/MSI 仍未支持。
4. 审计在解除掩码的任务上下文追加；IRQ 路径本身不写审计。

## 阶段/profile 影响

DG-7-2 的 IRQ 所有权、风暴预算与观测已落地；DG-7-3 队列校验/背压、DG-7-4 重置
竞争与驱动崩溃恢复仍缺，DG-7 不关闭、7-F 不勾选。
