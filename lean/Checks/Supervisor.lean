import Formal.Supervisor

/-! Axiom audit and executable anchors for `Formal.Supervisor`.

    The model mirrors `prima-runtime/src/recovery/supervisor.rs`: deadline,
    restart budget, epoch exhaustion, exponential backoff.  Every named
    theorem is audited; all dependencies must be `propext`/`Quot.sound` or
    none.  The `#eval` anchors reproduce the host unit tests. -/

open Formal.Supervisor

#print axioms Formal.Supervisor.Policy.new_cap
#print axioms Formal.Supervisor.delayOf_le_max
#print axioms Formal.Supervisor.delayOf_ge_base
#print axioms Formal.Supervisor.delayOf_nondec
#print axioms Formal.Supervisor.delayOf_zero
#print axioms Formal.Supervisor.delayOf_shift
#print axioms Formal.Supervisor.onSuccess_runningEpoch
#print axioms Formal.Supervisor.onSuccess_restarts
#print axioms Formal.Supervisor.onSuccess_firstFailure
#print axioms Formal.Supervisor.onSuccess_policy
#print axioms Formal.Supervisor.firstSet_firstFailure
#print axioms Formal.Supervisor.onFailure_policy
#print axioms Formal.Supervisor.onFailure_firstFailure
#print axioms Formal.Supervisor.onFailure_deadline
#print axioms Formal.Supervisor.onFailure_restartsExhausted
#print axioms Formal.Supervisor.onFailure_epochExhausted
#print axioms Formal.Supervisor.onFailure_restart
#print axioms Formal.Supervisor.onFailure_restart_state
#print axioms Formal.Supervisor.onFailure_giveUp_state
#print axioms Formal.Supervisor.onFailure_restart_restarts
#print axioms Formal.Supervisor.onFailure_giveUp_restarts
#print axioms Formal.Supervisor.onFailure_exhaustive
#print axioms Formal.Supervisor.onFailure_epoch_ge
#print axioms Formal.Supervisor.onFailure_epoch_gt_of_restart
#print axioms Formal.Supervisor.onFailure_epoch_le_max
#print axioms Formal.Supervisor.onFailure_restarts_le
#print axioms Formal.Supervisor.onFailure_restart_delay_bounds
#print axioms Formal.Supervisor.onFailure_restart_epoch_bounds
#print axioms Formal.Supervisor.onFailure_giveUp_when_restarts_spent
#print axioms Formal.Supervisor.onFailure_giveUp_when_epoch_exhausted
#print axioms Formal.Supervisor.onSuccess_next_restart
#print axioms Formal.Supervisor.onSuccess_clears_streak
#print axioms Formal.Supervisor.runFailures_restarts_le
#print axioms Formal.Supervisor.runFailures_epoch_le
#print axioms Formal.Supervisor.runFailures_epoch_ge
#print axioms Formal.Supervisor.runFailures_budget

-- Backoff doubles, caps at max_delay and gives up after the budget.
def policyBackoff : Policy := Policy.new 3 10 25 10000
def supBackoff : Supervisor := Supervisor.new policyBackoff 1
#eval (supBackoff.onFailure 0).1
#eval (supBackoff.onFailure 0).2.runningEpoch
#eval (supBackoff.onFailure 0).2.restarts
#eval ((supBackoff.onFailure 0).2.onFailure 1).1
#eval (((supBackoff.onFailure 0).2.onFailure 1).2.onFailure 2).1
#eval ((((supBackoff.onFailure 0).2.onFailure 1).2.onFailure 2).2.onFailure 3).1
#eval (((((supBackoff.onFailure 0).2.onFailure 1).2.onFailure 2).2.onFailure 3).2.runningEpoch)
#eval (List.range 6).map (fun r => delayOf policyBackoff r)

-- The total deadline is measured from the first failure in the streak.
def policyDeadline : Policy := Policy.new 100 10 20 100
def supDeadline : Supervisor := Supervisor.new policyDeadline 1
#eval (supDeadline.onFailure 0).1
#eval ((supDeadline.onFailure 0).2.onFailure 40).1
#eval (((supDeadline.onFailure 0).2.onFailure 40).2.onFailure 100).1

-- A successful start resets the streak and the backoff.
def policyReset : Policy := Policy.new 2 10 100 1000
def supReset : Supervisor := Supervisor.new policyReset 1
#eval (supReset.onFailure 0).1
#eval (((supReset.onFailure 0).2.onSuccess 2).onFailure 500).1

-- Epoch exhaustion fails closed without wrapping.
def policyEpoch : Policy := Policy.new 10 1 1 10000
def supEpoch : Supervisor := Supervisor.new policyEpoch u32Max
#eval (supEpoch.onFailure 0).1

-- A bounded failure run performs at most max_restarts restarts.
#eval countRestarts (runFailures (Supervisor.new policyBackoff 1) [0, 1, 2, 3, 4, 5]).2
#eval (runFailures (Supervisor.new policyBackoff 1) [0, 1, 2, 3, 4, 5]).1.runningEpoch
