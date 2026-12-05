//! DRV-3a：真实 QEMU 内的最小 virtio-blk 只读探针（`blk-probe` 构建特性）。
//!
//! 在不并入默认镜像的独立设备测试调用中：经授权端口枚举 PCI、找到
//! `virtio-blk-pci`、映射其现代 MMIO 窗口、协商 `VIRTIO_F_VERSION_1`、建立
//! 队列 0 与 DMA 缓冲，提交「请求头（设备只读）+ 512 B 数据 + 1 B 状态」的
//! 三描述符链，核对已知模式、状态字节与容量。
//!
//! 结果以 `BLK|` 行写到 COM1；默认镜像与 `test-pci` 的事件不变。

use prima_runtime::{
    Capability, Rights, Runtime, SyscallTransport,
    device::{
        DmaDirection, PciAddress, PciBar, PciConfig, PortPciConfig, VirtQueue, enumerate_bus,
    },
};

const SERIAL_BASE: u16 = 0x3f8;
const SERIAL_PORTS: u16 = 8;
const CONFIG_BASE: u16 = 0xcf8;
const CONFIG_PORTS: u16 = 8;

/// virtio-pci 现代窗口的用户 VA；避开 pci 探针使用的前缀。
const BLK_MMIO_VA: u64 = 0x0000_0e40_0000_0000;
/// 环与请求缓冲的 VA（均与窗口错开）。
const DESC_VA: u64 = BLK_MMIO_VA + 0x10_0000;
const AVAIL_VA: u64 = BLK_MMIO_VA + 0x11_0000;
const USED_VA: u64 = BLK_MMIO_VA + 0x12_0000;
const CTRL_VA: u64 = BLK_MMIO_VA + 0x13_0000;

/// 现代 virtio-pci 在 BAR 内的 capability 偏移（QEMU 8.2 布局）。
const COMMON_OFFSET: u64 = 0x0000;
const DEVICE_OFFSET: u64 = 0x2000;
const NOTIFY_OFFSET: u64 = 0x3000;
/// 窗口至少覆盖到 notify 区。
const MIN_WINDOW: u64 = 0x4000;

const DEVICE_FEATURE_SELECT: u64 = 0x00;
const DEVICE_FEATURE: u64 = 0x04;
const DRIVER_FEATURE_SELECT: u64 = 0x08;
const DRIVER_FEATURE: u64 = 0x0c;
const DEVICE_STATUS: u64 = 0x14;

/// 请求缓冲布局：头 16 B、数据 512 B、状态 1 B。
const REQ_HEADER: u64 = 0;
const REQ_DATA: u64 = 512;
const REQ_DATA2: u64 = 1024;
const REQ_STATUS: u64 = 2048;
const SECTOR_BYTES: u64 = 512;
/// `VIRTIO_BLK_T_IN / OUT / FLUSH`。
const BLK_T_IN: u32 = 0;
const BLK_T_OUT: u32 = 1;
const BLK_T_FLUSH: u32 = 4;
/// 请求头 + 数据 + 状态 = 设备可写 512 数据 + 1 状态。
const READ_USED_LEN: u32 = 513;
const SECTORS: &[u64] = &[0, 9];
/// `SegMapR | SegMapW`。
const DMA_RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));

/// 测试盘每扇区的已知模式；必须与 `xtask/src/qemu.rs` 的生成器一致。
fn pattern_byte(sector: u64, index: usize) -> u8 {
    if index < 8 {
        (sector ^ 0xa5a5_5a5a_1234_5678).to_le_bytes()[index]
    } else {
        sector.wrapping_mul(31).wrapping_add(index as u64) as u8
    }
}

struct BlkWitness {
    found: bool,
    queue_size: u16,
    capacity: u64,
    read_ok: u32,
    last_len: u32,
    last_status: u8,
    bad: bool,
    stage: u8,
    write_ok: bool,
    write_len: u32,
    write_status: u8,
    flush_ok: bool,
    flush_len: u32,
    reread_ok: bool,
    reread_len: u32,
    bound_ok: bool,
    bound_status: u8,
}

/// 启动早期调用一次；串口能力创建失败时静默返回。
pub fn run<T: SyscallTransport>(runtime: &Runtime<T>) {
    let Ok(serial) = runtime.dev_ioport_create(SERIAL_BASE, SERIAL_PORTS) else {
        return;
    };
    emit_line(runtime, serial, b"BLK|probe=1");
    let Ok(config) = runtime.dev_ioport_create(CONFIG_BASE, CONFIG_PORTS) else {
        emit_line(runtime, serial, b"BLK|error=config");
        let _ = runtime.dev_destroy(serial);
        return;
    };

    let mut target: Option<(PciAddress, u64, u64)> = None;
    let _ = enumerate_bus(
        0,
        |address| PortPciConfig::new(runtime, config, address),
        |device| {
            // DRV-0：`disable-legacy=on` 的现代 virtio-blk 使用 1af4:1042。
            if device.function.vendor_id != 0x1af4 || device.function.device_id != 0x1042 {
                return Ok(());
            }
            let mut pick = None;
            for bar in device.function.bars.iter().flatten().copied() {
                if let PciBar::Memory {
                    base,
                    size,
                    address_64,
                    ..
                } = bar
                {
                    if address_64 {
                        pick = Some((base, size));
                        break;
                    }
                    if pick.is_none() {
                        pick = Some((base, size));
                    }
                }
            }
            if let Some((base, size)) = pick {
                target = Some((device.address, base, size));
            }
            Ok(())
        },
    );

    let mut witness = BlkWitness {
        found: target.is_some(),
        queue_size: 0,
        capacity: 0,
        read_ok: 0,
        last_len: 0,
        last_status: 0xff,
        bad: false,
        stage: 0,
        write_ok: false,
        write_len: 0,
        write_status: 0xff,
        flush_ok: false,
        flush_len: 0,
        reread_ok: false,
        reread_len: 0,
        bound_ok: false,
        bound_status: 0xff,
    };
    if target.is_some() {
        emit_line(runtime, serial, b"BLK|id=1af4:1042");
    } else {
        emit_line(runtime, serial, b"BLK|error=dev");
    }
    if let Some((address, base, size)) = target {
        let mut line = Line::new();
        line.text(b"BLK|bar=");
        line.hex(base, 16);
        line.byte(b':');
        line.hex(size, 16);
        line.end();
        line.send(runtime, serial);
        let mut cfg = PortPciConfig::new(runtime, config, address);
        let command = cfg.read_u32(0x04).unwrap_or(0);
        let _ = cfg.write_u32(0x04, command | 0x6);
        if size >= MIN_WINDOW && read_disk(runtime, base, size, &mut witness) {
            let mut line = Line::new();
            line.text(b"BLK|queue=");
            line.dec(u64::from(witness.queue_size));
            line.end();
            line.send(runtime, serial);
            let mut line = Line::new();
            line.text(b"BLK|cap=");
            line.dec(witness.capacity);
            line.end();
            line.send(runtime, serial);
        }
    }
    let mut line = Line::new();
    line.text(b"BLK|read=");
    line.dec(u64::from(
        witness.read_ok == SECTORS.len() as u32 && !witness.bad,
    ));
    line.text(b";len=");
    line.dec(u64::from(witness.last_len));
    line.text(b";st=");
    line.dec(u64::from(witness.last_status));
    line.text(b";stage=");
    line.dec(u64::from(witness.stage));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|write=");
    line.byte(if witness.write_ok { b'1' } else { b'0' });
    line.text(b";st=");
    line.dec(u64::from(witness.write_status));
    line.text(b";len=");
    line.dec(u64::from(witness.write_len));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|flush=");
    line.byte(if witness.flush_ok { b'1' } else { b'0' });
    line.text(b";len=");
    line.dec(u64::from(witness.flush_len));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|reread=");
    line.byte(if witness.reread_ok { b'1' } else { b'0' });
    line.text(b";len=");
    line.dec(u64::from(witness.reread_len));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|bound=");
    line.byte(if witness.bound_ok { b'1' } else { b'0' });
    line.text(b";bst=");
    line.dec(u64::from(witness.bound_status));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|done=");
    line.byte(
        if witness.found
            && witness.read_ok == SECTORS.len() as u32
            && !witness.bad
            && witness.write_ok
            && witness.flush_ok
            && witness.reread_ok
            && witness.bound_ok
        {
            b'1'
        } else {
            b'0'
        },
    );
    line.end();
    line.send(runtime, serial);

    let _ = runtime.dev_destroy(config);
    let _ = runtime.dev_destroy(serial);
}

/// 映射窗口、协商、建立队列、按已知模式读取；全部失败分支返回 `false`。
fn read_disk<T: SyscallTransport>(
    runtime: &Runtime<T>,
    base: u64,
    size: u64,
    witness: &mut BlkWitness,
) -> bool {
    let Ok(window) = runtime.dev_mmio_create(base, size) else {
        return false;
    };
    witness.stage = 1;
    let mapped = runtime
        .dev_mmio_map(window, 0, BLK_MMIO_VA, size, true)
        .is_ok();
    if mapped {
        witness.stage = 2;
    }
    let negotiated = mapped && negotiate(runtime, BLK_MMIO_VA + COMMON_OFFSET);
    if negotiated {
        witness.stage = 3;
    }
    let prepared = negotiated
        && runtime
            .read_user_u32(BLK_MMIO_VA + DEVICE_OFFSET)
            .is_ok_and(|low| {
                witness.capacity = u64::from(low);
                true
            })
        && runtime
            .read_user_u32(BLK_MMIO_VA + DEVICE_OFFSET + 4)
            .is_ok_and(|high| {
                witness.capacity |= u64::from(high) << 32;
                witness.capacity > 0
            });
    if prepared {
        witness.stage = 4;
    }
    let mut released: [Option<(Capability, u64)>; 4] = [None; 4];
    let ok = prepared && drive_queue(runtime, witness, &mut released);
    // 先停设备，再回收 DMA 与窗口。
    let _ = runtime.write_user_u8(BLK_MMIO_VA + COMMON_OFFSET + DEVICE_STATUS, 0);
    if let Ok(self_cap) = runtime.self_capability() {
        for (index, va) in [DESC_VA, AVAIL_VA, USED_VA, CTRL_VA].iter().enumerate() {
            if let Some((segment, _)) = released[index] {
                let _ = runtime.memseg_unmap(self_cap, *va, 1);
                let _ = runtime.dev_dma_unregister(segment);
                let _ = runtime.memseg_destroy(segment);
                let _ = runtime.cap_drop(segment);
            }
        }
    }
    let _ = runtime.dev_mmio_unmap(window, BLK_MMIO_VA);
    let _ = runtime.dev_destroy(window);
    let _ = runtime.cap_drop(window);
    ok
}

fn drive_queue<T: SyscallTransport>(
    runtime: &Runtime<T>,
    witness: &mut BlkWitness,
    released: &mut [Option<(Capability, u64)>; 4],
) -> bool {
    let Ok(self_cap) = runtime.self_capability() else {
        return false;
    };
    witness.stage = 5;
    let specs = [
        (DESC_VA, DmaDirection::ToDevice),
        (AVAIL_VA, DmaDirection::ToDevice),
        (USED_VA, DmaDirection::FromDevice),
        (CTRL_VA, DmaDirection::Both),
    ];
    for (index, (va, direction)) in specs.iter().enumerate() {
        let Some(page) = dma_page(runtime, self_cap, *va, *direction) else {
            return false;
        };
        released[index] = Some(page);
    }
    witness.stage = 6;
    let (Some((_, desc_phys)), Some((_, avail_phys)), Some((_, used_phys)), Some((_, ctrl_phys))) =
        (released[0], released[1], released[2], released[3])
    else {
        return false;
    };
    let common = BLK_MMIO_VA + COMMON_OFFSET;
    let Ok(mut queue) = VirtQueue::new(
        runtime,
        common,
        BLK_MMIO_VA + NOTIFY_OFFSET,
        DESC_VA,
        desc_phys,
        AVAIL_VA,
        avail_phys,
        USED_VA,
        used_phys,
    ) else {
        return false;
    };
    witness.queue_size = queue.size();
    witness.stage = 7;
    if runtime.write_user_u8(common + DEVICE_STATUS, 0x0f).is_err() {
        return false;
    }
    witness.stage = 8;
    for &sector in SECTORS {
        if sector >= witness.capacity {
            return false;
        }
        // 头：type=0（IN）、reserved=0、sector；数据填 0xCC，状态填 0xFF。
        let prepared = runtime.write_user_u32(CTRL_VA + REQ_HEADER, 0).is_ok()
            && runtime.write_user_u32(CTRL_VA + REQ_HEADER + 4, 0).is_ok()
            && runtime
                .write_user_u32(CTRL_VA + REQ_HEADER + 8, sector as u32)
                .is_ok()
            && runtime
                .write_user_u32(CTRL_VA + REQ_HEADER + 12, (sector >> 32) as u32)
                .is_ok()
            && runtime.write_user_u8(CTRL_VA + REQ_STATUS, 0xff).is_ok();
        if !prepared {
            return false;
        }
        for word in 0..(SECTOR_BYTES / 4) {
            if runtime
                .write_user_u32(CTRL_VA + REQ_DATA + word * 4, 0xcccc_cccc)
                .is_err()
            {
                return false;
            }
        }
        let head = match queue.submit_chain_mixed(
            runtime,
            &[
                (ctrl_phys + REQ_HEADER, 16, false),
                (ctrl_phys + REQ_DATA, SECTOR_BYTES as u32, true),
                (ctrl_phys + REQ_STATUS, 1, true),
            ],
        ) {
            Ok(head) => head,
            Err(_) => return false,
        };
        if queue.notify(runtime).is_err() {
            return false;
        }
        let mut completion = None;
        for _ in 0..2_000_000 {
            match queue.poll(runtime) {
                Ok(Some(done)) => {
                    completion = Some(done);
                    break;
                }
                Ok(None) => {}
                Err(_) => return false,
            }
        }
        let Some(done) = completion else {
            return false;
        };
        witness.stage = 9;
        let status = runtime.read_user_u8(CTRL_VA + REQ_STATUS).unwrap_or(0xff);
        witness.last_len = done.len;
        witness.last_status = status;
        if done.id != head || done.len != READ_USED_LEN || status != 0 {
            return false;
        }
        if !sector_matches(runtime, sector) {
            witness.bad = true;
            return false;
        }
        witness.stage = 10;
        witness.read_ok += 1;
    }

    // DRV-3b：写扇区 1/2 → flush → 读回核对。
    let write_ok = fill_sector(runtime, REQ_DATA, 1, written_byte)
        && fill_sector(runtime, REQ_DATA2, 2, written_byte)
        && submit_request(
            runtime,
            &mut queue,
            ctrl_phys,
            BLK_T_OUT,
            1,
            &[
                (REQ_DATA, SECTOR_BYTES as u32, false),
                (REQ_DATA2, SECTOR_BYTES as u32, false),
            ],
        )
        .is_some_and(|(len, status)| {
            witness.write_len = len;
            witness.write_status = status;
            status == 0 && len == 1
        });
    witness.write_ok = write_ok;
    if !write_ok {
        return false;
    }
    witness.flush_ok = submit_request(runtime, &mut queue, ctrl_phys, BLK_T_FLUSH, 0, &[])
        .is_some_and(|(len, status)| {
            witness.flush_len = len;
            status == 0 && len == 1
        });
    if !witness.flush_ok {
        return false;
    }
    witness.reread_ok = submit_request(
        runtime,
        &mut queue,
        ctrl_phys,
        BLK_T_IN,
        1,
        &[
            (REQ_DATA, SECTOR_BYTES as u32, true),
            (REQ_DATA2, SECTOR_BYTES as u32, true),
        ],
    )
    .is_some_and(|(len, status)| {
        witness.reread_len = len;
        status == 0
            && len == 2 * SECTOR_BYTES as u32 + 1
            && sector_matches_with(runtime, REQ_DATA, 1, written_byte)
            && sector_matches_with(runtime, REQ_DATA2, 2, written_byte)
    });
    if !witness.reread_ok {
        return false;
    }
    // 越界：容量之上的扇区必须由设备以非 0 状态拒绝，而不是静默成功。
    witness.bound_ok = submit_request(
        runtime,
        &mut queue,
        ctrl_phys,
        BLK_T_IN,
        witness.capacity,
        &[(REQ_DATA, SECTOR_BYTES as u32, true)],
    )
    .is_some_and(|(_, status)| {
        witness.bound_status = status;
        status != 0
    });
    witness.bound_ok
}

/// 驱动写入模式：与测试盘生成器无关，只由本探针定义。
fn written_byte(sector: u64, index: usize) -> u8 {
    if index < 8 {
        (0xdead_beef_0000_0000u64 | sector).to_le_bytes()[index]
    } else {
        (sector as u8) ^ (index as u8) ^ 0x77
    }
}

fn fill_sector<T: SyscallTransport>(
    runtime: &Runtime<T>,
    offset: u64,
    sector: u64,
    pattern: fn(u64, usize) -> u8,
) -> bool {
    for word in 0..(SECTOR_BYTES / 4) {
        let mut bytes = [0u8; 4];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = pattern(sector, word as usize * 4 + index);
        }
        if runtime
            .write_user_u32(CTRL_VA + offset + word * 4, u32::from_le_bytes(bytes))
            .is_err()
        {
            return false;
        }
    }
    true
}

/// 读回一个数据区并与模式逐字节核对。
fn sector_matches_with<T: SyscallTransport>(
    runtime: &Runtime<T>,
    offset: u64,
    sector: u64,
    pattern: fn(u64, usize) -> u8,
) -> bool {
    for word in 0..(SECTOR_BYTES / 4) {
        let Ok(actual) = runtime.read_user_u32(CTRL_VA + offset + word * 4) else {
            return false;
        };
        let mut expected = [0u8; 4];
        for (index, byte) in expected.iter_mut().enumerate() {
            *byte = pattern(sector, word as usize * 4 + index);
        }
        if actual.to_le_bytes() != expected {
            return false;
        }
    }
    true
}

/// 逐字节核对读缓冲与测试盘模式。
fn sector_matches<T: SyscallTransport>(runtime: &Runtime<T>, sector: u64) -> bool {
    sector_matches_with(runtime, REQ_DATA, sector, pattern_byte)
}

/// 提交一条「头 + 至多两个数据段 + 状态」的链并等待完成。
///
/// 返回 `(used.len, status)`；`data` 的第三项是设备可写标志。
fn submit_request<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
    ctrl_phys: u64,
    kind: u32,
    sector: u64,
    data: &[(u64, u32, bool)],
) -> Option<(u32, u8)> {
    runtime.write_user_u32(CTRL_VA + REQ_HEADER, kind).ok()?;
    runtime.write_user_u32(CTRL_VA + REQ_HEADER + 4, 0).ok()?;
    runtime
        .write_user_u32(CTRL_VA + REQ_HEADER + 8, sector as u32)
        .ok()?;
    runtime
        .write_user_u32(CTRL_VA + REQ_HEADER + 12, (sector >> 32) as u32)
        .ok()?;
    runtime.write_user_u8(CTRL_VA + REQ_STATUS, 0xff).ok()?;
    if data.len() > 2 {
        return None;
    }
    let mut segments = [(0u64, 0u32, false); 4];
    segments[0] = (ctrl_phys + REQ_HEADER, 16, false);
    for (index, &(offset, len, writable)) in data.iter().enumerate() {
        segments[index + 1] = (ctrl_phys + offset, len, writable);
    }
    let count = data.len() + 2;
    segments[count - 1] = (ctrl_phys + REQ_STATUS, 1, true);
    let head = queue.submit_chain_mixed(runtime, &segments[..count]).ok()?;
    queue.notify(runtime).ok()?;
    for _ in 0..2_000_000 {
        match queue.poll(runtime) {
            Ok(Some(done)) if done.id == head => {
                let status = runtime.read_user_u8(CTRL_VA + REQ_STATUS).ok()?;
                return Some((done.len, status));
            }
            Ok(Some(_)) => return None,
            Ok(None) => {}
            Err(_) => return None,
        }
    }
    None
}

fn dma_page<T: SyscallTransport>(
    runtime: &Runtime<T>,
    self_cap: Capability,
    va: u64,
    direction: DmaDirection,
) -> Option<(Capability, u64)> {
    let segment = runtime.memseg_create(1, DMA_RW).ok()?;
    let buffer = match runtime.dev_dma_register(segment, 0, 1, direction) {
        Ok(buffer) => buffer,
        Err(_) => {
            let _ = runtime.memseg_destroy(segment);
            let _ = runtime.cap_drop(segment);
            return None;
        }
    };
    if runtime
        .memseg_map(segment, self_cap, 0, va, 1, DMA_RW)
        .is_err()
    {
        let _ = runtime.dev_dma_unregister(segment);
        let _ = runtime.memseg_destroy(segment);
        let _ = runtime.cap_drop(segment);
        return None;
    }
    Some((segment, buffer.phys))
}

fn negotiate<T: SyscallTransport>(runtime: &Runtime<T>, common: u64) -> bool {
    let status = |runtime: &Runtime<T>| runtime.read_user_u8(common + DEVICE_STATUS).ok();
    let mut ok = runtime.write_user_u8(common + DEVICE_STATUS, 0).is_ok()
        && status(runtime) == Some(0)
        && runtime.write_user_u8(common + DEVICE_STATUS, 1).is_ok()
        && runtime.write_user_u8(common + DEVICE_STATUS, 3).is_ok()
        && runtime
            .write_user_u32(common + DEVICE_FEATURE_SELECT, 1)
            .is_ok();
    ok &= runtime
        .read_user_u32(common + DEVICE_FEATURE)
        .is_ok_and(|high| high & 1 != 0);
    ok &= runtime
        .write_user_u32(common + DRIVER_FEATURE_SELECT, 0)
        .is_ok()
        && runtime.write_user_u32(common + DRIVER_FEATURE, 0).is_ok()
        && runtime
            .write_user_u32(common + DRIVER_FEATURE_SELECT, 1)
            .is_ok()
        && runtime.write_user_u32(common + DRIVER_FEATURE, 1).is_ok()
        && runtime.write_user_u8(common + DEVICE_STATUS, 0x0b).is_ok();
    ok && status(runtime).is_some_and(|value| value & 8 != 0)
}

fn emit_line<T: SyscallTransport>(runtime: &Runtime<T>, cap: Capability, text: &[u8]) {
    let mut line = Line::new();
    line.text(text);
    line.end();
    line.send(runtime, cap);
}

struct Line {
    bytes: [u8; 80],
    len: usize,
}

impl Line {
    const fn new() -> Self {
        Self {
            bytes: [0; 80],
            len: 0,
        }
    }

    fn byte(&mut self, value: u8) {
        if self.len < self.bytes.len() {
            self.bytes[self.len] = value;
            self.len += 1;
        }
    }

    fn text(&mut self, text: &[u8]) {
        for &byte in text {
            self.byte(byte);
        }
    }

    fn hex(&mut self, value: u64, digits: usize) {
        for index in (0..digits).rev() {
            let nibble = ((value >> (index * 4)) & 0xf) as u8;
            self.byte(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            });
        }
    }

    fn dec(&mut self, value: u64) {
        let mut digits = [0u8; 20];
        let mut remaining = value;
        let mut index = digits.len();
        loop {
            index -= 1;
            digits[index] = b'0' + (remaining % 10) as u8;
            remaining /= 10;
            if remaining == 0 {
                break;
            }
        }
        self.text(&digits[index..]);
    }

    fn end(&mut self) {
        self.byte(b'\n');
    }

    fn send<T: SyscallTransport>(&self, runtime: &Runtime<T>, cap: Capability) {
        for &byte in &self.bytes[..self.len] {
            if runtime.dev_ioport_out(cap, SERIAL_BASE, byte).is_err() {
                break;
            }
        }
    }
}
