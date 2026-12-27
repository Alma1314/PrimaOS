---
id: report-driver-task-death-recovery-20261226
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: historical
updated: 2026-12-27
---

# 7-G / 7-F：驱动任务在途 I/O 死亡、安全停止与迟到完成拒绝（宿主与 QEMU）

## 结论与范围

12-27 的独立任务接管见文末。下述旧版管理器直接读盘结论仅适用于原基线。

本片按[缺口审查](2026-12-26-stage7-gap-review.md)优先联合验收场景第一行和
[驱动任务死亡契约](../specs/2026-12-26-driver-task-death-recovery.md) 交付：
冻结注入点 `after_submit_before_harvest` 与身份记录；`driver-death` feature 门控的
BETA 在途读自毁探针与接管 helper（真实 QEMU q35 + intel-iommu + virtio-blk 路径
接线已就绪；lead 已串行运行两轮并通过，见文末记录）；盘侧容量边界分类与 host
反例。默认镜像与既有冻结事件不变；未放宽任何配额、预算、白名单或守卫。

本片是宿主证据与实现记录，不是组织级独立复核，**不勾选 7-F/7-G**，不改变阶段
跟踪、profile 或 CI 门禁。

## 基线与输入

- 基线提交 `6a35b06`（开工时 `git status --short` 干净）。
- 验收时共享工作树被其他轨道未提交改动污染（`prima-user/src/lib.rs`、
  `prima-runtime/src/device/quota.rs`、`user/drivers/src/net.rs`、`prima-user/src/network.rs`、
  `scripts/*`、`lean/Formal/SpaceQuota.lean` 等），故宿主验收在隔离副本
  `/tmp/driver-death` 执行：`git archive 6a35b06` 的 sha256 为
  `5a0c40f7c807484aed8fdb109b44162a83b6f317fbd8449370d958d61dfc3b97`。
- 隔离副本仅叠加本轨道 owned 文件（sha256）：
  - `user/drivers/src/block.rs` `d0d449116cb372d0ca2070e848011cebcf730c74035ead39891a4b91a484b875`
  - `prima-user/src/driver_recovery.rs` `038f0293b0a7d676672ca946322648ed2841a614eadcdfb9951d512a556b3e85`
  - `prima-user/src/disk_service.rs` `4f1d50082b464b2eb1c526445328ebc272e1d81fba7b4f3520c7c61e18cde3b7`
  - `user/services/src/beta.rs` `5e619a42af4d30a6ff84cc1bb969f631a55aa2b2f58a11036a6535f6e7fa8901`
- 隔离副本内的临时接线补丁（与共享树合入内容一致）：`prima-user/Cargo.toml`
  `driver-death = ["dep:prima-drivers"]`、`user/services/Cargo.toml`
  `driver-death = ["prima-user/driver-death"]`、`prima-user/src/lib.rs`
  `#[cfg(any(test, feature = "driver-death"))] pub mod driver_recovery;`。原始日志仅在
  `/tmp/driver-death-*.log`，不入库。
- 工具链为仓库固定 nightly；验收命令均带 `CARGO_NET_OFFLINE=true --offline`。

## 实现内容

| 路径 | 内容 |
|---|---|
| `prima-user/src/driver_recovery.rs`（新） | 纯逻辑：`DriverDeathInjection`/`DriverInstance`/`InFlightRequest`/`RequestIdentity`（请求身份、任务代次、BDF/DID、配额域、审计序号）；`armed_payload`/`decode_armed`（本地 tag `0xDD01`）；`ReuseGate`/`StopProof`（停止确认+上下文/IOTLB 失效确认+新 epoch/不同完整 cookie 才允许绑定/提交）；`CompletionGate`（旧实例/旧队列代次/未知头/重复完成拒绝）；`classify_request`（旧代次/错发送者/跳号序号）；`CapacityClass`/`classify_admission`/`classify_submit_error`。feature 门控：BETA `run`（`open_bound(0x20)` → `arm_read(block=1)` 不收割 → `DRVDEATH\|bind=1`/`armed=1` → ARMED → `task_destroy(self_cap)` 自毁）与管理器 `takeover`（有界等死亡、`open_bound` 遇 `Again` 保留重试、复位确认、块 0 全页模式校验、旧代次完成拒绝、关闭）。 |
| `user/drivers/src/block.rs` | 新增 `PendingRead`、`arm_read`（提交+notify 不轮询，状态 `0xff`）、`reset_confirmed()`（`device_status=0` 读回 0 的确认）、`queue_full()`、`queue_generation()`；`transfer` 拆分借用并记录队满，行为不变。 |
| `prima-user/src/disk_service.rs` | `driver-death` 下把准入失败类别与设备失败类别（队满/超时/错误）写入本地控制页 `ctl+28`；新增旧代次与重放序号拒绝单测；既有 `ctl+20`/`ctl+24` 协议不变。 |
| `user/services/src/beta.rs` | `#[cfg(feature = "driver-death")] prima_user::driver_recovery::run(&runtime, self_cap_raw, send_cap_raw, peer_raw);`（握手前）。 |
| `docs/superpowers/specs/2026-12-26-driver-task-death-recovery.md` | 冻结注入点、身份记录、完成点与门控、盘侧容量边界、见证与限制。 |

共享文件精确补丁（由 lead/supervisor-takeover 合入）：`prima-user/Cargo.toml`
`driver-death = ["dep:prima-drivers"]`；`user/services/Cargo.toml`
`driver-death = ["prima-user/driver-death"]`；`xtask/Cargo.toml`
`driver-death = ["prima-services/driver-death"]`；`prima-user/src/lib.rs`
`#[cfg(any(test, feature = "driver-death"))] pub mod driver_recovery;`；
`xtask/src/main.rs`/`qemu.rs` 的 `test-driver-death` 命令（q35 + intel-iommu + blk0
`addr=04.0,iommu_platform=on`，两轮，校验退出码与 `DRVDEATH|` 9 行严格按序：
`probe=1`、`bind=1`、`armed=1`、`died=1`、`rebind=1`、`reset=1`、`read=1`、`late=1`、
`done=1`，两轮一致）。BETA 镜像不需要 `disk-store`/`disk-test` 或新 image kind。
截至本报告，lead 已合入 Cargo/xtask 接线，supervisor-takeover 已加 `lib.rs` 行。

## 命令与结果

| 命令/输入 | 本次实跑 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| 隔离副本 `cargo test -p prima-user --offline` | 实跑 | 退出 0；54 passed / 0 failed（含 `driver_recovery` 8 项：身份/注入、旧代次回复、复用门、迟到完成、64 租约槽先耗尽、夹具域额度、全局 fail-stop、设备队列 vs 超时） | host |
| 隔离副本 `cargo test -p prima-user --features disk-test --offline` | 实跑 | 退出 0；57 passed / 0 failed（含 `disk_service::tests::stale_generation_request_is_rejected_without_advancing_sequence`） | host |
| 隔离副本 `cargo test -p prima-drivers --offline` | 实跑 | 退出 0；3 passed / 0 failed | host |
| 隔离副本 `cargo check -p prima-user --features driver-death --offline` | 实跑 | 退出 0；探针代码编译通过（仅现有未使用依赖 manifest 警告） | host/静态 |
| 隔离副本 `cargo clippy -p prima-user -p prima-drivers --offline -- -D warnings` | 实跑 | 退出 0 | host/静态 |
| 隔离副本 `cargo clippy -p prima-user --features driver-death --offline -- -D warnings` | 实跑 | 退出 0 | host/静态 |
| `rustfmt --edition 2024 --check` 四个 owned 文件 | 实跑 | 退出 0 | 静态 |
| `python3 scripts/docs.py self-test` | 实跑 | 退出 0（见日志 `/tmp/driver-death-docs-selftest.log`） | 文档 |
| `cargo run -p xtask --features driver-death -- test-driver-death` | 本轨道未运行；lead 后续实跑 | 见文末 lead 验收：退出 0，两轮 PASS | QEMU |
| 完整 workspace、`cargo xtask lint`、`docs.py build/check` | 未运行 | 由 lead 串行执行；共享工作树含其他轨道未提交改动 | host/文档 |

## 失败、反例与修复

1. `driver_recovery.rs` 初版把 `classify_request` 写成 `const fn`，其中
   `checked_add`/`PartialEq` 触发 E0658；改为普通 `fn` 后编译通过。
2. `block.rs` 拆分 `queue` 借用后轮询循环引用未定义 `queue`（E0425）；在 notify
   后重新取 `self.queue.as_mut()` 修复，`prima-drivers` 3 项恢复通过。
3. clippy `needless_bool_assign`（`stop` 确认分支）；改为 `self.reset_confirmed =
   result.is_ok()` 并重跑 clippy 与全部宿主测试通过。
4. 容量结论反例记录：生产限额下 64 个租约槽先于 4096 域请求额度耗尽
   （`LeaseTableFull`，类别 4），`DomainExhausted` 仅由 `disk-test` 夹具限额 1
   观察；未为观察域额度而放宽限额。

## 未运行与限制

- **本轨道未自行运行 QEMU**；BETA 自毁后管理器接管的 servicemgr 接线由
  supervisor-takeover 轨道完成；lead 串行结果见文末（两轮 PASS）。
- 未运行完整 workspace、`cargo xtask lint`、`docs.py build/check`、真实 CI；未取
  组织级独立复核。
- Virtio used 元素不含软件代次/票据：硬件迟到完成的可辨别性来自内核 IOMMU 上下文/
  IOTLB 失效确认（旧绑定只在确认后释放）与新 DMA 页模式校验，不是设备报告的
  代次；单 DRHD/q35、单域；不覆盖真实总线在途写排空、跨 CPU 同时撤销重绑、
  MSI/IRQ 重映射、多驱动同时死亡或整机断电。
- DID 槽位可在失效确认后复用，故新实例判据是 `(epoch, 完整 cookie)` 与内核释放
  证据，不是 DID 不同；QEMU 中接管方为管理器自身（boot 服务映像任务），避免新
  Task id 预算。
- 隔离副本验证不代表共享树最终候选通过；合入后须在干净候选复跑 host 与 QEMU
  矩阵。
- 探针失败路径限制：若 BETA 在 `open_bound`/`arm_read` 失败后仍未发出 ARMED 即自毁，
  管理器保持常规等待直到超时（无自动降级收尾）；失败诊断仅输出 `DRVDEATHDIAG|...`。
  后继可加“BETA 死亡但未 ARMED”的轮询检测或显式失败消息，本片未实现。

## lead 串行 QEMU 验收（2026-12-26）

在 `4aebe90` 派生隔离 worktree（`/tmp/lead-capq`，独立 target 与 LLVM 18 PATH）执行：

```sh
cargo run -q -p xtask --features driver-death -- test-driver-death
```

退出 0；输出 `PASS driver-death run=1`、`PASS driver-death run=2`。两轮
`DRVDEATH|` 9 行严格按序且一致（`probe=1, bind=1, armed=1, died=1, rebind=1,
reset=1, read=1, late=1, done=1`），无 panic/超时。构建期观察到 `beta.rs` 的
unreachable/unused 警告（feature 分支自毁后代码不可达，不影响默认或本测试构建）。
证据仍限单 DRHD/q35、单域、单驱动死亡；不勾选 7-F/7-G。

## 阶段/profile 影响

不更新 `docs/authority/implementation-stages.md` 勾选（7-F/7-G 保持 `[ ]`），不改变
profile、白名单或 CI 门禁。若出现未确认停止即释放、旧实例继续提交、迟到完成命中
新请求或无关域停滞，立即重审本契约与对应子轨并保留前次失败。

## 2026-12-27 独立驱动任务接管复测

基于 `10378f1` 及工作区未提交的接管改动。旧 BETA 在提交后、收割前自毁。
管理器创建独立 worker，验证其 cookie 同时区别于旧实例与管理器。worker 先完成
BDF 绑定和设备状态读回。管理器核对五个旧页地址与隔离页报告，监督者许可并绑定
新代次后才发送 ACTIVATE。新任务创建队列、读回已知块并关闭设备。管理器要求五个
新 DMA 页非零、互异且与旧页不重叠，队列代次非零，监督者接受 Ready 才输出成功。

### 失败和修复

- 初次复测在隔离页诊断后达到 60 秒。仅增加 worker 栈未解决，已恢复原栈配置。
  终态忙等改为阻塞接收后管理器能收齐消息，但出现 done 后仍超时。旧 BETA 未完成
  常规注册，专用探针改在监督者终态判定和诊断输出后通过 QEMU 调试端口退出。
  继续检查退出码、九条 DRVDEATH 和三条 DRVTAKEOVER 有序记录及新旧 cookie。
  不据此认定默认启动流程或客户端重连通过。
- 原双域 IOMMU 镜像在 reclaimed 后超时。将隔离页数组限制在 driver-death
  构建仍未解决。仅将 iommu-probe 的 BETA 栈从 4 页调整至 8 页，保留原超时和读回判据。
- 根 lint 首轮发现 Linux 恢复测试冗余转换与查表，次轮发现常量断言。已改为直接掩码、
  contains_key 和编译期 DMA 容量检查。恢复客户端宿主测试 10 项通过。

### 证据限制

失效依据为旧任务消失和内核接受同 BDF 重绑，未分别读取硬件确认寄存器。
本配置保留旧页能力并登记双向 DMA 隔离页，故新队列不使用旧页，但不能由此证明旧 IOVA
不可达或所有隔离资源最终释放。迟到完成使用旧身份构造，未调度真实硬件迟到写入。
QEMU 旧日志有 VT-d 权限错误，未归因。worker 在测试读回后关闭设备，未恢复长期服务。
跨核撤销重叠、动态应用原请求续行和反复接管后的容量仍需联合取证。7-D/F/G 不勾选。

### 本轮命令与结果

本地 x86_64，PATH 前置 /usr/lib/llvm-18/bin，PRIMA_LINUX_ELF=/usr/bin/busybox。
下列命令最终均退出 0。

- `cargo run -q -p xtask --features driver-death -- test-driver-death` 两轮通过，独立 worker 接管。BETA 特性构建仍有不可达语句与未使用变量警告。
- `cargo run -q -p xtask --features iommu-probe -- test-iommu` 双域两轮通过。未测量栈峰值，无法仅由复测确认此前超时根因。
- `cargo test -p prima-user --features driver-death` 74 项，`cargo test -p prima-drivers --lib` 6 项，`cargo test -p prima-linux --test recovery_client` 10 项。
- `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml`、`cargo xtask lint`、`python3 scripts/check_workspaces.py`。本轮未重跑完整 BIOS 套件，启动证据限上述专项。

## 01dcd06 接管、读回与五段结算复核

本次补充前述独立 worker 正常路径。原任务把五个旧段的派生能力交给管理器，管理器保留销毁权，只向 worker 转交 Derive 和读写映射权限。worker 从委托发送能力取得管理器完整 cookie，接收启动、隔离页和激活指令均核对代次。确认与绑定完成后依次校验块 1、0、1、0，关闭设备并注销五个隔离登记。管理器注销第一段的额外登记，再按段销毁和 drop。内核在 CPU 映射或 DMA 登记仍存在时拒绝销毁。

- `cargo run -q -p xtask --features driver-death -- test-driver-death` 最终两轮退出 0。首次遇制品锁冲突退出 1，串行复测。原九条事件与 `spawn`、`permit`、`bound`、`reclaimed=5` 按统一顺序检查，回收必须先于 done。BETA 专用构建仍有不可达代码和未使用变量警告。
- `cargo test -p prima-user --features driver-death` 退出 0，79 项通过。回收测试逐次中断一次注销、五次销毁及五次 drop，验证显式重入时不重复已成功的步骤。另测任务查询、管理器槽复用、冻结时钟及绑定拒绝后的终态。
- 限制为单次在途读、一次换代和成功清理。实际 worker 已关闭设备才发送 Done。管理器调用 Ready 后退出探针，不能推断后续服务能力。未验证失败路径自动续做、真实迟到 DMA 写入或应用持续执行。契约接线差异与签署判据见[九轨复审](2026-12-26-stage7-gap-review.md#本轮接管改动的复审边界)。
