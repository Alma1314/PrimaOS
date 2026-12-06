---
id: design-dg4-file-objects
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-07
---

# DG-4-0：文件对象身份、实例寿命、打开引用与最小后端接口

## 范围

[DG-4](../plans/2026-12-01-design-gap-closure.md) 与 FS-R1/R2 的提交语义部分：
冻结文件对象**身份**、文件系统**实例寿命**、打开引用（OFD）与最小后端接口，
并列出块提交、持久化顺序、flush/FUA、`fsync` 与提交失败实例状态在 FS-R3/DRV-4
才冻结的矩阵。

本契约与
[RedoxFS 迁移](2026-12-01-redoxfs-migration.md) 配套：PVFS 保留为测试后端，
默认后端不切换，不实现 RedoxFS 接线、块设备或持久化。DG-4-1 已交付身份与
OFD 分离的 host 实现；块提交与持久化仍待 FS-R3/DRV-4。不勾选 7-F/7-A。

## 现状审计

| 项 | 现有实现 | 缺口 |
|---|---|---|
| 对象身份 | `NodeId = u8`，`MAX_NODES = 32`（`prima-runtime/src/vfs.rs`） | 截断 RedoxFS 对象号；无实例 epoch；数值即内部索引 |
| 节点引用 | `Node.open_refs: u8`，打开时检查 `u8::MAX` | 仅内存；无后端/实例归属 |
| 打开对象 | `OpenFiles<N>` + `OpenFile{node, offset, access, append, owners: u32}`；`HandleId` 为服务内部索引 | OFD 直接绑定 `NodeId`，未与后端对象身份分离 |
| 存储接口 | `Storage::read` / `Storage::write`：写入完整或存储不变 | 不支持部分完成/短写/错误分类；无 flush/同步 |
| 路径与授权 | `open_in` 先在受限视图内逐分量解析，后端只接收已解析对象 | 后端对象号不是 Capability；跨实例不因数值相同授权 |
| 删除/替换 | `unlink`/`rename` 保留旧对象到最后 `close`（`open_refs`） | 依赖内存引用；实例卸载后的旧引用语义未定义 |
| 服务表 | DG-3 后继：全局 9 OFD、每认证 owner 8、每内核能力空间 8；线 fd 3..10、Linux fd 16/进程 | owner 局部句柄与空间聚合已接入；fork 家族仍非聚合域 |
| 磁盘/持久化 | 未实现；RAM 镜像仅进程内 | 块单位、对齐、提交顺序、断电一致性未定义 |

## 对象身份

- **后端对象号不是授权**：`BackendObjectId`（如 RedoxFS inode）只在本实例内有意义；
  它不替代 Capability、路径权限或会话身份。
- **文件对象身份** `FileObjectId = (instance_epoch, backend_object_id)`：
  - `instance_epoch` 在每次挂载/重开时由服务单调生成，跨重启不保证可比较；
  - 打开的 OFD、在途请求与结果都记录 `FileObjectId`；
  - 旧 epoch 的引用一律 `ESTALE`，不得按数值相同命中新实例对象。
- **生命周期**：只要任一 OFD 或未结算请求引用该对象，后端对象身份不得复用。
  `unlink`/`rename` 替换后旧对象继续存在到最后引用释放；孤儿在最后 close 后回收。
- **跨域**：不同能力空间/客户端以相同数值引用同一对象，不因此获得授权；
  授权仍由路径解析、受限根、会话与 OFD owner 决定。

### R1 实现口径（DG-4-1）

- `FileObjectId { instance: InstanceEpoch, node: NodeId }` 与 `InstanceEpoch(u32)`
  已加入 `prima-runtime`；每个 OFD 记录 `FileObjectId`，句柄操作先校验 owner
  再校验实例代次。
- `OpenFiles::bind_instance` 发布新代次；既有表项全部视为旧实例引用，对象操作
  返回 `VfsError::Stale`（服务映射 `ESTALE`），`close` 只释放槽位、不触碰存储。
- Store 在每次成功挂载时递增并发布代次，随后 `recover_open_files` 回收镜像内
  旧引用；重新挂载不得把旧 `FileObjectId` 当作跨实例句柄。
- `unlink`/`rename` 的延迟回收、dup/fork 共享 OFD 与 owner 位沿用既有实现，
  新增 host 负例覆盖旧代次失效、同号不命中与旧 close 不误减新实例引用。
- **未实现**：独立后端 trait（当前仅 PVFS，直接调用已成型的 `vfs` 函数）；
  `NodeId` 仍为 `u8`；跨重启持久化、在途请求携带身份与队列化提交未接线。
- **R2 前置（2026-12-04）**：独立探针已有 RedoxFS Disk 经 Prima `Storage` 的 host
  见证（创建/写入/重开、写失败 `EIO` 不发布），但未接 Store、无用户态堆或对象号
  宽化；见[适配报告](../reports/2026-12-04-dg4-redoxfs-adapter.md)。

## 实例寿命与重新挂载

- 实例在挂载成功时发布 `instance_epoch`；卸载/重开使旧 epoch 全部失效。
- 重新挂载（RAM 或磁盘）必须重新解析路径取得新身份；不得把旧 `FileObjectId`
  当作跨实例句柄。
- 未知格式版本、坏镜像或 I/O 失败**不得自动格式化或静默回退**；服务以明确错误
  停止并保留证据（沿用迁移契约）。
- 实例故障后是否可原地继续由 FS-R3 冻结；在此之前按“丢弃实例、重新打开”处理，
  不承诺原地重试。

## 打开引用（OFD）

- **两层引用分离**：
  - **OFD**：游标、访问模式、append、`owners` 位图、`FileObjectId`；
  - **节点引用** `open_refs`：归后端/实例，表示有 OFD 引用该对象。
- **dup/fork** 共享同一 OFD（同一 `HandleId`，增加 owner 位）；独立 `open` 得到
  新 OFD 与新游标。`CLOEXEC` 在 exec 时按前端标记关闭对应 owner。
- **最后 owner 关闭**才减 `open_refs`；打开过程中先预留表项，失败回滚，不半发布。
- `HandleId` 仅服务内部索引；槽位复用时不得让旧客户端借用新对象的授权。
- 原设计输入为服务全局 8、Linux fd 16；DG-3 后继采用全局 9/每 owner 8、
  owner 局部句柄，见文末。本文的身份迁移提案不再另改该配额。

## 最小后端接口

只为 PVFS/RedoxFS 的实际使用点提炼，不预建 Btrfs 抽象或多层转发。语义（非代码）：

| 操作 | 输入 | 成功 | 失败/部分完成 |
|---|---|---|---|
| lookup | 父目录对象、单个名字 | 对象身份与元数据 | `NotFound`/`NotDir`/非法名 |
| getattr | 对象身份 | 类型/大小/权限 | `NotFound`/`Stale` |
| read | 对象身份、偏移、长度 | 实际读取字节数 | `Io`；不得把短读当完整读 |
| write | 对象身份、偏移、数据 | **实际写入字节数** | `Io`/`NoSpace`；允许显式短写，不得以布尔值掩盖部分完成 |
| readdir | 目录对象、游标 | 批条目 | `NotDir`/`Io` |
| create/mkdir | 父目录、名字、权限 | 新对象身份 | `Exist`/`NoSpace`/`Access` |
| unlink/rmdir | 父目录、名字 | 删除命名/保留旧对象 | `NotFound`/`NotDir`/`NotEmpty` |
| rename | 两个目录项 | 原子命名替换（实例内） | 失败不改变任一命名 |
| truncate | 对象、长度 | 新大小 | `NoSpace`/`Access` |
| sync/fsync | 对象或实例 | 达到已冻结的持久化点 | `Io`；失败实例状态由 FS-R3 定义 |

- 路径解析、受限根、符号链接与 dirfd 在 Store 层完成；后端不接收未授权全局路径。
- 所有返回值区分“未发生/已完成/部分完成”；PVFS 的“全写或不变”只是后端的
  一种实现，不是通用契约。
- 后端不得暴露原始对象号作为授权凭据；错误到 `errno`/NTSTATUS 的映射留在
  personality。

## 持久化与提交（FS-R3/DRV-4 冻结项）

| 项 | 必须冻结的内容 | 当前状态 |
|---|---|---|
| 块单位/对齐/容量 | 4096 字节块、偏移与长度对齐、设备容量来源 | 迁移契约登记，未接设备 |
| 数据→提交头顺序 | 数据块持久化后才发布新提交头/代次 | 未实现 |
| flush/FUA/同步写 | 上游 `Disk` 无显式 flush；适配须提供设备 flush 或同步写完成语义 | 未实现 |
| `fsync` | 数据与元数据达到持久介质的定义与错误 | 未实现 |
| 短写/满盘 | 显式短写报告；超容量拒绝；不伪报成功 | 仅 RAM 全写模型 |
| 提交失败实例状态 | 丢弃实例并重开，或原地可恢复；须有协议与证据 | 未冻结 |
| 断电一致性 | 未验证前不得声称 | 未验证 |
| 挂载版本/迁移 | 只接受冻结格式版本；非法/高版本拒绝；导出导入迁移 | 格式 8 登记，未接线 |

## 注入矩阵

| 注入 | 层 | 观察 | 出口 |
|---|---|---|---|
| RAM 镜像重新打开 | host | 对象身份与内容保留；旧 epoch 引用失效 | FS-R1/R2 |
| unlink 后旧 OFD 读 | host | 旧对象保留到最后 close | 既有 host 语义 |
| fork/exec/exit 引用 | host + QEMU | owner 位增减、CLOEXEC、最后关闭减引用 | R2 矩阵 |
| 跨 QEMU 重启 | QEMU（设备） | 文件保存；旧 `FileObjectId` 不命中 | FS-R3 |
| 满盘/短写 | 故障注入 | 显式短写/`NoSpace`，不伪报成功 | FS-R3 |
| 提交头失败 | 故障注入 | 实例按冻结策略失效/重开 | FS-R3 |
| 非法镜像/版本不符 | host + QEMU | 拒绝挂载；不自动格式化 | R1/R3 |
| 跨域数值相同 | host | 不因对象号相同获得授权 | R1 负例 |

## 实现切片

| 切片 | 交付 | 依赖 |
|---|---|---|
| DG-4-0 本契约 | 身份、实例寿命、OFD、最小后端接口与提交矩阵 | 设计输入 |
| DG-4-1 FS-R1 身份/OFD 分离 | `FileObjectId`、实例 epoch、跨实例负例（host 已交付）；后端接口推迟到 R2 | R0 |
| DG-4-2a FS-R2 Disk 适配见证（已交付 host） | 独立探针中 `redoxfs::Disk` 落在 Prima `Storage` 上；创建/写入/重开/写失败 `EIO` 不发布 | R1 |
| DG-4-2 FS-R2 RAM 接线 | 用户态堆、Store 后端切换与 RedoxFS 对象号宽化、原生/Linux 文件回归 | R1、DG-4-2a |
| DG-4-3 FS-R3 块提交 | 设备、写排序、flush/fsync、故障矩阵 | R2 + DRV-4 |
| DG-4-4 报告 | 命令、结果、失败与限制 | 各实现片 |

## 偏差与未决

1. `NodeId = u8` / `MAX_NODES = 32` 截断上游对象号；R1 已冻结 `FileObjectId`
   身份类型，但 PVFS 后端对象号仍是 `u8`，宽化与线协议版本推迟到 RedoxFS 接线
   （R2）。
2. `Storage` 只支持“全写或不变”，不支持部分完成；后端接口须改为显式长度。
3. `open_refs: u8` 上限 255；新模型容量与配额随 R1 重定。
4. DG-3-2 已接入每客户端 8/全局 9、owner 局部句柄与内核能力空间聚合；当前
   `cap_space` 与 Process 1:1，fork 家族聚合仍未实现。
5. 无磁盘、块设备、flush/FUA 或掉电模型；FS-R3 前不声明持久化或断电一致性。
6. RedoxFS 未接线；PVFS 仍是当前实现，host 语义不自动外推。
7. 跨 personality 共享打开/锁/删除语义未冻结；不得只在一个前端检查。
8. 后端 trait 未引入：仅有 PVFS 一个后端时直接复用 `vfs` 函数；RedoxFS 接线时
   再按最小操作表提炼，避免单实现抽象。

## 非目标

- 不实现 RedoxFS 接线、块设备、flush/fsync 或默认后端切换。
- 不发布新 personality profile，不扩大 Linux/Windows 文件语义。
- 不预建 Btrfs 抽象、插件系统或多层转发。
- 不勾选 7-A/7-F；不改变 P3/P2 组织级复核状态。

## 2026-12-04 配额与句柄后继

[DG-3 契约](2026-12-03-dg3-quota-audit.md)与
[实现报告](../reports/2026-12-04-dg3-remaining-quotas.md)将 Store 全局 OFD 表扩到 9，
每认证 Process owner（含旧管理器共享 owner 0）最多 8 个，保留冻结的 F1 八句柄
回收压力。`HandleId` 为 owner 局部号，映射到全局 OFD；线 fd 仍为 3..10。
fork 共享 OFD 并复制局部号，父关闭/复用不改变子引用。对象身份与实例 epoch
已由 [DG-4-1](../reports/2026-12-04-dg4-file-object-identity.md) 落地；本节的
配额/句柄后继与之一并生效，但 RedoxFS 接线、块提交与持久化仍未完成。

## 2026-12-06 后继：FS-R3 / DRV-4

[真实盘契约](2026-12-06-redoxfs-block-persistence.md)冻结用户态块通道、数据/提交头双
屏障和失败实例处理，明确修订本文件操作表对介质错误的无副作用承诺；参数与权限预检
仍无副作用。[实施证据](../reports/2026-12-06-redoxfs-block-persistence.md)按独立真实盘
配置、host 故障模型与默认回归分别解释，不以 RAM 或宿主文件同步代替 T_FLUSH。
本文件先前“未冻结/未实现”描述保留为当时切片的输入。
