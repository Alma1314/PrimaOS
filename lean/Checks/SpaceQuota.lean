import Formal.SpaceQuota

-- Axiom audit for SpaceQuota reference model.
#print axioms Formal.SpaceQuota.empty_wellformed
#print axioms Formal.SpaceQuota.findRes_none_of_absent
#print axioms Formal.SpaceQuota.findRes_cons_some
#print axioms Formal.SpaceQuota.findRes_bytes_le
#print axioms Formal.SpaceQuota.findRes_sumFor_le
#print axioms Formal.SpaceQuota.findRes_eraseRes_none
#print axioms Formal.SpaceQuota.sumOver_eraseRes_of_find
#print axioms Formal.SpaceQuota.sumFor_eraseRes_of_find
#print axioms Formal.SpaceQuota.eraseRes_of_find_none
#print axioms Formal.SpaceQuota.eraseRes_subset
#print axioms Formal.SpaceQuota.eraseRes_idsUnique
#print axioms Formal.SpaceQuota.removeDomain_sumFor_self
#print axioms Formal.SpaceQuota.removeDomain_sumFor_other
#print axioms Formal.SpaceQuota.removeDomain_sumOver_add
#print axioms Formal.SpaceQuota.removeDomain_subset
#print axioms Formal.SpaceQuota.removeDomain_idsUnique
#print axioms Formal.SpaceQuota.removeDomain_findRes_none
#print axioms Formal.SpaceQuota.reserve_spec
#print axioms Formal.SpaceQuota.reserve_wellformed
#print axioms Formal.SpaceQuota.reserve_global_rejected
#print axioms Formal.SpaceQuota.reserve_domain_rejected
#print axioms Formal.SpaceQuota.reserve_kernel_skips_domain_limit
#print axioms Formal.SpaceQuota.reserve_committed_unchanged
#print axioms Formal.SpaceQuota.reserve_adds_reserved
#print axioms Formal.SpaceQuota.reserve_total_grows
#print axioms Formal.SpaceQuota.commit_unknown_rejected
#print axioms Formal.SpaceQuota.commit_over_reserved_rejected
#print axioms Formal.SpaceQuota.commit_success
#print axioms Formal.SpaceQuota.commit_wellformed
#print axioms Formal.SpaceQuota.commit_then_commit_rejected
#print axioms Formal.SpaceQuota.abort_unknown_rejected
#print axioms Formal.SpaceQuota.abort_success
#print axioms Formal.SpaceQuota.abort_wellformed
#print axioms Formal.SpaceQuota.abort_releases_reservation
#print axioms Formal.SpaceQuota.abort_then_commit_rejected
#print axioms Formal.SpaceQuota.free_bounded
#print axioms Formal.SpaceQuota.free_wellformed
#print axioms Formal.SpaceQuota.reclaim_kept_eq
#print axioms Formal.SpaceQuota.reclaim_committed_unchanged
#print axioms Formal.SpaceQuota.reclaim_reserved_self
#print axioms Formal.SpaceQuota.reclaim_reserved_other
#print axioms Formal.SpaceQuota.reclaim_totalReserved
#print axioms Formal.SpaceQuota.reclaim_wellformed
#print axioms Formal.SpaceQuota.reclaim_then_commit_rejected

-- Executable anchors are embedded in Formal/SpaceQuota.lean.
