import Lean

/-! Minimal reference model for DG-3 quota accounting.

    The kernel charges several resources per capability space and against
    global caps. This model keeps two domains and one shared global counter so
    that admission, release and ownership transfer can be proved without a
    finite-domain library. It abstracts the concrete resources (tasks,
    capability slots, mapped pages, queue slots, OFDs, page-table frames) into
    the same counter shape.

    Not modelled: more than two domains, concurrent admission, CPU/device/
    disk/network metering, audit append-only semantics, and the mapping from
    these counters to the kernel tables. -/

namespace Formal
namespace Quota

structure Quota where
  usedA : Nat
  limitA : Nat
  usedB : Nat
  limitB : Nat
  globalUsed : Nat
  globalLimit : Nat
deriving Repr, DecidableEq

def WellFormed (q : Quota) : Prop :=
  q.usedA ≤ q.limitA ∧ q.usedB ≤ q.limitB ∧ q.globalUsed ≤ q.globalLimit

def empty (limitA limitB globalLimit : Nat) : Quota :=
  { usedA := 0, limitA, usedB := 0, limitB, globalUsed := 0, globalLimit }

theorem empty_wellformed (limitA limitB globalLimit : Nat) :
    WellFormed (empty limitA limitB globalLimit) := by
  simp [WellFormed, empty]

def admitA (q : Quota) (n : Nat) : Option Quota :=
  if q.usedA + n ≤ q.limitA ∧ q.globalUsed + n ≤ q.globalLimit then
    some { q with usedA := q.usedA + n, globalUsed := q.globalUsed + n }
  else
    none

def admitB (q : Quota) (n : Nat) : Option Quota :=
  if q.usedB + n ≤ q.limitB ∧ q.globalUsed + n ≤ q.globalLimit then
    some { q with usedB := q.usedB + n, globalUsed := q.globalUsed + n }
  else
    none

def releaseA (q : Quota) (n : Nat) : Option Quota :=
  if n ≤ q.usedA ∧ n ≤ q.globalUsed then
    some { q with usedA := q.usedA - n, globalUsed := q.globalUsed - n }
  else
    none

def releaseB (q : Quota) (n : Nat) : Option Quota :=
  if n ≤ q.usedB ∧ n ≤ q.globalUsed then
    some { q with usedB := q.usedB - n, globalUsed := q.globalUsed - n }
  else
    none

/-- Move charged units between domains without changing the global total. -/
def transfer (q : Quota) (n : Nat) : Option Quota :=
  if n ≤ q.usedA ∧ q.usedB + n ≤ q.limitB then
    some { q with usedA := q.usedA - n, usedB := q.usedB + n }
  else
    none

theorem admitA_success (q q' : Quota) (n : Nat) (h : admitA q n = some q') :
    q'.usedA = q.usedA + n ∧ q'.usedB = q.usedB ∧
      q'.globalUsed = q.globalUsed + n := by
  unfold admitA at h
  by_cases hc : q.usedA + n ≤ q.limitA ∧ q.globalUsed + n ≤ q.globalLimit
  · rw [ite_eq_left hc] at h
    cases h
    exact ⟨rfl, rfl, rfl⟩
  · rw [ite_eq_right hc] at h
    contradiction

theorem admitA_preserves (q q' : Quota) (n : Nat) (hwf : WellFormed q)
    (h : admitA q n = some q') : WellFormed q' := by
  unfold admitA at h
  by_cases hc : q.usedA + n ≤ q.limitA ∧ q.globalUsed + n ≤ q.globalLimit
  · rw [ite_eq_left hc] at h
    cases h
    obtain ⟨ha, hb, hg⟩ := hwf
    obtain ⟨hc1, hc2⟩ := hc
    change q.usedA + n ≤ q.limitA ∧ q.usedB ≤ q.limitB ∧
      q.globalUsed + n ≤ q.globalLimit
    omega
  · rw [ite_eq_right hc] at h
    contradiction

theorem admitB_preserves (q q' : Quota) (n : Nat) (hwf : WellFormed q)
    (h : admitB q n = some q') : WellFormed q' := by
  unfold admitB at h
  by_cases hc : q.usedB + n ≤ q.limitB ∧ q.globalUsed + n ≤ q.globalLimit
  · rw [ite_eq_left hc] at h
    cases h
    obtain ⟨ha, hb, hg⟩ := hwf
    obtain ⟨hc1, hc2⟩ := hc
    change q.usedA ≤ q.limitA ∧ q.usedB + n ≤ q.limitB ∧
      q.globalUsed + n ≤ q.globalLimit
    omega
  · rw [ite_eq_right hc] at h
    contradiction

theorem releaseA_success (q q' : Quota) (n : Nat) (h : releaseA q n = some q') :
    q'.usedA = q.usedA - n ∧ q'.usedB = q.usedB ∧
      q'.globalUsed = q.globalUsed - n := by
  unfold releaseA at h
  by_cases hc : n ≤ q.usedA ∧ n ≤ q.globalUsed
  · rw [ite_eq_left hc] at h
    cases h
    exact ⟨rfl, rfl, rfl⟩
  · rw [ite_eq_right hc] at h
    contradiction

theorem releaseA_preserves (q q' : Quota) (n : Nat) (hwf : WellFormed q)
    (h : releaseA q n = some q') : WellFormed q' := by
  unfold releaseA at h
  by_cases hc : n ≤ q.usedA ∧ n ≤ q.globalUsed
  · rw [ite_eq_left hc] at h
    cases h
    obtain ⟨ha, hb, hg⟩ := hwf
    obtain ⟨hc1, hc2⟩ := hc
    change q.usedA - n ≤ q.limitA ∧ q.usedB ≤ q.limitB ∧
      q.globalUsed - n ≤ q.globalLimit
    omega
  · rw [ite_eq_right hc] at h
    contradiction

theorem releaseB_preserves (q q' : Quota) (n : Nat) (hwf : WellFormed q)
    (h : releaseB q n = some q') : WellFormed q' := by
  unfold releaseB at h
  by_cases hc : n ≤ q.usedB ∧ n ≤ q.globalUsed
  · rw [ite_eq_left hc] at h
    cases h
    obtain ⟨ha, hb, hg⟩ := hwf
    obtain ⟨hc1, hc2⟩ := hc
    change q.usedA ≤ q.limitA ∧ q.usedB - n ≤ q.limitB ∧
      q.globalUsed - n ≤ q.globalLimit
    omega
  · rw [ite_eq_right hc] at h
    contradiction

theorem transfer_success (q q' : Quota) (n : Nat) (h : transfer q n = some q') :
    q'.usedA = q.usedA - n ∧ q'.usedB = q.usedB + n ∧
      q'.globalUsed = q.globalUsed := by
  unfold transfer at h
  by_cases hc : n ≤ q.usedA ∧ q.usedB + n ≤ q.limitB
  · rw [ite_eq_left hc] at h
    cases h
    exact ⟨rfl, rfl, rfl⟩
  · rw [ite_eq_right hc] at h
    contradiction

theorem transfer_conserves (q q' : Quota) (n : Nat)
    (h : transfer q n = some q') :
    q'.usedA + q'.usedB = q.usedA + q.usedB := by
  obtain ⟨ha, hb, _⟩ := transfer_success q q' n h
  unfold transfer at h
  by_cases hc : n ≤ q.usedA ∧ q.usedB + n ≤ q.limitB
  · obtain ⟨hc1, _⟩ := hc
    omega
  · rw [ite_eq_right hc] at h
    contradiction

theorem transfer_preserves (q q' : Quota) (n : Nat) (hwf : WellFormed q)
    (h : transfer q n = some q') : WellFormed q' := by
  unfold transfer at h
  by_cases hc : n ≤ q.usedA ∧ q.usedB + n ≤ q.limitB
  · rw [ite_eq_left hc] at h
    cases h
    obtain ⟨ha, hb, hg⟩ := hwf
    obtain ⟨hc1, hc2⟩ := hc
    change q.usedA - n ≤ q.limitA ∧ q.usedB + n ≤ q.limitB ∧
      q.globalUsed ≤ q.globalLimit
    omega
  · rw [ite_eq_right hc] at h
    contradiction

/-- A successful non-empty admission is the only operation that grows the global total. -/
theorem only_admit_grows_global (q q' : Quota) (n : Nat) (hn : 0 < n)
    (h : admitA q n = some q') : q.globalUsed < q'.globalUsed := by
  obtain ⟨_, _, hg⟩ := admitA_success q q' n h
  omega

theorem release_does_not_create (q q' : Quota) (n : Nat)
    (h : releaseA q n = some q') : q'.globalUsed ≤ q.globalUsed := by
  obtain ⟨_, _, hg⟩ := releaseA_success q q' n h
  omega

theorem transfer_keeps_global (q q' : Quota) (n : Nat)
    (h : transfer q n = some q') : q'.globalUsed = q.globalUsed := by
  exact (transfer_success q q' n h).2.2

end Quota
end Formal
