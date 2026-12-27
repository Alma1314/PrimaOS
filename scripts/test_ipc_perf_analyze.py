#!/usr/bin/env python3
"""Exercise I1 IPC performance decomposition without QEMU."""
import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
import ipc_perf_analyze
import bench_stats

HEADER = (
    "S7IPC|samples=64;hz=1000000000;boundary=user-wrapper;client=8589934594;"
    "service=4294967297;direct=128;queued=0;blocks=128;verified=1"
)


def rows(duration_base: int = 12, begin_base: int = 1) -> list[str]:
    lines = []
    for i in range(64):
        begin = begin_base + i * 1000
        end = begin + duration_base + i
        lines.append(
            f"S7ITIME|{i};{begin};{end};{65600 - i};0;0;0;4294967297;"
            f"{2 * i + 2};{64 - i};0;0;0;8589934594;{2 * i + 1}")
    return lines


def ipc_log(duration_base: int = 12, begin_base: int = 1) -> str:
    return HEADER + "\n" + "\n".join(rows(duration_base, begin_base)) + "\n"


def row_values(text: str, index: int = 0) -> list[str]:
    line = [l for l in text.splitlines() if l.startswith("S7ITIME|")][index]
    return line[len("S7ITIME|"):].split(";")


def replace_row(text: str, index: int, values: list[str]) -> str:
    lines = text.splitlines()
    rows_seen = 0
    for pos, line in enumerate(lines):
        if line.startswith("S7ITIME|"):
            if rows_seen == index:
                lines[pos] = "S7ITIME|" + ";".join(values)
                break
            rows_seen += 1
    return "\n".join(lines) + "\n"


class IpcDecompTests(unittest.TestCase):
    def write(self, name: str, text: str) -> str:
        scratch = tempfile.TemporaryDirectory(prefix="prima-ipc-perf-")
        self.addCleanup(scratch.cleanup)
        path = Path(scratch.name) / name
        path.write_text(text, encoding="utf-8")
        return str(path)

    def test_valid_log_recomputes_quantiles_throughput_bytes_and_switches(self):
        run = ipc_perf_analyze.parse_log(ipc_log(), "good.log")
        self.assertEqual(run["roundtrips"], 64)
        total = run["user_total"]
        self.assertEqual((total["p50"], total["p99"]), (43, 75))
        self.assertEqual(total["median"], 43.5)
        self.assertEqual((total["min"], total["max"]), (12, 75))
        self.assertEqual(total["count"], 64)
        self.assertEqual(total["total"], sum(range(12, 76)))
        # Cross-check against the generic aggregator on the same log.
        parsed = bench_stats.parse_log(ipc_log(), "good.log")
        self.assertEqual(parsed.metrics["user_total"]["p50"], total["p50"])
        self.assertEqual(parsed.metrics["user_total"]["p99"], total["p99"])
        self.assertEqual(run["throughput"]["cycles_per_roundtrip"],
                         total["total"] / 64)
        self.assertAlmostEqual(run["throughput"]["roundtrips_per_mcycle"],
                               64 * 1_000_000.0 / total["total"])
        self.assertEqual(run["throughput"]["user_total_ns"],
                         total["total"])
        self.assertEqual(run["switches"]["direct_deliveries"], 128)
        self.assertEqual(run["switches"]["queued_deliveries"], 0)
        self.assertEqual(run["switches"]["blocking_receives"], 128)
        self.assertEqual(run["switches"]["deliveries_per_roundtrip"], 2.0)
        self.assertEqual(run["switches"]["blocks_per_roundtrip"], 2.0)
        copied = run["copied_bytes"]
        self.assertEqual(copied["guest_receipt_bytes"],
                         {"client_rows": 4096, "service_rows": 3072, "total": 7168})
        self.assertEqual(copied["kernel_metadata_writes"],
                         {"recv_zero_write_bytes": 5120,
                          "delivery_write_bytes": 5120,
                          "frame_rax_payload_bytes": 1024, "total": 11264})
        self.assertEqual(copied["total_bytes"], 18432)
        self.assertEqual(copied["bytes_per_roundtrip"], 288.0)
        integrity = dict(run["integrity"])
        rows_count = integrity.pop("rows")
        self.assertEqual(rows_count, 64)
        self.assertTrue(all(integrity.values()))

    def test_rejects_corrupted_lossy_or_overprivileged_logs(self):
        good = ipc_log()
        values = row_values(good, 0)
        mutations = [
            good.replace(HEADER + "\n", ""),
            good + HEADER + "\n",
            good.replace("hz=1000000000", "hz=0"),
            good.replace("client=8589934594", "client=8589934595"),
            good.replace("client=8589934594", "client=2"),
            good.replace("service=4294967297", "service=4294967298"),
            good.replace("service=4294967297", "service=1"),
            good.replace("direct=128", "direct=127"),
            good.replace("queued=0", "queued=1"),
            good.replace("blocks=128", "blocks=127"),
            good.replace("verified=1", "verified=0"),
            good.replace("samples=64", "samples=63"),
            good.replace(HEADER, HEADER.replace("boundary=user-wrapper", "boundary=pre-iret")),
            good.replace(rows()[1] + "\n", ""),
            good + rows()[0] + "\n",
            good.replace(rows()[0], rows()[0].replace("S7ITIME|0;", "S7ITIME|1;", 1)),
            good.replace(rows()[0], rows()[0] + ";0"),
            good + "PRIMA|event=panic|status=error\n",
            good.replace("S7IPC|", "S7NATIVE|"),
        ]
        for field, value in [
            (0, "1"), (1, "0"), (2, "0"), (3, "65537"), (4, "1"), (5, "1"),
            (6, "1"), (7, "8589934593"), (8, "1"), (8, "4294967296"),
            (9, "63"), (10, "1"), (11, "1"), (12, "1"), (13, "4294967298"),
            (14, "0"), (14, "bad"),
        ]:
            bad = list(values)
            bad[field] = value
            mutations.append(replace_row(good, 0, bad))
        # A second row with a non-advancing timestamp is rejected too.
        mutated = list(row_values(good, 1))
        mutated[1] = "1"
        mutations.append(replace_row(good, 1, mutated))
        for index, text in enumerate(mutations):
            with self.assertRaises(ipc_perf_analyze.FormatError, msg=f"mutation {index}"):
                ipc_perf_analyze.parse_log(text, f"bad-{index}.log")

    def test_aggregate_reports_per_run_quantiles_without_merging_samples(self):
        first = ipc_perf_analyze.parse_log(ipc_log(12), "a.log")
        second = ipc_perf_analyze.parse_log(ipc_log(20, begin_base=50), "b.log")
        summary = ipc_perf_analyze.aggregate([first, second])
        self.assertEqual(summary["runs"], 2)
        self.assertEqual(summary["user_total"]["p50"], [43, 51])
        self.assertEqual(summary["user_total"]["p99"], [75, 83])
        self.assertEqual(summary["user_total"]["p50_median"], 47)
        self.assertEqual(summary["user_total"]["p99_median"], 79)
        self.assertEqual(summary["user_total"]["run_median_min"], 43.5)
        self.assertEqual(summary["user_total"]["run_median_max"], 51.5)
        self.assertNotIn("samples", summary["user_total"])
        self.assertEqual(summary["copied_bytes_per_roundtrip"], 288.0)
        self.assertEqual(summary["switches_per_roundtrip"],
                         {"deliveries": 2.0, "blocks": 2.0})

    def test_cli_writes_json_and_fails_closed_with_unfrozen_thresholds(self):
        first = self.write("a.log", ipc_log())
        second = self.write("b.log", ipc_log(20, begin_base=50))
        output = Path(self.write("out.json", "{}"))
        self.assertEqual(ipc_perf_analyze.main(
            [first, second, "--json", str(output)]), 0)
        report = json.loads(output.read_text(encoding="utf-8"))
        self.assertEqual(report["kind"], "ipc-perf-decomposition")
        self.assertEqual(report["method"], "i1-v0.2")
        self.assertEqual(report["thresholds"]["status"], "unfrozen")
        self.assertTrue(report["limitations"])
        self.assertEqual(report["aggregate"]["runs"], 2)
        bad = self.write("bad.log", "no benchmark here\n")
        buffer = io.StringIO()
        with contextlib.redirect_stderr(buffer):
            self.assertEqual(ipc_perf_analyze.main([bad]), 2)
        self.assertIn("ipc_perf_analyze:", buffer.getvalue())
        self.assertEqual(ipc_perf_analyze.main(["/tmp/definitely-missing-i1.log"]), 2)


if __name__ == "__main__":
    unittest.main()
