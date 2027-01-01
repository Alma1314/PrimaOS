//! P2b-4/P2b-5：原生/POSIX ABI 的代理场景应用。
//!
//! 本二进制由服务管理器在代理场景镜像里创建（manifest kind `NATIVE_APP`），
//! 经管理器签发的**原生策略视图**（`SERVICE_ROOT_NATIVE`：`/native` + `/shared`）
//! 读取 Store，把结果写到串口并向管理器报告完成。
//!
//! P2b-5 把它扩展成正反例矩阵：同一 `/shared` 资源两侧可读，私有根互不可见，
//! `..` 与绝对/相对符号链接都被夹在视图根内；伪造槽位与重放序号由 Store 拒绝。

#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![deny(unsafe_code)]

use prima_linux::linux_store::{Remote, Session};
use prima_runtime::{
    Capability, Message, Rights, Runtime, TaskId, X86_64Transport,
    bulk::{self, DIRFD_ROOT},
    protocol::{
        SERVICE_ABI_ISOLATION_TAG, SERVICE_FILE_EACCES, SERVICE_NAME_ABI_FAULT,
        SERVICE_NAME_ABI_QUOTA, SERVICE_NAME_ABI_REVOKE, SERVICE_PROXY_DONE_TAG,
        SERVICE_ROOT_LINUX, SERVICE_ROOT_NATIVE, SERVICE_SESSION_ACK_TAG,
        SERVICE_SESSION_PROXY_REGISTER_TAG, SERVICEMGR_ABI_RELEASE_TAG,
    },
};

type Native = Runtime<X86_64Transport>;

fn emit(rt: &Native, serial: Capability, bytes: &[u8]) {
    for byte in bytes {
        while rt.dev_ioport_in(serial, 0x3fd).unwrap() & 0x20 == 0 {
            core::hint::spin_loop();
        }
        rt.dev_ioport_out(serial, 0x3f8, *byte).unwrap();
    }
}

fn number(rt: &Native, serial: Capability, mut value: u64) {
    let mut digits = [0; 20];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    emit(rt, serial, &digits[start..]);
}

fn hex(rt: &Native, serial: Capability, bytes: &[u8]) {
    for byte in bytes {
        emit(
            rt,
            serial,
            &[
                b"0123456789abcdef"[(*byte >> 4) as usize],
                b"0123456789abcdef"[(*byte & 15) as usize],
            ],
        );
    }
}

/// Record one negative case: `expected` is the errno the store must return.
fn negative(
    rt: &Native,
    serial: Capability,
    case: &[u8],
    expected: i64,
    got: i64,
    failures: &mut u32,
) {
    let ok = got == -expected;
    emit(rt, serial, b"S7NEG|case=");
    emit(rt, serial, case);
    emit(rt, serial, b";errno=");
    number(rt, serial, expected as u64);
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!ok));
    emit(rt, serial, b"\n");
    if !ok {
        *failures += 1;
    }
}

const TASK_SEND: Rights = Rights::from_bits(1 << 5);

fn sender_cookie(message: &Message) -> u64 {
    message.sender.map_or(0, |task| {
        u64::from(task.as_raw()) | (u64::from(message.sender_generation) << 32)
    })
}

fn drop_caps(rt: &Native, message: &Message) {
    for cap in message.capabilities.into_iter().flatten() {
        let _ = rt.cap_drop(cap);
    }
}

fn wait_manager(rt: &Native, manager_cookie: u64, tag: u64) -> bool {
    loop {
        let Ok(message) = rt.receive() else {
            continue;
        };
        if sender_cookie(&message) == manager_cookie && message.payload >> 48 == tag >> 48 {
            drop_caps(rt, &message);
            return message.payload == tag | 1;
        }
        drop_caps(rt, &message);
    }
}

fn send_stage(
    rt: &Native,
    manager: Capability,
    manager_cookie: u64,
    stage: u64,
    ok: bool,
    reply: Option<Capability>,
) {
    let payload = SERVICE_ABI_ISOLATION_TAG | stage | (u64::from(ok) << 8);
    let _ = match reply {
        Some(cap) => rt.send(
            TaskId::from_raw(manager_cookie as u32),
            manager,
            payload,
            &[cap],
        ),
        None => rt.send(
            TaskId::from_raw(manager_cookie as u32),
            manager,
            payload,
            &[],
        ),
    };
}

// Use valid subject and reply capabilities so only the requested view is wrong.
fn denied_linux_view(
    rt: &Native,
    serial: Capability,
    manager: Capability,
    self_cap: Capability,
) -> bool {
    let (Ok(cookie), Ok(subject), Ok(reply)) = (
        rt.send_target_cookie(manager),
        rt.cap_derive(self_cap, TASK_SEND),
        rt.cap_derive(self_cap, TASK_SEND),
    ) else {
        return false;
    };
    if rt
        .send(
            TaskId::from_raw(cookie as u32),
            manager,
            SERVICE_SESSION_PROXY_REGISTER_TAG | u64::from(SERVICE_ROOT_LINUX),
            &[subject, reply],
        )
        .is_err()
    {
        return false;
    }
    let Ok(message) = rt.receive() else {
        return false;
    };
    drop_caps(rt, &message);
    let denied = sender_cookie(&message) == cookie
        && message.payload == SERVICE_SESSION_ACK_TAG | SERVICE_FILE_EACCES;
    if denied {
        emit(rt, serial, b"S7AUTH|caller=native;view=linux;errno=13\n");
    }
    denied
}

fn read_shared(session: &mut Session, remote: &mut Remote<'_, X86_64Transport>) -> bool {
    let mut note = [0u8; 16];
    let Ok(fd) = session.open(remote, DIRFD_ROOT, b"/shared/note", 0) else {
        return false;
    };
    let read = session.read(remote, fd, &mut note);
    session.close(remote, fd).is_ok()
        && read.is_ok_and(|count| note.get(..count) == Some(b"shared\n"))
}

fn connect_and_read(rt: &Native, serial: Capability, manager: Capability) -> Result<bool, i64> {
    let mut remote = Remote::connect(rt, manager, SERVICE_ROOT_NATIVE)?;
    let self_cap = rt.self_capability().map_err(|_| -13)?;
    if !denied_linux_view(rt, serial, manager, self_cap) {
        return Ok(false);
    }
    remote.register_owner(1, self_cap)?;
    let mut session = Session::new();
    session.set_owner(1);
    Ok((0..3).all(|_| read_shared(&mut session, &mut remote)))
}

/// 7-A quota isolation: fill this task's Store OFD owner quota (8 of the
/// global 9 slots) and hold it while the Linux side runs, then release and
/// verify an authorized shared-service read still succeeds.
fn quota_isolation(rt: &Native, serial: Capability, manager: Capability, manager_cookie: u64) -> ! {
    let self_cap = rt.self_capability().ok();
    let reply = self_cap.and_then(|cap| rt.cap_derive(cap, TASK_SEND).ok());
    let mut remote = Remote::connect(rt, manager, SERVICE_ROOT_NATIVE).ok();
    let mut session = Session::new();
    session.set_owner(1);
    let mut setup_ok = false;
    if let (Some(remote), Some(self_cap)) = (remote.as_mut(), self_cap)
        && denied_linux_view(rt, serial, manager, self_cap)
        && remote.register_owner(1, self_cap).is_ok()
    {
        setup_ok = true;
    }
    let mut fds = [0u8; 9];
    let fill = |session: &mut Session, remote: &mut Remote<'_, X86_64Transport>, fds: &mut [u8]| {
        for (index, slot) in fds.iter_mut().enumerate() {
            match session.open(remote, DIRFD_ROOT, b"/shared/note", 0) {
                Ok(fd) => *slot = fd,
                Err(error) => return (index, error),
            }
        }
        (fds.len(), 0)
    };
    let close_all =
        |session: &mut Session, remote: &mut Remote<'_, X86_64Transport>, fds: &[u8]| {
            let mut ok = true;
            for &fd in fds {
                ok &= session.close(remote, fd).is_ok();
            }
            ok
        };
    let (held, quota_err) = if setup_ok
        && let Some(remote) = remote.as_mut()
        && read_shared(&mut session, remote)
    {
        emit(rt, serial, b"S7QBASE|read=1;held=0\n");
        fill(&mut session, remote, &mut fds)
    } else {
        (0, 0)
    };
    let exhausted = setup_ok && held == 8 && quota_err == -24;
    emit(rt, serial, b"S7QEX|side=native;errno=");
    number(rt, serial, (-quota_err) as u64);
    emit(rt, serial, b";held=");
    number(rt, serial, held as u64);
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!exhausted));
    emit(rt, serial, b"\n");
    send_stage(rt, manager, manager_cookie, 1, exhausted, reply);
    let released = wait_manager(rt, manager_cookie, SERVICEMGR_ABI_RELEASE_TAG);
    let read_ok = released
        && remote.as_mut().is_some_and(|remote| {
            if !close_all(&mut session, remote, &fds[..held]) || !exhausted {
                return false;
            }
            let (again, error) = fill(&mut session, remote, &mut fds);
            if !close_all(&mut session, remote, &fds[..again]) || (again, error) != (8, -24) {
                return false;
            }
            emit(rt, serial, b"S7QBAL|refill=8;errno=24;held=0\n");
            read_shared(&mut session, remote)
        });
    let ok = setup_ok && exhausted && read_ok;
    emit(rt, serial, b"S7QOK|read=");
    number(rt, serial, u64::from(read_ok));
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!ok));
    emit(rt, serial, b"\n");
    #[cfg(feature = "abi-joint")]
    rt.dev_destroy(serial).unwrap();
    send_stage(rt, manager, manager_cookie, 2, ok, None);
    loop {
        let _ = rt.receive();
    }
}

/// 7-A fault isolation: wait for the manager to destroy the Linux side, then
/// prove this side still obtains its own Store view and reads `/shared`.
fn fault_isolation(rt: &Native, serial: Capability, manager: Capability, manager_cookie: u64) -> ! {
    let reply = rt
        .self_capability()
        .ok()
        .and_then(|cap| rt.cap_derive(cap, TASK_SEND).ok());
    send_stage(rt, manager, manager_cookie, 0x10, false, reply);
    let released = wait_manager(rt, manager_cookie, SERVICEMGR_ABI_RELEASE_TAG);
    // Linux may have died halfway through a serial diagnostic on another CPU.
    // Start a new line before the survivor emits its first authenticated result.
    if released {
        emit(rt, serial, b"\n");
    }
    let read_ok = released && connect_and_read(rt, serial, manager).unwrap_or(false);
    emit(rt, serial, b"S7FOK|side=native;reads=");
    number(rt, serial, 3 * u64::from(read_ok));
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!read_ok));
    emit(rt, serial, b"\n");
    send_stage(rt, manager, manager_cookie, 0x12, read_ok, None);
    loop {
        let _ = rt.receive();
    }
}

/// 7-A revoke isolation (bounded five-step step 3): hold eight OFDs of the
/// derived proxy authorization while the Linux side completes its reads, then
/// revoke it, require Store-side rejection of stale slot use after the
/// invalidation acknowledgment, verify the global refill, and re-authorize a
/// fresh owner tag that can still read the shared resource.
fn revoke_isolation(
    rt: &Native,
    serial: Capability,
    manager: Capability,
    manager_cookie: u64,
) -> ! {
    let self_cap = rt.self_capability().ok();
    let reply = self_cap.and_then(|cap| rt.cap_derive(cap, TASK_SEND).ok());
    let mut remote = Remote::connect(rt, manager, SERVICE_ROOT_NATIVE).ok();
    let mut session = Session::new();
    session.set_owner(1);
    let mut setup_ok = false;
    if let (Some(remote), Some(self_cap)) = (remote.as_mut(), self_cap)
        && denied_linux_view(rt, serial, manager, self_cap)
    {
        #[cfg(feature = "abi-joint")]
        {
            remote
                .probe_store_denials()
                .expect("Store authorization checks");
            emit(rt, serial, b"S7JAUTH|subject=13;policy=13;unchanged=1\n");
        }
        setup_ok = remote.register_owner(1, self_cap).is_ok();
    }
    let slot = remote
        .as_ref()
        .and_then(|remote| remote.slot(1).ok())
        .unwrap_or(u8::MAX);
    let base = setup_ok
        && remote
            .as_mut()
            .is_some_and(|remote| read_shared(&mut session, remote));
    emit(rt, serial, b"S7RBASE|slot=");
    number(rt, serial, u64::from(slot));
    emit(rt, serial, b";read=");
    number(rt, serial, u64::from(base));
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!base));
    emit(rt, serial, b"\n");
    #[cfg(feature = "abi-joint")]
    {
        let ready = self_cap.and_then(|cap| rt.cap_derive(cap, TASK_SEND).ok());
        send_stage(rt, manager, manager_cookie, 1, base, ready);
        if !wait_manager(rt, manager_cookie, prima_runtime::protocol::JOINT_BASE) {
            panic!("joint baseline failed");
        }
    }
    let mut fds = [0u8; 9];
    let fill = |session: &mut Session, remote: &mut Remote<'_, X86_64Transport>, fds: &mut [u8]| {
        for (index, slot) in fds.iter_mut().enumerate() {
            match session.open(remote, DIRFD_ROOT, b"/shared/note", 0) {
                Ok(fd) => *slot = fd,
                Err(error) => return (index, error),
            }
        }
        (fds.len(), 0)
    };
    let close_all =
        |session: &mut Session, remote: &mut Remote<'_, X86_64Transport>, fds: &[u8]| {
            let mut ok = true;
            for &fd in fds {
                ok &= session.close(remote, fd).is_ok();
            }
            ok
        };
    let (held, quota_err) = if base && let Some(remote) = remote.as_mut() {
        fill(&mut session, remote, &mut fds)
    } else {
        (0, 0)
    };
    let held_ok = base && held == 8 && quota_err == -24;
    emit(rt, serial, b"S7RHELD|side=native;errno=");
    number(rt, serial, (-quota_err) as u64);
    emit(rt, serial, b";held=");
    number(rt, serial, held as u64);
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!held_ok));
    emit(rt, serial, b"\n");
    // Stage 1: authorization held; the manager lets the Linux side run.
    send_stage(
        rt,
        manager,
        manager_cookie,
        if cfg!(feature = "abi-joint") { 3 } else { 1 },
        held_ok,
        reply,
    );
    let released = wait_manager(rt, manager_cookie, SERVICEMGR_ABI_RELEASE_TAG);
    #[cfg(feature = "abi-joint")]
    let released = released
        && held_ok
        && remote.as_mut().is_some_and(|r| {
            if r.queued_close_probe(1, fds[0], session.next()).is_err()
                || session.open(r, DIRFD_ROOT, b"/shared/note", 0) != Err(-24)
            {
                emit(rt, serial, b"S7ERR|stage=queued_close\n");
                return false;
            }
            emit(
                rt,
                serial,
                b"S7JQUEUE|queued=1;denied=13;mapped_busy=11;reopen=1;held=8\n",
            );
            true
        });
    // Revoke after the other domain's progress: the acknowledgment is the
    // invalidation confirmation. In-flight submission adjudication and
    // third-party revocation stay out of scope for this bounded probe.
    let ack = if released && let Some(remote) = remote.as_mut() {
        remote.close_slot(1).unwrap_or(u64::MAX)
    } else {
        u64::MAX
    };
    let revoked = released && slot != u8::MAX && ack == 0;
    emit(rt, serial, b"S7RREV|slot=");
    number(rt, serial, u64::from(slot));
    emit(rt, serial, b";ack=");
    number(rt, serial, ack);
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!revoked));
    emit(rt, serial, b"\n");
    // Stale slot use must be rejected by the Store itself (EACCES), even with
    // a sequence that would have been valid before the revocation. The
    // revocation released the owner the client record was bound to, so the
    // check runs over a freshly registered client session via an unbound raw
    // submit: no local entry may short-circuit the Store-side rejection.
    let mut revived = if revoked {
        Remote::connect(rt, manager, SERVICE_ROOT_NATIVE).ok()
    } else {
        None
    };
    let last = session.next().saturating_sub(1).max(1);
    let stale_got = if let Some(revived) = revived.as_mut() {
        match revived
            .probe_unbound(bulk::PROXY_SUBMIT | (u64::from(slot) << bulk::PROXY_SLOT_SHIFT) | last)
        {
            Ok(status) => status,
            Err(error) => 10_000u64 + (-(error)) as u64,
        }
    } else {
        0
    };
    let stale = revoked && stale_got == SERVICE_FILE_EACCES;
    emit(rt, serial, b"S7ROLD|errno=");
    number(rt, serial, SERVICE_FILE_EACCES);
    if !stale {
        emit(rt, serial, b";got=");
        number(rt, serial, stale_got);
    }
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!stale));
    emit(rt, serial, b"\n");
    // Fresh authorization under a new owner tag; the global refill proves the
    // revoked owner's handles were returned.
    let mut fresh = Session::new();
    fresh.set_owner(2);
    let reg_result = revived
        .as_mut()
        .filter(|_| revoked && stale)
        .and_then(|revived| self_cap.map(|cap| revived.register_owner(2, cap)));
    let reg_result = match reg_result {
        Some(result) => result,
        None => Err(0),
    };
    let reg_err = reg_result.as_ref().err().copied().unwrap_or(0);
    let reborn = reg_result.is_ok();
    let new_slot = revived
        .as_ref()
        .and_then(|revived| revived.slot(2).ok())
        .unwrap_or(u8::MAX);
    let (refill, refill_err) = if reborn && let Some(revived) = revived.as_mut() {
        fill(&mut fresh, revived, &mut fds)
    } else {
        (0, 0)
    };
    let mut closed_ok = false;
    if reborn
        && refill == 8
        && refill_err == -24
        && let Some(revived) = revived.as_mut()
    {
        closed_ok = close_all(&mut fresh, revived, &fds[..refill]);
    }
    let balanced = reborn && refill == 8 && refill_err == -24 && closed_ok;
    if balanced {
        emit(rt, serial, b"S7RBAL|refill=8;errno=24;held=0\n");
    } else {
        emit(rt, serial, b"S7RBAL|refill=");
        number(rt, serial, refill as u64);
        emit(rt, serial, b";errno=");
        number(rt, serial, (-refill_err) as u64);
        if !reborn {
            emit(rt, serial, b";reg=");
            number(rt, serial, (-reg_err) as u64);
        }
        emit(rt, serial, b";held=");
        number(rt, serial, refill as u64);
        emit(rt, serial, b"\n");
    }
    let renewed = balanced
        && revived
            .as_mut()
            .is_some_and(|revived| read_shared(&mut fresh, revived));
    emit(rt, serial, b"S7RNEW|slot=");
    number(rt, serial, u64::from(new_slot));
    emit(rt, serial, b";read=");
    number(rt, serial, u64::from(renewed));
    emit(rt, serial, b";status=");
    number(rt, serial, u64::from(!renewed));
    emit(rt, serial, b"\n");
    let ok = revoked && stale && renewed;
    #[cfg(feature = "abi-joint")]
    let ok = ok && revived.as_mut().is_some_and(|r| r.close_slot(2) == Ok(0));
    #[cfg(feature = "abi-joint")]
    rt.dev_destroy(serial).unwrap();
    send_stage(rt, manager, manager_cookie, 2, ok, None);
    loop {
        let _ = rt.receive();
    }
}

fn open_errno(session: &mut Session, remote: &mut Remote<'_, X86_64Transport>, path: &[u8]) -> i64 {
    match session.open(remote, DIRFD_ROOT, path, 0) {
        Ok(fd) => {
            let _ = session.close(remote, fd);
            0
        }
        Err(error) => error,
    }
}

#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub extern "C" fn _start(
    _self_cap: u64,
    send_cap_raw: u64,
    _initial_cap1: u64,
    name: u64,
    _peer: u64,
) -> ! {
    let rt = Runtime::x86_64();
    let serial = rt.dev_ioport_create(0x3f8, 8).unwrap();
    let manager = Capability::from_raw(send_cap_raw).expect("manager send capability");
    let manager_cookie = rt.send_target_cookie(manager).unwrap_or(0);
    if name == SERVICE_NAME_ABI_QUOTA {
        quota_isolation(&rt, serial, manager, manager_cookie);
    }
    if name == SERVICE_NAME_ABI_FAULT {
        fault_isolation(&rt, serial, manager, manager_cookie);
    }
    if name == SERVICE_NAME_ABI_REVOKE {
        revoke_isolation(&rt, serial, manager, manager_cookie);
    }
    let mut read = 0usize;
    let mut ok = false;
    let mut failures = 0u32;
    // The native scenario registers its own policy view: private `/native` plus
    // the explicit `/shared` mount. Data never comes from the service root.
    if let Ok(mut remote) = Remote::connect(&rt, manager, SERVICE_ROOT_NATIVE)
        && let Ok(self_cap) = rt.self_capability()
        && remote.register_owner(1, self_cap).is_ok()
    {
        let mut session = Session::new();
        session.set_owner(1);

        if let Ok(fd) = session.open(&mut remote, DIRFD_ROOT, b"/README", 0) {
            let mut bytes = [0u8; 32];
            if let Ok(count) = session.read(&mut remote, fd, &mut bytes) {
                read = count;
                ok = &bytes[..count] == b"prima rootfs\n";
                emit(&rt, serial, b"S7NA|abi=native;path=/README;hex=");
                hex(&rt, serial, &bytes[..count]);
            }
            let _ = session.close(&mut remote, fd);
        }
        emit(&rt, serial, b";read=");
        number(&rt, serial, read as u64);
        emit(&rt, serial, b";status=");
        number(&rt, serial, u64::from(!ok));
        emit(&rt, serial, b"\n");
        if !ok {
            failures += 1;
        }

        // Positive: the same `/shared` resource is explicitly mounted in both
        // policy views.
        let mut note = [0u8; 16];
        let shared_ok = session
            .open(&mut remote, DIRFD_ROOT, b"/shared/note", 0)
            .and_then(|fd| {
                let count = session.read(&mut remote, fd, &mut note)?;
                let _ = session.close(&mut remote, fd);
                Ok(count)
            })
            .is_ok_and(|count| &note[..count] == b"shared\n");
        emit(&rt, serial, b"S7NPOS|case=shared;hex=");
        hex(&rt, serial, &note[..if shared_ok { 7 } else { 0 }]);
        emit(&rt, serial, b";status=");
        number(&rt, serial, u64::from(!shared_ok));
        emit(&rt, serial, b"\n");
        if !shared_ok {
            failures += 1;
        }

        // Negative matrix: private root, `..` clamp, absolute/relative symlink
        // containment, guessed fd, replayed sequence and an unregistered slot.
        negative(
            &rt,
            serial,
            b"private",
            2,
            open_errno(&mut session, &mut remote, b"/linux/fixture.txt"),
            &mut failures,
        );
        negative(
            &rt,
            serial,
            b"dotdot",
            2,
            open_errno(&mut session, &mut remote, b"/../linux/fixture.txt"),
            &mut failures,
        );
        negative(
            &rt,
            serial,
            b"symlink",
            2,
            open_errno(&mut session, &mut remote, b"/shared/escape"),
            &mut failures,
        );
        negative(
            &rt,
            serial,
            b"symlinkup",
            2,
            open_errno(&mut session, &mut remote, b"/shared/up"),
            &mut failures,
        );
        let mut scratch = [0u8; 8];
        negative(
            &rt,
            serial,
            b"guessfd",
            9,
            session
                .read(&mut remote, 31, &mut scratch)
                .map_or_else(|error| error, |_| 0),
            &mut failures,
        );
        let last = session.next().saturating_sub(1);
        let slot = remote.slot(1).unwrap_or(0);
        let replayed = remote
            .probe(
                1,
                bulk::PROXY_SUBMIT | (u64::from(slot) << bulk::PROXY_SLOT_SHIFT) | last,
            )
            .map_or(0, |status| status as i64);
        negative(&rt, serial, b"replay", 22, -replayed, &mut failures);
        let foreign = (prima_user::proxy::MAX_PROXIES - 1) as u64;
        let status = remote
            .probe(
                1,
                bulk::PROXY_SUBMIT | (foreign << bulk::PROXY_SLOT_SHIFT) | 1,
            )
            .map_or(0, |status| status as i64);
        negative(&rt, serial, b"foreign", 13, -status, &mut failures);
    } else {
        failures += 1;
        emit(
            &rt,
            serial,
            b"S7NA|abi=native;path=/README;hex=;read=0;status=1\n",
        );
    }
    emit(&rt, serial, b"S7NEGDONE|fail=");
    number(&rt, serial, u64::from(failures));
    emit(&rt, serial, b"\n");
    let failed = !ok || failures != 0;
    if let Ok(cookie) = rt.send_target_cookie(manager) {
        let _ = rt.send(
            TaskId::from_raw(cookie as u32),
            manager,
            SERVICE_PROXY_DONE_TAG | u64::from(failed),
            &[],
        );
    }
    // Park on recv: a spinning task would starve lower-priority Ready tasks
    // (the scheduler is not preemptive here).
    loop {
        let _ = rt.receive();
    }
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
