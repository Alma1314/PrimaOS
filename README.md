---
id: project-home
kind: index
authority: navigation
status: maintained
lifecycle: current
updated: 2026-12-21
---

# Prima OS

PrimaOS 是用 Rust 实现的研究型操作系统。它探索一个问题：能否让原生应用和不同操作系统的应用共享内核与服务，同时各自保留文件、进程和系统调用语义？

内核负责隔离、授权与通信。用户态服务提供存储等共享能力，LibOS 负责解释各自的应用接口。仓库包含 x86_64 内核、原生运行时、Linux 适配与 Windows PE 原型，以及用于核对机制行为的可执行模型和 Lean 工件。

[当前进度与阻塞](Prima%20OS%20实现阶段.md#当前快照) · [架构白皮书](Prima%20OS.md) · [文档中心](docs/README.md) · [许可与第三方来源](docs/architecture/licensing.md)

**使用范围**　版本 1.0.0 之前不承诺向后兼容。原生机器接口 `prima-abi` 仍处于实验阶段。POSIX 源码、原样 Linux 静态 ELF 和 Windows PE 原型的覆盖范围各自独立，详见[兼容台账](docs/superpowers/compat/README.md)。

## 从任务开始

| 目的 | 入口 |
|---|---|
| 第一次构建或运行 | [常用命令](#常用命令) · [环境与输入](docs/architecture/development.md#环境与输入) · [失败定位](docs/architecture/development.md#失败定位) |
| 阅读或修改实现 | [系统与源码地图](docs/architecture/system-map.md) · [子系统主题](docs/architecture/topics/README.md) · [仓库约定](AGENTS.md) |
| 核对设计与证据 | [原语规范](COSIR%20原语规范.md) · [Lean 映照](lean/README.md) · [证据规则](docs/architecture/evidence.md) |
| 查阶段与后续提案 | [阶段 7 九轨](Prima%20OS%20实现阶段.md#九轨退出条件) · [7.1 联合回归](docs/superpowers/plans/2026-12-21-stage7-1-consolidation.md) · [后续路线图](docs/superpowers/plans/2026-12-21-post-stage7-roadmap.md) |
| 检索与维护文档 | [全量目录](docs/architecture/catalog.md) · [AI 检索入口](llms.md) · [维护手册](docs/architecture/documentation-maintenance.md) |

## 仓库结构

| 路径 | 职责 |
|---|---|
| `cosir/` | 平台无关状态机、机器投影与细化设计实验 |
| `kernel/` | 对象能力与 x86_64 机制编排，源码零 unsafe |
| `prima-ostd/` | 特权硬件框架与必要 unsafe 的受控边界 |
| `prima-abi/` | 实验性原生 syscall、boot/trace 共享布局 |
| `prima-runtime/` | 原生用户态 API、传输抽象、服务协议 |
| `prima-user/` | 原生 ring3 服务、应用与驱动 |
| `fs/redoxfs/` | RedoxFS v8 + Prima v1 文件系统后端（`prima-redoxfs`）与宿主镜像工具 |
| `libos/linux/`、`libos/windows/` | Linux C/musl 适配与探针、Windows PE/ABI 模型与原型 |
| `prima-initgen/` | init 可执行启动输入生成 |
| `xtask/` | 镜像构建、QEMU 验收、差分与门禁 |
| `lean/` | [Lean 模型与映照契约](lean/README.md) |
| `docs/`、`scripts/docs.py` | 文档、主题路由、离线索引与校验 |

## 常用命令

在仓库根目录运行。Rust 版本与目标由 [rust-toolchain.toml](rust-toolchain.toml) 锁定。构建镜像前按[开发手册](docs/architecture/development.md#环境与输入)准备 C 工具链和 musl 快照。QEMU 验收需要 `qemu-system-x86_64`。

| 要做的事 | 命令 |
|---|---|
| 运行 Rust 工作区测试 | `cargo test --workspace` |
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
