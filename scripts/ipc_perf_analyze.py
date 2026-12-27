#!/usr/bin/env python3
"""Decompose archived I1 (S7IPC) IPC round-trip logs independently.

Reads guest serial logs produced by the frozen I1 method (PRIMA_GATE_CASE=I1,
method v0.2) and independently recomputes:

* per-round nearest-rank p50/p99 and median of the 64 serial round trips;
* throughput derived from the per-round cycle total (cycles/s only when the
  log carries its own calibrated Hz);
* delivery / blocking-receive counts from the validated S7IPC header;
* copied bytes derived from the frozen protocol layout and validated path
  counts (guest receipt rows plus kernel metadata/payload writes).

Every receipt is re-validated (identity, sequence, payloads, metadata, strictly
increasing message ids, monotonic endpoints, zero carried capabilities) so a
missing, reordered, duplicated, over-privileged or corrupted row fails closed.
This module deliberately does not import bench_stats: the cross-check against
the generic aggregator is done by tests.

No performance threshold is frozen: the output reports baseline decomposition
only and always carries ``thresholds.status = unfrozen``.

Usage:
    python3 scripts/ipc_perf_analyze.py LOG [LOG ...] [--json OUT]

Exit 0: all logs valid; 2: invalid/missing input.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import statistics
import sys
from pathlib import Path

METHOD = "i1-v0.2"
EXPECTED_ROUNDTRIPS = 64
# Frozen I1 row/layout constants (spec 2026-11-07-stage7-ipc-benchmark.md).
CLIENT_ROW_BYTES = 64
SERVICE_ROW_BYTES = 48
RECV_META_WORDS = 5
KERNEL_ZERO_WRITE_BYTES = RECV_META_WORDS * 8
KERNEL_DELIVERY_WRITE_BYTES = RECV_META_WORDS * 8
FRAME_RAX_PAYLOAD_BYTES = 8
REPLY_BASE = 65536

HEADER = re.compile(
    r"S7IPC\|samples=64;hz=([1-9]\d*);boundary=user-wrapper;client=([1-9]\d*);"
    r"service=([1-9]\d*);direct=(\d+);queued=(\d+);blocks=(\d+);verified=1")

THRESHOLD_NOTE = (
    "No R6 numeric threshold is frozen. This report is a baseline "
    "decomposition only; a single-client mean/average is explicitly not "
    "sufficient to close R6."
)
LIMITATIONS = (
    "Only the frozen single-client, single-core I1 method v0.2 (64 serial "
    "authorized round trips, user-wrapper timestamps) is covered; it does not "
    "measure multi-client saturation, backpressure release, shared-buffer "
    "copy, empty-payload round trips, or 2/4 vCPU cross-core layouts.",
    "The measured window contains two sends, two blocking receives, the "
    "associate context switches and the user protocol work; this script does "
    "not attribute cycle time to individual kernel instructions.",
    "Copied bytes are derived from the frozen protocol layout (receipt row "
    "sizes, five-qword RECV_META out buffer, one payload word in the saved "
    "frame) and the validated path counts; they are not measured on the wire.",
    "Path counts come from the validated header (direct=128;queued=0;"
    "blocks=128); the script rejects other counts instead of extrapolating.",
)


class FormatError(ValueError):
    pass


def nearest_rank(sorted_values: list[int], percent: float) -> int:
    if not sorted_values:
        raise FormatError("no samples")
    rank = max(1, math.ceil(percent / 100.0 * len(sorted_values)))
    return sorted_values[rank - 1]


def summarize(values: list[int]) -> dict:
    ordered = sorted(values)
    return {
        "count": len(ordered),
        "min": ordered[0],
        "median": statistics.median(ordered),
        "p50": nearest_rank(ordered, 50),
        "p99": nearest_rank(ordered, 99),
        "max": ordered[-1],
        "total": sum(ordered),
    }


def parse_header(line: str, path: str) -> dict:
    match = HEADER.fullmatch(line)
    if match is None:
        raise FormatError(f"{path}: S7IPC header does not match I1 method v0.2")
    hz, client, service, direct, queued, blocks = (int(group) for group in match.groups())
    if hz <= 0:
        raise FormatError(f"{path}: hz must be positive")
    if client & 0xffff_ffff != 2 or client >> 32 == 0:
        raise FormatError(f"{path}: invalid IPC client identity")
    if service & 0xffff_ffff != 1 or service >> 32 == 0:
        raise FormatError(f"{path}: invalid IPC service identity")
    if (direct, queued, blocks) != (128, 0, 128):
        raise FormatError(f"{path}: path counts do not match I1 method v0.2")
    return {"hz": hz, "client": client, "service": service,
            "direct": direct, "queued": queued, "blocks": blocks}


def parse_log(text: str, path: str) -> dict:
    if "|event=panic|" in text:
        raise FormatError(f"{path}: IPC benchmark panicked")
    headers = [line.strip() for line in text.splitlines() if line.startswith("S7IPC|")]
    if len(headers) != 1:
        raise FormatError(f"{path}: needs exactly one S7IPC header, got {len(headers)}")
    header = parse_header(headers[0], path)
    rows = [line[len("S7ITIME|"):] for line in text.splitlines()
            if line.startswith("S7ITIME|")]
    if len(rows) != EXPECTED_ROUNDTRIPS:
        raise FormatError(
            f"{path}: {len(rows)} S7ITIME rows, expected {EXPECTED_ROUNDTRIPS}")
    durations = []
    previous_time = 0
    previous_message = 0
    for index, row in enumerate(rows):
        try:
            values = [int(field) for field in row.split(";")]
        except ValueError as error:
            raise FormatError(f"{path}: sample {index} has a non-numeric field") from error
        if len(values) != 15:
            raise FormatError(f"{path}: sample {index} has {len(values)} columns")
        (idx, begin, end, reply, cap0, cap1, cap_count, sender, client_id,
         request, scap0, scap1, scount, ssender, service_id) = values
        if (idx != index
                or begin == 0 or begin < previous_time or end < begin
                or request != EXPECTED_ROUNDTRIPS - index
                or reply != REPLY_BASE + request
                or (cap0, cap1, cap_count) != (0, 0, 0)
                or (scap0, scap1, scount) != (0, 0, 0)
                or sender != header["service"]
                or ssender != header["client"]
                or service_id <= previous_message
                or client_id <= service_id
                or client_id > 0xffff_ffff):
            raise FormatError(
                f"{path}: unordered, incomplete or incorrect receipt at {index}")
        durations.append(end - begin)
        previous_time = end
        previous_message = client_id
    if len(durations) != EXPECTED_ROUNDTRIPS:
        raise FormatError(f"{path}: needs exactly 64 round trips")
    total = summarize(durations)
    received = header["direct"]
    # Each validated direct delivery completes one queued/blocked receive and
    # writes the 5-qword metadata once; each receive pre-zeroed the same buffer.
    zero_writes = received
    delivery_writes = received
    payload_words = received
    guest_client = EXPECTED_ROUNDTRIPS * CLIENT_ROW_BYTES
    guest_service = EXPECTED_ROUNDTRIPS * SERVICE_ROW_BYTES
    kernel_zero = zero_writes * KERNEL_ZERO_WRITE_BYTES
    kernel_delivery = delivery_writes * KERNEL_DELIVERY_WRITE_BYTES
    kernel_payload = payload_words * FRAME_RAX_PAYLOAD_BYTES
    total_bytes = guest_client + guest_service + kernel_zero + kernel_delivery + kernel_payload
    bytes_per_roundtrip = total_bytes / EXPECTED_ROUNDTRIPS
    hz = header["hz"]
    user_total_ns = total["total"] * 1_000_000_000 // hz
    return {
        "path": path,
        "method": METHOD,
        "hz": hz,
        "client": header["client"],
        "service": header["service"],
        "roundtrips": EXPECTED_ROUNDTRIPS,
        "samples": durations,
        "user_total": total,
        "throughput": {
            "roundtrips_per_mcycle": EXPECTED_ROUNDTRIPS * 1_000_000.0 / total["total"],
            "user_total_ns": user_total_ns,
            "user_total_roundtrips_per_second": (
                EXPECTED_ROUNDTRIPS * hz / total["total"]),
            "cycles_per_roundtrip": total["total"] / EXPECTED_ROUNDTRIPS,
        },
        "switches": {
            "direct_deliveries": header["direct"],
            "queued_deliveries": header["queued"],
            "blocking_receives": header["blocks"],
            "messages_received": received,
            "deliveries_per_roundtrip": received / EXPECTED_ROUNDTRIPS,
            "blocks_per_roundtrip": header["blocks"] / EXPECTED_ROUNDTRIPS,
            "note": ("validated path counts from the S7IPC header; a blocked "
                     "receive completed by a direct send is one delivery and "
                     "one blocking-receive entry"),
        },
        "copied_bytes": {
            "guest_receipt_bytes": {
                "client_rows": guest_client,
                "service_rows": guest_service,
                "total": guest_client + guest_service,
            },
            "kernel_metadata_writes": {
                "recv_zero_write_bytes": kernel_zero,
                "delivery_write_bytes": kernel_delivery,
                "frame_rax_payload_bytes": kernel_payload,
                "total": kernel_zero + kernel_delivery + kernel_payload,
            },
            "total_bytes": total_bytes,
            "bytes_per_roundtrip": bytes_per_roundtrip,
            "assumption": ("derived from the validated path counts and the "
                           "frozen I1 row/out-buffer layout, not measured"),
        },
        "integrity": {
            "header": True,
            "rows": EXPECTED_ROUNDTRIPS,
            "identity": True,
            "payload_sequence": True,
            "zero_capabilities": True,
            "message_ids_increasing": True,
            "timestamps_monotonic": True,
            "no_loss": True,
            "no_extra_authority": True,
        },
    }


def aggregate(runs: list[dict]) -> dict:
    if not runs:
        raise FormatError("no runs")
    p50 = [run["user_total"]["p50"] for run in runs]
    p99 = [run["user_total"]["p99"] for run in runs]
    medians = [run["user_total"]["median"] for run in runs]
    throughput = [run["throughput"]["roundtrips_per_mcycle"] for run in runs]
    cycles_per = [run["throughput"]["cycles_per_roundtrip"] for run in runs]
    return {
        "runs": len(runs),
        "user_total": {
            "p50": p50,
            "p99": p99,
            "median": medians,
            "p50_median": statistics.median(p50),
            "p50_min": min(p50),
            "p50_max": max(p50),
            "p99_median": statistics.median(p99),
            "p99_min": min(p99),
            "p99_max": max(p99),
            "run_median_min": min(medians),
            "run_median_max": max(medians),
        },
        "throughput": {
            "roundtrips_per_mcycle": throughput,
            "roundtrips_per_mcycle_median": statistics.median(throughput),
            "cycles_per_roundtrip": cycles_per,
            "cycles_per_roundtrip_median": statistics.median(cycles_per),
        },
        "copied_bytes_per_roundtrip": runs[0]["copied_bytes"]["bytes_per_roundtrip"],
        "switches_per_roundtrip": {
            "deliveries": runs[0]["switches"]["deliveries_per_roundtrip"],
            "blocks": runs[0]["switches"]["blocks_per_roundtrip"],
        },
        "note": ("per-run statistics only; raw samples from different rounds "
                 "are never merged into one distribution"),
    }


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path)
    parser.add_argument("--json", type=Path, help="write JSON here instead of stdout")
    args = parser.parse_args(argv)
    try:
        runs = [parse_log(path.read_text(encoding="utf-8", errors="strict"), str(path))
                for path in args.logs]
        report = {
            "schema": 1,
            "kind": "ipc-perf-decomposition",
            "method": METHOD,
            "runs": runs,
            "aggregate": aggregate(runs),
            "thresholds": {"status": "unfrozen", "note": THRESHOLD_NOTE},
            "limitations": list(LIMITATIONS),
        }
    except (OSError, UnicodeError, FormatError) as error:
        print(f"ipc_perf_analyze: {error}", file=sys.stderr)
        return 2
    text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.json:
        args.json.write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
