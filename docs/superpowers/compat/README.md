---
id: compatibility-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-21
---

# 兼容性台账索引

[文档中心](../../README.md) · [主题地图](../../architecture/topics/README.md) · [规格](../specs/README.md) · [计划](../plans/README.md) · [报告](../reports/README.md)

本目录保存**兼容性状态与有界机器入口台账**：冻结 profile 的 API 行、符号追溯、原生入口号和已知偏差。状态以对应范围的报告、后继整改与 [`Prima OS 实现阶段.md`](../../authority/implementation-stages.md) 为准。

| 文档 | 标题 |
|---|---|
| [stage6-linux-profile-v1.md](stage6-linux-profile-v1.md) | Linux LibOS有界profile v1：逐行partial及命名差分观察，冻结状态见正文 |
| [stage6-gate-native-abi.md](stage6-gate-native-abi.md) | 阶段6实验性Gate与管理入口（73–89；运行范围见各后继报告） |
| [stage6-static-whitelist.md](stage6-static-whitelist.md) | 阶段 6 静态 ELF 白名单（D12 冻结；契约非实现状态） |
| [2026-12-22-stage7-7e-dynamic-whitelist.md](2026-12-22-stage7-7e-dynamic-whitelist.md) | 7-E 双 personality 有界动态链接白名单（解释器/共享库/应用哈希与正反例） |
| [compat-state.md](compat-state.md) | 阶段5当前子集状态与历史基线（按章节区分） |
| [stage5-working-api.md](stage5-working-api.md) | 当前工作逐入口表；运行范围见本轮报告，不升级为完整POSIX支持 |
| [symbol-trace.md](symbol-trace.md) | 符号追溯：最初echo闭包 + M20子系统调用链 |

历史实施顺序见[阶段 5 收尾与阶段 6 入口路线图](../plans/2026-10-22-stage5-completion-roadmap.md)；
该路线图是计划，不改变本目录的兼容状态。

## 使用规则

- `compat-state.md`：API/符号兼容状态；每项须有状态、已知偏差和测试入口。
- `symbol-trace.md`：公开符号 → 调用路径/服务的追溯表。
- `stage6-static-whitelist.md`：阶段 6 白名单的制品、成员与通过判据；成员/版本/哈希变更即新裁决。
- `2026-12-22-stage7-7e-dynamic-whitelist.md`：7-E 有界动态链接白名单；制品/解释器路径/入口 ABI 任一变更即新白名单版本，不扩张静态 profile v1。
- 新增或改变兼容状态时，先更新冻结 profile 或发布新版本，再更新本目录与测试报告。

## 按范围读取

[Linux LibOS profile v1](stage6-linux-profile-v1.md)记录用户态变体、partial/unsupported边界及实际双轮差分；冻结门见正文，不替代阶段5台账。

两表的开头保留早期盘点，不能按首个表格概括整个当前实现。compat-state §5–7 / symbol-trace §5–6记录后继汇总；阶段 5、6 的签署边界分别见 [SPEC-152](../../../archive/reports/2026-10-27-stage5-exit-signoff.md) 和 [SPEC-153](../reports/2026-12-18-stage6-exit-signoff.md)。源码号段以prima-abi为准，历史候选号不得直接用于调用。

2026-10-24 musl 子集与证据见[边界设计](../specs/2026-10-24-musl-port-boundary-design.md)、[验证报告](../../../archive/reports/2026-10-24-musl-port-boundary-report.md)；快照重放输入见 [musl-snapshot.lock.toml](musl-snapshot.lock.toml)。

Windows 的 [M0 基线](../specs/2026-11-26-windows-m0-baseline.md)限定原型输入。[M2 真实 DLL 导出](../../../archive/reports/2026-11-27-windows-m2-real-dll.md)和 [M3 多模块装载](../../../archive/reports/2026-11-27-windows-m3-loader-runtime.md)已超出早期手写桩范围。原型不代表完整 M0–M3 通过。参考环境与后续门槛见[阻断裁决](../specs/2026-11-27-windows-blocker-decisions.md)，本表不登记未冻结的 Win32 兼容状态。

2026-10-27 的[统一报告](../../../archive/reports/2026-10-25-stage0-5-gap-followup.md)记录 68 轮 BIOS、20 项 Linux 参考及 host 检查。早期 planned、UNTEST 标记只描述对应快照。[POSIX profile v2](../specs/2026-10-25-stage5-profile-v2.md)的 30 行均按 partial 解释。
