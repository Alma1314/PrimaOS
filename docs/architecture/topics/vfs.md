---
id: topic-vfs
kind: topic
authority: explanatory
status: maintained
lifecycle: current
updated: 2026-12-07
---

# 用户态 VFS、文件描述符与路径

返回[主题地图](README.md) · [AI 检索协议](../ai-retrieval.md) · [当前阶段](../../../Prima%20OS%20实现阶段.md)

## 解决的问题与检索词

fd 表与服务句柄如何关联？路径/dirfd/cwd 怎么解释？符号链接、rename、权限和 stdio 各有哪些证据？

检索别名：rootfs, fd, OFD, openat, statx, cwd, rename, symlink, stdio, chmod, umask, LibOS, OpenFiles, orphan, 稀疏写。

## 权威章节与阅读顺序

白皮书§11；profile v0/v1；原语 Namespace 与用户态文件语义分别读取。

先确认阶段跟踪与契约，再按下面链读取设计、计划和报告。历史工件中未开始/未实现的表述只属于其当时基线。

M4 单文件 → M7 fd/dup → M8 多级 VFS/rootfs → M9 metadata/cwd → M11 树变更 → M13a links/rename/fchdir → M13b mode/umask/stdio → LibOS 原生打开对象与延迟回收。较早“未实现符号链接”仅描述该切片基线。

## 文件系统后端迁移

[驱动补齐计划](../../superpowers/plans/2026-12-01-user-drivers-roadmap.md)的 DRV-3/4 提供块设备
与磁盘闭环前置，对接 FS-R3；RAM 接线、块设备读写、文件持久化与从盘启动分别取证。

作者已选定[RedoxFS 替换 PVFS、长期考虑 Btrfs](../../superpowers/specs/2026-12-01-redoxfs-migration.md)。
Store 的认证、根视图与 OFD 语义继续保留；后端节点、打开引用、内存预算和磁盘提交契约分片改造。
[FS-R0 前置报告](../../superpowers/reports/2026-12-01-redoxfs-preflight.md)记录固定上游与独立探针，
不等于默认 Store 已切换；后续 RAM/QEMU、真实磁盘与恢复门仍需完成。

DG-4 后端接口已落地为 host 片：[后端 trait 与身份宽化](../../superpowers/specs/2026-12-05-dg4-backend-interface.md)、[PVFS 适配与 lookup/truncate 扩展](../../superpowers/reports/2026-12-05-dg4-backend-ops-host.md)、[RedoxFS 映射契约](../../superpowers/specs/2026-12-05-dg4-redoxfs-backend-adapter.md)。该批次未做默认切换；当前实现须继续读下面的稳定版与默认替换后继。

2026-12-05 作者要求最终移除 PVFS、优先使用最新稳定版。根 workspace 新增
[稳定版真实后端与镜像工具](../../superpowers/reports/2026-12-05-redoxfs-stable-backend.md)，
执行见[全面替换计划](../../superpowers/plans/2026-12-05-redoxfs-full-replacement.md)。
`prima-redoxfs/src/lib.rs` 是 RedoxFS 0.9.1 适配，`src/image.rs` 为显式宿主工具；
路径/OFD、proxy/bulk/WAL 共用 `NodeBackend`。
[2026-12-06 默认替换](../../superpowers/reports/2026-12-06-redoxfs-default-replacement.md)已将 Store/Linux 本地会话切到
RedoxFS 并删除 PVFS；guest 卷逐块压缩驻内存，暂存映射在挂载前释放，
不是实际磁盘持久化证据。旧单字 open/stat 超出 12 位长度或 8 位节点号返回 EOVERFLOW，
bulk STAT64 保留 u64；不能外推为完整大文件 POSIX 兼容。

文件请求去重、WAL 和重启边界见 [recovery](recovery.md)；设备授权与块服务前置见 [devices](devices.md)。

[FS-R3 / DRV-4 真实盘契约](../../superpowers/specs/2026-12-06-redoxfs-block-persistence.md)
与[实施报告](../../superpowers/reports/2026-12-06-redoxfs-block-persistence.md)接续 RAM 替换：
`disk-store` 下 Store 经独立 BETA 块服务访问 virtio-blk，数据与提交头分别同步；
`disk-test` 提供跨 QEMU 启动、提交窗口与只读/坏盘负例。默认 RAM、专用真实盘和
完整 personality/profile 验收分别解释，进度只查阶段跟踪。

## 契约、计划与证据入口

- [原生握手与分片事务契约](../../superpowers/specs/2026-10-24-native-runtime-service-design.md)
- [运行时/服务后继验证](../../superpowers/reports/2026-10-24-native-runtime-service-report.md)

- [LibOS 基础设计](../../superpowers/specs/2026-10-23-vfs-libos-foundation-design.md)
- [LibOS 重构顺序（已合入设计）](../../superpowers/specs/2026-10-23-vfs-libos-foundation-design.md#执行顺序历史记录)
- [LibOS 重构验证报告](../../superpowers/reports/2026-10-23-vfs-libos-foundation-report.md)
- [LibOS 数据通路契约](../../superpowers/specs/2026-11-10-libos-data-path.md)
- [LibOS 数据通路计划](../../superpowers/plans/2026-11-10-libos-data-path.md)
- [P2a 代理会话与受限根视图报告](../../superpowers/reports/2026-11-16-stage7-proxy-session.md)
- [P2b 与 holder 模型切片计划](../../superpowers/plans/2026-11-16-p2b-holder-model-slices.md)
- [2026-10-20-stage5-user-vfs-design.md](../../superpowers/specs/2026-10-20-stage5-user-vfs-design.md)
- [2026-10-20-stage5-profile-v1.md](../../superpowers/specs/2026-10-20-stage5-profile-v1.md)
- [2026-10-22-stage5-m11-file-mutation-design.md](../../superpowers/specs/2026-10-22-stage5-m11-file-mutation-design.md)
- [2026-10-22-stage5-m13a-vfs-links-design.md](../../superpowers/specs/2026-10-22-stage5-m13a-vfs-links-design.md)
- [2026-10-22-stage5-m13b-permissions-stdio-design.md](../../superpowers/specs/2026-10-22-stage5-m13b-permissions-stdio-design.md)
- [2026-10-20-stage5-m8-user-vfs.md](../../superpowers/reports/2026-10-20-stage5-m8-user-vfs.md)
- [2026-10-21-stage5-m9-metadata-cwd.md](../../superpowers/reports/2026-10-21-stage5-m9-metadata-cwd.md)
- [2026-10-22-stage5-m11-file-mutation.md](../../superpowers/reports/2026-10-22-stage5-m11-file-mutation.md)
- [2026-10-22-stage5-m13a-vfs-links.md](../../superpowers/reports/2026-10-22-stage5-m13a-vfs-links.md)
- [2026-10-22-stage5-m13b-permissions-stdio.md](../../superpowers/reports/2026-10-22-stage5-m13b-permissions-stdio.md)
- [compat-state.md](../../superpowers/compat/compat-state.md)

## 源码定位

- [staging.rs](../../../prima-user/src/staging.rs) — 生产使用且可 host 验证的路径状态机

- [vfs.rs](../../../prima-runtime/src/vfs.rs) — 与磁盘布局无关的路径及节点策略
- [handles.rs](../../../prima-runtime/src/vfs/handles.rs) — 原生打开对象、类型化访问意图与游标
- [service.rs](../../../prima-user/src/service.rs) — IPC 编解码、回复与错误映射
- [store.rs](../../../prima-user/src/store.rs)
- [ns.rs](../../../prima-user/src/ns.rs)
- [servicemgr.rs](../../../prima-user/src/servicemgr.rs)
- [proxy.rs](../../../prima-user/src/proxy.rs) — 代理登记、根策略与 fixture
- [sessions.rs](../../../prima-user/src/sessions.rs) — 直接客户端与代理 owner 的分配/释放
- [prima_syscall.c](../../../libos/linux/c/prima_syscall.c)

## 测试与观察入口

- [shared_paths.rs](../../../prima-redoxfs/tests/shared_paths.rs) — 真实 RedoxFS 上的路径与 OFD 回归
- [backend.rs](../../../prima-redoxfs/tests/backend.rs) — 块错误、镜像、配置与后端回归
- [stage5_fd.c](../../../libos/linux/c/stage5_fd.c)
- [stage5_vfs.c](../../../libos/linux/c/stage5_vfs.c)
- [stage5_meta.c](../../../libos/linux/c/stage5_meta.c)
- [stage5_mut.c](../../../libos/linux/c/stage5_mut.c)
- [stage5_vfs2.c](../../../libos/linux/c/stage5_vfs2.c)
- [stage5_vfs3.c](../../../libos/linux/c/stage5_vfs3.c)

测试命令与证据分类见[开发手册](../development.md)和[证据规则](../evidence.md)。路径指向模块内联测试或探针入口，不保证所有分支都已覆盖。

## 限制与修改注意

普通文件 unlink/rename 替换后，旧打开对象保留到最后 close；打开目录仍拒绝删除/替换。挂载仅接受 RedoxFS/Prima v1 配置，不自动格式化；历史 PVFS 数据须显式导出/导入。

节点、路径、句柄和内容区都有固定容量；硬链接、跨启动持久化等能力按具体契约判断。P2a 的代理会话/受限根视图及 P2b 的 Linux 数据面、fork 生命周期、镜像与代理矩阵须连读至 [P2b 收口证据](../../superpowers/reports/2026-11-18-p2b-closeout.md)，再读 [P3 收口证据](../../superpowers/reports/2026-11-25-p3-closeout.md)确认 v2 后继及未覆盖项；旧 P2a 报告中的待办不是当前状态。子任务 rootfs 授权与 fd/cap 继承另见 process 主题；profile 发布及签署以阶段跟踪和正式裁决为准。

## DG-3 现有资源配额后继

[DG-3 契约](../../superpowers/specs/2026-12-03-dg3-quota-audit.md) →
[会话/OFD、页表与审计后继](../../superpowers/reports/2026-12-04-dg3-remaining-quotas.md) →
[合并口径复核](../../superpowers/reports/2026-12-04-codex-dg3-merge.md)。
owner 局部句柄、能力空间聚合与 fork 家族聚合分别解释；上限与计量单位从契约读取，
不在主题页复制。完整阅读链和跨资源限制见 [resources](resources.md)；本页不签署 7-C。
