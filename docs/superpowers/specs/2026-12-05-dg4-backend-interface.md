---
id: spec-dg4-backend-interface
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-05
---

# DG-4-1b：最小文件后端接口与对象身份宽化

## 范围与状态

落实 [DG-4-0 契约](2026-12-03-dg4-file-objects.md) 中“最小后端接口”的**文件数据路径**
子集，并完成对象身份宽化：

- 冻结 `FileBackend`：`instance` / `identity` / `open` / `read` / `write` / `close` /
  `lookup` / `truncate`（波次 3 增加 R2 路径解析与 ftruncate 所需的两项）；
- 宽化 `NodeId`（`u8` → `u32`），新增 `BackendObjectId(u64)`，并把
  `FileObjectId` 改为 `(InstanceEpoch, BackendObjectId)`；
- 提供参考 OFD 适配 `BackendFiles`，在 host 上见证短读、部分写、失败原子性、
  旧实例代次失效与身份/OFD 分离。

本片**不接 Store**、不切换默认后端、不实现 RedoxFS、不加依赖、不引入 Linux/Windows
策略。DG-4 不整体关闭，不勾选 7-F/7-A，不改变 P2/P3 组织级复核状态。

## 对象身份

| 类型 | 宽度/组成 | 冻结语义 |
|---|---|---|
| `InstanceEpoch(u32)` | 每次挂载/重开单调发布 | 跨重启不保证可比较；旧代次不得按数值相同命中 |
| `NodeId = u32` | PVFS 槽位/对象号 | 取值仍受 `MAX_NODES` 约束；类型不再在 255 处截断 |
| `BackendObjectId(u64)` | 后端对象号（如 RedoxFS inode） | 只在本实例内有意义；**不是授权凭据** |
| `FileObjectId` | `(instance, object)` | 打开对象、在途请求与结果的核对身份 |

- `FileObjectId::node()` 只把落在 **PVFS 槽范围**（`0..MAX_NODES`）的对象号映射为
  PVFS 本地节点号；更大的对象号（含 u32 类型范围内的 32/255/256/`u32::MAX`）返回
  `None`，不截断。`TryFrom<BackendObjectId> for NodeId` 只做 u32 类型宽度转换，
  明确**不**承诺槽有效性。
- `FileObjectId::is_stale(instance)` 是统一守卫；旧代次一律 `VfsError::Stale`。
- 数值相同不建立授权或跨实例命中；路径解析、受限根、会话与 OFD owner 仍是授权来源。

### 编码与兼容

- PVFS 镜像（v3）未变：节点父号仍占 1 字节，节点表头部计数仍 1 字节；真实取值
  都在冻结范围内，`encode_node`/`decode_node` 做范围校验。
- 中性目录记录的节点字段仍为 `u16`（高字节 0）；线协议宽度不变，PVFS 节点值不变。
  RedoxFS 超过 16 位的对象号如何上线由 R2 冻结新线协议版本，不在本片外推。
- `FileInfo.id` 的线编码本来就是 `u32`；宽化后 PVFS 数值不变。

## 后端操作语义

| 操作 | 输入 | 成功 | 失败/部分完成 |
|---|---|---|---|
| `instance` | — | 当前实例代次 | — |
| `identity` | 对象号 | 当前 `FileObjectId` | 对象不存在 → `NoEnt` |
| `open` | 对象号 | `FileObjectId`，取得一个后端引用 | 失败不得留下已打开引用 |
| `read` | 身份、偏移、缓冲区 | 实际读取字节数（`0` 为 EOF/无进展） | `Io`/`Stale`；不得把短读当完整读 |
| `write` | 身份、偏移、数据 | **实际写入字节数** | `Io`/`NoSpace`/`Stale`；允许显式短写 |
| `close` | 身份 | 释放打开引用 | `Stale`（旧代次）、后端错误可重试 |
| `lookup` | 目录身份、单个名字 | 目标身份；名字不存在 `Ok(None)` | 父非目录 `NotDir`、非法名 `Invalid`、旧代次 `Stale` |
| `truncate` | 身份、精确长度 | 缩小截断/增长补零完成 | 非普通文件 `Invalid`、容量 `NoSpace`、`Io`/`Stale`；不返回部分完成量 |

冻结规则：

1. **显式长度**：`read` 返回 `0..=out.len()`，`write` 返回 `0..=data.len()`；返回值不得超过
   对应缓冲区，也不得把未完成的字节计为完成。
2. **失败不伪报成功**：返回 `Err` 时不得同时报告完成量；若已提交部分字节，必须返回
   `Ok(n)` 显式短写。调用方在 `Err` 时不得推进游标或声明数据已写入。
3. **旧代次**：所有对象操作先经 `check_current`（默认实现）；旧 `FileObjectId` 一律
   `Stale`，不回落新实例的同号对象。
4. **寿命**：`open` 取得引用，`close` 释放；`identity` 只查询身份、不取得引用。
   `unlink` 后旧对象保留到最后 `close` 由后端负责。
5. **持久化边界**：本接口不定义 flush/FUA/`fsync`、块提交顺序或断电一致性；返回的
   完成量只表示实例内可见，不外推为已持久化。
6. **lookup 不做授权**：只把“目录+名字”解析为目标身份；受限视图、根、符号链接与
   dirfd 仍由 Store 检查，后端不接收全局路径，也不因名字/对象号相同建立授权。
7. **truncate 精确长度**：增长补零、缩小截断，不改变调用方 OFD 游标；访问权限由
   调用方按打开时授予的 access 检查。失败不声明成功，也没有“部分完成量”。

错误使用中立的 `VfsError`；personality 负责映射 errno/NTSTATUS。实现不得把后端对象号
作为授权凭据。

## 参考 OFD 适配 `BackendFiles`

`BackendFiles<B, N>` 只负责数据路径的 OFD 语义，**不**包含 owner/能力空间策略
（那是服务层 `OpenFiles` 的职责）：

- 每个 OFD 记录 `FileObjectId` 与独立游标；同一对象两次 `open` 共享身份、游标独立；
- 读/写前比对当前实例代次；短读/短写只推进实际字节；
- 后端报错或违反长度契约（返回超过缓冲区的计数）时不推进游标、不报告完成；
- 表满时先拒绝，调用后端前无副作用；
- 旧代次 `close` 只释放本地槽位，不触碰新实例的引用计数。

它是 host 见证与 R2 接线的参考形状，不是生产打开表；服务层配额、owner 位与 fork 共享
仍由 `OpenFiles` 与 DG-3 后继负责。

## PVFS 适配层（波次 2A）

`PvfsBackend<S: Storage>` 让现有 PVFS 镜像实现 `FileBackend`，作为 R2 的可替换点：

- 对象号：`NodeId` ↔ `BackendObjectId` 显式映射；超出 PVFS 槽范围
  （`0..MAX_NODES`）返回 `NoEnt`，不截断、不回落到其他节点。
- `identity` 用 `vfs::metadata` 语义：已回收槽返回 `NoEnt`。
- `open` 与 `OpenFiles::open` 一致：`open_refs` 饱和上报 `TooManyOpen`，失败不改节点。
- `read`/`write` 复用 `vfs` 数据路径，并按 OFD 服务语义对齐错误形状：**目录读/写返回
  `BadHandle`**（与 `OpenFiles` 一致）；符号链接读 `Invalid`、直接写 `NotDir`；
  `/dev/null` 读 `0`、写丢弃并报全长。
- `close` 与 `OpenFiles::close` 一致：减少 `open_refs`，孤儿在最后关闭时回收。
- `lookup` 复用 `vfs::lookup`：名字缺失返回 `Ok(None)`，父非目录/非法名/旧代次按表报错；
  不做视图或授权检查。
- `truncate` 复用 `vfs::resize`：精确长度、增长补零、非普通文件 `Invalid`、
  超容量 `NoSpace`；不改 OFD 游标，失败不声明成功。
- 存储原语是“全写或不变”，因此 PVFS **不产生短写**：容量不足返回 `NoSpace`，存储失败返回
  `Io`，都不报告完成量。多步操作中途失败可能已改动镜像，这不属于 OFD 原子性承诺；
  `BackendFiles` 在错误时不推进游标。
- 路径解析、受限视图与授权仍在 Store：适配层只接收已解析对象号，不接收全局路径。
- `BackendFiles` 增补 `seek`（绝对游标，纯本地）与 `into_backend`：后者**只**在所有
  OFD 已关闭时返回后端，否则原样退回本表（`Err(self)`），不静默丢弃引用。
- `PvfsBackend::bind_instance` 发布新代次（重挂/重开）；既有 OFD 随即成为旧实例引用
  （`Stale`），调用方随后 `recover_open_files` 清理镜像内旧引用。

host 上以同一初始镜像分别经 `OpenFiles` 与 `BackendFiles<PvfsBackend>` 执行
创建/写/seek/读/关闭，最终镜像逐字节一致（含引用计数），见
[PVFS 适配 host 报告](../reports/2026-12-05-dg4-pvfs-backend-host.md)。

## 与 DG-4-0 操作表的关系

本片冻结当前文件数据路径 + 路径解析 + ftruncate 实际使用的八个操作。DG-4-0 操作表中
的 getattr/readdir/create/unlink/rename/sync 仍留在 `vfs`/Store：readdir 需要与 R2
线协议一起冻结中性名字/记录 ABI，getattr 与 create/rename 尚未被第二实现塑形，sync
依赖 FS-R3 的持久化点定义。路径整体解析、受限根、符号链接与 dirfd 继续在 Store 层
完成；后端只接收已解析的目录对象与单个名字，不接收未授权全局路径。

## 集成修复登记

`NodeId` 宽化是源码级公共类型变更，两处跨 crate 集成由 lead 在共享树完成，不属于本片
owned 文件：

1. `libos/linux/src/linux.rs`：中性 stat 记录 `id` 去掉 `as u8`（直接赋给 `NodeId`）。
2. `prima-user/src/service.rs`：三处 staged 起点改为 `let start = vfs::NodeId::from(staged.start);`。

另有一处 lint 级集成待处理：`prima-runtime/src/bulk_exec.rs` 中
`u32::from(info.id)` 在 `NodeId = u32` 后成为无操作转换；建议改为
`info.id.to_le_bytes()`（字节语义不变）。详见[host 报告](../reports/2026-12-05-dg4-backend-host-report.md)。

## 未冻结/未实现

- Store 后端切换、RedoxFS 接线、用户态堆与预算：未做；RedoxFS 映射见
  [适配契约](2026-12-05-dg4-redoxfs-backend-adapter.md)。
- 块设备、写排序、flush/FUA、`fsync`、短写/满盘故障注入、提交失败实例状态、
  断电一致性：未做（FS-R3/DRV-4）。
- 跨重启持久身份、在途请求携带身份与队列化提交：未做。
- 并发/多实例、性能、真实设备：未验证。

## 非目标

不实现 Btrfs 抽象、插件系统或多层转发；不扩大 personality 文件语义；不勾选阶段退出项。
