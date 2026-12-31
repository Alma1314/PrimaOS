use xtask::{aarch64, artifact_lock, lint};
mod compat;
mod gate_audit;
mod image;
#[cfg(feature = "libos-bench")]
mod libos_bench;
mod linux;
#[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean"))]
mod linux_proxy;
mod protocol;
mod qemu;
#[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean", test))]
mod routes;
#[cfg(feature = "linux-probe")]
mod stage6;

use std::{env, fs, process};

fn main() {
    if let Err(error) = run() {
        eprintln!("ERROR {error}");
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let command = args.next().ok_or_else(usage)?;
    let rest: Vec<String> = args.collect();

    if cfg!(feature = "gate-audit-probe") && command != "test-gate-audit" {
        return Err("gate-audit-probe images are only for test-gate-audit".to_owned());
    }

    if cfg!(feature = "gate-probe") && command != "test-gate" {
        return Err("gate-probe images are only for test-gate".to_owned());
    }
    if cfg!(feature = "libos-bench") && command != "test-libos-bench" {
        return Err("libos-bench images are only for test-libos-bench".into());
    }

    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask must be directly under the workspace root");
    let _artifact_guard = artifact_lock::acquire(workspace, &command)?;

    // 聚焦测试先编译 Linux 参考程序，不能依赖此前构建镜像创建输出目录。
    if command == "test" || command.starts_with("test-") {
        fs::create_dir_all(workspace.join("target/prima-os"))
            .map_err(|error| format!("failed to create test output directory: {error}"))?;
    }

    match command.as_str() {
        "test-libos-bench" => {
            require_no_args(&rest)?;
            #[cfg(feature = "libos-bench")]
            {
                libos_bench::test()
            }
            #[cfg(not(feature = "libos-bench"))]
            {
                Err("set PRIMA_LINUX_ELF and use --features libos-bench".into())
            }
        }
        "build-linux" => {
            require_no_args(&rest)?;
            #[cfg(feature = "linux-probe")]
            {
                stage6::build().map(|_| image::report_build_success())
            }
            #[cfg(not(feature = "linux-probe"))]
            {
                Err("set PRIMA_LINUX_ELF and use --features linux-probe".into())
            }
        }
        "test-linux" => {
            require_no_args(&rest)?;
            #[cfg(feature = "linux-probe")]
            {
                stage6::test()
            }
            #[cfg(not(feature = "linux-probe"))]
            {
                Err("set PRIMA_LINUX_ELF and use --features linux-probe".into())
            }
        }
        "test-linux-proxy" => {
            require_no_args(&rest)?;
            #[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean"))]
            {
                linux_proxy::test()
            }
            #[cfg(not(any(feature = "linux-probe", feature = "linux-proxy-lean")))]
            {
                Err("set PRIMA_LINUX_ELF and use --features linux-probe".into())
            }
        }
        "test-abi-isolation" => {
            require_no_args(&rest)?;
            #[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean"))]
            {
                linux_proxy::test_isolation()
            }
            #[cfg(not(any(feature = "linux-probe", feature = "linux-proxy-lean")))]
            {
                Err("set PRIMA_LINUX_ELF and use --features linux-probe".into())
            }
        }
        // 7-A 提交窗口死亡隔离：默认 C 客户端 + Store 崩溃窗口 + 双 personality。
        #[cfg(feature = "abi-joint")]
        "test-abi-joint" => {
            require_no_args(&rest)?;
            linux_proxy::test_joint()
        }
        "test-abi-crash" => {
            require_no_args(&rest)?;
            #[cfg(all(feature = "linux-proxy-lean", feature = "store-restart"))]
            {
                linux_proxy::test_abi_crash()
            }
            #[cfg(not(all(feature = "linux-proxy-lean", feature = "store-restart")))]
            {
                Err("test-abi-crash requires --features linux-proxy-lean,store-restart".into())
            }
        }
        #[cfg(feature = "linux-proxy-lean")]
        "test-abi-routes" => {
            require_no_args(&rest)?;
            routes::test_images(&workspace.join("target/prima-os"))
        }
        "test-abi-whitelist" => {
            require_no_args(&rest)?;
            #[cfg(feature = "linux-proxy-lean")]
            {
                linux_proxy::test_whitelist()
            }
            #[cfg(not(feature = "linux-proxy-lean"))]
            {
                Err(
                    "test-abi-whitelist requires --features linux-proxy-lean (lean proxy image)"
                        .into(),
                )
            }
        }
        "test-gate" => {
            require_no_args(&rest)?;
            if env::var("PRIMA_GATE_CASE").ok().as_deref() != option_env!("PRIMA_GATE_CASE") {
                return Err(
                    "runtime Gate case differs from compiled image; rebuild with cargo".into(),
                );
            }
            if !cfg!(feature = "gate-probe") {
                return Err("use --features gate-probe".into());
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_gate(&images.bios, round)?;
            }
            Ok(())
        }
        "test-gate-audit" => {
            require_no_args(&rest)?;
            let site = gate_audit::selected_site()?;
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_gate_audit(&images.bios, site, round)?;
            }
            Ok(())
        }
        "build" => {
            require_no_args(&rest)?;
            let _images = build_and_report()?;
            Ok(())
        }
        "test-domains" => {
            require_no_args(&rest)?;
            if env::var_os("PRIMA_STAGE6_DOMAINS").is_none() {
                return Err(
                    "test-domains requires PRIMA_STAGE6_DOMAINS=1 at cargo build time".to_owned(),
                );
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_domains(&images.bios, round)?;
            }
            Ok(())
        }
        "test-winpe" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "windows-pe-probe") || option_env!("PRIMA_WINPE_PROBE").is_none() {
                return Err(
                    "test-winpe requires PRIMA_WINPE_PROBE=1 and --features windows-pe-probe at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_winpe(&images.bios, round)?;
            }
            Ok(())
        }
        "test-smp" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "smp-probe") {
                return Err("test-smp requires --features smp-probe at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_smp(&images.bios, 2, round)?;
                qemu::run_bios_smp(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-smp-ap" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "smp-ap") {
                return Err("test-smp-ap requires --features smp-ap at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_smp_ap(&images.bios, 2, round)?;
                qemu::run_bios_smp_ap(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-gs" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "gs-probe") {
                return Err("test-gs requires --features gs-probe at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_gs(&images.bios, round)?;
            }
            Ok(())
        }
        "test-ipi" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "ipi-probe") {
                return Err("test-ipi requires --features ipi-probe at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_ipi(&images.bios, 2, round)?;
                qemu::run_bios_ipi(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-tlb" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "tlb-probe") {
                return Err("test-tlb requires --features tlb-probe at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_tlb(&images.bios, 2, round)?;
                qemu::run_bios_tlb(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-gs3" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "gs3-probe") {
                return Err("test-gs3 requires --features gs3-probe at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_gs3(&images.bios, 2, round)?;
                qemu::run_bios_gs3(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-entry" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "entry-percpu-probe") {
                return Err(
                    "test-entry requires --features entry-percpu-probe at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_entry(&images.bios, 2, round)?;
                qemu::run_bios_entry(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-shootdown" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "shootdown-probe") {
                return Err(
                    "test-shootdown requires --features shootdown-probe at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_shootdown(&images.bios, 2, round)?;
                qemu::run_bios_shootdown(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-sched" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "sched-percpu-probe") {
                return Err(
                    "test-sched requires --features sched-percpu-probe at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            for round in 1..=2 {
                qemu::run_bios_sched(&images.bios, 2, round)?;
                qemu::run_bios_sched(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "test-smp-runtime" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "smp-runtime") {
                return Err(
                    "test-smp-runtime requires --features smp-runtime at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            for round in 1..=xtask::regression_rounds()? {
                qemu::run_bios_smp_runtime(&images.bios, 2, round)?;
                qemu::run_bios_smp_runtime(&images.bios, 4, round)?;
            }
            Ok(())
        }
        #[cfg(feature = "smp-diagnostics")]
        "test-smp-diagnostics" => {
            require_no_args(&rest)?;
            qemu::diagnostics::test(&build_and_report()?.bios)
        }
        #[cfg(feature = "r1-p6-probe")]
        "test-r1-p6" => {
            require_no_args(&rest)?;
            let images = image::build_images_for_r1_p6()?;
            image::report_build_success();
            let mut failures = Vec::new();
            for round in 1..=2 {
                for smp in [2, 4] {
                    if let Err(error) = qemu::run_bios_r1_p6(&images.bios, smp, round) {
                        eprintln!("FAIL R1-P6 smp={smp} round={round}: {error}");
                        failures.push((smp, round));
                    }
                }
            }
            if failures.is_empty() {
                Ok(())
            } else {
                Err(format!("R1-P6 failed (smp, round): {failures:?}"))
            }
        }
        "test-smp-stress" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "smp-stress") {
                return Err(
                    "test-smp-stress requires --features smp-stress at cargo build time".to_owned(),
                );
            }
            let images = build_and_report()?;
            // With no AP draining IPC, the startup burst exercises sender
            // backpressure. Reserve sample zero outside the five benchmark runs.
            qemu::run_bios_smp_curve(&images.bios, 1, 0)?;
            for round in 1..=2 {
                qemu::run_bios_smp_stress(&images.bios, 2, round)?;
                qemu::run_bios_smp_stress(&images.bios, 4, round)?;
            }
            Ok(())
        }
        "bench-smp-runtime" => {
            let runs = smp_curve_runs(&rest)?;
            if !cfg!(feature = "smp-stress") {
                return Err(
                    "bench-smp-runtime requires --features smp-stress at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            for run in 1..=runs {
                for smp in [1u8, 2, 4] {
                    qemu::run_bios_smp_curve(&images.bios, smp, run)?;
                }
            }
            Ok(())
        }
        "run" => {
            require_no_args(&rest)?;
            let images = build_and_report()?;
            qemu::run_bios_interactive(&images.bios)
        }
        "test" => match rest.as_slice() {
            [] => test_boot_slice(None),
            [flag, name] if flag == "--case" => test_boot_slice(Some(name)),
            _ => Err("expected test [--case NAME]".into()),
        },
        "test-rust" => {
            let case = match rest.as_slice() {
                [] => None,
                [name] if matches!(name.as_str(), "R1" | "R2" | "R3") => Some(name.as_str()),
                _ => return Err(usage()),
            };
            test_rust_slice(case)
        }
        "test-tty" => {
            require_no_args(&rest)?;
            image::check_stage5_linux_ttyin()?;
            test_tty_rounds(image::build_images_for_ttyin()?)
        }
        "test-net" => {
            require_no_args(&rest)?;
            image::check_stage5_linux_net()?;
            test_program_rounds(
                image::build_images_for_net()?,
                "N1",
                image::NET_EXPECTED_STDOUT,
            )
        }
        // 7.1-A 诊断单项选择：按名只跑 ECHO_CASES 中的正式用例，复用原构建与两轮校验。
        "test-echo" => {
            let name = match rest.as_slice() {
                [name] => name.as_str(),
                _ => return Err(usage()),
            };
            let case = image::ECHO_CASES
                .iter()
                .find(|case| case.name == name)
                .ok_or_else(usage)?;
            image::build_images_for_echo(case.args)
                .and_then(|images| test_program_rounds(images, case.name, case.stdout))
        }
        "test-wait" => {
            let [name] = rest.as_slice() else {
                return Err(usage());
            };
            let (builder, stdout): (ImageBuilder, &[u8]) = match name.as_str() {
                "W1" => (image::build_images_for_wait, image::WAIT_EXPECTED_STDOUT),
                "W2" => (image::build_images_for_wait2, image::WAIT2_EXPECTED_STDOUT),
                "W3" => (image::build_images_for_futex, image::FUTEX_EXPECTED_STDOUT),
                _ => return Err(usage()),
            };
            test_program_rounds(builder()?, name, stdout)
        }
        "test-process" => {
            let case = match rest.as_slice() {
                [] => None,
                [name]
                    if matches!(
                        name.as_str(),
                        "W4" | "W5" | "W6" | "W7" | "W7b" | "W8" | "W9"
                    ) =>
                {
                    Some(name.as_str())
                }
                _ => return Err(usage()),
            };
            test_process_slice(case)
        }
        "test-vfs" => {
            let program = match rest.as_slice() {
                [] => None,
                [name] if matches!(name.as_str(), "V1" | "V2" | "V3" | "V4") => Some(name.as_str()),
                _ => return Err(usage()),
            };
            test_vfs_slice(program)
        }
        "test-async" => {
            require_no_args(&rest)?;
            test_async_slice()
        }
        // 7-D：Store 死会话槽回收（专用 revoke-probe 验收镜像）。
        "test-revoke" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "revoke-probe") {
                return Err(
                    "test-revoke requires --features revoke-probe at cargo build time".to_owned(),
                );
            }
            test_revoke_slice()
        }
        // DG-5-4b-3d：受管组管理器接入的机器见证。建组或任一服务 join 失败都会
        // 阻止端点创建，V5 恢复矩阵不可能通过；默认镜像不启用该 feature。
        "test-group" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "service-group") {
                return Err(
                    "test-group requires --features service-group at cargo build time".to_owned(),
                );
            }
            test_async_slice()?;
            println!("PASS GROUPPROBE manager=1 joins=all");
            Ok(())
        }
        // DG-5-4e：Store 进程重启、持久段重开与客户端重连（专用 feature 镜像）。
        "test-restart" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "store-restart") {
                return Err(
                    "test-restart requires --features store-restart at cargo build time".to_owned(),
                );
            }
            test_restart_slice()
        }
        // DG-5-2d：Store 恢复批冻结崩溃点故障注入（专用 store-restart 验收镜像）。
        "test-crash-points" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "store-restart") {
                return Err(
                    "test-crash-points requires --features store-restart at cargo build time"
                        .to_owned(),
                );
            }
            test_crash_points_slice()
        }
        // DG-5-4b-1：外部监督者启动接线（init 建监督者、监督者建管理器）的机器见证。
        "test-supervisor" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "service-supervisor") {
                return Err(
                    "test-supervisor requires --features service-supervisor at cargo build time"
                        .to_owned(),
                );
            }
            test_supervisor_slice()
        }
        // DG-5-4c：管理器崩溃后监督者销毁旧受管组并重启新 epoch；重启中再次崩溃
        // 在预算耗尽后有界停止（专用 supervisor-restart 镜像）。
        "test-supervisor-restart" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "supervisor-restart") {
                return Err(
                    "test-supervisor-restart requires --features supervisor-restart (service-supervisor + service-group) at cargo build time"
                        .to_owned(),
                );
            }
            test_supervisor_restart_slice()
        }
        // DG-5-4b-1：监督者检测管理器死亡（manager 自毁→监督者合成 FINISH 标记）。
        "test-supervisor-death" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "service-supervisor") {
                return Err(
                    "test-supervisor-death requires --features service-supervisor at cargo build time"
                        .to_owned(),
                );
            }
            test_supervisor_death_slice()
        }
        // DG-5-4d：矩阵中途注入监督者崩溃——已运行组件继续，管理器显式降级收尾。
        "test-supervisor-crash" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "service-supervisor") {
                return Err(
                    "test-supervisor-crash requires --features service-supervisor at cargo build time"
                        .to_owned(),
                );
            }
            test_supervisor_crash_slice()
        }
        // DG-5-4b-2：监督者持有 Store 段根、只映射派生移交，Store 重启再派生。
        "test-supervisor-store" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "supervisor-store") {
                return Err(
                    "test-supervisor-store requires --features supervisor-store (service-supervisor + store-restart) at cargo build time"
                        .to_owned(),
                );
            }
            test_supervisor_store_slice()
        }
        // DG-5-4b-2 + 4c：管理器重启后监督者保留 Store 段根并向新 epoch 再派生。
        "test-supervisor-store-restart" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "supervisor-store-restart") {
                return Err(
                    "test-supervisor-store-restart requires --features supervisor-store-restart (supervisor-restart + store-restart) at cargo build time"
                        .to_owned(),
                );
            }
            test_supervisor_store_restart_slice()
        }
        // DG-5-4c：管理器重启后新 epoch 重建服务/发布稳定名字，幸存客户端重连。
        "test-manager-recovery" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "manager-recovery") {
                return Err(
                    "test-manager-recovery requires --features manager-recovery at cargo build time"
                        .to_owned(),
                );
            }
            test_manager_recovery_slice()
        }
        // DG-5：监督者放弃重启/段移交失败后显式销毁 Store 四段根。
        "test-supervisor-release" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "supervisor-store-restart") {
                return Err(
                    "test-supervisor-release requires --features supervisor-store-restart at cargo build time"
                        .to_owned(),
                );
            }
            test_supervisor_release_slice()
        }
        // DG-7-1b：启动早期在真实 QEMU 内经授权 `IOPortRange` 能力枚举 PCI bus 0。
        "test-pci" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "pci-probe") {
                return Err("test-pci requires --features pci-probe at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            let mut baseline: Option<Vec<String>> = None;
            for run in 1..=2 {
                let output = qemu::run_bios_pci_capture(&images.bios)?;
                for expected in [
                    "PCI|probe=1",
                    "PCI|virtio=1",
                    "PCI|bars=",
                    "PCI|window=1;wdeny=1;wother=0",
                    "PCI|mram=00010102464c457f",
                    "PCI|mmio=30000000",
                    "PCI|mmap=1;mdeny=1;mbusy=1;munmap=1",
                    "PCI|dma=1;ddup=1;dbusy=1;drd=1;dunreg=1;ddrop=1",
                    "PCI|rng=1;rq=8;rlen=16;rok=1",
                    "PCI|vq=10;vfull=1;vbad=0",
                    "PCI|rst=1;rbad=1;reok=1",
                    "PCI|chain=1;clen=16",
                    "PCI|mix=1;mlen=8",
                    "PCI|irq=1;irqdrop=0;irqstorm=0",
                    "PCI|rbind=1;stale=1;irqrb=1;depoch=1",
                    "PCI|deny=1",
                    "PCI|done=1",
                ] {
                    if !output.contains(expected) {
                        return Err(format!(
                            "DG-7-1b run {run} missing witness {expected:?};\n{output}"
                        ));
                    }
                }
                let lines: Vec<String> = output
                    .lines()
                    .filter(|line| line.trim_start().starts_with("PCI|"))
                    .map(str::to_owned)
                    .collect();
                match &baseline {
                    Some(previous) if previous != &lines => {
                        return Err(format!(
                            "DG-7-1b run {run} PCI lines differ from run 1:\n{previous:?}\n{lines:?}"
                        ));
                    }
                    None => baseline = Some(lines),
                    _ => {}
                }
                println!("PASS qemu bios PCI run={run}");
            }
            Ok(())
        }
        // DRV-3a：独立设备测试调用，virtio-blk + 16 MiB 已知模式数据盘。
        "run-storage" => {
            let [disk] = rest.as_slice() else {
                return Err("usage: run-storage EXISTING_RAW_DATA_IMAGE".to_owned());
            };
            if !cfg!(feature = "disk-store") || cfg!(feature = "disk-test") {
                return Err(
                    "run-storage requires --features disk-store without disk-test".to_owned(),
                );
            }
            let images = build_and_report()?;
            qemu::run_bios_storage(&images.bios, std::path::Path::new(disk))
        }
        "test-storage" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "disk-test") {
                return Err("test-storage requires --features disk-test".to_owned());
            }
            let images = build_and_report()?;
            qemu::test_storage(&images.bios)
        }
        "test-blk" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "blk-probe") {
                return Err("test-blk requires --features blk-probe at cargo build time".to_owned());
            }
            let images = build_and_report()?;
            let mut baseline: Option<Vec<String>> = None;
            for run in 1..=2 {
                let output = qemu::run_bios_blk_capture(&images.bios)?;
                for expected in [
                    "BLK|probe=1",
                    "BLK|id=1af4:1042",
                    "BLK|queue=128",
                    "BLK|cap=32768",
                    "BLK|read=1;len=513;st=0",
                    "BLK|write=1;st=0;len=1",
                    "BLK|flush=1;len=1",
                    "BLK|reread=1;len=1025",
                    "BLK|bound=1;bst=1",
                    "BLK|ro=0;rej=0",
                    "BLK|wfault=1",
                    "BLK|timeout=1",
                    "BLK|reset=1;rvie=1;reok=1",
                    "BLK|multi=1;req=2",
                    "BLK|irq=1",
                    "iok=1",
                    "BLK|done=1",
                ] {
                    if !output.contains(expected) {
                        return Err(format!(
                            "DRV-3a run {run} missing witness {expected:?};\n{output}"
                        ));
                    }
                }
                let lines: Vec<String> = output
                    .lines()
                    .filter(|line| line.trim_start().starts_with("BLK|"))
                    .map(str::to_owned)
                    .collect();
                match &baseline {
                    Some(previous) if previous != &lines => {
                        return Err(format!(
                            "DRV-3a run {run} BLK lines differ from run 1:\n{previous:?}\n{lines:?}"
                        ));
                    }
                    None => baseline = Some(lines),
                    _ => {}
                }
                println!("PASS qemu bios BLK run={run}");
            }
            Ok(())
        }
        "test-virtio-net" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "net-probe") {
                return Err(
                    "test-virtio-net requires --features net-probe at cargo build time".to_owned(),
                );
            }
            let images = build_and_report()?;
            qemu::test_virtio_net(&images.bios)
        }
        "test-iommu" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "iommu-probe") {
                return Err(
                    "test-iommu requires --features iommu-probe at cargo build time".to_owned(),
                );
            }
            let images = build_and_report()?;
            qemu::test_iommu(&images.bios)
        }
        "test-driver-death" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "driver-death") {
                return Err(
                    "test-driver-death requires --features driver-death at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            qemu::test_driver_death(&images.bios)
        }
        "test-driver-death-r4" | "test-driver-manager-loss" => {
            require_no_args(&rest)?;
            if (command == "test-driver-manager-loss") != cfg!(feature = "driver-manager-loss") {
                return Err("test-driver-manager-loss and --features driver-manager-loss must be used together".into());
            }
            if !cfg!(feature = "driver-death-r4") {
                return Err(
                    "test-driver-death-r4 requires --features driver-death-r4 at cargo build time"
                        .to_owned(),
                );
            }
            let images = build_and_report()?;
            if cfg!(feature = "smp-runtime") {
                qemu::test_driver_death_r4(&images.bios, 2)?;
                qemu::test_driver_death_r4(&images.bios, 4)
            } else {
                qemu::test_driver_death_r4(&images.bios, 1)
            }
        }
        "test-boot-disk" => {
            require_no_args(&rest)?;
            if !cfg!(feature = "disk-test") {
                return Err("test-boot-disk requires --features disk-test".to_owned());
            }
            #[cfg(feature = "disk-test")]
            {
                let images = build_and_report()?;
                qemu::test_boot_disk(&images.bios)
            }
            #[cfg(not(feature = "disk-test"))]
            {
                Err("test-boot-disk requires --features disk-test".to_owned())
            }
        }
        "test-time" | "test-time-net" => {
            if command == "test-time-net" && !cfg!(feature = "network-time") {
                return Err("test-time-net requires network-time".into());
            }
            require_no_args(&rest)?;
            image::check_stage5_linux_time()?;
            test_program_rounds(
                image::build_images_for_time()?,
                "T1",
                image::TIME_EXPECTED_STDOUT,
            )
        }
        "test-musl" => match rest.as_slice() {
            [] => test_musl_slice(false),
            [flag] if flag == "--host-only" => test_musl_slice(true),
            _ => Err(usage()),
        },
        "test-aarch64" => {
            require_no_args(&rest)?;
            aarch64::test()
        }
        "test-dyn" => {
            require_no_args(&rest)?;
            test_dyn_slice()
        }
        "test-linux-dyn" => {
            require_no_args(&rest)?;
            #[cfg(feature = "linux-probe")]
            {
                stage6::test_dyn()
            }
            #[cfg(not(feature = "linux-probe"))]
            {
                Err("set PRIMA_LINUX_ELF and use --features linux-probe".into())
            }
        }
        "compat" => compat_command(&rest),
        "linux-trace" => linux_trace_command(&rest),
        "lint" => lint::lint_command(&rest),
        "tcb" => lint::tcb_command(&rest),
        _ => Err(usage()),
    }
}

fn build_and_report() -> Result<image::Images, String> {
    let images = image::build_images()?;
    image::report_build_success();
    Ok(images)
}

/// 与全量 test 共用原始验收；便于单独迭代文件系统而不重跑所有子系统。
fn test_vfs_slice(program: Option<&str>) -> Result<(), String> {
    if program.is_none() || program == Some("V1") {
        image::check_stage5_linux_vfs()?;
        test_program_rounds(
            image::build_images_for_vfs()?,
            "V1",
            image::VFS_EXPECTED_STDOUT,
        )?;
    }
    if program.is_none() || program == Some("V2") {
        image::check_stage5_linux_vfs2()?;
        test_program_rounds(
            image::build_images_for_vfs2()?,
            "V2",
            image::VFS2_EXPECTED_STDOUT,
        )?;
    }
    if program.is_none() || program == Some("V3") {
        image::check_stage5_linux_vfs3()?;
        test_program_rounds(
            image::build_images_for_vfs3()?,
            "V3",
            image::VFS3_EXPECTED_STDOUT,
        )?;
    }
    if program.is_none() || program == Some("V4") {
        image::check_stage5_linux_file_ext()?;
        test_program_rounds(
            image::build_images_for_file_ext()?,
            "V4",
            image::FILE_EXT_EXPECTED_STDOUT,
        )?;
    }
    Ok(())
}

/// Focused process acceptance, with the same validators and two-run IPC baseline as test.
fn test_process_slice(case: Option<&str>) -> Result<(), String> {
    if case.is_none() || case == Some("W4") {
        image::check_stage5_linux_pthread()?;
        test_program_rounds(
            image::build_images_for_pthread()?,
            "W4",
            image::PTHREAD_EXPECTED_STDOUT,
        )?;
    }
    if case.is_none() || case == Some("W5") {
        test_program_rounds(
            image::build_images_for_share()?,
            "W5",
            image::SHARE_EXPECTED_STDOUT,
        )?;
    }
    if case.is_none() || case == Some("W6") {
        image::check_stage5_linux_proc()?;
        test_program_rounds(
            image::build_images_for_proc()?,
            "W6",
            image::PROC_EXPECTED_STDOUT,
        )?;
    }
    if case.is_none() || case == Some("W7") {
        image::check_stage5_linux_exec()?;
        test_program_rounds(
            image::build_images_for_exec()?,
            "W7",
            image::EXEC_EXPECTED_STDOUT,
        )?;
    }
    if case.is_none() || case == Some("W7b") {
        image::check_stage5_linux_execve()?;
        test_program_rounds(
            image::build_images_for_execve()?,
            "W7b",
            image::EXECVE_EXPECTED_STDOUT,
        )?;
    }
    if case.is_none() || case == Some("W8") {
        image::check_stage5_linux_sig()?;
        test_program_rounds(
            image::build_images_for_sig()?,
            "W8",
            image::SIG_EXPECTED_STDOUT,
        )?;
    }
    if case.is_none() || case == Some("W9") {
        image::check_stage5_linux_sigact()?;
        test_program_rounds(
            image::build_images_for_sigact()?,
            "W9",
            image::SIGACT_EXPECTED_STDOUT,
        )?;
    }
    Ok(())
}

/// P3-3：v2 直连会话正反例矩阵；Prima-only，故断言 case 行而不是 Linux 差分。
fn test_async_slice() -> Result<(), String> {
    async_slice(false)
}

/// 7-D：Store 死会话槽回收。每一轮让一个独立 Task 打开自己的直连会话后
/// 不发送 CLOSE 直接退出；Store 的死亡扫描必须把 client/owner/async channel
/// 归还并允许超过每 Process 上限（8）的下一轮重新注册。
fn test_revoke_slice() -> Result<(), String> {
    let images = image::build_images_for_revoke()?;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("7-D revoke run {run} failed: {error}"))?;
        if !revoke_passed(&output) {
            return Err(format!("7-D revoke run {run} invalid witness;\n{output}"));
        }
        println!("PASS qemu bios REVOKE run={run}");
    }
    println!("PASS 7DREVOKE cases=1 runs=2");
    Ok(())
}

fn revoke_passed(output: &str) -> bool {
    !output.contains("S6PANIC|")
        && !output.contains("|event=panic|")
        && output
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("S9REVOKE"))
            .eq([
                "S9REVOKE|case=session_slots;status=0",
                "S9REVOKEDONE|fail=0",
            ])
}

fn test_dyn_slice() -> Result<(), String> {
    let images = image::build_images_for_dyn()?;
    let expected = core::str::from_utf8(image::DYN_NATIVE_EXPECTED_STDOUT)
        .map_err(|_| "invalid DYN expected output")?
        .trim_end();
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("7-E native dynamic run {run} failed: {error}"))?;
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!("7-E native dynamic run {run} panicked;\n{output}"));
        }
        let observed: Vec<&str> = output
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("DYN|"))
            .collect();
        if observed != [expected] {
            return Err(format!(
                "7-E native dynamic run {run} mismatch: expected {expected:?} observed {observed:?};\n{output}"
            ));
        }
        println!("PASS qemu bios DYN run={run}");
    }
    println!("PASS 7EDYN path=native cases=6 runs=2");
    Ok(())
}

#[test]
fn revoke_requires_one_ordered_success_pair() {
    let ok = "S9REVOKE|case=session_slots;status=0\nS9REVOKEDONE|fail=0\n";
    assert!(revoke_passed(ok));
    assert!(!revoke_passed(&ok.repeat(2)));
    assert!(!revoke_passed(&ok.replace("fail=0", "fail=01")));
    assert!(!revoke_passed(&format!(
        "S9REVOKE|case=session_slots;status=1\n{ok}"
    )));
}

/// DG-5-4e：同一矩阵附加 Store 进程重启/重连用例（`store-restart` feature 镜像）。
fn test_restart_slice() -> Result<(), String> {
    async_slice(true)
}

const ASYNC_CASES: &[&str] = &[
    "S9ASYNC|case=open;status=0",
    "S9ASYNC|case=merged;status=0",
    "S9ASYNC|case=full;status=0",
    "S9ASYNC|case=replay;status=0",
    "S9ASYNC|case=rewind;status=0",
    "S9ASYNC|case=reserved;status=0",
    "S9ASYNC|case=cancel;status=0",
    "S9ASYNC|case=fair;status=0",
    "S9ASYNC|case=death;status=0",
    "S9ASYNC|case=recovery;status=0",
    "S9ASYNC|case=recovery_controls;status=0",
    "S9ASYNC|case=recovery_reconnect;status=0",
    "S9ASYNC|case=close;status=0",
    "S9ASYNCDONE|fail=0",
];

fn async_slice(restart: bool) -> Result<(), String> {
    const CASES: &[&str] = ASYNC_CASES;
    let extra = ["S9ASYNC|case=recovery_restart;status=0"];
    let images = image::build_images_for_async()?;
    let mut baseline: Option<Vec<String>> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("P3 async run {run} failed: {error}"))?;
        for expected in CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "P3 async run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        if restart {
            for expected in extra {
                if !output.contains(expected) {
                    return Err(format!(
                        "DG-5 restart run {run} missing witness {expected:?};\n{output}"
                    ));
                }
            }
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "P3 async case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!("P3 async run {run} panicked;\n{output}"));
        }
        println!("PASS qemu bios V5 run={run}");
    }
    if restart {
        println!("PASS DG5RESTART cases=14 runs=2");
    } else {
        println!("PASS P3ASYNC cases=13 runs=2");
    }
    Ok(())
}

/// DG-5-2d：Store 恢复批冻结崩溃点故障注入（QEMU）。
///
/// 镜像在同一 Store 持久段上依次崩溃于五个冻结窗口：受理前、受理后副作用前、
/// Effect 后执行前、执行后结果前、Result 后回复前。每轮重启后探针以同一 Task
/// cookie 重连，按窗口断言查询出口（NotFound/InProgress/Unknown/Complete）、
/// 重试结局（执行一次/Unknown 不重放/StaleHandle ESTALE）与副作用是否存在。
fn test_crash_points_slice() -> Result<(), String> {
    const WINDOWS: [&str; 5] = [
        "S9ASYNC|case=crash_before_admit;status=0",
        "S9ASYNC|case=crash_after_admit;status=0",
        "S9ASYNC|case=crash_after_effect;status=0",
        "S9ASYNC|case=crash_after_exec;status=0",
        "S9ASYNC|case=crash_after_result;status=0",
    ];
    let images = image::build_images_for_async_crash_points()?;
    for run in 1..=2 {
        let output = qemu::run_recovery_capture(&images.bios)
            .map_err(|error| format!("DG-5 crash points run {run} failed: {error}"))?;
        let cases: Vec<_> = output
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("S9ASYNC"))
            .collect();
        let expected = WINDOWS.into_iter().chain([
            "S9ASYNC|case=crash_points_dynamic_tls;status=0",
            "S9ASYNCDONE|fail=0",
        ]);
        if !cases.iter().copied().eq(expected) {
            return Err(format!(
                "DG-5 crash points run {run} unexpected stream: {cases:?};\n{output}"
            ));
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!("DG-5 crash points run {run} panicked;\n{output}"));
        }
        println!("PASS qemu bios crash-points run={run}");
    }
    println!("PASS DG5CRASHPOINTS cases=6 runs=2");
    Ok(())
}

/// DG-5-4b-1：监督者启动接线。复用 V5 异步矩阵证明完整服务栈仍可用，并校验
/// `init` 收到的 HELLO 携带监督者下发的 manager cap：低 8 位是共享 trace 中的管理器
/// self_id，bits 16..23 是监督者 Task id；TASKCAP 多出的 live Task 即监督者本身。
fn test_supervisor_slice() -> Result<(), String> {
    let images = image::build_images_for_async()?;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("DG-5 supervisor run {run} failed: {error}"))?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let (manager_id, supervisor_id) = supervisor_witness(&output)?;
        if supervisor_id <= 1 || manager_id <= 1 || supervisor_id == manager_id {
            return Err(format!(
                "DG-5 supervisor ids invalid: manager={manager_id} supervisor={supervisor_id}"
            ));
        }
        if supervisor_id >= manager_id {
            return Err(format!(
                "DG-5 supervisor id {supervisor_id} must precede manager id {manager_id} in creation order"
            ));
        }
        if let Some(old) = witness {
            if old != (manager_id, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor ids differ across runs: {old:?} vs ({manager_id}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 supervisor case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!("DG-5 supervisor run {run} panicked;\n{output}"));
        }
        println!("PASS qemu bios supervisor run={run}");
    }
    let (manager_id, supervisor_id) = witness.unwrap_or((0, 0));
    println!("PASS DG5SUPERVISOR cases=13 runs=2 manager={manager_id} supervisor={supervisor_id}");
    Ok(())
}

/// DG-5-4b-1：管理器在异步矩阵完成后按 C probe 请求自毁；监督者检测 cookie 死亡
/// 并向 init 合成带 `0xDEAD` 标记的 FINISH（低 48 位含监督者 id），init 将其存入
/// 既有回执槽 Y+760 后正常陷入内核。
fn test_supervisor_death_slice() -> Result<(), String> {
    let images = image::build_images_for_async_supervisor_death()?;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("DG-5 supervisor death run {run} failed: {error}"))?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor death run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let finish = parse_y_u64(&output, 760)?;
        if finish & 0xffff_0000_0000_0000 != 0x5E59_0000_0000_0000
            || (finish >> 32) & 0xffff != 0xDEAD
            || (finish >> 8) & 0xff != supervisor_id
        {
            return Err(format!(
                "DG-5 supervisor death FINISH marker 0x{finish:x} must encode tag/finish, 0xDEAD and supervisor id {supervisor_id}"
            ));
        }
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("dead=0")
            || !taskcap.contains("root_cleared=0")
            || !taskcap.contains("tasks=13")
        {
            return Err(format!(
                "DG-5 supervisor death TASKCAP must show live C probe after manager death: {taskcap}"
            ));
        }
        if let Some(old) = witness {
            if old != (manager_id, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor death ids differ across runs: {old:?} vs ({manager_id}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 supervisor death case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 supervisor death run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios supervisor-death run={run}");
    }
    let (manager_id, supervisor_id) = witness.unwrap_or((0, 0));
    println!(
        "PASS DG5SUPERVISORDEATH cases=13 runs=2 manager={manager_id} supervisor={supervisor_id} tasks=13"
    );
    Ok(())
}

/// DG-5-4d：矩阵中途注入监督者崩溃。管理器确认监督者 cookie 失效后才签认，
/// 其余异步用例随后在监督者已死亡时继续通过；收尾时管理器用监督者临终移交的
/// init 回发凭据直发带 `0xDE6D` 降级标记的 FINISH，且没有重启监督者或管理器。
fn test_supervisor_crash_slice() -> Result<(), String> {
    const FINISH_TAG: u64 = 0x5E59_0000_0000_0000;
    const DEGRADED_MARKER: u64 = 0xDE6D;
    let images = image::build_images_for_async_supervisor_crash()?;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("DG-5 supervisor crash run {run} failed: {error}"))?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor crash run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let crash_case = "S9ASYNC|case=supervisor_crash;status=0";
        let Some(crash_at) = output.find(crash_case) else {
            return Err(format!(
                "DG-5 supervisor crash run {run} missing {crash_case:?};\n{output}"
            ));
        };
        let Some(merged_at) = output.find("S9ASYNC|case=merged;status=0") else {
            return Err(format!(
                "DG-5 supervisor crash run {run} missing post-crash merged case;\n{output}"
            ));
        };
        if crash_at >= merged_at {
            return Err(
                "DG-5 supervisor crash injection must precede remaining async cases".to_owned(),
            );
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let finish = parse_y_u64(&output, 760)?;
        if finish & 0xffff_0000_0000_0000 != FINISH_TAG
            || (finish >> 32) & 0xffff != DEGRADED_MARKER
            || (finish >> 16) & 0xff != manager_id
            || (finish >> 8) & 0xff != supervisor_id
        {
            return Err(format!(
                "DG-5 supervisor crash FINISH marker 0x{finish:x} must encode tag/finish, 0x{DEGRADED_MARKER:x} degraded marker, manager id {manager_id} and supervisor id {supervisor_id}"
            ));
        }
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("tasks=12") {
            return Err(format!(
                "DG-5 supervisor crash TASKCAP must leave 12 live tasks (no restarted supervisor): {taskcap}"
            ));
        }
        if let Some(old) = witness {
            if old != (manager_id, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor crash ids differ across runs: {old:?} vs ({manager_id}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 supervisor crash case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 supervisor crash run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios supervisor-crash run={run}");
    }
    let (manager_id, supervisor_id) = witness.unwrap_or((0, 0));
    println!(
        "PASS DG5SUPERVISORCRASH cases=13 runs=2 manager={manager_id} supervisor={supervisor_id} tasks=12"
    );
    Ok(())
}

/// DG-5-4b-2：监督者持有 Store 26 页控制段与 3×128 页卷块根，只派生仅映射
/// 副本移交管理器；Store 任务替换时管理器请求监督者从同一根再派生。V5 矩阵
/// 追加 `recovery_restart`（持久卷/WAL/旧句柄规则）与 `supervisor_store` 所有权签认。
fn test_supervisor_store_slice() -> Result<(), String> {
    let images = image::build_images_for_async_supervisor_store()?;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("DG-5 supervisor store run {run} failed: {error}"))?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor store run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        for expected in [
            "S9ASYNC|case=recovery_restart;status=0",
            "S9ASYNC|case=supervisor_store;status=0",
        ] {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor store run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("tasks=13") {
            return Err(format!(
                "DG-5 supervisor store TASKCAP must keep 13 live tasks (supervisor + services): {taskcap}"
            ));
        }
        if let Some(old) = witness {
            if old != (manager_id, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor store ids differ across runs: {old:?} vs ({manager_id}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 supervisor store case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 supervisor store run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios supervisor-store run={run}");
    }
    let (manager_id, supervisor_id) = witness.unwrap_or((0, 0));
    println!(
        "PASS DG5SUPERVISORSTORE cases=15 runs=2 manager={manager_id} supervisor={supervisor_id} tasks=13"
    );
    Ok(())
}

/// DG-5-4b-2 + 4c：restart 镜像同时启用 supervisor-store。旧 epoch 1 的矩阵
/// （含 recovery_restart 的监督者再派生）通过后管理器自毁；监督者销毁旧组、
/// 保留 Store 段根并启动 epoch 2，向新管理器重新派生四个段副本。新管理器收齐
/// 后签认，监督者 FINISH 标记 restarts 字节置高位 `0x81`（1 次重启 + 已再派生）。
fn test_supervisor_store_restart_slice() -> Result<(), String> {
    const FINISH_TAG: u64 = 0x5E59_0000_0000_0000;
    const RESTART_MARKER: u64 = 0x5245;
    let images = image::build_images_for_async_supervisor_store_restart()?;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios)
            .map_err(|error| format!("DG-5 supervisor store-restart run {run} failed: {error}"))?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor store-restart run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let expected_extra = "S9ASYNC|case=recovery_restart;status=0";
        if !output.contains(expected_extra) {
            return Err(format!(
                "DG-5 supervisor store-restart run {run} missing witness {expected_extra:?};\n{output}"
            ));
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let finish = parse_y_u64(&output, 760)?;
        if finish & 0xffff_0000_0000_0000 != FINISH_TAG {
            return Err(format!(
                "DG-5 supervisor store-restart FINISH payload 0x{finish:x} lacks FINISH tag"
            ));
        }
        let marker = (finish >> 32) & 0xffff;
        let epoch = (finish >> 24) & 0xff;
        let new_manager = (finish >> 16) & 0xff;
        let supervisor = (finish >> 8) & 0xff;
        let restarts = finish & 0xff;
        if marker != RESTART_MARKER
            || epoch != 2
            || restarts != 0x81
            || supervisor != supervisor_id
            || new_manager <= 1
            || new_manager == manager_id
            || new_manager == supervisor
        {
            return Err(format!(
                "DG-5 supervisor store-restart marker 0x{finish:x} must encode marker=0x{RESTART_MARKER:x} epoch=2 restarts=0x81 (1 restart + supervisor store ready) supervisor={supervisor_id} and a new manager id != {manager_id}"
            ));
        }
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("dead=1")
            || !taskcap.contains("root_cleared=1")
            || !taskcap.contains("tasks=6")
        {
            return Err(format!(
                "DG-5 supervisor store-restart TASKCAP must destroy the old group (C probe dead=1, tasks=6 after one new manager): {taskcap}"
            ));
        }
        if let Some(old) = witness {
            if old != (manager_id, new_manager, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor store-restart ids differ across runs: {old:?} vs ({manager_id}, {new_manager}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, new_manager, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 supervisor store-restart case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 supervisor store-restart run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios supervisor-store-restart run={run}");
    }
    let (manager_id, new_manager, supervisor_id) = witness.unwrap_or((0, 0, 0));
    println!(
        "PASS DG5SUPERVISORSTORERESTART cases=14 runs=2 manager={manager_id}->{new_manager} supervisor={supervisor_id} tasks=6"
    );
    Ok(())
}

fn manager_recovery_cases_match(output: &str) -> bool {
    let (before_close, finish) = ASYNC_CASES.split_at(ASYNC_CASES.len() - 2);
    let recovery = [
        "S9ASYNC|case=recovery_restart;status=0",
        "S9ASYNC|case=manager_restart_dynamic_tls;status=0",
    ];
    output
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("S9ASYNC"))
        .eq(before_close.iter().chain(&recovery).chain(finish).copied())
}

#[test]
fn manager_recovery_rejects_failed_or_duplicate_fairness() {
    let stream = ASYNC_CASES.join("\n").replace(
        "S9ASYNC|case=close",
        "S9ASYNC|case=recovery_restart;status=0\nS9ASYNC|case=manager_restart_dynamic_tls;status=0\nS9ASYNC|case=close",
    );
    assert!(manager_recovery_cases_match(&stream));
    assert!(!manager_recovery_cases_match(
        &stream.replace("fair;status=0", "fair;status=01")
    ));
    assert!(!manager_recovery_cases_match(&format!(
        "{stream}\nS9ASYNC|case=fair;status=0"
    )));
}

/// DG-5-4c：管理器重启后新 epoch 重建服务栈并在 Store 就绪后发布稳定名字；
/// 幸存客户端重新解析新授权、同 Task cookie 重连、查询旧结果、重放旧 OPEN 得
/// ESTALE、旧 fd 失效、新批成功、重复提交去重且旧文件内容保留。监督者只在
/// 客户端完成且 Store 就绪后发送 FINISH 标记（restarts 高位 0xC0）。
fn test_manager_recovery_slice() -> Result<(), String> {
    const FINISH_TAG: u64 = 0x5E59_0000_0000_0000;
    const RESTART_MARKER: u64 = 0x5245;
    let images = image::build_images_for_async_manager_recovery()?;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_recovery_capture(&images.bios)
            .map_err(|error| format!("DG-5 manager recovery run {run} failed: {error}"))?;
        if !manager_recovery_cases_match(&output) {
            return Err(format!(
                "DG-5 manager recovery run {run} unexpected case sequence or status;\n{output}"
            ));
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let finish = parse_y_u64(&output, 760)?;
        if finish & 0xffff_0000_0000_0000 != FINISH_TAG {
            return Err(format!(
                "DG-5 manager recovery FINISH payload 0x{finish:x} lacks FINISH tag"
            ));
        }
        let marker = (finish >> 32) & 0xffff;
        let epoch = (finish >> 24) & 0xff;
        let new_manager = (finish >> 16) & 0xff;
        let supervisor = (finish >> 8) & 0xff;
        let restarts = finish & 0xff;
        if marker != RESTART_MARKER
            || epoch != 2
            || restarts != 0xc0
            || supervisor != supervisor_id
            || new_manager <= 1
            || new_manager == manager_id
            || new_manager == supervisor
        {
            return Err(format!(
                "DG-5 manager recovery marker 0x{finish:x} must encode marker=0x{RESTART_MARKER:x} epoch=2 restarts=0xc0 (store ready + recovery done, budget reset) supervisor={supervisor_id} and a new manager id != {manager_id};\n{output}"
            ));
        }
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("dead=0") || !taskcap.contains("root_cleared=0") {
            return Err(format!(
                "DG-5 manager recovery must keep the surviving client task alive (TASKCAP dead=0 root_cleared=0): {taskcap}"
            ));
        }
        let tasks = taskcap
            .split_once("tasks=")
            .and_then(|(_, rest)| rest.split(';').next())
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| {
                format!("DG-5 manager recovery missing TASKCAP tasks count: {taskcap}")
            })?;
        if tasks != 11 {
            return Err(format!(
                "DG-5 manager recovery must rebuild the base services + tty and keep the client alive (TASKCAP tasks=11): {taskcap}"
            ));
        }
        if let Some(old) = witness {
            if old != (manager_id, new_manager, supervisor_id) {
                return Err(format!(
                    "DG-5 manager recovery ids differ across runs: {old:?} vs ({manager_id}, {new_manager}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, new_manager, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 manager recovery case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 manager recovery run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios manager-recovery run={run}");
    }
    let (manager_id, new_manager, supervisor_id) = witness.unwrap_or((0, 0, 0));
    println!(
        "PASS DG5MANAGERRECOVERY cases=15 runs=2 manager={manager_id}->{new_manager} supervisor={supervisor_id}"
    );
    Ok(())
}

/// DG-5：监督者停止后显式销毁 Store 四段根。两组专用镜像各跑两轮：
/// - budget：管理器反复自毁耗尽重启预算；
/// - handoff_fail：重启实例的 Store 段移交被注入失败，按预算有界停止。
///   两种停止标记的 manager 字段置高位 `0x80` 表示四段根全部销毁成功。
fn test_supervisor_release_slice() -> Result<(), String> {
    let budget_images = image::build_images_for_async_supervisor_budget()?;
    check_supervisor_release_image("budget", &budget_images, 6, 5)?;
    let fail_images = image::build_images_for_async_supervisor_handoff_fail()?;
    check_supervisor_release_image("handoff-fail", &fail_images, 1, 0)?;
    Ok(())
}

fn check_supervisor_release_image(
    label: &str,
    images: &image::Images,
    expect_epoch: u64,
    expect_tasks: u64,
) -> Result<(), String> {
    const FINISH_TAG: u64 = 0x5E59_0000_0000_0000;
    const STOP_MARKER: u64 = 0x5B70;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&images.bios).map_err(|error| {
            format!("DG-5 supervisor release {label} run {run} failed: {error}")
        })?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor release {label} run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let finish = parse_y_u64(&output, 760)?;
        if finish & 0xffff_0000_0000_0000 != FINISH_TAG {
            return Err(format!(
                "DG-5 supervisor release {label} FINISH payload 0x{finish:x} lacks FINISH tag"
            ));
        }
        let marker = (finish >> 32) & 0xffff;
        let epoch = (finish >> 24) & 0xff;
        let manager_field = (finish >> 16) & 0xff;
        let supervisor = (finish >> 8) & 0xff;
        let reason = finish & 0xff;
        if marker != STOP_MARKER
            || epoch != expect_epoch
            || manager_field & 0x80 == 0
            || manager_field & 0x7f <= 1
            || supervisor != supervisor_id
            || reason != 1
        {
            return Err(format!(
                "DG-5 supervisor release {label} marker 0x{finish:x} must encode marker=0x{STOP_MARKER:x} epoch={expect_epoch} released=0x80 manager>1 supervisor={supervisor_id} reason=RestartsExhausted(1);\n{output}"
            ));
        }
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("dead=1") || !taskcap.contains("root_cleared=1") {
            return Err(format!(
                "DG-5 supervisor release {label} must destroy the old group: {taskcap}"
            ));
        }
        if expect_tasks != 0 && !taskcap.contains(&format!("tasks={expect_tasks}")) {
            return Err(format!(
                "DG-5 supervisor release {label} TASKCAP must keep tasks={expect_tasks}: {taskcap}"
            ));
        }
        let last_manager = manager_field & 0x7f;
        if let Some(old) = witness {
            if old != (manager_id, last_manager, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor release {label} ids differ across runs: {old:?} vs ({manager_id}, {last_manager}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, last_manager, supervisor_id));
        }
        let observed: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &observed {
                return Err(format!(
                    "DG-5 supervisor release {label} case stream differs across runs: {previous:?} vs {observed:?}"
                ));
            }
        } else {
            baseline = Some(observed);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 supervisor release {label} run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios supervisor-release-{label} run={run}");
    }
    let (manager_id, last_manager, supervisor_id) = witness.unwrap_or((0, 0, 0));
    println!(
        "PASS DG5SUPERVISORRELEASE kind={label} runs=2 manager={manager_id} last={last_manager} supervisor={supervisor_id} released=1"
    );
    Ok(())
}

/// DG-5-4c：管理器重启注入。两组专用镜像各跑两轮：
/// - restart：V5 矩阵后管理器自毁；监督者销毁旧受管组（C probe 为成员），按预算
///   以新 epoch 创建新管理器；Y+760 记录重启标记（epoch 2/新管理器 id/重启次数 1）。
/// - budget：重启出的管理器在服务重建前再次自毁，直到 5 次重启预算耗尽；
///   Y+760 记录有界停止标记（RestartsExhausted，最后 epoch 6），不再发布第 7 个实例。
fn test_supervisor_restart_slice() -> Result<(), String> {
    const FINISH_TAG: u64 = 0x5E59_0000_0000_0000;
    const RESTART_MARKER: u64 = 0x5245;
    const STOP_MARKER: u64 = 0x5B70;
    let restart_images = image::build_images_for_async_supervisor_restart()?;
    let mut baseline: Option<Vec<String>> = None;
    let mut witness: Option<(u64, u64)> = None;
    let mut restart_summary: Option<(u64, u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&restart_images.bios)
            .map_err(|error| format!("DG-5 supervisor restart run {run} failed: {error}"))?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor restart run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let finish = parse_y_u64(&output, 760)?;
        if finish & 0xffff_0000_0000_0000 != FINISH_TAG {
            return Err(format!(
                "DG-5 supervisor restart FINISH payload 0x{finish:x} lacks FINISH tag"
            ));
        }
        let marker = (finish >> 32) & 0xffff;
        let epoch = (finish >> 24) & 0xff;
        let new_manager = (finish >> 16) & 0xff;
        let supervisor = (finish >> 8) & 0xff;
        let restarts = finish & 0xff;
        if marker != RESTART_MARKER
            || epoch != 2
            || restarts != 1
            || supervisor != supervisor_id
            || new_manager <= 1
            || new_manager == supervisor
        {
            return Err(format!(
                "DG-5 supervisor restart marker 0x{finish:x} must encode marker=0x{RESTART_MARKER:x} epoch=2 restarts=1 supervisor={supervisor_id} and a live new manager id"
            ));
        }
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("dead=1")
            || !taskcap.contains("root_cleared=1")
            || !taskcap.contains("tasks=6")
        {
            return Err(format!(
                "DG-5 supervisor restart TASKCAP must destroy the old group (C probe dead=1, tasks=6 after one new manager): {taskcap}"
            ));
        }
        if let Some(old) = witness {
            if old != (manager_id, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor restart ids differ across runs: {old:?} vs ({manager_id}, {supervisor_id})"
                ));
            }
        } else {
            witness = Some((manager_id, supervisor_id));
        }
        if let Some(old) = restart_summary {
            if old != (manager_id, new_manager, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor restart marker differs across runs: {old:?} vs ({manager_id}, {new_manager}, {supervisor_id})"
                ));
            }
        } else {
            restart_summary = Some((manager_id, new_manager, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 supervisor restart case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 supervisor restart run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios supervisor-restart run={run}");
    }
    let budget_images = image::build_images_for_async_supervisor_budget()?;
    let mut budget_baseline: Option<Vec<String>> = None;
    let mut budget_witness: Option<(u64, u64)> = None;
    let mut budget_summary: Option<(u64, u64, u64)> = None;
    for run in 1..=2 {
        let output = qemu::run_bios_probe_capture(&budget_images.bios)
            .map_err(|error| format!("DG-5 supervisor budget run {run} failed: {error}"))?;
        for expected in ASYNC_CASES {
            if !output.contains(expected) {
                return Err(format!(
                    "DG-5 supervisor budget run {run} missing witness {expected:?};\n{output}"
                ));
            }
        }
        let (manager_id, supervisor_id) = supervisor_hello(&output)?;
        let finish = parse_y_u64(&output, 760)?;
        if finish & 0xffff_0000_0000_0000 != FINISH_TAG {
            return Err(format!(
                "DG-5 supervisor budget FINISH payload 0x{finish:x} lacks FINISH tag"
            ));
        }
        let marker = (finish >> 32) & 0xffff;
        let epoch = (finish >> 24) & 0xff;
        let last_manager = (finish >> 16) & 0xff;
        let supervisor = (finish >> 8) & 0xff;
        let reason = finish & 0xff;
        if marker != STOP_MARKER
            || epoch != 6
            || last_manager <= 1
            || last_manager == supervisor
            || supervisor != supervisor_id
            || reason != 1
        {
            return Err(format!(
                "DG-5 supervisor budget marker 0x{finish:x} must encode marker=0x{STOP_MARKER:x} epoch=6 supervisor={supervisor_id} reason=RestartsExhausted(1)"
            ));
        }
        let taskcap = supervisor_taskcap(&output)?;
        if !taskcap.contains("dead=1")
            || !taskcap.contains("root_cleared=1")
            || !taskcap.contains("tasks=5")
        {
            return Err(format!(
                "DG-5 supervisor budget TASKCAP must leave no manager after exhaustion (C probe dead=1, tasks=5): {taskcap}"
            ));
        }
        if let Some(old) = budget_witness {
            if old != (manager_id, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor budget ids differ across runs: {old:?} vs ({manager_id}, {supervisor_id})"
                ));
            }
        } else {
            budget_witness = Some((manager_id, supervisor_id));
        }
        if let Some(old) = budget_summary {
            if old != (manager_id, last_manager, supervisor_id) {
                return Err(format!(
                    "DG-5 supervisor budget marker differs across runs: {old:?} vs ({manager_id}, {last_manager}, {supervisor_id})"
                ));
            }
        } else {
            budget_summary = Some((manager_id, last_manager, supervisor_id));
        }
        let cases: Vec<String> = output
            .lines()
            .filter(|line| line.trim_start().starts_with("S9ASYNC"))
            .map(str::to_owned)
            .collect();
        if let Some(previous) = &budget_baseline {
            if previous != &cases {
                return Err(format!(
                    "DG-5 supervisor budget case stream differs across runs: {previous:?} vs {cases:?}"
                ));
            }
        } else {
            budget_baseline = Some(cases);
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "DG-5 supervisor budget run {run} panicked;\n{output}"
            ));
        }
        println!("PASS qemu bios supervisor-budget run={run}");
    }
    let (old_manager, new_manager, supervisor) = restart_summary.unwrap_or((0, 0, 0));
    let (budget_manager, last_manager, budget_supervisor) = budget_summary.unwrap_or((0, 0, 0));
    println!(
        "PASS DG5SUPERVISORRESTART restart=1 budget=1 runs=2 manager={old_manager}->{new_manager} supervisor={supervisor} budget_manager={budget_manager} last={last_manager} budget_supervisor={budget_supervisor}"
    );
    Ok(())
}

fn supervisor_witness(output: &str) -> Result<(u64, u64), String> {
    let ids = supervisor_identity(output)?;
    let taskcap = supervisor_taskcap(output)?;
    if !taskcap.contains("tasks=13") {
        return Err(format!(
            "supervisor feature must leave 13 live tasks (default 12 + supervisor): {taskcap}"
        ));
    }
    Ok(ids)
}

fn supervisor_hello(output: &str) -> Result<(u64, u64), String> {
    const SERVICEMGR_HELLO_TAG: u64 = 0x5E56_0000_0000_0000;
    let hello = parse_y_u64(output, 792)?;
    if hello & 0xffff_0000_0000_0000 != SERVICEMGR_HELLO_TAG {
        return Err(format!(
            "supervisor HELLO payload 0x{hello:x} lacks SERVICEMGR_HELLO_TAG"
        ));
    }
    Ok((hello & 0xff, (hello >> 16) & 0xff))
}

fn supervisor_identity(output: &str) -> Result<(u64, u64), String> {
    const EVENT_SERVICEMGR: u64 = 5;
    let (manager_id, supervisor_id) = supervisor_hello(output)?;
    let trace = output
        .lines()
        .find(|line| {
            line.trim_end_matches('\r')
                .starts_with("TRACEBYTES|slot=1;")
        })
        .ok_or_else(|| "missing shared trace bytes for supervisor witness".to_owned())?
        .trim_end_matches('\r');
    let hex = trace
        .split_once(";data=")
        .ok_or_else(|| "invalid shared trace bytes line".to_owned())?
        .1;
    let mut bytes = vec![0u8; hex.len() / 2];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)
            .map_err(|error| format!("invalid trace hex byte: {error}"))?;
    }
    if bytes.len() < 48 {
        return Err("shared trace bytes too short".to_owned());
    }
    let mut traced_manager = None;
    for index in 0..bytes.len() / 48 {
        let record = bytes
            .get(index * 48..(index + 1) * 48)
            .ok_or_else(|| "shared trace record truncated".to_owned())?;
        let id = u64::from_le_bytes(record[..8].try_into().expect("eight bytes"));
        let self_id = u64::from_le_bytes(record[8..16].try_into().expect("eight bytes"));
        if id == EVENT_SERVICEMGR {
            traced_manager = Some(self_id);
            break;
        }
    }
    let traced_manager =
        traced_manager.ok_or_else(|| "shared trace missing EVENT_SERVICEMGR".to_owned())?;
    if traced_manager & 0xff != manager_id {
        return Err(format!(
            "supervisor HELLO manager id {manager_id} != traced servicemgr self_id {traced_manager}"
        ));
    }
    Ok((manager_id, supervisor_id))
}

fn parse_y_u64(output: &str, offset: usize) -> Result<u64, String> {
    let yline = output
        .lines()
        .find(|line| line.trim_end_matches('\r').starts_with("YBYTES|data="))
        .ok_or_else(|| "missing Y page bytes for supervisor witness".to_owned())?
        .trim_end_matches('\r');
    let yhex = yline
        .strip_prefix("YBYTES|data=")
        .ok_or_else(|| "invalid Y page bytes line".to_owned())?;
    let slice = yhex
        .get(offset * 2..offset * 2 + 16)
        .ok_or_else(|| format!("Y hex too short at offset {offset}"))?;
    let mut bytes = [0u8; 8];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&slice[index * 2..index * 2 + 2], 16)
            .map_err(|error| format!("invalid Y hex byte: {error}"))?;
    }
    Ok(u64::from_le_bytes(bytes))
}

fn supervisor_taskcap(output: &str) -> Result<String, String> {
    Ok(output
        .lines()
        .find(|line| line.trim_end_matches('\r').starts_with("TASKCAP|"))
        .ok_or_else(|| "missing TASKCAP line".to_owned())?
        .trim_end_matches('\r')
        .to_owned())
}

fn test_program_rounds(images: image::Images, name: &str, stdout: &[u8]) -> Result<(), String> {
    let mut ipc_baseline = None;
    let mut failures = Vec::new();
    for run in 1..=xtask::regression_rounds()? {
        match qemu::run_bios_test_program(&images.bios, name, stdout, ipc_baseline) {
            Ok(ipc) => {
                ipc_baseline = Some(ipc);
                println!("PASS qemu bios {name} run={run}");
            }
            Err(error) => failures.push(format!("BIOS {name} run {run} failed: {error}")),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n\n"))
    }
}

fn check_musl_host() -> Result<(), String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask must be under workspace root");
    let status = process::Command::new("python3")
        .arg(root.join("libos/linux/musl/test_port.py"))
        .status()
        .map_err(|error| format!("failed to run musl port host checks: {error}"))?;
    if !status.success() {
        return Err("musl port host checks failed".into());
    }
    image::check_stage5_linux_fd()
}

/// Focused libc acceptance; host-only never starts QEMU or rebuilds musl.
fn test_musl_slice(host_only: bool) -> Result<(), String> {
    check_musl_host()?;
    if !host_only {
        test_program_rounds(
            image::build_images_for_fd()?,
            "F1",
            image::FD_EXPECTED_STDOUT,
        )?;
        image::check_stage5_linux_pthread()?;
        test_program_rounds(
            image::build_images_for_pthread()?,
            "W4",
            image::PTHREAD_EXPECTED_STDOUT,
        )?;
    }
    Ok(())
}

fn test_rust_slice(case: Option<&str>) -> Result<(), String> {
    if case.is_none() || case == Some("R3") {
        image::check_rust_posix_linux()?;
        test_program_rounds(
            image::build_images_for_rust_posix()?,
            "R3",
            image::RUST_POSIX_STDOUT,
        )?;
    }
    for (standard, name, stdout) in [
        (false, "R1", image::RUST_CORE_STDOUT),
        (true, "R2", image::RUST_STD_STDOUT),
    ] {
        if case.is_none() || case == Some(name) {
            test_program_rounds(image::build_images_for_rust(standard)?, name, stdout)?;
        }
    }
    Ok(())
}

type ImageBuilder = fn() -> Result<image::Images, String>;
type ReferenceCheck = fn() -> Result<(), String>;

fn record_result(failures: &mut Vec<String>, name: &str, result: Result<(), String>) {
    if let Err(error) = result {
        let error = format!("{name}: {error}");
        eprintln!("FAIL {error}");
        failures.push(error);
    }
}

/// An explicit case reruns just the BIOS witness, leaving the full failure log intact.
fn test_boot_slice(case_name: Option<&str>) -> Result<(), String> {
    let mut matched = false;
    let mut select = |name: &str| {
        let selected = case_name.is_none_or(|requested| requested == name);
        matched |= selected;
        selected
    };
    let mut failures = Vec::new();
    if case_name.is_none() {
        record_result(&mut failures, "musl host", check_musl_host());
        let references: &[(&str, ReferenceCheck)] = &[
            ("default", image::check_stage5_linux_probe),
            ("echo", image::check_stage5_linux_echo),
            ("cat/ls", image::check_stage5_linux_cat_ls),
            ("A2", image::check_stage5_linux_start),
            ("T1", image::check_stage5_linux_time),
            ("F1", image::check_stage5_linux_fd),
            ("V1", image::check_stage5_linux_vfs),
            ("V2", image::check_stage5_linux_vfs2),
            ("V3", image::check_stage5_linux_vfs3),
            ("V4", image::check_stage5_linux_file_ext),
            ("N1", image::check_stage5_linux_net),
            ("W6", image::check_stage5_linux_proc),
            ("W7", image::check_stage5_linux_exec),
            ("W7b", image::check_stage5_linux_execve),
            ("W8", image::check_stage5_linux_sig),
            ("W9", image::check_stage5_linux_sigact),
            ("W4", image::check_stage5_linux_pthread),
            ("I1", image::check_stage5_linux_ttyin),
            ("M1", image::check_stage5_linux_meta),
            ("D1", image::check_stage5_linux_mut),
            ("A1", image::check_stage5_linux_mem),
        ];
        for (name, check) in references {
            record_result(&mut failures, &format!("Linux {name}"), check());
        }
    }
    if select("default") {
        match build_and_report() {
            Ok(images) => {
                for run in 1..=xtask::regression_rounds()? {
                    let result = qemu::run_bios_test(&images.bios);
                    if result.is_ok() {
                        println!("PASS qemu bios run={run}");
                    }
                    record_result(&mut failures, &format!("default run={run}"), result);
                }
            }
            Err(error) => record_result(&mut failures, "default build", Err(error)),
        }
    }
    for case in &image::ECHO_CASES {
        if !select(case.name) {
            continue;
        }
        let result = image::build_images_for_echo(case.args)
            .and_then(|images| test_program_rounds(images, case.name, case.stdout));
        record_result(&mut failures, case.name, result);
    }
    let programs: &[(&str, ImageBuilder, &[u8])] = &[
        (
            "A2",
            image::build_images_for_start,
            image::START_EXPECTED_STDOUT,
        ),
        (
            "T1",
            image::build_images_for_time,
            image::TIME_EXPECTED_STDOUT,
        ),
        ("F1", image::build_images_for_fd, image::FD_EXPECTED_STDOUT),
        (
            "V1",
            image::build_images_for_vfs,
            image::VFS_EXPECTED_STDOUT,
        ),
        (
            "V2",
            image::build_images_for_vfs2,
            image::VFS2_EXPECTED_STDOUT,
        ),
        (
            "V3",
            image::build_images_for_vfs3,
            image::VFS3_EXPECTED_STDOUT,
        ),
        (
            "V4",
            image::build_images_for_file_ext,
            image::FILE_EXT_EXPECTED_STDOUT,
        ),
        (
            "N1",
            image::build_images_for_net,
            image::NET_EXPECTED_STDOUT,
        ),
        (
            "W1",
            image::build_images_for_wait,
            image::WAIT_EXPECTED_STDOUT,
        ),
        (
            "W2",
            image::build_images_for_wait2,
            image::WAIT2_EXPECTED_STDOUT,
        ),
        (
            "W3",
            image::build_images_for_futex,
            image::FUTEX_EXPECTED_STDOUT,
        ),
        (
            "W6",
            image::build_images_for_proc,
            image::PROC_EXPECTED_STDOUT,
        ),
        (
            "W8",
            image::build_images_for_sig,
            image::SIG_EXPECTED_STDOUT,
        ),
        (
            "W9",
            image::build_images_for_sigact,
            image::SIGACT_EXPECTED_STDOUT,
        ),
        (
            "W7",
            image::build_images_for_exec,
            image::EXEC_EXPECTED_STDOUT,
        ),
        (
            "W7b",
            image::build_images_for_execve,
            image::EXECVE_EXPECTED_STDOUT,
        ),
        (
            "W4",
            image::build_images_for_pthread,
            image::PTHREAD_EXPECTED_STDOUT,
        ),
        (
            "W5",
            image::build_images_for_share,
            image::SHARE_EXPECTED_STDOUT,
        ),
        (
            "I1",
            image::build_images_for_ttyin,
            image::TTYIN_EXPECTED_STDOUT,
        ),
        (
            "M1",
            image::build_images_for_meta,
            image::META_EXPECTED_STDOUT,
        ),
        (
            "D1",
            image::build_images_for_mut,
            image::MUT_EXPECTED_STDOUT,
        ),
        (
            "A1",
            image::build_images_for_mem,
            image::MEM_EXPECTED_STDOUT,
        ),
    ];
    for (name, build, stdout) in programs {
        if !select(name) {
            continue;
        }
        let result = build().and_then(|images| {
            if *name == "I1" {
                test_tty_rounds(images)
            } else {
                test_program_rounds(images, name, stdout)
            }
        });
        record_result(&mut failures, name, result);
    }
    for case in &image::CAT_CASES {
        if !select(case.name) {
            continue;
        }
        let result = image::build_images_for_cat(case.args)
            .and_then(|images| test_program_rounds(images, case.name, case.stdout));
        record_result(&mut failures, case.name, result);
    }
    for case in &image::LS_CASES {
        if !select(case.name) {
            continue;
        }
        let result = image::build_images_for_ls(case.args)
            .and_then(|images| test_program_rounds(images, case.name, case.stdout));
        record_result(&mut failures, case.name, result);
    }
    for (standard, name, stdout) in [
        (false, "R1", image::RUST_CORE_STDOUT),
        (true, "R2", image::RUST_STD_STDOUT),
    ] {
        if !select(name) {
            continue;
        }
        let result = image::build_images_for_rust(standard)
            .and_then(|images| test_program_rounds(images, name, stdout));
        record_result(&mut failures, name, result);
    }
    if select("R3") {
        let result = image::check_rust_posix_linux()
            .and_then(|()| image::build_images_for_rust_posix())
            .and_then(|images| test_program_rounds(images, "R3", image::RUST_POSIX_STDOUT));
        record_result(&mut failures, "R3", result);
    }
    if let Some(name) = case_name {
        if !matched {
            return Err(format!("unknown BIOS case {name}"));
        }
        return if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        };
    }
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/prima-os");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    fs::write(
        directory.join("full-suite-errors.log"),
        failures.join("\n\n"),
    )
    .map_err(|error| error.to_string())?;
    if !failures.is_empty() {
        return Err(format!(
            "full BIOS suite: {} failed groups/checks; details in target/prima-os/full-suite-errors.log",
            failures.len()
        ));
    }
    let count = 1
        + image::ECHO_CASES.len()
        + programs.len()
        + image::CAT_CASES.len()
        + image::LS_CASES.len()
        + 3;
    println!(
        "PASS full BIOS suite: {count} programs, {} runs",
        count * xtask::regression_rounds()? as usize
    );
    println!("PASS stage1 boot slice");
    Ok(())
}

fn test_tty_rounds(images: image::Images) -> Result<(), String> {
    let mut baseline = None;
    let mut failures = Vec::new();
    for run in 1..=xtask::regression_rounds()? {
        let result = qemu::run_bios_test_input(
            &images.bios,
            "I1",
            run as usize,
            image::TTYIN_EXPECTED_STDOUT,
            baseline,
            &[
                ("TTYREADY\n", b"hi\n"),
                ("TTYINTRAISE\n", &[3u8]),
                ("TTYAFTER\n", b"ok\n"),
                ("TTYRESTART\n", b"\x03go\n"),
                ("TTYRAW\n", b"xy"),
                ("TTYEOF\n", &[4u8]),
            ],
        );
        match result {
            Ok(ipc) => {
                baseline = Some(ipc);
                println!("PASS qemu bios I1 run={run}");
            }
            Err(error) => failures.push(format!("I1 run={run}: {error}")),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n\n"))
    }
}

/// 切片 P：跑一次 Prima 镜像，把 `user_cow_ready` 观测与参考 Linux 基线做有界差分。
///
/// 默认读取已提交基线（离线）；`--baseline <path>` 可替换基线，用于负例注入。
fn compat_command(args: &[String]) -> Result<(), String> {
    let baseline_path = parse_baseline(args)?;
    let images = build_and_report()?;
    let prima_output = qemu::run_bios_capture(&images.bios)?;
    let prima = compat::parse_prima(&prima_output)
        .map_err(|error| format!("failed to extract the Prima observation: {error}"))?;
    let baseline = match baseline_path {
        Some(path) => {
            fs::read_to_string(&path).map_err(|error| format!("failed to read {path}: {error}"))?
        }
        None => linux::load_baseline()?,
    };
    let linux_reference = compat::parse_linux_trace(&baseline)
        .map_err(|error| format!("failed to parse the Linux baseline: {error}"))?;

    let verdict = compat::compare_cow_write_fault(&prima, &linux_reference);
    if verdict.is_pass() {
        println!("PASS compat cow-write-fault");
        Ok(())
    } else {
        Err(format!(
            "compat cow-write-fault diverged: {}",
            verdict.describe()
        ))
    }
}

/// 切片 P：参考 Linux 基线管理。
///
/// `linux-trace`（无参数）离线校验已提交基线可解析；
/// `linux-trace --regenerate [--tcg]` 联网重建基线（默认 KVM，`--tcg` 强制软件模拟）。
fn linux_trace_command(args: &[String]) -> Result<(), String> {
    let regenerate = args.iter().any(|arg| arg == "--regenerate");
    let force_tcg = args.iter().any(|arg| arg == "--tcg");
    if args
        .iter()
        .any(|arg| arg != "--regenerate" && arg != "--tcg")
    {
        return Err(usage());
    }

    if regenerate {
        return linux::regenerate(force_tcg);
    }
    let baseline = linux::load_baseline()?;
    compat::parse_linux_trace(&baseline)
        .map_err(|error| format!("committed baseline is not parseable: {error}"))?;
    println!("PASS linux-trace baseline");
    Ok(())
}

fn parse_baseline(args: &[String]) -> Result<Option<String>, String> {
    let mut path = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--baseline" => {
                let value = args.get(index + 1).ok_or_else(usage)?;
                if path.replace(value.clone()).is_some() {
                    return Err(usage());
                }
                index += 2;
            }
            _ => return Err(usage()),
        }
    }
    Ok(path)
}

fn smp_curve_runs(args: &[String]) -> Result<u32, String> {
    match args {
        [] => Ok(5),
        [flag, count] if flag == "--runs" => count
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| "bench-smp-runtime requires a positive --runs count".to_owned()),
        _ => Err("usage: bench-smp-runtime [--runs COUNT]".to_owned()),
    }
}

#[test]
fn smp_curve_runs_defaults_to_five_and_rejects_invalid_counts() {
    assert_eq!(smp_curve_runs(&[]), Ok(5));
    assert_eq!(smp_curve_runs(&["--runs".into(), "3".into()]), Ok(3));
    for count in ["0", "-1", "4294967296", ""] {
        assert!(smp_curve_runs(&["--runs".into(), count.into()]).is_err());
    }
}

fn require_no_args(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(usage())
    }
}

fn usage() -> String {
    "usage: cargo xtask <build|run|test [--case NAME]|test-domains|test-smp|test-smp-ap|test-gs|test-gs3|test-ipi|test-tlb|test-entry|test-sched|test-winpe|test-vfs|test-wait|test-process|test-async|test-revoke|test-dyn|test-linux-dyn|test-aarch64|test-pci|run-storage|test-storage|test-blk|test-virtio-net|test-iommu|test-driver-death|test-driver-death-r4|test-driver-manager-loss|test-boot-disk|test-rust|test-tty|test-net|test-echo|test-time|test-time-net|test-musl|compat|linux-trace|lint|tcb>\n\
     \x20      cargo run -p xtask --features smp-probe -- test-smp\n\
     \x20      cargo run -p xtask --features smp-diagnostics -- test-smp-diagnostics\n\
     \x20      PRIMA_LINUX_ELF=/path/to/pinned-busybox cargo run -p xtask --features abi-joint -- test-abi-joint\n\
     \x20      PRIMA_LINUX_ELF=/path/to/pinned-busybox cargo run -p xtask --features linux-proxy-lean -- test-abi-routes\n\
     \x20      cargo run -p xtask --features smp-ap -- test-smp-ap\n\
     \x20      cargo run -p xtask --features gs-probe -- test-gs\n\
     \x20      cargo run -p xtask --features gs3-probe -- test-gs3\n\
     \x20      cargo run -p xtask --features ipi-probe -- test-ipi\n\
     \x20      cargo run -p xtask --features tlb-probe -- test-tlb\n\
     \x20      cargo run -p xtask --features shootdown-probe -- test-shootdown\n\
     \x20      cargo run -p xtask --features entry-percpu-probe -- test-entry\n\
     \x20      cargo run -p xtask --features sched-percpu-probe -- test-sched\n\
     \x20      PRIMA_WINPE_PROBE=1 cargo run -p xtask --features windows-pe-probe -- test-winpe\n\
     \x20      cargo xtask test-vfs [V1|V2|V3]\n\
     \x20      cargo xtask test-async\n\
     \x20      cargo run -p xtask --features revoke-probe -- test-revoke\n\
     \x20      cargo run -p xtask --features service-group -- test-group\n\
     \x20      cargo run -p xtask --features store-restart -- test-crash-points\n\
     \x20      cargo run -p xtask --features service-supervisor -- test-supervisor\n\
     \x20      cargo run -p xtask --features service-supervisor -- test-supervisor-death\n\
     \x20      cargo run -p xtask --features service-supervisor -- test-supervisor-crash\n\
     \x20      cargo run -p xtask --features supervisor-store -- test-supervisor-store\n\
     \x20      cargo run -p xtask --features supervisor-store-restart -- test-supervisor-store-restart\n\
     \x20      cargo run -p xtask --features supervisor-restart -- test-supervisor-restart\n\
     \x20      cargo run -p xtask --features driver-death -- test-driver-death\n\
     \x20      cargo run -p xtask --features driver-death-r4 -- test-driver-death-r4\n\
     \x20      cargo run -p xtask --features driver-death-dyn -- test-driver-death-r4\n\
     \x20      cargo run -p xtask --features driver-death-dyn,smp-runtime -- test-driver-death-r4\n\
     \x20      cargo run -p xtask --features driver-death-revoke -- test-driver-death-r4\n\
     \x20      cargo run -p xtask --features pci-probe -- test-pci\n\
     \x20      PRIMA_LINUX_ELF=/path/to/pinned-busybox cargo run -p xtask --features linux-probe -- <build-linux|test-linux|test-linux-proxy|test-abi-isolation|test-abi-whitelist>\n\
     \x20      PRIMA_LINUX_ELF=/path/to/pinned-busybox cargo run -p xtask --features linux-proxy-lean,store-restart -- test-abi-crash\n\
     \x20      PRIMA_LINUX_ELF=/path/to/pinned-busybox cargo run -p xtask --features libos-bench -- test-libos-bench\n\
     \x20      cargo run -p xtask --features gate-probe -- test-gate\n\
     \x20      PRIMA_GATE_AUDIT_SITE=<site> cargo run -p xtask --features gate-audit-probe -- test-gate-audit\n\
     \x20      cargo xtask test-wait W1|W2|W3\n\
     \x20      cargo xtask test-process [W4|W5|W6|W7|W7b|W8|W9]\n\
     \x20      cargo xtask test-echo [E1..E6]\n\
     \x20      cargo xtask test-rust [R1|R2|R3]\n\
     \x20      cargo xtask test-musl [--host-only]\n\
     \x20      cargo xtask compat [--baseline <path>]\n\
     \x20      cargo xtask linux-trace [--regenerate [--tcg]]"
        .to_owned()
}
