#!/usr/bin/env python3
"""Aggregate archived S7 benchmark samples into per-run and cross-run statistics.

Reads guest serial logs that xtask already validated. Only computes the
nearest-rank p50/p99 used by the benchmark contracts; it does not decide
pass/fail until a threshold artifact is supplied.

Usage:
    python3 scripts/bench_stats.py LOG [LOG ...] [--json OUT] [--limits FILE] [--ns]
    python3 scripts/bench_stats.py --smp-curve DIR [--json OUT]

Raw quantiles are always reported in the cycles recorded by the guest, together
with each round's calibrated Hz. `--ns` adds a *derived* ns view: each round's
own p50/p99 is converted with that round's Hz before cross-run aggregation, so
different calibration rates are never merged into one distribution. Raw cycles
remain the samples of record.

A limits file is versioned JSON and compares the worst run of each requested
statistic (not the median) so one bad run cannot be averaged away:

    {"schema": 1, "kind": "native",
     "metrics": {"user_total": {"p50_max": 1000, "p99_max": 2000}}}

Exit 0: all limits pass; 1: a limit is exceeded; 2: input is invalid.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import statistics
import sys
from dataclasses import dataclass
from pathlib import Path


class FormatError(ValueError):
    pass


HEADERS = {
    "S7NATIVE|": "native",
    "S7IPC|": "ipc",
    "S7COW|": "cow",
    "S7LIBOS|": "libos",
    "S7BENCH|": "gate",
}
SAMPLES = {
    "S7NTIME|": "native",
    "S7ITIME|": "ipc",
    "S7CTIME|": "cow",
    "S7LTIME|": "libos",
    "S7TIME|": "gate",
}
EXPECTED_SAMPLES = {"native": 128, "ipc": 64, "cow": 64, "libos": 64, "gate": 128}
# Frozen identity fields from each method spec. A log from another image or a
# relabelled header fails here instead of being aggregated as the wrong class.
HEADER_PATTERNS = {
    "native": re.compile(
        r"S7NATIVE\|samples=128;hz=([1-9]\d*);boundary=user-wrapper;number=7;"
        r"task=2;gate=0;verified=1"),
    "ipc": re.compile(
        r"S7IPC\|samples=64;hz=([1-9]\d*);boundary=user-wrapper;client=([1-9]\d*);"
        r"service=([1-9]\d*);direct=128;queued=0;blocks=128;verified=1"),
    "cow": re.compile(
        r"S7COW\|samples=64;hz=([1-9]\d*);boundary=user-store;task=2;faults=64;"
        r"observer=checked;verified=1"),
    "libos": re.compile(
        r"S7LIBOS\|samples=64;operation=read;fd=3;bytes=17;boundary=user-wrapper;verified=1"),
    "gate": re.compile(
        r"S7BENCH\|samples=128;hz=([1-9]\d*);boundary=user-wrapper;verified=1"),
}


def nearest_rank(sorted_values: list[int], percent: float) -> int:
    if not sorted_values:
        raise FormatError("no samples")
    rank = max(1, math.ceil(percent / 100.0 * len(sorted_values)))
    return sorted_values[rank - 1]


def header_value(line: str, name: str) -> int | None:
    for field in line.split(";"):
        if field.startswith(f"{name}="):
            try:
                return int(field.split("=", 1)[1])
            except ValueError as error:
                raise FormatError(f"bad {name}: {line}") from error
    return None


def number(values: list[str], index: int, path: str) -> int:
    try:
        return int(values[index])
    except (IndexError, ValueError) as error:
        raise FormatError(f"{path}: bad numeric field {index}") from error


@dataclass
class RunStats:
    kind: str
    path: str
    samples: int
    hz: int | None
    metrics: dict[str, dict[str, int | float]]


def summarize(values: list[int], name: str) -> dict[str, int | float]:
    ordered = sorted(values)
    return {
        "name": name,
        "count": len(ordered),
        "min": ordered[0],
        "median": statistics.median(ordered),
        "p50": nearest_rank(ordered, 50),
        "p99": nearest_rank(ordered, 99),
        "max": ordered[-1],
    }


NANOS_PER_SECOND = 1_000_000_000


def to_ns(cycles: int, hz: int, path: str = "?") -> int:
    """Convert one cycle value with one round's own calibration."""
    if hz <= 0:
        raise FormatError(f"{path}: hz must be positive")
    return cycles * NANOS_PER_SECOND // hz


def ns_metrics(run: "RunStats") -> dict[str, dict[str, int]]:
    """Derive per-round ns p50/p99, binding the exact Hz used for conversion."""
    if run.hz is None:
        raise FormatError(f"{run.path}: no calibrated hz for ns conversion")
    return {
        name: {
            "hz": run.hz,
            "p50_cycles": stats["p50"],
            "p99_cycles": stats["p99"],
            "p50_ns": to_ns(stats["p50"], run.hz, run.path),
            "p99_ns": to_ns(stats["p99"], run.hz, run.path),
        }
        for name, stats in run.metrics.items()
    }


def expand_writes(text: str, path: str) -> list[str]:
    """Expand S6WRITE hex payloads so LibOS guest stdout is visible to the parser."""
    lines = []
    for line in text.splitlines():
        lines.append(line)
        if not line.startswith("S6WRITE|") or ";hex=" not in line:
            continue
        encoded = line.split(";hex=", 1)[1]
        try:
            decoded = bytes.fromhex(encoded).decode("utf-8")
        except (ValueError, UnicodeError) as error:
            raise FormatError(f"{path}: invalid S6WRITE hex: {error}") from error
        lines.extend(decoded.splitlines())
    return lines


def parse_log(text: str, path: str) -> RunStats:
    kind = None
    declared = None
    hz = None
    header_seen = False
    samples: list[list[str]] = []
    prefixes = {prefix: sample_kind for prefix, sample_kind in SAMPLES.items()}
    for line in expand_writes(text, path):
        for header, header_kind in HEADERS.items():
            if line.startswith(header):
                if kind is not None and kind != header_kind:
                    raise FormatError(f"{path}: mixed benchmark headers")
                if header_seen:
                    raise FormatError(f"{path}: duplicate benchmark header")
                if HEADER_PATTERNS[header_kind].fullmatch(line) is None:
                    raise FormatError(f"{path}: header identity does not match {header_kind}")
                header_seen = True
                kind = header_kind
                count = header_value(line, "samples")
                if count is not None:
                    declared = count
                rate = header_value(line, "hz")
                if rate is not None:
                    hz = rate
                break
        if hz is None and line.startswith("S7CLOCK|hz="):
            hz = header_value(line[len("S7CLOCK|"):], "hz")
        for prefix, sample_kind in prefixes.items():
            if line.startswith(prefix):
                if kind is not None and kind != sample_kind:
                    raise FormatError(f"{path}: sample does not match header")
                kind = sample_kind
                samples.append(line[len(prefix):].split(";"))
                break
    if kind is None:
        raise FormatError(f"{path}: no S7 benchmark samples")
    expected = EXPECTED_SAMPLES[kind]
    if len(samples) != expected:
        raise FormatError(f"{path}: {len(samples)} samples, expected {expected}")
    if declared is not None and declared != len(samples):
        raise FormatError(f"{path}: header says {declared}, found {len(samples)}")
    if hz is not None and hz <= 0:
        raise FormatError(f"{path}: hz must be positive")
    for index, row in enumerate(samples):
        if number(row, 0, path) != index:
            raise FormatError(f"{path}: sample index at position {index} is not {index}")
        if len(row) < 3:
            raise FormatError(f"{path}: sample {index} has {len(row)} fields")
        begin, end = number(row, 1, path), number(row, 2, path)
        if end <= begin:
            raise FormatError(f"{path}: sample {index} is not advancing")
        if kind == "gate":
            if len(row) != 8:
                raise FormatError(f"{path}: gate rows need index + 7 fields")
            stamps = [number(row, offset, path) for offset in range(1, 8)]
            if any(later <= earlier for earlier, later in zip(stamps, stamps[1:])):
                raise FormatError(f"{path}: sample {index} timestamps are not ordered")

    def span(offset: int) -> list[int]:
        return [number(row, offset + 1, path) - number(row, offset, path) for row in samples]

    metrics = {}
    if kind == "gate":
        metrics["user_entry"] = summarize(span(1), "user_entry")
        for index in range(2, 6):
            metrics[f"kernel_{index - 2}"] = summarize(span(index), f"kernel_{index - 2}")
        metrics["user_return"] = summarize(span(6), "user_return")
        metrics["user_total"] = summarize(
            [number(row, 7, path) - number(row, 1, path) for row in samples], "user_total")
        metrics["kernel_total"] = summarize(
            [number(row, 6, path) - number(row, 2, path) for row in samples], "kernel_total")
    else:
        metrics["user_total"] = summarize(span(1), "user_total")
    return RunStats(kind=kind, path=path, samples=len(samples), hz=hz, metrics=metrics)


def aggregate(runs: list[RunStats]) -> dict[str, dict[str, float | int]]:
    if not runs:
        return {}
    kinds = {run.kind for run in runs}
    if len(kinds) != 1:
        raise FormatError(f"cannot aggregate mixed benchmark kinds: {sorted(kinds)}")
    names = set(runs[0].metrics)
    for run in runs[1:]:
        names &= set(run.metrics)
    result = {}
    for name in sorted(names):
        p50 = [run.metrics[name]["p50"] for run in runs]
        p99 = [run.metrics[name]["p99"] for run in runs]
        medians = [run.metrics[name]["median"] for run in runs]
        p50_median = statistics.median(p50)
        p99_median = statistics.median(p99)
        result[name] = {
            "runs": len(runs),
            "p50_median": p50_median,
            "p50_min": min(p50),
            "p50_max": max(p50),
            "p50_max_over_median": max(p50) / p50_median if p50_median else None,
            "p99_median": p99_median,
            "p99_min": min(p99),
            "p99_max": max(p99),
            "p99_max_over_median": max(p99) / p99_median if p99_median else None,
            "run_median_min": min(medians),
            "run_median_max": max(medians),
        }
    return result


def aggregate_ns(runs: list["RunStats"]) -> dict[str, dict]:
    """Aggregate run-level p50/p99 after converting each run with its own Hz.

    Raw samples from different rounds are never concatenated or rescaled into a
    combined distribution: only the per-round nearest-rank quantiles are
    converted and then summarized across rounds.
    """
    if not runs:
        return {}
    kinds = {run.kind for run in runs}
    if len(kinds) != 1:
        raise FormatError(f"cannot aggregate mixed benchmark kinds: {sorted(kinds)}")
    names = set(runs[0].metrics)
    for run in runs[1:]:
        names &= set(run.metrics)
    result = {}
    for name in sorted(names):
        hz = []
        p50_ns = []
        p99_ns = []
        for run in runs:
            if run.hz is None:
                raise FormatError(f"{run.path}: no calibrated hz for ns aggregation")
            hz.append(run.hz)
            p50_ns.append(to_ns(run.metrics[name]["p50"], run.hz, run.path))
            p99_ns.append(to_ns(run.metrics[name]["p99"], run.hz, run.path))
        p50_median = statistics.median(p50_ns)
        p99_median = statistics.median(p99_ns)
        result[name] = {
            "runs": len(runs),
            "hz": hz,
            "p50_ns_median": p50_median,
            "p50_ns_min": min(p50_ns),
            "p50_ns_max": max(p50_ns),
            "p50_ns_max_over_median": max(p50_ns) / p50_median if p50_median else None,
            "p99_ns_median": p99_median,
            "p99_ns_min": min(p99_ns),
            "p99_ns_max": max(p99_ns),
            "p99_ns_max_over_median": max(p99_ns) / p99_median if p99_median else None,
        }
    return result


LIMIT_KEYS = {"p50_max", "p99_max"}


def load_limits(path: Path) -> dict:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise FormatError(f"{path}: cannot read limits: {error}") from error
    if data.get("schema") != 1:
        raise FormatError(f"{path}: unsupported schema")
    if data.get("kind") not in EXPECTED_SAMPLES:
        raise FormatError(f"{path}: unknown benchmark kind")
    metrics = data.get("metrics")
    if not isinstance(metrics, dict) or not metrics:
        raise FormatError(f"{path}: no metric limits")
    for name, limits in metrics.items():
        if not isinstance(limits, dict) or not limits:
            raise FormatError(f"{path}: metric {name} has no limits")
        unknown = set(limits) - LIMIT_KEYS
        if unknown:
            raise FormatError(f"{path}: unsupported limit keys {sorted(unknown)}")
        if any(not isinstance(value, int) or value <= 0 for value in limits.values()):
            raise FormatError(f"{path}: metric {name} limits must be positive integers")
    return data


def compare(aggregate_result: dict, limits: dict) -> dict:
    checks = []
    for name, spec in limits["metrics"].items():
        if name not in aggregate_result:
            raise FormatError(f"limits name unknown metric {name}")
        for key, limit in spec.items():
            actual = aggregate_result[name][key]
            checks.append({
                "metric": name,
                "stat": key,
                "actual": actual,
                "limit": limit,
                "passed": actual <= limit,
            })
    return {"passed": all(check["passed"] for check in checks), "checks": checks}


SMP_CURVE_FILE = re.compile(r"SMPSCURVE-([124])-([1-9]\d*)\.log$")
# Fixed field set rendered by smp_runtime::curve_diag::render; a truncated or
# foreign SMPD line must not be summarized as if it were complete.
SMPD_FIELDS = (
    "lock_spins", "lock_wait_tsc", "tlb_service_tsc", "tlb_wait_tsc",
    "tlb_wait_max", "tlb_serial_tsc", "activation_wait_tsc",
    "activation_wait_max", "activation_waits", "reclaim_tsc", "reclaimed",
    "wake_issued", "wake_matched", "wake_latency_tsc", "wake_latency_max",
)
# Per-task and gap diagnostics emitted alongside SMPD| by the smp-curve-diag
# image: one SMPT| line per resumed task (ascending task id) and one SMPG| line.
SMPT_FIELDS = ("task", "resumes", "active_tsc", "wake_tsc", "wake_max")
SMPG_FIELDS = ("resume_gap_max", "resume_gap_cpu", "window_tsc", "resumes_total")
SMP_BREAKDOWN = {
    "shared_lock_wait": ("lock_spins", "lock_wait_tsc", "tlb_service_tsc"),
    "cross_cpu_wake": ("wake_issued", "wake_matched", "wake_latency_tsc",
                       "wake_latency_max"),
    "tlb_shootdown_wait": ("tlb_wait_tsc", "tlb_wait_max", "tlb_serial_tsc",
                           "activation_wait_tsc", "activation_wait_max",
                           "activation_waits", "activations", "retired"),
    "frame_reclaim": ("reclaim_tsc", "reclaimed"),
}
# Runtime witness fields that belong to the TLB breakdown but are not in SMPD.
SMP_RUNTIME_BREAKDOWN = ("activations", "retired")
SMP_TSC_FIELDS = (
    "lock_wait_tsc", "tlb_service_tsc", "tlb_wait_tsc", "tlb_serial_tsc",
    "activation_wait_tsc", "reclaim_tsc", "wake_latency_tsc",
)
SMP_ATTRIBUTION_NOTE = (
    "SMPD| covers only instrumented wait paths: lock_wait_tsc sums gaps between "
    "spin-hook entries (excludes uncontended lock hold time and locks that do not "
    "use the ostd spin hook); wake_latency_tsc covers SYS_SEND direct cross-CPU "
    "wakes only (wake_matched <= wake_issued); tlb_wait/serial/activation/reclaim "
    "cover only the sampled call sites; instrumentation overhead is not subtracted. "
    "Counters may overlap across CPUs and wake_latency_tsc overlaps other CPUs' "
    "waits, so they are not summed into one attributed total: any remainder of "
    "cycles not explained by these per-counter medians is unattributed. "
    "SMPT|/SMPG| cover the whole run from the first to the last resume (not the "
    "SMPS measurement window alone): per-task active_tsc attributes the gap "
    "between consecutive same-CPU resumes to the previously resumed task and so "
    "includes switch/idle time and the task's own kernel time; wake_tsc adds the "
    "wake-to-resume latency to the task that resumed; resume_gap_max is the "
    "longest same-CPU inter-resume gap (a no-resume-progress proxy, not a "
    "per-task deadline); instrumentation overhead is not subtracted; these "
    "values are descriptive only and never a frozen threshold."
)


def key_values(line: str, prefix: str, path: str) -> dict[str, int]:
    values = {}
    for field in line[len(prefix):].split(";"):
        if "=" not in field:
            raise FormatError(f"{path}: malformed field {field!r}")
        name, text = field.split("=", 1)
        if not name or name in values:
            raise FormatError(f"{path}: duplicate or empty field {name!r}")
        try:
            values[name] = int(text)
        except ValueError as error:
            raise FormatError(f"{path}: bad value for {name}") from error
    return values


def parse_smp_curve_log(text: str, path: str) -> dict:
    """Parse one 7-B SMP curve archive (SMPS witness + runtime witness)."""
    lines = text.splitlines()
    smps = [line for line in lines if line.startswith("SMPS|")]
    if len(smps) != 1:
        raise FormatError(f"{path}: needs exactly one SMPS witness, got {len(smps)}")
    witness = key_values(smps[0], "SMPS|", path)
    if (witness.get("workers") != 4 or witness.get("rounds") != 4
            or witness.get("ok") != 1 or witness.get("cycles", 0) <= 0):
        raise FormatError(f"{path}: invalid SMPS witness")
    runtimes = [line for line in lines if line.startswith("SMP|runtime=")]
    if len(runtimes) != 1:
        raise FormatError(f"{path}: needs exactly one runtime witness, got {len(runtimes)}")
    runtime = key_values(runtimes[0], "SMP|runtime=", path)
    cpus = runtime.get("cpus", 0)
    if cpus not in (1, 2, 4):
        raise FormatError(f"{path}: runtime cpus={cpus} not in 1/2/4")
    match = SMP_CURVE_FILE.fullmatch(Path(path).name)
    if match is None:
        raise FormatError(
            f"{path}: expected SMPSCURVE-<1|2|4>-<run>=1..>.log archive name")
    if int(match.group(1)) != cpus:
        raise FormatError(f"{path}: filename vCPU count disagrees with guest cpus")
    if runtime.get("online") != (1 << cpus) - 1:
        raise FormatError(f"{path}: runtime online mask does not match cpus")
    if runtime.get("owners") != 1:
        raise FormatError(f"{path}: runtime owners must be 1")
    if "activations" not in runtime or "retired" not in runtime:
        raise FormatError(f"{path}: runtime witness needs activations and retired")
    if runtime.get("shootdowns") != runtime.get("confirmed"):
        raise FormatError(f"{path}: shootdowns not all confirmed")
    if runtime.get("forks", 0) < 16 or runtime.get("execs", 0) < 16:
        raise FormatError(f"{path}: stress workload requires 16 forks and execs")
    if cpus > 1 and runtime.get("wakes", 0) <= 0:
        raise FormatError(f"{path}: multicore run must record cross-CPU wakes")
    diags = [line for line in lines if line.startswith("SMPD|")]
    if len(diags) > 1:
        raise FormatError(f"{path}: duplicate SMPD diagnostic line")
    diag = key_values(diags[0], "SMPD|", path) if diags else None
    if diag is not None and tuple(diag) != SMPD_FIELDS:
        raise FormatError(f"{path}: SMPD fields do not match the fixed diagnostic set")
    task_lines = [line for line in lines if line.startswith("SMPT|")]
    gap_lines = [line for line in lines if line.startswith("SMPG|")]
    if diag is not None and (diag["wake_matched"] > diag["wake_issued"]
                             or diag["wake_latency_max"] > diag["wake_latency_tsc"]
                             or diag["wake_latency_max"] >= 1 << 63):
        raise FormatError(f"{path}: inconsistent SMPD wake counters")
    # Archives predating SMPW have no attribution. Never infer zeros for them.
    balances = [line for line in lines if line.startswith("SMPW|")]
    balance = None
    if balances:
        if len(balances) != 1 or diag is None:
            raise FormatError(f"{path}: unexpected SMPW snapshot")
        balance = key_values(balances[0], "SMPW|", path)
        if (tuple(balance) != ("replaced", "inverted", "pending", "forgotten", "waiting")
                or balance["pending"] > cpus
                or diag["wake_issued"] != diag["wake_matched"] + balance["replaced"]
                   + balance["inverted"] + balance["pending"]
                or "restored" not in runtime
                or runtime.get("parked") != runtime["restored"] + balance["forgotten"]
                   + balance["waiting"]):
            raise FormatError(f"{path}: inconsistent SMPW counters")
    charge_rows = [line for line in lines if line.startswith("SMPQ|")]
    charges = None
    if len(charge_rows) != int(diag is not None):
        raise FormatError(f"{path}: expected one SMPQ snapshot per diagnostic run")
    if charge_rows:
        charges = key_values(charge_rows[0], "SMPQ|", path)
        if (list(charges) != ["ticks"] + [f"t{i}" for i in range(27)]
                or any(value < 0 for value in charges.values())
                or sum(charges.values()) != runtime.get("charged")
                or not 0 < runtime["charged"] < 1 << 64):
            raise FormatError(f"{path}: inconsistent SMPQ task charges")
    task_diag = None
    gap_diag = None
    if diag is None:
        if task_lines or gap_lines:
            raise FormatError(f"{path}: SMPT/SMPG diagnostics require an SMPD line")
    else:
        if not task_lines or len(gap_lines) != 1:
            raise FormatError(
                f"{path}: diagnostic log needs SMPT task lines and exactly one SMPG line")
        parsed_tasks = []
        previous_task = 0
        for line in task_lines:
            entry = key_values(line, "SMPT|", path)
            if tuple(entry) != SMPT_FIELDS:
                raise FormatError(f"{path}: SMPT fields do not match the fixed task set")
            if (entry["task"] <= previous_task or entry["task"] > 64
                    or entry["resumes"] <= 0):
                raise FormatError(
                    f"{path}: SMPT task ids must increase from 1 with resumes > 0")
            if (entry["wake_max"] > entry["wake_tsc"]
                    or entry["wake_max"] > diag["wake_latency_max"]):
                raise FormatError(f"{path}: inconsistent SMPT wake counters")
            previous_task = entry["task"]
            parsed_tasks.append(entry)
        gap_diag = key_values(gap_lines[0], "SMPG|", path)
        if tuple(gap_diag) != SMPG_FIELDS:
            raise FormatError(f"{path}: SMPG fields do not match the fixed gap set")
        if (gap_diag["resume_gap_cpu"] >= 4
                or gap_diag["resumes_total"]
                < sum(entry["resumes"] for entry in parsed_tasks)):
            raise FormatError(f"{path}: invalid SMPG gap counters")
        task_diag = parsed_tasks
    return {"path": path, "cpus": cpus, "cycles": witness["cycles"],
            "runtime": runtime, "diag": diag, "task_diag": task_diag,
            "gap_diag": gap_diag, "slot_charge_ns": charges, "smp_balance": balance}


def round_number(item: dict) -> int:
    match = SMP_CURVE_FILE.fullmatch(Path(item["path"]).name)
    if match is None:
        raise FormatError(f"{item['path']}: bad SMP curve archive name")
    return int(match.group(2))


def smp_rounds(entries: list[dict]) -> list[dict]:
    """Per-round detail in numeric round order without merging samples.

    Rounds must be exactly 1..N for a vCPU config: a missing, duplicated or
    renumbered round would otherwise silently change the sample set.
    """
    ordered = sorted(entries, key=round_number)
    runs = [round_number(item) for item in ordered]
    if runs != list(range(1, len(ordered) + 1)):
        raise FormatError(
            f"SMP curve rounds must be numbered 1..{len(ordered)}, got {runs}")
    return ordered


def smp_breakdown(items: list[dict]) -> dict | None:
    """Per-round counter breakdown, or None when no round carries SMPD|."""
    if not any(item.get("diag") is not None for item in items):
        return None
    grouped = {}
    for group, fields in SMP_BREAKDOWN.items():
        columns = {}
        for name in fields:
            values = []
            for item in items:
                if name in SMP_RUNTIME_BREAKDOWN:
                    values.append(item["runtime"].get(name))
                elif item.get("diag") is None:
                    raise FormatError(f"{item['path']}: missing SMPD| for breakdown")
                else:
                    values.append(item["diag"][name])
            columns[name] = values
        grouped[group] = columns
    return grouped


def smp_tsc_over_cycles(items: list[dict]) -> dict[str, list[float]] | None:
    if not any(item.get("diag") is not None for item in items):
        return None
    ratios = {}
    for name in SMP_TSC_FIELDS:
        ratios[name] = [
            item["diag"][name] / item["cycles"] if item.get("diag") else None
            for item in items
        ]
    return ratios


def smp_curve_summary(entries: list[dict]) -> dict:
    if any(entry.get("diag") is not None for entry in entries) and any(
            entry.get("diag") is None for entry in entries):
        raise FormatError("mixed clean and SMPD diagnostic samples; keep D separate")
    grouped: dict[str, list[dict]] = {}
    for entry in entries:
        grouped.setdefault(str(entry["cpus"]), []).append(entry)
    result = {}
    for cpus, items in sorted(grouped.items(), key=lambda pair: int(pair[0])):
        items = smp_rounds(items)
        values = [item["cycles"] for item in items]
        runtime_fields = sorted({key for item in items for key in item["runtime"]})
        diag_fields = None
        tasks = None
        gap = None
        if items[0].get("diag") is not None:
            diag_fields = {
                name: [item["diag"][name] for item in items] for name in SMPD_FIELDS
            }
            gap = {
                name: [item["gap_diag"][name] for item in items]
                for name in SMPG_FIELDS
            }
            task_ids = sorted({
                entry["task"] for item in items for entry in item["task_diag"]
            })
            tasks = {}
            for task in task_ids:
                per_round = []
                for item in items:
                    matched = [e for e in item["task_diag"] if e["task"] == task]
                    per_round.append(matched[0] if matched else None)
                tasks[str(task)] = {
                    name: [None if entry is None else entry[name] for entry in per_round]
                    for name in SMPT_FIELDS[1:]
                }
        forks = [item["runtime"].get("forks") or 0 for item in items]
        throughput = None
        if all(count > 0 for count in forks):
            cycles_per_unit = [cycles / count for cycles, count in zip(values, forks)]
            throughput = {
                "work_unit": "fork",
                "work_units": forks,
                "cycles_per_work_unit": cycles_per_unit,
                "cycles_per_work_unit_median": statistics.median(cycles_per_unit),
                "work_units_per_mcycle": [
                    1_000_000.0 * count / cycles
                    for cycles, count in zip(values, forks)
                ],
            }
        result[cpus] = {
            "runs": len(values),
            "cycles": values,
            "samples": values,
            "min": min(values),
            "max": max(values),
            "median": statistics.median(values),
            "max_over_min": max(values) / min(values),
            "throughput": throughput,
            "rounds": [
                {
                    "path": item["path"],
                    "cpus": item["cpus"],
                    "cycles": item["cycles"],
                    "runtime": item["runtime"],
                    "diag": item["diag"],
                    "task_diag": item.get("task_diag"),
                    "gap_diag": item.get("gap_diag"),
                    "slot_charge_ns": item.get("slot_charge_ns"),
                    "smp_balance": item.get("smp_balance"),
                }
                for item in items
            ],
            "runtime": {
                name: [item["runtime"].get(name) for item in items]
                for name in runtime_fields
            },
            "diag": diag_fields,
            "tasks": tasks,
            "gap": gap,
            "breakdown": smp_breakdown(items),
            "tsc_over_cycles": smp_tsc_over_cycles(items),
            "unattributed": SMP_ATTRIBUTION_NOTE,
        }
    base = result.get("1", {}).get("median")
    for item in result.values():
        if base:
            item["median_over_1vcpu"] = item["median"] / base
            item["median_delta_percent"] = 100.0 * (item["median"] - base) / base
            item["speedup_over_1vcpu"] = (
                base / item["median"] if item["median"] else None
            )
    return result


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="*", type=Path)
    parser.add_argument("--json", type=Path, help="write JSON here instead of stdout")
    parser.add_argument("--limits", type=Path, help="compare against a versioned threshold file")
    parser.add_argument("--ns", action="store_true",
                        help="add per-round and cross-run ns views converted with each round's hz")
    parser.add_argument("--smp-curve", type=Path, metavar="DIR",
                        help="summarize archived SMPSCURVE-*.log files in DIR")
    args = parser.parse_args(argv)
    if not args.logs and not args.smp_curve:
        parser.error("provide LOG arguments or --smp-curve DIR")
    if args.smp_curve and (args.logs or args.limits or args.ns):
        parser.error("--smp-curve cannot be combined with logs, --limits or --ns")
    try:
        if args.smp_curve:
            paths = sorted(args.smp_curve.glob("SMPSCURVE-*.log"))
            if not paths:
                raise FormatError(f"{args.smp_curve}: no SMPSCURVE-*.log files")
            entries = [parse_smp_curve_log(path.read_text(encoding="utf-8", errors="strict"),
                                           str(path)) for path in paths]
            report = {"smp_curve": smp_curve_summary(entries), "runs": entries,
                      "attribution_note": SMP_ATTRIBUTION_NOTE}
            text = json.dumps(report, indent=2, sort_keys=True) + "\n"
            if args.json:
                args.json.write_text(text, encoding="utf-8")
            else:
                sys.stdout.write(text)
            return 0
        runs = [parse_log(path.read_text(encoding="utf-8", errors="strict"), str(path))
                for path in args.logs]
        aggregate_result = aggregate(runs)
        report = {
            "runs": [
                {
                    "path": run.path,
                    "kind": run.kind,
                    "samples": run.samples,
                    "hz": run.hz,
                    "metrics": run.metrics,
                }
                for run in runs
            ],
            "aggregate": aggregate_result,
        }
        if args.ns:
            for entry, run in zip(report["runs"], runs):
                entry["ns"] = ns_metrics(run)
            report["aggregate_ns"] = aggregate_ns(runs)
        gate = None
        if args.limits:
            limits = load_limits(args.limits)
            if limits["kind"] != runs[0].kind:
                raise FormatError(f"{args.limits}: kind does not match logs")
            gate = compare(aggregate_result, limits)
            report["gate"] = gate
    except (OSError, UnicodeError, FormatError) as error:
        print(f"bench_stats: {error}", file=sys.stderr)
        return 2
    text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.json:
        args.json.write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    if gate is not None and not gate["passed"]:
        for check in gate["checks"]:
            if not check["passed"]:
                print(
                    f"bench_stats: {check['metric']}.{check['stat']} "
                    f"{check['actual']} > {check['limit']}",
                    file=sys.stderr,
                )
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
