---
id: plan-multiarch-refactor
kind: plan
authority: execution-plan
status: proposal
lifecycle: current
updated: 2026-12-23
---

# PrimaOS 多架构重构实施与验收计划

> 本文保留提案时的基线和目标。实际落地范围、验证和保留差异见[实施记录](../reports/2026-12-23-multiarch-refactor.md)。

本计划落实[多架构工程与公共内核设计](../specs/2026-12-23-multiarch-refactor.md)。起点为 `54745116432ecdff4c47a73afb9de080ca18ca0a`。P1–P7 是工作包，均为拟议任务。项目阶段、未决阻塞与正式证据以[阶段跟踪表](../../authority/implementation-stages.md)为准。

## 1. 交付顺序

| 工作包 | 前置条件 | 可单独交付的结果 | 风险 |
|---|---|---|---|
| P1 工作区与包边界 | 基线可复建 | 两平台各自管理五个基础包，保留原启动入口 | 中高 |
| P2 构建和 CI | 最小测试聚合先于 P1 成员迁出，完整切换依赖 P1 | 单平台构建与全平台验证，兼容旧命令 | 中 |
| P3 ABI 与用户态递送 | P1、P2 | 公共 API 消除对 x86_64 特权框架的直接依赖 | 高 |
| P4 HAL | P2，现场约定沿用 P3 | 可用宿主替身验证的最小硬件接口 | 高 |
| P5 公共内核 | P3、P4 对应接口就绪 | 分批复用对象、IPC、调度和内存策略 | 高 |
| P6 用户态拆分 | P2、P3，相关服务协议已核对 | 服务、驱动和应用独立构建，镜像语义保持一致 | 中高 |
| P7 联合验证 | 所有纳入本次交付的工作包 | 同一候选提交上的分平台证据与差异清单 | 高 |

第一批可只交付 P1 和 P2，并按 P7 执行相应验证。P6 可按服务推进，避免同时改动同一路径的内核语义。一次提交只承担一次可复核的边界迁移，配套调整构建、测试、锁文件和导航。格式整理与行为修改分开提交。

## 2. 开工基线

在清洁工作区记录候选提交、工具链、目标、QEMU、外部输入摘要及可用特性。按[开发手册](../../architecture/development.md)准备 musl、sbase、Linux 对照输入和架构工具。记录缺失依赖及受影响用例，禁止把跳过计入通过。

```sh
git rev-parse HEAD
rustc -Vv
cargo metadata --locked --no-deps --format-version 1
cargo metadata --locked --no-deps --format-version 1 --manifest-path arch/aarch64/Cargo.toml
cargo test --workspace --locked
cargo xtask lint
cargo xtask tcb
cargo xtask test
cargo xtask test-aarch64
```

对照三张清单。第一张列出包、目标、feature、锁文件和工作区归属。第二张列出每种镜像的输入 ELF、机器类型、段布局、页数、启动能力和预期事件。第三张列出宿主测试、QEMU 场景、Lean 提取路径、TCB 扫描范围以及 CI 实际调用。迁移后逐项核对，改名须有映射，删除场景须单独裁决。

重点复查以下既有问题。

- 基线中独立的 [Rust 探针锁文件](../../../prima-user/rust-probe/Cargo.lock)也解析平台 ABI。前次增加 ABI 依赖后，R1–R3 曾因锁文件未同步而中断。后续检查须从所有相关清单执行锁定解析。
- [7-H 报告](../reports/2026-12-22-stage7-7h-aarch64-mechanisms.md)记录了首次 TTBR0 切换遗漏、周期定时器扰动、半主机退出码差异和入口导出约束。改动装配时保留对应回归场景。
- 根清单与 [7-H 契约](../specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)对显式排除的描述存在差异。用 Cargo 实际成员列表验证修改前后的工作区归属。

## 3. P1 工作区与包边界

### P1.1 先建立覆盖清单

在 [CI 脚本](../../../scripts/ci.py)与 [xtask](../../../xtask/src/main.rs)登记根、x86_64、AArch64 的预期成员、可在宿主运行的测试和仅裸机可编译的目标。迁出前为现有命令增加成员比对。用缺少 kernel 的清单做反例，确保检查失败。保留用户态探针等独立工作区的单独构建。

### P1.2 分离启动入口

- 为 arch/x86_64/entry 添加包清单，接管 [main.rs](../../../arch/x86_64/entry/src/main.rs) 和同目录启动模块，保持二进制名、bootloader 配置、panic 路径、串口协议及退出码。
- 从 [kernel 清单](../../../arch/x86_64/kernel/Cargo.toml)移除包外二进制目标。先列出 entry 使用的 cfg，再逐项转发到 kernel 或 ostd。覆盖默认、SMP、GS、Gate、审计与故障注入配置。
- 同步替换 [xtask 产物依赖](../../../xtask/Cargo.toml)及读取产物环境变量的路径。入口迁移与消费者更新在同一变更中完成。

验收要求旧命令能构建 BIOS、UEFI 镜像，BIOS 按原协议运行。分别核对入口地址落在可执行段内、启动参数可读、panic 证据仍能定位。UEFI 构建与 UEFI 实际启动分别记录。

### P1.3 分离探针

从 [SMP 探针](../../../arch/x86_64/kernel/src/topology.rs)和 [Gate 探针](../../../arch/x86_64/kernel/src/diagnostics/gate_probe.rs)入手，列出生产调用方、访问的私有状态和注入点。先把生产使用的拓扑与启动逻辑移回平台内核。再把输入、观察、断言和基准迁到 probe 包，由 entry 按 feature 装配。内核库不依赖探针实现。

逐项编译 gate-probe、gate-audit-probe、gs3-probe、ipi-probe、tlb-probe、shootdown-probe、entry-percpu-probe、sched-percpu-probe 和 smp-runtime。对照现有特性约束建立组合表。IPI 与 TLB 探针同时借用 IRQ15 的配置应明确拒绝。普通镜像不得残留诊断入口、专用故障触发器或测试负载。比较诊断构建前后的普通镜像，检查 feature 泄漏。

### P1.4 独立工作区

为 arch/x86_64 添加 Cargo.toml 与 Cargo.lock，登记 abi、entry、kernel、ostd、probe。根工作区移除直接成员并显式排除两个平台目录。逐项迁移 panic、优化、调试信息、LTO 与目标配置，保留受镜像容量约束的设置。锁定解析后检查公共依赖和编译特性。

以下命令在新平台清单落地后执行。另用完整 metadata 检查实际依赖边，不能只靠成员列表判定隔离。

```sh
cargo metadata --locked --format-version 1 --manifest-path arch/x86_64/Cargo.toml
cargo metadata --locked --format-version 1 --manifest-path arch/aarch64/Cargo.toml
cargo metadata --locked --format-version 1 --manifest-path prima-user/rust-probe/Cargo.toml
cargo tree --locked --manifest-path arch/x86_64/Cargo.toml -e features
cargo tree --locked --manifest-path arch/aarch64/Cargo.toml -e features
```

**停止与回退。** 出现跨包源码引用、成员遗漏、依赖环、目标产物失配或普通镜像混入探针时，退回最近完整可构建的清单、锁文件、feature 转发及消费者组合。保留已通过的覆盖清单。

## 4. P2 构建、命令和持续集成

将 [AArch64 构建器](../../../xtask/src/aarch64.rs)、[镜像生成](../../../xtask/src/image.rs)、QEMU 启动与协议判决分层。宿主先选择平台，再解析该平台的镜像依赖。x86_64 按现有清单组装内核、init 与服务。AArch64 按探针 ELF、入口镜像的顺序构建。去掉无条件拉取 x86_64 二进制的宿主依赖。

以下为拟新增接口，实施前仍用第 2 节命令。

| 拟新增命令 | 兼容入口或判决 |
|---|---|
| `cargo xtask build --arch x86_64` | 与现有 build 的默认配置一致 |
| `cargo xtask run --arch x86_64` | 与现有 run 一致 |
| `cargo xtask build --arch aarch64` | 生成 7-H 所需的探针与镜像，拒绝错误机器类型 |
| `cargo xtask run --arch aarch64` | 按冻结的 virt 平台配置启动，保留串口输出 |
| `cargo xtask test --arch x86_64` | 现有 test 的完整 BIOS 场景与 Linux 对照 |
| `cargo xtask test --arch aarch64` | 现有 test-aarch64 的完整观察与独立回放 |
| `cargo xtask test --all-arch` | 聚合宿主与各平台适用场景，任一必需任务缺失或失败均返回失败 |
| `cargo xtask lint --all-arch`、`cargo xtask tcb --all-arch` | 分工作区检查并分别列出扫描范围、例外与统计 |

CI 分成公共宿主、x86_64、AArch64、形式化与文档任务。每个任务记录工作区、目标、profile、feature、输入及输出身份。先完成必需目标的干净构建，再验证缓存复用。保留现有专用 test-* 命令和制品互斥规则。

**负例与回退。** 输入未知平台、冲突参数、缺少目标、过期 ELF、错误架构镜像和被占用的制品目录。应返回可定位错误且不启动错误镜像。移除旧分派前比较两条路径的目标和观察；不一致时保留原命令实现，暂停默认入口切换。

## 5. P3 共享 ABI、Runtime 与 init

1. 从 [prima-abi](../../../prima-abi/src/lib.rs)、[启动代码生成器](../../../arch/x86_64/init/src/code.rs)、[递送层](../../../prima-runtime/src/transport.rs)列出公共字段与机器约定。保存现有调用号、错误码、boot info 字节样本和异常帧偏移测试。
2. 把寄存器编排、机器码生成和现场转换逐个平台迁出。公共 API 依赖递送接口，最终程序选择具体实现。检查 Rust、C、musl、Windows 探针的直接和传递依赖。仅对已有平台能力提供实现。
3. 对照旧版样本验证参数顺序、返回值、错误位模式、栈对齐、启动信息指针和未知版本拒绝。覆盖空输入、越界长度、地址溢出、无效权限与未支持的调用。
4. 运行 `cargo xtask test-rust`、现有 ABI 路由与隔离测试和受影响的 personality 专项。Linux 输入依照[开发手册](../../architecture/development.md)锁定。涉及 Windows 探针时运行 `PRIMA_WINPE_PROBE=1 cargo run -p xtask --features windows-pe-probe -- test-winpe`。

**回退单位。** 调用端、解码端、代码生成器与相关锁文件一起回退。若需要改变 ABI 或增加 unsafe 例外，先形成独立决策并补齐双方兼容测试。

## 6. P4 硬件接口与安全边界

先选择一个有两个真实调用方的接口做试点，例如用户现场校验或地址空间切换。为接口写明输入单位、持有的授权、调用时中断状态、锁顺序、失败后的资源归属与完成确认。公共 hal 使用安全类型，平台 OSTD 封装特权指令。逐个加入时钟、中断、页表、TLB 及 SMP 支持。

| 验证层 | 操作 | 预期观察 |
|---|---|---|
| 宿主替身 | 注入页表安装失败、计时溢出或迟到确认 | 未提交的预留释放，已发布资源不会过早回收 |
| x86_64 | 运行受影响的异常入口、调度、IPI 与 TLB 专项 | 保存和恢复寄存器一致，跨核确认完整 |
| AArch64 | 验证第一次进入 EL0、任务切换与定时器启停 | 首任务使用自身页表，原 61 条观察保持契约顺序 |
| 可信边界 | 人为从扫描清单移除一个源码目录 | 检查失败，不能因路径迁移得到更好的虚假指标 |

**回退单位。** 每个硬件接口连同调用点和测试替身单独交付。若必须引入全局可变访问、模拟未支持的特权能力或改变故障恢复顺序，恢复原平台调用并重审接口。

## 7. P5 公共内核逐项迁移

每批先固定输入和预期观察，再在同一场景分别运行旧实现、候选实现、独立参考模型。超出模型覆盖的行为使用平台证据单列。禁止同时修改参考判决来消除实现差异。

| 批次 | 迁移对象 | 必须保持的观察 |
|---|---|---|
| 5A | Handle、权限与代际 | 编解码一致，失效与代际耗尽后旧句柄不可恢复 |
| 5B | 配额、对象组与命名空间 | 拒绝越权、资源守恒、撤销与回收顺序一致 |
| 5C | Gate、IPC、完成与取消 | 无重复交付，错误返回不改写无关状态，等待者只唤醒一次 |
| 5D | 调度与抢占策略 | 同一任务单一运行者，退出、超时和抢占交错保持队列一致 |
| 5E | 帧归属、虚拟空间与 COW | 写隔离与失败原子性，远端失效确认前禁止复用 |
| 5F | syscall 语义与初始授权 | 相同权限检查和错误优先级，服务身份与初始能力保持一致 |

5A 同步更新 [Lean 入口](../../../lean/refinement/source.rs)、[检查脚本](../../../scripts/check_handle_refinement.py)、[映照说明](../../../lean/README.md)和来源清单。使用固定工具重新生成并复核差异，再运行以下检查。

```sh
python3 scripts/check_handle_refinement.py --regenerate
python3 scripts/check_handle_refinement.py --mutation-test
```

必须从迁移后的生产源码提取。重新生成的文件需通过新鲜度、证明和公理审计，代际重置变异应被拒绝。该结果只支持已提取的函数。后续批次逐项记录证明覆盖与缺口。

**回退单位。** 每批保留可独立恢复的调用点和证明输入。遇到平台语义冲突时先保留平台分支，记录最小反例，不强行抽取公共实现。

## 8. P6 用户态与驱动

按照 [prima-user 清单](../../../prima-user/Cargo.toml)建立旧二进制与新包的一一映射。先迁移无状态工具和测试程序，再迁移普通服务、驱动，最后切换 init 与监督链。保留原服务调用协议与权限边界，按真实产物需要创建目录。

- 对每个镜像核对 ELF 段、页数上限、manifest 条目顺序、初始授权、服务发现和启动完成事件。
- 对存储与网络驱动验证设备授权、DMA 释放、故障重启和重复请求。使用隔离的测试镜像，避免改写用户数据。
- 对监督链验证服务缺失、启动失败、重启、旧能力撤销与资源回收。普通镜像不得携带专用测试入口。
- LibOS 改动按[专题](../../architecture/topics/libos.md)更新 profile、门禁及所属报告。文件系统布局和兼容承诺沿用各自契约。

**回退单位。** 单一程序及其打包映射、依赖清单、服务注册与测试一起恢复。若启动顺序、页数预算或权限变化，阻止下一个服务迁移。

## 9. P7 联合回归与收口

在同一候选提交、清洁输出目录和可追溯输入上运行完整矩阵。将各批次局部复测与最终联合运行分开记录。一次失败后的单项成功只能说明该项复测结果。

| 检查 | 通过条件 |
|---|---|
| 包与命令 | 每个预期包均有归属，旧命令仍可用，单架构任务不隐式构建另一平台 |
| 宿主与裸机 | 根与平台适用的测试、格式、Clippy、裸机目标和依赖边界检查完整 |
| x86_64 | 保留基线 36 个 BIOS 程序各两次的覆盖，另列受影响的专用探针、SMP、LibOS 与外部对照 |
| AArch64 | virt 单核两轮各 61 条规范观察与宿主参考逐行一致，单一成功结束标记，信号终止或超时失败 |
| 形式化与审计 | 生产源码提取、证明、变异、TCB、零 unsafe、许可来源与制品打包均覆盖实际新路径 |
| 文档与证据 | 更新导航、主题和生成目录，历史报告保持原时点范围，失败与未覆盖项可查 |

文档修改后以本批次修改前的提交为基准，执行 `python3 scripts/docs.py self-test`、`build`、`check` 和 `check --base <提交>`。额外检查 `python3 scripts/docs.py pack boot` 可定位新路径。

实施报告按[报告模板](../../architecture/templates/report.md)记录候选提交、命令、退出状态、输入摘要、必要输出、失败、修复与复测范围。原始日志留在 target 或 /tmp。新增证据时更新[报告索引](../reports/README.md)与[阶段跟踪表](../../authority/implementation-stages.md)。未完成平台和未具备的外部输入分别列明。项目阶段裁决仍遵循上位契约。

若正式变更了工作区边界、ABI、平台支持范围或交付顺序，应先修订设计与本计划。执行结束后链接真实报告，按文档治理规则调整生命周期。
