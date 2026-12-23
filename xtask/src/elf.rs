//! Verify platform identity before packaging or booting an ELF image.
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug)]
#[repr(u16)]
pub enum Machine {
    X86_64 = 62,
    Aarch64 = 183,
}

pub fn validate(path: &Path, machine: Machine) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if executable_entry(&bytes, machine) {
        Ok(())
    } else {
        Err(format!(
            "invalid {machine:?} ELF64 image or executable entry: {}",
            path.display()
        ))
    }
}

fn executable_entry(bytes: &[u8], machine: Machine) -> bool {
    if bytes.len() < 64
        || &bytes[..7] != b"\x7fELF\x02\x01\x01"
        || bytes[18..20] != (machine as u16).to_le_bytes()
        || bytes[54..56] != 56u16.to_le_bytes()
    {
        return false;
    }
    let word = |at| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    let entry = word(24);
    let offset = word(32) as usize;
    let count = u16::from_le_bytes([bytes[56], bytes[57]]) as usize;
    if count > bytes.len().saturating_sub(offset) / 56 {
        return false;
    }
    (0..count).any(|i| {
        let at = offset + i * 56;
        let size = word(at + 32);
        bytes[at..at + 4] == 1u32.to_le_bytes()
            && bytes[at + 4] & 1 != 0
            && size <= word(at + 40)
            && word(at + 8)
                .checked_add(size)
                .is_some_and(|end| end <= bytes.len() as u64)
            && entry
                .checked_sub(word(at + 16))
                .is_some_and(|delta| delta < size)
    })
}

#[test]
fn rejects_foreign_truncated_and_non_executable_images() {
    let mut elf = [0u8; 120];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf[18] = 183;
    elf[32] = 64;
    elf[54] = 56;
    elf[56] = 1;
    elf[64] = 1;
    elf[68] = 5;
    elf[96] = 120;
    elf[104] = 120;
    assert!(executable_entry(&elf, Machine::Aarch64));
    assert!(!executable_entry(&elf, Machine::X86_64));
    assert!(!executable_entry(&elf[..119], Machine::Aarch64));
    elf[68] = 4;
    assert!(!executable_entry(&elf, Machine::Aarch64));
    elf[32..40].fill(255);
    assert!(!executable_entry(&elf, Machine::Aarch64));
}
