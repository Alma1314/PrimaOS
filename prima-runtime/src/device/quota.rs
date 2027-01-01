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
//! `MAX_IO_DOMAINS=16`、`MAX_IO_LEASES=64` 是固定数组容量：块服务以生产限额使用
//! `IoQuotaLedger` 时受其约束（见 `is_consistent` 与宿主容量边界测试）；`NetworkQuota`
//! 无租约表，供网络服务与 virtio-net 设备路径共用。本模块仍不含 DMA/完成点/QEMU 计量。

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
///
/// `charged_*` 是成功预留的累计占用量，`released_*` 是所有结算路径
/// （完成/失败/取消/异常回收）从在途释放的完整预留量；`settled_*` 只是正常
/// 完成时的实际结算量（审计历史，与配额余量分开）。终态恒等式：
/// 初始占用 0 + `charged` - `released` = 期末在途活动（+ 未结算隔离项，仍留在
/// 活动租约中）；域间转移另以域内转入/转出量调整，不改变全局。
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
    /// 成功预留的磁盘字节累计。
    pub charged_disk_bytes: u64,
    /// 成功预留的磁盘请求数累计。
    pub charged_disk_requests: u64,
    /// 成功预留的网络线字节累计。
    pub charged_net_wire_bytes: u64,
    /// 成功预留的网络报文数累计。
    pub charged_net_packets: u64,
    /// 已从在途释放的磁盘字节（任一终态）。
    pub released_disk_bytes: u64,
    /// 已从在途释放的磁盘请求数。
    pub released_disk_requests: u64,
    /// 已从在途释放的网络线字节。
    pub released_net_wire_bytes: u64,
    /// 已从在途释放的网络报文数。
    pub released_net_packets: u64,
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
    transferred_in: IoCharges,
    transferred_out: IoCharges,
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
            charged_disk_bytes: 0,
            charged_disk_requests: 0,
            charged_net_wire_bytes: 0,
            charged_net_packets: 0,
            released_disk_bytes: 0,
            released_disk_requests: 0,
            released_net_wire_bytes: 0,
            released_net_packets: 0,
        },
        transferred_in: [0; IoDimension::COUNT],
        transferred_out: [0; IoDimension::COUNT],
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
        self.update_stats(domain, |stats| {
            stats.admitted_requests += 1;
            stats.charged_disk_bytes += request.disk_bytes;
            stats.charged_disk_requests += request.disk_requests;
            stats.charged_net_wire_bytes += request.net_wire_bytes;
            stats.charged_net_packets += request.net_packets;
        });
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
            record_release(stats, stored.request.charges());
        });
        Ok(())
    }

    /// 明确失败：退还全部预留，只记失败计数。
    pub fn fail(&mut self, lease: IoLease) -> Result<(), IoQuotaError> {
        let stored = self.take_lease(&lease)?;
        self.update_stats(stored.domain, |stats| {
            stats.failed_requests += 1;
            record_release(stats, stored.request.charges());
        });
        Ok(())
    }

    /// 取消确认：退还全部预留，只记取消计数。
    pub fn cancel(&mut self, lease: IoLease) -> Result<(), IoQuotaError> {
        let stored = self.take_lease(&lease)?;
        self.update_stats(stored.domain, |stats| {
            stats.cancelled_requests += 1;
            record_release(stats, stored.request.charges());
        });
        Ok(())
    }

    /// 当前活动（未结算/隔离）租约，可按 `domain` 追溯责任域。
    pub fn leases(&self) -> impl Iterator<Item = IoLease> + '_ {
        self.leases.iter().flatten().copied()
    }

    /// 域异常退出：回收该域全部在途租约并退还配额，返回回收数。
    ///
    /// 这些请求不计入“完成”或“失败”，只记 `abandoned_requests`；其它域不受影响。
    pub fn reclaim_domain(&mut self, domain: u64) -> usize {
        let mut reclaimed = 0usize;
        let mut released = [0u64; IoDimension::COUNT];
        for index in 0..MAX_IO_LEASES {
            let Some(lease) = self.leases[index] else {
                continue;
            };
            if lease.domain != domain {
                continue;
            }
            let charges = lease.request.charges();
            self.release_charges(domain, charges);
            for dimension in IoDimension::ALL {
                let i = dimension.index();
                released[i] += charges[i];
            }
            self.leases[index] = None;
            reclaimed += 1;
        }
        if reclaimed > 0 {
            let count = reclaimed as u64;
            self.update_stats(domain, |stats| {
                stats.abandoned_requests += count;
                record_release(stats, released);
            });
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
            self.domains[from_index].transferred_out[dim_index] += charges[dim_index];
            self.domains[to_index].used[dim_index] += charges[dim_index];
            self.domains[to_index].transferred_in[dim_index] += charges[dim_index];
        }
        if let Some(slot) = self.leases[index].as_mut() {
            slot.domain = to;
        }
        Ok(())
    }

    /// 对账检查：账本内部是否自洽（判定不泄漏、不重复结算的依据）。
    ///
    /// 检查三组不变量：
    /// - 全局在途用量等于全部活动租约各维度之和，也等于全部已登记域在途用量之和；
    /// - 每个已登记域的在途用量等于归属该域的活动租约各维度之和；
    /// - 全局 `admitted_requests` 等于完成、失败、取消、异常回收与仍活动租约数之和。
    ///
    /// 转移只改变租约归属域，不破坏上述用量守恒；域槽复用只发生在在途用量全零时，
    /// 也不破坏守恒。域级终态统计在转移后不必满足终态等式（受理统计留在原域），
    /// 本检查不要求它成立。
    pub fn is_consistent(&self) -> bool {
        let mut lease_global = [0u64; IoDimension::COUNT];
        let mut lease_domain = [[0u64; IoDimension::COUNT]; MAX_IO_DOMAINS];
        let mut active = 0u64;
        for lease in self.leases.iter().flatten() {
            let Some(index) = self.find_domain(lease.domain) else {
                return false;
            };
            active += 1;
            let charges = lease.request.charges();
            for dimension in IoDimension::ALL {
                let i = dimension.index();
                lease_global[i] += charges[i];
                lease_domain[index][i] += charges[i];
            }
        }
        for i in 0..self.domain_count {
            if self.domains[..i]
                .iter()
                .any(|other| other.id == self.domains[i].id)
            {
                return false;
            }
        }
        for dimension in IoDimension::ALL {
            let i = dimension.index();
            if lease_global[i] != self.global_used[i] {
                return false;
            }
            let mut total = 0u64;
            for index in 0..self.domain_count {
                if self.domains[index].used[i] != lease_domain[index][i] {
                    return false;
                }
                let stats = self.domains[index].stats;
                let charged = charged(stats)[i];
                let released = released(stats)[i];
                let inbound = self.domains[index].transferred_in[i];
                let outbound = self.domains[index].transferred_out[i];
                if !identity_holds(
                    charged,
                    inbound,
                    released,
                    outbound,
                    self.domains[index].used[i],
                ) {
                    return false;
                }
                total += self.domains[index].used[i];
            }
            if total != self.global_used[i] {
                return false;
            }
        }
        let stats = self.global_stats;
        for dimension in IoDimension::ALL {
            let i = dimension.index();
            if !identity_holds(
                charged(stats)[i],
                0,
                released(stats)[i],
                0,
                self.global_used[i],
            ) {
                return false;
            }
        }
        stats
            .completed_requests
            .checked_add(stats.failed_requests)
            .and_then(|sum| sum.checked_add(stats.cancelled_requests))
            .and_then(|sum| sum.checked_add(stats.abandoned_requests))
            .and_then(|sum| sum.checked_add(active))
            .is_some_and(|sum| sum == stats.admitted_requests)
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

fn record_release(stats: &mut IoStats, charges: IoCharges) {
    stats.released_disk_bytes += charges[IoDimension::DiskBytes.index()];
    stats.released_disk_requests += charges[IoDimension::DiskRequests.index()];
    stats.released_net_wire_bytes += charges[IoDimension::NetWireBytes.index()];
    stats.released_net_packets += charges[IoDimension::NetPackets.index()];
}

fn charged(stats: IoStats) -> IoCharges {
    [
        stats.charged_disk_bytes,
        stats.charged_disk_requests,
        stats.charged_net_wire_bytes,
        stats.charged_net_packets,
    ]
}

fn released(stats: IoStats) -> IoCharges {
    [
        stats.released_disk_bytes,
        stats.released_disk_requests,
        stats.released_net_wire_bytes,
        stats.released_net_packets,
    ]
}

/// 终态恒等式：初始 0 + 成功预留 + 转入 = 已释放 + 转出 + 期末活动。
fn identity_holds(charged: u64, inbound: u64, released: u64, outbound: u64, active: u64) -> bool {
    charged
        .checked_add(inbound)
        .zip(
            released
                .checked_add(outbound)
                .and_then(|sum| sum.checked_add(active)),
        )
        .is_some_and(|(left, right)| left == right)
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

/// 单域网络服务累计量。`wire_bytes`/`packets` 是**在途**量；
/// `settled_*` 是完成结算量；`released_*` 是失败/取消/复位/异常回收释放量。
/// `settled_payload_bytes` 只记录应用有效字节，不占配额。
/// 终态恒等式：`admitted_wire_bytes == wire_bytes + settled_wire_bytes +
/// released_wire_bytes`，报文同理；域槽复用时审计统计随新域重置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkQuotaUsage {
    /// 在途网络线字节。
    pub wire_bytes: u64,
    /// 在途报文数。
    pub packets: u64,
    /// 成功预留的线字节累计。
    pub admitted_wire_bytes: u64,
    /// 成功预留的报文数累计。
    pub admitted_packets: u64,
    /// 已结算网络线字节。
    pub settled_wire_bytes: u64,
    /// 已结算应用有效字节（只记录，不占配额）。
    pub settled_payload_bytes: u64,
    /// 已结算报文数。
    pub settled_packets: u64,
    /// 释放（失败/取消/复位/回收）的网络线字节。
    pub released_wire_bytes: u64,
    /// 释放的报文数。
    pub released_packets: u64,
}

impl NetworkQuotaUsage {
    /// 空用量。
    pub const EMPTY: Self = Self {
        wire_bytes: 0,
        packets: 0,
        admitted_wire_bytes: 0,
        admitted_packets: 0,
        settled_wire_bytes: 0,
        settled_payload_bytes: 0,
        settled_packets: 0,
        released_wire_bytes: 0,
        released_packets: 0,
    };
}

/// 一次网络发送预留的回执。禁用配额时 `is_active` 为假，结算/释放为空操作。
/// 回执只允许移动。即使同域另有等额发送，也不能重复结算。
///
/// ```compile_fail,E0382
/// use prima_runtime::device::{NetworkCharge, NetworkQuota};
/// fn replay(q: &mut NetworkQuota, ticket: NetworkCharge) {
///     q.complete(ticket);
///     q.release(ticket);
/// }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct NetworkCharge {
    active: bool,
    domain: u64,
    wire_bytes: u64,
    payload_bytes: u64,
    packets: u64,
}

impl NetworkCharge {
    /// 是否实际占用配额。
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 受理时快照的归属域。
    pub const fn domain(&self) -> u64 {
        self.domain
    }

    /// 预留的网络线字节。
    pub const fn wire_bytes(&self) -> u64 {
        self.wire_bytes
    }

    /// 记录的应用有效字节（不占配额）。
    pub const fn payload_bytes(&self) -> u64 {
        self.payload_bytes
    }

    /// 预留的报文数。
    pub const fn packets(&self) -> u64 {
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
/// 完成和取消均消费同一 [`NetworkCharge`]。
#[derive(Clone, Copy, Debug)]
pub struct NetworkQuota {
    enabled: bool,
    limits: IoQuotaLimits,
    domains: [u64; MAX_SERVICE_QUOTA_DOMAINS],
    usage: [NetworkQuotaUsage; MAX_SERVICE_QUOTA_DOMAINS],
    domain_count: usize,
    global_wire: u64,
    global_packets: u64,
    global_admitted_wire: u64,
    global_admitted_packets: u64,
    global_settled_wire: u64,
    global_settled_payload: u64,
    global_settled_packets: u64,
    global_released_wire: u64,
    global_released_packets: u64,
    /// 已检测到超过在途量的重复退款/结算。置位后
    /// `is_consistent` 保持失败，供审计发现；调用方仍应以单次所有权防止发生。
    overdrawn: bool,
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
            global_admitted_wire: 0,
            global_admitted_packets: 0,
            global_settled_wire: 0,
            global_settled_payload: 0,
            global_settled_packets: 0,
            global_released_wire: 0,
            global_released_packets: 0,
            overdrawn: false,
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
    /// 应用有效字节记为 0；需要同时记录时用 [`Self::reserve_with_payload`]。
    pub fn reserve(
        &mut self,
        domain: u64,
        wire_bytes: u64,
        packets: u64,
    ) -> Result<NetworkCharge, IoQuotaError> {
        self.reserve_with_payload(domain, wire_bytes, 0, packets)
    }

    /// 预留一次发送的线字节与报文，并附带只记录、不占配额的应用有效字节。
    pub fn reserve_with_payload(
        &mut self,
        domain: u64,
        wire_bytes: u64,
        payload_bytes: u64,
        packets: u64,
    ) -> Result<NetworkCharge, IoQuotaError> {
        let charge = NetworkCharge {
            active: false,
            domain,
            wire_bytes,
            payload_bytes,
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
        self.usage[index].admitted_wire_bytes += wire_bytes;
        self.usage[index].admitted_packets += packets;
        self.global_wire += wire_bytes;
        self.global_packets += packets;
        self.global_admitted_wire += wire_bytes;
        self.global_admitted_packets += packets;
        Ok(NetworkCharge {
            active: true,
            ..charge
        })
    }

    /// 发送成功入队：释放在途预留并累计已结算量（含应用有效字节）。
    pub fn complete(&mut self, charge: NetworkCharge) {
        if !charge.active {
            return;
        }
        self.refund(&charge);
        if let Some(index) = self.find_domain(charge.domain) {
            let usage = &mut self.usage[index];
            usage.settled_wire_bytes += charge.wire_bytes;
            usage.settled_payload_bytes += charge.payload_bytes;
            usage.settled_packets += charge.packets;
        }
        self.global_settled_wire += charge.wire_bytes;
        self.global_settled_payload += charge.payload_bytes;
        self.global_settled_packets += charge.packets;
    }

    /// 发送失败/取消/复位/回收：释放在途预留并累计释放量，不记结算量。
    pub fn release(&mut self, charge: NetworkCharge) {
        if !charge.active {
            return;
        }
        self.refund(&charge);
        if let Some(index) = self.find_domain(charge.domain) {
            self.usage[index].released_wire_bytes += charge.wire_bytes;
            self.usage[index].released_packets += charge.packets;
        }
        self.global_released_wire += charge.wire_bytes;
        self.global_released_packets += charge.packets;
    }

    /// 只退还在途余量（complete/release 共用的非累计部分）。若退费超过当前
    /// 在途量，置 `overdrawn` 供对账发现。
    fn refund(&mut self, charge: &NetworkCharge) {
        if self.global_wire < charge.wire_bytes || self.global_packets < charge.packets {
            self.overdrawn = true;
        }
        self.global_wire = self.global_wire.saturating_sub(charge.wire_bytes);
        self.global_packets = self.global_packets.saturating_sub(charge.packets);
        if let Some(index) = self.find_domain(charge.domain) {
            let usage = &mut self.usage[index];
            if usage.wire_bytes < charge.wire_bytes || usage.packets < charge.packets {
                self.overdrawn = true;
            }
            usage.wire_bytes = usage.wire_bytes.saturating_sub(charge.wire_bytes);
            usage.packets = usage.packets.saturating_sub(charge.packets);
        } else {
            self.overdrawn = true;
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

    /// 全局成功预留的 `(线字节, 报文数)` 累计。
    pub const fn global_admitted(&self) -> (u64, u64) {
        (self.global_admitted_wire, self.global_admitted_packets)
    }

    /// 全局已结算应用有效字节。
    pub const fn global_settled_payload(&self) -> u64 {
        self.global_settled_payload
    }

    /// 全局已释放 `(线字节, 报文数)`。
    pub const fn global_released(&self) -> (u64, u64) {
        (self.global_released_wire, self.global_released_packets)
    }

    /// 对账检查：未出现超退，全局在途等于各已登记域在途之和，域 id 不重复，
    /// 且每个域与全局满足终态恒等式（成功预留 = 在途 + 已结算 + 已释放）。
    pub fn is_consistent(&self) -> bool {
        if self.overdrawn {
            return false;
        }
        let mut wire = 0u64;
        let mut packets = 0u64;
        for index in 0..self.domain_count {
            if self.domains[..index]
                .iter()
                .any(|other| *other == self.domains[index])
            {
                return false;
            }
            let usage = self.usage[index];
            if !identity_holds(
                usage.admitted_wire_bytes,
                0,
                usage.settled_wire_bytes,
                usage.released_wire_bytes,
                usage.wire_bytes,
            ) || !identity_holds(
                usage.admitted_packets,
                0,
                usage.settled_packets,
                usage.released_packets,
                usage.packets,
            ) {
                return false;
            }
            wire += usage.wire_bytes;
            packets += usage.packets;
        }
        let global_ok = identity_holds(
            self.global_admitted_wire,
            0,
            self.global_settled_wire,
            self.global_released_wire,
            self.global_wire,
        ) && identity_holds(
            self.global_admitted_packets,
            0,
            self.global_settled_packets,
            self.global_released_packets,
            self.global_packets,
        );
        global_ok && wire == self.global_wire && packets == self.global_packets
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        SERVICE_BLOCK_QUOTA_GLOBAL_BYTES, SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS,
        SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES, SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS,
        SERVICE_NET_QUOTA_GLOBAL_PACKETS, SERVICE_NET_QUOTA_GLOBAL_WIRE,
        SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS, SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
    };

    const BLOCK_REQUEST_CHARGE: u64 = 4096 + 16;

    fn io_limits(per_domain: [u64; 4], global: [u64; 4]) -> IoQuotaLimits {
        IoQuotaLimits::new(per_domain, global)
    }

    fn net_limits(
        per_wire: u64,
        per_packets: u64,
        global_wire: u64,
        global_packets: u64,
    ) -> IoQuotaLimits {
        IoQuotaLimits::new(
            [0, 0, per_wire, per_packets],
            [0, 0, global_wire, global_packets],
        )
    }

    fn block_production_limits() -> IoQuotaLimits {
        io_limits(
            [
                SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES,
                SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS,
                0,
                0,
            ],
            [
                SERVICE_BLOCK_QUOTA_GLOBAL_BYTES,
                SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS,
                0,
                0,
            ],
        )
    }

    fn mixed_request() -> IoRequest {
        IoRequest {
            disk_bytes: 40,
            disk_requests: 1,
            net_wire_bytes: 60,
            net_payload_bytes: 50,
            net_packets: 1,
        }
    }

    #[test]
    fn production_block_ledger_exhausts_lease_slots_before_quota_dimensions() {
        let mut ledger = IoQuotaLedger::new(block_production_limits());
        let mut leases = [None; MAX_IO_LEASES];
        for slot in &mut leases {
            *slot = Some(
                ledger
                    .admit_block(1, BLOCK_REQUEST_CHARGE)
                    .expect("within 64 lease slots"),
            );
        }
        assert_eq!(ledger.active_leases(), MAX_IO_LEASES);
        assert_eq!(
            ledger.in_flight(1, IoDimension::DiskRequests),
            MAX_IO_LEASES as u64
        );
        assert_eq!(
            ledger.in_flight(1, IoDimension::DiskBytes),
            MAX_IO_LEASES as u64 * BLOCK_REQUEST_CHARGE
        );
        assert!(ledger.in_flight(1, IoDimension::DiskBytes) < SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES);
        assert!(ledger.global_in_flight(IoDimension::DiskBytes) < SERVICE_BLOCK_QUOTA_GLOBAL_BYTES);
        // 第 65 个请求先撞全局租约槽，而不是任何域/全局额度维度。
        assert_eq!(
            ledger.admit_block(1, BLOCK_REQUEST_CHARGE),
            Err(IoQuotaError::LeaseTableFull)
        );
        assert_eq!(
            ledger.admit_block(2, BLOCK_REQUEST_CHARGE),
            Err(IoQuotaError::LeaseTableFull)
        );
        assert!(!ledger.is_failed_stop());
        assert!(ledger.is_consistent());
        // 槽容量错误不锁存：结算一个后立即恢复准入。
        ledger
            .complete(
                leases[0].take().expect("first lease"),
                IoActual::full(&IoRequest::disk(BLOCK_REQUEST_CHARGE)),
            )
            .expect("complete one");
        let resumed = ledger
            .admit_block(2, BLOCK_REQUEST_CHARGE)
            .expect("slot reused");
        assert!(ledger.is_consistent());
        ledger.fail(resumed).expect("release resumed");
        for lease in leases.into_iter().flatten() {
            ledger.fail(lease).expect("release remainder");
        }
        assert_eq!(ledger.active_leases(), 0);
        assert!(ledger.is_consistent());
    }

    #[test]
    fn production_block_constants_order_bytes_before_requests_and_leases() {
        // 生产常量算术：4 KiB 读写请求每笔计 4112 字节、1 请求。
        let per_bytes = SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES;
        let per_requests = SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS;
        assert!(4080 * BLOCK_REQUEST_CHARGE <= per_bytes);
        assert!(4081 * BLOCK_REQUEST_CHARGE > per_bytes && 4081 <= per_requests);
        // 即使没有 64 槽限制，每域字节维度也会在第 4081 笔先于 4096 请求上限耗尽。
        let global_bytes = SERVICE_BLOCK_QUOTA_GLOBAL_BYTES;
        let global_requests = SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS;
        assert!(16320 * BLOCK_REQUEST_CHARGE <= global_bytes);
        assert!(16321 * BLOCK_REQUEST_CHARGE > global_bytes && 16321 <= global_requests);
        // 而且 64 个租约槽在两者之前先耗尽（64 × 4112 字节远低于任一字节上限）。
        assert!(MAX_IO_LEASES as u64 * BLOCK_REQUEST_CHARGE < per_bytes);
        assert!(MAX_IO_LEASES as u64 * BLOCK_REQUEST_CHARGE < global_bytes);
        assert!((MAX_IO_LEASES as u64) < global_requests);
        assert!((MAX_IO_LEASES as u64) < per_requests);
        // 域上限先于共享租约表检查：同域 65 个请求报 DomainExhausted，另一域报 LeaseTableFull。
        let mut ledger =
            IoQuotaLedger::new(io_limits([1_000_000, 64, 0, 0], [10_000_000, 1000, 0, 0]));
        let mut leases = [None; MAX_IO_LEASES];
        for slot in &mut leases {
            *slot = Some(ledger.admit_block(1, 16).expect("domain 1 within 64"));
        }
        assert_eq!(
            ledger.admit_block(1, 16),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::DiskRequests,
            })
        );
        assert_eq!(ledger.admit_block(2, 16), Err(IoQuotaError::LeaseTableFull));
        assert!(ledger.is_consistent());
    }

    #[test]
    fn local_exhaustion_isolates_other_domain_and_extends_until_request_cap() {
        // 每域 50 字节/2 请求；域 1 两笔 30 字节在途耗尽字节维度。
        let mut ledger = IoQuotaLedger::new(io_limits([50, 2, 50, 2], [1000, 64, 1000, 64]));
        let first = ledger.admit_block(1, 30).expect("first");
        assert_eq!(
            ledger.admit_block(1, 30),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::DiskBytes,
            })
        );
        // 字节够但请求数不够时也整次拒绝、零扣费。
        let second = ledger
            .admit_block(1, 20)
            .expect("second fits bytes and requests");
        assert_eq!(
            ledger.admit_block(1, 10),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::DiskBytes,
            })
        );
        assert!(!ledger.is_failed_stop());
        // 另一域在域 1 耗尽期间持续完成请求。
        for _ in 0..3 {
            let other = ledger.admit_block(2, 40).expect("domain 2 progresses");
            ledger
                .complete(other, IoActual::full(&IoRequest::disk(40)))
                .expect("domain 2 completes");
        }
        assert!(ledger.is_consistent());
        ledger.fail(first).expect("release first");
        ledger.fail(second).expect("release second");
        let recovered = ledger.admit_block(1, 50).expect("domain 1 recovers");
        ledger
            .complete(recovered, IoActual::full(&IoRequest::disk(50)))
            .expect("complete recovered");
        assert!(ledger.is_consistent());
        // 请求数维度独立耗尽：字节有余但请求上限 2 已满。
        let mut requests = IoQuotaLedger::new(io_limits([1000, 2, 0, 0], [1000, 64, 0, 0]));
        let a = requests.admit_block(1, 1).expect("r1");
        let b = requests.admit_block(1, 1).expect("r2");
        assert_eq!(
            requests.admit_block(1, 1),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::DiskRequests,
            })
        );
        assert_eq!(
            requests.in_flight(1, IoDimension::DiskBytes),
            2,
            "rejected request charges nothing"
        );
        requests.fail(a).expect("release a");
        requests.fail(b).expect("release b");
        assert!(requests.is_consistent());
    }

    #[test]
    fn transfer_preserves_totals_and_failed_transfer_changes_nothing() {
        // 接收域只有 1 个报文额度；先自占 1 个，再转移带报文的租约必须整体失败。
        let mut ledger = IoQuotaLedger::new(io_limits([100, 8, 100, 1], [1000, 64, 1000, 16]));
        let owned = ledger.admit(1, mixed_request()).expect("mixed lease");
        let receiver = ledger
            .admit(2, IoRequest::network(10, 10, 1))
            .expect("receiver packet");
        let global_before = [
            ledger.global_in_flight(IoDimension::DiskBytes),
            ledger.global_in_flight(IoDimension::DiskRequests),
            ledger.global_in_flight(IoDimension::NetWireBytes),
            ledger.global_in_flight(IoDimension::NetPackets),
        ];
        assert_eq!(
            ledger.transfer_lease(owned, 2),
            Err(IoQuotaError::DomainExhausted {
                domain: 2,
                dimension: IoDimension::NetPackets,
            })
        );
        // 失败转移不改双方账目与全局守恒。
        assert_eq!(ledger.domain_usage(1), Some([40, 1, 60, 1]));
        assert_eq!(ledger.domain_usage(2), Some([0, 0, 10, 1]));
        assert_eq!(
            global_before,
            [
                ledger.global_in_flight(IoDimension::DiskBytes),
                ledger.global_in_flight(IoDimension::DiskRequests),
                ledger.global_in_flight(IoDimension::NetWireBytes),
                ledger.global_in_flight(IoDimension::NetPackets),
            ]
        );
        assert!(ledger.is_consistent());
        ledger
            .complete(receiver, IoActual::full(&IoRequest::network(10, 10, 1)))
            .expect("free packet");
        let global_before_transfer = [
            ledger.global_in_flight(IoDimension::DiskBytes),
            ledger.global_in_flight(IoDimension::DiskRequests),
            ledger.global_in_flight(IoDimension::NetWireBytes),
            ledger.global_in_flight(IoDimension::NetPackets),
        ];
        // 现在转移成功：原域清零、接收域增加、全局逐维不变。
        ledger.transfer_lease(owned, 2).expect("transfer with room");
        assert_eq!(ledger.domain_usage(1), Some([0, 0, 0, 0]));
        assert_eq!(ledger.domain_usage(2), Some([40, 1, 60, 1]));
        assert_eq!(
            global_before_transfer,
            [
                ledger.global_in_flight(IoDimension::DiskBytes),
                ledger.global_in_flight(IoDimension::DiskRequests),
                ledger.global_in_flight(IoDimension::NetWireBytes),
                ledger.global_in_flight(IoDimension::NetPackets),
            ]
        );
        assert!(ledger.is_consistent());
        // 转移后的租约在接收域异常退出时被回收；重复结算被拒绝，审计保持一致。
        assert_eq!(ledger.reclaim_domain(2), 1);
        assert_eq!(ledger.active_leases(), 0);
        assert_eq!(ledger.in_flight(2, IoDimension::DiskBytes), 0);
        assert_eq!(ledger.in_flight(2, IoDimension::NetPackets), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::NetPackets), 0);
        let stats = ledger.domain_stats(2).expect("domain 2 stats");
        assert_eq!(stats.completed_requests, 1);
        assert_eq!(stats.abandoned_requests, 1);
        assert_eq!(
            ledger
                .domain_stats(1)
                .expect("domain 1 stats")
                .admitted_requests,
            1
        );
        assert_eq!(
            ledger.complete(owned, IoActual::full(&mixed_request())),
            Err(IoQuotaError::UnknownLease { id: owned.id() })
        );
        assert!(ledger.is_consistent());
    }

    #[test]
    fn abnormal_exit_reconciles_every_counter_and_double_settlement_is_rejected() {
        let mut ledger = IoQuotaLedger::new(io_limits([50, 2, 50, 2], [1000, 64, 1000, 64]));
        let done = ledger.admit_block(1, 30).expect("a");
        ledger
            .complete(
                done,
                IoActual {
                    disk_bytes: 20,
                    ..IoActual::default()
                },
            )
            .expect("short completion");
        let active_a = ledger.admit_block(1, 30).expect("b");
        let failed = ledger.admit_block(1, 10).expect("d");
        ledger.fail(failed).expect("fail d");
        let active_b = ledger.admit_block(1, 20).expect("e fills 50 bytes");
        assert_eq!(
            ledger.admit_block(1, 1),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::DiskBytes,
            })
        );
        let net = ledger.admit(1, IoRequest::network(40, 32, 2)).expect("c");
        assert_eq!(
            ledger.admit(1, IoRequest::network(1, 1, 1)),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::NetPackets
            })
        );
        // 另一域在域 1 耗尽期间完整跑完自己的请求。
        let other = ledger.admit_block(2, 40).expect("domain 2");
        ledger
            .complete(other, IoActual::full(&IoRequest::disk(40)))
            .expect("domain 2 completes");
        assert!(ledger.is_consistent());

        let active_before = ledger.active_leases();
        assert_eq!(active_before, 3);
        assert_eq!(ledger.reclaim_domain(1), 3);
        assert_eq!(ledger.active_leases(), 0);
        assert_eq!(ledger.in_flight(1, IoDimension::DiskBytes), 0);
        assert_eq!(ledger.in_flight(1, IoDimension::DiskRequests), 0);
        assert_eq!(ledger.in_flight(1, IoDimension::NetWireBytes), 0);
        assert_eq!(ledger.in_flight(1, IoDimension::NetPackets), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::NetWireBytes), 0);
        let stats = ledger.domain_stats(1).expect("domain 1 stats");
        assert_eq!(stats.admitted_requests, 5);
        assert_eq!(stats.completed_requests, 1);
        assert_eq!(stats.failed_requests, 1);
        assert_eq!(stats.cancelled_requests, 0);
        assert_eq!(stats.abandoned_requests, 3);
        assert_eq!(stats.settled_disk_bytes, 20);
        assert_eq!(stats.settled_disk_requests, 1);
        assert_eq!(stats.settled_net_wire_bytes, 0);
        assert_eq!(stats.settled_net_payload_bytes, 0);
        assert_eq!(stats.settled_net_packets, 0);
        let global = ledger.global_stats();
        assert_eq!(global.admitted_requests, 6);
        assert_eq!(global.completed_requests, 2);
        assert_eq!(global.failed_requests, 1);
        assert_eq!(global.abandoned_requests, 3);
        assert_eq!(global.settled_disk_bytes, 60);
        assert!(ledger.is_consistent());
        // 已回收租约逐项拒绝二次结算/退费。
        for lease in [active_a, active_b] {
            assert_eq!(
                ledger.fail(lease),
                Err(IoQuotaError::UnknownLease { id: lease.id() })
            );
            assert_eq!(
                ledger.complete(lease, IoActual::full(&lease.request())),
                Err(IoQuotaError::UnknownLease { id: lease.id() })
            );
        }
        assert_eq!(
            ledger.cancel(net),
            Err(IoQuotaError::UnknownLease { id: net.id() })
        );
        // 回收不残留：两个域都能重新用满各自额度。
        let _again = ledger.admit_block(1, 50).expect("domain 1 recovers");
        let second = ledger
            .admit_block(2, 50)
            .expect("domain 2 still progresses");
        assert_eq!(ledger.reclaim_domain(1), 1);
        ledger.fail(second).expect("release second");
        assert_eq!(ledger.reclaim_domain(2), 0);
        assert_eq!(ledger.active_leases(), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 0);
        assert!(ledger.is_consistent());
    }

    #[test]
    fn audit_rejects_corrupted_ledger_state() {
        let mut ledger = IoQuotaLedger::new(io_limits([100, 4, 100, 4], [1000, 16, 1000, 16]));
        let lease = ledger.admit(1, mixed_request()).expect("admit");
        assert!(ledger.is_consistent());
        let saved = ledger.global_used[0];
        ledger.global_used[0] += 1;
        assert!(!ledger.is_consistent());
        ledger.global_used[0] = saved;
        let saved = ledger.domains[0].used[2];
        ledger.domains[0].used[2] += 1;
        assert!(!ledger.is_consistent());
        ledger.domains[0].used[2] = saved;
        let saved = ledger.global_stats.completed_requests;
        ledger.global_stats.completed_requests += 1;
        assert!(!ledger.is_consistent());
        ledger.global_stats.completed_requests = saved;
        assert!(ledger.is_consistent());
        ledger
            .complete(lease, IoActual::full(&mixed_request()))
            .expect("complete");
        assert!(ledger.is_consistent());
        let saved = ledger.global_used[1];
        ledger.global_used[1] = 1;
        assert!(!ledger.is_consistent());
        ledger.global_used[1] = saved;
        assert!(ledger.is_consistent());
    }

    fn ledger_state(
        ledger: &IoQuotaLedger,
        domain: u64,
        other: u64,
    ) -> (
        usize,
        IoCharges,
        IoStats,
        [Option<IoCharges>; 2],
        [Option<IoStats>; 2],
    ) {
        (
            ledger.active_leases(),
            ledger.global_used,
            ledger.global_stats(),
            [ledger.domain_usage(domain), ledger.domain_usage(other)],
            [ledger.domain_stats(domain), ledger.domain_stats(other)],
        )
    }

    #[test]
    fn capacity_errors_are_distinct_and_other_domains_keep_progress() {
        let domain = 0x0000_0002_0000_0007u64;
        let other = 0x0000_0002_0000_0008u64;
        // 域额度（disk-test 夹具把每域请求额度调为 1）：仅该域拒绝，63 个租约槽仍空闲。
        let mut fixture_limits = block_production_limits();
        fixture_limits.per_domain[IoDimension::DiskRequests.index()] = 1;
        let mut ledger = IoQuotaLedger::new(fixture_limits);
        let domain_lease = ledger
            .admit_block(domain, BLOCK_REQUEST_CHARGE)
            .expect("domain 1 first request");
        assert_eq!(
            ledger.admit_block(domain, BLOCK_REQUEST_CHARGE),
            Err(IoQuotaError::DomainExhausted {
                domain,
                dimension: IoDimension::DiskRequests,
            })
        );
        assert_eq!(ledger.active_leases(), 1);
        assert!(!ledger.is_failed_stop());
        // 另一域在域额度耗尽期间仍可预留并完成，不共享该域的拒绝。
        let other_lease = ledger
            .admit_block(other, BLOCK_REQUEST_CHARGE)
            .expect("other domain reserves");
        ledger
            .complete(
                other_lease,
                IoActual::full(&IoRequest::disk(BLOCK_REQUEST_CHARGE)),
            )
            .expect("other domain completes");
        assert_eq!(ledger.active_leases(), 1);
        assert_eq!(ledger.in_flight(other, IoDimension::DiskRequests), 0);
        ledger.fail(domain_lease).expect("release domain lease");
        assert_eq!(ledger.active_leases(), 0);
        assert!(ledger.is_consistent());

        // 生产常量下共享租约表 64 槽先于域 4096 请求额度耗尽；LeaseTableFull 不锁存。
        let mut production = IoQuotaLedger::new(block_production_limits());
        let mut leases = [None; MAX_IO_LEASES];
        for slot in &mut leases {
            *slot = Some(
                production
                    .admit_block(domain, BLOCK_REQUEST_CHARGE)
                    .expect("within 64 lease slots"),
            );
        }
        assert_eq!(
            production.in_flight(domain, IoDimension::DiskRequests),
            MAX_IO_LEASES as u64
        );
        assert_eq!(
            production.admit_block(domain, BLOCK_REQUEST_CHARGE),
            Err(IoQuotaError::LeaseTableFull)
        );
        assert_eq!(
            production.admit_block(other, BLOCK_REQUEST_CHARGE),
            Err(IoQuotaError::LeaseTableFull)
        );
        assert!(!production.is_failed_stop());
        for lease in leases.into_iter().flatten() {
            production.fail(lease).expect("release lease");
        }
        assert_eq!(production.active_leases(), 0);
        assert!(production.is_consistent());

        // 全局额度：独立变体且锁存 fail-stop；已在途请求仍各结算一次，新请求全部拒绝。
        let mut global_limits = block_production_limits();
        global_limits.global[IoDimension::DiskRequests.index()] = 2;
        let mut global = IoQuotaLedger::new(global_limits);
        let a = global.admit_block(domain, 16).expect("first global slot");
        let b = global.admit_block(other, 16).expect("second global slot");
        assert_eq!(
            global.admit_block(domain, 16),
            Err(IoQuotaError::GlobalExhausted {
                dimension: IoDimension::DiskRequests,
            })
        );
        assert!(global.is_failed_stop());
        assert_eq!(
            global.admit_block(other, 16),
            Err(IoQuotaError::FailStopped)
        );
        global.fail(a).expect("settle a once");
        global
            .complete(b, IoActual::full(&IoRequest::disk(16)))
            .expect("settle b once");
        assert_eq!(
            global.admit_block(domain, 16),
            Err(IoQuotaError::FailStopped)
        );
        assert_eq!(global.active_leases(), 0);
        assert_eq!(global.global_in_flight(IoDimension::DiskRequests), 0);
        assert!(global.is_consistent());
    }

    #[test]
    fn production_cross_domain_reservation_survives_one_blocked_domain() {
        let mut ledger = IoQuotaLedger::new(block_production_limits());
        let blocked = 0x0000_0003_0000_0001u64;
        let live = 0x0000_0003_0000_0002u64;
        let mut held = [None; MAX_IO_LEASES - 1];
        for slot in &mut held {
            *slot = Some(
                ledger
                    .admit_block(blocked, BLOCK_REQUEST_CHARGE)
                    .expect("blocked domain holds 63 slots"),
            );
        }
        // 最后一个共享槽可由另一域反复预留/完成，期间 blocked 域在途计数不变。
        for _ in 0..4 {
            let lease = ledger
                .admit_block(live, BLOCK_REQUEST_CHARGE)
                .expect("last lease slot available to other domain");
            ledger
                .complete(
                    lease,
                    IoActual::full(&IoRequest::disk(BLOCK_REQUEST_CHARGE)),
                )
                .expect("other domain completes");
        }
        assert_eq!(ledger.in_flight(blocked, IoDimension::DiskRequests), 63);
        assert_eq!(ledger.in_flight(live, IoDimension::DiskRequests), 0);
        // live 域持有最后一个共享槽（未结算，模拟超时在途）：64 槽满时两域都只会
        // 看到 LeaseTableFull，而不是域额度错误或全局 fail-stop。
        let pending = ledger
            .admit_block(live, BLOCK_REQUEST_CHARGE)
            .expect("live domain takes the last slot");
        assert_eq!(ledger.active_leases(), MAX_IO_LEASES);
        assert_eq!(
            ledger.admit_block(blocked, BLOCK_REQUEST_CHARGE),
            Err(IoQuotaError::LeaseTableFull)
        );
        assert_eq!(
            ledger.admit_block(live, BLOCK_REQUEST_CHARGE),
            Err(IoQuotaError::LeaseTableFull)
        );
        assert!(!ledger.is_failed_stop());
        // live 域结算一次释放最后一个槽；blocked 域仍持有 63 槽直到异常退出回收。
        ledger.fail(pending).expect("settle live pending once");
        assert_eq!(ledger.active_leases(), MAX_IO_LEASES - 1);
        assert_eq!(ledger.in_flight(blocked, IoDimension::DiskRequests), 63);
        let other = ledger
            .admit_block(live, BLOCK_REQUEST_CHARGE)
            .expect("freed slot is reusable by live domain");
        ledger.fail(other).expect("release reused slot");
        // blocked 域异常退出回收 63 槽与额度；全局与另一域计数归零且无泄漏。
        assert_eq!(ledger.reclaim_domain(blocked), 63);
        assert_eq!(ledger.active_leases(), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::DiskRequests), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 0);
        assert!(ledger.is_consistent());
        let recovered = ledger
            .admit_block(blocked, BLOCK_REQUEST_CHARGE)
            .expect("blocked domain recovers after reclaim");
        ledger.fail(recovered).expect("release recovered");
        assert!(ledger.is_consistent());
    }

    #[test]
    fn lease_settles_once_across_complete_fail_cancel_timeout_and_reclaim() {
        let mut ledger =
            IoQuotaLedger::new(io_limits([1000, 8, 1000, 8], [10_000, 64, 10_000, 64]));
        let domain = 5u64;
        let other = 6u64;

        // 超时路径：租约保持未结算（设备完成丢失），另一域仍可预留与完成。
        let timed_out = ledger.admit_block(domain, 16).expect("timeout lease");
        let other_done = ledger.admit_block(other, 16).expect("other domain");
        ledger
            .complete(other_done, IoActual::full(&IoRequest::disk(16)))
            .expect("other completes while timeout lease held");
        assert_eq!(ledger.active_leases(), 1);
        assert_eq!(ledger.in_flight(other, IoDimension::DiskRequests), 0);
        ledger
            .settle_block(timed_out, BlockIoOutcome::Failed)
            .expect("timeout settles as failed once");
        let after_timeout = ledger_state(&ledger, domain, other);
        for result in [
            ledger.settle_block(timed_out, BlockIoOutcome::Failed),
            ledger.settle_block(timed_out, BlockIoOutcome::Cancelled),
            ledger.settle_block(timed_out, BlockIoOutcome::Completed(0)),
            ledger.complete(timed_out, IoActual::full(&timed_out.request())),
            ledger.fail(timed_out),
            ledger.cancel(timed_out),
        ] {
            assert_eq!(
                result,
                Err(IoQuotaError::UnknownLease { id: timed_out.id() })
            );
        }
        assert_eq!(ledger_state(&ledger, domain, other), after_timeout);
        assert_eq!(
            ledger.reclaim_domain(domain),
            0,
            "settled lease is not reclaimed twice"
        );
        assert_eq!(ledger_state(&ledger, domain, other), after_timeout);

        // 正常完成（短写实际量）后所有重复结算路径均被拒且不重复扣减。
        let completed = ledger.admit_block(domain, 16).expect("complete path");
        ledger
            .complete(
                completed,
                IoActual {
                    disk_bytes: 8,
                    ..IoActual::default()
                },
            )
            .expect("short actual");
        let after_complete = ledger_state(&ledger, domain, other);
        assert_eq!(
            ledger.fail(completed),
            Err(IoQuotaError::UnknownLease { id: completed.id() })
        );
        assert_eq!(
            ledger.cancel(completed),
            Err(IoQuotaError::UnknownLease { id: completed.id() })
        );
        assert_eq!(
            ledger.settle_block(completed, BlockIoOutcome::Completed(0)),
            Err(IoQuotaError::UnknownLease { id: completed.id() })
        );
        assert_eq!(ledger_state(&ledger, domain, other), after_complete);

        // 取消后重复 fail/complete 不再释放额度或增加计数。
        let cancelled = ledger.admit_block(domain, 16).expect("cancel path");
        ledger.cancel(cancelled).expect("cancel once");
        let after_cancel = ledger_state(&ledger, domain, other);
        assert_eq!(
            ledger.fail(cancelled),
            Err(IoQuotaError::UnknownLease { id: cancelled.id() })
        );
        assert_eq!(
            ledger.complete(cancelled, IoActual::default()),
            Err(IoQuotaError::UnknownLease { id: cancelled.id() })
        );
        assert_eq!(ledger_state(&ledger, domain, other), after_cancel);

        // 失败后重复 cancel/complete 不再释放额度或增加计数。
        let failed = ledger.admit_block(domain, 16).expect("fail path");
        ledger.fail(failed).expect("fail once");
        let after_fail = ledger_state(&ledger, domain, other);
        assert_eq!(
            ledger.cancel(failed),
            Err(IoQuotaError::UnknownLease { id: failed.id() })
        );
        assert_eq!(
            ledger.complete(failed, IoActual::default()),
            Err(IoQuotaError::UnknownLease { id: failed.id() })
        );
        assert_eq!(ledger_state(&ledger, domain, other), after_fail);

        // 异常退出回收同样只结算一次；二次回收不改变账目。
        let reclaimed = ledger.admit_block(other, 16).expect("reclaim path");
        assert_eq!(ledger.reclaim_domain(other), 1);
        let after_reclaim = ledger_state(&ledger, domain, other);
        assert_eq!(ledger.reclaim_domain(other), 0);
        assert_eq!(
            ledger.fail(reclaimed),
            Err(IoQuotaError::UnknownLease { id: reclaimed.id() })
        );
        assert_eq!(
            ledger.complete(reclaimed, IoActual::default()),
            Err(IoQuotaError::UnknownLease { id: reclaimed.id() })
        );
        assert_eq!(ledger_state(&ledger, domain, other), after_reclaim);

        assert_eq!(ledger.active_leases(), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 0);
        assert_eq!(ledger.global_in_flight(IoDimension::DiskRequests), 0);
        let global = ledger.global_stats();
        assert_eq!(global.admitted_requests, 6);
        assert_eq!(global.completed_requests, 2);
        assert_eq!(global.failed_requests, 2, "timeout + explicit fail path");
        assert_eq!(global.cancelled_requests, 1);
        assert_eq!(global.abandoned_requests, 1);
        assert_eq!(global.settled_disk_bytes, 24);
        assert!(ledger.is_consistent());

        // 槽位与额度均未泄漏：两个域仍能重新预留。
        let again = ledger.admit_block(domain, 16).expect("slot reused");
        let other_again = ledger.admit_block(other, 16).expect("other slot reused");
        ledger.fail(again).expect("release again");
        ledger.fail(other_again).expect("release other again");
        assert_eq!(ledger.active_leases(), 0);
        assert!(ledger.is_consistent());
    }

    #[test]
    fn network_quota_isolates_domain_exhaustion_and_single_owner_release() {
        // 每域 76 线字节/1 报文；域 1 占满后仅域 1 拒绝，域 2 可预留并完成。
        let mut quota = NetworkQuota::with_limits(net_limits(76, 1, 1000, 16));
        let one = quota
            .reserve_with_payload(1, 76, 64, 1)
            .expect("domain 1 packet");
        assert_eq!(
            quota.reserve_with_payload(1, 76, 64, 1),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::NetWireBytes,
            })
        );
        let two = quota
            .reserve_with_payload(2, 76, 64, 1)
            .expect("domain 2 progresses");
        quota.complete(two);
        assert_eq!(quota.global_in_flight(), (76, 1));
        assert_eq!(quota.global_settled(), (76, 1));
        // 释放域 1 后恢复；同一回执只释放一次（所有方以 Option/状态保证单次持有）。
        quota.release(one);
        assert_eq!(quota.global_in_flight(), (0, 0));
        assert_eq!(quota.global_released(), (76, 1));
        let again = quota
            .reserve_with_payload(1, 76, 64, 1)
            .expect("domain 1 recovered");
        quota.release(again);
        let usage = quota.usage(1).expect("domain 1 usage");
        assert_eq!(usage.wire_bytes, 0);
        assert_eq!(usage.packets, 0);
        assert_eq!(usage.settled_wire_bytes, 0);
        assert_eq!(usage.released_wire_bytes, 152);
        assert_eq!(usage.released_packets, 2);
        assert!(quota.is_consistent());
        // 报文维度独立耗尽：线字节有余但报文已满时报 NetPackets；另一域报文独立。
        let mut packets = NetworkQuota::with_limits(net_limits(1000, 1, 10_000, 16));
        let _held = packets.reserve(1, 10, 1).expect("packet held");
        assert_eq!(
            packets.reserve(1, 10, 1),
            Err(IoQuotaError::DomainExhausted {
                domain: 1,
                dimension: IoDimension::NetPackets,
            })
        );
        let other = packets.reserve(2, 10, 1).expect("other domain packet");
        packets.release(other);
        assert!(packets.is_consistent());
    }

    #[test]
    fn network_quota_records_payload_release_and_reconciles() {
        let mut quota = NetworkQuota::with_limits(net_limits(100, 8, 200, 3));
        let a = quota
            .reserve_with_payload(1, 76, 64, 1)
            .expect("domain 1 packet");
        assert_eq!(a.payload_bytes(), 64);
        assert_eq!(a.domain(), 1);
        assert_eq!(a.wire_bytes(), 76);
        assert_eq!(a.packets(), 1);
        let b = quota
            .reserve_with_payload(2, 76, 64, 1)
            .expect("domain 2 packet");
        // 全局线字节 152 + 76 超 200：区分全局耗尽且不锁存。
        assert_eq!(
            quota.reserve_with_payload(3, 76, 64, 1),
            Err(IoQuotaError::GlobalExhausted {
                dimension: IoDimension::NetWireBytes,
            })
        );
        quota.release(b);
        assert_eq!(quota.global_in_flight(), (76, 1));
        assert_eq!(quota.global_released(), (76, 1));
        assert_eq!(quota.global_settled(), (0, 0));
        let usage = quota.usage(2).expect("domain 2 usage");
        assert_eq!(usage.released_wire_bytes, 76);
        assert_eq!(usage.released_packets, 1);
        assert_eq!(usage.settled_payload_bytes, 0);
        // 释放后同一容量可被第三域取得；完成后记线字节、应用字节与报文。
        let c = quota
            .reserve_with_payload(3, 76, 64, 1)
            .expect("after release");
        assert!(quota.is_consistent());
        quota.complete(a);
        quota.complete(c);
        assert_eq!(quota.global_in_flight(), (0, 0));
        assert_eq!(quota.global_settled(), (152, 2));
        assert_eq!(quota.global_settled_payload(), 128);
        assert_eq!(quota.global_released(), (76, 1));
        let usage = quota.usage(1).expect("domain 1");
        assert_eq!(usage.wire_bytes, 0);
        assert_eq!(usage.packets, 0);
        assert_eq!(usage.settled_wire_bytes, 76);
        assert_eq!(usage.settled_payload_bytes, 64);
        assert_eq!(usage.settled_packets, 1);
        assert!(quota.is_consistent());
        // 报文维度独立：重新用满 3 个全局报文后，第 4 个在全局报文维度被拒。
        let held = [
            quota.reserve(1, 1, 1).expect("p1"),
            quota.reserve(1, 1, 1).expect("p2"),
        ];
        let last = quota.reserve(2, 1, 1).expect("p3");
        assert_eq!(
            quota.reserve(3, 1, 1),
            Err(IoQuotaError::GlobalExhausted {
                dimension: IoDimension::NetPackets,
            })
        );
        quota.release(last);
        for charge in held {
            quota.release(charge);
        }
        assert!(quota.is_consistent());
        // 审计能发现被破坏的全局守恒。
        quota.global_wire += 1;
        assert!(!quota.is_consistent());
    }

    #[test]
    fn network_production_caps_exceed_virtio_inflight_capacity() {
        use crate::device::net::{MAX_FRAME, MAX_RX_BUFFERS, MAX_TX_BUFFERS, NET_HEADER_LEN};
        let wire = (NET_HEADER_LEN + MAX_FRAME) as u64;
        // 单域在途最多是全部 TX/RX 缓冲槽（设备队列先耗尽），远低于生产网络上限。
        assert!(MAX_TX_BUFFERS as u64 * wire < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE);
        assert!((MAX_TX_BUFFERS as u64) < SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS);
        assert!(MAX_RX_BUFFERS as u64 * wire < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE);
        assert!(MAX_TX_BUFFERS as u64 * wire < SERVICE_NET_QUOTA_GLOBAL_WIRE);
        assert!(((MAX_TX_BUFFERS + MAX_RX_BUFFERS) as u64) < SERVICE_NET_QUOTA_GLOBAL_PACKETS);
        // 设备路径用生产限额时：4 个发送槽占不满配额，第 5 次是队列/缓冲 Again。
        let mut quota = NetworkQuota::with_limits(net_limits(
            SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
            SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS,
            SERVICE_NET_QUOTA_GLOBAL_WIRE,
            SERVICE_NET_QUOTA_GLOBAL_PACKETS,
        ));
        for _ in 0..MAX_TX_BUFFERS {
            quota
                .reserve_with_payload(1, wire, MAX_FRAME as u64, 1)
                .expect("within device capacity");
        }
        assert!(quota.usage(1).expect("usage").wire_bytes < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE);
        assert!(quota.is_consistent());
        // 生产上限下 4096 报文需要远超设备缓冲的并发槽位（此处仅核算术边界）。
        assert!(SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS > (MAX_TX_BUFFERS + MAX_RX_BUFFERS) as u64);
    }
}
