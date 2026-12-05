---
id: report-dg5-wal-ack-crash-window
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-5-2d-3f：确认水位持久化、原子段切换与崩溃窗口（host 片）

## 结论与范围

在 [DG-5-1 契约](../specs/2026-12-04-dg5-recovery-protocol.md) 的请求表之上落实本片
[scoped 契约](../specs/2026-12-05-dg5-wal-ack-switch.md)：

- 新增 `KIND_ACK=5` 记录，把客户端确认水位写入 WAL；`attach`/`open` 重建水位，
  已确认旧序号重开后仍是 `Retired`/`NotFound`，不回到 `New`。
- `acknowledge` 先落段后改内存；追加失败不回收任何表项。
- `compact_into` 把确认水位写入目标段；目标段重开保留回收点。
- 新增两段切换控制块（`PWSW`、16 B、CRC32C）：目标段完整写入并重扫通过后才发布；
  撕裂/空控制块退回旧槽；旧段保留不擦除。
- 新增 `prima-runtime/tests/dg5_crash_window.rs`：受理/执行/结果/回复/确认各点
  崩溃后，已提交副作用不重复，旧身份 `StaleHandle`/`Retired`，`Unknown`/`InProgress`
  不伪报 `Complete`。

本片**未接线服务**、未实现跨进程重启、自动压实触发或整机断电持久化。DG-5 不关闭、
7-G 不勾选。

## 基线与隔离验证方式

共享工作树在实施期间被其它成员的在途改动占用（DG-4 正做 `NodeId`/`FileObjectId`
宽化，`prima-runtime` 暂时无法编译；DG-3 同时修改 `device.rs`/脚本）。按团队约定，
本片 host 验证先在**隔离副本**上进行：

- 基线：`8168ce4`（`docs: 登记 DG-3/DG-5 形式化与 G6 工具证据`）。
- 命令：`mkdir -p /tmp/dg5-wal-verify && git archive 8168ce4 | tar -x -C /tmp/dg5-wal-verify`，
  仅叠加下表 owned 文件。
- 隔离副本的证据归本片；DG-4 集成后，lead 在共享树复核
  `cargo test -p prima-runtime` PASS（含 `dg5_crash_window` 15 项）与
  `cargo test -p prima-user` PASS（34 项）。该共享树结果由 lead 执行，不是本片
  独立运行；本片自有命令与结果见下表。

### Overlay 文件与 SHA-256

| 文件 | SHA-256 |
|---|---|
| `prima-runtime/src/recovery.rs` | `9a39be76ff760506760a33215a87aae24a2feee7bd9729b836061566b90c94ad` |
| `prima-runtime/src/recovery/requests.rs` | `341066e8a45f0c451e22649aeecb1ba5ef87d9b2dcf959509b8fe20cfb77304c` |
| `prima-runtime/src/recovery/switch.rs`（新） | `38cdbc971bba33b8bcc2a8516ae17fb61c1dd48710ef6d478f902bf806defcc1` |
| `prima-runtime/tests/dg5_crash_window.rs`（新） | `dbfeb7da17396fc7ca23e3d22cf36de03520a47957f461d713e60aacc8f14bb4` |

共享树中的这四个文件与隔离副本逐字节一致（`diff -q` 全部 MATCH）。未修改
`Prima OS 实现阶段.md`、catalog、`Cargo.toml/lock`、xtask、kernel、lean 或他人文件。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/recovery.rs` | `KIND_ACK=5`；`WalPayload::Ack{client_cookie,next_seq}`；编码拒绝 0 cookie/0 水位；解析按 8 B 负载校验；未知 kind 仍 `BadKind` fail-closed |
| `prima-runtime/src/recovery/requests.rs` | `restore` 并入 `Ack`、扫描后移除已确认的 `Complete`/`Unknown`、未结算即 `Corrupt`；`acknowledge` 先追加后改内存；`compact_into` 写入水位；`apply_record` 忽略 `Ack`；新增 `segment_bytes()` |
| `prima-runtime/src/recovery/switch.rs`（新） | `SwitchControl`/`read_control`/`choose_active`；`compact_and_publish`（压实→重扫校验→写控制块）；`attach_active`（按控制块选槽） |
| `prima-runtime/tests/dg5_crash_window.rs`（新） | 4 个确认持久化反例 + 8 个崩溃窗口用例 + 3 个段切换用例 |

### 关键语义

- **持久水位**：`Ack` 的 `next_seq` 是“可丢弃点”。重开时请求表状态仍由
  Admit/Effect/Result 重建，随后按水位移除已结算项；若水位内仍有 Admit/Effect，
  段自相矛盾即 `Corrupt`（不截断、不格式化）。
- **续发水位不倒退**：`watermark = max(表内最大序号+1, acknowledged)`，回收后仍
  保持确认水位（维持既有 R4 纠偏）。
- **确认原子性**：先校验“不半回收”，再追加 `Ack`，最后改内存；`Full` 等追加失败
  不改任何内存状态。
- **切换原子性**：控制块单独校验；目标段有撕裂尾部即拒绝发布；控制块有效但目标
  打不开时 fail-closed，不静默回退（回退会复活已确认身份）。

## 反例：修复前失败、修复后通过

在**未叠加实现**的 `8168ce4` 上先运行新测试（仅使用当时已有 API 的 12 个用例），
`CARGO_NET_OFFLINE=true cargo test -p prima-runtime --test dg5_crash_window`：
**8 passed / 4 failed**。四个失败均为确认水位丢失：

```text
attach_preserves_acknowledgement_and_retires_old_id
  left: 1 right: 2   (acknowledged 必须跨 attach 保留)
open_preserves_acknowledgement_and_retires_old_id
  left: 1 right: 2
compacted_target_reopen_does_not_treat_acked_id_as_new
  left: 1 right: 2
crash_after_ack_rejects_reuse_as_retired_and_is_not_complete
  left: 1 right: 2
```

其中 `compacted_target_reopen_does_not_treat_acked_id_as_new` 直接复现
“压实丢记录 + 水位丢失 ⇒ 旧 id 从 `Retired` 回到 `New`”的重复副作用风险。
修复后同一文件 **15 passed / 0 failed**。三个段切换用例在引入切换 API 后新增，
无法在旧 API 上编译运行，故不列入上述“修复前失败”集合；它们与确认持久化用例共同
覆盖切换后水位保持与撕裂控制块退回。

## 命令与结果

隔离副本 `/tmp/dg5-wal-verify`（基线 `8168ce4` + 上表 overlay），原始输出在
`/tmp/dg5-wal-*.log`，均设 `CARGO_NET_OFFLINE=true`。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test -p prima-runtime` | PASS：lib 135 passed / 0 failed；`dg5_crash_window` 15 passed / 0 failed；exit 0 | host |
| `cargo fmt --all -- --check` | PASS，exit 0 | 格式 |
| `cargo clippy -p prima-runtime --all-targets -- -D warnings` | PASS，exit 0 | 静态 |
| `cargo check -p prima-user` | PASS，exit 0 | 跨 crate（服务消费方） |

**未由本片运行**：共享树 workspace/lint、QEMU（`cargo xtask test-async`）、
`docs.py build/check`。共享树 `cargo test -p prima-runtime`/`-p prima-user` 已由 lead
在 DG-4 集成后复核通过；其余由 lead 串行执行。

## 限制

1. **未接线服务**：默认客户端不发送 `ASYNC_CONFIRM`；`prima-user` 的确认路径
   现在会写 `Ack` 记录，但默认镜像不触发。既有 `test-async` 的 CONFIRM 用例针对
   关闭/普通/重置会话，按契约在访问 WAL 前即 `EACCES`，默认事件应不变；仍需 QEMU 复核。
2. **仅服务重启可读**：段“持久”只指服务重启后可按字节重开；整机断电一致性与
   `fsync` 属 7-F/FS-R3。
3. **旧段不删除**：切换后旧段保留但不清理；保留期限、物理销毁与自动清理未实现。
4. **无自动触发**：何时压实在段满前由调用方决定；本片只提供 `compact_and_publish`。
5. **容量与并发**：确认水位最多 16 个客户端；段满时 `acknowledge` 显式 `Full`；
   源/目标与请求表均须串行，未加锁。
6. **切换是 host 模型**：控制块与两段都在内存切片上，不证明真实介质上的原子扇区写；
   崩溃由丢内存后重读模拟，不是断电注入。
7. **Gate 排除**：Gate 投递线仍无稳定请求 id，不在本片覆盖内。

## 阶段/profile 影响与集成

本片把 DG-5 的确认与压实从“内存、非原子”推进到“段内持久、原子发布（host）”，
仍不接线服务、不覆盖跨进程重启，DG-5 不关闭、7-G 不勾选。

lead 集成需完成：更新阶段跟踪/证据索引（本片新增 spec/report）；运行
`python3 scripts/docs.py build/check` 生成 catalog；在 DG-4 集成后于共享树重跑
`cargo test -p prima-runtime`、workspace、`cargo xtask lint`；建议再跑
`cargo xtask test-async` 确认默认 QEMU 事件不变。

## 后继关系

- 服务接线：段满前按确认水位触发 `compact_and_publish`，确认消息落段。
- 跨进程重启与外部监督者（DG-5-4b/7-G）。
- 旧段保留窗口、物理回收与整机断电（7-F/FS-R3）。
