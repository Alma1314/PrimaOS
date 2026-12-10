---
id: report-lean-wal-wave10
kind: report
authority: scoped-model-evidence
status: validated-with-limits
updated: 2026-12-10
lifecycle: current
---

# DG-5 WAL 波次10：CRC32C 实现与段头编码往返

## 结论与范围

波次8–9 把记录与段头校验判决交给 oracle（`crcOk`、`headerCrc`），并把
`encode_segment_header` 留在模型外。本波按 host `prima-runtime/src/recovery.rs`
实现位级 Castagnoli CRC32C，新增真实判决 `segmentHeaderCrcOk`/`recordCrcOk` 和
段头编码器 `encodeSegmentHeader`，并证明

- `crc32c` 空串为 0、`123456789` 得标准校验值 `0xE3069283`；
- 前缀组合 `crcUpdate_append` / `crc32c_append`；
- 字节 < 256 时结果 < `2^32`（`crc32c_lt`）；
- 编码结果 32 B、前 28 B 保持，且各字段按小端读回原值；
- 编码段头携带自身有效 CRC（`segmentHeaderCrcOk_encode`）；
- `parseHeader segmentHeaderCrcOk (encodeSegmentHeader h) = .ok h`
  （`parseHeader_encode`，前提为字段宽度与 `segment_bytes ≥ 32`）。

定理数由 436 增至 **465**（+29）。全部波次8/9 定理名、证明与公理类别不变；
`recordCrcOk` 只是新增真实函数，既有扫描/解析定理仍对任意 oracle 成立。

## 模型

| Lean | host `recovery.rs` |
|---|---|
| `crcPoly` / `crcBit` / `crcBits` / `crcByte` / `crcUpdate` / `crc32c` | `crc32c`：初值全 1、逐字节异或、每字节 8 次反射多项式 `0x82F63B78` 步骤、末尾取反 |
| `segmentHeaderCrcOk` | `parse_segment_header`：`crc32c(bytes[..28]) == get_u32(bytes, 28)` |
| `recordCrcOk` | `parse_record`：`crc32c_parts(bytes[..36], &[0;4], payload)` 等于 offset 36 的存储值 |
| `leBytes` / `encodeSegmentBase` / `encodeSegmentHeader` | `encode_segment_header`：magic、版本、头长 32、服务名、epoch、容量，随后前 28 B 的 CRC |
| `parseHeader_encode` | `parse_segment_header ∘ encode_segment_header = id`（字段宽度内） |

`recordCrcOk` 的定义假定被判定缓冲恰为一条记录（`parseRecord` 以
`bs.take total` 调用 oracle）：读 offset 36，CRC 输入为前 36 B + 4 个零校验字节
+ offset 40 起的负载。

## 本波证明的性质

**CRC 实现**

- `crc32c_nil`：空串 CRC 为 0。
- `crc32c_check`：`[0x31..=0x39]`（ASCII `123456789`）映射到 `0xE3069283`
  （标准 Castagnoli 校验值，`#eval` 亦打印 3808858755）。
- `crcUpdate_append`：`crcUpdate crc (a ++ b) = crcUpdate (crcUpdate crc a) b`。
- `crc32c_append`：公共形式的增量组合。
- `crcBit_lt` / `crcBits_lt` / `crcByte_lt` / `crcUpdate_lt` / `crc32c_lt`：
  输入字节 < 256 时寄存器与最终值严格小于 `2^32`。
- `xor_mask_cancel`：末尾取反可撤销，用于组合证明。

**段头编码读回**

- `leBytes_length`、`leBytes_all_lt`、`all_lt_append`：字节表长度与 0..255 界。
- `mod_expand2` / `mod_expand4`：小端 2/4 字节读回展开为低 16/32 位。
- `encodeSegmentBase_length`（28）、`encodeSegmentHeader_length`（32）、
  `encodeSegmentHeader_take28`（前 28 B 不变）。
- `readU32_encode_0`、`readU16_encode_4/6`、`readU64_encode_8`、
  `readU32_encode_16/24/28`：按 host 偏移逐字段读回原值（`% 2^32`/`% 2^64`）。
- `segmentHeaderCrcOk_encode`：编码后的段头 CRC 判决为 `true`。
- `parseHeader_encode`：完整往返成立，返回原 `SegmentHeader`。

**反例锚**

`#eval` 覆盖：编码后解析得 `some (17, 4, 100)`；改动 offset 15 的字节或清零
offset 28 的 CRC 都得到 `checksum`（fault 3）；`recordCrcOk` 对零校验的
`recBytes` 返回 `false`，即真实 CRC 不再无条件接受。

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
- 公理审计共 465 条，与 465 条定理声明一一对应：34 条无公理、257 条仅
  `propext`、174 条 `propext` + `Quot.sound`；无 `Classical.choice`、
  `sorryAx` 或 native 求值。本波 29 条中 4 条仅 `propext`
  （`crcUpdate_append`、`crc32c_check`、`leBytes_length`、`all_lt_append`），
  其余 25 条为 `propext` + `Quot.sound`。
- `Checks/RecoveryWAL.lean` 原先把 `leBytes` 作为本地辅助定义；Formal 现在导出
  同名定义，本地副本删除后所有波次8/9 锚取值不变（避免歧义）。
- `#eval` 锚（波次10）：
  - `crc32c []` = 0；`crc32c [0x31..=0x39]` = 3808858755；
    `crc32c (leBytes 0x11223344 4)` = 1506866366。
  - `(encodeSegmentHeader ⟨17, 4, 100⟩).length` = 32。
  - `parseHeader segmentHeaderCrcOk (encodeSegmentHeader ⟨17, 4, 100⟩)` =
    `some (17, 4, 100)`。
  - 改 offset 15 字节 → fault 3；清零 offset 28 CRC → fault 3。
  - `recordCrcOk (recBytes 1 16 2)` = `false`（零校验记录被真实 CRC 拒绝）。

## 边界

仍是**模型证据**，不是精化证明：

1. CRC 用 `Nat` 位运算表达，假设输入字节 < 256；不建模机器字回绕、常量时间
   或硬件指令实现。
2. `recordCrcOk` 已是真实函数，但**记录编码器与五种负载（Instance/Admit/
   Effect/Result/Ack）的字节布局尚未建模**，因此没有记录级的
   `parse ∘ encode = id`；留待后继波次。
3. 段头编码器只证明字段解码与 CRC 一致性；不建模 `service_name` 身份匹配、
   `instance_epoch` 单调发布或 `set_instance_epoch` 的原地重编码。
4. `openSegmentModel` 的“两次解析同一缓冲一致”假设不变；不建模模拟并发写。
5. 真实扇区原子性、`fsync` 顺序、整机断电、跨进程重启与 `TableFull` 服务层
   传播仍未建模。

未改 Rust；本波不关闭 DG-5、不勾选 7-G。
