---
id: design-dg5-supervisor-restart
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-18
---

# DG-5-4b/4c：外部监督、管理器重启与持久段再移交

## 范围

[DG-5 恢复契约](2026-12-04-dg5-recovery-protocol.md) 已选定**最小外部监督任务**
（方案 A）与重启预算；本文件冻结其启动、能力、持久段所有权、管理器/服务重启顺序、
旧受管组件的终止方式与客户端重连。不实现监督任务或内核启动接线，不改变现有默认
镜像，不勾选 7-G。

## 为什么仍是方案 A

| 方案 | 结论 | 原因 |
|---|---|---|
| A 管理器之外的监督任务 | **已选定** | 能覆盖管理器自身崩溃；内核不承载用户策略 |
| B 管理器自监督 | 不选 | 只能覆盖其创建的服务，不能覆盖自身；当前管理器无重启路径 |
| C 不自动恢复监督者 | 不选 | 7-G 只能覆盖管理器存活期，不满足“组件透明恢复” |

## 启动与能力

- 监督者由**内核启动接线**创建（等价于现有 init 创建管理器），使用固定镜像；不由
  管理器创建，否则管理器崩溃后无人重启它。
- 监督者只持：
  - 创建/销毁管理器 Task 的能力；
  - 管理器代码/栈段的最小映射/移交权限；
  - 接收管理器死亡通知或周期唤醒的权限；
  - 固定的重启预算参数（次数/退避/期限）。
- 监督者**不持** Namespace、Store、客户端会话、文件服务或设备授权；不做请求级
  恢复决策。
- 内核只提供通用 Task/等待/通知机制；不识别“服务名”或重启策略。

## 持久段所有权

当前 Store 段由管理器创建并直接移交，管理器不保留副本；管理器重启后段丢失。
冻结新所有权：

1. 监督者在启动管理器之前创建 Store 的持久段（数据 + WAL，当前 26 页布局），
   保留原始 Capability。
2. 监督者把**派生映射副本**交给管理器；管理器再把派生副本移交给 Store。
3. Store 重启时由监督者重新派生并移交同一段；段内容不随管理器/服务死亡而丢失。
4. 监督者只派生地图权限，不读写内容；段释放只在监督者放弃重启后发生。
5. 其他服务段仍可由管理器创建；只有需要跨重启恢复的 Store 段归监督者。

## 受管组件的终止

管理器重启前必须终止它创建的其余受管组件，避免双管理器/双服务发布绑定。当前
服务是独立 Task，Task 死亡不会自动终止其创建的服务；作者于 2026-12-04 选定
**G1 组所有权**，细节见[受管服务组契约](2026-12-04-dg5-service-group.md)：

| 选项 | 结论 | 内容/代价 |
|---|---|---|
| **G1 组所有权** | **已选定** | 管理器把服务 Task 放入不可变成员的受管组；监督者销毁组即终止全部。需要组语义/组销毁能力 |
| G2 逐个枚举 | 未选 | 监督者逐个销毁；内核改动小，但持更广销毁权、列表与竞态复杂 |

在 G1 组表与销毁能力落地前，管理器重启**不得**自动重发绑定；只能显式降级并登记。

## 重启顺序

1. 监督者观察到管理器死亡（通知或周期检查）。
2. 按 `RestartPolicy` 决定重启/放弃；放弃即进入显式降级。
3. 终止旧管理器创建的受管组件（组销毁或逐个销毁），确认无残留发布绑定。
4. 创建新管理器 Task，发布新管理器 epoch，移交持久段派生副本与代码/栈能力。
5. 新管理器重建服务 Task、重新注册 Namespace 名字并发布新服务 epoch。
6. 客户端重新解析稳定名字、取得新授权，使用**同一** `ClientRequestId` 查询/续发。
7. 旧管理器/旧服务句柄、旧会话与旧 epoch 一律失效。

预算耗尽或任一步失败：停止自动重启，返回确定错误；不得无限等待或半发布绑定。

## 客户端重连

- 客户端保留未确认请求页与 `ClientRequestId`；重连后先 `ASYNC_OPEN_RECOVERY`
  （或新协议），再按服务返回的水位从 `next_seq` 续发。
- 已确认的序号不得重发；服务以 `Retired`/`NotFound` 显式拒绝旧身份。
- 恢复会话的 `QUERY` 在服务重启后需要新的活动会话；若服务无法提供，返回确定
  错误而不是旧结果。
- 旧 fd/句柄不复活；客户端重新打开文件后再续业务。

## 注入与验收

| 注入 | 层 | 观察 | 切片 |
|---|---|---|---|
| 管理器崩溃 | QEMU | 监督者按预算重启；受管组件全终止；无双重绑定 | DG-5-4c |
| 重启中再次崩溃 | QEMU | 预算耗尽后有界失败；不半发布 | DG-5-4c |
| 监督者崩溃 | QEMU | 已运行组件继续、不再重启；显式登记 | DG-5-4d |
| Store 重启 | QEMU | 同一段重开、请求表重建、旧 epoch 结果按 `StaleHandle`/查询规则 | DG-5-4e |
| 客户端重连 | QEMU | 水位续发、去重、旧句柄不复活 | DG-5-4e |
| 段移交权限 | host/QEMU | 监督者只给映射权；服务不能读别人的段 | DG-5-4b |

## 实现切片

| 切片 | 交付 | 依赖 |
|---|---|---|
| DG-5-4b 本契约 | 启动/能力/段所有权/终止选项/重启顺序 | DG-5-1 |
| DG-5-4b-1 监督者镜像与启动接线 | 内核启动固定监督任务，只持管理器创建/死亡预算；`service-supervisor` feature 已交付 init 建监督者→监督者建管理器的真实启动接线与 QEMU 启动见证，死亡预算/管理器重启仍未接 | 本契约、内核启动 |
| DG-5-4b-2 段所有权迁移 | 监督者创建/持有 Store 26 页控制段与 3×128 页卷块根，只派生 `{Derive,SegMapR,SegMapW}` 副本移交管理器；Store 重启时管理器请求监督者从同一根再派生（`supervisor-store` QEMU 片 `test-supervisor-store` 覆盖初始移交、重启再派生与 `recovery_restart` 持久性；`supervisor-store-restart` QEMU 片 `test-supervisor-store-restart` 覆盖跨管理器死亡保留根并向新 epoch 再派生与 `STORE_READY` 签认；新管理器尚未重建服务） | 4b-1 |
| DG-5-4b-3 受管组终止（G1） | 管理器组与组销毁；重启前清空（G1-b/c/d 组表、syscall 与管理器接入已交付，G1-d 以 feature 交付；G1-e 监督者销毁副本移交与销毁已在 `supervisor-restart` QEMU 片验证） | 内核组/配额 |
| DG-5-4c 管理器重启注入 | 崩溃/重复崩溃/预算耗尽（`supervisor-restart` QEMU 片以测试注入覆盖单次重启与新 epoch、重复崩溃预算耗尽有界停止；`supervisor-store-restart` 片组合段根保留/再派生与就绪签认；`manager-recovery` 片组合 init 再 setup、新 epoch 重建 log/ns/store+tty、根 Namespace `fs` 重绑与幸存客户端同 cookie 查询/ESTALE/去重/文件读回，`restarts=0xC0`；默认客户端与驱动/LibOS 范围未接） | 4b-1..3 |
| DG-5-4d 监督者崩溃 | 显式降级（`service-supervisor` QEMU 片 `test-supervisor-crash`：矩阵中途按 C probe 请求注入监督者自毁，管理器确认 cookie 失效后剩余用例继续通过；监督者临终移交 init 回发凭据，管理器直发带 `0xDE6D` 标记的 FINISH，`TASKCAP tasks=12` 无替代监督者） | 4b-1 |
| DG-5-4e Store 重启与客户端重连 | 段重开、请求表重建、水位续发；`store-restart` feature 的 Store 任务替换 QEMU 片已交付（管理器持段，监督者所有权/4b-2 仍未做） | 4b-2、DG-5-2d |

## 偏差与未决

1. `service-supervisor` feature 已交付真实监督任务启动接线：`init` 先建
   `prima-supervisor`（服务映像 kind 0x108），监督者解析管理器入口、自建栈并
   `task_create` 管理器，转发 HELLO/wake/seg/finish；QEMU `test-supervisor`
   通过 V5 异步矩阵并核验管理器/监督者 id 与存活任务数。监督者已以
   `SYS_RECV_NONBLOCK=101` 轮询管理器 Task cookie 检测真实死亡，并在 QEMU
   `test-supervisor-death` 中合成带 `0xDEAD` 标记的 FINISH 帧写入 init Y+760。
   在 `supervisor-restart`（`service-supervisor`+`service-group`）feature 下管理器
   把仅含 `GroupDestroy` 的组销毁副本移交监督者，监督者以真实 `SupervisorLoop`
   驱动 `ManagerSupervisor`：管理器 cookie 死亡后 `group_destroy` 终止旧组全部成员、
   按预算退避并以 `SYS_TASK_CREATE_RECLAIM` 创建新 epoch 管理器；QEMU
   `test-supervisor-restart` 见证单次崩溃（epoch 2、旧组 8 成员全终止、无双重绑定）
   与重启前重复崩溃的预算耗尽有界停止（5 次重启后 `RestartsExhausted`）。
   **限制**：`init` 的一次性 setup 握手使重启后的新管理器尚未重建服务/发布名字，
   `manager_ready` 仅以转发的 WAKE 近似；结构性根仍只为 `task_create` 父项保留
   `Derive|NsResolve` 两条 Namespace 权限。`store-restart` feature 下管理器已保留
   Store 控制段与 3×128 页卷块根并支持同段重建（QEMU `recovery_restart`）。
   在 `supervisor-store`（`service-supervisor`+`store-restart`）feature 下所有权
   已迁移到监督者：监督者在启动管理器前创建 26 页控制段与三个 128 页卷块根，
   只派生 `{Derive,SegMapR,SegMapW}`（无 `SegDestroy`）副本移交管理器并转发给
   Store；Store 任务替换时管理器经 `SERVICEMGR_STORE_RESEG_TAG` 请求监督者从同一根
   再派生，QEMU `test-supervisor-store` 以 `recovery_restart` 持久性（文件 `persist`
   读回、确认水位/完成页/旧句柄规则）与 `supervisor_store` 所有权签认两轮通过。
   **限制**：`supervisor-store-restart`（`service-supervisor`+`service-group`+
   `store-restart`）组合片 `test-supervisor-store-restart` 已验证监督者跨管理器
   死亡保留段根、向新 epoch 管理器再派生四个副本并以 FINISH `restarts` 高位
   `0x80` 签认收齐；该组合片本身尚未重建服务/名字发布。`manager-recovery`
   （`supervisor-store-restart`+`prima-user/manager-recovery`）后继片让监督者按
   epoch 转发 HELLO、`init` 收尾循环再移交根 Namespace 副本、恢复模式管理器
   （`TaskSpec.name=epoch`）重建 log/ns/store 与 tty 并在 Store 探针就绪后撤销
   旧 `fs`/`svc`、重绑 `fs` 才发送 `STORE_READY`；受管组外幸存 C 探针重新解析
   `fs` 得新授权，同 Task cookie 查询旧 seq9 `COMPLETE`、重放旧 OPEN 得 `ESTALE`、
   旧 fd 失败、新独占 OPEN 跨重连去重、旧文件读回并确认水位；监督者 FINISH
   `restarts` 字节 `0xC0`（0x80 Store 就绪 + 0x40 客户端恢复完成，低 6 位因
   管理器就绪预算清零为 0），`test-manager-recovery` 两轮 15 case 通过。
   **限制**：重建仅基础服务+tty（alpha/beta/driver 未重建）；客户端为 feature-only
   探针，默认客户端未接入；授权依据限于根 Namespace 新 `fs` 绑定与存活发送者；
   多客户端/并发崩溃与断电未实现。`test-supervisor-release`
   （`supervisor-store-restart`）进一步验证监督者在 `Stopped`（预算耗尽等）显式销毁
   四段根（停止标记 manager 字段高位 `0x80`），并以失败注入覆盖重启实例段移交
   失败后的有界停止与清理；再派生/Store 重启失败注入仍未实现。
2. G1 已选定（2026-12-04）；组表、内核 create/join/destroy syscall 与管理器接入已由
   G1-c/G1-d 交付（[内核报告](../reports/2026-12-04-dg5-group-kernel.md)、
   [管理器报告](../reports/2026-12-04-dg5-group-manager.md)），G1-e 的 Destroy 副本
   移交与监督者销毁在 `supervisor-restart` QEMU 片交付
   （[重启注入报告](../reports/2026-12-18-dg5-supervisor-restart-qemu.md)）；管理器
   接入仍只在 `service-group` feature 下启用，默认镜像保持原事件；重启后的服务重建
   与绑定发布尚未接，不得把本片计作完整自动重启+绑定发布。
3. 死亡通知机制（upcall 或周期唤醒）未冻结；监督者仍以 `SYS_RECV_NONBLOCK` 轮询
   cookie + 物理 tick 期限；预算参数沿用 5 次/10 ms 起/10 s。重启注入的 C 探针模式、
   crash tag 为 feature-only 测试控制面。
4. 监督者崩溃不自动恢复；`service-supervisor` QEMU 片 `test-supervisor-crash`
   已提供显式降级证据：矩阵中途按 C probe 请求（仅当前 C probe cookie 有效）
   由管理器转发崩溃 tag（仅当前管理器 cookie 有效），监督者把 `init` 回发凭据
   移交管理器后自毁；管理器确认监督者 cookie 失效才签认并继续剩余用例，收尾
   改经移交凭据直发 init，FINISH 帧带 `0xDE6D` 降级标记与管理器/监督者 id，
   `TASKCAP tasks=12` 表明无替代监督者任务。崩溃 tag/探针为 feature-only 测试
   控制面；`supervisor-restart` 模式未实现该注入分支；监督者自动恢复仍不在范围。
5. 恢复期限、双管理器竞态与段移交错误的机器证据待实现片。
6. 整机断电不属于本契约；跨启动持久化仍属 7-F。

## 非目标

- 不实现监督任务、内核启动接线、组语义或自动重启。
- 不让内核承载重启策略；不放宽撤销/配额/审计边界换取可用性。
- 不勾选 7-G；不改变 P2/P3 组织级复核状态。
