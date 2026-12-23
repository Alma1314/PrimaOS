//! BLK-001 对拍：Lean 参考语义 ↔ cosir host 模型。
//! 证据等级：MODEL-TEST。Lean 侧 `#eval`/`theorem` 是参考；本文件把同一输入
//! 在 cosir 跑一遍，断言与 Lean 语义一致（bootstrap 阶段）。
//! 注意：抽象函数在 Rust 侧名为 `abstract_state`（abstract_ops.rs），对应 Lean `alpha`；
//! Rust 侧返回 `prima_cosir::state::State`（含 `booted`/`tasks`），Lean `alpha` 返回 `s.booted`。

use prima_cosir::abstract_ops::{
    DeriveError, abstract_state, bootstrap, derive_capability, init_task_id, well_formed,
};
use prima_cosir::machine::{
    BootInfoHandle, Cr3, GdtTable, InterruptState, MachineState, MapEntry, Tss,
};
use prima_cosir::ops::exc_resume;
use prima_cosir::state::*;

/// 交接点 pre-boot 机器态：booted=false、无任务（对齐 Lean `emptyState`）。
fn pre_boot_machine() -> MachineState {
    MachineState {
        cr3: Cr3(0x1000),
        address_space: vec![MapEntry {
            vaddr: 0x4000_0000,
            size: 0x1000,
            access: prima_cosir::state::ACCESS_R | prima_cosir::state::ACCESS_X,
        }],
        gdt: GdtTable {
            base: 0x2000,
            limit: 0x40,
        },
        tss: Tss { rsp0: 0x7000_0000 },
        rip: 0x5000_0000,
        rsp: 0x6fff_f000,
        boot_info: BootInfoHandle {
            phys_mem_start: 0x0,
            phys_mem_len: 0x8000,
        },
        idt_ready: false,
        interrupt_state: InterruptState::Masked,
        image_frames: vec![0x1000, 0x2000],
        image_virtual_base: 0x4000_0000,
        booted: false,
    }
}

#[test]
fn bootstrap_parity_lean() {
    // 投影保真：α(booted) ≠ α(pre_bootstrap) —— 对应 Lean `alpha_projection_distinguishes_boot`
    let before = abstract_state(&pre_boot_machine());
    assert!(!before.booted && before.tasks.is_empty());
    let booted = bootstrap(&pre_boot_machine()).expect("pre-boot bootstrap succeeds");
    assert!(booted.booted);
    assert!(
        booted.tasks.contains_key(&init_task_id()),
        "init task present"
    );
    assert_ne!(before.booted, booted.booted, "α 投影保真");

    // §14 步骤 5/6 + §20.3：两侧均铸三条无父根 Capability（cosir 侧逐条钉死，
    // 与 Lean `bootedState` / `bootstrap_empty_mints_{image,namespace,task}_cap` 对应）。
    assert_eq!(
        booted.capabilities.len(),
        3,
        "init mints exactly three root capabilities"
    );
    assert_eq!(booted.capabilities[&1].owner, init_task_id());
    assert!(matches!(
        booted.capabilities[&1].object,
        CapObject::Segment(1)
    ));
    assert_eq!(
        booted.capabilities[&1].rights,
        CAP_DERIVE | CAP_SEG_MAP_R | CAP_SEG_MAP_X | CAP_SEG_DESTROY
    );
    assert!(matches!(
        booted.capabilities[&2].object,
        CapObject::Namespace(1)
    ));
    assert_eq!(
        booted.capabilities[&2].rights,
        CAP_NS_RESOLVE
            | CAP_NS_BIND
            | CAP_NS_UNBIND
            | CAP_NS_MOUNT
            | CAP_NS_UNMOUNT
            | CAP_NS_DESTROY
    );
    assert!(matches!(booted.capabilities[&3].object, CapObject::Task(1)));
    assert_eq!(
        booted.capabilities[&3].rights,
        CAP_DERIVE | CAP_TASK_SEND | CAP_TASK_MANAGE_VSPACE | CAP_TASK_DESTROY
    );

    // §14 步骤 4/7：image 逐页 vspace 与结构性根。Lean `State` 无 `tasks` 字段、
    // 未建模这两项（见 lean/README.md「已知不覆盖」）；此处**钉住 cosir 侧现状**，
    // 防静默改动掩盖该投影。
    let init = &booted.tasks[&init_task_id()];
    assert_eq!(init.vspace.len(), 2, "one mapping per image page");
    assert_eq!(init.vspace[0].base, 0x4000_0000);
    assert_eq!(init.vspace[1].base, 0x4000_1000);
    assert_eq!(init.root_ns_cap, 2, "structural root = init Namespace cap");
}

/// CDT 对拍（关 ISSUE-FORMAL-001）：cosir 侧 §4.2/§4.4 ↔ Lean `Formal.Derive`/`Formal.Forest`。
#[test]
fn cdt_parity_lean() {
    let booted = bootstrap(&pre_boot_machine()).expect("bootstrapped");

    // §14 步骤 5/6：三条根 Capability 无父（对应 Lean `bootedState` 的 `parent := none`）
    for id in [1u32, 2, 3] {
        assert_eq!(
            booted.capabilities[&id].parent, None,
            "root cap {id} has no parent"
        );
    }
    // §4.2 不变量成立（对应 Lean 定理 `bootedState_wellformed`）
    assert!(
        well_formed(&booted),
        "booted state satisfies the CDT invariant"
    );

    // §4.4 派生：CapId 1（image 根，含 CapDerive）→ 空槽 4（对应 Lean `derive bootedState 1 4`）
    let mut s = booted.clone();
    derive_capability(&mut s, 1, 4).expect("derive from root cap 1");
    assert_eq!(s.capabilities[&4].parent, Some(1), "child points at parent");
    assert_eq!(
        s.capabilities[&4].object, s.capabilities[&1].object,
        "child and parent share the object"
    );
    // 保持性（对应 Lean `derive_preserves_wellformed`）
    assert!(well_formed(&s), "derive preserves the CDT invariant");

    // 森林性/无环：沿父链必严格递减并终止于根（对应 Lean `ancestry_lt` / `ancestry_no_cycle`）
    let (mut c, mut steps) = (4u32, 0u32);
    while let Some(p) = s.capabilities[&c].parent {
        assert!(p < c, "parent chain strictly decreases");
        c = p;
        steps += 1;
        assert!(steps < 8, "parent chain is acyclic");
    }
    assert_eq!((c, steps), (1, 1), "chain terminates at root cap 1");

    // 失败锚（对应 Lean `derive` 的 4 条 `native_decide` 锚），且失败原子不变
    let mut s2 = booted.clone();
    let before = s2.clone();
    assert_eq!(
        derive_capability(&mut s2, 1, 1),
        Err(DeriveError::OrderViolation)
    ); // 违反父 < 子
    assert_eq!(
        derive_capability(&mut s2, 99, 100),
        Err(DeriveError::NoSuchParent)
    ); // 无父
    assert_eq!(
        derive_capability(&mut s2, 2, 4),
        Err(DeriveError::NoDeriveRight)
    ); // CapId 2 无 CapDerive
    assert_eq!(
        derive_capability(&mut s2, 1, 3),
        Err(DeriveError::SlotOccupied)
    ); // 槽已占
    assert_eq!(s2, before, "失败路径必须原子不变");
}

#[test]
fn exc_resume_failure_parity_lean() {
    // 构造一个未订阅异常的态：最小模型里 caller 无源能力 → Err(InvalidExcSource)
    let mut st: State = Default::default();
    let before = st.clone();
    let err = exc_resume(&mut st, 1, 99, 99, 0).unwrap_err();
    assert!(matches!(
        err,
        prima_cosir::ops::ResumeError::InvalidExcSource
    ));
    // Lean `excResume` 最小模型对无能力返回 none 且状态不变 → cosir Err 且 st==before
    assert_eq!(st, before, "失败路径必须保持状态完全不变(§17 基础保持性 4)");
}
