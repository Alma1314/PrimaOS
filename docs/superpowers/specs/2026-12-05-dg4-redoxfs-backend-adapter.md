---
id: spec-dg4-redoxfs-backend-adapter
kind: specification
authority: scoped-design-contract
status: working-contract-scoped-validation
lifecycle: current
updated: 2026-12-06
---

# DG-4：RedoxFS 后端适配契约（R2 映射，Store 未接线）

## 范围与状态

本文冻结 RedoxFS 如何映射到已冻结的
[`FileBackend`](2026-12-05-dg4-backend-interface.md) 数据路径接口，以及适配所依赖的块层
前置条件。它是**映射契约**；2026-12-05 新增 [prima-redoxfs 稳定版实现](../reports/2026-12-05-redoxfs-stable-backend.md)，
2026-12-06 [默认替换后继](../reports/2026-12-06-redoxfs-default-replacement.md)已接线 Store/Linux 并删除 PVFS，
取得分段 RAM 卷 guest 见证；块设备持久化仍未提供。下列非目标描述本契约最初冻结范围：

- 不引入 RedoxFS 依赖、不接线 Store、不实现真实块设备；
- 持久化、commit 顺序、flush/FUA、`fsync` 与断电一致性仍由 FS-R3/DRV-4 冻结；
- 上位输入为 [RedoxFS 迁移](2026-12-01-redoxfs-migration.md) FS-R1/R2 与
  [Disk 适配见证](../reports/2026-12-04-dg4-redoxfs-adapter.md)。

host 侧只用测试替身见证接口能承载部分完成/失败/身份/epoch，见
[块传输形状 witness 报告](../reports/2026-12-05-dg4-block-backend-host.md)。它不是 RedoxFS
行为或持久化证据。

## 身份与实例代次

| FileBackend | RedoxFS 映射 |
|---|---|
| `InstanceEpoch` | 每次挂载/重开单调发布；跨重启不保证可比较 |
| `BackendObjectId` | 中立接口保留 `u64`；0.9.1 的 `TreePtr` 实际为非零 `u32`，超宽输入拒绝，禁止截断 |
| `FileObjectId` | `(instance, object)`；旧代次一律 `Stale`，不得按同号 inode 命中新实例 |
| `identity` | 对象号 → 当前实例身份；不取得打开引用 |
| `open`/`close` | 取得/释放一个后端打开引用；映射 RedoxFS open/close 通知与孤儿路径 |

- **inode 数值不是授权**：路径解析、受限根、会话与 OFD owner 仍是授权来源；跨实例或
  跨域不因数值相同建立授权。
- 适配层只接收已解析对象号，不接收全局路径；路径解析与符号链接展开留在 Store。
- 只要任一 OFD 或未结算请求引用对象，后端不得复用该 inode；unlink/rename 后旧对象保留
  到最后 `close`，孤儿在归零后回收。RedoxFS 的打开通知/孤儿清单是实现细节，不改变
  可观察契约。

## 操作映射

| FileBackend | RedoxFS 路径 | 完成语义 |
|---|---|---|
| `read` | 文件读经事务/缓存到 `Disk::read` | 返回实际字节；短读合法；`0` 为 EOF；不得把未拷贝字节计为完成 |
| `write` | 文件写经缓存/事务到 `Disk::write` | 返回**实际接受**的字节；允许显式短写；`Err` 不得同时报告完成量 |
| `close` | close 通知/孤儿处理 | 释放引用；`Stale` 只释放本地状态 |
| `identity` | inode → 身份 | 不存在 → `NoEnt`；旧代次引用由对象操作守卫 |

“实际接受”指进入当前实例的文件缓存/事务，**不等于**已持久化。块层短传输或部分写入
必须按实际字节上报；不得用 `Ok(len)` 掩盖，也不得在部分已接受后返回无完成量的 `Err`。

错误映射：`NotFound → NoEnt`、`NotDir/IsDir → NotDir`、`Access → Access`、
`Exist → Exist`、`NoSpace → NoSpace`、传输/事务失败 `→ Io`、旧代次 `→ Stale`。
personality 再把这些映射到 errno/NTSTATUS，适配层不暴露原始 errno。

## 块层前置条件

- 块单位/对齐/容量按迁移契约登记（4096 字节块）；本契约不重定义。
- `Disk` 的 read/write/batched-write 必须返回实际长度或明确错误；短传输是可见结果。
- 上游 `Disk` 无显式 flush；适配层不得声称数据已持久化。`fsync` 的定义、设备
  flush/FUA 或同步写完成语义在 FS-R3 冻结。
- 事务先写缓存块、后发布新提交头；**提交头失败/写入错误/中途失败**的实例状态
  （丢弃并重开 vs 原地恢复）由 FS-R3 冻结。在此之前按“丢弃实例、重新打开”处理，
  不承诺原地重试，也不自动格式化或静默回退 PVFS。
- 容量超限在任何 create/truncate 副作用前拒绝；不伪报成功。

## 持久化与恢复（未冻结）

| 项 | 本契约状态 |
|---|---|
| 数据→提交头顺序 | 迁移契约登记，未实现验收 |
| flush/FUA/同步写 | 未定义 |
| `fsync` | 未定义；R3 冻结 |
| 提交失败实例状态 | 未冻结；暂按丢弃实例处理 |
| 断电一致性 | 未验证，不声称 |
| 挂载版本/迁移 | 只接受冻结版本；非法/高版本拒绝，不自动格式化 |

## host witness 与边界

`prima-runtime/tests/dg4_block_backend.rs` 用测试替身（固定块、单次传输上限、坏偏移）
证明：

- 块层短传输可经 `FileBackend::write` 显式上报为短写，OFD 只推进实际字节；
- 已有进展后失败返回短写，零进展才返回 `Err`；
- 短读在块边界处返回实际字节；
- 重开换代次后旧身份 `Stale`，同号对象仅在镜像内存存续范围内可见（非持久化）；
- `BackendObjectId` 保留超出 `u32` 的对象号。

该 witness **不是** RedoxFS：没有 RedoxFS 事务、缓存、提交头、真实块设备、持久化或
断电模型。

## 未决与重审触发

- RedoxFS 是否报告部分写/部分读的精确字节，需在实际适配时按上游 API 核对；不报告时
  必须按“无完成量错误”处理并登记偏差。
- 打开通知、孤儿与事务的交互、close 失败后的引用状态需在 R2 适配中逐项映照。
- 真实块设备、多核、缓存/提交顺序或共享/权限模型改变时触发复核。

## 非目标

不实现 RedoxFS、不接块设备/Store、不改默认后端、不发布 personality profile、
不勾选 7-F/7-A。
