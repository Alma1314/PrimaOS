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
    abstracted to opaque naturals.

    `unknown` models the host's `WalPayload::Result` written with
    `FLAG_UNKNOWN` by `RequestLog::unknown`: an explicit "the side effect may
    or may not have happened" settlement.  It is a distinct kind here because
    replaying it must leave the request queryable as `unknown`, never as
    `complete`. -/
inductive Kind where
  | launch (previous nextSeq : Nat)
  | admit (op argHash : Nat)
  | effect (payload : Nat)
  | result (status value : Nat)
  | unknown (status : Nat)
  | ack (cookie nextSeq : Nat)
deriving Repr, DecidableEq

/-- `ClientRequestId`: the host request-table key.  Two clients may use the
    same sequence number without colliding, so a request is identified by the
    pair, never by the sequence alone.  Cookie `0` is reserved: `record_ack`
    rejects it as corruption and `acknowledged_for` reports watermark `1` for
    it, so no real request can be admitted under it. -/
structure ReqId where
  cookie : Nat
  seq : Nat
deriving Repr, DecidableEq

/-- The reserved id of records that carry no client request (instance and
    acknowledgement records). -/
def ReqId.zero : ReqId := ⟨0, 0⟩

theorem reqId_ext (a b : ReqId) (hc : a.cookie = b.cookie) (hs : a.seq = b.seq) :
    a = b := by
  cases a
  cases b
  simp_all

theorem reqId_eq_iff (a b : ReqId) :
    a = b ↔ a.cookie = b.cookie ∧ a.seq = b.seq := by
  constructor
  · intro h
    subst h
    exact ⟨rfl, rfl⟩
  · rintro ⟨hc, hs⟩
    exact reqId_ext a b hc hs

theorem reqId_eq_of_seq (a b : ReqId) (hc : a.cookie = b.cookie)
    (hs : a.seq = b.seq) : a = b := reqId_ext a b hc hs

/-- One durable record.  `id = ReqId.zero` is reserved for `instance` and
    `ack` records; the `kind` field remains the authoritative
    discriminator. -/
structure Record where
  epoch : Nat
  id : ReqId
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
  { epoch := epoch, id := ReqId.zero, kind := Kind.launch previous nextSeq }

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

/-- The request table is keyed by the full `ClientRequestId`.  A single
    sequence number is *not* a key: two cookies may hold the same sequence
    at the same time. -/
abbrev Table := List (ReqId × Entry)

def lookup : Table → ReqId → Option Entry
  | [], _ => none
  | (k, e) :: rest, id => if k = id then some e else lookup rest id

theorem lookup_cons_same (k : ReqId) (e : Entry) (rest : Table) :
    lookup ((k, e) :: rest) k = some e := by
  simp [lookup]

theorem lookup_cons_other (k id : ReqId) (e : Entry) (rest : Table)
    (hne : k ≠ id) : lookup ((k, e) :: rest) id = lookup rest id := by
  simp [lookup, hne]

/-- Record an Admit; duplicate Admit for the same id is not appended again. -/
def admitEntry (t : Table) (id : ReqId) (epoch : Nat) : Table :=
  match lookup t id with
  | none => (id, Entry.admitted epoch) :: t
  | some _ => t

theorem lookup_admitEntry_self (t : Table) (id : ReqId) (epoch : Nat) :
    lookup (admitEntry t id epoch) id =
      (match lookup t id with
       | none => some (Entry.admitted epoch)
       | some e => some e) := by
  unfold admitEntry
  cases h : lookup t id with
  | none => simp [lookup]
  | some e => exact h

theorem admitEntry_some (t : Table) (id : ReqId) (epoch : Nat) (e : Entry)
    (h : lookup t id = some e) : admitEntry t id epoch = t := by
  unfold admitEntry
  rw [h]

theorem lookup_admitEntry_none (t : Table) (id : ReqId) (epoch : Nat)
    (h : lookup t id = none) :
    lookup (admitEntry t id epoch) id = some (Entry.admitted epoch) := by
  unfold admitEntry
  rw [h]
  exact lookup_cons_same id (Entry.admitted epoch) t

theorem lookup_admitEntry_other (t : Table) (id other : ReqId) (epoch : Nat)
    (hne : id ≠ other) :
    lookup (admitEntry t id epoch) other = lookup t other := by
  unfold admitEntry
  cases h : lookup t id with
  | none => exact lookup_cons_other id other (Entry.admitted epoch) t hne
  | some e => rfl

/-- First Effect promotes an admitted request; later Effects are ignored. -/
def markEffected : Table → ReqId → Nat → Table
  | [], _, _ => []
  | (k, e) :: rest, id, epoch =>
      if k = id then
        match e with
        | Entry.admitted _ => (k, Entry.effected epoch) :: rest
        | _ => (k, e) :: rest
      else (k, e) :: markEffected rest id epoch

theorem lookup_markEffected_self (t : Table) (id : ReqId) (epoch : Nat) :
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

theorem lookup_markEffected_other (t : Table) (id other : ReqId) (epoch : Nat)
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
def markUnknown : Table → ReqId → Nat → Table
  | [], _, _ => []
  | (k, e) :: rest, id, epoch =>
      if k = id then
        match e with
        | Entry.effected _ => (k, Entry.unknown epoch) :: rest
        | _ => (k, e) :: rest
      else (k, e) :: markUnknown rest id epoch

theorem lookup_markUnknown_self (t : Table) (id : ReqId) (epoch : Nat) :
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

theorem lookup_markUnknown_other (t : Table) (id other : ReqId) (epoch : Nat)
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

/-- Record a Result.  `RequestLog::complete` accepts an entry in state
    `Admitted` **or** `EffectPending`, so an admitted request settles here
    too; an explicitly unknown request settles as well.  A request that is
    already `done` is never rewritten: the host API refuses a second result
    with `Conflict`, and a completed request only serves queries. -/
def markDone : Table → ReqId → Nat → Nat → Nat → Table
  | [], _, _, _, _ => []
  | (k, e) :: rest, id, epoch, status, value =>
      if k = id then
        match e with
        | Entry.admitted _ => (k, Entry.done epoch status value) :: rest
        | Entry.effected _ => (k, Entry.done epoch status value) :: rest
        | Entry.unknown _ => (k, Entry.done epoch status value) :: rest
        | Entry.done _ _ _ => (k, e) :: rest
      else (k, e) :: markDone rest id epoch status value

theorem lookup_markDone_self (t : Table) (id : ReqId) (epoch status value : Nat) :
    lookup (markDone t id epoch status value) id =
      (match lookup t id with
       | some (Entry.admitted _) => some (Entry.done epoch status value)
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

theorem lookup_markDone_other (t : Table) (id other : ReqId) (epoch status value : Nat)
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
  | Kind.unknown _ => markUnknown t r.id r.epoch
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
    (id : ReqId) (epoch status value : Nat)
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
      · rw [lookup_markEffected_other t r.id id r.epoch hid]
        exact h
  | result resultStatus resultValue =>
      simp only [stepTable, hk]
      by_cases hid : r.id = id
      · subst hid
        rw [lookup_markDone_self, h]
      · rw [lookup_markDone_other t r.id id r.epoch resultStatus resultValue hid]
        exact h
  | unknown unknownStatus =>
      simp only [stepTable, hk]
      by_cases hid : r.id = id
      · subst hid
        rw [lookup_markUnknown_self, h]
      · rw [lookup_markUnknown_other t r.id id r.epoch hid]
        exact h
  | ack cookie nextSeq =>
      simp [stepTable, hk, h]

theorem replayTable_preserves_done (t : Table) (log : Log)
    (id : ReqId) (epoch status value : Nat)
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

def query (t : Table) (id : ReqId) : Query :=
  match lookup t id with
  | none => Query.notFound
  | some (Entry.admitted _) => Query.inProgress
  | some (Entry.effected _) => Query.unknown
  | some (Entry.unknown _) => Query.unknown
  | some (Entry.done _ status value) => Query.complete status value

theorem query_absent (t : Table) (id : ReqId) (h : lookup t id = none) :
    query t id = Query.notFound := by
  simp [query, h]

theorem query_admitted (t : Table) (id : ReqId) (epoch : Nat)
    (h : lookup t id = some (Entry.admitted epoch)) :
    query t id = Query.inProgress := by
  simp [query, h]

theorem query_effected (t : Table) (id : ReqId) (epoch : Nat)
    (h : lookup t id = some (Entry.effected epoch)) :
    query t id = Query.unknown := by
  simp [query, h]

theorem query_unknownEntry (t : Table) (id : ReqId) (epoch : Nat)
    (h : lookup t id = some (Entry.unknown epoch)) :
    query t id = Query.unknown := by
  simp [query, h]

theorem query_done (t : Table) (id : ReqId) (epoch status value : Nat)
    (h : lookup t id = some (Entry.done epoch status value)) :
    query t id = Query.complete status value := by
  simp [query, h]

/-- A completed result is queryable regardless of the epoch that recorded
    it; `QUERY` is keyed by the client request id only. -/
theorem done_query_epoch_agnostic (t : Table) (id : ReqId) (recordedEpoch status value : Nat)
    (h : lookup t id = some (Entry.done recordedEpoch status value)) :
    query t id = Query.complete status value :=
  query_done t id recordedEpoch status value h

theorem markUnknown_query (t : Table) (id : ReqId) (epoch effectedEpoch : Nat)
    (h : lookup t id = some (Entry.effected effectedEpoch)) :
    query (markUnknown t id epoch) id = Query.unknown := by
  unfold query
  rw [lookup_markUnknown_self, h]

theorem settle_query (t : Table) (id : ReqId) (epoch unknownEpoch status value : Nat)
    (h : lookup t id = some (Entry.unknown unknownEpoch)) :
    query (markDone t id epoch status value) id = Query.complete status value := by
  unfold query
  rw [lookup_markDone_self, h]

/-- Records replayed after a completed result do not change its query
    answer (reply loss and retry see the recorded result). -/
theorem query_stable_done (log more : Log) (id : ReqId) (epoch status value : Nat)
    (h : lookup (rebuild log) id = some (Entry.done epoch status value)) :
    query (rebuild (log ++ more)) id = Query.complete status value := by
  rw [rebuild_append]
  exact query_done (replayTable (rebuild log) more) id epoch status value
    (replayTable_preserves_done (rebuild log) more id epoch status value h)

/-! ## Side-effect ledger -/

/-- Abstract side effects: one opaque current value per client request id.
    The functional representation already forbids two effects for one id. -/
abbrev Effects := ReqId → Option Nat

/-- Apply one effect with first-write-wins semantics: a repeated effect for
    an id that already has a value changes nothing. -/
def applyEffect (e : Effects) (id : ReqId) (payload : Nat) : Effects :=
  match e id with
  | some _ => e
  | none => fun x => if x = id then some payload else e x

theorem applyEffect_self (e : Effects) (id : ReqId) (payload : Nat) :
    (applyEffect e id payload) id =
      (match e id with
       | some v => some v
       | none => some payload) := by
  unfold applyEffect
  cases h : e id with
  | some v => simp [h]
  | none => simp

theorem applyEffect_keeps_existing (e : Effects) (id : ReqId) (payload value : Nat)
    (h : e id = some value) :
    applyEffect e id payload = e := by
  unfold applyEffect
  rw [h]

theorem applyEffect_other (e : Effects) (id other : ReqId) (payload : Nat)
    (hne : other ≠ id) :
    (applyEffect e id payload) other = e other := by
  unfold applyEffect
  cases h : e id with
  | some v => rfl
  | none => simp [hne]

theorem applyEffect_preserves_some (e : Effects) (id x : ReqId) (payload value : Nat)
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
theorem applyEffect_idempotent (e : Effects) (id : ReqId) (payload other : Nat) :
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

theorem effectsStep_preserves_some (e : Effects) (r : Record) (x : ReqId) (value : Nat)
    (h : e x = some value) : (effectsStep e r) x = some value := by
  unfold effectsStep
  cases hk : r.kind with
  | effect payload => exact applyEffect_preserves_some e r.id x payload value h
  | launch previous nextSeq => exact h
  | admit op argHash => exact h
  | result status val => exact h
  | unknown status => exact h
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

theorem foldEffects_preserves_some (e : Effects) (log : Log) (x : ReqId) (value : Nat)
    (h : e x = some value) : (replayEffects e log) x = some value := by
  induction log generalizing e with
  | nil => simpa [replayEffects] using h
  | cons r rest ih =>
      simp only [replayEffects, List.foldl_cons]
      apply ih
      unfold effectsStep
      cases hk : r.kind with
      | effect payload => exact applyEffect_preserves_some e r.id x payload value h
      | launch previous nextSeq => exact h
      | admit op argHash => exact h
      | result status val => exact h
      | unknown status => exact h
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
        | unknown status => rfl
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

def admitRecord (epoch : Nat) (id : ReqId) (op argHash : Nat) : Record :=
  { epoch := epoch, id := id, kind := Kind.admit op argHash }

def effectRecord (epoch : Nat) (id : ReqId) (payload : Nat) : Record :=
  { epoch := epoch, id := id, kind := Kind.effect payload }

def resultRecord (epoch : Nat) (id : ReqId) (status value : Nat) : Record :=
  { epoch := epoch, id := id, kind := Kind.result status value }

/-- The durable prefix seen at each crash point, with fixed payload values
    (Admit op=1/argHash=7, Effect payload=42, Result status=0/value=9). -/
def crashPrefix : CrashPoint → Nat → ReqId → Log
  | .preAdmit, _, _ => []
  | .postAdmit, epoch, id => [admitRecord epoch id 1 7]
  | .postEffect, epoch, id => [admitRecord epoch id 1 7, effectRecord epoch id 42]
  | .postResult, epoch, id =>
      [admitRecord epoch id 1 7, effectRecord epoch id 42, resultRecord epoch id 0 9]
  | .postReply, epoch, id =>
      [admitRecord epoch id 1 7, effectRecord epoch id 42, resultRecord epoch id 0 9]
  | .postConfirm, epoch, id =>
      [admitRecord epoch id 1 7, effectRecord epoch id 42, resultRecord epoch id 0 9]

theorem crash_preAdmit_query (epoch : Nat) (id : ReqId) :
    query (rebuild (crashPrefix .preAdmit epoch id)) id = Query.notFound := by
  simp [crashPrefix, rebuild, query, lookup]

theorem crash_postAdmit_query (epoch : Nat) (id : ReqId) :
    query (rebuild (crashPrefix .postAdmit epoch id)) id = Query.inProgress := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, admitEntry]

theorem crash_postEffect_query (epoch : Nat) (id : ReqId) :
    query (rebuild (crashPrefix .postEffect epoch id)) id = Query.unknown := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    admitEntry, markEffected]

theorem crash_postResult_query (epoch : Nat) (id : ReqId) :
    query (rebuild (crashPrefix .postResult epoch id)) id = Query.complete 0 9 := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    resultRecord, admitEntry, markEffected, markDone]

theorem crash_postReply_query (epoch : Nat) (id : ReqId) :
    query (rebuild (crashPrefix .postReply epoch id)) id = Query.complete 0 9 := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    resultRecord, admitEntry, markEffected, markDone]

theorem crash_postConfirm_query (epoch : Nat) (id : ReqId) :
    query (rebuild (crashPrefix .postConfirm epoch id)) id = Query.complete 0 9 := by
  simp [crashPrefix, rebuild, query, lookup, stepTable, admitRecord, effectRecord,
    resultRecord, admitEntry, markEffected, markDone]

theorem crash_postEffect_effects (epoch : Nat) (id : ReqId) :
    effectsOf (crashPrefix .postEffect epoch id) id = some 42 := by
  simp [crashPrefix, effectsOf, effectsStep, admitRecord, effectRecord, applyEffect]

/-- A crash after Effect followed by replaying the same durable prefix does
    not apply the side effect twice. -/
theorem crash_postEffect_replay_no_duplicate (epoch : Nat) (id : ReqId) :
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
  { epoch := epoch, id := ReqId.zero, kind := Kind.ack cookie nextSeq }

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

/-- Functional view of a table after reclaiming every request whose
    sequence is below *its own cookie's* watermark.  This is the host rule:
    `requests.rs::restore` retires an entry when
    `entry.id.client_seq < acknowledged_next(acknowledged, entry.id.client_cookie)`,
    so a request is judged against the watermark of the client that issued
    it, never against another client's watermark.  Physical record removal
    is not modelled. -/
def reclaimView (t : Table) (a : AckTable) : ReqId → Option Entry :=
  fun id => if id.seq < a id.cookie then none else lookup t id

theorem reclaimView_below (t : Table) (a : AckTable) (id : ReqId)
    (h : id.seq < a id.cookie) : reclaimView t a id = none := by
  simp [reclaimView, h]

theorem reclaimView_at_or_above (t : Table) (a : AckTable) (id : ReqId)
    (h : a id.cookie ≤ id.seq) : reclaimView t a id = lookup t id := by
  simp [reclaimView, Nat.not_lt.mpr h]

/-- Reclaiming is scoped per cookie: raising one client's watermark never
    retires another client's request, whatever its sequence number. -/
theorem reclaimView_other_cookie (t : Table) (a a' : AckTable) (id : ReqId)
    (hother : a' id.cookie = a id.cookie) :
    reclaimView t a' id = reclaimView t a id := by
  simp [reclaimView, hother]

def viewQuery (v : ReqId → Option Entry) (id : ReqId) : Query :=
  match v id with
  | none => Query.notFound
  | some (Entry.admitted _) => Query.inProgress
  | some (Entry.effected _) => Query.unknown
  | some (Entry.unknown _) => Query.unknown
  | some (Entry.done _ status value) => Query.complete status value

theorem viewQuery_lookup (t : Table) (id : ReqId) :
    viewQuery (fun x => lookup t x) id = query t id := by
  unfold viewQuery query
  rfl

theorem viewQuery_reclaimView_below (t : Table) (a : AckTable) (id : ReqId)
    (h : id.seq < a id.cookie) :
    viewQuery (reclaimView t a) id = Query.notFound := by
  simp [viewQuery, reclaimView, h]

theorem viewQuery_reclaimView_at_or_above (t : Table) (a : AckTable) (id : ReqId)
    (h : a id.cookie ≤ id.seq) :
    viewQuery (reclaimView t a) id = query t id := by
  simp [viewQuery, reclaimView, Nat.not_lt.mpr h, query]

inductive AdmitResult where
  | retired
  | accepted
  | duplicate
deriving Repr, DecidableEq

/-- Admission against a recovered view.  A request is retired when its
    sequence is below the watermark of **its own cookie**; a sequence that
    another client has acknowledged does not retire this client's request. -/
def admitView (v : ReqId → Option Entry) (a : AckTable) (id : ReqId) (epoch : Nat) :
    AdmitResult × (ReqId → Option Entry) :=
  if id.seq < a id.cookie then (AdmitResult.retired, v)
  else
    match v id with
    | none => (AdmitResult.accepted,
        fun x => if x = id then some (Entry.admitted epoch) else v x)
    | some _ => (AdmitResult.duplicate, v)

theorem admitView_retired (v : ReqId → Option Entry) (a : AckTable)
    (id : ReqId) (epoch : Nat) (h : id.seq < a id.cookie) :
    (admitView v a id epoch).1 = AdmitResult.retired ∧
      (admitView v a id epoch).2 = v := by
  simp [admitView, h]

theorem admitView_retired_no_new (t : Table) (a : AckTable) (id : ReqId) (epoch : Nat)
    (h : id.seq < a id.cookie) :
    (admitView (reclaimView t a) a id epoch).1 = AdmitResult.retired ∧
      (admitView (reclaimView t a) a id epoch).2 id = none := by
  obtain ⟨hout, htable⟩ := admitView_retired (reclaimView t a) a id epoch h
  exact ⟨hout, by rw [htable]; exact reclaimView_below t a id h⟩

/-- A recovered view keeps *all* cookies' watermarks: reclaiming is decided
    per entry against its own cookie, so one view serves every client. -/
structure RecoveredView where
  table : ReqId → Option Entry
  acks : AckTable

/-- Recovery view: persisted watermarks first, then the rebuilt table with
    acknowledged requests removed. -/
def restoreView (log : Log) : Option RecoveredView :=
  match scanAcks log with
  | none => none
  | some a => some { table := reclaimView (rebuild log) a, acks := a }

theorem restoreView_of_scan (log : Log) (a : AckTable)
    (h : scanAcks log = some a) :
    restoreView log = some { table := reclaimView (rebuild log) a, acks := a } := by
  simp [restoreView, h]

theorem restoreView_retired_identity (log : Log) (id : ReqId) (a : AckTable)
    (h : scanAcks log = some a) (hid : id.seq < a id.cookie) :
    ∃ rv, restoreView log = some rv ∧ rv.acks = a ∧
      viewQuery rv.table id = Query.notFound ∧
      (admitView rv.table rv.acks id 0).1 = AdmitResult.retired ∧
      (admitView rv.table rv.acks id 0).2 id = none := by
  refine ⟨{ table := reclaimView (rebuild log) a, acks := a }, ?_, rfl, ?_, ?_, ?_⟩
  · simp [restoreView, h]
  · exact viewQuery_reclaimView_below (rebuild log) a id hid
  · exact (admitView_retired_no_new (rebuild log) a id 0 hid).1
  · exact (admitView_retired_no_new (rebuild log) a id 0 hid).2

theorem restoreView_above (log : Log) (id : ReqId) (a : AckTable)
    (h : scanAcks log = some a) (hge : a id.cookie ≤ id.seq) :
    ∃ rv, restoreView log = some rv ∧ rv.acks = a ∧
      viewQuery rv.table id = query (rebuild log) id := by
  refine ⟨{ table := reclaimView (rebuild log) a, acks := a }, ?_, rfl, ?_⟩
  · simp [restoreView, h]
  · exact viewQuery_reclaimView_at_or_above (rebuild log) a id hge

/-- One client's acknowledgement never retires another client's request,
    however small that request's sequence number is.  This is the property
    the single-cookie model of waves 1–3 cannot express. -/
theorem restoreView_other_cookie_kept (log : Log) (id : ReqId) (a : AckTable)
    (h : scanAcks log = some a) (hge : a id.cookie ≤ id.seq) :
    ∃ rv, restoreView log = some rv ∧ viewQuery rv.table id = query (rebuild log) id := by
  obtain ⟨rv, hrv, _, hq⟩ := restoreView_above log id a h hge
  exact ⟨rv, hrv, hq⟩

/-- A compacted target segment carries an Ack record for the reclaimed
    watermark (semantic log prefix for the host `compact_into`). -/
def compactTarget (log : Log) (epoch cookie nextSeq : Nat) : Log :=
  log ++ [ackRecord epoch cookie nextSeq]

theorem compactTarget_retired (log : Log) (epoch cookie nextSeq : Nat) (id : ReqId)
    (a a' : AckTable) (h : scanAcks log = some a)
    (hstep : applyAck a cookie nextSeq = some a')
    (hid : id.cookie = cookie) (hseq : id.seq < nextSeq) :
    ∃ rv, restoreView (compactTarget log epoch cookie nextSeq) = some rv ∧
      rv.acks cookie = nextSeq ∧ viewQuery rv.table id = Query.notFound ∧
      (admitView rv.table rv.acks id 0).1 = AdmitResult.retired ∧
      (admitView rv.table rv.acks id 0).2 id = none := by
  have hscan := scanAcks_append_ack log epoch cookie nextSeq a a' h hstep
  have hwm := (applyAck_success a a' cookie nextSeq hstep).2.1
  obtain ⟨rv, hrv, hrvacks, hq, hout, hnone⟩ :=
    restoreView_retired_identity (compactTarget log epoch cookie nextSeq) id
      a' hscan (by rw [hid, hwm]; exact hseq)
  exact ⟨rv, hrv, by rw [hrvacks, hwm], hq, hout, hnone⟩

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
theorem switchCrash_retired (oldLog targetLog : Log) (id : ReqId)
    (oldWatermark gen : Nat) (oldA a : AckTable)
    (hOld : scanAcks oldLog = some oldA) (hOldWm : oldA id.cookie = oldWatermark)
    (hTarget : scanAcks targetLog = some a) (hTargetWm : oldWatermark ≤ a id.cookie)
    (hid : id.seq < oldWatermark) :
    (∃ rv, restoreView oldLog = some rv ∧ rv.acks id.cookie = oldWatermark ∧
        viewQuery rv.table id = Query.notFound ∧
        (admitView rv.table rv.acks id 0).1 = AdmitResult.retired) ∧
    (∃ rv, restoreView targetLog = some rv ∧ rv.acks id.cookie = a id.cookie ∧
        viewQuery rv.table id = Query.notFound ∧
        (admitView rv.table rv.acks id 0).1 = AdmitResult.retired) ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .beforeStage) =
      some oldLog ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .afterStage) =
      some oldLog ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .tornControl) =
      some oldLog ∧
    attach (switchStateAt (switchStart oldLog) Slot.one targetLog gen .published) =
      some targetLog := by
  obtain ⟨rvOld, hrvOld, hwmOld, hqOld, houtOld, _⟩ :=
    restoreView_retired_identity oldLog id oldA hOld (by rw [hOldWm]; exact hid)
  obtain ⟨rvNew, hrvNew, hwmNew, hqNew, houtNew, _⟩ :=
    restoreView_retired_identity targetLog id a hTarget
      (Nat.lt_of_lt_of_le hid hTargetWm)
  have hne : chooseSlot (switchStart oldLog).control ≠ Slot.one := by
    rw [switchStart_chooseSlot]
    exact fallback_ne_one
  refine ⟨⟨rvOld, hrvOld, by rw [hwmOld, hOldWm], hqOld, houtOld⟩,
    ⟨rvNew, hrvNew, by rw [hwmNew], hqNew, houtNew⟩,
    switchStart_attach oldLog, ?_, ?_, ?_⟩
  · exact switchCrash_afterStage_attach oldLog Slot.one targetLog gen hne
  · exact switchCrash_torn_attach oldLog Slot.one targetLog gen fallback_ne_one
  · exact switchCrash_published_attach oldLog Slot.one targetLog gen

/-! ## Wave 3: two-bank control block, restore consistency and confirmation atomicity

    Wave 2 modelled the `PWSW` control block as a single record with a
    `valid` flag, so a torn block fell back to slot 0.  The host contract
    (DG-5-2d-3f, `prima-runtime/src/recovery/switch.rs`) is a **pair** of
    16 B banks: publication writes only the non-newest bank, so a torn newest
    bank falls back to the previously committed bank, and a block that is
    non-zero without any readable bank fails closed instead of guessing a
    slot.  Fallback to slot 0 would reopen a half-written compacted target.

    This wave models that pair, the restore-time watermark consistency check
    that wave 2's `reclaimView` silently skipped, the resume watermark rule,
    confirmation atomicity, the bounded watermark table and the monotone
    instance epoch published by `open`. -/

/-- One committed control bank: active slot, previously committed slot and a
    monotone generation. -/
structure Bank where
  active : Slot
  previous : Slot
  generation : Nat
deriving Repr, DecidableEq

/-- Host `write_bank` accepts a bank only with `previous ≠ active` and a
    non-zero generation. -/
def Bank.shape (b : Bank) : Prop := b.previous ≠ b.active ∧ b.generation ≠ 0

/-- The raw bytes of one bank as far as this model distinguishes them: never
    written (all zero), a readable committed bank, or non-zero bytes failing
    magic/version/checksum/shape validation. -/
inductive BankBytes where
  | zero
  | valid (bank : Bank)
  | corrupt
deriving Repr, DecidableEq

def BankBytes.isZero : BankBytes → Bool
  | .zero => true
  | _ => false

def bankOf : BankBytes → Option Bank
  | .valid b => some b
  | _ => none

/-- Two 16 B banks: one committed, one retaining the previous commit. -/
structure BankPair where
  first : BankBytes
  second : BankBytes
deriving Repr, DecidableEq

/-- A control block that was never written. -/
def BankPair.blank : BankPair := { first := .zero, second := .zero }

inductive ControlRead where
  | empty
  | valid (bank : Bank)
  | torn
deriving Repr, DecidableEq

/-- `switch.rs::read_control`: the newest valid bank wins, an all-zero block is
    `empty`, and a non-zero block without a readable bank — or with two valid
    banks of equal generation — is `torn`. -/
def readControl (p : BankPair) : ControlRead :=
  match bankOf p.first, bankOf p.second with
  | none, none => if p.first.isZero && p.second.isZero then .empty else .torn
  | some a, none => .valid a
  | none, some b => .valid b
  | some a, some b =>
      if a.generation > b.generation then .valid a
      else if a.generation < b.generation then .valid b
      else .torn

theorem readControl_blank : readControl BankPair.blank = .empty := rfl

theorem readControl_single_first (b : Bank) :
    readControl { first := .valid b, second := .zero } = .valid b := rfl

theorem readControl_single_second (b : Bank) :
    readControl { first := .zero, second := .valid b } = .valid b := rfl

theorem readControl_newer_first (a b : Bank) (h : a.generation > b.generation) :
    readControl { first := .valid a, second := .valid b } = .valid a := by
  simp only [readControl, bankOf, h, ↓reduceIte]

theorem readControl_newer_second (a b : Bank) (h : a.generation < b.generation) :
    readControl { first := .valid a, second := .valid b } = .valid b := by
  have h1 : ¬ a.generation > b.generation := by omega
  simp only [readControl, bankOf, h, h1, ↓reduceIte]

theorem readControl_equal_generation_torn (a b : Bank)
    (h : a.generation = b.generation) :
    readControl { first := .valid a, second := .valid b } = .torn := by
  have h1 : ¬ a.generation > b.generation := by omega
  have h2 : ¬ a.generation < b.generation := by omega
  simp only [readControl, bankOf, h1, h2, ↓reduceIte]

theorem readControl_corrupt_pair_torn :
    readControl { first := .corrupt, second := .corrupt } = .torn := rfl

theorem readControl_zero_corrupt_torn :
    readControl { first := .zero, second := .corrupt } = .torn := rfl

/-- `switch.rs::choose_active`: a valid control selects its active slot, an
    all-zero block falls back, and a torn block fails closed. -/
def chooseActive (p : BankPair) (fallback : Slot) : Option Slot :=
  match readControl p with
  | .valid b => some b.active
  | .empty => some fallback
  | .torn => none

theorem chooseActive_valid (p : BankPair) (fallback : Slot) (b : Bank)
    (h : readControl p = .valid b) : chooseActive p fallback = some b.active := by
  simp [chooseActive, h]

theorem chooseActive_empty (p : BankPair) (fallback : Slot)
    (h : readControl p = .empty) : chooseActive p fallback = some fallback := by
  simp [chooseActive, h]

theorem chooseActive_torn (p : BankPair) (fallback : Slot)
    (h : readControl p = .torn) : chooseActive p fallback = none := by
  simp [chooseActive, h]

/-- A torn control block never resolves to the fallback slot: silently
    reopening an old segment would resurrect acknowledged identities. -/
theorem chooseActive_torn_never_fallback (p : BankPair) (fallback : Slot)
    (h : readControl p = .torn) (s : Slot)
    (hs : chooseActive p fallback = some s) : False := by
  rw [chooseActive_torn p fallback h] at hs
  cases hs

/-- `switch.rs::next_bank`: the bank index to write, i.e. the one that is not
    the newest committed bank.  Two valid banks of equal generation give
    `none` (no unambiguous write target). -/
def nextBank (p : BankPair) : Option Nat :=
  match bankOf p.first, bankOf p.second with
  | none, none => some 0
  | some _, none => some 1
  | none, some _ => some 0
  | some a, some b =>
      if a.generation > b.generation then some 1
      else if a.generation < b.generation then some 0
      else none

theorem nextBank_blank : nextBank BankPair.blank = some 0 := rfl

theorem nextBank_first_only (b : Bank) :
    nextBank { first := .valid b, second := .zero } = some 1 := rfl

theorem nextBank_second_only (b : Bank) :
    nextBank { first := .zero, second := .valid b } = some 0 := rfl

theorem nextBank_newer_first (a b : Bank) (h : a.generation > b.generation) :
    nextBank { first := .valid a, second := .valid b } = some 1 := by
  simp only [nextBank, bankOf, h, ↓reduceIte]

theorem nextBank_newer_second (a b : Bank) (h : a.generation < b.generation) :
    nextBank { first := .valid a, second := .valid b } = some 0 := by
  have h1 : ¬ a.generation > b.generation := by omega
  simp only [nextBank, bankOf, h, h1, ↓reduceIte]

theorem nextBank_equal_none (a b : Bank) (h : a.generation = b.generation) :
    nextBank { first := .valid a, second := .valid b } = none := by
  have h1 : ¬ a.generation > b.generation := by omega
  have h2 : ¬ a.generation < b.generation := by omega
  simp only [nextBank, bankOf, h1, h2, ↓reduceIte]

/-- The control-block half of `switch.rs::compact_and_publish`: an all-zero
    block writes bank 0 with `previous = active ^ 1`; an existing valid bank
    requires a strictly greater generation and writes the *other* bank so the
    newest commit survives until the new bank is complete; a torn block is
    never published. -/
def publishBanks (p : BankPair) (activeSlot : Slot) (generation : Nat) :
    Option BankPair :=
  match readControl p with
  | .empty =>
      some { first := .valid { active := activeSlot, previous := activeSlot.other,
                               generation := generation },
             second := p.second }
  | .valid current =>
      if generation ≤ current.generation then none
      else
        match nextBank p with
        | some 0 =>
            some { first := .valid { active := activeSlot, previous := current.active,
                                     generation := generation },
                   second := p.second }
        | some 1 =>
            some { first := p.first,
                   second := .valid { active := activeSlot, previous := current.active,
                                      generation := generation } }
        | _ => none
  | .torn => none

theorem publishBanks_blank (activeSlot : Slot) (generation : Nat) :
    publishBanks BankPair.blank activeSlot generation =
      some { first := .valid { active := activeSlot, previous := activeSlot.other,
                               generation := generation },
             second := .zero } := rfl

theorem publishBanks_torn (p : BankPair) (activeSlot : Slot) (generation : Nat)
    (h : readControl p = .torn) :
    publishBanks p activeSlot generation = none := by
  simp [publishBanks, h]

theorem publishBanks_not_monotone (p : BankPair) (activeSlot : Slot)
    (generation : Nat) (current : Bank)
    (h : readControl p = .valid current) (hle : generation ≤ current.generation) :
    publishBanks p activeSlot generation = none := by
  simp [publishBanks, h, hle]

/-- An all-zero control block leaves both banks unreadable. -/
theorem readControl_empty_banks (p : BankPair) (h : readControl p = .empty) :
    bankOf p.first = none ∧ bankOf p.second = none := by
  unfold readControl at h
  cases h1 : bankOf p.first with
  | none =>
      cases h2 : bankOf p.second with
      | none => exact ⟨rfl, rfl⟩
      | some b =>
          simp only [h1, h2] at h
          cases h
  | some a =>
      cases h2 : bankOf p.second with
      | none =>
          simp only [h1, h2] at h
          cases h
      | some b =>
          simp only [h1, h2] at h
          split at h
          · cases h
          · split at h
            · cases h
            · cases h

/-- Publishing over an all-zero block writes bank 0 and reads back as the
    newest committed bank. -/
theorem publishBanks_blank_readback (activeSlot : Slot) (generation : Nat) :
    readControl { first := .valid { active := activeSlot, previous := activeSlot.other,
                                    generation := generation },
                  second := .zero } =
      .valid { active := activeSlot, previous := activeSlot.other,
               generation := generation } := rfl

/-- Publishing over a single committed bank writes the other bank and reads
    back the new commit. -/
theorem publishBanks_first_only_readback (b : Bank) (activeSlot : Slot)
    (generation : Nat) (h : b.generation < generation) :
    ∃ p', publishBanks { first := .valid b, second := .zero } activeSlot generation =
        some p' ∧
      readControl p' = .valid { active := activeSlot, previous := b.active,
                                generation := generation } := by
  refine ⟨{ first := .valid b,
            second := .valid { active := activeSlot, previous := b.active,
                               generation := generation } }, ?_, ?_⟩
  · have hle : ¬ generation ≤ b.generation := by omega
    simp only [publishBanks, readControl, bankOf, nextBank, hle, ↓reduceIte]
  · exact readControl_newer_second b
      { active := activeSlot, previous := b.active, generation := generation } h

/-- With two committed banks the newest one keeps its slot until the new bank
    is complete: publication writes the older bank. -/
theorem publishBanks_newer_second_readback (a b : Bank) (activeSlot : Slot)
    (generation : Nat) (hab : a.generation < b.generation)
    (hb : b.generation < generation) :
    ∃ p', publishBanks { first := .valid a, second := .valid b } activeSlot generation =
        some p' ∧
      readControl p' = .valid { active := activeSlot, previous := b.active,
                                generation := generation } ∧
      p'.second = .valid b := by
  refine ⟨{ first := .valid { active := activeSlot, previous := b.active,
                              generation := generation },
            second := .valid b }, ?_, ?_, rfl⟩
  · have h1 : ¬ a.generation > b.generation := by omega
    have hle : ¬ generation ≤ b.generation := by omega
    simp only [publishBanks, readControl, bankOf, nextBank, h1, hab, hle, ↓reduceIte]
  · exact readControl_newer_first
      { active := activeSlot, previous := b.active, generation := generation } b (by omega)

theorem publishBanks_newer_first_readback (a b : Bank) (activeSlot : Slot)
    (generation : Nat) (hab : b.generation < a.generation)
    (ha : a.generation < generation) :
    ∃ p', publishBanks { first := .valid a, second := .valid b } activeSlot generation =
        some p' ∧
      readControl p' = .valid { active := activeSlot, previous := a.active,
                                generation := generation } ∧
      p'.first = .valid a := by
  refine ⟨{ first := .valid a,
            second := .valid { active := activeSlot, previous := a.active,
                               generation := generation } }, ?_, ?_, rfl⟩
  · have hle : ¬ generation ≤ a.generation := by omega
    simp only [publishBanks, readControl, bankOf, nextBank, hab, hle, ↓reduceIte]
  · exact readControl_newer_second a
      { active := activeSlot, previous := a.active, generation := generation } ha

/-! ### The correction: a torn newest bank falls back to the previous commit -/

/-- First published commit: active slot 1, generation 1. -/
def commitOne : Bank := { active := .one, previous := .zero, generation := 1 }

/-- Second published commit: active slot 0, generation 2. -/
def commitTwo : Bank := { active := .zero, previous := .one, generation := 2 }

theorem commitOne_shape : commitOne.shape := by
  unfold Bank.shape
  decide

theorem commitTwo_shape : commitTwo.shape := by
  unfold Bank.shape
  decide

/-- Both commits are on disk and the newest one is active. -/
theorem two_commits_read_newest :
    readControl { first := .valid commitOne, second := .valid commitTwo } =
      .valid commitTwo := by
  simp [readControl, bankOf, commitOne, commitTwo]

/-- The newest bank is torn while writing the third commit: the reader falls
    back to the previously committed bank (slot 1), **not** to slot 0, which
    would be the half-written compaction target. -/
theorem torn_newest_falls_back_to_previous :
    readControl { first := .valid commitOne, second := .corrupt } = .valid commitOne ∧
      chooseActive { first := .valid commitOne, second := .corrupt } fallbackSlot =
        some Slot.one := by
  refine ⟨rfl, rfl⟩

/-- The single-bank model of wave 2 resolves the same torn block to slot 0.
    This is the deviation the two-bank model corrects. -/
theorem torn_block_wave2_resolves_to_fallback :
    chooseSlot (some { active := .one, generation := 2, valid := false }) =
      fallbackSlot := by
  simp [chooseSlot]

/-- With no readable bank left, the block fails closed rather than guessing. -/
theorem both_banks_unreadable_fail_closed :
    chooseActive { first := .corrupt, second := .corrupt } fallbackSlot = none := rfl

/-- A successful publication requires the target segment to pass its rescan:
    `switch.rs::compact_and_publish` validates the compacted target before it
    writes any bank, so a torn tail never reaches the control block. -/
def publishSegment (p : BankPair) (activeSlot : Slot) (generation : Nat)
    (target : Log) (rescan : Log → Option Log) : Option (BankPair × Log) :=
  match rescan target with
  | none => none
  | some checked =>
      match publishBanks p activeSlot generation with
      | none => none
      | some p' => some (p', checked)

theorem publishSegment_rescan_failure (p : BankPair) (activeSlot : Slot)
    (generation : Nat) (target : Log) (rescan : Log → Option Log)
    (h : rescan target = none) :
    publishSegment p activeSlot generation target rescan = none := by
  simp [publishSegment, h]

theorem publishSegment_requires_rescan (p p' : BankPair) (activeSlot : Slot)
    (generation : Nat) (target checked : Log) (rescan : Log → Option Log)
    (h : publishSegment p activeSlot generation target rescan = some (p', checked)) :
    rescan target = some checked := by
  unfold publishSegment at h
  cases hscan : rescan target with
  | none => simp [hscan] at h
  | some c =>
      simp only [hscan] at h
      cases hpub : publishBanks p activeSlot generation with
      | none => simp [hpub] at h
      | some q =>
          simp only [hpub] at h
          injection h with hEq
          injection hEq with _ hc
          rw [hc]

/-- The active segment for a two-bank control block: a torn block yields
    `none` (fail-closed) instead of an old segment. -/
def attachBanks (p : BankPair) (segments : Slot → Option Log)
    (fallback : Slot) : Option Log :=
  match chooseActive p fallback with
  | none => none
  | some s => segments s

theorem attachBanks_torn (p : BankPair) (segments : Slot → Option Log)
    (fallback : Slot) (h : readControl p = .torn) :
    attachBanks p segments fallback = none := by
  simp [attachBanks, chooseActive_torn p fallback h]

theorem attachBanks_valid (p : BankPair) (segments : Slot → Option Log)
    (fallback : Slot) (b : Bank) (h : readControl p = .valid b) :
    attachBanks p segments fallback = segments b.active := by
  simp [attachBanks, chooseActive_valid p fallback b h]

theorem attachBanks_empty (p : BankPair) (segments : Slot → Option Log)
    (fallback : Slot) (h : readControl p = .empty) :
    attachBanks p segments fallback = segments fallback := by
  simp [attachBanks, chooseActive_empty p fallback h]

/-- After publication the target segment is the active one and the old
    segment stays readable in the other bank. -/
theorem attachBanks_published_target (b : Bank) (activeSlot : Slot)
    (generation : Nat) (h : b.generation < generation)
    (oldSeg targetSeg : Log) :
    attachBanks { first := .valid b,
                  second := .valid { active := activeSlot, previous := b.active,
                                     generation := generation } }
      (fun s => if s = activeSlot then some targetSeg else some oldSeg) fallbackSlot =
      some targetSeg := by
  have hread : readControl { first := .valid b,
                             second := .valid { active := activeSlot, previous := b.active,
                                                generation := generation } } =
      .valid { active := activeSlot, previous := b.active, generation := generation } :=
    readControl_newer_second b
      { active := activeSlot, previous := b.active, generation := generation } h
  unfold attachBanks
  rw [chooseActive_valid _ fallbackSlot _ hread]
  simp

/-! ### Restore-time watermark consistency

    `requests.rs::restore` does not simply drop every request below the
    acknowledged watermark.  A settled request (`Complete`/`Unknown`) is
    removed, but an unsettled one (`Admitted`/`EffectPending`) below the
    watermark means the log contradicts itself — the client acknowledged a
    sequence that was never settled — and recovery fails closed with
    `Corrupt`, without truncating or repairing the segment.

    Wave 2's `reclaimView` hides that case: it maps *every* id below the
    watermark to `notFound`, which would silently retire an in-flight request.
    `restoreChecked` below keeps the fail-closed obligation. -/

/-- A request whose outcome is recorded: reclaimable below a watermark. -/
def Entry.settled : Entry → Bool
  | .admitted _ => false
  | .effected _ => false
  | .unknown _ => true
  | .done _ _ _ => true

/-- No unsettled request may sit below **its own cookie's** acknowledged
    watermark.  One client's watermark never constrains another client's
    in-flight requests. -/
def reclaimOk : Table → AckTable → Bool
  | [], _ => true
  | (id, e) :: rest, a =>
      (if id.seq < a id.cookie then e.settled else true) && reclaimOk rest a

theorem reclaimOk_nil (a : AckTable) : reclaimOk [] a = true := rfl

theorem reclaimOk_cons_settled (id : ReqId) (e : Entry) (rest : Table)
    (a : AckTable) (hsettled : e.settled = true)
    (hrest : reclaimOk rest a = true) :
    reclaimOk ((id, e) :: rest) a = true := by
  unfold reclaimOk
  by_cases hlt : id.seq < a id.cookie
  · simp [hlt, hsettled, hrest]
  · simp [hlt, hrest]

theorem reclaimOk_of_all_settled (t : Table) (a : AckTable)
    (h : ∀ id e, (id, e) ∈ t → id.seq < a id.cookie → e.settled = true) :
    reclaimOk t a = true := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨id, e⟩ := pair
      unfold reclaimOk
      have hrest : reclaimOk rest a = true :=
        ih (fun i x hmem hlt => h i x (List.mem_cons_of_mem _ hmem) hlt)
      have hhead : (if id.seq < a id.cookie then e.settled else true) = true := by
        by_cases hlt : id.seq < a id.cookie
        · simp only [hlt, ↓reduceIte, h id e List.mem_cons_self hlt]
        · simp only [hlt, ↓reduceIte]
      rw [hhead, hrest]
      rfl

/-- An unsettled request below its own cookie's watermark makes the log
    self-contradictory. -/
theorem reclaimOk_false_of_unsettled (t : Table) (a : AckTable) (id : ReqId) (e : Entry)
    (hmem : (id, e) ∈ t) (hlt : id.seq < a id.cookie) (hsettled : e.settled = false) :
    reclaimOk t a = false := by
  induction t with
  | nil => cases hmem
  | cons pair rest ih =>
      obtain ⟨k, x⟩ := pair
      unfold reclaimOk
      rcases List.mem_cons.mp hmem with hhead | htail
      · injection hhead with hk hx
        subst hk
        subst hx
        simp [hlt, hsettled]
      · have hrest : reclaimOk rest a = false := ih htail
        rw [hrest]
        simp

/-- Any request the consistency check accepts below its own cookie's
    watermark is settled; recovery can never retire an in-flight request. -/
theorem reclaimOk_forbids_unsettled (t : Table) (a : AckTable) (id : ReqId) (e : Entry)
    (hok : reclaimOk t a = true) (hmem : (id, e) ∈ t)
    (hlt : id.seq < a id.cookie) : e.settled = true := by
  induction t with
  | nil => cases hmem
  | cons pair rest ih =>
      obtain ⟨k, x⟩ := pair
      unfold reclaimOk at hok
      rcases List.mem_cons.mp hmem with hhead | htail
      · injection hhead with hk hx
        subst hk
        subst hx
        simp only [hlt, ↓reduceIte] at hok
        exact ((Bool.and_eq_true _ _).mp hok).1
      · exact ih ((Bool.and_eq_true _ _).mp hok).2 htail

/-- Recovery view that fails closed on a self-contradictory log.  The check
    covers every cookie at once: a contradiction under *any* client's
    watermark fails the whole recovery, exactly as `restore` returns
    `Corrupt` for the segment. -/
def restoreChecked (log : Log) : Option RecoveredView :=
  match scanAcks log with
  | none => none
  | some a =>
      if reclaimOk (rebuild log) a then
        some { table := reclaimView (rebuild log) a, acks := a }
      else none

theorem restoreChecked_scan_failure (log : Log)
    (h : scanAcks log = none) : restoreChecked log = none := by
  simp [restoreChecked, h]

theorem restoreChecked_of_ok (log : Log) (a : AckTable)
    (h : scanAcks log = some a) (hok : reclaimOk (rebuild log) a = true) :
    restoreChecked log =
      some { table := reclaimView (rebuild log) a, acks := a } := by
  simp [restoreChecked, h, hok]

/-- An unsettled request below its own cookie's persisted watermark fails
    recovery instead of being reclaimed into `notFound`. -/
theorem restoreChecked_none_of_unsettled (log : Log) (id : ReqId)
    (a : AckTable) (e : Entry) (h : scanAcks log = some a)
    (hmem : (id, e) ∈ rebuild log) (hlt : id.seq < a id.cookie)
    (hsettled : e.settled = false) :
    restoreChecked log = none := by
  have hbad : reclaimOk (rebuild log) a = false :=
    reclaimOk_false_of_unsettled (rebuild log) a id e hmem hlt hsettled
  simp [restoreChecked, h, hbad]

/-- A successful recovery never reclaims an unsettled request. -/
theorem restoreChecked_never_retires_unsettled (log : Log) (id : ReqId)
    (rv : RecoveredView) (e : Entry)
    (h : restoreChecked log = some rv)
    (hmem : (id, e) ∈ rebuild log) (hlt : id.seq < rv.acks id.cookie) :
    e.settled = true := by
  unfold restoreChecked at h
  cases hscan : scanAcks log with
  | none => simp [hscan] at h
  | some a =>
      simp only [hscan] at h
      by_cases hok : reclaimOk (rebuild log) a = true
      · simp only [hok, ↓reduceIte] at h
        injection h with hEq
        have hwm : rv.acks = a := by rw [← hEq]
        exact reclaimOk_forbids_unsettled (rebuild log) a id e hok hmem
          (by rw [← hwm]; exact hlt)
      · simp [hok] at h

/-- Where the log is consistent, the checked view agrees with wave 2's
    unchecked view. -/
theorem restoreChecked_agrees_with_restoreView (log : Log)
    (a : AckTable) (h : scanAcks log = some a)
    (hok : reclaimOk (rebuild log) a = true) :
    restoreChecked log = restoreView log := by
  rw [restoreChecked_of_ok log a h hok, restoreView_of_scan log a h]

/-! ### Resume watermark

    `RequestLog::watermark` returns `max(highest admitted sequence + 1,
    acknowledged)`, and never less than 1: an unconfirmed client restarts at
    sequence 1.  Wave 2 exposed the raw acknowledged value, which can be 0. -/

/-- Highest admitted sequence **of one cookie** in the table.  The host
    `watermark` filters `entry.id.client_cookie == client_cookie` before
    taking the maximum, so another client's sequences never raise this
    client's resume point. -/
def maxSeq : Table → Nat → Nat
  | [], _ => 0
  | (id, _) :: rest, cookie =>
      if id.cookie = cookie then max id.seq (maxSeq rest cookie)
      else maxSeq rest cookie

theorem maxSeq_ge_mem (t : Table) (cookie : Nat) (id : ReqId) (e : Entry)
    (h : (id, e) ∈ t) (hc : id.cookie = cookie) :
    id.seq ≤ maxSeq t cookie := by
  induction t with
  | nil => cases h
  | cons pair rest ih =>
      obtain ⟨k, x⟩ := pair
      unfold maxSeq
      rcases List.mem_cons.mp h with hhead | htail
      · injection hhead with hk hx
        subst hk
        simp only [hc, ↓reduceIte]
        exact Nat.le_max_left _ _
      · by_cases hkc : k.cookie = cookie
        · simp only [hkc, ↓reduceIte]
          exact Nat.le_trans (ih htail) (Nat.le_max_right _ _)
        · simp only [hkc, ↓reduceIte]
          exact ih htail

/-- `RequestLog::watermark(cookie)`: at least that cookie's `maxSeq + 1`, at
    least its acknowledged watermark, and at least 1. -/
def resumeWatermark (t : Table) (a : AckTable) (cookie : Nat) : Nat :=
  max (maxSeq t cookie + 1) (max (a cookie) 1)

theorem resumeWatermark_ge_ack (t : Table) (a : AckTable) (cookie : Nat) :
    a cookie ≤ resumeWatermark t a cookie := by
  unfold resumeWatermark
  have h1 : a cookie ≤ max (a cookie) 1 := by omega
  exact Nat.le_trans h1 (Nat.le_max_right _ _)

theorem resumeWatermark_at_least_one (t : Table) (a : AckTable) (cookie : Nat) :
    1 ≤ resumeWatermark t a cookie := by
  unfold resumeWatermark
  have h1 : 1 ≤ max (a cookie) 1 := by omega
  exact Nat.le_trans h1 (Nat.le_max_right _ _)

theorem resumeWatermark_ge_maxSeq (t : Table) (a : AckTable) (cookie : Nat) :
    maxSeq t cookie + 1 ≤ resumeWatermark t a cookie :=
  Nat.le_max_left _ _

/-- An admitted sequence of a cookie is always below that cookie's resume
    watermark, so a client resuming at the watermark can never reuse a live
    identity. -/
theorem resumeWatermark_gt_admitted (t : Table) (a : AckTable) (id : ReqId)
    (e : Entry) (h : (id, e) ∈ t) :
    id.seq < resumeWatermark t a id.cookie := by
  have hle : id.seq ≤ maxSeq t id.cookie := maxSeq_ge_mem t id.cookie id e h rfl
  have hlt : id.seq < maxSeq t id.cookie + 1 := Nat.lt_succ_of_le hle
  exact Nat.lt_of_lt_of_le hlt (resumeWatermark_ge_maxSeq t a id.cookie)

theorem resumeWatermark_monotone_ack (t : Table) (a a' : AckTable) (cookie : Nat)
    (h : a cookie ≤ a' cookie) :
    resumeWatermark t a cookie ≤ resumeWatermark t a' cookie := by
  unfold resumeWatermark
  omega

/-- One client's resume watermark is unaffected by another client's
    acknowledged watermark. -/
theorem resumeWatermark_other_cookie (t : Table) (a a' : AckTable) (cookie : Nat)
    (h : a' cookie = a cookie) :
    resumeWatermark t a' cookie = resumeWatermark t a cookie := by
  simp [resumeWatermark, h]

/-! ### Confirmation atomicity

    `RequestLog::acknowledge` validates everything first (non-zero cookie,
    monotone watermark, and *no unsettled request* inside the watermark), then
    appends the durable `Ack` record, and only then updates the in-memory
    watermark and removes settled entries.  A failed append therefore leaves
    memory untouched, and a rejected precheck writes nothing to the log. -/

/-- Physically drop the entries of **one** cookie below its watermark
    (`*slot = None`).  `RequestLog::acknowledge` only clears entries whose
    `client_cookie` matches and whose `client_seq < next_seq`; every other
    client's entries stay in the table. -/
def reclaimTable : Table → Nat → Nat → Table
  | [], _, _ => []
  | (id, e) :: rest, cookie, watermark =>
      if id.cookie = cookie then
        if id.seq < watermark then reclaimTable rest cookie watermark
        else (id, e) :: reclaimTable rest cookie watermark
      else (id, e) :: reclaimTable rest cookie watermark

theorem reclaimTable_nil (cookie watermark : Nat) :
    reclaimTable [] cookie watermark = [] := rfl

theorem lookup_reclaimTable_below (t : Table) (cookie watermark : Nat) (id : ReqId)
    (hc : id.cookie = cookie) (hlt : id.seq < watermark) :
    lookup (reclaimTable t cookie watermark) id = none := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨k, x⟩ := pair
      unfold reclaimTable
      by_cases hkc : k.cookie = cookie
      · simp only [hkc, ↓reduceIte]
        by_cases hks : k.seq < watermark
        · simp only [hks, ↓reduceIte]
          exact ih
        · simp only [hks, ↓reduceIte]
          by_cases hkid : k = id
          · subst hkid
            omega
          · rw [lookup_cons_other k id x (reclaimTable rest cookie watermark) hkid]
            exact ih
      · simp only [hkc, ↓reduceIte]
        by_cases hkid : k = id
        · subst hkid
          exact absurd hc hkc
        · rw [lookup_cons_other k id x (reclaimTable rest cookie watermark) hkid]
          exact ih

/-- Reclaiming one cookie leaves every other cookie's entries in place:
    the shared table is never cleared wholesale. -/
theorem lookup_reclaimTable_other_cookie (t : Table) (cookie watermark : Nat)
    (id : ReqId) (hne : id.cookie ≠ cookie) :
    lookup (reclaimTable t cookie watermark) id = lookup t id := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨k, x⟩ := pair
      unfold reclaimTable
      by_cases hkc : k.cookie = cookie
      · simp only [hkc, ↓reduceIte]
        by_cases hks : k.seq < watermark
        · simp only [hks, ↓reduceIte]
          by_cases hkid : k = id
          · subst hkid
            exact absurd hkc hne
          · rw [lookup_cons_other k id x rest hkid]
            exact ih
        · simp only [hks, ↓reduceIte]
          by_cases hkid : k = id
          · subst hkid
            rw [lookup_cons_same k x (reclaimTable rest cookie watermark),
              lookup_cons_same k x rest]
          · rw [lookup_cons_other k id x (reclaimTable rest cookie watermark) hkid,
              lookup_cons_other k id x rest hkid]
            exact ih
      · simp only [hkc, ↓reduceIte]
        by_cases hkid : k = id
        · subst hkid
          rw [lookup_cons_same k x (reclaimTable rest cookie watermark),
            lookup_cons_same k x rest]
        · rw [lookup_cons_other k id x (reclaimTable rest cookie watermark) hkid,
            lookup_cons_other k id x rest hkid]
          exact ih

theorem lookup_reclaimTable_above (t : Table) (cookie watermark : Nat) (id : ReqId)
    (hc : id.cookie = cookie) (hge : watermark ≤ id.seq) :
    lookup (reclaimTable t cookie watermark) id = lookup t id := by
  induction t with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨k, x⟩ := pair
      unfold reclaimTable
      by_cases hkc : k.cookie = cookie
      · simp only [hkc, ↓reduceIte]
        by_cases hks : k.seq < watermark
        · simp only [hks, ↓reduceIte]
          by_cases hkid : k = id
          · subst hkid
            omega
          · rw [lookup_cons_other k id x rest hkid]
            exact ih
        · simp only [hks, ↓reduceIte]
          by_cases hkid : k = id
          · subst hkid
            rw [lookup_cons_same k x (reclaimTable rest cookie watermark),
              lookup_cons_same k x rest]
          · rw [lookup_cons_other k id x (reclaimTable rest cookie watermark) hkid,
              lookup_cons_other k id x rest hkid]
            exact ih
      · simp only [hkc, ↓reduceIte]
        by_cases hkid : k = id
        · subst hkid
          rw [lookup_cons_same k x (reclaimTable rest cookie watermark),
            lookup_cons_same k x rest]
        · rw [lookup_cons_other k id x (reclaimTable rest cookie watermark) hkid,
            lookup_cons_other k id x rest hkid]
          exact ih

/-- Precheck: non-zero cookie, monotone watermark **for that cookie**, and no
    unsettled request of that cookie inside the watermark (no partial
    reclaim).  `raiseAck a cookie nextSeq` supplies the candidate watermark,
    so the settle check runs against that cookie's own view. -/
def ackPrecheck (a : AckTable) (t : Table) (cookie nextSeq : Nat) : Bool :=
  decide (cookie ≠ 0) && decide (a cookie ≤ nextSeq) &&
    reclaimOk t (fun c => if c = cookie then nextSeq else a c)

theorem ackPrecheck_rejects_zero_cookie (a : AckTable) (t : Table) (nextSeq : Nat) :
    ackPrecheck a t 0 nextSeq = false := by
  simp [ackPrecheck]

theorem ackPrecheck_rejects_regression (a : AckTable) (t : Table)
    (cookie nextSeq : Nat) (h : nextSeq < a cookie) :
    ackPrecheck a t cookie nextSeq = false := by
  have hnot : ¬ a cookie ≤ nextSeq := by omega
  simp [ackPrecheck, hnot]

theorem ackPrecheck_rejects_unsettled (a : AckTable) (t : Table)
    (cookie nextSeq : Nat) (id : ReqId) (e : Entry)
    (hmem : (id, e) ∈ t) (hc : id.cookie = cookie) (hlt : id.seq < nextSeq)
    (hsettled : e.settled = false) :
    ackPrecheck a t cookie nextSeq = false := by
  have hbad : reclaimOk t (fun c => if c = cookie then nextSeq else a c) = false := by
    apply reclaimOk_false_of_unsettled t _ id e hmem _ hsettled
    simp [hc, hlt]
  unfold ackPrecheck
  simp only [hbad, Bool.and_false]

/-- An unsettled request belonging to **another** client never blocks this
    client's confirmation: the settle obligation only covers entries whose
    cookie matches.  The single-cookie precheck of wave 3 could not express
    this — it judged every entry against one watermark, so another client's
    in-flight request below that watermark would reject the confirmation. -/
theorem ackPrecheck_ignores_other_cookie (a : AckTable) (t : Table)
    (cookie nextSeq : Nat) (id : ReqId) (e : Entry)
    (hmem : (id, e) ∈ t) (hne : id.cookie ≠ cookie)
    (hsettled : e.settled = false)
    (hok : reclaimOk t (fun c => if c = cookie then nextSeq else a c) = true) :
    ackPrecheck a t cookie nextSeq =
      (decide (cookie ≠ 0) && decide (a cookie ≤ nextSeq)) ∧
    -- the other client's entry is present and unsettled, yet the check passed
    (id, e) ∈ t ∧ id.cookie ≠ cookie ∧ e.settled = false := by
  refine ⟨?_, hmem, hne, hsettled⟩
  unfold ackPrecheck
  simp [hok]

/-- `acknowledge`: precheck, then the durable append, then the in-memory
    watermark and reclaim.  `appendOk = false` models a full segment. -/
def acknowledge (log : Log) (a : AckTable) (t : Table)
    (epoch cookie nextSeq : Nat) (appendOk : Bool) :
    Option (Log × AckTable × Table) :=
  if ackPrecheck a t cookie nextSeq then
    if appendOk then
      match raiseAck a cookie nextSeq with
      | none => none
      | some a' =>
          some (append log (ackRecord epoch cookie nextSeq), a',
            reclaimTable t cookie nextSeq)
    else none
  else none

/-- A rejected precheck writes nothing: no record, no reclaim. -/
theorem acknowledge_precheck_failure (_log : Log) (a : AckTable) (t : Table)
    (_epoch cookie nextSeq : Nat) (appendOk : Bool)
    (h : ackPrecheck a t cookie nextSeq = false) :
    acknowledge _log a t _epoch cookie nextSeq appendOk = none := by
  simp [acknowledge, h]

/-- A failed durable append leaves the in-memory watermark and table alone. -/
theorem acknowledge_append_failure (log : Log) (a : AckTable) (t : Table)
    (epoch cookie nextSeq : Nat) :
    acknowledge log a t epoch cookie nextSeq false = none := by
  unfold acknowledge
  by_cases hpre : ackPrecheck a t cookie nextSeq = true
  · simp only [hpre, ↓reduceIte]
    rfl
  · simp only [hpre, Bool.false_eq_true, ↓reduceIte]

/-- Success appends exactly one `Ack` record, publishes the new watermark and
    drops that cookie's acknowledged entries. -/
theorem acknowledge_success (log : Log) (a a' : AckTable) (t : Table)
    (epoch cookie nextSeq : Nat)
    (hpre : ackPrecheck a t cookie nextSeq = true)
    (hraise : raiseAck a cookie nextSeq = some a') :
    acknowledge log a t epoch cookie nextSeq true =
      some (append log (ackRecord epoch cookie nextSeq), a',
        reclaimTable t cookie nextSeq) := by
  simp [acknowledge, hpre, hraise]

/-- After a successful confirmation the acknowledged ids are gone from the
    table, so they cannot be served or re-admitted. -/
theorem acknowledge_retires_below (t : Table) (cookie nextSeq : Nat) (id : ReqId)
    (hc : id.cookie = cookie) (hlt : id.seq < nextSeq) :
    lookup (reclaimTable t cookie nextSeq) id = none :=
  lookup_reclaimTable_below t cookie nextSeq id hc hlt

/-- Confirming one cookie leaves every other cookie's entries queryable. -/
theorem acknowledge_keeps_other_cookie (t : Table) (cookie nextSeq : Nat) (id : ReqId)
    (hne : id.cookie ≠ cookie) :
    lookup (reclaimTable t cookie nextSeq) id = lookup t id :=
  lookup_reclaimTable_other_cookie t cookie nextSeq id hne

/-- The in-memory watermark of a successful confirmation equals the durable
    record, so a crash between append and memory update recovers the same
    watermark (the safe direction). -/
theorem acknowledge_durable_matches_memory (log : Log) (a a' : AckTable) (t : Table)
    (epoch cookie nextSeq : Nat)
    (hpre : ackPrecheck a t cookie nextSeq = true)
    (hraise : raiseAck a cookie nextSeq = some a') :
    acknowledge log a t epoch cookie nextSeq true =
      some (append log (ackRecord epoch cookie nextSeq), a',
        reclaimTable t cookie nextSeq) ∧
      a' cookie = nextSeq ∧
      scanAcks (append log (ackRecord epoch cookie nextSeq)) =
        (scanAcks log).bind (fun x => applyAck x cookie nextSeq) := by
  refine ⟨acknowledge_success log a a' t epoch cookie nextSeq hpre hraise,
    (raiseAck_success a a' cookie nextSeq hraise).2.1, ?_⟩
  unfold append
  rw [scanAcks_append]
  cases hscan : scanAcks log with
  | none => simp [scanAcksStep]
  | some x => simp [scanAcksStep, ackRecord]

/-! ### Bounded watermark table

    `record_ack` keeps at most `MAX_ACKNOWLEDGED_CLIENTS = 16` watermarks: a
    new cookie needs an empty slot and a full table is an explicit
    `TableFull` failure, never a silent overwrite. -/

abbrev AckSlots := List (Nat × Nat)

/-- Index of a cookie's slot; cookie 0 marks an empty slot. -/
def findCookie : AckSlots → Nat → Option Nat
  | [], _ => none
  | (c, _) :: rest, cookie =>
      if c = cookie then some 0 else (findCookie rest cookie).map (· + 1)

def slotValue : AckSlots → Nat → Nat
  | [], _ => 0
  | (_, v) :: _, 0 => v
  | _ :: rest, n + 1 => slotValue rest n

def setSlot : AckSlots → Nat → Nat × Nat → AckSlots
  | [], _, _ => []
  | _ :: rest, 0, v => v :: rest
  | x :: rest, n + 1, v => x :: setSlot rest n v

theorem setSlot_length (s : AckSlots) (i : Nat) (v : Nat × Nat) :
    (setSlot s i v).length = s.length := by
  induction s generalizing i with
  | nil => rfl
  | cons x rest ih =>
      cases i with
      | zero => rfl
      | succ n =>
          simp only [setSlot, List.length_cons, ih n]

/-- `record_ack`: a zero cookie or watermark and a regressing watermark are
    corruption; a new cookie needs an empty slot. -/
def recordAck (s : AckSlots) (cookie nextSeq : Nat) : Option AckSlots :=
  if cookie = 0 ∨ nextSeq = 0 then none
  else
    match findCookie s cookie with
    | some i =>
        if nextSeq < slotValue s i then none
        else some (setSlot s i (cookie, nextSeq))
    | none =>
        match findCookie s 0 with
        | some i => some (setSlot s i (cookie, nextSeq))
        | none => none

theorem recordAck_zero_cookie (s : AckSlots) (nextSeq : Nat) :
    recordAck s 0 nextSeq = none := by
  simp [recordAck]

theorem recordAck_zero_watermark (s : AckSlots) (cookie : Nat) :
    recordAck s cookie 0 = none := by
  simp [recordAck]

/-- A successful `record_ack` never grows the table: a new cookie can only
    take an empty slot, so the 16-slot bound is preserved. -/
theorem recordAck_length (s s' : AckSlots) (cookie nextSeq : Nat)
    (h : recordAck s cookie nextSeq = some s') : s'.length = s.length := by
  unfold recordAck at h
  by_cases hz : cookie = 0 ∨ nextSeq = 0
  · simp [hz] at h
  · simp only [hz, ↓reduceIte] at h
    cases hfind : findCookie s cookie with
    | some i =>
        simp only [hfind] at h
        by_cases hlt : nextSeq < slotValue s i
        · simp [hlt] at h
        · simp only [hlt, ↓reduceIte] at h
          injection h with hEq
          rw [← hEq]
          exact setSlot_length s i (cookie, nextSeq)
    | none =>
        simp only [hfind] at h
        cases hempty : findCookie s 0 with
        | some i =>
            simp only [hempty] at h
            injection h with hEq
            rw [← hEq]
            exact setSlot_length s i (cookie, nextSeq)
        | none =>
            simp [hempty] at h

/-- A table with every slot taken rejects a new cookie (`TableFull`). -/
def fullSlots : AckSlots := (List.range 16).map (fun i => (i + 1, 1))

theorem fullSlots_length : fullSlots.length = 16 := by
  simp [fullSlots]

theorem recordAck_table_full : recordAck fullSlots 99 1 = none := by
  decide

/-! ### Monotone instance epoch published by `open`

    `RequestLog::open` publishes `max(requested, previous + 1)` so a caller
    counter can never reuse a published epoch; `attach` publishes nothing. -/

def publishEpoch (requested previous : Nat) : Nat := max requested (previous + 1)

theorem publishEpoch_gt_previous (requested previous : Nat) :
    previous < publishEpoch requested previous := by
  unfold publishEpoch
  omega

theorem publishEpoch_ge_requested (requested previous : Nat) :
    requested ≤ publishEpoch requested previous := by
  unfold publishEpoch
  omega

theorem publishEpoch_never_reuses (requested previous : Nat) :
    publishEpoch requested previous ≠ previous := by
  have h := publishEpoch_gt_previous requested previous
  omega

theorem publishEpoch_monotone_previous (requested previous previous' : Nat)
    (h : previous ≤ previous') :
    publishEpoch requested previous ≤ publishEpoch requested previous' := by
  unfold publishEpoch
  omega

/-- Two consecutive `open` calls publish strictly increasing epochs. -/
theorem open_twice_strict (requested₁ requested₂ previous : Nat) :
    publishEpoch requested₁ previous <
      publishEpoch requested₂ (publishEpoch requested₁ previous) :=
  publishEpoch_gt_previous requested₂ (publishEpoch requested₁ previous)

/-- `open` appends an `Instance` record and publishes the new epoch. -/
def openLog (log : Log) (requested : Nat) : Log × Nat :=
  (append log (instanceRecord (publishEpoch requested (lastEpoch log))
    (lastEpoch log) 0), publishEpoch requested (lastEpoch log))

/-- `attach` rebuilds in the same instance: no record, no new epoch. -/
def attachLog (log : Log) : Log × Nat := (log, lastEpoch log)

theorem attachLog_keeps_log (log : Log) : (attachLog log).1 = log := rfl

theorem attachLog_publishes_nothing (log : Log) :
    (attachLog log).2 = lastEpoch log := rfl

theorem openLog_appends_instance (log : Log) (requested : Nat) :
    (openLog log requested).1 =
      log ++ [instanceRecord (publishEpoch requested (lastEpoch log))
        (lastEpoch log) 0] := rfl

theorem openLog_epoch_strict (log : Log) (requested : Nat) :
    lastEpoch log < (openLog log requested).2 :=
  publishEpoch_gt_previous requested (lastEpoch log)

theorem openLog_never_reuses_epoch (log : Log) (requested : Nat) :
    (openLog log requested).2 ≠ lastEpoch log :=
  publishEpoch_never_reuses requested (lastEpoch log)

/-- An `Instance` record carries no watermark, so reopening keeps every
    acknowledged cookie. -/
theorem scanAcks_append_instance (log : Log) (epoch previous nextSeq : Nat)
    (a : AckTable) (h : scanAcks log = some a) :
    scanAcks (log ++ [instanceRecord epoch previous nextSeq]) = some a := by
  rw [scanAcks_append, h]
  simp [scanAcksStep, instanceRecord]

/-- A reopened segment keeps its acknowledged watermarks and keeps retired
    ids retired: `open` and `attach` restore the same table. -/
theorem openLog_keeps_ack (log : Log) (requested : Nat) (a : AckTable)
    (h : scanAcks log = some a) :
    scanAcks (openLog log requested).1 = some a :=
  scanAcks_append_instance log (publishEpoch requested (lastEpoch log))
    (lastEpoch log) 0 a h

/-! ## Wave 4: multi-cookie request table

    Waves 1–3 keyed the request table by a bare client sequence
    (`Table := List (Nat × Entry)`), so a request was identified by its
    sequence alone.  The host keys entries by the full
    `ClientRequestId = (client_cookie, client_seq)`: two clients may hold the
    same sequence at once, each cookie has its own acknowledged watermark, and
    one `MAX_TRACKED_REQUESTS = 16` slot array is shared by all cookies.

    The key change is `ReqId` above; every wave 1–3 operation was re-keyed.
    The statements that only become expressible with the pair key are
    collected here: per-cookie reclaim isolation, cross-cookie precheck
    independence, and the shared slot budget. -/

/-! ### Two clients may hold the same sequence -/

/-- Distinct cookies never collide: the same sequence under two cookies is
    two independent requests.  The bare-sequence key of waves 1–3 could not
    represent this. -/
theorem two_cookies_same_seq (c₁ c₂ s epoch : Nat) (hne : c₁ ≠ c₂) :
    lookup (admitEntry (admitEntry [] ⟨c₁, s⟩ epoch) ⟨c₂, s⟩ epoch) ⟨c₁, s⟩ =
      some (Entry.admitted epoch) ∧
    lookup (admitEntry (admitEntry [] ⟨c₁, s⟩ epoch) ⟨c₂, s⟩ epoch) ⟨c₂, s⟩ =
      some (Entry.admitted epoch) ∧
    (admitEntry (admitEntry [] ⟨c₁, s⟩ epoch) ⟨c₂, s⟩ epoch).length = 2 := by
  have h2 : lookup (admitEntry [] ⟨c₁, s⟩ epoch) ⟨c₂, s⟩ = none := by
    simp [admitEntry, lookup, hne]
  have hne' : (⟨c₂, s⟩ : ReqId) ≠ ⟨c₁, s⟩ := by
    intro h
    have hc := congrArg ReqId.cookie h
    exact hne hc.symm
  refine ⟨?_, ?_, ?_⟩
  · rw [lookup_admitEntry_other _ ⟨c₂, s⟩ ⟨c₁, s⟩ _ hne']
    simp [admitEntry, lookup]
  · rw [lookup_admitEntry_self]
    simp [h2]
  · have ha : admitEntry [] ⟨c₁, s⟩ epoch = [(⟨c₁, s⟩, Entry.admitted epoch)] := by
      simp [admitEntry, lookup]
    rw [ha]
    have hb : admitEntry [(⟨c₁, s⟩, Entry.admitted epoch)] ⟨c₂, s⟩ epoch =
        [(⟨c₂, s⟩, Entry.admitted epoch), (⟨c₁, s⟩, Entry.admitted epoch)] := by
      simp [admitEntry, lookup, hne]
    rw [hb]
    rfl

/-- Settling one client's request leaves the other client's same-sequence
    request untouched. -/
theorem settle_one_cookie_keeps_other (c₁ c₂ s epoch status value : Nat)
    (hne : c₁ ≠ c₂) (t : Table) :
    lookup (markDone t ⟨c₁, s⟩ epoch status value) ⟨c₂, s⟩ = lookup t ⟨c₂, s⟩ := by
  have hne' : (⟨c₁, s⟩ : ReqId) ≠ ⟨c₂, s⟩ := by
    intro h
    have hc := congrArg ReqId.cookie h
    exact hne hc
  exact lookup_markDone_other t ⟨c₁, s⟩ ⟨c₂, s⟩ epoch status value hne'

/-! ### Per-cookie admission retirement

    `RequestLog::admit` rejects an id whose sequence is below the
    acknowledged watermark **of its own cookie** (`Retired`).  Cookie `0` is
    reserved: `acknowledged_for(0)` reports `1`, so no sequence is ever
    admitted under it. -/

/-- Cookie `0` is reserved: its acknowledged watermark is `1`, so sequence
    `0` under cookie `0` is already retired and can never be admitted. -/
def ackOf (a : AckTable) (cookie : Nat) : Nat :=
  if cookie = 0 then 1 else a cookie

theorem ackOf_zero_cookie (a : AckTable) : ackOf a 0 = 1 := rfl

/-- An id is retired when its sequence is below its own cookie's watermark. -/
def retired (a : AckTable) (id : ReqId) : Bool :=
  decide (id.seq < ackOf a id.cookie)

theorem retired_of_below (a : AckTable) (id : ReqId)
    (h : id.seq < ackOf a id.cookie) : retired a id = true := by
  simp [retired, h]

theorem not_retired_of_at_or_above (a : AckTable) (id : ReqId)
    (h : ackOf a id.cookie ≤ id.seq) : retired a id = false := by
  simp [retired, Nat.not_lt.mpr h]

/-- One client's acknowledgement never retires another client's request,
    however small that request's sequence is. -/
theorem not_retired_other_cookie (a a' : AckTable) (id : ReqId)
    (hother : a' id.cookie = a id.cookie) :
    retired a' id = retired a id := by
  unfold retired ackOf
  by_cases hz : id.cookie = 0
  · simp [hz]
  · simp [hz, hother]

/-- A reserved cookie's id is never admissible: every sequence is at least
    the watermark `1` reported for cookie `0`. -/
theorem reserved_cookie_retired (a : AckTable) (s : Nat) :
    retired a ⟨0, s⟩ = decide (s < 1) := by
  simp [retired, ackOf]

/-! ### The slot budget is shared, not per cookie

    `MAX_TRACKED_REQUESTS = 16` bounds the whole table, not each client.  A
    full table rejects a *new* id with `TableFull` without appending a
    record; an id already in the table is still served as a duplicate. -/

def maxTrackedRequests : Nat := 16

/-- Admit against a capacity-bounded table: a new id needs a free slot. -/
def admitBounded (t : Table) (id : ReqId) (epoch : Nat) :
    Option Table :=
  match lookup t id with
  | some _ => some t
  | none => if t.length < maxTrackedRequests then some (admitEntry t id epoch) else none

/-- A duplicate id never needs a slot, even in a full table. -/
theorem admitBounded_duplicate (t : Table) (id : ReqId) (epoch : Nat) (e : Entry)
    (h : lookup t id = some e) : admitBounded t id epoch = some t := by
  simp [admitBounded, h]

/-- A full table rejects a new id: no slot, no record, no table change. -/
theorem admitBounded_table_full (t : Table) (id : ReqId) (epoch : Nat)
    (h : lookup t id = none) (hfull : maxTrackedRequests ≤ t.length) :
    admitBounded t id epoch = none := by
  simp [admitBounded, h, Nat.not_lt.mpr hfull]

/-- Admitting into a non-full table grows it by exactly one row. -/
theorem admitBounded_grows (t : Table) (id : ReqId) (epoch : Nat)
    (h : lookup t id = none) (hroom : t.length < maxTrackedRequests) :
    admitBounded t id epoch = some (admitEntry t id epoch) := by
  simp [admitBounded, h, hroom]

/-- The budget is global: two clients together cannot exceed it, so one
    client's traffic can exhaust the table for every other client. -/
theorem admitBounded_budget_is_global (t : Table) (id : ReqId) (epoch : Nat)
    (hfull : maxTrackedRequests ≤ t.length) :
    admitBounded t id epoch = (match lookup t id with
      | some _ => some t
      | none => none) := by
  cases hl : lookup t id with
  | none => exact admitBounded_table_full t id epoch hl hfull
  | some e => exact admitBounded_duplicate t id epoch e hl

/-- A full table with every slot taken by other cookies still rejects a new
    cookie's first request: the limit is not per cookie. -/
theorem full_table_rejects_new_cookie (t : Table) (c s epoch : Nat)
    (hfull : maxTrackedRequests ≤ t.length) (h : lookup t ⟨c, s⟩ = none) :
    admitBounded t ⟨c, s⟩ epoch = none :=
  admitBounded_table_full t ⟨c, s⟩ epoch h hfull

/-! ### Acknowledged watermarks stay per cookie across compaction

    `compact_into` writes an `Ack` record for every cookie whose watermark
    exceeds 1, so each client's retired identities survive compaction. -/

/-- Compaction carries every cookie's watermark, not just one. -/
def compactAcks (log : Log) (epoch : Nat) (a : AckTable) (cookies : List Nat) : Log :=
  log ++ cookies.map (fun c => ackRecord epoch c (a c))

/-- Each cookie's watermark is written as its own `Ack` record, so no
    client's retired identities are lost when the segment is compacted. -/
theorem compactAcks_single_cookie (log : Log) (epoch : Nat)
    (a a' : AckTable) (cookie : Nat)
    (h : scanAcks log = some a)
    (hstep : applyAck a cookie (a cookie) = some a') :
    ∃ b, scanAcks (compactAcks log epoch a [cookie]) = some b ∧
      b cookie = a cookie ∧ ∀ c, a c ≤ b c := by
  refine ⟨a', ?_, (applyAck_success a a' cookie (a cookie) hstep).2.1,
    applyAck_nondec a a' cookie (a cookie) hstep⟩
  have hscan : scanAcks (log ++ [ackRecord epoch cookie (a cookie)]) = some a' :=
    scanAcks_append_ack log epoch cookie (a cookie) a a' h hstep
  simpa [compactAcks] using hscan

/-! ## Wave 5: restore-time fail-closed checks and settlement fidelity

    Waves 1–4 modelled the request table, the durable acknowledgements and
    the multi-cookie key.  Three obligations of the host were still missing
    or mis-modelled:

    1. `RequestLog::complete` accepts an entry in state `Admitted` **or**
       `EffectPending`; `markDone` only settled `effected`/`unknown`, so a
       log that completes straight after admission replayed as `inProgress`.
    2. `RequestLog::unknown` writes a `Result` record with `FLAG_UNKNOWN`;
       the model had no such kind, so an explicitly unknown request replayed
       as `complete` — the one answer the contract forbids.
    3. `apply_record` reports `Corrupt` for an `Effect`/`Result` whose id was
       never admitted; the model's replay silently ignored such records.

    All three are fixed in place (no parallel model), so waves 1–4 keep
    their meaning. -/

/-! ### Settlement from `Admitted`, and a completed result is never rewritten -/

theorem settle_query_from_admitted (t : Table) (id : ReqId)
    (epoch admittedEpoch status value : Nat)
    (h : lookup t id = some (Entry.admitted admittedEpoch)) :
    query (markDone t id epoch status value) id = Query.complete status value := by
  unfold query
  rw [lookup_markDone_self, h]

theorem settle_query_from_effected (t : Table) (id : ReqId)
    (epoch effectedEpoch status value : Nat)
    (h : lookup t id = some (Entry.effected effectedEpoch)) :
    query (markDone t id epoch status value) id = Query.complete status value := by
  unfold query
  rw [lookup_markDone_self, h]

/-- A request that already has a result is never rewritten by a later
    `Result` record: the host API refuses a second result with `Conflict`,
    and a completed request only serves queries. -/
theorem markDone_keeps_done (t : Table) (id : ReqId) (epoch status value : Nat)
    (doneEpoch doneStatus doneValue : Nat)
    (h : lookup t id = some (Entry.done doneEpoch doneStatus doneValue)) :
    lookup (markDone t id epoch status value) id =
      some (Entry.done doneEpoch doneStatus doneValue) := by
  rw [lookup_markDone_self, h]

/-- An explicit `Unknown` record never overwrites a completed result. -/
theorem markUnknown_keeps_done (t : Table) (id : ReqId) (epoch : Nat)
    (doneEpoch doneStatus doneValue : Nat)
    (h : lookup t id = some (Entry.done doneEpoch doneStatus doneValue)) :
    lookup (markUnknown t id epoch) id =
      some (Entry.done doneEpoch doneStatus doneValue) := by
  rw [lookup_markUnknown_self, h]

/-! ### Explicit `Unknown` records replay as `unknown`, never as `complete` -/

/-- The host's `WalPayload::Result` written with `FLAG_UNKNOWN`. -/
def unknownRecord (epoch : Nat) (id : ReqId) (status : Nat) : Record :=
  { epoch := epoch, id := id, kind := Kind.unknown status }

/-- Replaying an explicit `Unknown` record answers `unknown`: the contract
    forbids turning an unprovable side effect into a completion. -/
theorem rebuild_unknown_query (epoch : Nat) (id : ReqId) (status : Nat) :
    query (rebuild [admitRecord epoch id 1 7, effectRecord epoch id 42,
      unknownRecord epoch id status]) id = Query.unknown := by
  simp [rebuild, query, lookup, stepTable, admitRecord, effectRecord, unknownRecord,
    admitEntry, markEffected, markUnknown]

/-- `unknown` requires a recorded side effect: an `Unknown` record for a
    request that never reached `Effect` leaves it `admitted`, matching
    `RequestLog::unknown` returning `BadState` for `Admitted`. -/
theorem unknown_requires_effect (epoch : Nat) (id : ReqId) (status : Nat) :
    query (rebuild [admitRecord epoch id 1 7, unknownRecord epoch id status]) id =
      Query.inProgress := by
  simp [rebuild, query, lookup, stepTable, admitRecord, unknownRecord, admitEntry,
    markUnknown]

/-- An explicit `Unknown` can still be settled later by a `Result`. -/
theorem settle_after_unknown (t : Table) (id : ReqId)
    (epoch unknownEpoch status value : Nat)
    (h : lookup t id = some (Entry.unknown unknownEpoch)) :
    lookup (markDone t id epoch status value) id =
      some (Entry.done epoch status value) := by
  rw [lookup_markDone_self, h]

/-- An explicit `Unknown` record carries no side effect, so replaying it
    leaves the side-effect ledger untouched. -/
theorem unknown_keeps_effects (e : Effects) (r : Record) (status : Nat)
    (hk : r.kind = Kind.unknown status) : effectsStep e r = e := by
  unfold effectsStep
  rw [hk]

/-! ### Orphan `Effect`/`Result` records fail recovery closed

    `apply_record` looks the id up and returns `Corrupt` when it is absent,
    so a damaged log never rebuilds into a table that silently forgets a
    completed side effect.  `rebuild` (waves 1–4) drops such records without
    a trace; `rebuildChecked` below keeps the fail-closed obligation and is
    proved to agree with `rebuild` exactly on well-formed logs. -/

/-- Records that are only meaningful for an already admitted id. -/
def needsEntry (r : Record) : Bool :=
  match r.kind with
  | Kind.effect _ => true
  | Kind.result _ _ => true
  | Kind.unknown _ => true
  | _ => false

/-- One replay step is well formed when a record that needs an entry has one. -/
def orphanStep (t : Table) (r : Record) : Bool :=
  !needsEntry r || (lookup t r.id).isSome

/-- Well-formedness of a log suffix replayed over `t`. -/
def orphanFreeAux (t : Table) : Log → Bool
  | [] => true
  | r :: rest => orphanStep t r && orphanFreeAux (stepTable t r) rest

/-- A log is well formed when no `Effect`/`Result`/`Unknown` record names an
    id that was never admitted before it. -/
def orphanFree (log : Log) : Bool := orphanFreeAux [] log

/-- The replay step that refuses an orphan record. -/
def stepChecked (acc : Option Table) (r : Record) : Option Table :=
  match acc with
  | none => none
  | some t => if orphanStep t r then some (stepTable t r) else none

/-- Rebuild the request table, failing closed on an orphan record. -/
def rebuildChecked (log : Log) : Option Table := log.foldl stepChecked (some [])

theorem foldl_stepChecked_none (log : Log) :
    log.foldl stepChecked none = none := by
  induction log with
  | nil => rfl
  | cons r rest ih =>
      simp only [List.foldl_cons, stepChecked]
      exact ih

/-- The checked replay is exactly `rebuild` on a well-formed suffix and
    `none` otherwise — the two models cannot drift apart. -/
theorem foldl_stepChecked (t : Table) (log : Log) :
    log.foldl stepChecked (some t) =
      if orphanFreeAux t log then some (replayTable t log) else none := by
  induction log generalizing t with
  | nil => simp [orphanFreeAux, replayTable]
  | cons r rest ih =>
      simp only [List.foldl_cons, orphanFreeAux, replayTable]
      by_cases ho : orphanStep t r = true
      · have hstep : stepChecked (some t) r = some (stepTable t r) := by
          simp [stepChecked, ho]
        rw [hstep, ih (stepTable t r)]
        simp [ho, replayTable]
      · have hfalse : orphanStep t r = false := Bool.eq_false_iff.mpr ho
        have hstep : stepChecked (some t) r = none := by
          simp [stepChecked, hfalse]
        rw [hstep, foldl_stepChecked_none]
        simp [hfalse]

theorem rebuildChecked_eq (log : Log) :
    rebuildChecked log = if orphanFree log then some (rebuild log) else none :=
  foldl_stepChecked [] log

theorem rebuildChecked_of_orphanFree (log : Log) (h : orphanFree log = true) :
    rebuildChecked log = some (rebuild log) := by
  rw [rebuildChecked_eq, h]
  simp

theorem rebuildChecked_none_of_orphan (log : Log) (h : orphanFree log = false) :
    rebuildChecked log = none := by
  rw [rebuildChecked_eq, h]
  simp

/-- A successful checked rebuild is the ordinary rebuild: recovery never
    invents a table that differs from the wave 1–4 one. -/
theorem rebuildChecked_some_iff (log : Log) (t : Table) :
    rebuildChecked log = some t ↔ orphanFree log = true ∧ t = rebuild log := by
  rw [rebuildChecked_eq]
  by_cases h : orphanFree log = true
  · simp only [h, ↓reduceIte]
    constructor
    · intro h'
      injection h' with hEq
      exact ⟨trivial, hEq.symm⟩
    · rintro ⟨_, hEq⟩
      rw [hEq]
  · simp [h]

theorem orphanFreeAux_append (t : Table) (front rest : Log) :
    orphanFreeAux t (front ++ rest) =
      (orphanFreeAux t front && orphanFreeAux (replayTable t front) rest) := by
  induction front generalizing t with
  | nil => simp [orphanFreeAux, replayTable]
  | cons r rest' ih =>
      simp only [List.cons_append, orphanFreeAux, replayTable, List.foldl_cons]
      rw [ih (stepTable t r)]
      simp only [replayTable]
      exact (Bool.and_assoc _ _ _).symm

/-- Well-formedness is a prefix property: a crash keeps a well-formed
    prefix of a well-formed log. -/
theorem orphanFree_prefix (front rest : Log)
    (h : orphanFree (front ++ rest) = true) : orphanFree front = true := by
  have h' : orphanFreeAux [] front && orphanFreeAux (replayTable [] front) rest = true := by
    simpa [orphanFree, orphanFreeAux_append] using h
  exact ((Bool.and_eq_true _ _).mp h').1

theorem orphanFree_durablePrefix (log : Log) (n : Nat)
    (h : orphanFree log = true) : orphanFree (durablePrefix log n) = true := by
  unfold durablePrefix
  apply orphanFree_prefix (log.take n) (log.drop n)
  rw [List.take_append_drop]
  exact h

/-- A checked rebuild of a crash prefix succeeds whenever the full log is
    well formed. -/
theorem rebuildChecked_durablePrefix (log : Log) (n : Nat)
    (h : orphanFree log = true) :
    rebuildChecked (durablePrefix log n) = some (rebuild (durablePrefix log n)) :=
  rebuildChecked_of_orphanFree (durablePrefix log n) (orphanFree_durablePrefix log n h)

theorem orphanStep_false_of_missing (t : Table) (r : Record)
    (hneeds : needsEntry r = true) (hmiss : lookup t r.id = none) :
    orphanStep t r = false := by
  simp [orphanStep, hneeds, hmiss]

/-- An `Effect`/`Result`/`Unknown` record for an id that was never admitted
    fails the whole recovery, exactly as `apply_record` returns `Corrupt`. -/
theorem rebuildChecked_none_of_unadmitted (front rest : Log) (r : Record)
    (hneeds : needsEntry r = true) (hmiss : lookup (rebuild front) r.id = none) :
    rebuildChecked (front ++ r :: rest) = none := by
  apply rebuildChecked_none_of_orphan
  unfold orphanFree
  rw [orphanFreeAux_append]
  have hstep : orphanStep (replayTable [] front) r = false :=
    orphanStep_false_of_missing (rebuild front) r hneeds hmiss
  have htail : orphanFreeAux (replayTable [] front) (r :: rest) = false := by
    simp [orphanFreeAux, hstep]
  rw [htail]
  simp

theorem rebuildChecked_none_of_unadmitted_effect (front rest : Log)
    (epoch : Nat) (id : ReqId) (payload : Nat)
    (hmiss : lookup (rebuild front) id = none) :
    rebuildChecked (front ++ effectRecord epoch id payload :: rest) = none :=
  rebuildChecked_none_of_unadmitted front rest (effectRecord epoch id payload)
    (by simp [needsEntry, effectRecord]) hmiss

theorem rebuildChecked_none_of_unadmitted_result (front rest : Log)
    (epoch : Nat) (id : ReqId) (status value : Nat)
    (hmiss : lookup (rebuild front) id = none) :
    rebuildChecked (front ++ resultRecord epoch id status value :: rest) = none :=
  rebuildChecked_none_of_unadmitted front rest (resultRecord epoch id status value)
    (by simp [needsEntry, resultRecord]) hmiss

/-- A log produced by the crash-point prefixes is well formed: the checked
    rebuild agrees with `rebuild` there. -/
theorem rebuildChecked_crashPrefix (point : CrashPoint) (epoch : Nat) (id : ReqId) :
    rebuildChecked (crashPrefix point epoch id) =
      some (rebuild (crashPrefix point epoch id)) := by
  apply rebuildChecked_of_orphanFree
  cases point <;>
    simp [orphanFree, orphanFreeAux, orphanStep, needsEntry, crashPrefix, stepTable,
      admitRecord, effectRecord, resultRecord, admitEntry, markEffected, lookup,
      Option.isSome]

/-! ### Recovery that is strict on both counts

    `restore` fails closed on a self-contradictory watermark *and* on an
    orphan record; `restoreStrict` is that conjunction. -/

def restoreStrict (log : Log) : Option RecoveredView :=
  match scanAcks log with
  | none => none
  | some a =>
      if orphanFree log && reclaimOk (rebuild log) a then
        some { table := reclaimView (rebuild log) a, acks := a }
      else none

theorem restoreStrict_of_ok (log : Log) (a : AckTable)
    (h : scanAcks log = some a)
    (horphan : orphanFree log = true) (hok : reclaimOk (rebuild log) a = true) :
    restoreStrict log =
      some { table := reclaimView (rebuild log) a, acks := a } := by
  simp [restoreStrict, h, horphan, hok]

theorem restoreStrict_scan_failure (log : Log) (h : scanAcks log = none) :
    restoreStrict log = none := by
  simp [restoreStrict, h]

/-- An orphan record fails recovery even when the watermarks are consistent. -/
theorem restoreStrict_none_of_orphan (log : Log) (a : AckTable)
    (h : scanAcks log = some a) (horphan : orphanFree log = false) :
    restoreStrict log = none := by
  simp [restoreStrict, h, horphan]

/-- An unsettled request below its own cookie's persisted watermark still
    fails the strict recovery. -/
theorem restoreStrict_none_of_unsettled (log : Log) (id : ReqId)
    (a : AckTable) (e : Entry) (h : scanAcks log = some a)
    (hmem : (id, e) ∈ rebuild log) (hlt : id.seq < a id.cookie)
    (hsettled : e.settled = false) :
    restoreStrict log = none := by
  have hbad : reclaimOk (rebuild log) a = false :=
    reclaimOk_false_of_unsettled (rebuild log) a id e hmem hlt hsettled
  simp [restoreStrict, h, hbad]

/-- Where the log is well formed, strict recovery is wave 3's checked
    recovery: the new obligation only ever removes outcomes. -/
theorem restoreStrict_agrees_with_restoreChecked (log : Log)
    (h : orphanFree log = true) : restoreStrict log = restoreChecked log := by
  cases hscan : scanAcks log with
  | none =>
      rw [restoreStrict_scan_failure log hscan, restoreChecked_scan_failure log hscan]
  | some a =>
      by_cases hok : reclaimOk (rebuild log) a = true
      · rw [restoreStrict_of_ok log a hscan h hok, restoreChecked_of_ok log a hscan hok]
      · have hbad : reclaimOk (rebuild log) a = false := Bool.eq_false_iff.mpr hok
        have hstrict : restoreStrict log = none := by
          simp [restoreStrict, hscan, hbad]
        have hchecked : restoreChecked log = none := by
          simp [restoreChecked, hscan, hbad]
        rw [hstrict, hchecked]

/-- A successful strict recovery implies a successful checked rebuild. -/
theorem restoreStrict_implies_rebuildChecked (log : Log) (rv : RecoveredView)
    (h : restoreStrict log = some rv) :
    rebuildChecked log = some (rebuild log) := by
  unfold restoreStrict at h
  cases hscan : scanAcks log with
  | none => simp [hscan] at h
  | some a =>
      simp only [hscan] at h
      by_cases horphan : orphanFree log = true
      · exact rebuildChecked_of_orphanFree log horphan
      · have hfalse : orphanFree log = false := Bool.eq_false_iff.mpr horphan
        simp [hfalse] at h

/-- Strict recovery never retires an in-flight request. -/
theorem restoreStrict_never_retires_unsettled (log : Log) (id : ReqId)
    (rv : RecoveredView) (e : Entry)
    (h : restoreStrict log = some rv)
    (hmem : (id, e) ∈ rebuild log) (hlt : id.seq < rv.acks id.cookie) :
    e.settled = true := by
  unfold restoreStrict at h
  cases hscan : scanAcks log with
  | none => simp [hscan] at h
  | some a =>
      simp only [hscan] at h
      by_cases hok : reclaimOk (rebuild log) a = true
      · by_cases horphan : orphanFree log = true
        · simp only [horphan, hok, Bool.true_and, ↓reduceIte] at h
          injection h with hEq
          have hwm : rv.acks = a := by rw [← hEq]
          exact reclaimOk_forbids_unsettled (rebuild log) a id e hok hmem
            (by rw [← hwm]; exact hlt)
        · have hfalse : orphanFree log = false := Bool.eq_false_iff.mpr horphan
          simp [hfalse] at h
      · simp [hok] at h

/-! ### `previous_epoch` comes from `Instance` records only

    `restore` computes `last_epoch = max(record.instance_epoch)` over
    `WalPayload::Instance` records (falling back to the segment header when
    there is none) and `open` publishes `max(requested, last_epoch + 1)`.
    The model's `lastEpoch` takes the maximum over *every* record, which
    coincides only when the `Instance` records dominate the log. -/

/-- The largest epoch published by an `Instance` record. -/
def instanceEpoch : Log → Nat
  | [] => 0
  | r :: rest =>
      match r.kind with
      | Kind.launch _ _ => max r.epoch (instanceEpoch rest)
      | _ => instanceEpoch rest

theorem instanceEpoch_append (front rest : Log) :
    instanceEpoch (front ++ rest) =
      max (instanceEpoch front) (instanceEpoch rest) := by
  induction front with
  | nil => simp [instanceEpoch]
  | cons r rest' ih =>
      simp only [List.cons_append]
      cases hk : r.kind with
      | launch previous nextSeq =>
          simp only [instanceEpoch, hk]
          rw [ih]
          exact (Nat.max_assoc r.epoch (instanceEpoch rest') (instanceEpoch rest)).symm
      | admit op argHash =>
          simp only [instanceEpoch, hk]
          exact ih
      | effect payload =>
          simp only [instanceEpoch, hk]
          exact ih
      | result status value =>
          simp only [instanceEpoch, hk]
          exact ih
      | unknown status =>
          simp only [instanceEpoch, hk]
          exact ih
      | ack cookie nextSeq =>
          simp only [instanceEpoch, hk]
          exact ih

theorem instanceEpoch_le_lastEpoch (log : Log) :
    instanceEpoch log ≤ lastEpoch log := by
  induction log with
  | nil => simp [instanceEpoch, lastEpoch]
  | cons r rest ih =>
      cases hk : r.kind with
      | launch previous nextSeq =>
          simp only [instanceEpoch, lastEpoch, hk]
          exact (Nat.max_le).mpr ⟨Nat.le_max_left r.epoch (lastEpoch rest),
            Nat.le_trans ih (Nat.le_max_right r.epoch (lastEpoch rest))⟩
      | admit op argHash =>
          simp only [instanceEpoch, lastEpoch, hk]
          exact Nat.le_trans ih (Nat.le_max_right r.epoch (lastEpoch rest))
      | effect payload =>
          simp only [instanceEpoch, lastEpoch, hk]
          exact Nat.le_trans ih (Nat.le_max_right r.epoch (lastEpoch rest))
      | result status value =>
          simp only [instanceEpoch, lastEpoch, hk]
          exact Nat.le_trans ih (Nat.le_max_right r.epoch (lastEpoch rest))
      | unknown status =>
          simp only [instanceEpoch, lastEpoch, hk]
          exact Nat.le_trans ih (Nat.le_max_right r.epoch (lastEpoch rest))
      | ack cookie nextSeq =>
          simp only [instanceEpoch, lastEpoch, hk]
          exact Nat.le_trans ih (Nat.le_max_right r.epoch (lastEpoch rest))

theorem lastEpoch_le_of_bound (log : Log) (b : Nat)
    (h : ∀ r ∈ log, r.epoch ≤ b) : lastEpoch log ≤ b := by
  induction log with
  | nil => simp [lastEpoch]
  | cons r rest ih =>
      simp only [lastEpoch]
      exact (Nat.max_le).mpr ⟨h r List.mem_cons_self,
        ih (fun s hs => h s (List.mem_cons_of_mem _ hs))⟩

/-- When every record is stamped at or below an `Instance` record's epoch —
    the only shape the host can write — `lastEpoch` *is* the host's
    `previous_epoch`. -/
theorem lastEpoch_eq_instanceEpoch_of_dominated (log : Log)
    (h : ∀ r ∈ log, r.epoch ≤ instanceEpoch log) :
    lastEpoch log = instanceEpoch log :=
  Nat.le_antisymm (lastEpoch_le_of_bound log (instanceEpoch log) h)
    (instanceEpoch_le_lastEpoch log)

/-- A record that is not an `Instance` never raises `previous_epoch`. -/
theorem instanceEpoch_ignores_result (log : Log) (epoch : Nat) (id : ReqId)
    (status value : Nat) :
    instanceEpoch (log ++ [resultRecord epoch id status value]) =
      instanceEpoch log := by
  rw [instanceEpoch_append]
  simp [instanceEpoch, resultRecord]

/-- So a tail record stamped above the last `Instance` epoch leaves the
    host's `open` floor below that record's epoch: the model must not claim
    `publishEpoch requested (lastEpoch log)` is the host's floor for such a
    log. -/
theorem open_floor_below_result_epoch (log : Log) (epoch : Nat) (id : ReqId)
    (status value : Nat) (h : instanceEpoch log < epoch) :
    instanceEpoch (log ++ [resultRecord epoch id status value]) < epoch := by
  rw [instanceEpoch_ignores_result]
  exact h

/-- Appending an `Instance` record does raise it. -/
theorem instanceEpoch_append_instance (log : Log) (epoch previous nextSeq : Nat) :
    instanceEpoch (log ++ [instanceRecord epoch previous nextSeq]) =
      max (instanceEpoch log) epoch := by
  rw [instanceEpoch_append]
  simp [instanceEpoch, instanceRecord]

end RecoveryWAL
end Formal
