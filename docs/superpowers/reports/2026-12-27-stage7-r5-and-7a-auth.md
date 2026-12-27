---
id: report-stage7-r5-and-7a-auth-20261227
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: current
updated: 2026-12-27
---

# 阶段 7 R5 容量真实边界与 7-A Store 内层授权负例

## 结论与范围

基线 `205877d492ce539426a6ed060d80762853cb756e`。本报告覆盖
[九轨缺口审查](2026-12-26-stage7-gap-review.md) 中 R5（P1）与 7-A 关联问题的
owned 文件实现与宿主验证：

- **R5**：区分生产域限额、全局租约槽与设备背压；补充累计成功预留/释放与域间转移
  调整后的终态恒等式（`charged - released == active`，域转移需加转入/转出），
  增加责任域追溯、重复退款检测与宿主反例；不降低任何生产常量或守卫。
- **7-A**：把 Store 的 `PROXY_ADD` 准入分支抽为 `prima-user::proxy::store_proxy_add`
  （`service.rs` 实际入口调用同一函数），在宿主上以同一已注册代理跑合法对照与
  三组单变量负例，比较代理槽、owner、根视图与能力计数差量；记录默认 C 客户端与
  Rust 代理的冻结调用链差异。

**证据范围**：仅宿主单元/集成测试与 `cargo check`/`clippy`（按需）。未运行 QEMU、
`cargo xtask`、完整 workspace、`docs.py build/check`、Lean 或 git 提交。**不勾选
7-A/7-C**，不声称组织级独立复核。共享工作树同时含其他成员未提交改动（非本片
owned 文件如 `driver_recovery.rs`、`servicemgr.rs`、`lib.rs`、脚本）；本片只改
下列 owned 文件，聚焦测试在当前树通过，但未做隔离 overlay 或完整 workspace 回归。

## R5 容量真实边界、预留与结算

### 改动文件

| 文件 | 变化 |
|---|---|
| `prima-runtime/src/device/quota.rs` | `IoStats` 增加 `charged_*`/`released_*` 四维累计；`DomainUsage` 记录 `transferred_in/out`；`is_consistent` 校验全局与逐域终态恒等式（含转移调整）与受理=终态+活动；新增 `IoQuotaLedger::leases()` 追溯活动租约责任域；`NetworkQuotaUsage` 增加 `admitted_wire_bytes/admitted_packets`；`NetworkQuota` 增加全局 `admitted_*` 与 `overdrawn` 检测（复制回执二次 completion/release 使 `is_consistent` 失败）；预留/完成/释放/回收只更新一次。**未改任何限额、租约槽或域槽常量。** |
| `prima-user/src/disk_service.rs` | 仅 `disk-test` 夹具的 `check_block` 增加重复结算 `UnknownLease` 断言与终态恒等式/`is_consistent` 断言；既有 `Q7C|block=1` 见证不变。`with_io_quota` 在 `disk-test` 下仍只把每域请求数降为 1，生产构建保持 4096/16 MiB。 |
| `prima-runtime/tests/dg3_capacity_reconciliation.rs`（新） | 4 项宿主反例：生产首个限制点、降额夹具独立、超时隔离可追溯、网络窗口/终态对账与重复退款检测。 |

### 配置、首个限制点、归属与终态

| 资源/配置 | 首个限制点与拒绝原因 | 归属与预留验证 | 终态余额/对账 |
|---|---|---|---|
| 块账本生产常量（每域 16 MiB/4096 请求，全局 64 MiB/16384，64 租约槽） | 第 65 笔先报 `LeaseTableFull`（不锁存）；此时在途 64×4112=263,168 字节/64 请求，域与全局字节/请求额度均有余量；同域与另一域同报 `LeaseTableFull`，**不误记为 `DomainExhausted`** | `IoLease.domain` 快照；`leases()` 列出全部在途项责任域；结算一笔后另一域取得释放槽 | 全部结算后 `charged == released`、活动 0、`settled_disk_bytes = 4112`；`is_consistent` 校验全局/域终态恒等式与活动租约 |
| 块降额夹具（`disk-test`：仅每域请求数=1，其余生产值） | 同域第 2 笔 `DomainExhausted{DiskRequests}`；另一域仍可预留并完成；全局与 63 槽有余量。夹具配置 `!=` 生产配置，不冒充生产首个限制点 | 仅该域被拒；隔离项超时保留在途（未静默退费）且可按域追溯 | 完成/失败/取消/超时/回收后重复完成/失败/取消均 `UnknownLease` 且账目完全不变；域回收只一次 |
| 网络生产常量（每域 1 MiB/4096 报文，全局 4 MiB/16384） | 真实 virtio-net 设备窗口 4 TX 槽 ×1526=6104 线字节 / 4 报文先于配额；4 槽满载时配额仅用 6104/4，第 5 份预留仍通过配额（设备 `Again` 才是首个拒绝） | 线字节/报文占配额，应用字节只记录；`admitted`/`settled`/`released` 分列 | `admitted == in_flight + settled + released`（域与全局）；复制回执二次 `complete`/`release` 触发 `overdrawn`，`is_consistent` 失败 |
| 网络降额夹具（探针/`disk_witness` 每域 76/75 线字节等，严格小于生产） | 域耗尽报 `DomainExhausted{NetWireBytes}`；另一域照常预留并完成；全局不锁存 | 单次所有权由调用方 `Option<NetworkCharge>`/`Sending` 清空保证；账本额外检测二次退款 | 终态逐项核对 `admitted/settled/released` |
| 块队列满与超时 | `disk_service` 既有分类：`classify_submit_error(Again, queue_full=true)` → `DeviceQueueFull`（6）；`Again,false` → `DeviceTimeout`（7）；`LeaseTableFull` → 4；`DomainExhausted` → 1；`GlobalExhausted` → 2；`FailStopped` → 3（宿主测试 `capacity_classes_distinguish_domain_lease_global_queue_and_timeout`） | 准入成功后才进入设备提交分类；拒绝不扣费 | 超时/失败路径 `settle_block(Failed)` 一次；准入失败无租约 |

### QEMU 见证路径与缺口

不新增默认镜像事件。现有专项路径与限制：

- `cargo run -q -p xtask --features disk-test -- test-storage` 的
  `Q7C|block=1` 见证：BETA 连接时对**实际安装的** `disk-test` 账本注入预留，核对
  域请求数拒绝（夹具降为 1）、另一域准入、失败/取消释放与重试；本次加强后同一
  见证还要求重复结算 `UnknownLease` 与终态恒等式成立（`check_block` 返回值）。
  该注入不提交设备；**不能**作为生产首个限制点证据。
- `cargo run -q -p xtask --features net-probe -- test-virtio-net` 的
  `NET|qreject/qbp/qreset/qstale/qsettled/qreleased/qinflight/qconsistent` 见证：
  真实 virtio-net 在降额探针配置下先于提交拒绝、背压不扣费、复位释放一次、
  陈旧票据不重复结算；生产额度不可达，由 `prima-runtime/src/device/net.rs` 宿主
  常量断言与本次 `dg3_capacity_reconciliation` 证明窗口关系。
- 缺口（照实登记）：生产同步块服务只有 1 个在途请求，生产 64 租约槽/4096 请求
  在 QEMU 生产路径不可达，只有宿主账本证明；未新增 QEMU 多域并发块请求或
  真实 NIC 收包配额拒绝夹具。`disk_service` 对 `DomainExhausted`/`GlobalExhausted`/
  `LeaseTableFull`/`FailStopped` 仍统一回 `ctl+20=1`（与先前容量报告登记一致；
  分类只经 `driver-death` 构建的 `ctl+28`），超时/复位终态归类仍归 7-C/7-D 裁决。

### 命令与结果（R5）

| 命令 | 退出/结果 |
|---|---|
| `cargo test -p prima-runtime --lib device::quota --offline` | 0；12 passed |
| `cargo test -p prima-runtime --test dg3_io_quota --test dg3_block_quota_adapter --test dg3_network_quota_adapter --test dg3_capacity_reconciliation --offline` | 0；11+4+6+4 passed（`dg3_capacity_reconciliation` 新增 4 项） |
| `cargo test -p prima-user --features disk-test --lib disk_service --offline` | 0；5 passed（含 `check_block` 夹具与容量分类） |

### 未覆盖/限制（R5）

- `NetworkQuota` 仍为 `Copy` 回执：二次结算由 `overdrawn`+`is_consistent` 检测，
  而非拒绝（无租约表）；生产驱动/内存服务通过每槽 `Option::take` 与 `Sending`
  清空保证单次所有权。未新增 `NetworkQuota::reclaim_domain`（域销毁由调用方逐项
  release；`release_owner`/`drop_client` 详见 `prima-user/src/network.rs`，非本片 owned）。
- 块账本 `is_consistent` 现在对转移后的域计数使用 `transferred_in/out` 调整；
  未新增生产转移 API。
- QEMU 未由本片重跑；lead 需在干净候选重跑 `test-storage`（`disk-test`）与
  `test-virtio-net`（`net-probe`）确认 `Q7C|block=1` 与既有 `NET|` 行无回归。

## 7-A Store 内层独立授权负例

### 改动文件

| 文件 | 变化 |
|---|---|
| `prima-user/src/proxy.rs` | 新增 `StoreProxyAddInput`、`StoreProxyAddOutcome`（含 `status()`：`EACCES`/`ENOSPC`/`EAGAIN`/0）与 `store_proxy_add`：按 `service.rs` 实际入口顺序执行来源/就绪/能力过滤 → `authorize_proxy_add` 内层独立复核 → owner 预留/视图准备/代理表登记；拒绝路径不触碰 `proxy` 表、owner 槽或视图。新增宿主测试 `store_entry_tests::store_entry_negatives_hit_inner_auth_without_state_delta`。 |
| `user/services/src/service.rs` | `SERVICE_SESSION_PROXY_ADD_TAG` 分支改调 `proxy::store_proxy_add`（同一实现），`Filtered` 时丢弃 reply 能力并直接 `continue`（与旧入口过滤等价的 subject+reply 双丢弃）；合法/`Unauthorized`/`PolicyUnavailable`/`Unavailable` 的 owner space 与 ACK 状态码映射保持不变。 |

### 同一已注册代理：合法对照 + 三组单变量负例（宿主）

测试在 `prima-user/src/proxy.rs::store_entry_tests`。固定一个已由管理器注册为
Linux 策略会话的代理 Task，先做合法 `PROXY_ADD` 注册（`Accepted{index=0, owner}`，
准备 Linux 根视图，entry/owner/视图/读取均可核对），随后每次只改一个变量：

| 组 | 单变量改动 | 拒绝层 | 结果 | 状态差量 |
|---|---|---|---|---|
| 合法对照 | 无（固定 Linux、有效 TaskSend 目标=当前应用 cookie） | 通过入口过滤与授权分支 | `Accepted{index=0, owner}`；Linux `/fixture.txt` 与另一域 Native `/README` 读取成功 | 增加 1 代理槽/1 owner/1 根视图；`prepare_calls=1` |
| ① 消息来源 | `from_manager=false`（其余字段完全相同） | Store 入口过滤（不进入授权分支） | `Filtered`，不发送 ACK；subject+reply 两条能力全部丢弃，Store 保留 0 | 代理槽数组、owner、client 会话、根视图、`prepare_calls` 全部不变 |
| ② 固定策略对应值 | `policy=Native`（固定 `proxy_policy=Linux`）及反向 `proxy_policy=Native, policy=Linux` | 通过入口过滤，进入 `authorize_proxy_add` 策略检查 | `Unauthorized`，`status()=EACCES`；subject+reply 均不保留 | 全部状态与 `prepare_calls` 不变 |
| ③ 主体 TaskSend 目标代次 | `target_cookie` 低 32 位 TaskId 相同、generation 过期（`(APP&0xffff_ffff)|((5-1)<<32)`） | 通过入口过滤，进入 `authorize_proxy_add` 目标检查（`target == app_cookie` 与低 32 位均校验） | `Unauthorized`，`status()=EACCES`；能力不保留 | 全部状态与 `prepare_calls` 不变 |
| 合法对照（负例后） | 另一应用/其代理同策略合法注册 | 通过 | `Accepted{index=1, owner!=first}`；先注册 entry 保持不变 | 仅新增 1 槽；两域读取再验成功 |

拒绝期间与之后，Linux 视图 `/fixture.txt` 与另一域 Native 视图 `/README` 均读取成功；
`prepare_calls` 在三个负例中不增加，证明拒绝未创建新根视图或调用策略准备。
能力处理按 `service.rs` 入口分支源码核对：`Filtered` 丢弃 reply+subject 两条
到达能力并 `continue`，`Unauthorized` 丢弃 subject 且 reply 用于 `EACCES` ACK；
宿主测试只验证 `store_proxy_add` 的状态差量，不统计实际 `cap_drop`/`send`
调用（已在测试注释中移除空计数断言）。

### 冻结调用链逐项举证（C 默认客户端 vs Rust 代理）

| 步骤 | 默认 C 客户端 | Rust Linux 代理（代理会话） | Rust 原生探针（自代理） |
|---|---|---|---|
| 会话注册 | `prima_session_register(0)` 发 `PRIMA_SESSION_REGISTER` 给管理器（`libos/linux/c/prima_syscall.c`），管理器转发 `SERVICE_SESSION_ADD_TAG` 至 Store，Store 登记 `sessions.clients` 与 `session_policies` | `Remote::connect/connect_v2` → `open_session` 发 `SERVICE_SESSION_REGISTER_TAG`（`libos/linux/src/linux_store.rs`），同一 Store 会话登记路径 | 同 Rust `Remote::connect` |
| 代理注册 | **不进入**：C 头文件/实现无 `PROXY_REGISTER`/`PROXY_ADD` 发送路径；`prima_bulk_open`/`prima_async_open_tag` 直接以 `store_cookie` 发 bulk/async open | `Remote::register_owner` → `register_proxy`：向管理器发 `SERVICE_SESSION_PROXY_REGISTER_TAG | policy` 与 `[subject, reply]`；`entry.rs` 以创建的应用 Task 能力为 subject（`app != proxy`） | `Remote::connect` + `register_owner(1, self_cap)`：`app == proxy == 自身 Task cookie` |
| 管理器校验与转发 | 无 | `servicemgr.rs`：`scenario.view(source_cookie)==Some(policy)`、有父会话、`subject_cookie!=0`、`reply_cookie==source_cookie`、payload exact；通过后向 Store 发 `SERVICE_SESSION_PROXY_ADD_TAG | policy<<32 | app_id` 与 `[reply, subject]` | 同路径；native 探针的错视图负例在**管理器**被拒（既有 `S7AUTH|caller=native;view=linux;errno=13`），未到达 Store |
| Store 入口 | 不进入代理分支；数据走直接会话 `sessions.client(source_cookie)` + 固定策略视图（v1/v2），无 `proxy` 表/代理槽 | `service.rs` 读 `reply`/`subject` 目标 cookie、应用 Task cookie/process/parent、固定 `session_policies[proxy]` → `store_proxy_add` → `authorize_proxy_add` 校验活会话、固定策略一致且非 legacy、应用 cookie 带 generation、TaskSend 目标完整 cookie 与 app_id 一致；失败 `EACCES` | 同 Store 路径；自代理仍要求 `app_cookie` 带 generation 且目标一致 |

**受限处照实登记**：默认 C 客户端不进入 `SERVICE_SESSION_PROXY_ADD_TAG` 协议，无法
用 C 探针触发 Store 内层策略/代次负例；既有 QEMU `S7AUTH` 见证只覆盖管理器层拒绝。
本片在宿主上执行 `service.rs` 实际调用的同一 `store_proxy_add` 函数并核对状态差量；
实际 Runtime 元数据提取（`send_target_cookie`/`task_cookie`/`task_space`）、
`cap_drop`/ACK 发送与 QEMU 分发只经编译检查，未添加伪造 `PROXY_ADD` 的 QEMU 注入
入口或白名单扩张。若需 QEMU 内层负例，需 lead 在非 owned 的
`user/probes/src/native_probe.rs`/`servicemgr.rs` + `xtask` 增加受控注入（例如在
管理器测试钩子下直接向 Store 发送错误来源/策略/代次消息并断言 `EACCES` 与状态
不变），并重跑 `test-linux-proxy`/`test-abi-isolation`/`test-abi-whitelist`。

### 命令与结果（7-A）

| 命令 | 退出/结果 |
|---|---|
| `cargo test -p prima-user --lib proxy --offline` | 0；9 passed（含新增 `proxy::store_entry_tests::store_entry_negatives_hit_inner_auth_without_state_delta`） |
| `cargo check -p prima-services --offline` | 0；通过 |
| `cargo check -p prima-services --features store-restart,manager-recovery,revoke-probe,disk-test --offline` | 0；通过 |
| `cargo check -p prima-services --features driver-death --offline` | 0；通过（既有 `beta.rs` 未使用变量警告） |
| `cargo test -p prima-user --lib --offline` / `--features disk-test --lib --offline` | 0；93 passed / 93 passed（后续 R3/R4/R6 合入后默认与 feature 均为 93；R5 当时默认 87） |
| `cargo test -p prima-runtime --lib --offline` | 0；109 passed |
| `cargo clippy -p prima-runtime -p prima-user --all-targets --offline -- -D warnings` | 0；通过（修复新增测试两处 clippy：`let_unit_value`、`identity_op`） |
| `rustfmt --edition 2024 --check <5 个 owned 源码文件>` | 0；通过 |

### 未覆盖/限制（7-A）

- 宿主测试调用 `store_proxy_add`（`service.rs` 直接调用），未运行真实 ring3 Store
  消息分发；QEMU 专项未在共享工作树重跑，需 lead 在干净候选复验代理相关专项。
- `store_proxy_add` 的 `Filtered` 分支在 `service.rs` 中仍保留 subject 提取前的
  能力存在性检查；`from_manager/vfs_ready` 过滤已由函数统一执行并在过滤时丢弃
  reply 能力。缺能力消息仍由入口丢弃全部能力。
- 管理器正常路径已先拒绝错视图（`S7AUTH`），Store 内层检查是纵深防御；本片未
  放宽管理器校验或改变任何白名单/策略常量。

## 失败反例与修复（保留记录）

- 新增 `store_entry_tests` 首次断言失败：把代理会话 owner 与应用 OFD owner 误认为
  同一槽（左 2 右 1）；修复为断言两者不同且应用 owner 绑定 `APP_PROCESS`，未改动
  实现语义。
- `dg3_capacity_reconciliation` 首次编译失败：`wire * MAX_TX_BUFFERS as u64 < ...`
  被解析为泛型参数；改为显式括号后通过。其余测试一次通过。

## 共享文件补丁与后续

本片未修改任何共享/他人文件；需 lead 串行处理：

1. **文档/阶段索引**：`docs/authority/implementation-stages.md`、`docs/superpowers/reports/README.md`、
   `docs/catalog.json`、`docs/architecture/catalog.md` 由 docs-review/lead 按本报告登记；
   7-A/7-C 保持 `[ ]`，组织级独立复核未完成。
2. **QEMU/xtask 复验**：干净候选运行
   `cargo run -q -p xtask --features disk-test -- test-storage`、
   `cargo run -q -p xtask --features net-probe -- test-virtio-net`、
   `cargo run -q -p xtask --features linux-proxy-lean -- test-linux-proxy` /
   `test-abi-isolation` / `test-abi-whitelist`；本片未新增默认镜像事件或 xtask 断言。
3. **如需 QEMU 内层 7-A 负例**：需非 owned 的 `servicemgr.rs`/`native_probe.rs`/
   `xtask` 受控注入 + 断言；不在本片白名单扩张内。
4. **7-C 契约差异**：`disk_service` 四类配额错误统一 `ctl+20=1` 与超时终态归类仍待
   docs-review/lead 裁决，本片未改 wire 语义。

## 下一步

- lead 汇总/提交并串行重跑上述 QEMU 专项；docs-review 更新索引与阶段表。
- verifier 可按报告逐项复核判退反例（生产 65 笔 `LeaseTableFull`、降额夹具≠生产、
  重复结算拒绝/超退检测、Store 三组负例状态差量）。

