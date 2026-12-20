---
id: spec-7d-selective-revocation-completion
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-20
---

# 7-D：选择性撤销全部维度的完成点、结算与重启规则（补充冻结）

本文件在 [DG-2 完整撤销](2026-12-03-dg2-complete-revocation.md)、
[STAB-3 容器退休身份](2026-12-03-stab3-retired-container-token.md) 与
[DG-5 恢复协议](2026-12-04-dg5-recovery-protocol.md) 的基础上，把阶段 7
子轨 7-D 的必交付范围（派生授权、会话、映射、DMA、未决请求）收束为一张
可核对表，并登记本次补齐的会话槽回收机证、生命周期形式模型及仍保留的
边界。**它不勾选 7-D，也不替代组织级独立复核**；范围化实现与验证结果见
[报告](../reports/2026-12-20-7d-revocation-completion.md)。

## 1. 范围与不变量

- 规范第一版**不新增用户可调 `cap_revoke`**（COSIR §4.7）；本轨约束既有内部撤销：
  能力子树撤销、`cap_drop`、Task 销毁、Gate 授权丢失、会话退休、TLB 叶失效、
  消息接收与服务/设备授权回收。
- 统一不变量：
  1. **完成点之后只读失败**：旧句柄、旧 cookie、旧会话路由不得再产生访问、派生或位置。
  2. **回收不得先于完成点**：TLB 确认前不还帧/根；会话 cookie 失配前不复用槽位；
     OFD 最后 owner 关闭前不减引用；DMA 复位确认前不注销/释放设备缓冲。
  3. **容器是退休身份的唯一引用**：消息/Namespace 中的旧句柄不占活动位置，
     只能被对应释放操作消费一次，槽位复用不复活授权。
  4. **无关域持续进展**：单域撤销不得阻塞其它域的任务、消息、会话或 Gate；
     资源隔离由 STAB-4/DG-3 配额保证。
  5. **失败保持原子**：审计容量（`AuditFull`）、位置/持有者失配、generation 失配
     都在任何表项改动前返回。
  6. **已提交副作用不回滚**：消息入队、Gate 服务者已编辑状态、已认领并执行的
     恢复批、已写文件不因事后撤销撤回。

## 2. 撤销域与完成点

| 撤销域 | 触发 | 撤销范围 | 完成点 | 旧授权防复活 | 实现/证据 |
|---|---|---|---|---|---|
| 派生能力/别名 | `revoke_capability`、`cap_drop`、Task 销毁 | 子树内活动 `CapRecord` 与位置；消息/Namespace 条目保留退休句柄 | 活动位置与记录删除、槽位释放、generation 递增、历史不可变记录写入 | 槽位复用按新 generation；退休句柄无活动位置且授权返回 `StaleHandle` | `kernel/src/bootstrap.rs`；STAB-3 host 负例；`Formal.Revoke`/`Formal.Incarnation` |
| Namespace 引用 | `ns_unbind`、`ns_unmount`、`ns_destroy` | 按路径条目；已撤销条目保留退休身份 | 条目清除并返回/清理旧身份；`ns_destroy` 删除对象与全部条目 | 退休条目解析/绑定/派生在目标/位置检查处拒绝 | STAB-3 host 负例；已登记偏差：`ns_destroy` 对活动 cap 只删位置、不收槽 |
| IPC 排队/已交付消息 | 发送者撤销子树、接收者销毁、`receive_message` | 消息不撤回；其中被撤销 cap 变为退休身份 | 入队即已提交；接收以消息容器交付但不重建位置；接收者销毁只清消息 | 槽位复用后旧句柄不匹配；不重复 `CapabilityDropped` | `revoke_audit_full_*`、`revoked_message_token_*`、`task_exit_after_revocation_*` host 反例 |
| Gate 请求与授权 | Gate/Request cap 丢失、客户/服务 Task 销毁、撤销、移动、绑定、消息带走 | 受影响 Gate 的全部 `Queued`/`Capacity`/`Delivered` 请求与等待者 | 请求终止（`GateTerminated`/取消）、等待唤醒；客户端按配置或 orphan 值恢复；不追溯回滚已编辑的客户端状态 | Gate/Request token 以 `(slot, generation)` 判定；别名残留不能维持服务授权 | `kernel/src/gate.rs`；`last_gate_authority_loss_covers_drop_move_revoke_namespace_and_ipc` 等 host 负例 |
| 服务会话/OFD | 客户端死亡、会话 generation 失配、`CLOSE`、Store 重启 | 会话表 client/owner、异步通道段与映射、OFD owner 引用 | Store 轮询观察到 `task_cookie` 不匹配即清 client、`cap_drop` reply、`retire` 通道段与映射、`close_owner` 关闭 OFD 并释放 owner 槽；仅最后 owner 关闭才减引用 | 注册按完整 cookie 与槽位检查；新 Task 复用旧 id 必得新 generation；旧 cookie 不能选择新会话 | `prima-user/src/sessions.rs`、`prima-user/src/service.rs`；host `same_task_id_new_generation_requires_dead_client_retirement`；QEMU `test-revoke` 的十轮死会话回收；`test-restart` 旧 fd/OPEN 失效 |
| v2 bulk 批/恢复请求 | 客户端取消、会话退休、Store 重启 | 未认领批可取消；已认领批不撤回；请求代次失配 | 取消在认领前生效；认领后由 Store 完成并写 WAL/结果；重启按持久协议查询/重试或 `ESTALE` | 批序号单调；generation fence 与 `(cookie, sequence)` 失配拒绝 | `test-async` 取消/恢复控制；`test-restart`；`test-crash-points` 五窗口；DG-5 报告 |
| CPU/TLB 映射 | `memseg_unmap`、换叶/换根、Task 销毁、页表回收 | 目标 CPU 旧翻译；目标页表树 | 清叶 → 目标集 → 等待确认 → 才回收帧/根；未确认有界失败不跳过确认 | 新映射发布后旧翻译必须失效；根/帧槽按 generation 判定 | `kernel/src/tlb.rs`、`stop.rs`；`test-shootdown` 2/4 vCPU（`retire_safe`/`replace_order` 等） |
| 设备/DMA（当前实现） | 服务任务销毁、设备关闭、块请求失败/完成 | 仅块服务自持的 virtio-blk 固定 DMA 队列与缓冲；**用户 Task 不持有 DMA 映射** | 在途块请求在设备完成/错误后按配额结算；`Device::drop` 先写设备 reset 并确认状态 0，未确认时保留 DMA 缓冲与映射不释放；确认后才注销/销毁 | 用户页从不被设备 DMA 写入；请求数据经服务缓冲拷贝；设备 reset 前不释放服务帧 | `prima-runtime/src/device/block.rs`；`prima-user/src/disk_service.rs`；`test-storage` 24 条真实 virtio-blk；**限制**：无 IOMMU/每域 DMA 授权映射（7-F/DRV-1） |
| 重启重新授权 | 管理器/Store/监督者重启、Task id 回收 | 旧 Task cookie、旧会话槽、旧 OFD fd、旧 OPEN 序号 | 新实例必须经管理器/Store 显式注册（新 Task cookie 或新会话）；旧 cookie 不匹配任何新项 | Task generation 递增；会话注册拒绝旧 id 上新 cookie；旧 fd/OPEN 返回 `ESTALE`/失败 | `test-restart`（14 用例两轮）、`test-crash-points`（6 用例两轮）、`test-async` recovery 用例；`Formal.Incarnation` |
| 审计日志 | 不支持选择性撤销 | 无 | 追加即生效；容量满全局 `AuditFull` | 追加序号单调 | 既有 DG-3/DG-2 host 证据 |

## 3. 已提交操作结算

| 操作 | 提交点 | 撤销后的结算 |
|---|---|---|
| IPC 消息 | 入队即可见 | 不撤回；接收者获得普通或退休身份；发送方撤销不追溯 |
| Gate 请求 | 服务者 `gate_wait` 取得 `Delivered` | 授权丢失即终止请求并唤醒；已对客户端根做的修改不回滚 |
| bulk/文件写入 | Store 认领并执行（含 WAL 记录） | 已执行批/已写文件保留；取消只对未认领批；旧 generation 重放返回 `ESTALE` |
| 查询/结果 | WAL 记录结果或 `Unknown` | 按 DG-5 查询出口结算；`Unknown` 不重放；`Complete` 旧 OPEN 返回 `ESTALE` |
| 能力位置迁移 | `move_capability` 原子提交 | 以提交后位置为准；失败不改源/目标位置 |

## 4. 并发与生命周期

- 内核撤销与提交在单一状态锁内串行；当前不开放跨 CPU 用户可调撤销原语，
  2/4 vCPU 证据覆盖 TLB 映射失效的消费者确认（`test-shootdown`），**不构成**
  多 CPU 同时撤销/提交的压力证明。
- 会话槽与能力槽复用必须递增 generation/检查完整 cookie；`Sessions::register`
  在旧 client 条目未清出时拒绝同一 Task id 的新 cookie（host 负例与 QEMU 探针敏感实验）。
- Store 死亡扫描每轮消息处理前执行：client、直接/代理异步通道与 owner 清理在
  任何新会话操作前完成；`test-revoke` 用十轮（超过每 Process 8 条会话预算）证明
  回收可让后续轮次继续注册，且主会话与无关域未被回收。
- 设备关闭以 reset 确认为 DMA 完成点；块服务是单线程同步请求/结算，不把设备
  缓冲地址暴露给用户 Task。

## 5. 形式模型

- [Formal.Incarnation](../../../lean/Formal/Incarnation.lean)：能力槽 `alloc`/`freeSlot`
  的 generation 递增、退休容器句柄不授权、旧句柄在槽位复用后仍拒绝、同 Task id
  新 generation 拒绝旧 cookie、会话 client 选择要求完整 cookie、旧 client 未清出前
  拒绝新 cookie、死亡清除后新 cookie 可注册且旧 cookie 不可选取；共 12 条定理。
- [Formal.Revoke](../../../lean/Formal/Revoke.lean) 继续覆盖能力子树失效、`HeldBy`
  删除、非 `HeldBy` 保留、原子/幂等与有限撤销序列；本次不改其语义。
- 映照边界：`Formal.Incarnation` 是槽/代次/会话选择参考模型，不含子树遍历、审计容量、
  owner 槽配额、Gate 请求、TLB/DMA 硬件确认或 Rust 逐步细化；`Checks/Incarnation.lean`
  公理审计无 `sorryAx`/`native`，部分定理由 `propext`/`Classical.choice`/`Quot.sound`
  组合支撑。模型不等于 7-D 或阶段签署证据。

## 6. 仍需保留的限制

- 7-D 的组织级独立复核未完成；7-D 保持 `[ ]`。
- 无 IOMMU/每域 DMA 映射授权原语；DMA 仅在当前“服务自持固定设备队列”的架构内
  定义完成点（7-F/DRV-1 后继）。
- `ns_destroy` 对活动 Capability 只删位置、不回收槽位的既有细化偏差保留。
- 未做进程级 owner 槽耗尽与跨 CPU 同时撤销的 QEMU 压力；会话 QEMU 证据覆盖
  client/direct channel 槽回收与 10 轮复用，owner 槽复用另由 host 测试覆盖。
- 未实现用户可调撤销原语；不撤回已提交副作用；不替代 DG-5 之外的恢复协议。
