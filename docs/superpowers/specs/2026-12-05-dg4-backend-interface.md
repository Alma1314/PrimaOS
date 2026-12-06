---
id: spec-dg4-backend-interface
kind: specification
authority: scoped-design-contract
status: implemented-with-limits
lifecycle: current
updated: 2026-12-06
---

# DG-4-1b：最小文件后端接口与对象身份宽化

## 2026-12-06 后继

以下首片与 R2 的未接线、PVFS 编码和 `FileObjectId::node()` 描述保留原冻结基线；
当前实现已按作者要求切换 RedoxFS 并移除该投影、Storage 和旧字节布局，见
[默认替换报告](../reports/2026-12-06-redoxfs-default-replacement.md)。当前 NodeId 是显式后端路径号，32 个存活节点
预算不限制编号宽度；RedoxFS 用 inode-1，文件身份用真实 inode。目录 u16 编码拒绝超宽编号。
文件逻辑长度/偏移上限取卷容量，超限在事务前拒绝；真正事务错误锁住实例，不原地重试。
持久化/flush/断电契约仍未由本片提供。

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

## R2 路径与 OFD 的节点接口（2026-12-05 后继）

在真实 RedoxFS 第二实现出现后，新增 `NodeBackend`：节点快照、单分量 lookup/create/
remove/move、mode、打开引用、显式位置读写/resize、目录项与 seek 上限。
`vfs` 保留既有路径、根视图、链接展开和权限策略；`OpenFiles` 保留 owner/能力域准入、
fork 共享、局部句柄、访问模式、append 和游标，引用获取/释放委托后端。
proxy、bulk 和 WAL/reconcile 的共同执行器改接该接口。

- `Node.id` 是路径层编号，`Node.size` 宽化为 `u64`，`data` 仅供临时 PVFS 桥使用；
  数据读写借用本次串行操作的节点快照，后端更新布局字段，外层更新完成长度。
  成功写入后不能再因元数据刷新失败把已接受字节隐藏成错误。
- RedoxFS 适配保留字节名称：可打印 ASCII（除 `%`、`:`）原样存储，其余字节及
  `%`/`:` 用大写 `%HH` 编码。逻辑名称仍最多 16 B，物理名最多 48 B；
  挂载解码时拒绝非规范拼写，避免冒号、非 UTF-8、Unicode 与字面 `%HH` 相互混淆。
- 此配置在每个新提交头的保留 padding 首 8 B（块内偏移 3168）登记 `PRIMAv1\0`，
  属于同一 RedoxFS v8 中的 Prima 私有使用配置，不冒称上游新格式版本。
  正式包 Header 布局有编译期偏移守卫。挂载必须在 cleanup 前核对最新有效头的标记，
  未标记/未知配置拒绝，不把外来 `%3A` 静默解释为冒号。
  CLI check 只检查头，另打印 profile；原生 RedoxFS 工具看到的是物理编码名称，
  不承诺普通上游卷直接挂载，外部数据须明确导入。
- `NodeBackend::object_id` 将路径编号映射为实际后端对象号。RedoxFS 使用 `inode-1`
  保留路径根 0 和初始 fixture 编号；OFD `FileObjectId` 记录实际 inode，不把偏移映射
  当作授权。当前 32 个存活节点预算含孤儿，保留 16 字节名称/64 字节路径；
  不接收会与 0xfe/0xff 哨兵冲突的外来对象号。
- 带实例后端在 open 副作用之前及每次 OFD 操作检查 epoch；旧实例 close 只释放本地
  槽位。字节存储桥没有独立 epoch，仍由原服务挂载路径发布。
- `DIRFD_ROOT=0xff` 在普通 bulk 与 WAL 状态对账中都表示当前视图根；
  相对路径不能错误地从全局 ROOT=0 起步。绝对路径、真实目录 fd 与越域拒绝规则不变。
- 目录 metadata size 保持 Prima 的 0，不暴露 RedoxFS 分配块数；目录字节流仍为
  原 16 位节点字段，不能表示时返回 Invalid，禁止截断。
- Null 用 inode mode 的 Unix 字符类型 `0x2000` 登记，读 EOF/写丢弃仍由 Prima
  策略实现；上游 FUSE/Redox 对该节点的设备行为不在本片证据内。
- 旧 positioned-I/O 协议的 4095 为饱和哨兵，不能因新后端变大而成为真实位置。
  验证句柄/epoch/访问模式后，读返回 EOF；非空写 NoSpace、空写 0，均不改游标。
- 代理视图预置由服务控制路径在固定目录上调用底层节点创建；不能临时放开服务根的
  写权限后再尝试恢复。首次提交之后发生 I/O 失败，重开后根仍须为原 0555。
  这不向文件协议客户端开放绕过路径授权的入口。
- `populate_root` 只用于显式构建全新文件系统，已有条目返回 Exist；启动挂载不调用它。
  宿主工具 `create-rootfs NEW_PATH SIZE_BYTES` 创建带原 fixture 的真实 RedoxFS 镜像。

这是 0.x Rust 源码接口调整，调用方需重编译；没有扩大或发布 personality profile，
旧 PVFS 磁盘版本与线上编码保持原范围。host 接线/限制见
[稳定版后继报告](../reports/2026-12-05-redoxfs-stable-backend.md)。

## 未冻结/未实现

- 默认 Store 后端切换、用户态堆与预算：未做；路径/OFD 已取得 RedoxFS host 接线，映射见
  [适配契约](2026-12-05-dg4-redoxfs-backend-adapter.md)。
- 块设备、写排序、flush/FUA、`fsync`、短写/满盘故障注入、提交失败实例状态、
  断电一致性：未做（FS-R3/DRV-4）。
- 跨重启持久身份、在途请求携带身份与队列化提交：未做。
- 并发/多实例、性能、真实设备：未验证。

## 非目标

不实现 Btrfs 抽象、插件系统或多层转发；不扩大 personality 文件语义；不勾选阶段退出项。
