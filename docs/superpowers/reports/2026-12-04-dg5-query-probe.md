---
id: report-dg5-query-probe
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-3e：QUERY 线协议与机器探针

## 结论与范围

冻结恢复会话上的客户端查询：

- tag `ASYNC_QUERY`（`0x5f38…`），payload `slot<<32 | generation_low8<<40 |
  sequence_low32`；代理会话加 `ASYNC_PROXY_OFFSET`。
- 服务校验活动会话、cookie、slot 与 generation 低 8 位；**要求会话无未完成批**，
  否则返回 `QUERY_IN_PROGRESS` 且不写页。
- 结果状态（低 8 位，不是 errno）：`COMPLETE=0`、`IN_PROGRESS=1`、
  `UNKNOWN=2`、`NOT_FOUND=3`。
- `Complete` 时把记录的完成页写到会话数据页 0，客户端从该页读取逐操作状态；
  `WAL 不可用` → `ENOSYS`，页长不符/日志错误 → `EINVAL`。

V5 `recovery` 用例在重连重发之后发送 `QUERY(seq=1)`，断言 `COMPLETE` 且记录页
status=0；随后查询从未受理的 `seq=2`，断言 `NOT_FOUND`。`test-async` 两轮
`cases=11` 通过；完整 BIOS 套件 36/72 无回归。

**不覆盖**：服务进程重启后无会话的查询、多批/保留窗口、结果页负载上限与非空闲
查询。DG-5 不关闭、不勾选 7-G。

## 实现

| 路径 | 内容 |
|---|---|
| `prima-runtime/src/bulk.rs` | `ASYNC_QUERY`、`AsyncQuery`、编解码、结果状态；host 往返测试 |
| `prima-user/src/service.rs` | QUERY 分支：会话/代次校验、空闲检查、`RequestLog::query`、完成页写入数据页 0 |
| `libos/linux/c/prima_abi.h`、`prima_async_probe.h` | QUERY 常量与探针调用 |

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo xtask test-async` | PASS：`P3ASYNC cases=11 runs=2`（recovery 含 QUERY 的 COMPLETE 与 NOT_FOUND） | QEMU BIOS（V5） |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`；exit=0 | QEMU BIOS |
| `cargo test --workspace` | PASS：1343 passed / 0 failed / 1 ignored | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |

## 限制

1. **依赖活动会话**：QUERY 走 async 会话；服务重启后客户端须先 OPEN 再查询。
2. **要求空闲**：有未完成批时只返回 `IN_PROGRESS`，不复用可能仍在途的数据页。
3. **数据页 0**：完成页覆盖数据页 0；客户端不得在查询期间使用该页。
4. **负载上限**：结果页固定 4096 B；更大的结果需分段或新协议。
5. **无重启证据**：探针是会话重连，不是 Store 进程重启。
6. **状态码是过渡语义**：`0..3` 不是 POSIX errno；客户端决策层另行映射。
7. **未覆盖 IN_PROGRESS/UNKNOWN**：机器只验证 `COMPLETE` 与 `NOT_FOUND`；其余由
   host 状态机覆盖。

## 阶段/profile 影响

DG-5 的查询出口从契约/客户端决策推进到可执行线协议与机器探针；默认镜像不变，
DG-5 不关闭、不勾选 7-G。

## 后继关系

- 服务重启后无会话的 QUERY（需稳定名字解析与授权）。
- 水位回复与确认发送、压实触发。
- 多批查询与保留窗口。
