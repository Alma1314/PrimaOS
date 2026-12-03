---
id: design-stab3-retired-container-token
kind: specification
authority: scoped-implementation-contract
status: implementation-contract
lifecycle: current
updated: 2026-12-03
---

# 容器内退休 Capability 身份的统一映照

## 范围

本契约冻结 `ISSUE-REVOKE-CONTAINER-001` 的实现口径：派生子树被撤销后，
消息与 Namespace 容器中残留的句柄如何表示、如何释放，以及槽位复用不能
复活旧授权。只覆盖本机单节点权限模型；不新增用户可调 `cap_revoke`，也不
改变 `ns_bind`/`ns_mount`/消息发送的前置条件。

## 术语

- **活动位置**：`CapabilityPositionTable` 中存在的条目，取值为
  `HeldByTask`/`HeldByKernel`/`InMessage`/`InNamespace`。位置表按槽直索引，
  只表示活动 Capability。
- **退休身份**：已被撤销或释放、槽位不再是 `Live`，但不可变
  `CapabilityHistory` 仍记录其 `(slot, generation)` 与目标对象。
- **容器**：`IpcMessage.capabilities` 与 `NsEntry.cap`。容器可以继续保存
  退休身份的句柄。

## 契约

1. **撤销范围**：`revoke_capability` 删除子树内每个句柄的活动位置、活动
   `CapRecord` 并释放槽位。消息/Namespace 结构中的句柄**不删除**；原句柄
   即容器持有的退休身份。
2. **识别**：退休身份当且仅当槽位状态不是 `Live`，且不可变历史中存在同一
   `(slot, generation)` 的 `CapRecord`。伪造句柄没有历史记录；槽位复用后的
   新句柄 generation 不同，二者不会混淆。
3. **位置表**：退休身份没有活动位置。`ns_bind`/`derive`/`drop`/`move` 的
   位置与持有者检查因此自然拒绝它。容器条目本身是退休身份的唯一容器引用。
4. **释放**：
   - `ns_unbind`：校验活动位置后才清条目；退休身份直接清条目并返回原句柄。
   - `ns_unmount` / `ns_destroy` / 任务销毁丢弃消息：退休身份不删除位置、
     不追加新的 `CapabilityDropped`/`CapabilityMoved`，仍追加对应的
     `NsUnbound`/`NsUnmounted`/`MessageDropped`。
   - `receive_message`：退休身份随消息交付，不移动到接收者，也不追加
     `CapabilityMoved`。
5. **槽位复用**：撤销后槽位可立即复用；新句柄 generation 递增。任何容器
   条目都不能让旧句柄授权、派生或影响新句柄的位置。
6. **失败原子性**：`ns_unbind` 与 `receive_message` 在改动条目前完成审计
   容量与活动位置的预检；失败返回 `AuditFull`/`NotFound`/
   `InvalidCapability`，条目、位置表与消息队列保持不变。
7. **容量**：退休身份不占用槽位；其可识别性受不可变历史容量
   `MAX_CAPABILITY_HISTORY` 约束，该容量在创建 Capability 时预检。

## 不变式

- 活动位置表中的每个句柄都能在活动 `CapRecord` 表中找到；退休身份不在位置表中。
- 任一 `(slot, generation)` 至多对应一条不可变历史记录；generation 单调递增，不回绕。
- 容器中的退休身份只能被对应释放操作消费一次；重复释放找不到条目，不修改状态。
- 撤销/释放不使无关 Task、Namespace 或消息队列失去进展。

## 非目标

- 不改变 `ns_destroy` 对**活动** Capability 只删位置、不收槽的既有细化偏差。
- 不引入跨节点容器引用或全局撤销广播。
- 不以本契约签署 7-D 或阶段退出条件。
