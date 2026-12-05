//! DG-7-1b：真实 QEMU 内的**授权** PCI 枚举探针（`pci-probe` 构建特性）。
//!
//! ALPHA 端点启动时向内核申请覆盖 `0xCF8..0xD00`（配置机制 #1）与 `0x3F8..0x400`
//! （COM1）的 `Device(IOPortRange)` 能力，再用 [`PortPciConfig`] 经内核受控端口路径
//! 枚举 bus 0，并把结果以 `PCI|` 行写到串口。随后用一个只覆盖地址端口的窄能力确认
//! 数据端口的越界访问被内核拒绝，最后销毁三个设备对象。
//!
//! 本探针不访问裸端口、不绕过内核；默认镜像不包含它。枚举通过回调逐个打印，
//! 不在栈上保留整张设备表（服务栈只有 2 页）。

use prima_runtime::{
    Capability, Error, Rights, Runtime, SyscallTransport,
    device::{
        Completion, DmaDirection, MAX_TRACKED_DESCRIPTORS, PciAddress, PciBar, PciConfig,
        PciResourceRegistry, PortPciConfig, VirtQueue, enumerate_bus,
    },
};

const SERIAL_BASE: u16 = 0x3f8;
const SERIAL_PORTS: u16 = 8;
const CONFIG_BASE: u16 = 0xcf8;
const CONFIG_PORTS: u16 = 8;
/// 只覆盖地址端口 `0xCF8..0xCFC`，数据端口 `0xCFC` 必须被内核拒绝。
const NARROW_PORTS: u16 = 4;
/// DG-7-1c：探针把设备 BAR 映射到的用户 VA。
///
/// 避开 0x0A00 的 init 窗口与 0x0B00 的共享服务映像窗口；0x0E00 当前无其它使用者。
const MMIO_VA: u64 = 0x0000_0e00_0000_0000;
/// virtio-pci common config（64 位 BAR4）内 `device_feature` 的偏移。
///
/// `device_feature_select` 复位为 0，故此处读的是低 32 位 offered features；在冻结的
/// QEMU 8.2 `virtio-rng-pci` 上为 `0x3000_0000`（确定性非零设备寄存器值）。
const VIRTIO_COMMON_DEVICE_FEATURE: u64 = 0x04;
/// DG-7-2：DMA 缓冲示例映射到的用户 VA（与 MMIO/EDID/RAM 窗口错开）。
const DMA_VA: u64 = MMIO_VA + 0x40_0000;
/// `SegMapR | SegMapW`。
const DMA_RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));

/// DG-7-5a：驱动拆除后重新绑定使用的 MMIO VA（避开前面各段）。
const REBIND_VA: u64 = MMIO_VA + 0xa0_0000;
/// DG-7-2c：virtio-rng common / notify 窗口与环形缓冲的用户 VA。
const RNG_COMMON_VA: u64 = MMIO_VA + 0x80_0000;
const RNG_NOTIFY_VA: u64 = MMIO_VA + 0x81_0000;
const RNG_DESC_VA: u64 = MMIO_VA + 0x90_0000;
const RNG_AVAIL_VA: u64 = MMIO_VA + 0x91_0000;
const RNG_USED_VA: u64 = MMIO_VA + 0x92_0000;
const RNG_DATA_VA: u64 = MMIO_VA + 0x93_0000;
/// virtio-pci common config 偏移。
const RNG_DEVICE_FEATURE_SELECT: u64 = 0x00;
const RNG_DEVICE_FEATURE: u64 = 0x04;
const RNG_DRIVER_FEATURE_SELECT: u64 = 0x08;
const RNG_DRIVER_FEATURE: u64 = 0x0c;
const RNG_DEVICE_STATUS: u64 = 0x14;
/// 请求随机字节的缓冲长度。
const RNG_LEN: u32 = 16;
/// out 中 `len` 检查的期望值。
const RNG_EXPECT_LEN: u32 = 16;

/// 启动早期调用一次；串口能力创建失败时静默返回（没有可用的输出通道）。
pub fn run<T: SyscallTransport>(runtime: &Runtime<T>) {
    let Ok(serial) = runtime.dev_ioport_create(SERIAL_BASE, SERIAL_PORTS) else {
        return;
    };
    emit_line(runtime, serial, b"PCI|probe=1");

    let Ok(config) = runtime.dev_ioport_create(CONFIG_BASE, CONFIG_PORTS) else {
        emit_line(runtime, serial, b"PCI|error=config");
        let _ = runtime.dev_destroy(serial);
        return;
    };

    let mut virtio = 0u64;
    let mut virtio_window: Option<(PciAddress, u64, u64)> = None;
    let mut other_address: Option<PciAddress> = None;
    let mut registry_failed = false;
    let mut registry = PciResourceRegistry::new();
    let enumerated = enumerate_bus(
        0,
        |address| PortPciConfig::new(runtime, config, address),
        |device| {
            if other_address.is_none() {
                other_address = Some(device.address);
            }
            if device.function.vendor_id == 0x1af4 {
                virtio += 1;
                if virtio_window.is_none() {
                    // 优先 64 位 MMIO BAR（QEMU 的 virtio 现代公共配置区）。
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
                        virtio_window = Some((device.address, base, size));
                    }
                }
            }
            let mut line = Line::new();
            line.text(b"PCI|dev=");
            line.hex(device.address.bus as u64, 2);
            line.byte(b':');
            line.hex(device.address.device as u64, 2);
            line.byte(b'.');
            line.hex(device.address.function as u64, 1);
            line.text(b" ven=");
            line.hex(device.function.vendor_id as u64, 4);
            line.text(b" dev=");
            line.hex(device.function.device_id as u64, 4);
            line.end();
            line.send(runtime, serial);
            // DG-7-1b-3：把真实 BAR 登记进资源表；重叠/重复设备即中止。
            registry
                .insert_function(device.address, &device.function)
                .inspect_err(|_| {
                    registry_failed = true;
                })
        },
    );
    let count = match enumerated {
        Ok(count) => count,
        Err(_) => {
            emit_line(
                runtime,
                serial,
                if registry_failed {
                    b"PCI|error=reg"
                } else {
                    b"PCI|error=enum"
                },
            );
            let _ = runtime.dev_destroy(config);
            let _ = runtime.dev_destroy(serial);
            return;
        }
    };

    let mut line = Line::new();
    line.text(b"PCI|count=");
    line.dec(count as u64);
    line.end();
    line.send(runtime, serial);

    let mut line = Line::new();
    line.text(b"PCI|virtio=");
    line.dec(virtio);
    line.end();
    line.send(runtime, serial);

    let mut line = Line::new();
    line.text(b"PCI|bars=");
    line.dec(registry.count() as u64);
    line.end();
    line.send(runtime, serial);

    // 真实 BAR 窗口归属：整窗可授权、多一字节拒绝、其他设备不继承该窗口。
    let (window, window_deny, window_other) = match virtio_window {
        Some((address, base, size)) => {
            let mut line = Line::new();
            line.text(b"PCI|vbar=");
            line.hex(base, 16);
            line.byte(b':');
            line.hex(size, 16);
            line.end();
            line.send(runtime, serial);
            (
                registry.authorize_memory(address, base, size),
                !registry.authorize_memory(address, base, size.saturating_add(1)),
                other_address.is_some_and(|other| registry.authorize_memory(other, base, size)),
            )
        }
        None => (false, false, false),
    };
    let mut line = Line::new();
    line.text(b"PCI|window=");
    line.byte(if window { b'1' } else { b'0' });
    line.text(b";wdeny=");
    line.byte(if window_deny { b'1' } else { b'0' });
    line.text(b";wother=");
    line.byte(if window_other { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);

    // DG-7-1c：打开窗口所在设备的命令寄存器内存解码（真驱动同样必须先做）。
    if let Some((address, _, _)) = virtio_window {
        let mut cfg = PortPciConfig::new(runtime, config, address);
        let command = cfg.read_u32(0x04).unwrap_or(0);
        let _ = cfg.write_u32(0x04, command | 0x6);
    }

    // 机制正例：RAM 窗口读回内核 ELF magic，证明映射后的用户可读性。
    let mut ram_value = 0u64;
    if let Ok(ram_cap) = runtime.dev_mmio_create(0x0100_0000, 0x1000) {
        let va = MMIO_VA + 0x10_0000;
        if runtime.dev_mmio_map(ram_cap, 0, va, 0x1000, false).is_ok() {
            ram_value = runtime.read_user_u64(va).unwrap_or(0);
            let _ = runtime.dev_mmio_unmap(ram_cap, va);
        }
        let _ = runtime.dev_destroy(ram_cap);
    }
    let mut line = Line::new();
    line.text(b"PCI|mram=");
    line.hex(ram_value, 16);
    line.end();
    line.send(runtime, serial);

    // 设备 BAR：窗口能力 → 只读映射 → 读取内容 → 负例 → 解除映射。
    let (device_value, mapped, denied, busy, unmapped) = match virtio_window {
        Some((_, base, size)) => match runtime.dev_mmio_create(base, size) {
            Ok(device) => {
                let mapping = runtime.dev_mmio_map(device, 0, MMIO_VA, size, false);
                // MMIO 寄存器按自然宽度访问：逐字节读只会得到低字节。
                let device_value = if mapping.is_ok() {
                    runtime
                        .read_user_u32(MMIO_VA + VIRTIO_COMMON_DEVICE_FEATURE)
                        .unwrap_or(0)
                } else {
                    0
                };
                // 窗口外与重复映射都必须拒绝。
                let denied = runtime
                    .dev_mmio_map(device, size, MMIO_VA, size, false)
                    .is_err()
                    && runtime
                        .dev_mmio_map(device, 0, MMIO_VA, size, false)
                        .is_err();
                // 映射存活期间设备不可销毁。
                let busy = runtime.dev_destroy(device).is_err();
                let unmapped = mapping.is_ok() && runtime.dev_mmio_unmap(device, MMIO_VA).is_ok();
                let _ = runtime.dev_destroy(device);
                (device_value, mapping.is_ok(), denied, busy, unmapped)
            }
            Err(_) => (0, false, false, false, false),
        },
        None => (0, false, false, false, false),
    };
    let mut line = Line::new();
    line.text(b"PCI|mmio=");
    line.hex(u64::from(device_value), 8);
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"PCI|mmap=");
    line.byte(if mapped { b'1' } else { b'0' });
    line.text(b";mdeny=");
    line.byte(if denied { b'1' } else { b'0' });
    line.text(b";mbusy=");
    line.byte(if busy { b'1' } else { b'0' });
    line.text(b";munmap=");
    line.byte(if unmapped { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);

    // DG-7-2：DMA 登记正例与生命周期反例。
    // 1 页 Segment 必然物理连续；登记后给出物理地址，重复登记/销毁被拒，
    // 映射后可写读，解除登记后才允许销毁。
    let mut dma_ok = false;
    let mut dma_dup = false;
    let mut dma_busy = false;
    let mut dma_roundtrip = false;
    let mut dma_unregistered = false;
    let mut dma_destroyed = false;
    if let (Ok(segment), Ok(self_cap)) =
        (runtime.memseg_create(1, DMA_RW), runtime.self_capability())
    {
        if let Ok(buffer) = runtime.dev_dma_register(segment, 0, 1, DmaDirection::FromDevice) {
            dma_ok = buffer.pages == 1 && buffer.phys != 0 && buffer.phys.is_multiple_of(4096);
            dma_dup = runtime
                .dev_dma_register(segment, 0, 1, DmaDirection::FromDevice)
                .is_err();
            dma_busy = runtime.memseg_destroy(segment).is_err();
            if runtime
                .memseg_map(segment, self_cap, 0, DMA_VA, 1, DMA_RW)
                .is_ok()
            {
                let pattern = 0x5aa5_c33c_1234_5678u64;
                dma_roundtrip = runtime
                    .write_user_bytes(DMA_VA, &pattern.to_le_bytes())
                    .is_ok()
                    && runtime.read_user_u64(DMA_VA).ok() == Some(pattern);
                let _ = runtime.memseg_unmap(self_cap, DMA_VA, 1);
            }
            dma_unregistered = runtime.dev_dma_unregister(segment).is_ok();
        }
        dma_destroyed = runtime.memseg_destroy(segment).is_ok();
    }
    let mut line = Line::new();
    line.text(b"PCI|dma=");
    line.byte(if dma_ok { b'1' } else { b'0' });
    line.text(b";ddup=");
    line.byte(if dma_dup { b'1' } else { b'0' });
    line.text(b";dbusy=");
    line.byte(if dma_busy { b'1' } else { b'0' });
    line.text(b";drd=");
    line.byte(if dma_roundtrip { b'1' } else { b'0' });
    line.text(b";dunreg=");
    line.byte(if dma_unregistered { b'1' } else { b'0' });
    line.text(b";ddrop=");
    line.byte(if dma_destroyed { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);

    // DG-7-2c：用 MMIO 映射与 DMA 登记搭一个最小 virtio-rng 队列，轮询读随机字节。
    if let Some((address, base, size)) = virtio_window {
        let rng = virtio_rng(runtime, config, address, base, size);
        let mut line = Line::new();
        line.text(b"PCI|rng=");
        line.byte(if rng.negotiated { b'1' } else { b'0' });
        line.text(b";rq=");
        line.dec(u64::from(rng.queue_size));
        line.text(b";rlen=");
        line.dec(u64::from(rng.length));
        line.text(b";rok=");
        line.byte(
            if rng.negotiated && rng.completed && rng.length == RNG_EXPECT_LEN {
                b'1'
            } else {
                b'0'
            },
        );
        line.end();
        line.send(runtime, serial);
        let mut line = Line::new();
        line.text(b"PCI|vq=");
        line.dec(u64::from(rng.vq_completions));
        line.text(b";vfull=");
        line.byte(if rng.vq_full { b'1' } else { b'0' });
        line.text(b";vbad=");
        line.byte(if rng.vq_bad { b'1' } else { b'0' });
        line.end();
        line.send(runtime, serial);
        let mut line = Line::new();
        line.text(b"PCI|rst=");
        line.byte(if rng.reset_ok { b'1' } else { b'0' });
        line.text(b";rbad=");
        line.byte(if rng.stale_rejected { b'1' } else { b'0' });
        line.text(b";reok=");
        line.byte(if rng.resumed { b'1' } else { b'0' });
        line.end();
        line.send(runtime, serial);
        let mut line = Line::new();
        line.text(b"PCI|chain=");
        line.byte(if rng.chain_ok { b'1' } else { b'0' });
        line.text(b";clen=");
        line.dec(u64::from(rng.chain_len));
        line.end();
        line.send(runtime, serial);
        let mut line = Line::new();
        line.text(b"PCI|mix=");
        line.byte(if rng.mixed_ok { b'1' } else { b'0' });
        line.text(b";mlen=");
        line.dec(u64::from(rng.mixed_len));
        line.end();
        line.send(runtime, serial);
    }

    // DG-7-2d：IRQ 观测接口 smoke（line 11 只建对象，不触发投递）。
    let mut irq_ok = false;
    let mut irq_dropped = 1u64;
    let mut irq_stormed = true;
    if let Ok((device, source)) = runtime.dev_irq_create(11) {
        if let Ok(status) = runtime.dev_irq_status(device) {
            irq_ok = status.delivered == 0 && status.dropped == 0 && !status.stormed;
            irq_dropped = status.dropped;
            irq_stormed = status.stormed;
        }
        let _ = runtime.dev_destroy(device);
        let _ = runtime.cap_drop(device);
        let _ = runtime.cap_drop(source);
    }
    let mut line = Line::new();
    line.text(b"PCI|irq=");
    line.byte(if irq_ok { b'1' } else { b'0' });
    line.text(b";irqdrop=");
    line.dec(irq_dropped);
    line.text(b";irqstorm=");
    line.byte(if irq_stormed { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);

    // DG-7-5a：驱动拆除 → 重新绑定。窗口、IRQ 与 DMA 都按“先回收、再重建”处理：
    // 旧 Capability 在对象销毁后不复活；同一资源可由新一代表重新授权。
    let mut rbind = false;
    let mut stale = false;
    if let Some((_, base, size)) = virtio_window {
        rbind = match runtime.dev_mmio_create(base, size) {
            Ok(first) => {
                let raw = first.as_raw();
                let mapped = runtime
                    .dev_mmio_map(first, 0, REBIND_VA, size, true)
                    .is_ok()
                    && runtime
                        .write_user_u32(REBIND_VA + RNG_DEVICE_FEATURE_SELECT, 0)
                        .is_ok()
                    && runtime
                        .read_user_u32(REBIND_VA + VIRTIO_COMMON_DEVICE_FEATURE)
                        .ok()
                        == Some(0x3000_0000);
                let _ = runtime.dev_mmio_unmap(first, REBIND_VA);
                let destroyed = runtime.dev_destroy(first).is_ok();
                // 旧句柄仍指向已删除的设备对象：映射与销毁都必须被拒（DeadDevice）。
                stale = Capability::from_raw(raw).is_ok_and(|cap| {
                    runtime
                        .dev_mmio_map(cap, 0, REBIND_VA, size, false)
                        .is_err()
                        && runtime.dev_destroy(cap).is_err()
                });
                let _ = runtime.cap_drop(first);
                let rebound = runtime.dev_mmio_create(base, size).is_ok_and(|second| {
                    let ok = runtime
                        .dev_mmio_map(second, 0, REBIND_VA, size, true)
                        .is_ok()
                        && runtime
                            .write_user_u32(REBIND_VA + RNG_DEVICE_FEATURE_SELECT, 0)
                            .is_ok()
                        && runtime
                            .read_user_u32(REBIND_VA + VIRTIO_COMMON_DEVICE_FEATURE)
                            .ok()
                            == Some(0x3000_0000);
                    let _ = runtime.dev_mmio_unmap(second, REBIND_VA);
                    let _ = runtime.dev_destroy(second);
                    let _ = runtime.cap_drop(second);
                    ok
                });
                mapped && destroyed && rebound
            }
            Err(_) => false,
        };
    }

    let mut irq_rebind = false;
    if let Ok((device, source)) = runtime.dev_irq_create(11) {
        let raw = device.as_raw();
        let destroyed = runtime.dev_destroy(device).is_ok();
        let old_dead =
            Capability::from_raw(raw).is_ok_and(|cap| runtime.dev_irq_status(cap).is_err());
        // 先释放旧一代的两个 Capability，再让新一代替换（槽位预算内重绑）。
        let _ = runtime.cap_drop(device);
        let _ = runtime.cap_drop(source);
        let fresh = runtime.dev_irq_create(11).is_ok_and(|(device, source)| {
            let zero = runtime.dev_irq_status(device).is_ok_and(|status| {
                status.delivered == 0 && status.dropped == 0 && !status.stormed
            });
            let _ = runtime.dev_destroy(device);
            let _ = runtime.cap_drop(device);
            let _ = runtime.cap_drop(source);
            zero
        });
        irq_rebind = destroyed && old_dead && fresh;
    }

    let mut dma_epoch = false;
    if let Ok(segment) = runtime.memseg_create(1, DMA_RW) {
        let first = runtime.dev_dma_register(segment, 0, 1, DmaDirection::FromDevice);
        let released = runtime.dev_dma_unregister(segment).is_ok();
        let second = runtime.dev_dma_register(segment, 0, 1, DmaDirection::FromDevice);
        dma_epoch = released
            && first.as_ref().is_ok_and(|first| {
                second
                    .as_ref()
                    .is_ok_and(|second| second.epoch > first.epoch)
            });
        let _ = runtime.dev_dma_unregister(segment);
        let _ = runtime.memseg_destroy(segment);
        let _ = runtime.cap_drop(segment);
    }
    let mut line = Line::new();
    line.text(b"PCI|rbind=");
    line.byte(if rbind { b'1' } else { b'0' });
    line.text(b";stale=");
    line.byte(if stale { b'1' } else { b'0' });
    line.text(b";irqrb=");
    line.byte(if irq_rebind { b'1' } else { b'0' });
    line.text(b";depoch=");
    line.byte(if dma_epoch { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);

    // 负例：窄能力（仅地址端口）对数据端口的 4 字节访问必须被内核拒绝。
    let denied = match runtime.dev_ioport_create(CONFIG_BASE, NARROW_PORTS) {
        Ok(narrow) => {
            let blocked = runtime.dev_ioport_in32(narrow, CONFIG_BASE + 4).is_err()
                && runtime
                    .dev_ioport_out32(narrow, CONFIG_BASE + 4, 0)
                    .is_err();
            let _ = runtime.dev_destroy(narrow);
            blocked
        }
        Err(_) => false,
    };
    let mut line = Line::new();
    line.text(b"PCI|deny=");
    line.byte(if denied { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);

    let mut line = Line::new();
    line.text(b"PCI|done=1");
    line.end();
    line.send(runtime, serial);

    let _ = runtime.dev_destroy(config);
    let _ = runtime.dev_destroy(serial);
}

/// DG-7-2c：一次最小 virtio-rng 请求的见证。
struct RngWitness {
    negotiated: bool,
    queue_size: u16,
    completed: bool,
    length: u32,
    vq_completions: u32,
    vq_full: bool,
    vq_bad: bool,
    reset_ok: bool,
    stale_rejected: bool,
    resumed: bool,
    /// DG-7-3b：双描述符链的完成与写入总长。
    chain_ok: bool,
    chain_len: u32,
    /// DG-7-3c：只读头 + 可写尾的混合链，`len` 只计可写段。
    mixed_ok: bool,
    mixed_len: u32,
}

/// DG-7-4a：复位后重新协商 `VIRTIO_F_VERSION_1`，返回 `FEATURES_OK` 是否成立。
fn negotiate<T: SyscallTransport>(runtime: &Runtime<T>, common: u64) -> bool {
    let status = |runtime: &Runtime<T>| runtime.read_user_u8(common + RNG_DEVICE_STATUS).ok();
    let mut ok = runtime.write_user_u8(common + RNG_DEVICE_STATUS, 0).is_ok()
        && status(runtime) == Some(0)
        && runtime.write_user_u8(common + RNG_DEVICE_STATUS, 1).is_ok()
        && runtime.write_user_u8(common + RNG_DEVICE_STATUS, 3).is_ok()
        && runtime
            .write_user_u32(common + RNG_DEVICE_FEATURE_SELECT, 1)
            .is_ok();
    ok &= runtime
        .read_user_u32(common + RNG_DEVICE_FEATURE)
        .is_ok_and(|high| high & 1 != 0);
    ok &= runtime
        .write_user_u32(common + RNG_DRIVER_FEATURE_SELECT, 0)
        .is_ok()
        && runtime
            .write_user_u32(common + RNG_DRIVER_FEATURE, 0)
            .is_ok()
        && runtime
            .write_user_u32(common + RNG_DRIVER_FEATURE_SELECT, 1)
            .is_ok()
        && runtime
            .write_user_u32(common + RNG_DRIVER_FEATURE, 1)
            .is_ok()
        && runtime
            .write_user_u8(common + RNG_DEVICE_STATUS, 0x0b)
            .is_ok();
    ok && status(runtime).is_some_and(|value| value & 8 != 0)
}

/// DG-7-3：完成轮询结果。
enum PollOutcome {
    Done(Completion),
    Timeout,
    Invalid,
}

fn poll_completion<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
) -> PollOutcome {
    for _ in 0..2_000_000 {
        match queue.poll(runtime) {
            Ok(Some(completion)) => return PollOutcome::Done(completion),
            Ok(None) => {}
            Err(_) => return PollOutcome::Invalid,
        }
    }
    PollOutcome::Timeout
}

/// 分配 1 页 Segment、登记为 DMA 缓冲并映射到 `va`。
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
            return None;
        }
    };
    if runtime
        .memseg_map(segment, self_cap, 0, va, 1, DMA_RW)
        .is_err()
    {
        let _ = runtime.dev_dma_unregister(segment);
        let _ = runtime.memseg_destroy(segment);
        return None;
    }
    Some((segment, buffer.phys))
}

fn release_dma_page<T: SyscallTransport>(
    runtime: &Runtime<T>,
    self_cap: Capability,
    segment: Capability,
    va: u64,
) {
    let _ = runtime.memseg_unmap(self_cap, va, 1);
    let _ = runtime.dev_dma_unregister(segment);
    let _ = runtime.memseg_destroy(segment);
}

/// DG-7-2c：经已授权 MMIO 窗口与 DMA 登记驱动 `virtio-rng` 队列 0，轮询一个请求。
///
/// 只接受 `VIRTIO_F_VERSION_1`；desc/avail/used/data 各占一页 DMA 缓冲。
fn virtio_rng<T: SyscallTransport>(
    runtime: &Runtime<T>,
    config: Capability,
    address: PciAddress,
    base: u64,
    size: u64,
) -> RngWitness {
    let mut witness = RngWitness {
        negotiated: false,
        queue_size: 0,
        completed: false,
        length: 0,
        vq_completions: 0,
        vq_full: false,
        vq_bad: false,
        reset_ok: false,
        stale_rejected: false,
        resumed: false,
        chain_ok: false,
        chain_len: 0,
        mixed_ok: false,
        mixed_len: 0,
    };
    // 设备 DMA 需要 MEM + BUS MASTER。
    let mut cfg = PortPciConfig::new(runtime, config, address);
    let command = cfg.read_u32(0x04).unwrap_or(0);
    if cfg.write_u32(0x04, command | 0x6).is_none() {
        return witness;
    }
    let Ok(window) = runtime.dev_mmio_create(base, size) else {
        return witness;
    };
    let mapped = runtime
        .dev_mmio_map(window, 0, RNG_COMMON_VA, 0x1000, true)
        .is_ok()
        && runtime
            .dev_mmio_map(window, 0x3000, RNG_NOTIFY_VA, 0x1000, true)
            .is_ok();
    if !mapped {
        let _ = runtime.dev_destroy(window);
        return witness;
    }
    let common = RNG_COMMON_VA;
    // 复位、ACKNOWLEDGE|DRIVER，并只接受 VERSION_1。
    witness.negotiated = negotiate(runtime, common);
    if witness.negotiated {
        let Ok(self_cap) = runtime.self_capability() else {
            witness.negotiated = false;
            let _ = runtime.dev_mmio_unmap(window, RNG_COMMON_VA);
            let _ = runtime.dev_mmio_unmap(window, RNG_NOTIFY_VA);
            let _ = runtime.dev_destroy(window);
            return witness;
        };
        let specs = [
            (RNG_DESC_VA, DmaDirection::ToDevice),
            (RNG_AVAIL_VA, DmaDirection::ToDevice),
            (RNG_USED_VA, DmaDirection::FromDevice),
            (RNG_DATA_VA, DmaDirection::FromDevice),
        ];
        let mut pages: [Option<(Capability, u64)>; 4] = [None; 4];
        for (index, (va, direction)) in specs.iter().enumerate() {
            match dma_page(runtime, self_cap, *va, *direction) {
                Some(page) => pages[index] = Some(page),
                None => break,
            }
        }
        if pages.iter().all(Option::is_some) {
            let (_, desc_phys) = pages[0].unwrap();
            let (_, avail_phys) = pages[1].unwrap();
            let (_, used_phys) = pages[2].unwrap();
            let (_, data_phys) = pages[3].unwrap();
            if let Ok(mut queue) = VirtQueue::new(
                runtime,
                common,
                RNG_NOTIFY_VA,
                RNG_DESC_VA,
                desc_phys,
                RNG_AVAIL_VA,
                avail_phys,
                RNG_USED_VA,
                used_phys,
            ) {
                witness.queue_size = queue.size();
                let driver_ok = runtime
                    .write_user_u8(common + RNG_DEVICE_STATUS, 0x0f)
                    .is_ok();
                if driver_ok {
                    // 单请求：完成 id/len 必须匹配。
                    let slot = queue.next_slot();
                    let buffer = data_phys + u64::from(slot) * u64::from(RNG_LEN);
                    if queue.submit(runtime, buffer, RNG_LEN).is_ok()
                        && queue.notify(runtime).is_ok()
                    {
                        if let PollOutcome::Done(completion) = poll_completion(runtime, &mut queue)
                        {
                            witness.completed = completion.id == slot;
                            witness.length = completion.len;
                        }
                    }
                    // 填满队列 → 第 9 个请求必须 Again；全部完成后回收并复用两个槽。
                    let mut filled = 0u32;
                    loop {
                        let slot = queue.next_slot();
                        let buffer = data_phys + u64::from(slot) * u64::from(RNG_LEN);
                        match queue.submit(runtime, buffer, RNG_LEN) {
                            Ok(_) => {
                                filled += 1;
                                if filled > u32::from(queue.size()) {
                                    witness.vq_bad = true;
                                    break;
                                }
                            }
                            Err(Error::Again) => break,
                            Err(_) => {
                                witness.vq_bad = true;
                                break;
                            }
                        }
                    }
                    witness.vq_full = filled == u32::from(queue.size());
                    if queue.notify(runtime).is_ok() {
                        let mut seen = [false; MAX_TRACKED_DESCRIPTORS];
                        for _ in 0..filled {
                            match poll_completion(runtime, &mut queue) {
                                PollOutcome::Done(completion) => {
                                    let index = usize::from(completion.id);
                                    if completion.id >= queue.size()
                                        || completion.len != RNG_LEN
                                        || seen[index]
                                    {
                                        witness.vq_bad = true;
                                    } else {
                                        seen[index] = true;
                                        witness.vq_completions += 1;
                                    }
                                }
                                _ => {
                                    witness.vq_bad = true;
                                    break;
                                }
                            }
                        }
                    }
                    for _ in 0..2 {
                        let slot = queue.next_slot();
                        let buffer = data_phys + u64::from(slot) * u64::from(RNG_LEN);
                        match queue.submit(runtime, buffer, RNG_LEN) {
                            Ok(_) if queue.notify(runtime).is_ok() => {
                                match poll_completion(runtime, &mut queue) {
                                    PollOutcome::Done(completion)
                                        if completion.id == slot && completion.len == RNG_LEN =>
                                    {
                                        witness.vq_completions += 1;
                                    }
                                    _ => witness.vq_bad = true,
                                }
                            }
                            _ => witness.vq_bad = true,
                        }
                    }

                    // DG-7-4a：设备复位 → 队列 reset → 重新协商 → 重新编程 → DRIVER_OK。
                    // 复位后模拟一条迟到的旧代次完成（id 在范围内但未提交），必须拒绝；
                    // 清零队列状态后新的请求应正常完成。
                    if runtime.write_user_u8(common + RNG_DEVICE_STATUS, 0).is_ok()
                        && queue.reset(runtime).is_ok()
                        && negotiate(runtime, common)
                        && queue.reprogram(runtime).is_ok()
                        && runtime
                            .write_user_u8(common + RNG_DEVICE_STATUS, 0x0f)
                            .is_ok()
                    {
                        witness.reset_ok = true;
                        let _ = runtime.write_user_u32(RNG_USED_VA + 4, 0);
                        let _ = runtime.write_user_u32(RNG_USED_VA + 8, RNG_LEN);
                        let _ = runtime.write_user_u16(RNG_USED_VA + 2, 1);
                        witness.stale_rejected =
                            matches!(queue.poll(runtime), Err(Error::InvalidResponse));
                        if queue.reset(runtime).is_ok() {
                            let slot = queue.next_slot();
                            let buffer = data_phys + u64::from(slot) * u64::from(RNG_LEN);
                            if queue.submit(runtime, buffer, RNG_LEN).is_ok()
                                && queue.notify(runtime).is_ok()
                            {
                                if let PollOutcome::Done(completion) =
                                    poll_completion(runtime, &mut queue)
                                {
                                    witness.resumed =
                                        completion.id == slot && completion.len == RNG_LEN;
                                }
                            }
                        }
                    }

                    // DG-7-3b：两个 8 字节 WRITE 描述符组成的链，一次请求跨两槽。
                    // used.len 必须是整条链的写入总量；头下标完成后两槽一并释放。
                    let head = queue.next_slot();
                    let second = (head + 1) % queue.size();
                    let half = RNG_LEN / 2;
                    if queue
                        .submit_chain(
                            runtime,
                            &[
                                (data_phys + u64::from(head) * u64::from(RNG_LEN), half),
                                (data_phys + u64::from(second) * u64::from(RNG_LEN), half),
                            ],
                        )
                        .is_ok()
                        && queue.notify(runtime).is_ok()
                        && let PollOutcome::Done(completion) = poll_completion(runtime, &mut queue)
                    {
                        witness.chain_ok = completion.id == head && completion.len == RNG_LEN;
                        witness.chain_len = completion.len;
                    }

                    // DG-7-3c：设备只读头 + 可写尾的混合链；used.len 只计可写段。
                    let head = queue.next_slot();
                    let second = (head + 1) % queue.size();
                    if queue
                        .submit_chain_mixed(
                            runtime,
                            &[
                                (
                                    data_phys + u64::from(head) * u64::from(RNG_LEN),
                                    half,
                                    false,
                                ),
                                (
                                    data_phys + u64::from(second) * u64::from(RNG_LEN),
                                    half,
                                    true,
                                ),
                            ],
                        )
                        .is_ok()
                        && queue.notify(runtime).is_ok()
                        && let PollOutcome::Done(completion) = poll_completion(runtime, &mut queue)
                    {
                        witness.mixed_ok = completion.id == head && completion.len == half;
                        witness.mixed_len = completion.len;
                    }
                }
            }
        }
        // 先复位设备，再回收 DMA 与窗口。
        let _ = runtime.write_user_u8(common + RNG_DEVICE_STATUS, 0);
        for (index, page) in pages.iter().enumerate() {
            if let Some((segment, _)) = page {
                release_dma_page(runtime, self_cap, *segment, specs[index].0);
            }
        }
    }
    let _ = runtime.dev_mmio_unmap(window, RNG_COMMON_VA);
    let _ = runtime.dev_mmio_unmap(window, RNG_NOTIFY_VA);
    let _ = runtime.dev_destroy(window);
    witness
}

fn emit_line<T: SyscallTransport>(runtime: &Runtime<T>, cap: Capability, text: &[u8]) {
    let mut line = Line::new();
    line.text(text);
    line.end();
    line.send(runtime, cap);
}

/// 定长栈缓冲（no_std，无 `format!`）。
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
                return;
            }
        }
    }
}
