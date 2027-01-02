#!/usr/bin/env python3
"""7.1-D handoff check: verify a clean candidate's fixed-input manifest, R8
ten-group + smoke CI results, schema v2 evidence package, Cargo material
package and local G6 qualification. Reads artifacts only; never runs QEMU and
never marks a stage or a formal baseline as approved."""

import argparse
import hashlib
import json
import re
from pathlib import Path
import sys
import tarfile

sys.dont_write_bytecode = True
import bench_baseline
import ci
import package_cargo_materials
import package_evidence
import stage7_1_manifest

ROOT = Path(__file__).resolve().parent.parent
# R8 ten-group evidence set (same membership as package_evidence.GROUPS) plus
# the out-of-pack smoke run.
TEN_GROUPS = ('host', 'lint', 'docs', 'bios', 'linux', 'gate', 'gate-audit', 'domains',
              'formal', 'aarch64')
SMOKE_GROUP = 'smoke'
SCHEMA = 1
KIND = 'stage7-1-handoff-check'


def identity(raw):
    return dict(size=len(raw), sha256=hashlib.sha256(raw).hexdigest())


def read_result(directory):
    path = directory / 'result.json'
    if not path.is_file():
        return None
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return None


def check_run(directory, data):
    """Validate one passed run's step/trace identities and artifact identities."""
    problems = []
    raw_logs = 0
    if not data.get('steps'):
        problems.append(f'{directory.name}: no recorded CI steps')
    for index, step in enumerate(data.get('steps', [])):
        if step.get('status') != 'passed' or step.get('exit_code') != 0:
            problems.append(f'{directory.name}: step {index} not passed')
            continue
        log = directory / step.get('log', '')
        if not log.is_file():
            problems.append(f'{directory.name}: missing log {step.get("log")}')
            continue
        blob = log.read_bytes()
        raw_logs += 1
        if step.get('log_identity') != identity(blob):
            problems.append(f'{directory.name}: log identity mismatch {step.get("log")}')
        for trace in step.get('traces', []):
            path = directory / trace.get('path', '')
            if not path.is_file():
                problems.append(f'{directory.name}: missing trace {trace.get("path")}')
                continue
            if identity(path.read_bytes()) != {k: trace[k] for k in ('size', 'sha256')}:
                problems.append(f'{directory.name}: trace identity mismatch {trace.get("path")}')
    group = data.get('group')
    if group in ci.IMAGE_GROUPS and not data.get('artifacts'):
        problems.append(f'{directory.name}: image group passed without artifact identity')
    return problems, raw_logs


def check_ci_matrix(ci_root, revision, selections=None, plan_root=None):
    """Select one passed run per group for `revision`; record missing/failed runs."""
    ci_root = Path(ci_root)
    selections = selections or {}
    matrix, problems = {}, []
    file_digests = set()
    for group in (*TEN_GROUPS, SMOKE_GROUP):
        base = ci_root / group
        passed, failed = [], []
        if base.is_dir():
            for directory in sorted(base.iterdir()):
                data = read_result(directory)
                if data is None:
                    continue
                source = data.get('source') or {}
                if (data.get('status') == 'passed' and source.get('revision') == revision
                        and source.get('dirty') is False):
                    passed.append((directory, data))
                elif data.get('status') != 'passed':
                    failed.append(dict(run=directory.name, status=data.get('status'),
                                       revision=source.get('revision'),
                                       error=(data.get('error') or '')[:200]))
        selected = None
        if selections.get(group):
            selected = next(((d, r) for d, r in passed if d.name == selections[group]), None)
            if selected is None:
                problems.append(f'{group}: selected run {selections[group]} is not a passed '
                                f'revision={revision} dirty=false run')
        elif len(passed) == 1:
            selected = passed[0]
        elif not passed:
            problems.append(f'{group}: no passed run for revision={revision} dirty=false')
        else:
            problems.append(f'{group}: {len(passed)} passed runs '
                            f'({[d.name for d, _ in passed]}); pass --select {group}=<run>')
        entry = dict(group=group, failed_runs=failed, passed_runs=[d.name for d, _ in passed])
        if selected is not None:
            directory, data = selected
            if data.get('group') != group or data.get('schema_version') != 1:
                problems.append(f'{group}: result group/schema mismatch')
            if plan_root:
                planned = ci.commands(group, plan_root)
                recorded = [{key: item.get(key) for key in ('argv', 'cwd', 'env')}
                            for item in data.get('steps', [])]
                if planned != recorded:
                    problems.append(f'{group}: recorded steps differ from candidate CI plan')
            run_problems, logs = check_run(directory, data)
            problems.extend(run_problems)
            source = data['source']
            digest = source.get('files_sha256')
            if not isinstance(digest, str) or len(digest) != 64:
                problems.append(f'{group}: invalid source digest')
            else:
                file_digests.add(digest)
            entry.update(selected_run=directory.name, status=data.get('status'),
                         steps=len(data.get('steps', [])),
                         artifacts=len(data.get('artifacts', [])),
                         traces=sum(len(s.get('traces', [])) for s in data.get('steps', [])),
                         logged_steps=logs,
                         files_sha256=source.get('files_sha256'),
                         budget_seconds=data.get('budget_seconds'))
        else:
            entry.update(selected_run=None, status='missing')
        matrix[group] = entry
    if len(file_digests) > 1:
        problems.append(f'selected runs disagree on source.files_sha256: {sorted(file_digests)}')
    return dict(groups=matrix, files_sha256=sorted(file_digests)), problems


def check_evidence_package(repo, path, revision):
    manifest = package_evidence.verify(repo, Path(path))
    problems = []
    if manifest.get('schema_version') != 2:
        problems.append(f'evidence package schema_version={manifest.get("schema_version")} (need 2)')
    if manifest.get('source', {}).get('revision') != revision:
        problems.append('evidence package source revision differs from candidate')
    if set(manifest.get('groups', {})) != set(TEN_GROUPS):
        problems.append('evidence package does not contain exactly the ten groups')
    if manifest.get('binary_images_included') is not False:
        problems.append('evidence package claims binary images included')
    if manifest.get('image_release_eligible') is not False:
        problems.append('evidence package claims image release eligibility')
    summary = dict(schema_version=manifest.get('schema_version'),
                   files_sha256=manifest.get('source', {}).get('files_sha256'),
                   revision=manifest.get('source', {}).get('revision'),
                   groups=len(manifest.get('groups', {})),
                   traces=sum(g.get('traces', 0) for g in manifest.get('groups', {}).values()),
                   images=0, path=str(path))
    return summary, problems


def check_cargo_package(repo, path, revision):
    manifest = package_cargo_materials.verify(repo, Path(path))
    problems = []
    if manifest.get('source', {}).get('revision') != revision:
        problems.append('cargo materials package source revision differs from candidate')
    if manifest.get('image_release_eligible') is not False \
            or manifest.get('binary_images_included') is not False:
        problems.append('cargo materials package flags image eligibility')
    summary = dict(revision=manifest.get('source', {}).get('revision'),
                   files_sha256=manifest.get('source', {}).get('files_sha256'),
                   packages=len(manifest.get('packages', [])),
                   notice_text_gaps=len(manifest.get('notice_text_gaps', [])),
                   images=0, path=str(path))
    return summary, problems


def check_g6(path, allow_ci_runner_baseline=False, *, verify_archive=False):
    """Check local G6 candidate qualification; never claims a formal baseline."""
    manifest = json.loads(Path(path).read_text())
    problems = []
    if manifest.get('schema') != 1 or manifest.get('kind') != 'g6-baseline':
        raise ValueError(f'{path}: not a g6-baseline schema-1 manifest')
    config = manifest.get('config', {})
    if list(config.get('cases', [])) != list(bench_baseline.CASES):
        problems.append(f'g6 cases {config.get("cases")} differ from {list(bench_baseline.CASES)}')
    if config.get('rounds_per_command') != 2:
        problems.append('g6 rounds_per_command is not 2')
    if config.get('vcp_us') != 1:
        problems.append('g6 vcp_us is not 1 (2/4 vCPU method not frozen)')
    if int(config.get('runs', 0)) < 5:
        problems.append(f'g6 config.runs={config.get("runs")} < 5')
    runs = manifest.get('runs', [])
    passed, failed = {}, []
    for record in runs:
        if record.get('status') != 'passed':
            failed.append(dict(run=record.get('run'), case=record.get('case'),
                               status=record.get('status'), error=(record.get('error') or '')[:160]))
            continue
        index = record.get('run')
        if type(index) is not int or not 1 <= index <= int(config.get('runs', 0)):
            problems.append(f'g6 invalid run index {index}')
            continue
        if record.get('case') not in bench_baseline.CASES:
            problems.append(f'g6 unknown case {record.get("case")}')
            continue
        if index in passed.get(record['case'], ()):
            problems.append(f'g6 duplicate successful run {index} of {record["case"]}')
        rounds = sorted(entry.get('round') for entry in record.get('rounds', []))
        if rounds != [1, 2]:
            problems.append(f'g6 passed record {record.get("case")} has rounds {rounds}')
            continue
        passed.setdefault(record.get('case'), set()).add(record.get('run'))
    per_case = {case: len(passed.get(case, ())) for case in bench_baseline.CASES}
    for case, count in per_case.items():
        if count < 5:
            problems.append(f'g6 case {case} has {count} passed runs (<5)')
    qualification = manifest.get('qualification', {})
    if qualification.get('source_stable') is not True or qualification.get('checkout_clean') is not True:
        problems.append('g6 requires a clean stable checkout')
    if qualification.get('runner_clean_claimed') is not False:
        problems.append('g6 runner_clean_claimed must remain false')
    eligible = qualification.get('baseline_eligible')
    env = manifest.get('environment', {})
    local = bench_baseline.local_matches(env)
    if 'local_profile' in env and not local:
        problems.append('g6 local acceptance profile mismatch')
    if eligible is True and not local and not allow_ci_runner_baseline:
        problems.append('g6 baseline_eligible=true is a claim for manual CI-runner review, '
                        'not a local pass')
    summary = dict(status=manifest.get('status'), label=manifest.get('label'),
                   files_sha256=manifest.get('source', {}).get('files_sha256'),
                   revision=manifest.get('source', {}).get('revision'),
                   passed_runs_per_case=per_case, retained_failing_runs=len(failed),
                   baseline_eligible=eligible,
                   runner_clean_claimed=qualification.get('runner_clean_claimed'),
                   formal_baseline_claimed=False, thresholds_frozen=False,
                   local_profile=bench_baseline.LOCAL_PROFILE['id'] if local else None,
                   note='eligibility is screening only; numeric thresholds are unfrozen')
    if verify_archive and not problems and summary['status'] == 'passed':
        summary['verified_artifacts'] = bench_baseline.verify_archive(Path(path).parent, manifest)
    return summary, problems


def manifest_readiness(manifest, role):
    problems = []
    if (manifest.get('kind'), manifest.get('schema')) != (
            stage7_1_manifest.KIND, stage7_1_manifest.SCHEMA):
        problems.append(f'{role} manifest kind or schema mismatch')
    source = manifest['source']
    if source.get('dirty') is not False or not source.get('revision') or not source.get('files_sha256'):
        problems.append(f'{role} requires a clean identified source')
    for group in ci.GROUPS:
        identity = manifest['inputs'].get(group)
        if not isinstance(identity, dict) or 'error' in identity:
            problems.append(f'{role} unresolved inputs.{group}')
    for name in stage7_1_manifest.QEMU_NAMES:
        binary = manifest.get('qemu_binaries', {}).get(name)
        if (not isinstance(binary, dict) or 'error' in binary or not isinstance(binary.get('path'), str)
                or not binary['path']
                or not isinstance(binary.get('sha256'), str)
                or not re.fullmatch(r'[0-9a-f]{64}', binary['sha256'])):
            problems.append(f'{role} unresolved qemu_binaries.{name}')
        elif name == 'qemu-system-aarch64':
            group = manifest['inputs'].get('aarch64')
            arm = group.get('aarch64') if isinstance(group, dict) else None
            if (not isinstance(arm, dict) or arm.get('qemu') != binary['path']
                    or arm.get('qemu_sha256') != binary['sha256']):
                problems.append(f'{role} QEMU identity differs from inputs.aarch64')
    state = manifest['rows']['linux_reference']['state']
    paths = {item['path'] for item in state['files'] if item.get('sha256') and item.get('size', 0) > 0}
    for name in stage7_1_manifest.LINUX_REF_FILES:
        if f'target/linux-ref/{name}' not in paths:
            problems.append(f'{role} missing Linux reference {name}')
    return problems


def check_manifest(repo, candidate_manifest, baseline_manifest, revision, skip_source=False,
                   complete=False):
    problems = []
    candidate = json.loads(Path(candidate_manifest).read_text())
    if complete:
        problems.extend(manifest_readiness(candidate, 'candidate'))
    if candidate.get('source', {}).get('revision') != revision:
        problems.append('candidate manifest revision differs from --candidate')
    try:
        stage7_1_manifest.verify(candidate_manifest, repo, skip_source=skip_source)
    except ValueError as error:
        problems.append(f'candidate manifest verify: {error}')
    differences = None
    if baseline_manifest:
        baseline = json.loads(Path(baseline_manifest).read_text())
        if complete:
            problems.extend(manifest_readiness(baseline, 'baseline'))
        drift = [problem for problem in stage7_1_manifest.compare(baseline, candidate)
                 if not problem.startswith('source.')]
        differences = dict(
            baseline_revision=baseline.get('source', {}).get('revision'),
            candidate_revision=candidate.get('source', {}).get('revision'),
            baseline_files_sha256=baseline.get('source', {}).get('files_sha256'),
            candidate_files_sha256=candidate.get('source', {}).get('files_sha256'),
            input_or_plan_drift=drift)
        if drift:
            problems.extend(f'baseline/candidate drift: {item}' for item in drift)
    return differences, problems


def parse_selections(values):
    selections = {}
    for value in values or []:
        group, sep, run = value.partition('=')
        if not sep or group not in (*TEN_GROUPS, SMOKE_GROUP) or not run:
            raise ValueError(f'invalid --select {value} (expected group=run-id)')
        if group in selections:
            raise ValueError(f'duplicate selection for {group}')
        selections[group] = run
    return selections


def check(repo, revision, candidate_manifest=None, baseline_manifest=None, ci_root=None,
          evidence_package=None, cargo_package=None, g6_manifest=None, selections=None,
          skip_source=False, allow_ci_runner_baseline=False, complete=False):
    problems = []
    repo = Path(repo).resolve()
    report = dict(schema=SCHEMA, kind=KIND, candidate=revision)
    inputs = {'candidate-manifest': candidate_manifest, 'baseline-manifest': baseline_manifest,
              'ci-root': ci_root, 'evidence-package': evidence_package,
              'cargo-package': cargo_package, 'g6-manifest': g6_manifest}
    report['missing_inputs'] = [name for name, value in inputs.items() if not value]
    report['mode'] = 'complete' if complete else 'partial'
    if complete:
        problems.extend(f'missing --{name}' for name in report['missing_inputs'])
        if skip_source:
            problems.append('complete check requires source verification')
    elif not any(inputs.values()):
        problems.append('no handoff inputs supplied')
    if baseline_manifest and not candidate_manifest:
        problems.append('--baseline-manifest requires --candidate-manifest')
    if selections and not ci_root:
        problems.append('--select requires --ci-root')
    if candidate_manifest:
        try:
            report['manifest'], found = check_manifest(
                repo, candidate_manifest, baseline_manifest, revision, skip_source, complete)
            problems.extend(found)
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
            problems.append(f'manifest check failed: {error}')
    if ci_root:
        matrix, found = check_ci_matrix(ci_root, revision, selections, repo if complete else None)
        report['ci_matrix'] = matrix
        problems.extend(found)
    if evidence_package:
        try:
            report['evidence_package'], found = check_evidence_package(
                repo, evidence_package, revision)
            problems.extend(found)
        except (OSError, ValueError, KeyError, TypeError, tarfile.TarError) as error:
            problems.append(f'evidence package: {error}')
    if cargo_package:
        try:
            report['cargo_package'], found = check_cargo_package(repo, cargo_package, revision)
            problems.extend(found)
        except (OSError, ValueError, KeyError, TypeError, tarfile.TarError) as error:
            problems.append(f'cargo package: {error}')
    if g6_manifest:
        try:
            report['g6'], found = check_g6(
                g6_manifest, allow_ci_runner_baseline, verify_archive=complete)
            if report['g6']['revision'] != revision:
                problems.append('g6 revision differs from --candidate')
            if report['g6']['status'] != 'passed':
                problems.append('g6 run did not pass')
            problems.extend(found)
        except (OSError, ValueError, KeyError, TypeError) as error:
            problems.append(f'g6 manifest: {error}')
    if complete:
        current = ci.source_identity(repo)
        if current['dirty'] or current['revision'] != revision:
            problems.append('complete check requires a clean candidate checkout')
        if ci_root and report['ci_matrix']['files_sha256'] != [current['files_sha256']]:
            problems.append('CI source digest differs from candidate checkout')
        for name in ('g6', 'evidence_package', 'cargo_package'):
            if name in report and report[name]['files_sha256'] != current['files_sha256']:
                problems.append(f'{name} source digest differs from candidate checkout')
    report['problems'] = problems
    report['ok'] = not problems
    report['scope_note'] = ('handoff preparation check only; does not select stages 7/7.1, '
                            'does not replace organisational independent review')
    return report


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    run = sub.add_parser('check', help='run all provided handoff checks for a candidate')
    run.add_argument('--repo', default=str(ROOT))
    run.add_argument('--candidate', required=True)
    run.add_argument('--complete', action='store_true',
                     help='require both manifests, CI, evidence, Cargo, G6 archive replay and source verification')
    run.add_argument('--candidate-manifest')
    run.add_argument('--baseline-manifest')
    run.add_argument('--ci-root')
    run.add_argument('--evidence-package')
    run.add_argument('--cargo-package')
    run.add_argument('--g6-manifest')
    run.add_argument('--select', action='append', default=[],
                     help='group=run-id for a group with several passed runs')
    run.add_argument('--skip-source', action='store_true')
    run.add_argument('--allow-ci-runner-baseline', action='store_true')
    run.add_argument('--json', action='store_true')
    args = parser.parse_args(argv)
    try:
        selections = parse_selections(args.select)
        report = check(Path(args.repo), args.candidate, args.candidate_manifest,
                       args.baseline_manifest, args.ci_root, args.evidence_package,
                       args.cargo_package, args.g6_manifest, selections,
                       args.skip_source, args.allow_ci_runner_baseline, args.complete)
    except (OSError, ValueError) as error:
        print(f'ERROR {error}')
        return 1
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        for group, entry in report.get('ci_matrix', {}).get('groups', {}).items():
            print(f'group={group} selected={entry.get("selected_run")} '
                  f'failed_runs={len(entry.get("failed_runs", []))} artifacts={entry.get("artifacts")}')
        if 'evidence_package' in report:
            e = report['evidence_package']
            print(f"evidence schema={e['schema_version']} groups={e['groups']} traces={e['traces']} images=0")
        if 'cargo_package' in report:
            c = report['cargo_package']
            print(f"cargo packages={c['packages']} notice_text_gaps={c['notice_text_gaps']} images=0")
        if 'g6' in report:
            g = report['g6']
            print(f"g6 status={g['status']} per_case={g['passed_runs_per_case']} "
                  f"retained_failures={g['retained_failing_runs']} "
                  f"baseline_eligible={g['baseline_eligible']} formal_claimed=False")
        for problem in report['problems']:
            print(f'PROBLEM {problem}')
        print(f"{'PASS' if report['ok'] else 'FAIL'} handoff-check candidate={report['candidate']} "
              f"mode={report['mode']} missing={len(report['missing_inputs'])} problems={len(report['problems'])}")
    return 0 if report['ok'] else 1


if __name__ == '__main__':
    sys.exit(main())
