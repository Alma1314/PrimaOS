import Lean

/-! Multi-domain quota accounting for DG-3.

    `used` lists one charged amount per capability space; `limit` is the
    per-domain cap, and `globalUsed` is kept equal to `total used`. Admission
    and release update one domain and the global counter in lockstep. Unlike
    `Formal.Quota` this model covers any number of domains; it does not model
    ownership transfer, concurrency, or the concrete kernel counters. -/

namespace Formal
namespace QuotaPool

def total : List Nat → Nat
  | [] => 0
  | x :: xs => x + total xs

def getAt : List Nat → Nat → Option Nat
  | [], _ => none
  | x :: _, 0 => some x
  | _ :: xs, i + 1 => getAt xs i

def setAt : List Nat → Nat → Nat → Option (List Nat)
  | [], _, _ => none
  | _ :: xs, 0, v => some (v :: xs)
  | x :: xs, i + 1, v => (setAt xs i v).map (fun ys => x :: ys)

/-- Every domain usage is within the per-domain limit. -/
def allLe : List Nat → Nat → Prop
  | [], _ => True
  | x :: xs, lim => x ≤ lim ∧ allLe xs lim

theorem getAt_le_total (l : List Nat) (i old : Nat) (h : getAt l i = some old) :
    old ≤ total l := by
  induction l generalizing i with
  | nil => simp [getAt] at h
  | cons x xs ih =>
    cases i with
    | zero =>
      simp [getAt] at h
      cases h
      simp [total]
    | succ i =>
      simp [getAt] at h
      have hle := ih i h
      simp [total]
      omega

theorem getAt_allLe (l : List Nat) (i old lim : Nat) (h : getAt l i = some old)
    (hall : allLe l lim) : old ≤ lim := by
  induction l generalizing i with
  | nil => simp [getAt] at h
  | cons x xs ih =>
    cases i with
    | zero =>
      simp [getAt] at h
      cases h
      simp [allLe] at hall
      exact hall.1
    | succ i =>
      simp [getAt] at h
      simp [allLe] at hall
      exact ih i h hall.2

theorem total_setAt (l : List Nat) (i v old : Nat) (l' : List Nat)
    (hget : getAt l i = some old) (hset : setAt l i v = some l') :
    total l' = total l - old + v := by
  induction l generalizing i old l' with
  | nil => simp [getAt] at hget
  | cons x xs ih =>
    cases i with
    | zero =>
      simp [getAt] at hget
      cases hget
      simp [setAt] at hset
      cases hset
      simp [total]
      omega
    | succ i =>
      simp [getAt] at hget
      simp [setAt] at hset
      cases hset2 : setAt xs i v with
      | none => simp [hset2] at hset
      | some ys =>
        simp [hset2] at hset
        cases hset
        have hsum := ih i old ys hget hset2
        have hold := getAt_le_total xs i old hget
        simp [total] at hsum ⊢
        omega

theorem allLe_setAt (l : List Nat) (i v lim : Nat) (l' : List Nat)
    (hall : allLe l lim) (hv : v ≤ lim) (hset : setAt l i v = some l') :
    allLe l' lim := by
  induction l generalizing i l' with
  | nil => simp [setAt] at hset
  | cons x xs ih =>
    cases i with
    | zero =>
      simp [setAt] at hset
      cases hset
      simp [allLe] at hall ⊢
      exact ⟨hv, hall.2⟩
    | succ i =>
      simp [setAt] at hset
      cases hset2 : setAt xs i v with
      | none => simp [hset2] at hset
      | some ys =>
        simp [hset2] at hset
        cases hset
        simp [allLe] at hall ⊢
        exact ⟨hall.1, ih i ys hall.2 hset2⟩

theorem getAt_setAt_other (l : List Nat) (i j v old : Nat) (l' : List Nat)
    (hne : i ≠ j) (hget : getAt l j = some old)
    (hset : setAt l i v = some l') : getAt l' j = some old := by
  induction l generalizing i j l' with
  | nil => simp [setAt] at hset
  | cons x xs ih =>
    cases i with
    | zero =>
      cases j with
      | zero => exact absurd rfl hne
      | succ j =>
        simp [setAt] at hset
        cases hset
        simp [getAt] at hget ⊢
        exact hget
    | succ i =>
      cases j with
      | zero =>
        simp [getAt] at hget
        cases hget
        simp [setAt] at hset
        cases hset2 : setAt xs i v with
        | none => simp [hset2] at hset
        | some ys =>
          simp [hset2] at hset
          cases hset
          simp [getAt]
      | succ j =>
        simp [getAt] at hget
        simp [setAt] at hset
        cases hset2 : setAt xs i v with
        | none => simp [hset2] at hset
        | some ys =>
          simp [hset2] at hset
          cases hset
          simp [getAt]
          have hne' : i ≠ j := by omega
          exact ih i j ys hne' hget hset2

structure Pool where
  used : List Nat
  limit : Nat
  globalUsed : Nat
  globalLimit : Nat
deriving Repr, DecidableEq

def WellFormed (p : Pool) : Prop :=
  allLe p.used p.limit ∧ p.globalUsed ≤ p.globalLimit ∧
    p.globalUsed = total p.used

def empty (limit globalLimit : Nat) : Pool :=
  { used := [], limit, globalUsed := 0, globalLimit }

theorem empty_wellformed (limit globalLimit : Nat) :
    WellFormed (empty limit globalLimit) := by
  simp [WellFormed, empty, allLe, total]

def admit (p : Pool) (i n : Nat) : Option Pool :=
  (getAt p.used i).bind fun old =>
    if old + n ≤ p.limit ∧ p.globalUsed + n ≤ p.globalLimit then
      (setAt p.used i (old + n)).map fun used =>
        { p with used := used, globalUsed := p.globalUsed + n }
    else
      none

def release (p : Pool) (i n : Nat) : Option Pool :=
  (getAt p.used i).bind fun old =>
    if n ≤ old ∧ n ≤ p.globalUsed then
      (setAt p.used i (old - n)).map fun used =>
        { p with used := used, globalUsed := p.globalUsed - n }
    else
      none

/-- Move charged units between two distinct domains; the global total is unchanged. -/
def transfer (p : Pool) (i j n : Nat) : Option Pool :=
  (getAt p.used i).bind fun src =>
    (getAt p.used j).bind fun dst =>
      if i ≠ j ∧ n ≤ src ∧ dst + n ≤ p.limit then
        (setAt p.used i (src - n)).bind fun used1 =>
          (setAt used1 j (dst + n)).map fun used2 =>
            { p with used := used2 }
      else
        none

theorem admit_total (p p' : Pool) (i n : Nat) (h : admit p i n = some p') :
    total p'.used = total p.used + n := by
  unfold admit at h
  cases hget : getAt p.used i with
  | none => simp [hget] at h
  | some old =>
    simp [hget] at h
    by_cases hc : old + n ≤ p.limit ∧ p.globalUsed + n ≤ p.globalLimit
    · simp [hc] at h
      cases hset : setAt p.used i (old + n) with
      | none => simp [hset] at h
      | some used =>
        simp [hset] at h
        cases h
        have hsum := total_setAt p.used i (old + n) old used hget hset
        have hold := getAt_le_total p.used i old hget
        change total used = total p.used + n
        omega
    · simp [hc] at h

theorem admit_preserves (p p' : Pool) (i n : Nat) (hwf : WellFormed p)
    (h : admit p i n = some p') : WellFormed p' := by
  unfold admit at h
  cases hget : getAt p.used i with
  | none => simp [hget] at h
  | some old =>
    simp [hget] at h
    by_cases hc : old + n ≤ p.limit ∧ p.globalUsed + n ≤ p.globalLimit
    · simp [hc] at h
      cases hset : setAt p.used i (old + n) with
      | none => simp [hset] at h
      | some used =>
        simp [hset] at h
        cases h
        obtain ⟨hall, hglobal, htotal⟩ := hwf
        obtain ⟨hc1, hc2⟩ := hc
        refine ⟨allLe_setAt p.used i (old + n) p.limit used hall
          (by have := getAt_allLe p.used i old p.limit hget hall; omega) hset,
          ?_, ?_⟩
        · change p.globalUsed + n ≤ p.globalLimit
          omega
        · have hsum := total_setAt p.used i (old + n) old used hget hset
          have hold := getAt_le_total p.used i old hget
          change p.globalUsed + n = total used
          omega
    · simp [hc] at h

theorem release_total (p p' : Pool) (i n : Nat) (h : release p i n = some p') :
    total p'.used = total p.used - n := by
  unfold release at h
  cases hget : getAt p.used i with
  | none => simp [hget] at h
  | some old =>
    simp [hget] at h
    by_cases hc : n ≤ old ∧ n ≤ p.globalUsed
    · simp [hc] at h
      cases hset : setAt p.used i (old - n) with
      | none => simp [hset] at h
      | some used =>
        simp [hset] at h
        cases h
        obtain ⟨hc1, _⟩ := hc
        have hsum := total_setAt p.used i (old - n) old used hget hset
        have hold := getAt_le_total p.used i old hget
        change total used = total p.used - n
        omega
    · simp [hc] at h

theorem release_preserves (p p' : Pool) (i n : Nat) (hwf : WellFormed p)
    (h : release p i n = some p') : WellFormed p' := by
  unfold release at h
  cases hget : getAt p.used i with
  | none => simp [hget] at h
  | some old =>
    simp [hget] at h
    by_cases hc : n ≤ old ∧ n ≤ p.globalUsed
    · simp [hc] at h
      cases hset : setAt p.used i (old - n) with
      | none => simp [hset] at h
      | some used =>
        simp [hset] at h
        cases h
        obtain ⟨hall, hglobal, htotal⟩ := hwf
        obtain ⟨hc1, hc2⟩ := hc
        refine ⟨allLe_setAt p.used i (old - n) p.limit used hall
          (by have := getAt_allLe p.used i old p.limit hget hall; omega) hset,
          ?_, ?_⟩
        · change p.globalUsed - n ≤ p.globalLimit
          omega
        · have hsum := total_setAt p.used i (old - n) old used hget hset
          have hold := getAt_le_total p.used i old hget
          change p.globalUsed - n = total used
          omega
    · simp [hc] at h

theorem only_admit_grows_global (p p' : Pool) (i n : Nat) (hn : 0 < n)
    (h : admit p i n = some p') : p.globalUsed < p'.globalUsed := by
  unfold admit at h
  cases hget : getAt p.used i with
  | none => simp [hget] at h
  | some old =>
    simp [hget] at h
    by_cases hc : old + n ≤ p.limit ∧ p.globalUsed + n ≤ p.globalLimit
    · simp [hc] at h
      cases hset : setAt p.used i (old + n) with
      | none => simp [hset] at h
      | some used =>
        simp [hset] at h
        cases h
        change p.globalUsed < p.globalUsed + n
        omega
    · simp [hc] at h

theorem release_does_not_create (p p' : Pool) (i n : Nat)
    (h : release p i n = some p') : p'.globalUsed ≤ p.globalUsed := by
  unfold release at h
  cases hget : getAt p.used i with
  | none => simp [hget] at h
  | some old =>
    simp [hget] at h
    by_cases hc : n ≤ old ∧ n ≤ p.globalUsed
    · simp [hc] at h
      cases hset : setAt p.used i (old - n) with
      | none => simp [hset] at h
      | some used =>
        simp [hset] at h
        cases h
        change p.globalUsed - n ≤ p.globalUsed
        omega
    · simp [hc] at h

theorem transfer_success (p p' : Pool) (i j n : Nat) (h : transfer p i j n = some p') :
    p'.globalUsed = p.globalUsed ∧ total p'.used = total p.used := by
  unfold transfer at h
  cases hgeti : getAt p.used i with
  | none => simp [hgeti] at h
  | some src =>
    simp [hgeti] at h
    cases hgetj : getAt p.used j with
    | none => simp [hgetj] at h
    | some dst =>
      simp [hgetj] at h
      by_cases hc : i ≠ j ∧ n ≤ src ∧ dst + n ≤ p.limit
      · simp [hc] at h
        cases hset1 : setAt p.used i (src - n) with
        | none => simp [hset1] at h
        | some used1 =>
          simp [hset1] at h
          cases hset2 : setAt used1 j (dst + n) with
          | none => simp [hset2] at h
          | some used2 =>
            simp [hset2] at h
            cases h
            obtain ⟨hne, hn, _⟩ := hc
            have hother := getAt_setAt_other p.used i j (src - n) dst used1 hne hgetj hset1
            have hsum1 := total_setAt p.used i (src - n) src used1 hgeti hset1
            have hsum2 := total_setAt used1 j (dst + n) dst used2 hother hset2
            have hsrc := getAt_le_total p.used i src hgeti
            have hdst := getAt_le_total used1 j dst hother
            constructor
            · rfl
            · change total used2 = total p.used
              omega
      · simp [hc] at h

theorem transfer_total (p p' : Pool) (i j n : Nat)
    (h : transfer p i j n = some p') : total p'.used = total p.used :=
  (transfer_success p p' i j n h).2

theorem transfer_keeps_global (p p' : Pool) (i j n : Nat)
    (h : transfer p i j n = some p') : p'.globalUsed = p.globalUsed :=
  (transfer_success p p' i j n h).1

theorem transfer_preserves (p p' : Pool) (i j n : Nat) (hwf : WellFormed p)
    (h : transfer p i j n = some p') : WellFormed p' := by
  unfold transfer at h
  cases hgeti : getAt p.used i with
  | none => simp [hgeti] at h
  | some src =>
    simp [hgeti] at h
    cases hgetj : getAt p.used j with
    | none => simp [hgetj] at h
    | some dst =>
      simp [hgetj] at h
      by_cases hc : i ≠ j ∧ n ≤ src ∧ dst + n ≤ p.limit
      · simp [hc] at h
        cases hset1 : setAt p.used i (src - n) with
        | none => simp [hset1] at h
        | some used1 =>
          simp [hset1] at h
          cases hset2 : setAt used1 j (dst + n) with
          | none => simp [hset2] at h
          | some used2 =>
            simp [hset2] at h
            cases h
            obtain ⟨hall, hglobal, htotal⟩ := hwf
            obtain ⟨hne, hn, hroom⟩ := hc
            have hall1 := allLe_setAt p.used i (src - n) p.limit used1 hall
              (by have := getAt_allLe p.used i src p.limit hgeti hall; omega) hset1
            have hall2 := allLe_setAt used1 j (dst + n) p.limit used2 hall1
              (by omega) hset2
            have hother := getAt_setAt_other p.used i j (src - n) dst used1 hne hgetj hset1
            have hsum1 := total_setAt p.used i (src - n) src used1 hgeti hset1
            have hsum2 := total_setAt used1 j (dst + n) dst used2 hother hset2
            have hsrc := getAt_le_total p.used i src hgeti
            have hdst := getAt_le_total used1 j dst hother
            refine ⟨hall2, ?_, ?_⟩
            · change p.globalUsed ≤ p.globalLimit
              exact hglobal
            · change p.globalUsed = total used2
              omega
      · simp [hc] at h

end QuotaPool
end Formal
