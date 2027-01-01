#!/usr/bin/env python3
"""7.1-C frozen compatibility input replay and joint-scenario criteria.

Replays the frozen stage 5/6 inputs statically (no QEMU):

* stage 5 profile v2: 30 partial rows, each with API mapping, existing cases and
  uncovered parameters; rows without evidence are flagged explicitly.
* sbase echo E1-E6 / cat C1 / ls L1-L3: args, frozen stdout bytes and exit
  code 0, parsed from xtask/src/image.rs rather than restated.
* stage 6 D12 whitelist: 8 members, frozen busybox identity, 11-case difference
  list (first 8 = D12), ENOSYS/original-number/one-shot terminal anchors.
* host mirror of the stage6 witness closure rules for unsupported calls, with
  negative cases (this mirrors xtask/src/stage6.rs; QEMU remains lead-run).

It also encodes scenario 甲/乙 pass/reject criteria with host-only checkers and
records which stage-7 signed configurations cover each of the five joint steps.
Where no single image supports the combination, the gap stays unverified.
"""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

sys.dont_write_bytecode = True

ROOT = Path(__file__).resolve().parent.parent

V2_IDS = (
    'P5-ABI-01', 'P5-BOOT-01', 'P5-PROC-01', 'P5-PROC-02', 'P5-PROC-03',
    'P5-PROC-04', 'P5-PROC-05', 'P5-IO-01', 'P5-IO-02', 'P5-FD-01',
    'P5-FS-01', 'P5-FS-02', 'P5-FS-03', 'P5-FS-04', 'P5-FS-05',
    'P5-FS-06', 'P5-FS-07', 'P5-FS-08', 'P5-LIB-01', 'P5-LIB-02',
    'P5-TIME-01', 'P5-MM-01', 'P5-THREAD-01', 'P5-THREAD-02',
    'P5-SIGNAL-01', 'P5-SIGNAL-02', 'P5-TTY-01', 'P5-NET-01',
    'P5-RUST-01', 'P5-RUST-02',
)

V2_REPORTS = {
    'P5-ABI-01': 'archive/reports/2026-10-27-stage5-exit-signoff.md',
    'P5-BOOT-01': 'archive/reports/2026-10-22-stage5-m12-c-startup.md',
    'P5-PROC-01': 'archive/reports/2026-10-27-stage5-exit-signoff.md',
    'P5-PROC-02': 'archive/reports/2026-10-23-stage5-m15b1-process-metadata.md',
    'P5-PROC-03': 'archive/reports/2026-10-24-fork-continuation-report.md',
    'P5-PROC-04': 'archive/reports/2026-10-24-fork-continuation-report.md',
    'P5-PROC-05': 'archive/reports/2026-10-23-stage5-m17c3-exec.md',
    'P5-IO-01': 'archive/reports/2026-10-20-stage5-m8-user-vfs.md',
    'P5-IO-02': 'archive/reports/2026-10-20-stage5-m8-user-vfs.md',
    'P5-FD-01': 'archive/reports/2026-10-19-stage5-m7-fd-table.md',
    'P5-FS-01': 'archive/reports/2026-10-20-stage5-m8-user-vfs.md',
    'P5-FS-02': 'archive/reports/2026-10-20-stage5-m8-user-vfs.md',
    'P5-FS-03': 'archive/reports/2026-10-21-stage5-m9-metadata-cwd.md',
    'P5-FS-04': 'archive/reports/2026-10-21-stage5-m9-metadata-cwd.md',
    'P5-FS-05': 'archive/reports/2026-10-21-stage5-m9-metadata-cwd.md',
    'P5-FS-06': 'archive/reports/2026-10-22-stage5-m11-file-mutation.md',
    'P5-FS-07': 'archive/reports/2026-10-22-stage5-m13a-vfs-links.md',
    'P5-FS-08': 'archive/reports/2026-10-22-stage5-m13b-permissions-stdio.md',
    'P5-LIB-01': 'archive/reports/2026-10-19-stage5-m5-sbase-echo.md',
    'P5-LIB-02': 'archive/reports/2026-10-22-stage5-m13b-permissions-stdio.md',
    'P5-TIME-01': 'archive/reports/2026-10-19-stage5-m6-time.md',
    'P5-MM-01': 'archive/reports/2026-10-21-stage5-m10-anon-memory.md',
    'P5-THREAD-01': 'archive/reports/2026-10-23-stage5-m15b2b-thread-slots.md',
    'P5-THREAD-02': 'archive/reports/2026-10-23-stage5-m16a-futex.md',
    'P5-SIGNAL-01': 'archive/reports/2026-10-23-stage5-m18a-signal-kill.md',
    'P5-SIGNAL-02': 'archive/reports/2026-10-23-stage5-m18b-sigaction.md',
    'P5-TTY-01': 'archive/reports/2026-10-23-stage5-m14-tty-input.md',
    'P5-NET-01': 'archive/reports/2026-10-23-stage5-m19-loopback-udp.md',
    'P5-RUST-01': 'archive/reports/2026-10-27-stage5-exit-signoff.md',
    'P5-RUST-02': 'archive/reports/2026-10-27-stage5-exit-signoff.md',
}

EXPECTED_SBASE = {
    'E1': (['echo'], '\n'),
    'E2': (['echo', '-n'], ''),
    'E3': (['echo', 'hello'], 'hello\n'),
    'E4': (['echo', '-n', 'hello'], 'hello'),
    'E5': (['echo', 'a', 'b', 'c'], 'a b c\n'),
    'E6': (['echo', '--', '-n'], '-- -n\n'),
    'C1': (['cat', 'etc/motd'], 'welcome\n'),
    'L1': (['ls', 'etc'], 'hostname\nmotd\n'),
    'L2': (['ls', '.'], 'README\ndev\netc\nf\ntiny.elf\ntmp\nusr\n'),
    'L3': (['ls', 'etc/motd'], 'etc/motd\n'),
}

D12_MEMBERS = ('true', 'echo hello', 'cat <file>', 'ls <dir>', 'uname', 'sort',
               '探针 P1（自写）', '探针 P2（自写）')
D12_CASES_PREFIX = ['true', 'echo', 'cat', 'ls', 'uname', 'sort', 'P1', 'P2']
STAGE6_CASES = ['true', 'echo', 'cat', 'ls', 'uname', 'sort', 'P1', 'P2',
                'M4', 'M4-fork', 'M3']


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def rust_byte_string(text):
    """Decode the simple ASCII Rust byte-string escapes used by frozen cases."""
    return json.loads('"' + text + '"')


def parse_profile_v2(root=ROOT):
    path = Path(root) / 'docs/superpowers/specs/2026-10-25-stage5-profile-v2.md'
    text = path.read_text()
    rows = []
    in_table = False
    for line in text.splitlines():
        if line.startswith('| ID | API / 后端 | v2 状态 | 测试与限制 |'):
            in_table = True
            continue
        if in_table:
            if not line.startswith('|'):
                break
            cells = [cell.strip() for cell in line.strip().strip('|').split('|')]
            if len(cells) != 4 or cells[0] in ('---', 'ID'):
                continue
            ident, api, status, detail = cells
            if '；' in detail:
                evidence, limits = detail.split('；', 1)
            else:
                evidence, limits = detail, ''
            report = V2_REPORTS.get(ident, '（缺证据：未登记报告）')
            if not report.startswith('（') and not (Path(root) / report).is_file():
                report = f'（缺证据：报告缺失 {report}）'
            rows.append(dict(
                id=ident, api=api, status=status,
                evidence=evidence.strip() or '（缺少证据）',
                uncovered=limits.strip() or '（缺少证据/未列出参数）',
                report=report,
                source=str(path.relative_to(root)),
            ))
    ids = [row['id'] for row in rows]
    if ids != list(V2_IDS):
        raise ValueError(f'profile v2 rows mismatch: {ids}')
    if any(row['status'] != 'partial' for row in rows):
        raise ValueError('profile v2 row is not partial')
    flagged = [row['id'] for row in rows if '缺少证据' in row['evidence']]
    missing_report = [row['id'] for row in rows if '缺证据' in row['report']]
    return dict(rows=rows, count=len(rows), missing_evidence=flagged,
                missing_report=missing_report,
                sha256=hashlib.sha256(path.read_bytes()).hexdigest())


def parse_sbase_cases(root=ROOT):
    path = Path(root) / 'xtask/src/image.rs'
    text = path.read_text()

    def array(name, count):
        anchor = f'const {name}: '
        start = text.find(anchor)
        if start < 0:
            raise ValueError(f'{name} missing')
        eq = text.find('= [', start)
        end = text.find('];', eq)
        body = text[eq + 3:end]
        entries = re.findall(
            r'name: "(\w+)",\s*args: &\[([^\]]*)\],\s*stdout: b"((?:[^"\\]|\\.)*)"',
            body)
        if len(entries) != count:
            raise ValueError(f'{name} has {len(entries)} cases, expected {count}')
        return [(name_, re.findall(r'"([^"]*)"', args), rust_byte_string(stdout))
                for name_, args, stdout in entries]

    cases = {}
    for case_name, args, stdout in array('ECHO_CASES', 6):
        cases[case_name] = (args, stdout)
    for case_name, args, stdout in array('CAT_CASES', 1):
        cases[case_name] = (args, stdout)
    for case_name, args, stdout in array('LS_CASES', 3):
        cases[case_name] = (args, stdout)
    if cases != EXPECTED_SBASE:
        raise ValueError(f'frozen sbase cases drifted: {cases!r}')
    main = (Path(root) / 'xtask/src/main.rs').read_text()
    for token in ('image::ECHO_CASES', 'image::CAT_CASES', 'image::LS_CASES'):
        if token not in main:
            raise ValueError(f'full-suite case wiring missing: {token}')
    if 'fn test_program_rounds(' in main:
        start = main.index('fn test_program_rounds(')
        segment = main[start:start + 1200]
        for token in ('regression_rounds()?', 'PASS qemu bios {name} run={run}',
                      'BIOS {name} run {run} failed:'):
            if token not in segment:
                raise ValueError(f'test_program_rounds wiring missing: {token}')
        runner = 'test_program_rounds'
    elif 'test_program_twice' in main:
        runner = 'test_program_twice'
    else:
        raise ValueError('full-suite case wiring missing: '
                         'test_program_rounds/test_program_twice')
    for fn in ('check_stage5_linux_echo', 'check_stage5_linux_cat_ls'):
        start = text.find(f'fn {fn}(')
        if start < 0:
            raise ValueError(f'Linux reference check missing: {fn}')
        segment = text[start:start + 5000]
        if 'Some(0)' not in segment or '!= case.stdout' not in segment:
            raise ValueError(f'{fn} does not check exit 0 and exact stdout')
    return dict(cases=cases, expected_exit=0,
                source_sha256=sha256(path),
                notes='E6 args echo -- -n, stdout -- -n\\n; QEMU exit success '
                      f'code 33 maps to {runner} PASS')


def parse_d12(root=ROOT):
    root = Path(root)
    doc = root / 'docs/superpowers/compat/stage6-static-whitelist.md'
    text = doc.read_text()
    members = []
    section = text.split('## 成员', 1)[1].split('## 差分与证据规则', 1)[0]
    for line in section.splitlines():
        if line.startswith('|') and not line.startswith('|---') and '成员' not in line:
            cells = [cell.strip().replace('`', '') for cell in line.strip().strip('|').split('|')]
            if len(cells) >= 2:
                name = cells[0]
                if name.startswith('sort'):
                    name = 'sort'
                members.append(name)
    if tuple(members) != D12_MEMBERS:
        raise ValueError(f'D12 members drifted: {members}')
    observations = []
    obs_section = text.split('## 本次实际观察', 1)[1].split('## 后继关系', 1)[0]
    for line in obs_section.splitlines():
        if line.startswith('|') and not line.startswith('|---'):
            cells = [cell.strip().strip('`') for cell in line.strip().strip('|').split('|')]
            if len(cells) >= 2 and cells[0] not in ('成员',):
                observations.append(cells)
    if len(observations) != 8:
        raise ValueError(f'D12 observation rows: {len(observations)}')

    lock = json.loads((root / 'scripts/ci-inputs.lock.json').read_text())
    if lock['busybox']['elf_sha256'] not in text:
        raise ValueError('D12 doc does not pin the locked busybox hash')
    busybox_elf = root / 'target/ci-inputs/busybox/usr/bin/busybox'
    busybox_state = 'missing'
    if busybox_elf.is_file():
        observed = sha256(busybox_elf)
        if observed != lock['busybox']['elf_sha256']:
            raise ValueError('cached busybox ELF hash mismatch')
        if observed not in text:
            raise ValueError('D12 doc does not pin the locked busybox hash')
        if busybox_elf.stat().st_size != 2_124_608:
            raise ValueError('cached busybox size mismatch')
        busybox_state = f'present sha256={observed} size={busybox_elf.stat().st_size}'

    linux_rs = (root / 'libos/linux/src/linux.rs').read_text()
    match = re.search(r'pub const CASES: \[&str; 11\] = \[(.*?)\];', linux_rs, re.S)
    if not match:
        raise ValueError('linux.rs CASES anchor missing')
    cases = re.findall(r'"([^"]+)"', match.group(1))
    if cases != STAGE6_CASES:
        raise ValueError(f'stage6 CASES drifted: {cases}')
    stage6_rs = (root / 'xtask/src/stage6.rs').read_text()
    for token in ('D12 frozen busybox SHA-256 mismatch', 'prima_linux::linux::CASES',
                  'S6NOSYS|cookie=', 'value=-38', 'unsupported != nosys',
                  'failures != audited', 'completed != 1', 'args.len() != 6'):
        if token not in stage6_rs:
            raise ValueError(f'stage6.rs closure anchor missing: {token}')
    for probe in ('libos/linux/probes/p1.S', 'libos/linux/probes/p2.S'):
        if not (root / probe).is_file():
            raise ValueError(f'D12 probe missing: {probe}')
    return dict(members=members, observations=observations, cases=cases,
                d12_cases=cases[:8], extra_cases=cases[8:],
                busybox_input=busybox_state,
                busybox_sha256=lock['busybox']['elf_sha256'],
                doc_sha256=sha256(doc))


def parse_enosys_anchors(root=ROOT):
    root = Path(root)
    syscall_c = (root / 'libos/linux/c/prima_syscall.c').read_text()
    if 'return -PRIMA_ERRNO_ENOSYS;' not in syscall_c:
        raise ValueError('prima_syscall.c default ENOSYS missing')
    if '未列出的号一律 -ENOSYS' not in syscall_c:
        raise ValueError('prima_syscall.c original-number dispatch comment missing')
    if '#define PRIMA_ERRNO_ENOSYS 38' not in (root / 'libos/linux/c/prima_abi.h').read_text():
        raise ValueError('ENOSYS errno 38 anchor missing')
    matrix = (root / 'libos/linux/probes/matrix.c').read_text()
    if 'CHECK("unknown.enosys", S(0x7fffffff,-1,-1,-1,-1,-1,-1), -38);' not in matrix:
        raise ValueError('matrix unknown.enosys original number anchor missing')
    linux_rs = (root / 'libos/linux/src/linux.rs').read_text()
    if 'fn unsupported_raw_numbers_and_foreign_cookie_never_touch_parameters' not in linux_rs:
        raise ValueError('linux.rs unsupported raw number test missing')
    if '-38' not in linux_rs:
        raise ValueError('linux.rs -38 expectation missing')
    probe = (root / 'libos/linux/c/stage5_probe.c').read_text()
    for arity in (3, 4, 5, 6):
        if f'probe_raw{arity}(999, ' not in probe:
            raise ValueError(f'stage5 raw {arity} ENOSYS check missing')
    return dict(
        default_enosys='return -PRIMA_ERRNO_ENOSYS;',
        errno_value=38,
        original_number_probe='0x7fffffff',
        matrix_anchor='unknown.enosys',
        one_shot_closure=('stage6.rs: S6NOSYS/S6AUDIT value=-38, six args, '
                          'failures==audited, unsupported==nosys, single terminal'),
    )


def check_enosys_closure(case):
    """Host mirror of xtask/src/stage6.rs S6NOSYS/S6AUDIT/S6COUNT closure."""
    problems = []
    if case.get('status') != 0:
        problems.append('nonzero case exit status')
    nosys = case.get('nosys', [])
    audits = case.get('audits', [])
    cookies = set(case.get('cookies', []))
    if not cookies or any((cookie & 0xffff_ffff) == 0 or (cookie >> 32) == 0
                          for cookie in cookies):
        problems.append('invalid/empty task registration')
    requests = case.get('requests', 0)
    if requests <= 0:
        problems.append('no real client traps')
    for entry in nosys:
        if entry.get('cookie') not in cookies:
            problems.append('nosys cookie not registered')
        if entry.get('value') != -38:
            problems.append('nosys value is not -38')
    for entry in audits:
        if entry.get('cookie') not in cookies:
            problems.append('audit cookie not registered')
        if entry.get('value') != -38:
            problems.append('audit value is not -38')
        if len(entry.get('args', [])) != 6:
            problems.append('audit args not six')
    nosys_count = {}
    for entry in nosys:
        key = (entry.get('cookie'), entry.get('number'))
        nosys_count[key] = nosys_count.get(key, 0) + 1
    audit_count = {}
    for entry in audits:
        key = (entry.get('cookie'), entry.get('number'))
        audit_count[key] = audit_count.get(key, 0) + 1
    if nosys_count != audit_count:
        problems.append('nosys/audit count mismatch')
    if case.get('unsupported') != len(nosys):
        problems.append('unsupported count mismatch')
    counts = case.get('counts', {})
    if counts.get('trapped', 0) < counts.get('delivered', 0):
        problems.append('trapped < delivered')
    if counts.get('trapped') != sum(counts.get(name, 0) for name in
                                    ('replied', 'aborted', 'orphaned', 'cancelled')):
        problems.append('trapped != terminal sum')
    if counts.get('delivered') != requests:
        problems.append('delivered != requests')
    if counts.get('aborted') != case.get('unsupported'):
        problems.append('aborted != unsupported')
    if counts.get('orphaned') != 0:
        problems.append('orphaned != 0')
    if case.get('terminal_count', 1) != 1:
        problems.append('terminal count is not one')
    if case.get('cases_completed') != case.get('cases_total', 1):
        problems.append('incomplete case matrix')
    return problems


# --- scenario 甲 / 乙 host criteria ------------------------------------------

def check_scenario_a(trace):
    """Scenario 甲: quota exhaustion and authorization isolation criteria."""
    problems = []
    events = trace.get('events', [])
    if not trace.get('registered'):
        problems.append('missing frozen Q / budget registration')
    by_step = trace.get('steps', {})
    if by_step.get('both_initial_ok') is not True:
        problems.append('initial A/B requests did not both complete')
    if by_step.get('q_full_a') is not True:
        problems.append('A did not hold Q in-flight slots')
    verdict = by_step.get('q_plus_one')
    if verdict not in ('rejected', 'backpressure'):
        problems.append('Q+1 was not rejected/backpressured')
    if by_step.get('b_peer_completed') is not True:
        problems.append('B peer request did not complete')
    if by_step.get('release_retry_ok') is not True:
        problems.append('release-retry did not complete')
    if by_step.get('old_ref_failed_after_revoke') is not True:
        problems.append('old reference succeeded after revocation')
    if by_step.get('b_after_revoke_ok') is not True:
        problems.append('B state/quota changed after A revocation')
    if by_step.get('double_refund_attempt') == 'accepted':
        problems.append('duplicate completion refunded twice')
    if by_step.get('balance_consistent') is not True:
        problems.append('resource balance inconsistent')
    if not any(event.get('kind') == 'reject_observed' for event in events):
        problems.append('no reject/backpressure event observed')
    return problems


def check_scenario_b(rounds):
    """Scenario 乙: four write/commit/old-reply rounds."""
    problems = []
    if len(rounds) != 4:
        problems.append('scenario 乙 requires exactly four rounds')
    names = ['no_fault', 'before_commit', 'after_commit', 'old_reply']
    for name, current in zip(names, rounds):
        if current.get('round') != name:
            problems.append(f'round order mismatch: {current.get("round")}')
            continue
        if name == 'no_fault':
            if current.get('commits') != 1:
                problems.append('no_fault commits != 1')
            if current.get('valid_completions') != 1:
                problems.append('no_fault completions != 1')
            if current.get('reopen_match') is not True:
                problems.append('no_fault reopen mismatch')
            if current.get('duplicate_submit') or current.get('client_double_success'):
                problems.append('no_fault duplicate submission/success')
        elif name == 'before_commit':
            if current.get('commit_evidence') is not False:
                problems.append('before_commit has commit evidence')
            if current.get('reported_success'):
                problems.append('before_commit reported success without commit evidence')
            if current.get('retry_allowed') is not True:
                problems.append('before_commit retry not allowed')
        elif name == 'after_commit':
            if current.get('committed') is not True:
                problems.append('after_commit not committed')
            if current.get('reexecuted'):
                problems.append('after_commit was re-executed')
            if current.get('query_same_request') is not True:
                problems.append('after_commit query by original identity missing')
            if current.get('content_equality_used_as_dedup'):
                problems.append('content equality used as dedup evidence')
            if current.get('commit_unknown'):
                if current.get('final_state') not in ('Pending', 'Unknown'):
                    problems.append('unknown commit not kept pending/Unknown')
                if current.get('replayed'):
                    problems.append('unknown commit was replayed')
        elif name == 'old_reply':
            if current.get('old_reply_id') == current.get('new_request_id'):
                problems.append('old reply carried new request identity')
            if current.get('old_reply_completed_new_request'):
                problems.append('old reply completed new request')
            if current.get('double_release'):
                problems.append('old reply caused duplicate release')
            if current.get('wrong_revocation'):
                problems.append('old reply revoked new authorization')
            if current.get('new_request_state') not in ('Pending', 'InProgress', 'Complete'):
                problems.append('new request state not preserved')
    return problems


# --- joint five-step coverage map -------------------------------------------

JOINT_STEPS = [
    dict(step=1, behavior='native A and Linux B authorized access same service',
         status='split_image_partial',
         configs=[
             dict(feature='linux-proxy-lean', command='test-abi-whitelist',
                  shared='Store views: Linux busybox cat-shared + native sbase '
                         'cat /shared/note read explicit shared note'),
             dict(feature='linux-proxy-lean', command='test-linux-proxy',
                  shared='dual ABI proxy matrix including shared_store=1 negatives=7'),
             dict(feature='abi-joint', command='test-abi-joint',
                  shared='same-image baseline: Store subject and policy denials '
                         '(S7JAUTH), native read (S7RBASE) and Linux '
                         'cat-shared twice under one boot; ledger phase=0 zeroed'),
         ],
         observer='client results, Linux stdout hex, S6EXIT status=0, S7WHL; '
                  'manager checks source/session and Store checks policy/proxy '
                  'cookie/subject TaskSend target/generation',
         reject='cross-domain read must fail at Store policy view; wrong '
                'subject/policy rejected with EACCES and no state delta',
         gap='abi-joint is a dedicated diagnostic build, not a signed stage-7 '
             'profile; other quota kinds still only per-image'),
    dict(step=2, behavior='A reaches frozen quota while B submits same load',
         status='covered_for_OFD_quota_only',
         configs=[
             dict(feature='linux-proxy-lean', command='test-abi-isolation',
                  shared='quota window: native holds 8 OFD, 9th EMFILE=24; '
                         'Linux cat-shared progresses twice; close, refill 8 and retry'),
             dict(feature='abi-joint', command='test-abi-joint',
                  shared='same-image quota window (S7RHELD errno=24 held=8) '
                         'while Linux cat-shared reads; revoke follows in the '
                         'same boot'),
         ],
         observer='S7QBASE|read=1;held=0, S7QEX|side=native;errno=24;held=8;status=0, '
                  'S7ISOQ|case=quota;exhausted=native;other=linux;progress=1, '
                  'S7LX|read=1;proxy=1;status=0, S7QBAL|refill=8;errno=24;held=0, S7QOK|read=1;status=0',
         reject='native without independent budget must not bypass frozen 8 OFD '
                'limit; Linux must not be blocked while it has budget/global slot',
         gap='frozen quota here is Store per-owner OFD (8/global 9), not block '
             '4096 requests / 64 lease slots or net 4-frame window; no Q=>Q+1 '
             'queue-slot injection in this image'),
    dict(step=3, behavior='revoke A derived authorization after enqueue before '
                          'execution; delay one invalidation confirmation',
         status='split_image_partial',
         configs=[
             dict(feature='linux-proxy-lean', command='test-abi-isolation mode=revoke',
                  shared='same dual-personality image: native holds 8-OFD derived '
                         'proxy authorization while Linux cat-shared progresses '
                         'twice; PROXY_CLOSE after Linux report, FORK_ACK=0 is '
                         'the invalidation confirmation; stale slot submit '
                         'returns EACCES=13 from the Store; refill 8 + fresh '
                         'owner re-registration reads /shared/note'),
             dict(feature='abi-joint', command='test-abi-joint',
                  shared='same-image revocation: native holds 8-OFD derived '
                         'authorization, Linux cat-shared progresses, delayed '
                         'PROXY_CLOSE; stale slot EACCES=13, refill 8, fresh '
                         'owner re-registration (S7JQUEUE/S7RREV/S7ROLD/S7RBAL/'
                         'S7RNEW, S7ISO mode=revoke)'),
             dict(feature='shootdown-probe', command='test-shootdown',
                  shared='2/4 vCPU delayed ack, duplicate delivery, missing ack '
                         'timeout, retired root safety'),
             dict(feature='driver-death-revoke', command='test-driver-death-r4',
                  shared='2/4 vCPU four private segment revocations; old cap '
                         'unmap/remap refused; new segment zeroed'),
             dict(feature='host-only', command='cargo test -p prima-user '
                  '--features driver-death --lib supervision',
                  shared='CpuRevocationTargets out-of-order/late confirm; '
                         'RevocationPending blocks reuse until last confirmation'),
         ],
         observer='S7RBASE|slot=0;read=1, S7RHELD|side=native;errno=24;held=8, '
                  'S7LX progress, S7RREV|slot=0;ack=0, S7ROLD|errno=13;status=0, '
                  'S7RBAL|refill=8;errno=24;held=0, S7RNEW|slot=0;read=1;status=0, '
                  'S7ISO|mode=revoke;held=8;revoked=1;other=linux;progress=1;status=0; '
                  'per-target confirmation sequence; no permits/bound/reclaimed '
                  'before last confirm; old cap denied; independent domain progresses',
         reject='any old mapping reuse before last confirmation; old reference '
                'success after revoke (Store EACCES on the revoked slot); '
                'new-frame delivery pre-confirm; refill before release',
         gap='bounded voluntary revocation only: the authorization holder '
             'revokes after the other domain reported, not a third-party '
             'revoke at enqueue-before-execution time; the request queue is '
             'empty at close (bulk submits complete inline), so in-flight '
             'adjudication and a delayed hardware-style confirmation stay '
             'with shootdown/driver fixtures; driver revocation is not '
             'combined into the dual-personality image'),
    dict(step=4, behavior='clean round: authorized request after commit before '
                          'reply meets user service exit',
         status='split_image_partial',
         configs=[
             dict(feature='driver-death-r4', command='test-driver-death-r4',
                  shared='old BETA commits then dies; replacement epoch 2; app '
                         'queries old request, committed block, new request; '
                         'reply lost/Unknown adjudication'),
             dict(feature='driver-death', command='test-driver-death',
                  shared='old single-in-flight takeover/reclaim path'),
             dict(feature='store-restart', command='test-crash-points',
                  shared='host/QEMU Store crash points; 6 cases two rounds'),
             dict(feature='linux-proxy-lean,store-restart', command='test-abi-crash',
                  shared='default C client (stage5-async crash-point probe) arms the '
                         'five Store commit windows (admit/effect/exec/result) in a '
                         'dual-personality image and waits for each replacement; '
                         'C-side window adjudication and client exit witnessed '
                         '(S9ASYNC x5 + S9ASYNCDONE|fail=0 + S7ISOC); Linux-side '
                         'cat-shared reads twice after replacement (S7ISO)'),
             dict(feature='abi-joint', command='test-abi-joint',
                  shared='same-image recovery: after steps 1-3 and a zeroed '
                         'cleanup ledger (S7JLEDGER phase=1), the default C client '
                         'runs all five Store commit windows with one replacement '
                         'each (S9ASYNC x5 status=0, S9ASYNCDONE fail=0), exits, '
                         'and Linux cat-shared reads twice on the replaced Store '
                         '(S7ISO mode=crash)'),
             dict(feature='disk-test', command='test-storage',
                  shared='four commit windows, bad/read-only disk, 24 runs'),
         ],
         observer='DRVDEATH/DRVTAKEOVER/DRVDEATHR4 witnesses; side_effects=4, '
                  'service_epoch=2, ready_state=1; four commit windows allow old/new; '
                  'S9ASYNC window adjudication + S7ISOC + S7ISO|mode=crash for the '
                  'default C client config',
         reject='committed request re-executed; success reported without commit '
                'evidence; unknown commit replayed; same-content-only dedup',
         gap='R4 protocol injection (seq5/seq6) stays probe-driven; the default '
             'C client exits before Linux reads, so the two clients do not '
             'overlap across replacement or exercise late replies together'),
    dict(step=5, behavior='after recovery deliver old reply and reuse slot; '
                          'destroy test domains',
         status='host_only_partial',
         configs=[
             dict(feature='driver-death-r4', command='test-driver-death-r4',
                  shared='old/new identities distinct; old epoch requests rejected '
                         'by ServiceReadyGate; new request served by epoch 2'),
             dict(feature='host-only', command='cargo test -p prima-user '
                  '--features driver-death --lib supervision',
                  shared='same numeric task id new generation rejects old '
                         'cookie/epoch; stale late confirmation does not touch new'),
             dict(feature='revoke-probe', command='test-revoke',
                  shared='session slot reclamation over 10 rounds; old cookie '
                         'not resurrected'),
         ],
         observer='active/in-flight/history separated; old reply cannot complete '
                  'new request; independent authorization still works; slot '
                  'reuse keeps generation/epoch checks',
         reject='old reply completes new request, duplicate release/refund or '
                'wrong revocation; old epoch accepted by new instance',
         gap='literal old-reply delivery to a new request and real kernel task '
             'slot reuse are host-matrix/protocol-injection only; no dual-'
             'personality joint image'),
]
DISK_RESTART = dict(
    configs=[
        dict(feature='disk-test', command='test-boot-disk',
             shared='same candidate disk boot: FSR3 write/sync 8193 bytes; '
                    'fresh QEMU reopen/rename/mode'),
        dict(feature='disk-test', command='test-storage',
             shared='24 fresh QEMU runs: normal reopen, four commit windows, '
                    'bad/read-only disk'),
    ],
    observer='FSR3|write=1;bytes=8193;sync=1 and FSR3|reopen=1;bytes=8193;'
             'rename=1;mode=1; original images byte-identical on bad/read-only',
    reject='confirmed bytes disappear after restart; partial write accepted; '
           'bad/read-only disk modified',
    note='QEMU process-restart model with cache=none, not physical power loss')

SCENARIO_AB = {
    '甲': dict(
        title='quota exhaustion and authorization isolation',
        injection_points=[
            'fix Q and per-domain/global budgets before run; keep initial ledger',
            'A fills Q in-flight slots and blocks early completion',
            'A submits Q+1', 'B submits peer request during A exhaustion',
            'release one A slot and retry; clear queue; revoke A authorization',
            'replay old reference; verify B file/quota independence',
            'reconcile initial + charged - released == final, in-flight/cached '
            'reported separately',
        ],
        reject=[
            'Q+1 accepted without rejection/backpressure',
            'duplicate completion event refunds quota twice',
            'old reference succeeds after revocation',
            'B blocked or its ledger changed by A',
            'final balance mismatch or in-flight/cached conflated',
        ],
        anchors={
            'production_ledger': 'prima-runtime/src/device/quota.rs: MAX_IO_LEASES=64, '
                                 '4096 req/16 MiB per domain, global 16384/64 MiB',
            'reduced_fixture': 'disk-test with_io_quota per-domain DiskRequests=1',
            'QEMU_configs': ['linux-proxy-lean test-abi-isolation (OFD 8)',
                             'net-probe test-virtio-net (4-frame/backpressure)',
                             'disk-test test-storage (block ledger fixture)'],
            'gaps': 'queue-slot Q=>Q+1 refusal only host ledger; no single '
                    'image revocation of A derived auth with delayed confirm',
        }),
    '乙': dict(
        title='write commit and old reply',
        injection_points=[
            'no fault control: unique write request',
            'after receive before commit: confirm no commit then retry per protocol',
            'after commit before reply: restart and query same request by '
            'original identity',
            'after new instance ready: deliver old reply',
        ],
        reject=[
            'duplicate submission or duplicate client success',
            'reporting success without commit evidence',
            're-executing a committed request, or using same content as dedup',
            'old reply completes new request, duplicate release, or wrong revocation',
            'unknown commit reported success/replayed instead of staying pending',
        ],
        anchors={
            'QEMU_configs': ['driver-death-r4 test-driver-death-r4',
                             'store-restart test-crash-points',
                             'disk-test test-storage (four commit windows)',
                             'disk-test test-boot-disk (restart reopen)'],
            'host_configs': [
                'cargo test -p prima-user --features driver-death --lib driver_recovery',
                'cargo test -p prima-linux --test recovery_client --offline (10 tests)',
            ],
            'gaps': 'old reply injection in R4 is seq5 reply drop + query, not '
                    'literal delivery to a new request; default C client path '
                    'not shown to use full DG-5 query; no combined image',
        }),
}

LEAD_MATRIX = [
    dict(step='stage5 frozen sbase', feature='linux-probe',
         env={'PRIMA_LINUX_ELF': '$PWD/target/ci-inputs/busybox/usr/bin/busybox'},
         command='cargo run -q -p xtask --features linux-probe -- test',
         scope='full BIOS suite incl E1-E6/C1/L1-L3, 72 runs; each case twice, '
               'exact stdout and exit 0 + Linux reference checks'),
    dict(step='stage6 D12 differential', feature='linux-probe',
         env={'PRIMA_LINUX_ELF': '$PWD/target/ci-inputs/busybox/usr/bin/busybox'},
         command='cargo run -q -p xtask --features linux-probe -- test-linux',
         scope='11 same-ELF pinned Linux/Prima cases, 8 D12 members first; '
               'two rounds; stdout/stderr/status/audit'),
    dict(step='joint step 1-2', feature='linux-proxy-lean',
         env={'PRIMA_LINUX_ELF': '$PWD/target/ci-inputs/busybox/usr/bin/busybox'},
         command='cargo run -q -p xtask --features linux-proxy-lean -- '
                 'test-abi-whitelist / test-abi-isolation / test-linux-proxy',
         scope='steps 1-2 per-image evidence only; no revocation step'),
    dict(step='joint step 3', feature='shootdown-probe',
         env={}, command='cargo run -q -p xtask --features shootdown-probe -- '
                         'test-shootdown',
         scope='2/4 vCPU delayed ack/duplicate/timeout/retired root; separate image'),
    dict(step='joint step 3-5', feature='driver-death-revoke',
         env={}, command='cargo run -q -p xtask --features driver-death-revoke -- '
                         'test-driver-death-r4',
         scope='2/4 vCPU four private segment revocations + native ELF recovery; '
               'separate image'),
    dict(step='joint step 4-5', feature='driver-death-r4',
         env={}, command='cargo run -q -p xtask --features driver-death-r4 -- '
                         'test-driver-death-r4',
         scope='service exit before reply, replacement epoch 2, old request '
               'query, new request, reply loss, Unknown adjudication'),
    dict(step='disk restart', feature='disk-test',
         env={}, command='cargo run -q -p xtask --features disk-test -- '
                         'test-boot-disk; test-storage',
         scope='confirmed 8193-byte file across fresh QEMU; four commit windows'),
]


def collect(root=ROOT):
    root = Path(root)
    profile = parse_profile_v2(root)
    sbase = parse_sbase_cases(root)
    d12 = parse_d12(root)
    enosys = parse_enosys_anchors(root)
    return dict(
        profile_v2=dict(count=profile['count'], sha256=profile['sha256'],
                        missing_evidence=profile['missing_evidence'],
                        missing_report=profile['missing_report']),
        sbase=sbase,
        d12=d12,
        enosys=enosys,
        joint_steps=JOINT_STEPS,
        joint_verdict='unverified_combination_gap',
        disk_restart=DISK_RESTART,
        scenario_ab=SCENARIO_AB,
        lead_matrix=LEAD_MATRIX,
        checks_ran=['static frozen input parse', 'host witness closure mirror',
                    'host scenario criteria mirror'],
    )


def run_checks(root=ROOT):
    lines = []
    profile = parse_profile_v2(root)
    assert profile['count'] == 30
    lines.append(f"PASS profile v2 rows={profile['count']} all-partial "
                 f"sha256={profile['sha256'][:12]}")
    sbase = parse_sbase_cases(root)
    lines.append(f"PASS frozen sbase cases={len(sbase['cases'])} exit={sbase['expected_exit']}")
    d12 = parse_d12(root)
    lines.append(f"PASS D12 members={len(d12['members'])} cases={len(d12['cases'])} "
                 f"busybox={d12['busybox_input']}")
    enosys = parse_enosys_anchors(root)
    lines.append(f"PASS ENOSYS anchors errno={enosys['errno_value']} "
                 f"original={enosys['original_number_probe']}")
    valid_case = dict(
        cookies=[0x1_0000_0002], requests=2, status=0,
        nosys=[dict(cookie=0x1_0000_0002, number=0x7fffffff, value=-38)],
        audits=[dict(cookie=0x1_0000_0002, number=0x7fffffff, value=-38,
                     args=[-1] * 6)],
        unsupported=1,
        counts=dict(trapped=2, delivered=2, replied=1, aborted=1, orphaned=0,
                    cancelled=0),
        cases_completed=1, cases_total=1,
    )
    problems = check_enosys_closure(valid_case)
    if problems:
        raise ValueError(f'valid closure case rejected: {problems}')
    for field, mutation in [
        ('value', lambda c: c['nosys'][0].__setitem__('value', -1)),
        ('args', lambda c: c['audits'][0].__setitem__('args', [0] * 5)),
        ('audit', lambda c: c['audits'].clear()),
        ('terminal', lambda c: c.__setitem__('terminal_count', 2)),
        ('status', lambda c: c.__setitem__('status', 1)),
        ('cookie', lambda c: c['nosys'][0].__setitem__('cookie', 0x99)),
    ]:
        broken = json.loads(json.dumps(valid_case))
        mutation(broken)
        if not check_enosys_closure(broken):
            raise ValueError(f'negative case {field} was accepted')
    lines.append('PASS ENOSYS closure mirror rejects wrong value/args/audit/terminal/status/cookie')
    if collect(root)['joint_verdict'] != 'unverified_combination_gap':
        raise ValueError('joint verdict must stay unverified_combination_gap')
    lines.append('PASS joint five-step verdict=unverified_combination_gap')
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', default=str(ROOT))
    parser.add_argument('--check', action='store_true', help='run static replay checks')
    parser.add_argument('--json', help='write collected frozen-input summary as JSON')
    args = parser.parse_args(argv)
    try:
        if args.check:
            for line in run_checks(Path(args.root)):
                print(line)
        if args.json:
            data = collect(Path(args.root))
            out = Path(args.json)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(json.dumps(data, ensure_ascii=False, indent=2) + '\n')
            print(f'OK wrote {out}')
        if not args.check and not args.json:
            for line in run_checks(Path(args.root)):
                print(line)
    except (AssertionError, ValueError) as error:
        print(f'FAIL {error}')
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
