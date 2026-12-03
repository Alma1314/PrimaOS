//! S6-M1 / M1b：内核门控（Gate）与请求生命周期。
//!
//! 本模块是[协议收口](../docs/superpowers/specs/2026-10-29-stage6-m1-protocol.md)的内核对象层：
//! 一个固定服务者 Task、多个客户端绑定、有界 FIFO 队列、每绑定预留一个请求槽与一个私有等待对象。
//! 客户端 trap 之后由服务者经 `SYS_GATE_*` 读取原始 `number`/6 个参数并答复；内核只搬运不透明
//! `u64`，不比较调用号、不选择 Linux errno（S6-X3）。
//!
//! **本切片的边界**：这里只落地对象、预留、队列、一次性答复与清理事务，并用 host 单测钉住；
//! 原生 73–78 与 syscall/int80 入口由 syscall 适配层接线。适配层在同一个不可调度区间内调用
//! [`BootstrapState::gate_reply`]（它已写入客户端保存帧的 `rax`），随后才允许调度；
//! `gate_copy_in/out` 复用显式 root 的页表/COW 事务。
//!
//! 失败关闭：所有门控事务在任何变更前预检审计容量；不足时记录首次诊断并返回
//! [`Error::AuditFull`]，由 [`gate_audit`](super::gate_audit) 的全局停止控制器接管。
//!
//! 表存放在静态 arena，实例索引复用审计区段号（与 `gate_audit` 的诊断单元同一模式），
//! 因此不增加 `BootstrapState` 的 13 KiB 结构体尺寸。
use super::*;
use crate::handle::Handle;
use crate::rights::{Right, Rights};

/// 门控对象上限（模型常量，不是机器 ABI 保证）。
pub const MAX_GATES: usize = 16;
/// 绑定/未决请求槽上限：每个绑定在 attach 时预留一个请求槽。
pub const MAX_BINDINGS: usize = 64;
/// 每个门控可递送队列深度；满后进入 `WaitingCapacity`。
pub const QUEUE_DEPTH: usize = 8;
/// `gate_wait` 输出布局：12 个小端 `u64`，共 96 字节。
pub const OUTPUT_WORDS: usize = 12;
pub const OUTPUT_BYTES: u64 = (OUTPUT_WORDS * 8) as u64;
/// 输出布局版本。
pub const VERSION: u64 = 1;

/// Gate 根权利：`{Derive, GateAttach, GateServe}`。
pub const GATE_ROOT_RIGHTS: Rights =
    Rights::from_rights(&[Right::Derive, Right::GateAttach, Right::GateServe]);
/// 请求根权利：`{Derive, GateServe}`。
pub const REQUEST_ROOT_RIGHTS: Rights = Rights::from_rights(&[Right::Derive, Right::GateServe]);

#[cfg(not(test))]
const GATE_REGIONS: usize = 1;
#[cfg(test)]
const GATE_REGIONS: usize = 512;

static GATES: crate::arena::Arena<GateRecord, MAX_GATES, GATE_REGIONS> = crate::arena::Arena::new();
static BINDINGS: crate::arena::Arena<BindingRecord, MAX_BINDINGS, GATE_REGIONS> =
    crate::arena::Arena::new();
static REQUESTS: crate::arena::Arena<RequestRecord, MAX_BINDINGS, GATE_REGIONS> =
    crate::arena::Arena::new();

/// Per-instance table identity, keyed by the audit region exactly like the
/// fail-stop diagnostic cell. Keeps `BootstrapState` within its size guard.
static TABLES: StaticCell<[Option<Tables>; GATE_REGIONS]> = StaticCell::new([None; GATE_REGIONS]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// 权限/身份不匹配（缺 GateAttach/GateServe、非固定服务者、非持有者）。
    Denied,
    /// 门控/绑定/槽位/等待对象额度不足。
    Capacity,
    /// 目标状态不允许（非 Ready、已有绑定、已有未决 trap）。
    Busy,
    /// 对象已终结或代次不匹配。
    Stale,
    /// 审计耗尽：内核进入全局 fail-stop，不把内部错误返回给客户端。
    AuditFull,
}

/// 请求状态；`Idle` 表示该绑定预留的槽当前空闲。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    WaitingCapacity,
    Queued,
    Delivered,
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Replied,
    Aborted,
    Orphaned,
    Cancelled,
}

/// 门控对象。内容在静态 arena；[`Tables`] 只持有区段句柄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateRecord {
    pub id: u32,
    pub service: u32,
    pub service_cookie: u64,
    pub shared_root: bool,
    pub root_cap: Handle,
    pub live: bool,
    pub bindings: u32,
    pub service_wait: Option<completion::CompletionWait>,
    pub service_ticket: Option<completion::CompletionTicket>,
    pub queue: [u32; QUEUE_DEPTH],
    pub queue_head: u32,
    pub queue_len: u32,
    pub capacity: [u32; MAX_BINDINGS],
    pub capacity_head: u32,
    pub capacity_len: u32,
}

/// 单个客户端的绑定；预留的私有等待对象在客户端销毁前一直归它所有。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingRecord {
    pub task: u32,
    pub cookie: u64,
    /// Root incarnation captured at attach; mappings are frozen while bound.
    pub root: Option<(u64, u64)>,
    pub gate: u32,
    /// 服务授权消失后该客户端 trap 的返回值（`attach` 配置）。
    pub orphan: u64,
    pub slot: u32,
    pub wait: completion::CompletionWait,
    pub active: bool,
}

/// 单个请求；`id` 单调分配、永不复用，槽位在绑定存续期内复用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestRecord {
    pub id: u32,
    pub gate: u32,
    pub binding: u32,
    pub client: u32,
    pub client_cookie: u64,
    pub number: u64,
    pub args: [u64; 6],
    pub flags: u64,
    pub phase: Phase,
    pub terminal: u64,
    pub ticket: Option<completion::CompletionTicket>,
    pub root_cap: Option<Handle>,
}

impl RequestRecord {
    const IDLE: Self = Self {
        id: 0,
        gate: 0,
        binding: 0,
        client: 0,
        client_cookie: 0,
        number: 0,
        args: [0; 6],
        flags: 0,
        phase: Phase::Idle,
        terminal: 0,
        ticket: None,
        root_cap: None,
    };
}

/// 门控表（区段句柄 + 单调 id 游标），存放在静态 `TABLES`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tables {
    gates: crate::arena::ArenaSlice,
    bindings: crate::arena::ArenaSlice,
    requests: crate::arena::ArenaSlice,
    pub next_gate: u32,
    pub next_request: u32,
    pub gate_count: u32,
    pub binding_count: u32,
}

impl Tables {
    pub fn claim() -> Self {
        Self {
            gates: GATES.claim(),
            bindings: BINDINGS.claim(),
            requests: REQUESTS.claim(),
            next_gate: 1,
            next_request: 1,
            gate_count: 0,
            binding_count: 0,
        }
    }

    pub fn find(&self, id: u32) -> Option<GateRecord> {
        if id == 0 {
            return None;
        }
        GATES.get(self.gates, id as usize - 1)
    }

    fn write(&self, gate: GateRecord) {
        GATES.set(self.gates, gate.id as usize - 1, Some(gate));
    }

    pub fn binding(&self, slot: u32) -> Option<BindingRecord> {
        BINDINGS.get(self.bindings, slot as usize)
    }

    fn set_binding(&self, slot: u32, binding: Option<BindingRecord>) {
        BINDINGS.set(self.bindings, slot as usize, binding);
    }

    pub fn slot_request(&self, slot: u32) -> Option<RequestRecord> {
        REQUESTS.get(self.requests, slot as usize)
    }

    fn set_request(&self, slot: u32, request: RequestRecord) {
        REQUESTS.set(self.requests, slot as usize, Some(request));
    }

    fn clear_request(&self, slot: u32) {
        REQUESTS.set(
            self.requests,
            slot as usize,
            Some(RequestRecord {
                binding: slot,
                ..RequestRecord::IDLE
            }),
        );
    }

    /// 按单调请求 id 查找；终结后 id 已清零，旧 id 不再命中。
    pub fn request(&self, id: u32) -> Option<RequestRecord> {
        (0..MAX_BINDINGS as u32).find_map(|slot| {
            self.slot_request(slot)
                .filter(|request| request.phase != Phase::Idle && request.id == id)
        })
    }

    fn request_slot_of(&self, id: u32) -> Option<u32> {
        (0..MAX_BINDINGS as u32).find(|slot| {
            self.slot_request(*slot)
                .is_some_and(|request| request.phase != Phase::Idle && request.id == id)
        })
    }

    fn free_binding_slot(&self) -> Option<u32> {
        (0..MAX_BINDINGS as u32).find(|slot| {
            self.slot_request(*slot)
                .is_none_or(|request| request.phase == Phase::Idle)
                && !self.binding(*slot).is_some_and(|binding| binding.active)
        })
    }

    /// 门控 `gate` 的活动绑定数（与 `GateRecord::bindings` 对账用）。
    fn bound_count(&self, gate: u32) -> u32 {
        (0..MAX_BINDINGS as u32)
            .filter(|slot| {
                self.binding(*slot)
                    .is_some_and(|binding| binding.active && binding.gate == gate)
            })
            .count() as u32
    }
}

/// attach 成功后交给适配层的信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachOutcome {
    pub gate: u32,
    pub gate_cap: Handle,
    pub client: u32,
    pub client_cookie: u64,
    pub slot: u32,
}

/// 被门控任务的一次 trap 结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapOutcome {
    /// 该任务未绑定门控，适配层照常查原生分派表。
    NotGated,
    /// 请求已入队/进入容量等待，适配层必须阻塞当前任务。
    Queued { request: u32 },
    /// 服务授权已消失：直接以配置值返回，不查原生分派表。
    Orphaned { value: u64 },
}

/// `gate_wait` 的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    /// 已出队并安装请求能力；适配层把 `words()` 写进 96 字节输出。
    Delivered {
        request: u32,
        request_cap: Handle,
        client: u32,
        client_cookie: u64,
        number: u64,
        args: [u64; 6],
        flags: u64,
    },
    /// 队列为空：服务者已登记到私有服务等待对象，适配层必须阻塞并让
    /// 该次控制调用返回「重试」（输出保持不变）。
    Blocked,
}

impl WaitOutcome {
    /// 12 个输出字；`Delivered` 之外没有输出。
    pub fn words(self) -> Option<[u64; OUTPUT_WORDS]> {
        match self {
            WaitOutcome::Delivered {
                request_cap,
                client_cookie,
                number,
                args,
                flags,
                ..
            } => Some([
                VERSION,
                OUTPUT_BYTES,
                request_cap.encode(),
                client_cookie,
                number,
                args[0],
                args[1],
                args[2],
                args[3],
                args[4],
                args[5],
                flags,
            ]),
            WaitOutcome::Blocked => None,
        }
    }
}

/// `gate_reply`/`gate_abort` 的提交结果：`rax` 已在本提交内写入，这里只留证据。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyOutcome {
    pub client: u32,
    pub client_cookie: u64,
    pub value: u64,
}

impl BootstrapState {
    pub(crate) fn gate_audit_read(
        &self,
        service: u32,
        cap: Handle,
        cursor: u64,
    ) -> Result<Option<[u64; 16]>, Error> {
        self.authorize(service, cap, Right::GateServe)
            .map_err(|_| Error::Denied)?;
        let Some(ObjectRef::Gate(id)) = self.target_of(cap) else {
            return Err(Error::Denied);
        };
        let gate = self.gate_tables().find(id).ok_or(Error::Stale)?;
        if gate.service != service || self.task_cookie(service) != Some(gate.service_cookie) {
            return Err(Error::Denied);
        }
        for index in usize::try_from(cursor).unwrap_or(usize::MAX)..self.audit.count {
            let mut words = [0; 16];
            words[0] = 1;
            words[1] = 128;
            words[2] = index as u64 + 1;
            words[4] = u64::from(id);
            match self.audit.entry(index).unwrap() {
                AuditEvent::GateTrapped {
                    gate,
                    request,
                    client_cookie,
                    number,
                    args,
                    flags,
                } if gate == id => {
                    words[3] = 1;
                    words[5] = u64::from(request);
                    words[6] = client_cookie;
                    words[7] = number;
                    words[9] = flags;
                    words[10..].copy_from_slice(&args);
                }
                AuditEvent::GateDelivered { gate, request, .. } if gate == id => {
                    words[3] = 2;
                    words[5] = u64::from(request);
                    words[6] = self.task_cookie(service).unwrap();
                }
                AuditEvent::GateTerminated {
                    gate,
                    request,
                    value,
                    reason,
                } if gate == id => {
                    words[3] = 3;
                    words[5] = u64::from(request);
                    words[8] = value;
                    words[9] = match reason {
                        Reason::Replied => 0,
                        Reason::Aborted => 1,
                        Reason::Orphaned => 2,
                        Reason::Cancelled => 3,
                    };
                }
                AuditEvent::GateCancelled { gate, request } if gate == id => {
                    words[3] = 3;
                    words[5] = u64::from(request);
                    words[9] = 3;
                }
                _ => continue,
            }
            return Ok(Some(words));
        }
        Ok(None)
    }

    /// Every native control needs room for a rejection before validation or
    /// output/COW work. Success paths separately preflight their full cost.
    /// No reservation is retained across a blocked service wait.
    pub(crate) fn preflight_gate_control(&mut self, caller: u32) -> Result<(), Error> {
        self.preflight_gate_audit(
            1,
            self.task_cookie(caller).unwrap_or(0),
            gate_audit::Operation::Control,
        )
        .map_err(|_| Error::AuditFull)
    }

    /// Adapter-only failure evidence; object operations themselves keep their
    /// read-only rejection semantics. Call before returning the native error.
    pub(crate) fn gate_control_rejected(
        &mut self,
        caller: u32,
        number: u64,
        args: [u64; 6],
        result: u64,
    ) -> Result<(), Error> {
        self.preflight_gate_control(caller)?;
        self.audit_append(AuditEvent::GateControlRejected {
            caller,
            caller_cookie: self.task_cookie(caller).unwrap_or(0),
            number,
            args,
            result,
        });
        Ok(())
    }

    // ------------------------------------------------------------------
    // 实例表
    // ------------------------------------------------------------------

    fn table_index(&self) -> usize {
        self.audit.base / MAX_AUDIT_EVENTS
    }

    pub fn gate_tables(&self) -> Tables {
        TABLES
            .with(|cells| cells[self.table_index()])
            .expect("gate tables claimed at boot")
    }

    fn save_gate_tables(&self, tables: Tables) {
        TABLES.with_mut(|cells| cells[self.table_index()] = Some(tables));
    }

    /// 由 `create_state` 在实例建好后调用：领取三段 arena 并登记实例表。
    pub(super) fn claim_gate_tables(&self) {
        let tables = Tables::claim();
        self.save_gate_tables(tables);
    }

    // ------------------------------------------------------------------
    // 查询
    // ------------------------------------------------------------------

    fn gate_binding_slot(&self, tables: &Tables, task: u32) -> Option<u32> {
        (0..MAX_BINDINGS as u32).find(|slot| {
            tables
                .binding(*slot)
                .is_some_and(|binding| binding.active && binding.task == task)
        })
    }

    pub fn task_is_gated(&self, task: u32) -> bool {
        let tables = self.gate_tables();
        tables.binding_count != 0 && self.gate_binding_slot(&tables, task).is_some()
    }

    fn gate_binding_of(&self, tables: &Tables, task: u32) -> Option<BindingRecord> {
        self.gate_binding_slot(tables, task)
            .and_then(|slot| tables.binding(slot))
    }

    /// VM changes and proxy copies are separate, non-scheduling transactions.
    /// Only the fixed service with a Delivered request can edit a bound root.
    pub fn gate_vm_mutation_permitted(&self, caller: u32, task: u32) -> bool {
        if !self.task_is_gated(task) {
            return true;
        }
        if !self.gate_root_access_permitted(task) {
            return false;
        }
        let owner = self.vspace_owner(task);
        let tables = self.gate_tables();
        (0..gate::MAX_BINDINGS as u32).any(|slot| {
            let Some(binding) = tables.binding(slot) else {
                return false;
            };
            if !binding.active
                || self.vspace_owner(binding.task) != owner
                || self.task_cookie(binding.task) != Some(binding.cookie)
                || crate::sched::root_identity(binding.task) != binding.root
            {
                return false;
            }
            let Some(request) = tables.slot_request(slot) else {
                return false;
            };
            let Some(gate) = tables.find(binding.gate) else {
                return false;
            };
            request.phase == gate::Phase::Delivered
                && request.client == binding.task
                && request.client_cookie == binding.cookie
                && gate.live
                && gate.service == caller
                && self.task_cookie(caller) == Some(gate.service_cookie)
        })
    }

    /// 该 Task 作为固定服务者拥有的第一个活动门控。
    fn gate_served_by(&self, tables: &Tables, task: u32) -> Option<GateRecord> {
        (1..=tables.gate_count).find_map(|id| {
            tables
                .find(id)
                .filter(|gate| gate.service == task && gate.live)
        })
    }

    fn gate_completion_quota(&self, need: usize) -> bool {
        let used = self
            .wait_objects
            .iter()
            .filter(|object| object.completion_owner.is_some())
            .count();
        used.checked_add(need)
            .is_some_and(|total| total <= MAX_COMPLETION_WAITS)
    }

    /// 客户端必须独占地址空间：单线程 Process（无 Process 的平台 Task 也视为独占）。
    fn gate_client_root_is_exclusive(&self, client: u32) -> bool {
        self.process_of(client)
            .is_none_or(|process| self.process_threads(process) <= 1)
    }

    /// Shared roots are admitted only by explicit managed spawning. Scan the
    /// entire live hardware root group on each transaction; never cache peers.
    fn gate_root_access_permitted(&self, client: u32) -> bool {
        let tables = self.gate_tables();
        let Some(binding) = self.gate_binding_of(&tables, client) else {
            return false;
        };
        let Some(gate) = tables.find(binding.gate).filter(|g| g.live) else {
            return false;
        };
        let root = crate::sched::root(client);
        if !gate.shared_root && !self.gate_client_root_is_exclusive(client) {
            return false;
        }
        (1..crate::sched::MAX_TASKS as u32).all(|id| {
            if id == client
                || !self.tasks.is_live(id)
                || root.is_none()
                || crate::sched::root(id) != root
            {
                return true;
            }
            gate.shared_root
                && self.process_of(client).is_some()
                && self.process_of(id) == self.process_of(client)
                && self.gate_binding_of(&tables, id).is_some_and(|b| {
                    b.active
                        && b.gate == gate.id
                        && self.task_cookie(id) == Some(b.cookie)
                        && crate::sched::root_identity(id) == b.root
                })
        })
    }

    /// A live Delivered request plus TaskContext authorizes a same-Gate thread.
    /// Source VM/frame validation is the native adapter's responsibility.
    pub(crate) fn gate_spawn_thread(
        &mut self,
        service: u32,
        cap: Handle,
        context: Handle,
        frame: crate::exc::SretFrame,
        fs: u64,
        gate_cap: Handle,
    ) -> Result<Handle, Error> {
        let (request, root) = self.gate_context_preflight(service, cap, context)?;
        if !crate::exc::valid_gate_user_frame(&frame)
            || crate::syscall::validate_fs_base(fs).is_err()
        {
            return Err(Error::Denied);
        }
        let tables = self.gate_tables();
        let gate = tables.find(request.gate).unwrap();
        let binding = tables.binding(request.binding).unwrap();
        self.authorize(service, gate_cap, Right::GateAttach)
            .map_err(|_| Error::Denied)?;
        if self.target_of(gate_cap) != Some(ObjectRef::Gate(gate.id)) {
            return Err(Error::Denied);
        }
        // Enough for mint, attach, source/child membership, success or rollback.
        self.preflight_gate_audit(32, gate.service_cookie, gate_audit::Operation::Control)
            .map_err(|_| Error::AuditFull)?;
        if !self.can_mint_gate_capability(service)
            || tables.free_binding_slot().is_none()
            || !self.gate_completion_quota(1)
        {
            return Err(Error::Capacity);
        }
        let parent_process = self.process_of(request.client);
        let child = match self.thread_create_inner(request.client, frame.rip, frame.rsp, true) {
            Ok(child) => child,
            Err(_) => {
                if parent_process.is_none() {
                    self.detach_thread(request.client);
                }
                return Err(Error::Capacity);
            }
        };
        let made = (|| {
            crate::user::register_clone_task(child, root.0, frame, frame.rsp, fs)
                .map_err(|_| Error::Capacity)?;
            crate::sched::set_frame(child, frame);
            crate::sched::set_saved_fpu(child, crate::sched::saved_fpu(request.client).unwrap());
            let manager = self
                .mint_root_capability(
                    service,
                    MANAGER_TASK_RIGHTS.union(Rights::from_rights(&[Right::TaskContext])),
                    ObjectRef::Task(child),
                )
                .map_err(|_| Error::Capacity)?;
            self.audit_append(AuditEvent::CapabilityMinted {
                cap: manager,
                holder: self.space_of(service),
            });
            if let Err(error) =
                self.gate_attach_inner(service, manager, gate_cap, binding.orphan, true)
            {
                self.drop_capability(service, manager)
                    .expect("spawn rollback budget");
                return Err(error);
            }
            self.audit_append(AuditEvent::GateThreadSpawned {
                gate: gate.id,
                request: request.id,
                service_cookie: gate.service_cookie,
                parent_cookie: request.client_cookie,
                child_cookie: self.task_cookie(child).unwrap(),
            });
            Ok(manager)
        })();
        if made.is_err() {
            self.thread_abort(child);
            crate::sched::clear_task(child);
            if parent_process.is_none() {
                self.detach_thread(request.client);
            }
        }
        made
    }

    pub(crate) fn gate_process_preflight(
        &mut self,
        service: u32,
        cap: Handle,
        context: Handle,
        manager: Handle,
    ) -> Result<(RequestRecord, (u64, u64)), Error> {
        let (request, root) = self.gate_context_preflight(service, cap, context)?;
        if self.managed_task(service, manager)? != request.client {
            return Err(Error::Denied);
        }
        if self
            .process_of(request.client)
            .is_some_and(|p| self.process_threads(p) != 1)
        {
            return Err(Error::Busy);
        }
        Ok((request, root))
    }

    pub(crate) fn gate_fork_preflight(
        &mut self,
        service: u32,
        cap: Handle,
        context: Handle,
        manager: Handle,
        gate_cap: Handle,
    ) -> Result<(RequestRecord, (u64, u64)), Error> {
        let (request, root) = self.gate_process_preflight(service, cap, context, manager)?;
        self.authorize(service, gate_cap, Right::GateAttach)
            .map_err(|_| Error::Denied)?;
        if self.target_of(gate_cap) != Some(ObjectRef::Gate(request.gate)) {
            return Err(Error::Denied);
        }
        let tables = self.gate_tables();
        if !self.can_mint_gate_capability(service)
            || tables.free_binding_slot().is_none()
            || !self.gate_completion_quota(1)
        {
            return Err(Error::Capacity);
        }
        self.check_fork_inner(request.client, true)
            .map_err(|e| match e {
                ThreadError::Busy => Error::Busy,
                ThreadError::AuditFull => Error::AuditFull,
                _ => Error::Capacity,
            })?;
        Ok((request, root))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn gate_fork_commit(
        &mut self,
        service: u32,
        cap: Handle,
        context: Handle,
        manager: Handle,
        gate_cap: Handle,
        root: u64,
    ) -> Result<Handle, Error> {
        let (request, _) = self.gate_fork_preflight(service, cap, context, manager, gate_cap)?;
        let binding = self.gate_tables().binding(request.binding).unwrap();
        let frame = crate::sched::frame(request.client).ok_or(Error::Stale)?;
        let child = self
            .fork_create_inner(request.client, frame.rip, true)
            .map_err(|_| Error::Capacity)?;
        let result = (|| {
            crate::user::register_clone_task(
                child,
                root,
                frame,
                frame.rsp,
                crate::sched::fs_base(request.client).unwrap_or(0),
            )
            .map_err(|_| Error::Capacity)?;
            crate::sched::set_saved_fpu(child, crate::sched::saved_fpu(request.client).unwrap());
            let manager = self
                .mint_root_capability(
                    service,
                    MANAGER_TASK_RIGHTS.union(Rights::from_rights(&[Right::TaskContext])),
                    ObjectRef::Task(child),
                )
                .map_err(|_| Error::Capacity)?;
            self.audit_append(AuditEvent::CapabilityMinted {
                cap: manager,
                holder: self.space_of(service),
            });
            if let Err(error) = self.gate_attach(service, manager, gate_cap, binding.orphan) {
                self.drop_capability(service, manager)
                    .expect("fork rollback budget");
                return Err(error);
            }
            self.audit_append(AuditEvent::GateTaskForked {
                request: request.id,
                service_cookie: self.task_cookie(service).unwrap(),
                parent_cookie: request.client_cookie,
                child_cookie: self.task_cookie(child).unwrap(),
            });
            Ok(manager)
        })();
        if result.is_err() {
            self.fork_abort(child);
            crate::sched::clear_task(child);
        }
        result
    }

    pub(crate) fn gate_exec_preflight(
        &mut self,
        service: u32,
        cap: Handle,
        context: Handle,
        manager: Handle,
        pages: usize,
    ) -> Result<u32, Error> {
        let (request, _) = self.gate_process_preflight(service, cap, context, manager)?;
        self.check_exec_inner(request.client, pages, true)
            .map_err(|_| Error::Capacity)?;
        let (_, aliases) = self.gate_request_caps(request.id);
        self.preflight_gate_audit(
            32 + aliases + 3 * self.private_exec_segments.count_ones() as usize,
            self.task_cookie(service).unwrap(),
            gate_audit::Operation::Control,
        )
        .map_err(|_| Error::AuditFull)?;
        Ok(request.client)
    }

    pub(crate) fn gate_exec_finish(
        &mut self,
        service: u32,
        cap: Handle,
        context: Handle,
        root: u64,
        frame: crate::exc::SretFrame,
    ) -> Result<ReplyOutcome, Error> {
        let (request, old_root) = self.gate_context_preflight(service, cap, context)?;
        crate::sched::set_root(request.client, root);
        crate::sched::set_fs_base(request.client, 0);
        crate::sched::reset_fpu(request.client);
        let tables = self.gate_tables();
        let mut binding = tables.binding(request.binding).unwrap();
        binding.root = crate::sched::root_identity(request.client);
        tables.set_binding(request.binding, Some(binding));
        self.audit_append(AuditEvent::GateImageReplaced {
            request: request.id,
            service_cookie: self.task_cookie(service).unwrap(),
            task_cookie: request.client_cookie,
            old_root,
            new_root: binding.root.unwrap(),
            entry: frame.rip,
        });
        self.gate_finish(service, cap, 0, false, Some((context, frame, None)))
    }

    fn can_mint_gate_capability(&self, service: u32) -> bool {
        self.can_install_gate_capability(service) && self.can_record_capability()
    }

    fn can_install_gate_capability(&self, service: u32) -> bool {
        self.fork_views
            .can_expose(self.space_of(service), |handle| {
                self.slots.check(handle) == SlotState::Live
            })
            && self.slots.normal_free_count() > 0
            && self.positions.count < MAX_CAPABILITY_POSITIONS
    }

    /// Explicitly grant a separate root; ordinary Task management capabilities
    /// retain their frozen rights. The new root has an independent lifetime.
    pub(crate) fn task_context_authority(
        &mut self,
        caller: u32,
        manager: Handle,
    ) -> Result<Handle, Error> {
        let target = self.managed_task(caller, manager)?;
        if !self.can_mint_gate_capability(caller) {
            return Err(Error::Capacity);
        }
        self.preflight_gate_audit(
            2,
            self.task_cookie(caller).ok_or(Error::Stale)?,
            gate_audit::Operation::Control,
        )
        .map_err(|_| Error::AuditFull)?;
        let context = self
            .mint_root_capability(
                caller,
                Rights::from_rights(&[Right::Derive, Right::TaskContext]),
                ObjectRef::Task(target),
            )
            .expect("context authority capacity preflighted");
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: context,
            holder: self.space_of(caller),
        });
        self.audit_append(AuditEvent::TaskContextGranted {
            caller,
            manager,
            context,
            task_cookie: self.task_cookie(target).unwrap(),
        });
        Ok(context)
    }

    // ------------------------------------------------------------------
    // attach
    // ------------------------------------------------------------------

    /// 把一个 `Ready` 客户端绑定到门控（`gate_cap = 0` 时新建门控并返回新根能力）。
    ///
    /// 前置：调用者持有目标 Task 的 `TaskManageVSpace`；调用者自身不是被门控任务；已存在
    /// 门控时调用者必须是同一固定服务者并持有 `GateAttach`。成功即预留一个请求槽和一个
    /// 私有等待对象（供该客户端 trap 阻塞），失败不留下部分状态。
    pub fn gate_attach(
        &mut self,
        caller: u32,
        task_cap: Handle,
        gate_cap: Handle,
        orphan: u64,
    ) -> Result<AttachOutcome, Error> {
        self.gate_attach_inner(caller, task_cap, gate_cap, orphan, false)
    }

    fn gate_attach_inner(
        &mut self,
        caller: u32,
        task_cap: Handle,
        gate_cap: Handle,
        orphan: u64,
        shared: bool,
    ) -> Result<AttachOutcome, Error> {
        let caller_cookie = self.task_cookie(caller).ok_or(Error::Denied)?;
        if self.tasks.status_of(caller) != Some(TaskStatus::Running) {
            return Err(Error::Busy);
        }
        let mut tables = self.gate_tables();
        if self.gate_binding_slot(&tables, caller).is_some() {
            return Err(Error::Busy);
        }
        self.authorize(caller, task_cap, Right::TaskManageVSpace)
            .map_err(|_| Error::Denied)?;
        let Some(ObjectRef::Task(client)) = self.target_of(task_cap) else {
            return Err(Error::Denied);
        };
        let client_cookie = self.task_cookie(client).ok_or(Error::Denied)?;
        let target = self.tasks.find(client).ok_or(Error::Denied)?;
        // Ready can still carry a native return (IPC/wait/exception/upcall).
        // Reject before reserving anything: those continuations may write the
        // saved frame or user memory when the scheduler next resumes the Task.
        if target.status != TaskStatus::Ready
            || target.node != LOCAL_NODE
            || target.pending.is_some()
            || target.wait_request.is_some()
            || target.pending_wait_result.is_some()
            || target.pending_exc.is_some()
            || target.waiting_process.is_some()
            || crate::sched::has_pending_return(client)
            || crate::syscall::has_pending_native_call(client)
            || crate::signal::has_return_context(client)
        {
            return Err(Error::Busy);
        }
        if self.gate_binding_slot(&tables, client).is_some() {
            return Err(Error::Busy);
        }
        if self.gate_served_by(&tables, client).is_some() {
            return Err(Error::Busy);
        }
        if !shared && !self.gate_client_root_is_exclusive(client) {
            return Err(Error::Busy);
        }

        let (gate, existing_cap) = if gate_cap.is_zero() {
            if tables.gate_count as usize >= MAX_GATES
                || tables.binding_count as usize >= MAX_BINDINGS
            {
                return Err(Error::Capacity);
            }
            (tables.next_gate, None)
        } else {
            self.authorize(caller, gate_cap, Right::GateAttach)
                .map_err(|_| Error::Denied)?;
            let Some(ObjectRef::Gate(id)) = self.target_of(gate_cap) else {
                return Err(Error::Denied);
            };
            let Some(gate) = tables.find(id) else {
                return Err(Error::Stale);
            };
            if !gate.live {
                return Err(Error::Stale);
            }
            if gate.service != caller || gate.service_cookie != caller_cookie {
                return Err(Error::Denied);
            }
            if gate.bindings as usize >= MAX_BINDINGS
                || tables.binding_count as usize >= MAX_BINDINGS
            {
                return Err(Error::Capacity);
            }
            (id, Some(gate_cap))
        };

        let slot = tables.free_binding_slot().ok_or(Error::Capacity)?;
        let new_gate = existing_cap.is_none();
        // 新门控：GateCreated + CapabilityMinted + 服务等待 Reserved + GateAttached + 客户端等待 Reserved。
        // 已有门控：GateAttached + 客户端等待 Reserved。
        let events = if new_gate { 5 } else { 2 };
        if new_gate && !self.can_mint_gate_capability(caller) {
            return Err(Error::Capacity);
        }
        if !self.gate_completion_quota(if new_gate { 2 } else { 1 }) {
            return Err(Error::Capacity);
        }
        self.preflight_gate_audit(events, caller_cookie, gate_audit::Operation::Attach)
            .map_err(|_| Error::AuditFull)?;

        // 预检已通过：以下每一步都不会因容量/审计失败。
        let mut root_cap = existing_cap.unwrap_or(Handle::ZERO);
        if new_gate {
            let service_wait = self
                .reserve_completion_wait(caller)
                .expect("attach preflighted the service reservation");
            let cap = self
                .mint_root_capability(caller, GATE_ROOT_RIGHTS, ObjectRef::Gate(gate))
                .expect("attach preflighted capability capacity");
            self.audit_append(AuditEvent::CapabilityMinted {
                cap,
                holder: self.space_of(caller),
            });
            root_cap = cap;
            tables.write(GateRecord {
                id: gate,
                service: caller,
                service_cookie: caller_cookie,
                shared_root: false,
                root_cap: cap,
                live: true,
                bindings: 0,
                service_wait: Some(service_wait),
                service_ticket: None,
                queue: [0; QUEUE_DEPTH],
                queue_head: 0,
                queue_len: 0,
                capacity: [0; MAX_BINDINGS],
                capacity_head: 0,
                capacity_len: 0,
            });
            tables.next_gate += 1;
            tables.gate_count += 1;
            self.audit_append(AuditEvent::GateCreated {
                gate,
                service: caller,
                service_cookie: caller_cookie,
            });
        }
        let wait = self
            .reserve_completion_wait(client)
            .expect("attach preflighted the client reservation");
        tables.set_binding(
            slot,
            Some(BindingRecord {
                task: client,
                cookie: client_cookie,
                root: crate::sched::root_identity(client),
                gate,
                orphan,
                slot,
                wait,
                active: true,
            }),
        );
        tables.clear_request(slot);
        tables.binding_count += 1;
        let mut record = tables.find(gate).expect("gate inserted");
        record.bindings += 1;
        record.shared_root |= shared;
        tables.write(record);
        self.save_gate_tables(tables);
        self.audit_append(AuditEvent::GateAttached {
            gate,
            client,
            client_cookie,
            orphan,
        });
        Ok(AttachOutcome {
            gate,
            gate_cap: root_cap,
            client,
            client_cookie,
            slot,
        })
    }

    // ------------------------------------------------------------------
    // trap / wait
    // ------------------------------------------------------------------

    /// 被门控任务的一次 `syscall`/`int 0x80` trap：入队（或容量等待）并登记客户端的
    /// 私有等待。适配层在 `Queued` 时必须阻塞当前任务；调用方已保存返回帧。
    pub fn gate_trap(
        &mut self,
        task: u32,
        number: u64,
        args: [u64; 6],
        flags: u64,
    ) -> Result<TrapOutcome, Error> {
        let mut tables = self.gate_tables();
        let Some(slot) = self.gate_binding_slot(&tables, task) else {
            return Ok(TrapOutcome::NotGated);
        };
        let binding = tables.binding(slot).expect("binding slot");
        if self.task_cookie(task) != Some(binding.cookie) {
            return Err(Error::Stale);
        }
        let Some(gate) = tables.find(binding.gate) else {
            return Err(Error::Stale);
        };
        if !gate.live {
            // Request zero denotes a fail-closed trap without an allocated
            // request. Preserve its caller and raw arguments before the result.
            self.preflight_gate_audit(2, binding.cookie, gate_audit::Operation::Trap)
                .map_err(|_| Error::AuditFull)?;
            self.audit_append(AuditEvent::GateTrapped {
                gate: gate.id,
                request: 0,
                client_cookie: binding.cookie,
                number,
                args,
                flags,
            });
            self.audit_append(AuditEvent::GateTerminated {
                gate: gate.id,
                request: 0,
                value: binding.orphan,
                reason: Reason::Orphaned,
            });
            return Ok(TrapOutcome::Orphaned {
                value: binding.orphan,
            });
        }
        let Some(client) = self.tasks.find(task) else {
            return Err(Error::Stale);
        };
        if client.status != TaskStatus::Running
            || client.wait_request.is_some()
            || client.pending_wait_result.is_some()
            || client.pending_exc.is_some()
        {
            return Err(Error::Busy);
        }
        let Some(request) = tables.slot_request(slot) else {
            return Err(Error::Stale);
        };
        if request.phase != Phase::Idle {
            return Err(Error::Busy);
        }
        let wake_service = gate.service_ticket.is_some();
        // GateTrapped + 客户端 Blocked(+迁移) + 唤醒服务者时 Completed(+迁移)。
        let events = 3 + if wake_service { 2 } else { 0 };
        self.preflight_gate_audit(events, binding.cookie, gate_audit::Operation::Trap)
            .map_err(|_| Error::AuditFull)?;

        let id = tables.next_request;
        let next = id.checked_add(1).ok_or(Error::Capacity)?;
        tables.next_request = next;
        let mut record = request;
        record.id = id;
        record.gate = gate.id;
        record.binding = slot;
        record.client = task;
        record.client_cookie = binding.cookie;
        record.number = number;
        record.args = args;
        record.flags = flags;
        record.terminal = 0;
        record.root_cap = None;
        let mut gate = gate;
        if gate.queue_len as usize >= QUEUE_DEPTH {
            record.phase = Phase::WaitingCapacity;
            gate.capacity[(gate.capacity_head + gate.capacity_len) as usize % MAX_BINDINGS] = id;
            gate.capacity_len += 1;
        } else {
            record.phase = Phase::Queued;
            gate.queue[(gate.queue_head + gate.queue_len) as usize % QUEUE_DEPTH] = id;
            gate.queue_len += 1;
        }
        tables.write(gate);
        tables.set_request(slot, record);
        self.save_gate_tables(tables);
        self.audit_append(AuditEvent::GateTrapped {
            gate: gate.id,
            request: id,
            client_cookie: binding.cookie,
            number,
            args,
            flags,
        });
        let ticket = self
            .block_completion_wait(binding.wait)
            .expect("attach reserved the client wait");
        let tables = self.gate_tables();
        if let Some(mut record) = tables.slot_request(slot) {
            record.ticket = Some(ticket);
            tables.set_request(slot, record);
        }
        if let Some(service_ticket) = gate.service_ticket {
            self.complete_completion_wait(service_ticket)
                .expect("preflighted the service wake");
            gate.service_ticket = None;
            tables.write(gate);
        }
        self.save_gate_tables(tables);
        Ok(TrapOutcome::Queued { request: id })
    }

    /// Read-only validation and audit budget, before any output/COW preparation.
    /// A caller must consume it without scheduling or table/audit mutation.
    fn gate_wait_plan(&mut self, service: u32, gate_cap: Handle) -> Result<GateRecord, Error> {
        if self.slots.check(gate_cap) != SlotState::Live || !self.cap_target_live(gate_cap) {
            return Err(Error::Stale);
        }
        let service_cookie = self.task_cookie(service).ok_or(Error::Denied)?;
        self.authorize(service, gate_cap, Right::GateServe)
            .map_err(|_| Error::Denied)?;
        let Some(ObjectRef::Gate(gate_id)) = self.target_of(gate_cap) else {
            return Err(Error::Denied);
        };
        let tables = self.gate_tables();
        let Some(gate) = tables.find(gate_id) else {
            return Err(Error::Stale);
        };
        if gate.service != service || gate.service_cookie != service_cookie {
            return Err(Error::Denied);
        }
        if !gate.live {
            return Err(Error::Stale);
        }
        let events = if gate.queue_len == 0 {
            if gate.service_wait.is_none() {
                return Err(Error::Stale);
            }
            2
        } else {
            let request = tables
                .request(gate.queue[gate.queue_head as usize])
                .ok_or(Error::Stale)?;
            if request.phase != Phase::Queued {
                return Err(Error::Stale);
            }
            if !self.can_install_gate_capability(service) {
                return Err(Error::Capacity);
            }
            2 + usize::from(gate.capacity_len > 0)
        };
        self.preflight_gate_audit(
            events,
            service_cookie,
            if gate.queue_len == 0 {
                gate_audit::Operation::Block
            } else {
                gate_audit::Operation::Deliver
            },
        )
        .map_err(|_| Error::AuditFull)?;
        Ok(gate)
    }

    pub fn gate_wait_preflight(&mut self, service: u32, gate_cap: Handle) -> Result<(), Error> {
        self.gate_wait_plan(service, gate_cap).map(|_| ())
    }

    /// Dequeue and install a request token, or block on the reserved service
    /// wait. The adapter preflights the whole 96-byte output first, writes it
    /// immediately on Delivered, and discards its physical plan on Blocked.
    pub fn gate_wait(&mut self, service: u32, gate_cap: Handle) -> Result<WaitOutcome, Error> {
        let gate = self.gate_wait_plan(service, gate_cap)?;
        let tables = self.gate_tables();
        if gate.queue_len == 0 {
            let ticket = self
                .block_completion_wait(gate.service_wait.unwrap())
                .expect("gate reserved its service wait");
            let mut gate = gate;
            gate.service_ticket = Some(ticket);
            tables.write(gate);
            self.save_gate_tables(tables);
            return Ok(WaitOutcome::Blocked);
        }
        let id = gate.queue[gate.queue_head as usize];
        let slot = tables
            .request_slot_of(id)
            .expect("preflighted queued request");
        let request = tables.slot_request(slot).unwrap();
        let promote = gate.capacity_len > 0;

        let root = self
            .install_root_capability(
                self.space_of(service),
                REQUEST_ROOT_RIGHTS,
                ObjectRef::GateRequest(id),
            )
            .expect("wait preflighted capability capacity");
        let request_cap = root.handle;
        self.audit_append(AuditEvent::CapabilityMinted {
            cap: request_cap,
            holder: self.space_of(service),
        });
        let mut gate = gate;
        gate.queue_head = (gate.queue_head + 1) % QUEUE_DEPTH as u32;
        gate.queue_len -= 1;
        gate.service_ticket = None;
        if promote {
            let promoted = gate.capacity[gate.capacity_head as usize];
            gate.capacity_head = (gate.capacity_head + 1) % MAX_BINDINGS as u32;
            gate.capacity_len -= 1;
            gate.queue[(gate.queue_head + gate.queue_len) as usize % QUEUE_DEPTH] = promoted;
            gate.queue_len += 1;
            if let Some(promoted_slot) = tables.request_slot_of(promoted)
                && let Some(mut promoted_request) = tables.slot_request(promoted_slot)
            {
                promoted_request.phase = Phase::Queued;
                tables.set_request(promoted_slot, promoted_request);
            }
            self.audit_append(AuditEvent::GatePromoted {
                gate: gate.id,
                request: promoted,
            });
        }
        let mut delivered = request;
        delivered.phase = Phase::Delivered;
        delivered.root_cap = Some(request_cap);
        tables.set_request(slot, delivered);
        tables.write(gate);
        self.save_gate_tables(tables);
        self.audit_append(AuditEvent::GateDelivered {
            gate: gate.id,
            request: id,
            service,
            root: root.into(),
        });
        Ok(WaitOutcome::Delivered {
            request: id,
            request_cap,
            client: request.client,
            client_cookie: request.client_cookie,
            number: request.number,
            args: request.args,
            flags: request.flags,
        })
    }

    // ------------------------------------------------------------------
    // reply / abort
    // ------------------------------------------------------------------

    /// Shared authorization for reply and both copy directions. Alias location,
    /// fixed service identity and Delivered state are checked on every use.
    fn gate_delivered(
        &self,
        service: u32,
        request_cap: Handle,
    ) -> Result<(RequestRecord, GateRecord), Error> {
        if self.slots.check(request_cap) != SlotState::Live {
            return Err(Error::Stale);
        }
        let service_cookie = self.task_cookie(service).ok_or(Error::Denied)?;
        self.authorize(service, request_cap, Right::GateServe)
            .map_err(|_| Error::Denied)?;
        let Some(ObjectRef::GateRequest(id)) = self.target_of(request_cap) else {
            return Err(Error::Denied);
        };
        let tables = self.gate_tables();
        let Some(slot) = tables.request_slot_of(id) else {
            return Err(Error::Stale);
        };
        let Some(request) = tables.slot_request(slot) else {
            return Err(Error::Stale);
        };
        if request.phase != Phase::Delivered {
            return Err(Error::Stale);
        }
        if self.task_cookie(request.client) != Some(request.client_cookie) {
            return Err(Error::Stale);
        }
        let Some(gate) = tables.find(request.gate).filter(|gate| gate.live) else {
            return Err(Error::Stale);
        };
        if gate.service != service || gate.service_cookie != service_cookie {
            return Err(Error::Denied);
        }
        Ok((request, gate))
    }

    pub(crate) fn gate_copy_preflight(
        &mut self,
        service: u32,
        cap: Handle,
    ) -> Result<(RequestRecord, (u64, u64)), Error> {
        let (request, gate) = self.gate_delivered(service, cap)?;
        let binding = self
            .gate_tables()
            .binding(request.binding)
            .ok_or(Error::Stale)?;
        let root = binding.root.ok_or(Error::Stale)?;
        if crate::sched::root_identity(request.client) != Some(root) {
            return Err(Error::Stale);
        }
        if !self.gate_root_access_permitted(request.client) {
            return Err(Error::Busy);
        }
        self.preflight_gate_audit(1, gate.service_cookie, gate_audit::Operation::Copy)
            .map_err(|_| Error::AuditFull)?;
        Ok((request, root))
    }

    /// No scheduling/VM mutation is permitted between preflight and this commit.
    pub(crate) fn gate_copy_committed(
        &mut self,
        service: u32,
        request: RequestRecord,
        client_va: u64,
        service_va: u64,
        len: u64,
        out: bool,
    ) {
        self.audit_append(AuditEvent::GateCopied {
            gate: request.gate,
            request: request.id,
            client_cookie: request.client_cookie,
            service_cookie: self.task_cookie(service).expect("copy service"),
            client_va,
            service_va,
            len,
            out,
        });
    }

    pub(crate) fn gate_context_preflight(
        &mut self,
        service: u32,
        request_cap: Handle,
        context: Handle,
    ) -> Result<(RequestRecord, (u64, u64)), Error> {
        let (request, _) = self.gate_delivered(service, request_cap)?;
        self.authorize(service, context, Right::TaskContext)
            .map_err(|_| Error::Denied)?;
        if self.target_of(context) != Some(ObjectRef::Task(request.client)) {
            return Err(Error::Denied);
        }
        self.gate_copy_preflight(service, request_cap)
    }

    pub(crate) fn gate_context_accessed(
        &mut self,
        service: u32,
        request: RequestRecord,
        context: Handle,
        frame: &crate::exc::SretFrame,
        fpu: bool,
        write: bool,
    ) {
        self.audit_append(AuditEvent::GateContextAccessed {
            gate: request.gate,
            request: request.id,
            client_cookie: request.client_cookie,
            service_cookie: self.task_cookie(service).unwrap(),
            context,
            rip: frame.rip,
            rsp: frame.rsp,
            rflags: frame.rflags,
            fpu,
            write,
        });
    }

    /// Adapter must validate the live executable/writable PTEs before entering
    /// this transaction. Recheck identity and the ring3 frame before commit.
    pub(crate) fn gate_reply_frame(
        &mut self,
        service: u32,
        request_cap: Handle,
        context: Handle,
        frame: crate::exc::SretFrame,
        fpu: Option<crate::sched::FpuArea>,
    ) -> Result<ReplyOutcome, Error> {
        self.gate_context_preflight(service, request_cap, context)?;
        if !crate::exc::valid_gate_user_frame(&frame) {
            return Err(Error::Denied);
        }
        self.gate_finish(
            service,
            request_cap,
            frame.rax,
            false,
            Some((context, frame, fpu)),
        )
    }

    /// 答复一次已交付请求：完成客户端私有等待、只写客户端保存帧的 `rax`、撤销全部请求
    /// 能力别名并记录终结。`abort` 与 `reply` 搬运同一个不透明 `u64`，只有审计原因不同。
    ///
    /// 整个提交在同一个不可调度区间内完成；重复答复/迟到答复得到 [`Error::Stale`]。
    pub fn gate_reply(
        &mut self,
        service: u32,
        request_cap: Handle,
        value: u64,
        abort: bool,
    ) -> Result<ReplyOutcome, Error> {
        self.gate_finish(service, request_cap, value, abort, None)
    }

    fn gate_finish(
        &mut self,
        service: u32,
        request_cap: Handle,
        value: u64,
        abort: bool,
        frame: Option<(Handle, crate::exc::SretFrame, Option<crate::sched::FpuArea>)>,
    ) -> Result<ReplyOutcome, Error> {
        let (request, gate) = self.gate_delivered(service, request_cap)?;
        let service_cookie = gate.service_cookie;
        let id = request.id;
        let slot = request.binding;
        let tables = self.gate_tables();
        let ticket = request.ticket.ok_or(Error::Stale)?;
        request.root_cap.ok_or(Error::Stale)?;
        let (revoked, revoked_count) = self.gate_request_caps(request.id);
        // Completed + Ready 迁移 + GateTerminated + 每个请求能力别名的撤销事件。
        let events = 3 + revoked_count + usize::from(frame.is_some());
        self.preflight_gate_audit(events, service_cookie, gate_audit::Operation::Terminate)
            .map_err(|_| Error::AuditFull)?;

        self.complete_completion_wait(ticket)
            .expect("delivered client holds the reserved wait");
        if let Some((context, frame, fpu)) = frame {
            crate::sched::set_frame(request.client, frame);
            if let Some(area) = fpu {
                crate::sched::set_saved_fpu(request.client, area);
            }
            self.gate_context_accessed(service, request, context, &frame, fpu.is_some(), true);
        } else {
            // v1 still changes only rax.
            crate::sched::set_frame_rax(request.client, value);
        }
        self.audit_append(AuditEvent::GateTerminated {
            gate: gate.id,
            request: id,
            value,
            reason: if abort {
                Reason::Aborted
            } else {
                Reason::Replied
            },
        });
        for cap in revoked[..revoked_count].iter().copied() {
            self.retire_capability(cap);
            self.audit_append(AuditEvent::CapabilityRevoked { cap });
        }
        let mut request = request;
        request.phase = Phase::Idle;
        request.id = 0;
        request.ticket = None;
        request.root_cap = None;
        request.terminal = value;
        tables.set_request(slot, request);
        self.save_gate_tables(tables);
        Ok(ReplyOutcome {
            client: request.client,
            client_cookie: request.client_cookie,
            value,
        })
    }

    /// `gate_abort`：与 [`Self::gate_reply`] 同一提交路径，审计原因不同。
    pub fn gate_abort(
        &mut self,
        service: u32,
        request_cap: Handle,
        value: u64,
    ) -> Result<ReplyOutcome, Error> {
        self.gate_reply(service, request_cap, value, true)
    }

    // ------------------------------------------------------------------
    // 清理
    // ------------------------------------------------------------------

    fn remove_from_pending(gate: &mut GateRecord, id: u32) {
        let mut queue = [0u32; QUEUE_DEPTH];
        let mut len = 0usize;
        for index in 0..gate.queue_len as usize {
            let value = gate.queue[(gate.queue_head as usize + index) % QUEUE_DEPTH];
            if value != id {
                queue[len] = value;
                len += 1;
            }
        }
        gate.queue = queue;
        gate.queue_head = 0;
        gate.queue_len = len as u32;
        let mut capacity = [0u32; MAX_BINDINGS];
        let mut len = 0usize;
        for index in 0..gate.capacity_len as usize {
            let value = gate.capacity[(gate.capacity_head as usize + index) % MAX_BINDINGS];
            if value != id {
                capacity[len] = value;
                len += 1;
            }
        }
        gate.capacity = capacity;
        gate.capacity_head = 0;
        gate.capacity_len = len as u32;
    }

    /// 任务销毁时门控清理的审计条数（在 `destroy_audit_events` 中一次性预检）。
    pub(super) fn gate_cleanup_audit_events(&self, task: u32) -> usize {
        let tables = self.gate_tables();
        let mut events = 0usize;
        if let Some(binding) = self.gate_binding_of(&tables, task) {
            events += 1; // GateDetached
            if let Some(request) = tables.slot_request(binding.slot)
                && request.phase != Phase::Idle
            {
                events += 1; // GateCancelled
                if request.root_cap.is_some() {
                    events += self.gate_request_caps(request.id).1;
                }
            }
            if let Some(gate) = tables.find(binding.gate)
                && gate.live
                && gate.capacity_len > 0
                && (gate.queue_len < QUEUE_DEPTH as u32
                    || tables
                        .slot_request(binding.slot)
                        .is_some_and(|r| r.phase == Phase::Queued))
            {
                events += 1; // GatePromoted
            }
        }
        for id in 1..=tables.gate_count {
            let Some(gate) = tables.find(id) else {
                continue;
            };
            if gate.service != task || !gate.live {
                continue;
            }
            events += 1; // GateOrphaned
            for slot in 0..MAX_BINDINGS as u32 {
                let Some(request) = tables.slot_request(slot) else {
                    continue;
                };
                if request.gate != gate.id || request.phase == Phase::Idle {
                    continue;
                }
                // Completed + Ready 迁移 + GateTerminated，以及可能存在的请求能力别名。
                events += 3;
                if request.root_cap.is_some() {
                    events += self.gate_request_caps(request.id).1;
                }
            }
        }
        events
    }

    /// 任务销毁前的门控清理：客户端销毁取消请求且**不恢复帧**；服务者销毁把门控孤儿化，
    /// 所有未决请求以 `attach` 配置值终结。调用方必须已把
    /// [`Self::gate_cleanup_audit_events`] 计入审计预检。
    pub(super) fn gate_on_task_destroy(&mut self, task: u32) {
        let mut tables = self.gate_tables();

        // 1) 作为客户端：解绑、取消请求（不恢复帧）、FIFO 晋级。
        if let Some(binding) = self.gate_binding_of(&tables, task) {
            let mut cancelled = 0u32;
            if let Some(request) = tables.slot_request(binding.slot) {
                if request.phase != Phase::Idle {
                    cancelled = request.id;
                    if request.root_cap.is_some() {
                        let (revoked, count) = self.gate_request_caps(request.id);
                        for cap in revoked[..count].iter().copied() {
                            self.retire_capability(cap);
                            self.audit_append_kernel(AuditEvent::CapabilityRevoked { cap });
                        }
                    }
                    self.audit_append_kernel(AuditEvent::GateCancelled {
                        gate: binding.gate,
                        request: request.id,
                    });
                    // 客户端拥有的等待对象由 destroy_completion_waits 统一回收。
                } else {
                    let _ = self.release_completion_wait(binding.wait);
                }
                tables.clear_request(binding.slot);
            }
            tables.set_binding(binding.slot, None);
            tables.binding_count = tables.binding_count.saturating_sub(1);
            if let Some(mut gate) = tables.find(binding.gate) {
                gate.bindings = gate.bindings.saturating_sub(1);
                if cancelled != 0 {
                    Self::remove_from_pending(&mut gate, cancelled);
                }
                if gate.live && gate.capacity_len > 0 && gate.queue_len < QUEUE_DEPTH as u32 {
                    let promoted = gate.capacity[gate.capacity_head as usize];
                    gate.capacity_head = (gate.capacity_head + 1) % MAX_BINDINGS as u32;
                    gate.capacity_len -= 1;
                    gate.queue[(gate.queue_head + gate.queue_len) as usize % QUEUE_DEPTH] =
                        promoted;
                    gate.queue_len += 1;
                    if let Some(slot) = tables.request_slot_of(promoted)
                        && let Some(mut request) = tables.slot_request(slot)
                    {
                        request.phase = Phase::Queued;
                        tables.set_request(slot, request);
                    }
                    self.audit_append_kernel(AuditEvent::GatePromoted {
                        gate: gate.id,
                        request: promoted,
                    });
                }
                tables.write(gate);
            }
            self.audit_append_kernel(AuditEvent::GateDetached {
                gate: binding.gate,
                client: task,
            });
        }

        // 2) 固定服务者销毁；等待对象由 destroy_completion_waits 回收。
        for id in 1..=tables.gate_count {
            if let Some(gate) = tables
                .find(id)
                .filter(|gate| gate.live && gate.service == task)
            {
                self.orphan_gate(&mut tables, gate, true);
            }
        }
        self.save_gate_tables(tables);
    }

    /// 请求根可以先被 drop；按对象身份回收所有活动别名，不依赖仍存在的父链。
    fn gate_request_caps(&self, request: u32) -> ([Handle; MAX_CAPABILITY_SLOTS], usize) {
        let mut caps = [Handle::ZERO; MAX_CAPABILITY_SLOTS];
        let mut count = 0;
        for index in 1..MAX_CAPABILITY_SLOTS {
            if let Some(record) = self.records.get_index(index)
                && record.target == ObjectRef::GateRequest(request)
            {
                caps[count] = record.handle;
                count += 1;
            }
        }
        (caps, count)
    }

    fn gate_authority_survives(&self, target: ObjectRef, service: u32, lost: &[Handle]) -> bool {
        (1..MAX_CAPABILITY_SLOTS).any(|index| {
            self.records.get_index(index).is_some_and(|record| {
                record.target == target
                    && record.rights.contains(Right::GateServe)
                    && self.holder_of(record.handle) == Some(self.space_of(service))
                    && !lost.contains(&record.handle)
            })
        })
    }

    /// 只读投影：批量失去 token 后哪些门控将无服务授权。相同能力空间内移动不构成丢失。
    pub(super) fn gate_cap_loss_plan(&self, lost: &[Handle], destination: Option<u32>) -> u32 {
        if !lost.iter().any(|cap| {
            matches!(
                self.target_of(*cap),
                Some(ObjectRef::Gate(_) | ObjectRef::GateRequest(_))
            )
        }) {
            return 0;
        }
        let tables = self.gate_tables();
        let mut mask = 0;
        for id in 1..=tables.gate_count {
            let Some(gate) = tables.find(id).filter(|gate| gate.live) else {
                continue;
            };
            if destination == Some(self.space_of(gate.service)) {
                continue;
            }
            let gate_lost =
                !self.gate_authority_survives(ObjectRef::Gate(gate.id), gate.service, lost);
            let request_lost = (0..MAX_BINDINGS as u32).any(|slot| {
                tables.slot_request(slot).is_some_and(|request| {
                    request.gate == gate.id
                        && request.phase == Phase::Delivered
                        && !self.gate_authority_survives(
                            ObjectRef::GateRequest(request.id),
                            gate.service,
                            lost,
                        )
                })
            });
            if gate_lost || request_lost {
                mask |= 1 << (id - 1);
            }
        }
        mask
    }

    /// 包含原操作和孤儿化的总预算，在任何 token/位置/队列变更之前检查。
    ///
    /// `kernel=true` 用于销毁/取消事务：只受全局上限，不受用户域预算/保留限制。
    pub(super) fn preflight_gate_cap_loss(
        &mut self,
        mask: u32,
        base: usize,
        owner: u32,
        kernel: bool,
    ) -> bool {
        let domain_ok = if kernel {
            self.audit_can_append_kernel(base)
        } else {
            self.audit_can_append(base)
        };
        if !domain_ok {
            return false;
        }
        if mask == 0 {
            return true;
        }
        let tables = self.gate_tables();
        let mut events = base;
        for id in 1..=tables.gate_count {
            if mask & (1 << (id - 1)) == 0 {
                continue;
            }
            let gate = tables.find(id).expect("planned gate");
            events += 1; // GateOrphaned
            events += usize::from(gate.service_wait.is_some()); // Released
            events += if gate.service_ticket.is_some() { 2 } else { 0 }; // Completed + Ready
            for slot in 0..MAX_BINDINGS as u32 {
                if let Some(request) = tables.slot_request(slot)
                    && request.gate == id
                    && request.phase != Phase::Idle
                {
                    events += 3 + self.gate_request_caps(request.id).1;
                }
            }
        }
        self.preflight_gate_audit(
            events,
            self.task_cookie(owner).unwrap_or(0),
            gate_audit::Operation::Terminate,
        )
        .is_ok()
    }

    pub(super) fn commit_gate_cap_loss(&mut self, mask: u32) {
        if mask == 0 {
            return;
        }
        let mut tables = self.gate_tables();
        for id in 1..=tables.gate_count {
            if mask & (1 << (id - 1)) != 0 {
                let gate = tables.find(id).expect("planned gate");
                self.orphan_gate(&mut tables, gate, false);
            }
        }
        self.save_gate_tables(tables);
    }

    fn orphan_gate(&mut self, tables: &mut Tables, gate: GateRecord, destroying: bool) {
        if !destroying {
            if let Some(ticket) = gate.service_ticket {
                self.complete_completion_wait(ticket)
                    .expect("preflighted service wake");
            }
            if let Some(wait) = gate.service_wait {
                self.release_completion_wait(wait)
                    .expect("preflighted service release");
            }
        }
        let mut terminated = 0u32;
        for slot in 0..MAX_BINDINGS as u32 {
            let Some(request) = tables.slot_request(slot) else {
                continue;
            };
            if request.gate != gate.id || request.phase == Phase::Idle {
                continue;
            }
            let orphan = tables.binding(slot).map_or(0, |binding| binding.orphan);
            if let Some(ticket) = request.ticket {
                // 请求者恢复时从保存帧返回配置值（只改 rax）。
                crate::sched::set_frame_rax(request.client, orphan);
                self.complete_completion_wait(ticket)
                    .expect("cleanup preflighted the client wake");
            }
            if request.root_cap.is_some() {
                let (revoked, count) = self.gate_request_caps(request.id);
                for cap in revoked[..count].iter().copied() {
                    self.retire_capability(cap);
                    self.audit_append(AuditEvent::CapabilityRevoked { cap });
                }
            }
            self.audit_append(AuditEvent::GateTerminated {
                gate: gate.id,
                request: request.id,
                value: orphan,
                reason: Reason::Orphaned,
            });
            tables.set_request(
                slot,
                RequestRecord {
                    id: 0,
                    phase: Phase::Idle,
                    ticket: None,
                    root_cap: None,
                    terminal: orphan,
                    ..request
                },
            );
            terminated += 1;
        }
        let mut gate = gate;
        gate.live = false;
        gate.service_ticket = None;
        gate.service_wait = None;
        gate.queue = [0; QUEUE_DEPTH];
        gate.queue_head = 0;
        gate.queue_len = 0;
        gate.capacity = [0; MAX_BINDINGS];
        gate.capacity_head = 0;
        gate.capacity_len = 0;
        tables.write(gate);
        self.audit_append(AuditEvent::GateOrphaned {
            gate: gate.id,
            requests: terminated,
        });
    }

    /// W17 风格投影：绑定/请求/队列/等待登记的双向一致性（host 单测使用）。
    pub fn gate_well_formed(&self) -> bool {
        let tables = self.gate_tables();
        let mut binding_count = 0u32;
        for slot in 0..MAX_BINDINGS as u32 {
            let binding = tables.binding(slot);
            let request = tables.slot_request(slot);
            match (binding, request) {
                (Some(binding), Some(request)) => {
                    if !binding.active || binding.slot != slot {
                        return false;
                    }
                    if self.task_cookie(binding.task) != Some(binding.cookie) {
                        return false;
                    }
                    if request.binding != slot {
                        return false;
                    }
                    if request.phase == Phase::Idle {
                        if request.ticket.is_some() || request.root_cap.is_some() {
                            return false;
                        }
                    } else {
                        if request.gate != binding.gate
                            || request.client != binding.task
                            || request.client_cookie != binding.cookie
                        {
                            return false;
                        }
                        if request.ticket.is_none() {
                            return false;
                        }
                        if request.phase == Phase::Delivered && request.root_cap.is_none() {
                            return false;
                        }
                        if matches!(request.phase, Phase::Queued | Phase::WaitingCapacity) {
                            let Some(gate) = tables.find(request.gate) else {
                                return false;
                            };
                            let queued = (0..gate.queue_len as usize).any(|index| {
                                gate.queue[(gate.queue_head as usize + index) % QUEUE_DEPTH]
                                    == request.id
                            });
                            let waiting = (0..gate.capacity_len as usize).any(|index| {
                                gate.capacity[(gate.capacity_head as usize + index) % MAX_BINDINGS]
                                    == request.id
                            });
                            if queued == waiting {
                                return false;
                            }
                        }
                    }
                    binding_count += 1;
                }
                (None, Some(request)) if request.phase == Phase::Idle => {}
                (None, None) => {}
                _ => return false,
            }
        }
        if binding_count != tables.binding_count {
            return false;
        }
        for id in 1..=tables.gate_count {
            let Some(gate) = tables.find(id) else {
                return false;
            };
            if gate.bindings != tables.bound_count(id) {
                return false;
            }
            if gate.live {
                if self.task_cookie(gate.service) != Some(gate.service_cookie) {
                    return false;
                }
                if !self.gate_authority_survives(ObjectRef::Gate(id), gate.service, &[]) {
                    return false;
                }
                if gate.queue_len as usize > QUEUE_DEPTH
                    || gate.queue_head as usize >= QUEUE_DEPTH
                    || gate.capacity_len as usize > MAX_BINDINGS
                {
                    return false;
                }
            } else if gate.queue_len != 0 || gate.capacity_len != 0 {
                return false;
            }
        }
        self.completion_waits_well_formed()
    }
}

/// Single-CPU adapter access. Callers must not schedule between preflight,
/// output preparation and commit; no user-controlled callback runs here.
pub(crate) fn with_state<R>(
    call: impl FnOnce(&mut BootstrapState) -> Result<R, Error>,
) -> Result<R, Error> {
    BOOTSTRAP_STATE.with_mut(|slot| call(slot.as_mut().ok_or(Error::Stale)?))
}

pub fn task_is_gated(task: u32) -> bool {
    BOOTSTRAP_STATE.with(|slot| slot.as_ref().is_some_and(|state| state.task_is_gated(task)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 门控测试写入调度器的保存帧（reply 只改 `rax`），故串行化，避免并行用例互相覆盖。
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    fn state() -> BootstrapState {
        super::completion::tests::state()
    }

    /// 服务者 2（Running）对客户端 3（Ready）持有 `TaskManageVSpace`。
    fn pair() -> BootstrapState {
        let mut state = state();
        state.create_task(3).unwrap();
        state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::Derive, Right::TaskManageVSpace]),
                ObjectRef::Task(3),
            )
            .unwrap();
        state
    }

    fn task_cap(state: &BootstrapState, client: u32) -> Handle {
        for index in 1..MAX_CAPABILITY_SLOTS as u32 {
            let handle = Handle::new(index, 1).unwrap();
            if state.target_of(handle) == Some(ObjectRef::Task(client))
                && state.holder_of(handle) == Some(2)
            {
                return handle;
            }
        }
        panic!("client task cap minted");
    }

    fn attach(state: &mut BootstrapState, client: u32, orphan: u64) -> AttachOutcome {
        state
            .gate_attach(2, task_cap(state, client), Handle::ZERO, orphan)
            .unwrap()
    }

    fn hold(state: &mut BootstrapState, task: u32) {
        let t = state.tasks.find_mut(task).unwrap();
        t.status = TaskStatus::Prepared;
        t.launch_held = true;
    }

    #[test]
    fn managed_process_controls_require_both_authorities_single_thread_and_live_root() {
        let _serial = serial();
        let mut state = state();
        let client = 16;
        state.create_task(client).unwrap();
        let process = state.create_process(client).unwrap();
        assert!(state.attach_thread(process, client));
        crate::sched::set_root(client, 0x9940_0000);
        let manager = state
            .mint_root_capability(2, MANAGER_TASK_RIGHTS, ObjectRef::Task(client))
            .unwrap();
        let context = state.task_context_authority(2, manager).unwrap();
        let gate = state.gate_attach(2, manager, Handle::ZERO, 99).unwrap();
        state.yield_task(2).unwrap();
        state.schedule_task(client).unwrap();
        state.gate_trap(client, 123, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, gate.gate_cap).unwrap()
        else {
            panic!()
        };
        assert_eq!(state.check_fork(client), Err(ThreadError::Busy));
        assert_eq!(state.check_exec(client, 1), Err(TaskError::HasLiveThreads));
        assert_eq!(
            state.gate_exec_preflight(2, request_cap, manager, manager, 1),
            Err(Error::Denied)
        );
        assert_eq!(
            state.gate_exec_preflight(2, request_cap, context, context, 1),
            Err(Error::Denied)
        );
        assert_eq!(
            state.gate_fork_preflight(2, request_cap, context, manager, manager),
            Err(Error::Denied)
        );
        assert_eq!(
            state.gate_exec_preflight(2, request_cap, context, manager, 1),
            Ok(client)
        );
        assert!(
            state
                .gate_fork_preflight(2, request_cap, context, manager, gate.gate_cap)
                .is_ok()
        );
        let sibling = state
            .thread_create_inner(client, 0x400000, 0x70000000, true)
            .unwrap();
        assert_eq!(
            state.gate_exec_preflight(2, request_cap, context, manager, 1),
            Err(Error::Busy)
        );
        state.thread_abort(sibling);
        crate::sched::set_root(client, 0x9940_0000); // same physical root, new incarnation
        assert_eq!(
            state.gate_exec_preflight(2, request_cap, context, manager, 1),
            Err(Error::Stale)
        );
        crate::sched::set_root(client, 0);
    }

    #[test]
    fn shared_root_requires_explicit_spawn_mode_and_every_peer_in_the_same_gate() {
        let _serial = serial();
        let mut state = state();
        let client = 16;
        state.create_task(client).unwrap();
        crate::sched::set_root(client, 0x9930_0000);
        let rights = MANAGER_TASK_RIGHTS.union(Rights::from_rights(&[Right::TaskContext]));
        let manager = state
            .mint_root_capability(2, rights, ObjectRef::Task(client))
            .unwrap();
        let gate = state.gate_attach(2, manager, Handle::ZERO, 99).unwrap();
        let child = state
            .thread_create_inner(client, 0x400000, 0x70000000, true)
            .unwrap();
        crate::sched::set_root(child, 0x9930_0000);
        let child_manager = state
            .mint_root_capability(2, rights, ObjectRef::Task(child))
            .unwrap();
        assert!(!state.gate_root_access_permitted(client));
        assert_eq!(
            state.gate_attach(2, child_manager, gate.gate_cap, 99),
            Err(Error::Busy)
        );
        state
            .gate_attach_inner(2, child_manager, gate.gate_cap, 99, true)
            .unwrap();
        assert!(state.gate_root_access_permitted(client));
        assert!(state.gate_root_access_permitted(child));
        state.yield_task(2).unwrap();
        state.schedule_task(child).unwrap();
        state.gate_trap(child, 123, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, gate.gate_cap).unwrap()
        else {
            panic!()
        };
        assert!(state.gate_copy_preflight(2, request_cap).is_ok());
        assert!(state.gate_vm_mutation_permitted(2, client));
        assert!(!state.gate_vm_mutation_permitted(1, client));
        // Scheduler slots are indexed below MAX_TASKS (18 is out of range).
        state.create_task(17).unwrap();
        crate::sched::set_root(17, 0x9930_0000);
        assert_eq!(state.gate_copy_preflight(2, request_cap), Err(Error::Busy));
        assert!(!state.gate_vm_mutation_permitted(2, client));
        crate::sched::set_root(17, 0);
        assert!(state.gate_copy_preflight(2, request_cap).is_ok());
        state.gate_reply(2, request_cap, 0, false).unwrap();
        assert!(!state.gate_vm_mutation_permitted(2, client));
        for task in [client, child] {
            crate::sched::set_root(task, 0);
        }
        assert!(state.gate_well_formed());
    }

    #[test]
    fn full_context_requires_independent_live_authority_and_commits_exactly_once() {
        let _serial = serial();
        let mut state = state();
        let client = 16;
        state.create_task(client).unwrap();
        crate::sched::set_root(client, 0x9910_0000);
        let manager = state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::Derive, Right::TaskManageVSpace]),
                ObjectRef::Task(client),
            )
            .unwrap();
        assert_eq!(state.task_context_authority(1, manager), Err(Error::Denied));
        assert!(
            !state
                .rights_of(manager)
                .unwrap()
                .contains(Right::TaskContext)
        );
        let context = state.task_context_authority(2, manager).unwrap();
        assert_eq!(
            state.rights_of(context),
            Some(Rights::from_rights(&[Right::Derive, Right::TaskContext]))
        );
        let alias = state
            .derive_capability(2, context, Rights::from_rights(&[Right::TaskContext]))
            .unwrap();
        let out = state.gate_attach(2, manager, Handle::ZERO, 99).unwrap();
        state.yield_task(2).unwrap();
        state.schedule_task(client).unwrap();
        state.gate_trap(client, 123, [4; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, out.gate_cap).unwrap()
        else {
            panic!()
        };
        let original = crate::exc::SretFrame::ZERO;
        crate::sched::set_frame(client, original);
        let frame = crate::exc::SretFrame {
            rax: 77,
            rbx: 88,
            rip: 0x400080,
            rsp: 0x70000007,
            cs: u64::from(crate::gdt::USER_CS),
            ss: u64::from(crate::gdt::USER_DS),
            rflags: 0x602,
            ..original
        };
        assert_eq!(
            state.gate_reply_frame(2, request_cap, manager, frame, None),
            Err(Error::Denied)
        );
        assert_eq!(
            state.gate_reply_frame(1, request_cap, context, frame, None),
            Err(Error::Denied)
        );
        let wrong = state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::TaskContext]),
                ObjectRef::Task(2),
            )
            .unwrap();
        assert_eq!(
            state.gate_reply_frame(2, request_cap, wrong, frame, None),
            Err(Error::Denied)
        );
        assert_eq!(
            state.gate_reply_frame(
                2,
                request_cap,
                context,
                crate::exc::SretFrame { cs: 8, ..frame },
                None
            ),
            Err(Error::Denied)
        );
        assert_eq!(crate::sched::frame(client), Some(original));
        assert_eq!(state.tasks.status_of(client), Some(TaskStatus::BlockedWait));
        state.drop_capability(2, context).unwrap();
        assert_eq!(
            state.gate_reply_frame(2, request_cap, context, frame, None),
            Err(Error::Denied)
        );
        assert!(state.gate_tables().find(out.gate).unwrap().live);
        let count = state.audit.count;
        assert_eq!(
            state
                .gate_reply_frame(2, request_cap, alias, frame, None)
                .unwrap()
                .value,
            77
        );
        assert_eq!(crate::sched::frame(client), Some(frame));
        assert_eq!(state.tasks.status_of(client), Some(TaskStatus::Ready));
        assert_eq!(state.audit.count - count, 5);
        assert!(matches!(
            state.audit.entry(count + 2),
            Some(AuditEvent::GateContextAccessed {
                write: true,
                rip: 0x400080,
                ..
            })
        ));
        assert_eq!(
            state.gate_reply_frame(2, request_cap, alias, frame, None),
            Err(Error::Stale)
        );
        assert_eq!(
            state.gate_reply(2, request_cap, 9, false),
            Err(Error::Stale)
        );
        assert!(state.gate_well_formed());
        crate::sched::set_root(client, 0);
    }

    #[test]
    fn full_context_audit_exhaustion_keeps_frame_request_and_wait_unchanged() {
        let _serial = serial();
        let mut state = state();
        let client = 16;
        state.create_task(client).unwrap();
        crate::sched::set_root(client, 0x9920_0000);
        let manager = state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::TaskManageVSpace]),
                ObjectRef::Task(client),
            )
            .unwrap();
        let context = state.task_context_authority(2, manager).unwrap();
        let gate = state.gate_attach(2, manager, Handle::ZERO, 99).unwrap();
        state.yield_task(2).unwrap();
        state.schedule_task(client).unwrap();
        state.gate_trap(client, 123, [4; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, gate.gate_cap).unwrap()
        else {
            panic!()
        };
        let original = crate::exc::SretFrame::ZERO;
        crate::sched::set_frame(client, original);
        let frame = crate::exc::SretFrame {
            rip: 0x400000,
            rsp: 0x70000000,
            cs: u64::from(crate::gdt::USER_CS),
            ss: u64::from(crate::gdt::USER_DS),
            rflags: 0x202,
            ..original
        };
        assert!(
            state
                .audit
                .reserve(MAX_AUDIT_EVENTS - state.audit.count - 4)
        );
        let count = state.audit.count;
        let tables = state.gate_tables();
        assert_eq!(
            state.gate_reply_frame(2, request_cap, context, frame, None),
            Err(Error::AuditFull)
        );
        assert_eq!(state.audit.count, count);
        assert_eq!(state.gate_tables(), tables);
        assert_eq!(crate::sched::frame(client), Some(original));
        assert_eq!(state.tasks.status_of(client), Some(TaskStatus::BlockedWait));
        assert!(state.gate_audit_diagnostic().is_some());
        crate::sched::set_root(client, 0);
    }

    #[test]
    fn held_launch_is_not_schedulable_and_failed_attach_never_publishes_it() {
        let _serial = serial();
        let mut state = pair();
        let cap = task_cap(&state, 3);
        hold(&mut state, 3);
        state.yield_task(2).unwrap();
        assert_eq!(state.schedule_task(3), Err(TaskError::NotReady));
        state.schedule_task(2).unwrap();
        let count = state.audit.count;
        assert_eq!(
            state.start_held_task(1, cap, Handle::ZERO, 9, true),
            Err(Error::Denied)
        );
        assert_eq!(
            state.start_held_task(2, cap, cap, 9, true),
            Err(Error::Denied)
        );
        assert!(state.task_launch_held(3));
        assert_eq!(state.audit.count, count);
        assert_eq!(state.gate_tables().binding_count, 0);
        assert_eq!(state.wait_objects.count, 0);
        state.tasks.find_mut(3).unwrap().launch_held = false;
        assert_eq!(
            state.start_held_task(2, cap, Handle::ZERO, 9, true),
            Err(Error::Busy)
        );
        hold(&mut state, 3);
        let gate = state
            .start_held_task(2, cap, Handle::ZERO, 9, true)
            .unwrap();
        assert!(!gate.is_zero());
        assert_eq!(state.tasks.status_of(3), Some(TaskStatus::Ready));
        assert!(!state.tasks.find(3).unwrap().launch_held);
        assert!(state.task_is_gated(3));
        assert_eq!(
            state.start_held_task(2, cap, gate, 9, true),
            Err(Error::Busy)
        );
        assert!(state.gate_well_formed());
        assert!(state.completion_waits_well_formed());
    }

    #[test]
    fn managed_vm_requires_live_delivered_request_and_its_fixed_service() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 99);
        assert!(!state.gate_vm_mutation_permitted(2, 3));
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        state.gate_trap(3, 777, [0; 6], 0).unwrap();
        assert!(!state.gate_vm_mutation_permitted(2, 3));
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, out.gate_cap).unwrap()
        else {
            panic!("request must be Delivered");
        };
        assert!(state.gate_vm_mutation_permitted(2, 3));
        assert!(!state.gate_vm_mutation_permitted(1, 3));
        state.gate_reply(2, request_cap, 0, false).unwrap();
        assert!(!state.gate_vm_mutation_permitted(2, 3));
        state.drop_capability(2, out.gate_cap).unwrap();
        assert!(!state.gate_vm_mutation_permitted(2, 3));
    }

    #[test]
    fn held_tls_requires_manager_canonical_base_and_initial_launch_kind() {
        let _serial = serial();
        let mut state = state();
        state.create_task(16).unwrap();
        let cap = state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::TaskManageVSpace]),
                ObjectRef::Task(16),
            )
            .unwrap();
        hold(&mut state, 16);
        assert_eq!(state.set_managed_tls(1, cap, 0x6000), Err(Error::Denied));
        assert_eq!(state.set_managed_tls(2, cap, 1 << 47), Err(Error::Busy));
        let count = state.audit.count;
        state.set_managed_tls(2, cap, 0x6000).unwrap();
        assert_eq!(crate::sched::fs_base(16), Some(0x6000));
        assert_eq!(
            state.audit.entry(count),
            Some(AuditEvent::TaskTlsSet {
                caller: 2,
                task_cookie: state.task_cookie(16).unwrap(),
                base: 0x6000,
            })
        );
        state.tasks.find_mut(16).unwrap().launch_held = false;
        assert_eq!(state.set_managed_tls(2, cap, 0), Err(Error::Busy));
        assert_eq!(crate::sched::fs_base(16), Some(0x6000));
        crate::sched::set_fs_base(16, 0);
    }

    #[test]
    fn held_start_reserves_attach_and_publication_audit_before_changing_status() {
        let _serial = serial();
        let mut state = pair();
        let cap = task_cap(&state, 3);
        hold(&mut state, 3);
        state.audit.count = MAX_AUDIT_EVENTS - 5;
        let tasks = state.tasks;
        assert_eq!(
            state.start_held_task(2, cap, Handle::ZERO, 99, true),
            Err(Error::AuditFull)
        );
        assert_eq!(state.tasks, tasks);
        assert_eq!(state.gate_tables().binding_count, 0);
        assert_eq!(state.wait_objects.count, 0);
        let diagnostic = state.gate_audit_diagnostic().unwrap();
        assert_eq!(diagnostic.operation, gate_audit::Operation::Attach);
        assert_eq!(diagnostic.required, 6);
    }

    #[test]
    fn orphan_traps_audit_raw_identity_and_require_both_records_before_returning() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 0xdead);
        state.drop_capability(2, out.gate_cap).unwrap();
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        let args = [u64::MAX, 2, 3, 4, 5, 6];
        let number = 0xfedc_ba98_7654_3210;
        let count = state.audit.count;
        assert_eq!(
            state.gate_trap(3, number, args, 1),
            Ok(TrapOutcome::Orphaned { value: 0xdead })
        );
        assert_eq!(
            state.audit.entry(count),
            Some(AuditEvent::GateTrapped {
                gate: out.gate,
                request: 0,
                client_cookie: state.task_cookie(3).unwrap(),
                number,
                args,
                flags: 1,
            })
        );
        assert_eq!(
            state.audit.entry(count + 1),
            Some(AuditEvent::GateTerminated {
                gate: out.gate,
                request: 0,
                value: 0xdead,
                reason: Reason::Orphaned,
            })
        );
        assert_eq!(state.audit.count, count + 2);
        assert_eq!(state.gate_tables().next_request, 1);
        let tables = state.gate_tables();
        let tasks = state.tasks;
        let count = state.audit.count;
        assert!(state.audit.reserve(MAX_AUDIT_EVENTS - count - 1));
        assert_eq!(state.gate_trap(3, number, args, 1), Err(Error::AuditFull));
        assert_eq!(state.audit.count, count);
        assert_eq!(state.gate_tables(), tables);
        assert_eq!(state.tasks, tasks);
        let d = state.gate_audit_diagnostic().unwrap();
        assert_eq!(d.operation, gate_audit::Operation::Trap);
        assert_eq!(d.required, 2);
        assert_eq!(d.owner, state.task_cookie(3).unwrap());
        assert!(state.gate_well_formed());
    }

    #[test]
    fn copy_checks_holder_delivered_root_incarnation_and_audit_before_mutation() {
        let _serial = serial();
        let mut state = state();
        let client = 16;
        state.create_task(client).unwrap();
        state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::TaskManageVSpace]),
                ObjectRef::Task(client),
            )
            .unwrap();
        crate::sched::set_root(client, 0x9876_5400_0000);
        let out = attach(&mut state, client, 0xdead);
        // Outside a Delivered request, even the bound Task's manager is denied.
        let access = Rights::from_rights(&[Right::SegMapR, Right::SegMapW]);
        assert_eq!(
            state.memseg_unmap(2, task_cap(&state, client), 0x4000, 1, 0, 0),
            Err(MemsegError::StillMapped)
        );
        assert_eq!(
            state.memseg_protect(2, task_cap(&state, client), 0x4000, 1, access, 0, 0),
            Err(MemsegError::StillMapped)
        );
        assert_eq!(
            state.vspace_access_enable(2, task_cap(&state, client), 0x4000, 1, false, 0, 0),
            Err(MemsegError::StillMapped)
        );
        assert_eq!(
            state.thread_create(client, 0x4000, 0x8000),
            Err(ThreadError::Busy)
        );
        assert_eq!(state.check_fork(client), Err(ThreadError::Busy));
        assert_eq!(state.check_exec(client, 1), Err(TaskError::HasLiveThreads));
        state.yield_task(2).unwrap();
        state.schedule_task(client).unwrap();
        state.gate_trap(client, 0xfeed, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, out.gate_cap).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            state.gate_copy_preflight(1, request_cap),
            Err(Error::Denied)
        );
        let before = (
            state.audit.count,
            state.gate_tables().request(1),
            state.slots,
            state.tasks,
        );
        let (request, root) = state.gate_copy_preflight(2, request_cap).unwrap();
        assert_eq!(root, crate::sched::root_identity(client).unwrap());
        assert_eq!(
            before,
            (
                state.audit.count,
                state.gate_tables().request(1),
                state.slots,
                state.tasks
            )
        );
        // Reuse the same root physical address: incarnation still rejects it.
        crate::sched::set_root(client, root.0);
        assert_eq!(state.gate_copy_preflight(2, request_cap), Err(Error::Stale));
        let tables = state.gate_tables();
        let mut binding = tables.binding(out.slot).unwrap();
        binding.root = crate::sched::root_identity(client);
        tables.set_binding(out.slot, Some(binding));
        state.save_gate_tables(tables);
        let count = state.audit.count;
        let reserved = MAX_AUDIT_EVENTS - count;
        assert!(state.audit.reserve(reserved));
        assert_eq!(
            state.gate_copy_preflight(2, request_cap),
            Err(Error::AuditFull)
        );
        assert_eq!(
            state.gate_audit_diagnostic().unwrap().operation,
            gate_audit::Operation::Copy
        );
        assert_eq!(state.audit.count, count);
        assert_eq!(state.gate_tables().request(1), Some(request));
        assert!(state.gate_well_formed());
        crate::sched::set_root(client, 0);
    }

    #[test]
    fn cancelling_capacity_or_delivered_requests_never_overfills_the_queue() {
        let _serial = serial();
        let mut state = pair();
        let first = attach(&mut state, 3, 0);
        for client in 4..=13 {
            state.create_task_record(client, 0).unwrap();
            state
                .mint_root_capability(
                    2,
                    Rights::from_rights(&[Right::TaskManageVSpace]),
                    ObjectRef::Task(client),
                )
                .unwrap();
            state
                .gate_attach(2, task_cap(&state, client), first.gate_cap, 0)
                .unwrap();
        }
        state.yield_task(2).unwrap();
        for client in 3..=13 {
            state.schedule_task(client).unwrap();
            state.gate_trap(client, 1, [0; 6], 0).unwrap();
        }
        state.schedule_task(2).unwrap();
        // Cancelling a capacity waiter leaves the full queue and next waiter intact.
        state.destroy_task(11).unwrap();
        let g = state.gate_tables().find(first.gate).unwrap();
        assert_eq!((g.queue_len, g.capacity_len), (8, 2));
        assert!(state.gate_well_formed());
        let WaitOutcome::Delivered { request_cap, .. } =
            state.gate_wait(2, first.gate_cap).unwrap()
        else {
            panic!()
        };
        state.destroy_task(3).unwrap();
        let g = state.gate_tables().find(first.gate).unwrap();
        assert_eq!((g.queue_len, g.capacity_len), (8, 1));
        assert!(state.gate_well_formed());
        assert_eq!(
            state.gate_reply(2, request_cap, 7, false),
            Err(Error::Stale)
        );
        // Cancelling a queued request does create room, so exactly one advances.
        state.destroy_task(4).unwrap();
        let g = state.gate_tables().find(first.gate).unwrap();
        assert_eq!((g.queue_len, g.capacity_len), (8, 0));
        assert_eq!(
            state.gate_tables().request(11).unwrap().phase,
            Phase::Queued
        );
        assert!(state.gate_well_formed());
    }

    #[test]
    fn rejected_controls_record_last_available_event_then_fail_stop_without_mutation() {
        let _serial = serial();
        let mut state = state();
        // Avoid the scheduler's separate host tests, which write Task 3.
        let client = 16;
        state.create_task(client).unwrap();
        state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::TaskManageVSpace]),
                ObjectRef::Task(client),
            )
            .unwrap();
        let out = attach(&mut state, client, 0xdead);
        state.yield_task(2).unwrap();
        state.schedule_task(client).unwrap();
        let mut frozen = crate::exc::SretFrame::ZERO;
        frozen.rax = 0xfeed;
        frozen.rip = 0x4002;
        crate::sched::set_frame(client, frozen);
        state
            .gate_trap(client, 0xfeed, [1, 2, 3, 4, 5, 6], 1)
            .unwrap();
        state.schedule_task(2).unwrap();
        let tasks = state.tasks;
        let slots = state.slots;
        let positions = state.positions;
        let tables = (
            state.gate_tables(),
            state.gate_tables().find(out.gate),
            state.gate_tables().slot_request(out.slot),
        );
        let waits = state.wait_objects.iter().collect::<Vec<_>>();
        let count = state.audit.count;
        let reserved = MAX_AUDIT_EVENTS - count - 1;
        assert!(state.audit.reserve(reserved));
        state.preflight_gate_control(2).unwrap();
        assert_eq!(state.audit.count, count);
        assert_eq!(state.audit.reserved, reserved);
        // Malformed local handle and reserved arguments are evidence as given,
        // not resolved to a token or interpreted as client syscall semantics.
        let args = [0, u64::MAX, 96, 1, 2, 3];
        let result = crate::syscall::encode_errno(crate::syscall::Errno::Invalid);
        state
            .gate_control_rejected(2, prima_abi::syscall::SYS_GATE_WAIT, args, result)
            .unwrap();
        assert_eq!(state.audit.count, count + 1);
        assert_eq!(
            state.audit.entry(count),
            Some(AuditEvent::GateControlRejected {
                caller: 2,
                caller_cookie: state.task_cookie(2).unwrap(),
                number: prima_abi::syscall::SYS_GATE_WAIT,
                args,
                result,
            })
        );
        assert_eq!(state.preflight_gate_control(2), Err(Error::AuditFull));
        let diagnostic = state.gate_audit_diagnostic().unwrap();
        assert_eq!(diagnostic.operation, gate_audit::Operation::Control);
        assert_eq!(diagnostic.owner, state.task_cookie(2).unwrap());
        assert_eq!(diagnostic.required, 1);
        assert_eq!(diagnostic.used, count + 1);
        assert_eq!(diagnostic.reserved, reserved);
        state.audit.release_reservation(reserved);
        assert_eq!(
            state.gate_control_rejected(2, prima_abi::syscall::SYS_GATE_ABORT, args, result),
            Err(Error::AuditFull)
        );
        assert_eq!(state.gate_audit_diagnostic(), Some(diagnostic));
        assert_eq!(state.audit.count, count + 1);
        assert_eq!(state.tasks, tasks);
        assert_eq!(state.slots, slots);
        assert_eq!(state.positions, positions);
        assert_eq!(
            (
                state.gate_tables(),
                state.gate_tables().find(out.gate),
                state.gate_tables().slot_request(out.slot),
            ),
            tables
        );
        assert_eq!(state.wait_objects.iter().collect::<Vec<_>>(), waits);
        assert_eq!(crate::sched::frame(client), Some(frozen));
        assert!(state.gate_well_formed());
    }

    #[test]
    fn wait_preflight_preserves_queue_token_and_wait_until_output_is_prepared() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 0xdead);
        for queued in [false, true] {
            if queued {
                state.yield_task(2).unwrap();
                state.schedule_task(3).unwrap();
                state.gate_trap(3, 7, [9; 6], 1).unwrap();
                state.schedule_task(2).unwrap();
            }
            let before = (
                state.audit.count,
                state.slots.live_count(),
                state.tasks,
                state.gate_tables().find(out.gate),
                state.gate_tables().slot_request(out.slot),
            );
            state.gate_wait_preflight(2, out.gate_cap).unwrap();
            assert_eq!(
                before,
                (
                    state.audit.count,
                    state.slots.live_count(),
                    state.tasks,
                    state.gate_tables().find(out.gate),
                    state.gate_tables().slot_request(out.slot)
                )
            );
        }
        let reserve = MAX_AUDIT_EVENTS - state.audit.count - 1;
        assert!(state.audit.reserve(reserve));
        let before = (
            state.audit.count,
            state.slots.live_count(),
            state.tasks,
            state.gate_tables().find(out.gate),
            state.gate_tables().slot_request(out.slot),
        );
        assert_eq!(
            state.gate_wait_preflight(2, out.gate_cap),
            Err(Error::AuditFull)
        );
        assert_eq!(
            before,
            (
                state.audit.count,
                state.slots.live_count(),
                state.tasks,
                state.gate_tables().find(out.gate),
                state.gate_tables().slot_request(out.slot)
            )
        );
        assert!(state.gate_audit_diagnostic().is_some());
    }

    #[test]
    fn attach_reserves_waits_and_a_request_slot_atomically() {
        let _serial = serial();
        let mut state = pair();
        let audit = state.audit.count;
        let live = state.slots.live_count();
        assert!(!state.task_is_gated(3));
        let out = attach(&mut state, 3, 0xdead);
        assert_eq!(
            state.audit.count,
            audit + 5,
            "GateCreated/Cap/2 reservations/Attached"
        );
        assert_eq!(state.slots.live_count(), live + 1);
        assert!(state.task_is_gated(3));
        assert_eq!(state.gate_tables().binding_count, 1);
        assert_eq!(state.completion_wait_count(2), 1, "service wait");
        assert_eq!(state.completion_wait_count(3), 1, "client wait");
        assert!(state.gate_well_formed());
        let gate = state.gate_tables().find(out.gate).unwrap();
        assert!(gate.live);
        assert_eq!(gate.service, 2);
        assert_eq!(gate.bindings, 1);
        let rights = state.rights_of(out.gate_cap).unwrap();
        assert!(rights.contains(Right::GateAttach));
        assert!(rights.contains(Right::GateServe));
        assert_eq!(state.tasks.status_of(3), Some(TaskStatus::Ready));
        let request = state.gate_tables().slot_request(out.slot).unwrap();
        assert_eq!(request.phase, Phase::Idle);
        assert!(request.ticket.is_none());
    }

    #[test]
    fn attach_rejects_a_non_ready_target_without_partial_state() {
        let _serial = serial();
        let mut state = pair();
        state.tasks.find_mut(3).unwrap().status = TaskStatus::BlockedWait;
        let before = (
            state.audit.count,
            state.slots.live_count(),
            state.gate_tables(),
            state.wait_objects.count,
        );
        assert_eq!(
            state.gate_attach(2, task_cap(&state, 3), Handle::ZERO, 0),
            Err(Error::Busy)
        );
        assert_eq!(
            before,
            (
                state.audit.count,
                state.slots.live_count(),
                state.gate_tables(),
                state.wait_objects.count,
            )
        );
        assert_eq!(state.gate_tables().binding_count, 0);
        assert_eq!(state.gate_tables().gate_count, 0);
    }

    #[test]
    fn attach_rejects_ready_native_returns_before_new_or_existing_gate_reservations() {
        let _serial = serial();
        // Keep refinement-layer state separate from the platform Task ids used
        // by the exception/scheduler storage tests.
        let client = 16;
        for existing in [false, true] {
            let mut state = pair();
            state.create_task(client).unwrap();
            let cap = state
                .mint_root_capability(
                    2,
                    Rights::from_rights(&[Right::TaskManageVSpace]),
                    ObjectRef::Task(client),
                )
                .unwrap();
            let gate_cap = if existing {
                attach(&mut state, 3, 0).gate_cap
            } else {
                Handle::ZERO
            };
            let clean = *state.tasks.find(client).unwrap();
            for case in 0..12 {
                let target = state.tasks.find_mut(client).unwrap();
                match case {
                    0 => {
                        target.pending = Some(IpcMessage {
                            id: 1,
                            sender: 2,
                            sender_generation: 1,
                            receiver: client,
                            payload: 0x1234,
                            capabilities: [Handle::ZERO; MAX_MESSAGE_CAPABILITIES],
                            capability_count: 0,
                            sender_space: 2,
                        });
                    }
                    1 => {
                        target.wait_request = Some(WaitRequest {
                            entries: [WaitEntry {
                                object: 1,
                                observed: 0,
                            }; 2],
                            count: 1,
                            mode: 0,
                            deadline: None,
                            physical: false,
                            alertable: true,
                        });
                    }
                    2..=4 => {
                        target.pending_wait_result = Some(
                            [
                                WaitResultCode::Satisfied,
                                WaitResultCode::TimedOut,
                                WaitResultCode::TargetDead,
                            ][case - 2],
                        );
                    }
                    5 => {
                        target.pending_exc = Some(PendingExc {
                            source_id: 1,
                            kind: ExcKind::PageFault,
                        });
                    }
                    6 => target.waiting_process = Some(1),
                    7 => target.node = LOCAL_NODE + 1,
                    8 => crate::sched::set_kernel_resume_frame(client, crate::exc::SretFrame::ZERO),
                    9 => crate::sched::set_recv_out(client, 0x4000),
                    // A null output pointer still has a pending wait4 return.
                    10 => crate::sched::set_pending_status(client, 0, ProcessExit::Exited(7)),
                    11 => crate::signal::suspend_mask(client, 0),
                    _ => unreachable!(),
                }
                let before = (
                    state.tasks,
                    state.slots,
                    state.positions,
                    state.audit.count,
                    state.wait_objects.iter().collect::<Vec<_>>(),
                    state.gate_tables(),
                    state.gate_tables().find(1),
                );
                assert_eq!(
                    state.gate_attach(2, cap, gate_cap, 0),
                    Err(Error::Busy),
                    "existing={existing} case={case}"
                );
                assert_eq!(
                    before,
                    (
                        state.tasks,
                        state.slots,
                        state.positions,
                        state.audit.count,
                        state.wait_objects.iter().collect::<Vec<_>>(),
                        state.gate_tables(),
                        state.gate_tables().find(1),
                    )
                );
                assert!(!state.task_is_gated(client));
                *state.tasks.find_mut(client).unwrap() = clean;
                crate::sched::clear_kernel_resume_frame(client);
                crate::sched::clear_recv_out(client);
                crate::sched::clear_task(client);
            }
            // Historical wait4 pointers and queued signals are not continuations.
            state.tasks.find_mut(client).unwrap().wait_status_ptr = 0x4000;
            crate::signal::set_pending(client, 10);
            state.gate_attach(2, cap, gate_cap, 0).unwrap();
            assert_eq!(crate::signal::all_pending(client), 1 << 9);
            assert!(state.gate_well_formed());
            crate::sched::clear_task(client);
        }
    }

    #[test]
    fn trap_delivers_the_opaque_words_and_reply_writes_only_rax() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 0xdead);
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        let args = [11, 22, 33, 44, 55, 66];
        assert_eq!(
            state.gate_trap(3, 0x1234, args, 0).unwrap(),
            TrapOutcome::Queued { request: 1 }
        );
        assert_eq!(state.tasks.status_of(3), Some(TaskStatus::BlockedWait));
        assert!(state.gate_well_formed());
        state.schedule_task(2).unwrap();
        let delivered = state.gate_wait(2, out.gate_cap).unwrap();
        let WaitOutcome::Delivered {
            request_cap,
            number,
            args: seen,
            flags,
            ..
        } = delivered
        else {
            panic!("queue was non-empty");
        };
        assert_eq!(number, 0x1234);
        assert_eq!(seen, args);
        assert_eq!(flags, 0);
        let words = delivered.words().unwrap();
        assert_eq!(words[0], VERSION);
        assert_eq!(words[1], OUTPUT_BYTES);
        assert_eq!(words[2], request_cap.encode());
        assert_eq!(&words[4..11], &[0x1234, 11, 22, 33, 44, 55, 66][..]);
        crate::sched::set_frame(3, crate::exc::SretFrame::ZERO);
        let reply = state.gate_reply(2, request_cap, 0xfeed, false).unwrap();
        assert_eq!(reply.client, 3);
        assert_eq!(reply.value, 0xfeed);
        assert_eq!(state.tasks.status_of(3), Some(TaskStatus::Ready));
        assert_eq!(crate::sched::frame(3).unwrap().rax, 0xfeed);
        assert_eq!(
            state.gate_reply(2, request_cap, 0xfeed, false),
            Err(Error::Stale),
            "答复至多一次"
        );
        assert!(state.gate_well_formed());
        // 同一绑定下一次 trap 使用新的请求 id，不复用旧 id。
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        let next = state.gate_trap(3, 7, [0; 6], 0).unwrap();
        assert_eq!(next, TrapOutcome::Queued { request: 2 });
    }

    #[test]
    fn empty_queue_blocks_the_service_and_an_enqueue_wakes_it_once() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 0xdead);
        assert_eq!(
            state.gate_wait(2, out.gate_cap).unwrap(),
            WaitOutcome::Blocked
        );
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::BlockedWait));
        state.schedule_task(3).unwrap();
        assert_eq!(
            state.gate_trap(3, 5, [0; 6], 0).unwrap(),
            TrapOutcome::Queued { request: 1 }
        );
        assert_eq!(
            state.tasks.status_of(2),
            Some(TaskStatus::Ready),
            "入队只唤醒服务等待"
        );
        state.schedule_task(2).unwrap();
        assert!(matches!(
            state.gate_wait(2, out.gate_cap).unwrap(),
            WaitOutcome::Delivered { request: 1, .. }
        ));
        assert!(state.gate_well_formed());
    }

    #[test]
    fn service_death_orphans_requests_with_the_configured_value() {
        let _serial = serial();
        let mut state = pair();
        state.create_task(4).unwrap();
        state
            .mint_root_capability(
                2,
                Rights::from_rights(&[Right::Derive, Right::TaskManageVSpace]),
                ObjectRef::Task(4),
            )
            .unwrap();
        let out = attach(&mut state, 3, 0x111);
        state
            .gate_attach(2, task_cap(&state, 4), out.gate_cap, 0x222)
            .unwrap();
        // 3 入队；2 取走并交付；4 入队（等待服务）。
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        state.gate_trap(3, 1, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let delivered = state.gate_wait(2, out.gate_cap).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = delivered else {
            panic!()
        };
        state.yield_task(2).unwrap();
        state.schedule_task(4).unwrap();
        state.gate_trap(4, 2, [0; 6], 0).unwrap();
        // 服务者当前 Ready：销毁即孤儿化。
        state.destroy_task(2).unwrap();
        assert!(!state.gate_tables().find(out.gate).unwrap().live);
        assert_eq!(state.tasks.status_of(3), Some(TaskStatus::Ready));
        assert_eq!(state.tasks.status_of(4), Some(TaskStatus::Ready));
        assert_eq!(crate::sched::frame(3).unwrap().rax, 0x111);
        assert_eq!(crate::sched::frame(4).unwrap().rax, 0x222);
        assert_eq!(
            state.gate_reply(2, request_cap, 0, false),
            Err(Error::Stale),
            "孤儿化后迟到答复确定性失败"
        );
        // 绑定保留为 fail-closed：再次 trap 得到配置值且不查原生分派。
        state.schedule_task(3).unwrap();
        assert!(state.task_is_gated(3), "orphan bindings stay fail-closed");
        assert_eq!(
            state.gate_trap(3, 9, [0; 6], 0).unwrap(),
            TrapOutcome::Orphaned { value: 0x111 }
        );
        assert!(state.gate_well_formed());
    }

    #[test]
    fn client_destruction_cancels_without_restoring_the_frame() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 0xdead);
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        state.gate_trap(3, 1, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let delivered = state.gate_wait(2, out.gate_cap).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = delivered else {
            panic!()
        };
        crate::sched::set_frame(3, crate::exc::SretFrame::ZERO);
        crate::sched::set_frame_rax(3, 0xaaaa);
        state.destroy_task(3).unwrap();
        assert_eq!(
            crate::sched::frame(3).unwrap().rax,
            0xaaaa,
            "请求者销毁不恢复帧、不写答复值"
        );
        assert_eq!(
            state.gate_reply(2, request_cap, 7, false),
            Err(Error::Stale),
            "请求能力随请求者销毁失效"
        );
        assert_eq!(state.gate_tables().binding_count, 0);
        assert!(!state.task_is_gated(3));
        assert_eq!(state.gate_tables().find(out.gate).unwrap().bindings, 0);
        assert!(state.gate_well_formed());
    }

    #[test]
    fn full_queue_blocks_capacity_then_promotes_in_fifo_order() {
        let _serial = serial();
        let mut state = pair();
        let first = attach(&mut state, 3, 0);
        for client in 4..=11 {
            state.create_task_record(client, 0).unwrap();
            state
                .mint_root_capability(
                    2,
                    Rights::from_rights(&[Right::Derive, Right::TaskManageVSpace]),
                    ObjectRef::Task(client),
                )
                .unwrap();
            state
                .gate_attach(2, task_cap(&state, client), first.gate_cap, 0)
                .unwrap();
        }
        state.yield_task(2).unwrap();
        for client in 3..=11 {
            state.schedule_task(client).unwrap();
            state
                .gate_trap(client, 0x100 + client as u64, [0; 6], 0)
                .unwrap();
        }
        let tables = state.gate_tables();
        let gate = tables.find(first.gate).unwrap();
        assert_eq!(gate.queue_len, QUEUE_DEPTH as u32);
        assert_eq!(gate.capacity_len, 1, "第 9 个 trap 进入容量等待");
        assert_eq!(
            tables.request(9).map(|request| request.phase),
            Some(Phase::WaitingCapacity)
        );
        state.schedule_task(2).unwrap();
        assert!(matches!(
            state.gate_wait(2, first.gate_cap).unwrap(),
            WaitOutcome::Delivered { request: 1, .. }
        ));
        let tables = state.gate_tables();
        let gate = tables.find(first.gate).unwrap();
        assert_eq!(gate.queue_len, QUEUE_DEPTH as u32);
        assert_eq!(gate.capacity_len, 0);
        assert_eq!(
            tables.request(9).map(|request| request.phase),
            Some(Phase::Queued),
            "FIFO 晋级容量等待者"
        );
        assert!(state.gate_well_formed());
    }

    #[test]
    fn reply_rejects_foreign_holders_and_accepted_aliases_fail_together() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 0);
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        state.gate_trap(3, 1, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, out.gate_cap).unwrap()
        else {
            panic!()
        };
        let alias = state
            .derive_capability(2, request_cap, REQUEST_ROOT_RIGHTS)
            .unwrap();
        state.create_task(4).unwrap();
        state.move_capability(alias, 2, 4).unwrap();
        assert_eq!(
            state.gate_reply(4, alias, 1, false),
            Err(Error::Denied),
            "非固定服务者不得答复"
        );
        assert!(state.gate_reply(2, request_cap, 9, false).is_ok());
        for cap in [request_cap, alias] {
            assert_eq!(
                state.gate_reply(2, cap, 9, false),
                Err(Error::Stale),
                "请求终结后所有别名失效"
            );
        }
        assert!(state.gate_well_formed());
    }

    #[test]
    fn audit_exhaustion_fails_stop_before_any_gate_mutation() {
        let _serial = serial();
        let mut state = pair();
        let reservation = MAX_AUDIT_EVENTS - state.audit.count - 2;
        assert!(state.audit.reserve(reservation));
        let before = (state.audit.count, state.slots, state.gate_tables());
        assert_eq!(
            state.gate_attach(2, task_cap(&state, 3), Handle::ZERO, 0),
            Err(Error::AuditFull)
        );
        assert_eq!(
            before,
            (state.audit.count, state.slots, state.gate_tables())
        );
        assert_eq!(state.gate_tables().binding_count, 0);
        assert!(state.gate_audit_diagnostic().is_some());
        assert_eq!(state.wait_objects.count, 0);
    }

    fn delivered_pair() -> (BootstrapState, AttachOutcome, Handle) {
        let mut state = pair();
        let out = attach(&mut state, 3, 0xdead);
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        state.gate_trap(3, 1, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, out.gate_cap).unwrap()
        else {
            panic!()
        };
        (state, out, request_cap)
    }

    #[test]
    fn repeated_deliveries_exceed_the_general_history_limit_without_losing_roots() {
        let _serial = serial();
        let _domain_serial = crate::bootstrap::audit_domain_test_lock();
        let _domain = crate::bootstrap::KernelAuditDomain::enter();
        let mut state = pair();
        let out = attach(&mut state, 3, 0xdead);
        let general = state.cap_history_count;
        let history = state.capability_history_len();
        let mut first = None;
        let mut previous_id = 0;
        for value in 0..1300 {
            state.yield_task(2).unwrap();
            state.schedule_task(3).unwrap();
            state.gate_trap(3, value, [value; 6], 0).unwrap();
            state.schedule_task(2).unwrap();
            let WaitOutcome::Delivered { request_cap, .. } =
                state.gate_wait(2, out.gate_cap).unwrap()
            else {
                panic!()
            };
            let record: CapabilityHistoryRecord = state.records.find(request_cap).unwrap().into();
            assert!(record.cap_id > previous_id);
            previous_id = record.cap_id;
            first.get_or_insert(record);
            state.gate_reply(2, request_cap, value, false).unwrap();
            assert_eq!(state.slots.check(request_cap), SlotState::Free);
        }
        let first = first.unwrap();
        assert_eq!(state.cap_history_count, general);
        assert_eq!(state.capability_history_len(), history + 1300);
        assert_eq!(state.capability_history_record(first.handle), Some(first));
        assert!(state.retired_capability(first.handle));
        assert_eq!(
            state.gate_reply(2, first.handle, 0, false),
            Err(Error::Stale)
        );
        assert!(state.gate_well_formed());
        state.validate_authority().unwrap();
    }

    #[test]
    fn request_delivery_survives_full_general_history_and_retains_its_identity() {
        let _serial = serial();
        let (mut state, out, first) = delivered_pair();
        while state.cap_history_count < MAX_CAPABILITY_HISTORY {
            let cap = state
                .derive_capability(
                    INIT_TASK_ID,
                    IMAGE_CAP_HANDLE,
                    Rights::from_rights(&[Right::SegMapR]),
                )
                .unwrap();
            state.drop_capability(INIT_TASK_ID, cap).unwrap();
        }
        assert_eq!(
            state.derive_capability(2, first, REQUEST_ROOT_RIGHTS),
            Err(DeriveError::CapacityExceeded)
        );
        state.gate_reply(2, first, 0, false).unwrap();
        state.yield_task(2).unwrap();
        state.schedule_task(3).unwrap();
        state.gate_trap(3, 7, [0; 6], 0).unwrap();
        state.schedule_task(2).unwrap();
        let WaitOutcome::Delivered { request_cap, .. } = state.gate_wait(2, out.gate_cap).unwrap()
        else {
            panic!()
        };
        assert_ne!(request_cap, first);
        assert_eq!(state.cap_history_count, MAX_CAPABILITY_HISTORY);
        assert!(state.capability_history_record(first).is_some());
        assert!(state.capability_history_record(request_cap).is_some());
        state.validate_authority().unwrap();
        state.gate_reply(2, request_cap, 7, false).unwrap();
        assert!(state.gate_well_formed());
    }

    #[test]
    fn dropped_audit_backed_root_keeps_alias_ancestry_until_one_shot_completion() {
        let _serial = serial();
        let (mut state, _, root) = delivered_pair();
        let original = state.capability_history_record(root).unwrap();
        let alias = state
            .derive_capability(2, root, REQUEST_ROOT_RIGHTS)
            .unwrap();
        state.drop_capability(2, root).unwrap();
        let child = state
            .derive_capability(2, alias, REQUEST_ROOT_RIGHTS)
            .unwrap();
        state.validate_authority().unwrap();
        let trace = state.audit_trace(2, child).unwrap();
        assert_eq!(&trace.chain[..trace.chain_len], &[root, alias, child]);
        assert_eq!((trace.minted, trace.derived), (1, 2));
        state.gate_reply(2, child, 11, false).unwrap();
        assert_eq!(state.capability_history_record(root), Some(original));
        for cap in [root, alias, child] {
            assert!(state.retired_capability(cap));
            assert_eq!(state.gate_reply(2, cap, 22, false), Err(Error::Stale));
        }
        state.validate_authority().unwrap();
    }

    #[test]
    fn audit_read_is_scoped_and_preserves_raw_request_and_terminal_value() {
        let _serial = serial();
        let (mut state, out, request) = delivered_pair();
        assert_eq!(
            state.gate_audit_read(1, out.gate_cap, 0),
            Err(Error::Denied)
        );
        let trap = state.gate_audit_read(2, out.gate_cap, 0).unwrap().unwrap();
        assert_eq!(
            (trap[0], trap[1], trap[3], trap[4], trap[7]),
            (1, 128, 1, u64::from(out.gate), 1)
        );
        assert_eq!(&trap[10..], &[0; 6]);
        let delivered = state
            .gate_audit_read(2, out.gate_cap, trap[2])
            .unwrap()
            .unwrap();
        assert_eq!((delivered[3], delivered[5]), (2, trap[5]));
        assert_eq!(
            state.gate_audit_read(2, out.gate_cap, delivered[2]),
            Ok(None)
        );
        state
            .gate_reply(2, request, 0xfedcba9876543210, true)
            .unwrap();
        let terminal = state
            .gate_audit_read(2, out.gate_cap, delivered[2])
            .unwrap()
            .unwrap();
        assert_eq!(
            (terminal[3], terminal[5], terminal[8], terminal[9]),
            (3, trap[5], 0xfedcba9876543210, 1)
        );
        assert_eq!(state.gate_audit_read(2, out.gate_cap, u64::MAX), Ok(None));
        let (mut state, out, _) = delivered_pair();
        let trap = state.gate_audit_read(2, out.gate_cap, 0).unwrap().unwrap();
        let delivered = state
            .gate_audit_read(2, out.gate_cap, trap[2])
            .unwrap()
            .unwrap();
        state.destroy_task(3).unwrap();
        let terminal = state
            .gate_audit_read(2, out.gate_cap, delivered[2])
            .unwrap()
            .unwrap();
        assert_eq!(
            (terminal[3], terminal[5], terminal[8], terminal[9]),
            (3, trap[5], 0, 3)
        );
        assert_eq!(
            state.gate_audit_read(2, out.gate_cap, terminal[2]),
            Ok(None)
        );
    }

    #[test]
    fn last_gate_authority_loss_covers_drop_move_revoke_namespace_and_ipc() {
        let _serial = serial();
        for action in 0..6 {
            let (mut state, out, request) = delivered_pair();
            state.create_task(4).unwrap();
            match action {
                0 => state.drop_capability(2, out.gate_cap).unwrap(),
                1 => state.move_capability(out.gate_cap, 2, 4).unwrap(),
                2 => state.revoke_capability(out.gate_cap, 2).unwrap(),
                3 => {
                    let ns = state.ns_create(2).unwrap();
                    state
                        .ns_bind(2, ns, Path::parse(b"gate").unwrap(), out.gate_cap)
                        .unwrap();
                }
                4 | 5 => {
                    let send = state
                        .mint_root_capability(
                            2,
                            Rights::from_rights(&[Right::TaskSend]),
                            ObjectRef::Task(4),
                        )
                        .unwrap();
                    if action == 5 {
                        state.block_recv_task(4).unwrap();
                    }
                    state
                        .send_message_with_capabilities(2, 4, send, 0, &[out.gate_cap])
                        .unwrap();
                    let message = state.receive_message(4).unwrap();
                    assert_eq!(message.capabilities[0], out.gate_cap);
                }
                _ => unreachable!(),
            }
            assert!(
                !state.gate_tables().find(out.gate).unwrap().live,
                "action {action}"
            );
            assert_eq!(state.tasks.status_of(3), Some(TaskStatus::Ready));
            assert_eq!(crate::sched::frame(3).unwrap().rax, 0xdead);
            assert_eq!(state.gate_reply(2, request, 0, false), Err(Error::Stale));
            assert_eq!(state.completion_wait_count(2), 0);
            assert!(state.gate_well_formed(), "action {action}");
        }
    }

    #[test]
    fn dropped_roots_preserve_service_aliases_and_terminal_cleanup_finds_all_aliases() {
        let _serial = serial();
        let (mut state, out, request) = delivered_pair();
        let gate_alias = state
            .derive_capability(2, out.gate_cap, GATE_ROOT_RIGHTS)
            .unwrap();
        let req_alias = state
            .derive_capability(2, request, REQUEST_ROOT_RIGHTS)
            .unwrap();
        let grandchild = state
            .derive_capability(2, req_alias, REQUEST_ROOT_RIGHTS)
            .unwrap();
        state.drop_capability(2, out.gate_cap).unwrap();
        state.drop_capability(2, request).unwrap();
        state.drop_capability(2, req_alias).unwrap();
        assert!(state.gate_tables().find(out.gate).unwrap().live);
        assert!(state.gate_well_formed());
        state.gate_reply(2, grandchild, 42, false).unwrap();
        assert_ne!(state.slots.check(grandchild), SlotState::Live);
        assert_eq!(crate::sched::frame(3).unwrap().rax, 42);
        assert!(state.gate_tables().find(out.gate).unwrap().live);
        state.drop_capability(2, gate_alias).unwrap();
        assert!(state.gate_well_formed());
    }

    #[test]
    fn same_holder_move_preserves_authority_but_external_subtree_revocation_orphans() {
        let _serial = serial();
        let (mut state, out, _) = delivered_pair();
        state.move_capability(out.gate_cap, 2, 2).unwrap();
        state
            .derive_capability(2, out.gate_cap, Rights::from_rights(&[Right::GateAttach]))
            .unwrap();
        let alias = state
            .derive_capability(2, out.gate_cap, GATE_ROOT_RIGHTS)
            .unwrap();
        state.create_task(4).unwrap();
        state.move_capability(out.gate_cap, 2, 4).unwrap();
        assert!(state.gate_tables().find(out.gate).unwrap().live);
        state.revoke_capability(out.gate_cap, 4).unwrap();
        assert_ne!(state.slots.check(alias), SlotState::Live);
        assert!(!state.gate_tables().find(out.gate).unwrap().live);
        assert_eq!(crate::sched::frame(3).unwrap().rax, 0xdead);
        assert!(state.gate_well_formed());
    }

    #[test]
    fn last_request_authority_loss_orphans_the_whole_gate() {
        let _serial = serial();
        for revoke in [false, true] {
            let (mut state, out, request) = delivered_pair();
            if revoke {
                state.revoke_capability(request, 2).unwrap();
            } else {
                state.drop_capability(2, request).unwrap();
            }
            assert!(!state.gate_tables().find(out.gate).unwrap().live);
            assert_eq!(crate::sched::frame(3).unwrap().rax, 0xdead);
            assert_eq!(state.gate_wait(2, out.gate_cap), Err(Error::Stale));
            assert!(state.gate_well_formed());
        }
    }

    #[test]
    fn namespace_cleanup_of_a_retired_request_preserves_reused_slots() {
        let _serial = serial();
        let (mut state, out, request) = delivered_pair();
        let ns = state.ns_create(2).unwrap();
        let alias = state
            .derive_capability(2, request, REQUEST_ROOT_RIGHTS)
            .unwrap();
        state
            .ns_bind(2, ns, Path::parse(b"request").unwrap(), alias)
            .unwrap();
        state.gate_reply(2, request, 42, false).unwrap();
        let replacement = loop {
            let cap = state
                .derive_capability(2, out.gate_cap, GATE_ROOT_RIGHTS)
                .unwrap();
            if cap.index() == alias.index() {
                break cap;
            }
        };
        assert_ne!(replacement, alias);
        assert!(state.positions.find(alias).is_none());
        assert_eq!(
            state.positions.move_to_task(alias, 2, 3),
            Err(super::super::CapabilityPositionError::NoSuchCapability)
        );
        assert!(!state.records.remove(alias));
        state.ns_destroy(2, ns).unwrap();
        assert_eq!(state.holder_of(replacement), Some(2));
        assert!(state.records.find(replacement).is_some());
        assert_eq!(state.validate_authority(), Ok(()));
    }

    #[test]
    fn transferring_the_last_request_token_preserves_container_delivery() {
        let _serial = serial();
        for namespace in [false, true] {
            let (mut state, out, request) = delivered_pair();
            if namespace {
                let ns = state.ns_create(2).unwrap();
                let path = Path::parse(b"request").unwrap();
                state.ns_bind(2, ns, path, request).unwrap();
                assert_eq!(state.ns_unbind(2, ns, path).unwrap(), request);
            } else {
                state.create_task(4).unwrap();
                let send = state
                    .mint_root_capability(
                        2,
                        Rights::from_rights(&[Right::TaskSend]),
                        ObjectRef::Task(4),
                    )
                    .unwrap();
                state
                    .send_message_with_capabilities(2, 4, send, 123, &[request])
                    .unwrap();
                let message = state.receive_message(4).unwrap();
                assert_eq!(message.payload, 123);
                assert_eq!(message.capabilities[0], request);
            }
            assert!(!state.gate_tables().find(out.gate).unwrap().live);
            assert_ne!(state.slots.check(request), SlotState::Live);
            assert!(state.positions.find(request).is_none());
            assert_eq!(crate::sched::frame(3).unwrap().rax, 0xdead);
            assert!(state.gate_well_formed());
        }
    }

    #[test]
    fn authority_loss_wakes_and_releases_an_empty_service_wait() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 7);
        assert_eq!(
            state.gate_wait(2, out.gate_cap).unwrap(),
            WaitOutcome::Blocked
        );
        // An external ancestor holder may revoke while the service is blocked.
        state.revoke_capability(out.gate_cap, 2).unwrap();
        assert_eq!(state.tasks.status_of(2), Some(TaskStatus::Ready));
        assert_eq!(state.completion_wait_count(2), 0);
        assert_eq!(state.gate_wait(2, out.gate_cap), Err(Error::Stale));
        assert!(state.gate_well_formed());
        state.destroy_task(2).unwrap(); // no second orphan event or stale completion
        assert!(state.gate_well_formed());
    }

    #[test]
    fn authority_loss_audit_failure_preserves_tokens_waits_frames_and_gate() {
        let _serial = serial();
        for action in 0..3 {
            let (mut state, out, request) = delivered_pair();
            state.create_task(4).unwrap();
            // The original operation alone fits, the orphan transaction does not.
            assert!(
                state
                    .audit
                    .reserve(MAX_AUDIT_EVENTS - state.audit.count - 1)
            );
            let before = (
                state.audit.count,
                state.slots,
                state.gate_tables(),
                state.holder_of(out.gate_cap),
                crate::sched::frame(3).unwrap().rax,
            );
            match action {
                0 => assert_eq!(
                    state.drop_capability(2, out.gate_cap),
                    Err(DropError::AuditFull)
                ),
                1 => assert_eq!(
                    state.move_capability(out.gate_cap, 2, 4),
                    Err(CapabilityPositionError::AuditFull)
                ),
                2 => assert_eq!(
                    state.revoke_capability(out.gate_cap, 2),
                    Err(CapabilityPositionError::AuditFull)
                ),
                _ => unreachable!(),
            }
            assert_eq!(
                before,
                (
                    state.audit.count,
                    state.slots,
                    state.gate_tables(),
                    state.holder_of(out.gate_cap),
                    crate::sched::frame(3).unwrap().rax
                )
            );
            assert_eq!(state.slots.check(request), SlotState::Live);
            assert_eq!(state.tasks.status_of(3), Some(TaskStatus::BlockedWait));
            assert!(state.gate_audit_diagnostic().is_some());
            assert!(state.gate_well_formed());
        }
    }

    #[test]
    fn well_formed_projection_detects_a_broken_binding() {
        let _serial = serial();
        let mut state = pair();
        let out = attach(&mut state, 3, 0);
        assert!(state.gate_well_formed());
        let tables = state.gate_tables();
        let mut binding = tables.binding(out.slot).unwrap();
        binding.cookie ^= 1;
        tables.set_binding(out.slot, Some(binding));
        assert!(!state.gate_well_formed());
    }
}
