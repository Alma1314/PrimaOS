#!/usr/bin/env python3
"""Host tests for the 7.1-B state/authorization checker and fixtures."""

from pathlib import Path
import shutil
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import stage7_1_state_auth_check as check


class CounterexampleFixtures(unittest.TestCase):
    def test_control_failed_unbind_leaves_name_and_location_unchanged(self):
        violations = check.fixture_failed_unbind_control()
        self.assertEqual(violations, [])

    def test_failed_return_with_deleted_name_is_rejected(self):
        violations = check.fixture_failed_unbind_deletes_name()
        self.assertIn('failure_atomicity', {v.kind for v in violations})

    def test_single_core_invalidation_control_allows_reuse_only_after_confirm(self):
        view = check.single_core_frame_control()
        self.assertEqual(view['frames'][1]['owner'], 'domain-B')
        self.assertEqual(view['frames'][1]['state'], 'mapped')
        self.assertEqual(view['frames'][1]['targets'], [])

    def test_two_and_four_vcpu_partial_confirmation_refuses_allocation(self):
        for cpus in (2, 4):
            with self.subTest(cpus=cpus):
                violations, outcome = check.fixture_premature_frame_delivery(
                    cpus=cpus, inject=False)
                self.assertEqual(violations, [])
                self.assertFalse(outcome.ok)
                self.assertEqual(outcome.error, 'InvalidationPending')

    def test_duplicate_confirmation_is_idempotent_and_unknown_cpu_rejected(self):
        model = check.fresh_model()
        model.frames[1] = check.Frame(owner='A', state='mapped')
        self.assertTrue(check.unmap_frame(model, 1, [0, 2]).ok)
        self.assertTrue(check.confirm_invalidation(model, 1, 2).ok)
        duplicate = check.confirm_invalidation(model, 1, 2)
        self.assertTrue(duplicate.ok)
        self.assertFalse(duplicate.value)
        stray = check.confirm_invalidation(model, 1, 1)
        self.assertFalse(stray.ok)
        self.assertEqual(stray.error, 'InvalidCpuTarget')
        self.assertFalse(check.allocate_frame(model, 1, 'B').ok)
        self.assertTrue(check.confirm_invalidation(model, 1, 0).ok)
        self.assertTrue(check.allocate_frame(model, 1, 'B').ok)
        self.assertEqual(check.check_invariants(model), [])

    def test_premature_delivery_before_confirmation_is_rejected(self):
        for cpus in (2, 4):
            with self.subTest(cpus=cpus):
                violations, _ = check.fixture_premature_frame_delivery(
                    cpus=cpus, inject=True)
                self.assertIn('premature_frame_delivery',
                              {v.kind for v in violations})

    def test_duplicate_completion_refund_is_rejected(self):
        violations = check.fixture_duplicate_quota_refund()
        self.assertIn('quota_balance', {v.kind for v in violations})

    def test_second_completion_is_unknown_lease_without_state_delta(self):
        ledger = check.QuotaLedger(4096, 1, 8192, 2, lease_slots=2)
        admitted = ledger.admit_block(1, 100)
        self.assertTrue(admitted.ok)
        self.assertTrue(ledger.settle_block(admitted.value, 'Completed').ok)
        before = ledger.snapshot()
        duplicate = ledger.settle_block(admitted.value, 'Cancelled')
        self.assertFalse(duplicate.ok)
        self.assertEqual(duplicate.error, 'UnknownLease')
        self.assertEqual(before, ledger.snapshot())
        self.assertTrue(ledger.is_consistent())


class StateReview(unittest.TestCase):
    def test_derive_revoke_preserves_namespace_location_but_drops_held_by(self):
        model = check.fresh_model()
        derived = check.op_derive(model, 1, 4, {'seg_map_r'})
        self.assertTrue(derived.ok)
        child = derived.value
        self.assertEqual(model.caps[child].parent, 4)
        self.assertEqual(model.locations[child], ('held_by', 1))
        revoke = check.op_revoke(model, 4, 1)
        self.assertTrue(revoke.ok)
        self.assertFalse(model.caps[4].active)
        self.assertFalse(model.caps[child].active)
        self.assertNotIn(4, model.locations)
        self.assertNotIn(child, model.locations)
        self.assertEqual(check.check_invariants(model), [])
        # Second revoke fails without delta (Formal.Revoke idempotence).
        before = model.snapshot()
        again = check.op_revoke(model, 4, 1)
        self.assertFalse(again.ok)
        self.assertEqual(again.error, 'HolderMismatch')
        self.assertEqual(before, model.snapshot())

    def test_bound_child_survives_revoke_location_but_is_not_reachable(self):
        model = check.fresh_model()
        derived = check.op_derive(model, 1, 4, {'seg_map_r'})
        child = derived.value
        self.assertTrue(check.op_bind(model, 1, 2, 'lib', child).ok)
        self.assertTrue(check.op_revoke(model, 4, 1).ok)
        self.assertFalse(model.caps[child].active)
        self.assertEqual(model.locations[child], ('in_namespace', 2, 'lib'))
        self.assertEqual(check.check_invariants(model), [])

    def test_namespace_destroy_clears_entries_and_locations(self):
        model = check.fresh_model()
        self.assertTrue(check.op_bind(model, 1, 2, 'lib', 4).ok)
        self.assertTrue(check.op_destroy_namespace(model, 1, 2).ok)
        self.assertEqual(model.bindings, {})
        self.assertNotIn(4, model.locations)
        self.assertFalse(model.objects['ns:1'])
        self.assertEqual(check.check_invariants(model), [])

    def test_dead_mount_target_reports_mount_target_dead(self):
        model = check.fresh_model()
        # Model a mount entry whose mount capability points at a dead ns.
        model.caps[6] = check.Capability(1, 'ns:dead', frozenset({'derive', 'ns_resolve'}))
        model.bindings[(2, 'mnt')] = ('mount', 6)
        self.assertTrue(check.mount_target_dead(model, 2, model.bindings[(2, 'mnt')]))
        model.objects['ns:dead'] = True
        self.assertFalse(check.mount_target_dead(model, 2, model.bindings[(2, 'mnt')]))

    def test_failed_operations_are_atomic(self):
        model = check.fresh_model()
        self.assertTrue(check.op_bind(model, 1, 2, 'lib', 4).ok)
        second = check.op_derive(model, 1, 1, {'seg_map_r'})
        self.assertTrue(second.ok)
        before = model.snapshot()
        overlap = check.op_bind(model, 1, 2, 'lib', second.value)
        self.assertFalse(overlap.ok)
        self.assertEqual(overlap.error, 'Overlap')
        self.assertEqual(before, model.snapshot())
        unknown = check.op_unbind(model, 1, 2, 'nope')
        self.assertFalse(unknown.ok)
        self.assertEqual(before, model.snapshot())
        not_holder = check.op_revoke(model, 4, 2)
        self.assertFalse(not_holder.ok)
        self.assertEqual(before, model.snapshot())

    def test_single_core_and_multicore_views_agree_after_confirmation(self):
        single = check.fresh_model()
        single.frames[1] = check.Frame(owner='A', state='mapped')
        self.assertTrue(check.unmap_frame(single, 1, [0]).ok)
        self.assertTrue(check.confirm_invalidation(single, 1, 0).ok)
        self.assertTrue(check.allocate_frame(single, 1, 'B').ok)

        multi = check.fresh_model()
        multi.frames[1] = check.Frame(owner='A', state='mapped')
        self.assertTrue(check.unmap_frame(multi, 1, [0, 1, 2, 3]).ok)
        partial = check.allocate_frame(multi, 1, 'B')
        self.assertFalse(partial.ok)
        for cpu in (3, 1, 0, 2):
            self.assertTrue(check.confirm_invalidation(multi, 1, cpu).ok)
        self.assertTrue(check.allocate_frame(multi, 1, 'B').ok)

        self.assertEqual(check.lean_view(single)['auth'], check.lean_view(multi)['auth'])
        self.assertEqual(check.lean_view(single)['frames'], check.lean_view(multi)['frames'])
        self.assertEqual(check.lean_view(single)['container'],
                         check.lean_view(multi)['container'])

    def test_production_quota_scene_distinguishes_slot_and_domain_refusal(self):
        summary = check.production_quota_scene()
        self.assertEqual(summary['production_lease_slots'], 64)
        self.assertEqual(summary['production_domain_requests'], 4096)
        self.assertEqual(summary['fixture_domain_requests'], 1)
        self.assertEqual(summary['first_refusal'], 'LeaseTableFull')
        self.assertEqual(summary['reduced_refusal'], 'DomainExhausted')


class MappingAndIsolation(unittest.TestCase):
    def test_lean_mapping_anchors_exist(self):
        anchors = check.check_lean_mapping()
        self.assertIn('lean/Formal/State.lean', anchors)
        self.assertIn('lean/Formal/Quota.lean', anchors)

    def test_fixture_not_referenced_by_release_image_inputs(self):
        scanned = check.assert_host_only()
        self.assertIn('xtask/src/image.rs', scanned)
        self.assertIn('xtask/src/main.rs', scanned)

    def test_host_only_scan_rejects_release_reference(self):
        root = Path(__file__).resolve().parent.parent
        with tempfile.TemporaryDirectory() as temp:
            copy = Path(temp)
            (copy / 'xtask/src').mkdir(parents=True)
            (copy / 'xtask/src/image.rs').write_text(
                f'// include {check.FIXTURE_TOKEN}\n')
            (copy / 'xtask/src/main.rs').write_text('fn main() {}\n')
            (copy / 'xtask/Cargo.toml').write_text('[package]\nname = "xtask"\n')
            (copy / 'Cargo.toml').write_text('[workspace]\nmembers = []\n')
            (copy / 'prima-initgen').mkdir()
            (copy / 'prima-initgen/Cargo.toml').write_text('[package]\n')
            (copy / 'scripts').mkdir()
            (copy / 'scripts/ci.py').write_text('# ci\n')
            with self.assertRaises(ValueError):
                check.assert_host_only(copy)


if __name__ == '__main__':
    unittest.main()
