#!/usr/bin/env python3
"""Collect the five S7/G6 1/2/4 vCPU benchmark baselines reproducibly.

Runs the existing acceptance commands sequentially, in the frozen order
N1, I1, G5, C1, L1, and for every invocation captures the raw serial archives
that xtask already validated. Each round keeps its raw cycles and its own
calibrated Hz; cross-round ns aggregates are derived per round and never merge
different calibration rates into one distribution.

The wrapper records a manifest binding the commit, commands, input hashes and
archived artifact hashes. It does not decide that a run is a clean-runner
baseline: a clean checkout is necessary but not sufficient, and this tool only
records what it observed.

Artifact-lock policy: only one xtask image owner may run at a time through
`target/prima-os-artifacts.lock`. A busy lock is recorded explicitly and stops
the sequence. The lock file is never deleted, truncated or preempted, and the
command is never retried behind another owner's back.

Usage:
    python3 scripts/bench_baseline.py [--runs 5] [--out DIR] [--cases N1,I1,G5,C1,L1]
                                      [--linux-elf PATH] [--require-clean] [--plan]
    python3 scripts/bench_baseline.py --class N1 --runs 5 --label LABEL [--wait-lock 60]
    python3 scripts/bench_baseline.py --class N1 --label LABEL --resume
    taskset -c 0,2,4,6 python3 scripts/bench_baseline.py --require-clean --local-acceptance --cpus 2

`--class` writes one manifest per class under `target/g6-baseline/<label>/<class>/`.
`--resume` reloads that manifest, refuses a changed source, keeps failed attempts,
and continues from the next unpassed (run, class) pair in a fresh attempt directory.
`--wait-lock` polls the shared artifact lock for the given budget before each
command; the wrapper still never takes, deletes or preempts the lock itself.
`--allow-source-change` keeps smoke results while recording the source drift and
marking the manifest non-baseline; it never relaxes the default fail-closed rule.

Exit 0: every requested run passed; 1: a command/lock/source failure; 2: invalid
invocation or input; 130: interrupted (manifest is finalized and resumable).
"""

from __future__ import annotations

import argparse
import datetime
import fcntl
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
import tempfile
import tomllib
from pathlib import Path

sys.dont_write_bytecode = True
import bench_stats
import g6_placement
import package_evidence
import ci

ROOT = Path(__file__).resolve().parent.parent
CASES = ("N1", "I1", "G5", "C1", "L1")
GATE_CASES = frozenset(("N1", "I1", "G5", "C1"))
KIND_BY_CASE = {"N1": "native", "I1": "ipc", "G5": "gate", "C1": "cow", "L1": "libos"}
DEFAULT_TIMEOUT = 1800
DEFAULT_LINUX_ELF = "target/ci-inputs/busybox/usr/bin/busybox"
LOCK_PATH = ci.ARTIFACT_LOCK


class InputError(ValueError):
    pass


class StepFailure(RuntimeError):
    def __init__(self, record: dict):
        super().__init__(record.get("error", record.get("status", "failed")))
        self.record = record


def utc_now() -> str:
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def toolchain(root: Path) -> str:
    return tomllib.loads((root / "rust-toolchain.toml").read_text())["toolchain"]["channel"]


def planned_commands(root: Path, cases: list[str], linux_elf: Path, cpus=1, local=False, placed=False) -> list[dict]:
    """Build the frozen sequential command plan without running anything."""
    cargo = ["rustup", "run", toolchain(root), "cargo"]
    plan = []
    for case in cases:
        if case in GATE_CASES:
            argv = cargo + ["run", "--locked", "-p", "xtask", "--features", "gate-probe",
                            "--", "test-gate"]
            env = {"PRIMA_GATE_CASE": case}
        elif case == "L1":
            argv = cargo + ["run", "--locked", "-p", "xtask", "--features", "libos-bench",
                            "--", "test-libos-bench"]
            env = {"PRIMA_LINUX_ELF": str(linux_elf)}
        else:
            raise InputError(f"unknown benchmark case: {case}")
        if cpus != 1:
            argv[argv.index("--features") + 1] += ",smp-runtime"
            env["PRIMA_G6_CPUS"] = str(cpus)
        if local:
            env["PRIMA_CI_BOOT_RECEIPT"] = "1"
        if placed:
            env["PRIMA_G6_PLACED"] = "1"
        plan.append({"case": case, "argv": argv, "env": env,
                     "expected_logs": expected_logs(case)})
    return plan


def expected_logs(case: str) -> list[str]:
    if case in GATE_CASES:
        return [f"target/prima-os/S6GATE-{round_number}.log" for round_number in (1, 2)]
    return ["target/prima-os/S7LIBOS-1.log", "target/prima-os/S7LIBOS-2.log",
            "target/prima-os/S7LIBOS-reference.log"]


def log_state(root: Path, relative: str) -> list[int] | None:
    path = root / relative
    if not path.is_file():
        return None
    stat = path.stat()
    return [stat.st_size, stat.st_mtime_ns]


def lock_state(root: Path) -> str:
    """Probe the shared artifact lock without creating, deleting or holding it."""
    path = root / LOCK_PATH
    if not path.exists():
        return "absent"
    try:
        handle = path.open("rb")
    except OSError as error:
        return f"unreadable: {error}"
    try:
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return "busy"
        fcntl.flock(handle, fcntl.LOCK_UN)
        return "free"
    finally:
        handle.close()


def wait_for_lock(root: Path, seconds: float, interval: float = 0.5) -> tuple[str, float]:
    """Poll the shared lock until free or the explicit wait budget expires.

    The wrapper never takes, deletes or releases the lock itself; xtask owns it
    only for the duration of each image command.
    """
    started = time.monotonic()
    state = lock_state(root)
    while state == "busy" and seconds > 0:
        remaining = seconds - (time.monotonic() - started)
        if remaining <= 0:
            break
        time.sleep(min(interval, remaining))
        state = lock_state(root)
    return state, round(time.monotonic() - started, 3)


def run_command(argv: list[str], env: dict, cwd: Path, log_path: Path, timeout: float) -> int:
    log_path.parent.mkdir(parents=True, exist_ok=True)
    with log_path.open("wb") as output:
        child = subprocess.Popen(argv, cwd=cwd, env=env, stdout=output,
                                 stderr=subprocess.STDOUT, start_new_session=True)
        try:
            return child.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
            return 124
        except KeyboardInterrupt:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
            raise


def digest(path: Path) -> str:
    return ci.digest(path)


def relative(path: Path, base: Path) -> str:
    return str(path.relative_to(base))


def copy_archive(source: Path, destination: Path, base: Path) -> dict:
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    return {"path": relative(destination, base), "size": destination.stat().st_size,
            "sha256": digest(destination)}


def tail(text: str, limit: int = 4000) -> str:
    return text[-limit:]


def command_log_record(path: Path, base: Path) -> dict:
    text = path.read_text(encoding="utf-8", errors="replace") if path.is_file() else ""
    return {"path": relative(path, base), "size": path.stat().st_size if path.is_file() else 0,
            "sha256": digest(path) if path.is_file() else None, "text_tail": tail(text)}


def round_number(path: str) -> int:
    match = re.search(r"-(\d+)\.log$", path)
    if not match:
        raise InputError(f"cannot derive round number from {path}")
    return int(match.group(1))


def input_identity(root: Path, linux_elf: Path | None) -> dict:
    result = {}
    lock = root / "scripts/ci-inputs.lock.json"
    if lock.is_file():
        try:
            data = json.loads(lock.read_text(encoding="utf-8"))
        except (OSError, UnicodeError, json.JSONDecodeError) as error:
            raise InputError(f"{lock}: cannot read pinned inputs: {error}") from error
        result["ci_lock_sha256"] = digest(lock)
    else:
        data = {}
    if linux_elf is not None:
        path = Path(linux_elf)
        observed = digest(path) if path.is_file() else None
        expected = data.get("busybox", {}).get("elf_sha256")
        result["linux_elf"] = {"path": str(path), "sha256": observed,
                               "expected_sha256": expected,
                               "matches": observed is not None and observed == expected}
        if observed is None:
            raise InputError(f"{path}: pinned Linux ELF is missing (prepare CI inputs first)")
        if expected is None or observed != expected:
            raise InputError(f"{path}: Linux ELF does not match scripts/ci-inputs.lock.json")
    return result


def write_json(path: Path, data: dict) -> None:
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n")
    temporary.replace(path)


def step_dir(outdir: Path, run_index: int, case: str, attempt: int) -> Path:
    base = outdir / f"run-{run_index:02d}"
    return base / case if attempt == 1 else base / f"{case}-retry{attempt - 1}"


def next_attempt(outdir: Path, runs: list[dict], run_index: int, case: str) -> int:
    """Pick a fresh attempt directory; never overwrite archived attempts."""
    attempt = max([record.get("attempt", 1) for record in runs
                   if record["run"] == run_index and record["case"] == case] + [0]) + 1
    while step_dir(outdir, run_index, case, attempt).exists():
        attempt += 1
    return attempt


def run_case(root: Path, outdir: Path, run_index: int, item: dict,
             base_env: dict, timeout: float, runner, attempt: int = 1) -> dict:
    case = item["case"]
    step = step_dir(outdir, run_index, case, attempt)
    step.mkdir(parents=True, exist_ok=True)
    command_log = step / "command.log"
    before = {path: log_state(root, path) for path in item["expected_logs"]}
    env = dict(base_env, **item["env"])
    started = time.monotonic()
    try:
        if env.get("PRIMA_G6_PLACED"):
            with tempfile.TemporaryDirectory(prefix="prima-g6-", dir="/tmp") as tmp:
                env["PRIMA_G6_QMP"] = str(Path(tmp) / "qmp")
                code = runner(item["argv"], env, root, command_log, timeout)
        else:
            code = runner(item["argv"], env, root, command_log, timeout)
        error = None
    except OSError as failure:
        code = 127
        error = f"{case}: command could not start: {failure}"
    seconds = round(time.monotonic() - started, 3)
    record = {"run": run_index, "case": case, "attempt": attempt,
              "status": "running", "exit_code": code,
              "seconds": seconds, "env": item["env"],
              "command_log": command_log_record(command_log, outdir), "rounds": [],
              "diagnostic_logs": [], "error": error}
    text = record["command_log"]["text_tail"]

    def collect_diagnostics() -> None:
        for source in item["expected_logs"]:
            state = log_state(root, source)
            if state is None or state == before[source]:
                continue
            archived = copy_archive(root / source, step / "diagnostic" / Path(source).name, outdir)
            record["diagnostic_logs"].append(dict(archived, source=source))

    if ci.artifacts_busy(text) or "cannot acquire" in text:
        record.update(status="blocked", error=(
            "artifact lock busy: another xtask image owner is running; not retrying, "
            "not deleting the lock, and not preempting it"))
    elif code == 124:
        record.update(status="timed_out", error=f"{case}: command exceeded {timeout}s")
        collect_diagnostics()
    elif code != 0:
        record.update(status="failed",
                      error=error or f"{case}: command exited {code}")
        collect_diagnostics()
    else:
        failure = None
        if "PRIMA_CI_BOOT_RECEIPT" in env:
            try:
                verify_boot_inputs(command_log.read_text(), case, root / "target/ci-artifacts")
                if env.get("PRIMA_G6_PLACED"):
                    verify_placement(command_log.read_text(), case, int(env.get("PRIMA_G6_CPUS", 1)))
            except (OSError, ValueError, KeyError, TypeError) as error:
                failure = f"{case}: invalid boot evidence: {error}"
        for source in item["expected_logs"]:
            state = log_state(root, source)
            if state is None:
                failure = f"{case}: expected log {source} did not produce a file"
                break
            if state == before[source]:
                failure = (f"{case}: expected log {source} did not produce a fresh file "
                           "(stale evidence refused)")
                break
            if case == "L1" and source.endswith("reference.log"):
                archived = copy_archive(root / source, step / Path(source).name, outdir)
                record["reference"] = dict(archived, source=source)
                continue
            number = round_number(source)
            archived = copy_archive(root / source, step / f"round-{number}.log", outdir)
            try:
                stats = bench_stats.parse_log(
                    (outdir / archived["path"]).read_text(encoding="utf-8", errors="strict"), str(root / source))
                if stats.kind != KIND_BY_CASE[case]:
                    raise bench_stats.FormatError(
                        f"{source}: kind {stats.kind} does not match case {case}")
                ns = bench_stats.ns_metrics(stats)
            except (OSError, UnicodeError, bench_stats.FormatError) as failure_text:
                failure = f"{case}: cannot use archived {source}: {failure_text}"
                break
            record["rounds"].append(dict(
                archived, source=source, round=number, kind=stats.kind,
                samples=stats.samples, hz=stats.hz,
                cycles=stats.metrics, ns=ns))
        if failure is None and len(record["rounds"]) != 2:
            failure = f"{case}: expected 2 rounds, archived {len(record['rounds'])}"
        if failure is not None:
            record.update(status="failed", error=failure)
            collect_diagnostics()
    if record["status"] == "running":
        record["status"] = "passed"
    if record["status"] != "passed":
        raise StepFailure(record)
    return record


def passed_records(runs: list[dict], run_count: int) -> dict[tuple[int, str], dict]:
    """Latest passed record for every (run, case) pair, keyed for resume/summary."""
    latest = {}
    for record in runs:
        if record["status"] != "passed" or not 1 <= record["run"] <= run_count:
            continue
        rounds = record.get("rounds", [])
        if len(rounds) != 2 or sorted(entry.get("round") for entry in rounds) != [1, 2]:
            raise InputError(
                f"{record['case']}: passed record must archive rounds 1 and 2, "
                f"got {[entry.get('round') for entry in rounds]}")
        latest[(record["run"], record["case"])] = record
    return latest


def verify_placement(log, case, cpus):
    expected = ([1] if case == "L1" else []) + [cpus, cpus]
    actual = []
    for line in log.splitlines():
        if line.startswith(("PRIMA_BOOT_INPUTS ", "PRIMA_G6_PLACEMENT ")):
            tag, pid, raw = line.split(" ", 2)
            actual.append((tag, pid, raw))
    if len(actual) != 2 * len(expected):
        raise ValueError("missing G6 placement receipts")
    for i, count in enumerate(expected):
        boot, pid, _ = actual[2*i]
        tag, owner, mask = actual[2*i+1]
        if (boot != "PRIMA_BOOT_INPUTS" or tag != "PRIMA_G6_PLACEMENT"
                or pid != owner or json.loads(mask) != g6_placement.CORES[:count]):
            raise ValueError("G6 placement does not match boot")


def verify_boot_inputs(log, case, cache):
    launches = []
    for line in log.splitlines():
        if not line.startswith("PRIMA_BOOT_INPUTS "):
            continue
        _, pid, raw = line.split(" ", 2)
        items = json.loads(raw)
        if not pid.isdigit() or int(pid) <= 0 or not isinstance(items, list):
            raise ValueError("invalid G6 boot receipt")
        for item in items:
            package_evidence.check_record(item)
            if (not package_evidence.relative(item["path"]).as_posix().startswith("target/")
                    or cache.is_symlink() or not package_evidence.matches_cache(cache, item)):
                raise ValueError("G6 boot cache mismatch")
        launches.append(items)
    expected = [["-drive"], ["-drive"]]
    if case == "L1":
        expected.insert(0, ["-kernel", "-initrd"])
    if [[item["option"] for item in inputs] for inputs in launches] != expected or launches[-1] != launches[-2]:
        raise ValueError("expected identical Prima inputs in two boots and separate L1 reference")


def check_topology(text, cpus):
    aps = [line.strip() for line in text.splitlines() if line.strip().startswith("SMP|aps=")]
    expected = [] if cpus == 1 else [f"SMP|aps={cpus-1};online={cpus};percpu={cpus-1};tss=distinct"]
    if cpus not in (1, 2, 4) or aps != expected:
        raise bench_stats.FormatError("archived vCPU witness mismatch")


def summarize(outdir: Path, case: str, records: list[dict], *, verify_metrics=False, cpus=1) -> dict:
    runs = []
    for record in records:
        if len(record["rounds"]) != 2:
            raise bench_stats.FormatError("expected two archived rounds")
        for entry in record["rounds"]:
            path = outdir / entry["path"]
            if not path.resolve().is_relative_to(outdir.resolve()) or digest(path) != entry["sha256"]:
                raise bench_stats.FormatError("archived round identity mismatch")
            text = path.read_text(encoding="utf-8")
            check_topology(text, cpus)
            run = bench_stats.parse_log(text, str(path))
            if run.kind != KIND_BY_CASE[case]:
                raise bench_stats.FormatError(
                    f"{case}: archived round is {run.kind}, not {KIND_BY_CASE[case]}")
            if verify_metrics:
                metrics = dict(kind=run.kind, samples=run.samples, hz=run.hz,
                               cycles=run.metrics, ns=bench_stats.ns_metrics(run))
                for key, value in metrics.items():
                    if entry[key] != value:
                        raise bench_stats.FormatError(f"{entry['path']}: {key} mismatch")
            runs.append(run)
    return {"rounds": len(runs), "aggregate": bench_stats.aggregate(runs),
            "aggregate_ns": bench_stats.aggregate_ns(runs)}


def artifacts(outdir: Path) -> list[dict]:
    result = []
    for path in sorted(outdir.rglob("*")):
        if not path.is_file() or path.name in ("manifest.json", "summary.json", "manifest.tmp"):
            continue
        result.append({"path": relative(path, outdir), "size": path.stat().st_size,
                       "sha256": digest(path)})
    return result


def verify_archive(outdir: Path, manifest: dict) -> int:
    """Replay a completed collection using only its local archive."""
    if any(path.is_symlink() for path in outdir.rglob("*")):
        raise ValueError("symlink in G6 archive")
    files = artifacts(outdir)
    if files != manifest["artifacts"]:
        raise ValueError("G6 archive inventory or digest mismatch")
    identities = {item["path"]: item for item in files}
    count = manifest["config"]["runs"]
    cases = manifest["config"]["cases"]
    records = [record for record in manifest["runs"] if record["status"] == "passed"]
    if len(records) != count * len(cases):
        raise ValueError("incomplete G6 run matrix")
    completed = passed_records(records, count)
    if len(completed) != len(records):
        raise ValueError("duplicate or out-of-range G6 run")
    summaries = {}
    for case in cases:
        ordered = []
        for index in range(1, count + 1):
            record = completed[index, case]
            attempt = record["attempt"]
            if type(attempt) is not int or attempt < 1:
                raise ValueError("invalid G6 attempt")
            step = step_dir(outdir, index, case, attempt)
            logs = [(record["command_log"], "command.log")]
            if case == "L1":
                logs.append((record["reference"], Path(expected_logs(case)[-1]).name))
            for entry in record["rounds"]:
                logs.append((entry, f"round-{entry['round']}.log"))
            for entry, name in logs:
                path = relative(step / name, outdir)
                if path not in identities or any(entry[k] != v for k, v in identities[path].items()):
                    raise ValueError(f"G6 archive identity mismatch: {path}")
            if "affinity" in manifest.get("environment", {}):
                text = (step / "command.log").read_text()
                verify_boot_inputs(text, case, ROOT / "target/ci-artifacts")
                if "placement" in manifest["environment"]:
                    verify_placement(text, case, manifest["config"]["vcp_us"])
            ordered.append(record)
        summaries[case] = summarize(outdir, case, ordered, verify_metrics=True, cpus=manifest["config"]["vcp_us"])
    if summaries != manifest["summary"]:
        raise ValueError("G6 recomputed summary mismatch")
    return len(files)


def load_manifest(outdir: Path) -> dict:
    path = outdir / "manifest.json"
    if not path.is_file():
        raise InputError(f"{outdir}: --resume requires an existing manifest.json")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise InputError(f"{path}: cannot read previous manifest: {error}") from error
    if data.get("schema") != 1 or data.get("kind") != "g6-baseline":
        raise InputError(f"{path}: not a g6-baseline schema-1 manifest")
    return data


def check_resume(previous: dict, source: dict, cases: list[str], runs: int,
                 label: str | None = None, cpus=1) -> None:
    if label is not None and previous.get("label") != label:
        raise InputError(
            "--resume: label differs from the existing manifest; refusing to relabel evidence")
    config = previous.get("config", {})
    if list(config.get("cases", [])) != cases:
        raise InputError("--resume: case selection differs from the existing manifest")
    if config.get("runs") != runs:
        raise InputError("--resume: --runs differs from the existing manifest")
    if config.get("vcp_us") != cpus:
        raise InputError("--resume: vCPU count differs from existing manifest")
    prior = previous.get("source", {})
    if (prior.get("revision") != source["revision"]
            or prior.get("files_sha256") != source["files_sha256"]):
        raise InputError("--resume: source changed since the manifest; choose a new --out")


LOCAL_PROFILE = {
    "id": "prima-local-zorin18-v1",
    "os_release": "2607bfb1a0537d257c0eb5a20ac2ee16fb69886c8e3ed7d1aff2d42c12f431ca",
    "launcher": "57ecc59345c309fc22e6b9f8cc3c6762203aa54bf79ac2b4309a37b53abaa56a",
    "emulator": "8a35ccba41582fc6c38b9df85fc9e35fa1d42f414d2d7d8090ee9b2f5e7c0854",
    "platform": "Linux-7.0.0-56-generic-x86_64-with-glibc2.39",
    "cpu_model": "AMD Ryzen 5 3500U with Radeon Vega Mobile Gfx",
    "cpu_count": 8,
}


def local_matches(env):
    return (env.get("local_profile") == LOCAL_PROFILE and not env.get("runner_image")
            and all(env.get(k) == LOCAL_PROFILE[k] for k in ("platform", "cpu_model", "cpu_count"))
            and all(env.get("tools", {}).get(k, {}).get("exit_code") == 0
                    for k in ("rustc", "cargo", "qemu-system-x86_64")))


def record_local(env):
    launcher = shutil.which("qemu-system-x86_64")
    if not launcher:
        raise InputError("missing local QEMU launcher")
    # The pinned launcher execs this binary relative to HOME.
    env["local_profile"] = dict(id=LOCAL_PROFILE["id"], os_release=digest(Path("/etc/os-release")),
                                launcher=digest(Path(launcher)),
                                emulator=digest(Path.home() / ".local/qemu/qemu-system-x86_64"),
                                **{k: env.get(k) for k in ("platform", "cpu_model", "cpu_count")})
    if not local_matches(env):
        raise InputError("local acceptance profile mismatch; review runner before sampling")


def affinity_profile():
    cpus = sorted(os.sched_getaffinity(0))
    syscpu = Path("/sys/devices/system/cpu")
    siblings = [(syscpu / f"cpu{cpu}/topology/thread_siblings_list").read_text().strip() for cpu in cpus]
    if cpus != [0, 2, 4, 6] or siblings != ["0-1", "2-3", "4-5", "6-7"]:
        raise InputError("expected taskset -c 0,2,4,6 on four distinct local cores")
    group = Path("/proc/self/cgroup").read_text().strip().removeprefix("0::/")
    quota = Path("/sys/fs/cgroup") / group / "cpu.max"
    return dict(cpus=cpus, siblings=siblings, isolated=(syscpu / "isolated").read_text().strip(),
                cpu_max=quota.read_text().strip() if quota.is_file() else None)


def placement_profile():
    group = Path("/sys/fs/cgroup") / Path("/proc/self/cgroup").read_text().strip().removeprefix("0::/")
    status = dict(line.split(":", 1) for line in Path("/proc/self/status").read_text().splitlines() if ":" in line)
    policies = []
    for cpu in g6_placement.CORES:
        base = Path(f"/sys/devices/system/cpu/cpu{cpu}/cpufreq")
        policies.append({key: (base / key).read_text().strip() for key in
                         ("scaling_driver", "scaling_governor", "scaling_min_freq", "scaling_max_freq")})
    if group.name != "prima-g6.scope" or status["Seccomp"].strip() != "0":
        raise InputError("expected native prima-g6.scope without sandbox filtering")
    return dict(scope=group.name, seccomp=0, policies=policies, cores=g6_placement.CORES,
                weight=(group / "cpu.weight").read_text().strip())


def scope_counters():
    group = Path("/sys/fs/cgroup") / Path("/proc/self/cgroup").read_text().strip().removeprefix("0::/")
    return {k: int(v) for k, v in (line.split() for line in (group / "cpu.stat").read_text().splitlines())
            if k in ("usage_usec", "nr_throttled", "throttled_usec")}


def collect(root: Path, *, cases: list[str], runs: int, outdir: Path,
            linux_elf: Path | None, versions: bool = True, require_clean: bool = False,
            label: str | None = None, timeout: float = DEFAULT_TIMEOUT,
            resume: bool = False, wait_lock: float = 0.0,
            selection: str = "cases", allow_source_change: bool = False,
            runner=run_command, local_acceptance=False, cpus=1, placed=False) -> dict:
    if placed and (not local_acceptance or resume):
        raise InputError("placed runs require fresh local acceptance")
    if cpus not in (1, 2, 4) or (cpus != 1 and not local_acceptance):
        raise InputError("2/4 vCPU requires --local-acceptance")
    if not cases:
        raise InputError("at least one benchmark case is required")
    if runs < 1:
        raise InputError("--runs must be at least 1")
    if wait_lock < 0:
        raise InputError("--wait-lock must not be negative")
    if "L1" in cases and linux_elf is None:
        raise InputError("L1 requires a pinned --linux-elf")
    previous = None
    if resume:
        previous = load_manifest(outdir)
    elif (outdir / "manifest.json").exists():
        raise InputError(f"{outdir}: already contains a baseline manifest; use --resume")
    elif outdir.exists() and any(outdir.iterdir()):
        raise InputError(f"{outdir}: output directory is not empty; choose a fresh --out")
    outdir.mkdir(parents=True, exist_ok=True)
    plans = planned_commands(root, cases, linux_elf or Path(DEFAULT_LINUX_ELF), cpus, local_acceptance, placed)
    inputs = input_identity(root, linux_elf)
    source = ci.source_identity(root)
    started_wall = utc_now()
    started = time.monotonic()
    environment = ci.tool_identity(ci.environment(root)) if versions else {}
    if local_acceptance:
        if not versions or allow_source_change or not require_clean:
            raise InputError("local acceptance requires --require-clean, version probes and stable sources")
        record_local(environment)
        environment["affinity"] = affinity_profile()
        if placed:
            if environment["tools"]["rustup"].get("exit_code") != 0:
                raise InputError("rustup version probe failed")
            environment["placement"] = placement_profile()
            counters = scope_counters()
    if previous is not None:
        check_resume(previous, source, cases, runs, label, cpus)
        if (previous.get("inputs") != inputs or previous.get("commands") != plans
                or previous.get("environment", {}) != environment):
            raise InputError("--resume: inputs, commands or environment changed")
        if previous.get("qualification", {}).get("source_stable") is False:
            raise InputError("--resume: source changed during prior collection")
        manifest = previous
        manifest["source"] = source
        manifest["inputs"] = inputs
        manifest["commands"] = plans
        manifest["config"] = dict(manifest["config"], cases=cases, runs=runs)
        manifest["status"] = "running"
        manifest.pop("error", None)
        manifest["summary"] = {}
        manifest["resumed"] = int(manifest.get("resumed", 0)) + 1
        manifest["resumed_at"] = started_wall
    else:
        manifest = {
            "schema": 1,
            "kind": "g6-baseline",
            "label": label or outdir.name,
            "status": "running",
            "started": started_wall,
            "config": {
                "cases": cases,
                "runs": runs,
                "rounds_per_command": 2,
                "vcp_us": cpus,
                "selection": selection,
                "qemu": ("xtask default: pc-i440fx-8.2, tcg,thread=single, qemu64, -smp 1"
                         if cpus == 1 else f"Prima MTTCG -smp {cpus}; Linux reference single"),
                "order": "sequential frozen order N1, I1, G5, C1, L1",
            },
            "source": source,
            "inputs": inputs,
            "lock": {"path": LOCK_PATH,
                     "policy": "wait explicitly; never delete, truncate or preempt"},
            "qualification": {
                "checkout_clean": not source["dirty"],
                "runner_clean_claimed": False,
                "note": ("A clean checkout is necessary, not sufficient. Runner isolation, "
                         "at least five independent runs per benchmark and separate 2/4 vCPU "
                         "methods still need review before any baseline or threshold claim."),
            },
            "commands": plans,
            "runs": [],
            "summary": {},
            "artifacts": [],
        }
    manifest["qualification"] = dict(manifest.get("qualification", {}),
                                     checkout_clean=not source["dirty"],
                                     source_stable=True,
                                     baseline_eligible=False)
    manifest["qualification"]["runner_clean_claimed"] = False
    if versions:
        manifest["environment"] = environment
    manifest_path = outdir / "manifest.json"
    write_json(manifest_path, manifest)

    preflight, preflight_wait = wait_for_lock(root, wait_lock)
    manifest["lock"] = {
        "path": LOCK_PATH,
        "policy": ("poll until free (explicit budget), then let xtask acquire/release per "
                   "command; never delete, truncate or preempt"),
        "preflight": preflight,
        "waited_seconds": preflight_wait,
        "wait_budget_seconds": wait_lock,
    }
    failure = None
    interrupted = False
    if require_clean and source["dirty"]:
        failure = "require-clean: checkout is dirty; refusing to collect baseline evidence"
    elif preflight.startswith("unreadable"):
        failure = f"artifact lock unreadable: {preflight}; failing closed"
    elif preflight == "busy":
        failure = (f"artifact lock busy after waiting {preflight_wait}s; another xtask image "
                   "owner is running. Not deleting the lock or preempting it; rerun with "
                   "--wait-lock or --resume later")
    base_env = ci.environment(root)
    completed = passed_records(manifest["runs"], runs) if resume else {}
    if failure is None:
        last_wait = 0.0
        try:
            for run_index in range(1, runs + 1):
                for item in plans:
                    if (run_index, item["case"]) in completed:
                        continue
                    state, waited = wait_for_lock(root, wait_lock)
                    last_wait = waited
                    attempts = next_attempt(outdir, manifest["runs"], run_index, item["case"])
                    if state not in ("free", "absent"):
                        record = {
                            "run": run_index, "case": item["case"], "attempt": attempts,
                            "status": "blocked", "exit_code": None, "seconds": 0.0,
                            "env": item["env"], "lock_wait_seconds": waited,
                            "command_log": {"path": None, "size": 0, "sha256": None,
                                            "text_tail": ""},
                            "rounds": [], "diagnostic_logs": [],
                            "error": (f"artifact lock {state} after waiting {waited}s; "
                                      "not deleting the lock or preempting it"),
                        }
                        manifest["runs"].append(record)
                        failure = record["error"]
                        break
                    env = dict(base_env, **item["env"])
                    record = run_case(root, outdir, run_index, item, env, timeout,
                                      runner, attempt=attempts)
                    record["lock_wait_seconds"] = waited
                    record["lock_after"] = lock_state(root)
                    manifest["runs"].append(record)
                    write_json(manifest_path, manifest)
                if failure is not None:
                    break
        except StepFailure as stopped:
            record = stopped.record
            record["lock_wait_seconds"] = last_wait
            record["lock_after"] = lock_state(root)
            manifest["runs"].append(record)
            failure = record["error"]
        except KeyboardInterrupt:
            failure = "interrupted"
            interrupted = True
    if failure is None:
        source_after = ci.source_identity(root)
        if source_after != source:
            manifest["source_after"] = source_after
            manifest["qualification"]["source_stable"] = False
            manifest["qualification"]["baseline_eligible"] = False
            if allow_source_change:
                manifest.setdefault("warnings", []).append(
                    "source changed during collection; results are smoke-only and not "
                    "baseline-eligible")
            else:
                failure = "source changed during collection; baseline evidence is not eligible"
        if failure is None:
            completed = passed_records(manifest["runs"], runs)
            for case in cases:
                records = []
                for run_index in range(1, runs + 1):
                    record = completed.get((run_index, case))
                    if record is None:
                        failure = f"{case}: missing passed run {run_index} of {runs}"
                        break
                    records.append(record)
                if failure is not None:
                    break
                try:
                    manifest["summary"][case] = summarize(outdir, case, records, cpus=cpus)
                except (OSError, UnicodeError, bench_stats.FormatError) as error:
                    failure = f"{case}: cannot recompute summary from archived logs: {error}"
                    break
    if local_acceptance and not failure and affinity_profile() != environment["affinity"]:
        failure = "host affinity or quota changed during sampling"
    if placed:
        end = scope_counters()
        manifest["scope_delta"] = {k: end[k] - v for k, v in counters.items()}
        if not failure and (placement_profile() != environment["placement"]
                            or manifest["scope_delta"]["nr_throttled"] != 0):
            failure = "placement profile changed or CPU throttled"
    if interrupted:
        manifest["status"] = "interrupted"
    elif failure:
        manifest["status"] = "blocked" if "artifact lock" in failure else "failed"
    else:
        manifest["status"] = "passed"
    if failure:
        manifest["error"] = failure
        manifest["summary"] = {}
    tools = environment.get("tools", {})
    manifest["qualification"]["baseline_eligible"] = (
        manifest["status"] == "passed" and runs >= 5 and not source["dirty"]
        and manifest["qualification"]["source_stable"] and not allow_source_change
        and (bool(environment.get("runner_image")) or local_matches(environment)) and bool(environment.get("cpu_model"))
        and all(tools.get(name, {}).get("exit_code") == 0
                for name in ("rustc", "cargo", "qemu-system-x86_64")))
    manifest["finished"] = utc_now()
    manifest["seconds"] = round(time.monotonic() - started, 3)
    manifest["artifacts"] = artifacts(outdir)
    write_json(manifest_path, manifest)
    summary_payload = {
        "schema": 1, "kind": "g6-baseline", "label": manifest["label"],
        "status": manifest["status"], "source": source, "config": manifest["config"],
        "summary": manifest["summary"], "qualification": manifest["qualification"],
    }
    if failure:
        summary_payload["error"] = failure
    write_json(outdir / "summary.json", summary_payload)
    if interrupted:
        raise KeyboardInterrupt
    return manifest


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5,
                        help="independent runs per benchmark (default 5)")
    parser.add_argument("--out", type=Path,
                        help="output directory (default target/g6-baseline/<label>[/<class>])")
    parser.add_argument("--label", help="manifest label (default: timestamp)")
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--cases", default=",".join(CASES),
                           help="comma-separated subset, canonical order is preserved")
    selection.add_argument("--class", dest="one_class", choices=CASES,
                           help="collect one benchmark class with its own manifest")
    parser.add_argument("--linux-elf", type=Path,
                        help=f"pinned busybox ELF for L1 (default: {DEFAULT_LINUX_ELF})")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT,
                        help=f"per-command timeout in seconds (default {DEFAULT_TIMEOUT})")
    parser.add_argument("--wait-lock", type=float, default=0.0,
                        help="seconds to wait for a busy artifact lock before failing (default 0)")
    parser.add_argument("--resume", action="store_true",
                        help="resume an existing per-class manifest, skipping passed runs")
    parser.add_argument("--allow-source-change", action="store_true",
                        help="record source drift but keep smoke results (never baseline-eligible)")
    parser.add_argument("--require-clean", action="store_true",
                        help="refuse to collect when the checkout is dirty")
    parser.add_argument("--placed", action="store_true",
                        help="pin TCG threads in a dedicated native prima-g6.scope")
    parser.add_argument("--cpus", type=int, choices=(1, 2, 4), default=1)
    parser.add_argument("--local-acceptance", action="store_true",
                        help="check local G6 profile (taskset -c 0,2,4,6 and --require-clean)")
    parser.add_argument("--no-versions", action="store_true",
                        help="skip the slow host tool version probe")
    parser.add_argument("--plan", action="store_true",
                        help="print the command plan as JSON without running anything")
    args = parser.parse_args(argv)
    if args.cpus != 1 and not args.local_acceptance:
        parser.error("--cpus 2/4 requires --local-acceptance")
    if args.one_class:
        cases = [args.one_class]
        selection_kind = "class"
    else:
        requested = {item.strip() for item in args.cases.split(",") if item.strip()}
        unknown = requested - set(CASES)
        if unknown:
            parser.error(f"unknown cases: {sorted(unknown)}")
        cases = [case for case in CASES if case in requested]
        if not cases:
            parser.error("--cases selects no benchmark")
        selection_kind = "cases"
    if args.runs < 1 or args.runs > 100:
        parser.error("--runs must be between 1 and 100")
    if args.wait_lock < 0:
        parser.error("--wait-lock must not be negative")
    if args.resume and not (args.label or args.out):
        parser.error("--resume requires --label or --out matching the prior run")
    linux_elf = args.linux_elf or (ROOT / DEFAULT_LINUX_ELF)
    if args.resume:
        label = args.label
    else:
        label = args.label or datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    base = args.out or (ROOT / "target/g6-baseline" / (label or "resume"))
    outdir = base / args.one_class if args.one_class else base
    if args.plan:
        print(json.dumps({"root": str(ROOT), "cases": cases, "outdir": str(outdir),
                          "runs": args.runs, "selection": selection_kind,
                          "resume": args.resume, "wait_lock": args.wait_lock,
                          "commands": planned_commands(ROOT, cases, linux_elf, args.cpus, args.local_acceptance, args.placed)},
                         indent=2, sort_keys=True))
        return 0
    try:
        manifest = collect(
            ROOT, cases=cases, runs=args.runs, outdir=outdir,
            linux_elf=linux_elf if "L1" in cases else None,
            versions=not args.no_versions, require_clean=args.require_clean,
            label=label, timeout=args.timeout, resume=args.resume,
            wait_lock=args.wait_lock, selection=selection_kind,
            allow_source_change=args.allow_source_change, local_acceptance=args.local_acceptance, cpus=args.cpus, placed=args.placed)
    except KeyboardInterrupt:
        print(f"bench_baseline: interrupted; resume with --resume --label {label}",
              file=sys.stderr)
        return 130
    except (InputError, OSError, subprocess.SubprocessError) as error:
        print(f"bench_baseline: {error}", file=sys.stderr)
        return 2
    print(f"{manifest['status'].upper()} {outdir / 'manifest.json'}", flush=True)
    if manifest.get("error"):
        print(f"bench_baseline: {manifest['error']}", file=sys.stderr)
    return 0 if manifest["status"] == "passed" else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
