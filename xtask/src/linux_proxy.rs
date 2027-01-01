//! P2b-4/P2b-5：两 ABI 代理场景镜像与 QEMU 正反例矩阵。
//!
//! 镜像由 init（initgen 生成）、`prima-smoke`（既有 init 握手客户端）、
//! log/ns/store 基础服务、Linux personality、原生/POSIX 应用与服务管理器组成。
//! manifest 含 Linux 场景 kind 即让管理器进入场景模式：Store 就绪后创建两个
//! 应用，签发文件会话与代理会话。P2b-5 分两次启动，因为内核 Task 表只留两个
//! `create_held` 空闲 id。

use crate::{image, qemu};
use prima_runtime::protocol::{
    SERVICE_BEHAVIOR_ALPHA, SERVICE_BEHAVIOR_LOG, SERVICE_BEHAVIOR_NS, SERVICE_BEHAVIOR_STORE,
    SERVICE_IMAGE_KIND_ABI_ISOLATION_FAULT, SERVICE_IMAGE_KIND_ABI_ISOLATION_QUOTA,
    SERVICE_IMAGE_KIND_ABI_ISOLATION_REVOKE, SERVICE_IMAGE_KIND_LINUX,
    SERVICE_IMAGE_KIND_LINUX_MATRIX, SERVICE_IMAGE_KIND_NATIVE_APP, SERVICE_IMAGE_KIND_SERVICEMGR,
};
use std::{fs, path::Path};

const DENIED_VIEW: &str = "S7AUTH|caller=native;view=linux;errno=13";
const LINUX_WITNESS: &str = "S7LX|read=1;proxy=1;status=0";
/// `hello from prima\n` 的 `S6WRITE` 十六进制流。
const LINUX_BYTES: &str = "S6WRITE|fd=1;hex=68656c6c6f2066726f6d207072696d610a";
/// `M4 fork ok\n` 与 `M4 exec child\n`：代理 fork 子注册、继承游标与 exec。
const FORK_BYTES: &[&str] = &[
    "S6WRITE|fd=1;hex=4d3420666f726b206f6b0a",
    "S6WRITE|fd=1;hex=4d342065786563206368696c640a",
];
/// `shared\n`：同一 `/shared` 资源在两个策略视图里都可读。
const SHARED_BYTES: &[&str] = &["S6WRITE|fd=1;hex=7368617265640a"];
/// `M4 limit ok\n`：fork 上限失败后父进程仍可继续。
const LIMIT_BYTES: &str = "S6WRITE|fd=1;hex=4d34206c696d6974206f6b0a";
/// `prima rootfs\n`（13 B）——原生策略视图 `/native` 的根资源。
const NATIVE_WITNESS: &str =
    "S7NA|abi=native;path=/README;hex=7072696d6120726f6f7466730a;read=13;status=0";
/// 负例矩阵：私有根、`..`、绝对/相对符号链接、猜 fd、重放序号、伪造槽位。
const NEGATIVES: &[&str] = &[
    "S7NEG|case=private;errno=2;status=0",
    "S7NEG|case=dotdot;errno=2;status=0",
    "S7NEG|case=symlink;errno=2;status=0",
    "S7NEG|case=symlinkup;errno=2;status=0",
    "S7NEG|case=guessfd;errno=9;status=0",
    "S7NEG|case=replay;errno=22;status=0",
    "S7NEG|case=foreign;errno=13;status=0",
    "S7NEGDONE|fail=0",
];
/// 两个 Linux 场景共享的正例：共享资源从 Linux 策略视图也可读。
const SHARED_NATIVE: &str = "S7NPOS|case=shared;hex=7368617265640a;status=0";
const COMBINED: &str = "S7ABI|linux=1;native=1;proxy=1;status=0";

/// 每次启动最多两个 `create_held` guest 根（Task 表不回收已销毁 id），故矩阵
/// 分成两个镜像：`lxsc` 跑私有读与 fork，`lxmx` 跑共享授权与 fork 限额。
pub(crate) fn test() -> Result<(), String> {
    for (kind, exits, extra) in [
        (
            SERVICE_IMAGE_KIND_LINUX,
            ["S6EXIT|case=cat;status=0", "S6EXIT|case=M4-fork;status=0"].as_slice(),
            [LINUX_BYTES, FORK_BYTES[0], FORK_BYTES[1]].as_slice(),
        ),
        (
            SERVICE_IMAGE_KIND_LINUX_MATRIX,
            [
                "S6EXIT|case=cat-shared;status=0",
                "S6EXIT|case=fork-limit;status=0",
            ]
            .as_slice(),
            [SHARED_BYTES[0], LIMIT_BYTES].as_slice(),
        ),
    ] {
        let output = run_round(kind)?;
        let mut expected: Vec<&str> = vec![LINUX_WITNESS, NATIVE_WITNESS, SHARED_NATIVE, COMBINED];
        expected.extend(NEGATIVES);
        expected.extend(exits);
        expected.extend(extra);
        for expected in expected {
            if !output.contains(expected) {
                return Err(format!(
                    "proxy scenario kind {kind:#x} missing witness {expected:?}\n{}",
                    tail(&output)
                ));
            }
        }
        if !output.contains("S7HALF|first=") {
            return Err(format!(
                "proxy scenario kind {kind:#x} did not record one-sided exit\n{}",
                tail(&output)
            ));
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!("proxy scenario panicked\n{}", tail(&output)));
        }
    }
    println!(
        "PASS S7PROXY abi=2 boots=2 linux=cat,fork,shared,limit native=/README proxy=1 \
         shared_store=1 negatives=7"
    );
    Ok(())
}

fn tail(output: &str) -> String {
    let lines: Vec<&str> = output.lines().rev().take(40).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join("\n")
}

/// Build one scenario image; the QEMU run is the evidence.
fn run_round(linux_kind: u64) -> Result<String, String> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/prima-os");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let mut manifest: Vec<(u64, Vec<u8>)> = vec![(prima_abi::boot_image::KIND_INIT, Vec::new())];
    for (kind, binary) in [
        (
            SERVICE_BEHAVIOR_ALPHA,
            env!("CARGO_BIN_FILE_PRIMA_APPS_prima-smoke"),
        ),
        (
            SERVICE_BEHAVIOR_LOG,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-log"),
        ),
        (
            SERVICE_BEHAVIOR_NS,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-ns"),
        ),
        (
            SERVICE_BEHAVIOR_STORE,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-store"),
        ),
        (
            linux_kind,
            env!("CARGO_BIN_FILE_PRIMA_LINUX_prima-linux-proxy"),
        ),
        (
            SERVICE_IMAGE_KIND_NATIVE_APP,
            env!("CARGO_BIN_FILE_PRIMA_PROBES_prima-native-scenario"),
        ),
        (
            SERVICE_IMAGE_KIND_SERVICEMGR,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-servicemgr"),
        ),
    ] {
        let packaged = directory.join(format!("stage7-proxy-{linux_kind:#x}-{kind:#x}.elf"));
        image::strip_debug(Path::new(binary), &packaged)?;
        let bytes = fs::read(&packaged).map_err(|error| error.to_string())?;
        if bytes.is_empty() {
            return Err(format!("empty scenario image for kind {kind:#x}"));
        }
        manifest.push((kind, bytes));
    }
    let index = |kind: u64| -> Result<usize, String> {
        manifest
            .iter()
            .position(|entry| entry.0 == kind)
            .ok_or_else(|| format!("scenario manifest missing kind {kind:#x}"))
    };
    let alpha_index = index(SERVICE_BEHAVIOR_ALPHA)?;
    let servicemgr_index = index(SERVICE_IMAGE_KIND_SERVICEMGR)?;
    manifest[0].1 = image::build_init_elf(alpha_index, servicemgr_index, None)?;
    // The init image is initgen's historical two-page program, which expects
    // the platform witness task reserved by the version-2 manifest layout.
    let images = image::package_images(|target| image::write_manifest(target, manifest))?;
    let output = qemu::run_bios_linux_capture(&images.bios)?;
    fs::write(
        directory.join(format!("S7PROXY-{linux_kind:#x}.log")),
        &output,
    )
    .map_err(|error| error.to_string())?;
    Ok(output)
}

/// 7-A 隔离矩阵：同一双 personality 镜像里，一侧耗尽自身 OFD 配额或故障死亡，
/// 另一侧仍完成真实白名单读取与共享 Store 访问。
pub(crate) fn test_isolation() -> Result<(), String> {
    for (kind, mode, expected) in [
        (
            SERVICE_IMAGE_KIND_ABI_ISOLATION_QUOTA,
            "quota",
            [
                DENIED_VIEW,
                "S7QBASE|read=1;held=0",
                "S7QEX|side=native;errno=24;held=8;status=0",
                SHARED_BYTES[0],
                "S6EXIT|case=cat-shared;status=0",
                SHARED_BYTES[0],
                "S6EXIT|case=cat-shared;status=0",
                LINUX_WITNESS,
                "S7ISOQ|case=quota;exhausted=native;other=linux;progress=1;status=0",
                "S7QBAL|refill=8;errno=24;held=0",
                "S7QOK|read=1;status=0",
                "S7ISO|mode=quota;exhausted=native;other=linux;progress=1;status=0",
            ]
            .as_slice(),
        ),
        (
            SERVICE_IMAGE_KIND_ABI_ISOLATION_FAULT,
            "fault",
            [
                DENIED_VIEW,
                "S7FOK|side=native;reads=3;status=0",
                "S7ISO|mode=fault;fault=linux;survivor=native;progress=1;status=0",
            ]
            .as_slice(),
        ),
        (
            SERVICE_IMAGE_KIND_ABI_ISOLATION_REVOKE,
            "revoke",
            [
                DENIED_VIEW,
                "S7RBASE|slot=0;read=1;status=0",
                "S7RHELD|side=native;errno=24;held=8;status=0",
                SHARED_BYTES[0],
                "S6EXIT|case=cat-shared;status=0",
                SHARED_BYTES[0],
                "S6EXIT|case=cat-shared;status=0",
                LINUX_WITNESS,
                "S7RREV|slot=0;ack=0;status=0",
                "S7ROLD|errno=13;status=0",
                "S7RBAL|refill=8;errno=24;held=0",
                "S7RNEW|slot=0;read=1;status=0",
                "S7ISO|mode=revoke;held=8;revoked=1;other=linux;progress=1;status=0",
            ]
            .as_slice(),
        ),
    ] {
        for run in 1..=2 {
            let output = run_isolation_round(kind, run)?;
            if !isolation_passed(&output, expected) {
                return Err(format!(
                    "7-A isolation {mode} run {run} invalid witness sequence\n{}",
                    tail(&output)
                ));
            }
            if output.contains("S6PANIC|") || output.contains("|event=panic|") {
                return Err(format!(
                    "7-A isolation {mode} run {run} panicked\n{}",
                    tail(&output)
                ));
            }
            println!("PASS qemu bios abi-isolation mode={mode} run={run}");
        }
    }
    println!("PASS S7ISOLATION quota=1 fault=1 revoke=1 runs=2");
    Ok(())
}

/// 7-A 提交窗口死亡隔离（五步联合场景步骤 4 的有界版本）：同一双 personality
/// 镜像中，默认 C 客户端（stage5 CRT 异步探针）在 Store 的五个冻结崩溃窗口
/// 各武装一次崩溃并等待管理器替换 Store，随后退出；Linux 侧在替换后的 Store
/// 上完成两次 cat-shared。回复丢失窗口的查询裁定（NOT_FOUND/IN_PROGRESS/
/// UNKNOWN/COMPLETE）由 C 客户端自身的 `S9ASYNC` 见证承载。
#[cfg(all(feature = "linux-proxy-lean", feature = "store-restart"))]
pub(crate) fn test_abi_crash() -> Result<(), String> {
    let crash_elf = image::build_crash_client_elf()?;
    let expected = [
        "S9ASYNC|case=crash_before_admit;status=0",
        "S9ASYNC|case=crash_after_admit;status=0",
        "S9ASYNC|case=crash_after_effect;status=0",
        "S9ASYNC|case=crash_after_exec;status=0",
        "S9ASYNC|case=crash_after_result;status=0",
        "S9ASYNC|case=crash_points_dynamic_tls;status=0",
        "S9ASYNCDONE|fail=0",
        "S7ISOC|case=crash;windows=5;client=c;exit=0;status=0",
        SHARED_BYTES[0],
        "S6EXIT|case=cat-shared;status=0",
        SHARED_BYTES[0],
        "S6EXIT|case=cat-shared;status=0",
        LINUX_WITNESS,
        "S7ISO|mode=crash;windows=5;client=c;other=linux;progress=1;status=0",
    ];
    for run in 1..=2 {
        let output = run_crash_round(&crash_elf, run)?;
        if !isolation_passed(&output, &expected) {
            return Err(format!(
                "7-A crash isolation run {run} invalid witness sequence\n{}",
                tail(&output)
            ));
        }
        if output.contains("S6PANIC|") || output.contains("|event=panic|") {
            return Err(format!(
                "7-A crash isolation run {run} panicked\n{}",
                tail(&output)
            ));
        }
        println!("PASS qemu bios abi-crash run={run}");
    }
    println!("PASS S7ISOCRASH windows=5 client=c runs=2");
    Ok(())
}

/// 7-A 白名单并存：同一镜像中 Linux D12 `cat-shared` 与原生/POSIX 冻结
/// sbase `cat /shared/note` 各自经独立 Store 策略视图读取显式共享资源。
pub(crate) fn test_whitelist() -> Result<(), String> {
    for run in 1..=2 {
        let images = image::build_images_for_dual_cat(&["cat", "/shared/note"])?;
        let output = qemu::run_bios_linux_capture(&images.bios)?;
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target/prima-os");
        let _ = fs::write(directory.join(format!("S7WHITELIST-{run}.log")), &output);
        if !whitelist_passed(&output) {
            return Err(format!(
                "7-A whitelist run {run} invalid witness\n{}",
                tail(&output)
            ));
        }
        println!("PASS qemu bios abi-whitelist run={run}");
    }
    println!("PASS S7WHITELIST linux=cat-shared native=sbase_cat shared=1 runs=2");
    Ok(())
}

fn run_isolation_round(isolation_kind: u64, run: usize) -> Result<String, String> {
    run_isolation_image(isolation_kind, &[], run, "S7ISO")
}

/// 7-A 崩溃窗口隔离轮：与既有隔离轮同构，额外打包 TTY（C 客户端 stdout 的
/// 管理器转发目标）与默认 C 客户端镜像。
#[cfg(all(feature = "linux-proxy-lean", feature = "store-restart"))]
fn run_crash_round(crash_elf: &Path, run: usize) -> Result<String, String> {
    use prima_runtime::protocol::{SERVICE_IMAGE_KIND_ABI_ISOLATION_CRASH, SERVICE_IMAGE_KIND_TTY};
    run_isolation_image(
        SERVICE_IMAGE_KIND_ABI_ISOLATION_CRASH,
        &[
            (
                SERVICE_IMAGE_KIND_TTY,
                Path::new(env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-tty")),
            ),
            (SERVICE_IMAGE_KIND_ABI_ISOLATION_CRASH, crash_elf),
        ],
        run,
        "S7ISOC",
    )
}

fn run_isolation_image(
    isolation_kind: u64,
    extras: &[(u64, &Path)],
    run: usize,
    witness: &str,
) -> Result<String, String> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/prima-os");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let manifest = isolation_manifest(&directory, isolation_kind, extras)?;
    crate::routes::observe(isolation_kind, &manifest);
    let images = image::package_images(|target| image::write_manifest(target, manifest))?;
    #[cfg(all(feature = "linux-proxy-lean", feature = "smp-runtime"))]
    let output = qemu::run_isolation_smp(&images.bios)?;
    #[cfg(not(all(feature = "linux-proxy-lean", feature = "smp-runtime")))]
    let output = qemu::run_bios_linux_capture(&images.bios)?;
    fs::write(
        directory.join(format!("{witness}-{isolation_kind:#x}-{run}.log")),
        &output,
    )
    .map_err(|error| error.to_string())?;
    Ok(output)
}

pub(crate) fn isolation_manifest(
    directory: &Path,
    isolation_kind: u64,
    extras: &[(u64, &Path)],
) -> Result<image::Manifest, String> {
    let mut manifest: Vec<(u64, Vec<u8>)> = vec![(prima_abi::boot_image::KIND_INIT, Vec::new())];
    for (kind, binary) in [
        (
            SERVICE_BEHAVIOR_ALPHA,
            env!("CARGO_BIN_FILE_PRIMA_APPS_prima-smoke"),
        ),
        (
            SERVICE_BEHAVIOR_LOG,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-log"),
        ),
        (
            SERVICE_BEHAVIOR_NS,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-ns"),
        ),
        (
            SERVICE_BEHAVIOR_STORE,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-store"),
        ),
        (
            SERVICE_IMAGE_KIND_LINUX,
            env!("CARGO_BIN_FILE_PRIMA_LINUX_prima-linux-proxy"),
        ),
        (
            isolation_kind,
            env!("CARGO_BIN_FILE_PRIMA_PROBES_prima-native-scenario"),
        ),
        (
            SERVICE_IMAGE_KIND_SERVICEMGR,
            env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-servicemgr"),
        ),
    ] {
        // The crash client replaces the native probe under the same kind.
        if kind == isolation_kind && extras.iter().any(|(extra, _)| *extra == kind) {
            continue;
        }
        let packaged = directory.join(format!("stage7-iso-{isolation_kind:#x}-{kind:#x}.elf"));
        image::strip_debug(Path::new(binary), &packaged)?;
        let bytes = fs::read(&packaged).map_err(|error| error.to_string())?;
        if bytes.is_empty() {
            return Err(format!("empty isolation image for kind {kind:#x}"));
        }
        manifest.push((kind, bytes));
    }
    // 7-A 崩溃窗口隔离等：额外打包的镜像（TTY、默认 C 客户端；已是构建产物）。
    for (kind, path) in extras {
        if manifest.iter().any(|(present, _)| present == kind) {
            return Err(format!("duplicate isolation image kind {kind:#x}"));
        }
        let packaged = directory.join(format!("stage7-iso-{isolation_kind:#x}-{kind:#x}.elf"));
        image::strip_debug(path, &packaged)?;
        let bytes = fs::read(&packaged).map_err(|error| error.to_string())?;
        if bytes.is_empty() {
            return Err(format!("empty isolation image for kind {kind:#x}"));
        }
        manifest.push((*kind, bytes));
    }
    let index = |kind: u64| -> Result<usize, String> {
        manifest
            .iter()
            .position(|entry| entry.0 == kind)
            .ok_or_else(|| format!("isolation manifest missing kind {kind:#x}"))
    };
    let alpha_index = index(SERVICE_BEHAVIOR_ALPHA)?;
    let servicemgr_index = index(SERVICE_IMAGE_KIND_SERVICEMGR)?;
    manifest[0].1 = image::build_init_elf(alpha_index, servicemgr_index, None)?;
    Ok(manifest)
}

fn exit_status(line: &str) -> &str {
    line.split_once(";requests=")
        .map_or(line, |(status, _)| status)
}

fn isolation_passed(output: &str, expected: &[&str]) -> bool {
    output
        .lines()
        .map(str::trim)
        .filter_map(|line| {
            if line.starts_with("S6EXIT|") {
                return Some(exit_status(line));
            }
            let (tag, _) = line.split_once('|')?;
            matches!(
                tag,
                "S7JLEDGER"
                    | "S7JAUTH"
                    | "S7JQUEUE"
                    | "S7JLATE"
                    | "S7JCLEAN"
                    | "S7JEND"
                    | "S7ERR"
                    | "S7AUTH"
                    | "S6WRITE"
                    | "S7QBASE"
                    | "S7QBAL"
                    | "S7QEX"
                    | "S7LX"
                    | "S7ISOQ"
                    | "S7QOK"
                    | "S7FOK"
                    | "S7ISO"
                    | "S7RBASE"
                    | "S7RHELD"
                    | "S7RREV"
                    | "S7ROLD"
                    | "S9ASYNC"
                    | "S9ASYNCDONE"
                    | "S7ISOC"
                    | "S7RBAL"
                    | "S7RNEW"
            )
            .then_some(line)
        })
        .eq(expected.iter().copied())
}

#[test]
fn isolation_requires_denial_and_two_shared_reads() {
    let exit = "S6EXIT|case=cat-shared;status=0";
    let expected = [DENIED_VIEW, SHARED_BYTES[0], exit, SHARED_BYTES[0], exit];
    let ok = expected.join("\n");
    assert!(isolation_passed(&ok, &expected));
    for bad in [
        expected[1..].join("\n"),
        expected[..3].join("\n"),
        ok.replace("errno=13", "errno=0"),
        ok.replace("cat-shared", "cat"),
        ok.replace(SHARED_BYTES[0], LINUX_BYTES),
    ] {
        assert!(!isolation_passed(&bad, &expected));
    }
}

#[test]
fn isolation_rejects_reordered_or_conflicting_progress() {
    let expected = ["S7QEX|status=0", "S6EXIT|case=cat;status=0", LINUX_WITNESS];
    let ok = expected.join("\n");
    assert!(isolation_passed(&ok, &expected));
    assert!(!isolation_passed(
        &format!("S7ERR|stage=register_owner;code=110\n{ok}"),
        &expected
    ));
    assert!(!isolation_passed(
        &format!("S7QEX|status=1\n{ok}"),
        &expected
    ));
    assert!(!isolation_passed(
        &ok,
        &[expected[1], expected[0], expected[2]]
    ));
}

fn whitelist_passed(output: &str) -> bool {
    !output.contains("S6PANIC|")
        && !output.contains("|event=panic|")
        && output.lines().any(|line| line == "shared")
        && output
            .lines()
            .filter(|line| line.starts_with("S6WRITE|fd=1;"))
            .eq(SHARED_BYTES.iter().copied())
        && output
            .lines()
            .filter(|line| line.starts_with("S6EXIT|"))
            .map(exit_status)
            .eq(["S6EXIT|case=cat-shared;status=0"])
        && [
            ("S7LX|", LINUX_WITNESS),
            ("ECHO|", "ECHO|status=0;len=7;hash=2429839738"),
            ("S7WHL|", "S7WHL|linux=1;native=1;shared=1;proxy=1;status=0"),
        ]
        .iter()
        .all(|(prefix, expected)| {
            output
                .lines()
                .map(str::trim)
                .filter(|line| line.starts_with(prefix))
                .eq([*expected])
        })
}

#[test]
fn whitelist_checks_payload_and_both_personalities() {
    let ok = "S6WRITE|fd=1;hex=7368617265640a\nS6EXIT|case=cat-shared;status=0;requests=26;unsupported=8\nS7LX|read=1;proxy=1;status=0\nshared\nECHO|status=0;len=7;hash=2429839738\nS7WHL|linux=1;native=1;shared=1;proxy=1;status=0\n";
    assert!(whitelist_passed(ok));
    assert!(!whitelist_passed(&ok.replace("7368617265640a", "00")));
    assert!(!whitelist_passed(&ok.replace("2429839738", "0")));
    assert!(!whitelist_passed(&ok.replace("native=1", "native=0")));
    assert!(!whitelist_passed(
        &ok.replace("shared\nECHO", "unshared\nECHO")
    ));
}

#[test]
fn isolation_requires_refill_after_pressure() {
    let expected = [
        "S7QBASE|read=1;held=0",
        "S7QEX|side=native;errno=24;held=8;status=0",
        "S7QBAL|refill=8;errno=24;held=0",
    ];
    let trace = expected.join("\n");
    assert!(isolation_passed(&trace, &expected));
    assert!(!isolation_passed(
        &trace.replace("refill=8", "refill=7"),
        &expected
    ));
    assert!(!isolation_passed(
        &trace.replace(expected[2], ""),
        &expected
    ));
    assert!(!isolation_passed(
        &expected.into_iter().rev().collect::<Vec<_>>().join("\n"),
        &expected
    ));
}

#[cfg(feature = "abi-joint")]
const JOINT: &[&str] = &[
    "S7JLEDGER|phase=0;active=0;pending=0;manager=0",
    DENIED_VIEW,
    "S7JAUTH|subject=13;policy=13;unchanged=1",
    "S7RBASE|slot=0;read=1;status=0",
    SHARED_BYTES[0],
    "S6EXIT|case=cat-shared;status=0",
    "S7RHELD|side=native;errno=24;held=8;status=0",
    SHARED_BYTES[0],
    "S6EXIT|case=cat-shared;status=0",
    LINUX_WITNESS,
    "S7JQUEUE|queued=1;denied=13;mapped_busy=11;reopen=1;held=8",
    "S7RREV|slot=0;ack=0;status=0",
    "S7ROLD|errno=13;status=0",
    "S7RBAL|refill=8;errno=24;held=0",
    "S7RNEW|slot=0;read=1;status=0",
    "S7ISO|mode=revoke;held=8;revoked=1;other=linux;progress=1;status=0",
    "S7JCLEAN|clients=2;active=0;status=0",
    "S7JLEDGER|phase=1;active=0;pending=0;manager=0",
    "S9ASYNC|case=crash_before_admit;status=0",
    "S9ASYNC|case=crash_after_admit;status=0",
    "S9ASYNC|case=crash_after_effect;status=0",
    "S9ASYNC|case=crash_after_exec;status=0",
    "S9ASYNC|case=crash_after_result;status=0",
    "S7JLATE|old=6;new=8;same_slot=1;sender_changed=1;rejected=1;fresh=1",
    "S9ASYNC|case=crash_points_dynamic_tls;status=0",
    "S9ASYNCDONE|fail=0",
    "S7ISOC|case=crash;windows=5;client=c;exit=0;status=0",
    SHARED_BYTES[0],
    "S6EXIT|case=cat-shared;status=0",
    SHARED_BYTES[0],
    "S6EXIT|case=cat-shared;status=0",
    LINUX_WITNESS,
    "S7ISO|mode=crash;windows=5;client=c;other=linux;progress=1;status=0",
    "S7JLEDGER|phase=2;active=0;pending=0;manager=0",
];
#[cfg(feature = "abi-joint")]
pub(crate) fn test_joint() -> Result<(), String> {
    use prima_runtime::protocol::{SERVICE_IMAGE_KIND_ABI_ISOLATION_CRASH, SERVICE_IMAGE_KIND_TTY};
    let crash = image::build_crash_client_elf()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/prima-os");
    let manifest = isolation_manifest(
        &dir,
        SERVICE_IMAGE_KIND_ABI_ISOLATION_REVOKE,
        &[
            (
                SERVICE_IMAGE_KIND_TTY,
                Path::new(env!("CARGO_BIN_FILE_PRIMA_SERVICES_prima-tty")),
            ),
            (SERVICE_IMAGE_KIND_ABI_ISOLATION_CRASH, &crash),
        ],
    )?;
    let images = image::package_images(|target| image::write_manifest(target, manifest))?;
    for run in 1..=2 {
        #[cfg(feature = "smp-runtime")]
        let output = qemu::run_isolation_smp(&images.bios)?;
        #[cfg(not(feature = "smp-runtime"))]
        let output = qemu::run_bios_linux_capture(&images.bios)?;
        fs::write(dir.join(format!("S7JOINT-{run}.log")), &output).map_err(|e| e.to_string())?;
        if output.contains("PANIC|")
            || output.contains("|event=panic|")
            || !isolation_passed(&output, JOINT)
        {
            return Err(format!(
                "joint run {run}: unexpected trace\n{}",
                tail(&output)
            ));
        }
        println!("PASS S7JOINT run={run} checks={}", JOINT.len());
    }
    Ok(())
}
#[cfg(feature = "abi-joint")]
#[test]
fn joint_rejects_missing_duplicate_reordered_and_failed_events() {
    assert!(isolation_passed(&JOINT.join("\n"), JOINT));
    for i in 0..JOINT.len() {
        let mut copy = JOINT.to_vec();
        copy.remove(i);
        assert!(!isolation_passed(&copy.join("\n"), JOINT));
        let mut copy = JOINT.to_vec();
        copy.insert(i, JOINT[i]);
        assert!(!isolation_passed(&copy.join("\n"), JOINT));
        copy.remove(i);
        copy.swap(i, (i + 1) % JOINT.len());
        assert!(!isolation_passed(&copy.join("\n"), JOINT));
    }
}
