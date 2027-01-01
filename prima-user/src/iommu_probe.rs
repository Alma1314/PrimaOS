//! 7-F / DRV-1：q35 + intel-iommu 的第二级翻译域与非法 DMA 拒绝探针。
//!
//! 绑定 virtio-blk 的 BDF 到当前任务域后，正常读成功；随后把一个已解除
//! 登记（从而解除 IOMMU 映射）的页作为读请求的数据描述符，设备写入必须被
//! IOMMU 拒绝且哨兵字节保持不变。
use prima_drivers::block::Device;
use prima_runtime::{
    Capability, Runtime, SyscallTransport, X86_64Transport,
    device::block::{BLOCK_BYTES, FLUSH, READ, WRITE},
};

const SERIAL_BASE: u16 = 0x3f8;
const SERIAL_PORTS: u16 = 8;
const BLK_BDF: u16 = 0x20; // 00:04.0 modern virtio-blk
// 既有路径（不扩张透明恢复承诺）：仅本任务在 `open_bound` 绑定一次 BDF；
// `stop`→`close`→`Device::open`（含 `reconcile`）沿用该任务现有 IOMMU BDF 绑定，
// 不重新 `dev_iommu_bind`，也不提供跨任务死亡的自动恢复（由内核任务销毁回收绑定）。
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
    let denied = outcome.completed && outcome.intact;
    let mut line = Line::new();
    line.text(b"IOMMU|deny=");
    line.byte(if denied { b'1' } else { b'0' });
    line.text(b";same=");
    line.byte(if outcome.intact { b'1' } else { b'0' });
    line.send(runtime, serial);
    block.fill(0);
    let restricted = denied
        && device
            .read_into_restricted(runtime, SCRATCH_VA)
            .is_ok_and(|outcome| outcome.completed && outcome.intact);
    let mut line = Line::new();
    line.text(b"IOMMU|rebind_readonly=");
    line.byte(if restricted { b'1' } else { b'0' });
    line.send(runtime, serial);
    let progress = restricted
        && device.execute(runtime, READ, 0, &mut block).is_ok()
        && block[..8] == [0x78, 0x56, 0x34, 0x12, 0x5a, 0x5a, 0xa5, 0xa5];
    // Change the scratch disk on every boot. Lose the caller's reply after
    // flush: the replacement must reconcile by reading, never resubmit WRITE.
    let loaded = device.execute(runtime, READ, 1, &mut block).is_ok();
    let marker = !block[0];
    block.fill(marker);
    let committed = loaded
        && device.execute(runtime, WRITE, 1, &mut block).is_ok()
        && device.execute(runtime, FLUSH, 0, &mut block).is_ok();
    let stopped =
        device.stop(runtime).is_ok() && device.execute(runtime, READ, 0, &mut block).is_err();
    let mut line = Line::new();
    line.text(b"IOMMU|progress=");
    line.byte(if progress { b'1' } else { b'0' });
    line.text(b";reset=");
    line.byte(if stopped { b'1' } else { b'0' });
    line.send(runtime, serial);
    let reclaimed = device.close(runtime).is_ok();
    let mut line = Line::new();
    line.text(b"IOMMU|reclaimed=");
    line.byte(if reclaimed { b'1' } else { b'0' });
    line.send(runtime, serial);
    // The task owns the binding for 00:04.0 across device instances: the
    // replacement is reopened in the same task only after a confirmed stop and
    // close; old mapping invalidation still denies the unmapped scratch read.
    // If this task died without stopping, this probe path makes no recovery claim.
    let recovered = committed && stopped && reclaimed && reconcile(runtime, &mut block);
    let mut line = Line::new();
    line.text(b"IOMMU|reconcile=");
    line.byte(if recovered { b'1' } else { b'0' });
    line.send(runtime, serial);
    let done = recovered && read_ok && progress && domain != 0;
    let mut line = Line::new();
    line.text(b"IOMMU|done=");
    line.byte(if done { b'1' } else { b'0' });
    line.send(runtime, serial);
    let _ = runtime.dev_destroy(serial);
}

#[inline(never)]
fn reconcile(runtime: &Runtime<X86_64Transport>, actual: &mut [u8; BLOCK_BYTES]) -> bool {
    let Ok(mut replacement) = Device::open(runtime) else {
        return false;
    };
    let expected = actual[0];
    actual.fill(!expected);
    let isolated = replacement
        .read_into_unmapped(runtime, SCRATCH_VA)
        .is_ok_and(|result| result.completed && result.intact);
    let matched = replacement.execute(runtime, READ, 1, actual).is_ok()
        && actual.iter().all(|byte| *byte == expected);
    replacement.close(runtime).is_ok() && isolated && matched
}

// The manager owns 00:05.0 throughout BETA's 00:04.0 test. Its queue
// stays live without a reset, rebind, or second registration.
pub struct Peer(Device);

impl Peer {
    #[inline(never)]
    pub fn start(runtime: &Runtime<X86_64Transport>) -> Option<Self> {
        let serial = runtime.dev_ioport_create(SERIAL_BASE, SERIAL_PORTS).ok()?;
        let mut line = Line::new();
        let mut peer = None;
        if let Ok((mut device, did)) = Device::open_bound(runtime, 5 << 3) {
            line.text(b"IOMMU|peer_did=");
            line.dec(u64::from(did));
            if peer_read(&mut device, runtime, 0) {
                line.text(b";before=1");
                peer = Some(Self(device));
            }
        } else {
            line.text(b"IOMMU|error=peer_open");
        }
        line.send(runtime, serial);
        let _ = runtime.dev_destroy(serial);
        let _ = runtime.cap_drop(serial);
        peer
    }

    #[inline(never)]
    pub fn finish(mut self, runtime: &Runtime<X86_64Transport>) {
        let reads = (1..=16)
            .take_while(|block| peer_read(&mut self.0, runtime, *block))
            .count();
        if let Ok(serial) = runtime.dev_ioport_create(SERIAL_BASE, SERIAL_PORTS) {
            let mut line = Line::new();
            line.text(b"IOMMU|peer_after=");
            line.dec(reads as u64);
            line.send(runtime, serial);
            let _ = runtime.dev_destroy(serial);
            let _ = runtime.cap_drop(serial);
        }
    }
}

#[inline(never)]
fn peer_read(device: &mut Device, runtime: &Runtime<X86_64Transport>, index: u64) -> bool {
    let mut bytes = [0; BLOCK_BYTES];
    device.execute(runtime, READ, index, &mut bytes).is_ok()
        && bytes.iter().all(|byte| *byte == (0x60 + index as u8))
}
