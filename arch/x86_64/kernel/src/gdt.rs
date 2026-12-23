//! 每 CPU GDT/TSS 的布局与装载；特权指令由 `prima-x86_64-ostd` 执行，字节编码可 host 单测。
//!
//! 布局说明：x86-64 下 GDT 描述符按选择子 index 寻址，字节偏移 = `index * 8`；
//! 16 字节系统描述符（TSS）占据连续两个 8 字节槽。故本模块把 `Gdt` 存为按
//! `index * 8` 对齐的字节表：槽 0=null、槽 1=内核 code、槽 2=内核 data、槽 3=TSS
//! （占槽 3..4）、槽 5=用户 data、槽 6=用户 code。`lgdt` limit 覆盖最后一个用户槽。

use prima_x86_64_ostd::sync::StaticCell;

/// 16 字节段/系统描述符（x86-64）。
#[repr(C, packed(2))]
#[derive(Clone, Copy, Default)]
pub struct Descriptor([u8; 16]);

impl Descriptor {
    const fn null() -> Self {
        Descriptor([0; 16])
    }
    const fn kernel_code() -> Self {
        Descriptor([
            0xff, 0xff, // limit low = 0xffff
            0x00, 0x00, 0x00, // base low..mid = 0
            0x9a, // access: present | DPL0 | non-system | exec-read
            0x20, // flags: L=1 (64-bit code)
            0x00, // base hi = 0
            0, 0, 0, 0, 0, 0, 0, 0, // high 8 bytes = 0
        ])
    }
    const fn kernel_data() -> Self {
        Descriptor([
            0xff, 0xff, // limit low = 0xffff
            0x00, 0x00, 0x00, // base = 0
            0x92, // access: present | DPL0 | non-system | data-rw
            0x00, // flags = 0
            0x00, // base hi = 0
            0, 0, 0, 0, 0, 0, 0, 0,
        ])
    }
    /// 用户代码段（DPL3、64 位、exec-read）。供 `iretq` 进入 CPL3。
    const fn user_code() -> Self {
        Descriptor([
            0xff, 0xff, 0x00, 0x00, 0x00, //
            0xfa, // access: present | DPL3 | non-system | exec-read
            0x20, // flags: L=1 (64-bit code)
            0x00, 0, 0, 0, 0, 0, 0, 0, 0,
        ])
    }
    /// 用户数据段（DPL3、data-rw）。
    const fn user_data() -> Self {
        Descriptor([
            0xff, 0xff, 0x00, 0x00, 0x00, //
            0xf2, // access: present | DPL3 | non-system | data-rw
            0x00, // flags = 0
            0x00, 0, 0, 0, 0, 0, 0, 0, 0,
        ])
    }
    #[cfg(test)]
    fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
    #[cfg(test)]
    fn is_zero(&self) -> bool {
        self.0.iter().all(|&b| b == 0)
    }
}

pub use prima_x86_64_ostd::entry::Tss;

/// GDT 的 x86 字节偏移常量（index * 8）。
const CODE_OFF: usize = 8; // 槽 1: index*8 = 内核 code
const DATA_OFF: usize = 16; // 槽 2: index*8 = 内核 data
const TSS_OFF: usize = 24; // 槽 3: index*8 = TSS 系统描述符（占 16 字节，覆盖槽 3..4）
/// TSS 选择子（槽 3，RPL0）；`ltr` 与 `str` 读回值。
pub const TSS_SELECTOR: u16 = TSS_OFF as u16;
/// 内核代码段选择子（槽 1，RPL0）；AP 装载本 CPU GDT 后用它重装 CS。
pub const KERNEL_CODE_SELECTOR: u16 = CODE_OFF as u16;
/// 用户数据段（槽 5，选择子 0x2b）。
pub const USER_DATA_OFF: usize = 40;
/// 用户代码段（槽 6，选择子 0x33）。
pub const USER_CODE_OFF: usize = 48;
/// 用户代码段选择子（index 6<<3 | RPL3）。
pub const USER_CS: u16 = (USER_CODE_OFF as u16) | 3;
/// 用户数据段选择子（index 5<<3 | RPL3）。
pub const USER_DS: u16 = (USER_DATA_OFF as u16) | 3;
/// `lgdt` limit：覆盖到最后一个用户描述符槽末尾减 1。
const GDT_LIMIT: u16 = (USER_CODE_OFF + 8 - 1) as u16;

/// 装配内核段、TSS 与用户段的 GDT 字节表，供 host 单测。
#[allow(clippy::result_unit_err)]
fn build_gdt_bytes(gdt: &mut Gdt, tss: &Tss) {
    gdt.bytes[0..16].copy_from_slice(&Descriptor::null().0);
    gdt.bytes[CODE_OFF..CODE_OFF + 8].copy_from_slice(&Descriptor::kernel_code().0[..8]);
    gdt.bytes[DATA_OFF..DATA_OFF + 8].copy_from_slice(&Descriptor::kernel_data().0[..8]);
    gdt.bytes[USER_DATA_OFF..USER_DATA_OFF + 8].copy_from_slice(&Descriptor::user_data().0[..8]);
    gdt.bytes[USER_CODE_OFF..USER_CODE_OFF + 8].copy_from_slice(&Descriptor::user_code().0[..8]);
    let _ = install_tss_desc(gdt, tss);
}

/// 装载当前 CPU 的 GDT/TSS 与数据段选择子。
///
/// 契约：每 CPU 初始化时调用一次，装载后不得并发改写同一 GDT/TSS；两者必须存活到内核结束。
#[allow(clippy::result_unit_err)]
fn init(gdt: &mut Gdt, tss: &Tss) -> Result<(), ()> {
    build_gdt_bytes(gdt, tss);

    prima_x86_64_ostd::arch::lgdt(gdt.bytes.as_ptr() as u64, GDT_LIMIT);

    // ltr 将槽 3 的 available TSS 描述符置为 busy。
    prima_x86_64_ostd::arch::ltr(3 * 8);

    // 保留 bootloader 的 SS shadow，仅重装 DS/ES，避免 QEMU 上 mov ss 触发 #GP/三重故障。
    prima_x86_64_ostd::arch::reload_data_segments(DATA_OFF as u16);
    Ok(())
}

#[allow(clippy::result_unit_err)]
fn install_tss_desc(gdt: &mut Gdt, tss: &Tss) -> Result<(), ()> {
    let base = tss as *const Tss as u64;
    let limit = (core::mem::size_of::<Tss>() - 1) as u16;
    let lo = limit;
    let hi_flags = (((limit as u32) >> 16) & 0x0f) as u8; // TSS 用 byte granularity（无 L），flags=0

    let mut d = [0u8; 16];
    d[0] = (lo & 0xff) as u8;
    d[1] = (lo >> 8) as u8;
    d[2] = (base & 0xff) as u8;
    d[3] = ((base >> 8) & 0xff) as u8;
    d[4] = ((base >> 16) & 0xff) as u8;
    d[5] = 0x89; // present | DPL0 | sys | 64-bit available TSS (type=0x9)
    d[6] = hi_flags;
    d[7] = ((base >> 24) & 0xff) as u8;
    // TSS 描述符 [8..12) = base[63:32]，[12..16) = reserved(0)。
    d[8] = ((base >> 32) & 0xff) as u8;
    d[9] = ((base >> 40) & 0xff) as u8;
    d[10] = ((base >> 48) & 0xff) as u8;
    d[11] = ((base >> 56) & 0xff) as u8;
    d[12..16].copy_from_slice(&[0, 0, 0, 0]);
    gdt.bytes[TSS_OFF..TSS_OFF + 16].copy_from_slice(&d);
    Ok(())
}

/// GDT 容器：按 x86 字节偏移（index*8）排布的原始字节表。
/// 容量 64 字节，覆盖槽 0..6（含双槽 TSS 与用户段）。
#[repr(align(8))]
#[derive(Clone)]
pub struct Gdt {
    bytes: [u8; 64],
}

impl Gdt {
    const fn new() -> Self {
        Gdt { bytes: [0; 64] }
    }
}

// 静态持有：每个 CPU 一份 GDT/TSS（S7-B.1 P5-3）。BSP 在 boot 早期初始化槽 0；
// AP 在自己的入口用 [`init_cpu_gdt`] 初始化各自槽位；未初始化的槽位不装载。
static GDTS: [StaticCell<Gdt>; crate::cpu::local::MAX_CPUS] =
    [const { StaticCell::new(Gdt::new()) }; crate::cpu::local::MAX_CPUS];
static TSSES: [StaticCell<Tss>; crate::cpu::local::MAX_CPUS] =
    [const { StaticCell::new(Tss::new(0)) }; crate::cpu::local::MAX_CPUS];

/// GS-2：NMI 的 IST 栈大小（单 CPU 受控探针；AP 不使用 NMI）。
#[cfg(feature = "gs-probe")]
const NMI_STACK_SIZE: usize = 16 * 1024;

/// GS-2：NMI 交付用的独立 IST 栈（与普通内核栈分离，NMI 命中任意窗口都可安全换栈）。
#[cfg(feature = "gs-probe")]
#[repr(align(16))]
struct NmiStack(#[allow(dead_code)] [u8; NMI_STACK_SIZE]);
#[cfg(feature = "gs-probe")]
static NMI_STACK: StaticCell<NmiStack> = StaticCell::new(NmiStack([0; NMI_STACK_SIZE]));

/// GS-2：IST1 栈顶（16 对齐）。
#[cfg(feature = "gs-probe")]
fn nmi_stack_top() -> u64 {
    NMI_STACK.as_ptr() as u64 + NMI_STACK_SIZE as u64
}

/// GS-2：IST1 栈区间 `[base, top)`，供探针核对 NMI handler 确实运行在该栈上。
#[cfg(feature = "gs-probe")]
pub fn nmi_stack_bounds() -> (u64, u64) {
    let base = NMI_STACK.as_ptr() as u64;
    (base, base + NMI_STACK_SIZE as u64)
}

/// 装载指定 CPU 的 GDT/TSS。索引越界确定性失败，不静默落到 BSP。
///
/// 契约：调用方正在该 CPU 上执行，且此后再无人并发写同一槽。
#[allow(clippy::result_unit_err)]
pub fn init_cpu_gdt(cpu: usize, rsp0: u64) -> Result<(), ()> {
    let Some(gdt) = GDTS.get(cpu) else {
        return Err(());
    };
    let Some(tss) = TSSES.get(cpu) else {
        return Err(());
    };
    gdt.with_mut(|gdt| {
        *gdt = Gdt::new();
        tss.with_mut(|tss| {
            *tss = Tss::new(rsp0);
            // GS-2：把 NMI 的 IST1 指向独立栈（仅在受控探针镜像）。
            #[cfg(feature = "gs-probe")]
            tss.set_ist(1, nmi_stack_top());
            init(gdt, tss)
        })
    })
}

/// 供 `main.rs` 调用：装载 BSP 的 GDT/TSS。
#[allow(clippy::result_unit_err)]
pub fn init_kernel_gdt(rsp0: u64) -> Result<(), ()> {
    init_cpu_gdt(crate::cpu::local::BSP, rsp0)
}

/// 更新指定 CPU 的 `TSS.rsp0`（CPL3→CPL0 时硬件装载的内核栈顶）。
///
/// 越界索引静默忽略，避免清理路径 panic。
pub fn set_rsp0_for(cpu: usize, rsp0: u64) {
    if let Some(tss) = TSSES.get(cpu) {
        tss.with_mut(|tss| tss.set_rsp0(rsp0));
    }
}

/// 更新 BSP 的 `TSS.rsp0`；每 CPU 调度路径使用 [`set_rsp0_for`]。
pub fn set_rsp0(rsp0: u64) {
    set_rsp0_for(crate::cpu::local::BSP, rsp0);
}

/// 指定 CPU 的 TSS 基址（越界返回 `None`）。用于证明每 CPU 的 TSS 互异。
pub fn tss_base(cpu: usize) -> Option<u64> {
    TSSES.get(cpu).map(|tss| tss.as_ptr() as u64)
}

/// 从 16 字节 TSS 描述符解出 64 位基址（纯函数，host 可测）。
fn decode_tss_base(d: &[u8; 16]) -> u64 {
    u64::from(d[2])
        | (u64::from(d[3]) << 8)
        | (u64::from(d[4]) << 16)
        | (u64::from(d[7]) << 24)
        | (u64::from(d[8]) << 32)
        | (u64::from(d[9]) << 40)
        | (u64::from(d[10]) << 48)
        | (u64::from(d[11]) << 56)
}

/// 从**本 CPU 当前装载的** GDTR 与 TR 解析 TSS 描述符基址。
///
/// 这是比只比较 `str` 选择子更强的机器证据：AP 必须真的在自己的 GDT 里把 TSS
/// 描述符指向本槽。仅在 CPL0、GDT 已装载且可读时调用。
pub fn loaded_tss_base() -> Option<u64> {
    let (gdt_base, limit) = prima_x86_64_ostd::arch::sgdt();
    let selector = prima_x86_64_ostd::arch::task_register();
    if selector == 0 {
        return None;
    }
    let offset = u64::from(selector & 0xfff8);
    if offset.checked_add(16)? > u64::from(limit) + 1 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = prima_x86_64_ostd::mm::read_u8(gdt_base + offset + index as u64);
    }
    Some(decode_tss_base(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn descriptor_is_16_bytes() {
        assert_eq!(size_of::<Descriptor>(), 16);
    }

    #[test]
    fn tss_is_104_bytes() {
        assert_eq!(size_of::<Tss>(), 104);
    }

    #[test]
    fn code_descriptor_layout() {
        let d = Descriptor::kernel_code();
        let b = d.as_bytes();
        assert_eq!(b[5], 0x9a);
        assert_eq!(b[6], 0x20);
        assert!(b[7..16].iter().all(|&x| x == 0));
    }

    #[test]
    fn data_descriptor_layout() {
        let d = Descriptor::kernel_data();
        let b = d.as_bytes();
        assert_eq!(b[5], 0x92);
        assert_eq!(b[6], 0x00);
    }

    #[test]
    fn null_descriptor_is_zero() {
        assert!(Descriptor::null().is_zero());
    }

    #[test]
    fn tss_rsp0_offset_is_4() {
        let t = Tss::new(0x1234_5678);
        let bytes = prima_x86_64_ostd::mm::bytes_of(&t);
        assert_eq!(&bytes[4..12], &0x1234_5678u64.to_le_bytes());
    }

    // 回归：GDT 槽步长必须为 8 字节；误用 16 字节会使 ltr 触发 #GP(0x18)。

    #[test]
    fn gdt_layout_code_slot() {
        // 槽 1（index*8=8..16）：access=0x9a、flags 0x20（L=1）。
        let mut g = Gdt::new();
        build_gdt_bytes(&mut g, &Tss::new(0));
        assert_eq!(g.bytes[CODE_OFF + 5], 0x9a);
        assert_eq!(g.bytes[CODE_OFF + 6], 0x20);
    }

    #[test]
    fn gdt_layout_data_slot() {
        // 槽 2（index*8=16..24）：access=0x92。
        let mut g = Gdt::new();
        build_gdt_bytes(&mut g, &Tss::new(0));
        assert_eq!(g.bytes[DATA_OFF + 5], 0x92);
    }

    #[test]
    fn gdt_layout_tss_slot() {
        // 槽 3（index*8=24..39）：16 字节系统描述符。
        // access=0x89、limit 低字节 0x67（size 104 - 1）、高槽 13..15 为 0。
        let mut g = Gdt::new();
        build_gdt_bytes(&mut g, &Tss::new(0));
        assert_eq!(g.bytes[TSS_OFF + 5], 0x89);
        assert_eq!(g.bytes[TSS_OFF], 0x67);
        assert_eq!(g.bytes[TSS_OFF + 13], 0);
        assert_eq!(g.bytes[TSS_OFF + 14], 0);
        assert_eq!(g.bytes[TSS_OFF + 15], 0);
    }

    #[test]
    fn user_descriptor_layout() {
        assert_eq!(Descriptor::user_code().as_bytes()[5], 0xfa); // DPL3 exec-read
        assert_eq!(Descriptor::user_code().as_bytes()[6], 0x20); // L=1
        assert_eq!(Descriptor::user_data().as_bytes()[5], 0xf2); // DPL3 data-rw
        assert_eq!(Descriptor::user_data().as_bytes()[6], 0x00);
    }

    #[test]
    fn gdt_layout_user_slots() {
        let mut g = Gdt::new();
        build_gdt_bytes(&mut g, &Tss::new(0));
        assert_eq!(g.bytes[USER_DATA_OFF + 5], 0xf2);
        assert_eq!(g.bytes[USER_CODE_OFF + 5], 0xfa);
        assert_eq!(g.bytes[USER_CODE_OFF + 6], 0x20);
    }

    #[test]
    fn user_selectors_are_slot_offset_plus_rpl3() {
        assert_eq!(USER_DS, 0x2b); // 槽 5 (0x28) | RPL3
        assert_eq!(USER_CS, 0x33); // 槽 6 (0x30) | RPL3
    }

    #[test]
    fn gdt_capacity_covers_user_code_slot() {
        // 用户代码槽末尾在 56，必须落在 64 字节容量内。
        const { assert!(USER_CODE_OFF + 8 <= 64) };
    }

    #[test]
    fn gdt_gdtr_limit_covers_user_descriptors() {
        // limit = 最后一个用户槽末尾 - 1 = 55，且不越过字节表容量。
        let mut g = Gdt::new();
        build_gdt_bytes(&mut g, &Tss::new(0));
        assert_eq!(GDT_LIMIT, 55);
        assert!((GDT_LIMIT as usize) < 64);
        assert!(GDT_LIMIT as usize >= USER_CODE_OFF + 7);
        // TSS 与用户数据槽不重叠（TSS 覆盖 24..40）。
        assert_eq!(TSS_OFF + 16, USER_DATA_OFF);
    }

    #[test]
    fn tss_desc_upper_base_bytes() {
        // 回归：高半基址应从 base >> 32 开始编码，不能从 base >> 24 开始。
        let real = Tss::new(0);
        let mut g = Gdt::new();
        build_gdt_bytes(&mut g, &real);
        let real_base = core::ptr::addr_of!(real) as u64;
        let expected_base = real_base.to_le_bytes();
        let d = &g.bytes[TSS_OFF..TSS_OFF + 16];
        // 低 32 位基址分散在 d[2..5) 与 d[7]。
        assert_eq!(d[2], expected_base[0]);
        assert_eq!(d[3], expected_base[1]);
        assert_eq!(d[4], expected_base[2]);
        assert_eq!(d[7], expected_base[3]);
        // 高 8 字节：字节 [8..12) = base[63:32]，字节 [12..16) = reserved(0)。
        assert_eq!(&d[8..12], &expected_base[4..8]);
        assert_eq!(&d[12..16], &[0, 0, 0, 0]);
    }

    /// P5-3：每 CPU 一份 TSS，描述符基址必须指向本槽且互不相同。
    #[test]
    fn per_cpu_tss_bases_are_distinct_and_descriptors_match() {
        let mut bases = [0u64; crate::cpu::local::MAX_CPUS];
        for (cpu, slot) in bases.iter_mut().enumerate() {
            let base = tss_base(cpu).expect("cpu slot exists");
            assert_ne!(base, 0);
            *slot = base;
            TSSES[cpu].with(|tss| {
                let mut g = Gdt::new();
                build_gdt_bytes(&mut g, tss);
                let d: [u8; 16] = g.bytes[TSS_OFF..TSS_OFF + 16]
                    .try_into()
                    .expect("TSS descriptor is 16 bytes");
                assert_eq!(decode_tss_base(&d), tss as *const Tss as u64);
            });
        }
        for i in 0..bases.len() {
            for j in 0..i {
                assert_ne!(bases[i], bases[j], "CPU {i} 与 {j} 共享 TSS");
            }
        }
    }
}
