import Formal.RecoveryUnknown

-- Audit every general unknown-state theorem.
#print axioms Formal.RecoveryUnknown.lookup_cons_same
#print axioms Formal.RecoveryUnknown.lookup_cons_other
#print axioms Formal.RecoveryUnknown.mark_unknown_success
#print axioms Formal.RecoveryUnknown.settle_success
#print axioms Formal.RecoveryUnknown.settle_pending_none
#print axioms Formal.RecoveryUnknown.query_absent
#print axioms Formal.RecoveryUnknown.query_pending
#print axioms Formal.RecoveryUnknown.query_unknown
#print axioms Formal.RecoveryUnknown.query_done
#print axioms Formal.RecoveryUnknown.query_after_mark
#print axioms Formal.RecoveryUnknown.query_after_settle

-- Executable anchors.
def empty : Formal.RecoveryUnknown.Table := []
def pending1 : Formal.RecoveryUnknown.Table := [(1, Formal.RecoveryUnknown.Entry.pending)]
def unknown1 : Formal.RecoveryUnknown.Table := [(1, Formal.RecoveryUnknown.Entry.unknown)]
def done1 : Formal.RecoveryUnknown.Table := [(1, Formal.RecoveryUnknown.Entry.done 7)]

#eval Formal.RecoveryUnknown.markUnknown pending1 1
#eval Formal.RecoveryUnknown.markUnknown done1 1
#eval Formal.RecoveryUnknown.settle unknown1 1 5
#eval Formal.RecoveryUnknown.settle pending1 1 5
#eval Formal.RecoveryUnknown.query empty 1
#eval Formal.RecoveryUnknown.query pending1 1
#eval Formal.RecoveryUnknown.query unknown1 1
#eval Formal.RecoveryUnknown.query done1 1
