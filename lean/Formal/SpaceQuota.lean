/-! 7-C：磁盘已分配空间配额（reserve/commit/abort/free/reclaim）参考模型。

    对应 `prima-runtime/src/device/quota.rs::SpaceQuota`：预留先检查全局额度再检查
    每域额度（内核域 `K` 跳过每域上限但仍占全局），失败不改变账目；提交只结算
    不超过预留的实际字节并退回余额；放弃释放预留并记一次 abandoned；回收按已提交
    量截断；域退出只撤销该域未提交预留，已提交对象保留。

    不建模：禁用模式、域槽/预留槽用尽、并发访问、u64 溢出分支、具体 RedoxFS
    块统计和 `Node::blocks()` 口径；域表抽象为 A/B/K 三个固定域。 -/

namespace Formal
namespace SpaceQuota

inductive Domain
  | A
  | B
  | K
deriving Repr, DecidableEq

structure Reservation where
  id : Nat
  domain : Domain
  bytes : Nat
deriving Repr, DecidableEq

structure State where
  perDomain : Nat
  globalLimit : Nat
  committed : Domain → Nat
  abandoned : Domain → Nat
  reservations : List Reservation
  nextId : Nat

def sumOver : List Reservation → Nat
  | [] => 0
  | r :: rs => r.bytes + sumOver rs

def sumFor (d : Domain) : List Reservation → Nat
  | [] => 0
  | r :: rs => (if r.domain = d then r.bytes else 0) + sumFor d rs

def findRes (id : Nat) : List Reservation → Option Reservation
  | [] => none
  | r :: rs => if r.id = id then some r else findRes id rs

def eraseRes (id : Nat) : List Reservation → List Reservation
  | [] => []
  | r :: rs => if r.id = id then rs else r :: eraseRes id rs

def removeDomain (d : Domain) : List Reservation → List Reservation
  | [] => []
  | r :: rs => if r.domain = d then removeDomain d rs else r :: removeDomain d rs

def IdsUnique (l : List Reservation) : Prop :=
  l.Pairwise (fun a b => a.id ≠ b.id)

def totalCommitted (s : State) : Nat :=
  s.committed Domain.A + s.committed Domain.B + s.committed Domain.K

def totalReserved (s : State) : Nat := sumOver s.reservations

def reserved (s : State) (d : Domain) : Nat := sumFor d s.reservations

def WellFormed (s : State) : Prop :=
  (∀ d, d ≠ Domain.K → s.committed d + reserved s d ≤ s.perDomain) ∧
  totalCommitted s + totalReserved s ≤ s.globalLimit ∧
  IdsUnique s.reservations ∧
  (∀ r ∈ s.reservations, r.id < s.nextId)

def empty (perDomain globalLimit : Nat) : State :=
  { perDomain := perDomain, globalLimit := globalLimit,
    committed := fun _ => 0, abandoned := fun _ => 0,
    reservations := [], nextId := 1 }

theorem empty_wellformed (perDomain globalLimit : Nat) :
    WellFormed (empty perDomain globalLimit) := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro d _; simp [empty, reserved, sumFor]
  · simp [empty, totalCommitted, totalReserved, sumOver]
  · simp [empty, IdsUnique]
  · intro r hr; simp [empty] at hr

/-! List lemmas. -/

theorem findRes_none_of_absent (id : Nat) (l : List Reservation)
    (h : ∀ r ∈ l, r.id ≠ id) : findRes id l = none := by
  induction l with
  | nil => rfl
  | cons x xs ih =>
      have hx : x.id ≠ id := h x (by simp)
      have htail : ∀ r ∈ xs, r.id ≠ id := fun r hr => h r (by simp [hr])
      have hnone := ih htail
      simp [findRes, hx, hnone]

theorem findRes_cons_some (id : Nat) (x : Reservation) (xs : List Reservation)
    (r : Reservation) (h : findRes id (x :: xs) = some r) :
    (x.id = id ∧ x = r) ∨ (x.id ≠ id ∧ findRes id xs = some r) := by
  by_cases hx : x.id = id
  · left
    refine ⟨hx, ?_⟩
    simpa [findRes, hx] using h
  · right
    refine ⟨hx, ?_⟩
    simpa [findRes, hx] using h

theorem findRes_bytes_le (id : Nat) (l : List Reservation) (r : Reservation)
    (h : findRes id l = some r) : r.bytes ≤ sumOver l := by
  induction l with
  | nil => simp [findRes] at h
  | cons x xs ih =>
      rcases findRes_cons_some id x xs r h with ⟨hx, hxr⟩ | ⟨hx, hrest⟩
      · subst hxr
        simp [sumOver]
      · have hle := ih hrest
        simp [sumOver]
        omega

theorem findRes_sumFor_le (d : Domain) (id : Nat) (l : List Reservation)
    (r : Reservation) (h : findRes id l = some r) :
    (if r.domain = d then r.bytes else 0) ≤ sumFor d l := by
  induction l with
  | nil => simp [findRes] at h
  | cons x xs ih =>
      rcases findRes_cons_some id x xs r h with ⟨hx, hxr⟩ | ⟨hx, hrest⟩
      · subst hxr
        simp [sumFor]
      · have hle := ih hrest
        by_cases hrd : r.domain = d <;> by_cases hxd : x.domain = d <;>
          simp [sumFor, hrd, hxd] at hle ⊢ <;> omega

theorem findRes_eraseRes_none (id : Nat) (l : List Reservation)
    (hu : IdsUnique l) : findRes id (eraseRes id l) = none := by
  induction l with
  | nil => simp [eraseRes, findRes]
  | cons x xs ih =>
      have hu' := hu
      simp [IdsUnique] at hu'
      by_cases hx : x.id = id
      · have habs : ∀ r ∈ xs, r.id ≠ id := by
          intro r hr
          have hne : x.id ≠ r.id := hu'.1 r hr
          omega
        have hnone := findRes_none_of_absent id xs habs
        simp [eraseRes, hx, hnone]
      · have htail : findRes id (eraseRes id xs) = none := ih hu'.2
        simp [eraseRes, findRes, hx, htail]

theorem sumOver_eraseRes_of_find (l : List Reservation) (id : Nat) (r : Reservation)
    (h : findRes id l = some r) :
    sumOver (eraseRes id l) = sumOver l - r.bytes := by
  induction l with
  | nil => simp [findRes] at h
  | cons x xs ih =>
      rcases findRes_cons_some id x xs r h with ⟨hx, hxr⟩ | ⟨hx, hrest⟩
      · subst hxr
        simp [eraseRes, hx, sumOver]
      · have hle := findRes_bytes_le id xs r hrest
        have ih' := ih hrest
        simp [eraseRes, hx, sumOver, ih']
        omega

theorem sumFor_eraseRes_of_find (d : Domain) (l : List Reservation) (id : Nat)
    (r : Reservation) (h : findRes id l = some r) :
    sumFor d (eraseRes id l) =
      sumFor d l - (if r.domain = d then r.bytes else 0) := by
  induction l with
  | nil => simp [findRes] at h
  | cons x xs ih =>
      rcases findRes_cons_some id x xs r h with ⟨hx, hxr⟩ | ⟨hx, hrest⟩
      · subst hxr
        simp [eraseRes, hx, sumFor]
      · have hle := findRes_sumFor_le d id xs r hrest
        have ih' := ih hrest
        simp [eraseRes, hx, sumFor, ih']
        split <;> omega

theorem eraseRes_of_find_none (id : Nat) (l : List Reservation)
    (h : findRes id l = none) : eraseRes id l = l := by
  induction l with
  | nil => rfl
  | cons x xs ih =>
      by_cases hx : x.id = id
      · simp [findRes, hx] at h
      · have hrest : findRes id xs = none := by simpa [findRes, hx] using h
        simp [eraseRes, hx, ih hrest]

theorem eraseRes_subset (id : Nat) (l : List Reservation) (y : Reservation)
    (hy : y ∈ eraseRes id l) : y ∈ l := by
  induction l with
  | nil => simp [eraseRes] at hy
  | cons x xs ih =>
      by_cases hx : x.id = id
      · simp [eraseRes, hx] at hy
        simp [hy]
      · simp [eraseRes, hx] at hy
        rcases hy with rfl | hy'
        · simp
        · simp [ih hy']

theorem eraseRes_idsUnique (id : Nat) (l : List Reservation)
    (hu : IdsUnique l) : IdsUnique (eraseRes id l) := by
  induction l with
  | nil => simp [eraseRes, IdsUnique]
  | cons x xs ih =>
      have hu' := hu
      simp [IdsUnique] at hu'
      by_cases hx : x.id = id
      · simp [eraseRes, hx]
        exact hu'.2
      · simp only [eraseRes, hx, ite_false]
        have hhead : ∀ y ∈ eraseRes id xs, x.id ≠ y.id := by
          intro y hy
          exact hu'.1 y (eraseRes_subset id xs y hy)
        exact List.Pairwise.cons hhead (ih hu'.2)

theorem removeDomain_sumFor_self (d : Domain) (l : List Reservation) :
    sumFor d (removeDomain d l) = 0 := by
  induction l with
  | nil => simp [removeDomain, sumFor]
  | cons r rs ih =>
      by_cases h : r.domain = d
      · have h1 : removeDomain d (r :: rs) = removeDomain d rs := by
          simp [removeDomain, h]
        rw [h1]
        exact ih
      · have h1 : removeDomain d (r :: rs) = r :: removeDomain d rs := by
          simp [removeDomain, h]
        rw [h1, sumFor]
        simp [h, ih]

theorem removeDomain_sumFor_other (d e : Domain) (hne : e ≠ d)
    (l : List Reservation) :
    sumFor e (removeDomain d l) = sumFor e l := by
  induction l with
  | nil => simp [removeDomain, sumFor]
  | cons r rs ih =>
      by_cases h : r.domain = d
      · have h1 : removeDomain d (r :: rs) = removeDomain d rs := by
          simp [removeDomain, h]
        have hre : r.domain ≠ e := fun he => hne (he.symm.trans h)
        rw [h1, ih, sumFor]
        simp [hre]
      · have h1 : removeDomain d (r :: rs) = r :: removeDomain d rs := by
          simp [removeDomain, h]
        rw [h1, sumFor, ih, sumFor]

theorem removeDomain_sumOver_add (d : Domain) (l : List Reservation) :
    sumOver (removeDomain d l) + sumFor d l = sumOver l := by
  induction l with
  | nil => simp [removeDomain, sumFor, sumOver]
  | cons r rs ih =>
      by_cases h : r.domain = d
      · have h1 : removeDomain d (r :: rs) = removeDomain d rs := by
          simp [removeDomain, h]
        rw [h1, sumOver, sumFor]
        simp only [h, ite_true]
        omega
      · have h1 : removeDomain d (r :: rs) = r :: removeDomain d rs := by
          simp [removeDomain, h]
        rw [h1, sumOver, sumOver, sumFor]
        have h0 : (if r.domain = d then r.bytes else 0) = 0 := by simp [h]
        rw [h0]
        omega

theorem removeDomain_subset (d : Domain) (l : List Reservation) (y : Reservation)
    (hy : y ∈ removeDomain d l) : y ∈ l := by
  induction l with
  | nil => simp [removeDomain] at hy
  | cons x xs ih =>
      by_cases h : x.domain = d
      · have h1 : removeDomain d (x :: xs) = removeDomain d xs := by
          simp [removeDomain, h]
        rw [h1] at hy
        simp [ih hy]
      · have h1 : removeDomain d (x :: xs) = x :: removeDomain d xs := by
          simp [removeDomain, h]
        rw [h1, List.mem_cons] at hy
        rcases hy with rfl | hy'
        · simp
        · simp [ih hy']

theorem removeDomain_idsUnique (d : Domain) (l : List Reservation)
    (hu : IdsUnique l) : IdsUnique (removeDomain d l) := by
  induction l with
  | nil => simp [removeDomain, IdsUnique]
  | cons x xs ih =>
      have hu' := hu
      simp [IdsUnique] at hu'
      by_cases h : x.domain = d
      · have h1 : removeDomain d (x :: xs) = removeDomain d xs := by
          simp [removeDomain, h]
        rw [h1]
        exact ih hu'.2
      · have h1 : removeDomain d (x :: xs) = x :: removeDomain d xs := by
          simp [removeDomain, h]
        rw [h1]
        refine List.Pairwise.cons ?_ (ih hu'.2)
        intro y hy
        exact hu'.1 y (removeDomain_subset d xs y hy)

theorem removeDomain_findRes_none (id : Nat) (d : Domain) (l : List Reservation)
    (r : Reservation) (h : findRes id l = some r) (hrd : r.domain = d)
    (hu : IdsUnique l) : findRes id (removeDomain d l) = none := by
  induction l with
  | nil => simp [findRes] at h
  | cons x xs ih =>
      have hu' := hu
      simp [IdsUnique] at hu'
      rcases findRes_cons_some id x xs r h with ⟨hx, hxr⟩ | ⟨hx, hrest⟩
      · subst hxr
        have hxd : x.domain = d := hrd
        have h1 : removeDomain d (x :: xs) = removeDomain d xs := by
          simp [removeDomain, hxd]
        have habs : ∀ y ∈ removeDomain d xs, y.id ≠ id := by
          intro y hy
          have hyl : y ∈ xs := removeDomain_subset d xs y hy
          have hne : x.id ≠ y.id := hu'.1 y hyl
          omega
        have hnone := findRes_none_of_absent id (removeDomain d xs) habs
        simp [h1, hnone]
      · have hnone := ih hrest hu'.2
        by_cases hxd : x.domain = d
        · have h1 : removeDomain d (x :: xs) = removeDomain d xs := by
            simp [removeDomain, hxd]
          simp [h1, hnone]
        · have h1 : removeDomain d (x :: xs) = x :: removeDomain d xs := by
            simp [removeDomain, hxd]
          simp [h1, findRes, hx, hnone]

/-! Operations. -/

def reserve (s : State) (d : Domain) (bytes : Nat) : Option (State × Reservation) :=
  if bytes = 0 then none
  else if s.globalLimit < totalCommitted s + totalReserved s + bytes then none
  else if d ≠ Domain.K ∧ s.perDomain < s.committed d + reserved s d + bytes then none
  else
    let r : Reservation := { id := s.nextId, domain := d, bytes := bytes }
    some ({ s with reservations := r :: s.reservations, nextId := s.nextId + 1 }, r)

def commit (s : State) (id actual : Nat) : Option State :=
  match findRes id s.reservations with
  | none => none
  | some r =>
      if r.bytes < actual then none
      else
        some { s with
          reservations := eraseRes id s.reservations
          committed := fun x =>
            if x = r.domain then s.committed x + actual else s.committed x }

def abort (s : State) (id : Nat) : Option State :=
  match findRes id s.reservations with
  | none => none
  | some r =>
      some { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x }

def free (s : State) (d : Domain) (bytes : Nat) : State × Nat :=
  let freed := min bytes (s.committed d)
  ({ s with committed := fun x =>
      if x = d then s.committed x - freed else s.committed x }, freed)

def reclaimDomain (s : State) (d : Domain) : State × Nat :=
  let kept := removeDomain d s.reservations
  let removed := s.reservations.length - kept.length
  ({ s with
      reservations := kept
      abandoned := fun x =>
        if x = d then s.abandoned x + removed else s.abandoned x }, removed)

/-! Reserve. -/

theorem reserve_spec (s : State) (d : Domain) (bytes : Nat)
    (s' : State) (r : Reservation) (h : reserve s d bytes = some (s', r)) :
    bytes ≠ 0 ∧
    totalCommitted s + totalReserved s + bytes ≤ s.globalLimit ∧
    ¬ (d ≠ Domain.K ∧ s.perDomain < s.committed d + reserved s d + bytes) ∧
    s' = { s with
      reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
      nextId := s.nextId + 1 } ∧
    r = { id := s.nextId, domain := d, bytes := bytes } := by
  unfold reserve at h
  by_cases h0 : bytes = 0
  · simp [h0] at h
  by_cases hg : s.globalLimit < totalCommitted s + totalReserved s + bytes
  · simp [h0, hg] at h
  by_cases hd : d ≠ Domain.K ∧ s.perDomain < s.committed d + reserved s d + bytes
  · simp [h0, hg, hd] at h
  simp only [h0, hg, hd, ite_false] at h
  injection h with hp
  injection hp with hst hr
  exact ⟨h0, by omega, hd, hst.symm, hr.symm⟩

theorem reserve_wellformed (s : State) (d : Domain) (bytes : Nat)
    (s' : State) (r : Reservation)
    (hwf : WellFormed s) (h : reserve s d bytes = some (s', r)) :
    WellFormed s' := by
  obtain ⟨h0, hglle, hd, hst, hr⟩ := reserve_spec s d bytes s' r h
  obtain ⟨hp, hgl, hu, hbound⟩ := hwf
  subst s'
  subst r
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro e he
    have hcomm : ({ s with
        reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
        nextId := s.nextId + 1 } : State).committed e = s.committed e := rfl
    rw [hcomm]
    by_cases hed : e = d
    · subst e
      have hsep : reserved
          { s with
            reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
            nextId := s.nextId + 1 } d = reserved s d + bytes := by
        simp [reserved, sumFor]
        omega
      rw [hsep]
      have hnot : ¬ (s.perDomain < s.committed d + reserved s d + bytes) := by
        intro hlt
        exact hd ⟨he, hlt⟩
      have hp' := hp d he
      have hgoal : s.committed d + (reserved s d + bytes) ≤ s.perDomain := by omega
      exact hgoal
    · have hother : reserved
          { s with
            reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
            nextId := s.nextId + 1 } e = reserved s e := by
        have hne : ¬ (d = e) := by simp [Ne.symm hed]
        simp [reserved, sumFor, hne]
      rw [hother]
      exact hp e he
  · change totalCommitted { s with
      reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
      nextId := s.nextId + 1 } +
      totalReserved { s with
      reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
      nextId := s.nextId + 1 } ≤ s.globalLimit
    have hcomm : totalCommitted { s with
        reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
        nextId := s.nextId + 1 } = totalCommitted s := rfl
    have hres : totalReserved { s with
        reservations := { id := s.nextId, domain := d, bytes := bytes } :: s.reservations,
        nextId := s.nextId + 1 } = totalReserved s + bytes := by
      simp [totalReserved, sumOver]
      omega
    rw [hcomm, hres]
    have hgl' := hgl
    omega
  · unfold IdsUnique
    rw [List.pairwise_cons]
    refine ⟨?_, hu⟩
    intro y hy
    have hb := hbound y hy
    dsimp only
    omega
  · intro x hx
    rcases List.mem_cons.mp hx with rfl | hmem
    · dsimp only
      simp
    · have hb := hbound x hmem
      dsimp only
      omega

theorem reserve_global_rejected (s : State) (d : Domain) (bytes : Nat)
    (h : s.globalLimit < totalCommitted s + totalReserved s + bytes) :
    reserve s d bytes = none := by
  unfold reserve
  by_cases h0 : bytes = 0
  · simp [h0]
  · simp [h0, h]

theorem reserve_domain_rejected (s : State) (d : Domain) (bytes : Nat)
    (hd : d ≠ Domain.K)
    (h : s.perDomain < s.committed d + reserved s d + bytes) :
    reserve s d bytes = none := by
  unfold reserve
  by_cases h0 : bytes = 0
  · simp [h0]
  · by_cases hg : s.globalLimit < totalCommitted s + totalReserved s + bytes
    · simp [h0, hg]
    · simp [h0, hg, hd, h]

theorem reserve_kernel_skips_domain_limit (s : State) (bytes : Nat)
    (hb : bytes ≠ 0)
    (hg : ¬ s.globalLimit < totalCommitted s + totalReserved s + bytes) :
    (reserve s Domain.K bytes).isSome := by
  unfold reserve
  simp [hb, hg]

theorem reserve_committed_unchanged (s : State) (d : Domain) (bytes : Nat)
    (s' : State) (r : Reservation)
    (h : reserve s d bytes = some (s', r)) :
    (∀ e, s'.committed e = s.committed e) ∧ r.domain = d ∧ r.bytes = bytes := by
  obtain ⟨_, _, _, hst, hr⟩ := reserve_spec s d bytes s' r h
  subst s'
  subst r
  exact ⟨fun _ => rfl, rfl, rfl⟩

theorem reserve_adds_reserved (s : State) (d : Domain) (bytes : Nat)
    (s' : State) (r : Reservation)
    (h : reserve s d bytes = some (s', r)) :
    reserved s' d = reserved s d + bytes ∧
      (∀ e, e ≠ d → reserved s' e = reserved s e) := by
  obtain ⟨_, _, _, hst, hr⟩ := reserve_spec s d bytes s' r h
  subst s'
  subst r
  refine ⟨?_, ?_⟩
  · simp [reserved, sumFor]
    omega
  · intro e he
    have hne : ¬ (d = e) := by simp [Ne.symm he]
    simp [reserved, sumFor, hne]

theorem reserve_total_grows (s : State) (d : Domain) (bytes : Nat)
    (s' : State) (r : Reservation)
    (h : reserve s d bytes = some (s', r)) :
    totalCommitted s' = totalCommitted s ∧
      totalReserved s' = totalReserved s + bytes := by
  obtain ⟨_, _, _, hst, hr⟩ := reserve_spec s d bytes s' r h
  subst s'
  subst r
  refine ⟨rfl, ?_⟩
  simp [totalReserved, sumOver]
  omega

/-! Commit. -/

theorem commit_unknown_rejected (s : State) (id actual : Nat)
    (h : findRes id s.reservations = none) : commit s id actual = none := by
  simp [commit, h]

theorem commit_over_reserved_rejected (s : State) (id actual : Nat)
    (r : Reservation) (h : findRes id s.reservations = some r)
    (hgt : r.bytes < actual) : commit s id actual = none := by
  simp [commit, h, hgt]

theorem commit_success (s : State) (id actual : Nat) (s' : State)
    (h : commit s id actual = some s') :
    ∃ r, findRes id s.reservations = some r ∧ actual ≤ r.bytes ∧
      s' = { s with
        reservations := eraseRes id s.reservations
        committed := fun x =>
          if x = r.domain then s.committed x + actual else s.committed x } := by
  unfold commit at h
  cases hf : findRes id s.reservations with
  | none => simp [hf] at h
  | some r =>
      by_cases hb : r.bytes < actual
      · simp [hf, hb] at h
      · have hle : actual ≤ r.bytes := by omega
        have h' : s' = { s with
            reservations := eraseRes id s.reservations
            committed := fun x =>
              if x = r.domain then s.committed x + actual else s.committed x } := by
          simpa [hf, hb] using h.symm
        exact ⟨r, rfl, hle, h'⟩

theorem commit_wellformed (s : State) (id actual : Nat) (s' : State)
    (hwf : WellFormed s) (h : commit s id actual = some s') :
    WellFormed s' := by
  obtain ⟨r, hf, hle, hst⟩ := commit_success s id actual s' h
  obtain ⟨hp, hgl, hu, hbound⟩ := hwf
  have hsum := sumOver_eraseRes_of_find s.reservations id r hf
  have hbytes := findRes_bytes_le id s.reservations r hf
  subst s'
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro d hdne
    have hcomm : ({ s with
        reservations := eraseRes id s.reservations
        committed := fun x =>
          if x = r.domain then s.committed x + actual else s.committed x } : State).committed d =
        if d = r.domain then s.committed d + actual else s.committed d := rfl
    have hres : reserved { s with
        reservations := eraseRes id s.reservations
        committed := fun x =>
          if x = r.domain then s.committed x + actual else s.committed x } d =
        reserved s d - (if r.domain = d then r.bytes else 0) := by
      simpa [reserved] using sumFor_eraseRes_of_find d s.reservations id r hf
    rw [hcomm, hres]
    by_cases hrd : d = r.domain
    · rw [ite_eq_left hrd, ite_eq_left hrd.symm]
      have hreserved : r.bytes ≤ reserved s d := by
        have hle' := findRes_sumFor_le d id s.reservations r hf
        rw [hrd.symm] at hle'
        simp only [ite_true] at hle'
        simpa [reserved] using hle'
      have hp' := hp d hdne
      have hgoal : s.committed d + actual + (reserved s d - r.bytes) ≤ s.perDomain := by omega
      exact hgoal
    · have hne : ¬ d = r.domain := hrd
      have hne' : ¬ r.domain = d := fun h => hne h.symm
      rw [ite_eq_right hne, ite_eq_right hne']
      simp only [Nat.sub_zero]
      exact hp d hdne
  · change totalCommitted { s with
        reservations := eraseRes id s.reservations
        committed := fun x =>
          if x = r.domain then s.committed x + actual else s.committed x } +
        totalReserved { s with
        reservations := eraseRes id s.reservations
        committed := fun x =>
          if x = r.domain then s.committed x + actual else s.committed x } ≤ s.globalLimit
    have hcomm : totalCommitted { s with
        reservations := eraseRes id s.reservations
        committed := fun x =>
          if x = r.domain then s.committed x + actual else s.committed x } =
        totalCommitted s + actual := by
      cases r.domain <;> simp [totalCommitted] <;> omega
    have hres : totalReserved { s with
        reservations := eraseRes id s.reservations
        committed := fun x =>
          if x = r.domain then s.committed x + actual else s.committed x } =
        sumOver s.reservations - r.bytes := hsum
    rw [hcomm, hres]
    have hgl' : totalCommitted s + sumOver s.reservations ≤ s.globalLimit := hgl
    have hgoal : (totalCommitted s + actual) + (sumOver s.reservations - r.bytes) ≤ s.globalLimit := by
      omega
    exact hgoal
  · exact eraseRes_idsUnique id s.reservations hu
  · intro y hy
    exact hbound y (eraseRes_subset id s.reservations y hy)

theorem commit_then_commit_rejected (s : State) (id actual : Nat) (s' : State)
    (hwf : WellFormed s) (h : commit s id actual = some s') :
    commit s' id actual = none := by
  obtain ⟨r, hf, _, hst⟩ := commit_success s id actual s' h
  obtain ⟨_, _, hu, _⟩ := hwf
  have hnone := findRes_eraseRes_none id s.reservations hu
  rw [hst]
  simp [commit, hnone]

/-! Abort. -/

theorem abort_unknown_rejected (s : State) (id : Nat)
    (h : findRes id s.reservations = none) : abort s id = none := by
  simp [abort, h]

theorem abort_success (s : State) (id : Nat) (s' : State)
    (h : abort s id = some s') :
    ∃ r, findRes id s.reservations = some r ∧
      s' = { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } := by
  unfold abort at h
  cases hf : findRes id s.reservations with
  | none => simp [hf] at h
  | some r =>
      have h' : s' = { s with
          reservations := eraseRes id s.reservations
          abandoned := fun x =>
            if x = r.domain then s.abandoned x + 1 else s.abandoned x } := by
        simpa [hf] using h.symm
      exact ⟨r, rfl, h'⟩

theorem abort_wellformed (s : State) (id : Nat) (s' : State)
    (hwf : WellFormed s) (h : abort s id = some s') :
    WellFormed s' := by
  obtain ⟨r, hf, hst⟩ := abort_success s id s' h
  obtain ⟨hp, hgl, hu, hbound⟩ := hwf
  have hsum := sumOver_eraseRes_of_find s.reservations id r hf
  have hbytes := findRes_bytes_le id s.reservations r hf
  subst s'
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro d hdne
    have hres : reserved { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } d =
        reserved s d - (if r.domain = d then r.bytes else 0) := by
      simpa [reserved] using sumFor_eraseRes_of_find d s.reservations id r hf
    have hcomm : ({ s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } : State).committed d =
        s.committed d := rfl
    rw [hcomm, hres]
    have hp' := hp d hdne
    by_cases hrd : r.domain = d
    · have hle' := findRes_sumFor_le d id s.reservations r hf
      have hle'' : r.bytes ≤ reserved s d := by
        simpa [reserved, hrd] using hle'
      rw [ite_eq_left hrd]
      have hgoal : s.committed d + (reserved s d - r.bytes) ≤ s.perDomain := by omega
      exact hgoal
    · have hif : (if r.domain = d then r.bytes else 0) = 0 := by simp [hrd]
      rw [hif]
      simp only [Nat.sub_zero]
      exact hp d hdne
  · change totalCommitted { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } +
        totalReserved { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } ≤ s.globalLimit
    have hcomm : totalCommitted { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } =
        totalCommitted s := rfl
    have hres : totalReserved { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } =
        totalReserved s - r.bytes := hsum
    rw [hcomm, hres]
    have hgl' := hgl
    omega
  · exact eraseRes_idsUnique id s.reservations hu
  · intro y hy
    exact hbound y (eraseRes_subset id s.reservations y hy)

theorem abort_releases_reservation (s : State) (id : Nat) (s' : State)
    (h : abort s id = some s') :
    ∃ r, findRes id s.reservations = some r ∧
      reserved s' r.domain = reserved s r.domain - r.bytes ∧
      (∀ e, e ≠ r.domain → reserved s' e = reserved s e) ∧
      (∀ e, s'.committed e = s.committed e) ∧
      s'.abandoned r.domain = s.abandoned r.domain + 1 := by
  obtain ⟨r, hf, hst⟩ := abort_success s id s' h
  subst s'
  refine ⟨r, hf, ?_, ?_, ?_, ?_⟩
  · have h := sumFor_eraseRes_of_find r.domain s.reservations id r hf
    simpa [reserved] using h
  · intro e he
    have h := sumFor_eraseRes_of_find e s.reservations id r hf
    have hif : (if r.domain = e then r.bytes else 0) = 0 := by
      have hne : r.domain ≠ e := Ne.symm he
      simp [hne]
    have h' : reserved { s with
        reservations := eraseRes id s.reservations
        abandoned := fun x =>
          if x = r.domain then s.abandoned x + 1 else s.abandoned x } e =
        sumFor e (eraseRes id s.reservations) := rfl
    rw [h', h, hif]
    simp [reserved]
  · intro e; rfl
  · change (if r.domain = r.domain then s.abandoned r.domain + 1
        else s.abandoned r.domain) = s.abandoned r.domain + 1
    simp

theorem abort_then_commit_rejected (s : State) (id : Nat) (s' : State)
    (hwf : WellFormed s) (h : abort s id = some s') :
    ∀ actual, commit s' id actual = none := by
  obtain ⟨r, hf, hst⟩ := abort_success s id s' h
  obtain ⟨_, _, hu, _⟩ := hwf
  have hnone := findRes_eraseRes_none id s.reservations hu
  rw [hst]
  intro actual
  simp [commit, hnone]

/-! Free. -/

theorem free_bounded (s : State) (d : Domain) (bytes : Nat) :
    let res := free s d bytes
    res.2 ≤ bytes ∧ res.2 ≤ s.committed d ∧
      res.1.committed d = s.committed d - res.2 ∧
      (∀ e, e ≠ d → res.1.committed e = s.committed e) ∧
      res.1.reservations = s.reservations := by
  intro res
  dsimp only [res, free]
  refine ⟨Nat.min_le_left _ _, Nat.min_le_right _ _, by simp, ?_, rfl⟩
  intro e he
  simp [he]

theorem free_wellformed (s : State) (d : Domain) (bytes : Nat)
    (hwf : WellFormed s) : WellFormed (free s d bytes).1 := by
  obtain ⟨hp, hgl, hu, hbound⟩ := hwf
  obtain ⟨h1, h2, h3, h4, h5⟩ := free_bounded s d bytes
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro e he
    by_cases hed : e = d
    · subst e
      rw [h3]
      have hres_eq : reserved (free s d bytes).1 d = reserved s d := by
        simp [reserved, h5]
      rw [hres_eq]
      have hp' := hp d he
      have h2' := h2
      have hgoal : (s.committed d - (free s d bytes).2) + reserved s d ≤ s.perDomain := by
        omega
      exact hgoal
    · rw [h4 e hed]
      exact hp e he
  · have htot : totalCommitted (free s d bytes).1 = totalCommitted s - (free s d bytes).2 := by
      cases d with
      | A =>
          have hm : min bytes (s.committed Domain.A) ≤ s.committed Domain.A := Nat.min_le_right _ _
          simp [free, totalCommitted]
          omega
      | B =>
          have hm : min bytes (s.committed Domain.B) ≤ s.committed Domain.B := Nat.min_le_right _ _
          simp [free, totalCommitted]
          omega
      | K =>
          have hm : min bytes (s.committed Domain.K) ≤ s.committed Domain.K := Nat.min_le_right _ _
          simp [free, totalCommitted]
          omega
    have hres : totalReserved (free s d bytes).1 = totalReserved s := by
      simp [totalReserved, h5]
    have htotle : (free s d bytes).2 ≤ totalCommitted s := by
      have hdom : s.committed d ≤ totalCommitted s := by
        cases d <;> simp [totalCommitted] <;> omega
      omega
    rw [htot, hres]
    change (totalCommitted s - (free s d bytes).2) + totalReserved s ≤ s.globalLimit
    have hgl' := hgl
    omega
  · rw [h5]
    exact hu
  · intro y hy
    have hy' : y ∈ s.reservations := by
      have hmem : y ∈ (free s d bytes).1.reservations := hy
      rw [h5] at hmem
      exact hmem
    exact hbound y hy'

/-! Domain reclaim. -/

theorem reclaim_kept_eq (s : State) (d : Domain) :
    (reclaimDomain s d).1.reservations = removeDomain d s.reservations := by
  simp [reclaimDomain]

theorem reclaim_committed_unchanged (s : State) (d : Domain) :
    ∀ e, (reclaimDomain s d).1.committed e = s.committed e := by
  intro e; rfl

theorem reclaim_reserved_self (s : State) (d : Domain) :
    reserved (reclaimDomain s d).1 d = 0 := by
  rw [reserved, reclaim_kept_eq]
  exact removeDomain_sumFor_self d s.reservations

theorem reclaim_reserved_other (s : State) (d e : Domain) (hne : e ≠ d) :
    reserved (reclaimDomain s d).1 e = reserved s e := by
  rw [reserved, reclaim_kept_eq, removeDomain_sumFor_other d e hne]
  rfl

theorem reclaim_totalReserved (s : State) (d : Domain) :
    totalReserved (reclaimDomain s d).1 + reserved s d = totalReserved s := by
  simp [totalReserved, reclaim_kept_eq, reserved, removeDomain_sumOver_add]

theorem reclaim_wellformed (s : State) (d : Domain)
    (hwf : WellFormed s) : WellFormed (reclaimDomain s d).1 := by
  obtain ⟨hp, hgl, hu, hbound⟩ := hwf
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro e he
    change s.committed e + reserved (reclaimDomain s d).1 e ≤ s.perDomain
    by_cases hed : e = d
    · subst e
      rw [reclaim_reserved_self]
      have hp' := hp d he
      omega
    · rw [reclaim_reserved_other s d e hed]
      exact hp e he
  · have htot := reclaim_totalReserved s d
    have hcomm := reclaim_committed_unchanged s d
    have hcommtotal : totalCommitted (reclaimDomain s d).1 = totalCommitted s := by
      simp [totalCommitted, hcomm]
    rw [hcommtotal]
    change totalCommitted s + totalReserved (reclaimDomain s d).1 ≤ s.globalLimit
    omega
  · rw [reclaim_kept_eq]
    exact removeDomain_idsUnique d s.reservations hu
  · intro y hy
    rw [reclaim_kept_eq] at hy
    exact hbound y (removeDomain_subset d s.reservations y hy)

theorem reclaim_then_commit_rejected (s : State) (d : Domain) (id : Nat)
    (r : Reservation) (hwf : WellFormed s)
    (hf : findRes id s.reservations = some r) (hrd : r.domain = d) :
    ∀ actual, commit (reclaimDomain s d).1 id actual = none := by
  obtain ⟨_, _, hu, _⟩ := hwf
  have hnone := removeDomain_findRes_none id d s.reservations r hf hrd hu
  intro actual
  have hkept := reclaim_kept_eq s d
  unfold commit
  rw [hkept, hnone]

end SpaceQuota
end Formal

/-! Executable anchors (not theorems). -/
open Formal.SpaceQuota

def s0 : State := empty 10 12
#eval (reserve s0 Domain.A 4).isSome
#eval (reserve s0 Domain.A 11).isNone
#eval (reserve s0 Domain.K 11).isSome
#eval (reserve s0 Domain.K 13).isNone
def r1 : State × Reservation :=
  (reserve s0 Domain.A 4).getD (s0, { id := 0, domain := Domain.A, bytes := 0 })
#eval ((commit r1.1 1 3).map (fun s => s.committed Domain.A))
#eval (commit r1.1 1 5).isNone
#eval ((abort r1.1 1).map (fun s => s.abandoned Domain.A))
#eval ((abort r1.1 1).bind (fun s => commit s 1 3)).isNone
def s2 : State := (commit r1.1 1 3).getD s0
#eval (free s2 Domain.A 5).2
def r2 : State × Reservation :=
  (reserve r1.1 Domain.B 2).getD (r1.1, { id := 0, domain := Domain.B, bytes := 0 })
def rec := reclaimDomain r2.1 Domain.A
#eval rec.2
#eval reserved rec.1 Domain.A
#eval reserved rec.1 Domain.B
