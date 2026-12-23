---
id: report-documentation-consolidation-20261220
kind: report
authority: documentation-cleanup-evidence
status: validated-with-limits
lifecycle: historical
updated: 2026-12-20
---

# 历史计划合并、启动模板压缩与 WAL 导航整理

## 基线与取舍

基线 `f37a13d88ef0e0810c8986ef4042989263985481`，初始工作树干净。按[治理契约](../specs/2026-10-23-documentation-system-design.md)与[维护手册](../../architecture/documentation-maintenance.md)检查全文、`inspect`、裸路径、索引和主题路由。延续[前次合并](../../../archive/reports/2026-11-27-documentation-consolidation.md)与[导航整理](2026-12-04-documentation-routing-cleanup.md)。本次仅维护文档，不新增 OS 运行证据，不改变阶段勾选、ABI、profile 或证明范围。

## 退役路径与承接范围

旧路径相对 `docs/superpowers/plans/`。完整旧身份、SHA-256、原文提交与承接路径已录入[生命周期台账](../../lifecycle.json)。

| 退役文件 | 依据与保留内容 |
|---|---|
| `2026-08-07-exc-resume-slice.md` | 初建步骤没有独立运行记录。[原设计的历史小节](../specs/2026-08-07-exc-resume-design.md#初建计划与纠偏)保留九类测试目标、短帧及占位授权问题、纠偏与后继证据。前次压缩记录仍保留 978 行版本的哈希。 |
| `2026-12-06-redoxfs-block-persistence.md` | 五步操作重复后端主计划和独立实施报告。[主计划](../plans/2026-12-05-redoxfs-full-replacement.md#真实盘闭环执行顺序)保留原基线、实施顺序、双屏障及验收边界。保留同名[契约](../specs/2026-12-06-redoxfs-block-persistence.md)与[报告](2026-12-06-redoxfs-block-persistence.md)。 |

## 保留原路径的压缩

下表 SHA-256 对应基线版本。两份计划均保留原作者 Self-Review，删除逐行代码、提交脚本和预填阶段记录。其他十份早期计划仅移除重复的外部工作流指令。已废弃的页表草案及纠偏理由仍保留。报告索引将 43 个 WAL 波次（3–45）按问题归类，原始证明、失败、限制及监督者记录仍可逐份查阅。

| 原路径 | 原文 SHA-256 |
|---|---|
| [S1-D3](../../lifecycle.json)（原计划 2026-08-17-physmem-discovery.md，已[合并](../specs/2026-08-17-physmem-discovery-design.md#历史计划与自审)） | `e6986a48623078010a23d93040959606562d8b2cb88fc8bbce1b3113953d36ea` |
| [S1-D4](../../lifecycle.json)（原计划 2026-08-17-page-gdt-idt-trap.md，已[合并](../specs/2026-08-17-page-gdt-idt-trap-design.md#历史计划与自审)） | `6df4f54ff56420a0da47056e3577e2dfa9f794fe40a5554828c001fd65039c18` |

用 `git show f37a13d88ef0e0810c8986ef4042989263985481:docs/superpowers/plans/2026-08-07-exc-resume-slice.md` 取回原文，其他文件替换末尾文件名。外部旧链接无法自动跳转。通过 `python3 scripts/docs.py inspect <旧相对路径>` 查询退役记录，浅克隆需具备相应提交。

## 验证

`python3 scripts/docs.py` 依次执行 `self-test`、`build`、`check` 和 `check --base f37a13d88ef0e0810c8986ef4042989263985481`，退出码均为 0。检查覆盖元数据、目录、链接、主题和 Git 恢复。未运行 OS 或 Lean 测试。
