---
id: report-physical-time-v2
kind: report
authority: scoped-implementation-and-validation
status: implemented-with-limits
lifecycle: current
updated: 2026-12-27
---

# 物理时间 v2 实施与回归

## 基线与变更

基线 8979254ba8880804864ecbbd1cb92b3b884c423e。接续 [DG-1](2026-12-03-dg1-time-base.md) 与
[物理时间提案](../specs/2026-12-27-physical-time-v2.md)。[P5-TIME-01 后继](../specs/2026-12-27-stage5-profile-v3-time.md)待评审。
阶段状态不变。

- 原生实验号 103–105 只追加。39 保持幂等。x86_64 由一个校准基点派生 TSC 纳秒和原始 tick，IRQ0 扫描按域判断。
  单 CPU 空闲时才借用 PIT 单次模式，最迟由周期 IRQ 复查。APIC 运行路径保留每核周期和配额处理。
  任务等待复用无对象请求的 mode 字段保存代次。信号取消清空原请求，过期扫描在同一状态锁内核对任务与等待代次。
- SMP 启动时 BSP 以前后两次 TSC 读取包围 AP 采样。clockmask 标记满足条件的核，未通过全体检查时拒绝新纳秒调用。
  该检查只适用于共享计数器的 QEMU 配置，无法证明异频机器、迁移或长期漂移的界限。
- AArch64 读取物理计数器，选择最早的 CNTP_CVAL 期限或抢占时刻。空闲时在 EL1 等待中断。
  mono_ns 是平台额外观察，COSIR 参考模型未添加日历或物理时钟。
- 校时逻辑位于 prima-user，用户态服务管理器持有实例状态，按需取样 UTC CMOS。
  两次相同读数与采样窗口决定锚点，默认镜像不假定 RTC 为 UTC。原生计算使用有符号秒。
  C 快照只传回 32 位非负秒和 30 位纳秒，RTC 年份限 1970–2099。管理器重启后重新授时。

## 实测与修复

首次验证发现逐任务增加 u64 导致 BootstrapState 超过 13 KiB。改为共享代次计数器和请求内复用，保留编译期上限。
首次 AArch64 验收器把 mono_ns 插在 echo 前面，实际串口在 echo 后返回 0。校正附加记录的位置，继续逐行比较。
首次跨特性编译暴露 smp::online_mask 的条件编译限制，改用实际持有位图的 tlb 模块。

R3 首次在沙箱外通过 Linux 对照，客户机首轮报告 ok=0，第二轮通过。检查发现相对 futex 使用截断的起始 tick，
当起点为 9.5 ms 且请求 10 ms 时，旧逻辑可以在 10 ms 返回。R3 只输出汇总位，不能据此断定首轮唯一原因。
追加 105 号调用让字比较等待直接登记绝对纳秒期限。保留 67 号原单位及无限等待路径。
回归测试在 10 ms、19,499,999 ns 和 19.5 ms 三个点检查边界，并验证先收到信号时不会二次到期。

## 验证记录

使用仓库固定工具链。PATH 补入 /usr/lib/llvm-18/bin，AArch64 使用 PRIMA_QEMU_AARCH64 指向本机 QEMU 8.2.2。
构建期间遇到镜像锁占用，等待持有者退出后串行运行。测试原始输出保留在 /tmp 与 target 下。

| 命令 | 退出码 | 范围 |
|---|---|---|
| `cargo test --workspace` | 0 | 1,008 项通过，含 HAL、RTC 日期、授权拒绝、回拨、溢出与运行时中断 |
| `cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` | 0 | 703 项通过，含等待取消、代次耗尽、失效与有限字等待 |
| `python3 scripts/check_workspaces.py`、`cargo xtask lint` | 各 0 | 工作区与特性、格式、Clippy、裸机编译、安全代码与人格边界 |
| `cargo xtask test --arch aarch64` | 0 | 每轮 62 条，连续两轮，含 mono_ns=0，验证重复启用、到期和非法上界 |
| `cargo run --locked -p xtask --bin xtask --features smp-runtime -- test-smp-runtime` | 0 | 2/4 核各两轮，clockmask 与 online 一致。未覆盖跨核迁移中的纳秒等待 |
| `cargo xtask test` | 1 | 默认 BIOS 两轮通过，共 67 轮通过。Linux N1 与 R3 宿主 UDP 被沙箱拒绝，W1 第二轮及 W2 两轮启动超时 |
| `cargo xtask test-wait W1`、`cargo xtask test-wait W2` | 各 0 | 保持原有 30 秒限制，各独立两轮通过 |
| `cargo xtask test-rust R3`、`cargo xtask test-net` | 各 0 | 授权沙箱外复测。105 接入后 Linux 回环对照及各两轮客户机通过 |
| `cargo xtask test-wait W3`、`cargo xtask test-process W4`、`cargo xtask test-process W9` | 各 0 | 105 接入后复测 futex、pthread、信号中断，各两轮通过 |
| `cargo xtask test-time` | 0 | 105 接入后复测，启用 rtc-utc，宿主单调时间对照与 T1 两轮通过，客户机额外检查 REALTIME 日期范围和纳秒规范化 |

最初 UTC 版 T1 第一轮在 cow_ready 后超时，第二轮通过。默认 T1 在整套中两轮通过。
整套、SMP 与 AArch64 验证在增加 x86_64 的 105 之前运行。分项通过不改变整套退出码，也不证明超时的根因。
既有单核测试的时间断言是下界和返回值，不是纳秒级唤醒精度或调度延迟分布。

## 范围与限制

完整锚点、版本、来源与采样误差只在服务内部可见。未提供独立授时进程、跨启动持久 ID、外部网络校时、挂起恢复、
真实异频多核偏移补偿或硬实时承诺。旧日志和文件系统格式不变。未改变 Lean 与 COSIR 抽象时间。
