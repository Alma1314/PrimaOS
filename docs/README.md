---
id: docs-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-31
---

# PrimaOS 文档中心

PrimaOS 以对象能力机制承载原生运行时和可替换的 OS personality。查当前进度、退出条件与阻塞，请直接打开[阶段跟踪表](authority/implementation-stages.md)。

[首次阅读](#首次阅读) · [子系统主题](architecture/topics/README.md) · [权威来源](#权威来源按问题分工) · [全量目录](architecture/catalog.md) · [离线检索](#离线检索)

## 按任务进入

| 任务 | 从这里开始 | 下一步 |
|---|---|---|
| 理解系统 | [系统与代码地图](architecture/system-map.md) | [术语表](architecture/glossary.md) · [接口与编号](architecture/interfaces.md) · [操作系统对照研究](architecture/os-references.md) |
| [多架构重构记录](superpowers/reports/2026-12-23-multiarch-refactor.md) | [工作区与公共内核设计提案](superpowers/specs/2026-12-23-multiarch-refactor.md) | [分批实施与验收计划](superpowers/plans/2026-12-23-multiarch-refactor.md) |
| 构建、运行与排错 | [开发与验证手册](architecture/development.md) | [证据规则](architecture/evidence.md) · [实跑报告](superpowers/reports/README.md) |
| 修改实现 | [主题地图](architecture/topics/README.md) | [规格](superpowers/specs/README.md) → [计划](superpowers/plans/README.md) → [失败与后继报告](superpowers/reports/README.md) |
| 修改 OS personality | [LibOS 布局与边界](architecture/topics/libos.md) | [兼容台账](superpowers/compat/README.md) · [应用与 ABI](architecture/topics/compatibility.md) |
| 处理跨层故障 | [资源配额与撤销](architecture/topics/resources.md) | [恢复与重放](architecture/topics/recovery.md) · [设备与驱动](architecture/topics/devices.md) |
| 核对许可和来源 | [许可证](architecture/licensing.md) | [Asterinas 来源与边界](architecture/asterinas-provenance.md) |
| AI 接手任务 | [检索协议](architecture/ai-retrieval.md) | [主题路由](architecture/topics.json) · [机器目录](catalog.json) |
| 维护文档 | [操作手册与模板](architecture/documentation-maintenance.md) | [治理契约](superpowers/specs/2026-10-23-documentation-system-design.md) · [生命周期台账](lifecycle.json) |

### 按阶段查阅

| 关注范围 | 阅读顺序 |
|---|---|
| 阶段 0–4 | [抽象语义](architecture/topics/semantics.md) → [启动](architecture/topics/boot.md) → [能力与 IPC](architecture/topics/capability-ipc.md) → [命名、时间与审计](architecture/topics/namespace-time-audit.md) → [原生运行时](architecture/topics/runtime.md) |
| 阶段 5–6 | [POSIX 签署范围](../archive/reports/2026-10-27-stage5-exit-signoff.md) → [Linux 签署范围](superpowers/reports/2026-12-18-stage6-exit-signoff.md) → [逐项兼容台账](superpowers/compat/README.md) |
| 阶段 7 | [九轨范围裁决](superpowers/specs/2026-10-31-stage7-scope-decisions.md) → [执行依赖](superpowers/plans/2026-11-06-stage7-execution.md) → [阶段跟踪](authority/implementation-stages.md) |
| 阶段 7.1 | [联合回归计划](superpowers/plans/2026-12-21-stage7-1-consolidation.md) → [分项报告](superpowers/reports/README.md#阶段-71) → [联合实跑与交接检查](superpowers/reports/2026-12-29-stage7-1-joint-validation.md) |
| 后续提案 | [阶段 8–10 与独立研究方向](superpowers/plans/2026-12-21-post-stage7-roadmap.md) |

## 首次阅读

先读本页权威分工，再读[系统与代码地图](architecture/system-map.md)；白皮书重点读摘要、§3 研究假设、§4 分层、§14 可证伪标准与§19 非目标，原语规范先读§1–6、§16 全局不变量与§18 细化要求。最后由阶段跟踪进入当前出口评审及其限制。

| 工作 | 最小充分上下文 |
|---|---|
| 内核机制 | 主题原语、对应 W 不变量、kernel/prima-x86_64-ostd 边界、后继整改 |
| 原生运行时/服务 | runtime 主题、ABI/协议定义、阶段 4 收口与复核 |
| C/musl 或其它 personality | libos/compatibility 主题、profile、兼容台账、探针与补丁 |
| 模型/证明 | semantics 主题、Lean 映照契约、明确的证明边界 |
| 项目评审 | 阶段退出条件、签署报告、后续整改、活跃问题 |
| 文档维护 | 治理规范、维护手册、[设计](architecture/templates/spec.md)/[计划](architecture/templates/plan.md)/[报告](architecture/templates/report.md)/[决策](architecture/templates/decision.md)模板 |

修改前用主题包定位契约、实现、报告及前序失败；交付顺序和验证命令见[维护手册](architecture/documentation-maintenance.md)与[开发手册](architecture/development.md)。原入门页和两层目录介绍已合入本页，删除理由与恢复身份见[2026-11-27 合并记录](../archive/reports/2026-11-27-documentation-consolidation.md)；近期索引去重与跨层主题补齐见[2026-12-04 整理记录](superpowers/reports/2026-12-04-documentation-routing-cleanup.md)。

## 权威来源按问题分工

| 问题 | 权威来源 | 使用限制 |
|---|---|---|
| 研究目标、层次、阶段定义 | [Prima OS 白皮书](authority/prima-os.md) | 研究目标不能直接当作已实现能力 |
| 抽象状态、原语、不变量、失败语义 | [COSIR 原语规范](authority/cosir-primitives.md) | POSIR 抽象契约不等同于机器 ABI |
| 当前阶段、退出勾选、活跃阻塞 | [Prima OS 实现阶段](authority/implementation-stages.md) | 报告通过不能自动替代阶段签署 |
| 某切片的设计约束 | [specs 索引](superpowers/specs/README.md) | 先确认该文档是提案、冻结契约还是已被局部修订 |
| 当时的执行步骤 | [plans 索引](superpowers/plans/README.md) | 计划中的“尚未实现”描述属于当时基线 |
| 实际运行、修复、失败和复核 | [reports 索引](superpowers/reports/README.md) | 按范围与后续整改链解释 |
| API 兼容状态、符号调用链 | [compat 索引](superpowers/compat/README.md) | supported 只覆盖登记的 profile 与测试集 |
| Lean 与 Rust 模型字段映照 | [Lean README](../lean/README.md) | 只覆盖其中明确建模的对象与定理 |

实现和规范冲突时，记录偏差；不要把代码自动提升为规范。多个报告冲突时，读取明确的后继整改关系；不要仅按日期挑一篇。

## 文档布局

| 位置 | 内容 |
|---|---|
| 仓库根目录 | [项目介绍](../README.md)、[协作约束](../AGENTS.md)、三份权威文档及 [AI 入口](../llms.md) |
| docs/architecture | [架构地图](architecture/system-map.md)、[子系统主题](architecture/topics/README.md)、手册与模板 |
| docs/superpowers | [规格](superpowers/specs/README.md)、[计划](superpowers/plans/README.md)、[报告](superpowers/reports/README.md)、[兼容台账](superpowers/compat/README.md) |
| 生成与恢复 | [分类目录](architecture/catalog.md)按类型和月份浏览；[机器目录](catalog.json)记录路径、章节和哈希；[生命周期台账](lifecycle.json)记录退役与恢复 |

## 离线检索

在仓库根目录运行：

```sh
python3 scripts/docs.py pack process
python3 scripts/docs.py pack libos --json
python3 scripts/docs.py topic process
python3 scripts/docs.py search 'ISSUE-FORK-CONTINUATION-001' --limit 5
python3 scripts/docs.py search 'fork' --kind report --class verified --json
rg -n 'SYS_FORK|space_of' arch/x86_64/kernel/src libos/linux/c
```

`pack` 为主题生成单页上下文包：来源、生命周期、状态类、摘要和章节行范围。主题路由提供精选材料，全文检索覆盖所有源文档。机器目录记录所有 Markdown 标题的起止行与有界摘要；按需读章节，无需把整个历史档案载入上下文。

## 编写与废弃入口

先更新既有权威来源；需要新工件时用[模板与维护手册](architecture/documentation-maintenance.md)。文档的 status 与生命周期独立：历史报告不等于失效，current 不等于批准。默认检索排除 deprecated，但保留历史证据；`search --lifecycle all` 可读全部保留材料，`inspect <旧路径>` 查询删除记录。[生命周期台账](lifecycle.json)保留删除理由、替代入口、原身份与可验证的 Git 恢复版本。
