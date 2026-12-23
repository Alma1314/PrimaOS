---
id: report-documentation-routing-cleanup
kind: report
authority: documentation-cleanup-evidence
status: validated-with-limits
lifecycle: historical
updated: 2026-12-04
---

# 文档索引去重与跨层主题补齐

## 结论与范围

移除导航中的陈旧实现快照和重复配额数字，补充资源、恢复及设备三个主题包，并把文档中心、计划/规格/报告入口与机器路由接到同一阅读链。本轮只维护文档，没有修改 OS 行为、阶段退出勾选、profile 或 Lean 映照。

保留全部既有契约、决策、失败和实现报告；本次移除的是导航中的重复内容，没有删除独立文档，也没有新增退役身份。已有 deprecated 材料仍承载错误假设与纠偏上下文，不能因日期早或篇幅长直接删除；既有删除恢复继续由[生命周期台账](../../lifecycle.json)维护。

## 基线与依据

- 基线：`efc55316b8f16e71654fa2e4c418770b40e5ade1`；开始时工作树干净。
- 初始检查：`python3 scripts/docs.py check`，exit 0，539 documents。
- 规则：[文档治理契约](../specs/2026-10-23-documentation-system-design.md)、[维护手册](../../architecture/documentation-maintenance.md)、[AI 检索协议](../../architecture/ai-retrieval.md)。
- 前序：[2026-11-27 合并与压缩](../../../archive/reports/2026-11-27-documentation-consolidation.md)；本轮补近期跨层入口，不重新裁决前序证据或退役决定。

## 移除与纠偏

| 位置 | 原问题 | 本轮处理与依据 |
|---|---|---|
| [Specs 索引](../specs/README.md) | 连续追加实现快照，例如 SMP 仍写“未启动 AP”、P2b 仍待接线、DG-5 组模型仍未实现；正文与后继报告已发生分化 | 移除重复进度段落，改为按问题分组的来源表；352 行压缩为 251 行，原 154 个链接目标全部保留。状态从阶段跟踪、规格正文与对应报告读取 |
| [runtime 主题](../../architecture/topics/runtime.md) | 将 P2a 时点的 host/lint 范围当作当前代理通路状态 | 改指 [P2b 收口](../../../archive/reports/2026-11-18-p2b-closeout.md)与 [P3 收口](../../../archive/reports/2026-11-25-p3-closeout.md)，区分默认 BIOS 与代理/异步专项，不扩大组织级签署 |
| libos、vfs、memory、namespace-time-audit 四个主题 | 逐字复制 OFD/页表帧/审计常数，且继续写“跨 Process 共享域聚合未实现”，遗漏合并后的能力空间聚合 | 删除常数副本，保留 DG-3 契约及前序报告链接，追加[合并口径复核](2026-12-04-codex-dg3-merge.md)；区分 owner 局部号、能力空间与 fork 家族 |
| [开发手册](../../architecture/development.md) | PE 探针仍描述手写导入桩；缺恢复、shootdown 与每 CPU 调度专项入口 | 根据 [WIN-M3 部分报告](../../../archive/reports/2026-11-27-windows-m3-loader-runtime.md)更正 DLL/转发链范围；核对 `xtask/src/main.rs` 的实际命令与 feature 后补表，不宣称已完成 Windows 兼容 |

## 补充与组织

| 新主题 | 契约/报告主线 | 刻意保留的边界 |
|---|---|---|
| [resources](../../architecture/topics/resources.md) | DG-0 生命周期、DG-1 时间、DG-2 撤销、DG-3/STAB-4 配额与合并链 | 计量单位、完成点、局部耗尽/全局 fail-stop、host/guest/Lean 不混同 |
| [recovery](../../architecture/topics/recovery.md) | DG-5 WAL、请求表、Store 接线、去重/QUERY、回收、监督与服务组 | 会话重连、服务重启、管理器重启及整机持久化分别取证；组模型不冒充 Task 终止接线 |
| [devices](../../architecture/topics/devices.md) | DRV 计划、DG-7、DRV-0、PCI 解析、FS-R/RedoxFS 前置 | 平台输入、host 解析与真实访问分开；无 IOMMU 不证明 DMA 隔离 |

[topics.json](../../architecture/topics.json)新增三个精选机器路由（12/12/9 个来源），完整分片链保留在主题正文。原有 runtime/process 与四个配额相关主题追加后继来源；没有用新主题替换原有检索身份。

文档中心、`llms.md`、主题地图及 specs/plans/reports 索引同步入口。boot/process/vfs/runtime 加交叉链接；process 增补 DG-6 事务契约入口。生成目录仅由 `docs.py build` 更新。

## 命令与结果

原始输出只留 `/tmp/`；下表为本轮实跑，引用的 OS 实现报告不计入本轮 PASS。

| 检查 | 本轮结果与范围 |
|---|---|
| `python3 scripts/docs.py self-test` | PASS，exit 0；解析、检索、确定性、生命周期、Git 恢复与变更守卫 |
| `python3 scripts/docs.py build` | PASS，exit 0；543 documents，两个目录由脚本生成 |
| `python3 scripts/docs.py check` | PASS，exit 0；目录新鲜度、ID、主题、路径与锚点 |
| `python3 scripts/docs.py check --base efc55316b8f16e71654fa2e4c418770b40e5ade1` | PASS，exit 0；新增文档元数据与基线变更守卫 |
| 三个新增主题 `pack --json` 与 `search --json` | PASS，exit 0；逐项检查主题 ID、来源/代码/测试路径；owner_space / ServiceGroupId / PCI 检索分别返回 5/2/5 项 |
| Specs 索引链接集核对 | 旧 154 个目标全部保留；只改变导航标签与组织，不改被引正文 |
| `CARGO_NET_OFFLINE=true cargo test --workspace` | PASS，exit 0；1348 passed、0 failed、1 ignored；仅 host 回归 |
| `CARGO_NET_OFFLINE=true cargo xtask lint` | PASS，exit 0；fmt、Clippy `-D warnings`、裸机构建、57 文件零 unsafe 与 S6-X3 边界 |
| `git diff --check` | PASS，exit 0 |

另将新目录与基线目录逐项比对：原 539 个文档路径/id 全部保留，只新增三个主题和本报告。各主题 `pack` 包含 guide 自身，因此输出来源为 13/13/10 项，较人工 sources 数各多一项。

检索命令使用 `python3 scripts/docs.py pack <resources|recovery|devices> --json`（分别执行）与 `python3 scripts/docs.py search <owner_space|ServiceGroupId|PCI> --limit 5 --json`（分别执行）。

编写期间先生成主题并建立索引，首轮 `check` 因本报告尚未创建而报三处 missing target；随后补入本报告，不通过忽略断链处理。该次失败属于文档编写中间状态。

## 限制与重审

本轮是导航与文档一致性审查，没有重跑 QEMU、Linux/Windows 差分或 Lean，也没有逐份重审 539 份既有文档的全部技术主张。新增主题对实现状态的描述来自注明范围的报告记录；本轮 Rust 命令结果单列，不替代机器验收。

远端链接未联网验证。阶段跟踪继续作为唯一当前状态入口，本轮不为纯导航变更新增 OS 验收结论。若后继报告、域计费、请求身份、段布局、平台或默认后端变化，更新所属契约/证据及主题路由；索引仅保留来源导航，避免重新累积一套实现快照。
