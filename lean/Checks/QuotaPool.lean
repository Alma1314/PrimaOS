import Formal.QuotaPool

-- Audit every general multi-domain quota theorem.
#print axioms Formal.QuotaPool.getAt_le_total
#print axioms Formal.QuotaPool.getAt_allLe
#print axioms Formal.QuotaPool.total_setAt
#print axioms Formal.QuotaPool.allLe_setAt
#print axioms Formal.QuotaPool.empty_wellformed
#print axioms Formal.QuotaPool.admit_total
#print axioms Formal.QuotaPool.admit_preserves
#print axioms Formal.QuotaPool.release_total
#print axioms Formal.QuotaPool.release_preserves
#print axioms Formal.QuotaPool.only_admit_grows_global
#print axioms Formal.QuotaPool.release_does_not_create
#print axioms Formal.QuotaPool.getAt_setAt_other
#print axioms Formal.QuotaPool.transfer_success
#print axioms Formal.QuotaPool.transfer_total
#print axioms Formal.QuotaPool.transfer_keeps_global
#print axioms Formal.QuotaPool.transfer_preserves

-- Executable anchors: two domains, per-domain limit 10, global limit 12.
def start : Formal.QuotaPool.Pool :=
  { used := [0, 0], limit := 10, globalUsed := 0, globalLimit := 12 }

#eval Formal.QuotaPool.admit start 0 3
#eval Formal.QuotaPool.admit start 0 11
#eval Formal.QuotaPool.admit
  { start with used := [2, 9], globalUsed := 11 } 1 2
#eval Formal.QuotaPool.release
  { start with used := [4, 1], globalUsed := 5 } 0 4
#eval Formal.QuotaPool.release
  { start with used := [4, 1], globalUsed := 5 } 0 6
#eval Formal.QuotaPool.admit start 2 1

#eval Formal.QuotaPool.transfer
  { start with used := [4, 1], globalUsed := 5 } 0 1 3
#eval Formal.QuotaPool.transfer
  { start with used := [4, 9], globalUsed := 13 } 0 1 2
#eval Formal.QuotaPool.transfer
  { start with used := [4, 1], globalUsed := 5 } 0 0 1
#eval Formal.QuotaPool.transfer
  { start with used := [4, 1], globalUsed := 5 } 0 1 5
