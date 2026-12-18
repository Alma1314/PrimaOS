---
id: design-dg5-recovery-protocol
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-18
---

# DG-5-0：用户态组件恢复的请求身份、故障窗口与协议框架

## 范围

[DG-5](../plans/2026-12-01-design-gap-closure.md) 与 G5/S7-G/P6 的恢复协议部分：
冻结用户态组件崩溃后的**请求身份、故障窗口、结局判定、重新授权与恢复期限**，
并把状态保存机制（日志/检查点）列为候选。故障范围限用户态 LibOS、共享服务与
驱动组件崩溃；内核与 QEMU 保持运行；整机断电后的应用续执行不在范围（7-F 的
跨重启文件持久化是独立义务）。

本文件冻结与机制无关的协议义务与身份规则；作者于 2026-12-04 选定
**WAL + 结果缓存**与**最小外部监督任务**，DG-5-1 的记录格式在本文件后续章节
冻结。DG-5-2a…2e 已交付 WAL 编解码/写入器、请求表、bulk v2 包装、重启预算、
对账首规则、客户端决策、确认回收、段压实、Store 段/WAL 初始化、服务 opt-in
数据面、QUERY 与 V5 去重/查询探针；`store-restart` feature 镜像已用 QEMU 验证
Store 进程替换、持久卷/WAL 重开与客户端重连；**外部监督者、管理器重启与默认
客户端接入未开始**，不勾选 7-G。

## 现状审计

| 项 | 现有实现 | 恢复缺口 |
|---|---|---|
| Gate 请求 | `RequestRecord` 有单调、永不复用的 `id`，记录 `gate/binding/client/client_cookie/number/args/flags/phase/terminal`（`kernel/src/gate.rs`） | 无服务实例代次；服务死亡即按 `orphan` 终止全部请求，无结果查询 |
| Gate 服务授权 | `GateRecord.service_cookie` 绑定服务实例；`gate_on_task_destroy` 清请求/等待 | 服务重启后必须重新绑定客户端，旧请求不复活 |
| 服务会话 | Store 按 `task_cookie` 退休死会话；`owners` 位图与 DG-4-1 实例代次 | 会话是服务内存状态，服务崩溃即丢失；无客户端请求序号 |
| 文件副作用 | Store 写入 MemorySegment 根文件系统；bulk v2 有会话 cookie 与批序号 | 无跨重启的请求/结果记录；回复丢失无法查询 |
| 日志服务 | 状态字落 MemorySegment | 未定义日志条目身份、去重或导出 |
| 服务命名 | 管理器按固定 `SERVICE_TABLE` 创建端点，Namespace 绑定 `log`/`store` 等名字 | 无稳定名字到“新实例”的解析与重新授权协议 |
| 监督者 | 服务管理器创建并持有服务端点；没有重启/退避/预算 | 管理器自身崩溃无人接管；重复崩溃未定义 |
| 并发故障 | 单组件死亡由资源回收路径处理 | 多组件同时死亡、恢复中再崩溃、撤销并发未定义 |
| 外部副作用 | 控制台/网络由服务转发 | 未区分可去重与不可去重的对端 |

## 请求身份与实例代次

- **客户端请求身份** `ClientRequestId = (client_cookie, client_seq)`：
  - `client_cookie` 是内核认证的 Task 实例 cookie（generation 在高速位，DG-2）；
  - `client_seq` 由客户端在其会话内单调分配，**不得复用**；重试沿用同一 id；
  - 身份只在客户端实例存活期内有意义；客户端退出后不得被新实例继承。
- **目标实例身份** `ComponentInstance = (service_name, instance_epoch)`：
  - 每次成功启动/重启由管理器单调发布新 epoch；跨整机重启不保证可比较；
  - 请求的执行尝试记录目标实例；**结果查询只按 `ClientRequestId`**，不要求
    旧实例仍存活。
- **请求身份不是授权**：它只标识一次逻辑操作。重新提交/查询仍须通过当前策略
  重新解析服务名并取得新授权；旧服务句柄、旧会话 cookie 与旧 epoch 不复活。
- **复用规则**：客户端实例 cookie 复用必须使旧 `ClientRequestId` 永不命中；
  服务实例 epoch 复用同理。任何“按数值相同命中新实例”的回落都是缺陷。
- **适用范围**：只有携带 `ClientRequestId` 的冻结操作在保证范围内。当前
  Gate 请求与 bulk v2 批已有可用的单调序号；旧同步文件协议没有请求 id，
  在扩展前**排除**于“不丢失、不重复”保证之外，必须显式登记。

## 故障窗口与结局

对每个冻结操作，恢复必须能判定下表窗口；不得把“未记录”当成“未执行”。

| 窗口 | 观察 | 结局要求 |
|---|---|---|
| 受理前 | 服务未记录请求 | 客户端可安全重试；服务端凭 `ClientRequestId` 去重 |
| 受理后、执行前 | 请求已登记、无副作用 | 重试执行一次；结果按 id 记录 |
| 执行中 | 副作用可能部分发生 | 只有可查询的目标（存储/对端）能判定；否则进入 `Unknown`，不得盲重放 |
| 副作用已提交、结果未记录 | 存储已改、日志缺口 | 通过存储实际状态或结果日志对账；对账规则按操作冻结 |
| 结果已记录、回复丢失 | 重试命中结果记录 | 返回既有结果，不再执行 |
| 回复已送达、客户端重试 | 重复 `ClientRequestId` | 返回既有结果；不产生第二次副作用 |
| 撤销与崩溃并发 | 授权在窗口内失效 | 按 DG-2 完成点结算：已提交副作用不回滚，未提交不执行；旧授权不复活 |

- **`Unknown` 出口**：无法证明副作用是否发生时，服务返回明确的“状态未知”
  错误并保留记录；客户端不得自动重试非幂等操作，只能查询或由上层显式裁决。
- **可观察结果等价**：返回字节、状态与副作用记录必须与旧实例完成时一致；
  仅恢复控制流、未恢复可观察结果不算通过。

## 组件与监督者

- **恢复组件清单**（首片冻结）：Store、Log、Namespace、TTY/Console、Net、
  驱动端点，以及受管 Gate 服务；Linux/Windows LibOS 进程内状态不跨组件重启
  保留，崩溃按进程故障处理。
- **故障并发度**：首片保证**单个组件实例**的透明恢复；两个及以上组件同时崩溃、
  恢复期间再次崩溃、恢复期间撤销，须有明确结局（至少 `Unknown`/显式失败），
  不得静默成功。完整矩阵在 DG-5-3/5 冻结。
- **监督者**：
  - 现服务管理器创建并持有端点，但自身无监督者；管理器崩溃当前不可恢复。
  - **已选定 A**：在管理器之外放置最小启动/监督任务，仅负责按固定镜像与
    退避预算重启管理器；内核不承载用户策略。
  - 候选 B（未选）：由现有管理器自监督（仅能覆盖被它创建的服务，不能覆盖自身）。
  - 候选 C（未选）：不自动恢复监督者，7-G 只覆盖管理器存活期间的服务崩溃。
- **重启预算与期限**：每次重启发布新 epoch；连续失败次数、退避与放弃期限须
  冻结。超过期限后，客户端收到确定错误并继续执行，不得无限等待。
- **稳定名字 → 新实例**：客户端通过 Namespace 名字重新解析端点；管理器在
  新实例就绪后才发布新绑定。旧名字解析结果与旧句柄在重启后失效（DG-2）。

## 状态保存机制（作者选定 A）

| 方案 | 内容 | 状态 |
|---|---|---|
| **A 写前日志 + 结果缓存** | 受理、副作用边界与结果先写持久段再回复；重启按日志重放/去重，按 `ClientRequestId` 查询 | **已选定（2026-12-04）** |
| B 检查点 | 周期快照服务状态与请求表 | 未选 |
| C 检查点 + 日志尾 | 快照加速启动，日志覆盖尾部 | 未选 |

### DG-5-1 日志记录格式

每个可恢复服务拥有一个由监督者持有的持久段；段头之后是定长头 + 变长负载的
追加日志。所有整数小端。段跨服务实例存活；**“持久”在本阶段指服务重启后
可读，不承诺整机断电持久**（后者属 7-F/FS-R3）。

段头（32 B）：

| 偏移 | 字段 | 说明 |
|---|---|---|
| 0 | magic `u32` = `PWLG` | 固定 |
| 4 | version `u16` = 1 | 不匹配拒绝恢复，不自动格式化 |
| 6 | header_len `u16` = 32 | |
| 8 | service_name `u64` | 管理器发布的稳定名字 |
| 16 | instance_epoch `u32` | 最近一次成功启动的 epoch |
| 20 | reserved `u32` = 0 | |
| 24 | segment_bytes `u32` | 日志容量 |
| 28 | checksum `u32` | CRC32C（Castagnoli），覆盖段头 |

记录头（40 B）+ 负载：

| 偏移 | 字段 | 说明 |
|---|---|---|
| 0 | magic `u32` = `PWLR` | |
| 4 | version `u16` = 1 | |
| 6 | kind `u8` | 1=Instance，2=Admit，3=Effect，4=Result |
| 7 | flags `u8` | bit0=Unknown；其余 0 |
| 8 | payload_len `u32` | 负载字节数（不含头与尾校验） |
| 12 | seq `u64` | 段内单调，永不复用 |
| 20 | instance_epoch `u32` | 写入该记录的实例 |
| 24 | reserved `u32` = 0 | |
| 28 | client_cookie `u64` | Admit/Effect/Result；Instance 为 0 |
| 36 | checksum `u32` | CRC32C，覆盖记录头（本字段置 0）+ 负载 |
| 40 | payload | kind 专属 |

负载约定：

- `Instance`：`previous_epoch u32 | next_seq u64`；每次成功启动追加一条，重启
  扫描时取最大 epoch 与序号。
- `Admit`：`client_seq u64 | op u16 | flags u16 | arg_hash u32`。登记在
  副作用之前；重复 id 只允许一条 Admit。
- `Effect`：`client_seq u64 | effect_len u32 | effect_hash u32 | bytes`。**先写
  Effect 再执行副作用**；对文件写入，bytes 是本批实际写入内容（受既有
  chunk/quantum 上限约束），重放以同一 `ClientRequestId` 幂等应用；无法以字节
  表达的外部副作用必须走可查询对端或返回 `Unknown`。
- `Result`：`client_seq u64 | status i32 | result_hash u32 | result_len u32 |
  bytes`。回复只在 Result 落段后发出。
- 完整性：只有整条记录（头 + 负载 + 校验）写入才算提交。重启时，**尾部**
  不完整/校验失败的记录整体丢弃；中部出现校验失败即 fail-closed，保留段并
  报告，不截断、不格式化。
- 容量：段满时拒绝新的可恢复操作（显式错误），不覆盖未确认记录。压实/保留
  窗口在 DG-5-2 冻结；最简保留策略是已 `Result` 且超期的记录可回收，但
  回收不得使客户端可能重试的 id 变为 `NotFound`。

### DG-5-1 重启恢复算法

1. 校验段头 magic/version/checksum；失败即拒绝启动，不自动格式化。
2. 扫描记录：校验到首个坏记录为止；坏记录不是段尾即 fail-closed。
3. 构建请求表：Admit 无 Effect 的请求可重放；有 Effect 无 Result 的请求按
   Effect 幂等重放或进入 `Unknown`；有 Result 的请求只服务查询。
4. 发布新 `instance_epoch` 并追加 `Instance` 记录，然后才接受新请求。
5. 客户端以同一 `ClientRequestId` 重试或查询；服务只按该 id 返回既有结果/
   `InProgress`/`Unknown`，不因重试二次执行。

## DG-5-1 监督者协议（已选定 A）

- **最小外部监督任务**：固定镜像，由内核在启动时建立（等价于现有 init 接线），
  只持创建/销毁管理器 Task 与其代码/栈段的最小能力，不持 Namespace、Store
  或客户端授权。内核不做重启决策。
- **持久段所有权**：Store/Log 的持久段由监督者持有并移交给每个新实例，管理器
  崩溃时不随其死亡；服务实例重启后按段恢复。
- **管理器重启**：监督者检测管理器死亡后按预算（次数、退避、总期限）重启；
  重启前终止该管理器创建的其余受管组件，避免双管理器发布绑定；新管理器以
  新 epoch 重建服务与 Namespace 名字。客户端旧句柄不复活，重新解析名字并
  查询/重试。
- **监督者自身故障**：不自动恢复（range 外）；若监督者死亡，已运行组件继续、
  不再重启，7-G 不覆盖该窗口并显式登记。
- **预算耗尽**：停止重启，系统进入显式降级状态并记录；不无限重试。

### DG-5-4 重启预算（2026-12-04 冻结，默认值待测量）

纯策略状态机（host 已交付）：每次失败在**本轮首次失败**的单调毫秒时间上计总期限；
成功启动清零连续失败计数与期限；每次重启发布新 epoch，epoch 耗尽 fail-closed，
不回绕。

| 参数 | 默认 | 说明 |
|---|---|---|
| 最多重启 | 5 次 | 连续失败计数达到即放弃 |
| 初始退避 | 10 ms | 每次失败翻倍 |
| 退避上限 | 1000 ms | 超过上限按上限等待 |
| 总期限 | 10 s | 从本轮首次失败起算；超时即放弃 |

默认值是实现常量而非性能门槛，测量后可调，但不得改为无限或忽略期限。放弃原因至少
区分 `RestartsExhausted`/`DeadlineExceeded`/`EpochExhausted`；放弃后不再发布绑定，
客户端收到确定错误。

### 客户端与结果查询

- 客户端在服务死亡后不得复用旧句柄；重新解析稳定名字并取得新授权后，
  以同一 `ClientRequestId` 发 `QUERY`，再决定是否重试。
- `QUERY` 结果：`Complete(status, result)` / `InProgress` / `Unknown` /
  `NotFound`。`NotFound` 只允许在保留窗口外；保留窗口必须不短于客户端可重试
  的冻结期限。
- `InProgress` 必须有界等待或返回给客户端，不得让客户端误以为未受理而并发
  重放同一 id。
- **会话重连与请求身份（2026-12-04 冻结）**：
  - 只有客户端 **Task 实例 cookie** 跨服务重启稳定；会话 generation、channel 槽位
    与 wire fd 都是服务侧状态，不得进入 `ClientRequestId`。
  - bulk 请求身份为 `(client_task_cookie, client_seq)`；服务重开会话时必须从 WAL
    恢复该 cookie 的序号水位，并在 OPEN/重连回复中返回下一可用序号。客户端从该
    水位续发；**不得**把序号重置为 1 后复用同一 cookie，否则旧 `Complete` 会被
    错误命中。
  - 客户端必须保留未确认请求页以便按原身份重发；服务返回的序号水位是“该 cookie
    已受理的最大序号 + 1”，不是客户端可自由跳过的编号。
  - 若段丢失/无法读出水位，服务必须发布新的实例身份并要求客户端建立新 cookie
    （新 Task），不得在没有水位的旧 cookie 上复用身份。
  - 会话 generation 变化不等于请求身份变化；重连后旧句柄仍按 DG-2 重新授权，
    与请求去重分离。
- **确认与回收（2026-12-04 冻结，host 已交付表项部分）**：
  - 客户端观察到完成（或决定不再查询）后，为所在 cookie 记录确认水位
    `next_seq`；服务可回收 `seq < next_seq` 的 `Complete`/`Unknown` 表项。
  - 水位内存在未结算请求（仅 Admit/Effect）时整体拒绝回收，不部分执行；这是
    客户端违反协议或状态损坏的信号。
  - 回收后同一 cookie 的 `seq < next_seq` 再受理返回 `Retired`，不执行；查询返回
    `NotFound`。客户端不得查询或重试自己已确认的序号。
  - 水位按 cookie 独立、单调，只存于服务实例内存；服务重启后由客户端在重连时
    重新确认。回收释放请求表槽位；WAL 字节压缩由 host `compact_into` 提供，但
    段切换/崩溃安全提交点与自动触发尚未实现。
  - 服务返回的“已受理水位”（`max(seq)+1`）与客户端确认水位是两个不同值：前者
    决定从哪继续发送，后者决定哪些历史结果可以丢弃。
  - **回收与压实的身份保持（2026-12-04 审查纠偏）**：回收表项后，续发水位不得低于当前确认水位。压实保留每条 Result 的原写入实例代次，不能把旧 OPEN 结果重标为当前实例；返回的日志对象沿用同实例的内存确认表。确认表仍不写入目标段，目标段重开后的限制不变，见[审查报告](../reports/2026-12-04-stage7-implementation-review.md)。
  - **线协议（2026-12-04 冻结）**：客户端→服务 tag `ASYNC_CONFIRM`
    （`0x5f36…`），payload 为 `slot<<32 | generation_low8<<40 | watermark_low32`；
    代理会话加 `ASYNC_PROXY_OFFSET`。服务校验活动会话、cookie、slot 与 generation
    低 8 位；WAL 不可用返回 `ENOSYS`，水位内未结算返回 `EINVAL`。
  - **恢复会话 opt-in**：`ASYNC_OPEN_RECOVERY`（`0x5f37…`，payload 同 `ASYNC_OPEN`）
    的会话把批经请求表 `execute_version_2` 执行；普通 `ASYNC_OPEN` 走原路径。
    批量结果：`Executed`/`Duplicate` 返回完成页；`Unknown`→`EAGAIN`；
    `StaleHandle`→`ESTALE`；协议/日志错误→`EINVAL`；WAL 不可用→`ENOSYS`。
    默认客户端不发送该 tag；这是过渡开关，不是长期 ABI。
  - **恢复控制面准入（2026-12-04 审查纠偏）**：QUERY/CONFIRM 只接受仍活动、非 reset 的 opt-in 恢复会话。关闭/死亡回收、已重置或普通会话返回 `EACCES`，且不访问 WAL 或结果页；原 cookie/slot/generation 与 QUERY 空闲检查继续适用。
  - **QUERY 线协议（2026-12-04 冻结）**：`ASYNC_QUERY`（`0x5f38…`），payload
    `slot<<32 | generation_low8<<40 | sequence_low32`；服务要求会话无未完成批，
    否则只回 `IN_PROGRESS`。ACK 低 8 位状态为 `COMPLETE=0`/`IN_PROGRESS=1`/
    `UNKNOWN=2`/`NOT_FOUND=3`（不是 errno）。`Complete` 把记录的 4096 B 完成页写到
    会话数据页 0；客户端从该页读逐操作状态。

- **客户端决策（2026-12-04 冻结）**：`Complete` → 返回既有结果；`InProgress` →
  有界等待后查询；`Unknown` → 仅幂等操作允许以同一 id 重试，否则交上层裁决；
  `NotFound` → 仅**从未发送过**该请求时允许重试，已发送过的 `NotFound` 表示保留
  窗口被越过，按协议错误放弃。查询失败不得自动转化为重放。

### 记录格式与消息接线（未决项）

- 旧同步文件协议没有请求 id；首片只把 **bulk v2 批**与 Gate 请求纳入 WAL
  保证，旧同步路径显式排除，直到协议扩展。
- `QUERY` 的服务协议编号、结果负载上限与段容量在 DG-5-2 冻结；不得复用
  现有文件 op 编号而不登记。
- CRC32C 实现、段压实与保留窗口在 DG-5-2 落地；本文件只冻结字段与顺序。

### DG-5-2d 批请求接线（2026-12-04 冻结）

首个服务接入单位是 **bulk v2 批**：一个批是一个逻辑请求，
`ClientRequestId = (client_cookie, batch sequence)`（`client_seq` 取批序号）。

- **验证先于受理**：协议验证失败的批不写 `Admit`、不执行，仍按原路径返回
  `EINVAL`；不得用无效输入消耗请求身份。
- **Effect/Result 内容**：`Effect` 记录验证后的 4096 B 请求页，`Result` 记录执行后的
  完成页；回复只在 `Result` 落段后发出。`Result` 落段失败时副作用已可能发生，
  服务不得回复成功，重试按 `Unknown` 结算。
- **重试**：同 id 且请求页一致的重复提交不执行第二次；仅 `Admit` 的请求可执行
  一次；`Effect` 无 `Result` 为 `Unknown`，不自动重放多操作批。
- **句柄边界**：同一实例内 `Complete` 返回既有完成页；结果来自旧实例
  （`result_epoch != instance_epoch`）且批内含 `OPEN` 时返回 `StaleHandle`，服务映射
  `ESTALE`，旧 fd 不复活。不含 `OPEN` 的历史完成结果仍可查询。
- **Gate 请求排除**：当前 Gate 投递线只有 client cookie、没有稳定请求 id；不得用
  数值或参数哈希推断身份。Gate 纳入保证须先扩展投递 wire 并另行登记，本切片不
  声称覆盖。

### DG-5-3a 对账首规则（2026-12-04 冻结）

`Effect` 已记录、`Result` 缺失时，只有能从存储实际状态证明的窄集合可对账：

| 条件 | 结论 |
|---|---|
| 单操作批；`OPEN` 带 `CREATE|EXCLUSIVE`、无 `TRUNCATE`；起始目录为服务根 | 目标存在 → `Applied`；`NoEnt` → `NotApplied`；其他错误 → `Unknown` |
| 其他任何批（含多操作、按 fd 寻址、非独占创建、截断、读写、close/lseek/stat） | `Unknown` |

- `NotApplied` 依赖服务是路径的唯一写入者；并发外部修改不在保证内。
- **对账不是协议结果**：即使 `Applied`，缺失的完成页（如 OPEN 分配的 fd）无法可靠
  重建，`Effect` 无 `Result` 的请求仍以 `Unknown` 回复；不得伪造成功页。
- **已知缺口**：Effect 未记录按 fd 操作的 `FileObjectId`/路径，服务重启后无法定位
  读写目标。补记录需扩展 Effect 负载或批描述符并提升格式版本，另片冻结。

## 去重与结果查询

- **记录内容**：`ClientRequestId`、目标 `ComponentInstance`、受理/副作用/结果
  三个完成点、结果字节或哈希与长度、错误码、撤销状态。
- **查询出口**：客户端可用同一 `ClientRequestId` 查询；查询本身幂等，不要求
  重放权限，但须经当前授权与策略检查，不得因查询恢复旧句柄。
- **去重边界**：同一 id 至多一次副作用；不同 id 即使参数相同也不合并。
- **持久性**：结果记录在服务重启后可见；整机断电后的可见性属 7-F，本片不承诺。
- **对端责任**：外部对端只有在其参与同一去重/结果查询协议时才在保证范围内；
  普通外部服务必须显式排除，不得在签署中静默计入。

## 恢复期限与失败出口

- 每个组件实例的恢复必须在冻结期限内完成；期限与预算由后续实现片测量后定值，
  本片只要求“有界且可观察”。
- 期限耗尽返回确定错误（如 `EIO`/`Unknown`），应用继续执行；不得挂起、无限
  重试或静默重放。
- 恢复失败不改变现有全局审计 fail-stop 与配额边界；恢复事件本身计入审计。

## 注入矩阵

| 注入 | 层 | 观察 | 出口 |
|---|---|---|---|
| 服务在受理前崩溃 | host/故障注入 | 客户端重试一次；无副作用 | DG-5-2 |
| 受理后、副作用前崩溃 | 故障注入 | 重放一次并记录结果 | DG-5-2 |
| 副作用后、结果记录前崩溃 | 故障注入 | 对账或 `Unknown`；不得盲重放 | DG-5-3 |
| 结果记录后、回复丢失 | host + QEMU | 查询返回既有结果 | DG-5-2/3 |
| 回复送达后重复提交 | host | 去重，无第二次副作用 | DG-5-2 |
| 监督者崩溃 | QEMU | 按选定监督方案恢复或显式放弃 | DG-5-4 |
| 恢复中再次崩溃 | 故障注入 | 预算耗尽后有界失败，不半发布 | DG-5-4 |
| 撤销与崩溃并发 | host | 已提交结算、未提交不执行、旧授权不复活 | DG-2 + DG-5-5 |
| 外部对端未参与协议 | host | 显式排除，不宣称保证 | DG-5-5 |

2026-12-18 QEMU 崩溃点片（`store-restart` feature，`test-crash-points` 两轮 PASS）：
`BatchPhase` 回调在受理前/受理后/Effect 后/执行后/Result 后五边界触发，Store 命中
即自毁，管理器用同一持久段替换 Store 后客户端以同一 Task cookie 重连，验证
`NOT_FOUND`→重试执行一次、`IN_PROGRESS`→重试执行一次、`UNKNOWN`→重试 `EAGAIN`
不重放且目标未创建/已存在（区分 Effect 后与执行后）、`COMPLETE`→旧 OPEN 重放
`ESTALE`。该镜像只跑自包含窗口序列（完整异步矩阵仍由 `test-restart` 覆盖）；
管理器 Store 替换会销毁旧栈/数据段，内核也会在最后一个 Capability/映射/DMA
引用消失后回收零引用用户 Segment（含崩溃 Store 自建的异步通道根段），64 对象
与 1280 项能力历史预算未放宽。

## 实现切片

| 切片 | 交付 | 依赖 |
|---|---|---|
| DG-5-0 本契约 | 身份、窗口、结局、监督选项与机制候选 | 设计输入 |
| DG-5-1 机制裁决与记录格式 | 选定 WAL+结果缓存；段/记录布局、损坏处理与监督者协议（本文件已冻结） | 作者裁决（已完成） |
| DG-5-2a WAL 编解码（已交付 host） | `PWLG`/`PWLR` 编解码、CRC32C、尾部丢弃/中部 fail-closed 扫描 | DG-5-1 |
| DG-5-2b WAL 追加写入（已交付 host） | `format`/`open`/`append`、`Full`、尾部清零丢弃与序号续接；不接线服务 | DG-5-2a |
| DG-5-2c 请求表重建与去重（已交付 host） | 固定容量请求表、Admit/Effect/Result 状态机、重开重建、`QUERY` 出口与 `Unknown`；尾部校验失败按尾部丢弃 | DG-5-2b |
| DG-5-2d-1 bulk v2 批恢复包装（已交付 host） | 以 `(client_cookie, sequence)` 去重；Effect/Result 记录请求/完成页；Result 落段失败不回复成功；旧实例 OPEN 返回 `StaleHandle` | DG-5-2c |
| DG-5-2d-3a 客户端查询决策（已交付 host） | Complete/InProgress/Unknown/NotFound 对应的返回、有界等待、同 id 重试与放弃规则 | DG-5-2d-1 |
| DG-5-2d-3b 会话重连身份续接 | 请求身份只含 Task cookie + 序号；服务从 WAL 恢复水位并在 OPEN 回复中返回；禁止重置序号复用 | DG-5-2d-3a、DG-5-2d-2 |
| DG-5-2d-2b Store 段扩容与 WAL 初始化（已交付） | 26 页 Store 段、WAL offset 24576/81920 B、审计 unsafe 切片、启动格式化/重开；不记录请求 | DG-5-2d-2a |
| DG-5-2d-2c 服务 WAL 句柄与确认消息（已交付） | `run` 长期持有 `RequestLog`；`ASYNC_CONFIRM` 编解码、会话/slot/generation 校验与 `acknowledge` 接线；默认客户端不发 | DG-5-2d-2b、DG-5-2d-3c |
| DG-5-2d-2d 恢复会话 opt-in 接入（已交付） | `ASYNC_OPEN_RECOVERY` 会话的批经 `execute_version_2`；Unknown/Stale/错误映射为确定状态；普通会话不变 | DG-5-2d-2c |
| DG-5-2d-2e 恢复去重探针（已交付 QEMU） | V5 `recovery` 用例：关闭/重开会话后同序号重发命中记录页；证明同实例不二次执行；不覆盖进程重启 | DG-5-2d-2d |
| DG-5-2d-3e QUERY 线协议与探针（已交付 QEMU） | `ASYNC_QUERY` 编解码、空闲会话要求、结果页写数据页 0、`0..3` 状态；探针查询 seq=1 得记录页 | DG-5-2d-2e、DG-5-2d-3a |
| DG-5-2d-3c 确认水位与表项回收（已交付 host） | 按 cookie 单调确认、只回收已结算表项、`Retired` 拒绝复用；水位不持久 | DG-5-2d-3b-1 |
| DG-5-2d-3d 段压实（已交付 host） | `compact_into` 把仍跟踪的记录重建到独立目标段；丢弃已回收记录；容量不足显式失败；不含段切换/崩溃安全 | DG-5-2d-3c |
| DG-5-3a 对账首规则（已交付 host） | 单操作独占创建按存在性判定 Applied/NotApplied；其余 Unknown；不伪造完成页 | DG-5-2d-1 |
| DG-5-2d/3b 崩溃点故障注入（已交付 host+QEMU） | `BatchPhase` 五窗口回调与 `store-restart` feature 测试控制面；真实 Store 在受理/Effect/执行/Result 边界自毁、同段替换、同 cookie 重连查询/重试出口；host 回调顺序单测 | DG-5-2d-1、DG-5-4e |
| DG-5-4a 重启预算状态机（已交付 host） | 连续失败计数、指数退避/上限、总期限、成功重置、epoch 耗尽 fail-closed；不创建 Task | DG-5-1 |
| DG-5-2 单服务透明恢复 | 一个共享服务（优先 Store）的受理/结果查询/去重，客户端重连续执行；段分配、`QUERY` 协议与 Gate 投递 id 另片 | DG-5-2d-1、DG-5-2d-2、DG-5-2d-3、DG-4-2 |
| DG-5-3 副作用对账 | 存储实际状态与结果日志的对账规则与 `Unknown` 出口 | DG-5-2 |
| DG-5-4 监督者与重复崩溃 | 重启预算、退避、管理器/监督者故障矩阵 | DG-5-1 |
| DG-5-5 报告 | 命令、结果、失败与限制 | 各实现片 |

## 偏差与未决

1. 旧同步文件协议没有 `ClientRequestId`；在扩展或替换前，这些操作不在透明
   恢复保证范围内，必须逐项登记。
2. Gate 请求 id 单调且永不复用，但只在 Gate 表生命周期内有效；跨重启的结果
   查询需要持久记录，现有 Gate 表不持久化。
3. 服务管理器没有监督者；本契约已选定最小外部监督任务，但启动接线、预算与
   持久段所有权尚未实现，内核不得代替它做用户策略。
4. 已交付：WAL 编解码/写入器、固定 16 项请求表、bulk v2 包装、重启预算状态机、
   对账首规则、客户端查询决策、确认水位回收、目标段压实、Store 26 页段与 WAL
   初始化、服务长期句柄、`ASYNC_CONFIRM`/`ASYNC_QUERY`、opt-in 数据面、V5
   重连去重与 QUERY 的机器证据，以及 `store-restart` feature 下的 Store 任务
   替换/持久卷与 WAL 重开/同 Task cookie 客户端重连 QEMU 证据（临时由管理器
   持有 26 页控制段 + 3×128 页卷块根，而非监督者所有权；显式
   `SYS_TASK_CREATE_RECLAIM=100` 无空闲 id 时回收 Dead 槽，默认 task_create
   不变）。2026-12-18 后继：`supervisor-restart`/`supervisor-store`/
   `supervisor-store-restart`/`manager-recovery` QEMU 片已交付监督者启动与死亡检测、
   管理器按预算重启与受管组销毁、Store 四段根归监督者与跨重启再派生、监督者崩溃
   显式降级，以及 `manager-recovery` 片的管理器重启后 base 服务+tty 重建、根
   Namespace `fs` 重绑与幸存客户端同 cookie 查询/ESTALE/去重/文件读回；
   `supervisor-release` 片验证放弃重启时显式销毁 Store 四段根，以及重启段移交
   失败注入后的有界停止与清理；`test-crash-points` 片以 `BatchPhase` 回调与
   Store 自毁覆盖五个冻结崩溃窗口的 QEMU 查询/重试出口，并修复管理器 Store 替换
   未销毁旧栈/数据段的泄漏；内核零引用用户 Segment 回收补齐崩溃 Store 异步通道
   根段的配额对账。未完成：默认客户端发送请求 id/确认、驱动/LibOS
   完整恢复、再派生/Store 重启失败注入、整机断电、Gate 投递 wire 的稳定请求
   id、按 fd 操作的文件身份记录（对账仍受限）、多批查询与保留窗口。
5. 段“持久”只指服务重启后可读；整机断电一致性与 `fsync` 属 7-F/FS-R3。
6. Linux/Windows LibOS 进程内状态不跨组件重启；只保证应用可观察结果的端到端
   协议，不保证进程镜像/堆自动迁移。
7. 网络/控制台等外部副作用只有对端参与协议时才能保证；普通对端明确排除。
   Gate 投递 wire 尚无稳定请求 id；首批保证只覆盖 bulk v2 批，Gate 请求显式排除。
8. 并发故障度、恢复期限数值与审计事件顺序待实现片测量后冻结。

## 非目标

- 本文件冻结协议义务、身份规则与 WAL 记录格式；不在此实现进程重启或外部
  监督任务，实现状态以报告与阶段跟踪为准。
- 不承诺整机断电后的应用续执行；不替代 7-F 的跨重启文件持久化。
- 不让内核承担用户态恢复策略；不通过放宽撤销、配额或审计边界获得可用性。
- 不勾选 7-G；不改变 P2/P3/P5 组织级复核状态。
