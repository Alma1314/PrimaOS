#!/usr/bin/env python3
"""Host tests for the 7.1-R R1 P6 joint fixture and negative criteria."""

from pathlib import Path
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import stage7_1_r1_p6_joint as joint

ROOT = Path(__file__).resolve().parent.parent


class Anchors(unittest.TestCase):
    def setUp(self):
        self.anchors = joint.parse_anchors(ROOT)

    def test_candidate_8979254_anchors(self):
        a = self.anchors
        self.assertEqual(a['EMERGENCY_FRAMES'], 16)
        self.assertEqual(a['MAX_FRAME_OWNERS'], 2304)
        self.assertEqual(a['PRESSURE_FRAME_OWNERS'], 2602)
        self.assertEqual(a['MAX_TABLE_FRAMES'], 256)
        self.assertEqual(a['MAX_TABLE_FRAMES_PER_SPACE'], 128)
        self.assertEqual(a['MAX_TABLE_ROOTS'], 64)
        self.assertEqual(a['MAX_SEGMENT_FRAMES'], 149)
        self.assertEqual(a['MAX_SEGMENT_FRAMES_PER_SPACE'], 1536)
        self.assertEqual(a['MAX_AUDIT_EVENTS'], 16384)
        self.assertEqual(a['AUDIT_KERNEL_RESERVE'], 1024)
        self.assertEqual(a['AUDIT_DOMAIN_LIMIT'], 14336)
        self.assertEqual(a['MAX_CAPABILITY_HISTORY'], 1280)
        self.assertGreaterEqual(a['MAX_SEGMENT_OBJECTS'], 64)
        # P3/P5 candidate updates are detected dynamically (8979254: False;
        # P3/P5 patch: True, segment slots 128).
        self.assertIsInstance(a['slot_mask_bitmap'], bool)
        self.assertIsInstance(a['sealed_history'], bool)
        if a['slot_mask_bitmap']:
            self.assertGreaterEqual(a['MAX_SEGMENT_OBJECTS'], 128)

    def test_missing_anchor_rejected(self):
        with self.assertRaises(ValueError):
            joint._resolve_constants(('const X: usize = 1;',), ('MISSING',))


class Scenarios(unittest.TestCase):
    def setUp(self):
        self.anchors = joint.parse_anchors(ROOT)

    def test_reserve_scene(self):
        problems, _ = joint.reserve_scene(self.anchors)
        self.assertEqual(problems, [])

    def test_w7_pressure_partial_rollback(self):
        problems, info = joint.w7_scene(self.anchors)
        self.assertEqual(problems, [])
        self.assertEqual(info['pressure'], 6)
        self.assertEqual(info['pressure_pages'], 894)
        self.assertEqual(info['large_pages'], 534)

    def test_tlb_delay_2_and_4_vcpu(self):
        for cpus in (2, 4):
            with self.subTest(cpus=cpus):
                problems, info = joint.tlb_delayed_scene(self.anchors, cpus)
                self.assertEqual(problems, [])
                self.assertEqual(info['b_progress'], 8)
                self.assertLess(info['delayed_cpu'], cpus)

    def test_dma_unquiesced_and_alloc_failure(self):
        problems, info = joint.dma_unquiesced_scene(self.anchors)
        self.assertEqual(problems, [])
        self.assertEqual(info['released_once'], 1)
        self.assertFalse(info['permit'])

    def test_restart_quota_audit_budget(self):
        problems, info = joint.restart_quota_scene(self.anchors)
        self.assertEqual(problems, [])
        self.assertEqual(info['restarts'], {'store': 3, 'manager': 5})
        self.assertEqual(info['progress'], 3)
        self.assertEqual(info['audit_delta'], 11)
        self.assertEqual(info['history_delta'], 8)

    def test_allocation_failure_rolls_back_every_site(self):
        ledger = joint.make_ledger(self.anchors, free_frames=1024, image_frames=0)
        before = ledger.snapshot()
        for site in (0, 1, 5, 10):
            ok, reason, acquired = ledger.allocate(1, 12, 'segment', fail_at=site)
            self.assertFalse(ok)
            self.assertEqual(reason, 'injected_failure')
            self.assertEqual(acquired, [])
            self.assertEqual(ledger.snapshot(), before)

    def test_reserve_thresholds(self):
        small = joint.make_ledger(self.anchors, free_frames=127, image_frames=0)
        self.assertEqual(small.reserve, 0)
        exact = joint.make_ledger(self.anchors, free_frames=128, image_frames=0)
        self.assertEqual(exact.reserve, 16)
        ledger = joint.make_ledger(self.anchors, free_frames=160, image_frames=0)
        ok, reason, _ = ledger.allocate(1, 145, 'segment')
        self.assertFalse(ok)
        self.assertEqual(reason, 'reserve')
        ok, _, _ = ledger.allocate(1, 144, 'segment')
        self.assertTrue(ok)
        self.assertEqual(ledger.free, 16)


class Witness(unittest.TestCase):
    def setUp(self):
        self.anchors = joint.parse_anchors(ROOT)
        fields, failures = joint.joint_witness(self.anchors, 2)
        self.assertEqual(failures, [])
        self.line = joint.format_witness(fields)

    def test_valid_witness(self):
        self.assertEqual(joint.check_witness(self.line, expected_smp=2), [])
        self.assertEqual(joint.check_witness(joint.format_witness(
            joint.joint_witness(self.anchors, 4)[0]), expected_smp=4), [])

    def test_negative_witnesses_rejected(self):
        bad_lines = [
            self.line + '\nPRIMA|event=panic|status=error',
            self.line.replace('domains=3', 'domains=1'),
            self.line.replace('dma_retry=1', 'dma_retry=2'),
            self.line.replace(';residue=0', ''),
            self.line + '\n' + self.line,
            self.line + '\nR1P6FAIL|premature_reuse',
            self.line.replace('residue=0', 'residue=1'),
            self.line.replace('ok=1', 'ok=0'),
            self.line.replace('smp=2', 'smp=3'),
            self.line.replace('premature_reuse=0', 'premature_reuse=1'),
            self.line.replace('tlb_delay=1', 'tlb_delay=0'),
            self.line.replace('w7_repeat=4', 'w7_repeat=3'),
            self.line.replace('domains=3', 'domains=9'),
            self.line.replace('audit_linear=1;', 'audit_linear=1;audit_linear=1;'),
        ]
        for bad in bad_lines:
            with self.subTest(bad=bad[:60]):
                self.assertTrue(joint.check_witness(bad, expected_smp=2))

    def test_wrong_smp_in_witness(self):
        fields, _ = joint.joint_witness(self.anchors, 2)
        line = joint.format_witness(fields)
        self.assertTrue(joint.check_witness(line, expected_smp=4))


if __name__ == '__main__':
    unittest.main()
