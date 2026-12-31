---
id: report-documentation-body-review-20261221
kind: report
authority: documentation-cleanup-evidence
status: validated-with-limits
lifecycle: historical
updated: 2026-12-21
---

# 文档正文复核、重复内容合并与历史恢复

## 范围与判据

以 7c3960753a2f63d44a153762810073272e475198 为 Git 恢复基线，扫描时工作树已包含本轮导航和后续路线图。对 docs 下 666 份 Markdown 源文件逐文件读取正文，去除元数据后比较段落、长行和重复标题，再针对命中项核对原文、设计与后继。自动目录不参与正文比较。此方法能定位字面重复，不能穷尽语义相同的改写，也没有重新验证每篇报告的技术结论。

- 主题页按职责归并。启动页保留 Once 和特权封装，资源页承接 DG-3，设备页承接真实盘，语义页承接容器、订阅及审计模型。恢复页按故障范围拆分用例。
- 兼容性主题连到 SPEC-152 与 SPEC-153，保留 M21 时点。阶段 5 状态台账保留 10 月 26 日增量与 27 日验收，符号表保留六条调用链及边界。进程主题用 P2b 交付记录纠正迁移前描述。
- 发现报告与整改报告分别保留。WAL 多波验证脚本虽有重复，但报告各自依赖版本、定理计数、公理审计与负例，保留就地复查所需命令。已弃用的页表草案仍用于解释错误假设。没有将报告中的历史 Open、FAIL 或未签署直接改成成功。

## 合并与退役

两份启动计划已在[前次压缩](2026-12-20-documentation-consolidation.md)中移除大段模板。本次将剩余切片顺序、目标、限制和作者自审保留在设计附录，不再单独维护计划。自审仅代表当时判断。

| 旧文件（相对 docs/superpowers/plans） | 承接位置 |
|---|---|
| 2026-08-17-physmem-discovery.md | [物理内存发现](../specs/2026-08-17-physmem-discovery-design.md#历史计划与自审)，含十项输入、镜像扣减纠偏与事件约束 |
| 2026-08-17-page-gdt-idt-trap.md | [页表与 trap](../specs/2026-08-17-page-gdt-idt-trap-design.md#历史计划与自审)，含 B1–B4、ABI 选择及未决项 |

删除前核对入站链接、裸路径和主题路由。原身份、版本与哈希在[生命周期台账](../../lifecycle.json)。外部旧路径不保证跳转，用 `python3 scripts/docs.py inspect <仓库相对旧路径>` 定位替代材料。

## 保留路径的历史计划

以下旧版中的代码样板、预填通过文本和提交脚本不再作为实施指南。保留目标、反例、关键顺序和范围，整改表中的状态是当时快照。需要复查完整脚本或旧测试名时，在包含基线的仓库执行 `git show 7c3960753a2f63d44a153762810073272e475198:docs/superpowers/plans/<文件名>`，按表核对原始字节。

| 原路径 | 原行数 | 基线 SHA-256 |
|---|---:|---|
| [2026-08-07-blk002-refinement-slice.md](../specs/2026-08-07-blk002-refinement-design.md#bootstrap-初建) | 769 | `87e53d3f143e40ca404833535727127f7175b939712896ef715542b856e4a66e` |
| [2026-08-14-cow-refinement-slice.md](../specs/2026-08-16-primaos-audit-remediation-design.md#cow-组合模型) | 951 | `efa114e6a389c3ce75404608fc16b9de0fe953d405c66072755c1d4b4183bbab` |
| [2026-08-15-tlb-refine.md](../specs/2026-08-16-primaos-audit-remediation-design.md#tlb-缓存模型) | 440 | `0e52801ffa471f0425f49249432333ee725f26ede182731298d1c6871b3ffae3` |
| [2026-09-05-pf-error-code-semantics.md](../specs/2026-09-05-pf-error-code-semantics-design.md#缺页错误码捕获) | 581 | `9111a513b02d477829ba459f8644b8147a84764c153d1cda31274886cee82b3e` |
| [2026-08-12-memseg-refinement-remediation.md](../specs/2026-08-12-refinement-audit-remediation-design.md#memorysegment-整改) | 545 | `ac44aa759142550418d4b763c040095e6955647215c25e75f5c17b3d8116648f` |
| [2026-08-13-exc-resume-security-remediation.md](../specs/2026-08-12-refinement-audit-remediation-design.md#异常恢复整改) | 474 | `fb7b29bb261a88dcfd070aa075119e2a425d9481cdb38d14b129660c243778b2` |
| [2026-08-16-primaos-audit-remediation.md](../specs/2026-08-16-primaos-audit-remediation-design.md#组合状态审计) | 1138 | `e2f446f2d3e6b56e7817770029ab360e5733d6cc1d8cadc7804ecd2cb8d75944` |

## 验证范围

本次只涉及文档、导航与文档工具。检查目录、链接、主题、身份和 Git 恢复，不提供新的 OS、QEMU 或 Lean 证据，不改变签署或冻结范围。

### 检查结果

- `python3 scripts/docs.py self-test`、`python3 scripts/docs.py build`、`python3 scripts/docs.py check`、`python3 scripts/docs.py check --base 7c3960753a2f63d44a153762810073272e475198` 及 `git diff --check` 退出码均为 0。
- 从 docs/README.md 沿 docs 内正文链接遍历，不依赖自动生成目录。原 666 份源文档合并两份并新增本报告，保留的 665 份均可达。14 个主题包均可组装。
- 七份计划原文共 4,898 行，摘要共 183 行。逐份用 Git 原始字节复算表中 SHA-256 与行数；两份合并计划的作者自审逐段比对一致。外部站点、旧深链接和已失效的外部环境未验证。
