#![no_std]
#![forbid(unsafe_code)]

/// Lower three levels for 4 KiB pages with 512 descriptors per table.
/// The caller checks address validity and owns the root and any upper levels.
pub const fn page_indices_4k(va: u64) -> [usize; 3] {
    [
        ((va >> 30) & 511) as usize,
        ((va >> 21) & 511) as usize,
        ((va >> 12) & 511) as usize,
    ]
}

#[test]
fn page_offsets_and_upper_levels_do_not_change_indices() {
    assert_eq!(
        page_indices_4k((1 << 39) | (7 << 30) | (2 << 21) | 8191),
        [7, 2, 1]
    );
    assert_eq!(page_indices_4k(u64::MAX), [511; 3]);
}

pub mod time;

/// Install a page-table root on the current CPU only. The caller holds the
/// address space live and keeps interrupts masked through publication of the
/// active task. The backend must preserve kernel mappings and complete local
/// invalidation before returning. Remote acknowledgements remain separate.
pub trait LocalAddressSpace {
    fn install(root: PageRoot);
}

/// Physical address of a 4 KiB page table. The owner checks mapping lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRoot(u64);
impl PageRoot {
    pub const fn new(address: u64) -> Option<Self> {
        if address.is_multiple_of(4096) && address != 0 {
            Some(Self(address))
        } else {
            None
        }
    }
    pub const fn address(self) -> u64 {
        self.0
    }
}

pub fn activate<B: LocalAddressSpace>(address: u64) {
    B::install(PageRoot::new(address).expect("invalid task page root"));
}

#[test]
fn only_aligned_nonzero_roots_reach_the_backend() {
    struct Mock;
    impl LocalAddressSpace for Mock {
        fn install(root: PageRoot) {
            assert_eq!(root.address(), 0x4000);
        }
    }
    assert_eq!(PageRoot::new(0), None);
    assert_eq!(PageRoot::new(4097), None);
    activate::<Mock>(0x4000);
}
