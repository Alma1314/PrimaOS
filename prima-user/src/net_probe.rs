//! DRV-5：真实 QEMU 内的现代 virtio-net 用户态驱动探针（专用 `net-probe` 构建）。
//!
//! 经授权端口枚举 PCI、映射 BAR、协商 `VIRTIO_F_VERSION_1`/MAC/STATUS、建立
//! 接收/发送队列 0/1，并与宿主受控对端逐字节交换两帧；队列填满返回有界背压，
//! 设备复位后旧队列代次作废并恢复新帧交换。串口仅输出 `NET|` 稳定见证行。
use prima_drivers::net::NetDevice;
use prima_runtime::{
    Capability, Runtime, SyscallTransport, X86_64Transport,
    device::net::{MAX_FRAME, valid_frame_len},
};

const SERIAL_BASE: u16 = 0x3f8;
const SERIAL_PORTS: u16 = 8;
const NET_MMIO_VA: u64 = 0x0000_0e80_0000_0000;
const NET_DMA_VA: u64 = 0x0000_0e80_0010_0000;
const FRAME_LEN: usize = 64;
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

    // 有界背压：不通知设备连续提交 2 描述符链直至队列满；随后复位清空在途。
    let mut accepted = 0u32;
    let mut backpressure_ok = false;
    if let Ok(count) = device.fill_tx_queue(runtime) {
        accepted = count;
        backpressure_ok = queue_size > 0 && count == u32::from(queue_size) / 2;
    }
    let reset_ok = device.reset(runtime).is_ok();

    let mut previous: Option<prima_drivers::net::TxTicket> = None;
    let mut stale_rejected = false;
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
                stale_rejected = ticket.head == old.head
                    && device.wait_tx(runtime, old, TX_POLL_BUDGET)
                        == Err(prima_runtime::Error::InvalidInput);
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
                let Ok(replacement) = device.recover(runtime) else {
                    return;
                };
                device = replacement;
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
    let reclaimed = device.close(runtime).is_ok();
    let mut line = Line::new();
    line.text(b"NET|stale=");
    line.byte(if stale_rejected { b'1' } else { b'0' });
    line.text(b";reclaimed=");
    line.byte(if reclaimed { b'1' } else { b'0' });
    line.send(runtime, serial);
    let done = stale_rejected
        && reclaimed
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
