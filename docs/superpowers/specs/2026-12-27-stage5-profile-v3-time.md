---
id: spec-stage5-profile-v3-time
kind: specification
authority: scoped-design-contract
status: proposal
lifecycle: current
updated: 2026-12-27
---

# POSIX profile v3 时间增量（待评审）

只替换 [v2](2026-10-25-stage5-profile-v2.md) 中 P5-TIME-01 的候选实现映射，继续标记 partial。
不改冻结的 v2 或其历史证据。依赖[物理时间设计](2026-12-27-physical-time-v2.md)，见[实施报告](../reports/2026-12-27-physical-time-v2.md)。

| 入口 | 适配层行为 | 失败与限制 |
|---|---|---|
| clock_gettime(MONOTONIC) | 39 启用，103 取纳秒，拆为秒与余数 | 时钟不可用 EAGAIN，NULL 为 EFAULT |
| nanosleep、clock_nanosleep | 104 等待单调绝对期限。相对 REALTIME 仍按单调时长等待 | 相对 EINTR 在处理程序返回后重读时钟估算 rem，不自动重启。绝对 REALTIME、非法 flags 和溢出 EINVAL |
| clock_gettime(REALTIME) | 仅 rtc-utc 配置下通过已认证管理器查询 RTC 锚点投影 | 无配置保留 EINVAL。未同步或超出重试预算 EAGAIN。限单一托管 C 客户端，无并发复用收件箱保证 |

单寄存器时间范围为 0 到 2⁶³−1 纳秒。原生 40/72 保持旧单位。有限 futex 超时由 105 原子登记字等待与纳秒期限，避免先截断起点再加 tick 数。无限等待仍走 67。
RTC 请求不携带能力或校时值，管理器只向匹配 Task cookie 的既有会话回信。日历查询不推进 COSIR。
T1 校验非整 tick 读数、1,000,001 ns 相对等待、绝对与已过期限。启用 UTC 时额外校验日历读数。
W9 覆盖信号中断。扩大到多客户端、任意校时或日历绝对睡眠前须重审协议与探针。

## 独立日历服务增量（待评审）

rtc-utc 由管理器按需启动 prima-calendar 并转发查询。REALTIME 仍使用 32 位无符号秒和 30 位纳秒。
CLOCK_BOOTTIME（7）使用独立请求，回复位 61 标记低 61 位纳秒，超范围返回 EAGAIN。
当前平台无整机挂起入口，T1 检查 BOOTTIME 不早于前一次单调采样。默认镜像仍拒绝这两种时钟。
network-time 另要求受控链路上的首次授时成功。边界见[服务报告](../reports/2026-12-27-calendar-service.md)。
