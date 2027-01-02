"""Check local G6 candidate ceilings against fully replayed, separate CPU groups."""
import argparse
import copy
import json
from pathlib import Path
import re
import sys

import bench_baseline as baseline
import bench_stats

CPUS = (1, 2, 4)
ROOT = baseline.ROOT
REPORT = "docs/superpowers/reports/2026-12-29-stage7-1-joint-validation.md#本机三组基准复核"


def check_reference(text, log):
    stats = bench_stats.parse_log(text, "Linux reference")
    status = [line for line in text.splitlines() if line.startswith("S7LREF|")]
    if stats.kind != "libos" or stats.hz is not None or status != ["S7LREF|status=0"]:
        raise ValueError("invalid Linux reference")
    row = stats.metrics["user_total"]
    expected = (f"PASS S7LIBOS reference=linux samples=64 same_elf=1 "
                f"user-total_cycles={row['p50']}/{row['p99']}")
    if [line for line in log.splitlines() if line.startswith("PASS S7LIBOS reference=")] != [expected]:
        raise ValueError("Linux reference cycle quantiles differ from xtask")


def review(directory, cpus):
    m = baseline.load_manifest(directory)
    env, q, config = m["environment"], m["qualification"], m["config"]
    if (not baseline.local_matches(env) or env["affinity"] != dict(
            cpus=[0, 2, 4, 6], siblings=["0-1", "2-3", "4-5", "6-7"], isolated="", cpu_max="max 100000")):
        raise ValueError("not the reviewed local affinity and quota")
    if (m["status"] != "passed" or m["source"]["dirty"] is not False
            or not re.fullmatch("[0-9a-f]{40}", m["source"]["revision"])
            or not re.fullmatch("[0-9a-f]{64}", m["source"]["files_sha256"])
            or q["baseline_eligible"] is not True or q["runner_clean_claimed"] is not False
            or q["checkout_clean"] is not True or q["source_stable"] is not True):
        raise ValueError("missing clean eligible candidate")
    if (config["vcp_us"] != cpus or config["cases"] != list(baseline.CASES)
            or config["rounds_per_command"] != 2 or config["runs"] < 5):
        raise ValueError("incomplete or wrong CPU group")
    placed = "placement" in env
    if placed:
        delta = m["scope_delta"]
        profile = env["placement"]
        if (delta["usage_usec"] <= 0 or delta["nr_throttled"] or delta["throttled_usec"]
                or profile["cores"] != baseline.g6_placement.CORES or profile["seccomp"] != 0
                or profile["scope"] != "prima-g6.scope" or env["tools"]["rustup"]["exit_code"] != 0):
            raise ValueError("invalid placement or throttling evidence")
    elf = Path(m["inputs"]["linux_elf"]["path"])
    if (elf != ROOT / baseline.DEFAULT_LINUX_ELF or m["inputs"] != baseline.input_identity(ROOT, elf)
            or m["commands"] != baseline.planned_commands(ROOT, baseline.CASES, elf, cpus, True, placed)):
        raise ValueError("G6 inputs or commands changed")
    baseline.verify_archive(directory, m)
    planned = {item["case"]: item["env"] for item in m["commands"]}
    for run in m["runs"]:
        if run["status"] != "passed":
            continue
        if run["exit_code"] != 0 or run["env"] != planned[run["case"]]:
            raise ValueError("run does not match planned environment or exit status")
        if run["case"] == "L1":
            check_reference((directory / run["reference"]["path"]).read_text(),
                            (directory / run["command_log"]["path"]).read_text())
    return m


def ceilings(m):
    cases = {}
    for case in baseline.CASES:
        aggregate = m["summary"][case]["aggregate"]
        metrics = {name: {key: row[key] for key in sorted(bench_stats.LIMIT_KEYS)}
                   for name, row in aggregate.items()}
        cases[case] = dict(kind=baseline.KIND_BY_CASE[case], schema=1, metrics=metrics)
    return cases


def compare(m, limits):
    if set(limits) != set(baseline.CASES):
        raise ValueError("expected all five case limits")
    checks = []
    for case, spec in limits.items():
        aggregate = m["summary"][case]["aggregate"]
        if (spec["schema"] != 1 or spec["kind"] != baseline.KIND_BY_CASE[case]
                or set(spec["metrics"]) != set(aggregate)
                or any(set(row) != bench_stats.LIMIT_KEYS or
                       any(type(v) is not int or v <= 0 for v in row.values())
                       for row in spec["metrics"].values())):
            raise ValueError(f"invalid {case} ceilings")
        for check in bench_stats.compare(aggregate, spec)["checks"]:
            checks.append(dict(case=case, **check))
    return checks


def comparable_environment(m):
    env = copy.deepcopy(m["environment"])
    rustup = env["tools"]["rustup"]
    if rustup.get("exit_code") == -6 and "Operation not permitted (os error 1)" in rustup.get("version", ""):
        # Keep the failed probe and all diagnostics except transient PIDs and relocated frame addresses.
        rustup["version"] = re.sub(r"thread 'main' [(][0-9]+[)] panicked", "thread 'main' (PID) panicked",
                                   rustup["version"])
        rustup["version"] = re.sub(r"(?m)^( +[0-9]+: +)0x[0-9a-f]+", r"\1ADDR", rustup["version"])
    return env


def matrix(directories):
    groups = {}
    for path in directories:
        n = baseline.load_manifest(path)["config"]["vcp_us"]
        if type(n) is not int or n not in CPUS or n in groups:
            raise ValueError("duplicate or unsupported CPU group")
        groups[n] = review(path, n)
    if set(groups) != set(CPUS):
        raise ValueError("need 1, 2 and 4 vCPU archives")
    first = groups[1]
    for m in groups.values():
        if (any(m[k] != first[k] for k in ("source", "inputs"))
                or comparable_environment(m) != comparable_environment(first)):
            raise ValueError("mixed source, inputs or environment")
    return groups


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", type=Path, nargs=3)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--candidate", type=Path, help="write new observed maxima, never replace")
    mode.add_argument("--limits", type=Path)
    parser.add_argument("--verify-origin", action="store_true",
                        help="also require exact baseline manifests and reproduced maxima")
    parser.add_argument("--historical", action="store_true",
                        help="diagnostic comparison of placed runs with earlier unplaced ceilings")
    args = parser.parse_args()
    if args.historical and (not args.limits or args.verify_origin):
        parser.error("--historical requires --limits without origin verification")
    if args.verify_origin and not args.limits:
        parser.error("--verify-origin requires --limits")
    try:
        groups = matrix(args.directories)
        first = groups[1]
        identity = dict(schema=1, status="candidate", unit="cycles", report=REPORT,
                        profile=first["environment"]["local_profile"]["id"],
                        ci_lock_sha256=first["inputs"]["ci_lock_sha256"],
                        tools={k: first["environment"]["tools"][k]["version"]
                               for k in ("rustc", "cargo", "qemu-system-x86_64")})
        if "placement" in first["environment"]:
            identity["placement"] = first["environment"]["placement"]
        if args.candidate or args.verify_origin:
            origin = dict(
                **identity, source=first["source"],
                manifests={str(baseline.load_manifest(p)["config"]["vcp_us"]):
                           baseline.digest(p / "manifest.json") for p in args.directories},
                limits={str(n): ceilings(groups[n]) for n in CPUS})
        if args.candidate:
            with args.candidate.open("x") as file:
                json.dump(origin, file, sort_keys=True, indent=2, ensure_ascii=False)
                file.write("\n")
            return 0
        data = json.loads(args.limits.read_text())
        if args.historical:
            if "placement" not in identity or "placement" in data:
                raise ValueError("expected placed trials and historical ceilings")
            del identity["placement"]
        elif data.get("placement") != identity.get("placement"):
            raise ValueError("different placement profiles")
        if args.verify_origin and origin != data:
            raise ValueError("candidate does not reproduce the archived baseline")
        if (any(data[k] != v for k, v in identity.items()) or set(data["limits"]) != {"1", "2", "4"}
                or set(data["manifests"]) != set(data["limits"])
                or any(not re.fullmatch("[0-9a-f]{64}", v) for v in data["manifests"].values())
                or data["source"]["dirty"] is not False
                or not re.fullmatch("[0-9a-f]{40}", data["source"]["revision"])
                or not re.fullmatch("[0-9a-f]{64}", data["source"]["files_sha256"])):
            raise ValueError("invalid G6 limit identity")
        checks = [dict(cpus=n, **check) for n in CPUS
                  for check in compare(groups[n], data["limits"][str(n)])]
        print(json.dumps(dict(checks=checks, historical=args.historical, thresholds_frozen=False), indent=2))
        return 0 if all(c["passed"] for c in checks) else 1
    except (ValueError, KeyError, TypeError, AttributeError, OSError) as error:
        print(f"G6: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
