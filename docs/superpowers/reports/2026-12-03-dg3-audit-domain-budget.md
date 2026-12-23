---
id: report-dg3-audit-domain-budget
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-03
---

# DG-3-1：审计域预算与内核保留（方案 A 首片）

## 结论与范围

落实 [DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md) 中作者选定的方案 A：

- 审计追加按**来源能力空间**记账，用户域最多使用
  `MAX_AUDIT_EVENTS - AUDIT_KERNEL_RESERVE`（15360），内核域可用到全局 16384；
  单域因此不能耗尽全局审计，最后 1024 条保留给内核/必要事件。全局满仍为既有
  fail-stop。
- 全部 `audit.append`/`can_append` 调用点改为按当前域的准入/追加；域取本 CPU
  当前任务的能力空间。销毁/取消/prepared fork 撤销/定时器取消等**回收事务**
  只受全局上限（记入内核域 0），不得被用户域预算阻塞。
- `AuditEvent` 结构、审计查询、事件顺序不变；域计数外置，`BootstrapState` 尺寸
  断言不变。

本片是 host 证据与完整 BIOS 回归；未实现独立公平配额/额度转移、设备计量与会话/页表
帧维度，不勾选 7-A/7-C。

## 基线与输入

- 代码基线：`ae17705`（DG-3-0 契约）。
- 契约：[DG-3 配额维度与审计可用性](../specs/2026-12-03-dg3-quota-audit.md)。
- 决策：2026-12-03 作者选择方案 A（域预算 + 全局保留），并指定审计域预算为下一实现片。
- 既有证据：[STAB-4a..4f](../specs/2026-12-03-stab4-ipc-queue-quota.md) 的域隔离；
  [阶段 6 审计 fail-stop](../../../archive/reports/2026-10-30-stage6-audit-fail-stop.md) 的全局语义。

## 实现

| 路径 | 内容 |
|---|---|
| `kernel/src/bootstrap.rs` | `AUDIT_DOMAIN_LIMIT = MAX - 1024`、`AUDIT_KERNEL_RESERVE = MAX/16`；`AuditLog::can_append_for`/`append_for`；外置 `AUDIT_DOMAIN_ARENA`（按实例区段，不增大 `BootstrapState`）；`BootstrapState::audit_domain`/`audit_can_append`/`audit_append` |
| 同上 | 回收豁免：`audit_can_append_kernel`/`audit_append_kernel`；`drop_capability_inner(kernel)`；`preflight_gate_cap_loss(..., kernel)`；销毁/取消路径改为内核域 |
| 同上（测试） | 域预算隔离与内核保留；域来源与当前任务一致 |
| `kernel/src/gate.rs`、`launch.rs`、`completion.rs` | 原 `self.audit.append`/`can_append` 全部改走域版本；Gate 销毁回收走内核域 |

### 行为与事件变化登记

- **默认镜像事件内容/顺序不变**；变化的是**拒绝边界**：单用户域在 15360 条后
  新操作返回 `AuditFull`（与全局满同一错误码）。
- **内核保留**：用户域合计到达 15360 后，内核域 0 仍可追加至 16384；全局满才
  fail-stop。
- **回收豁免**：销毁/取消/撤销/Gate 孤儿化/定时器取消的事件不计用户域预算，
  只受全局上限。这是为保持 prepared fork 取消等既有语义（见失败历史）。
- **域归属**：本 CPU 当前任务的能力空间；无任务/越界归 0。中断内事件沿用被中断
  任务域（简化）。

## 命令与结果

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行。

| 命令 | 本次结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1285 passed / 0 failed / 1 ignored（kernel 608，含 2 项新测试） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、零 `unsafe`（56 文件）、S6-X3 | host + 构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`；exit=0 | QEMU BIOS |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮 | QEMU，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，全见证 `=1/3` | QEMU，MTTCG |
| `python3 scripts/docs.py self-test` / `build` / `check` | PASS：self-test；507 文档；`check --base ae17705` 通过 | 文档 |

## 失败历史与适配

1. **既有“精确全局容量”测试**（IPC/异常/定时器/1300 次 Gate 投递）在用户域预算
   下提前 `AuditFull`。这些测试验证的是审计事件顺序与全局容量，不是域隔离；改用
   测试专用内核域守卫（`KernelAuditDomain`，`cfg(test)` 静态覆盖 + 串行锁）在
   保持原断言的前提下运行。未放宽或删除任何检查。
2. **prepared fork 取消**在审计接近满时失败：销毁路径的预检被用户域保留拒绝。
   修复为回收事务豁免域预算（内核域 0 + 全局预检）；`prepared_cancellation` 与
   `dropping_prepared_ticket` 恢复通过。
3. **Gate 1300 次投递**在单域上限下失败：该工作负载本身接近全局容量，属于
   “单域逼近耗尽”的预期拒绝；测试以内核域守卫保留其历史机制验证。
4. **域上限初始取值**：首版取全局一半（8192）使 Gate 回归提前失败，改为一四分之三
   仍不足，最终取“用户可用的全局上限”（15360）。该取值意味着域预算在本片等价于
   “用户区总上限 + 内核保留”，独立公平配额留待后续。

## 限制

1. **无独立公平配额**：两个及以上用户域合计仍可占满 15360；额度转移/多域公平未实现。
2. **中断/并发归属**：中断与 SMP 并发事件沿用被中断任务域；未做逐事件原子快照。
3. **错误码不区分**：域耗尽与全局耗尽都是 `AuditFull`。
4. **回收事件不计发起域**：销毁/取消/Gate 孤儿化的事件记内核域，可能低报该域用量。
5. **域计数从接入点起算**：测试直接改写 `count` 不补记域；历史事件不计域。
6. **未覆盖维度**：页表帧、会话/OFD、磁盘空间、I/O 请求、网络带宽未纳入；
   审计可信导出未实现。
7. **无 guest 内域耗尽探针**：本片只有 host 证据与完整 BIOS 回归；未在 guest 内
   构造审计域耗尽。

## 阶段/profile 影响

DG-3 的审计维度首片落地：单域不能耗尽全局审计、内核保留存在、全局 fail-stop 不变。
多域公平、设备计量与会话/页表帧维度未完成，DG-3 不整体关闭；不勾选 7-A/7-C。

## 后继关系

- 独立域预算（小于用户全局上限）与额度转移。
- guest 内审计域耗尽负例（需可控事件源）。
- 页表帧计费、会话/OFD 配额（DG-3-3/3-2）。
- 设备计量随 DRV-1/3。
