---
id: project-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-23
---

# Prima OS

PrimaOS 是用 Rust 实现的研究型操作系统。它探索一个问题：能否让原生应用和不同操作系统的应用共享内核与服务，同时各自保留文件、进程和系统调用语义？

内核负责隔离、授权与通信。用户态服务提供存储等共享能力，LibOS 负责解释各自的应用接口。仓库包含 x86_64 内核、原生运行时、Linux 适配与 Windows PE 原型，以及用于核对机制行为的可执行模型和 Lean 工件。

[当前进度与阻塞](docs/authority/implementation-stages.md#当前快照) · [架构白皮书](docs/authority/prima-os.md) · [文档中心](docs/README.md) · [许可与第三方来源](docs/architecture/licensing.md)

**使用范围**　版本 1.0.0 之前不承诺向后兼容。原生机器接口 `prima-abi` 仍处于实验阶段。POSIX 源码、原样 Linux 静态 ELF 和 Windows PE 原型的覆盖范围各自独立，详见[兼容台账](docs/superpowers/compat/README.md)。

## 从任务开始

| 目的 | 入口 |
|---|---|
| 第一次构建或运行 | [常用命令](#常用命令) · [环境与输入](docs/architecture/development.md#环境与输入) · [失败定位](docs/architecture/development.md#失败定位) |
| 阅读或修改实现 | [系统与源码地图](docs/architecture/system-map.md) · [子系统主题](docs/architecture/topics/README.md) · [仓库约定](AGENTS.md) |
| 核对设计与证据 | [原语规范](docs/authority/cosir-primitives.md) · [Lean 映照](lean/README.md) · [证据规则](docs/architecture/evidence.md) |
| 查阶段与后续提案 | [阶段 7 九轨](docs/authority/implementation-stages.md#九轨退出条件) · [7.1 联合回归](docs/superpowers/plans/2026-12-21-stage7-1-consolidation.md) · [后续路线图](docs/superpowers/plans/2026-12-21-post-stage7-roadmap.md) |
| 检索与维护文档 | [全量目录](docs/architecture/catalog.md) · [AI 检索入口](llms.md) · [维护手册](docs/architecture/documentation-maintenance.md) |

## 仓库结构

架构相关的内核与特权硬件代码按平台放在 [`arch/x86_64/`](arch/x86_64/) 和 [`arch/aarch64/`](arch/aarch64/) 下。两者按 `abi/`、`entry/`、`kernel/`、`ostd/`、`probe/` 分工。两个平台分别维护 Cargo 工作区和锁文件，由根目录的 `cargo xtask` 统一调度。

### 主工作区

根目录的 [Cargo.toml](Cargo.toml) 默认选择 `xtask`。使用 `cargo test --workspace` 可测试下表中的全部成员。

| 分组 | 路径 | 职责 |
|---|---|---|
| 机制模型与内核 | [`cosir/`](cosir/) | 平台无关状态机、机器投影与细化设计实验 |
| 机制模型与内核 | [`kernel/`](kernel/) | 公共句柄、权限、命名空间路径、Gate 队列、调度和配额策略 |
| 机制模型与内核 | [`mapped-access/`](mapped-access/) | 跨平台映射内存访问，调用方保证映射有效、对齐和借用独占 |
| 机制模型与内核 | [`hal/`](hal/) | 本地页表切换接口、4 KiB 页索引与时间换算 |
| 原生接口与用户态 | [`prima-abi/`](prima-abi/) | 实验性原生 syscall、boot/trace 共享布局 |
| 原生接口与用户态 | [`prima-runtime/`](prima-runtime/) | 原生用户态 API、传输抽象、服务协议 |
| 原生接口与用户态 | [`prima-user/`](prima-user/) | 原生服务共享库、代理会话与监督逻辑 |
| 原生接口与用户态 | [`user/`](user/) | services、drivers、apps、probes 四个包，drivers 同时提供 virtio 块设备与网卡驱动库 |
| 文件系统与 OS personality | [`fs/redoxfs/`](fs/redoxfs/) | RedoxFS v8 + Prima v1 文件系统后端（`prima-redoxfs`）与宿主镜像工具 |
| 文件系统与 OS personality | [`libos/linux/`](libos/linux/)、[`libos/windows/`](libos/windows/) | Linux C/musl 适配与探针、Windows PE/ABI 模型与原型 |
| 启动输入与构建工具 | [`prima-initgen/`](prima-initgen/) | init 可执行启动输入生成 |
| 启动输入与构建工具 | [`xtask/`](xtask/) | 镜像构建、QEMU 验收、差分与门禁 |

### 独立工作区与辅助目录

根目录的 `cargo test --workspace` 只执行根成员的测试。x86_64 的 [entry 包](arch/x86_64/entry/Cargo.toml) 生成 `prima-kernel`，按特性装配 [probe](arch/x86_64/probe/Cargo.toml)。涉及内核私有表的 Gate 与 shootdown 测试夹具留在 [kernel](arch/x86_64/kernel/src/diagnostics/)。AArch64 先构建 EL0 探针，再把它嵌入 EL1 镜像。

| 路径 | 职责 |
|---|---|
| [`arch/x86_64/`](arch/x86_64/Cargo.toml) | 五个基础包、用户态递送、init 代码生成与固定故障指令子包 |
| [`arch/aarch64/`](arch/aarch64/) | AArch64 启动入口、内核、硬件支持、ABI 与探针 |
| [`vendor/redoxfs/`](vendor/redoxfs/) | 随 `prima-redoxfs` 存放的 RedoxFS 第三方源码与本地补丁 |
| [`targets/`](targets/) | x86_64 原生与 POSIX 自定义 Rust 目标定义 |
| [`scripts/`](scripts/) | CI、构建辅助、基准统计、证据打包与文档校验 |
| [`lean/`](lean/README.md) | Lean 模型与映照契约 |
| [`docs/`](docs/README.md) | 架构导航、权威规范（[`docs/authority/`](docs/authority/)）、计划、证据报告与兼容台账 |
| [`archive/`](archive/reports/) | 2026-12 之前的历史报告与归档迁移实验；不进入文档索引与构建 |

## 常用命令

在仓库根目录运行。Rust 版本与目标由 [rust-toolchain.toml](rust-toolchain.toml) 锁定。构建镜像前按[开发手册](docs/architecture/development.md#环境与输入)准备 C 工具链和 musl 快照。QEMU 验收需要 `qemu-system-x86_64`。

| 要做的事 | 命令 |
|---|---|
| 运行根和 x86_64 工作区测试 | `cargo test --workspace --locked` 和 `cargo test --workspace --locked --manifest-path arch/x86_64/Cargo.toml` |
| 核对成员、依赖和诊断配置 | `python3 scripts/check_workspaces.py` |
| 构建 AArch64 镜像并单独验收 | `cargo xtask build --arch aarch64` 和 `cargo xtask test --arch aarch64` |
| 联合验证 | `cargo xtask lint --all-arch`、`cargo xtask tcb --all-arch`、`cargo xtask test --all-arch` |
| 检查格式、Clippy、裸机构建和内核边界 | `cargo xtask lint` |
| 生成 BIOS 与 UEFI 镜像 | `cargo xtask build` |
| 在 QEMU 中交互启动 BIOS 镜像 | `cargo xtask run` |
| 执行默认 BIOS 双轮验收 | `cargo xtask test` |
| 查看可信代码与耦合指标 | `cargo xtask tcb` |

默认验收只覆盖选定配置。Linux 差分、Windows PE 探针、多核与 Lean 各有独立输入和判据，见[命令与边界](docs/architecture/development.md#命令与边界)。

只读文档可直接运行以下命令，无需构建镜像。

```sh
python3 scripts/docs.py pack process
python3 scripts/docs.py search 'fork' --limit 5
python3 scripts/docs.py check
```
