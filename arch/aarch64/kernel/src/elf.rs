//! 极小 ELF64 解析器：只接受 AArch64、ET_EXEC、最多 4 个 PT_LOAD 探针段。

use prima_aarch64_abi::{USER_BASE, USER_END};

pub const MAX_LOAD_SEGMENTS: usize = 4;

#[derive(Clone, Copy)]
pub struct LoadSegment {
    pub vaddr: u64,
    pub offset: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub flags: u32,
}

#[derive(Clone, Copy)]
pub struct ProbeImage {
    pub entry: u64,
    pub segments: [LoadSegment; MAX_LOAD_SEGMENTS],
    pub segment_count: usize,
}

static PROBE_BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/probe.bin"));

fn rd16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn rd32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn rd64(bytes: &[u8], offset: usize) -> Option<u64> {
    let slice = bytes.get(offset..offset + 8)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

pub fn probe_blob() -> &'static [u8] {
    PROBE_BLOB
}

pub fn parse_probe() -> Option<ProbeImage> {
    let bytes = PROBE_BLOB;
    if bytes.len() < 64 || bytes.get(0..4)? != b"\x7fELF" {
        return None;
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return None;
    }
    if rd16(bytes, 18)? != 183 {
        return None;
    }
    let entry = rd64(bytes, 24)?;
    let phoff = rd64(bytes, 32)? as usize;
    let phentsize = rd16(bytes, 54)? as usize;
    let phnum = rd16(bytes, 56)? as usize;
    if phentsize < 56 || phnum > 8 {
        return None;
    }
    let mut image = ProbeImage {
        entry,
        segments: [LoadSegment {
            vaddr: 0,
            offset: 0,
            filesz: 0,
            memsz: 0,
            flags: 0,
        }; MAX_LOAD_SEGMENTS],
        segment_count: 0,
    };
    for index in 0..phnum {
        let base = phoff.checked_add(index.checked_mul(phentsize)?)?;
        let p_type = rd32(bytes, base)?;
        if p_type != 1 {
            continue;
        }
        if image.segment_count >= MAX_LOAD_SEGMENTS {
            return None;
        }
        let flags = rd32(bytes, base + 4)?;
        let offset = rd64(bytes, base + 8)?;
        let vaddr = rd64(bytes, base + 16)?;
        let filesz = rd64(bytes, base + 32)?;
        let memsz = rd64(bytes, base + 40)?;
        if filesz > memsz || memsz == 0 {
            return None;
        }
        let end = vaddr.checked_add(memsz)?;
        let file_end = offset.checked_add(filesz)?;
        if vaddr < USER_BASE || end > USER_END {
            return None;
        }
        if file_end as usize > bytes.len() {
            return None;
        }
        image.segments[image.segment_count] = LoadSegment {
            vaddr,
            offset,
            filesz,
            memsz,
            flags,
        };
        image.segment_count += 1;
    }
    if image.segment_count == 0 {
        return None;
    }
    Some(image)
}
