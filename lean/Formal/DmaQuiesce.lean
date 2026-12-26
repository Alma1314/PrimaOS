/-! 7-D/7-G：DMA 完成、停止确认与槽位复用的最小参考模型。

    对应 7-F/7-D 的系统行为：停止/失效确认前保留绑定与在途请求；超时保持
    `stopping` 且允许重试；只有 `stopped` 且无在途请求后才释放并把同一槽位以
    `gen + 1` 交给新实例；完成项按 `(generation, request)` 校验，旧代次完成在复用后
    不再被接受。

    不建模：IOMMU 寄存器/IOTLB 硬件、物理页哨兵、DMA 映射表、并发 CPU 与交错、
    设备队列容量、超时数值与重试次数。 `release` 将释放与同槽复用合并为一步。 -/

namespace Formal
namespace DmaQuiesce

inductive Phase
  | active
  | stopping
  | stopped
deriving Repr, DecidableEq

structure Binding where
  gen : Nat
  phase : Phase
  pending : List Nat
deriving Repr, DecidableEq

def WellFormed (b : Binding) : Prop := b.gen > 0

def has (req : Nat) : List Nat → Bool
  | [] => false
  | x :: xs => (x == req) || has req xs

def complete (b : Binding) (gen : Nat) (req : Nat) : Bool × Binding :=
  if gen == b.gen && has req b.pending then
    (true, { b with pending := b.pending.erase req })
  else
    (false, b)

def beginStop (b : Binding) : Binding := { b with phase := Phase.stopping }

def confirmStop (b : Binding) : Option Binding :=
  match b.phase with
  | Phase.stopping => some { b with phase := Phase.stopped }
  | _ => none

/-- Confirmed quiesce releases the slot and reuses it with the next generation. -/
def release (b : Binding) : Option Binding :=
  if b.phase = Phase.stopped ∧ b.pending = [] then
    some { gen := b.gen + 1, phase := Phase.active, pending := [] }
  else none

theorem complete_accepts_matching (b : Binding) (gen req : Nat)
    (hgen : (gen == b.gen) = true) (hreq : has req b.pending = true) :
    (complete b gen req).1 = true ∧
      (complete b gen req).2.gen = b.gen ∧
      (complete b gen req).2.phase = b.phase ∧
      (complete b gen req).2.pending = b.pending.erase req := by
  unfold complete
  rw [ite_eq_left (show ((gen == b.gen) && has req b.pending) = true by rw [hgen, hreq]; rfl)]
  exact ⟨rfl, rfl, rfl, rfl⟩

theorem complete_rejects_stale_generation (b : Binding) (gen req : Nat)
    (hgen : (gen == b.gen) = false) :
    complete b gen req = (false, b) := by
  unfold complete
  have hc : ¬ (((gen == b.gen) && has req b.pending) = true) := by
    rw [hgen]
    exact Bool.false_ne_true
  rw [ite_eq_right hc]

theorem complete_rejects_unknown_request (b : Binding) (gen req : Nat)
    (hreq : has req b.pending = false) :
    complete b gen req = (false, b) := by
  unfold complete
  have hc : ¬ (((gen == b.gen) && has req b.pending) = true) := by
    rw [hreq]
    cases (gen == b.gen) <;> exact Bool.false_ne_true
  rw [ite_eq_right hc]

theorem complete_preserves_generation_and_phase (b : Binding) (gen req : Nat) :
    (complete b gen req).2.gen = b.gen ∧
      (complete b gen req).2.phase = b.phase := by
  unfold complete
  split <;> exact ⟨rfl, rfl⟩

theorem beginStop_retains (b : Binding) :
    (beginStop b).gen = b.gen ∧
      (beginStop b).pending = b.pending ∧
      (beginStop b).phase = Phase.stopping := by
  simp [beginStop]

theorem beginStop_idempotent (b : Binding) :
    beginStop (beginStop b) = beginStop b := by
  simp [beginStop]

theorem confirmStop_requires_stopping (b b' : Binding)
    (h : confirmStop b = some b') :
    b.phase = Phase.stopping ∧ b'.phase = Phase.stopped ∧
      b'.gen = b.gen ∧ b'.pending = b.pending := by
  unfold confirmStop at h
  cases hp : b.phase with
  | active => simp [hp] at h
  | stopping =>
      simp [hp] at h
      subst h
      exact ⟨rfl, rfl, rfl, rfl⟩
  | stopped => simp [hp] at h

theorem confirmStop_active_rejected (b : Binding)
    (h : b.phase = Phase.active) : confirmStop b = none := by
  simp [confirmStop, h]

theorem confirmStop_stopped_rejected (b : Binding)
    (h : b.phase = Phase.stopped) : confirmStop b = none := by
  simp [confirmStop, h]

theorem stop_timeout_retains_resources (b : Binding)
    (h : b.phase = Phase.stopping) :
    release b = none ∧ (confirmStop b).isSome := by
  simp [release, confirmStop, h]

theorem release_requires_stopped_and_drained (b b' : Binding)
    (h : release b = some b') :
    b.phase = Phase.stopped ∧ b.pending = [] ∧
      b'.gen = b.gen + 1 ∧ b'.phase = Phase.active ∧ b'.pending = [] := by
  unfold release at h
  by_cases hc : b.phase = Phase.stopped ∧ b.pending = []
  · have hsome : some ({ gen := b.gen + 1, phase := Phase.active, pending := [] } : Binding) =
        some b' := by simpa [hc] using h
    have hb : b' = { gen := b.gen + 1, phase := Phase.active, pending := [] } := by
      simpa using hsome.symm
    subst b'
    exact ⟨hc.1, hc.2, rfl, rfl, rfl⟩
  · simp [hc] at h

theorem release_rejects_active (b : Binding)
    (h : b.phase = Phase.active) : release b = none := by
  simp [release, h]

theorem release_rejects_stopping (b : Binding)
    (h : b.phase = Phase.stopping) : release b = none := by
  simp [release, h]

theorem release_rejects_pending (b : Binding) (h : b.pending ≠ []) :
    release b = none := by
  simp [release, h]

theorem release_wellformed (b b' : Binding)
    (hwf : WellFormed b) (h : release b = some b') : WellFormed b' := by
  obtain ⟨_, _, hgen, _, _⟩ := release_requires_stopped_and_drained b b' h
  unfold WellFormed at hwf ⊢
  omega

theorem stale_completion_rejected_after_release (b b' : Binding) (req : Nat)
    (h : release b = some b') :
    complete b' b.gen req = (false, b') := by
  obtain ⟨_, _, hgen, _, _⟩ := release_requires_stopped_and_drained b b' h
  have hne : (b.gen == b'.gen) = false := by
    cases h : (b.gen == b'.gen) with
    | false => rfl
    | true =>
        have heq : b.gen = b'.gen := Nat.eq_of_beq_eq_true h
        omega
  exact complete_rejects_stale_generation b' b.gen req hne

theorem stale_completion_rejected_after_release_new_slot (b b' : Binding)
    (req : Nat) (h : release b = some b') :
    (complete b' b.gen req).1 = false ∧ (complete b' b.gen req).2 = b' := by
  rw [stale_completion_rejected_after_release b b' req h]
  exact ⟨rfl, rfl⟩

/-! Executable anchors (not theorems). -/
def d0 : Binding := { gen := 1, phase := Phase.active, pending := [7, 8] }
#eval complete d0 1 7
#eval (complete d0 0 7).1
#eval (release (beginStop d0)).isNone
#eval (confirmStop d0).isNone
def d1 : Binding := (complete (complete d0 1 7).2 1 8).2
def d2 : Binding := (confirmStop (beginStop d1)).getD d1
#eval d2.pending
#eval ((release d2).map (fun x => x.gen))
#eval match release d2 with
  | some b' => (complete b' 1 7).1
  | none => true

end DmaQuiesce
end Formal
