import Lean

/-! Minimal reference model for DG-5 WAL ordering and crash points.

    A durable log is an append-only list of records.  The record sequence
    number is the list position (the model does not bind the `seq u64`
    field or the PWLG/PWLR byte layout).  A crash keeps only a durable
    prefix; recovery rebuilds the request table and the side-effect ledger
    from that prefix and then replays the remaining records.

    The request table distinguishes `admitted` (Admit without Effect),
    `effected` (Effect without Result), an explicit supervisor `unknown`,
    and `done`.  Query maps a missing request to `notFound`, an admitted
    request to `inProgress`, both effected and unknown requests to
    `unknown`, and a done request to `complete`.

    Side effects are keyed by `ClientRequestId` in a functional ledger, so
    one request id can hold at most one effect by construction; replaying
    the same effect records is proved to be a no-op.  Epochs are monotone
    across appended instance records.  Client confirmation watermarks are
    monotone within an instance and are *not* durable: recovery resets them.

    Not modelled: WAL bytes/CRC, fsync and durability order, incomplete tail
    versus mid-log corruption, multiple concurrent services/clients, real
    Store/FileObject identity, the concrete RequestLog fields, or a Rust
    refinement proof. -/

namespace Formal
namespace RecoveryWAL

/-! ## Durable records, append order and epochs -/

/-- Record kinds mirror the DG-5-1 `kind` byte, with payload fields
    abstracted to opaque naturals. -/
inductive Kind where
  | launch (previous nextSeq : Nat)
  | admit (op argHash : Nat)
  | effect (payload : Nat)
  | result (status value : Nat)
  | ack (cookie nextSeq : Nat)
deriving Repr, DecidableEq

/-- One durable record.  `id = 0` is reserved for `instance` records; the
    `kind` field remains the authoritative discriminator. -/
structure Record where
  epoch : Nat
  id : Nat
  kind : Kind
deriving Repr, DecidableEq

abbrev Log := List Record

/-- The only log growth step: append one record at the tail. -/
def append (log : Log) (r : Record) : Log := log ++ [r]

/-- A crash keeps only the first `n` committed records. -/
def durablePrefix (log : Log) (n : Nat) : Log := log.take n

theorem append_prefix (log : Log) (r : Record) :
    (append log r).take log.length = log := by
  simp [append]

theorem append_getLast (log : Log) (r : Record) :
    (append log r).getLast? = some r := by
  simp [append]

theorem append_length (log : Log) (r : Record) :
    (append log r).length = log.length + 1 := by
  simp [append]

theorem durablePrefix_length (log : Log) :
    durablePrefix log log.length = log := by
  simp [durablePrefix]

theorem durablePrefix_append (front rest : Log) (n : Nat)
    (hn : n ≤ front.length) :
    durablePrefix (front ++ rest) n = durablePrefix front n := by
  simp [durablePrefix, List.take_append_of_le_length hn]

def lastEpoch : Log → Nat
  | [] => 0
  | r :: rest => max r.epoch (lastEpoch rest)

/-- The epoch published by the next successful start. -/
def nextEpoch (log : Log) : Nat := lastEpoch log + 1

theorem epoch_le_lastEpoch (log : Log) (r : Record) (h : r ∈ log) :
    r.epoch ≤ lastEpoch log := by
  induction log with
  | nil => cases h
  | cons s rest ih =>
      rcases List.mem_cons.mp h with hs | hs
      · subst hs
        exact Nat.le_max_left r.epoch (lastEpoch rest)
      · exact Nat.le_trans (ih hs) (Nat.le_max_right s.epoch (lastEpoch rest))

theorem nextEpoch_fresh (log : Log) (r : Record) (h : r ∈ log) :
    r.epoch < nextEpoch log :=
  Nat.lt_succ_of_le (epoch_le_lastEpoch log r h)

theorem nextEpoch_gt (log : Log) : lastEpoch log < nextEpoch log :=
  Nat.lt_succ_self _

theorem lastEpoch_append_eq (log : Log) (r : Record) :
    lastEpoch (append log r) = max (lastEpoch log) r.epoch := by
  induction log with
  | nil => simp [append, lastEpoch]
  | cons s rest ih =>
      have ih' : lastEpoch (rest ++ [r]) = max (lastEpoch rest) r.epoch := ih
      simp only [append, List.cons_append, lastEpoch]
      rw [ih']
      exact (Nat.max_assoc s.epoch (lastEpoch rest) r.epoch).symm

theorem nextEpoch_append_ge (log : Log) (r : Record) :
    nextEpoch log ≤ nextEpoch (append log r) := by
  unfold nextEpoch
  rw [lastEpoch_append_eq]
  exact Nat.succ_le_succ (Nat.le_max_left _ _)

def instanceRecord (epoch previous nextSeq : Nat) : Record :=
  { epoch := epoch, id := 0, kind := Kind.launch previous nextSeq }

/-- Append an instance record with a fresh epoch. -/
def startInstance (log : Log) (nextSeq : Nat) : Log :=
  append log (instanceRecord (nextEpoch log) (lastEpoch log) nextSeq)

theorem startInstance_epoch_strict (log : Log) (nextSeq : Nat) :
    lastEpoch log < lastEpoch (startInstance log nextSeq) := by
  unfold startInstance instanceRecord
  rw [lastEpoch_append_eq]
  simp [nextEpoch]

theorem startInstance_fresh (log : Log) (nextSeq : Nat) (r : Record)
    (h : r ∈ log) :
    r.epoch < lastEpoch (startInstance log nextSeq) :=
  Nat.lt_of_le_of_lt (epoch_le_lastEpoch log r h)
    (startInstance_epoch_strict log nextSeq)

/-! ## Request table rebuilt from log prefixes -/

inductive Entry where
  | admitted (epoch : Nat)
  | effected (epoch : Nat)
  | unknown (epoch : Nat)
  | done (epoch : Nat) (status value : Nat)
deriving Repr, DecidableEq

abbrev Table := List (Nat × Entry)

def lookup : Table → Nat → Option Entry
  | [], _ => none
  | (k, e) :: rest, id => if k = id then some e else lookup rest id

theorem lookup_cons_same (k : Nat) (e : Entry) (rest : Table) :
    lookup ((k, e) :: rest) k = some e := by
  simp [lookup]

theorem lookup_cons_other (k id : Nat) (e : Entry) (rest : Table)
    (hne : k ≠ id) : lookup ((k, e) :: rest) id = lookup rest id := by
  simp [lookup, hne]

/-- Record an Admit; duplicate Admit for the same id is not appended again. -/
def admitEntry (t : Table) (id epoch : Nat) : Table :=
  match lookup t id with
  | none => (id, Entry.admitted epoch) :: t
  | some _ => t

theorem lookup_admitEntry_self (t : Table) (id epoch : Nat) :
    lookup (admitEntry t id epoch) id =
      (match lookup t id with
       | none => some (Entry.admitted epoch)
       | some e => some e) := by
  unfold admitEntry
  cases h : lookup t id with
  | none => simp [lookup]
  | some e => exact h

theorem admitEntry_some (t : Table) (id epoch : Nat) (e : Entry)
    (h : lookup t id = some e) : admitEntry t id epoch = t := by
  unfold admitEntry
  rw [h]

theorem lookup_admitEntry_none (t : Table) (id epoch : Nat)
    (h : lookup t id = none) :
    lookup (admitEntry t id epoch) id = some (Entry.admitted epoch) := by
  unfold admitEntry
  rw [h]
  exact lookup_cons_same id (Entry.admitted epoch) t

theorem lookup_admitEntry_other (t : Table) (id other epoch : Nat)
    (hne : id ≠ other) :
    lookup (admitEntry t id epoch) other = lookup t other := by
  unfold admitEntry
  cases h : lookup t id with
  | none => exact lookup_cons_other id other (Entry.admitted epoch) t hne
  | some e => rfl

/-- First Effect promotes an admitted request; later Effects are ignored. -/
def markEffected : Table → Nat → Nat → Table
  | [], _, _ => []
  | (k, e) :: rest, id, epoch =>
      if k = id then
        match e with
        | Entry.admitted _ => (k, Entry.effected epoch) :: rest
        | _ => (k, e) :: rest
      else (k, e) :: markEffected rest id epoch

theorem lookup_markEffected_self (t : Table) (id epoch : Nat) :
    lookup (markEffected t id epoch) id =
      (match lookup t id with
       | some (Entry.admitted _) => some (Entry.effected epoch)
       | other => other) := by
  induction t with
  | nil => simp [markEffected, lookup]
  | cons pair rest ih =>
      obtain ⟨k, e⟩ := pair
      by_cases hk : k = id
      · subst hk
        cases e <;> simp [markEffected, lookup]
      · simp [markEffected, lookup, hk, ih]

theorem lookup_markEffected_other (t : Table) (id epoch other : Nat)
    (hne : id ≠ other) :
    lookup (markEffected t id epoch) other = lookup t other := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨k, e⟩ := pair
      by_cases hk : k = id
      · subst hk
        cases e <;> simp [markEffected, lookup, hne]
      · by_cases hko : k = other
        · subst hko
          simp [markEffected, lookup, hk]
        · simp [markEffected, lookup, hk, hko, ih]

/-- Supervisor transition: an effected request whose outcome is unknown. -/
def markUnknown : Table → Nat → Nat → Table
  | [], _, _ => []
  | (k, e) :: rest, id, epoch =>
      if k = id then
        match e with
        | Entry.effected _ => (k, Entry.unknown epoch) :: rest
        | _ => (k, e) :: rest
      else (k, e) :: markUnknown rest id epoch

theorem lookup_markUnknown_self (t : Table) (id epoch : Nat) :
    lookup (markUnknown t id epoch) id =
      (match lookup t id with
       | some (Entry.effected _) => some (Entry.unknown epoch)
       | other => other) := by
  induction t with
  | nil => simp [markUnknown, lookup]
  | cons pair rest ih =>
      obtain ⟨k, e⟩ := pair
      by_cases hk : k = id
      · subst hk
        cases e <;> simp [markUnknown, lookup]
      · simp [markUnknown, lookup, hk, ih]

theorem lookup_markUnknown_other (t : Table) (id epoch other : Nat)
    (hne : id ≠ other) :
    lookup (markUnknown t id epoch) other = lookup t other := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨k, e⟩ := pair
      by_cases hk : k = id
      · subst hk
        cases e <;> simp [markUnknown, lookup, hne]
      · by_cases hko : k = other
        · subst hko
          simp [markUnknown, lookup, hk]
        · simp [markUnknown, lookup, hk, hko, ih]

/-- Record a Result; an effected or explicitly unknown request settles to
    `done`.  A done request is never rewritten. -/
def markDone : Table → Nat → Nat → Nat → Nat → Table
  | [], _, _, _, _ => []
  | (k, e) :: rest, id, epoch, status, value =>
      if k = id then
        match e with
        | Entry.effected _ => (k, Entry.done epoch status value) :: rest
        | Entry.unknown _ => (k, Entry.done epoch status value) :: rest
        | _ => (k, e) :: rest
      else (k, e) :: markDone rest id epoch status value

theorem lookup_markDone_self (t : Table) (id epoch status value : Nat) :
    lookup (markDone t id epoch status value) id =
      (match lookup t id with
       | some (Entry.effected _) => some (Entry.done epoch status value)
       | some (Entry.unknown _) => some (Entry.done epoch status value)
       | other => other) := by
  induction t with
  | nil => simp [markDone, lookup]
  | cons pair rest ih =>
      obtain ⟨k, e⟩ := pair
      by_cases hk : k = id
      · subst hk
        cases e <;> simp [markDone, lookup]
      · simp [markDone, lookup, hk, ih]

theorem lookup_markDone_other (t : Table) (id epoch status value other : Nat)
    (hne : id ≠ other) :
    lookup (markDone t id epoch status value) other = lookup t other := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨k, e⟩ := pair
      by_cases hk : k = id
      · subst hk
        cases e <;> simp [markDone, lookup, hne]
      · by_cases hko : k = other
        · subst hko
          simp [markDone, lookup, hk]
        · simp [markDone, lookup, hk, hko, ih]

def stepTable (t : Table) (r : Record) : Table :=
  match r.kind with
  | Kind.launch _ _ => t
  | Kind.admit _ _ => admitEntry t r.id r.epoch
  | Kind.effect _ => markEffected t r.id r.epoch
  | Kind.result status value => markDone t r.id r.epoch status value
  | Kind.ack _ _ => t

/-- Rebuild the request table from a durable log. -/
def rebuild (log : Log) : Table := log.foldl stepTable []

/-- Replay a log suffix over an already recovered table. -/
def replayTable (t : Table) (log : Log) : Table := log.foldl stepTable t

theorem replayTable_append (t : Table) (front rest : Log) :
    replayTable t (front ++ rest) = replayTable (replayTable t front) rest := by
  unfold replayTable
  rw [List.foldl_append]

theorem rebuild_append (front rest : Log) :
    rebuild (front ++ rest) = replayTable (rebuild front) rest := by
  unfold rebuild replayTable
  rw [List.foldl_append]

/-- Recovering the durable prefix and then replaying the suffix is exactly
    rebuilding the full log (crash-prefix composition). -/
theorem crash_prefix_recovery (front rest : Log) :
    rebuild (front ++ rest) =
      replayTable (rebuild (durablePrefix (front ++ rest) front.length)) rest := by
  rw [durablePrefix_append front rest front.length (Nat.le_refl _),
    durablePrefix_length, rebuild_append]

theorem stepTable_preserves_done (t : Table) (r : Record)
    (id epoch status value : Nat)
    (h : lookup t id = some (Entry.done epoch status value)) :
    lookup (stepTable t r) id = some (Entry.done epoch status value) := by
  cases hk : r.kind with
  | launch previous nextSeq =>
      simp [stepTable, hk, h]
  | admit op argHash =>
      simp only [stepTable, hk]
      by_cases hid : r.id = id
      · subst hid
        rw [admitEntry_some t r.id r.epoch (Entry.done epoch status value) h]
        exact h
      · rw [lookup_admitEntry_other t r.id id r.epoch hid]
        exact h
  | effect payload =>
      simp only [stepTable, hk]
      by_cases hid : r.id = id
      · subst hid
        rw [lookup_markEffected_self, h]
      · rw [lookup_markEffected_other t r.id r.epoch id hid]
        exact h
  | result resultStatus resultValue =>
      simp only [stepTable, hk]
      by_cases hid : r.id = id
      · subst hid
        rw [lookup_markDone_self, h]
      · rw [lookup_markDone_other t r.id r.epoch resultStatus resultValue id hid]
        exact h
  | ack cookie nextSeq =>
      simp [stepTable, hk, h]

theorem replayTable_preserves_done (t : Table) (log : Log)
    (id epoch status value : Nat)
    (h : lookup t id = some (Entry.done epoch status value)) :
    lookup (replayTable t log) id = some (Entry.done epoch status value) := by
  induction log generalizing t with
  | nil => simpa [replayTable] using h
  | cons r rest ih =>
      simp only [replayTable, List.foldl_cons]
      exact ih (stepTable t r)
        (stepTable_preserves_done t r id epoch status value h)

/-- Query outcome of a recovered request.  `effected` without a Result is
    exactly the DG-5 `Unknown` window. -/
inductive Query where
  | notFound
  | inProgress
  | unknown
  | complete (status value : Nat)
deriving Repr, DecidableEq

def query (t : Table) (id : Nat) : Query :=
  match lookup t id with
  | none => Query.notFound
  | some (Entry.admitted _) => Query.inProgress
  | some (Entry.effected _) => Query.unknown
  | some (Entry.unknown _) => Query.unknown
  | some (Entry.done _ status value) => Query.complete status value

theorem query_absent (t : Table) (id : Nat) (h : lookup t id = none) :
    query t id = Query.notFound := by
  simp [query, h]

theorem query_admitted (t : Table) (id epoch : Nat)
    (h : lookup t id = some (Entry.admitted epoch)) :
    query t id = Query.inProgress := by
  simp [query, h]

theorem query_effected (t : Table) (id epoch : Nat)
    (h : lookup t id = some (Entry.effected epoch)) :
    query t id = Query.unknown := by
  simp [query, h]

theorem query_unknownEntry (t : Table) (id epoch : Nat)
    (h : lookup t id = some (Entry.unknown epoch)) :
    query t id = Query.unknown := by
  simp [query, h]

theorem query_done (t : Table) (id epoch status value : Nat)
    (h : lookup t id = some (Entry.done epoch status value)) :
    query t id = Query.complete status value := by
  simp [query, h]

/-- A completed result is queryable regardless of the epoch that recorded
    it; `QUERY` is keyed by the client request id only. -/
theorem done_query_epoch_agnostic (t : Table) (id recordedEpoch status value : Nat)
    (h : lookup t id = some (Entry.done recordedEpoch status value)) :
    query t id = Query.complete status value :=
  query_done t id recordedEpoch status value h

theorem markUnknown_query (t : Table) (id epoch effectedEpoch : Nat)
    (h : lookup t id = some (Entry.effected effectedEpoch)) :
    query (markUnknown t id epoch) id = Query.unknown := by
  unfold query
  rw [lookup_markUnknown_self, h]

theorem settle_query (t : Table) (id epoch unknownEpoch status value : Nat)
    (h : lookup t id = some (Entry.unknown unknownEpoch)) :
    query (markDone t id epoch status value) id = Query.complete status value := by
  unfold query
  rw [lookup_markDone_self, h]

/-- Records replayed after a completed result do not change its query
    answer (reply loss and retry see the recorded result). -/
theorem query_stable_done (log more : Log) (id epoch status value : Nat)
    (h : lookup (rebuild log) id = some (Entry.done epoch status value)) :
    query (rebuild (log ++ more)) id = Query.complete status value := by
  rw [rebuild_append]
  exact query_done (replayTable (rebuild log) more) id epoch status value
    (replayTable_preserves_done (rebuild log) more id epoch status value h)

/-! ## Side-effect ledger -/

/-- Abstract side effects: one opaque current value per client request id.
    The functional representation already forbids two effects for one id. -/
abbrev Effects := Nat → Option Nat

/-- Apply one effect with first-write-wins semantics: a repeated effect for
    an id that already has a value changes nothing. -/
def applyEffect (e : Effects) (id payload : Nat) : Effects :=
  match e id with
  | some _ => e
  | none => fun x => if x = id then some payload else e x

theorem applyEffect_self (e : Effects) (id payload : Nat) :
    (applyEffect e id payload) id =
      (match e id with
       | some v => some v
       | none => some payload) := by
  unfold applyEffect
  cases h : e id with
  | some v => simp [h]
  | none => simp

theorem applyEffect_keeps_existing (e : Effects) (id payload value : Nat)
    (h : e id = some value) :
    applyEffect e id payload = e := by
  unfold applyEffect
  rw [h]

theorem applyEffect_other (e : Effects) (id payload other : Nat)
    (hne : other ≠ id) :
    (applyEffect e id payload) other = e other := by
  unfold applyEffect
  cases h : e id with
  | some v => rfl
  | none => simp [hne]

theorem applyEffect_preserves_some (e : Effects) (id payload x value : Nat)
    (h : e x = some value) :
    (applyEffect e id payload) x = some value := by
  unfold applyEffect
  cases hid : e id with
  | some old => exact h
  | none =>
      by_cases hxi : x = id
      · subst hxi
        rw [h] at hid
        cases hid
      · simp [hxi, h]

/-- Re-applying the same request id is a no-op, whatever the new payload. -/
theorem applyEffect_idempotent (e : Effects) (id payload other : Nat) :
    applyEffect (applyEffect e id payload) id other = applyEffect e id payload := by
  cases h : e id with
  | some value =>
      rw [applyEffect_keeps_existing e id payload value h]
      exact applyEffect_keeps_existing e id other value h
  | none =>
      have hself : (applyEffect e id payload) id = some payload := by
        simp [applyEffect_self, h]
      exact applyEffect_keeps_existing (applyEffect e id payload) id other payload hself

def effectsStep (e : Effects) (r : Record) : Effects :=
  match r.kind with
  | Kind.effect payload => applyEffect e r.id payload
  | _ => e

theorem effectsStep_preserves_some (e : Effects) (r : Record) (x value : Nat)
    (h : e x = some value) : (effectsStep e r) x = some value := by
  unfold effectsStep
  cases hk : r.kind with
  | effect payload => exact applyEffect_preserves_some e r.id payload x value h
  | launch previous nextSeq => exact h
  | admit op argHash => exact h
  | result status val => exact h
  | ack cookie nextSeq => exact h

def effectsOf (log : Log) : Effects := log.foldl effectsStep (fun _ => none)

def replayEffects (e : Effects) (log : Log) : Effects := log.foldl effectsStep e

theorem replayEffects_append (e : Effects) (front rest : Log) :
    replayEffects e (front ++ rest) = replayEffects (replayEffects e front) rest := by
  unfold replayEffects
  rw [List.foldl_append]

theorem effectsOf_append (front rest : Log) :
    effectsOf (front ++ rest) = replayEffects (effectsOf front) rest := by
  unfold effectsOf replayEffects
  rw [List.foldl_append]

theorem foldEffects_preserves_some (e : Effects) (log : Log) (x value : Nat)
    (h : e x = some value) : (replayEffects e log) x = some value := by
  induction log generalizing e with
  | nil => simpa [replayEffects] using h
  | cons r rest ih =>
      simp only [replayEffects, List.foldl_cons]
      apply ih
      unfold effectsStep
      cases hk : r.kind with
      | effect payload => exact applyEffect_preserves_some e r.id payload x value h
      | launch previous nextSeq => exact h
      | admit op argHash => exact h
      | result status val => exact h
      | ack cookie nextSeq => exact h

theorem effectsStep_some (e : Effects) (r : Record) (payload : Nat)
    (hk : r.kind = Kind.effect payload) :
    ∃ value, (effectsStep e r) r.id = some value := by
  unfold effectsStep
  rw [hk]
  unfold applyEffect
  cases h : e r.id with
  | some value => exact ⟨value, h⟩
  | none => exact ⟨payload, by simp⟩

theorem effects_of_mem (e : Effects) (log : Log) (r : Record) (payload : Nat)
    (hmem : r ∈ log) (hk : r.kind = Kind.effect payload) :
    ∃ value, (replayEffects e log) r.id = some value := by
  induction log generalizing e with
  | nil => cases hmem
  | cons s rest ih =>
      rcases List.mem_cons.mp hmem with hs | hs
      · subst hs
        obtain ⟨value, hv⟩ := effectsStep_some e r payload hk
        exact ⟨value, foldEffects_preserves_some (effectsStep e r) rest r.id value hv⟩
      · exact ih (effectsStep e s) hs

def AllApplied (e : Effects) (log : Log) : Prop :=
  ∀ r ∈ log, ∀ payload, r.kind = Kind.effect payload → ∃ value, e r.id = some value

theorem replayEffects_of_allApplied (e : Effects) (log : Log)
    (h : AllApplied e log) : replayEffects e log = e := by
  induction log generalizing e with
  | nil => rfl
  | cons r rest ih =>
      have htail : AllApplied (effectsStep e r) rest := by
        intro s hs payload hsKind
        obtain ⟨value, hv⟩ := h s (by simp [hs]) payload hsKind
        exact ⟨value, effectsStep_preserves_some e r s.id value hv⟩
      have hstep : effectsStep e r = e := by
        unfold effectsStep
        cases hk : r.kind with
        | effect payload =>
            obtain ⟨value, hv⟩ := h r (by simp) payload hk
            exact applyEffect_keeps_existing e r.id payload value hv
        | launch previous nextSeq => rfl
        | admit op argHash => rfl
        | result status val => rfl
        | ack cookie nextSeq => rfl
      simp only [replayEffects, List.foldl_cons]
      rw [hstep]
      rw [hstep] at htail
      exact ih e htail

theorem effectsOf_allApplied (log : Log) : AllApplied (effectsOf log) log := by
  intro r hmem payload hk
  exact effects_of_mem (fun _ => none) log r payload hmem hk

/-- Replaying the whole log a second time adds no side effect: every effect
    record's id already has a value in the recovered ledger. -/
theorem effectsOf_idempotent (log : Log) :
    effectsOf (log ++ log) = effectsOf log := by
  rw [effectsOf_append]
  exact replayEffects_of_allApplied (effectsOf log) log (effectsOf_allApplied log)

/-! ## Crash points -/

inductive CrashPoint where
  | preAdmit
  | postAdmit
  | postEffect
  | postResult
  | postReply
  | postConfirm
deriving Repr, DecidableEq

def admitRecord (epoch id op argHash : Nat) : Record :=
  { epoch := epoch, id := id, kind := Kind.admit op argHash }

def effectRecord (epoch id payload : Nat) : Record :=
  { epoch := epoch, id := id, kind := Kind.effect payload }

def resultRecord (epoch id status value : Nat) : Record :=
  { epoch := epoch, id := id, kind := Kind.result status value }

/-- The durable prefix seen at each crash point, with fixed payload values
    (Admit op=1/argHash=7, Effect payload=42, Result status=0/value=9). -/
def crashPrefix : CrashPoint → Nat → Nat → Log
  | .preAdmit, _, _ => []
  | .postAdmit, epoch, id => [admitRecord epoch id 1 7]
  | .postEffect, epoch, id => [admitRecord epoch id 1 7, effectRecord epoch id 42]
  | .postResult, epoch, id =>
      [admitRecord epoch id 1 7, effectRecord epoch id 42, resultRecord epoch id 0 9]
  | .postReply, epoch, id =>
      [admitRecord epoch id 1 7, effectRecord epoch id 42, resultRecord epoch id 0 9]
  | .postConfirm, epoch, id =>
      [admitRecord epoch id 1 7, effectRecord epoch id 42, resultRecord epoch id 0 9]

theorem crash_preAdmit_query (epoch id : Nat) :
    query (rebuild (crashPrefix .preAdmit epoch id)) id = Query.notFound := by
  simp [crashPrefix, rebuild, query, lookup]

theorem crash_postAdmit_query (epoch id : Nat) :
    query (rebuild (crashPrefix .postAdmit epoch id)) id = Query.inProgress := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, admitEntry]

theorem crash_postEffect_query (epoch id : Nat) :
    query (rebuild (crashPrefix .postEffect epoch id)) id = Query.unknown := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    admitEntry, markEffected]

theorem crash_postResult_query (epoch id : Nat) :
    query (rebuild (crashPrefix .postResult epoch id)) id = Query.complete 0 9 := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    resultRecord, admitEntry, markEffected, markDone]

theorem crash_postReply_query (epoch id : Nat) :
    query (rebuild (crashPrefix .postReply epoch id)) id = Query.complete 0 9 := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    resultRecord, admitEntry, markEffected, markDone]

theorem crash_postConfirm_query (epoch id : Nat) :
    query (rebuild (crashPrefix .postConfirm epoch id)) id = Query.complete 0 9 := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    resultRecord, admitEntry, markEffected, markDone]

theorem crash_postEffect_effects (epoch id : Nat) :
    effectsOf (crashPrefix .postEffect epoch id) id = some 42 := by
  simp [crashPrefix, effectsOf, effectsStep, admitRecord, effectRecord, applyEffect]

/-- A crash after Effect followed by replaying the same durable prefix does
    not apply the side effect twice. -/
theorem crash_postEffect_replay_no_duplicate (epoch id : Nat) :
    effectsOf (crashPrefix .postEffect epoch id ++ crashPrefix .postEffect epoch id) =
      effectsOf (crashPrefix .postEffect epoch id) :=
  effectsOf_idempotent _

/-! ## Client confirmation watermarks -/

/-- Per-client cookie watermarks; 0 means "no confirmation". -/
abbrev AckTable := Nat → Nat

/-- Raise one cookie's watermark.  A value below the current watermark is
    rejected (`none`), matching the frozen `EINVAL` protocol rule. -/
def raiseAck (a : AckTable) (cookie watermark : Nat) : Option AckTable :=
  if watermark < a cookie then none
  else some (fun c => if c = cookie then watermark else a c)

theorem raiseAck_success (a a' : AckTable) (cookie watermark : Nat)
    (h : raiseAck a cookie watermark = some a') :
    a cookie ≤ watermark ∧ a' cookie = watermark ∧
      ∀ c, c ≠ cookie → a' c = a c := by
  unfold raiseAck at h
  split at h
  · cases h
  · rename_i hnot
    injection h with hEq
    subst hEq
    refine ⟨Nat.le_of_not_gt hnot, ?_, ?_⟩
    · simp
    · intro c hc
      simp [hc]

theorem raiseAck_nondec (a a' : AckTable) (cookie watermark : Nat)
    (h : raiseAck a cookie watermark = some a') :
    ∀ c, a c ≤ a' c := by
  obtain ⟨hle, hsame, hother⟩ := raiseAck_success a a' cookie watermark h
  intro c
  by_cases hc : c = cookie
  · subst hc
    rw [hsame]
    exact hle
  · rw [hother c hc]
    exact Nat.le_refl _

/-- A sequence of successful confirmations never lowers any watermark. -/
def raiseAcks : AckTable → List (Nat × Nat) → Option AckTable
  | a, [] => some a
  | a, (cookie, watermark) :: rest =>
      match raiseAck a cookie watermark with
      | none => none
      | some a' => raiseAcks a' rest

theorem raiseAcks_nondec (a a' : AckTable) (ops : List (Nat × Nat))
    (h : raiseAcks a ops = some a') : ∀ c, a c ≤ a' c := by
  induction ops generalizing a with
  | nil =>
      simp [raiseAcks] at h
      subst h
      exact fun c => Nat.le_refl _
  | cons op rest ih =>
      obtain ⟨cookie, watermark⟩ := op
      simp only [raiseAcks] at h
      cases hstep : raiseAck a cookie watermark with
      | none => simp [hstep] at h
      | some a'' =>
          simp [hstep] at h
          intro c
          exact Nat.le_trans (raiseAck_nondec a a'' cookie watermark hstep c)
            (ih a'' h c)

/-- Confirmation is a reply-path action: it appends no durable record. -/
def confirm (log : Log) (_a : AckTable) (_cookie _watermark : Nat) : Log := log

theorem confirm_keeps_log (log : Log) (_a : AckTable)
    (_cookie _watermark : Nat) :
    confirm log _a _cookie _watermark = log := rfl

theorem confirm_keeps_durable_prefix (log : Log) (_a : AckTable)
    (_cookie _watermark n : Nat) :
    durablePrefix (confirm log _a _cookie _watermark) n = durablePrefix log n := rfl

/-- Recovery starts from a fresh in-memory acknowledgment table; clients must
    re-confirm. -/
def recoverAck : AckTable := fun _ => 0

theorem recoverAck_zero (cookie : Nat) : recoverAck cookie = 0 := rfl

/-! ## Wave 2: persisted acknowledgments and compaction view

    `Kind.ack` mirrors DG-5 `KIND_ACK = 5`: the log carries a durable
    per-cookie acknowledgment watermark.  Recovery scans the log into an
    `AckTable`, reclaims acknowledged request ids into a `notFound` view,
    and rejects a re-admitted retired id instead of treating it as new. -/

def ackRecord (epoch cookie nextSeq : Nat) : Record :=
  { epoch := epoch, id := 0, kind := Kind.ack cookie nextSeq }

/-- Apply one persisted Ack.  Zero cookie/watermark and a watermark below
    the current value are rejected (the host scanner fails closed). -/
def applyAck (a : AckTable) (cookie nextSeq : Nat) : Option AckTable :=
  if cookie = 0 ∨ nextSeq = 0 then none else raiseAck a cookie nextSeq

def scanAcksStep (acc : Option AckTable) (r : Record) : Option AckTable :=
  match acc with
  | none => none
  | some a =>
      match r.kind with
      | Kind.ack cookie nextSeq => applyAck a cookie nextSeq
      | _ => some a

/-- Restore the durable acknowledgment table by scanning the log prefix. -/
def scanAcks (log : Log) : Option AckTable :=
  log.foldl scanAcksStep (some recoverAck)

theorem scanAcks_nil : scanAcks [] = some recoverAck := rfl

theorem scanAcks_append (front rest : Log) :
    scanAcks (front ++ rest) = rest.foldl scanAcksStep (scanAcks front) := by
  unfold scanAcks
  rw [List.foldl_append]

theorem applyAck_success (a a' : AckTable) (cookie nextSeq : Nat)
    (h : applyAck a cookie nextSeq = some a') :
    a cookie ≤ nextSeq ∧ a' cookie = nextSeq ∧
      ∀ c, c ≠ cookie → a' c = a c := by
  unfold applyAck at h
  split at h
  · cases h
  · exact raiseAck_success a a' cookie nextSeq h

theorem applyAck_nondec (a a' : AckTable) (cookie nextSeq : Nat)
    (h : applyAck a cookie nextSeq = some a') : ∀ c, a c ≤ a' c := by
  unfold applyAck at h
  split at h
  · cases h
  · exact raiseAck_nondec a a' cookie nextSeq h

theorem scanAcks_append_ack (log : Log) (epoch cookie nextSeq : Nat)
    (a a' : AckTable) (h : scanAcks log = some a)
    (hstep : applyAck a cookie nextSeq = some a') :
    scanAcks (log ++ [ackRecord epoch cookie nextSeq]) = some a' := by
  rw [scanAcks_append, h]
  simp [scanAcksStep, ackRecord, hstep]

theorem scanAcks_append_ack_success (log : Log) (epoch cookie nextSeq : Nat)
    (a a' : AckTable) (h : scanAcks log = some a)
    (hstep : applyAck a cookie nextSeq = some a') :
    scanAcks (log ++ [ackRecord epoch cookie nextSeq]) = some a' ∧
      a' cookie = nextSeq ∧ ∀ c, a c ≤ a' c := by
  exact ⟨scanAcks_append_ack log epoch cookie nextSeq a a' h hstep,
    (applyAck_success a a' cookie nextSeq hstep).2.1,
    applyAck_nondec a a' cookie nextSeq hstep⟩

/-- Functional view of a table after reclaiming everything below the
    watermark.  Physical record removal is not modelled. -/
def reclaimView (t : Table) (watermark : Nat) : Nat → Option Entry :=
  fun id => if id < watermark then none else lookup t id

theorem reclaimView_below (t : Table) (watermark id : Nat)
    (h : id < watermark) : reclaimView t watermark id = none := by
  simp [reclaimView, h]

theorem reclaimView_at_or_above (t : Table) (watermark id : Nat)
    (h : watermark ≤ id) : reclaimView t watermark id = lookup t id := by
  simp [reclaimView, Nat.not_lt.mpr h]

def viewQuery (v : Nat → Option Entry) (id : Nat) : Query :=
  match v id with
  | none => Query.notFound
  | some (Entry.admitted _) => Query.inProgress
  | some (Entry.effected _) => Query.unknown
  | some (Entry.unknown _) => Query.unknown
  | some (Entry.done _ status value) => Query.complete status value

theorem viewQuery_lookup (t : Table) (id : Nat) :
    viewQuery (fun x => lookup t x) id = query t id := by
  unfold viewQuery query
  rfl

theorem viewQuery_reclaimView_below (t : Table) (watermark id : Nat)
    (h : id < watermark) :
    viewQuery (reclaimView t watermark) id = Query.notFound := by
  simp [viewQuery, reclaimView, h]

theorem viewQuery_reclaimView_at_or_above (t : Table) (watermark id : Nat)
    (h : watermark ≤ id) :
    viewQuery (reclaimView t watermark) id = query t id := by
  simp [viewQuery, reclaimView, Nat.not_lt.mpr h, query]

inductive AdmitResult where
  | retired
  | accepted
  | duplicate
deriving Repr, DecidableEq

/-- Re-admission against a reclaimed view.  A retired id leaves the view
    unchanged; it never becomes a new pending request. -/
def admitView (v : Nat → Option Entry) (watermark id epoch : Nat) :
    AdmitResult × (Nat → Option Entry) :=
  if id < watermark then (AdmitResult.retired, v)
  else
    match v id with
    | none => (AdmitResult.accepted,
        fun x => if x = id then some (Entry.admitted epoch) else v x)
    | some _ => (AdmitResult.duplicate, v)

theorem admitView_retired (v : Nat → Option Entry) (watermark id epoch : Nat)
    (h : id < watermark) :
    (admitView v watermark id epoch).1 = AdmitResult.retired ∧
      (admitView v watermark id epoch).2 = v := by
  simp [admitView, h]

theorem admitView_retired_no_new (t : Table) (watermark id epoch : Nat)
    (h : id < watermark) :
    (admitView (reclaimView t watermark) watermark id epoch).1 =
        AdmitResult.retired ∧
      (admitView (reclaimView t watermark) watermark id epoch).2 id = none := by
  obtain ⟨hout, htable⟩ :=
    admitView_retired (reclaimView t watermark) watermark id epoch h
  exact ⟨hout, by rw [htable]; exact reclaimView_below t watermark id h⟩

structure RecoveredView where
  table : Nat → Option Entry
  watermark : Nat

/-- Recovery view for one client cookie: persisted watermarks first, then
    the rebuilt table with acknowledged ids removed. -/
def restoreView (log : Log) (cookie : Nat) : Option RecoveredView :=
  match scanAcks log with
  | none => none
  | some a =>
      some { table := reclaimView (rebuild log) (a cookie), watermark := a cookie }

theorem restoreView_of_scan (log : Log) (cookie : Nat) (a : AckTable)
    (h : scanAcks log = some a) :
    restoreView log cookie =
      some { table := reclaimView (rebuild log) (a cookie), watermark := a cookie } := by
  simp [restoreView, h]

theorem restoreView_retired_identity (log : Log) (cookie id : Nat) (a : AckTable)
    (h : scanAcks log = some a) (hid : id < a cookie) :
    ∃ rv, restoreView log cookie = some rv ∧ rv.watermark = a cookie ∧
      viewQuery rv.table id = Query.notFound ∧
      (admitView rv.table rv.watermark id 0).1 = AdmitResult.retired ∧
      (admitView rv.table rv.watermark id 0).2 id = none := by
  refine ⟨{ table := reclaimView (rebuild log) (a cookie),
            watermark := a cookie }, ?_, rfl, ?_, ?_, ?_⟩
  · simp [restoreView, h]
  · exact viewQuery_reclaimView_below (rebuild log) (a cookie) id hid
  · exact (admitView_retired_no_new (rebuild log) (a cookie) id 0 hid).1
  · exact (admitView_retired_no_new (rebuild log) (a cookie) id 0 hid).2

theorem restoreView_above (log : Log) (cookie id : Nat) (a : AckTable)
    (h : scanAcks log = some a) (hge : a cookie ≤ id) :
    ∃ rv, restoreView log cookie = some rv ∧ rv.watermark = a cookie ∧
      viewQuery rv.table id = query (rebuild log) id := by
  refine ⟨{ table := reclaimView (rebuild log) (a cookie),
            watermark := a cookie }, ?_, rfl, ?_⟩
  · simp [restoreView, h]
  · exact viewQuery_reclaimView_at_or_above (rebuild log) (a cookie) id hge

/-- A compacted target segment carries an Ack record for the reclaimed
    watermark (semantic log prefix for the host `compact_into`). -/
def compactTarget (log : Log) (epoch cookie nextSeq : Nat) : Log :=
  log ++ [ackRecord epoch cookie nextSeq]

theorem compactTarget_retired (log : Log) (epoch cookie nextSeq id : Nat)
    (a a' : AckTable) (h : scanAcks log = some a)
    (hstep : applyAck a cookie nextSeq = some a') (hid : id < nextSeq) :
    ∃ rv, restoreView (compactTarget log epoch cookie nextSeq) cookie = some rv ∧
      rv.watermark = nextSeq ∧ viewQuery rv.table id = Query.notFound ∧
      (admitView rv.table rv.watermark id 0).1 = AdmitResult.retired ∧
      (admitView rv.table rv.watermark id 0).2 id = none := by
  have hscan := scanAcks_append_ack log epoch cookie nextSeq a a' h hstep
  have hwm := (applyAck_success a a' cookie nextSeq hstep).2.1
  obtain ⟨rv, hrv, hrvwm, hq, hout, hnone⟩ :=
    restoreView_retired_identity (compactTarget log epoch cookie nextSeq) cookie id
      a' hscan (by rw [hwm]; exact hid)
  exact ⟨rv, hrv, by rw [hrvwm, hwm], hq, hout, hnone⟩

theorem rebuild_append_ack (log : Log) (epoch cookie nextSeq : Nat) :
    rebuild (log ++ [ackRecord epoch cookie nextSeq]) = rebuild log := by
  rw [rebuild_append]
  simp [replayTable, stepTable, ackRecord]

theorem effectsOf_append_ack (log : Log) (epoch cookie nextSeq : Nat) :
    effectsOf (log ++ [ackRecord epoch cookie nextSeq]) = effectsOf log := by
  rw [effectsOf_append]
  simp [replayEffects, effectsStep, ackRecord]

theorem compactTarget_preserves_ack (log : Log) (epoch cookie nextSeq : Nat)
    (a a' : AckTable) (h : scanAcks log = some a)
    (hstep : applyAck a cookie nextSeq = some a') :
    ∃ b, scanAcks (compactTarget log epoch cookie nextSeq) = some b ∧
      b cookie = nextSeq ∧ ∀ c, a c ≤ b c := by
  exact ⟨a', scanAcks_append_ack log epoch cookie nextSeq a a' h hstep,
    (applyAck_success a a' cookie nextSeq hstep).2.1,
    applyAck_nondec a a' cookie nextSeq hstep⟩

inductive OpenMode where
  | open
  | attach
deriving Repr, DecidableEq

/-- `open` publishes a new epoch and `attach` reuses the previous one; both
    restore the same persisted acknowledgment watermarks. -/
def recoverAcks (_mode : OpenMode) (log : Log) : Option AckTable := scanAcks log

theorem recoverAcks_same (log : Log) :
    recoverAcks .open log = recoverAcks .attach log := rfl

theorem open_preserves_ack (log : Log) (a : AckTable)
    (h : scanAcks log = some a) : recoverAcks .open log = some a := h

theorem attach_preserves_ack (log : Log) (a : AckTable)
    (h : scanAcks log = some a) : recoverAcks .attach log = some a := h

theorem recoverAcks_watermark (mode : OpenMode) (log : Log) (cookie : Nat)
    (a : AckTable) (h : scanAcks log = some a) :
    (recoverAcks mode log).map (fun x => x cookie) = some (a cookie) := by
  cases mode <;> simp [recoverAcks, h]

/-! ### Two-slot control block (`PWSW`) and switch crash prefixes -/

inductive Slot where
  | zero
  | one
deriving Repr, DecidableEq

def fallbackSlot : Slot := Slot.zero

def Slot.other : Slot → Slot
  | Slot.zero => Slot.one
  | Slot.one => Slot.zero

theorem fallback_ne_one : fallbackSlot ≠ Slot.one := by decide

theorem slot_other_ne (s : Slot) : s.other ≠ s := by
  cases s <;> decide

structure ControlBlock where
  active : Slot
  generation : Nat
  valid : Bool
deriving Repr, DecidableEq

structure SwitchState where
  slots : Slot → Option Log
  control : Option ControlBlock

def chooseSlot (control : Option ControlBlock) : Slot :=
  match control with
  | some c => if c.valid then c.active else fallbackSlot
  | none => fallbackSlot

/-- The active segment: valid control selects its `active` slot; absent or
    torn control falls back to slot 0.  A valid control whose target slot is
    empty yields `none` (fail-closed), never the fallback segment. -/
def attach (s : SwitchState) : Option Log :=
  s.slots (chooseSlot s.control)

theorem chooseSlot_valid (c : ControlBlock) (h : c.valid = true) :
    chooseSlot (some c) = c.active := by
  simp [chooseSlot, h]

theorem chooseSlot_torn (c : ControlBlock) (h : c.valid = false) :
    chooseSlot (some c) = fallbackSlot := by
  simp [chooseSlot, h]

def staged (s : SwitchState) (target : Slot) (seg : Log) : SwitchState :=
  { s with slots := fun sl => if sl = target then some seg else s.slots sl }

def commitControl (s : SwitchState) (target : Slot) (gen : Nat) : SwitchState :=
  { s with control := some { active := target, generation := gen, valid := true } }

def tornBlock (s : SwitchState) (target : Slot) (gen : Nat) : SwitchState :=
  { s with control := some { active := target, generation := gen, valid := false } }

def publish (s : SwitchState) (target : Slot) (seg : Log) (gen : Nat) : SwitchState :=
  commitControl (staged s target seg) target gen

theorem staged_slots_target (s : SwitchState) (target : Slot) (seg : Log) :
    (staged s target seg).slots target = some seg := by
  simp [staged]

theorem staged_keeps_other_slot (s : SwitchState) (target : Slot) (seg : Log)
    (other : Slot) (hne : other ≠ target) :
    (staged s target seg).slots other = s.slots other := by
  simp [staged, hne]

theorem attach_staged_old (s : SwitchState) (target : Slot) (seg : Log)
    (hne : chooseSlot s.control ≠ target) :
    attach (staged s target seg) = attach s := by
  unfold attach staged
  simp [hne]

theorem attach_torn (s : SwitchState) (target : Slot) (gen : Nat) :
    attach (tornBlock s target gen) = s.slots fallbackSlot := by
  unfold attach tornBlock chooseSlot
  simp

theorem attach_published (s : SwitchState) (target : Slot) (seg : Log)
    (gen : Nat) : attach (publish s target seg gen) = some seg := by
  unfold attach publish commitControl staged chooseSlot
  simp

theorem attach_valid_missing (s : SwitchState) (c : ControlBlock)
    (hc : s.control = some c) (hv : c.valid = true)
    (hm : s.slots c.active = none) : attach s = none := by
  unfold attach
  rw [hc]
  simp [chooseSlot, hv, hm]

theorem publish_keeps_old_slot (s : SwitchState) (target : Slot) (seg : Log)
    (gen : Nat) (other : Slot) (hne : other ≠ target) :
    (publish s target seg gen).slots other = s.slots other := by
  unfold publish commitControl staged
  simp [hne]

theorem publish_control (s : SwitchState) (target : Slot) (seg : Log) (gen : Nat) :
    (publish s target seg gen).control =
      some { active := target, generation := gen, valid := true } := rfl

inductive SwitchCrash where
  | beforeStage
  | afterStage
  | tornControl
  | published
deriving Repr, DecidableEq

def switchStateAt (s : SwitchState) (target : Slot) (seg : Log) (gen : Nat) :
    SwitchCrash → SwitchState
  | .beforeStage => s
  | .afterStage => staged s target seg
  | .tornControl => tornBlock (staged s target seg) target gen
  | .published => publish s target seg gen

def switchStart (oldLog : Log) : SwitchState :=
  { slots := fun sl => if sl = fallbackSlot then some oldLog else none,
    control := some { active := fallbackSlot, generation := 0, valid := true } }

theorem switchStart_chooseSlot (oldLog : Log) :
    chooseSlot (switchStart oldLog).control = fallbackSlot := by
  simp [switchStart, chooseSlot]

theorem switchStart_attach (oldLog : Log) :
    attach (switchStart oldLog) = some oldLog := by
  unfold attach switchStart chooseSlot
  simp

theorem switchCrash_afterStage_attach (oldLog : Log) (target : Slot) (seg : Log)
    (gen : Nat) (hne : chooseSlot (switchStart oldLog).control ≠ target) :
    attach (switchStateAt (switchStart oldLog) target seg gen .afterStage) =
      some oldLog := by
  change attach (staged (switchStart oldLog) target seg) = some oldLog
  rw [attach_staged_old _ _ _ hne]
  exact switchStart_attach oldLog

theorem switchCrash_torn_attach (oldLog : Log) (target : Slot) (seg : Log)
    (gen : Nat) (hne : fallbackSlot ≠ target) :
    attach (switchStateAt (switchStart oldLog) target seg gen .tornControl) =
      some oldLog := by
  change attach (tornBlock (staged (switchStart oldLog) target seg) target gen) =
    some oldLog
  rw [attach_torn]
  simp [staged, hne, switchStart]

theorem switchCrash_published_attach (oldLog : Log) (target : Slot) (seg : Log)
    (gen : Nat) :
    attach (switchStateAt (switchStart oldLog) target seg gen .published) = some seg := by
  change attach (publish (switchStart oldLog) target seg gen) = some seg
  exact attach_published _ _ _ _

/-- A request id below the persisted watermark stays retired for every
    switch crash prefix: the old segment before/after staging and after a
    torn control block, and the compacted target after publication. -/
theorem switchCrash_retired (oldLog targetLog : Log) (cookie id oldWatermark gen : Nat)
    (oldA a : AckTable)
    (hOld : scanAcks oldLog = some oldA) (hOldWm : oldA cookie = oldWatermark)
    (hTarget : scanAcks targetLog = some a) (hTargetWm : oldWatermark ≤ a cookie)
    (hid : id < oldWatermark) :
    (∃ rv, restoreView oldLog cookie = some rv ∧ rv.watermark = oldWatermark ∧
        viewQuery rv.table id = Query.notFound ∧
        (admitView rv.table rv.watermark id 0).1 = AdmitResult.retired) ∧
    (∃ rv, restoreView targetLog cookie = some rv ∧ rv.watermark = a cookie ∧
        viewQuery rv.table id = Query.notFound ∧
        (admitView rv.table rv.watermark id 0).1 = AdmitResult.retired) ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .beforeStage) =
      some oldLog ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .afterStage) =
      some oldLog ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .tornControl) =
      some oldLog ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .published) =
      some targetLog := by
  obtain ⟨rvOld, hrvOld, hwmOld, hqOld, houtOld, _⟩ :=
    restoreView_retired_identity oldLog cookie id oldA hOld (by rw [hOldWm]; exact hid)
  obtain ⟨rvNew, hrvNew, hwmNew, hqNew, houtNew, _⟩ :=
    restoreView_retired_identity targetLog cookie id a hTarget
      (Nat.lt_of_lt_of_le hid hTargetWm)
  have hne : chooseSlot (switchStart oldLog).control ≠ Slot.one := by
    rw [switchStart_chooseSlot]
    exact fallback_ne_one
  refine ⟨⟨rvOld, hrvOld, by rw [hwmOld, hOldWm], hqOld, houtOld⟩,
    ⟨rvNew, hrvNew, hwmNew, hqNew, houtNew⟩,
    switchStart_attach oldLog, ?_, ?_, ?_⟩
  · exact switchCrash_afterStage_attach oldLog Slot.one targetLog gen hne
  · exact switchCrash_torn_attach oldLog Slot.one targetLog gen fallback_ne_one
  · exact switchCrash_published_attach oldLog Slot.one targetLog gen

end RecoveryWAL
end Formal
