#!/usr/bin/env python3
"""Host tests for scripts/stage7_1_diagnose.py using synthetic and historical logs."""
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.dont_write_bytecode = True
import stage7_1_diagnose as diagnose

ROOT = Path(__file__).resolve().parent.parent

V1_TIMEOUT = """V1: BIOS V1 run 1 failed: QEMU timed out after 30s; QEMU child terminated
stdout:
INFO : BIOS boot
INFO : Jumping to kernel entry point
PRIMA|v=1|seq=1|event=boot_start|status=ok
PRIMA|v=1|seq=31|event=preempt_ready|status=ok|data=ticks=4
stderr:
"""

EMPTY_TIMEOUT = """E6: BIOS E6 run 2 failed: QEMU timed out after 30s; QEMU child terminated
stdout:
stderr:
"""

NONZERO_EXIT = """V1: BIOS V1 run 1 failed: unexpected QEMU exit code: expected 33, got 0
stdout:
INFO : BIOS boot
PRIMA|v=1|seq=1|event=boot_start|status=ok
stderr:
boom
"""

REFERENCE_MISMATCH = (
    'Linux N1: Linux stage5 net mismatch: exit Some(1), stdout "NET|ok=0\\n", '
    'expected exit 0, stdout "NET|ok=1\\n"\n'
)
REFERENCE_PANIC = (
    'R3: R3 Linux reference: Output { status: ExitStatus(unix_wait_status(6)), '
    'stdout: "", stderr: "panicked at posix.rs:88:49" }\n'
)

PASSED_WITH_BUILD = """   Compiling prima-user v0.1.0
    Finished `release` profile [optimized] target(s) in 12.34s
     Running `target/release/xtask test`
PASS linux sbase echo E1-E6 stdout/exit references
PASS qemu bios E6 run=1
PASS qemu bios E6 run=2
PASS full BIOS suite: 36 programs, 72 runs
"""


class DiagnoseTests(unittest.TestCase):
    def test_v1_timeout_classifies_all_stages(self):
        result = diagnose.analyse_text(V1_TIMEOUT)
        self.assertEqual(result['kind'], 'suite-errors')
        block = result['blocks'][0]
        self.assertEqual(block['label'], 'V1')
        stages = block['stages']
        self.assertFalse(stages['build_end']['observed'])
        self.assertTrue(stages['process_start']['observed'])
        self.assertTrue(stages['first_byte']['observed'])
        self.assertEqual(stages['first_byte']['line'], 'INFO : BIOS boot')
        self.assertEqual(stages['last_guest_event']['event'], 'PRIMA:seq=31:preempt_ready')
        self.assertEqual(stages['last_guest_event']['first'], 'PRIMA:seq=1:boot_start')
        self.assertEqual(stages['last_guest_event']['count'], 2)
        self.assertEqual(stages['exit']['kind'], 'host_timeout')
        self.assertEqual(stages['exit']['seconds'], 30)
        self.assertEqual(block['bootloader_lines'], 2)
        self.assertEqual(block['stderr_bytes'], 0)
        self.assertIn('guest_events=2', block['summary'])

    def test_empty_timeout_reports_missing_first_byte_and_no_events(self):
        block = diagnose.classify_block(EMPTY_TIMEOUT, 'E6')
        stages = block['stages']
        self.assertFalse(stages['first_byte']['observed'])
        self.assertIsNone(stages['first_byte']['line'])
        self.assertFalse(stages['last_guest_event']['observed'])
        self.assertIsNone(stages['last_guest_event']['event'])
        self.assertEqual(stages['last_guest_event']['count'], 0)
        self.assertEqual(stages['exit']['kind'], 'host_timeout')
        self.assertEqual(block['stderr_bytes'], 0)

    def test_nonzero_exit_and_spawn_failure_are_distinct(self):
        block = diagnose.classify_block(NONZERO_EXIT, 'V1')
        self.assertEqual(block['stages']['exit']['kind'], 'nonzero_exit')
        self.assertEqual((block['stages']['exit']['expected'], block['stages']['exit']['actual']),
                         (33, 0))
        self.assertEqual(block['stderr_first_line'], 'boom')
        spawn = diagnose.classify_block('failed to start qemu-system-x86_64: No such file', None)
        self.assertEqual(spawn['stages']['exit']['kind'], 'spawn_failed')
        self.assertTrue(spawn['stages']['process_start']['observed'])

    def test_reference_failure_classifies_host_mismatch(self):
        for text in (REFERENCE_MISMATCH, REFERENCE_PANIC):
            with self.subTest(text=text[:40]):
                block = diagnose.classify_block(text, 'host')
                stage = block['stages']['exit']
                self.assertEqual(stage['kind'], 'reference_failure')
                self.assertTrue(stage['observed'])
                self.assertIn('Linux', stage['label'])
                self.assertFalse(block['stages']['process_start']['observed'])

    def test_passed_log_records_build_end_and_running_line(self):
        block = diagnose.classify_block(PASSED_WITH_BUILD, None)
        stages = block['stages']
        self.assertTrue(stages['build_end']['observed'])
        self.assertIn('Finished', stages['build_end']['line'])
        self.assertTrue(stages['process_start']['observed'])
        self.assertIn('Running', stages['process_start']['evidence'])
        self.assertEqual(stages['exit']['kind'], 'passed')

    def test_suite_errors_split_multiple_blocks(self):
        blocks = diagnose.classify_suite_errors(V1_TIMEOUT + '\n' + EMPTY_TIMEOUT)
        self.assertEqual([b['label'] for b in blocks], ['V1', 'E6'])
        self.assertEqual(blocks[0]['stages']['exit']['kind'], 'host_timeout')
        self.assertFalse(blocks[1]['stages']['first_byte']['observed'])

    def test_ci_run_checks_log_identity_and_classifies_steps(self):
        with tempfile.TemporaryDirectory(prefix='prima-diag-test-') as scratch:
            directory = Path(scratch)
            log = directory / '00.log'
            log.write_text(V1_TIMEOUT)
            raw = log.read_bytes()
            import hashlib
            result = dict(schema_version=1, group='bios', status='failed',
                          budget_seconds=2400, error='command failed with exit 1',
                          source=dict(revision='0' * 40, dirty=False, files_sha256='0' * 64),
                          steps=[dict(argv=['xtask', 'test'], status='failed', exit_code=1,
                                      seconds=31.5, remaining_seconds_at_start=2399.0,
                                      log='00.log',
                                      log_identity=dict(size=len(raw),
                                                        sha256=hashlib.sha256(raw).hexdigest())),
                                 dict(argv=['xtask', 'later'], status='not_run', exit_code=None,
                                      seconds=None, remaining_seconds_at_start=None,
                                      log='01.log',
                                      log_identity=dict(size=1, sha256='0' * 64))])
            (directory / 'result.json').write_text(json.dumps(result))
            analysis = diagnose.analyse_ci_run(directory)
            self.assertEqual(analysis['status'], 'failed')
            first, second = analysis['steps']
            self.assertTrue(first['log_identity_matches'])
            self.assertEqual(first['analysis']['kind'], 'suite-errors')
            self.assertEqual(first['analysis']['blocks'][0]['stages']['exit']['kind'],
                             'host_timeout')
            self.assertFalse(second['log_identity_matches'])
            out = io.StringIO()
            with redirect_stdout(out):
                code = diagnose.main(['ci-run', str(directory)])
            self.assertEqual(code, 0)
            self.assertIn('suite [V1]', out.getvalue())
        with redirect_stdout(io.StringIO()):
            self.assertEqual(diagnose.main(['classify', str(directory / 'missing.log')]), 1)

    def test_historical_logs_when_present(self):
        errors = ROOT / 'target/prima-os/full-suite-errors.log'
        echo = ROOT / 'target/prima-os/E6.log'
        if not (errors.is_file() and echo.is_file()):
            self.skipTest('ignored target/prima-os logs not present on this host')
        # xtask writes failures.join("\n\n"), including zero bytes for an
        # empty failure list. A zero-byte file alone cannot prove suite success.
        failure_text = errors.read_text(errors='replace')
        if failure_text:
            self.assert_failure_blocks(failure_text)
        echo_block = diagnose.classify_block(echo.read_text(errors='replace'), 'E6.log')
        self.assertTrue(echo_block['stages']['first_byte']['observed'])
        self.assertGreater(echo_block['stages']['last_guest_event']['count'], 0)
        self.assertIn('PRIMA:', echo_block['stages']['last_guest_event']['first'])

    def assert_failure_blocks(self, text):
        analysis = diagnose.analyse_text(text)
        self.assertEqual(analysis['kind'], 'suite-errors')
        valid_kinds = {'host_timeout', 'nonzero_exit', 'no_numeric_exit',
                       'spawn_failed', 'validation_failed', 'reference_failure', 'passed'}
        blocks = analysis['blocks']
        self.assertTrue(blocks)
        for block in blocks:
            stage = block['stages']['exit']
            self.assertIn(stage['kind'], valid_kinds)
            self.assertEqual(stage['observed'], stage['kind'] != 'unknown')
            if stage['kind'] == 'host_timeout':
                self.assertGreater(stage['seconds'], 0)
            if block['stages']['last_guest_event']['observed']:
                self.assertGreater(block['stages']['last_guest_event']['count'], 0)
        self.assertTrue(any(b['stages']['exit']['observed'] for b in blocks))


if __name__ == '__main__':
    unittest.main()
