import Formal.Quota

-- Audit the dependencies of every general quota theorem.
#print axioms Formal.Quota.empty_wellformed
#print axioms Formal.Quota.admitA_success
#print axioms Formal.Quota.admitA_preserves
#print axioms Formal.Quota.admitB_preserves
#print axioms Formal.Quota.releaseA_success
#print axioms Formal.Quota.releaseA_preserves
#print axioms Formal.Quota.releaseB_preserves
#print axioms Formal.Quota.transfer_success
#print axioms Formal.Quota.transfer_conserves
#print axioms Formal.Quota.transfer_preserves
#print axioms Formal.Quota.only_admit_grows_global
#print axioms Formal.Quota.release_does_not_create
#print axioms Formal.Quota.transfer_keeps_global

-- Executable anchors: limits 10/10, global 12.
#eval Formal.Quota.admitA (Formal.Quota.empty 10 10 12) 3
#eval Formal.Quota.admitA (Formal.Quota.empty 10 10 12) 11
#eval Formal.Quota.admitB (Formal.Quota.empty 10 10 12) 5
#eval Formal.Quota.transfer
  { usedA := 4, limitA := 10, usedB := 1, limitB := 10, globalUsed := 5, globalLimit := 12 } 3
#eval Formal.Quota.transfer
  { usedA := 2, limitA := 10, usedB := 9, limitB := 10, globalUsed := 11, globalLimit := 12 } 2
#eval Formal.Quota.releaseA
  { usedA := 4, limitA := 10, usedB := 1, limitB := 10, globalUsed := 5, globalLimit := 12 } 4
#eval Formal.Quota.releaseA
  { usedA := 4, limitA := 10, usedB := 1, limitB := 10, globalUsed := 5, globalLimit := 12 } 6
