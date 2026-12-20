/-! 7-D selective-revocation lifecycle reference model: capability slot
    generations, retired container handles, Task incarnation cookies and
    authenticated session selection.

    The kernel frees a revoked/released capability slot by bumping its
    generation and clearing `live`; a later allocation reuses the same slot with
    the bumped generation. Task cookies are `(generation, id)`, and a reused
    Task id gets a fresh generation. Session client entries are keyed by the
    Task id but validated against the full cookie, so a dead client entry must
    be retired before a new Task with the same id can register, and the old
    cookie can never select the replacement.

    Not modeled: subtree traversal (`Formal.Revoke`), audit capacity, per-process
    session budget, owner-slot table, Gate requests, TLB and DMA quiescence. -/

namespace Formal.Incarnation

/-- Handle identity `(slot, generation)`. -/
structure Handle where
  slot : Nat
  gen : Nat
deriving Repr, DecidableEq

/-- One capability slot. A freed slot is `live = false` and its generation is
    already incremented for the next allocation. -/
structure Slot where
  gen : Nat
  live : Bool
  holder : Nat
deriving Repr, DecidableEq

abbrev Table := Nat → Slot

def emptySlot : Slot := { gen := 1, live := false, holder := 0 }

def emptyTable : Table := fun _ => emptySlot

/-- Check a handle under a table: live, same generation and held by `holder`. -/
def check (t : Table) (h : Handle) (holder : Nat) : Bool :=
  decide ((t h.slot).live = true ∧ (t h.slot).gen = h.gen ∧ (t h.slot).holder = holder)

/-- Allocate `slot` with its current generation for `holder`. -/
def alloc (t : Table) (slot holder : Nat) : Table × Handle :=
  let g := (t slot).gen
  let h : Handle := { slot := slot, gen := g }
  let t' : Table := fun i =>
    if i = slot then { gen := g, live := true, holder := holder } else t i
  (t', h)

/-- Retire the slot if `h` is the live handle there: bump the generation, clear
    `live` and drop the holder. A stale handle leaves the slot unchanged. -/
def freeSlot (t : Table) (h : Handle) : Table :=
  fun i =>
    if i = h.slot ∧ (t i).live = true ∧ (t i).gen = h.gen then
      { gen := (t i).gen + 1, live := false, holder := 0 }
    else t i

theorem freeSlot_at_live (t : Table) (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen) :
    freeSlot t h h.slot = { gen := h.gen + 1, live := false, holder := 0 } := by
  unfold freeSlot
  simp [hlive, hgen]

/-- Container entry retaining a possibly retired handle. -/
structure Container where
  token : Handle
  present : Bool
deriving Repr, DecidableEq

/-- Releasing a container entry only removes the entry; it never mutates the
    capability table or revives the token. -/
def release (c : Container) : Container := { c with present := false }

theorem alloc_check (t : Table) (slot holder : Nat) :
    check (alloc t slot holder).1 (alloc t slot holder).2 holder = true := by
  simp [check, alloc]

theorem alloc_slot_generation (t : Table) (slot holder : Nat) :
    (alloc t slot holder).2.gen = (t slot).gen := rfl

theorem freed_handle_rejected (t : Table) (h : Handle) (holder : Nat) :
    check (freeSlot t h) h holder = false := by
  unfold check freeSlot
  by_cases hlive : (t h.slot).live = true
  · by_cases hgen : (t h.slot).gen = h.gen
    · simp [hlive, hgen]
    · simp [hlive, hgen]
  · simp [hlive]

theorem free_other_slot_preserved (t : Table) (h : Handle) (i : Nat)
    (hne : i ≠ h.slot) : freeSlot t h i = t i := by
  unfold freeSlot
  simp [hne]

theorem free_idempotent (t : Table) (h : Handle) :
    freeSlot (freeSlot t h) h = freeSlot t h := by
  funext i
  by_cases hi : i = h.slot ∧ (t i).live = true ∧ (t i).gen = h.gen
  · rcases hi with ⟨rfl, hlive, hgen⟩
    unfold freeSlot
    simp [hlive, hgen]
  · have hnot : ¬(i = h.slot ∧ (t i).live = true ∧ (t i).gen = h.gen) := hi
    simp [freeSlot, hnot]

theorem free_then_alloc_no_revival (t : Table) (slot h0 h1 : Nat) :
    let first := alloc t slot h0
    let afterFree := freeSlot first.1 first.2
    let second := alloc afterFree slot h1
    second.2.gen = first.2.gen + 1 ∧
      check second.1 second.2 h1 = true ∧
      (∀ holder, check second.1 first.2 holder = false) := by
  intro first afterFree second
  have hfirstlive : (first.1 slot).live = true := by simp [first, alloc]
  have hfirstgen : (first.1 slot).gen = first.2.gen := by simp [first, alloc]
  have hfreed : afterFree slot = { gen := first.2.gen + 1, live := false, holder := 0 } := by
    simp only [afterFree]
    exact freeSlot_at_live first.1 first.2 hfirstlive hfirstgen
  have hgen : second.2.gen = first.2.gen + 1 := by
    simp [second, alloc, hfreed]
  refine ⟨hgen, alloc_check afterFree slot h1, ?_⟩
  intro holder
  have hsecondlive : (second.1 slot).live = true := by simp [second, alloc, hfreed]
  have hsecondgen : (second.1 slot).gen = second.2.gen := by simp [second, alloc, hfreed]
  have hfirstslot : first.2.slot = slot := by simp [first, alloc]
  have hdif : (second.1 first.2.slot).gen ≠ first.2.gen := by
    rw [hfirstslot]
    omega
  unfold check
  simp [hdif]

theorem container_release_keeps_token (c : Container) :
    (release c).token = c.token ∧ (release c).present = false := by
  simp [release]

/-- Task incarnation identity `(generation, id)`, matching `task_cookie`. -/
structure Cookie where
  gen : Nat
  id : Nat
deriving Repr, DecidableEq

abbrev Tasks := Nat → Option Nat

def emptyTasks : Tasks := fun _ => none

/-- Spawn/reuse Task id with a fresh generation. -/ 

def spawn (ts : Tasks) (id gen : Nat) : Tasks × Cookie :=
  let ts' : Tasks := fun i => if i = id then some gen else ts i
  (ts', { gen := gen, id := id })

/-- A cookie denotes a live incarnation iff the table holds exactly its
    generation for that id. -/
def valid (ts : Tasks) (c : Cookie) : Bool :=
  decide (ts c.id = some c.gen)

theorem spawn_valid (ts : Tasks) (id gen : Nat) :
    valid (spawn ts id gen).1 (spawn ts id gen).2 = true := by
  simp [valid, spawn]

theorem reused_task_id_rejects_old_cookie (ts : Tasks) (id oldGen newGen : Nat)
    (hne : oldGen ≠ newGen) :
    valid (spawn ts id newGen).1 { gen := oldGen, id := id } = false := by
  have hsym : newGen ≠ oldGen := Ne.symm hne
  simp [valid, spawn, hsym]

theorem valid_unique_generation (ts : Tasks) (c1 c2 : Cookie)
    (h1 : valid ts c1 = true) (h2 : valid ts c2 = true) (hid : c1.id = c2.id) :
    c1.gen = c2.gen := by
  simp [valid] at h1 h2
  rw [hid] at h1
  rw [h1] at h2
  simpa using Option.some.inj h2

/-- Session client table indexed by Task id; each entry stores the full cookie. -/
structure Client where
  cookie : Cookie
  owner : Nat
deriving Repr, DecidableEq

abbrev Clients := Nat → Option Client

/-- Select a client only when the full authenticated cookie matches. -/
def selectClient (cs : Clients) (c : Cookie) : Option Client :=
  (cs c.id).filter (fun entry => entry.cookie = c)

/-- Register a client: an occupied Task id only accepts the same cookie; a new
    cookie requires the dead entry to be removed first. Mirrors the Store's
    `Sessions::register` slot check. -/
def register (cs : Clients) (c : Cookie) (owner : Nat) : Option Clients :=
  match cs c.id with
  | some old => if old.cookie = c then some cs else none
  | none =>
      some (fun i => if i = c.id then some { cookie := c, owner := owner } else cs i)

/-- Death retirement clears the entry keyed by the dead Task id. -/
def clearClient (cs : Clients) (id : Nat) : Clients :=
  fun i => if i = id then none else cs i

theorem register_rejects_new_cookie_while_old_present (cs : Clients) (old : Client)
    (c : Cookie) (owner : Nat) (hlive : cs c.id = some old) (hne : old.cookie ≠ c) :
    register cs c owner = none := by
  unfold register
  rw [hlive]
  simp [hne]

theorem register_after_death_retires_old_cookie (cs : Clients) (old : Client)
    (cnew : Cookie) (owner : Nat) (_hlive : cs cnew.id = some old)
    (hid : old.cookie.id = cnew.id) (hne : old.cookie ≠ cnew) :
    ∃ cs', register (clearClient cs cnew.id) cnew owner = some cs' ∧
      selectClient cs' old.cookie = none ∧
      selectClient cs' cnew = some { cookie := cnew, owner := owner } := by
  let cs' : Clients := fun i =>
    if i = cnew.id then some { cookie := cnew, owner := owner } else cs i
  have hclear : clearClient cs cnew.id cnew.id = none := by simp [clearClient]
  have hreg : register (clearClient cs cnew.id) cnew owner = some cs' := by
    unfold register
    rw [hclear]
    simp only [cs']
    congr 1
    funext i
    by_cases hi : i = cnew.id
    · simp [hi]
    · simp [clearClient, hi]
  refine ⟨cs', hreg, ?_, ?_⟩
  · unfold selectClient
    have hne' : cnew ≠ old.cookie := fun heq => hne heq.symm
    simp [cs', hid, hne']
  · unfold selectClient
    simp [cs']

theorem select_client_requires_cookie (cs : Clients) (c : Cookie) (entry : Client)
    (h : selectClient cs c = some entry) : entry.cookie = c ∧ cs c.id = some entry := by
  unfold selectClient at h
  simp only [Option.filter_eq_some_iff] at h
  exact ⟨of_decide_eq_true h.2, h.1⟩

end Formal.Incarnation
