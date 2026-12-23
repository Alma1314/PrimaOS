//! Shared frame limits and DMA buffer geometry.
pub const NET_HEADER_LEN: usize = 12;
pub const MAX_FRAME: usize = 1514;
/// Two buffers per 4096-byte page: 12-byte header + frame data.
pub const BUFFER_PAGE_BYTES: usize = 4096;
pub const BUFFER_STRIDE: usize = BUFFER_PAGE_BYTES / 2;
pub const MAX_RX_BUFFERS: usize = 4;
pub const MAX_TX_BUFFERS: usize = 4;
/// A transmitted/received Ethernet frame is accepted when it fits one buffer.
pub fn valid_frame_len(len: usize) -> bool {
    (14..=MAX_FRAME).contains(&len)
}

/// Fixed buffer slot base inside the registered DMA pages.
pub fn buffer_offset(slot: usize) -> u64 {
    (slot / 2) as u64 * BUFFER_PAGE_BYTES as u64 + (slot % 2) as u64 * BUFFER_STRIDE as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_length_and_slot_offsets_are_bounded() {
        assert!(!valid_frame_len(0));
        assert!(!valid_frame_len(13));
        assert!(valid_frame_len(14));
        assert!(valid_frame_len(60));
        assert!(valid_frame_len(MAX_FRAME));
        assert!(!valid_frame_len(MAX_FRAME + 1));
        assert_eq!(buffer_offset(0), 0);
        assert_eq!(buffer_offset(1), 2048);
        assert_eq!(buffer_offset(2), 4096);
        assert_eq!(buffer_offset(3), 6144);
        const { assert!(BUFFER_STRIDE >= NET_HEADER_LEN + MAX_FRAME) };
    }
}
