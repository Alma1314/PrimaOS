/-! DG-3-4 / 7-C：CPU 时间周期配额的参考模型。

    两个用户域共享 100 ms 周期与每域 50 ms 预算；`charge` 计入实际执行时间，
    周期滚动时 `refill` 把用量清零。模型刻画预算边界、单域节流只影响该域、
    另一域仍可被选择、周期补给恢复以及累计计费量守恒。

    不建模：时钟误差/并发 tick、内核域豁免、动态域表与 Rust 调度器字段的逐步细化。 -/

namespace Formal
namespace CpuQuota

structure State where
  usedA : Nat
  usedB : Nat
  budget : Nat
  chargedA : Nat
  chargedB : Nat
deriving Repr, DecidableEq

def WellFormed (s : State) : Prop :=
  s.usedA ≤ s.budget ∧ s.usedB ≤ s.budget

def empty (budget : Nat) : State :=
  { usedA := 0, usedB := 0, budget, chargedA := 0, chargedB := 0 }

theorem empty_wellformed (budget : Nat) : WellFormed (empty budget) := by
  simp [WellFormed, empty]

def chargeA (s : State) (n : Nat) : State :=
  { s with usedA := s.usedA + n, chargedA := s.chargedA + n }

def chargeB (s : State) (n : Nat) : State :=
  { s with usedB := s.usedB + n, chargedB := s.chargedB + n }

def throttledA (s : State) : Prop := s.budget < s.usedA

def throttledB (s : State) : Prop := s.budget < s.usedB

def refill (s : State) : State :=
  { s with usedA := 0, usedB := 0 }

theorem chargeA_within_not_throttled (s : State) (n : Nat)
    (h : s.usedA + n ≤ s.budget) : ¬ throttledA (chargeA s n) := by
  unfold throttledA chargeA
  simp only
  omega

theorem chargeA_over_throttled (s : State) (n : Nat)
    (h : s.budget < s.usedA + n) : throttledA (chargeA s n) := by
  unfold throttledA chargeA
  simp only
  exact h

theorem chargeA_leaves_B (s : State) (n : Nat) :
    (chargeA s n).usedB = s.usedB ∧ (chargeA s n).budget = s.budget := by
  simp [chargeA]

theorem chargeA_preserves_B_throttle (s : State) (n : Nat) :
    throttledB (chargeA s n) ↔ throttledB s := by
  simp [throttledB, chargeA]

theorem chargeA_preserves_B_budget (s : State) (n : Nat) :
    (chargeA s n).usedB ≤ (chargeA s n).budget ↔ s.usedB ≤ s.budget := by
  simp [chargeA]

theorem chargeA_accounting (s : State) (n : Nat) :
    (chargeA s n).usedA = s.usedA + n ∧
    (chargeA s n).chargedA = s.chargedA + n ∧
    (chargeA s n).chargedB = s.chargedB := by
  simp [chargeA]

theorem throttle_monotone (s : State) (n : Nat) (h : throttledA s) :
    throttledA (chargeA s n) := by
  unfold throttledA at h ⊢
  unfold chargeA
  simp only
  omega

theorem refill_clears_usage (s : State) :
    (refill s).usedA = 0 ∧ (refill s).usedB = 0 := by
  simp [refill]

theorem refill_preserves_budget_and_charges (s : State) :
    (refill s).budget = s.budget ∧
    (refill s).chargedA = s.chargedA ∧
    (refill s).chargedB = s.chargedB := by
  simp [refill]

theorem refill_wellformed (s : State) : WellFormed (refill s) := by
  simp [WellFormed, refill]

theorem refill_not_throttled (s : State) :
    ¬ throttledA (refill s) ∧ ¬ throttledB (refill s) := by
  simp [throttledA, throttledB, refill]

/-- 调度选择：A 未节流选 A，否则 B 未节流选 B，均节流则无可运行候选。 -/
inductive Domain where
  | A
  | B
deriving Repr, DecidableEq

def pick (s : State) : Option Domain :=
  if s.budget < s.usedA then
    if s.budget < s.usedB then none else some Domain.B
  else some Domain.A

theorem pick_prefers_unthrottled_A (s : State) (h : ¬ throttledA s) :
    pick s = some Domain.A := by
  have hn : ¬ s.budget < s.usedA := h
  simp [pick, hn]

theorem throttled_A_other_domain_runs (s : State)
    (ha : throttledA s) (hb : ¬ throttledB s) :
    pick s = some Domain.B := by
  have hna : s.budget < s.usedA := ha
  have hnb : ¬ s.budget < s.usedB := hb
  simp [pick, hna, hnb]

theorem both_throttled_no_candidate (s : State)
    (ha : throttledA s) (hb : throttledB s) :
    pick s = none := by
  have hna : s.budget < s.usedA := ha
  have hnb : s.budget < s.usedB := hb
  simp [pick, hna, hnb]

theorem throttled_A_refill_recovers (s : State) :
    pick (refill s) = some Domain.A := by
  have h := (refill_not_throttled s).1
  exact pick_prefers_unthrottled_A (refill s) h

theorem non_throttled_within_budget (s : State) :
    ¬ throttledA s ↔ s.usedA ≤ s.budget := by
  unfold throttledA
  omega

end CpuQuota
end Formal
