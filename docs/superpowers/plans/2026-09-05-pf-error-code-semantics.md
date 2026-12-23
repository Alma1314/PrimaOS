# PF error-code capture + write-protect semantics (slice C continuation) Implementation Plan

[原设计](../specs/2026-09-05-pf-error-code-semantics-design.md) · [历史全文与恢复版本](../reports/2026-12-21-documentation-body-review.md) · [阶段跟踪](../../authority/implementation-stages.md)

## 历史实施顺序与边界

这是早期内核布局的执行草案。现行特权边界见[启动主题](../../architecture/topics/boot.md)，不可直接复用原模板中的内联汇编位置。

1. 先验证 FaultClass 译码表和事件名称。缺页写入的 P=0、W/R=1 仍归 not_present，避免误判为 write_protection；保留 other 分支。
2. 在 vector 14 入口弹出错误码或修正返回地址之前保存硬件错误码。原模板六次 8 字节压栈后的错误码和 RIP 偏移分别为 48、56，仅适用于该历史入口布局。
3. 读取 CR0.WP 位 16，并让 page_fault_ready 携带 addr、err、class。xtask 重解析字段，比较分类与原始错误码，覆盖旧格式与畸形输入。
4. BIOS 双轮区分确定的未映射路径与有条件的写保护观察。只有 WP=1 且可触发已映射只读页写入时才记录后者；不能修改页表伪造见证。

范围不含大页枚举、自建页表、ring3 异常递送、exc_resume、完整 IRQ/PIC 分派或细化证明。原设计保留逐项测试与工件要求。
