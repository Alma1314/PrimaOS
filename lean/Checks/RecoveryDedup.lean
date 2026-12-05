import Formal.RecoveryDedup

-- Audit every general recovery dedup theorem.
#print axioms Formal.RecoveryDedup.lookup_cons_same
#print axioms Formal.RecoveryDedup.lookup_cons_other
#print axioms Formal.RecoveryDedup.begin_success
#print axioms Formal.RecoveryDedup.begin_twice
#print axioms Formal.RecoveryDedup.begin_other
#print axioms Formal.RecoveryDedup.complete_success
#print axioms Formal.RecoveryDedup.complete_done_none
#print axioms Formal.RecoveryDedup.complete_twice
#print axioms Formal.RecoveryDedup.complete_absent
#print axioms Formal.RecoveryDedup.lookup_complete_other
#print axioms Formal.RecoveryDedup.completed_stable_begin
#print axioms Formal.RecoveryDedup.replay_done_noop
#print axioms Formal.RecoveryDedup.complete_preserves_done
#print axioms Formal.RecoveryDedup.replay_preserves_done
#print axioms Formal.RecoveryDedup.replay_append
#print axioms Formal.RecoveryDedup.complete_of_pending
#print axioms Formal.RecoveryDedup.complete_preserves_absent
#print axioms Formal.RecoveryDedup.replay_preserves_absent
#print axioms Formal.RecoveryDedup.complete_none_after_replay
#print axioms Formal.RecoveryDedup.replay_idempotent
#print axioms Formal.RecoveryDedup.replay_after_crash
#print axioms Formal.RecoveryDedup.query_absent
#print axioms Formal.RecoveryDedup.query_pending
#print axioms Formal.RecoveryDedup.query_done
#print axioms Formal.RecoveryDedup.query_begin_new
#print axioms Formal.RecoveryDedup.query_complete_result
#print axioms Formal.RecoveryDedup.query_replay_done

-- Executable anchors.
def empty : Formal.RecoveryDedup.Table := []

def pending1 : Formal.RecoveryDedup.Table :=
  [(1, Formal.RecoveryDedup.Entry.pending)]

def done1 : Formal.RecoveryDedup.Table :=
  [(1, Formal.RecoveryDedup.Entry.done 7)]

#eval Formal.RecoveryDedup.begin empty 1
#eval Formal.RecoveryDedup.begin pending1 1
#eval Formal.RecoveryDedup.complete pending1 1 7
#eval Formal.RecoveryDedup.complete done1 1 8
#eval Formal.RecoveryDedup.complete empty 1 7
#eval Formal.RecoveryDedup.replay done1 [(1, 7)]
#eval Formal.RecoveryDedup.lookup
  (Formal.RecoveryDedup.replay done1 [(2, 9)]) 1

#eval Formal.RecoveryDedup.replay done1 [(1, 8)]
#eval Formal.RecoveryDedup.replay empty ([(1, 7)] ++ [(2, 9)])
#eval Formal.RecoveryDedup.replay
  (Formal.RecoveryDedup.replay empty [(1, 7)]) [(2, 9)]

#eval Formal.RecoveryDedup.replay
  (Formal.RecoveryDedup.replay empty [(1, 7)]) [(1, 7)]

#eval Formal.RecoveryDedup.query empty 1
#eval Formal.RecoveryDedup.query pending1 1
#eval Formal.RecoveryDedup.query done1 1
#eval Formal.RecoveryDedup.query
  (Formal.RecoveryDedup.replay done1 [(2, 9)]) 1
