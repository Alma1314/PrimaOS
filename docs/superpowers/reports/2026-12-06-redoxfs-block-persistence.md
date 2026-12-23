---
id: report-redoxfs-block-persistence
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-07
---

# FS-R3 / DRV-4：真实盘块服务、提交屏障与跨启动恢复

## 结论与范围

按作者“先写文档并完成真实盘闭环”的指令，先记录
[Redox 复用评估](../specs/2026-12-06-redox-engineering-adoption.md)，再按
[持久化契约](../specs/2026-12-06-redoxfs-block-persistence.md)及
[执行计划](../plans/2026-12-05-redoxfs-full-replacement.md#真实盘闭环执行顺序)（[旧计划已合并](../../lifecycle.json)）接通：

```text
Store 的共同路径/OFD 与 RedoxFS
  → RemoteDisk：TaskSend + 两页共享缓冲
  → 独立 BETA Task 的认证块服务
  → 受限 PCI/MMIO + 独立登记 DMA + VirtQueue
  → virtio-blk 数据盘
```

本片新增显式真实盘配置 `disk-store`；默认无设备配置继续用 RAM 卷。真实盘配置
没有种子回退或自动 mkfs。`disk-test` 仅增加机器见证和四个提交窗口终止钩子。
新增定向交接后的真实盘完整矩阵与普通启动均通过，默认回归及文档检查另列，不合并不同调用冒充通过。

## 基线、输入与实现

- 基线 `fbd5f67b4fbda78eeae114a19ad1dfc24eb0e602`，RedoxFS 仍为发布包 0.9.1、磁盘 v8、
  Prima v1；本地补丁身份见 `vendor/redoxfs/prima-provenance.toml`，不升级磁盘格式。
- QEMU 8.2.2（Debian 1:8.2.2+ds-0ubuntu1.18），原 BIOS 启动盘保持 IDE；独立 16 MiB
  raw 数据盘，slot 04.0、1af4:1042、modern-only、队列 128、512 B 扇区、cache=none，
  TCG 与原 30 s 门限。无 IOMMU，不宣称 DMA 隔离。
- `prima-runtime::device::block` 管理 VERSION_1/FLUSH 协商、RO 拒绝、容量校验、五个
  独立 DMA 页、三描述符链和有界完成。4 KiB FS 块转换为八个扇区；使用弹跳缓冲，
  不把共享协议页登记为 DMA。设备超时或非法完成后锁止，确认复位静默前不释放缓冲。
- 管理器从自己持有的 BETA/Store 管理能力派生双方 TaskSend，给 Store 与 BETA 分派共享段映射
  能力；Store 没有块设备能力。连接绑定管理器 cookie，请求绑定 Store cookie 和单调序号。
  控制页与数据页分开，先结果后 release 发布完成；Store acquire 后读取，等待时定向交接 CPU，
  不消费其普通服务消息。当前只接单个 Store 客户、一个在途请求，不宣称多域公平或吞吐。
- `Disk::sync` 默认拒绝未实现的屏障；RAM 显式空屏障，DiskFile/DiskSparse 使用
  sync_data，DiskCache 转发底层，RemoteDisk 使用真实 T_FLUSH。通用 DiskIo 不把
  Write::flush 伪装成持久化。
- RedoxFS 事务按数据/树/分配器写→数据屏障→提交头写→头屏障→发布/应答。
  `RedoxBackend::sync` 提供显式同步入口，成功变更本身也已同步提交。I/O/短传输/屏障
  失败锁止实例，OFD 不推进；已落盘但回执丢失仍可能在重开后看到新状态，不自动重试。
  新契约明确修订 DG-4 旧操作表对介质错误的无副作用承诺；参数/权限预检拒绝不变。

## 验证与判决

原始输出仅留 `/tmp/prima-fsr3-*.log` 和 `target/prima-os/storage/`，不提交镜像或日志。
构建前从本机恢复锁定且干净的 musl/sbase 源快照；llvm-ar 来自 `/usr/lib/llvm-18/bin`。
命令使用 `CARGO_NET_OFFLINE=true`、`CARGO_BUILD_JOBS=2`；QEMU 与重型编译串行。

| 命令 | 结果与实际范围 |
|---|---|
| `cargo test --workspace --offline` | PASS，1487 passed / 0 failed / 1 ignored；含三项持久化模型与定向/旧 yield ABI 传输检查 |
| `cargo test -p prima-user --features disk-store --offline` | PASS，46 passed；含旧管理器代次拒绝 |
| `cargo xtask lint` | PASS；fmt、Clippy、裸机 kernel、57 文件零 unsafe、S6-X3 |
| `cargo clippy -p xtask --features disk-test --all-targets --offline -- -D warnings` | PASS |
| `cargo run -p xtask --features disk-test -- test-storage` | PASS，两轮共 24 次全新 QEMU：正常写/重开、四个窗口各停机/重开、坏盘与真实只读盘拒绝且字节不变；exit 0，30 s 门限不变 |
| `cargo xtask test` | PASS，最后一次完整调用 36 程序 / 72 轮，exit 0；Linux N1 回环参考与 stage1 均通过；在允许本机回环套接字的环境执行 |
| `cargo xtask test-async` | PASS，P3ASYNC 13 cases × 2 runs，exit 0 |
| `cargo check -p prima-x86_64-kernel --features sched-percpu-probe --target x86_64-unknown-none --offline` | PASS；定向交接的同 owner/终止状态分支编译，不是 SMP 存储运行证据 |
| `run-storage` 普通配置启动 | PASS，新建 16 MiB rootfs，未启用 disk-test；独立 `timeout -k 2s 30s target/debug/xtask run-storage ...` exit 0，boot_complete；不是专用提前退出见证 |
| 文档 self-test/build/check/check --base 与 diff --check | PASS；602 文档，base=fbd5f67；无日志/镜像附件入库 |

host 的易失缓存模型在丢弃未刷写数据后重新打开真正 RedoxFS：验证数据屏障在提交头之前、
每次写/屏障故障均锁止与不推进 OFD、头已持久化但回执丢失返回错误后仍恢复完整新值、
邻文件不受影响、旧 epoch 拒绝、未实现屏障的适配不能返回成功。

QEMU 每轮在同一数据盘上运行两个全新进程：首个写入 8193 B 并 rename/sync，第二个逐字节
核对长度、权限及 rename；四个窗口分别在数据屏障前/后、头屏障前/后终止 guest，然后
重新挂载。前两窗口必须为完整旧值，第三允许旧或完整新值，第四必须为完整新值。
坏盘与只读盘必须明确拒绝，host 逐字节确认原镜像未变。

## 发现、失败与整改

1. 首次构建缺少 ignored 的 musl/sbase 快照、PATH 缺 llvm-ar；从本机现有锁定输入恢复并
   校验，不下载替代版本、不修改锁文件。
2. 初次机器接线挂载失败：注册上报凭据只有 TaskSend，不能再派生；共享段只留 RW 又
   不满足现有 memseg_map 的 Derive 守卫。改由管理器保留的 BETA 管理能力派生，Store
   段副本明确包含 Derive/RW；内核授权守卫不放松。早期 mount_error 不算持久化 PASS。
3. 首次矩阵已通过正常写/重开及前三个窗口，第四窗口的重开在 30 s 超时，串口停于
   cow_ready（尚未进入存储接线），当时并行 workspace 编译；没有据此断定全是主机原因。
   中断重型并行构建，随后限制两任务并串行重跑，保留原门限与失败记录。
4. 补充反例发现 RedoxFS 的 mount cleanup 本身可能提交分配器/释放状态：缺少屏障的适配及只读盘会在挂载期拒绝。原测试错误地假设它们可以先挂载再在文件写入时失败，现改为检查挂载拒绝、RO 特征实测与镜像字节不变，不放宽设备写拒绝。
5. 专用矩阵通过后普通 run-storage 两次在 30 s 内不能完成；QEMU IRQ 轨迹显示 CPU 停在非协作的 tiny ELF 忙循环，而非存储缺页。通用 yield 提前调度了该任务。增加 TaskSend 授权的 SYS_YIELD 显式定向模式，双方交还 CPU；旧 raw 寄存器余值仍走 legacy。修复后普通真实盘输出 boot_complete，容量实测 caps_peak=160/192、segment_slots=48/64、audit_used=6917/16384（首次通过；最终独立新盘为 6887/16384），未放宽配额；新增机制后的完整检查已按上表重跑。
6. 沙箱中的完整回归启动时 Linux N1 参考程序因创建本机 UDP 套接字被拒（EPERM）失败；Python 最小 AF_INET/SOCK_DGRAM 创建同样被拒。停止该次未完成回归，不删除镜像锁；经批准在允许本机回环套接字的环境重新执行完整命令，不跳过 N1 或放松断言。首次重启因旧子进程仍持锁被拒，随后仅终止本工作区旧 xtask test 的进程组释放锁。
7. 普通 run-storage 新入口纳入已有镜像锁，扩展既有路由锁反例；避免普通启动与测试/构建竞争同一 BIOS 镜像。
8. 文档检查拒绝新提案的 proposed 状态（未登记）；改用现有 proposal，不扩展状态枚举。
9. 首次 lint 捕获 QEMU 新函数位于测试模块之后；移动到模块前，未增加 lint 豁免。

## 使用方式与剩余边界

显式创建全新数据镜像（已存在路径会拒绝），再启动真实盘配置：

```sh
cargo run -p prima-redoxfs --features host --bin prima-redoxfs-image -- create-rootfs target/data.img 16777216
cargo run -p xtask --features disk-store -- run-storage target/data.img
cargo run -p xtask --features disk-test -- test-storage
```

数据镜像必须为独立普通文件，不能与 BIOS 启动镜像相同；不操作宿主块设备。
`run-storage` 不包含测试终止钩子，不会创建或格式化给定镜像。

机器终止由 isa-debug-exit 立即停止 guest，无文件系统卸载；cache=none 下的跨 QEMU
进程证据不等于实机断电或宿主设备电源故障。易失缓存丢失、写/屏障失败另由 host 模型
验证。未覆盖任意扇区撕裂、恶意镜像审计、在途 DMA 竞争、真实驱动崩溃重绑、IOMMU、
从数据盘装载内核、受管 Store/WAL 跨整机透明重启、应用域块 I/O 回溯计费与性能。
没有扩大 Linux/Windows fsync profile，也未重跑此前已知失败的 Linux proxy 场景。
本片不关闭整个 DG-4/DG-7 或 7-F；当前阶段只由[阶段跟踪](../../authority/implementation-stages.md)维护。

## 后继关系

本报告补强[默认替换报告](2026-12-06-redoxfs-default-replacement.md)的真实块设备与跨启动
缺口，保留其 RAM、Linux 和代理失败范围；不将本片专用矩阵计入默认 72 轮。
