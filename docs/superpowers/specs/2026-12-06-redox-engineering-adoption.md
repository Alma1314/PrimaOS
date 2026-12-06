---
id: design-redox-engineering-adoption
kind: specification
authority: engineering-adoption-proposal
status: proposal
lifecycle: current
updated: 2026-12-07
---

# Redox 工程资产复用评估

## 来源与效力

作者要求考察 Redox 可直接使用或借鉴的部分，随后要求先写文档并完成真实盘闭环。
本评估对照 Prima 的用户态服务、Capability 与多 LibOS 边界；除
[FS-R3 / DRV-4](2026-12-06-redoxfs-block-persistence.md) 已获实施指令外，其余是候选，
不新增依赖、profile 或阶段承诺。上游观察来自官方 book 与 GitHub 镜像，正式取用前须固定
提交、许可、依赖图和本地补丁，不能把滚动镜像等同于经过编译验证的输入。

## 复用顺序与边界

| 资产 | 方式与收益 | 接入边界 |
|---|---|---|
| RedoxFS | 已在默认 Store/Linux Local 使用 0.9.1；下一步为真实块设备持久化 | 保留 Prima 路径授权、根视图、OFD、实例 epoch 与失败隔离 |
| relibc tests | 选取 openat/fdopendir/renameat/fstatat、信号与 pthread 测试 | 先核对测试前提，在 Prima/musl 与固定 Linux 参考分别执行，不把上游输出当契约 |
| smoltcp | 直接使用协议栈，借鉴 smolnetd 的用户态组织 | smoltcp 是独立项目；设备收发、时钟、资源配额、socket 所有权和取消仍由 Prima 接入 |
| drivers | 按需取 virtio-net、NVMe、USB、显示等协议代码 | 替换 Redox syscall/libredox/event/pcid，不直接导入整个 virtio-core |
| orbclient | default-features=false 下的软件 Renderer/Color 用于早期 framebuffer | Window 接口依赖 Orbital/SDL；不等于 Wayland/COSMIC 移植 |
| Cookbook | 参考具体程序的交叉编译参数与补丁 | 不整体替换 xtask/initgen，不假定 Redox 包可作为 Linux 原样 ELF 直接运行 |
| relibc/redox-rt | 借鉴平台分层、进程/信号实现与运行时边界 | 暂不整体替换现有 musl；Linux 动态路线继续优先运行固定上游解释器/libc |

## 可借鉴的系统构造

借鉴 Redox 的设备发现→驱动→块服务→文件系统→后续系统服务的启动依赖与就绪顺序。
Prima 继续用显式 Capability 和服务协议连接各层；不把 Redox scheme 的内核文件转发
接口引入 HexArc，不把 UID 检查、路径前缀或对象号当作 Prima 授权凭据。

设备协议实现须逐项比较：本次查看的 virtio-blkd 镜像仅列读写请求，错误路径存在 assert；
不能替代本项目已做的 flush、超时、复位与非法完成验证。上游 Rust 实现不是 Prima 安全
契约或证明的替代品。后续引入按最小实际缺口进行，不预建通用兼容层。

## 官方来源与后继

- [relibc 测试清单](https://github.com/redox-os/relibc/blob/master/tests/Makefile.tests.mk)
- [smolnetd 依赖](https://github.com/redox-os/netstack/blob/master/Cargo.toml)、[smoltcp](https://github.com/smoltcp-rs/smoltcp)
- [drivers](https://github.com/redox-os/drivers/blob/master/Cargo.toml)、[virtio-core 依赖](https://github.com/redox-os/drivers/blob/master/virtio-core/Cargo.toml)、[virtio-blkd](https://github.com/redox-os/drivers/blob/master/storage/virtio-blkd/src/scheme.rs)
- [orbclient 模块边界](https://github.com/redox-os/orbclient/blob/master/src/lib.rs)
- [Cookbook](https://github.com/redox-os/cookbook)、[启动流程](https://github.com/redox-os/book/blob/master/src/boot-process.md)、[scheme](https://github.com/redox-os/book/blob/master/src/scheme-operation.md)

真实盘实施按[执行计划](../plans/2026-12-06-redoxfs-block-persistence.md)；证据与剩余范围
归实施报告，当前进度只由[阶段跟踪](../../../Prima%20OS%20实现阶段.md)维护。
