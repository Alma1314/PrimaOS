#!/usr/bin/env python3
"""Aggregate archived S7 benchmark samples into per-run and cross-run statistics.

Reads guest serial logs that xtask already validated. Only computes the
nearest-rank p50/p99 used by the benchmark contracts; it does not decide
pass/fail until a threshold artifact is supplied.

Usage:
    python3 scripts/bench_stats.py LOG [LOG ...] [--json OUT] [--limits FILE] [--ns]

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
    samples: list[list[str]] = []
    prefixes = {prefix: sample_kind for prefix, sample_kind in SAMPLES.items()}
    for line in expand_writes(text, path):
        for header, header_kind in HEADERS.items():
            if line.startswith(header):
                if kind is not None and kind != header_kind:
                    raise FormatError(f"{path}: mixed benchmark headers")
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


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path)
    parser.add_argument("--json", type=Path, help="write JSON here instead of stdout")
    parser.add_argument("--limits", type=Path, help="compare against a versioned threshold file")
    parser.add_argument("--ns", action="store_true",
                        help="add per-round and cross-run ns views converted with each round's hz")
    args = parser.parse_args(argv)
    try:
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
