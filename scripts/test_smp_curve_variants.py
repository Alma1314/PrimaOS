#!/usr/bin/env python3
"""Exercise R7 SMP curve variant archiving without QEMU."""
import contextlib
import fcntl
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
import bench_stats
import smp_curve_variants
from test_bench_stats import full_diag, smp_curve_log

TOPOLOGY = [{"cpu": index, "core": index // 2, "socket": 0, "online": True}
            for index in range(8)]
HOST = {"loadavg": "0.00 0.01 0.05 1/100 1", "cgroup": "0::/", "nproc": 8,
        "logical_cpus": TOPOLOGY, "python": "fixture"}


def digest(path: Path) -> str:
    import hashlib
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


class VariantTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix="prima-smp-variants-test-")
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)
        (self.root / ".gitignore").write_text("target/\n")
        (self.root / "rust-toolchain.toml").write_text('[toolchain]\nchannel="nightly-test"\n')
        (self.root / "source.txt").write_text("fixture")
        for args in [("init", "-q"), ("add", "."),
                     ("-c", "user.name=Variant Test", "-c", "user.email=variant@example.invalid",
                      "commit", "-qm", "fixture")]:
            subprocess.run(["git", "-C", str(self.root), *args], check=True)
        images = self.root / "target/prima-os"
        images.mkdir(parents=True)
        for name in smp_curve_variants.IMAGES:
            (images / name).write_bytes(f"fixture-{name}".encode())
        self.out = self.root / "archive/B"
        self.load_calls = []

    def fake_load(self, cpus, procs):
        self.load_calls.append((list(cpus), procs))
        records = [{"cpu": cpu, "pid": 4000 + cpu, "observed_affinity": [cpu],
                    "cgroup": "0::/"} for cpu in cpus for _ in range(procs)]
        return records, lambda: None

    def make_runner(self, variant, *, runs=5, skip=(), drop_diag=False,
                    extra_diag=False, calls=None):
        def runner(argv, env, cwd, log, timeout):
            if calls is not None:
                calls.append(list(argv))
            Path(log).write_text("PASS fixture\n")
            directory = Path(cwd) / "target/prima-os"
            for smp in smp_curve_variants.VCONFIGS:
                for run in range(1, runs + 1):
                    if (smp, run) in skip:
                        continue
                    diag = full_diag() if (variant == "D" or extra_diag) else None
                    text = smp_curve_log(smp, 1000 * smp + 10 * run, diag=diag)
                    if drop_diag and smp == 4 and run == 2:
                        text = smp_curve_log(smp, 1000 * smp + 10 * run)
                    (directory / f"SMPSCURVE-{smp}-{run}.log").write_text(
                        text, encoding="utf-8")
            return 0
        return runner

    def collect(self, variant="A", out=None, runs=5, **kwargs):
        runner = kwargs.pop("runner", None)
        outdir = out or self.out
        return smp_curve_variants.collect(
            self.root, variant=variant, label="fixture", outdir=outdir, runs=runs,
            host=HOST, load_factory=self.fake_load,
            runner=runner or self.make_runner(variant, runs=runs), **kwargs)

    def test_nondefault_round_count_reaches_the_image_runner(self):
        plan = smp_curve_variants.build_plan(
            self.root, variant="B", runs=3, affinity_arg=None, load_cpus_arg=None,
            load_procs=1, timeout=3600, host=HOST)
        self.assertEqual(plan["argv"][-3:], ["bench-smp-runtime", "--runs", "3"])

    def test_plan_changes_exactly_one_factor_per_variant(self):
        plans = {}
        for variant in smp_curve_variants.VARIANTS:
            plans[variant] = smp_curve_variants.build_plan(
                self.root, variant=variant, runs=5, affinity_arg=None,
                load_cpus_arg=None, load_procs=1, timeout=3600, host=HOST)
        self.assertEqual(plans["A"]["affinity"]["cpus"], None)
        self.assertIsNone(plans["A"]["load"])
        self.assertEqual(plans["A"]["argv"][0], "rustup")
        self.assertEqual(plans["D"]["feature"], "smp-curve-diag")
        self.assertIsNone(plans["D"]["load"])
        self.assertEqual(plans["B"]["affinity"]["cpus"], [0, 2, 4, 6])
        self.assertEqual(plans["B"]["argv"][:3], ["taskset", "-c", "0,2,4,6"])
        self.assertIn("bench-smp-runtime", plans["B"]["argv"])
        self.assertIsNone(plans["B"]["load"])
        self.assertEqual(plans["C"]["affinity"]["cpus"], [0, 2, 4, 6])
        self.assertEqual(plans["C"]["load"]["cpus"], [1, 3, 5, 7])
        self.assertEqual(plans["C"]["argv"][:3], ["taskset", "-c", "0,2,4,6"])
        with self.assertRaisesRegex(smp_curve_variants.InputError, "one logical CPU per physical core"):
            smp_curve_variants.build_plan(
                self.root, variant="B", runs=5, affinity_arg="0,1,2,3",
                load_cpus_arg=None, load_procs=1, timeout=60, host=HOST)
        with self.assertRaisesRegex(smp_curve_variants.InputError, "disjoint"):
            smp_curve_variants.build_plan(
                self.root, variant="C", runs=5, affinity_arg="0,2,4,6",
                load_cpus_arg="2,3", load_procs=1, timeout=60, host=HOST)
        with self.assertRaisesRegex(smp_curve_variants.InputError, "no affinity or load"):
            smp_curve_variants.build_plan(
                self.root, variant="D", runs=5, affinity_arg="0,2,4,6",
                load_cpus_arg=None, load_procs=1, timeout=60, host=HOST)
        few = {"logical_cpus": TOPOLOGY[:4]}
        with self.assertRaisesRegex(smp_curve_variants.InputError, "physical cores"):
            smp_curve_variants.build_plan(
                self.root, variant="B", runs=5, affinity_arg=None,
                load_cpus_arg=None, load_procs=1, timeout=60, host=few)
        with self.assertRaisesRegex(smp_curve_variants.InputError, "external load"):
            smp_curve_variants.build_plan(
                self.root, variant="A", runs=5, affinity_arg=None,
                load_cpus_arg=None, load_procs=2, timeout=60, host=HOST)

    def test_collect_b_binds_identity_and_summarizes(self):
        calls = []
        manifest = self.collect("B", runner=self.make_runner("B", calls=calls))
        self.assertEqual(manifest["status"], "passed")
        self.assertEqual(calls[0][:3], ["taskset", "-c", "0,2,4,6"])
        self.assertIn("smp-stress", calls[0])
        self.assertEqual(manifest["variant"], "B")
        self.assertEqual(manifest["config"]["affinity"]["cpus"], [0, 2, 4, 6])
        self.assertIsNone(manifest["config"]["load"])
        self.assertEqual(manifest["source"]["revision"],
                         subprocess.check_output(
                             ["git", "-C", str(self.root), "rev-parse", "HEAD"],
                             text=True).strip())
        self.assertEqual(manifest["qemu"]["args_template"],
                         smp_curve_variants.QEMU_ARGS_TEMPLATE)
        for name in smp_curve_variants.IMAGES:
            self.assertEqual(manifest["images"][name]["sha256"],
                             digest(self.root / "target/prima-os" / name))
        self.assertEqual(len(manifest["rounds"]), 15)
        for record in manifest["rounds"]:
            archived = self.out / record["path"]
            self.assertEqual(digest(archived), record["sha256"])
            self.assertIsNone(record["diag"])
        self.assertEqual(self.load_calls, [])
        four = manifest["summary"]["report"]["smp_curve"]["4"]
        self.assertEqual(four["runs"], 5)
        self.assertIsNone(four["diag"])
        self.assertIsNone(four["breakdown"])
        self.assertIn("unattributed", four)
        # bench_stats reads the same archive directly.
        output = self.root / "direct.json"
        self.assertEqual(bench_stats.main(["--smp-curve", str(self.out),
                                           "--json", str(output)]), 0)
        direct = json.loads(output.read_text(encoding="utf-8"))
        self.assertEqual(direct["smp_curve"]["4"]["samples"], four["samples"])
        verified = smp_curve_variants.summarize(self.out, "B")
        self.assertEqual(verified["smp_curve"]["4"]["median"], four["median"])
        self.assertEqual(verified["variant"], "B")
        buffer = io.StringIO()
        with contextlib.redirect_stdout(buffer):
            self.assertEqual(smp_curve_variants.main(["--summarize", str(self.out)]), 0)
        self.assertEqual(json.loads(buffer.getvalue())["variant"], "B")

    def test_collect_d_requires_diag_and_reports_breakdown(self):
        manifest = self.collect("D", out=self.root / "archive/D")
        self.assertEqual(manifest["status"], "passed")
        four = manifest["summary"]["report"]["smp_curve"]["4"]
        self.assertEqual(four["diag"]["lock_spins"], [11] * 5)
        self.assertEqual(four["diag"]["lock_wait_tsc"], [120] * 5)
        self.assertEqual(four["breakdown"]["shared_lock_wait"]["lock_wait_tsc"], [120] * 5)
        self.assertEqual(four["breakdown"]["frame_reclaim"]["reclaim_tsc"], [7] * 5)
        self.assertAlmostEqual(
            four["tsc_over_cycles"]["lock_wait_tsc"][0],
            120 / four["samples"][0])
        self.assertIn("not subtracted", four["unattributed"])
        dropped = self.collect("D", out=self.root / "archive/D-drop",
                               runner=self.make_runner("D", drop_diag=True))
        self.assertEqual(dropped["status"], "failed")
        self.assertIn("variant D requires an SMPD", dropped["error"])
        self.assertEqual(dropped["summary"], {})
        mixed = self.collect("B", out=self.root / "archive/B-mixed",
                             runner=self.make_runner("B", extra_diag=True))
        self.assertEqual(mixed["status"], "failed")
        self.assertIn("must not contain an SMPD", mixed["error"])

    def test_collect_c_starts_pinned_load_disjoint_from_affinity(self):
        manifest = self.collect("C", out=self.root / "archive/C", load_procs=2)
        self.assertEqual(manifest["status"], "passed")
        self.assertEqual(self.load_calls, [([1, 3, 5, 7], 2)])
        self.assertEqual(manifest["config"]["load"]["cpus"], [1, 3, 5, 7])
        self.assertEqual(len(manifest["load_processes"]), 8)
        self.assertEqual(manifest["config"]["affinity"]["cpus"], [0, 2, 4, 6])
        self.assertEqual(manifest["config"]["variant"], "C")
        self.assertEqual(manifest["config"]["feature"], "smp-stress")

    def test_missing_round_and_stale_log_are_refused(self):
        missing = self.collect(
            "B", out=self.root / "archive/B-missing",
            runner=self.make_runner("B", skip={(4, 5)}))
        self.assertEqual(missing["status"], "failed")
        self.assertIn("did not produce", missing["error"])
        self.assertEqual(missing["summary"], {})
        stale_log = self.root / "target/prima-os/SMPSCURVE-4-5.log"
        stale_log.write_text(smp_curve_log(4, 1040), encoding="utf-8")
        stale = self.collect(
            "B", out=self.root / "archive/B-stale",
            runner=self.make_runner("B", skip={(4, 5)}))
        self.assertEqual(stale["status"], "failed")
        self.assertIn("stale evidence refused", stale["error"])
        self.assertEqual(stale["summary"], {})

    def test_summarize_rejects_tampering_mixing_and_label_mismatch(self):
        self.out = self.root / "archive/tamper"
        self.assertEqual(self.collect("B").get("status"), "passed")
        with self.assertRaisesRegex(smp_curve_variants.InputError, "expected A"):
            smp_curve_variants.summarize(self.out, "A")
        with self.assertRaisesRegex(smp_curve_variants.InputError, "directory variant label"):
            self.collect("B", out=self.root / "archive/D")
        manifest_path = self.out / "manifest.json"
        original = json.loads(manifest_path.read_text(encoding="utf-8"))

        def rewrite(**changes):
            data = json.loads(json.dumps(original))
            for key, value in changes.items():
                data[key] = value
            manifest_path.write_text(json.dumps(data), encoding="utf-8")

        rewrite(variant="D",
                config=dict(original["config"], variant="D", feature="smp-curve-diag"))
        with self.assertRaisesRegex(smp_curve_variants.InputError, "variant D requires"):
            smp_curve_variants.summarize(self.out)
        rewrite(config=dict(original["config"], variant="D"))
        with self.assertRaisesRegex(smp_curve_variants.InputError, "config variant"):
            smp_curve_variants.summarize(self.out)
        rewrite()
        smp_curve_variants.summarize(self.out)
        # Swap one archived log for a diagnostic sample and refresh its hash.
        record = original["rounds"][0]
        archived = self.out / record["path"]
        diag_log = self.root / "diag.log"
        diag_log.write_text(smp_curve_log(record["cpus"], record["cycles"],
                                          diag=full_diag()), encoding="utf-8")
        archived.write_text(diag_log.read_text(encoding="utf-8"), encoding="utf-8")
        swapped = json.loads(json.dumps(original))
        swapped["rounds"][0]["sha256"] = digest(archived)
        manifest_path.write_text(json.dumps(swapped), encoding="utf-8")
        with self.assertRaisesRegex(smp_curve_variants.InputError, "must not contain"):
            smp_curve_variants.summarize(self.out)
        rewrite()
        with self.assertRaisesRegex(smp_curve_variants.InputError, "hash mismatch"):
            smp_curve_variants.summarize(self.out)
        # Restore the original log; then duplicate/remove/delete archive rounds.
        archived.write_text(
            smp_curve_log(record["cpus"], record["cycles"]), encoding="utf-8")
        rewrite(rounds=original["rounds"] + [original["rounds"][0]])
        with self.assertRaisesRegex(smp_curve_variants.InputError, "duplicate round"):
            smp_curve_variants.summarize(self.out)
        rewrite(rounds=original["rounds"][:-1])
        with self.assertRaisesRegex(smp_curve_variants.InputError, "missing archived"):
            smp_curve_variants.summarize(self.out)
        rewrite()
        archived.unlink()
        with self.assertRaisesRegex(smp_curve_variants.InputError, "missing or escapes"):
            smp_curve_variants.summarize(self.out)
        archived.write_text(
            smp_curve_log(record["cpus"], record["cycles"]), encoding="utf-8")
        stray = self.out / "SMPSCURVE-4-6.log"
        stray.write_text(smp_curve_log(4, 1040), encoding="utf-8")
        with self.assertRaisesRegex(smp_curve_variants.InputError, "unlisted"):
            smp_curve_variants.summarize(self.out)

    def test_summarize_rejects_mixed_clean_and_diag_rounds_in_manifest(self):
        self.out = self.root / "archive/A"
        manifest = self.collect("A")
        self.assertEqual(manifest["status"], "passed")
        manifest_path = self.out / "manifest.json"
        data = json.loads(manifest_path.read_text(encoding="utf-8"))
        record = data["rounds"][0]
        archived = self.out / record["path"]
        archived.write_text(smp_curve_log(record["cpus"], record["cycles"],
                                          diag=full_diag()), encoding="utf-8")
        data["rounds"][0]["sha256"] = digest(archived)
        manifest_path.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaisesRegex(smp_curve_variants.InputError, "must not contain"):
            smp_curve_variants.summarize(self.out)

    def test_refuses_nonempty_archive_and_dirty_checkout(self):
        self.out.mkdir(parents=True)
        (self.out / "keep.txt").write_text("existing")
        with self.assertRaisesRegex(smp_curve_variants.InputError, "not empty"):
            self.collect("B", out=self.out)
        (self.root / "untracked.txt").write_text("dirty")
        with self.assertRaisesRegex(smp_curve_variants.InputError, "dirty"):
            self.collect("A", out=self.root / "archive/A-clean", require_clean=True)

    def test_busy_artifact_lock_blocks_without_running_or_touching_lock(self):
        lock = self.root / "target/prima-os-artifacts.lock"
        lock.write_bytes(b"anchor")
        calls = []
        with lock.open("rb") as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            manifest = self.collect("B", out=self.root / "archive/B-locked",
                                    runner=self.make_runner("B", calls=calls))
        self.assertEqual(manifest["status"], "blocked")
        self.assertEqual(calls, [])
        self.assertEqual(manifest["rounds"], [])
        self.assertEqual(manifest["lock"]["preflight"], "busy")
        self.assertEqual(lock.read_bytes(), b"anchor")


if __name__ == "__main__":
    unittest.main()
