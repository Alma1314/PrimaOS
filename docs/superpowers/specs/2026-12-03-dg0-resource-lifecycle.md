---
id: design-dg0-resource-lifecycle
kind: specification
authority: scoped-design-contract
status: proposal
lifecycle: current
updated: 2026-12-04
---

# DG-0：资源生命周期总表与一条文件请求的责任链

## 范围与边界

按[跨层设计缺口收口计划](../plans/2026-12-01-design-gap-closure.md)的实施顺序 1，
先建立资源生命周期总表，并用**一条真实文件请求**贯穿“授权→配额→队列→执行→
回复→关闭/撤销/故障”，把每一阶段的责任方落到现有代码。

本文件是设计与责任梳理，不是新机制：只提炼代码中**真实存在**的共性；未实现的
设备/DMA、审计导出等只标为未决，不预建通用框架。它不改变行为、不勾选阶段、
不替代 DG-1/2/3/4 各自的契约与机器证据。

## 锚点：Linux `read` 的纵向路径

| 阶段 | 发生的事 | 权威/所有者 | 身份与代次 | 提交/发布点 | 失败与回滚 | 代码锚点 |
|---|---|---|---|---|---|---|
| 1 授权 | 应用 `read(fd)` 校验 fd 类型；经代理会话向 Store 提交 | Linux 前端持 fd 表；文件访问权威在 Store（非内核 Capability） | fd 为前端本地号；代理会话与 OFD 由管理器/Store 登记 | fd 快照成功并取得在途引用 | 坏 fd 立即 `EBADF`，不产生在途引用 | `libos/linux/c/prima_syscall.c` `prima_fd_snapshot`；`libos/linux/src/linux_store.rs` `Remote`/`Store` |
| 2 配额准入 | 内核侧 Task/Cap/映射页/Segment 帧/IPC 队列检查；服务侧打开表容量 | 内核域（`space_of`/`task_domain`）；Store 表 | 域由 `Process.cap_space` 决定 | 检查通过后才分配/入队 | 超限返回既有错误，不修改状态 | `kernel/src/bootstrap.rs` `space_*`、`create_segment_object`、`send_message_with_capabilities` |
| 3 排队与递送 | C 适配层短表锁快照后锁外 IPC；Store 单线程取批 | 发送方域占用队列额度；会话持有控制页 | 消息 `message_id`；会话 `generation` | 消息入队或直投；doorbell 发布 | 队满 `EAGAIN`；generation 不符 `ESTALE` | `prima-runtime/src/bulk.rs`、`async_batch.rs`；`prima-user/src/service.rs` |
| 4 执行 | Store 在 `OpenFiles` 上执行读并推进游标 | OFD 的 `owners` 位图与 `offset` 归打开对象 | `HandleId` 是服务内部索引，不跨客户端授权 | 读取结果写入回复页 | 错误映射 errno，不推进游标 | `prima-runtime/src/vfs/handles.rs` `read` |
| 5 回复 | 合并 `COMPLETE`，客户端 park 后被唤醒取回 | 会话控制页与完成序号 | `generation` 围栏 | 完成写入且 `COMPLETE` 发出 | 完成丢失使会话毒化/重开；不重放副作用 | `async_batch.rs` `claim`/`complete`；`service.rs` |
| 6 关闭 | fd 摘除 → wire `CLOSE`；最后 owner 关闭才减 `open_refs` | OFD 的 `owners`；节点 `open_refs` | fd 层拒绝旧 fd；`HandleId` 槽位可复用但仅服务内部 | `OpenFiles::close` 成功后清表项 | I/O 失败保留表项可重试，不提前复用槽位 | `handles.rs` `close`/`close_all`；C 适配层 `prima_file_inflight`/`retire` |
| 7 退出/exec/fork | 退出关闭全部 fd 与批量会话；exec 排空重开；fork 预留继承 owner | 前端与 Store 各自负责一半 | 子进程/新映像获得新计数；旧 incarnation cookie 不再匹配 | `close_owner` / v2 `OPEN` 重新登记 | 死亡客户端由 Store 按 `task_cookie` 回收 | `service.rs` 死亡回收段；`linux_store.rs` `close_owner`/`open_slot_v2` |
| 8 撤销/故障 | 客户端或服务死亡、会话失活、IPC 完成丢失 | Store 的会话表与 OFD 表；内核能力表 | `task_cookie`（generation 在高 32 位、id 在低 32 位） | 观察到 cookie 不匹配后退休 channel | `retire` 延迟销毁；`close_owner` 失败保留重试 | `service.rs` 925–1010 附近；`bootstrap.rs` `task_cookie` |

## 横向资源表

“身份与代次”一列只写代码中实际存在的机制；“—”表示尚无。

| 资源 | 所有者 | 身份与代次 | 共享计费 | 准入 | 发布/提交 | 撤销 | 回收 | 失败行为 |
|---|---|---|---|---|---|---|---|---|
| 能力 / Namespace 引用 | Capability 位置与记录；Namespace 条目 | `Handle{slot,generation}`；退休容器的不可变 `(slot,generation)` 历史 | 每域 64（STAB-4a）；容器内退休句柄按 STAB-3 识别 | 派生/铸造/`ns_resolve` 前预检域 | 铸造后写位置/记录并审计 | 撤销删活动位置，消息/Namespace 保留退休句柄 | 槽位释放后递增 generation；槽复用不复活旧权 | 失败保持原子，不半发布 |
| Task / root / 页帧 | Task 表、`TaskVspace`、帧注册表 | `TaskRecord.id + generation`；root 为 PML4 物理页 | 每域 Task 8、映射页 1536、共享段帧 1536（4a/4d/4f） | 创建/映射/取帧前按域与全局检查 | Task 进入 Ready；叶/帧发布后 TLB 失效 | 终止位拒绝调度；停核屏障后拆组 | 根跨 CPU 延迟回收；帧在确认后归还 | 失败回滚已取帧；缺确认有界超时 |
| 会话 / OFD | 代理会话（管理器签发）、bulk 会话（Store）、`OpenFiles` | 会话 `generation`；OFD `owners` 位图；`HandleId` 无跨客户端代次 | 打开表容量（服务全局 8、Linux fd 16）；**无按域 OFD 配额** | 打开前预留表项；fork 前预留 owner 位 | `OpenFiles::open` 成功后写节点 `open_refs` | 客户端死亡按 `task_cookie` 退休会话；`close_owner` | 最后 owner 关闭才减 `open_refs`，孤立节点释放 | 失败保留表项供重试；队满 `EAGAIN` |
| 共享缓冲（Segment / bulk 页） | Segment 对象（`owner_space` 创建时快照）；bulk 会话段 | 段 `id + generation`；会话 `generation` | 物理帧归创建者域（4f）；每会话 5 页固定 | 建段前域帧检查 | 帧清零后映射；会话 `OPEN` 后发布地址 | 段销毁标记 inactive；会话 `CLOSE`/死亡退休 | 帧归还注册表；页表帧随根拆除 | 分配失败全部回滚；页改写按快照 |
| 设备 / DMA | —（未实现） | — | — | — | — | — | — | —（DRV-0..8 待设计） |
| 请求（IPC / Gate / timer / exception / bulk） | IPC 队列、Gate 请求表、定时器、异常订阅、bulk 批 | IPC `message_id`；Gate 请求根；定时器 ticket；异常 pending；bulk 序号 | 排队消息每域 16（4e）；Gate 容器有独立历史 | 入队/绑定前检查域与全局 | 入队、交付、回复或触发各自完成事件 | 定时器取消；会话取消只对未认领批；已交付消息不可撤回 | 接收/回复/触发后释放；死亡随目标清理 | 队满可重试；认领后取消不可达（登记） |
| 审计记录 | 内核审计环形区（每实例 region） | 追加序号；对象事件带 id/kind | 全局 16384，**无域预算** | `can_append` 预留容量 | 追加即生效，与动作同序 | 不支持选择性删除 | 满即 fail-stop，不覆盖 | 预留失败拒绝操作（原子） |

## 跨层真实共性（提炼，不建框架）

1. **身份是 `(槽位, generation)`，跨层包装成 cookie**：能力句柄、Task、会话和
   代理登记都用同一对；`task_cookie = (generation<<32)|id` 是跨层 incarnation。
   槽位复用必须递增代次，旧值不复活（STAB-3、C fd 层）。
2. **预留→发布→提交/回滚**：打开先占表项、能力先预检域、fork 先预留 OFD owner、
   exec 段先 staged 再提交；任何一步失败都回到预留前状态。
3. **归属在创建或入队时快照**：`SegmentObject.owner_space`、`IpcMessage.sender_space`、
   `OpenFile.owners` 的按 owner 位；之后换域不改变已占用资源的归属。
4. **计费现算，不维护独立计数器**：Task/Capability/映射页/段帧/队列均由表结构
   现算，释放后立即下降，避免与真实状态漂移（STAB-4a..4f）。
5. **完成点分离**：IPC 交付不等于接收；TLB 失效确认前不回收帧；OFD 的最后
   owner 关闭才减引用；审计追加先预留容量。跨资源回收以最慢完成点为准。
6. **文件访问的权威在 Store，不在内核 Capability**：内核对单一资源请求只保证
   IPC/映射能力，路径、受限根、代理会话和 OFD 由服务执行。跨 personality 的
   共同约束（权限、锁、删除共享）必须落在服务层，不能只在一个前端检查。

## 锁与跨表不变量

- **单元锁**：每个 `StaticCell` 是一把独立、IRQ-safe 的自旋锁；获取前关闭本地
  中断，争用时调用安装的 spin hook（有界服务 TLB shootdown），hook 不得取同一锁
  （`prima-x86_64-ostd/src/sync.rs`、`sync/lock.rs`）。
- **顶层状态**：`BOOTSTRAP_STATE` 是单一状态单元，承载 Task/能力/Namespace/
  Segment/IPC/审计等表；`SEGMENT_ARENA`、`AUDIT_ARENA`、帧注册表和 COW 上下文
  各为独立单元。
- **已存在的方向**：State → Frames / SegmentArena / Audit（State 闭包内调用
  子单元）；COW → State——`cow::dispatch` 在 `COW_CTX.with_mut` 内调用
  `bootstrap::task_segment_at`，`cow_frame` 在 COW 锁内调用
  `bootstrap::platform_append_frame`。
- **已消除的反向（2026-12-03）**：State → COW 曾存在于 `retire_capability` 与
  `cancel_prepared_children`（State 锁内调用 `cow::root_and_offset`）。二者只需
  运行期恒定的直映射偏移，现改读无锁原子快照 `cow::offset_cached()`；`prepare`
  发布偏移，未初始化时为 0，与旧 `map_or(0)` 一致。此改动不改变 COW 语义。
- **结论**：锁序现为单向 **COW → State → {Frames, SegmentArena, Audit}**，叶子
  单元不回调；ABBA 条件已消除。剩余缺口是双核负例与形式化锁序证据，不能以
  单机通过替代。
- **用户态锁**：C 适配层进程表用短锁，数据路径快照后锁外 IPC（P3-2）；Store
  为单线程服务，会话/OFD 表只在服务线程内修改；跨层通过 syscall 边界，不嵌套
  内核单元锁。

## 偏差与未决（收口输入）

1. **锁序**：ABBA 条件已通过消除 State→COW 解决（见上）；仍需补双核并发负例
   与形式化锁序证据，不得仅凭单向约定宣称锁顺序闭合。
2. **会话/OFD 维度未按域配额**：`SERVICE_FILE_HANDLES=8` 是服务全局、Linux fd
   表 16 是每进程；没有“每能力空间可持多少 OFD”的准入或共享计费。
3. **bulk 会话段的物理帧归 Store 服务域**：会话段由 Store 以自身身份创建，多个
   客户端的控制/数据页都计入 Store 域；与“共享费用有归属”需要裁决（可能应由
   客户端域承担或转移）。
4. **审计无域预算、全局保留与可信导出**：满即 fail-stop；需按 DG-3 裁决，不能
   以拒绝必要审计换取隔离。
5. **页表帧不按域计费**：STAB-4f 只覆盖共享 Segment 的显式帧；页表帧、内核栈、
   COW 私有页仍由全局上限约束。
6. **请求撤销完成点不完整**：bulk 认领后取消不可达（P3 已知限制）；已交付 IPC
   消息不可撤回；Gate 在途请求与“已提交操作结算”留给 DG-2/P6。
7. **设备/DMA 未实现**：DMA 映射与进行中传输的撤销完成点、确认前不释放缓冲
   均未定义（DG-7/DRV）。
8. **统一时间域未建立**：TLB/停核等期限尚未与统一单调物理时间域对齐（DG-1）。
9. **锁序未形式化验证**：当前依赖约定与代码审查，没有锁序断言或模型证据。

## 影响与后继

- DG-1：采用本表的“确认前不回收”“归属快照”“完成点分离”，先修锁序并建立
  统一期限。
- DG-2：会话/请求的撤销完成点与 P6 结算按本表第 3、6 项展开。
- DG-3：句柄维度、共享费用归属与审计预算按第 2、3、4 项裁决。
- DG-4：文件对象身份与提交点以 Store 为权威，沿用第 6 条共性。

本文件不改变阶段勾选；偏差在对应 DG 修复后才可关闭。

## 2026-12-04 配额后继

[DG-3 后继契约](2026-12-03-dg3-quota-audit.md)与
[实现报告](../reports/2026-12-04-dg3-remaining-quotas.md)局部补强偏差 2/4/5：
认证 Process owner 的 OFD 配额与会话准入、页表帧目标域快照和审计域预算已接线。
OFD 采用全局九槽/每 owner 八槽及局部句柄映射；旧 manager owner 0 仍共享一个额度。
跨 Process 能力域聚合、bulk 共享费用转移、
CPU 时间与设备计量、审计可信导出仍未解决；不将原列表整体关闭。
