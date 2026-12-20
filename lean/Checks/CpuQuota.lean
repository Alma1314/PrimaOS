import Formal.CpuQuota

-- Audit every CPU quota theorem dependency.
#print axioms Formal.CpuQuota.empty_wellformed
#print axioms Formal.CpuQuota.chargeA_within_not_throttled
#print axioms Formal.CpuQuota.chargeA_over_throttled
#print axioms Formal.CpuQuota.chargeA_leaves_B
#print axioms Formal.CpuQuota.chargeA_preserves_B_throttle
#print axioms Formal.CpuQuota.chargeA_preserves_B_budget
#print axioms Formal.CpuQuota.chargeA_accounting
#print axioms Formal.CpuQuota.throttle_monotone
#print axioms Formal.CpuQuota.refill_clears_usage
#print axioms Formal.CpuQuota.refill_preserves_budget_and_charges
#print axioms Formal.CpuQuota.refill_wellformed
#print axioms Formal.CpuQuota.refill_not_throttled
#print axioms Formal.CpuQuota.pick_prefers_unthrottled_A
#print axioms Formal.CpuQuota.throttled_A_other_domain_runs
#print axioms Formal.CpuQuota.both_throttled_no_candidate
#print axioms Formal.CpuQuota.throttled_A_refill_recovers
#print axioms Formal.CpuQuota.non_throttled_within_budget

-- Executable anchors: budget 50 ms in abstract units; charge boundary / isolation / refill.
#eval Formal.CpuQuota.pick
  { usedA := 50, usedB := 50, budget := 50, chargedA := 50, chargedB := 50 }
#eval Formal.CpuQuota.pick (Formal.CpuQuota.chargeA (Formal.CpuQuota.empty 50) 51)
#eval Formal.CpuQuota.pick
  (Formal.CpuQuota.chargeB (Formal.CpuQuota.chargeA (Formal.CpuQuota.empty 50) 51) 10)
#eval Formal.CpuQuota.pick (Formal.CpuQuota.refill (Formal.CpuQuota.chargeA (Formal.CpuQuota.empty 50) 51))
#eval (Formal.CpuQuota.chargeA (Formal.CpuQuota.empty 50) 51).usedA
