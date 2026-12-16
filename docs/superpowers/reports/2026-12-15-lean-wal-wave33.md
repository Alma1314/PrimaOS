---
id: report-lean-wal-wave33
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-15
lifecycle: current
---

# DG-5 WAL 波次33：撕裂尾恢复稳定性与短尾剩余容量

## 结论与范围

波次30 给出撕裂尾重开返回清零后的规范字节，本波补其稳定性：重开后的字节是
无尾规范段，再次重开结果不变（`openSegment_ok_canon_tail_stable`）。同时证明
一个容量后果：`.short` 撕裂尾占满容量内剩余空间时其长度 `< 40 B`，重开后的
状态剩余容量不足以写入任何记录；对任意未超 `maxPayloadBytes` 的负载，
`appendModelCap` 返回 `.full` 且状态不变、`appendAllCap = none`。

新增定理（+3）：

1. `openSegment_ok_canon_tail_stable`：容量内撕裂尾段与其恢复出的规范字节
   均重开为同一 `next`/`used`/字节（二次重开幂等）。
2. `openSegment_short_tail_recovered_append_full`：`.short` 尾段重开后，对任意
   `¬ maxPayloadBytes < payloadLen p` 的 `p`，`appendModelCap` 返回
   `.err .full`（状态保持），`appendAllCap = none`。
3. `format_appendCap_torn_short_tail_append_full`：format→容量感知追加→短尾
   重开生命周期的同一容量结论。

定理数由 690 增至 **693**（+3）。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `openSegment_ok_canon_tail_stable` | `WalWriter::open` 清零撕裂尾后可再次 open，结果稳定 |
| `openSegment_short_tail_recovered_append_full` / `format_appendCap_torn_short_tail_append_full` | 短尾恢复后剩余容量 `< 40 B`，追加返回 `Full` 且不写部分记录 |

## 本波证明的性质

- 稳定性：`openSegment_ok_canon_tail` 给第一次重开；恢复字节改写成
  `openSegment_ok_canon_suffix` 的规范形（`replicate junk.length 0`），容量等式
  由 `hcap` 与长度引理得到。
- 短尾容量：`classify` 的 `.short` 分支带 `junk.length < 40`；`hcap` 给出
  `segmentBytes = 32 + totalOf rs + junk.length`，故
  `segmentBytes < (32 + totalOf rs) + (40 + payloadLen p)`，套 `appendCap_full`。
- 生命周期版本复用波次30 `format_appendCap_torn_short_tail_reopen` 与
  `hjcap`/`hk` 算术。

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
- 公理审计共 693 条，与 693 条定理声明一一对应：36 条无公理、312 条仅
  `propext`、345 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 3 条均为 `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次33，64 B 段短尾 32 B + 2 B 后缀）：
  - 首次重开与再次重开均得 `(1, 32, 66)`；
  - 恢复状态追加 `instance 3 4` → `.full`（错误码 2），状态 `(used=32, len=66)`
    不变，`appendAllCap = none`。

## 边界

仍是**模型证据**，不是精化证明：

1. 短尾结论依赖模型对 `classify` 的定义；未证 `classify` 的 `.short` 判决与
   host `parse_record` 的机器细化（仅有波次8/13 的对应引理链）。
2. 未覆盖 `incomplete`/`checksum` 尾的剩余容量，也未接 `RequestLog::open`
   发布 `Instance` 记录时的失败路径。
3. 真实扇区原子性、`fsync`、整机断电/跨进程重启不在范围。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
