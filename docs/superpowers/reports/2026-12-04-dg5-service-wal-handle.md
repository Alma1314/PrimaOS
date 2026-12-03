---
id: report-dg5-service-wal-handle
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-2c：服务持有 WAL 句柄与客户端确认消息

## 结论与范围

- Store 在段映射/VFS 挂载成功后**长期持有** `RequestLog` 到进程结束，不再每次
  请求重建；WAL 初始化失败时保持 `None`。
- 新增客户端→服务确认 tag `ASYNC_CONFIRM`：`tag | slot<<32 |
  generation_low8<<40 | watermark_low32`；代理会话加 `ASYNC_PROXY_OFFSET`。
- 服务在确认消息上校验会话 cookie、slot 与 generation，然后调用
  `RequestLog::acknowledge(channel.cookie, watermark)`；WAL 不可用返回 `ENOSYS`，
  水位内未结算返回 `EINVAL`，成功回 ACK 0。
- 默认客户端不发送确认消息；批量路径仍未记录请求。

DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/bulk.rs` | `ASYNC_CONFIRM`、`AsyncConfirm`、`encode_async_confirm`/`decode_async_confirm` |
| `prima-user/src/service.rs` | `wal` 长期句柄；`store_wal_open` 返回日志；`ASYNC_CONFIRM` 校验与 `acknowledge`；直接/代理 async 路径接入 |
| `prima-user/src/service.rs`（WAL 访问） | 仍为单一审计 unsafe 切片；日志持有到进程结束，期间不卸载段 |

### 关键语义

- **确认是可选旁路**：不发确认的客户端行为与之前完全相同。
- **代次/slot 校验**：确认必须属于活动会话且 generation 低 8 位匹配；否则 `ESTALE`。
- **不伪造成功**：WAL 不存在时确认返回 `ENOSYS`；服务不会在无日志时假装已确认。
- **水位内存态**：确认只影响当前服务实例的请求表；重启后由客户端重新确认。

## 新增 host 测试

| 测试 | 覆盖 |
|---|---|
| `async_confirm_roundtrips_and_rejects_foreign_tags` | slot/generation/watermark 往返与截断；其他 tag 拒绝 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1341 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`、stage1 boot slice；exit=0 | QEMU BIOS |

QEMU 全量套件证明长期持有 `RequestLog` 未造成栈溢出或既有事件变化；它**不证明**
确认路径被执行（无客户端发送 `ASYNC_CONFIRM`）。

## 限制

1. **无发送方**：Linux/原生客户端尚未发送 `ASYNC_CONFIRM`；只有 host 编解码与
   服务处理。
2. **仍不记录请求**：批量路径未接入 `execute_version_2`；确认只作用于（空的）
   请求表。
3. **水位不落段**：服务重启后确认状态丢失。
4. **服务栈**：`RequestLog` 长期驻留 `run` 栈帧（表 16 项 + 确认水位 16 项）；
   QEMU 启动证据必须确认无栈溢出。
5. **无空闲回收**：确认不触发压实。

## 阶段/profile 影响

Store 首次持有跨请求的 WAL 状态并接受确认消息，但尚未产生恢复行为；DG-5 不关闭、
不勾选 7-G。

## 后继关系

- DG-5-2d-2d：bulk v2 路径接入 `execute_version_2` 与水位回复。
- 客户端发送确认（Linux libos/原生）。
- WAL 压实触发与两段切换。
