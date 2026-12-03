---
id: report-dg5-wal-codec
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2a：WAL 段/记录编解码与损坏处理（host 片）

## 结论与范围

把 [DG-5-1 冻结的 WAL 记录格式](../specs/2026-12-04-dg5-recovery-protocol.md)
落成可执行的 `prima-runtime::recovery`：

- `PWLG` 段头（32 B）与 `PWLR` 记录头（40 B）+ 变长负载的编解码，全部小端；
- CRC32C（Castagnoli）覆盖段头或“记录头（校验字段置零）+ 负载”；
- 顺序扫描：尾部不完整记录整体丢弃并报告 `tail_truncated`；中部 magic/
  版本/校验/序号错误返回错误，由调用方保留段并 fail-closed；
- 记录停止后允许全零未写区；出现非零尾随字节视为损坏。

本片**不接线任何服务**：不分配段、不写真实日志、不重建请求表、不实现
`QUERY`/重放或监督者。DG-5-2 仍依赖 DG-4-2 与服务接线。

## 基线与输入

- 代码基线：`2562241`（DG-5-1）。
- 契约：[DG-5-0/1 恢复协议](../specs/2026-12-04-dg5-recovery-protocol.md)。
- 格式约束：段头偏移 0/4/6/8/16/24/28；记录头 0/4/6/7/8/12/20/28/36；
  `MAX_DATA_BYTES=4096`。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery.rs`（新） | `SegmentHeader`、`ClientRequestId`、`WalPayload`、`RecordRef`；`crc32c`；`encode_segment_header`/`parse_segment_header`；`encode_record`/`parse_record`；`scan`/`scan_segment` |
| `prima-runtime/src/lib.rs` | 导出 `recovery` 模块 |

### 关键语义

- **负载布局**：Instance 12 B；Admit 16 B；Effect 16 B + 数据；
  Result 20 B + 数据；`client_cookie` 在记录头，`client_seq` 在负载。
- **校验**：段头覆盖前 28 B；记录覆盖头前 36 B + 4 个零字节 + 负载。
- **扫描**：严格递增 `seq`；全零尾视为未写区并结束；`<40 B` 的非零尾视为
  不完整记录（`tail_truncated`）；其余 magic/版本/校验/长度错误 fail-closed。
- **拒绝**：未知 flags、超限数据（>4096 B）、非 12/16/20 B 的固定负载、
  Instance 记录携带非零 `client_cookie`。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `segment_and_all_record_kinds_roundtrip` | 段头 + 四种记录的编码/解析与字段一致 |
| `incomplete_tail_is_dropped_and_reported` | 截断最后一条记录：前序有效、`tail_truncated`、`last_seq` |
| `interior_corruption_fails_closed` | 首条记录负载翻转一位 → `Checksum` |
| `bad_segment_or_record_version_is_rejected` | 段头/记录版本 9 → `BadVersion` |
| `zero_tail_is_free_space_and_nonzero_garbage_is_corrupt` | 全零尾正常结束；非零尾随 → `BadMagic` |
| `sequence_must_strictly_increase` | 重复/回退 `seq` → `BadSequence` |
| `oversized_payload_and_unknown_flags_are_rejected` | 4097 B 数据 → `TooLarge`；未知 flags → `BadHeader` |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：8 passed（7 项新增 + 既有过滤） | host |
| `cargo test --workspace` | PASS：1298 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | host + 构建 |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base 2562241` | PASS | 文档 |

**未运行 QEMU**：该模块未被镜像中的任何服务调用，默认镜像行为与事件不变；
接入服务属于 DG-5-2。

## 失败历史与适配

1. **扫描 API 把段头当记录**：首版 `scan` 直接扫描整个段，测试全部返回
   `BadMagic`。修正为 `scan` 只扫记录区，并新增 `scan_segment` 先校验段头；
   未放宽任何损坏判据。
2. **编码未拒绝超限数据**：首版只检查总负载上限，4097 B 的 Effect 数据仍能
   编码。增加 `MAX_DATA_BYTES` 检查后返回 `TooLarge`。
3. **闭包借用逃逸**：`scan` 的 visitor 生命周期未与输入绑定，测试无法收集
   `RecordRef`。改为显式 `'a`，API 只借用输入、不分配。

## 限制

1. **未接线**：没有段分配、持久化、服务重启或请求表重建；编解码不构成恢复。
2. **无压实/保留窗口**：段满策略与已结果记录回收未实现；扫描不修改段。
3. **无 `QUERY`/去重**：`ClientRequestId` 只被编解码；服务协议尚未携带请求 id。
4. **持久性边界**：格式只保证服务重启后可读；整机断电一致性属 7-F/FS-R3。
5. **CRC32C 为逐位实现**：无查表，适合有界日志；性能未测量。
6. **零尾假设**：扫描把全零尾视为未写区；若未来段复用/压实留下非零旧数据，
   必须先清零或引入显式日志尾长度，否则会 fail-closed。

## 阶段/profile 影响

DG-5 的 WAL 格式从契约变为 host 可执行代码；恢复、监督者与结果查询未实现，
DG-5 不关闭、不勾选 7-G。默认镜像无变化。

## 后继关系

- DG-5-2：监督者持有的段、Store 接入、`QUERY`/去重与客户端重连（依赖 DG-4-2）。
- 压实/保留窗口与段满错误出口。
- 写入侧 API（追加、段头发布）与真实段 I/O。
