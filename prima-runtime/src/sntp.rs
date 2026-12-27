//! Fixed Ethernet/IPv4/UDP SNTP profile for a trusted point-to-point link.
//! No options, fragmentation, routing, UDP checksum or authentication.
use crate::time::UnixTime;
pub const MAC: [u8; 6] = [0x52, 0x54, 0, 0x12, 0x34, 0x56];
const PEER: [u8; 6] = [2, 0, 0, 0, 0, 1];
pub type Frame = [u8; 90];
fn header(reply: bool) -> Frame {
    let mut f = [0; 90];
    let (dst, src, ip, port) = if reply {
        (MAC, PEER, 1, 123u16)
    } else {
        (PEER, MAC, 2, 49152u16)
    };
    f[..6].copy_from_slice(&dst);
    f[6..12].copy_from_slice(&src);
    f[12..34].copy_from_slice(&[
        8,
        0,
        0x45,
        0,
        0,
        76,
        0,
        0,
        0,
        0,
        64,
        17,
        0,
        0,
        192,
        0,
        2,
        ip,
        192,
        0,
        2,
        3 - ip,
    ]);
    let sum = f[14..34]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u32::from(u16::from_be_bytes(*w)))
        .sum::<u32>();
    let sum = (sum >> 16) + (sum & 65535);
    f[24..26].copy_from_slice(&(!((sum + (sum >> 16)) as u16)).to_be_bytes());
    f[34..36].copy_from_slice(&port.to_be_bytes());
    f[36..38].copy_from_slice(&(49275 - port).to_be_bytes());
    f[39] = 56;
    f[42] = if reply { 0x24 } else { 0x23 };
    f
}
fn stamp(t: UnixTime) -> [u8; 8] {
    let secs = (t.sec as u32).wrapping_add(2_208_988_800);
    ((u64::from(secs) << 32) | ((u64::from(t.nsec) << 32) / 1_000_000_000)).to_be_bytes()
}
pub fn request(t: UnixTime) -> Frame {
    let mut f = header(false);
    f[82..].copy_from_slice(&stamp(t));
    f
}
pub fn response(req: &Frame, t: UnixTime) -> Option<Frame> {
    if req[..82] != header(false)[..82] || req[82..] == [0; 8] {
        return None;
    }
    let mut f = header(true);
    f[43] = 2;
    f[66..74].copy_from_slice(&req[82..]);
    f[74..82].copy_from_slice(&stamp(t));
    f[82..].copy_from_slice(&stamp(t));
    Some(f)
}
/// The isolated peer samples once for both receive and transmit.
pub fn validate(f: &[u8], sent: UnixTime, rtt_ns: u64) -> Option<UnixTime> {
    if f.len() != 90
        || f[..43] != header(true)[..43]
        || !(1..=15).contains(&f[43])
        || f[66..74] != stamp(sent)
        || f[74..82] != f[82..]
        || f[82..] == [0; 8]
        || rtt_ns > 2_000_000_000
    {
        return None;
    }
    let secs = u32::from_be_bytes(f[82..86].try_into().ok()?).wrapping_sub(2_208_988_800);
    let delta = secs.wrapping_sub(sent.sec as u32) as i32;
    if delta.unsigned_abs() > 300 {
        return None;
    }
    let frac = u32::from_be_bytes(f[86..].try_into().ok()?);
    Some(UnixTime {
        sec: sent.sec.checked_add(i64::from(delta))?,
        nsec: ((u64::from(frac) * 1_000_000_000) >> 32) as u32,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn era_rollover_and_invalid_replies() {
        let t = UnixTime {
            sec: 2_085_978_495,
            nsec: 500_000_000,
        };
        let next = UnixTime {
            sec: t.sec + 1,
            ..t
        };
        let f = response(&request(t), next).unwrap();
        assert_eq!(validate(&f, t, 1), Some(next));
        assert_eq!(validate(&f, next, 1), None);
        assert_eq!(validate(&f, t, 2_000_000_001), None);
        for i in [0, 20, 26, 34, 42, 43, 66, 74, 82] {
            let mut bad = f;
            bad[i] ^= 255;
            assert_eq!(validate(&bad, t, 0), None);
        }
        assert_eq!(
            validate(
                &response(
                    &request(t),
                    UnixTime {
                        sec: t.sec + 301,
                        ..t
                    }
                )
                .unwrap(),
                t,
                1
            ),
            None
        );
    }
}
