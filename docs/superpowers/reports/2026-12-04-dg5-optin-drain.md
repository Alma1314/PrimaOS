---
id: report-dg5-optin-drain
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-2d：恢复会话 opt-in 接入批量数据面

## 结论与范围

新增 `ASYNC_OPEN_RECOVERY`（`0x5f37…`）作为过渡开关：只有用该 tag 打开的
async 会话才把批交给 `recovery::execute_version_2`；普通 `ASYNC_OPEN` 继续走
原 `bulk_exec` 路径。

- 会话身份：`ClientRequestId = (channel.cookie, ordinal + 1)`。
- 每批经请求表 Admit→Effect→执行→Result；重复批命中既有结果而不再次执行。
- 状态映射：`Executed`/`Duplicate` → 正常完成页；`Unknown` → `EAGAIN`；
  `StaleHandle` → `ESTALE`；协议/日志错误 → `EINVAL`；WAL 不可用 → `ENOSYS`。
- Result 落段失败由 `execute_version_2` 返回错误，页面填 `EINVAL`，不回复成功。

本片**没有客户端发送该 tag**：默认镜像与既有客户端行为不变。没有水位回复、
自动确认或段压实触发；WAL 容量约 9 条完整批记录。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/bulk.rs` | `ASYNC_OPEN_RECOVERY` tag |
| `prima-user/src/service.rs` | `AsyncChannel.recover`；OPEN/OPEN_RECOVERY 共用建立路径；`async_drain` 按会话选择 `execute_version_2` 或原路径；状态映射 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo check -p prima-user --bins` | PASS | 构建 |
| `cargo test --workspace` | PASS：1341 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`、stage1 boot slice；exit=0 | QEMU BIOS |

QEMU 全量套件证明普通会话路径与既有事件无回归；**未执行恢复会话**（无客户端发送
`ASYNC_OPEN_RECOVERY`）。

## 限制

1. **无发送方**：没有客户端使用 `ASYNC_OPEN_RECOVERY`；本片只证明默认路径无回归。
2. **无水位回复**：OPEN 回复不携带 WAL 水位；重连从 0 开始会与旧身份冲突。
3. **无确认**：恢复会话完成批后不发 `ASYNC_CONFIRM`，请求表不会回收。
4. **无压实触发**：段满后新批返回 `EINVAL`；80 KiB 仅约 9 条批。
5. **无重启**：管理器不重启 Store；`Unknown`/旧 epoch 路径未被机器触发。
6. **共享 async 状态**：恢复会话仍使用同一 `async_batch::Session`；无独立预算。
7. **过渡 tag**：不作为长期 ABI；默认客户端接入请求 id 时应移除或并入正式协议。

## 阶段/profile 影响

DG-5 首次把批量数据面接到请求表，但仅在显式 opt-in 下；默认行为、事件与镜像
不变。DG-5 不关闭、不勾选 7-G。

## 后继关系

- 原生/Linux 恢复客户端的开启与水位续发。
- 完成后的确认发送与压实触发。
- QEMU 重复批/答复丢失/重启注入。
