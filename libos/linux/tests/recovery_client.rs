//! Host fault-injection harness for the default Rust Linux proxy client (`Remote` v2).
//!
//! The mock transport emulates the manager handshake and the Store v2 recovery
//! protocol over a real mapped async control/data page region (fixed VAs used by
//! `linux_store`). It records every executed `ClientRequestId` so tests can prove
//! that notification failure, reply loss, timeouts and unknown writes neither
//! desynchronise later ordinals nor repeat an accepted side effect.
//!
//! Scope: host simulation only. No QEMU/real kernel/store claims are made here.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use prima_linux::linux_store::{REMOTE_ASYNC_VA, Remote, Store};
use prima_runtime::bulk::{self, PAGE_BYTES, Request};
use prima_runtime::protocol::{
    MAX_PROXIES, SERVICE_FILE_EACCES, SERVICE_FILE_EBUSY, SERVICE_FILE_EINVAL, SERVICE_FILE_ESTALE,
    SERVICE_ROOT_LINUX, SERVICE_SESSION_ACK_TAG, SERVICE_SESSION_PROXY_REGISTER_TAG,
    SERVICE_SESSION_REGISTER_TAG, SERVICE_SESSION_ROUTE_TAG,
};
use prima_runtime::recovery::encode_open_watermark;
use prima_runtime::{Capability, Runtime, SyscallTransport, TransportError};

const SYS_TASK_ID: u64 = 7;
const SYS_YIELD: u64 = 8;
const SYS_CAP_DERIVE: u64 = 11;
const SYS_CAP_DROP: u64 = 12;
const SYS_MEMSEG_MAP: u64 = 14;
const SYS_MEMSEG_UNMAP: u64 = 15;
const SYS_SEND: u64 = 17;
const SYS_PROCESS_ID: u64 = 59;
const SYS_TASK_INFO: u64 = 63;
const SYS_TIME_ENABLE: u64 = 39;
const SYS_TIME_TICKS: u64 = 40;
const SYS_RECV_NONBLOCK: u64 = 101;

const ENOENT_RAW: u64 = 0xffff_ffff_ffff_fffe;
const EAGAIN_RAW: u64 = 0xffff_ffff_ffff_fff5;

const SELF_COOKIE: u64 = (3u64 << 32) | 0x44;
const MANAGER_COOKIE: u64 = (5u64 << 32) | 0x20;
const STORE_COOKIE: u64 = (2u64 << 32) | 0x30;
const APP_COOKIE: u64 = (7u64 << 32) | 0x55;
const SELF_CAP: u64 = (1u64 << 32) | 1;
const MANAGER_CAP: u64 = (1u64 << 32) | 2;
const APP_CAP: u64 = (1u64 << 32) | 3;

static SERIAL: Mutex<()> = Mutex::new(());
static MAPPED: OnceLock<()> = OnceLock::new();

unsafe extern "C" {
    fn mmap(addr: *mut u8, length: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
}

fn ensure_mapped() {
    MAPPED.get_or_init(|| {
        let len = MAX_PROXIES * bulk::ASYNC_PAGES * PAGE_BYTES;
        let prot = 0x1 | 0x2; // PROT_READ | PROT_WRITE
        let flags = 0x02 | 0x20 | 0x10; // MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED
        let ptr = unsafe { mmap(REMOTE_ASYNC_VA as *mut u8, len, prot, flags, -1, 0) };
        assert_ne!(
            ptr as usize,
            usize::MAX,
            "mmap fixed async region failed at {REMOTE_ASYNC_VA:#x}"
        );
    });
}

fn async_base(slot: usize) -> u64 {
    REMOTE_ASYNC_VA + slot as u64 * bulk::ASYNC_PAGES as u64 * PAGE_BYTES as u64
}

unsafe fn read_page(slot: usize, page_index: usize) -> [u8; PAGE_BYTES] {
    let mut page = [0u8; PAGE_BYTES];
    let src = unsafe { (async_base(slot) as *const u8).add(page_index * PAGE_BYTES) };
    unsafe { std::ptr::copy_nonoverlapping(src, page.as_mut_ptr(), PAGE_BYTES) };
    page
}

unsafe fn write_page(slot: usize, page_index: usize, page: &[u8; PAGE_BYTES]) {
    let dst = unsafe { (async_base(slot) as *mut u8).add(page_index * PAGE_BYTES) };
    unsafe { std::ptr::copy_nonoverlapping(page.as_ptr(), dst, PAGE_BYTES) };
}

unsafe fn write_at(addr: u64, bytes: &[u8]) {
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len()) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MockSession {
    generation: u64,
    published: u64,
    claimed: u64,
    head: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecordState {
    Complete,
    Unknown,
}

struct MockRecord {
    state: RecordState,
    page: Box<[u8; PAGE_BYTES]>,
}

#[derive(Default)]
struct Faults {
    /// Next N doorbell sends fail before delivery (queue-full style).
    fail_doorbell_sends: usize,
    /// Drop the next OPEN_RECOVERY reply after the Store opened the session.
    drop_next_open_reply: bool,
    /// Store is alive and receives/ignores everything without replying.
    silent_replies: bool,
    /// Drop the next merged COMPLETE after executing/advancing the session.
    drop_next_complete: bool,
    /// Drop the next query ACK (query itself times out).
    drop_next_query_reply: bool,
    /// Accept the next doorbell tail and stall without draining or replying.
    stall_next_doorbell: bool,
    /// Before executing the next doorbell, deliver a stale/OLD COMPLETE with
    /// this head for the same slot while the Store head does NOT advance and
    /// the batch is not executed yet. A client that trusts the message alone
    /// would falsely complete the request.
    stale_complete_before_execute: Option<u64>,
    /// Deliver the same COMPLETE twice for the next executed doorbell.
    duplicate_complete: bool,
    /// Hold the next PROXY_REGISTER reply for this many yields before
    /// delivering it (a stall longer than the client's tick deadline).
    stall_proxy_register_yields: u32,
    /// Never reply to PROXY_REGISTER forwards (persistent registration
    /// silence); the client must fail explicitly after its bounded budget.
    silent_proxy_register: bool,
    /// Sequences whose executed batch is recorded as Unknown (failure page).
    unknown_seqs: HashSet<u64>,
}

struct QueuedMessage {
    sender: u64,
    payload: u64,
    caps: Vec<u64>,
    id: u32,
}

struct MockState {
    queue: VecDeque<QueuedMessage>,
    next_id: u32,
    next_cap: u64,
    caps: HashMap<u64, u64>,
    ticks: u64,
    yield_step: u64,
    store_alive: bool,
    next_generation: [u64; MAX_PROXIES],
    sessions: [Option<MockSession>; MAX_PROXIES],
    records: HashMap<u64, MockRecord>,
    exec_counts: HashMap<u64, u32>,
    executed_order: Vec<u64>,
    open_watermark: u64,
    faults: Faults,
    /// Yields remaining before a stalled PROXY_REGISTER reply is delivered.
    pending_register_yields: u32,
    /// Number of PROXY_REGISTER forwards the mock manager processed.
    proxy_registers: usize,
}

impl MockState {
    fn new() -> Self {
        let mut caps = HashMap::new();
        caps.insert(SELF_CAP, SELF_COOKIE);
        caps.insert(MANAGER_CAP, MANAGER_COOKIE);
        caps.insert(APP_CAP, APP_COOKIE);
        Self {
            queue: VecDeque::new(),
            next_id: 1,
            next_cap: 10,
            caps,
            ticks: 0,
            yield_step: 8,
            store_alive: true,
            next_generation: [0; MAX_PROXIES],
            sessions: [None; MAX_PROXIES],
            records: HashMap::new(),
            exec_counts: HashMap::new(),
            executed_order: Vec::new(),
            open_watermark: 0,
            faults: Faults::default(),
            pending_register_yields: 0,
            proxy_registers: 0,
        }
    }

    fn alloc_cap(&mut self, target_cookie: u64) -> u64 {
        let raw = (1u64 << 32) | self.next_cap;
        self.next_cap += 1;
        self.caps.insert(raw, target_cookie);
        raw
    }

    fn enqueue(&mut self, sender: u64, payload: u64, caps: &[u64]) {
        let id = self.next_id;
        self.next_id += 1;
        self.queue.push_back(QueuedMessage {
            sender,
            payload,
            caps: caps.to_vec(),
            id,
        });
    }

    fn handle_manager_send(&mut self, payload: u64) {
        let tag = payload & 0xffff_0000_0000_0000;
        if tag == SERVICE_SESSION_REGISTER_TAG {
            // Manager route announcement, then Store ACK with a send cap to itself.
            self.enqueue(MANAGER_COOKIE, SERVICE_SESSION_ROUTE_TAG | 1, &[]);
            let store_send = self.alloc_cap(STORE_COOKIE);
            self.enqueue(STORE_COOKIE, SERVICE_SESSION_ACK_TAG, &[store_send]);
        } else if tag == SERVICE_SESSION_PROXY_REGISTER_TAG {
            self.proxy_registers += 1;
            if self.faults.silent_proxy_register {
                // Forwarded to the Store and never answered.
            } else if self.faults.stall_proxy_register_yields > 0 {
                self.pending_register_yields = self.faults.stall_proxy_register_yields;
                self.faults.stall_proxy_register_yields = 0;
            } else {
                self.enqueue(STORE_COOKIE, SERVICE_SESSION_ACK_TAG, &[]);
            }
        }
    }

    fn ack_payload(slot: usize, status: u64) -> u64 {
        (bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET) | ((slot as u64) << 8) | (status & 0xff)
    }

    fn fail_page(page: &mut [u8; PAGE_BYTES]) {
        for index in 0..bulk::MAX_OPS {
            bulk::complete(page, index, 11, 0);
        }
    }

    fn execute_ordinal(&mut self, slot: usize, ordinal: u64) {
        let seq = ordinal + 1;
        let page_index = 1 + (ordinal % bulk::ASYNC_CREDITS as u64) as usize;
        let page = unsafe { read_page(slot, page_index) };
        let mut result = page;
        if bulk::validate_version_2(&page, seq).is_ok() {
            if let Some(record) = self.records.get(&seq) {
                result.copy_from_slice(&record.page[..]);
                if record.state == RecordState::Unknown {
                    Self::fail_page(&mut result);
                }
            } else {
                let unknown = self.faults.unknown_seqs.contains(&seq);
                for index in 0..bulk::MAX_OPS {
                    bulk::complete(&mut result, index, if unknown { 11 } else { 0 }, 0);
                }
                let state = if unknown {
                    RecordState::Unknown
                } else {
                    RecordState::Complete
                };
                self.records.insert(
                    seq,
                    MockRecord {
                        state,
                        page: Box::new(result),
                    },
                );
                *self.exec_counts.entry(seq).or_insert(0) += 1;
                self.executed_order.push(seq);
            }
        } else {
            // Invalid/gap-fill pages are consumed without recording a request.
            Self::fail_page(&mut result);
        }
        unsafe { write_page(slot, page_index, &result) };
    }

    fn handle_store_send(&mut self, payload: u64) {
        let tag = payload & 0xffff_0000_0000_0000;
        let slot = ((payload >> bulk::PROXY_SLOT_SHIFT) & bulk::PROXY_SLOT_MASK) as usize;
        if slot >= MAX_PROXIES {
            return;
        }
        if tag == bulk::ASYNC_OPEN_RECOVERY + bulk::ASYNC_PROXY_OFFSET {
            if self.sessions[slot].is_some() {
                // An active session must be closed before a new generation opens.
                self.enqueue(STORE_COOKIE, Self::ack_payload(slot, 11), &[]);
                return;
            }
            let generation = self.next_generation[slot] + 1;
            self.next_generation[slot] = generation;
            let mut header = [0u8; bulk::ASYNC_HEADER_BYTES];
            bulk::initialize_async(&mut header, generation);
            unsafe { write_at(async_base(slot), &header) };
            unsafe { write_page(slot, 1, &[0u8; PAGE_BYTES]) };
            self.sessions[slot] = Some(MockSession {
                generation,
                published: 0,
                claimed: 0,
                head: 0,
            });
            if self.faults.drop_next_open_reply {
                self.faults.drop_next_open_reply = false;
                return;
            }
            let view_cap = self.alloc_cap(STORE_COOKIE);
            let ack = (bulk::ASYNC_ACK + bulk::ASYNC_PROXY_OFFSET)
                | ((slot as u64) << 8)
                | encode_open_watermark(self.open_watermark);
            self.enqueue(STORE_COOKIE, ack, &[view_cap]);
            return;
        }
        if self.faults.silent_replies {
            return;
        }
        if tag == bulk::ASYNC_DOORBELL + bulk::ASYNC_PROXY_OFFSET {
            let generation =
                (payload >> bulk::ASYNC_GENERATION_SHIFT) & bulk::ASYNC_GENERATION_MASK;
            let tail = payload & 0xffff_ffff;
            let Some(session) = self.sessions[slot] else {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_EACCES),
                    &[],
                );
                return;
            };
            if session.generation & bulk::ASYNC_GENERATION_MASK != generation {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_ESTALE),
                    &[],
                );
                return;
            }
            if tail < session.published {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_EACCES),
                    &[],
                );
                return;
            }
            if tail.saturating_sub(session.head) > bulk::ASYNC_CREDITS as u64 {
                self.enqueue(STORE_COOKIE, Self::ack_payload(slot, 11), &[]);
                return;
            }
            self.sessions[slot].as_mut().unwrap().published = tail;
            if let Some(stale_head) = self.faults.stale_complete_before_execute.take() {
                let complete = (bulk::ASYNC_COMPLETE + bulk::ASYNC_PROXY_OFFSET)
                    | ((slot as u64) << bulk::PROXY_SLOT_SHIFT)
                    | (stale_head & 0xffff_ffff);
                self.enqueue(STORE_COOKIE, complete, &[]);
                return;
            }
            if self.faults.stall_next_doorbell {
                self.faults.stall_next_doorbell = false;
                return;
            }
            let mut ordinal = self.sessions[slot].unwrap().claimed;
            while ordinal < tail {
                self.execute_ordinal(slot, ordinal);
                ordinal += 1;
            }
            {
                let session = self.sessions[slot].as_mut().unwrap();
                session.claimed = ordinal;
                session.head = ordinal;
            }
            unsafe {
                write_at(
                    async_base(slot) + bulk::ASYNC_HEAD_OFFSET as u64,
                    &ordinal.to_le_bytes(),
                );
            }
            if self.faults.drop_next_complete {
                self.faults.drop_next_complete = false;
                return;
            }
            let complete = (bulk::ASYNC_COMPLETE + bulk::ASYNC_PROXY_OFFSET)
                | ((slot as u64) << bulk::PROXY_SLOT_SHIFT)
                | u64::from(ordinal as u32);
            self.enqueue(STORE_COOKIE, complete, &[]);
            if self.faults.duplicate_complete {
                self.faults.duplicate_complete = false;
                self.enqueue(STORE_COOKIE, complete, &[]);
            }
            return;
        }
        if tag == bulk::ASYNC_QUERY + bulk::ASYNC_PROXY_OFFSET {
            if self.faults.drop_next_query_reply {
                self.faults.drop_next_query_reply = false;
                return;
            }
            let generation =
                (payload >> bulk::ASYNC_GENERATION_SHIFT) & bulk::ASYNC_GENERATION_MASK;
            let seq = payload & 0xffff_ffff;
            let Some(session) = self.sessions[slot] else {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_EACCES),
                    &[],
                );
                return;
            };
            if session.generation & bulk::ASYNC_GENERATION_MASK != generation {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_ESTALE),
                    &[],
                );
                return;
            }
            if session.published != session.head {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, bulk::QUERY_IN_PROGRESS),
                    &[],
                );
                return;
            }
            match self.records.get(&seq) {
                Some(record) if record.state == RecordState::Complete => {
                    let page = *record.page;
                    unsafe { write_page(slot, 1, &page) };
                    self.enqueue(
                        STORE_COOKIE,
                        Self::ack_payload(slot, bulk::QUERY_COMPLETE),
                        &[],
                    );
                }
                Some(_) => {
                    self.enqueue(
                        STORE_COOKIE,
                        Self::ack_payload(slot, bulk::QUERY_UNKNOWN),
                        &[],
                    );
                }
                None => {
                    self.enqueue(
                        STORE_COOKIE,
                        Self::ack_payload(slot, bulk::QUERY_NOT_FOUND),
                        &[],
                    );
                }
            }
            return;
        }
        if tag == bulk::ASYNC_CONFIRM + bulk::ASYNC_PROXY_OFFSET {
            let generation =
                (payload >> bulk::ASYNC_GENERATION_SHIFT) & bulk::ASYNC_GENERATION_MASK;
            let Some(session) = self.sessions[slot] else {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_EACCES),
                    &[],
                );
                return;
            };
            if session.generation & bulk::ASYNC_GENERATION_MASK != generation {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_ESTALE),
                    &[],
                );
                return;
            }
            self.enqueue(STORE_COOKIE, Self::ack_payload(slot, 0), &[]);
            return;
        }
        if tag == bulk::ASYNC_CLOSE + bulk::ASYNC_PROXY_OFFSET {
            let Some(session) = self.sessions[slot] else {
                self.enqueue(STORE_COOKIE, Self::ack_payload(slot, 0), &[]);
                return;
            };
            if session.published != session.head {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_EBUSY),
                    &[],
                );
                return;
            }
            if (payload >> bulk::PROXY_SLOT_SHIFT) & bulk::PROXY_SLOT_MASK != slot as u64 {
                self.enqueue(
                    STORE_COOKIE,
                    Self::ack_payload(slot, SERVICE_FILE_EINVAL),
                    &[],
                );
                return;
            }
            self.sessions[slot] = None;
            self.enqueue(STORE_COOKIE, Self::ack_payload(slot, 0), &[]);
        }
    }

    fn handle_send(&mut self, receiver: u32, payload: u64, caps: &[u64]) -> u64 {
        if receiver == MANAGER_COOKIE as u32 {
            self.handle_manager_send(payload);
            return 0;
        }
        if receiver == STORE_COOKIE as u32 {
            let tag = payload & 0xffff_0000_0000_0000;
            if tag == bulk::ASYNC_DOORBELL + bulk::ASYNC_PROXY_OFFSET
                && self.faults.fail_doorbell_sends > 0
            {
                self.faults.fail_doorbell_sends -= 1;
                return EAGAIN_RAW;
            }
            let _ = caps;
            self.handle_store_send(payload);
            return 0;
        }
        ENOENT_RAW
    }
}

struct MockTransport {
    state: Rc<RefCell<MockState>>,
}

impl SyscallTransport for MockTransport {
    fn invoke(&self, number: u64, args: [u64; 6]) -> core::result::Result<u64, TransportError> {
        let mut state = self.state.borrow_mut();
        let raw = match number {
            SYS_SEND => {
                let count = args[3] as usize;
                if count > 2 {
                    return Ok(EINVAL_RAW);
                }
                let caps: Vec<u64> = args[4..4 + count].to_vec();
                state.handle_send(args[0] as u32, args[2], &caps)
            }
            SYS_RECV_NONBLOCK => {
                let Some(message) = state.queue.pop_front() else {
                    return Ok(EAGAIN_RAW);
                };
                let out = args[0] as *mut u64;
                let cap0 = message.caps.first().copied().unwrap_or(0);
                let cap1 = message.caps.get(1).copied().unwrap_or(0);
                let words = [
                    cap0,
                    cap1,
                    message.caps.len() as u64,
                    message.sender,
                    u64::from(message.id),
                ];
                for (index, word) in words.into_iter().enumerate() {
                    unsafe { out.add(index).write_volatile(word) };
                }
                message.payload
            }
            SYS_CAP_DERIVE => {
                let parent = args[0];
                let target = state.caps.get(&parent).copied().unwrap_or(SELF_COOKIE);
                state.alloc_cap(target)
            }
            SYS_CAP_DROP | SYS_MEMSEG_MAP | SYS_MEMSEG_UNMAP | SYS_TIME_ENABLE => 0,
            SYS_YIELD => {
                state.ticks += state.yield_step;
                if state.pending_register_yields > 0 {
                    state.pending_register_yields -= 1;
                    if state.pending_register_yields == 0 {
                        state.enqueue(STORE_COOKIE, SERVICE_SESSION_ACK_TAG, &[]);
                    }
                }
                0
            }
            SYS_TIME_TICKS => state.ticks,
            SYS_TASK_ID => SELF_COOKIE as u32 as u64,
            SYS_PROCESS_ID => SELF_COOKIE as u32 as u64,
            SYS_TASK_INFO => match args[0] {
                1 => {
                    let task = args[1] as u32;
                    if task == STORE_COOKIE as u32 && state.store_alive {
                        STORE_COOKIE
                    } else if task == MANAGER_COOKIE as u32 {
                        MANAGER_COOKIE
                    } else if task == APP_COOKIE as u32 {
                        APP_COOKIE
                    } else if task == SELF_COOKIE as u32 {
                        SELF_COOKIE
                    } else {
                        ENOENT_RAW
                    }
                }
                4 => state.caps.get(&args[1]).copied().unwrap_or(0),
                5 => SELF_CAP,
                9 => 0,
                _ => 0,
            },
            _ => panic!("mock transport: unexpected syscall {number}"),
        };
        Ok(raw)
    }
}

const EINVAL_RAW: u64 = 0xffff_ffff_ffff_ffea;

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ensure_mapped();
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn request_page(seq: u64, op: u8) -> [u8; PAGE_BYTES] {
    let mut page = [0u8; PAGE_BYTES];
    bulk::initialize(&mut page, seq, 1);
    let request = match op {
        Request::WRITE => Request {
            op: Request::WRITE,
            fd: 3,
            length: 4,
            data: bulk::DATA_OFFSET,
            ..Request::default()
        },
        _ => Request {
            op: Request::READ,
            fd: 3,
            length: 8,
            data: bulk::DATA_OFFSET,
            ..Request::default()
        },
    };
    bulk::encode_request(&mut page, 0, request);
    if op == Request::WRITE {
        page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + 4].copy_from_slice(b"abcd");
    }
    page
}

fn completion_status(page: &[u8; PAGE_BYTES]) -> u32 {
    let at = bulk::HEADER_BYTES;
    u32::from_le_bytes(page[at + 24..at + 28].try_into().unwrap())
}

macro_rules! connect {
    ($state:expr, $rt:ident, $remote:ident) => {
        let $rt = Runtime::new(MockTransport {
            state: $state.clone(),
        });
        let manager = Capability::from_raw(MANAGER_CAP).unwrap();
        let app = Capability::from_raw(APP_CAP).unwrap();
        let mut $remote = Remote::connect_v2(&$rt, manager, SERVICE_ROOT_LINUX).unwrap();
        $remote.register_owner(1, app).unwrap();
    };
}

#[test]
fn normal_batches_continue_past_the_absolute_skip_bound_on_real_remote() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    for seq in 1..=1100u64 {
        let mut page = request_page(seq, Request::READ);
        remote.exchange(1, &mut page, seq).unwrap();
        assert_eq!(completion_status(&page), 0);
    }
    let state = state.borrow();
    assert_eq!(state.exec_counts.len(), 1100);
    assert_eq!(state.exec_counts.get(&1026), Some(&1));
    assert_eq!(state.exec_counts.get(&1100), Some(&1));
    assert_eq!(state.executed_order.len(), 1100);
}

#[test]
fn notification_failure_does_not_desync_the_next_request() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    state.borrow_mut().faults.fail_doorbell_sends = 1;
    let mut page = request_page(1, Request::WRITE);
    assert!(remote.exchange(1, &mut page, 1).is_err());
    assert!(!state.borrow().exec_counts.contains_key(&1));
    // The same syscall/sequence retries cleanly and executes exactly once.
    let mut page = request_page(1, Request::WRITE);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(completion_status(&page), 0);
    let mut page = request_page(2, Request::WRITE);
    remote.exchange(1, &mut page, 2).unwrap();
    let state = state.borrow();
    assert_eq!(state.exec_counts.get(&1), Some(&1));
    assert_eq!(state.exec_counts.get(&2), Some(&1));
    assert_eq!(state.executed_order, vec![1, 2]);
}

#[test]
fn reply_loss_is_resolved_by_query_without_repeating_the_effect() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    state.borrow_mut().faults.drop_next_complete = true;
    let mut page = request_page(1, Request::WRITE);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(completion_status(&page), 0);
    let state = state.borrow();
    assert_eq!(state.exec_counts.get(&1), Some(&1));
    assert_eq!(state.executed_order, vec![1]);
}

#[test]
fn stalled_reply_uses_bounded_in_progress_polls_and_one_same_id_retry() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    state.borrow_mut().faults.stall_next_doorbell = true;
    let mut page = request_page(1, Request::WRITE);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(completion_status(&page), 0);
    let state = state.borrow();
    assert_eq!(state.exec_counts.get(&1), Some(&1));
    assert_eq!(state.executed_order, vec![1]);
}

#[test]
fn stalled_registration_reply_is_recovered_by_a_bounded_re_register() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    let _rt = Runtime::new(MockTransport {
        state: state.clone(),
    });
    let manager = Capability::from_raw(MANAGER_CAP).unwrap();
    let app = Capability::from_raw(APP_CAP).unwrap();
    let mut remote = Remote::connect_v2(&_rt, manager, SERVICE_ROOT_LINUX).unwrap();
    // Hold the first PROXY_REGISTER reply past the client's tick deadline: the
    // budget starts at the first 32-spin boundary, so the deadline fires at
    // spin 64 (64 * yield_step 8 = 512 ticks against the 200-tick budget
    // measured from that boundary). An 80-yield stall models a manager/Store
    // round-trip that outlives the budget under host oversubscription.
    state.borrow_mut().faults.stall_proxy_register_yields = 80;
    // Registration must recover via the bounded re-register instead of failing
    // the whole session (the historical dual-core entry.rs:329 panic).
    remote.register_owner(1, app).unwrap();
    assert_eq!(state.borrow().proxy_registers, 2);
}

#[test]
fn delayed_registration_reply_is_consumed_after_a_re_register() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    let _rt = Runtime::new(MockTransport {
        state: state.clone(),
    });
    let manager = Capability::from_raw(MANAGER_CAP).unwrap();
    let app = Capability::from_raw(APP_CAP).unwrap();
    let mut remote = Remote::connect_v2(&_rt, manager, SERVICE_ROOT_LINUX).unwrap();
    // Extremely long stall: the reply only arrives long after the client
    // already re-registered and converged on the fresh reply. The late reply
    // must not desynchronise the session (it is consumed and dropped later).
    state.borrow_mut().faults.stall_proxy_register_yields = 400;
    remote.register_owner(1, app).unwrap();
    assert_eq!(state.borrow().proxy_registers, 2);
}

#[test]
fn persistent_registration_silence_still_fails_after_the_bounded_budget() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    let _rt = Runtime::new(MockTransport {
        state: state.clone(),
    });
    let manager = Capability::from_raw(MANAGER_CAP).unwrap();
    let app = Capability::from_raw(APP_CAP).unwrap();
    let mut remote = Remote::connect_v2(&_rt, manager, SERVICE_ROOT_LINUX).unwrap();
    state.borrow_mut().faults.silent_proxy_register = true;
    // A persistently silent (but alive) pair must still fail explicitly with
    // ETIMEDOUT once the bounded re-register budget is exhausted.
    assert_eq!(remote.register_owner(1, app), Err(-110));
    assert_eq!(state.borrow().proxy_registers, 3);
}

#[test]
fn live_silent_store_times_out_with_an_explicit_error_and_next_request_progresses() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    let start_ticks = state.borrow().ticks;
    state.borrow_mut().faults.silent_replies = true;
    let mut page = request_page(1, Request::WRITE);
    let error = remote.exchange(1, &mut page, 1).unwrap_err();
    assert_eq!(error, -110, "timeout must be explicit ETIMEDOUT");
    let elapsed = state.borrow().ticks.saturating_sub(start_ticks);
    assert!(
        elapsed < 2_000,
        "single receive/wait deadline must bound the silent Store wait, elapsed ticks={elapsed}"
    );
    assert!(state.borrow().store_alive);
    // The tick-timed query also timed out; the sequence was abandoned (never
    // replayed as a new request). Once the Store answers again, the next
    // request advances and the old page executes at most once.
    state.borrow_mut().faults.silent_replies = false;
    let mut page = request_page(1, Request::READ);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(completion_status(&page), 0);
    let mut page = request_page(2, Request::READ);
    remote.exchange(1, &mut page, 2).unwrap();
    let state = state.borrow();
    assert!(state.exec_counts.get(&1).copied().unwrap_or(0) <= 1);
    assert_eq!(state.exec_counts.get(&2), Some(&1));
    assert_eq!(state.exec_counts.get(&3), Some(&1));
}

#[test]
fn unknown_write_is_not_replayed_and_next_request_progresses() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    {
        let mut s = state.borrow_mut();
        s.faults.unknown_seqs.insert(1);
        s.faults.drop_next_complete = true;
    }
    let mut page = request_page(1, Request::WRITE);
    assert_eq!(remote.exchange(1, &mut page, 1), Err(-5));
    assert_eq!(state.borrow().exec_counts.get(&1), Some(&1));
    // Next syscall keeps its old sequence locally; Remote already advanced the
    // stable identity past the unknown write, so it executes as sequence 2.
    let mut page = request_page(1, Request::READ);
    remote.exchange(1, &mut page, 1).unwrap();
    let mut page = request_page(2, Request::READ);
    remote.exchange(1, &mut page, 2).unwrap();
    let state = state.borrow();
    assert_eq!(state.exec_counts.get(&1), Some(&1));
    assert_eq!(state.exec_counts.get(&2), Some(&1));
    assert_eq!(state.exec_counts.get(&3), Some(&1));
    assert_eq!(state.executed_order, vec![1, 2, 3]);
}

#[test]
fn unknown_read_retries_the_same_id_once_without_repeating_the_effect() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    {
        let mut s = state.borrow_mut();
        s.faults.unknown_seqs.insert(1);
        s.faults.drop_next_complete = true;
    }
    let mut page = request_page(1, Request::READ);
    remote.exchange(1, &mut page, 1).unwrap();
    // The duplicate Unknown retry reports the recorded failure page, never a
    // second execution.
    assert_ne!(completion_status(&page), 0);
    assert_eq!(state.borrow().exec_counts.get(&1), Some(&1));
    assert_eq!(state.borrow().executed_order, vec![1]);
    let mut page = request_page(2, Request::READ);
    remote.exchange(1, &mut page, 2).unwrap();
    assert_eq!(state.borrow().exec_counts.get(&2), Some(&1));
}

#[test]
fn query_timeout_is_explicit_without_replay_and_next_request_progresses() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    {
        let mut s = state.borrow_mut();
        s.faults.drop_next_complete = true;
        s.faults.drop_next_query_reply = true;
    }
    let mut page = request_page(1, Request::WRITE);
    assert_eq!(remote.exchange(1, &mut page, 1), Err(-110));
    assert_eq!(state.borrow().exec_counts.get(&1), Some(&1));
    assert_eq!(state.borrow().executed_order, vec![1]);
    let mut page = request_page(1, Request::READ);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(state.borrow().exec_counts.get(&1), Some(&1));
    assert_eq!(state.borrow().exec_counts.get(&2), Some(&1));
    assert_eq!(state.borrow().executed_order, vec![1, 2]);
}

#[test]
fn lost_open_reply_is_recovered_in_place_and_the_next_request_progresses() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    state.borrow_mut().faults.drop_next_open_reply = true;
    // Exec fence reopen closes the old session, then the new OPEN reply is lost.
    // The bounded re-open consumes the still-active Store session: the duplicate
    // OPEN returns EAGAIN, the retire-and-retry path opens a fresh generation,
    // and the fence resolves in place instead of surfacing a timeout.
    remote.reopen(1).unwrap();
    let mut page = request_page(1, Request::WRITE);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(completion_status(&page), 0);
    assert_eq!(state.borrow().exec_counts.get(&1), Some(&1));
}

#[test]
fn oversized_skip_is_refused_on_real_remote_without_executing_or_rewinding() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    state.borrow_mut().open_watermark = 5_000;
    connect!(state, _rt, remote);
    let mut page = request_page(1, Request::READ);
    assert_eq!(remote.exchange(1, &mut page, 1), Err(-11));
    let mut page = request_page(1, Request::READ);
    assert_eq!(remote.exchange(1, &mut page, 1), Err(-11));
    let state = state.borrow();
    assert!(state.exec_counts.is_empty());
    assert!(state.executed_order.is_empty());
}

#[test]
fn replayed_old_completion_cannot_complete_an_unexecuted_request() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    // A stale COMPLETE with head == the requested sequence arrives before the
    // Store executed the batch and while the control head is still 0.
    state.borrow_mut().faults.stale_complete_before_execute = Some(1);
    let mut page = request_page(1, Request::WRITE);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(completion_status(&page), 0);
    let state = state.borrow();
    assert_eq!(
        state.exec_counts.get(&1),
        Some(&1),
        "the stale reply must be ignored until the real execution occurs"
    );
    assert_eq!(state.executed_order, vec![1]);
}

#[test]
fn duplicate_completion_reply_does_not_repeat_or_perturb_the_next_request() {
    let _guard = serial();
    let state = Rc::new(RefCell::new(MockState::new()));
    connect!(state, _rt, remote);
    state.borrow_mut().faults.duplicate_complete = true;
    let mut page = request_page(1, Request::WRITE);
    remote.exchange(1, &mut page, 1).unwrap();
    assert_eq!(completion_status(&page), 0);
    // The duplicate stays queued; the next request must consume it without
    // completing on it and still execute exactly once.
    let mut page = request_page(2, Request::WRITE);
    remote.exchange(1, &mut page, 2).unwrap();
    assert_eq!(completion_status(&page), 0);
    let state = state.borrow();
    assert_eq!(state.exec_counts.get(&1), Some(&1));
    assert_eq!(state.exec_counts.get(&2), Some(&1));
    assert_eq!(state.executed_order, vec![1, 2]);
}
