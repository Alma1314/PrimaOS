#!/usr/bin/env python3
"""Host tests for 7.1-C frozen input replay and scenario criteria."""

import copy
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import stage7_1_compat_replay as replay

ROOT = Path(__file__).resolve().parent.parent


class FrozenInputs(unittest.TestCase):
    def test_profile_v2_has_thirty_partial_rows_with_evidence_and_gaps(self):
        profile = replay.parse_profile_v2(ROOT)
        self.assertEqual(profile['count'], 30)
        self.assertEqual([row['id'] for row in profile['rows']], list(replay.V2_IDS))
        for row in profile['rows']:
            self.assertEqual(row['status'], 'partial', row['id'])
            self.assertNotIn('缺少证据', row['evidence'], row['id'])
            self.assertNotIn('缺少证据', row['uncovered'], row['id'])
            self.assertNotIn('缺证据', row['report'], row['id'])
        self.assertEqual(profile['missing_evidence'], [])
        self.assertEqual(profile['missing_report'], [])

    def test_profile_row_without_limit_cell_is_flagged(self):
        source = ROOT / 'docs/superpowers/specs/2026-10-25-stage5-profile-v2.md'
        text = source.read_text()
        marker = '| P5-ABI-01 | ABI check → 原生37 | partial | 1.0握手、保留位/拒绝例已纳入本轮host/机器见证；profile版本不改变原生ABI |'
        self.assertIn(marker, text)
        mutated = text.replace(marker, '| P5-ABI-01 | ABI check → 原生37 | partial | 只有证据 |')
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            target = root / 'docs/superpowers/specs/2026-10-25-stage5-profile-v2.md'
            target.parent.mkdir(parents=True)
            target.write_text(mutated)
            profile = replay.parse_profile_v2(root)
            row = profile['rows'][0]
            self.assertIn('缺少证据', row['uncovered'])

    def test_profile_non_partial_status_rejected(self):
        source = ROOT / 'docs/superpowers/specs/2026-10-25-stage5-profile-v2.md'
        mutated = source.read_text().replace(
            '| P5-ABI-01 | ABI check → 原生37 | partial |',
            '| P5-ABI-01 | ABI check → 原生37 | supported |', 1)
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            target = root / 'docs/superpowers/specs/2026-10-25-stage5-profile-v2.md'
            target.parent.mkdir(parents=True)
            target.write_text(mutated)
            with self.assertRaises(ValueError):
                replay.parse_profile_v2(root)

    def test_frozen_sbase_cases_match_exact_bytes_and_exit_zero(self):
        sbase = replay.parse_sbase_cases(ROOT)
        self.assertEqual(set(sbase['cases']), set(replay.EXPECTED_SBASE))
        self.assertEqual(sbase['expected_exit'], 0)
        self.assertEqual(sbase['cases']['E6'], (['echo', '--', '-n'], '-- -n\n'))
        self.assertEqual(sbase['cases']['C1'], (['cat', 'etc/motd'], 'welcome\n'))
        for name, (args, stdout) in replay.EXPECTED_SBASE.items():
            self.assertEqual(sbase['cases'][name], (args, stdout), name)

    def test_sbase_case_drift_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / 'xtask/src').mkdir(parents=True)
            image = (ROOT / 'xtask/src/image.rs').read_text().replace(
                'stdout: b"welcome\\n"', 'stdout: b"changed\\n"', 1)
            (root / 'xtask/src/image.rs').write_text(image)
            shutil.copy(ROOT / 'xtask/src/main.rs', root / 'xtask/src/main.rs')
            with self.assertRaises(ValueError):
                replay.parse_sbase_cases(root)

    def test_sbase_two_round_runner_wiring_required(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / 'xtask/src').mkdir(parents=True)
            shutil.copy(ROOT / 'xtask/src/image.rs', root / 'xtask/src/image.rs')
            main = (ROOT / 'xtask/src/main.rs').read_text()
            start = main.index('fn test_program_rounds(')
            broken = (main[:start]
                      + main[start:].replace('regression_rounds()?', '1', 1))
            (root / 'xtask/src/main.rs').write_text(broken)
            with self.assertRaises(ValueError):
                replay.parse_sbase_cases(root)

    def test_d12_has_eight_members_and_eleven_case_list(self):
        d12 = replay.parse_d12(ROOT)
        self.assertEqual(tuple(d12['members']), replay.D12_MEMBERS)
        self.assertEqual(len(d12['observations']), 8)
        self.assertEqual(d12['cases'], replay.STAGE6_CASES)
        self.assertEqual(d12['d12_cases'], replay.D12_CASES_PREFIX)
        self.assertEqual(d12['extra_cases'], ['M4', 'M4-fork', 'M3'])
        self.assertTrue(d12['busybox_sha256'].startswith('dbac288c'))
        if d12['busybox_input'] != 'missing':
            self.assertIn('sha256=dbac288c', d12['busybox_input'])

    def test_d12_missing_closure_anchor_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for rel in ('docs/superpowers/compat/stage6-static-whitelist.md',
                        'scripts/ci-inputs.lock.json', 'libos/linux/src/linux.rs',
                        'libos/linux/probes/p1.S', 'libos/linux/probes/p2.S'):
                destination = root / rel
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(ROOT / rel, destination)
            (root / 'xtask/src').mkdir(parents=True)
            stage6 = (ROOT / 'xtask/src/stage6.rs').read_text().replace(
                'S6NOSYS|cookie=', 'S6NOSYSX|cookie=')
            (root / 'xtask/src/stage6.rs').write_text(stage6)
            with self.assertRaises(ValueError):
                replay.parse_d12(root)

    def test_enosys_anchors_pin_errno_original_number_and_closure(self):
        anchors = replay.parse_enosys_anchors(ROOT)
        self.assertEqual(anchors['errno_value'], 38)
        self.assertEqual(anchors['original_number_probe'], '0x7fffffff')
        self.assertIn('failures==audited', anchors['one_shot_closure'])

    def test_collect_keeps_joint_verdict_unverified(self):
        data = replay.collect(ROOT)
        self.assertEqual(data['joint_verdict'], 'unverified_combination_gap')
        self.assertEqual(len(data['joint_steps']), 5)
        self.assertTrue(all(step['gap'] for step in data['joint_steps']))
        self.assertTrue(all(step['status'] != 'covered' for step in data['joint_steps']))
        self.assertIn('power loss', data['disk_restart']['note'])
        self.assertTrue(data['lead_matrix'])


class EnosysClosure(unittest.TestCase):
    def valid_case(self):
        return dict(
            cookies=[0x1_0000_0002], requests=2, status=0,
            nosys=[dict(cookie=0x1_0000_0002, number=0x7fffffff, value=-38)],
            audits=[dict(cookie=0x1_0000_0002, number=0x7fffffff, value=-38,
                         args=[-1] * 6)],
            unsupported=1,
            counts=dict(trapped=2, delivered=2, replied=1, aborted=1, orphaned=0,
                        cancelled=0),
            cases_completed=1, cases_total=1,
        )

    def test_valid_closure_passes(self):
        self.assertEqual(replay.check_enosys_closure(self.valid_case()), [])

    def test_negative_cases_rejected(self):
        mutations = {
            'wrong_value': lambda c: c['nosys'][0].__setitem__('value', -1),
            'short_args': lambda c: c['audits'][0].__setitem__('args', [0] * 5),
            'missing_audit': lambda c: c['audits'].clear(),
            'wrong_number': lambda c: c['audits'][0].__setitem__('number', 9),
            'unknown_cookie': lambda c: c['nosys'][0].__setitem__('cookie', 0x99),
            'status': lambda c: c.__setitem__('status', 1),
            'unsupported': lambda c: c.__setitem__('unsupported', 0),
            'two_terminals': lambda c: c.__setitem__('terminal_count', 2),
            'incomplete': lambda c: c.__setitem__('cases_completed', 0),
            'trapped_lt_delivered': lambda c: c['counts'].__setitem__('trapped', 1),
            'orphaned': lambda c: c['counts'].__setitem__('orphaned', 1),
            'no_requests': lambda c: c.__setitem__('requests', 0),
        }
        for name, mutate in mutations.items():
            with self.subTest(name=name):
                case = copy.deepcopy(self.valid_case())
                mutate(case)
                problems = replay.check_enosys_closure(case)
                self.assertTrue(problems, name)


class ScenarioA(unittest.TestCase):
    def valid(self):
        return dict(registered=True,
                    events=[dict(kind='reject_observed')],
                    steps=dict(both_initial_ok=True, q_full_a=True,
                               q_plus_one='rejected', b_peer_completed=True,
                               release_retry_ok=True, old_ref_failed_after_revoke=True,
                               b_after_revoke_ok=True,
                               double_refund_attempt='rejected',
                               balance_consistent=True))

    def test_valid_trace_passes(self):
        self.assertEqual(replay.check_scenario_a(self.valid()), [])

    def test_negative_cases_rejected(self):
        mutations = {
            'q_plus_one_accepted': lambda t: t['steps'].__setitem__('q_plus_one', 'completed'),
            'b_blocked': lambda t: t['steps'].__setitem__('b_peer_completed', False),
            'release_retry_failed': lambda t: t['steps'].__setitem__('release_retry_ok', False),
            'old_ref_succeeded': lambda t: t['steps'].__setitem__(
                'old_ref_failed_after_revoke', False),
            'double_refund': lambda t: t['steps'].__setitem__(
                'double_refund_attempt', 'accepted'),
            'b_changed': lambda t: t['steps'].__setitem__('b_after_revoke_ok', False),
            'balance': lambda t: t['steps'].__setitem__('balance_consistent', False),
            'no_reject_event': lambda t: t.__setitem__('events', []),
            'unregistered_q': lambda t: t.__setitem__('registered', False),
        }
        for name, mutate in mutations.items():
            with self.subTest(name=name):
                trace = self.valid()
                mutate(trace)
                self.assertTrue(replay.check_scenario_a(trace), name)


class ScenarioB(unittest.TestCase):
    def valid(self):
        return [
            dict(round='no_fault', commits=1, valid_completions=1, reopen_match=True,
                 duplicate_submit=False, client_double_success=False),
            dict(round='before_commit', commit_evidence=False, reported_success=False,
                 retry_allowed=True),
            dict(round='after_commit', committed=True, reexecuted=False,
                 query_same_request=True, content_equality_used_as_dedup=False,
                 commit_unknown=False),
            dict(round='old_reply', old_reply_id=7, new_request_id=8,
                 old_reply_completed_new_request=False, double_release=False,
                 wrong_revocation=False, new_request_state='InProgress'),
        ]

    def test_valid_four_rounds_pass(self):
        self.assertEqual(replay.check_scenario_b(self.valid()), [])

    def test_negative_cases_rejected(self):
        mutations = {
            'no_fault_duplicate_submit': lambda r: r[0].__setitem__('duplicate_submit', True),
            'no_fault_double_success': lambda r: r[0].__setitem__(
                'client_double_success', True),
            'no_fault_reopen': lambda r: r[0].__setitem__('reopen_match', False),
            'before_commit_success': lambda r: r[1].__setitem__('reported_success', True),
            'before_commit_no_retry': lambda r: r[1].__setitem__('retry_allowed', False),
            'after_commit_reexecuted': lambda r: r[2].__setitem__('reexecuted', True),
            'after_commit_no_query': lambda r: r[2].__setitem__('query_same_request', False),
            'after_commit_content_dedup': lambda r: r[2].__setitem__(
                'content_equality_used_as_dedup', True),
            'old_reply_same_id': lambda r: r[3].__setitem__('old_reply_id', 8),
            'old_reply_completes_new': lambda r: r[3].__setitem__(
                'old_reply_completed_new_request', True),
            'old_reply_double_release': lambda r: r[3].__setitem__('double_release', True),
            'old_reply_wrong_revoke': lambda r: r[3].__setitem__('wrong_revocation', True),
            'new_state_lost': lambda r: r[3].__setitem__('new_request_state', 'Reset'),
        }
        for name, mutate in mutations.items():
            with self.subTest(name=name):
                rounds = copy.deepcopy(self.valid())
                mutate(rounds)
                self.assertTrue(replay.check_scenario_b(rounds), name)

    def test_unknown_commit_stays_pending_without_replay(self):
        rounds = self.valid()
        rounds[2].update(commit_unknown=True, final_state='Unknown', replayed=False)
        self.assertEqual(replay.check_scenario_b(rounds), [])
        rounds[2]['final_state'] = 'Complete'
        self.assertTrue(replay.check_scenario_b(rounds))
        rounds[2]['final_state'] = 'Unknown'
        rounds[2]['replayed'] = True
        self.assertTrue(replay.check_scenario_b(rounds))

    def test_wrong_round_count_rejected(self):
        self.assertTrue(replay.check_scenario_b(self.valid()[:3]))
        self.assertTrue(replay.check_scenario_b(self.valid() + [dict(round='extra')]))


if __name__ == '__main__':
    unittest.main()
