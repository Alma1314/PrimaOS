import Lean

/-! Minimal reference model for the DG-5 `Unknown` state.

    A pending request whose effect may or may not have happened is marked
    unknown; only an unknown entry can be settled to done. Pending entries
    cannot be settled directly, and unknown entries never query as complete.
    Concurrency, WAL bytes and the concrete supervisor are not modelled. -/

namespace Formal
namespace RecoveryUnknown

inductive Entry where
  | pending
  | done (result : Nat)
  | unknown
deriving Repr, DecidableEq

abbrev Table := List (Nat × Entry)

def lookup : Table → Nat → Option Entry
  | [], _ => none
  | (key, entry) :: rest, id =>
      if key = id then some entry else lookup rest id

def markUnknown : Table → Nat → Option Table
  | [], _ => none
  | (key, entry) :: rest, id =>
      if key = id then
        match entry with
        | Entry.pending => some ((key, Entry.unknown) :: rest)
        | _ => none
      else
        (markUnknown rest id).map fun rest' => (key, entry) :: rest'

def settle : Table → Nat → Nat → Option Table
  | [], _, _ => none
  | (key, entry) :: rest, id, result =>
      if key = id then
        match entry with
        | Entry.unknown => some ((key, Entry.done result) :: rest)
        | _ => none
      else
        (settle rest id result).map fun rest' => (key, entry) :: rest'

inductive Query where
  | complete (result : Nat)
  | inProgress
  | unknown
  | notFound
deriving Repr, DecidableEq

def query (t : Table) (id : Nat) : Query :=
  match lookup t id with
  | none => Query.notFound
  | some Entry.pending => Query.inProgress
  | some Entry.unknown => Query.unknown
  | some (Entry.done result) => Query.complete result

theorem lookup_cons_same (key : Nat) (entry : Entry) (rest : Table) :
    lookup ((key, entry) :: rest) key = some entry := by
  simp [lookup]

theorem lookup_cons_other (key id : Nat) (entry : Entry) (rest : Table)
    (hne : key ≠ id) : lookup ((key, entry) :: rest) id = lookup rest id := by
  simp [lookup, hne]

theorem mark_unknown_success (t t' : Table) (id : Nat)
    (h : markUnknown t id = some t') :
    lookup t id = some Entry.pending ∧ lookup t' id = some Entry.unknown := by
  induction t generalizing t' with
  | nil => simp [markUnknown] at h
  | cons pair rest ih =>
    obtain ⟨key, entry⟩ := pair
    by_cases hkey : key = id
    · subst hkey
      simp [markUnknown] at h
      cases entry with
      | pending =>
        simp at h
        cases h
        constructor <;> simp [lookup]
      | done value => simp at h
      | unknown => simp at h
    · simp [markUnknown, hkey] at h
      cases hstep : markUnknown rest id with
      | none => simp [hstep] at h
      | some rest' =>
        simp [hstep] at h
        cases h
        obtain ⟨hbefore, hafter⟩ := ih rest' hstep
        exact ⟨lookup_cons_other key id entry rest hkey ▸ hbefore,
          lookup_cons_other key id entry rest' hkey ▸ hafter⟩

theorem settle_success (t t' : Table) (id result : Nat)
    (h : settle t id result = some t') :
    lookup t id = some Entry.unknown ∧ lookup t' id = some (Entry.done result) := by
  induction t generalizing t' with
  | nil => simp [settle] at h
  | cons pair rest ih =>
    obtain ⟨key, entry⟩ := pair
    by_cases hkey : key = id
    · subst hkey
      simp [settle] at h
      cases entry with
      | unknown =>
        simp at h
        cases h
        constructor <;> simp [lookup]
      | pending => simp at h
      | done value => simp at h
    · simp [settle, hkey] at h
      cases hstep : settle rest id result with
      | none => simp [hstep] at h
      | some rest' =>
        simp [hstep] at h
        cases h
        obtain ⟨hbefore, hafter⟩ := ih rest' hstep
        exact ⟨lookup_cons_other key id entry rest hkey ▸ hbefore,
          lookup_cons_other key id entry rest' hkey ▸ hafter⟩

theorem settle_pending_none (t : Table) (id result : Nat)
    (h : lookup t id = some Entry.pending) : settle t id result = none := by
  induction t with
  | nil => simp [lookup] at h
  | cons pair rest ih =>
    obtain ⟨key, entry⟩ := pair
    by_cases hkey : key = id
    · subst hkey
      rw [lookup_cons_same] at h
      cases h
      simp [settle]
    · rw [lookup_cons_other key id entry rest hkey] at h
      simp [settle, hkey, ih h]

theorem query_absent (t : Table) (id : Nat) (h : lookup t id = none) :
    query t id = Query.notFound := by
  simp [query, h]

theorem query_pending (t : Table) (id : Nat) (h : lookup t id = some Entry.pending) :
    query t id = Query.inProgress := by
  simp [query, h]

theorem query_unknown (t : Table) (id : Nat) (h : lookup t id = some Entry.unknown) :
    query t id = Query.unknown := by
  simp [query, h]

theorem query_done (t : Table) (id result : Nat)
    (h : lookup t id = some (Entry.done result)) :
    query t id = Query.complete result := by
  simp [query, h]

theorem query_after_mark (t t' : Table) (id : Nat) (h : markUnknown t id = some t') :
    query t' id = Query.unknown := by
  exact query_unknown t' id (mark_unknown_success t t' id h).2

theorem query_after_settle (t t' : Table) (id result : Nat)
    (h : settle t id result = some t') :
    query t' id = Query.complete result := by
  exact query_done t' id result (settle_success t t' id result h).2

end RecoveryUnknown
end Formal
