---
id: report-stage7-implementation-review
kind: report
authority: scoped-review-and-remediation
status: verified-with-limits
lifecycle: historical
updated: 2026-12-04
---

# 阶段 7 实现审查：恢复会话准入、WAL 身份与 PCI 失败清理

## 结论与范围

本轮审查确认并修复六处缺陷：恢复控制面绕过会话状态检查、压实改写结果代次、压实丢失内存确认水位、确认回收后续发水位倒退、PCI 探测失败不恢复 BAR、BAR 非二次幂尺寸被接受。五个新增 host 反例均在修复前失败；真实 V5 反例触发 Store 向已卸载页写入并最终使内核 panic，修复后 `test-async` 两轮通过。

这是有界实现审查与整改证据，不是阶段 7 全部代码的安全认证，也不签署 7-A/7-F/7-G。没有实现尚未交付的监督者、动态链接、设备访问或持久化。

## 基线、输入与阅读链

- 基线：`54368b885cdd1173cae52d914949b4035df53a90`，开始时工作树干净；本报告对应其后的未提交整改。
- 上位：[阶段 7 执行计划](../plans/2026-11-06-stage7-execution.md)、[范围与冻结门](../specs/2026-10-31-stage7-scope-decisions.md)、[跨层缺口计划](../plans/2026-12-01-design-gap-closure.md)。
- 恢复契约：[DG-5](../specs/2026-12-04-dg5-recovery-protocol.md)；前序依次为[水位](2026-12-04-dg5-attach-watermark.md)、[确认回收](2026-12-04-dg5-ack-retention.md)、[压实](2026-12-04-dg5-compaction.md)、[opt-in 接线](2026-12-04-dg5-optin-drain.md)、[QUERY 探针](2026-12-04-dg5-query-probe.md)。
- 设备契约：[DG-7](../specs/2026-12-04-dg7-device-contract.md)、[DRV-0](../specs/2026-12-04-drv0-platform.md)、[PCI 解析首片](2026-12-04-dg7-pci-parser.md)。
- 同时抽查 `kernel/src/tlb.rs` 的目标选择、根快照/退休与 `MutationGuard`，`kernel/src/time.rs`、`kernel/src/group.rs`，以及 OFD 准入和 `fork_owner` 调用链；结合 [STAB-1q](2026-12-03-stab1q-root-snapshot-lifetime.md)、[DG-3 合并口径](2026-12-04-codex-dg3-merge.md)、[P3 收口限制](../../../archive/reports/2026-11-25-p3-closeout.md)解释现有范围。本轮没有据抽查将这些机制标为完整验证。
- 本轮代码/探针 diff SHA-256（`git diff -- prima-runtime/src prima-user/src libos/linux/c xtask/src`）：`b8f5dd26bd46dffa89cbd8e5ead8eab1e4bffea499a3fef685604d24cea6504c`。
- BusyBox SHA-256：`dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`，与冻结输入一致。
- 工具链沿用 `nightly-2026-07-30`；机器输入为仓库既有 BIOS、单核 TCG、qemu64、128 MiB、QEMU 8.2.2。Linux/开源输入身份由既有构建器与冻结台账检查。

## 发现、触发与修复

| 编号 | 触发与原行为 | 修复与验证范围 |
|---|---|---|
| R1 | 同一客户端用已关闭会话的有效 cookie/generation 发送 QUERY；分支在检查 active/reset 之前写结果页，服务器映射已卸载。普通会话也可直接 QUERY/CONFIRM，后者能回收该 cookie 的恢复记录 | `service.rs::async_request` 在两种消息的共同入口要求活动、opt-in、存在且非 reset 的会话，失败 `EACCES`，不读写日志或结果页；既有 cookie/slot/generation 和查询空闲条件保留。V5 新增独立 `recovery_controls`，覆盖关闭、普通、重置三种会话 × QUERY/CONFIRM |
| R2 | epoch 1 完成 OPEN，epoch 2 重开后压实；原 `compact_into` 经 `new.complete` 以 epoch 2 重记结果，`execute_version_2` 将旧 fd 判作当前有效结果 | 压实保留原记录的 epoch、flags 与负载，只重新分配目标段序号；用既有 `apply_record` 重建内存表。host 批反例要求继续返回 `StaleHandle`，且重新 attach 目标段后完成代次仍是 1 |
| R3 | 确认并移除请求后同实例压实；返回的新日志丢掉 `acknowledged`，旧请求再提交从 `Retired` 变 `New`，可再次产生副作用 | 把当前内存确认表迁入压实返回值；host 验证多 cookie 水位和旧 id 拒绝。未把确认状态改为持久记录，跨重开限制仍保留 |
| R4 | 受理 seq 10、完成并确认到 11 后，表项全部回收；`watermark` 只扫剩余表，返回 1 | 续发水位取剩余表最大序号 + 1 与当前确认水位的较大值；未知 cookie 仍为 1，原饱和语义不变。host 反例验证回收后仍为 11 |
| R5 | BAR 写全 1 后读取失败，原 `probe_mask` 的 `?` 提前返回，跳过恢复原值 | 读取/探测写失败也尝试恢复；恢复失败明确返回 `Config`。host 故障注入要求返回错误且探测标志清除、原 BAR 不变；真实设备写恢复失败不能据此保证硬件状态 |
| R6 | 畸形掩码算出 48 B I/O 或 0x3000 B MMIO，基址恰满足原位运算“对齐”条件，被当作合法尺寸 | 三种 BAR 分支显式检查 `is_power_of_two`；host 覆盖 I/O、32 位和 64 位 MMIO。未扩大最小尺寸或未赋值 BAR 范围 |

阶段跟踪的“当前阶段 7”快照仍停留于 P5-3a 的 AP parked 描述，与其后逐片证据不符；本轮将该行改为有界实现汇总并链接子轨表和证据索引，保留原范围/启动/执行计划入口，不变更退出勾选。

`libos/linux/c/prima_abi.h` 补已有冻结值 `ASYNC_CONFIRM`，未分配新 tag。C 探针通过正式会话路由发消息，不直接调用服务内部函数；`stage5_async.c` 与 `xtask/src/main.rs` 增加必需的 `recovery_controls;status=0`，专项从 11 项增为 12 项，不能静默漏跑。

## 反例与失败记录

修复前新增五项 host 测试，`CARGO_NET_OFFLINE=true cargo test -p prima-runtime` exit 101：115 passed / 5 failed。分别观测到确认/压实水位为 1、旧 OPEN 返回 `Duplicate` 而非 `StaleHandle`、失败读取后 BAR 仍处于 probing 状态，以及 48 B I/O BAR 被接受。

加入机器反例后、尚未加 R1 守卫时，`cargo xtask test-async` exit 1，QEMU exit=35：

```text
S9ASYNC|case=recovery;status=0
PRIMA|v=1|seq=12|event=panic|status=error
[panic] kernel/src/cow.rs:330
```

第一次把控制检查放在 recovery 内，第二次拆为独立 `recovery_controls`，两次均触发同一 panic。额外使用 `PRIMA_QEMU_DEBUG_LOG=/tmp/stage7-review-qemu-int.log` 的诊断轮同样失败：末次用户页故障 CR2=`0x00000b0000470000`、err=6，RIP=`0x00000b0000006e3d`。对本轮 `boot-service-5.elf` 反汇编，偏移 `0x6e3d` 是 Store 的 `Runtime::write_user_bytes` 中 `mov %bpl,(%r15)`；地址属于已关闭会话的服务端数据页。随后无 Ready successor 导致 `cow.rs:330` panic。修复位于控制面准入，不通过延长门限或放宽异常/trace 断言处理。

完整 BIOS 的宿主参考需要本地 UDP 套接字，本轮在允许该访问的执行环境运行；没有删除宿主参考或用 guest 输出替代。

新工作树原本缺 musl/sbase 和 Linux 参考缓存。从本机主 checkout 复制锁定输入到 ignored `target/`；musl/sbase commit、COPYRIGHT/VERSION 与归档身份继续由原构建器检查，没有修改锁文件或提交依赖/日志。

## 命令与结果

以下 Cargo 命令均设 `CARGO_NET_OFFLINE=true`，原始输出仅留 `/tmp/` 与 ignored `target/`。

| 命令 | 本轮结果 | 范围 |
|---|---|---|
| 修复前 `cargo test -p prima-runtime` | FAIL：115 passed / 5 failed，exit 101 | host 反例 |
| 修复后 `cargo test -p prima-runtime` | PASS：120 passed、0 failed，exit 0 | host；含三个 WAL 与两个 PCI 回归用例 |
| 修复前 `cargo xtask test-async` | FAIL：exit 1，QEMU exit 35；上述 Store 写入页故障 | QEMU 反例 |
| 修复后 `cargo xtask test-async` | PASS：12 cases、2 runs，exit 0；两轮 case 流相同 | QEMU BIOS |
| `cargo test --workspace` | PASS：1353 passed、0 failed、1 ignored，exit 0 | host |
| `cargo xtask lint` | PASS：fmt、Clippy `-D warnings`、裸机构建、57 文件零 unsafe 与 S6-X3，exit 0 | 构建/静态 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：36 programs、72 runs、stage1 boot slice，exit 0；包含宿主 Linux UDP/R3 参考 | 完整 BIOS 与宿主参考 |
| `python3 scripts/docs.py self-test` | PASS，exit 0 | 文档工具自检 |
| `python3 scripts/docs.py build` | PASS，exit 0；544 documents | 生成目录 |
| `python3 scripts/docs.py check` | PASS，exit 0 | 元数据、链接与目录新鲜度 |
| `python3 scripts/docs.py check --base 54368b885cdd1173cae52d914949b4035df53a90` | PASS，exit 0 | 基线变更守卫 |
| `git diff --check` | PASS，exit 0 | 差异格式 |

## 限制、阶段影响与后继

- **R2/R3 压实尚未接线服务**，本轮以 host 反例验证；不声称机器已覆盖压实/段切换。R4 的 OPEN 水位回复也仍未接线。
- 确认水位仍只存于内存。`attach/open` 不保留确认表；压实后目标段重开不能推导旧已回收身份仍被拒绝。客户端必须遵守不再重试已确认请求及重连重新确认的约束；确认持久化、原子段切换和崩溃窗口仍需独立契约与实现。
- QUERY 的有效活动会话仍只验证 Complete/NotFound 机器结果；Unknown/InProgress 状态、结果页上限、跨进程重启和监督接线不由本轮补齐。
- PCI 是未接真实配置空间的 host 模型，不证明枚举、完整 PCI 规格、设备 quiesce、MMIO/DMA/IRQ 或 IOMMU。配置写恢复本身失败时只能显式报错。
- 未修改 TLB/调度/配额/组模型；未新增 Lean 定理或运行 SMP 专项，不能把本轮宿主/BIOS 回归提升为 7-B/7-C 的新增退出证据。
- P3 控制面并发语义、认领后取消/发布页竞争等前序未决仍按各自报告保留；本轮不顺带扩展 profile 或以尚未实现的功能当作已修复缺陷。
- 当前阶段继续进行中，退出项不勾选。本报告补强 DG-5 去重/查询与 DG-7 解析首片，不取代其余失败历史或组织级复核；当前状态见[阶段跟踪](../../authority/implementation-stages.md)。
