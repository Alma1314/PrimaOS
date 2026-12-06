---
id: plan-redoxfs-block-persistence
kind: plan
authority: execution-plan
status: execution-record
lifecycle: historical
updated: 2026-12-07
---

# RedoxFS 真实盘闭环执行计划

基线 `fbd5f67b4fbda78eeae114a19ad1dfc24eb0e602`。按
[FS-R3 / DRV-4 契约](../specs/2026-12-06-redoxfs-block-persistence.md) 实施。

1. 增加事务双屏障与失败实例验证，保留第三方补丁来源。
2. 复用 VirtQueue 建立用户态块设备与认证共享缓冲协议。
3. 管理器连接 BETA 块服务与真实盘 Store；无设备配置保持原 RAM 行为。
4. 独立 QEMU 命令验证跨块写、flush、两次启动读回和故障；host 验证崩溃窗口。
5. 运行 workspace、lint、完整默认 QEMU 与文档校验；报告失败与限制，更新阶段与检索索引。

所有 PASS 必须来自实际运行；不能用 host sync_all 代替 guest T_FLUSH。

## 收口

上述有界实施项已交付；实际命令、失败整改与未覆盖项见
[实施报告](../reports/2026-12-06-redoxfs-block-persistence.md)。本计划不关闭 7-F，
不替代 IOMMU、实机断电或受管 Store 透明重启的后续验收。
