#!/usr/bin/env python3
"""7.1-A failure diagnostics: classify where a captured xtask/QEMU log stopped
(build end, process start, first byte, last guest event, exit) without changing
timeouts, case selection or instrumentation. Reads logs only; never runs QEMU."""

import argparse
import hashlib
import json
import re
from pathlib import Path
import sys

sys.dont_write_bytecode = True

# Guest lines use "<TAG>|..." (PRIMA, ECHO, VFS, S6GATE, A64, ...); bootloader
# logs use "INFO :"/"WARN :"/"ERROR:" before the kernel takes over.
GUEST_LINE = re.compile(r'^([A-Z][A-Z0-9_]{1,23})\|')
BOOTLOADER_LINE = re.compile(r'^(?:INFO|WARN|ERROR|DEBUG) :')
FINISHED_LINE = re.compile(r'^\s*Finished\b')
RUNNING_LINE = re.compile(r'^\s*Running\s+`')
CI_RUN_LINE = re.compile(r'^RUN (\S+) (\d+)/(\d+):')
TIMEOUT = re.compile(r'QEMU timed out after (\d+)s')
UNEXPECTED_EXIT = re.compile(r'unexpected QEMU exit code: expected (\d+), got (-?\d+)')
NO_NUMERIC_EXIT = re.compile(r'QEMU returned no numeric exit code')
REFERENCE_FAILURE = re.compile(r'Linux stage5 \S+ mismatch|Linux reference: Output')
SPAWN_FAILED = re.compile(r'failed to start .*qemu|qemu-system-x86_64 not found', re.I)
FAILED_LINE = re.compile(r'^FAIL\b', re.M)
PASS_LINE = re.compile(r'^PASS\b', re.M)
BLOCK_START = re.compile(r'^(?:[A-Za-z0-9_./-]+|Linux [^\s:]+|default run=\d+): ')


def split_streams(text):
    """Extract the stdout/stderr sections embedded by qemu::with_output."""
    lines = text.splitlines()
    if 'stdout:' not in lines:
        return None, None
    start = lines.index('stdout:')
    if 'stderr:' in lines[start + 1:]:
        end = lines.index('stderr:', start + 1)
        stdout = '\n'.join(lines[start + 1:end])
        stderr = '\n'.join(lines[end + 1:])
    else:
        stdout = '\n'.join(lines[start + 1:])
        stderr = ''
    return stdout, stderr


def guest_lines(text):
    return [line.rstrip('\r') for line in (text or '').splitlines() if GUEST_LINE.match(line)]


def describe_guest(line):
    match = GUEST_LINE.match(line)
    tag = match.group(1)
    fields = {}
    for field in line.split('|')[1:]:
        key, sep, value = field.partition('=')
        if sep:
            fields[key] = value
    event = fields.get('event')
    seq = fields.get('seq')
    label = ':'.join(part for part in (tag, f'seq={seq}' if seq else None, event) if part)
    return label, tag, seq, event


def classify_exit(text):
    timeout = TIMEOUT.search(text)
    if timeout:
        return dict(kind='host_timeout', seconds=int(timeout.group(1)), label=timeout.group(0))
    exit_match = UNEXPECTED_EXIT.search(text)
    if exit_match:
        return dict(kind='nonzero_exit', expected=int(exit_match.group(1)),
                    actual=int(exit_match.group(2)), label=exit_match.group(0))
    if NO_NUMERIC_EXIT.search(text):
        return dict(kind='no_numeric_exit', label='QEMU returned no numeric exit code')
    if REFERENCE_FAILURE.search(text):
        first = next(line for line in text.splitlines() if REFERENCE_FAILURE.search(line))
        return dict(kind='reference_failure', label=first[:160])
    if SPAWN_FAILED.search(text):
        return dict(kind='spawn_failed', label=SPAWN_FAILED.search(text).group(0))
    if FAILED_LINE.search(text):
        first = next(line for line in text.splitlines() if line.startswith('FAIL'))
        return dict(kind='validation_failed', label=first[:160])
    if PASS_LINE.search(text):
        return dict(kind='passed', label=next(line for line in text.splitlines()
                                              if line.startswith('PASS'))[:160])
    return dict(kind='unknown', label=None)


def classify_block(text, label=None):
    """Return startup-progress stages for one failure/log block."""
    stdout, stderr = split_streams(text)
    body = stdout if stdout is not None else text
    lines = body.splitlines()
    first_byte = next((line for line in lines if line.strip()), None)
    bootloader = sum(1 for line in lines if BOOTLOADER_LINE.match(line))
    events = guest_lines(body)
    first_event = describe_guest(events[0])[0] if events else None
    last_event = describe_guest(events[-1])[0] if events else None
    build_line = next((line.strip() for line in reversed(text.splitlines())
                       if FINISHED_LINE.match(line) or 'Compiling ' in line), None)
    running_line = next((line.strip() for line in text.splitlines()
                         if RUNNING_LINE.match(line)), None)
    ci_run = CI_RUN_LINE.match(text.splitlines()[0]) if text.splitlines() else None
    exit_info = classify_exit(text)
    qemu_started = bool(TIMEOUT.search(text) or UNEXPECTED_EXIT.search(text)
                        or NO_NUMERIC_EXIT.search(text) or events or bootloader
                        or running_line or SPAWN_FAILED.search(text))
    stages = dict(
        build_end=dict(observed=build_line is not None, line=build_line),
        process_start=dict(observed=qemu_started,
                           evidence=running_line or (ci_run.group(0) if ci_run else None)),
        first_byte=dict(observed=first_byte is not None,
                        line=first_byte[:160] if first_byte is not None else None),
        last_guest_event=dict(observed=last_event is not None, event=last_event,
                              first=first_event, count=len(events)),
        exit=dict(observed=exit_info['kind'] != 'unknown', **exit_info),
    )
    return dict(label=label, bootloader_lines=bootloader,
                stdout_bytes=len(stdout.encode()) if stdout is not None else None,
                stderr_bytes=len(stderr.encode()) if stderr is not None else None,
                stderr_first_line=(next((line for line in stderr.splitlines() if line.strip()), None)
                                   or None) if stderr is not None else None,
                stages=stages,
                summary=(f"exit={exit_info['kind']}"
                         + (f"@{exit_info.get('seconds')}s" if 'seconds' in exit_info else '')
                         + f" build_end={build_line is not None}"
                         + f" qemu_started={qemu_started}"
                         + f" first_byte={first_byte is not None}"
                         + f" guest_events={len(events)}"
                         + f" last_event={last_event}"
                         + f" stderr={len(stderr.encode()) if stderr is not None else 0}B"))


def classify_suite_errors(text):
    """Split an xtask full-suite-errors.log into labelled failure blocks."""
    blocks = []
    current, label = [], None
    for line in text.splitlines():
        if BLOCK_START.match(line) and (label is None or current and current[-1] == ''):
            if current and label is not None:
                blocks.append(classify_block('\n'.join(current), label))
            current, label = [line], line.split(': ', 1)[0]
        else:
            current.append(line)
    if current and label is not None:
        blocks.append(classify_block('\n'.join(current), label))
    return blocks


def analyse_text(text):
    """Classify a log that may hold one or several failure blocks."""
    if re.search(r'^\S[^\n]*: BIOS \S+ run \d+ failed:', text, re.M):
        return dict(kind='suite-errors', blocks=classify_suite_errors(text))
    return dict(kind='single-log', block=classify_block(text))


def analyse_ci_run(path):
    """Classify every step of a scripts/ci.py run directory or result.json."""
    path = Path(path)
    directory = path if path.is_dir() else path.parent
    result = json.loads((directory / 'result.json').read_text())
    steps = []
    for index, record in enumerate(result.get('steps', [])):
        log = directory / record.get('log', f'{index:02}.log')
        entry = dict(index=index, status=record.get('status'), exit_code=record.get('exit_code'),
                     seconds=record.get('seconds'),
                     remaining_seconds_at_start=record.get('remaining_seconds_at_start'),
                     argv=record.get('argv'))
        entry['log_identity_matches'] = None
        if log.is_file():
            raw = log.read_bytes()
            identity = dict(size=len(raw), sha256=hashlib.sha256(raw).hexdigest())
            entry['log_identity_matches'] = identity == record.get('log_identity')
            if record.get('traces'):
                entry['traces'] = [dict(path=t['path'],
                                        matches=(directory / t['path']).is_file()
                                        and dict(size=(directory / t['path']).stat().st_size,
                                                 sha256=hashlib.sha256((directory / t['path']).read_bytes()).hexdigest())
                                        == dict(size=t['size'], sha256=t['sha256']))
                                   for t in record['traces']]
            entry['analysis'] = analyse_text(raw.decode('utf-8', 'replace'))
        elif record.get('log_identity') is not None:
            entry['log_identity_matches'] = False
        if record.get('status') == 'timed_out':
            entry['timeout_tail_tail'] = (record.get('timeout_tail') or '')[-300:]
        steps.append(entry)
    return dict(group=result.get('group'), status=result.get('status'),
                budget_seconds=result.get('budget_seconds'),
                source=result.get('source'), error=result.get('error'), steps=steps)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    single = sub.add_parser('classify', help='classify one captured log or suite-errors file')
    single.add_argument('log')
    single.add_argument('--json', action='store_true')
    ci_run = sub.add_parser('ci-run', help='classify a scripts/ci.py run directory or result.json')
    ci_run.add_argument('path')
    ci_run.add_argument('--json', action='store_true')
    args = parser.parse_args(argv)
    if args.command == 'classify':
        path = Path(args.log)
        if not path.is_file():
            print(f'FAIL missing log: {path}')
            return 1
        analysis = analyse_text(path.read_text(errors='replace'))
        if args.json:
            print(json.dumps(analysis, ensure_ascii=False, indent=2))
        elif analysis['kind'] == 'suite-errors':
            for block in analysis['blocks']:
                print(f"{block['label']}: {block['summary']}")
        else:
            block = analysis['block']
            print(block['summary'])
            for name, stage in block['stages'].items():
                print(f'  {name}: {json.dumps(stage, ensure_ascii=False)}')
        return 0
    if args.command == 'ci-run':
        path = Path(args.path)
        if path.is_dir():
            path = path / 'result.json'
        if not path.is_file():
            print(f'FAIL missing result: {path}')
            return 1
        analysis = analyse_ci_run(path)
        if args.json:
            print(json.dumps(analysis, ensure_ascii=False, indent=2))
        else:
            print(f"group={analysis['group']} status={analysis['status']} "
                  f"budget={analysis['budget_seconds']} error={analysis['error']}")
            for step in analysis['steps']:
                line = (f"step={step['index']} status={step['status']} exit={step['exit_code']} "
                        f"seconds={step['seconds']} log_ok={step.get('log_identity_matches')}")
                if 'analysis' in step:
                    a = step['analysis']
                    if a['kind'] == 'suite-errors':
                        for block in a['blocks']:
                            line += f"\n  suite [{block['label']}] {block['summary']}"
                    else:
                        line += f"\n  {a['block']['summary']}"
                if step.get('timeout_tail_tail'):
                    line += f"\n  timeout_tail={step['timeout_tail_tail']!r}"
                print(line)
        return 0
    return 1


if __name__ == '__main__':
    sys.exit(main())
