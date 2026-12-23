---
id: plan-redoxfs-full-replacement
kind: plan
authority: execution-plan
status: in-progress
lifecycle: current
updated: 2026-12-20
---

# RedoxFS 稳定版全面替换 PVFS

## 目标与决定

作者于 2026-12-05 要求移除 PVFS、全面采用 RedoxFS，允许修改版本并优先使用最新稳定版。
遵循[迁移契约](../specs/2026-12-01-redoxfs-migration.md)、[后端接口](../specs/2026-12-05-dg4-backend-interface.md)
与[打开对象边界](../specs/2026-10-23-vfs-libos-foundation-design.md)。
不保留运行时 PVFS 开关；历史材料保留原证据身份。此计划不是阶段签署。

## 实施顺序与退出观察

- [x] 查询 crates.io 非撤回稳定版，校验发布包，保留 MIT 通知与本地改动记录。
- [x] 在根 workspace 增加真正调用 RedoxFS 的 `FileBackend`；验证 OFD、unlink/rename、
  稀疏写、truncate、旧 epoch、失败实例禁止重试；裸机核心编译。
- [x] 显式宿主镜像 create/check；拒绝覆盖、非法尺寸、未知格式、坏校验与空盘。
- [x] 从 `vfs.rs` 抽出与磁盘布局无关的路径/根视图/授权策略；节点、父关系、目录枚举、
  chmod、符号链接、虚拟 null 设备全部映射到 RedoxFS 与用户态策略，不能封装旧 PVFS 镜像。默认 Store 与 Linux 本地会话均已使用 RedoxFS。
- [x] 将 `OpenFiles` owner/能力域准入、fork 共享、最后 close、append 与 epoch 守卫接到
  真后端；去除 OFD 层对节点表 `open_refs`、槽位范围和内容搬移的依赖；RedoxFS host 见证已取得，
  原生/代理/bulk/WAL 共同执行器已接 RedoxFS。
- [x] 提供固定 128 页、可回收的用户态分配器；host 覆盖耗尽/回收，guest 卷和缓存位于有界堆；种子暂存映射在挂载前释放。
  上游 infallible allocation 的 OOM 仍为服务终止/停住，未取得完整长期运行或所有 OOM 可恢复证据。
  当前普通 Segment 上限 149 页，小于 RedoxFS 最小卷 260 块；堆与卷须按现有额度
  分段提供/映射，不能为迁移放宽旧越界和域配额负例。
- [x] `prima-initgen`/构建脚本创建 RedoxFS rootfs；Store 段布局与 Linux 本地 RAM fixture
  改用同一后端；审计所有原生、批量、异步、代理及恢复路径，不依赖一页镜像假设。
- [x] 在 DRV-3 设备基础上冻结 FS-R3 的写排序、flush/`fsync` 与失败实例状态；连接
  用户态块服务，验证跨重启与崩溃窗口；宿主 sync_all 不替代设备持久化证明。
  显式 disk-store 配置、两轮 24 次 QEMU 与证据边界见[FS-R3 / DRV-4 报告](../reports/2026-12-06-redoxfs-block-persistence.md)；默认无设备配置保留 RAM。
- [x] 完成默认后端切换后删除 `vfs/pvfs.rs`、旧格式编解码/压实逻辑及专属 fixture；保留有价值的
  语义/权限/失败测试并移到新后端，不通过删除失败断言“通过”迁移。
- [ ] workspace、lint、原生 VFS/Linux/代理/异步/进程生命周期与完整 QEMU 回归；
  更新材料包、compat 两表的适用输入、主题索引及阶段证据，默认镜像只有 RedoxFS。

## 当前边界与失败处理

实现证据见[稳定版后端报告](../reports/2026-12-05-redoxfs-stable-backend.md)，
默认替换后继见[Store/Linux 与删除报告](../reports/2026-12-06-redoxfs-default-replacement.md)，
当前实现总状态仍以[阶段跟踪](../../authority/implementation-stages.md)为准。
默认后端现为 RedoxFS；代码替换不等于 FS-R3 持久化或完整机器回归签署。
原始日志保留 target 或 /tmp；镜像和发布包归档不提交。

不自动升级旧 PVFS 数据；需要迁移时按文件与元数据显式导出/导入并核对。
版本、格式、缓存提交顺序、分配器或共享模型变动时重跑相关正反例与机器回归。

## 真实盘闭环执行顺序

合并自 2026-12-06 短计划（[恢复台账](../../lifecycle.json)），原基线 `fbd5f67b4fbda78eeae114a19ad1dfc24eb0e602`。按 [FS-R3 / DRV-4 契约](../specs/2026-12-06-redoxfs-block-persistence.md)先落实事务双屏障、失败实例检查与第三方补丁来源，再复用 VirtQueue 建立用户态块设备和认证共享缓冲。管理器连接 BETA 与真实盘 Store，无设备时保留 RAM 配置。

原计划分开验证 host 崩溃窗口与独立 QEMU 的跨块写、flush、两次启动读回和故障，最后回归 workspace、lint 和默认 QEMU 并更新索引。host `sync_all` 不替代 guest `T_FLUSH`。原短计划记录有界交付，实际失败、整改和未覆盖项以[实施报告](../reports/2026-12-06-redoxfs-block-persistence.md)为准，不据此关闭 7-F、IOMMU、实机断电或受管 Store 透明重启。
