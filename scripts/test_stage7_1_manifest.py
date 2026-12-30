#!/usr/bin/env python3
"""Host tests for scripts/stage7_1_manifest.py; no QEMU, no builds."""
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest.mock import patch

sys.dont_write_bytecode = True
import stage7_1_manifest as manifest

QEMU_RS = '''
const SUCCESS_EXIT_CODE: i32 = 33;
const PANIC_EXIT_CODE: i32 = 35;
const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const SMP_STRESS_TIMEOUT: Duration = Duration::from_secs(180);
const BLK_TEST_SECTORS: u64 = 32_768;
fn qemu_args(image: &Path) -> Vec<OsString> {
    let mut args = vec![
        "-machine".into(), "pc-i440fx-8.2".into(),
        "-accel".into(), "tcg,thread=single".into(),
        "-cpu".into(), "qemu64".into(),
        "-smp".into(), "1".into(),
        "-m".into(), "128M".into(),
        "-display".into(), "none".into(),
        "-monitor".into(), "none".into(),
        "-serial".into(), "stdio".into(),
        "-no-reboot".into(),
        "-nic".into(), "none".into(),
        "-drive".into(), format!("format=raw,file={}", image.display()).into(),
        "-boot".into(), "order=c,strict=on".into(),
    ];
    if let Some(path) = env::var_os("PRIMA_QEMU_DEBUG_LOG") {
        args.extend(["-d".into(), "int,cpu_reset".into(), "-D".into(), path]);
    }
    args
}
fn qemu_args_smp(image: &Path, smp: u8) -> Vec<OsString> {
    if let Some(index) = args.iter().position(|argument| argument == "-smp") { }
    args
}
fn qemu_args_sched(image: &Path, smp: u8) -> Vec<OsString> {
    args[index + 1] = OsString::from("tcg,thread=multi");
    args
}
'''
AARCH64_RS = '''
const TARGET: &str = "aarch64-unknown-none-softfloat";
const PROBE_BIN: &str = "prima-aarch64-probe";
const KERNEL_BIN: &str = "prima-aarch64-kernel";
const TIMEOUT: Duration = Duration::from_secs(30);
const DONE_OK: &str = "A64DONE|fail=0";
fn run_qemu_once(qemu: &Path, root: &Path, kernel: &Path, round: u32) -> Result<Vec<String>, String> {
    let mut child = Command::new(qemu)
        .args([
            "-machine", "virt,gic-version=2",
            "-cpu", "cortex-a53",
            "-smp", "1",
            "-m", "256M",
            "-display", "none",
            "-nic", "none",
            "-serial", "stdio",
            "-monitor", "none",
            "-no-reboot",
            "-semihosting-config", "enable=on,target=native",
            "-kernel",
        ])
        .arg(kernel)
        .spawn();
    Ok(Vec::new())
}
'''
IMAGE_RS = '''
pub(crate) struct EchoCase { pub(crate) name: &'static str, }
pub(crate) const ECHO_CASES: [EchoCase; 6] = [
    EchoCase { name: "E1", args: &["echo"], stdout: b"\\n" },
    EchoCase { name: "E2", args: &["echo", "-n"], stdout: b"" },
    EchoCase { name: "E3", args: &["echo", "hello"], stdout: b"hello\\n" },
    EchoCase { name: "E4", args: &["echo", "-n", "hello"], stdout: b"hello" },
    EchoCase { name: "E5", args: &["echo", "a", "b", "c"], stdout: b"a b c\\n" },
    EchoCase { name: "E6", args: &["echo", "--", "-n"], stdout: b"-- -n\\n" },
];
'''


class ManifestTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix='prima-manifest-test-')
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)
        files = {
            '.gitignore': 'target/\n',
            'rust-toolchain.toml': '[toolchain]\nchannel="nightly-2026-09-17"\nprofile="minimal"\n',
            'scripts/ci-inputs.lock.json': json.dumps({'schema_version': 1}),
            'docs/superpowers/compat/musl-snapshot.lock.toml': 'schema = 1\nsnapshot_dir = "target/musl"\n',
            'lean/refinement/toolchain.lock.json': json.dumps(
                {'lean': 'leanprover/lean4:v4.36.0', 'rust': 'nightly-2026-11-25',
                 'binaries': {'aeneas': '00' * 32}}),
            'lean/refinement/lake-manifest.json': json.dumps({'packages': []}),
            'xtask/src/qemu.rs': QEMU_RS,
            'xtask/src/aarch64.rs': AARCH64_RS,
            'xtask/src/image.rs': IMAGE_RS,
            'docs/note.md': 'baseline\n',
        }
        for name, text in files.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.git('init', '-q')
        self.git('add', '.')
        self.git('-c', 'user.name=M Test', '-c', 'user.email=m@example.invalid', 'commit', '-qm', 'fixture')

    def git(self, *args):
        return subprocess.check_output(['git', '-C', str(self.root), *args], text=True).strip()

    def test_clean_tree_records_revision_and_verifies(self):
        result = manifest.collect(self.root, host=False)
        self.assertEqual(result['source']['revision'], self.git('rev-parse', 'HEAD'))
        self.assertFalse(result['source']['dirty'])
        self.assertEqual(result['source']['status'], [])
        self.assertEqual(result['schema'], manifest.SCHEMA)
        out = self.root / 'target/manifest.json'
        with redirect_stdout(io.StringIO()):
            code = manifest.main(['collect', '--root', str(self.root), '--no-host', '--out', str(out)])
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out.read_text())['source'], result['source'])
        with redirect_stdout(io.StringIO()) as buffer:
            code = manifest.main(['verify', str(out), '--root', str(self.root)])
        self.assertEqual(code, 0)
        self.assertIn('PASS stage7-1-manifest', buffer.getvalue())

    def test_pending_docs_changes_are_recorded_not_cleaned(self):
        (self.root / 'docs/note.md').write_text('pending lead edit\n')
        first = manifest.collect(self.root, host=False)
        self.assertTrue(first['source']['dirty'])
        self.assertEqual(first['source']['status'], [' M docs/note.md'])
        self.assertEqual(first['source']['diff_stat'], [' docs/note.md | 2 +-', ' 1 file changed, 1 insertion(+), 1 deletion(-)'])
        self.assertTrue((self.root / 'docs/note.md').read_text() == 'pending lead edit\n')
        (self.root / 'docs/note.md').write_text('different pending edit\n')
        second = manifest.collect(self.root, host=False)
        self.assertIn('source.diff_sha256', manifest.compare(first, second))
        self.assertIn('source.files_sha256', manifest.compare(first, second))

    def test_verify_rejects_source_or_plan_drift(self):
        recorded = manifest.collect(self.root, host=False)
        path = self.root / 'recorded.json'
        path.write_text(json.dumps(recorded))
        (self.root / 'docs/note.md').write_text('changed after collection\n')
        with redirect_stdout(io.StringIO()) as buffer:
            code = manifest.main(['verify', str(path), '--root', str(self.root)])
        self.assertEqual(code, 1)
        self.assertIn('source.files_sha256', buffer.getvalue())
        self.assertEqual((self.root / 'docs/note.md').read_text(), 'changed after collection\n')
        recorded['source'] = manifest.worktree_identity(self.root)
        recorded['groups']['bios']['budget'] = 999999
        path.write_text(json.dumps(recorded))
        self.assertIn('groups.bios', manifest.compare(recorded, manifest.collect(self.root, host=False)))
        recorded['groups']['bios']['budget'] = 2400
        recorded['xtask']['x86_64']['timeouts']['TEST_TIMEOUT'] = 60
        self.assertIn('xtask', manifest.compare(recorded, manifest.collect(self.root, host=False)))

    def test_missing_inputs_record_errors_and_do_not_pass_silently(self):
        result = manifest.collect(self.root, host=False)
        self.assertEqual(result['inputs']['host'], {})
        self.assertIn('error', result['inputs']['bios'])
        self.assertIn('error', result['inputs']['linux'])
        self.assertIn('error', result['inputs']['formal'])
        self.assertIn('missing pinned busybox ELF',
                      result['rows']['linux_reference']['state']['busybox']['error'])
        recorded = json.loads(json.dumps(result))
        recorded['inputs']['bios'] = {'stale': 'hashes'}
        self.assertIn('inputs.bios',
                      manifest.compare(recorded, manifest.collect(self.root, host=False)))

    def test_verify_rejects_wrong_kind_and_bad_schema(self):
        path = self.root / 'wrong.json'
        path.write_text(json.dumps({'schema': 1, 'kind': 'other'}))
        with self.assertRaises(ValueError):
            manifest.verify(path, self.root)
        path.write_text(json.dumps({'schema': 2, 'kind': manifest.KIND}))
        with self.assertRaises(ValueError):
            manifest.verify(path, self.root)

    def test_rtc_flags_are_not_debug_log_arguments(self):
        source = self.root / 'xtask/src/qemu.rs'
        debug = 'if let Some(path) = env::var_os("PRIMA_QEMU_DEBUG_LOG")'
        rtc = 'if cfg!(feature = "rtc-utc") { args.extend(["-rtc".into(), "base=utc,clock=vm".into()]); }'
        source.write_text(QEMU_RS.replace(debug, rtc + '\n    ' + debug))
        self.assertEqual(manifest.source_constants(self.root)['x86_64']['debug_args'],
                         ['-d', 'int,cpu_reset', '-D'])
        source.write_text(QEMU_RS.replace(debug, rtc + '\n    if false'))
        self.assertEqual(manifest.source_constants(self.root)['x86_64']['debug_args'], [])

    def test_source_constants_come_from_xtask_sources(self):
        constants = manifest.source_constants(self.root)
        self.assertEqual(constants['x86_64']['timeouts'], {'TEST_TIMEOUT': 30, 'SMP_STRESS_TIMEOUT': 180})
        self.assertEqual(constants['x86_64']['exit_codes'],
                         {'SUCCESS_EXIT_CODE': 33, 'PANIC_EXIT_CODE': 35})
        self.assertEqual(constants['x86_64']['default_args'][:4],
                         ['-machine', 'pc-i440fx-8.2', '-accel', 'tcg,thread=single'])
        self.assertEqual(constants['x86_64']['debug_env'], 'PRIMA_QEMU_DEBUG_LOG')
        self.assertIn('tcg,thread=multi', constants['x86_64']['sched_variant'])
        self.assertEqual(constants['aarch64']['timeouts'], {'TIMEOUT': 30})
        self.assertEqual(constants['aarch64']['constants']['TARGET'], 'aarch64-unknown-none-softfloat')
        self.assertEqual(constants['aarch64']['default_args'][-2:], ['-kernel', '<kernel>'])
        self.assertEqual(constants['blk_test']['sectors'], 32768)
        self.assertEqual([c['name'] for c in constants['echo_cases']],
                         ['E1', 'E2', 'E3', 'E4', 'E5', 'E6'])
        e6 = constants['echo_cases'][5]
        self.assertEqual((e6['args'], e6['stdout']), (['echo', '--', '-n'], '-- -n\n'))

    def test_missing_anchor_raises_instead_of_guessing(self):
        with self.assertRaises(ValueError):
            manifest.function_body('fn other() {}', 'fn qemu_args(')
        broken = self.root / 'broken'
        (broken / 'xtask/src').mkdir(parents=True)
        (broken / 'xtask/src/qemu.rs').write_text(QEMU_RS.replace('pc-i440fx-8.2', 'pc-i440fx-9.0'))
        (broken / 'xtask/src/aarch64.rs').write_text(AARCH64_RS)
        (broken / 'xtask/src/image.rs').write_text(IMAGE_RS)
        with self.assertRaises(ValueError):
            manifest.source_constants(broken)

    def test_compare_rejects_deleted_input_and_changed_reference_elf(self):
        first = manifest.collect(self.root, host=False)
        second = json.loads(json.dumps(first))
        del first['inputs']['bios']
        second['rows']['linux_reference']['state']['busybox'] = dict(sha256='changed')
        self.assertEqual(manifest.compare(first, second),
                         ['inputs.bios', 'rows.linux_reference.busybox'])

    def test_verify_rechecks_launcher_hash_without_host_version_probes(self):
        first = manifest.collect(self.root, host=False)
        first['qemu_binaries'] = {name: dict(path=name, sha256='a'*64)
                                  for name in manifest.QEMU_NAMES}
        path = self.root / 'target/launchers.json'
        path.parent.mkdir(exist_ok=True)
        path.write_text(json.dumps(first))
        with patch.object(manifest, 'qemu_binaries', return_value=first['qemu_binaries']):
            manifest.verify(path, self.root)
            first['qemu_binaries']['qemu-system-x86_64']['sha256'] = 'b'*64
            with self.assertRaisesRegex(ValueError, 'qemu_binaries.qemu-system-x86_64'):
                manifest.verify(path, self.root)

    def test_compare_reports_only_changed_sections(self):
        first = manifest.collect(self.root, host=False)
        second = json.loads(json.dumps(first))
        self.assertEqual(manifest.compare(first, second), [])
        second['source']['revision'] = '0' * 40
        self.assertEqual(manifest.compare(first, second), ['source.revision'])


if __name__ == '__main__':
    unittest.main()
