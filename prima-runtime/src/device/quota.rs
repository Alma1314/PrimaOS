//! DG-3-4：磁盘 I/O 与网络带宽配额的 **host 记账模型**（未接入内核、服务或驱动）。
//!
//! 本模块只冻结并实现服务侧必须遵守的计量语义：
//!
//! - **单位**：四个独立维度——在途磁盘字节、在途磁盘请求数（IOPS）、在途网络线字节、
//!   在途网络报文数。网络应用有效字节（`net_payload_bytes`）单独记录，但不占配额，
//!   与 DG-3 契约“线量与应用有效字节分别记录”一致。磁盘字节是**在途 I/O 字节**，
//!   不是文件系统已分配块（后者属 DG-4）。
//! - **归属**：请求在 [`IoQuotaLedger::admit`] 时快照到发起域；之后换域只能经
//!   [`IoQuotaLedger::transfer_lease`] 显式转移。内核域 [`KERNEL_DOMAIN`]（0）不受
//!   每域上限，但仍计入全局用量。
//! - **准入**：一次请求的全部维度先原子预检，通过后才建立租约；局部耗尽只拒绝该域，
//!   全局耗尽置 fail-stop 并拒绝所有后续新请求。两者的错误变体不同，不能用域上限
//!   掩盖全局故障。
//! - **完成/回收**：完成、失败、取消各退费一次；短写只结算 [`IoActual`] 的实际量。
//!   域异常退出用 [`IoQuotaLedger::reclaim_domain`] 回收其在途请求，不泄漏配额。
//! - **转移**：接收域必须先有余量；失败时双方账目均不变；转移不改变全局用量（守恒）。
//!
//! 与既有配额的分工：Task/Capability/映射页/Segment 帧/IPC 队列/Gate 仍由内核
//! STAB-4a..4f 计数；本账本只数**已受理设备 I/O 单元**，不替换、不重复登记它们。
//! 本模型没有生产容量常量，也没有内核完成点、DMA 或 QEMU 计量；`MAX_IO_*` 仅用于
//! host 反例，接入 DRV-1/3（块）与 DRV/NET（网络）前不构成任何阶段完成声明。

/// 内核域：不受每域上限，只受全局上限。
pub const KERNEL_DOMAIN: u64 = 0;

/// host 模型的域槽上限（非生产容量）。
pub const MAX_IO_DOMAINS: usize = 16;

/// host 模型的在途请求槽上限（非生产容量）。
pub const MAX_IO_LEASES: usize = 64;

/// 配额维度。数组下标与 [`IoDimension::ALL`] 顺序一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoDimension {
    /// 在途磁盘传输字节。
    DiskBytes,
    /// 在途磁盘请求数（一次受理请求计 1）。
    DiskRequests,
    /// 在途网络线字节（含协议头/重传，由调用者在准入时给出）。
    NetWireBytes,
    /// 在途网络报文数。
    NetPackets,
}

impl IoDimension {
    /// 维度个数。
    pub const COUNT: usize = 4;

    /// 全部维度，顺序即记账数组下标。
    pub const ALL: [Self; Self::COUNT] = [
        Self::DiskBytes,
        Self::DiskRequests,
        Self::NetWireBytes,
        Self::NetPackets,
    ];

    /// 该维度在记账数组中的下标。
    pub const fn index(self) -> usize {
        match self {
            Self::DiskBytes => 0,
            Self::DiskRequests => 1,
            Self::NetWireBytes => 2,
            Self::NetPackets => 3,
        }
    }
}

/// 四维用量/限额数组，顺序见 [`IoDimension::ALL`]。
pub type IoCharges = [u64; IoDimension::COUNT];

/// 每域与全局的上限。内核域忽略 `per_domain`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoQuotaLimits {
    /// 用户域（id ≥ 1）每域上限。
    pub per_domain: IoCharges,
    /// 所有域合计上限。
    pub global: IoCharges,
}

impl IoQuotaLimits {
    /// 全零限额（未启用服务的占位值）。
    pub const ZERO: Self = Self {
        per_domain: [0; IoDimension::COUNT],
        global: [0; IoDimension::COUNT],
    };

    /// 建立一组限额。
    pub const fn new(per_domain: IoCharges, global: IoCharges) -> Self {
        Self { per_domain, global }
    }
}

/// 一次待受理设备 I/O 的计量描述。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IoRequest {
    /// 在途磁盘字节。
    pub disk_bytes: u64,
    /// 在途磁盘请求数；[`Self::disk`] 固定为 1。
    pub disk_requests: u64,
    /// 在途网络线字节（占配额）。
    pub net_wire_bytes: u64,
    /// 网络应用有效字节（只记录，不占配额）。
    pub net_payload_bytes: u64,
    /// 在途网络报文数。
    pub net_packets: u64,
}

impl IoRequest {
    /// 一个磁盘请求：计 `bytes` 字节与 1 次请求。
    pub const fn disk(bytes: u64) -> Self {
        Self {
            disk_bytes: bytes,
            disk_requests: 1,
            net_wire_bytes: 0,
            net_payload_bytes: 0,
            net_packets: 0,
        }
    }

    /// 一个网络发送/接收请求：线字节与报文数占配额，有效字节只记录。
    pub const fn network(wire_bytes: u64, payload_bytes: u64, packets: u64) -> Self {
        Self {
            disk_bytes: 0,
            disk_requests: 0,
            net_wire_bytes: wire_bytes,
            net_payload_bytes: payload_bytes,
            net_packets: packets,
        }
    }

    /// 占配额的四个分量。
    pub const fn charges(&self) -> IoCharges {
        [
            self.disk_bytes,
            self.disk_requests,
            self.net_wire_bytes,
            self.net_packets,
        ]
    }

    /// 是否不占任何配额（准入会拒绝空请求）。
    pub const fn is_empty(&self) -> bool {
        self.disk_bytes == 0
            && self.disk_requests == 0
            && self.net_wire_bytes == 0
            && self.net_packets == 0
    }
}

/// 完成时的实际结算量；不得超过受理时预留的量。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IoActual {
    /// 实际完成的磁盘字节（短写可小于预留）。
    pub disk_bytes: u64,
    /// 实际网络线字节。
    pub net_wire_bytes: u64,
    /// 实际网络应用有效字节。
    pub net_payload_bytes: u64,
    /// 实际网络报文数。
    pub net_packets: u64,
}

impl IoActual {
    /// 按受理请求全额结算。
    pub const fn full(request: &IoRequest) -> Self {
        Self {
            disk_bytes: request.disk_bytes,
            net_wire_bytes: request.net_wire_bytes,
            net_payload_bytes: request.net_payload_bytes,
            net_packets: request.net_packets,
        }
    }
}

/// 受理回执。归属域在受理时快照，转移后由账本内部更新。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoLease {
    id: u64,
    domain: u64,
    request: IoRequest,
}

impl IoLease {
    /// 租约编号（账本内单调递增）。
    pub const fn id(self) -> u64 {
        self.id
    }

    /// 当前归属域。
    pub const fn domain(self) -> u64 {
        self.domain
    }

    /// 受理时的计量描述。
    pub const fn request(self) -> IoRequest {
        self.request
    }
}

/// 单域或全局的累计统计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IoStats {
    /// 受理请求数。
    pub admitted_requests: u64,
    /// 正常完成数。
    pub completed_requests: u64,
    /// 明确失败数。
    pub failed_requests: u64,
    /// 取消确认数。
    pub cancelled_requests: u64,
    /// 异常退出/回收的未完成数。
    pub abandoned_requests: u64,
    /// 已结算磁盘字节。
    pub settled_disk_bytes: u64,
    /// 已结算磁盘请求数。
    pub settled_disk_requests: u64,
    /// 已结算网络线字节。
    pub settled_net_wire_bytes: u64,
    /// 已结算网络有效字节。
    pub settled_net_payload_bytes: u64,
    /// 已结算网络报文数。
    pub settled_net_packets: u64,
}

/// 配额操作错误。局部耗尽与全局 fail-stop 是不同变体。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoQuotaError {
    /// 该域某维度不足，但全局仍有余额；其它域可继续。
    DomainExhausted {
        /// 被拒绝的域（不会为内核域）。
        domain: u64,
        /// 首个不足的维度。
        dimension: IoDimension,
    },
    /// 全局某维度已满；账本置 fail-stop，后续新请求全部 [`Self::FailStopped`]。
    GlobalExhausted {
        /// 首个不足的维度。
        dimension: IoDimension,
    },
    /// 已进入全局 fail-stop，拒绝新请求。
    FailStopped,
    /// 域槽用尽（模型容量，不是设备配额）。
    DomainTableFull,
    /// 在途租约槽用尽（模型容量，不是设备配额）。
    LeaseTableFull,
    /// 租约不存在或已结算/回收，不能二次退费。
    UnknownLease {
        /// 调用的租约编号。
        id: u64,
    },
    /// 实际结算量超过受理预留，账目不变。
    InvalidActual,
    /// 不占任何配额的请求不予受理。
    EmptyRequest,
}

#[derive(Clone, Copy, Debug)]
struct DomainUsage {
    id: u64,
    used: IoCharges,
    stats: IoStats,
}

impl DomainUsage {
    const EMPTY: Self = Self {
        id: 0,
        used: [0; IoDimension::COUNT],
        stats: IoStats {
            admitted_requests: 0,
            completed_requests: 0,
            failed_requests: 0,
            cancelled_requests: 0,
            abandoned_requests: 0,
            settled_disk_bytes: 0,
            settled_disk_requests: 0,
            settled_net_wire_bytes: 0,
            settled_net_payload_bytes: 0,
            settled_net_packets: 0,
        },
    };
}

/// 按域记账的 I/O 配额账本。
#[derive(Debug)]
pub struct IoQuotaLedger {
    limits: IoQuotaLimits,
    domains: [DomainUsage; MAX_IO_DOMAINS],
    domain_count: usize,
    global_used: IoCharges,
    global_stats: IoStats,
    leases: [Option<IoLease>; MAX_IO_LEASES],
    next_lease: u64,
    failed_stop: bool,
}

impl IoQuotaLedger {
    /// 新建空账本。
    pub fn new(limits: IoQuotaLimits) -> Self {
        Self {
            limits,
            domains: [DomainUsage::EMPTY; MAX_IO_DOMAINS],
            domain_count: 0,
            global_used: [0; IoDimension::COUNT],
            global_stats: IoStats::default(),
            leases: [None; MAX_IO_LEASES],
            next_lease: 1,
            failed_stop: false,
        }
    }

    /// 当前限额。
    pub const fn limits(&self) -> IoQuotaLimits {
        self.limits
    }

    /// 是否已进入全局 fail-stop。
    pub const fn is_failed_stop(&self) -> bool {
        self.failed_stop
    }

    /// 在途租约数。
    pub fn active_leases(&self) -> usize {
        self.leases.iter().flatten().count()
    }

    /// 已登记域数。
    pub const fn domain_count(&self) -> usize {
        self.domain_count
    }

    /// 某域在途用量；未登记域返回 `None`。
    pub fn domain_usage(&self, domain: u64) -> Option<IoCharges> {
        self.find_domain(domain)
            .map(|index| self.domains[index].used)
    }

    /// 某域某维度的在途量；未登记域为 0。
    pub fn in_flight(&self, domain: u64, dimension: IoDimension) -> u64 {
        self.domain_usage(domain)
            .map_or(0, |used| used[dimension.index()])
    }

    /// 某维度的全局在途量。
    pub const fn global_in_flight(&self, dimension: IoDimension) -> u64 {
        self.global_used[dimension.index()]
    }

    /// 某域累计统计；未登记域返回 `None`。
    pub fn domain_stats(&self, domain: u64) -> Option<IoStats> {
        self.find_domain(domain)
            .map(|index| self.domains[index].stats)
    }

    /// 全局累计统计。
    pub const fn global_stats(&self) -> IoStats {
        self.global_stats
    }

    /// 受理一次设备 I/O。全部维度原子预检：任一失败时账目不变。
    ///
    /// 全局检查先于每域检查，因此全局满不会被伪装成局部隔离成功。全局失败会锁存
    /// fail-stop；局部失败不锁存，释放后同域可恢复。
    pub fn admit(&mut self, domain: u64, request: IoRequest) -> Result<IoLease, IoQuotaError> {
        if self.failed_stop {
            return Err(IoQuotaError::FailStopped);
        }
        if request.is_empty() {
            return Err(IoQuotaError::EmptyRequest);
        }
        let charges = request.charges();
        for dimension in IoDimension::ALL {
            let index = dimension.index();
            if !fits(
                self.global_used[index],
                charges[index],
                self.limits.global[index],
            ) {
                self.failed_stop = true;
                return Err(IoQuotaError::GlobalExhausted { dimension });
            }
        }
        let (domain_index, used) = self.slot_for(domain).ok_or(IoQuotaError::DomainTableFull)?;
        if domain != KERNEL_DOMAIN {
            for dimension in IoDimension::ALL {
                let index = dimension.index();
                if !fits(used[index], charges[index], self.limits.per_domain[index]) {
                    return Err(IoQuotaError::DomainExhausted { domain, dimension });
                }
            }
        }
        let slot = self
            .leases
            .iter()
            .position(Option::is_none)
            .ok_or(IoQuotaError::LeaseTableFull)?;
        self.install_domain(domain_index, domain);
        for dimension in IoDimension::ALL {
            let index = dimension.index();
            self.global_used[index] += charges[index];
            self.domains[domain_index].used[index] += charges[index];
        }
        let id = self.next_lease;
        self.next_lease += 1;
        let lease = IoLease {
            id,
            domain,
            request,
        };
        self.leases[slot] = Some(lease);
        self.update_stats(domain, |stats| stats.admitted_requests += 1);
        Ok(lease)
    }

    /// 正常完成：按 `actual` 结算并退还全部预留；租约只能结算一次。
    pub fn complete(&mut self, lease: IoLease, actual: IoActual) -> Result<(), IoQuotaError> {
        let index = self.lease_index(&lease)?;
        let stored = self.leases[index].ok_or(IoQuotaError::UnknownLease { id: lease.id })?;
        validate_actual(&stored.request, &actual)?;
        let charges = stored.request.charges();
        let disk_requests = stored.request.disk_requests;
        self.release_charges(stored.domain, charges);
        self.leases[index] = None;
        self.update_stats(stored.domain, |stats| {
            stats.completed_requests += 1;
            stats.settled_disk_bytes += actual.disk_bytes;
            stats.settled_disk_requests += disk_requests;
            stats.settled_net_wire_bytes += actual.net_wire_bytes;
            stats.settled_net_payload_bytes += actual.net_payload_bytes;
            stats.settled_net_packets += actual.net_packets;
        });
        Ok(())
    }

    /// 明确失败：退还全部预留，只记失败计数。
    pub fn fail(&mut self, lease: IoLease) -> Result<(), IoQuotaError> {
        let stored = self.take_lease(&lease)?;
        self.update_stats(stored.domain, |stats| stats.failed_requests += 1);
        Ok(())
    }

    /// 取消确认：退还全部预留，只记取消计数。
    pub fn cancel(&mut self, lease: IoLease) -> Result<(), IoQuotaError> {
        let stored = self.take_lease(&lease)?;
        self.update_stats(stored.domain, |stats| stats.cancelled_requests += 1);
        Ok(())
    }

    /// 域异常退出：回收该域全部在途租约并退还配额，返回回收数。
    ///
    /// 这些请求不计入“完成”或“失败”，只记 `abandoned_requests`；其它域不受影响。
    pub fn reclaim_domain(&mut self, domain: u64) -> usize {
        let mut reclaimed = 0usize;
        for index in 0..MAX_IO_LEASES {
            let Some(lease) = self.leases[index] else {
                continue;
            };
            if lease.domain != domain {
                continue;
            }
            self.release_charges(domain, lease.request.charges());
            self.leases[index] = None;
            reclaimed += 1;
        }
        if reclaimed > 0 {
            let count = reclaimed as u64;
            self.update_stats(domain, |stats| stats.abandoned_requests += count);
        }
        reclaimed
    }

    /// 把在途租约的归属转移到 `to`，全局用量不变（守恒）。
    ///
    /// 接收域（非内核）必须对请求的每个维度都还有余量；任一维度不足时双方账目不变。
    /// 已受理的统计留在原域，完成结算计入转移后的域。
    pub fn transfer_lease(&mut self, lease: IoLease, to: u64) -> Result<(), IoQuotaError> {
        let index = self.lease_index(&lease)?;
        let stored = self.leases[index].ok_or(IoQuotaError::UnknownLease { id: lease.id })?;
        if stored.domain == to {
            return Ok(());
        }
        let charges = stored.request.charges();
        let (to_index, receiver_used) = self.slot_for(to).ok_or(IoQuotaError::DomainTableFull)?;
        if to != KERNEL_DOMAIN {
            for dimension in IoDimension::ALL {
                let dim_index = dimension.index();
                let fits_receiver = fits(
                    receiver_used[dim_index],
                    charges[dim_index],
                    self.limits.per_domain[dim_index],
                );
                if !fits_receiver {
                    return Err(IoQuotaError::DomainExhausted {
                        domain: to,
                        dimension,
                    });
                }
            }
        }
        let from_index = self
            .find_domain(stored.domain)
            .ok_or(IoQuotaError::DomainTableFull)?;
        self.install_domain(to_index, to);
        for dimension in IoDimension::ALL {
            let dim_index = dimension.index();
            self.domains[from_index].used[dim_index] -= charges[dim_index];
            self.domains[to_index].used[dim_index] += charges[dim_index];
        }
        if let Some(slot) = self.leases[index].as_mut() {
            slot.domain = to;
        }
        Ok(())
    }

    fn find_domain(&self, domain: u64) -> Option<usize> {
        self.domains[..self.domain_count]
            .iter()
            .position(|usage| usage.id == domain)
    }

    /// 为新域的准入选择槽位：优先已有登记，其次追加空槽，最后复用**在途用量全零**
    /// 的闲置槽（其旧 stats 被重置）。全部在途非零时才返回 `None`（`DomainTableFull`）。
    fn slot_for(&self, domain: u64) -> Option<(usize, IoCharges)> {
        if let Some(index) = self.find_domain(domain) {
            Some((index, self.domains[index].used))
        } else if self.domain_count < MAX_IO_DOMAINS {
            Some((self.domain_count, [0; IoDimension::COUNT]))
        } else {
            self.idle_domain()
                .map(|index| (index, [0; IoDimension::COUNT]))
        }
    }

    fn idle_domain(&self) -> Option<usize> {
        (0..self.domain_count).find(|&index| self.domains[index].used.iter().all(|used| *used == 0))
    }

    /// 把选中的槽登记给 `domain`；复用闲置槽时丢弃旧域 stats，全局累计不受影响。
    fn install_domain(&mut self, index: usize, domain: u64) {
        if self.find_domain(domain).is_some() {
            return;
        }
        self.domains[index] = DomainUsage::EMPTY;
        self.domains[index].id = domain;
        if index == self.domain_count {
            self.domain_count += 1;
        }
    }

    fn lease_index(&self, lease: &IoLease) -> Result<usize, IoQuotaError> {
        self.leases
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|stored| stored.id == lease.id))
            .ok_or(IoQuotaError::UnknownLease { id: lease.id })
    }

    fn take_lease(&mut self, lease: &IoLease) -> Result<IoLease, IoQuotaError> {
        let index = self.lease_index(lease)?;
        let stored = self.leases[index].ok_or(IoQuotaError::UnknownLease { id: lease.id })?;
        self.release_charges(stored.domain, stored.request.charges());
        self.leases[index] = None;
        Ok(stored)
    }

    fn release_charges(&mut self, domain: u64, charges: IoCharges) {
        for dimension in IoDimension::ALL {
            let index = dimension.index();
            debug_assert!(self.global_used[index] >= charges[index]);
            self.global_used[index] = self.global_used[index].saturating_sub(charges[index]);
        }
        if let Some(domain_index) = self.find_domain(domain) {
            for dimension in IoDimension::ALL {
                let index = dimension.index();
                debug_assert!(self.domains[domain_index].used[index] >= charges[index]);
                self.domains[domain_index].used[index] =
                    self.domains[domain_index].used[index].saturating_sub(charges[index]);
            }
        }
    }

    fn update_stats(&mut self, domain: u64, update: impl Fn(&mut IoStats)) {
        if let Some(index) = self.find_domain(domain) {
            update(&mut self.domains[index].stats);
        }
        update(&mut self.global_stats);
    }
}

/// 加法是否仍在 `limit` 内；溢出视为超限。
fn fits(used: u64, add: u64, limit: u64) -> bool {
    match used.checked_add(add) {
        Some(total) => total <= limit,
        None => false,
    }
}

fn validate_actual(request: &IoRequest, actual: &IoActual) -> Result<(), IoQuotaError> {
    if actual.disk_bytes > request.disk_bytes
        || actual.net_wire_bytes > request.net_wire_bytes
        || actual.net_payload_bytes > request.net_payload_bytes
        || actual.net_packets > request.net_packets
    {
        Err(IoQuotaError::InvalidActual)
    } else {
        Ok(())
    }
}

/// 原生网络服务可同时登记的域数；与 `prima-user` 的 `MAX_OWNERS` 对齐。
pub const MAX_SERVICE_QUOTA_DOMAINS: usize = 32;

/// 单域网络服务累计量。`wire_bytes`/`packets` 是**在途**量，
/// `settled_*` 是已完成结算量。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkQuotaUsage {
    /// 在途网络线字节。
    pub wire_bytes: u64,
    /// 在途报文数。
    pub packets: u64,
    /// 已结算网络线字节。
    pub settled_wire_bytes: u64,
    /// 已结算报文数。
    pub settled_packets: u64,
}

impl NetworkQuotaUsage {
    /// 空用量。
    pub const EMPTY: Self = Self {
        wire_bytes: 0,
        packets: 0,
        settled_wire_bytes: 0,
        settled_packets: 0,
    };
}

/// 一次网络发送预留的回执。禁用配额时 `is_active` 为假，结算/释放为空操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkCharge {
    active: bool,
    domain: u64,
    wire_bytes: u64,
    packets: u64,
}

impl NetworkCharge {
    /// 是否实际占用配额。
    pub const fn is_active(self) -> bool {
        self.active
    }

    /// 受理时快照的归属域。
    pub const fn domain(self) -> u64 {
        self.domain
    }

    /// 预留的网络线字节。
    pub const fn wire_bytes(self) -> u64 {
        self.wire_bytes
    }

    /// 预留的报文数。
    pub const fn packets(self) -> u64 {
        self.packets
    }
}

/// 原生网络服务用的紧凑按域配额（栈友好，无租约表）。
///
/// 与 [`IoQuotaLedger`] 的差异：全局耗尽只拒绝本次预留，**不锁存进程级
/// fail-stop**。原因：ring3 网络服务没有停机权威；全局满时其它域必须能完成
/// 在途请求、退出清理并在容量释放后继续。错误仍用
/// [`IoQuotaError::GlobalExhausted`] 与 [`IoQuotaError::DomainExhausted`] 区分
/// 全局/局部；内核侧需要锁存语义时继续用 [`IoQuotaLedger`]。
///
/// 内存服务的一次发送在 `SENDTO_BEGIN` 预留、`SENDTO_END` 结算，
/// 由服务自身保证不会重复结算同一 [`NetworkCharge`]。
#[derive(Clone, Copy, Debug)]
pub struct NetworkQuota {
    enabled: bool,
    limits: IoQuotaLimits,
    domains: [u64; MAX_SERVICE_QUOTA_DOMAINS],
    usage: [NetworkQuotaUsage; MAX_SERVICE_QUOTA_DOMAINS],
    domain_count: usize,
    global_wire: u64,
    global_packets: u64,
    global_settled_wire: u64,
    global_settled_packets: u64,
}

impl Default for NetworkQuota {
    fn default() -> Self {
        Self::disabled()
    }
}

impl NetworkQuota {
    /// 未启用配额：所有预留成功且不记账，保持默认服务行为。
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            limits: IoQuotaLimits::ZERO,
            domains: [0; MAX_SERVICE_QUOTA_DOMAINS],
            usage: [NetworkQuotaUsage::EMPTY; MAX_SERVICE_QUOTA_DOMAINS],
            domain_count: 0,
            global_wire: 0,
            global_packets: 0,
            global_settled_wire: 0,
            global_settled_packets: 0,
        }
    }

    /// 启用配额；只使用 [`IoDimension::NetWireBytes`] 与 [`IoDimension::NetPackets`]。
    pub const fn with_limits(limits: IoQuotaLimits) -> Self {
        Self {
            enabled: true,
            limits,
            ..Self::disabled()
        }
    }

    /// 在空账本上启用配额。重复启用不重置已有用量；应在开始服务前调用。
    pub fn enable(&mut self, limits: IoQuotaLimits) {
        self.limits = limits;
        self.enabled = true;
    }

    /// 是否启用。
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 当前限额。
    pub const fn limits(&self) -> IoQuotaLimits {
        self.limits
    }

    /// 预留一次发送的线字节与报文；全局检查先于每域检查，失败不记账。
    pub fn reserve(
        &mut self,
        domain: u64,
        wire_bytes: u64,
        packets: u64,
    ) -> Result<NetworkCharge, IoQuotaError> {
        let charge = NetworkCharge {
            active: false,
            domain,
            wire_bytes,
            packets,
        };
        if !self.enabled {
            return Ok(charge);
        }
        if wire_bytes == 0 && packets == 0 {
            return Err(IoQuotaError::EmptyRequest);
        }
        let wire_index = IoDimension::NetWireBytes.index();
        let packet_index = IoDimension::NetPackets.index();
        if !fits(self.global_wire, wire_bytes, self.limits.global[wire_index]) {
            return Err(IoQuotaError::GlobalExhausted {
                dimension: IoDimension::NetWireBytes,
            });
        }
        if !fits(
            self.global_packets,
            packets,
            self.limits.global[packet_index],
        ) {
            return Err(IoQuotaError::GlobalExhausted {
                dimension: IoDimension::NetPackets,
            });
        }
        let (index, fresh) = match self.find_domain(domain) {
            Some(index) => (index, false),
            None if self.domain_count < MAX_SERVICE_QUOTA_DOMAINS => (self.domain_count, true),
            None => match self.idle_domain() {
                Some(index) => (index, true),
                None => return Err(IoQuotaError::DomainTableFull),
            },
        };
        if domain != KERNEL_DOMAIN {
            let used = self.usage[index];
            if !fits(
                used.wire_bytes,
                wire_bytes,
                self.limits.per_domain[wire_index],
            ) {
                return Err(IoQuotaError::DomainExhausted {
                    domain,
                    dimension: IoDimension::NetWireBytes,
                });
            }
            if !fits(used.packets, packets, self.limits.per_domain[packet_index]) {
                return Err(IoQuotaError::DomainExhausted {
                    domain,
                    dimension: IoDimension::NetPackets,
                });
            }
        }
        if fresh {
            self.domains[index] = domain;
            self.usage[index] = NetworkQuotaUsage::EMPTY;
            if index == self.domain_count {
                self.domain_count += 1;
            }
        }
        self.usage[index].wire_bytes += wire_bytes;
        self.usage[index].packets += packets;
        self.global_wire += wire_bytes;
        self.global_packets += packets;
        Ok(NetworkCharge {
            active: true,
            ..charge
        })
    }

    /// 发送成功入队：释放在途预留并累计已结算量。
    pub fn complete(&mut self, charge: NetworkCharge) {
        if !charge.active {
            return;
        }
        self.release(charge);
        if let Some(index) = self.find_domain(charge.domain) {
            self.usage[index].settled_wire_bytes += charge.wire_bytes;
            self.usage[index].settled_packets += charge.packets;
        }
        self.global_settled_wire += charge.wire_bytes;
        self.global_settled_packets += charge.packets;
    }

    /// 发送失败/取消/放弃：释放在途预留，不记结算量。
    pub fn release(&mut self, charge: NetworkCharge) {
        if !charge.active {
            return;
        }
        self.global_wire = self.global_wire.saturating_sub(charge.wire_bytes);
        self.global_packets = self.global_packets.saturating_sub(charge.packets);
        if let Some(index) = self.find_domain(charge.domain) {
            self.usage[index].wire_bytes = self.usage[index]
                .wire_bytes
                .saturating_sub(charge.wire_bytes);
            self.usage[index].packets = self.usage[index].packets.saturating_sub(charge.packets);
        }
    }

    /// 某域用量；未登记域返回 `None`。
    pub fn usage(&self, domain: u64) -> Option<NetworkQuotaUsage> {
        self.find_domain(domain).map(|index| self.usage[index])
    }

    /// 全局在途 `(线字节, 报文数)`。
    pub const fn global_in_flight(&self) -> (u64, u64) {
        (self.global_wire, self.global_packets)
    }

    /// 全局已结算 `(线字节, 报文数)`。
    pub const fn global_settled(&self) -> (u64, u64) {
        (self.global_settled_wire, self.global_settled_packets)
    }

    fn find_domain(&self, domain: u64) -> Option<usize> {
        self.domains[..self.domain_count]
            .iter()
            .position(|candidate| *candidate == domain)
    }

    /// 表满时可复用的闲置域：在途线字节与报文均为零。复用时结算统计重置。
    fn idle_domain(&self) -> Option<usize> {
        (0..self.domain_count)
            .find(|&index| self.usage[index].wire_bytes == 0 && self.usage[index].packets == 0)
    }
}

/// 块请求的完成结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockIoOutcome {
    /// 正常完成；值为实际传输字节（读为设备写回长度，写为请求长度）。
    Completed(u64),
    /// 设备/传输错误。
    Failed,
    /// 取消确认。
    Cancelled,
}

impl IoQuotaLedger {
    /// 受理一条块请求：按 `bytes` 计在途磁盘字节，另计 1 次请求。
    ///
    /// 归属域应在提交时快照（块服务通常不会再转移在途请求）。
    pub fn admit_block(&mut self, domain: u64, bytes: u64) -> Result<IoLease, IoQuotaError> {
        self.admit(domain, IoRequest::disk(bytes))
    }

    /// 结算块请求。`Completed` 的实际字节不得超过受理预留，否则
    /// [`IoQuotaError::InvalidActual`] 且租约保持。
    ///
    /// 复位/超时而没有设备完成时**不要**调用本方法：按 DG-3 契约不静默退费；
    /// 由拆除路径显式 `cancel` 或 [`Self::reclaim_domain`] 统一回收。
    pub fn settle_block(
        &mut self,
        lease: IoLease,
        outcome: BlockIoOutcome,
    ) -> Result<(), IoQuotaError> {
        match outcome {
            BlockIoOutcome::Completed(bytes) => self.complete(
                lease,
                IoActual {
                    disk_bytes: bytes,
                    ..IoActual::default()
                },
            ),
            BlockIoOutcome::Failed => self.fail(lease),
            BlockIoOutcome::Cancelled => self.cancel(lease),
        }
    }
}

/// 磁盘**已分配**空间的配额维度（DG-3-4）：按域记账对象占用的物理块字节。
///
/// 与 [`IoQuotaLedger`] 的 `DiskBytes`（在途设备 I/O 字节）不同：本维度统计
/// 文件系统已提交分配（RedoxFS `Node::blocks() × BLOCK_SIZE`），创建/扩展前预留，
/// 提交后只结算实际块，删除或截断回收后退费。归属在对象创建时快照到创建域，
/// 之后其它域读写同一对象仍记原所有者；共享块不重复计费。
pub const MAX_SPACE_DOMAINS: usize = 16;
/// 同时在途的空间预留上限（模型/服务容量）。
pub const MAX_SPACE_RESERVATIONS: usize = 64;

/// 磁盘空间每域/全局上限（字节，建议为块字节整数倍）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceQuotaLimits {
    /// 用户域（id ≥ 1）每域可占用的已分配字节；内核域 0 不受此限。
    pub per_domain: u64,
    /// 所有域合计的已分配字节上限。
    pub global: u64,
}

impl SpaceQuotaLimits {
    /// 构造一组上限。
    pub const fn new(per_domain: u64, global: u64) -> Self {
        Self { per_domain, global }
    }
}

/// 空间配额错误。局部/全局与其它配额维度保持同一区分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceQuotaError {
    /// 该域剩余空间不足，全局仍有余量。
    DomainExhausted { domain: u64, requested: u64 },
    /// 全局剩余空间不足；账本不锁存，后续释放后可继续。
    GlobalExhausted { requested: u64 },
    /// 域槽用尽（固定数组容量）。
    DomainTableFull,
    /// 预留槽用尽。
    ReservationTableFull,
    /// 预留不存在或已结算/释放。
    UnknownReservation { id: u64 },
    /// 结算量超过预留；账目不变。
    InvalidActual,
    /// 零字节预留不接受。
    Empty,
}

/// 空间配额预留回执。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceCharge {
    active: bool,
    id: u64,
    domain: u64,
    reserved: u64,
}

impl SpaceCharge {
    /// 非活动的占位回执（禁用配额或零字节操作）。
    pub const fn inactive() -> Self {
        Self {
            active: false,
            id: 0,
            domain: 0,
            reserved: 0,
        }
    }
    /// 是否实际占用预留（未启用配额时为假）。
    pub const fn is_active(self) -> bool {
        self.active
    }
    /// 预留编号。
    pub const fn id(self) -> u64 {
        self.id
    }
    /// 归属域快照。
    pub const fn domain(self) -> u64 {
        self.domain
    }
    /// 预留字节数。
    pub const fn reserved(self) -> u64 {
        self.reserved
    }
}

/// 单域已分配空间用量与累计统计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpaceUsage {
    /// 已提交的分配字节（含对象元数据块）。
    pub committed: u64,
    /// 正在预留（尚未提交）的字节。
    pub reserved: u64,
    /// 提交成功的分配字节累计。
    pub allocated_bytes: u64,
    /// 回收的分配字节累计。
    pub freed_bytes: u64,
    /// 预留失败/取消次数（含异常退出回收）。
    pub abandoned_reservations: u64,
}

#[derive(Clone, Copy, Debug)]
struct SpaceDomain {
    id: u64,
    usage: SpaceUsage,
}

impl SpaceDomain {
    const EMPTY: Self = Self {
        id: 0,
        usage: SpaceUsage {
            committed: 0,
            reserved: 0,
            allocated_bytes: 0,
            freed_bytes: 0,
            abandoned_reservations: 0,
        },
    };
}

/// 按域记账的磁盘已分配空间配额（用于 RedoxFS/Store 数据面）。
#[derive(Clone, Copy, Debug)]
pub struct SpaceQuota {
    enabled: bool,
    limits: SpaceQuotaLimits,
    domains: [SpaceDomain; MAX_SPACE_DOMAINS],
    domain_count: usize,
    global_committed: u64,
    global_reserved: u64,
    reservations: [Option<SpaceCharge>; MAX_SPACE_RESERVATIONS],
    next_id: u64,
}

impl SpaceQuota {
    /// 禁用配额：所有操作成功且不记账（默认/宿主模型的既有行为）。
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            limits: SpaceQuotaLimits::new(0, 0),
            domains: [SpaceDomain::EMPTY; MAX_SPACE_DOMAINS],
            domain_count: 0,
            global_committed: 0,
            global_reserved: 0,
            reservations: [None; MAX_SPACE_RESERVATIONS],
            next_id: 1,
        }
    }

    /// 启用配额并指定上线。
    pub const fn with_limits(limits: SpaceQuotaLimits) -> Self {
        Self {
            enabled: true,
            limits,
            ..Self::disabled()
        }
    }

    /// 是否启用。
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 当前上限。
    pub const fn limits(&self) -> SpaceQuotaLimits {
        self.limits
    }

    /// 全局已提交/预留字节。
    pub const fn global_usage(&self) -> (u64, u64) {
        (self.global_committed, self.global_reserved)
    }

    /// 某域用量；未登记返回 `None`。
    pub fn usage(&self, domain: u64) -> Option<SpaceUsage> {
        self.find_domain(domain)
            .map(|index| self.domains[index].usage)
    }

    /// 当前在途预留数。
    pub fn active_reservations(&self) -> usize {
        self.reservations.iter().flatten().count()
    }

    /// 为 `domain` 的即将分配预留 `bytes`。先全局后每域；失败不改变账目。
    ///
    /// 内核域（0）跳过每域上限但仍占全局额度；未启用时返回非活动回执。
    pub fn reserve(&mut self, domain: u64, bytes: u64) -> Result<SpaceCharge, SpaceQuotaError> {
        let inactive = SpaceCharge {
            active: false,
            id: 0,
            domain,
            reserved: 0,
        };
        if !self.enabled {
            return Ok(inactive);
        }
        if bytes == 0 {
            return Err(SpaceQuotaError::Empty);
        }
        let global_used = self
            .global_committed
            .checked_add(self.global_reserved)
            .ok_or(SpaceQuotaError::GlobalExhausted { requested: bytes })?;
        let global_next = global_used
            .checked_add(bytes)
            .ok_or(SpaceQuotaError::GlobalExhausted { requested: bytes })?;
        if global_next > self.limits.global {
            return Err(SpaceQuotaError::GlobalExhausted { requested: bytes });
        }
        let (index, fresh) = match self.find_domain(domain) {
            Some(index) => (index, false),
            None if self.domain_count < MAX_SPACE_DOMAINS => (self.domain_count, true),
            None => match self.idle_domain() {
                Some(index) => (index, true),
                None => return Err(SpaceQuotaError::DomainTableFull),
            },
        };
        if domain != KERNEL_DOMAIN {
            let usage = self.domains[index].usage;
            let used = usage.committed.checked_add(usage.reserved).ok_or(
                SpaceQuotaError::DomainExhausted {
                    domain,
                    requested: bytes,
                },
            )?;
            let next = used
                .checked_add(bytes)
                .ok_or(SpaceQuotaError::DomainExhausted {
                    domain,
                    requested: bytes,
                })?;
            if next > self.limits.per_domain {
                return Err(SpaceQuotaError::DomainExhausted {
                    domain,
                    requested: bytes,
                });
            }
        }
        let Some(slot) = self.reservations.iter().position(Option::is_none) else {
            return Err(SpaceQuotaError::ReservationTableFull);
        };
        if fresh {
            self.domains[index] = SpaceDomain::EMPTY;
            self.domains[index].id = domain;
            if index == self.domain_count {
                self.domain_count += 1;
            }
        }
        self.global_reserved += bytes;
        self.domains[index].usage.reserved += bytes;
        let id = self.next_id;
        self.next_id += 1;
        let charge = SpaceCharge {
            active: true,
            id,
            domain,
            reserved: bytes,
        };
        self.reservations[slot] = Some(charge);
        Ok(charge)
    }

    /// 提交预留：只把 `actual` 字节计入已分配，余额退回；`actual` 不得超过预留。
    pub fn commit(&mut self, charge: SpaceCharge, actual: u64) -> Result<(), SpaceQuotaError> {
        if !charge.active {
            return Ok(());
        }
        let Some(slot) = self.reservation_slot(charge) else {
            return Err(SpaceQuotaError::UnknownReservation { id: charge.id });
        };
        if actual > charge.reserved {
            return Err(SpaceQuotaError::InvalidActual);
        }
        self.reservations[slot] = None;
        self.global_reserved = self.global_reserved.saturating_sub(charge.reserved);
        if let Some(index) = self.find_domain(charge.domain) {
            let usage = &mut self.domains[index].usage;
            usage.reserved = usage.reserved.saturating_sub(charge.reserved);
            usage.committed += actual;
            usage.allocated_bytes += actual;
        }
        self.global_committed += actual;
        Ok(())
    }

    /// 放弃预留（失败/取消）：释放预留，不计分配量。
    pub fn abort(&mut self, charge: SpaceCharge) -> Result<(), SpaceQuotaError> {
        if !charge.active {
            return Ok(());
        }
        let Some(slot) = self.reservation_slot(charge) else {
            return Err(SpaceQuotaError::UnknownReservation { id: charge.id });
        };
        self.reservations[slot] = None;
        self.global_reserved = self.global_reserved.saturating_sub(charge.reserved);
        if let Some(index) = self.find_domain(charge.domain) {
            let usage = &mut self.domains[index].usage;
            usage.reserved = usage.reserved.saturating_sub(charge.reserved);
            usage.abandoned_reservations += 1;
        }
        Ok(())
    }

    /// 已提交分配的直接扣减（初始化基线/兼容旧调用）；受上限约束。
    pub fn add_committed(&mut self, domain: u64, bytes: u64) -> Result<(), SpaceQuotaError> {
        if !self.enabled || bytes == 0 {
            return Ok(());
        }
        let global_next = self
            .global_committed
            .checked_add(bytes)
            .ok_or(SpaceQuotaError::GlobalExhausted { requested: bytes })?;
        if global_next > self.limits.global {
            return Err(SpaceQuotaError::GlobalExhausted { requested: bytes });
        }
        let (index, fresh) = match self.find_domain(domain) {
            Some(index) => (index, false),
            None if self.domain_count < MAX_SPACE_DOMAINS => (self.domain_count, true),
            None => match self.idle_domain() {
                Some(index) => (index, true),
                None => return Err(SpaceQuotaError::DomainTableFull),
            },
        };
        if domain != KERNEL_DOMAIN {
            let used = self.domains[index].usage.committed + self.domains[index].usage.reserved;
            if used
                .checked_add(bytes)
                .is_none_or(|next| next > self.limits.per_domain)
            {
                return Err(SpaceQuotaError::DomainExhausted {
                    domain,
                    requested: bytes,
                });
            }
        }
        if fresh {
            self.domains[index] = SpaceDomain::EMPTY;
            self.domains[index].id = domain;
            if index == self.domain_count {
                self.domain_count += 1;
            }
        }
        self.domains[index].usage.committed += bytes;
        self.domains[index].usage.allocated_bytes += bytes;
        self.global_committed += bytes;
        Ok(())
    }

    /// 回收已提交空间（截断/删除/孤儿回收）：按域已提交量截断，不会透支其它域。
    /// 返回实际回收字节；未启用时无操作。
    pub fn free(&mut self, domain: u64, bytes: u64) -> u64 {
        if !self.enabled || bytes == 0 {
            return 0;
        }
        let Some(index) = self.find_domain(domain) else {
            return 0;
        };
        let available = self.domains[index]
            .usage
            .committed
            .min(self.global_committed);
        let freed = bytes.min(available);
        self.domains[index].usage.committed -= freed;
        self.domains[index].usage.freed_bytes += freed;
        self.global_committed -= freed;
        freed
    }

    /// 域异常退出：撤销该域全部未提交预留（已提交对象仍归其所有者，直到对象删除）。
    /// 返回回收的预留数。
    pub fn reclaim_domain(&mut self, domain: u64) -> usize {
        let mut reclaimed = 0usize;
        for slot in 0..MAX_SPACE_RESERVATIONS {
            let Some(charge) = self.reservations[slot] else {
                continue;
            };
            if charge.domain != domain {
                continue;
            }
            self.reservations[slot] = None;
            self.global_reserved = self.global_reserved.saturating_sub(charge.reserved);
            if let Some(index) = self.find_domain(domain) {
                let usage = &mut self.domains[index].usage;
                usage.reserved = usage.reserved.saturating_sub(charge.reserved);
                usage.abandoned_reservations += 1;
            }
            reclaimed += 1;
        }
        reclaimed
    }

    fn find_domain(&self, domain: u64) -> Option<usize> {
        self.domains[..self.domain_count]
            .iter()
            .position(|entry| entry.id == domain)
    }

    fn idle_domain(&self) -> Option<usize> {
        (0..self.domain_count).find(|&index| {
            self.domains[index].usage.committed == 0 && self.domains[index].usage.reserved == 0
        })
    }

    fn reservation_slot(&self, charge: SpaceCharge) -> Option<usize> {
        self.reservations.iter().position(|slot| {
            slot.as_ref()
                .is_some_and(|stored| stored.id == charge.id && stored.domain == charge.domain)
        })
    }
}
