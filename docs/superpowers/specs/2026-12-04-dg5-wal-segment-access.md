---
id: design-dg5-wal-segment-access
kind: specification
authority: scoped-design-contract
status: accepted-scoped
lifecycle: current
updated: 2026-12-04
---

# DG-5-2d-2a：Store WAL 段访问与布局

## 问题

`RequestLog`/`WalWriter` 需要一段**连续可写字节**；Store 服务当前映射 6 页持久段
（24576 B），第 0 页是状态字 + PVFS 镜像，第 1..5 页未用。服务二进制带
`#![deny(unsafe_code)]`，而 Rust 无法从映射 VA 安全构造切片。该选择决定后续服务
接线与容量，必须先冻结。

## 布局（冻结）

| 区域 | 偏移 | 大小 | 用途 |
|---|---|---|---|
| 状态字 | 0..8 | 8 B | 既有 SPEC-112 状态 |
| PVFS 镜像 | 8..4096 | 4088 B | 既有 VFS，不改 |
| WAL 段 | 4096..24576 | 20480 B | `PWLG` 段头 + 记录 |

- WAL 段头 `segment_bytes = 20480`；一个 bulk 批的 Admit+Effect+Result 约 8.5 KiB，
  可容纳约两条完整批记录；容量不足返回 `Full`，不覆盖未确认记录。
- 段所有权：管理器创建 6 页段并移交；重启时须由监督者/管理器重新移交同一段。
  当前管理器不保留重发副本，重启接线属 DG-5-4b。
- WAL 与 PVFS 不共享任何字节；VFS 操作不得写到 offset ≥ 4096。

## 方案

| 方案 | 内容 | 代价 | 结论 |
|---|---|---|---|
| **A 审计过的 unsafe 切片（选定）** | 服务在段映射成功后调用一个 `#[allow(unsafe_code)]` 函数，从 `SERVICE_DATA_VA + 4096` 构造 `&mut [u8]`（20480 B），交给 `RequestLog` | 服务首次引入 unsafe；需固定不变量、审计与 QEMU 证据 | **选定**：最小改动，保持 WAL API 与 host 测试不变 |
| B 字节访问 trait | WAL 改经 syscall 读写；扫描需 4 KiB 暂存与复制查询结果 | 大改 scan/writer/query；2 页服务栈压力；性能与错误路径变多 | 未选 |
| C 服务堆 + 分配器 | 用受管堆承载 WAL | 需要分配器、容量预算与新的 OOM 语义 | 未选 |

## 方案 A 的安全不变量

1. 调用前 `memseg_map` 已成功映射 6 页 RW；映射失败不得构造切片。
2. 切片起点 `SERVICE_DATA_VA + 4096`，长度固定 20480，完全落在映射内。
3. 服务单线程持有该段；切片存活期间不得另有 Rust 引用/系统调用写入同一区域，
   且不得与 `SegmentStorage`（偏移 8..4096）重叠。
4. 生命周期不超过段映射；卸载/销毁前先丢弃 `RequestLog`。
5. 段内容按不可信字节处理：`open` 只经 `parse_*`/CRC 校验，不按类型直接读取。

违反任一条件即内存安全或日志一致性缺陷；实现必须把函数局部化并附安全注释。

## 验证与出口

| 注入 | 层 | 观察 |
|---|---|---|
| 映射失败/容量小于 24576 | QEMU | 不构造切片；服务返回确定错误，不降级为无日志成功 |
| 重复 bulk 批 | QEMU | 第二次不执行，返回既有完成页 |
| 跨服务重启 | QEMU（监督者接线后） | 段重开、请求表重建、旧 epoch 不命中 |
| PVFS 与 WAL 边界 | host + QEMU | VFS 写入不超过 4096；WAL 不写第 0 页 |
| 段中部损坏 | host | `open` fail-closed，不格式化 |

host 侧仍用 `&mut [u8]` 测试编解码/请求表；unsafe 只存在于服务适配层，不被 host
测试覆盖，必须由 QEMU 与代码审计分别举证。

## 非目标

- 不在此切片接线 RequestLog、不分配/移交段、不实现重启。
- 不实现压实/保留窗口；容量满显式拒绝。
- 不把 WAL 用于旧同步文件协议或 Gate 请求（Gate 无稳定请求 id）。
