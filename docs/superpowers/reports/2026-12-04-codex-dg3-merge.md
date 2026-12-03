---
id: report-codex-dg3-merge
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-04
---

# codex/dg3-remaining-quotas 合并与 DG-3 口径复核

## 结论与范围

把 `codex/dg3-remaining-quotas`（tip `4544b25`）合并进主分支（基线 `7dd4af2`）。
该分支在 `eb835a7` 上实现了每客户端会话/OFD、页表帧与审计准入，并先后合并了
主分支的 DG-4-1（`4c69f1f`）与 DG-3-3（`f44d870`）；主分支其后又提交了 DG-3-2
（内核能力空间 OFD 归属）、DG-5-0/1/2a。本合并保留双方已提交的证据，统一最终
实现口径：

- **OFD/句柄**：采用 codex 的 owner 局部 `HandleId`（映射全局槽）、每 owner 8、
  全局 9；保留主分支 DG-3-2 的内核能力空间聚合（`SYS_TASK_INFO` selector 9，
  每空间 8、共享 OFD 同空间只计一次）。线 fd 仍为 3..10。
- **页表帧**：保留主分支按 VSpace 根归属/子表继承/fork 转移的接口；采用 codex
  的初始 Task 根登记、真实页表部分分配回滚测试与 guest `table_quota` 探针。
- **审计**：采用 codex 的独立单域 14336、用户合计 15360、内核保留 1024 及
  Gate/多行调用点补漏；DG-3-1 报告的 15360 单域口径作为历史基线保留。
- **DG-5**：WAL 契约与编解码不受影响。

DG-3 仍不整体关闭：设备计量、fork 家族共享域聚合、可信导出与多域公平未做；
不勾选 7-A/7-C。

## 冲突与裁决

| 冲突 | 裁决 |
|---|---|
| `SERVICE_FILE_HANDLES`：主分支 12 vs codex 9 | 取 9；codex 的 owner 局部句柄使线 fd 与全局槽解耦，9 即可保留 F1 的 8 句柄压力并给另一 owner 留一槽 |
| `OpenFiles` 句柄模型 | 取 codex 的 owner 局部号 + 全局槽解析；叠加主分支的 `FileObjectId`/实例代次与 `owner_space`/`space_limit` |
| `open_in` 准入 | 同时检查每 owner 8 与每空间 8，先于表项预留和 create/truncate |
| 页表实现 | 保留 f44d870 的根计费；引入 codex 的初始根登记、回滚测试与探针 |
| 审计预算 | 取 codex 的单域 14336/用户 15360/内核 1024；DG-3-1 原文不改写 |
| DG-3 catalog/索引/跟踪 | 合并双方条目；历史报告各自标注基线，新增本报告作为口径后继 |

`prima-runtime/src/vfs/tests.rs` 同时保留主分支的空间分组测试与 codex 的
owner 局部句柄/旧代次关闭测试；两类测试均通过。

## 验证

以下 Cargo 命令均以 `CARGO_NET_OFFLINE=true` 运行；QEMU 为 BIOS、单核 TCG，
SMP 专项使用 MTTCG 2/4 vCPU。

| 命令 | 结果 | 范围 |
|---|---|---|
| `cargo test --workspace` | PASS：1303 passed / 0 failed / 1 ignored（kernel 613） | host |
| `cargo xtask lint` | PASS：fmt、clippy `-D warnings`、裸机构建、56 文件零 unsafe、S6-X3 | host/构建 |
| `PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -q -p xtask --features linux-probe -- test` | PASS：`full BIOS suite: 36 programs, 72 runs` | QEMU BIOS |
| `... test-linux` | PASS：两轮全部 case 与 pinned/applets/probes/pthread/fork_exec/syscall_matrix | QEMU + Linux 差分 |
| `... test-linux-proxy` | PASS：`abi=2 boots=2 ... negatives=7` | QEMU |
| `cargo run -q -p xtask --features sched-percpu-probe -- test-sched` | PASS：`-smp 2/4` 各两轮，`deadline=1` | QEMU，MTTCG |
| `cargo run -q -p xtask --features shootdown-probe -- test-shootdown` | PASS：`-smp 2/4` 各两轮，`table_quota=1`、`ack_deadline=1` | QEMU，MTTCG |
| `PRIMA_GATE_AUDIT_SITE=dispatch ... test-gate-audit` | PASS：两轮 `exit=35`、`unchanged=1` | QEMU |
| `python3 scripts/docs.py self-test` / `build` / `check` | PASS | 文档 |

## 限制

1. **内核空间聚合仍与 Process 1:1**：当前 `cap_space` 为 Process 信息，线程共享、
   fork 子为新空间；本合并不声称 fork 家族合计配额。owner 0 旧路由共用一个客户端
   额度且不绑定空间。
2. **全局 9**：另一 owner 仅余一槽；更多客户端需等待或回收，未实现额度转移。
3. **未重跑 `test-musl`**：本次合并未运行 musl host/定向矩阵；F1 由完整套件覆盖。
4. **审计只重跑 dispatch 注入点**：其余故障注入点沿用 codex 报告的基线证据。
5. **完整套件为合并后单次运行**：未对同一源码哈希重复多轮；历史报告的证据仍在
   各自基线解释。
6. **DG-5 未接入**：WAL 编解码仍未被服务调用；恢复协议与监督者未实现。

## 阶段/profile 影响

DG-3 的现有资源路径在合并后统一；DG-3 不整体关闭，7-A/7-C 不勾选。DG-4-1、
DG-3-3、DG-5-0/1/2a 的已提交证据保持其基线范围；本报告只声明合并后的集成结果。
