//! Independent BETA task's authenticated block service (disk-store configuration).
use core::sync::atomic::{Ordering, fence};
use prima_drivers::block::Device;
use prima_runtime::device::{BlockIoOutcome, IoQuotaLedger, IoQuotaLimits};
use prima_runtime::{Capability, Message, Runtime, TaskId, X86_64Transport, device::block::*};

type Rt = Runtime<X86_64Transport>;
/// DG-3-4：块服务单线程；账本放静态区，避免把约 6 KiB 账本放到 4 页服务栈上。
static BLOCK_QUOTA: spinning_top::Spinlock<Option<IoQuotaLedger>> =
    spinning_top::Spinlock::new(None);

pub struct Server {
    manager: u64,
    client: u64,
    reply: Option<Capability>,
    mapped: bool,
    sequence: u32,
    device: Option<Device>,
    failed: bool,
    #[cfg(feature = "disk-test")]
    injected: bool,
    /// DG-3-4：是否启用按认证客户端域的在途块请求配额。
    quota: bool,
}
impl Server {
    pub const fn new(manager: u64) -> Self {
        Self {
            manager,
            client: 0,
            reply: None,
            mapped: false,
            sequence: 0,
            device: None,
            failed: false,
            #[cfg(feature = "disk-test")]
            injected: false,
            quota: false,
        }
    }

    /// DG-3-4：在块服务提交点启用域配额（默认构造不变）。
    pub fn with_io_quota(mut self, limits: IoQuotaLimits) -> Self {
        // A synchronous disk-test server cannot otherwise exhaust 4096
        // in-flight requests before its 64 lease slots run out.
        #[cfg(feature = "disk-test")]
        let limits = {
            let mut fixture = limits;
            fixture.per_domain[prima_runtime::device::IoDimension::DiskRequests.index()] = 1;
            fixture
        };
        *BLOCK_QUOTA.lock() = Some(IoQuotaLedger::new(limits));
        self.quota = true;
        self
    }

    /// 当前是否启用块请求配额（宿主/探针检查）。
    pub fn quota_enabled(&self) -> bool {
        self.quota
    }

    fn quota_error_reply(&mut self, rt: &Rt, seq: u32, ctl: u64) -> bool {
        #[cfg(feature = "disk-test")]
        crate::disk_witness::diagnostic(42);
        let _ = rt.write_user_u32(ctl + 20, 1);
        fence(Ordering::Release);
        let _ = rt.write_user_u32(ctl + 16, seq);
        if let Some(reply) = self.reply {
            let _ = rt.yield_to(reply);
        }
        true
    }

    pub fn handle(&mut self, rt: &Rt, manager: TaskId, message: Message) -> bool {
        let source = message.sender.map_or(0, |id| {
            u64::from(id.as_raw()) | (u64::from(message.sender_generation) << 32)
        });
        let tag = message.payload & 0xffff_0000_0000_0000;
        if tag == CONNECT {
            if message.sender != Some(manager)
                || source != self.manager
                || self.manager == 0
                || self.mapped
            {
                return true;
            }
            if let (Some(segment), Some(reply)) = (message.capabilities[0], message.capabilities[1])
                && let Ok(task) = rt.self_capability()
                && let Ok(client) = rt.task_cookie(TaskId::from_raw(message.payload as u32))
                && rt.memseg_map(segment, task, 0, SERVER_VA, 2, RW).is_ok()
            {
                self.client = client;
                self.reply = Some(reply);
                self.mapped = true;
                #[cfg(feature = "disk-test")]
                {
                    if !check_block(client, self.manager) {
                        crate::disk_witness::finish(b"Q7C|block=0\n");
                    }
                    crate::disk_witness::line(b"Q7C|block=1\n");
                    crate::disk_witness::diagnostic(31);
                }
            }
            return true;
        }
        if tag != REQUEST {
            return false;
        }

        let seq = message.payload as u32;
        if !self.mapped
            || source != self.client
            || seq == 0
            || self.sequence.checked_add(1) != Some(seq)
        {
            return true;
        }
        self.sequence = seq;
        fence(Ordering::Acquire);
        let ctl = SERVER_VA + CONTROL;
        // DG-3-4：在读取设备/提交队列前按受理快照（客户端域）预留本次块请求。
        // The control page is shared: never re-read the opcode after admission.
        let operation = rt.read_user_u32(ctl + 4);
        let request_bytes = match operation.unwrap_or(0) {
            READ | WRITE => BLOCK_BYTES as u64 + 16,
            _ => 16,
        };
        let lease = if self.quota {
            let admitted = BLOCK_QUOTA
                .lock()
                .as_mut()
                .map(|quota| quota.admit_block(self.client, request_bytes));
            match admitted {
                Some(Ok(lease)) => Some(lease),
                Some(Err(error)) => {
                    // 7-G：区分域额度（1）、账本 64 租约槽（4）等准入结局；
                    // 只写本地控制页诊断字，不改变既有失败位协议。
                    #[cfg(feature = "driver-death")]
                    {
                        let class = crate::driver_recovery::classify_admission(error);
                        let _ = rt.write_user_u32(ctl + 28, class.code());
                    }
                    let _ = error;
                    return self.quota_error_reply(rt, seq, ctl);
                }
                None => return self.quota_error_reply(rt, seq, ctl),
            }
        } else {
            None
        };
        #[cfg(feature = "disk-test")]
        let mut recovered = false;
        let result = (|| {
            if rt.read_user_u32(ctl)? != seq {
                return Err(prima_runtime::Error::InvalidInput);
            }
            let op = operation?;
            let block = rt.read_user_u64(ctl + 8)?;
            if self.failed {
                return Err(prima_runtime::Error::InvalidResponse);
            }
            if !matches!(op, READ | WRITE | FLUSH | SIZE)
                || ((op == SIZE || op == FLUSH) && block != 0)
            {
                return Err(prima_runtime::Error::InvalidInput);
            }
            if self.device.is_none() {
                self.device = Some(Device::open(rt)?);
                #[cfg(feature = "disk-test")]
                if self.device.as_ref().is_some_and(|device| device.read_only) {
                    crate::disk_witness::read_only();
                }
            }
            let device = self
                .device
                .as_mut()
                .ok_or(prima_runtime::Error::InvalidResponse)?;
            let mut bytes = [0; BLOCK_BYTES];
            if op == WRITE {
                rt.read_user_bytes(SERVER_VA, &mut bytes)?;
            }
            #[cfg(feature = "disk-test")]
            let inject = op == READ && device.partition_start() != 0 && !self.injected;
            #[cfg(not(feature = "disk-test"))]
            let inject = false;
            let first = if inject {
                #[cfg(feature = "disk-test")]
                {
                    self.injected = true;
                }
                device.read_with_budget(rt, block, &mut bytes, 0)
            } else {
                device.execute(rt, op, block, &mut bytes)
            };
            // 既有恢复路径：在原任务内关闭并重开设备，且只对超时 READ 重发一次
            // （单次分支、无重试循环；重发失败直接终结）。WRITE/FLUSH/SIZE 永不
            // 重放；设备与租约保持单一，直到唯一终态回复。
            if retry_read(op, first) {
                let geometry = (device.capacity, device.partition_start(), device.read_only);
                self.device
                    .take()
                    .ok_or(prima_runtime::Error::InvalidResponse)?
                    .close(rt)?;
                let replacement = Device::open(rt)?;
                if geometry
                    != (
                        replacement.capacity,
                        replacement.partition_start(),
                        replacement.read_only,
                    )
                {
                    return Err(prima_runtime::Error::InvalidResponse);
                }
                self.device
                    .insert(replacement)
                    .execute(rt, READ, block, &mut bytes)?;
                #[cfg(feature = "disk-test")]
                if inject {
                    recovered = true;
                }
            } else {
                first?;
            }
            let device = self
                .device
                .as_ref()
                .ok_or(prima_runtime::Error::InvalidResponse)?;
            if op == READ {
                rt.write_user_bytes(SERVER_VA, &bytes)?;
            }
            rt.write_user_bytes(ctl + 24, &device.capacity.to_le_bytes())?;
            Ok(())
        })();
        let settled = if let Some(lease) = lease {
            let actual = if matches!(operation, Ok(READ | WRITE)) && result.is_ok() {
                BLOCK_BYTES as u64
            } else {
                0
            };
            let outcome = if result.is_ok() {
                BlockIoOutcome::Completed(actual)
            } else {
                BlockIoOutcome::Failed
            };
            // BETA serves one synchronous client. Every terminal path must
            // release the only live lease before publishing completion.
            BLOCK_QUOTA.lock().as_mut().is_some_and(|quota| {
                quota.settle_block(lease, outcome).is_ok() && quota.active_leases() == 0
            })
        } else {
            !self.quota
        };
        let failed = result.is_err() || !settled;
        #[cfg(feature = "driver-death")]
        {
            // 7-G：设备队列满（6）与轮询超时（7）或其它设备错误（8）分列；
            // 准入已成功后才可能到达这里，不与配额拒绝混为同一结局。
            let class = match &result {
                Ok(()) => crate::driver_recovery::CapacityClass::Admitted,
                Err(error) => {
                    let queue_full = self
                        .device
                        .as_ref()
                        .is_some_and(|device| device.queue_full());
                    crate::driver_recovery::classify_submit_error(*error, queue_full)
                }
            };
            let _ = rt.write_user_u32(ctl + 28, class.code());
        }
        if failed {
            #[cfg(feature = "disk-test")]
            crate::disk_witness::diagnostic(41);
            self.failed = true;
        }
        #[cfg(feature = "disk-test")]
        if recovered && !failed && self.quota {
            crate::disk_witness::line(b"G7|read_recovered=1\n");
        }
        let _ = rt.write_user_u32(ctl + 20, u32::from(failed));
        fence(Ordering::Release);
        let _ = rt.write_user_u32(ctl + 16, seq);
        if let Some(reply) = self.reply {
            let _ = rt.yield_to(reply);
        }
        true
    }
}

// Exercise the connected client's real ledger before the first device request.
// The reservations here never reach the virtqueue.
#[cfg(feature = "disk-test")]
fn check_block(client: u64, other: u64) -> bool {
    use prima_runtime::device::{IoDimension, IoQuotaError};
    let mut guard = BLOCK_QUOTA.lock();
    let Some(q) = guard.as_mut() else {
        return false;
    };
    if client == 0 || other == 0 || other == client || q.active_leases() != 0 {
        return false;
    }
    let Ok(full) = q.admit_block(
        client,
        prima_runtime::protocol::SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES,
    ) else {
        return false;
    };
    if !matches!(q.admit_block(client,16),Err(IoQuotaError::DomainExhausted{domain,dimension:IoDimension::DiskBytes}) if domain==client)
    {
        return false;
    }
    let Ok(b) = q.admit_block(other, 16) else {
        return false;
    };
    if q.settle_block(b, BlockIoOutcome::Cancelled).is_err()
        || q.settle_block(full, BlockIoOutcome::Failed).is_err()
    {
        return false;
    }
    // 重复结算/重复完成同一租约不得二次退款：必须报 UnknownLease 且账目不变。
    if !matches!(
        q.settle_block(full, BlockIoOutcome::Failed),
        Err(IoQuotaError::UnknownLease { .. })
    ) || !matches!(
        q.complete(
            b,
            prima_runtime::device::IoActual::full(&prima_runtime::device::IoRequest::disk(16))
        ),
        Err(IoQuotaError::UnknownLease { .. })
    ) {
        return false;
    }
    let Ok(retry) = q.admit_block(client, 16) else {
        return false;
    };
    if !matches!(q.admit_block(client,16),Err(IoQuotaError::DomainExhausted{domain,dimension:IoDimension::DiskRequests}) if domain==client)
    {
        return false;
    }
    if !matches!(q.settle_block(retry, BlockIoOutcome::Cancelled), Ok(()))
        || !matches!(
            q.settle_block(retry, BlockIoOutcome::Cancelled),
            Err(IoQuotaError::UnknownLease { .. })
        )
    {
        return false;
    }
    // 终态恒等式：全部成功预留已释放且无在途，审计历史独立保留。
    let stats = q.global_stats();
    stats.charged_disk_bytes == stats.released_disk_bytes
        && stats.charged_disk_requests == stats.released_disk_requests
        && stats.settled_disk_bytes == 0
        && stats.settled_disk_requests == 0
        && q.active_leases() == 0
        && q.global_in_flight(IoDimension::DiskBytes) == 0
        && q.global_in_flight(IoDimension::DiskRequests) == 0
        && q.is_consistent()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_manager_cannot_configure_block_service() {
        let mut server = Server::new((2 << 32) | 7);
        let rt = Runtime::x86_64();
        let message = Message {
            payload: CONNECT | 9,
            sender: Some(TaskId::from_raw(7)),
            sender_generation: 1,
            id: 1,
            capabilities: [None, None],
        };
        assert!(server.handle(&rt, TaskId::from_raw(7), message));
        assert!(!server.mapped);
        assert_eq!(server.client, 0);
        assert_eq!(server.sequence, 0);
    }

    #[test]
    fn stale_generation_request_is_rejected_without_advancing_sequence() {
        let runtime = Runtime::x86_64();
        let mut server = Server::new((2 << 32) | 7);
        server.mapped = true;
        server.client = (2 << 32) | 9;
        server.sequence = 4;
        // 同 task id、旧代次：即使序号恰好为当前+1也不得受理。
        let stale = Message {
            payload: REQUEST | 5,
            sender: Some(TaskId::from_raw(9)),
            sender_generation: 1,
            id: 1,
            capabilities: [None, None],
        };
        assert!(server.handle(&runtime, TaskId::from_raw(7), stale));
        assert_eq!(server.sequence, 4);
        // 当前代次但跳号（旧序号重放）同样被拒绝。
        let replay = Message {
            payload: REQUEST | 4,
            sender: Some(TaskId::from_raw(9)),
            sender_generation: 2,
            id: 2,
            capabilities: [None, None],
        };
        assert!(server.handle(&runtime, TaskId::from_raw(7), replay));
        assert_eq!(server.sequence, 4);
    }

    #[test]
    fn capacity_classes_distinguish_domain_lease_global_queue_and_timeout() {
        use crate::driver_recovery::{CapacityClass, classify_admission, classify_submit_error};
        use prima_runtime::device::{IoDimension, IoQuotaError};
        let domain = classify_admission(IoQuotaError::DomainExhausted {
            domain: 7,
            dimension: IoDimension::DiskRequests,
        });
        let global = classify_admission(IoQuotaError::GlobalExhausted {
            dimension: IoDimension::DiskRequests,
        });
        let stopped = classify_admission(IoQuotaError::FailStopped);
        let lease = classify_admission(IoQuotaError::LeaseTableFull);
        let queue = classify_submit_error(prima_runtime::Error::Again, true);
        let timeout = classify_submit_error(prima_runtime::Error::Again, false);
        assert_eq!(
            domain,
            CapacityClass::DomainQuota {
                dimension: IoDimension::DiskRequests
            }
        );
        assert_eq!(
            global,
            CapacityClass::GlobalQuota {
                dimension: IoDimension::DiskRequests
            }
        );
        assert_eq!(stopped, CapacityClass::FailStopped);
        assert_eq!(lease, CapacityClass::LeaseTableFull);
        assert_eq!(queue, CapacityClass::DeviceQueueFull);
        assert_eq!(timeout, CapacityClass::DeviceTimeout);
        let codes = [
            domain.code(),
            global.code(),
            stopped.code(),
            lease.code(),
            queue.code(),
            timeout.code(),
        ];
        assert_eq!(codes, [1, 2, 3, 4, 6, 7]);
        for (i, left) in codes.iter().enumerate() {
            for right in &codes[i + 1..] {
                assert_ne!(left, right, "capacity classes must not be conflated");
            }
        }
    }

    #[cfg(feature = "disk-test")]
    #[test]
    fn disk_test_fixture_lowers_domain_request_limit_independent_of_lease_slots() {
        use prima_runtime::device::IoDimension;
        use prima_runtime::protocol::{
            SERVICE_BLOCK_QUOTA_GLOBAL_BYTES, SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS,
            SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES, SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS,
        };
        let production = IoQuotaLimits::new(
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
        );
        let server = Server::new((2 << 32) | 7).with_io_quota(production);
        assert!(server.quota_enabled());
        {
            let mut guard = BLOCK_QUOTA.lock();
            let ledger = guard.as_mut().expect("fixture ledger");
            let limits = ledger.limits();
            // 仅每域请求额度被夹具调为 1；字节与全局额度保持生产值。
            assert_eq!(limits.per_domain[IoDimension::DiskRequests.index()], 1);
            assert_eq!(
                limits.per_domain[IoDimension::DiskBytes.index()],
                SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES
            );
            assert_eq!(limits.global, production.global);
            assert_ne!(limits, production);
        }
        let client = (2u64 << 32) | 9;
        let other = (2u64 << 32) | 10;
        // 域额度路径独立于 64 租约槽与另一域：拒绝仅限该域，另一域可预留并完成。
        assert!(check_block(client, other));
        {
            let mut guard = BLOCK_QUOTA.lock();
            let ledger = guard.as_mut().expect("fixture ledger");
            assert_eq!(ledger.active_leases(), 0);
            assert_eq!(ledger.global_in_flight(IoDimension::DiskBytes), 0);
            assert_eq!(ledger.global_in_flight(IoDimension::DiskRequests), 0);
            assert!(!ledger.is_failed_stop());
            assert!(ledger.is_consistent());
        }
        *BLOCK_QUOTA.lock() = None;
    }
}

/// 单次超时读重发判定：仅 READ 且首次返回 `Again`（有界轮询预算耗尽）时为真；
/// 修复路径无重试循环，写入/刷盘/容量查询永不重放。
fn retry_read(op: u32, result: prima_runtime::Result<()>) -> bool {
    op == READ && result == Err(prima_runtime::Error::Again)
}

#[cfg(test)]
#[test]
fn only_timed_out_reads_can_be_reissued() {
    use prima_runtime::Error;
    assert!(retry_read(READ, Err(Error::Again)));
    for op in [WRITE, FLUSH, SIZE] {
        assert!(!retry_read(op, Err(Error::Again)));
    }
    assert!(!retry_read(READ, Ok(())));
    assert!(!retry_read(READ, Err(Error::InvalidResponse)));
    assert!(!retry_read(READ, Err(Error::ResourceExhausted)));
    assert!(!retry_read(READ, Err(Error::InvalidInput)));
}
