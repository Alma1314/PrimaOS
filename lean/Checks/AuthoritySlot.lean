import Formal.AuthoritySlot

-- Audit every R5 authority-slot realization theorem.
#print axioms Formal.AuthoritySlot.authorize_ok
#print axioms Formal.AuthoritySlot.authorize_free
#print axioms Formal.AuthoritySlot.authorize_stale
#print axioms Formal.AuthoritySlot.authorize_dead_target
#print axioms Formal.AuthoritySlot.authorize_wrong_holder
#print axioms Formal.AuthoritySlot.authorize_missing_right
#print axioms Formal.AuthoritySlot.derive_failure_preserves
#print axioms Formal.AuthoritySlot.derive_ok_handle
#print axioms Formal.AuthoritySlot.derive_ok_marks_slot
#print axioms Formal.AuthoritySlot.derive_ok_preserves_other
#print axioms Formal.AuthoritySlot.derive_child_cap_id_ordered
#print axioms Formal.AuthoritySlot.derive_occupied_slot_rejected
#print axioms Formal.AuthoritySlot.derive_retired_slot_rejected
#print axioms Formal.AuthoritySlot.derive_capacity_is_atomic
#print axioms Formal.AuthoritySlot.drop_failure_preserves
#print axioms Formal.AuthoritySlot.drop_ok_clears_slot
#print axioms Formal.AuthoritySlot.retireEntry_not_live
#print axioms Formal.AuthoritySlot.retireEntry_gen
#print axioms Formal.AuthoritySlot.retireEntry_gen_of_lt
#print axioms Formal.AuthoritySlot.retireEntry_gen_of_max
#print axioms Formal.AuthoritySlot.drop_structural_rejected
#print axioms Formal.AuthoritySlot.derive_makes_old_generation_stale
#print axioms Formal.AuthoritySlot.drop_then_reuse_generation
#print axioms Formal.AuthoritySlot.retireWhere_outside
#print axioms Formal.AuthoritySlot.retireWhere_live_false
#print axioms Formal.AuthoritySlot.retireWhere_retires
#print axioms Formal.AuthoritySlot.revoke_success
#print axioms Formal.AuthoritySlot.revoke_retires_root_authority
#print axioms Formal.AuthoritySlot.revoke_container_token_rejected
#print axioms Formal.AuthoritySlot.revoke_preserves_outside
#print axioms Formal.AuthoritySlot.revoked_exhausted_slot_capacity

-- Executable anchors matching kernel/host tests (authorization, drop, slot
-- reuse, allocation failure, revocation).
def root := Formal.AuthoritySlot.rootTable
#eval Formal.AuthoritySlot.authorize root 7 1 { slot := 1, gen := 1 }
#eval Formal.AuthoritySlot.authorize root 8 1 { slot := 1, gen := 1 }
#eval Formal.AuthoritySlot.authorize root 7 8 { slot := 1, gen := 1 }
#eval Formal.AuthoritySlot.authorize Formal.AuthoritySlot.emptyTable 7 1 { slot := 1, gen := 1 }
def d1 := Formal.AuthoritySlot.derive root 7 3 2 2 { slot := 1, gen := 1 }
#eval (Formal.AuthoritySlot.derive root 7 3 1 2 { slot := 1, gen := 1 }).2
#eval d1.2
def h1 : Formal.AuthoritySlot.Handle := { slot := 2, gen := 1 }
def dropped := Formal.AuthoritySlot.drop d1.1 7 Formal.AuthoritySlot.noStructural h1
#eval dropped.2
def r1 := Formal.AuthoritySlot.derive dropped.1 7 3 2 3 { slot := 1, gen := 1 }
#eval r1.2
#eval Formal.AuthoritySlot.authorize r1.1 7 1 { slot := 2, gen := 2 }
#eval Formal.AuthoritySlot.authorize d1.1 7 1 h1
def rv := Formal.AuthoritySlot.revoke root 7 Formal.AuthoritySlot.noStructural (fun i => i == 1)
  { slot := 1, gen := 1 }
#eval rv.2
#eval Formal.AuthoritySlot.authorize rv.1 7 1 { slot := 1, gen := 1 }
