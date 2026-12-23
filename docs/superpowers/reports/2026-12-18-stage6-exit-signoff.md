---
id: report-stage6-exit-signoff
kind: report
authority: stage-signoff-record
status: signed-with-limits
lifecycle: current
updated: 2026-12-18
---

# 阶段 6 出口签署（SPEC-153）

> **签署记录**：2026-12-18，由项目所有者授权执行（用户指示“阶段 6签署”）。
> 本报告是阶段 6 的签署工件与证据包；签署范围严格限于下文“签署范围”。
> 不表示完整 Linux 兼容、任意静态 ELF 支持、安全强化、阶段 7 结论或外部第三方认证。

## 结论与范围

阶段 6（Linux x86_64 静态 ELF）在**有界 Linux profile v1** 范围内满足退出条件：

- [Linux profile v1](../compat/stage6-linux-profile-v1.md) 与
  [D12 白名单](../compat/stage6-static-whitelist.md)继续有效，覆盖的
  `busybox-static 1.36.1` 六个 applet 加两个自写探针（共八成员）按原字节运行；
  profile 逐入口为 `partial`，未实现项明确 `unsupported`；
- 交付项 S6-D1–D5 与退出条件 S6-X1–X4 按本报告范围确认（已在 2026-11-04 技术退出
  勾选）；本次签署不改变其实现或证据版本；
- [阶段 6–7 前置裁决](../specs/2026-10-28-stage6-7-release-decisions.md) D11–D16
  不变：动态链接留阶段 7（7-E），D14 的双域人格桩只是有界探索、不是 7-A 交付，
  D15/D16 的 SMP 与阶段 7 子轨约束继续有效；
- 阶段 6 的状态更新为**已满足退出条件并完成出口签署（2026-12-18，SPEC-153）**；
  阶段 7 维持进行中，九条子轨退出条件均未勾选，不因本次签署改变。

**签署性质**：这是项目所有者（作者）授权落盘的签署记录，依据工作区内的技术复核与
整改链，不是组织外第三方认证，也不把工作区 AI 复核称作独立组织级评审。

## 签署范围

### 1. 冻结 profile 与明确不受支持

[Linux profile v1](../compat/stage6-linux-profile-v1.md) 与
[D12 白名单](../compat/stage6-static-whitelist.md) 冻结范围包括：

- 冻结白名单成员（`true`/`echo`/`cat`/`ls`/`uname`/`sort` 与 P1/P2）在同一未修改
  制品上与 pinned Linux 6.8.0-31 guest 的命名差分通过；M3/M4 额外矩阵不扩白名单；
- 可用范围限于 profile v1 表内列出的 Linux 号、命名变体和边界；其余号和合法但
  未实现的变体返回确定 `-ENOSYS`，原号/参数/cookie/终结值经生产 Gate 链审计；
- 明确不接受：其它 clone 进程变体、任意 VFS 大文件 exec、rusage/job control/SIGCHLD
  及 wait 信号打断、XSAVE/AVX/CET、备用信号栈/实时信号队列、robust-list/rseq、
  网络、文件写入、动态链接、磁盘持久化及完整 `/proc`；不承诺完整 POSIX/Linux 兼容；
- 后续 [RedoxFS 默认替换](2026-12-06-redoxfs-default-replacement.md) 只改变 Store/
  Linux Local 的文件后端，不扩张本 profile 的 API/变体支持，也不提供跨重启/fsync
  持久化承诺；
- 资源仍有界（审计池 16384 条、通用能力历史 1280 项、每家族 4 进程×8 线程、
  Gate 队列 8 等）；RV-1 后继解除交付对通用历史槽的累计占用，但保留只追加历史、
  CapId 单调、句柄代次与审计 fail-stop；不承诺无限运行。

### 2. D13 书面弱化声明

依据 D13：本系统在阶段 6 范围内**无 ASLR、无可信 canary、无密钥**；`AT_RANDOM`
是公开确定性常量（`PRIMA-RND-16BYTE`），任何“抗利用”论证不得引用它。canary 只提供
“栈溢出检测”这一完整性作用，且其值可预测；不宣称任何安全缓解。

### 3. S6-X3 限定范围

S6-X3 只按有界范围成立：Gate 递送路径与 COSIR 不包含新增 Linux 专属对象/syscall
语义；阶段 5 起既有原生 `clone_call` 的 11 个 `CLONE_*` 适配已登记为偏差，窄口径
personality 源码守卫只挡回归，不外推为整个内核没有 Linux 形状适配或 Rust 语义证明。

### 4. 交付与退出条件确认

| 项 | 处置 | 边界 |
|---|---|---|
| S6-D1 | 静态 ELF 加载器与 Linux 初始栈 | 冻结制品真实 PT_LOAD/BSS 与 8 页栈双轮通过；失败回收按契约 |
| S6-D2 | OS 中立 syscall/exception 递送 | 73–89、代理复制/上下文/生命周期、G1–G4 与七审计停止边界双轮通过；TCG 分段计量不承诺硬件延迟 |
| S6-D3 | 版本化 Linux LibOS profile | v1 按命名观察与 partial/unsupported 冻结 |
| S6-D4 | futex/TLS/进程环境 | P1/P2、静态 pthread 与 fork/exec/wait 矩阵双轮通过 |
| S6-D5 | 未修改静态 ELF 白名单与测试镜像 | D12 八成员原字节在 pinned Linux/Prima 通过；额外 M3/M4 不扩白名单 |
| S6-X1 | 白名单静态 ELF 无需修改可运行 | D12 八成员双轮通过 |
| S6-X2 | 支持 syscall 与参考 Linux 差分 | v1 命名变体与 M3/M4 矩阵双轮通过；非全参数空间等价 |
| S6-X3 | HexArc/COSIR 不新增 Linux 语义 | 按本报告第 3 节限定范围；既有原生 clone 适配偏差保留登记 |
| S6-X4 | 未支持 syscall 确定且可审计失败 | ENOSYS 原号/参数/cookie/结果与一次性终结核对通过 |

## 证据链与当前复核

本签署基于以下已存在证据，并保留其失败、整改与限制；未改写历史报告：

| 证据 | 结果与范围 |
|---|---|
| [统一验收（2026-11-02）](../../../archive/reports/2026-11-02-stage6-process-and-differential.md) | host 1118/1119、lint、TCB、G1–G4、七审计停止边界、同 ELF 11 项双轮差分、Lean 11 jobs、D14 桩与完整 BIOS 36 程序/72 轮通过；阶段 6 技术退出 4/4 |
| [实现复核（2026-11-06）](../../../archive/reports/2026-11-06-stage6-implementation-review.md) | 独立复现 host 1118/1119、lint/TCB、同 ELF 差分与 72/72；登记 RV-1–RV-7（2 中/4 低/1 风险），不改变技术结论 |
| [RV-1–RV-7 整改](../../../archive/reports/2026-11-06-stage6-review-remediation.md) | RV-2 审计槽按 4×8 推导为 32、RV-5 输入游标有界切片、RV-3/4 文档漂移修正、RV-6 合并 88 项 FROZEN、RV-7 接入 personality 守卫；RV-1 先登记≤1279 边界 |
| [RV-1 审计承载后继](../../../archive/reports/2026-11-06-gate-request-audit-history.md) | 交付请求根存入既交付审计，解除通用历史槽累计上限；host 1125/1126、Linux 11×2、72/72 与七边界通过；历史仍只追加、审计池仍有界 |
| [阶段 0–6 跨层整改](../../../archive/reports/2026-11-06-stage0-6-review-remediation.md) | 修复 R1–R8（线程 holder、旧代次容器、直投唤醒审计、Task 创建预检、Linux 共享 SIG_IGN、writev 进度、Path::extend、Namespace 局部计数）；host 1132/1133、同 ELF 差分、Gate/停止边界、D14、72/72 通过；源码细化因缺锁定 Aeneas 未重跑，保留不变 |
| 当前 HEAD 复核（2026-12-18） | `cargo test --workspace` **1488 passed / 0 failed / 1 ignored**；`PRIMA_LINUX_ELF=/usr/bin/busybox cargo test --workspace --features xtask/linux-probe` **1489 passed / 0 failed / 1 ignored**；`cargo xtask lint` PASS（fmt、clippy -D warnings、裸机构建、零 unsafe、S6-X3 守卫）；`PRIMA_LINUX_ELF=/usr/bin/busybox cargo run -p xtask --features linux-probe -- test-linux` PASS：pinned Linux 参考 11 项与 Prima 每项双轮通过（同 ELF、stdout/stderr/status/审计相符） |

当前 HEAD 复核在 `6808e6b` 之后工作树（含阶段 7 已提交实现）上运行，输入 busybox
`sha256=dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`，
pinned Linux 6.8.0-31 参考 guest 缓存存在；本次未重跑完整 BIOS 36/72 与 G1–G4/七审计
停止边界，这些仍按 2026-11-06 报告基线解释。

## 失败、反例与限制

- 历史失败与首轮失败均保留在原报告：统一验收中的 workspace/COW/wait/镜像/30 秒门限
  诊断，整改中的审计容量、坏游标、Gate 交付历史上限与完整套件首轮失败；
  2026-11-06 审查登记的 RV-1–RV-7 已按报告处置或留后继，未以签名抹去。
- 阶段 6 证据为单核、QEMU TCG（无 KVM/实机）；性能数字只是观测，不构成延迟门槛。
- profile v1 的 `partial` 行和 `unsupported` 集合不等于完整 Linux；白名单之外的静态
  ELF、动态链接、写盘/网络、实时信号、XSAVE/AVX、任意大文件 exec 与完整 `/proc`
  不因本签署获得支持。
- S6-X3 仅证明有界的 Gate/COSIR 边界与源码守卫；既有原生 `CLONE_*` 适配仍存在，
  不能外推为全仓库无 Linux 形状代码。
- 资源仍有界：审计池耗尽仍全局 fail-stop；请求根历史改为审计承载但长度线性查找，
  不宣称一般性能或无限服务；`gate_wait` 交付别名派生仍受通用历史预算约束。
- 本签署不重开阶段 7 的任何退出条件，也不把阶段 7 已有 DG-5/DG-7 等切片计作阶段 6
  退出证据；阶段 7 九轨仍未勾选。

## 阶段与冻结影响

- 阶段 6 状态：**已满足退出条件并完成出口签署（2026-12-18，SPEC-153）**；
  S6-D1–D5 / S6-X1–X4 的勾选维持并在阶段跟踪标注签署范围。
- profile v1 与 D12 白名单冻结不变；新增变体或更宽主张须发 v2 并重新评审。
- D11/D13/D14/D15/D16 及阶段 6–7 裁决不变；阶段 7 继续进行中，九轨未勾选。
- 重审触发：白名单输入/属性变化、profile 入口或变体变化、Gate 协议/审计或历史存储
  变化、资源上限变化、S6-X3 边界变化，或阶段 7 引入共享 root/SMP/第二 personality
  后重新评估阶段 6 回归。

## 后继关系

- 前序：[阶段 6 统一验收](../../../archive/reports/2026-11-02-stage6-process-and-differential.md)、
  [实现复核](../../../archive/reports/2026-11-06-stage6-implementation-review.md)、
  [RV 整改](../../../archive/reports/2026-11-06-stage6-review-remediation.md)、
  [请求审计历史后继](../../../archive/reports/2026-11-06-gate-request-audit-history.md)、
  [跨层整改](../../../archive/reports/2026-11-06-stage0-6-review-remediation.md)。
- 阶段 7 入口：[阶段 7 启动](../../../archive/reports/2026-11-06-stage7-start.md)与
  [执行计划](../plans/2026-11-06-stage7-execution.md)。
- 本次：[阶段跟踪](../../authority/implementation-stages.md)、
  [profile v1](../compat/stage6-linux-profile-v1.md)、
  [报告索引](README.md)。
