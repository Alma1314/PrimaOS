#!/usr/bin/env python3
"""7.1-A fixed-input baseline manifest: record commit/worktree, tools, locked
inputs, official group commands/budgets, QEMU parameters, disk initial state,
reference side and timeouts. Reuses scripts/ci.py and bench_baseline.py case
selection instead of restating expectations."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib

sys.dont_write_bytecode = True
import bench_baseline
import ci

ROOT = Path(__file__).resolve().parent.parent
SCHEMA = 1
QEMU_NAMES = ('qemu-system-x86_64', 'qemu-system-aarch64')
KIND = 'stage7-1-baseline-manifest'
# Rows required by the 7.1-A plan: default BIOS, dedicated probes, Linux
# reference and AArch64; host/static tools are kept as a separate row.
ROWS = {
    'default_bios': ('bios',),
    'dedicated_probes': ('gate', 'gate-audit', 'domains', 'smoke'),
    'host_static': ('host', 'lint', 'docs', 'formal'),
    'linux_reference': ('linux',),
    'aarch64': ('aarch64',),
}
DISK_FILES = ('prima-os-bios.img', 'prima-os-uefi.img', 'prima-os-ramdisk.img',
              'blk-data.img', 'iommu-peer.img')
LINUX_REF_FILES = (
    'linux-image-6.8.0-31-generic_6.8.0-31.31_amd64.deb',
    'unpack/boot/vmlinuz-6.8.0-31-generic',
    'stage6-initramfs.cpio.gz',
    'libos-bench-initramfs.cpio.gz',
    'stage6-reference.log',
    'libos-bench-reference.log',
)
AARCH64_IMAGES = ('target/prima-os/aarch64-target/aarch64-unknown-none-softfloat/release/'
                  'prima-aarch64-kernel',
                  'target/prima-os/aarch64-target/aarch64-unknown-none-softfloat/release/'
                  'prima-aarch64-probe')


def file_identity(path, root):
    path = Path(path)
    return dict(path=str(path.relative_to(root)), size=path.stat().st_size, sha256=ci.digest(path))


def git_bytes(root, *args):
    return subprocess.check_output(['git', '-C', str(root), *args])


def worktree_identity(root=ROOT):
    revision = ci.git_output(root, 'rev-parse', 'HEAD')
    subject = ci.git_output(root, 'log', '-1', '--format=%s')
    status = [line for line in git_bytes(root, 'status', '--porcelain').decode().splitlines() if line]
    diff = git_bytes(root, 'diff', '--binary', 'HEAD')
    stat = git_bytes(root, 'diff', '--stat', 'HEAD').decode()
    return dict(revision=revision, subject=subject, dirty=bool(status), status=status,
                diff_sha256=hashlib.sha256(diff).hexdigest(),
                diff_stat=[line for line in stat.splitlines() if line],
                files_sha256=ci.source_identity(root)['files_sha256'])


def function_body(text, signature):
    start = text.find(signature)
    if start < 0:
        raise ValueError(f'source anchor missing: {signature}')
    brace = text.find('{', start)
    depth = 0
    for index in range(brace, len(text)):
        if text[index] == '{':
            depth += 1
        elif text[index] == '}':
            depth -= 1
            if depth == 0:
                return text[brace:index + 1]
    raise ValueError(f'unterminated function: {signature}')


def string_literals(text):
    return [m.group(1) for m in re.finditer(r'"((?:[^"\\]|\\.)*)"', text)]


def duration_constants(text):
    return {m.group(1): int(m.group(2))
            for m in re.finditer(r'const (\w+): Duration = Duration::from_secs\((\d+)\);', text)}


def source_constants(root):
    qemu = (root / 'xtask/src/qemu.rs').read_text()
    aarch64 = (root / 'xtask/src/aarch64.rs').read_text()
    ints = {m.group(1): int(m.group(2).replace('_', ''))
            for m in re.finditer(r'const (SUCCESS_EXIT_CODE|PANIC_EXIT_CODE|BLK_TEST_SECTORS): '
                                 r'(?:i32|u64) = ([\d_]+);', qemu)}
    if set(ints) != {'SUCCESS_EXIT_CODE', 'PANIC_EXIT_CODE', 'BLK_TEST_SECTORS'}:
        raise ValueError(f'missing qemu.rs constants: {sorted(ints)}')
    args_body = function_body(qemu, 'fn qemu_args(image: &Path) -> Vec<OsString>')
    vec_start = args_body.find('vec![')
    vec_end = args_body.find('];', vec_start)
    if vec_start < 0 or vec_end < 0:
        raise ValueError('qemu_args has no vec![...] argument list')
    literals = string_literals(args_body[vec_start:vec_end])
    for token in ('-machine', 'pc-i440fx-8.2', '-accel', 'tcg,thread=single', '-cpu', 'qemu64',
                  '-smp', '1', '-m', '128M', '-no-reboot', '-drive', '-boot'):
        if token not in literals:
            raise ValueError(f'qemu_args lost frozen token: {token}')
    # RTC and other feature branches also call args.extend. Only read the
    # extension inside the debug-log environment guard.
    debug = re.search(r'env::var_os\("(PRIMA_QEMU_DEBUG_LOG)"\)', args_body)
    debug_args = []
    if debug:
        guard = function_body(args_body, debug.group(0))
        extend = re.search(r'args\.extend\(\[([^\]]*)\]', guard, re.S)
        if not extend:
            raise ValueError('missing debug-log argument extension')
        debug_args = string_literals(extend.group(1))
    sched = function_body(qemu, 'fn qemu_args_sched(')
    if '"tcg,thread=multi"' not in sched:
        raise ValueError('qemu_args_sched no longer selects tcg,thread=multi')
    smp = function_body(qemu, 'fn qemu_args_smp(')
    if '"-smp"' not in smp:
        raise ValueError('qemu_args_smp no longer replaces -smp')
    a64_run = function_body(aarch64, 'fn run_qemu_once(')
    a64_args = re.search(r'\.args\(\[([^\]]*)\]\)', a64_run, re.S)
    if not a64_args:
        raise ValueError('aarch64 run_qemu_once has no .args([...])')
    a64_literals = string_literals(a64_args.group(1))
    for token in ('-machine', 'virt,gic-version=2', '-cpu', 'cortex-a53', '-smp', '1', '-m',
                  '256M', '-semihosting-config', 'enable=on,target=native', '-kernel'):
        if token not in a64_literals:
            raise ValueError(f'aarch64 args lost frozen token: {token}')
    image = (root / 'xtask/src/image.rs').read_text()
    start = image.find('const ECHO_CASES: [EchoCase; 6] = [')
    end = image.find('];', start)
    if start < 0 or end < 0:
        raise ValueError('ECHO_CASES anchor missing in xtask/src/image.rs')
    echo = [dict(name=m.group(1), args=string_literals(m.group(2)),
                 stdout=json.loads('"' + m.group(3) + '"'))
            for m in re.finditer(r'name: "(\w+)",\s*args: &\[([^\]]*)\],\s*stdout: b"((?:[^"\\]|\\.)*)"',
                                 image[start:end])]
    if [case['name'] for case in echo] != ['E1', 'E2', 'E3', 'E4', 'E5', 'E6']:
        raise ValueError(f'unexpected ECHO_CASES names: {[c["name"] for c in echo]}')
    a64_strings = {m.group(1): m.group(2)
                   for m in re.finditer(r'const (\w+): &str = "([^"]*)";', aarch64)}
    return dict(
        x86_64=dict(exit_codes={k: ints[k] for k in ('SUCCESS_EXIT_CODE', 'PANIC_EXIT_CODE')},
                    timeouts=duration_constants(qemu),
                    default_args=list(literals),
                    smp_variant='replaces -smp value with caller vCPU count',
                    sched_variant='replaces -accel value with tcg,thread=multi',
                    debug_env=debug.group(1) if debug else None,
                    debug_args=debug_args),
        aarch64=dict(exit_codes={k: ints[k] for k in ('SUCCESS_EXIT_CODE', 'PANIC_EXIT_CODE')},
                     timeouts=duration_constants(aarch64),
                     default_args=a64_literals + ['<kernel>'],
                     constants={k: a64_strings.get(k) for k in ('TARGET', 'DONE_OK', 'KERNEL_BIN',
                                                               'PROBE_BIN')},
                     exit_note='semihosting exit code 1 is expected; verdict uses A64DONE|fail=0'),
        blk_test=dict(sectors=ints['BLK_TEST_SECTORS'], bytes_per_sector=512,
                      template='target/prima-os/blk-data.img regenerated by xtask'),
        echo_cases=echo)


def locked_inputs(root=ROOT):
    rust = tomllib.loads((root / 'rust-toolchain.toml').read_text())['toolchain']
    lean = json.loads((root / 'lean/refinement/toolchain.lock.json').read_text())
    manifest = json.loads((root / 'lean/refinement/lake-manifest.json').read_text())
    return dict(
        rust_toolchain=rust,
        formal_lock=lean,
        lake_manifest={p['name']: dict(rev=p.get('rev'), type=p.get('type'))
                       for p in manifest['packages']},
        ci_inputs_lock=json.loads((root / 'scripts/ci-inputs.lock.json').read_text()),
        ci_inputs_lock_sha256=ci.digest(root / 'scripts/ci-inputs.lock.json'),
        musl_lock_sha256=ci.digest(root / 'docs/superpowers/compat/musl-snapshot.lock.toml'),
    )


def group_table(root=ROOT):
    table = {}
    for group in ci.GROUPS:
        table[group] = dict(budget=ci.BUDGETS[group], image_group=group in ci.IMAGE_GROUPS,
                            steps=ci.commands(group, root))
    return table


def input_table(root=ROOT):
    inputs = {}
    for group in ci.GROUPS:
        try:
            inputs[group] = ci.input_identity(group, root)
        except (ValueError, OSError, KeyError, subprocess.SubprocessError) as error:
            inputs[group] = dict(error=f'{type(error).__name__}: {error}')
    return inputs


def qemu_binaries():
    result = {}
    for name, resolve in (('qemu-system-x86_64', lambda: shutil.which('qemu-system-x86_64')),
                          ('qemu-system-aarch64', ci.aarch64_qemu)):
        try:
            path = resolve()
        except ValueError as error:
            result[name] = dict(error=str(error))
            continue
        if not path:
            result[name] = dict(error=f'{name} not found in PATH')
            continue
        result[name] = dict(path=path, sha256=ci.digest(path))
    return result


def disk_state(root=ROOT):
    root = Path(root)
    prima = root / 'target/prima-os'
    files = [file_identity(prima / name, root) for name in DISK_FILES if (prima / name).is_file()]
    storage = prima / 'storage'
    entries = sorted(p.name for p in storage.iterdir()) if storage.is_dir() else []
    return dict(files=files, storage_dir=entries,
                note='storage disks are reseeded per test-storage round; blk-data.img is '
                     'regenerated from the frozen sector pattern on every blk run')


def reference_state(root=ROOT):
    root = Path(root)
    ref = root / 'target/linux-ref'
    files = [file_identity(ref / name, root) for name in LINUX_REF_FILES if (ref / name).is_file()]
    linux_elf = root / bench_baseline.DEFAULT_LINUX_ELF
    busybox = file_identity(linux_elf, root) if linux_elf.is_file() else dict(
        path=bench_baseline.DEFAULT_LINUX_ELF, error='missing pinned busybox ELF')
    elf_path = linux_elf
    plan = bench_baseline.planned_commands(root, list(bench_baseline.CASES), elf_path)
    return dict(files=files, busybox=busybox,
                g6=dict(cases=list(bench_baseline.CASES),
                        gate_cases=sorted(bench_baseline.GATE_CASES),
                        kind_by_case=dict(bench_baseline.KIND_BY_CASE),
                        default_timeout=bench_baseline.DEFAULT_TIMEOUT,
                        default_linux_elf=bench_baseline.DEFAULT_LINUX_ELF,
                        commands=plan))


def artifacts(root=ROOT):
    result = []
    for path in sorted(ci.outputs(root)):
        result.append(dict(path=str(path.relative_to(root)), size=path.stat().st_size,
                           sha256=ci.digest(path)))
    return result


def host_environment(root=ROOT):
    env = ci.environment(root)
    tools = ci.tool_identity(env)
    return dict(path=os.environ.get('PATH'), prima_qemu_aarch64=os.environ.get('PRIMA_QEMU_AARCH64'),
                cleared_selectors=list(ci.SELECTORS),
                toolchain=env['RUSTUP_TOOLCHAIN'], cargo_jobs=env['CARGO_BUILD_JOBS'],
                tools=tools)


def collect(root=ROOT, host=True, stamp=None):
    root = Path(root)
    manifest = dict(
        schema=SCHEMA, kind=KIND,
        source=worktree_identity(root),
        locked=locked_inputs(root),
        groups=group_table(root),
        inputs=input_table(root),
        xtask=source_constants(root),
        rows=dict(
            default_bios=dict(groups=list(ROWS['default_bios']), qemu='qemu-system-x86_64'),
            dedicated_probes=dict(groups=list(ROWS['dedicated_probes']), qemu='qemu-system-x86_64'),
            host_static=dict(groups=list(ROWS['host_static']), qemu=None),
            linux_reference=dict(groups=list(ROWS['linux_reference']), qemu='qemu-system-x86_64',
                                 state=reference_state(root)),
            aarch64=dict(groups=list(ROWS['aarch64']),
                         qemu=ci.aarch64_qemu() if os.environ.get('PRIMA_QEMU_AARCH64')
                         or shutil.which('qemu-system-aarch64') else None),
        ),
        disks=disk_state(root),
        artifacts=artifacts(root),
    )
    if host:
        manifest['environment'] = host_environment(root)
        manifest['qemu_binaries'] = qemu_binaries()
    if stamp:
        manifest['collected_at'] = stamp
    return manifest


def compare(expected, observed):
    """Return human-readable mismatches between two manifests' stable fields."""
    problems = []
    for key in ('revision', 'dirty', 'status', 'diff_sha256', 'files_sha256'):
        if expected['source'].get(key) != observed['source'].get(key):
            problems.append(f'source.{key}')
    for group in ci.GROUPS:
        want, got = expected['groups'].get(group), observed['groups'].get(group)
        if want != got:
            problems.append(f'groups.{group}')
        a, b = expected['inputs'].get(group), observed['inputs'].get(group)
        if not isinstance(a, dict) or not isinstance(b, dict) or a != b:
            problems.append(f'inputs.{group}')
    for name in QEMU_NAMES:
        if expected.get('qemu_binaries', {}).get(name) != observed.get('qemu_binaries', {}).get(name):
            problems.append(f'qemu_binaries.{name}')
    for key in ('locked', 'xtask'):
        if expected.get(key) != observed.get(key):
            problems.append(key)
    for key in ('files', 'busybox', 'g6'):
        if expected['rows']['linux_reference']['state'].get(key) != \
                observed['rows']['linux_reference']['state'].get(key):
            problems.append(f'rows.linux_reference.{key}')
    return problems


def verify(path, root=ROOT, skip_inputs=False, skip_source=False, skip_host=True):
    root = Path(root)
    expected = json.loads(Path(path).read_text())
    if expected.get('schema') != SCHEMA or expected.get('kind') != KIND:
        raise ValueError(f'{path}: not a {KIND} schema-{SCHEMA} manifest')
    observed = collect(root, host=not skip_host)
    # Recheck recorded launchers even when skipping expensive host version probes.
    if skip_host and 'qemu_binaries' in expected:
        observed['qemu_binaries'] = qemu_binaries()
    if skip_inputs:
        for group in expected['inputs']:
            observed['inputs'][group] = expected['inputs'][group]
    problems = compare(expected, observed)
    if skip_source:
        problems = [problem for problem in problems if not problem.startswith('source.')]
    if not skip_host and expected.get('environment') != observed.get('environment'):
        problems.append('environment (host tools differ)')
    if problems:
        raise ValueError('manifest mismatch: ' + ', '.join(problems))
    return expected


def summary(manifest):
    source = manifest['source']
    lines = [f"revision={source['revision']} dirty={source['dirty']} "
             f"files_sha256={source['files_sha256']} diff_sha256={source['diff_sha256']}"]
    for line in source['status']:
        lines.append(f'worktree {line}')
    for group in ci.GROUPS:
        entry = manifest['inputs'].get(group, {})
        text = entry.get('error') or 'ok'
        lines.append(f"group={group} budget={manifest['groups'][group]['budget']} "
                     f"steps={len(manifest['groups'][group]['steps'])} inputs={text.splitlines()[0]}")
    return '\n'.join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    collect_parser = sub.add_parser('collect', help='write the environment manifest as JSON')
    collect_parser.add_argument('--root', default=str(ROOT))
    collect_parser.add_argument('--out', help='write JSON here (default stdout)')
    collect_parser.add_argument('--stamp', help='optional UTC timestamp recorded in the manifest')
    collect_parser.add_argument('--no-host', action='store_true',
                                help='skip subprocess tool versions and artifact hashing')
    verify_parser = sub.add_parser('verify', help='recheck stable fields of a manifest')
    verify_parser.add_argument('manifest')
    verify_parser.add_argument('--root', default=str(ROOT))
    verify_parser.add_argument('--skip-inputs', action='store_true')
    verify_parser.add_argument('--skip-source', action='store_true',
                               help='ignore worktree diff (for docs added after collection)')
    compare_parser = sub.add_parser('compare', help='compare two manifests and exit 1 on drift')
    compare_parser.add_argument('old')
    compare_parser.add_argument('new')
    args = parser.parse_args(argv)
    if args.command == 'collect':
        manifest = collect(Path(args.root), host=not args.no_host, stamp=args.stamp)
        text = json.dumps(manifest, ensure_ascii=False, indent=2) + '\n'
        if args.out:
            out = Path(args.out)
            out.parent.mkdir(parents=True, exist_ok=True)
            temporary = out.with_suffix('.tmp')
            temporary.write_text(text)
            temporary.replace(out)
            print(f'OK wrote {out} sha256={ci.digest(out)}')
        else:
            print(text, end='')
        return 0
    if args.command == 'verify':
        try:
            manifest = verify(args.manifest, Path(args.root), args.skip_inputs,
                              args.skip_source)
        except ValueError as error:
            print(f'FAIL {error}')
            return 1
        source = manifest['source']
        print(f"PASS stage7-1-manifest revision={source['revision']} "
              f"files={source['files_sha256']} dirty={source['dirty']}")
        return 0
    old = json.loads(Path(args.old).read_text())
    new = json.loads(Path(args.new).read_text())
    problems = compare(old, new)
    print(json.dumps(dict(changed=problems, same=not problems), ensure_ascii=False))
    return 0 if not problems else 1


if __name__ == '__main__':
    sys.exit(main())
