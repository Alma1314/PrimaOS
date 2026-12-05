//! DRV-3a：真实 QEMU 内的最小 virtio-blk 只读探针（`blk-probe` 构建特性）。
//!
//! 在不并入默认镜像的独立设备测试调用中：经授权端口枚举 PCI、找到
//! `virtio-blk-pci`、映射其现代 MMIO 窗口、协商 `VIRTIO_F_VERSION_1`、建立
//! 队列 0 与 DMA 缓冲，提交「请求头（设备只读）+ 512 B 数据 + 1 B 状态」的
//! 三描述符链，核对已知模式、状态字节与容量。
//!
//! DRV-3b 追加写/flush/越界；DRV-3c 追加只读特征拒绝、写故障注入、有界超时与
//! 复位后旧请求不复活的状态机。
//!
//! 结果以 `BLK|` 行写到 COM1；默认镜像与 `test-pci` 的事件不变。

use prima_runtime::{
    Capability, Error, Rights, Runtime, SyscallTransport,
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
/// `VIRTIO_BLK_F_RO`：设备声明只读（低 32 位 bit 5）。
const BLK_F_RO: u32 = 1 << 5;
/// 请求头 + 数据 + 状态 = 设备可写 512 数据 + 1 状态。
const READ_USED_LEN: u32 = 513;
const SECTORS: &[u64] = &[0, 9];
/// `SegMapR | SegMapW`。
const DMA_RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
/// 正常请求的有界轮询预算；超时测试用更小的固定预算。
const READ_POLLS: u32 = 2_000_000;
const TIMEOUT_POLLS: u32 = 100_000;
/// DRV-3d：物理有界唤醒的 tick 预算（100 Hz，最多约 500 ms）。
const IRQ_WAIT_TICKS: u64 = 50;
/// 现代 virtio-pci ISR 状态字节（读即清除电平中断）。
const ISR_OFFSET: u64 = 0x1000;

/// 一条请求在 CTRL 页内的头/数据/状态布局。
#[derive(Clone, Copy)]
struct ReqLayout {
    header: u64,
    data: u64,
    status: u64,
}

/// 主请求布局（沿用既有偏移）。
const PRIMARY_LAYOUT: ReqLayout = ReqLayout {
    header: REQ_HEADER,
    data: REQ_DATA,
    status: REQ_STATUS,
};
/// 第二个并发请求布局（同一 CTRL 页内，不覆盖主布局）。
const AUX_LAYOUT: ReqLayout = ReqLayout {
    header: 2100,
    data: 2116,
    status: 2628,
};

/// 块请求的明确故障状态；进入终态后不再静默重试。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlkFault {
    /// 有界轮询耗尽仍无完成。
    Timeout,
    /// 设备声明 `VIRTIO_BLK_F_RO`，驱动在提交前拒绝写/flush。
    ReadOnly,
    /// 完成与已提交请求不匹配（外来 id、非法完成）。
    BadCompletion,
    /// 设备/队列复位使在途请求作废；旧请求不得复活。
    Reset,
}

/// 一条请求的有界轮询状态机（[`BlkFault`] 为终态）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestState {
    /// 已提交；`generation` 绑定提交时的队列代次，`polls_left` 为剩余预算。
    Waiting { generation: u32, polls_left: u32 },
    /// 已完成；状态字节由调用者按请求类型解释（非 0 是设备的确定拒绝）。
    Done { len: u32, status: u8 },
    /// 明确故障终态。
    Failed(BlkFault),
}

impl RequestState {
    fn submitted(generation: u32, budget: u32) -> Self {
        Self::Waiting {
            generation,
            polls_left: budget,
        }
    }

    fn failed(fault: BlkFault) -> Self {
        Self::Failed(fault)
    }

    /// 一次无完成的轮询：扣减预算，耗尽即确定超时；终态不再变化。
    fn on_empty_poll(self) -> Self {
        match self {
            Self::Waiting {
                generation,
                polls_left,
            } if polls_left > 1 => Self::Waiting {
                generation,
                polls_left: polls_left - 1,
            },
            Self::Waiting { .. } => Self::Failed(BlkFault::Timeout),
            other => other,
        }
    }

    /// 完成回调：代次不符即拒绝（旧代次完成不得被接受）。
    fn on_completion(self, generation: u32, len: u32, status: u8) -> Self {
        match self {
            Self::Waiting {
                generation: expected,
                ..
            } if expected == generation => Self::Done { len, status },
            Self::Waiting { .. } => Self::Failed(BlkFault::BadCompletion),
            other => other,
        }
    }

    /// 设备/队列复位：在途请求进入明确故障，旧完成不能复活它。
    fn on_reset(self) -> Self {
        match self {
            Self::Waiting { .. } => Self::Failed(BlkFault::Reset),
            other => other,
        }
    }
}

/// 写/flush 矩阵的判定：可写要求成功且无拒绝；只读要求真实拒绝且无写路径成功。
fn write_matrix_ok(
    ro: bool,
    rej: bool,
    write_ok: bool,
    flush_ok: bool,
    reread_ok: bool,
    wfault_ok: bool,
) -> bool {
    if ro {
        rej && !write_ok && !flush_ok && !reread_ok
    } else {
        !rej && write_ok && flush_ok && reread_ok && wfault_ok
    }
}

/// 驱动侧写/flush 准入：只读设备一律在提交前拒绝，不静默重试。
fn write_fault(device_features: u32, kind: u32) -> Option<BlkFault> {
    if device_features & BLK_F_RO != 0 && (kind == BLK_T_OUT || kind == BLK_T_FLUSH) {
        Some(BlkFault::ReadOnly)
    } else {
        None
    }
}

/// 最小块服务的操作形状（不含 RedoxFS、缓存或重试策略）。
///
/// `Write`/`Flush` 属于接口形状与 host 归属测试；当前 QEMU 探针的多在途路径只发读。
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlkOp {
    Read { sector: u64 },
    Write { sector: u64 },
    Flush,
}

/// 在线请求的归属：token、队列代次、描述符头与操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlkOutstanding {
    token: u32,
    generation: u32,
    head: u16,
    op: BlkOp,
}

/// 一次归属匹配的完成；非 0 状态是设备错误，不是非法完成。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlkCompletion {
    token: u32,
    op: BlkOp,
    len: u32,
    status: u8,
}

/// 归属/代次层的确定错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlkServiceError {
    Full,
    UnknownHead,
    StaleGeneration,
}

const MAX_BLOCK_REQUESTS: usize = 4;

/// 最小块服务形状：请求归属 (token, generation, head) 与完成匹配。
///
/// 完成只按头描述符与代次归属；旧代次或未知头的完成被拒绝，复位使其在途
/// 请求整体作废。不实现持久化、缓存、重试或 RedoxFS 语义。
struct BlockService {
    slots: [Option<BlkOutstanding>; MAX_BLOCK_REQUESTS],
    generation: u32,
    next_token: u32,
}

impl BlockService {
    fn new(generation: u32) -> Self {
        Self {
            slots: [None; MAX_BLOCK_REQUESTS],
            generation,
            next_token: 1,
        }
    }

    /// 为一条已提交链登记归属，返回调用者 token；表满返回 `Full`。
    fn enqueue(&mut self, head: u16, op: BlkOp) -> Result<u32, BlkServiceError> {
        let slot = self
            .slots
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or(BlkServiceError::Full)?;
        let token = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        *slot = Some(BlkOutstanding {
            token,
            generation: self.generation,
            head,
            op,
        });
        Ok(token)
    }

    /// 用队列代次与头描述符匹配完成；旧代次与未知头不改变任何归属。
    fn complete(
        &mut self,
        generation: u32,
        head: u16,
        len: u32,
        status: u8,
    ) -> Result<BlkCompletion, BlkServiceError> {
        if generation != self.generation {
            return Err(BlkServiceError::StaleGeneration);
        }
        let index = self
            .slots
            .iter()
            .position(|slot| slot.is_some_and(|outstanding| outstanding.head == head))
            .ok_or(BlkServiceError::UnknownHead)?;
        let outstanding = self.slots[index].take().expect("position matched a slot");
        Ok(BlkCompletion {
            token: outstanding.token,
            op: outstanding.op,
            len,
            status,
        })
    }

    /// 新代次发布：丢弃全部在途归属，返回丢弃数；旧完成随后被拒绝。
    ///
    /// QEMU 路径复位对象是 `VirtQueue`；此方法由 host 测试覆盖归属作废语义。
    #[allow(dead_code)]
    fn reset(&mut self, generation: u32) -> usize {
        self.generation = generation;
        let mut dropped = 0;
        for slot in &mut self.slots {
            if slot.take().is_some() {
                dropped += 1;
            }
        }
        dropped
    }

    fn outstanding(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_some()).count()
    }
}

/// 读取设备 offered features 的低 32 位（`device_feature_select = 0`）。
fn device_features_low<T: SyscallTransport>(runtime: &Runtime<T>, common: u64) -> Option<u32> {
    runtime
        .write_user_u32(common + DEVICE_FEATURE_SELECT, 0)
        .ok()?;
    runtime.read_user_u32(common + DEVICE_FEATURE).ok()
}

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
    ro: bool,
    rej: bool,
    features_low: u32,
    wfault_ok: bool,
    wfault_status: u8,
    timeout_ok: bool,
    timeout_ticks: u32,
    reset_ok: bool,
    stale_rejected: bool,
    resume_ok: bool,
    multi_ok: bool,
    multi_reqs: u32,
    multi_ord: u8,
    irq_ok: bool,
    irq_line: u8,
    irq_delivered: u64,
    irq_ticks: u64,
    irq_completion: bool,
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
        ro: false,
        rej: false,
        features_low: 0,
        wfault_ok: false,
        wfault_status: 0xff,
        timeout_ok: false,
        timeout_ticks: 0,
        reset_ok: false,
        stale_rejected: false,
        resume_ok: false,
        multi_ok: false,
        multi_reqs: 0,
        multi_ord: 0,
        irq_ok: false,
        irq_line: 0,
        irq_delivered: 0,
        irq_ticks: 0,
        irq_completion: false,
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
        // DRV-3d：PCI 配置 0x3c 的低字节是 BIOS 分配的 INTx 线；0 表示未分配。
        let irq_line = cfg
            .read_u32(0x3c)
            .map(|word| (word & 0xff) as u8)
            .unwrap_or(0);
        if size >= MIN_WINDOW && read_disk(runtime, base, size, irq_line, &mut witness) {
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
    // DRV-3c：只读特征与写/flush 驱动侧拒绝。`rej` 只在真实提交路径经
    // `write_fault(设备 features, kind)` 拒绝时置位，不是合成正控制。
    let mut line = Line::new();
    line.text(b"BLK|ro=");
    line.byte(if witness.ro { b'1' } else { b'0' });
    line.text(b";rej=");
    line.byte(if witness.rej { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|wfault=");
    line.byte(if witness.wfault_ok { b'1' } else { b'0' });
    line.text(b";fst=");
    line.dec(u64::from(witness.wfault_status));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|timeout=");
    line.byte(if witness.timeout_ok { b'1' } else { b'0' });
    line.text(b";tck=");
    line.dec(u64::from(witness.timeout_ticks));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|reset=");
    line.byte(if witness.reset_ok { b'1' } else { b'0' });
    line.text(b";rvie=");
    line.byte(if witness.stale_rejected { b'1' } else { b'0' });
    line.text(b";reok=");
    line.byte(if witness.resume_ok { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);
    // 稳定见证行只放确定性字段；完成顺序、IRQ 线与投递/tick 计数是环境/时序
    // 动态量，放到不以 `BLK|` 开头的诊断行，不参与两轮逐字节比较。
    let mut line = Line::new();
    line.text(b"BLK|multi=");
    line.byte(if witness.multi_ok { b'1' } else { b'0' });
    line.text(b";req=");
    line.dec(u64::from(witness.multi_reqs));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLKDIAG|multi_ord=");
    line.dec(u64::from(witness.multi_ord));
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLK|irq=");
    line.byte(if witness.irq_ok { b'1' } else { b'0' });
    line.text(b";iok=");
    line.byte(if witness.irq_completion { b'1' } else { b'0' });
    line.end();
    line.send(runtime, serial);
    let mut line = Line::new();
    line.text(b"BLKDIAG|irq_line=");
    line.dec(u64::from(witness.irq_line));
    line.text(b";del=");
    line.dec(witness.irq_delivered);
    line.text(b";itck=");
    line.dec(witness.irq_ticks);
    line.end();
    line.send(runtime, serial);
    // 可写盘要求写/flush/读回与越界写故障全部成立且没有拒绝；只读盘要求真实
    // 拒绝且从未走设备写路径（`write/flush/reread` 行保持 0，状态字节未触碰）。
    let write_path_ok = write_matrix_ok(
        witness.ro,
        witness.rej,
        witness.write_ok,
        witness.flush_ok,
        witness.reread_ok,
        witness.wfault_ok,
    );
    let mut line = Line::new();
    line.text(b"BLK|done=");
    line.byte(
        if witness.found
            && witness.read_ok == SECTORS.len() as u32
            && !witness.bad
            && write_path_ok
            && witness.bound_ok
            && witness.timeout_ok
            && witness.reset_ok
            && witness.stale_rejected
            && witness.resume_ok
            && witness.multi_ok
            && witness.irq_completion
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
    irq_line: u8,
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
        // DRV-3c：在协商后读取 offered features 低 32 位，识别只读设备。
        if let Some(features) = device_features_low(runtime, BLK_MMIO_VA + COMMON_OFFSET) {
            witness.features_low = features;
            witness.ro = features & BLK_F_RO != 0;
        }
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
    let ok = prepared && drive_queue(runtime, witness, &mut released, irq_line);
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
    irq_line: u8,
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
        let done = match await_completion(runtime, &mut queue, head, READ_POLLS) {
            RequestState::Done { len, status } => {
                witness.last_len = len;
                witness.last_status = status;
                (len, status)
            }
            _ => return false,
        };
        let (len, status) = done;
        witness.stage = 9;
        witness.last_len = len;
        witness.last_status = status;
        if len != READ_USED_LEN || status != 0 {
            return false;
        }
        if !sector_matches(runtime, sector) {
            witness.bad = true;
            return false;
        }
        witness.stage = 10;
        witness.read_ok += 1;
    }

    // DRV-3b/c：写扇区 1/2 → flush → 读回核对。
    //
    // 准入由**真实提交路径**用设备 offered features 调用 `write_fault` 决定：
    // 仅当它拒绝时，本次写类请求才不提交且置 `rej`；`rej` 只来自真实拒绝。
    let write_denied = write_fault(witness.features_low, BLK_T_OUT).is_some();
    let flush_denied = write_fault(witness.features_low, BLK_T_FLUSH).is_some();
    if write_denied {
        // 状态字节保持 0xFF，不向设备发送写请求。
        witness.rej = true;
    } else {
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
    }
    if flush_denied {
        witness.rej = true;
    } else {
        witness.flush_ok = submit_request(runtime, &mut queue, ctrl_phys, BLK_T_FLUSH, 0, &[])
            .is_some_and(|(len, status)| {
                witness.flush_len = len;
                status == 0 && len == 1
            });
        if !witness.flush_ok {
            return false;
        }
    }
    // 读回只在写实际发生时核对驱动模式；只读设备保持跳过。
    if !write_denied {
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
    }
    // 越界读：容量之上的扇区必须由设备以非 0 状态拒绝，而不是静默成功。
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
    if !witness.bound_ok {
        return false;
    }
    // DRV-3c：写故障注入（越界写）。设备必须以非 0 状态拒绝，请求本身仍需
    // 正常完成（不得悬挂或被静默重试）；`used.len` 不作约束。
    if !write_denied {
        witness.wfault_ok = fill_sector(runtime, REQ_DATA, witness.capacity, written_byte)
            && submit_request(
                runtime,
                &mut queue,
                ctrl_phys,
                BLK_T_OUT,
                witness.capacity,
                &[(REQ_DATA, SECTOR_BYTES as u32, false)],
            )
            .is_some_and(|(_, status)| {
                witness.wfault_status = status;
                status != 0
            });
        if !witness.wfault_ok {
            return false;
        }
    }
    // DRV-3d：队列深度 >1 的多在途请求与完成归属。
    if !multi_inflight_test(runtime, &mut queue, witness, ctrl_phys) {
        return false;
    }
    // DRV-3d：IRQ 观测 + 物理有界唤醒完成（只读盘同样执行）。
    if !irq_completion_test(runtime, &mut queue, witness, ctrl_phys, irq_line) {
        return false;
    }
    // DRV-3c：有界超时与复位后旧请求不复活（只读盘同样执行）。
    exercise_timeout_and_reset(runtime, &mut queue, witness, common, ctrl_phys)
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
    match await_completion(runtime, queue, head, READ_POLLS) {
        RequestState::Done { len, status } => Some((len, status)),
        _ => None,
    }
}

/// 在指定布局写入一个 `VIRTIO_BLK_T_IN` 请求头与 0xFF 状态字节。
fn prepare_read_at<T: SyscallTransport>(
    runtime: &Runtime<T>,
    layout: ReqLayout,
    sector: u64,
) -> bool {
    runtime
        .write_user_u32(CTRL_VA + layout.header, BLK_T_IN)
        .is_ok()
        && runtime
            .write_user_u32(CTRL_VA + layout.header + 4, 0)
            .is_ok()
        && runtime
            .write_user_u32(CTRL_VA + layout.header + 8, sector as u32)
            .is_ok()
        && runtime
            .write_user_u32(CTRL_VA + layout.header + 12, (sector >> 32) as u32)
            .is_ok()
        && runtime.write_user_u8(CTRL_VA + layout.status, 0xff).is_ok()
}

/// 主布局的读请求头（扇区 0）与 0xFF 状态字节。
fn prepare_read<T: SyscallTransport>(runtime: &Runtime<T>, sector: u64) -> bool {
    prepare_read_at(runtime, PRIMARY_LAYOUT, sector)
}

/// 在指定布局提交一条「只读头 + 512 B 数据 + 状态」的读链（不通知）。
fn submit_read_at<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
    ctrl_phys: u64,
    layout: ReqLayout,
) -> Result<u16, Error> {
    queue.submit_chain_mixed(
        runtime,
        &[
            (ctrl_phys + layout.header, 16, false),
            (ctrl_phys + layout.data, SECTOR_BYTES as u32, true),
            (ctrl_phys + layout.status, 1, true),
        ],
    )
}

/// 主布局的读链提交。
fn submit_read<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
    ctrl_phys: u64,
) -> Result<u16, Error> {
    submit_read_at(runtime, queue, ctrl_phys, PRIMARY_LAYOUT)
}

/// DRV-3d：两个请求同时驻留、提交后统一通知一次。
///
/// 完成按头描述符归属到 token/操作（完成顺序由设备决定）；每次完成都校验
/// 代次、整链长度、状态与扇区模式。见证 `BLK|multi=` 记录完成数与首完成顺序。
fn multi_inflight_test<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
    witness: &mut BlkWitness,
    ctrl_phys: u64,
) -> bool {
    if !prepare_read_at(runtime, PRIMARY_LAYOUT, 0) || !prepare_read_at(runtime, AUX_LAYOUT, 9) {
        return false;
    }
    let Ok(head_a) = submit_read_at(runtime, queue, ctrl_phys, PRIMARY_LAYOUT) else {
        return false;
    };
    let Ok(head_b) = submit_read_at(runtime, queue, ctrl_phys, AUX_LAYOUT) else {
        return false;
    };
    if head_a == head_b {
        return false;
    }
    let mut service = BlockService::new(queue.generation());
    if service.enqueue(head_a, BlkOp::Read { sector: 0 }).is_err()
        || service.enqueue(head_b, BlkOp::Read { sector: 9 }).is_err()
    {
        return false;
    }
    if queue.notify(runtime).is_err() {
        return false;
    }
    let mut completed = 0u32;
    let mut first_was_a = false;
    for _ in 0..READ_POLLS {
        match queue.poll(runtime) {
            Ok(Some(done)) => {
                let (layout, sector) = if done.id == head_a {
                    (PRIMARY_LAYOUT, 0)
                } else if done.id == head_b {
                    (AUX_LAYOUT, 9)
                } else {
                    return false;
                };
                let status = runtime
                    .read_user_u8(CTRL_VA + layout.status)
                    .unwrap_or(0xff);
                let Ok(completion) =
                    service.complete(queue.generation(), done.id, done.len, status)
                else {
                    return false;
                };
                if completion.op != (BlkOp::Read { sector })
                    || completion.len != READ_USED_LEN
                    || completion.status != 0
                    || !sector_matches_with(runtime, layout.data, sector, pattern_byte)
                {
                    return false;
                }
                if completed == 0 {
                    first_was_a = done.id == head_a;
                }
                completed += 1;
                if completed == 2 {
                    break;
                }
            }
            Ok(None) => {}
            Err(_) => return false,
        }
    }
    witness.multi_ok = completed == 2 && service.outstanding() == 0;
    witness.multi_reqs = completed;
    witness.multi_ord = u8::from(!first_was_a);
    witness.multi_ok
}

/// DRV-3d：IRQ 观测 + 物理有界唤醒。
///
/// 设备完成由 used 环消费；等待使用已校准的物理时钟 `wait_physical_deadline`
/// 有界阻塞（最多 [`IRQ_WAIT_TICKS`] 个 10 ms tick），不是无限 receive。PCI INTx
/// 按配置 0x3c 的线创建/订阅/解除掩码；`del` 记录窗口内硬件投递次数。若平台未
/// 提供物理时钟，退回有界轮询。完成本身不依赖 IRQ 到达。
fn irq_completion_test<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
    witness: &mut BlkWitness,
    ctrl_phys: u64,
    irq_line: u8,
) -> bool {
    witness.irq_line = irq_line;
    // 清除此前轮询完成留下的 virtio ISR 电平，使本次投递可归因于本请求。
    let _ = runtime.read_user_u8(BLK_MMIO_VA + ISR_OFFSET);
    if !prepare_read_at(runtime, PRIMARY_LAYOUT, 0) {
        return false;
    }
    let Ok(head) = submit_read_at(runtime, queue, ctrl_phys, PRIMARY_LAYOUT) else {
        return false;
    };
    let mut device = None;
    if (1..=15).contains(&irq_line)
        && irq_line != 2
        && let Ok((dev, source)) = runtime.dev_irq_create(irq_line)
    {
        let subscribed = runtime.dev_irq_subscribe(source).is_ok();
        let _ = runtime.cap_drop(source);
        if subscribed && runtime.dev_irq_unmask(dev).is_ok() {
            device = Some(dev);
            witness.irq_ok = true;
        } else {
            let _ = runtime.dev_irq_mask(dev);
            let _ = runtime.dev_destroy(dev);
            let _ = runtime.cap_drop(dev);
        }
    }
    if queue.notify(runtime).is_err() {
        if let Some(dev) = device {
            let _ = runtime.dev_irq_mask(dev);
            let _ = runtime.dev_destroy(dev);
            let _ = runtime.cap_drop(dev);
        }
        return false;
    }
    let mut completed = None;
    let mut ticks = 0u64;
    if runtime.physical_time_enable().is_ok() {
        for _ in 0..IRQ_WAIT_TICKS {
            let Ok(now) = runtime.physical_ticks() else {
                break;
            };
            // 被信号打断时继续下一次有界等待；绝不无限阻塞。
            let _ = runtime.wait_physical_deadline(now.saturating_add(1));
            ticks += 1;
            match queue.poll(runtime) {
                Ok(Some(done)) if done.id == head => {
                    completed = Some(done);
                    break;
                }
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => {}
            }
        }
    } else {
        for _ in 0..READ_POLLS {
            match queue.poll(runtime) {
                Ok(Some(done)) if done.id == head => {
                    completed = Some(done);
                    break;
                }
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => {}
            }
        }
    }
    if let Some(dev) = device {
        witness.irq_delivered = runtime
            .dev_irq_status(dev)
            .map(|status| status.delivered)
            .unwrap_or(0);
        let _ = runtime.dev_irq_mask(dev);
        let _ = runtime.dev_destroy(dev);
        let _ = runtime.cap_drop(dev);
    }
    witness.irq_ticks = ticks;
    witness.irq_completion = completed.is_some_and(|done| {
        done.len == READ_USED_LEN
            && runtime
                .read_user_u8(CTRL_VA + PRIMARY_LAYOUT.status)
                .is_ok_and(|status| status == 0)
            && sector_matches(runtime, 0)
    });
    witness.irq_completion
}

/// 以 [`RequestState`] 有界轮询一条已提交通知；完成 id 必须等于 `head`。
fn await_completion<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
    head: u16,
    budget: u32,
) -> RequestState {
    let mut state = RequestState::submitted(queue.generation(), budget);
    loop {
        if !matches!(state, RequestState::Waiting { .. }) {
            return state;
        }
        match queue.poll(runtime) {
            Ok(None) => state = state.on_empty_poll(),
            Ok(Some(done)) if done.id == head => {
                let status = runtime.read_user_u8(CTRL_VA + REQ_STATUS).unwrap_or(0xff);
                state = state.on_completion(queue.generation(), done.len, status);
            }
            Ok(Some(_)) | Err(_) => state = RequestState::failed(BlkFault::BadCompletion),
        }
    }
}

/// DRV-3c：复位后旧请求不复活 + 有界超时。
///
/// 1. 发布一条读请求但不通知设备（确定无真实完成）；随后复位设备并
///    `queue.reset`/重协商/`reprogram`，在途状态必须进入 [`BlkFault::Reset`]；
/// 2. 向 used 环注入迟到的旧完成（id 在范围内但已不在途）→ 必须拒绝；
/// 3. 清空队列状态后新代次的新请求完成并读回已知模式；
/// 4. 再次发布不通知的请求，固定预算耗尽后得到确定 [`BlkFault::Timeout`]；
///    该请求由拆除路径的设备复位清理，不静默重试。
fn exercise_timeout_and_reset<T: SyscallTransport>(
    runtime: &Runtime<T>,
    queue: &mut VirtQueue,
    witness: &mut BlkWitness,
    common: u64,
    ctrl_phys: u64,
) -> bool {
    if !prepare_read(runtime, 0) {
        return false;
    }
    let Ok(head) = submit_read(runtime, queue, ctrl_phys) else {
        return false;
    };
    let waiting = RequestState::submitted(queue.generation(), READ_POLLS);
    let reset_state = runtime.write_user_u8(common + DEVICE_STATUS, 0).is_ok()
        && queue.reset(runtime).is_ok()
        && negotiate(runtime, common)
        && queue.reprogram(runtime).is_ok()
        && runtime.write_user_u8(common + DEVICE_STATUS, 0x0f).is_ok();
    witness.reset_ok = reset_state && waiting.on_reset() == RequestState::Failed(BlkFault::Reset);
    if !witness.reset_ok {
        return false;
    }
    // 迟到完成：id 在范围内但该槽已因复位丢弃。
    let _ = runtime.write_user_u32(USED_VA + 4, u32::from(head));
    let _ = runtime.write_user_u32(USED_VA + 8, READ_USED_LEN);
    let _ = runtime.write_user_u16(USED_VA + 2, 1);
    witness.stale_rejected = matches!(queue.poll(runtime), Err(Error::InvalidResponse));
    if !witness.stale_rejected {
        return false;
    }
    // 清空注入的 used 状态。第二次 reset 前同样先停设备（status=0），再
    // reset → 重协商 → reprogram → DRIVER_OK；不得在 DRIVER_OK 下复位队列。
    if runtime.write_user_u8(common + DEVICE_STATUS, 0).is_err()
        || queue.reset(runtime).is_err()
        || !negotiate(runtime, common)
        || queue.reprogram(runtime).is_err()
        || runtime.write_user_u8(common + DEVICE_STATUS, 0x0f).is_err()
        || !prepare_read(runtime, 0)
    {
        return false;
    }
    let Ok(head) = submit_read(runtime, queue, ctrl_phys) else {
        return false;
    };
    if queue.notify(runtime).is_err() {
        return false;
    }
    witness.resume_ok = match await_completion(runtime, queue, head, READ_POLLS) {
        RequestState::Done { len, status } => {
            len == READ_USED_LEN && status == 0 && sector_matches(runtime, 0)
        }
        _ => false,
    };
    if !witness.resume_ok {
        return false;
    }
    // 有界超时：发布但不通知；任何时间内都不会有完成，预算耗尽即确定超时。
    if !prepare_read(runtime, 0) {
        return false;
    }
    let Ok(head) = submit_read(runtime, queue, ctrl_phys) else {
        return false;
    };
    witness.timeout_ticks = TIMEOUT_POLLS;
    witness.timeout_ok = await_completion(runtime, queue, head, TIMEOUT_POLLS)
        == RequestState::Failed(BlkFault::Timeout);
    witness.timeout_ok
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_wait_times_out_and_stays_failed() {
        let mut state = RequestState::submitted(1, 3);
        state = state.on_empty_poll();
        assert_eq!(
            state,
            RequestState::Waiting {
                generation: 1,
                polls_left: 2
            }
        );
        state = state.on_empty_poll();
        assert_eq!(
            state,
            RequestState::Waiting {
                generation: 1,
                polls_left: 1
            }
        );
        state = state.on_empty_poll();
        assert_eq!(state, RequestState::Failed(BlkFault::Timeout));
        // 故障是终态：继续空轮询不重置预算，迟到完成也不得复活。
        assert_eq!(
            state.on_empty_poll(),
            RequestState::Failed(BlkFault::Timeout)
        );
        assert_eq!(
            state.on_completion(1, READ_USED_LEN, 0),
            RequestState::Failed(BlkFault::Timeout)
        );
    }

    #[test]
    fn completion_within_budget_is_done_and_stale_generation_is_rejected() {
        let state = RequestState::submitted(4, 10).on_empty_poll();
        assert_eq!(
            state.on_completion(4, READ_USED_LEN, 0),
            RequestState::Done {
                len: READ_USED_LEN,
                status: 0
            }
        );
        // 旧代次完成不得被当前代次接受。
        assert_eq!(
            RequestState::submitted(4, 10).on_completion(3, READ_USED_LEN, 0),
            RequestState::Failed(BlkFault::BadCompletion)
        );
    }

    #[test]
    fn reset_invalidates_in_flight_request_and_new_epoch_recovers() {
        let failed = RequestState::submitted(1, 8).on_reset();
        assert_eq!(failed, RequestState::Failed(BlkFault::Reset));
        // 旧代次完成不得复活已作废的请求。
        assert_eq!(
            failed.on_completion(1, READ_USED_LEN, 0),
            RequestState::Failed(BlkFault::Reset)
        );
        // 新代次请求正常完成。
        assert_eq!(
            RequestState::submitted(2, 8).on_completion(2, READ_USED_LEN, 0),
            RequestState::Done {
                len: READ_USED_LEN,
                status: 0
            }
        );
    }

    #[test]
    fn read_only_feature_refuses_writes_and_flush_but_allows_reads() {
        assert_eq!(write_fault(BLK_F_RO, BLK_T_OUT), Some(BlkFault::ReadOnly));
        assert_eq!(write_fault(BLK_F_RO, BLK_T_FLUSH), Some(BlkFault::ReadOnly));
        assert_eq!(write_fault(BLK_F_RO, BLK_T_IN), None);
        assert_eq!(write_fault(0, BLK_T_OUT), None);
        assert_eq!(write_fault(0, BLK_T_FLUSH), None);
        assert_eq!(write_fault(0, BLK_T_IN), None);
        // QEMU 8.2 virtio-blk 的 offered features 低字（含 VERSION_1 高位在另一字）：
        // 可写盘不含 RO 位；RO 盘在 bit5 置位。
        assert_eq!(write_fault(0x3000_0000, BLK_T_OUT), None);
        assert_eq!(
            write_fault(0x3000_0000 | BLK_F_RO, BLK_T_OUT),
            Some(BlkFault::ReadOnly)
        );
    }

    #[test]
    fn write_matrix_requires_real_denial_or_a_successful_write_path() {
        // 可写盘：写/flush/读回/越界写全部成功且没有任何真实拒绝。
        assert!(write_matrix_ok(false, false, true, true, true, true));
        // 可写盘却出现拒绝，或任一写路径缺失，都不能通过（拒绝不得是自证）。
        assert!(!write_matrix_ok(false, true, true, true, true, true));
        assert!(!write_matrix_ok(false, false, false, true, true, true));
        assert!(!write_matrix_ok(false, false, true, true, true, false));
        // 只读盘：必须来自提交路径的真实拒绝，且从未走设备写路径。
        assert!(write_matrix_ok(true, true, false, false, false, false));
        assert!(!write_matrix_ok(true, false, false, false, false, false));
        assert!(!write_matrix_ok(true, true, true, false, false, false));
    }

    #[test]
    fn block_service_maps_out_of_order_completions_to_their_owners() {
        let mut service = BlockService::new(7);
        let a = service
            .enqueue(3, BlkOp::Read { sector: 0 })
            .expect("first slot");
        let b = service
            .enqueue(5, BlkOp::Read { sector: 9 })
            .expect("second slot");
        assert_ne!(a, b);
        assert_eq!(service.outstanding(), 2);
        // 后提交的请求先完成：token/操作仍按头描述符归属。
        let first = service
            .complete(7, 5, READ_USED_LEN, 0)
            .expect("known head");
        assert_eq!(first.token, b);
        assert_eq!(first.op, BlkOp::Read { sector: 9 });
        assert_eq!(first.len, READ_USED_LEN);
        // 设备错误状态仍归属到原 token，由调用者分类而不是误配。
        let second = service
            .complete(7, 3, READ_USED_LEN, 1)
            .expect("known head");
        assert_eq!(second.token, a);
        assert_eq!(second.status, 1);
        assert_eq!(service.outstanding(), 0);
    }

    #[test]
    fn block_service_rejects_stale_and_duplicate_completions_and_reset_drops_owners() {
        let mut service = BlockService::new(2);
        service
            .enqueue(1, BlkOp::Write { sector: 4 })
            .expect("slot");
        // 旧代次完成不得匹配任何归属表项。
        assert_eq!(
            service.complete(1, 1, 1, 0),
            Err(BlkServiceError::StaleGeneration)
        );
        assert_eq!(service.outstanding(), 1);
        assert!(service.complete(2, 1, 1, 0).is_ok());
        // 同一头重复完成不再命中。
        assert_eq!(
            service.complete(2, 1, 1, 0),
            Err(BlkServiceError::UnknownHead)
        );
        // 复位丢弃在途归属；旧完成随后被拒，新代次可重新登记。
        service.enqueue(2, BlkOp::Flush).expect("slot");
        assert_eq!(service.reset(3), 1);
        assert_eq!(service.outstanding(), 0);
        assert_eq!(
            service.complete(2, 2, 1, 0),
            Err(BlkServiceError::StaleGeneration)
        );
        assert!(service.enqueue(4, BlkOp::Read { sector: 0 }).is_ok());
        assert!(service.complete(3, 4, READ_USED_LEN, 0).is_ok());
    }

    #[test]
    fn block_service_bounds_outstanding_requests() {
        let mut service = BlockService::new(1);
        for slot in 0..MAX_BLOCK_REQUESTS {
            service
                .enqueue(slot as u16, BlkOp::Read { sector: 0 })
                .expect("within bound");
        }
        assert_eq!(
            service.enqueue(9, BlkOp::Read { sector: 0 }),
            Err(BlkServiceError::Full)
        );
    }
}
