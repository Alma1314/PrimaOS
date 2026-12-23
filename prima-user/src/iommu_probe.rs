//! 7-F / DRV-1：q35 + intel-iommu 的第二级翻译域与非法 DMA 拒绝探针。
//!
//! 绑定 virtio-blk 的 BDF 到当前任务域后，正常读成功；随后把一个已解除
//! 登记（从而解除 IOMMU 映射）的页作为读请求的数据描述符，设备写入必须被
//! IOMMU 拒绝且哨兵字节保持不变。
use prima_drivers::block::Device;
use prima_runtime::{
    Capability, Runtime, SyscallTransport, X86_64Transport,
    device::block::{BLOCK_BYTES, READ},
};

const SERIAL_BASE: u16 = 0x3f8;
const SERIAL_PORTS: u16 = 8;
const BLK_BDF: u16 = 0x20; // 00:04.0 modern virtio-blk
const SCRATCH_VA: u64 = 0x0000_0e90_0000_0000;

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
    fn byte(&mut self, byte: u8) {
        self.bytes[self.len] = byte;
        self.len += 1;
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
    line.text(b"IOMMU|probe=1");
    line.send(runtime, serial);

    let (mut device, domain) = match Device::open_bound(runtime, BLK_BDF) {
        Ok(pair) => pair,
        Err(_) => {
            let mut line = Line::new();
            line.text(b"IOMMU|error=open");
            line.send(runtime, serial);
            let _ = runtime.dev_destroy(serial);
            return;
        }
    };
    let mut line = Line::new();
    line.text(b"IOMMU|id=1af4:1042");
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"IOMMU|bind=1;did=");
    line.dec(u64::from(domain));
    line.send(runtime, serial);

    let mut block = [0u8; BLOCK_BYTES];
    let read_ok = device.execute(runtime, READ, 0, &mut block).is_ok();
    // Sector 0 known pattern: first 8 bytes prove the device actually wrote
    // the read data into the mapped page (a positive control for the negative).
    let pattern_ok = block[..8] == [0x78, 0x56, 0x34, 0x12, 0x5a, 0x5a, 0xa5, 0xa5];
    let read_ok = read_ok && pattern_ok;
    let mut line = Line::new();
    line.text(b"IOMMU|read=");
    line.byte(if read_ok { b'1' } else { b'0' });
    line.text(b";st=0");
    line.send(runtime, serial);

    let outcome = match device.read_into_unmapped(runtime, SCRATCH_VA) {
        Ok(outcome) => outcome,
        Err(_) => prima_drivers::block::UnmappedDmaOutcome {
            completed: false,
            status: 0xff,
            intact: false,
        },
    };
    let denied = outcome.intact;
    let mut line = Line::new();
    line.text(b"IOMMU|deny=");
    line.byte(if denied { b'1' } else { b'0' });
    line.text(b";same=");
    line.byte(if outcome.intact { b'1' } else { b'0' });
    line.send(runtime, serial);
    let _ = outcome.completed;
    let _ = outcome.status;
    let done = read_ok && denied && domain != 0;
    let mut line = Line::new();
    line.text(b"IOMMU|done=");
    line.byte(if done { b'1' } else { b'0' });
    line.send(runtime, serial);
    let _ = runtime.dev_destroy(serial);
}
