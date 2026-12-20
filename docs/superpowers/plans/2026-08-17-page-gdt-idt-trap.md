---
id: docs/superpowers/plans/2026-08-17-page-gdt-idt-trap.md
kind: plan
authority: historical
status: execution-record
lifecycle: historical
updated: 2026-12-20
---

# 页表、GDT、IDT 与 trap（S1-D4，切片 B）历史计划

[原设计](../specs/2026-08-17-page-gdt-idt-trap-design.md) · [原模板与恢复方法](../reports/2026-12-20-documentation-consolidation.md) · [当前开发手册](../../architecture/development.md)

本页保留当时的切片顺序、验证目标与自审。旧内联代码和逐步提交脚本已移除。现行内核禁止 unsafe，特权操作归 prima-ostd。

## 执行顺序与验收边界

原计划采用 nightly-2026-07-30、Rust 2024、bootloader_api 0.11.17，复用切片 A 的 lib/bin 分层。仅探测 bootloader 创建的页表，不修改 CR3 所指结构。纯地址计算和描述符编码由 host 测试，实际加载与返回由 BIOS 双轮检查。保留前三个启动事件的相对顺序，各子片在 boot_complete 前增加一条事件。

| 子片 | 目标和验证 | 预期见证 |
|---|---|---|
| B1 | 开启动态物理直映射，核对偏移与物理地址换算，只探测可用帧或页表；host 不执行真实读取 | `physical_map_ready` |
| B2 | 读取已有根并遍历页表，目标地址由当时布局决定，不能预填常量 | `page_table_ready`，translated 为正的十六进制地址 |
| B3 | 编码并装载 GDT、TSS，核对栈指针和段寄存器重载 | `gdt_tss_ready` |
| B4 | 安装 IDT 并用 int3 验证入口及返回，拒绝其他向量 | `trap_ready`，seen 等于 3 |

每片原拟独立合并并回归格式、Clippy 与 QEMU。上述预期不证明自建页表、ring3、完整异常分派、KERNEL-TRACE 或 REFINEMENT-PROOF。下方保留原作者对指令编码、ABI 和未决项的自审，属于设计记录。

## Self-Review 记录（计划作者）

- **Spec 覆盖**：B1（§一）→Task 1；B2（§二）→Task 2；B3（§三）→Task 3；B4（§四）→Task 4；共同约束/证据边界（§五/七）→各 Task 的 Global Constraints 与接受步骤体现。
- **定稿完成**：B3/B4 已按用户指定"手写定稿"重写为可编译最终形态——B3 用 16 字节段/系统描述符（`Descriptor([u8;16])`）＋标准 TSS 布局（`rsp0` at offset 4）＋ `static mut` 静态持有；B4 改用 **`extern "x86-interrupt"` ABI**（编译器生成匹配 `iretq` 的入口出口，消除手写 `global_asm!` 易错点），handler 为 `extern "x86-interrupt" fn(&mut InterruptStackFrame)`，`set_handler` 用 `handler as u64` 取址。未悬挂 TODO/TBD/unimplemented。
- **类型一致性**：`phys_to_virt`（Task1）、`translate`（Task2）、`gdt::init_kernel_gdt(rsp0)`（Task3）、`idt::init_idt()`/`trigger_int3()`/`trap_seen()`（Task4）签名在跨 Task 引用处一致；事件序列延续递增（boot_complete 序号从切片 A 的 4 递增到 Task1 的 5、Task2 的 6、Task3 的 7、Task4 的 8）。
- **遗留不确定性（诚实标注）**：B2 的 `translate` 精确物理地址无法先验（QEMU 布局而定），故 xtask 只断言 `>0` 与合法 hex，不断言具体值；B3 的 `mov ss,bx` 数据段 reload 与 B4 的 `handler as u64` 语法在真实 QEMU 上可能需微调（各 Step 已含崩溃排查指引与 `as *const () as u64` 备选）。这些是真实内核调试点，不是占位符。implementer 按 QEMU 实际调整后记录实际采用编码。
