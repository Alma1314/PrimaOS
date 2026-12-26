//! 7-E bounded dynamic-linking contract (Linux side).
//!
//! The pure parser and whitelist checks are host-testable. Linux-probe
//! builds additionally embed the frozen fixture ELFs and the guest
//! interpreter; the Linux personality only launches those artifacts for the
//! explicit whitelisted path.

/// The single authorized dynamic program path for the frozen 7-E fixture.
pub const LINUX_DYNAMIC_PATH: &[u8] = b"/dyn/dhello";
/// Frozen interpreter path that every authorized dynamic ELF must declare.
pub const LINUX_INTERP: &[u8] = b"/lib/prima-ld.so";
/// Only dependency name allowed for the main executable's `DT_NEEDED`.
pub const LINUX_DEPENDENCY: &[u8] = b"libdyn.so";

#[cfg(feature = "linux-probe")]
pub const LINUX_LOADER: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/dyn/dyn-linux-loader.elf"));
#[cfg(feature = "linux-probe")]
pub const LINUX_HARNESS: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/dyn/dyn-linux-harness.elf"));
#[cfg(feature = "linux-probe")]
pub const LINUX_APP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dyn/linux-dynapp.elf"));
#[cfg(feature = "linux-probe")]
pub const LINUX_LIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dyn/linux-libdyn.so"));
// Artifact dependency builds may compile the service binaries without the
// probe feature; the entry module still names these constants. Empty
// placeholders keep that build valid; only probe binaries carry artifacts.
#[cfg(not(feature = "linux-probe"))]
pub const LINUX_LOADER: &[u8] = &[];
#[cfg(not(feature = "linux-probe"))]
pub const LINUX_HARNESS: &[u8] = &[];
#[cfg(not(feature = "linux-probe"))]
pub const LINUX_APP: &[u8] = &[];
#[cfg(not(feature = "linux-probe"))]
pub const LINUX_LIB: &[u8] = &[];

/// Errors for the bounded dynamic-image parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynamicError {
    Truncated,
    BadMagic,
    NotElf64Le,
    NotDynamic,
    NotX86_64,
    BadProgramHeaders,
    MissingInterp,
    WrongInterp,
    UnlistedDependency,
    BadDynamic,
}

/// A parsed executable's checked 7-E fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicImage {
    pub entry: u64,
    pub phdr: u64,
    pub phent: u16,
    pub phnum: u16,
}

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const DT_NEEDED: u64 = 1;
const DT_NULL: u64 = 0;

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

/// Validate the bounded dynamic-executable contract: x86_64 ET_DYN, a frozen
/// PT_INTERP path, and one DT_NEEDED name inside the supplied whitelist.
/// PT_DYNAMIC string offsets are read from the first PT_LOAD mapping bounds.
pub fn validate_main(
    image: &[u8],
    wanted_interp: &[u8],
    allowed_deps: &[&[u8]],
) -> core::result::Result<DynamicImage, DynamicError> {
    if image.len() < 64 {
        return Err(DynamicError::Truncated);
    }
    if image.get(0..4) != Some(b"\x7fELF") {
        return Err(DynamicError::BadMagic);
    }
    if image[4] != 2 || image[5] != 1 {
        return Err(DynamicError::NotElf64Le);
    }
    if u16_at(image, 16) != Some(3) {
        return Err(DynamicError::NotDynamic);
    }
    if u16_at(image, 18) != Some(62) {
        return Err(DynamicError::NotX86_64);
    }
    let entry = u64_at(image, 24).ok_or(DynamicError::Truncated)?;
    let phdr = u64_at(image, 32).ok_or(DynamicError::Truncated)?;
    let phent = u16_at(image, 54).ok_or(DynamicError::Truncated)?;
    let phnum = u16_at(image, 56).ok_or(DynamicError::Truncated)?;
    if phent != 56 || phnum == 0 || phnum > 32 || entry == 0 {
        return Err(DynamicError::BadProgramHeaders);
    }
    let ph_end = phdr
        .checked_add(u64::from(phnum) * 56)
        .ok_or(DynamicError::BadProgramHeaders)?;
    if ph_end > image.len() as u64 {
        return Err(DynamicError::Truncated);
    }
    let mut interp: Option<&[u8]> = None;
    let mut dynamic: Option<(u64, u64, u64)> = None;
    let mut load_map = [(0u64, 0u64, 0u64); 8];
    let mut executable_entry = false;
    let mut loads = 0usize;
    for index in 0..usize::from(phnum) {
        let at = phdr as usize + index * 56;
        let kind = u32_at(image, at).ok_or(DynamicError::Truncated)?;
        let offset = u64_at(image, at + 8).ok_or(DynamicError::Truncated)?;
        let filesz = u64_at(image, at + 32).ok_or(DynamicError::Truncated)?;
        let memsz = u64_at(image, at + 40).ok_or(DynamicError::Truncated)?;
        let offset_end = offset.checked_add(filesz).ok_or(DynamicError::Truncated)?;
        if offset_end > image.len() as u64 {
            return Err(DynamicError::Truncated);
        }
        match kind {
            PT_LOAD => {
                let flags = u32_at(image, at + 4).ok_or(DynamicError::Truncated)?;
                let va = u64_at(image, at + 16).ok_or(DynamicError::Truncated)?;
                executable_entry |= flags & 1 != 0 && entry >= va && entry - va < filesz;
                if filesz > memsz || flags & 3 == 3 || loads == load_map.len() {
                    return Err(DynamicError::BadProgramHeaders);
                }
                load_map[loads] = (va, offset, filesz);
                loads += 1;
            }
            PT_INTERP => {
                let bytes = image
                    .get(offset as usize..offset_end as usize)
                    .ok_or(DynamicError::Truncated)?;
                if interp.is_some() || bytes.last() != Some(&0) || bytes.len() < 2 {
                    return Err(DynamicError::MissingInterp);
                }
                interp = Some(&bytes[..bytes.len() - 1]);
            }
            PT_DYNAMIC => {
                if dynamic.is_some() || filesz == 0 || filesz % 16 != 0 || filesz > 0x10000 {
                    return Err(DynamicError::BadDynamic);
                }
                dynamic = Some((
                    offset,
                    filesz,
                    u64_at(image, at + 16).ok_or(DynamicError::Truncated)?,
                ));
            }
            _ => {}
        }
    }
    if !executable_entry {
        return Err(DynamicError::BadProgramHeaders);
    }
    let interp = interp.ok_or(DynamicError::MissingInterp)?;
    if interp != wanted_interp {
        return Err(DynamicError::WrongInterp);
    }
    let (dyn_off, dyn_size, dyn_va) = dynamic.ok_or(DynamicError::BadDynamic)?;
    let file_offset = |va: u64, len: u64| -> Option<u64> {
        load_map[..loads]
            .iter()
            .find_map(|&(vaddr, offset, filesz)| {
                let rel = va.checked_sub(vaddr)?;
                (rel.checked_add(len)? <= filesz).then(|| offset + rel)
            })
    };
    // Validate the same bytes the guest will read through its PT_LOAD mapping.
    if file_offset(dyn_va, dyn_size) != Some(dyn_off) {
        return Err(DynamicError::BadDynamic);
    }
    let (mut strtab, mut strsz, mut needed) = (None, None, None);
    let mut terminated = false;
    for at in (dyn_off..dyn_off + dyn_size).step_by(16) {
        let tag = u64_at(image, at as usize).ok_or(DynamicError::Truncated)?;
        let slot = match tag {
            DT_NULL => {
                terminated = true;
                break;
            }
            5 => &mut strtab,
            10 => &mut strsz,
            DT_NEEDED => &mut needed,
            _ => continue,
        };
        let val = u64_at(image, at as usize + 8).ok_or(DynamicError::Truncated)?;
        if slot.replace(val).is_some() {
            return Err(DynamicError::BadDynamic);
        }
    }
    let (Some(va), Some(size), Some(name)) = (strtab, strsz, needed) else {
        return Err(DynamicError::BadDynamic);
    };
    if !terminated || name >= size {
        return Err(DynamicError::BadDynamic);
    }
    let start = file_offset(va, size).ok_or(DynamicError::BadDynamic)?;
    let rest = &image[(start + name) as usize..(start + size) as usize];
    let len = rest
        .iter()
        .position(|byte| *byte == 0)
        .ok_or(DynamicError::BadDynamic)?;
    if !allowed_deps.contains(&&rest[..len]) {
        return Err(DynamicError::UnlistedDependency);
    }
    Ok(DynamicImage {
        entry,
        phdr,
        phent,
        phnum,
    })
}

/// Resolve an exec path against the 7-E Linux whitelist. Only the single
/// frozen dynamic path is authorized; any other path keeps ENOENT semantics.
pub fn authorize_exec(path: &[u8]) -> core::result::Result<(), i64> {
    if path == LINUX_DYNAMIC_PATH {
        Ok(())
    } else {
        Err(-2)
    }
}

/// 装载/镜像切换后 Store 请求恢复的有界重试次数。
pub const MAX_LOAD_RECOVERY_RETRIES: u8 = 1;

/// 仅服务死亡/请求恢复导致的显式错误（EIO=-5、EAGAIN=-11）允许有界重试；
/// 白名单、ELF 格式与权限错误一律不重试，且总尝试次数不超过
/// [`MAX_LOAD_RECOVERY_RETRIES`]。
pub const fn should_retry_load(error: i64, attempts: u8) -> bool {
    attempts < MAX_LOAD_RECOVERY_RETRIES && matches!(error, -5 | -11)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_with(interp: &[u8], needed: &[u8]) -> [u8; 0x400] {
        let mut image = [0u8; 0x400];
        image[0..4].copy_from_slice(b"\x7fELF");
        image[4] = 2;
        image[5] = 1;
        image[6] = 1;
        image[16..18].copy_from_slice(&3u16.to_le_bytes());
        image[18..20].copy_from_slice(&62u16.to_le_bytes());
        image[24..32].copy_from_slice(&0x380u64.to_le_bytes());
        image[32..40].copy_from_slice(&64u64.to_le_bytes());
        image[54..56].copy_from_slice(&56u16.to_le_bytes());
        image[56..58].copy_from_slice(&4u16.to_le_bytes());
        // phdr 0: PT_LOAD at 0, covers the file.
        image[64..68].copy_from_slice(&PT_LOAD.to_le_bytes());
        image[68..72].copy_from_slice(&5u32.to_le_bytes());
        image[64 + 8..64 + 16].copy_from_slice(&0u64.to_le_bytes());
        image[64 + 16..64 + 24].copy_from_slice(&0u64.to_le_bytes());
        image[64 + 32..64 + 40].copy_from_slice(&0x400u64.to_le_bytes());
        image[64 + 40..64 + 48].copy_from_slice(&0x400u64.to_le_bytes());
        // phdr 1: PT_INTERP at 0x100.
        let interp_off = 0x200usize;
        image[interp_off..interp_off + interp.len()].copy_from_slice(interp);
        image[interp_off + interp.len()] = 0;
        let ph1 = 64 + 56;
        image[ph1..ph1 + 4].copy_from_slice(&PT_INTERP.to_le_bytes());
        image[ph1 + 8..ph1 + 16].copy_from_slice(&(interp_off as u64).to_le_bytes());
        image[ph1 + 32..ph1 + 40].copy_from_slice(&((interp.len() + 1) as u64).to_le_bytes());
        image[ph1 + 40..ph1 + 48].copy_from_slice(&((interp.len() + 1) as u64).to_le_bytes());
        // phdr 2: PT_DYNAMIC at 0x240 (program headers end at 0x120).
        let dyn_off = 0x240usize;
        let strtab_va = 0x300u64;
        let name_at = 4usize;
        image[strtab_va as usize + name_at..strtab_va as usize + name_at + needed.len()]
            .copy_from_slice(needed);
        // Entry 0: DT_STRTAB, Entry 1: DT_NEEDED, Entry 2: DT_STRSZ, Entry 3: DT_NULL.
        let entries = [
            (5u64, strtab_va),
            (DT_NEEDED, name_at as u64),
            (10, 64),
            (DT_NULL, 0),
        ];
        for (i, (tag, val)) in entries.into_iter().enumerate() {
            let at = dyn_off + i * 16;
            image[at..at + 8].copy_from_slice(&tag.to_le_bytes());
            image[at + 8..at + 16].copy_from_slice(&val.to_le_bytes());
        }
        let ph2 = 64 + 112;
        image[ph2..ph2 + 4].copy_from_slice(&PT_DYNAMIC.to_le_bytes());
        image[ph2 + 8..ph2 + 16].copy_from_slice(&(dyn_off as u64).to_le_bytes());
        image[ph2 + 16..ph2 + 24].copy_from_slice(&(dyn_off as u64).to_le_bytes());
        image[ph2 + 32..ph2 + 40].copy_from_slice(&64u64.to_le_bytes());
        image[ph2 + 40..ph2 + 48].copy_from_slice(&64u64.to_le_bytes());
        image
    }

    const INTERP: &[u8] = b"/lib/prima-ld.so";
    const DEPS: [&[u8]; 1] = [b"libdyn.so"];

    #[test]
    fn load_recovery_retry_is_bounded_and_never_retries_whitelist_errors() {
        assert!(should_retry_load(-5, 0));
        assert!(should_retry_load(-11, 0));
        assert!(!should_retry_load(-5, MAX_LOAD_RECOVERY_RETRIES));
        for error in [-2, -8, -13, -22, 0] {
            assert!(!should_retry_load(error, 0), "error {error} must not retry");
        }
    }

    #[test]
    fn accepts_contract_matching_dynamic_elf_and_reports_header_fields() {
        let image = fixture_with(INTERP, b"libdyn.so");
        let parsed = validate_main(&image, INTERP, &DEPS).unwrap();
        assert_eq!(
            (parsed.entry, parsed.phdr, parsed.phent, parsed.phnum),
            (0x380, 64, 56, 4)
        );
    }

    #[test]
    fn rejects_non_code_entry_writable_code_and_ambiguous_headers() {
        for (at, value) in [
            (68, 4u32),
            (68, 7),
            (24, 0x400),
            (232, PT_INTERP),
            (232, PT_DYNAMIC),
            (0x250, 0),
            (0x260, 1),
            (0x268, 6),
            (0x270, 1),
            (192, 0x280),
        ] {
            let mut image = fixture_with(INTERP, b"libdyn.so");
            image[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert!(validate_main(&image, INTERP, &DEPS).is_err());
        }
    }

    #[test]
    fn rejects_wrong_interpreter_unlisted_dependency_and_malformed_headers() {
        let wrong = fixture_with(b"/lib/other.so", b"libdyn.so");
        assert_eq!(
            validate_main(&wrong, INTERP, &DEPS),
            Err(DynamicError::WrongInterp)
        );
        let unlisted = fixture_with(INTERP, b"libevil.so");
        assert_eq!(
            validate_main(&unlisted, INTERP, &DEPS),
            Err(DynamicError::UnlistedDependency)
        );
        let mut bad = fixture_with(INTERP, b"libdyn.so");
        bad[4] = 1;
        assert_eq!(
            validate_main(&bad, INTERP, &DEPS),
            Err(DynamicError::NotElf64Le)
        );
        let trunc = fixture_with(INTERP, b"libdyn.so");
        assert_eq!(
            validate_main(&trunc[..32], INTERP, &DEPS),
            Err(DynamicError::Truncated)
        );
        let mut type_bad = fixture_with(INTERP, b"libdyn.so");
        type_bad[16] = 2; // ET_EXEC
        assert_eq!(
            validate_main(&type_bad, INTERP, &DEPS),
            Err(DynamicError::NotDynamic)
        );
    }

    #[cfg(feature = "linux-probe")]
    #[test]
    fn embedded_linux_fixture_and_interpreter_match_the_frozen_contract() {
        let parsed = validate_main(LINUX_APP, LINUX_INTERP, &[LINUX_DEPENDENCY]).unwrap();
        assert_eq!(parsed.entry & 0xfff, 0x370);
        assert_eq!(
            validate_main(LINUX_LIB, LINUX_INTERP, &[]),
            Err(DynamicError::BadProgramHeaders)
        );
        assert!(LINUX_LOADER.len() > 64 && &LINUX_LOADER[..4] == b"\x7fELF");
        assert!(LINUX_HARNESS.len() > 64 && LINUX_HARNESS[4] == 2);
        assert!(LINUX_LIB.len() > 64 && &LINUX_LIB[..4] == b"\x7fELF");
    }

    #[test]
    fn exec_whitelist_only_authorizes_the_frozen_path() {
        assert_eq!(authorize_exec(b"/dyn/dhello"), Ok(()));
        assert_eq!(authorize_exec(b"/dyn/unlisted"), Err(-2));
        assert_eq!(authorize_exec(b"/busybox"), Err(-2));
        assert_eq!(authorize_exec(b"/dyn/dhello/.."), Err(-2));
    }
}
