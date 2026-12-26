//! Shared frame limits and DMA buffer geometry.
pub const NET_HEADER_LEN: usize = 12;
pub const MAX_FRAME: usize = 1514;
/// Two buffers per 4096-byte page: 12-byte header + frame data.
pub const BUFFER_PAGE_BYTES: usize = 4096;
pub const BUFFER_STRIDE: usize = BUFFER_PAGE_BYTES / 2;
pub const MAX_RX_BUFFERS: usize = 4;
/// Sender's in-flight window is at most these slots x one maximum frame:
/// 4 x (12 + 1514) = 6104 wire bytes. This device-slot bound is reached long
/// before the production per-domain network quota (1 MiB / 4096 packets) or
/// global quota (4 MiB / 16384 packets); lowered probe limits only validate
/// their configuration and are not production capacity evidence.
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

    #[test]
    fn tx_window_is_four_frames_6104_bytes_below_production_quota() {
        use crate::protocol::{
            SERVICE_NET_QUOTA_GLOBAL_PACKETS, SERVICE_NET_QUOTA_GLOBAL_WIRE,
            SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS, SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
        };
        let wire = (NET_HEADER_LEN + MAX_FRAME) as u64;
        assert_eq!(MAX_TX_BUFFERS, 4);
        assert_eq!(wire, 1526);
        assert_eq!(MAX_TX_BUFFERS as u64 * wire, 6104);
        // 设备发送窗口先于生产网络额度触顶；生产额度在此路径不可达。
        assert!(MAX_TX_BUFFERS as u64 * wire < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE);
        assert!((MAX_TX_BUFFERS as u64) < SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS);
        assert!(MAX_TX_BUFFERS as u64 * wire < SERVICE_NET_QUOTA_GLOBAL_WIRE);
        assert!((MAX_TX_BUFFERS as u64) < SERVICE_NET_QUOTA_GLOBAL_PACKETS);
    }
}
