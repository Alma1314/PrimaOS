#!/usr/bin/env python3
"""Run and archive one R7 SMP curve variant (A/B/C/D) with strict separation.

Each invocation changes exactly one factor relative to A and archives its logs,
manifest and summary in its own directory:

    A  clean smp-stress baseline (no affinity, no external load)       feature smp-stress
    B  A + QEMU confined by taskset to one logical CPU per core        feature smp-stress
    C  B affinity + fixed busy loops on the remaining logical CPUs     feature smp-stress
    D  A + smp-curve-diag instrumentation                              feature smp-curve-diag

The wrapper never mixes variants, never overwrites a previous archive and never
retries silently: a failed or timed-out invocation keeps its status, error and
any fresh logs in a new or fresh directory; rerun into a different label.
Archives bind commit, variant, affinity/load, QEMU arguments, image/input
hashes, rounds and raw samples. Summaries re-read the archived logs, verify
their hashes and reject clean/diagnostic mixing or missing/duplicate rounds.

Usage:
    python3 scripts/smp_curve_variants.py --variant B --label LABEL [--plan]
    python3 scripts/smp_curve_variants.py --summarize DIR [--variant B]

Exit 0: passed; 1: command/evidence failure; 2: invalid invocation or archive;
130: interrupted (manifest finalized).
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

sys.dont_write_bytecode = True
import bench_baseline
import bench_stats
import ci

ROOT = Path(__file__).resolve().parent.parent
VARIANTS = ("A", "B", "C", "D")
FEATURES = {"A": "smp-stress", "B": "smp-stress", "C": "smp-stress",
            "D": "smp-curve-diag"}
SINGLE_FACTOR = {
    "A": "clean baseline: smp-stress, no affinity, no external load",
    "B": "A + taskset confines the command tree to one logical CPU per physical core",
    "C": "B affinity + fixed busy loops pinned to the remaining logical CPUs",
    "D": "A + smp-curve-diag instrumentation only",
}
VCONFIGS = (1, 2, 4)
IMAGE_DIR = "target/prima-os"
IMAGES = ("prima-os-bios.img", "prima-os-ramdisk.img", "prima-kernel-boot.elf")
QEMU_ARGS_TEMPLATE = [
    "-machine", "pc-i440fx-8.2", "-accel", "tcg,thread=multi", "-cpu", "qemu64",
    "-smp", "<N>", "-m", "128M", "-display", "none", "-monitor", "none",
    "-serial", "stdio", "-no-reboot", "-nic", "none", "-device",
    "isa-debug-exit,iobase=0xf4,iosize=0x04", "-drive",
    "format=raw,file=target/prima-os/prima-os-bios.img", "-boot",
    "order=c,strict=on",
]
QEMU_TIMEOUT_PER_ROUND = 180
DEFAULT_TIMEOUT = 3600.0
LOAD_PROGRAM = "while True: pass"


class InputError(ValueError):
    pass


def utc_now() -> str:
    return bench_baseline.utc_now()


def read_text(path: str) -> str | None:
    try:
        return Path(path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None


def parse_lscpu(text: str) -> list[dict]:
    cpus = []
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        parts = line.split(",")
        if len(parts) < 4:
            raise InputError(f"bad lscpu line: {line!r}")
        try:
            cpu, core, socket = int(parts[0]), int(parts[1]), int(parts[2])
        except ValueError as error:
            raise InputError(f"bad lscpu line: {line!r}") from error
        cpus.append({"cpu": cpu, "core": core, "socket": socket,
                     "online": parts[3].strip().lower() in ("yes", "y", "1")})
    return cpus


def probe_host() -> dict:
    info = {"loadavg": read_text("/proc/loadavg"),
            "cgroup": read_text("/proc/self/cgroup"),
            "nproc": os.cpu_count(), "python": sys.version}
    try:
        result = subprocess.run(["lscpu", "-p=CPU,CORE,SOCKET,ONLINE"],
                                capture_output=True, text=True, timeout=10)
        info["lscpu_exit"] = result.returncode
        info["logical_cpus"] = parse_lscpu(result.stdout) if result.returncode == 0 else []
    except (OSError, subprocess.SubprocessError, InputError) as error:
        info["lscpu_error"] = str(error)
        info["logical_cpus"] = []
    try:
        result = subprocess.run(["qemu-system-x86_64", "--version"],
                                capture_output=True, text=True, timeout=10)
        info["qemu_version"] = (result.stdout or result.stderr).strip()
    except (OSError, subprocess.SubprocessError) as error:
        info["qemu_version_error"] = str(error)
    return info


def online_cpus(host: dict) -> list[int]:
    return sorted(cpu["cpu"] for cpu in host.get("logical_cpus", []) if cpu["online"])


def parse_cpu_list(text: str) -> list[int]:
    try:
        values = [int(item.strip()) for item in text.split(",") if item.strip() != ""]
    except ValueError as error:
        raise InputError(f"bad CPU list: {text!r}") from error
    if not values or len(set(values)) != len(values) or min(values) < 0:
        raise InputError(f"CPU list must be distinct non-negative integers: {text!r}")
    return sorted(values)


def default_affinity(host: dict) -> list[int]:
    by_core: dict[tuple[int, int], list[int]] = {}
    for cpu in host.get("logical_cpus", []):
        if cpu["online"]:
            by_core.setdefault((cpu["socket"], cpu["core"]), []).append(cpu["cpu"])
    cores = sorted(min(values) for values in by_core.values())
    if len(cores) < max(VCONFIGS):
        raise InputError(
            f"variant needs at least {max(VCONFIGS)} physical cores to place one "
            f"logical CPU per core, found {len(cores)}")
    return cores[:max(VCONFIGS)]


def validate_affinity(cpus: list[int], host: dict) -> None:
    online = set(online_cpus(host))
    if not online:
        raise InputError("host CPU topology unavailable; refusing to guess affinity")
    unknown = sorted(set(cpus) - online)
    if unknown:
        raise InputError(f"affinity CPUs not online: {unknown}")
    if len(cpus) < max(VCONFIGS):
        raise InputError(f"affinity needs at least {max(VCONFIGS)} CPUs, got {len(cpus)}")
    by_cpu = {cpu["cpu"]: cpu for cpu in host["logical_cpus"] if cpu["online"]}
    cores = [(by_cpu[cpu]["socket"], by_cpu[cpu]["core"]) for cpu in cpus]
    if len(set(cores)) != len(cores):
        raise InputError("variant B/C affinity must use one logical CPU per physical core")


def build_plan(root: Path, *, variant: str, runs: int, affinity_arg: str | None,
               load_cpus_arg: str | None, load_procs: int, timeout: float,
               host: dict | None = None) -> dict:
    if variant not in VARIANTS:
        raise InputError(f"unknown variant: {variant}")
    if not 1 <= runs <= 0xffffffff:
        raise InputError("--runs must be at least 1")
    if timeout <= 0:
        raise InputError("--timeout must be positive")
    host = host if host is not None else probe_host()
    if variant in ("B", "C"):
        affinity = (parse_cpu_list(affinity_arg) if affinity_arg
                    else default_affinity(host))
        validate_affinity(affinity, host)
    else:
        if affinity_arg is not None or load_cpus_arg is not None:
            raise InputError(
                f"variant {variant} changes no affinity or load; do not pass --affinity/--load-cpus")
        affinity = None
    load = None
    if variant == "C":
        if load_procs < 1:
            raise InputError("--load-procs must be at least 1")
        if load_cpus_arg:
            load_cpus = parse_cpu_list(load_cpus_arg)
        else:
            load_cpus = sorted(set(online_cpus(host)) - set(affinity))
        if not load_cpus:
            raise InputError("variant C needs at least one remaining logical CPU for load")
        if set(load_cpus) & set(affinity):
            raise InputError("variant C load CPUs must be disjoint from QEMU affinity")
        unknown = sorted(set(load_cpus) - set(online_cpus(host)))
        if unknown:
            raise InputError(f"load CPUs not online: {unknown}")
        load = {"cpus": load_cpus, "processes_per_cpu": load_procs,
                "program": f"{sys.executable} -c {LOAD_PROGRAM!r}"}
    elif load_procs != 1:
        raise InputError(f"variant {variant} takes no external load")
    argv = ["rustup", "run", bench_baseline.toolchain(root), "cargo", "run", "--locked",
            "-q", "-p", "xtask", "--features", FEATURES[variant], "--",
            "bench-smp-runtime", "--runs", str(runs)]
    prefix = ["taskset", "-c", ",".join(str(cpu) for cpu in affinity)] if affinity else []
    if prefix and not shutil.which("taskset"):
        raise InputError("taskset is required for variant B/C")
    return {
        "variant": variant,
        "feature": FEATURES[variant],
        "runs": runs,
        "vcpus": list(VCONFIGS),
        "single_factor": SINGLE_FACTOR[variant],
        "affinity": {
            "cpus": affinity,
            "prefix": prefix,
            "scope": ("applied with taskset to the whole command tree (build + QEMU)"
                      if affinity else None),
        },
        "load": load,
        "argv": prefix + argv,
        "command_argv": argv,
        "cwd": str(root),
        "timeout_seconds": timeout,
        "qemu": {
            "source": "declared from xtask qemu_args_sched (not observed at runtime)",
            "args_template": QEMU_ARGS_TEMPLATE,
            "timeout_per_round_seconds": QEMU_TIMEOUT_PER_ROUND,
        },
        "host": host,
    }


def expected_log_name(smp: int, run: int) -> str:
    return f"SMPSCURVE-{smp}-{run}.log"


def expected_names(runs: int) -> list[str]:
    return [expected_log_name(smp, run) for smp in VCONFIGS for run in range(1, runs + 1)]


def validate_variant_log(entry: dict, variant: str, path: str) -> None:
    if variant == "D" and entry.get("diag") is None:
        raise bench_stats.FormatError(f"{path}: variant D requires an SMPD| line")
    if variant != "D" and entry.get("diag") is not None:
        raise bench_stats.FormatError(
            f"{path}: variant {variant} must not contain an SMPD| line")


def start_load(load_cpus: list[int], procs_per_cpu: int) -> tuple[list[dict], object]:
    records = []
    procs = []
    if not shutil.which("taskset"):
        raise InputError("taskset is required to pin load processes")
    for cpu in load_cpus:
        for _ in range(procs_per_cpu):
            try:
                proc = subprocess.Popen(
                    ["taskset", "-c", str(cpu), sys.executable, "-c", LOAD_PROGRAM],
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                    start_new_session=True)
            except OSError:
                for item in procs:
                    try:
                        os.killpg(item.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    item.wait()
                raise
            records.append({"cpu": cpu, "pid": proc.pid})
            procs.append(proc)
    def kill_all() -> None:
        for item in procs:
            try:
                os.killpg(item.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            item.wait()

    deadline = time.monotonic() + 2.0
    for record, proc in zip(records, procs):
        observed = sorted(os.sched_getaffinity(proc.pid))
        # taskset applies the mask just after spawn; poll briefly instead of racing it.
        while (observed != [record["cpu"]] and proc.poll() is None
               and time.monotonic() < deadline):
            time.sleep(0.01)
            observed = sorted(os.sched_getaffinity(proc.pid))
        record["observed_affinity"] = observed
        record["cgroup"] = read_text(f"/proc/{proc.pid}/cgroup")
        if proc.poll() is not None:
            kill_all()
            raise InputError(f"load pid {proc.pid} exited during startup")
        if observed != [record["cpu"]]:
            kill_all()
            raise InputError(f"load pid {proc.pid} affinity {observed} != {record['cpu']}")

    def stop() -> None:
        for record, proc in zip(records, procs):
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()
            record["stopped"] = True

    return records, stop


def image_identity(root: Path) -> dict:
    images = {}
    for name in IMAGES:
        path = root / IMAGE_DIR / name
        if path.is_file():
            images[name] = {"path": f"{IMAGE_DIR}/{name}", "size": path.stat().st_size,
                            "sha256": bench_baseline.digest(path)}
        else:
            images[name] = {"path": f"{IMAGE_DIR}/{name}", "size": None, "sha256": None}
    return images


def input_identity(root: Path) -> dict:
    result = {"rust_toolchain": {
        "path": "rust-toolchain.toml",
        "sha256": bench_baseline.digest(root / "rust-toolchain.toml"),
        "channel": bench_baseline.toolchain(root)}}
    lock = root / "scripts/ci-inputs.lock.json"
    result["ci_inputs_lock"] = (
        {"path": "scripts/ci-inputs.lock.json", "sha256": bench_baseline.digest(lock)}
        if lock.is_file() else None)
    return result


def default_outdir(root: Path, label: str, variant: str) -> Path:
    return root / "target/smp-curve-variants" / label / variant


def check_outdir(outdir: Path, variant: str) -> None:
    if outdir.name in VARIANTS and outdir.name != variant:
        raise InputError(
            f"{outdir}: directory variant label {outdir.name} does not match --variant {variant}")
    if outdir.exists() and any(outdir.iterdir()):
        raise InputError(f"{outdir}: not empty; never overwrite an existing archive label")


def collect(root: Path, *, variant: str, label: str, outdir: Path, runs: int = 5,
            affinity_arg: str | None = None, load_cpus_arg: str | None = None,
            load_procs: int = 1, timeout: float = DEFAULT_TIMEOUT,
            require_clean: bool = False, host: dict | None = None,
            runner=bench_baseline.run_command, load_factory=start_load) -> dict:
    plan = build_plan(root, variant=variant, runs=runs, affinity_arg=affinity_arg,
                      load_cpus_arg=load_cpus_arg, load_procs=load_procs,
                      timeout=timeout, host=host)
    check_outdir(outdir, variant)
    source = ci.source_identity(root)
    if require_clean and source["dirty"]:
        raise InputError("require-clean: checkout is dirty; refusing to collect variant evidence")
    outdir.mkdir(parents=True, exist_ok=True)
    started_wall = utc_now()
    started = time.monotonic()
    manifest = {
        "schema": 1,
        "kind": "smp-curve-variants",
        "label": label,
        "variant": variant,
        "status": "running",
        "started": started_wall,
        "config": {
            "variant": variant,
            "feature": plan["feature"],
            "runs": runs,
            "vcpus": plan["vcpus"],
            "single_factor": plan["single_factor"],
            "affinity": plan["affinity"],
            "load": plan["load"],
            "timeout_seconds": timeout,
        },
        "qemu": plan["qemu"],
        "command": {"argv": plan["argv"], "cwd": plan["cwd"]},
        "source": source,
        "inputs": input_identity(root),
        "qualification": {
            "checkout_clean": not source["dirty"],
            "note": ("one factor per variant; keep variants in separate archives; "
                     "never mix clean and diagnostic samples; no performance threshold "
                     "is frozen by this archive"),
        },
        "host_before": plan["host"],
        "rounds": [],
        "summary": {},
        "artifacts": [],
    }
    manifest_path = outdir / "manifest.json"
    bench_baseline.write_json(manifest_path, manifest)

    status = "running"
    error = None
    code = None
    command_log = outdir / "command.log"
    before = {name: bench_baseline.log_state(root, f"{IMAGE_DIR}/{name}")
              for name in expected_names(runs)}
    load_records: list[dict] = []
    stop_load = lambda: None  # noqa: E731
    preflight = bench_baseline.lock_state(root)
    manifest["lock"] = {"path": bench_baseline.LOCK_PATH, "preflight": preflight}
    interrupted = False
    try:
        if preflight not in ("free", "absent"):
            status = "blocked"
            error = ("artifact lock busy; another xtask image owner is running; "
                     "not deleting the lock or preempting it")
        elif plan["load"]:
            try:
                load_records, stop_load = load_factory(
                    plan["load"]["cpus"], plan["load"]["processes_per_cpu"])
            except (OSError, InputError) as failure:
                status, error = "failed", f"load startup failed: {failure}"
        if status != "blocked":
            env = ci.environment(root)
            try:
                code = runner(plan["argv"], env, root, command_log, timeout)
                error = None
            except OSError as failure:
                code = 127
                error = f"command could not start: {failure}"
            if code == 124:
                status = "timed_out"
                error = f"command exceeded {timeout}s"
            elif code != 0:
                status = "failed"
                error = error or f"command exited {code}"
            else:
                status = "passed"
    except KeyboardInterrupt:
        interrupted = True
        status = "interrupted"
        error = "interrupted"
    finally:
        try:
            stop_load()
        except Exception as failure:  # load cleanup must not hide the main status
            manifest["load_cleanup_error"] = str(failure)
    seconds = round(time.monotonic() - started, 3)
    text = (command_log.read_text(encoding="utf-8", errors="replace")
            if command_log.is_file() else "")
    if status == "passed":
        if ci.artifacts_busy(text) or "cannot acquire" in text:
            status = "blocked"
            error = ("artifact lock busy: another xtask image owner is running; "
                     "not retrying, not deleting the lock")
        else:
            for name in expected_names(runs):
                source_rel = f"{IMAGE_DIR}/{name}"
                state = bench_baseline.log_state(root, source_rel)
                if state is None:
                    status, error = "failed", f"expected log {source_rel} did not produce a file"
                    break
                if state == before[name]:
                    status, error = "failed", (
                        f"expected log {source_rel} did not produce a fresh file "
                        "(stale evidence refused)")
                    break
                archived = outdir / name
                shutil.copyfile(root / source_rel, archived)
                try:
                    entry = bench_stats.parse_smp_curve_log(
                        archived.read_text(encoding="utf-8", errors="strict"), str(archived))
                    smp = int(name.split("-")[1])
                    run = int(name.split("-")[2].split(".")[0])
                    if entry["cpus"] != smp:
                        raise bench_stats.FormatError(
                            f"{name}: guest cpus {entry['cpus']} disagrees with filename")
                    validate_variant_log(entry, variant, name)
                except (OSError, UnicodeError, bench_stats.FormatError, ValueError) as failure:
                    archived.unlink(missing_ok=True)
                    status, error = "failed", f"cannot use archived {name}: {failure}"
                    break
                manifest["rounds"].append({
                    "path": name, "source": source_rel, "cpus": smp, "run": run,
                    "size": archived.stat().st_size,
                    "sha256": bench_baseline.digest(archived),
                    "cycles": entry["cycles"], "runtime": entry["runtime"],
                    "diag": entry["diag"],
                })
            if status == "passed":
                images = image_identity(root)
                missing = sorted(name for name, item in images.items() if item["sha256"] is None)
                if missing:
                    status, error = "failed", f"image identity missing: {missing}"
                else:
                    manifest["images"] = images
                    manifest["summary"] = {
                        "report": {
                            "smp_curve": bench_stats.smp_curve_summary(manifest["rounds"]),
                            "attribution_note": bench_stats.SMP_ATTRIBUTION_NOTE,
                        },
                    }
    if status != "passed":
        # Keep any fresh partial logs as diagnostics without counting them as rounds.
        diagnostic_dir = outdir / "diagnostic"
        for name in expected_names(runs):
            source_rel = f"{IMAGE_DIR}/{name}"
            state = bench_baseline.log_state(root, source_rel)
            if state is None or state == before[name]:
                continue
            diagnostic_dir.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(root / source_rel, diagnostic_dir / name)
    manifest.update({
        "status": status,
        "exit_code": code,
        "seconds": seconds,
        "finished": utc_now(),
        "command_log": ({"path": "command.log", "size": command_log.stat().st_size,
                         "sha256": bench_baseline.digest(command_log),
                         "text_tail": bench_baseline.tail(text)}
                        if command_log.is_file() else None),
        "load_processes": load_records,
        "host_after": {"loadavg": read_text("/proc/loadavg")},
    })
    if manifest.get("images") is None and status == "passed":
        manifest["images"] = image_identity(root)
    if error:
        manifest["error"] = error
        manifest["summary"] = {}
    manifest["artifacts"] = bench_baseline.artifacts(outdir)
    bench_baseline.write_json(manifest_path, manifest)
    summary_payload = {
        "schema": 1, "kind": "smp-curve-variants", "label": label, "variant": variant,
        "status": status, "source": source, "config": manifest["config"],
        "qemu": manifest["qemu"], "images": manifest.get("images"),
        "report": manifest["summary"].get("report"),
    }
    if error:
        summary_payload["error"] = error
    bench_baseline.write_json(outdir / "summary.json", summary_payload)
    if interrupted:
        raise KeyboardInterrupt
    return manifest


def load_manifest(outdir: Path) -> dict:
    path = outdir / "manifest.json"
    if not path.is_file():
        raise InputError(f"{outdir}: missing manifest.json")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise InputError(f"{path}: cannot read manifest: {error}") from error
    if data.get("schema") != 1 or data.get("kind") != "smp-curve-variants":
        raise InputError(f"{path}: not an smp-curve-variants schema-1 manifest")
    return data


def summarize(outdir: Path, expect_variant: str | None = None) -> dict:
    """Re-read an archive, verify hashes/variant/rounds and recompute the summary."""
    manifest = load_manifest(outdir)
    variant = manifest.get("variant")
    if variant not in VARIANTS:
        raise InputError(f"{outdir}: unknown manifest variant {variant!r}")
    if manifest.get("config", {}).get("variant") != variant:
        raise InputError(f"{outdir}: manifest config variant disagrees with variant")
    if manifest.get("config", {}).get("feature") != FEATURES[variant]:
        raise InputError(f"{outdir}: manifest feature disagrees with variant {variant}")
    if outdir.name in VARIANTS and outdir.name != variant:
        raise InputError(
            f"{outdir}: directory variant label {outdir.name} does not match manifest {variant}")
    if expect_variant is not None and expect_variant != variant:
        raise InputError(
            f"{outdir}: manifest variant {variant} does not match expected {expect_variant}")
    if manifest.get("status") != "passed":
        raise InputError(f"{outdir}: manifest status is {manifest.get('status')!r}, not passed")
    runs = manifest.get("config", {}).get("runs")
    if not isinstance(runs, int) or runs < 1:
        raise InputError(f"{outdir}: bad runs in manifest")
    expected = expected_names(runs)
    manifest_rounds = manifest.get("rounds", [])
    seen = set()
    entries = []
    for record in manifest_rounds:
        name = record.get("path")
        if not isinstance(name, str) or name not in expected:
            raise InputError(f"{outdir}: unexpected round entry {name!r}")
        if name in seen:
            raise InputError(f"{outdir}: duplicate round entry {name}")
        seen.add(name)
        path = outdir / name
        if not path.resolve().is_relative_to(outdir.resolve()) or not path.is_file():
            raise InputError(f"{outdir}: archived log missing or escapes archive: {name}")
        if bench_baseline.digest(path) != record.get("sha256"):
            raise InputError(f"{outdir}: archived log hash mismatch: {name}")
        try:
            entry = bench_stats.parse_smp_curve_log(
                path.read_text(encoding="utf-8", errors="strict"), str(path))
            validate_variant_log(entry, variant, name)
        except (OSError, UnicodeError, bench_stats.FormatError) as error:
            raise InputError(f"{outdir}: {error}") from error
        smp = int(name.split("-")[1])
        run = int(name.split("-")[2].split(".")[0])
        if entry["cpus"] != smp or entry["cycles"] != record.get("cycles"):
            raise InputError(f"{outdir}: archived log disagrees with manifest record: {name}")
        entries.append(dict(entry, path=name, run=run))
    missing = sorted(set(expected) - seen)
    if missing:
        raise InputError(f"{outdir}: missing archived rounds: {missing}")
    on_disk = {path.name for path in outdir.glob("SMPSCURVE-*.log")}
    extra = sorted(on_disk - seen)
    if extra:
        raise InputError(f"{outdir}: unlisted SMPSCURVE logs in archive: {extra}")
    try:
        curve = bench_stats.smp_curve_summary(entries)
    except bench_stats.FormatError as error:
        raise InputError(f"{outdir}: {error}") from error
    return {
        "schema": 1, "kind": "smp-curve-variants", "label": manifest.get("label"),
        "variant": variant, "status": manifest["status"],
        "config": manifest["config"], "qemu": manifest.get("qemu"),
        "images": manifest.get("images"), "rounds": len(entries),
        "smp_curve": curve, "attribution_note": bench_stats.SMP_ATTRIBUTION_NOTE,
    }


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--variant", choices=VARIANTS, help="variant to run/expect")
    parser.add_argument("--label", help="archive label (default: UTC timestamp)")
    parser.add_argument("--out", type=Path,
                        help="archive directory (default target/smp-curve-variants/<label>/<variant>)")
    parser.add_argument("--runs", type=int, default=5, help="rounds per vCPU config (default 5)")
    parser.add_argument("--affinity", help="comma-separated host CPUs for B/C")
    parser.add_argument("--load-cpus", help="comma-separated host CPUs for C load")
    parser.add_argument("--load-procs", type=int, default=1,
                        help="busy loops per load CPU for C (default 1)")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT,
                        help=f"whole-command timeout seconds (default {int(DEFAULT_TIMEOUT)})")
    parser.add_argument("--require-clean", action="store_true",
                        help="refuse to start when the checkout is dirty")
    parser.add_argument("--plan", action="store_true",
                        help="print the plan JSON without running or writing anything")
    parser.add_argument("--summarize", type=Path, metavar="DIR",
                        help="verify an archive and print its recomputed summary")
    args = parser.parse_args(argv)
    if args.summarize is not None:
        if args.label or args.out or args.plan:
            parser.error("--summarize cannot be combined with run options")
        try:
            print(json.dumps(summarize(args.summarize, args.variant),
                             ensure_ascii=False, indent=2, sort_keys=True))
        except (InputError, OSError) as error:
            print(f"smp_curve_variants: {error}", file=sys.stderr)
            return 2
        return 0
    if args.variant is None:
        parser.error("--variant is required unless --summarize is given")
    label = args.label or time.strftime("%Y%m%dT%H%M%SZ", time.gmtime())
    outdir = args.out or default_outdir(ROOT, label, args.variant)
    if args.plan:
        try:
            plan = build_plan(ROOT, variant=args.variant, runs=args.runs,
                              affinity_arg=args.affinity, load_cpus_arg=args.load_cpus,
                              load_procs=args.load_procs, timeout=args.timeout)
        except InputError as error:
            print(f"smp_curve_variants: {error}", file=sys.stderr)
            return 2
        print(json.dumps({"root": str(ROOT), "label": label, "outdir": str(outdir),
                          "plan": plan}, ensure_ascii=False, indent=2, sort_keys=True))
        return 0
    try:
        manifest = collect(
            ROOT, variant=args.variant, label=label, outdir=outdir, runs=args.runs,
            affinity_arg=args.affinity, load_cpus_arg=args.load_cpus,
            load_procs=args.load_procs, timeout=args.timeout,
            require_clean=args.require_clean)
    except KeyboardInterrupt:
        print(f"smp_curve_variants: interrupted; archive kept at {outdir}", file=sys.stderr)
        return 130
    except (InputError, OSError, subprocess.SubprocessError) as error:
        print(f"smp_curve_variants: {error}", file=sys.stderr)
        return 2
    print(f"{manifest['status'].upper()} {outdir / 'manifest.json'}", flush=True)
    if manifest.get("error"):
        print(f"smp_curve_variants: {manifest['error']}", file=sys.stderr)
    return 0 if manifest["status"] == "passed" else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
