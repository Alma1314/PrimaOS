---
id: report-dg5-wal-writer
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2b：WAL 追加写入器（host 片）

## 结论与范围

在 [DG-5-2a 编解码](2026-12-04-dg5-wal-codec.md) 之上增加 `WalWriter`：

- `format(bytes, header)`：按 `segment_bytes` 清零并写 `PWLG` 段头，首序号 1；
- `open(bytes)`：校验段头并扫描；尾部不完整记录**整体清零丢弃**并记录
  `tail_truncated`，中部损坏返回错误且不修改缓冲；下一序号取最后有效 `seq + 1`；
- `append(epoch, flags, payload)`：空间不足返回 `WalError::Full`，不写部分记录；
  成功返回段内序号并推进。

本片仍**不接线服务**：无段分配/持久介质、无请求表重建、`QUERY`、重放或监督者；
默认镜像与事件不变。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery.rs` | `WalWriter`（`format`/`open`/`append`/`used`/`next_seq`/`tail_truncated`）；`WalError::Full`；`ScanInfo.used` |

### 关键语义

- **不半写**：`append` 先比较剩余空间与 `40 + payload_len`，不足直接 `Full`，
  不进入编码。
- **重开**：`open` 只在扫描成功且尾部截断时清零 `used..segment_bytes`；中部
  magic/版本/校验/序号错误不触碰缓冲。
- **序号**：段内严格递增且跨重开续接；`u64` 溢出按 `BadHeader` 拒绝。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `writer_formats_appends_and_reopens_with_the_next_sequence` | 格式化、两条追加、重开续接 seq=3、epoch 记录 |
| `writer_full_leaves_no_partial_record` | 精确容量下第 3 条 `Full`，已用长度不变 |
| `writer_discards_an_incomplete_tail_on_reopen` | 截断尾记录清零丢弃、`used` 回到尾前、seq 续接 |
| `writer_rejects_interior_corruption_without_modifying_the_segment` | 中部校验错误时缓冲逐字节不变 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime recovery` | PASS：12 passed（11 项 recovery 测试 + 既有过滤） | host |
| `cargo test --workspace` | PASS：1307 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`、S6-X3 | host + 构建 |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base e0e7aa4` | PASS | 文档 |

**未运行 QEMU**：模块未被镜像中的服务调用；接入属于 DG-5-2。

## 失败历史与适配

1. 首版测试用 `drop(writer)` 结束借用以读取缓冲，clippy `drop_non_drop` 以
   `-D warnings` 拒绝；改为块作用域，语义不变。
2. 尾部截断测试首版容量不足，丢弃后无法再追加完整记录；改为“声明 60 B、
   段尾仅 56 B”的不完整记录，重开后容量恰好容纳下一条 56 B 记录。

## 限制

1. **未接线**：无真实段、持久化、压实/保留窗口或请求表重建。
2. **`Full` 无回收**：段满即拒绝；压实与保留窗口待 DG-5-2。
3. **零尾假设**：`open` 依赖未写区为零；段复用前必须清零。
4. **CRC32C 逐位实现**：性能未测量。
5. **无并发写者**：调用方必须串行；未实现锁或段所有权仲裁。

## 阶段/profile 影响

DG-5 的 WAL 从格式/编解码扩展到可追加段，但仍未被任何服务使用；DG-5 不关闭、
不勾选 7-G，默认镜像无变化。

## 后继关系

- DG-5-2：监督者持有的段、Store 接入、`QUERY`/去重与客户端重连（依赖 DG-4-2）。
- 压实/保留窗口、段满错误出口与真实段 I/O。
