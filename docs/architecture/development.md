---
id: guide-development
kind: guide
authority: operational
status: maintained
lifecycle: current
updated: 2026-12-25
---

# 开发、构建与验证手册

命令以[xtask 入口](../../xtask/src/main.rs)为实现来源，项目约束见[AGENTS.md](../../AGENTS.md)。以下命令从仓库根目录执行。

## 环境与输入

Rust 工具链由[rust-toolchain.toml](../../rust-toolchain.toml)锁定为 `nightly-2026-09-17`，包含 rust-src、llvm-tools-preview、rustfmt、clippy 以及裸机/UEFI targets。Cargo alias 和 artifact dependency 支持见[.cargo/config.toml](../../.cargo/config.toml)。

镜像/C 探针构建还使用 clang、llvm-ar、objdump、make、Python 3.11+、宿主 C 编译器和 shell；QEMU 验收需要 `qemu-system-x86_64`。Windows 原型的 PE 夹具另需 clang 与 lld-link，只在 `windows-pe-probe` feature 下构建。确切参数和查找逻辑见[image.rs](../../xtask/src/image.rs)与[qemu.rs](../../xtask/src/qemu.rs)。

musl 快照不入 Git。身份、commit、校验值及获取说明见[musl 锁文件](../superpowers/compat/musl-snapshot.lock.toml)；预期路径 `target/musl-1.2.5`。构建入口[build.sh](../../libos/linux/musl/build.sh)调用 Python 3.11+ 标准库实现的[build.py](../../libos/linux/musl/build.py)，从锁文件重放八个替换文件并构建 `target/musl-prefix`。缓存命中前也检查快照身份和干净状态；只复制 Git 跟踪文件，跳过 ignored 的宿主生成物。缓存覆盖锁、全部补丁、构建脚本、工具版本和固定参数；构建后用 objdump 检查 libc.a 的原生陷入白名单。默认 `make -j2`，可用 `PRIMA_MUSL_JOBS=1` 等正整数调整；Rust 并行度可另用 `CARGO_BUILD_JOBS` 控制，QEMU 仍可能占满一个核。详见[musl 边界设计](../superpowers/specs/2026-10-24-musl-port-boundary-design.md)。

## 实现语言与可选工具链

核心系统和服务优先使用 Rust，C 用于兼容接口与第三方组件复用，Lean 用于形式化建模和证明。必要的架构相关汇编遵循平台边界，x86_64 特权指令留在 OSTD。

默认构建、测试和计划中的 Btrfs C 后端均无需安装 Zig。允许按需试用 `zig cc` 交叉编译 C 代码，或评估 Zig 用户态应用与第三方组件。试验须显式启用并记录工具版本、目标平台和复现步骤。保留现有 Rust 和 C 实现，不为引入 Zig 重写组件或扩大内核信任边界。

可选工具链和原生 SDK 的[分阶段评估计划](../superpowers/plans/2026-12-21-post-stage7-roadmap.md)尚未启动，当前不承诺 Zig 应用兼容性。

## 工作区和平台选择

[分派器](../../xtask/src/dispatch.rs)先解析 `--arch`，再加载所选平台的制品依赖。默认平台为 x86_64。对 `build`、`run`、`test`、`lint` 和 `tcb` 可指定 `--arch x86_64` 或 `--arch aarch64`。只有后三项支持 `--all-arch`。携带探针 feature 的原有 `cargo run -p xtask --features … -- test-…` 入口继续支持 x86_64 专项。

AArch64 需要 `rustup target add aarch64-unknown-none-softfloat`。运行需要 `qemu-system-aarch64`，可通过 `PRIMA_QEMU_AARCH64` 指定可执行文件。单独构建 ARM 时分派器只依赖 cosir，输出位于 `target/prima-os/aarch64-target/`。入口依赖先生成的 EL0 ELF，直接编译整个平台前须提供 `PRIMA_AARCH64_PROBE`。使用 `cargo xtask build --arch aarch64` 可自动完成这两步。

| 验证目标 | 命令 |
|---|---|
| 锁文件、成员、依赖边界、探针互斥 | `python3 scripts/check_workspaces.py` |
| x86_64 独立宿主测试 | `cargo test --workspace --locked --manifest-path arch/x86_64/Cargo.toml` |
| ARM 单轮串口或两轮规范差分 | `cargo xtask run --arch aarch64` 或 `cargo xtask test-aarch64` |
| 双平台格式、Clippy、裸机构建和扫描 | `cargo xtask lint --all-arch`、`cargo xtask tcb --all-arch` |
| 宿主、默认 BIOS 和 ARM 差分 | `cargo xtask test --all-arch`，任一子命令失败即返回失败 |

## 命令与边界

| 命令 | 作用 | 实际覆盖 |
|---|---|---|
| `cargo test --workspace` | Rust 单元/集成测试 | host 模型、逻辑与工具测试；不是 QEMU 启动 |
| `cargo xtask lint` | fmt、Clippy、裸机编译、内核零 unsafe | [lint.rs](../../xtask/src/lint.rs) 定义的规则 |
| `cargo xtask build` | 构建 boot images/ramdisk | 镜像可生成；不能据此声称已运行 |
| `cargo xtask run` | 交互 BIOS QEMU | 人工观察；不替代自动断言 |
| `cargo run -p xtask --features disk-store -- run-storage <raw image>` | 真实盘 Store + BETA 独立块服务 | 仅接入已存在的独立普通文件，不自动格式化；用 prima-redoxfs-image 显式 create-rootfs |
| `cargo run -p xtask --features disk-test -- test-storage` | 两轮真实盘跨启动、提交窗口、坏盘/只读拒绝 | 独立设备矩阵，不计作默认 72 轮；见 [FS-R3 契约](../superpowers/specs/2026-12-06-redoxfs-block-persistence.md) |
| `cargo xtask test-musl --host-only` | C 适配层、取消点汇编、构建护栏与 Linux F1 参考 | 不运行 QEMU、不重建 sysroot，适合快速迭代 |
| `cargo xtask test-musl` | 上述检查 + F1/W4 各双轮 BIOS | 共享原有 30 秒门限、trace、容量和清理断言 |
| `PRIMA_WINPE_PROBE=1 cargo run -p xtask --features windows-pe-probe -- test-winpe` | PE ring3 原型的两次 QEMU 见证 | 真实 DLL 导出与转发链见 [WIN-M3 部分报告](../../archive/reports/2026-11-27-windows-m3-loader-runtime.md)；不代表完整 Win32/CRT 或 Windows 参考差分 |
| `PRIMA_LINUX_ELF=<pinned ELF> cargo run -p xtask --features linux-probe -- test-linux` | 用冻结输入运行 Linux 前端与代理场景；同族 `test-linux-proxy`、`--features libos-bench -- test-libos-bench` | 需要预置输入；缺输入时保持未验证，不用 host 测试替代 |
| `sh libos/linux/musl/build.sh --check` | 锁定输入与归档审查；缓存缺失/过期/不完整时失败 | 不构建、不下载；不是运行时兼容证据 |
| `cargo xtask test-vfs [V1|V2|V3|V4]` | V1/V2/V3/V4 的 Linux 参考与 BIOS 双轮 | 与全量 test 共用同一实现、30 秒门限和断言；便于文件服务迭代 |
| `cargo xtask test-async` | V5 异步批量与恢复会话专项双轮 | 当前 case、QUERY 覆盖与未覆盖窗口见 [恢复主题](topics/recovery.md)，会话重连不等于进程重启 |
| `cargo run -p xtask --features shootdown-probe -- test-shootdown` | TLB shootdown 专项 | 具体 root/帧回收、期限与配额探针范围见 [memory](topics/memory.md)，不替代全部并发路径 |
| `cargo run -p xtask --features sched-percpu-probe -- test-sched` | 每 CPU 调度专项 | 具体创建放置、唤醒与退出矩阵见 [boot](topics/boot.md)及对应报告 |
| `cargo xtask test-process [W4|W5|W6|W7|W7b|W8|W9]` | fork/exec/信号相关探针的聚焦双轮 | 同一 validator、30 秒门限、stdout 和 IPC 基线，无自动重试 |
| `cargo xtask test` | BIOS 双轮与各冻结 C/开源程序探针 | 实现定义的 trace、字节流、退出码、输入注入与 Linux 参考 |
| `cargo xtask compat` | 兼容差分入口 | 当前 cow-write-fault 有界场景；不是全部阶段5 API 验收 |
| `cargo xtask linux-trace` | Linux 参考 trace 工作流 | 参数与再生成语义见 xtask main/linux |
| `cargo xtask tcb` | 特权框架/机制层代码和耦合指标 | x86_64 的 ostd 与 kernel、entry、probe、abi 四个目录的对照 |
| `cargo run -p xtask --features ipi-probe -- test-ipi` | 独立 CPL0 定向 IPI 往返与丢确认超时探针 | BIOS `-smp 2/4` 各双轮；无用户负载、TLB 失效或帧回收；不与其它入口/调度探针组合 |
| `cd lean && elan run leanprover/lean4:v4.36.0 lake build` | 编译 Lean 工件与定理 | lean/README 声明的模型范围 |
| `python3 scripts/check_handle_refinement.py [--mutation-test]` | 重新提取实际 Rust 并检查生成物/源码细化/公理 | 独立安装锁定 Charon/Aeneas/Rust 及其 Lean 依赖；范围见 [源码细化报告](../../archive/reports/2026-10-31-rust-handle-source-refinement.md)，不证明整表或机器码 |
| `python3 scripts/docs.py check` | 文档目录、ID、主题、路径与 Markdown 锚点 | 本地链接；不探测远端网页，不判定技术结论 |

## 共享镜像工件与并发

镜像命令（build/build-linux/run/test、全部test-*、compat、linux-trace）在业务输出或QEMU启动前，
持有工作区`target/prima-os-artifacts.lock`的操作系统独占锁，直到整个命令返回。
`workspace artifacts busy`表示已有合作xtask正在使用此资源；等待其结束后再执行。
锁文件释放后仍保留，不要通过删除它解锁，也没有强制绕过选项。lint/tcb不占此锁；
`test-musl --host-only`保守归入test组。

该锁不监督直接启动的QEMU或异常终止后残留的子进程，也不限制Cargo先行编译、跨工作区CPU/RAM/端口预算。
若QEMU仍占镜像，核对其归属并结束本轮残留进程，再重新验收；不要改断言或延长门限。
契约与验证见[7-0首片设计](../superpowers/specs/2026-11-06-stage7-artifact-exclusion.md)和
[启动报告](../../archive/reports/2026-11-06-stage7-start.md)。

## CI分组与验收身份

`python3 scripts/ci.py GROUP --plan`查看命令；正式组为host、lint、docs、bios、linux、gate、
gate-audit、domains、formal，本地另有smoke（W5与compat）。直接运行要求已有锁定输入，
Cargo离线且locked；`--prepare`先准备工具与输入，需要网络及Rust/Lean缓存写入权限。
CI附加`--require-clean`；本地脏树会明确标dirty，验证期间不要编辑源码或文档。
Gate组现有九配置各双轮（六种Gate探针、N1原生、I1 IPC及C1 COW测量）；G4为1000样本pre-iret内核路径，G5为128样本user-wrapper。
N1沿同一构建通道测128次未绑定Gate的SYS_TASK_ID int80，方法与基线见
[N1契约](../superpowers/specs/2026-11-07-stage7-native-syscall-benchmark.md)及
[报告](../../archive/reports/2026-11-07-stage7-native-syscall-benchmark.md)；下述命令把G5替换成N1即可复现原生测量。
替换成I1可复现两Task各64条认证请求/答复的IPC往返，方法与验证见
[I1契约](../superpowers/specs/2026-11-07-stage7-ipc-benchmark.md)及
[报告](../../archive/reports/2026-11-07-stage7-ipc-benchmark.md)。
替换成C1可复现64个新共享页的真实用户写保护故障与COW，计时含可选观察器；
[C1方法](../superpowers/specs/2026-11-07-stage7-cow-benchmark.md)及
[验证报告](../../archive/reports/2026-11-07-stage7-cow-benchmark.md)限定其现有内核复制路径范围。
单独复现G5可用`CARGO_NET_OFFLINE=true PRIMA_GATE_CASE=G5 cargo run -p xtask --features gate-probe -- test-gate`；
测量边界与实际数据见[G5方法](../superpowers/specs/2026-11-07-stage7-gate-user-benchmark.md)及
[基线报告](../../archive/reports/2026-11-07-stage7-gate-user-benchmark.md)，两种边界/样本数的数据不混算。

同工作区一次只运行一个组；每组内部串行，Cargo/musl各2 worker，组预算不替代原QEMU门限。
GitHub 工作流按组安装工具并恢复固定 commit 的缓存（Rust/Cargo、musl/sbase、Linux 参考、
Aeneas）；缓存路径必须在 `--prepare` 中重新通过哈希/commit/stamp 校验，命中不改变命令、
断言或预算，也不构成证据。
准备步骤会预构建锁定bootloader，以获取其构建脚本额外安装的五个BIOS/UEFI包；
仅`cargo fetch`不足以准备干净runner。上游会并行启动五个Cargo，各2 worker并非宿主全局2 worker上限。
继承的Gate/审计/人格桩/Linux ELF选择器与Rust覆盖会被清理，每条命令使用自己的配置；
形式化正式步骤禁用自动缓存下载，并要求锁定Git依赖已准备且干净。
文档PR基线可设`PRIMA_CI_BASE=<commit>`，它会增加docs的基线变更检查。

结果和原始输出保存在ignored `target/ci/GROUP/运行ID/`，失败保留并停止后续命令，
成功才列出本组新建/改写制品的哈希；缺工具不能算通过。Actions按现有保留期上传证据目录。
每条命令结束后，新增/改写的直接guest *.log另存traces/步骤编号/并记录哈希，避免后续配置覆盖。
旧日志和符号链接排除，归档失败不能PASS；成功制品扫描包含Gate/审计/Linux探针的一层子目录。
发布镜像包另按7-0工件要求制作。工作流最多2独立作业并行，host工具/runner实际版本会记录，
不声称跨宿主逐字节相同。具体契约、输入和本地实跑见
[CI契约](../superpowers/specs/2026-11-06-stage7-ci-evidence.md)与
[CI报告](../../archive/reports/2026-11-06-stage7-ci-evidence.md)；首次远端结果与准备修复见
[CI整改](../../archive/reports/2026-11-07-stage7-ci-remediation.md)，干净远端九组后继及原始证据修复见
[九组CI与Gate基线](../../archive/reports/2026-11-07-stage7-ci-green-gate-baseline.md)。

## 变更对应验证

纯文档变更运行 docs 自检、生成与 check。仓库提交规范另要求 `cargo test --workspace` 和 `cargo xtask lint`；记录实际结果。行为变更按邻近用例补测试；启动、ABI 或协议改变还需更新 trace 断言并运行 `cargo xtask test`。

内核句柄/权限的维护模式见[补强设计](../superpowers/specs/2026-10-24-kernel-handle-model-design.md)：机器计数器必须检查溢出，槽与逻辑 ID 在共同入口提交；不能把“无效句柄”当成可复用状态，不能以遍历已知权限的方式忽略未知输入位。新增或改变模型迁移时，更新 [Lean 映照契约](../../lean/README.md)，同时给出失败原子性、边界反例、不变量保持与实际证明范围。

修改内核对象/调度时关注状态原子性、审计容量、资源回收与负例；改硬件入口时检查 prima-x86_64-ostd 安全不变量；改兼容 API 时补 Linux 同源探针并更新 profile/台账及报告，不以一次 stdout 相同代替所有错误语义。改 `libos/linux` 或 `libos/windows` 时同步更新对应 profile/冻结门、报告与 [LibOS 主题](topics/libos.md)，并保持中立层无 personality 策略。

## 失败定位

| 现象 | 首查 | 避免的误判 |
|---|---|---|
| musl snapshot missing | 锁文件与 target/musl-1.2.5 的身份 | 缺少输入不能记录为编译逻辑失败已修复 |
| Rust 下载/target 缺失 | pinned toolchain、组件、网络限制 | 不改工具链绕过失败而不记偏差 |
| QEMU 超时/退出异常 | qemu.rs 的超时/退出协议、完整 stdout/stderr | 删除断言或延长超时不等于修复 |
| trace 不一致 | protocol.rs、输入程序、相关报告与容量水位 | 不直接刷新期望值以掩盖回归 |
| docs check 失败 | 报错文件/行号、锚点、生成物是否陈旧 | 不把全部历史文档加入忽略列表 |

运行记录模板见[报告模板](templates/report.md)。本手册不保存“最新测试总数”，以避免与运行结果产生第二份权威状态。
