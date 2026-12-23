---
id: report-stab1q-root-snapshot-lifetime
kind: report
authority: scoped-host-and-qemu-regression
status: verified-scoped-with-failures
lifecycle: current
updated: 2026-12-03
---

# STAB-1q：根快照、回收槽 ABA 与空闲换根整改

## 结论与范围

修复 STAB-1 内存生命周期中的三处缺口：目标选择沿未保活的远端根走查页表、
退休槽以物理地址 CAS 遭遇 ABA，以及空闲循环在硬件仍使用任务根时清除根快照。
工作设计的局部修订见 [SMP §5.5](../specs/2026-11-27-stage7-smp-state-partition.md#55-stab-1q运行期目标选择与退休槽独占)。
本报告是有界技术证据，不签署 7-B 或完整 STAB-1。

## 基线与输入

- 代码基线：`fd288f1`（STAB-4d），起始工作树干净。
- 工具链：`nightly-2026-07-30`（rustc `1a833e165`）；QEMU 8.2.2，BIOS；
  SMP 矩阵沿用 MTTCG 与 2/4 vCPU。
- 完整 BIOS 输入 `/usr/bin/busybox` 的 SHA-256 为
  `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`，
  与 [D12 台账](../compat/stage6-static-whitelist.md)一致。
- 上位：[USABLE-0 / STAB-1](../plans/2026-12-01-usable-system-roadmap.md)、
  [阶段7执行计划](../plans/2026-11-06-stage7-execution.md)。
- 前序：[1b 目标走查](2026-12-02-stab1b-shootdown-integration.md)、
  [1f 根退休](2026-12-02-stab1f-root-retirement.md)、
  [1o 空闲任务快照](2026-12-03-stab1o-blocked-member-exit.md)、
  [1p 替换顺序](2026-12-03-stab1p-replace-order.md)。

## 发现与实现

### 远端根快照不能保活页表

旧目标选择先读取 `CURRENT_ROOT[cpu]`，随后沿该根比较叶槽物理地址。
远端在两步之间可以换根并驱动无锁退休回收；发送方持有任务表锁也不能保活该根。
修复后只读取根快照是否非零，对所有在线、非自身且根非零的 CPU 保守失效，
从接口删除页表映射回调与无用的 `leaf_entry_phys`。不沿任何根快照解引用内存。
当前最多 4 CPU，允许不同根收到额外 IPI；单核与空目标集仍不发送。

### 退休槽须先独占再检查存活

旧顺序为“读帧 F → 扫描 CPU 引用 → CAS(F, 0) → 释放”。另一回收器可以在扫描后
释放 F，分配器将 F 用作新根，新根激活并再次退休到同一槽。旧 CAS 仍匹配 F，
却在用旧的存活结论释放新根。

修复以页根地址的空闲低位标记独占（保留根身份），再扫描当前引用；忙则恢复 F，
空闲则在完成分配器释放后才写零。认领期间其它回收器跳过该槽，入队者不能复用。
`drain_retired_slot` 让确定性 host 交错测试直接执行生产分支。

### 空闲前先切离硬件 CR3

1o 清除了空闲 CPU 的 Task id，但 `idle_for` 仍在任务 CR3 下清除根快照并驱动回收。
现在阻塞、退出、停放共用“换内核根 → 读回 CR3 校验 → 清 Task/根快照 → 驱动回收”。
`park_terminating` 复用同一入口，删除重复换根逻辑。

## 命令与结果

Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行；完整输出保留在 `/tmp/`，不入库。
完整 BIOS 套件的宿主 Linux UDP 参考需要允许本地套接字的执行环境。

| 命令/输入 | 本次结果 | 范围 |
|---|---|---|
| 修复前 `cargo test -p prima-x86_64-kernel --lib tlb::tests::` | FAIL，5 passed / 2 failed；见下节 | host 反例 |
| 修复后 `cargo test -p prima-x86_64-kernel --lib tlb::tests::` | 首轮 PASS：6；后续增加槽独占/忙根恢复用例 | host |
| `cargo test --workspace` | PASS：kernel 596 passed / 1 ignored，xtask 235；最终源码含 7 个 TLB 用例 | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机、零 `unsafe`、S6-X3 | host + 裸机构建 |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | 最终 PASS：2/4 vCPU 各两轮（同 vCPU 两轮逐字节一致）；首批超时保留 | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：2/4 vCPU 各两轮（同 vCPU 两轮逐字节一致） | QEMU BIOS，MTTCG |
| `cargo run -q -p xtask --features tlb-probe -- test-tlb` | PASS：2/4 vCPU 各两轮 | QEMU BIOS |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | 最终 PASS：36 程序 / 72 轮及 stage1 boot slice；宿主 UDP 限制解除后原样执行 | 完整 BIOS + Linux 宿主参考 |
| 比较 `target/prima-os/{SCHED,SHOOTDOWN}-{2,4}-{1,2}.log` 两轮字节 | PASS：4 对日志一致 | QEMU 见证确定性 |
| `python3 scripts/docs.py self-test`、`build`、`check`、`check --base fd288f1` | PASS | 文档 |

## 失败、反例与限制

1. 修复前，远端根替身在即将解引用处拒绝走查，精确报错
   `remote root snapshot is not pinned`；不实际读取已释放内存。删除走查接口后，
   同一“不可解引用地址仍须成为目标”的条件通过，且不再需要映射替身。
2. 修复前，确定性嵌套回收模拟同帧地址/同槽复用，报错
   `stale liveness check freed a reused active root`。修复后同一交错通过；
   另测忙根恢复、释放期间不能入队、另一回收器不能检查或重复释放认领槽。
3. 临时移除 `idle_for` 的 CR3 切换后，`test-sched` 首轮双核以 panic 退出（35），
   源码位置 `sched.rs:947` 对应 CR3 读回断言；内核 panic 仅输出位置，不打印消息。
   测试脚本最初按消息字符串查找未命中，随后按该位置核对；源码始终通过 `finally` 恢复。
   恢复后完整四轮调度矩阵通过。
4. 上述两个竞态是 host 受控交错，未声称在 QEMU 随机调度下复现实际越界访问；
   SMP 机器矩阵用于确认映射、换根、销毁、停核与失效确认的现有行为未回归。
5. 保守广播增加不同根之间的 IPI；尚无扩展曲线或性能门槛证据。
   若恢复精确筛选，先补根及下级页表读侧保活。
6. 退休根仍依赖“不会再由新任务激活”的前提；16 槽容量耗尽仍 fail-stop。
   当前不开放热插拔、PCID、跨 CPU 用户可达的共享根放置或共享内核映射运行期变更。
7. 统一期限时间域、AP 预抢占及 7-B 扩展性验收继续由后继切片完成。
8. 首次机器命令在构建前因新工作树缺 `target/musl-1.2.5` 退出；从本机原仓库
   复制锁定 musl/sbase 独立快照到 ignored `target/`，按原构建器核对提交及
   COPYRIGHT/VERSION 哈希后继续，不改变锁文件或绕过校验。
9. 首次进入 QEMU 的矩阵前三轮通过（2 核、4 核、2 核），最后 4 核一轮在
   `cow_ready` 后 30 秒超时，没有最终见证；根因未定位，不计作完整矩阵 PASS。
   当时另有宿主 lint 编译在运行，未据此推断因果；后续保持原时限串行执行，
   最终完整四轮通过，不将该 PASS 解释为上述超时根因已修复。

10. 首次完整 BIOS 命令在受限沙箱中取得 70 轮 guest PASS，但 Linux N1 宿主参考
    在网络初始化处以 `err=1` 拒绝，R3 宿主参考在 `UdpSocket::bind("127.0.0.1:0")`
    返回 `EPERM` 后 panic，R3 两轮 guest 未运行；整套命令为 FAIL。后续申请允许
    本地套接字的执行环境并原样重跑：Linux UDP/R3 宿主参考、R3 两轮 guest 及
    全部 36 程序 / 72 轮均通过，命令退出 0；未改网络探针、断言或超时门限。

## 阶段/profile 影响与后继

只局部修订运行期目标选择与回收顺序，不改变独立 `tlb-probe` 的单页协议、
系统调用 ABI、默认单核配置或阶段退出勾选。
本报告补强 1b/1f/1o 的生命周期结论，保留各前序失败和验证范围；1p 仍验证
请求发布前的首次读取，后激活 CPU 在本片后也可接收额外失效请求。
当前结论以[阶段跟踪](../../authority/implementation-stages.md)为准。
