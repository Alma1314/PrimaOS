//! Read-only calendar endpoint. Only the launching manager may query it.
#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![deny(unsafe_code)]
use prima_runtime::{
    Capability, Runtime, TaskId,
    time::{CALENDAR_QUERY, CALENDAR_UNSYNCED, calendar_reply},
};
#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub extern "C" fn _start(_: u64, send: u64, _image: u64, _name: u64, peer: u64) -> ! {
    let rt = Runtime::x86_64();
    let manager = TaskId::from_raw(peer as u32);
    let send = Capability::from_raw(send).unwrap();
    let parent = rt.send_target_cookie(send).unwrap();
    let me = rt.task_cookie(rt.task_id().unwrap()).unwrap();
    let mut clock = prima_user::calendar::Calendar::new(me, me);
    loop {
        let Ok(m) = rt.receive() else { continue };
        for c in m.capabilities.into_iter().flatten() {
            let _ = rt.cap_drop(c);
        }
        if m.sender != Some(manager)
            || (u64::from(manager.as_raw()) | (u64::from(m.sender_generation) << 32)) != parent
            || !matches!(
                m.payload,
                CALENDAR_QUERY | prima_runtime::time::BOOTTIME_QUERY
            )
        {
            continue;
        }
        if m.payload == prima_runtime::time::BOOTTIME_QUERY {
            let word = rt
                .physical_time_enable()
                .and_then(|_| clock.boot_time_ns(rt.mono_now_ns()?))
                .map(|span| span.0)
                .ok()
                .filter(|n| *n < (1 << 61))
                .map_or(CALENDAR_UNSYNCED, |n| (1 << 61) | n);
            let _ = rt.send(manager, send, word, &[]);
            continue;
        }
        let result = clock.initialize_rtc(&rt);
        #[cfg(feature = "network-time")]
        let result = result.and_then(|()| clock.sync_network(&rt));
        let word = result
            .and_then(|()| clock.read(rt.mono_now_ns()?))
            .and_then(|s| calendar_reply(s.time))
            .unwrap_or(CALENDAR_UNSYNCED);
        let _ = rt.send(manager, send, word, &[]);
    }
}
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
