---
id: design-dg2-complete-revocation
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-03
---

# DG-2：完整撤销——撤销域、完成点与重启重新授权

## 范围

[DG-2](../plans/2026-12-01-design-gap-closure.md) 与
[G4/S7-D.1](../specs/2026-10-31-stage7-scope-decisions.md) 的撤销部分：冻结能力/别名、
Namespace、IPC 请求、Gate 请求、服务会话/OFD、bulk 批与 CPU 映射各自的**撤销完成点**，
规定已提交操作的结算边界与重启后的重新授权，并登记 DMA 与形式化缺口。

本契约**不新增用户可调 `cap_revoke`**（COSIR §4.7 第一版），只约束既有内部撤销
（能力子树、`cap_drop`、任务退出、Gate 授权丢失、会话退休）与
[STAB-3](2026-12-03-stab3-retired-container-token.md) 的容器口径。它不改变默认镜像事件、
不勾选 7-D、不替代 DG-4/DG-5 的持久化与恢复协议。

## 术语

- **撤销事件**：任何使授权失效或转移所有权的操作：能力子树撤销、`cap_drop`、任务
  销毁、Gate/GateRequest 授权丢失、会话按 cookie 退休、TLB 叶失效、消息接收。
- **完成点**：撤销事件“已生效”的判据；此后旧授权不可再产生新访问，且回收可进行。
- **已提交操作**：副作用已经离开撤销方可撤回范围的操作（消息已入队、Gate 服务者已
  编辑客户端根、bulk 批已认领并执行、文件写入已落 Store）。
- **重启**：同一对象身份以新 incarnation 重新发布：Task 为
  `(id, generation)`（`task_cookie`），会话为 `(slot, generation)`；旧 incarnation
  的 cookie/句柄在新身份下不匹配。

## 撤销域与完成点

行内的“现状”指本契约基线代码，不表示已通过 7-D 退出条件。

| 资源 | 撤销触发 | 撤销域 | 完成点 | 旧授权防复活 | 失败原子性 | 现状与证据 |
|---|---|---|---|---|---|---|
| 派生能力/别名 | `revoke_capability`、`cap_drop`、任务退出 | 子树内全部 `CapRecord` 与活动位置；消息/Namespace 条目保留退休句柄 | 活动位置与记录删除、槽位释放；退休身份转入不可变历史 | 槽位复用递增 generation；退休身份无活动位置 | 审计容量与 Gate loss 预检先于任何改动 | STAB-3；`revoke_capability` |
| Namespace 引用 | `ns_unbind`、`ns_unmount`、`ns_destroy`、撤销 | 条目按路径；撤销时条目保留退休身份 | `ns_unbind`/`ns_unmount` 清条目；`ns_destroy` 删条目与对象 | 条目指向退休身份时只清条目，不新建位置 | `ns_unbind` 预检审计与活动位置 | STAB-3；`ns_destroy` 对活动 cap 只删位置不收槽（偏差，见下） |
| IPC 排队消息 | 发送者撤销子树、接收者销毁、消息接收 | 排队消息本身不撤销；其中被撤销的 cap 变为退休身份 | 入队即已提交：接收者取得消息所有权；接收不重建已撤销授权 | 退休句柄随消息交付但不可授权；槽复用不匹配 | 发送前预检队列与审计；接收前预检审计与位置 | STAB-3 消息反例；`send_message_with_capabilities`、`receive_message` |
| Gate 请求 | Gate/GateRequest 授权丢失、客户端销毁、服务端销毁 | 受影响 Gate 的全部 Queued/Capacity/Delivered 请求 | 请求终止（`GateCancelled`/`GateTerminated`）、等待唤醒；客户端帧不恢复（销毁）或按配置值终结（服务者丢失） | 请求 token 按 `(slot, generation)`；Gate 授权不因别名残留而存活 | 审计预算（含原操作与孤儿化事件）在任何 token/等待/队列变更前预检 | `gate_cap_loss_plan`/`commit_gate_cap_loss`、`gate_on_task_destroy`、`gate_finish` |
| 服务会话/OFD | 客户端死亡、会话 generation 失配、服务侧 `CLOSE` | 会话槽与其控制页、OFD owner 位 | 下一次 Store 轮询观察到 `task_cookie` 不匹配即退休 channel 并 `close_owner`；最后 owner 关闭才减 `open_refs` | 会话注册/选取按 cookie 与 generation；复用 id 不匹配旧 cookie | `close_owner` 失败保留表项重试，不提前复用槽位 | `prima-user/src/service.rs` 死亡回收段；`sessions.rs` cookie 测试；机证限制见下 |
| bulk 批 | 客户端 `cancel`、会话退休 | 未认领批；已认领批不撤回 | 取消在认领前生效（`ECANCELED`）；认领后由 Store 完成，取消不可达 | 批序号单调；旧会话 generation 失配 `ESTALE` | 取消前校验序号与生成 | `prima-runtime/src/async_batch.rs`；P3 收口登记 |
| CPU/TLB 映射 | `memseg_unmap`/换叶/换根/自毁 | 目标 CPU 的旧翻译 | 清叶→目标集→确认→才回收帧/根；确认前不回收 | 新映射发布后旧翻译必须失效；代次在根/帧槽位 | 未确认有界超时按策略失败，不跳过确认 | DG-1/STAB-1；`tlb.rs`、`stop.rs` |
| 设备/DMA | —（未实现） | — | — | — | — | 依赖 DRV-1；本契约只登记未决 |
| 审计记录 | 不支持选择性撤销 | 无 | 追加即生效；满即全局 fail-stop | 追加序号单调 | 每次操作前 `can_append` 预留 | `MAX_AUDIT_EVENTS=16384`，全局预算 |

### 撤销完成点的统一规则

1. **完成点之后，旧授权只读失败**：撤销完成前已提交的操作按“已提交结算”处理；
   完成后旧句柄/旧 cookie 不得产生新访问、新派生或新位置。
2. **回收不得先于完成点**：TLB 确认前不归还帧/根；会话 cookie 失配前不复用槽位；
   OFD 最后 owner 关闭前不减引用。
3. **容器是退休身份的唯一引用**：消息/Namespace 中的退休句柄不占活动位置，只能被
   对应释放操作消费一次。
4. **无关域持续进展**：单域撤销不得阻塞其它域的任务、消息、会话或 Gate；域配额与
   隔离由 STAB-4 系列保证。
5. **失败保持原子**：撤销/释放的错误（`AuditFull`、位置不匹配、cookie 失配）必须在
   任何表项改动之前返回；不允许“先删条目后失败”。

## 已提交操作结算

| 操作 | 提交点 | 撤销后的结算 |
|---|---|---|
| IPC 消息 | 入队（接收者队列可见） | 不再撤回；接收者拿到退休身份（不可授权）或普通身份；发送方撤销不影响已入队消息 |
| Gate 请求 | 服务者 `gate_wait` 取得 Delivered | 授权丢失即终止请求；服务者已对客户端根做的部分修改**不回滚**，客户端由终止事件结算 |
| bulk 读写 | Store 认领并执行 | 已执行批完成并留下结果；取消只对未认领批；已执行副作用不因撤销消失 |
| 文件写入 | Store 执行 `write` | 已写数据不因客户端撤销回滚；后续访问需新会话重新授权 |
| 能力位置迁移 | `move_capability` 原子提交 | 撤销以提交后的位置为准；失败不改变源/目标位置 |

未实现的重启后结果查询与去重属于 [DG-5](../plans/2026-12-01-design-gap-closure.md)；
本契约只冻结“已提交副作用不因撤销而回滚”，不承诺可查询或可重放。

## 重启重新授权

- **身份不复活**：Task 每次创建分配新 `generation`，`task_cookie` 为
  `(generation<<32)|id`；会话/OFD 的注册与选取按 cookie 校验，id 复用不匹配旧值；
  Gate 以 `service_cookie` 校验固定服务者；Capability 槽位释放时 generation 递增，
  耗尽置 0 永久退役。
- **重新授权是显式动作**：重启后的新 incarnation 必须经管理器/Store 的 `OPEN`
  重新登记会话并取得新能力；旧 cookie、旧句柄、旧会话槽不会自动继承。
- **未决**：组件自动重启、会话恢复与请求重放尚未实现（DG-5/P6）。本契约仅规定：
  一旦发生重启，旧授权必须失效；不能用旧 cookie“恢复”授权。

## 注入矩阵

| 注入 | 层 | 观察 | 出口 |
|---|---|---|---|
| 撤销后消息接收 | host | 交付退休句柄、不可授权、槽复用不复活、无关消息继续 | `revoked_message_token_*` |
| 撤销后 Namespace 释放 | host | 条目清空、返回旧身份、不动复用句柄 | `revoked_namespace_token_*` |
| 撤销审计满 | host | `AuditFull`，子树记录/位置/事件不变 | DG-2-1 新增 |
| 撤销后任务退出 | host | 消息丢弃不重复 `CapabilityDropped`、不复活 | DG-2-1 新增 |
| Task id 复用 | host | generation 递增、旧 cookie 不匹配活动 Task | DG-2-1 新增 |
| Gate 授权丢失 | host | 全部请求终止、等待释放、审计失败保持原状 | `last_gate_authority_loss_*` |
| 会话 id/cookie 复用 | host（prima-user） | 旧 cookie 不能选取新会话 | `sessions.rs` 测试 |
| 死会话槽回收 | QEMU | 多轮死亡探针在临时移除退休扫描后仍通过，不能单独证明槽回收 | 未决（需 Store 侧计数/耗尽探针） |
| TLB 确认前不回收 | QEMU `-smp 2/4` | 确认后归还、缺确认有界超时 | DG-1/STAB-1 |
| DMA 撤销 | — | 未实现 | 未决（DRV-1） |

## 实现切片

| 切片 | 交付 | 关闭时提供 |
|---|---|---|
| DG-2-0 本契约 | 撤销域、完成点、结算与重启规则 | 设计输入 |
| DG-2-1 负例补强 | 审计满原子性、撤销×退出、Task id 复用 host 负例 | host 证据 |
| DG-2-2 映照登记 | Lean 撤销模型的覆盖边界与缺口 | `lean/README.md` |
| DG-2-3 报告 | 命令、结果、失败与限制 | 阶段输入 |

## 实现进度（2026-12-03）

- **DG-2-0**：本契约落地；撤销域表基于 STAB-3、DG-1、Gate 与会话既有实现审计。
- **DG-2-1**：新增 3 项 host 负例（审计满撤销原子性、撤销后任务退出、Task id 复用
  generation），见[报告](../reports/2026-12-03-dg2-complete-revocation.md)。
- **DG-2-2**：`lean/README.md` 登记 `Formal.Revoke` 只覆盖能力子树与 HeldBy 删除/
  容器保留；退休身份释放、Gate、会话、DMA 未建模。
- **DG-2-3**：范围化报告与阶段输入。

## 偏差与未决

1. **`ns_destroy` 活动 Capability 不收槽**：条目删除只删位置、不释放槽位（STAB-3
   非目标）。授权不复活，但槽位占用至任务销毁；属已登记细化偏差。
2. **死会话槽回收未取得敏感机证**：Store 在下一次轮询按 cookie 退休 channel；P3
   `death` 只证明存活会话继续，不直接观察槽回收。多轮死亡探针在临时移除退休扫描后
   仍通过，说明该探针不敏感；需要 Store 侧槽计数或耗尽型探针。
3. **认领后取消不可达**：单线程 Store 在一条 doorbell 内认领并完成；`cancel` 是
   预提交操作，不作为已提交批的回滚。
4. **已交付 IPC 不可撤回**：交付即将消息所有权转移给接收者；撤销只使其中句柄失效。
5. **无组件重启/恢复**：重启重新授权只有身份规则与 host 证据，端到端依赖 DG-5。
6. **DMA 未实现**：映射与在途传输的撤销完成点、停止设备并确认 DMA 静默均未定义
   （DG-7/DRV-1）。
7. **无并发负例**：内核撤销与提交在单一状态锁内串行；跨 CPU 用户可调撤销不开放，
   2/4 vCPU 的撤销并发不作为本片证据。
8. **模型覆盖有限**：Lean 撤销模型不覆盖容器释放、会话、Gate 请求与重启；见
   DG-2-2 登记。

## 非目标

- 不新增用户可调撤销原语，不改变 COSIR §4.7 第一版边界。
- 不撤回已提交副作用（消息交付、已写文件、已执行 Gate 编辑）。
- 不实现组件重启、恢复、请求去重或 DMA；分别留给 DG-5、DRV。
- 不勾选 7-D；不改变 P5 签署或阶段退出状态。
