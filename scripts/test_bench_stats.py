#!/usr/bin/env python3
"""Exercise archived benchmark aggregation without QEMU."""
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
import bench_stats


def native_log(base: int) -> str:
    lines = ["S7NATIVE|samples=128;hz=1000;boundary=user-wrapper;number=7;task=2;gate=0;verified=1"]
    lines += [f"S7NTIME|{i};{base};{base + 10 + i};2" for i in range(128)]
    return "\n".join(lines) + "\n"


def ipc_log() -> str:
    lines = ["S7IPC|samples=64;hz=1000;boundary=user-wrapper;client=2;service=1;direct=128;queued=0;blocks=128;verified=1"]
    lines += [
        f"S7ITIME|{i};1000;1010;65599;0;0;0;8589934594;4;63;0;0;0;8589934593;3"
        for i in range(64)
    ]
    return "\n".join(lines) + "\n"


def cow_log() -> str:
    lines = ["S7COW|samples=64;hz=1000;boundary=user-store;task=2;faults=64;observer=checked;verified=1"]
    lines += [f"S7CTIME|{i};1000;1010;65536;0x10;7;4096;8192" for i in range(64)]
    return "\n".join(lines) + "\n"


def libos_log() -> str:
    lines = ["S7LIBOS|samples=64;operation=read;fd=3;bytes=17;boundary=user-wrapper;verified=1"]
    lines += [f"S7LTIME|{i};1000;1010;17;00;0xa5;0xa5" for i in range(64)]
    return "\n".join(lines) + "\n"


def gate_log() -> str:
    lines = [
        "S7HISTORY|deliveries=128;audit_roots=128;dedicated_slots_saved=128",
        "S7BENCH|samples=128;hz=1000;boundary=user-wrapper;verified=1",
    ]
    lines += [f"S7TIME|{i};1000;1001;1002;1003;1004;1005;1010" for i in range(128)]
    return "\n".join(lines) + "\n"


class StatsTests(unittest.TestCase):
    def write(self, name: str, text: str) -> str:
        scratch = tempfile.TemporaryDirectory(prefix="prima-bench-test-")
        self.addCleanup(scratch.cleanup)
        path = Path(scratch.name) / name
        path.write_text(text, encoding="utf-8")
        return str(path)

    def parse(self, name: str, text: str):
        return bench_stats.parse_log(text, self.write(name, text))

    def test_nearest_rank_matches_contract_positions(self):
        values = list(range(1, 129))
        self.assertEqual(bench_stats.nearest_rank(values, 50), 64)
        self.assertEqual(bench_stats.nearest_rank(values, 99), 127)
        self.assertEqual(bench_stats.nearest_rank(list(range(1, 65)), 50), 32)
        self.assertEqual(bench_stats.nearest_rank(list(range(1, 65)), 99), 64)

    def test_each_benchmark_parses_its_user_total(self):
        for name, text, kind, low, high in [
            ("n1.log", native_log(1000), "native", 10 + 63, 10 + 126),
            ("i1.log", ipc_log(), "ipc", 10, 10),
            ("c1.log", cow_log(), "cow", 10, 10),
            ("l1.log", libos_log(), "libos", 10, 10),
        ]:
            run = self.parse(name, text)
            self.assertEqual(run.kind, kind)
            self.assertEqual(run.metrics["user_total"]["p50"], low)
            self.assertEqual(run.hz, 1000 if kind != "libos" else None)
            self.assertEqual(run.metrics["user_total"]["p99"], high)

    def test_gate_segments_and_phases_are_separate(self):
        run = self.parse("g5.log", gate_log())
        self.assertEqual(run.kind, "gate")
        self.assertEqual(run.metrics["user_entry"]["p50"], 1)
        for index in range(4):
            self.assertEqual(run.metrics[f"kernel_{index}"]["p50"], 1)
        self.assertEqual(run.metrics["user_return"]["p50"], 5)
        self.assertEqual(run.metrics["user_total"]["p50"], 10)
        self.assertEqual(run.metrics["kernel_total"]["p50"], 4)

    def test_cross_run_aggregation_uses_run_statistics(self):
        first = self.parse("a.log", native_log(1000))
        second = self.parse("b.log", native_log(2000))
        summary = bench_stats.aggregate([first, second])["user_total"]
        self.assertEqual(summary["runs"], 2)
        self.assertEqual(summary["p50_median"], 73)
        self.assertEqual(summary["p50_min"], 73)
        self.assertEqual(summary["p50_max"], 73)

    def test_rejects_wrong_sample_count_and_index(self):
        short = "\n".join(native_log(1).splitlines()[:-1]) + "\n"
        with self.assertRaises(bench_stats.FormatError):
            bench_stats.parse_log(short, "short.log")
        broken = native_log(1).replace("S7NTIME|7;", "S7NTIME|6;")
        with self.assertRaises(bench_stats.FormatError):
            bench_stats.parse_log(broken, "index.log")

    def test_rejects_unordered_or_nonadvancing_time(self):
        broken = native_log(1).replace("S7NTIME|0;1;11;2", "S7NTIME|0;11;11;2")
        with self.assertRaises(bench_stats.FormatError):
            bench_stats.parse_log(broken, "time.log")
        gate = gate_log().replace(
            "S7TIME|0;1000;1001;1002;1003;1004;1005;1010",
            "S7TIME|0;1000;1001;1002;1003;1004;999;1010",
        )
        with self.assertRaises(bench_stats.FormatError):
            bench_stats.parse_log(gate, "gate.log")

    def test_decodes_libos_hex_stdout_and_clock(self):
        payload = "\n".join(
            ["S7LIBOS|samples=64;operation=read;fd=3;bytes=17;boundary=user-wrapper;verified=1"]
            + [f"S7LTIME|{i};1000;1010;17;68656c6c6f;165;165" for i in range(64)]
        ) + "\n"
        encoded = payload.encode().hex()
        log = (
            "S7CLOCK|hz=2000000000;source=pit-tsc;verified=1\n"
            f"S6WRITE|fd=1;hex={encoded}\n"
            "S6EXIT|case=L1;status=0;requests=133;unsupported=0\n"
        )
        run = self.parse("l1.log", log)
        self.assertEqual(run.kind, "libos")
        self.assertEqual(run.samples, 64)
        self.assertEqual(run.hz, 2_000_000_000)
        self.assertEqual(run.metrics["user_total"]["p50"], 10)

    def test_rejects_bad_hex_write(self):
        with self.assertRaises(bench_stats.FormatError):
            bench_stats.parse_log("S6WRITE|fd=1;hex=zz\n", "bad.log")

    def test_rejects_mixed_kinds(self):
        mixed = native_log(1) + ipc_log()
        with self.assertRaises(bench_stats.FormatError):
            bench_stats.parse_log(mixed, "mixed.log")

    def test_cli_writes_json_and_fails_on_bad_input(self):
        good = self.write("good.log", native_log(1000))
        output = Path(self.write("out.json", "{}"))
        self.assertEqual(bench_stats.main([good, "--json", str(output)]), 0)
        self.assertIn('"p50": 73', output.read_text(encoding="utf-8"))
        bad = self.write("bad.log", "no samples\n")
        self.assertEqual(bench_stats.main([bad]), 2)

    def test_limits_compare_worst_run_and_fail_closed(self):
        good = self.write("good.log", native_log(1000))
        output = Path(self.write("gate.json", "{}"))
        passing = self.write("pass.json", json.dumps({
            "schema": 1,
            "kind": "native",
            "metrics": {"user_total": {"p50_max": 80, "p99_max": 140}},
        }))
        self.assertEqual(
            bench_stats.main([good, "--limits", passing, "--json", str(output)]), 0)
        report = json.loads(output.read_text(encoding="utf-8"))
        self.assertTrue(report["gate"]["passed"])

        failing = self.write("fail.json", json.dumps({
            "schema": 1,
            "kind": "native",
            "metrics": {"user_total": {"p50_max": 72}},
        }))
        self.assertEqual(bench_stats.main([good, "--limits", failing]), 1)

        unknown = self.write("unknown.json", json.dumps({
            "schema": 1,
            "kind": "native",
            "metrics": {"not_a_metric": {"p50_max": 1}},
        }))
        self.assertEqual(bench_stats.main([good, "--limits", unknown]), 2)

        bad_key = self.write("bad-key.json", json.dumps({
            "schema": 1,
            "kind": "native",
            "metrics": {"user_total": {"p95_max": 1}},
        }))
        self.assertEqual(bench_stats.main([good, "--limits", bad_key]), 2)

        wrong_kind = self.write("wrong-kind.json", json.dumps({
            "schema": 1,
            "kind": "cow",
            "metrics": {"user_total": {"p50_max": 1}},
        }))
        self.assertEqual(bench_stats.main([good, "--limits", wrong_kind]), 2)


if __name__ == "__main__":
    unittest.main()
