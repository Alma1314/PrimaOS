---
id: report-dg3-remaining-quotas
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: historical
updated: 2026-12-04
---

# DG-3：会话/OFD、页表帧与审计准入后继

## 结论与范围

完成 DG-3-2 会话/OFD、DG-3-3 页表帧的现有资源路径，并补强 DG-3-1 的独立域预算与
漏接准入；DG-3-5 的结果由本报告承载。CPU 时间配额和 DG-3-4 设备计量未实现，
不关闭 DG-3 或勾选 7-A/7-C。实施口径与后继单位/归属约束见
[DG-3 契约](../specs/2026-12-03-dg3-quota-audit.md#后继冻结口径2026-12-04)。

## 基线与输入

- 源码基线：`eb835a7b5dc7546e3a8b2397af60ca60f98685b1`，本报告对应其后的未提交改动。
- 上位：[缺口收口计划](../plans/2026-12-01-design-gap-closure.md)、
  [阶段7 G3](../specs/2026-10-31-stage7-scope-decisions.md#61-配额与审计容量)。
- 前序：[审计首片](2026-12-03-dg3-audit-domain-budget.md)、
  [STAB-4f](2026-12-03-stab4f-segment-frames.md)、
  [DG-0 生命周期](../specs/2026-12-03-dg0-resource-lifecycle.md)、
  [DG-4 文件对象提案](../specs/2026-12-03-dg4-file-objects.md)。
- 最终代码 diff SHA-256（`git diff -- kernel/src prima-runtime/src prima-user/src xtask/src libos/linux/src`）：
  `712d24a9fba8dcb1100b1c3a0a170da66a249eea4fce828e55703684d451fd57`。
- BusyBox SHA-256：`dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`。
- 工具链：`nightly-2026-07-30`；QEMU 8.2.2，BIOS、`pc-i440fx-8.2`、`qemu64`、128M；
  默认单核 TCG，SMP 专项使用 MTTCG 2/4 vCPU。
  Linux 输入沿仓库锁定的 `/usr/bin/busybox`，未替换 profile 或放宽验收门限。

## 实现与不变量

| 路径 | 行为 |
|---|---|
| `prima-runtime/src/vfs/handles.rs`、`protocol.rs`、`prima-user/src/service.rs` | Store 选择每 owner 8 OFD、全局 9；以 owner 局部句柄解析全局槽；open 配额检查在 create/truncate 前。共享 OFD 每 holder 计一次，dup 不重计；父 close 不退子账，最后 close 失败不提前释放槽 |
| `libos/linux/src/linux_store.rs` | Local 使用相同的八句柄 owner 限额，Remote 按八个客户端线句柄检查边界；C 适配层与 EXE1 结构不变 |
| `prima-user/src/sessions.rs` | 完整 Process cookie 下最多 8 Task 会话；同 parent 最多 8 pending fork 预留；刷新不重复收费，旧 session 不能改绑 Process；退出/取消沿既有清理路径下降 |
| `kernel/src/frames.rs` | 实际根/中间表帧的域快照与每域 128/全局 256 准入；释放成功才移除域账；保留 W6 的 Table 类别，不改变数据帧归属 |
| `bootstrap.rs`、`syscall.rs`、`user.rs` | boot Task、用户 Task 创建、映射、fork、普通/held/Gate exec 使用目标域取表帧；私有新根重复计，内核共享表归 0；exec 新旧根并存实际收费 |
| `bootstrap.rs`、`gate_audit.rs`、`syscall.rs` | 单域审计 14336、用户合计 15360、内核保留 1024；修复多行追加/预检与 Gate 的漏接；局部拒绝无停止诊断，全局不足保留原诊断与 fail-stop；必要调度/结算/退出可使用全局容量 |
| `shootdown_probe.rs`、`protocol.rs`、`xtask/src/protocol.rs`、`qemu.rs` | 新增必须等于 1 的 `table_quota`；缺失/失败不算验收通过；默认镜像事件不变 |

未建立第二套资源计数器：OFD、会话及表帧用现有表计数，审计继续使用既有外置累积账。
新工作预算拒绝发生在未受理边界，不为每次额度拒绝追加无限审计；已受理的 Gate 结算
与回收仍保留事件。页表回收继续等待 TLB 确认/根退休，本片不提前释放任何已链接帧。

## 正反例与命令结果

新增四项 host 测试：OFD 准入无副作用与共享/失败 close 对账；会话和 pending 预留的
耗尽/隔离/取消/槽复用；真实页表部分分配失败原子回滚、另一域映射与 unmap 对账；
通过真实 Gate 拒绝事件追加到域满，另一域继续、已有 completion 与 Task 清理成功，
最后真正全局不足仍锁存 fail-stop。既有队列反例补“两域填满全局、第三域拒绝、释放后恢复”。

下列 Cargo 命令均使用 `CARGO_NET_OFFLINE=true`；原始输出仅留 `/tmp/` 与 ignored `target/`。

| 命令 | 本次结果 | 证据范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1289 passed、0 failed、1 ignored；kernel 610 | host |
| `cargo xtask lint` | PASS：fmt、clippy、裸机构建、56 文件零 unsafe、S6-X3 | host/构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux` | PASS：锁定 Linux guest 参考，11 案例各两轮，stdout/stderr/exit/audit 全匹配 | QEMU + Linux 差分 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-linux-proxy` | PASS：ABI 2、两次启动，Linux cat/fork/shared/limit 与 native `/README`、7 项负例 | QEMU + 锁定 Linux 参考 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test-musl` | PASS：musl host 7 项，F1/W4 各两轮；最终八句柄局部映射 | host + QEMU |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：2/4 vCPU 各两轮，跨核退出/期限见证保留 | QEMU，MTTCG |
| `PRIMA_GATE_AUDIT_SITE=dispatch cargo run -q -p xtask --features gate-audit-probe -- test-gate-audit` | PASS：dispatch 两轮均预期 exit=35、`unchanged=1` | QEMU，全局审计 fail-stop |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：2/4 vCPU 各两轮，`table_quota=1` | QEMU，真实未链接帧分配/回收 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs`，exit=0；最终冻结源码完整单次运行 | QEMU BIOS |
| `python3 scripts/docs.py self-test` / `build` / `check` / `check --base eb835a7b5dc7546e3a8b2397af60ca60f98685b1` | PASS：509 文档、全部命令 exit=0 | 文档 |

机器关键摘录（2/4 vCPU 均存在，各两轮）：

```text
...;cap_quota=1;task_quota=1;queue_quota=1;table_quota=1;ack_deadline=1;PASS
```

## 失败与修复链

1. 首轮完整 BIOS 命令 exit=1（39 个失败组/检查），未取得完整验证：本工作树缺少 musl 与 sbase 锁定快照；
   R3 Linux 原生参考的回环 UDP `UdpSocket::bind("127.0.0.1:0")`
   （`prima-user/rust-probe/src/posix.rs:88`）被沙箱以 `Operation not permitted` 拒绝；
   初步误判为线程创建，后按源码纠正。快照及 Linux 参考内核缓存（按 `xtask/src/linux.rs` SHA512）从本机主
   checkout 复制到本工作树 ignored `target/`，核对 musl commit
   `0784374d561435f7c787a555aeab8ede699ed298` 和锁定文件哈希、sbase commit
   `c546c3a5724c81cee9a11d816a38ccdf17472129`；完整验收改在允许回环 UDP 的环境运行。
2. 首次并发启动 shootdown 命令 exit=1，被工件锁拒绝；没有删除锁，等待完整命令退出后串行运行成功。
3. 初版每 owner 7/全局 8 槽使完整回归 exit=1（仅 F1 失败）：`capacity trace mismatch`，
   `Record { id: 7, args: [17, 90, 1, 1, 1] }`。冻结的 `stage5_fd.c` 要求同时保留
   8 个句柄。只豁免旧 owner 0 的首轮修正仍失败，因为 F1 已走认证会话。
   最终修复为每 owner 8/全局 9，并把线句柄改为 owner 局部到全局 OFD 的映射，
   让第九个全局槽仍以另一客户的 fd 3 表示。没有改探针、C 数组、线编码或 EXE1
   冻结大小/偏移；最终 `test-musl` 中 F1/W4 各两轮通过；host 反例覆盖两个 owner 同数值指向不同对象、fork 后父复用数值
   不改变子对象及八槽压力。失败没有以放宽检查掩盖。
4. 实现早期编译暴露 `gate::with_state` 作用域/Result 签名与 no_std 测试的 `std`
   导入问题；修正后 workspace 通过。均未删测试、放宽配额或放宽超时。
5. 首片报告声称所有审计调用点接入，但多行链式调用、Gate 全局预检和调度临界路径
   实际遗漏。本次修正并保留前序报告；其“单域不影响另一域”只有改计数的 host 证据，
   不能替代本次真实追加到边界的反例。测试域覆盖改为 thread-local，避免并行测试互相改域。

## 限制与阶段影响

- OFD 与会话按认证 Process 客户端计费，尚非跨 Process 共享 cap_space 的聚合域账；
  旧管理器路由 owner 0 下的客户端仍共享一个八槽额度；
  不声称该旧路由内的客户端隔离。多域/多客户端仍可合计填满全局槽，没有额度转移/仲裁。
- 页表 guest 见证分配的是真实帧，但从未链接；host 才覆盖真实 PTE 部分分配回滚与
  拆除。SMP 既有映射/退休矩阵继续通过，不等于新增真实 fork/exec 域耗尽的完整机器矩阵。
- 审计域耗尽仅有 host 反例；全局停止本次只重跑 dispatch，其他六个注入点未重跑。
  必要结算/调度可使用内核保留，1024 不能保证无限运行。
  prepared fork 的既有预留期间仍按全局准入；没有可信导出、补给、按域停放或时间公平证明。
- CPU ns 预算、磁盘块、在飞 I/O 和字节带宽只固定后继计量口径，设备完成点与数值
  仍依赖 DRV/FS/NET。没有磁盘或网络，不声称这些维度完成，不伪造零用量。
- [Lean 映照边界](../../../lean/README.md#2026-12-04-dg-3-配额映照边界)登记新费用域、
  局部句柄、会话与审计预算均未建模。本报告不新增定理，不代替 G7 生产映照证明
  或组织级复核；7-A/7-C 均不勾选。

## 后继关系与重审

本报告补充审计首片，并承接 DG-0 偏差 2/5 的现有实现范围。设备计量随 DRV-1/3 与
FS-R3/DRV-4 实施；CPU 预算需先取得调度时间基线；共享域聚合需扩展受认证元数据。
修改上限、资源身份、共享收费、导出或回收完成点时必须重审契约并重跑相应矩阵。

## 合并 DG-4-1 的复核

本节对应 `e53be0f`（本报告前述 DG-3 结果）与主分支 `4c69f1f`（DG-4-1）的合并，
不改写前文在各自源码基线取得的证据。等待合并期间，主分支又将按根计费实现提交为 `f44d870`；该实现与本片页表实现
重叠，将在后继合并中保留其独立提交并适配探针。其他未提交改动按用户要求保留。

合并保留 `FileObjectId`/实例代次校验与客户端局部句柄映射：对象操作先解析认证
owner 的全局槽位，再核对代次；旧代次 close 只释放该全局槽，不按局部编号误清
另一客户的记录。新增 `stale_owner_local_close_releases_only_its_global_slot`
交叉反例，覆盖同号局部句柄落在不同全局槽、换代后关闭与新引用不误减。

合并后 `cargo test --workspace`：1292 passed / 0 failed / 1 ignored；
`cargo xtask lint` 通过；完整 BIOS `36 programs, 72 runs` 单次通过。
文档 self-test、build、check 与 `check --base 4c69f1f` 通过（510 文档）。

## 保留主分支根计费接口的整合

`f44d870` 已独立提交主分支的 DG-3-3，合并保留其根槽位/子表继承、每域 128 与
原生 fork 归属转移规则；不同时维护另一套按帧域账。`user.rs` 初始 Task 根的登记
保留；本片的真实页表部分分配回滚测试和 guest 耗尽探针改用根接口，释放临时子表
后再释放临时根，并核对根槽位不泄漏。根先释放时残留子表转内核域的口径以该提交
为准，与前序按帧域账的差异已在契约登记；不改写两条前序报告的原始证据。

此整合源码的 `cargo test --workspace` 为 1295 passed / 0 failed / 1 ignored；
`cargo xtask lint` 通过。`test-shootdown`（含 `table_quota=1`）及 `test-sched`
各在 2/4 vCPU 两轮通过，完整 BIOS 为 `36 programs, 72 runs`，代理双轮七条负例通过。
普通 Linux 首轮 11 项通过，第二轮首个 QEMU 启动 30 秒超时且无输出（exit=1）；
此时另有宿主编译和 QEMU 进程运行，争用只是待验证的原因，不能将该轮记为通过。
待串行重跑普通 Linux 与审计 dispatch。

整合时 exec 准备函数一度同时保留 target 与 domain 参数，lint 因 domain 未使用及
8 参数超限失败；随后恢复主分支只传 domain 的 7 参数接口，未添加 lint 豁免。
该清理不改变已取得的 domain 值或分配行为；SMP 两项及 BIOS 起始部分在清理前运行，
BIOS 后续 fork/exec、代理和 Linux 在清理后构建，最终 host/lint 在清理后通过。
这是一轮整合回归，不将其表述为全部命令在同一冻结源码哈希上的复验。

主工作树此后新增的 Task 元数据/能力域 OFD、12 槽协议与 C 注释改动仍属用户
未提交工作，按要求不混入本次合并提交；其保存与冲突整合不扩展本报告的配额完成主张。
