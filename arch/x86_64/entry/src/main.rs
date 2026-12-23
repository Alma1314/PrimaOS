#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
// SPEC-076/079：特权操作由 prima-x86_64-ostd 承担，bin 同样禁止 unsafe。
#![deny(unsafe_code)]

mod config;
mod protocol;
mod qemu;
mod resume;
mod serial;

use bootloader_api::{BootInfo, entry_point};
use core::panic::PanicInfo;
use prima_x86_64_kernel::mem;

/// 切片 C：#PF 捕获闭环的探测地址。
///
/// 选一个 bootloader 不映射的 canonical 低地址（内核镜像与物理直映射都在高地址）。
/// handler 读回的 CR2 应等于该地址，错误码应表明页不存在；xtask 使用同一地址断言。
const PROBE_FAULT_VA: u64 = 0x0000_0000_0004_0000;

entry_point!(kernel_main, config = &config::BOOTLOADER_CONFIG);

fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    serial::init();
    #[cfg(any(
        feature = "ipi-probe",
        feature = "tlb-probe",
        feature = "entry-percpu-probe",
        feature = "sched-percpu-probe"
    ))]
    prima_x86_64_probe::install();
    protocol::boot_start();
    protocol::serial_ready();

    // BSP 初始化共享 IDT 后才可启动 AP，探测报告须暂存至此。
    #[cfg(feature = "smp-ap")]
    let mut smp_report: Option<prima_x86_64_kernel::topology::Report> = None;

    let regions: &[bootloader_api::info::MemoryRegion] = &boot_info.memory_regions;
    match mem::build_inventory(regions, boot_info.kernel_addr, boot_info.kernel_len) {
        Ok(inventory) => {
            let allocator = match prima_x86_64_kernel::mem::FreeFrameAllocator::from_regions(
                regions,
                inventory.kernel_phys_start,
                inventory.kernel_phys_end,
            ) {
                Ok(allocator) if allocator.remaining() == inventory.free_frames => allocator,
                Ok(_) | Err(_) => {
                    protocol::panic_event();
                    serial::flush();
                    qemu::exit(qemu::PANIC)
                }
            };
            // S1-X3：安装全局帧注册表——此后所有取帧都必须带 Segment 或页表帧归属。
            if prima_x86_64_kernel::frames::install(&inventory, allocator).is_err() {
                protocol::panic_event();
                serial::flush();
                qemu::exit(qemu::PANIC)
            }
            protocol::memory_ready(&inventory);

            match boot_info.physical_memory_offset.into_option() {
                Some(offset) => {
                    // 清单保证该地址为 4 KiB 对齐的 Usable 帧，bootloader 已将其直映射。
                    let probe_phys = mem::first_usable_frame_phys(regions);
                    match probe_phys {
                        Some(phys) => {
                            let (va, _byte) = mem::probe_physical_memory(phys, offset);
                            protocol::physical_map_ready(offset, va);
                            // 7-F / DRV-1：q35 + intel-iommu 的 ACPI DMAR 发现与寄存器窗口映射。
                            // 无 DMAR 的平台不分配任何帧，既有启动事件不变。
                            if let Some(rsdp) = boot_info.rsdp_addr.into_option() {
                                let _ = prima_x86_64_kernel::iommu::discover(rsdp, offset);
                            }

                            // 探测失败仍继续启动；专用校验器要求完整见证，因此不会误判通过。
                            #[cfg(feature = "topology")]
                            {
                                protocol::smp_begin();
                                match boot_info.rsdp_addr.into_option() {
                                    Some(rsdp) => {
                                        match prima_x86_64_kernel::topology::run(rsdp, offset) {
                                            Ok(report) => {
                                                protocol::smp_ready(&report);
                                                #[cfg(feature = "smp-ap")]
                                                {
                                                    smp_report = Some(report);
                                                }
                                                #[cfg(not(feature = "smp-ap"))]
                                                protocol::smp_pass();
                                            }
                                            Err(error) => protocol::smp_fail(error.as_str()),
                                        }
                                    }
                                    None => protocol::smp_fail("no-rsdp"),
                                }
                                serial::flush();
                            }

                            // 用内核镜像地址验证 bootloader 页表可读。
                            let pml4_phys =
                                prima_x86_64_kernel::cpu::cr3().0 & 0x000f_ffff_ffff_f000;
                            let map = |phys: u64| mem::phys_to_virt(phys, offset);
                            if mem::validate_external_page_table_root(regions, pml4_phys).is_err() {
                                protocol::page_table_error();
                                serial::flush();
                                qemu::exit(qemu::PANIC)
                            }
                            let _ = prima_x86_64_kernel::cpu::audit_reachable_page_tables(
                                pml4_phys,
                                map,
                                |_| Ok(()),
                            );
                            let pml4_va = mem::phys_to_virt(pml4_phys, offset);
                            let target_va = boot_info.kernel_image_offset;
                            match prima_x86_64_kernel::cpu::translate(pml4_va, target_va, map) {
                                Ok(translated_phys) => {
                                    protocol::page_table_ready(translated_phys);

                                    let rsp0 =
                                        boot_info.kernel_stack_bottom + boot_info.kernel_stack_len;
                                    match prima_x86_64_kernel::gdt::init_kernel_gdt(rsp0) {
                                        Ok(()) => {
                                            // M3：进入 CPL3 前启用 x87/SSE（musl 的 C 闭包需要）；
                                            // per-task 状态由 sched 的 FXSAVE/FXRSTOR 接管。
                                            prima_x86_64_kernel::cpu::enable_sse();
                                            protocol::gdt_tss_ready();
                                        }
                                        Err(()) => {
                                            protocol::gdt_tss_error();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                    }

                                    match prima_x86_64_kernel::idt::init_idt() {
                                        Ok(()) => {
                                            // AP 启动前须安装探针回调；探针收尾直接退出镜像。
                                            #[cfg(all(
                                                feature = "entry-percpu-probe",
                                                not(feature = "sched-percpu-probe")
                                            ))]
                                            {
                                                prima_x86_64_probe::entry_probe::install_handlers();
                                                prima_x86_64_ostd::entry::set_finish_handler(
                                                    entry_probe_finish,
                                                );
                                            }
                                            #[cfg(feature = "sched-percpu-probe")]
                                            prima_x86_64_ostd::entry::set_finish_handler(
                                                sched_probe_finish,
                                            );
                                            // S2-D4：进入 CPL3 前屏蔽 8259 全部中断。上电默认
                                            // IRQ0→vector 8（=#DF 门），用户帧 IF=1 且用户阶段
                                            // 长于 PIT 默认周期时会被当成 #DF 交付并三重故障。
                                            prima_x86_64_kernel::preempt::mask_all_irqs();
                                            prima_x86_64_kernel::idt::trigger_int3();
                                            let seen = prima_x86_64_kernel::idt::trap_seen();
                                            protocol::trap_ready(seen);

                                            // GS-2：IDT 已装载（含 vector 2 的 IST 门）且 IRQ 已屏蔽，
                                            // 用 LAPIC 自注入真实 NMI 验证半交换窗口安全。
                                            #[cfg(feature = "gs-probe")]
                                            {
                                                match prima_x86_64_probe::nmi_probe::run(offset) {
                                                    Ok(witness) => protocol::gs_nmi_ready(&witness),
                                                    Err(reason) => protocol::gs_nmi_fail(reason),
                                                }
                                                serial::flush();
                                            }

                                            #[cfg(feature = "smp-ap")]
                                            if let Some(report) = smp_report {
                                                // GS-3：BSP 先安装自己的 GS 区，再启动 AP；
                                                // 此后 `current_index()` 经 `%gs` 读取。
                                                #[cfg(feature = "percpu-gs")]
                                                prima_x86_64_kernel::cpu::local::install_gs(
                                                    prima_x86_64_kernel::cpu::local::BSP,
                                                    report.bsp_apic_id,
                                                );
                                                match prima_x86_64_kernel::smp::start_aps(
                                                    &report,
                                                    offset,
                                                    &mut |stage| protocol::smp_stage(stage),
                                                ) {
                                                    Ok(aps) => {
                                                        protocol::smp_aps(aps, aps + 1);
                                                        #[cfg(feature = "smp-runtime")]
                                                        prima_x86_64_kernel::smp_runtime::note_aps(
                                                            aps,
                                                        );
                                                        #[cfg(all(
                                                            feature = "gs3-probe",
                                                            not(feature = "entry-percpu-probe"),
                                                            not(feature = "shootdown-probe")
                                                        ))]
                                                        {
                                                            let witness = prima_x86_64_kernel::smp::gs_witness(
                                                                &report, aps,
                                                            );
                                                            if witness.evidence_ok() {
                                                                protocol::gs3_ready(&witness);
                                                                #[cfg(feature = "ipi-probe")]
                                                                match prima_x86_64_probe::ipi_probe::run(
                                                                    &report, aps,
                                                                ) {
                                                                    Ok(()) => {
                                                                        protocol::ipi_ready(aps + 1)
                                                                    }
                                                                    Err(reason) => {
                                                                        protocol::smp_fail(reason);
                                                                        serial::flush();
                                                                        qemu::exit(qemu::PANIC)
                                                                    }
                                                                }
                                                                #[cfg(feature = "tlb-probe")]
                                                                match prima_x86_64_probe::tlb_probe::run(
                                                                    &report, aps,
                                                                ) {
                                                                    Ok(witness) => {
                                                                        protocol::tlb_ready(
                                                                            &witness,
                                                                        )
                                                                    }
                                                                    Err(reason) => {
                                                                        protocol::smp_fail(reason);
                                                                        serial::flush();
                                                                        qemu::exit(qemu::PANIC)
                                                                    }
                                                                }
                                                                protocol::smp_pass();
                                                            } else {
                                                                let (indexes, bases, apics, cpuids) =
                                                                    prima_x86_64_kernel::smp::gs_progress();
                                                                protocol::gs3_progress(
                                                                    &indexes, &bases, &apics,
                                                                    &cpuids,
                                                                );
                                                                protocol::gs3_fail("mismatch");
                                                            }
                                                            serial::flush();
                                                            qemu::exit(if witness.evidence_ok() {
                                                                qemu::SUCCESS
                                                            } else {
                                                                qemu::PANIC
                                                            })
                                                        }
                                                        #[cfg(feature = "sched-percpu-probe")]
                                                        {
                                                            prima_x86_64_probe::sched_probe::note_aps(aps);
                                                            // STAB-1b：AP 已上线并启用 LAPIC；真实路径的
                                                            // shootdown 从此生效，锁自旋也参与确认。
                                                            prima_x86_64_kernel::tlb::activate();
                                                            prima_x86_64_ostd::sync::set_spin_hook(
                                                                prima_x86_64_kernel::tlb::service_pending,
                                                            );
                                                        }
                                                        #[cfg(feature = "shootdown-probe")]
                                                        prima_x86_64_probe::shootdown_probe::note_aps(aps);
                                                        #[cfg(all(
                                                            feature = "entry-percpu-probe",
                                                            not(feature = "sched-percpu-probe")
                                                        ))]
                                                        {
                                                            // AP 在各自入口已运行 CPL0/CPL3 探针；
                                                            // BSP 最后补测自身（CPL0），再进入
                                                            // CPL3 用户探针；收尾统一汇总两面见证。
                                                            protocol::smp_stage("entry-bsp-local");
                                                            prima_x86_64_probe::entry_probe::run_local(
                                                                prima_x86_64_kernel::cpu::local::BSP,
                                                                boot_info.kernel_stack_bottom,
                                                                boot_info.kernel_stack_bottom
                                                                    + boot_info.kernel_stack_len,
                                                            );
                                                            let witness =
                                                                prima_x86_64_probe::entry_probe::witness(
                                                                    aps + 1,
                                                                );
                                                            if !witness.evidence_ok() {
                                                                protocol::entry_progress(
                                                                    &prima_x86_64_probe::entry_probe::progress(
                                                                    ),
                                                                );
                                                                protocol::entry_fail("mismatch");
                                                                serial::flush();
                                                                qemu::exit(qemu::PANIC)
                                                            }
                                                            protocol::smp_stage("entry-bsp-user");
                                                            prima_x86_64_probe::entry_probe::run_user_local(
                                                                prima_x86_64_kernel::cpu::local::BSP,
                                                                offset,
                                                                aps + 1,
                                                            );
                                                        }
                                                        #[cfg(not(any(
                                                            feature = "gs3-probe",
                                                            feature = "entry-percpu-probe",
                                                            feature = "shootdown-probe"
                                                        )))]
                                                        protocol::smp_pass();
                                                    }
                                                    Err(error) => {
                                                        protocol::smp_fail(error.as_str());
                                                        #[cfg(feature = "smp-runtime")]
                                                        {
                                                            serial::flush();
                                                            qemu::exit(qemu::PANIC)
                                                        }
                                                    }
                                                }
                                                serial::flush();
                                            } else {
                                                // GS-3 依赖 MADT 报告；无 RSDP/解析失败时
                                                // 不进入后续会读 `%gs` 的路径。
                                                #[cfg(feature = "gs3-probe")]
                                                {
                                                    protocol::gs3_fail("no-smp-report");
                                                    serial::flush();
                                                    qemu::exit(qemu::PANIC)
                                                }
                                            }
                                        }
                                        Err(()) => {
                                            protocol::idt_error();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                    }

                                    // 读取未映射页应得到 P=0、W/R=0 的 #PF；以硬件错误码分类。
                                    prima_x86_64_kernel::idt::trigger_page_fault(PROBE_FAULT_VA);
                                    let fault_err = prima_x86_64_kernel::idt::last_fault_err();
                                    let class = prima_x86_64_kernel::fault::classify(fault_err);
                                    protocol::page_fault_ready(
                                        prima_x86_64_kernel::idt::fault_addr(),
                                        fault_err,
                                        class.as_str(),
                                    );

                                    // CR0.WP 仅作诊断输出；真实写保护由后续故障探针验证。
                                    let wp = prima_x86_64_kernel::cpu::read_cr0_wp();
                                    serial::write_bytes(b"[pf] cr0.wp=");
                                    serial::write_bytes(if wp { b"1" } else { b"0" });
                                    serial::write_bytes(b"\r\n");

                                    match prima_x86_64_kernel::bootstrap::create_state(
                                        boot_info.kernel_image_offset,
                                        boot_info.kernel_len,
                                        kernel_main as *const () as u64,
                                        &inventory,
                                    ) {
                                        Ok(state) => {
                                            protocol::bootstrap_ready(&state.snapshot);
                                            prima_x86_64_kernel::bootstrap::install(state);
                                            // EXO-1：bootloader 传入的通用 ramdisk；内核只解析
                                            // 格式头和 ELF program header，不按服务名索引 ELF。
                                            match (
                                                boot_info.ramdisk_addr.into_option(),
                                                boot_info.ramdisk_len,
                                            ) {
                                                (Some(addr), len) if len > 0 => {
                                                    if prima_x86_64_kernel::user::install_boot_image(addr, len)
                                                        .is_err()
                                                    {
                                                        protocol::panic_event();
                                                        serial::flush();
                                                        qemu::exit(qemu::PANIC)
                                                    }
                                                }
                                                _ => {
                                                    protocol::panic_event();
                                                    serial::flush();
                                                    qemu::exit(qemu::PANIC)
                                                }
                                            }
                                            // L：显式创建预定义异常源，并实证一次 pending 直投。
                                            if prima_x86_64_kernel::bootstrap::platform_init_exception_sources()
                                                .is_err()
                                            {
                                                protocol::panic_event();
                                                serial::flush();
                                                qemu::exit(qemu::PANIC)
                                            }
                                            // R：为 task 1/2 铸平台 Task Capability（供平台区域
                                            // 经 memseg_map 授权中介映射）。须在 platform_init
                                            // 建出 task 2 之后。
                                            if prima_x86_64_kernel::bootstrap::platform_prepare_task_caps()
                                                .is_err()
                                            {
                                                protocol::panic_event();
                                                serial::flush();
                                                qemu::exit(qemu::PANIC)
                                            }
                                            // S：播种用户 IPC 见证的两条 cap（task 1 的发送权、
                                            // task 2 的自管理权）。
                                            if prima_x86_64_kernel::bootstrap::prepare_user_ipc_caps().is_err() {
                                                protocol::panic_event();
                                                serial::flush();
                                                qemu::exit(qemu::PANIC)
                                            }
                                        }
                                        Err(_) => {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                    }

                                    // E：在空闲 PML4 槽自建一条映射，见证真实 PTE 翻译、
                                    // 重映射 + invlpg 刷新，以及一次真实写保护 #PF。
                                    match prima_x86_64_kernel::vspace::run_witness(
                                        pml4_phys, offset,
                                    ) {
                                        Ok(witness) => protocol::vspace_ready(&witness),
                                        Err(_) => {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                    }

                                    // F：真实 COW —— 只读映射写故障 → 逐字节复制 →
                                    // 换映射可写 → 重试原故障指令成功。
                                    if prima_x86_64_kernel::cow::prepare(pml4_phys, offset).is_err()
                                    {
                                        protocol::panic_event();
                                        serial::flush();
                                        qemu::exit(qemu::PANIC)
                                    }
                                    match prima_x86_64_kernel::cow::run() {
                                        Ok(witness) => protocol::cow_ready(&witness),
                                        Err(_) => {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                    }

                                    prima_x86_64_kernel::idt::set_user_trap_handler(
                                        resume::user_trap_exit,
                                    );
                                    // X（ISSUE-AUTH-001）：构造**自建内核根**——自有 PML4 与全部
                                    // 中间页表，显式复刻内核镜像 / 物理直映射 / 启动栈三段，不再共享
                                    // bootloader 页表。此后所有任务根由它克隆，故内核高半区是自有的。
                                    // 必须在既有 E/F 见证（绑定 bootloader 根）之后，以免平移其帧序。
                                    let max_phys = regions
                                        .iter()
                                        .filter(|region| {
                                            region.kind
                                                == bootloader_api::info::MemoryRegionKind::Usable
                                        })
                                        .map(|region| region.end)
                                        .max()
                                        .unwrap_or(0);
                                    #[cfg(feature = "smp-diagnostics")]
                                    prima_x86_64_kernel::progress::begin();
                                    let self_root =
                                        match prima_x86_64_kernel::user::build_kernel_root(
                                            pml4_phys,
                                            offset,
                                            boot_info.kernel_image_offset,
                                            mem::kernel_virtual_pages(
                                                boot_info.kernel_len,
                                                |at, bytes| {
                                                    for (index, byte) in
                                                        bytes.iter_mut().enumerate()
                                                    {
                                                        *byte = prima_x86_64_ostd::mm::read_u8(
                                                            mem::phys_to_virt(
                                                                boot_info.kernel_addr
                                                                    + at
                                                                    + index as u64,
                                                                offset,
                                                            ),
                                                        );
                                                    }
                                                },
                                            )
                                            .expect("bootloader kernel PT_LOAD span"),
                                            max_phys,
                                            boot_info.kernel_stack_bottom,
                                            (boot_info.kernel_stack_len
                                                / prima_x86_64_kernel::mem::FRAME_SIZE)
                                                as usize,
                                        ) {
                                            Ok(root) => root,
                                            Err(_) => {
                                                protocol::panic_event();
                                                serial::flush();
                                                qemu::exit(qemu::PANIC)
                                            }
                                        };
                                    #[cfg(feature = "smp-diagnostics")]
                                    prima_x86_64_kernel::progress::mark(
                                        0,
                                        prima_x86_64_kernel::progress::ROOT_DONE,
                                    );
                                    // 自建根默认只复刻镜像/直映射/栈；补上引导根已建立的
                                    // LAPIC 窗口，任务根才能在 IRQ handler 中 EOI。
                                    #[cfg(feature = "smp-ap")]
                                    prima_x86_64_kernel::smp::inherit_lapic_window(
                                        self_root, pml4_phys, offset,
                                    );
                                    prima_x86_64_kernel::iommu::inherit_window(
                                        self_root, pml4_phys, offset,
                                    );
                                    // 让后续 `SYS_TASK_CREATE` 也从自建根克隆地址空间。
                                    prima_x86_64_kernel::cow::rebase_root(self_root);
                                    // P5-3b-3：探针镜像自带最小用户根与真实任务，不装载默认 init
                                    // 程序的页面/段/能力，避免占用 fork 所需的审计与帧预算。
                                    #[cfg(not(feature = "sched-percpu-probe"))]
                                    {
                                        if prima_x86_64_kernel::user::prepare(offset).is_err() {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        if prima_x86_64_kernel::user::prepare_task2(offset).is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        // O：两任务各自的抢占空转页（同 VA、不同帧）。
                                        if prima_x86_64_kernel::user::prepare_spin(offset).is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        // S2-D4：建新 Task 的代码段（用户区第一个 id）并铸两条
                                        // bring-up Capability。必须放在既有取帧序列之后，避免平移
                                        // E/F/G/O 的物理帧序列。
                                        if prima_x86_64_kernel::user::prepare_task_create(offset)
                                            .is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        // boot capability 铸妥后才能写入 init 入口 ABI。
                                        if prima_x86_64_kernel::user::install_boot_info(offset)
                                            .is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        // SPEC-066：把 11 条用户可见平台段 cap 与 2 条平台 Task cap
                                        // 按属主移交给 task 1 / task 2，使用户可自持经 memseg_map 使用。
                                        if prima_x86_64_kernel::bootstrap::handover_platform_caps()
                                            .is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                    }
                                    prima_x86_64_kernel::syscall::configure_fast_path();
                                    // GS-1：仅在受控探针镜像中开启 `syscall` 路径 `swapgs`；先把两根
                                    // GS MSR 置一致初值（0），进入用户态前由 `resume` 按任务装入。
                                    #[cfg(feature = "gs-probe")]
                                    {
                                        prima_x86_64_kernel::msr::wrmsr(
                                            prima_x86_64_kernel::msr::IA32_GS_BASE,
                                            0,
                                        );
                                        prima_x86_64_kernel::msr::wrmsr(
                                            prima_x86_64_kernel::msr::IA32_KERNEL_GS_BASE,
                                            0,
                                        );
                                        prima_x86_64_ostd::entry::enable_gs_swap();
                                    }
                                    // P5-3b-3：探针不采集这些 boot 见证（它们会占任务/审计槽，
                                    // 且 init 必须保持 Ready 才可由创建时放置发布）。
                                    #[cfg(not(feature = "sched-percpu-probe"))]
                                    {
                                        // SPEC-070：在 `activate_init` **之前**采集 Faulted 见证——此刻尚无任何
                                        // Task 处于 Running，故「建见证 Task → 调度为 Running → §12.5 置
                                        // Faulted」是一条合法路径。见证 Task 用保留槽位，不占用普通 id、
                                        // 不铸 Capability、不取帧，既有的 id/帧/cap 序列不受扰动。
                                        if prima_x86_64_kernel::bootstrap::record_fault_witness()
                                            .is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        // SPEC-072：同一窗口采集 §8.2 内核回收见证（KernelActor 无 cap
                                        // 销毁不可恢复的 Faulted 任务；可恢复者必须被拒）。
                                        if prima_x86_64_kernel::bootstrap::record_reclaim_witness()
                                            .is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        // SPEC-073：同一窗口见证 §12.10 `exc_resume`（KernelActor 代故障任务
                                        // 调用）。帧的 landing/栈界取自切片 D 的恢复跳板与专用栈。
                                        let (landing, stack_bottom, stack_top) =
                                            resume::resume_target();
                                        if prima_x86_64_kernel::bootstrap::record_resume_witness(
                                            landing,
                                            stack_bottom,
                                            stack_top,
                                        )
                                        .is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        if prima_x86_64_kernel::bootstrap::activate_init().is_err()
                                        {
                                            protocol::panic_event();
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                    }
                                    // 7-B：非探针 SMP 运行镜像——在引导状态、内核根与任务根
                                    // 就绪后启用运行期 TLB/停核协议，再放行等待中的 AP。
                                    #[cfg(all(
                                        feature = "smp-runtime",
                                        not(feature = "sched-percpu-probe"),
                                        not(feature = "shootdown-probe")
                                    ))]
                                    {
                                        if !prima_x86_64_kernel::preempt::start_time_counter() {
                                            protocol::smp_fail("smp-runtime-time-domain");
                                            serial::flush();
                                            qemu::exit(qemu::PANIC)
                                        }
                                        prima_x86_64_kernel::tlb::activate();
                                        prima_x86_64_ostd::sync::set_spin_hook(
                                            prima_x86_64_kernel::tlb::service_pending,
                                        );
                                        prima_x86_64_kernel::smp_runtime::release_aps();
                                    }
                                    #[cfg(feature = "gate-audit-probe")]
                                    prima_x86_64_kernel::bootstrap::gate_audit_probe::set_observer(
                                        audit_probe_record,
                                    );
                                    #[cfg(feature = "gate-probe")]
                                    prima_x86_64_kernel::bootstrap::gate_probe::enter(
                                        offset,
                                        gate_probe_exit,
                                    );
                                    #[cfg(not(feature = "gate-probe"))]
                                    {
                                        #[cfg(feature = "timestamp-probe")]
                                        {
                                            assert!(
                                                prima_x86_64_kernel::preempt::start_time_counter()
                                            );
                                            protocol::timestamp_ready(
                                                prima_x86_64_kernel::preempt::timestamp_hz()
                                                    .unwrap(),
                                            );
                                        }
                                        #[cfg(feature = "shootdown-probe")]
                                        {
                                            prima_x86_64_kernel::tlb::activate();
                                            prima_x86_64_ostd::sync::set_spin_hook(
                                                prima_x86_64_kernel::tlb::service_pending,
                                            );
                                            // DG-1：为期限等待建立统一时间源；失败即
                                            // 无法验证物理截止，直接拒绝。
                                            if !prima_x86_64_kernel::preempt::start_time_counter() {
                                                protocol::smp_fail("shootdown-time-domain");
                                                serial::flush();
                                                qemu::exit(qemu::PANIC)
                                            }
                                            match prima_x86_64_probe::shootdown_probe::run(offset) {
                                                Ok(witness)
                                                    if prima_x86_64_probe::shootdown_probe::evidence_ok(
                                                        &witness,
                                                    ) =>
                                                {
                                                    protocol::shootdown_ready(&witness);
                                                    protocol::smp_pass();
                                                    serial::flush();
                                                    qemu::exit(qemu::SUCCESS)
                                                }
                                                Ok(_) => {
                                                    protocol::smp_fail("shootdown-mismatch");
                                                    serial::flush();
                                                    qemu::exit(qemu::PANIC)
                                                }
                                                Err(reason) => {
                                                    protocol::smp_fail(reason);
                                                    serial::flush();
                                                    qemu::exit(qemu::PANIC)
                                                }
                                            }
                                        }
                                        #[cfg(all(
                                            not(feature = "shootdown-probe"),
                                            feature = "sched-percpu-probe"
                                        ))]
                                        {
                                            // DG-1：停核期限同样需要统一时间源。
                                            if !prima_x86_64_kernel::preempt::start_time_counter() {
                                                protocol::smp_fail("sched-time-domain");
                                                serial::flush();
                                                qemu::exit(qemu::PANIC)
                                            }
                                            prima_x86_64_probe::sched_probe::setup_and_enter(
                                                offset,
                                            );
                                        }
                                        #[cfg(all(
                                            not(feature = "shootdown-probe"),
                                            not(feature = "sched-percpu-probe")
                                        ))]
                                        prima_x86_64_kernel::user::enter();
                                    }
                                }
                                Err(_) => {
                                    protocol::page_table_error();
                                    serial::flush();
                                    qemu::exit(qemu::PANIC)
                                }
                            }
                        }
                        None => {
                            protocol::physical_map_error();
                            serial::flush();
                            qemu::exit(qemu::PANIC)
                        }
                    }
                }
                None => {
                    protocol::physical_map_error();
                    serial::flush();
                    qemu::exit(qemu::PANIC)
                }
            }
        }
        Err(error) => {
            protocol::memory_error(error);
            serial::flush();
            qemu::exit(qemu::PANIC)
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    serial::init();
    #[cfg(any(
        feature = "ipi-probe",
        feature = "tlb-probe",
        feature = "entry-percpu-probe",
        feature = "sched-percpu-probe"
    ))]
    prima_x86_64_probe::install();
    protocol::panic_event();
    #[cfg(feature = "gate-audit-probe")]
    prima_x86_64_kernel::bootstrap::gate_audit_probe::panic_evidence();
    #[cfg(feature = "smp-ap")]
    protocol::smp_panic_addr(prima_x86_64_kernel::smp::last_addr());
    if let Some(location) = info.location() {
        serial::write_bytes(b"[panic] ");
        serial::write_bytes(location.file().as_bytes());
        serial::write_bytes(b":");
        let mut line = location.line();
        let mut digits = [0u8; 10];
        let mut count = 0;
        loop {
            digits[count] = b'0' + (line % 10) as u8;
            line /= 10;
            count += 1;
            if line == 0 {
                break;
            }
        }
        for index in (0..count).rev() {
            serial::write_bytes(&digits[index..index + 1]);
        }
        serial::write_bytes(b"\n");
    }
    serial::flush();
    qemu::exit(qemu::PANIC)
}

#[cfg(feature = "gate-audit-probe")]
fn audit_probe_record(
    phase: &str,
    evidence: prima_x86_64_kernel::bootstrap::gate_audit_probe::Evidence,
) {
    use core::fmt::Write;
    struct Serial;
    impl Write for Serial {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            serial::write_bytes(text.as_bytes());
            Ok(())
        }
    }
    let d = evidence.diagnostic;
    let _ = writeln!(
        Serial,
        "S6AUDIT|{phase} site={};owner={};required={};used={};reserved={};unchanged=1",
        evidence.site, d.owner, d.required, d.used, d.reserved,
    );
}

/// P5-3b-3：BSP 收尾——输出每 CPU 队列/放置/唯一运行者与双核负载见证并退出。
#[cfg(feature = "sched-percpu-probe")]
extern "C" fn sched_probe_finish(cpu: usize) -> ! {
    if cpu != prima_x86_64_kernel::cpu::local::BSP {
        loop {
            prima_x86_64_ostd::arch::hlt();
        }
    }
    let witness = prima_x86_64_probe::sched_probe::witness();
    let exit = prima_x86_64_probe::sched_probe::exit_witness();
    let err = prima_x86_64_probe::sched_probe::stopperr_witness();
    let term = prima_x86_64_probe::sched_probe::termgate_witness();
    let blk = prima_x86_64_probe::sched_probe::blkexit_witness();
    if witness.evidence_ok()
        && exit.evidence_ok()
        && err.evidence_ok()
        && term.evidence_ok()
        && blk.evidence_ok()
    {
        protocol::stop_exit_ready(&exit);
        protocol::sched_ready(&witness);
        protocol::stopperr_ready(&err);
        protocol::termgate_ready(&term);
        protocol::blkexit_ready(&blk);
        protocol::smp_pass();
        serial::flush();
        qemu::exit(qemu::SUCCESS)
    } else {
        protocol::stop_exit_ready(&exit);
        protocol::sched_progress(&prima_x86_64_probe::sched_probe::progress());
        protocol::stopperr_ready(&err);
        protocol::termgate_ready(&term);
        protocol::blkexit_ready(&blk);
        let reason = if prima_x86_64_probe::sched_probe::timed_out() {
            "timeout"
        } else if prima_x86_64_probe::sched_probe::setup_step() != 0 {
            "root"
        } else if !exit.evidence_ok() {
            "exit"
        } else if !err.evidence_ok() {
            "exit-eagain"
        } else if !blk.evidence_ok() {
            "blkexit"
        } else if !term.evidence_ok() {
            "termgate"
        } else {
            "mismatch"
        };
        protocol::sched_fail(reason);
        serial::flush();
        qemu::exit(qemu::PANIC)
    }
}

/// P5-3b-2：每 CPU 用户探针收尾（AP 停放；BSP 汇总两面见证并退出）。
#[cfg(all(feature = "entry-percpu-probe", not(feature = "sched-percpu-probe")))]
extern "C" fn entry_probe_finish(cpu: usize) -> ! {
    if cpu != prima_x86_64_kernel::cpu::local::BSP {
        prima_x86_64_kernel::smp::mark_online(cpu as u32);
        loop {
            prima_x86_64_ostd::arch::hlt();
        }
    }
    if (0..prima_x86_64_kernel::cpu::local::MAX_CPUS)
        .any(prima_x86_64_probe::entry_probe::user_root_failed)
    {
        for cpu in 0..prima_x86_64_kernel::cpu::local::MAX_CPUS {
            if prima_x86_64_probe::entry_probe::user_root_failed(cpu) {
                protocol::entry_root_fail(
                    cpu,
                    prima_x86_64_probe::entry_probe::user_root_step(cpu),
                );
            }
        }
        protocol::entry_fail("user-root");
        serial::flush();
        qemu::exit(qemu::PANIC)
    }
    let (entry_witness, user) = prima_x86_64_probe::entry_probe::summarize();
    if entry_witness.evidence_ok() && user.evidence_ok() {
        protocol::entry_ready(&entry_witness);
        protocol::entry_user_ready(&user);
        protocol::smp_pass();
        serial::flush();
        qemu::exit(qemu::SUCCESS)
    } else {
        if entry_witness.evidence_ok() {
            protocol::entry_ready(&entry_witness);
        }
        protocol::entry_user_progress(&prima_x86_64_probe::entry_probe::user_progress());
        protocol::entry_fail("user-mismatch");
        serial::flush();
        qemu::exit(qemu::PANIC)
    }
}

#[cfg(feature = "gate-probe")]
extern "C" fn gate_probe_exit() -> ! {
    prima_x86_64_kernel::bootstrap::gate_probe::verify();
    if prima_x86_64_kernel::bootstrap::gate_probe::bench::selected() {
        prima_x86_64_kernel::bootstrap::gate_probe::bench::emit(serial::write_bytes);
    } else if let Some(case) = option_env!("PRIMA_GATE_CASE") {
        serial::write_bytes(b"S6MATRIX|case=");
        serial::write_bytes(case.as_bytes());
        serial::write_bytes(b";verified=1;state=1;audit=1\n");
    } else {
        serial::write_bytes(b"S6GATE|int80=1;fast=1;registers=1;signals=1;retry=1;output_failures=3;duplicate=1;orphan=1;admission=1;rejected=9;audit=1\n");
    }
    serial::flush();
    qemu::exit(qemu::SUCCESS)
}
