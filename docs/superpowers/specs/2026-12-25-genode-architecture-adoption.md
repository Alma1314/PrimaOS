---
id: design-genode-architecture-adoption
kind: specification
authority: architecture-adoption-proposal
status: proposal
lifecycle: current
updated: 2026-12-25
---

# Genode 借鉴提案：服务委托与资源回收

## 范围与效力

依据[系统对照研究](../../architecture/os-references.md)选取[Genode 会话资源交易](https://genode.org/documentation/genode-foundations/25.05/architecture/Resource_trading.html)作为参考。以 PrimaOS [原语规范](../../authority/cosir-primitives.md)和[阶段范围](../../authority/implementation-stages.md)为准。[综合路线图](../plans/2026-12-21-post-stage7-roadmap.md)已列入评估，尚未执行试验，不引入上游代码或修改 ABI、原语和退出条件。

## 阶段 7-C 与 7.1 的问题

沿 [DG-0 文件请求责任链](2026-12-03-dg0-resource-lifecycle.md)，跟踪一个客户端经代理向共享服务提交的一次写请求。另设正常客户端作为对照。逐次记录付款主体、请求标识、队列槽数、缓冲字节数与实际释放点。用 Nemesis 的资源归属问题检查代理工作由谁承担。

### P0 组件架构、资源委托与配额管理

画出客户端、代理和服务的委托图，逐边标注谁批准额度、谁使用资源、谁负责回收。将下表中的每次扣款和归还映射到对应的边。

## 计量与反例

|场景|应核对的结果|
|---|---|
|额度恰好足够，正常完成|按资源类别核对预留、占用和归还，避免将同一缓冲的多处引用重复计费|
|只差一个队列槽|按原契约拒绝，已预留资源回退，对照客户端额度不变|
|提交后客户端退出|区分会话关闭与底层释放。尚有设备访问时登记在途责任，确认结束后仅归还一次|
|重复完成或服务重启|按请求身份识别迟到事件，不能给新会话增加额度|

宿主测试逐事件核账，按同一单位检查初始占用加累计扣款减累计归还等于当前占用。QEMU 用两个客户端检查耗尽隔离和恢复后的余额。注入漏还与重复归还，分别检查残余占用和超额返还。无法识别在途责任主体时先补观察点，禁止据余额推断 DMA 已停止。

### P1 对照研究：Nemesis

固定请求大小、队列容量和测量窗口，分别运行单客户端与双客户端争用场景。对照正常客户端的吞吐量、P99 延迟和代理资源计费，记录样本数和超时数。未冻结 QoS 阈值前只报告观测差异。

## 重审与证据

先复核[前序报告](../reports/2026-12-20-7c-quota-completion.md)的配置与限制。若操作语义、观察字段或故障模型变化，重新核对映射。按[证据规则](../../architecture/evidence.md)记录候选提交、输入、正反例和遗漏项。观察不足时保留最小复现并标为待验证。
