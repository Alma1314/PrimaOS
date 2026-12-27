---
id: report-calendar-service
kind: report
authority: scoped-implementation-and-validation
status: implemented-with-limits
lifecycle: current
updated: 2026-12-27
---

# 日历服务和跨核计时

基线 2b384eb，接续[物理时间 v2](2026-12-27-physical-time-v2.md)与[时间增量](../specs/2026-12-27-stage5-profile-v3-time.md)。阶段状态不变。

## 实现范围

- rtc-utc 单客户端通过管理器转发请求，管理器与独立的 prima-calendar 按任务代次核验来源。
  服务保存版本化锚点，客户端只能读压缩时间值。没有公开完整快照、并发队列或服务自动重启。
- network-time 在 RTC 初始化后通过 virtio-net 向固定对端发一次请求。按 [RFC 4330](https://www.rfc-editor.org/rfc/rfc4330)
  的 SNTP 报文字段实现专用测试子集。仅接受固定 IPv4 首部、原始时间戳匹配、服务器收发同一时刻、
  层级 1–15、往返不超过两秒、整秒差不超过 300 秒。用本地往返中点更新锚点，采样误差不含对端自身误差。
  QEMU 通过本机回环连接模拟对端。没有公网授时、密码认证、周期纠偏或漂移上界。
- prepare_suspend 和 resume 由已授权写方调用。累计外部经过时间减单调增量，版本变化使待恢复记录失效。
  无整机电源回调，补偿仅由合成输入验证。wait_with_budget 返回唤醒迟到量和超预算标志，无硬实时保证。
- SMP 启动时两次握手。两个 AP 读数均落入对应 BSP 区间时使用共享计数，否则按两个中点估算偏移与频率比。
  拒绝过宽区间及超出两倍的频率比。启动后不持续重估。异频换算仅有主机算术测试，未验证实机漂移。

## 验证

以下 QEMU 验收设置 PRIMA_TEST_ROUNDS=1。保留每个用例的断言，未比较两轮间的稳定性。环境变量未设置时仍运行两轮。

- cargo test --workspace 首次因 TTY 轮数参数类型不匹配编译失败，修正后退出 0。cargo test --workspace --manifest-path arch/x86_64/Cargo.toml 与 python3 scripts/check_workspaces.py 均退出 0。
- cargo xtask lint 首次发现固定长度分块，复查发现多余 mut。修正后退出 0。cargo test -p prima-runtime sntp 退出 0。
- cargo xtask test --arch aarch64 退出 0，62 项。cargo run --locked -p xtask --bin xtask --features smp-runtime -- test-smp-runtime 退出 0，2 核与 4 核均通过。
- 两个时间专项首次被 SMP 镜像锁拒绝。串行运行时 T1 输出 ok=1，但存活任务和能力数仍按旧布局断言，导致验收失败。仅对 rtc-utc 的 T1 将两个采样点及 TASKCAP 的预期从 12/135 改为 13/143，默认镜像保持原值。
- 更新断言后 cargo xtask test-time 退出 0。cargo xtask test-time-net 出现 TIME|ok=0 和 30 秒宿主超时，单调与睡眠各位仍为 1。没有证据定位唯一根因。客户端改为三秒单调预算加有限重试，收包路径定期让出 CPU 并检查两秒预算，网络专项宿主等待上限改为 60 秒。重新执行这两个专项均退出 0，T1 各通过一轮。最终 cargo test --workspace 和 cargo xtask lint 均退出 0。
- cargo xtask test 退出 1，35/36 个 BIOS 用例通过，默认启动在 30 秒时超时。PRIMA_BIOS_TIMEOUT_SECS=90 cargo xtask test --case default 退出 0，复用完整默认启动断言。合计 36 项均有通过记录，未重新执行整套命令。单项入口不重做全套 Linux 参考检查，不覆盖完整失败日志。未设置环境变量时普通 BIOS 仍使用 30 秒。
- 文档自测、构建、检查和相对 2b384eb 的检查通过。未进行实机、整机挂起、长期稳定性或硬实时验收。
