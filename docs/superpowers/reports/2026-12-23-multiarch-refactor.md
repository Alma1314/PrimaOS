---
id: report-multiarch-refactor
kind: report
authority: scoped-implementation-and-validation
status: partial-validation
lifecycle: historical
updated: 2026-12-23
---

# 多架构工作区、公共内核与用户态拆包记录

## 结论与范围

在 `54745116432ecdff4c47a73afb9de080ca18ca0a` 上实施[设计提案](../specs/2026-12-23-multiarch-refactor.md)和[分批计划](../plans/2026-12-23-multiarch-refactor.md)。证据对应本工作树的未提交改动。两个平台都由独立清单和锁文件管理。宿主按目标选择构建路径，普通 x86_64 镜像不启用诊断回调。AArch64 仍按 [7-H 契约](../specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)验证单核机制。

## 实现与保留的差异

| 工作包 | 已迁移的职责 | 仍由原实现承担的职责 |
|---|---|---|
| P1 | [x86_64](../../../arch/x86_64/Cargo.toml) 和 [AArch64](../../../arch/aarch64/Cargo.toml) 均有 abi、entry、kernel、ostd、probe。x86_64 另有 init、runtime 和 ostd/fault。平台无关的 [映射访问](../../../mapped-access/src/lib.rs) 归根工作区 | x86_64 入口生成原名 `prima-kernel`。ARM 探针独立生成 EL0 ELF |
| P2 | [分派器](../../../xtask/src/dispatch.rs)选择目标，[ELF 检查](../../../xtask/src/elf.rs)验证机器类型及可执行文件段内入口，[CI](../../../scripts/ci.py)增加平台宿主和 ARM 验收 | 专用 feature 命令继续由 `cargo run -p xtask --features …` 启用 |
| P3 | [init 地址](../../../arch/x86_64/abi/src/init.rs)由装载端和发送端共用。R15 传参、用户态 syscall 和代码生成归 x86_64。映射访问从特权库拆出，保留原调用方关于有效映射、对齐和独占访问的责任 | 公共 ABI 保留 boot info 字段与原调用号。Rust 源码中的 `prima_abi::boot_abi::BOOT_INFO_VA` 改从 `prima_x86_64_abi::init` 引用，值不变 |
| P4 | [HAL](../../../hal/src/lib.rs)统一 4 KiB 页表索引、非零对齐页根和本地切换接口，提供时钟换算 | CR3、TTBR0、屏障、跨核确认、时钟源和中断控制器留在平台。页根检查不证明映射有效性或所有权 |
| P5 | [公共内核](../../../kernel/src/lib.rs)提取 Handle、Rights、命名空间路径、配额、Gate 状态及队列取消、候选任务选择与 TLB 代次判断。两平台直接复用权限掩码和调度选择 | x86_64 仍用代际句柄，ARM 保持有界单调编号。调度顺序、对象表、IPC 提交和取消事务、帧回收、COW、系统调用分派及初始授权保留平台实现 |
| P6 | 原 11 个二进制按下表分组，保持文件名、manifest 顺序、体积优化和镜像协议。构建根文件系统的脚本随服务包迁移 | [prima-user](../../../prima-user/Cargo.toml) 保持共享库和受特性控制的后端，Rust 探针保留独立 build-std 工作区 |
| P7 | 宿主、镜像、特性、可信面及形式化按下列范围分别记录 | 未为硬件实机、异构融合、完整 ARM 服务栈或阶段退出提供证据 |

| 新包 | 保持不变的产物 |
|---|---|
| [prima-apps](../../../user/apps/Cargo.toml) | prima-smoke |
| [prima-drivers](../../../user/drivers/Cargo.toml) | prima-driver |
| [prima-services](../../../user/services/Cargo.toml) | prima-beta、prima-servicemgr、prima-supervisor、prima-log、prima-ns、prima-store、prima-tty |
| [prima-probes](../../../user/probes/Cargo.toml) | prima-native-scenario、prima-smp-stress |

### 驱动与运行时

[块设备](../../../user/drivers/src/block.rs)和[网卡](../../../user/drivers/src/net.rs)的具体实现由 `prima-drivers` 导出。`prima-user` 仅在 `disk-store`、`iommu-probe` 或 `net-probe` 启用时引入该库。原来从 `prima_runtime::device::block` 引入的 `Device` 和 `UnmappedDmaOutcome` 改从 `prima_drivers::block` 引用。`NetDevice` 改从 `prima_drivers::net` 引用。协议常量、分区与帧长度校验留在运行时。

公共映射库不包含机器指令。[固定长度写故障指令](../../../arch/x86_64/ostd/fault/src/lib.rs)由 x86_64 内核和原生用户态共用。ARM 目标的 `prima-runtime` 普通与构建依赖只有 `prima-abi` 和 `prima-mapped-access`。这个检查覆盖库的编译和依赖闭包，未在 ARM 执行 x86_64 的设备测试。

### 探针装配边界

BSP 在启动 AP 和启用中断前通过 [Once 回调表](../../../arch/x86_64/kernel/src/diagnostics.rs)发布 [probe 实现](../../../arch/x86_64/probe/src/lib.rs)。NMI 由入口直接调用，IPI、TLB、每 CPU 入口和调度探针按 feature 注册。只读拓扑发现与 AP 启动复用 [topology](../../../arch/x86_64/kernel/src/topology.rs)。IPI 与 TLB 同时占用 IRQ15 的组合保持编译失败。

Gate 见证和故障注入需要在私有状态锁内保存与核对任务、等待对象、审计和异常现场。shootdown 见证需要控制页表替换、停核与延迟回收。为避免对其他 crate 导出可写任务表和内部锁，直接访问这些状态的代码保留在[内核诊断目录](../../../arch/x86_64/kernel/src/diagnostics/)，[shootdown 判决](../../../arch/x86_64/probe/src/shootdown_probe.rs)独立。后续若拆分这些夹具，需先提供按操作限定的快照或事务接口。

## 基线与输入

宿主 x86_64，rustc 1.99.0-nightly（1a833e165），QEMU x86_64 与 AArch64 均为 8.2.2。使用仓库锁定工具链、既有 musl/sbase 输入和 LLVM 18 工具路径。AArch64 使用本机解包的 `qemu-system-aarch64`，由 `PRIMA_QEMU_AARCH64` 指定。BusyBox 取自 `/usr/bin/busybox`，SHA-256 为 `dbac288c29ba568459550a2da9e7ae0ded6b1fc728ee9fad3044c44e62d6ac14`，与 [CI 输入锁](../../../scripts/ci-inputs.lock.json)一致。

## 命令与结果

| 本次命令 | 结果与范围 |
|---|---|
| `cargo xtask test --all-arch` | 最后一次驱动拆包与调度修复后重跑，退出 0。根与 x86_64 宿主测试、Linux 对照、BIOS 36 个程序各 2 轮（72 次）及 QEMU virt 单核 AArch64 各 61 项共 2 轮通过。沿用本地构建缓存，未做清洁提交的发布复建 |
| `python3 scripts/docs.py` 的 `self-test`、`build`、`check`、`check --base 5474511`、`pack boot` | 退出 0，检查目录、生命周期、相对链接与启动主题路径 |
| `python3 scripts/check_workspaces.py` | 退出 0。根、x86_64、AArch64、独立 Rust 探针分别有 16、8、5、1 个成员。12 个特性逐项裸机检查，TLB 3 项和调度 6 项特性测试通过，IPI 与 TLB 组合按预期拒绝 |
| `cargo check --locked -p prima-abi -p prima-runtime --target aarch64-unknown-none-softfloat` | 退出 0。拆分前公共设备模块引用 x86_64 传输类型导致失败，驱动迁移后通过 |
| `cargo test --workspace --locked`，另加 `--manifest-path arch/x86_64/Cargo.toml` | 两次退出 0。最终拆包后根工作区 884 项通过，x86_64 670 项通过，1 项默认忽略。用 `PRIMA_ELF_SAMPLE=/usr/bin/busybox cargo test --locked --manifest-path arch/x86_64/Cargo.toml -p prima-x86_64-kernel plan_accepts_operator_supplied_static_linux_elf -- --ignored` 单独运行该项，退出 0 |
| `cargo xtask lint --all-arch`，拆包后复跑 `cargo xtask lint` 和 `cargo xtask lint --all-arch` | 均退出 0。公共内核、HAL 及 x86_64 四个安全目录共扫描 73 个文件，S6-X3 边界通过 |
| `python3 scripts/check_handle_refinement.py --regenerate`、`--mutation-test` | 均退出 0。重新提取[生产句柄源码](../../../kernel/src/handle.rs)，生成物新鲜度、证明和公理审计通过，代际重置为 1 的变异被拒绝。其余内核模块未由此证明 |
| `python3 scripts/test_ci.py`、`python3 scripts/test_package_evidence.py`、`python3 scripts/test_package_cargo_materials.py` | 均退出 0，分别通过 15、7、7 项。打包脚本测试不代表已从提交创建发行材料 |
| `cargo check --locked -p xtask --features <feature>` | 分别检查 windows-pe-probe、disk-test、manager-recovery、iommu-probe、net-probe、pci-probe、blk-probe、linux-probe，均退出 0。Windows 使用 `PRIMA_WINPE_PROBE=1`，Linux 使用上述 ELF |
| `cargo xtask tcb --all-arch` | 退出 0。x86_64 机制层 unsafe 计数为 0，可信部分为 122，内核无 prima-user 依赖。扫描包含公共内核、HAL 和平台四个安全目录。特权框架及映射原语合计，用户态递送单列。AArch64 分开统计入口导出、用户探针、OSTD、内核与 ABI。与拆包前统计分母不同 |

### QEMU 专项

下表每行用 `cargo run --locked -p xtask --features <特性> -- <命令>` 单独构建。Windows 另设 `PRIMA_WINPE_PROBE=1`。每项最终退出 0。首次失败及重试见下节。

| 特性 | 命令 | 实际覆盖 |
|---|---|---|
| net-probe | test-virtio-net | 2 轮，宿主套接字与客户机收发 |
| iommu-probe | test-iommu | 2 轮，绑定与非法 DMA 拒绝 |
| disk-test | test-storage | 2 轮共 24 条通过记录，覆盖写入、重启恢复、无效盘和只读盘 |
| ipi-probe | test-ipi | 2 核与 4 核各 2 轮，定向发送与确认超时 |
| tlb-probe | test-tlb | 2 核与 4 核各 2 轮，失效、重复确认与超时 |
| entry-percpu-probe | test-entry | 2 核与 4 核各 2 轮，每核 int80 与异常入口 |
| sched-percpu-probe | test-sched | 修复后独立执行两次，每次 2 核与 4 核各 2 轮，两个活动核 |
| shootdown-probe | test-shootdown | 2 核与 4 核各 2 轮，跨核失效、迟到确认与延迟回收 |
| smp-runtime | test-smp-runtime | 2 核与 4 核各 2 轮，所有在线 CPU 均有恢复记录 |
| gate-probe | test-gate | 2 轮，双入口、重试、重复请求及输出失败 |
| windows-pe-probe | test-winpe | 2 轮，重定位、转发导出、两个子进程均返回 42、父进程存活 |

## 失败、限制与重审条件

- 调度专项首次与两次复测均在 4 核超时，诊断字段为 `launch=0; q2=1`。四个 CPU 在线，但探针让 CPU2 和 CPU3 停放，独立任务被投递到无人消费的队列。由[探针](../../../arch/x86_64/probe/src/lib.rs)发布参与掩码，[任务放置](../../../arch/x86_64/kernel/src/sched.rs)仅在调度探针特性下取在线与参与掩码的交集。保留原看门狗、在线拓扑与 TLB 记录。生产 SMP 另行验收。
- 显式启用调度探针宿主单测时，旧断言漏计失败上报后的阻塞接收，期望 2 次却生成 3 次。测试现按完整 `CD 80` 计数，另核对末尾接收与停驻序列。加入工作区检查后 6 项均通过。

- 中间构建暴露了 GS 探针特性未联动、TLB 判决可见性、调度钩子越过包边界、ARM 权限检查替换错误及 SMP 成功标记的条件编译错误。已用按 feature 转发、公共判决函数和受限回调修复。未通过公开内部可变表来解决可见性问题。
- 首次 Linux 探针编译缺少 `PRIMA_LINUX_ELF`，指定核过哈希的输入后通过。首次完整 BIOS 执行的 Linux W9 对照返回 `eintr=0`，同一批次的 guest W9 两轮均通过。保留原判据。随后联合执行通过 Linux 对照、36 个 BIOS 程序各两轮及 ARM 两轮各 61 项。
- UEFI 仅验证构建。主机单元测试、QEMU、形式化证明和 CI 配置各自独立。任何改变句柄编码、页根交接顺序、探针特性、服务身份或镜像预算的改动都需复核对应契约和测试。

## 阶段影响

本记录补充 [7-H 原始验证](2026-12-22-stage7-7h-aarch64-mechanisms.md)和[阶段跟踪](../../authority/implementation-stages.md)的工程路径。保留原有阶段、阻塞和退出条件。
