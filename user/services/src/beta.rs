//! SPEC-093：**第二个服务端点的独立二进制映像**（`BETA` 端点）。
//!
//! 与 `prima-smoke`（客户端 + `ALPHA` 端点）是**不同的 ELF**：内核按名把 `BETA` 请求路由到一个
//! 由本映像创建的任务。两者共用 `prima-runtime::protocol` 的协商助手，但 `_start` 与内嵌的
//! [`BINARY_MARKER`] 相异——内核见证据此区分「不同程序」，而非同一映像的两次实例。
//!
//! 服务端协议与内核 broker 约定见 `arch/x86_64/kernel/src/user.rs`（偏移/标记同款常量）。

#![cfg_attr(target_os = "none", no_std)]
#![no_main]
#![deny(unsafe_code)]

#[cfg(target_os = "none")]
use core::panic::PanicInfo;
use prima_runtime::{
    Capability, Rights, Runtime, TaskId,
    protocol::{
        MESSAGE_HEADER_LEN, OFFER_LEN, SERVICE_NAME_MASK, SERVICE_WAKE_TAG, negotiation_negatives,
        negotiation_word, service_offer,
    },
};

const USER_HELLO_VA: u64 = 0x0000_0A00_0000_7000;
/// SPEC-088：服务端点把协商结果写回共享段内的偏移（`128 + (behavior-1)*16`）。
const SERVICE_NEGOTIATED_OFFSET: u64 = 128;
/// SPEC-088：服务端点把两个负例码写回共享段内的偏移。
const SERVICE_NEGATIVES_OFFSET: u64 = 136;
/// SPEC-092：服务端点把**自己的 task id** 写回共享段内的偏移（`160 + (behavior-1)*8`）。
const SERVICE_ENDPOINT_OFFSET: u64 = 160;
/// SPEC-093：服务端点把**编译进自身二进制的标记**写回共享段内的偏移（`176 + (behavior-1)*8`）。
const SERVICE_BINARY_MARKER_OFFSET: u64 = 176;
/// SPEC-093：`prima-beta`（`BETA` 端点）的二进制标记。**必须与 `prima-smoke` 的相异**。
const BINARY_MARKER: u64 = 0x4245_5441_0000_0002;
/// SPEC-088/101：端点自报的消息 tag（高 16 位）；payload 布局 `tag(48..63) | name(8..47) | id(0..7)`。
const SERVICE_ID_TAG: u64 = 0x5EC1_0000_0000_0000;
/// SPEC-088：服务端点完成协商的消息 tag。
const SERVICE_DONE_TAG: u64 = 0x5EC2_0000_0000_0000;
const HELLO_RW_ACCESS: Rights = Rights::from_bits((1 << 1) | (1 << 2));
/// SPEC-104：移交给服务管理器的发送权（仅 `TaskSend`）——派生副本，端点自己保留 self cap。
const TASK_SEND_RIGHTS: Rights = Rights::from_bits(1 << 5);
/// SPEC-104：引导任务（init）的 task id。对端是它时**不**发无 cap 唤醒。
const BOOTSTRAP_TASK: u32 = 1;

/// `BETA` 服务端点入口。装载器提供 ring3 栈；入口参数由 ABI 保留。
///
/// SPEC-101：第 4 参数（`rcx`）是服务管理器在创建时**运行期指派**的注册名；本映像不含名字字面量。
///
/// SPEC-104：第 5 参数（`r8`）是 `initial_caps[0]`（发送凭据）所指向的**对端 task id**，
/// 由 `task_create` 运行期指派——`send` 的接收者必须等于凭据目标，故据此寻址而非硬编码 task 1。
#[unsafe(no_mangle)]
#[allow(unsafe_code)]
pub extern "C" fn _start(
    self_cap_raw: u64,
    send_cap_raw: u64,
    _initial_cap1_raw: u64,
    name_raw: u64,
    peer_raw: u64,
) -> ! {
    let runtime = Runtime::x86_64();
    let mut domains = prima_user::domain_probe::Client::default();
    let peer = TaskId::from_raw(peer_raw as u32);
    #[cfg(feature = "disk-store")]
    let mut disk_server =
        prima_user::disk_service::Server::new(runtime.task_cookie(peer).unwrap_or(0))
            .with_io_quota(prima_runtime::device::IoQuotaLimits::new(
                [
                    prima_runtime::protocol::SERVICE_BLOCK_QUOTA_PER_DOMAIN_BYTES,
                    prima_runtime::protocol::SERVICE_BLOCK_QUOTA_PER_DOMAIN_REQUESTS,
                    0,
                    0,
                ],
                [
                    prima_runtime::protocol::SERVICE_BLOCK_QUOTA_GLOBAL_BYTES,
                    prima_runtime::protocol::SERVICE_BLOCK_QUOTA_GLOBAL_REQUESTS,
                    0,
                    0,
                ],
            ));

    // DG-7-1b：专用构建在握手前做一次真实 PCI 枚举（结果写到 COM1）。
    // 放在 BETA 而非首个服务映像：平台自毁夹具要求首个服务 ELF 在
    // `TASK4_CODE_OFFSET` 保留一个未被 PT_LOAD 覆盖的洞。
    #[cfg(feature = "pci-probe")]
    prima_user::pci_probe::run(&runtime);
    // DRV-3a：独立设备测试调用中的 virtio-blk 只读探针。
    #[cfg(feature = "blk-probe")]
    prima_user::blk_probe::run(&runtime);
    // DRV-5：独立设备测试调用中的 virtio-net 网卡驱动探针。
    #[cfg(feature = "net-probe")]
    prima_user::net_probe::run(&runtime);
    // 7-F / DRV-1：q35 + intel-iommu 的域绑定与非法 DMA 拒绝探针。
    #[cfg(feature = "iommu-probe")]
    prima_user::iommu_probe::run(&runtime);
    // 7-G / 7-F：驱动任务在途 I/O 死亡探针（专用 test-driver-death 构建）。
    // 管理器以不同 TaskSpec.name 创建独立接管任务时，本二进制进入 worker 路径
    // （epoch 2 重绑/复位确认/读回）而不是再次执行自毁探针。
    #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
    if name_raw == prima_user::driver_recovery::DYNAMIC_APP_NAME {
        #[cfg(all(feature = "driver-death-dyn", target_os = "none"))]
        let elf = Some(elf_probe::run(send_cap_raw, peer_raw));
        #[cfg(not(all(feature = "driver-death-dyn", target_os = "none")))]
        let elf = {
            prima_user::driver_recovery::dynamic_requests(&runtime, send_cap_raw, peer_raw);
            None
        };
        prima_user::driver_recovery::finish_dynamic_app(&runtime, send_cap_raw, peer_raw, elf);
    }
    #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
    if name_raw == prima_user::driver_recovery::OTHER_DOMAIN_NAME {
        prima_user::driver_recovery::other_domain(&runtime, self_cap_raw, send_cap_raw, peer_raw);
    }
    #[cfg(feature = "driver-manager-loss")]
    if name_raw == prima_user::driver_recovery::CUSTODIAN_NAME {
        prima_user::driver_recovery::custodian(&runtime, send_cap_raw, peer_raw);
    }
    #[cfg(feature = "driver-death")]
    if name_raw == prima_user::driver_recovery::TAKEOVER_WORKER_NAME {
        prima_user::driver_recovery::worker(&runtime, self_cap_raw, send_cap_raw, peer_raw);
    }
    #[cfg(all(feature = "driver-death", feature = "driver-death-r4"))]
    if name_raw == prima_runtime::protocol::SERVICE_NAME_BETA {
        prima_user::driver_recovery::run_r4(&runtime, self_cap_raw, send_cap_raw, peer_raw);
    }
    #[cfg(all(feature = "driver-death", not(feature = "driver-death-r4")))]
    if name_raw == prima_runtime::protocol::SERVICE_NAME_BETA {
        prima_user::driver_recovery::run(&runtime, self_cap_raw, send_cap_raw, peer_raw);
    }
    if let (Ok(self_cap), Ok(send_cap), Ok(id)) = (
        Capability::from_raw(self_cap_raw),
        Capability::from_raw(send_cap_raw),
        runtime.task_id(),
    ) {
        // SPEC-104：向管理器移交**自身自管理凭据的派生副本**（仅 `TaskSend`）——端点自己仍须
        // 持有原 self cap（随后 `memseg_map` 需要它）。保留 SPEC-104 的**无 cap 唤醒**
        // 与带 cap 自报两消息协议；阶段 2 的直投修复已解除内核限制。
        if let Ok(authority) = runtime.cap_derive(self_cap, TASK_SEND_RIGHTS) {
            if peer.as_raw() != BOOTSTRAP_TASK {
                let _ = runtime.send(peer, send_cap, SERVICE_WAKE_TAG, &[]);
            }
            // 自报 id + **运行期指派的注册名**：manager 用第二个 `SERVICE_ID_TAG` 收集本端点 (name, id)。
            let _ = runtime.send(
                peer,
                send_cap,
                SERVICE_ID_TAG
                    | ((name_raw & SERVICE_NAME_MASK) << 8)
                    | (id.as_raw() as u64 & 0xff),
                &[authority],
            );
        }
        let mut segment_mapped = false;
        let mut behavior = 0u64;
        for _ in 0..6 {
            let Ok(message) = runtime.receive() else {
                break;
            };
            #[cfg(feature = "disk-store")]
            if disk_server.handle(&runtime, peer, message) {
                continue;
            }
            if domains.handle(&runtime, self_cap, peer, send_cap, message) {
                continue;
            }
            if let Some(segment) = message.capabilities[0] {
                if runtime
                    .memseg_map(segment, self_cap, 0, USER_HELLO_VA, 1, HELLO_RW_ACCESS)
                    .is_ok()
                {
                    segment_mapped = true;
                }
            } else {
                // `prepare` 的 payload 低 8 位是管理器路由到的行为码（本端点应为 `BETA`）。
                behavior = message.payload & 0xff;
            }
            if !segment_mapped || behavior == 0 {
                continue;
            }
            let mut header_bytes = [0u8; MESSAGE_HEADER_LEN];
            let mut offer_bytes = [0u8; OFFER_LEN];
            let header_ok = runtime
                .read_user_bytes(USER_HELLO_VA, &mut header_bytes)
                .is_ok();
            let offer_ok = runtime
                .read_user_bytes(USER_HELLO_VA + MESSAGE_HEADER_LEN as u64, &mut offer_bytes)
                .is_ok();
            if header_ok && offer_ok {
                let negotiated =
                    negotiation_word(&header_bytes, &offer_bytes, service_offer(behavior));
                let negatives = negotiation_negatives();
                let word_off = SERVICE_NEGOTIATED_OFFSET + (behavior - 1) * 16;
                let _ =
                    runtime.write_user_bytes(USER_HELLO_VA + word_off, &negotiated.to_le_bytes());
                let ep_off = SERVICE_ENDPOINT_OFFSET + (behavior - 1) * 8;
                let _ = runtime
                    .write_user_bytes(USER_HELLO_VA + ep_off, &(id.as_raw() as u64).to_le_bytes());
                let marker_off = SERVICE_BINARY_MARKER_OFFSET + (behavior - 1) * 8;
                let _ = runtime
                    .write_user_bytes(USER_HELLO_VA + marker_off, &BINARY_MARKER.to_le_bytes());
                let _ = runtime.write_user_bytes(
                    USER_HELLO_VA + SERVICE_NEGATIVES_OFFSET,
                    &negatives.to_le_bytes(),
                );
                let _ = runtime.send(peer, send_cap, SERVICE_DONE_TAG, &[]);
            }
            behavior = 0;
        }
    }
    loop {
        if let (Ok(message), Ok(self_cap), Ok(send_cap)) = (
            runtime.receive(),
            Capability::from_raw(self_cap_raw),
            Capability::from_raw(send_cap_raw),
        ) {
            #[cfg(feature = "disk-store")]
            if disk_server.handle(&runtime, peer, message) {
                continue;
            }
            domains.handle(&runtime, self_cap, peer, send_cap, message);
        }
    }
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(all(feature = "driver-death-dyn", target_os = "none"))]
#[allow(unsafe_code)]
mod elf_probe {
    use prima_runtime::{Runtime, SyscallTransport};

    unsafe extern "C" {
        fn r4_dynamic(send: u64, peer: u64) -> i32;
    }

    pub(super) fn run(send: u64, peer: u64) -> i32 {
        // SAFETY: only called at startup in the dedicated single-threaded task.
        // The statically linked fixture owns its mappings, restores FS before
        // calling Rust and takes only integer handles, never Rust references.
        unsafe { r4_dynamic(send, peer) }
    }

    #[unsafe(no_mangle)]
    extern "C" fn r4_requests(send: u64, peer: u64) {
        prima_user::driver_recovery::dynamic_requests(&Runtime::x86_64(), send, peer);
    }

    #[unsafe(no_mangle)]
    extern "C" fn prima_native(number: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
        Runtime::x86_64()
            .into_transport()
            .invoke(number, [a, b, c, d, e, f])
            .unwrap_or(u64::MAX)
    }
}
