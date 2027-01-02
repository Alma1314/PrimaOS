#!/usr/bin/env python3
"""Exercise evidence failure/identity rules with real child processes, no QEMU."""
import fcntl
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest
from contextlib import redirect_stdout
from unittest.mock import patch

sys.dont_write_bytecode = True
import bench_baseline
import ci
import package_evidence as pack

WORKFLOW = ci.ROOT / '.github/workflows/ci.yml'


def step_block(text, name):
    lines = text.splitlines()
    for index, line in enumerate(lines):
        if line.strip() == f'- name: {name}':
            indent = len(line) - len(line.lstrip())
            body = [line]
            for following in lines[index + 1:]:
                if (following.strip() and len(following) - len(following.lstrip()) <= indent
                        and following.lstrip().startswith('- ')):
                    break
                body.append(following)
            return '\n'.join(body)
    raise ValueError(f'missing step: {name}')


def job_block(text, name):
    lines = text.splitlines()
    start = next((index for index, line in enumerate(lines) if line == f'  {name}:'), None)
    if start is None:
        raise ValueError(f'missing job: {name}')
    body = [lines[start]]
    for following in lines[start + 1:]:
        if following.strip() and len(following) - len(following.lstrip()) <= 2:
            break
        body.append(following)
    return '\n'.join(body)


def workflow_errors(text, expected_groups):
    errors = []
    groups = re.findall(r'^\s*- group: (\w[\w-]*)\s*$', text, re.M)
    if len(groups) != len(set(groups)) or set(groups) != set(expected_groups):
        errors.append(f'matrix groups mismatch: {groups}')
    if 'continue-on-error' in text:
        errors.append('workflow masks failures with continue-on-error')
    if re.search(r'\|\|\s*(true|:|exit 0)', text):
        errors.append('workflow masks failures with shell fallback')
    if re.search(r':\s*write\b', text) or 'write-all' in text:
        errors.append('workflow requests write permission')
    if re.findall(r'permissions:\n((?:[ \t]+\w+:.*\n)+)', text) != ['  contents: read\n']:
        errors.append('permissions must be exactly contents: read')
    for ref in re.findall(r'^\s*(?:- )?uses:\s*(\S+)', text, re.M):
        if not re.fullmatch(r'[\w.-]+/[\w./-]+@[0-9a-f]{40}', ref):
            errors.append(f'unpinned action: {ref}')
    if 'persist-credentials: false' not in text:
        errors.append('checkout keeps credentials')
    try:
        runner = step_block(text, 'Prepare locked inputs and run group')
        if 'if:' in runner or 'continue-on-error' in runner:
            errors.append('group run step is conditional or masked')
        if "python3 scripts/ci.py '${{ matrix.group }}' --prepare --require-clean" not in runner:
            errors.append('group run command lost prepare/require-clean')
        g6 = step_block(text, 'Collect G6 candidates')
        if "if: matrix.group == 'linux' && inputs.baseline" not in g6:
            errors.append('G6 collection gate changed')
        if 'python3 scripts/bench_baseline.py --runs 5 --require-clean --out target/ci/g6' not in g6:
            errors.append('G6 collection command lost locked settings')
        if 'timeout-minutes:' not in g6:
            errors.append('G6 collection lacks step timeout')
        evidence = step_block(text, 'Retain validation evidence')
        if 'if: always()' not in evidence or 'path: target/ci/' not in evidence:
            errors.append('evidence retention must archive target/ci on all outcomes')
        smoke_job = job_block(text, 'smoke')
        smoke_step = step_block(text, 'Run extra smoke group')
        if 'if:' in smoke_step or 'continue-on-error' in smoke_step:
            errors.append('smoke run step is conditional or masked')
        if 'run: python3 scripts/ci.py smoke --prepare --require-clean' not in smoke_step:
            errors.append('smoke job must run the extra smoke group with prepare/require-clean')
        smoke_evidence = step_block(text, 'Retain smoke evidence')
        if ('if: always()' not in smoke_evidence or 'path: target/ci/' not in smoke_evidence
                or 'name: evidence-smoke-' not in smoke_evidence):
            errors.append('smoke evidence retention must archive target/ci on all outcomes')
        if 'timeout-minutes:' not in smoke_job:
            errors.append('smoke job lacks a timeout')
        if not re.search(r'^\s*- group: aarch64\n\s+packages: [^\n]*qemu-system-arm\b', text, re.M):
            errors.append('aarch64 matrix row must install qemu-system-arm')
    except ValueError as error:
        errors.append(str(error))
    if text.count('bench_baseline.py') != 1:
        errors.append('baseline collection command must appear exactly once')
    triggers = text.split('\npermissions:', 1)[0]
    if not re.search(r'workflow_dispatch:\n(?:[ \t]+[^\n]*\n)*?[ \t]+inputs:\n[ \t]+baseline:\n'
                     r'[ \t]+description: [^\n]+\n[ \t]+type: boolean\n[ \t]+default: false\n', triggers):
        errors.append('baseline input must default to false under workflow_dispatch')
    if ('timeout-minutes: 90' not in text or 'max-parallel: 2' not in text
            or 'fail-fast: false' not in text):
        errors.append('job limits changed')
    return errors


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix='prima-ci-test-')
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)
        (self.root / '.gitignore').write_text('target/\n')
        (self.root / 'rust-toolchain.toml').write_text('[toolchain]\nchannel="nightly-2026-07-30"\n')
        (self.root / 'source.txt').write_text('original')
        for args in [('init', '-q'), ('add', '.'), ('-c', 'user.name=CI Test', '-c', 'user.email=ci@example.invalid', 'commit', '-qm', 'fixture')]:
            subprocess.run(['git', '-C', str(self.root), *args], check=True)

    def execute(self, scripts, **options):
        return ci.run_group('host', [ci.step([sys.executable, '-c', source]) for source in scripts],
                            root=self.root, versions=False, **options)

    def test_failure_stops_commands_and_never_relabels_old_artifacts(self):
        directory = self.root / 'target/prima-os'
        directory.mkdir(parents=True)
        (directory / 'old.img').write_bytes(b'old evidence')
        result, path = self.execute(['raise SystemExit(7)', 'open("target/should-not-run", "w").close()'])
        self.assertEqual(result['status'], 'failed')
        self.assertEqual([s['exit_code'] for s in result['steps']], [7])
        self.assertEqual(result['artifacts'], [])
        self.assertFalse((self.root / 'target/should-not-run').exists())
        self.assertEqual(json.loads(path.read_text())['status'], 'failed')

    def test_success_records_only_new_outputs_and_preserves_earlier_results(self):
        failed, old_path = self.execute(['raise SystemExit(3)'])
        directory = self.root / 'target/prima-os'
        directory.mkdir(parents=True)
        (directory / 'old.img').write_bytes(b'old')
        (directory / 'gate-probe').mkdir()
        (directory / 'gate-probe/old.img').write_bytes(b'old probe')
        result, new_path = self.execute([
            'from pathlib import Path; Path("target/prima-os/new.img").write_bytes(b"new"); '
            'Path("target/prima-os/gate-probe/new.img").write_bytes(b"probe")'])
        self.assertEqual(failed['status'], 'failed')
        self.assertNotEqual(old_path, new_path)
        self.assertEqual(json.loads(old_path.read_text())['status'], 'failed')
        self.assertEqual(result['status'], 'passed')
        self.assertEqual(result['steps'][0]['log_identity']['sha256'], ci.digest(new_path.parent / '00.log'))
        self.assertEqual(result['artifacts'], [
            dict(path='target/prima-os/gate-probe/new.img', size=5, sha256=hashlib.sha256(b'probe').hexdigest()),
            dict(path='target/prima-os/new.img', size=3, sha256=hashlib.sha256(b'new').hexdigest())])

    def test_retained_bytes_survive_overwrite_and_capture_failure_blocks_pass(self):
        image = self.root / 'target/prima-os/new.img'
        image.parent.mkdir(parents=True)
        command = 'open("target/prima-os/new.img", "wb").write(b"first")'
        result, _ = self.execute([command], retain=True)
        self.assertEqual(result['status'], 'passed')
        saved = self.root / 'target/ci-artifacts' / result['artifacts'][0]['sha256']
        image.write_bytes(b'next')
        self.assertEqual(saved.read_bytes(), b'first')
        with patch.object(ci.shutil, 'copyfile', side_effect=OSError('disk full')):
            result, _ = self.execute([command.replace('first', 'failed')], retain=True)
        self.assertEqual(result['status'], 'failed')
        self.assertEqual(result['artifacts'], [])
        self.assertEqual(list(saved.parent.iterdir()), [saved])

    def test_environment_pollution_is_removed_for_each_command(self):
        with patch.dict(os.environ, PRIMA_GATE_CASE='G4', PRIMA_STAGE6_DOMAINS='1',
                        PRIMA_LINUX_ELF='/wrong/elf', RUSTFLAGS='wrong-flags', CARGO_BUILD_JOBS='99',
                        LAKE_NO_CACHE='false', MATHLIB_NO_CACHE_ON_UPDATE='0'):
            keys = [*ci.SELECTORS, 'CARGO_BUILD_JOBS', 'RUSTUP_TOOLCHAIN',
                    'LAKE_NO_CACHE', 'MATHLIB_NO_CACHE_ON_UPDATE']
            result, path = self.execute([f'import json, os; print(json.dumps({{k:os.environ[k] for k in {keys!r} if k in os.environ}}))'])
        observed = json.loads((path.parent / result['steps'][0]['log']).read_text())
        for key in ci.SELECTORS:
            self.assertNotIn(key, observed)
        self.assertEqual(observed['CARGO_BUILD_JOBS'], '2')
        self.assertEqual(observed['RUSTUP_TOOLCHAIN'], 'nightly-2026-07-30')
        self.assertEqual(observed['LAKE_NO_CACHE'], 'true')
        self.assertEqual(observed['MATHLIB_NO_CACHE_ON_UPDATE'], '1')
        gate = ci.commands('gate')
        self.assertEqual(gate[0]['env'], {})
        self.assertEqual(len(gate), 9)
        self.assertEqual([g['env'] for g in gate[-5:]],
                         [{'PRIMA_GATE_CASE': c} for c in ('G4', 'G5', 'N1', 'I1', 'C1')])
        linux = ci.commands('linux')
        self.assertEqual(len(linux), 12)
        self.assertEqual(linux[1]['argv'][-1], 'test-linux-dyn')
        self.assertEqual(linux[1]['env'], linux[0]['env'])
        self.assertEqual(linux[0]['argv'][-1], 'test-linux')
        self.assertIn('libos_benchmark', linux[-2]['argv'])
        self.assertIn('libos-bench', linux[-1]['argv'])
        self.assertEqual(linux[-1]['argv'][-1], 'test-libos-bench')
        self.assertEqual(linux[0]['env'], linux[-1]['env'])

    def test_guest_logs_survive_overwrite_and_failure_without_collecting_stale_logs(self):
        directory = self.root / 'target/prima-os'
        directory.mkdir(parents=True)
        (directory / 'stale.log').write_bytes(b'old')
        scripts = ['from pathlib import Path; Path("target/prima-os/guest.log").write_bytes(b"first"); '
                   'Path("target/prima-os/link.log").symlink_to("../../source.txt")',
                   'from pathlib import Path; Path("target/prima-os/guest.log").write_bytes(b"failure"); raise SystemExit(7)']
        result, path = self.execute(scripts)
        self.assertEqual(result['status'], 'failed')
        self.assertEqual(result['artifacts'], [])
        for record, expected in zip(result['steps'], (b'first', b'failure')):
            self.assertEqual(len(record['traces']), 1)
            trace = record['traces'][0]
            self.assertEqual(trace['source'], 'target/prima-os/guest.log')
            self.assertEqual((path.parent / trace['path']).read_bytes(), expected)
            self.assertEqual(trace['sha256'], hashlib.sha256(expected).hexdigest())
            self.assertEqual(trace['size'], len(expected))
        self.assertEqual([s['status'] for s in result['steps']], ['passed', 'failed'])

    def test_guest_log_archive_error_cannot_pass(self):
        (self.root / 'target/prima-os').mkdir(parents=True)
        with patch('ci.shutil.copyfile', side_effect=OSError('archive write denied')):
            result, _ = self.execute([
                'from pathlib import Path; Path("target/prima-os/guest.log").write_bytes(b"new")'])
        self.assertEqual(result['status'], 'failed')
        self.assertIn('archive write denied', result['error'])
        self.assertEqual(result['steps'][0]['traces'], [])
        self.assertEqual(result['steps'][0]['status'], 'passed')
        self.assertEqual(result['steps'][0]['exit_code'], 0)

    def test_source_change_and_dirty_ci_checkout_cannot_pass(self):
        result, _ = self.execute(['open("source.txt", "w").write("changed")'])
        self.assertEqual(result['status'], 'failed')
        self.assertIn('source changed', result['error'])
        result, _ = self.execute(['raise SystemExit(0)'], require_clean=True)
        self.assertEqual(result['status'], 'failed')
        self.assertEqual(result['steps'], [])

    def test_timeout_terminates_child_group(self):
        # Use a shell rather than Python so a slow interpreter startup cannot
        # consume the whole budget before the child PID is recorded.
        source = 'echo waiting; sleep 60 & echo $! > target/child.pid; sleep 60'
        result, _ = ci.run_group('host', [ci.step(['/bin/sh', '-c', source])],
                                 root=self.root, versions=False, budget=2.0)
        self.assertEqual(result['status'], 'timed_out')
        self.assertEqual(result['steps'][0]['exit_code'], 124)
        self.assertEqual(result['steps'][0]['timeout_tail'], 'waiting\n')
        self.assertLessEqual(result['steps'][0]['remaining_seconds_at_start'], 2)
        child = int((self.root / 'target/child.pid').read_text())
        status = Path(f'/proc/{child}/stat')
        if status.exists():
            self.assertEqual(status.read_text().split()[2], 'Z')  # dead; init owns reaping

    def test_second_group_and_corrupt_cache_fail_closed(self):
        (self.root / 'target').mkdir()
        with (self.root / 'target/ci-run.lock').open('a+b') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            result, _ = self.execute(['raise SystemExit(0)'])
        self.assertEqual(result['status'], 'failed')
        self.assertEqual(result['steps'], [])
        cached = self.root / 'target/input'
        cached.write_bytes(b'corrupt')
        with patch('urllib.request.urlopen') as network:
            with self.assertRaisesRegex(ValueError, 'hash mismatch'):
                ci.checked_download('https://example.invalid/input', cached, '0' * 64)
        network.assert_not_called()
        self.assertEqual(cached.read_bytes(), b'corrupt')

    def test_platform_check_rejects_missing_kernel(self):
        import check_workspaces as workspaces
        root = 'arch/x86_64'
        members = {workspaces.ROOT / root / name for name in workspaces.MEMBERS[root] if name != 'kernel'}
        with self.assertRaisesRegex(ValueError, 'kernel'):
            workspaces.verify_members(root, members)

    def test_host_group_runs_benchmark_stats_tests(self):
        commands = [' '.join(item['argv']) for item in ci.commands('host', self.root)]
        self.assertTrue(any(command.endswith('scripts/test_bench_stats.py') for command in commands))

    def test_domains_checks_session_reclamation_and_device_revocation(self):
        steps = ci.commands('domains', self.root)
        self.assertEqual([step['argv'][-4:] for step in steps[1:3]], [
            ['--features', 'revoke-probe', '--', 'test-revoke'],
            ['--features', 'iommu-probe', '--', 'test-iommu'],
        ])

    def test_domains_runs_dynamic_recovery_reset_and_persistent_boot(self):
        steps = ci.commands('domains', self.root)
        self.assertEqual([step['argv'][-1] for step in steps[3:8]],
                         ['test-dyn', 'test-crash-points', 'test-manager-recovery', 'test-virtio-net', 'test-boot-disk'])

    def test_domains_exercises_guest_quota_exhaustion(self):
        steps = ci.commands('domains', self.root)
        self.assertEqual(steps[8]['argv'][-4:], ['--features', 'disk-test', '--', 'test-storage'])
        self.assertEqual(steps[8]['env'], {})

    def test_domains_runs_supervisor_death_budget_and_handoff_regressions(self):
        steps = ci.commands('domains', self.root)
        expected = [
            ('service-supervisor', 'test-supervisor'),
            ('service-supervisor', 'test-supervisor-death'),
            ('service-supervisor', 'test-supervisor-crash'),
            ('supervisor-restart', 'test-supervisor-restart'),
            ('supervisor-store', 'test-supervisor-store'),
            ('supervisor-store-restart', 'test-supervisor-store-restart'),
            ('supervisor-store-restart', 'test-supervisor-release'),
            ('driver-death', 'test-driver-death'),
        ]
        self.assertEqual(len(steps), 9 + len(expected))
        for step, (feature, verb) in zip(steps[9:], expected):
            self.assertEqual(step['argv'][4:8], ['run', '--locked', '-p', 'xtask'])
            self.assertEqual(step['argv'][-4:], ['--features', feature, '--', verb])
            self.assertEqual(step['argv'][:4], ['rustup', 'run', 'nightly-2026-07-30', 'cargo'])
            self.assertIn('--locked', step['argv'])
            self.assertEqual(step['env'], {})
            self.assertEqual(step['cwd'], '.')

    def test_group_budgets_are_frozen_and_domains_doubling_is_explicit(self):
        self.assertEqual(ci.BUDGETS, dict(aarch64=900, host=900, lint=900, docs=300, bios=2400, linux=1800,
                                          gate=1200, **{'gate-audit': 1200}, domains=3600, formal=3600,
                                          smoke=600))
        self.assertEqual(set(ci.BUDGETS), set(ci.GROUPS))
        self.assertTrue(all(type(value) is int and value > 0 for value in ci.BUDGETS.values()))
        self.assertEqual(pack.GROUPS, set(ci.GROUPS) - {'smoke'})
        self.assertEqual(len(pack.GROUPS), 10)
        self.assertEqual(ci.IMAGE_GROUPS, {'bios', 'linux', 'gate', 'gate-audit', 'domains', 'smoke'})

    def test_smoke_extra_group_plan_and_artifact_gate(self):
        steps = ci.commands('smoke', self.root)
        self.assertEqual([step['argv'][-1] for step in steps], ['W5', 'compat'])
        self.assertIn('test-process', steps[0]['argv'])
        self.assertEqual([step['env'] for step in steps], [{}, {}])
        self.assertNotIn('smoke', pack.GROUPS)
        with patch('ci.input_identity', return_value={}):
            missing, _ = ci.run_group('smoke', [ci.step([sys.executable, '-c', 'pass'])],
                                      root=self.root, versions=False)
        self.assertEqual(missing['status'], 'failed')
        self.assertIn('artifact identity', missing['error'])
        with patch('ci.input_identity', return_value={}):
            produced, _ = ci.run_group('smoke', [ci.step([
                sys.executable, '-c',
                'from pathlib import Path; Path("target/prima-os").mkdir(parents=True, exist_ok=True); '
                'Path("target/prima-os/smoke.img").write_bytes(b"img")'])],
                root=self.root, versions=False)
        self.assertEqual(produced['status'], 'passed')
        self.assertEqual([a['path'] for a in produced['artifacts']], ['target/prima-os/smoke.img'])

    def test_aarch64_plan_and_missing_qemu_fails_explicitly(self):
        steps = ci.commands('aarch64', self.root)
        self.assertEqual(len(steps), 3)
        self.assertEqual(steps[0]['argv'][-1], 'aarch64-unknown-none-softfloat')
        self.assertIn('lint', steps[1]['argv'])
        self.assertIn('--arch', steps[1]['argv'])
        self.assertIn('test', steps[2]['argv'])
        self.assertIn('--arch', steps[2]['argv'])
        with patch.dict(os.environ, {'PRIMA_QEMU_AARCH64': ''}), patch('ci.shutil.which', return_value=None):
            with self.assertRaisesRegex(ValueError, 'qemu-system-aarch64'):
                ci.input_identity('aarch64', self.root)
            result, _ = ci.run_group('aarch64', [ci.step([sys.executable, '-c', 'pass'])],
                                     root=self.root, versions=False)
        self.assertEqual(result['status'], 'failed')
        self.assertIn('qemu-system-aarch64', result['error'])
        self.assertEqual(result['steps'], [])
        missing = self.root / 'missing-qemu'
        with patch.dict(os.environ, {'PRIMA_QEMU_AARCH64': str(missing)}):
            with self.assertRaisesRegex(ValueError, 'is not a file'):
                ci.input_identity('aarch64', self.root)
        qemu = self.root / 'fake-qemu'
        qemu.write_text('#!/bin/sh\nexit 0\n')
        with patch.dict(os.environ, {'PRIMA_QEMU_AARCH64': str(qemu)}):
            identity = ci.input_identity('aarch64', self.root)
            self.assertEqual(identity, {'aarch64': {
                'qemu': str(qemu), 'qemu_sha256': ci.digest(qemu),
                'target': 'aarch64-unknown-none-softfloat'}})
            result, _ = ci.run_group('aarch64', [ci.step([sys.executable, '-c', 'pass'])],
                                     root=self.root, versions=False)
        self.assertEqual(result['status'], 'passed')
        self.assertEqual(result['inputs'], identity)

    def test_aarch64_override_binds_qemu_version_hash_and_image_identities(self):
        qemu = self.root / 'fake-qemu'
        qemu.write_text('#!/bin/sh\necho "QEMU emulator version 8.2.2"\n')
        qemu.chmod(0o755)
        calls = []

        def fake_run(argv, **options):
            calls.append(argv)
            return subprocess.CompletedProcess(argv, 0, 'QEMU emulator version 8.2.2\n', '')

        with patch.dict(os.environ, {'PRIMA_QEMU_AARCH64': str(qemu)}):
            with patch('ci.subprocess.run', side_effect=fake_run):
                tools = ci.tool_identity(ci.environment(self.root))['tools']
            self.assertIn([str(qemu), '--version'], calls)
            self.assertEqual(tools['qemu-system-aarch64'],
                             {'exit_code': 0, 'version': 'QEMU emulator version 8.2.2'})
            result, _ = ci.run_group('aarch64', [ci.step([
                sys.executable, '-c',
                'from pathlib import Path; d = Path("target/prima-os/aarch64-target/'
                'aarch64-unknown-none-softfloat/release"); d.mkdir(parents=True, exist_ok=True); '
                '(d / "prima-aarch64-kernel").write_bytes(b"kernel"); '
                '(d / "prima-aarch64-probe").write_bytes(b"probe")'])],
                root=self.root, versions=False)
        self.assertEqual(result['status'], 'passed')
        self.assertEqual(result['inputs']['aarch64']['qemu_sha256'], ci.digest(qemu))
        self.assertEqual(result['artifacts'], [
            dict(path='target/prima-os/aarch64-target/aarch64-unknown-none-softfloat/release/'
                      'prima-aarch64-kernel', size=6, sha256=hashlib.sha256(b'kernel').hexdigest()),
            dict(path='target/prima-os/aarch64-target/aarch64-unknown-none-softfloat/release/'
                      'prima-aarch64-probe', size=5, sha256=hashlib.sha256(b'probe').hexdigest())])

    def test_aarch64_preparation_requires_qemu_and_installs_target(self):
        (self.root / 'rust-toolchain.toml').write_text(
            '[toolchain]\nchannel="nightly-2026-07-30"\ncomponents=["rust-src"]\n'
            'targets=["x86_64-unknown-none"]\n')
        with patch.dict(os.environ, {'PRIMA_QEMU_AARCH64': ''}), patch('ci.shutil.which', return_value=None):
            with patch('subprocess.run') as command:
                with self.assertRaisesRegex(ValueError, 'qemu-system-aarch64'):
                    ci.prepare('aarch64', self.root)
                command.assert_not_called()
        qemu = self.root / 'fake-qemu'
        qemu.write_text('#!/bin/sh\nexit 0\n')
        with patch.dict(os.environ, {'PRIMA_QEMU_AARCH64': str(qemu)}), patch('subprocess.run') as command:
            ci.prepare('aarch64', self.root)
        self.assertEqual([call.args[0] for call in command.call_args_list], [
            ['rustup', 'toolchain', 'install', 'nightly-2026-07-30', '--no-self-update', '--profile', 'minimal',
             '--component', 'rust-src', '--target', 'x86_64-unknown-none'],
            ['cargo', 'fetch', '--locked'],
            ['rustup', 'target', 'add', '--toolchain', 'nightly-2026-07-30', 'aarch64-unknown-none-softfloat'],
        ])

    def test_every_domains_step_failure_blocks_acceptance(self):
        plan = ci.commands('domains', self.root)
        self.assertEqual(len(plan), 17)
        with patch('ci.input_identity', return_value={}):
            for index in range(len(plan)):
                calls = []

                def run_step(item, root, env, log, timeout, fail=index):
                    calls.append(item['argv'][-1])
                    log.write_bytes(b'fixture step\n')
                    return 9 if len(calls) - 1 == fail else 0

                with patch('ci.run_step', side_effect=run_step):
                    result, path = ci.run_group('domains', plan, root=self.root, versions=False)
                self.assertEqual(result['status'], 'failed', index)
                self.assertEqual(len(result['steps']), index + 1)
                self.assertEqual(result['artifacts'], [])
                self.assertEqual(json.loads(path.read_text())['status'], 'failed')

    def test_failing_step_never_publishes_new_artifact(self):
        result, _ = self.execute([
            'from pathlib import Path; Path("target/prima-os").mkdir(parents=True, exist_ok=True); '
            'Path("target/prima-os/new.img").write_bytes(b"produced before failure"); raise SystemExit(9)'])
        self.assertEqual(result['status'], 'failed')
        self.assertEqual(result['artifacts'], [])
        self.assertEqual([s['status'] for s in result['steps']], ['failed'])

    def test_image_group_pass_requires_new_artifact_identity(self):
        with patch('ci.input_identity', return_value={}):
            result, _ = ci.run_group('domains', [ci.step([sys.executable, '-c', 'pass'])],
                                     root=self.root, versions=False)
            self.assertEqual(result['status'], 'failed')
            self.assertIn('artifact identity', result['error'])
            result, _ = ci.run_group('domains', [ci.step([
                sys.executable, '-c',
                'from pathlib import Path; Path("target/prima-os").mkdir(parents=True, exist_ok=True); '
                'Path("target/prima-os/fresh.img").write_bytes(b"img")'])],
                root=self.root, versions=False)
        self.assertEqual(result['status'], 'passed')
        self.assertEqual([a['path'] for a in result['artifacts']], ['target/prima-os/fresh.img'])

    def test_input_identity_failure_blocks_before_commands(self):
        with patch('ci.input_identity', side_effect=ValueError('input hash mismatch: busybox')):
            result, _ = ci.run_group('linux', [ci.step([sys.executable, '-c', 'raise SystemExit(0)'])],
                                     root=self.root, versions=False)
        self.assertEqual(result['status'], 'failed')
        self.assertIn('input hash mismatch', result['error'])
        self.assertEqual(result['steps'], [])

    def test_input_reverification_after_commands_blocks_pass(self):
        with patch('ci.input_identity', side_effect=[{}, ValueError('input hash mismatch: busybox')]):
            result, _ = ci.run_group('host', [ci.step([sys.executable, '-c', 'pass'])],
                                     root=self.root, versions=False)
        self.assertEqual(result['status'], 'failed')
        self.assertIn('input hash mismatch', result['error'])
        self.assertEqual([s['status'] for s in result['steps']], ['passed'])
        self.assertEqual(result['artifacts'], [])

    def test_ci_feature_selectors_exist_in_xtask(self):
        features = tomllib.loads((ci.ROOT / 'xtask/Cargo.toml').read_text())['features']
        for group in ci.GROUPS:
            for item in ci.commands(group, ci.ROOT):
                if '--features' in item['argv']:
                    feature = item['argv'][item['argv'].index('--features') + 1]
                    for name in feature.split(","):
                        self.assertIn(name, features, (group, name))

    def test_workflow_matrix_pins_permissions_and_failure_blocking(self):
        text = WORKFLOW.read_text()
        self.assertEqual(workflow_errors(text, pack.GROUPS), [])
        self.assertEqual(len(pack.GROUPS), 10)
        self.assertEqual(set(re.findall(r'^\s*- group: (\w[\w-]*)\s*$', text, re.M)), pack.GROUPS)

    def test_workflow_gate_counterexamples_are_rejected(self):
        text = WORKFLOW.read_text()
        mutations = {
            'continue-on-error': text.replace('timeout-minutes: 90', 'timeout-minutes: 90\n    continue-on-error: true'),
            'g6 condition': text.replace("if: matrix.group == 'linux' && inputs.baseline", "if: matrix.group == 'linux'"),
            'g6 runs': text.replace('--runs 5 --require-clean', '--runs 1 --require-clean'),
            'g6 clean': text.replace('--runs 5 --require-clean', '--runs 5'),
            'write permission': text.replace('contents: read', 'contents: write'),
            'unpinned action': text.replace('actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683', 'actions/checkout@v4'),
            'missing group': text.replace('          - group: formal\n', ''),
            'baseline default': text.replace('        default: false', '        default: true'),
            'shell fallback': text.replace(
                "run: python3 scripts/ci.py '${{ matrix.group }}' --prepare --require-clean",
                "run: python3 scripts/ci.py '${{ matrix.group }}' --prepare --require-clean || true"),
            'smoke command': text.replace(
                'run: python3 scripts/ci.py smoke --prepare --require-clean',
                'run: python3 scripts/ci.py smoke --require-clean'),
            'smoke conditional': text.replace(
                '      - name: Run extra smoke group\n        run:',
                '      - name: Run extra smoke group\n        if: false\n        run:'),
            'smoke evidence': text.replace(
                'name: evidence-smoke-${{ github.run_id }}-${{ github.run_attempt }}',
                'name: evidence-smoke'),
            'aarch64 qemu package': text.replace(
                'packages: qemu-system-arm', 'packages: qemu-system-x86'),
        }
        for name, mutated in mutations.items():
            with self.subTest(name=name):
                self.assertNotEqual(mutated, text, name)
                self.assertNotEqual(workflow_errors(mutated, pack.GROUPS), [], name)

    def test_bios_runs_smp_witnesses_and_leaves_default_image_last(self):
        commands = [item['argv'] for item in ci.commands('bios', self.root)]
        self.assertEqual([argv[-4:] for argv in commands[:-1]], [
            ['--features', 'smp-runtime', '--', 'test-smp-runtime'],
            ['--features', 'smp-stress', '--', 'test-smp-stress'],
            ['--features', 'shootdown-probe', '--', 'test-shootdown'],
        ])
        self.assertEqual(commands[-1][-3:], ['xtask', '--', 'test'])

    def test_host_group_exercises_smp_queue_and_frame_ownership(self):
        commands = [item['argv'] for item in ci.commands('host', self.root)]
        smp = [argv for argv in commands if 'smp-stress' in argv]
        self.assertEqual(len(smp), 1)
        self.assertIn('prima-x86_64-kernel', smp[0])
        self.assertIn('--test-threads=1', smp[0])

    def test_linux_group_runs_dual_personality_checks_with_pinned_elf(self):
        steps = ci.commands('linux', self.root)
        checks = [item for item in steps if any(
            arg == 'abi-joint' or arg.startswith('linux-proxy-lean') for arg in item['argv'])]
        self.assertEqual([(item['argv'][-3], item['argv'][-1]) for item in checks], [
            ('linux-proxy-lean', 'test-abi-routes'),
            ('linux-proxy-lean', 'test-abi-isolation'),
            ('linux-proxy-lean,smp-runtime', 'test-abi-isolation'),
            ('linux-proxy-lean,store-restart', 'test-abi-isolation'),
            ('linux-proxy-lean,store-restart', 'test-abi-crash'),
            ('abi-joint', 'test-abi-joint'),
            ('linux-proxy-lean', 'test-abi-whitelist'),
            ('linux-proxy-lean', 'test-linux-proxy'),
        ])
        for item in checks:
            self.assertEqual(item['env']['PRIMA_LINUX_ELF'],
                             str(self.root / 'target/ci-inputs/busybox/usr/bin/busybox'))

    def test_formal_group_builds_and_audits_quota_checks(self):
        lock = self.root / 'lean/refinement/toolchain.lock.json'
        lock.parent.mkdir(parents=True)
        lock.write_text(json.dumps({'lean': 'lean-test', 'rust': 'rust-test'}))
        commands = [' '.join(item['argv']) for item in ci.commands('formal', self.root)]
        expected = ('Audit', 'AuditArchive', 'AuditQuery', 'AuthoritySlot', 'Container',
                    'Cow', 'CpuQuota', 'DmaQuiesce', 'Drop',
                    'Incarnation', 'KernelHandleTable', 'Memseg', 'Move', 'Quota', 'QuotaPool',
                    'RecoveryDedup', 'RecoveryUnknown', 'RecoveryWAL', 'Revoke', 'SpaceQuota',
                    'Subscription', 'Supervisor', 'Tlb')
        self.assertEqual([command.rsplit('Checks/', 1)[-1][:-5] for command in commands
                          if 'Checks/' in command], list(expected))
        for name in expected:
            self.assertTrue(
                any(command.endswith(f'Checks/{name}.lean') for command in commands),
                name)

    def test_formal_bundle_is_published_only_after_hash_verification(self):
        archive = self.root / 'bundle.tar.gz'
        payload = self.root / 'tool'
        payload.write_bytes(b'pinned formal tool')
        with tarfile.open(archive, 'w:gz') as bundle:
            bundle.add(payload, arcname='tool')
        expected = hashlib.sha256(payload.read_bytes()).hexdigest()
        destination = self.root / 'target/aeneas'
        with self.assertRaisesRegex(ValueError, 'hash mismatch'):
            ci.extract_verified(archive, destination, {'tool': '0' * 64})
        self.assertFalse(destination.exists())
        ci.extract_verified(archive, destination, {'tool': expected})
        self.assertEqual((destination / 'tool').read_bytes(), b'pinned formal tool')

    def test_checkout_rejects_dirty_input_without_resetting_it(self):
        destination = self.root / 'target/snapshot'
        ci.checked_checkout(self.root.as_uri(), destination, ci.git_output(self.root, 'rev-parse', 'HEAD'))
        (destination / 'source.txt').write_text('local changes')
        with self.assertRaisesRegex(ValueError, 'mismatch'):
            ci.checked_checkout(self.root.as_uri(), destination, ci.git_output(self.root, 'rev-parse', 'HEAD'))
        self.assertEqual((destination / 'source.txt').read_text(), 'local changes')

    def test_formal_missing_dependencies_fail_without_downloading(self):
        lock = self.root / 'lean/refinement'
        lock.mkdir(parents=True)
        (lock / 'toolchain.lock.json').write_text(json.dumps({'binaries': {}}))
        (lock / 'lake-manifest.json').write_text(json.dumps({'packages': [dict(
            type='git', name='mathlib', url='https://example.invalid/mathlib', rev='0' * 40)]}))
        (self.root / 'scripts').mkdir()
        (self.root / 'scripts/ci-inputs.lock.json').write_text('{}')
        with patch('subprocess.run') as command:
            with self.assertRaisesRegex(ValueError, 'missing formal dependency'):
                ci.input_identity('formal', self.root)
        command.assert_not_called()
        backend = self.root / 'target/backend'
        backend.mkdir(parents=True)
        (backend / 'Main.lean').write_text('public import Mathlib.Data.Nat.Basic\nimport Aeneas.Std\n')
        cached = backend / '.lake'
        cached.mkdir()
        (cached / 'Ignored.lean').write_text('import Mathlib\n')
        self.assertEqual(ci.formal_cache_roots(backend), ['Mathlib.Data.Nat.Basic'])

    def test_preparation_builds_nested_bootloader_inputs_before_offline_commands(self):
        (self.root / 'rust-toolchain.toml').write_text(
            '[toolchain]\nchannel="nightly-2026-07-30"\ncomponents=["rust-src"]\n'
            'targets=["x86_64-unknown-none", "x86_64-unknown-uefi"]\n')
        (self.root / 'scripts').mkdir()
        (self.root / 'scripts/ci-inputs.lock.json').write_text('{}')
        for group in ('host', 'lint'):
            with self.subTest(group=group), patch('subprocess.run') as command:
                ci.prepare(group, self.root)
                self.assertEqual([call.args[0] for call in command.call_args_list][1:], [
                    ['cargo', 'fetch', '--locked'],
                    ['cargo', 'build', '--locked', '--package', 'bootloader'],
                ])
                for call in command.call_args_list:
                    self.assertEqual(call.kwargs['env']['CARGO_NET_OFFLINE'], 'false')
                    self.assertEqual(call.kwargs['cwd'], self.root)
            self.assertEqual(ci.environment(self.root)['CARGO_NET_OFFLINE'], 'true')
        with patch('subprocess.run') as command:
            ci.prepare('docs', self.root)
        command.assert_not_called()


class PackageGateTests(unittest.TestCase):
    """Ten-group evidence bundle gates locked next to the CI runner tests."""

    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix='prima-ci-package-')
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        for name in (*pack.LICENSES, *pack.MPL_FILES):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes((pack.ROOT / name).read_bytes())
        (self.root / '.gitignore').write_text('target/\n')
        (self.root / 'source.txt').write_text('original')
        for args in [('init', '-q'), ('add', '.'), ('-c', 'user.name=CI Test', '-c', 'user.email=ci@example.invalid',
                                                       'commit', '-qm', 'fixture')]:
            subprocess.run(['git', '-C', str(self.root), *args], check=True)
        self.source = ci.source_identity(self.root)
        self.evidence = self.root / 'target/evidence'
        for group in pack.GROUPS:
            directory = self.evidence / group
            directory.mkdir(parents=True)
            (directory / '00.log').write_bytes(b'passed command\n')
            (directory / 'traces').mkdir()
            trace = directory / 'traces/guest.log'
            trace.write_bytes(b'raw guest receipt\n')
            manifest = dict(
                schema_version=1, group=group, status='passed', source=self.source,
                steps=[dict(status='passed', exit_code=0, argv=['cargo', 'test'], log='00.log',
                            log_identity=pack.identity((directory / '00.log').read_bytes()),
                            traces=[dict(path='traces/guest.log', source='target/prima-os/guest.log',
                                         **pack.identity(trace.read_bytes()))])],
                artifacts=[dict(path='target/prima-os/final.img', size=5, sha256='a' * 64)])
            (directory / 'result.json').write_bytes(pack.encoded(manifest))

    def package(self, name):
        return pack.package(self.root, self.evidence, self.source['revision'], self.root / f'target/{name}.tar.gz')

    def test_evidence_package_requires_exactly_ten_groups_and_rejects_smoke(self):
        manifest = self.package('complete')
        self.assertEqual(set(manifest['groups']), pack.GROUPS)
        self.assertEqual(pack.verify(self.root, self.root / 'target/complete.tar.gz'), manifest)
        for group in sorted(pack.GROUPS):
            saved = (self.evidence / group / 'result.json').read_bytes()
            (self.evidence / group / 'result.json').unlink()
            with self.subTest(missing=group):
                with self.assertRaisesRegex(ValueError, 'exactly ten'):
                    self.package(f'missing-{group}')
            (self.evidence / group / 'result.json').write_bytes(saved)
        smoke = self.evidence / 'smoke'
        smoke.mkdir()
        host = json.loads((self.evidence / 'host/result.json').read_text())
        host['group'] = 'smoke'
        (smoke / 'result.json').write_bytes(pack.encoded(host))
        (smoke / '00.log').write_bytes((self.evidence / 'host/00.log').read_bytes())
        (smoke / 'traces').mkdir()
        (smoke / 'traces/guest.log').write_bytes((self.evidence / 'host/traces/guest.log').read_bytes())
        with self.assertRaises(ValueError):
            self.package('smoke')

    def test_evidence_package_rejects_wrong_identity_and_image_group_gaps(self):
        host = self.evidence / 'host/result.json'
        original = json.loads(host.read_text())
        for change in ('revision', 'files_sha256', 'dirty'):
            manifest = json.loads(json.dumps(original))
            if change == 'revision':
                manifest['source']['revision'] = 'f' * 40
            elif change == 'files_sha256':
                manifest['source']['files_sha256'] = '0' * 64
            else:
                manifest['source']['dirty'] = True
            host.write_bytes(pack.encoded(manifest))
            with self.subTest(change=change):
                with self.assertRaises(ValueError):
                    self.package(f'wrong-{change}')
        host.write_bytes(pack.encoded(original))
        log = self.evidence / 'linux/00.log'
        saved = log.read_bytes()
        log.write_bytes(b'forged command log\n')
        with self.assertRaisesRegex(ValueError, 'command log identity'):
            self.package('forged-log')
        log.write_bytes(saved)
        domains = self.evidence / 'domains/result.json'
        original_domains = json.loads(domains.read_text())
        manifest = json.loads(json.dumps(original_domains))
        manifest['artifacts'] = []
        domains.write_bytes(pack.encoded(manifest))
        with self.assertRaisesRegex(ValueError, 'artifact identity'):
            self.package('no-domains-artifact')
        domains.write_bytes(pack.encoded(original_domains))
        aarch64 = self.evidence / 'aarch64/result.json'
        original_aarch64 = json.loads(aarch64.read_text())
        manifest = json.loads(json.dumps(original_aarch64))
        manifest['artifacts'] = []
        aarch64.write_bytes(pack.encoded(manifest))
        packaged = self.package('no-aarch64-artifact')
        self.assertEqual(pack.verify(self.root, self.root / 'target/no-aarch64-artifact.tar.gz'), packaged)
        self.assertEqual(packaged['groups']['aarch64']['artifact_identities'], [])


def native_log(base=1000, hz=1000):
    lines = [f'S7NATIVE|samples=128;hz={hz};boundary=user-wrapper;number=7;task=2;gate=0;verified=1']
    lines += [f'S7NTIME|{i};{base};{base + 10 + i};2' for i in range(128)]
    return '\n'.join(lines) + '\n'


class G6EligibilityTests(unittest.TestCase):
    """Lock the G6 baseline qualification gate so it cannot be relaxed silently."""

    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix='prima-g6-eligibility-')
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        (self.root / '.gitignore').write_text('target/\n')
        (self.root / 'rust-toolchain.toml').write_text('[toolchain]\nchannel="nightly-test"\n')
        (self.root / 'source.txt').write_text('fixture')
        for args in [('init', '-q'), ('add', '.'), ('-c', 'user.name=G6 Test', '-c', 'user.email=ci@example.invalid',
                                                       'commit', '-qm', 'fixture')]:
            subprocess.run(['git', '-C', str(self.root), *args], check=True)
        self.environment = dict(
            runner_image='ubuntu-24.04', cpu_model='fixture-cpu',
            tools={name: {'exit_code': 0} for name in ('rustc', 'cargo', 'qemu-system-x86_64')})

    def collect(self, name, runs=5, versioned=True, drift=False, allow_source_change=False):
        outdir = self.root / f'target/g6-{name}'

        def runner(argv, env, cwd, log, timeout):
            Path(log).write_text('PASS fixture\n')
            directory = Path(cwd) / 'target/prima-os'
            directory.mkdir(parents=True, exist_ok=True)
            for round_number in (1, 2):
                (directory / f'S6GATE-{round_number}.log').write_text(native_log())
            if drift:
                (Path(cwd) / 'source.txt').write_text(f'drift {name}')
            return 0

        with patch.object(ci, 'tool_identity', return_value=self.environment):
            return bench_baseline.collect(
                self.root, cases=['N1'], runs=runs, outdir=outdir, linux_elf=None,
                versions=versioned, label=name, runner=runner, allow_source_change=allow_source_change)

    def test_multicore_plans_and_witnesses_do_not_mix(self):
        for cpus in (2, 4):
            plans = bench_baseline.planned_commands(self.root, bench_baseline.CASES, Path('elf'), cpus)
            for item in plans:
                self.assertEqual(item["env"]["PRIMA_G6_CPUS"], str(cpus))
                self.assertIn(",smp-runtime", " ".join(item["argv"]))
            line = f"SMP|aps={cpus-1};online={cpus};percpu={cpus-1};tss=distinct"
            bench_baseline.check_topology(line, cpus)
            for bad in ("", line + "\n" + line, line.replace("distinct", "shared")):
                with self.assertRaises(ValueError):
                    bench_baseline.check_topology(bad, cpus)
            with self.assertRaises(ValueError):
                bench_baseline.check_topology(line, 1)

    def test_local_receipts_require_matching_pair_and_cache(self):
        image = self.root / 'source.txt'
        key = ci.digest(image)
        (self.root / key).write_bytes(image.read_bytes())
        record = dict(path='target/bios', sha256=key, size=image.stat().st_size, option='-drive')
        line = "PRIMA_BOOT_INPUTS 17 " + json.dumps([record]) + "\n"
        bench_baseline.verify_boot_inputs(line * 2, 'N1', self.root)
        for log in (line, line + line.replace('bios', 'other'), line * 3):
            with self.assertRaises(ValueError):
                bench_baseline.verify_boot_inputs(log, 'N1', self.root)
        with self.assertRaises(ValueError):
            bench_baseline.verify_boot_inputs(line * 2, 'L1', self.root)
        (self.root / key).write_bytes(b'changed')
        with self.assertRaises(ValueError):
            bench_baseline.verify_boot_inputs(line * 2, 'N1', self.root)

    def test_baseline_eligibility_requires_five_clean_versioned_stable_runs(self):
        eligible = self.collect('eligible')
        self.assertEqual(eligible['status'], 'passed')
        self.assertTrue(eligible['qualification']['baseline_eligible'])
        self.assertFalse(eligible['qualification']['runner_clean_claimed'])
        self.assertEqual(eligible['config']['rounds_per_command'], 2)
        self.assertEqual(eligible['config']['vcp_us'], 1)
        self.assertEqual(eligible['config']['cases'], ['N1'])
        self.assertEqual([record['run'] for record in eligible['runs']], [1, 2, 3, 4, 5])
        self.assertEqual([round_['round'] for round_ in eligible['runs'][0]['rounds']], [1, 2])
        short = self.collect('short', runs=4)
        self.assertEqual(short['status'], 'passed')
        self.assertFalse(short['qualification']['baseline_eligible'])
        unversioned = self.collect('unversioned', versioned=False)
        self.assertEqual(unversioned['status'], 'passed')
        self.assertFalse(unversioned['qualification']['baseline_eligible'])
        drifted = self.collect('drift-allowed', drift=True, allow_source_change=True)
        self.assertEqual(drifted['status'], 'passed')
        self.assertFalse(drifted['qualification']['source_stable'])
        self.assertFalse(drifted['qualification']['baseline_eligible'])

    def test_five_classes_order_and_default_five_runs_are_locked(self):
        self.assertEqual(bench_baseline.CASES, ('N1', 'I1', 'G5', 'C1', 'L1'))
        stdout = io.StringIO()
        with redirect_stdout(stdout):
            self.assertEqual(bench_baseline.main(['--plan']), 0)
        plan = json.loads(stdout.getvalue())
        self.assertEqual(plan['cases'], ['N1', 'I1', 'G5', 'C1', 'L1'])
        self.assertEqual(plan['runs'], 5)
        self.assertEqual([item['env'].get('PRIMA_GATE_CASE') for item in plan['commands']],
                         ['N1', 'I1', 'G5', 'C1', None])
        self.assertIn('PRIMA_LINUX_ELF', plan['commands'][-1]['env'])
        self.assertEqual([item['expected_logs'] for item in plan['commands'][:4]],
                         [['target/prima-os/S6GATE-1.log', 'target/prima-os/S6GATE-2.log']] * 4)

    def test_single_round_run_fails_closed_and_is_not_baseline_eligible(self):
        outdir = self.root / 'target/g6-one-round'

        def runner(argv, env, cwd, log, timeout):
            Path(log).write_text('PASS fixture\n')
            directory = Path(cwd) / 'target/prima-os'
            directory.mkdir(parents=True, exist_ok=True)
            (directory / 'S6GATE-1.log').write_text(native_log())
            return 0

        with patch.object(ci, 'tool_identity', return_value=self.environment):
            manifest = bench_baseline.collect(
                self.root, cases=['N1'], runs=5, outdir=outdir, linux_elf=None,
                versions=True, label='one-round', runner=runner)
        self.assertEqual(manifest['status'], 'failed')
        self.assertFalse(manifest['qualification']['baseline_eligible'])
        self.assertEqual(len(manifest['runs']), 1)
        record = manifest['runs'][0]
        self.assertEqual((record['status'], record['exit_code']), ('failed', 0))
        self.assertIn('S6GATE-2.log', record['error'])
        self.assertEqual([item['source'] for item in record['diagnostic_logs']],
                         ['target/prima-os/S6GATE-1.log'])
        self.assertEqual(manifest['summary'], {})

    def test_source_drift_fails_closed_and_dirty_checkout_is_ineligible(self):
        default = self.collect('drift-default', drift=True)
        self.assertEqual(default['status'], 'failed')
        self.assertIn('source changed', default['error'])
        self.assertFalse(default['qualification']['baseline_eligible'])
        dirty = self.collect('dirty')
        self.assertEqual(dirty['status'], 'passed')
        self.assertFalse(dirty['qualification']['checkout_clean'])
        self.assertFalse(dirty['qualification']['baseline_eligible'])

        def must_not_run(*args):
            raise AssertionError('dirty checkout must not run benchmark commands')

        with patch.object(ci, 'tool_identity', return_value=self.environment):
            refused = bench_baseline.collect(
                self.root, cases=['N1'], runs=5, outdir=self.root / 'target/g6-refused',
                linux_elf=None, versions=True, require_clean=True, label='refused', runner=must_not_run)
        self.assertEqual(refused['status'], 'failed')
        self.assertIn('clean', refused['error'])
        self.assertFalse(refused['qualification']['baseline_eligible'])


if __name__ == '__main__':
    unittest.main()
