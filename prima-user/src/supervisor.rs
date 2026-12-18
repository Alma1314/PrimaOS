//! DG-5-4b-1：最小外部监督者任务。
//!
//! 由 `init` 在服务管理器之前创建，只持启动管理器所需的凭据与只读服务映像段。
//! 本入口从服务映像目录解析管理器 ELF 入口，创建并映射管理器栈，随后把管理器的
//! `HELLO` 与收尾消息转发给 `init`；不信任任何服务名或请求级恢复决策。

#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![deny(unsafe_code)]

#[cfg(target_os = "none")]
use core::panic::PanicInfo;
use prima_runtime::{
    Capability, Rights, Runtime, SyscallTransport, TaskId, TaskSpec,
    protocol::{
        ELF_ENTRY_OFFSET, ENDPOINT_CODE_PROBE_VA, ENDPOINT_CODE_VA, ENDPOINT_STACK_VA,
        SERVICE_IMAGE_DIR_HEADER, SERVICE_IMAGE_ENTRY_LEN, SERVICE_IMAGE_KIND_SERVICEMGR,
        SERVICE_IMAGE_MAGIC, SERVICEMGR_HELLO_TAG,
    },
};

const FRAME_SIZE: u64 = 0x1000;
const STACK_PAGES: u64 = 8;
const MAX_IMAGE_ENTRIES: u64 = 16;
const RW: Rights = Rights::from_bits((1 << 1) | (1 << 2));
const R_ONLY: Rights = Rights::from_bits(1 << 1);
const TASK_SEND_RIGHTS: Rights = Rights::from_bits(1 << 5);
const TASK_DERIVE_SEND_RIGHTS: Rights = Rights::from_bits((1 << 0) | (1 << 5));
/// 服务映像段供 manager 读目录并派生端点令牌所需的最小权限。
const IMAGE_TASK_RIGHTS: Rights = Rights::from_bits((1 << 0) | (1 << 1) | (1 << 3));
const NS_RESOLVE_RIGHTS: Rights = Rights::from_bits(1 << 8);
const SERVICEMGR_WAKE_TAG: u64 = 0x5E57_0000_0000_0000;
const SERVICEMGR_SEG_TAG: u64 = 0x5E58_0000_0000_0000;
const SERVICEMGR_FINISH_TAG: u64 = 0x5E59_0000_0000_0000;

#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub extern "C" fn _start(
    self_cap_raw: u64,
    init_cap_raw: u64,
    image_cap_raw: u64,
    _name_raw: u64,
    peer_raw: u64,
) -> ! {
    let runtime = Runtime::x86_64();
    let (Ok(self_cap), Ok(init_cap), Ok(image_cap)) = (
        Capability::from_raw(self_cap_raw),
        Capability::from_raw(init_cap_raw),
        Capability::from_raw(image_cap_raw),
    ) else {
        idle();
    };
    let init_id = TaskId::from_raw(peer_raw as u32);
    let self_id = runtime.task_id().map_or(0, |task| task.as_raw() as u64);
    let Some(manager_cap) = spawn_manager(&runtime, self_cap, image_cap) else {
        idle();
    };
    let Ok(manager_cookie) = runtime.send_target_cookie(manager_cap) else {
        idle();
    };
    let manager_id = TaskId::from_raw(manager_cookie as u32);
    let timed = runtime.physical_time_enable().is_ok();
    let mut announced = false;
    loop {
        loop {
            match runtime.try_receive() {
                Ok(Some(message)) => relay(
                    &runtime,
                    &mut announced,
                    init_id,
                    init_cap,
                    self_id,
                    manager_cap,
                    message,
                ),
                Ok(None) => break,
                Err(_) => idle(),
            }
        }
        if !manager_alive(&runtime, manager_id, manager_cookie) {
            // 复用 FINISH 帧格式（init 只看高 16 位）；低 48 位携带死亡检测标记与监督者 id。
            let payload = SERVICEMGR_FINISH_TAG | (0xDEADu64 << 32) | ((self_id & 0xff) << 8);
            let _ = runtime.send(init_id, init_cap, payload, &[]);
            loop {
                let _ = runtime.receive();
            }
        }
        if timed {
            let now = runtime.physical_ticks().unwrap_or(0);
            let _ = runtime.wait_physical_deadline(now.saturating_add(1));
        } else {
            let _ = runtime.yield_task();
        }
    }
}

fn manager_alive(
    runtime: &Runtime<impl SyscallTransport>,
    manager_id: TaskId,
    expected_cookie: u64,
) -> bool {
    matches!(runtime.task_cookie(manager_id), Ok(cookie) if cookie == expected_cookie)
}

fn relay(
    runtime: &Runtime<impl SyscallTransport>,
    announced: &mut bool,
    init_id: TaskId,
    init_cap: Capability,
    self_id: u64,
    manager_cap: Capability,
    message: prima_runtime::Message,
) {
    let tag = message.payload >> 48;
    if tag == SERVICEMGR_HELLO_TAG >> 48 && !*announced {
        let Ok(send_cap) = runtime.cap_derive(manager_cap, TASK_DERIVE_SEND_RIGHTS) else {
            idle();
        };
        let payload = (message.payload & !0x00ff_0000) | ((self_id & 0xff) << 16);
        if runtime
            .send(init_id, init_cap, payload, &[send_cap])
            .is_err()
        {
            idle();
        }
        *announced = true;
    } else if tag == SERVICEMGR_WAKE_TAG >> 48 || tag == SERVICEMGR_FINISH_TAG >> 48 {
        let _ = runtime.send(init_id, init_cap, message.payload, &[]);
    } else if tag == SERVICEMGR_SEG_TAG >> 48 {
        if let Some(cap) = message.capabilities[0] {
            let _ = runtime.send(init_id, init_cap, message.payload, &[cap]);
        } else {
            let _ = runtime.send(init_id, init_cap, message.payload, &[]);
        }
    }
}

fn spawn_manager(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    image_cap: Capability,
) -> Option<Capability> {
    let (offset_pages, pages, e_entry) = find_manager_entry(runtime, self_cap, image_cap)?;
    let ns_cap = runtime.root_namespace().ok()?;
    let initial0 = runtime.cap_derive(self_cap, TASK_SEND_RIGHTS).ok()?;
    let initial1 = runtime.cap_derive(image_cap, IMAGE_TASK_RIGHTS).ok()?;
    let stack = runtime.memseg_create(STACK_PAGES, RW).ok()?;
    let spec = TaskSpec {
        code_segment: image_cap,
        code_offset: offset_pages,
        code_pages: pages,
        load_base: ENDPOINT_CODE_VA,
        entry: ENDPOINT_CODE_VA + e_entry,
        stack_top: ENDPOINT_STACK_VA + FRAME_SIZE,
        parent_namespace: Some(ns_cap),
        root_rights: NS_RESOLVE_RIGHTS,
        initial_capabilities: [Some(initial0), Some(initial1)],
        name: 0,
    };
    let manager = runtime.task_create(&spec).ok()?;
    let stack_base = ENDPOINT_STACK_VA - (STACK_PAGES - 1) * FRAME_SIZE;
    if runtime
        .memseg_map(stack, manager, 0, stack_base, STACK_PAGES, RW)
        .is_err()
    {
        let _ = runtime.task_destroy(manager);
        return None;
    }
    Some(manager)
}

fn find_manager_entry(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    image_cap: Capability,
) -> Option<(u64, u64, u64)> {
    runtime
        .memseg_map(image_cap, self_cap, 0, ENDPOINT_CODE_PROBE_VA, 1, R_ONLY)
        .ok()?;
    let magic = runtime.read_user_u64(ENDPOINT_CODE_PROBE_VA).ok()?;
    let count = runtime.read_user_u64(ENDPOINT_CODE_PROBE_VA + 8).ok()?;
    let mut found = None;
    if magic == SERVICE_IMAGE_MAGIC {
        let mut index = 0u64;
        while index < count.min(MAX_IMAGE_ENTRIES) {
            let at =
                ENDPOINT_CODE_PROBE_VA + SERVICE_IMAGE_DIR_HEADER + index * SERVICE_IMAGE_ENTRY_LEN;
            let kind = runtime.read_user_u64(at).ok()?;
            let offset_pages = runtime.read_user_u64(at + 8).ok()?;
            let pages = runtime.read_user_u64(at + 16).ok()?;
            if kind == SERVICE_IMAGE_KIND_SERVICEMGR && pages != 0 {
                found = Some((offset_pages, pages));
                break;
            }
            index += 1;
        }
    }
    let _ = runtime.memseg_unmap(self_cap, ENDPOINT_CODE_PROBE_VA, 1);
    let (offset_pages, pages) = found?;
    runtime
        .memseg_map(
            image_cap,
            self_cap,
            offset_pages,
            ENDPOINT_CODE_PROBE_VA,
            1,
            R_ONLY,
        )
        .ok()?;
    let e_entry = runtime
        .read_user_u64(ENDPOINT_CODE_PROBE_VA + ELF_ENTRY_OFFSET)
        .ok();
    let _ = runtime.memseg_unmap(self_cap, ENDPOINT_CODE_PROBE_VA, 1);
    let e_entry = e_entry?;
    if e_entry == u64::MAX || e_entry >= pages * FRAME_SIZE {
        return None;
    }
    Some((offset_pages, pages, e_entry))
}

fn idle() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    idle()
}
