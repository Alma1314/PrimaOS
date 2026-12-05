---
id: design-dg5-wal-ack-switch
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-05
---

# DG-5-2d-3f：确认水位持久化、原子段切换与崩溃窗口（host 契约）

## 范围与上位关系

本文件冻结 [DG-5-1 记录格式](2026-12-04-dg5-recovery-protocol.md) 的一个**局部修订**：
把客户端确认水位从“仅存于服务实例内存”改为写入 WAL 段，并冻结两段压实的原子
发布/恢复规则。它针对[确认回收](../reports/2026-12-04-dg5-ack-retention.md)与
[段压实](../reports/2026-12-04-dg5-compaction.md) 两片遗留的两条限制：

1. “水位不持久、重开后由客户端重新确认”；
2. “确认表不写入目标段，目标段重开后的限制不变”。

在**同一服务实例内压实并切换段**的场景下，这两条不再成立：已确认的旧
`ClientRequestId` 在目标段重开后必须是 `Retired`/`NotFound`，不得回到 `New`。
主协议文件中“确认表仍不写入目标段”的表述对非切换的旧 host 片保留为历史限制；
本文件对切换/重开路径取代该表述。服务接线、跨进程重启与整机断电仍不在范围。

本文件不取消 DG-5 的其它义务，也不勾选 7-G。

## 记录扩展：`KIND_ACK = 5`

沿用 version 1 段/记录头；新增记录类型 `kind = 5`，读者对未知 kind 早已
`BadKind` fail-closed，不会误解释为既有类型。字段：

| 位置 | 字段 | 说明 |
|---|---|---|
| 记录头 offset 28 | `client_cookie` | 水位所属客户端，必须非 0 |
| 负载 8 B | `next_seq` | 已确认的下一序号，必须非 0 |
| 记录头 offset 20 | `instance_epoch` | 写入该记录的实例（重放不参与判定） |

- `next_seq` 含义与 §“确认与回收”一致：`seq < next_seq` 的 `Complete`/`Unknown`
  可回收，查询返回 `NotFound`，再受理返回 `Retired`。
- 同一 cookie 的 `Ack` 必须单调；重放遇到回退或 0 值视为段损坏，fail-closed。
- `Ack` 只记录回收点，不改变请求状态；请求表状态仍由 Admit/Effect/Result 重建。

## 恢复算法（在 DG-5-1 基础上）

1. 扫描时把 `Ack` 并入内存水位表：新 cookie 占用空槽；已存在则要求
   `next_seq` 不减；超过 16 个客户端水位返回 `TableFull`（显式失败）。
2. 扫描结束后，对内存请求表逐项检查：若 `client_seq < acknowledged[cookie]`：
   - 状态是 `Complete`/`Unknown` → 从表中移除（等价于已回收）；
   - 状态是 `Admitted`/`EffectPending` → 段自相矛盾，返回 `Corrupt`，不截断、不修复。
3. 续发水位 `watermark(cookie) = max(表中最大序号 + 1, acknowledged[cookie])`，
   回收后不得倒退（维持 R4 纠偏）。
4. `open` 发布**单调**新实例代次：取 `max(调用方请求值, WAL 中上一实例 + 1)`，绝不
   复用已发布代次（否则同启动内服务重启后旧 `result_epoch` 会被误判为当前实例，
   旧 OPEN 变 `Duplicate` 而非 `StaleHandle`）；`attach` 沿用上次实例代次；两者都
   必须保留水位。

## 确认写入顺序

`acknowledge(cookie, next_seq)`：

1. 先做全部校验（非 0、单调、不部分回收：水位内所有表项必须已 `Complete`/`Unknown`）；
2. 追加一条 `Ack` 记录；追加失败（如段 `Full`）时**不**改内存、不回收任何表项；
3. 追加成功后更新内存水位并移除已结算表项。

崩溃在 2 与 3 之间时记录已持久，重开得到更高水位——安全方向；崩溃在 1 与 2 之间
时无任何变化。

## 压实与原子段切换

- `compact_into` 在重建目标段后，为每个 `next_seq > 1` 的水位追加一条 `Ack`；
  目标段因此自带回收点，重开不再把旧 id 当 `New`。
- **控制块为两个 16 B 银行**（共 32 B，magic `PWSW`）。每个银行：
  `magic u32 | version u16=1 | active u8(0/1) | previous u8(0/1) |
  generation u32 | checksum u32`（校验覆盖前 12 B）。
- **发布**：只写“非最新”的那个银行，另一个银行保留上一次已提交状态；`generation`
  必须严格大于最新有效代次。全零控制块写银行 0（`previous = active ^ 1`）。
- **读取选择**：返回代次最新的有效银行；全零 → `fallback`（初始槽 0）；两个有效银行
  代次相同 → 撕裂；**非零但无可读银行 → fail-closed**，不猜活动槽、不硬编码槽 0。
  这样第二次压实（目标槽 0 已被格式化）发布撕裂时，读者退回上一个已提交银行
  （槽 1，保留较新 `Ack` 水位），而不是打开半写的槽 0。
- **旧段保留**：切换后旧段字节不擦除、仍可解析，直到外层证明新段安全；物理销毁、
  保留期限与跨整机持久化属 7-F/FS-R3，本片不实现清理。

## 崩溃窗口

| 崩溃点 | 持久状态 | 重开结局 |
|---|---|---|
| 受理前 | 无记录、无副作用 | 可安全重试一次 |
| 受理后、Effect 前 | Admit | `InProgress`；重试执行一次 |
| Effect 后、执行前 | Admit+Effect | `Unknown`；不自动重放多操作批 |
| 执行后、Result 前 | 副作用已提交、无 Result | `Unknown`；不得伪报 `Complete` |
| Result 写一半 | 撕裂尾部被丢弃 | 回退到 `EffectPending` → `Unknown` |
| Result 后、回复前 | Complete | 查询/重复提交返回既有结果；旧实例 OPEN → `StaleHandle` |
| 回复后重复提交 | Complete（同实例） | `Duplicate`；无第二副作用 |
| 确认后 | Ack | 旧序号 `Retired`、查询 `NotFound`；水位保持 |
| 切换发布前 | 旧控制块 + 旧段 | 旧段可见，新段不可见 |
| 控制块写一半 | 撕裂控制块 | 退回旧活动槽 |

## 非目标

- 不接线服务自动发送确认、不实现自动压实触发；默认客户端仍不发 `ASYNC_CONFIRM`。
- 不实现跨进程重启、外部监督者或整机断电持久化。
- 不删除/回收旧段，不冻结保留窗口与自动清理策略。
- 不改变现有公共 API；本文件只新增记录类型与切换辅助。
