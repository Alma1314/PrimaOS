---
id: report-stage7-7h-aarch64-mechanisms
kind: report
authority: scoped-implementation-and-validation
status: evidence-complete-review-pending
lifecycle: current
updated: 2026-12-22
---

# 7-H AArch64 单核机制验证：EL1/EL0 能力、内存、抢占调度、IPC 与有界 COMPAT-TEST

## 结论与范围

本片按[阶段 7 范围裁决](../specs/2026-10-31-stage7-scope-decisions.md)的 7-H 义务
交付首个完整垂直切片：在 QEMU AArch64 `virt` 单核（1 vCPU）上建立真实 EL1 内核
与 EL0 探针，以独立页表/TLB、异常向量、GICv2 通用定时器验证同一 POSIR 契约下
的能力隔离、Segment/页表内存、抢占调度与能力门控 IPC，并以
[7-H 契约](../specs/2026-12-22-stage7-7h-aarch64-mechanisms.md)冻结的 61 条规范
观察行与宿主参考模型 `cosir::a64_compat` 做逐行差分（有界 COMPAT-TEST）。
两轮 QEMU 运行均与参考流逐行同序一致，workspace 测试、lint、AArch64 clippy 与
文档检查通过。

**不勾选 7-H**：组织级独立复核未完成；本片仅限冻结 QEMU 单核配置与四类机制
观察，不覆盖完整应用/白名单/双 personality、动态链接、SMP/异构融合、设备/
IOMMU/DMA/持久化、配额与审计、完整撤销域、透明恢复或实机；未新增 Lean 定理或
`REFINEMENT-PROOF`，宿主参考模型不是 POSIX/Linux 兼容模型。范围化证据已闭合
到契约边界，阶段跟踪的 7-H 仍为 `[ ]`。

起始基线为含并行 7-E/7-F 工作树改动的 `89238df` 主工作树；并行切片在期间提交为
`0191435`（7-E）与 `fe6cb1e`（7-F），最终验证在 `fe6cb1e` 之上进行。本片新增/修改
路径见下表，未改写 7-E/7-F 契约与报告。所有原始串口日志与镜像仅留在 ignored 的
`target/prima-os/` 或 `/tmp/`，不提交日志/镜像附件。

## 实现内容

| 路径 | 内容 |
|---|---|
| `arch/aarch64/Cargo.toml`、`arch/aarch64/Cargo.lock` | 独立 workspace（根 workspace `exclude`），成员 `abi/ostd/kernel/entry/probe`；目标 `aarch64-unknown-none-softfloat`，`xtask` 以固定 `CARGO_TARGET_DIR` 构建 |
| `arch/aarch64/abi/src/lib.rs` | 共享调用号（沿用 `prima-abi` 对应号）、权限/访问位、错误码、用户 VA/栈/探针常量、61 个观察 case 编号与唯一名称表 |
| `arch/aarch64/ostd/src/{lib,boot,mm,sync}.rs` | 唯一含 `unsafe` 的 AArch64 层：`_start` 栈/BSS 清零与 EL2→EL1 降级、2 KiB 对齐向量表与 272 字节现场保存/恢复、VBAR/TTBR0/TCR/MAIR/SCTLR 配置、TLB 失效、PL011 串口、GICv2（distributor/CPU interface、PPI 30）与物理定时器门控、半主机退出、身份映射内存原语、单核 `StaticCell` |
| `arch/aarch64/kernel/src/{lib,kernel,frames,paging,elf,report}.rs` | 零 `unsafe` 机制库：4 KiB 帧位图（`0x4200_0000..0x5000_0000`，分配清零/释放校验/终态守恒）、39 位 3 级页表与每任务 L1/用户权限位/全量 TLB 失效、极小 ELF64 探针加载、能力派生/子树撤销/单调句柄、Segment 创建/映射/解除/销毁与映射引用计数、任务生命周期/确定性轮转/阻塞/定时器抢占、单槽 IPC 与直投唤醒、EL0 数据/指令中止隔离、`A64|` 观察输出 |
| `arch/aarch64/entry/src/main.rs`、`build.rs`、`link.ld` | 镜像入口对象：仅提供汇编引用符号 `prima_kernel_main`/`prima_a64_trap_dispatch` 与 panic 处理；镜像链接 `0x4008_0000`。机制库保持 `#![deny(unsafe_code)]`，入口对象无 `unsafe` 块 |
| `arch/aarch64/probe/src/main.rs`、`build.rs`、`link.ld` | 冻结 EL0 探针（链接 `0x8000_0000`，`svc #0` 本地 ABI）：init/ipc/spin/fault/exit 五角色，覆盖能力树、Segment 读写与越权、跨域 VA 故障、IPC 授权/阻塞/唤醒、定时器抢占与销毁后旧 cap 拒绝 |
| `cosir/src/a64_compat.rs`、`cosir/tests/a64_compat.rs` | 独立的宿主参考抽象状态机（能力表、Segment 页帧、任务映射、就绪/阻塞调度与邮箱）重放冻结场景；2 条测试断言确定性、语法、关键拒绝与观察 |
| `xtask/src/aarch64.rs`、`xtask/src/main.rs`、`xtask/Cargo.toml` | 新 `test-aarch64` 命令：顺序构建探针与内核、两轮 QEMU `virt,gic-version=2` 运行、`A64|` 行与参考模型逐行差分、跨轮一致检查、单一 `A64DONE|fail=0` 判决；2 条解析/差分单元测试 |

### 有界 COMPAT-TEST 与机制对应

参考流由 `cosir::a64_compat::reference_trace()` 独立生成 61 行；QEMU 每轮输出与
其逐行同序相等。关键规范观察（摘录）：

```text
A64|boot|status=0
A64|cap_derive_escalate|status=-13
A64|cap_parent_dropped|status=-2
A64|cap_wrong_owner|status=-13
A64|mem_read_page0|status=287454020
A64|mem_map_overlap|status=-13
A64|mem_ro_derive_nomap|status=-13
A64|task_spawn_fault|status=0
A64|fault_isolated|status=0
A64|mem_isolation_secret|status=305441741
A64|ipc_send_no_right|status=-13
A64|ipc_recv_payload|status=305419896
A64|ipc_recv2_got|status=1
A64|sched_preempt_progress|status=0
A64|exit_child_cap_dead|status=-13
A64|frames_balanced|status=0
A64DONE|fail=0
```

机制落点：能力表/派生树与错误码对齐既有 `derive_errno`/`drop_errno`/`auth_errno`
（越权 `-13`、失效/撤销 `-2`、非法权限 `-22`）；Segment 映射真实修改每任务页表
并使 EL0 读写可见，重叠/范围/对齐/缺少映射权与映射时销毁分别拒绝，销毁后旧句柄
`EACCES`；跨任务同一 VA 在子任务页表未映射，真实触发 EL0 翻译故障后内核隔离该
任务、父任务秘密值保持且继续报告；IPC 验证无 `TaskSend`/错 receiver 拒绝、队列
投递、阻塞接收与直投唤醒及跨 owner 句柄拒绝；`ROLE_SPIN` 死循环任务由真实
PPI 30 定时器中断抢占后父任务继续进展，再销毁任务并验证旧 cap 目标已死；全部
任务退出后帧池余额回到初值。qemu L1 配置中内核块 EL0 不可访问，用户页按
R/RW/RX 设 `AP/UXN/PXN`。

## 验证与判决

| 命令/配置 | 结果与范围 |
|---|---|
| `PRIMA_QEMU_AARCH64=<qemu-system-aarch64> cargo run -q -p xtask --offline -- test-aarch64` | PASS，连续执行两次命令均输出 `PASS aarch64 qemu round=1 cases=61`、`PASS aarch64 qemu round=2 cases=61`、`PASS 7H AARCH64 cases=61 runs=2`（共 4 次 QEMU 单核运行）；每轮 61 行与 `cosir::a64_compat::reference_trace()` 逐行同序相等、跨轮相等、唯一 `A64DONE\|fail=0` |
| `cargo test --workspace --offline` | PASS：44 个测试组共 **1546 passed / 0 failed / 1 ignored**；含 `cosir/tests/a64_compat.rs` 2 条、`xtask::aarch64` 2 条与既有基线 |
| `cargo xtask lint` | PASS：`fmt --all --check`、`clippy --workspace --all-targets -D warnings`、kernel 裸机构建、`kernel/src` 61 文件零 `unsafe`、S6-X3 边界 |
| `cargo fmt --manifest-path arch/aarch64/Cargo.toml --all --check` | PASS（AArch64 独立 workspace 格式检查） |
| `cargo clippy --manifest-path arch/aarch64/Cargo.toml --target aarch64-unknown-none-softfloat --release --offline --lib --bins -- -D warnings` | PASS，无警告（`kernel` 库保持零 `unsafe`） |
| `python3 scripts/docs.py self-test`、`build`、`check`、`check --base 89238df`、`check --base HEAD` | PASS：679 documents、6326 sections；catalog/IDs/topics/local links/Markdown anchors 与基线变更守卫通过（`HEAD=fe6cb1e`） |

### 环境与制品身份

- 正式验收工具为本地获取的 `qemu-system-aarch64` 8.2.2（Debian/Ubuntu
  `1:8.2.2+ds-0ubuntu1.20`）；本环境系统 PATH 未预装 `qemu-system-aarch64`，
  故以 `PRIMA_QEMU_AARCH64` 指向解包二进制运行，命令与 QEMU 版本已登记。
- 工具链 `nightly-2026-07-30`，目标安装 `aarch64-unknown-none-softfloat`（另含
  既有 `x86_64-unknown-none`/`x86_64-unknown-uefi`）；探针/内核镜像由同一 pinned
  工具链从工作树源码构建，构建产物位于 ignored
  `target/prima-os/aarch64-target/`。
- 两次命令、四轮 QEMU 的完整串口保存于 `target/prima-os/aarch64-run{1,2}.log`
  （ignored），不提交。

## 发现、失败与整改

1. **初始任务未切换 TTBR0**：首次运行启动后 init 立即触发 EL0 故障，只输出
   `fault_isolated` 与 `frames_balanced`。原因：`enter_frame` 前未把 `TTBR0_EL1`
   从启动 L1 切到 init 任务根；修复为 `boot_start` 先 `switch_ttbr0(init_root)`，
   之后 61 行正常执行。
2. **周期定时器导致非确定性**：初版启动即开启 2 ms 定时器，重复 QEMU 运行出现
   `fault_isolated`/`ipc_recv_payload` 行序偏移，并出现 `exit_child_cap_dead=5`
   的竞态（子任务报告后、调用退出前被定时器抢占）。修复为普通阶段保持定时器
   关闭，仅在创建 `ROLE_SPIN` 任务时启动（20 ms 周期）、最后一个 spin 任务释放时
   关闭；既保留真实定时器抢占观察，又使两轮 61 行逐行一致。失败样本与修复后的
   通过记录分别保留在调查日志与 `target/prima-os/`（不提交）。
3. **半主机退出码**：QEMU 8.2.2 上 `hlt #0xF000` + `SYS_EXIT(ADP_Stopped_ApplicationExit)`
   实测进程退出码为 1（最小汇编复现），契约明确验收判决依赖正常终止、完整观察
   流与单一 `A64DONE|fail=0`，超时或信号终止失败；不把退出码 1 当通过证据。
4. **内核零 unsafe 与导出符号冲突**：`#[unsafe(no_mangle)]` 触发 `deny(unsafe_code)`；
   将机制逻辑拆为零 `unsafe` 的 `prima-aarch64-kernel` 库，另设仅含两个导出符号
   与 panic 处理的入口对象 `prima-aarch64-entry`，保持机制库零 `unsafe` 且不新增
   `#[allow(unsafe_code)]` 豁免。
5. **Clippy 收口**：AArch64 后端与 `cosir` 参考模型的 `identity_op`、手工范围/
   `is_multiple_of`、过宽参数（参考模型 `seg_map`）等问题按 lint 修正；`cargo xtask
   lint` 与 AArch64 clippy 均通过。

## 未覆盖与限制

- 仅 QEMU `virt,gic-version=2`、`cortex-a53`、1 vCPU、256M 单核配置；无 SMP、
  GICv3/MSI、ASID 优化、每 CPU 状态或异构融合域；TLB 每次切换全量失效，不提供
  性能/扩展性结论。
- 仅四类机制的有界观察：无 Namespace/Timer/Audit、配额与撤销域完成点、COW/共享
  内存/文件映射、设备/网络/IOMMU/DMA、文件系统/持久化、透明恢复或动态链接。
- ABI 是本地探针子集：`SYS_TASK_CREATE(role)` 装载冻结探针；`SYS_RECV` 无 out
  元数据缓冲；消息仅 64 位 payload，不支持能力传递、信号中断或队列配额；
  `SYS_A64_REPORT=1001` 是夹具诊断调用，不是稳定 ABI；无 FP/SIMD 上下文保存。
- 参考模型只覆盖冻结场景的抽象观察，不证明内核实现细化、任意并发交错或
  POSIX/Linux 兼容；未新增 Lean 证明，未做物理硬件/实机或组织级独立复核。
- **7-H 勾选保持 `[ ]`；本报告不签署阶段 7 或任何其它子轨。**
