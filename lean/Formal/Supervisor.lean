/-! Reference model for the DG-5 supervisor restart budget.

    `prima-runtime/src/recovery/supervisor.rs` keeps a pure restart policy:
    consecutive failures are retried with exponential backoff capped at
    `max_delay_ms`, at most `max_restarts` times, within a total deadline from
    the first failure of the streak, and with a `u32` epoch that never wraps.
    This module models that state machine as an executable function and proves
    the budget, deadline, epoch and monotonicity properties.  It says nothing
    about creating tasks, owning segments or the kernel. -/

namespace Formal
namespace Supervisor

/-- Largest `u32`; host epochs and the shift cap live below it. -/
def u32Max : Nat := 2 ^ 32 - 1

/-- Host clamps the exponential shift at 31 before shifting a `u32`. -/
def shiftCap : Nat := 31

/-- Restart policy.  `cap` is the host constructor's normalization
    (`max_delay_ms` is raised to at least `base_delay_ms`). -/
structure Policy where
  maxRestarts : Nat
  baseDelay : Nat
  maxDelay : Nat
  deadlineMs : Nat
  cap : baseDelay ≤ maxDelay

/-- `RestartPolicy::new`: a lower `max_delay_ms` is raised to the base delay. -/
def Policy.new (maxRestarts baseDelay maxDelay deadlineMs : Nat) : Policy :=
  if h : baseDelay ≤ maxDelay then
    ⟨maxRestarts, baseDelay, maxDelay, deadlineMs, h⟩
  else
    ⟨maxRestarts, baseDelay, baseDelay, deadlineMs, Nat.le_refl _⟩

theorem Policy.new_cap (maxRestarts baseDelay maxDelay deadlineMs : Nat) :
    (Policy.new maxRestarts baseDelay maxDelay deadlineMs).baseDelay ≤
      (Policy.new maxRestarts baseDelay maxDelay deadlineMs).maxDelay :=
  (Policy.new maxRestarts baseDelay maxDelay deadlineMs).cap

/-- `Supervisor::on_failure`'s backoff: `min(base * 2^min(restarts, 31), max)`. -/
def delayOf (p : Policy) (restarts : Nat) : Nat :=
  min (p.baseDelay * 2 ^ min restarts shiftCap) p.maxDelay

theorem delayOf_le_max (p : Policy) (restarts : Nat) :
    delayOf p restarts ≤ p.maxDelay :=
  Nat.min_le_right _ _

theorem delayOf_ge_base (p : Policy) (restarts : Nat) :
    p.baseDelay ≤ delayOf p restarts := by
  unfold delayOf
  exact Nat.le_min.mpr ⟨
    Nat.le_mul_of_pos_right p.baseDelay (Nat.pow_pos (by decide)),
    p.cap⟩

theorem delayOf_nondec (p : Policy) (r r' : Nat) (h : r ≤ r') :
    delayOf p r ≤ delayOf p r' := by
  unfold delayOf
  have hmin : min r shiftCap ≤ min r' shiftCap :=
    Nat.le_min.mpr ⟨Nat.le_trans (Nat.min_le_left _ _) h, Nat.min_le_right _ _⟩
  have hpow : 2 ^ min r shiftCap ≤ 2 ^ min r' shiftCap :=
    Nat.pow_le_pow_right (by decide) hmin
  have hmul : p.baseDelay * 2 ^ min r shiftCap ≤
      p.baseDelay * 2 ^ min r' shiftCap :=
    Nat.mul_le_mul_left _ hpow
  exact Nat.le_min.mpr ⟨Nat.le_trans (Nat.min_le_left _ _) hmul,
    Nat.min_le_right _ _⟩

theorem delayOf_zero (p : Policy) : delayOf p 0 = p.baseDelay := by
  unfold delayOf
  rw [show min 0 shiftCap = 0 from Nat.min_eq_left (Nat.zero_le _)]
  rw [Nat.pow_zero, Nat.mul_one, Nat.min_eq_left p.cap]

theorem delayOf_shift (p : Policy) (r : Nat) (h : shiftCap ≤ r) :
    delayOf p r = min (p.baseDelay * 2 ^ shiftCap) p.maxDelay := by
  unfold delayOf
  rw [Nat.min_eq_right h]

/-- Why the supervisor stopped restarting. -/
inductive GiveUpReason where
  | restartsExhausted
  | deadlineExceeded
  | epochExhausted
deriving DecidableEq, Repr

/-- What `on_failure` decided. -/
inductive Decision where
  | restart (epoch delay : Nat)
  | giveUp (reason : GiveUpReason)
deriving DecidableEq, Repr

/-- Budget state: current epoch, consecutive restarts, first failure time. -/
structure Supervisor where
  policy : Policy
  runningEpoch : Nat
  restarts : Nat
  firstFailure : Option Nat

def Supervisor.new (p : Policy) (epoch : Nat) : Supervisor :=
  { policy := p, runningEpoch := epoch, restarts := 0, firstFailure := none }

def Supervisor.onSuccess (s : Supervisor) (epoch : Nat) : Supervisor :=
  { s with runningEpoch := epoch, restarts := 0, firstFailure := none }

/-- The first-failure timestamp of the streak, or `now` when the streak starts. -/
def Supervisor.firstOf (s : Supervisor) (now : Nat) : Nat :=
  s.firstFailure.getD now

/-- Store the streak's first failure (`get_or_insert`, as the host does). -/
def Supervisor.firstSet (s : Supervisor) (now : Nat) : Supervisor :=
  { s with firstFailure := some (s.firstOf now) }

/-- `Supervisor::on_failure`: deadline, then restart budget, then epoch, then a
    restart with the current backoff.  The first-failure timestamp is always
    recorded, matching the host's `get_or_insert` before the checks. -/
def Supervisor.onFailure (s : Supervisor) (now : Nat) : Decision × Supervisor :=
  if s.policy.deadlineMs ≤ now - s.firstOf now then
    (Decision.giveUp GiveUpReason.deadlineExceeded, s.firstSet now)
  else if s.policy.maxRestarts ≤ s.restarts then
    (Decision.giveUp GiveUpReason.restartsExhausted, s.firstSet now)
  else if s.runningEpoch < u32Max then
    (Decision.restart (s.runningEpoch + 1) (delayOf s.policy s.restarts),
      { s with runningEpoch := s.runningEpoch + 1, restarts := s.restarts + 1, firstFailure := some (s.firstOf now) })
  else
    (Decision.giveUp GiveUpReason.epochExhausted, s.firstSet now)

theorem onSuccess_runningEpoch (s : Supervisor) (epoch : Nat) :
    (s.onSuccess epoch).runningEpoch = epoch := rfl

theorem onSuccess_restarts (s : Supervisor) (epoch : Nat) :
    (s.onSuccess epoch).restarts = 0 := rfl

theorem onSuccess_firstFailure (s : Supervisor) (epoch : Nat) :
    (s.onSuccess epoch).firstFailure = none := rfl

theorem onSuccess_policy (s : Supervisor) (epoch : Nat) :
    (s.onSuccess epoch).policy = s.policy := rfl

theorem firstSet_firstFailure (s : Supervisor) (now : Nat) :
    (s.firstSet now).firstFailure = some (s.firstOf now) := rfl

theorem onFailure_policy (s : Supervisor) (now : Nat) :
    (s.onFailure now).2.policy = s.policy := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1, Supervisor.firstSet]
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2, Supervisor.firstSet]
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3]
      · simp [h1, h2, h3, Supervisor.firstSet]

theorem onFailure_firstFailure (s : Supervisor) (now : Nat) :
    (s.onFailure now).2.firstFailure = some (s.firstOf now) := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1, Supervisor.firstSet]
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2, Supervisor.firstSet]
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3]
      · simp [h1, h2, h3, Supervisor.firstSet]

theorem onFailure_deadline (s : Supervisor) (now : Nat)
    (h : s.policy.deadlineMs ≤ now - s.firstOf now) :
    (s.onFailure now).1 = Decision.giveUp GiveUpReason.deadlineExceeded := by
  unfold Supervisor.onFailure
  simp [h]

theorem onFailure_restartsExhausted (s : Supervisor) (now : Nat)
    (hd : ¬ s.policy.deadlineMs ≤ now - s.firstOf now)
    (h : s.policy.maxRestarts ≤ s.restarts) :
    (s.onFailure now).1 = Decision.giveUp GiveUpReason.restartsExhausted := by
  unfold Supervisor.onFailure
  simp [hd, h]

theorem onFailure_epochExhausted (s : Supervisor) (now : Nat)
    (hd : ¬ s.policy.deadlineMs ≤ now - s.firstOf now)
    (hr : s.restarts < s.policy.maxRestarts)
    (he : u32Max ≤ s.runningEpoch) :
    (s.onFailure now).1 = Decision.giveUp GiveUpReason.epochExhausted := by
  unfold Supervisor.onFailure
  have hr' : ¬ s.policy.maxRestarts ≤ s.restarts := Nat.not_le_of_lt hr
  have he' : ¬ s.runningEpoch < u32Max := Nat.not_lt.mpr he
  simp [hd, hr', he']

theorem onFailure_restart (s : Supervisor) (now : Nat)
    (hd : ¬ s.policy.deadlineMs ≤ now - s.firstOf now)
    (hr : s.restarts < s.policy.maxRestarts)
    (he : s.runningEpoch < u32Max) :
    (s.onFailure now).1 =
      Decision.restart (s.runningEpoch + 1) (delayOf s.policy s.restarts) := by
  unfold Supervisor.onFailure
  have hr' : ¬ s.policy.maxRestarts ≤ s.restarts := Nat.not_le_of_lt hr
  simp [hd, hr', he]

theorem onFailure_restart_state (s : Supervisor) (now : Nat)
    (hd : ¬ s.policy.deadlineMs ≤ now - s.firstOf now)
    (hr : s.restarts < s.policy.maxRestarts)
    (he : s.runningEpoch < u32Max) :
    (s.onFailure now).2 =
      { policy := s.policy, runningEpoch := s.runningEpoch + 1, restarts := s.restarts + 1, firstFailure := some (s.firstOf now) } := by
  unfold Supervisor.onFailure
  have hr' : ¬ s.policy.maxRestarts ≤ s.restarts := Nat.not_le_of_lt hr
  simp [hd, hr', he]

theorem onFailure_giveUp_state (s : Supervisor) (now : Nat) (r : GiveUpReason)
    (h : (s.onFailure now).1 = Decision.giveUp r) :
    (s.onFailure now).2 = s.firstSet now := by
  unfold Supervisor.onFailure at h ⊢
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1]
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2]
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3] at h
      · simp [h1, h2, h3]

theorem onFailure_restart_restarts (s : Supervisor) (now epoch delay : Nat)
    (h : (s.onFailure now).1 = Decision.restart epoch delay) :
    (s.onFailure now).2.restarts = s.restarts + 1 := by
  unfold Supervisor.onFailure at h ⊢
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1] at h
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2] at h
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3]
      · simp [h1, h2, h3] at h

theorem onFailure_giveUp_restarts (s : Supervisor) (now : Nat) (r : GiveUpReason)
    (h : (s.onFailure now).1 = Decision.giveUp r) :
    (s.onFailure now).2.restarts = s.restarts := by
  unfold Supervisor.onFailure at h ⊢
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1, Supervisor.firstSet]
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2, Supervisor.firstSet]
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3] at h
      · simp [h1, h2, h3, Supervisor.firstSet]

theorem onFailure_exhaustive (s : Supervisor) (now : Nat) :
    (∃ r, (s.onFailure now).1 = Decision.giveUp r) ∨
      (∃ e d, (s.onFailure now).1 = Decision.restart e d) := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · exact Or.inl ⟨GiveUpReason.deadlineExceeded, by simp [h1]⟩
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · exact Or.inl ⟨GiveUpReason.restartsExhausted, by simp [h1, h2]⟩
    · by_cases h3 : s.runningEpoch < u32Max
      · exact Or.inr ⟨s.runningEpoch + 1, delayOf s.policy s.restarts, by simp [h1, h2, h3]⟩
      · exact Or.inl ⟨GiveUpReason.epochExhausted, by simp [h1, h2, h3]⟩

theorem onFailure_epoch_ge (s : Supervisor) (now : Nat) :
    s.runningEpoch ≤ (s.onFailure now).2.runningEpoch := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1, Supervisor.firstSet]
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2, Supervisor.firstSet]
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3]
      · simp [h1, h2, h3, Supervisor.firstSet]

theorem onFailure_epoch_gt_of_restart (s : Supervisor) (now epoch delay : Nat)
    (h : (s.onFailure now).1 = Decision.restart epoch delay) :
    s.runningEpoch < (s.onFailure now).2.runningEpoch := by
  unfold Supervisor.onFailure at h ⊢
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1] at h
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2] at h
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3]
      · simp [h1, h2, h3] at h

theorem onFailure_epoch_le_max (s : Supervisor) (now : Nat)
    (h : s.runningEpoch ≤ u32Max) :
    (s.onFailure now).2.runningEpoch ≤ u32Max := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1, Supervisor.firstSet]
    exact h
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2, Supervisor.firstSet]
      exact h
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3]
        omega
      · simp [h1, h2, h3, Supervisor.firstSet]
        exact h

theorem onFailure_restarts_le (s : Supervisor) (now : Nat)
    (h : s.restarts ≤ s.policy.maxRestarts) :
    (s.onFailure now).2.restarts ≤ s.policy.maxRestarts := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · simp [h1, Supervisor.firstSet]
    exact h
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · simp [h1, h2, Supervisor.firstSet]
      exact h
    · by_cases h3 : s.runningEpoch < u32Max
      · simp [h1, h2, h3]
        have := Nat.lt_of_not_ge h2
        omega
      · simp [h1, h2, h3, Supervisor.firstSet]
        exact h

theorem onFailure_restart_delay_bounds (s : Supervisor) (now : Nat)
    (_hd : ¬ s.policy.deadlineMs ≤ now - s.firstOf now)
    (_hr : s.restarts < s.policy.maxRestarts)
    (_he : s.runningEpoch < u32Max) :
    s.policy.baseDelay ≤ delayOf s.policy s.restarts ∧
      delayOf s.policy s.restarts ≤ s.policy.maxDelay :=
  ⟨delayOf_ge_base _ _, delayOf_le_max _ _⟩

theorem onFailure_restart_epoch_bounds (s : Supervisor) (now : Nat)
    (_hd : ¬ s.policy.deadlineMs ≤ now - s.firstOf now)
    (_hr : s.restarts < s.policy.maxRestarts)
    (he : s.runningEpoch < u32Max) :
    s.runningEpoch < s.runningEpoch + 1 ∧ s.runningEpoch + 1 ≤ u32Max := by
  constructor <;> omega

theorem onFailure_giveUp_when_restarts_spent (s : Supervisor) (now : Nat)
    (h : s.policy.maxRestarts ≤ s.restarts) :
    ∃ r, (s.onFailure now).1 = Decision.giveUp r := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · exact ⟨GiveUpReason.deadlineExceeded, by simp [h1]⟩
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · exact ⟨GiveUpReason.restartsExhausted, by simp [h1, h2]⟩
    · by_cases h3 : s.runningEpoch < u32Max
      · exfalso
        omega
      · exact ⟨GiveUpReason.epochExhausted, by simp [h1, h2, h3]⟩

theorem onFailure_giveUp_when_epoch_exhausted (s : Supervisor) (now : Nat)
    (h : u32Max ≤ s.runningEpoch) :
    ∃ r, (s.onFailure now).1 = Decision.giveUp r := by
  unfold Supervisor.onFailure
  by_cases h1 : s.policy.deadlineMs ≤ now - s.firstOf now
  · exact ⟨GiveUpReason.deadlineExceeded, by simp [h1]⟩
  · by_cases h2 : s.policy.maxRestarts ≤ s.restarts
    · exact ⟨GiveUpReason.restartsExhausted, by simp [h1, h2]⟩
    · by_cases h3 : s.runningEpoch < u32Max
      · exfalso
        omega
      · exact ⟨GiveUpReason.epochExhausted, by simp [h1, h2, h3]⟩

theorem onSuccess_next_restart (s : Supervisor) (epoch now : Nat)
    (hd : 0 < s.policy.deadlineMs) (hm : 0 < s.policy.maxRestarts)
    (he : epoch < u32Max) :
    ((s.onSuccess epoch).onFailure now).1 =
      Decision.restart (epoch + 1) s.policy.baseDelay := by
  unfold Supervisor.onSuccess Supervisor.onFailure Supervisor.firstOf Supervisor.firstSet
  have hdead : ¬ s.policy.deadlineMs ≤ 0 := Nat.not_le_of_lt hd
  have hmax : ¬ s.policy.maxRestarts ≤ 0 := Nat.not_le_of_lt hm
  simp [hdead, hmax, he, delayOf_zero]

/-- `on_success` clears the streak's deadline and restart count. -/
theorem onSuccess_clears_streak (s : Supervisor) (epoch : Nat) :
    (s.onSuccess epoch).restarts = 0 ∧ (s.onSuccess epoch).firstFailure = none :=
  ⟨rfl, rfl⟩

/-- Run a list of failure times through the state machine, collecting the
    decisions. -/
def runFailures : Supervisor → List Nat → Supervisor × List Decision
  | s, [] => (s, [])
  | s, now :: rest =>
      let d := s.onFailure now
      let tail := runFailures d.2 rest
      (tail.1, d.1 :: tail.2)

/-- Count restarts in a decision trace. -/
def countRestarts : List Decision → Nat
  | [] => 0
  | Decision.restart _ _ :: rest => 1 + countRestarts rest
  | Decision.giveUp _ :: rest => countRestarts rest

theorem runFailures_restarts_le (s : Supervisor) (times : List Nat)
    (h : s.restarts ≤ s.policy.maxRestarts) :
    (runFailures s times).1.restarts ≤ s.policy.maxRestarts := by
  induction times generalizing s with
  | nil => exact h
  | cons now rest ih =>
      simp only [runFailures]
      have hle : (s.onFailure now).2.restarts ≤ s.policy.maxRestarts :=
        onFailure_restarts_le s now h
      have hle' : (s.onFailure now).2.restarts ≤
          (s.onFailure now).2.policy.maxRestarts := by
        rw [onFailure_policy]
        exact hle
      have hrec := ih (s.onFailure now).2 hle'
      rw [onFailure_policy] at hrec
      exact hrec

theorem runFailures_epoch_le (s : Supervisor) (times : List Nat)
    (h : s.runningEpoch ≤ u32Max) :
    (runFailures s times).1.runningEpoch ≤ u32Max := by
  induction times generalizing s with
  | nil => exact h
  | cons now rest ih =>
      simp only [runFailures]
      have hle' : (s.onFailure now).2.runningEpoch ≤ u32Max :=
        onFailure_epoch_le_max s now h
      exact ih (s.onFailure now).2 hle'

theorem runFailures_epoch_ge (s : Supervisor) (times : List Nat) :
    s.runningEpoch ≤ (runFailures s times).1.runningEpoch := by
  induction times generalizing s with
  | nil => exact Nat.le_refl _
  | cons now rest ih =>
      simp only [runFailures]
      exact Nat.le_trans (onFailure_epoch_ge s now) (ih (s.onFailure now).2)

/-- In any failure streak the number of performed restarts plus the remaining
    budget never exceeds the configured maximum: there are no infinite
    restarts. -/
theorem runFailures_budget (s : Supervisor) (times : List Nat)
    (h : s.restarts ≤ s.policy.maxRestarts) :
    s.restarts + countRestarts (runFailures s times).2 ≤ s.policy.maxRestarts := by
  induction times generalizing s with
  | nil => simpa [runFailures, countRestarts] using h
  | cons now rest ih =>
      simp only [runFailures]
      cases hd : (s.onFailure now).1 with
      | restart epoch delay =>
          have hs : (s.onFailure now).2.restarts = s.restarts + 1 :=
            onFailure_restart_restarts s now epoch delay hd
          have hle : (s.onFailure now).2.restarts ≤ s.policy.maxRestarts :=
            onFailure_restarts_le s now h
          have hle' : (s.onFailure now).2.restarts ≤
              (s.onFailure now).2.policy.maxRestarts := by
            rw [onFailure_policy]
            exact hle
          have hrec := ih (s.onFailure now).2 hle'
          rw [onFailure_policy] at hrec
          simp only [countRestarts]
          omega
      | giveUp reason =>
          have hs : (s.onFailure now).2.restarts = s.restarts :=
            onFailure_giveUp_restarts s now reason hd
          have hle : (s.onFailure now).2.restarts ≤ s.policy.maxRestarts :=
            onFailure_restarts_le s now h
          have hle' : (s.onFailure now).2.restarts ≤
              (s.onFailure now).2.policy.maxRestarts := by
            rw [onFailure_policy]
            exact hle
          have hrec := ih (s.onFailure now).2 hle'
          rw [onFailure_policy] at hrec
          simp only [countRestarts]
          omega

end Supervisor
end Formal
