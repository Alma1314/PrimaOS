---
id: report-lean-wal-wave4
kind: report
authority: scoped-model-evidence
status: validated-with-limits
lifecycle: current
updated: 2026-12-08
---

# DG-5 WAL 波次4：多 cookie 请求表键重构的 Lean 模型

## 结论与范围

`lean/Formal/RecoveryWAL.lean` 完成**请求表键重构**：`Table` 的键由裸客户端序号
`Nat` 改为完整的 `ClientRequestId = (client_cookie, client_seq)`（新增 `ReqId`）。
定理数由波次3 的 191 条增至 **216 条**（+25）。本波是**原地重构**而非并行模型：
波次1–3 的所有操作（`lookup`/`admitEntry`/`markEffected`/`markUnknown`/`markDone`/
`stepTable`/`rebuild`/`query`/副作用账本）全部按新键重写，因此不存在两份会漂移的
语义。

重构的动因是波次3 明确登记的边界：host 的请求表以 `(client_cookie, client_seq)`
为键，每个 cookie 有独立的确认水位，而 `MAX_TRACKED_REQUESTS = 16` 的槽数组由**所有
cookie 共享**。单 cookie 序号视图无法表达其中任何一条。

## 键重构带来的语义修正

| Lean | host `requests.rs` | 修正前（波次1–3） |
|---|---|---|
| `ReqId {cookie, seq}` / `Table := List (ReqId × Entry)` | `ClientRequestId` | 键为裸 `Nat` 序号，同序号即同一请求 |
| `reclaimView t a` | `entry.id.client_seq < acknowledged_next(acknowledged, entry.id.client_cookie)` | 用单一水位判断**所有**表项 |
| `reclaimOk t a` | `restore` 的扫描后一致性检查 | 用单一水位检查**所有**表项 |
| `reclaimTable t cookie watermark` | `acknowledge` 的 `*slot = None` | 按序号回收，会清掉其它 cookie 的表项 |
| `maxSeq t cookie` / `resumeWatermark t a cookie` | `watermark(client_cookie)` 先按 cookie 过滤再取最大 | 全表最大序号抬高每个 cookie 的续发点 |
| `ackPrecheck` | `acknowledge` 的水位内结算检查 | 其它 cookie 的未结算表项会误拒本 cookie 的确认 |
| `admitView` / `retired` | `admit` 的 `client_seq < acknowledged_for(client_cookie)` | 按单一水位判退休 |
| `admitBounded` / `maxTrackedRequests` | `MAX_TRACKED_REQUESTS = 16` 全局槽数组 | 未建模 |

## 本波新增的多 cookie 定理

单 cookie 模型无法陈述、只有换成对键后才能表达的性质：

- `two_cookies_same_seq`：两个 cookie 可同时持有同一序号，是两条独立请求
  （表长为 2，互不覆盖）。
- `settle_one_cookie_keeps_other`：结算一个 cookie 的请求不影响另一 cookie 的同序号请求。
- `reclaimView_other_cookie` / `lookup_reclaimTable_other_cookie`：回收与水位
  严格按 cookie 作用域，一个客户端的确认绝不退休另一客户端的请求。
- `ackPrecheck_ignores_other_cookie`：另一客户端的未结算请求不阻塞本客户端的确认。
  波次3 的单水位预检会误拒这种情形。
- `resumeWatermark_other_cookie` / `resumeWatermark_gt_admitted`：续发水位按
  cookie 独立，且该 cookie 已受理序号恒低于其续发水位。
- `acknowledge_keeps_other_cookie`：确认一个 cookie 后，其它 cookie 的表项仍可查询。
- `admitBounded_budget_is_global` / `full_table_rejects_new_cookie`：16 槽是**全局**
  预算而非按 cookie 配额——一个客户端的流量可以耗尽其它客户端的槽位。
- `reserved_cookie_retired` / `ackOf_zero_cookie`：cookie `0` 保留，
  `acknowledged_for(0) = 1`，其下无序号可被受理。
- `compactAcks_single_cookie`：压实为每个 cookie 各写一条 `Ack`，任何客户端的
  已退休身份都不因压实复活。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake build
elan run leanprover/lean4:v4.35.0 lake env lean Checks/RecoveryWAL.lean
```

- `lake build`：`Build completed successfully (26 jobs)`，exit 0，
  `warningAsError=true` 下无警告。
- 公理审计（216 条）：19 条无公理、154 条仅 `propext`、43 条 `propext` +
  `Quot.sound`；**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。
- 可执行锚印证多 cookie 语义：
  - `lookup (admitEntry (admitEntry [] ⟨2,7⟩ 1) ⟨5,7⟩ 1) ⟨2,7⟩` 与 `⟨5,7⟩`
    各自返回 `some (Entry.admitted 1)`，表长 2——同序号共存。
  - `reclaimView … (fun c => if c = 5 then 9 else 0) idA` 保留 cookie 2 的
    序号 7；把水位改挂到 cookie 2 则回收——回收按 cookie 作用域。
  - `admitBounded fullTable ⟨3,1⟩ 1 → none`（满表拒绝**新 cookie** 的首个请求，
    证明预算是全局的），`admitBounded fullTable ⟨9,1⟩ 1 → some`（同 cookie 已有
    id 仍按重复处理，不需要新槽）。

## 边界

本波仍是**模型证据**，不是精化证明。不绑定 `PWSW`/`PWLR` 字节、CRC、扇区原子写、
`fsync`/持久化顺序或真实掉电。`MAX_TRACKED_REQUESTS = 16` 的**共享槽预算**已建模，
但槽的物理布局、`TableFull` 在服务层的传播与压实触发时机未建模；`admitBounded`
只建模「有无空槽」这一判定，不建模 host 先写段再改内存的顺序。序号 `u64` 溢出、
`open` 的 u32 溢出、尾部坏记录丢弃与中部 fail-closed 的区分、跨进程重启与整机断电
仍未建模。`Effects` 账本已按 `ReqId` 重键，但副作用与请求的跨 cookie 隔离只由
`applyEffect_other` 的一般性保证，未单独陈述。

本波不关闭 DG-5，不勾选 7-G。
