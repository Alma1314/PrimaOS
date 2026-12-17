---
id: report-lean-wal-wave40
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-17
lifecycle: current
---

# DG-5 WAL 波次40：acknowledge 确认水位生命周期

## 结论与范围

本波建模 `prima-runtime/src/recovery/requests.rs::acknowledge` 的确认水位
生命周期：零 cookie/回退/相等空操作、未结算条目原子拒绝、16 客户端水位表满、
先追加 `Ack` 记录再更新内存与回收表项，以及追加失败/seq 耗尽时状态保留与
重开一致性。新增 23 条定理，定理数 871 → **894**。

## 模型

| Lean | host `requests.rs` |
|---|---|
| `belowSeq` / `removeBelowAux` | 按 cookie 与 `seq < next_seq` 过滤请求表项 |
| `unresolvedBelow` / `hasUnresolvedBelow` | 水位内存在未结算 `Admitted`/`EffectPending` 时整体拒绝 |
| `logAcknowledge` / `finishAcknowledge` | `acknowledge`：零 cookie、单调回退、相等空操作、未结算拒绝、水位槽位检查、`appendModelCap` 写 Ack、更新 `acks` 与回收表项 |
| `rqMaxSeq` / `rqWatermark` | 请求表最大序号与 `satNext`/确认水位合并的辅助模型 |

## 本波证明的性质

- 拒绝/空操作：`logAcknowledge_zero_cookie`、`logAcknowledge_regression`、
  `logAcknowledge_noop_equal`、`logAcknowledge_unresolved_below`（含 admitted/
  effectPending 闭式例）、`logAcknowledge_tableFull`（水位表 16 客户端满）均
  保持 `st/table/acks/recs` 不变。
- 成功路径：`logAcknowledge_success_fields` 证明 `removed = 旧表长 - 过滤后长`、
  `table = removeBelowAux`、`recs` 追加 `Ack` 记录、`st.used + 48`、
  `st.nextSeq + 1`、`st.bytes = writeRecord ... encodeRecord ...`、水位更新
  （已有 cookie 用 `setAck` 且长度不变，新 cookie 追加且长度+1）；
  `logAcknowledge_success_retained_iff` 证明保留项恰为“原表项且不在该 cookie
  水位以下”；辅助 `removeBelowAux_findRq_removed/kept`、`_mem_iff`、`_length_le`、
  `setAck_length`、`findAck_setAck_other`。
- 失败/边界：`logAcknowledge_append_err_preserves`（任意追加错误下 table/acks/
  recs 不变并保留 writer 状态）、`logAcknowledge_append_full_preserves`（容量不足
  full 且 st 也不变）、`logAcknowledge_seqExhausted`（`nextSeq=u64Max` 时部分写
  used+48、nextSeq 不变、表/水位/记录不变）。
- 重开一致性：`restoreModel_ack_only_example` 与 `restoreModel_ack_reopen_example`
  证明 Ack 记录/含 Ack 的记录序列经 `restoreModel` 恢复确认水位，且旧 Complete
  因确认水位被退休（表为空、水位保持）。辅助 `recordRqAck_ok_findAck` 连接
  成功记录的解析水位。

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
- 公理审计共 894 条，与 894 条定理声明一一对应：40 无、458 仅 `propext`、
  396 `propext` + `Quot.sound`；`Classical.choice`/`sorryAx`/native 0。本波 23
  条：1 无、14 仅 `propext`、8 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次40，view 为 `(值/错误tag, table长, recs长, used, nextSeq, acks长)`）：
  - 零 cookie → `([98,3], 1, 3, 177, 4, 0)`（badState）；回退 →
    `([98,1], 0, 4, 225, 5, 1)`（conflict）；相等 → `([0], 0, 4, 225, 5, 1)`；
  - Admitted/EffectPending 未结算 → `([98,3], ...)`（badState，原子不动）；
  - 16 水位表满 → `([98,2], 1, 3, 177, 4, 16)`（tableFull）；
  - 成功回收 Complete：`([1], 0, 4, 225, 5, 1)`（removed=1、used+48、
    acks 1）；新 cookie 成功 `([0], 0, 1, 48, 2, 1)`，随后 admit 旧序号 →
    `([98,5], ...)`（Retired）；
  - 容量不足 full `([98,11], 1, 3, 177, 4, 0)`；seq 耗尽
    `([98,12], 1, 3, 225, 18446744073709551615, 0)`（部分写，nextSeq 不变）；
  - `restoreModel` 重开 Ack 序列 → `some (0, [(9, 2)], 1)`；末记录 payload 为
    `ack 9 2`。

## 边界

仍是**模型证据**，不是精化证明：

1. `AckList` 仍以列表抽象 16 槽水位表，不建模物理槽顺序；`finishAcknowledge`
   的 `LiveOut` 错误分支保留 writer 状态但 `table/acks/recs` 不变已证。
2. `rqWatermark`/`rqMaxSeq` 仅作辅助，尚未证明与实时 `query`/续发水位的完整组合；
   尚未建模 `RequestLog::watermark/acknowledged/state/completed_epoch` 访问器与
   `compact_into`、`switch.rs` 双 bank 控制块。
3. `openLogModel` 的字节扫描/撕裂尾与 `parseRecordExact` 整段桥、`tail_truncated`
   字段与访问器留待后续；真实扇区原子性、`fsync`、断电/跨进程重启不在范围；
   不是 Rust 精化证明。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
