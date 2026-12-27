#!/usr/bin/env python3
"""R7 boundary audit for neutral layers (shared/platform kernels, Gate, COSIR).

Scans the same neutral directories as the S6-X3 guard in `xtask/src/lint.rs`
(including the R7 AArch64 extension) for:
- Linux syscall-name / clone-flag policy tokens (same marker classes as S6-X3,
  with the R7 Linux syscall-name set);
- symbolic POSIX errno names in Rust code tokens;
- POSIX-style path literals in string literals.

Documented contract boundaries are classified explicitly below: the 7-H frozen
negative-errno names (spec 2026-12-22), the registered legacy clone adapter
scope (`arch/x86_64/kernel/src/syscall.rs::clone_call`), and namespace/protocol
test fixtures. Every other hit is an unclassified finding and exits 1.
`--self-test` injects cross-layer violations into synthetic sources and checks
that each is rejected.
"""
from __future__ import annotations

import json
from pathlib import Path
import sys

sys.dont_write_bytecode = True

ROOT = Path(__file__).resolve().parent.parent

NEUTRAL_DIRS = [
    "kernel/src",
    "hal/src",
    "arch/x86_64/kernel/src",
    "arch/x86_64/entry/src",
    "arch/x86_64/probe/src",
    "arch/x86_64/abi/src",
    "cosir/src",
    "arch/x86_64/ostd/src",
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
]

LEGACY_CLONE_FLAGS = frozenset(
    {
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
    }
)

# Linux syscall names used by the frozen profiles/whitelists. Native names that
# collide with Linux spellings (SYS_CLONE, SYS_WAIT4) belong to prima-abi.
LINUX_CALLS = frozenset(
    """
    SYS_READ SYS_WRITE SYS_OPEN SYS_CLOSE SYS_OPENAT SYS_MMAP SYS_MUNMAP
    SYS_BRK SYS_FUTEX SYS_ARCH_PRCTL SYS_RT_SIGACTION SYS_RT_SIGPROCMASK
    SYS_RT_SIGRETURN SYS_EXIT_GROUP SYS_EXIT SYS_EXECVE SYS_KILL SYS_TGKILL
    SYS_IOCTL SYS_GETDENTS64 SYS_NEWFSTATAT SYS_STATX SYS_LSEEK SYS_READV
    SYS_WRITEV SYS_PREAD64 SYS_PWRITE64 SYS_DUP SYS_DUP2 SYS_DUP3 SYS_GETPID
    SYS_GETPPID SYS_GETTID SYS_GETCWD SYS_CHDIR SYS_FCHDIR SYS_MKDIR
    SYS_MKDIRAT SYS_UNLINK SYS_UNLINKAT SYS_RMDIR SYS_RENAME SYS_RENAMEAT
    SYS_SYMLINK SYS_SYMLINKAT SYS_READLINK SYS_READLINKAT SYS_CHMOD
    SYS_FCHMOD SYS_FCHMODAT SYS_UMASK SYS_NANOSLEEP SYS_CLOCK_GETTIME
    SYS_GETTIMEOFDAY SYS_SET_TID_ADDRESS SYS_MREMAP SYS_MPROTECT SYS_FCNTL
    SYS_SOCKET SYS_SENDTO SYS_RECVFROM SYS_BIND SYS_GETSOCKNAME
    SYS_SETSOCKOPT SYS_GETSOCKOPT SYS_CONNECT SYS_LISTEN SYS_ACCEPT
    SYS_SHUTDOWN SYS_PRLIMIT64 SYS_GETRLIMIT SYS_SETRLIMIT SYS_GETUID
    SYS_GETEUID SYS_GETGID SYS_GETEGID SYS_FSYNC SYS_FDATASYNC SYS_TRUNCATE
    SYS_FTRUNCATE SYS_STAT SYS_LSTAT SYS_FSTAT SYS_ACCESS SYS_FACCESSAT
    SYS_PIPE SYS_PIPE2 SYS_POLL SYS_PPOLL SYS_SELECT SYS_EPOLL_CREATE
    SYS_EPOLL_CTL SYS_EPOLL_WAIT SYS_SETHOSTNAME SYS_UNAME SYS_SYSINFO
    SYS_LINK SYS_LINKAT SYS_MOUNT SYS_UMOUNT2 SYS_PRCTL SYS_VFORK
    SYS_SET_ROBUST_LIST SYS_RSEQ
    """.split()
)

LINUX_ERRNO_NAMES = frozenset(
    """
    EPERM ENOENT ESRCH EINTR EIO ENXIO E2BIG ENOEXEC EBADF ECHILD EAGAIN ENOMEM
    EACCES EFAULT EBUSY EEXIST EXDEV ENODEV ENOTDIR EISDIR EINVAL ENFILE EMFILE
    ENOTTY EFBIG ENOSPC ESPIPE EROFS EMLINK EPIPE ERANGE EDEADLK ENAMETOOLONG
    ENOSYS ENOTEMPTY ELOOP EOVERFLOW ECANCELED EALREADY ESTALE EADDRINUSE
    EAFNOSUPPORT EMSGSIZE EPROTONOSUPPORT EOPNOTSUPP EINPROGRESS ETIMEDOUT
    """
    .split()
)

# 7-H frozen COMPAT-TEST observation encoding (spec 2026-12-22 §3): POSIX errno
# names with the shared negative-errno values, not Linux personality policy.
ERRNO_BOUNDARY = {
    "cosir/src/a64_compat.rs": "7-H frozen negative-errno observation encoding",
    "arch/aarch64/abi/src/lib.rs": "7-H frozen negative-errno observation encoding",
    "arch/aarch64/kernel/src/kernel.rs": "7-H frozen negative-errno observation encoding",
}

SYSCALL_RS = "arch/x86_64/kernel/src/syscall.rs"


def strip_code(source: str) -> str:
    """Blank comments and string/char literal contents, preserving line numbers."""
    out: list[str] = []
    i = 0
    n = len(source)
    state = "normal"
    depth = 0
    while i < n:
        c = source[i]
        nxt = source[i + 1] if i + 1 < n else ""
        if state == "normal":
            if c == '"':
                state = "string"
                out.append(" ")
            elif c == "/" and nxt == "/":
                state = "line"
                i += 1
            elif c == "/" and nxt == "*":
                state = "block"
                depth = 1
                i += 1
            elif c == "'":
                length = _char_literal_len(source, i)
                if length is None:
                    out.append(c)
                else:
                    i += length - 1
            else:
                out.append(c)
        elif state == "string":
            if c == "\\":
                i += 1
            elif c == '"':
                state = "normal"
            elif c == "\n":
                out.append("\n")
        elif state == "line":
            if c == "\n":
                out.append("\n")
                state = "normal"
        elif state == "block":
            if c == "\n":
                out.append("\n")
            elif c == "/" and nxt == "*":
                depth += 1
                i += 1
            elif c == "*" and nxt == "/":
                depth -= 1
                i += 1
                if depth == 0:
                    state = "normal"
        i += 1
    return "".join(out)


def _char_literal_len(source: str, start: int) -> int | None:
    if start + 1 >= len(source):
        return None
    if source[start + 1] == "\\":
        index = start + 3
        while index < len(source) and source[index] != "\n":
            if source[index] == "'":
                return index - start + 1
            index += 1
        return None
    if start + 2 < len(source) and source[start + 2] == "'":
        return 3
    return None


def string_literals(source: str):
    """Yield (line, value) for regular Rust string literals outside comments."""
    line = 1
    i = 0
    n = len(source)
    state = "normal"
    depth = 0
    value: list[str] = []
    start_line = 1
    while i < n:
        c = source[i]
        nxt = source[i + 1] if i + 1 < n else ""
        if state == "normal":
            if c == "\n":
                line += 1
            elif c == '"':
                state = "string"
                value = []
                start_line = line
            elif c == "/" and nxt == "/":
                state = "line"
                i += 1
            elif c == "/" and nxt == "*":
                state = "block"
                depth = 1
                i += 1
            elif c == "'":
                length = _char_literal_len(source, i)
                i += max(length or 1, 1) - 1
        elif state == "string":
            if c == "\\":
                if i + 1 < n:
                    escaped = source[i + 1]
                    if escaped == "\n":
                        line += 1
                    value.append("\0" if escaped == "0" else escaped)
                i += 1
            elif c == '"':
                yield start_line, "".join(value)
                state = "normal"
            elif c == "\n":
                line += 1
                value.append("\n")
            else:
                value.append(c)
        elif state == "line":
            if c == "\n":
                line += 1
                state = "normal"
        elif state == "block":
            if c == "\n":
                line += 1
            elif c == "/" and nxt == "*":
                depth += 1
                i += 1
            elif c == "*" and nxt == "/":
                depth -= 1
                i += 1
                if depth == 0:
                    state = "normal"
        i += 1


def _tokens(line: str):
    token: list[str] = []
    for c in line:
        if c.isalnum() or c == "_":
            token.append(c)
        elif token:
            yield "".join(token)
            token = []
    if token:
        yield "".join(token)


def policy_hits(rel_path: str, source: str):
    """S6-X3-style marker hits (Linux syscall names, errno dispatch, clones)."""
    hits = []
    in_native_clone = False
    for index, line in enumerate(strip_code(source).splitlines(), 1):
        if rel_path == SYSCALL_RS and line.startswith("fn clone_call("):
            in_native_clone = True
        for token in _tokens(line):
            lower = token.lower()
            linux_mapping = "linux" in lower and any(
                word in lower for word in ("syscall", "errno", "dispatch")
            )
            if token.startswith("__NR_") or token.startswith("LINUX_"):
                hits.append((index, token, "linux-syscall-marker"))
            elif token.startswith("FUTEX_"):
                hits.append((index, token, "linux-syscall-marker"))
            elif token in LINUX_CALLS or linux_mapping:
                hits.append((index, token, "linux-syscall-marker"))
            elif token.startswith("CLONE_"):
                if in_native_clone and token in LEGACY_CLONE_FLAGS:
                    hits.append((index, token, "clone-adapter-scope"))
                else:
                    hits.append((index, token, "clone-policy"))
        if line == "}":
            in_native_clone = False
    return hits


def errno_hits(source: str):
    hits = []
    for index, line in enumerate(strip_code(source).splitlines(), 1):
        for token in _tokens(line):
            if token in LINUX_ERRNO_NAMES:
                hits.append((index, token, "errno-symbol"))
    return hits


def path_hits(source: str):
    hits = []
    lines = source.splitlines()
    for line, value in string_literals(source):
        raw = lines[line - 1] if 0 < line <= len(lines) else ""
        if any(marker in raw for marker in ("#[path", "include_bytes!", "include_str!", 'env!("OUT_DIR")')):
            continue
        if not value or len(value) > 96 or any(c.isspace() or c == "\0" for c in value):
            continue
        if value == "/" or value.startswith("/") and len(value) > 1:
            if all(c.isalnum() or c in "._-/{}" for c in value):
                hits.append((line, value, "path-literal"))
        elif "/" in value and all(c.isalnum() or c in "._-" for c in value.split("/")[-1]):
            parts = value.split("/")
            if len(parts) > 1 and all(p and all(c.isalnum() or c in "._-" for c in p) for p in parts):
                hits.append((line, value, "path-literal"))
    return hits


def audit(root: Path):
    findings = []
    classified = []
    files = 0
    for directory in NEUTRAL_DIRS:
        base = root / directory
        if not base.is_dir():
            findings.append({"path": directory, "line": 0, "value": "<missing>", "kind": "missing-layer"})
            continue
        for path in sorted(base.rglob("*.rs")):
            rel = path.relative_to(root).as_posix()
            source = path.read_text(encoding="utf-8", errors="replace")
            files += 1
            for line, token, kind in policy_hits(rel, source):
                entry = {"path": rel, "line": line, "value": token, "kind": kind}
                if kind == "clone-adapter-scope":
                    classified.append(entry)
                else:
                    findings.append(entry)
            for line, token, kind in errno_hits(source):
                entry = {"path": rel, "line": line, "value": token, "kind": kind}
                if rel in ERRNO_BOUNDARY:
                    classified.append({**entry, "basis": ERRNO_BOUNDARY[rel]})
                else:
                    findings.append(entry)
            for line, value, kind in path_hits(source):
                entry = {"path": rel, "line": line, "value": value, "kind": kind}
                if _path_is_fixture(rel):
                    classified.append({**entry, "basis": "namespace/protocol test fixture"})
                else:
                    findings.append(entry)
    return {"files": files, "findings": findings, "classified": classified}


def _path_is_fixture(rel: str) -> bool:
    fixtures = {
        "kernel/src/namespace.rs",
        "arch/x86_64/kernel/src/bootstrap.rs",
        "cosir/src/authority/tests.rs",
        "cosir/src/a64_compat.rs",
        "prima-runtime/src/bulk.rs",
        "prima-runtime/src/recovery/client.rs",
        "arch/aarch64/kernel/src/elf.rs",
    }
    return rel in fixtures


def check_source(rel_path: str, source: str):
    """Classify one synthetic or real source; used by --self-test."""
    found = []
    for line, token, kind in policy_hits(rel_path, source):
        found.append((line, token, "ok" if kind == "clone-adapter-scope" else "reject"))
    for line, token, kind in errno_hits(source):
        found.append((line, token, "ok" if rel_path in ERRNO_BOUNDARY else "reject"))
    for line, value, kind in path_hits(source):
        found.append((line, value, "ok" if _path_is_fixture(rel_path) else "reject"))
    return found


def selftest() -> int:
    cases = [
        ("kernel/src/injected.rs", "pub const __NR_read: u64 = 0;\n", "reject"),
        ("kernel/src/injected.rs", "fn linux_errno_dispatch() {}\n", "reject"),
        ("cosir/src/injected.rs", "match nr { SYS_OPENAT => 0, _ => 0 };\n", "reject"),
        ("arch/x86_64/kernel/src/injected.rs", "const CLONE_NEWPID: u64 = 0x20000000;\n", "reject"),
        ("arch/aarch64/kernel/src/injected.rs", "let _ = SYS_EXECVE;\n", "reject"),
        ("prima-abi/src/injected.rs", "const FUTEX_WAIT: u64 = 0;\n", "reject"),
        ("cosir/src/new.rs", "const EACCES: i64 = -13;\n", "reject"),
        ("kernel/src/new.rs", 'const P: &[u8] = b"/proc/self/status";\n', "reject"),
        ("kernel/src/clean.rs", "pub const NEUTRAL: u64 = 1;\n", None),
        (
            "arch/x86_64/kernel/src/syscall.rs",
            "fn clone_call(flags: u64) {\n    const CLONE_VM: u64 = 0x100;\n}\n",
            "ok",
        ),
        (
            "arch/x86_64/kernel/src/syscall.rs",
            "const CLONE_VM: u64 = 0x100;\n",
            "reject",
        ),
        ("cosir/src/a64_compat.rs", "const EINVAL: i64 = -22;\n", "ok"),
        ("arch/aarch64/kernel/src/kernel.rs", "return Err(EACCES);\n", "ok"),
    ]
    for rel, source, expected in cases:
        verdicts = [verdict for _, _, verdict in check_source(rel, source)]
        if expected is None:
            if verdicts:
                print(f"SELFTEST FAIL clean source flagged: {rel} {verdicts}")
                return 1
        elif expected not in verdicts or "reject" in verdicts and expected == "ok":
            print(f"SELFTEST FAIL {rel}: expected {expected}, got {verdicts}")
            return 1
    print(f"SELFTEST PASS cases={len(cases)}")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return selftest()
    result = audit(ROOT)
    if "--json" in argv:
        print(json.dumps(result, indent=2, ensure_ascii=False))
    else:
        for finding in result["findings"]:
            print("R7 BOUNDARY FAIL {kind} {path}:{line} {value}".format(**finding))
        kinds = {}
        for entry in result["classified"]:
            kinds[entry["kind"]] = kinds.get(entry["kind"], 0) + 1
        print(
            "R7 BOUNDARY files={} findings={} classified={}".format(
                result["files"], len(result["findings"]), kinds
            )
        )
    return 1 if result["findings"] else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
