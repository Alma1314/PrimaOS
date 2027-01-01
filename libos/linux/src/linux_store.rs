//! Linux personality's file-store client. Every VFS syscall becomes one bounded
//! batch submitted through a registered proxy session; the frontend keeps no
//! file content or store handles of its own.
//!
//! `Store` is the transport seam. `Remote` is the manager-issued proxy session
//! (P2b-4/P2b-5); `Local` is the in-process store used by host tests and the
//! legacy differential. `Direct` keeps the plain direct-session client, which
//! the P2b-5 scenario no longer selects in favor of a policy view.

#[cfg(feature = "local-store")]
use prima_runtime::protocol::SERVICE_FILE_HANDLES;
#[cfg(feature = "local-store")]
use prima_runtime::vfs::{self, OpenFiles, VfsError, View};
use prima_runtime::{
    Capability, Rights, Runtime, SyscallTransport, TaskId,
    async_batch::Producer,
    bulk::{self, MAX_PATH, NEUTRAL_STAT_BYTES, PAGE_BYTES, Request, WIRE_FD_BASE},
    protocol::{
        SERVICE_FILE_EACCES, SERVICE_FILE_HANDLES_PER_OWNER, SERVICE_SESSION_ACK_TAG,
        SERVICE_SESSION_FORK_ACK_TAG, SERVICE_SESSION_PROXY_CLOSE_TAG,
        SERVICE_SESSION_PROXY_REGISTER_TAG, SERVICE_SESSION_REGISTER_TAG,
        SERVICE_SESSION_ROUTE_TAG,
    },
};

/// One store session transport. `page` carries a validated batch whose header
/// sequence already equals `sequence`; on success the completions are written
/// back in place. Errors are negative errno values.
///
/// Lifecycle methods are proxy-scoped: the transport already knows which
/// registered application entry it submits for, so `owner` is only the acting
/// Process's store owner. A real session is owner-bound and validates it.
pub trait Store {
    fn exchange(
        &mut self,
        owner: u8,
        page: &mut [u8; PAGE_BYTES],
        sequence: u64,
    ) -> Result<(), i64>;
    /// Reserve a child owner inheriting the acting owner's OFDs.
    fn reserve(&mut self, owner: u8) -> Result<u32, i64>;
    /// Bind a reservation to the published child Process cookie and return the
    /// child owner. The reservation belongs to the acting owner's entry. A real
    /// store authenticates `child` by the presented TaskSend capability; the
    /// kernel records no process parent for a managed gate fork.
    fn publish(&mut self, owner: u8, key: u32, child: u64, task: Capability) -> Result<u8, i64>;
    /// Drop a reservation that will not be published.
    fn release(&mut self, owner: u8, key: u32) -> Result<(), i64>;
    /// Close every OFD held by `owner` (process exit).
    fn close_owner(&mut self, owner: u8) -> Result<(), i64>;
    /// Exec fence: the old image closed every fd, so a v2 session may be
    /// closed and re-opened under a new generation. v1 keeps one session.
    fn reopen(&mut self, owner: u8) -> Result<(), i64> {
        let _ = owner;
        Ok(())
    }
    /// Bind a freshly published child Process to its own proxy entry. In-process
    /// storage keys batches by owner, so the default is a no-op.
    fn register_child(&mut self, owner: u8, task: Capability) -> Result<(), i64> {
        let _ = (owner, task);
        Ok(())
    }
}

/// Next accepted session sequence and the acting Process's store owner. A
/// store session is terminal after a lost completion, so the sequence only
/// advances on a successful exchange.
pub struct Session {
    owner: u8,
    next: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub const fn new() -> Self {
        Self { owner: 0, next: 1 }
    }

    pub fn set_owner(&mut self, owner: u8) {
        self.owner = owner;
    }

    /// Next accepted sequence; the last accepted one is `next() - 1`.
    pub fn next(&self) -> u64 {
        self.next
    }

    pub fn reserve(&mut self, store: &mut dyn Store) -> Result<u32, i64> {
        store.reserve(self.owner)
    }

    pub fn publish(
        &mut self,
        store: &mut dyn Store,
        key: u32,
        child: u64,
        task: Capability,
    ) -> Result<u8, i64> {
        store.publish(self.owner, key, child, task)
    }

    pub fn release(&mut self, store: &mut dyn Store, key: u32) -> Result<(), i64> {
        store.release(self.owner, key)
    }

    pub fn close_owner(&mut self, store: &mut dyn Store) -> Result<(), i64> {
        store.close_owner(self.owner)
    }

    /// Exec fence: drain and re-open the v2 session under a new generation.
    pub fn reopen(&mut self, store: &mut dyn Store) -> Result<(), i64> {
        store.reopen(self.owner)
    }

    pub fn register_child(
        &mut self,
        store: &mut dyn Store,
        owner: u8,
        task: Capability,
    ) -> Result<(), i64> {
        store.register_child(owner, task)
    }

    fn submit(
        &mut self,
        store: &mut dyn Store,
        page: &mut [u8; PAGE_BYTES],
    ) -> Result<(u32, u32), i64> {
        if self.next > bulk::MAX_SEQUENCE {
            return Err(-5);
        }
        let sequence = self.next;
        store.exchange(self.owner, page, sequence)?;
        self.next += 1;
        let at = bulk::HEADER_BYTES;
        Ok((
            u32::from_le_bytes(page[at + 24..at + 28].try_into().unwrap()),
            u32::from_le_bytes(page[at + 28..at + 32].try_into().unwrap()),
        ))
    }

    fn one(
        &mut self,
        store: &mut dyn Store,
        request: Request,
    ) -> Result<([u8; PAGE_BYTES], u32), i64> {
        let sequence = self.next;
        let mut page = [0; PAGE_BYTES];
        bulk::initialize(&mut page, sequence, 1);
        bulk::encode_request(&mut page, 0, request);
        let (status, count) = self.submit(store, &mut page)?;
        if status != 0 {
            return Err(-i64::from(status));
        }
        Ok((page, count))
    }

    /// Path-carrying requests need their bytes before submission.
    fn path(
        &mut self,
        store: &mut dyn Store,
        mut request: Request,
        bytes: &[u8],
    ) -> Result<([u8; PAGE_BYTES], u32), i64> {
        if bytes.is_empty() {
            return Err(-22);
        }
        if bytes.len() > MAX_PATH {
            return Err(-36);
        }
        request.length = bytes.len();
        request.data = bulk::DATA_OFFSET;
        let sequence = self.next;
        let mut page = [0; PAGE_BYTES];
        bulk::initialize(&mut page, sequence, 1);
        bulk::encode_request(&mut page, 0, request);
        page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + bytes.len()].copy_from_slice(bytes);
        let (status, count) = self.submit(store, &mut page)?;
        if status != 0 {
            return Err(-i64::from(status));
        }
        Ok((page, count))
    }

    pub fn open(
        &mut self,
        store: &mut dyn Store,
        dirfd: u8,
        path: &[u8],
        flags: u64,
    ) -> Result<u8, i64> {
        let (_, fd) = self.path(
            store,
            Request {
                op: Request::OPEN,
                fd: dirfd,
                offset: flags,
                ..Request::default()
            },
            path,
        )?;
        let wire = u8::try_from(fd).map_err(|_| -5)?;
        if wire < WIRE_FD_BASE
            || usize::from(wire) >= usize::from(WIRE_FD_BASE) + SERVICE_FILE_HANDLES_PER_OWNER
        {
            return Err(-5);
        }
        Ok(wire)
    }

    pub fn read(&mut self, store: &mut dyn Store, fd: u8, out: &mut [u8]) -> Result<usize, i64> {
        if out.is_empty() {
            return Ok(0);
        }
        if out.len() > bulk::DATA_BYTES {
            return Err(-22);
        }
        let (page, count) = self.one(
            store,
            Request {
                op: Request::READ,
                fd,
                length: out.len(),
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        )?;
        let count = (count as usize).min(out.len());
        out[..count].copy_from_slice(&page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + count]);
        Ok(count)
    }

    pub fn write(&mut self, store: &mut dyn Store, fd: u8, bytes: &[u8]) -> Result<usize, i64> {
        if bytes.is_empty() {
            return Ok(0);
        }
        if bytes.len() > bulk::DATA_BYTES {
            return Err(-22);
        }
        let request = Request {
            op: Request::WRITE,
            fd,
            length: bytes.len(),
            data: bulk::DATA_OFFSET,
            ..Request::default()
        };
        let sequence = self.next;
        let mut page = [0; PAGE_BYTES];
        bulk::initialize(&mut page, sequence, 1);
        bulk::encode_request(&mut page, 0, request);
        page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + bytes.len()].copy_from_slice(bytes);
        let (status, count) = self.submit(store, &mut page)?;
        if status != 0 {
            return Err(-i64::from(status));
        }
        Ok((count as usize).min(bytes.len()))
    }

    pub fn stat(&mut self, store: &mut dyn Store, fd: u8) -> Result<[u8; NEUTRAL_STAT_BYTES], i64> {
        let (page, count) = self.one(
            store,
            Request {
                op: Request::STAT,
                fd,
                length: NEUTRAL_STAT_BYTES,
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        )?;
        if count as usize != NEUTRAL_STAT_BYTES {
            return Err(-5);
        }
        Ok(
            page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + NEUTRAL_STAT_BYTES]
                .try_into()
                .unwrap(),
        )
    }

    pub fn stat_path(
        &mut self,
        store: &mut dyn Store,
        dirfd: u8,
        path: &[u8],
        nofollow: bool,
    ) -> Result<[u8; NEUTRAL_STAT_BYTES], i64> {
        let (page, count) = self.path(
            store,
            Request {
                op: Request::STAT_PATH,
                fd: dirfd,
                offset: if nofollow { bulk::STAT_NOFOLLOW } else { 0 },
                ..Request::default()
            },
            path,
        )?;
        if count as usize != NEUTRAL_STAT_BYTES {
            return Err(-5);
        }
        let at = bulk::DATA_OFFSET + MAX_PATH;
        Ok(page[at..at + NEUTRAL_STAT_BYTES].try_into().unwrap())
    }

    /// Returns neutral directory records; whole-record framing is the store's
    /// contract, so the caller only re-encodes and possibly rewinds.
    pub fn getdents(
        &mut self,
        store: &mut dyn Store,
        fd: u8,
        out: &mut [u8],
    ) -> Result<usize, i64> {
        if out.is_empty() || out.len() > bulk::DATA_BYTES {
            return Err(-22);
        }
        let (page, count) = self.one(
            store,
            Request {
                op: Request::GETDENTS,
                fd,
                length: out.len(),
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        )?;
        let count = (count as usize).min(out.len());
        out[..count].copy_from_slice(&page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + count]);
        Ok(count)
    }

    pub fn lseek(
        &mut self,
        store: &mut dyn Store,
        fd: u8,
        offset: i64,
        whence: u64,
    ) -> Result<u64, i64> {
        if whence > 2 {
            return Err(-22);
        }
        let (_, next) = self.one(
            store,
            Request {
                op: Request::LSEEK,
                fd,
                offset: offset as u64,
                length: whence as usize,
                data: bulk::DATA_OFFSET,
            },
        )?;
        Ok(u64::from(next))
    }

    pub fn close(&mut self, store: &mut dyn Store, fd: u8) -> Result<(), i64> {
        self.one(
            store,
            Request {
                op: Request::CLOSE,
                fd,
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        )
        .map(|_| ())
    }
}

#[cfg(feature = "local-store")]
fn status(error: VfsError) -> u32 {
    match error {
        VfsError::NoEnt => 2,
        VfsError::NotDir => 20,
        VfsError::Access => 13,
        VfsError::Exist => 17,
        VfsError::Invalid => 22,
        VfsError::NoSpace => 28,
        VfsError::Unformatted | VfsError::Io => 5,
        VfsError::Loop => 40,
        VfsError::BadHandle => 9,
        VfsError::TooManyOpen => 24,
        VfsError::Stale => 116,
    }
}

#[cfg(feature = "local-store")]
const LOCAL_OWNERS: usize = 32;

#[cfg(feature = "local-store")]
#[derive(Clone, Copy)]
struct Slot {
    key: u32,
    published: bool,
    next: u64,
    child: u64,
}

/// In-process store used until the manager-issued session transport is wired.
/// It executes the same RedoxFS backend and OFD semantics as the store service, including
/// owner inheritance, reservation keys and exit close.
#[cfg(feature = "local-store")]
pub struct Local {
    pub(crate) ram: Ram,
    files: OpenFiles<SERVICE_FILE_HANDLES>,
    slots: [Option<Slot>; LOCAL_OWNERS],
    next_key: u32,
}

#[cfg(feature = "local-store")]
impl Local {
    pub fn new() -> Result<Self, i64> {
        #[cfg(target_os = "none")]
        let disk = prima_redoxfs::guest::seeded_volume(ROOTFS_SEED).map_err(|_| -5)?;
        #[cfg(not(target_os = "none"))]
        let disk = {
            let mut bytes = alloc::vec![0; prima_redoxfs::memory::VOLUME_BYTES];
            prima_redoxfs::memory::load_seed(ROOTFS_SEED, &mut bytes).map_err(|_| -5)?;
            prima_redoxfs::memory::MemoryDisk(bytes.into_boxed_slice())
        };
        let ram = prima_redoxfs::RedoxBackend::open(disk, vfs::InstanceEpoch(1)).map_err(|_| -5)?;
        let mut slots = [None; LOCAL_OWNERS];
        slots[0] = Some(Slot {
            key: 0,
            published: true,
            next: 1,
            child: 0,
        });
        let mut files = OpenFiles::with_owner_limit(SERVICE_FILE_HANDLES_PER_OWNER);
        files.bind_instance(vfs::InstanceEpoch(1));
        Ok(Self {
            ram,
            files,
            slots,
            next_key: 1,
        })
    }

    fn slot(&self, owner: u8) -> Result<Slot, i64> {
        self.slots.get(owner as usize).copied().flatten().ok_or(-13)
    }
}

#[cfg(feature = "local-store")]
impl Store for Local {
    fn exchange(
        &mut self,
        owner: u8,
        page: &mut [u8; PAGE_BYTES],
        sequence: u64,
    ) -> Result<(), i64> {
        let slot = self.slot(owner)?;
        if !slot.published {
            return Err(-13);
        }
        if sequence == 0 || sequence != slot.next {
            return Err(-22);
        }
        self.files.set_owner(owner).map_err(|_| -22)?;
        match prima_user_store_execute(&mut self.files, &mut self.ram, page, sequence) {
            Err(_) => Err(-22),
            Ok(()) => {
                self.slots[owner as usize].as_mut().unwrap().next += 1;
                Ok(())
            }
        }
    }

    fn reserve(&mut self, owner: u8) -> Result<u32, i64> {
        self.slot(owner)?;
        let child = (1..LOCAL_OWNERS)
            .find(|slot| self.slots[*slot].is_none())
            .ok_or(-11)? as u8;
        let key = self.next_key;
        let next_key = key.checked_add(1).ok_or(-11)?;
        self.files.fork_owner(owner, child).map_err(|_| -22)?;
        self.slots[child as usize] = Some(Slot {
            key,
            published: false,
            next: 1,
            child: 0,
        });
        self.next_key = next_key;
        Ok(key)
    }

    fn publish(&mut self, owner: u8, key: u32, child: u64, task: Capability) -> Result<u8, i64> {
        let _ = task;
        self.slot(owner)?;
        if child >> 32 == 0 {
            return Err(-13);
        }
        let index = self
            .slots
            .iter()
            .position(|slot| slot.is_some_and(|slot| slot.key == key))
            .ok_or(-13)?;
        let slot = self.slots[index].as_mut().unwrap();
        if slot.published {
            // Republishing the same child is idempotent; another child is not.
            return if slot.child == child {
                Ok(index as u8)
            } else {
                Err(-13)
            };
        }
        slot.published = true;
        slot.child = child;
        Ok(index as u8)
    }

    fn release(&mut self, owner: u8, key: u32) -> Result<(), i64> {
        self.slot(owner)?;
        let Some(index) = self
            .slots
            .iter()
            .position(|slot| slot.is_some_and(|slot| slot.key == key))
        else {
            return Ok(()); // already reclaimed
        };
        if self.slots[index].unwrap().published {
            return Err(-13);
        }
        self.files
            .close_owner(&mut self.ram, index as u8)
            .map_err(|_| -5)?;
        self.slots[index] = None;
        Ok(())
    }

    fn close_owner(&mut self, owner: u8) -> Result<(), i64> {
        self.slot(owner)?;
        self.files
            .close_owner(&mut self.ram, owner)
            .map_err(|_| -5)?;
        if owner != 0 {
            self.slots[owner as usize] = None;
        }
        Ok(())
    }
}

/// Fixed VA for proxy slot `index`'s shared page. The personality maps one page
/// per registered proxy entry for the lifetime of that entry.
pub const REMOTE_PAGE_VA: u64 = 0x0000_0d00_0000_0000;
/// P3 v2 sessions map one control page plus `ASYNC_CREDITS` data pages per
/// proxy index in a disjoint region.
pub const REMOTE_ASYNC_VA: u64 = 0x0000_0d00_1000_0000;

/// One entry per Linux Process (`MAX_PROCESSES`); a forked child registers its
/// own proxy slot after the owner is published.
const REMOTE_OWNERS: usize = 4;
const TASK_SEND: Rights = Rights::from_bits(1 << 5);
const TASK_SEND_DERIVE: Rights = Rights::from_bits(1 | (1 << 5));
const SEGMENT_RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));

#[derive(Clone, Copy)]
struct RemoteEntry {
    owner: u8,
    slot: u8,
    /// Authenticated application Task capability (copy handle) used to
    /// re-register the proxy entry after a Store restart.
    app: Capability,
    /// Next absolute `ClientRequestId` sequence for this application identity.
    next_seq: u64,
    /// Client-confirmed watermark: sequences below it left the retention window.
    ack_floor: u64,
}

/// Internal sentinel: the Store Task died and the session must be rebuilt.
const STORE_DEAD: i64 = i64::MIN;
/// Internal/errno timeout for one bounded receive or wait on a live Store.
const STORE_TIMEOUT: i64 = -110;
/// Physical-clock budget for one receive/wait (100 Hz ticks: 2 s).
const STORE_RECV_TIMEOUT_TICKS: u64 = 200;
/// Fallback bound when the physical clock is unavailable on this platform.
const STORE_WAIT_MAX_SPINS: u32 = 250_000;
/// Bounded fresh re-registers after a stalled registration reply. The guest
/// tick deadline tracks host wall time, so host oversubscription can expire
/// the budget while the manager/Store round-trip is still in flight. The
/// delayed reply is consumed by the next wait, the Store reclaims the
/// reservation when its ACK send failed, and a duplicate re-register surfaces
/// as EAGAIN only after the earlier ACK was already consumed. Persistent
/// silence still fails explicitly once the budget is exhausted.
const STORE_REGISTER_RESENDS: u32 = 2;
/// Bounded fresh OPEN retries after a stalled OPEN_RECOVERY reply, mirroring
/// the register resend bound; a duplicate OPEN surfaces as EAGAIN and the
/// existing retire-and-retry path resolves it.
const STORE_OPEN_RESENDS: u32 = 2;

/// Outcome of waiting for one Store reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StoreWait {
    /// The expected `ASYNC_COMPLETE` covering the request arrived.
    Complete,
    /// The Store explicitly rejected the request/action.
    Rejected(i64),
    /// Reply lost or Store dead; the request may have been accepted.
    Unavailable(i64),
}

fn store_alive<T: SyscallTransport>(rt: &Runtime<T>, store_cookie: u64) -> bool {
    rt.task_cookie(TaskId::from_raw(store_cookie as u32)).ok() == Some(store_cookie)
}

/// One bounded wait's budget: checks Store liveness and enforces a total
/// deadline (physical ticks, or a bounded spin ceiling without a clock) so a
/// live but silent Store cannot stall a query/receive forever.
struct WaitBudget {
    start: Option<u64>,
    spins: u32,
}

impl WaitBudget {
    const fn new() -> Self {
        Self {
            start: None,
            spins: 0,
        }
    }

    /// Account one empty poll; checks liveness first at each 32-spin boundary,
    /// then enforces the total deadline (physical ticks, or spin ceiling).
    fn on_empty<T: SyscallTransport>(
        &mut self,
        rt: &Runtime<T>,
        alive: impl FnOnce() -> bool,
    ) -> Result<(), i64> {
        self.spins = self.spins.wrapping_add(1);
        if !self.spins.is_multiple_of(32) {
            return Ok(());
        }
        if !alive() {
            return Err(STORE_DEAD);
        }
        if self.start.is_none() {
            self.start = rt
                .physical_time_enable()
                .ok()
                .and_then(|()| rt.physical_ticks().ok());
        }
        if let Some(start) = self.start {
            match rt.physical_ticks() {
                Ok(now) if now.saturating_sub(start) >= STORE_RECV_TIMEOUT_TICKS => {
                    return Err(STORE_TIMEOUT);
                }
                Ok(_) => {}
                Err(_) => self.start = None,
            }
        }
        if self.start.is_none() && self.spins >= STORE_WAIT_MAX_SPINS {
            return Err(STORE_TIMEOUT);
        }
        Ok(())
    }
}

/// Non-blocking receive from the current Store instance with bounded liveness
/// checks and a total deadline per receive.
fn receive_store<T: SyscallTransport>(
    rt: &Runtime<T>,
    store_cookie: u64,
) -> Result<prima_runtime::Message, i64> {
    let mut budget = WaitBudget::new();
    loop {
        match rt.try_receive() {
            Ok(Some(message)) => {
                if sender_cookie(&message) == store_cookie {
                    return Ok(message);
                }
                drop_caps(rt, &message);
            }
            Ok(None) => {
                budget.on_empty(rt, || store_alive(rt, store_cookie))?;
                let _ = rt.yield_task();
            }
            Err(_) => return Err(-5),
        }
    }
}

fn send_store<T: SyscallTransport>(
    rt: &Runtime<T>,
    store: (u64, Capability),
    payload: u64,
    capabilities: &[Capability],
) -> Result<(), i64> {
    match rt.send(
        TaskId::from_raw(store.0 as u32),
        store.1,
        payload,
        capabilities,
    ) {
        Ok(()) => Ok(()),
        Err(_) => {
            if store_alive(rt, store.0) {
                Err(-13)
            } else {
                Err(STORE_DEAD)
            }
        }
    }
}

/// Derive fresh subject/reply capabilities and deliver one proxy-register
/// request. Each send transfers the derived capabilities, so every retry
/// derives a fresh pair and drops both on a failed delivery.
fn send_proxy_register<T: SyscallTransport>(
    rt: &Runtime<T>,
    self_cap: Capability,
    manager: Capability,
    manager_cookie: u64,
    registration: u64,
    app: Capability,
) -> Result<(), i64> {
    let subject = rt.cap_derive(app, TASK_SEND).map_err(|_| -13)?;
    let reply = match rt.cap_derive(self_cap, TASK_SEND) {
        Ok(reply) => reply,
        Err(_) => {
            let _ = rt.cap_drop(subject);
            return Err(-13);
        }
    };
    if rt
        .send(
            TaskId::from_raw(manager_cookie as u32),
            manager,
            SERVICE_SESSION_PROXY_REGISTER_TAG | registration,
            &[subject, reply],
        )
        .is_err()
    {
        let _ = rt.cap_drop(subject);
        let _ = rt.cap_drop(reply);
        return Err(-13);
    }
    Ok(())
}

/// Manager-issued proxy transport. Every batch goes through the Store service:
/// the proxy slot, its shared page and the acting owner all come from the
/// manager- and store-validated registration, never from the batch payload.
pub struct Remote<'a, T: SyscallTransport> {
    rt: &'a Runtime<T>,
    self_cap: Capability,
    manager: (u64, Capability),
    store: Option<(u64, Capability)>,
    policy: u8,
    pages: [Option<Capability>; prima_runtime::protocol::MAX_PROXIES],
    async_pages: [Option<Capability>; prima_runtime::protocol::MAX_PROXIES],
    generations: [u64; prima_runtime::protocol::MAX_PROXIES],
    producers: [Producer; prima_runtime::protocol::MAX_PROXIES],
    completed: [u64; prima_runtime::protocol::MAX_PROXIES],
    watermarks: [u64; prima_runtime::protocol::MAX_PROXIES],
    v2: bool,
    entries: [Option<RemoteEntry>; REMOTE_OWNERS],
}

fn sender_cookie(message: &prima_runtime::Message) -> u64 {
    message.sender.map_or(0, |task| {
        u64::from(task.as_raw()) | (u64::from(message.sender_generation) << 32)
    })
}

fn drop_caps<T: SyscallTransport>(rt: &Runtime<T>, message: &prima_runtime::Message) {
    for cap in message.capabilities.iter().flatten() {
        let _ = rt.cap_drop(*cap);
    }
}

/// Register a direct file session with the manager and wait for the store's
/// announcement. Shared by the proxy transport and the native direct client.
fn open_session<T: SyscallTransport>(
    rt: &Runtime<T>,
    manager: Capability,
) -> Result<(Capability, u64, Capability), i64> {
    let self_cap = rt.self_capability().map_err(|_| -13)?;
    let manager_cookie = rt.send_target_cookie(manager).map_err(|_| -13)?;
    let reply = rt.cap_derive(self_cap, TASK_SEND_DERIVE).map_err(|_| -13)?;
    let control = rt.cap_derive(self_cap, TASK_SEND).map_err(|_| -13)?;
    rt.send(
        TaskId::from_raw(manager_cookie as u32),
        manager,
        SERVICE_SESSION_REGISTER_TAG,
        &[reply, control],
    )
    .map_err(|_| -13)?;
    let store = accept_store(rt, manager_cookie)?;
    Ok((self_cap, store.0, store.1))
}

/// The manager announces the store route, then the store ACKs with the one
/// send capability whose target is its own live incarnation. Bounded nonblocking
/// wait so a dead manager/Store fails explicitly instead of blocking forever.
fn accept_store<T: SyscallTransport>(
    rt: &Runtime<T>,
    manager_cookie: u64,
) -> Result<(u64, Capability), i64> {
    let mut expected = 0u64;
    let mut spins = 0u32;
    loop {
        let message = match rt.try_receive() {
            Ok(Some(message)) => {
                spins = 0;
                message
            }
            Ok(None) => {
                spins = spins.wrapping_add(1);
                if spins.is_multiple_of(64)
                    && rt.task_cookie(TaskId::from_raw(manager_cookie as u32)).ok()
                        != Some(manager_cookie)
                {
                    return Err(-5);
                }
                if spins > 1_000_000 {
                    return Err(-11);
                }
                let _ = rt.yield_task();
                continue;
            }
            Err(_) => return Err(-5),
        };
        let cookie = sender_cookie(&message);
        let tag = message.payload & 0xffff_0000_0000_0000;
        if tag == SERVICE_SESSION_ROUTE_TAG && cookie == manager_cookie {
            expected = (message.payload & 0xff) | (((message.payload >> 8) & 0xffff_ffff) << 32);
            continue;
        }
        if tag == SERVICE_SESSION_ACK_TAG {
            let status = message.payload & 0xff;
            if cookie == manager_cookie && message.capabilities[0].is_none() && status != 0 {
                drop_caps(rt, &message);
                return Err(-(status as i64));
            }
            if let Some(cap) = message.capabilities[0] {
                let target = rt.send_target_cookie(cap).ok();
                if status == 0
                    && expected != 0
                    && target == Some(cookie)
                    && message.capabilities[1].is_none()
                {
                    return Ok((cookie, cap));
                }
                for cap in message.capabilities.iter().flatten() {
                    let _ = rt.cap_drop(*cap);
                }
                continue;
            }
        }
        drop_caps(rt, &message);
    }
}

impl<'a, T: SyscallTransport> Remote<'a, T> {
    /// Register a direct file session with the manager, then keep the store's
    /// send authority. Proxy registration for each application follows.
    pub fn connect(rt: &'a Runtime<T>, manager: Capability, policy: u8) -> Result<Self, i64> {
        Self::connect_mode(rt, manager, policy, false)
    }

    /// P3 version-2 pipeline: one control page plus `ASYNC_CREDITS` data pages
    /// per proxy slot, doorbell/COMPLETE ordering instead of v1 submit/reply.
    pub fn connect_v2(rt: &'a Runtime<T>, manager: Capability, policy: u8) -> Result<Self, i64> {
        Self::connect_mode(rt, manager, policy, true)
    }

    fn connect_mode(
        rt: &'a Runtime<T>,
        manager: Capability,
        policy: u8,
        v2: bool,
    ) -> Result<Self, i64> {
        let (self_cap, store_cookie, store_cap) = open_session(rt, manager)?;
        let manager_cookie = rt.send_target_cookie(manager).map_err(|_| -13)?;
        Ok(Self {
            rt,
            self_cap,
            manager: (manager_cookie, manager),
            store: Some((store_cookie, store_cap)),
            policy,
            pages: [None; prima_runtime::protocol::MAX_PROXIES],
            async_pages: [None; prima_runtime::protocol::MAX_PROXIES],
            generations: [0; prima_runtime::protocol::MAX_PROXIES],
            producers: [Producer::new(0); prima_runtime::protocol::MAX_PROXIES],
            completed: [0; prima_runtime::protocol::MAX_PROXIES],
            watermarks: [0; prima_runtime::protocol::MAX_PROXIES],
            v2,
            entries: [None; REMOTE_OWNERS],
        })
    }

    /// Ask the manager to bind a live application Task to this proxy. The
    /// application's own TaskSend is the only subject authority in the message.
    fn register_proxy(&mut self, app: Capability) -> Result<u8, i64> {
        let (store_cookie, _) = self.store.ok_or(-13)?;
        let (manager_cookie, manager) = self.manager;
        let policy = u64::from(self.policy);
        let self_cap = self.self_cap;
        let mut resends = STORE_REGISTER_RESENDS;
        send_proxy_register(self.rt, self_cap, manager, manager_cookie, policy, app)?;
        let mut budget = WaitBudget::new();
        loop {
            let message = match self.rt.try_receive() {
                Ok(Some(message)) => message,
                Ok(None) => {
                    match budget.on_empty(self.rt, || {
                        store_alive(self.rt, store_cookie) && store_alive(self.rt, manager_cookie)
                    }) {
                        Ok(()) => {}
                        Err(STORE_TIMEOUT) if resends > 0 => {
                            resends -= 1;
                            budget = WaitBudget::new();
                            send_proxy_register(
                                self.rt,
                                self_cap,
                                manager,
                                manager_cookie,
                                policy,
                                app,
                            )?;
                        }
                        Err(error) => return Err(error),
                    }
                    let _ = self.rt.yield_task();
                    continue;
                }
                Err(_) => return Err(-5),
            };
            if sender_cookie(&message) == manager_cookie
                && message.payload == SERVICE_SESSION_ACK_TAG | SERVICE_FILE_EACCES
            {
                drop_caps(self.rt, &message);
                return Err(-13);
            }
            if sender_cookie(&message) != store_cookie
                || message.payload & 0xffff_0000_0000_0000 != SERVICE_SESSION_ACK_TAG
            {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = message.payload & 0xff;
            let index = ((message.payload >> 8) & 0xff) as usize;
            drop_caps(self.rt, &message);
            if status != 0 || index >= prima_runtime::protocol::MAX_PROXIES {
                return Err(-13);
            }
            return Ok(index as u8);
        }
    }

    fn page_va(index: u8) -> u64 {
        REMOTE_PAGE_VA + u64::from(index) * PAGE_BYTES as u64
    }

    fn async_va(index: u8) -> u64 {
        REMOTE_ASYNC_VA + u64::from(index) * bulk::ASYNC_PAGES as u64 * PAGE_BYTES as u64
    }

    /// Re-read the Store-owned control `head` of the current session. A
    /// `COMPLETE` message alone is not proof: a replayed or duplicate old reply
    /// must not complete a request whose page the Store has not advanced.
    fn slot_head(&self, index: u8) -> Option<u64> {
        let mut bytes = [0u8; 8];
        self.rt
            .read_user_bytes(
                Self::async_va(index) + bulk::ASYNC_HEAD_OFFSET as u64,
                &mut bytes,
            )
            .ok()?;
        Some(u64::from_le_bytes(bytes))
    }

    /// Map the store-owned page. Its root capability never leaves the store.
    fn open_slot(&mut self, index: u8) -> Result<(), i64> {
        if self.v2 {
            return self.open_slot_v2(index);
        }
        let (store_cookie, store) = self.store.ok_or(-13)?;
        self.rt
            .send(
                TaskId::from_raw(store_cookie as u32),
                store,
                bulk::PROXY_OPEN | u64::from(index),
                &[],
            )
            .map_err(|_| -13)?;
        loop {
            let message = self.rt.receive().map_err(|_| -5)?;
            if sender_cookie(&message) != store_cookie
                || message.payload & 0xffff_0000_0000_0000 != bulk::OPEN_REPLY
            {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = (message.payload >> 32) & 0xffff;
            let Some(cap) = message.capabilities[0] else {
                drop_caps(self.rt, &message);
                if status != 0 {
                    return Err(-(status as i64));
                }
                continue;
            };
            for extra in message.capabilities[1..].iter().flatten() {
                let _ = self.rt.cap_drop(*extra);
            }
            if status != 0 {
                let _ = self.rt.cap_drop(cap);
                return Err(-(status as i64));
            }
            if self
                .rt
                .memseg_map(cap, self.self_cap, 0, Self::page_va(index), 1, SEGMENT_RW)
                .is_err()
            {
                let _ = self.rt.cap_drop(cap);
                return Err(-12);
            }
            self.pages[index as usize] = Some(cap);
            return Ok(());
        }
    }

    /// Best-effort raw session close without local page state, used only to
    /// retire a Store-side session whose OPEN reply was lost (next OPEN would
    /// otherwise return EAGAIN forever).
    fn raw_close_slot(&mut self, index: u8) -> Result<(), i64> {
        let (store_cookie, store) = self.store.ok_or(STORE_DEAD)?;
        let payload = (bulk::ASYNC_CLOSE + bulk::ASYNC_PROXY_OFFSET)
            | (u64::from(index) << bulk::PROXY_SLOT_SHIFT);
        send_store(self.rt, (store_cookie, store), payload, &[])?;
        loop {
            let message = receive_store(self.rt, store_cookie)?;
            if message.payload & 0xffff_0000_0000_0000 != bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET
            {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = message.payload & 0xff;
            drop_caps(self.rt, &message);
            return if status == 0 {
                Ok(())
            } else {
                Err(-(status as i64))
            };
        }
    }

    /// `ASYNC_OPEN_RECOVERY`: map the control page plus `ASYNC_CREDITS` data
    /// pages, adopt the Store-issued generation and parse the continuation
    /// watermark returned in the ACK payload. A recovery session is required
    /// for stable `ClientRequestId` accounting, query and confirmation.
    fn open_slot_v2(&mut self, index: u8) -> Result<(), i64> {
        let (store_cookie, store) = match self.store {
            Some(store) => store,
            None => return Err(STORE_DEAD),
        };
        let payload = (bulk::ASYNC_OPEN_RECOVERY + bulk::ASYNC_PROXY_OFFSET)
            | (u64::from(index) << bulk::PROXY_SLOT_SHIFT);
        let mut retried_after_close = false;
        let mut open_resends = STORE_OPEN_RESENDS;
        'open: loop {
            send_store(self.rt, (store_cookie, store), payload, &[])?;
            let message = loop {
                let message = match receive_store(self.rt, store_cookie) {
                    Ok(message) => message,
                    Err(STORE_TIMEOUT) if open_resends > 0 => {
                        // The reply may still be queued (the next wait consumes
                        // it) or a duplicate OPEN surfaces as EAGAIN, which the
                        // retire-and-retry path below resolves. A dead Store is
                        // reported as STORE_DEAD, not as a timeout.
                        open_resends -= 1;
                        retried_after_close = false;
                        continue 'open;
                    }
                    Err(error) => return Err(error),
                };
                if message.payload & 0xffff_0000_0000_0000
                    != bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET
                {
                    drop_caps(self.rt, &message);
                    continue;
                }
                break message;
            };
            let status = message.payload & 0xff;
            let slot = ((message.payload >> 8) & 0xff) as u8;
            let watermark = prima_runtime::recovery::decode_open_watermark(message.payload);
            let Some(cap) = message.capabilities[0] else {
                drop_caps(self.rt, &message);
                if status == 11 && !retried_after_close {
                    // A previous OPEN reply was lost; retire the active session
                    // and retry once instead of sticking on EAGAIN.
                    retried_after_close = true;
                    let _ = self.raw_close_slot(index);
                    continue;
                }
                return Err(if status != 0 { -(status as i64) } else { -5 });
            };
            for extra in message.capabilities[1..].iter().flatten() {
                let _ = self.rt.cap_drop(*extra);
            }
            if status != 0 || slot != index {
                let _ = self.rt.cap_drop(cap);
                if status == 11 && !retried_after_close {
                    retried_after_close = true;
                    let _ = self.raw_close_slot(index);
                    continue;
                }
                return Err(if status != 0 { -(status as i64) } else { -5 });
            }
            if self
                .rt
                .memseg_map(
                    cap,
                    self.self_cap,
                    0,
                    Self::async_va(index),
                    bulk::ASYNC_PAGES as u64,
                    SEGMENT_RW,
                )
                .is_err()
            {
                let _ = self.rt.cap_drop(cap);
                return Err(-12);
            }
            let mut header = [0u8; bulk::ASYNC_HEADER_BYTES];
            if self
                .rt
                .read_user_bytes(Self::async_va(index), &mut header)
                .is_err()
            {
                let _ = self.rt.memseg_unmap(
                    self.self_cap,
                    Self::async_va(index),
                    bulk::ASYNC_PAGES as u64,
                );
                let _ = self.rt.cap_drop(cap);
                return Err(-14);
            }
            let Ok(fields) = bulk::validate_async(&header) else {
                let _ = self.rt.memseg_unmap(
                    self.self_cap,
                    Self::async_va(index),
                    bulk::ASYNC_PAGES as u64,
                );
                let _ = self.rt.cap_drop(cap);
                return Err(-5);
            };
            self.async_pages[index as usize] = Some(cap);
            self.generations[index as usize] = fields.generation;
            self.producers[index as usize] = Producer::new(fields.generation);
            self.completed[index as usize] = 0;
            self.watermarks[index as usize] = if watermark == 0 { 1 } else { watermark };
            return Ok(());
        }
    }

    /// Consume ordinals up to `target` with invalid pages so the fresh session's
    /// head reaches `next_seq - 1` without reusing an already-admitted identity.
    /// Bounded by the actual skip span [`prima_runtime::recovery::MAX_RECOVERY_SKIP`];
    /// `target` below the local completed point never rewinds it.
    fn skip_to(&mut self, index: u8, target: u64) -> Result<(), i64> {
        let slot = index as usize;
        if target < self.completed[slot] {
            return Err(-22);
        }
        if target - self.completed[slot] > prima_runtime::recovery::MAX_RECOVERY_SKIP {
            return Err(-11);
        }
        let (store_cookie, store_cap) = self.store.ok_or(STORE_DEAD)?;
        let zero = [0u8; bulk::HEADER_BYTES];
        let base = Self::async_va(index);
        while self.completed[slot] < target {
            let start = self.completed[slot];
            if self.producers[slot].published() != start
                || self.producers[slot].completed() != start
            {
                return Err(-11);
            }
            let end = start.saturating_add(bulk::ASYNC_CREDITS as u64).min(target);
            for ordinal in start..end {
                let page = base + (1 + ordinal % bulk::ASYNC_CREDITS as u64) * PAGE_BYTES as u64;
                self.rt.write_user_bytes(page, &zero).map_err(|_| -14)?;
            }
            let tail = end;
            self.rt
                .write_user_bytes(base + bulk::ASYNC_TAIL_OFFSET as u64, &tail.to_le_bytes())
                .map_err(|_| -14)?;
            let generation = self.generations[slot];
            let payload = (bulk::ASYNC_DOORBELL + bulk::ASYNC_PROXY_OFFSET)
                | ((generation & bulk::ASYNC_GENERATION_MASK) << bulk::ASYNC_GENERATION_SHIFT)
                | (u64::from(index) << bulk::PROXY_SLOT_SHIFT)
                | u64::from(tail as u32);
            send_store(self.rt, (store_cookie, store_cap), payload, &[])?;
            if !self.producers[slot].commit_publish(tail) {
                return Err(-11);
            }
            let waited = loop {
                match receive_store(self.rt, store_cookie) {
                    Ok(message) => match message.payload & 0xffff_0000_0000_0000 {
                        tag if tag == bulk::ASYNC_COMPLETE + bulk::ASYNC_PROXY_OFFSET => {
                            let completed_slot = ((message.payload >> bulk::PROXY_SLOT_SHIFT)
                                & bulk::PROXY_SLOT_MASK)
                                as u8;
                            let head = message.payload as u32 as u64;
                            drop_caps(self.rt, &message);
                            let control_head = self.slot_head(index).unwrap_or(0);
                            if completed_slot == index && head >= tail && control_head >= tail {
                                break StoreWait::Complete;
                            }
                        }
                        tag if tag == bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET => {
                            let status = message.payload & 0xff;
                            drop_caps(self.rt, &message);
                            break StoreWait::Rejected(if status != 0 {
                                -(status as i64)
                            } else {
                                -5
                            });
                        }
                        _ => drop_caps(self.rt, &message),
                    },
                    Err(error) => break StoreWait::Unavailable(error),
                }
            };
            match waited {
                StoreWait::Complete => {
                    self.producers[slot].observe(tail).map_err(|_| -5)?;
                    self.completed[slot] = tail;
                }
                // The invalid skip pages have no side effects. A lost reply may
                // still have advanced the Store head, so adopt the announced tail
                // locally and surface the explicit timeout instead of reusing or
                // rewinding ordinals on the next chunk.
                StoreWait::Unavailable(error) if error != STORE_DEAD => {
                    let _ = self.producers[slot].observe(tail);
                    self.completed[slot] = tail;
                    return Err(error);
                }
                StoreWait::Unavailable(_) | StoreWait::Rejected(_) => {
                    // Rejected doorbell or dead Store: the tail was not published.
                    let _ = self.producers[slot].rollback_publish(start);
                    let error = match waited {
                        StoreWait::Rejected(error) | StoreWait::Unavailable(error) => error,
                        StoreWait::Complete => unreachable!(),
                    };
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Query one recorded request on the recovery session. Complete writes the
    /// recorded result page into data page 0; callers copy it themselves.
    fn query_slot(&mut self, index: u8, sequence: u64) -> Result<u64, i64> {
        let (store_cookie, store_cap) = self.store.ok_or(STORE_DEAD)?;
        let slot = index as usize;
        let payload = bulk::encode_async_query(slot, self.generations[slot], sequence as u32)
            + bulk::ASYNC_PROXY_OFFSET;
        send_store(self.rt, (store_cookie, store_cap), payload, &[])?;
        loop {
            let message = receive_store(self.rt, store_cookie)?;
            if message.payload & 0xffff_0000_0000_0000 != bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET
            {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = message.payload & 0xff;
            drop_caps(self.rt, &message);
            return if status <= bulk::QUERY_NOT_FOUND {
                Ok(status)
            } else {
                Err(-(status as i64))
            };
        }
    }

    /// Persist the client-confirmed watermark. Failure is ignored by callers
    /// after a successful batch; the next recovery watermark still covers it.
    fn confirm_slot(&mut self, index: u8, watermark: u64) -> Result<(), i64> {
        let (store_cookie, store_cap) = self.store.ok_or(STORE_DEAD)?;
        let slot = index as usize;
        let payload = bulk::encode_async_confirm(slot, self.generations[slot], watermark as u32)
            + bulk::ASYNC_PROXY_OFFSET;
        send_store(self.rt, (store_cookie, store_cap), payload, &[])?;
        loop {
            let message = receive_store(self.rt, store_cookie)?;
            if message.payload & 0xffff_0000_0000_0000 != bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET
            {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = message.payload & 0xff;
            drop_caps(self.rt, &message);
            return if status == 0 {
                Ok(())
            } else {
                Err(-(status as i64))
            };
        }
    }

    /// Drop every local token of the dead Store instance and rebuild the
    /// manager-issued session and proxy registrations for live applications.
    fn recover_store(&mut self) -> Result<(), i64> {
        for slot in 0..prima_runtime::protocol::MAX_PROXIES {
            if let Some(cap) = self.async_pages[slot].take() {
                let _ = self.rt.memseg_unmap(
                    self.self_cap,
                    Self::async_va(slot as u8),
                    bulk::ASYNC_PAGES as u64,
                );
                let _ = self.rt.cap_drop(cap);
            }
            self.generations[slot] = 0;
            self.producers[slot] = Producer::new(0);
            self.completed[slot] = 0;
            self.watermarks[slot] = 0;
        }
        if let Some((_, cap)) = self.store.take() {
            let _ = self.rt.cap_drop(cap);
        }
        let (self_cap, store_cookie, store_cap) = open_session(self.rt, self.manager.1)?;
        self.self_cap = self_cap;
        self.store = Some((store_cookie, store_cap));
        let old = self.entries;
        self.entries = [None; REMOTE_OWNERS];
        for entry in old.into_iter().flatten() {
            match self.register_proxy(entry.app) {
                Ok(slot) => {
                    if let Some(target) = self.entries.iter_mut().find(|e| e.is_none()) {
                        *target = Some(RemoteEntry {
                            owner: entry.owner,
                            slot,
                            app: entry.app,
                            next_seq: entry.next_seq,
                            ack_floor: entry.ack_floor,
                        });
                    }
                }
                // The application Task died while the Store was down.
                Err(-13) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Resolve a pending same-id request after reply loss, timeout, a Store
    /// rejection or Store replacement. Only a recorded `Complete` returns
    /// success; non-idempotent `Unknown` stays an explicit error and the
    /// sequence is never reused. Query failures never become replays.
    fn resolve_pending(
        &mut self,
        owner: u8,
        seq: u64,
        class: prima_runtime::recovery::EffectClass,
        page: &mut [u8; PAGE_BYTES],
    ) -> Result<(), i64> {
        use prima_runtime::recovery::{QueryResult, QueryTracker, RecoveryStep};
        let entry_index = self.entry_index(owner)?;
        let entry = self.entries[entry_index].unwrap();
        let slot = entry.slot;
        let index = slot as usize;
        if self.async_pages[index].is_none() {
            self.open_slot_v2(slot)?;
        }
        let mut tracker = QueryTracker::new(seq, true, class, entry.ack_floor);
        let mut status = match self.query_slot(slot, seq) {
            Ok(status) => status,
            Err(error) => {
                let _ = tracker.on_query_failure();
                if error == STORE_DEAD {
                    self.drop_slot_local(slot);
                    return Err(STORE_DEAD);
                }
                self.abandon_unresolved(owner, slot, seq)?;
                return Err(error);
            }
        };
        let step = loop {
            match status {
                s if s == bulk::QUERY_COMPLETE => {
                    self.mark_complete_state(slot, seq);
                    let data = Self::async_va(slot) + PAGE_BYTES as u64;
                    self.rt.read_user_bytes(data, page).map_err(|_| -14)?;
                    self.finish_success(owner, slot, seq)?;
                    return Ok(());
                }
                s if s == bulk::QUERY_IN_PROGRESS => {
                    match tracker.on_query(QueryResult::InProgress) {
                        RecoveryStep::PollAgain => {
                            let _ = self.rt.yield_task();
                            status = match self.query_slot(slot, seq) {
                                Ok(status) => status,
                                Err(error) => {
                                    let _ = tracker.on_query_failure();
                                    if error == STORE_DEAD {
                                        self.drop_slot_local(slot);
                                        return Err(STORE_DEAD);
                                    }
                                    self.abandon_unresolved(owner, slot, seq)?;
                                    return Err(error);
                                }
                            };
                        }
                        other => break other,
                    }
                }
                s if s == bulk::QUERY_UNKNOWN => {
                    break tracker.on_query(QueryResult::Unknown { status: None });
                }
                _ => break tracker.on_query(QueryResult::NotFound),
            }
        };
        match step {
            RecoveryStep::RetrySameId => self.retry_same_id(owner, seq, slot, status, page),
            RecoveryStep::Unknown
            | RecoveryStep::Abandon
            | RecoveryStep::PollAgain
            | RecoveryStep::ResendUnsent
            | RecoveryStep::ReturnExisting => {
                self.abandon_unresolved(owner, slot, seq)?;
                Err(-5)
            }
        }
    }

    /// Submit the same `ClientRequestId` at most once more after a bounded
    /// query. An idle live session consumed this ordinal already, so a fresh
    /// Store generation is opened; an in-progress batch merely needs its
    /// idempotent doorbell re-sent. Any failure after this point advances the
    /// sequence so the identity is never blindly reused.
    fn retry_same_id(
        &mut self,
        owner: u8,
        seq: u64,
        slot: u8,
        last_query: u64,
        page: &mut [u8; PAGE_BYTES],
    ) -> Result<(), i64> {
        let index = slot as usize;
        let ordinal = seq - 1;
        let in_progress = last_query == bulk::QUERY_IN_PROGRESS;
        if self.producers[index].published() == seq && !in_progress {
            match self.close_slot_v2(slot) {
                Ok(()) => {}
                Err(STORE_DEAD) => return Err(STORE_DEAD),
                Err(error) => {
                    self.abandon_unresolved(owner, slot, seq)?;
                    return Err(error);
                }
            }
            match self.open_slot_v2(slot) {
                Ok(()) => {}
                Err(STORE_DEAD) => return Err(STORE_DEAD),
                Err(error) => {
                    self.abandon_unresolved(owner, slot, seq)?;
                    return Err(error);
                }
            }
        }
        let target = match prima_runtime::recovery::recovery_skip_target(seq, self.completed[index])
        {
            Some(target) => target,
            None => {
                self.abandon_unresolved(owner, slot, seq)?;
                return Err(-11);
            }
        };
        if self.completed[index] < target {
            match self.skip_to(slot, target) {
                Ok(()) => {}
                Err(STORE_DEAD) => {
                    self.drop_slot_local(slot);
                    return Err(STORE_DEAD);
                }
                Err(error) => {
                    self.abandon_unresolved(owner, slot, seq)?;
                    return Err(error);
                }
            }
        }
        let published = self.producers[index].published();
        let announced = published == seq;
        if published != ordinal && !announced {
            self.abandon_unresolved(owner, slot, seq)?;
            return Err(-11);
        }
        let base = Self::async_va(slot);
        let data = base + (1 + ordinal % bulk::ASYNC_CREDITS as u64) * PAGE_BYTES as u64;
        page[8..16].copy_from_slice(&seq.to_le_bytes());
        if !announced {
            if self.rt.write_user_bytes(data, page).is_err() {
                self.abandon_unresolved(owner, slot, seq)?;
                return Err(-14);
            }
            if self
                .rt
                .write_user_bytes(base + bulk::ASYNC_TAIL_OFFSET as u64, &seq.to_le_bytes())
                .is_err()
            {
                self.abandon_unresolved(owner, slot, seq)?;
                return Err(-14);
            }
            if !self.producers[index].commit_publish(seq) {
                self.abandon_unresolved(owner, slot, seq)?;
                return Err(-11);
            }
        }
        let (store_cookie, store_cap) = match self.store {
            Some(store) => store,
            None => {
                self.drop_slot_local(slot);
                return Err(STORE_DEAD);
            }
        };
        let generation = self.generations[index];
        let payload = (bulk::ASYNC_DOORBELL + bulk::ASYNC_PROXY_OFFSET)
            | ((generation & bulk::ASYNC_GENERATION_MASK) << bulk::ASYNC_GENERATION_SHIFT)
            | (u64::from(slot) << bulk::PROXY_SLOT_SHIFT)
            | u64::from(seq as u32);
        if let Err(error) = send_store(self.rt, (store_cookie, store_cap), payload, &[]) {
            if !announced {
                let _ = self.producers[index].rollback_publish(ordinal);
            }
            if error == STORE_DEAD {
                self.drop_slot_local(slot);
                return Err(STORE_DEAD);
            }
            self.abandon_unresolved(owner, slot, seq)?;
            return Err(error);
        }
        let waited = loop {
            match receive_store(self.rt, store_cookie) {
                Ok(message) => match message.payload & 0xffff_0000_0000_0000 {
                    tag if tag == bulk::ASYNC_COMPLETE + bulk::ASYNC_PROXY_OFFSET => {
                        let completed_slot = ((message.payload >> bulk::PROXY_SLOT_SHIFT)
                            & bulk::PROXY_SLOT_MASK)
                            as u8;
                        let head = message.payload as u32 as u64;
                        drop_caps(self.rt, &message);
                        let control_head = self.slot_head(slot).unwrap_or(0);
                        if completed_slot == slot && head >= seq && control_head >= seq {
                            break StoreWait::Complete;
                        }
                    }
                    tag if tag == bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET => {
                        let status = message.payload & 0xff;
                        drop_caps(self.rt, &message);
                        break StoreWait::Rejected(if status != 0 { -(status as i64) } else { -5 });
                    }
                    _ => drop_caps(self.rt, &message),
                },
                Err(error) => break StoreWait::Unavailable(error),
            }
        };
        match waited {
            StoreWait::Complete => {
                self.producers[index].observe(seq).map_err(|_| -5)?;
                if self.completed[index] < seq {
                    self.completed[index] = seq;
                }
                self.rt.read_user_bytes(data, page).map_err(|_| -14)?;
                self.finish_success(owner, slot, seq)?;
                Ok(())
            }
            StoreWait::Unavailable(STORE_DEAD) => {
                self.drop_slot_local(slot);
                Err(STORE_DEAD)
            }
            StoreWait::Unavailable(error) | StoreWait::Rejected(error) => {
                self.abandon_unresolved(owner, slot, seq)?;
                Err(error)
            }
        }
    }

    /// Query proved a completion on a live session; adopt it into producer
    /// state when the local ordinal was already announced.
    fn mark_complete_state(&mut self, slot: u8, seq: u64) {
        let index = slot as usize;
        if self.producers[index].published() >= seq {
            if self.producers[index].completed() < seq {
                let _ = self.producers[index].adopt_completion(seq);
            }
            if self.completed[index] < seq {
                self.completed[index] = seq;
            }
        }
    }

    /// The sequence's outcome is unknown and it must never be reused. Advance
    /// `next_seq` past it and reconcile the local producer position if the
    /// ordinal had already been announced, so the following request publishes
    /// at the next ordinal instead of failing a sequence/ordinal check.
    fn abandon_unresolved(&mut self, owner: u8, slot: u8, seq: u64) -> Result<(), i64> {
        let index = slot as usize;
        if self.producers[index].published() >= seq {
            if self.producers[index].completed() < seq {
                let _ = self.producers[index].adopt_completion(seq);
            }
            if self.completed[index] < seq {
                self.completed[index] = seq;
            }
        }
        self.abandon_sequence(owner, seq)
    }

    fn finish_success(&mut self, owner: u8, slot: u8, seq: u64) -> Result<(), i64> {
        let entry_index = self.entry_index(owner)?;
        let watermark = self.watermarks[slot as usize];
        let next = prima_runtime::recovery::continue_sequence(seq.saturating_add(1), watermark);
        if let Some(entry) = self.entries[entry_index].as_mut() {
            entry.next_seq = next;
        }
        if self.confirm_slot(slot, next).is_ok()
            && let Some(entry) = self.entries[entry_index].as_mut()
        {
            entry.ack_floor = next;
        }
        Ok(())
    }

    fn abandon_sequence(&mut self, owner: u8, seq: u64) -> Result<(), i64> {
        let entry_index = self.entry_index(owner)?;
        let slot = self.entries[entry_index].unwrap().slot;
        let watermark = self.watermarks[slot as usize];
        let next = prima_runtime::recovery::continue_sequence(seq.saturating_add(1), watermark);
        if let Some(entry) = self.entries[entry_index].as_mut() {
            entry.next_seq = next;
        }
        Ok(())
    }

    fn entry_index(&self, owner: u8) -> Result<usize, i64> {
        self.entries
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.owner == owner))
            .ok_or(-9)
    }

    fn entry(&self, owner: u8) -> Result<RemoteEntry, i64> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.owner == owner)
            .copied()
            .ok_or(-9)
    }

    fn send_control(&mut self, payload: u64) -> Result<u64, i64> {
        self.send_control_caps(payload, &[])
    }

    fn send_control_caps(&mut self, payload: u64, caps: &[Capability]) -> Result<u64, i64> {
        let (store_cookie, store) = self.store.ok_or(STORE_DEAD)?;
        send_store(self.rt, (store_cookie, store), payload, caps)?;
        loop {
            let message = receive_store(self.rt, store_cookie)?;
            if message.payload & 0xffff_0000_0000_0000 != SERVICE_SESSION_FORK_ACK_TAG {
                drop_caps(self.rt, &message);
                continue;
            }
            drop_caps(self.rt, &message);
            return Ok(message.payload & 0xffff_ffff);
        }
    }

    /// Proxy slot bound to a local owner tag.
    pub fn slot(&self, owner: u8) -> Result<u8, i64> {
        self.entry(owner).map(|entry| entry.slot)
    }

    /// Send one raw proxy control frame and return the store status word.
    /// Only the negative matrix uses this: `PROXY_SUBMIT` replays and
    /// unregistered slots must be rejected by the store, not by the client.
    pub fn probe(&mut self, owner: u8, payload: u64) -> Result<u64, i64> {
        self.entry(owner)?;
        self.probe_unbound(payload)
    }

    /// Raw store round trip without a local slot binding: a revoked slot has
    /// no local entry to consult, so the rejection (EACCES for a removed
    /// proxy entry) must come from the Store itself.
    pub fn probe_unbound(&mut self, payload: u64) -> Result<u64, i64> {
        let (store_cookie, store) = self.store.ok_or(STORE_DEAD)?;
        send_store(self.rt, (store_cookie, store), payload, &[])?;
        loop {
            let message = receive_store(self.rt, store_cookie)?;
            if message.payload & 0xffff_0000_0000_0000 != bulk::COMPLETE {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = (message.payload >> 32) & 0xffff;
            drop_caps(self.rt, &message);
            return Ok(status);
        }
    }

    /// Require both denials from the authenticated Store, never the manager.
    #[cfg(feature = "abi-joint")]
    pub fn probe_store_denials(&self) -> Result<(), i64> {
        use prima_runtime::protocol::{JOINT_BAD_POLICY, JOINT_BAD_SUBJECT};
        let store = self.store.ok_or(-13)?.0;
        for flag in [JOINT_BAD_SUBJECT, JOINT_BAD_POLICY] {
            send_proxy_register(
                self.rt,
                self.self_cap,
                self.manager.1,
                self.manager.0,
                flag | u64::from(self.policy),
                self.self_cap,
            )?;
            let message = receive_store(self.rt, store)?;
            drop_caps(self.rt, &message);
            if message.payload != SERVICE_SESSION_ACK_TAG | flag | SERVICE_FILE_EACCES
                || message.capabilities != [None; 2]
            {
                return Err(-5);
            }
        }
        Ok(())
    }

    /// Hold an actual CLOSE batch, retire its channel first and keep the
    /// caller mapping live during the first attempt to reassign the page.
    #[cfg(feature = "abi-joint")]
    pub fn queued_close_probe(&mut self, owner: u8, fd: u8, seq: u64) -> Result<(), i64> {
        use prima_runtime::protocol::JOINT_HOLD;
        let index = self.slot(owner)?;
        let slot = u64::from(index);
        let store = self.store.ok_or(-13)?;
        let expect = |payload| -> Result<(), i64> {
            let msg = receive_store(self.rt, store.0)?;
            drop_caps(self.rt, &msg);
            if msg.payload == payload && msg.capabilities == [None; 2] {
                Ok(())
            } else {
                Err(-5)
            }
        };
        let mut page = [0; PAGE_BYTES];
        bulk::initialize(&mut page, seq, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::CLOSE,
                fd,
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        );
        let va = Self::page_va(index);
        self.rt.write_user_bytes(va, &page).map_err(|_| -14)?;
        send_store(self.rt, store, JOINT_HOLD | slot, &[])?;
        expect(JOINT_HOLD | slot)?;
        send_store(
            self.rt,
            store,
            bulk::PROXY_SUBMIT | (slot << bulk::PROXY_SLOT_SHIFT) | seq,
            &[],
        )?;
        expect(JOINT_HOLD | (1 << 32) | seq)?;
        send_store(self.rt, store, bulk::PROXY_CLOSE | slot, &[])?;
        expect(bulk::COMPLETE)?;
        expect(bulk::COMPLETE | (SERVICE_FILE_EACCES << 32) | seq)?;
        send_store(self.rt, store, bulk::PROXY_OPEN | slot, &[])?;
        expect(bulk::OPEN_REPLY | (prima_runtime::protocol::SERVICE_FILE_EAGAIN << 32))?;
        let mut retained = [0; PAGE_BYTES];
        self.rt
            .read_user_bytes(va, &mut retained)
            .map_err(|_| -14)?;
        if retained != page {
            return Err(-5);
        }
        let cap = self.pages[index as usize].take().ok_or(-9)?;
        self.rt.memseg_unmap(self.self_cap, va, 1).map_err(|_| -5)?;
        self.rt.cap_drop(cap).map_err(|_| -5)?;
        self.open_slot(index)
    }

    /// Voluntarily revoke this owner's proxy authorization: retire the slot at
    /// the Store (queued work is dropped, the OFD owner closes) and return the
    /// invalidation acknowledgment status. The local binding is deliberately
    /// retained: stale slot references after the revocation must be rejected by
    /// the Store itself, never silently absorbed by the client, and a fresh
    /// authorization must register a new owner tag instead of resurrecting the
    /// old slot reference.
    pub fn close_slot(&mut self, owner: u8) -> Result<u64, i64> {
        let slot = self.slot(owner)?;
        let status = self.send_control(SERVICE_SESSION_PROXY_CLOSE_TAG | u64::from(slot))?;
        // Release the retired control page locally so the Store's deferred
        // destroy can complete and a later OPEN of the freed slot succeeds.
        if let Some(cap) = self.pages[slot as usize].take() {
            let _ = self.rt.memseg_unmap(self.self_cap, Self::page_va(slot), 1);
            let _ = self.rt.cap_drop(cap);
        }
        // Closing may flush pending completions of the retired session; drain
        // them so a stale completion is never mistaken for the answer to a
        // later request on this task's message queue.
        while let Ok(Some(message)) = self.rt.try_receive() {
            drop_caps(self.rt, &message);
        }
        Ok(status)
    }

    /// Register a forked child against its published owner. The reservation was
    /// published on the parent's entry, so the store reuses the inherited OFDs.
    pub fn register_owner(&mut self, owner: u8, task: Capability) -> Result<(), i64> {
        let index = match self.register_proxy(task) {
            Ok(index) => index,
            Err(STORE_DEAD) => {
                self.recover_store()?;
                self.register_proxy(task)?
            }
            Err(error) => return Err(error),
        };
        let target = self
            .entries
            .iter_mut()
            .find(|entry| entry.is_none())
            .ok_or(-11)?;
        *target = Some(RemoteEntry {
            owner,
            slot: index,
            app: task,
            next_seq: 1,
            ack_floor: 0,
        });
        self.completed[index as usize] = 0;
        self.watermarks[index as usize] = 0;
        match self.open_slot(index) {
            Ok(()) => Ok(()),
            // Store died during registration: rebuild and lazily open later.
            Err(STORE_DEAD) => {
                self.recover_store()?;
                Ok(())
            }
            Err(error) => {
                if let Some((store_cookie, store)) = self.store {
                    let _ = self.rt.send(
                        TaskId::from_raw(store_cookie as u32),
                        store,
                        SERVICE_SESSION_PROXY_CLOSE_TAG | u64::from(index),
                        &[],
                    );
                }
                if let Some(entry) = self.entries.iter_mut().find(|entry| {
                    entry.is_some_and(|entry| entry.owner == owner && entry.slot == index)
                }) {
                    *entry = None;
                }
                Err(error)
            }
        }
    }
}

impl<'a, T: SyscallTransport> Remote<'a, T> {
    /// One v2 batch: publish the next absolute sequence's data page, doorbell,
    /// wait for the merged COMPLETE covering it, then read results back.
    ///
    /// The Store session is opened as a recovery session, so the sequence is a
    /// stable `ClientRequestId` continuation from the watermark. On reply loss
    /// or Store death the client re-registers with the manager and resolves the
    /// same sequence by query; only a recorded result or a same-id retry counts,
    /// and non-idempotent `Unknown` stays an explicit error.
    fn exchange_v2(&mut self, owner: u8, page: &mut [u8; PAGE_BYTES]) -> Result<(), i64> {
        let mut recovered = false;
        loop {
            let entry_index = self.entry_index(owner)?;
            let entry = self.entries[entry_index].unwrap();
            let slot = entry.slot;
            let index = slot as usize;
            if index >= prima_runtime::protocol::MAX_PROXIES {
                return Err(-9);
            }
            if self.async_pages[index].is_none() {
                match self.open_slot_v2(slot) {
                    Ok(()) => {}
                    Err(STORE_DEAD) if !recovered => {
                        recovered = true;
                        self.recover_store()?;
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }
            let seq = {
                let watermark = self.watermarks[index];
                let next = prima_runtime::recovery::continue_sequence(entry.next_seq, watermark);
                if next != entry.next_seq {
                    self.entries[entry_index].as_mut().unwrap().next_seq = next;
                }
                next
            };
            let target =
                match prima_runtime::recovery::recovery_skip_target(seq, self.completed[index]) {
                    Some(target) => target,
                    None => return Err(-11),
                };
            if self.completed[index] < target {
                match self.skip_to(slot, target) {
                    Ok(()) => {}
                    Err(STORE_DEAD) if !recovered => {
                        recovered = true;
                        self.recover_store()?;
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }
            page[8..16].copy_from_slice(&seq.to_le_bytes());
            let class = match prima_runtime::recovery::classify_request_page(page, seq) {
                Ok(class) => class,
                Err(_) => return Err(-22),
            };
            let ordinal = seq - 1;
            if self.producers[index].published() != ordinal
                || self.producers[index].completed() != ordinal
            {
                return Err(-11);
            }
            let base = Self::async_va(slot);
            let data = base + (1 + ordinal % bulk::ASYNC_CREDITS as u64) * PAGE_BYTES as u64;
            // Fill the data page and tail before announcing. A failure here leaves
            // the producer position untouched, so the retry prepares the same
            // ordinal instead of skipping or mismatching it.
            self.rt.write_user_bytes(data, page).map_err(|_| -14)?;
            self.rt
                .write_user_bytes(base + bulk::ASYNC_TAIL_OFFSET as u64, &seq.to_le_bytes())
                .map_err(|_| -14)?;
            let (store_cookie, store_cap) = match self.store {
                Some(store) => store,
                None => {
                    if recovered {
                        self.drop_slot_local(slot);
                        return Err(-13);
                    }
                    recovered = true;
                    self.recover_store()?;
                    continue;
                }
            };
            if !self.producers[index].commit_publish(seq) {
                return Err(-11);
            }
            let generation = self.generations[index];
            let payload = (bulk::ASYNC_DOORBELL + bulk::ASYNC_PROXY_OFFSET)
                | ((generation & bulk::ASYNC_GENERATION_MASK) << bulk::ASYNC_GENERATION_SHIFT)
                | (u64::from(slot) << bulk::PROXY_SLOT_SHIFT)
                | u64::from(seq as u32);
            if let Err(error) = send_store(self.rt, (store_cookie, store_cap), payload, &[]) {
                // Not accepted for delivery: undo the commit so the same ordinal
                // is prepared again.
                if !self.producers[index].rollback_publish(ordinal) {
                    return Err(-11);
                }
                if error == STORE_DEAD {
                    if !recovered {
                        self.recover_store()?;
                        self.resolve_pending(owner, seq, class, page)
                            .map_err(|error| if error == STORE_DEAD { -5 } else { error })?;
                        return Ok(());
                    }
                    self.drop_slot_local(slot);
                    return Err(-5);
                }
                return Err(error);
            }
            let outcome = loop {
                match receive_store(self.rt, store_cookie) {
                    Ok(message) => match message.payload & 0xffff_0000_0000_0000 {
                        tag if tag == bulk::ASYNC_COMPLETE + bulk::ASYNC_PROXY_OFFSET => {
                            let completed_slot = ((message.payload >> bulk::PROXY_SLOT_SHIFT)
                                & bulk::PROXY_SLOT_MASK)
                                as u8;
                            let head = message.payload as u32 as u64;
                            drop_caps(self.rt, &message);
                            let control_head = self.slot_head(slot).unwrap_or(0);
                            if completed_slot == slot && head >= seq && control_head >= seq {
                                break StoreWait::Complete;
                            }
                        }
                        tag if tag == bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET => {
                            let status = message.payload & 0xff;
                            drop_caps(self.rt, &message);
                            break StoreWait::Rejected(if status != 0 {
                                -(status as i64)
                            } else {
                                -5
                            });
                        }
                        _ => drop_caps(self.rt, &message),
                    },
                    Err(error) => break StoreWait::Unavailable(error),
                }
            };
            match outcome {
                StoreWait::Complete => {
                    self.producers[index].observe(seq).map_err(|_| -5)?;
                    if self.completed[index] < seq {
                        self.completed[index] = seq;
                    }
                    self.rt.read_user_bytes(data, page).map_err(|_| -14)?;
                    self.finish_success(owner, slot, seq)?;
                    return Ok(());
                }
                StoreWait::Unavailable(STORE_DEAD) => {
                    if !recovered {
                        self.recover_store()?;
                        self.resolve_pending(owner, seq, class, page)
                            .map_err(|error| if error == STORE_DEAD { -5 } else { error })?;
                        return Ok(());
                    }
                    self.drop_slot_local(slot);
                    return Err(-5);
                }
                StoreWait::Rejected(error) => {
                    // The Store explicitly refused the doorbell without accepting
                    // it; restore the ordinal so the next request still aligns.
                    if !self.producers[index].rollback_publish(ordinal) {
                        return Err(-11);
                    }
                    if error == -13 || error == -116 {
                        // Stale/revoked session: rebuild a recovery session lazily.
                        self.drop_slot_local(slot);
                    }
                    return Err(error);
                }
                StoreWait::Unavailable(_) => {
                    // Reply lost / timeout: the request may have been accepted.
                    // Resolve the same ClientRequestId by query, never by blindly
                    // publishing it again under a new sequence.
                    match self.resolve_pending(owner, seq, class, page) {
                        Ok(()) => return Ok(()),
                        Err(STORE_DEAD) if !recovered => {
                            self.recover_store()?;
                            self.resolve_pending(owner, seq, class, page)
                                .map_err(|error| if error == STORE_DEAD { -5 } else { error })?;
                            return Ok(());
                        }
                        Err(resolve_error) => {
                            return Err(if resolve_error == STORE_DEAD {
                                -5
                            } else {
                                resolve_error
                            });
                        }
                    }
                }
            }
        }
    }

    /// Close the v2 session of one proxy slot; the mapping and capability are
    /// released only after the Store accepts the close (or died with it).
    fn close_slot_v2(&mut self, index: u8) -> Result<(), i64> {
        if self.async_pages[index as usize].is_none() {
            return Ok(());
        }
        let Some((store_cookie, store)) = self.store else {
            self.drop_slot_local(index);
            return Ok(());
        };
        let payload = (bulk::ASYNC_CLOSE + bulk::ASYNC_PROXY_OFFSET)
            | (u64::from(index) << bulk::PROXY_SLOT_SHIFT);
        match send_store(self.rt, (store_cookie, store), payload, &[]) {
            Ok(()) => {
                loop {
                    match receive_store(self.rt, store_cookie) {
                        Ok(message) => {
                            if message.payload & 0xffff_0000_0000_0000
                                != bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET
                            {
                                drop_caps(self.rt, &message);
                                continue;
                            }
                            let status = message.payload & 0xff;
                            drop_caps(self.rt, &message);
                            if status != 0 {
                                return Err(-(status as i64));
                            }
                            break;
                        }
                        // The Store died: the session went with it.
                        Err(STORE_DEAD) => break,
                        Err(error) => return Err(error),
                    }
                }
            }
            Err(STORE_DEAD) => {}
            Err(error) => return Err(error),
        }
        self.drop_slot_local(index);
        Ok(())
    }

    fn drop_slot_local(&mut self, index: u8) {
        let slot = index as usize;
        if let Some(cap) = self.async_pages[slot].take() {
            let _ = self.rt.memseg_unmap(
                self.self_cap,
                Self::async_va(index),
                bulk::ASYNC_PAGES as u64,
            );
            let _ = self.rt.cap_drop(cap);
        }
        self.producers[slot] = Producer::new(0);
        self.generations[slot] = 0;
        self.completed[slot] = 0;
        self.watermarks[slot] = 0;
    }
}

impl<T: SyscallTransport> Store for Remote<'_, T> {
    fn exchange(
        &mut self,
        owner: u8,
        page: &mut [u8; PAGE_BYTES],
        sequence: u64,
    ) -> Result<(), i64> {
        let entry = self.entry(owner)?;
        if self.v2 {
            return self.exchange_v2(owner, page);
        }
        let va = Self::page_va(entry.slot);
        self.rt.write_user_bytes(va, page).map_err(|_| -14)?;
        let (store_cookie, store) = self.store.ok_or(-13)?;
        let payload =
            bulk::PROXY_SUBMIT | (u64::from(entry.slot) << bulk::PROXY_SLOT_SHIFT) | sequence;
        self.rt
            .send(TaskId::from_raw(store_cookie as u32), store, payload, &[])
            .map_err(|_| -13)?;
        loop {
            let message = self.rt.receive().map_err(|_| -5)?;
            if sender_cookie(&message) != store_cookie
                || message.payload & 0xffff_0000_0000_0000 != bulk::COMPLETE
            {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = (message.payload >> 32) & 0xffff;
            let echo = message.payload & 0xffff_ffff;
            drop_caps(self.rt, &message);
            if echo != sequence {
                return Err(-22);
            }
            if status != 0 {
                return Err(-(status as i64));
            }
            self.rt.read_user_bytes(va, page).map_err(|_| -14)?;
            return Ok(());
        }
    }

    fn reserve(&mut self, owner: u8) -> Result<u32, i64> {
        let entry = self.entry(owner)?;
        let payload = bulk::PROXY_RESERVE | (u64::from(entry.slot) << bulk::PROXY_SLOT_SHIFT);
        let key = self.send_control(payload)?;
        if key == 0 {
            return Err(-11);
        }
        Ok(key as u32)
    }

    fn publish(&mut self, owner: u8, key: u32, child: u64, task: Capability) -> Result<u8, i64> {
        let entry = self.entry(owner)?;
        let payload = bulk::PROXY_PUBLISH
            | (u64::from(entry.slot) << bulk::PROXY_SLOT_SHIFT)
            | ((child as u32 & 0xff) as u64) << bulk::PROXY_CHILD_SHIFT
            | u64::from(key);
        // The child TaskSend capability is the authenticated binding; the
        // reservation key alone never names an arbitrary task.
        let subject = self.rt.cap_derive(task, TASK_SEND).map_err(|_| -13)?;
        let reply = match self.send_control_caps(payload, &[subject]) {
            Ok(reply) => reply,
            Err(error) => {
                let _ = self.rt.cap_drop(subject);
                return Err(error);
            }
        };
        if reply & 0xff != 0 {
            return Err(-13);
        }
        Ok(((reply >> 8) & 0xff) as u8)
    }

    fn release(&mut self, owner: u8, key: u32) -> Result<(), i64> {
        let entry = self.entry(owner)?;
        let payload = bulk::PROXY_RELEASE
            | (u64::from(entry.slot) << bulk::PROXY_SLOT_SHIFT)
            | u64::from(key);
        if self.send_control(payload)? != 0 {
            return Err(-13);
        }
        Ok(())
    }

    fn close_owner(&mut self, owner: u8) -> Result<(), i64> {
        let entry = self.entry(owner)?;
        if self.v2 {
            // The v2 close drains the session first; exact fd cleanup is the
            // caller's CLOSE batches before this point.
            self.close_slot_v2(entry.slot)?;
        } else {
            let (store_cookie, store) = self.store.ok_or(-13)?;
            let _ = self.rt.send(
                TaskId::from_raw(store_cookie as u32),
                store,
                SERVICE_SESSION_PROXY_CLOSE_TAG | u64::from(entry.slot),
                &[],
            );
            loop {
                let message = self.rt.receive().map_err(|_| -5)?;
                if sender_cookie(&message) != store_cookie
                    || message.payload & 0xffff_0000_0000_0000 != SERVICE_SESSION_FORK_ACK_TAG
                {
                    drop_caps(self.rt, &message);
                    continue;
                }
                let status = message.payload & 0xff;
                drop_caps(self.rt, &message);
                if status != 0 {
                    return Err(-(status as i64));
                }
                if let Some(cap) = self.pages[entry.slot as usize].take() {
                    let _ = self
                        .rt
                        .memseg_unmap(self.self_cap, Self::page_va(entry.slot), 1);
                    let _ = self.rt.cap_drop(cap);
                }
                break;
            }
        }
        if let Some(index) = self
            .entries
            .iter()
            .position(|candidate| candidate.is_some_and(|e| e.owner == owner))
        {
            self.entries[index] = None;
        }
        Ok(())
    }

    fn reopen(&mut self, owner: u8) -> Result<(), i64> {
        if !self.v2 {
            return Ok(());
        }
        let entry = self.entry(owner)?;
        self.close_slot_v2(entry.slot)?;
        match self.open_slot_v2(entry.slot) {
            Ok(()) => Ok(()),
            // Store died during the exec fence: rebuild and open lazily on the
            // next batch, preserving the application's request sequence.
            Err(STORE_DEAD) => {
                self.recover_store()?;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn register_child(&mut self, owner: u8, task: Capability) -> Result<(), i64> {
        self.register_owner(owner, task)
    }
}

/// Fixed VA for the direct client's single batch page.
pub const DIRECT_PAGE_VA: u64 = 0x0000_0e00_0000_0000;

/// Plain direct-session client. Its batches name no proxy slot; the store binds
/// the owner from the registering Process. Kept as the legacy transport: P2b-5
/// moved the native scenario onto a policy view so private roots stay isolated.
pub struct Direct<'a, T: SyscallTransport> {
    rt: &'a Runtime<T>,
    self_cap: Capability,
    store: (u64, Capability),
    page: Capability,
    next: u64,
}

impl<'a, T: SyscallTransport> Direct<'a, T> {
    pub fn connect(rt: &'a Runtime<T>, manager: Capability) -> Result<Self, i64> {
        let (self_cap, store_cookie, store_cap) = open_session(rt, manager)?;
        rt.send(
            TaskId::from_raw(store_cookie as u32),
            store_cap,
            bulk::OPEN,
            &[],
        )
        .map_err(|_| -13)?;
        loop {
            let message = rt.receive().map_err(|_| -5)?;
            if sender_cookie(&message) != store_cookie
                || message.payload & 0xffff_0000_0000_0000 != bulk::OPEN_REPLY
            {
                drop_caps(rt, &message);
                continue;
            }
            let status = (message.payload >> 32) & 0xffff;
            let Some(page) = message.capabilities[0] else {
                drop_caps(rt, &message);
                continue;
            };
            let extra = message.capabilities[1];
            for cap in extra.iter() {
                let _ = rt.cap_drop(*cap);
            }
            if status != 0 {
                let _ = rt.cap_drop(page);
                return Err(-(status as i64));
            }
            if extra.is_some() {
                let _ = rt.cap_drop(page);
                return Err(-5);
            }
            if rt
                .memseg_map(page, self_cap, 0, DIRECT_PAGE_VA, 1, SEGMENT_RW)
                .is_err()
            {
                let _ = rt.cap_drop(page);
                return Err(-12);
            }
            return Ok(Self {
                rt,
                self_cap,
                store: (store_cookie, store_cap),
                page,
                next: message.payload as u32 as u64,
            });
        }
    }

    /// One batch, one COMPLETE. Output stays in the shared page for the caller.
    fn submit(&mut self, page: &mut [u8; PAGE_BYTES]) -> Result<(u32, u32), i64> {
        if self.next == 0 || self.next > bulk::MAX_SEQUENCE {
            return Err(-5);
        }
        let (store_cookie, store) = self.store;
        self.rt
            .write_user_bytes(DIRECT_PAGE_VA, page)
            .map_err(|_| -14)?;
        self.rt
            .send(
                TaskId::from_raw(store_cookie as u32),
                store,
                bulk::SUBMIT | self.next,
                &[],
            )
            .map_err(|_| -13)?;
        loop {
            let message = self.rt.receive().map_err(|_| -5)?;
            if sender_cookie(&message) != store_cookie
                || message.payload & 0xffff_0000_0000_0000 != bulk::COMPLETE
            {
                drop_caps(self.rt, &message);
                continue;
            }
            let status = (message.payload >> 32) & 0xffff;
            let echo = message.payload & 0xffff_ffff;
            drop_caps(self.rt, &message);
            if echo != self.next {
                return Err(-22);
            }
            if status != 0 {
                return Err(-(status as i64));
            }
            self.next += 1;
            self.rt
                .read_user_bytes(DIRECT_PAGE_VA, page)
                .map_err(|_| -14)?;
            let at = bulk::HEADER_BYTES;
            return Ok((
                u32::from_le_bytes(page[at + 24..at + 28].try_into().unwrap()),
                u32::from_le_bytes(page[at + 28..at + 32].try_into().unwrap()),
            ));
        }
    }

    pub fn open(&mut self, path: &[u8]) -> Result<u8, i64> {
        if path.is_empty() || path.len() > MAX_PATH {
            return Err(-36);
        }
        let sequence = self.next;
        let mut page = [0; PAGE_BYTES];
        bulk::initialize(&mut page, sequence, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::OPEN,
                fd: bulk::DIRFD_ROOT,
                length: path.len(),
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        );
        page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + path.len()].copy_from_slice(path);
        let (status, fd) = self.submit(&mut page)?;
        if status != 0 {
            return Err(-i64::from(status));
        }
        u8::try_from(fd).map_err(|_| -5)
    }

    pub fn read(&mut self, fd: u8, out: &mut [u8]) -> Result<usize, i64> {
        if out.is_empty() || out.len() > bulk::DATA_BYTES {
            return Err(-22);
        }
        let sequence = self.next;
        let mut page = [0; PAGE_BYTES];
        bulk::initialize(&mut page, sequence, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::READ,
                fd,
                length: out.len(),
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        );
        let (status, count) = self.submit(&mut page)?;
        if status != 0 {
            return Err(-i64::from(status));
        }
        let count = (count as usize).min(out.len());
        out[..count].copy_from_slice(&page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + count]);
        Ok(count)
    }

    pub fn shutdown(&mut self) {
        let (store_cookie, store) = self.store;
        let _ = self.rt.send(
            TaskId::from_raw(store_cookie as u32),
            store,
            bulk::CLOSE,
            &[],
        );
        let _ = self.rt.memseg_unmap(self.self_cap, DIRECT_PAGE_VA, 1);
        let _ = self.rt.cap_drop(self.page);
    }
}

#[cfg(feature = "local-store")]
fn prima_user_store_execute(
    files: &mut OpenFiles<SERVICE_FILE_HANDLES>,
    ram: &mut Ram,
    page: &mut [u8; PAGE_BYTES],
    sequence: u64,
) -> Result<(), bulk::Invalid> {
    prima_runtime::bulk_exec::execute(files, ram, View::ROOT, page, sequence, status)
}

#[cfg(feature = "local-store")]
static ROOTFS_SEED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rootfs.lz4"));
#[cfg(all(feature = "local-store", target_os = "none"))]
type LocalDisk = prima_redoxfs::memory::CompactDisk;
#[cfg(all(feature = "local-store", not(target_os = "none")))]
type LocalDisk = prima_redoxfs::memory::MemoryDisk<alloc::boxed::Box<[u8]>>;
#[cfg(feature = "local-store")]
type Ram = prima_redoxfs::RedoxBackend<LocalDisk>;

#[cfg(test)]
mod tests {
    use super::*;
    use prima_runtime::{bulk::DIRFD_ROOT, vfs};

    fn cap() -> Capability {
        Capability::from_raw((1 << 32) | 3).unwrap()
    }

    #[test]
    fn session_roundtrip_covers_open_write_read_stat_seek_dirents_and_close() {
        let mut store = Local::new().unwrap();
        let mut session = Session::new();
        let fd = session
            .open(&mut store, DIRFD_ROOT, b"/fixture.txt", 0)
            .unwrap();
        assert_eq!(fd, WIRE_FD_BASE);

        let stat = session.stat(&mut store, fd).unwrap();
        assert_eq!(
            u64::from_le_bytes(stat[8..16].try_into().unwrap()),
            b"hello from prima\n".len() as u64
        );
        assert_eq!(stat[4], vfs::NodeKind::File.as_raw());

        let mut out = [0; 32];
        let read = session.read(&mut store, fd, &mut out).unwrap();
        assert_eq!(&out[..read], b"hello from prima\n");

        assert_eq!(session.lseek(&mut store, fd, 0, 0), Ok(0));
        assert_eq!(session.read(&mut store, fd, &mut out[..5]), Ok(5));
        assert_eq!(&out[..5], b"hello");
        assert_eq!(session.close(&mut store, fd), Ok(()));
        assert_eq!(session.stat(&mut store, fd), Err(-9));

        // The fixture root is read-only; create one writable file to prove the
        // WRITE descriptor path and shared cursor.
        vfs::chmod(&mut store.ram, vfs::ROOT, b"/", 0o755).unwrap();
        let created = session
            .open(
                &mut store,
                DIRFD_ROOT,
                b"/new",
                bulk::OPEN_CREATE | bulk::ACCESS_READ_WRITE,
            )
            .unwrap();
        assert_eq!(session.write(&mut store, created, b"abc"), Ok(3));
        assert_eq!(session.lseek(&mut store, created, 0, 0), Ok(0));
        let mut written = [0; 3];
        assert_eq!(session.read(&mut store, created, &mut written), Ok(3));
        assert_eq!(&written, b"abc");
        assert_eq!(session.close(&mut store, created), Ok(()));
    }

    #[test]
    fn session_reports_store_errors_and_rewinds_partial_dirents() {
        let mut store = Local::new().unwrap();
        let mut session = Session::new();
        assert_eq!(
            session.open(&mut store, DIRFD_ROOT, b"/missing", 0),
            Err(-2)
        );
        let dir = session
            .open(&mut store, DIRFD_ROOT, b"/fixturedir", bulk::OPEN_DIRECTORY)
            .unwrap();
        let mut neutral = [0; bulk::DATA_BYTES];
        let read = session
            .getdents(&mut store, dir, &mut neutral[..24])
            .unwrap();
        assert!(read > 4 && read <= 24);
        assert_eq!(neutral[3], 1);
        assert_eq!(&neutral[4..5], b".");
        // A short budget rewinds the record the frontend did not emit.
        assert_eq!(session.lseek(&mut store, dir, -1, 1), Ok(read as u64 - 1));
        assert_eq!(session.close(&mut store, dir), Ok(()));
    }

    #[test]
    fn io_errors_keep_the_frozen_storage_errno() {
        assert_eq!(status(VfsError::Unformatted), 5);
        assert_eq!(status(VfsError::Io), 5);
    }

    #[test]
    fn transport_mismatched_sequence_is_rejected_before_file_effects() {
        let mut store = Local::new().unwrap();
        let mut page = [0; PAGE_BYTES];
        bulk::initialize(&mut page, 2, 1);
        bulk::encode_request(
            &mut page,
            0,
            Request {
                op: Request::OPEN,
                fd: DIRFD_ROOT,
                length: 1,
                data: bulk::DATA_OFFSET,
                ..Request::default()
            },
        );
        page[bulk::DATA_OFFSET] = b'/';
        assert_eq!(store.exchange(0, &mut page, 2), Err(-22));
        assert_eq!(store.files.len(), 0);
    }

    #[test]
    fn fork_inherits_the_shared_cursor_and_exit_closes_one_owner() {
        let mut store = Local::new().unwrap();
        let mut parent = Session::new();
        let fd = parent
            .open(&mut store, DIRFD_ROOT, b"/fixture.txt", 0)
            .unwrap();
        let mut out = [0; 5];
        assert_eq!(parent.read(&mut store, fd, &mut out), Ok(5));
        assert_eq!(&out, b"hello");

        let key = parent.reserve(&mut store).unwrap();
        let child_owner = parent
            .publish(&mut store, key, (2 << 32) | 3, cap())
            .unwrap();
        let mut child = Session::new();
        child.set_owner(child_owner);
        assert_eq!(child.read(&mut store, fd, &mut out), Ok(5));
        assert_eq!(&out, b" from");

        // The parent's exit releases its reference; the child keeps the OFD
        // and the shared cursor.
        parent.close_owner(&mut store).unwrap();
        assert_eq!(child.read(&mut store, fd, &mut out), Ok(5));
        assert_eq!(&out, b" prim");
        child.close_owner(&mut store).unwrap();

        // The freed owner slot is reusable for the next child.
        let key = parent.reserve(&mut store).unwrap();
        assert_eq!(
            parent.publish(&mut store, key, (3 << 32) | 4, cap()),
            Ok(child_owner)
        );
        // Republishing the same child is idempotent; other forms are rejected.
        assert_eq!(
            parent.publish(&mut store, key, (3 << 32) | 4, cap()),
            Ok(child_owner)
        );
        assert_eq!(
            parent.publish(&mut store, key, (4 << 32) | 5, cap()),
            Err(-13)
        );
        assert_eq!(parent.release(&mut store, key), Err(-13));
    }

    #[test]
    fn released_and_stale_reservations_cannot_publish() {
        let mut store = Local::new().unwrap();
        let mut session = Session::new();
        let key = session.reserve(&mut store).unwrap();
        assert_eq!(session.publish(&mut store, key, 0, cap()), Err(-13));
        assert_eq!(session.release(&mut store, key), Ok(()));
        assert_eq!(session.release(&mut store, key), Ok(()));
        assert_eq!(
            session.publish(&mut store, key, (2 << 32) | 3, cap()),
            Err(-13)
        );
        assert_eq!(session.close_owner(&mut store), Ok(()));
        assert!(session.reserve(&mut store).is_ok());
        assert_eq!(store.close_owner(31), Err(-13));
    }
}
