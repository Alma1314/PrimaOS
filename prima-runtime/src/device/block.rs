//! Shared block protocol and partition validation.
use crate::Rights;
pub const CONNECT: u64 = 0xBD10_0000_0000_0000;
pub const ATTACH: u64 = 0xBD11_0000_0000_0000;
pub const REQUEST: u64 = 0xBD12_0000_0000_0000;
pub const CLIENT_VA: u64 = 0x0000_0d40_0000_0000;
pub const SERVER_VA: u64 = 0x0000_0e50_0000_0000;
pub const CONTROL: u64 = 4096;
pub const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
pub const READ: u32 = 1;
pub const WRITE: u32 = 2;
pub const FLUSH: u32 = 3;
pub const SIZE: u32 = 4;
pub const BLOCK_BYTES: usize = 4096;
/// Validation shared with the server; blocks are 4 KiB, capacity is in bytes.
pub fn valid_request(op: u32, block: u64, capacity: u64, read_only: bool) -> bool {
    match op {
        READ | WRITE => {
            !(op == WRITE && read_only)
                && block
                    .checked_add(1)
                    .and_then(|n| n.checked_mul(BLOCK_BYTES as u64))
                    .is_some_and(|end| end <= capacity)
        }
        FLUSH => !read_only && block == 0,
        SIZE => block == 0,
        _ => false,
    }
}

/// MBR partition type used by 7-F system disks for the RedoxFS root partition.
pub const ROOT_PARTITION_TYPE: u8 = 0xda;

/// Parse an MBR sector and return the first partition of `partition_type` as
/// `(start_lba, capacity_bytes)`. Rejects missing signatures, zero fields and
/// capacities that are not a multiple of the 4 KiB filesystem block.
pub fn parse_mbr_partition(bytes: &[u8], partition_type: u8) -> Option<(u64, u64)> {
    if bytes.len() < 512 || bytes[510] != 0x55 || bytes[511] != 0xaa {
        return None;
    }
    for index in 0..4 {
        let entry = &bytes[446 + index * 16..446 + index * 16 + 16];
        if entry[4] != partition_type {
            continue;
        }
        let start = u32::from_le_bytes(entry[8..12].try_into().expect("4 bytes"));
        let sectors = u32::from_le_bytes(entry[12..16].try_into().expect("4 bytes"));
        if start == 0 || sectors == 0 {
            continue;
        }
        let capacity = u64::from(sectors) * 512;
        if capacity < BLOCK_BYTES as u64 || !capacity.is_multiple_of(BLOCK_BYTES as u64) {
            continue;
        }
        return Some((u64::from(start), capacity));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mbr_partition_parser_selects_root_partition_and_rejects_bad_geometry() {
        let mut sector = [0u8; BLOCK_BYTES];
        sector[510] = 0x55;
        sector[511] = 0xaa;
        // slot 0: unrelated type; slot 2: Prima root partition at LBA 14336 (32768 sectors).
        sector[446 + 4] = 0x20;
        let entry = &mut sector[446 + 2 * 16..446 + 2 * 16 + 16];
        entry[4] = ROOT_PARTITION_TYPE;
        entry[8..12].copy_from_slice(&14336u32.to_le_bytes());
        entry[12..16].copy_from_slice(&32768u32.to_le_bytes());
        assert_eq!(
            parse_mbr_partition(&sector, ROOT_PARTITION_TYPE),
            Some((14336, 16 * 1024 * 1024))
        );
        assert_eq!(parse_mbr_partition(&sector, 0x7f), None);
        sector[511] = 0;
        assert_eq!(parse_mbr_partition(&sector, ROOT_PARTITION_TYPE), None);
        let mut short = [0u8; 512];
        short[510] = 0x55;
        short[511] = 0xaa;
        let entry = &mut short[446..462];
        entry[4] = ROOT_PARTITION_TYPE;
        entry[8..12].copy_from_slice(&1u32.to_le_bytes());
        entry[12..16].copy_from_slice(&3u32.to_le_bytes()); // < 4096 bytes
        assert_eq!(parse_mbr_partition(&short, ROOT_PARTITION_TYPE), None);
    }

    #[test]
    fn block_admission_rejects_unknown_readonly_overflow_and_cross_capacity() {
        assert!(valid_request(READ, 0, 4096, true));
        assert!(!valid_request(WRITE, 0, 4096, true));
        assert!(!valid_request(FLUSH, 0, 4096, true));
        assert!(!valid_request(READ, 1, 4096, false));
        assert!(!valid_request(READ, u64::MAX, u64::MAX, false));
        assert!(!valid_request(99, 0, 4096, false));
        assert!(!valid_request(FLUSH, 1, 4096, false));
    }
}
