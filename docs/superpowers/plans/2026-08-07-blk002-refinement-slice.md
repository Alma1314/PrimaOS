# BLK-002 x86_64 细化草案实现计划

[原设计](../specs/2026-08-07-blk002-refinement-design.md) · [历史全文与恢复版本](../reports/2026-12-21-documentation-body-review.md) · [阶段跟踪](../../authority/implementation-stages.md)

## 历史实施顺序与边界

1. Task 1–2 先固定启动基线和既有 exc_resume 回归，再将 x86_64 机器态和抽象函数写入原语规范 §20。页表使用 MapEntry 视图，不涉及真实多级页表遍历。
2. Task 3–4 建立 machine.rs 与 State.booted，在 abstract_ops.rs 实现 α 和 bootstrap。比较启动前后投影、机器步骤对应与重复启动拒绝。原文件清单中的 abstract.rs 是早期命名。
3. Task 5–7 复查 workspace、Clippy 和 BIOS 启动，计划按 SPEC-013 记录范围并校正 SPEC-012 中 9 与 12 个测试的计数差异。此切片不负责关闭 BLK-001 或证明完整细化。

下方是原作者对当时模板的自审。模板中的预填结果、工作树说明和提交命令仅见历史版本。

## Plan Self-Review

- **Spec coverage:** 设计 §1 目标/产出 → Task 2/3/4/6；§2 MachineState → Task 3；§3 抽象函数 α（复用 State、两段投影）→ Task 4 `abstract_state`；§4 Bootstrap 细化对应表与不变量 → Task 2 §20.3 + Task 4 测试；§5 错误与测试三件套（静态/动态/幂等）→ Task 4 tests；§6 范围边界/证伪 → Task 2 §20.4 + Task 6 BLK-002 留 Open。
- **Placeholder scan:** 所有代码/命令/期望均给具体内容；无 scaffold。Task 4 采用严格 TDD（Step 1 仅测试→Step 2 红灯→Step 3 最小实现→Step 4 绿灯），`main.rs` 线束给出具体 `build_boot_machine` 完整实现。
- **Type consistency:** `MachineState` 字段在 machine.rs、测试 `pre_boot_machine`、`main.rs::build_boot_machine` 三处一致（cr3/address_space/gdt/tss/rip/rsp/boot_info/idt_ready/interrupt_state/booted）。`BootstrapError::AlreadyBooted`、`init_task_id()`、`abstract_state(&MachineState)->State`、`bootstrap(&MachineState)->Result<State,BootstrapError>` 在 abstract_ops.rs 定义，被 Task 4 测试与 main.rs 一致引用。`State.booted` 在 state.rs 定义、abstract_ops 读写、既有 build_state（命名字段初始化）不破坏。
- **注意点已内建:** 先前同会话已把 `Prima OS 实现阶段.md` 的 SPEC-012 与最近细化证据测试数从 9 改为 12 并留待提交；本计划 Task 6 Step 6 把它们一次性并入证据登记提交，避免碎片提交。
