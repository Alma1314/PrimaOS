---
id: topic-runtime
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-20
---

# 原生运行时、ring3 服务与用户态 I/O

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../authority/implementation-stages.md)

## 解决的问题与检索词

服务发现/协商在哪层？内核怎样摆脱具体服务名？共享 Segment 和受控 I/O 的边界如何验收？

检索别名：prima-runtime, servicemgr, init, service, protocol, EXO, driver, ioport。

## 权威章节与阅读顺序

白皮书§4、§8、§11–12；原语规范§8.1、§9、§15。

先确认阶段跟踪与契约，再按下面链读取设计、计划和报告。历史工件中未开始/未实现的表述只属于其当时基线。

runtime 原型 → 独立服务/管理器/协议切片 → SPEC-130 原生应用与故障隔离收口 → SPEC-149 退出复核。EXO-2D 与 EXO-3M 分别记录 boot manifest 和服务见证从内核退役的后续证据。

## 契约、计划与证据入口

- [Redox 架构借鉴候选](../../superpowers/specs/2026-12-06-redox-engineering-adoption.md)：请求/事件规则、启动依赖与就绪、设备管理分工、设备类别接口及一致连接惯例；仍为提案，不替代现有契约或实现证据。
- [Theseus 架构借鉴评估](../../superpowers/specs/2026-12-20-theseus-architecture-adoption.md)：服务清单与依赖图、计划内热替换、`prima-x86_64-ostd` 类型层候选；仍为提案，不替代现有契约或实现证据。
- [系统可用性与命令行任务闭环计划](../../superpowers/plans/2026-12-01-usable-system-roadmap.md)：稳定性、存储、Shell/PTY、真实网络、管理安装更新与后续桌面的任务依赖及跨重启验收；沿用 FS-R/DRV/LIN/WIN/COS 编号。
- [跨层设计缺口收口计划](../../superpowers/plans/2026-12-01-design-gap-closure.md)：资源生命周期、提交/撤销/回收完成点、配额审计和恢复协议的跨轨依赖；实现偏差与验证缺口分别收口，非运行证据。
- [用户态驱动补齐计划](../../superpowers/plans/2026-12-01-user-drivers-roadmap.md)：管理器按设备绑定授权，块/网服务与驱动 Task 分责；完整故障恢复依赖 7-D/G。候选设备与接口仍待逐片冻结。
- [原生握手与分片事务契约](../../superpowers/specs/2026-10-24-native-runtime-service-design.md)
- [运行时/服务后继验证](../../../archive/reports/2026-10-24-native-runtime-service-report.md)

- [Prima OS.md](../../authority/prima-os.md)
- [2026-09-25-stage4-runtime-api-design.md](../../superpowers/specs/2026-09-25-stage4-runtime-api-design.md)
- [2026-10-13-stage4-ring3-service-manager-design.md](../../superpowers/specs/2026-10-13-stage4-ring3-service-manager-design.md)
- [2026-10-15-exokernel-alignment-design.md](../../superpowers/specs/2026-10-15-exokernel-alignment-design.md)
- [2026-10-16-stage4-closure-report.md](../../../archive/reports/2026-10-16-stage4-closure-report.md)
- [2026-10-17-stage4-exit-review-spec149.md](../../../archive/reports/2026-10-17-stage4-exit-review-spec149.md)
- [2026-10-18-stage1-4-implementation-review.md](../../../archive/reports/2026-10-18-stage1-4-implementation-review.md)
- [2026-10-16-exo2d-manifest-boot-abi-report.md](../../../archive/reports/2026-10-16-exo2d-manifest-boot-abi-report.md)
- [2026-10-17-exo3m-kernel-service-witness-retirement-report.md](../../../archive/reports/2026-10-17-exo3m-kernel-service-witness-retirement-report.md)
- [LibOS 数据通路契约](../../superpowers/specs/2026-11-10-libos-data-path.md)
- [LibOS 数据通路计划](../../superpowers/plans/2026-11-10-libos-data-path.md)
- [P2a 代理会话与受限根视图报告](../../../archive/reports/2026-11-16-stage7-proxy-session.md)
- [P2b 与 holder 模型切片计划](../../superpowers/plans/2026-11-16-p2b-holder-model-slices.md)

## 源码定位

- [staging.rs](../../../prima-user/src/staging.rs) — 生产使用且可 host 验证的路径状态机

- [lib.rs](../../../prima-runtime/src/lib.rs)
- [transport.rs](../../../prima-runtime/src/transport.rs)
- [protocol.rs](../../../prima-runtime/src/protocol.rs)
- [servicemgr.rs](../../../user/services/src/servicemgr.rs)
- [service.rs](../../../user/services/src/service.rs)
- [proxy.rs](../../../prima-user/src/proxy.rs) — 代理登记、根策略与 fixture
- [sessions.rs](../../../prima-user/src/sessions.rs) — 直接客户端与代理 owner 的生命周期
- [log.rs](../../../user/services/src/log.rs)
- [ns.rs](../../../user/services/src/ns.rs)
- [store.rs](../../../user/services/src/store.rs)
- [driver.rs](../../../user/drivers/src/driver.rs)
- [tty.rs](../../../user/services/src/tty.rs)

## 测试与观察入口

- [protocol.rs](../../../xtask/src/protocol.rs)
- [main.rs](../../../user/apps/src/main.rs)
- [beta.rs](../../../user/services/src/beta.rs)

测试命令与证据分类见[开发手册](../development.md)和[证据规则](../evidence.md)。路径指向模块内联测试或探针入口，不保证所有分支都已覆盖。

## 限制与修改注意

原生 API/版本规则与稳定外部 ABI 不同。用户态驱动的受控 COM1/IO port 子集不能当成通用设备栈、NIC 或 IOMMU 已完成。测试见证属于 xtask/用户态协议，不应把服务语义重新耦合进内核。Hello 先校验头/offer 一致性；路径分片仅接受顺序组装，错误后必须重新开始，双路径确认与消费规则见后继契约。

P2a 的 host/lint 证据须连读至 [P2b 收口](../../../archive/reports/2026-11-18-p2b-closeout.md)的镜像接线与独立代理机器矩阵，再读 [P3 收口](../../../archive/reports/2026-11-25-p3-closeout.md)的 v2 后继。默认 BIOS 套件不能替代 `test-linux-proxy` / `test-async` 专项；组织级复核与阶段签署以阶段跟踪为准。

WAL、QUERY、重连和监督者/服务组的阅读链见 [recovery](recovery.md)；设备平台与 PCI/MMIO/IRQ/DMA 边界见 [devices](devices.md)，资源归属与配额见 [resources](resources.md)。
