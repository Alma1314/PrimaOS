import Formal.Incarnation

/-! R5 authority-slot realization model.

    This module models the kernel's concrete representation of COSIR §4/§6.2
    capability authority:

    * a capability token is a `(slot, generation)` `Handle` (physical slot may be
      reused after release, generation bumps on release and never resets; 0 is
      the permanent retirement marker);
    * the logical CDT id is a separate monotone `capId`, so `parent < child`
      (§4.2) survives slot reuse (`ISSUE-CAP-004` mapping in `bootstrap.rs`);
    * `authorize` and `derive`/`drop`/`revoke` classify failures as
      `noSuch | stale | notHolder | targetDead | missingRight |
       rightsEscalation | structural | capacity`;
    * every failed operation returns the *original* table unchanged
      (COSIR §6.2 failure atomicity).

    Kernel check order is mirrored: `authorize` tests target liveness before the
    holder (matching `BootstrapState::authorize`), while `derive` tests the
    holder before target liveness (matching `BootstrapState::derive_capability`).
    COSIR §6.2 allows any applicable error when several preconditions fail, so
    this priority difference is a recorded, admissible deviation rather than a
    contract violation. -/

namespace Formal.AuthoritySlot

abbrev Handle := Formal.Incarnation.Handle

/-- Bit-0 authority for `Right::Derive` matching the Rust mapping. -/
def deriveRight : Nat := 1

/-- `u32::MAX`: the last generation before permanent retirement. -/
def maxGeneration : Nat := 2 ^ 32 - 1

inductive Err where
  | noSuch
  | stale
  | notHolder
  | targetDead
  | missingRight
  | rightsEscalation
  | structural
  | capacity
deriving DecidableEq, Repr

/-- One live/released capability slot with its immutable record fields. -/
structure Entry where
  gen : Nat
  live : Bool
  holder : Nat
  targetAlive : Bool
  rights : Nat
  /-- §4.2 monotone logical CapId; never reused even when `slot` is. -/
  capId : Nat
  parentCap : Option Nat
deriving Repr, DecidableEq

abbrev Table := Nat → Entry

def emptyEntry : Entry :=
  { gen := 1, live := false, holder := 0, targetAlive := false, rights := 0,
    capId := 0, parentCap := none }

def emptyTable : Table := fun _ => emptyEntry

def classify (t : Table) (h : Handle) : Except Err Unit :=
  if (t h.slot).live = false then
    Except.error .noSuch
  else if (t h.slot).gen ≠ h.gen then
    Except.error .stale
  else
    Except.ok ()

/-- Authorization query (kernel `BootstrapState::authorize` order). -/
def authorize (t : Table) (caller right : Nat) (h : Handle) : Except Err Unit :=
  if (t h.slot).live = false then
    Except.error .noSuch
  else if (t h.slot).gen ≠ h.gen then
    Except.error .stale
  else if (t h.slot).targetAlive = false then
    Except.error .targetDead
  else if (t h.slot).holder ≠ caller then
    Except.error .notHolder
  else if (right &&& (t h.slot).rights) ≠ right then
    Except.error .missingRight
  else
    Except.ok ()

/-- Release: bump generation, clear liveness, drop holder; `u32::MAX` retires. -/
def retireEntry (e : Entry) : Entry :=
  { e with gen := if e.gen < maxGeneration then e.gen + 1 else 0,
           live := false, holder := 0 }

/-- `cap_derive` (kernel `BootstrapState::derive_capability` order), with an
    explicit destination slot and monotone next `capId`. All failure branches
    return the input table unchanged. -/
def derive (t : Table) (caller requested slot nextCap : Nat) (parent : Handle) :
    Table × Except Err Handle :=
  let p := t parent.slot
  if p.live = false then
    (t, Except.error .noSuch)
  else if p.gen ≠ parent.gen then
    (t, Except.error .stale)
  else if p.holder ≠ caller then
    (t, Except.error .notHolder)
  else if p.targetAlive = false then
    (t, Except.error .targetDead)
  else if (deriveRight &&& p.rights) ≠ deriveRight then
    (t, Except.error .missingRight)
  else if (requested &&& p.rights) ≠ requested then
    (t, Except.error .rightsEscalation)
  else if (t slot).live = true then
    (t, Except.error .capacity)
  else if (t slot).gen = 0 then
    (t, Except.error .capacity)
  else
    let h : Handle := { slot := slot, gen := (t slot).gen }
    let child : Entry :=
      { gen := (t slot).gen, live := true, holder := caller,
        targetAlive := p.targetAlive, rights := requested,
        capId := nextCap, parentCap := some p.capId }
    (fun i => if i = slot then child else t i, Except.ok h)

/-- `cap_drop` (COSIR §4.5): single holder position, structural guard, no
    propagation to children. Failure returns the input table unchanged. -/
def drop (t : Table) (caller : Nat) (structural : Handle → Bool) (h : Handle) :
    Table × Except Err Unit :=
  if (t h.slot).live = false then
    (t, Except.error .noSuch)
  else if (t h.slot).gen ≠ h.gen then
    (t, Except.error .stale)
  else if (t h.slot).holder ≠ caller then
    (t, Except.error .notHolder)
  else if structural h = true then
    (t, Except.error .structural)
  else
    (fun i => if i = h.slot then retireEntry (t i) else t i, Except.ok ())

/-- Retirement of a precomputed revocation domain (subtree membership comes
    from the `Formal.Revoke` / kernel `revoke_subtree` layer). -/
def retireWhere (t : Table) (doomed : Nat → Bool) : Table :=
  fun i => if (doomed i && (t i).live) = true then retireEntry (t i) else t i

/-- `revoke` outer gate (kernel `revoke_capability`): root live, holder match,
    structural guard. Container positions are *not* rewritten; they retain the
    old handle, which no longer classifies as live. -/
def revoke (t : Table) (caller : Nat) (structural : Handle → Bool)
    (doomed : Nat → Bool) (root : Handle) : Table × Except Err Unit :=
  if (t root.slot).live = false then
    (t, Except.error .noSuch)
  else if (t root.slot).gen ≠ root.gen then
    (t, Except.error .stale)
  else if (t root.slot).holder ≠ caller then
    (t, Except.error .notHolder)
  else if structural root = true then
    (t, Except.error .structural)
  else
    (retireWhere t doomed, Except.ok ())

/-! ## Authorization outcomes -/

theorem authorize_ok (t : Table) (caller right : Nat) (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen)
    (htarget : (t h.slot).targetAlive = true)
    (hholder : (t h.slot).holder = caller)
    (hright : right &&& (t h.slot).rights = right) :
    authorize t caller right h = Except.ok () := by
  unfold authorize
  simp [hlive, hgen, htarget, hholder, hright]

theorem authorize_free (t : Table) (caller right : Nat) (h : Handle)
    (hlive : (t h.slot).live = false) :
    authorize t caller right h = Except.error .noSuch := by
  unfold authorize
  simp [hlive]

theorem authorize_stale (t : Table) (caller right : Nat) (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen ≠ h.gen) :
    authorize t caller right h = Except.error .stale := by
  unfold authorize
  simp [hlive, hgen]

theorem authorize_dead_target (t : Table) (caller right : Nat) (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen)
    (htarget : (t h.slot).targetAlive = false) :
    authorize t caller right h = Except.error .targetDead := by
  unfold authorize
  simp [hlive, hgen, htarget]

theorem authorize_wrong_holder (t : Table) (caller right : Nat) (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen)
    (htarget : (t h.slot).targetAlive = true)
    (hholder : (t h.slot).holder ≠ caller) :
    authorize t caller right h = Except.error .notHolder := by
  unfold authorize
  simp [hlive, hgen, htarget, hholder]

theorem authorize_missing_right (t : Table) (caller right : Nat) (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen)
    (htarget : (t h.slot).targetAlive = true)
    (hholder : (t h.slot).holder = caller)
    (hright : right &&& (t h.slot).rights ≠ right) :
    authorize t caller right h = Except.error .missingRight := by
  unfold authorize
  simp [hlive, hgen, htarget, hholder, hright]

/-! ## Derive: success, failure atomicity, capacity and ordering -/

theorem derive_failure_preserves (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle) (e : Err)
    (h : (derive t caller requested slot nextCap parent).2 = Except.error e) :
    (derive t caller requested slot nextCap parent).1 = t := by
  unfold derive at h
  unfold derive
  repeat (first | split | simp_all)

theorem derive_ok_handle (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle)
    (hlive : (t parent.slot).live = true) (hgen : (t parent.slot).gen = parent.gen)
    (hholder : (t parent.slot).holder = caller)
    (htarget : (t parent.slot).targetAlive = true)
    (hder : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested)
    (hslot : (t slot).live = false) (hret : (t slot).gen ≠ 0) :
    (derive t caller requested slot nextCap parent).2 =
      Except.ok { slot := slot, gen := (t slot).gen } := by
  unfold derive
  simp [hlive, hgen, hholder, htarget, hder, hsub, hslot, hret]

theorem derive_ok_marks_slot (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle)
    (hlive : (t parent.slot).live = true) (hgen : (t parent.slot).gen = parent.gen)
    (hholder : (t parent.slot).holder = caller)
    (htarget : (t parent.slot).targetAlive = true)
    (hder : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested)
    (hslot : (t slot).live = false) (hret : (t slot).gen ≠ 0) :
    (derive t caller requested slot nextCap parent).1 slot =
      { gen := (t slot).gen, live := true, holder := caller,
        targetAlive := true, rights := requested,
        capId := nextCap, parentCap := some (t parent.slot).capId } := by
  unfold derive
  simp [hlive, hgen, hholder, htarget, hder, hsub, hslot, hret]

theorem derive_ok_preserves_other (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle) (i : Nat) (hne : i ≠ slot)
    (hlive : (t parent.slot).live = true) (hgen : (t parent.slot).gen = parent.gen)
    (hholder : (t parent.slot).holder = caller)
    (htarget : (t parent.slot).targetAlive = true)
    (hder : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested)
    (hslot : (t slot).live = false) (hret : (t slot).gen ≠ 0) :
    (derive t caller requested slot nextCap parent).1 i = t i := by
  unfold derive
  simp [hlive, hgen, hholder, htarget, hder, hsub, hslot, hret, hne]

theorem derive_child_cap_id_ordered (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle)
    (hlive : (t parent.slot).live = true) (hgen : (t parent.slot).gen = parent.gen)
    (hholder : (t parent.slot).holder = caller)
    (htarget : (t parent.slot).targetAlive = true)
    (hder : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested)
    (hslot : (t slot).live = false) (hret : (t slot).gen ≠ 0)
    (hord : (t parent.slot).capId < nextCap) :
    ((derive t caller requested slot nextCap parent).1 slot).parentCap =
        some (t parent.slot).capId ∧
      (t parent.slot).capId <
        ((derive t caller requested slot nextCap parent).1 slot).capId := by
  rw [derive_ok_marks_slot t caller requested slot nextCap parent hlive hgen hholder
    htarget hder hsub hslot hret]
  exact ⟨rfl, hord⟩

theorem derive_occupied_slot_rejected (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle)
    (hlive : (t parent.slot).live = true) (hgen : (t parent.slot).gen = parent.gen)
    (hholder : (t parent.slot).holder = caller)
    (htarget : (t parent.slot).targetAlive = true)
    (hder : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested)
    (hslot : (t slot).live = true) :
    derive t caller requested slot nextCap parent = (t, Except.error .capacity) := by
  unfold derive
  simp [hlive, hgen, hholder, htarget, hder, hsub, hslot]

theorem derive_retired_slot_rejected (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle)
    (hlive : (t parent.slot).live = true) (hgen : (t parent.slot).gen = parent.gen)
    (hholder : (t parent.slot).holder = caller)
    (htarget : (t parent.slot).targetAlive = true)
    (hder : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested)
    (hslot : (t slot).live = false) (hret : (t slot).gen = 0) :
    derive t caller requested slot nextCap parent = (t, Except.error .capacity) := by
  unfold derive
  simp [hlive, hgen, hholder, htarget, hder, hsub, hslot, hret]

/-- A successful derive cannot hit the shared `next_cap_id` on a live slot or a
    retired slot: both return `capacity` with the table unchanged. -/
theorem derive_capacity_is_atomic (t : Table) (caller requested slot nextCap : Nat)
    (parent : Handle) (e : Err)
    (h : (derive t caller requested slot nextCap parent).2 = Except.error e) :
    (derive t caller requested slot nextCap parent).1 = t ∧
      (derive t caller requested slot nextCap parent).2 = Except.error e :=
  ⟨derive_failure_preserves t caller requested slot nextCap parent e h, h⟩

/-! ## Drop and slot reuse -/

theorem drop_failure_preserves (t : Table) (caller : Nat) (structural : Handle → Bool)
    (h : Handle) (e : Err)
    (he : (drop t caller structural h).2 = Except.error e) :
    (drop t caller structural h).1 = t := by
  unfold drop at he
  unfold drop
  repeat (first | split | simp_all)

theorem drop_ok_clears_slot (t : Table) (caller : Nat) (structural : Handle → Bool)
    (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen)
    (hholder : (t h.slot).holder = caller) (hstruct : structural h = false) :
    (drop t caller structural h).2 = Except.ok () ∧
      (drop t caller structural h).1 h.slot = retireEntry (t h.slot) ∧
      ∀ i, i ≠ h.slot → (drop t caller structural h).1 i = t i := by
  unfold drop
  refine ⟨?_, ?_, ?_⟩
  · simp [hlive, hgen, hholder, hstruct]
  · simp [hlive, hgen, hholder, hstruct]
  · intro i hne
    simp [hlive, hgen, hholder, hstruct, hne]

theorem retireEntry_not_live (e : Entry) : (retireEntry e).live = false := by
  unfold retireEntry; rfl

theorem retireEntry_gen (e : Entry) :
    (retireEntry e).gen = if e.gen < maxGeneration then e.gen + 1 else 0 := by
  unfold retireEntry; rfl

theorem retireEntry_gen_of_lt {e : Entry} (h : e.gen < maxGeneration) :
    (retireEntry e).gen = e.gen + 1 := by
  unfold retireEntry; simp [h]

theorem retireEntry_gen_of_max {e : Entry} (h : ¬ e.gen < maxGeneration) :
    (retireEntry e).gen = 0 := by
  unfold retireEntry; simp [h]

theorem drop_structural_rejected (t : Table) (caller : Nat) (structural : Handle → Bool)
    (h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen)
    (hholder : (t h.slot).holder = caller) (hstruct : structural h = true) :
    drop t caller structural h = (t, Except.error .structural) := by
  unfold drop
  simp [hlive, hgen, hholder, hstruct]

/-- After a successful derive, any old handle for that slot with a different
    generation classifies as stale (slot reuse never revives old tokens). -/
theorem derive_makes_old_generation_stale (t : Table) (caller requested slot nextCap : Nat)
    (parent old : Handle) (hlive : (t parent.slot).live = true)
    (hgen : (t parent.slot).gen = parent.gen) (hholder : (t parent.slot).holder = caller)
    (htarget : (t parent.slot).targetAlive = true)
    (hder : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested)
    (hslot : (t slot).live = false) (hret : (t slot).gen ≠ 0)
    (holdslot : old.slot = slot) (holdgen : old.gen ≠ (t slot).gen) :
    classify (derive t caller requested slot nextCap parent).1 old = Except.error .stale := by
  have hnew : (derive t caller requested slot nextCap parent).1 slot =
      { gen := (t slot).gen, live := true, holder := caller,
        targetAlive := true, rights := requested,
        capId := nextCap, parentCap := some (t parent.slot).capId } :=
    derive_ok_marks_slot t caller requested slot nextCap parent hlive hgen hholder
      htarget hder hsub hslot hret
  unfold classify
  rw [holdslot, hnew]
  have holdgen' : (t slot).gen ≠ old.gen := Ne.symm holdgen
  simp [holdgen']

/-- A dropped slot with a non-exhausted generation can be reallocated, yields
    generation + 1, and rejects the old handle as stale while accepting the new. -/
theorem drop_then_reuse_generation (t : Table) (caller requested nextCap : Nat)
    (structural : Handle → Bool) (parent h : Handle)
    (hlive : (t h.slot).live = true) (hgen : (t h.slot).gen = h.gen)
    (hholder : (t h.slot).holder = caller) (hstruct : structural h = false)
    (hgen_lt : (t h.slot).gen < maxGeneration)
    (hparent_slot : parent.slot ≠ h.slot)
    (hparent_live : (t parent.slot).live = true)
    (hparent_gen : (t parent.slot).gen = parent.gen)
    (hparent_holder : (t parent.slot).holder = caller)
    (hparent_target : (t parent.slot).targetAlive = true)
    (hparent_der : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hsub : requested &&& (t parent.slot).rights = requested) :
    let after := (drop t caller structural h).1
    let reused := derive after caller requested h.slot nextCap parent
    (after h.slot).gen = h.gen + 1 ∧
      reused.2 = Except.ok { slot := h.slot, gen := h.gen + 1 } ∧
      classify reused.1 h = Except.error .stale ∧
      authorize reused.1 caller requested h = Except.error .stale := by
  intro after reused
  have hdrop := drop_ok_clears_slot t caller structural h hlive hgen hholder hstruct
  have hcomp : after h.slot = retireEntry (t h.slot) := hdrop.2.1
  have hother : ∀ i, i ≠ h.slot → after i = t i := hdrop.2.2
  have hgen_after : (after h.slot).gen = h.gen + 1 := by
    rw [hcomp, retireEntry_gen_of_lt (hgen ▸ hgen_lt)]
    exact congrArg (· + 1) hgen
  have hlive_after : (after h.slot).live = false := by
    rw [hcomp]; exact retireEntry_not_live _
  have hret_after : (after h.slot).gen ≠ 0 := by
    rw [hgen_after]; exact Nat.succ_ne_zero h.gen
  have hparent_after : after parent.slot = t parent.slot :=
    hother parent.slot hparent_slot
  have hp_live : (after parent.slot).live = true := by rw [hparent_after]; exact hparent_live
  have hp_gen : (after parent.slot).gen = parent.gen := by
    rw [hparent_after]; exact hparent_gen
  have hp_holder : (after parent.slot).holder = caller := by
    rw [hparent_after]; exact hparent_holder
  have hp_target : (after parent.slot).targetAlive = true := by
    rw [hparent_after]; exact hparent_target
  have hp_der : deriveRight &&& (after parent.slot).rights = deriveRight := by
    rw [hparent_after]; exact hparent_der
  have hp_sub : requested &&& (after parent.slot).rights = requested := by
    rw [hparent_after]; exact hsub
  have hreuse_ok : reused.2 = Except.ok { slot := h.slot, gen := h.gen + 1 } := by
    dsimp only [reused]
    rw [derive_ok_handle after caller requested h.slot nextCap parent
      hp_live hp_gen hp_holder hp_target hp_der hp_sub hlive_after hret_after]
    rw [hgen_after]
  have hstale : classify reused.1 h = Except.error .stale := by
    dsimp only [reused]
    exact derive_makes_old_generation_stale after caller requested h.slot nextCap
      parent h hp_live hp_gen hp_holder hp_target hp_der hp_sub
      hlive_after hret_after rfl (by rw [hgen_after]; omega)
  have hstale_auth : authorize reused.1 caller requested h = Except.error .stale := by
    have hmark := derive_ok_marks_slot after caller requested h.slot nextCap parent
      hp_live hp_gen hp_holder hp_target hp_der hp_sub hlive_after hret_after
    have hlive_new : (reused.1 h.slot).live = true := by
      dsimp only [reused]; rw [hmark]
    have hgen_new : (reused.1 h.slot).gen ≠ h.gen := by
      dsimp only [reused]; rw [hmark, hgen_after]; omega
    exact authorize_stale reused.1 caller requested h hlive_new hgen_new
  exact ⟨hgen_after, hreuse_ok, hstale, hstale_auth⟩

/-! ## Revocation domain (retained container tokens cannot authorize) -/

theorem retireWhere_outside (t : Table) (doomed : Nat → Bool) (i : Nat)
    (h : ¬ (doomed i = true ∧ (t i).live = true)) :
    retireWhere t doomed i = t i := by
  unfold retireWhere
  have hb : (doomed i && (t i).live) = false := by
    cases hd : doomed i <;> cases hl : (t i).live <;> simp_all
  simp [hb]

theorem retireWhere_live_false (t : Table) (doomed : Nat → Bool) (i : Nat)
    (hlive : (t i).live = false) :
    retireWhere t doomed i = t i := by
  apply retireWhere_outside
  simp [hlive]

theorem retireWhere_retires (t : Table) (doomed : Nat → Bool) (i : Nat)
    (hd : doomed i = true) (hl : (t i).live = true) :
    retireWhere t doomed i = retireEntry (t i) := by
  unfold retireWhere
  simp [hd, hl]

theorem revoke_success (t : Table) (caller : Nat)
    (structural : Handle → Bool) (doomed : Nat → Bool) (root : Handle)
    (hlive : (t root.slot).live = true) (hgen : (t root.slot).gen = root.gen)
    (hholder : (t root.slot).holder = caller) (hstruct : structural root = false) :
    revoke t caller structural doomed root = (retireWhere t doomed, Except.ok ()) := by
  unfold revoke
  simp [hlive, hgen, hholder, hstruct]

theorem revoke_retires_root_authority (t : Table) (caller right : Nat)
    (structural : Handle → Bool) (doomed : Nat → Bool) (root : Handle)
    (hlive : (t root.slot).live = true) (hgen : (t root.slot).gen = root.gen)
    (hholder : (t root.slot).holder = caller) (hstruct : structural root = false)
    (hd : doomed root.slot = true) :
    (revoke t caller structural doomed root).2 = Except.ok () ∧
      authorize (revoke t caller structural doomed root).1 caller right root =
        Except.error .noSuch := by
  rw [revoke_success t caller structural doomed root hlive hgen hholder hstruct]
  dsimp only
  constructor
  · rfl
  · unfold authorize
    rw [retireWhere_retires t doomed root.slot hd hlive, retireEntry_not_live]
    simp

theorem revoke_container_token_rejected (t : Table) (caller right : Nat)
    (structural : Handle → Bool) (doomed : Nat → Bool) (root retained : Handle)
    (hlive : (t root.slot).live = true) (hgen : (t root.slot).gen = root.gen)
    (hholder : (t root.slot).holder = caller) (hstruct : structural root = false)
    (hd : doomed root.slot = true) (hsame : retained.slot = root.slot) :
    authorize (revoke t caller structural doomed root).1 caller right retained =
      Except.error .noSuch := by
  rw [revoke_success t caller structural doomed root hlive hgen hholder hstruct]
  dsimp only
  unfold authorize
  rw [hsame, retireWhere_retires t doomed root.slot hd hlive, retireEntry_not_live]
  simp

theorem revoke_preserves_outside (t : Table) (caller : Nat)
    (structural : Handle → Bool) (doomed : Nat → Bool) (root : Handle) (i : Nat)
    (hlive : (t root.slot).live = true) (hgen : (t root.slot).gen = root.gen)
    (hholder : (t root.slot).holder = caller) (hstruct : structural root = false)
    (hkeep : ¬ (doomed i = true ∧ (t i).live = true)) :
    (revoke t caller structural doomed root).1 i = t i := by
  rw [revoke_success t caller structural doomed root hlive hgen hholder hstruct]
  exact retireWhere_outside t doomed i hkeep

/-- Once the last generation is revoked, the slot is permanently retired: an
    allocation into it fails with `capacity` and leaves the table unchanged. -/
theorem revoked_exhausted_slot_capacity (t : Table) (doomed : Nat → Bool) (slot : Nat)
    (hd : doomed slot = true) (hl : (t slot).live = true)
    (hmax : (t slot).gen = maxGeneration)
    (caller requested nextCap : Nat) (parent : Handle)
    (hp_live : (t parent.slot).live = true) (hp_gen : (t parent.slot).gen = parent.gen)
    (hp_holder : (t parent.slot).holder = caller)
    (hp_target : (t parent.slot).targetAlive = true)
    (hp_der : deriveRight &&& (t parent.slot).rights = deriveRight)
    (hp_sub : requested &&& (t parent.slot).rights = requested)
    (hp_not_doomed : doomed parent.slot = false) :
    derive (retireWhere t doomed) caller requested slot nextCap parent =
      (retireWhere t doomed, Except.error .capacity) := by
  have hret := retireWhere_retires t doomed slot hd hl
  have hlive : (retireWhere t doomed slot).live = false := by
    rw [hret]; exact retireEntry_not_live _
  have hgen : (retireWhere t doomed slot).gen = 0 := by
    rw [hret, retireEntry_gen_of_max (by rw [hmax]; simp [maxGeneration])]
  have hp : retireWhere t doomed parent.slot = t parent.slot :=
    retireWhere_outside t doomed parent.slot (by simp [hp_not_doomed])
  exact derive_retired_slot_rejected (retireWhere t doomed) caller requested slot nextCap
    parent (by rw [hp]; exact hp_live) (by rw [hp]; exact hp_gen)
    (by rw [hp]; exact hp_holder) (by rw [hp]; exact hp_target)
    (by rw [hp]; exact hp_der) (by rw [hp]; exact hp_sub) hlive hgen

/-! ## Executable anchors (paired with host/kernel tests) -/

def rootTable : Table :=
  fun i => if i = 1 then
    { gen := 1, live := true, holder := 7, targetAlive := true,
      rights := 7, capId := 1, parentCap := none }
  else emptyEntry

def noStructural : Handle → Bool := fun _ => false

#eval authorize rootTable 7 1 { slot := 1, gen := 1 }            -- ok ()
#eval authorize rootTable 8 1 { slot := 1, gen := 1 }            -- error notHolder
#eval authorize rootTable 7 8 { slot := 1, gen := 1 }            -- error missingRight
#eval authorize emptyTable 7 1 { slot := 1, gen := 1 }           -- error noSuch

def derived := derive rootTable 7 3 2 2 { slot := 1, gen := 1 }
#eval derived.2                                                -- ok {slot 2, gen 1}
def derivedHandle : Handle := { slot := 2, gen := 1 }
def dropped := drop derived.1 7 noStructural derivedHandle
#eval dropped.2                                                -- ok ()
def reused := derive dropped.1 7 3 2 3 { slot := 1, gen := 1 }
#eval reused.2                                                 -- ok {slot 2, gen 2}
#eval authorize reused.1 7 1 { slot := 2, gen := 1 }            -- error stale
#eval authorize reused.1 7 1 { slot := 2, gen := 2 }            -- ok ()

def revoked := revoke rootTable 7 noStructural (fun i => i == 1) { slot := 1, gen := 1 }
#eval revoked.2                                                -- ok ()
#eval authorize revoked.1 7 1 { slot := 1, gen := 1 }           -- error noSuch
#eval (derive rootTable 7 3 1 2 { slot := 1, gen := 1 }).2    -- error capacity (live slot)

end Formal.AuthoritySlot
