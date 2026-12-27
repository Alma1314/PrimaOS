//! 切片 AI（SPEC-080）收口门禁与可信面（TCB）量化指标。
//!
//! `lint` 子命令把 framekernel 的边界变成**可复跑的门禁**：`fmt --check`、`clippy -D warnings`、
//! 内核在 `deny(unsafe_code)` 下编到裸机 target，以及**源码级断言内核零 `unsafe`**（含测试代码）。
//! `tcb` 子命令实现差距分析 **G3** 要求的可证伪度量：可信代码行占比，用于观察其增长趋势。
//!
//! 可信面统计 x86_64 OSTD 与共享映射访问原语。用户态递送单列。
//! 对照面覆盖公共内核、HAL，以及 x86_64 的 kernel、entry、probe 和 abi。
//! （`cosir`/`cosir_state` 是可执行模型、`xtask` 是构建工具，都不进内核镜像，故不计入）。

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const TRUSTED_DIR: &str = "arch/x86_64/ostd/src";
const MECHANISM_DIR: &str = "arch/x86_64/kernel/src";
const SAFE_DIRS: [&str; 6] = [
    "kernel/src",
    "hal/src",
    MECHANISM_DIR,
    "arch/x86_64/entry/src",
    "arch/x86_64/probe/src",
    "arch/x86_64/abi/src",
];
const KERNEL_TARGET: &str = "x86_64-unknown-none";
/// Neutral layers covered by the S6-X3 personality-policy guard.
///
/// R7 adds the second-architecture ABI/kernel/ostd/entry/probe sources so the
/// same source guard also covers the AArch64 mechanisms added in stage 7-H.
const PERSONALITY_DIRS: [&str; 18] = [
    "kernel/src",
    "hal/src",
    MECHANISM_DIR,
    "arch/x86_64/entry/src",
    "arch/x86_64/probe/src",
    "arch/x86_64/abi/src",
    "cosir/src",
    TRUSTED_DIR,
    "mapped-access/src",
    "arch/x86_64/ostd/fault/src",
    "arch/x86_64/runtime/src",
    "prima-runtime/src",
    "prima-abi/src",
    "arch/aarch64/abi/src",
    "arch/aarch64/kernel/src",
    "arch/aarch64/ostd/src",
    "arch/aarch64/entry/src",
    "arch/aarch64/probe/src",
];

/// `cargo xtask lint`：全部收口门禁。
pub fn lint_command(args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(usage());
    }
    let root = workspace_root()?;

    run_cargo(&root, &["fmt", "--all", "--check"])?;
    println!("PASS fmt --all --check");

    run_cargo(
        &root,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    println!("PASS clippy -D warnings");

    // 编译期证明：内核（lib + bin）在 `#![deny(unsafe_code)]` 下可编到裸机 target。
    let platform = root.join("arch/x86_64");
    run_cargo(&platform, &["fmt", "--all", "--check"])?;
    run_cargo(
        &platform,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    run_cargo(
        &platform,
        &[
            "build",
            "--locked",
            "-p",
            "prima-x86_64-entry",
            "--target",
            KERNEL_TARGET,
        ],
    )?;
    println!("PASS kernel builds under deny(unsafe_code) for {KERNEL_TARGET}");

    // 源码级证明：内核 crate 里连测试代码都不出现 `unsafe` 标识符，也不出现 allow 豁免。
    let scanned = scan_safe_sources(&root)?;
    if !scanned.hits.is_empty() {
        return Err(format!(
            "kernel crate must contain no `unsafe`: {} hit(s): {}",
            scanned.hits.len(),
            scanned.hits.join(", ")
        ));
    }
    if scanned.allowances > 0 {
        return Err(format!(
            "kernel crate must contain no `#[allow(unsafe_code)]`: {} found",
            scanned.allowances
        ));
    }
    println!(
        "PASS shared kernel, HAL and x86_64 kernel, entry, probe and ABI have zero `unsafe` ({} files scanned)",
        scanned.files
    );
    check_personality_boundary(&root)?;
    println!("PASS S6-X3 personality boundary (legacy native clone flags scoped)");
    Ok(())
}

/// Narrow source guard, not a proof about arbitrary numeric dispatch tables.
/// Stage 5's native clone adapter remains scoped to its existing function;
/// it is not used to interpret gated clients' Linux calls.
fn personality_hits(source: &str, native_clone_adapter: bool) -> Vec<(usize, String)> {
    const LEGACY_CLONE_FLAGS: &[&str] = &[
        "CLONE_VM",
        "CLONE_FS",
        "CLONE_FILES",
        "CLONE_SIGHAND",
        "CLONE_THREAD",
        "CLONE_SYSVSEM",
        "CLONE_SETTLS",
        "CLONE_PARENT_SETTID",
        "CLONE_CHILD_CLEARTID",
        "CLONE_CHILD_SETTID",
        "CLONE_DETACHED",
    ];
    // R7: Linux syscall names used by the frozen profiles/whitelists. Native
    // names that collide with Linux spellings (SYS_CLONE, SYS_WAIT4) belong to
    // the frozen prima-abi ledger and are intentionally not listed here.
    const LINUX_CALLS: &[&str] = &[
        "SYS_READ",
        "SYS_WRITE",
        "SYS_OPEN",
        "SYS_CLOSE",
        "SYS_OPENAT",
        "SYS_MMAP",
        "SYS_MUNMAP",
        "SYS_BRK",
        "SYS_FUTEX",
        "SYS_ARCH_PRCTL",
        "SYS_RT_SIGACTION",
        "SYS_RT_SIGPROCMASK",
        "SYS_RT_SIGRETURN",
        "SYS_EXIT_GROUP",
        "SYS_EXIT",
        "SYS_EXECVE",
        "SYS_KILL",
        "SYS_TGKILL",
        "SYS_IOCTL",
        "SYS_GETDENTS64",
        "SYS_NEWFSTATAT",
        "SYS_STATX",
        "SYS_LSEEK",
        "SYS_READV",
        "SYS_WRITEV",
        "SYS_PREAD64",
        "SYS_PWRITE64",
        "SYS_DUP",
        "SYS_DUP2",
        "SYS_DUP3",
        "SYS_GETPID",
        "SYS_GETPPID",
        "SYS_GETTID",
        "SYS_GETCWD",
        "SYS_CHDIR",
        "SYS_FCHDIR",
        "SYS_MKDIR",
        "SYS_MKDIRAT",
        "SYS_UNLINK",
        "SYS_UNLINKAT",
        "SYS_RMDIR",
        "SYS_RENAME",
        "SYS_RENAMEAT",
        "SYS_SYMLINK",
        "SYS_SYMLINKAT",
        "SYS_READLINK",
        "SYS_READLINKAT",
        "SYS_CHMOD",
        "SYS_FCHMOD",
        "SYS_FCHMODAT",
        "SYS_UMASK",
        "SYS_NANOSLEEP",
        "SYS_CLOCK_GETTIME",
        "SYS_GETTIMEOFDAY",
        "SYS_SET_TID_ADDRESS",
        "SYS_MREMAP",
        "SYS_MPROTECT",
        "SYS_FCNTL",
        "SYS_SOCKET",
        "SYS_SENDTO",
        "SYS_RECVFROM",
        "SYS_BIND",
        "SYS_GETSOCKNAME",
        "SYS_SETSOCKOPT",
        "SYS_GETSOCKOPT",
        "SYS_CONNECT",
        "SYS_LISTEN",
        "SYS_ACCEPT",
        "SYS_SHUTDOWN",
        "SYS_PRLIMIT64",
        "SYS_GETRLIMIT",
        "SYS_SETRLIMIT",
        "SYS_GETUID",
        "SYS_GETEUID",
        "SYS_GETGID",
        "SYS_GETEGID",
        "SYS_FSYNC",
        "SYS_FDATASYNC",
        "SYS_TRUNCATE",
        "SYS_FTRUNCATE",
        "SYS_STAT",
        "SYS_LSTAT",
        "SYS_FSTAT",
        "SYS_ACCESS",
        "SYS_FACCESSAT",
        "SYS_PIPE",
        "SYS_PIPE2",
        "SYS_POLL",
        "SYS_PPOLL",
        "SYS_SELECT",
        "SYS_EPOLL_CREATE",
        "SYS_EPOLL_CTL",
        "SYS_EPOLL_WAIT",
        "SYS_SETHOSTNAME",
        "SYS_UNAME",
        "SYS_SYSINFO",
        "SYS_LINK",
        "SYS_LINKAT",
        "SYS_MOUNT",
        "SYS_UMOUNT2",
        "SYS_PRCTL",
        "SYS_VFORK",
        "SYS_SET_ROBUST_LIST",
        "SYS_RSEQ",
    ];
    let mut hits = Vec::new();
    let mut in_native_clone = false;
    for (index, line) in strip_comments(source).lines().enumerate() {
        if native_clone_adapter && line.starts_with("fn clone_call(") {
            in_native_clone = true;
        }
        for token in line
            .split(|c: char| !is_identifier_char(c))
            .filter(|s| !s.is_empty())
        {
            let lower = token.to_ascii_lowercase();
            let linux_mapping = lower.contains("linux")
                && ["syscall", "errno", "dispatch"]
                    .iter()
                    .any(|s| lower.contains(s));
            if token.starts_with("__NR_")
                || token.starts_with("LINUX_")
                || token.starts_with("FUTEX_")
                || LINUX_CALLS.contains(&token)
                || linux_mapping
                || token.starts_with("CLONE_")
                    && !(in_native_clone && LEGACY_CLONE_FLAGS.contains(&token))
            {
                hits.push((index + 1, token.to_owned()));
            }
        }
        if line == "}" {
            in_native_clone = false;
        }
    }
    hits
}

fn check_personality_boundary(root: &Path) -> Result<(), String> {
    for directory in PERSONALITY_DIRS {
        let mut files = Vec::new();
        collect_rust_files(&root.join(directory), &mut files)?;
        files.sort();
        for file in files {
            let source = fs::read_to_string(&file)
                .map_err(|error| format!("failed to read {}: {error}", file.display()))?;
            let hits =
                personality_hits(&source, file == root.join(MECHANISM_DIR).join("syscall.rs"));
            if !hits.is_empty() {
                return Err(format!(
                    "S6-X3 personality policy in {}: {hits:?}",
                    file.display()
                ));
            }
        }
    }
    Ok(())
}

/// `cargo xtask tcb`：打印可信面占比（G3 的可证伪度量）。
pub fn tcb_command(args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(usage());
    }
    let root = workspace_root()?;
    let runtime = scan_unsafe(&root.join("arch/x86_64/runtime/src"))?;
    println!(
        "TCB separate user runtime lines={} unsafe={}",
        runtime.code_lines,
        runtime.hits.len()
    );
    let report = tcb_report(&root)?;
    println!(
        "TCB trusted_lines={} mechanism_lines={} total_lines={} ratio={:.2}%",
        report.trusted_lines,
        report.mechanism_lines,
        report.total_lines(),
        report.ratio_percent()
    );
    println!(
        "TCB unsafe_tokens trusted={} mechanism={}",
        report.trusted_unsafe, report.mechanism_unsafe
    );
    if report.mechanism_unsafe != 0 {
        return Err(format!(
            "mechanism layer must carry zero `unsafe` tokens, found {}",
            report.mechanism_unsafe
        ));
    }
    let coupling = kernel_service_coupling(&root)?;
    println!(
        "TCB kernel_service_coupling include_bytes={} prima_user_dep={} service_name_lines={} protocol_lines={}",
        coupling.include_bytes,
        coupling.prima_user_dep,
        coupling.service_name_lines,
        coupling.protocol_lines
    );
    if coupling.include_bytes != 0 {
        return Err(format!(
            "EXO-1 regression: x86_64 safe sources contain {} `include_bytes!`",
            coupling.include_bytes
        ));
    }
    if coupling.prima_user_dep {
        return Err("EXO-1 regression: mechanism package depends on a user program".to_owned());
    }
    println!("PASS tcb metric");
    Ok(())
}

/// EXO-1 起持续约束的“内核-服务耦合面”计数（只报数/守住 0 回归）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct KernelServiceCoupling {
    include_bytes: usize,
    prima_user_dep: bool,
    service_name_lines: usize,
    protocol_lines: usize,
}

fn kernel_service_coupling(root: &Path) -> Result<KernelServiceCoupling, String> {
    let mut coupling = KernelServiceCoupling::default();
    for role in SAFE_DIRS {
        let manifest = root.join(role).with_file_name("Cargo.toml");
        let cargo = fs::read_to_string(&manifest)
            .map_err(|error| format!("failed to read {}: {error}", manifest.display()))?;
        coupling.prima_user_dep |= cargo.lines().any(|line| {
            let line = line.split('#').next().unwrap_or_default();
            [
                "prima-user",
                "prima-apps",
                "prima-services",
                "prima-drivers",
                "prima-probes",
            ]
            .iter()
            .any(|name| line.contains(name))
        });
    }
    for file in safe_sources(root)? {
        let text = fs::read_to_string(&file)
            .map_err(|error| format!("failed to read {}: {error}", file.display()))?;
        for line in text.lines() {
            if line.contains("include_bytes!") {
                coupling.include_bytes += 1;
            }
            if line.contains("SERVICE_NAME_") || line.contains("service_name(b\"") {
                coupling.service_name_lines += 1;
            }
            if line.contains("SERVICE_") || line.contains("SERVICEMGR_") {
                coupling.protocol_lines += 1;
            }
        }
    }
    Ok(coupling)
}

/// 可信面/机制层的行数与 `unsafe` 计数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcbReport {
    pub trusted_lines: usize,
    pub mechanism_lines: usize,
    pub trusted_unsafe: usize,
    pub mechanism_unsafe: usize,
}

impl TcbReport {
    pub fn total_lines(&self) -> usize {
        self.trusted_lines + self.mechanism_lines
    }

    /// 可信代码行占（可信面 + 机制层）的百分比。总数不可能为 0（两个目录都非空）。
    pub fn ratio_percent(&self) -> f64 {
        self.trusted_lines as f64 * 100.0 / self.total_lines() as f64
    }
}

fn tcb_report(root: &Path) -> Result<TcbReport, String> {
    let trusted = scan_unsafe(&root.join(TRUSTED_DIR))?;
    let fault = scan_unsafe(&root.join("arch/x86_64/ostd/fault/src"))?;
    let access = scan_unsafe(&root.join("mapped-access/src"))?;
    let mechanism = scan_safe_sources(root)?;
    Ok(TcbReport {
        trusted_lines: trusted.code_lines + access.code_lines + fault.code_lines,
        mechanism_lines: mechanism.code_lines,
        trusted_unsafe: trusted.hits.len() + access.hits.len() + fault.hits.len(),
        mechanism_unsafe: mechanism.hits.len(),
    })
}

/// 递归扫描目录下全部 `.rs`，统计代码行、`unsafe` 标识符与 allow 豁免。
fn safe_sources(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for directory in SAFE_DIRS {
        let before = files.len();
        collect_rust_files(&root.join(directory), &mut files)?;
        if before == files.len() {
            return Err(format!("empty mechanism directory: {directory}"));
        }
    }
    Ok(files)
}

fn scan_safe_sources(root: &Path) -> Result<Scan, String> {
    scan_files(safe_sources(root)?)
}

fn scan_unsafe(directory: &Path) -> Result<Scan, String> {
    let mut files = Vec::new();
    collect_rust_files(directory, &mut files)?;
    scan_files(files)
}

fn scan_files(mut files: Vec<PathBuf>) -> Result<Scan, String> {
    files.sort();

    let mut scan = Scan::default();
    for file in &files {
        let source = fs::read_to_string(file)
            .map_err(|error| format!("failed to read {file:?}: {error}"))?;
        let report = scan_source(&source);
        scan.files += 1;
        scan.code_lines += report.code_lines;
        scan.allowances += report.allowances;
        for line in report.unsafe_lines {
            scan.hits.push(format!("{}:{line}", file.display()));
        }
    }
    Ok(scan)
}

#[derive(Default)]
struct Scan {
    files: usize,
    code_lines: usize,
    allowances: usize,
    hits: Vec<String>,
}

/// 单文件扫描结果（测试可直接驱动）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceReport {
    pub code_lines: usize,
    pub unsafe_lines: Vec<usize>,
    pub allowances: usize,
}

/// 扫描一段 Rust 源码：剥离注释与字符串后统计。
pub fn scan_source(source: &str) -> SourceReport {
    let stripped = strip_comments(source);
    let mut code_lines = 0;
    let mut unsafe_lines = Vec::new();
    let mut allowances = 0;
    for (index, line) in stripped.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        code_lines += 1;
        if line.contains("allow(unsafe_code)") {
            allowances += 1;
        }
        if contains_word(line, "unsafe") {
            unsafe_lines.push(index + 1);
        }
    }
    SourceReport {
        code_lines,
        unsafe_lines,
        allowances,
    }
}

/// `line` 中是否出现**独立标识符** `word`（前后不得是标识符字符）。
///
/// 用于把 lint 名（`unsafe_code`、`unsafe_op_in_unsafe_fn`）与 `unsafe` 关键字区分开。
fn contains_word(line: &str, word: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let needle: Vec<char> = word.chars().collect();
    if needle.is_empty() || needle.len() > chars.len() {
        return false;
    }
    for start in 0..=chars.len() - needle.len() {
        if chars[start..start + needle.len()] != needle[..] {
            continue;
        }
        let before_ok = start == 0 || !is_identifier_char(chars[start - 1]);
        let after_ok = chars
            .get(start + needle.len())
            .is_none_or(|next| !is_identifier_char(*next));
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn is_identifier_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// 剥离 `//` 行注释与 `/* */` 块注释；字符串字面量的内容同样被清空（避免字符串里的
/// `unsafe`/`//` 造成误判）。**换行一律保留**，故行号在剥离前后一致。
pub fn strip_comments(source: &str) -> String {
    #[derive(PartialEq)]
    enum State {
        Normal,
        Str,
        Line,
        Block(u32),
    }

    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut state = State::Normal;
    let mut index = 0;
    while index < chars.len() {
        let current = chars[index];
        let next = chars.get(index + 1).copied();
        match state {
            State::Normal => {
                if current == '"' {
                    state = State::Str;
                    out.push(' ');
                } else if current == '/' && next == Some('/') {
                    state = State::Line;
                    index += 1;
                } else if current == '/' && next == Some('*') {
                    state = State::Block(1);
                    index += 1;
                } else if current == '\'' && char_literal_len(&chars, index).is_some() {
                    // 字符字面量（可能是 `'"'`）整体跳过：否则其中的引号会被误判为字符串起点。
                    index += char_literal_len(&chars, index).expect("checked above") - 1;
                } else {
                    out.push(current);
                }
            }
            State::Str => {
                if current == '\\' {
                    index += 1;
                } else if current == '"' {
                    state = State::Normal;
                } else if current == '\n' {
                    out.push('\n');
                }
            }
            State::Line => {
                if current == '\n' {
                    out.push('\n');
                    state = State::Normal;
                }
            }
            State::Block(depth) => {
                if current == '\n' {
                    out.push('\n');
                } else if current == '/' && next == Some('*') {
                    state = State::Block(depth + 1);
                    index += 1;
                } else if current == '*' && next == Some('/') {
                    state = if depth == 1 {
                        State::Normal
                    } else {
                        State::Block(depth - 1)
                    };
                    index += 1;
                }
            }
        }
        index += 1;
    }
    out
}

/// 若 `chars[start]` 是字符字面量的起点，返回其总长度（含首尾引号）。
///
/// 用于把 `'"'` 这类字面量整体跳过。生命周期（`'a`）没有闭合引号，故返回 `None`。
fn char_literal_len(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'\'') {
        return None;
    }
    match chars.get(start + 1)? {
        '\\' => {
            // 转义形：跳过 `\` 与其后的转义字符，再找闭合引号（`'\n'`、`'\''`、`'\u{...}'`）。
            let mut index = start + 3;
            while index < chars.len() {
                if chars[index] == '\'' {
                    return Some(index - start + 1);
                }
                index += 1;
            }
            None
        }
        _ if chars.get(start + 2) == Some(&'\'') => Some(3),
        _ => None,
    }
}

fn collect_rust_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("failed to list {directory:?}: {error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("failed to read entry: {error}"))?;
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

fn workspace_root() -> Result<PathBuf, String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("cannot locate the workspace root above {manifest:?}"))
}

fn run_cargo(root: &Path, args: &[&str]) -> Result<(), String> {
    let status = Command::new("cargo")
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|error| format!("failed to run `cargo {}`: {error}", args.join(" ")))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed: {status}", args.join(" ")))
    }
}

pub fn arm_audit(check: bool) -> Result<(), String> {
    let root = workspace_root()?.join("arch/aarch64");
    if check {
        run_cargo(&root, &["fmt", "--all", "--check"])?;
    }
    for role in ["kernel", "abi", "entry", "probe", "ostd"] {
        let scan = scan_unsafe(&root.join(role).join("src"))?;
        println!(
            "AArch64 {role} files={} lines={} unsafe={}",
            scan.files,
            scan.code_lines,
            scan.hits.len()
        );
        if scan.files == 0
            || (matches!(role, "kernel" | "abi") && (!scan.hits.is_empty() || scan.allowances > 0))
        {
            return Err(format!("invalid AArch64 {role} boundary: {:?}", scan.hits));
        }
    }
    Ok(())
}

fn usage() -> String {
    "usage: cargo xtask <lint|tcb>".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personality_guard_rejects_policy_markers_but_allows_neutral_mechanisms() {
        for source in [
            "const __NR_read: u64 = 0;",
            "const LINUX_SYS_READ: u64 = 0;",
            "fn linux_errno() {}",
            "fn errno_to_linux() {}",
            "fn linux_syscall() {}",
            "match nr { SYS_READ => read(), _ => 0 }",
            "const FUTEX_WAIT: u64 = 0;",
            "const CLONE_NEWPID: u64 = 0x20000000;",
            "const CLONE_VM: u64 = 0x100;",
            "match nr { SYS_EXECVE => 0, _ => 0 }",
            "let fd = SYS_GETDENTS64;",
            "let _ = SYS_OPENAT;",
            "fn poll() { let _ = SYS_EPOLL_WAIT; }",
        ] {
            assert!(
                !personality_hits(source, false).is_empty(),
                "missed {source}"
            );
        }
        assert!(personality_hits(
            "// Linux __NR_read\nlet text = \"LINUX_ERRNO\";\nfn gate_reply(value: u64) {}\nconst SYS_CLONE: u64 = 48;\nconst SYS_WAIT4: u64 = 53;\nconst RANDOM: u64 = 25;",
            false,
        ).is_empty());
        let legacy = "fn clone_call(flags: u64) {\n    const CLONE_VM: u64 = 0x100;\n}\n";
        assert!(personality_hits(legacy, true).is_empty());
        assert!(
            !personality_hits(&format!("{legacy}const CLONE_VM: u64 = 0x100;"), true).is_empty()
        );
        assert!(!personality_hits(&legacy.replace("CLONE_VM", "CLONE_NEWPID"), true).is_empty());
    }

    #[test]
    fn repository_keeps_personality_policy_out_of_neutral_layers() {
        check_personality_boundary(&workspace_root().unwrap()).unwrap();
    }

    fn temp_boundary_root() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "prima-s6x3-injected-boundary-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        for directory in PERSONALITY_DIRS {
            fs::create_dir_all(root.join(directory)).unwrap();
        }
        root
    }

    /// Negative witnesses: injecting a cross-layer dependency into any scanned
    /// neutral layer must be rejected by the same directory scan `xtask lint`
    /// runs. The registered legacy clone adapter is only tolerated inside
    /// `arch/x86_64/kernel/src/syscall.rs::clone_call`.
    #[test]
    fn personality_boundary_scan_rejects_injected_cross_layer_sources() {
        let root = temp_boundary_root();
        fs::write(
            root.join("kernel/src/clean.rs"),
            "pub const NEUTRAL: u64 = 1;\n",
        )
        .unwrap();
        check_personality_boundary(&root).expect("clean neutral tree must pass");

        let cases: [(&str, &str, &str); 5] = [
            (
                "kernel/src/injected.rs",
                "pub const __NR_read: u64 = 0;\n",
                "kernel syscall-name dependency",
            ),
            (
                "arch/aarch64/kernel/src/injected.rs",
                "pub fn linux_errno() -> u64 { 0 }\n",
                "aarch64 neutral-layer dependency",
            ),
            (
                "arch/x86_64/kernel/src/other.rs",
                "const CLONE_VM: u64 = 0x100;\n",
                "clone flags outside the registered adapter",
            ),
            (
                "cosir/src/injected.rs",
                "match nr { SYS_OPENAT => 0, _ => 0 };\n",
                "COSIR Linux syscall dispatch",
            ),
            (
                "prima-runtime/src/injected.rs",
                "const FUTEX_WAIT: u64 = 0;\n",
                "runtime futex policy constant",
            ),
        ];
        for (path, source, label) in cases {
            let file = root.join(path);
            fs::write(&file, source).unwrap();
            let error =
                check_personality_boundary(&root).expect_err(&format!("{label} must be rejected"));
            let name = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap();
            assert!(
                error.contains("S6-X3 personality policy") && error.contains(name),
                "{label}: unexpected error {error}"
            );
            fs::remove_file(&file).unwrap();
            check_personality_boundary(&root).expect("tree passes after removing injection");
        }

        let adapter = root.join("arch/x86_64/kernel/src/syscall.rs");
        fs::write(
            &adapter,
            "fn clone_call(flags: u64) {\n    const CLONE_VM: u64 = 0x100;\n}\n",
        )
        .unwrap();
        check_personality_boundary(&root).expect("legacy adapter stays scoped to clone_call");
        fs::write(&adapter, "const CLONE_FS: u64 = 0x200;\n").unwrap();
        assert!(check_personality_boundary(&root).is_err());

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn strip_comments_removes_line_and_nested_block_comments() {
        let source = "// unsafe\nlet a = 1; /* unsafe /* unsafe */ */\nlet b = 2;\n";
        let stripped = strip_comments(source);
        assert!(!stripped.contains("unsafe"));
        // 行号保持：三行都还在（首行只剩换行）。
        assert_eq!(stripped.lines().count(), 3);
        assert!(stripped.contains("let a = 1;"));
        assert!(stripped.contains("let b = 2;"));
    }

    #[test]
    fn strip_comments_blanks_string_literal_contents() {
        // 字符串里的 `unsafe` 与 `//` 都不得泄漏成 token 或被当作注释起点。
        let source = "let s = \"unsafe // not a comment\";\nlet x = 1;\n";
        let stripped = strip_comments(source);
        assert!(!stripped.contains("unsafe"));
        assert!(stripped.contains("let x = 1;"));
        // 字符串内的 `//` 起点之后的内容仍属同一行源码行（未被当注释吞掉）。
        assert_eq!(stripped.lines().count(), 2);
    }

    #[test]
    fn scan_source_flags_unsafe_and_allowances() {
        let source = "#![deny(unsafe_code)]\n#[allow(unsafe_code)]\nunsafe { asm!(\"nop\"); }\n";
        let report = scan_source(source);
        // 只有第 2、3 行算代码行（第 1 行也是代码行，共 3 行）。
        assert_eq!(report.code_lines, 3);
        assert_eq!(report.unsafe_lines, vec![3]);
        assert_eq!(report.allowances, 1);
    }

    #[test]
    fn scan_source_ignores_lint_names_that_are_not_the_token() {
        // `unsafe_code` / `unsafe_op_in_unsafe_fn` 是 lint 名，不是 `unsafe` 标识符。
        let source = "#![deny(unsafe_code)]\n#![deny(unsafe_op_in_unsafe_fn)]\n";
        let report = scan_source(source);
        assert!(report.unsafe_lines.is_empty());
        assert_eq!(report.allowances, 0);
    }

    #[test]
    fn scan_source_counts_only_non_blank_non_comment_lines() {
        let source = "// header\n\nlet a = 1;\n   \n/* block */\nlet b = 2;\n";
        assert_eq!(scan_source(source).code_lines, 2);
    }

    #[test]
    fn tcb_report_is_a_ratio_of_the_two_layers() {
        let report = TcbReport {
            trusted_lines: 25,
            mechanism_lines: 75,
            trusted_unsafe: 30,
            mechanism_unsafe: 0,
        };
        assert_eq!(report.total_lines(), 100);
        assert_eq!(report.ratio_percent(), 25.0);
    }

    #[test]
    fn scanned_repository_has_zero_unsafe_in_the_mechanism_layer() {
        let root = workspace_root().expect("workspace root");
        let mechanism = scan_safe_sources(&root).expect("scan kernel");
        assert!(
            mechanism.hits.is_empty(),
            "kernel must be unsafe-free, found {:?}",
            mechanism.hits
        );
        assert_eq!(mechanism.allowances, 0);
        // 信任面必须真的承载 unsafe（否则边界名不副实）。
        let trusted = scan_unsafe(&root.join(TRUSTED_DIR)).expect("scan framework");
        assert!(!trusted.hits.is_empty(), "trusted crate must carry unsafe");
        assert!(trusted.files > 0);
    }

    #[test]
    fn strip_comments_skips_char_literal_containing_a_quote() {
        // `'"'` 若被当成字符串起点，会把后续源码整段吞掉。
        let source = "let q = '\"';\nlet x = 1;\nunsafe fn f() {}\n";
        let stripped = strip_comments(source);
        assert!(stripped.contains("let x = 1;"));
        assert_eq!(scan_source(source).unsafe_lines, vec![3]);
    }

    #[test]
    fn char_literal_len_distinguishes_lifetimes_and_literals() {
        let chars = |s: &str| s.chars().collect::<Vec<char>>();
        assert_eq!(char_literal_len(&chars("'a' "), 0), Some(3));
        assert_eq!(char_literal_len(&chars("'\\n' "), 0), Some(4));
        assert_eq!(char_literal_len(&chars("'\\'' "), 0), Some(4));
        assert_eq!(char_literal_len(&chars("'a, b"), 0), None); // 生命周期
    }
}
