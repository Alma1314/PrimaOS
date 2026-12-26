---
id: report-7c-capacity-boundaries-device-quota-reconciliation-20261226
kind: report
authority: scoped-implementation-and-validation
status: validated-with-limits
lifecycle: current
updated: 2026-12-26
---

# 7-C 容量边界、真实 virtio-net 设备路径配额与对账

## 结论与范围

本片回答 [阶段 7 缺口审查](2026-12-26-stage7-gap-review.md) 中 7-C 的三个问题：
哪个容量先耗尽（域额度 / 全局 64 租约槽 / 设备队列）、真实收发路径是否按域记账、
跨域转移与异常退出后能否逐项对账。交付的是**账本模型补强 + 宿主反例 + 真实
virtio-net 驱动/探针接线与 QEMU 见证建议**：

- 块账本在宿主上证明：以生产常量运行时，**64 个全局租约槽先于每域字节、每域请求数
  与全局额度耗尽**；即使忽略槽位，每域 16 MiB 字节上限也会在第 4081 笔 4 KiB 请求
  先于 4096 请求上限触发。生产同步块服务只有 1 个在途请求，三类上限都不可达
  （仅 `disk-test` 注额或宿主模型能触发）。
- 网络上线路径以生产常量同样不可达：内存 UDP 服务与 virtio-net 缓冲都远小于
  1 MiB/4096 报文；真实设备先耗尽的是 4 个 TX 缓冲槽（`Error::Again`），与配额拒绝
  （`Error::ResourceExhausted`，ENOSPC）可区分。
- 新增 `NetworkQuota` 应用有效字节记录、释放累计与 `is_consistent` 对账；
  `IoQuotaLedger::is_consistent` 检查租约→域→全局用量守恒与受理=终态+在途。
- `NetDevice` 发送/接收路径接入同一 `NetworkQuota` 准入/结算点（默认禁用）；
  `net_probe` 用真实任务 cookie 作为域，覆盖背压、复位释放与陈旧完成拒绝的配额见证。
- 跨域转移守恒、失败原子、异常退出 `reclaim_domain` 后逐项对账、另一域在耗尽期间
  持续进展均有宿主断言。

**未做**：初版未运行 QEMU；lead 首轮失败后本片在隔离副本复现修复并取得两轮 QEMU
见证（见下节“首轮挂起原因与修复”），最终候选仍待 lead 在干净 worktree 复跑。未改
阶段跟踪表、报告索引或生成目录；**7-C 保持 `[ ]`，组织级独立复核未做**。

## 基线与输入

- 基线提交 `6a35b06dca7fbab22573cc1f5e1191f31d54293f`（工作树开工时已有他人未提交
  改动：`prima-user/src/lib.rs`、`prima-user/src/disk_service.rs`、`user/drivers/src/block.rs`、
  `prima-runtime/src/recovery*`、`arch/x86_64/kernel/src/smp_runtime.rs`、`scripts/*`、
  未跟踪 `lean/Formal/SpaceQuota.lean` 等）。本片不改这些文件。
- 宿主验收在隔离副本 `/tmp/capacity-audit`（`git archive 6a35b06` + 下列 owned 文件
  overlay）与独立 `CARGO_TARGET_DIR=/tmp/capacity-audit-target` 执行；共享树改动未进入
  证据。overlay SHA-256：
  - `prima-runtime/src/device/quota.rs` `63f9608db3ade86a816cb38535aab8b7284c04be823400923ccfde865465eefb`
  - `prima-user/src/network.rs` `dae494f1f40f494b0514dccd7e0bd8273bd6943576e57f2734318387a72f724c`
  - `prima-user/src/net_probe.rs` `3b8e3cee3bb5f5157e98bc4f2b40bc6701035e47d0f8f9c399ca6957141a5805`
  - `user/drivers/src/net.rs` `c5d9b515fce5ec2cf9291760d1214972c4369b01c32379723759e52dc310493c`
- 工具链 `rust-toolchain.toml`（nightly-2026-09-17）；宿主 x86_64；不改 `Cargo.toml`、
  `Cargo.lock`、`protocol.rs`、`xtask/src/main.rs`。
- 前序契约：[7-C 全维度配额](../specs/2026-12-20-7c-quota-full-dimensions.md)、
  [DG-3-4 host 契约](../specs/2026-12-05-dg3-io-quota-host-model.md)、
  [服务适配契约](../specs/2026-12-05-dg3-io-quota-service-adapters.md)。

## 实现内容

| 文件 | 变化 |
|---|---|
| `prima-runtime/src/device/quota.rs` | 新增 `IoQuotaLedger::is_consistent`；`NetworkQuotaUsage` 增加 `settled_payload_bytes`/`released_wire_bytes`/`released_packets`；`NetworkCharge` 增加 `payload_bytes`；新增 `NetworkQuota::reserve_with_payload`、`global_settled_payload`、`global_released`、`is_consistent`；`release` 累计释放量、`complete` 累计应用有效字节（`refund` 为共同退还在途部分）；新增 8 项宿主测试。`IoLease`/租约容量/限额常量均未放宽。 |
| `prima-user/src/network.rs` | 内存 UDP `SENDTO_BEGIN` 改用 `reserve_with_payload(len, len, 1)`（应用字节=数据报长度，只记录）；新增 `network_quota_consistent`；新增 1 项宿主测试（结算应用字节、无接收者/退出释放、完成后 `release_owner` 不二次退费、对账）。默认构造仍禁用配额。 |
| `user/drivers/src/net.rs` | `NetDevice` 增加默认禁用 `NetworkQuota`、归属域与逐 TX 槽预留；新增 `enable_network_quota` 及只读访问器。`send_frame` 先检查空闲缓冲槽（队列/缓冲耗尽 `Again`，不扣费），再原子预留（耗尽 `ResourceExhausted`）；写入/提交/通知失败释放；`wait_tx` 确认完成后结算一次；超时/错误保留到 `reset`/`close` 拆除成功时按释放各退一次；陈旧票据 `InvalidInput` 不改累计量；`recover` 原位重开并保留限额与累计量（见修复节）；`fill_tx_queue` 诊断链不扣费；`receive_frame` 在完成点按同一计量记账，额度不足丢弃该帧返回 `ResourceExhausted` 且不锁存设备失败。新增 2 项宿主测试。 |
| `prima-user/src/net_probe.rs` | 用 `task_cookie(task_id)` 作为真实域；先以 75 字节线额度证明配额先于提交拒绝（零扣费），再恢复正常额度完成原 3 帧收发；输出确定性配额见证行并纳入 `NET|done=1` 条件；现有 `NET|` 输出与 3 帧对端交换不变，无 xtask 改动即可由现有两轮逐字节比较约束。 |

### 容量边界：谁先耗尽与错误区分

单位：块服务每笔 4 KiB 读写计 `4112` 字节、`1` 请求（其余操作 `16` 字节、`1` 请求）。
生产常量 `SERVICE_BLOCK_QUOTA_*=16 MiB/4096、64 MiB/16384`，`MAX_IO_LEASES=64`，
`MAX_IO_DOMAINS=16`：

| 场景 | 结果 | 错误/见证 |
|---|---|---|
| 生产常量、同域或跨域并发 64 笔 | 第 65 笔在**全局租约槽**耗尽 | `IoQuotaError::LeaseTableFull`，不锁存 fail-stop；结算一笔即可恢复；任何域都在同一共享表上被挡 |
| 忽略租约槽，仅看字节/请求 | 每域第 4081 笔 4112 字节超 16 MiB（4080 笔=16,776,960≤16,777,216，4081 笔=16,781,072）→ 先于 4096 请求上限；全局第 16321 笔先于 16384 请求上限 | `DomainExhausted{domain, DiskBytes}` / `GlobalExhausted{DiskBytes}` |
| 每域额度耗尽（如 `disk-test` 把每域请求降为 1 或字节用满） | 仅该域拒绝；另一域持续取得进展；释放后恢复 | `DomainExhausted{domain, dimension}`，不锁存 |
| 全局额度耗尽（边界测试或未来多域） | 锁存 fail-stop，后续全部拒绝；释放不回退 | `GlobalExhausted{dimension}` 后 `FailStopped` |
| 同域超域限且租约表满 | 域检查先于租约槽检查 | `DomainExhausted`；另一域同请求报 `LeaseTableFull` |
| 设备队列/缓冲先耗尽（virtio-net） | 4 个 TX 槽全在途或队列 256 描述符满（`fill_tx_queue` 128 条双描述符链） | `Error::Again`；不产生任何配额扣费；配额满时返回 `Error::ResourceExhausted`（ENOSPC） |
| `disk-test` 注入 | 生产同步块服务仅 1 个在途请求，不注入无法到达上述任一上限 | 既有 `Q7C\|block=1` 注入（不改） |

**契约/常量不一致（登记，不放宽限额）**

1. `SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS=4096`、`GLOBAL_REQUESTS=16384` 与
   `MAX_IO_LEASES=64` 不匹配：生产限额下永远先撞 64 租约槽，请求数上限与全局
   fail-stop 实际不可达。即使租约槽扩到 16384，每域字节上限也会在第 4081 笔先触发，
   4096 请求上限与全局 16384 请求上限仍不可达。
2. `disk_service` 的 `quota_error_reply` 对 `DomainExhausted`/`GlobalExhausted`/
   `LeaseTableFull`/`FailStopped` 统一写 `ctl+20 = 1`，客户端无法区分局部限额、
   全局停机与账本容量故障（`prima-user/src/disk_service.rs` 非本片 owned）。
3. 块服务设备超时/复位后的终态：`disk_service` 目前对任何 `result.is_err()` 调
   `settle_block(Failed)`（显式向客户端回失败）；契约 §4 写“复位/无完成点不静默退费
   （由拆除/域回收路径）”。服务没有静默退费，但终态归类是否应为 `Cancelled`/回收
   需 7-C/7-D 裁决；本片未改该文件。
4. 生产网络常量（在途 1 MiB/4096 报文、全局 4 MiB/16384 报文）对当前两类路径都
   不可达：内存服务受客户端/套接字/队列/64 字节数据报限制；virtio-net 在途最多
   4×1526=6104 线字节、4 报文 < 每域 1 MiB/4096；全局更远。生产网络额度实际不约束
   任何现有路径，只有探针降额能触发。

**给 lead 的精确建议（任选其一，需契约/共享文件改动，由 lead 决定）**

- 块容量（A，推荐，最小）：把块服务生产常量或 `IoQuotaLedger` 容量对齐为同一口径。
  若维持 64 槽：把 `SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS` 调为 64、字节口径同时
  调为 `64*4112=263_168`（全局请求 64 或 ≤槽数），并在规格 §1/§4 写明“租约槽是
  生产在途并发硬上限”；块服务把 `LeaseTableFull`/`DomainTableFull` 映射为可重试
  `ENOSPC`/`BUSY`。若必须保留 4096/16384：`MAX_IO_LEASES` 至少 16384（`Option<IoLease>`
  约 64 字节/槽，静态区从约 4 KiB 增至约 1 MiB，需重新核算 BETA 服务段/帧预算），
  并把每域字节改为至少 `4096*4112=16_842_752`、全局字节至少 `16384*4112=67_371_008`
  才能让请求维度可达。
- 块错误区分：现状 `ctl+20=1` 不区分四类配额错误；与 driver-death 轨道对齐后，
  分类由其在 `prima-user/src/driver_recovery.rs` 的 `CapacityClass` 落地（仅其构建写
  本地控制页 `ctl+28`，不改 `ctl+20/24`、无需新 `protocol.rs` 常量）。本片撤回此前
  `ctl+20` 分码 2/3/4 的建议，避免重复实现；块服务若将来对默认客户端公开分类，
  应复用该分类语义。
- 网络容量：保留现值为文档化“聚合上限”并注明当前路径不可达；若要求真实路径可
  触发，应把每域在途上限对齐设备并发（例如 ≤ TX/RX 缓冲槽×最大帧）或等未来多队列/
  多客户端栈后再冻结；不得通过放宽校验来制造通过。

### 真实 virtio-net 路径的计量与对账

- 单位（真实设备）：线字节 = 12 字节 virtio-net 头 + 以太网帧长；应用字节 = 帧长
  （只记录不占配额；当前 L2 探针无 L4 负载拆解，未声称 12 字节测试模式为应用负载）；
  报文 = 1。发送在 `send_frame` 找槽后、写 DMA/通知前预留；完成在 `wait_tx` 收尾
  后结算；写入/提交/通知失败释放；超时/错误保留至 `reset` 或成功 `close/recover`
  各释放一次；`reset` 仅在成功后再释放在途；`close` 只有在 `dma::release` 返回 Ok
  且此前持有窗口时才释放（未确认停止则保留隔离，与 7-F 拆除语义一致）；`recover`
  携带释放后的同一配额状态与限额；陈旧票据/重复结算为空操作。
- 接收在 `receive_inner` 完成点计量（帧长此前未知，设备预投递缓冲本身不占在途）；
  额度不足时丢弃该帧（缓冲已重投）并返回 `ResourceExhausted`，不置 `failed`。
- 异常退出/拆除后对账：`released + settled + in_flight` 逐项可加总；`is_consistent`
  检查全局在途=各域之和；驱动每个 TX 槽的 `Option<NetworkCharge>` 保证单次取走，
  陈旧等待不触碰配额。

## 命令与结果

原始输出留在 `/tmp/capacity_audit_*.log`（不入库）。均在隔离副本 `/tmp/capacity-audit`
运行。

| 命令 | 退出/结果 | 证据范围 |
|---|---|---|
| `cargo test --offline -p prima-runtime --lib device::quota` | 退出 0：8 passed / 0 failed（新增 8 项） | host 账本模型 |
| `cargo test --offline -p prima-runtime` | 退出 0：lib 95、4 个集成套件 4+11+6+8+9 全通过 | host 回归（含既有 `dg3_*` 配额适配套件） |
| `cargo test --offline -p prima-user --lib` | 退出 0：47 passed（含新增网络对账 1 项） | host 服务 |
| `cargo test --offline -p prima-user --features disk-test --lib` | 退出 0：49 passed | host 服务（disk-test 特性） |
| `cargo test --offline -p prima-drivers` | 退出 0：5 passed（dma 3 + 新增 net 2） | host 驱动辅助逻辑 |
| `cargo clippy --offline -p prima-runtime -p prima-user -p prima-drivers --all-targets -- -D warnings` | 退出 0 | 静态 |
| `cargo clippy --offline -p prima-user --features net-probe --lib -- -D warnings` | 退出 0 | 静态（net-probe 特性） |
| `cargo check --offline -p prima-services --features net-probe --target x86_64-unknown-none` | 退出 0（仅既有 unused dependency 警告） | 裸机编译检查 |
| `cargo fmt --all -- --check`（隔离副本） | 退出 0 | 格式 |

宿主新增反例覆盖：生产常量下 64 槽先耗尽/第 65 笔 `LeaseTableFull` 不锁存且结算后
恢复、跨域同表共享；字节先于请求上限的常量算术与域先于槽的检查顺序；域耗尽隔离
且另一域连续完成、请求维独立耗尽与零扣费；多维转移失败原子（报文维不足）与成功
守恒、转移后按接收域回收且二次结算 `UnknownLease`；异常退出逐项核对
admitted/completed/failed/cancelled/abandoned、settled、在途归零、二次退费拒绝、
两域恢复；审计能识别人为破坏的全局/域用量与终态统计；`NetworkQuota` 应用字节、
释放/结算分离、全局不锁存、报文独立、损坏检测；网络生产常量与设备在途容量关系；
驱动槽结算/释放各一次与预留失败零扣费。

### QEMU 验证命令与见证行（已由 lead 接入断言；修复后隔离副本两轮通过）

命令（基线 + 本片 4 个 overlay 文件；需允许本地 socket 的环境）：

```sh
cargo run -q -p xtask --features net-probe -- test-virtio-net
```

预期两轮逐字节一致的 `NET|` 行：既有 `probe=1`、`id=1af4:1041`、`queue=256`、
`mac=525400123456`、`tx=2;len=64`、`rx=2;len=64`、`bp=1;n=128`、`reset=1`、
`reopened=1`、`stale=1;reclaimed=1`、`link=1`、`done=1` 不变，新增：

```text
NET|qreject=1;qbp=1;qreset=1;qstale=1
NET|qsettled=380,320,5
NET|qreleased=76,1
NET|qinflight=0,0
NET|qconsistent=1
```

现有 `xtask/src/qemu.rs::test_virtio_net` 的 `expected` 列表已由 lead 在 `f61d479`
追加上述 5 行（本片不改 xtask），两轮 `NET|` 行另做逐字节比较。若 `qreject=0` 且
`done=0`，首查任务 cookie 是否为 0。

## 2026-12-26 QEMU 首轮挂起原因与修复（保留失败）

lead 在隔离 worktree（基线 `40279f9`，已含本片 4 文件与 xtask 新断言）串行运行
`cargo run -q -p xtask --features net-probe -- test-virtio-net`，第一轮 30 秒超时
（日志 `/tmp/lead-capq.log`）：串口只到 `NET|probe=1`、`NET|id=1af4:1041`、
`NET|queue=256`、`NET|mac=525400123456`，无后续 `NET|` 行。不是报告原先猜测的
cookie=0（`qreject=0`）路径，而是在 `recover(runtime)` 调用处挂起。

- **复现与定位**：在隔离副本 `/tmp/capq`（`git archive 40279f9`）实跑 QEMU，
  逐点串口诊断显示执行到 `NET|d8=0`（即将调用 `device.recover(runtime)`）后
  既无返回也无错误行。根因是栈预算：加入 `NetworkQuota`（2184 字节）与逐槽
  `NetworkCharge` 后 `NetDevice` 由约 2.3 KiB 增大到 4656 字节（宿主
  `core::mem::size_of` 实测），`recover(mut self) -> Result<Self>` 通过返回值/局部
  再产生第二份 4.6 KiB 级对象，超出 BETA 服务 4 页（16 KiB）栈预算，触发栈溢出
  后无串口输出的静默挂起。
- **修复**：`user/drivers/src/net.rs` 将 `recover` 改为原位
  `recover(&mut self, rt: &Rt) -> Result<()>`：先成功拆除/释放配额（`release`），
  把实例重置为与 `open` 相同的未初始化状态（保留 MMIO/DMA 基址、配额限额与累计
  计数；在途预留已由拆除退费），再调用既有 `initialize`，MAC 不符返回
  `InvalidResponse`。`prima-user/src/net_probe.rs` 改为 `device.recover(runtime)`，
  不再返回第二个 `NetDevice`。未改限额/账本槽/xtask/共享文件。
- **修复后验收**（隔离副本 `/tmp/capq`，`git archive 40279f9` + 修复后的 2 个
  owned 文件；日志 `/tmp/capq_run4.log`）：
  `PATH=/usr/lib/llvm-18/bin:$PATH cargo run -q -p xtask --features net-probe -- test-virtio-net`
  退出 0，`PASS virtio-net run=1`、`PASS virtio-net run=2`；xtask 断言包含
  `NET|qreject=1;qbp=1;qreset=1;qstale=1`、`NET|qsettled=380,320,5`、
  `NET|qreleased=76,1`、`NET|qinflight=0,0`、`NET|qconsistent=1` 且两轮 NET 行
  逐字节一致。宿主复验：`cargo test -p prima-drivers`（5 passed）、
  `cargo test -p prima-user --lib`（47 passed）、clippy `-D warnings`（含
  `net-probe` 特性）、裸机 `cargo check -p prima-services --features net-probe
  --target x86_64-unknown-none`、`cargo fmt --all -- --check` 均退出 0。
- 修复后 overlay SHA-256：`user/drivers/src/net.rs`
  `2dfedc0bd70907ac5c80d5a7f3b058bd5e2fd5683a45236196a64df2258fd096`；
  `prima-user/src/net_probe.rs`
  `f7851f8391ace272c089a795c5b5c31cddbb37a941bdad518d1053761dc71f34`；
  `prima-runtime/src/device/quota.rs` 与 `prima-user/src/network.rs` 不变（哈希同上）。

## 失败、反例与限制

- 首轮 QEMU 挂起已定位并修复（见上节）；修复后两轮通过。该失败保留不删除；最终
  candidate 仍须由 lead 在干净 worktree 重跑确认。
- perf/栈余量未测：`NetDevice` 现约 4.6 KiB，原位 `recover` 消除了额外返回副本，
  但若后续再向 `NetDevice` 增加大字段需重新核对 4 页 BETA 栈预算。
- `net_probe` 只覆盖单域（真实任务 cookie）；多域隔离、另一域在耗尽期间进展仅在
  host 模型与 `NetworkQuota` 单元测试中验证，QEMU 未注入第二域。
- 真实设备 RX 配额拒绝（丢弃帧 + `ResourceExhausted`）只在代码路径与模型测试中
  覆盖，QEMU 未降额触发；`net_probe` 只覆盖正常收发计量。
- `NetworkCharge` 为 `Copy` 回执，`NetworkQuota` 无租约表：同一回执被复制后重复
  `complete`/`release` 不会被账本检测（与 `IoLease` 的 `UnknownLease` 不同）。驱动
  通过每槽 `Option::take`、内存服务通过 `Sending` 清空保证单次所有权；此为接口
  限制，记于此。
- 块账本仍只有 `IoQuotaLedger` 的 `transfer_lease` host 验证；生产块/网络服务不提供
  中途转移 API，`NetworkQuota`/`SpaceQuota` 无转移。块生产常量与请求维度不一致、
  `disk_service` 错误码不区分、超时终态归类见上文“登记与建议”，未在本片修改。
- `IoQuotaLedger::is_consistent` 不检查域级终态等式（转移后受理统计留在原域），只
  检查全局受理=终态+活动与逐维用量守恒；域槽复用会重置旧域统计（既有契约）。
- 组织级独立复核未做；未更新 `implementation-stages.md`、报告 README、生成目录或
  catalog；未提交。

## 阶段/profile 影响

- 7-C 退出勾选保持 `[ ]`；本片不勾选任何阶段条目，不平调白名单/限额/守卫。
- 报告索引、阶段跟踪表、`docs/catalog.json` 与 `docs/architecture/catalog.md` 由 lead
  在汇总时更新（本片不写这些共享文件）。
- 默认行为不变：`NetDevice::open` 与 `Network::new()` 默认仍不启用配额，默认镜像
  不含 `net-probe`；新增字段与方法仅在显式启用时生效。

## 后继关系

补强 [7-C 收口报告](2026-12-20-7c-quota-completion.md) 与
[7-F 设备报告](2026-12-22-stage7-7f-devices-iommu-persistence.md) 的设备路径，
回应 [阶段 7 缺口审查](2026-12-26-stage7-gap-review.md#性能容量与模型边界)；
QEMU 结果与块常量/错误码裁决落地后，应更新
[7-C 全维度规格](../specs/2026-12-20-7c-quota-full-dimensions.md) 的容量与限制段并
重跑相关矩阵。
