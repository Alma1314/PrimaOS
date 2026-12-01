---
id: topic-compatibility
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-01
---

# POSIX/Linux 兼容与 Windows LibOS 候选

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../../Prima%20OS%20实现阶段.md)

## 解决的问题与检索词

源码兼容与未修改 ELF 兼容有什么区别？哪个 profile 已冻结？逐 API 和符号怎么追溯？哪些测试有 Linux 参考？

crate 归属、personality 边界与构建入口见[LibOS 主题](libos.md)；本页解释兼容语义与证据范围。

检索别名：POSIX, Linux, musl, libc, profile, ABI, sbase, UDP, socket, compat, Windows, Win32, PE64。

## 权威章节与阅读顺序

白皮书§8/§15；profile v0/v1；compat 两表；阶段5 M21 与阶段6入口。

先确认阶段跟踪与契约，再按下面链读取设计、计划和报告。历史工件中未开始/未实现的表述只属于其当时基线。

阶段5准入/修订计划 → profile v0 → musl M0–M4 → sbase 与各子系统里程碑 → M20 两表汇总 → M21 技术出口评审（未签署）。profile v1 是 delta 提案；M21 记录 profile v2 未编写与 Rust target 缺口。阶段6不能由 exec_replace 探针直接宣告启动。

## 契约、计划与证据入口

- [原生 Windows LibOS 扩展路线](../../superpowers/specs/2026-12-01-native-windows-libos-expansion.md)：原生方向已选定，兼容 DLL 与域内语义服务接入 Prima；具体设计仍为提案，M0–M10 和既有门禁继续有效，GUI/生态另分切片。
- [原生 Linux LibOS 扩展路线](../../superpowers/specs/2026-12-01-native-linux-libos-expansion.md)：原生方向已由作者选定；具体设计仍为提案。以原样动态 ELF 和应用任务闭环扩展，保留 C/POSIX 与 Linux ELF 证据边界，逐片更新已有台账和 profile。
- [阶段7范围裁决](../../superpowers/specs/2026-10-31-stage7-scope-decisions.md)：Linux + Prima原生/POSIX及双路径动态链接等范围已确认；具体契约待冻结，不是实现证据。
- [Windows LibOS 独立候选计划](../../superpowers/plans/2026-10-31-windows-libos-roadmap.md)：控制台与服务优先，PE64/Win32导入路径；2026-11-26 起进入 M1 宿主模型，仍不替换阶段7组合，不承诺完整NT syscall或GUI兼容。计划追溯早期双人格缺口、holder评审与阶段5后继实现。
- [WIN-M0 有界基线](../../superpowers/specs/2026-11-26-windows-m0-baseline.md)：只冻结 M1 输入；参考 Windows、SDK、白名单与 WIN-D1–D7 仍待定，不是 M0 通过。
- [WIN-M1 PE/ABI 宿主模型](../../superpowers/reports/2026-11-26-windows-m1-pe-model.md)：PE32+ 解析与 Win64 ABI 宿主测试通过；未装载或运行 Windows 程序。
- [WIN-M2 前置平铺装载模型](../../superpowers/reports/2026-11-26-windows-m2-preflight.md)：宿主平铺映像、重定位与 IAT 填充通过；无页映射、Task 发布或 ring3 执行。
- [WIN-M2 ring3 原型](../../superpowers/reports/2026-11-26-windows-m2-ring3.md)：专用 feature 下两轮 QEMU 各运行两个原样 PE32+ 子任务并自毁；替代导入为手写桩，非完整 M2。

- [musl 调用边界与可重放构建设计](../../superpowers/specs/2026-10-24-musl-port-boundary-design.md)
- [musl fd/stdio 验证报告](../../superpowers/reports/2026-10-24-musl-port-boundary-report.md)

- [VFS / LibOS 基础设计](../../superpowers/specs/2026-10-23-vfs-libos-foundation-design.md)
- [VFS / LibOS 验证报告](../../superpowers/reports/2026-10-23-vfs-libos-foundation-report.md)
- [Prima OS 实现阶段.md](../../../Prima%20OS%20%E5%AE%9E%E7%8E%B0%E9%98%B6%E6%AE%B5.md)
- [2026-10-18-stage5-profile-v0.md](../../superpowers/specs/2026-10-18-stage5-profile-v0.md)
- [2026-10-20-stage5-profile-v1.md](../../superpowers/specs/2026-10-20-stage5-profile-v1.md)
- [2026-10-18-musl-port-plan.md](../../superpowers/plans/2026-10-18-musl-port-plan.md)
- [2026-10-18-stage5-revised-plan.md](../../superpowers/plans/2026-10-18-stage5-revised-plan.md)
- [2026-10-22-stage5-completion-roadmap.md](../../superpowers/plans/2026-10-22-stage5-completion-roadmap.md)
- [compat-state.md](../../superpowers/compat/compat-state.md)
- [symbol-trace.md](../../superpowers/compat/symbol-trace.md)
- [2026-10-18-stage5-musl-m3-base.md](../../superpowers/reports/2026-10-18-stage5-musl-m3-base.md)
- [2026-10-19-stage5-m5-sbase-echo.md](../../superpowers/reports/2026-10-19-stage5-m5-sbase-echo.md)
- [2026-10-23-stage5-m19-loopback-udp-design.md](../../superpowers/specs/2026-10-23-stage5-m19-loopback-udp-design.md)
- [2026-10-23-stage5-m19-loopback-udp.md](../../superpowers/reports/2026-10-23-stage5-m19-loopback-udp.md)
- [2026-10-23-stage5-m20-compat-final.md](../../superpowers/reports/2026-10-23-stage5-m20-compat-final.md)
- [2026-10-23-stage5-m21-exit-review.md](../../superpowers/reports/2026-10-23-stage5-m21-exit-review.md)

## 源码定位

- [prima_crt.c](../../../libos/linux/c/prima_crt.c)
- [prima_crt_start.S](../../../libos/linux/c/prima_crt_start.S)
- [prima_syscall.c](../../../libos/linux/c/prima_syscall.c)
- [build.sh](../../../libos/linux/musl/build.sh)
- [syscall_arch.h](../../../libos/linux/musl/patches/syscall_arch.h)
- [compat.rs](../../../xtask/src/compat.rs)
- [linux.rs](../../../xtask/src/linux.rs)

## 测试与观察入口

- [musl 宿主边界测试](../../../libos/linux/musl/test_port.py)
- [fd/stdio 同源探针](../../../libos/linux/c/stage5_fd.c)
- [stage5_probe.c](../../../libos/linux/c/stage5_probe.c)
- [stage5_net.c](../../../libos/linux/c/stage5_net.c)
- [image.rs](../../../xtask/src/image.rs)
- [protocol.rs](../../../xtask/src/protocol.rs)

测试命令与证据分类见[开发手册](../development.md)和[证据规则](../evidence.md)。路径指向模块内联测试或探针入口，不保证所有分支都已覆盖。

## 限制与修改注意

网络仅用户态 loopback IPv4/UDP，未包含 NIC/TCP/DNS。W7/W7b 无 Linux 同源参考。cargo xtask compat 是 cow-write-fault 场景，不等于所有 API 都被差分。完整 POSIX、未修改 Linux 静态 ELF 和动态链接是不同范围。

2026-10-24 后继补强限定 fcntl、fdopen/已有 append、向量 I/O 和 musl 汇编陷入边界；台账新增章节记录实际状态。`test-musl --host-only` 可独立检验 C 适配层；取消点转发正确不表示完整取消或分离线程已经验收。
