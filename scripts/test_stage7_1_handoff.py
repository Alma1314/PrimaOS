#!/usr/bin/env python3
"""Host tests for scripts/stage7_1_handoff.py using synthetic CI runs and packages."""
import copy
import io
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from contextlib import redirect_stdout

sys.dont_write_bytecode = True
import ci
import package_evidence as pack
import stage7_1_handoff as handoff

ROOT = Path(__file__).resolve().parent.parent


class HandoffTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix='prima-handoff-test-')
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        for name in (*pack.LICENSES, *pack.MPL_FILES):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes((ROOT / name).read_bytes())
        (self.root / '.gitignore').write_text('target/\n')
        (self.root / 'Cargo.toml').write_text(
            '[package]\nname="fixture"\nversion="0.1.0"\nlicense="GPL-3.0-or-later"\n')
        (self.root / 'source.txt').write_text('original')
        for args in [('init', '-q'), ('add', '.'),
                     ('-c', 'user.name=M Test', '-c', 'user.email=m@example.invalid',
                      'commit', '-qm', 'fixture')]:
            subprocess.run(['git', '-C', str(self.root), *args], check=True)
        self.revision = ci.source_identity(self.root)['revision']
        self.source = ci.source_identity(self.root)
        self.ci_root = self.root / 'ci'
        for group in (*handoff.TEN_GROUPS, handoff.SMOKE_GROUP):
            self.write_run(group, 'run-ok')

    def write_run(self, group, run_id, status='passed', log=b'00 passed\n', artifacts=None,
                  source=None):
        directory = self.ci_root / group / run_id
        (directory / 'traces/t').mkdir(parents=True, exist_ok=True)
        (directory / '00.log').write_bytes(log)
        trace = directory / 'traces/t/guest.log'
        trace.write_bytes(b'guest receipt\n')
        if artifacts is None:
            artifacts = ([dict(path='target/prima-os/final.img', size=5, sha256='a' * 64)]
                         if group in ci.IMAGE_GROUPS else [])
        manifest = dict(
            schema_version=1, group=group, status=status, budget_seconds=600,
            source=source or self.source,
            steps=[dict(status='passed' if status == 'passed' else 'failed',
                        exit_code=0 if status == 'passed' else 1, argv=['xtask', group],
                        log='00.log', log_identity=handoff.identity(log),
                        traces=[dict(path='traces/t/guest.log', source='target/prima-os/guest.log',
                                     **handoff.identity(trace.read_bytes()))])],
            artifacts=artifacts)
        if status != 'passed':
            manifest['error'] = 'command failed with exit 1'
        (directory / 'result.json').write_text(json.dumps(manifest))
        return directory, manifest

    def copy_evidence(self):
        root = self.root / 'evidence-root'
        for group in handoff.TEN_GROUPS:
            shutil.copytree(self.ci_root / group / 'run-ok', root / group)
        return root

    def g6_manifest(self, **overrides):
        runs = []
        for run in range(1, 6):
            for case in ('N1', 'I1', 'G5', 'C1', 'L1'):
                runs.append(dict(run=run, case=case, status='passed',
                                 rounds=[dict(round=1), dict(round=2)]))
        manifest = dict(schema=1, kind='g6-baseline', label='local', status='passed',
                        source=self.source,
                        config=dict(cases=['N1', 'I1', 'G5', 'C1', 'L1'], runs=5,
                                    rounds_per_command=2, vcp_us=1),
                        runs=runs,
                        qualification=dict(checkout_clean=True, source_stable=True,
                                           runner_clean_claimed=False,
                                           baseline_eligible=False))
        manifest.update(overrides)
        return manifest

    def test_complete_matrix_passes_and_retains_failures(self):
        failed_dir, _ = self.write_run('bios', 'run-old-failed', status='failed', log=b'boom\n',
                                       artifacts=[])
        matrix, problems = handoff.check_ci_matrix(self.ci_root, self.revision)
        self.assertEqual(problems, [])
        self.assertEqual(matrix['groups']['bios']['selected_run'], 'run-ok')
        self.assertEqual(matrix['groups']['bios']['failed_runs'][0]['run'], 'run-old-failed')
        self.assertEqual(matrix['files_sha256'], [self.source['files_sha256']])
        self.assertTrue(failed_dir.is_dir())

    def test_missing_ambiguous_and_tampered_runs_are_rejected(self):
        shutil.rmtree(self.ci_root / 'lint')
        _, problems = handoff.check_ci_matrix(self.ci_root, self.revision)
        self.assertTrue(any('lint: no passed run' in p for p in problems))
        self.write_run('lint', 'run-ok')
        self.write_run('gate', 'run-second')
        _, problems = handoff.check_ci_matrix(self.ci_root, self.revision)
        self.assertTrue(any('gate: 2 passed runs' in p for p in problems))
        matrix, problems = handoff.check_ci_matrix(self.ci_root, self.revision,
                                                   {'gate': 'run-second'})
        self.assertEqual(problems, [])
        self.assertEqual(matrix['groups']['gate']['selected_run'], 'run-second')
        (self.ci_root / 'domains/run-ok/00.log').write_text('tampered\n')
        _, problems = handoff.check_ci_matrix(self.ci_root, self.revision)
        self.assertTrue(any('log identity mismatch' in p for p in problems))
        (self.ci_root / 'domains/run-ok/00.log').write_bytes(b'00 passed\n')
        other = copy.deepcopy(self.source)
        other['files_sha256'] = '0' * 64
        self.write_run('formal', 'run-ok', source=other)
        _, problems = handoff.check_ci_matrix(self.ci_root, self.revision)
        self.assertTrue(any('disagree on source.files_sha256' in p for p in problems))

    def test_image_group_requires_artifact_identity(self):
        self.write_run('smoke', 'run-ok', artifacts=[])
        _, problems = handoff.check_ci_matrix(self.ci_root, self.revision)
        self.assertTrue(any('artifact identity' in p for p in problems))

    def test_evidence_package_schema_v2_is_checked(self):
        evidence_root = self.copy_evidence()
        output = self.root / 'evidence.tar.gz'
        manifest = pack.package(self.root, evidence_root, self.revision, output)
        self.assertEqual(manifest['schema_version'], 2)
        summary, problems = handoff.check_evidence_package(self.root, output, self.revision)
        self.assertEqual(problems, [])
        self.assertEqual((summary['schema_version'], summary['groups']), (2, 10))
        _, problems = handoff.check_evidence_package(self.root, output, '0' * 40)
        self.assertTrue(any('revision differs' in p for p in problems))
        broken = self.root / 'broken.tar.gz'
        broken.write_bytes(b'not a tarball')
        with self.assertRaises((ValueError, OSError, KeyError, EOFError, tarfile.TarError)):
            handoff.check_evidence_package(self.root, broken, self.revision)

    def test_cargo_package_bad_input_reports_problem(self):
        bogus = self.root / 'bogus.tar.gz'
        bogus.write_bytes(b'bad')
        report = handoff.check(self.root, self.revision, cargo_package=bogus)
        self.assertFalse(report['ok'])
        self.assertTrue(any(p.startswith('cargo package:') for p in report['problems']))

    def test_complete_requires_g6_archive_even_when_qualification_passes(self):
        archive = self.root / 'g6'
        archive.mkdir()
        path = archive / 'manifest.json'
        path.write_text(json.dumps(self.g6_manifest(artifacts=[{'path': 'missing.log'}])))
        self.assertTrue(handoff.check(self.root, self.revision, g6_manifest=path)['ok'])
        report = handoff.check(self.root, self.revision, g6_manifest=path, complete=True)
        self.assertTrue(any('G6 archive inventory' in issue for issue in report['problems']))

    def test_local_profile_accepts_only_pinned_environment(self):
        profile = handoff.bench_baseline.LOCAL_PROFILE.copy()
        data = self.g6_manifest()
        data['qualification']['baseline_eligible'] = True
        env = {k: profile[k] for k in ('cpu_count', 'cpu_model', 'platform')}
        env['tools'] = {k: dict(exit_code=0) for k in ('cargo', 'rustc', 'qemu-system-x86_64')}
        data['environment'] = dict(env, local_profile=profile)
        path = self.root / 'g6.json'
        path.write_text(json.dumps(data))
        summary, problems = handoff.check_g6(path)
        self.assertEqual(problems, [])
        self.assertFalse(summary['formal_baseline_claimed'])
        profile['emulator'] = '0' * 64
        path.write_text(json.dumps(data))
        self.assertTrue(handoff.check_g6(path, allow_ci_runner_baseline=True)[1])

    def test_g6_qualification_rules(self):
        path = self.root / 'g6.json'
        path.write_text(json.dumps(self.g6_manifest()))
        summary, problems = handoff.check_g6(path)
        self.assertEqual(problems, [])
        self.assertFalse(summary['baseline_eligible'])
        self.assertFalse(summary['formal_baseline_claimed'])
        self.assertFalse(summary['thresholds_frozen'])
        claimed = self.g6_manifest()
        claimed['qualification'] = dict(claimed['qualification'], baseline_eligible=True)
        path.write_text(json.dumps(claimed))
        _, problems = handoff.check_g6(path)
        self.assertTrue(any('baseline_eligible=true' in p for p in problems))
        _, problems = handoff.check_g6(path, allow_ci_runner_baseline=True)
        self.assertEqual(problems, [])
        claimed = self.g6_manifest()
        claimed['qualification'] = dict(claimed['qualification'], runner_clean_claimed=True)
        path.write_text(json.dumps(claimed))
        _, problems = handoff.check_g6(path)
        self.assertTrue(any('runner_clean_claimed' in p for p in problems))
        short = self.g6_manifest()
        short['runs'] = [r for r in short['runs'] if r['run'] != 5]
        short['runs'].append(dict(run=9, case='N1', status='failed', error='timeout'))
        path.write_text(json.dumps(short))
        summary, problems = handoff.check_g6(path)
        self.assertTrue(any('N1 has 4 passed runs' in p for p in problems))
        self.assertEqual(summary['retained_failing_runs'], 1)
        self.assertEqual(summary['passed_runs_per_case']['N1'], 4)

    def test_identical_incomplete_manifests_cannot_qualify(self):
        m = handoff.stage7_1_manifest
        data = dict(kind=m.KIND, schema=m.SCHEMA,
                    source=dict(revision=self.revision, files_sha256='a'*64, dirty=False),
                    inputs={group: {} for group in ci.GROUPS},
                    rows=dict(linux_reference=dict(state=dict(files=[
                        dict(path='target/linux-ref/'+name, size=1, sha256='b'*64)
                        for name in m.LINUX_REF_FILES]))))
        data['qemu_binaries'] = {name: dict(path=name, sha256='c'*64) for name in m.QEMU_NAMES}
        data['inputs']['aarch64'] = dict(aarch64=dict(qemu='qemu-system-aarch64', qemu_sha256='c'*64))
        self.assertEqual(handoff.manifest_readiness(data, 'baseline'), [])
        broken = copy.deepcopy(data)
        del broken['qemu_binaries']['qemu-system-x86_64']
        broken['qemu_binaries']['qemu-system-aarch64']['sha256'] = 'd'*64
        self.assertEqual(handoff.manifest_readiness(broken, 'baseline'), [
            'baseline unresolved qemu_binaries.qemu-system-x86_64',
            'baseline QEMU identity differs from inputs.aarch64'])
        data['source']['dirty'] = True
        data['inputs']['bios'] = dict(error='missing')
        del data['inputs']['linux']
        data['rows']['linux_reference']['state']['files'].pop()
        problems = handoff.manifest_readiness(data, 'baseline')
        self.assertEqual(len(problems), 4)
        self.assertIn('baseline unresolved inputs.linux', problems)

    def test_manifest_check_reports_bad_paths_and_cli_exit_code(self):
        report = handoff.check(self.root, self.revision, candidate_manifest=self.root / 'nope')
        # nonexistent path is raised before the check helper, so call through main
        self.assertFalse(report['ok'])
        g6 = self.root / 'g6.json'
        g6.write_text(json.dumps(self.g6_manifest()))
        out = io.StringIO()
        with redirect_stdout(out):
            code = handoff.main(['check', '--repo', str(self.root), '--candidate', self.revision,
                                 '--ci-root', str(self.ci_root), '--g6-manifest', str(g6),
                                 '--json'])
        self.assertEqual(code, 0, out.getvalue())
        self.assertTrue(json.loads(out.getvalue())['ok'])
        self.write_run('bios', 'run-second')
        out = io.StringIO()
        with redirect_stdout(out):
            code = handoff.main(['check', '--repo', str(self.root), '--candidate', self.revision,
                                 '--ci-root', str(self.ci_root), '--g6-manifest', str(g6)])
        self.assertEqual(code, 1)
        self.assertIn('FAIL handoff-check', out.getvalue())
        out = io.StringIO()
        with redirect_stdout(out):
            code = handoff.main(['check', '--repo', str(self.root), '--candidate', self.revision,
                                 '--ci-root', str(self.ci_root), '--g6-manifest', str(g6),
                                 '--select', 'bios=run-ok'])
        self.assertEqual(code, 0, out.getvalue())
        self.assertIn('PASS handoff-check', out.getvalue())

    def test_empty_partial_and_incomplete_full_check_fail(self):
        self.assertFalse(handoff.check(self.root, self.revision)['ok'])
        for name in ('rust-toolchain.toml', 'lean/refinement/toolchain.lock.json'):
            target = self.root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, target)
        report = handoff.check(self.root, self.revision, ci_root=self.ci_root, complete=True)
        self.assertIn('bios: recorded steps differ from candidate CI plan', report['problems'])
        self.assertIn('complete check requires a clean candidate checkout', report['problems'])
        self.assertFalse(report['ok'])
        self.assertEqual(len(report['missing_inputs']), 5)
        self.assertIn('missing --baseline-manifest', report['problems'])
        with self.assertRaises(ValueError):
            handoff.parse_selections(['bios=a', 'bios=b'])

    def test_g6_rejects_duplicates_out_of_range_and_source_drift(self):
        path = self.root / 'g6.json'
        for variant in ('duplicate', 'range', 'dirty'):
            data = self.g6_manifest()
            if variant == 'duplicate':
                data['runs'].append(data['runs'][0])
            elif variant == 'range':
                data['runs'][0]['run'] = 6
            else:
                data['qualification']['source_stable'] = False
            path.write_text(json.dumps(data))
            self.assertTrue(handoff.check_g6(path)[1], variant)

    def test_g6_must_match_candidate_and_pass(self):
        path = self.root / 'g6.json'
        for override in (dict(source=dict(revision='other')), dict(status='failed')):
            path.write_text(json.dumps(self.g6_manifest(**override)))
            self.assertFalse(handoff.check(self.root, self.revision, g6_manifest=path)['ok'])

    def test_relative_repo_path_is_resolved(self):
        import os
        previous = os.getcwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(self.root)
        report = handoff.check(Path('.'), self.revision, ci_root=self.ci_root)
        self.assertTrue(report['ok'], report['problems'])
        self.assertTrue(report['scope_note'].startswith('handoff preparation check only'))


if __name__ == '__main__':
    unittest.main()
