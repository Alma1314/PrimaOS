//! x86_64 initial task layout shared by the loader and host emitter.
//! The first user frame passes BOOT_INFO_VA in R15.

/// 用户空间基址：PML4 槽 20（实测槽 0..8 已被 bootloader/内核占用，槽 16 归切片 F）。
pub const USER_BASE_VA: u64 = 0x0000_0A00_0000_0000;

/// 用户代码页（只读、可执行、user）。
pub const USER_CODE_VA: u64 = USER_BASE_VA;
/// SPEC-087：task 1 的第二张代码页（用户代码页 4096→8192 B）。
///
/// `USER_STACK_VA` 紧贴 `USER_CODE_VA`（+0x1000），故第二页不连续，落在空闲槽 +0x9000；
/// 尾部追加的代码经 `jmp rel32` 从 `USER_CODE_VA + 4030` 跳到这里执行。
pub const USER_CODE2_VA: u64 = USER_BASE_VA + 0x9000;
/// 用户栈页（可写、user）。
pub const USER_STACK_VA: u64 = USER_BASE_VA + 0x1000;
/// COW 数据页 X（**只读**、user），写它触发用户态写保护 #PF。
pub const USER_X_VA: u64 = USER_BASE_VA + 0x2000;
/// 回执页 Y（可写、user），用户代码写入以证明 CPL3 执行与重试成功。
pub const USER_Y_VA: u64 = USER_BASE_VA + 0x3000;
/// Stage 4：Rust 用户客户端将 PRIM Hello 放入共享 Segment；init 经 IPC 收到 cap 后映射到此页。
pub const USER_HELLO_VA: u64 = USER_BASE_VA + 0x7000;
/// SPEC-087：第二个（存活的）Rust 客户端递交给 init 的共享 Segment 在 **init 根**内的映射 VA。
///
/// 与 `USER_HELLO_VA`（SPEC-085 首个客户端的段）分开，避免第二次 `memseg_map` 撞 `Overlap`。
pub const USER_HELLO2_VA: u64 = USER_BASE_VA + 0x8000;

pub const BOOT_INFO_VA: u64 = USER_STACK_VA + 0x100;

#[test]
fn init_addresses_preserve_the_boot_contract() {
    assert_eq!(BOOT_INFO_VA, 0x0000_0A00_0000_1100);
    assert_eq!(USER_CODE2_VA - USER_CODE_VA, 0x9000);
}
