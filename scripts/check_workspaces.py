#!/usr/bin/env python3
"""Check the package inventory and production dependencies of each build root."""
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
PLATFORM = {'abi', 'entry', 'kernel', 'ostd', 'probe'}
MEMBERS = {
    '.': {'cosir', 'kernel', 'hal', 'mapped-access', 'prima-abi', 'prima-runtime', 'prima-user',
          'user/apps', 'user/services', 'user/drivers', 'user/probes',
          'fs/redoxfs', 'libos/linux', 'libos/windows', 'prima-initgen', 'xtask'},
    'arch/x86_64': PLATFORM | {'init', 'runtime', 'ostd/fault'},
    'arch/aarch64': PLATFORM,
    'prima-user/rust-probe': {'.'},
}
FEATURES = ('gs-probe', 'gate-probe', 'gate-audit-probe', 'gs3-probe', 'ipi-probe',
            'tlb-probe', 'shootdown-probe', 'entry-percpu-probe', 'sched-percpu-probe',
            'smp-runtime')


def verify_members(root, actual):
    expected = {ROOT / root / member for member in MEMBERS[root]}
    if actual != expected:
        raise ValueError(f'{root} missing={expected - actual}, unexpected={actual - expected}')


def check(root):
    base = ROOT / root
    data = json.loads(subprocess.check_output([
        'cargo', 'metadata', '--locked', '--format-version', '1',
        '--manifest-path', str(base / 'Cargo.toml')], cwd=ROOT))
    if Path(data['workspace_root']) != base:
        raise ValueError(f'wrong workspace root for {root}')
    packages = {p['id']: p for p in data['packages']}
    paths = {key: Path(p['manifest_path']).parent for key, p in packages.items()}
    verify_members(root, {paths[key] for key in data['workspace_members']})
    edges = {n['id']: [d['pkg'] for d in n['deps']
                       if any(k['kind'] != 'dev' for k in d['dep_kinds'])]
             for n in data['resolve']['nodes']}
    for key in data['workspace_members']:
        package = paths[key]
        relative = package.relative_to(ROOT).as_posix()
        if root.startswith('arch/') or relative in ('kernel', 'hal'):
            for source in (package / 'src').rglob('*.rs'):
                for path in re.findall(r'#\[path\s*=\s*"([^"]+)"\]', source.read_text()):
                    if not (source.parent / path).resolve().is_relative_to(package):
                        raise ValueError(f'cross-package module in {source}: {path}')
        todo = list(edges[key])
        seen = set()
        while todo:
            dep = todo.pop()
            if dep in seen:
                continue
            seen.add(dep)
            todo.extend(edges[dep])
            if packages[dep]['source'] is not None:
                continue
            target = paths[dep].relative_to(ROOT).as_posix()
            if relative in ('kernel', 'hal', 'prima-abi') and target not in ('hal', 'prima-abi'):
                raise ValueError(f'{relative} pulls in {target}')
            if relative.startswith('arch/') and target.startswith('arch/') and not paths[dep].is_relative_to(base):
                raise ValueError(f'{relative} pulls in foreign platform {target}')
            if relative == 'mapped-access':
                raise ValueError(f'portable access depends on {target}')
            if relative.endswith(('/kernel', '/entry')) and (
                    (relative.endswith('/kernel') and target.endswith('/probe'))
                    or target.startswith(('user/', 'libos/', 'prima-user'))):
                raise ValueError(f'{relative} depends on {target}')
            if relative.startswith(('prima-runtime', 'prima-user', 'user/', 'libos/')) and target in (
                    'arch/x86_64/ostd', 'arch/aarch64/ostd'):
                raise ValueError(f'{relative} pulls in privileged {target}')
    print(f'PASS {root} ({len(data["workspace_members"])} members)')


def check_portable_runtime():
    tree = subprocess.check_output([
        'cargo', 'tree', '--locked', '-p', 'prima-runtime', '--target',
        'aarch64-unknown-none-softfloat', '--edges', 'normal,build',
        '--prefix', 'none', '--format', '{p}'], cwd=ROOT, text=True)
    for line in tree.splitlines():
        if str(ROOT / 'arch' / 'x86_64') in line:
            raise ValueError(f'AArch64 runtime pulls in x86_64 code: {line}')


def features():
    command = ['cargo', 'check', '--locked', '--manifest-path', 'arch/x86_64/Cargo.toml',
               '-p', 'prima-x86_64-entry', '--target', 'x86_64-unknown-none', '--features']
    for feature in ('smp-probe', 'smp-ap', *FEATURES):
        subprocess.run(command + [feature], check=True, cwd=ROOT)
    for feature in ('tlb-probe', 'sched-percpu-probe'):
        subprocess.run(['cargo', 'test', '--locked', '--manifest-path', 'arch/x86_64/Cargo.toml',
                        '-p', 'prima-x86_64-probe', '--features', feature], check=True, cwd=ROOT)
    bad = subprocess.run(command + ['ipi-probe,tlb-probe'], capture_output=True, cwd=ROOT)
    if bad.returncode == 0 or b'both borrow IRQ15' not in bad.stderr:
        raise ValueError('missing IRQ15 conflict rejection')


def check_lockfiles():
    """Shared packages must resolve to the same version and source in every lockfile.

    Archived migration experiments under `archive/` are intentionally outside every
    build root, so they are not compared.
    """
    resolved = {}
    for workspace in MEMBERS:
        lockfile = ROOT / workspace / 'Cargo.lock'
        data = tomllib.loads(lockfile.read_text())
        for package in data['package']:
            name = package['name']
            entry = (package.get('version'), package.get('source'))
            resolved.setdefault(name, {}).setdefault(workspace, set()).add(entry)
    for name, by_workspace in sorted(resolved.items()):
        if len(by_workspace) < 2:
            continue
        versions = set().union(*by_workspace.values())
        if len(versions) > 1:
            detail = ', '.join(
                f'{workspace}={sorted(entries)}'
                for workspace, entries in sorted(by_workspace.items()))
            raise ValueError(f'lockfile drift for {name}: {detail}')
    print(f'PASS lockfiles ({len(MEMBERS)} workspaces)')


if __name__ == '__main__':
    check_lockfiles()
    for workspace in MEMBERS:
        check(workspace)
    check_portable_runtime()
    features()
