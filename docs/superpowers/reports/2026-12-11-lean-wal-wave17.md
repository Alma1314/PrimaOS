---
id: report-lean-wal-wave17
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-11
lifecycle: current
---

# DG-5 WAL 波次17：append 与 N 条记录扫描的状态级集成

## 结论与范围

波次12 建模了 `append` 的状态更新，波次15/16 证明了任意 N 条记录的扫描；此前
两者只在“单条记录可解析”（`append_ok_parse`）处相接。本波把 `appendModel` 接到
多记录扫描上：从规范状态（缓冲为若干记录编码 + 零尾，`used` 为累计字节），一次
append 扩展编码，随后对**新缓冲**的全新扫描多计一条记录。

新增定理（+7）：

1. `length_encodeMany`：`(encodeMany epoch flags rs).length = totalOf rs`。
2. `encodeMany_append_single`：`encodeMany (rs ++ [q]) = encodeMany rs ++ 编码(q)`。
3. `lastUniv_append_single`：`lastUniv last (rs ++ [q]) = some q.1`。
4. `totalOf_append_single`：`totalOf (rs ++ [q]) = totalOf rs + (40 + payloadLen q.2)`。
5. `writeRecord_encodeMany`：在 `totalOf rs` 处写入一条记录，得到
   `encodeMany (rs ++ [q]) ++ 零尾(k - 记录长)`。
6. `append_many_state`：规范状态上 `appendModel` 成功，并精确给出新
   bytes/used/nextSeq。
7. `append_scan_step`：`appendModel` 成功 + 对新缓冲全新 `scanAux` =
   记录数 N+1、used 为新累计、`lastSeq` 为新记录序号、`tail=false`。

定理数由 573 增至 **580**（+7）。

## 模型

规范状态：`st.bytes = encodeMany epoch flags rs ++ List.replicate k 0`、
`st.used = totalOf rs`、`st.nextSeq` 为下一条序号。

| Lean | host `recovery.rs` |
|---|---|
| `length_encodeMany` / `encodeMany_append_single` | 编码拼接与长度等同累计字节 |
| `writeRecord_encodeMany` | `writeRecord` 在 `used` 处写一条，保留前缀与零尾 |
| `append_many_state` | `appendModel` 成功分支的状态字段 |
| `append_scan_step` | `append` 后 `WalWriter::open`/`scan` 的全量计数 |

`append_many_state` 的分支前提：`¬ maxPayloadBytes < payloadLen p`
（`hplmax`）、`payloadError flags p = none`（`hpayload`）、`st.nextSeq < u64Max`
（`hnext64`）；容量检查由 `k ≥ 40 + payloadLen p` 推出。

## 本波证明的性质

- `writeRecord_encodeMany`：`writeRecord` 展开为
  `take totalOf ++ (记录 ++ drop (totalOf + 记录长))`；`take` 取回
  `encodeMany rs`，`drop` 经 `List.drop_length_add_append` 与
  `List.drop_replicate` 化为 `replicate (k - 记录长) 0`；两侧由
  `encodeMany_append_single` 与 `List.append_assoc` 对齐。
- `append_many_state`：由 `hk` 与 `length_encodeMany` 得容量充足，调用
  `append_ok_spec`；三个字段分别由 `writeRecord_encodeMany`、
  `totalOf_append_single` 与定义给出。
- `append_scan_step`：取出 `append_many_state` 的 `st'`，把 `st'.bytes` 重写为
  `encodeMany (rs ++ [q]) ++ 零尾`，再调用波次15 的
  `scanAux_encodeMany_zero`（`hparse`/`hpw` 由调用方提供），最后用
  `lastUniv_append_single` 把 `lastSeq` 化为 `some st.nextSeq`。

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
- 公理审计共 580 条，与 580 条定理声明一一对应：36 条无公理、280 条仅
  `propext`、264 条 `propext` + `Quot.sound`；`Classical.choice`、`sorryAx`、
  native 求值均为 0。本波 7 条中 3 条仅 `propext`、4 条为
  `propext` + `Quot.sound`。
- formal CI（`python3 scripts/ci.py formal`）19 步全部 passed。
- `#eval` 锚（波次17）：
  - 规范状态：三条记录（Instance/Admit/Ack，156 B）+ 100 B 零尾，
    `nextSeq=7`；append `(.ack 9 7)` → `some (7, 204, 8)`（seq/used/next）。
  - 新缓冲（`rec3 ++ [(7,.ack 9 7)]` + 52 B 零尾）扫描 →
    `some (4, 204, some 7, false)`。
  - `totalOf (rec3 ++ [(7,.ack 9 7)])` = 204；旧缓冲扫描 →
    `some (3, 156, some 5, false)`。
  - 5000 B Effect 数据 → fault 1（`tooLarge`）。

## 边界

仍是**模型证据**，不是精化证明：

1. `append_scan_step` 的 `hparse`/`hpw` 由调用方提供；它们可按波次13/15 的方式由
   payload 有效性 + `parseRecord_encode_append` 消解，本波未在定理内联。
2. `payloadError flags p = none` 作为前提；具体拒绝原因由波次12 的
   `payloadError_*` 覆盖，未在本定理内分情况。
3. 只证单次 append；多次追加需要对 append 序列归纳（未做）。规范状态假定零尾，
   任意尾部字节不在本波范围。
4. 不建模真实扇区原子性、`fsync`、整机断电或跨进程重启；服务身份匹配、
   `instance_epoch` 重编码仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
