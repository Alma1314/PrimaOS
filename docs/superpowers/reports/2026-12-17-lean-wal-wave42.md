---
id: report-lean-wal-wave42
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次42：switch.rs PWSW 双 bank 控制块与原子切换

## 结论与范围

本波按 `prima-runtime/src/recovery/switch.rs` 建模 `PWSW` 16 B 双 bank 控制块、
`read_control`/`choose_active`/`next_bank`、`compact_and_publish` 的压实-重扫-
发布原子流程与 `attach_active` 槽选择。新增 72 条定理（含辅助引理），定理数
932 → **1004**。

## 模型

| Lean | host `switch.rs` |
|---|---|
| `switchMagic=0x57535750`, `encodeSwitchBank`/`decodeSwitchBank`/`readSwitchBank` | `write_bank`/`read_bank`：16 B magic/version/active/previous/generation/CRC32C 与合法性校验 |
| `publishSwitchBank`/`switchBankAt` | 在 32 B 控制块中更新目标 bank 并保留另一 bank |
| `readSwitchControl` / `chooseSwitchActive` / `nextSwitchBank` | `read_control`/`choose_active`/`next_bank`：空/有效/撕裂、最新代次胜出、写目标 bank |
| `compactAndPublishModel` / `SwitchPublishOut` / `SwitchErr` | `compact_and_publish`：校验 activeSlot/控制状态/代次严格递增 → `compactLogModel` → 重扫拒绝撕裂尾 → `write_bank` 发布 |
| `SwitchSlot` / `attachActiveModel` | `attach_active`：按控制块选槽调用 `attachLogModel`，空回退槽 0、撕裂 fail-closed、不发布新 epoch |

## 本波证明的性质

- 编解码：`encodeSwitchBank_length`/`_fields`、`readSwitchBank_encode`
  （合法控制字节往返）、`readSwitchBank_blank`/`_badMagic`/`_badVersion`/
  `_badChecksum`/`_badFields`；`encodeSwitchBank_rejects_bad_active`/`_bad_previous`/
  `_same_slot`/`_zero_generation`。
- 控制块选择：`readSwitchControl_blank`、`_one_bank_first/second`、
  `_newer_first/second`（代次大者胜）、`_equal_generation_torn`、
  `readSwitchControl_torn_newest_falls_back_previous`（最新 bank 损坏回退上一已提交
  bank）、`_both_corrupt_torn`、短缓冲；`chooseSwitchActive_valid/_empty_fallback/_torn_none`；
  `nextSwitchBank_*` 全分支；`publishSwitchBank_preserves`/`_other_unchanged`/
  `_readback`/`_invalid`。
- 原子发布：`compactAndPublish_badActiveSlot`、`_torn`、`_generationNotIncreasing`、
  `_compactError`、`_tailTruncated_rejected`（目标重扫撕裂尾→CorruptTail 且不发布）、
  `compactAndPublish_empty_publishes`（空控制块写 bank0，`previous = activeSlot xor 1`）、
  `compactAndPublish_valid_publishes` 与 `_success_publishes`（合法控制块写另一
  bank、previous=当前 active、段头/槽切换发布）、`publishSwitchBank_two_banks_newest_wins`；
  `switchRescan_tornBytes` 模拟重扫拒绝。
- 挂载：`attachActiveModel_empty_selects_zero`、`_valid_selects_active`、`_torn_fails`
  （fail-closed）、`_matches_attachLogModel`、`_no_new_epoch`、
  `_torn_newest_falls_back_previous`。

## 验证

```sh
cd lean
elan run leanprover/lean4:v4.35.0 lake build Formal.RecoveryWAL
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Formal/RecoveryWAL.lean
elan run leanprover/lean4:v4.35.0 lake env lean -j 1 \
  -DautoImplicit=false -DwarningAsError=true Checks/RecoveryWAL.lean
```

- `lake build` 成功；两个单文件检查 exit 0、零错误零警告；`sorry` 0。
- 公理审计共 1004 条，与 1004 条定理声明一一对应：41 无、517 仅 `propext`、
  446 `propext` + `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 72
  条：1 无、29 仅 `propext`、42 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次42）：
  - 空控制块 read/choose/next → `([0], 0, 0)`；
  - 首次 publish bank0 → read/readback `([1,1,0,1], [1,1,0,1], [0], 1, 1)`；
  - 二次 publish bank1 → 最新代次胜出读回 `([1,0,1,2], [1,1,0,1], [1,0,1,2], 0, 0)`；
  - 最新 bank 损坏回退旧 bank → `([1,1,0,1], 1, [1,1,0,1], [0])`；
  - 两 bank 损坏 torn → `([2], 99)`（choose 返回 none）；
  - 非法控制拒绝 `[1,1,1,0]`（zero generation/bad active/same slot 拒绝，合法接受）；
  - compactAndPublish 成功 → control 双 bank/active/generation 与返回日志；
    代次不递增 `[102,1,1,1,0,1]`（控制块不变）；torn `[101,1,2]`；
  - attachActive 空控制块选槽 0 `[1,40,7,0,32,1]`、valid 选活动槽
    `[1,40,9,0,35,1]`、torn 失败 `[101]`，无新 epoch。

## 边界

仍是**模型证据**，不是精化证明：

1. 控制块以 32 B `List Nat` 建模，不建模真实内存缓冲长度错误；`compactAndPublish`
   的源 `RqLog` 已解码，目标重扫以字节函数模拟；重扫错误细分用 `SwitchErr`
   合并了部分 host `WalError`。
2. 旧槽物理销毁/保留窗口、跨整机持久化、外部监督者与真实服务接线不在范围；
   `RequestLog::open` 任意字节扫描/撕裂尾桥与 `tail_truncated` 访问器、服务层
   错误到 errno 的映射未建模。
3. 真实扇区原子性、`fsync`、断电/跨进程重启不在范围；不是 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
