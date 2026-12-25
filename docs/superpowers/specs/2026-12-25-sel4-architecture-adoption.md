---
id: design-sel4-architecture-adoption
kind: specification
authority: architecture-adoption-proposal
status: proposal
lifecycle: current
updated: 2026-12-25
---

# seL4 借鉴提案：能力引用、撤销与源码细化

## 范围与效力

依据[系统对照研究](../../architecture/os-references.md)选取[seL4 能力教程](https://docs.sel4.systems/Tutorials/capabilities.html)作为参考。以 PrimaOS [原语规范](../../authority/cosir-primitives.md)和[阶段范围](../../authority/implementation-stages.md)为准。[综合路线图](../plans/2026-12-21-post-stage7-roadmap.md)已列入评估，尚未执行试验，不引入上游代码或修改 ABI、原语和退出条件。

## 阶段 7-D 与 7.1 的问题

删除一个持有位置后，还有谁能调用对象？在 COSIR 构造两个持有者、一个派生子能力和一条独立授权。逐步记录持有位置、能力标识、派生边、对象存活情况与实际调用结果。用 EROS、KeyKOS 对照单机对象身份和引用范围，不预设不同内核的同名操作等价。

## 正反例与证明边界

1. 对非结构能力执行 `cap_drop`，检查目标位置清除、子位置与其他记录保持。错误持有者发起操作时，比较完整的调用前后投影，检查拒绝路径没有副作用。
2. 从相同初态另跑选择性撤销。按 7-D 规定的完成点核对受影响引用失效、无关授权仍可调用。分别记录最后一次成功调用和首次拒绝，另查对象回收时点。
3. 在隔离样本中注入误删子位置和遗留旧授权。宿主测试应分别检出过度删除和撤销遗漏。若具体入口与 Lean 模型无法对应，先列差异。

与 [Rattle 试点](2026-12-23-rattle-design-adoption.md)共用账本。把 Rust 到 Lean 的状态投影、成功和失败条件分别登记。有限轨迹对拍不能推出源码细化，涉及硬件失效的结论另需来宾证据。

### P0 内核形式化验证、权限隔离与源码细化

逐项对应内核授权检查、抽象不变量和细化定理，标出仅在模型中成立的性质。

### P1 对照研究：EROS / KeyKOS

只考察单机文件系统中的持久化对象与 Capability 生命周期。保存文件后撤销访问权，重启服务并以新授权重开对象。核对文件身份和内容，验证旧引用不能随对象重开而恢复权限。

## 重审与证据

先复核[前序报告](../reports/2026-12-20-7d-revocation-completion.md)的配置与限制。若操作语义、观察字段或故障模型变化，重新核对映射。按[证据规则](../../architecture/evidence.md)记录候选提交、输入、正反例和遗漏项。观察不足时保留最小复现并标为待验证。
