#!/usr/bin/env python3
"""Aggregate archived S7 benchmark samples into per-run and cross-run statistics.

Reads guest serial logs that xtask already validated. Only computes the
nearest-rank p50/p99 used by the benchmark contracts; it does not decide
pass/fail until a threshold artifact is supplied.

Usage:
    python3 scripts/bench_stats.py LOG [LOG ...] [--json OUT]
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


def header_samples(line: str) -> int | None:
    for field in line.split(";"):
        if field.startswith("samples="):
            try:
                return int(field.split("=", 1)[1])
            except ValueError as error:
                raise FormatError(f"bad sample count: {line}") from error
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


def parse_log(text: str, path: str) -> RunStats:
    kind = None
    declared = None
    samples: list[list[str]] = []
    prefixes = {prefix: sample_kind for prefix, sample_kind in SAMPLES.items()}
    for line in text.splitlines():
        for header, header_kind in HEADERS.items():
            if line.startswith(header):
                if kind is not None and kind != header_kind:
                    raise FormatError(f"{path}: mixed benchmark headers")
                kind = header_kind
                count = header_samples(line)
                if count is not None:
                    declared = count
                break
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
    return RunStats(kind=kind, path=path, samples=len(samples), metrics=metrics)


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
        result[name] = {
            "runs": len(runs),
            "p50_median": statistics.median(p50),
            "p50_min": min(p50),
            "p50_max": max(p50),
            "p99_median": statistics.median(p99),
            "p99_min": min(p99),
            "p99_max": max(p99),
            "run_median_min": min(medians),
            "run_median_max": max(medians),
        }
    return result


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path)
    parser.add_argument("--json", type=Path, help="write JSON here instead of stdout")
    args = parser.parse_args(argv)
    try:
        runs = [parse_log(path.read_text(encoding="utf-8", errors="strict"), str(path))
                for path in args.logs]
        report = {
            "runs": [
                {
                    "path": run.path,
                    "kind": run.kind,
                    "samples": run.samples,
                    "metrics": run.metrics,
                }
                for run in runs
            ],
            "aggregate": aggregate(runs),
        }
    except (OSError, UnicodeError, FormatError) as error:
        print(f"bench_stats: {error}", file=sys.stderr)
        return 2
    text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.json:
        args.json.write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
