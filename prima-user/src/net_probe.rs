//! DRV-5：真实 QEMU 内的现代 virtio-net 用户态驱动探针（专用 `net-probe` 构建）。
//!
//! 经授权端口枚举 PCI、映射 BAR、协商 `VIRTIO_F_VERSION_1`/MAC/STATUS、建立
//! 接收/发送队列 0/1，并与宿主受控对端逐字节交换两帧；队列填满返回有界背压，
//! 设备复位后旧队列代次作废并恢复新帧交换。串口仅输出 `NET|` 稳定见证行。
use prima_drivers::net::NetDevice;
use prima_runtime::{
    Capability, Runtime, SyscallTransport, X86_64Transport,
    device::{
        IoQuotaLimits,
        net::{MAX_FRAME, MAX_TX_BUFFERS, NET_HEADER_LEN, valid_frame_len},
    },
};

const SERIAL_BASE: u16 = 0x3f8;
const SERIAL_PORTS: u16 = 8;
const NET_MMIO_VA: u64 = 0x0000_0e80_0000_0000;
const NET_DMA_VA: u64 = 0x0000_0e80_0010_0000;
const FRAME_LEN: usize = 64;
/// 线字节 = 12 字节 virtio-net 头 + 64 字节以太网帧；应用字节记为帧长。
const FRAME_WIRE: u64 = (NET_HEADER_LEN + FRAME_LEN) as u64;
/// 发送端设备窗口上限：4 个 TX 槽 x 最大帧线字节 = 6104，先于生产网络额度
/// （每域 4096 报文/1 MiB、全局 16384 报文/4 MiB）触顶。下方降额配置只证明
/// 探针测试配置的拒绝/释放路径，不是生产容量证据。
const TX_WINDOW_FRAMES: u64 = MAX_TX_BUFFERS as u64;
const TX_WINDOW_WIRE_BYTES: u64 = TX_WINDOW_FRAMES * (NET_HEADER_LEN + MAX_FRAME) as u64;
const _: () = assert!(TX_WINDOW_FRAMES == 4);
const _: () = assert!(TX_WINDOW_WIRE_BYTES == 6104);
/// 降额探针配置（严格小于生产限额）：先证明配额拒绝零扣费，再恢复正常探针额度。
const PROBE_REJECT_LIMITS: IoQuotaLimits =
    IoQuotaLimits::new([0, 0, FRAME_WIRE - 1, 8], [0, 0, 1024, 16]);
const PROBE_ACTIVE_LIMITS: IoQuotaLimits = IoQuotaLimits::new([0, 0, 512, 8], [0, 0, 1024, 16]);
const TX_POLL_BUDGET: u32 = 4_000_000;
const RX_POLL_BUDGET: u32 = 4_000_000;

pub const TX_PAYLOAD: &[u8; 12] = b"PRIMA-NET-TX";
pub const RX_PAYLOAD: &[u8; 12] = b"PRIMA-NET-RX";
pub const PEER_MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];

pub fn guest_frame(mac: [u8; 6], sequence: u8) -> [u8; FRAME_LEN] {
    let mut frame = [0u8; FRAME_LEN];
    frame[0..6].fill(0xff);
    frame[6..12].copy_from_slice(&mac);
    frame[12..14].copy_from_slice(&[0x88, 0xb5]);
    frame[14..26].copy_from_slice(TX_PAYLOAD);
    frame[26] = sequence;
    frame
}

pub fn reply_frame(mac: [u8; 6], sequence: u8) -> [u8; FRAME_LEN] {
    let mut frame = [0u8; FRAME_LEN];
    frame[0..6].copy_from_slice(&mac);
    frame[6..12].copy_from_slice(&PEER_MAC);
    frame[12..14].copy_from_slice(&[0x88, 0xb5]);
    frame[14..26].copy_from_slice(RX_PAYLOAD);
    frame[26] = sequence;
    frame
}

struct Line {
    bytes: [u8; 96],
    len: usize,
}
impl Line {
    fn new() -> Self {
        Self {
            bytes: [0; 96],
            len: 0,
        }
    }
    fn text(&mut self, text: &[u8]) {
        let end = self.len + text.len();
        self.bytes[self.len..end].copy_from_slice(text);
        self.len = end;
    }
    fn byte(&mut self, byte: u8) {
        self.bytes[self.len] = byte;
        self.len += 1;
    }
    fn dec(&mut self, mut value: u64) {
        let mut buffer = [0u8; 20];
        let mut index = buffer.len();
        loop {
            index -= 1;
            buffer[index] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.text(&buffer[index..]);
    }
    fn hex_byte(&mut self, byte: u8) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        self.byte(HEX[(byte >> 4) as usize]);
        self.byte(HEX[(byte & 0xf) as usize]);
    }
    fn send<T: SyscallTransport>(&self, runtime: &Runtime<T>, serial: Capability) {
        for &byte in &self.bytes[..self.len] {
            let _ = runtime.dev_ioport_out(serial, SERIAL_BASE, byte);
        }
        let _ = runtime.dev_ioport_out(serial, SERIAL_BASE, b'\r');
        let _ = runtime.dev_ioport_out(serial, SERIAL_BASE, b'\n');
    }
}

pub fn run(runtime: &Runtime<X86_64Transport>) {
    let Ok(serial) = runtime.dev_ioport_create(SERIAL_BASE, SERIAL_PORTS) else {
        return;
    };
    let mut line = Line::new();
    line.text(b"NET|probe=1");
    line.send(runtime, serial);

    let mut device = match NetDevice::open(runtime, NET_MMIO_VA, NET_DMA_VA) {
        Ok(device) => device,
        Err(_) => {
            let mut line = Line::new();
            line.text(b"NET|error=open");
            line.send(runtime, serial);
            return;
        }
    };
    let mut line = Line::new();
    line.text(b"NET|id=1af4:1041");
    line.send(runtime, serial);

    let queue_size = device.queue_size().unwrap_or(0);
    if queue_size != 0 {
        let mut line = Line::new();
        line.text(b"NET|queue=");
        line.dec(u64::from(queue_size));
        line.send(runtime, serial);
    } else {
        let mut line = Line::new();
        line.text(b"NET|error=queue");
        line.send(runtime, serial);
    }
    let mac = device.mac();
    let mut line = Line::new();
    line.text(b"NET|mac=");
    for byte in mac {
        line.hex_byte(byte);
    }
    line.send(runtime, serial);
    let link_up = device.link_up(runtime);

    // DG-3-4：真实设备路径按域配额（域归属取本任务 cookie，非内核域 0）。
    // 先在极小线字节额度下证明配额先于设备提交被拒（队列/槽仍空闲、零扣费）。
    let domain = runtime
        .task_id()
        .and_then(|task| runtime.task_cookie(task))
        .unwrap_or(0);
    let mut quota_reject_ok = false;
    if domain != 0 {
        device.enable_network_quota(PROBE_REJECT_LIMITS, domain);
        let probe_frame = guest_frame(mac, 0);
        quota_reject_ok = device.send_frame(runtime, &probe_frame)
            == Err(prima_runtime::Error::ResourceExhausted)
            && device.network_quota_global_in_flight() == (0, 0)
            && device.network_quota_usage().is_none();
        device.enable_network_quota(PROBE_ACTIVE_LIMITS, domain);
    }

    // 有界背压：不通知设备连续提交 2 描述符链直至队列满；随后复位清空在途。
    let mut accepted = 0u32;
    let mut backpressure_ok = false;
    if let Ok(count) = device.fill_tx_queue(runtime) {
        accepted = count;
        backpressure_ok = queue_size > 0 && count == u32::from(queue_size) / 2;
    }
    let reset_ok = device.reset(runtime).is_ok();
    // 诊断链不通知设备、不经 send_frame 准入，因此不占配额（队列先耗尽路径）。
    let quota_bp_ok = quota_reject_ok
        && device.network_quota_enabled()
        && device.network_quota_global_in_flight() == (0, 0)
        && device.network_quota_global_settled() == (0, 0)
        && device.network_quota_global_released() == (0, 0);

    let mut previous: Option<prima_drivers::net::TxTicket> = None;
    let mut stale_rejected = false;
    let mut stale_quota_ok = false;
    let mut quota_reset_ok = false;
    let mut transmitted = 0u32;
    let mut received = 0u32;
    let mut last_len = 0usize;
    if reset_ok {
        for sequence in 0..=2u8 {
            let frame = guest_frame(mac, sequence);
            let Ok(ticket) = device.send_frame(runtime, &frame) else {
                break;
            };
            if let Some(old) = previous.take() {
                let before_stale = (
                    device.network_quota_global_settled(),
                    device.network_quota_global_settled_payload(),
                    device.network_quota_global_released(),
                    device.network_quota_global_in_flight(),
                );
                stale_rejected = ticket.head == old.head
                    && device.wait_tx(runtime, old, TX_POLL_BUDGET)
                        == Err(prima_runtime::Error::InvalidInput);
                // 陈旧票据被拒不得改变配额累计量（不重复结算/退费）。
                stale_quota_ok = before_stale
                    == (
                        device.network_quota_global_settled(),
                        device.network_quota_global_settled_payload(),
                        device.network_quota_global_released(),
                        device.network_quota_global_in_flight(),
                    );
            }
            // Frame zero reaches the peer, but deliberately leave TX unreaped.
            if sequence != 0 {
                if device.wait_tx(runtime, ticket, TX_POLL_BUDGET).is_err() {
                    break;
                }
                transmitted += 1;
            }
            let expected = reply_frame(mac, sequence);
            let mut actual = [0u8; MAX_FRAME];
            let mut got = None;
            for tick in 0..RX_POLL_BUDGET {
                if tick % 256 == 0 {
                    let _ = runtime.yield_task();
                }
                match device.receive_frame(runtime, &mut actual) {
                    Ok(Some(len)) => {
                        got = Some(len);
                        break;
                    }
                    Ok(None) => core::hint::spin_loop(),
                    Err(_) => break,
                }
            }
            let Some(len) = got else {
                break;
            };
            if !valid_frame_len(len) || len != expected.len() || actual[..len] != expected[..len] {
                break;
            }
            if sequence == 0 {
                // Zero budget deterministically times out with a real reply already
                // observed. Do not consume the late completion or submit until ACK.
                if device.wait_tx(runtime, ticket, 0) != Err(prima_runtime::Error::Again)
                    || device.wait_tx(runtime, ticket, TX_POLL_BUDGET)
                        != Err(prima_runtime::Error::InvalidInput)
                    || device.send_frame(runtime, &frame) != Err(prima_runtime::Error::InvalidInput)
                {
                    break;
                }
                // 既有恢复路径：仅由幸存调用方（本探针任务）在超时后主动触发原位重建；
                // 驱动/设备不自动恢复，也不扩张为跨任务死亡的透明恢复。
                if device.recover(runtime).is_err() {
                    return;
                }
                // 复位/重开释放未收割的 TX 预留（seq0）：在途归零、已释放一份、
                // 仅 RX seq0 已结算；配额配置沿用原限额。
                quota_reset_ok = device.network_quota_enabled()
                    && device.network_quota_global_in_flight() == (0, 0)
                    && device.network_quota_global_released() == (FRAME_WIRE, 1)
                    && device.network_quota_global_settled() == (FRAME_WIRE, 1)
                    && device.network_quota_global_settled_payload() == FRAME_LEN as u64;
                let mut line = Line::new();
                line.text(b"NET|reopened=1");
                line.send(runtime, serial);
                previous = Some(ticket);
                continue;
            }
            last_len = len;
            received += 1;
        }
    }

    let mut line = Line::new();
    line.text(b"NET|tx=");
    line.dec(u64::from(transmitted));
    line.text(b";len=");
    line.dec(last_len as u64);
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|rx=");
    line.dec(u64::from(received));
    line.text(b";len=");
    line.dec(last_len as u64);
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|bp=");
    line.byte(if backpressure_ok { b'1' } else { b'0' });
    line.text(b";n=");
    line.dec(u64::from(accepted));
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|reset=");
    line.byte(if reset_ok { b'1' } else { b'0' });
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|link=");
    line.byte(if link_up { b'1' } else { b'0' });
    line.send(runtime, serial);
    let usage = device.network_quota_usage();
    let settled = device.network_quota_global_settled();
    let settled_payload = device.network_quota_global_settled_payload();
    let released = device.network_quota_global_released();
    let inflight = device.network_quota_global_in_flight();
    let consistent = device.network_quota_consistent();
    let reclaimed = device.close(runtime).is_ok();
    let mut line = Line::new();
    line.text(b"NET|stale=");
    line.byte(if stale_rejected { b'1' } else { b'0' });
    line.text(b";reclaimed=");
    line.byte(if reclaimed { b'1' } else { b'0' });
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|qreject=");
    line.byte(if quota_reject_ok { b'1' } else { b'0' });
    line.text(b";qbp=");
    line.byte(if quota_bp_ok { b'1' } else { b'0' });
    line.text(b";qreset=");
    line.byte(if quota_reset_ok { b'1' } else { b'0' });
    line.text(b";qstale=");
    line.byte(if stale_quota_ok { b'1' } else { b'0' });
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|qsettled=");
    line.dec(settled.0);
    line.byte(b',');
    line.dec(settled_payload);
    line.byte(b',');
    line.dec(settled.1);
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|qreleased=");
    line.dec(released.0);
    line.byte(b',');
    line.dec(released.1);
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|qinflight=");
    line.dec(inflight.0);
    line.byte(b',');
    line.dec(inflight.1);
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"NET|qconsistent=");
    line.byte(if consistent { b'1' } else { b'0' });
    line.send(runtime, serial);
    // 3 帧右向 TX（seq0 被复位释放，seq1/2 结算）+ 3 帧 RX 全部结算：
    // 线字节 5×76=380、应用字节 5×64=320、报文 5；释放 1×76/1 报文。
    let quota_ok = quota_reject_ok
        && quota_bp_ok
        && quota_reset_ok
        && stale_quota_ok
        && consistent
        && settled == (5 * FRAME_WIRE, 5)
        && settled_payload == 5 * FRAME_LEN as u64
        && released == (FRAME_WIRE, 1)
        && inflight == (0, 0)
        && usage.is_some_and(|usage| {
            usage.wire_bytes == 0
                && usage.packets == 0
                && usage.settled_wire_bytes == 5 * FRAME_WIRE
                && usage.settled_payload_bytes == 5 * FRAME_LEN as u64
                && usage.settled_packets == 5
                && usage.released_wire_bytes == FRAME_WIRE
                && usage.released_packets == 1
        });
    let done = stale_rejected
        && reclaimed
        && quota_ok
        && transmitted == 2
        && received == 2
        && last_len == FRAME_LEN
        && backpressure_ok
        && reset_ok
        && mac == [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
    let mut line = Line::new();
    line.text(b"NET|done=");
    line.byte(if done { b'1' } else { b'0' });
    line.send(runtime, serial);

    let _ = runtime.dev_destroy(serial);
}

#[cfg(test)]
mod tests {
    use super::*;
    use prima_runtime::device::IoDimension;
    use prima_runtime::protocol::{
        SERVICE_NET_QUOTA_GLOBAL_PACKETS, SERVICE_NET_QUOTA_GLOBAL_WIRE,
        SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS, SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
    };

    #[test]
    fn probe_send_window_and_lowered_limits_are_not_production_capacity() {
        assert_eq!(MAX_TX_BUFFERS, 4);
        assert_eq!(TX_WINDOW_FRAMES, 4);
        assert_eq!(TX_WINDOW_WIRE_BYTES, 4 * 1526);
        assert_eq!(TX_WINDOW_WIRE_BYTES, 6104);
        // 设备 4 帧/6104 字节发送窗口严格小于生产额度，生产额度在此路径不可达。
        assert!(TX_WINDOW_WIRE_BYTES < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE);
        assert!(TX_WINDOW_FRAMES < SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS);
        assert!(TX_WINDOW_WIRE_BYTES < SERVICE_NET_QUOTA_GLOBAL_WIRE);
        assert!(TX_WINDOW_FRAMES < SERVICE_NET_QUOTA_GLOBAL_PACKETS);
        // 降额探针配置只触发拒绝路径：与生产配置分列，不能当作生产容量证据。
        let production = IoQuotaLimits::new(
            [
                0,
                0,
                SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
                SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS,
            ],
            [
                0,
                0,
                SERVICE_NET_QUOTA_GLOBAL_WIRE,
                SERVICE_NET_QUOTA_GLOBAL_PACKETS,
            ],
        );
        assert_ne!(PROBE_REJECT_LIMITS, production);
        assert_ne!(PROBE_ACTIVE_LIMITS, production);
        assert_eq!(
            PROBE_REJECT_LIMITS.per_domain[IoDimension::NetWireBytes.index()],
            FRAME_WIRE - 1
        );
        assert_eq!(
            PROBE_REJECT_LIMITS.per_domain[IoDimension::NetPackets.index()],
            8
        );
        assert_eq!(
            PROBE_ACTIVE_LIMITS.per_domain[IoDimension::NetWireBytes.index()],
            512
        );
        assert_eq!(
            PROBE_ACTIVE_LIMITS.global[IoDimension::NetPackets.index()],
            16
        );
        assert!(
            PROBE_REJECT_LIMITS.per_domain[IoDimension::NetWireBytes.index()]
                < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE
        );
        assert!(
            PROBE_ACTIVE_LIMITS.per_domain[IoDimension::NetWireBytes.index()]
                < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE
        );
        assert!(
            PROBE_ACTIVE_LIMITS.global[IoDimension::NetWireBytes.index()]
                < SERVICE_NET_QUOTA_GLOBAL_WIRE
        );
    }
}
