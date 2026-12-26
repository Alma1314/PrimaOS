---
id: spec-stage7-client-identity-recovery
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-26
---

# 阶段 7 补充契约：默认客户端稳定请求身份、有界恢复与服务端独立授权

## 范围与上位

本文件补充 [DG-5 恢复协议](2026-12-04-dg5-recovery-protocol.md) 与
[7-E 动态链接契约](2026-12-22-stage7-7e-dynamic-linking-contract.md)，把默认客户端接入
既有冻结请求身份、结果查询与确认回收，并记录 7-A 服务端独立拒绝的准入规则。实现证据见
[报告](../reports/2026-12-26-stage7-client-identity-recovery-report.md)。本文件**不**扩张
阶段 7 范围、不放宽白名单/预算/守卫，不勾选 7-A/7-E/7-G，也不构成组织级独立复核。

## 默认客户端身份与副作用分类

1. **直接会话**：`ClientRequestId.client_cookie` 是发送方 Task 实例 cookie（含非零
   generation）；序号从 1 单调递增，跨 Store 重启按服务返回水位续发。
2. **代理会话**：`client_cookie` 是被代理应用 Task 实例 cookie（管理器经
   `SERVICE_SESSION_PROXY_ADD_TAG` 绑定并由 Store 校验 TaskSend 目标）。代理服务 Task
   cookie、槽位号、session generation 不进入身份；槽位被新应用复用产生新 cookie，旧
   结果不命中；Store 重启后同一应用 cookie 稳定。零值、无 generation 或代理自身 cookie
   一律拒绝。
3. **副作用分类**：bulk v2 批仅当全部操作为 `READ`/`READ_AT`/`STAT`/`STAT_PATH`/
   `GETDENTS` 时归类为 `ReadOnly`；任何 `OPEN`、`WRITE`、`CLOSE`、`LSEEK` 等按 `Write`
   处理；另有显式 `Sync` 与 `External` 类用于拒绝自动重放。
4. **证据出口**：只有服务端记录并返回 `Complete` 结果页才可返回成功。对账结论
   （`Applied`/`NotApplied`/`Unknown`）不是协议结果，不能伪造完成页或把 `Unknown`
   变成成功；`Unknown` 下仅 `ReadOnly` 允许以同一 id 串行重试一次。写、刷盘与外部网络
   副作用在 `Unknown` 下返回明确错误（`EIO`），保留记录交上层裁决。
5. **有界规则**：`InProgress` 最多轮询 `MAX_QUERY_POLLS = 8` 次，期间不得并发重放；
   耗尽后允许同一身份串行重发一次由 Store 去重执行，再失败即 `Unknown`。查询本身失败
   不得转化为重放。`NotFound` 仅在序号未低于客户端确认水位时按“受理前”重试；已越过确认
   水位的 `NotFound` 按协议错误放弃。续发水位不得回退，快进跨度上限
   `MAX_RECOVERY_SKIP = 1024`，超出返回明确错误而不是无限等待或复用旧序号。
6. **确认回收**：默认客户端在读取完成页后发送 `ASYNC_CONFIRM` 水位（下一序号）；确认
   失败不否定已收到的完成结果，服务重启后的水位仍覆盖未回收表项。

## Store 独立准入与服务端检查

1. Store 不信任客户端 payload 选择策略：直接会话的 `session_policy` 由管理器在注册消息
   中固定，未知策略在注册时拒绝；直接 v1 bulk 与 v2 async 路径均使用该策略视图，视图
   构造失败时不回退服务根。
2. `SERVICE_SESSION_PROXY_ADD_TAG` 由 Store 独立复核：代理 Task 有活认证会话、请求
   策略等于该会话管理器固定策略且为显式非 legacy 视图、应用 Task cookie 带 generation
   且与所示 TaskSend 目标一致、应用不是代理自身。任一不符返回 `EACCES`。
3. 仅管理器可向 Store/Log 移交持久段；仅 Namespace 服务且仅管理器可接收 `NsResolve`
   副本。非管理器或非 NS 服务收到的能力一律丢弃，不保留授权。非 Store 服务忽略
   非管理器消息时同样释放随消息到达的能力。
4. 恢复会话的 `QUERY`/`CONFIRM` 仍要求活动、非 reset 的 opt-in 恢复会话，并核对会话
   绑定时的同一身份实例；会话退休清除身份，槽位复用不能命中旧身份。

## 动态装载恢复边界

Linux 装载或镜像切换后，旧映像 fd 关闭与会话重开若因 Store 死亡返回 `EIO`/`EAGAIN`，
允许**一次**有界请求恢复重试；白名单校验、ELF 形状校验与权限错误在重试前完成且永不
重试，不扩大 `/dyn/dhello` 白名单，不重复副作用。

## 已知限制（不构成 7-G/7-E/7-A 关闭）

- C 默认客户端（`libos/linux/c/prima_bulk.h`）仍以普通 `ASYNC_OPEN` 打开，未发送恢复
  会话/确认/查询；本补充契约的默认客户端接入范围是 Rust Linux 代理客户端。
- 恢复快进与水位仍受 32 位线上序号与 `MAX_RECOVERY_SKIP` 限制；管理器死亡会带走受管
  Linux 代理服务，不在本客户端恢复范围内；单客户端同步批假设，不含多批并发恢复。
- 驱动任务死亡后的动态应用续执行、服务端注入与多核另一域进展的 QEMU 证据由后续专项
  镜像补齐；本契约不据此勾选任何阶段退出条件。
