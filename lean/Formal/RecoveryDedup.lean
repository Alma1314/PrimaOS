import Lean

/-! Minimal reference model for DG-5 request dedup.

    A request table maps a client request id to `pending` or `done result`.
    `begin` inserts a pending entry only when the id is absent; `complete`
    changes a pending entry to done once. A completed result cannot be
    overwritten, and replaying an already completed log is a no-op.

    Not modelled: WAL bytes/CRC, crash points, durability, the `Unknown`
    retry window, server restart epochs, concurrent clients, or the concrete
    `RequestLog` fields. -/

namespace Formal
namespace RecoveryDedup

inductive Entry where
  | pending
  | done (result : Nat)
deriving Repr, DecidableEq

abbrev Table := List (Nat × Entry)

def lookup : Table → Nat → Option Entry
  | [], _ => none
  | (key, entry) :: rest, id =>
      if key = id then some entry else lookup rest id

def begin (t : Table) (id : Nat) : Option Table :=
  match lookup t id with
  | none => some ((id, Entry.pending) :: t)
  | some _ => none

def complete : Table → Nat → Nat → Option Table
  | [], _, _ => none
  | (key, entry) :: rest, id, result =>
      if key = id then
        match entry with
        | Entry.pending => some ((key, Entry.done result) :: rest)
        | Entry.done _ => none
      else
        (complete rest id result).map fun rest' => (key, entry) :: rest'

def replay : Table → List (Nat × Nat) → Table
  | t, [] => t
  | t, (id, result) :: rest =>
      match complete t id result with
      | some t' => replay t' rest
      | none => replay t rest

theorem lookup_cons_same (key : Nat) (entry : Entry) (rest : Table) :
    lookup ((key, entry) :: rest) key = some entry := by
  simp [lookup]

theorem lookup_cons_other (key id : Nat) (entry : Entry) (rest : Table)
    (hne : key ≠ id) : lookup ((key, entry) :: rest) id = lookup rest id := by
  simp [lookup, hne]

theorem begin_success (t t' : Table) (id : Nat) (h : begin t id = some t') :
    lookup t id = none ∧ lookup t' id = some Entry.pending := by
  unfold begin at h
  cases hlook : lookup t id with
  | none =>
    simp [hlook] at h
    cases h
    exact ⟨rfl, lookup_cons_same id Entry.pending t⟩
  | some entry => simp [hlook] at h

theorem begin_twice (t t' : Table) (id : Nat) (h : begin t id = some t') :
    begin t' id = none := by
  obtain ⟨hnone, hlook⟩ := begin_success t t' id h
  unfold begin
  simp [hlook]

theorem begin_other (t t' : Table) (id other : Nat) (h : begin t id = some t')
    (hne : id ≠ other) : lookup t' other = lookup t other := by
  unfold begin at h
  cases hlook : lookup t id with
  | none =>
    simp [hlook] at h
    cases h
    exact lookup_cons_other id other Entry.pending t hne
  | some entry => simp [hlook] at h

theorem complete_success (t t' : Table) (id result : Nat)
    (h : complete t id result = some t') :
    lookup t id = some Entry.pending ∧ lookup t' id = some (Entry.done result) := by
  induction t generalizing t' with
  | nil => simp [complete] at h
  | cons pair rest ih =>
    obtain ⟨key, entry⟩ := pair
    by_cases hkey : key = id
    · subst hkey
      simp [complete] at h
      cases entry with
      | pending =>
        simp at h
        cases h
        constructor <;> simp [lookup]
      | done old => simp at h
    · simp [complete, hkey] at h
      cases hcomp : complete rest id result with
      | none => simp [hcomp] at h
      | some rest' =>
        simp [hcomp] at h
        cases h
        obtain ⟨hbefore, hafter⟩ := ih rest' hcomp
        exact ⟨lookup_cons_other key id entry rest hkey ▸ hbefore,
          lookup_cons_other key id entry rest' hkey ▸ hafter⟩

theorem complete_done_none (t : Table) (id old result : Nat)
    (h : lookup t id = some (Entry.done old)) : complete t id result = none := by
  cases hc : complete t id result with
  | none => rfl
  | some t' =>
    have hpending := (complete_success t t' id result hc).1
    rw [h] at hpending
    cases hpending

theorem complete_twice (t t' : Table) (id result1 result2 : Nat)
    (h : complete t id result1 = some t') : complete t' id result2 = none := by
  have hafter := (complete_success t t' id result1 h).2
  exact complete_done_none t' id result1 result2 hafter

theorem complete_absent (t : Table) (id result : Nat) (h : lookup t id = none) :
    complete t id result = none := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
    obtain ⟨key, entry⟩ := pair
    by_cases hkey : key = id
    · subst hkey
      rw [lookup_cons_same] at h
      cases h
    · rw [lookup_cons_other key id entry rest hkey] at h
      simp [complete, hkey, ih h]

theorem lookup_complete_other (t : Table) (id other result : Nat) (rest' : Table)
    (hne : id ≠ other) (h : complete t id result = some rest') :
    lookup rest' other = lookup t other := by
  induction t generalizing rest' with
  | nil => simp [complete] at h
  | cons pair rest ih =>
    obtain ⟨key, entry⟩ := pair
    by_cases hkey : key = id
    · subst hkey
      simp [complete] at h
      cases entry with
      | pending =>
        simp at h
        cases h
        simp [lookup, hne]
      | done old => simp at h
    · simp [complete, hkey] at h
      cases hcomp : complete rest id result with
      | none => simp [hcomp] at h
      | some rest2 =>
        simp [hcomp] at h
        cases h
        by_cases hko : key = other
        · simp [lookup, hko]
        · simp [lookup, hko]
          exact ih rest2 hcomp

theorem completed_stable_begin (t t' : Table) (doneId other value : Nat)
    (hdone : lookup t doneId = some (Entry.done value))
    (hbegin : begin t other = some t') :
    lookup t' doneId = some (Entry.done value) := by
  have hnone := (begin_success t t' other hbegin).1
  have hne : other ≠ doneId := by
    intro heq
    subst heq
    rw [hdone] at hnone
    cases hnone
  rw [begin_other t t' other doneId hbegin hne]
  exact hdone

theorem replay_done_noop (t : Table) (log : List (Nat × Nat))
    (h : ∀ id result, (id, result) ∈ log → lookup t id = some (Entry.done result)) :
    replay t log = t := by
  induction log generalizing t with
  | nil => rfl
  | cons pair rest ih =>
    obtain ⟨id, result⟩ := pair
    have hlook := h id result (by simp)
    have hnone := complete_done_none t id result result hlook
    simp [replay, hnone]
    exact ih t (fun id' result' hm => h id' result' (by simp [hm]))

theorem complete_preserves_done (t t' : Table) (id result doneId value : Nat)
    (hdone : lookup t doneId = some (Entry.done value))
    (h : complete t id result = some t') :
    lookup t' doneId = some (Entry.done value) := by
  by_cases heq : id = doneId
  · subst heq
    have hpending := (complete_success t t' id result h).1
    rw [hdone] at hpending
    cases hpending
  · rw [lookup_complete_other t id doneId result t' heq h]
    exact hdone

theorem replay_preserves_done (t : Table) (log : List (Nat × Nat)) (id value : Nat)
    (h : lookup t id = some (Entry.done value)) :
    lookup (replay t log) id = some (Entry.done value) := by
  induction log generalizing t with
  | nil => simpa [replay] using h
  | cons pair rest ih =>
    obtain ⟨rid, result⟩ := pair
    simp [replay]
    cases hc : complete t rid result with
    | some t' =>
      exact ih t' (complete_preserves_done t t' rid result id value h hc)
    | none =>
      exact ih t h

theorem replay_append (t : Table) (first second : List (Nat × Nat)) :
    replay t (first ++ second) = replay (replay t first) second := by
  induction first generalizing t with
  | nil => simp [replay]
  | cons pair rest ih =>
    obtain ⟨id, result⟩ := pair
    simp [replay]
    cases hc : complete t id result with
    | some t' =>
      exact ih t'
    | none =>
      exact ih t

theorem complete_of_pending (t : Table) (id result : Nat)
    (h : lookup t id = some Entry.pending) : ∃ t', complete t id result = some t' := by
  induction t with
  | nil => simp [lookup] at h
  | cons pair rest ih =>
    obtain ⟨key, entry⟩ := pair
    by_cases hkey : key = id
    · subst hkey
      cases entry with
      | pending => exact ⟨(key, Entry.done result) :: rest, by simp [complete]⟩
      | done old =>
        rw [lookup_cons_same] at h
        cases h
    · rw [lookup_cons_other key id entry rest hkey] at h
      obtain ⟨rest', hrest⟩ := ih h
      exact ⟨(key, entry) :: rest', by simp [complete, hkey, hrest]⟩

theorem complete_preserves_absent (t t' : Table) (id result absent : Nat)
    (h : complete t id result = some t') (hlook : lookup t absent = none) :
    lookup t' absent = none := by
  by_cases heq : id = absent
  · subst heq
    have hpending := (complete_success t t' id result h).1
    rw [hlook] at hpending
    cases hpending
  · rw [lookup_complete_other t id absent result t' heq h]
    exact hlook

theorem replay_preserves_absent (t : Table) (log : List (Nat × Nat)) (absent : Nat)
    (h : lookup t absent = none) : lookup (replay t log) absent = none := by
  induction log generalizing t with
  | nil => simpa [replay] using h
  | cons pair rest ih =>
    obtain ⟨id, result⟩ := pair
    simp [replay]
    cases hc : complete t id result with
    | some t' => exact ih t' (complete_preserves_absent t t' id result absent hc h)
    | none => exact ih t h

theorem complete_none_after_replay (t : Table) (log : List (Nat × Nat)) (id result : Nat)
    (h : complete t id result = none) : complete (replay t log) id result = none := by
  cases hlook : lookup t id with
  | none =>
    exact complete_absent (replay t log) id result
      (replay_preserves_absent t log id hlook)
  | some entry =>
    cases entry with
    | pending =>
      obtain ⟨t', ht'⟩ := complete_of_pending t id result hlook
      rw [ht'] at h
      cases h
    | done value =>
      exact complete_done_none (replay t log) id value result
        (replay_preserves_done t log id value hlook)

theorem replay_idempotent (t : Table) (log : List (Nat × Nat)) :
    replay (replay t log) log = replay t log := by
  induction log generalizing t with
  | nil => rfl
  | cons pair rest ih =>
    obtain ⟨id, result⟩ := pair
    simp [replay]
    cases hc : complete t id result with
    | some t' =>
      have htwice := complete_twice t t' id result result hc
      have hnone := complete_none_after_replay t' rest id result htwice
      simp [hnone]
      exact ih t'
    | none =>
      have hnone := complete_none_after_replay t rest id result hc
      simp [hnone]
      exact ih t

theorem replay_after_crash (t : Table) (front rest : List (Nat × Nat)) :
    replay (replay t front) (front ++ rest) = replay (replay t front) rest := by
  rw [replay_append, replay_idempotent]

inductive Query where
  | complete (result : Nat)
  | inProgress
  | notFound
deriving Repr, DecidableEq

def query (t : Table) (id : Nat) : Query :=
  match lookup t id with
  | none => Query.notFound
  | some Entry.pending => Query.inProgress
  | some (Entry.done result) => Query.complete result

theorem query_absent (t : Table) (id : Nat) (h : lookup t id = none) :
    query t id = Query.notFound := by
  simp [query, h]

theorem query_pending (t : Table) (id : Nat) (h : lookup t id = some Entry.pending) :
    query t id = Query.inProgress := by
  simp [query, h]

theorem query_done (t : Table) (id result : Nat)
    (h : lookup t id = some (Entry.done result)) :
    query t id = Query.complete result := by
  simp [query, h]

theorem query_begin_new (t t' : Table) (id : Nat) (h : begin t id = some t') :
    query t' id = Query.inProgress := by
  exact query_pending t' id (begin_success t t' id h).2

theorem query_complete_result (t t' : Table) (id result : Nat)
    (h : complete t id result = some t') : query t' id = Query.complete result := by
  exact query_done t' id result (complete_success t t' id result h).2

theorem query_replay_done (t : Table) (log : List (Nat × Nat)) (id result : Nat)
    (h : lookup t id = some (Entry.done result)) :
    query (replay t log) id = Query.complete result := by
  exact query_done (replay t log) id result (replay_preserves_done t log id result h)

end RecoveryDedup
end Formal
