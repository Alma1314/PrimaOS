---
id: report-stage7-1-r2-h1-h2-remediation-20261227
kind: report
authority: scoped-implementation-and-validation
status: prepared-for-review
lifecycle: historical
updated: 2026-12-27
---

# 7.1-R R2 H1/H2 针对性整改：锁外 TLB 确认与配额快速路径（宿主验证，QEMU 待 lead）

## 结论与范围

本片按 lead 授权，在 `abd98f8` 之后对 R2 报告登记的两个共享文件热点做**针对性整改**：
H1（持 `BOOTSTRAP_STATE` 锁等待跨核 TLB 确认及 `dev_mmio_unmap` 同区间双确认）与
H2（选任务路径经 `quota::smp::eligible` 反复取 bootstrap 锁）。授权范围仅
`arch/x86_64/kernel/src/bootstrap.rs` 与 `arch/x86_64/kernel/src/quota.rs`；**未改
`syscall.rs`**（该文件正按 R7 clone 迁移由他人串行处理），保持零 `unsafe`、锁顺序
记录、失败/超时语义不变，并补宿主测试。R6 的 `send_call` 锁合并只给精确补丁文本
（见附录），未合入。

**结论边界**：只运行隔离副本的 Rust 宿主测试、编译检查与 rustfmt；**没有运行 QEMU、
`cargo xtask`、完整 workspace、lint、`docs.py build/check` 或提交**。**R2 保持开放**，
门槛未冻结，不勾选阶段 7/7.1 或九轨；组织级独立复核未做。

## 基线与输入

- 代码基线 `abd98f8`（R2/R6 初片提交）；报告/规格已由 lead 在 `dd77838` 登记。共享
  工作树同时含他人未提交改动（`syscall.rs`、`libos/linux/**`、`prima-abi`），不属于本片。
- 隔离副本 `/tmp/perf-stage7-1-iso2` = `git archive abd98f8` + 本片 overlay：
  `bootstrap.rs` sha256 `9660d57b9a317952adbd0083042f3f6713b3094b0f6f804e83718af6bc295a21`、
  `quota.rs` sha256 `91aab9d6ca71ee640cf60bde9c730b7dd8278ccca0445ac782e048313669a660`。
  公共构建缓存 `CARGO_TARGET_DIR=/tmp/perf-iso-target*`。
- 上位：[R2 报告](2026-12-27-stage7-1-r2-smp-contention-review.md) H1/H2、
  [状态分区设计](../specs/2026-11-27-stage7-smp-state-partition.md) §5.3–§6、
  [7-B 报告](2026-12-20-stage7-7b-smp-runtime.md)、
  [R3/R4/R6 接管报告](2026-12-27-stage7-r3-r4-r6-takeover.md)（首次 TLB 超时未定根因）。

## H1：BOOTSTRAP_STATE 锁外确认跨核 TLB 失效

### 问题复核

`BootstrapState` 方法在全局 `BOOTSTRAP_STATE.with_mut` 闭包内（关中断持全局单锁）逐次
等待远端 TLB 确认：`shootdown_range`（dev_mmio_map、memseg_map、memseg_protect、
vspace_access_enable、dev_mmio_unmap）与 `unmap_leaf_confirmed`（task_destroy_self、
teardown_vspace、memseg_unmap、dev_mmio_unmap、exec_teardown）。其中 teardown/unmap
循环按页各发一批并等待；`dev_mmio_unmap` 在逐页确认后又对整区间再发一次
`shootdown_range`（重复确认）。确认者只跑锁无关 `tlb::service_pending`，故不死锁，但
整段 IPI 往返内其它 CPU 的 IPC/授权/状态查询都卡在同一把 bootstrap 锁上。

### 整改设计（`bootstrap.rs`）

- 新增 `mod deferred_tlb`（按 CPU 的延后域；`MAX_CPUS=4`）：`ACTIVE[cpu]` 原子标志 +
  `PENDING[cpu]`（普通范围列表最多 32 条、至多一个 mutation）。
  `Mutation` 持有 `MutationGuard`（来自 `tlb::begin_mutation`）、根、目标掩码、已清叶
  的确认区间列表（相邻区间合并，最多 32 条）与待释放表帧（`MAX_TABLE_FRAMES+4`）。
- 全局包装函数改经 `with_state_deferred(pre_root, closure)`：
  1. `deferred_tlb::begin(cpu, pre_root)`：必要时**在取 `BOOTSTRAP_STATE` 锁之前**取得
     该根的 mutation guard（`SERIAL` 等待不发生在 bootstrap 锁内；等待循环仍
     `service_pending`，不会与他核互等）；
  2. `BOOTSTRAP_STATE.with_mut` 内方法通过 `unmap_leaf_confirmed`（新增
     `FreedRelease::{Immediate,CpuDeferred}`，5 处调用点随改）或
     `tlb_shootdown_or_defer` 只执行清叶并登记确认区间/表帧/范围；
  3. 释放锁后 `deferred_tlb::finish(cpu)` 在锁外按记录顺序完成确认（区间 >256 页按
     `tlb::MAX_RANGE_PAGES` 分块）、再按原 kind 释放表帧（立即归还或
     `sched::defer_table_frame`）、释放 mutation guard，然后执行延后的范围 shootdown。
- 锁顺序（写入注释）：`tlb SERIAL/MUTATION_ROOT`（取锁前，或懒取/多根回退时在锁内）
  → `BOOTSTRAP_STATE` → `PENDING[cpu]` → `sched` 延迟帧队列/页帧表。`finish` 不取
  `BOOTSTRAP_STATE`；`LIVE`/队列等顺序未变。
- 失败/超时与释放顺序：确认完成前不归还任何表帧（`freed` 在 `confirm_ranges` 之后
  才释放）；确认超时仍由既有 `publish_wait` fail-stop panic（发生在锁外）；错误路径
  仍 `finish` 已登记区间/帧，不会留下未确认的已清叶。`memseg_unmap` 的
  `reclaim_orphaned_segments` 移出锁内，改由 `memseg_unmap`/`thread_exit_unmap` 包装
  在 `finish`（确认）之后、仅 `Ok` 时执行，保证段帧不在远端失效前回收。
- 有界回退（不丢失语义、不丢确认）：确认区间表满时用已持有的 guard 立即确认先前区间
  再收新区间；同一延后域内出现不同根（如多根 `group_destroy`）时先内联完成前一根的
  确认/释放再切根；表帧缓冲溢出（对单根 ≤`MAX_TABLE_FRAMES` 不可达）改走
  `sched::defer_table_frame`，保证不会早于确认释放。
- `dev_mmio_unmap` 删除整区间重复 `shootdown_range`（逐页确认已覆盖），由 2N 次降为
  N 次确认；循环仍逐页清叶+登记，锁外一次完成。
- 直接调用 `BootstrapState` 方法的宿主测试/单核探针不处于延后域
  （`ACTIVE[cpu]==false`），继续走原即时确认路径（行为逐字节不变）。
- 接入的全局包装（13 个）：`vspace_access_enable`、`task_destroy`、`thread_exit_unmap`、
  `terminate_process`、`group_destroy`、`kernel_reclaim_task`、`commit_exec`、
  `exec_teardown`、`dev_mmio_map`、`dev_mmio_unmap`、`memseg_map`、`memseg_unmap`、
  `memseg_protect`；`pre_root` 分别为 0（仅范围 shootdown）或对应根（会清叶回收表帧）。
- 宿主单测（`deferred_tlb::tests`，互斥锁串行）：范围登记需活动域且 `finish` 清空；
  mutation 相邻确认合并/表帧 kind 记录；确认表满的溢出退化保持最后一个区间；不同根
  范围 shootdown 先内联完成当前 mutation。

### 已知限制（照实登记）

- `finish` 仍在持有本 CPU `PENDING` StaticCell 锁时完成确认等待（本地 IRQ 仍短暂关闭，
  与原实现相同；等待中直接调用 `service_pending`），但 `BOOTSTRAP_STATE` 已在确认前
  释放，其它 CPU 的 IPC/授权/状态路径不再被该等待阻塞；后续可把 pending 数据拷出锁外
  再等待以进一步缩短关中断区间（栈开销需评审）。
- 多根 `group_destroy` 只有最后一个根完全延后；前面的根按有界回退在锁内确认（仍
  保留正确性）。
- 仅宿主验证：QEMU 多核时序、`shootdown-probe`/`smp-stress` 曲线与 R4 联合路径需 lead
  串行复测（见下）。

## H2：`quota::smp::eligible` 无锁快速路径

### 问题复核

`pick_next_where`/`idle_for` 对每个候选调用 `quota::smp::eligible(task)`（`quota.rs:308`），
该函数先 `bootstrap::task_domain(task)`（取 `BOOTSTRAP_STATE` 锁）再取 `LIVE` 锁做
`ledger.throttled(domain, now)`。选任务热路径因此反复进出两把全局锁。

### 整改设计（`quota.rs`）

- 新增 epoch 打标：`MARKED_EPOCH`（初值 `u64::MAX` 表示从未打标）+ `EpochTracker`。
  `tick()` 与 `smp::end()` 在**已持有的 `LIVE` 锁内**调用 `note_charge(domain, now,
  throttled)`：任一次计费返回节流，或同一 epoch 内不同非零域数达到账本容量
  `MAX_CPU_DOMAINS`（覆盖账本满表保守 fail-closed 分支），即 Release 写
  `MARKED_EPOCH = now / CPU_PERIOD_NS`；跟踪器在 epoch 变化时清零域计数。
- `smp::eligible(task)`：`HZ==0` 时保持直接 true；否则先算 `now`，若
  `allowed_fast_epoch(now, MARKED_EPOCH)`（未打标或当前 epoch 严格晚于打标 epoch）
  直接返回 true，**不取 bootstrap/LIVE 锁**；否则保持原慢路径（`task_domain` +
  `LIVE.with(throttled)`）。
- 正确性依据：账本节流只在本 epoch 内成立（槽位跨周期归零；满表保守分支要求全部
  槽位处于当前 epoch，且达到 32 个域即已打标）；`note_charge` 在 `LIVE` 锁内先写标记，
  与并发计费的可见性等价于原先在锁内读取节流快照。周期推进后无需显式清标记。
- 宿主单测：`throttle_epoch_gate_marks_only_throttled_or_full_epochs`（同一 epoch
  重复域/内核域 0 不打标；节流打标；下一 epoch 允许快速；31 域不打标、第 32 个不同域
  打标；新 epoch 重置计数）。

### 已知限制

- `pick_next_where` 随后仍调用一次 `bootstrap::task_status(task)` 取 bootstrap 锁（未改，
  属另一处共享热点）；H2 只消除每候选的 `eligible` 双锁。
- 仅宿主逻辑测试；`eligible` 的 SMP 行为需 lead 在 `smp-stress`/曲线采样中复核
  `metered/throttles/parked/restored` 与逐任务 `SMPT|` 归因。

## 命令与结果

| 命令/输入 | 本次实跑或引用 | 退出结果与观察 | 证据范围 |
|---|---|---|---|
| `rustfmt --edition 2024 --check arch/x86_64/kernel/src/{bootstrap,quota}.rs` | 本次 | 退出 0 | 格式 |
| 隔离副本 `cargo test --locked --offline --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel --features smp-curve-diag --lib -- --test-threads=1` | 本次 | 退出 0；**660 passed / 1 ignored**；新增 4 项 `bootstrap::deferred_tlb::tests::*` 与 1 项 `quota::tests::throttle_epoch_gate_marks_only_throttled_or_full_epochs` 均在列通过 | host（隔离） |
| 同命令（默认特性） | 本次 | 退出 0；**642 passed / 1 ignored** | host（隔离） |
| 同命令 `--features smp-runtime` | 本次 | 退出 0；**657 passed / 1 ignored** | host（隔离） |
| 同命令 `--features smp-stress` | 本次 | 退出 0；**657 passed / 1 ignored** | host（隔离） |
| 隔离副本 `cargo check --locked --offline --manifest-path arch/x86_64/Cargo.toml --target x86_64-unknown-none -p prima-x86_64-kernel --features smp-curve-diag --lib` | 本次 | 退出 0（Finished dev profile，无错误） | 裸机编译（非 QEMU） |
| QEMU（`test-smp-stress`、`test-smp-runtime`、`test-shootdown`、`test-smp-diagnostics`、A/D 曲线、I1） | **未运行**（lead 串行） | — | — |
| 完整 workspace、lint、docs 检查、提交 | 本片**未运行**（lead） | — | — |

## lead 串行 QEMU 复核建议

H1 改动覆盖所有运行期 `memseg_map/unmap/protect/vspace_access_enable/dev_mmio_map/unmap`、
exec 卸载、task/process 销毁与线程退出卸载的 TLB 确认顺序，必须重新取证（旧候选证据
按 Rattle 账本规则标受影响/待复验）：

1. `cargo run -q -p xtask --features shootdown-probe -- test-shootdown`（2/4 核各两轮：
   迟到/重复确认、缺确认超时、换根与退休保护；验证显式 `SMPL` 探针路径未变、通用 TLB
   协议仍正确）。
2. `cargo run -q -p xtask --features smp-runtime -- test-smp-runtime`、
   `cargo run -q -p xtask --features smp-stress -- test-smp-stress`（2/4 核各两轮；
   `owners=1`、`shootdowns==confirmed`、fork/exec 16/16、跨核唤醒 >0、无超时）。
3. `cargo run -q -p xtask --features smp-diagnostics -- test-smp-diagnostics`（若该镜像
   受影响：含强制接收元数据竞态与停滞注入）。
4. `python3 -B scripts/smp_curve_variants.py --variant A/D --label "$label" --require-clean`
   （1/2/4 vCPU ×5 轮固定 MTTCG 与 180 s 超时）；任何失败/超时保留原归档换新 label。
5. R4 联合路径（如 `driver-death-revoke` 2/4 核各两轮）与 I1 基线复测（可选，验证
   跨核/单核 IPC 未受影响）；完成后用 `scripts/ipc_perf_analyze.py` 独立重算。
6. `cargo test --workspace`、x86_64 workspace、`cargo xtask lint`。

判定：任一 TLB 超时、旧映射可访问、`shootdowns!=confirmed`、丢唤醒、卡死或回收前
复用即回退/阻断 R2 并保留原失败轮次；历史“首次 TLB 激活超时根因未定”记录不因本片
修改而视为已解释。

## 附录：R6 `send_call` 锁合并补丁文本（未合入，待 R7 clone 迁移后由 lead 排期）

背景：`syscall.rs::send_call` 依次取多次 `BOOTSTRAP_STATE` 锁：两次
`decode_caller_handle`（各 `decode_handle` + `resolve_user_handle`）、`authorize`、
`task_of_cap`、`is_blocked_recv_global`、`send_message_with_capabilities`（内部再
`authorize+target_of`）、直投分支 `take_pending_global`。本补丁把预检三步合并为一次锁
（5 → 3 次，另含 handle 解码；解码合并列为后续切片），顺序/错误码/失败原子性/审计
顺序不变。

`arch/x86_64/kernel/src/bootstrap.rs`（插在全局 `send_message_with_capabilities` 之后）：

```rust
/// R6：`SYS_SEND` 前段的单锁合并预检：授权、目标核对与阻塞快照。
/// 与 `send_call` 原先依次调用 authorize → task_of_cap → is_blocked_recv_global
/// 的顺序和结果相同（未安装状态同样映射为 NotAuthorized → EACCES）。
pub fn send_preflight_authorized(
    sender: u32,
    receiver: u32,
    send_cap: Handle,
) -> Result<bool, IpcError> {
    BOOTSTRAP_STATE.with(|slot| {
        let Some(state) = slot.as_ref() else {
            return Err(IpcError::NotAuthorized);
        };
        if state.authorize(sender, send_cap, Right::TaskSend).is_err()
            || state.task_of_cap(send_cap) != Some(receiver)
        {
            return Err(IpcError::NotAuthorized);
        }
        Ok(state.tasks.is_blocked_recv(receiver))
    })
}
```

`arch/x86_64/kernel/src/syscall.rs`（`send_call` 现行 3557-3566 行附近）：

```diff
-    // 授权先行：未授权者不应从错误码差异推断接收者当前状态。
-    if bootstrap::authorize(sender, send_cap, Right::TaskSend).is_err()
-        || bootstrap::task_of_cap(send_cap) != Some(receiver)
-    {
-        return encode_errno(Errno::Access);
-    }
-    let was_blocked = bootstrap::is_blocked_recv_global(receiver);
+    // 授权先行：未授权者不应从错误码差异推断接收者当前状态。
+    // R6：预检合并为一次 BOOTSTRAP_STATE 临界区（authorize → task_of_cap →
+    // is_blocked；NotAuthorized 经 ipc_errno 仍为 EACCES）。
+    let was_blocked = match bootstrap::send_preflight_authorized(sender, receiver, send_cap) {
+        Ok(blocked) => blocked,
+        Err(error) => return encode_errno(ipc_errno(error)),
+    };
```

其余不变：`recv_out_phys` 预检仍在锁外；`send_message_with_capabilities` 仍单次取锁并
在锁内重跑授权/目标核对；直投分支 `take_pending_global` 与 `wake_enqueue`/
`write_recv_out`/`set_frame_rax` 的顺序不变（含直投与锁外 `was_blocked` 竞态时留给
receiver resume `complete_pending_recv` 的分支）。合入后需重跑 workspace 测试、lint、
I1（`PRIMA_GATE_CASE=I1 ... test-gate`）、`test-smp-stress` 并用
`scripts/ipc_perf_analyze.py` 复算；收益未测，不得据此声明 R6 关闭。

## 阶段/profile 影响

无阶段、profile、ABI、白名单、门槛或默认镜像改动；`syscall.rs` 未改；新行为仅在多核
运行期 TLB 路径的锁外等待时序与 `eligible` 快速路径，接口签名除内部
`unmap_leaf_confirmed`（文件私有）外未变。R2 保持开放，阶段/九轨勾选不变，组织级独立
复核未做。

## 后继关系

承接 [R2 报告](2026-12-27-stage7-1-r2-smp-contention-review.md) H1/H2 与 lead 授权；
lead 串行 QEMU 复核与文档登记后，把实测结果填入本报告并更新 R2 结论；R6 补丁待 R7
迁移提交后按上表复测。

## 2026-12-27 回归修正：锁外确认在 2 vCPU R4 超时

干净候选 `bd3b0f6` 上 `driver-death-r4,smp-runtime` 与 `driver-death-revoke` 的
2 vCPU 测试在 `DRVDEATH|bind=1` 后 `PRIMA seq=12 panic`、`tlb.rs:404`（`issue()` 的
普通 `shootdown_range` 超时；日志 `/tmp/s71-r4-smp.log`、`/tmp/s71-r4-revoke.log`）。
lead 二分：`dd77838`（不含 H1/H2）该组 PASS（2/4 核各两轮）；`3e79bdd`（+H1/H2）
2 核 FAIL，确定为 H1/H2 引入。`test-boot-disk` 失败在 0fa3510 基线已存在，与本片无关。

根因：H1 把确认移到释放 `BOOTSTRAP_STATE` 之后，破坏旧互斥前提——目标 CPU 要么在
用户态收 IPI，要么自旋 bootstrap 锁由 spin hook 服务 pending；锁外等待时目标可进入
关中断的长 bootstrap 临界区（task_create/memseg_map 等）且不轮询 pending，发起方在
ACK 期限（1 s / 50M 自旋）超时 fail-stop。`test-smp-runtime`/`test-shootdown` 窗口小
未触发。

修正（仅 `bootstrap.rs`；H2/quota.rs 不变）：`with_state_deferred` 把
`deferred_tlb::finish` 放回 `BOOTSTRAP_STATE.with_mut` 内（确认/表帧释放/guard drop
均在释放锁前，恢复旧互斥与 `BOOTSTRAP_STATE → PENDING[cpu] → tlb SERIAL/帧表`
锁序）；`begin(cpu)` 不再预取 mutation guard（懒取，同旧路径）；`unmap_leaf` 在清叶
前先按序完成先前普通范围 shootdown，避免持 guard 重入 SERIAL；13 个包装去掉
`pre_root`。保留合并连续确认区间、去除 `dev_mmio_unmap` 重复 shootdown、单 guard
覆盖一个包装全部叶与确认后才释放/回收。真正的锁外确认需在 `tlb.rs` 增加“锁内发布
/锁外等待”拆分 API，列为后续评审。

修正文件 `/tmp/perf-h1fix-iso/arch/x86_64/kernel/src/bootstrap.rs`（基于 bd3b0f6）
sha256 `ebc52ea0f9881e0a47bc29e523338a49146a95aa6ea312127ca739fd277b51dc`。
隔离宿主：smp-curve-diag 660 passed/1 ignored；默认 642/1；smp-stress 657/1；
smp-runtime 657/1；`x86_64-unknown-none` check 退出 0；rustfmt --check 退出 0。

QEMU 复测（lead 串行，修正提交 `0b0fc42`）：`driver-death-r4,smp-runtime`
`test-driver-death-r4` 退出 0，2/4 核各两轮 PASS（`other_during_takeover=3/3`、
`14/15`）；`driver-death-revoke` 同命令退出 0，2/4 核各两轮 PASS
（`other_during_takeover=4/6`、`15/15`）；日志 `/tmp/s71-r4-smp-fix.log`、
`/tmp/s71-r4-revoke-fix.log`。修正后回归关闭；R2 风险项保持开放至曲线/阈值复核。
