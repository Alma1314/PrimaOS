---
id: report-drv3-matrix-irq-multi
kind: report
authority: scoped-implementation-and-validation
status: implemented-not-runtime-verified
lifecycle: current
updated: 2026-12-05
---

# DRV-3d：virtio-blk IRQ 观测、有界唤醒与多请求归属

## 结论与范围

按 [DRV-3c/d 契约](../specs/2026-12-05-drv3-matrix-contract.md)，在
[DRV-3c 矩阵](2026-12-05-drv3-matrix.md) 之上追加：

1. 复用已授权 PCI INTx：按配置 0x3c 的线创建/订阅/解除掩码，投递计数可见；
2. 物理时钟有界唤醒替代无限 `receive`（50 × 10 ms 上限，失败退回有界轮询）；
3. 队列深度 >1 的两个在途读请求与按头描述符/代次的完成归属；
4. 最小块服务形状 `BlockService`（token/generation/head/op、完成、错误与复位作废），
   不实现 RedoxFS、持久化、缓存或重试。

host 状态机与归属测试、`cargo test -p prima-user`、隔离副本 feature clippy 与格式
检查已有结果；**QEMU 由 lead 串行执行，本报告不声称 IRQ 已真实投递**。既有
`BLK|` 行保持逐字节不变，新增两行见证。DRV-3 不关闭、DG-7 不关闭、7-F 不勾选。

## 基线与隔离

| 项 | 值 |
|---|---|
| 基线 commit | `8168ce4` |
| overlay 文件 | `prima-user/src/blk_probe.rs` |
| overlay sha256 | `cc271e02420a195a06df37596ccbc8f718dcc8a5a33dab8708dae8ccb77eec5a`（含 DRV-3c 复核与最终见证拆分修正） |
| 隔离命令 | `mkdir -p /tmp/drv3-matrix && git archive 8168ce4 \| tar -x -C /tmp/drv3-matrix`，再叠加该文件 |
| owned 外改动 | 无（`driver.rs` 未动） |

## 实现

路径：`prima-user/src/blk_probe.rs`。

### IRQ 与有界唤醒

- `run` 从 PCI 配置 0x3c 低字节取 INTx 线，传入驱动路径；仅对 1..=15 且非 2 的线
  尝试 `dev_irq_create` → `dev_irq_subscribe` → `dev_irq_unmask`。
- 解除掩码前读一次 virtio ISR 字节（`ISR_OFFSET = 0x1000`，QEMU 8.2 布局），清除
  此前轮询完成留下的电平，使本次投递归因于本请求。
- 提交并通知后，以 `physical_time_enable`/`physical_ticks` 校准的
  `wait_physical_deadline` 进行至多 `IRQ_WAIT_TICKS = 50` 次 10 ms 有界等待；平台
  不支持物理时钟时退回 `READ_POLLS` 有界轮询。从不调用无期限 `receive`/`EXC_WAIT`。
- 完成仍由 used 环消费；IRQ 到达不是完成前提。内核在每次投递后屏蔽该线，探针不
  重复解除掩码；拆除顺序为屏蔽 → 销毁 IRQ 设备 → 丢弃 Capability。

### 多请求归属

- 主布局（头 0 / 数据 512 / 状态 2048）与第二布局（头 2100 / 数据 2116 / 状态
  2628）位于同一 CTRL 页；两个读请求（扇区 0 与 9）全部提交后只通知一次。
- `BlockService` 以 `(token, generation, head, op)` 登记归属；完成按头描述符与
  队列代次匹配，不假设提交序；旧代次、未知头与重复完成被拒；`reset` 丢弃全部
  在途归属；非 0 设备状态作为完成状态返回，由调用者分类。
- 每次完成校验 `used.len = 513`、状态 0 与对应数据区的已知模式。

### 新增见证

标准调用在既有 `reset` 行之后新增**稳定**见证行（参与两轮逐字节比较）：

```text
BLK|multi=1;req=2
BLK|irq=1;iok=1
```

动态量单独写入**诊断行**（不以 `BLK|` 开头，xtask 现有 `BLK|` 过滤器不比较）：

```text
BLKDIAG|multi_ord=0
BLKDIAG|irq_line=11;del=1;itck=1
```

`ord` 表示首个完成是登记顺序中的第一个请求（QEMU 单队列预期；实现不依赖该
顺序）。`del` 是窗口内硬件投递次数，`itck` 是有界等待 tick 数。`irq` 是对象/订阅
是否建立，`iok` 是完成校验；即使 INTx 未投递，只要完成校验成立 `iok=1`，`done`
仍可为 1（有界唤醒路径）。只读盘（`read-only=on`）调用未运行，`irq=1` 与
`iok=1` 在该路径的实测留待 lead。

## 命令与结果

以下 host 命令均设 `CARGO_NET_OFFLINE=true`。

### 隔离副本（基线 8168ce4 + overlay）

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-user --features blk-probe` | PASS：34 passed / 0 failed（含 8 项 blk_probe 测试） | host |
| `cargo clippy -p prima-user --features blk-probe --all-targets -- -D warnings` | PASS | 静态 |
| `cargo fmt --all -- --check` | PASS | 格式 |

### 共享树

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-user` | PASS：45 passed / 0 failed（当次，含他人在途测试） | host |
| `cargo test -p prima-user --features blk-probe blk_probe` | PASS：8 passed | host |
| `cargo fmt --all -- --check` | PASS | 格式 |
| `cargo clippy -p prima-user --features blk-probe --all-targets -- -D warnings` | BLOCKED：`prima-runtime/src/bulk_exec.rs:247` `useless_conversion`（他人在途文件，非本切片） | 静态 |

### host 单测（新增 3 项）

| 测试 | 覆盖 |
|---|---|
| `block_service_maps_out_of_order_completions_to_their_owners` | 后提交先完成仍按 head 归属 token/op；错误状态归属不误配 |
| `block_service_rejects_stale_and_duplicate_completions_and_reset_drops_owners` | 旧代次/重复完成拒绝；复位丢弃归属且旧完成不复活 |
| `block_service_bounds_outstanding_requests` | 归属表有界，满时 `Full` |

### QEMU（未运行，交 lead 串行执行）

```sh
cargo run -p xtask --features blk-probe -- test-blk
```

期望既有行不变并新增稳定行 `BLK|multi=1;req=2` 与 `BLK|irq=1;iok=1`；两轮 `BLK|`
行一致。`BLKDIAG|` 行只作诊断，不参与比较，也无需加入 expected。xtask 建议补丁
（在波次 1 建议基础上）：`test-blk` 与 `test-blk-ro` 的 expected 各追加
`"BLK|multi=1;req=2"` 与 `"BLK|irq=1;iok=1"` 子串（`output.contains` 为子串匹配）。
若某环境无 INTx（`irq=0`），只读调用应先实测再决定是否放宽该断言。

## 失败、反例与限制

1. QEMU 未运行：INTx 是否在 `virtio-blk-pci,disable-legacy=on` 下投递、实际线号、
   `del`/`itck` 均待实测；若 `del=0`，本切片只证明有界唤醒与完成，不证明中断投递。
2. `ISR_OFFSET = 0x1000` 是 QEMU 8.2 布局假设；错误偏移的读取在 16 KiB BAR 内是
   无副作用的普通读，但可能未真正清电平。
3. 每次解除掩码只期望一次投递（内核 dispatch 会再次屏蔽）；未做 ISR 确认后的多
   次中断复用，也未做 MSI/MSI-X。
4. 订阅会在任务邮箱留一条内核异常消息；探针不消费，交由服务循环忽略。
5. `physical_time_enable` 会启动/复用 PIT IRQ0 与期限唤醒，理论上允许其他任务在
   等待期间运行；串口行在专用 `test-blk` 调用中应保持安静，但未做并发输出注入。
6. 多请求测试固定两个请求、同一队列；完成顺序由设备决定，未制造真实乱序完成
   注入；`BlockService` 只是归属/错误形状，不含持久化与 RedoxFS。
7. `driver.rs` 与默认镜像未变；无块服务进程接线。
8. 同批 lead 复核对 DRV-3c 的修正（写准入移入真实提交路径、第二次 reset 前先停
   设备）已并入同一 overlay 文件；详见 [DRV-3c 报告](2026-12-05-drv3-matrix.md)
   的「复核修正」节。
9. 最终复核（lead）：原 `BLK|irq=`/`BLK|multi=` 行含 `del/itck/ord` 等设备/时序
   动态字段，参与两轮逐字节比较会跨环境不稳。已拆为稳定行 `BLK|multi=1;req=2`、
   `BLK|irq=1;iok=1` 与诊断行 `BLKDIAG|multi_ord=...`、
   `BLKDIAG|irq_line=...;del=...;itck=...`；`BLKDIAG|` 不匹配现有 `BLK|` 过滤器，
   无需改比较逻辑。之后重测：隔离 feature 34 PASS、clippy/fmt PASS；共享树
   `cargo test -p prima-user` 当次 45 PASS、feature 53 PASS（8 项 blk_probe）。

## 阶段/profile 影响

DRV-3 增加 IRQ 观测/有界唤醒与多请求归属的 host 证据与待运行 QEMU 命令；块服务、
持久化、MSI/多队列与 RedoxFS 仍未做，DRV-3 不关闭、DG-7 不关闭、7-F 不勾选。
阶段 tracker 由 lead 按 QEMU 结果更新。
