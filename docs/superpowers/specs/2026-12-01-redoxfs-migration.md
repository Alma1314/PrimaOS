---
id: design-redoxfs-migration
kind: specification
authority: storage-route-decision-and-design
status: scope-confirmed-design-pending
lifecycle: current
updated: 2026-12-20
---

# RedoxFS 替换 PVFS 与长期 Btrfs 路线

近期将 Store 的文件系统后端从 PVFS 迁向 RedoxFS，保留 Prima 的认证、根视图、
打开对象和 LibOS 适配边界；长期考虑 Btrfs。迁移按宿主验证、用户态 RAM 接线、
真实磁盘与恢复验收分片，默认后端切换必须有机器证据。

## 1. 决定与上位约束

作者在 2026-12-01 明确指示“先用RedoxFS替换 PVFS，长期考虑btrfs”。RedoxFS
是近期选定方向，Btrfs 是长期评估方向，不是同时实施的第二个后端或当前必交付项。
2026-12-05 作者进一步明确“移除 PVFS 全面改用 RedoxFS”，允许修改 RedoxFS 版本，
并要求优先使用最新稳定版。最终交付不保留可选 PVFS 实现；历史规范与证据保留其原范围。
删除实现须在调用方迁移、等价语义和 QEMU 回归之后完成，不能把删除本身视为迁移完成。
执行与剩余项见[全面替换计划](../plans/2026-12-05-redoxfs-full-replacement.md)。

上位为[白皮书 §11](../../authority/prima-os.md#11-namespace-与文件系统)、
[原语规范](../../authority/cosir-primitives.md)、
[VFS/打开对象契约](2026-10-23-vfs-libos-foundation-design.md)、
[LibOS 数据通路](2026-11-10-libos-data-path.md)和
[阶段 7 范围](2026-10-31-stage7-scope-decisions.md)。该指令选择迁移路线，
不签署阶段、发布新 profile 或冻结全部 G2/G3/G4/G5。各实现切片先明确其接口与失败语义。

当前实现及验收只查[阶段跟踪](../../authority/implementation-stages.md)；早期 PVFS 契约和
报告中的容量、镜像与 syscall 观察保留原范围。迁移偏差必须登记，不能用上游行为覆盖原契约。

## 2. 首片输入与来源

首片 FS-R0（历史输入）使用上游 [redox-os/redoxfs](https://github.com/redox-os/redoxfs)
提交 `c2d3d048a3dfb873c666f2e22fa0bf2c987b774f`，包声明 `0.9.1`，格式版本 `8`，
块大小 4096；格式与接口按该提交源码解释，不按同名旧发布包或滚动分支推断。
独立探针 [Cargo manifest](../../../archive/tools/redoxfs-probe/Cargo.toml)锁定提交，
其 Cargo.lock 锁定传递依赖，运行结果与失败归入[FS-R0 报告](../reports/2026-12-01-redoxfs-preflight.md)。
原版 no_std 编译缺少 alloc 导入；[最小补丁](../../../archive/tools/redoxfs-probe/no-std-alloc.patch)
仅用于前置验证，正式接入须携带同版本补丁或经复核的上游修复，不能把原版标为直接可编译。

RedoxFS 上游为 MIT，来源与许可文本在集成或分发时按[仓库许可规则](../../architecture/licensing.md)
登记。首片只引入独立实验依赖，不把第三方源码复制进 runtime 或默认启动镜像。
宿主创建镜像使用上游 `std` 功能；Prima 目标优先验证 `default-features=false` 的核心。
2026-12-05 正式集成基线改为 crates.io 最新非撤回稳定版 **0.9.1**，对应提交
`473b4baeb041ebe14504f30693393b1cae52558c`，仍为格式 8、4096 B 块；同版本号
不代表与首片 Git 快照源码相同。正式包校验、局部 no_std 补丁及实跑见
[稳定版后端报告](../reports/2026-12-05-redoxfs-stable-backend.md)。格式化当前由宿主工具承担，启动时不得把坏格式、版本不符或 I/O 失败当作空盘自动格式化。

## 3. 保留层与替换层

```text
Linux / Windows / 原生文件接口
              ↓
Store：认证会话、代理、根策略与资源预算
              ↓
打开对象、视图内路径解析与错误转换
              ↓
RedoxFS 稳定版后端（最终唯一实现）
              ↓
RAM 镜像 / 后续用户态块设备服务
```

保留 Gate、Capability、代理 cookie/Process 绑定、OFD owner、fd/HANDLE 前端、
批量/异步协议的授权与生命周期。实际改造点包括：

- `OpenFiles` 当前直接调用 PVFS 并写 `open_refs`，需分离打开对象状态与后端节点操作。
  同一 OFD 的游标、访问模式、append 与 fork owner 引用仍由 Prima 服务协调。
- 当前 `NodeId=u8`、固定 `View`、目录编码与元数据不能截断 RedoxFS 的对象标识。
  内部身份须绑定文件系统实例及对象生命周期；线协议和 C/ELF 前端逐项审计，必要时发布新版本。
- `Storage` 的全写或不变 RAM 契约不能直接映射为可能部分完成的磁盘写入。
  新块接口明确偏移单位、对齐、容量、部分完成、错误与持久化点。
- 路径边界继续逐分量校验，限制根、符号链接和 dirfd，不能把未授权全局路径直接交给后端。
  后端 inode 数值不是 Capability；跨实例或跨域不因数值相同建立授权。

只为实际 PVFS/RedoxFS 使用点提炼最小操作接口，不预建 Btrfs 专属抽象、通用插件系统
或多层转发。RedoxFS 适配与分配器位于用户态；内核保持零 unsafe 和文件系统中立。
上游已有 unsafe 与动态分配，不能由 Rust/no_std 推导内存安全证明或无分配运行。

## 4. 成功、失败与持久化

必须保持原有可观察语义：独立 open 游标、dup/fork 的 OFD 共享、CLOEXEC、
容量预检先于 create/truncate、副作用后的回写失败不自动重放、普通文件 unlink/rename
替换后旧对象保留到最后 close、空写/稀疏写和原权限子集。
RedoxFS 的 open/close 使用通知、孤立节点和事务路径逐项映照；差异先登记再修订契约。

事务缓存丢弃、写入错误、提交头失败和重新打开是不同故障窗口。提交 I/O 失败后实例
能否继续使用须有协议与证据；首片探针丢弃失败实例并重新打开，不承诺原地重试。
内存中的打开引用可能不属于磁盘事务，不能把任意服务状态变化都视作可回滚。

固定上游的 `Disk` 有 read/write/batched-write/size，没有显式 flush 接口。
事务先写缓存块、后写新一代头，适配必须冻结数据持久化→提交头持久化的顺序、设备
flush/FUA 或同步写完成语义，并定义 `fsync`。未验证前只声明内存镜像的重新打开，
不声明断电一致性。保留未决副作用、请求去重和服务重启 epoch 的既有要求。

RAM 接线需要有预算的堆、缓存与映像容量；OOM 行为、服务退出与内核额度单独验收。
不能沿用“整幅 PVFS 约一页”的假设，不因增大容量放宽旧越界/额度负例。
RedoxFS 不自动提供 Windows 共享打开/ACL/流，也不扩大 Linux 文件映射或持久化 profile。

## 5. 工作包与验收门

| 工作包 | 交付与依赖 | 退出观察 |
|---|---|---|
| FS-R0 上游与宿主前置 | 固定源码/依赖；镜像读写、重新打开、节点/文件容量、打开后删除、错误；裸机核心编译检查 | 记录 PASS/FAIL 和输入身份；未跑或编译失败不得外推 Prima 运行 |
| FS-R1 接口与权限映照 | R0；节点身份、最小后端接口、根解析、OFD、预算和 wire 审计 | 既有 host 语义/越域负例；不强制扩大兼容 profile |
| FS-R2 Prima RAM 接线 | R1；用户态堆、镜像装载与 RedoxFS Disk 适配 | 原生与 Linux 文件任务、共享/拒绝、fork/exec/退出回收、VFS/异步和完整 QEMU 回归 |
| FS-R3 磁盘与提交 | R2；受限块设备、写排序、flush、磁盘格式/启动契约与配额 | 跨重启文件、同步、短写/满盘/提交失败和崩溃窗口；非法设备访问拒绝 |
| FS-R4 默认切换 | R2/R3 的适用证据、协议/profile 与材料齐备 | 默认镜像切换、历史观察逐项对账、独立复核；不能以 host PASS 代替 7-F |

FS-R0 首片探针只使用 RAM 镜像和上游直接接口，不验证 Store 授权、Prima 分配器、
QEMU、真实块设备、物理掉电、完整 POSIX/Windows 或性能。完整替换仍需 R1–R4。
原来 P2/P3 的组织级复核、并发弱化与快照窗口限制继续沿报告链处理。

FS-R3 的设备前置由[用户态驱动补齐计划](../plans/2026-12-01-user-drivers-roadmap.md)
DRV-0–4 细化：平台与隔离、共同传输、候选 virtio-blk，再集成 RedoxFS。
块驱动可先用独立数据盘验收，磁盘集成须同时满足 FS-R2 与提交契约，不重编号 FS-R 工作包。

Btrfs 在实际需要子卷/快照/增量管理且原生可写实现可评估时另开工作包，重新冻结
版本和特性集合。迁移采用文件/元数据级导出导入并验证；不承诺 RedoxFS 到 Btrfs
原地转换，不把文件系统快照视作进程、Capability 或在途操作的恢复。

## 6. 验证、登记与重审

读取链：[VFS 基础报告](../../../archive/reports/2026-10-23-vfs-libos-foundation-report.md)→
[P2b 收口](../../../archive/reports/2026-11-18-p2b-closeout.md)→
[P3 收口](../../../archive/reports/2026-11-25-p3-closeout.md)，结合各自的发现/整改链解释。
实现切片运行 workspace 测试、lint 与相关 VFS/进程/代理/异步探针；boot/协议变更
运行完整 `cargo xtask test`。独立实验另跑其 fmt、Clippy 与固定依赖检查。

变更证据更新阶段跟踪和报告索引；新行为更新既有 profile/兼容两表，不建平行支持清单。
上游升级、磁盘格式变更、共享或权限模型改变、缓存/提交顺序改变、加密/压缩启用、
多核或真实块设备接入都触发复核。对无效镜像、未知版本、旧对象引用和撤销分别给反例，
不得用自动重建、静默回退 PVFS 或重发请求掩盖失败。

## 7. 多文件系统布局

2026-12-20 将 `prima-redoxfs` 迁至 `fs/redoxfs`（包名与二进制名不变），确定文件系统
后端按 `fs/<format>/` 归组，与 `libos/<personality>/` 对称；根目录保留平台核心 crate。
与文件系统无关的块/卷层服务（分区、RAID、卷管理、块加密等）未来放入
`storage/<service>/`，位于文件系统之下、块服务之上，当前没有此类服务，不预建目录或
抽象。冗余由通用卷层还是 Btrfs 原生多设备负责须先裁决，不叠加两层；格式探测与选择
在用户态 Store/卷服务，未知或损坏格式明确失败，不自动格式化或回退。该布局约定不新增
后端、依赖、profile 或格式转换承诺；边界与分层见[VFS 主题](../../architecture/topics/vfs.md#文件系统后端与-storage-分层)。
