---
id: report-lean-wal-wave6
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-09
lifecycle: current
---

# DG-5 WAL 波次6：请求表槽物理布局的 Lean 模型

## 结论与范围

`lean/Formal/RecoveryWAL.lean` 补上波次1–5 明确登记的缺口：**请求表的槽物理布局**。
host 的请求表不是无序表，而是固定数组 `entries: [Option<Entry>; MAX_TRACKED_REQUESTS]`
（`requests.rs`）：表项占用槽下标，`admit` 取**第一个空槽**
（`position(|e| e.is_none())`）、无空槽即 `TableFull`；`apply_record` 重放时用同一
分配器；`find`/`slot` 返回**第一个**匹配下标；`acknowledge` 原地清空匹配槽
（`*entry = None`）而不移动任何表项。

定理数由波次5 的 250 条增至 **322 条**（+72）。本波**新增槽模型并证明它与列表模型
逐步一致**，因此不存在两份会漂移的语义。

> 审计口径：首次提交时写作「325 条」，那是 `Checks/RecoveryWAL.lean` 的 `#print axioms`
> **行数**——其中 4 条定理在波次3 与波次4 两个主题分组中各被审计一次，另有 1 条
> `restoreView_other_cookie_kept` 漏审计。收尾时已补齐缺失项、删除重复项，现审计条目与
> 定理声明**一一对应**（322 = 322），公理依赖结论不变。波次4/波次5 报告中的 216/253
> 同为审计行数口径。

## 模型

| Lean | host `requests.rs` |
|---|---|
| `SlotRow := Option (ReqId × Entry)` / `Slots := List SlotRow` | `entries: [Option<Entry>; 16]` |
| `toSlotsAux` / `toSlots` | 表项占满前段、其后为空槽 |
| `slotAt` / `writeSlot` | 下标读写 |
| `findSlot` / `findSlotFrom` | `find`/`slot`：第一个匹配下标 |
| `freeSlot` / `freeSlotFrom` / `hasFree` | `position(|e| e.is_none())` |
| `insertAtFree` / `admitSlots` | `admit` 的首空槽分配与 `TableFull` |
| `updateSlots` | `apply_record` 对 `Effect`/`Result`/`Unknown` 的原地迁移 |
| `applySlots` / `applySlotsStep` | `apply_record` 的重放（含 `Corrupt`/`TableFull`） |
| `clearSlots` | `acknowledge` 的原地清槽 |
| `usedSlots` | 已占用槽数 |

## 本波证明的性质

**容量与占用**

- `toSlots_length`：预算内的表恰好占 `MAX_TRACKED_REQUESTS` 行。
- `usedSlots_toSlots`：占用槽数等于跟踪请求数。
- `hasFree_toSlots` / `toSlots_full_of_budget` / `toSlots_room_of_below`：有空闲槽
  **当且仅当**表未满——`TableFull` 与「无空槽」是同一件事。
- `writeSlot_length` / `updateSlots_length` / `clearSlots_length` /
  `insertAtFree_length`：所有操作保持容量。

**首空槽分配与不移动**

- `freeSlot_spec`：第一个空下标为空，且其前所有槽均被占用。
- `findSlot_spec` / `lookupSlots_of_findSlot`：`find` 返回第一个持有该 id 的槽，
  且该槽内容就是 `lookup` 读到的表项。
- `insertAtFree_preserves_occupied`：分配器只填空槽，**从不覆盖**已占用槽——
  已受理请求的槽下标不变。
- `updateSlots_preserves_other` / `findSlot_updateSlots`：原地迁移既不移动也不丢弃
  其它槽；结算后的请求留在原槽，后续回收清的就是这个槽。
- `findSlot_writeSlot_free` / `findSlot_clearSlots_other`：写空槽、清另一 cookie 的
  槽，都不改变任何 id 的槽下标。

**回收原地释放槽位**

- `lookupSlots_clearSlots_below` / `_other` / `_above`：按 cookie 与水位清槽，
  其它 cookie 不受影响。
- `clearSlots_frees_slot`：水位内的已占用槽变为空槽，共享预算在**不移动任何表项**
  的前提下恢复。
- `lookupSlots_clearSlots_toSlots`：槽模型的回收读起来与列表模型的 `reclaimTable`
  完全一致。

**与列表模型逐步一致（防漂移）**

`SlotsAgree s t` 要求数组容量正确且每个 id 读到的表项相同。

- `slotsAgree_toSlots` / `slotsAgree_admit` / `slotsAgree_effect` /
  `slotsAgree_result` / `slotsAgree_unknown` / `slotsAgree_step`。
- `foldl_applySlotsStep_agrees` / `rebuildSlots_agrees`：**只要槽数组重放成功，
  它读起来就与 `rebuild` 完全一样**。

**重放 fail-closed**

- `applySlots_none_of_missing`：需要既有表项的记录找不到槽即整体失败（`Corrupt`）。
- `applySlots_table_full` / `admitSlots_foldl_full` / `admitSlots_duplicate`：
  数组满后任何新 id 都无法受理，而重复 id 在满数组里仍按重复处理。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake build
elan run leanprover/lean4:v4.35.0 lake env lean Checks/RecoveryWAL.lean
```

- 单文件检查（沙箱线程配额下 `lake build` 会因 `failed to create thread` 失败，
  用 `-j 1` 等价验证）：
  `lake env lean -j 1 -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean`
  与 `… Checks/RecoveryWAL.lean` 均 exit 0、**零错误零警告**。
- `sorry` 计数：`Formal/RecoveryWAL.lean` 与 `Checks/RecoveryWAL.lean` 均为 0。
- 公理审计（322 条，与定理声明一一对应）：29 条无公理、225 条仅 `propext`、68 条
  `propext` + `Quot.sound`；**无 `Classical.choice`、`sorryAx` 或 native 求值依赖**。
- 可执行锚印证槽布局：
  - `(toSlots []).length = 16`；`usedSlots (toSlots slotTable) = 16`；
    `hasFree = false`、`freeSlot = none`——16 条已满。
  - 16 条 `Admit` 重放后 `usedSlots = 16`、`hasFree = false`；**第 17 条使整段重放
    失败**（`isSome = false`）——`TableFull` fail-closed。
  - `freeSlot (toSlots [一条]) = some 1`，分配器把新 id 写在下标 1。
  - 回收后 `usedSlots = 0`、`hasFree = true`，被清 id 的 `findSlot`/`lookupSlots`
    均为 `none`——原地释放、不移动。
  - 孤儿 `Effect` 的重放 `isSome = false`。

## 边界

本波仍是**模型证据**，不是精化证明。不绑定 `PWSW`/`PWLR` 字节、CRC、扇区原子写、
`fsync`/持久化顺序或真实掉电。

本波新登记的边界：

1. 槽下标在服务 API 上不可观察，因此 `SlotsAgree` 只约束「容量 + 每个 id 读到的
   表项」，**不声明**模型数组与 host 数组的下标一一对应（模型表用头插、host 用首空
   槽追加）。下标级性质（首空槽、不移动、原地清槽）在槽模型内部成立并已证明。
2. `applySlots` 的 `Result` 迁移沿用波次5 的决定（`done` 不被重写），与 host
   `apply_record` 的无条件覆盖仍存在已登记差异。
3. `TableFull` 在服务层的传播、压实触发时机、`MAX_ACKNOWLEDGED_CLIENTS` 确认槽表的
   物理布局、序号 `u64` 溢出、`open` 的 u32 溢出、尾部坏记录丢弃与中部 fail-closed
   的区分、跨进程重启与整机断电仍未建模。

本波不关闭 DG-5，不勾选 7-G。
