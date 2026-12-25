#![forbid(unsafe_code)]
#![allow(dead_code)]

//! EXO-2C/2D host-side init machine-code generator.
//!
//! `generate` produces the two-page x86-64 code image that used to be built
//! inside `arch/x86_64/kernel/src/user.rs`. The kernel treats it as an opaque ramdisk ELF;
//! capability handles and manifest layout are read from the boot-info page
//! (`r15`), so this crate no longer mirrors kernel capability handles.

mod code;
pub mod rights;
mod syscall;

pub use code::{USER_CODE_LEN, USER_CODE_VA, USER_CODE2_VA, USER_Y_VA, generate, generate_smp};

/// Manifest indices consumed by the generated init image.
///
/// `alpha_index` and `servicemgr_index` are indices into the generic boot
/// manifest/`BootInfo` entry array. The kernel does not know these service roles;
/// the build tool selects the entries by their user-space `kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub alpha_index: usize,
    pub servicemgr_index: usize,
    /// DG-5-4b-1：`service-supervisor` 镜像里监督者条目在 manifest 中的下标；
    /// `None` 保持既有 init-manager 启动路径与生成字节不变。
    pub supervisor_index: Option<usize>,
    /// DG-5-4c：管理器重启后允许 init 在收尾循环中再次接收 HELLO 并移交
    /// Namespace 派生副本，使新 epoch 管理器能重建服务与发布名字。
    pub manager_recovery: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code::*;
    use prima_abi::boot_abi;

    fn manifest() -> Manifest {
        Manifest {
            alpha_index: 1,
            servicemgr_index: 3,
            supervisor_index: None,
            manager_recovery: false,
        }
    }

    #[test]
    fn manager_recovery_generates_within_two_pages() {
        let mut manifest = manifest();
        manifest.supervisor_index = Some(4);
        manifest.manager_recovery = true;
        let code = generate(&manifest);
        let setup_tag = crate::code::SERVICE_SETUP_TAG.to_le_bytes();
        let count = code
            .windows(10)
            .filter(|window| window[0] == 0x48 && window[1] == 0xBA && window[2..] == setup_tag)
            .count();
        assert!(count >= 2, "initial and repeated setup messages must exist");
    }

    #[test]
    fn service_setup_derives_a_namespace_copy_before_handoff() {
        // ISSUE-AUTH-004：服务管理器收到的必须是 init 结构根的**派生副本**，不是根本身。
        use crate::syscall::*;

        let code = generate(&manifest());
        let mut expected = [0u8; 32];
        expected[0..4].copy_from_slice(&[0x49, 0x8B, 0xBC, 0x27]);
        expected[4..8].copy_from_slice(&boot_abi::OFF_NAMESPACE_CAP.to_le_bytes());
        expected[8..10].copy_from_slice(&[0x66, 0x90]);
        expected[10] = 0x48;
        expected[11] = 0xBE;
        expected[12..20].copy_from_slice(&NS_ROOT_RIGHTS_BITS.to_le_bytes());
        expected[20] = 0x48;
        expected[21] = 0xB8;
        expected[22..30].copy_from_slice(&SYS_CAP_DERIVE.to_le_bytes());
        expected[30..32].copy_from_slice(&[0xCD, 0x80]);
        let derive_at = code
            .windows(expected.len())
            .position(|window| window == expected)
            .expect("setup path must derive a namespace copy");
        let setup_tag = SERVICE_SETUP_TAG.to_le_bytes();
        let setup_at = code
            .windows(10)
            .position(|window| window[0] == 0x48 && window[1] == 0xBA && window[2..] == setup_tag)
            .expect("setup message");
        assert!(derive_at < setup_at);
        assert!(
            code[derive_at..setup_at + 40]
                .windows(3)
                .any(|window| window == [0x49, 0x89, 0xC0]),
            "setup message must send the derived handle (mov r8, rax)"
        );
    }

    #[test]
    fn smp_waits_for_destroy_without_changing_the_default_map_check() {
        let default = generate(&manifest());
        let smp = generate_smp(&manifest());
        assert_eq!(&default[..2769], &smp[..2769]);
        assert_eq!(&default[2834..], &smp[2834..]);
        let block = &smp[2769..2834];
        assert_eq!(block[11], prima_abi::syscall::SYS_RECV as u8);
        assert_eq!(block[32], prima_abi::syscall::SYS_YIELD as u8);
        assert_eq!(block[39], prima_abi::syscall::SYS_TASK_INFO as u8);
        assert_eq!(51 + block[50] as usize, block.len());
        assert_eq!(56 + block[55] as i8 as isize, 31);
    }

    #[test]
    fn generated_image_reads_boot_info_and_is_stable() {
        let code = generate(&manifest());
        assert_eq!(code.len(), USER_CODE_LEN);
        // COW prologue is still the original immediate form.
        assert_eq!(&code[0..2], &[0x48, 0xBA]);
        assert_eq!(&code[2..10], &USER_X_VA.to_le_bytes());
        // Capability loads now come from `[r15 + boot-info offset]`.
        assert_eq!(&code[222..226], &[0x49, 0x8B, 0xBC, 0x27]);
        assert_eq!(
            u32::from_le_bytes(code[226..230].try_into().unwrap()),
            boot_abi::OFF_IMAGE_CAP
        );
        for (at, receipt) in [
            (699, 168u32),
            (728, 168),
            (796, 168),
            (835, 200),
            (874, 200),
            (972, 240),
            (1153, 240),
            (1182, 240),
            (1300, 296),
            (1448, 296),
        ] {
            assert_eq!(&code[at..at + 3], &[0x48, 0x8B, 0xB9]);
            assert_eq!(&code[at + 3..at + 7], &receipt.to_le_bytes());
            assert_eq!(&code[at + 7..at + 10], &[0x90; 3]);
        }
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for byte in code {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        // 阶段 2 复核：阻塞接收者的直投见证携带 page-fault-source Capability。
        // 阶段 5 PT_LOAD/W^X：`TASK4_CODE_OFFSET` 0x100 → 0x800（避开首个服务页的 ELF
        // program header），生成码立即数改变，指纹随之更新。
        // 平台见证 0x800→0x1800，避开实际只读数据；内核拒绝与任一PT_LOAD相交。
        // Socket事务增加管理器帧：其用户栈从4页扩至8页，映射基址同步下移。
        // 7-C 配额表增大后管理器入口帧超 20 KiB：用户栈从8页扩至16页，映射基址同步下移。
        assert_eq!(hash, 0x9bfc_eb30_20b4_6783);
    }
}
