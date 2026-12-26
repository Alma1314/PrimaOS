---
id: report-stage7-7f-devices-iommu-persistence
kind: report
authority: scoped-implementation-and-validation
status: verified-with-limits
lifecycle: current
updated: 2026-12-26
---

# 阶段 7-F：IOMMU DMA 域、virtio-net 与系统盘启动/持久化

## 结论与范围

本报告按[7-F 设备与持久化契约](../specs/2026-12-22-stage7-7f-device-persistence.md)
记录四项分项验收的实现与证据：用户态 `virtio-net` 驱动（DRV-5）、q35 +
`intel-iommu` 第二级翻译域与非法 DMA 拒绝（DRV-1/DRV-0-b）、单块系统盘启动（含
RedoxFS 根分区）以及跨重启文件持久化（既有 FS-R3 矩阵 + 系统盘变体）。实现不改变
默认 `pc-i440fx` 无 IOMMU 启动镜像的 DMA 语义，也不勾选 7-F 的组织级独立签署。

基线为 `89238df` 的主工作树；本报告不把并行开发中的其它子轨改动计为本片证据。所有
串口原始日志与镜像留在 ignored 的 `target/prima-os/` 或 `/tmp/`，不提交日志/镜像附件。

## 实现摘要

- **IOMMU 域（内核零 unsafe）**：`kernel/src/acpi.rs` 解析 ACPI DMAR（表头/校验和、
  单个 legacy DRHD 基址、`include_pci_all` 与设备范围 BDF）；`kernel/src/iommu.rs`
  在自建内核根映射 IOMMU 寄存器页（PCD/不可执行，PML4 slot 506 复刻到任务根），实现
  根表/总线上下文表/39 位三级第二级页表、DID 域、方向相关叶权限（`ToDevice=R`、
  `FromDevice=W`、`Both=R|W`）、`GCMD.SRTP/TE` 启用、上下文与 IOTLB 全局失效、页表帧
  回收。新 `SYS_DEV_IOMMU_BIND=102` 仅允许 boot 服务映像执行体绑定 DMAR 范围内的
  BDF；`dev_dma_register/unregister` 同步建立/清除叶映射，任务销毁清理绑定与域页表。
- **virtio-net（用户态）**：`VirtQueue` 扩展为按队列索引选择并支持队列深度 256 与
  `queue_notify_off * notify_off_multiplier` 通知；新增
  `prima-runtime/src/device/net.rs`（特性协商含 `VIRTIO_F_VERSION_1`/MAC/STATUS 及可选
  `VIRTIO_F_ACCESS_PLATFORM`、12 字节头、RX/TX 双队列、固定 10 页 DMA 登记、队列满
  背压、有界轮询、设备/双队列复位）。`prima-user/src/net_probe.rs` 与
  `test-virtio-net` 通过 `-netdev socket` 受控对端逐字节交换两帧（EtherType 0x88b5、
  64 B），并验证 128 条两描述符链填满队列与复位后新帧。
- **系统盘启动**：`block::Device` 读取 LBA 0 的 4 KiB，识别 MBR 中类型 `0xDA` 的
  RedoxFS 根分区后把容量/扇区基址收敛到该分区（原始卷无 MBR 时保持旧语义）；
  `prima-runtime/src/device/block.rs` 增加 `open_bound` 与非法 DMA 负例辅助
  `read_into_unmapped`。`test-boot-disk` 将 bootloader BIOS 镜像作为 MBR/引导分区、
  1 MiB 对齐追加 16 MiB RedoxFS 根分区，以单一 `virtio-blk-pci` 盘启动并跨两次全新
  QEMU 进程核对写入/重命名/权限/字节。
- **持久化**：既有 `test-storage` 的 24 条原始数据盘矩阵继续覆盖正常写/重开、四个
  提交窗口、坏盘与只读盘；`test-boot-disk` 增加单系统盘启动变体。

## 验证与判决

| 命令/配置 | 结果与范围 |
|---|---|
| `cargo test -p prima-x86_64-kernel --offline` | PASS，648 passed / 0 failed / 1 ignored；含 DMAR 解析与 IOMMU 页表项编码 host 反例 |
| `cargo test -p prima-runtime --offline` | PASS，87 unit（含 net 帧/槽位与 MBR 分区解析）+ 9/9/5 等集成测试；见日志 |
| `cargo run -p xtask --features net-probe --offline -- test-virtio-net` | PASS，2 轮逐字节一致：`NET\|probe=1`、`NET\|id=1af4:1041`、`NET\|queue=256`、`NET\|mac=525400123456`、`NET\|tx=2;len=64`、`NET\|rx=2;len=64`、`NET\|bp=1;n=128`、`NET\|reset=1`、`NET\|link=1`、`NET\|done=1` |
| `cargo run -p xtask --features iommu-probe --offline -- test-iommu` | PASS，2 轮逐字节一致：`IOMMU\|probe=1`、`IOMMU\|id=1af4:1042`、`IOMMU\|bind=1;did=1`、`IOMMU\|read=1;st=0`、`IOMMU\|deny=1;same=1`、`IOMMU\|done=1`；正例读回 `785634125a5aa5a5`，解除登记页哨兵逐字节不变 |
| `cargo run -p xtask --features disk-test --offline -- test-boot-disk` | PASS，2 轮系统盘 × 2 次启动：`FSR3\|write=1;bytes=8193;sync=1` 与 `FSR3\|reopen=1;bytes=8193;rename=1;mode=1` |
| `cargo run -p xtask --features disk-test --offline -- test-storage` | PASS，2 轮 × 12 项（mode 0 写/重开、mode 1–4 提交窗口、坏盘与只读盘）共 24 次 QEMU |
| `cargo test -p xtask --offline` / `cargo xtask lint` | PASS，xtask 256 passed / 0 failed；lint 的 fmt、clippy、deny(unsafe_code) 与边界检查全部通过 |
| `python3 scripts/docs.py self-test/build/check/check --base 89238df` | PASS，self-test 通过；构建 677 文档 / 6306 节；catalog、ID、主题、本地链接与 Markdown 锚点检查通过（含基线 diff） |

### 机器见证与判决细节

- `test-virtio-net`：两轮 QEMU 的 `NET|` 稳定行逐字节一致；宿主对端线程先
  `TcpListener::bind(127.0.0.1:0)`，QEMU 以 `-netdev socket,connect=` 连接；对端核对两帧
  的完整字节（目的/源 MAC、EtherType、12 字节负载、序号与 64 字节长度）后回送两帧。
  队列满实测 `n=128`（256 描述符 / 每链 2 个），下一次提交返回 `Again`，复位后两帧
  继续成功。完成采用有界轮询并周期性让出 CPU；未声称 MSI-X/中断完成。
- `test-iommu`：q35 + `-device intel-iommu`，数据盘 `virtio-blk-pci` 加
  `iommu_platform=on`，内核/块驱动接受 `VIRTIO_F_ACCESS_PLATFORM`。正常读回扇区 0
  的已知模式前 8 字节 `785634125a5aa5a5`；随后把已登记后解除登记的页作为读数据
  目的地址，哨兵页字节保持不变（`same=1`）。QEMU 的 `virtio-blk` 在该 DMA 被 IOMMU
  阻止时仍可能以状态 0 完成请求，因此负例判决以“正例实际写入已知模式 + 负例哨兵页
  逐字节不变”为依据，不把设备状态字节单独当成隔离证明。
- `test-boot-disk`：每轮以 `disk_test_image(0)` 灌入系统盘第 3 分区（类型 `0xDA`），
  移除 IDE 启动盘后由 SeaBIOS 从 virtio-blk 系统盘启动；首启动见证
  `FSR3|write=1;bytes=8193;sync=1`，第二次全新 QEMU 启动见证
  `FSR3|reopen=1;bytes=8193;rename=1;mode=1`。

## 发现、失败与整改

1. **virtio-net 队列环 VA 偏移错误**：初次实现把 TX/RX 的 desc/avail/used VA 按页
   序号整体错后 2 页，导致通知后设备读到错误的 avail ring、发送始终无完成。修正为
   rx 页 0/1/2、tx 页 3/4/5 并保留 `n=128` 满队列见证；两轮通过。
2. **宿主对端读取超时过短**：对端最初 10 s 超时，在共享主机冷启动较慢时先于 guest
   probe 退出，表现为首帧缺失。将连接/读取等待调整为 20 s/25 s（仍在 30 s QEMU 总门限
   内），未放宽 guest 内轮询预算或验收断言。
3. **IOMMU 负例被 QEMU 设备语义掩盖**：首次 q35 配置未给 virtio-blk 设
   `iommu_platform=on`，QEMU virtio 总线仍把 `vdev->dma_as` 指向普通内存，非法 DMA
   写入成功；且内核/驱动协商未接受 `VIRTIO_F_ACCESS_PLATFORM` 时 FEATURES_OK 会被
   拒绝。补齐设备属性和特性协商后，先看到“请求完成但哨兵页不变”，据此修正判决：
   不再假设设备会报告 IOERR，使用正例已知字节与负例哨兵逐字节对照；`bind` 与 DMA
   页表编码由 host 单测及 q35 QEMU 双轮共同覆盖。
4. **DMAR 测试表与边界**：测试夹具初始把 ACPI 校验和写到偏移 0 而非表头偏移 9，
   并把空 body 解释为 4 字节结构；修正夹具并增加缺 DRHD/错误签名/错误长度反例后
   两个测试通过。DMAR 解析按表声明长度（上限 64 KiB）限制读取，拒绝越界结构与
   非对齐寄存器基址。
5. **启动盘注入**：Open QEMU `virtio-blk-pci,disable-legacy=on` 可被 SeaBIOS 直接
   引导（已实跑 33 退出码）；追加第 3 个 MBR 分区不改写既有引导/FAT 分区项，引导
   仍到 `boot_complete`。

## 未覆盖与限制

- 不实现 MSI/MSI-X、中断完成、IRQ 重映射、多队列、SR-IOV 或非 Virtio 实机；网络
  只验证链路层帧与驱动背压/复位，不包含用户态 IPv4/TCP/UDP 协议栈、DHCP/DNS、链路
  断开重连和驱动崩溃恢复。
- IOMMU 仅支持单个 legacy DRHD、bus<16、每任务一个 39 位域（最多 8 域/16 绑定）；
  仅 boot 服务映像任务可绑定，不向普通应用开放；未验证多 CPU 并发撤销与在途 DMA
  竞争、MSI remap 或物理 IOMMU 硬件。QEMU 设备对 DMA 故障的完成状态不保证非 0。
- 系统盘的内核与用户态 ELF 仍由同一盘的 bootloader 引导分区（FAT）装载，未实现从
  RedoxFS 目录树直接装载内核；分区表由宿主镜像夹具写入，不包含 guest 安装/分区服务。
- 持久化仍是 `cache=none` 下 QEMU 进程间重启与 host 崩溃窗口模型，不等同物理断电、
  电源保护或任意扇区撕裂；默认 RAM 配置和完整 personality/profile 回归另行解释。
- **7-F 的组织级独立复核未完成；阶段退出勾选仍为 `[ ]`，本报告不签署整个阶段 7。**

## 2026-12-26 设备关闭与迟到完成

本节承接[7-D 双域验证](2026-12-20-7d-revocation-completion.md)和上文首版证据。
旧驱动忽略 DMA 注销错误，部分初始化失败也会尝试解除未取得的地址。共享页记录现
分别跟踪段能力、登记和成功映射的地址。块设备与网卡先确认状态归零，再按页注销、
解除 CPU 映射、销毁段、释放能力，最后解除 MMIO 并销毁窗口。显式关闭消耗设备，
失败不重复析构或继续销毁。未确认资源留给任务退出和 7-D 隔离路径，不保证在线回收。
块设备异常探测在完成未确认时也必须先停止设备，避免临时页提前复用。

网卡等待先匹配队列页能力、发送序号和描述符头。复位、重新编程或重新提交 RX
任一步失败均保持停止状态。受控对端先逐字节回送序号 0 的帧，guest 在 TX 尚未消费
时以零预算触发超时，验证拒绝再次等待与提交。复位后序号 1 复用相同描述符头，
旧票据被拒绝，新票据正常完成，继续交换序号 2。最后 `close` 必须成功。
这是软件迟到完成与 QEMU 复位协议证据。Virtio used 元素不含软件票据，不能据此声称
可辨别违反复位确认的硬件写入、真实总线在途 DMA 或跨 CPU 同时撤销。

开发期间网卡本地 socket 绑定被沙箱拒绝，改在允许本地对端的环境复测。一次中间版
第二轮在输出 `NET|done=1` 后仍达 30 秒超时，该次不算通过。存储测试覆盖 QEMU
重启和注入提交窗口，实机断电、驱动进程崩溃后透明续传和组织级独立复核仍未覆盖。

本轮工具路径优先使用 `/usr/lib/llvm-18/bin`。新增的 CI 调用归入 `domains` 和
`linux` 组；实际执行的是本机检查，未取远程 Actions 或组织评审结果。

| 本轮命令 | 结果 |
|---|---|
| `cargo test -p prima-drivers` | 退出 0，3 项覆盖部分初始化、失败停止与关闭后不重复析构 |
| `cargo run -q -p xtask --features iommu-probe -- test-iommu` | 退出 0，双轮确认 `IOMMU\|reclaimed=1` 与另一域进展 |
| `cargo run -q -p xtask --features disk-test -- test-boot-disk` | 退出 0，两轮写入与重启读回各 8193 字节，含名称与权限 |
| `cargo run -q -p xtask --features disk-test -- test-storage` | 退出 0，24 次启动，四个提交窗口一致，坏盘及只读盘不变 |
| `cargo test --workspace`、`cargo test --workspace --manifest-path arch/x86_64/Cargo.toml` | 均退出 0，分别 892、676 项通过，后者另有 1 项忽略 |
| `cargo xtask lint`、`python3 scripts/check_workspaces.py`、`python3 scripts/test_ci.py` | 均退出 0，CI 编排测试 21 项 |
| `cargo run -q -p xtask --features net-probe -- test-virtio-net` | 退出 0，最终版两轮受控对端逐字节比对，`NET\|stale=1;reclaimed=1` 与复位后两帧收发通过 |
