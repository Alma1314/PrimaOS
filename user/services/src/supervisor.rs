//! DG-5-4b-1/4c：最小外部监督者任务。
//!
//! 由 `init` 在服务管理器之前创建，只持启动管理器所需的凭据与只读服务映像段。
//! 本入口从服务映像目录解析管理器 ELF 入口，创建并映射管理器栈，随后把管理器的
//! `HELLO` 与收尾消息转发给 `init`；不信任任何服务名或请求级恢复决策。
//!
//! 在 `service-supervisor` + `service-group` 构建下，监督者还持有管理器移交给它的
//! 受管组 `GroupDestroy` 副本，并用 `ManagerSupervisor` 状态机执行“死亡→销毁旧组→
//! 退避→发布新 epoch 管理器”；预算耗尽或组销毁失败时向 `init` 记录带标记的
//! FINISH 帧后停放。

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
// Manager `run()` reserves a large frame for its registry/tables. Under the
// recovery feature combinations the frame reaches 32 KiB (8 pages) and a
// manager user-stack overflow leaves the supervisor waiting forever for a
// ready message. Keep 16 pages (64 KiB) for headroom; restart reuses the same
// sizing via `spawn_manager_from`.
const STACK_PAGES: u64 = 16;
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

/// 服务管理器 ELF 在服务映像段目录中的位置与入口偏移。
type ManagerImage = (u64, u64, u64);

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
    entry(&runtime, self_cap, init_cap, image_cap, init_id, self_id)
}

#[cfg(all(feature = "service-supervisor", feature = "service-group"))]
fn entry(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    init_cap: Capability,
    image_cap: Capability,
    init_id: TaskId,
    self_id: u64,
) -> ! {
    restart::run(runtime, self_cap, init_cap, image_cap, init_id, self_id)
}

#[cfg(not(all(feature = "service-supervisor", feature = "service-group")))]
fn entry(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    init_cap: Capability,
    image_cap: Capability,
    init_id: TaskId,
    self_id: u64,
) -> ! {
    run_relay(runtime, self_cap, init_cap, image_cap, init_id, self_id)
}

/// DG-5-4b-1：只转发管理器引导流量，并在管理器死亡时向 init 合成带 `0xDEAD`
/// 标记的 FINISH 帧（不重启）。
#[cfg(not(all(feature = "service-supervisor", feature = "service-group")))]
fn run_relay(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    init_cap: Capability,
    image_cap: Capability,
    init_id: TaskId,
    self_id: u64,
) -> ! {
    #[cfg(feature = "store-restart")]
    let store_roots = create_store_roots(runtime).unwrap_or_else(|| idle());
    let Some(manager_cap) = spawn_manager(runtime, self_cap, image_cap) else {
        idle();
    };
    let Ok(manager_cookie) = runtime.send_target_cookie(manager_cap) else {
        idle();
    };
    let manager_id = TaskId::from_raw(manager_cookie as u32);
    #[cfg(feature = "store-restart")]
    if send_store_segments(runtime, manager_id, manager_cap, &store_roots).is_err() {
        idle();
    }
    let timed = runtime.physical_time_enable().is_ok();
    let mut announced = false;
    loop {
        loop {
            match runtime.try_receive() {
                Ok(Some(message)) => {
                    let tag = message.payload >> 48;
                    let source_cookie = message.sender.map_or(0, |task| {
                        u64::from(task.as_raw()) | (u64::from(message.sender_generation) << 32)
                    });
                    if tag == prima_runtime::protocol::SERVICEMGR_SUPERVISOR_CRASH_TAG >> 48
                        && source_cookie != 0
                        && source_cookie == manager_cookie
                    {
                        // DG-5-4d 测试控制：显式降级——把 init 回发凭据移交管理器后自毁。
                        if let Ok(send_cap) =
                            runtime.cap_derive(manager_cap, TASK_DERIVE_SEND_RIGHTS)
                        {
                            let _ = runtime.send(
                                manager_id,
                                send_cap,
                                prima_runtime::protocol::SERVICEMGR_INIT_FALLBACK_TAG
                                    | ((self_id & 0xff) << 8),
                                &[init_cap],
                            );
                            let _ = runtime.cap_drop(send_cap);
                        }
                        let _ = runtime.task_destroy(self_cap);
                        loop {
                            let _ = runtime.receive();
                        }
                    }
                    #[cfg(feature = "store-restart")]
                    if tag == prima_runtime::protocol::SERVICEMGR_STORE_RESEG_TAG >> 48
                        && source_cookie != 0
                        && source_cookie == manager_cookie
                    {
                        // DG-5-4b-2：Store 重启前从监督者保留的根重新派生仅映射副本。
                        if send_store_segments(runtime, manager_id, manager_cap, &store_roots)
                            .is_err()
                        {
                            idle();
                        }
                        continue;
                    }
                    relay(
                        runtime,
                        &mut announced,
                        init_id,
                        init_cap,
                        self_id,
                        manager_cap,
                        message,
                    );
                }
                Ok(None) => break,
                Err(_) => idle(),
            }
        }
        if !manager_alive(runtime, manager_id, manager_cookie) {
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

#[cfg(feature = "store-restart")]
const STORE_CONTROL_PAGES: u64 = 26;
#[cfg(feature = "store-restart")]
const STORE_VOLUME_PAGES: u64 = 128;

/// DG-5-4b-2：监督者在启动管理器前创建 Store 的 26 页控制段与三个 128 页卷块，
/// 保留根 Capability；只派生仅映射副本交给管理器。
#[cfg(feature = "store-restart")]
fn create_store_roots(runtime: &Runtime<impl SyscallTransport>) -> Option<[Capability; 4]> {
    let control = runtime.memseg_create(STORE_CONTROL_PAGES, RW).ok()?;
    let mut roots = [control; 4];
    for slot in roots.iter_mut().skip(1) {
        *slot = runtime.memseg_create(STORE_VOLUME_PAGES, RW).ok()?;
    }
    Some(roots)
}

/// DG-5-4b-2：从保留根派生 `{Derive, SegMapR, SegMapW}`（无销毁权）并移交管理器。
#[cfg(feature = "store-restart")]
fn send_store_segments(
    runtime: &Runtime<impl SyscallTransport>,
    manager_id: TaskId,
    manager_cap: Capability,
    roots: &[Capability; 4],
) -> Result<(), ()> {
    const MAP_DERIVE: Rights = Rights::from_bits((1 << 0) | (1 << 1) | (1 << 2));
    let send = runtime
        .cap_derive(manager_cap, TASK_SEND_RIGHTS)
        .map_err(|_| ())?;
    let mut outcome = Ok(());
    for (index, root) in roots.iter().copied().enumerate() {
        match runtime.cap_derive(root, MAP_DERIVE) {
            Ok(copy) => {
                if runtime
                    .send(
                        manager_id,
                        send,
                        prima_runtime::protocol::SERVICEMGR_STORE_SEGMENT_TAG | index as u64,
                        &[copy],
                    )
                    .is_err()
                {
                    let _ = runtime.cap_drop(copy);
                    outcome = Err(());
                }
            }
            Err(_) => outcome = Err(()),
        }
    }
    let _ = runtime.cap_drop(send);
    outcome
}

fn manager_alive(
    runtime: &Runtime<impl SyscallTransport>,
    manager_id: TaskId,
    expected_cookie: u64,
) -> bool {
    matches!(runtime.task_cookie(manager_id), Ok(cookie) if cookie == expected_cookie)
}

#[cfg(not(all(feature = "service-supervisor", feature = "service-group")))]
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

#[cfg(all(feature = "service-supervisor", feature = "service-group"))]
mod restart {
    use super::*;
    use prima_runtime::protocol::{
        SERVICEMGR_GROUP_TAG, SERVICEMGR_TEST_CRASH_TAG, SERVICEMGR_TEST_MODE_TAG,
    };
    use prima_user::supervision::{StopReason, SupervisorHost, SupervisorLoop, SupervisorTick};

    /// 管理器重启专用：持有旧组销毁凭据、旧管理器/栈清理状态与测试注入记录。
    struct GuestHost {
        self_cap: Capability,
        image_cap: Capability,
        image: ManagerImage,
        manager_cap: Option<Capability>,
        manager_cookie: u64,
        last_manager_id: u64,
        stack_cap: Option<Capability>,
        group_cap: Option<Capability>,
        epoch: u32,
        group_epoch: u32,
        announced: bool,
        ready: bool,
        crashed_epoch: u32,
        #[cfg(feature = "store-restart")]
        store_roots: [Capability; 4],
        #[cfg(feature = "store-restart")]
        store_ready: bool,
        #[cfg(feature = "store-restart")]
        test_fail: u8,
        #[cfg(feature = "manager-recovery")]
        recovery_done: bool,
    }

    impl GuestHost {
        fn current_manager_alive(&self) -> bool {
            if self.manager_cookie == 0 {
                return false;
            }
            let runtime = Runtime::x86_64();
            manager_alive(
                &runtime,
                TaskId::from_raw(self.manager_cookie as u32),
                self.manager_cookie,
            )
        }

        /// DG-5：放弃自动重启后显式销毁监督者保留的四段根（仅此处释放）。
        #[cfg(feature = "store-restart")]
        fn release_store_roots(&mut self) -> bool {
            let runtime = Runtime::x86_64();
            let mut ok = true;
            for root in self.store_roots {
                if runtime.memseg_destroy(root).is_err() {
                    ok = false;
                }
                if runtime.cap_drop(root).is_err() {
                    ok = false;
                }
            }
            ok
        }
    }

    impl SupervisorHost for GuestHost {
        fn manager_alive(&mut self) -> bool {
            self.current_manager_alive()
        }

        fn manager_ready(&mut self) -> bool {
            self.ready
        }

        fn destroy_group(&mut self) -> bool {
            let runtime = Runtime::x86_64();
            let Some(group) = self.group_cap.take() else {
                return false;
            };
            let destroyed = runtime.group_destroy(group).is_ok();
            let _ = runtime.cap_drop(group);
            if !destroyed {
                return false;
            }
            if let Some(stack) = self.stack_cap.take() {
                let _ = runtime.memseg_destroy(stack);
                let _ = runtime.cap_drop(stack);
            }
            if let Some(manager) = self.manager_cap.take() {
                let _ = runtime.cap_drop(manager);
            }
            self.manager_cookie = 0;
            self.group_epoch = 0;
            self.ready = false;
            #[cfg(feature = "store-restart")]
            {
                self.store_ready = false;
            }
            #[cfg(feature = "manager-recovery")]
            {
                self.recovery_done = false;
            }
            true
        }

        fn spawn_manager(&mut self, epoch: u32) -> bool {
            let runtime = Runtime::x86_64();
            #[cfg(feature = "manager-recovery")]
            let task_name = u64::from(epoch);
            #[cfg(not(feature = "manager-recovery"))]
            let task_name = 0u64;
            let Some((manager, stack, cookie)) = spawn_manager_from(
                &runtime,
                self.self_cap,
                self.image_cap,
                self.image,
                true,
                task_name,
            ) else {
                return false;
            };
            #[cfg(feature = "store-restart")]
            if self.test_fail & 1 != 0 {
                // DG-5 测试注入：重启实例的段移交失败；销毁新管理器与栈并按预算记账。
                let _ = runtime.task_destroy(manager);
                let _ = runtime.memseg_destroy(stack);
                let _ = runtime.cap_drop(stack);
                let _ = runtime.cap_drop(manager);
                return false;
            }
            #[cfg(feature = "store-restart")]
            if send_store_segments(
                &runtime,
                TaskId::from_raw(cookie as u32),
                manager,
                &self.store_roots,
            )
            .is_err()
            {
                let _ = runtime.task_destroy(manager);
                let _ = runtime.memseg_destroy(stack);
                let _ = runtime.cap_drop(stack);
                let _ = runtime.cap_drop(manager);
                return false;
            }
            self.manager_cap = Some(manager);
            self.manager_cookie = cookie;
            self.last_manager_id = (cookie as u32 & 0xff) as u64;
            self.stack_cap = Some(stack);
            self.epoch = epoch;
            self.group_epoch = 0;
            self.ready = false;
            self.crashed_epoch = 0;
            #[cfg(feature = "store-restart")]
            {
                self.store_ready = false;
            }
            #[cfg(feature = "manager-recovery")]
            {
                self.recovery_done = false;
            }
            true
        }
    }

    pub(super) fn run(
        runtime: &Runtime<impl SyscallTransport>,
        self_cap: Capability,
        init_cap: Capability,
        image_cap: Capability,
        init_id: TaskId,
        self_id: u64,
    ) -> ! {
        let Some(image) = find_manager_entry(runtime, self_cap, image_cap) else {
            idle();
        };
        #[cfg(feature = "store-restart")]
        let store_roots = create_store_roots(runtime).unwrap_or_else(|| idle());
        let Some((manager_cap, stack_cap, cookie)) =
            spawn_manager_from(runtime, self_cap, image_cap, image, false, 0)
        else {
            idle();
        };
        #[cfg(feature = "store-restart")]
        if send_store_segments(
            runtime,
            TaskId::from_raw(cookie as u32),
            manager_cap,
            &store_roots,
        )
        .is_err()
        {
            idle();
        }
        let host = GuestHost {
            self_cap,
            image_cap,
            image,
            manager_cap: Some(manager_cap),
            manager_cookie: cookie,
            last_manager_id: (cookie as u32 & 0xff) as u64,
            stack_cap: Some(stack_cap),
            group_cap: None,
            epoch: 1,
            group_epoch: 0,
            announced: false,
            ready: false,
            crashed_epoch: 0,
            #[cfg(feature = "store-restart")]
            store_roots,
            #[cfg(feature = "store-restart")]
            store_ready: false,
            #[cfg(feature = "store-restart")]
            test_fail: 0,
            #[cfg(feature = "manager-recovery")]
            recovery_done: false,
        };
        let mut supervisor = SupervisorLoop::new(host);
        let timed = runtime.physical_time_enable().is_ok();
        let mut test_mode = 0u32;
        loop {
            loop {
                match runtime.try_receive() {
                    Ok(Some(message)) => {
                        let source_cookie = message.sender.map_or(0, |task| {
                            u64::from(task.as_raw()) | (u64::from(message.sender_generation) << 32)
                        });
                        let from_manager =
                            source_cookie != 0 && source_cookie == supervisor.host().manager_cookie;
                        let tag = message.payload >> 48;
                        if tag == SERVICEMGR_HELLO_TAG >> 48 {
                            #[cfg(feature = "manager-recovery")]
                            let accept_hello = from_manager;
                            #[cfg(not(feature = "manager-recovery"))]
                            let accept_hello = from_manager && !supervisor.host().announced;
                            if accept_hello {
                                let Some(manager_cap) = supervisor.host().manager_cap else {
                                    idle();
                                };
                                let Ok(send_cap) =
                                    runtime.cap_derive(manager_cap, TASK_DERIVE_SEND_RIGHTS)
                                else {
                                    idle();
                                };
                                let payload =
                                    (message.payload & !0x00ff_0000) | ((self_id & 0xff) << 16);
                                if runtime
                                    .send(init_id, init_cap, payload, &[send_cap])
                                    .is_err()
                                {
                                    idle();
                                }
                                supervisor.host_mut().announced = true;
                            }
                        } else if tag == SERVICEMGR_GROUP_TAG >> 48 {
                            if from_manager && let Some(cap) = message.capabilities[0] {
                                if let Some(old) = supervisor.host_mut().group_cap.replace(cap) {
                                    let _ = runtime.cap_drop(old);
                                }
                                let epoch = supervisor.host().epoch;
                                supervisor.host_mut().group_epoch = epoch;
                            }
                        } else if tag == SERVICEMGR_TEST_MODE_TAG >> 48 {
                            if from_manager {
                                test_mode = (message.payload & 0xff) as u32;
                                #[cfg(feature = "store-restart")]
                                {
                                    supervisor.host_mut().test_fail =
                                        ((message.payload >> 8) & 0xff) as u8;
                                }
                            }
                        } else if from_manager
                            && tag == prima_runtime::protocol::SERVICEMGR_STORE_RESEG_TAG >> 48
                        {
                            #[cfg(feature = "store-restart")]
                            {
                                let Some(manager_cap) = supervisor.host().manager_cap else {
                                    idle();
                                };
                                let manager_id =
                                    TaskId::from_raw(supervisor.host().manager_cookie as u32);
                                if send_store_segments(
                                    runtime,
                                    manager_id,
                                    manager_cap,
                                    &supervisor.host().store_roots,
                                )
                                .is_err()
                                {
                                    idle();
                                }
                            }
                        } else if from_manager
                            && tag == prima_runtime::protocol::SERVICEMGR_STORE_READY_TAG >> 48
                        {
                            #[cfg(feature = "store-restart")]
                            {
                                supervisor.host_mut().store_ready = true;
                            }
                            #[cfg(feature = "manager-recovery")]
                            {
                                supervisor.host_mut().ready = true;
                            }
                        } else if from_manager
                            && tag == prima_runtime::protocol::SERVICEMGR_RECOVERY_READY_TAG >> 48
                        {
                            #[cfg(feature = "manager-recovery")]
                            {
                                supervisor.host_mut().recovery_done = true;
                                // Only the joint image continues after the authenticated
                                // recovery receipt. The ordinary DG-5 gate finishes here.
                                #[cfg(feature = "r1-p6-probe")]
                                if test_mode == 1 && supervisor.model().epoch() >= 2 {
                                    test_mode = 2;
                                }
                            }
                        } else if from_manager
                            && (tag == SERVICEMGR_WAKE_TAG >> 48
                                || tag == SERVICEMGR_SEG_TAG >> 48
                                || tag == SERVICEMGR_FINISH_TAG >> 48)
                        {
                            if tag == SERVICEMGR_WAKE_TAG >> 48 {
                                if supervisor.host().announced {
                                    supervisor.host_mut().ready = true;
                                }
                                let _ = runtime.send(init_id, init_cap, message.payload, &[]);
                            } else if tag == SERVICEMGR_SEG_TAG >> 48 {
                                if let Some(cap) = message.capabilities[0] {
                                    let _ =
                                        runtime.send(init_id, init_cap, message.payload, &[cap]);
                                } else {
                                    let _ = runtime.send(init_id, init_cap, message.payload, &[]);
                                }
                            } else {
                                let _ = runtime.send(init_id, init_cap, message.payload, &[]);
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(_) => idle(),
                }
            }
            // DG-5-4c 预算注入：重启出的管理器创建受管组后、就绪前由监督者要求其自毁。
            if test_mode == 2 {
                let epoch = supervisor.model().epoch();
                let should_crash = supervisor.model().is_running()
                    && epoch >= 2
                    && supervisor.host().group_epoch == epoch
                    && supervisor.host().crashed_epoch != epoch
                    && supervisor.host().current_manager_alive();
                if should_crash
                    && let Some(manager_cap) = supervisor.host().manager_cap
                    && let Ok(send) = runtime.cap_derive(manager_cap, TASK_SEND_RIGHTS)
                {
                    let target = TaskId::from_raw(supervisor.host().manager_cookie as u32);
                    let _ = runtime.send(target, send, SERVICEMGR_TEST_CRASH_TAG, &[]);
                    let _ = runtime.cap_drop(send);
                    supervisor.host_mut().crashed_epoch = epoch;
                }
            }
            let now_ms = runtime.physical_ticks().unwrap_or(0).saturating_mul(10);
            match supervisor.tick(now_ms) {
                SupervisorTick::Running { epoch } => {
                    #[cfg(feature = "store-restart")]
                    let store_ready = supervisor.host().store_ready;
                    #[cfg(not(feature = "store-restart"))]
                    let store_ready = true;
                    #[cfg(feature = "manager-recovery")]
                    let recovery_done = supervisor.host().recovery_done;
                    #[cfg(not(feature = "manager-recovery"))]
                    let recovery_done = true;
                    if test_mode == 1
                        && epoch >= 2
                        && supervisor.host().group_epoch == epoch
                        && store_ready
                        && recovery_done
                    {
                        let manager_id = (supervisor.host().manager_cookie as u32) & 0xff;
                        #[cfg(feature = "manager-recovery")]
                        let restarts = (supervisor.model().restarts() & 0x3f) | 0xc0;
                        #[cfg(all(feature = "store-restart", not(feature = "manager-recovery")))]
                        let restarts = (supervisor.model().restarts() & 0x7f) | 0x80;
                        #[cfg(not(feature = "store-restart"))]
                        let restarts = supervisor.model().restarts() & 0xff;
                        let payload = SERVICEMGR_FINISH_TAG
                            | (0x5245u64 << 32)
                            | ((u64::from(epoch) & 0xff) << 24)
                            | ((u64::from(manager_id) & 0xff) << 16)
                            | ((self_id & 0xff) << 8)
                            | u64::from(restarts);
                        let _ = runtime.send(init_id, init_cap, payload, &[]);
                        park(runtime);
                    }
                }
                SupervisorTick::Restarting { delay_ms, .. } => {
                    let ticks = u64::from(delay_ms).div_ceil(10).max(1);
                    if timed {
                        let now = runtime.physical_ticks().unwrap_or(0);
                        let _ = runtime.wait_physical_deadline(now.saturating_add(ticks));
                    } else {
                        let _ = runtime.yield_task();
                    }
                    continue;
                }
                SupervisorTick::Restarted { .. } => {}
                SupervisorTick::Stopped { reason } => {
                    let code = match reason {
                        StopReason::RestartsExhausted => 1u64,
                        StopReason::DeadlineExceeded => 2,
                        StopReason::EpochExhausted => 3,
                        StopReason::GroupDestroyFailed => 4,
                        StopReason::UnexpectedState => 5,
                    };
                    let epoch = supervisor.model().epoch();
                    #[cfg(feature = "r1-p6-probe")]
                    if matches!(reason, StopReason::RestartsExhausted) {
                        let _ = runtime.r1_p6_ctl(8, code, 0, 0, 0);
                        let mut spins = 0u32;
                        while spins < 5_000_000 {
                            if runtime.r1_p6_ctl(1, 16, 0, 0, 0).ok() == Some(1) {
                                break;
                            }
                            let _ = runtime.yield_task();
                            spins += 1;
                        }
                    }
                    #[cfg(feature = "store-restart")]
                    let released = supervisor.host_mut().release_store_roots();
                    #[cfg(not(feature = "store-restart"))]
                    let released = false;
                    // 位 7 标记 Store 四段根已在放弃重启后显式销毁（仅 store-restart 构建）。
                    let manager_field = (supervisor.host().last_manager_id & 0x7f)
                        | (u64::from(u8::from(released)) << 7);
                    let payload = SERVICEMGR_FINISH_TAG
                        | (0x5B70u64 << 32)
                        | ((u64::from(epoch) & 0xff) << 24)
                        | (manager_field << 16)
                        | ((self_id & 0xff) << 8)
                        | code;
                    let _ = runtime.send(init_id, init_cap, payload, &[]);
                    park(runtime);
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

    fn park(runtime: &Runtime<impl SyscallTransport>) -> ! {
        loop {
            let _ = runtime.receive();
        }
    }
}

#[cfg(not(all(feature = "service-supervisor", feature = "service-group")))]
fn spawn_manager(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    image_cap: Capability,
) -> Option<Capability> {
    let image = find_manager_entry(runtime, self_cap, image_cap)?;
    spawn_manager_from(runtime, self_cap, image_cap, image, false, 0)
        .map(|(manager, _stack, _cookie)| manager)
}

fn spawn_manager_from(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    image_cap: Capability,
    image: ManagerImage,
    reclaim: bool,
    task_name: u64,
) -> Option<(Capability, Capability, u64)> {
    let (offset_pages, pages, e_entry) = image;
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
        name: task_name,
    };
    let created = if reclaim {
        runtime.task_create_reclaim(&spec)
    } else {
        runtime.task_create(&spec)
    };
    let Ok(manager) = created else {
        let _ = runtime.memseg_destroy(stack);
        let _ = runtime.cap_drop(stack);
        return None;
    };
    let stack_base = ENDPOINT_STACK_VA - (STACK_PAGES - 1) * FRAME_SIZE;
    if runtime
        .memseg_map(stack, manager, 0, stack_base, STACK_PAGES, RW)
        .is_err()
    {
        let _ = runtime.task_destroy(manager);
        let _ = runtime.memseg_destroy(stack);
        let _ = runtime.cap_drop(stack);
        let _ = runtime.cap_drop(manager);
        return None;
    }
    let Ok(cookie) = runtime.send_target_cookie(manager) else {
        let _ = runtime.task_destroy(manager);
        let _ = runtime.memseg_destroy(stack);
        let _ = runtime.cap_drop(stack);
        let _ = runtime.cap_drop(manager);
        return None;
    };
    Some((manager, stack, cookie))
}

fn find_manager_entry(
    runtime: &Runtime<impl SyscallTransport>,
    self_cap: Capability,
    image_cap: Capability,
) -> Option<ManagerImage> {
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
