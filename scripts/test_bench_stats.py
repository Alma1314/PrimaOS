#!/usr/bin/env python3
"""Exercise archived benchmark aggregation without QEMU."""
import contextlib
import fcntl
import io
import json
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
import bench_stats
import bench_baseline


def native_log(base: int, hz: int = 1000, extra: int = 0) -> str:
    lines = [f"S7NATIVE|samples=128;hz={hz};boundary=user-wrapper;number=7;task=2;gate=0;verified=1"]
    lines += [f"S7NTIME|{i};{base};{base + 10 + i + extra};2" for i in range(128)]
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


def full_diag(**overrides: int) -> dict[str, int]:
    values = {name: 0 for name in bench_stats.SMPD_FIELDS}
    values.update(lock_spins=11, lock_wait_tsc=120, tlb_service_tsc=30,
                  tlb_wait_tsc=80, tlb_wait_max=40, tlb_serial_tsc=15,
                  activation_wait_tsc=10, activation_wait_max=5, activation_waits=2,
                  reclaim_tsc=7, reclaimed=4, wake_issued=20, wake_matched=18,
                  wake_latency_tsc=90, wake_latency_max=25)
    values.update(overrides)
    return values


def full_tasks() -> list[dict[str, int]]:
    return [
        {"task": 1, "resumes": 8, "active_tsc": 300, "wake_tsc": 40, "wake_max": 12},
        {"task": 2, "resumes": 6, "active_tsc": 220, "wake_tsc": 35, "wake_max": 11},
    ]


def full_gap() -> dict[str, int]:
    return {"resume_gap_max": 150, "resume_gap_cpu": 1,
            "window_tsc": 900, "resumes_total": 14}


def smp_curve_log(cpus: int, cycles: int, *, wakes: int | None = None,
                  diag: dict[str, int] | None = None,
                  tasks: list[dict[str, int]] | None = None,
                  gap: dict[str, int] | None = None,
                  activations: int = 3, retired: int = 8) -> str:
    if wakes is None:
        wakes = 0 if cpus == 1 else 60
    remote = cpus - 1
    batches = 220 if cpus > 1 else 0
    targets = min(batches * 2, batches * remote) if cpus > 1 else 0
    runtime = (
        f"SMP|runtime=cpus={cpus};online={(1 << cpus) - 1};r0=50;r1={20 if cpus > 1 else 0};"
        f"r2={10 if cpus > 2 else 0};r3={10 if cpus > 2 else 0};shootdowns={batches};"
        f"targets={targets};confirmed={batches};activations={activations};retired={retired};"
        f"forks=16;execs=16;"
        f"wakes={wakes};metered=9;timers=9;charged=60000000;throttles=1;parked=1;restored=1;owners=1"
    )
    lines = [
        "boot|event=boot_complete|status=ok",
        "SMPS|workers=4;rounds=4;ok=1;cycles=" + str(cycles),
        runtime,
    ]
    if diag is not None:
        lines.append("SMPW|replaced=1;inverted=0;pending=1;forgotten=0;waiting=0")
        lines.append("SMPQ|ticks=0;t0=0;t1=40000000;t2=20000000" +
                     "".join(f";t{i}=0" for i in range(3, 27)))
        lines.append("SMPD|" + ";".join(f"{key}={value}" for key, value in diag.items()))
        for entry in (full_tasks() if tasks is None else tasks):
            lines.append("SMPT|" + ";".join(
                f"{key}={entry[key]}" for key in bench_stats.SMPT_FIELDS))
        gap_entry = full_gap() if gap is None else gap
        if gap_entry:
            lines.append("SMPG|" + ";".join(
                f"{key}={gap_entry[key]}" for key in bench_stats.SMPG_FIELDS))
    return "\n".join(lines) + "\n"


def write_smp_curve(directory: Path, cpus: int, run: int, text: str) -> Path:
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / f"SMPSCURVE-{cpus}-{run}.log"
    path.write_text(text, encoding="utf-8")
    return path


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

    def test_rejects_wrong_image_or_relabelled_headers(self):
        good = {
            "n1": native_log(1000),
            "i1": ipc_log(),
            "c1": cow_log(),
            "l1": libos_log(),
            "g5": gate_log(),
        }
        for text in good.values():
            self.parse("good.log", text)
        mutations = [
            native_log(1000).replace("number=7", "number=8"),
            native_log(1000).replace("boundary=user-wrapper", "boundary=user-store"),
            native_log(1000).replace("verified=1", "verified=0"),
            native_log(1000).replace("hz=1000", "hz=0"),
            native_log(1000) + native_log(1000).splitlines()[0] + "\n",
            ipc_log().replace("client=2", "client=0"),
            ipc_log().replace("direct=128", "direct=64"),
            cow_log().replace("observer=checked", "observer=missing"),
            cow_log().replace("faults=64", "faults=63"),
            libos_log().replace("bytes=17", "bytes=16"),
            libos_log().replace("operation=read", "operation=write"),
            gate_log().replace("boundary=user-wrapper", "boundary=pre-iret"),
            gate_log().replace("verified=1", "verified=1;extra=1"),
            native_log(1000) + ipc_log(),
        ]
        for index, text in enumerate(mutations):
            with self.assertRaises(bench_stats.FormatError, msg=f"accepted mutation {index}"):
                bench_stats.parse_log(text, f"bad-{index}.log")

    def test_cli_rejects_mixing_samples_from_another_image(self):
        native = self.write("n1.log", native_log(1000))
        other = self.write("i1.log", ipc_log())
        self.assertEqual(bench_stats.main([native, other]), 2)
        mislabeled = self.write("relabelled.log", native_log(1000).replace("number=7", "number=8"))
        self.assertEqual(bench_stats.main([native, mislabeled]), 2)

    def test_smp_curve_parses_witness_and_summarizes_ratio(self):
        with tempfile.TemporaryDirectory(prefix="prima-smp-curve-") as name:
            root = Path(name)
            write_smp_curve(root, 1, 1, smp_curve_log(1, 1000))
            write_smp_curve(root, 1, 2, smp_curve_log(1, 1200))
            write_smp_curve(root, 2, 1, smp_curve_log(2, 900))
            write_smp_curve(root, 4, 1, smp_curve_log(4, 1360))
            output = Path(self.write("curve.json", "{}"))
            self.assertEqual(bench_stats.main(["--smp-curve", str(root),
                                               "--json", str(output)]), 0)
            report = json.loads(output.read_text(encoding="utf-8"))
            one = report["smp_curve"]["1"]
            self.assertEqual((one["runs"], one["min"], one["max"], one["median"]),
                             (2, 1000, 1200, 1100))
            four = report["smp_curve"]["4"]
            self.assertAlmostEqual(four["median_over_1vcpu"], 1360 / 1100)
            self.assertAlmostEqual(four["median_delta_percent"], 100 * (1360 - 1100) / 1100)
            self.assertEqual(four["cycles"], [1360])
            self.assertEqual(four["samples"], [1360])
            self.assertIsNone(one["diag"])
            self.assertIsNone(one["breakdown"])
            self.assertIsNone(one["tsc_over_cycles"])
            self.assertIsNone(one["tasks"])
            self.assertIsNone(one["gap"])
            self.assertAlmostEqual(four["speedup_over_1vcpu"], 1100 / 1360)
            self.assertAlmostEqual(
                four["throughput"]["cycles_per_work_unit_median"], 1360 / 16)
            self.assertEqual(four["throughput"]["work_units"], [16])
            self.assertEqual(len(one["rounds"]), 2)
            self.assertIn("unattributed", four)
            self.assertIn("attribution_note", report)
            entry = next(run for run in report["runs"] if run["cpus"] == 4)
            self.assertEqual(entry["runtime"]["confirmed"], entry["runtime"]["shootdowns"])

    def test_smp_curve_summarizes_diag_breakdown_per_round(self):
        with tempfile.TemporaryDirectory(prefix="prima-smp-curve-diag-") as name:
            root = Path(name)
            write_smp_curve(root, 1, 1, smp_curve_log(
                1, 1000, diag=full_diag(), activations=5, retired=12))
            write_smp_curve(root, 4, 1, smp_curve_log(
                4, 1360, diag=full_diag(lock_spins=7, tlb_wait_tsc=900),
                activations=5, retired=12))
            write_smp_curve(root, 4, 2, smp_curve_log(
                4, 1700, diag=full_diag(lock_spins=9, tlb_wait_tsc=1000),
                activations=6, retired=14))
            output = Path(self.write("diag.json", "{}"))
            self.assertEqual(bench_stats.main(["--smp-curve", str(root),
                                               "--json", str(output)]), 0)
            report = json.loads(output.read_text(encoding="utf-8"))
            four = report["smp_curve"]["4"]
            self.assertEqual(four["cycles"], [1360, 1700])
            self.assertEqual(four["rounds"][0]["slot_charge_ns"]["t1"], 40000000)
            self.assertEqual(four["rounds"][0]["smp_balance"]["replaced"], 1)
            self.assertEqual(four["diag"]["lock_spins"], [7, 9])
            self.assertEqual(four["breakdown"]["shared_lock_wait"]["lock_wait_tsc"],
                             [120, 120])
            self.assertEqual(four["breakdown"]["cross_cpu_wake"]["wake_issued"],
                             [20, 20])
            self.assertEqual(four["breakdown"]["tlb_shootdown_wait"]["activations"],
                             [5, 6])
            self.assertEqual(four["breakdown"]["tlb_shootdown_wait"]["retired"],
                             [12, 14])
            self.assertEqual(four["breakdown"]["frame_reclaim"]["reclaim_tsc"], [7, 7])
            self.assertEqual(four["runtime"]["activations"], [5, 6])
            self.assertAlmostEqual(four["tsc_over_cycles"]["tlb_wait_tsc"][0],
                                   900 / 1360)
            self.assertAlmostEqual(four["tsc_over_cycles"]["tlb_wait_tsc"][1],
                                   1000 / 1700)
            self.assertEqual([round_entry["path"] for round_entry in four["rounds"]],
                             [str(root / "SMPSCURVE-4-1.log"),
                              str(root / "SMPSCURVE-4-2.log")])
            self.assertEqual(four["tasks"]["1"]["resumes"], [8, 8])
            self.assertEqual(four["tasks"]["2"]["active_tsc"], [220, 220])
            self.assertEqual(four["gap"]["resume_gap_max"], [150, 150])
            self.assertEqual(four["gap"]["resume_gap_cpu"], [1, 1])
            self.assertEqual(four["rounds"][0]["task_diag"][0]["task"], 1)
            self.assertEqual(four["rounds"][0]["gap_diag"]["resumes_total"], 14)
            self.assertIn("not subtracted", four["unattributed"])

    def test_smp_curve_rejects_bad_or_mislabeled_witnesses(self):
        with tempfile.TemporaryDirectory(prefix="prima-smp-curve-bad-") as name:
            root = Path(name)
            cases = [
                ("SMPSCURVE-1-1.log", smp_curve_log(1, 1000).replace(
                    "SMPS|workers=4;rounds=4;ok=1;cycles=1000\n", "")),
                ("SMPSCURVE-1-2.log", smp_curve_log(1, 1000) + "SMPS|workers=4;rounds=4;ok=1;cycles=9\n"),
                ("SMPSCURVE-2-1.log", smp_curve_log(2, 1000).replace("ok=1", "ok=0")),
                ("SMPSCURVE-2-2.log", smp_curve_log(2, 1000).replace("cycles=1000", "cycles=0")),
                ("SMPSCURVE-2-3.log", smp_curve_log(2, 1000).replace("confirmed=220", "confirmed=219")),
                ("SMPSCURVE-2-4.log", smp_curve_log(2, 1000).replace("owners=1", "owners=0")),
                ("SMPSCURVE-2-5.log", smp_curve_log(2, 1000).replace("wakes=60", "wakes=0")),
                ("SMPSCURVE-2-6.log", smp_curve_log(2, 1000).replace("forks=16", "forks=15")),
                ("SMPSCURVE-4-1.log", smp_curve_log(2, 1000)),
                ("SMPSCURVE-1-3.log", smp_curve_log(1, 1000).replace("online=1", "online=3")),
                ("SMPSCURVE-2-7.log", smp_curve_log(2, 1000).replace(";retired=8", "")),
                ("SMPSCURVE-2-8.log", smp_curve_log(2, 1000, diag={
                    k: v for k, v in full_diag().items() if k != "wake_latency_max"})),
                ("SMPSCURVE-4-25.log", smp_curve_log(4, 1000, diag=full_diag()).replace(
                    "replaced=1", "replaced=0")),
                ("SMPSCURVE-4-26.log", smp_curve_log(4, 1000, diag=full_diag()).replace(
                    "forgotten=0", "forgotten=1")),
                ("SMPSCURVE-4-23.log", smp_curve_log(4, 1000, diag=full_diag()).replace(
                    "t1=40000000", "t1=40000001")),
                ("SMPSCURVE-4-24.log", smp_curve_log(4, 1000, diag=full_diag()).replace(
                    "t26=0", "t25=0")),
                ("SMPSCURVE-4-20.log", smp_curve_log(4, 1000, diag=full_diag(
                    wake_latency_max=18446744073709538386))),
                ("SMPSCURVE-4-21.log", smp_curve_log(4, 1000, diag=full_diag(
                    wake_matched=21))),
                ("SMPSCURVE-4-22.log", smp_curve_log(4, 1000, diag=full_diag()).replace(
                    "wake_max=12", "wake_max=99")),
                ("SMPSCURVE-2-9.log", smp_curve_log(2, 1000, diag=full_diag(extra=1))),
                ("SMPSCURVE-2-10.log", smp_curve_log(2, 1000, diag=full_diag()).replace(
                    "SMPD|", "SMPD|lock_spins=1;")),
                ("SMPSCURVE-2-11.log", smp_curve_log(2, 1000, diag=full_diag(), tasks=[])),
                ("SMPSCURVE-2-12.log", smp_curve_log(2, 1000, diag=full_diag(), gap={})),
                ("SMPSCURVE-2-13.log", smp_curve_log(2, 1000)
                 + "SMPT|task=1;resumes=1;active_tsc=0;wake_tsc=0;wake_max=0\n"),
                ("SMPSCURVE-2-14.log", smp_curve_log(2, 1000)
                 + "SMPG|resume_gap_max=1;resume_gap_cpu=0;window_tsc=1;resumes_total=1\n"),
                ("SMPSCURVE-2-15.log", smp_curve_log(
                    2, 1000, diag=full_diag(), tasks=list(reversed(full_tasks())))),
                ("SMPSCURVE-2-16.log", smp_curve_log(
                    2, 1000, diag=full_diag(),
                    gap=dict(full_gap(), resume_gap_cpu=4))),
                ("SMPSCURVE-2-17.log", smp_curve_log(
                    2, 1000, diag=full_diag(),
                    gap=dict(full_gap(), resumes_total=1))),
                ("SMPSCURVE-2-18.log", smp_curve_log(
                    2, 1000, diag=full_diag(),
                    tasks=[dict(full_tasks()[0], resumes=0), full_tasks()[1]])),
                ("SMPSCURVE-2-19.log", smp_curve_log(
                    2, 1000, diag=full_diag()).replace(
                        "SMPT|task=1;resumes=8;", "SMPT|task=1;resumes=8;extra=1;")),
            ]
            for filename, text in cases:
                path = root / filename
                path.write_text(text, encoding="utf-8")
                with self.assertRaises(bench_stats.FormatError, msg=filename):
                    bench_stats.parse_smp_curve_log(text, str(path))

    def test_smp_curve_rejects_mixed_clean_and_diagnostic_samples(self):
        with tempfile.TemporaryDirectory(prefix="prima-smp-curve-mixed-") as name:
            root = Path(name)
            write_smp_curve(root, 1, 1, smp_curve_log(1, 1000))
            write_smp_curve(root, 4, 1, smp_curve_log(4, 1360, diag=full_diag()))
            self.assertEqual(bench_stats.main(["--smp-curve", str(root)]), 2)

    def test_smp_curve_rejects_bad_round_numbering(self):
        with tempfile.TemporaryDirectory(prefix="prima-smp-curve-rounds-") as name:
            root = Path(name)
            write_smp_curve(root, 1, 1, smp_curve_log(1, 1000))
            write_smp_curve(root, 1, 3, smp_curve_log(1, 1200))
            self.assertEqual(bench_stats.main(["--smp-curve", str(root)]), 2)
        with tempfile.TemporaryDirectory(prefix="prima-smp-curve-zero-") as name:
            root = Path(name)
            # run=0 is the single-core stress sample, not a curve round.
            path = root / "SMPSCURVE-1-0.log"
            path.write_text(smp_curve_log(1, 1000), encoding="utf-8")
            with self.assertRaises(bench_stats.FormatError):
                bench_stats.parse_smp_curve_log(path.read_text(), str(path))
            self.assertEqual(bench_stats.main(["--smp-curve", str(root)]), 2)
        with tempfile.TemporaryDirectory(prefix="prima-smp-curve-pad-") as name:
            root = Path(name)
            for filename in ("SMPSCURVE-1-1.log", "SMPSCURVE-1-01.log"):
                (root / filename).write_text(smp_curve_log(1, 1000), encoding="utf-8")
            self.assertEqual(bench_stats.main(["--smp-curve", str(root)]), 2)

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

    def test_limits_compare_worst_run_not_the_median(self):
        fast = self.write("fast.log", native_log(1000))
        slow = self.write("slow.log", native_log(1000, extra=200))
        # Per-run p50s are 73 and 273; their median (173) would pass 200 but the
        # worst run must be used.
        median_would_pass = self.write("median.json", json.dumps({
            "schema": 1, "kind": "native",
            "metrics": {"user_total": {"p50_max": 200}},
        }))
        self.assertEqual(bench_stats.main([fast, slow, "--limits", median_would_pass]), 1)
        worst_passes = self.write("worst.json", json.dumps({
            "schema": 1, "kind": "native",
            "metrics": {"user_total": {"p50_max": 273}},
        }))
        self.assertEqual(bench_stats.main([fast, slow, "--limits", worst_passes]), 0)

    def test_ns_view_uses_each_round_hz_without_rebasing_cycles(self):
        slow = self.parse("slow.log", native_log(1000, hz=1000))
        fast = self.parse("fast.log", native_log(1000, hz=2000))
        self.assertEqual(bench_stats.ns_metrics(slow)["user_total"], {
            "hz": 1000, "p50_cycles": 73, "p99_cycles": 136,
            "p50_ns": 73_000_000, "p99_ns": 136_000_000,
        })
        self.assertEqual(bench_stats.ns_metrics(fast)["user_total"]["p50_ns"], 36_500_000)
        # Cycle statistics stay untouched and are not replaced by ns values.
        cycles = bench_stats.aggregate([slow, fast])["user_total"]
        self.assertEqual((cycles["p50_median"], cycles["p50_min"], cycles["p50_max"]),
                         (73, 73, 73))
        ns = bench_stats.aggregate_ns([slow, fast])["user_total"]
        self.assertEqual(ns["hz"], [1000, 2000])
        self.assertEqual(ns["p50_ns_median"], 54_750_000)
        self.assertEqual((ns["p50_ns_min"], ns["p50_ns_max"]), (36_500_000, 73_000_000))
        self.assertAlmostEqual(ns["p50_ns_max_over_median"], 73_000_000 / 54_750_000)

    def test_ns_view_fails_closed_without_calibration(self):
        log = self.write("no-hz.log", libos_log())
        self.assertIsNone(bench_stats.parse_log(Path(log).read_text(), log).hz)
        self.assertEqual(bench_stats.main([log, "--ns"]), 2)


class BenchBaselineTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix="prima-baseline-test-")
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)
        (self.root / ".gitignore").write_text("target/\n")
        (self.root / "rust-toolchain.toml").write_text('[toolchain]\nchannel="nightly-test"\n')
        (self.root / "source.txt").write_text("fixture")
        for args in [("init", "-q"), ("add", "."),
                     ("-c", "user.name=Baseline Test", "-c", "user.email=baseline@example.invalid",
                      "commit", "-qm", "fixture")]:
            subprocess.run(["git", "-C", str(self.root), *args], check=True)
        self.out = self.root / "target/g6-baseline/fixture"
        self.calls = 0

    def git(self, *args):
        return subprocess.check_output(["git", "-C", str(self.root), *args], text=True).strip()

    def gate_runner(self, argv, env, cwd, log, timeout):
        self.calls += 1
        Path(log).write_text("PASS fixture\n")
        self.assertIn("gate-probe", argv)
        directory = Path(cwd) / "target/prima-os"
        directory.mkdir(parents=True, exist_ok=True)
        for round_number in (1, 2):
            hz = 1000 if (self.calls + round_number) % 2 else 2000
            (directory / f"S6GATE-{round_number}.log").write_text(native_log(1000, hz=hz))
        return 0

    def test_plan_lists_five_commands_in_frozen_order(self):
        plan = bench_baseline.planned_commands(self.root, list(bench_baseline.CASES),
                                               Path("/opt/busybox"))
        self.assertEqual([item["case"] for item in plan], list(bench_baseline.CASES))
        self.assertEqual([item["env"] for item in plan[:4]],
                         [{"PRIMA_GATE_CASE": case} for case in ("N1", "I1", "G5", "C1")])
        self.assertEqual(plan[-1]["env"], {"PRIMA_LINUX_ELF": "/opt/busybox"})
        self.assertIn("libos-bench", plan[-1]["argv"])
        self.assertEqual(plan[0]["argv"][-1], "test-gate")
        self.assertEqual(plan[-1]["argv"][-1], "test-libos-bench")

    def test_archive_replay_checks_files_metrics_and_run_identity(self):
        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=2, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=self.gate_runner)
        self.assertEqual(bench_baseline.verify_archive(self.out, manifest), 6)
        for variant in ("hz", "summary", "reuse", "missing", "command"):
            data = json.loads(json.dumps(manifest))
            first, second = data["runs"]
            if variant == "hz":
                first["rounds"][0]["hz"] += 1
            elif variant == "summary":
                data["summary"]["N1"]["rounds"] += 1
            elif variant == "reuse":
                second["rounds"] = first["rounds"]
            elif variant == "missing":
                data["runs"].pop()
            else:
                first["command_log"]["sha256"] = "0" * 64
            with self.subTest(variant=variant), self.assertRaises(ValueError):
                bench_baseline.verify_archive(self.out, data)
        (self.out / manifest["runs"][0]["command_log"]["path"]).write_text("changed")
        with self.assertRaisesRegex(ValueError, "inventory"):
            bench_baseline.verify_archive(self.out, manifest)

    def test_collect_archives_rounds_and_aggregates_ns_per_hz(self):
        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=2, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=self.gate_runner)
        self.assertEqual(manifest["status"], "passed")
        self.assertEqual(self.calls, 2)
        self.assertEqual(manifest["config"]["runs"], 2)
        self.assertEqual(manifest["config"]["vcp_us"], 1)
        self.assertEqual(manifest["source"]["revision"], self.git("rev-parse", "HEAD"))
        self.assertTrue(manifest["qualification"]["checkout_clean"])
        self.assertFalse(manifest["qualification"]["runner_clean_claimed"])
        rounds = [item for run in manifest["runs"] for item in run["rounds"]]
        self.assertEqual(len(rounds), 4)
        self.assertEqual({item["hz"] for item in rounds}, {1000, 2000})
        for item in rounds:
            self.assertEqual(item["cycles"]["user_total"]["p50"], 73)
            self.assertEqual(item["ns"]["user_total"]["hz"], item["hz"])
            self.assertEqual(item["ns"]["user_total"]["p50_ns"], 73 * 10**9 // item["hz"])
        summary = manifest["summary"]["N1"]
        self.assertEqual(summary["rounds"], 4)
        self.assertEqual(summary["aggregate"]["user_total"]["p50_median"], 73)
        self.assertEqual(summary["aggregate_ns"]["user_total"]["p50_ns_median"], 54_750_000)
        self.assertTrue(manifest["artifacts"])
        for artifact in manifest["artifacts"]:
            archived = self.out / artifact["path"]
            self.assertEqual(ci_digest(archived), artifact["sha256"])
        on_disk = json.loads((self.out / "manifest.json").read_text())
        self.assertEqual(on_disk["status"], "passed")

    def test_class_plan_uses_its_own_default_manifest_directory(self):
        buffer = io.StringIO()
        with contextlib.redirect_stdout(buffer):
            self.assertEqual(bench_baseline.main(
                ["--class", "N1", "--plan", "--label", "fixture"]), 0)
        plan = json.loads(buffer.getvalue())
        self.assertEqual(plan["cases"], ["N1"])
        self.assertEqual(plan["selection"], "class")
        self.assertTrue(plan["outdir"].endswith("/fixture/N1"))

    def test_resume_skips_passed_runs_and_preserves_failed_attempts(self):
        def fail_second(argv, env, cwd, log, timeout):
            self.calls += 1
            Path(log).write_text("attempt\n")
            if self.calls == 2:
                return 1
            directory = Path(cwd) / "target/prima-os"
            directory.mkdir(parents=True, exist_ok=True)
            for round_number in (1, 2):
                (directory / f"S6GATE-{round_number}.log").write_text(native_log(1000))
            return 0

        first = bench_baseline.collect(
            self.root, cases=["N1"], runs=2, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=fail_second)
        self.assertEqual(first["status"], "failed")
        self.assertEqual([record["status"] for record in first["runs"]], ["passed", "failed"])
        calls_before = self.calls
        resumed = bench_baseline.collect(
            self.root, cases=["N1"], runs=2, outdir=self.out, linux_elf=None,
            versions=False, label="fixture", runner=self.gate_runner, resume=True)
        self.assertEqual(self.calls - calls_before, 1)
        self.assertEqual(resumed["status"], "passed")
        self.assertEqual(resumed["resumed"], 1)
        passed = [(record["run"], record["attempt"]) for record in resumed["runs"]
                  if record["status"] == "passed"]
        self.assertEqual(sorted(passed), [(1, 1), (2, 2)])
        retry = next(record for record in resumed["runs"]
                     if record["run"] == 2 and record["status"] == "passed")
        self.assertTrue(all("-retry1" in entry["path"] for entry in retry["rounds"]))
        self.assertEqual(resumed["summary"]["N1"]["rounds"], 4)

    def test_smoke_is_ineligible_and_resume_checks_environment_and_rounds(self):
        options = dict(cases=["N1"], runs=1, outdir=self.out, linux_elf=None,
                       versions=False, runner=self.gate_runner)
        first = bench_baseline.collect(self.root, **options)
        self.assertFalse(first["qualification"]["baseline_eligible"])
        path = self.out / "manifest.json"
        path.write_text(json.dumps(dict(first, environment={"cpu_model": "other"})))
        with self.assertRaisesRegex(bench_baseline.InputError, "environment changed"):
            bench_baseline.collect(self.root, resume=True, **options)
        path.write_text(json.dumps(first))
        (self.out / first["runs"][0]["rounds"][0]["path"]).write_text(native_log(2000))
        result = bench_baseline.collect(self.root, resume=True, **options)
        self.assertEqual(result["status"], "failed")
        self.assertIn("identity mismatch", result["error"])

    def test_resume_refuses_changed_source(self):
        def always_fail(argv, env, cwd, log, timeout):
            Path(log).write_text("failed\n")
            return 1

        first = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=always_fail)
        self.assertEqual(first["status"], "failed")
        (self.root / "source.txt").write_text("changed")
        with self.assertRaisesRegex(bench_baseline.InputError, "source changed"):
            bench_baseline.collect(
                self.root, cases=["N1"], runs=1, outdir=self.out, linux_elf=None,
                versions=False, label="fixture", runner=self.gate_runner, resume=True)

    def test_source_drift_fails_closed_unless_smoke_flag_records_it(self):
        def drift(argv, env, cwd, log, timeout):
            self.calls += 1
            Path(log).write_text("pass\n")
            directory = Path(cwd) / "target/prima-os"
            directory.mkdir(parents=True, exist_ok=True)
            for round_number in (1, 2):
                (directory / f"S6GATE-{round_number}.log").write_text(native_log(1000))
            (Path(cwd) / "source.txt").write_text(f"changed {self.calls}")
            return 0

        failed = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out, linux_elf=None,
            versions=False, label="fixture", runner=drift)
        self.assertEqual(failed["status"], "failed")
        self.assertIn("source changed", failed["error"])
        self.assertEqual(failed["summary"], {})
        allowed = bench_baseline.collect(
            self.root, cases=["N1"], runs=1,
            outdir=self.root / "target/g6-baseline/fixture2", linux_elf=None,
            versions=False, label="fixture2", runner=drift, allow_source_change=True)
        self.assertEqual(allowed["status"], "passed")
        self.assertFalse(allowed["qualification"]["source_stable"])
        self.assertFalse(allowed["qualification"]["baseline_eligible"])
        self.assertIn("source_after", allowed)
        self.assertTrue(any("smoke-only" in warning for warning in allowed["warnings"]))
        self.assertEqual(allowed["summary"]["N1"]["rounds"], 2)

    def test_wait_lock_times_out_with_budget_recorded(self):
        target = self.root / "target"
        target.mkdir(exist_ok=True)
        lock = target / "prima-os-artifacts.lock"
        lock.write_bytes(b"anchor")

        def must_not_run(argv, env, cwd, log, timeout):
            raise AssertionError("a busy artifact lock must block collection")

        with lock.open("rb") as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            manifest = bench_baseline.collect(
                self.root, cases=["N1"], runs=1, outdir=self.out, linux_elf=None,
                versions=False, label="fixture", runner=must_not_run, wait_lock=0.15)
        self.assertEqual(manifest["status"], "blocked")
        self.assertEqual(manifest["lock"]["preflight"], "busy")
        self.assertGreaterEqual(manifest["lock"]["waited_seconds"], 0.14)
        self.assertEqual(manifest["runs"], [])
        self.assertEqual(lock.read_bytes(), b"anchor")

    def test_wait_lock_proceeds_after_owner_releases(self):
        target = self.root / "target"
        target.mkdir(exist_ok=True)
        lock = target / "prima-os-artifacts.lock"
        lock.write_bytes(b"anchor")
        ready = threading.Event()

        def hold_briefly():
            with lock.open("rb") as held:
                fcntl.flock(held, fcntl.LOCK_EX)
                ready.set()
                time.sleep(0.25)
                fcntl.flock(held, fcntl.LOCK_UN)

        thread = threading.Thread(target=hold_briefly)
        thread.start()
        self.assertTrue(ready.wait(2))
        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out, linux_elf=None,
            versions=False, label="fixture", runner=self.gate_runner, wait_lock=3)
        thread.join()
        self.assertEqual(manifest["status"], "passed")
        self.assertGreaterEqual(manifest["lock"]["waited_seconds"], 0.2)

    def test_missing_round_logs_fail_instead_of_reusing_stale_evidence(self):
        def silent(argv, env, cwd, log, timeout):
            Path(log).write_text("PASS without QEMU logs\n")
            return 0

        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=silent)
        self.assertEqual(manifest["status"], "failed")
        self.assertIn("did not produce", manifest["error"])
        self.assertEqual(manifest["summary"], {})

    def test_preflight_lock_conflict_blocks_without_touching_the_lock(self):
        target = self.root / "target"
        target.mkdir(exist_ok=True)
        lock = target / "prima-os-artifacts.lock"
        lock.write_bytes(b"anchor")

        def must_not_run(argv, env, cwd, log, timeout):
            raise AssertionError("a busy artifact lock must block collection")

        with lock.open("rb") as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            manifest = bench_baseline.collect(
                self.root, cases=["N1"], runs=1, outdir=self.out,
                linux_elf=None, versions=False, label="fixture", runner=must_not_run)
        self.assertEqual(manifest["status"], "blocked")
        self.assertEqual(manifest["lock"]["preflight"], "busy")
        self.assertEqual(manifest["runs"], [])
        self.assertEqual(lock.read_bytes(), b"anchor")

    def test_command_lock_error_is_recorded_and_stops_the_sequence(self):
        def busy(argv, env, cwd, log, timeout):
            Path(log).write_text(
                "ERROR workspace artifacts busy: target/prima-os-artifacts.lock cannot acquire; "
                "wait for the owning xtask to finish (do not delete the lock file)\n")
            return 1

        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=2, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=busy)
        self.assertEqual(manifest["status"], "blocked")
        self.assertEqual(len(manifest["runs"]), 1)
        self.assertEqual(manifest["runs"][0]["status"], "blocked")
        self.assertIn("do not delete", manifest["runs"][0]["command_log"]["text_tail"])
        self.assertEqual((self.root / "target/prima-os-artifacts.lock").exists(), False)

    def test_pre_existing_round_logs_are_refused_as_stale(self):
        directory = self.root / "target/prima-os"
        directory.mkdir(parents=True, exist_ok=True)
        for round_number in (1, 2):
            (directory / f"S6GATE-{round_number}.log").write_text(native_log(1000))

        def silent(argv, env, cwd, log, timeout):
            Path(log).write_text("PASS without fresh QEMU logs\n")
            return 0

        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=silent)
        self.assertEqual(manifest["status"], "failed")
        self.assertIn("stale evidence refused", manifest["error"])
        self.assertEqual(manifest["summary"], {})

    def test_collect_rejects_round_log_from_another_image(self):
        def wrong_kind(argv, env, cwd, log, timeout):
            Path(log).write_text("PASS\n")
            directory = Path(cwd) / "target/prima-os"
            directory.mkdir(parents=True, exist_ok=True)
            for round_number in (1, 2):
                (directory / f"S6GATE-{round_number}.log").write_text(cow_log())
            return 0

        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=wrong_kind)
        self.assertEqual(manifest["status"], "failed")
        self.assertIn("does not match case", manifest["error"])

    def test_summarize_rejects_archived_log_from_another_benchmark(self):
        first = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=self.gate_runner)
        record = first["runs"][0]
        archived = self.out / record["rounds"][0]["path"]
        archived.write_text(cow_log())
        forged = dict(record, rounds=[dict(record["rounds"][0], sha256=ci_digest(archived)),
                                      dict(record["rounds"][1])])
        with self.assertRaisesRegex(bench_stats.FormatError, "not native"):
            bench_baseline.summarize(self.out, "N1", [forged])

    def test_deleted_or_duplicated_round_is_rejected_on_resume(self):
        options = dict(cases=["N1"], runs=1, outdir=self.out, linux_elf=None,
                       versions=False, runner=self.gate_runner, label="fixture")
        first = bench_baseline.collect(self.root, **options)
        archived = self.out / first["runs"][0]["rounds"][0]["path"]
        saved = archived.read_bytes()
        archived.unlink()
        failed = bench_baseline.collect(self.root, resume=True, **options)
        self.assertEqual(failed["status"], "failed")
        self.assertIn("cannot recompute summary", failed["error"])
        archived.write_bytes(saved)
        manifest_path = self.out / "manifest.json"
        tampered = json.loads(manifest_path.read_text())
        tampered["runs"][0]["rounds"] = tampered["runs"][0]["rounds"][:1]
        tampered["status"] = "passed"
        manifest_path.write_text(json.dumps(tampered))
        with self.assertRaisesRegex(bench_baseline.InputError, "rounds 1 and 2"):
            bench_baseline.collect(self.root, resume=True, **options)
        tampered["runs"][0]["rounds"] = [dict(first["runs"][0]["rounds"][0], round=1),
                                         dict(first["runs"][0]["rounds"][0], round=1)]
        manifest_path.write_text(json.dumps(tampered))
        with self.assertRaisesRegex(bench_baseline.InputError, "rounds 1 and 2"):
            bench_baseline.collect(self.root, resume=True, **options)

    def test_resume_rejects_relabeled_manifest(self):
        options = dict(cases=["N1"], runs=1, outdir=self.out, linux_elf=None,
                       versions=False, runner=self.gate_runner, label="fixture")
        bench_baseline.collect(self.root, **options)
        with self.assertRaisesRegex(bench_baseline.InputError, "label differs"):
            bench_baseline.collect(self.root, resume=True, **dict(options, label="other"))

    def test_five_runs_without_versions_or_clean_runner_stay_ineligible(self):
        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=5, outdir=self.out,
            linux_elf=None, versions=False, label="fixture", runner=self.gate_runner)
        self.assertEqual(manifest["status"], "passed")
        self.assertEqual(self.calls, 5)
        self.assertFalse(manifest["qualification"]["baseline_eligible"])

    def test_require_clean_refuses_dirty_checkout_before_running(self):
        (self.root / "untracked.txt").write_text("dirty")

        def must_not_run(argv, env, cwd, log, timeout):
            raise AssertionError("dirty checkout must not start collection")

        manifest = bench_baseline.collect(
            self.root, cases=["N1"], runs=1, outdir=self.out,
            linux_elf=None, versions=False, require_clean=True,
            label="fixture", runner=must_not_run)
        self.assertEqual(manifest["status"], "failed")
        self.assertIn("clean", manifest["error"])
        self.assertEqual(manifest["runs"], [])


def ci_digest(path):
    import hashlib
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()



class LocalMatrixTests(unittest.TestCase):
    def test_placement_matches_each_guest_and_reference_in_order(self):
        def pair(pid, cores):
            return f"PRIMA_BOOT_INPUTS {pid} []\nPRIMA_G6_PLACEMENT {pid} {cores}\n"

        pair2 = pair(2, [2, 4]) + pair(3, [2, 4])
        good = pair(1, [2]) + pair2
        bench_baseline.verify_placement(good, "L1", 2)
        bench_baseline.verify_placement(pair2, "I1", 2)
        for bad in (pair2, good + pair2, good.replace("[2, 4]", "[4, 2]"),
                    good.replace("PLACEMENT 2", "PLACEMENT 1")):
            with self.assertRaises(ValueError):
                bench_baseline.verify_placement(bad, "L1", 2)

    def test_qmp_placement_requires_unique_complete_vcpu_map(self):
        from g6_placement import placement
        a = {"cpu-index": 0, "thread-id": 10}
        b = {"cpu-index": 1, "thread-id": 20}
        self.assertEqual(placement([b, a]), [(10, 2), (20, 4)])
        for bad in ([], [b], [a, a], [a, {**b, "thread-id": 10}]):
            with self.assertRaises(ValueError):
                placement(bad)

    def test_reference_requires_linux_status_and_matching_cycles(self):
        import g6_limits
        text = libos_log() + "S7LREF|status=0\n"
        log = "PASS S7LIBOS reference=linux samples=64 same_elf=1 user-total_cycles=10/10"
        g6_limits.check_reference(text, log)
        for bad in (libos_log(), text.replace("status=0", "status=1"), "S7CLOCK|hz=10\n" + text):
            with self.assertRaises(ValueError):
                g6_limits.check_reference(bad, log)
        with self.assertRaises(ValueError):
            g6_limits.check_reference(text, log.replace("10/10", "10/11"))

    def test_limits_require_all_cases_metrics_and_quantiles(self):
        import g6_limits
        data = {"summary": {case: {"aggregate": {"user_total": {"p50_max": 20, "p99_max": 30}}}
                            for case in bench_baseline.CASES}}
        limits = g6_limits.ceilings(data)
        self.assertTrue(all(item["passed"] for item in g6_limits.compare(data, limits)))
        data["summary"]["G5"]["aggregate"]["user_total"]["p99_max"] += 1
        bad = [item for item in g6_limits.compare(data, limits) if not item["passed"]]
        self.assertEqual([(item["case"], item["stat"]) for item in bad], [("G5", "p99_max")])
        for key in ("p50_max", "p99_max"):
            limits = g6_limits.ceilings(data)
            del limits["N1"]["metrics"]["user_total"][key]
            with self.assertRaises(ValueError):
                g6_limits.compare(data, limits)
        del limits["L1"]
        with self.assertRaises(ValueError):
            g6_limits.compare(data, limits)

    def test_versioned_local_candidates_detect_delayed_native_round(self):
        import g6_limits
        candidate = json.loads((bench_baseline.ROOT / "scripts/g6-candidate.json").read_text())
        self.assertEqual(candidate["status"], "candidate")
        self.assertEqual(set(candidate["limits"]), {"1", "2", "4"})
        gate_names = {"kernel_total", "user_entry", "user_return", "user_total",
                      "kernel_0", "kernel_1", "kernel_2", "kernel_3"}
        for n, limits in candidate["limits"].items():
            data = {"summary": {}}
            for case, spec in limits.items():
                self.assertEqual(set(spec["metrics"]), gate_names if case == "G5" else {"user_total"})
                data["summary"][case] = {"aggregate": spec["metrics"]}
            self.assertTrue(all(row["passed"] for row in g6_limits.compare(data, limits)))
            delay = limits["N1"]["metrics"]["user_total"]["p99_max"]
            logs = [bench_stats.parse_log(native_log(1000, extra=delay if i == 9 else 0),
                                          f"synthetic-{n}-{i}") for i in range(10)]
            data["summary"]["N1"]["aggregate"] = bench_stats.aggregate(logs)
            self.assertTrue(any(row["case"] == "N1" and row["stat"] == "p99_max" and not row["passed"]
                                for row in g6_limits.compare(data, limits)))

    def test_failed_probe_keeps_version_and_failure(self):
        import g6_limits
        def environment(pid, address, version):
            log = (f"rustup {version}\nthread 'main' ({pid}) panicked at test\n"
                   f"Operation not permitted (os error 1)\n  0:  0x{address} - frame")
            return {"environment": {"tools": {"rustup": {"exit_code": -6, "version": log}}}}

        original = environment(2, "a01", "1.29")
        normalized = g6_limits.comparable_environment(original)
        self.assertEqual(normalized, g6_limits.comparable_environment(environment(7, "b04", "1.29")))
        self.assertNotEqual(normalized, g6_limits.comparable_environment(environment(7, "b04", "1.30")))
        self.assertEqual(normalized["tools"]["rustup"]["exit_code"], -6)
        self.assertIn("0xa01", original["environment"]["tools"]["rustup"]["version"])


if __name__ == "__main__":
    unittest.main()
