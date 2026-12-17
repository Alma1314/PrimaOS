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

    Waves 8–9 take the record and segment-header checksum verdicts as
    oracles; wave 10 models the bitwise CRC32C and the segment-header
    encoder, proving `parseHeader` inverts `encodeSegmentHeader`, and defines
    real `segmentHeaderCrcOk`/`recordCrcOk`; wave 11 models the record
    encoder for all five payload kinds and proves `parseRecord` inverts it;
    wave 12 models `WalWriter::append` (capacity, payload rejections, byte
    write, `used`/`next_seq` update and the seq-exhausted partial write);
    wave 13 proves parsing ignores a trailing suffix and that a fresh scan
    over the appended record plus a zero tail counts exactly one record;
    wave 14 composes two records plus a zero tail and proves fail-closed for
    a nonzero non-magic tail and truncated (tail=true) for a short tail;
    wave 15 generalizes the fresh scan to any strictly increasing record
    list (N records) and discharges the per-record parse premise from the
    payload-validity conditions of the record encoder; wave 16 reduces
    scanning N records plus an arbitrary tail to scanning the tail from the
    accumulated state, yielding badMagic/short/incomplete/checksum verdicts
    for N-record prefixes and per-record visit/badSequence rejection; wave 17
    wires `appendModel` to that scan: on a canonical record buffer one append
    extends the encoding and a fresh scan counts one more record.
    Not modelled: service
    identity matching and epoch re-encoding, fsync and durability order, real
    sector atomicity, multiple concurrent services/clients, real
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

/-! ## Wave 6: the physical slot array

    Waves 1–5 modelled the request table as an unordered `List (ReqId × Entry)`
    with a *count* bound (`admitBounded`).  The host stores it as a fixed array
    `entries: [Option<Entry>; MAX_TRACKED_REQUESTS]`: an entry occupies a slot
    index, `admit` takes the **first free slot** (`position(|e| e.is_none())`)
    and fails with `TableFull` when there is none, `apply_record` uses the same
    allocator during replay, `find`/`slot` return the **first** matching index,
    and `acknowledge` clears matching slots in place (`*entry = None`) without
    moving anything.

    This wave models that layout and proves it agrees with the list model step
    by step, so the two cannot drift.  Slot *indices* are not observable through
    the service API, so the agreement is stated on `lookupSlots`; the index-level
    properties (first free slot, an entry never moves, reclaim frees a slot) are
    stated separately. -/

/-- One slot of the host's `entries` array; `none` is a free slot. -/
abbrev SlotRow := Option (ReqId × Entry)

/-- The slot array.  A well-formed array has `maxTrackedRequests` rows. -/
abbrev Slots := List SlotRow

/-- The host's layout for a table: the tracked rows followed by free slots,
    truncated to the capacity `n`. -/
def toSlotsAux : Nat → Table → Slots
  | 0, _ => []
  | n + 1, [] => List.replicate (n + 1) none
  | n + 1, p :: rest => some p :: toSlotsAux n rest

/-- The slot array of a table within the shared budget. -/
def toSlots (t : Table) : Slots := toSlotsAux maxTrackedRequests t

/-- Read one slot.  Out-of-range reads are `none`. -/
def slotAt : Slots → Nat → SlotRow
  | [], _ => none
  | row :: _, 0 => row
  | _ :: rest, i + 1 => slotAt rest i

/-- Write one slot.  Out-of-range writes leave the array unchanged. -/
def writeSlot : Slots → Nat → SlotRow → Slots
  | [], _, _ => []
  | _ :: rest, 0, row => row :: rest
  | r :: rest, i + 1, row => r :: writeSlot rest i row

/-- `find`/`slot`: the **first** index holding `id`. -/
def findSlotFrom : Slots → ReqId → Nat → Option Nat
  | [], _, _ => none
  | row :: rest, id, i =>
      match row with
      | some (k, _) => if k = id then some i else findSlotFrom rest id (i + 1)
      | none => findSlotFrom rest id (i + 1)

def findSlot (s : Slots) (id : ReqId) : Option Nat := findSlotFrom s id 0

/-- `position(|e| e.is_none())`: the **first** free index. -/
def freeSlotFrom : Slots → Nat → Option Nat
  | [], _ => none
  | row :: rest, i =>
      match row with
      | none => some i
      | some _ => freeSlotFrom rest (i + 1)

def freeSlot (s : Slots) : Option Nat := freeSlotFrom s 0

/-- Whether the array still has a free slot. -/
def hasFree : Slots → Bool
  | [] => false
  | row :: rest =>
      match row with
      | none => true
      | some _ => hasFree rest

/-- Number of occupied slots. -/
def usedSlots : Slots → Nat
  | [] => 0
  | row :: rest => (if row.isSome then 1 else 0) + usedSlots rest

/-- Read the entry stored for `id`, scanning slots in index order. -/
def lookupSlots : Slots → ReqId → Option Entry
  | [], _ => none
  | row :: rest, id =>
      match row with
      | some (k, e) => if k = id then some e else lookupSlots rest id
      | none => lookupSlots rest id

/-- The host's allocator: fill the first free slot, or fail. -/
def insertAtFree : Slots → ReqId → Nat → Option Slots
  | [], _, _ => none
  | row :: rest, id, epoch =>
      match row with
      | none => some (some (id, Entry.admitted epoch) :: rest)
      | some p => (insertAtFree rest id epoch).map (fun r => some p :: r)

/-- `admit`: a duplicate id needs no slot, a new id needs a free one. -/
def admitSlots (s : Slots) (id : ReqId) (epoch : Nat) : Option Slots :=
  match lookupSlots s id with
  | some _ => some s
  | none => insertAtFree s id epoch

/-- Update the entry stored for `id` in place; the slot index does not change. -/
def updateSlots (s : Slots) (id : ReqId) (f : Entry → Entry) : Slots :=
  match s with
  | [] => []
  | row :: rest =>
      match row with
      | some (k, e) => if k = id then some (k, f e) :: rest else row :: updateSlots rest id f
      | none => row :: updateSlots rest id f

/-- The transition `Effect` applies to a stored entry. -/
def effectedAt (epoch : Nat) (e : Entry) : Entry :=
  match e with
  | .admitted _ => .effected epoch
  | other => other

/-- The transition `Result` applies to a stored entry. -/
def settledAt (epoch status value : Nat) (e : Entry) : Entry :=
  match e with
  | .admitted _ => .done epoch status value
  | .effected _ => .done epoch status value
  | .unknown _ => .done epoch status value
  | .done _ _ _ => e

/-- The transition an explicit `Unknown` record applies to a stored entry. -/
def unknownAt (epoch : Nat) (e : Entry) : Entry :=
  match e with
  | .effected _ => .unknown epoch
  | other => other

/-- `apply_record` over the slot array: `Admit` allocates, `Effect`/`Result`/
    `Unknown` require an existing slot (`Corrupt` otherwise), `Instance` and
    `Ack` touch nothing. -/
def applySlots (s : Slots) (r : Record) : Option Slots :=
  match r.kind with
  | Kind.launch _ _ => some s
  | Kind.ack _ _ => some s
  | Kind.admit _ _ => admitSlots s r.id r.epoch
  | Kind.effect _ =>
      match lookupSlots s r.id with
      | none => none
      | some _ => some (updateSlots s r.id (effectedAt r.epoch))
  | Kind.result status value =>
      match lookupSlots s r.id with
      | none => none
      | some _ => some (updateSlots s r.id (settledAt r.epoch status value))
  | Kind.unknown _ =>
      match lookupSlots s r.id with
      | none => none
      | some _ => some (updateSlots s r.id (unknownAt r.epoch))

/-- Replay over the slot array with a fail-closed accumulator. -/
def applySlotsStep (acc : Option Slots) (r : Record) : Option Slots :=
  match acc with
  | none => none
  | some s => applySlots s r

/-- `acknowledge`'s in-place reclaim: clear the slots of one cookie below its
    watermark.  Nothing moves; the freed slots stay free. -/
def clearSlots (s : Slots) (cookie watermark : Nat) : Slots :=
  s.map fun row =>
    match row with
    | some (id, e) => if id.cookie = cookie ∧ id.seq < watermark then none else some (id, e)
    | none => none

/-! ### Layout: capacity, occupancy and reads -/

theorem lookupSlots_replicate_none (n : Nat) (id : ReqId) :
    lookupSlots (List.replicate n none) id = none := by
  induction n with
  | zero => rfl
  | succ n ih => simp [List.replicate, lookupSlots, ih]

theorem hasFree_replicate_none (n : Nat) :
    hasFree (List.replicate n none) = decide (0 < n) := by
  induction n with
  | zero => rfl
  | succ n ih => simp [List.replicate, hasFree]

theorem usedSlots_replicate_none (n : Nat) : usedSlots (List.replicate n none) = 0 := by
  induction n with
  | zero => rfl
  | succ n ih => simp [List.replicate, usedSlots, ih]

theorem toSlotsAux_length (n : Nat) (t : Table) (h : t.length ≤ n) :
    (toSlotsAux n t).length = n := by
  induction n generalizing t with
  | zero =>
      have ht : t = [] := List.eq_nil_of_length_eq_zero (by omega)
      subst ht
      rfl
  | succ n ih =>
      cases t with
      | nil => simp [toSlotsAux]
      | cons p rest =>
          simp only [toSlotsAux, List.length_cons]
          have hrest : rest.length ≤ n := by
            simp only [List.length_cons] at h
            omega
          have ih' := ih rest hrest
          omega

/-- A table within the shared budget occupies an array of exactly
    `MAX_TRACKED_REQUESTS` rows. -/
theorem toSlots_length (t : Table) (h : t.length ≤ maxTrackedRequests) :
    (toSlots t).length = maxTrackedRequests :=
  toSlotsAux_length maxTrackedRequests t h

theorem lookupSlots_toSlotsAux (n : Nat) (t : Table) (h : t.length ≤ n) (id : ReqId) :
    lookupSlots (toSlotsAux n t) id = lookup t id := by
  induction n generalizing t with
  | zero =>
      have ht : t = [] := List.eq_nil_of_length_eq_zero (by omega)
      subst ht
      rfl
  | succ n ih =>
      cases t with
      | nil => exact lookupSlots_replicate_none (n + 1) id
      | cons p rest =>
          obtain ⟨k, e⟩ := p
          have hrest : rest.length ≤ n := by
            simp only [List.length_cons] at h
            omega
          simp only [toSlotsAux, lookupSlots, lookup]
          by_cases hk : k = id
          · simp [hk]
          · simp [hk, ih rest hrest]

theorem lookupSlots_toSlots (t : Table) (h : t.length ≤ maxTrackedRequests) (id : ReqId) :
    lookupSlots (toSlots t) id = lookup t id :=
  lookupSlots_toSlotsAux maxTrackedRequests t h id

theorem usedSlots_toSlotsAux (n : Nat) (t : Table) (h : t.length ≤ n) :
    usedSlots (toSlotsAux n t) = t.length := by
  induction n generalizing t with
  | zero =>
      have ht : t = [] := List.eq_nil_of_length_eq_zero (by omega)
      subst ht
      rfl
  | succ n ih =>
      cases t with
      | nil => exact usedSlots_replicate_none (n + 1)
      | cons p rest =>
          have hrest : rest.length ≤ n := by simp at h; omega
          have ih' := ih rest hrest
          have hstep : (p :: rest).length = rest.length + 1 := rfl
          have hused : usedSlots (toSlotsAux (n + 1) (p :: rest)) =
              1 + usedSlots (toSlotsAux n rest) := by
            simp [toSlotsAux, usedSlots]
          rw [hused, ih', hstep]
          omega

/-- Occupancy of the array is exactly the number of tracked requests. -/
theorem usedSlots_toSlots (t : Table) (h : t.length ≤ maxTrackedRequests) :
    usedSlots (toSlots t) = t.length :=
  usedSlots_toSlotsAux maxTrackedRequests t h

theorem hasFree_toSlotsAux (n : Nat) (t : Table) (h : t.length ≤ n) :
    hasFree (toSlotsAux n t) = decide (t.length < n) := by
  induction n generalizing t with
  | zero =>
      have ht : t = [] := List.eq_nil_of_length_eq_zero (by omega)
      subst ht
      rfl
  | succ n ih =>
      cases t with
      | nil =>
          simp only [toSlotsAux, List.length_nil]
          rw [hasFree_replicate_none]
      | cons p rest =>
          have hrest : rest.length ≤ n := by simp at h; omega
          have ih' := ih rest hrest
          have hstep : (p :: rest).length = rest.length + 1 := rfl
          have hfree : hasFree (toSlotsAux (n + 1) (p :: rest)) =
              hasFree (toSlotsAux n rest) := by
            simp [toSlotsAux, hasFree]
          rw [hfree, ih', hstep]
          by_cases hlt : rest.length < n
          · have h1 : decide (rest.length < n) = true := decide_eq_true hlt
            have h2 : decide (rest.length + 1 < n + 1) = true :=
              decide_eq_true (by omega)
            rw [h1, h2]
          · have h1 : decide (rest.length < n) = false := decide_eq_false hlt
            have h2 : decide (rest.length + 1 < n + 1) = false :=
              decide_eq_false (by omega)
            rw [h1, h2]

/-- A free slot exists exactly while the table is below the shared budget. -/
theorem hasFree_toSlots (t : Table) (h : t.length ≤ maxTrackedRequests) :
    hasFree (toSlots t) = decide (t.length < maxTrackedRequests) :=
  hasFree_toSlotsAux maxTrackedRequests t h

/-- A table that filled the budget leaves no free slot. -/
theorem toSlots_full_of_budget (t : Table) (h : t.length = maxTrackedRequests) :
    hasFree (toSlots t) = false := by
  have hle : t.length ≤ maxTrackedRequests := by omega
  rw [hasFree_toSlots t hle]
  simp [h]

/-- A table below the budget always has a free slot. -/
theorem toSlots_room_of_below (t : Table) (h : t.length < maxTrackedRequests) :
    hasFree (toSlots t) = true := by
  have hle : t.length ≤ maxTrackedRequests := by omega
  rw [hasFree_toSlots t hle]
  simp [h]

theorem writeSlot_length (s : Slots) (i : Nat) (row : SlotRow) :
    (writeSlot s i row).length = s.length := by
  induction s generalizing i with
  | nil => rfl
  | cons r rest ih =>
      cases i with
      | zero => rfl
      | succ i => simp [writeSlot, ih]

theorem updateSlots_length (s : Slots) (id : ReqId) (f : Entry → Entry) :
    (updateSlots s id f).length = s.length := by
  induction s with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none => simp [updateSlots, ih]
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hk : k = id
          · simp [updateSlots, hk]
          · simp [updateSlots, hk, ih]

theorem clearSlots_length (s : Slots) (cookie watermark : Nat) :
    (clearSlots s cookie watermark).length = s.length := by
  simp [clearSlots]

theorem insertAtFree_length (s : Slots) (id : ReqId) (epoch : Nat) :
    ∀ s', insertAtFree s id epoch = some s' → s'.length = s.length := by
  induction s with
  | nil =>
      intro s' h
      simp [insertAtFree] at h
  | cons row rest ih =>
      intro s' h
      cases row with
      | none =>
          simp [insertAtFree] at h
          subst h
          rfl
      | some p =>
          simp only [insertAtFree] at h
          cases hr : insertAtFree rest id epoch with
          | none => simp [hr] at h
          | some r =>
              simp only [hr, Option.map_some, Option.some.injEq] at h
              subst h
              simp [ih r hr]

/-! ### Reading and writing one slot -/

theorem slotAt_writeSlot_same (s : Slots) (i : Nat) (row : SlotRow)
    (hi : i < s.length) : slotAt (writeSlot s i row) i = row := by
  induction s generalizing i with
  | nil => simp at hi
  | cons r rest ih =>
      cases i with
      | zero => rfl
      | succ i =>
          simp only [writeSlot, slotAt]
          exact ih i (by simp only [List.length_cons] at hi; omega)

theorem slotAt_writeSlot_other (s : Slots) (i j : Nat) (row : SlotRow)
    (hne : j ≠ i) : slotAt (writeSlot s i row) j = slotAt s j := by
  induction s generalizing i j with
  | nil => rfl
  | cons r rest ih =>
      cases i with
      | zero =>
          cases j with
          | zero => exact absurd rfl hne
          | succ j => rfl
      | succ i =>
          cases j with
          | zero => rfl
          | succ j => exact ih i j (by omega)

/-! ### Lookup over the slot array -/

theorem lookupSlots_updateSlots_self (s : Slots) (id : ReqId) (f : Entry → Entry) :
    lookupSlots (updateSlots s id f) id =
      (match lookupSlots s id with
       | some e => some (f e)
       | none => none) := by
  induction s with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none => simp [updateSlots, lookupSlots, ih]
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hk : k = id
          · subst hk
            simp [updateSlots, lookupSlots]
          · simp [updateSlots, lookupSlots, hk, ih]

theorem lookupSlots_updateSlots_other (s : Slots) (id : ReqId) (f : Entry → Entry)
    (other : ReqId) (hne : other ≠ id) :
    lookupSlots (updateSlots s id f) other = lookupSlots s other := by
  induction s with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none => simp [updateSlots, lookupSlots, ih]
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hk : k = id
          · subst hk
            simp [updateSlots, lookupSlots, Ne.symm hne]
          · simp [updateSlots, lookupSlots, hk, ih]

theorem lookupSlots_writeSlot_free_other (s : Slots) (i : Nat) (k : ReqId) (e : Entry)
    (other : ReqId) (hfree : slotAt s i = none) (hne : k ≠ other) :
    lookupSlots (writeSlot s i (some (k, e))) other = lookupSlots s other := by
  induction s generalizing i with
  | nil => rfl
  | cons row rest ih =>
      cases i with
      | zero =>
          simp only [writeSlot, slotAt] at hfree ⊢
          cases row with
          | none => simp [lookupSlots, hne]
          | some p => simp at hfree
      | succ i =>
          simp only [writeSlot, slotAt] at hfree ⊢
          cases row with
          | none => simp [lookupSlots, ih i hfree]
          | some p =>
              obtain ⟨k', e'⟩ := p
              by_cases hk' : k' = other
              · subst hk'
                simp [lookupSlots]
              · simp [lookupSlots, hk', ih i hfree]

theorem lookupSlots_writeSlot_free_self (s : Slots) (i : Nat) (k : ReqId) (e : Entry)
    (hi : i < s.length) (hfree : slotAt s i = none) (hmiss : lookupSlots s k = none) :
    lookupSlots (writeSlot s i (some (k, e))) k = some e := by
  induction s generalizing i with
  | nil => simp at hi
  | cons row rest ih =>
      cases i with
      | zero =>
          simp only [writeSlot, slotAt] at hfree ⊢
          cases row with
          | none => simp [lookupSlots]
          | some p => simp at hfree
      | succ i =>
          simp only [writeSlot, slotAt] at hfree ⊢
          have hi' : i < rest.length := by simp only [List.length_cons] at hi; omega
          cases row with
          | none =>
              simp only [lookupSlots] at hmiss ⊢
              exact ih i hi' hfree hmiss
          | some p =>
              obtain ⟨k', e'⟩ := p
              simp only [lookupSlots] at hmiss ⊢
              by_cases hk' : k' = k
              · subst hk'
                simp at hmiss
              · simp only [hk', ↓reduceIte] at hmiss ⊢
                exact ih i hi' hfree hmiss

theorem lookupSlots_insertAtFree_other (s : Slots) (id : ReqId) (epoch : Nat)
    (other : ReqId) (hne : id ≠ other) :
    ∀ s', insertAtFree s id epoch = some s' →
      lookupSlots s' other = lookupSlots s other := by
  induction s with
  | nil =>
      intro s' h
      simp [insertAtFree] at h
  | cons row rest ih =>
      intro s' h
      cases row with
      | none =>
          simp [insertAtFree] at h
          subst h
          simp [lookupSlots, hne]
      | some p =>
          obtain ⟨k, e⟩ := p
          simp only [insertAtFree] at h
          cases hr : insertAtFree rest id epoch with
          | none => simp [hr] at h
          | some r =>
              simp only [hr, Option.map_some, Option.some.injEq] at h
              subst h
              simp only [lookupSlots]
              by_cases hk : k = other
              · simp [hk]
              · simp [hk, ih r hr]

theorem lookupSlots_insertAtFree_self (s : Slots) (id : ReqId) (epoch : Nat)
    (hmiss : lookupSlots s id = none) :
    ∀ s', insertAtFree s id epoch = some s' →
      lookupSlots s' id = some (Entry.admitted epoch) := by
  induction s with
  | nil =>
      intro s' h
      simp [insertAtFree] at h
  | cons row rest ih =>
      intro s' h
      cases row with
      | none =>
          simp [insertAtFree] at h
          subst h
          simp [lookupSlots]
      | some p =>
          obtain ⟨k, e⟩ := p
          simp only [insertAtFree] at h
          cases hr : insertAtFree rest id epoch with
          | none => simp [hr] at h
          | some r =>
              simp only [hr, Option.map_some, Option.some.injEq] at h
              subst h
              simp only [lookupSlots] at hmiss ⊢
              by_cases hk : k = id
              · subst hk
                simp at hmiss
              · simp only [hk, ↓reduceIte] at hmiss ⊢
                exact ih hmiss r hr

/-! ### The allocator: first free slot, `TableFull` when there is none -/

theorem insertAtFree_isSome (s : Slots) (id : ReqId) (epoch : Nat) :
    (insertAtFree s id epoch).isSome = hasFree s := by
  induction s with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none => rfl
      | some p =>
          simp only [insertAtFree, hasFree]
          cases hr : insertAtFree rest id epoch with
          | none =>
              have ih' : hasFree rest = false := by
                rw [← ih, hr]
                rfl
              simp [ih']
          | some r =>
              have h1 : (insertAtFree rest id epoch).isSome = true := by simp [hr]
              rw [ih] at h1
              simpa [insertAtFree, hr] using h1.symm

theorem freeSlotFrom_isSome (s : Slots) (i : Nat) :
    (freeSlotFrom s i).isSome = hasFree s := by
  induction s generalizing i with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none => rfl
      | some p => exact ih (i + 1)

theorem freeSlot_isSome (s : Slots) : (freeSlot s).isSome = hasFree s :=
  freeSlotFrom_isSome s 0

/-- `TableFull` is exactly "no free slot": a new id cannot be admitted. -/
theorem admitSlots_table_full (s : Slots) (id : ReqId) (epoch : Nat)
    (hmiss : lookupSlots s id = none) (hfull : hasFree s = false) :
    admitSlots s id epoch = none := by
  simp only [admitSlots, hmiss]
  cases h : insertAtFree s id epoch with
  | none => rfl
  | some r =>
      have his : (insertAtFree s id epoch).isSome = true := by simp [h]
      rw [insertAtFree_isSome, hfull] at his
      cases his

/-- A duplicate id never needs a slot, even in a full array. -/
theorem admitSlots_duplicate (s : Slots) (id : ReqId) (epoch : Nat) (e : Entry)
    (h : lookupSlots s id = some e) : admitSlots s id epoch = some s := by
  simp [admitSlots, h]

/-- Admitting into an array with a free slot succeeds and keeps the capacity. -/
theorem admitSlots_grows (s : Slots) (id : ReqId) (epoch : Nat)
    (hmiss : lookupSlots s id = none) (hroom : hasFree s = true) :
    ∃ s', admitSlots s id epoch = some s' ∧ s'.length = s.length := by
  cases h : insertAtFree s id epoch with
  | none =>
      have his : (insertAtFree s id epoch).isSome = hasFree s :=
        insertAtFree_isSome s id epoch
      rw [hroom] at his
      have hfalse : (insertAtFree s id epoch).isSome = false := by simp [h]
      rw [hfalse] at his
      cases his
  | some s' =>
      exact ⟨s', by simp [admitSlots, hmiss, h], insertAtFree_length s id epoch s' h⟩

/-! ### Index-level layout: the allocator fills the **first** free slot and
    `find` returns the **first** matching index.

    `freeSlotFrom`/`findSlotFrom` carry an index offset, so the specs are
    stated at offset `0` and the offset is shifted away with the two lemmas
    below. -/

theorem freeSlotFrom_shift (s : Slots) (base d : Nat) :
    freeSlotFrom s (base + d) = (freeSlotFrom s base).map (fun i => i + d) := by
  induction s generalizing base d with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none => rfl
      | some p =>
          simp only [freeSlotFrom]
          have hstep : base + d + 1 = (base + 1) + d := by omega
          rw [hstep, ih (base + 1) d]

theorem findSlotFrom_shift (s : Slots) (id : ReqId) (base d : Nat) :
    findSlotFrom s id (base + d) = (findSlotFrom s id base).map (fun i => i + d) := by
  induction s generalizing base d with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none =>
          simp only [findSlotFrom]
          have hstep : base + d + 1 = (base + 1) + d := by omega
          rw [hstep, ih (base + 1) d]
      | some p =>
          obtain ⟨k, e⟩ := p
          simp only [findSlotFrom]
          by_cases hk : k = id
          · simp [hk]
          · simp only [hk, ↓reduceIte]
            have hstep : base + d + 1 = (base + 1) + d := by omega
            rw [hstep, ih (base + 1) d]

/-- The first free index is free, and every earlier slot is occupied. -/
theorem freeSlot_spec (s : Slots) (j : Nat) (h : freeSlot s = some j) :
    slotAt s j = none ∧ ∀ k, k < j → slotAt s k ≠ none := by
  unfold freeSlot at h
  induction s generalizing j with
  | nil => simp [freeSlotFrom] at h
  | cons row rest ih =>
      cases row with
      | none =>
          simp [freeSlotFrom] at h
          subst h
          refine ⟨rfl, ?_⟩
          intro k hk
          omega
      | some p =>
          simp only [freeSlotFrom] at h
          rw [freeSlotFrom_shift rest 0 1] at h
          cases h' : freeSlotFrom rest 0 with
          | none => simp [h'] at h
          | some j' =>
              simp only [h', Option.map_some, Option.some.injEq] at h
              subst h
              obtain ⟨hfree, hall⟩ := ih j' h'
              refine ⟨?_, ?_⟩
              · simp only [slotAt]
                exact hfree
              · intro k hk
                cases k with
                | zero => simp [slotAt]
                | succ k' =>
                    simp only [slotAt]
                    exact hall k' (by omega)

/-- `find` returns the first index holding the id: no earlier slot holds it. -/
theorem findSlot_spec (s : Slots) (id : ReqId) (j : Nat)
    (h : findSlot s id = some j) :
    ∃ e, slotAt s j = some (id, e) ∧ ∀ k, k < j → ∀ e', slotAt s k ≠ some (id, e') := by
  unfold findSlot at h
  induction s generalizing j with
  | nil => simp [findSlotFrom] at h
  | cons row rest ih =>
      cases row with
      | none =>
          simp only [findSlotFrom] at h
          rw [findSlotFrom_shift rest id 0 1] at h
          cases h' : findSlotFrom rest id 0 with
          | none => simp [h'] at h
          | some j' =>
              simp only [h', Option.map_some, Option.some.injEq] at h
              subst h
              obtain ⟨e, he, hall⟩ := ih j' h'
              refine ⟨e, ?_, ?_⟩
              · simp only [slotAt]
                exact he
              · intro k hk e'
                cases k with
                | zero => simp [slotAt]
                | succ k' =>
                    simp only [slotAt]
                    exact hall k' (by omega) e'
      | some p =>
          obtain ⟨k, e₀⟩ := p
          simp only [findSlotFrom] at h
          by_cases hk : k = id
          · simp only [hk, ↓reduceIte, Option.some.injEq] at h
            subst h
            refine ⟨e₀, ?_, ?_⟩
            · simp only [slotAt, hk]
            · intro k' hk' e'
              omega
          · simp only [hk, ↓reduceIte] at h
            rw [findSlotFrom_shift rest id 0 1] at h
            cases h' : findSlotFrom rest id 0 with
            | none => simp [h'] at h
            | some j' =>
                simp only [h', Option.map_some, Option.some.injEq] at h
                subst h
                obtain ⟨e, he, hall⟩ := ih j' h'
                refine ⟨e, ?_, ?_⟩
                · simp only [slotAt]
                  exact he
                · intro k' hk' e'
                  cases k' with
                  | zero => simp [slotAt, hk]
                  | succ k'' =>
                      simp only [slotAt]
                      exact hall k'' (by omega) e'

/-- `find` and `lookup` agree: the slot `find` returns holds exactly the entry
    a lookup reads. -/
theorem lookupSlots_of_findSlot (s : Slots) (id : ReqId) (j : Nat) (e : Entry)
    (h : findSlot s id = some j) (hrow : slotAt s j = some (id, e)) :
    lookupSlots s id = some e := by
  unfold findSlot at h
  induction s generalizing j with
  | nil => simp [findSlotFrom] at h
  | cons row rest ih =>
      cases row with
      | none =>
          simp only [findSlotFrom] at h
          rw [findSlotFrom_shift rest id 0 1] at h
          cases h' : findSlotFrom rest id 0 with
          | none => simp [h'] at h
          | some j' =>
              simp only [h', Option.map_some, Option.some.injEq] at h
              subst h
              simp only [slotAt] at hrow
              simp only [lookupSlots]
              exact ih j' h' hrow
      | some p =>
          obtain ⟨k, e₀⟩ := p
          simp only [findSlotFrom] at h
          by_cases hk : k = id
          · simp only [hk, ↓reduceIte, Option.some.injEq] at h
            subst h
            simp only [slotAt] at hrow
            injection hrow with hpair
            injection hpair with hkeq heq
            subst hkeq
            subst heq
            simp [lookupSlots]
          · simp only [hk, ↓reduceIte] at h
            rw [findSlotFrom_shift rest id 0 1] at h
            cases h' : findSlotFrom rest id 0 with
            | none => simp [h'] at h
            | some j' =>
                simp only [h', Option.map_some, Option.some.injEq] at h
                subst h
                simp only [slotAt] at hrow
                simp only [lookupSlots, hk, ↓reduceIte]
                exact ih j' h' hrow

/-- The allocator only ever fills a **free** slot: every occupied slot keeps
    its content at the same index. -/
theorem insertAtFree_preserves_occupied (s : Slots) (id : ReqId) (epoch : Nat) :
    ∀ (s' : Slots) (i : Nat) (row : SlotRow),
      insertAtFree s id epoch = some s' → slotAt s i = some row →
      slotAt s' i = some row := by
  induction s with
  | nil =>
      intro s' i row h _
      simp [insertAtFree] at h
  | cons hd rest ih =>
      intro s' i row h hrow
      cases hd with
      | none =>
          simp [insertAtFree] at h
          subst h
          cases i with
          | zero => simp [slotAt] at hrow
          | succ i =>
              simp only [slotAt] at hrow ⊢
              exact hrow
      | some p =>
          simp only [insertAtFree] at h
          cases hr : insertAtFree rest id epoch with
          | none => simp [hr] at h
          | some r =>
              simp only [hr, Option.map_some, Option.some.injEq] at h
              subst h
              cases i with
              | zero => exact hrow
              | succ i =>
                  simp only [slotAt] at hrow ⊢
                  exact ih r i row hr hrow

/-- An in-place update never moves or drops another slot. -/
theorem updateSlots_preserves_other (s : Slots) (id : ReqId) (f : Entry → Entry)
    (i : Nat) (k : ReqId) (e : Entry)
    (hrow : slotAt s i = some (k, e)) (hne : k ≠ id) :
    slotAt (updateSlots s id f) i = some (k, e) := by
  induction s generalizing i with
  | nil => simp [slotAt] at hrow
  | cons hd rest ih =>
      cases hd with
      | none =>
          cases i with
          | zero => simp [slotAt] at hrow
          | succ i =>
              simp only [slotAt] at hrow ⊢
              simp only [updateSlots]
              exact ih i hrow
      | some p =>
          obtain ⟨k', e'⟩ := p
          cases i with
          | zero =>
              simp only [slotAt] at hrow ⊢
              injection hrow with hpair
              injection hpair with hkeq heq
              subst hkeq
              subst heq
              simp only [updateSlots]
              by_cases hk' : k' = id
              · exact absurd hk' hne
              · simp only [hk', ↓reduceIte]
                rfl
          | succ i =>
              simp only [slotAt] at hrow ⊢
              simp only [updateSlots]
              by_cases hk' : k' = id
              · simp only [hk', ↓reduceIte, slotAt]
                exact hrow
              · simp only [hk', ↓reduceIte, slotAt]
                exact ih i hrow

/-! ### An entry never moves: writing a free slot, updating an entry in place,
    or clearing another cookie's slot leaves every id's slot index alone. -/

theorem findSlotFrom_writeSlot_free (s : Slots) (i : Nat) (k : ReqId) (e : Entry)
    (id : ReqId) (hfree : slotAt s i = none) (hne : k ≠ id) (base : Nat) :
    findSlotFrom (writeSlot s i (some (k, e))) id base = findSlotFrom s id base := by
  induction s generalizing i base with
  | nil => rfl
  | cons row rest ih =>
      cases i with
      | zero =>
          simp only [writeSlot, slotAt] at hfree ⊢
          cases row with
          | none => simp [findSlotFrom, hne]
          | some p => simp at hfree
      | succ i =>
          simp only [writeSlot, slotAt] at hfree ⊢
          cases row with
          | none =>
              simp only [findSlotFrom]
              exact ih i hfree (base + 1)
          | some p =>
              obtain ⟨k', e'⟩ := p
              simp only [findSlotFrom]
              by_cases hk' : k' = id
              · simp [hk']
              · simp [hk', ih i hfree (base + 1)]

theorem findSlot_writeSlot_free (s : Slots) (i : Nat) (k : ReqId) (e : Entry)
    (id : ReqId) (hfree : slotAt s i = none) (hne : k ≠ id) :
    findSlot (writeSlot s i (some (k, e))) id = findSlot s id :=
  findSlotFrom_writeSlot_free s i k e id hfree hne 0

theorem findSlotFrom_updateSlots (s : Slots) (id : ReqId) (f : Entry → Entry)
    (base : Nat) :
    findSlotFrom (updateSlots s id f) id base = findSlotFrom s id base := by
  induction s generalizing base with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none =>
          simp only [updateSlots, findSlotFrom]
          exact ih (base + 1)
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hk : k = id
          · subst hk
            simp [updateSlots, findSlotFrom]
          · simp [updateSlots, findSlotFrom, hk, ih (base + 1)]

/-- An in-place update keeps the slot index: a settled request stays where it
    was, so a later reclaim clears the same slot. -/
theorem findSlot_updateSlots (s : Slots) (id : ReqId) (f : Entry → Entry) :
    findSlot (updateSlots s id f) id = findSlot s id :=
  findSlotFrom_updateSlots s id f 0

theorem ite_of_true {P : Prop} [Decidable P] {α : Type} (a b : α) (h : P) :
    (if P then a else b) = a := by simp [h]

theorem ite_of_false {P : Prop} [Decidable P] {α : Type} (a b : α) (h : ¬P) :
    (if P then a else b) = b := by simp [h]

theorem clearSlots_cons_some (k : ReqId) (e : Entry) (rest : Slots)
    (cookie watermark : Nat) :
    clearSlots (some (k, e) :: rest) cookie watermark =
      (if k.cookie = cookie ∧ k.seq < watermark then none else some (k, e)) ::
        clearSlots rest cookie watermark := rfl

theorem clearSlots_cons_none (rest : Slots) (cookie watermark : Nat) :
    clearSlots (none :: rest) cookie watermark = none :: clearSlots rest cookie watermark := rfl

theorem findSlotFrom_clearSlots_other (s : Slots) (cookie watermark : Nat) (id : ReqId)
    (hne : id.cookie ≠ cookie) (base : Nat) :
    findSlotFrom (clearSlots s cookie watermark) id base = findSlotFrom s id base := by
  induction s generalizing base with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none =>
          rw [clearSlots_cons_none]
          simp only [findSlotFrom]
          exact ih (base + 1)
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hcond : k.cookie = cookie ∧ k.seq < watermark
          · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                none :: clearSlots rest cookie watermark := by
              rw [clearSlots_cons_some, ite_of_true _ _ hcond]
            rw [hrow]
            simp only [findSlotFrom]
            by_cases hk : k = id
            · have hc : id.cookie = cookie := by rw [← hk]; exact hcond.1
              exact absurd hc hne
            · simp only [hk, ↓reduceIte]
              exact ih (base + 1)
          · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                some (k, e) :: clearSlots rest cookie watermark := by
              rw [clearSlots_cons_some, ite_of_false _ _ hcond]
            rw [hrow]
            simp only [findSlotFrom]
            by_cases hk : k = id
            · simp only [hk, ↓reduceIte]
            · simp only [hk, ↓reduceIte]
              exact ih (base + 1)

/-- Reclaiming one cookie never moves another cookie's entries. -/
theorem findSlot_clearSlots_other (s : Slots) (cookie watermark : Nat) (id : ReqId)
    (hne : id.cookie ≠ cookie) :
    findSlot (clearSlots s cookie watermark) id = findSlot s id :=
  findSlotFrom_clearSlots_other s cookie watermark id hne 0

/-! ### Reclaim frees slots in place -/

theorem lookupSlots_clearSlots_below (s : Slots) (cookie watermark : Nat) (id : ReqId)
    (hc : id.cookie = cookie) (hlt : id.seq < watermark) :
    lookupSlots (clearSlots s cookie watermark) id = none := by
  induction s with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none =>
          rw [clearSlots_cons_none]
          simp only [lookupSlots]
          exact ih
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hk : k = id
          · have hcond : k.cookie = cookie ∧ k.seq < watermark := by
              refine ⟨?_, ?_⟩
              · rw [hk]; exact hc
              · rw [hk]; exact hlt
            have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                none :: clearSlots rest cookie watermark := by
              rw [clearSlots_cons_some, ite_of_true _ _ hcond]
            rw [hrow]
            simp only [lookupSlots]
            exact ih
          · by_cases hcond : k.cookie = cookie ∧ k.seq < watermark
            · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                  none :: clearSlots rest cookie watermark := by
                rw [clearSlots_cons_some, ite_of_true _ _ hcond]
              rw [hrow]
              simp only [lookupSlots]
              exact ih
            · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                  some (k, e) :: clearSlots rest cookie watermark := by
                rw [clearSlots_cons_some, ite_of_false _ _ hcond]
              rw [hrow]
              simp only [lookupSlots, hk, ↓reduceIte]
              exact ih

theorem lookupSlots_clearSlots_other (s : Slots) (cookie watermark : Nat) (id : ReqId)
    (hne : id.cookie ≠ cookie) :
    lookupSlots (clearSlots s cookie watermark) id = lookupSlots s id := by
  induction s with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none =>
          rw [clearSlots_cons_none]
          simp only [lookupSlots]
          exact ih
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hk : k = id
          · have hcond : ¬(k.cookie = cookie ∧ k.seq < watermark) := by
              intro h
              have hc' : id.cookie = cookie := by rw [← hk]; exact h.1
              exact hne hc'
            have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                some (k, e) :: clearSlots rest cookie watermark := by
              rw [clearSlots_cons_some, ite_of_false _ _ hcond]
            rw [hrow]
            simp only [lookupSlots, hk, ↓reduceIte]
          · by_cases hcond : k.cookie = cookie ∧ k.seq < watermark
            · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                  none :: clearSlots rest cookie watermark := by
                rw [clearSlots_cons_some, ite_of_true _ _ hcond]
              rw [hrow]
              simp only [lookupSlots, hk, ↓reduceIte]
              exact ih
            · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                  some (k, e) :: clearSlots rest cookie watermark := by
                rw [clearSlots_cons_some, ite_of_false _ _ hcond]
              rw [hrow]
              simp only [lookupSlots, hk, ↓reduceIte]
              exact ih

theorem lookupSlots_clearSlots_above (s : Slots) (cookie watermark : Nat) (id : ReqId)
    (_hc : id.cookie = cookie) (hge : watermark ≤ id.seq) :
    lookupSlots (clearSlots s cookie watermark) id = lookupSlots s id := by
  induction s with
  | nil => rfl
  | cons row rest ih =>
      cases row with
      | none =>
          rw [clearSlots_cons_none]
          simp only [lookupSlots]
          exact ih
      | some p =>
          obtain ⟨k, e⟩ := p
          by_cases hk : k = id
          · have hcond : ¬(k.cookie = cookie ∧ k.seq < watermark) := by
              intro h
              have hlt : id.seq < watermark := by rw [← hk]; exact h.2
              omega
            have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                some (k, e) :: clearSlots rest cookie watermark := by
              rw [clearSlots_cons_some, ite_of_false _ _ hcond]
            rw [hrow]
            simp only [lookupSlots, hk, ↓reduceIte]
          · by_cases hcond : k.cookie = cookie ∧ k.seq < watermark
            · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                  none :: clearSlots rest cookie watermark := by
                rw [clearSlots_cons_some, ite_of_true _ _ hcond]
              rw [hrow]
              simp only [lookupSlots, hk, ↓reduceIte]
              exact ih
            · have hrow : clearSlots (some (k, e) :: rest) cookie watermark =
                  some (k, e) :: clearSlots rest cookie watermark := by
                rw [clearSlots_cons_some, ite_of_false _ _ hcond]
              rw [hrow]
              simp only [lookupSlots, hk, ↓reduceIte]
              exact ih

theorem clearSlots_replicate_none (n : Nat) (cookie watermark : Nat) :
    clearSlots (List.replicate n none) cookie watermark = List.replicate n none := by
  induction n with
  | zero => rfl
  | succ n ih =>
      rw [List.replicate_succ, clearSlots_cons_none, ih, ← List.replicate_succ]

/-- Reclaim frees a slot: an occupied slot below the watermark becomes free,
    so the shared budget is restored without moving anything. -/
theorem clearSlots_frees_slot (s : Slots) (cookie watermark : Nat) (i : Nat)
    (seq : Nat) (e : Entry) (hlt : seq < watermark)
    (hrow : slotAt s i = some (⟨cookie, seq⟩, e)) :
    hasFree (clearSlots s cookie watermark) = true := by
  induction s generalizing i with
  | nil => simp [slotAt] at hrow
  | cons hd rest ih =>
      cases i with
      | zero =>
          simp only [slotAt] at hrow
          cases hd with
          | none => simp at hrow
          | some p =>
              obtain ⟨k, e'⟩ := p
              injection hrow with hpair
              injection hpair with hk heq
              have hcond : k.cookie = cookie ∧ k.seq < watermark := by
                refine ⟨?_, ?_⟩
                · have hkc : k.cookie = (⟨cookie, seq⟩ : ReqId).cookie := by rw [hk]
                  exact hkc
                · have hks : k.seq = (⟨cookie, seq⟩ : ReqId).seq := by rw [hk]
                  rw [hks]
                  exact hlt
              have hrow' : clearSlots (some (k, e') :: rest) cookie watermark =
                  none :: clearSlots rest cookie watermark := by
                rw [clearSlots_cons_some, ite_of_true _ _ hcond]
              rw [hrow']
              first | rfl | simp [hasFree]
      | succ i =>
          simp only [slotAt] at hrow
          cases hd with
          | none =>
              rw [clearSlots_cons_none]
              simp [hasFree]
          | some p =>
              rw [clearSlots_cons_some]
              by_cases hcond : p.1.cookie = cookie ∧ p.1.seq < watermark
              · rw [ite_of_true _ _ hcond]
                simp [hasFree]
              · rw [ite_of_false _ _ hcond]
                simp only [hasFree]
                exact ih i hrow

/-- The slot array's reclaim reads exactly like the list model's
    `reclaimTable`: clearing slots in place is the same operation. -/
theorem lookupSlots_cons_none (rest : Slots) (id : ReqId) :
    lookupSlots (none :: rest) id = lookupSlots rest id := rfl

theorem lookupSlots_cons_some (k : ReqId) (e : Entry) (rest : Slots) (id : ReqId) :
    lookupSlots (some (k, e) :: rest) id =
      (if k = id then some e else lookupSlots rest id) := rfl

theorem reclaimTable_cons (k : ReqId) (e : Entry) (rest : Table)
    (cookie watermark : Nat) :
    reclaimTable ((k, e) :: rest) cookie watermark =
      (if k.cookie = cookie then
        if k.seq < watermark then reclaimTable rest cookie watermark
        else (k, e) :: reclaimTable rest cookie watermark
       else (k, e) :: reclaimTable rest cookie watermark) := rfl

theorem lookup_cons_eq (k : ReqId) (e : Entry) (rest : Table) (id : ReqId) :
    lookup ((k, e) :: rest) id = (if k = id then some e else lookup rest id) := rfl

theorem lookupSlots_clearSlots_toSlotsAux (n : Nat) (t : Table) (h : t.length ≤ n)
    (cookie watermark : Nat) (id : ReqId) :
    lookupSlots (clearSlots (toSlotsAux n t) cookie watermark) id =
      lookup (reclaimTable t cookie watermark) id := by
  induction n generalizing t with
  | zero =>
      have ht : t = [] := List.eq_nil_of_length_eq_zero (by omega)
      subst ht
      rfl
  | succ n ih =>
      cases t with
      | nil =>
          simp only [toSlotsAux, reclaimTable, lookup]
          rw [clearSlots_replicate_none]
          exact lookupSlots_replicate_none (n + 1) id
      | cons p rest =>
          obtain ⟨k, e⟩ := p
          have hrest : rest.length ≤ n := by simp at h; omega
          have hstep : toSlotsAux (n + 1) ((k, e) :: rest) =
              some (k, e) :: toSlotsAux n rest := rfl
          rw [hstep]
          by_cases hcond : k.cookie = cookie ∧ k.seq < watermark
          · have hrow : clearSlots (some (k, e) :: toSlotsAux n rest) cookie watermark =
                none :: clearSlots (toSlotsAux n rest) cookie watermark := by
              rw [clearSlots_cons_some, ite_of_true _ _ hcond]
            rw [hrow, lookupSlots_cons_none, reclaimTable_cons,
              ite_of_true _ _ hcond.1, ite_of_true _ _ hcond.2]
            exact ih rest hrest
          · have hrow : clearSlots (some (k, e) :: toSlotsAux n rest) cookie watermark =
                some (k, e) :: clearSlots (toSlotsAux n rest) cookie watermark := by
              rw [clearSlots_cons_some, ite_of_false _ _ hcond]
            rw [hrow, lookupSlots_cons_some, reclaimTable_cons]
            by_cases hkc : k.cookie = cookie
            · rw [ite_of_true _ _ hkc]
              by_cases hks : k.seq < watermark
              · exact absurd ⟨hkc, hks⟩ hcond
              · rw [ite_of_false _ _ hks, lookup_cons_eq]
                by_cases hk : k = id
                · rw [ite_of_true _ _ hk, ite_of_true _ _ hk]
                · rw [ite_of_false _ _ hk, ite_of_false _ _ hk]
                  exact ih rest hrest
            · rw [ite_of_false _ _ hkc, lookup_cons_eq]
              by_cases hk : k = id
              · rw [ite_of_true _ _ hk, ite_of_true _ _ hk]
              · rw [ite_of_false _ _ hk, ite_of_false _ _ hk]
                exact ih rest hrest

theorem lookupSlots_clearSlots_toSlots (t : Table) (h : t.length ≤ maxTrackedRequests)
    (cookie watermark : Nat) (id : ReqId) :
    lookupSlots (clearSlots (toSlots t) cookie watermark) id =
      lookup (reclaimTable t cookie watermark) id :=
  lookupSlots_clearSlots_toSlotsAux maxTrackedRequests t h cookie watermark id

/-! ### The slot array agrees with the list model, step by step

    `SlotsAgree` is the anti-drift obligation: a slot array and a list table
    agree when the array has the host's capacity and every id reads the same
    entry from both.  Agreement is preserved by every record step, so a
    successful replay over the slot array reads exactly like `rebuild`. -/

def SlotsAgree (s : Slots) (t : Table) : Prop :=
  s.length = maxTrackedRequests ∧ ∀ id, lookupSlots s id = lookup t id

theorem slotsAgree_toSlots (t : Table) (h : t.length ≤ maxTrackedRequests) :
    SlotsAgree (toSlots t) t :=
  ⟨toSlots_length t h, fun id => lookupSlots_toSlots t h id⟩

theorem slotsAgree_admit (s : Slots) (t : Table) (id : ReqId) (epoch : Nat) (s' : Slots)
    (h : SlotsAgree s t) (hs : admitSlots s id epoch = some s') :
    SlotsAgree s' (admitEntry t id epoch) := by
  unfold admitSlots at hs
  cases hl : lookupSlots s id with
  | some e =>
      simp only [hl, Option.some.injEq] at hs
      subst hs
      have ht : lookup t id = some e := by rw [← h.2 id, hl]
      rw [admitEntry_some t id epoch e ht]
      exact h
  | none =>
      simp only [hl] at hs
      have ht : lookup t id = none := by rw [← h.2 id, hl]
      refine ⟨?_, ?_⟩
      · rw [insertAtFree_length s id epoch s' hs, h.1]
      · intro other
        by_cases ho : other = id
        · rw [ho]
          rw [lookupSlots_insertAtFree_self s id epoch hl s' hs,
            lookup_admitEntry_none t id epoch ht]
        · rw [lookupSlots_insertAtFree_other s id epoch other (Ne.symm ho) s' hs,
            lookup_admitEntry_other t id other epoch (Ne.symm ho)]
          exact h.2 other

theorem slotsAgree_effect (s : Slots) (t : Table) (id : ReqId) (epoch : Nat)
    (h : SlotsAgree s t) :
    SlotsAgree (updateSlots s id (effectedAt epoch)) (markEffected t id epoch) := by
  refine ⟨by rw [updateSlots_length, h.1], ?_⟩
  intro other
  by_cases ho : other = id
  · rw [ho]
    rw [lookupSlots_updateSlots_self, lookup_markEffected_self, h.2 id]
    cases hl : lookup t id with
    | none => rfl
    | some x => cases x <;> rfl
  · rw [lookupSlots_updateSlots_other s id (effectedAt epoch) other ho,
      lookup_markEffected_other t id other epoch (Ne.symm ho)]
    exact h.2 other

theorem slotsAgree_result (s : Slots) (t : Table) (id : ReqId)
    (epoch status value : Nat) (h : SlotsAgree s t) :
    SlotsAgree (updateSlots s id (settledAt epoch status value))
      (markDone t id epoch status value) := by
  refine ⟨by rw [updateSlots_length, h.1], ?_⟩
  intro other
  by_cases ho : other = id
  · rw [ho]
    rw [lookupSlots_updateSlots_self, lookup_markDone_self, h.2 id]
    cases hl : lookup t id with
    | none => rfl
    | some x => cases x <;> rfl
  · rw [lookupSlots_updateSlots_other s id (settledAt epoch status value) other ho,
      lookup_markDone_other t id other epoch status value (Ne.symm ho)]
    exact h.2 other

theorem slotsAgree_unknown (s : Slots) (t : Table) (id : ReqId) (epoch : Nat)
    (h : SlotsAgree s t) :
    SlotsAgree (updateSlots s id (unknownAt epoch)) (markUnknown t id epoch) := by
  refine ⟨by rw [updateSlots_length, h.1], ?_⟩
  intro other
  by_cases ho : other = id
  · rw [ho]
    rw [lookupSlots_updateSlots_self, lookup_markUnknown_self, h.2 id]
    cases hl : lookup t id with
    | none => rfl
    | some x => cases x <;> rfl
  · rw [lookupSlots_updateSlots_other s id (unknownAt epoch) other ho,
      lookup_markUnknown_other t id other epoch (Ne.symm ho)]
    exact h.2 other

theorem slotsAgree_step (s : Slots) (t : Table) (r : Record) (s' : Slots)
    (h : SlotsAgree s t) (hs : applySlots s r = some s') :
    SlotsAgree s' (stepTable t r) := by
  cases hk : r.kind with
  | launch previous nextSeq =>
      simp only [applySlots, hk, Option.some.injEq] at hs
      subst hs
      simp only [stepTable, hk]
      exact h
  | ack cookie nextSeq =>
      simp only [applySlots, hk, Option.some.injEq] at hs
      subst hs
      simp only [stepTable, hk]
      exact h
  | admit op argHash =>
      simp only [applySlots, hk] at hs
      simp only [stepTable, hk]
      exact slotsAgree_admit s t r.id r.epoch s' h hs
  | effect payload =>
      simp only [applySlots, hk] at hs
      simp only [stepTable, hk]
      cases hl : lookupSlots s r.id with
      | none => simp [hl] at hs
      | some e =>
          simp only [hl, Option.some.injEq] at hs
          subst hs
          exact slotsAgree_effect s t r.id r.epoch h
  | result status value =>
      simp only [applySlots, hk] at hs
      simp only [stepTable, hk]
      cases hl : lookupSlots s r.id with
      | none => simp [hl] at hs
      | some e =>
          simp only [hl, Option.some.injEq] at hs
          subst hs
          exact slotsAgree_result s t r.id r.epoch status value h
  | unknown status =>
      simp only [applySlots, hk] at hs
      simp only [stepTable, hk]
      cases hl : lookupSlots s r.id with
      | none => simp [hl] at hs
      | some e =>
          simp only [hl, Option.some.injEq] at hs
          subst hs
          exact slotsAgree_unknown s t r.id r.epoch h

theorem foldl_applySlotsStep_none (log : Log) :
    log.foldl applySlotsStep none = none := by
  induction log with
  | nil => rfl
  | cons r rest ih =>
      simp only [List.foldl_cons, applySlotsStep]
      exact ih

/-- A successful replay over the slot array reads exactly like the list
    model's `replayTable`: the physical layout cannot drift from the model. -/
theorem foldl_applySlotsStep_agrees (log : Log) (s : Slots) (t : Table)
    (h : SlotsAgree s t) :
    ∀ s', log.foldl applySlotsStep (some s) = some s' →
      SlotsAgree s' (replayTable t log) := by
  induction log generalizing s t with
  | nil =>
      intro s' hs
      simp only [List.foldl_nil, Option.some.injEq] at hs
      subst hs
      exact h
  | cons r rest ih =>
      intro s' hs
      simp only [List.foldl_cons, applySlotsStep] at hs
      cases ha : applySlots s r with
      | none =>
          simp only [ha] at hs
          rw [foldl_applySlotsStep_none] at hs
          cases hs
      | some s1 =>
          simp only [ha] at hs
          exact ih s1 (stepTable t r) (slotsAgree_step s t r s1 h ha) s' hs

/-- Recovery over the slot array: whenever it succeeds, the array reads like
    `rebuild` of the same log. -/
theorem rebuildSlots_agrees (log : Log) (s' : Slots)
    (hs : log.foldl applySlotsStep (some (toSlots [])) = some s') :
    SlotsAgree s' (rebuild log) := by
  have h0 : SlotsAgree (toSlots []) [] := by
    refine ⟨?_, ?_⟩
    · exact toSlots_length [] (by simp [maxTrackedRequests])
    · intro id
      exact lookupSlots_toSlots [] (by simp [maxTrackedRequests]) id
  exact foldl_applySlotsStep_agrees log (toSlots []) [] h0 s' hs

/-! ### Replay fails closed for the same reasons as the host

    `apply_record` returns `Corrupt` when an `Effect`/`Result`/`Unknown` names an
    id with no slot, and `TableFull` when an `Admit` needs a slot and none is
    free.  Both are failures of the whole recovery, not silent skips. -/

theorem applySlots_none_of_missing (s : Slots) (r : Record)
    (hneeds : needsEntry r = true) (hmiss : lookupSlots s r.id = none) :
    applySlots s r = none := by
  cases hk : r.kind with
  | launch previous nextSeq => simp [needsEntry, hk] at hneeds
  | admit op argHash => simp [needsEntry, hk] at hneeds
  | ack cookie nextSeq => simp [needsEntry, hk] at hneeds
  | effect payload => simp [applySlots, hk, hmiss]
  | result status value => simp [applySlots, hk, hmiss]
  | unknown status => simp [applySlots, hk, hmiss]

theorem applySlots_table_full (s : Slots) (r : Record) (op argHash : Nat)
    (hkind : r.kind = Kind.admit op argHash) (hmiss : lookupSlots s r.id = none)
    (hfull : hasFree s = false) : applySlots s r = none := by
  simp only [applySlots, hkind]
  exact admitSlots_table_full s r.id r.epoch hmiss hfull

/-- Once the array is full, no further admission can succeed — the shared
    budget is a hard stop for replay as well as for live traffic. -/
theorem foldl_bind_none {α : Type} (ids : List α) (f : α → Slots → Option Slots) :
    ids.foldl (fun acc i => acc.bind (fun s => f i s)) none = none := by
  induction ids with
  | nil => rfl
  | cons i rest ih =>
      simp only [List.foldl_cons, Option.bind]
      exact ih

theorem admitSlots_foldl_full (s : Slots) (id : ReqId) (ids : List ReqId) (epoch : Nat)
    (hfull : hasFree s = false) (hmiss : lookupSlots s id = none) :
    (id :: ids).foldl (fun acc i => acc.bind (fun s => admitSlots s i epoch)) (some s) = none := by
  simp only [List.foldl_cons, Option.bind]
  rw [admitSlots_table_full s id epoch hmiss hfull]
  exact foldl_bind_none ids (fun i s => admitSlots s i epoch)


/-! ## Wave 7: the physical acknowledgment table and numeric limits

    Waves 3–6 modelled the acknowledgment watermarks twice: as an unbounded
    functional `AckTable` (`scanAcks`/`applyAck`) and as the host's fixed
    `[(u64, u64); MAX_ACKNOWLEDGED_CLIENTS]` slot array (`recordAck`).  This
    wave proves the two never drift, then closes the numeric edges the host
    handles explicitly: a saturated `u64` resume watermark, `checked_add`
    exhaustion when appending a sequence, and the u32 epoch floor in `open`.

    The slot table agrees with the functional table on every successful
    `recordAck`; when the slot table fails, either the functional table fails
    for the same reason or the 16-slot table is full.  Recovery over the
    slot array therefore refines `scanAcks`, and a full table is a real
    `TableFull`, never a silent overwrite. -/

/-! ### Cookie lookup and slot writes -/

def maxAcknowledgedClients : Nat := 16

def emptyAckSlots : AckSlots := List.replicate maxAcknowledgedClients (0, 0)

def slotCookie : AckSlots → Nat → Nat
  | [], _ => 0
  | (c, _) :: _, 0 => c
  | _ :: rest, n + 1 => slotCookie rest n

theorem findCookie_lt (s : AckSlots) (c i : Nat) (h : findCookie s c = some i) :
    i < s.length := by
  induction s generalizing i with
  | nil => simp [findCookie] at h
  | cons x rest ih =>
      obtain ⟨xc, xv⟩ := x
      simp only [findCookie] at h
      split at h
      · simp only [Option.some.injEq] at h
        subst h
        simp
      · rename_i hxc
        cases hrec : findCookie rest c with
        | none => simp [hrec] at h
        | some k =>
            simp only [hrec, Option.map, Option.some.injEq] at h
            subst h
            have := ih k hrec
            simp only [List.length_cons]
            omega

theorem findCookie_spec (s : AckSlots) (c i : Nat) (h : findCookie s c = some i) :
    slotCookie s i = c ∧ ∀ j, j < i → slotCookie s j ≠ c := by
  induction s generalizing i with
  | nil => simp [findCookie] at h
  | cons x rest ih =>
      obtain ⟨xc, xv⟩ := x
      simp only [findCookie] at h
      split at h
      · rename_i hxc
        simp only [Option.some.injEq] at h
        subst h
        constructor
        · exact hxc
        · intro j hj
          omega
      · rename_i hxc
        cases hrec : findCookie rest c with
        | none => simp [hrec] at h
        | some k =>
            simp only [hrec, Option.map, Option.some.injEq] at h
            subst h
            obtain ⟨hspec, hprev⟩ := ih k hrec
            constructor
            · simpa [slotCookie] using hspec
            · intro j hj
              cases j with
              | zero => simpa [slotCookie] using hxc
              | succ j' =>
                  have hj' : j' < k := by omega
                  simpa [slotCookie] using hprev j' hj'

theorem findCookie_none_spec (s : AckSlots) (c : Nat) (h : findCookie s c = none) :
    ∀ j, j < s.length → slotCookie s j ≠ c := by
  induction s with
  | nil => intro j hj; simp at hj
  | cons x rest ih =>
      obtain ⟨xc, xv⟩ := x
      intro j hj
      cases j with
      | zero =>
          simp only [findCookie] at h
          split at h
          · simp at h
          · rename_i hxc
            simpa [slotCookie] using hxc
      | succ j' =>
          have hj' : j' < rest.length := by simpa using hj
          simp only [findCookie] at h
          split at h
          · simp at h
          · rename_i hxc
            cases hrec : findCookie rest c with
            | none =>
                have hspec := ih hrec
                simpa [slotCookie] using hspec j' hj'
            | some k => simp [hrec] at h

theorem slotCookie_setSlot_same (s : AckSlots) (i : Nat) (v : Nat × Nat)
    (h : i < s.length) : slotCookie (setSlot s i v) i = v.1 := by
  induction s generalizing i with
  | nil => simp at h
  | cons x rest ih =>
      cases i with
      | zero => rfl
      | succ i' =>
          have hi' : i' < rest.length := by simpa using h
          simpa [setSlot, slotCookie] using ih i' hi'

theorem slotCookie_setSlot_other (s : AckSlots) (i : Nat) (v : Nat × Nat) (j : Nat)
    (h : j ≠ i) : slotCookie (setSlot s i v) j = slotCookie s j := by
  induction s generalizing i j with
  | nil => simp [setSlot, slotCookie]
  | cons x rest ih =>
      cases i with
      | zero =>
          cases j with
          | zero => exact absurd rfl h
          | succ j' => simp [setSlot, slotCookie]
      | succ i' =>
          cases j with
          | zero => simp [setSlot, slotCookie]
          | succ j' =>
              have hj' : j' ≠ i' := by omega
              simpa [setSlot, slotCookie] using ih i' j' hj'

theorem slotValue_setSlot_same (s : AckSlots) (i : Nat) (v : Nat × Nat)
    (h : i < s.length) : slotValue (setSlot s i v) i = v.2 := by
  induction s generalizing i with
  | nil => simp at h
  | cons x rest ih =>
      cases i with
      | zero => rfl
      | succ i' =>
          have hi' : i' < rest.length := by simpa using h
          simpa [setSlot, slotValue] using ih i' hi'

theorem slotValue_setSlot_other (s : AckSlots) (i : Nat) (v : Nat × Nat) (j : Nat)
    (h : j ≠ i) : slotValue (setSlot s i v) j = slotValue s j := by
  induction s generalizing i j with
  | nil => simp [setSlot, slotValue]
  | cons x rest ih =>
      cases i with
      | zero =>
          cases j with
          | zero => exact absurd rfl h
          | succ j' => simp [setSlot, slotValue]
      | succ i' =>
          cases j with
          | zero => simp [setSlot, slotValue]
          | succ j' =>
              have hj' : j' ≠ i' := by omega
              simpa [setSlot, slotValue] using ih i' j' hj'

theorem findCookie_replicate_zero (n : Nat) (c : Nat) (hc : c ≠ 0) :
    findCookie (List.replicate n (0, 0)) c = none := by
  induction n with
  | zero => rfl
  | succ n ih =>
      simp [List.replicate, findCookie, ih]
      omega

theorem findCookie_setSlot_new (s : AckSlots) (i : Nat) (c n : Nat)
    (hempty : findCookie s 0 = some i) (hnew : findCookie s c = none) (_hc : c ≠ 0) :
    findCookie (setSlot s i (c, n)) c = some i := by
  induction s generalizing i with
  | nil => cases hempty
  | cons x rest ih =>
      obtain ⟨xc, xv⟩ := x
      cases i with
      | zero =>
          simp only [setSlot, findCookie, ite_true]
      | succ i' =>
          have hxc : xc ≠ 0 := by
            intro h0
            rw [h0] at hempty
            simp only [findCookie, ite_true, Option.some.injEq] at hempty
            omega
          have hrec : findCookie rest 0 = some i' := by
            simp only [findCookie, ite_eq_right hxc] at hempty
            cases h : findCookie rest 0 with
            | none =>
                simp only [h, Option.map] at hempty
                cases hempty
            | some j =>
                simp only [h, Option.map, Option.some.injEq] at hempty
                have hji : j = i' := by omega
                rw [hji] at h ⊢
          have hxc' : xc ≠ c := by
            have hnc := findCookie_none_spec (⟨xc, xv⟩ :: rest) c hnew 0
              (by simp only [List.length_cons]; omega)
            simpa only [slotCookie] using hnc
          have hnew' : findCookie rest c = none := by
            simp only [findCookie, ite_eq_right hxc'] at hnew
            cases h : findCookie rest c with
            | none => rfl
            | some j =>
                simp only [h, Option.map] at hnew
                cases hnew
          have hih := ih i' hrec hnew'
          rw [setSlot, findCookie, ite_eq_right hxc']
          simp only [hih, Option.map]

theorem findCookie_setSlot_same (s : AckSlots) (i : Nat) (c n : Nat)
    (hfind : findCookie s c = some i) :
    findCookie (setSlot s i (c, n)) c = some i := by
  induction s generalizing i with
  | nil => cases hfind
  | cons x rest ih =>
      obtain ⟨xc, xv⟩ := x
      cases i with
      | zero =>
          simp only [setSlot, findCookie, ite_true]
      | succ i' =>
          have hxc : xc ≠ c := by
            intro hc'
            rw [hc'] at hfind
            simp only [findCookie, ite_true, Option.some.injEq] at hfind
            omega
          have hrec : findCookie rest c = some i' := by
            simp only [findCookie, ite_eq_right hxc] at hfind
            cases h : findCookie rest c with
            | none =>
                simp only [h, Option.map] at hfind
                cases hfind
            | some j =>
                simp only [h, Option.map, Option.some.injEq] at hfind
                have hji : j = i' := by omega
                rw [hji] at h ⊢
          have hih := ih i' hrec
          rw [setSlot, findCookie, ite_eq_right hxc]
          simp only [hih, Option.map]

theorem findCookie_setSlot_other (s : AckSlots) (i : Nat) (c n d : Nat)
    (hold : slotCookie s i = 0 ∨ slotCookie s i = c)
    (hd0 : d ≠ 0) (hdc : d ≠ c) :
    findCookie (setSlot s i (c, n)) d = findCookie s d := by
  induction s generalizing i with
  | nil => simp [setSlot, findCookie]
  | cons x rest ih =>
      obtain ⟨xc, xv⟩ := x
      cases i with
      | zero =>
          have hxc : xc ≠ d := by
            intro hxd
            rcases hold with h | h
            · exact hd0 (hxd.symm.trans h)
            · exact hdc (hxd.symm.trans h)
          have hcd : c ≠ d := fun h => hdc h.symm
          simp [setSlot, findCookie, hxc, hcd]
      | succ i' =>
          have hold' : slotCookie rest i' = 0 ∨ slotCookie rest i' = c := by
            simpa [slotCookie] using hold
          have hrec := ih i' hold'
          by_cases hxd : xc = d
          · simp [setSlot, findCookie, hxd]
          · simp [setSlot, findCookie, hxd, hrec]


/-! ### The slot table versus the functional table -/

def ackOfSlots (s : AckSlots) : AckTable :=
  fun c =>
    if c = 0 then 0
    else
      match findCookie s c with
      | some i => slotValue s i
      | none => 0

theorem ackOfSlots_zero (s : AckSlots) : ackOfSlots s 0 = 0 := by
  unfold ackOfSlots
  simp

theorem ackOfSlots_of_find_some (s : AckSlots) (c i : Nat)
    (hc : c ≠ 0) (h : findCookie s c = some i) :
    ackOfSlots s c = slotValue s i := by
  unfold ackOfSlots
  rw [ite_eq_right hc, h]

theorem ackOfSlots_of_find_none (s : AckSlots) (c : Nat)
    (hc : c ≠ 0) (h : findCookie s c = none) :
    ackOfSlots s c = 0 := by
  unfold ackOfSlots
  rw [ite_eq_right hc, h]

theorem ackOfSlots_setSlot_same (s : AckSlots) (i c n : Nat)
    (hfind : findCookie s c = some i) (hc : c ≠ 0) :
    ackOfSlots (setSlot s i (c, n)) c = n := by
  unfold ackOfSlots
  rw [ite_eq_right hc, findCookie_setSlot_same s i c n hfind]
  exact slotValue_setSlot_same s i (c, n) (findCookie_lt s c i hfind)

theorem ackOfSlots_setSlot_fresh (s : AckSlots) (i c n : Nat)
    (hempty : findCookie s 0 = some i) (hmissing : findCookie s c = none)
    (hc : c ≠ 0) :
    ackOfSlots (setSlot s i (c, n)) c = n := by
  unfold ackOfSlots
  rw [ite_eq_right hc, findCookie_setSlot_new s i c n hempty hmissing hc]
  exact slotValue_setSlot_same s i (c, n) (findCookie_lt s 0 i hempty)

theorem ackOfSlots_setSlot_other (s : AckSlots) (i c n d : Nat)
    (hold : slotCookie s i = 0 ∨ slotCookie s i = c)
    (hd0 : d ≠ 0) (hdc : d ≠ c) :
    ackOfSlots (setSlot s i (c, n)) d = ackOfSlots s d := by
  unfold ackOfSlots
  rw [ite_eq_right hd0, ite_eq_right hd0]
  rw [findCookie_setSlot_other s i c n d hold hd0 hdc]
  cases hf : findCookie s d with
  | none => rfl
  | some j =>
      have hjne : j ≠ i := by
        intro hji
        rw [hji] at hf
        have hspec := (findCookie_spec s d i hf).1
        rcases hold with h | h <;> omega
      change slotValue (setSlot s i (c, n)) j = slotValue s j
      rw [slotValue_setSlot_other s i (c, n) j hjne]

theorem recordAck_shape (s s' : AckSlots) (c n : Nat)
    (h : recordAck s c n = some s') :
    c ≠ 0 ∧ n ≠ 0 ∧
      ((∃ i, findCookie s c = some i ∧ slotValue s i ≤ n ∧ s' = setSlot s i (c, n)) ∨
       (findCookie s c = none ∧ ∃ i, findCookie s 0 = some i ∧ s' = setSlot s i (c, n))) := by
  unfold recordAck at h
  by_cases hz : c = 0 ∨ n = 0
  · simp [hz] at h
  · have hc : c ≠ 0 := fun hc => hz (Or.inl hc)
    have hn : n ≠ 0 := fun hn => hz (Or.inr hn)
    rw [ite_eq_right hz] at h
    cases hfc : findCookie s c with
    | some i =>
        simp only [hfc] at h
        by_cases hlt : n < slotValue s i
        · simp [hlt] at h
        · simp only [hlt, ↓reduceIte] at h
          injection h with hs'
          subst hs'
          exact ⟨hc, hn, Or.inl ⟨i, rfl, Nat.le_of_not_gt hlt, rfl⟩⟩
    | none =>
        simp only [hfc] at h
        cases hf0 : findCookie s 0 with
        | none => simp [hf0] at h
        | some i =>
            simp only [hf0] at h
            injection h with hs'
            subst hs'
            exact ⟨hc, hn, Or.inr ⟨rfl, i, rfl, rfl⟩⟩

theorem recordAck_agrees (s s' : AckSlots) (c n : Nat)
    (h : recordAck s c n = some s') :
    applyAck (ackOfSlots s) c n = some (ackOfSlots s') := by
  obtain ⟨hc, hn, hshape⟩ := recordAck_shape s s' c n h
  have hz : ¬ (c = 0 ∨ n = 0) := fun hz => hz.elim hc hn
  unfold applyAck
  rw [ite_eq_right hz]
  cases hshape with
  | inl hsome =>
      obtain ⟨i, hfind, hle, hs'⟩ := hsome
      subst hs'
      have ha : ackOfSlots s c = slotValue s i := ackOfSlots_of_find_some s c i hc hfind
      unfold raiseAck
      rw [ite_eq_right (by rw [ha]; omega)]
      simp only [Option.some.injEq]
      funext d
      by_cases hdc : d = c
      · rw [hdc, ite_eq_left rfl]
        exact (ackOfSlots_setSlot_same s i c n hfind hc).symm
      · rw [ite_eq_right hdc]
        by_cases hd0 : d = 0
        · rw [hd0, ackOfSlots_zero s, ackOfSlots_zero (setSlot s i (c, n))]
        · exact (ackOfSlots_setSlot_other s i c n d
            (Or.inr (findCookie_spec s c i hfind).1) hd0 hdc).symm
  | inr hfresh =>
      obtain ⟨hfc, i, hf0, hs'⟩ := hfresh
      subst hs'
      have ha : ackOfSlots s c = 0 := ackOfSlots_of_find_none s c hc hfc
      unfold raiseAck
      rw [ite_eq_right (by rw [ha]; omega)]
      simp only [Option.some.injEq]
      funext d
      by_cases hdc : d = c
      · rw [hdc, ite_eq_left rfl]
        exact (ackOfSlots_setSlot_fresh s i c n hf0 hfc hc).symm
      · rw [ite_eq_right hdc]
        by_cases hd0 : d = 0
        · rw [hd0, ackOfSlots_zero s, ackOfSlots_zero (setSlot s i (c, n))]
        · exact (ackOfSlots_setSlot_other s i c n d
            (Or.inl (findCookie_spec s 0 i hf0).1) hd0 hdc).symm

theorem recordAck_none_functional_or_full (s : AckSlots) (c n : Nat)
    (h : recordAck s c n = none) :
    applyAck (ackOfSlots s) c n = none ∨
      (findCookie s c = none ∧ findCookie s 0 = none) := by
  unfold recordAck at h
  by_cases hz : c = 0 ∨ n = 0
  · left
    unfold applyAck
    rw [ite_eq_left hz]
  · have hc : c ≠ 0 := fun hc => hz (Or.inl hc)
    rw [ite_eq_right hz] at h
    cases hfc : findCookie s c with
    | some i =>
        simp only [hfc] at h
        by_cases hlt : n < slotValue s i
        · left
          unfold applyAck
          rw [ite_eq_right hz]
          have ha : ackOfSlots s c = slotValue s i := ackOfSlots_of_find_some s c i hc hfc
          unfold raiseAck
          rw [ite_eq_left (by rw [ha]; exact hlt)]
        · simp [hlt] at h
    | none =>
        simp only [hfc] at h
        cases hf0 : findCookie s 0 with
        | none => exact Or.inr ⟨rfl, rfl⟩
        | some i => simp [hf0] at h

theorem recordAck_nondec (s s' : AckSlots) (c n : Nat)
    (h : recordAck s c n = some s') :
    ∀ d, ackOfSlots s d ≤ ackOfSlots s' d := by
  obtain ⟨hc, hn, hshape⟩ := recordAck_shape s s' c n h
  intro d
  by_cases hd0 : d = 0
  · rw [hd0, ackOfSlots_zero s, ackOfSlots_zero s']
    exact Nat.zero_le _
  by_cases hdc : d = c
  · rw [hdc]
    cases hshape with
    | inl hsome =>
        obtain ⟨i, hfind, hle, hs'⟩ := hsome
        subst hs'
        rw [ackOfSlots_setSlot_same s i c n hfind hc]
        exact Nat.le_trans (Nat.le_of_eq (ackOfSlots_of_find_some s c i hc hfind)) hle
    | inr hfresh =>
        obtain ⟨hfc, i, hf0, hs'⟩ := hfresh
        subst hs'
        rw [ackOfSlots_setSlot_fresh s i c n hf0 hfc hc]
        exact Nat.le_trans (Nat.le_of_eq (ackOfSlots_of_find_none s c hc hfc)) (Nat.zero_le n)
  · cases hshape with
    | inl hsome =>
        obtain ⟨i, hfind, hle, hs'⟩ := hsome
        subst hs'
        rw [ackOfSlots_setSlot_other s i c n d
          (Or.inr (findCookie_spec s c i hfind).1) hd0 hdc]
        exact Nat.le_refl _
    | inr hfresh =>
        obtain ⟨hfc, i, hf0, hs'⟩ := hfresh
        subst hs'
        rw [ackOfSlots_setSlot_other s i c n d
          (Or.inl (findCookie_spec s 0 i hf0).1) hd0 hdc]
        exact Nat.le_refl _

theorem recordAck_existing_slot_stable (s s' : AckSlots) (c n i : Nat)
    (hfind : findCookie s c = some i) (h : recordAck s c n = some s') :
    findCookie s' c = some i := by
  obtain ⟨hc, hn, hshape⟩ := recordAck_shape s s' c n h
  cases hshape with
  | inl hsome =>
      obtain ⟨j, hfj, hle, hs'⟩ := hsome
      subst hs'
      have hji : j = i := by
        have h' := hfj.symm.trans hfind
        exact Option.some.inj h'
      subst j
      exact findCookie_setSlot_same s i c n hfind
  | inr hfresh =>
      obtain ⟨hfc, _, _⟩ := hfresh
      rw [hfc] at hfind
      cases hfind

theorem recordAck_fresh_first_empty (s s' : AckSlots) (c n i : Nat)
    (hfind : findCookie s c = none) (hempty : findCookie s 0 = some i)
    (h : recordAck s c n = some s') :
    findCookie s' c = some i ∧ slotValue s' i = n := by
  obtain ⟨hc, hn, hshape⟩ := recordAck_shape s s' c n h
  cases hshape with
  | inl hsome =>
      obtain ⟨j, hfj, _, _⟩ := hsome
      rw [hfind] at hfj
      cases hfj
  | inr hfresh =>
      obtain ⟨hfc, j, hf0, hs'⟩ := hfresh
      subst hs'
      have hji : j = i := Option.some.inj (hf0.symm.trans hempty)
      subst j
      exact ⟨findCookie_setSlot_new s i c n hempty hfc hc,
        slotValue_setSlot_same s i (c, n) (findCookie_lt s 0 i hempty)⟩

theorem recordAck_keeps_other_values (s s' : AckSlots) (c n d : Nat)
    (hd0 : d ≠ 0) (hdc : d ≠ c) (h : recordAck s c n = some s') :
    ackOfSlots s' d = ackOfSlots s d := by
  obtain ⟨hc, hn, hshape⟩ := recordAck_shape s s' c n h
  cases hshape with
  | inl hsome =>
      obtain ⟨i, hfind, hle, hs'⟩ := hsome
      subst hs'
      exact ackOfSlots_setSlot_other s i c n d
        (Or.inr (findCookie_spec s c i hfind).1) hd0 hdc
  | inr hfresh =>
      obtain ⟨hfc, i, hf0, hs'⟩ := hfresh
      subst hs'
      exact ackOfSlots_setSlot_other s i c n d
        (Or.inl (findCookie_spec s 0 i hf0).1) hd0 hdc

theorem recordAck_keeps_cookie_present (s s' : AckSlots) (c n d : Nat)
    (hd0 : d ≠ 0) (hdc : d ≠ c) (hpres : ∃ j, findCookie s d = some j)
    (h : recordAck s c n = some s') :
    ∃ j, findCookie s' d = some j := by
  obtain ⟨j, hfj⟩ := hpres
  obtain ⟨hc, hn, hshape⟩ := recordAck_shape s s' c n h
  cases hshape with
  | inl hsome =>
      obtain ⟨i, hfind, hle, hs'⟩ := hsome
      subst hs'
      exact ⟨j, by
        rw [findCookie_setSlot_other s i c n d
          (Or.inr (findCookie_spec s c i hfind).1) hd0 hdc]
        exact hfj⟩
  | inr hfresh =>
      obtain ⟨hfc, i, hf0, hs'⟩ := hfresh
      subst hs'
      exact ⟨j, by
        rw [findCookie_setSlot_other s i c n d
          (Or.inl (findCookie_spec s 0 i hf0).1) hd0 hdc]
        exact hfj⟩

theorem recordAck_full_general (s : AckSlots) (c n : Nat)
    (hmissing : findCookie s c = none) (hfull : findCookie s 0 = none) :
    recordAck s c n = none := by
  unfold recordAck
  by_cases hz : c = 0 ∨ n = 0
  · simp [hz]
  · rw [ite_eq_right hz, hmissing, hfull]

theorem emptyAckSlots_length : emptyAckSlots.length = maxAcknowledgedClients := by
  simp [emptyAckSlots]

theorem ackOfSlots_empty (c : Nat) : ackOfSlots emptyAckSlots c = 0 := by
  unfold ackOfSlots
  by_cases hc : c = 0
  · simp [hc]
  · rw [ite_eq_right hc]
    unfold emptyAckSlots
    rw [findCookie_replicate_zero maxAcknowledgedClients c hc]

/-! ## Waves 7: the bounded acknowledgment table and numeric limits -/

/-! ### Replay over the acknowledgment slot table -/

def applyAcks : AckTable → List (Nat × Nat) → Option AckTable
  | a, [] => some a
  | a, op :: rest =>
      match applyAck a op.1 op.2 with
      | none => none
      | some a' => applyAcks a' rest

def foldRecordAck : Option AckSlots → List (Nat × Nat) → Option AckSlots
  | none, _ => none
  | some s, [] => some s
  | some s, op :: rest =>
      match recordAck s op.1 op.2 with
      | none => none
      | some s' => foldRecordAck (some s') rest

def ackOps : Log → List (Nat × Nat)
  | [] => []
  | r :: rest =>
      match r.kind with
      | Kind.ack cookie nextSeq => (cookie, nextSeq) :: ackOps rest
      | _ => ackOps rest

theorem foldRecordAck_agrees (s s' : AckSlots) (ops : List (Nat × Nat))
    (h : foldRecordAck (some s) ops = some s') :
    applyAcks (ackOfSlots s) ops = some (ackOfSlots s') := by
  induction ops generalizing s with
  | nil =>
      simp only [foldRecordAck, Option.some.injEq] at h
      subst h
      rfl
  | cons op rest ih =>
      obtain ⟨c, n⟩ := op
      simp only [foldRecordAck] at h
      cases hr : recordAck s c n with
      | none => simp [hr] at h
      | some s1 =>
          simp only [hr] at h
          have hstep := recordAck_agrees s s1 c n hr
          simp only [applyAcks]
          rw [hstep]
          exact ih s1 h

theorem foldRecordAck_none_of_applyAcks_none (s : AckSlots) (ops : List (Nat × Nat))
    (h : applyAcks (ackOfSlots s) ops = none) :
    foldRecordAck (some s) ops = none := by
  induction ops generalizing s with
  | nil => simp [applyAcks] at h
  | cons op rest ih =>
      obtain ⟨c, n⟩ := op
      simp only [applyAcks] at h
      cases hr : recordAck s c n with
      | none => simp [foldRecordAck, hr]
      | some s1 =>
          have hstep := recordAck_agrees s s1 c n hr
          have h' : applyAcks (ackOfSlots s1) rest = none := by
            simpa [hstep] using h
          simp only [foldRecordAck, hr]
          exact ih s1 h'

theorem scanAcksStep_none (r : Record) : scanAcksStep none r = none := rfl

theorem foldl_scanAcksStep_none (log : Log) :
    log.foldl scanAcksStep none = none := by
  induction log with
  | nil => rfl
  | cons r rest ih =>
      simp only [List.foldl_cons, scanAcksStep_none]
      exact ih

theorem foldl_scanAcksStep_applyAcks (log : Log) (acc : Option AckTable) :
    log.foldl scanAcksStep acc =
      acc.bind (fun a => applyAcks a (ackOps log)) := by
  induction log generalizing acc with
  | nil => simp [ackOps, applyAcks]
  | cons r rest ih =>
      simp only [List.foldl_cons]
      cases hk : r.kind with
      | launch p n =>
          simp only [ackOps, hk, scanAcksStep]
          cases acc with
          | none => exact foldl_scanAcksStep_none rest
          | some a => simpa using ih (some a)
      | admit op argHash =>
          simp only [ackOps, hk, scanAcksStep]
          cases acc with
          | none => exact foldl_scanAcksStep_none rest
          | some a => simpa using ih (some a)
      | effect payload =>
          simp only [ackOps, hk, scanAcksStep]
          cases acc with
          | none => exact foldl_scanAcksStep_none rest
          | some a => simpa using ih (some a)
      | result status value =>
          simp only [ackOps, hk, scanAcksStep]
          cases acc with
          | none => exact foldl_scanAcksStep_none rest
          | some a => simpa using ih (some a)
      | unknown status =>
          simp only [ackOps, hk, scanAcksStep]
          cases acc with
          | none => exact foldl_scanAcksStep_none rest
          | some a => simpa using ih (some a)
      | ack cookie nextSeq =>
          simp only [ackOps, hk, scanAcksStep]
          cases acc with
          | none => exact foldl_scanAcksStep_none rest
          | some a =>
              cases ha : applyAck a cookie nextSeq with
              | none =>
                  simp [Option.bind, applyAcks, ha, foldl_scanAcksStep_none]
              | some a' =>
                  simp only [Option.bind, applyAcks, ha]
                  exact ih (some a')

theorem scanAcks_eq_applyAcks (log : Log) :
    scanAcks log = applyAcks recoverAck (ackOps log) := by
  unfold scanAcks
  have h := foldl_scanAcksStep_applyAcks log (some recoverAck)
  simpa [Option.bind] using h

theorem ackOfSlots_empty_recover : ackOfSlots emptyAckSlots = recoverAck := by
  funext c
  simp [recoverAck, ackOfSlots_empty]

theorem scanAcks_agrees_slots (log : Log) (s' : AckSlots)
    (hs : foldRecordAck (some emptyAckSlots) (ackOps log) = some s') :
    scanAcks log = some (ackOfSlots s') := by
  rw [scanAcks_eq_applyAcks, ← ackOfSlots_empty_recover]
  exact foldRecordAck_agrees emptyAckSlots s' (ackOps log) hs

/-! ### Saturated resume watermark -/

def u32Max : Nat := 2 ^ 32 - 1
def u64Max : Nat := 2 ^ 64 - 1

def satNext (s : Nat) : Nat := min (s + 1) u64Max

theorem satNext_ge (s : Nat) (h : s ≤ u64Max) : s ≤ satNext s := by
  unfold satNext
  omega

theorem satNext_gt (s : Nat) (h : s < u64Max) : s < satNext s := by
  unfold satNext
  omega

theorem satNext_bounded (s : Nat) : satNext s ≤ u64Max := by
  unfold satNext
  exact Nat.min_le_right _ _

theorem satNext_at_max : satNext u64Max = u64Max := by
  unfold satNext
  omega

theorem satNext_never_zero (s : Nat) : 0 < satNext s := by
  unfold satNext
  have hu : 0 < u64Max := by decide
  omega

def resumeWatermarkSat (t : Table) (a : AckTable) (cookie : Nat) : Nat :=
  max (satNext (maxSeq t cookie)) (max (a cookie) 1)

theorem resumeWatermarkSat_ge_ack (t : Table) (a : AckTable) (cookie : Nat) :
    a cookie ≤ resumeWatermarkSat t a cookie := by
  unfold resumeWatermarkSat
  omega

theorem resumeWatermarkSat_at_least_one (t : Table) (a : AckTable) (cookie : Nat) :
    1 ≤ resumeWatermarkSat t a cookie := by
  unfold resumeWatermarkSat
  omega

theorem resumeWatermarkSat_ge_maxSeq (t : Table) (a : AckTable) (cookie : Nat)
    (h : maxSeq t cookie ≤ u64Max) :
    maxSeq t cookie ≤ resumeWatermarkSat t a cookie := by
  unfold resumeWatermarkSat
  exact Nat.le_trans (satNext_ge (maxSeq t cookie) h) (Nat.le_max_left _ _)

theorem resumeWatermarkSat_gt_admitted (t : Table) (a : AckTable) (id : ReqId)
    (e : Entry) (h : (id, e) ∈ t) (hmax : maxSeq t id.cookie < u64Max) :
    id.seq < resumeWatermarkSat t a id.cookie := by
  have hle : id.seq ≤ maxSeq t id.cookie := maxSeq_ge_mem t id.cookie id e h rfl
  have hlt : id.seq < satNext (maxSeq t id.cookie) := by
    have hrise := satNext_gt (maxSeq t id.cookie) hmax
    omega
  exact Nat.lt_of_lt_of_le hlt (Nat.le_max_left _ _)

theorem resumeWatermarkSat_bounded (t : Table) (a : AckTable) (cookie : Nat)
    (ha : a cookie ≤ u64Max) :
    resumeWatermarkSat t a cookie ≤ u64Max := by
  unfold resumeWatermarkSat
  have hsat := satNext_bounded (maxSeq t cookie)
  have hone : 1 ≤ u64Max := by decide
  omega

theorem resumeWatermarkSat_at_exhaustion (t : Table) (a : AckTable) (cookie : Nat)
    (h : u64Max ≤ maxSeq t cookie) :
    resumeWatermarkSat t a cookie = max u64Max (max (a cookie) 1) := by
  unfold resumeWatermarkSat
  have hsat : satNext (maxSeq t cookie) = u64Max := by
    unfold satNext
    exact Nat.min_eq_right (by omega)
  rw [hsat]

/-! ### Append sequence exhaustion -/

def appendSeq (last : Option Nat) : Option Nat :=
  match last with
  | none => some 1
  | some s => if s < u64Max then some (s + 1) else none

theorem appendSeq_none_at_max : appendSeq (some u64Max) = none := by
  simp [appendSeq]

theorem appendSeq_some_gt (s n : Nat) (h : appendSeq (some s) = some n) : s < n := by
  change (if s < u64Max then some (s + 1) else none) = some n at h
  by_cases hs : s < u64Max
  · rw [ite_eq_left hs] at h
    injection h with hn
    omega
  · rw [ite_eq_right hs] at h
    cases h

theorem appendSeq_some_le (s n : Nat) (h : appendSeq (some s) = some n) : n ≤ u64Max := by
  change (if s < u64Max then some (s + 1) else none) = some n at h
  by_cases hs : s < u64Max
  · rw [ite_eq_left hs] at h
    injection h with hn
    omega
  · rw [ite_eq_right hs] at h
    cases h

theorem appendSeq_none_iff (s : Nat) :
    appendSeq (some s) = none ↔ u64Max ≤ s := by
  change (if s < u64Max then some (s + 1) else none) = none ↔ u64Max ≤ s
  by_cases hs : s < u64Max
  · rw [ite_eq_left hs]
    constructor
    · intro h
      cases h
    · intro h
      omega
  · rw [ite_eq_right hs]
    exact ⟨fun _ => Nat.le_of_not_gt hs, fun _ => rfl⟩

/-! ### Checked instance epoch -/

def publishEpochChecked (requested previous : Nat) : Option Nat :=
  if previous < u32Max then some (publishEpoch requested previous) else none

theorem publishEpochChecked_none_at_max (requested : Nat) :
    publishEpochChecked requested u32Max = none := by
  unfold publishEpochChecked
  rw [ite_eq_right (by omega)]

theorem publishEpochChecked_none_iff (requested previous : Nat) :
    publishEpochChecked requested previous = none ↔ u32Max ≤ previous := by
  unfold publishEpochChecked
  by_cases h : previous < u32Max
  · rw [ite_eq_left h]
    constructor
    · intro hn
      cases hn
    · intro hge
      omega
  · rw [ite_eq_right h]
    exact ⟨fun _ => Nat.le_of_not_gt h, fun _ => rfl⟩

theorem publishEpochChecked_some_gt (requested previous published : Nat)
    (h : publishEpochChecked requested previous = some published) :
    previous < published := by
  unfold publishEpochChecked at h
  by_cases hp : previous < u32Max
  · rw [ite_eq_left hp] at h
    injection h with hp'
    subst hp'
    exact publishEpoch_gt_previous requested previous
  · rw [ite_eq_right hp] at h
    cases h

theorem publishEpochChecked_some_ge_requested (requested previous published : Nat)
    (h : publishEpochChecked requested previous = some published) :
    requested ≤ published := by
  unfold publishEpochChecked at h
  by_cases hp : previous < u32Max
  · rw [ite_eq_left hp] at h
    injection h with hp'
    subst hp'
    exact publishEpoch_ge_requested requested previous
  · rw [ite_eq_right hp] at h
    cases h

theorem publishEpochChecked_never_reuses (requested previous published : Nat)
    (h : publishEpochChecked requested previous = some published) :
    published ≠ previous := by
  have hgt := publishEpochChecked_some_gt requested previous published h
  omega

theorem publishEpochChecked_bounded (requested previous published : Nat)
    (hreq : requested ≤ u32Max) (_hprev : previous ≤ u32Max)
    (h : publishEpochChecked requested previous = some published) :
    published ≤ u32Max := by
  unfold publishEpochChecked at h
  by_cases hp : previous < u32Max
  · rw [ite_eq_left hp] at h
    injection h with hp'
    subst hp'
    unfold publishEpoch
    omega
  · rw [ite_eq_right hp] at h
    cases h

theorem publishEpochChecked_eq (requested previous : Nat) (h : previous < u32Max) :
    publishEpochChecked requested previous = some (publishEpoch requested previous) := by
  unfold publishEpochChecked
  rw [ite_eq_left h]

/-! ## Wave 8: byte-level tail classification and fail-closed scanning -/

/-! The host `recovery.rs::scan` walks a record region and distinguishes three
    outcomes: a clean stop on an all-zero free area, a torn/partial record at
    the tail (dropped and reported), and corruption anywhere else (fail-closed
    with an error).  This wave models the byte-level decisions:
    `classify` mirrors `parse_record`'s check order behind a checksum oracle,
    `scanAux` mirrors the scan loop, and `openModel` mirrors `WalWriter::open`
    (tail zeroing, next sequence, buffer preservation).

    Not modelled here: the CRC32C value itself (`crcOk` is an oracle), real
    sector atomicity, and `fsync` ordering.  Wave 9 adds the 32-byte segment
    header parser and composes it with this open model. -/

def recordHeaderBytes : Nat := 40
def segmentHeaderBytes : Nat := 32
def maxPayloadBytes : Nat := 4096 + 20
def maxDataBytes : Nat := 4096
def walVersion : Nat := 1
def recordMagic : Nat := 0x524C5750

def byteAt (bs : List Nat) (i : Nat) : Nat := bs.getD i 0

def readU16 (bs : List Nat) (i : Nat) : Nat :=
  byteAt bs i + 256 * byteAt bs (i + 1)

def readU32 (bs : List Nat) (i : Nat) : Nat :=
  byteAt bs i + 256 * byteAt bs (i + 1) + 65536 * byteAt bs (i + 2)
    + 16777216 * byteAt bs (i + 3)

def readU64 (bs : List Nat) (i : Nat) : Nat :=
  readU32 bs i + 4294967296 * readU32 bs (i + 4)

def allZero (bs : List Nat) : Bool := bs.all fun b => b == 0

theorem allZero_nil : allZero [] = true := by
  simp [allZero]

theorem allZero_cons (b : Nat) (rest : List Nat) :
    allZero (b :: rest) = ((b == 0) && allZero rest) := by
  simp [allZero]

theorem allZero_replicate (n : Nat) : allZero (List.replicate n 0) = true := by
  induction n with
  | zero => rfl
  | succ n ih =>
      unfold allZero at ih
      change ((0 == 0) && (List.replicate n 0).all (fun b => b == 0)) = true
      rw [ih]
      rfl

def headerValid (bs : List Nat) : Bool :=
  decide (recordHeaderBytes ≤ bs.length) && (readU32 bs 0 == recordMagic) &&
  (readU16 bs 4 == walVersion) && decide (1 ≤ byteAt bs 6) &&
  decide (byteAt bs 6 ≤ 5) && decide (byteAt bs 7 ≤ 1) &&
  decide (readU32 bs 8 ≤ maxPayloadBytes)

def shapeValid (bs : List Nat) : Bool :=
  let plen := readU32 bs 8
  let kind := byteAt bs 6
  let body := bs.drop recordHeaderBytes
  (kind == 1 && plen == 12 && readU64 bs 28 == 0) ||
  (kind == 2 && plen == 16) ||
  (kind == 3 && decide (16 ≤ plen) && decide (readU32 body 8 ≤ maxDataBytes) &&
     decide (16 + readU32 body 8 = plen)) ||
  (kind == 4 && decide (20 ≤ plen) && decide (readU32 body 16 ≤ maxDataBytes) &&
     decide (20 + readU32 body 16 = plen)) ||
  (kind == 5 && plen == 8 && (readU64 bs 28 != 0) && (readU64 body 0 != 0))

inductive ParseOut
  | ok (total seq : Nat)
  | incomplete (total : Nat)
  | checksum (total : Nat)
  | other
  deriving Repr, DecidableEq

def parseRecord (crcOk : List Nat → Bool) (bs : List Nat) : ParseOut :=
  if headerValid bs = true then
    if bs.length < recordHeaderBytes + readU32 bs 8 then
      .incomplete (recordHeaderBytes + readU32 bs 8)
    else if crcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true then
      if shapeValid bs = true then .ok (recordHeaderBytes + readU32 bs 8) (readU64 bs 12)
      else .other
    else .checksum (recordHeaderBytes + readU32 bs 8)
  else .other

theorem parseRecord_ok_bounds {crcOk : List Nat → Bool} {bs : List Nat}
    {total seq : Nat} (h : parseRecord crcOk bs = .ok total seq) :
    recordHeaderBytes ≤ total ∧ total ≤ bs.length := by
  unfold parseRecord at h
  by_cases hh : headerValid bs = true
  · rw [ite_eq_left hh] at h
    by_cases hshort : bs.length < recordHeaderBytes + readU32 bs 8
    · rw [ite_eq_left hshort] at h
      cases h
    · rw [ite_eq_right hshort] at h
      by_cases hcrc : crcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true
      · rw [ite_eq_left hcrc] at h
        by_cases hs : shapeValid bs = true
        · rw [ite_eq_left hs] at h
          injection h with ht _
          subst ht
          constructor
          · omega
          · omega
        · rw [ite_eq_right hs] at h
          cases h
      · rw [ite_eq_right hcrc] at h
        cases h
  · rw [ite_eq_right hh] at h
    cases h

inductive Frame
  | empty
  | zeroTail
  | short
  | badMagic
  | parsed (total seq : Nat)
  | incomplete
  | checksum (total : Nat)
  | other
  deriving Repr, DecidableEq

def classify (crcOk : List Nat → Bool) (bs : List Nat) : Frame :=
  match bs with
  | [] => .empty
  | _ :: _ =>
      if allZero bs = true then .zeroTail
      else if bs.length < recordHeaderBytes then .short
      else if readU32 bs 0 ≠ recordMagic then .badMagic
      else match parseRecord crcOk bs with
        | .ok total seq => .parsed total seq
        | .incomplete _ => .incomplete
        | .checksum total => .checksum total
        | .other => .other

theorem classify_nil (crcOk : List Nat → Bool) : classify crcOk [] = .empty := rfl

theorem classify_zeroTail_of {crcOk : List Nat → Bool} {bs : List Nat}
    (hne : bs ≠ []) (hz : allZero bs = true) : classify crcOk bs = .zeroTail := by
  unfold classify
  split
  · contradiction
  · rw [ite_eq_left hz]

theorem classify_short_of {crcOk : List Nat → Bool} {bs : List Nat}
    (hne : bs ≠ []) (hz : allZero bs = false)
    (hlen : bs.length < recordHeaderBytes) : classify crcOk bs = .short := by
  unfold classify
  split
  · contradiction
  · rw [ite_eq_right (by simpa using hz), ite_eq_left hlen]

theorem classify_badMagic_of {crcOk : List Nat → Bool} {bs : List Nat}
    (hne : bs ≠ []) (hz : allZero bs = false)
    (hlen : ¬ bs.length < recordHeaderBytes) (hm : readU32 bs 0 ≠ recordMagic) :
    classify crcOk bs = .badMagic := by
  unfold classify
  split
  · contradiction
  · rw [ite_eq_right (by simpa using hz), ite_eq_right hlen, ite_eq_left hm]

theorem classify_parsed_bounds {crcOk : List Nat → Bool} {bs : List Nat}
    {total seq : Nat} (h : classify crcOk bs = .parsed total seq) :
    recordHeaderBytes ≤ total ∧ total ≤ bs.length := by
  unfold classify at h
  split at h
  · cases h
  · split at h
    · cases h
    · split at h
      · cases h
      · split at h
        · cases h
        · split at h
          · rename_i hp
            injection h with htotal hseq
            subst htotal
            subst hseq
            exact parseRecord_ok_bounds hp
          · cases h
          · cases h
          · cases h

inductive Fault
  | badMagic | badVersion | badSequence | checksum | visit | badHeader | other
  deriving Repr, DecidableEq

structure ScanInfo where
  records : Nat
  used : Nat
  lastSeq : Option Nat
  tail : Bool
  deriving Repr, DecidableEq

inductive ScanRes
  | ok (info : ScanInfo)
  | err (fault : Fault)
  deriving Repr, DecidableEq

set_option linter.unusedVariables false in
def scanAux (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat) : ScanRes :=
  match hcls : classify crcOk rest with
  | .empty => .ok ⟨records, used, last, false⟩
  | .zeroTail => .ok ⟨records, used, last, false⟩
  | .short => .ok ⟨records, used, last, true⟩
  | .badMagic => .err .badMagic
  | .other => .err .other
  | .incomplete => .ok ⟨records, used, last, true⟩
  | .checksum total =>
      if allZero (rest.drop total) = true then
        .ok ⟨records, used, last, true⟩
      else .err .checksum
  | .parsed total seq =>
      if (match last with | some l => decide (seq ≤ l) | none => false) then
        .err .badSequence
      else if visit seq = true then
        scanAux crcOk visit (used + total) (records + 1) (some seq) (rest.drop total)
      else .err .visit
termination_by rest.length
decreasing_by
  have hb := classify_parsed_bounds hcls
  have hpos : 0 < recordHeaderBytes := by decide
  have htot : 0 < total := by omega
  have hdrop : (List.drop total rest).length = rest.length - total := List.length_drop
  rw [hdrop]
  omega

theorem scanAux_empty (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (hc : classify crcOk rest = .empty) :
    scanAux crcOk visit used records last rest
      = .ok ⟨records, used, last, false⟩ := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_zeroTail (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (hc : classify crcOk rest = .zeroTail) :
    scanAux crcOk visit used records last rest
      = .ok ⟨records, used, last, false⟩ := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_short (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (hc : classify crcOk rest = .short) :
    scanAux crcOk visit used records last rest
      = .ok ⟨records, used, last, true⟩ := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_incomplete (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (hc : classify crcOk rest = .incomplete) :
    scanAux crcOk visit used records last rest
      = .ok ⟨records, used, last, true⟩ := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_badMagic (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (hc : classify crcOk rest = .badMagic) :
    scanAux crcOk visit used records last rest = .err .badMagic := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_other (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (hc : classify crcOk rest = .other) :
    scanAux crcOk visit used records last rest = .err .other := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_checksum_zero (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (total : Nat) (hc : classify crcOk rest = .checksum total)
    (hz : allZero (rest.drop total) = true) :
    scanAux crcOk visit used records last rest
      = .ok ⟨records, used, last, true⟩ := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_checksum_nonzero (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (total : Nat) (hc : classify crcOk rest = .checksum total)
    (hz : allZero (rest.drop total) = false) :
    scanAux crcOk visit used records last rest = .err .checksum := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_badSequence (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (total seq : Nat) (hc : classify crcOk rest = .parsed total seq)
    (hseq : (match last with | some l => decide (seq ≤ l) | none => false) = true) :
    scanAux crcOk visit used records last rest = .err .badSequence := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_visit_false (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (total seq : Nat) (hc : classify crcOk rest = .parsed total seq)
    (hseq : ¬ (match last with | some l => decide (seq ≤ l) | none => false) = true)
    (hv : visit seq = false) :
    scanAux crcOk visit used records last rest = .err .visit := by
  rw [scanAux.eq_def]
  split <;> simp_all

theorem scanAux_parsed (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat)
    (total seq : Nat) (hc : classify crcOk rest = .parsed total seq)
    (hseq : ¬ (match last with | some l => decide (seq ≤ l) | none => false) = true)
    (hv : visit seq = true) :
    scanAux crcOk visit used records last rest
      = scanAux crcOk visit (used + total) (records + 1) (some seq)
          (rest.drop total) := by
  rw [scanAux.eq_def]
  split <;> simp_all

def ScanBounds (used records : Nat) (rest : List Nat) (info : ScanInfo) : Prop :=
  used ≤ info.used ∧ records ≤ info.records ∧ info.used ≤ used + rest.length ∧
    (info.used = used ↔ info.records = records)

theorem scanBounds_same (used records : Nat) (last : Option Nat) (rest : List Nat) :
    ScanBounds used records rest ⟨records, used, last, false⟩ := by
  unfold ScanBounds
  dsimp only
  refine ⟨?_, ?_, ?_, ?_⟩
  · omega
  · omega
  · omega
  · constructor <;> intro _ <;> rfl

theorem scanAux_bounds (crcOk : List Nat → Bool) (visit : Nat → Bool) :
    ∀ (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo),
      scanAux crcOk visit used records last rest = .ok info →
        ScanBounds used records rest info := by
  apply scanAux.induct crcOk visit
    (fun used records last rest =>
      ∀ info, scanAux crcOk visit used records last rest = .ok info →
        ScanBounds used records rest info)
  · intro used records last rest hc info hres
    rw [scanAux_empty crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanBounds_same used records last rest
  · intro used records last rest hc info hres
    rw [scanAux_zeroTail crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanBounds_same used records last rest
  · intro used records last rest hc info hres
    rw [scanAux_short crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanBounds_same used records last rest
  · intro used records last rest hc info hres
    rw [scanAux_badMagic crcOk visit used records last rest hc] at hres
    cases hres
  · intro used records last rest hc info hres
    rw [scanAux_other crcOk visit used records last rest hc] at hres
    cases hres
  · intro used records last rest hc info hres
    rw [scanAux_incomplete crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanBounds_same used records last rest
  · intro used records last rest total hc hz info hres
    rw [scanAux_checksum_zero crcOk visit used records last rest total hc hz] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanBounds_same used records last rest
  · intro used records last rest total hc hz info hres
    rw [scanAux_checksum_nonzero crcOk visit used records last rest total hc (by simpa using hz)] at hres
    cases hres
  · intro used records last rest total seq hc hbad info hres
    rw [scanAux_badSequence crcOk visit used records last rest total seq hc hbad] at hres
    cases hres
  · intro used records last rest total seq hc hbad hv ih info hres
    rw [scanAux_parsed crcOk visit used records last rest total seq hc hbad hv] at hres
    have hb := ih info hres
    have htot := (classify_parsed_bounds hc).2
    have hpos := (classify_parsed_bounds hc).1
    have hhpos : 0 < recordHeaderBytes := by decide
    unfold ScanBounds at hb ⊢
    obtain ⟨h1, h2, h3, h4⟩ := hb
    clear h4
    rw [List.length_drop] at h3
    have htpos : 0 < total := by omega
    refine ⟨by omega, by omega, by omega, ?_⟩
    constructor <;> intro heq <;> omega
  · intro used records last rest total seq hc hbad hv info hres
    rw [scanAux_visit_false crcOk visit used records last rest total seq hc hbad (by simpa using hv)] at hres
    cases hres

def ScanProgress (records : Nat) (last : Option Nat) (info : ScanInfo) : Prop :=
  (info.records = records → info.lastSeq = last) ∧
  (∀ l, last = some l → records < info.records →
      ∃ l', info.lastSeq = some l' ∧ l < l')

theorem scanProgress_same (records : Nat) (last : Option Nat) (used : Nat) :
    ScanProgress records last ⟨records, used, last, false⟩ := by
  unfold ScanProgress
  dsimp only
  constructor
  · intro _; rfl
  · intro l _ hinc
    exact absurd hinc (Nat.lt_irrefl records)

theorem scanAux_progress (crcOk : List Nat → Bool) (visit : Nat → Bool) :
    ∀ (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo),
      scanAux crcOk visit used records last rest = .ok info →
        ScanProgress records last info := by
  apply scanAux.induct crcOk visit
    (fun used records last rest =>
      ∀ info, scanAux crcOk visit used records last rest = .ok info →
        ScanProgress records last info)
  · intro used records last rest hc info hres
    rw [scanAux_empty crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanProgress_same records last used
  · intro used records last rest hc info hres
    rw [scanAux_zeroTail crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanProgress_same records last used
  · intro used records last rest hc info hres
    rw [scanAux_short crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanProgress_same records last used
  · intro used records last rest hc info hres
    rw [scanAux_badMagic crcOk visit used records last rest hc] at hres
    cases hres
  · intro used records last rest hc info hres
    rw [scanAux_other crcOk visit used records last rest hc] at hres
    cases hres
  · intro used records last rest hc info hres
    rw [scanAux_incomplete crcOk visit used records last rest hc] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanProgress_same records last used
  · intro used records last rest total hc hz info hres
    rw [scanAux_checksum_zero crcOk visit used records last rest total hc hz] at hres
    simp only [ScanRes.ok.injEq] at hres
    subst hres
    exact scanProgress_same records last used
  · intro used records last rest total hc hz info hres
    rw [scanAux_checksum_nonzero crcOk visit used records last rest total hc (by simpa using hz)] at hres
    cases hres
  · intro used records last rest total seq hc hbad info hres
    rw [scanAux_badSequence crcOk visit used records last rest total seq hc hbad] at hres
    cases hres
  · intro used records last rest total seq hc hbad hv ih info hres
    rw [scanAux_parsed crcOk visit used records last rest total seq hc hbad hv] at hres
    have hb := scanAux_bounds crcOk visit (used + total) (records + 1)
      (some seq) (rest.drop total) info hres
    have hmono : records + 1 ≤ info.records := hb.2.1
    clear hb
    have hne : info.records ≠ records := by omega
    constructor
    · intro heq
      exact False.elim (hne heq)
    · intro l hl hinc
      cases hl' : last with
      | none =>
          rw [hl'] at hl
          simp at hl
      | some m =>
          rw [hl'] at hl
          simp only [Option.some.injEq] at hl
          subst m
          have hseqgt : l < seq := by
            have hcond : decide (seq ≤ l) = false := by
              simpa [hl'] using hbad
            by_cases hs : seq ≤ l
            · simp [hs] at hcond
            · omega
          have hp := ih info hres
          unfold ScanProgress at hp
          obtain ⟨hp1, hp2⟩ := hp
          by_cases heq : info.records = records + 1
          · exact ⟨seq, hp1 heq, hseqgt⟩
          · have hgt : records + 1 < info.records := by omega
            obtain ⟨l', hlast, hlt⟩ := hp2 seq rfl hgt
            exact ⟨l', hlast, by omega⟩
  · intro used records last rest total seq hc hbad hv info hres
    rw [scanAux_visit_false crcOk visit used records last rest total seq hc hbad (by simpa using hv)] at hres
    cases hres

theorem scanAux_ok_used_mono (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo)
    (h : scanAux crcOk visit used records last rest = .ok info) :
    used ≤ info.used := (scanAux_bounds crcOk visit used records last rest info h).1

theorem scanAux_ok_records_mono (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo)
    (h : scanAux crcOk visit used records last rest = .ok info) :
    records ≤ info.records := (scanAux_bounds crcOk visit used records last rest info h).2.1

theorem scanAux_ok_used_bound (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo)
    (h : scanAux crcOk visit used records last rest = .ok info) :
    info.used ≤ used + rest.length :=
  (scanAux_bounds crcOk visit used records last rest info h).2.2.1

theorem scanAux_used_eq_iff_records_eq (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo)
    (h : scanAux crcOk visit used records last rest = .ok info) :
    info.used = used ↔ info.records = records :=
  (scanAux_bounds crcOk visit used records last rest info h).2.2.2

theorem scanAux_last_of_no_progress (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo)
    (h : scanAux crcOk visit used records last rest = .ok info)
    (hp : info.records = records) : info.lastSeq = last :=
  (scanAux_progress crcOk visit used records last rest info h).1 hp

theorem scanAux_last_strict (crcOk : List Nat → Bool) (visit : Nat → Bool)
    (used records : Nat) (last : Option Nat) (rest : List Nat) (info : ScanInfo)
    (h : scanAux crcOk visit used records last rest = .ok info)
    (l : Nat) (hl : last = some l) (hinc : records < info.records) :
    ∃ l', info.lastSeq = some l' ∧ l < l' :=
  (scanAux_progress crcOk visit used records last rest info h).2 l hl hinc

/-! ### Writer reopen model -/

theorem allZero_append (a b : List Nat) :
    allZero (a ++ b) = (allZero a && allZero b) := by
  simp [allZero, List.all_append]

def zeroFrom (bs : List Nat) (start : Nat) : List Nat :=
  bs.take start ++ List.replicate (bs.length - start) 0

theorem zeroFrom_length (bs : List Nat) (start : Nat) :
    (zeroFrom bs start).length = bs.length := by
  unfold zeroFrom
  rw [List.length_append, List.length_take, List.length_replicate]
  by_cases h : start ≤ bs.length
  · rw [Nat.min_eq_left h]
    omega
  · rw [Nat.min_eq_right (by omega)]
    omega

theorem zeroFrom_take (bs : List Nat) (start : Nat) (h : start ≤ bs.length) :
    (zeroFrom bs start).take start = bs.take start := by
  unfold zeroFrom
  have hlen : start ≤ (List.take start bs).length := by
    rw [List.length_take, Nat.min_eq_left h]
    omega
  rw [List.take_append_of_le_length hlen, List.take_take, Nat.min_self]

theorem zeroFrom_drop_allZero (bs : List Nat) (start : Nat)
    (h : start ≤ bs.length) : allZero ((zeroFrom bs start).drop start) = true := by
  unfold zeroFrom
  have hlen : start ≤ (List.take start bs).length := by
    rw [List.length_take, Nat.min_eq_left h]
    omega
  have hz : List.drop start (List.take start bs) = [] := by
    apply List.drop_eq_nil_of_le
    rw [List.length_take, Nat.min_eq_left h]
    omega
  rw [List.drop_append_of_le_length hlen, hz, List.nil_append]
  exact allZero_replicate _

def recordArea (capacity : Nat) (bs : List Nat) : List Nat :=
  (bs.take capacity).drop segmentHeaderBytes

inductive OpenRes
  | ok (nextSeq used : Nat) (bytes : List Nat)
  | err (fault : Fault)
  deriving Repr, DecidableEq

def openModel (crcOk : List Nat → Bool) (capacity : Nat) (bs : List Nat) : OpenRes :=
  if capacity < segmentHeaderBytes ∨ bs.length < capacity then .err .badHeader
  else
    match scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) with
    | .err f => .err f
    | .ok info =>
        match appendSeq info.lastSeq with
        | none => .err .badHeader
        | some next =>
            .ok next (segmentHeaderBytes + info.used)
              (if info.tail then
                zeroFrom (bs.take capacity) (segmentHeaderBytes + info.used) ++ bs.drop capacity
               else bs)

theorem openModel_badCapacity (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (hcap : capacity < segmentHeaderBytes ∨ bs.length < capacity) :
    openModel crcOk capacity bs = .err .badHeader := by
  unfold openModel
  rw [ite_eq_left hcap]

theorem openModel_scanError (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (fault : Fault)
    (hcap : ¬ (capacity < segmentHeaderBytes ∨ bs.length < capacity))
    (hscan : scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) = .err fault) :
    openModel crcOk capacity bs = .err fault := by
  unfold openModel
  rw [ite_eq_right hcap, hscan]

theorem openModel_nextExhausted (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (info : ScanInfo)
    (hcap : ¬ (capacity < segmentHeaderBytes ∨ bs.length < capacity))
    (hscan : scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) = .ok info)
    (hnext : appendSeq info.lastSeq = none) :
    openModel crcOk capacity bs = .err .badHeader := by
  unfold openModel
  rw [ite_eq_right hcap, hscan]
  dsimp only
  rw [hnext]

theorem openModel_ok_spec (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (info : ScanInfo) (next : Nat)
    (hcap : ¬ (capacity < segmentHeaderBytes ∨ bs.length < capacity))
    (hscan : scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) :
    openModel crcOk capacity bs
      = .ok next (segmentHeaderBytes + info.used)
          (if info.tail then
            zeroFrom (bs.take capacity) (segmentHeaderBytes + info.used) ++ bs.drop capacity
           else bs) := by
  unfold openModel
  rw [ite_eq_right hcap, hscan]
  dsimp only
  rw [hnext]

theorem openModel_ok_noTail_bytes (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (info : ScanInfo) (next : Nat)
    (hcap : ¬ (capacity < segmentHeaderBytes ∨ bs.length < capacity))
    (hscan : scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) (htail : info.tail = false) :
    openModel crcOk capacity bs = .ok next (segmentHeaderBytes + info.used) bs := by
  rw [openModel_ok_spec crcOk capacity bs info next hcap hscan hnext, htail]
  rfl

theorem openModel_used_bounds (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (info : ScanInfo)
    (hcap : ¬ (capacity < segmentHeaderBytes ∨ bs.length < capacity))
    (hscan : scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) = .ok info) :
    segmentHeaderBytes ≤ segmentHeaderBytes + info.used ∧ segmentHeaderBytes + info.used ≤ capacity := by
  have hge : segmentHeaderBytes ≤ capacity := by omega
  have hle : capacity ≤ bs.length := by omega
  have hb := scanAux_ok_used_bound crcOk (fun _ => true) 0 0 none
    (recordArea capacity bs) info hscan
  have hlen : (recordArea capacity bs).length = capacity - segmentHeaderBytes := by
    unfold recordArea
    rw [List.length_drop, List.length_take, Nat.min_eq_left hle]
  rw [hlen] at hb
  constructor
  · omega
  · omega

theorem openModel_prefix_unchanged (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (info : ScanInfo) (next used : Nat) (out : List Nat)
    (hcap : ¬ (capacity < segmentHeaderBytes ∨ bs.length < capacity))
    (hscan : scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next)
    (hopen : openModel crcOk capacity bs = .ok next used out) :
    out.take used = (bs.take capacity).take used := by
  have hge : segmentHeaderBytes ≤ capacity := by omega
  have hle : capacity ≤ bs.length := by omega
  have hb := scanAux_ok_used_bound crcOk (fun _ => true) 0 0 none
    (recordArea capacity bs) info hscan
  have hlen : (recordArea capacity bs).length = capacity - segmentHeaderBytes := by
    unfold recordArea
    rw [List.length_drop, List.length_take, Nat.min_eq_left hle]
  rw [hlen] at hb
  rw [openModel_ok_spec crcOk capacity bs info next hcap hscan hnext] at hopen
  injection hopen with _ hused hout
  rw [← hused, ← hout]
  by_cases ht : info.tail = true
  · rw [ite_eq_left ht, List.take_append_of_le_length]
    · exact zeroFrom_take (bs.take capacity) (segmentHeaderBytes + info.used) (by
        rw [List.length_take, Nat.min_eq_left hle]
        omega)
    · rw [zeroFrom_length, List.length_take, Nat.min_eq_left hle]
      omega
  · rw [ite_eq_right ht, List.take_take, Nat.min_eq_left (by omega)]

theorem openModel_tail_suffix_zero (crcOk : List Nat → Bool) (capacity : Nat)
    (bs : List Nat) (info : ScanInfo) (next used : Nat) (out : List Nat)
    (hcap : ¬ (capacity < segmentHeaderBytes ∨ bs.length < capacity))
    (hscan : scanAux crcOk (fun _ => true) 0 0 none (recordArea capacity bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next)
    (hopen : openModel crcOk capacity bs = .ok next used out)
    (htail : info.tail = true) (hblen : bs.length = capacity) :
    allZero (out.drop used) = true := by
  have hge : segmentHeaderBytes ≤ capacity := by omega
  have hle : capacity ≤ bs.length := by omega
  have hb := scanAux_ok_used_bound crcOk (fun _ => true) 0 0 none
    (recordArea capacity bs) info hscan
  have hlen : (recordArea capacity bs).length = capacity - segmentHeaderBytes := by
    unfold recordArea
    rw [List.length_drop, List.length_take, Nat.min_eq_left hle]
  rw [hlen] at hb
  rw [openModel_ok_spec crcOk capacity bs info next hcap hscan hnext] at hopen
  injection hopen with _ hused hout
  rw [← hused, ← hout, ite_eq_left htail]
  have htake : bs.take capacity = bs := List.take_of_length_le (by omega)
  have hdrop : bs.drop capacity = [] := List.drop_eq_nil_of_le (by omega)
  rw [htake, hdrop, List.append_nil]
  exact zeroFrom_drop_allZero bs (segmentHeaderBytes + info.used) (by omega)

theorem appendSeq_some_positive (s n : Nat) (h : appendSeq (some s) = some n) :
    1 ≤ n := by
  unfold appendSeq at h
  dsimp only at h
  by_cases hs : s < u64Max
  · rw [ite_eq_left hs] at h
    injection h with hn
    omega
  · rw [ite_eq_right hs] at h
    simp at h

/-! ## Wave 9: segment header validation and integrated open

    `WalWriter::open` first parses the 32-byte `PWLG` segment header and only
    then scans `bytes[32..segment_bytes]`.  Wave 8's `openModel` assumed the
    header was already validated and (initially) used the record-header size
    for the record-area offset; this wave separates the two constants and
    models `parse_segment_header`, then composes it with `openModel`. -/

def segmentMagic : Nat := 0x474C5750
def segmentVersion : Nat := 1

structure SegmentHeader where
  serviceName : Nat
  instanceEpoch : Nat
  segmentBytes : Nat
  deriving Repr, DecidableEq

inductive HeaderOut
  | ok (header : SegmentHeader)
  | err (fault : Fault)
  deriving Repr, DecidableEq

/-- Mirror of `parse_segment_header`: length, magic, version, header size,
    header checksum (oracle), then the `segment_bytes >= 32` floor. -/
def parseHeader (headerCrc : List Nat → Bool) (bs : List Nat) : HeaderOut :=
  if bs.length < segmentHeaderBytes then .err .badHeader
  else if readU32 bs 0 ≠ segmentMagic then .err .badMagic
  else if readU16 bs 4 ≠ segmentVersion then .err .badVersion
  else if readU16 bs 6 ≠ segmentHeaderBytes then .err .badHeader
  else if headerCrc (bs.take segmentHeaderBytes) = true then
    if readU32 bs 24 < segmentHeaderBytes then .err .badHeader
    else .ok ⟨readU64 bs 8, readU32 bs 16, readU32 bs 24⟩
  else .err .checksum

theorem parseHeader_short (headerCrc : List Nat → Bool) (bs : List Nat)
    (h : bs.length < segmentHeaderBytes) :
    parseHeader headerCrc bs = .err .badHeader := by
  unfold parseHeader
  rw [ite_eq_left h]

theorem parseHeader_badMagic (headerCrc : List Nat → Bool) (bs : List Nat)
    (hlen : ¬ bs.length < segmentHeaderBytes)
    (hm : readU32 bs 0 ≠ segmentMagic) :
    parseHeader headerCrc bs = .err .badMagic := by
  unfold parseHeader
  rw [ite_eq_right hlen, ite_eq_left hm]

theorem parseHeader_badVersion (headerCrc : List Nat → Bool) (bs : List Nat)
    (hlen : ¬ bs.length < segmentHeaderBytes)
    (hm : readU32 bs 0 = segmentMagic)
    (hv : readU16 bs 4 ≠ segmentVersion) :
    parseHeader headerCrc bs = .err .badVersion := by
  have hm' : ¬ readU32 bs 0 ≠ segmentMagic := by
    rw [hm]
    intro hne
    exact hne rfl
  unfold parseHeader
  rw [ite_eq_right hlen, ite_eq_right hm', ite_eq_left hv]

theorem parseHeader_badHeaderLen (headerCrc : List Nat → Bool) (bs : List Nat)
    (hlen : ¬ bs.length < segmentHeaderBytes)
    (hm : readU32 bs 0 = segmentMagic)
    (hv : readU16 bs 4 = segmentVersion)
    (hh : readU16 bs 6 ≠ segmentHeaderBytes) :
    parseHeader headerCrc bs = .err .badHeader := by
  have hm' : ¬ readU32 bs 0 ≠ segmentMagic := by
    rw [hm]
    intro hne
    exact hne rfl
  have hv' : ¬ readU16 bs 4 ≠ segmentVersion := by
    rw [hv]
    intro hne
    exact hne rfl
  unfold parseHeader
  rw [ite_eq_right hlen, ite_eq_right hm', ite_eq_right hv', ite_eq_left hh]

theorem parseHeader_badCrc (headerCrc : List Nat → Bool) (bs : List Nat)
    (hlen : ¬ bs.length < segmentHeaderBytes)
    (hm : readU32 bs 0 = segmentMagic)
    (hv : readU16 bs 4 = segmentVersion)
    (hh : readU16 bs 6 = segmentHeaderBytes)
    (hc : headerCrc (bs.take segmentHeaderBytes) = false) :
    parseHeader headerCrc bs = .err .checksum := by
  have hm' : ¬ readU32 bs 0 ≠ segmentMagic := by
    rw [hm]
    intro hne
    exact hne rfl
  have hv' : ¬ readU16 bs 4 ≠ segmentVersion := by
    rw [hv]
    intro hne
    exact hne rfl
  have hh' : ¬ readU16 bs 6 ≠ segmentHeaderBytes := by
    rw [hh]
    intro hne
    exact hne rfl
  have hc' : ¬ (headerCrc (bs.take segmentHeaderBytes) = true) := by
    rw [hc]
    intro htrue
    cases htrue
  unfold parseHeader
  rw [ite_eq_right hlen, ite_eq_right hm', ite_eq_right hv', ite_eq_right hh',
    ite_eq_right hc']

theorem parseHeader_badSegmentBytes (headerCrc : List Nat → Bool) (bs : List Nat)
    (hlen : ¬ bs.length < segmentHeaderBytes)
    (hm : readU32 bs 0 = segmentMagic)
    (hv : readU16 bs 4 = segmentVersion)
    (hh : readU16 bs 6 = segmentHeaderBytes)
    (hc : headerCrc (bs.take segmentHeaderBytes) = true)
    (hsmall : readU32 bs 24 < segmentHeaderBytes) :
    parseHeader headerCrc bs = .err .badHeader := by
  have hm' : ¬ readU32 bs 0 ≠ segmentMagic := by
    rw [hm]
    intro hne
    exact hne rfl
  have hv' : ¬ readU16 bs 4 ≠ segmentVersion := by
    rw [hv]
    intro hne
    exact hne rfl
  have hh' : ¬ readU16 bs 6 ≠ segmentHeaderBytes := by
    rw [hh]
    intro hne
    exact hne rfl
  unfold parseHeader
  rw [ite_eq_right hlen, ite_eq_right hm', ite_eq_right hv', ite_eq_right hh',
    ite_eq_left hc, ite_eq_left hsmall]

theorem parseHeader_ok (headerCrc : List Nat → Bool) (bs : List Nat)
    (hlen : ¬ bs.length < segmentHeaderBytes)
    (hm : readU32 bs 0 = segmentMagic)
    (hv : readU16 bs 4 = segmentVersion)
    (hh : readU16 bs 6 = segmentHeaderBytes)
    (hc : headerCrc (bs.take segmentHeaderBytes) = true)
    (hbig : ¬ readU32 bs 24 < segmentHeaderBytes) :
    parseHeader headerCrc bs
      = .ok ⟨readU64 bs 8, readU32 bs 16, readU32 bs 24⟩ := by
  have hm' : ¬ readU32 bs 0 ≠ segmentMagic := by
    rw [hm]
    intro hne
    exact hne rfl
  have hv' : ¬ readU16 bs 4 ≠ segmentVersion := by
    rw [hv]
    intro hne
    exact hne rfl
  have hh' : ¬ readU16 bs 6 ≠ segmentHeaderBytes := by
    rw [hh]
    intro hne
    exact hne rfl
  unfold parseHeader
  rw [ite_eq_right hlen, ite_eq_right hm', ite_eq_right hv', ite_eq_right hh',
    ite_eq_left hc, ite_eq_right hbig]

theorem parseHeader_ok_bounds (headerCrc : List Nat → Bool) (bs : List Nat)
    (header : SegmentHeader)
    (h : parseHeader headerCrc bs = .ok header) :
    segmentHeaderBytes ≤ header.segmentBytes := by
  unfold parseHeader at h
  split at h
  · cases h
  · split at h
    · cases h
    · split at h
      · cases h
      · split at h
        · cases h
        · split at h
          · split at h
            · cases h
            · rename_i hbig
              injection h with hheader
              subst hheader
              dsimp only
              exact Nat.le_of_not_gt hbig
          · cases h

/-- `WalWriter::open` with the segment header parsed first. -/
def openSegmentModel (recordCrc headerCrc : List Nat → Bool) (bs : List Nat) : OpenRes :=
  match parseHeader headerCrc bs with
  | .err fault => .err fault
  | .ok header =>
      if bs.length < header.segmentBytes then .err .badHeader
      else openModel recordCrc header.segmentBytes bs

theorem openSegment_headerError (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (fault : Fault)
    (h : parseHeader headerCrc bs = .err fault) :
    openSegmentModel recordCrc headerCrc bs = .err fault := by
  unfold openSegmentModel
  rw [h]

theorem openSegment_badLength (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader)
    (h : parseHeader headerCrc bs = .ok header)
    (hshort : bs.length < header.segmentBytes) :
    openSegmentModel recordCrc headerCrc bs = .err .badHeader := by
  unfold openSegmentModel
  rw [h]
  dsimp only
  rw [ite_eq_left hshort]

theorem openSegment_spec (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader)
    (h : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes) :
    openSegmentModel recordCrc headerCrc bs
      = openModel recordCrc header.segmentBytes bs := by
  unfold openSegmentModel
  rw [h]
  dsimp only
  rw [ite_eq_right hfit]

theorem openSegment_ok_spec (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) :
    openSegmentModel recordCrc headerCrc bs
      = .ok next (segmentHeaderBytes + info.used)
          (if info.tail then
            zeroFrom (bs.take header.segmentBytes) (segmentHeaderBytes + info.used)
              ++ bs.drop header.segmentBytes
           else bs) := by
  rw [openSegment_spec recordCrc headerCrc bs header hhdr hfit]
  have hb := parseHeader_ok_bounds headerCrc bs header hhdr
  have hcap : ¬ (header.segmentBytes < segmentHeaderBytes ∨
      bs.length < header.segmentBytes) := by omega
  exact openModel_ok_spec recordCrc header.segmentBytes bs info next hcap hscan hnext

theorem openSegment_used_bounds (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info) :
    segmentHeaderBytes ≤ segmentHeaderBytes + info.used ∧
      segmentHeaderBytes + info.used ≤ header.segmentBytes := by
  have hb := parseHeader_ok_bounds headerCrc bs header hhdr
  have hcap : ¬ (header.segmentBytes < segmentHeaderBytes ∨
      bs.length < header.segmentBytes) := by omega
  exact openModel_used_bounds recordCrc header.segmentBytes bs info hcap hscan


/-! ## Wave 10: CRC32C and segment-header encoding

    Waves 8–9 took the record and segment-header checksum verdicts as opaque
    oracles (`crcOk`, `headerCrc`).  This wave models the actual Castagnoli
    CRC32C used by the host (`recovery.rs::crc32c`) and the segment-header
    encoder (`encode_segment_header`), then proves that parsing an encoded
    header with the real checksum returns the original header.

    The CRC is the host's bitwise variant: start from all ones, XOR each
    byte, run eight reflected polynomial steps per byte, invert at the end.
    Bytes are `Nat` values below 256; offsets stay in `Nat` (the model does
    not reason about machine-word wraps in the byte layout beyond the
    documented field widths).  The record *encoder* and payload layout are
    left to a later wave; `recordCrcOk` below already uses the real function,
    so record checksum verdicts are no longer oracle-valued. -/

/-- Reflected CRC32C polynomial. -/
def crcPoly : Nat := 0x82F63B78

/-- One reflected CRC bit step; `crc` is kept below `2^32`. -/
def crcBit (c : Nat) : Nat :=
  if c % 2 = 1 then (c / 2) ^^^ crcPoly else c / 2

/-- Eight polynomial steps. -/
def crcBits : Nat → Nat → Nat
  | 0, c => c
  | n + 1, c => crcBits n (crcBit c)

/-- Fold one input byte into the register. -/
def crcByte (crc byte : Nat) : Nat := crcBits 8 (crc ^^^ byte)

/-- Running CRC over a byte list, before the final inversion. -/
def crcUpdate : Nat → List Nat → Nat
  | crc, [] => crc
  | crc, b :: bs => crcUpdate (crcByte crc b) bs

/-- Castagnoli CRC32C over bytes, mirroring `crc32c` in `recovery.rs`. -/
def crc32c (bs : List Nat) : Nat := crcUpdate (2 ^ 32 - 1) bs ^^^ (2 ^ 32 - 1)

/-- Cancel the final inversion, used to relate the update and public forms. -/
theorem xor_mask_cancel (x : Nat) : (x ^^^ (2 ^ 32 - 1)) ^^^ (2 ^ 32 - 1) = x := by
  rw [Nat.xor_assoc, Nat.xor_self, Nat.xor_zero]

/-- One bit step preserves the 32-bit register bound. -/
theorem crcBit_lt (c : Nat) (h : c < 2 ^ 32) : crcBit c < 2 ^ 32 := by
  unfold crcBit
  split
  · apply Nat.xor_lt_two_pow
    · omega
    · decide
  · omega

/-- Any number of bit steps preserves the register bound. -/
theorem crcBits_lt (n c : Nat) (h : c < 2 ^ 32) : crcBits n c < 2 ^ 32 := by
  induction n generalizing c with
  | zero => exact h
  | succ n ih => exact ih _ (crcBit_lt c h)

/-- Folding a byte below 256 keeps the register below `2^32`. -/
theorem crcByte_lt (crc byte : Nat) (hc : crc < 2 ^ 32) (hb : byte < 256) :
    crcByte crc byte < 2 ^ 32 := by
  unfold crcByte
  apply crcBits_lt
  apply Nat.xor_lt_two_pow hc
  omega

/-- Folding a byte list of bytes below 256 keeps the register bounded. -/
theorem crcUpdate_lt (crc : Nat) (bs : List Nat) (hc : crc < 2 ^ 32)
    (hb : ∀ b ∈ bs, b < 256) : crcUpdate crc bs < 2 ^ 32 := by
  induction bs generalizing crc with
  | nil => exact hc
  | cons b rest ih =>
      apply ih
      · exact crcByte_lt crc b hc (hb b (by simp))
      · intro x hx
        exact hb x (by simp [hx])

/-- `crc32c` of well-formed bytes is a `u32` value. -/
theorem crc32c_lt (bs : List Nat) (hb : ∀ b ∈ bs, b < 256) : crc32c bs < 2 ^ 32 := by
  unfold crc32c
  apply Nat.xor_lt_two_pow
  · exact crcUpdate_lt _ _ (by omega) hb
  · decide

/-- Running the register over `a ++ b` equals running over `b` afterwards. -/
theorem crcUpdate_append (crc : Nat) (a b : List Nat) :
    crcUpdate crc (a ++ b) = crcUpdate (crcUpdate crc a) b := by
  induction a generalizing crc with
  | nil => rfl
  | cons x xs ih => exact ih (crcByte crc x)

/-- Composition form used by incremental encoders. -/
theorem crc32c_append (a b : List Nat) :
    crc32c (a ++ b) = crcUpdate (crc32c a ^^^ (2 ^ 32 - 1)) b ^^^ (2 ^ 32 - 1) := by
  unfold crc32c
  rw [crcUpdate_append, xor_mask_cancel]

/-- The empty byte string has CRC zero (host compatibility check). -/
theorem crc32c_nil : crc32c [] = 0 := by
  unfold crc32c crcUpdate
  rw [Nat.xor_self]

/- Published Castagnoli check value for `123456789` (`0xE3069283`). -/
set_option maxRecDepth 100000 in
theorem crc32c_check :
    crc32c [0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39] = 0xE3069283 := by
  decide

/-- Little-endian byte list of `v` in `len` bytes. -/
def leBytes (v len : Nat) : List Nat :=
  (List.range len).map (fun i => (v / 256 ^ i) % 256)

theorem leBytes_length (v len : Nat) : (leBytes v len).length = len := by
  simp [leBytes]

theorem leBytes_all_lt (v len : Nat) : ∀ b ∈ leBytes v len, b < 256 := by
  intro b hb
  simp [leBytes] at hb
  obtain ⟨i, _, rfl⟩ := hb
  exact Nat.mod_lt _ (by decide)

theorem all_lt_append {a b : List Nat}
    (ha : ∀ x ∈ a, x < 256) (hb : ∀ x ∈ b, x < 256) :
    ∀ x ∈ a ++ b, x < 256 := by
  intro x hx
  rcases List.mem_append.mp hx with h | h
  · exact ha x h
  · exact hb x h

/-- Two-byte little-endian reads expand back to the low 16 bits. -/
theorem mod_expand2 (v : Nat) :
    v % 65536 = (v % 256) + 256 * ((v / 256) % 256) := by
  have h1 := Nat.div_add_mod v 256
  have h2 := Nat.div_add_mod (v / 256) 256
  omega

/-- Four-byte little-endian reads expand back to the low 32 bits. -/
theorem mod_expand4 (v : Nat) :
    v % 4294967296
      = (v % 256) + 256 * ((v / 256) % 256) + 65536 * ((v / 65536) % 256)
        + 16777216 * ((v / 16777216) % 256) := by
  have h1 := Nat.div_add_mod v 256
  have h2 := Nat.div_add_mod (v / 256) 256
  have h3 := Nat.div_add_mod (v / 65536) 256
  have h4 := Nat.div_add_mod (v / 16777216) 256
  omega

/-- Real segment-header checksum verdict: stored CRC at offset 28 equals the
    CRC32C of the first 28 bytes (host `parse_segment_header`). -/
def segmentHeaderCrcOk (bs : List Nat) : Bool :=
  decide (readU32 bs 28 = crc32c (bs.take 28))

/-- Real record checksum verdict: stored CRC at offset 36 equals the CRC32C
    of the first 36 header bytes, four zero checksum bytes, then the payload
    (host `crc32c_parts(&bytes[..36], &[0;4], payload)`). -/
def recordCrcOk (bs : List Nat) : Bool :=
  decide (readU32 bs 36 = crc32c
    (bs.take 36 ++ [0, 0, 0, 0] ++ bs.drop recordHeaderBytes))

/-- First 28 header bytes, before the checksum. -/
def encodeSegmentBase (h : SegmentHeader) : List Nat :=
  leBytes segmentMagic 4 ++ leBytes segmentVersion 2
    ++ leBytes segmentHeaderBytes 2 ++ leBytes h.serviceName 8
    ++ leBytes h.instanceEpoch 4 ++ leBytes 0 4
    ++ leBytes h.segmentBytes 4

/-- Mirror of `encode_segment_header`: magic, version, header length, identity,
    capacity, then the CRC32C of the preceding 28 bytes. -/
def encodeSegmentHeader (h : SegmentHeader) : List Nat :=
  encodeSegmentBase h ++ leBytes (crc32c (encodeSegmentBase h)) 4

theorem encodeSegmentBase_length (h : SegmentHeader) :
    (encodeSegmentBase h).length = 28 := by
  simp [encodeSegmentBase, leBytes]

theorem encodeSegmentBase_all_lt (h : SegmentHeader) :
    ∀ b ∈ encodeSegmentBase h, b < 256 := by
  unfold encodeSegmentBase
  repeat' apply all_lt_append
  all_goals exact leBytes_all_lt _ _

theorem encodeSegmentHeader_length (h : SegmentHeader) :
    (encodeSegmentHeader h).length = 32 := by
  unfold encodeSegmentHeader
  rw [List.length_append, encodeSegmentBase_length, leBytes_length]

theorem encodeSegmentHeader_take28 (h : SegmentHeader) :
    (encodeSegmentHeader h).take 28 = encodeSegmentBase h := by
  unfold encodeSegmentHeader
  rw [List.take_append_of_le_length (by simp [encodeSegmentBase_length]),
    List.take_of_length_le (by simp [encodeSegmentBase_length])]

theorem encodeSegmentHeader_base_lt (h : SegmentHeader) :
    crc32c (encodeSegmentBase h) < 2 ^ 32 :=
  crc32c_lt _ (encodeSegmentBase_all_lt h)

theorem readU32_encode_0 (h : SegmentHeader) :
    readU32 (encodeSegmentHeader h) 0 = segmentMagic := by
  simp [encodeSegmentHeader, encodeSegmentBase, leBytes, readU32, byteAt,
    List.getD_eq_getElem?_getD, segmentMagic]

theorem readU16_encode_4 (h : SegmentHeader) :
    readU16 (encodeSegmentHeader h) 4 = segmentVersion := by
  simp [encodeSegmentHeader, encodeSegmentBase, leBytes, readU16, byteAt,
    List.getD_eq_getElem?_getD, segmentVersion]

theorem readU16_encode_6 (h : SegmentHeader) :
    readU16 (encodeSegmentHeader h) 6 = segmentHeaderBytes := by
  simp [encodeSegmentHeader, encodeSegmentBase, leBytes, readU16, byteAt,
    List.getD_eq_getElem?_getD, segmentHeaderBytes]

theorem readU64_encode_8 (h : SegmentHeader) :
    readU64 (encodeSegmentHeader h) 8 = h.serviceName % 18446744073709551616 := by
  simp [encodeSegmentHeader, encodeSegmentBase, leBytes, readU64, readU32, byteAt,
    List.getD_eq_getElem?_getD]
  have h1 := Nat.div_add_mod h.serviceName 256
  have h2 := Nat.div_add_mod (h.serviceName / 256) 256
  have h3 := Nat.div_add_mod (h.serviceName / 256 / 256) 256
  have h4 := Nat.div_add_mod (h.serviceName / 256 / 256 / 256) 256
  have h5 := Nat.div_add_mod (h.serviceName / 256 / 256 / 256 / 256) 256
  have h6 := Nat.div_add_mod (h.serviceName / 256 / 256 / 256 / 256 / 256) 256
  have h7 := Nat.div_add_mod (h.serviceName / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h8 := Nat.div_add_mod
    (h.serviceName / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h9 := Nat.div_add_mod
    (h.serviceName / 256 / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  omega

theorem readU32_encode_16 (h : SegmentHeader) :
    readU32 (encodeSegmentHeader h) 16 = h.instanceEpoch % 4294967296 := by
  simp [encodeSegmentHeader, encodeSegmentBase, leBytes, readU32, byteAt,
    List.getD_eq_getElem?_getD]
  have h := mod_expand4 h.instanceEpoch
  omega

theorem readU32_encode_24 (h : SegmentHeader) :
    readU32 (encodeSegmentHeader h) 24 = h.segmentBytes % 4294967296 := by
  simp [encodeSegmentHeader, encodeSegmentBase, leBytes, readU32, byteAt,
    List.getD_eq_getElem?_getD]
  have h := mod_expand4 h.segmentBytes
  omega

theorem readU32_encode_28 (h : SegmentHeader) :
    readU32 (encodeSegmentHeader h) 28 = crc32c (encodeSegmentBase h) := by
  have hlt := encodeSegmentHeader_base_lt h
  have hlen := encodeSegmentBase_length h
  simp [encodeSegmentHeader, leBytes, readU32, byteAt,
    List.getD_eq_getElem?_getD, hlen]
  have h := mod_expand4 (crc32c (encodeSegmentBase h))
  omega

/-- The encoded header carries its own valid checksum. -/
theorem segmentHeaderCrcOk_encode (h : SegmentHeader) :
    segmentHeaderCrcOk ((encodeSegmentHeader h).take segmentHeaderBytes) = true := by
  have htake : (encodeSegmentHeader h).take segmentHeaderBytes =
      encodeSegmentHeader h := by
    have hl := encodeSegmentHeader_length h
    rw [show segmentHeaderBytes = 32 from rfl, ← hl, List.take_length]
  rw [htake]
  unfold segmentHeaderCrcOk
  rw [readU32_encode_28, encodeSegmentHeader_take28, decide_eq_true_eq]

/-- Encoder/parser round trip: a valid header (fields in width, capacity at
    least the header size) parses back to itself under the real CRC. -/
theorem parseHeader_encode (h : SegmentHeader)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) (hmin : segmentHeaderBytes ≤ h.segmentBytes) :
    parseHeader segmentHeaderCrcOk (encodeSegmentHeader h) = .ok h := by
  have hlen := encodeSegmentHeader_length h
  have hm := readU32_encode_0 h
  have hv := readU16_encode_4 h
  have hh := readU16_encode_6 h
  have hc := segmentHeaderCrcOk_encode h
  have hsrv : readU64 (encodeSegmentHeader h) 8 = h.serviceName := by
    rw [readU64_encode_8, Nat.mod_eq_of_lt hs]
  have hep : readU32 (encodeSegmentHeader h) 16 = h.instanceEpoch := by
    rw [readU32_encode_16, Nat.mod_eq_of_lt he]
  have hsb : readU32 (encodeSegmentHeader h) 24 = h.segmentBytes := by
    rw [readU32_encode_24, Nat.mod_eq_of_lt hb]
  have hfloor : ¬ readU32 (encodeSegmentHeader h) 24 < segmentHeaderBytes := by
    rw [hsb]
    exact Nat.not_lt.mpr hmin
  unfold parseHeader
  rw [ite_eq_right (by rw [hlen]; simp [segmentHeaderBytes]),
      ite_eq_right (by rw [hm]; simp [segmentMagic]),
      ite_eq_right (by rw [hv]; simp [segmentVersion]),
      ite_eq_right (by rw [hh]; simp [segmentHeaderBytes]),
      ite_eq_left hc,
      ite_eq_right hfloor,
      hsrv, hep, hsb]



/-- Nat `==` reduces to `decide`; using this instead of `BEq` lemmas keeps
    the Boolean proofs free of the `ReflBEq` instance, which pulls in
    `Classical.choice`. -/
theorem nat_eq_beq (a b : Nat) : (a == b) = decide (a = b) := rfl

/-- Nat `!=` reduces to `decide` of the negated equality. -/
theorem nat_ne_beq (a b : Nat) : (a != b) = decide (¬ a = b) := rfl

inductive RecPayload
  | instance (previousEpoch nextSeq : Nat)
  | admit (cookie reqSeq op flags16 argHash : Nat)
  | effect (cookie reqSeq effectHash : Nat) (data : List Nat)
  | result (cookie reqSeq status resultHash : Nat) (data : List Nat)
  | ack (cookie nextSeq : Nat)
  deriving Repr, DecidableEq

def kindByte : RecPayload → Nat
  | .instance .. => 1
  | .admit .. => 2
  | .effect .. => 3
  | .result .. => 4
  | .ack .. => 5

def payloadLen : RecPayload → Nat
  | .instance .. => 12
  | .admit .. => 16
  | .effect _ _ _ data => 16 + data.length
  | .result _ _ _ _ data => 20 + data.length
  | .ack .. => 8

def clientCookie : RecPayload → Nat
  | .instance .. => 0
  | .admit cookie .. => cookie
  | .effect cookie .. => cookie
  | .result cookie .. => cookie
  | .ack cookie .. => cookie

def dataOf : RecPayload → List Nat
  | .effect _ _ _ data => data
  | .result _ _ _ _ data => data
  | _ => []

def bodyBytes : RecPayload → List Nat
  | .instance previousEpoch nextSeq =>
      leBytes previousEpoch 4 ++ leBytes nextSeq 8
  | .admit _ reqSeq op flags16 argHash =>
      leBytes reqSeq 8 ++ (leBytes op 2 ++ (leBytes flags16 2 ++ leBytes argHash 4))
  | .effect _ reqSeq effectHash data =>
      leBytes reqSeq 8 ++ (leBytes data.length 4 ++ (leBytes effectHash 4 ++ data))
  | .result _ reqSeq status resultHash data =>
      leBytes reqSeq 8 ++ (leBytes status 4 ++ (leBytes resultHash 4 ++
        (leBytes data.length 4 ++ data)))
  | .ack _ nextSeq => leBytes nextSeq 8

def encodeRecordHeader (seq epoch flags kind plen cookie : Nat) : List Nat :=
  leBytes recordMagic 4 ++ leBytes walVersion 2 ++ [kind, flags]
    ++ leBytes plen 4 ++ leBytes seq 8 ++ leBytes epoch 4
    ++ leBytes 0 4 ++ leBytes cookie 8

def encodeRecord (seq epoch flags : Nat) (p : RecPayload) : List Nat :=
  encodeRecordHeader seq epoch flags (kindByte p) (payloadLen p) (clientCookie p)
    ++ (leBytes (crc32c (encodeRecordHeader seq epoch flags (kindByte p)
          (payloadLen p) (clientCookie p) ++ [0, 0, 0, 0] ++ bodyBytes p)) 4
        ++ bodyBytes p)

theorem encodeHeader_length (seq epoch flags kind plen cookie : Nat) :
    (encodeRecordHeader seq epoch flags kind plen cookie).length = 36 := by
  simp [encodeRecordHeader, leBytes]

theorem encode_length (seq epoch flags : Nat) (p : RecPayload) :
    (encodeRecord seq epoch flags p).length = 40 + payloadLen p := by
  cases p <;>
    simp [encodeRecord, encodeRecordHeader, bodyBytes, payloadLen, leBytes] <;>
    omega

theorem encodeHeader_all_lt (seq epoch flags kind plen cookie : Nat)
    (hk : kind < 256) (hf : flags < 256) :
    ∀ b ∈ encodeRecordHeader seq epoch flags kind plen cookie, b < 256 := by
  unfold encodeRecordHeader
  repeat' apply all_lt_append
  all_goals
    first
    | exact leBytes_all_lt _ _
    | (intro x hx
       simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
       rcases hx with rfl | rfl
       · exact hk
       · exact hf)

theorem bodyBytes_all_lt (p : RecPayload)
    (hd : ∀ b ∈ dataOf p, b < 256) : ∀ b ∈ bodyBytes p, b < 256 := by
  match p with
  | .instance previousEpoch nextSeq =>
      unfold bodyBytes
      repeat' apply all_lt_append
      all_goals exact leBytes_all_lt _ _
  | .admit cookie reqSeq op flags16 argHash =>
      unfold bodyBytes
      repeat' apply all_lt_append
      all_goals exact leBytes_all_lt _ _
  | .effect cookie reqSeq effectHash data =>
      unfold bodyBytes
      repeat' apply all_lt_append
      all_goals first
        | exact leBytes_all_lt _ _
        | exact hd
  | .result cookie reqSeq status resultHash data =>
      unfold bodyBytes
      repeat' apply all_lt_append
      all_goals first
        | exact leBytes_all_lt _ _
        | exact hd
  | .ack cookie nextSeq =>
      unfold bodyBytes
      repeat' apply all_lt_append
      all_goals exact leBytes_all_lt _ _

theorem zeros_all_lt : ∀ b ∈ ([0, 0, 0, 0] : List Nat), b < 256 := by
  intro b hb
  simp at hb
  omega

theorem encode_crc_lt (seq epoch flags : Nat) (p : RecPayload)
    (hk : kindByte p < 256) (hf : flags < 256)
    (hd : ∀ b ∈ dataOf p, b < 256) :
    crc32c (encodeRecordHeader seq epoch flags (kindByte p) (payloadLen p)
      (clientCookie p) ++ [0, 0, 0, 0] ++ bodyBytes p) < 2 ^ 32 := by
  apply crc32c_lt
  exact all_lt_append
    (all_lt_append (encodeHeader_all_lt _ _ _ _ _ _ hk hf) zeros_all_lt)
    (bodyBytes_all_lt p hd)

theorem byteAt_append_left (a b : List Nat) (i : Nat) (hi : i < a.length) :
    byteAt (a ++ b) i = byteAt a i := by
  simp [byteAt, List.getD_eq_getElem?_getD, List.getElem?_append, hi]

theorem byteAt_append_right (a b : List Nat) (i : Nat) (h : a.length ≤ i) :
    byteAt (a ++ b) i = byteAt b (i - a.length) := by
  simp [byteAt, List.getD_eq_getElem?_getD, List.getElem?_append, Nat.not_lt.mpr h]

theorem readU16_append_left (a b : List Nat) (i : Nat) (h : i + 2 ≤ a.length) :
    readU16 (a ++ b) i = readU16 a i := by
  unfold readU16
  rw [byteAt_append_left _ _ i (by omega),
    byteAt_append_left _ _ (i + 1) (by omega)]

theorem readU32_append_left (a b : List Nat) (i : Nat) (h : i + 4 ≤ a.length) :
    readU32 (a ++ b) i = readU32 a i := by
  unfold readU32
  rw [byteAt_append_left _ _ i (by omega),
    byteAt_append_left _ _ (i + 1) (by omega),
    byteAt_append_left _ _ (i + 2) (by omega),
    byteAt_append_left _ _ (i + 3) (by omega)]

theorem readU64_append_left (a b : List Nat) (i : Nat) (h : i + 8 ≤ a.length) :
    readU64 (a ++ b) i = readU64 a i := by
  unfold readU64
  rw [readU32_append_left _ _ i (by omega),
    readU32_append_left _ _ (i + 4) (by omega)]

theorem readU16_append_right (a b : List Nat) (i : Nat) (h : a.length ≤ i) :
    readU16 (a ++ b) i = readU16 b (i - a.length) := by
  unfold readU16
  rw [byteAt_append_right _ _ i h, byteAt_append_right _ _ (i + 1) (by omega)]
  have hidx : i + 1 - a.length = i - a.length + 1 := by omega
  rw [hidx]

theorem readU32_append_right (a b : List Nat) (i : Nat) (h : a.length ≤ i) :
    readU32 (a ++ b) i = readU32 b (i - a.length) := by
  unfold readU32
  rw [byteAt_append_right _ _ i h, byteAt_append_right _ _ (i + 1) (by omega),
    byteAt_append_right _ _ (i + 2) (by omega),
    byteAt_append_right _ _ (i + 3) (by omega)]
  have h1 : i + 1 - a.length = i - a.length + 1 := by omega
  have h2 : i + 2 - a.length = i - a.length + 2 := by omega
  have h3 : i + 3 - a.length = i - a.length + 3 := by omega
  rw [h1, h2, h3]

theorem readU64_append_right (a b : List Nat) (i : Nat) (h : a.length ≤ i) :
    readU64 (a ++ b) i = readU64 b (i - a.length) := by
  unfold readU64
  rw [readU32_append_right _ _ i h, readU32_append_right _ _ (i + 4) (by omega)]
  have hidx : i + 4 - a.length = i - a.length + 4 := by omega
  rw [hidx]

theorem byteAt_leBytes (v len i : Nat) (hi : i < len) :
    byteAt (leBytes v len) i = (v / 256 ^ i) % 256 := by
  simp [byteAt, leBytes, List.getD_eq_getElem?_getD, List.getElem?_map,
    List.getElem?_range hi]

theorem readU32_leBytes4 (v : Nat) (rest : List Nat) :
    readU32 (leBytes v 4 ++ rest) 0 = v % 4294967296 := by
  unfold readU32
  rw [byteAt_append_left _ _ 0 (by simp [leBytes]),
      byteAt_append_left _ _ 1 (by simp [leBytes]),
      byteAt_append_left _ _ 2 (by simp [leBytes]),
      byteAt_append_left _ _ 3 (by simp [leBytes]),
      byteAt_leBytes _ _ 0 (by decide), byteAt_leBytes _ _ 1 (by decide),
      byteAt_leBytes _ _ 2 (by decide), byteAt_leBytes _ _ 3 (by decide)]
  simp only [Nat.reducePow]
  rw [Nat.div_one, mod_expand4]

-- header read-backs

theorem readU32_hdr_0 (seq epoch flags kind plen cookie : Nat) :
    readU32 (encodeRecordHeader seq epoch flags kind plen cookie) 0 = recordMagic := by
  simp [encodeRecordHeader, leBytes, readU32, byteAt,
    List.getD_eq_getElem?_getD, recordMagic]

theorem readU16_hdr_4 (seq epoch flags kind plen cookie : Nat) :
    readU16 (encodeRecordHeader seq epoch flags kind plen cookie) 4 = walVersion := by
  simp [encodeRecordHeader, leBytes, readU16, byteAt,
    List.getD_eq_getElem?_getD, walVersion]

theorem byteAt_hdr_6 (seq epoch flags kind plen cookie : Nat) :
    byteAt (encodeRecordHeader seq epoch flags kind plen cookie) 6 = kind := by
  simp [byteAt, encodeRecordHeader, leBytes, List.getD_eq_getElem?_getD]

theorem byteAt_hdr_7 (seq epoch flags kind plen cookie : Nat) :
    byteAt (encodeRecordHeader seq epoch flags kind plen cookie) 7 = flags := by
  simp [byteAt, encodeRecordHeader, leBytes, List.getD_eq_getElem?_getD]

theorem readU32_hdr_8 (seq epoch flags kind plen cookie : Nat) :
    readU32 (encodeRecordHeader seq epoch flags kind plen cookie) 8
      = plen % 4294967296 := by
  simp [encodeRecordHeader, leBytes, readU32, byteAt,
    List.getD_eq_getElem?_getD]
  have h := mod_expand4 plen
  omega

theorem readU64_hdr_12 (seq epoch flags kind plen cookie : Nat) :
    readU64 (encodeRecordHeader seq epoch flags kind plen cookie) 12
      = seq % 18446744073709551616 := by
  simp [encodeRecordHeader, leBytes, readU64, readU32, byteAt,
    List.getD_eq_getElem?_getD]
  have h1 := Nat.div_add_mod seq 256
  have h2 := Nat.div_add_mod (seq / 256) 256
  have h3 := Nat.div_add_mod (seq / 256 / 256) 256
  have h4 := Nat.div_add_mod (seq / 256 / 256 / 256) 256
  have h5 := Nat.div_add_mod (seq / 256 / 256 / 256 / 256) 256
  have h6 := Nat.div_add_mod (seq / 256 / 256 / 256 / 256 / 256) 256
  have h7 := Nat.div_add_mod (seq / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h8 := Nat.div_add_mod (seq / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h9 := Nat.div_add_mod
    (seq / 256 / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  omega

theorem readU32_hdr_20 (seq epoch flags kind plen cookie : Nat) :
    readU32 (encodeRecordHeader seq epoch flags kind plen cookie) 20
      = epoch % 4294967296 := by
  simp [encodeRecordHeader, leBytes, readU32, byteAt,
    List.getD_eq_getElem?_getD]
  have h := mod_expand4 epoch
  omega

theorem readU64_hdr_28 (seq epoch flags kind plen cookie : Nat) :
    readU64 (encodeRecordHeader seq epoch flags kind plen cookie) 28
      = cookie % 18446744073709551616 := by
  simp [encodeRecordHeader, leBytes, readU64, readU32, byteAt,
    List.getD_eq_getElem?_getD]
  have h1 := Nat.div_add_mod cookie 256
  have h2 := Nat.div_add_mod (cookie / 256) 256
  have h3 := Nat.div_add_mod (cookie / 256 / 256) 256
  have h4 := Nat.div_add_mod (cookie / 256 / 256 / 256) 256
  have h5 := Nat.div_add_mod (cookie / 256 / 256 / 256 / 256) 256
  have h6 := Nat.div_add_mod (cookie / 256 / 256 / 256 / 256 / 256) 256
  have h7 := Nat.div_add_mod (cookie / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h8 := Nat.div_add_mod (cookie / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h9 := Nat.div_add_mod
    (cookie / 256 / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  omega

-- encoded-record read-backs

theorem readU32_enc_0 (seq epoch flags : Nat) (p : RecPayload) :
    readU32 (encodeRecord seq epoch flags p) 0 = recordMagic := by
  unfold encodeRecord
  rw [readU32_append_left _ _ 0 (by rw [encodeHeader_length]; omega)]
  exact readU32_hdr_0 _ _ _ _ _ _

theorem readU16_enc_4 (seq epoch flags : Nat) (p : RecPayload) :
    readU16 (encodeRecord seq epoch flags p) 4 = walVersion := by
  unfold encodeRecord
  rw [readU16_append_left _ _ 4 (by rw [encodeHeader_length]; omega)]
  exact readU16_hdr_4 _ _ _ _ _ _

theorem byteAt_enc_6 (seq epoch flags : Nat) (p : RecPayload) :
    byteAt (encodeRecord seq epoch flags p) 6 = kindByte p := by
  unfold encodeRecord
  rw [byteAt_append_left _ _ 6 (by rw [encodeHeader_length]; omega)]
  exact byteAt_hdr_6 _ _ _ _ _ _

theorem byteAt_enc_7 (seq epoch flags : Nat) (p : RecPayload) :
    byteAt (encodeRecord seq epoch flags p) 7 = flags := by
  unfold encodeRecord
  rw [byteAt_append_left _ _ 7 (by rw [encodeHeader_length]; omega)]
  exact byteAt_hdr_7 _ _ _ _ _ _

theorem readU32_enc_8 (seq epoch flags : Nat) (p : RecPayload) :
    readU32 (encodeRecord seq epoch flags p) 8 = payloadLen p % 4294967296 := by
  unfold encodeRecord
  rw [readU32_append_left _ _ 8 (by rw [encodeHeader_length]; omega)]
  exact readU32_hdr_8 _ _ _ _ _ _

theorem readU64_enc_12 (seq epoch flags : Nat) (p : RecPayload) :
    readU64 (encodeRecord seq epoch flags p) 12 = seq % 18446744073709551616 := by
  unfold encodeRecord
  rw [readU64_append_left _ _ 12 (by rw [encodeHeader_length]; omega)]
  exact readU64_hdr_12 _ _ _ _ _ _

theorem readU32_enc_20 (seq epoch flags : Nat) (p : RecPayload) :
    readU32 (encodeRecord seq epoch flags p) 20 = epoch % 4294967296 := by
  unfold encodeRecord
  rw [readU32_append_left _ _ 20 (by rw [encodeHeader_length]; omega)]
  exact readU32_hdr_20 _ _ _ _ _ _

theorem readU64_enc_28 (seq epoch flags : Nat) (p : RecPayload) :
    readU64 (encodeRecord seq epoch flags p) 28
      = clientCookie p % 18446744073709551616 := by
  unfold encodeRecord
  rw [readU64_append_left _ _ 28 (by rw [encodeHeader_length]; omega)]
  exact readU64_hdr_28 _ _ _ _ _ _

theorem readU32_enc_36 (seq epoch flags : Nat) (p : RecPayload) :
    readU32 (encodeRecord seq epoch flags p) 36
      = crc32c (encodeRecordHeader seq epoch flags (kindByte p) (payloadLen p)
          (clientCookie p) ++ [0, 0, 0, 0] ++ bodyBytes p) % 4294967296 := by
  unfold encodeRecord
  rw [readU32_append_right _ _ 36 (by rw [encodeHeader_length]; omega)]
  rw [encodeHeader_length, Nat.sub_self]
  rw [readU32_leBytes4]

theorem encode_take36 (seq epoch flags : Nat) (p : RecPayload) :
    (encodeRecord seq epoch flags p).take 36
      = encodeRecordHeader seq epoch flags (kindByte p) (payloadLen p)
          (clientCookie p) := by
  unfold encodeRecord
  rw [List.take_append_of_le_length (by rw [encodeHeader_length]; omega)]
  exact List.take_of_length_le (by rw [encodeHeader_length]; omega)

theorem encode_drop40 (seq epoch flags : Nat) (p : RecPayload) :
    (encodeRecord seq epoch flags p).drop 40 = bodyBytes p := by
  unfold encodeRecord
  change (encodeRecordHeader seq epoch flags (kindByte p) (payloadLen p)
      (clientCookie p) ++
      (leBytes (crc32c (encodeRecordHeader seq epoch flags (kindByte p)
          (payloadLen p) (clientCookie p) ++ [0, 0, 0, 0] ++ bodyBytes p)) 4
        ++ bodyBytes p)).drop (36 + 4) = bodyBytes p
  rw [← List.drop_drop]
  rw [List.drop_append_of_le_length (by rw [encodeHeader_length]; omega)]
  rw [List.drop_eq_nil_of_le
    (as := encodeRecordHeader seq epoch flags (kindByte p) (payloadLen p)
      (clientCookie p)) (i := 36) (by rw [encodeHeader_length]; omega)]
  simp only [List.nil_append]
  rw [List.drop_append_of_le_length
    (l₁ := leBytes (crc32c (encodeRecordHeader seq epoch flags (kindByte p)
        (payloadLen p) (clientCookie p) ++ [0, 0, 0, 0] ++ bodyBytes p)) 4)
    (i := 4) (by rw [leBytes_length]; omega)]
  rw [List.drop_eq_nil_of_le
    (as := leBytes (crc32c (encodeRecordHeader seq epoch flags (kindByte p)
        (payloadLen p) (clientCookie p) ++ [0, 0, 0, 0] ++ bodyBytes p)) 4)
    (i := 4) (by rw [leBytes_length]; omega)]
  simp

theorem kindByte_ge_one (p : RecPayload) : 1 ≤ kindByte p := by
  cases p <;> simp [kindByte]

theorem kindByte_le_five (p : RecPayload) : kindByte p ≤ 5 := by
  cases p <;> simp [kindByte]

theorem kindByte_lt (p : RecPayload) : kindByte p < 256 := by
  cases p <;> simp [kindByte]

theorem recordCrcOk_encode (seq epoch flags : Nat) (p : RecPayload)
    (hk : kindByte p < 256) (hf : flags < 256)
    (hd : ∀ b ∈ dataOf p, b < 256) :
    recordCrcOk (encodeRecord seq epoch flags p) = true := by
  unfold recordCrcOk recordHeaderBytes
  rw [readU32_enc_36, encode_take36, encode_drop40]
  have hlt := encode_crc_lt seq epoch flags p hk hf hd
  rw [Nat.mod_eq_of_lt hlt, decide_eq_true_eq]

theorem headerValid_encode (seq epoch flags : Nat) (p : RecPayload)
    (hflags : flags ≤ 1) (hpl32 : payloadLen p < 2 ^ 32)
    (hmax : payloadLen p ≤ maxPayloadBytes) :
    headerValid (encodeRecord seq epoch flags p) = true := by
  have hlen : recordHeaderBytes ≤ (encodeRecord seq epoch flags p).length := by
    unfold recordHeaderBytes
    rw [encode_length]
    omega
  have hm := readU32_enc_0 seq epoch flags p
  have hv := readU16_enc_4 seq epoch flags p
  have hk6 := byteAt_enc_6 seq epoch flags p
  have hk7 := byteAt_enc_7 seq epoch flags p
  have hk1 : 1 ≤ byteAt (encodeRecord seq epoch flags p) 6 := by
    rw [hk6]
    exact kindByte_ge_one p
  have hk5 : byteAt (encodeRecord seq epoch flags p) 6 ≤ 5 := by
    rw [hk6]
    exact kindByte_le_five p
  have hfl : byteAt (encodeRecord seq epoch flags p) 7 ≤ 1 := by
    rw [hk7]
    exact hflags
  have hpl : readU32 (encodeRecord seq epoch flags p) 8 ≤ maxPayloadBytes := by
    rw [readU32_enc_8, Nat.mod_eq_of_lt hpl32]
    exact hmax
  have c1 : decide (recordHeaderBytes
      ≤ (encodeRecord seq epoch flags p).length) = true := by
    rw [decide_eq_true_eq]
    exact hlen
  have c2 : (readU32 (encodeRecord seq epoch flags p) 0 == recordMagic) = true := by
    rw [nat_eq_beq, decide_eq_true_eq]
    exact hm
  have c3 : (readU16 (encodeRecord seq epoch flags p) 4 == walVersion) = true := by
    rw [nat_eq_beq, decide_eq_true_eq]
    exact hv
  have c4 : decide (1 ≤ byteAt (encodeRecord seq epoch flags p) 6) = true := by
    rw [decide_eq_true_eq]
    exact hk1
  have c5 : decide (byteAt (encodeRecord seq epoch flags p) 6 ≤ 5) = true := by
    rw [decide_eq_true_eq]
    exact hk5
  have c6 : decide (byteAt (encodeRecord seq epoch flags p) 7 ≤ 1) = true := by
    rw [decide_eq_true_eq]
    exact hfl
  have c7 : decide (readU32 (encodeRecord seq epoch flags p) 8
      ≤ maxPayloadBytes) = true := by
    rw [decide_eq_true_eq]
    exact hpl
  unfold headerValid
  rw [c1, c2, c3, c4, c5, c6, c7]
  decide

theorem shapeValid_instance (seq epoch flags previousEpoch nextSeq : Nat) :
    shapeValid (encodeRecord seq epoch flags (.instance previousEpoch nextSeq))
      = true := by
  unfold shapeValid
  dsimp only
  have hk := byteAt_enc_6 seq epoch flags (.instance previousEpoch nextSeq)
  have hp := readU32_enc_8 seq epoch flags (.instance previousEpoch nextSeq)
  have hc := readU64_enc_28 seq epoch flags (.instance previousEpoch nextSeq)
  rw [hk, hp, hc]
  unfold payloadLen kindByte clientCookie
  rfl

theorem shapeValid_admit (seq epoch flags cookie reqSeq op flags16 argHash : Nat) :
    shapeValid (encodeRecord seq epoch flags (.admit cookie reqSeq op flags16 argHash))
      = true := by
  unfold shapeValid
  dsimp only
  have hk := byteAt_enc_6 seq epoch flags (.admit cookie reqSeq op flags16 argHash)
  have hp := readU32_enc_8 seq epoch flags (.admit cookie reqSeq op flags16 argHash)
  rw [hk, hp]
  unfold payloadLen kindByte
  rfl

theorem shapeValid_effect (seq epoch flags cookie reqSeq effectHash : Nat)
    (data : List Nat) (hlen : data.length ≤ maxDataBytes) :
    shapeValid (encodeRecord seq epoch flags (.effect cookie reqSeq effectHash data))
      = true := by
  unfold shapeValid
  dsimp only
  have hk := byteAt_enc_6 seq epoch flags (.effect cookie reqSeq effectHash data)
  have hp := readU32_enc_8 seq epoch flags (.effect cookie reqSeq effectHash data)
  have hlen4096 : data.length ≤ 4096 := by simpa [maxDataBytes] using hlen
  have hlen32 : data.length < 2 ^ 32 := by omega
  have hpl32 : 16 + data.length < 2 ^ 32 := by omega
  have hb : readU32 ((encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data)).drop recordHeaderBytes) 8
      = data.length := by
    unfold recordHeaderBytes
    rw [encode_drop40]
    unfold bodyBytes
    rw [readU32_append_right _ _ 8 (by rw [leBytes_length]; omega)]
    rw [leBytes_length, Nat.sub_self]
    rw [readU32_leBytes4, Nat.mod_eq_of_lt hlen32]
  have hp' : readU32 (encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data)) 8 = 16 + data.length := by
    rw [hp, payloadLen, Nat.mod_eq_of_lt hpl32]
  rw [hk, hp', hb]
  unfold kindByte
  have c1 : decide (16 ≤ 16 + data.length) = true := by
    rw [decide_eq_true_eq]
    omega
  have c2 : decide (data.length ≤ maxDataBytes) = true := by
    rw [decide_eq_true_eq]
    exact hlen
  have c3 : decide (16 + data.length = 16 + data.length) = true := by
    rw [decide_eq_true_eq]
  rw [c1, c2, c3]
  rfl

theorem shapeValid_result (seq epoch flags cookie reqSeq status resultHash : Nat)
    (data : List Nat) (hlen : data.length ≤ maxDataBytes) :
    shapeValid (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data)) = true := by
  unfold shapeValid
  dsimp only
  have hk := byteAt_enc_6 seq epoch flags
    (.result cookie reqSeq status resultHash data)
  have hp := readU32_enc_8 seq epoch flags
    (.result cookie reqSeq status resultHash data)
  have hlen4096 : data.length ≤ 4096 := by simpa [maxDataBytes] using hlen
  have hlen32 : data.length < 2 ^ 32 := by omega
  have hpl32 : 20 + data.length < 2 ^ 32 := by omega
  have hb : readU32 ((encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data)).drop recordHeaderBytes) 16
      = data.length := by
    unfold recordHeaderBytes
    rw [encode_drop40]
    unfold bodyBytes
    rw [readU32_append_right _ _ 16 (by rw [leBytes_length]; omega)]
    rw [leBytes_length]
    rw [readU32_append_right _ _ 8 (by rw [leBytes_length]; omega)]
    rw [leBytes_length]
    rw [readU32_append_right _ _ 4 (by rw [leBytes_length]; omega)]
    rw [leBytes_length, Nat.sub_self]
    rw [readU32_leBytes4, Nat.mod_eq_of_lt hlen32]
  have hp' : readU32 (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data)) 8
      = 20 + data.length := by
    rw [hp, payloadLen, Nat.mod_eq_of_lt hpl32]
  rw [hk, hp', hb]
  unfold kindByte
  have c1 : decide (20 ≤ 20 + data.length) = true := by
    rw [decide_eq_true_eq]
    omega
  have c2 : decide (data.length ≤ maxDataBytes) = true := by
    rw [decide_eq_true_eq]
    exact hlen
  have c3 : decide (20 + data.length = 20 + data.length) = true := by
    rw [decide_eq_true_eq]
  rw [c1, c2, c3]
  rfl

theorem shapeValid_ack (seq epoch flags cookie nextSeq : Nat)
    (hc : cookie < 18446744073709551616) (hcn : cookie ≠ 0)
    (hn : nextSeq < 18446744073709551616) (hnn : nextSeq ≠ 0) :
    shapeValid (encodeRecord seq epoch flags (.ack cookie nextSeq)) = true := by
  unfold shapeValid
  dsimp only
  have hk := byteAt_enc_6 seq epoch flags (.ack cookie nextSeq)
  have hp := readU32_enc_8 seq epoch flags (.ack cookie nextSeq)
  have hc28 := readU64_enc_28 seq epoch flags (.ack cookie nextSeq)
  have hb : readU64 ((encodeRecord seq epoch flags
        (.ack cookie nextSeq)).drop recordHeaderBytes) 0
      = nextSeq % 18446744073709551616 := by
    unfold recordHeaderBytes
    rw [encode_drop40]
    unfold bodyBytes
    simp [leBytes, readU64, readU32, byteAt, List.getD_eq_getElem?_getD]
    have h1 := Nat.div_add_mod nextSeq 256
    have h2 := Nat.div_add_mod (nextSeq / 256) 256
    have h3 := Nat.div_add_mod (nextSeq / 256 / 256) 256
    have h4 := Nat.div_add_mod (nextSeq / 256 / 256 / 256) 256
    have h5 := Nat.div_add_mod (nextSeq / 256 / 256 / 256 / 256) 256
    have h6 := Nat.div_add_mod (nextSeq / 256 / 256 / 256 / 256 / 256) 256
    have h7 := Nat.div_add_mod (nextSeq / 256 / 256 / 256 / 256 / 256 / 256) 256
    have h8 := Nat.div_add_mod
      (nextSeq / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
    have h9 := Nat.div_add_mod
      (nextSeq / 256 / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
    omega
  have hc' : readU64 (encodeRecord seq epoch flags (.ack cookie nextSeq)) 28 = cookie := by
    rw [hc28, show clientCookie (.ack cookie nextSeq) = cookie from rfl,
      Nat.mod_eq_of_lt hc]
  have hb' : readU64 ((encodeRecord seq epoch flags
        (.ack cookie nextSeq)).drop recordHeaderBytes) 0 = nextSeq := by
    rw [hb, Nat.mod_eq_of_lt hn]
  rw [hk, hp, hc', hb']
  unfold payloadLen kindByte
  have ck : (cookie != 0) = true := by
    rw [nat_ne_beq, decide_eq_true_eq]
    exact hcn
  have cn : (nextSeq != 0) = true := by
    rw [nat_ne_beq, decide_eq_true_eq]
    exact hnn
  rw [ck, cn]
  rfl

theorem parseRecord_encode (seq epoch flags : Nat) (p : RecPayload)
    (hflags : flags ≤ 1) (hpl32 : payloadLen p < 2 ^ 32)
    (hmax : payloadLen p ≤ maxPayloadBytes)
    (hk : kindByte p < 256) (hd : ∀ b ∈ dataOf p, b < 256)
    (hseq : seq < 2 ^ 64)
    (hshape : shapeValid (encodeRecord seq epoch flags p) = true) :
    parseRecord recordCrcOk (encodeRecord seq epoch flags p)
      = .ok (40 + payloadLen p) seq := by
  have hlen := encode_length seq epoch flags p
  have hhv := headerValid_encode seq epoch flags p hflags hpl32 hmax
  have hcrc := recordCrcOk_encode seq epoch flags p hk (by omega) hd
  have hr8 : readU32 (encodeRecord seq epoch flags p) 8 = payloadLen p := by
    rw [readU32_enc_8, Nat.mod_eq_of_lt hpl32]
  have hseqread : readU64 (encodeRecord seq epoch flags p) 12 = seq := by
    rw [readU64_enc_12, Nat.mod_eq_of_lt hseq]
  have htake : (encodeRecord seq epoch flags p).take
        (recordHeaderBytes + readU32 (encodeRecord seq epoch flags p) 8)
      = encodeRecord seq epoch flags p := by
    unfold recordHeaderBytes
    rw [hr8, ← hlen, List.take_length]
  unfold parseRecord
  rw [ite_eq_left hhv]
  rw [ite_eq_right (by unfold recordHeaderBytes; rw [hlen, hr8]; omega)]
  rw [htake]
  rw [ite_eq_left hcrc]
  rw [ite_eq_left hshape]
  rw [hr8, hseqread]
  unfold recordHeaderBytes
  rfl

theorem parseRecord_encode_instance (seq epoch flags previousEpoch nextSeq : Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) :
    parseRecord recordCrcOk
        (encodeRecord seq epoch flags (.instance previousEpoch nextSeq))
      = .ok (40 + 12) seq :=
  parseRecord_encode seq epoch flags (.instance previousEpoch nextSeq) hflags
    (by simp [payloadLen])
    (by simp [payloadLen, maxPayloadBytes]) (kindByte_lt _)
    (by intro b hb; simp [dataOf] at hb) hseq
    (shapeValid_instance seq epoch flags previousEpoch nextSeq)

theorem parseRecord_encode_admit (seq epoch flags cookie reqSeq op flags16 argHash : Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) :
    parseRecord recordCrcOk
        (encodeRecord seq epoch flags (.admit cookie reqSeq op flags16 argHash))
      = .ok (40 + 16) seq :=
  parseRecord_encode seq epoch flags (.admit cookie reqSeq op flags16 argHash) hflags
    (by simp [payloadLen])
    (by simp [payloadLen, maxPayloadBytes]) (kindByte_lt _)
    (by intro b hb; simp [dataOf] at hb) hseq
    (shapeValid_admit seq epoch flags cookie reqSeq op flags16 argHash)

theorem parseRecord_encode_effect (seq epoch flags cookie reqSeq effectHash : Nat)
    (data : List Nat) (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64)
    (hlen : data.length ≤ maxDataBytes) (hd : ∀ b ∈ data, b < 256) :
    parseRecord recordCrcOk
        (encodeRecord seq epoch flags (.effect cookie reqSeq effectHash data))
      = .ok (40 + (16 + data.length)) seq :=
  parseRecord_encode seq epoch flags (.effect cookie reqSeq effectHash data) hflags
    (by have h := hlen; simp [payloadLen, maxDataBytes] at h ⊢; omega)
    (by have h := hlen; simp [payloadLen, maxDataBytes, maxPayloadBytes] at h ⊢; omega)
    (kindByte_lt _) (by simpa [dataOf] using hd) hseq
    (shapeValid_effect seq epoch flags cookie reqSeq effectHash data hlen)

theorem parseRecord_encode_result (seq epoch flags cookie reqSeq status resultHash : Nat)
    (data : List Nat) (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64)
    (hlen : data.length ≤ maxDataBytes) (hd : ∀ b ∈ data, b < 256) :
    parseRecord recordCrcOk
        (encodeRecord seq epoch flags (.result cookie reqSeq status resultHash data))
      = .ok (40 + (20 + data.length)) seq :=
  parseRecord_encode seq epoch flags
    (.result cookie reqSeq status resultHash data) hflags
    (by have h := hlen; simp [payloadLen, maxDataBytes] at h ⊢; omega)
    (by have h := hlen; simp [payloadLen, maxDataBytes, maxPayloadBytes] at h ⊢; omega)
    (kindByte_lt _) (by simpa [dataOf] using hd) hseq
    (shapeValid_result seq epoch flags cookie reqSeq status resultHash data hlen)

theorem parseRecord_encode_ack (seq epoch flags cookie nextSeq : Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64)
    (hc : cookie < 2 ^ 64) (hcn : cookie ≠ 0)
    (hn : nextSeq < 2 ^ 64) (hnn : nextSeq ≠ 0) :
    parseRecord recordCrcOk (encodeRecord seq epoch flags (.ack cookie nextSeq))
      = .ok (40 + 8) seq :=
  parseRecord_encode seq epoch flags (.ack cookie nextSeq) hflags
    (by simp [payloadLen])
    (by simp [payloadLen, maxPayloadBytes]) (kindByte_lt _)
    (by intro b hb; simp [dataOf] at hb) hseq
    (shapeValid_ack seq epoch flags cookie nextSeq hc hcn hn hnn)



structure WriterState where
  bytes : List Nat
  used : Nat
  nextSeq : Nat
  deriving Repr, DecidableEq

inductive AppendError
  | tooLarge
  | full
  | badHeader
  deriving Repr, DecidableEq

inductive AppendOut
  | ok (seq : Nat) (state : WriterState)
  | err (error : AppendError) (state : WriterState)
  deriving Repr, DecidableEq

def writeRecord (bytes rec : List Nat) (start : Nat) : List Nat :=
  bytes.take start ++ (rec ++ bytes.drop (start + rec.length))

def payloadError (flags : Nat) (p : RecPayload) : Option AppendError :=
  if 1 < flags then some .badHeader
  else
    match p with
    | .effect _ _ _ data =>
        if maxDataBytes < data.length then some .tooLarge else none
    | .result _ _ _ _ data =>
        if maxDataBytes < data.length then some .tooLarge else none
    | .ack cookie nextSeq =>
        if cookie = 0 ∨ nextSeq = 0 then some .badHeader else none
    | _ => none

def appendModel (st : WriterState) (epoch flags : Nat) (p : RecPayload) : AppendOut :=
  if maxPayloadBytes < payloadLen p then .err .tooLarge st
  else if st.bytes.length < st.used + (40 + payloadLen p) then .err .full st
  else
    match payloadError flags p with
    | some e => .err e st
    | none =>
        if st.nextSeq < u64Max then
          .ok st.nextSeq
            { bytes := writeRecord st.bytes
                (encodeRecord st.nextSeq epoch flags p) st.used
              used := st.used + (40 + payloadLen p)
              nextSeq := st.nextSeq + 1 }
        else
          .err .badHeader
            { bytes := writeRecord st.bytes
                (encodeRecord st.nextSeq epoch flags p) st.used
              used := st.used + (40 + payloadLen p)
              nextSeq := st.nextSeq }

theorem take_length_eq (bytes : List Nat) (start : Nat) (h : start ≤ bytes.length) :
    (bytes.take start).length = start := by
  rw [List.length_take]
  omega

theorem writeRecord_take (bytes rec : List Nat) (start : Nat)
    (h : start ≤ bytes.length) :
    (writeRecord bytes rec start).take start = bytes.take start := by
  unfold writeRecord
  rw [List.take_append_of_le_length (by rw [take_length_eq _ _ h]; omega)]
  rw [List.take_of_length_le (by rw [take_length_eq _ _ h]; omega)]

theorem writeRecord_drop (bytes rec : List Nat) (start : Nat)
    (h : start ≤ bytes.length) :
    (writeRecord bytes rec start).drop start
      = rec ++ bytes.drop (start + rec.length) := by
  unfold writeRecord
  rw [List.drop_append_of_le_length (by rw [take_length_eq _ _ h]; omega)]
  rw [List.drop_eq_nil_of_le (as := bytes.take start) (i := start)
    (by rw [take_length_eq _ _ h]; omega)]
  simp

theorem writeRecord_length (bytes rec : List Nat) (start : Nat)
    (h : start + rec.length ≤ bytes.length) :
    (writeRecord bytes rec start).length = bytes.length := by
  unfold writeRecord
  simp [List.length_append, List.length_take, List.length_drop]
  omega

theorem append_tooLarge {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    (h : maxPayloadBytes < payloadLen p) :
    appendModel st epoch flags p = .err .tooLarge st := by
  unfold appendModel
  rw [ite_eq_left h]

theorem append_full {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : st.bytes.length < st.used + (40 + payloadLen p)) :
    appendModel st epoch flags p = .err .full st := by
  unfold appendModel
  rw [ite_eq_right h1, ite_eq_left h2]

theorem append_payloadError {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {e : AppendError}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ st.bytes.length < st.used + (40 + payloadLen p))
    (h3 : payloadError flags p = some e) :
    appendModel st epoch flags p = .err e st := by
  unfold appendModel
  rw [ite_eq_right h1, ite_eq_right h2, h3]

theorem append_ok_spec {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ st.bytes.length < st.used + (40 + payloadLen p))
    (h3 : payloadError flags p = none)
    (h4 : st.nextSeq < u64Max) :
    appendModel st epoch flags p
      = .ok st.nextSeq
          { bytes := writeRecord st.bytes
              (encodeRecord st.nextSeq epoch flags p) st.used
            used := st.used + (40 + payloadLen p)
            nextSeq := st.nextSeq + 1 } := by
  unfold appendModel
  rw [ite_eq_right h1, ite_eq_right h2, h3, ite_eq_left h4]

theorem append_seqExhausted {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ st.bytes.length < st.used + (40 + payloadLen p))
    (h3 : payloadError flags p = none)
    (h4 : ¬ st.nextSeq < u64Max) :
    appendModel st epoch flags p
      = .err .badHeader
          { bytes := writeRecord st.bytes
              (encodeRecord st.nextSeq epoch flags p) st.used
            used := st.used + (40 + payloadLen p)
            nextSeq := st.nextSeq } := by
  unfold appendModel
  rw [ite_eq_right h1, ite_eq_right h2, h3, ite_eq_right h4]

theorem append_ok_fields {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (h : appendModel st epoch flags p = .ok seq st') :
    st'.bytes = writeRecord st.bytes
        (encodeRecord st.nextSeq epoch flags p) st.used
      ∧ st'.used = st.used + (40 + payloadLen p)
      ∧ st'.nextSeq = st.nextSeq + 1
      ∧ seq = st.nextSeq := by
  unfold appendModel at h
  split at h
  · cases h
  · split at h
    · cases h
    · split at h
      · cases h
      · split at h
        · injection h with hseq hst
          subst hseq
          subst hst
          exact ⟨rfl, rfl, rfl, rfl⟩
        · cases h

theorem append_ok_bytes {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (h : appendModel st epoch flags p = .ok seq st') :
    st'.bytes = writeRecord st.bytes (encodeRecord st.nextSeq epoch flags p) st.used :=
  (append_ok_fields h).1

theorem append_ok_used {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (h : appendModel st epoch flags p = .ok seq st') :
    st'.used = st.used + (40 + payloadLen p) :=
  (append_ok_fields h).2.1

theorem append_ok_nextSeq {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (h : appendModel st epoch flags p = .ok seq st') :
    st'.nextSeq = st.nextSeq + 1 :=
  (append_ok_fields h).2.2.1

theorem append_ok_seq {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (h : appendModel st epoch flags p = .ok seq st') :
    seq = st.nextSeq :=
  (append_ok_fields h).2.2.2

theorem append_ok_prefix {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (hcap : ¬ st.bytes.length < st.used + (40 + payloadLen p))
    (h : appendModel st epoch flags p = .ok seq st') :
    st'.bytes.take st.used = st.bytes.take st.used := by
  rw [append_ok_bytes h]
  exact writeRecord_take _ _ _ (by omega)

theorem append_tail_record {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    (hcap : ¬ st.bytes.length < st.used + (40 + payloadLen p)) :
    (writeRecord st.bytes (encodeRecord st.nextSeq epoch flags p) st.used).drop st.used
      = encodeRecord st.nextSeq epoch flags p
        ++ st.bytes.drop (st.used + (40 + payloadLen p)) := by
  rw [writeRecord_drop _ _ _ (by omega)]
  rw [encode_length]

theorem append_ok_tail {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (hcap : ¬ st.bytes.length < st.used + (40 + payloadLen p))
    (h : appendModel st epoch flags p = .ok seq st') :
    st'.bytes.drop st.used
      = encodeRecord st.nextSeq epoch flags p
        ++ st.bytes.drop (st.used + (40 + payloadLen p)) := by
  rw [append_ok_bytes h]
  exact append_tail_record hcap

theorem append_ok_nextSeq_gt {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (h : appendModel st epoch flags p = .ok seq st') :
    st.nextSeq < st'.nextSeq := by
  rw [append_ok_nextSeq h]
  omega

theorem payloadError_badFlags (flags : Nat) (p : RecPayload) (h : 1 < flags) :
    payloadError flags p = some .badHeader := by
  simp [payloadError, h]

theorem payloadError_effectTooLarge (flags cookie reqSeq effectHash : Nat)
    (data : List Nat) (h : maxDataBytes < data.length) (hf : ¬ 1 < flags) :
    payloadError flags (.effect cookie reqSeq effectHash data) = some .tooLarge := by
  simp [payloadError, hf, h]

theorem payloadError_resultTooLarge (flags cookie reqSeq status resultHash : Nat)
    (data : List Nat) (h : maxDataBytes < data.length) (hf : ¬ 1 < flags) :
    payloadError flags (.result cookie reqSeq status resultHash data) = some .tooLarge := by
  simp [payloadError, hf, h]

theorem payloadError_ackZeroCookie (flags nextSeq : Nat) (hf : ¬ 1 < flags) :
    payloadError flags (.ack 0 nextSeq) = some .badHeader := by
  simp [payloadError, hf]

theorem payloadError_ackZeroSeq (flags cookie : Nat) (hf : ¬ 1 < flags) :
    payloadError flags (.ack cookie 0) = some .badHeader := by
  simp [payloadError, hf]



theorem readU32_body_effect (cookie reqSeq effectHash : Nat) (data : List Nat) :
    readU32 (bodyBytes (.effect cookie reqSeq effectHash data)) 8
      = data.length % 4294967296 := by
  unfold bodyBytes
  rw [readU32_append_right _ _ 8 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU32_leBytes4 _ _

theorem readU32_body_result (cookie reqSeq status resultHash : Nat) (data : List Nat) :
    readU32 (bodyBytes (.result cookie reqSeq status resultHash data)) 16
      = data.length % 4294967296 := by
  unfold bodyBytes
  rw [readU32_append_right _ _ 16 (by rw [leBytes_length]; omega)]
  rw [leBytes_length]
  rw [readU32_append_right _ _ 8 (by rw [leBytes_length]; omega)]
  rw [leBytes_length]
  rw [readU32_append_right _ _ 4 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU32_leBytes4 _ _

theorem readU64_body_ack (cookie nextSeq : Nat) :
    readU64 (bodyBytes (.ack cookie nextSeq)) 0 = nextSeq % 18446744073709551616 := by
  unfold bodyBytes
  simp [leBytes, readU64, readU32, byteAt, List.getD_eq_getElem?_getD]
  have h1 := Nat.div_add_mod nextSeq 256
  have h2 := Nat.div_add_mod (nextSeq / 256) 256
  have h3 := Nat.div_add_mod (nextSeq / 256 / 256) 256
  have h4 := Nat.div_add_mod (nextSeq / 256 / 256 / 256) 256
  have h5 := Nat.div_add_mod (nextSeq / 256 / 256 / 256 / 256) 256
  have h6 := Nat.div_add_mod (nextSeq / 256 / 256 / 256 / 256 / 256) 256
  have h7 := Nat.div_add_mod (nextSeq / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h8 := Nat.div_add_mod (nextSeq / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h9 := Nat.div_add_mod
    (nextSeq / 256 / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  omega

theorem headerValid_encode_append (seq epoch flags : Nat) (p : RecPayload)
    (rest : List Nat)
    (hflags : flags ≤ 1) (hpl32 : payloadLen p < 2 ^ 32)
    (hmax : payloadLen p ≤ maxPayloadBytes) :
    headerValid (encodeRecord seq epoch flags p ++ rest) = true := by
  have hlen := encode_length seq epoch flags p
  have hlen' : 40 ≤ (encodeRecord seq epoch flags p ++ rest).length := by
    rw [List.length_append, encode_length]
    omega
  have hm : readU32 (encodeRecord seq epoch flags p ++ rest) 0 = recordMagic := by
    rw [readU32_append_left _ _ 0 (by rw [hlen]; omega)]
    exact readU32_enc_0 seq epoch flags p
  have hv : readU16 (encodeRecord seq epoch flags p ++ rest) 4 = walVersion := by
    rw [readU16_append_left _ _ 4 (by rw [hlen]; omega)]
    exact readU16_enc_4 seq epoch flags p
  have hk6 : byteAt (encodeRecord seq epoch flags p ++ rest) 6 = kindByte p := by
    rw [byteAt_append_left _ _ 6 (by rw [hlen]; omega)]
    exact byteAt_enc_6 seq epoch flags p
  have hk7 : byteAt (encodeRecord seq epoch flags p ++ rest) 7 = flags := by
    rw [byteAt_append_left _ _ 7 (by rw [hlen]; omega)]
    exact byteAt_enc_7 seq epoch flags p
  have hk1 : 1 ≤ byteAt (encodeRecord seq epoch flags p ++ rest) 6 := by
    rw [hk6]
    exact kindByte_ge_one p
  have hk5 : byteAt (encodeRecord seq epoch flags p ++ rest) 6 ≤ 5 := by
    rw [hk6]
    exact kindByte_le_five p
  have hfl : byteAt (encodeRecord seq epoch flags p ++ rest) 7 ≤ 1 := by
    rw [hk7]
    exact hflags
  have hpl : readU32 (encodeRecord seq epoch flags p ++ rest) 8
      ≤ maxPayloadBytes := by
    rw [readU32_append_left _ _ 8 (by rw [hlen]; omega), readU32_enc_8,
      Nat.mod_eq_of_lt hpl32]
    exact hmax
  have c1 : decide (recordHeaderBytes
      ≤ (encodeRecord seq epoch flags p ++ rest).length) = true := by
    rw [decide_eq_true_eq]
    exact hlen'
  have c2 : (readU32 (encodeRecord seq epoch flags p ++ rest) 0
      == recordMagic) = true := by
    rw [nat_eq_beq, decide_eq_true_eq]
    exact hm
  have c3 : (readU16 (encodeRecord seq epoch flags p ++ rest) 4
      == walVersion) = true := by
    rw [nat_eq_beq, decide_eq_true_eq]
    exact hv
  have c4 : decide (1 ≤ byteAt (encodeRecord seq epoch flags p ++ rest) 6) = true := by
    rw [decide_eq_true_eq]
    exact hk1
  have c5 : decide (byteAt (encodeRecord seq epoch flags p ++ rest) 6 ≤ 5) = true := by
    rw [decide_eq_true_eq]
    exact hk5
  have c6 : decide (byteAt (encodeRecord seq epoch flags p ++ rest) 7 ≤ 1) = true := by
    rw [decide_eq_true_eq]
    exact hfl
  have c7 : decide (readU32 (encodeRecord seq epoch flags p ++ rest) 8
      ≤ maxPayloadBytes) = true := by
    rw [decide_eq_true_eq]
    exact hpl
  unfold headerValid
  rw [c1, c2, c3, c4, c5, c6, c7]
  decide

theorem shapeValid_instance_append (seq epoch flags previousEpoch nextSeq : Nat)
    (rest : List Nat) :
    shapeValid (encodeRecord seq epoch flags
        (.instance previousEpoch nextSeq) ++ rest) = true := by
  unfold shapeValid
  dsimp only
  have hk : byteAt (encodeRecord seq epoch flags
        (.instance previousEpoch nextSeq) ++ rest) 6
      = kindByte (.instance previousEpoch nextSeq) := by
    rw [byteAt_append_left _ _ 6 (by rw [encode_length]; omega)]
    exact byteAt_enc_6 _ _ _ _
  have hp : readU32 (encodeRecord seq epoch flags
        (.instance previousEpoch nextSeq) ++ rest) 8
      = payloadLen (.instance previousEpoch nextSeq) % 4294967296 := by
    rw [readU32_append_left _ _ 8 (by rw [encode_length]; omega)]
    exact readU32_enc_8 _ _ _ _
  have hc : readU64 (encodeRecord seq epoch flags
        (.instance previousEpoch nextSeq) ++ rest) 28
      = clientCookie (.instance previousEpoch nextSeq) % 18446744073709551616 := by
    rw [readU64_append_left _ _ 28 (by rw [encode_length]; omega)]
    exact readU64_enc_28 _ _ _ _
  rw [hk, hp, hc]
  unfold payloadLen kindByte clientCookie
  rfl

theorem shapeValid_admit_append (seq epoch flags cookie reqSeq op flags16 argHash : Nat)
    (rest : List Nat) :
    shapeValid (encodeRecord seq epoch flags
        (.admit cookie reqSeq op flags16 argHash) ++ rest) = true := by
  unfold shapeValid
  dsimp only
  have hk : byteAt (encodeRecord seq epoch flags
        (.admit cookie reqSeq op flags16 argHash) ++ rest) 6
      = kindByte (.admit cookie reqSeq op flags16 argHash) := by
    rw [byteAt_append_left _ _ 6 (by rw [encode_length]; omega)]
    exact byteAt_enc_6 _ _ _ _
  have hp : readU32 (encodeRecord seq epoch flags
        (.admit cookie reqSeq op flags16 argHash) ++ rest) 8
      = payloadLen (.admit cookie reqSeq op flags16 argHash) % 4294967296 := by
    rw [readU32_append_left _ _ 8 (by rw [encode_length]; omega)]
    exact readU32_enc_8 _ _ _ _
  rw [hk, hp]
  unfold payloadLen kindByte
  rfl

theorem shapeValid_effect_append (seq epoch flags cookie reqSeq effectHash : Nat)
    (data : List Nat) (rest : List Nat) (hlen : data.length ≤ maxDataBytes) :
    shapeValid (encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data) ++ rest) = true := by
  unfold shapeValid
  dsimp only
  have hlen4096 : data.length ≤ 4096 := by simpa [maxDataBytes] using hlen
  have hlen32 : data.length < 2 ^ 32 := by omega
  have hpl32 : 16 + data.length < 2 ^ 32 := by omega
  have hk : byteAt (encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data) ++ rest) 6
      = kindByte (.effect cookie reqSeq effectHash data) := by
    rw [byteAt_append_left _ _ 6 (by rw [encode_length]; omega)]
    exact byteAt_enc_6 _ _ _ _
  have hp : readU32 (encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data) ++ rest) 8 = 16 + data.length := by
    rw [readU32_append_left _ _ 8 (by rw [encode_length]; omega),
      readU32_enc_8, payloadLen, Nat.mod_eq_of_lt hpl32]
  have hbl : (bodyBytes (.effect cookie reqSeq effectHash data)).length
      = 16 + data.length := by
    simp [bodyBytes, leBytes]
    omega
  have hbd : (encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data) ++ rest).drop recordHeaderBytes
      = bodyBytes (.effect cookie reqSeq effectHash data) ++ rest := by
    unfold recordHeaderBytes
    rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
    rw [encode_drop40]
  have hb : readU32 ((encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data) ++ rest).drop recordHeaderBytes) 8
      = data.length := by
    rw [hbd, readU32_append_left _ _ 8 (by rw [hbl]; omega),
      readU32_body_effect, Nat.mod_eq_of_lt hlen32]
  rw [hk, hp, hb]
  unfold kindByte
  have c1 : decide (16 ≤ 16 + data.length) = true := by
    rw [decide_eq_true_eq]
    omega
  have c2 : decide (data.length ≤ maxDataBytes) = true := by
    rw [decide_eq_true_eq]
    exact hlen
  have c3 : decide (16 + data.length = 16 + data.length) = true := by
    rw [decide_eq_true_eq]
  rw [c1, c2, c3]
  rfl

theorem shapeValid_result_append (seq epoch flags cookie reqSeq status resultHash : Nat)
    (data : List Nat) (rest : List Nat) (hlen : data.length ≤ maxDataBytes) :
    shapeValid (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data) ++ rest) = true := by
  unfold shapeValid
  dsimp only
  have hlen4096 : data.length ≤ 4096 := by simpa [maxDataBytes] using hlen
  have hlen32 : data.length < 2 ^ 32 := by omega
  have hpl32 : 20 + data.length < 2 ^ 32 := by omega
  have hk : byteAt (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data) ++ rest) 6
      = kindByte (.result cookie reqSeq status resultHash data) := by
    rw [byteAt_append_left _ _ 6 (by rw [encode_length]; omega)]
    exact byteAt_enc_6 _ _ _ _
  have hp : readU32 (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data) ++ rest) 8
      = 20 + data.length := by
    rw [readU32_append_left _ _ 8 (by rw [encode_length]; omega),
      readU32_enc_8, payloadLen, Nat.mod_eq_of_lt hpl32]
  have hbl : (bodyBytes (.result cookie reqSeq status resultHash data)).length
      = 20 + data.length := by
    simp [bodyBytes, leBytes]
    omega
  have hbd : (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data) ++ rest).drop recordHeaderBytes
      = bodyBytes (.result cookie reqSeq status resultHash data) ++ rest := by
    unfold recordHeaderBytes
    rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
    rw [encode_drop40]
  have hb : readU32 ((encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data) ++ rest).drop recordHeaderBytes) 16
      = data.length := by
    rw [hbd, readU32_append_left _ _ 16 (by rw [hbl]; omega),
      readU32_body_result, Nat.mod_eq_of_lt hlen32]
  rw [hk, hp, hb]
  unfold kindByte
  have c1 : decide (20 ≤ 20 + data.length) = true := by
    rw [decide_eq_true_eq]
    omega
  have c2 : decide (data.length ≤ maxDataBytes) = true := by
    rw [decide_eq_true_eq]
    exact hlen
  have c3 : decide (20 + data.length = 20 + data.length) = true := by
    rw [decide_eq_true_eq]
  rw [c1, c2, c3]
  rfl

theorem shapeValid_ack_append (seq epoch flags cookie nextSeq : Nat)
    (rest : List Nat)
    (hc : cookie < 18446744073709551616) (hcn : cookie ≠ 0)
    (hn : nextSeq < 18446744073709551616) (hnn : nextSeq ≠ 0) :
    shapeValid (encodeRecord seq epoch flags (.ack cookie nextSeq) ++ rest) = true := by
  unfold shapeValid
  dsimp only
  have hk : byteAt (encodeRecord seq epoch flags (.ack cookie nextSeq) ++ rest) 6
      = kindByte (.ack cookie nextSeq) := by
    rw [byteAt_append_left _ _ 6 (by rw [encode_length]; omega)]
    exact byteAt_enc_6 _ _ _ _
  have hp : readU32 (encodeRecord seq epoch flags (.ack cookie nextSeq) ++ rest) 8
      = payloadLen (.ack cookie nextSeq) % 4294967296 := by
    rw [readU32_append_left _ _ 8 (by rw [encode_length]; omega)]
    exact readU32_enc_8 _ _ _ _
  have hc28 : readU64 (encodeRecord seq epoch flags (.ack cookie nextSeq) ++ rest) 28
      = cookie := by
    rw [readU64_append_left _ _ 28 (by rw [encode_length]; omega),
      readU64_enc_28]
    rw [show clientCookie (.ack cookie nextSeq) = cookie from rfl,
      Nat.mod_eq_of_lt hc]
  have hbl : (bodyBytes (.ack cookie nextSeq)).length = 8 := by
    simp [bodyBytes, leBytes]
  have hbd : (encodeRecord seq epoch flags (.ack cookie nextSeq) ++ rest).drop
        recordHeaderBytes
      = bodyBytes (.ack cookie nextSeq) ++ rest := by
    unfold recordHeaderBytes
    rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
    rw [encode_drop40]
  have hb : readU64 ((encodeRecord seq epoch flags (.ack cookie nextSeq) ++ rest).drop
        recordHeaderBytes) 0 = nextSeq := by
    rw [hbd, readU64_append_left _ _ 0 (by rw [hbl]; omega),
      readU64_body_ack, Nat.mod_eq_of_lt hn]
  rw [hk, hp, hc28, hb]
  unfold payloadLen kindByte
  have ck : (cookie != 0) = true := by
    rw [nat_ne_beq, decide_eq_true_eq]
    exact hcn
  have cn : (nextSeq != 0) = true := by
    rw [nat_ne_beq, decide_eq_true_eq]
    exact hnn
  rw [ck, cn]
  rfl

theorem parseRecord_encode_append (seq epoch flags : Nat) (p : RecPayload)
    (rest : List Nat)
    (hflags : flags ≤ 1) (hpl32 : payloadLen p < 2 ^ 32)
    (hmax : payloadLen p ≤ maxPayloadBytes)
    (hk : kindByte p < 256) (hd : ∀ b ∈ dataOf p, b < 256)
    (hseq : seq < 2 ^ 64)
    (hshape : shapeValid (encodeRecord seq epoch flags p ++ rest) = true) :
    parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ rest)
      = .ok (40 + payloadLen p) seq := by
  have hlen := encode_length seq epoch flags p
  have hhv := headerValid_encode_append seq epoch flags p rest hflags hpl32 hmax
  have hr8 : readU32 (encodeRecord seq epoch flags p ++ rest) 8 = payloadLen p := by
    rw [readU32_append_left _ _ 8 (by rw [hlen]; omega), readU32_enc_8,
      Nat.mod_eq_of_lt hpl32]
  have hseqread : readU64 (encodeRecord seq epoch flags p ++ rest) 12 = seq := by
    rw [readU64_append_left _ _ 12 (by rw [hlen]; omega), readU64_enc_12,
      Nat.mod_eq_of_lt hseq]
  have hcrc : recordCrcOk ((encodeRecord seq epoch flags p ++ rest).take
        (recordHeaderBytes + readU32 (encodeRecord seq epoch flags p ++ rest) 8))
      = true := by
    have htake : (encodeRecord seq epoch flags p ++ rest).take
          (recordHeaderBytes + readU32 (encodeRecord seq epoch flags p ++ rest) 8)
        = encodeRecord seq epoch flags p := by
      unfold recordHeaderBytes
      rw [hr8, ← hlen]
      rw [List.take_append_of_le_length (by rw [hlen]; omega)]
      exact List.take_length
    rw [htake]
    exact recordCrcOk_encode seq epoch flags p hk (by omega) hd
  unfold parseRecord
  rw [ite_eq_left hhv]
  rw [ite_eq_right (by
    unfold recordHeaderBytes
    rw [List.length_append, hlen, hr8]
    omega)]
  rw [ite_eq_left hcrc]
  rw [ite_eq_left hshape]
  rw [hr8, hseqread]
  unfold recordHeaderBytes
  rfl

theorem classify_parsed_of {crcOk : List Nat → Bool} {bs : List Nat}
    {total seq : Nat}
    (hne : bs ≠ []) (hz : allZero bs = false)
    (hlen : ¬ bs.length < recordHeaderBytes)
    (hm : readU32 bs 0 = recordMagic)
    (hp : parseRecord crcOk bs = .ok total seq) :
    classify crcOk bs = .parsed total seq := by
  unfold classify
  split
  · contradiction
  · rw [ite_eq_right (by rw [hz]; simp), ite_eq_right hlen,
      ite_eq_right (by rw [hm]; simp), hp]

theorem allZero_encode_zeros (seq epoch flags : Nat) (p : RecPayload) (k : Nat) :
    allZero (encodeRecord seq epoch flags p ++ List.replicate k 0) = false := by
  have hne : encodeRecord seq epoch flags p ++ List.replicate k 0 ≠ [] := by
    intro hnil
    have hlen := encode_length seq epoch flags p
    have := congrArg List.length hnil
    rw [List.length_append, hlen] at this
    simp only [List.length_replicate, List.length_nil] at this
    omega
  rw [← List.cons_head_tail hne]
  unfold allZero
  rw [show ((List.head (encodeRecord seq epoch flags p ++ List.replicate k 0) hne)
        :: (List.tail (encodeRecord seq epoch flags p ++ List.replicate k 0))).all
        (fun b => b == 0)
      = ((List.head (encodeRecord seq epoch flags p ++ List.replicate k 0) hne == 0)
        && (List.tail (encodeRecord seq epoch flags p
            ++ List.replicate k 0)).all (fun b => b == 0)) from rfl]
  have hhead : (List.head (encodeRecord seq epoch flags p ++ List.replicate k 0) hne
      == 0) = false := by
    rw [show List.head (encodeRecord seq epoch flags p ++ List.replicate k 0) hne
      = 0x50 from rfl]
    rfl
  rw [hhead]
  rfl

theorem scanAux_encode_zero (seq epoch flags : Nat) (p : RecPayload) (k : Nat)
    (hflags : flags ≤ 1) (hpl32 : payloadLen p < 2 ^ 32)
    (hmax : payloadLen p ≤ maxPayloadBytes)
    (hk : kindByte p < 256) (hd : ∀ b ∈ dataOf p, b < 256)
    (hseq : seq < 2 ^ 64)
    (hshape : shapeValid
      (encodeRecord seq epoch flags p ++ List.replicate k 0) = true) :
    scanAux recordCrcOk (fun _ => true) 0 0 none
        (encodeRecord seq epoch flags p ++ List.replicate k 0)
      = .ok { records := 1, used := 40 + payloadLen p,
              lastSeq := some seq, tail := false } := by
  have hlen := encode_length seq epoch flags p
  have hp := parseRecord_encode_append seq epoch flags p (List.replicate k 0)
    hflags hpl32 hmax hk hd hseq hshape
  have hcls : classify recordCrcOk
        (encodeRecord seq epoch flags p ++ List.replicate k 0)
      = .parsed (40 + payloadLen p) seq := by
    apply classify_parsed_of
    · intro hnil
      have := congrArg List.length hnil
      rw [List.length_append, hlen] at this
      simp at this
    · exact allZero_encode_zeros seq epoch flags p k
    · unfold recordHeaderBytes
      rw [List.length_append, hlen]
      omega
    · rw [readU32_append_left _ _ 0 (by rw [hlen]; omega)]
      exact readU32_enc_0 seq epoch flags p
    · exact hp
  have hdrop : (encodeRecord seq epoch flags p ++ List.replicate k 0).drop
        (40 + payloadLen p) = List.replicate k 0 := by
    rw [← hlen]
    rw [List.drop_append_of_le_length (by rw [hlen]; omega)]
    rw [List.drop_eq_nil_of_le (as := encodeRecord seq epoch flags p)
      (i := (encodeRecord seq epoch flags p).length) (by rw [hlen]; omega)]
    simp
  rw [scanAux_parsed recordCrcOk (fun _ => true) 0 0 none
    (encodeRecord seq epoch flags p ++ List.replicate k 0)
    (40 + payloadLen p) seq hcls (by simp) (by rfl)]
  rw [hdrop]
  simp only [Nat.zero_add]
  cases k with
  | zero =>
      rw [show List.replicate 0 0 = [] from rfl]
      rw [scanAux_empty recordCrcOk (fun _ => true) (40 + payloadLen p) 1
        (some seq) [] (by rw [classify_nil])]
  | succ k =>
      rw [scanAux_zeroTail recordCrcOk (fun _ => true) (40 + payloadLen p) 1
        (some seq) (List.replicate (k + 1) 0)
        (classify_zeroTail_of (crcOk := recordCrcOk)
          (bs := List.replicate (k + 1) 0) (by simp)
          (by simp [allZero_replicate]))]

theorem append_ok_parse {st : WriterState} {epoch flags : Nat} {p : RecPayload}
    {seq : Nat} {st' : WriterState}
    (hlarge : ¬ maxPayloadBytes < payloadLen p)
    (hcap : ¬ st.bytes.length < st.used + (40 + payloadLen p))
    (h : appendModel st epoch flags p = .ok seq st')
    (hflags : flags ≤ 1)
    (hd : ∀ b ∈ dataOf p, b < 256)
    (hshape : shapeValid (encodeRecord st.nextSeq epoch flags p
      ++ st.bytes.drop (st.used + (40 + payloadLen p))) = true)
    (hnext : st.nextSeq < u64Max) :
    parseRecord recordCrcOk (st'.bytes.drop st.used)
      = .ok (40 + payloadLen p) st.nextSeq := by
  rw [append_ok_tail hcap h]
  have hmax : payloadLen p ≤ maxPayloadBytes := by omega
  have hpl32 : payloadLen p < 2 ^ 32 := by
    have h := hmax
    simp [maxPayloadBytes] at h
    omega
  have hseq : st.nextSeq < 2 ^ 64 := by
    unfold u64Max at hnext
    omega
  exact parseRecord_encode_append st.nextSeq epoch flags p
    (st.bytes.drop (st.used + (40 + payloadLen p)))
    hflags hpl32 hmax (kindByte_lt p) hd hseq hshape



theorem allZero_encode_append (seq epoch flags : Nat) (p : RecPayload)
    (rest : List Nat) :
    allZero (encodeRecord seq epoch flags p ++ rest) = false := by
  have hne : encodeRecord seq epoch flags p ++ rest ≠ [] := by
    intro hnil
    have hlen := encode_length seq epoch flags p
    have := congrArg List.length hnil
    rw [List.length_append, hlen] at this
    simp only [List.length_nil] at this
    omega
  rw [← List.cons_head_tail hne]
  unfold allZero
  rw [show ((List.head (encodeRecord seq epoch flags p ++ rest) hne)
        :: (List.tail (encodeRecord seq epoch flags p ++ rest))).all
        (fun b => b == 0)
      = ((List.head (encodeRecord seq epoch flags p ++ rest) hne == 0)
        && (List.tail (encodeRecord seq epoch flags p ++ rest)).all
            (fun b => b == 0)) from rfl]
  have hhead : (List.head (encodeRecord seq epoch flags p ++ rest) hne == 0) = false := by
    rw [show List.head (encodeRecord seq epoch flags p ++ rest) hne = 0x50 from rfl]
    rfl
  rw [hhead]
  rfl

theorem classify_encode_append (seq epoch flags : Nat) (p : RecPayload)
    (rest : List Nat)
    (hp : parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ rest)
      = .ok (40 + payloadLen p) seq) :
    classify recordCrcOk (encodeRecord seq epoch flags p ++ rest)
      = .parsed (40 + payloadLen p) seq := by
  have hlen := encode_length seq epoch flags p
  apply classify_parsed_of
  · intro hnil
    have := congrArg List.length hnil
    rw [List.length_append, hlen] at this
    simp only [List.length_nil] at this
    omega
  · exact allZero_encode_append seq epoch flags p rest
  · unfold recordHeaderBytes
    rw [List.length_append, hlen]
    omega
  · rw [readU32_append_left _ _ 0 (by rw [hlen]; omega)]
    exact readU32_enc_0 seq epoch flags p
  · exact hp

theorem scanAux_encode_two_zero (seq1 seq2 epoch flags : Nat)
    (p1 p2 : RecPayload) (k : Nat) (hlt : seq1 < seq2)
    (hp1 : parseRecord recordCrcOk
      (encodeRecord seq1 epoch flags p1
        ++ (encodeRecord seq2 epoch flags p2 ++ List.replicate k 0))
      = .ok (40 + payloadLen p1) seq1)
    (hp2 : parseRecord recordCrcOk
      (encodeRecord seq2 epoch flags p2 ++ List.replicate k 0)
      = .ok (40 + payloadLen p2) seq2) :
    scanAux recordCrcOk (fun _ => true) 0 0 none
        (encodeRecord seq1 epoch flags p1
          ++ (encodeRecord seq2 epoch flags p2 ++ List.replicate k 0))
      = .ok { records := 2,
              used := (40 + payloadLen p1) + (40 + payloadLen p2),
              lastSeq := some seq2, tail := false } := by
  have hcls1 := classify_encode_append seq1 epoch flags p1 _ hp1
  have hcls2 := classify_encode_append seq2 epoch flags p2 _ hp2
  rw [scanAux_parsed recordCrcOk (fun _ => true) 0 0 none _ _ seq1 hcls1
    (by simp) (by rfl)]
  have hdrop1 : (encodeRecord seq1 epoch flags p1
      ++ (encodeRecord seq2 epoch flags p2 ++ List.replicate k 0)).drop
        (40 + payloadLen p1)
      = encodeRecord seq2 epoch flags p2 ++ List.replicate k 0 := by
    rw [← encode_length seq1 epoch flags p1]
    rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
    rw [List.drop_eq_nil_of_le (as := encodeRecord seq1 epoch flags p1)
      (i := (encodeRecord seq1 epoch flags p1).length) (by rw [encode_length]; omega)]
    simp
  rw [hdrop1]
  rw [scanAux_parsed recordCrcOk (fun _ => true) (0 + (40 + payloadLen p1)) (0 + 1)
    (some seq1) _ _ seq2 hcls2 (by rw [decide_eq_true_eq]; omega) (by rfl)]
  have hdrop2 : (encodeRecord seq2 epoch flags p2 ++ List.replicate k 0).drop
        (40 + payloadLen p2) = List.replicate k 0 := by
    rw [← encode_length seq2 epoch flags p2]
    rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
    rw [List.drop_eq_nil_of_le (as := encodeRecord seq2 epoch flags p2)
      (i := (encodeRecord seq2 epoch flags p2).length) (by rw [encode_length]; omega)]
    simp
  rw [hdrop2]
  simp only [Nat.zero_add]
  cases k with
  | zero =>
      rw [show List.replicate 0 0 = [] from rfl]
      rw [scanAux_empty recordCrcOk (fun _ => true)
        ((40 + payloadLen p1) + (40 + payloadLen p2)) 2 (some seq2) []
        (by rw [classify_nil])]
  | succ k =>
      rw [scanAux_zeroTail recordCrcOk (fun _ => true)
        ((40 + payloadLen p1) + (40 + payloadLen p2)) 2 (some seq2)
        (List.replicate (k + 1) 0)
        (classify_zeroTail_of (crcOk := recordCrcOk)
          (bs := List.replicate (k + 1) 0) (by simp)
          (by simp [allZero_replicate]))]

theorem scanAux_encode_badTail (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hp : parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ junk)
      = .ok (40 + payloadLen p) seq)
    (hcj : classify recordCrcOk junk = .badMagic) :
    scanAux recordCrcOk (fun _ => true) 0 0 none
        (encodeRecord seq epoch flags p ++ junk)
      = .err .badMagic := by
  have hcls := classify_encode_append seq epoch flags p junk hp
  rw [scanAux_parsed recordCrcOk (fun _ => true) 0 0 none _ _ seq hcls
    (by simp) (by rfl)]
  have hdrop : (encodeRecord seq epoch flags p ++ junk).drop
        (40 + payloadLen p) = junk := by
    rw [← encode_length seq epoch flags p]
    rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
    rw [List.drop_eq_nil_of_le (as := encodeRecord seq epoch flags p)
      (i := (encodeRecord seq epoch flags p).length) (by rw [encode_length]; omega)]
    simp
  rw [hdrop]
  exact scanAux_badMagic recordCrcOk (fun _ => true) _ _ _ junk hcj

theorem scanAux_encode_shortTail (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hp : parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ junk)
      = .ok (40 + payloadLen p) seq)
    (hcj : classify recordCrcOk junk = .short) :
    scanAux recordCrcOk (fun _ => true) 0 0 none
        (encodeRecord seq epoch flags p ++ junk)
      = .ok { records := 1, used := 40 + payloadLen p,
              lastSeq := some seq, tail := true } := by
  have hcls := classify_encode_append seq epoch flags p junk hp
  rw [scanAux_parsed recordCrcOk (fun _ => true) 0 0 none _ _ seq hcls
    (by simp) (by rfl)]
  have hdrop : (encodeRecord seq epoch flags p ++ junk).drop
        (40 + payloadLen p) = junk := by
    rw [← encode_length seq epoch flags p]
    rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
    rw [List.drop_eq_nil_of_le (as := encodeRecord seq epoch flags p)
      (i := (encodeRecord seq epoch flags p).length) (by rw [encode_length]; omega)]
    simp
  rw [hdrop]
  rw [scanAux_short recordCrcOk (fun _ => true) (0 + (40 + payloadLen p)) (0 + 1)
    (some seq) junk hcj]
  simp only [Nat.zero_add]

/-! ### Wave 15: scanning any strictly increasing record list -/

/-- Concatenation of the encodings of a `(seq, payload)` list. -/
def encodeMany (epoch flags : Nat) : List (Nat × RecPayload) → List Nat
  | [] => []
  | (seq, p) :: rest => encodeRecord seq epoch flags p ++ encodeMany epoch flags rest

/-- Sum of the on-disk record sizes `40 + payloadLen`. -/
def totalOf : List (Nat × RecPayload) → Nat
  | [] => 0
  | (_, p) :: rest => (40 + payloadLen p) + totalOf rest

/-- Accumulated last sequence: the final record's seq, or the start value. -/
def lastUniv (last : Option Nat) : List (Nat × RecPayload) → Option Nat
  | [] => last
  | (seq, _) :: rest => lastUniv (some seq) rest

/-- `scanAux` over any strictly increasing record list, starting from the
    accumulated state `(used, records, some b)` where `b` precedes every record. -/
theorem scanAux_encodeMany_some (epoch flags used records b : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hb : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → b < seq) :
    scanAux recordCrcOk (fun _ => true) used records (some b)
        (encodeMany epoch flags rs ++ List.replicate k 0)
      = .ok { records := records + rs.length, used := used + totalOf rs,
              lastSeq := lastUniv (some b) rs, tail := false } := by
  induction rs generalizing used records b with
  | nil =>
      simp only [encodeMany, totalOf, List.length_nil, Nat.add_zero, lastUniv]
      cases k with
      | zero =>
          rw [show List.replicate 0 0 = [] from rfl, List.nil_append]
          exact scanAux_empty recordCrcOk _ _ _ _ _ (by rw [classify_nil])
      | succ k =>
          exact scanAux_zeroTail recordCrcOk _ _ _ _ _
            (classify_zeroTail_of (crcOk := recordCrcOk)
              (bs := List.replicate (k + 1) 0) (by simp)
              (by simp [allZero_replicate]))
  | cons h t ih =>
      obtain ⟨seq0, p0⟩ := h
      have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ List.replicate k 0
          = encodeRecord seq0 epoch flags p0
              ++ (encodeMany epoch flags t ++ List.replicate k 0) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hp0 : parseRecord recordCrcOk
          (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ List.replicate k 0))
            = .ok (40 + payloadLen p0) seq0 :=
        hparse seq0 p0 _ (by simp)
      have hcls := classify_encode_append seq0 epoch flags p0 _ hp0
      have hb0 : b < seq0 := hb seq0 p0 (by simp)
      have hseqchk : ¬ (match some b with
          | some l => decide (seq0 ≤ l)
          | none => false) = true := by
        intro hc
        rw [decide_eq_true_eq] at hc
        omega
      rw [scanAux_parsed recordCrcOk (fun _ => true) used records (some b) _ _ seq0
        hcls hseqchk (by rfl)]
      have hdrop : (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ List.replicate k 0)).drop
              (40 + payloadLen p0)
          = encodeMany epoch flags t ++ List.replicate k 0 := by
        rw [← encode_length seq0 epoch flags p0]
        rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
        rw [List.drop_eq_nil_of_le (as := encodeRecord seq0 epoch flags p0)
          (i := (encodeRecord seq0 epoch flags p0).length)
          (by rw [encode_length]; omega)]
        simp
      rw [hdrop]
      cases hpw with
      | cons hrel htail =>
        rw [ih (used + (40 + payloadLen p0)) (records + 1) seq0
          (fun seq p tail hmem => hparse seq p tail (List.mem_cons_of_mem (seq0, p0) hmem))
          htail
          (fun seq p hmem => hrel (seq, p) hmem)]
        simp [totalOf, lastUniv, List.length_cons, Nat.add_assoc]
        omega

/-- `scanAux` over any strictly increasing record list, starting fresh (`last = none`). -/
theorem scanAux_encodeMany_none (epoch flags used records : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    scanAux recordCrcOk (fun _ => true) used records none
        (encodeMany epoch flags rs ++ List.replicate k 0)
      = .ok { records := records + rs.length, used := used + totalOf rs,
              lastSeq := lastUniv none rs, tail := false } := by
  induction rs generalizing used records with
  | nil =>
      simp only [encodeMany, totalOf, List.length_nil, Nat.add_zero, lastUniv]
      cases k with
      | zero =>
          rw [show List.replicate 0 0 = [] from rfl, List.nil_append]
          exact scanAux_empty recordCrcOk _ _ _ _ _ (by rw [classify_nil])
      | succ k =>
          exact scanAux_zeroTail recordCrcOk _ _ _ _ _
            (classify_zeroTail_of (crcOk := recordCrcOk)
              (bs := List.replicate (k + 1) 0) (by simp)
              (by simp [allZero_replicate]))
  | cons h t ih =>
      obtain ⟨seq0, p0⟩ := h
      have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ List.replicate k 0
          = encodeRecord seq0 epoch flags p0
              ++ (encodeMany epoch flags t ++ List.replicate k 0) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hp0 : parseRecord recordCrcOk
          (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ List.replicate k 0))
            = .ok (40 + payloadLen p0) seq0 :=
        hparse seq0 p0 _ (by simp)
      have hcls := classify_encode_append seq0 epoch flags p0 _ hp0
      have hseqchk : ¬ (match none with
          | some l => decide (seq0 ≤ l)
          | none => false) = true := by
        simp
      rw [scanAux_parsed recordCrcOk (fun _ => true) used records none _ _ seq0
        hcls hseqchk (by rfl)]
      have hdrop : (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ List.replicate k 0)).drop
              (40 + payloadLen p0)
          = encodeMany epoch flags t ++ List.replicate k 0 := by
        rw [← encode_length seq0 epoch flags p0]
        rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
        rw [List.drop_eq_nil_of_le (as := encodeRecord seq0 epoch flags p0)
          (i := (encodeRecord seq0 epoch flags p0).length)
          (by rw [encode_length]; omega)]
        simp
      rw [hdrop]
      cases hpw with
      | cons hrel htail =>
        rw [scanAux_encodeMany_some epoch flags (used + (40 + payloadLen p0))
          (records + 1) seq0 t k
          (fun seq p tail hmem => hparse seq p tail (List.mem_cons_of_mem (seq0, p0) hmem))
          htail
          (fun seq p hmem => hrel (seq, p) hmem)]
        simp [totalOf, lastUniv, List.length_cons, Nat.add_assoc]
        omega

/-- Fresh scan (`0, 0, none`) of a strictly increasing record list. -/
theorem scanAux_encodeMany_zero (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    scanAux recordCrcOk (fun _ => true) 0 0 none
        (encodeMany epoch flags rs ++ List.replicate k 0)
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := false } := by
  simpa using scanAux_encodeMany_none epoch flags 0 0 rs k hparse hpw

/-- Fresh scan of a strictly increasing record list whose records satisfy the
    encoder's payload-validity conditions; the per-record parse premise is
    discharged by `parseRecord_encode_append`. -/
theorem scanAux_encodeMany_valid_zero (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat)
    (hflags : flags ≤ 1)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      payloadLen p < 2 ^ 32 ∧ payloadLen p ≤ maxPayloadBytes ∧
      kindByte p < 256 ∧ (∀ b ∈ dataOf p, b < 256) ∧ seq < 2 ^ 64)
    (hshape : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      shapeValid (encodeRecord seq epoch flags p ++ tail) = true)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    scanAux recordCrcOk (fun _ => true) 0 0 none
        (encodeMany epoch flags rs ++ List.replicate k 0)
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := false } := by
  refine scanAux_encodeMany_zero epoch flags rs k ?_ hpw
  intro seq p tail hmem
  obtain ⟨hpl32, hmax, hk, hd, hseq⟩ := hval seq p hmem
  exact parseRecord_encode_append seq epoch flags p tail hflags hpl32 hmax hk hd hseq
    (hshape seq p tail hmem)

/-! ### Wave 16: arbitrary tail after N records and per-record rejection -/

theorem scanAux_encodeMany_gen (epoch flags used records b : Nat)
    (visit : Nat → Bool) (rs : List (Nat × RecPayload)) (tail : List Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hb : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → b < seq)
    (hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → visit seq = true) :
    scanAux recordCrcOk visit used records (some b)
        (encodeMany epoch flags rs ++ tail)
      = scanAux recordCrcOk visit (used + totalOf rs) (records + rs.length)
          (lastUniv (some b) rs) tail := by
  induction rs generalizing used records b with
  | nil =>
      simp [encodeMany, totalOf, lastUniv, Nat.add_zero]
  | cons h t ih =>
      obtain ⟨seq0, p0⟩ := h
      have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ tail
          = encodeRecord seq0 epoch flags p0
              ++ (encodeMany epoch flags t ++ tail) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hp0 : parseRecord recordCrcOk
          (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ tail))
            = .ok (40 + payloadLen p0) seq0 :=
        hparse seq0 p0 _ (by simp)
      have hcls := classify_encode_append seq0 epoch flags p0 _ hp0
      have hb0 : b < seq0 := hb seq0 p0 (by simp)
      have hv0 : visit seq0 = true := hvisit seq0 p0 (by simp)
      have hseqchk : ¬ (match some b with
          | some l => decide (seq0 ≤ l)
          | none => false) = true := by
        intro hc
        rw [decide_eq_true_eq] at hc
        omega
      rw [scanAux_parsed recordCrcOk visit used records (some b) _ _ seq0
        hcls hseqchk hv0]
      have hdrop : (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ tail)).drop
              (40 + payloadLen p0)
          = encodeMany epoch flags t ++ tail := by
        rw [← encode_length seq0 epoch flags p0]
        rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
        rw [List.drop_eq_nil_of_le (as := encodeRecord seq0 epoch flags p0)
          (i := (encodeRecord seq0 epoch flags p0).length)
          (by rw [encode_length]; omega)]
        simp
      rw [hdrop]
      cases hpw with
      | cons hrel htail =>
        rw [ih (used + (40 + payloadLen p0)) (records + 1) seq0
          (fun seq p tail hmem => hparse seq p tail (List.mem_cons_of_mem (seq0, p0) hmem))
          htail
          (fun seq p hmem => hrel (seq, p) hmem)
          (fun seq p hmem => hvisit seq p (List.mem_cons_of_mem (seq0, p0) hmem))]
        simp [totalOf, lastUniv, List.length_cons, Nat.add_assoc,
          Nat.add_left_comm, Nat.add_comm]

theorem scanAux_encodeMany_none_gen (epoch flags used records : Nat)
    (visit : Nat → Bool) (rs : List (Nat × RecPayload)) (tail : List Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → visit seq = true) :
    scanAux recordCrcOk visit used records none
        (encodeMany epoch flags rs ++ tail)
      = scanAux recordCrcOk visit (used + totalOf rs) (records + rs.length)
          (lastUniv none rs) tail := by
  induction rs generalizing used records with
  | nil =>
      simp [encodeMany, totalOf, lastUniv, Nat.add_zero]
  | cons h t ih =>
      obtain ⟨seq0, p0⟩ := h
      have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ tail
          = encodeRecord seq0 epoch flags p0
              ++ (encodeMany epoch flags t ++ tail) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hp0 : parseRecord recordCrcOk
          (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ tail))
            = .ok (40 + payloadLen p0) seq0 :=
        hparse seq0 p0 _ (by simp)
      have hcls := classify_encode_append seq0 epoch flags p0 _ hp0
      have hv0 : visit seq0 = true := hvisit seq0 p0 (by simp)
      have hseqchk : ¬ (match none with
          | some l => decide (seq0 ≤ l)
          | none => false) = true := by
        simp
      rw [scanAux_parsed recordCrcOk visit used records none _ _ seq0
        hcls hseqchk hv0]
      have hdrop : (encodeRecord seq0 epoch flags p0
            ++ (encodeMany epoch flags t ++ tail)).drop
              (40 + payloadLen p0)
          = encodeMany epoch flags t ++ tail := by
        rw [← encode_length seq0 epoch flags p0]
        rw [List.drop_append_of_le_length (by rw [encode_length]; omega)]
        rw [List.drop_eq_nil_of_le (as := encodeRecord seq0 epoch flags p0)
          (i := (encodeRecord seq0 epoch flags p0).length)
          (by rw [encode_length]; omega)]
        simp
      rw [hdrop]
      cases hpw with
      | cons hrel htail =>
        rw [scanAux_encodeMany_gen epoch flags (used + (40 + payloadLen p0))
          (records + 1) seq0 visit t tail
          (fun seq p tail hmem => hparse seq p tail (List.mem_cons_of_mem (seq0, p0) hmem))
          htail
          (fun seq p hmem => hrel (seq, p) hmem)
          (fun seq p hmem => hvisit seq p (List.mem_cons_of_mem (seq0, p0) hmem))]
        simp [totalOf, lastUniv, List.length_cons, Nat.add_assoc,
          Nat.add_left_comm, Nat.add_comm]

theorem scanAux_encodeMany_badTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (visit : Nat → Bool)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → visit seq = true)
    (hcj : classify recordCrcOk junk = .badMagic) :
    scanAux recordCrcOk visit 0 0 none (encodeMany epoch flags rs ++ junk)
      = .err .badMagic := by
  rw [scanAux_encodeMany_none_gen epoch flags 0 0 visit rs junk hparse hpw hvisit]
  simp only [Nat.zero_add]
  exact scanAux_badMagic recordCrcOk visit (totalOf rs) rs.length (lastUniv none rs) junk hcj

theorem scanAux_encodeMany_shortTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (visit : Nat → Bool)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → visit seq = true)
    (hcj : classify recordCrcOk junk = .short) :
    scanAux recordCrcOk visit 0 0 none (encodeMany epoch flags rs ++ junk)
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true } := by
  rw [scanAux_encodeMany_none_gen epoch flags 0 0 visit rs junk hparse hpw hvisit]
  simp only [Nat.zero_add]
  exact scanAux_short recordCrcOk visit (totalOf rs) rs.length (lastUniv none rs) junk hcj

theorem scanAux_encodeMany_incompleteTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (visit : Nat → Bool)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → visit seq = true)
    (hcj : classify recordCrcOk junk = .incomplete) :
    scanAux recordCrcOk visit 0 0 none (encodeMany epoch flags rs ++ junk)
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true } := by
  rw [scanAux_encodeMany_none_gen epoch flags 0 0 visit rs junk hparse hpw hvisit]
  simp only [Nat.zero_add]
  exact scanAux_incomplete recordCrcOk visit (totalOf rs) rs.length (lastUniv none rs) junk hcj

theorem scanAux_encodeMany_checksumZeroTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (visit : Nat → Bool)
    (total : Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → visit seq = true)
    (hcj : classify recordCrcOk junk = .checksum total)
    (hz : allZero (junk.drop total) = true) :
    scanAux recordCrcOk visit 0 0 none (encodeMany epoch flags rs ++ junk)
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true } := by
  rw [scanAux_encodeMany_none_gen epoch flags 0 0 visit rs junk hparse hpw hvisit]
  simp only [Nat.zero_add]
  exact scanAux_checksum_zero recordCrcOk visit (totalOf rs) rs.length
    (lastUniv none rs) junk total hcj hz

theorem scanAux_encodeMany_checksumBadTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (visit : Nat → Bool)
    (total : Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → visit seq = true)
    (hcj : classify recordCrcOk junk = .checksum total)
    (hz : allZero (junk.drop total) = false) :
    scanAux recordCrcOk visit 0 0 none (encodeMany epoch flags rs ++ junk)
      = .err .checksum := by
  rw [scanAux_encodeMany_none_gen epoch flags 0 0 visit rs junk hparse hpw hvisit]
  simp only [Nat.zero_add]
  exact scanAux_checksum_nonzero recordCrcOk visit (totalOf rs) rs.length
    (lastUniv none rs) junk total hcj hz

theorem scanAux_encodeMany_visit (epoch flags used records : Nat) (last : Option Nat)
    (visit : Nat → Bool) (seq0 : Nat) (p0 : RecPayload)
    (t : List (Nat × RecPayload)) (tail : List Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ (seq0, p0) :: t →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hseqchk : ¬ (match last with
        | some l => decide (seq0 ≤ l)
        | none => false) = true)
    (hv0 : visit seq0 = false) :
    scanAux recordCrcOk visit used records last
        (encodeMany epoch flags ((seq0, p0) :: t) ++ tail)
      = .err .visit := by
  have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ tail
      = encodeRecord seq0 epoch flags p0 ++ (encodeMany epoch flags t ++ tail) := by
    simp [encodeMany, List.append_assoc]
  rw [hrest]
  have hp0 : parseRecord recordCrcOk
      (encodeRecord seq0 epoch flags p0 ++ (encodeMany epoch flags t ++ tail))
        = .ok (40 + payloadLen p0) seq0 :=
    hparse seq0 p0 _ (by simp)
  have hcls := classify_encode_append seq0 epoch flags p0 _ hp0
  exact scanAux_visit_false recordCrcOk visit used records last _
    (40 + payloadLen p0) seq0 hcls hseqchk hv0

theorem scanAux_encodeMany_badSequence (epoch flags used records : Nat) (last : Option Nat)
    (visit : Nat → Bool) (seq0 : Nat) (p0 : RecPayload)
    (t : List (Nat × RecPayload)) (tail : List Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ (seq0, p0) :: t →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hseqchk : (match last with
        | some l => decide (seq0 ≤ l)
        | none => false) = true) :
    scanAux recordCrcOk visit used records last
        (encodeMany epoch flags ((seq0, p0) :: t) ++ tail)
      = .err .badSequence := by
  have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ tail
      = encodeRecord seq0 epoch flags p0 ++ (encodeMany epoch flags t ++ tail) := by
    simp [encodeMany, List.append_assoc]
  rw [hrest]
  have hp0 : parseRecord recordCrcOk
      (encodeRecord seq0 epoch flags p0 ++ (encodeMany epoch flags t ++ tail))
        = .ok (40 + payloadLen p0) seq0 :=
    hparse seq0 p0 _ (by simp)
  have hcls := classify_encode_append seq0 epoch flags p0 _ hp0
  exact scanAux_badSequence recordCrcOk visit used records last _
    (40 + payloadLen p0) seq0 hcls hseqchk

/-! ### Wave 17: append feeds the N-record scan -/

theorem length_encodeMany (epoch flags : Nat) (rs : List (Nat × RecPayload)) :
    (encodeMany epoch flags rs).length = totalOf rs := by
  induction rs with
  | nil => rfl
  | cons h t ih =>
      obtain ⟨seq, p⟩ := h
      simp [encodeMany, totalOf, encode_length, ih, Nat.add_assoc]

theorem encodeMany_append_single (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (q : Nat × RecPayload) :
    encodeMany epoch flags (rs ++ [q])
      = encodeMany epoch flags rs ++ encodeRecord q.1 epoch flags q.2 := by
  induction rs with
  | nil =>
      exact (List.append_nil (encodeRecord q.1 epoch flags q.2)).trans
        (List.nil_append (encodeRecord q.1 epoch flags q.2)).symm
  | cons h t ih =>
      obtain ⟨seq, p⟩ := h
      change encodeRecord seq epoch flags p ++ encodeMany epoch flags (t ++ [q])
        = (encodeRecord seq epoch flags p ++ encodeMany epoch flags t)
            ++ encodeRecord q.1 epoch flags q.2
      rw [ih, List.append_assoc]

theorem lastUniv_append_single (last : Option Nat) (rs : List (Nat × RecPayload))
    (q : Nat × RecPayload) :
    lastUniv last (rs ++ [q]) = some q.1 := by
  induction rs generalizing last with
  | nil => rfl
  | cons h t ih =>
      obtain ⟨seq, p⟩ := h
      simp [lastUniv, ih]

theorem totalOf_append_single (rs : List (Nat × RecPayload)) (q : Nat × RecPayload) :
    totalOf (rs ++ [q]) = totalOf rs + (40 + payloadLen q.2) := by
  induction rs with
  | nil => simp [totalOf]
  | cons h t ih =>
      obtain ⟨seq, p⟩ := h
      simp [totalOf, ih, Nat.add_assoc]

theorem writeRecord_encodeMany (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (seq0 : Nat) (p : RecPayload) (k : Nat) :
    writeRecord (encodeMany epoch flags rs ++ List.replicate k 0)
        (encodeRecord seq0 epoch flags p) (totalOf rs)
      = encodeMany epoch flags (rs ++ [(seq0, p)]) ++
          List.replicate (k - (40 + payloadLen p)) 0 := by
  have hlenE := length_encodeMany epoch flags rs
  have hlenR := encode_length seq0 epoch flags p
  have hused_le : totalOf rs ≤ (encodeMany epoch flags rs).length := by
    rw [hlenE]
    omega
  have hdropZ : (encodeMany epoch flags rs ++ List.replicate k 0).drop (totalOf rs)
      = List.replicate k 0 := by
    rw [List.drop_append_of_le_length hused_le]
    rw [List.drop_eq_nil_of_le (as := encodeMany epoch flags rs) (i := totalOf rs)
      (by rw [hlenE]; omega)]
    simp
  unfold writeRecord
  rw [List.take_append_of_le_length hused_le]
  rw [List.take_of_length_le (by rw [hlenE]; omega)]
  rw [show totalOf rs + (encodeRecord seq0 epoch flags p).length
      = totalOf rs + (40 + payloadLen p) by rw [hlenR]]
  rw [show totalOf rs + (40 + payloadLen p)
      = (encodeMany epoch flags rs).length + (40 + payloadLen p) by rw [hlenE]]
  rw [List.drop_length_add_append, List.drop_replicate]
  rw [encodeMany_append_single, List.append_assoc]

theorem append_many_state (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (p : RecPayload) (k : Nat) (st : WriterState)
    (hbytes : st.bytes = encodeMany epoch flags rs ++ List.replicate k 0)
    (hused : st.used = totalOf rs)
    (hk : 40 + payloadLen p ≤ k)
    (hplmax : ¬ maxPayloadBytes < payloadLen p)
    (hpayload : payloadError flags p = none)
    (hnext64 : st.nextSeq < u64Max) :
    ∃ st', appendModel st epoch flags p = .ok st.nextSeq st' ∧
      st'.bytes = encodeMany epoch flags (rs ++ [(st.nextSeq, p)]) ++
        List.replicate (k - (40 + payloadLen p)) 0 ∧
      st'.used = totalOf (rs ++ [(st.nextSeq, p)]) ∧
      st'.nextSeq = st.nextSeq + 1 := by
  have hlenE : (encodeMany epoch flags rs).length = totalOf rs :=
    length_encodeMany epoch flags rs
  have hcap : ¬ st.bytes.length < st.used + (40 + payloadLen p) := by
    rw [hbytes, hused, List.length_append, hlenE, List.length_replicate]
    omega
  have happ : appendModel st epoch flags p = .ok st.nextSeq
      { bytes := writeRecord st.bytes (encodeRecord st.nextSeq epoch flags p) st.used
        used := st.used + (40 + payloadLen p), nextSeq := st.nextSeq + 1 } :=
    append_ok_spec hplmax hcap hpayload hnext64
  refine ⟨_, happ, ?_, ?_, ?_⟩
  · change writeRecord st.bytes (encodeRecord st.nextSeq epoch flags p) st.used
      = encodeMany epoch flags (rs ++ [(st.nextSeq, p)]) ++
          List.replicate (k - (40 + payloadLen p)) 0
    rw [hbytes, hused]
    exact writeRecord_encodeMany epoch flags rs st.nextSeq p k
  · change st.used + (40 + payloadLen p) = totalOf (rs ++ [(st.nextSeq, p)])
    rw [hused, totalOf_append_single]
  · rfl

theorem append_scan_step (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (p : RecPayload) (k : Nat) (st : WriterState)
    (hbytes : st.bytes = encodeMany epoch flags rs ++ List.replicate k 0)
    (hused : st.used = totalOf rs)
    (hk : 40 + payloadLen p ≤ k)
    (hplmax : ¬ maxPayloadBytes < payloadLen p)
    (hpayload : payloadError flags p = none)
    (hnext64 : st.nextSeq < u64Max)
    (hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ rs ++ [(st.nextSeq, p)] →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
      (rs ++ [(st.nextSeq, p)])) :
    ∃ st', appendModel st epoch flags p = .ok st.nextSeq st' ∧
      st'.used = totalOf (rs ++ [(st.nextSeq, p)]) ∧
      st'.nextSeq = st.nextSeq + 1 ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none st'.bytes =
        .ok { records := (rs ++ [(st.nextSeq, p)]).length,
              used := totalOf (rs ++ [(st.nextSeq, p)]),
              lastSeq := some st.nextSeq, tail := false } := by
  obtain ⟨st', happ, hb', hu', hn'⟩ :=
    append_many_state epoch flags rs p k st hbytes hused hk hplmax hpayload hnext64
  refine ⟨st', happ, hu', hn', ?_⟩
  rw [hb']
  rw [scanAux_encodeMany_zero epoch flags (rs ++ [(st.nextSeq, p)])
    (k - (40 + payloadLen p)) hparse hpw]
  rw [lastUniv_append_single]

/-! ### Wave 18: N consecutive appends and the resulting scan -/

/-- Pair payloads with consecutive sequence numbers starting at `n`. -/
def pairFrom (n : Nat) : List RecPayload → List (Nat × RecPayload)
  | [] => []
  | p :: ps => (n, p) :: pairFrom (n + 1) ps

/-- Sum of encoded record sizes (`40 + payloadLen`) over a payload list. -/
def sumPayloads : List RecPayload → Nat
  | [] => 0
  | p :: ps => (40 + payloadLen p) + sumPayloads ps

/-- Repeated appends; stops with `none` at the first rejected payload. -/
def appendAll (st : WriterState) (epoch flags : Nat) :
    List RecPayload → Option WriterState
  | [] => some st
  | p :: ps =>
      match appendModel st epoch flags p with
      | .ok _ st' => appendAll st' epoch flags ps
      | .err _ _ => none

theorem encodeMany_append (epoch flags : Nat) (xs ys : List (Nat × RecPayload)) :
    encodeMany epoch flags (xs ++ ys)
      = encodeMany epoch flags xs ++ encodeMany epoch flags ys := by
  induction xs with
  | nil => simp [encodeMany]
  | cons h t ih =>
      obtain ⟨seq, p⟩ := h
      simp [encodeMany, ih, List.append_assoc]

theorem totalOf_append (xs ys : List (Nat × RecPayload)) :
    totalOf (xs ++ ys) = totalOf xs + totalOf ys := by
  induction xs with
  | nil => simp [totalOf]
  | cons h t ih =>
      obtain ⟨seq, p⟩ := h
      simp [totalOf, ih, Nat.add_assoc]

theorem pairFrom_length (n : Nat) (ps : List RecPayload) :
    (pairFrom n ps).length = ps.length := by
  induction ps generalizing n with
  | nil => rfl
  | cons p ps ih => simp [pairFrom, ih]

theorem totalOf_pairFrom (n : Nat) (ps : List RecPayload) :
    totalOf (pairFrom n ps) = sumPayloads ps := by
  induction ps generalizing n with
  | nil => rfl
  | cons p ps ih => simp [pairFrom, totalOf, sumPayloads, ih]

theorem pairFrom_fst_ge (n : Nat) (ps : List RecPayload) (seq : Nat)
    (p : RecPayload) (h : (seq, p) ∈ pairFrom n ps) : n ≤ seq := by
  induction ps generalizing n with
  | nil => simp [pairFrom] at h
  | cons q qs ih =>
      simp [pairFrom] at h
      rcases h with ⟨hs, _⟩ | h
      · rw [hs]
        exact Nat.le_refl n
      · exact Nat.le_trans (Nat.le_succ n) (ih (n + 1) h)

theorem pairFrom_fst_lt (n : Nat) (ps : List RecPayload) (seq : Nat)
    (p : RecPayload) (h : (seq, p) ∈ pairFrom n ps) : seq < n + ps.length := by
  induction ps generalizing n with
  | nil => simp [pairFrom] at h
  | cons q qs ih =>
      simp [pairFrom] at h
      rcases h with ⟨hs, _⟩ | h
      · rw [hs]
        simp
      · have := ih (n + 1) h
        simp at this ⊢
        omega

theorem pairwise_pairFrom (n : Nat) (ps : List RecPayload) :
    List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) (pairFrom n ps) := by
  induction ps generalizing n with
  | nil => exact List.Pairwise.nil
  | cons p ps ih =>
      simp only [pairFrom]
      refine List.Pairwise.cons ?_ (ih (n + 1))
      intro b hb
      have hge := pairFrom_fst_ge (n + 1) ps b.1 b.2 hb
      show n < b.1
      omega

theorem lastUniv_pairFrom (last : Option Nat) (n : Nat) (ps : List RecPayload) :
    lastUniv last (pairFrom n ps)
      = match ps with
        | [] => last
        | _ => some (n + ps.length - 1) := by
  induction ps generalizing n last with
  | nil => rfl
  | cons p ps ih =>
      simp only [pairFrom, lastUniv]
      rw [ih (n := n + 1) (last := some n)]
      cases ps with
      | nil => simp
      | cons q qs =>
          simp only [List.length_cons]
          congr 1
          omega

theorem appendAll_state (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (ps : List RecPayload) (k : Nat) (st : WriterState)
    (hbytes : st.bytes = encodeMany epoch flags rs ++ List.replicate k 0)
    (hused : st.used = totalOf rs)
    (hk : sumPayloads ps ≤ k)
    (hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p)
    (hpayload : ∀ p ∈ ps, payloadError flags p = none)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max) :
    ∃ st', appendAll st epoch flags ps = some st' ∧
      st'.bytes = encodeMany epoch flags (rs ++ pairFrom st.nextSeq ps) ++
        List.replicate (k - sumPayloads ps) 0 ∧
      st'.used = totalOf (rs ++ pairFrom st.nextSeq ps) ∧
      st'.nextSeq = st.nextSeq + ps.length := by
  induction ps generalizing rs st k with
  | nil =>
      refine ⟨st, rfl, ?_, ?_, ?_⟩
      · simpa [pairFrom, sumPayloads] using hbytes
      · simpa [pairFrom, sumPayloads] using hused
      · simp
  | cons p ps ih =>
      have hk1 : 40 + payloadLen p ≤ k := by
        simp [sumPayloads] at hk
        omega
      have hk2 : sumPayloads ps ≤ k - (40 + payloadLen p) := by
        simp [sumPayloads] at hk
        omega
      have hnext1 : st.nextSeq < u64Max := by
        simp only [List.length_cons] at hnext64
        omega
      have hpl : ¬ maxPayloadBytes < payloadLen p := hplmax p (by simp)
      have hplrest : ∀ q ∈ ps, ¬ maxPayloadBytes < payloadLen q :=
        fun q hq => hplmax q (by simp [hq])
      have hpay : payloadError flags p = none := hpayload p (by simp)
      have hpayrest : ∀ q ∈ ps, payloadError flags q = none :=
        fun q hq => hpayload q (by simp [hq])
      obtain ⟨st1, happ1, hb1, hu1, hn1⟩ :=
        append_many_state epoch flags rs p k st hbytes hused hk1 hpl hpay hnext1
      have hnext1'' : st1.nextSeq + ps.length ≤ u64Max := by
        rw [hn1]
        simp only [List.length_cons] at hnext64
        omega
      obtain ⟨st2, hall2, hb2, hu2, hn2⟩ :=
        ih (rs := rs ++ [(st.nextSeq, p)]) (st := st1)
          (k := k - (40 + payloadLen p))
          hb1 hu1 hk2 hplrest hpayrest hnext1''
      have hpair : pairFrom st.nextSeq (p :: ps)
          = (st.nextSeq, p) :: pairFrom (st.nextSeq + 1) ps := rfl
      have hassoc : rs ++ (st.nextSeq, p) :: pairFrom (st.nextSeq + 1) ps
          = (rs ++ [(st.nextSeq, p)]) ++ pairFrom (st.nextSeq + 1) ps := by
        simp
      have hzeros : k - sumPayloads (p :: ps)
          = (k - (40 + payloadLen p)) - sumPayloads ps := by
        have hsum := hk
        simp [sumPayloads] at hsum ⊢
        omega
      refine ⟨st2, ?_, ?_, ?_, ?_⟩
      · unfold appendAll
        rw [happ1]
        exact hall2
      · have hb2' := hb2
        rw [hn1, encodeMany_append] at hb2'
        rw [hpair, hassoc, encodeMany_append, hzeros]
        exact hb2'
      · rw [hpair, hassoc, hu2, hn1]
      · rw [hn2, hn1]
        simp only [List.length_cons]
        omega

theorem appendAll_scan (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (ps : List RecPayload) (k : Nat) (st : WriterState)
    (hbytes : st.bytes = encodeMany epoch flags rs ++ List.replicate k 0)
    (hused : st.used = totalOf rs)
    (hk : sumPayloads ps ≤ k)
    (hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p)
    (hpayload : ∀ p ∈ ps, payloadError flags p = none)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max)
    (hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ rs ++ pairFrom st.nextSeq ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
      (rs ++ pairFrom st.nextSeq ps)) :
    ∃ st', appendAll st epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none st'.bytes =
        .ok { records := (rs ++ pairFrom st.nextSeq ps).length,
              used := totalOf (rs ++ pairFrom st.nextSeq ps),
              lastSeq := lastUniv none (rs ++ pairFrom st.nextSeq ps),
              tail := false } := by
  obtain ⟨st', hall, hb', _, _⟩ := appendAll_state epoch flags rs ps k st
    hbytes hused hk hplmax hpayload hnext64
  refine ⟨st', hall, ?_⟩
  rw [hb']
  exact scanAux_encodeMany_zero epoch flags (rs ++ pairFrom st.nextSeq ps)
    (k - sumPayloads ps) hparse hpw

theorem appendAll_fresh_scan (epoch flags : Nat) (ps : List RecPayload)
    (k n0 : Nat)
    (hk : sumPayloads ps ≤ k)
    (hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p)
    (hpayload : ∀ p ∈ ps, payloadError flags p = none)
    (hnext64 : n0 + ps.length ≤ u64Max)
    (hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom n0 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq) :
    ∃ st', appendAll { bytes := List.replicate k 0, used := 0, nextSeq := n0 }
        epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none st'.bytes =
        .ok { records := ps.length, used := sumPayloads ps,
              lastSeq := lastUniv none (pairFrom n0 ps), tail := false } := by
  obtain ⟨st', hall, hb', _, _⟩ :=
    appendAll_state epoch flags [] ps k
      { bytes := List.replicate k 0, used := 0, nextSeq := n0 }
      (by simp [encodeMany]) rfl hk hplmax hpayload hnext64
  refine ⟨st', hall, ?_⟩
  rw [hb']
  have hscan := scanAux_encodeMany_zero epoch flags (pairFrom n0 ps)
    (k - sumPayloads ps) hparse (pairwise_pairFrom n0 ps)
  simpa only [List.nil_append, pairFrom_length, totalOf_pairFrom] using hscan

/-! ### Wave 19: payload validity discharges the append/scan premises -/

/-- Encoder-side well-formedness of a payload: fits `maxPayloadBytes`, carries
    byte-sized data, and satisfies the kind-specific field constraints that
    `shapeValid` and `payloadError` check. -/
def payloadValid (p : RecPayload) : Prop :=
  payloadLen p ≤ maxPayloadBytes ∧
  (∀ b ∈ dataOf p, b < 256) ∧
  match p with
  | .effect _ _ _ data => data.length ≤ maxDataBytes
  | .result _ _ _ _ data => data.length ≤ maxDataBytes
  | .ack cookie nextSeq =>
      cookie < 2 ^ 64 ∧ cookie ≠ 0 ∧ nextSeq < 2 ^ 64 ∧ nextSeq ≠ 0
  | _ => True

theorem shapeValid_encode_append (seq epoch flags : Nat) (p : RecPayload)
    (rest : List Nat) (h : payloadValid p) :
    shapeValid (encodeRecord seq epoch flags p ++ rest) = true := by
  obtain ⟨_, _, hk⟩ := h
  cases p with
  | «instance» pe ns => exact shapeValid_instance_append seq epoch flags pe ns rest
  | admit c r o f a => exact shapeValid_admit_append seq epoch flags c r o f a rest
  | effect c r eh data =>
      exact shapeValid_effect_append seq epoch flags c r eh data rest hk
  | result c r st rh data =>
      exact shapeValid_result_append seq epoch flags c r st rh data rest hk
  | ack c n =>
      obtain ⟨hc, hcn, hn, hnn⟩ := hk
      exact shapeValid_ack_append seq epoch flags c n rest hc hcn hn hnn

theorem payloadError_none_of_valid (flags : Nat) (p : RecPayload)
    (hflags : flags ≤ 1) (h : payloadValid p) :
    payloadError flags p = none := by
  obtain ⟨_, _, hp⟩ := h
  unfold payloadError
  rw [ite_eq_right (by omega : ¬ 1 < flags)]
  cases p with
  | «instance» pe ns => rfl
  | admit c r o f a => rfl
  | effect c r eh data =>
      dsimp only at hp ⊢
      rw [ite_eq_right (by omega : ¬ maxDataBytes < data.length)]
  | result c r st rh data =>
      dsimp only at hp ⊢
      rw [ite_eq_right (by omega : ¬ maxDataBytes < data.length)]
  | ack c n =>
      dsimp only at hp ⊢
      obtain ⟨_, hcn, _, hnn⟩ := hp
      rw [ite_eq_right (by
        intro hz
        rcases hz with hz | hz
        · exact hcn hz
        · exact hnn hz)]

theorem pairFrom_mem_snd (n : Nat) (ps : List RecPayload) (seq : Nat)
    (p : RecPayload) (h : (seq, p) ∈ pairFrom n ps) : p ∈ ps := by
  induction ps generalizing n with
  | nil => simp [pairFrom] at h
  | cons q qs ih =>
      simp [pairFrom] at h
      rcases h with ⟨_, hp⟩ | h
      · rw [hp]
        simp
      · exact List.mem_cons_of_mem q (ih (n + 1) h)

theorem parseRecord_encode_valid_append (seq epoch flags : Nat)
    (p : RecPayload) (rest : List Nat)
    (hflags : flags ≤ 1) (h : payloadValid p) (hseq : seq < 2 ^ 64) :
    parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ rest)
      = .ok (40 + payloadLen p) seq := by
  have hshape := shapeValid_encode_append seq epoch flags p rest h
  obtain ⟨hmax, hd, _⟩ := h
  have hpl32 : payloadLen p < 2 ^ 32 := by
    have : maxPayloadBytes = 4116 := rfl
    omega
  exact parseRecord_encode_append seq epoch flags p rest hflags hpl32 hmax
    (kindByte_lt p) hd hseq hshape

theorem appendAll_valid_scan (epoch flags : Nat) (ps : List RecPayload)
    (k n0 : Nat)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ k)
    (hvalid : ∀ p ∈ ps, payloadValid p)
    (hnext64 : n0 + ps.length ≤ u64Max) :
    ∃ st', appendAll { bytes := List.replicate k 0, used := 0, nextSeq := n0 }
        epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none st'.bytes =
        .ok { records := ps.length, used := sumPayloads ps,
              lastSeq := lastUniv none (pairFrom n0 ps), tail := false } := by
  refine appendAll_fresh_scan epoch flags ps k n0 hk ?_ ?_ hnext64 ?_
  · intro p hp
    have hle : payloadLen p ≤ maxPayloadBytes := (hvalid p hp).1
    omega
  · intro p hp
    exact payloadError_none_of_valid flags p hflags (hvalid p hp)
  · intro seq q tail hmem
    have hq : q ∈ ps := pairFrom_mem_snd n0 ps seq q hmem
    have hlt : seq < n0 + ps.length := pairFrom_fst_lt n0 ps seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalid q hq) hseq

theorem appendAll_valid_state_scan (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (ps : List RecPayload) (k : Nat)
    (st : WriterState)
    (hbytes : st.bytes = encodeMany epoch flags rs ++ List.replicate k 0)
    (hused : st.used = totalOf rs)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ k)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max)
    (hrsValid : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      payloadValid p ∧ seq < 2 ^ 64)
    (hrsSeq : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → seq < st.nextSeq)
    (hrsPw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    ∃ st', appendAll st epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none st'.bytes =
        .ok { records := (rs ++ pairFrom st.nextSeq ps).length,
              used := totalOf (rs ++ pairFrom st.nextSeq ps),
              lastSeq := lastUniv none (rs ++ pairFrom st.nextSeq ps),
              tail := false } := by
  refine appendAll_scan epoch flags rs ps k st hbytes hused hk ?_ ?_ hnext64 ?_ ?_
  · intro p hp
    have hle : payloadLen p ≤ maxPayloadBytes := (hvalidPs p hp).1
    omega
  · intro p hp
    exact payloadError_none_of_valid flags p hflags (hvalidPs p hp)
  · intro seq q tail hmem
    rcases List.mem_append.mp hmem with h | h
    · obtain ⟨hv, hs⟩ := hrsValid seq q h
      exact parseRecord_encode_valid_append seq epoch flags q tail hflags hv hs
    · have hq : q ∈ ps := pairFrom_mem_snd st.nextSeq ps seq q h
      have hlt : seq < st.nextSeq + ps.length :=
        pairFrom_fst_lt st.nextSeq ps seq q h
      have hseq : seq < 2 ^ 64 := by
        have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
        omega
      exact parseRecord_encode_valid_append seq epoch flags q tail hflags
        (hvalidPs q hq) hseq
  · refine List.pairwise_append.mpr ⟨hrsPw, pairwise_pairFrom st.nextSeq ps, ?_⟩
    intro a ha b hb
    have ha' : a.1 < st.nextSeq := hrsSeq a.1 a.2 ha
    have hb' : st.nextSeq ≤ b.1 := pairFrom_fst_ge st.nextSeq ps b.1 b.2 hb
    show a.1 < b.1
    omega

/-! ### Wave 20: canonical state behind a preserved prefix (segment header) -/

theorem writeRecord_prefix (pre bs rec : List Nat) (start : Nat) :
    writeRecord (pre ++ bs) rec (pre.length + start)
      = pre ++ writeRecord bs rec start := by
  unfold writeRecord
  have htake : (pre ++ bs).take (pre.length + start) = pre ++ bs.take start := by
    rw [List.take_append, Nat.add_sub_cancel_left,
      List.take_of_length_le (by omega : pre.length ≤ pre.length + start)]
  have hdrop : (pre ++ bs).drop (pre.length + start + rec.length)
      = bs.drop (start + rec.length) := by
    rw [show pre.length + start + rec.length
        = pre.length + (start + rec.length) by omega]
    exact List.drop_length_add_append (start + rec.length)
  rw [htake, hdrop, List.append_assoc]

theorem writeRecord_prefix_encodeMany (pre : List Nat) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (seq0 : Nat) (p : RecPayload) (k : Nat) :
    writeRecord (pre ++ (encodeMany epoch flags rs ++ List.replicate k 0))
        (encodeRecord seq0 epoch flags p) (pre.length + totalOf rs)
      = pre ++ (encodeMany epoch flags (rs ++ [(seq0, p)]) ++
          List.replicate (k - (40 + payloadLen p)) 0) := by
  rw [writeRecord_prefix pre _ _ _, writeRecord_encodeMany]

theorem append_many_state_pre (pre : List Nat) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (p : RecPayload) (k : Nat)
    (st : WriterState)
    (hbytes : st.bytes = pre ++ (encodeMany epoch flags rs ++
      List.replicate k 0))
    (hused : st.used = pre.length + totalOf rs)
    (hk : 40 + payloadLen p ≤ k)
    (hplmax : ¬ maxPayloadBytes < payloadLen p)
    (hpayload : payloadError flags p = none)
    (hnext64 : st.nextSeq < u64Max) :
    ∃ st', appendModel st epoch flags p = .ok st.nextSeq st' ∧
      st'.bytes = pre ++ (encodeMany epoch flags (rs ++ [(st.nextSeq, p)]) ++
        List.replicate (k - (40 + payloadLen p)) 0) ∧
      st'.used = pre.length + totalOf (rs ++ [(st.nextSeq, p)]) ∧
      st'.nextSeq = st.nextSeq + 1 := by
  have hlenE : (encodeMany epoch flags rs).length = totalOf rs :=
    length_encodeMany epoch flags rs
  have hcap : ¬ st.bytes.length < st.used + (40 + payloadLen p) := by
    rw [hbytes, hused, List.length_append, List.length_append, hlenE,
      List.length_replicate]
    omega
  have happ : appendModel st epoch flags p = .ok st.nextSeq
      { bytes := writeRecord st.bytes (encodeRecord st.nextSeq epoch flags p) st.used
        used := st.used + (40 + payloadLen p), nextSeq := st.nextSeq + 1 } :=
    append_ok_spec hplmax hcap hpayload hnext64
  refine ⟨_, happ, ?_, ?_, ?_⟩
  · change writeRecord st.bytes (encodeRecord st.nextSeq epoch flags p) st.used
      = pre ++ (encodeMany epoch flags (rs ++ [(st.nextSeq, p)]) ++
          List.replicate (k - (40 + payloadLen p)) 0)
    rw [hbytes, hused]
    exact writeRecord_prefix_encodeMany pre epoch flags rs st.nextSeq p k
  · change st.used + (40 + payloadLen p)
      = pre.length + totalOf (rs ++ [(st.nextSeq, p)])
    rw [hused, totalOf_append_single, Nat.add_assoc]
  · rfl

theorem appendAll_state_pre (pre : List Nat) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (ps : List RecPayload) (k : Nat)
    (st : WriterState)
    (hbytes : st.bytes = pre ++ (encodeMany epoch flags rs ++
      List.replicate k 0))
    (hused : st.used = pre.length + totalOf rs)
    (hk : sumPayloads ps ≤ k)
    (hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p)
    (hpayload : ∀ p ∈ ps, payloadError flags p = none)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max) :
    ∃ st', appendAll st epoch flags ps = some st' ∧
      st'.bytes = pre ++ (encodeMany epoch flags
          (rs ++ pairFrom st.nextSeq ps) ++
        List.replicate (k - sumPayloads ps) 0) ∧
      st'.used = pre.length + totalOf (rs ++ pairFrom st.nextSeq ps) ∧
      st'.nextSeq = st.nextSeq + ps.length := by
  induction ps generalizing rs st k with
  | nil =>
      refine ⟨st, rfl, ?_, ?_, ?_⟩
      · simpa [pairFrom, sumPayloads] using hbytes
      · simpa [pairFrom, sumPayloads] using hused
      · simp
  | cons p ps ih =>
      have hk1 : 40 + payloadLen p ≤ k := by
        simp [sumPayloads] at hk
        omega
      have hk2 : sumPayloads ps ≤ k - (40 + payloadLen p) := by
        simp [sumPayloads] at hk
        omega
      have hnext1 : st.nextSeq < u64Max := by
        simp only [List.length_cons] at hnext64
        omega
      have hpl : ¬ maxPayloadBytes < payloadLen p := hplmax p (by simp)
      have hplrest : ∀ q ∈ ps, ¬ maxPayloadBytes < payloadLen q :=
        fun q hq => hplmax q (by simp [hq])
      have hpay : payloadError flags p = none := hpayload p (by simp)
      have hpayrest : ∀ q ∈ ps, payloadError flags q = none :=
        fun q hq => hpayload q (by simp [hq])
      obtain ⟨st1, happ1, hb1, hu1, hn1⟩ :=
        append_many_state_pre pre epoch flags rs p k st hbytes hused hk1
          hpl hpay hnext1
      have hnext1'' : st1.nextSeq + ps.length ≤ u64Max := by
        rw [hn1]
        simp only [List.length_cons] at hnext64
        omega
      obtain ⟨st2, hall2, hb2, hu2, hn2⟩ :=
        ih (rs := rs ++ [(st.nextSeq, p)]) (st := st1)
          (k := k - (40 + payloadLen p))
          hb1 hu1 hk2 hplrest hpayrest hnext1''
      have hpair : pairFrom st.nextSeq (p :: ps)
          = (st.nextSeq, p) :: pairFrom (st.nextSeq + 1) ps := rfl
      have hassoc : rs ++ (st.nextSeq, p) :: pairFrom (st.nextSeq + 1) ps
          = (rs ++ [(st.nextSeq, p)]) ++ pairFrom (st.nextSeq + 1) ps := by
        simp
      have hzeros : k - sumPayloads (p :: ps)
          = (k - (40 + payloadLen p)) - sumPayloads ps := by
        have hsum := hk
        simp [sumPayloads] at hsum ⊢
        omega
      refine ⟨st2, ?_, ?_, ?_, ?_⟩
      · unfold appendAll
        rw [happ1]
        exact hall2
      · have hb2' := hb2
        rw [hn1, encodeMany_append] at hb2'
        rw [hpair, hassoc, encodeMany_append, hzeros]
        exact hb2'
      · rw [hpair, hassoc, hu2, hn1]
      · rw [hn2, hn1]
        simp only [List.length_cons]
        omega

theorem appendAll_scan_pre (pre : List Nat) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (ps : List RecPayload) (k : Nat)
    (st : WriterState)
    (hbytes : st.bytes = pre ++ (encodeMany epoch flags rs ++
      List.replicate k 0))
    (hused : st.used = pre.length + totalOf rs)
    (hk : sumPayloads ps ≤ k)
    (hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p)
    (hpayload : ∀ p ∈ ps, payloadError flags p = none)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max)
    (hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ rs ++ pairFrom st.nextSeq ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
      (rs ++ pairFrom st.nextSeq ps)) :
    ∃ st', appendAll st epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none (st'.bytes.drop pre.length) =
        .ok { records := (rs ++ pairFrom st.nextSeq ps).length,
              used := totalOf (rs ++ pairFrom st.nextSeq ps),
              lastSeq := lastUniv none (rs ++ pairFrom st.nextSeq ps),
              tail := false } := by
  obtain ⟨st', hall, hb', _, _⟩ := appendAll_state_pre pre epoch flags rs ps k
    st hbytes hused hk hplmax hpayload hnext64
  refine ⟨st', hall, ?_⟩
  rw [hb', List.drop_left]
  exact scanAux_encodeMany_zero epoch flags (rs ++ pairFrom st.nextSeq ps)
    (k - sumPayloads ps) hparse hpw

theorem appendAll_valid_scan_pre (pre : List Nat) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (ps : List RecPayload) (k : Nat)
    (st : WriterState)
    (hbytes : st.bytes = pre ++ (encodeMany epoch flags rs ++
      List.replicate k 0))
    (hused : st.used = pre.length + totalOf rs)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ k)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max)
    (hrsValid : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      payloadValid p ∧ seq < 2 ^ 64)
    (hrsSeq : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → seq < st.nextSeq)
    (hrsPw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    ∃ st', appendAll st epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none (st'.bytes.drop pre.length) =
        .ok { records := (rs ++ pairFrom st.nextSeq ps).length,
              used := totalOf (rs ++ pairFrom st.nextSeq ps),
              lastSeq := lastUniv none (rs ++ pairFrom st.nextSeq ps),
              tail := false } := by
  refine appendAll_scan_pre pre epoch flags rs ps k st hbytes hused hk ?_ ?_
    hnext64 ?_ ?_
  · intro p hp
    have hle : payloadLen p ≤ maxPayloadBytes := (hvalidPs p hp).1
    omega
  · intro p hp
    exact payloadError_none_of_valid flags p hflags (hvalidPs p hp)
  · intro seq q tail hmem
    rcases List.mem_append.mp hmem with h | h
    · obtain ⟨hv, hs⟩ := hrsValid seq q h
      exact parseRecord_encode_valid_append seq epoch flags q tail hflags hv hs
    · have hq : q ∈ ps := pairFrom_mem_snd st.nextSeq ps seq q h
      have hlt : seq < st.nextSeq + ps.length :=
        pairFrom_fst_lt st.nextSeq ps seq q h
      have hseq : seq < 2 ^ 64 := by
        have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
        omega
      exact parseRecord_encode_valid_append seq epoch flags q tail hflags
        (hvalidPs q hq) hseq
  · refine List.pairwise_append.mpr ⟨hrsPw, pairwise_pairFrom st.nextSeq ps, ?_⟩
    intro a ha b hb
    have ha' : a.1 < st.nextSeq := hrsSeq a.1 a.2 ha
    have hb' : st.nextSeq ≤ b.1 := pairFrom_fst_ge st.nextSeq ps b.1 b.2 hb
    show a.1 < b.1
    omega

/-! ### Wave 21: reopening a canonical segment connects to the prefix state -/

theorem parseHeader_encode_prefix (h : SegmentHeader) (rest : List Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) (hmin : segmentHeaderBytes ≤ h.segmentBytes) :
    parseHeader segmentHeaderCrcOk (encodeSegmentHeader h ++ rest) = .ok h := by
  have hlen := encodeSegmentHeader_length h
  have hblen : ¬ (encodeSegmentHeader h ++ rest).length < segmentHeaderBytes := by
    rw [List.length_append, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hm : readU32 (encodeSegmentHeader h ++ rest) 0 = segmentMagic := by
    rw [readU32_append_left _ _ 0 (by rw [hlen]; omega), readU32_encode_0]
  have hv : readU16 (encodeSegmentHeader h ++ rest) 4 = segmentVersion := by
    rw [readU16_append_left _ _ 4 (by rw [hlen]; omega), readU16_encode_4]
  have hh : readU16 (encodeSegmentHeader h ++ rest) 6 = segmentHeaderBytes := by
    rw [readU16_append_left _ _ 6 (by rw [hlen]; omega), readU16_encode_6]
  have hc : segmentHeaderCrcOk
      ((encodeSegmentHeader h ++ rest).take segmentHeaderBytes) = true := by
    have htake : (encodeSegmentHeader h ++ rest).take segmentHeaderBytes
        = encodeSegmentHeader h := by
      change (encodeSegmentHeader h ++ rest).take 32 = encodeSegmentHeader h
      rw [← hlen]
      rw [List.take_append_of_le_length (Nat.le_refl _)]
      exact List.take_length
    rw [htake]
    exact segmentHeaderCrcOk_encode h
  have hsrv : readU64 (encodeSegmentHeader h ++ rest) 8 = h.serviceName := by
    rw [readU64_append_left _ _ 8 (by rw [hlen]; omega), readU64_encode_8,
      Nat.mod_eq_of_lt hs]
  have hep : readU32 (encodeSegmentHeader h ++ rest) 16 = h.instanceEpoch := by
    rw [readU32_append_left _ _ 16 (by rw [hlen]; omega), readU32_encode_16,
      Nat.mod_eq_of_lt he]
  have hsb : readU32 (encodeSegmentHeader h ++ rest) 24 = h.segmentBytes := by
    rw [readU32_append_left _ _ 24 (by rw [hlen]; omega), readU32_encode_24,
      Nat.mod_eq_of_lt hb]
  have hfloor : ¬ readU32 (encodeSegmentHeader h ++ rest) 24 < segmentHeaderBytes := by
    rw [hsb]
    exact Nat.not_lt.mpr hmin
  unfold parseHeader
  rw [ite_eq_right hblen,
      ite_eq_right (by rw [hm]; simp [segmentMagic]),
      ite_eq_right (by rw [hv]; simp [segmentVersion]),
      ite_eq_right (by rw [hh]; simp [segmentHeaderBytes]),
      ite_eq_left hc,
      ite_eq_right hfloor,
      hsrv, hep, hsb]

theorem recordArea_append_canon (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes) :
    recordArea h.segmentBytes
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0))
      = encodeMany epoch flags rs ++ List.replicate k 0 := by
  have hlen := encodeSegmentHeader_length h
  have hbslen : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)).length
      = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  unfold recordArea
  rw [List.take_of_length_le (Nat.le_of_eq hbslen)]
  change List.drop 32 (encodeSegmentHeader h ++
    (encodeMany epoch flags rs ++ List.replicate k 0))
      = encodeMany epoch flags rs ++ List.replicate k 0
  rw [← hlen]
  exact List.drop_left

theorem openSegment_ok_canon (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0))
      = .ok next (segmentHeaderBytes + totalOf rs)
          (encodeSegmentHeader h ++
            (encodeMany epoch flags rs ++ List.replicate k 0)) := by
  have hlen := encodeSegmentHeader_length h
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hhdr := parseHeader_encode_prefix h
    (encodeMany epoch flags rs ++ List.replicate k 0) hs he hb hmin
  have hfit : ¬ (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)).length
      < h.segmentBytes := by
    rw [List.length_append, hcap]
    exact Nat.lt_irrefl _
  have hscan : scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0)))
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := false } := by
    rw [recordArea_append_canon h epoch flags rs k hcap]
    exact scanAux_encodeMany_zero epoch flags rs k hparse hpw
  have hopen := openSegment_ok_spec recordCrcOk segmentHeaderCrcOk
    (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) h
    { records := rs.length, used := totalOf rs,
      lastSeq := lastUniv none rs, tail := false }
    next hhdr hfit hscan hnext
  simpa using hopen

theorem reopen_append_scan (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (ps : List RecPayload) (k : Nat)
    (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ k)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : next + ps.length ≤ u64Max)
    (hrsValid : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      payloadValid p ∧ seq < 2 ^ 64)
    (hrsSeq : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → seq < next)
    (hrsPw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    ∃ st',
      openSegmentModel recordCrcOk segmentHeaderCrcOk
          (encodeSegmentHeader h ++
            (encodeMany epoch flags rs ++ List.replicate k 0))
        = .ok next (segmentHeaderBytes + totalOf rs)
            (encodeSegmentHeader h ++
              (encodeMany epoch flags rs ++ List.replicate k 0)) ∧
      appendAll
          { bytes := encodeSegmentHeader h ++
              (encodeMany epoch flags rs ++ List.replicate k 0),
            used := segmentHeaderBytes + totalOf rs,
            nextSeq := next }
          epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none
          (st'.bytes.drop segmentHeaderBytes)
        = .ok { records := (rs ++ pairFrom next ps).length,
                used := totalOf (rs ++ pairFrom next ps),
                lastSeq := lastUniv none (rs ++ pairFrom next ps),
                tail := false } := by
  have hparseRs : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq := by
    intro seq p tail hmem
    obtain ⟨hv, hseq⟩ := hrsValid seq p hmem
    exact parseRecord_encode_valid_append seq epoch flags p tail hflags hv hseq
  have hopen := openSegment_ok_canon h epoch flags rs k next hs he hb hcap
    hnext hparseRs hrsPw
  have hused : segmentHeaderBytes + totalOf rs
      = (encodeSegmentHeader h).length + totalOf rs := by
    rw [encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
  obtain ⟨st', hall, hscan⟩ :=
    appendAll_valid_scan_pre (encodeSegmentHeader h) epoch flags rs ps k
      { bytes := encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0),
        used := segmentHeaderBytes + totalOf rs,
        nextSeq := next }
      rfl hused hflags hk hvalidPs hnext64 hrsValid hrsSeq hrsPw
  refine ⟨st', hopen, hall, ?_⟩
  rw [encodeSegmentHeader_length] at hscan
  exact hscan

/-! ### Wave 22: rejection path of consecutive appends -/

/-- Repeated appends keeping the state and error at the first rejection. -/
def appendAllTry (st : WriterState) (epoch flags : Nat) :
    List RecPayload → WriterState × Option AppendError
  | [] => (st, none)
  | p :: ps =>
      match appendModel st epoch flags p with
      | .ok _ st' => appendAllTry st' epoch flags ps
      | .err e st' => (st', some e)

theorem appendAllTry_cons_ok (epoch flags : Nat) (st st1 : WriterState)
    (seq : Nat) (p : RecPayload) (ps : List RecPayload)
    (h : appendModel st epoch flags p = .ok seq st1) :
    appendAllTry st epoch flags (p :: ps) = appendAllTry st1 epoch flags ps := by
  change (match appendModel st epoch flags p with
      | .ok _ st' => appendAllTry st' epoch flags ps
      | .err e st' => (st', some e))
    = appendAllTry st1 epoch flags ps
  rw [h]

theorem appendAllTry_cons_err (epoch flags : Nat) (st st1 : WriterState)
    (e : AppendError) (p : RecPayload) (ps : List RecPayload)
    (h : appendModel st epoch flags p = .err e st1) :
    appendAllTry st epoch flags (p :: ps) = (st1, some e) := by
  change (match appendModel st epoch flags p with
      | .ok _ st' => appendAllTry st' epoch flags ps
      | .err e st' => (st', some e))
    = (st1, some e)
  rw [h]

theorem appendAllTry_none_iff (epoch flags : Nat) (ps : List RecPayload)
    (st st' : WriterState) :
    appendAllTry st epoch flags ps = (st', none) ↔
      appendAll st epoch flags ps = some st' := by
  induction ps generalizing st st' with
  | nil => simp [appendAllTry, appendAll]
  | cons p ps ih =>
      change (match appendModel st epoch flags p with
          | .ok _ st1 => appendAllTry st1 epoch flags ps
          | .err e st1 => (st1, some e)) = (st', none) ↔
        (match appendModel st epoch flags p with
          | .ok _ st1 => appendAll st1 epoch flags ps
          | .err _ _ => none) = some st'
      cases appendModel st epoch flags p with
      | ok seq st1 =>
          dsimp only
          exact ih st1 st'
      | err e st1 =>
          dsimp only
          simp

theorem appendAll_none_iff_try (epoch flags : Nat) (ps : List RecPayload)
    (st : WriterState) :
    appendAll st epoch flags ps = none ↔
      ∃ st' e, appendAllTry st epoch flags ps = (st', some e) := by
  induction ps generalizing st with
  | nil => simp [appendAll, appendAllTry]
  | cons p ps ih =>
      change (match appendModel st epoch flags p with
          | .ok _ st1 => appendAll st1 epoch flags ps
          | .err _ _ => none) = none ↔
        ∃ st' e, (match appendModel st epoch flags p with
          | .ok _ st1 => appendAllTry st1 epoch flags ps
          | .err e st1 => (st1, some e)) = (st', some e)
      cases appendModel st epoch flags p with
      | ok seq st1 =>
          dsimp only
          exact ih st1
      | err e st1 =>
          dsimp only
          simp

theorem appendAll_append (epoch flags : Nat) (xs ys : List RecPayload)
    (st : WriterState) :
    appendAll st epoch flags (xs ++ ys)
      = match appendAll st epoch flags xs with
        | some stx => appendAll stx epoch flags ys
        | none => none := by
  induction xs generalizing st with
  | nil => simp [appendAll]
  | cons a xs ih =>
      rw [List.cons_append]
      change (match appendModel st epoch flags a with
          | .ok _ st1 => appendAll st1 epoch flags (xs ++ ys)
          | .err _ _ => none)
        = (match
            (match appendModel st epoch flags a with
              | .ok _ st1 => appendAll st1 epoch flags xs
              | .err _ _ => none) with
          | some stx => appendAll stx epoch flags ys
          | none => none)
      cases appendModel st epoch flags a with
      | ok seq st1 =>
          dsimp only
          exact ih st1
      | err e st1 =>
          dsimp only

theorem appendAllTry_append_success (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (ys : List RecPayload)
    (h : appendAll st epoch flags xs = some stx) :
    appendAllTry st epoch flags (xs ++ ys)
      = appendAllTry stx epoch flags ys := by
  induction xs generalizing st with
  | nil =>
      change some st = some stx at h
      injection h with hst
      rw [hst]
      rfl
  | cons a xs ih =>
      unfold appendAll at h
      cases hmod : appendModel st epoch flags a with
      | ok seq st1 =>
          rw [hmod] at h
          dsimp only at h
          rw [List.cons_append]
          change (match appendModel st epoch flags a with
              | .ok _ st1 => appendAllTry st1 epoch flags (xs ++ ys)
              | .err e st1 => (st1, some e))
            = appendAllTry stx epoch flags ys
          rw [hmod]
          exact ih st1 h
      | err e st1 =>
          rw [hmod] at h
          dsimp only at h
          cases h

theorem appendAllTry_reject_after_success (epoch flags : Nat)
    (xs : List RecPayload) (st stx stp : WriterState) (p : RecPayload)
    (e : AppendError)
    (hxs : appendAll st epoch flags xs = some stx)
    (hp : appendModel stx epoch flags p = .err e stp) :
    appendAllTry st epoch flags (xs ++ [p]) = (stp, some e) ∧
      appendAll st epoch flags (xs ++ [p]) = none := by
  have htry := appendAllTry_append_success epoch flags xs st stx [p] hxs
  have hcons : appendAllTry stx epoch flags [p] = (stp, some e) :=
    appendAllTry_cons_err epoch flags stx stp e p [] hp
  have hnone : appendAll stx epoch flags [p] = none := by
    change (match appendModel stx epoch flags p with
      | .ok _ st' => appendAll st' epoch flags []
      | .err _ _ => none) = none
    rw [hp]
  refine ⟨by rw [htry, hcons], ?_⟩
  rw [appendAll_append, hxs]
  exact hnone

/-! ### Wave 23: format, consecutive appends and the scan lifecycle -/

/-- Buffer contents after `WalWriter::format`: zeroed up to `capacity`, the
    encoded segment header at the front, and any suffix past capacity kept. -/
def formattedBytes (capacity : Nat) (bs : List Nat) (h : SegmentHeader) : List Nat :=
  encodeSegmentHeader h ++ List.replicate (capacity - segmentHeaderBytes) 0 ++
    bs.drop capacity

/-- Mirror of `WalWriter::format`: returns the formatted state or `none` for
    an out-of-range capacity. -/
def formatModel (bs : List Nat) (h : SegmentHeader) : Option WriterState :=
  if h.segmentBytes < segmentHeaderBytes ∨ bs.length < h.segmentBytes then none
  else some
    { bytes := formattedBytes h.segmentBytes bs h
      used := segmentHeaderBytes
      nextSeq := 1 }

theorem formattedBytes_eq (bs : List Nat) (h : SegmentHeader)
    (hlen : bs.length = h.segmentBytes) :
    formattedBytes h.segmentBytes bs h
      = encodeSegmentHeader h ++
          List.replicate (h.segmentBytes - segmentHeaderBytes) 0 := by
  unfold formattedBytes
  rw [← hlen, List.drop_eq_nil_of_le (Nat.le_refl _), List.append_nil]

theorem formattedBytes_length (bs : List Nat) (h : SegmentHeader)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes) :
    (formattedBytes h.segmentBytes bs h).length = bs.length := by
  rw [formattedBytes_eq bs h hlen, hlen]
  rw [List.length_append, encodeSegmentHeader_length, List.length_replicate]
  simp only [segmentHeaderBytes] at hmin ⊢
  omega

theorem formatModel_badCapacity (bs : List Nat) (h : SegmentHeader)
    (hbad : h.segmentBytes < segmentHeaderBytes ∨ bs.length < h.segmentBytes) :
    formatModel bs h = none := by
  unfold formatModel
  rw [ite_eq_left hbad]

theorem formatModel_ok (bs : List Nat) (h : SegmentHeader)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes) :
    formatModel bs h = some
      { bytes := encodeSegmentHeader h ++
          List.replicate (h.segmentBytes - segmentHeaderBytes) 0,
        used := segmentHeaderBytes, nextSeq := 1 } := by
  have hnot : ¬ (h.segmentBytes < segmentHeaderBytes ∨
      bs.length < h.segmentBytes) := by
    simp only [segmentHeaderBytes] at hmin ⊢
    omega
  unfold formatModel
  rw [ite_eq_right hnot, formattedBytes_eq bs h hlen]

theorem parseHeader_formatted (bs : List Nat) (h : SegmentHeader)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes) :
    parseHeader segmentHeaderCrcOk (formattedBytes h.segmentBytes bs h) = .ok h := by
  rw [formattedBytes_eq bs h hlen]
  exact parseHeader_encode_prefix h
    (List.replicate (h.segmentBytes - segmentHeaderBytes) 0) hs he hb hmin

theorem format_open_scan (bs : List Nat) (h : SegmentHeader)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        (formattedBytes h.segmentBytes bs h)
      = .ok 1 segmentHeaderBytes (formattedBytes h.segmentBytes bs h) := by
  rw [formattedBytes_eq bs h hlen]
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany 0 0 ([] : List (Nat × RecPayload)) ++
        List.replicate (h.segmentBytes - segmentHeaderBytes) 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length]
    simp only [segmentHeaderBytes] at hmin ⊢
    simp [encodeMany]
    omega
  have hopen := openSegment_ok_canon h 0 0 [] (h.segmentBytes - segmentHeaderBytes)
    1 hs he hb hcap rfl
    (by intro seq p tail hmem; cases hmem) List.Pairwise.nil
  simpa [encodeMany, totalOf] using hopen

theorem format_append_scan (bs : List Nat) (h : SegmentHeader) (epoch flags : Nat)
    (ps : List RecPayload)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAll st0 epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none
          (st'.bytes.drop segmentHeaderBytes)
        = .ok { records := ps.length, used := sumPayloads ps,
                lastSeq := lastUniv none (pairFrom 1 ps), tail := false } := by
  let st0 : WriterState :=
    { bytes := encodeSegmentHeader h ++
        List.replicate (h.segmentBytes - segmentHeaderBytes) 0,
      used := segmentHeaderBytes, nextSeq := 1 }
  have hfmt : formatModel bs h = some st0 := by
    unfold st0
    exact formatModel_ok bs h hmin hlen
  have hused : st0.used
      = (encodeSegmentHeader h).length + totalOf
          ([] : List (Nat × RecPayload)) := by
    simp [st0, encodeSegmentHeader_length, totalOf, segmentHeaderBytes]
  obtain ⟨st', hall, hscan⟩ :=
    appendAll_valid_scan_pre (encodeSegmentHeader h) epoch flags []
      ps (h.segmentBytes - segmentHeaderBytes) st0
      rfl hused hflags hk hvalidPs hnext64
      (by intro seq p hmem; cases hmem)
      (by intro seq p hmem; cases hmem)
      List.Pairwise.nil
  refine ⟨st0, st', hfmt, hall, ?_⟩
  simpa only [List.nil_append, pairFrom_length, totalOf_pairFrom,
    encodeSegmentHeader_length, segmentHeaderBytes] using hscan

/-- Capacity-prefix take of `formattedBytes`: the header and the zeroed record
    area up to `capacity` (any suffix past capacity is excluded). -/
theorem formattedBytes_take (bs : List Nat) (h : SegmentHeader)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes) :
    (formattedBytes h.segmentBytes bs h).take h.segmentBytes
      = encodeSegmentHeader h ++
          List.replicate (h.segmentBytes - segmentHeaderBytes) 0 := by
  unfold formattedBytes
  have hlenA : (encodeSegmentHeader h ++
      List.replicate (h.segmentBytes - segmentHeaderBytes) 0).length
      = h.segmentBytes := by
    rw [List.length_append, encodeSegmentHeader_length, List.length_replicate]
    simp only [segmentHeaderBytes] at hmin ⊢
    omega
  rw [List.take_append_of_le_length (Nat.le_of_eq hlenA.symm)]
  exact List.take_of_length_le (Nat.le_of_eq hlenA)

theorem recordArea_formatted (bs : List Nat) (h : SegmentHeader)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes) :
    recordArea h.segmentBytes (formattedBytes h.segmentBytes bs h)
      = List.replicate (h.segmentBytes - segmentHeaderBytes) 0 := by
  unfold recordArea
  rw [formattedBytes_take bs h hmin]
  change List.drop 32
    (encodeSegmentHeader h ++ List.replicate (h.segmentBytes - segmentHeaderBytes) 0)
    = List.replicate (h.segmentBytes - segmentHeaderBytes) 0
  rw [← encodeSegmentHeader_length h]
  exact List.drop_left

theorem formattedBytes_length_ge (bs : List Nat) (h : SegmentHeader)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length) :
    (formattedBytes h.segmentBytes bs h).length = bs.length := by
  unfold formattedBytes
  simp only [List.length_append, encodeSegmentHeader_length, List.length_replicate,
    List.length_drop]
  simp only [segmentHeaderBytes] at hmin ⊢
  omega

theorem parseHeader_formatted_ge (bs : List Nat) (h : SegmentHeader)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes) :
    parseHeader segmentHeaderCrcOk (formattedBytes h.segmentBytes bs h) = .ok h := by
  unfold formattedBytes
  rw [List.append_assoc]
  exact parseHeader_encode_prefix h
    (List.replicate (h.segmentBytes - segmentHeaderBytes) 0 ++ bs.drop h.segmentBytes)
    hs he hb hmin

theorem formatModel_ok_ge (bs : List Nat) (h : SegmentHeader)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length) :
    formatModel bs h = some
      { bytes := formattedBytes h.segmentBytes bs h
        used := segmentHeaderBytes
        nextSeq := 1 } := by
  have hnot : ¬ (h.segmentBytes < segmentHeaderBytes ∨
      bs.length < h.segmentBytes) := by
    simp only [segmentHeaderBytes] at hmin ⊢
    omega
  unfold formatModel
  rw [ite_eq_right hnot]

theorem format_open_scan_ge (bs : List Nat) (h : SegmentHeader)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        (formattedBytes h.segmentBytes bs h)
      = .ok 1 segmentHeaderBytes (formattedBytes h.segmentBytes bs h) := by
  have hhdr := parseHeader_formatted_ge bs h hs he hb hmin
  have hfit : ¬ (formattedBytes h.segmentBytes bs h).length < h.segmentBytes := by
    rw [formattedBytes_length_ge bs h hmin hlen]
    omega
  have hscan : scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes (formattedBytes h.segmentBytes bs h))
      = .ok { records := 0, used := 0, lastSeq := none, tail := false } := by
    rw [recordArea_formatted bs h hmin]
    have hz := scanAux_encodeMany_zero 0 0 ([] : List (Nat × RecPayload))
      (h.segmentBytes - segmentHeaderBytes)
      (by intro seq p tail hmem; cases hmem) List.Pairwise.nil
    simpa [encodeMany, totalOf, lastUniv] using hz
  have hopen := openSegment_ok_spec recordCrcOk segmentHeaderCrcOk
    (formattedBytes h.segmentBytes bs h) h
    { records := 0, used := 0, lastSeq := none, tail := false }
    1 hhdr hfit hscan rfl
  simpa using hopen

theorem format_append_state (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max) :
    ∃ st0 st',
      formatModel bs h = some st0 ∧
      appendAll st0 epoch flags ps = some st' ∧
      st'.bytes = encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 ps) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) 0) ∧
      st'.used = segmentHeaderBytes + totalOf (pairFrom 1 ps) ∧
      st'.nextSeq = 1 + ps.length := by
  let st0 : WriterState :=
    { bytes := encodeSegmentHeader h ++
        List.replicate (h.segmentBytes - segmentHeaderBytes) 0,
      used := segmentHeaderBytes, nextSeq := 1 }
  have hfmt : formatModel bs h = some st0 := by
    unfold st0
    exact formatModel_ok bs h hmin hlen
  have hbytes : st0.bytes = encodeSegmentHeader h ++
      (encodeMany epoch flags ([] : List (Nat × RecPayload)) ++
        List.replicate (h.segmentBytes - segmentHeaderBytes) 0) := by
    simp [st0, encodeMany]
  have hused : st0.used = (encodeSegmentHeader h).length +
      totalOf ([] : List (Nat × RecPayload)) := by
    simp [st0, encodeSegmentHeader_length, totalOf, segmentHeaderBytes]
  have hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p := by
    intro p hp
    have hle : payloadLen p ≤ maxPayloadBytes := (hvalidPs p hp).1
    omega
  have hpayload : ∀ p ∈ ps, payloadError flags p = none :=
    fun p hp => payloadError_none_of_valid flags p hflags (hvalidPs p hp)
  have hnext : st0.nextSeq + ps.length ≤ u64Max := by
    simpa [st0] using hnext64
  obtain ⟨st', hall, hb', hu', hn'⟩ :=
    appendAll_state_pre (encodeSegmentHeader h) epoch flags [] ps
      (h.segmentBytes - segmentHeaderBytes) st0
      hbytes hused hk hplmax hpayload hnext
  refine ⟨st0, st', hfmt, hall, ?_, ?_, ?_⟩
  · simpa using hb'
  · simpa [st0, encodeSegmentHeader_length, segmentHeaderBytes] using hu'
  · simpa [st0] using hn'

theorem format_append_reopen (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAll st0 epoch flags ps = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk st'.bytes
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) st'.bytes := by
  obtain ⟨st0, st', hfmt, hall, hb', _, _⟩ :=
    format_append_state bs h epoch flags ps hmin hlen hflags hk hvalidPs hnext64
  have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq := by
    intro seq p tail hmem
    have hp : p ∈ ps := pairFrom_mem_snd 1 ps seq p hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq p hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags p tail hflags
      (hvalidPs p hp) hseq
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      totalOf_pairFrom, List.length_replicate]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have hopen := openSegment_ok_canon h epoch flags (pairFrom 1 ps)
    (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) next
    hs he hb hcap hnext hparse (pairwise_pairFrom 1 ps)
  have hbytesEq : st'.bytes = encodeSegmentHeader h ++
      (encodeMany epoch flags (pairFrom 1 ps) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) 0) := hb'
  refine ⟨st0, st', hfmt, hall, ?_⟩
  rw [hbytesEq]
  exact hopen

/-! ### Wave 25: updating the segment header's instance epoch -/

/-- Mirror of `WalWriter::set_instance_epoch`: parse the current header, replace
    its instance epoch and re-encode the 32-byte header in place (the record
    area is untouched). -/
def setEpochModel (bs : List Nat) (newEpoch : Nat) :
    Option (List Nat × SegmentHeader) :=
  match parseHeader segmentHeaderCrcOk bs with
  | .err _ => none
  | .ok h =>
      some (encodeSegmentHeader { h with instanceEpoch := newEpoch } ++
          bs.drop segmentHeaderBytes,
        { h with instanceEpoch := newEpoch })

theorem recordArea_drop_take (capacity : Nat) (bs : List Nat) :
    recordArea capacity bs
      = (bs.drop segmentHeaderBytes).take (capacity - segmentHeaderBytes) := by
  have hdt : ∀ (i j : Nat) (l : List Nat),
      (l.take j).drop i = (l.drop i).take (j - i) := by
    intro i j l
    induction l generalizing i j with
    | nil => simp
    | cons a t ih =>
        cases i with
        | zero => simp
        | succ i =>
            cases j with
            | zero => simp
            | succ j => simpa using ih i j
  unfold recordArea
  exact hdt segmentHeaderBytes capacity bs

theorem recordArea_setEpochModel (bs : List Nat) (capacity : Nat)
    (h' : SegmentHeader) :
    recordArea capacity
        (encodeSegmentHeader h' ++ bs.drop segmentHeaderBytes)
      = recordArea capacity bs := by
  rw [recordArea_drop_take, recordArea_drop_take]
  change List.take (capacity - 32)
      ((encodeSegmentHeader h' ++ bs.drop segmentHeaderBytes).drop 32)
    = List.take (capacity - 32) (bs.drop segmentHeaderBytes)
  rw [← encodeSegmentHeader_length h']
  rw [List.drop_left]

theorem setEpochModel_err (bs : List Nat) (newEpoch : Nat) (fault : Fault)
    (h : parseHeader segmentHeaderCrcOk bs = .err fault) :
    setEpochModel bs newEpoch = none := by
  unfold setEpochModel
  rw [h]

theorem setEpochModel_ok (bs : List Nat) (newEpoch : Nat) (h : SegmentHeader)
    (hp : parseHeader segmentHeaderCrcOk bs = .ok h) :
    setEpochModel bs newEpoch
      = some (encodeSegmentHeader { h with instanceEpoch := newEpoch } ++
          bs.drop segmentHeaderBytes,
        { h with instanceEpoch := newEpoch }) := by
  unfold setEpochModel
  rw [hp]

theorem parseHeader_setEpochModel (bs : List Nat) (newEpoch : Nat)
    (h : SegmentHeader)
    (hp : parseHeader segmentHeaderCrcOk bs = .ok h)
    (hs : h.serviceName < 2 ^ 64) (he : newEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) :
    parseHeader segmentHeaderCrcOk
        (encodeSegmentHeader { h with instanceEpoch := newEpoch } ++
          bs.drop segmentHeaderBytes)
      = .ok { h with instanceEpoch := newEpoch } := by
  have hmin : segmentHeaderBytes ≤ h.segmentBytes :=
    parseHeader_ok_bounds segmentHeaderCrcOk bs h hp
  exact parseHeader_encode_prefix { h with instanceEpoch := newEpoch }
    (bs.drop segmentHeaderBytes) hs he hb hmin

theorem setEpochModel_open_canon (newEpoch epoch flags : Nat)
    (h : SegmentHeader) (rs : List (Nat × RecPayload)) (k next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hnew : newEpoch < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    let h' : SegmentHeader := { h with instanceEpoch := newEpoch }
    setEpochModel
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0)) newEpoch
      = some (encodeSegmentHeader h' ++
          (encodeMany epoch flags rs ++ List.replicate k 0), h')
      ∧ openSegmentModel recordCrcOk segmentHeaderCrcOk
          (encodeSegmentHeader h' ++
            (encodeMany epoch flags rs ++ List.replicate k 0))
        = .ok next (segmentHeaderBytes + totalOf rs)
            (encodeSegmentHeader h' ++
              (encodeMany epoch flags rs ++ List.replicate k 0)) := by
  intro h'
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
    omega
  have hpbs : parseHeader segmentHeaderCrcOk
      (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0))
      = .ok h :=
    parseHeader_encode_prefix h
      (encodeMany epoch flags rs ++ List.replicate k 0) hs he hb hmin
  have hset := setEpochModel_ok
    (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0))
    newEpoch h hpbs
  have hdrop : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)).drop segmentHeaderBytes
      = encodeMany epoch flags rs ++ List.replicate k 0 := by
    change List.drop 32 (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0))
      = encodeMany epoch flags rs ++ List.replicate k 0
    rw [← encodeSegmentHeader_length h]
    exact List.drop_left
  rw [hset, hdrop]
  refine ⟨rfl, ?_⟩
  have hcap' : (encodeSegmentHeader h').length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length
      = h.segmentBytes := by
    have hc := hcap
    rw [encodeSegmentHeader_length] at hc ⊢
    omega
  exact openSegment_ok_canon h' epoch flags rs k next hs hnew hb hcap'
    hnext hparse hpw

/-! ### Wave 26: concrete rejection cases and computed reopen sequence -/

theorem appendAllTry_reject_tooLarge (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (hxs : appendAll st epoch flags xs = some stx)
    (hp : maxPayloadBytes < payloadLen p) :
    appendAllTry st epoch flags (xs ++ [p]) = (stx, some .tooLarge) ∧
      appendAll st epoch flags (xs ++ [p]) = none := by
  have hmod : appendModel stx epoch flags p = .err .tooLarge stx :=
    append_tooLarge (st := stx) (epoch := epoch) (flags := flags) (p := p) hp
  exact appendAllTry_reject_after_success epoch flags xs st stx stx p
    .tooLarge hxs hmod

theorem appendAllTry_reject_full (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (hxs : appendAll st epoch flags xs = some stx)
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : stx.bytes.length < stx.used + (40 + payloadLen p)) :
    appendAllTry st epoch flags (xs ++ [p]) = (stx, some .full) ∧
      appendAll st epoch flags (xs ++ [p]) = none := by
  have hmod : appendModel stx epoch flags p = .err .full stx :=
    append_full (st := stx) (epoch := epoch) (flags := flags) (p := p) h1 h2
  exact appendAllTry_reject_after_success epoch flags xs st stx stx p
    .full hxs hmod

theorem appendAllTry_reject_payloadError (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (e : AppendError)
    (hxs : appendAll st epoch flags xs = some stx)
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ stx.bytes.length < stx.used + (40 + payloadLen p))
    (h3 : payloadError flags p = some e) :
    appendAllTry st epoch flags (xs ++ [p]) = (stx, some e) ∧
      appendAll st epoch flags (xs ++ [p]) = none := by
  have hmod : appendModel stx epoch flags p = .err e stx :=
    append_payloadError (st := stx) (epoch := epoch) (flags := flags) (p := p)
      h1 h2 h3
  exact appendAllTry_reject_after_success epoch flags xs st stx stx p e hxs hmod

theorem appendAllTry_reject_seqExhausted (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (hxs : appendAll st epoch flags xs = some stx)
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ stx.bytes.length < stx.used + (40 + payloadLen p))
    (h3 : payloadError flags p = none)
    (h4 : ¬ stx.nextSeq < u64Max) :
    appendAllTry st epoch flags (xs ++ [p])
      = ({ bytes := writeRecord stx.bytes
              (encodeRecord stx.nextSeq epoch flags p) stx.used,
           used := stx.used + (40 + payloadLen p),
           nextSeq := stx.nextSeq }, some .badHeader) ∧
      appendAll st epoch flags (xs ++ [p]) = none := by
  have hmod := append_seqExhausted (st := stx) (epoch := epoch) (flags := flags)
    (p := p) h1 h2 h3 h4
  exact appendAllTry_reject_after_success epoch flags xs st stx
    { bytes := writeRecord stx.bytes
        (encodeRecord stx.nextSeq epoch flags p) stx.used,
      used := stx.used + (40 + payloadLen p),
      nextSeq := stx.nextSeq } p .badHeader hxs hmod

theorem appendSeq_lastUniv_pairFrom_nil (n : Nat) :
    appendSeq (lastUniv none (pairFrom n [])) = some 1 := by
  simp [pairFrom, lastUniv, appendSeq]

theorem appendSeq_lastUniv_pairFrom_cons (n : Nat) (p : RecPayload)
    (ps : List RecPayload)
    (h : n + (p :: ps).length - 1 < u64Max) :
    appendSeq (lastUniv none (pairFrom n (p :: ps)))
      = some (n + (p :: ps).length) := by
  rw [lastUniv_pairFrom]
  change (if n + (p :: ps).length - 1 < u64Max
      then some (n + (p :: ps).length - 1 + 1) else none)
    = some (n + (p :: ps).length)
  rw [ite_eq_left h]
  rw [Nat.sub_add_cancel (by rw [List.length_cons]; omega :
    1 ≤ n + (p :: ps).length)]

theorem format_append_reopen_cons_next (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (p : RecPayload) (qs : List RecPayload)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : bs.length = h.segmentBytes)
    (hflags : flags ≤ 1)
    (hk : sumPayloads (p :: qs) ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ q ∈ p :: qs, payloadValid q)
    (hnext64 : 1 + (p :: qs).length ≤ u64Max) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAll st0 epoch flags (p :: qs) = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk st'.bytes
        = .ok (1 + (p :: qs).length)
            (segmentHeaderBytes + totalOf (pairFrom 1 (p :: qs)))
            st'.bytes := by
  have hnext : appendSeq (lastUniv none (pairFrom 1 (p :: qs)))
      = some (1 + (p :: qs).length) :=
    appendSeq_lastUniv_pairFrom_cons 1 p qs (by omega)
  exact format_append_reopen bs h epoch flags (p :: qs)
    (1 + (p :: qs).length) hs he hb hmin hlen hflags hk hvalidPs hnext64 hnext

/-! ### Wave 27: capacity-parameterized appends preserve a buffer suffix -/

theorem writeRecord_suffix (before suf rec : List Nat) (start : Nat)
    (h : start + rec.length ≤ before.length) :
    writeRecord (before ++ suf) rec start
      = writeRecord before rec start ++ suf := by
  unfold writeRecord
  have htake : (before ++ suf).take start = before.take start :=
    List.take_append_of_le_length (by omega)
  have hdrop : (before ++ suf).drop (start + rec.length)
      = before.drop (start + rec.length) ++ suf :=
    List.drop_append_of_le_length (by omega)
  rw [htake, hdrop]
  simp only [List.append_assoc]

theorem writeRecord_encodeMany_suffix (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (seq0 : Nat) (p : RecPayload) (k : Nat)
    (suf : List Nat) (hk : 40 + payloadLen p ≤ k) :
    writeRecord ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf)
        (encodeRecord seq0 epoch flags p) (totalOf rs)
      = (encodeMany epoch flags (rs ++ [(seq0, p)]) ++
          List.replicate (k - (40 + payloadLen p)) 0) ++ suf := by
  have hlenE := length_encodeMany epoch flags rs
  have hlenR := encode_length seq0 epoch flags p
  have hbound : totalOf rs + (encodeRecord seq0 epoch flags p).length
      ≤ (encodeMany epoch flags rs ++ List.replicate k 0).length := by
    rw [List.length_append, hlenE, List.length_replicate, hlenR]
    omega
  rw [writeRecord_suffix (encodeMany epoch flags rs ++ List.replicate k 0)
    suf (encodeRecord seq0 epoch flags p) (totalOf rs) hbound]
  rw [writeRecord_encodeMany]

def appendModelCap (capacity : Nat) (st : WriterState) (epoch flags : Nat)
    (p : RecPayload) : AppendOut :=
  if maxPayloadBytes < payloadLen p then .err .tooLarge st
  else if capacity < st.used + (40 + payloadLen p) then .err .full st
  else
    match payloadError flags p with
    | some e => .err e st
    | none =>
        if st.nextSeq < u64Max then
          .ok st.nextSeq
            { bytes := writeRecord st.bytes
                (encodeRecord st.nextSeq epoch flags p) st.used
              used := st.used + (40 + payloadLen p)
              nextSeq := st.nextSeq + 1 }
        else
          .err .badHeader
            { bytes := writeRecord st.bytes
                (encodeRecord st.nextSeq epoch flags p) st.used
              used := st.used + (40 + payloadLen p)
              nextSeq := st.nextSeq }

theorem appendModelCap_eq (st : WriterState) (epoch flags : Nat) (p : RecPayload) :
    appendModelCap st.bytes.length st epoch flags p
      = appendModel st epoch flags p := by
  unfold appendModelCap appendModel
  rfl

theorem appendCap_tooLarge {capacity : Nat} {st : WriterState}
    {epoch flags : Nat} {p : RecPayload}
    (h : maxPayloadBytes < payloadLen p) :
    appendModelCap capacity st epoch flags p = .err .tooLarge st := by
  unfold appendModelCap
  rw [ite_eq_left h]

theorem appendCap_full {capacity : Nat} {st : WriterState}
    {epoch flags : Nat} {p : RecPayload}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : capacity < st.used + (40 + payloadLen p)) :
    appendModelCap capacity st epoch flags p = .err .full st := by
  unfold appendModelCap
  rw [ite_eq_right h1, ite_eq_left h2]

theorem appendCap_payloadError {capacity : Nat} {st : WriterState}
    {epoch flags : Nat} {p : RecPayload} {e : AppendError}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ capacity < st.used + (40 + payloadLen p))
    (h3 : payloadError flags p = some e) :
    appendModelCap capacity st epoch flags p = .err e st := by
  unfold appendModelCap
  rw [ite_eq_right h1, ite_eq_right h2, h3]

theorem appendCap_ok_spec {capacity : Nat} {st : WriterState}
    {epoch flags : Nat} {p : RecPayload}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ capacity < st.used + (40 + payloadLen p))
    (h3 : payloadError flags p = none)
    (h4 : st.nextSeq < u64Max) :
    appendModelCap capacity st epoch flags p
      = .ok st.nextSeq
          { bytes := writeRecord st.bytes
              (encodeRecord st.nextSeq epoch flags p) st.used
            used := st.used + (40 + payloadLen p)
            nextSeq := st.nextSeq + 1 } := by
  unfold appendModelCap
  rw [ite_eq_right h1, ite_eq_right h2, h3, ite_eq_left h4]

theorem appendCap_seqExhausted {capacity : Nat} {st : WriterState}
    {epoch flags : Nat} {p : RecPayload}
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ capacity < st.used + (40 + payloadLen p))
    (h3 : payloadError flags p = none)
    (h4 : ¬ st.nextSeq < u64Max) :
    appendModelCap capacity st epoch flags p
      = .err .badHeader
          { bytes := writeRecord st.bytes
              (encodeRecord st.nextSeq epoch flags p) st.used
            used := st.used + (40 + payloadLen p)
            nextSeq := st.nextSeq } := by
  unfold appendModelCap
  rw [ite_eq_right h1, ite_eq_right h2, h3, ite_eq_right h4]

def appendAllCap (capacity : Nat) (st : WriterState) (epoch flags : Nat) :
    List RecPayload → Option WriterState
  | [] => some st
  | p :: ps =>
      match appendModelCap capacity st epoch flags p with
      | .ok _ st' => appendAllCap capacity st' epoch flags ps
      | .err _ _ => none

theorem appendAllCap_state (capacity : Nat) (pre suf : List Nat)
    (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (ps : List RecPayload) (k : Nat) (st : WriterState)
    (hbytes : st.bytes = ((pre ++ encodeMany epoch flags rs) ++
      List.replicate k 0) ++ suf)
    (hused : st.used = pre.length + totalOf rs)
    (hcap : capacity = pre.length + totalOf rs + k)
    (hk : sumPayloads ps ≤ k)
    (hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p)
    (hpayload : ∀ p ∈ ps, payloadError flags p = none)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max) :
    ∃ st', appendAllCap capacity st epoch flags ps = some st' ∧
      st'.bytes = ((pre ++ encodeMany epoch flags
          (rs ++ pairFrom st.nextSeq ps)) ++
        List.replicate (k - sumPayloads ps) 0) ++ suf ∧
      st'.used = pre.length + totalOf (rs ++ pairFrom st.nextSeq ps) ∧
      st'.nextSeq = st.nextSeq + ps.length := by
  induction ps generalizing rs st k with
  | nil =>
      refine ⟨st, rfl, ?_, ?_, ?_⟩
      · simpa [pairFrom, sumPayloads] using hbytes
      · simpa [pairFrom, sumPayloads] using hused
      · simp
  | cons p ps ih =>
      have hk1 : 40 + payloadLen p ≤ k := by
        simp [sumPayloads] at hk
        omega
      have hk2 : sumPayloads ps ≤ k - (40 + payloadLen p) := by
        simp [sumPayloads] at hk
        omega
      have hnext1 : st.nextSeq < u64Max := by
        simp only [List.length_cons] at hnext64
        omega
      have hpl : ¬ maxPayloadBytes < payloadLen p := hplmax p (by simp)
      have hplrest : ∀ q ∈ ps, ¬ maxPayloadBytes < payloadLen q :=
        fun q hq => hplmax q (by simp [hq])
      have hpay : payloadError flags p = none := hpayload p (by simp)
      have hpayrest : ∀ q ∈ ps, payloadError flags q = none :=
        fun q hq => hpayload q (by simp [hq])
      have hlenE : (encodeMany epoch flags rs).length = totalOf rs :=
        length_encodeMany epoch flags rs
      have hnotfull : ¬ capacity < st.used + (40 + payloadLen p) := by
        rw [hcap, hused]
        omega
      have hmod := appendCap_ok_spec (capacity := capacity) (st := st)
        (epoch := epoch) (flags := flags) (p := p) hpl hnotfull hpay hnext1
      have hst1bytes : (writeRecord st.bytes
          (encodeRecord st.nextSeq epoch flags p) st.used)
          = ((pre ++ encodeMany epoch flags (rs ++ [(st.nextSeq, p)])) ++
              List.replicate (k - (40 + payloadLen p)) 0) ++ suf := by
        rw [hbytes, hused]
        have hreassoc : ((pre ++ encodeMany epoch flags rs) ++
            List.replicate k 0) ++ suf
            = pre ++ ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf) := by
          simp only [List.append_assoc]
        rw [hreassoc]
        rw [writeRecord_prefix pre
          ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf)
          (encodeRecord st.nextSeq epoch flags p) (totalOf rs)]
        rw [writeRecord_encodeMany_suffix epoch flags rs st.nextSeq p k suf hk1]
        simp only [List.append_assoc]
      have hu1 : st.used + (40 + payloadLen p)
          = pre.length + totalOf (rs ++ [(st.nextSeq, p)]) := by
        rw [hused, totalOf_append_single, Nat.add_assoc]
      have hnext1'' : st.nextSeq + 1 + ps.length ≤ u64Max := by
        simp only [List.length_cons] at hnext64
        omega
      have hcap2 : capacity
          = pre.length + totalOf (rs ++ [(st.nextSeq, p)]) +
              (k - (40 + payloadLen p)) := by
        rw [totalOf_append_single, hcap]
        dsimp only
        omega
      let st1 : WriterState :=
        { bytes := writeRecord st.bytes
            (encodeRecord st.nextSeq epoch flags p) st.used,
          used := st.used + (40 + payloadLen p),
          nextSeq := st.nextSeq + 1 }
      obtain ⟨st2, hall2, hb2, hu2, hn2⟩ :=
        ih (rs := rs ++ [(st.nextSeq, p)])
          (k := k - (40 + payloadLen p))
          (st := st1)
          hst1bytes hu1 hcap2 hk2 hplrest hpayrest hnext1''
      have hpair : pairFrom st.nextSeq (p :: ps)
          = (st.nextSeq, p) :: pairFrom (st.nextSeq + 1) ps := rfl
      have hassoc : rs ++ (st.nextSeq, p) :: pairFrom (st.nextSeq + 1) ps
          = (rs ++ [(st.nextSeq, p)]) ++ pairFrom (st.nextSeq + 1) ps := by
        simp
      have hzeros : k - sumPayloads (p :: ps)
          = (k - (40 + payloadLen p)) - sumPayloads ps := by
        have hsum := hk
        simp [sumPayloads] at hsum ⊢
        omega
      refine ⟨st2, ?_, ?_, ?_, ?_⟩
      · change (match appendModelCap capacity st epoch flags p with
          | .ok _ st' => appendAllCap capacity st' epoch flags ps
          | .err _ _ => none) = some st2
        rw [hmod]
        exact hall2
      · have hn1' : st1.nextSeq = st.nextSeq + 1 := rfl
        have hb2' := hb2
        rw [hn1', encodeMany_append] at hb2'
        rw [hpair, hassoc, encodeMany_append, hzeros]
        simpa only [List.append_assoc] using hb2'
      · have hn1' : st1.nextSeq = st.nextSeq + 1 := rfl
        have hu2' := hu2
        rw [hn1'] at hu2'
        rw [hpair, hassoc, hu2']
      · have hn1' : st1.nextSeq = st.nextSeq + 1 := rfl
        rw [hn2, hn1']
        simp only [List.length_cons]
        omega

theorem appendAllCap_scan (capacity : Nat) (pre suf : List Nat)
    (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (ps : List RecPayload) (k : Nat) (st : WriterState)
    (hbytes : st.bytes = ((pre ++ encodeMany epoch flags rs) ++
      List.replicate k 0) ++ suf)
    (hused : st.used = pre.length + totalOf rs)
    (hcap : capacity = pre.length + totalOf rs + k)
    (hk : sumPayloads ps ≤ k)
    (hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p)
    (hpayload : ∀ p ∈ ps, payloadError flags p = none)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max)
    (hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ rs ++ pairFrom st.nextSeq ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
      (rs ++ pairFrom st.nextSeq ps)) :
    ∃ st', appendAllCap capacity st epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none
          ((st'.bytes.take capacity).drop pre.length)
        = .ok { records := (rs ++ pairFrom st.nextSeq ps).length,
                used := totalOf (rs ++ pairFrom st.nextSeq ps),
                lastSeq := lastUniv none (rs ++ pairFrom st.nextSeq ps),
                tail := false } := by
  obtain ⟨st', hall, hb', _, _⟩ := appendAllCap_state capacity pre suf
    epoch flags rs ps k st hbytes hused hcap hk hplmax hpayload hnext64
  refine ⟨st', hall, ?_⟩
  rw [hb']
  have hlenA : ((pre ++ encodeMany epoch flags
      (rs ++ pairFrom st.nextSeq ps)) ++
      List.replicate (k - sumPayloads ps) 0).length = capacity := by
    rw [List.length_append, List.length_append, length_encodeMany,
      List.length_replicate, hcap, totalOf_append, totalOf_pairFrom]
    omega
  have htake : ((((pre ++ encodeMany epoch flags
      (rs ++ pairFrom st.nextSeq ps)) ++
      List.replicate (k - sumPayloads ps) 0) ++ suf).take capacity)
      = (pre ++ encodeMany epoch flags (rs ++ pairFrom st.nextSeq ps)) ++
          List.replicate (k - sumPayloads ps) 0 := by
    rw [List.take_append_of_le_length (Nat.le_of_eq hlenA.symm),
      List.take_of_length_le (Nat.le_of_eq hlenA)]
  rw [htake]
  change scanAux recordCrcOk (fun _ => true) 0 0 none
      (List.drop pre.length
        ((pre ++ encodeMany epoch flags (rs ++ pairFrom st.nextSeq ps)) ++
          List.replicate (k - sumPayloads ps) 0))
    = .ok { records := (rs ++ pairFrom st.nextSeq ps).length,
            used := totalOf (rs ++ pairFrom st.nextSeq ps),
            lastSeq := lastUniv none (rs ++ pairFrom st.nextSeq ps),
            tail := false }
  rw [List.append_assoc, List.drop_left]
  exact scanAux_encodeMany_zero epoch flags (rs ++ pairFrom st.nextSeq ps)
    (k - sumPayloads ps) hparse hpw

theorem appendAllCap_valid_scan (capacity : Nat) (pre suf : List Nat)
    (epoch flags : Nat) (rs : List (Nat × RecPayload))
    (ps : List RecPayload) (k : Nat) (st : WriterState)
    (hbytes : st.bytes = ((pre ++ encodeMany epoch flags rs) ++
      List.replicate k 0) ++ suf)
    (hused : st.used = pre.length + totalOf rs)
    (hcap : capacity = pre.length + totalOf rs + k)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ k)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : st.nextSeq + ps.length ≤ u64Max)
    (hrsValid : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      payloadValid p ∧ seq < 2 ^ 64)
    (hrsSeq : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → seq < st.nextSeq)
    (hrsPw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    ∃ st', appendAllCap capacity st epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none
          ((st'.bytes.take capacity).drop pre.length)
        = .ok { records := (rs ++ pairFrom st.nextSeq ps).length,
                used := totalOf (rs ++ pairFrom st.nextSeq ps),
                lastSeq := lastUniv none (rs ++ pairFrom st.nextSeq ps),
                tail := false } := by
  refine appendAllCap_scan capacity pre suf epoch flags rs ps k st
    hbytes hused hcap hk ?_ ?_ hnext64 ?_ ?_
  · intro p hp
    have hle : payloadLen p ≤ maxPayloadBytes := (hvalidPs p hp).1
    omega
  · intro p hp
    exact payloadError_none_of_valid flags p hflags (hvalidPs p hp)
  · intro seq q tail hmem
    rcases List.mem_append.mp hmem with h | h
    · obtain ⟨hv, hs⟩ := hrsValid seq q h
      exact parseRecord_encode_valid_append seq epoch flags q tail hflags hv hs
    · have hq : q ∈ ps := pairFrom_mem_snd st.nextSeq ps seq q h
      have hlt : seq < st.nextSeq + ps.length :=
        pairFrom_fst_lt st.nextSeq ps seq q h
      have hseq : seq < 2 ^ 64 := by
        have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
        omega
      exact parseRecord_encode_valid_append seq epoch flags q tail hflags
        (hvalidPs q hq) hseq
  · refine List.pairwise_append.mpr ⟨hrsPw, pairwise_pairFrom st.nextSeq ps, ?_⟩
    intro a ha b hb
    have ha' : a.1 < st.nextSeq := hrsSeq a.1 a.2 ha
    have hb' : st.nextSeq ≤ b.1 := pairFrom_fst_ge st.nextSeq ps b.1 b.2 hb
    show a.1 < b.1
    omega

/-! ### Wave 28: suffix-aware reopen and the capacity-aware format lifecycle -/

theorem openSegment_ok_canon_suffix (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k next : Nat) (suf : List Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat), (seq, p) ∈ rs →
      parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
        = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
      = .ok next (segmentHeaderBytes + totalOf rs)
          ((encodeSegmentHeader h ++
            (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf) := by
  have hlen := encodeSegmentHeader_length h
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hbslen : h.segmentBytes ≤
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf).length := by
    rw [List.length_append]
    have hcan : (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)).length
        = h.segmentBytes := by
      rw [List.length_append]
      exact hcap
    omega
  have hhdr : parseHeader segmentHeaderCrcOk
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
      = .ok h := by
    rw [List.append_assoc]
    exact parseHeader_encode_prefix h
      ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf)
      hs he hb hmin
  have hfit : ¬ ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf).length
      < h.segmentBytes := by
    omega
  have hscan : scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf))
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := false } := by
    unfold recordArea
    have hcan : (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)).length
        = h.segmentBytes := by
      rw [List.length_append]
      exact hcap
    rw [List.take_append_of_le_length (Nat.le_of_eq hcan.symm),
      List.take_of_length_le (Nat.le_of_eq hcan)]
    change scanAux recordCrcOk (fun _ => true) 0 0 none
      (List.drop 32 (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)))
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := false }
    rw [← encodeSegmentHeader_length h]
    rw [List.drop_left]
    exact scanAux_encodeMany_zero epoch flags rs k hparse hpw
  have hopen := openSegment_ok_spec recordCrcOk segmentHeaderCrcOk
    ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf) h
    { records := rs.length, used := totalOf rs,
      lastSeq := lastUniv none rs, tail := false }
    next hhdr hfit hscan hnext
  simpa using hopen

theorem format_appendCap_state (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      st'.bytes = ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 ps) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) 0)) ++
        bs.drop h.segmentBytes) ∧
      st'.used = segmentHeaderBytes + totalOf (pairFrom 1 ps) ∧
      st'.nextSeq = 1 + ps.length := by
  let st0 : WriterState :=
    { bytes := formattedBytes h.segmentBytes bs h,
      used := segmentHeaderBytes, nextSeq := 1 }
  have hfmt : formatModel bs h = some st0 := by
    unfold st0
    exact formatModel_ok_ge bs h hmin hlen
  have hbytes : st0.bytes = ((encodeSegmentHeader h ++
      encodeMany epoch flags ([] : List (Nat × RecPayload))) ++
      List.replicate (h.segmentBytes - segmentHeaderBytes) 0) ++
      bs.drop h.segmentBytes := by
    simp [st0, formattedBytes, encodeMany]
  have hused : st0.used = (encodeSegmentHeader h).length +
      totalOf ([] : List (Nat × RecPayload)) := by
    simp [st0, encodeSegmentHeader_length, totalOf, segmentHeaderBytes]
  have hcap' : h.segmentBytes = (encodeSegmentHeader h).length +
      totalOf ([] : List (Nat × RecPayload)) +
      (h.segmentBytes - segmentHeaderBytes) := by
    rw [encodeSegmentHeader_length]
    have h0 : totalOf ([] : List (Nat × RecPayload)) = 0 := rfl
    rw [h0]
    simp only [segmentHeaderBytes] at hmin ⊢
    omega
  have hplmax : ∀ p ∈ ps, ¬ maxPayloadBytes < payloadLen p := by
    intro p hp
    have hle : payloadLen p ≤ maxPayloadBytes := (hvalidPs p hp).1
    omega
  have hpayload : ∀ p ∈ ps, payloadError flags p = none :=
    fun p hp => payloadError_none_of_valid flags p hflags (hvalidPs p hp)
  have hnext : st0.nextSeq + ps.length ≤ u64Max := by
    simpa [st0] using hnext64
  obtain ⟨st', hall, hb', hu', hn'⟩ :=
    appendAllCap_state h.segmentBytes (encodeSegmentHeader h)
      (bs.drop h.segmentBytes) epoch flags [] ps
      (h.segmentBytes - segmentHeaderBytes) st0
      hbytes hused hcap' hk hplmax hpayload hnext
  refine ⟨st0, st', hfmt, hall, ?_, ?_, ?_⟩
  · simpa using hb'
  · simpa [st0, encodeSegmentHeader_length, segmentHeaderBytes] using hu'
  · simpa [st0] using hn'

theorem format_appendCap_scan (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none
          ((st'.bytes.take h.segmentBytes).drop segmentHeaderBytes)
        = .ok { records := ps.length, used := sumPayloads ps,
                lastSeq := lastUniv none (pairFrom 1 ps), tail := false } := by
  let st0 : WriterState :=
    { bytes := formattedBytes h.segmentBytes bs h,
      used := segmentHeaderBytes, nextSeq := 1 }
  have hfmt : formatModel bs h = some st0 := by
    unfold st0
    exact formatModel_ok_ge bs h hmin hlen
  have hbytes : st0.bytes = ((encodeSegmentHeader h ++
      encodeMany epoch flags ([] : List (Nat × RecPayload))) ++
      List.replicate (h.segmentBytes - segmentHeaderBytes) 0) ++
      bs.drop h.segmentBytes := by
    simp [st0, formattedBytes, encodeMany]
  have hused : st0.used = (encodeSegmentHeader h).length +
      totalOf ([] : List (Nat × RecPayload)) := by
    simp [st0, encodeSegmentHeader_length, totalOf, segmentHeaderBytes]
  have hcap' : h.segmentBytes = (encodeSegmentHeader h).length +
      totalOf ([] : List (Nat × RecPayload)) +
      (h.segmentBytes - segmentHeaderBytes) := by
    rw [encodeSegmentHeader_length]
    have h0 : totalOf ([] : List (Nat × RecPayload)) = 0 := rfl
    rw [h0]
    simp only [segmentHeaderBytes] at hmin ⊢
    omega
  obtain ⟨st', hall, hscan⟩ :=
    appendAllCap_valid_scan h.segmentBytes (encodeSegmentHeader h)
      (bs.drop h.segmentBytes) epoch flags [] ps
      (h.segmentBytes - segmentHeaderBytes) st0
      hbytes hused hcap' hflags hk hvalidPs hnext64
      (by intro seq p hmem; cases hmem)
      (by intro seq p hmem; cases hmem)
      List.Pairwise.nil
  refine ⟨st0, st', hfmt, hall, ?_⟩
  simpa only [List.nil_append, pairFrom_length, totalOf_pairFrom,
    encodeSegmentHeader_length, segmentHeaderBytes] using hscan

theorem format_appendCap_reopen (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk st'.bytes
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) st'.bytes := by
  obtain ⟨st0, st', hfmt, hall, hb', _, _⟩ :=
    format_appendCap_state bs h epoch flags ps hmin hlen hflags hk
      hvalidPs hnext64
  have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq := by
    intro seq p tail hmem
    have hp : p ∈ ps := pairFrom_mem_snd 1 ps seq p hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq p hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags p tail hflags
      (hvalidPs p hp) hseq
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      totalOf_pairFrom, List.length_replicate]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have hopen := openSegment_ok_canon_suffix h epoch flags (pairFrom 1 ps)
    (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) next
    (bs.drop h.segmentBytes) hs he hb hcap hnext hparse
    (pairwise_pairFrom 1 ps)
  refine ⟨st0, st', hfmt, hall, ?_⟩
  rw [hb']
  exact hopen

theorem format_appendCap_reopen_cons_next (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (p : RecPayload) (qs : List RecPayload)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads (p :: qs) ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ q ∈ p :: qs, payloadValid q)
    (hnext64 : 1 + (p :: qs).length ≤ u64Max) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags (p :: qs) = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk st'.bytes
        = .ok (1 + (p :: qs).length)
            (segmentHeaderBytes + totalOf (pairFrom 1 (p :: qs)))
            st'.bytes := by
  have hnext : appendSeq (lastUniv none (pairFrom 1 (p :: qs)))
      = some (1 + (p :: qs).length) :=
    appendSeq_lastUniv_pairFrom_cons 1 p qs (by omega)
  exact format_appendCap_reopen bs h epoch flags (p :: qs)
    (1 + (p :: qs).length) hs he hb hmin hlen hflags hk hvalidPs hnext64 hnext

/-! ### Wave 29: capacity-aware rejection path and rejection-aware reopen -/

/-- Repeated capacity-aware appends keeping the state and error at the first
    rejection. -/
def appendAllCapTry (capacity : Nat) (st : WriterState) (epoch flags : Nat) :
    List RecPayload → WriterState × Option AppendError
  | [] => (st, none)
  | p :: ps =>
      match appendModelCap capacity st epoch flags p with
      | .ok _ st' => appendAllCapTry capacity st' epoch flags ps
      | .err e st' => (st', some e)

theorem appendAllCapTry_cons_ok (capacity : Nat) (epoch flags : Nat)
    (st st1 : WriterState) (seq : Nat) (p : RecPayload)
    (ps : List RecPayload)
    (h : appendModelCap capacity st epoch flags p = .ok seq st1) :
    appendAllCapTry capacity st epoch flags (p :: ps)
      = appendAllCapTry capacity st1 epoch flags ps := by
  change (match appendModelCap capacity st epoch flags p with
      | .ok _ st' => appendAllCapTry capacity st' epoch flags ps
      | .err e st' => (st', some e))
    = appendAllCapTry capacity st1 epoch flags ps
  rw [h]

theorem appendAllCapTry_cons_err (capacity : Nat) (epoch flags : Nat)
    (st st1 : WriterState) (e : AppendError) (p : RecPayload)
    (ps : List RecPayload)
    (h : appendModelCap capacity st epoch flags p = .err e st1) :
    appendAllCapTry capacity st epoch flags (p :: ps) = (st1, some e) := by
  change (match appendModelCap capacity st epoch flags p with
      | .ok _ st' => appendAllCapTry capacity st' epoch flags ps
      | .err e st' => (st', some e))
    = (st1, some e)
  rw [h]

theorem appendAllCapTry_none_iff (capacity : Nat) (epoch flags : Nat)
    (ps : List RecPayload) (st st' : WriterState) :
    appendAllCapTry capacity st epoch flags ps = (st', none) ↔
      appendAllCap capacity st epoch flags ps = some st' := by
  induction ps generalizing st st' with
  | nil => simp [appendAllCapTry, appendAllCap]
  | cons p ps ih =>
      change (match appendModelCap capacity st epoch flags p with
          | .ok _ st1 => appendAllCapTry capacity st1 epoch flags ps
          | .err e st1 => (st1, some e)) = (st', none) ↔
        (match appendModelCap capacity st epoch flags p with
          | .ok _ st1 => appendAllCap capacity st1 epoch flags ps
          | .err _ _ => none) = some st'
      cases appendModelCap capacity st epoch flags p with
      | ok seq st1 =>
          dsimp only
          exact ih st1 st'
      | err e st1 =>
          dsimp only
          simp

theorem appendAllCap_none_iff_try (capacity : Nat) (epoch flags : Nat)
    (ps : List RecPayload) (st : WriterState) :
    appendAllCap capacity st epoch flags ps = none ↔
      ∃ st' e, appendAllCapTry capacity st epoch flags ps = (st', some e) := by
  induction ps generalizing st with
  | nil => simp [appendAllCap, appendAllCapTry]
  | cons p ps ih =>
      change (match appendModelCap capacity st epoch flags p with
          | .ok _ st1 => appendAllCap capacity st1 epoch flags ps
          | .err _ _ => none) = none ↔
        ∃ st' e, (match appendModelCap capacity st epoch flags p with
          | .ok _ st1 => appendAllCapTry capacity st1 epoch flags ps
          | .err e st1 => (st1, some e)) = (st', some e)
      cases appendModelCap capacity st epoch flags p with
      | ok seq st1 =>
          dsimp only
          exact ih st1
      | err e st1 =>
          dsimp only
          simp

theorem appendAllCapTry_append_success (capacity : Nat) (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (ys : List RecPayload)
    (h : appendAllCap capacity st epoch flags xs = some stx) :
    appendAllCapTry capacity st epoch flags (xs ++ ys)
      = appendAllCapTry capacity stx epoch flags ys := by
  induction xs generalizing st with
  | nil =>
      change some st = some stx at h
      injection h with hst
      rw [hst]
      rfl
  | cons a xs ih =>
      unfold appendAllCap at h
      cases hmod : appendModelCap capacity st epoch flags a with
      | ok seq st1 =>
          rw [hmod] at h
          dsimp only at h
          rw [List.cons_append]
          change (match appendModelCap capacity st epoch flags a with
              | .ok _ st1 => appendAllCapTry capacity st1 epoch flags (xs ++ ys)
              | .err e st1 => (st1, some e))
            = appendAllCapTry capacity stx epoch flags ys
          rw [hmod]
          exact ih st1 h
      | err e st1 =>
          rw [hmod] at h
          dsimp only at h
          cases h

theorem appendAllCapTry_reject_after_success (capacity : Nat)
    (epoch flags : Nat)
    (xs : List RecPayload) (st stx stp : WriterState) (p : RecPayload)
    (e : AppendError)
    (hxs : appendAllCap capacity st epoch flags xs = some stx)
    (hp : appendModelCap capacity stx epoch flags p = .err e stp) :
    appendAllCapTry capacity st epoch flags (xs ++ [p]) = (stp, some e) ∧
      appendAllCap capacity st epoch flags (xs ++ [p]) = none := by
  have htry :=
    appendAllCapTry_append_success capacity epoch flags xs st stx [p] hxs
  have hcons : appendAllCapTry capacity stx epoch flags [p] = (stp, some e) :=
    appendAllCapTry_cons_err capacity epoch flags stx stp e p [] hp
  have hfinal : appendAllCapTry capacity st epoch flags (xs ++ [p])
      = (stp, some e) := by
    rw [htry, hcons]
  refine ⟨hfinal, ?_⟩
  exact (appendAllCap_none_iff_try capacity epoch flags (xs ++ [p]) st).mpr
    ⟨stp, e, hfinal⟩

theorem appendAllCapTry_reject_tooLarge (capacity : Nat) (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (hxs : appendAllCap capacity st epoch flags xs = some stx)
    (hp : maxPayloadBytes < payloadLen p) :
    appendAllCapTry capacity st epoch flags (xs ++ [p])
        = (stx, some .tooLarge) ∧
      appendAllCap capacity st epoch flags (xs ++ [p]) = none := by
  have hmod : appendModelCap capacity stx epoch flags p
      = .err .tooLarge stx :=
    appendCap_tooLarge (capacity := capacity) (st := stx) (epoch := epoch)
      (flags := flags) (p := p) hp
  exact appendAllCapTry_reject_after_success capacity epoch flags xs st stx stx p
    .tooLarge hxs hmod

theorem appendAllCapTry_reject_full (capacity : Nat) (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (hxs : appendAllCap capacity st epoch flags xs = some stx)
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : capacity < stx.used + (40 + payloadLen p)) :
    appendAllCapTry capacity st epoch flags (xs ++ [p])
        = (stx, some .full) ∧
      appendAllCap capacity st epoch flags (xs ++ [p]) = none := by
  have hmod : appendModelCap capacity stx epoch flags p
      = .err .full stx :=
    appendCap_full (capacity := capacity) (st := stx) (epoch := epoch)
      (flags := flags) (p := p) h1 h2
  exact appendAllCapTry_reject_after_success capacity epoch flags xs st stx stx p
    .full hxs hmod

theorem appendAllCapTry_reject_payloadError (capacity : Nat)
    (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (e : AppendError)
    (hxs : appendAllCap capacity st epoch flags xs = some stx)
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ capacity < stx.used + (40 + payloadLen p))
    (h3 : payloadError flags p = some e) :
    appendAllCapTry capacity st epoch flags (xs ++ [p]) = (stx, some e) ∧
      appendAllCap capacity st epoch flags (xs ++ [p]) = none := by
  have hmod : appendModelCap capacity stx epoch flags p = .err e stx :=
    appendCap_payloadError (capacity := capacity) (st := stx) (epoch := epoch)
      (flags := flags) (p := p) (e := e) h1 h2 h3
  exact appendAllCapTry_reject_after_success capacity epoch flags xs st stx stx p
    e hxs hmod

theorem appendAllCapTry_reject_seqExhausted (capacity : Nat)
    (epoch flags : Nat)
    (xs : List RecPayload) (st stx : WriterState) (p : RecPayload)
    (hxs : appendAllCap capacity st epoch flags xs = some stx)
    (h1 : ¬ maxPayloadBytes < payloadLen p)
    (h2 : ¬ capacity < stx.used + (40 + payloadLen p))
    (h3 : payloadError flags p = none)
    (h4 : ¬ stx.nextSeq < u64Max) :
    appendAllCapTry capacity st epoch flags (xs ++ [p])
      = ({ bytes := writeRecord stx.bytes
              (encodeRecord stx.nextSeq epoch flags p) stx.used,
           used := stx.used + (40 + payloadLen p),
           nextSeq := stx.nextSeq }, some .badHeader) ∧
      appendAllCap capacity st epoch flags (xs ++ [p]) = none := by
  have hmod := appendCap_seqExhausted (capacity := capacity) (st := stx)
    (epoch := epoch) (flags := flags) (p := p) h1 h2 h3 h4
  exact appendAllCapTry_reject_after_success capacity epoch flags xs st stx
    { bytes := writeRecord stx.bytes
        (encodeRecord stx.nextSeq epoch flags p) stx.used,
      used := stx.used + (40 + payloadLen p),
      nextSeq := stx.nextSeq } p .badHeader hxs hmod

theorem format_appendCapTry_success (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAllCapTry h.segmentBytes st0 epoch flags ps = (st', none) ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk st'.bytes
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps))
            st'.bytes := by
  obtain ⟨st0, st', hfmt, hall, hopen⟩ :=
    format_appendCap_reopen bs h epoch flags ps next hs he hb hmin hlen
      hflags hk hvalidPs hnext64 hnext
  refine ⟨st0, st', hfmt, ?_, hall, hopen⟩
  exact (appendAllCapTry_none_iff h.segmentBytes epoch flags ps st0 st').mpr hall

theorem format_appendCapTry_reject_full (bs : List Nat) (h : SegmentHeader)
    (epoch flags : Nat) (xs : List RecPayload) (p : RecPayload) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads xs ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidXs : ∀ q ∈ xs, payloadValid q)
    (hnext64 : 1 + xs.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 xs)) = some next)
    (hpMax : ¬ maxPayloadBytes < payloadLen p)
    (hfull : h.segmentBytes <
      segmentHeaderBytes + totalOf (pairFrom 1 xs) + (40 + payloadLen p)) :
    ∃ st0 stx,
      formatModel bs h = some st0 ∧
      appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
        = (stx, some .full) ∧
      appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p]) = none ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk stx.bytes
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 xs))
            stx.bytes := by
  obtain ⟨st0, stx, hfmt, hallx, hbx, hux, _⟩ :=
    format_appendCap_state bs h epoch flags xs hmin hlen hflags hk hvalidXs
      hnext64
  have hmod : appendModelCap h.segmentBytes stx epoch flags p
      = .err .full stx := by
    refine appendCap_full (capacity := h.segmentBytes) (st := stx)
      (epoch := epoch) (flags := flags) (p := p) hpMax ?_
    rw [hux]
    exact hfull
  have htry1 : appendAllCapTry h.segmentBytes stx epoch flags [p]
      = (stx, some .full) :=
    appendAllCapTry_cons_err h.segmentBytes epoch flags stx stx .full p [] hmod
  have htry := appendAllCapTry_append_success h.segmentBytes epoch flags xs
    st0 stx [p] hallx
  have htryFinal : appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
      = (stx, some .full) := by
    rw [htry, htry1]
  have hnone : appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p])
      = none :=
    (appendAllCap_none_iff_try h.segmentBytes epoch flags (xs ++ [p]) st0).mpr
      ⟨stx, .full, htryFinal⟩
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 xs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hq : q ∈ xs := pairFrom_mem_snd 1 xs seq q hmem
    have hlt : seq < 1 + xs.length := pairFrom_fst_lt 1 xs seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalidXs q hq) hseq
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 xs) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      totalOf_pairFrom, List.length_replicate]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have hopen := openSegment_ok_canon_suffix h epoch flags (pairFrom 1 xs)
    (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) next
    (bs.drop h.segmentBytes) hs he hb hcap hnext hparse
    (pairwise_pairFrom 1 xs)
  refine ⟨st0, stx, hfmt, htryFinal, hnone, ?_⟩
  rw [hbx]
  exact hopen

/-! ### Wave 30: torn tail inside a capacity-bounded segment with suffix -/

theorem zeroFrom_prefix_append (pre rest : List Nat) :
    zeroFrom (pre ++ rest) pre.length
      = pre ++ List.replicate rest.length 0 := by
  unfold zeroFrom
  have h1 : (pre ++ rest).take pre.length = pre := by
    rw [List.take_append_of_le_length (Nat.le_refl _),
      List.take_of_length_le (Nat.le_refl _)]
  rw [h1, List.length_append, Nat.add_sub_cancel_left]

theorem scanAux_encodeMany_tail_of_scan (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (ht : scanAux recordCrcOk (fun _ : Nat => true) 0 0 none
      (encodeMany epoch flags rs ++ junk)
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true }) :
    scanAux recordCrcOk (fun _ : Nat => true) (totalOf rs) rs.length
      (lastUniv none rs) junk
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true } := by
  have hgen := scanAux_encodeMany_none_gen epoch flags 0 0
    (fun _ : Nat => true) rs junk hparse hpw (fun _ _ _ => rfl)
  rw [hgen] at ht
  simpa using ht

theorem openSegment_ok_canon_tail (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk suf : List Nat) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (htail : scanAux recordCrcOk (fun _ : Nat => true) (totalOf rs) rs.length
      (lastUniv none rs) junk
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true }) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok next (segmentHeaderBytes + totalOf rs)
          ((encodeSegmentHeader h ++ encodeMany epoch flags rs) ++
            List.replicate junk.length 0 ++ suf) := by
  have hlen := encodeSegmentHeader_length h
  have hcan : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)).length = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hbslen : h.segmentBytes ≤
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)) ++ suf).length := by
    rw [List.length_append]
    omega
  have hhdr : parseHeader segmentHeaderCrcOk
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok h := by
    rw [List.append_assoc]
    exact parseHeader_encode_prefix h
      ((encodeMany epoch flags rs ++ junk) ++ suf)
      hs he hb hmin
  have hfit : ¬ ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf).length
      < h.segmentBytes := by
    omega
  have htake : (((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf).take h.segmentBytes)
      = encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk) := by
    rw [List.take_append_of_le_length (Nat.le_of_eq hcan.symm),
      List.take_of_length_le (Nat.le_of_eq hcan)]
  have hscan : scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf))
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true } := by
    unfold recordArea
    rw [htake]
    change scanAux recordCrcOk (fun _ => true) 0 0 none
      (List.drop 32 (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)))
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true }
    rw [← encodeSegmentHeader_length h]
    rw [List.drop_left]
    rw [scanAux_encodeMany_none_gen epoch flags 0 0
      (fun _ : Nat => true) rs junk hparse hpw (fun _ _ _ => rfl)]
    simpa using htail
  have hopen := openSegment_ok_spec recordCrcOk segmentHeaderCrcOk
    ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf) h
    { records := rs.length, used := totalOf rs,
      lastSeq := lastUniv none rs, tail := true }
    next hhdr hfit hscan hnext
  have hpre : (encodeSegmentHeader h ++ encodeMany epoch flags rs).length
      = segmentHeaderBytes + totalOf rs := by
    rw [List.length_append, encodeSegmentHeader_length, length_encodeMany]
    simp only [segmentHeaderBytes]
  have hprefix : encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk)
      = (encodeSegmentHeader h ++ encodeMany epoch flags rs) ++ junk := by
    simp only [List.append_assoc]
  have hdrop : (((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf).drop h.segmentBytes)
      = suf := by
    rw [List.drop_append_of_le_length (Nat.le_of_eq hcan.symm),
      List.drop_eq_nil_of_le (Nat.le_of_eq hcan), List.nil_append]
  simp only [↓reduceIte] at hopen
  rw [htake, hdrop] at hopen
  rw [hprefix, ← hpre, zeroFrom_prefix_append] at hopen
  rw [hpre] at hopen
  simpa only [List.append_assoc] using hopen

theorem openSegment_ok_canon_short_tail (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk suf : List Nat) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hcj : classify recordCrcOk junk = .short) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok next (segmentHeaderBytes + totalOf rs)
          ((encodeSegmentHeader h ++ encodeMany epoch flags rs) ++
            List.replicate junk.length 0 ++ suf) := by
  refine openSegment_ok_canon_tail h epoch flags rs junk suf next hs he hb
    hcap hnext hparse hpw ?_
  apply scanAux_encodeMany_tail_of_scan epoch flags rs junk hparse hpw
  exact scanAux_encodeMany_shortTail epoch flags rs junk (fun _ : Nat => true)
    hparse hpw (fun _ _ _ => rfl) hcj

theorem openSegment_ok_canon_incomplete_tail (h : SegmentHeader)
    (epoch flags : Nat) (rs : List (Nat × RecPayload)) (junk suf : List Nat)
    (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hcj : classify recordCrcOk junk = .incomplete) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok next (segmentHeaderBytes + totalOf rs)
          ((encodeSegmentHeader h ++ encodeMany epoch flags rs) ++
            List.replicate junk.length 0 ++ suf) := by
  refine openSegment_ok_canon_tail h epoch flags rs junk suf next hs he hb
    hcap hnext hparse hpw ?_
  apply scanAux_encodeMany_tail_of_scan epoch flags rs junk hparse hpw
  exact scanAux_encodeMany_incompleteTail epoch flags rs junk
    (fun _ : Nat => true) hparse hpw (fun _ _ _ => rfl) hcj

theorem openSegment_ok_canon_checksum_zero_tail (h : SegmentHeader)
    (epoch flags : Nat) (rs : List (Nat × RecPayload)) (junk suf : List Nat)
    (total next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hcj : classify recordCrcOk junk = .checksum total)
    (hz : allZero (junk.drop total) = true) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok next (segmentHeaderBytes + totalOf rs)
          ((encodeSegmentHeader h ++ encodeMany epoch flags rs) ++
            List.replicate junk.length 0 ++ suf) := by
  refine openSegment_ok_canon_tail h epoch flags rs junk suf next hs he hb
    hcap hnext hparse hpw ?_
  apply scanAux_encodeMany_tail_of_scan epoch flags rs junk hparse hpw
  exact scanAux_encodeMany_checksumZeroTail epoch flags rs junk
    (fun _ : Nat => true) total hparse hpw (fun _ _ _ => rfl) hcj hz

theorem openSegment_badTail_junk (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk suf : List Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hcj : classify recordCrcOk junk = .badMagic) :
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .err .badMagic := by
  have hlen := encodeSegmentHeader_length h
  have hcan : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)).length = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hbslen : h.segmentBytes ≤
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)) ++ suf).length := by
    rw [List.length_append]
    omega
  have hhdr : parseHeader segmentHeaderCrcOk
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok h := by
    rw [List.append_assoc]
    exact parseHeader_encode_prefix h
      ((encodeMany epoch flags rs ++ junk) ++ suf)
      hs he hb hmin
  have hfit : ¬ ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf).length
      < h.segmentBytes := by
    omega
  have htake : (((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf).take h.segmentBytes)
      = encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk) := by
    rw [List.take_append_of_le_length (Nat.le_of_eq hcan.symm),
      List.take_of_length_le (Nat.le_of_eq hcan)]
  have hscanErr : scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf))
      = .err .badMagic := by
    unfold recordArea
    rw [htake]
    change scanAux recordCrcOk (fun _ => true) 0 0 none
      (List.drop 32 (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)))
      = .err .badMagic
    rw [← encodeSegmentHeader_length h]
    rw [List.drop_left]
    exact scanAux_encodeMany_badTail epoch flags rs junk
      (fun _ : Nat => true) hparse hpw (fun _ _ _ => rfl) hcj
  rw [openSegment_spec recordCrcOk segmentHeaderCrcOk
    ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf) h hhdr hfit]
  refine openModel_scanError recordCrcOk h.segmentBytes _ .badMagic ?_ hscanErr
  omega

theorem format_appendCap_torn_short_tail_reopen (bs : List Nat)
    (h : SegmentHeader) (epoch flags : Nat) (ps : List RecPayload)
    (junk : List Nat) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next)
    (hcj : classify recordCrcOk junk = .short)
    (hjcap : junk.length =
      h.segmentBytes - segmentHeaderBytes - totalOf (pairFrom 1 ps)) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk
          ((encodeSegmentHeader h ++
            (encodeMany epoch flags (pairFrom 1 ps) ++ junk)) ++
            bs.drop h.segmentBytes)
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps))
            (((encodeSegmentHeader h ++
              encodeMany epoch flags (pairFrom 1 ps)) ++
              List.replicate junk.length 0) ++ bs.drop h.segmentBytes) := by
  obtain ⟨st0, st', hfmt, hall, _, _, _⟩ :=
    format_appendCap_state bs h epoch flags ps hmin hlen hflags hk
      hvalidPs hnext64
  have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq := by
    intro seq p tail hmem
    have hp : p ∈ ps := pairFrom_mem_snd 1 ps seq p hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq p hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags p tail hflags
      (hvalidPs p hp) hseq
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++ junk).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      hjcap, totalOf_pairFrom]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have hopen := openSegment_ok_canon_short_tail h epoch flags
    (pairFrom 1 ps) junk (bs.drop h.segmentBytes) next
    hs he hb hcap hnext hparse (pairwise_pairFrom 1 ps) hcj
  refine ⟨st0, st', hfmt, hall, ?_⟩
  exact hopen

theorem format_appendCap_torn_short_tail_reopen_cons_next (bs : List Nat)
    (h : SegmentHeader) (epoch flags : Nat) (p : RecPayload)
    (qs : List RecPayload) (junk : List Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads (p :: qs) ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ q ∈ p :: qs, payloadValid q)
    (hnext64 : 1 + (p :: qs).length ≤ u64Max)
    (hcj : classify recordCrcOk junk = .short)
    (hjcap : junk.length =
      h.segmentBytes - segmentHeaderBytes - totalOf (pairFrom 1 (p :: qs))) :
    ∃ st0 st', formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags (p :: qs) = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk
          ((encodeSegmentHeader h ++
            (encodeMany epoch flags (pairFrom 1 (p :: qs)) ++ junk)) ++
            bs.drop h.segmentBytes)
        = .ok (1 + (p :: qs).length)
            (segmentHeaderBytes + totalOf (pairFrom 1 (p :: qs)))
            (((encodeSegmentHeader h ++
              encodeMany epoch flags (pairFrom 1 (p :: qs))) ++
              List.replicate junk.length 0) ++ bs.drop h.segmentBytes) := by
  have hnext : appendSeq (lastUniv none (pairFrom 1 (p :: qs)))
      = some (1 + (p :: qs).length) :=
    appendSeq_lastUniv_pairFrom_cons 1 p qs (by omega)
  exact format_appendCap_torn_short_tail_reopen bs h epoch flags (p :: qs)
    junk (1 + (p :: qs).length) hs he hb hmin hlen hflags hk hvalidPs
    hnext64 hnext hcj hjcap

/-! ### Wave 31: epoch update across suffix-aware and torn-tail segments -/

theorem setEpochModel_open_canon_suffix (newEpoch epoch flags : Nat)
    (h : SegmentHeader) (rs : List (Nat × RecPayload)) (k next : Nat)
    (suf : List Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hnew : newEpoch < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    let h' : SegmentHeader := { h with instanceEpoch := newEpoch }
    setEpochModel
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf) newEpoch
      = some (((encodeSegmentHeader h' ++
          (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf), h')
      ∧ openSegmentModel recordCrcOk segmentHeaderCrcOk
          ((encodeSegmentHeader h' ++
            (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
        = .ok next (segmentHeaderBytes + totalOf rs)
            ((encodeSegmentHeader h' ++
              (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf) := by
  intro h'
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
    omega
  have hpbs : parseHeader segmentHeaderCrcOk
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
      = .ok h := by
    rw [List.append_assoc]
    exact parseHeader_encode_prefix h
      ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf)
      hs he hb hmin
  have hset := setEpochModel_ok
    ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
    newEpoch h hpbs
  have hdrop : ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf).drop
        segmentHeaderBytes
      = (encodeMany epoch flags rs ++ List.replicate k 0) ++ suf := by
    have hre : ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
        = encodeSegmentHeader h ++
          ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf) := by
      simp only [List.append_assoc]
    rw [hre]
    change List.drop 32 (encodeSegmentHeader h ++
      ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf)) = _
    rw [← encodeSegmentHeader_length h, List.drop_left]
  have hcap' : (encodeSegmentHeader h').length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length] at hcap ⊢
    exact hcap
  rw [hset]
  refine ⟨?_, ?_⟩
  · rw [hdrop]
    simp only [List.append_assoc]
    rfl
  · exact openSegment_ok_canon_suffix h' epoch flags rs k next suf
      hs hnew hb hcap' hnext hparse hpw

theorem setEpochModel_torn_short_tail_reopen (newEpoch epoch flags : Nat)
    (h : SegmentHeader) (rs : List (Nat × RecPayload)) (junk suf : List Nat)
    (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hnew : newEpoch < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hcj : classify recordCrcOk junk = .short) :
    let h' : SegmentHeader := { h with instanceEpoch := newEpoch }
    setEpochModel
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf) newEpoch
      = some (((encodeSegmentHeader h' ++
          (encodeMany epoch flags rs ++ junk)) ++ suf), h')
      ∧ openSegmentModel recordCrcOk segmentHeaderCrcOk
          ((encodeSegmentHeader h' ++
            (encodeMany epoch flags rs ++ junk)) ++ suf)
        = .ok next (segmentHeaderBytes + totalOf rs)
            ((encodeSegmentHeader h' ++ encodeMany epoch flags rs) ++
              List.replicate junk.length 0 ++ suf) := by
  intro h'
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
    omega
  have hpbs : parseHeader segmentHeaderCrcOk
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok h := by
    rw [List.append_assoc]
    exact parseHeader_encode_prefix h
      ((encodeMany epoch flags rs ++ junk) ++ suf)
      hs he hb hmin
  have hset := setEpochModel_ok
    ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf)
    newEpoch h hpbs
  have hdrop : ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) ++ suf).drop segmentHeaderBytes
      = (encodeMany epoch flags rs ++ junk) ++ suf := by
    have hre : ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)) ++ suf)
        = encodeSegmentHeader h ++
          ((encodeMany epoch flags rs ++ junk) ++ suf) := by
      simp only [List.append_assoc]
    rw [hre]
    change List.drop 32 (encodeSegmentHeader h ++
      ((encodeMany epoch flags rs ++ junk) ++ suf)) = _
    rw [← encodeSegmentHeader_length h, List.drop_left]
  have hcap' : (encodeSegmentHeader h').length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes := by
    rw [encodeSegmentHeader_length] at hcap ⊢
    exact hcap
  rw [hset]
  refine ⟨?_, ?_⟩
  · rw [hdrop]
    simp only [List.append_assoc]
    rfl
  · exact openSegment_ok_canon_short_tail h' epoch flags rs junk suf next
      hs hnew hb hcap' hnext hparse hpw hcj

theorem format_appendCap_setEpoch_reopen (bs : List Nat) (h : SegmentHeader)
    (epoch flags newEpoch : Nat) (ps : List RecPayload) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) (hnew : newEpoch < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next) :
    ∃ st0 st' bs' h',
      formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      setEpochModel st'.bytes newEpoch = some (bs', h') ∧
      h' = { h with instanceEpoch := newEpoch } ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk bs'
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) bs' := by
  obtain ⟨st0, st', hfmt, hall, hbstate, _, _⟩ :=
    format_appendCap_state bs h epoch flags ps hmin hlen hflags hk
      hvalidPs hnext64
  have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq := by
    intro seq p tail hmem
    have hp : p ∈ ps := pairFrom_mem_snd 1 ps seq p hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq p hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags p tail hflags
      (hvalidPs p hp) hseq
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads ps) 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      totalOf_pairFrom, List.length_replicate]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have hres := setEpochModel_open_canon_suffix newEpoch epoch flags h
    (pairFrom 1 ps) (h.segmentBytes - segmentHeaderBytes - sumPayloads ps)
    next (bs.drop h.segmentBytes) hs he hb hnew hcap hnext hparse
    (pairwise_pairFrom 1 ps)
  dsimp only at hres
  obtain ⟨hset, hopen⟩ := hres
  rw [← hbstate] at hset
  exact ⟨st0, st', _, { h with instanceEpoch := newEpoch },
    hfmt, hall, hset, rfl, hopen⟩

theorem format_appendCap_setEpoch_reopen_cons_next (bs : List Nat)
    (h : SegmentHeader) (epoch flags newEpoch : Nat) (p : RecPayload)
    (qs : List RecPayload)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) (hnew : newEpoch < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads (p :: qs) ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ q ∈ p :: qs, payloadValid q)
    (hnext64 : 1 + (p :: qs).length ≤ u64Max) :
    ∃ st0 st' bs' h',
      formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags (p :: qs) = some st' ∧
      setEpochModel st'.bytes newEpoch = some (bs', h') ∧
      h' = { h with instanceEpoch := newEpoch } ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk bs'
        = .ok (1 + (p :: qs).length)
            (segmentHeaderBytes + totalOf (pairFrom 1 (p :: qs))) bs' := by
  have hnext : appendSeq (lastUniv none (pairFrom 1 (p :: qs)))
      = some (1 + (p :: qs).length) :=
    appendSeq_lastUniv_pairFrom_cons 1 p qs (by omega)
  exact format_appendCap_setEpoch_reopen bs h epoch flags newEpoch (p :: qs)
    (1 + (p :: qs).length) hs he hb hnew hmin hlen hflags hk hvalidPs
    hnext64 hnext

theorem format_appendCap_torn_short_tail_setEpoch_reopen (bs : List Nat)
    (h : SegmentHeader) (epoch flags newEpoch : Nat) (ps : List RecPayload)
    (junk : List Nat) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) (hnew : newEpoch < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ p ∈ ps, payloadValid p)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next)
    (hcj : classify recordCrcOk junk = .short)
    (hjcap : junk.length =
      h.segmentBytes - segmentHeaderBytes - totalOf (pairFrom 1 ps)) :
    ∃ st0 st' bs' h',
      formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      setEpochModel
          ((encodeSegmentHeader h ++
            (encodeMany epoch flags (pairFrom 1 ps) ++ junk)) ++
            bs.drop h.segmentBytes) newEpoch
        = some (bs', h') ∧
      h' = { h with instanceEpoch := newEpoch } ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk bs'
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps))
            (((encodeSegmentHeader h' ++
              encodeMany epoch flags (pairFrom 1 ps)) ++
              List.replicate junk.length 0) ++ bs.drop h.segmentBytes) := by
  obtain ⟨st0, st', hfmt, hall, _, _, _⟩ :=
    format_appendCap_state bs h epoch flags ps hmin hlen hflags hk
      hvalidPs hnext64
  have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq := by
    intro seq p tail hmem
    have hp : p ∈ ps := pairFrom_mem_snd 1 ps seq p hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq p hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags p tail hflags
      (hvalidPs p hp) hseq
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++ junk).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      hjcap, totalOf_pairFrom]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have hres := setEpochModel_torn_short_tail_reopen newEpoch epoch flags h
    (pairFrom 1 ps) junk (bs.drop h.segmentBytes) next
    hs he hb hnew hcap hnext hparse (pairwise_pairFrom 1 ps) hcj
  dsimp only at hres
  obtain ⟨hset, hopen⟩ := hres
  exact ⟨st0, st', _, { h with instanceEpoch := newEpoch },
    hfmt, hall, hset, rfl, hopen⟩

theorem setEpochModel_canon_suffix_scan (newEpoch epoch flags : Nat)
    (h : SegmentHeader) (rs : List (Nat × RecPayload)) (k : Nat)
    (suf : List Nat)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    let h' : SegmentHeader := { h with instanceEpoch := newEpoch }
    scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes
        ((encodeSegmentHeader h' ++
          (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf))
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := false } := by
  intro h'
  have hbsdrop : ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf).drop
        segmentHeaderBytes
      = (encodeMany epoch flags rs ++ List.replicate k 0) ++ suf := by
    have hre : ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
        = encodeSegmentHeader h ++
          ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf) := by
      simp only [List.append_assoc]
    rw [hre]
    change List.drop 32 (encodeSegmentHeader h ++
      ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf)) = _
    rw [← encodeSegmentHeader_length h, List.drop_left]
  have hrec := recordArea_setEpochModel
    ((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf)
    h.segmentBytes h'
  rw [hbsdrop] at hrec
  have hnewsame : encodeSegmentHeader h' ++
      ((encodeMany epoch flags rs ++ List.replicate k 0) ++ suf)
      = ((encodeSegmentHeader h' ++
        (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf) := by
    simp only [List.append_assoc]
  rw [← hnewsame, hrec]
  have hcan : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)).length
      = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  have htake : (((encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)) ++ suf).take
        h.segmentBytes)
      = encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0) := by
    rw [List.take_append_of_le_length (Nat.le_of_eq hcan.symm),
      List.take_of_length_le (Nat.le_of_eq hcan)]
  unfold recordArea
  rw [htake]
  change scanAux recordCrcOk (fun _ => true) 0 0 none
    (List.drop 32 (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)))
    = .ok { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := false }
  rw [← encodeSegmentHeader_length h, List.drop_left]
  exact scanAux_encodeMany_zero epoch flags rs k hparse hpw

/-! ### Wave 32: reopen and scan behavior after capacity-aware rejections -/

theorem pairFrom_append_single (n : Nat) (xs : List RecPayload)
    (p : RecPayload) :
    pairFrom n (xs ++ [p]) = pairFrom n xs ++ [(n + xs.length, p)] := by
  induction xs generalizing n with
  | nil => simp [pairFrom]
  | cons a as ih =>
      change (n, a) :: pairFrom (n + 1) (as ++ [p])
        = ((n, a) :: pairFrom (n + 1) as) ++ [(n + (as.length + 1), p)]
      rw [List.cons_append, ih (n + 1)]
      have hidx : n + (as.length + 1) = n + 1 + as.length := by omega
      rw [hidx]

theorem format_appendCapTry_reject_tooLarge_reopen (bs : List Nat)
    (h : SegmentHeader) (epoch flags : Nat) (xs : List RecPayload)
    (p : RecPayload) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads xs ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidXs : ∀ q ∈ xs, payloadValid q)
    (hnext64 : 1 + xs.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 xs)) = some next)
    (hp : maxPayloadBytes < payloadLen p) :
    ∃ st0 stx,
      formatModel bs h = some st0 ∧
      appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
        = (stx, some .tooLarge) ∧
      appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p]) = none ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk stx.bytes
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 xs))
            stx.bytes := by
  obtain ⟨st0, stx, hfmt, hallx, hopen⟩ :=
    format_appendCap_reopen bs h epoch flags xs next hs he hb hmin hlen
      hflags hk hvalidXs hnext64 hnext
  obtain ⟨htry, hnone⟩ := appendAllCapTry_reject_tooLarge h.segmentBytes
    epoch flags xs st0 stx p hallx hp
  exact ⟨st0, stx, hfmt, htry, hnone, hopen⟩

theorem format_appendCapTry_reject_payloadError_reopen (bs : List Nat)
    (h : SegmentHeader) (epoch flags : Nat) (xs : List RecPayload)
    (p : RecPayload) (e : AppendError) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads xs ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidXs : ∀ q ∈ xs, payloadValid q)
    (hnext64 : 1 + xs.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 xs)) = some next)
    (hpMax : ¬ maxPayloadBytes < payloadLen p)
    (hpErr : payloadError flags p = some e)
    (hfit : sumPayloads xs + (40 + payloadLen p) ≤
      h.segmentBytes - segmentHeaderBytes) :
    ∃ st0 stx,
      formatModel bs h = some st0 ∧
      appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
        = (stx, some e) ∧
      appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p]) = none ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk stx.bytes
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 xs))
            stx.bytes := by
  obtain ⟨st0, stx, hfmt, hallx, hbx, hux, _⟩ :=
    format_appendCap_state bs h epoch flags xs hmin hlen hflags hk
      hvalidXs hnext64
  have h2 : ¬ h.segmentBytes < stx.used + (40 + payloadLen p) := by
    rw [hux, totalOf_pairFrom]
    simp only [segmentHeaderBytes] at hmin hfit ⊢
    omega
  obtain ⟨htry, hnone⟩ := appendAllCapTry_reject_payloadError h.segmentBytes
    epoch flags xs st0 stx p e hallx hpMax h2 hpErr
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 xs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hq : q ∈ xs := pairFrom_mem_snd 1 xs seq q hmem
    have hlt : seq < 1 + xs.length := pairFrom_fst_lt 1 xs seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalidXs q hq) hseq
  have hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 xs) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      totalOf_pairFrom, List.length_replicate]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have hopen := openSegment_ok_canon_suffix h epoch flags (pairFrom 1 xs)
    (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) next
    (bs.drop h.segmentBytes) hs he hb hcap hnext hparse
    (pairwise_pairFrom 1 xs)
  refine ⟨st0, stx, hfmt, htry, hnone, ?_⟩
  rw [hbx]
  exact hopen

theorem format_appendCapTry_reject_full_scan (bs : List Nat)
    (h : SegmentHeader) (epoch flags : Nat) (xs : List RecPayload)
    (p : RecPayload)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads xs ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidXs : ∀ q ∈ xs, payloadValid q)
    (hnext64 : 1 + xs.length ≤ u64Max)
    (hpMax : ¬ maxPayloadBytes < payloadLen p)
    (hfull : h.segmentBytes <
      segmentHeaderBytes + totalOf (pairFrom 1 xs) + (40 + payloadLen p)) :
    ∃ st0 stx,
      formatModel bs h = some st0 ∧
      appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
        = (stx, some .full) ∧
      appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p]) = none ∧
      scanAux recordCrcOk (fun _ => true) 0 0 none
          ((stx.bytes.take h.segmentBytes).drop segmentHeaderBytes)
        = .ok { records := xs.length, used := sumPayloads xs,
                lastSeq := lastUniv none (pairFrom 1 xs), tail := false } := by
  obtain ⟨st0, stx, hfmt, hallx, hbx, hux, _⟩ :=
    format_appendCap_state bs h epoch flags xs hmin hlen hflags hk
      hvalidXs hnext64
  have husedX : stx.used = segmentHeaderBytes + totalOf (pairFrom 1 xs) := hux
  have hmod : appendModelCap h.segmentBytes stx epoch flags p
      = .err .full stx := by
    refine appendCap_full (capacity := h.segmentBytes) (st := stx)
      (epoch := epoch) (flags := flags) (p := p) hpMax ?_
    rw [husedX]
    exact hfull
  have htry1 : appendAllCapTry h.segmentBytes stx epoch flags [p]
      = (stx, some .full) :=
    appendAllCapTry_cons_err h.segmentBytes epoch flags stx stx .full p [] hmod
  have htry := appendAllCapTry_append_success h.segmentBytes epoch flags xs
    st0 stx [p] hallx
  have htryFinal : appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
      = (stx, some .full) := by
    rw [htry, htry1]
  have hnone : appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p])
      = none :=
    (appendAllCap_none_iff_try h.segmentBytes epoch flags (xs ++ [p]) st0).mpr
      ⟨stx, .full, htryFinal⟩
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 xs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hq : q ∈ xs := pairFrom_mem_snd 1 xs seq q hmem
    have hlt : seq < 1 + xs.length := pairFrom_fst_lt 1 xs seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalidXs q hq) hseq
  have hcap : (encodeSegmentHeader h ++
      (encodeMany epoch flags (pairFrom 1 xs) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0)).length
      = h.segmentBytes := by
    rw [List.length_append, encodeSegmentHeader_length, List.length_append,
      length_encodeMany, totalOf_pairFrom, List.length_replicate]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have htake : (stx.bytes.take h.segmentBytes)
      = encodeSegmentHeader h ++
          (encodeMany epoch flags (pairFrom 1 xs) ++
            List.replicate
              (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0) := by
    rw [hbx]
    have hre : ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 xs) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0)) ++
        bs.drop h.segmentBytes)
        = (encodeSegmentHeader h ++
          (encodeMany epoch flags (pairFrom 1 xs) ++
            List.replicate
              (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0)) ++
          bs.drop h.segmentBytes := rfl
    rw [hre, List.take_append_of_le_length (Nat.le_of_eq hcap.symm),
      List.take_of_length_le (Nat.le_of_eq hcap)]
  refine ⟨st0, stx, hfmt, htryFinal, hnone, ?_⟩
  rw [htake]
  change scanAux recordCrcOk (fun _ => true) 0 0 none
    (List.drop 32 (encodeSegmentHeader h ++
      (encodeMany epoch flags (pairFrom 1 xs) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0)))
    = .ok { records := xs.length, used := sumPayloads xs,
            lastSeq := lastUniv none (pairFrom 1 xs), tail := false }
  rw [← encodeSegmentHeader_length h, List.drop_left]
  simpa only [pairFrom_length, totalOf_pairFrom] using
    scanAux_encodeMany_zero epoch flags (pairFrom 1 xs)
      (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) hparse
      (pairwise_pairFrom 1 xs)

theorem format_appendCapTry_reject_seqExhausted_reopen (bs : List Nat)
    (h : SegmentHeader) (epoch flags : Nat) (xs : List RecPayload)
    (p : RecPayload)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads xs ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidXs : ∀ q ∈ xs, payloadValid q)
    (hmax : 1 + xs.length = u64Max)
    (hpvalid : payloadValid p)
    (hfit : sumPayloads xs + (40 + payloadLen p) ≤
      h.segmentBytes - segmentHeaderBytes) :
    ∃ st0 stx stx',
      formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags xs = some stx ∧
      appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
        = (stx', some .badHeader) ∧
      appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p]) = none ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk stx'.bytes
        = .err .badHeader := by
  have hnext64 : 1 + xs.length ≤ u64Max := by omega
  obtain ⟨st0, stx, hfmt, hallx, hbx, hux, hn⟩ :=
    format_appendCap_state bs h epoch flags xs hmin hlen hflags hk
      hvalidXs hnext64
  have hpMax : ¬ maxPayloadBytes < payloadLen p := by
    have := hpvalid.1
    omega
  have hpErr : payloadError flags p = none :=
    payloadError_none_of_valid flags p hflags hpvalid
  have h2 : ¬ h.segmentBytes < stx.used + (40 + payloadLen p) := by
    rw [hux, totalOf_pairFrom]
    simp only [segmentHeaderBytes] at hmin hfit ⊢
    omega
  have h4 : ¬ stx.nextSeq < u64Max := by
    rw [hn, hmax]
    omega
  have hmod := appendCap_seqExhausted (capacity := h.segmentBytes)
    (st := stx) (epoch := epoch) (flags := flags) (p := p)
    hpMax h2 hpErr h4
  let stx' : WriterState :=
    { bytes := writeRecord stx.bytes
        (encodeRecord stx.nextSeq epoch flags p) stx.used,
      used := stx.used + (40 + payloadLen p),
      nextSeq := stx.nextSeq }
  have hstate : appendAllCapTry h.segmentBytes stx epoch flags [p]
      = (stx', some .badHeader) :=
    appendAllCapTry_cons_err h.segmentBytes epoch flags stx stx' .badHeader p []
      hmod
  have htry := appendAllCapTry_append_success h.segmentBytes epoch flags xs
    st0 stx [p] hallx
  have htryFinal : appendAllCapTry h.segmentBytes st0 epoch flags (xs ++ [p])
      = (stx', some .badHeader) := by
    rw [htry, hstate]
  have hnone : appendAllCap h.segmentBytes st0 epoch flags (xs ++ [p])
      = none :=
    (appendAllCap_none_iff_try h.segmentBytes epoch flags (xs ++ [p]) st0).mpr
      ⟨stx', .badHeader, htryFinal⟩
  refine ⟨st0, stx, stx', hfmt, hallx, htryFinal, hnone, ?_⟩
  change openSegmentModel recordCrcOk segmentHeaderCrcOk
    (writeRecord stx.bytes (encodeRecord stx.nextSeq epoch flags p) stx.used)
      = .err .badHeader
  have hsum : sumPayloads (xs ++ [p])
      = sumPayloads xs + (40 + payloadLen p) := by
    rw [← totalOf_pairFrom 1 (xs ++ [p]), pairFrom_append_single,
      totalOf_append_single, totalOf_pairFrom]
  have hk1 : 40 + payloadLen p ≤
      h.segmentBytes - segmentHeaderBytes - sumPayloads xs := by
    simp only [segmentHeaderBytes] at hmin hfit ⊢
    omega
  have hnewbytes : writeRecord stx.bytes
      (encodeRecord stx.nextSeq epoch flags p) stx.used
      = ((encodeSegmentHeader h ++
          (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
            List.replicate
              (h.segmentBytes - segmentHeaderBytes -
                sumPayloads (xs ++ [p])) 0)) ++
          bs.drop h.segmentBytes) := by
    rw [hbx, hux]
    have hre : ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 xs) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0)) ++
        bs.drop h.segmentBytes)
        = encodeSegmentHeader h ++
          ((encodeMany epoch flags (pairFrom 1 xs) ++
            List.replicate
              (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0) ++
            bs.drop h.segmentBytes) := by
      simp only [List.append_assoc]
    have husedEq : segmentHeaderBytes + totalOf (pairFrom 1 xs)
        = (encodeSegmentHeader h).length + totalOf (pairFrom 1 xs) := by
      rw [encodeSegmentHeader_length]
      simp only [segmentHeaderBytes]
    rw [hre, husedEq]
    rw [writeRecord_prefix (encodeSegmentHeader h)
      ((encodeMany epoch flags (pairFrom 1 xs) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) 0) ++
        bs.drop h.segmentBytes)
      (encodeRecord stx.nextSeq epoch flags p)
      (totalOf (pairFrom 1 xs))]
    rw [writeRecord_encodeMany_suffix epoch flags (pairFrom 1 xs)
      stx.nextSeq p
      (h.segmentBytes - segmentHeaderBytes - sumPayloads xs)
      (bs.drop h.segmentBytes) hk1]
    have hpair : (pairFrom 1 xs ++ [(stx.nextSeq, p)])
        = pairFrom 1 (xs ++ [p]) := by
      rw [hn, pairFrom_append_single]
    have hzeros : (h.segmentBytes - segmentHeaderBytes - sumPayloads xs) -
        (40 + payloadLen p)
        = h.segmentBytes - segmentHeaderBytes - sumPayloads (xs ++ [p]) := by
      rw [hsum]
      omega
    rw [hpair, hzeros]
    simp only [List.append_assoc]
  rw [hnewbytes]
  have hcap' : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads (xs ++ [p])) 0).length
      = h.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      totalOf_pairFrom, List.length_replicate, hsum]
    simp only [segmentHeaderBytes] at hmin hfit ⊢
    omega
  have hcan : (encodeSegmentHeader h ++
      (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads (xs ++ [p])) 0)).length
      = h.segmentBytes := by
    rw [List.length_append]
    exact hcap'
  have hhdr : parseHeader segmentHeaderCrcOk
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes - sumPayloads (xs ++ [p])) 0)) ++
        bs.drop h.segmentBytes)
      = .ok h := by
    rw [List.append_assoc]
    exact parseHeader_encode_prefix h _ hs he hb hmin
  have hfitlen : ¬ (((encodeSegmentHeader h ++
      (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
        List.replicate
          (h.segmentBytes - segmentHeaderBytes - sumPayloads (xs ++ [p])) 0)) ++
        bs.drop h.segmentBytes).length < h.segmentBytes) := by
    rw [List.length_append]
    omega
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 (xs ++ [p]) →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    rw [pairFrom_append_single] at hmem
    rcases List.mem_append.mp hmem with h | h
    · have hq : q ∈ xs := pairFrom_mem_snd 1 xs seq q h
      have hlt : seq < 1 + xs.length := pairFrom_fst_lt 1 xs seq q h
      have hseq : seq < 2 ^ 64 := by
        have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
        omega
      exact parseRecord_encode_valid_append seq epoch flags q tail hflags
        (hvalidXs q hq) hseq
    · rw [List.mem_singleton] at h
      have hqp : q = p := congrArg Prod.snd h
      have hsp : seq = 1 + xs.length := congrArg Prod.fst h
      rw [hqp, hsp]
      exact parseRecord_encode_valid_append (1 + xs.length) epoch flags p tail
        hflags hpvalid (by rw [hmax]; unfold u64Max; omega)
  have hlast : lastUniv none (pairFrom 1 (xs ++ [p])) = some u64Max := by
    rw [pairFrom_append_single, lastUniv_append_single, hmax]
  have hnextnone : appendSeq (lastUniv none (pairFrom 1 (xs ++ [p]))) = none := by
    rw [hlast]
    exact appendSeq_none_at_max
  have hscan : scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
            List.replicate
              (h.segmentBytes - segmentHeaderBytes -
                sumPayloads (xs ++ [p])) 0)) ++
          bs.drop h.segmentBytes))
      = .ok { records := (pairFrom 1 (xs ++ [p])).length,
              used := totalOf (pairFrom 1 (xs ++ [p])),
              lastSeq := lastUniv none (pairFrom 1 (xs ++ [p])),
              tail := false } := by
    unfold recordArea
    have htake : (((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes -
              sumPayloads (xs ++ [p])) 0)) ++
        bs.drop h.segmentBytes).take h.segmentBytes)
        = encodeSegmentHeader h ++
            (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
              List.replicate
                (h.segmentBytes - segmentHeaderBytes -
                  sumPayloads (xs ++ [p])) 0) := by
      rw [List.take_append_of_le_length (Nat.le_of_eq hcan.symm),
        List.take_of_length_le (Nat.le_of_eq hcan)]
    rw [htake]
    change scanAux recordCrcOk (fun _ => true) 0 0 none
      (List.drop 32 (encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes -
              sumPayloads (xs ++ [p])) 0)))
      = .ok { records := (pairFrom 1 (xs ++ [p])).length,
              used := totalOf (pairFrom 1 (xs ++ [p])),
              lastSeq := lastUniv none (pairFrom 1 (xs ++ [p])),
              tail := false }
    rw [← encodeSegmentHeader_length h, List.drop_left]
    exact scanAux_encodeMany_zero epoch flags (pairFrom 1 (xs ++ [p]))
      (h.segmentBytes - segmentHeaderBytes - sumPayloads (xs ++ [p]))
      hparse (pairwise_pairFrom 1 (xs ++ [p]))
  rw [openSegment_spec recordCrcOk segmentHeaderCrcOk _ h hhdr hfitlen]
  refine openModel_nextExhausted recordCrcOk h.segmentBytes _
    { records := (pairFrom 1 (xs ++ [p])).length,
      used := totalOf (pairFrom 1 (xs ++ [p])),
      lastSeq := lastUniv none (pairFrom 1 (xs ++ [p])),
      tail := false } ?_ hscan hnextnone
  have hbnd := parseHeader_ok_bounds segmentHeaderCrcOk _ h hhdr
  have hle : h.segmentBytes ≤
      (((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 (xs ++ [p])) ++
          List.replicate
            (h.segmentBytes - segmentHeaderBytes -
              sumPayloads (xs ++ [p])) 0)) ++
        bs.drop h.segmentBytes)).length := Nat.le_of_not_gt hfitlen
  omega

/-! ### Wave 33: torn-tail recovery stability and short-tail capacity -/

theorem openSegment_ok_canon_tail_stable (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk suf : List Nat) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (htail : scanAux recordCrcOk (fun _ : Nat => true) (totalOf rs) rs.length
      (lastUniv none rs) junk
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := true }) :
    let recovered : List Nat :=
      ((encodeSegmentHeader h ++ encodeMany epoch flags rs) ++
        List.replicate junk.length 0 ++ suf)
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok next (segmentHeaderBytes + totalOf rs) recovered ∧
    openSegmentModel recordCrcOk segmentHeaderCrcOk recovered
      = .ok next (segmentHeaderBytes + totalOf rs) recovered := by
  intro recovered
  have hopen := openSegment_ok_canon_tail h epoch flags rs junk suf next
    hs he hb hcap hnext hparse hpw htail
  refine ⟨hopen, ?_⟩
  have hcap0 : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate junk.length 0).length
      = h.segmentBytes := by
    rw [List.length_append, length_encodeMany, List.length_replicate]
    rw [List.length_append, length_encodeMany] at hcap
    omega
  have hsuf := openSegment_ok_canon_suffix h epoch flags rs junk.length next suf
    hs he hb hcap0 hnext hparse hpw
  simpa [recovered, List.append_assoc] using hsuf

theorem openSegment_short_tail_recovered_append_full (h : SegmentHeader)
    (epoch flags : Nat) (rs : List (Nat × RecPayload)) (junk suf : List Nat)
    (next : Nat) (p : RecPayload)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hcj : classify recordCrcOk junk = .short)
    (hjlen : junk.length < recordHeaderBytes)
    (hpMax : ¬ maxPayloadBytes < payloadLen p) :
    let recovered : List Nat :=
      ((encodeSegmentHeader h ++ encodeMany epoch flags rs) ++
        List.replicate junk.length 0 ++ suf)
    openSegmentModel recordCrcOk segmentHeaderCrcOk
        ((encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ junk)) ++ suf)
      = .ok next (segmentHeaderBytes + totalOf rs) recovered ∧
    appendModelCap h.segmentBytes
        { bytes := recovered, used := segmentHeaderBytes + totalOf rs,
          nextSeq := next } epoch flags p
      = .err .full
        { bytes := recovered, used := segmentHeaderBytes + totalOf rs,
          nextSeq := next } ∧
    appendAllCap h.segmentBytes
        { bytes := recovered, used := segmentHeaderBytes + totalOf rs,
          nextSeq := next } epoch flags [p] = none := by
  intro recovered
  have hopen := openSegment_ok_canon_short_tail h epoch flags rs junk suf next
    hs he hb hcap hnext hparse hpw hcj
  have hlenE : (encodeMany epoch flags rs).length = totalOf rs :=
    length_encodeMany epoch flags rs
  have h2 : h.segmentBytes <
      (segmentHeaderBytes + totalOf rs) + (40 + payloadLen p) := by
    rw [List.length_append, hlenE] at hcap
    simp only [recordHeaderBytes, segmentHeaderBytes,
      encodeSegmentHeader_length] at hjlen hcap ⊢
    omega
  have hmod : appendModelCap h.segmentBytes
      { bytes := recovered, used := segmentHeaderBytes + totalOf rs,
        nextSeq := next } epoch flags p
      = .err .full
        { bytes := recovered, used := segmentHeaderBytes + totalOf rs,
          nextSeq := next } := by
    refine appendCap_full (capacity := h.segmentBytes) (st := _)
      (epoch := epoch) (flags := flags) (p := p) hpMax ?_
    exact h2
  have hnone : appendAllCap h.segmentBytes
      { bytes := recovered, used := segmentHeaderBytes + totalOf rs,
        nextSeq := next } epoch flags [p] = none := by
    change (match appendModelCap h.segmentBytes
        { bytes := recovered, used := segmentHeaderBytes + totalOf rs,
          nextSeq := next } epoch flags p with
      | .ok _ st' => appendAllCap h.segmentBytes st' epoch flags []
      | .err _ _ => none) = none
    rw [hmod]
  exact ⟨hopen, hmod, hnone⟩

theorem format_appendCap_torn_short_tail_append_full (bs : List Nat)
    (h : SegmentHeader) (epoch flags : Nat) (ps : List RecPayload)
    (junk : List Nat) (p : RecPayload) (next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ h.segmentBytes)
    (hlen : h.segmentBytes ≤ bs.length)
    (hflags : flags ≤ 1)
    (hk : sumPayloads ps ≤ h.segmentBytes - segmentHeaderBytes)
    (hvalidPs : ∀ q ∈ ps, payloadValid q)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next)
    (hcj : classify recordCrcOk junk = .short)
    (hjlen : junk.length < recordHeaderBytes)
    (hjcap : junk.length =
      h.segmentBytes - segmentHeaderBytes - totalOf (pairFrom 1 ps))
    (hpMax : ¬ maxPayloadBytes < payloadLen p) :
    let recovered : List Nat :=
      (((encodeSegmentHeader h ++
        encodeMany epoch flags (pairFrom 1 ps)) ++
        List.replicate junk.length 0) ++ bs.drop h.segmentBytes)
    ∃ st0 st',
      formatModel bs h = some st0 ∧
      appendAllCap h.segmentBytes st0 epoch flags ps = some st' ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk
          ((encodeSegmentHeader h ++
            (encodeMany epoch flags (pairFrom 1 ps) ++ junk)) ++
            bs.drop h.segmentBytes)
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered ∧
      appendModelCap h.segmentBytes
          { bytes := recovered,
            used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
            nextSeq := next } epoch flags p
        = .err .full
          { bytes := recovered,
            used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
            nextSeq := next } ∧
      appendAllCap h.segmentBytes
          { bytes := recovered,
            used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
            nextSeq := next } epoch flags [p] = none := by
  intro recovered
  obtain ⟨st0, st', hfmt, hall, hopen⟩ :=
    format_appendCap_torn_short_tail_reopen bs h epoch flags ps junk next
      hs he hb hmin hlen hflags hk hvalidPs hnext64 hnext hcj hjcap
  have hseg : h.segmentBytes =
      segmentHeaderBytes + totalOf (pairFrom 1 ps) + junk.length := by
    rw [hjcap, totalOf_pairFrom]
    simp only [segmentHeaderBytes] at hmin hk ⊢
    omega
  have h2 : h.segmentBytes <
      (segmentHeaderBytes + totalOf (pairFrom 1 ps)) +
        (40 + payloadLen p) := by
    rw [hseg]
    simp only [recordHeaderBytes] at hjlen
    omega
  have hmod : appendModelCap h.segmentBytes
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next } epoch flags p
      = .err .full
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } := by
    refine appendCap_full (capacity := h.segmentBytes) (st := _)
      (epoch := epoch) (flags := flags) (p := p) hpMax ?_
    exact h2
  have hnone : appendAllCap h.segmentBytes
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next } epoch flags [p] = none := by
    change (match appendModelCap h.segmentBytes
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } epoch flags p with
      | .ok _ st' => appendAllCap h.segmentBytes st' epoch flags []
      | .err _ _ => none) = none
    rw [hmod]
  exact ⟨st0, st', hfmt, hall, hopen, hmod, hnone⟩

/-! ### Wave 34: reopen-publish-epoch lifecycle on a torn-tail segment -/

theorem openSegment_torn_incomplete_publish_reopen (h : SegmentHeader)
    (epoch flags newEpoch : Nat) (ps : List RecPayload) (junk suf : List Nat)
    (prev next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) (hnew : newEpoch < 2 ^ 32)
    (hflags : flags ≤ 1)
    (hvalidPs : ∀ q ∈ ps, payloadValid q)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next)
    (hnextlt : next < u64Max)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++ junk).length = h.segmentBytes)
    (hcj : classify recordCrcOk junk = .incomplete)
    (hj52 : 40 + 12 ≤ junk.length) :
    let torn : List Nat :=
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 ps) ++ junk)) ++ suf)
    let recovered : List Nat :=
      (((encodeSegmentHeader h ++
        encodeMany epoch flags (pairFrom 1 ps)) ++
        List.replicate junk.length 0) ++ suf)
    ∃ stEpoch finalBytes finalHdr,
      openSegmentModel recordCrcOk segmentHeaderCrcOk torn
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered ∧
      appendAllCap h.segmentBytes
          { bytes := recovered,
            used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
            nextSeq := next } epoch flags [RecPayload.instance prev next]
        = some stEpoch ∧
      setEpochModel stEpoch.bytes newEpoch = some (finalBytes, finalHdr) ∧
      finalHdr = { h with instanceEpoch := newEpoch } ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk finalBytes
        = .ok (next + 1)
            (segmentHeaderBytes +
              totalOf (pairFrom 1 ps ++ [(next, RecPayload.instance prev next)]))
            finalBytes := by
  intro torn recovered
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hq : q ∈ ps := pairFrom_mem_snd 1 ps seq q hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalidPs q hq) hseq
  have hopen1 : openSegmentModel recordCrcOk segmentHeaderCrcOk torn
      = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered :=
    openSegment_ok_canon_incomplete_tail h epoch flags (pairFrom 1 ps) junk suf
      next hs he hb hcap hnext hparse (pairwise_pairFrom 1 ps) hcj
  have hbytes : recovered = ((encodeSegmentHeader h ++
      encodeMany epoch flags (pairFrom 1 ps)) ++
      List.replicate junk.length 0) ++ suf := rfl
  have hused : segmentHeaderBytes + totalOf (pairFrom 1 ps)
      = (encodeSegmentHeader h).length + totalOf (pairFrom 1 ps) := by
    rw [encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
  have hcap' : h.segmentBytes = (encodeSegmentHeader h).length +
      totalOf (pairFrom 1 ps) + junk.length := by
    rw [List.length_append, length_encodeMany] at hcap
    omega
  have hsum52 : sumPayloads [RecPayload.instance prev next] = 52 := rfl
  have hpv : payloadValid (RecPayload.instance prev next) := by
    simp [payloadValid, payloadLen, maxPayloadBytes, dataOf] <;>
      omega
  have hplmax : ∀ q ∈ [RecPayload.instance prev next],
      ¬ maxPayloadBytes < payloadLen q := by
    intro q hq
    simp only [List.mem_singleton] at hq
    subst hq
    simp [payloadLen, maxPayloadBytes]
  have hpayload : ∀ q ∈ [RecPayload.instance prev next],
      payloadError flags q = none := by
    intro q hq
    simp only [List.mem_singleton] at hq
    subst hq
    unfold payloadError
    rw [ite_eq_right (by omega : ¬ 1 < flags)]
  have hnext64' : next + [RecPayload.instance prev next].length ≤ u64Max := by
    simp only [List.length_singleton]
    omega
  obtain ⟨stE, hall, hbE, _, _⟩ :=
    appendAllCap_state h.segmentBytes (encodeSegmentHeader h) suf epoch flags
      (pairFrom 1 ps) [RecPayload.instance prev next] junk.length
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next }
      hbytes hused hcap' (by simpa [hsum52] using hj52) hplmax hpayload hnext64'
  let rs' : List (Nat × RecPayload) :=
    pairFrom 1 ps ++ [(next, RecPayload.instance prev next)]
  have hnext' : appendSeq (lastUniv none rs') = some (next + 1) := by
    have hl : lastUniv none rs' = some next := by
      unfold rs'
      exact lastUniv_append_single none (pairFrom 1 ps)
        (next, RecPayload.instance prev next)
    rw [hl]
    unfold appendSeq
    change (if next < u64Max then some (next + 1) else none) = some (next + 1)
    rw [ite_eq_left hnextlt]
  have hparse' : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ rs' →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hmem' := hmem
    unfold rs' at hmem'
    rcases List.mem_append.mp hmem' with hm | hm
    · exact hparse seq q tail hm
    · rw [List.mem_singleton] at hm
      have hqp : q = RecPayload.instance prev next := congrArg Prod.snd hm
      have hsp : seq = next := congrArg Prod.fst hm
      rw [hqp, hsp]
      exact parseRecord_encode_valid_append next epoch flags
        (RecPayload.instance prev next) tail hflags hpv
        (by
          have hu : u64Max < 2 ^ 64 := by
            unfold u64Max
            omega
          omega)
  have hpw' : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs' := by
    have hsingle : List.Pairwise
        (fun a b : Nat × RecPayload => a.1 < b.1)
        [(next, RecPayload.instance prev next)] := by
      simp
    refine List.pairwise_append.mpr
      ⟨pairwise_pairFrom 1 ps, hsingle, ?_⟩
    intro a ha b hb
    have ha' : a.1 < 1 + ps.length :=
      pairFrom_fst_lt 1 ps a.1 a.2 ha
    have hb' : b.1 = next := by
      simp only [List.mem_singleton] at hb
      exact congrArg Prod.fst hb
    rw [hb']
    rcases ps with _ | ⟨p0, qs⟩
    · simp [pairFrom] at ha
    · have hlenEq : next = 1 + (p0 :: qs).length := by
        have hl : lastUniv none (pairFrom 1 (p0 :: qs))
            = some (1 + (p0 :: qs).length - 1) := by
          rw [lastUniv_pairFrom]
        have hnh := hnext
        rw [hl] at hnh
        unfold appendSeq at hnh
        dsimp only at hnh
        by_cases hlt : 1 + (p0 :: qs).length - 1 < u64Max
        · rw [ite_eq_left hlt] at hnh
          have hnextEq : next = (1 + (p0 :: qs).length - 1) + 1 :=
            (Option.some.inj hnh).symm
          have hlenPos : 1 ≤ (p0 :: qs).length := by simp
          omega
        · rw [ite_eq_right hlt] at hnh
          cases hnh
      rw [hlenEq]
      exact ha'
  have hseg : h.segmentBytes =
      (encodeSegmentHeader h).length + sumPayloads ps + junk.length := by
    rw [List.length_append, length_encodeMany, totalOf_pairFrom] at hcap
    omega
  have hcap'' : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs' ++
        List.replicate (junk.length - 52) 0).length = h.segmentBytes := by
    unfold rs'
    rw [List.length_append, length_encodeMany, totalOf_append_single,
      totalOf_pairFrom, List.length_replicate]
    simp only [payloadLen]
    omega
  have hstEbytes : stE.bytes =
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs' ++
          List.replicate (junk.length - 52) 0)) ++ suf) := by
    have hbE' := hbE
    rw [show pairFrom next [RecPayload.instance prev next]
          = [(next, RecPayload.instance prev next)] from rfl,
        show sumPayloads [RecPayload.instance prev next] = 52 from rfl] at hbE'
    rw [hbE']
    unfold rs'
    simp only [List.append_assoc]
  have hres := setEpochModel_open_canon_suffix newEpoch epoch flags h rs'
    (junk.length - 52) (next + 1) suf hs he hb hnew hcap'' hnext' hparse' hpw'
  dsimp only at hres
  obtain ⟨hset, hopen2⟩ := hres
  rw [← hstEbytes] at hset
  refine Exists.intro stE ?_
  refine Exists.intro ((encodeSegmentHeader { h with instanceEpoch := newEpoch } ++
      (encodeMany epoch flags rs' ++
        List.replicate (junk.length - 52) 0)) ++ suf) ?_
  refine Exists.intro { h with instanceEpoch := newEpoch } ?_
  exact ⟨hopen1, hall, hset, rfl, hopen2⟩

theorem openSegment_torn_incomplete_publish_full (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload) (junk suf : List Nat)
    (prev next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hflags : flags ≤ 1)
    (hvalidPs : ∀ q ∈ ps, payloadValid q)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++ junk).length = h.segmentBytes)
    (hcj : classify recordCrcOk junk = .incomplete)
    (hjlt : junk.length < 52) :
    let torn : List Nat :=
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 ps) ++ junk)) ++ suf)
    let recovered : List Nat :=
      (((encodeSegmentHeader h ++
        encodeMany epoch flags (pairFrom 1 ps)) ++
        List.replicate junk.length 0) ++ suf)
    openSegmentModel recordCrcOk segmentHeaderCrcOk torn
      = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered ∧
    appendModelCap h.segmentBytes
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } epoch flags (RecPayload.instance prev next)
      = .err .full
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } ∧
    appendAllCap h.segmentBytes
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } epoch flags [RecPayload.instance prev next] = none := by
  intro torn recovered
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hq : q ∈ ps := pairFrom_mem_snd 1 ps seq q hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalidPs q hq) hseq
  have hopen : openSegmentModel recordCrcOk segmentHeaderCrcOk torn
      = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered :=
    openSegment_ok_canon_incomplete_tail h epoch flags (pairFrom 1 ps) junk suf
      next hs he hb hcap hnext hparse (pairwise_pairFrom 1 ps) hcj
  have hcap' : h.segmentBytes = (encodeSegmentHeader h).length +
      totalOf (pairFrom 1 ps) + junk.length := by
    rw [List.length_append, length_encodeMany] at hcap
    omega
  have hused : segmentHeaderBytes + totalOf (pairFrom 1 ps)
      = (encodeSegmentHeader h).length + totalOf (pairFrom 1 ps) := by
    rw [encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
  have hpMax : ¬ maxPayloadBytes < payloadLen (RecPayload.instance prev next) := by
    simp [payloadLen, maxPayloadBytes]
  have h2 : h.segmentBytes <
      (segmentHeaderBytes + totalOf (pairFrom 1 ps)) +
        (40 + payloadLen (RecPayload.instance prev next)) := by
    rw [hcap', hused]
    simp only [payloadLen]
    omega
  have hmod : appendModelCap h.segmentBytes
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next } epoch flags (RecPayload.instance prev next)
      = .err .full
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } := by
    refine appendCap_full (capacity := h.segmentBytes) (st := _)
      (epoch := epoch) (flags := flags)
      (p := RecPayload.instance prev next) hpMax ?_
    exact h2
  have hnone : appendAllCap h.segmentBytes
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next } epoch flags [RecPayload.instance prev next] = none := by
    change (match appendModelCap h.segmentBytes
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } epoch flags (RecPayload.instance prev next) with
      | .ok _ st' => appendAllCap h.segmentBytes st' epoch flags []
      | .err _ _ => none) = none
    rw [hmod]
  exact ⟨hopen, hmod, hnone⟩

/-! ### Wave 35: checksum-zero torn-tail publish lifecycle -/

theorem openSegment_torn_checksum_zero_publish_reopen (h : SegmentHeader)
    (epoch flags newEpoch : Nat) (ps : List RecPayload) (junk suf : List Nat) (total : Nat)
    (prev next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32) (hnew : newEpoch < 2 ^ 32)
    (hflags : flags ≤ 1)
    (hvalidPs : ∀ q ∈ ps, payloadValid q)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next)
    (hnextlt : next < u64Max)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++ junk).length = h.segmentBytes)
    (hcs : classify recordCrcOk junk = .checksum total)
    (hz : allZero (junk.drop total) = true)
    (hj52 : 40 + 12 ≤ junk.length) :
    let torn : List Nat :=
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 ps) ++ junk)) ++ suf)
    let recovered : List Nat :=
      (((encodeSegmentHeader h ++
        encodeMany epoch flags (pairFrom 1 ps)) ++
        List.replicate junk.length 0) ++ suf)
    ∃ stEpoch finalBytes finalHdr,
      openSegmentModel recordCrcOk segmentHeaderCrcOk torn
        = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered ∧
      appendAllCap h.segmentBytes
          { bytes := recovered,
            used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
            nextSeq := next } epoch flags [RecPayload.instance prev next]
        = some stEpoch ∧
      setEpochModel stEpoch.bytes newEpoch = some (finalBytes, finalHdr) ∧
      finalHdr = { h with instanceEpoch := newEpoch } ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk finalBytes
        = .ok (next + 1)
            (segmentHeaderBytes +
              totalOf (pairFrom 1 ps ++ [(next, RecPayload.instance prev next)]))
            finalBytes := by
  intro torn recovered
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hq : q ∈ ps := pairFrom_mem_snd 1 ps seq q hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalidPs q hq) hseq
  have hopen1 : openSegmentModel recordCrcOk segmentHeaderCrcOk torn
      = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered :=
    openSegment_ok_canon_checksum_zero_tail h epoch flags (pairFrom 1 ps) junk suf
      total next hs he hb hcap hnext hparse (pairwise_pairFrom 1 ps) hcs hz
  have hbytes : recovered = ((encodeSegmentHeader h ++
      encodeMany epoch flags (pairFrom 1 ps)) ++
      List.replicate junk.length 0) ++ suf := rfl
  have hused : segmentHeaderBytes + totalOf (pairFrom 1 ps)
      = (encodeSegmentHeader h).length + totalOf (pairFrom 1 ps) := by
    rw [encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
  have hcap' : h.segmentBytes = (encodeSegmentHeader h).length +
      totalOf (pairFrom 1 ps) + junk.length := by
    rw [List.length_append, length_encodeMany] at hcap
    omega
  have hsum52 : sumPayloads [RecPayload.instance prev next] = 52 := rfl
  have hpv : payloadValid (RecPayload.instance prev next) := by
    simp [payloadValid, payloadLen, maxPayloadBytes, dataOf] <;>
      omega
  have hplmax : ∀ q ∈ [RecPayload.instance prev next],
      ¬ maxPayloadBytes < payloadLen q := by
    intro q hq
    simp only [List.mem_singleton] at hq
    subst hq
    simp [payloadLen, maxPayloadBytes]
  have hpayload : ∀ q ∈ [RecPayload.instance prev next],
      payloadError flags q = none := by
    intro q hq
    simp only [List.mem_singleton] at hq
    subst hq
    unfold payloadError
    rw [ite_eq_right (by omega : ¬ 1 < flags)]
  have hnext64' : next + [RecPayload.instance prev next].length ≤ u64Max := by
    simp only [List.length_singleton]
    omega
  obtain ⟨stE, hall, hbE, _, _⟩ :=
    appendAllCap_state h.segmentBytes (encodeSegmentHeader h) suf epoch flags
      (pairFrom 1 ps) [RecPayload.instance prev next] junk.length
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next }
      hbytes hused hcap' (by simpa [hsum52] using hj52) hplmax hpayload hnext64'
  let rs' : List (Nat × RecPayload) :=
    pairFrom 1 ps ++ [(next, RecPayload.instance prev next)]
  have hnext' : appendSeq (lastUniv none rs') = some (next + 1) := by
    have hl : lastUniv none rs' = some next := by
      unfold rs'
      exact lastUniv_append_single none (pairFrom 1 ps)
        (next, RecPayload.instance prev next)
    rw [hl]
    unfold appendSeq
    change (if next < u64Max then some (next + 1) else none) = some (next + 1)
    rw [ite_eq_left hnextlt]
  have hparse' : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ rs' →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hmem' := hmem
    unfold rs' at hmem'
    rcases List.mem_append.mp hmem' with hm | hm
    · exact hparse seq q tail hm
    · rw [List.mem_singleton] at hm
      have hqp : q = RecPayload.instance prev next := congrArg Prod.snd hm
      have hsp : seq = next := congrArg Prod.fst hm
      rw [hqp, hsp]
      exact parseRecord_encode_valid_append next epoch flags
        (RecPayload.instance prev next) tail hflags hpv
        (by
          have hu : u64Max < 2 ^ 64 := by
            unfold u64Max
            omega
          omega)
  have hpw' : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs' := by
    have hsingle : List.Pairwise
        (fun a b : Nat × RecPayload => a.1 < b.1)
        [(next, RecPayload.instance prev next)] := by
      simp
    refine List.pairwise_append.mpr
      ⟨pairwise_pairFrom 1 ps, hsingle, ?_⟩
    intro a ha b hb
    have ha' : a.1 < 1 + ps.length :=
      pairFrom_fst_lt 1 ps a.1 a.2 ha
    have hb' : b.1 = next := by
      simp only [List.mem_singleton] at hb
      exact congrArg Prod.fst hb
    rw [hb']
    rcases ps with _ | ⟨p0, qs⟩
    · simp [pairFrom] at ha
    · have hlenEq : next = 1 + (p0 :: qs).length := by
        have hl : lastUniv none (pairFrom 1 (p0 :: qs))
            = some (1 + (p0 :: qs).length - 1) := by
          rw [lastUniv_pairFrom]
        have hnh := hnext
        rw [hl] at hnh
        unfold appendSeq at hnh
        dsimp only at hnh
        by_cases hlt : 1 + (p0 :: qs).length - 1 < u64Max
        · rw [ite_eq_left hlt] at hnh
          have hnextEq : next = (1 + (p0 :: qs).length - 1) + 1 :=
            (Option.some.inj hnh).symm
          have hlenPos : 1 ≤ (p0 :: qs).length := by simp
          omega
        · rw [ite_eq_right hlt] at hnh
          cases hnh
      rw [hlenEq]
      exact ha'
  have hseg : h.segmentBytes =
      (encodeSegmentHeader h).length + sumPayloads ps + junk.length := by
    rw [List.length_append, length_encodeMany, totalOf_pairFrom] at hcap
    omega
  have hcap'' : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs' ++
        List.replicate (junk.length - 52) 0).length = h.segmentBytes := by
    unfold rs'
    rw [List.length_append, length_encodeMany, totalOf_append_single,
      totalOf_pairFrom, List.length_replicate]
    simp only [payloadLen]
    omega
  have hstEbytes : stE.bytes =
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags rs' ++
          List.replicate (junk.length - 52) 0)) ++ suf) := by
    have hbE' := hbE
    rw [show pairFrom next [RecPayload.instance prev next]
          = [(next, RecPayload.instance prev next)] from rfl,
        show sumPayloads [RecPayload.instance prev next] = 52 from rfl] at hbE'
    rw [hbE']
    unfold rs'
    simp only [List.append_assoc]
  have hres := setEpochModel_open_canon_suffix newEpoch epoch flags h rs'
    (junk.length - 52) (next + 1) suf hs he hb hnew hcap'' hnext' hparse' hpw'
  dsimp only at hres
  obtain ⟨hset, hopen2⟩ := hres
  rw [← hstEbytes] at hset
  refine Exists.intro stE ?_
  refine Exists.intro ((encodeSegmentHeader { h with instanceEpoch := newEpoch } ++
      (encodeMany epoch flags rs' ++
        List.replicate (junk.length - 52) 0)) ++ suf) ?_
  refine Exists.intro { h with instanceEpoch := newEpoch } ?_
  exact ⟨hopen1, hall, hset, rfl, hopen2⟩

theorem openSegment_torn_checksum_zero_publish_full (h : SegmentHeader)
    (epoch flags : Nat) (ps : List RecPayload) (junk suf : List Nat) (total : Nat)
    (prev next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hflags : flags ≤ 1)
    (hvalidPs : ∀ q ∈ ps, payloadValid q)
    (hnext64 : 1 + ps.length ≤ u64Max)
    (hnext : appendSeq (lastUniv none (pairFrom 1 ps)) = some next)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags (pairFrom 1 ps) ++ junk).length = h.segmentBytes)
    (hcs : classify recordCrcOk junk = .checksum total)
    (hz : allZero (junk.drop total) = true)
    (hjlt : junk.length < 52) :
    let torn : List Nat :=
      ((encodeSegmentHeader h ++
        (encodeMany epoch flags (pairFrom 1 ps) ++ junk)) ++ suf)
    let recovered : List Nat :=
      (((encodeSegmentHeader h ++
        encodeMany epoch flags (pairFrom 1 ps)) ++
        List.replicate junk.length 0) ++ suf)
    openSegmentModel recordCrcOk segmentHeaderCrcOk torn
      = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered ∧
    appendModelCap h.segmentBytes
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } epoch flags (RecPayload.instance prev next)
      = .err .full
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } ∧
    appendAllCap h.segmentBytes
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } epoch flags [RecPayload.instance prev next] = none := by
  intro torn recovered
  have hparse : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ pairFrom 1 ps →
        parseRecord recordCrcOk (encodeRecord seq epoch flags q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    have hq : q ∈ ps := pairFrom_mem_snd 1 ps seq q hmem
    have hlt : seq < 1 + ps.length := pairFrom_fst_lt 1 ps seq q hmem
    have hseq : seq < 2 ^ 64 := by
      have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
      omega
    exact parseRecord_encode_valid_append seq epoch flags q tail hflags
      (hvalidPs q hq) hseq
  have hopen : openSegmentModel recordCrcOk segmentHeaderCrcOk torn
      = .ok next (segmentHeaderBytes + totalOf (pairFrom 1 ps)) recovered :=
    openSegment_ok_canon_checksum_zero_tail h epoch flags (pairFrom 1 ps) junk suf
      total next hs he hb hcap hnext hparse (pairwise_pairFrom 1 ps) hcs hz
  have hcap' : h.segmentBytes = (encodeSegmentHeader h).length +
      totalOf (pairFrom 1 ps) + junk.length := by
    rw [List.length_append, length_encodeMany] at hcap
    omega
  have hused : segmentHeaderBytes + totalOf (pairFrom 1 ps)
      = (encodeSegmentHeader h).length + totalOf (pairFrom 1 ps) := by
    rw [encodeSegmentHeader_length]
    simp only [segmentHeaderBytes]
  have hpMax : ¬ maxPayloadBytes < payloadLen (RecPayload.instance prev next) := by
    simp [payloadLen, maxPayloadBytes]
  have h2 : h.segmentBytes <
      (segmentHeaderBytes + totalOf (pairFrom 1 ps)) +
        (40 + payloadLen (RecPayload.instance prev next)) := by
    rw [hcap', hused]
    simp only [payloadLen]
    omega
  have hmod : appendModelCap h.segmentBytes
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next } epoch flags (RecPayload.instance prev next)
      = .err .full
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } := by
    refine appendCap_full (capacity := h.segmentBytes) (st := _)
      (epoch := epoch) (flags := flags)
      (p := RecPayload.instance prev next) hpMax ?_
    exact h2
  have hnone : appendAllCap h.segmentBytes
      { bytes := recovered,
        used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
        nextSeq := next } epoch flags [RecPayload.instance prev next] = none := by
    change (match appendModelCap h.segmentBytes
        { bytes := recovered,
          used := segmentHeaderBytes + totalOf (pairFrom 1 ps),
          nextSeq := next } epoch flags (RecPayload.instance prev next) with
      | .ok _ st' => appendAllCap h.segmentBytes st' epoch flags []
      | .err _ _ => none) = none
    rw [hmod]
  exact ⟨hopen, hmod, hnone⟩

/-! ## Wave 36: precise RequestLog table and acknowledgment restore model

    `requests.rs::apply_record` and `record_ack` rebuild the fixed 16-slot
    request table and 16-slot acknowledgment table from the decoded log
    records.  The earlier abstract `Table` collapses entries to
    `admitted/effected/unknown/done`; this wave models the concrete entry
    fields and error classification: duplicate Admit conflict, missing
    Effect/Result corruption, 16-entry table-full, Result flags ->
    Unknown/Complete with `result_epoch` overwrite, and monotone per-cookie
    Ack watermarks.  It composes a record-list restore with the post-scan
    retirement check and the `previous_epoch` header fallback.

    Not yet wired here: byte decoding of `RecPayload`, live
    `admit/effect/complete/unknown/query`, `acknowledge`, compaction, and
    `switch.rs` control blocks (later waves). -/

def mkReqId (cookie seq : Nat) : ReqId := ⟨cookie, seq⟩

inductive RqState
  | admitted
  | effectPending
  | complete (status : Nat)
  | unknown (status : Nat)
  deriving Repr, DecidableEq

structure RqEntry where
  id : ReqId
  op : Nat
  argHash : Nat
  effectHash : Option Nat
  resultEpoch : Option Nat
  state : RqState
  deriving Repr, DecidableEq

abbrev RqTable := List RqEntry
abbrev AckList := List (Nat × Nat)

inductive RqErr
  | conflict
  | tableFull
  | badState
  | corrupt
  | retired
  deriving Repr, DecidableEq

def newAdmitEntry (id : ReqId) (op argHash : Nat) : RqEntry :=
  { id := id, op := op, argHash := argHash, effectHash := none,
    resultEpoch := none, state := .admitted }

def findRq : RqTable → ReqId → Option RqEntry
  | [], _ => none
  | e :: rest, id => if e.id = id then some e else findRq rest id

theorem findRq_nil (id : ReqId) : findRq [] id = none := rfl

theorem findRq_cons_same (e : RqEntry) (rest : RqTable) :
    findRq (e :: rest) e.id = some e := by
  simp [findRq]

theorem findRq_cons_other (e : RqEntry) (rest : RqTable) (id : ReqId)
    (h : e.id ≠ id) : findRq (e :: rest) id = findRq rest id := by
  simp [findRq, h]

theorem findRq_append_new (t : RqTable) (e : RqEntry)
    (h : findRq t e.id = none) :
    findRq (t ++ [e]) e.id = some e := by
  induction t with
  | nil => simp [findRq]
  | cons x rest ih =>
      by_cases hx : x.id = e.id
      · simp [findRq, hx] at h
      · rw [List.cons_append]
        have hrest : findRq rest e.id = none := by
          simpa [findRq, hx] using h
        simp [findRq, hx, ih hrest]

def updateRq : RqTable → ReqId → (RqEntry → RqEntry) → RqTable
  | [], _, _ => []
  | e :: rest, id, f => if e.id = id then f e :: rest else e :: updateRq rest id f

theorem updateRq_length (t : RqTable) (id : ReqId) (f : RqEntry → RqEntry) :
    (updateRq t id f).length = t.length := by
  induction t with
  | nil => rfl
  | cons e rest ih =>
      unfold updateRq
      split
      · rfl
      · simp [ih]

theorem findRq_update_same (t : RqTable) (id : ReqId) (f : RqEntry → RqEntry)
    (hf : ∀ e, (f e).id = e.id)
    (e : RqEntry) (h : findRq t id = some e) :
    findRq (updateRq t id f) id = some (f e) := by
  induction t with
  | nil => cases h
  | cons x rest ih =>
      by_cases hx : x.id = id
      · have hxe : findRq (x :: rest) id = some x := by
          simp [findRq, hx]
        have he : x = e := by
          rw [hxe] at h
          injection h
        have hux : updateRq (x :: rest) id f = f x :: rest := by
          simp [updateRq, hx]
        have hfxid : (f x).id = id := by rw [hf x]; exact hx
        rw [← he, hux]
        simp [findRq, hfxid]
      · have hrest : findRq rest id = some e := by
          simpa [findRq, hx] using h
        have hux : updateRq (x :: rest) id f = x :: updateRq rest id f := by
          simp [updateRq, hx]
        rw [hux, findRq_cons_other x (updateRq rest id f) id hx]
        exact ih hrest

theorem findRq_update_other (t : RqTable) (id other : ReqId)
    (f : RqEntry → RqEntry)
    (hf : ∀ e, (f e).id = e.id) (hne : other ≠ id) :
    findRq (updateRq t id f) other = findRq t other := by
  induction t with
  | nil => rfl
  | cons x rest ih =>
      by_cases hx : x.id = id
      · have hux : updateRq (x :: rest) id f = f x :: rest := by
          simp [updateRq, hx]
        have hxne : x.id ≠ other := fun h => hne (h.symm.trans hx)
        have hfxne : (f x).id ≠ other := by rw [hf x]; exact hxne
        rw [hux, findRq_cons_other (f x) rest other hfxne,
          findRq_cons_other x rest other hxne]
      · by_cases hxo : x.id = other
        · have hux : updateRq (x :: rest) id f = x :: updateRq rest id f := by
            simp [updateRq, hx]
          rw [hux]
          simp [findRq, hxo]
        · have hux : updateRq (x :: rest) id f = x :: updateRq rest id f := by
            simp [updateRq, hx]
          rw [hux, findRq_cons_other x (updateRq rest id f) other hxo,
            findRq_cons_other x rest other hxo]
          exact ih

def flagsUnknown (flags : Nat) : Bool := decide (flags % 2 = 1)

def applyRqRecord (t : RqTable) (epoch flags : Nat) (p : RecPayload) :
    Except RqErr RqTable :=
  match p with
  | .instance .. => .ok t
  | .admit cookie seq op _flags16 argHash =>
      let id := mkReqId cookie seq
      match findRq t id with
      | some e =>
          if e.op = op ∧ e.argHash = argHash then .ok t else .error .conflict
      | none =>
          if t.length < maxTrackedRequests then
            .ok (t ++ [newAdmitEntry id op argHash])
          else .error .tableFull
  | .effect cookie seq effectHash _data =>
      let id := mkReqId cookie seq
      match findRq t id with
      | none => .error .corrupt
      | some e =>
          match e.state with
          | .admitted | .effectPending =>
              .ok (updateRq t id fun x =>
                { x with effectHash := some effectHash, state := .effectPending })
          | .complete _ | .unknown _ => .ok t
  | .result cookie seq status _resultHash _data =>
      let id := mkReqId cookie seq
      match findRq t id with
      | none => .error .corrupt
      | some _ =>
          let st := if flagsUnknown flags then RqState.unknown status
            else RqState.complete status
          .ok (updateRq t id fun x =>
            { x with state := st, resultEpoch := some epoch })
  | .ack .. => .ok t

theorem applyRqRecord_instance (t : RqTable) (epoch flags prev nextSeq : Nat) :
    applyRqRecord t epoch flags (.instance prev nextSeq) = .ok t := by
  simp [applyRqRecord]

theorem applyRqRecord_ack (t : RqTable) (epoch flags cookie nextSeq : Nat) :
    applyRqRecord t epoch flags (.ack cookie nextSeq) = .ok t := by
  simp [applyRqRecord]

def findAck : AckList → Nat → Option Nat
  | [], _ => none
  | (c, n) :: rest, cookie => if c = cookie then some n else findAck rest cookie

def setAck : AckList → Nat → Nat → AckList
  | [], _, _ => []
  | (c, n) :: rest, cookie, v =>
      if c = cookie then (c, v) :: rest else (c, n) :: setAck rest cookie v

theorem findAck_nil (cookie : Nat) : findAck [] cookie = none := rfl

theorem findAck_cons_same (c n : Nat) (rest : AckList) :
    findAck ((c, n) :: rest) c = some n := by
  simp [findAck]

theorem findAck_cons_other (c n : Nat) (rest : AckList) (cookie : Nat)
    (h : c ≠ cookie) : findAck ((c, n) :: rest) cookie = findAck rest cookie := by
  simp [findAck, h]

theorem findAck_setAck_same (acks : AckList) (cookie cur v : Nat)
    (h : findAck acks cookie = some cur) :
    findAck (setAck acks cookie v) cookie = some v := by
  induction acks with
  | nil => cases h
  | cons pair rest ih =>
      obtain ⟨c, n⟩ := pair
      by_cases hc : c = cookie
      · subst hc
        simp [setAck, findAck]
      · have hrest : findAck rest cookie = some cur := by
          simpa [findAck, hc] using h
        simp [setAck, findAck, hc]
        exact ih hrest

theorem findAck_append_new (acks : AckList) (cookie n : Nat)
    (h : findAck acks cookie = none) :
    findAck (acks ++ [(cookie, n)]) cookie = some n := by
  induction acks with
  | nil => simp [findAck]
  | cons pair rest ih =>
      obtain ⟨c, m⟩ := pair
      have hc : c ≠ cookie := by
        intro hce
        subst hce
        simp [findAck] at h
      rw [List.cons_append]
      simp only [findAck, hc, ite_false]
      apply ih
      simpa [findAck, hc] using h

def recordRqAck (acks : AckList) (cookie nextSeq : Nat) : Except RqErr AckList :=
  if cookie = 0 ∨ nextSeq = 0 then .error .corrupt
  else
    match findAck acks cookie with
    | some cur =>
        if nextSeq < cur then .error .corrupt
        else .ok (setAck acks cookie nextSeq)
    | none =>
        if acks.length < maxAcknowledgedClients then
          .ok (acks ++ [(cookie, nextSeq)])
        else .error .tableFull

def acknowledgedNext (acks : AckList) (cookie : Nat) : Nat :=
  if cookie = 0 then 1 else (findAck acks cookie).getD 1

def retiredRq (acks : AckList) (e : RqEntry) : Bool :=
  decide (e.id.seq < acknowledgedNext acks e.id.cookie)

def settledState : RqState → Bool
  | .complete _ => true
  | .unknown _ => true
  | .admitted => false
  | .effectPending => false

def retireAux (acks : AckList) : RqTable → Except RqErr RqTable
  | [] => .ok []
  | e :: rest =>
      if retiredRq acks e then
        if settledState e.state then retireAux acks rest
        else .error .corrupt
      else
        match retireAux acks rest with
        | .ok ts => .ok (e :: ts)
        | .error er => .error er

def previousEpochOf (headerEpoch lastEpoch : Nat) : Nat :=
  if lastEpoch = 0 then headerEpoch else lastEpoch

structure RawRec where
  epoch : Nat
  flags : Nat
  payload : RecPayload
  deriving Repr, DecidableEq

def restoreStep (t : RqTable) (acks : AckList) (lastEpoch : Nat)
    (r : RawRec) : Except RqErr (RqTable × AckList × Nat) :=
  match r.payload with
  | .ack cookie nextSeq =>
      match recordRqAck acks cookie nextSeq with
      | .ok acks' => .ok (t, acks', lastEpoch)
      | .error e => .error e
  | .instance .. => .ok (t, acks, max lastEpoch r.epoch)
  | _ =>
      match applyRqRecord t r.epoch r.flags r.payload with
      | .ok t' => .ok (t', acks, lastEpoch)
      | .error e => .error e

def restoreScanAux (t : RqTable) (acks : AckList) (lastEpoch : Nat) :
    List RawRec → Except RqErr (RqTable × AckList × Nat)
  | [] => .ok (t, acks, lastEpoch)
  | r :: rest =>
      match restoreStep t acks lastEpoch r with
      | .ok (t', acks', lastEpoch') => restoreScanAux t' acks' lastEpoch' rest
      | .error e => .error e

theorem restoreScanAux_nil (t : RqTable) (acks : AckList) (lastEpoch : Nat) :
    restoreScanAux t acks lastEpoch [] = .ok (t, acks, lastEpoch) := rfl

theorem restoreScanAux_cons_ok (t : RqTable) (acks : AckList) (lastEpoch : Nat)
    (r : RawRec) (rest : List RawRec) (t' : RqTable) (acks' : AckList) (lastEpoch' : Nat)
    (h : restoreStep t acks lastEpoch r = .ok (t', acks', lastEpoch')) :
    restoreScanAux t acks lastEpoch (r :: rest)
      = restoreScanAux t' acks' lastEpoch' rest := by
  have hdef : restoreScanAux t acks lastEpoch (r :: rest)
      = (match restoreStep t acks lastEpoch r with
         | .ok (t', acks', lastEpoch') => restoreScanAux t' acks' lastEpoch' rest
         | .error e => .error e) := rfl
  rw [hdef, h]

theorem restoreScanAux_cons_err (t : RqTable) (acks : AckList) (lastEpoch : Nat)
    (r : RawRec) (rest : List RawRec) (e : RqErr)
    (h : restoreStep t acks lastEpoch r = .error e) :
    restoreScanAux t acks lastEpoch (r :: rest) = .error e := by
  have hdef : restoreScanAux t acks lastEpoch (r :: rest)
      = (match restoreStep t acks lastEpoch r with
         | .ok (t', acks', lastEpoch') => restoreScanAux t' acks' lastEpoch' rest
         | .error e => .error e) := rfl
  rw [hdef, h]

def finishRestore (headerEpoch : Nat) (t : RqTable) (acks : AckList)
    (lastEpoch : Nat) : Except RqErr (RqTable × AckList × Nat) :=
  match retireAux acks t with
  | .ok ts => .ok (ts, acks, previousEpochOf headerEpoch lastEpoch)
  | .error e => .error e

def restoreModel (headerEpoch : Nat) (rs : List RawRec) :
    Except RqErr (RqTable × AckList × Nat) :=
  match restoreScanAux [] [] 0 rs with
  | .ok (t, acks, lastEpoch) => finishRestore headerEpoch t acks lastEpoch
  | .error e => .error e

instance instDecidableEqExceptRq {ε α : Type} [DecidableEq ε] [DecidableEq α] :
    DecidableEq (Except ε α) := by
  intro a b
  cases a with
  | ok x =>
      cases b with
      | ok y => exact decidable_of_iff (x = y) (by simp)
      | error e => exact isFalse (by simp)
  | error e =>
      cases b with
      | ok y => exact isFalse (by simp)
      | error e' => exact decidable_of_iff (e = e') (by simp)

theorem applyRqRecord_admit_new (t : RqTable) (epoch flags cookie seq op flags16 argHash : Nat)
    (hfind : findRq t (mkReqId cookie seq) = none)
    (hlen : t.length < maxTrackedRequests) :
    applyRqRecord t epoch flags (.admit cookie seq op flags16 argHash)
      = .ok (t ++ [newAdmitEntry (mkReqId cookie seq) op argHash]) := by
  simp [applyRqRecord, hfind, hlen]

theorem applyRqRecord_admit_new_lookup (t : RqTable) (cookie seq op argHash : Nat)
    (hfind : findRq t (mkReqId cookie seq) = none) :
    findRq (t ++ [newAdmitEntry (mkReqId cookie seq) op argHash]) (mkReqId cookie seq)
      = some (newAdmitEntry (mkReqId cookie seq) op argHash) := by
  exact findRq_append_new _ _ hfind

theorem applyRqRecord_admit_existing_same (t : RqTable)
    (epoch flags cookie seq op flags16 argHash : Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e)
    (hop : e.op = op) (hhash : e.argHash = argHash) :
    applyRqRecord t epoch flags (.admit cookie seq op flags16 argHash) = .ok t := by
  simp [applyRqRecord, hfind, hop, hhash]

theorem applyRqRecord_admit_existing_conflict (t : RqTable)
    (epoch flags cookie seq op flags16 argHash : Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e)
    (hconf : ¬ (e.op = op ∧ e.argHash = argHash)) :
    applyRqRecord t epoch flags (.admit cookie seq op flags16 argHash)
      = .error .conflict := by
  simp [applyRqRecord, hfind, hconf]

theorem applyRqRecord_admit_full (t : RqTable)
    (epoch flags cookie seq op flags16 argHash : Nat)
    (hfind : findRq t (mkReqId cookie seq) = none)
    (hfull : ¬ t.length < maxTrackedRequests) :
    applyRqRecord t epoch flags (.admit cookie seq op flags16 argHash)
      = .error .tableFull := by
  simp [applyRqRecord, hfind, hfull]

theorem applyRqRecord_effect_missing (t : RqTable)
    (epoch flags cookie seq effectHash : Nat) (data : List Nat)
    (hfind : findRq t (mkReqId cookie seq) = none) :
    applyRqRecord t epoch flags (.effect cookie seq effectHash data)
      = .error .corrupt := by
  simp [applyRqRecord, hfind]

theorem applyRqRecord_effect_open (t : RqTable)
    (epoch flags cookie seq effectHash : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e)
    (hstate : e.state = .admitted ∨ e.state = .effectPending) :
    applyRqRecord t epoch flags (.effect cookie seq effectHash data)
      = .ok (updateRq t (mkReqId cookie seq) fun x =>
          { x with effectHash := some effectHash, state := .effectPending }) := by
  rcases hstate with h | h <;> simp [applyRqRecord, hfind, h]

theorem applyRqRecord_effect_complete (t : RqTable)
    (epoch flags cookie seq effectHash status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e)
    (hstate : e.state = .complete status) :
    applyRqRecord t epoch flags (.effect cookie seq effectHash data) = .ok t := by
  simp [applyRqRecord, hfind, hstate]

theorem applyRqRecord_effect_unknown (t : RqTable)
    (epoch flags cookie seq effectHash status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e)
    (hstate : e.state = .unknown status) :
    applyRqRecord t epoch flags (.effect cookie seq effectHash data) = .ok t := by
  simp [applyRqRecord, hfind, hstate]

theorem applyRqRecord_result_missing (t : RqTable)
    (epoch flags cookie seq status resultHash : Nat) (data : List Nat)
    (hfind : findRq t (mkReqId cookie seq) = none) :
    applyRqRecord t epoch flags (.result cookie seq status resultHash data)
      = .error .corrupt := by
  simp [applyRqRecord, hfind]

theorem applyRqRecord_result_present (t : RqTable)
    (epoch flags cookie seq status resultHash : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e) :
    applyRqRecord t epoch flags (.result cookie seq status resultHash data)
      = .ok (updateRq t (mkReqId cookie seq) fun x =>
          { x with
            state := (if flagsUnknown flags then RqState.unknown status
                      else RqState.complete status),
            resultEpoch := some epoch }) := by
  simp [applyRqRecord, hfind]

theorem applyRqRecord_result_flags0 (t : RqTable)
    (epoch cookie seq status resultHash : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e) :
    applyRqRecord t epoch 0 (.result cookie seq status resultHash data)
      = .ok (updateRq t (mkReqId cookie seq) fun x =>
          { x with state := .complete status, resultEpoch := some epoch }) := by
  simp [applyRqRecord, hfind, flagsUnknown]

theorem applyRqRecord_result_flags1 (t : RqTable)
    (epoch cookie seq status resultHash : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq t (mkReqId cookie seq) = some e) :
    applyRqRecord t epoch 1 (.result cookie seq status resultHash data)
      = .ok (updateRq t (mkReqId cookie seq) fun x =>
          { x with state := .unknown status, resultEpoch := some epoch }) := by
  simp [applyRqRecord, hfind, flagsUnknown]

theorem applyRqRecord_update_find (t : RqTable) (id : ReqId)
    (f : RqEntry → RqEntry) (hf : ∀ e, (f e).id = e.id) :
    findRq (updateRq t id f) id = (findRq t id).map f := by
  cases h : findRq t id with
  | none =>
      induction t with
      | nil => rfl
      | cons x rest ih =>
          by_cases hx : x.id = id
          · simp [findRq, hx] at h
          · have hrest : findRq rest id = none := by simpa [findRq, hx] using h
            have hux : updateRq (x :: rest) id f = x :: updateRq rest id f := by
              simp [updateRq, hx]
            rw [hux, findRq_cons_other x (updateRq rest id f) id hx]
            exact ih hrest
  | some e =>
      rw [findRq_update_same t id f hf e h]
      rfl

theorem recordRqAck_zero_cookie (acks : AckList) (nextSeq : Nat) :
    recordRqAck acks 0 nextSeq = .error .corrupt := by
  simp [recordRqAck]

theorem recordRqAck_zero_seq (acks : AckList) (cookie : Nat) :
    recordRqAck acks cookie 0 = .error .corrupt := by
  simp [recordRqAck]

theorem recordRqAck_regress (acks : AckList) (cookie nextSeq cur : Nat)
    (hzero : ¬ (cookie = 0 ∨ nextSeq = 0))
    (hfind : findAck acks cookie = some cur) (hlt : nextSeq < cur) :
    recordRqAck acks cookie nextSeq = .error .corrupt := by
  simp [recordRqAck, hzero, hfind, hlt]

theorem recordRqAck_same_ok (acks : AckList) (cookie nextSeq cur : Nat)
    (hzero : ¬ (cookie = 0 ∨ nextSeq = 0))
    (hfind : findAck acks cookie = some cur) (hge : ¬ nextSeq < cur) :
    recordRqAck acks cookie nextSeq = .ok (setAck acks cookie nextSeq) := by
  simp [recordRqAck, hzero, hfind, hge]

theorem recordRqAck_new_ok (acks : AckList) (cookie nextSeq : Nat)
    (hzero : ¬ (cookie = 0 ∨ nextSeq = 0))
    (hfind : findAck acks cookie = none)
    (hlen : acks.length < maxAcknowledgedClients) :
    recordRqAck acks cookie nextSeq = .ok (acks ++ [(cookie, nextSeq)]) := by
  simp [recordRqAck, hzero, hfind, hlen]

theorem recordRqAck_full (acks : AckList) (cookie nextSeq : Nat)
    (hzero : ¬ (cookie = 0 ∨ nextSeq = 0))
    (hfind : findAck acks cookie = none)
    (hfull : ¬ acks.length < maxAcknowledgedClients) :
    recordRqAck acks cookie nextSeq = .error .tableFull := by
  simp [recordRqAck, hzero, hfind, hfull]

theorem recordRqAck_same_updates_watermark (acks : AckList) (cookie nextSeq cur : Nat)
    (hzero : ¬ (cookie = 0 ∨ nextSeq = 0))
    (hfind : findAck acks cookie = some cur) (hge : ¬ nextSeq < cur) :
    findAck (match recordRqAck acks cookie nextSeq with
             | .ok acks' => acks'
             | .error _ => acks) cookie = some nextSeq := by
  rw [recordRqAck_same_ok acks cookie nextSeq cur hzero hfind hge]
  exact findAck_setAck_same acks cookie cur nextSeq hfind

theorem recordRqAck_new_adds_watermark (acks : AckList) (cookie nextSeq : Nat)
    (hzero : ¬ (cookie = 0 ∨ nextSeq = 0))
    (hfind : findAck acks cookie = none)
    (hlen : acks.length < maxAcknowledgedClients) :
    findAck (match recordRqAck acks cookie nextSeq with
             | .ok acks' => acks'
             | .error _ => acks) cookie = some nextSeq := by
  rw [recordRqAck_new_ok acks cookie nextSeq hzero hfind hlen]
  exact findAck_append_new acks cookie nextSeq hfind

theorem acknowledgedNext_zero (acks : AckList) : acknowledgedNext acks 0 = 1 := by
  simp [acknowledgedNext]

theorem acknowledgedNext_some (acks : AckList) (cookie cur : Nat)
    (hne : cookie ≠ 0) (hfind : findAck acks cookie = some cur) :
    acknowledgedNext acks cookie = cur := by
  simp [acknowledgedNext, hne, hfind]

theorem acknowledgedNext_none (acks : AckList) (cookie : Nat)
    (hne : cookie ≠ 0) (hfind : findAck acks cookie = none) :
    acknowledgedNext acks cookie = 1 := by
  simp [acknowledgedNext, hne, hfind]

theorem previousEpochOf_zero (headerEpoch : Nat) :
    previousEpochOf headerEpoch 0 = headerEpoch := by
  simp [previousEpochOf]

theorem previousEpochOf_nonzero (headerEpoch lastEpoch : Nat)
    (hne : lastEpoch ≠ 0) :
    previousEpochOf headerEpoch lastEpoch = lastEpoch := by
  simp [previousEpochOf, hne]

theorem acknowledgedNext_nil (cookie : Nat) : acknowledgedNext [] cookie = 1 := by
  unfold acknowledgedNext
  by_cases hc : cookie = 0 <;> simp [hc, findAck]

theorem retiredRq_nil (e : RqEntry) :
    retiredRq [] e = decide (e.id.seq < 1) := by
  simp [retiredRq, acknowledgedNext_nil]

def retireFilter (acks : AckList) : RqTable → RqTable
  | [] => []
  | e :: rest =>
      if retiredRq acks e then retireFilter acks rest else e :: retireFilter acks rest

theorem retireFilter_nil (acks : AckList) : retireFilter acks [] = [] := rfl

theorem retireAux_filter (acks : AckList) (t : RqTable)
    (h : ∀ e ∈ t, retiredRq acks e = true → settledState e.state = true) :
    retireAux acks t = .ok (retireFilter acks t) := by
  induction t with
  | nil => rfl
  | cons e rest ih =>
      have hrest : ∀ x ∈ rest, retiredRq acks x = true → settledState x.state = true :=
        fun x hx => h x (by simp [hx])
      have ih' := ih hrest
      by_cases hr : retiredRq acks e = true
      · have hs : settledState e.state = true := h e (by simp) hr
        simp [retireAux, retireFilter, hr, hs, ih']
      · simp [retireAux, retireFilter, hr, ih']

theorem retireAux_unsettled_retired_corrupt (acks : AckList) (t : RqTable)
    (e : RqEntry) (hmem : e ∈ t) (hr : retiredRq acks e = true)
    (hs : settledState e.state = false) :
    retireAux acks t = .error .corrupt := by
  induction t with
  | nil => cases hmem
  | cons x rest ih =>
      by_cases hxr : retiredRq acks x = true
      · by_cases hxs : settledState x.state = true
        · have hne : x ≠ e := by
            intro hxe
            subst hxe
            rw [hs] at hxs
            cases hxs
          have hmem' : e ∈ rest := by
            rcases List.mem_cons.mp hmem with h | h
            · exact absurd h.symm hne
            · exact h
          have hrec := ih hmem'
          simp [retireAux, hxr, hxs, hrec]
        · have hxs' : settledState x.state = false := by
            cases hb : settledState x.state <;> simp_all
          simp [retireAux, hxr, hxs']
      · have hmem' : e ∈ rest := by
          rcases List.mem_cons.mp hmem with h | h
          · subst h
            rw [hr] at hxr
            exact absurd hxr (by simp)
          · exact h
        have hrec := ih hmem'
        simp [retireAux, hxr, hrec]

theorem finishRestore_ok (headerEpoch : Nat) (t : RqTable) (acks : AckList)
    (lastEpoch : Nat)
    (h : ∀ e ∈ t, retiredRq acks e = true → settledState e.state = true) :
    finishRestore headerEpoch t acks lastEpoch
      = .ok (retireFilter acks t, acks, previousEpochOf headerEpoch lastEpoch) := by
  unfold finishRestore
  rw [retireAux_filter acks t h]

theorem finishRestore_corrupt (headerEpoch : Nat) (t : RqTable) (acks : AckList)
    (lastEpoch : Nat) (e : RqEntry) (hmem : e ∈ t)
    (hr : retiredRq acks e = true) (hs : settledState e.state = false) :
    finishRestore headerEpoch t acks lastEpoch = .error .corrupt := by
  unfold finishRestore
  rw [retireAux_unsettled_retired_corrupt acks t e hmem hr hs]

theorem restoreModel_nil (headerEpoch : Nat) :
    restoreModel headerEpoch [] = .ok ([], [], headerEpoch) := by
  simp [restoreModel, restoreScanAux, finishRestore, retireAux, previousEpochOf]

theorem restoreModel_instance_only (headerEpoch epoch : Nat) :
    restoreModel headerEpoch [⟨epoch, 0, .instance 0 1⟩]
      = .ok ([], [], previousEpochOf headerEpoch epoch) := by
  simp [restoreModel, restoreScanAux, restoreStep, finishRestore, retireAux,
    previousEpochOf]

theorem restoreModel_admit_only (headerEpoch epoch cookie op argHash : Nat) :
    restoreModel headerEpoch [⟨epoch, 0, .admit cookie 1 op 0 argHash⟩]
      = .ok ([newAdmitEntry (mkReqId cookie 1) op argHash], [], headerEpoch) := by
  simp [restoreModel, restoreScanAux, restoreStep, finishRestore, retireAux,
    applyRqRecord, findRq, maxTrackedRequests, newAdmitEntry, mkReqId,
    retiredRq, acknowledgedNext_nil, previousEpochOf]

theorem restoreModel_closed_instance_previous :
    restoreModel 7 [⟨5, 0, .instance 0 1⟩] = .ok ([], [], 5) := by
  decide

theorem restoreModel_closed_zero_instance_falls_back :
    restoreModel 7 [⟨0, 0, .instance 0 1⟩] = .ok ([], [], 7) := by
  decide

theorem restoreModel_closed_lifecycle :
    restoreModel 1
      [⟨2, 0, .instance 0 1⟩,
       ⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨2, 0, .effect 9 1 13 [1, 2]⟩,
       ⟨2, 0, .result 9 1 0 17 [3, 4]⟩]
      = .ok ([{ id := mkReqId 9 1, op := 7, argHash := 11, effectHash := some 13,
                resultEpoch := some 2, state := .complete 0 }], [], 2) := by
  decide

theorem restoreModel_closed_duplicate_conflict :
    restoreModel 1
      [⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨2, 0, .admit 9 1 8 0 11⟩]
      = .error .conflict := by
  decide

theorem restoreModel_closed_unadmitted_effect_corrupt :
    restoreModel 1 [⟨2, 0, .effect 9 1 13 []⟩] = .error .corrupt := by
  decide

theorem restoreModel_closed_ack_retires_complete :
    restoreModel 1
      [⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨2, 0, .result 9 1 0 17 [3]⟩,
       ⟨2, 0, .ack 9 2⟩]
      = .ok ([], [(9, 2)], 1) := by
  decide

theorem restoreModel_closed_ack_unsettled_corrupt :
    restoreModel 1
      [⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨2, 0, .ack 9 2⟩]
      = .error .corrupt := by
  decide

theorem restoreModel_closed_second_result_overwrites :
    restoreModel 1
      [⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨2, 0, .result 9 1 0 17 []⟩,
       ⟨2, 0, .result 9 1 5 19 []⟩]
      = .ok ([{ id := mkReqId 9 1, op := 7, argHash := 11, effectHash := none,
                resultEpoch := some 2, state := .complete 5 }], [], 1) := by
  decide

theorem restoreModel_closed_unknown_flag :
    restoreModel 1
      [⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨2, 0, .effect 9 1 13 [1]⟩,
       ⟨3, 1, .result 9 1 5 0 []⟩]
      = .ok ([{ id := mkReqId 9 1, op := 7, argHash := 11, effectHash := some 13,
                resultEpoch := some 3, state := .unknown 5 }], [], 1) := by
  decide


/-! ## Wave 37: exact field decoding and error classification -/

inductive DecodeFault
  | incomplete
  | badMagic
  | badVersion
  | badKind
  | badHeader
  | tooLarge
  | checksum
  deriving Repr, DecidableEq

structure DecodedRecord where
  seq : Nat
  epoch : Nat
  flags : Nat
  payload : RecPayload
  deriving Repr, DecidableEq

inductive ExactParseOut
  | ok (rec : DecodedRecord) (total : Nat)
  | err (fault : DecodeFault)
  deriving Repr, DecidableEq

def decodeRecordPayload (bs : List Nat) (kind plen : Nat) : Option RecPayload :=
  let body := bs.drop recordHeaderBytes
  if kind = 1 then
    if plen = 12 ∧ readU64 bs 28 = 0 then
      some (.instance (readU32 body 0) (readU64 body 4))
    else none
  else if kind = 2 then
    if plen = 16 then
      some (.admit (readU64 bs 28) (readU64 body 0)
        (readU16 body 8) (readU16 body 10) (readU32 body 12))
    else none
  else if kind = 3 then
    if 16 ≤ plen ∧ readU32 body 8 ≤ maxDataBytes ∧
        16 + readU32 body 8 = plen then
      some (.effect (readU64 bs 28) (readU64 body 0)
        (readU32 body 12) (body.drop 16))
    else none
  else if kind = 4 then
    if 20 ≤ plen ∧ readU32 body 16 ≤ maxDataBytes ∧
        20 + readU32 body 16 = plen then
      some (.result (readU64 bs 28) (readU64 body 0) (readU32 body 8)
        (readU32 body 12) (body.drop 20))
    else none
  else if kind = 5 then
    if plen = 8 ∧ readU64 bs 28 ≠ 0 ∧ readU64 body 0 ≠ 0 then
      some (.ack (readU64 bs 28) (readU64 body 0))
    else none
  else none

def parseRecordExact (bs : List Nat) : ExactParseOut :=
  if bs.length < recordHeaderBytes then .err .incomplete
  else if readU32 bs 0 ≠ recordMagic then .err .badMagic
  else if readU16 bs 4 ≠ walVersion then .err .badVersion
  else
    let kind := byteAt bs 6
    if kind < 1 ∨ 5 < kind then .err .badKind
    else
      let flags := byteAt bs 7
      if 1 < flags then .err .badHeader
      else
        let plen := readU32 bs 8
        if maxPayloadBytes < plen then .err .tooLarge
        else
          let total := recordHeaderBytes + plen
          if bs.length < total then .err .incomplete
          else if recordCrcOk (bs.take total) ≠ true then .err .checksum
          else
            match decodeRecordPayload bs kind plen with
            | some payload =>
                .ok { seq := readU64 bs 12, epoch := readU32 bs 20,
                      flags := flags, payload := payload } total
            | none => .err .badHeader

def decodeRecordExact (bs : List Nat) : Option (DecodedRecord × Nat) :=
  match parseRecordExact bs with
  | .ok rec total => some (rec, total)
  | .err _ => none

-- Field-width read-backs for payload bodies.

theorem readU16_leBytes2 (v : Nat) (rest : List Nat) :
    readU16 (leBytes v 2 ++ rest) 0 = v % 65536 := by
  unfold readU16
  rw [byteAt_append_left _ _ 0 (by simp [leBytes]),
      byteAt_append_left _ _ 1 (by simp [leBytes]),
      byteAt_leBytes _ _ 0 (by decide), byteAt_leBytes _ _ 1 (by decide)]
  simp only [Nat.reducePow]
  rw [Nat.div_one, mod_expand2]

theorem readU64_leBytes8 (v : Nat) :
    readU64 (leBytes v 8) 0 = v % 18446744073709551616 := by
  simp [leBytes, readU64, readU32, byteAt, List.getD_eq_getElem?_getD]
  have h1 := Nat.div_add_mod v 256
  have h2 := Nat.div_add_mod (v / 256) 256
  have h3 := Nat.div_add_mod (v / 256 / 256) 256
  have h4 := Nat.div_add_mod (v / 256 / 256 / 256) 256
  have h5 := Nat.div_add_mod (v / 256 / 256 / 256 / 256) 256
  have h6 := Nat.div_add_mod (v / 256 / 256 / 256 / 256 / 256) 256
  have h7 := Nat.div_add_mod (v / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h8 := Nat.div_add_mod (v / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  have h9 := Nat.div_add_mod
    (v / 256 / 256 / 256 / 256 / 256 / 256 / 256 / 256) 256
  omega

theorem readU32_body_instance (previousEpoch nextSeq : Nat) :
    readU32 (bodyBytes (.instance previousEpoch nextSeq)) 0
      = previousEpoch % 4294967296 := by
  unfold bodyBytes
  exact readU32_leBytes4 previousEpoch (leBytes nextSeq 8)

theorem readU64_body_instance (previousEpoch nextSeq : Nat) :
    readU64 (bodyBytes (.instance previousEpoch nextSeq)) 4
      = nextSeq % 18446744073709551616 := by
  unfold bodyBytes
  rw [readU64_append_right _ _ 4 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU64_leBytes8 nextSeq

theorem readU64_body_admit_0 (cookie reqSeq op flags16 argHash : Nat) :
    readU64 (bodyBytes (.admit cookie reqSeq op flags16 argHash)) 0
      = reqSeq % 18446744073709551616 := by
  unfold bodyBytes
  rw [readU64_append_left _ _ 0 (by rw [leBytes_length]; omega)]
  exact readU64_leBytes8 reqSeq

theorem readU16_body_admit_8 (cookie reqSeq op flags16 argHash : Nat) :
    readU16 (bodyBytes (.admit cookie reqSeq op flags16 argHash)) 8
      = op % 65536 := by
  unfold bodyBytes
  rw [readU16_append_right _ _ 8 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU16_leBytes2 op (leBytes flags16 2 ++ leBytes argHash 4)

theorem readU16_body_admit_10 (cookie reqSeq op flags16 argHash : Nat) :
    readU16 (bodyBytes (.admit cookie reqSeq op flags16 argHash)) 10
      = flags16 % 65536 := by
  unfold bodyBytes
  rw [readU16_append_right _ _ 10 (by rw [leBytes_length]; omega)]
  rw [leBytes_length]
  rw [readU16_append_right _ _ 2 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU16_leBytes2 flags16 (leBytes argHash 4)

theorem readU32_body_admit_12 (cookie reqSeq op flags16 argHash : Nat) :
    readU32 (bodyBytes (.admit cookie reqSeq op flags16 argHash)) 12
      = argHash % 4294967296 := by
  unfold bodyBytes
  rw [readU32_append_right _ _ 12 (by rw [leBytes_length]; omega)]
  rw [leBytes_length]
  rw [readU32_append_right _ _ 4 (by rw [leBytes_length]; omega)]
  rw [leBytes_length]
  rw [readU32_append_right _ _ 2 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU32_leBytes4 argHash []

theorem readU64_body_effect_0 (cookie reqSeq effectHash : Nat) (data : List Nat) :
    readU64 (bodyBytes (.effect cookie reqSeq effectHash data)) 0
      = reqSeq % 18446744073709551616 := by
  unfold bodyBytes
  rw [readU64_append_left _ _ 0 (by rw [leBytes_length]; omega)]
  exact readU64_leBytes8 reqSeq

theorem readU32_body_effect_12 (cookie reqSeq effectHash : Nat) (data : List Nat) :
    readU32 (bodyBytes (.effect cookie reqSeq effectHash data)) 12
      = effectHash % 4294967296 := by
  unfold bodyBytes
  rw [readU32_append_right _ _ 12 (by rw [leBytes_length]; omega)]
  rw [leBytes_length]
  rw [readU32_append_right _ _ 4 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU32_leBytes4 effectHash data

theorem drop16_body_effect (cookie reqSeq effectHash : Nat) (data : List Nat) :
    (bodyBytes (.effect cookie reqSeq effectHash data)).drop 16 = data := by
  simp only [bodyBytes]
  rw [show leBytes reqSeq 8 ++ (leBytes data.length 4 ++ (leBytes effectHash 4 ++ data))
      = (leBytes reqSeq 8 ++ leBytes data.length 4 ++ leBytes effectHash 4) ++ data by
        simp [List.append_assoc]]
  rw [List.drop_append_of_le_length (by simp [leBytes])]
  rw [List.drop_eq_nil_of_le (as := leBytes reqSeq 8 ++ leBytes data.length 4
      ++ leBytes effectHash 4) (i := 16) (by simp [leBytes])]
  simp

theorem readU64_body_result_0 (cookie reqSeq status resultHash : Nat)
    (data : List Nat) :
    readU64 (bodyBytes (.result cookie reqSeq status resultHash data)) 0
      = reqSeq % 18446744073709551616 := by
  unfold bodyBytes
  rw [readU64_append_left _ _ 0 (by rw [leBytes_length]; omega)]
  exact readU64_leBytes8 reqSeq

theorem readU32_body_result_8 (cookie reqSeq status resultHash : Nat)
    (data : List Nat) :
    readU32 (bodyBytes (.result cookie reqSeq status resultHash data)) 8
      = status % 4294967296 := by
  unfold bodyBytes
  rw [readU32_append_right _ _ 8 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU32_leBytes4 status (leBytes resultHash 4 ++ (leBytes data.length 4 ++ data))

theorem readU32_body_result_12 (cookie reqSeq status resultHash : Nat)
    (data : List Nat) :
    readU32 (bodyBytes (.result cookie reqSeq status resultHash data)) 12
      = resultHash % 4294967296 := by
  unfold bodyBytes
  rw [readU32_append_right _ _ 12 (by rw [leBytes_length]; omega)]
  rw [leBytes_length]
  rw [readU32_append_right _ _ 4 (by rw [leBytes_length]; omega)]
  rw [leBytes_length, Nat.sub_self]
  exact readU32_leBytes4 resultHash (leBytes data.length 4 ++ data)

theorem drop20_body_result (cookie reqSeq status resultHash : Nat)
    (data : List Nat) :
    (bodyBytes (.result cookie reqSeq status resultHash data)).drop 20 = data := by
  simp only [bodyBytes]
  rw [show leBytes reqSeq 8 ++ (leBytes status 4 ++ (leBytes resultHash 4 ++
        (leBytes data.length 4 ++ data)))
      = (leBytes reqSeq 8 ++ leBytes status 4 ++ leBytes resultHash 4
          ++ leBytes data.length 4) ++ data by
        simp [List.append_assoc]]
  rw [List.drop_append_of_le_length (by simp [leBytes])]
  rw [List.drop_eq_nil_of_le (as := leBytes reqSeq 8 ++ leBytes status 4
      ++ leBytes resultHash 4 ++ leBytes data.length 4) (i := 20) (by simp [leBytes])]
  simp

theorem decodeRecordPayload_encode_instance (seq epoch flags previousEpoch nextSeq : Nat)
    (hprev : previousEpoch < 2 ^ 32) (hnext : nextSeq < 2 ^ 64) :
    decodeRecordPayload (encodeRecord seq epoch flags (.instance previousEpoch nextSeq))
      (kindByte (.instance previousEpoch nextSeq))
      (payloadLen (.instance previousEpoch nextSeq))
      = some (.instance previousEpoch nextSeq) := by
  unfold decodeRecordPayload recordHeaderBytes
  dsimp only [kindByte, payloadLen]
  rw [readU64_enc_28, encode_drop40]
  rw [show clientCookie (.instance previousEpoch nextSeq) = 0 from rfl]
  rw [readU32_body_instance, Nat.mod_eq_of_lt hprev,
      readU64_body_instance, Nat.mod_eq_of_lt hnext]
  simp

theorem decodeRecordPayload_encode_admit (seq epoch flags cookie reqSeq op flags16 argHash : Nat)
    (hcookie : cookie < 2 ^ 64) (hreq : reqSeq < 2 ^ 64)
    (hop : op < 2 ^ 16) (hflags16 : flags16 < 2 ^ 16)
    (harg : argHash < 2 ^ 32) :
    decodeRecordPayload (encodeRecord seq epoch flags
        (.admit cookie reqSeq op flags16 argHash))
      (kindByte (.admit cookie reqSeq op flags16 argHash))
      (payloadLen (.admit cookie reqSeq op flags16 argHash))
      = some (.admit cookie reqSeq op flags16 argHash) := by
  unfold decodeRecordPayload recordHeaderBytes
  dsimp only [kindByte, payloadLen]
  rw [readU64_enc_28, encode_drop40]
  rw [show clientCookie (.admit cookie reqSeq op flags16 argHash) = cookie from rfl]
  rw [Nat.mod_eq_of_lt hcookie]
  rw [readU64_body_admit_0, Nat.mod_eq_of_lt hreq,
      readU16_body_admit_8, Nat.mod_eq_of_lt hop,
      readU16_body_admit_10, Nat.mod_eq_of_lt hflags16,
      readU32_body_admit_12, Nat.mod_eq_of_lt harg]
  simp

theorem decodeRecordPayload_encode_effect (seq epoch flags cookie reqSeq effectHash : Nat)
    (data : List Nat) (hcookie : cookie < 2 ^ 64) (hreq : reqSeq < 2 ^ 64)
    (heffect : effectHash < 2 ^ 32)
    (hlen : data.length ≤ maxDataBytes) :
    decodeRecordPayload (encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data))
      (kindByte (.effect cookie reqSeq effectHash data))
      (payloadLen (.effect cookie reqSeq effectHash data))
      = some (.effect cookie reqSeq effectHash data) := by
  have hdata32 : data.length < 2 ^ 32 := by
    have h := hlen; simp [maxDataBytes] at h; omega
  unfold decodeRecordPayload recordHeaderBytes
  dsimp only [kindByte, payloadLen]
  rw [readU64_enc_28, encode_drop40]
  rw [show clientCookie (.effect cookie reqSeq effectHash data) = cookie from rfl]
  rw [Nat.mod_eq_of_lt hcookie]
  rw [readU64_body_effect_0, Nat.mod_eq_of_lt hreq,
      readU32_body_effect_12, Nat.mod_eq_of_lt heffect,
      readU32_body_effect, Nat.mod_eq_of_lt hdata32,
      drop16_body_effect]
  simp [hlen]

theorem decodeRecordPayload_encode_result (seq epoch flags cookie reqSeq status resultHash : Nat)
    (data : List Nat) (hcookie : cookie < 2 ^ 64) (hreq : reqSeq < 2 ^ 64)
    (hstatus : status < 2 ^ 32) (hresult : resultHash < 2 ^ 32)
    (hlen : data.length ≤ maxDataBytes) :
    decodeRecordPayload (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data))
      (kindByte (.result cookie reqSeq status resultHash data))
      (payloadLen (.result cookie reqSeq status resultHash data))
      = some (.result cookie reqSeq status resultHash data) := by
  have hdata32 : data.length < 2 ^ 32 := by
    have h := hlen; simp [maxDataBytes] at h; omega
  unfold decodeRecordPayload recordHeaderBytes
  dsimp only [kindByte, payloadLen]
  rw [readU64_enc_28, encode_drop40]
  rw [show clientCookie (.result cookie reqSeq status resultHash data) = cookie from rfl]
  rw [Nat.mod_eq_of_lt hcookie]
  rw [readU64_body_result_0, Nat.mod_eq_of_lt hreq,
      readU32_body_result_8, Nat.mod_eq_of_lt hstatus,
      readU32_body_result_12, Nat.mod_eq_of_lt hresult,
      readU32_body_result, Nat.mod_eq_of_lt hdata32,
      drop20_body_result]
  simp [hlen]

theorem decodeRecordPayload_encode_ack (seq epoch flags cookie nextSeq : Nat)
    (hcookie : cookie < 2 ^ 64) (hnext : nextSeq < 2 ^ 64)
    (hcnon : cookie ≠ 0) (hnnon : nextSeq ≠ 0) :
    decodeRecordPayload (encodeRecord seq epoch flags (.ack cookie nextSeq))
      (kindByte (.ack cookie nextSeq))
      (payloadLen (.ack cookie nextSeq))
      = some (.ack cookie nextSeq) := by
  unfold decodeRecordPayload recordHeaderBytes
  dsimp only [kindByte, payloadLen]
  rw [readU64_enc_28, encode_drop40]
  rw [show clientCookie (.ack cookie nextSeq) = cookie from rfl]
  rw [Nat.mod_eq_of_lt hcookie]
  rw [readU64_body_ack, Nat.mod_eq_of_lt hnext]
  simp [hcnon, hnnon]

theorem parseRecordExact_encode (seq epoch flags : Nat) (p : RecPayload)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hpl32 : payloadLen p < 2 ^ 32) (hmax : payloadLen p ≤ maxPayloadBytes)
    (hd : ∀ b ∈ dataOf p, b < 256)
    (hdecode : decodeRecordPayload (encodeRecord seq epoch flags p)
      (kindByte p) (payloadLen p) = some p) :
    parseRecordExact (encodeRecord seq epoch flags p)
      = .ok { seq := seq, epoch := epoch, flags := flags, payload := p }
          (40 + payloadLen p) := by
  have hlen := encode_length seq epoch flags p
  have hmagic := readU32_enc_0 seq epoch flags p
  have hver := readU16_enc_4 seq epoch flags p
  have hkind := byteAt_enc_6 seq epoch flags p
  have hflagsB := byteAt_enc_7 seq epoch flags p
  have hr8 : readU32 (encodeRecord seq epoch flags p) 8 = payloadLen p := by
    rw [readU32_enc_8, Nat.mod_eq_of_lt hpl32]
  have hseqread : readU64 (encodeRecord seq epoch flags p) 12 = seq := by
    rw [readU64_enc_12, Nat.mod_eq_of_lt hseq]
  have hepochread : readU32 (encodeRecord seq epoch flags p) 20 = epoch := by
    rw [readU32_enc_20, Nat.mod_eq_of_lt hepoch]
  have htake : (encodeRecord seq epoch flags p).take
        (recordHeaderBytes + readU32 (encodeRecord seq epoch flags p) 8)
      = encodeRecord seq epoch flags p := by
    unfold recordHeaderBytes
    rw [hr8, ← hlen, List.take_length]
  have hcrc : recordCrcOk ((encodeRecord seq epoch flags p).take
        (recordHeaderBytes + readU32 (encodeRecord seq epoch flags p) 8)) = true := by
    rw [htake]
    exact recordCrcOk_encode seq epoch flags p (kindByte_lt p) (by omega) hd
  unfold parseRecordExact
  dsimp only
  rw [ite_eq_right (by unfold recordHeaderBytes; rw [hlen]; omega)]
  rw [ite_eq_right (by rw [hmagic]; simp)]
  rw [ite_eq_right (by rw [hver]; simp)]
  rw [ite_eq_right (by
    rw [hkind]
    rintro (h | h)
    · have := kindByte_ge_one p; omega
    · have := kindByte_le_five p; omega)]
  rw [ite_eq_right (by rw [hflagsB]; omega)]
  rw [ite_eq_right (by rw [hr8]; omega)]
  rw [ite_eq_right (by rw [hlen, hr8]; unfold recordHeaderBytes; omega)]
  rw [ite_eq_right (by rw [hcrc]; simp)]
  rw [hkind, hr8, hdecode, hseqread, hepochread, hflagsB]
  unfold recordHeaderBytes
  rfl

theorem parseRecordExact_encode_instance (seq epoch flags previousEpoch nextSeq : Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hprev : previousEpoch < 2 ^ 32) (hnext : nextSeq < 2 ^ 64) :
    parseRecordExact (encodeRecord seq epoch flags (.instance previousEpoch nextSeq))
      = .ok { seq := seq, epoch := epoch, flags := flags,
              payload := .instance previousEpoch nextSeq } (40 + 12) :=
  parseRecordExact_encode seq epoch flags (.instance previousEpoch nextSeq)
    hflags hseq hepoch (by simp [payloadLen])
    (by simp [payloadLen, maxPayloadBytes])
    (by intro b hb; simp [dataOf] at hb)
    (decodeRecordPayload_encode_instance seq epoch flags previousEpoch nextSeq hprev hnext)

theorem parseRecordExact_encode_admit
    (seq epoch flags cookie reqSeq op flags16 argHash : Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hcookie : cookie < 2 ^ 64) (hreq : reqSeq < 2 ^ 64)
    (hop : op < 2 ^ 16) (hflags16 : flags16 < 2 ^ 16)
    (harg : argHash < 2 ^ 32) :
    parseRecordExact (encodeRecord seq epoch flags
        (.admit cookie reqSeq op flags16 argHash))
      = .ok { seq := seq, epoch := epoch, flags := flags,
              payload := .admit cookie reqSeq op flags16 argHash } (40 + 16) :=
  parseRecordExact_encode seq epoch flags (.admit cookie reqSeq op flags16 argHash)
    hflags hseq hepoch (by simp [payloadLen])
    (by simp [payloadLen, maxPayloadBytes])
    (by intro b hb; simp [dataOf] at hb)
    (decodeRecordPayload_encode_admit seq epoch flags cookie reqSeq op flags16 argHash
      hcookie hreq hop hflags16 harg)

theorem parseRecordExact_encode_effect
    (seq epoch flags cookie reqSeq effectHash : Nat) (data : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hcookie : cookie < 2 ^ 64) (hreq : reqSeq < 2 ^ 64)
    (heffect : effectHash < 2 ^ 32)
    (hlen : data.length ≤ maxDataBytes) (hd : ∀ b ∈ data, b < 256) :
    parseRecordExact (encodeRecord seq epoch flags
        (.effect cookie reqSeq effectHash data))
      = .ok { seq := seq, epoch := epoch, flags := flags,
              payload := .effect cookie reqSeq effectHash data }
          (40 + (16 + data.length)) :=
  parseRecordExact_encode seq epoch flags (.effect cookie reqSeq effectHash data)
    hflags hseq hepoch
    (by have h := hlen; simp [payloadLen, maxDataBytes] at h ⊢; omega)
    (by have h := hlen; simp [payloadLen, maxDataBytes, maxPayloadBytes] at h ⊢; omega)
    (by simpa [dataOf] using hd)
    (decodeRecordPayload_encode_effect seq epoch flags cookie reqSeq effectHash data
      hcookie hreq heffect hlen)

theorem parseRecordExact_encode_result
    (seq epoch flags cookie reqSeq status resultHash : Nat) (data : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hcookie : cookie < 2 ^ 64) (hreq : reqSeq < 2 ^ 64)
    (hstatus : status < 2 ^ 32) (hresult : resultHash < 2 ^ 32)
    (hlen : data.length ≤ maxDataBytes) (hd : ∀ b ∈ data, b < 256) :
    parseRecordExact (encodeRecord seq epoch flags
        (.result cookie reqSeq status resultHash data))
      = .ok { seq := seq, epoch := epoch, flags := flags,
              payload := .result cookie reqSeq status resultHash data }
          (40 + (20 + data.length)) :=
  parseRecordExact_encode seq epoch flags (.result cookie reqSeq status resultHash data)
    hflags hseq hepoch
    (by have h := hlen; simp [payloadLen, maxDataBytes] at h ⊢; omega)
    (by have h := hlen; simp [payloadLen, maxDataBytes, maxPayloadBytes] at h ⊢; omega)
    (by simpa [dataOf] using hd)
    (decodeRecordPayload_encode_result seq epoch flags cookie reqSeq status resultHash data
      hcookie hreq hstatus hresult hlen)

theorem parseRecordExact_encode_ack (seq epoch flags cookie nextSeq : Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hcookie : cookie < 2 ^ 64) (hnext : nextSeq < 2 ^ 64)
    (hcnon : cookie ≠ 0) (hnnon : nextSeq ≠ 0) :
    parseRecordExact (encodeRecord seq epoch flags (.ack cookie nextSeq))
      = .ok { seq := seq, epoch := epoch, flags := flags,
              payload := .ack cookie nextSeq } (40 + 8) :=
  parseRecordExact_encode seq epoch flags (.ack cookie nextSeq)
    hflags hseq hepoch (by simp [payloadLen])
    (by simp [payloadLen, maxPayloadBytes])
    (by intro b hb; simp [dataOf] at hb)
    (decodeRecordPayload_encode_ack seq epoch flags cookie nextSeq
      hcookie hnext hcnon hnnon)


theorem parseRecordExact_ok_bounds {bs : List Nat} {r : DecodedRecord} {total : Nat}
    (h : parseRecordExact bs = .ok r total) :
    recordHeaderBytes ≤ total ∧ total ≤ bs.length := by
  unfold parseRecordExact at h
  dsimp only at h
  by_cases h1 : bs.length < recordHeaderBytes
  · rw [ite_eq_left h1] at h; cases h
  rw [ite_eq_right h1] at h
  by_cases h2 : readU32 bs 0 ≠ recordMagic
  · rw [ite_eq_left h2] at h; cases h
  rw [ite_eq_right h2] at h
  by_cases h3 : readU16 bs 4 ≠ walVersion
  · rw [ite_eq_left h3] at h; cases h
  rw [ite_eq_right h3] at h
  by_cases h4 : byteAt bs 6 < 1 ∨ 5 < byteAt bs 6
  · rw [ite_eq_left h4] at h; cases h
  rw [ite_eq_right h4] at h
  by_cases h5 : 1 < byteAt bs 7
  · rw [ite_eq_left h5] at h; cases h
  rw [ite_eq_right h5] at h
  by_cases h6 : maxPayloadBytes < readU32 bs 8
  · rw [ite_eq_left h6] at h; cases h
  rw [ite_eq_right h6] at h
  by_cases h7 : bs.length < recordHeaderBytes + readU32 bs 8
  · rw [ite_eq_left h7] at h; cases h
  rw [ite_eq_right h7] at h
  by_cases h8 : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) ≠ true
  · rw [ite_eq_left h8] at h; cases h
  rw [ite_eq_right h8] at h
  cases hdec : decodeRecordPayload bs (byteAt bs 6) (readU32 bs 8) with
  | none =>
      rw [hdec] at h
      cases h
  | some payload =>
      rw [hdec] at h
      injection h with hrec htot
      rw [← htot]
      constructor <;> omega

theorem parseRecordExact_encode_matches_parseRecord
    (seq epoch flags : Nat) (p : RecPayload)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hpl32 : payloadLen p < 2 ^ 32) (hmax : payloadLen p ≤ maxPayloadBytes)
    (hd : ∀ b ∈ dataOf p, b < 256)
    (hdecode : decodeRecordPayload (encodeRecord seq epoch flags p)
      (kindByte p) (payloadLen p) = some p)
    (hshape : shapeValid (encodeRecord seq epoch flags p) = true) :
    parseRecordExact (encodeRecord seq epoch flags p)
      = .ok { seq := seq, epoch := epoch, flags := flags, payload := p }
          (40 + payloadLen p) ∧
    parseRecord recordCrcOk (encodeRecord seq epoch flags p)
      = .ok (40 + payloadLen p) seq := by
  constructor
  · exact parseRecordExact_encode seq epoch flags p hflags hseq hepoch hpl32 hmax hd hdecode
  · exact parseRecord_encode seq epoch flags p hflags hpl32 hmax
      (kindByte_lt p) hd hseq hshape

-- Early classification branches, each isolated behind the failing check.

theorem parseRecordExact_incomplete_short (bs : List Nat)
    (h : bs.length < recordHeaderBytes) :
    parseRecordExact bs = .err .incomplete := by
  simp [parseRecordExact, h]

theorem parseRecordExact_badMagic (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 ≠ recordMagic) :
    parseRecordExact bs = .err .badMagic := by
  simp [parseRecordExact, hshort, hmagic]

theorem parseRecordExact_badVersion (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 ≠ walVersion) :
    parseRecordExact bs = .err .badVersion := by
  simp [parseRecordExact, hshort, hmagic, hversion]

theorem parseRecordExact_badKind (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 < 1 ∨ 5 < byteAt bs 6) :
    parseRecordExact bs = .err .badKind := by
  unfold parseRecordExact
  dsimp only
  rw [ite_eq_right hshort]
  rw [ite_eq_right (by rw [hmagic]; simp)]
  rw [ite_eq_right (by rw [hversion]; simp)]
  rw [ite_eq_left hkind]

theorem parseRecordExact_badFlags (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hk1 : ¬ byteAt bs 6 < 1) (hk5 : ¬ 5 < byteAt bs 6)
    (hflags : 1 < byteAt bs 7) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, hshort, hmagic, hversion, hk1, hk5, hflags]

theorem parseRecordExact_tooLarge (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hk1 : ¬ byteAt bs 6 < 1) (hk5 : ¬ 5 < byteAt bs 6)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplen : maxPayloadBytes < readU32 bs 8) :
    parseRecordExact bs = .err .tooLarge := by
  simp [parseRecordExact, hshort, hmagic, hversion, hk1, hk5, hflags, hplen]

theorem parseRecordExact_incomplete_total (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hk1 : ¬ byteAt bs 6 < 1) (hk5 : ¬ 5 < byteAt bs 6)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : bs.length < recordHeaderBytes + readU32 bs 8) :
    parseRecordExact bs = .err .incomplete := by
  simp [parseRecordExact, hshort, hmagic, hversion, hk1, hk5, hflags, hplenmax, hlen]

theorem parseRecordExact_checksum (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hk1 : ¬ byteAt bs 6 < 1) (hk5 : ¬ 5 < byteAt bs 6)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) ≠ true) :
    parseRecordExact bs = .err .checksum := by
  simp [parseRecordExact, hshort, hmagic, hversion, hk1, hk5, hflags,
    hplenmax, hlen, hcrc]


-- Shape (post-checksum) rejections, one per kind-specific failure.

theorem parseRecordExact_badHeader_instance_len (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 1)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : readU32 bs 8 ≠ 12) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen]

theorem parseRecordExact_badHeader_instance_cookie (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 1)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : readU32 bs 8 = 12)
    (hcookie : readU64 bs 28 ≠ 0) :
    parseRecordExact bs = .err .badHeader := by
  have hplenmax' : ¬ maxPayloadBytes < 12 := by simpa [hplen] using hplenmax
  have hlen' : ¬ bs.length < recordHeaderBytes + 12 := by simpa [hplen] using hlen
  have hcrc' : recordCrcOk (bs.take (recordHeaderBytes + 12)) = true := by
    simpa [hplen] using hcrc
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax', hlen', hcrc', hplen, hcookie]

theorem parseRecordExact_badHeader_admit_len (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 2)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : readU32 bs 8 ≠ 16) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen]

theorem parseRecordExact_badHeader_effect_short (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 3)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : ¬ 16 ≤ readU32 bs 8) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen]

theorem parseRecordExact_badHeader_effect_tooLarge (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 3)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : 16 ≤ readU32 bs 8)
    (hdata : ¬ readU32 (bs.drop recordHeaderBytes) 8 ≤ maxDataBytes) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen, hdata]

theorem parseRecordExact_badHeader_effect_len (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 3)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : 16 ≤ readU32 bs 8)
    (hdata : readU32 (bs.drop recordHeaderBytes) 8 ≤ maxDataBytes)
    (hmis : 16 + readU32 (bs.drop recordHeaderBytes) 8 ≠ readU32 bs 8) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen, hdata, hmis]

theorem parseRecordExact_badHeader_result_short (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 4)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : ¬ 20 ≤ readU32 bs 8) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen]

theorem parseRecordExact_badHeader_result_tooLarge (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 4)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : 20 ≤ readU32 bs 8)
    (hdata : ¬ readU32 (bs.drop recordHeaderBytes) 16 ≤ maxDataBytes) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen, hdata]

theorem parseRecordExact_badHeader_result_len (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 4)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : 20 ≤ readU32 bs 8)
    (hdata : readU32 (bs.drop recordHeaderBytes) 16 ≤ maxDataBytes)
    (hmis : 20 + readU32 (bs.drop recordHeaderBytes) 16 ≠ readU32 bs 8) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen, hdata, hmis]

theorem parseRecordExact_badHeader_ack_len (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 5)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : readU32 bs 8 ≠ 8) :
    parseRecordExact bs = .err .badHeader := by
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax, hlen, hcrc, hplen]

theorem parseRecordExact_badHeader_ack_cookie (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 5)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : readU32 bs 8 = 8)
    (hcookie : readU64 bs 28 = 0) :
    parseRecordExact bs = .err .badHeader := by
  have hplenmax' : ¬ maxPayloadBytes < 8 := by simpa [hplen] using hplenmax
  have hlen' : ¬ bs.length < recordHeaderBytes + 8 := by simpa [hplen] using hlen
  have hcrc' : recordCrcOk (bs.take (recordHeaderBytes + 8)) = true := by
    simpa [hplen] using hcrc
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax', hlen', hcrc', hplen, hcookie]

theorem parseRecordExact_badHeader_ack_seq (bs : List Nat)
    (hshort : ¬ bs.length < recordHeaderBytes)
    (hmagic : readU32 bs 0 = recordMagic)
    (hversion : readU16 bs 4 = walVersion)
    (hkind : byteAt bs 6 = 5)
    (hflags : ¬ 1 < byteAt bs 7)
    (hplenmax : ¬ maxPayloadBytes < readU32 bs 8)
    (hlen : ¬ bs.length < recordHeaderBytes + readU32 bs 8)
    (hcrc : recordCrcOk (bs.take (recordHeaderBytes + readU32 bs 8)) = true)
    (hplen : readU32 bs 8 = 8)
    (hcookie : readU64 bs 28 ≠ 0)
    (hseq : readU64 (bs.drop recordHeaderBytes) 0 = 0) :
    parseRecordExact bs = .err .badHeader := by
  have hplenmax' : ¬ maxPayloadBytes < 8 := by simpa [hplen] using hplenmax
  have hlen' : ¬ bs.length < recordHeaderBytes + 8 := by simpa [hplen] using hlen
  have hcrc' : recordCrcOk (bs.take (recordHeaderBytes + 8)) = true := by
    simpa [hplen] using hcrc
  simp [parseRecordExact, decodeRecordPayload, hshort, hmagic, hversion,
    hkind, hflags, hplenmax', hlen', hcrc', hplen, hcookie, hseq]


/-! ### Wave 38: live `RequestLog` API over the record writer

    Models `prima-runtime/src/recovery/requests.rs`'s live
    `admit/effect/complete/unknown/query` state machine.  Each mutating
    operation validates request state, table budget and conflicts first, then
    appends the real encoded record through `appendModelCap`.  A WAL error
    leaves the request table, ack watermarks and accepted record list
    untouched while retaining the writer state returned by `appendModelCap`
    (including the seq-exhausted partial write).  A successful append updates
    writer state, table and record list together. -/

inductive LogErr
  | request (e : RqErr)
  | wal (e : AppendError)
  deriving Repr, DecidableEq

structure RqLog where
  capacity : Nat
  st : WriterState
  epoch : Nat
  table : RqTable
  acks : AckList
  recs : List RawRec
  deriving Repr, DecidableEq

inductive AdmitOutcome
  | new
  | existing (state : RqState)
  deriving Repr, DecidableEq

inductive RqQuery
  | complete (status : Nat) (data : List Nat)
  | inProgress
  | unknown (status : Option Nat)
  | notFound
  deriving Repr, DecidableEq

inductive QueryLiveOut
  | ok (q : RqQuery)
  | corrupt
  deriving Repr, DecidableEq

inductive LiveOut (α : Type)
  | ok (value : α) (log : RqLog)
  | err (error : LogErr) (log : RqLog)
  deriving Repr, DecidableEq

def admitRecPayload (id : ReqId) (op flags16 argHash : Nat) : RecPayload :=
  .admit id.cookie id.seq op flags16 argHash

def effectRecPayload (id : ReqId) (effectHash : Nat) (data : List Nat) : RecPayload :=
  .effect id.cookie id.seq effectHash data

def resultRecPayload (id : ReqId) (status resultHash : Nat) (data : List Nat) : RecPayload :=
  .result id.cookie id.seq status resultHash data

def logAdmit (log : RqLog) (id : ReqId) (op flags16 argHash : Nat) :
    LiveOut AdmitOutcome :=
  if id.seq < acknowledgedNext log.acks id.cookie then
    .err (.request .retired) log
  else
    match findRq log.table id with
    | some e =>
        if e.op = op ∧ e.argHash = argHash then
          .ok (.existing e.state) log
        else
          .err (.request .conflict) log
    | none =>
        if log.table.length < maxTrackedRequests then
          let p := admitRecPayload id op flags16 argHash
          match appendModelCap log.capacity log.st log.epoch 0 p with
          | .ok _ st' =>
              .ok .new { log with
                st := st'
                table := log.table ++ [newAdmitEntry id op argHash]
                recs := log.recs ++ [⟨log.epoch, 0, p⟩] }
          | .err e st' => .err (.wal e) { log with st := st' }
        else
          .err (.request .tableFull) log

def logEffect (log : RqLog) (id : ReqId) (data : List Nat) : LiveOut Unit :=
  let effectHash := crc32c data
  match findRq log.table id with
  | none => .err (.request .badState) log
  | some e =>
      match e.state with
      | .admitted =>
          let p := effectRecPayload id effectHash data
          match appendModelCap log.capacity log.st log.epoch 0 p with
          | .ok _ st' =>
              .ok () { log with
                st := st'
                table := updateRq log.table id fun x =>
                  { x with effectHash := some effectHash, state := .effectPending }
                recs := log.recs ++ [⟨log.epoch, 0, p⟩] }
          | .err e st' => .err (.wal e) { log with st := st' }
      | .effectPending =>
          if e.effectHash = some effectHash then .ok () log
          else .err (.request .conflict) log
      | .complete _ => .err (.request .conflict) log
      | .unknown _ => .err (.request .conflict) log

def logComplete (log : RqLog) (id : ReqId) (status : Nat) (data : List Nat) :
    LiveOut Unit :=
  let resultHash := crc32c data
  match findRq log.table id with
  | none => .err (.request .badState) log
  | some e =>
      match e.state with
      | .admitted | .effectPending =>
          let p := resultRecPayload id status resultHash data
          match appendModelCap log.capacity log.st log.epoch 0 p with
          | .ok _ st' =>
              .ok () { log with
                st := st'
                table := updateRq log.table id fun x =>
                  { x with state := .complete status, resultEpoch := some log.epoch }
                recs := log.recs ++ [⟨log.epoch, 0, p⟩] }
          | .err e st' => .err (.wal e) { log with st := st' }
      | .complete _ => .err (.request .conflict) log
      | .unknown _ => .err (.request .conflict) log

def logUnknown (log : RqLog) (id : ReqId) (status : Nat) : LiveOut Unit :=
  match findRq log.table id with
  | none => .err (.request .badState) log
  | some e =>
      match e.state with
      | .effectPending =>
          let p := resultRecPayload id status 0 []
          match appendModelCap log.capacity log.st log.epoch 1 p with
          | .ok _ st' =>
              .ok () { log with
                st := st'
                table := updateRq log.table id fun x =>
                  { x with state := .unknown status, resultEpoch := some log.epoch }
                recs := log.recs ++ [⟨log.epoch, 1, p⟩] }
          | .err e st' => .err (.wal e) { log with st := st' }
      | .admitted => .err (.request .badState) log
      | .complete _ => .err (.request .conflict) log
      | .unknown _ => .err (.request .conflict) log

def matchesComplete (r : RawRec) (id : ReqId) (expected : Nat) :
    Option (Nat × List Nat) :=
  if flagsUnknown r.flags = false then
    match r.payload with
    | .result cookie seq status _ data =>
        if cookie = id.cookie ∧ seq = id.seq ∧ status = expected then
          some (status, data)
        else none
    | _ => none
  else none

def lastCompleteResult (recs : List RawRec) (id : ReqId) (expected : Nat) :
    Option (Nat × List Nat) :=
  match recs with
  | [] => none
  | r :: rest =>
      match lastCompleteResult rest id expected with
      | some res => some res
      | none => matchesComplete r id expected

def queryLog (log : RqLog) (id : ReqId) : QueryLiveOut :=
  match findRq log.table id with
  | none => .ok .notFound
  | some e =>
      match e.state with
      | .admitted => .ok .inProgress
      | .effectPending => .ok (.unknown none)
      | .unknown s => .ok (.unknown (some s))
      | .complete s =>
          match lastCompleteResult log.recs id s with
          | some (status, data) => .ok (.complete status data)
          | none => .corrupt

theorem lastCompleteResult_single (r : RawRec) (id : ReqId) (expected : Nat) :
    lastCompleteResult [r] id expected = matchesComplete r id expected := by
  simp [lastCompleteResult]

theorem lastCompleteResult_two_matches (id : ReqId)
    (expected epoch1 epoch2 status1 status2 resultHash1 resultHash2 flags1 flags2 : Nat)
    (data1 data2 : List Nat)
    (hf1 : flagsUnknown flags1 = false) (hf2 : flagsUnknown flags2 = false)
    (hst1 : status1 = expected) (hst2 : status2 = expected) :
    lastCompleteResult
      [⟨epoch1, flags1, .result id.cookie id.seq status1 resultHash1 data1⟩,
       ⟨epoch2, flags2, .result id.cookie id.seq status2 resultHash2 data2⟩]
      id expected = some (status2, data2) := by
  have htail : lastCompleteResult
      [⟨epoch2, flags2, .result id.cookie id.seq status2 resultHash2 data2⟩]
      id expected = some (status2, data2) := by
    simp [lastCompleteResult_single, matchesComplete, hf2, hst2]
  have _hm1 : matchesComplete
      ⟨epoch1, flags1, .result id.cookie id.seq status1 resultHash1 data1⟩
      id expected = some (status1, data1) := by
    simp [matchesComplete, hf1, hst1]
  have hstep : lastCompleteResult
      [⟨epoch1, flags1, .result id.cookie id.seq status1 resultHash1 data1⟩,
       ⟨epoch2, flags2, .result id.cookie id.seq status2 resultHash2 data2⟩]
      id expected
      = (match lastCompleteResult
          [⟨epoch2, flags2, .result id.cookie id.seq status2 resultHash2 data2⟩]
          id expected with
         | some res => some res
         | none => matchesComplete
            ⟨epoch1, flags1, .result id.cookie id.seq status1 resultHash1 data1⟩
            id expected) := rfl
  rw [hstep, htail]

theorem logAdmit_retired (log : RqLog) (id : ReqId) (op flags16 argHash : Nat)
    (hret : id.seq < acknowledgedNext log.acks id.cookie) :
    logAdmit log id op flags16 argHash = .err (.request .retired) log := by
  simp [logAdmit, hret]

theorem logAdmit_existing (log : RqLog) (id : ReqId) (op flags16 argHash : Nat)
    (e : RqEntry)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = some e)
    (hop : e.op = op) (hhash : e.argHash = argHash) :
    logAdmit log id op flags16 argHash = .ok (.existing e.state) log := by
  simp [logAdmit, hnr, hfind, hop, hhash]

theorem logAdmit_conflict (log : RqLog) (id : ReqId) (op flags16 argHash : Nat)
    (e : RqEntry)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = some e)
    (hconf : ¬ (e.op = op ∧ e.argHash = argHash)) :
    logAdmit log id op flags16 argHash = .err (.request .conflict) log := by
  simp [logAdmit, hnr, hfind, hconf]

theorem logAdmit_tableFull (log : RqLog) (id : ReqId) (op flags16 argHash : Nat)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = none)
    (hfull : ¬ log.table.length < maxTrackedRequests) :
    logAdmit log id op flags16 argHash = .err (.request .tableFull) log := by
  simp [logAdmit, hnr, hfind, hfull]

theorem logAdmit_append_full_preserves (log : RqLog) (id : ReqId)
    (op flags16 argHash : Nat)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = none)
    (hlen : log.table.length < maxTrackedRequests)
    (hmax : ¬ maxPayloadBytes < payloadLen (admitRecPayload id op flags16 argHash))
    (hcap : log.capacity <
      log.st.used + (40 + payloadLen (admitRecPayload id op flags16 argHash))) :
    logAdmit log id op flags16 argHash = .err (.wal .full) log := by
  have happ := appendCap_full (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := admitRecPayload id op flags16 argHash) hmax hcap
  simp [logAdmit, hnr, hfind, hlen, happ]

theorem logAdmit_append_err_preserves (log : RqLog) (id : ReqId)
    (op flags16 argHash : Nat) (err : AppendError) (st' : WriterState)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = none)
    (hlen : log.table.length < maxTrackedRequests)
    (happ : appendModelCap log.capacity log.st log.epoch 0
      (admitRecPayload id op flags16 argHash) = .err err st') :
    logAdmit log id op flags16 argHash = .err (.wal err) { log with st := st' } ∧
    ({ log with st := st' } : RqLog).table = log.table ∧
    ({ log with st := st' } : RqLog).acks = log.acks ∧
    ({ log with st := st' } : RqLog).recs = log.recs ∧
    ({ log with st := st' } : RqLog).capacity = log.capacity ∧
    ({ log with st := st' } : RqLog).epoch = log.epoch := by
  have hlog : logAdmit log id op flags16 argHash
      = .err (.wal err) { log with st := st' } := by
    simp [logAdmit, hnr, hfind, hlen, happ]
  exact ⟨hlog, rfl, rfl, rfl, rfl, rfl⟩

theorem logAdmit_seqExhausted_partial_write (log : RqLog) (id : ReqId)
    (op flags16 argHash : Nat)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = none)
    (hlen : log.table.length < maxTrackedRequests)
    (hmax : ¬ maxPayloadBytes < payloadLen (admitRecPayload id op flags16 argHash))
    (hcap : ¬ log.capacity <
      log.st.used + (40 + payloadLen (admitRecPayload id op flags16 argHash)))
    (hpay : payloadError 0 (admitRecPayload id op flags16 argHash) = none)
    (hnext : ¬ log.st.nextSeq < u64Max) :
    ∃ log',
      logAdmit log id op flags16 argHash = .err (.wal .badHeader) log' ∧
      log'.st = {
        bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0
            (admitRecPayload id op flags16 argHash)) log.st.used
        used := log.st.used + (40 + payloadLen (admitRecPayload id op flags16 argHash))
        nextSeq := log.st.nextSeq } ∧
      log'.table = log.table ∧
      log'.acks = log.acks ∧
      log'.recs = log.recs ∧
      log'.capacity = log.capacity ∧
      log'.epoch = log.epoch := by
  have happ := appendCap_seqExhausted (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := admitRecPayload id op flags16 argHash) hmax hcap hpay hnext
  have hlog : logAdmit log id op flags16 argHash = .err (.wal .badHeader) {
      log with st := {
        bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0
            (admitRecPayload id op flags16 argHash)) log.st.used
        used := log.st.used + (40 + payloadLen (admitRecPayload id op flags16 argHash))
        nextSeq := log.st.nextSeq } } := by
    simp [logAdmit, hnr, hfind, hlen, happ]
  refine ⟨_, hlog, rfl, rfl, rfl, rfl, rfl, rfl⟩

theorem logAdmit_success_fields (log : RqLog) (id : ReqId) (op flags16 argHash : Nat)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = none)
    (hlen : log.table.length < maxTrackedRequests)
    (hmax : ¬ maxPayloadBytes < payloadLen (admitRecPayload id op flags16 argHash))
    (hcap : ¬ log.capacity <
      log.st.used + (40 + payloadLen (admitRecPayload id op flags16 argHash)))
    (hpay : payloadError 0 (admitRecPayload id op flags16 argHash) = none)
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log',
      logAdmit log id op flags16 argHash = .ok .new log' ∧
      findRq log'.table id = some (newAdmitEntry id op argHash) ∧
      log'.table = log.table ++ [newAdmitEntry id op argHash] ∧
      log'.recs = log.recs ++
        [⟨log.epoch, 0, admitRecPayload id op flags16 argHash⟩] ∧
      log'.acks = log.acks ∧
      log'.capacity = log.capacity ∧
      log'.epoch = log.epoch ∧
      log'.st.used = log.st.used +
        (40 + payloadLen (admitRecPayload id op flags16 argHash)) ∧
      log'.st.nextSeq = log.st.nextSeq + 1 ∧
      log'.st.bytes = writeRecord log.st.bytes
        (encodeRecord log.st.nextSeq log.epoch 0
          (admitRecPayload id op flags16 argHash)) log.st.used := by
  have happ := appendCap_ok_spec (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := admitRecPayload id op flags16 argHash) hmax hcap hpay hseq
  have hlog : logAdmit log id op flags16 argHash
      = .ok .new { log with
          st := { bytes := writeRecord log.st.bytes
                    (encodeRecord log.st.nextSeq log.epoch 0
                      (admitRecPayload id op flags16 argHash)) log.st.used
                  used := log.st.used +
                    (40 + payloadLen (admitRecPayload id op flags16 argHash))
                  nextSeq := log.st.nextSeq + 1 }
          table := log.table ++ [newAdmitEntry id op argHash]
          recs := log.recs ++
            [⟨log.epoch, 0, admitRecPayload id op flags16 argHash⟩] } := by
    simp [logAdmit, hnr, hfind, hlen, happ]
  refine ⟨_, hlog, ?_, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩
  exact findRq_append_new log.table (newAdmitEntry id op argHash) hfind

theorem logEffect_missing_badState (log : RqLog) (id : ReqId) (data : List Nat)
    (hfind : findRq log.table id = none) :
    logEffect log id data = .err (.request .badState) log := by
  simp [logEffect, hfind]

theorem logEffect_complete_conflict (log : RqLog) (id : ReqId) (data : List Nat)
    (e : RqEntry) (status : Nat)
    (hfind : findRq log.table id = some e) (hstate : e.state = .complete status) :
    logEffect log id data = .err (.request .conflict) log := by
  simp [logEffect, hfind, hstate]

theorem logEffect_unknown_conflict (log : RqLog) (id : ReqId) (data : List Nat)
    (e : RqEntry) (status : Nat)
    (hfind : findRq log.table id = some e) (hstate : e.state = .unknown status) :
    logEffect log id data = .err (.request .conflict) log := by
  simp [logEffect, hfind, hstate]

theorem logEffect_pending_same_idempotent (log : RqLog) (id : ReqId) (data : List Nat)
    (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .effectPending)
    (heff : e.effectHash = some (crc32c data)) :
    logEffect log id data = .ok () log := by
  simp [logEffect, hfind, hstate, heff]

theorem logEffect_pending_conflict (log : RqLog) (id : ReqId) (data : List Nat)
    (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .effectPending)
    (hconf : e.effectHash ≠ some (crc32c data)) :
    logEffect log id data = .err (.request .conflict) log := by
  simp [logEffect, hfind, hstate, hconf]

theorem logEffect_admitted_pending (log : RqLog) (id : ReqId) (data : List Nat)
    (e : RqEntry)
    (hfind : findRq log.table id = some e) :
    findRq (updateRq log.table id fun x =>
        { x with effectHash := some (crc32c data), state := .effectPending }) id
      = some { e with effectHash := some (crc32c data), state := .effectPending } := by
  apply findRq_update_same log.table id _
  · intro x; rfl
  · exact hfind

theorem logEffect_admitted_success (log : RqLog) (id : ReqId) (data : List Nat)
    (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .admitted)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (effectRecPayload id (crc32c data) data))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (effectRecPayload id (crc32c data) data)))
    (hpay : payloadError 0 (effectRecPayload id (crc32c data) data) = none)
    (hseq : log.st.nextSeq < u64Max) :
    logEffect log id data = .ok () { log with
      st := { bytes := writeRecord log.st.bytes
                (encodeRecord log.st.nextSeq log.epoch 0
                  (effectRecPayload id (crc32c data) data)) log.st.used
              used := log.st.used +
                (40 + payloadLen (effectRecPayload id (crc32c data) data))
              nextSeq := log.st.nextSeq + 1 }
      table := updateRq log.table id fun x =>
        { x with effectHash := some (crc32c data), state := .effectPending }
      recs := log.recs ++
        [⟨log.epoch, 0, effectRecPayload id (crc32c data) data⟩] } := by
  have happ := appendCap_ok_spec (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := effectRecPayload id (crc32c data) data) hmax hcap hpay hseq
  simp [logEffect, hfind, hstate, happ]

theorem logEffect_append_full_preserves (log : RqLog) (id : ReqId)
    (data : List Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .admitted)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (effectRecPayload id (crc32c data) data))
    (hcap : log.capacity < log.st.used +
      (40 + payloadLen (effectRecPayload id (crc32c data) data))) :
    logEffect log id data = .err (.wal .full) log := by
  have happ := appendCap_full (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := effectRecPayload id (crc32c data) data) hmax hcap
  simp [logEffect, hfind, hstate, happ]

theorem logComplete_missing_badState (log : RqLog) (id : ReqId)
    (status : Nat) (data : List Nat)
    (hfind : findRq log.table id = none) :
    logComplete log id status data = .err (.request .badState) log := by
  simp [logComplete, hfind]

theorem logComplete_terminal_conflict (log : RqLog) (id : ReqId)
    (status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hterm : (∃ s, e.state = .complete s) ∨ (∃ s, e.state = .unknown s)) :
    logComplete log id status data = .err (.request .conflict) log := by
  rcases hterm with ⟨s, hs⟩ | ⟨s, hs⟩ <;> simp [logComplete, hfind, hs]

theorem logComplete_success_admitted (log : RqLog) (id : ReqId)
    (status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .admitted)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status (crc32c data) data))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status (crc32c data) data)))
    (hpay : payloadError 0 (resultRecPayload id status (crc32c data) data) = none)
    (hseq : log.st.nextSeq < u64Max) :
    logComplete log id status data = .ok () { log with
      st := { bytes := writeRecord log.st.bytes
                (encodeRecord log.st.nextSeq log.epoch 0
                  (resultRecPayload id status (crc32c data) data)) log.st.used
              used := log.st.used +
                (40 + payloadLen (resultRecPayload id status (crc32c data) data))
              nextSeq := log.st.nextSeq + 1 }
      table := updateRq log.table id fun x =>
        { x with state := .complete status, resultEpoch := some log.epoch }
      recs := log.recs ++
        [⟨log.epoch, 0, resultRecPayload id status (crc32c data) data⟩] } := by
  have happ := appendCap_ok_spec (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := resultRecPayload id status (crc32c data) data) hmax hcap hpay hseq
  simp [logComplete, hfind, hstate, happ]

theorem logComplete_success_pending (log : RqLog) (id : ReqId)
    (status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .effectPending)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status (crc32c data) data))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status (crc32c data) data)))
    (hpay : payloadError 0 (resultRecPayload id status (crc32c data) data) = none)
    (hseq : log.st.nextSeq < u64Max) :
    logComplete log id status data = .ok () { log with
      st := { bytes := writeRecord log.st.bytes
                (encodeRecord log.st.nextSeq log.epoch 0
                  (resultRecPayload id status (crc32c data) data)) log.st.used
              used := log.st.used +
                (40 + payloadLen (resultRecPayload id status (crc32c data) data))
              nextSeq := log.st.nextSeq + 1 }
      table := updateRq log.table id fun x =>
        { x with state := .complete status, resultEpoch := some log.epoch }
      recs := log.recs ++
        [⟨log.epoch, 0, resultRecPayload id status (crc32c data) data⟩] } := by
  have happ := appendCap_ok_spec (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := resultRecPayload id status (crc32c data) data) hmax hcap hpay hseq
  simp [logComplete, hfind, hstate, happ]

theorem logComplete_append_full_preserves (log : RqLog) (id : ReqId)
    (status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .admitted)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status (crc32c data) data))
    (hcap : log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status (crc32c data) data))) :
    logComplete log id status data = .err (.wal .full) log := by
  have happ := appendCap_full (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 0)
    (p := resultRecPayload id status (crc32c data) data) hmax hcap
  simp [logComplete, hfind, hstate, happ]

theorem logUnknown_missing_badState (log : RqLog) (id : ReqId) (status : Nat)
    (hfind : findRq log.table id = none) :
    logUnknown log id status = .err (.request .badState) log := by
  simp [logUnknown, hfind]

theorem logUnknown_admitted_badState (log : RqLog) (id : ReqId) (status : Nat)
    (e : RqEntry)
    (hfind : findRq log.table id = some e) (hstate : e.state = .admitted) :
    logUnknown log id status = .err (.request .badState) log := by
  simp [logUnknown, hfind, hstate]

theorem logUnknown_terminal_conflict (log : RqLog) (id : ReqId) (status : Nat)
    (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hterm : (∃ s, e.state = .complete s) ∨ (∃ s, e.state = .unknown s)) :
    logUnknown log id status = .err (.request .conflict) log := by
  rcases hterm with ⟨s, hs⟩ | ⟨s, hs⟩ <;> simp [logUnknown, hfind, hs]

theorem logUnknown_success (log : RqLog) (id : ReqId) (status : Nat)
    (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .effectPending)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status 0 []))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status 0 [])))
    (hseq : log.st.nextSeq < u64Max) :
    logUnknown log id status = .ok () { log with
      st := { bytes := writeRecord log.st.bytes
                (encodeRecord log.st.nextSeq log.epoch 1
                  (resultRecPayload id status 0 [])) log.st.used
              used := log.st.used +
                (40 + payloadLen (resultRecPayload id status 0 []))
              nextSeq := log.st.nextSeq + 1 }
      table := updateRq log.table id fun x =>
        { x with state := .unknown status, resultEpoch := some log.epoch }
      recs := log.recs ++
        [⟨log.epoch, 1, resultRecPayload id status 0 []⟩] } := by
  have hpay : payloadError 1 (resultRecPayload id status 0 []) = none := by
    simp [resultRecPayload, payloadError]
  have happ := appendCap_ok_spec (capacity := log.capacity) (st := log.st)
    (epoch := log.epoch) (flags := 1)
    (p := resultRecPayload id status 0 []) hmax hcap hpay hseq
  simp [logUnknown, hfind, hstate, happ]

theorem logQuery_notFound (log : RqLog) (id : ReqId)
    (hfind : findRq log.table id = none) :
    queryLog log id = .ok .notFound := by
  simp [queryLog, hfind]

theorem logQuery_inProgress (log : RqLog) (id : ReqId) (e : RqEntry)
    (hfind : findRq log.table id = some e) (hstate : e.state = .admitted) :
    queryLog log id = .ok .inProgress := by
  simp [queryLog, hfind, hstate]

theorem logQuery_effectPending_unknown (log : RqLog) (id : ReqId) (e : RqEntry)
    (hfind : findRq log.table id = some e) (hstate : e.state = .effectPending) :
    queryLog log id = .ok (.unknown none) := by
  simp [queryLog, hfind, hstate]

theorem logQuery_explicit_unknown (log : RqLog) (id : ReqId) (e : RqEntry)
    (status : Nat)
    (hfind : findRq log.table id = some e) (hstate : e.state = .unknown status) :
    queryLog log id = .ok (.unknown (some status)) := by
  simp [queryLog, hfind, hstate]

theorem logQuery_complete_finds_result (log : RqLog) (id : ReqId)
    (e : RqEntry) (expected status : Nat) (data : List Nat)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .complete expected)
    (hres : lastCompleteResult log.recs id expected = some (status, data)) :
    queryLog log id = .ok (.complete status data) := by
  simp [queryLog, hfind, hstate, hres]

theorem logQuery_complete_missing_corrupt (log : RqLog) (id : ReqId)
    (e : RqEntry) (expected : Nat)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .complete expected)
    (hres : lastCompleteResult log.recs id expected = none) :
    queryLog log id = .corrupt := by
  simp [queryLog, hfind, hstate, hres]

theorem logQuery_complete_ignores_unknown_flag (log : RqLog) (id : ReqId)
    (e : RqEntry) (expected epoch resultHash : Nat) (data : List Nat)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .complete expected)
    (hrecs : log.recs =
      [⟨epoch, 1, .result id.cookie id.seq expected resultHash data⟩]) :
    queryLog log id = .corrupt := by
  have hmatch : matchesComplete
      ⟨epoch, 1, .result id.cookie id.seq expected resultHash data⟩ id expected
      = none := by
    simp [matchesComplete, flagsUnknown]
  have hres : lastCompleteResult
      [⟨epoch, 1, .result id.cookie id.seq expected resultHash data⟩] id expected
      = none := by
    simp [lastCompleteResult_single, hmatch]
  simp [queryLog, hfind, hstate, hrecs, hres]

theorem logQuery_complete_last_match (log : RqLog) (id : ReqId)
    (e : RqEntry) (expected epoch1 epoch2 status1 status2 resultHash1 resultHash2
      flags1 flags2 : Nat) (data1 data2 : List Nat)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .complete expected)
    (hrecs : log.recs =
      [⟨epoch1, flags1, .result id.cookie id.seq status1 resultHash1 data1⟩,
       ⟨epoch2, flags2, .result id.cookie id.seq status2 resultHash2 data2⟩])
    (hf1 : flagsUnknown flags1 = false) (hf2 : flagsUnknown flags2 = false)
    (hst1 : status1 = expected) (hst2 : status2 = expected) :
    queryLog log id = .ok (.complete status2 data2) := by
  have hres := lastCompleteResult_two_matches id expected epoch1 epoch2 status1 status2
    resultHash1 resultHash2 flags1 flags2 data1 data2 hf1 hf2 hst1 hst2
  simp [queryLog, hfind, hstate, hrecs, hres]


/-! ### Wave 39: RequestLog open / create / attach lifecycle

    Models `prima-runtime/src/recovery/requests.rs`'s `RequestLog::create`,
    `open` and `attach` on top of the byte segment model.  `create` formats
    an empty segment, appends the first `Instance` record and publishes the
    requested epoch in the segment header.  `open` restores the request
    table, publishes a monotone checked instance epoch, appends an `Instance`
    record carrying `previous_epoch` and the next writer sequence, then
    updates the segment header epoch.  `attach` restores without appending
    or rewriting the header. -/

inductive OpenLogOut
  | ok (log : RqLog)
  | err (error : LogErr) (log : RqLog)
  deriving Repr, DecidableEq

def createLogModel (bs : List Nat) (header : SegmentHeader)
    (instanceEpoch : Nat) : Except LogErr RqLog :=
  match formatModel bs header with
  | none => .error (.wal .badHeader)
  | some st0 =>
      let p := RecPayload.instance 0 st0.nextSeq
      match appendModelCap header.segmentBytes st0 instanceEpoch 0 p with
      | .err e _ => .error (.wal e)
      | .ok _ st1 =>
          match setEpochModel st1.bytes instanceEpoch with
          | none => .error (.wal .badHeader)
          | some (bs', _) =>
              .ok
                { capacity := header.segmentBytes
                  st := { st1 with bytes := bs' }
                  epoch := instanceEpoch
                  table := []
                  acks := []
                  recs := [⟨instanceEpoch, 0, p⟩] }

def openLogModel (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (requestedEpoch : Nat) : OpenLogOut :=
  match restoreModel header.instanceEpoch requests with
  | .error e =>
      .err (.request e)
        { capacity := header.segmentBytes
          st := st
          epoch := 0
          table := []
          acks := []
          recs := requests }
  | .ok (table, acks, previous) =>
      match publishEpochChecked requestedEpoch previous with
      | none =>
          .err (.wal .badHeader)
            { capacity := header.segmentBytes
              st := st
              epoch := previous
              table := table
              acks := acks
              recs := requests }
      | some published =>
          let p := RecPayload.instance previous st.nextSeq
          match appendModelCap header.segmentBytes st published 0 p with
          | .err e st' =>
              .err (.wal e)
                { capacity := header.segmentBytes
                  st := st'
                  epoch := previous
                  table := table
                  acks := acks
                  recs := requests }
          | .ok _ st1 =>
              match setEpochModel st1.bytes published with
              | none =>
                  .err (.wal .badHeader)
                    { capacity := header.segmentBytes
                      st := st1
                      epoch := previous
                      table := table
                      acks := acks
                      recs := requests }
              | some (bs', _) =>
                  .ok
                    { capacity := header.segmentBytes
                      st := { st1 with bytes := bs' }
                      epoch := published
                      table := table
                      acks := acks
                      recs := requests ++ [⟨published, 0, p⟩] }

def attachLogModel (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) : Except RqErr RqLog :=
  match restoreModel header.instanceEpoch requests with
  | .error e => .error e
  | .ok (table, acks, previous) =>
      .ok
        { capacity := header.segmentBytes
          st := st
          epoch := previous
          table := table
          acks := acks
          recs := requests }

theorem instancePayload_valid (previous next : Nat) :
    payloadValid (.instance previous next) := by
  simp [payloadValid, payloadLen, maxPayloadBytes, dataOf]

theorem payloadError_instance_zero (previous next : Nat) :
    payloadError 0 (.instance previous next) = none := by
  simp [payloadError]

theorem appendCap_instance_ok {capacity : Nat} {st : WriterState}
    {epoch previous next : Nat}
    (hcap : st.used + 52 ≤ capacity) (hseq : st.nextSeq < u64Max) :
    appendModelCap capacity st epoch 0 (.instance previous next)
      = .ok st.nextSeq
          { bytes := writeRecord st.bytes
              (encodeRecord st.nextSeq epoch 0 (.instance previous next)) st.used
            used := st.used + 52
            nextSeq := st.nextSeq + 1 } := by
  have h1 : ¬ maxPayloadBytes < payloadLen (.instance previous next) := by
    simp [payloadLen, maxPayloadBytes]
  have h2 : ¬ capacity < st.used + (40 + payloadLen (.instance previous next)) := by
    simp [payloadLen]
    omega
  have h3 : payloadError 0 (.instance previous next) = none :=
    payloadError_instance_zero previous next
  have h4 := appendCap_ok_spec (capacity := capacity) (st := st)
    (epoch := epoch) (flags := 0) (p := .instance previous next)
    h1 h2 h3 hseq
  simpa [payloadLen] using h4

theorem appendCap_instance_full {capacity : Nat} {st : WriterState}
    {epoch previous next : Nat}
    (hcap : capacity < st.used + 52) :
    appendModelCap capacity st epoch 0 (.instance previous next) = .err .full st := by
  have h1 : ¬ maxPayloadBytes < payloadLen (.instance previous next) := by
    simp [payloadLen, maxPayloadBytes]
  have h2 : capacity < st.used + (40 + payloadLen (.instance previous next)) := by
    simp [payloadLen]
    omega
  exact appendCap_full h1 h2

theorem appendCap_instance_seqExhausted {capacity : Nat} {st : WriterState}
    {epoch previous next : Nat}
    (hcap : st.used + 52 ≤ capacity) (hseq : ¬ st.nextSeq < u64Max) :
    appendModelCap capacity st epoch 0 (.instance previous next)
      = .err .badHeader
          { bytes := writeRecord st.bytes
              (encodeRecord st.nextSeq epoch 0 (.instance previous next)) st.used
            used := st.used + 52
            nextSeq := st.nextSeq } := by
  have h1 : ¬ maxPayloadBytes < payloadLen (.instance previous next) := by
    simp [payloadLen, maxPayloadBytes]
  have h2 : ¬ capacity < st.used + (40 + payloadLen (.instance previous next)) := by
    simp [payloadLen]
    omega
  have h3 : payloadError 0 (.instance previous next) = none :=
    payloadError_instance_zero previous next
  have h4 := appendCap_seqExhausted (capacity := capacity) (st := st)
    (epoch := epoch) (flags := 0) (p := .instance previous next)
    h1 h2 h3 hseq
  simpa [payloadLen] using h4

theorem previousEpochOf_self (e : Nat) : previousEpochOf e e = e := by
  by_cases h : e = 0
  · subst h
    simp [previousEpochOf]
  · simp [previousEpochOf, h]

theorem restoreModel_two_instances (headerEpoch a b : Nat) :
    restoreModel headerEpoch
      [⟨a, 0, .instance 0 1⟩, ⟨b, 0, .instance 0 1⟩]
      = .ok ([], [], previousEpochOf headerEpoch (max a b)) := by
  have hs1 : restoreStep [] [] 0 ⟨a, 0, .instance 0 1⟩
      = .ok ([], [], a) := by
    simp [restoreStep]
  have hs2 : restoreStep [] [] a ⟨b, 0, .instance 0 1⟩
      = .ok ([], [], max a b) := rfl
  have hscan : restoreScanAux [] [] 0
      [⟨a, 0, .instance 0 1⟩, ⟨b, 0, .instance 0 1⟩]
      = .ok ([], [], max a b) := by
    rw [restoreScanAux_cons_ok [] [] 0 _ _ [] [] a hs1]
    rw [restoreScanAux_cons_ok [] [] a _ [] [] [] (max a b) hs2]
    rfl
  unfold restoreModel
  rw [hscan]
  dsimp only
  rw [finishRestore_ok headerEpoch [] [] (max a b) (by intro e he; cases he)]
  rfl

theorem createLogModel_badCapacity (bs : List Nat) (header : SegmentHeader)
    (instanceEpoch : Nat)
    (hbad : header.segmentBytes < segmentHeaderBytes ∨
      bs.length < header.segmentBytes) :
    createLogModel bs header instanceEpoch = .error (.wal .badHeader) := by
  unfold createLogModel
  rw [formatModel_badCapacity bs header hbad]

theorem createLogModel_full (bs : List Nat) (header : SegmentHeader)
    (instanceEpoch : Nat)
    (hmin : segmentHeaderBytes ≤ header.segmentBytes)
    (hlen : header.segmentBytes ≤ bs.length)
    (hfull : header.segmentBytes < 84) :
    createLogModel bs header instanceEpoch = .error (.wal .full) ∧
    formatModel bs header = some
      { bytes := formattedBytes header.segmentBytes bs header
        used := segmentHeaderBytes, nextSeq := 1 } := by
  have hfmt := formatModel_ok_ge bs header hmin hlen
  constructor
  · unfold createLogModel
    rw [hfmt]
    dsimp only
    have hlt : header.segmentBytes < segmentHeaderBytes + 52 := by
      rw [show segmentHeaderBytes = 32 from rfl]
      omega
    have happ := appendCap_instance_full (capacity := header.segmentBytes)
      (st := { bytes := formattedBytes header.segmentBytes bs header
               used := segmentHeaderBytes, nextSeq := 1 })
      (epoch := instanceEpoch) (previous := 0) (next := 1) hlt
    rw [happ]
  · exact hfmt

theorem createLogModel_ok (bs : List Nat) (header : SegmentHeader)
    (instanceEpoch : Nat)
    (hs : header.serviceName < 2 ^ 64)
    (he : header.instanceEpoch < 2 ^ 32)
    (hb : header.segmentBytes < 2 ^ 32)
    (hi : instanceEpoch < 2 ^ 32)
    (hlen : bs.length = header.segmentBytes)
    (hcap84 : 84 ≤ header.segmentBytes) :
    ∃ log,
      createLogModel bs header instanceEpoch = .ok log ∧
      log.capacity = header.segmentBytes ∧
      log.epoch = instanceEpoch ∧
      log.table = [] ∧
      log.acks = [] ∧
      log.recs = [⟨instanceEpoch, 0, .instance 0 1⟩] ∧
      log.st.used = 84 ∧
      log.st.nextSeq = 2 ∧
      log.st.bytes =
        encodeSegmentHeader { header with instanceEpoch := instanceEpoch } ++
          (encodeRecord 1 instanceEpoch 0 (.instance 0 1) ++
            List.replicate (header.segmentBytes - 84) 0) ∧
      parseHeader segmentHeaderCrcOk log.st.bytes =
        .ok { header with instanceEpoch := instanceEpoch } ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk log.st.bytes =
        .ok 2 84 log.st.bytes := by
  have hmin : segmentHeaderBytes ≤ header.segmentBytes := by
    simp only [segmentHeaderBytes] at hcap84 ⊢
    omega
  let st0 : WriterState :=
    { bytes := encodeSegmentHeader header ++
        List.replicate (header.segmentBytes - segmentHeaderBytes) 0,
      used := segmentHeaderBytes, nextSeq := 1 }
  have hfmt0 : formatModel bs header = some st0 := by
    unfold st0
    exact formatModel_ok bs header hmin hlen
  let p : RecPayload := .instance 0 1
  have hcapApp : st0.used + 52 ≤ header.segmentBytes := by
    change segmentHeaderBytes + 52 ≤ header.segmentBytes
    rw [show segmentHeaderBytes = 32 from rfl]
    omega
  have hseqApp : st0.nextSeq < u64Max := by
    unfold u64Max
    change 1 < 2 ^ 64 - 1
    omega
  let st1 : WriterState :=
    { bytes := writeRecord st0.bytes (encodeRecord 1 instanceEpoch 0 p) 32
      used := 84, nextSeq := 2 }
  have happ1 : appendModelCap header.segmentBytes st0 instanceEpoch 0 p
      = .ok 1 st1 := by
    have h := appendCap_instance_ok (capacity := header.segmentBytes)
      (st := st0) (epoch := instanceEpoch) (previous := 0) (next := 1)
      hcapApp hseqApp
    simpa [st0, st1, p, segmentHeaderBytes] using h
  have hsub : header.segmentBytes - segmentHeaderBytes - 52
      = header.segmentBytes - 84 := by
    simp only [segmentHeaderBytes]
    omega
  have hrec : writeRecord
      (List.replicate (header.segmentBytes - segmentHeaderBytes) 0)
      (encodeRecord 1 instanceEpoch 0 p) 0
      = encodeRecord 1 instanceEpoch 0 p ++
        List.replicate (header.segmentBytes - 84) 0 := by
    have hw := writeRecord_encodeMany (epoch := instanceEpoch) (flags := 0)
      (rs := []) (seq0 := 1) (p := p)
      (k := header.segmentBytes - segmentHeaderBytes)
    simp only [encodeMany, totalOf, List.nil_append, List.append_nil,
      p, payloadLen] at hw
    rw [hsub] at hw
    exact hw
  have hbytes1 : st1.bytes =
      encodeSegmentHeader header ++
        (encodeRecord 1 instanceEpoch 0 p ++
          List.replicate (header.segmentBytes - 84) 0) := by
    have hpre := writeRecord_prefix (encodeSegmentHeader header)
      (List.replicate (header.segmentBytes - segmentHeaderBytes) 0)
      (encodeRecord 1 instanceEpoch 0 p) 0
    have hstart : (encodeSegmentHeader header).length + 0
        = segmentHeaderBytes := by
      rw [encodeSegmentHeader_length]
      rfl
    rw [hstart] at hpre
    calc
      st1.bytes = writeRecord st0.bytes
          (encodeRecord 1 instanceEpoch 0 p) 32 := rfl
      _ = writeRecord
            (encodeSegmentHeader header ++
              List.replicate (header.segmentBytes - segmentHeaderBytes) 0)
            (encodeRecord 1 instanceEpoch 0 p) 32 := by
            simp [st0, segmentHeaderBytes]
      _ = encodeSegmentHeader header ++ writeRecord
            (List.replicate (header.segmentBytes - segmentHeaderBytes) 0)
            (encodeRecord 1 instanceEpoch 0 p) 0 := hpre
      _ = encodeSegmentHeader header ++
            (encodeRecord 1 instanceEpoch 0 p ++
              List.replicate (header.segmentBytes - 84) 0) := by
            rw [hrec]
  have hparse1 : parseHeader segmentHeaderCrcOk st1.bytes = .ok header := by
    rw [hbytes1]
    exact parseHeader_encode_prefix header
      (encodeRecord 1 instanceEpoch 0 p ++
        List.replicate (header.segmentBytes - 84) 0)
      hs he hb hmin
  let h' : SegmentHeader := { header with instanceEpoch := instanceEpoch }
  let rest : List Nat := encodeRecord 1 instanceEpoch 0 p ++
    List.replicate (header.segmentBytes - 84) 0
  let bs' : List Nat := encodeSegmentHeader h' ++ rest
  have hdrop : st1.bytes.drop segmentHeaderBytes = rest := by
    rw [hbytes1]
    change List.drop (encodeSegmentHeader header).length
      (encodeSegmentHeader header ++ rest) = rest
    exact List.drop_left
  have hset : setEpochModel st1.bytes instanceEpoch = some (bs', h') := by
    have hset0 := setEpochModel_ok st1.bytes instanceEpoch header hparse1
    have hEq : encodeSegmentHeader h' ++ st1.bytes.drop segmentHeaderBytes = bs' := by
      rw [hdrop]
    rw [hEq] at hset0
    exact hset0
  have hcreate : createLogModel bs header instanceEpoch = .ok
      { capacity := header.segmentBytes
        st := { st1 with bytes := bs' }
        epoch := instanceEpoch
        table := []
        acks := []
        recs := [⟨instanceEpoch, 0, p⟩] } := by
    unfold createLogModel
    rw [hfmt0]
    dsimp only
    rw [show (RecPayload.instance 0 st0.nextSeq) = p by simp [p, st0]]
    rw [happ1]
    dsimp only
    rw [hset]
  have hs' : h'.serviceName < 2 ^ 64 := by simpa [h'] using hs
  have he' : h'.instanceEpoch < 2 ^ 32 := by simpa [h'] using hi
  have hb' : h'.segmentBytes < 2 ^ 32 := by simpa [h'] using hb
  have hmin' : segmentHeaderBytes ≤ h'.segmentBytes := by simpa [h'] using hmin
  have hparseFinal : parseHeader segmentHeaderCrcOk bs' = .ok h' :=
    parseHeader_encode_prefix h' rest hs' he' hb' hmin'
  have hcapOpen : (encodeSegmentHeader h').length +
      (encodeMany instanceEpoch 0 [(1, p)] ++
        List.replicate (header.segmentBytes - 84) 0).length
      = h'.segmentBytes := by
    have hlenH' : (encodeSegmentHeader h').length = 32 := encodeSegmentHeader_length h'
    have hlenMany : (encodeMany instanceEpoch 0 [(1, p)]).length = 52 := by
      rw [length_encodeMany]
      simp [totalOf, payloadLen, p]
    rw [hlenH', List.length_append, hlenMany, List.length_replicate]
    change 32 + (52 + (header.segmentBytes - 84)) = header.segmentBytes
    omega
  have hnextOpen : appendSeq (lastUniv none [(1, p)]) = some 2 := by
    have h := appendSeq_lastUniv_pairFrom_cons 1 p []
      (by
        simp only [List.length_cons, List.length_nil]
        unfold u64Max
        omega)
    simpa [pairFrom] using h
  have hparseOpen : ∀ (seq : Nat) (q : RecPayload) (tail : List Nat),
      (seq, q) ∈ [(1, p)] →
        parseRecord recordCrcOk
          (encodeRecord seq instanceEpoch 0 q ++ tail)
          = .ok (40 + payloadLen q) seq := by
    intro seq q tail hmem
    simp only [List.mem_singleton, Prod.mk.injEq] at hmem
    obtain ⟨hseq, hq⟩ := hmem
    rw [hseq, hq]
    exact parseRecord_encode_valid_append 1 instanceEpoch 0 p tail
      (by omega) (instancePayload_valid 0 1)
      (by
        have hu : u64Max < 2 ^ 64 := by unfold u64Max; omega
        omega)
  have hopen := openSegment_ok_canon h' instanceEpoch 0 [(1, p)]
    (header.segmentBytes - 84) 2 hs' he' hb' hcapOpen hnextOpen
    hparseOpen (by simp)
  have hbytesOpen : (encodeSegmentHeader h' ++
      (encodeMany instanceEpoch 0 [(1, p)] ++
        List.replicate (header.segmentBytes - 84) 0)) = bs' := by
    simp [bs', rest, p, encodeMany]
  have husedOpen : segmentHeaderBytes + totalOf [(1, p)] = 84 := by
    simp [totalOf, payloadLen, p, segmentHeaderBytes]
  have hopen' : openSegmentModel recordCrcOk segmentHeaderCrcOk bs'
      = .ok 2 84 bs' := by
    rw [← hbytesOpen]
    rw [husedOpen] at hopen
    exact hopen
  refine ⟨{ capacity := header.segmentBytes
            st := { st1 with bytes := bs' }
            epoch := instanceEpoch
            table := []
            acks := []
            recs := [⟨instanceEpoch, 0, p⟩] },
    hcreate, rfl, rfl, rfl, rfl, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rfl
  · rfl
  · rfl
  · rfl
  · exact hparseFinal
  · exact hopen'

theorem formatModel_nextSeq_eq (bs : List Nat) (header : SegmentHeader)
    (st : WriterState) (h : formatModel bs header = some st) : st.nextSeq = 1 := by
  unfold formatModel at h
  split at h
  · cases h
  · rename_i _
    injection h with hst
    subst hst
    rfl

theorem createLogModel_restore_previous (bs : List Nat) (header : SegmentHeader)
    (instanceEpoch : Nat) (log : RqLog)
    (h : createLogModel bs header instanceEpoch = .ok log) :
    restoreModel instanceEpoch log.recs = .ok ([], [], instanceEpoch) := by
  unfold createLogModel at h
  split at h
  · cases h
  · rename_i st0 hfmt
    dsimp only at h
    split at h
    · cases h
    · split at h
      · cases h
      · injection h with hlog
        subst hlog
        have hrecs : ([⟨instanceEpoch, 0, RecPayload.instance 0 st0.nextSeq⟩] :
              List RawRec)
            = [⟨instanceEpoch, 0, RecPayload.instance 0 1⟩] := by
          rw [formatModel_nextSeq_eq bs header st0 hfmt]
        rw [hrecs, restoreModel_instance_only instanceEpoch instanceEpoch,
          previousEpochOf_self]

theorem openLogModel_restore_error (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (requestedEpoch : Nat) (e : RqErr)
    (hrest : restoreModel header.instanceEpoch requests = .error e) :
    ∃ log,
      openLogModel header st requests requestedEpoch = .err (.request e) log ∧
      log.capacity = header.segmentBytes ∧
      log.st = st ∧
      log.epoch = 0 ∧
      log.table = [] ∧
      log.acks = [] ∧
      log.recs = requests := by
  refine ⟨{ capacity := header.segmentBytes, st := st, epoch := 0,
            table := [], acks := [], recs := requests },
    ?_, rfl, rfl, rfl, rfl, rfl, rfl⟩
  unfold openLogModel
  rw [hrest]

theorem openLogModel_epoch_overflow (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (requestedEpoch : Nat)
    (table : RqTable) (acks : AckList) (previous : Nat)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous))
    (hmax : u32Max ≤ previous) :
    ∃ log,
      openLogModel header st requests requestedEpoch
        = .err (.wal .badHeader) log ∧
      log.capacity = header.segmentBytes ∧
      log.st = st ∧
      log.epoch = previous ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = requests := by
  have hnone : publishEpochChecked requestedEpoch previous = none :=
    (publishEpochChecked_none_iff requestedEpoch previous).mpr hmax
  refine ⟨{ capacity := header.segmentBytes, st := st, epoch := previous,
            table := table, acks := acks, recs := requests },
    ?_, rfl, rfl, rfl, rfl, rfl, rfl⟩
  unfold openLogModel
  rw [hrest]
  dsimp only
  rw [hnone]

theorem openLogModel_publishes_month (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (requestedEpoch : Nat) (table : RqTable) (acks : AckList)
    (previous published : Nat)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous))
    (hpub : publishEpochChecked requestedEpoch previous = some published) :
    previous < published ∧ requestedEpoch ≤ published ∧ published ≠ previous ∧
      ∀ log, openLogModel header st requests requestedEpoch = .ok log →
        log.epoch = published := by
  refine ⟨publishEpochChecked_some_gt requestedEpoch previous published hpub,
    publishEpochChecked_some_ge_requested requestedEpoch previous published hpub,
    publishEpochChecked_never_reuses requestedEpoch previous published hpub, ?_⟩
  intro log hlog
  unfold openLogModel at hlog
  rw [hrest] at hlog
  dsimp only at hlog
  rw [hpub] at hlog
  dsimp only at hlog
  cases happ : appendModelCap header.segmentBytes st published 0
      (RecPayload.instance previous st.nextSeq) with
  | err e st' =>
      rw [happ] at hlog
      cases hlog
  | ok seq st1 =>
      rw [happ] at hlog
      dsimp only at hlog
      cases hset : setEpochModel st1.bytes published with
      | none =>
          rw [hset] at hlog
          cases hlog
      | some pair =>
          obtain ⟨bs', hdr⟩ := pair
          rw [hset] at hlog
          injection hlog with h
          rw [← h]

theorem openLogModel_success_fields
    (header : SegmentHeader) (st : WriterState) (requests : List RawRec)
    (requestedEpoch : Nat) (table : RqTable) (acks : AckList)
    (previous published seq : Nat)
    (st1 : WriterState) (bs' : List Nat) (h' : SegmentHeader)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous))
    (hpub : publishEpochChecked requestedEpoch previous = some published)
    (happ : appendModelCap header.segmentBytes st published 0
        (.instance previous st.nextSeq) = .ok seq st1)
    (hset : setEpochModel st1.bytes published = some (bs', h')) :
    ∃ log,
      openLogModel header st requests requestedEpoch = .ok log ∧
      log.capacity = header.segmentBytes ∧
      log.epoch = published ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = requests ++ [⟨published, 0, .instance previous st.nextSeq⟩] ∧
      log.st = { st1 with bytes := bs' } ∧
      log.st.bytes = bs' ∧
      log.st.used = st1.used ∧
      log.st.nextSeq = st1.nextSeq := by
  refine ⟨{ capacity := header.segmentBytes
            st := { st1 with bytes := bs' }
            epoch := published
            table := table
            acks := acks
            recs := requests ++ [⟨published, 0, .instance previous st.nextSeq⟩] },
    ?_, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩
  unfold openLogModel
  rw [hrest]
  dsimp only
  rw [hpub]
  dsimp only
  rw [happ]
  dsimp only
  rw [hset]

theorem setEpochModel_some_spec (bs : List Nat) (newEpoch : Nat)
    (bs' : List Nat) (h' : SegmentHeader)
    (h : setEpochModel bs newEpoch = some (bs', h')) :
    ∃ h0, parseHeader segmentHeaderCrcOk bs = .ok h0 ∧
      h' = { h0 with instanceEpoch := newEpoch } ∧
      bs' = encodeSegmentHeader h' ++ bs.drop segmentHeaderBytes := by
  unfold setEpochModel at h
  split at h
  · cases h
  · rename_i h0 hp
    injection h with hpair
    injection hpair with hbs hh
    refine ⟨h0, hp, hh.symm, ?_⟩
    rw [← hh]
    exact hbs.symm

theorem openLogModel_success_header
    (header : SegmentHeader) (st : WriterState) (requests : List RawRec)
    (requestedEpoch : Nat) (table : RqTable) (acks : AckList)
    (previous published seq : Nat)
    (st1 : WriterState) (bs' : List Nat) (h' : SegmentHeader)
    (hs : header.serviceName < 2 ^ 64) (hi : published < 2 ^ 32)
    (hb : header.segmentBytes < 2 ^ 32)
    (hmin : segmentHeaderBytes ≤ header.segmentBytes)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous))
    (hpub : publishEpochChecked requestedEpoch previous = some published)
    (happ : appendModelCap header.segmentBytes st published 0
        (.instance previous st.nextSeq) = .ok seq st1)
    (hparse : parseHeader segmentHeaderCrcOk st1.bytes = .ok header)
    (hset : setEpochModel st1.bytes published = some (bs', h')) :
    ∃ log,
      openLogModel header st requests requestedEpoch = .ok log ∧
      h' = { header with instanceEpoch := published } ∧
      parseHeader segmentHeaderCrcOk log.st.bytes =
        .ok { header with instanceEpoch := published } := by
  obtain ⟨log, hopen, _, _, _, _, _, hst, hbytes, _, _⟩ :=
    openLogModel_success_fields header st requests requestedEpoch table acks
      previous published seq st1 bs' h' hrest hpub happ hset
  have hEqH : h' = { header with instanceEpoch := published } := by
    have hset' := setEpochModel_ok st1.bytes published header hparse
    rw [hset'] at hset
    have hpair := Option.some.inj hset
    exact (congrArg Prod.snd hpair).symm
  obtain ⟨_, _, _, hbs0⟩ := setEpochModel_some_spec st1.bytes published bs' h' hset
  have hparseHeader : parseHeader segmentHeaderCrcOk bs' =
      .ok { header with instanceEpoch := published } := by
    rw [hbs0, hEqH]
    exact parseHeader_encode_prefix { header with instanceEpoch := published }
      (st1.bytes.drop segmentHeaderBytes) hs hi hb hmin
  refine ⟨log, hopen, hEqH, ?_⟩
  rw [hbytes]
  exact hparseHeader

theorem openLogModel_full_preserves
    (header : SegmentHeader) (st : WriterState) (requests : List RawRec)
    (requestedEpoch : Nat) (table : RqTable) (acks : AckList)
    (previous published : Nat)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous))
    (hpub : publishEpochChecked requestedEpoch previous = some published)
    (hfold : header.segmentBytes < st.used + 52) :
    ∃ log,
      openLogModel header st requests requestedEpoch = .err (.wal .full) log ∧
      log.capacity = header.segmentBytes ∧
      log.st = st ∧
      log.st.bytes = st.bytes ∧
      log.st.used = st.used ∧
      log.st.nextSeq = st.nextSeq ∧
      log.epoch = previous ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = requests := by
  have happ : appendModelCap header.segmentBytes st published 0
      (.instance previous st.nextSeq) = .err .full st :=
    appendCap_instance_full (capacity := header.segmentBytes) (st := st)
      (epoch := published) (previous := previous) (next := st.nextSeq) hfold
  refine ⟨{ capacity := header.segmentBytes, st := st, epoch := previous,
            table := table, acks := acks, recs := requests },
    ?_, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩
  unfold openLogModel
  rw [hrest]
  dsimp only
  rw [hpub]
  dsimp only
  rw [happ]

theorem openLogModel_seqExhausted
    (header : SegmentHeader) (st : WriterState) (requests : List RawRec)
    (requestedEpoch : Nat) (table : RqTable) (acks : AckList)
    (previous published : Nat)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous))
    (hpub : publishEpochChecked requestedEpoch previous = some published)
    (hcap : st.used + 52 ≤ header.segmentBytes)
    (hseq : ¬ st.nextSeq < u64Max)
    (hlen : st.used ≤ st.bytes.length)
    (hused32 : segmentHeaderBytes ≤ st.used) :
    ∃ log,
      openLogModel header st requests requestedEpoch
        = .err (.wal .badHeader) log ∧
      log.capacity = header.segmentBytes ∧
      log.st.used = st.used + 52 ∧
      log.st.nextSeq = st.nextSeq ∧
      log.st.bytes = writeRecord st.bytes
        (encodeRecord st.nextSeq published 0
          (.instance previous st.nextSeq)) st.used ∧
      log.epoch = previous ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = requests ∧
      log.st.bytes.take segmentHeaderBytes =
        st.bytes.take segmentHeaderBytes := by
  let st' : WriterState :=
    { bytes := writeRecord st.bytes
        (encodeRecord st.nextSeq published 0
          (.instance previous st.nextSeq)) st.used
      used := st.used + 52
      nextSeq := st.nextSeq }
  have happ : appendModelCap header.segmentBytes st published 0
      (.instance previous st.nextSeq) = .err .badHeader st' :=
    appendCap_instance_seqExhausted (capacity := header.segmentBytes) (st := st)
      (epoch := published) (previous := previous) (next := st.nextSeq)
      hcap hseq
  refine ⟨{ capacity := header.segmentBytes, st := st', epoch := previous,
            table := table, acks := acks, recs := requests },
    ?_, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, ?_⟩
  · unfold openLogModel
    rw [hrest]
    dsimp only
    rw [hpub]
    dsimp only
    rw [happ]
  · have htake := writeRecord_take st.bytes
      (encodeRecord st.nextSeq published 0
        (.instance previous st.nextSeq)) st.used hlen
    have h32 := congrArg (List.take segmentHeaderBytes) htake
    rw [List.take_take, List.take_take] at h32
    simp only [Nat.min_eq_left hused32] at h32
    simpa [st'] using h32

theorem openLogModel_previous_uses_instance_max :
    ∃ log1 log2,
      openLogModel { serviceName := 1, instanceEpoch := 7, segmentBytes := 40 }
        { bytes := List.replicate 40 0, used := 32, nextSeq := 1 }
        [⟨3, 0, .instance 0 1⟩, ⟨5, 0, .instance 0 1⟩] 1
        = .err (.wal .full) log1 ∧
      log1.epoch = 5 ∧
      openLogModel { serviceName := 1, instanceEpoch := 7, segmentBytes := 40 }
        { bytes := List.replicate 40 0, used := 32, nextSeq := 1 }
        [] 1 = .err (.wal .full) log2 ∧
      log2.epoch = 7 := by
  let hd : SegmentHeader :=
    { serviceName := 1, instanceEpoch := 7, segmentBytes := 40 }
  let st : WriterState :=
    { bytes := List.replicate 40 0, used := 32, nextSeq := 1 }
  let recsMulti : List RawRec :=
    [⟨3, 0, .instance 0 1⟩, ⟨5, 0, .instance 0 1⟩]
  change ∃ log1 log2,
    openLogModel hd st recsMulti 1 = .err (.wal .full) log1 ∧
    log1.epoch = 5 ∧
    openLogModel hd st [] 1 = .err (.wal .full) log2 ∧
    log2.epoch = 7
  have hrestMulti : restoreModel hd.instanceEpoch recsMulti =
      .ok (([], [], 5) : RqTable × AckList × Nat) := by
    have h := restoreModel_two_instances 7 3 5
    have hm : max 3 5 = 5 := by decide
    rw [hm] at h
    simpa [hd, recsMulti, previousEpochOf] using h
  have hrestNil : restoreModel hd.instanceEpoch [] =
      .ok (([], [], 7) : RqTable × AckList × Nat) := by
    simpa [hd] using restoreModel_nil 7
  have hpubMulti : publishEpochChecked 1 5 = some 6 := by
    rw [publishEpochChecked_eq 1 5 (by unfold u32Max; omega)]
    rfl
  have hpubNil : publishEpochChecked 1 7 = some 8 := by
    rw [publishEpochChecked_eq 1 7 (by unfold u32Max; omega)]
    rfl
  have hfold : hd.segmentBytes < st.used + 52 := by
    simp [hd, st]
  obtain ⟨log1, hopen1, _, _, _, _, _, hep1, _, _, _⟩ :=
    openLogModel_full_preserves hd st recsMulti 1 [] [] 5 6
      hrestMulti hpubMulti hfold
  obtain ⟨log2, hopen2, _, _, _, _, _, hep2, _, _, _⟩ :=
    openLogModel_full_preserves hd st [] 1 [] [] 7 8
      hrestNil hpubNil hfold
  exact ⟨log1, log2, hopen1, hep1, hopen2, hep2⟩

theorem attachLogModel_ok (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (table : RqTable) (acks : AckList)
    (previous : Nat)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous)) :
    ∃ log,
      attachLogModel header st requests = .ok log ∧
      log.capacity = header.segmentBytes ∧
      log.st = st ∧
      log.epoch = previous ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = requests := by
  refine ⟨{ capacity := header.segmentBytes, st := st, epoch := previous,
            table := table, acks := acks, recs := requests },
    ?_, rfl, rfl, rfl, rfl, rfl, rfl⟩
  unfold attachLogModel
  rw [hrest]

theorem attachLogModel_no_publish (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (table : RqTable) (acks : AckList)
    (previous : Nat)
    (hrest : restoreModel header.instanceEpoch requests = .ok (table, acks, previous)) :
    ∃ log,
      attachLogModel header st requests = .ok log ∧
      log.st.bytes = st.bytes ∧
      log.st.used = st.used ∧
      log.st.nextSeq = st.nextSeq ∧
      log.recs = requests ∧
      log.epoch = previous := by
  obtain ⟨log, hatt, _, hst, hep, _, _, hrecs⟩ :=
    attachLogModel_ok header st requests table acks previous hrest
  refine ⟨log, hatt, ?_, ?_, ?_, hrecs, hep⟩
  · rw [hst]
  · rw [hst]
  · rw [hst]

theorem attachLogModel_error (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (e : RqErr)
    (hrest : restoreModel header.instanceEpoch requests = .error e) :
    attachLogModel header st requests = .error e := by
  unfold attachLogModel
  rw [hrest]

theorem attachLogModel_previous_uses_instance_max :
    (∃ log1,
      attachLogModel { serviceName := 1, instanceEpoch := 7, segmentBytes := 40 }
        { bytes := List.replicate 40 0, used := 32, nextSeq := 1 }
        [⟨3, 0, .instance 0 1⟩, ⟨5, 0, .instance 0 1⟩] = .ok log1 ∧
      log1.epoch = 5) ∧
    (∃ log2,
      attachLogModel { serviceName := 1, instanceEpoch := 7, segmentBytes := 40 }
        { bytes := List.replicate 40 0, used := 32, nextSeq := 1 } []
        = .ok log2 ∧
      log2.epoch = 7) := by
  constructor
  · have hrestMulti : restoreModel 7
        ([⟨3, 0, .instance 0 1⟩, ⟨5, 0, .instance 0 1⟩] : List RawRec)
        = .ok (([], [], 5) : RqTable × AckList × Nat) := by
      have h := restoreModel_two_instances 7 3 5
      have hm : max 3 5 = 5 := by decide
      rw [hm] at h
      simpa [previousEpochOf] using h
    obtain ⟨log1, hatt1, _, _, hep1, _, _, _⟩ :=
      attachLogModel_ok { serviceName := 1, instanceEpoch := 7, segmentBytes := 40 }
        { bytes := List.replicate 40 0, used := 32, nextSeq := 1 }
        [⟨3, 0, .instance 0 1⟩, ⟨5, 0, .instance 0 1⟩] [] [] 5 hrestMulti
    exact ⟨log1, hatt1, hep1⟩
  · have hrestNil : restoreModel 7 ([] : List RawRec)
        = .ok (([], [], 7) : RqTable × AckList × Nat) :=
      restoreModel_nil 7
    obtain ⟨log2, hatt2, _, _, hep2, _, _, _⟩ :=
      attachLogModel_ok { serviceName := 1, instanceEpoch := 7, segmentBytes := 40 }
        { bytes := List.replicate 40 0, used := 32, nextSeq := 1 } [] [] [] 7 hrestNil
    exact ⟨log2, hatt2, hep2⟩

theorem formatModel_some_eq (bs : List Nat) (header : SegmentHeader)
    (st : WriterState) (h : formatModel bs header = some st) :
    st = { bytes := formattedBytes header.segmentBytes bs header
           used := segmentHeaderBytes
           nextSeq := 1 } := by
  unfold formatModel at h
  split at h
  · cases h
  · exact (Option.some.inj h).symm

theorem restoreModel_instance_payload (headerEpoch epoch prev next : Nat) :
    restoreModel headerEpoch [⟨epoch, 0, .instance prev next⟩]
      = .ok ([], [], previousEpochOf headerEpoch epoch) := by
  simp [restoreModel, restoreScanAux, restoreStep, finishRestore, retireAux,
    previousEpochOf]

theorem openLogModel_reopen_next (bs : List Nat) (header : SegmentHeader)
    (requestedEpoch published : Nat)
    (hs : header.serviceName < 2 ^ 64)
    (he : header.instanceEpoch < 2 ^ 32)
    (hb : header.segmentBytes < 2 ^ 32)
    (hreq : requestedEpoch ≤ u32Max)
    (hmin : segmentHeaderBytes ≤ header.segmentBytes)
    (hlen : bs.length = header.segmentBytes)
    (hcap84 : 84 ≤ header.segmentBytes)
    (hpub : publishEpochChecked requestedEpoch header.instanceEpoch = some published) :
    ∃ st0 log,
      formatModel bs header = some st0 ∧
      openLogModel header st0 [] requestedEpoch = .ok log ∧
      log.epoch = published ∧
      log.st.used = 84 ∧
      log.st.nextSeq = 2 ∧
      openSegmentModel recordCrcOk segmentHeaderCrcOk log.st.bytes
        = .ok 2 84 log.st.bytes ∧
      parseHeader segmentHeaderCrcOk log.st.bytes
        = .ok { header with instanceEpoch := published } ∧
      restoreModel published log.recs = .ok ([], [], published) := by
  let p : RecPayload := .instance header.instanceEpoch 1
  have heLe : header.instanceEpoch ≤ u32Max := by
    unfold u32Max
    omega
  have hp32 : published < 2 ^ 32 := by
    have hbnd := publishEpochChecked_bounded requestedEpoch header.instanceEpoch
      published hreq heLe hpub
    unfold u32Max at hbnd
    omega
  have hpne : published ≠ 0 := by
    have hgt := publishEpochChecked_some_gt requestedEpoch header.instanceEpoch
      published hpub
    omega
  have hflags : (0 : Nat) ≤ 1 := by omega
  have hk : sumPayloads [p] ≤ header.segmentBytes - segmentHeaderBytes := by
    simp [sumPayloads, payloadLen, p, segmentHeaderBytes]
    omega
  have hvalidPs : ∀ q ∈ [p], payloadValid q := by
    intro q hq
    simp only [List.mem_singleton] at hq
    subst hq
    exact instancePayload_valid header.instanceEpoch 1
  have hnext64 : 1 + [p].length ≤ u64Max := by
    simp only [List.length_singleton]
    unfold u64Max
    omega
  obtain ⟨st0, st', bs', h', hfmt, hall, hset, hhdr, hopenSeg⟩ :=
    format_appendCap_setEpoch_reopen_cons_next bs header published 0 published p []
      hs he hb hp32 hmin (by omega) hflags hk hvalidPs hnext64
  have hst0eq := formatModel_some_eq bs header st0 hfmt
  have hst0next : st0.nextSeq = 1 := formatModel_nextSeq_eq bs header st0 hfmt
  have hst0used : st0.used = segmentHeaderBytes := by
    rw [hst0eq]
  have hst0bytes : st0.bytes = encodeSegmentHeader header ++
      List.replicate (header.segmentBytes - segmentHeaderBytes) 0 := by
    rw [hst0eq]
    exact formattedBytes_eq bs header hlen
  have hcapSt0 : st0.used + 52 ≤ header.segmentBytes := by
    rw [hst0used]
    simp only [segmentHeaderBytes] at hcap84 ⊢
    omega
  have hseqSt0 : st0.nextSeq < u64Max := by
    rw [hst0next]
    unfold u64Max
    omega
  -- compute st' from appendAllCap_state over the single instance record
  have hbytesState : st0.bytes =
      ((encodeSegmentHeader header ++ encodeMany published 0
          ([] : List (Nat × RecPayload))) ++
        List.replicate (header.segmentBytes - segmentHeaderBytes) 0) ++ [] := by
    simp [hst0bytes, encodeMany]
  have husedState : st0.used =
      (encodeSegmentHeader header).length + totalOf [] := by
    rw [hst0used, encodeSegmentHeader_length]
    simp [totalOf, segmentHeaderBytes]
  have hcapState : header.segmentBytes =
      (encodeSegmentHeader header).length + totalOf []
        + (header.segmentBytes - segmentHeaderBytes) := by
    rw [encodeSegmentHeader_length]
    simp only [totalOf, segmentHeaderBytes]
    omega
  have hplmax : ∀ q ∈ [p], ¬ maxPayloadBytes < payloadLen q := by
    intro q hq
    simp only [List.mem_singleton] at hq
    subst hq
    simp [payloadLen, maxPayloadBytes, p]
  have hpayload : ∀ q ∈ [p], payloadError 0 q = none := by
    intro q hq
    simp only [List.mem_singleton] at hq
    subst hq
    exact payloadError_instance_zero header.instanceEpoch 1
  have hnext64State : st0.nextSeq + [p].length ≤ u64Max := by
    rw [hst0next]
    simp only [List.length_singleton]
    unfold u64Max
    omega
  obtain ⟨st'', hall'', _, hu'', hn''⟩ :=
    appendAllCap_state (capacity := header.segmentBytes)
      (pre := encodeSegmentHeader header) (suf := []) (epoch := published)
      (flags := 0) (rs := []) (ps := [p])
      (k := header.segmentBytes - segmentHeaderBytes) (st := st0)
      hbytesState husedState hcapState hk hplmax hpayload hnext64State
  have hst'eq : st' = st'' := by
    rw [hall''] at hall
    injection hall with h
    exact h.symm
  have hst'used : st'.used = 84 := by
    rw [hst'eq, hu'']
    simp [hst0next, encodeSegmentHeader_length, totalOf, pairFrom,
      payloadLen, p]
  have hst'next : st'.nextSeq = 2 := by
    rw [hst'eq, hn'']
    rw [hst0next]
    simp
  -- single-step append equation for openLogModel unfolding
  have hstep : ∃ seq, appendModelCap header.segmentBytes st0 published 0 p
      = .ok seq st' := by
    cases hm : appendModelCap header.segmentBytes st0 published 0 p with
    | err e stx =>
        have hnone : appendAllCap header.segmentBytes st0 published 0 [p] = none := by
          simp [appendAllCap, hm]
        rw [hnone] at hall
        cases hall
    | ok seq stx =>
        have hsome : appendAllCap header.segmentBytes st0 published 0 [p]
            = some stx := by
          simp [appendAllCap, hm]
        rw [hsome] at hall
        injection hall with hst
        rw [← hst]
        exact ⟨seq, rfl⟩
  have hopenLog : openLogModel header st0 [] requestedEpoch = .ok
      { capacity := header.segmentBytes
        st := { st' with bytes := bs' }
        epoch := published
        table := []
        acks := []
        recs := [⟨published, 0, p⟩] } := by
    unfold openLogModel
    rw [restoreModel_nil header.instanceEpoch]
    dsimp only
    rw [hpub]
    dsimp only
    have hpEq : RecPayload.instance header.instanceEpoch st0.nextSeq = p := by
      rw [hst0next]
    rw [hpEq]
    obtain ⟨seq, hm⟩ := hstep
    rw [hm]
    dsimp only
    rw [hset]
    simp [List.nil_append]
  -- derive final fields
  have hbs0 : bs' = encodeSegmentHeader h' ++ st'.bytes.drop segmentHeaderBytes := by
    obtain ⟨_, _, _, hbs0⟩ := setEpochModel_some_spec st'.bytes published bs' h' hset
    exact hbs0
  have hparseFinal : parseHeader segmentHeaderCrcOk bs' =
      .ok { header with instanceEpoch := published } := by
    rw [hbs0, hhdr]
    have hs' : ({ header with instanceEpoch := published } : SegmentHeader).serviceName
        < 2 ^ 64 := by simpa using hs
    have he' : ({ header with instanceEpoch := published } : SegmentHeader).instanceEpoch
        < 2 ^ 32 := by simpa using hp32
    have hb' : ({ header with instanceEpoch := published } : SegmentHeader).segmentBytes
        < 2 ^ 32 := by simpa using hb
    exact parseHeader_encode_prefix { header with instanceEpoch := published }
      (st'.bytes.drop segmentHeaderBytes) hs' he' hb' (by simpa using hmin)
  have husedSeg : segmentHeaderBytes + totalOf (pairFrom 1 [p]) = 84 := by
    simp [pairFrom, totalOf, payloadLen, p, segmentHeaderBytes]
  have hopenSeg84 : openSegmentModel recordCrcOk segmentHeaderCrcOk bs'
      = .ok 2 84 bs' := by
    rw [husedSeg] at hopenSeg
    exact hopenSeg
  have hrestNew : restoreModel published [⟨published, 0, p⟩]
      = .ok ([], [], published) := by
    rw [restoreModel_instance_payload published published header.instanceEpoch 1,
      previousEpochOf_self]
  refine ⟨st0,
    { capacity := header.segmentBytes
      st := { st' with bytes := bs' }
      epoch := published
      table := []
      acks := []
      recs := [⟨published, 0, p⟩] },
    hfmt, hopenLog, rfl, ?_, ?_, ?_, ?_, ?_⟩
  · change st'.used = 84
    exact hst'used
  · change st'.nextSeq = 2
    exact hst'next
  · change openSegmentModel recordCrcOk segmentHeaderCrcOk bs'
        = .ok 2 84 bs'
    exact hopenSeg84
  · change parseHeader segmentHeaderCrcOk bs'
        = .ok { header with instanceEpoch := published }
    exact hparseFinal
  · exact hrestNew


/-! ### Wave 40: RequestLog acknowledge lifecycle, watermark and reopen

    Models `prima-runtime/src/recovery/requests.rs`'s `acknowledge`,
    `acknowledged` and `watermark` over the live `RqLog`.  `acknowledge`
    validates the cookie, monotonic watermark, unsettled entries below the
    new watermark and acknowledgment slot budget before appending a real
    `Ack` record.  An append failure leaves the request table, acknowledgment
    table and accepted record list intact while retaining the writer state
    returned by `appendModelCap`.  Success persists the `Ack` record into
    `recs`, updates the acknowledgment watermark and removes exactly the
    settled rows of the same cookie below the new watermark. -/

def belowSeq (e : RqEntry) (cookie nextSeq : Nat) : Bool :=
  decide (e.id.cookie = cookie ∧ e.id.seq < nextSeq)

def removeBelowAux : RqTable → Nat → Nat → RqTable
  | [], _, _ => []
  | e :: rest, cookie, nextSeq =>
      if belowSeq e cookie nextSeq then
        removeBelowAux rest cookie nextSeq
      else
        e :: removeBelowAux rest cookie nextSeq

def removeBelow (t : RqTable) (cookie nextSeq : Nat) : RqTable :=
  removeBelowAux t cookie nextSeq

def unresolvedBelow (e : RqEntry) (cookie nextSeq : Nat) : Bool :=
  decide (e.id.cookie = cookie ∧ e.id.seq < nextSeq ∧
    settledState e.state = false)

def hasUnresolvedBelow : RqTable → Nat → Nat → Bool
  | [], _, _ => false
  | e :: rest, cookie, nextSeq =>
      if unresolvedBelow e cookie nextSeq then true
      else hasUnresolvedBelow rest cookie nextSeq

def rqMaxSeq : RqTable → Nat → Nat
  | [], _ => 0
  | e :: rest, cookie =>
      if e.id.cookie = cookie then max e.id.seq (rqMaxSeq rest cookie)
      else rqMaxSeq rest cookie

def rqWatermark (log : RqLog) (cookie : Nat) : Nat :=
  max (satNext (rqMaxSeq log.table cookie)) (acknowledgedNext log.acks cookie)

def finishAcknowledge (log : RqLog) (cookie nextSeq : Nat) (acks' : AckList) :
    LiveOut Nat :=
  let p : RecPayload := .ack cookie nextSeq
  let tbl := removeBelowAux log.table cookie nextSeq
  match appendModelCap log.capacity log.st log.epoch 0 p with
  | .ok _ st' =>
      .ok (log.table.length - tbl.length)
        { log with
          st := st'
          table := tbl
          acks := acks'
          recs := log.recs ++ [⟨log.epoch, 0, p⟩] }
  | .err e st' => .err (.wal e) { log with st := st' }

def logAcknowledge (log : RqLog) (cookie nextSeq : Nat) : LiveOut Nat :=
  if cookie = 0 then
    .err (.request .badState) log
  else
    let current := acknowledgedNext log.acks cookie
    if nextSeq < current then
      .err (.request .conflict) log
    else if nextSeq = current then
      .ok 0 log
    else if hasUnresolvedBelow log.table cookie nextSeq then
      .err (.request .badState) log
    else
      match findAck log.acks cookie with
      | some _ => finishAcknowledge log cookie nextSeq (setAck log.acks cookie nextSeq)
      | none =>
          if log.acks.length < maxAcknowledgedClients then
            finishAcknowledge log cookie nextSeq (log.acks ++ [(cookie, nextSeq)])
          else
            .err (.request .tableFull) log

theorem belowSeq_true_iff (e : RqEntry) (cookie nextSeq : Nat) :
    belowSeq e cookie nextSeq = true ↔
      e.id.cookie = cookie ∧ e.id.seq < nextSeq := by
  unfold belowSeq
  simp [decide_eq_true_eq]

theorem belowSeq_false_iff (e : RqEntry) (cookie nextSeq : Nat) :
    belowSeq e cookie nextSeq = false ↔
      ¬ (e.id.cookie = cookie ∧ e.id.seq < nextSeq) := by
  unfold belowSeq
  constructor
  · intro hd hc
    have ht : decide (e.id.cookie = cookie ∧ e.id.seq < nextSeq) = true :=
      decide_eq_true hc
    rw [hd] at ht
    cases ht
  · intro hnc
    exact decide_eq_false hnc

theorem setAck_length (acks : AckList) (cookie v : Nat) :
    (setAck acks cookie v).length = acks.length := by
  induction acks with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨c, n⟩ := pair
      unfold setAck
      by_cases hc : c = cookie
      · simp [hc]
      · simp [hc, ih]

theorem findAck_setAck_other (acks : AckList) (cookie other v : Nat)
    (hne : other ≠ cookie) :
    findAck (setAck acks cookie v) other = findAck acks other := by
  induction acks with
  | nil => rfl
  | cons pair rest ih =>
      obtain ⟨c, n⟩ := pair
      by_cases hc : c = cookie
      · subst hc
        have hco : c ≠ other := fun h => hne h.symm
        simp [setAck, findAck, hco]
      · simp only [setAck, hc, ite_false]
        by_cases hco : c = other
        · simp [findAck, hco]
        · simp [findAck, hco, ih]

theorem removeBelowAux_mem_iff (t : RqTable) (cookie nextSeq : Nat) (e : RqEntry) :
    e ∈ removeBelowAux t cookie nextSeq ↔
      e ∈ t ∧ ¬ (e.id.cookie = cookie ∧ e.id.seq < nextSeq) := by
  induction t with
  | nil => simp [removeBelowAux]
  | cons x rest ih =>
      by_cases hx : x.id.cookie = cookie ∧ x.id.seq < nextSeq
      · have hb : belowSeq x cookie nextSeq = true :=
          (belowSeq_true_iff x cookie nextSeq).mpr hx
        simp only [removeBelowAux, hb, ite_true]
        constructor
        · intro hm
          obtain ⟨hm', hnc⟩ := ih.mp hm
          exact ⟨List.mem_cons_of_mem x hm', hnc⟩
        · intro h
          obtain ⟨hm, hnc⟩ := h
          rcases List.mem_cons.mp hm with rfl | hm'
          · exact absurd hx hnc
          · exact ih.mpr ⟨hm', hnc⟩
      · have hb : belowSeq x cookie nextSeq = false :=
          (belowSeq_false_iff x cookie nextSeq).mpr hx
        simp only [removeBelowAux, hb, Bool.false_eq_true, ite_false]
        constructor
        · intro hm
          rcases List.mem_cons.mp hm with rfl | hm'
          · exact ⟨by simp, hx⟩
          · obtain ⟨hrest, hnc⟩ := ih.mp hm'
            exact ⟨List.mem_cons_of_mem x hrest, hnc⟩
        · intro h
          obtain ⟨hm, hnc⟩ := h
          rcases List.mem_cons.mp hm with rfl | hm'
          · exact List.mem_cons_self
          · exact List.mem_cons_of_mem x (ih.mpr ⟨hm', hnc⟩)

theorem removeBelowAux_length_le (t : RqTable) (cookie nextSeq : Nat) :
    (removeBelowAux t cookie nextSeq).length ≤ t.length := by
  induction t with
  | nil => simp [removeBelowAux]
  | cons x rest ih =>
      by_cases hx : belowSeq x cookie nextSeq = true
      · simp [removeBelowAux, hx, List.length_cons]
        omega
      · have hxf : belowSeq x cookie nextSeq = false := by
          cases hb : belowSeq x cookie nextSeq <;> simp_all
        simp [removeBelowAux, hxf, List.length_cons]
        omega

theorem removeBelowAux_findRq_removed (t : RqTable) (cookie nextSeq : Nat)
    (id : ReqId) (hcid : id.cookie = cookie) (hseq : id.seq < nextSeq) :
    findRq (removeBelowAux t cookie nextSeq) id = none := by
  induction t with
  | nil => rfl
  | cons x rest ih =>
      by_cases hbx : belowSeq x cookie nextSeq = true
      · simp only [removeBelowAux, hbx, ite_true]
        exact ih
      · have hbx' : belowSeq x cookie nextSeq = false := by
          cases hb : belowSeq x cookie nextSeq <;> simp_all
        have hxnc : ¬ (x.id.cookie = cookie ∧ x.id.seq < nextSeq) :=
          (belowSeq_false_iff x cookie nextSeq).mp hbx'
        have hne : x.id ≠ id := by
          intro h
          apply hxnc
          rw [h]
          exact ⟨hcid, hseq⟩
        simp [removeBelowAux, hbx, findRq, hne, ih]

theorem removeBelowAux_findRq_kept (t : RqTable) (cookie nextSeq : Nat)
    (id : ReqId) (hkeep : ¬ (id.cookie = cookie ∧ id.seq < nextSeq)) :
    findRq (removeBelowAux t cookie nextSeq) id = findRq t id := by
  induction t with
  | nil => rfl
  | cons x rest ih =>
      by_cases hbx : belowSeq x cookie nextSeq = true
      · have hx : x.id.cookie = cookie ∧ x.id.seq < nextSeq :=
          (belowSeq_true_iff x cookie nextSeq).mp hbx
        have hne : x.id ≠ id := by
          intro h
          apply hkeep
          rw [← h]
          exact hx
        simp [removeBelowAux, hbx, findRq, hne, ih]
      · have hbx' : belowSeq x cookie nextSeq = false := by
          cases hb : belowSeq x cookie nextSeq <;> simp_all
        by_cases heq : x.id = id
        · simp [removeBelowAux, hbx, findRq, heq]
        · simp [removeBelowAux, hbx, findRq, heq, ih]

theorem recordRqAck_ok_findAck (acks : AckList) (cookie nextSeq : Nat)
    (acks' : AckList)
    (h : recordRqAck acks cookie nextSeq = .ok acks') :
    findAck acks' cookie = some nextSeq := by
  by_cases hz : cookie = 0 ∨ nextSeq = 0
  · simp [recordRqAck, hz] at h
  · cases hf : findAck acks cookie with
    | some cur =>
        by_cases hlt : nextSeq < cur
        · simp [recordRqAck, hz, hf, hlt] at h
        · have hopen := recordRqAck_same_ok acks cookie nextSeq cur hz hf hlt
          rw [hopen] at h
          cases h
          exact findAck_setAck_same acks cookie cur nextSeq hf
    | none =>
        by_cases hlen : acks.length < maxAcknowledgedClients
        · have hopen := recordRqAck_new_ok acks cookie nextSeq hz hf hlen
          rw [hopen] at h
          cases h
          exact findAck_append_new acks cookie nextSeq hf
        · simp [recordRqAck, hz, hf, hlen] at h

theorem logAcknowledge_zero_cookie (log : RqLog) (nextSeq : Nat) :
    logAcknowledge log 0 nextSeq = .err (.request .badState) log := by
  simp [logAcknowledge]

theorem logAcknowledge_regression (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hlt : nextSeq < acknowledgedNext log.acks cookie) :
    logAcknowledge log cookie nextSeq = .err (.request .conflict) log := by
  simp [logAcknowledge, hne, hlt]

theorem logAcknowledge_noop_equal (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (heq : nextSeq = acknowledgedNext log.acks cookie) :
    logAcknowledge log cookie nextSeq = .ok 0 log := by
  simp [logAcknowledge, hne, heq]

theorem logAcknowledge_unresolved_below (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = true) :
    logAcknowledge log cookie nextSeq = .err (.request .badState) log := by
  have hnot : ¬ nextSeq < acknowledgedNext log.acks cookie := by omega
  have hneq : ¬ nextSeq = acknowledgedNext log.acks cookie := by omega
  simp [logAcknowledge, hne, hnot, hneq, huns]

theorem logAcknowledge_unresolved_admitted_example :
    let log : RqLog :=
      { capacity := 128, st := { bytes := [], used := 32, nextSeq := 1 },
        epoch := 2,
        table := [newAdmitEntry (mkReqId 9 1) 7 11],
        acks := [], recs := [] }
    logAcknowledge log 9 2 = .err (.request .badState) log := by
  decide

theorem logAcknowledge_unresolved_effectPending_example :
    let log : RqLog :=
      { capacity := 128, st := { bytes := [], used := 32, nextSeq := 1 },
        epoch := 2,
        table := [{ newAdmitEntry (mkReqId 9 1) 7 11 with
                    state := .effectPending }],
        acks := [], recs := [] }
    logAcknowledge log 9 2 = .err (.request .badState) log := by
  decide

theorem logAcknowledge_tableFull (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hfind : findAck log.acks cookie = none)
    (hfull : ¬ log.acks.length < maxAcknowledgedClients) :
    logAcknowledge log cookie nextSeq = .err (.request .tableFull) log := by
  have hnot : ¬ nextSeq < acknowledgedNext log.acks cookie := by omega
  have hneq : ¬ nextSeq = acknowledgedNext log.acks cookie := by omega
  simp [logAcknowledge, hne, hnot, hneq, huns, hfind, hfull]

theorem logAcknowledge_append_err_preserves (log : RqLog) (cookie nextSeq : Nat)
    (err : AppendError) (st' : WriterState)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hslot : findAck log.acks cookie ≠ none ∨
      log.acks.length < maxAcknowledgedClients)
    (happ : appendModelCap log.capacity log.st log.epoch 0
      (.ack cookie nextSeq) = .err err st') :
    logAcknowledge log cookie nextSeq = .err (.wal err) { log with st := st' } ∧
    ({ log with st := st' } : RqLog).table = log.table ∧
    ({ log with st := st' } : RqLog).acks = log.acks ∧
    ({ log with st := st' } : RqLog).recs = log.recs ∧
    ({ log with st := st' } : RqLog).capacity = log.capacity ∧
    ({ log with st := st' } : RqLog).epoch = log.epoch := by
  have hnot : ¬ nextSeq < acknowledgedNext log.acks cookie := by omega
  have hneq : ¬ nextSeq = acknowledgedNext log.acks cookie := by omega
  cases hfind : findAck log.acks cookie with
  | some cur =>
      have hlog : logAcknowledge log cookie nextSeq
          = .err (.wal err) { log with st := st' } := by
        simp [logAcknowledge, hne, hnot, hneq, huns, hfind,
          finishAcknowledge, happ]
      exact ⟨hlog, rfl, rfl, rfl, rfl, rfl⟩
  | none =>
      have hlen : log.acks.length < maxAcknowledgedClients := by
        rcases hslot with h | h
        · exact absurd hfind h
        · exact h
      have hlog : logAcknowledge log cookie nextSeq
          = .err (.wal err) { log with st := st' } := by
        simp [logAcknowledge, hne, hnot, hneq, huns, hfind, hlen,
          finishAcknowledge, happ]
      exact ⟨hlog, rfl, rfl, rfl, rfl, rfl⟩

theorem logAcknowledge_append_full_preserves (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hslot : findAck log.acks cookie ≠ none ∨
      log.acks.length < maxAcknowledgedClients)
    (hcap : log.capacity < log.st.used + 48) :
    logAcknowledge log cookie nextSeq = .err (.wal .full) log := by
  have hmax : ¬ maxPayloadBytes < payloadLen (.ack cookie nextSeq) := by
    simp [payloadLen, maxPayloadBytes]
  have hcap' : log.capacity <
      log.st.used + (40 + payloadLen (.ack cookie nextSeq)) := by
    simpa [payloadLen] using hcap
  have happ : appendModelCap log.capacity log.st log.epoch 0
      (.ack cookie nextSeq) = .err .full log.st :=
    appendCap_full hmax hcap'
  obtain ⟨hlog, _, _, _, _, _⟩ :=
    logAcknowledge_append_err_preserves log cookie nextSeq .full log.st
      hne hgt huns hslot happ
  simpa using hlog

theorem logAcknowledge_seqExhausted (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hslot : findAck log.acks cookie ≠ none ∨
      log.acks.length < maxAcknowledgedClients)
    (hcap : ¬ log.capacity < log.st.used + 48)
    (hnext : ¬ log.st.nextSeq < u64Max) :
    ∃ log',
      logAcknowledge log cookie nextSeq = .err (.wal .badHeader) log' ∧
      log'.st = {
        bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
          log.st.used
        used := log.st.used + 48
        nextSeq := log.st.nextSeq } ∧
      log'.table = log.table ∧
      log'.acks = log.acks ∧
      log'.recs = log.recs ∧
      log'.capacity = log.capacity ∧
      log'.epoch = log.epoch := by
  have hmax : ¬ maxPayloadBytes < payloadLen (.ack cookie nextSeq) := by
    simp [payloadLen, maxPayloadBytes]
  have hcap' : ¬ log.capacity <
      log.st.used + (40 + payloadLen (.ack cookie nextSeq)) := by
    simpa [payloadLen] using hcap
  have hns : nextSeq ≠ 0 := by omega
  have hpay : payloadError 0 (.ack cookie nextSeq) = none := by
    simp [payloadError, hne, hns]
  have happ : appendModelCap log.capacity log.st log.epoch 0
      (.ack cookie nextSeq) = .err .badHeader {
        bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
          log.st.used
        used := log.st.used + (40 + payloadLen (.ack cookie nextSeq))
        nextSeq := log.st.nextSeq } :=
    appendCap_seqExhausted hmax hcap' hpay hnext
  have happ' : appendModelCap log.capacity log.st log.epoch 0
      (.ack cookie nextSeq) = .err .badHeader {
        bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
          log.st.used
        used := log.st.used + 48
        nextSeq := log.st.nextSeq } := by
    simpa [payloadLen] using happ
  obtain ⟨hlog, _, _, _, _, _⟩ :=
    logAcknowledge_append_err_preserves log cookie nextSeq .badHeader
      { bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
          log.st.used
        used := log.st.used + 48
        nextSeq := log.st.nextSeq }
      hne hgt huns hslot happ'
  exact ⟨_, hlog, rfl, rfl, rfl, rfl, rfl, rfl⟩

theorem logAcknowledge_success_fields (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hslot : findAck log.acks cookie ≠ none ∨
      log.acks.length < maxAcknowledgedClients)
    (hcap : ¬ log.capacity < log.st.used + 48)
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log' removed,
      logAcknowledge log cookie nextSeq = .ok removed log' ∧
      log'.table = removeBelowAux log.table cookie nextSeq ∧
      log'.recs = log.recs ++ [⟨log.epoch, 0, .ack cookie nextSeq⟩] ∧
      log'.capacity = log.capacity ∧
      log'.epoch = log.epoch ∧
      log'.st.used = log.st.used + 48 ∧
      log'.st.nextSeq = log.st.nextSeq + 1 ∧
      log'.st.bytes = writeRecord log.st.bytes
        (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
        log.st.used ∧
      findAck log'.acks cookie = some nextSeq ∧
      removed = log.table.length -
        (removeBelowAux log.table cookie nextSeq).length ∧
      ((findAck log.acks cookie ≠ none ∧
          log'.acks = setAck log.acks cookie nextSeq ∧
          log'.acks.length = log.acks.length) ∨
       (findAck log.acks cookie = none ∧
          log'.acks = log.acks ++ [(cookie, nextSeq)] ∧
          log'.acks.length = log.acks.length + 1)) := by
  have hmax : ¬ maxPayloadBytes < payloadLen (.ack cookie nextSeq) := by
    simp [payloadLen, maxPayloadBytes]
  have hcap' : ¬ log.capacity <
      log.st.used + (40 + payloadLen (.ack cookie nextSeq)) := by
    simpa [payloadLen] using hcap
  have hns : nextSeq ≠ 0 := by omega
  have hpay : payloadError 0 (.ack cookie nextSeq) = none := by
    simp [payloadError, hne, hns]
  have happ : appendModelCap log.capacity log.st log.epoch 0
      (.ack cookie nextSeq) = .ok log.st.nextSeq {
        bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
          log.st.used
        used := log.st.used + (40 + payloadLen (.ack cookie nextSeq))
        nextSeq := log.st.nextSeq + 1 } :=
    appendCap_ok_spec hmax hcap' hpay hseq
  have happ' : appendModelCap log.capacity log.st log.epoch 0
      (.ack cookie nextSeq) = .ok log.st.nextSeq {
        bytes := writeRecord log.st.bytes
          (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
          log.st.used
        used := log.st.used + 48
        nextSeq := log.st.nextSeq + 1 } := by
    simpa [payloadLen] using happ
  have hnot : ¬ nextSeq < acknowledgedNext log.acks cookie := by omega
  have hneq : ¬ nextSeq = acknowledgedNext log.acks cookie := by omega
  cases hfind : findAck log.acks cookie with
  | some cur =>
      let log' : RqLog := {
        log with
        st := { bytes := writeRecord log.st.bytes
                  (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
                  log.st.used
                used := log.st.used + 48
                nextSeq := log.st.nextSeq + 1 }
        table := removeBelowAux log.table cookie nextSeq
        acks := setAck log.acks cookie nextSeq
        recs := log.recs ++ [⟨log.epoch, 0, .ack cookie nextSeq⟩] }
      have hok : logAcknowledge log cookie nextSeq
          = .ok (log.table.length -
              (removeBelowAux log.table cookie nextSeq).length) log' := by
        simp [logAcknowledge, hne, hnot, hneq, huns, hfind,
          finishAcknowledge, happ', log']
      have hfindNew : findAck log'.acks cookie = some nextSeq := by
        exact findAck_setAck_same log.acks cookie cur nextSeq hfind
      refine ⟨log', log.table.length -
          (removeBelowAux log.table cookie nextSeq).length,
        hok, rfl, rfl, rfl, rfl, rfl, rfl, rfl, hfindNew, rfl, ?_⟩
      exact Or.inl ⟨by simp, rfl,
        setAck_length log.acks cookie nextSeq⟩
  | none =>
      have hlen : log.acks.length < maxAcknowledgedClients := by
        rcases hslot with h | h
        · exact absurd hfind h
        · exact h
      let log' : RqLog := {
        log with
        st := { bytes := writeRecord log.st.bytes
                  (encodeRecord log.st.nextSeq log.epoch 0 (.ack cookie nextSeq))
                  log.st.used
                used := log.st.used + 48
                nextSeq := log.st.nextSeq + 1 }
        table := removeBelowAux log.table cookie nextSeq
        acks := log.acks ++ [(cookie, nextSeq)]
        recs := log.recs ++ [⟨log.epoch, 0, .ack cookie nextSeq⟩] }
      have hok : logAcknowledge log cookie nextSeq
          = .ok (log.table.length -
              (removeBelowAux log.table cookie nextSeq).length) log' := by
        simp [logAcknowledge, hne, hnot, hneq, huns, hfind, hlen,
          finishAcknowledge, happ', log']
      have hfindNew : findAck log'.acks cookie = some nextSeq :=
        findAck_append_new log.acks cookie nextSeq hfind
      refine ⟨log', log.table.length -
          (removeBelowAux log.table cookie nextSeq).length,
        hok, rfl, rfl, rfl, rfl, rfl, rfl, rfl, hfindNew, rfl, ?_⟩
      exact Or.inr ⟨rfl, rfl, by rw [List.length_append]; rfl⟩

theorem logAcknowledge_success_retained_iff (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hslot : findAck log.acks cookie ≠ none ∨
      log.acks.length < maxAcknowledgedClients)
    (hcap : ¬ log.capacity < log.st.used + 48)
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log' removed,
      logAcknowledge log cookie nextSeq = .ok removed log' ∧
      removed = log.table.length - (removeBelowAux log.table cookie nextSeq).length ∧
      (∀ e, e ∈ log'.table ↔
        e ∈ log.table ∧ ¬ (e.id.cookie = cookie ∧ e.id.seq < nextSeq)) := by
  obtain ⟨log', removed, hok, htbl, hrecs, hcap', hepoch', hused',
    hnext', hbytes', hfindNew, hremoved, hacks⟩ :=
    logAcknowledge_success_fields log cookie nextSeq
      hne hgt huns hslot hcap hseq
  refine ⟨log', removed, hok, hremoved, ?_⟩
  intro e
  rw [htbl]
  exact removeBelowAux_mem_iff log.table cookie nextSeq e

theorem restoreModel_ack_only_example :
    restoreModel 1 [⟨1, 0, .ack 9 2⟩] = .ok ([], [(9, 2)], 1) := by
  decide

theorem restoreModel_ack_reopen_example :
    restoreModel 1
      [⟨1, 0, .admit 9 1 7 0 11⟩, ⟨1, 0, .result 9 1 0 17 [3]⟩,
       ⟨1, 0, .ack 9 2⟩]
      = .ok ([], [(9, 2)], 1) := by
  decide


/-! ### Wave 41: RequestLog compact_into segment compaction lifecycle -/

def payloadReqId : RecPayload → Option ReqId
  | .admit cookie seq .. => some (mkReqId cookie seq)
  | .effect cookie seq .. => some (mkReqId cookie seq)
  | .result cookie seq .. => some (mkReqId cookie seq)
  | _ => none

def tracksPayload (table : RqTable) (p : RecPayload) : Bool :=
  match payloadReqId p with
  | none => false
  | some id => (findRq table id).isSome

structure CompactAuxOut where
  st : WriterState
  table : RqTable
  kept : List RawRec
  deriving Repr, DecidableEq

def compactTracked (capacity : Nat) (acc : CompactAuxOut) (r : RawRec) :
    Except LogErr CompactAuxOut :=
  match appendModelCap capacity acc.st r.epoch r.flags r.payload with
  | .err e _ => .error (.wal e)
  | .ok _ st' =>
      match applyRqRecord acc.table r.epoch r.flags r.payload with
      | .error e => .error (.request e)
      | .ok table' => .ok { st := st', table := table', kept := acc.kept ++ [r] }

def compactStep (capacity : Nat) (sourceTable : RqTable) (acc : CompactAuxOut)
    (r : RawRec) : Except LogErr CompactAuxOut :=
  match r.payload with
  | .instance .. => .ok acc
  | .ack .. => .ok acc
  | _ =>
      if tracksPayload sourceTable r.payload then
        compactTracked capacity acc r
      else .ok acc

def compactAux (capacity : Nat) (sourceTable : RqTable) (recs : List RawRec)
    (st : WriterState) (table : RqTable) (kept : List RawRec) :
    Except LogErr CompactAuxOut :=
  match recs with
  | [] => .ok { st := st, table := table, kept := kept }
  | r :: rest =>
      match compactStep capacity sourceTable { st := st, table := table, kept := kept } r with
      | .ok acc' => compactAux capacity sourceTable rest acc'.st acc'.table acc'.kept
      | .error e => .error e

def compactAckRec (sourceEpoch cookie nextSeq : Nat) : RawRec :=
  ⟨sourceEpoch, 0, .ack cookie nextSeq⟩

def compactAckStep (capacity sourceEpoch : Nat) (acc : WriterState × List RawRec)
    (entry : Nat × Nat) : Except LogErr (WriterState × List RawRec) :=
  let (st, kept) := acc
  let (cookie, nextSeq) := entry
  if cookie ≠ 0 ∧ nextSeq > 1 then
    let r := compactAckRec sourceEpoch cookie nextSeq
    match appendModelCap capacity st sourceEpoch 0 (.ack cookie nextSeq) with
    | .err e _ => .error (.wal e)
    | .ok _ st' => .ok (st', kept ++ [r])
  else .ok (st, kept)

def compactAckScan (capacity sourceEpoch : Nat) : AckList →
    WriterState → List RawRec → Except LogErr (WriterState × List RawRec)
  | [], st, kept => .ok (st, kept)
  | entry :: rest, st, kept =>
      match compactAckStep capacity sourceEpoch (st, kept) entry with
      | .error e => .error e
      | .ok (st', kept') => compactAckScan capacity sourceEpoch rest st' kept'

def compactLogModel (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) : Except LogErr RqLog :=
  let header : SegmentHeader :=
    { serviceName := sourceHeader.serviceName
      instanceEpoch := source.epoch
      segmentBytes := targetBytes.length }
  match createLogModel targetBytes header source.epoch with
  | .error e => .error e
  | .ok newLog =>
      match compactAux targetBytes.length source.table source.recs
          newLog.st newLog.table [] with
      | .error e => .error e
      | .ok acc =>
          match compactAckScan targetBytes.length source.epoch source.acks
              acc.st acc.kept with
          | .error e => .error e
          | .ok (st', kept') =>
              .ok { capacity := targetBytes.length
                    st := st'
                    epoch := source.epoch
                    table := acc.table
                    acks := source.acks
                    recs := newLog.recs ++ kept' }

theorem payloadReqId_admit_effect_result (c s op f h eh st rh : Nat) (d : List Nat) :
    payloadReqId (.admit c s op f h) = some (mkReqId c s) ∧
    payloadReqId (.effect c s eh d) = some (mkReqId c s) ∧
    payloadReqId (.result c s st rh d) = some (mkReqId c s) := by
  simp [payloadReqId]

theorem tracksPayload_instance_ack (table : RqTable) (p n c : Nat) :
    tracksPayload table (.instance p n) = false ∧
    tracksPayload table (.ack c n) = false := by
  simp [tracksPayload, payloadReqId]

theorem compactStep_untracked (capacity : Nat) (table : RqTable)
    (acc : CompactAuxOut) (r : RawRec)
    (ht : tracksPayload table r.payload = false) :
    compactStep capacity table acc r = .ok acc := by
  cases r with
  | mk e f p =>
      cases p with
      | «instance» p n => rfl
      | ack c n => rfl
      | admit c s op f16 ah => simp [compactStep, ht]
      | effect c s eh d => simp [compactStep, ht]
      | result c s st rh d => simp [compactStep, ht]

theorem compactStep_tracked (capacity : Nat) (table : RqTable)
    (acc : CompactAuxOut) (r : RawRec)
    (ht : tracksPayload table r.payload = true) :
    compactStep capacity table acc r = compactTracked capacity acc r := by
  cases r with
  | mk e f p =>
      cases p with
      | «instance» p n => simp [tracksPayload, payloadReqId] at ht
      | ack c n => simp [tracksPayload, payloadReqId] at ht
      | admit c s op f16 ah => simp [compactStep, ht]
      | effect c s eh d => simp [compactStep, ht]
      | result c s st rh d => simp [compactStep, ht]

theorem compactTracked_ok_fields (capacity : Nat) (acc : CompactAuxOut)
    (r : RawRec) (seq : Nat) (st' : WriterState) (table' : RqTable)
    (happ : appendModelCap capacity acc.st r.epoch r.flags r.payload = .ok seq st')
    (happly : applyRqRecord acc.table r.epoch r.flags r.payload = .ok table') :
    compactTracked capacity acc r =
      .ok { st := st', table := table', kept := acc.kept ++ [r] } := by
  unfold compactTracked
  rw [happ]
  dsimp only
  rw [happly]

theorem compactTracked_ok_spec (capacity : Nat) (acc : CompactAuxOut)
    (r : RawRec) (table' : RqTable)
    (hmax : ¬ maxPayloadBytes < payloadLen r.payload)
    (hcap : ¬ capacity < acc.st.used + (40 + payloadLen r.payload))
    (hpay : payloadError r.flags r.payload = none)
    (hseq : acc.st.nextSeq < u64Max)
    (happly : applyRqRecord acc.table r.epoch r.flags r.payload = .ok table') :
    compactTracked capacity acc r =
      .ok { st := { bytes := writeRecord acc.st.bytes
                        (encodeRecord acc.st.nextSeq r.epoch r.flags r.payload)
                        acc.st.used
                    used := acc.st.used + (40 + payloadLen r.payload)
                    nextSeq := acc.st.nextSeq + 1 }
            table := table'
            kept := acc.kept ++ [r] } := by
  apply compactTracked_ok_fields capacity acc r acc.st.nextSeq
    { bytes := writeRecord acc.st.bytes
        (encodeRecord acc.st.nextSeq r.epoch r.flags r.payload) acc.st.used
      used := acc.st.used + (40 + payloadLen r.payload)
      nextSeq := acc.st.nextSeq + 1 }
    table'
  · exact appendCap_ok_spec hmax hcap hpay hseq
  · exact happly

theorem compactTracked_append_err (capacity : Nat) (acc : CompactAuxOut)
    (r : RawRec) (err : AppendError) (st' : WriterState)
    (happ : appendModelCap capacity acc.st r.epoch r.flags r.payload = .err err st') :
    compactTracked capacity acc r = .error (.wal err) := by
  unfold compactTracked
  rw [happ]

theorem compactTracked_apply_err (capacity : Nat) (acc : CompactAuxOut)
    (r : RawRec) (seq : Nat) (st' : WriterState) (e : RqErr)
    (happ : appendModelCap capacity acc.st r.epoch r.flags r.payload = .ok seq st')
    (happly : applyRqRecord acc.table r.epoch r.flags r.payload = .error e) :
    compactTracked capacity acc r = .error (.request e) := by
  unfold compactTracked
  rw [happ]
  dsimp only
  rw [happly]

theorem compactAux_cons_ok (capacity : Nat) (sourceTable : RqTable)
    (r : RawRec) (rest : List RawRec) (st : WriterState) (table : RqTable)
    (kept : List RawRec) (acc : CompactAuxOut)
    (hstep : compactStep capacity sourceTable ⟨st, table, kept⟩ r = .ok acc) :
    compactAux capacity sourceTable (r :: rest) st table kept =
      compactAux capacity sourceTable rest acc.st acc.table acc.kept := by
  simp [compactAux, hstep]

theorem compactAux_cons_err (capacity : Nat) (sourceTable : RqTable)
    (r : RawRec) (rest : List RawRec) (st : WriterState) (table : RqTable)
    (kept : List RawRec) (e : LogErr)
    (hstep : compactStep capacity sourceTable ⟨st, table, kept⟩ r = .error e) :
    compactAux capacity sourceTable (r :: rest) st table kept = .error e := by
  simp [compactAux, hstep]

theorem compactAux_skip (capacity : Nat) (sourceTable : RqTable)
    (r : RawRec) (rest : List RawRec) (st : WriterState) (table : RqTable)
    (kept : List RawRec)
    (hskip : compactStep capacity sourceTable ⟨st, table, kept⟩ r
      = .ok ⟨st, table, kept⟩) :
    compactAux capacity sourceTable (r :: rest) st table kept =
      compactAux capacity sourceTable rest st table kept := by
  rw [compactAux_cons_ok capacity sourceTable r rest st table kept
    { st := st, table := table, kept := kept } hskip]

theorem compactAux_singleton_tracked_fields (capacity : Nat)
    (sourceTable : RqTable) (r : RawRec) (st : WriterState) (table : RqTable)
    (kept : List RawRec) (seq : Nat) (st' : WriterState) (table' : RqTable)
    (ht : tracksPayload sourceTable r.payload = true)
    (happ : appendModelCap capacity st r.epoch r.flags r.payload = .ok seq st')
    (happly : applyRqRecord table r.epoch r.flags r.payload = .ok table') :
    compactAux capacity sourceTable [r] st table kept =
      .ok { st := st', table := table', kept := kept ++ [r] } := by
  have hstep : compactStep capacity sourceTable ⟨st, table, kept⟩ r
      = .ok { st := st', table := table', kept := kept ++ [r] } := by
    rw [compactStep_tracked capacity sourceTable ⟨st, table, kept⟩ r ht]
    exact compactTracked_ok_fields capacity ⟨st, table, kept⟩ r seq st' table' happ happly
  rw [compactAux_cons_ok capacity sourceTable r [] st table kept
    { st := st', table := table', kept := kept ++ [r] } hstep]
  simp [compactAux]

theorem compactAux_two_tracked_order (capacity : Nat) (sourceTable : RqTable)
    (r1 r2 : RawRec) (st0 : WriterState) (t0 : RqTable) (kept : List RawRec)
    (seq1 : Nat) (st1 : WriterState) (t1 : RqTable)
    (seq2 : Nat) (st2 : WriterState) (t2 : RqTable)
    (ht1 : tracksPayload sourceTable r1.payload = true)
    (happ1 : appendModelCap capacity st0 r1.epoch r1.flags r1.payload = .ok seq1 st1)
    (happly1 : applyRqRecord t0 r1.epoch r1.flags r1.payload = .ok t1)
    (ht2 : tracksPayload sourceTable r2.payload = true)
    (happ2 : appendModelCap capacity st1 r2.epoch r2.flags r2.payload = .ok seq2 st2)
    (happly2 : applyRqRecord t1 r2.epoch r2.flags r2.payload = .ok t2) :
    compactAux capacity sourceTable [r1, r2] st0 t0 kept =
      .ok { st := st2, table := t2, kept := kept ++ [r1, r2] } := by
  have hstep1 : compactStep capacity sourceTable ⟨st0, t0, kept⟩ r1
      = .ok { st := st1, table := t1, kept := kept ++ [r1] } := by
    rw [compactStep_tracked capacity sourceTable ⟨st0, t0, kept⟩ r1 ht1]
    exact compactTracked_ok_fields capacity ⟨st0, t0, kept⟩ r1 seq1 st1 t1 happ1 happly1
  have hs2 := compactAux_singleton_tracked_fields capacity sourceTable r2 st1 t1
    (kept ++ [r1]) seq2 st2 t2 ht2 happ2 happly2
  rw [compactAux_cons_ok capacity sourceTable r1 [r2] st0 t0 kept
    { st := st1, table := t1, kept := kept ++ [r1] } hstep1]
  rw [hs2]
  simp

theorem compactAux_skip_instance (capacity : Nat) (sourceTable : RqTable)
    (e f p n : Nat) (rest : List RawRec) (st : WriterState)
    (table : RqTable) (kept : List RawRec) :
    compactAux capacity sourceTable (⟨e, f, .instance p n⟩ :: rest) st table kept =
      compactAux capacity sourceTable rest st table kept := by
  apply compactAux_skip
  exact compactStep_untracked capacity sourceTable ⟨st, table, kept⟩
    ⟨e, f, .instance p n⟩ (tracksPayload_instance_ack sourceTable p n 0).1

theorem compactAux_skip_ack (capacity : Nat) (sourceTable : RqTable)
    (e f c n : Nat) (rest : List RawRec) (st : WriterState)
    (table : RqTable) (kept : List RawRec) :
    compactAux capacity sourceTable (⟨e, f, .ack c n⟩ :: rest) st table kept =
      compactAux capacity sourceTable rest st table kept := by
  apply compactAux_skip
  exact compactStep_untracked capacity sourceTable ⟨st, table, kept⟩
    ⟨e, f, .ack c n⟩ (tracksPayload_instance_ack sourceTable 0 n c).2

theorem compactAux_skip_untracked_admit (capacity : Nat) (sourceTable : RqTable)
    (e f c s op f16 ah : Nat) (rest : List RawRec) (st : WriterState)
    (table : RqTable) (kept : List RawRec)
    (hfind : findRq sourceTable (mkReqId c s) = none) :
    compactAux capacity sourceTable
        (⟨e, f, .admit c s op f16 ah⟩ :: rest) st table kept =
      compactAux capacity sourceTable rest st table kept := by
  have hfalse : tracksPayload sourceTable (.admit c s op f16 ah) = false := by
    simp [tracksPayload, payloadReqId, hfind]
  apply compactAux_skip
  exact compactStep_untracked capacity sourceTable ⟨st, table, kept⟩
    ⟨e, f, .admit c s op f16 ah⟩ hfalse

theorem compactAux_admit_tracked_used (capacity : Nat) (sourceTable : RqTable)
    (e f c s op f16 ah : Nat) (st : WriterState) (table : RqTable)
    (kept : List RawRec)
    (hfind : findRq sourceTable (mkReqId c s) ≠ none)
    (hfind0 : findRq table (mkReqId c s) = none)
    (hlen : table.length < maxTrackedRequests)
    (hmax : ¬ maxPayloadBytes < payloadLen (.admit c s op f16 ah))
    (hcap : ¬ capacity < st.used + (40 + payloadLen (.admit c s op f16 ah)))
    (hpay : payloadError f (.admit c s op f16 ah) = none)
    (hseq : st.nextSeq < u64Max) :
    compactAux capacity sourceTable [⟨e, f, .admit c s op f16 ah⟩]
        st table kept =
      .ok { st := { bytes := writeRecord st.bytes
                        (encodeRecord st.nextSeq e f (.admit c s op f16 ah)) st.used
                    used := st.used + (40 + payloadLen (.admit c s op f16 ah))
                    nextSeq := st.nextSeq + 1 }
            table := table ++ [newAdmitEntry (mkReqId c s) op ah]
            kept := kept ++ [⟨e, f, .admit c s op f16 ah⟩] } := by
  have htrue : tracksPayload sourceTable (.admit c s op f16 ah) = true := by
    cases h : findRq sourceTable (mkReqId c s) with
    | none => exact absurd h hfind
    | some x =>
        simp [tracksPayload, payloadReqId, h]
  have hstep : compactStep capacity sourceTable ⟨st, table, kept⟩
      ⟨e, f, .admit c s op f16 ah⟩ =
      .ok { st := { bytes := writeRecord st.bytes
                        (encodeRecord st.nextSeq e f (.admit c s op f16 ah)) st.used
                    used := st.used + (40 + payloadLen (.admit c s op f16 ah))
                    nextSeq := st.nextSeq + 1 }
            table := table ++ [newAdmitEntry (mkReqId c s) op ah]
            kept := kept ++ [⟨e, f, .admit c s op f16 ah⟩] } := by
    rw [compactStep_tracked capacity sourceTable ⟨st, table, kept⟩
      ⟨e, f, .admit c s op f16 ah⟩ htrue]
    exact compactTracked_ok_spec capacity ⟨st, table, kept⟩
      ⟨e, f, .admit c s op f16 ah⟩
      (table ++ [newAdmitEntry (mkReqId c s) op ah])
      hmax hcap hpay hseq
      (applyRqRecord_admit_new table e f c s op f16 ah hfind0 hlen)
  rw [compactAux_cons_ok capacity sourceTable
    ⟨e, f, .admit c s op f16 ah⟩ [] st table kept _ hstep]
  simp [compactAux]

theorem appendCap_preserves_hdr (capacity : Nat) (st : WriterState)
    (epoch flags : Nat) (p : RecPayload) (seq : Nat) (st' : WriterState)
    (hdr : SegmentHeader)
    (hparse : parseHeader segmentHeaderCrcOk st.bytes = .ok hdr)
    (hbytesLen : st.bytes.length = capacity)
    (hused32 : segmentHeaderBytes ≤ st.used)
    (husedLen : st.used ≤ st.bytes.length)
    (happ : appendModelCap capacity st epoch flags p = .ok seq st') :
    parseHeader segmentHeaderCrcOk st'.bytes = .ok hdr /\
    st'.bytes.length = capacity /\
    segmentHeaderBytes ≤ st'.used /\
    st'.used ≤ st'.bytes.length := by
  unfold appendModelCap at happ
  split at happ
  · cases happ
  · split at happ
    · cases happ
    · split at happ
      · cases happ
      · split at happ
        · injection happ with hseqEq hstEq
          subst hstEq
          have hdr32 : segmentHeaderBytes = 32 := rfl
          let rec0 : List Nat :=
            encodeRecord st.nextSeq epoch flags p
          have hrecLen : rec0.length = 40 + payloadLen p := encode_length _ _ _ p
          have hcapLe : st.used + (40 + payloadLen p) ≤ capacity := by omega
          have hwlen : st.used + rec0.length ≤ st.bytes.length := by
            rw [hrecLen, hbytesLen]; exact hcapLe
          have hlenPres : (writeRecord st.bytes rec0 st.used).length
              = st.bytes.length := writeRecord_length _ _ _ hwlen
          have hlenW : (writeRecord st.bytes rec0 st.used).length = capacity := by
            rw [hlenPres, hbytesLen]
          have htake32 : (writeRecord st.bytes rec0 st.used).take segmentHeaderBytes
              = st.bytes.take segmentHeaderBytes := by
            unfold writeRecord
            have hlenTake : segmentHeaderBytes
                ≤ (st.bytes.take st.used).length := by
              rw [List.length_take]; omega
            rw [List.take_append_of_le_length hlenTake, List.take_take,
              Nat.min_eq_left hused32]
          have hbyte : ∀ i, i < segmentHeaderBytes →
              byteAt (writeRecord st.bytes rec0 st.used) i = byteAt st.bytes i := by
            intro i hi
            unfold byteAt
            simp only [List.getD_eq_getElem?_getD]
            have h1 : (writeRecord st.bytes rec0 st.used)[i]? =
                ((writeRecord st.bytes rec0 st.used).take segmentHeaderBytes)[i]? := by
              rw [List.getElem?_take]; simp [hi]
            have h2 : st.bytes[i]? = (st.bytes.take segmentHeaderBytes)[i]? := by
              rw [List.getElem?_take]; simp [hi]
            rw [h1, h2, htake32]
          have hr16 : ∀ i, i + 2 ≤ segmentHeaderBytes →
              readU16 (writeRecord st.bytes rec0 st.used) i = readU16 st.bytes i := by
            intro i hi
            unfold readU16
            rw [hbyte i (by omega), hbyte (i + 1) (by omega)]
          have hr32 : ∀ i, i + 4 ≤ segmentHeaderBytes →
              readU32 (writeRecord st.bytes rec0 st.used) i = readU32 st.bytes i := by
            intro i hi
            unfold readU32
            rw [hbyte i (by omega), hbyte (i + 1) (by omega),
              hbyte (i + 2) (by omega), hbyte (i + 3) (by omega)]
          have hr64 : ∀ i, i + 8 ≤ segmentHeaderBytes →
              readU64 (writeRecord st.bytes rec0 st.used) i = readU64 st.bytes i := by
            intro i hi
            unfold readU64
            rw [hr32 i (by omega), hr32 (i + 4) (by omega)]
          have hlenS : ¬ st.bytes.length < segmentHeaderBytes := by
            intro hlt
            rw [parseHeader_short segmentHeaderCrcOk st.bytes hlt] at hparse
            cases hparse
          have hmS : readU32 st.bytes 0 = segmentMagic := by
            by_cases h : readU32 st.bytes 0 = segmentMagic
            · exact h
            · rw [parseHeader_badMagic segmentHeaderCrcOk st.bytes hlenS h] at hparse
              cases hparse
          have hvS : readU16 st.bytes 4 = segmentVersion := by
            by_cases h : readU16 st.bytes 4 = segmentVersion
            · exact h
            · rw [parseHeader_badVersion segmentHeaderCrcOk st.bytes hlenS hmS h] at hparse
              cases hparse
          have hhS : readU16 st.bytes 6 = segmentHeaderBytes := by
            by_cases h : readU16 st.bytes 6 = segmentHeaderBytes
            · exact h
            · rw [parseHeader_badHeaderLen segmentHeaderCrcOk st.bytes hlenS hmS hvS h]
                at hparse
              cases hparse
          have hcS : segmentHeaderCrcOk (st.bytes.take segmentHeaderBytes) = true := by
            cases hc : segmentHeaderCrcOk (st.bytes.take segmentHeaderBytes) with
            | false =>
                rw [parseHeader_badCrc segmentHeaderCrcOk st.bytes hlenS hmS hvS hhS hc]
                  at hparse
                cases hparse
            | true => rfl
          have hbigS : ¬ readU32 st.bytes 24 < segmentHeaderBytes := by
            intro hsmall
            rw [parseHeader_badSegmentBytes segmentHeaderCrcOk st.bytes hlenS hmS hvS
              hhS hcS hsmall] at hparse
            cases hparse
          have hS := parseHeader_ok segmentHeaderCrcOk st.bytes hlenS hmS hvS hhS hcS hbigS
          rw [hS] at hparse
          have hdrEq : (⟨readU64 st.bytes 8, readU32 st.bytes 16,
              readU32 st.bytes 24⟩ : SegmentHeader) = hdr := by
            injection hparse
          have hlenWnot : ¬ (writeRecord st.bytes rec0 st.used).length
              < segmentHeaderBytes := by
            rw [hlenW]
            rw [hbytesLen] at husedLen
            omega
          have hmW : readU32 (writeRecord st.bytes rec0 st.used) 0 = segmentMagic := by
            rw [hr32 0 (by omega), hmS]
          have hvW : readU16 (writeRecord st.bytes rec0 st.used) 4 = segmentVersion := by
            rw [hr16 4 (by omega), hvS]
          have hhW : readU16 (writeRecord st.bytes rec0 st.used) 6 = segmentHeaderBytes := by
            rw [hr16 6 (by omega), hhS]
          have hcW : segmentHeaderCrcOk
              ((writeRecord st.bytes rec0 st.used).take segmentHeaderBytes) = true := by
            rw [htake32]; exact hcS
          have hbigW : ¬ readU32 (writeRecord st.bytes rec0 st.used) 24
              < segmentHeaderBytes := by
            rw [hr32 24 (by omega)]; exact hbigS
          have hWtuple := parseHeader_ok segmentHeaderCrcOk
            (writeRecord st.bytes rec0 st.used) hlenWnot hmW hvW hhW hcW hbigW
          refine ⟨?_, hlenW, ?_, ?_⟩
          · rw [hWtuple]
            rw [hr64 8 (by omega), hr32 16 (by omega), hr32 24 (by omega)]
            rw [hdrEq]
          · change segmentHeaderBytes ≤ st.used + (40 + payloadLen p)
            omega
          · change st.used + (40 + payloadLen p) ≤
              (writeRecord st.bytes rec0 st.used).length
            rw [hlenW]
            exact hcapLe
        · cases happ

theorem compactStep_hdr_invariant (capacity : Nat) (table : RqTable)
    (acc acc' : CompactAuxOut) (r : RawRec) (hdr : SegmentHeader)
    (hparse : parseHeader segmentHeaderCrcOk acc.st.bytes = .ok hdr)
    (hbytesLen : acc.st.bytes.length = capacity)
    (hused32 : segmentHeaderBytes ≤ acc.st.used)
    (husedLen : acc.st.used ≤ acc.st.bytes.length)
    (hstep : compactStep capacity table acc r = .ok acc') :
    parseHeader segmentHeaderCrcOk acc'.st.bytes = .ok hdr /\
    acc'.st.bytes.length = capacity /\
    segmentHeaderBytes ≤ acc'.st.used /\
    acc'.st.used ≤ acc'.st.bytes.length := by
  cases r with
  | mk e f p =>
      have htracked : ∀ acc'' : CompactAuxOut,
          compactTracked capacity acc ⟨e, f, p⟩ = .ok acc'' →
          parseHeader segmentHeaderCrcOk acc''.st.bytes = .ok hdr ∧
          acc''.st.bytes.length = capacity ∧
          segmentHeaderBytes ≤ acc''.st.used ∧
          acc''.st.used ≤ acc''.st.bytes.length := by
        intro acc'' hst
        unfold compactTracked at hst
        cases happ : appendModelCap capacity acc.st e f p with
        | err er stx =>
            rw [happ] at hst
            cases hst
        | ok seq stx =>
            rw [happ] at hst
            dsimp only at hst
            cases hap : applyRqRecord acc.table e f p with
            | error er =>
                rw [hap] at hst
                cases hst
            | ok t' =>
                rw [hap] at hst
                injection hst with hacc
                rw [← hacc]
                exact appendCap_preserves_hdr capacity acc.st e f p seq stx
                  hdr hparse hbytesLen hused32 husedLen happ
      cases p with
      | «instance» p n =>
          have hEq : acc = acc' := by
            rw [compactStep_untracked capacity table acc
              ⟨e, f, .instance p n⟩
              (tracksPayload_instance_ack table p n 0).1] at hstep
            injection hstep
          rw [← hEq]
          exact ⟨hparse, hbytesLen, hused32, husedLen⟩
      | ack c n =>
          have hEq : acc = acc' := by
            rw [compactStep_untracked capacity table acc
              ⟨e, f, .ack c n⟩
              (tracksPayload_instance_ack table 0 n c).2] at hstep
            injection hstep
          rw [← hEq]
          exact ⟨hparse, hbytesLen, hused32, husedLen⟩
      | admit c s op f16 ah =>
          by_cases ht : tracksPayload table (.admit c s op f16 ah) = true
          · rw [compactStep_tracked capacity table acc ⟨e, f, .admit c s op f16 ah⟩ ht]
              at hstep
            exact htracked acc' hstep
          · have hfalse : tracksPayload table (.admit c s op f16 ah) = false := by
              cases h : tracksPayload table (.admit c s op f16 ah) <;> simp_all
            have hEq : acc = acc' := by
              rw [compactStep_untracked capacity table acc
                ⟨e, f, .admit c s op f16 ah⟩ hfalse] at hstep
              injection hstep
            rw [← hEq]
            exact ⟨hparse, hbytesLen, hused32, husedLen⟩
      | effect c s eh d =>
          by_cases ht : tracksPayload table (.effect c s eh d) = true
          · rw [compactStep_tracked capacity table acc ⟨e, f, .effect c s eh d⟩ ht]
              at hstep
            exact htracked acc' hstep
          · have hfalse : tracksPayload table (.effect c s eh d) = false := by
              cases h : tracksPayload table (.effect c s eh d) <;> simp_all
            have hEq : acc = acc' := by
              rw [compactStep_untracked capacity table acc
                ⟨e, f, .effect c s eh d⟩ hfalse] at hstep
              injection hstep
            rw [← hEq]
            exact ⟨hparse, hbytesLen, hused32, husedLen⟩
      | result c s stt rh d =>
          by_cases ht : tracksPayload table (.result c s stt rh d) = true
          · rw [compactStep_tracked capacity table acc
              ⟨e, f, .result c s stt rh d⟩ ht] at hstep
            exact htracked acc' hstep
          · have hfalse : tracksPayload table (.result c s stt rh d) = false := by
              cases h : tracksPayload table (.result c s stt rh d) <;> simp_all
            have hEq : acc = acc' := by
              rw [compactStep_untracked capacity table acc
                ⟨e, f, .result c s stt rh d⟩ hfalse] at hstep
              injection hstep
            rw [← hEq]
            exact ⟨hparse, hbytesLen, hused32, husedLen⟩

theorem compactAux_parseHeader (capacity : Nat) (sourceTable : RqTable)
    (recs : List RawRec) (st : WriterState) (table : RqTable)
    (kept : List RawRec) (acc : CompactAuxOut) (hdr : SegmentHeader)
    (hparse : parseHeader segmentHeaderCrcOk st.bytes = .ok hdr)
    (hbytesLen : st.bytes.length = capacity)
    (hused32 : segmentHeaderBytes ≤ st.used)
    (husedLen : st.used ≤ st.bytes.length)
    (hscan : compactAux capacity sourceTable recs st table kept = .ok acc) :
    parseHeader segmentHeaderCrcOk acc.st.bytes = .ok hdr /\
    acc.st.bytes.length = capacity /\
    segmentHeaderBytes ≤ acc.st.used /\
    acc.st.used ≤ acc.st.bytes.length := by
  induction recs generalizing st table kept acc with
  | nil =>
      simp only [compactAux, Except.ok.injEq] at hscan
      subst hscan
      exact ⟨hparse, hbytesLen, hused32, husedLen⟩
  | cons r rest ih =>
      cases hs : compactStep capacity sourceTable ⟨st, table, kept⟩ r with
      | error e =>
          have hErr : compactAux capacity sourceTable (r :: rest) st table kept
              = .error e :=
            compactAux_cons_err capacity sourceTable r rest st table kept e hs
          rw [hErr] at hscan
          cases hscan
      | ok acc' =>
          have hstepInv := compactStep_hdr_invariant capacity sourceTable
            ⟨st, table, kept⟩ acc' r hdr hparse hbytesLen hused32 husedLen hs
          have hscan' : compactAux capacity sourceTable rest acc'.st acc'.table
              acc'.kept = .ok acc := by
            rw [compactAux_cons_ok capacity sourceTable r rest st table kept acc' hs]
              at hscan
            exact hscan
          exact ih acc'.st acc'.table acc'.kept acc hstepInv.1 hstepInv.2.1
            hstepInv.2.2.1 hstepInv.2.2.2 hscan'

theorem compactAckStep_skips (capacity sourceEpoch cookie nextSeq : Nat)
    (st : WriterState) (kept : List RawRec)
    (h : cookie = 0 ∨ nextSeq = 1) :
    compactAckStep capacity sourceEpoch (st, kept) (cookie, nextSeq)
      = .ok (st, kept) := by
  cases h with
  | inl hc =>
      unfold compactAckStep
      simp [hc]
  | inr hn =>
      unfold compactAckStep
      simp [hn]

theorem compactAckStep_write_fields (capacity sourceEpoch cookie nextSeq : Nat)
    (st : WriterState) (kept : List RawRec) (seq : Nat) (st' : WriterState)
    (hcond : cookie ≠ 0 ∧ nextSeq > 1)
    (happ : appendModelCap capacity st sourceEpoch 0 (.ack cookie nextSeq)
      = .ok seq st') :
    compactAckStep capacity sourceEpoch (st, kept) (cookie, nextSeq)
      = .ok (st', kept ++ [compactAckRec sourceEpoch cookie nextSeq]) := by
  unfold compactAckStep
  simp [hcond, happ]

theorem compactAckStep_append_err (capacity sourceEpoch cookie nextSeq : Nat)
    (st : WriterState) (kept : List RawRec) (err : AppendError)
    (st' : WriterState) (hcond : cookie ≠ 0 ∧ nextSeq > 1)
    (happ : appendModelCap capacity st sourceEpoch 0 (.ack cookie nextSeq)
      = .err err st') :
    compactAckStep capacity sourceEpoch (st, kept) (cookie, nextSeq)
      = .error (.wal err) := by
  unfold compactAckStep
  simp [hcond, happ]

theorem compactAckScan_kept_prefix (capacity sourceEpoch : Nat) (acks : AckList)
    (st st' : WriterState) (kept kept' : List RawRec)
    (h : compactAckScan capacity sourceEpoch acks st kept = .ok (st', kept')) :
    ∃ tail, kept' = kept ++ tail := by
  induction acks generalizing st kept with
  | nil =>
      simp only [compactAckScan, Except.ok.injEq, Prod.mk.injEq] at h
      obtain ⟨_, hkept⟩ := h
      exact ⟨[], by rw [hkept]; simp⟩
  | cons entry rest ih =>
      obtain ⟨cookie, nextSeq⟩ := entry
      cases hs : compactAckStep capacity sourceEpoch (st, kept) (cookie, nextSeq) with
      | error e =>
          have hErr : compactAckScan capacity sourceEpoch ((cookie, nextSeq) :: rest)
              st kept = .error e := by
            simp [compactAckScan, hs]
          rw [hErr] at h
          cases h
      | ok pair =>
          obtain ⟨st1, kept1⟩ := pair
          have hRest : compactAckScan capacity sourceEpoch rest st1 kept1
              = .ok (st', kept') := by
            simp [compactAckScan, hs] at h
            exact h
          have hmid : ∃ mid, kept1 = kept ++ mid := by
            unfold compactAckStep at hs
            dsimp only at hs
            split at hs
            · rename_i hcond
              cases happ : appendModelCap capacity st sourceEpoch 0
                  (.ack cookie nextSeq) with
              | err e stx =>
                  rw [happ] at hs
                  cases hs
              | ok seq stx =>
                  rw [happ] at hs
                  dsimp only at hs
                  simp only [Except.ok.injEq, Prod.mk.injEq] at hs
                  obtain ⟨_, hkept⟩ := hs
                  exact ⟨[compactAckRec sourceEpoch cookie nextSeq], by rw [hkept]⟩
            · rename_i hcond
              simp only [Except.ok.injEq, Prod.mk.injEq] at hs
              obtain ⟨_, hkept⟩ := hs
              exact ⟨[], by rw [hkept]; simp⟩
          obtain ⟨mid, hmid'⟩ := hmid
          obtain ⟨tail, htail⟩ := ih st1 kept1 hRest
          exact ⟨mid ++ tail, by rw [htail, hmid', List.append_assoc]⟩

theorem compactAckScan_parseHeader (capacity sourceEpoch : Nat) (acks : AckList)
    (st st' : WriterState) (kept kept' : List RawRec) (hdr : SegmentHeader)
    (hparse : parseHeader segmentHeaderCrcOk st.bytes = .ok hdr)
    (hbytesLen : st.bytes.length = capacity)
    (hused32 : segmentHeaderBytes ≤ st.used)
    (husedLen : st.used ≤ st.bytes.length)
    (h : compactAckScan capacity sourceEpoch acks st kept = .ok (st', kept')) :
    parseHeader segmentHeaderCrcOk st'.bytes = .ok hdr /\
    st'.bytes.length = capacity /\
    segmentHeaderBytes ≤ st'.used /\
    st'.used ≤ st'.bytes.length := by
  induction acks generalizing st kept with
  | nil =>
      simp only [compactAckScan, Except.ok.injEq, Prod.mk.injEq] at h
      obtain ⟨hst, _⟩ := h
      rw [← hst]
      exact ⟨hparse, hbytesLen, hused32, husedLen⟩
  | cons entry rest ih =>
      obtain ⟨cookie, nextSeq⟩ := entry
      cases hs : compactAckStep capacity sourceEpoch (st, kept) (cookie, nextSeq) with
      | error e =>
          have hErr : compactAckScan capacity sourceEpoch ((cookie, nextSeq) :: rest)
              st kept = .error e := by
            simp [compactAckScan, hs]
          rw [hErr] at h
          cases h
      | ok pair =>
          obtain ⟨st1, kept1⟩ := pair
          have hRest : compactAckScan capacity sourceEpoch rest st1 kept1
              = .ok (st', kept') := by
            simp [compactAckScan, hs] at h
            exact h
          have hinv : parseHeader segmentHeaderCrcOk st1.bytes = .ok hdr ∧
              st1.bytes.length = capacity ∧
              segmentHeaderBytes ≤ st1.used ∧
              st1.used ≤ st1.bytes.length := by
            unfold compactAckStep at hs
            dsimp only at hs
            split at hs
            · rename_i hcond
              cases happ : appendModelCap capacity st sourceEpoch 0 (.ack cookie nextSeq) with
              | err err stx =>
                  rw [happ] at hs
                  cases hs
              | ok seq stx =>
                  rw [happ] at hs
                  dsimp only at hs
                  injection hs with hpair
                  injection hpair with hst1 _
                  rw [← hst1]
                  exact appendCap_preserves_hdr capacity st sourceEpoch 0
                    (.ack cookie nextSeq) seq stx hdr hparse hbytesLen hused32
                    husedLen happ
            · rename_i hcond
              simp only [Except.ok.injEq, Prod.mk.injEq] at hs
              obtain ⟨hst1, _⟩ := hs
              rw [← hst1]
              exact ⟨hparse, hbytesLen, hused32, husedLen⟩
          exact ih st1 kept1 hinv.1 hinv.2.1 hinv.2.2.1 hinv.2.2.2 hRest

theorem compactLogModel_ok_fields
    (source : RqLog) (sourceHeader : SegmentHeader) (targetBytes : List Nat)
    (newLog : RqLog) (acc : CompactAuxOut) (stF : WriterState)
    (keptF : List RawRec)
    (hcreate : createLogModel targetBytes
        { serviceName := sourceHeader.serviceName
          instanceEpoch := source.epoch
          segmentBytes := targetBytes.length } source.epoch = .ok newLog)
    (hscan : compactAux targetBytes.length source.table source.recs
        newLog.st newLog.table [] = .ok acc)
    (hacks : compactAckScan targetBytes.length source.epoch source.acks
        acc.st acc.kept = .ok (stF, keptF)) :
    ∃ log,
      compactLogModel source sourceHeader targetBytes = .ok log /\
      log.capacity = targetBytes.length /\
      log.st = stF /\
      log.epoch = source.epoch /\
      log.table = acc.table /\
      log.acks = source.acks /\
      log.recs = newLog.recs ++ keptF := by
  refine ⟨{ capacity := targetBytes.length, st := stF,
            epoch := source.epoch, table := acc.table,
            acks := source.acks, recs := newLog.recs ++ keptF },
    ?_, rfl, rfl, rfl, rfl, rfl, rfl⟩
  unfold compactLogModel
  dsimp only
  rw [hcreate]
  dsimp only
  rw [hscan]
  dsimp only
  rw [hacks]

theorem compactLogModel_success_fields (source : RqLog)
    (sourceHeader : SegmentHeader) (targetBytes : List Nat) (log : RqLog)
    (h : compactLogModel source sourceHeader targetBytes = .ok log) :
    log.acks = source.acks ∧ log.epoch = source.epoch ∧
    log.capacity = targetBytes.length := by
  unfold compactLogModel at h
  dsimp only at h
  cases hc : createLogModel targetBytes
      { serviceName := sourceHeader.serviceName,
        instanceEpoch := source.epoch,
        segmentBytes := targetBytes.length } source.epoch with
  | error e =>
      rw [hc] at h
      cases h
  | ok newLog =>
      rw [hc] at h
      dsimp only at h
      cases hs : compactAux targetBytes.length source.table source.recs
          newLog.st newLog.table [] with
      | error e =>
          rw [hs] at h
          cases h
      | ok acc =>
          rw [hs] at h
          dsimp only at h
          cases ha : compactAckScan targetBytes.length source.epoch source.acks
              acc.st acc.kept with
          | error e =>
              rw [ha] at h
              cases h
          | ok pair =>
              obtain ⟨stx, keptx⟩ := pair
              rw [ha] at h
              injection h with hlog
              subst hlog
              exact ⟨rfl, rfl, rfl⟩

theorem compactLogModel_compactAux_err
    (source : RqLog) (sourceHeader : SegmentHeader) (targetBytes : List Nat)
    (newLog : RqLog) (e : LogErr)
    (hcreate : createLogModel targetBytes
        { serviceName := sourceHeader.serviceName
          instanceEpoch := source.epoch
          segmentBytes := targetBytes.length } source.epoch = .ok newLog)
    (hscan : compactAux targetBytes.length source.table source.recs
        newLog.st newLog.table [] = .error e) :
    compactLogModel source sourceHeader targetBytes = .error e := by
  unfold compactLogModel
  dsimp only
  rw [hcreate]
  dsimp only
  rw [hscan]

theorem compactLogModel_ack_err
    (source : RqLog) (sourceHeader : SegmentHeader) (targetBytes : List Nat)
    (newLog : RqLog) (acc : CompactAuxOut) (e : LogErr)
    (hcreate : createLogModel targetBytes
        { serviceName := sourceHeader.serviceName
          instanceEpoch := source.epoch
          segmentBytes := targetBytes.length } source.epoch = .ok newLog)
    (hscan : compactAux targetBytes.length source.table source.recs
        newLog.st newLog.table [] = .ok acc)
    (hacks : compactAckScan targetBytes.length source.epoch source.acks
        acc.st acc.kept = .error e) :
    compactLogModel source sourceHeader targetBytes = .error e := by
  unfold compactLogModel
  dsimp only
  rw [hcreate]
  dsimp only
  rw [hscan]
  dsimp only
  rw [hacks]

theorem compactLogModel_small_target
    (source : RqLog) (sourceHeader : SegmentHeader) (targetBytes : List Nat)
    (hlt : targetBytes.length < 84) :
    (targetBytes.length < segmentHeaderBytes ∧
      compactLogModel source sourceHeader targetBytes = .error (.wal .badHeader)) ∨
    (segmentHeaderBytes ≤ targetBytes.length ∧
      compactLogModel source sourceHeader targetBytes = .error (.wal .full)) := by
  let header : SegmentHeader :=
    { serviceName := sourceHeader.serviceName
      instanceEpoch := source.epoch
      segmentBytes := targetBytes.length }
  by_cases h32 : targetBytes.length < segmentHeaderBytes
  · left
    refine ⟨h32, ?_⟩
    unfold compactLogModel
    dsimp only
    have hbad : header.segmentBytes < segmentHeaderBytes ∨
        targetBytes.length < header.segmentBytes := by
      left
      simp [header, h32]
    rw [createLogModel_badCapacity targetBytes header source.epoch hbad]
  · right
    refine ⟨by omega, ?_⟩
    unfold compactLogModel
    dsimp only
    have hmin : segmentHeaderBytes ≤ header.segmentBytes := by
      simp [header]
      omega
    have hlen : header.segmentBytes ≤ targetBytes.length := by
      simp [header]
    have hfull : header.segmentBytes < 84 := by
      simp [header]
      omega
    obtain ⟨hcreate, _⟩ := createLogModel_full targetBytes header source.epoch
      hmin hlen hfull
    rw [hcreate]

theorem compactLogModel_header
    (source : RqLog) (sourceHeader : SegmentHeader) (targetBytes : List Nat)
    (hs : sourceHeader.serviceName < 2 ^ 64)
    (he : source.epoch < 2 ^ 32)
    (hb : targetBytes.length < 2 ^ 32)
    (hcap84 : 84 ≤ targetBytes.length)
    (log : RqLog)
    (hlog : compactLogModel source sourceHeader targetBytes = .ok log) :
    parseHeader segmentHeaderCrcOk log.st.bytes =
      .ok { serviceName := sourceHeader.serviceName,
            instanceEpoch := source.epoch,
            segmentBytes := targetBytes.length } := by
  let hdr : SegmentHeader :=
    { serviceName := sourceHeader.serviceName
      instanceEpoch := source.epoch
      segmentBytes := targetBytes.length }
  have hmin : segmentHeaderBytes ≤ hdr.segmentBytes := by
    simp only [hdr, segmentHeaderBytes]
    omega
  have hlenT : targetBytes.length = hdr.segmentBytes := rfl
  obtain ⟨newLog, hcreate, hcapNew, hepNew, htblNew, hacksNew, hrecsNew,
    husedNew, hnextNew, hbytesNew, hparseNew, hopenNew⟩ :=
    createLogModel_ok targetBytes hdr source.epoch hs he hb he hlenT hcap84
  have hbytesLen0 : newLog.st.bytes.length = targetBytes.length := by
    have hhdrEq : ({ hdr with instanceEpoch := source.epoch } : SegmentHeader) = hdr := by
      simp [hdr]
    rw [hbytesNew, hhdrEq, List.length_append, encodeSegmentHeader_length,
      List.length_append]
    have hrec : (encodeRecord 1 source.epoch 0 (.instance 0 1)).length = 52 := by
      rw [encode_length]
      simp [payloadLen]
    rw [hrec, List.length_replicate]
    simp only [hdr]
    omega
  have hparseNew' : parseHeader segmentHeaderCrcOk newLog.st.bytes = .ok hdr := by
    have hhdrEq : ({ hdr with instanceEpoch := source.epoch } : SegmentHeader) = hdr := by
      simp [hdr]
    rw [← hhdrEq]
    exact hparseNew
  have hused32New : segmentHeaderBytes ≤ newLog.st.used := by
    rw [husedNew]
    decide
  have husedLenNew : newLog.st.used ≤ newLog.st.bytes.length := by
    rw [husedNew, hbytesLen0]
    omega
  unfold compactLogModel at hlog
  dsimp only at hlog
  rw [hcreate] at hlog
  dsimp only at hlog
  cases hscan : compactAux targetBytes.length source.table source.recs
      newLog.st newLog.table [] with
  | error e =>
      rw [hscan] at hlog
      cases hlog
  | ok acc =>
      rw [hscan] at hlog
      dsimp only at hlog
      cases hacks : compactAckScan targetBytes.length source.epoch source.acks
          acc.st acc.kept with
      | error e =>
          rw [hacks] at hlog
          cases hlog
      | ok pair =>
          obtain ⟨stF, keptF⟩ := pair
          rw [hacks] at hlog
          injection hlog with hlogEq
          have hinvAcc := compactAux_parseHeader targetBytes.length source.table
            source.recs newLog.st newLog.table [] acc hdr hparseNew' hbytesLen0
            hused32New husedLenNew hscan
          have hinvFinal := compactAckScan_parseHeader targetBytes.length source.epoch
            source.acks acc.st stF acc.kept keptF hdr hinvAcc.1 hinvAcc.2.1
            hinvAcc.2.2.1 hinvAcc.2.2.2 hacks
          rw [← hlogEq]
          exact hinvFinal.1

theorem compactAux_append_failure (capacity : Nat) (sourceTable : RqTable)
    (r : RawRec) (rest : List RawRec) (st : WriterState) (table : RqTable)
    (kept : List RawRec) (err : AppendError) (stx : WriterState)
    (ht : tracksPayload sourceTable r.payload = true)
    (happ : appendModelCap capacity st r.epoch r.flags r.payload
      = .err err stx) :
    compactAux capacity sourceTable (r :: rest) st table kept
      = .error (.wal err) := by
  apply compactAux_cons_err
  rw [compactStep_tracked capacity sourceTable ⟨st, table, kept⟩ r ht]
  exact compactTracked_append_err capacity ⟨st, table, kept⟩ r err stx happ

theorem compactAckScan_empty_tracks_ack_example
    (capacity sourceEpoch cookie nextSeq : Nat)
    (st : WriterState) (kept : List RawRec) (seq : Nat) (st' : WriterState)
    (hcond : cookie ≠ 0 ∧ nextSeq > 1)
    (happ : appendModelCap capacity st sourceEpoch 0 (.ack cookie nextSeq)
      = .ok seq st') :
    compactAckScan capacity sourceEpoch [(0, 4), (cookie, nextSeq), (14, 1)]
        st kept
      = .ok (st', kept ++ [compactAckRec sourceEpoch cookie nextSeq]) := by
  unfold compactAckScan
  rw [compactAckStep_skips capacity sourceEpoch 0 4 st kept (Or.inl rfl)]
  dsimp only
  unfold compactAckScan
  rw [compactAckStep_write_fields capacity sourceEpoch cookie nextSeq st kept
    seq st' hcond happ]
  dsimp only
  unfold compactAckScan
  rw [compactAckStep_skips capacity sourceEpoch 14 1 st'
    (kept ++ [compactAckRec sourceEpoch cookie nextSeq]) (Or.inr rfl)]
  dsimp only
  rfl

theorem compactAux_result_flags_example (capacity : Nat) (sourceTable : RqTable)
    (st : WriterState) (table : RqTable) (kept : List RawRec)
    (epoch cookie seq status resultHash : Nat) (data : List Nat)
    (e : RqEntry) (seqOut : Nat) (st' : WriterState)
    (hfind : findRq sourceTable (mkReqId cookie seq) = some e)
    (hfindT : findRq table (mkReqId cookie seq) = some e)
    (happ : appendModelCap capacity st epoch 1
        (.result cookie seq status resultHash data) = .ok seqOut st') :
    compactAux capacity sourceTable
        [⟨epoch, 1, .result cookie seq status resultHash data⟩] st table kept =
      .ok { st := st',
            table := updateRq table (mkReqId cookie seq) fun x =>
              { x with state := .unknown status, resultEpoch := some epoch },
            kept := kept ++ [⟨epoch, 1, .result cookie seq status resultHash data⟩] } ∧
    (⟨epoch, 1, .result cookie seq status resultHash data⟩ : RawRec) ∈
      (kept ++ [⟨epoch, 1, .result cookie seq status resultHash data⟩]) := by
  have htrue : tracksPayload sourceTable
      (.result cookie seq status resultHash data) = true := by
    simp [tracksPayload, payloadReqId, hfind]
  constructor
  · exact compactAux_singleton_tracked_fields capacity sourceTable
      ⟨epoch, 1, .result cookie seq status resultHash data⟩ st table kept seqOut st'
      (updateRq table (mkReqId cookie seq) fun x =>
        { x with state := .unknown status, resultEpoch := some epoch })
      htrue happ
      (applyRqRecord_result_flags1 table epoch cookie seq status resultHash data e hfindT)
  · simp

theorem compactAux_untracked_and_ack_dropped_example
    (capacity : Nat) (sourceTable : RqTable) (st : WriterState)
    (table : RqTable) (kept : List RawRec)
    (e1 f1 e2 f2 c s op f16 ah ce fen : Nat)
    (hfind : findRq sourceTable (mkReqId c s) = none) :
    compactAux capacity sourceTable
      [⟨e1, f1, .admit c s op f16 ah⟩,
       ⟨e2, f2, .ack ce fen⟩,
       ⟨e1, f1, .result c s 0 0 []⟩]
      st table kept =
    .ok { st := st, table := table, kept := kept } := by
  rw [compactAux_skip_untracked_admit capacity sourceTable e1 f1 c s op f16 ah
    [⟨e2, f2, .ack ce fen⟩, ⟨e1, f1, .result c s 0 0 []⟩] st table kept hfind]
  rw [compactAux_skip_ack capacity sourceTable e2 f2 ce fen
    [⟨e1, f1, .result c s 0 0 []⟩] st table kept]
  apply compactAux_skip
  apply compactStep_untracked
  simp [tracksPayload, payloadReqId, hfind]

theorem restoreModel_compact_reopen_watermark_retired_example :
    restoreModel 5
      ([⟨5, 0, .instance 0 1⟩,
        ⟨2, 0, .admit 9 1 7 0 11⟩,
        ⟨1, 0, .result 9 1 0 17 [3]⟩,
        ⟨5, 0, .ack 9 2⟩] : List RawRec)
      = .ok ([], [(9, 2)], 5) ∧
    restoreModel 5 [⟨5, 0, .ack 9 2⟩] = .ok ([], [(9, 2)], 5) := by
  constructor <;> decide

theorem compactLogModel_insufficient_capacity_example
    (source : RqLog) (sourceHeader : SegmentHeader) :
    compactLogModel source sourceHeader (List.replicate 83 0)
        = .error (.wal .full) ∧
    compactLogModel source sourceHeader (List.replicate 31 0)
        = .error (.wal .badHeader) := by
  constructor
  · have h := compactLogModel_small_target source sourceHeader
      (List.replicate 83 0) (by simp)
    rcases h with ⟨hbad, _⟩ | ⟨_, hfull⟩
    · simp [segmentHeaderBytes] at hbad
    · exact hfull
  · have h := compactLogModel_small_target source sourceHeader
      (List.replicate 31 0) (by simp)
    rcases h with ⟨_, hbad⟩ | ⟨hge, _⟩
    · exact hbad
    · simp [segmentHeaderBytes] at hge

theorem compactLogModel_source_unchanged
    (source : RqLog) (sourceHeader : SegmentHeader) (targetBytes : List Nat)
    (log : RqLog)
    (h : compactLogModel source sourceHeader targetBytes = .ok log) :
    log.acks = source.acks ∧ log.epoch = source.epoch ∧
    log.capacity = targetBytes.length ∧
    source.capacity = source.capacity ∧ source.st = source.st ∧
    source.epoch = source.epoch ∧ source.table = source.table ∧
    source.acks = source.acks ∧ source.recs = source.recs := by
  obtain ⟨hacks, hep, hcap⟩ := compactLogModel_success_fields source sourceHeader
    targetBytes log h
  exact ⟨hacks, hep, hcap, rfl, rfl, rfl, rfl, rfl, rfl⟩


abbrev switchMagic : Nat := 0x57535750
abbrev switchBankBytes : Nat := 16
abbrev switchBanks : Nat := 2
abbrev switchBytes : Nat := 32

structure SwitchControl where
  active : Nat
  previous : Nat
  generation : Nat
  deriving Repr, DecidableEq

def switchControlBad (c : SwitchControl) : Prop :=
  c.active > 1 ∨ c.previous > 1 ∨ c.active = c.previous ∨ c.generation = 0

instance instDecidableSwitchControlBad (c : SwitchControl) :
    Decidable (switchControlBad c) := by
  unfold switchControlBad
  infer_instance

def encodeSwitchBankBase (c : SwitchControl) : List Nat :=
  leBytes switchMagic 4 ++ leBytes walVersion 2
    ++ [c.active, c.previous] ++ leBytes c.generation 4

def encodeSwitchBank (c : SwitchControl) : Option (List Nat) :=
  if switchControlBad c then none
  else
    some (encodeSwitchBankBase c
      ++ leBytes (crc32c (encodeSwitchBankBase c)) 4)

def decodeSwitchBank (block : List Nat) : Option SwitchControl :=
  if allZero block = true then none
  else if readU32 block 0 ≠ switchMagic ∨ readU16 block 4 ≠ walVersion then none
  else if crc32c (block.take 12) ≠ readU32 block 12 then none
  else if byteAt block 6 > 1 ∨ byteAt block 7 > 1 ∨
      byteAt block 6 = byteAt block 7 ∨ readU32 block 8 = 0 then none
  else
    some { active := byteAt block 6
           previous := byteAt block 7
           generation := readU32 block 8 }

def readSwitchBank (bs : List Nat) : Option SwitchControl :=
  if bs.length < switchBankBytes then none
  else decodeSwitchBank (bs.take switchBankBytes)

def switchBankAt (bytes : List Nat) (index : Nat) : Option SwitchControl :=
  readSwitchBank (bytes.drop (index * switchBankBytes))

inductive SwitchRead
  | empty
  | valid (control : SwitchControl)
  | torn
  deriving Repr, DecidableEq

def readSwitchControl (bytes : List Nat) : SwitchRead :=
  match switchBankAt bytes 0, switchBankAt bytes 1 with
  | none, none =>
      if allZero (bytes.take switchBytes) = true then .empty else .torn
  | some control, none => .valid control
  | none, some control => .valid control
  | some first, some second =>
      if first.generation > second.generation then .valid first
      else if first.generation < second.generation then .valid second
      else .torn

def chooseSwitchActive (bytes : List Nat) (fallback : Nat) :
    Option Nat :=
  match readSwitchControl bytes with
  | .valid control => some control.active
  | .empty => some fallback
  | .torn => none

def nextSwitchBank (bytes : List Nat) : Option Nat :=
  match switchBankAt bytes 0, switchBankAt bytes 1 with
  | none, none => some 0
  | some _, none => some 1
  | none, some _ => some 0
  | some first, some second =>
      if first.generation > second.generation then some 1
      else if first.generation < second.generation then some 0
      else none

def replaceSwitchBank (bytes : List Nat) (index : Nat) (bank : List Nat) :
    Option (List Nat) :=
  match index with
  | 0 => some (bank ++ bytes.drop switchBankBytes)
  | 1 => some (bytes.take switchBankBytes ++ bank)
  | _ => none

def publishSwitchBank (bytes : List Nat) (index : Nat) (c : SwitchControl) :
    Option (List Nat) :=
  match encodeSwitchBank c with
  | none => none
  | some bank => replaceSwitchBank bytes index bank

inductive SwitchErr
  | badHeader
  | badSequence
  | corruptTail
  | compact (e : LogErr)
  | scan (f : Fault)
  | request (e : RqErr)
  deriving Repr, DecidableEq

def switchRescan (bytes : List Nat) : Except SwitchErr ScanInfo :=
  match parseHeader segmentHeaderCrcOk bytes with
  | .err fault => .error (.scan fault)
  | .ok header =>
      if bytes.length < header.segmentBytes then .error (.scan .badHeader)
      else
        match scanAux recordCrcOk (fun _ => true) 0 0 none
            (recordArea header.segmentBytes bytes) with
        | .err fault => .error (.scan fault)
        | .ok info => .ok info

structure SwitchPlan where
  targetBank : Nat
  previous : Nat
  deriving Repr, DecidableEq

def planSwitchPublish (control : List Nat) (activeSlot generation : Nat) :
    Except SwitchErr SwitchPlan :=
  if activeSlot > 1 then .error .badHeader
  else
    match readSwitchControl control with
    | .empty => .ok ⟨0, activeSlot ^^^ 1⟩
    | .valid current =>
        if generation ≤ current.generation then .error .badSequence
        else
          match nextSwitchBank control with
          | some slot => .ok ⟨slot, current.active⟩
          | none => .error .badHeader
    | .torn => .error .badHeader

inductive SwitchPublishOut
  | ok (log : RqLog) (control : List Nat)
  | err (error : SwitchErr) (control : List Nat)
  deriving Repr, DecidableEq

def publishAfterCompact (control : List Nat) (activeSlot generation : Nat)
    (compacted : Except LogErr RqLog) : SwitchPublishOut :=
  match planSwitchPublish control activeSlot generation with
  | .error e => .err e control
  | .ok plan =>
      match compacted with
      | .error e => .err (.compact e) control
      | .ok log =>
          match switchRescan log.st.bytes with
          | .error e => .err e control
          | .ok info =>
              if info.tail = true then .err .corruptTail control
              else
                match publishSwitchBank control plan.targetBank
                    { active := activeSlot, previous := plan.previous, generation := generation } with
                | none => .err .badHeader control
                | some next => .ok log next

def compactAndPublishModel (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (control : List Nat)
    (activeSlot generation : Nat) : SwitchPublishOut :=
  publishAfterCompact control activeSlot generation
    (compactLogModel source sourceHeader targetBytes)

structure SwitchSlot where
  header : SegmentHeader
  st : WriterState
  requests : List RawRec
  deriving Repr, DecidableEq

def attachSlotModel (slot : SwitchSlot) : Except SwitchErr RqLog :=
  match attachLogModel slot.header slot.st slot.requests with
  | .ok log => .ok log
  | .error e => .error (.request e)

def attachActiveModel (control : List Nat) (slot0 slot1 : SwitchSlot) :
    Except SwitchErr RqLog :=
  match chooseSwitchActive control 0 with
  | none => .error .badHeader
  | some active =>
      match active with
      | 0 => attachSlotModel slot0
      | 1 => attachSlotModel slot1
      | _ => .error .badHeader

-- basic helpers

theorem switchMagic_leBytes :
    leBytes switchMagic 4 = [0x50, 0x57, 0x53, 0x57] := by
  decide

theorem encodeSwitchBank_rejects_bad_active (c : SwitchControl)
    (h : c.active > 1) : encodeSwitchBank c = none := by
  unfold encodeSwitchBank
  rw [ite_eq_left (show switchControlBad c from Or.inl h)]

theorem encodeSwitchBank_rejects_bad_previous (c : SwitchControl)
    (h : c.previous > 1) : encodeSwitchBank c = none := by
  unfold encodeSwitchBank
  rw [ite_eq_left (show switchControlBad c from Or.inr (Or.inl h))]

theorem encodeSwitchBank_rejects_same_slot (c : SwitchControl)
    (h : c.active = c.previous) : encodeSwitchBank c = none := by
  unfold encodeSwitchBank
  rw [ite_eq_left (show switchControlBad c from Or.inr (Or.inr (Or.inl h)))]

theorem encodeSwitchBank_rejects_zero_generation (c : SwitchControl)
    (h : c.generation = 0) : encodeSwitchBank c = none := by
  unfold encodeSwitchBank
  rw [ite_eq_left (show switchControlBad c from Or.inr (Or.inr (Or.inr h)))]

theorem encodeSwitchBankBase_length (c : SwitchControl) :
    (encodeSwitchBankBase c).length = 12 := by
  simp [encodeSwitchBankBase, leBytes]

theorem encodeSwitchBank_length (c : SwitchControl) (bs : List Nat)
    (h : encodeSwitchBank c = some bs) : bs.length = 16 := by
  unfold encodeSwitchBank at h
  split at h
  · cases h
  · injection h with hbs
    subst hbs
    rw [List.length_append, encodeSwitchBankBase_length, leBytes_length]

theorem encodeSwitchBankBase_all_lt (c : SwitchControl)
    (ha : c.active < 256) (hp : c.previous < 256) :
    ∀ b ∈ encodeSwitchBankBase c, b < 256 := by
  unfold encodeSwitchBankBase
  repeat' apply all_lt_append
  all_goals first
    | exact leBytes_all_lt _ _
    | intro x hx
      simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
      rcases hx with rfl | rfl
      · exact ha
      · exact hp

theorem encodeSwitchBank_fields (c : SwitchControl) (bs : List Nat)
    (h : encodeSwitchBank c = some bs) :
    bs.length = 16 ∧
    readU32 bs 0 = switchMagic ∧
    readU16 bs 4 = walVersion ∧
    byteAt bs 6 = c.active ∧
    byteAt bs 7 = c.previous ∧
    readU32 bs 8 = c.generation % 4294967296 ∧
    readU32 bs 12 = crc32c (bs.take 12) := by
  unfold encodeSwitchBank at h
  split at h
  · cases h
  · rename_i hnotbad
    injection h with hbs
    subst hbs
    have ha : c.active < 256 := by
      unfold switchControlBad at hnotbad
      simp only [not_or] at hnotbad
      omega
    have hp : c.previous < 256 := by
      unfold switchControlBad at hnotbad
      simp only [not_or] at hnotbad
      omega
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · simp [List.length_append, encodeSwitchBankBase_length, leBytes_length]
    · simp [readU32, byteAt, encodeSwitchBankBase, leBytes,
        List.getD_eq_getElem?_getD, switchMagic]
    · simp [readU16, byteAt, encodeSwitchBankBase, leBytes,
        List.getD_eq_getElem?_getD, walVersion]
    · simp [byteAt, encodeSwitchBankBase, leBytes,
        List.getD_eq_getElem?_getD]
    · simp [byteAt, encodeSwitchBankBase, leBytes,
        List.getD_eq_getElem?_getD]
    · simp [readU32, byteAt, encodeSwitchBankBase, leBytes,
        List.getD_eq_getElem?_getD]
      have hmod := mod_expand4 c.generation
      omega
    · have hlenBase : (encodeSwitchBankBase c).length = 12 :=
        encodeSwitchBankBase_length c
      have htake :
          (encodeSwitchBankBase c
            ++ leBytes (crc32c (encodeSwitchBankBase c)) 4).take 12
            = encodeSwitchBankBase c := by
        rw [show 12 = (encodeSwitchBankBase c).length from hlenBase.symm,
          List.take_append_of_le_length (Nat.le_refl _), List.take_length]
      rw [htake]
      rw [readU32_append_right _ _ 12 (by rw [hlenBase]; omega)]
      rw [show 12 - (encodeSwitchBankBase c).length = 0 by rw [hlenBase]]
      have hr := readU32_leBytes4 (crc32c (encodeSwitchBankBase c)) []
      simp only [List.append_nil] at hr
      rw [hr]
      have hcrc : crc32c (encodeSwitchBankBase c) < 2 ^ 32 :=
        crc32c_lt _ (encodeSwitchBankBase_all_lt c ha hp)
      rw [Nat.mod_eq_of_lt hcrc]

theorem allZero_eq_false_of_mem (x : Nat) (xs : List Nat)
    (hx : x ∈ xs) (hx0 : x ≠ 0) : allZero xs = false := by
  unfold allZero
  cases hres : xs.all (fun b => b == 0) with
  | false => rfl
  | true =>
      exfalso
      have hp := List.all_eq_true.mp hres x hx
      have hxeq : x = 0 := by simpa using hp
      exact hx0 hxeq

theorem readSwitchBank_blank (bs : List Nat)
    (hz : allZero (bs.take switchBankBytes) = true) :
    readSwitchBank bs = none := by
  unfold readSwitchBank
  by_cases hlen : bs.length < switchBankBytes
  · rw [ite_eq_left hlen]
  · rw [ite_eq_right hlen]
    unfold decodeSwitchBank
    rw [ite_eq_left hz]

theorem readSwitchBank_badMagic (bs : List Nat)
    (hlen : ¬ bs.length < switchBankBytes)
    (hnz : allZero (bs.take switchBankBytes) = false)
    (hm : readU32 (bs.take switchBankBytes) 0 ≠ switchMagic) :
    readSwitchBank bs = none := by
  have hnz' : ¬ allZero (bs.take switchBankBytes) = true := by
    rw [hnz]
    intro hh
    cases hh
  unfold readSwitchBank
  rw [ite_eq_right hlen]
  unfold decodeSwitchBank
  rw [ite_eq_right hnz', ite_eq_left (Or.inl hm)]

theorem readSwitchBank_badVersion (bs : List Nat)
    (hlen : ¬ bs.length < switchBankBytes)
    (hnz : allZero (bs.take switchBankBytes) = false)
    (hv : readU16 (bs.take switchBankBytes) 4 ≠ walVersion) :
    readSwitchBank bs = none := by
  have hnz' : ¬ allZero (bs.take switchBankBytes) = true := by
    rw [hnz]
    intro hh
    cases hh
  unfold readSwitchBank
  rw [ite_eq_right hlen]
  unfold decodeSwitchBank
  rw [ite_eq_right hnz', ite_eq_left (Or.inr hv)]

theorem readSwitchBank_badChecksum (bs : List Nat)
    (hlen : ¬ bs.length < switchBankBytes)
    (hnz : allZero (bs.take switchBankBytes) = false)
    (hm : readU32 (bs.take switchBankBytes) 0 = switchMagic)
    (hv : readU16 (bs.take switchBankBytes) 4 = walVersion)
    (hc : crc32c ((bs.take switchBankBytes).take 12)
        ≠ readU32 (bs.take switchBankBytes) 12) :
    readSwitchBank bs = none := by
  have hnz' : ¬ allZero (bs.take switchBankBytes) = true := by
    rw [hnz]
    intro hh
    cases hh
  have hm' : ¬ readU32 (bs.take switchBankBytes) 0 ≠ switchMagic := by
    rw [hm]
    intro hh
    exact hh rfl
  have hv' : ¬ readU16 (bs.take switchBankBytes) 4 ≠ walVersion := by
    rw [hv]
    intro hh
    exact hh rfl
  have hmv : ¬ (readU32 (bs.take switchBankBytes) 0 ≠ switchMagic ∨
      readU16 (bs.take switchBankBytes) 4 ≠ walVersion) := by
    intro hh
    rcases hh with hh | hh
    · exact hm' hh
    · exact hv' hh
  unfold readSwitchBank
  rw [ite_eq_right hlen]
  unfold decodeSwitchBank
  rw [ite_eq_right hnz', ite_eq_right hmv, ite_eq_left hc]

theorem readSwitchBank_badFields (bs : List Nat)
    (hlen : ¬ bs.length < switchBankBytes)
    (hnz : allZero (bs.take switchBankBytes) = false)
    (hm : readU32 (bs.take switchBankBytes) 0 = switchMagic)
    (hv : readU16 (bs.take switchBankBytes) 4 = walVersion)
    (hc : crc32c ((bs.take switchBankBytes).take 12)
        = readU32 (bs.take switchBankBytes) 12)
    (hbad : byteAt (bs.take switchBankBytes) 6 > 1 ∨
      byteAt (bs.take switchBankBytes) 7 > 1 ∨
      byteAt (bs.take switchBankBytes) 6 =
        byteAt (bs.take switchBankBytes) 7 ∨
      readU32 (bs.take switchBankBytes) 8 = 0) :
    readSwitchBank bs = none := by
  have hnz' : ¬ allZero (bs.take switchBankBytes) = true := by
    rw [hnz]
    intro hh
    cases hh
  have hm' : ¬ readU32 (bs.take switchBankBytes) 0 ≠ switchMagic := by
    rw [hm]
    intro hh
    exact hh rfl
  have hv' : ¬ readU16 (bs.take switchBankBytes) 4 ≠ walVersion := by
    rw [hv]
    intro hh
    exact hh rfl
  have hmv : ¬ (readU32 (bs.take switchBankBytes) 0 ≠ switchMagic ∨
      readU16 (bs.take switchBankBytes) 4 ≠ walVersion) := by
    intro hh
    rcases hh with hh | hh
    · exact hm' hh
    · exact hv' hh
  have hc' : ¬ crc32c ((bs.take switchBankBytes).take 12)
      ≠ readU32 (bs.take switchBankBytes) 12 := by
    rw [hc]
    intro hh
    exact hh rfl
  unfold readSwitchBank
  rw [ite_eq_right hlen]
  unfold decodeSwitchBank
  rw [ite_eq_right hnz', ite_eq_right hmv, ite_eq_right hc', ite_eq_left hbad]

theorem readSwitchBank_encode (c : SwitchControl) (bs : List Nat)
    (h : encodeSwitchBank c = some bs) (hg : c.generation < 2 ^ 32) :
    readSwitchBank bs = some c := by
  obtain ⟨hlen, hm, hv, hact, hprev, hgen, hcrc⟩ :=
    encodeSwitchBank_fields c bs h
  have henc := h
  unfold encodeSwitchBank at henc
  split at henc
  · cases henc
  · rename_i hnotbad
    injection henc with hbs
    subst hbs
    obtain ⟨h1, h2, h3, h4⟩ := by
      unfold switchControlBad at hnotbad
      simpa only [not_or] using hnotbad
    have hactLe : c.active ≤ 1 := by omega
    have hprevLe : c.previous ≤ 1 := by omega
    have hne : c.active ≠ c.previous := h3
    have hgenNe : c.generation ≠ 0 := h4
    have hmem : (0x50 : Nat) ∈
        encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4 := by
      unfold encodeSwitchBankBase
      rw [switchMagic_leBytes]
      simp
    have hz : allZero (encodeSwitchBankBase c
        ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) = false :=
      allZero_eq_false_of_mem 0x50 _ hmem (by decide)
    have htake : (encodeSwitchBankBase c
        ++ leBytes (crc32c (encodeSwitchBankBase c)) 4).take switchBankBytes
        = encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4 := by
      rw [show switchBankBytes =
        (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4).length from hlen.symm,
        List.take_length]
    unfold readSwitchBank
    have hnotlen : ¬ (encodeSwitchBankBase c
        ++ leBytes (crc32c (encodeSwitchBankBase c)) 4).length
        < switchBankBytes := by rw [hlen]; simp [switchBankBytes]
    rw [ite_eq_right hnotlen, htake]
    unfold decodeSwitchBank
    rw [ite_eq_right (by rw [hz]; intro hh; cases hh)]
    have hmv : ¬ (readU32 (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 0 ≠ switchMagic ∨
        readU16 (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 4
          ≠ walVersion) := by
      intro hh
      rcases hh with hh | hh
      · rw [hm] at hh
        exact hh rfl
      · rw [hv] at hh
        exact hh rfl
    rw [ite_eq_right hmv]
    have hcneq : ¬ crc32c ((encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4).take 12)
        ≠ readU32 (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 12 := by
      rw [hcrc]
      intro hh
      exact hh rfl
    rw [ite_eq_right hcneq]
    have hgenEq : readU32 (encodeSwitchBankBase c
        ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 8
        = c.generation := by
      rw [hgen, Nat.mod_eq_of_lt hg]
    have hfieldNot : ¬ (byteAt (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 6 > 1 ∨
        byteAt (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 7 > 1 ∨
        byteAt (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 6 =
          byteAt (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 7 ∨
        readU32 (encodeSwitchBankBase c
          ++ leBytes (crc32c (encodeSwitchBankBase c)) 4) 8 = 0) := by
      rw [hact, hprev, hgenEq]
      intro hh
      rcases hh with hh | hh | hh | hh
      · omega
      · omega
      · exact hne hh
      · exact hgenNe hh
    rw [ite_eq_right hfieldNot, hact, hprev, hgenEq]

theorem readSwitchBank_prefix (a b : List Nat)
    (ha : a.length = switchBankBytes) :
    readSwitchBank (a ++ b) = readSwitchBank a := by
  unfold readSwitchBank
  have hlenA : ¬ a.length < switchBankBytes := by
    rw [ha]
    simp [switchBankBytes]
  have hlenAB : ¬ (a ++ b).length < switchBankBytes := by
    rw [List.length_append, ha]
    simp [switchBankBytes]
  rw [ite_eq_right hlenAB, ite_eq_right hlenA]
  have htakeAB : (a ++ b).take switchBankBytes = a := by
    have hle : switchBankBytes ≤ a.length := Nat.le_of_eq ha.symm
    rw [List.take_append_of_le_length hle]
    exact List.take_of_length_le (Nat.le_of_eq ha)
  have htakeA : a.take switchBankBytes = a :=
    List.take_of_length_le (Nat.le_of_eq ha)
  rw [htakeAB, htakeA]

theorem switchBankAt_zero_append (a b : List Nat)
    (ha : a.length = switchBankBytes) :
    switchBankAt (a ++ b) 0 = readSwitchBank a := by
  unfold switchBankAt
  simp only [Nat.zero_mul, List.drop_zero]
  exact readSwitchBank_prefix a b ha

theorem switchBankAt_one_append (a b : List Nat)
    (ha : a.length = switchBankBytes) :
    switchBankAt (a ++ b) 1 = readSwitchBank b := by
  unfold switchBankAt
  have hdrop : (a ++ b).drop (1 * switchBankBytes) = b := by
    have hstart : 1 * switchBankBytes = a.length := by
      rw [ha]
      rfl
    rw [hstart, List.drop_append_of_le_length (Nat.le_refl a.length)]
    rw [List.drop_length]
    simp
  rw [hdrop]

theorem readSwitchBank_zero16 :
    readSwitchBank (List.replicate switchBankBytes 0) = none := by
  apply readSwitchBank_blank
  have htake : (List.replicate switchBankBytes 0).take switchBankBytes
      = List.replicate switchBankBytes 0 :=
    List.take_of_length_le (by simp)
  rw [htake]
  exact allZero_replicate _

theorem switchBankAt_zero_blank (bytes : List Nat)
    (hz : allZero (bytes.take switchBankBytes) = true) :
    switchBankAt bytes 0 = none := by
  unfold switchBankAt
  simp only [Nat.zero_mul, List.drop_zero]
  exact readSwitchBank_blank bytes hz

theorem readSwitchControl_blank :
    readSwitchControl (List.replicate switchBytes 0) = .empty := by
  have hsplit : List.replicate switchBytes 0 =
      List.replicate switchBankBytes 0
        ++ List.replicate switchBankBytes 0 := by
    decide
  rw [hsplit]
  have hb0 : switchBankAt (List.replicate switchBankBytes 0
      ++ List.replicate switchBankBytes 0) 0 = none := by
    rw [switchBankAt_zero_append _ _ (by simp)]
    exact readSwitchBank_zero16
  have hb1 : switchBankAt (List.replicate switchBankBytes 0
      ++ List.replicate switchBankBytes 0) 1 = none := by
    rw [switchBankAt_one_append _ _ (by simp)]
    exact readSwitchBank_zero16
  unfold readSwitchControl
  rw [hb0, hb1]
  have hz : allZero ((List.replicate switchBankBytes 0
      ++ List.replicate switchBankBytes 0).take switchBytes) = true := by
    decide
  rw [ite_eq_left hz]

theorem readSwitchControl_one_bank_first (c : SwitchControl)
    (bs : List Nat) (hlen : bs.length = switchBankBytes)
    (hread : readSwitchBank bs = some c) :
    readSwitchControl (bs ++ List.replicate switchBankBytes 0) = .valid c := by
  have hb0 : switchBankAt (bs ++ List.replicate switchBankBytes 0) 0
      = some c := by
    rw [switchBankAt_zero_append _ _ hlen, hread]
  have hb1 : switchBankAt (bs ++ List.replicate switchBankBytes 0) 1
      = none := by
    rw [switchBankAt_one_append _ _ hlen]
    exact readSwitchBank_zero16
  unfold readSwitchControl
  rw [hb0, hb1]

theorem readSwitchControl_one_bank_second (c : SwitchControl)
    (bs : List Nat) (hread : readSwitchBank bs = some c) :
    readSwitchControl (List.replicate switchBankBytes 0 ++ bs)
      = .valid c := by
  have hb0 : switchBankAt (List.replicate switchBankBytes 0 ++ bs) 0
      = none := by
    rw [switchBankAt_zero_append _ _ (by simp)]
    exact readSwitchBank_zero16
  have hb1 : switchBankAt (List.replicate switchBankBytes 0 ++ bs) 1
      = some c := by
    rw [switchBankAt_one_append _ _ (by simp)]
    exact hread
  unfold readSwitchControl
  rw [hb0, hb1]

theorem readSwitchControl_two_banks (a b : SwitchControl)
    (b0 b1 : List Nat) (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some a)
    (h1 : readSwitchBank b1 = some b) :
    readSwitchControl (b0 ++ b1) =
      if a.generation > b.generation then .valid a
      else if a.generation < b.generation then .valid b
      else .torn := by
  have hb0 : switchBankAt (b0 ++ b1) 0 = some a := by
    rw [switchBankAt_zero_append _ _ h0len, h0]
  have hb1 : switchBankAt (b0 ++ b1) 1 = some b := by
    rw [switchBankAt_one_append _ _ h0len]
    exact h1
  unfold readSwitchControl
  rw [hb0, hb1]

theorem readSwitchControl_newer_first (a b : SwitchControl)
    (b0 b1 : List Nat) (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some a)
    (h1 : readSwitchBank b1 = some b)
    (hg : a.generation > b.generation) :
    readSwitchControl (b0 ++ b1) = .valid a := by
  rw [readSwitchControl_two_banks a b b0 b1 h0len h0 h1, ite_eq_left hg]

theorem readSwitchControl_newer_second (a b : SwitchControl)
    (b0 b1 : List Nat) (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some a)
    (h1 : readSwitchBank b1 = some b)
    (hg : a.generation < b.generation) :
    readSwitchControl (b0 ++ b1) = .valid b := by
  have hbad : ¬ a.generation > b.generation := by omega
  rw [readSwitchControl_two_banks a b b0 b1 h0len h0 h1,
    ite_eq_right hbad, ite_eq_left hg]

theorem readSwitchControl_equal_generation_torn (a b : SwitchControl)
    (b0 b1 : List Nat) (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some a)
    (h1 : readSwitchBank b1 = some b)
    (hg : a.generation = b.generation) :
    readSwitchControl (b0 ++ b1) = .torn := by
  have hbad : ¬ a.generation > b.generation := by omega
  have hbad2 : ¬ a.generation < b.generation := by omega
  rw [readSwitchControl_two_banks a b b0 b1 h0len h0 h1,
    ite_eq_right hbad, ite_eq_right hbad2]

def switchCorruptBank : List Nat := 1 :: List.replicate 15 0

theorem readSwitchBank_switchCorruptBank :
    readSwitchBank switchCorruptBank = none := by
  apply readSwitchBank_badMagic switchCorruptBank
  · decide
  · decide
  · decide

theorem readSwitchControl_torn_newest_falls_back_previous
    (old : SwitchControl) (b0 : List Nat)
    (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some old) :
    readSwitchControl (b0 ++ switchCorruptBank) = .valid old := by
  have hb0 : switchBankAt (b0 ++ switchCorruptBank) 0 = some old := by
    rw [switchBankAt_zero_append _ _ h0len, h0]
  have hb1 : switchBankAt (b0 ++ switchCorruptBank) 1 = none := by
    rw [switchBankAt_one_append _ _ h0len]
    exact readSwitchBank_switchCorruptBank
  unfold readSwitchControl
  rw [hb0, hb1]

theorem readSwitchControl_both_corrupt_torn :
    readSwitchControl (switchCorruptBank ++ switchCorruptBank) = .torn := by
  have hlen : switchCorruptBank.length = switchBankBytes := by
    simp [switchCorruptBank, switchBankBytes]
  have hb0 : switchBankAt (switchCorruptBank ++ switchCorruptBank) 0
      = none := by
    rw [switchBankAt_zero_append _ _ hlen, readSwitchBank_switchCorruptBank]
  have hb1 : switchBankAt (switchCorruptBank ++ switchCorruptBank) 1
      = none := by
    rw [switchBankAt_one_append _ _ hlen, readSwitchBank_switchCorruptBank]
  unfold readSwitchControl
  rw [hb0, hb1]
  have hz : allZero ((switchCorruptBank ++ switchCorruptBank).take switchBytes)
      = false := by
    decide
  have hz' : ¬ allZero ((switchCorruptBank ++ switchCorruptBank).take switchBytes)
      = true := by
    rw [hz]
    intro hh
    cases hh
  rw [ite_eq_right hz']

theorem readSwitchControl_short (bytes : List Nat)
    (hshort : bytes.length < switchBankBytes)
    (hnz : allZero bytes = false) :
    readSwitchControl bytes = .torn := by
  have hb0 : switchBankAt bytes 0 = none := by
    unfold switchBankAt
    simp only [Nat.zero_mul, List.drop_zero]
    unfold readSwitchBank
    rw [ite_eq_left hshort]
  have hb1 : switchBankAt bytes 1 = none := by
    unfold switchBankAt
    change readSwitchBank (bytes.drop switchBankBytes) = none
    have hdrop : bytes.drop switchBankBytes = [] :=
      List.drop_eq_nil_of_le (Nat.le_of_lt hshort)
    rw [hdrop]
    unfold readSwitchBank
    rw [ite_eq_left (by simp [switchBankBytes])]
  have htake : bytes.take switchBytes = bytes := by
    apply List.take_of_length_le
    have hb : switchBankBytes < switchBytes := by decide
    exact Nat.le_of_lt (Nat.lt_trans hshort hb)
  unfold readSwitchControl
  rw [hb0, hb1, htake]
  have hnz' : ¬ allZero bytes = true := by
    rw [hnz]
    intro hh
    cases hh
  rw [ite_eq_right hnz']

theorem chooseSwitchActive_valid (bytes : List Nat) (fallback : Nat)
    (c : SwitchControl) (h : readSwitchControl bytes = .valid c) :
    chooseSwitchActive bytes fallback = some c.active := by
  simp [chooseSwitchActive, h]

theorem chooseSwitchActive_empty_fallback (bytes : List Nat) (fallback : Nat)
    (h : readSwitchControl bytes = .empty) :
    chooseSwitchActive bytes fallback = some fallback := by
  simp [chooseSwitchActive, h]

theorem chooseSwitchActive_torn_none (bytes : List Nat) (fallback : Nat)
    (h : readSwitchControl bytes = .torn) :
    chooseSwitchActive bytes fallback = none := by
  simp [chooseSwitchActive, h]

theorem nextSwitchBank_blank :
    nextSwitchBank (List.replicate switchBytes 0) = some 0 := by
  have hsplit : List.replicate switchBytes 0 =
      List.replicate switchBankBytes 0
        ++ List.replicate switchBankBytes 0 := by
    decide
  rw [hsplit]
  have hb0 : switchBankAt (List.replicate switchBankBytes 0
      ++ List.replicate switchBankBytes 0) 0 = none := by
    rw [switchBankAt_zero_append _ _ (by simp)]
    exact readSwitchBank_zero16
  have hb1 : switchBankAt (List.replicate switchBankBytes 0
      ++ List.replicate switchBankBytes 0) 1 = none := by
    rw [switchBankAt_one_append _ _ (by simp)]
    exact readSwitchBank_zero16
  unfold nextSwitchBank
  rw [hb0, hb1]

theorem nextSwitchBank_first_only (c : SwitchControl) (bs : List Nat)
    (hlen : bs.length = switchBankBytes)
    (hread : readSwitchBank bs = some c) :
    nextSwitchBank (bs ++ List.replicate switchBankBytes 0) = some 1 := by
  have hb0 : switchBankAt (bs ++ List.replicate switchBankBytes 0) 0
      = some c := by
    rw [switchBankAt_zero_append _ _ hlen, hread]
  have hb1 : switchBankAt (bs ++ List.replicate switchBankBytes 0) 1
      = none := by
    rw [switchBankAt_one_append _ _ hlen]
    exact readSwitchBank_zero16
  unfold nextSwitchBank
  rw [hb0, hb1]

theorem nextSwitchBank_second_only (c : SwitchControl) (bs : List Nat)
    (hread : readSwitchBank bs = some c) :
    nextSwitchBank (List.replicate switchBankBytes 0 ++ bs) = some 0 := by
  have hb0 : switchBankAt (List.replicate switchBankBytes 0 ++ bs) 0
      = none := by
    rw [switchBankAt_zero_append _ _ (by simp)]
    exact readSwitchBank_zero16
  have hb1 : switchBankAt (List.replicate switchBankBytes 0 ++ bs) 1
      = some c := by
    rw [switchBankAt_one_append _ _ (by simp)]
    exact hread
  unfold nextSwitchBank
  rw [hb0, hb1]

theorem nextSwitchBank_newer_first (a b : SwitchControl)
    (b0 b1 : List Nat) (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some a)
    (h1 : readSwitchBank b1 = some b)
    (hg : a.generation > b.generation) :
    nextSwitchBank (b0 ++ b1) = some 1 := by
  have hb0 : switchBankAt (b0 ++ b1) 0 = some a := by
    rw [switchBankAt_zero_append _ _ h0len, h0]
  have hb1 : switchBankAt (b0 ++ b1) 1 = some b := by
    rw [switchBankAt_one_append _ _ h0len]
    exact h1
  unfold nextSwitchBank
  rw [hb0, hb1]
  dsimp only
  rw [ite_eq_left hg]

theorem nextSwitchBank_newer_second (a b : SwitchControl)
    (b0 b1 : List Nat) (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some a)
    (h1 : readSwitchBank b1 = some b)
    (hg : a.generation < b.generation) :
    nextSwitchBank (b0 ++ b1) = some 0 := by
  have hb0 : switchBankAt (b0 ++ b1) 0 = some a := by
    rw [switchBankAt_zero_append _ _ h0len, h0]
  have hb1 : switchBankAt (b0 ++ b1) 1 = some b := by
    rw [switchBankAt_one_append _ _ h0len]
    exact h1
  have hbad : ¬ a.generation > b.generation := by omega
  unfold nextSwitchBank
  rw [hb0, hb1]
  dsimp only
  rw [ite_eq_right hbad, ite_eq_left hg]

theorem nextSwitchBank_equal_none (a b : SwitchControl)
    (b0 b1 : List Nat) (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some a)
    (h1 : readSwitchBank b1 = some b)
    (hg : a.generation = b.generation) :
    nextSwitchBank (b0 ++ b1) = none := by
  have hb0 : switchBankAt (b0 ++ b1) 0 = some a := by
    rw [switchBankAt_zero_append _ _ h0len, h0]
  have hb1 : switchBankAt (b0 ++ b1) 1 = some b := by
    rw [switchBankAt_one_append _ _ h0len]
    exact h1
  have hbad : ¬ a.generation > b.generation := by omega
  have hbad2 : ¬ a.generation < b.generation := by omega
  unfold nextSwitchBank
  rw [hb0, hb1]
  dsimp only
  rw [ite_eq_right hbad, ite_eq_right hbad2]

theorem nextSwitchBank_valid (bytes : List Nat)
    (current : SwitchControl)
    (h : readSwitchControl bytes = .valid current) :
    ∃ slot, nextSwitchBank bytes = some slot ∧
      (slot = 0 ∨ slot = 1) ∧
      switchBankAt bytes (1 - slot) = some current := by
  unfold readSwitchControl at h
  cases h0 : switchBankAt bytes 0 with
  | none =>
      cases h1 : switchBankAt bytes 1 with
      | none =>
          simp only [h0, h1] at h
          split at h <;> cases h
      | some c1 =>
          simp only [h0, h1] at h
          injection h with hc
          subst hc
          refine ⟨0, ?_, Or.inl rfl, ?_⟩
          · unfold nextSwitchBank
            rw [h0, h1]
          · simpa only [Nat.sub_zero] using h1
  | some c0 =>
      cases h1 : switchBankAt bytes 1 with
      | none =>
          simp only [h0, h1] at h
          injection h with hc
          subst hc
          refine ⟨1, ?_, Or.inr rfl, ?_⟩
          · unfold nextSwitchBank
            rw [h0, h1]
          · simpa using h0
      | some c1 =>
          simp only [h0, h1] at h
          by_cases hgt : c0.generation > c1.generation
          · rw [ite_eq_left hgt] at h
            injection h with hc
            subst hc
            refine ⟨1, ?_, Or.inr rfl, ?_⟩
            · unfold nextSwitchBank
              rw [h0, h1]
              dsimp only
              rw [ite_eq_left hgt]
            · simpa using h0
          · by_cases hlt : c0.generation < c1.generation
            · rw [ite_eq_right hgt, ite_eq_left hlt] at h
              injection h with hc
              subst hc
              refine ⟨0, ?_, Or.inl rfl, ?_⟩
              · unfold nextSwitchBank
                rw [h0, h1]
                dsimp only
                rw [ite_eq_right hgt, ite_eq_left hlt]
              · simpa only [Nat.sub_zero] using h1
            · rw [ite_eq_right hgt, ite_eq_right hlt] at h
              cases h

theorem readSwitchControl_empty_banks (bytes : List Nat)
    (h : readSwitchControl bytes = .empty) :
    switchBankAt bytes 0 = none ∧ switchBankAt bytes 1 = none := by
  unfold readSwitchControl at h
  cases h0 : switchBankAt bytes 0 with
  | none =>
      cases h1 : switchBankAt bytes 1 with
      | none => exact ⟨rfl, rfl⟩
      | some c1 =>
          simp only [h0, h1] at h
          cases h
  | some c0 =>
      cases h1 : switchBankAt bytes 1 with
      | none =>
          simp only [h0, h1] at h
          cases h
      | some c1 =>
          simp only [h0, h1] at h
          split at h
          · cases h
          · split at h
            · cases h
            · cases h

theorem publishSwitchBank_invalid (bytes : List Nat) (index : Nat)
    (c : SwitchControl) (h : encodeSwitchBank c = none) :
    publishSwitchBank bytes index c = none := by
  simp [publishSwitchBank, h]

theorem publishSwitchBank_bank0_preserves (bytes : List Nat)
    (c : SwitchControl) (bank : List Nat)
    (henc : encodeSwitchBank c = some bank) :
    publishSwitchBank bytes 0 c =
      some (bank ++ bytes.drop switchBankBytes) ∧
    (bank ++ bytes.drop switchBankBytes).take switchBankBytes = bank ∧
    (bank ++ bytes.drop switchBankBytes).drop switchBankBytes
      = bytes.drop switchBankBytes := by
  have hlen := encodeSwitchBank_length c bank henc
  constructor
  · simp [publishSwitchBank, henc, replaceSwitchBank]
  · constructor
    · have hle : switchBankBytes ≤ bank.length := Nat.le_of_eq hlen.symm
      rw [List.take_append_of_le_length hle,
        List.take_of_length_le (Nat.le_of_eq hlen)]
    · have hdropLen : bank.drop switchBankBytes = [] := by
        rw [show switchBankBytes = bank.length from hlen.symm, List.drop_length]
      rw [List.drop_append_of_le_length (Nat.le_of_eq hlen.symm), hdropLen]
      simp

theorem publishSwitchBank_bank1_preserves (bytes : List Nat)
    (c : SwitchControl) (bank : List Nat)
    (henc : encodeSwitchBank c = some bank)
    (hlenBytes : switchBankBytes ≤ bytes.length) :
    publishSwitchBank bytes 1 c =
      some (bytes.take switchBankBytes ++ bank) ∧
    (bytes.take switchBankBytes ++ bank).take switchBankBytes
      = bytes.take switchBankBytes ∧
    (bytes.take switchBankBytes ++ bank).drop switchBankBytes = bank := by
  have htakeLen : (bytes.take switchBankBytes).length = switchBankBytes := by
    rw [List.length_take, Nat.min_eq_left hlenBytes]
  constructor
  · simp [publishSwitchBank, henc, replaceSwitchBank]
  · constructor
    · rw [List.take_append_of_le_length (Nat.le_of_eq htakeLen.symm),
        List.take_take, Nat.min_self]
    · have hdropLen : (bytes.take switchBankBytes).drop switchBankBytes = [] := by
        have h := List.drop_length (l := bytes.take switchBankBytes)
        rw [htakeLen] at h
        exact h
      rw [List.drop_append_of_le_length (Nat.le_of_eq htakeLen.symm), hdropLen]
      simp

theorem readSwitchBank_take_prefix (bytes : List Nat)
    (hlen : switchBankBytes ≤ bytes.length) :
    readSwitchBank bytes = readSwitchBank (bytes.take switchBankBytes) := by
  unfold readSwitchBank
  have htakeLen : (bytes.take switchBankBytes).length = switchBankBytes := by
    rw [List.length_take, Nat.min_eq_left hlen]
  have hshortT : ¬ (bytes.take switchBankBytes).length < switchBankBytes := by
    rw [htakeLen]
    exact Nat.lt_irrefl switchBankBytes
  rw [ite_eq_right (Nat.not_lt.mpr hlen), ite_eq_right hshortT,
    List.take_take, Nat.min_self]

theorem publishSwitchBank_other_unchanged (bytes : List Nat) (index : Nat)
    (c : SwitchControl) (out : List Nat)
    (hlenBytes : bytes.length = switchBytes)
    (hidx : index = 0 ∨ index = 1)
    (hp : publishSwitchBank bytes index c = some out) :
    switchBankAt out (1 - index) = switchBankAt bytes (1 - index) := by
  rcases hidx with rfl | rfl
  · change switchBankAt out 1 = switchBankAt bytes 1
    unfold publishSwitchBank at hp
    cases henc : encodeSwitchBank c with
    | none =>
        rw [henc] at hp
        cases hp
    | some bank =>
        rw [henc] at hp
        unfold replaceSwitchBank at hp
        simp only [Option.some.injEq] at hp
        subst out
        have hbank := encodeSwitchBank_length c bank henc
        change switchBankAt (bank ++ bytes.drop switchBankBytes) 1
          = switchBankAt bytes 1
        unfold switchBankAt
        have hdrop : (bank ++ bytes.drop switchBankBytes).drop (1 * switchBankBytes)
            = bytes.drop switchBankBytes := by
          have hstart : 1 * switchBankBytes = bank.length := by
            rw [hbank]
            rfl
          rw [hstart, List.drop_append_of_le_length (Nat.le_refl bank.length),
            List.drop_length]
          simp
        rw [hdrop]
        have hmul : 1 * switchBankBytes = switchBankBytes := by decide
        rw [hmul]
  · change switchBankAt out 0 = switchBankAt bytes 0
    unfold publishSwitchBank at hp
    cases henc : encodeSwitchBank c with
    | none =>
        rw [henc] at hp
        cases hp
    | some bank =>
        rw [henc] at hp
        unfold replaceSwitchBank at hp
        simp only [Option.some.injEq] at hp
        subst out
        have htakeLen : (bytes.take switchBankBytes).length = switchBankBytes := by
          have hlenGe : switchBankBytes ≤ bytes.length := by
            rw [hlenBytes]
            decide
          rw [List.length_take, Nat.min_eq_left hlenGe]
        have hlenGe : switchBankBytes ≤ bytes.length := by
          rw [hlenBytes]
          decide
        change switchBankAt (bytes.take switchBankBytes ++ bank) 0
          = switchBankAt bytes 0
        unfold switchBankAt
        simp only [Nat.zero_mul, List.drop_zero]
        rw [readSwitchBank_prefix (bytes.take switchBankBytes) bank htakeLen]
        rw [← readSwitchBank_take_prefix bytes hlenGe]

theorem publishSwitchBank_readback
    (bytes : List Nat) (index : Nat) (c : SwitchControl) (bank : List Nat)
    (hlen : bytes.length = switchBytes)
    (hidx : index = 0 ∨ index = 1)
    (henc : encodeSwitchBank c = some bank)
    (hg : c.generation < 2 ^ 32)
    (hother : switchBankAt bytes (1 - index) = none ∨
      ∃ old, switchBankAt bytes (1 - index) = some old ∧
        old.generation < c.generation) :
    ∃ out, publishSwitchBank bytes index c = some out ∧
      readSwitchControl out = .valid c := by
  have hlenBank := encodeSwitchBank_length c bank henc
  have hreadEnc : readSwitchBank bank = some c :=
    readSwitchBank_encode c bank henc hg
  have hlenGe : switchBankBytes ≤ bytes.length := by
    rw [hlen]
    decide
  have htakeLen : (bytes.take switchBankBytes).length = switchBankBytes := by
    rw [List.length_take, Nat.min_eq_left hlenGe]
  rcases hidx with rfl | rfl
  · have hother1 : switchBankAt bytes 1 = none ∨
        ∃ old, switchBankAt bytes 1 = some old ∧ old.generation < c.generation := by
      simpa using hother
    refine ⟨bank ++ bytes.drop switchBankBytes, ?_, ?_⟩
    · simp [publishSwitchBank, henc, replaceSwitchBank]
    · have hout0 : switchBankAt (bank ++ bytes.drop switchBankBytes) 0
          = some c := by
        unfold switchBankAt
        simp only [Nat.zero_mul, List.drop_zero]
        rw [readSwitchBank_prefix bank (bytes.drop switchBankBytes) hlenBank,
          hreadEnc]
      have hout1 : switchBankAt (bank ++ bytes.drop switchBankBytes) 1
          = switchBankAt bytes 1 := by
        unfold switchBankAt
        have hdrop : (bank ++ bytes.drop switchBankBytes).drop (1 * switchBankBytes)
            = bytes.drop switchBankBytes := by
          have hstart : 1 * switchBankBytes = bank.length := by
            rw [hlenBank]
            rfl
          rw [hstart, List.drop_append_of_le_length (Nat.le_refl bank.length),
            List.drop_length]
          simp
        rw [hdrop]
        have hmul : 1 * switchBankBytes = switchBankBytes := by decide
        rw [hmul]
      unfold readSwitchControl
      rw [hout0, hout1]
      rcases hother1 with hn | ⟨old, hold, hlt⟩
      · rw [hn]
      · rw [hold]
        dsimp only
        have hgt : c.generation > old.generation := by omega
        rw [ite_eq_left hgt]
  · have hother0 : switchBankAt bytes 0 = none ∨
        ∃ old, switchBankAt bytes 0 = some old ∧ old.generation < c.generation := by
      simpa using hother
    refine ⟨bytes.take switchBankBytes ++ bank, ?_, ?_⟩
    · simp [publishSwitchBank, henc, replaceSwitchBank]
    · have hout1 : switchBankAt (bytes.take switchBankBytes ++ bank) 1
          = some c := by
        unfold switchBankAt
        have hdrop : (bytes.take switchBankBytes ++ bank).drop (1 * switchBankBytes)
            = bank := by
          have hstart : 1 * switchBankBytes = (bytes.take switchBankBytes).length := by
            rw [htakeLen]
            rfl
          rw [hstart, List.drop_append_of_le_length (Nat.le_refl _),
            List.drop_length]
          simp
        rw [hdrop, hreadEnc]
      have hout0 : switchBankAt (bytes.take switchBankBytes ++ bank) 0
          = switchBankAt bytes 0 := by
        unfold switchBankAt
        simp only [Nat.zero_mul, List.drop_zero]
        rw [readSwitchBank_prefix (bytes.take switchBankBytes) bank htakeLen]
        rw [← readSwitchBank_take_prefix bytes hlenGe]
      unfold readSwitchControl
      rw [hout0, hout1]
      rcases hother0 with hn | ⟨old, hold, hlt⟩
      · rw [hn]
      · rw [hold]
        dsimp only
        have hbad : ¬ old.generation > c.generation := by omega
        have hlt' : old.generation < c.generation := hlt
        rw [ite_eq_right hbad, ite_eq_left hlt']

theorem readSwitchBank_some_props (bs : List Nat) (c : SwitchControl)
    (h : readSwitchBank bs = some c) :
    c.active ≤ 1 ∧ c.previous ≤ 1 ∧ c.active ≠ c.previous ∧
      c.generation ≠ 0 := by
  unfold readSwitchBank at h
  split at h
  · cases h
  · unfold decodeSwitchBank at h
    split at h
    · cases h
    · split at h
      · cases h
      · split at h
        · cases h
        · split at h
          · cases h
          · rename_i hfield
            injection h with hc
            subst hc
            obtain ⟨h1, h2, h3, h4⟩ := by
              simp only [not_or] at hfield
              exact hfield
            refine ⟨?_, ?_, ?_, ?_⟩
            · simpa using Nat.le_of_not_gt h1
            · simpa using Nat.le_of_not_gt h2
            · simpa using h3
            · simpa using h4

theorem switchOther_le_one (slot : Nat) (h : slot ≤ 1) :
    (slot ^^^ 1) ≤ 1 := by
  have hs : slot = 0 ∨ slot = 1 :=
    (Nat.le_one_iff_eq_zero_or_eq_one).mp h
  rcases hs with rfl | rfl <;> decide

theorem switchOther_ne (slot : Nat) (h : slot ≤ 1) :
    (slot ^^^ 1) ≠ slot := by
  have hs : slot = 0 ∨ slot = 1 :=
    (Nat.le_one_iff_eq_zero_or_eq_one).mp h
  rcases hs with rfl | rfl <;> decide

theorem compactAndPublish_badActiveSlot
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (control : List Nat)
    (activeSlot generation : Nat) (hactive : activeSlot > 1) :
    compactAndPublishModel source sourceHeader targetBytes
        control activeSlot generation
      = .err .badHeader control := by
  have hplan : planSwitchPublish control activeSlot generation
      = .error .badHeader := by
    unfold planSwitchPublish
    rw [ite_eq_left hactive]
  unfold compactAndPublishModel publishAfterCompact
  rw [hplan]

theorem compactAndPublish_torn
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (control : List Nat)
    (activeSlot generation : Nat)
    (h : readSwitchControl control = .torn) :
    compactAndPublishModel source sourceHeader targetBytes
        control activeSlot generation
      = .err .badHeader control := by
  have hplan : planSwitchPublish control activeSlot generation
      = .error .badHeader := by
    unfold planSwitchPublish
    by_cases ha : activeSlot > 1
    · rw [ite_eq_left ha]
    · rw [ite_eq_right ha]
      simp [h]
  unfold compactAndPublishModel publishAfterCompact
  rw [hplan]

theorem compactAndPublish_generationNotIncreasing
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (control : List Nat)
    (activeSlot generation : Nat) (current : SwitchControl)
    (hactive : ¬ activeSlot > 1)
    (hread : readSwitchControl control = .valid current)
    (hle : generation ≤ current.generation) :
    compactAndPublishModel source sourceHeader targetBytes
        control activeSlot generation
      = .err .badSequence control := by
  have hplan : planSwitchPublish control activeSlot generation
      = .error .badSequence := by
    unfold planSwitchPublish
    rw [ite_eq_right hactive]
    simp [hread, hle]
  unfold compactAndPublishModel publishAfterCompact
  rw [hplan]

theorem compactAndPublish_compactError
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (control : List Nat)
    (activeSlot generation : Nat) (e : LogErr)
    (current : SwitchControl)
    (hplan : ∃ plan,
      planSwitchPublish control activeSlot generation = .ok plan)
    (hread : readSwitchControl control = .valid current)
    (hcompact : compactLogModel source sourceHeader targetBytes = .error e) :
    compactAndPublishModel source sourceHeader targetBytes
        control activeSlot generation
      = .err (.compact e) control ∧
    chooseSwitchActive control 0 = some current.active := by
  constructor
  · obtain ⟨plan, hplan⟩ := hplan
    unfold compactAndPublishModel publishAfterCompact
    rw [hplan]
    dsimp only
    rw [hcompact]
  · exact chooseSwitchActive_valid control 0 current hread

def switchTornHeader : SegmentHeader :=
  { serviceName := 1, instanceEpoch := 1, segmentBytes := 36 }

def switchTornTail : List Nat := [0x50, 0x57, 0x4C, 0x47]

def switchTornBytes : List Nat :=
  encodeSegmentHeader switchTornHeader ++ switchTornTail

theorem switchRescan_tornBytes :
    switchRescan switchTornBytes =
      .ok { records := 0, used := 0, lastSeq := none, tail := true } := by
  have hparse : parseHeader segmentHeaderCrcOk switchTornBytes
      = .ok switchTornHeader := by
    unfold switchTornBytes
    exact parseHeader_encode_prefix switchTornHeader switchTornTail
      (by decide) (by decide) (by decide) (by decide)
  have hlen : switchTornBytes.length = 36 := by
    unfold switchTornBytes switchTornTail
    rw [List.length_append, encodeSegmentHeader_length]
    rfl
  have hdrop : switchTornBytes.drop 32 = switchTornTail := by
    unfold switchTornBytes
    rw [show 32 = (encodeSegmentHeader switchTornHeader).length from
      (encodeSegmentHeader_length switchTornHeader).symm]
    exact List.drop_left
  have harea : recordArea switchTornHeader.segmentBytes switchTornBytes
      = switchTornTail := by
    unfold recordArea
    have htake : switchTornBytes.take 36 = switchTornBytes :=
      List.take_of_length_le (Nat.le_of_eq hlen)
    rw [show switchTornHeader.segmentBytes = 36 from rfl, htake,
      show segmentHeaderBytes = 32 from rfl, hdrop]
  have hcls : classify recordCrcOk switchTornTail = .short := by
    apply classify_short_of
    · simp [switchTornTail]
    · decide
    · decide
  unfold switchRescan
  rw [hparse]
  dsimp only
  have hnotshort : ¬ switchTornBytes.length < switchTornHeader.segmentBytes := by
    rw [hlen]
    decide
  rw [ite_eq_right hnotshort]
  rw [harea,
    scanAux_short recordCrcOk (fun _ => true) 0 0 none switchTornTail hcls]

theorem compactAndPublish_tailTruncated_rejected
    (control : List Nat) (activeSlot generation : Nat) (log : RqLog)
    (info : ScanInfo)
    (hplan : ∃ plan,
      planSwitchPublish control activeSlot generation = .ok plan)
    (hrescan : switchRescan log.st.bytes = .ok info)
    (htail : info.tail = true) :
    publishAfterCompact control activeSlot generation (.ok log)
      = .err .corruptTail control := by
  obtain ⟨plan, hplan⟩ := hplan
  unfold publishAfterCompact
  rw [hplan]
  dsimp only
  rw [hrescan]
  dsimp only
  rw [ite_eq_left htail]

theorem compactAndPublish_tailTruncated_rejected_example
    (control : List Nat) (activeSlot generation : Nat)
    (hplan : ∃ plan,
      planSwitchPublish control activeSlot generation = .ok plan) :
    publishAfterCompact control activeSlot generation
        (.ok { capacity := 36
               st := { bytes := switchTornBytes, used := 32, nextSeq := 1 }
               epoch := 1
               table := []
               acks := []
               recs := [] })
      = .err .corruptTail control := by
  exact compactAndPublish_tailTruncated_rejected control activeSlot generation
    _ _ hplan switchRescan_tornBytes rfl

theorem compactAndPublish_empty_publishes
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (activeSlot generation : Nat)
    (log : RqLog) (info : ScanInfo)
    (hactive : activeSlot ≤ 1) (hgen0 : generation ≠ 0)
    (hgen32 : generation < 2 ^ 32)
    (hcompact : compactLogModel source sourceHeader targetBytes = .ok log)
    (hrescan : switchRescan log.st.bytes = .ok info)
    (htail : info.tail = false) :
    ∃ plan out bank,
      planSwitchPublish (List.replicate switchBytes 0)
          activeSlot generation = .ok plan ∧
      plan.targetBank = 0 ∧ plan.previous = activeSlot ^^^ 1 ∧
      encodeSwitchBank { active := activeSlot, previous := activeSlot ^^^ 1, generation := generation } = some bank ∧
      compactAndPublishModel source sourceHeader targetBytes
          (List.replicate switchBytes 0) activeSlot generation = .ok log out ∧
      switchBankAt out 0 = some { active := activeSlot, previous := activeSlot ^^^ 1, generation := generation } ∧
      switchBankAt out 1 = none ∧
      readSwitchControl out = .valid { active := activeSlot, previous := activeSlot ^^^ 1, generation := generation } ∧
      chooseSwitchActive out 0 = some activeSlot := by
  let newC : SwitchControl := { active := activeSlot, previous := activeSlot ^^^ 1, generation := generation }
  have hblankRead : readSwitchControl (List.replicate switchBytes 0)
      = .empty := readSwitchControl_blank
  have hactiveNot : ¬ activeSlot > 1 := by omega
  have hplan : planSwitchPublish (List.replicate switchBytes 0)
      activeSlot generation = .ok { targetBank := 0, previous := activeSlot ^^^ 1 } := by
    unfold planSwitchPublish
    rw [ite_eq_right hactiveNot]
    simp [hblankRead]
  have hnotbad : ¬ switchControlBad newC := by
    unfold switchControlBad
    dsimp only [newC]
    rintro (h1 | h2 | h3 | h4)
    · omega
    · have := switchOther_le_one activeSlot hactive
      omega
    · exact switchOther_ne activeSlot hactive h3.symm
    · exact hgen0 h4
  have henc : encodeSwitchBank newC =
      some (encodeSwitchBankBase newC
        ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4) := by
    unfold encodeSwitchBank
    rw [ite_eq_right hnotbad]
  have hbankLen : (encodeSwitchBankBase newC
      ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4).length
      = switchBankBytes := encodeSwitchBank_length newC _ henc
  have hreadNew : readSwitchBank (encodeSwitchBankBase newC
      ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4) = some newC :=
    readSwitchBank_encode newC _ henc hgen32
  have hdropZero : (List.replicate switchBytes 0).drop switchBankBytes
      = List.replicate switchBankBytes 0 := by decide
  let out : List Nat :=
    (encodeSwitchBankBase newC
      ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4)
      ++ List.replicate switchBankBytes 0
  have hpublish : publishSwitchBank (List.replicate switchBytes 0) 0 newC
      = some out := by
    simp [publishSwitchBank, replaceSwitchBank, henc, hdropZero, out]
  have hout0 : switchBankAt out 0 = some newC := by
    unfold switchBankAt
    simp only [Nat.zero_mul, List.drop_zero]
    unfold out
    rw [readSwitchBank_prefix _ (List.replicate switchBankBytes 0) hbankLen]
    exact hreadNew
  have hout1 : switchBankAt out 1 = none := by
    unfold switchBankAt
    have hdrop : out.drop (1 * switchBankBytes)
        = List.replicate switchBankBytes 0 := by
      unfold out
      have hstart : 1 * switchBankBytes = (encodeSwitchBankBase newC
          ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4).length := by
        rw [hbankLen]
        rfl
      rw [hstart, List.drop_append_of_le_length (Nat.le_refl _),
        List.drop_length]
      simp
    rw [hdrop]
    exact readSwitchBank_zero16
  have hreadOut : readSwitchControl out = .valid newC := by
    have h1 := readSwitchControl_one_bank_first newC
      (encodeSwitchBankBase newC
        ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4)
      hbankLen hreadNew
    simpa [out] using h1
  have hmodel : compactAndPublishModel source sourceHeader targetBytes
      (List.replicate switchBytes 0) activeSlot generation
      = .ok log out := by
    unfold compactAndPublishModel publishAfterCompact
    rw [hcompact, hplan]
    dsimp only
    rw [hrescan]
    dsimp only
    have htail' : ¬ info.tail = true := by
      rw [htail]
      intro hh
      cases hh
    rw [ite_eq_right htail']
    change (match publishSwitchBank (List.replicate switchBytes 0) 0 newC with
      | none => SwitchPublishOut.err SwitchErr.badHeader (List.replicate switchBytes 0)
      | some next => SwitchPublishOut.ok log next) = .ok log out
    rw [hpublish]
  have hchoose : chooseSwitchActive out 0 = some activeSlot := by
    have := chooseSwitchActive_valid out 0 newC hreadOut
    simpa [newC] using this
  exact ⟨{ targetBank := 0, previous := activeSlot ^^^ 1 }, out,
    encodeSwitchBankBase newC
      ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4,
    hplan, rfl, rfl, henc, hmodel,
    by simpa [newC] using hout0, hout1,
    by simpa [newC] using hreadOut, hchoose⟩

theorem compactAndPublish_zeroGeneration_rejected
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (activeSlot : Nat)
    (log : RqLog) (info : ScanInfo)
    (hactive : activeSlot ≤ 1)
    (hcompact : compactLogModel source sourceHeader targetBytes = .ok log)
    (hrescan : switchRescan log.st.bytes = .ok info)
    (htail : info.tail = false) :
    compactAndPublishModel source sourceHeader targetBytes
        (List.replicate switchBytes 0) activeSlot 0
      = .err .badHeader (List.replicate switchBytes 0) := by
  have hblankRead : readSwitchControl (List.replicate switchBytes 0)
      = .empty := readSwitchControl_blank
  have hactiveNot : ¬ activeSlot > 1 := by omega
  have hplan : planSwitchPublish (List.replicate switchBytes 0)
      activeSlot 0 = .ok { targetBank := 0, previous := activeSlot ^^^ 1 } := by
    unfold planSwitchPublish
    rw [ite_eq_right hactiveNot]
    simp [hblankRead]
  have hbadEnc : encodeSwitchBank { active := activeSlot, previous := activeSlot ^^^ 1, generation := 0 } = none :=
    encodeSwitchBank_rejects_zero_generation _ rfl
  unfold compactAndPublishModel publishAfterCompact
  rw [hcompact, hplan]
  dsimp only
  rw [hrescan]
  dsimp only
  have htail' : ¬ info.tail = true := by
    rw [htail]
    intro hh
    cases hh
  rw [ite_eq_right htail']
  change (match publishSwitchBank (List.replicate switchBytes 0) 0
      { active := activeSlot, previous := activeSlot ^^^ 1, generation := 0 } with
    | none => SwitchPublishOut.err SwitchErr.badHeader (List.replicate switchBytes 0)
    | some next => SwitchPublishOut.ok log next)
    = .err .badHeader (List.replicate switchBytes 0)
  rw [publishSwitchBank_invalid _ 0 _ hbadEnc]

theorem compactAndPublish_valid_publishes
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (control : List Nat)
    (activeSlot generation : Nat) (log : RqLog) (info : ScanInfo)
    (current : SwitchControl)
    (hlenControl : control.length = switchBytes)
    (hread : readSwitchControl control = .valid current)
    (hgenGt : generation > current.generation)
    (hactive : activeSlot ≤ 1)
    (hactiveNe : activeSlot ≠ current.active)
    (hgen32 : generation < 2 ^ 32)
    (hcompact : compactLogModel source sourceHeader targetBytes = .ok log)
    (hrescan : switchRescan log.st.bytes = .ok info)
    (htail : info.tail = false) :
    ∃ plan slot out bank,
      nextSwitchBank control = some slot ∧
      (slot = 0 ∨ slot = 1) ∧
      planSwitchPublish control activeSlot generation = .ok plan ∧
      plan.targetBank = slot ∧
      plan.previous = current.active ∧
      encodeSwitchBank { active := activeSlot, previous := current.active, generation := generation } = some bank ∧
      compactAndPublishModel source sourceHeader targetBytes
          control activeSlot generation = .ok log out ∧
      readSwitchControl out = .valid { active := activeSlot, previous := current.active, generation := generation } ∧
      chooseSwitchActive out 0 = some activeSlot ∧
      switchBankAt out (1 - slot) = switchBankAt control (1 - slot) ∧
      switchBankAt out (1 - slot) = some current := by
  obtain ⟨slot, hnext, hslot, hbankcur⟩ :=
    nextSwitchBank_valid control current hread
  let newC : SwitchControl := { active := activeSlot, previous := current.active, generation := generation }
  have hcurProps : current.active ≤ 1 ∧ current.previous ≤ 1 ∧
      current.active ≠ current.previous ∧ current.generation ≠ 0 := by
    apply readSwitchBank_some_props
    simpa [switchBankAt] using hbankcur
  have hcurActiveLe : current.active ≤ 1 := hcurProps.1
  have hactiveNot : ¬ activeSlot > 1 := by omega
  have hnotle : ¬ generation ≤ current.generation := by omega
  have hplan : planSwitchPublish control activeSlot generation
      = .ok { targetBank := slot, previous := current.active } := by
    unfold planSwitchPublish
    rw [ite_eq_right hactiveNot, hread]
    dsimp only
    rw [ite_eq_right hnotle, hnext]
  have hgenNe : generation ≠ 0 := by omega
  have hnotbad : ¬ switchControlBad newC := by
    unfold switchControlBad
    dsimp only [newC]
    rintro (h1 | h2 | h3 | h4)
    · omega
    · omega
    · exact hactiveNe h3
    · exact hgenNe h4
  have henc : encodeSwitchBank newC =
      some (encodeSwitchBankBase newC
        ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4) := by
    unfold encodeSwitchBank
    rw [ite_eq_right hnotbad]
  have hother : switchBankAt control (1 - slot) = none ∨
      ∃ old, switchBankAt control (1 - slot) = some old ∧
        old.generation < newC.generation :=
    Or.inr ⟨current, hbankcur, by simpa [newC] using hgenGt⟩
  obtain ⟨out, hpublish, hreadOut⟩ :=
    publishSwitchBank_readback control slot newC _
      hlenControl hslot henc hgen32 hother
  have hpres : switchBankAt out (1 - slot)
      = switchBankAt control (1 - slot) :=
    publishSwitchBank_other_unchanged control slot newC out
      hlenControl hslot hpublish
  have hpresCur : switchBankAt out (1 - slot) = some current := by
    rw [hpres]
    exact hbankcur
  have hmodel : compactAndPublishModel source sourceHeader targetBytes
      control activeSlot generation = .ok log out := by
    unfold compactAndPublishModel publishAfterCompact
    rw [hcompact, hplan]
    dsimp only
    rw [hrescan]
    dsimp only
    have htail' : ¬ info.tail = true := by
      rw [htail]
      intro hh
      cases hh
    rw [ite_eq_right htail']
    change (match publishSwitchBank control slot newC with
      | none => SwitchPublishOut.err SwitchErr.badHeader control
      | some next => SwitchPublishOut.ok log next) = .ok log out
    rw [hpublish]
  have hchoose : chooseSwitchActive out 0 = some activeSlot := by
    have := chooseSwitchActive_valid out 0 newC hreadOut
    simpa [newC] using this
  exact ⟨{ targetBank := slot, previous := current.active }, slot,
    out, encodeSwitchBankBase newC
      ++ leBytes (crc32c (encodeSwitchBankBase newC)) 4,
    hnext, hslot, hplan, rfl, rfl, henc, hmodel,
    by simpa [newC] using hreadOut, hchoose, hpres, hpresCur⟩

theorem publishSwitchBank_two_banks_newest_wins
    (c1 c2 : SwitchControl) (b1 b2 : List Nat)
    (h1 : encodeSwitchBank c1 = some b1)
    (h2 : encodeSwitchBank c2 = some b2)
    (h1g : c1.generation < 2 ^ 32)
    (h2g : c2.generation < 2 ^ 32)
    (hg : c1.generation < c2.generation) :
    ∃ out1 out2,
      publishSwitchBank (List.replicate switchBytes 0) 0 c1 = some out1 ∧
      publishSwitchBank out1 1 c2 = some out2 ∧
      readSwitchControl out1 = .valid c1 ∧
      readSwitchControl out2 = .valid c2 ∧
      out2 = b1 ++ b2 := by
  have hb1len := encodeSwitchBank_length c1 b1 h1
  have hread1 := readSwitchBank_encode c1 b1 h1 h1g
  have hread2 := readSwitchBank_encode c2 b2 h2 h2g
  have hdropZero : (List.replicate switchBytes 0).drop switchBankBytes
      = List.replicate switchBankBytes 0 := by decide
  let out1 : List Nat := b1 ++ List.replicate switchBankBytes 0
  let out2 : List Nat := b1 ++ b2
  have hp1 : publishSwitchBank (List.replicate switchBytes 0) 0 c1
      = some out1 := by
    simp [publishSwitchBank, replaceSwitchBank, h1, hdropZero, out1]
  have hp2 : publishSwitchBank out1 1 c2 = some out2 := by
    simp [publishSwitchBank, replaceSwitchBank, h2, out1, out2]
    rw [List.take_append_of_le_length (Nat.le_of_eq hb1len.symm),
      List.take_of_length_le (Nat.le_of_eq hb1len)]
  have hreadOut1 : readSwitchControl out1 = .valid c1 := by
    unfold out1
    exact readSwitchControl_one_bank_first c1 b1 hb1len hread1
  have hreadOut2 : readSwitchControl out2 = .valid c2 := by
    unfold out2
    have h2a := readSwitchControl_two_banks c1 c2 b1 b2 hb1len
      hread1 hread2
    have hbad : ¬ c1.generation > c2.generation := by omega
    rw [h2a, ite_eq_right hbad, ite_eq_left hg]
  exact ⟨out1, out2, hp1, hp2, hreadOut1, hreadOut2, rfl⟩

theorem attachLogModel_fields (header : SegmentHeader) (st : WriterState)
    (requests : List RawRec) (log : RqLog)
    (h : attachLogModel header st requests = .ok log) :
    log.st = st ∧ log.recs = requests ∧
      log.capacity = header.segmentBytes := by
  unfold attachLogModel at h
  cases hr : restoreModel header.instanceEpoch requests with
  | error e =>
      rw [hr] at h
      cases h
  | ok triple =>
      obtain ⟨table, acks, previous⟩ := triple
      rw [hr] at h
      dsimp only at h
      injection h with hlog
      subst hlog
      exact ⟨rfl, rfl, rfl⟩

theorem attachSlotModel_ok (slot : SwitchSlot) (log : RqLog)
    (h : attachLogModel slot.header slot.st slot.requests = .ok log) :
    attachSlotModel slot = .ok log := by
  simp [attachSlotModel, h]

theorem attachActiveModel_empty_selects_zero
    (control : List Nat) (slot0 slot1 : SwitchSlot)
    (h : readSwitchControl control = .empty) :
    attachActiveModel control slot0 slot1 = attachSlotModel slot0 := by
  unfold attachActiveModel
  rw [chooseSwitchActive_empty_fallback control 0 h]
  rfl

theorem attachActiveModel_valid_selects_active
    (control : List Nat) (slot0 slot1 : SwitchSlot)
    (c : SwitchControl)
    (h : readSwitchControl control = .valid c) :
    attachActiveModel control slot0 slot1 =
      match c.active with
      | 0 => attachSlotModel slot0
      | 1 => attachSlotModel slot1
      | _ => .error .badHeader := by
  unfold attachActiveModel
  rw [chooseSwitchActive_valid control 0 c h]

theorem attachActiveModel_torn_fails
    (control : List Nat) (slot0 slot1 : SwitchSlot)
    (h : readSwitchControl control = .torn) :
    attachActiveModel control slot0 slot1 = .error .badHeader := by
  unfold attachActiveModel
  rw [chooseSwitchActive_torn_none control 0 h]

theorem attachActiveModel_matches_attachLogModel
    (control : List Nat) (slot0 slot1 : SwitchSlot) (log : RqLog)
    (h : attachActiveModel control slot0 slot1 = .ok log) :
    ∃ slot, (slot = slot0 ∨ slot = slot1) ∧
      attachLogModel slot.header slot.st slot.requests = .ok log ∧
      log.st = slot.st ∧ log.recs = slot.requests ∧
      log.capacity = slot.header.segmentBytes := by
  unfold attachActiveModel at h
  cases hc : chooseSwitchActive control 0 with
  | none =>
      rw [hc] at h
      cases h
  | some active =>
      rw [hc] at h
      cases active with
      | zero =>
          dsimp only at h
          unfold attachSlotModel at h
          cases ha : attachLogModel slot0.header slot0.st slot0.requests with
          | error e =>
              rw [ha] at h
              cases h
          | ok log0 =>
              rw [ha] at h
              injection h with hlog
              subst hlog
              have hf := attachLogModel_fields slot0.header slot0.st
                slot0.requests log0 ha
              exact ⟨slot0, Or.inl rfl, ha, hf.1, hf.2.1, hf.2.2⟩
      | succ n =>
          cases n with
          | zero =>
              dsimp only at h
              unfold attachSlotModel at h
              cases ha : attachLogModel slot1.header slot1.st slot1.requests with
              | error e =>
                  rw [ha] at h
                  cases h
              | ok log1 =>
                  rw [ha] at h
                  injection h with hlog
                  subst hlog
                  have hf := attachLogModel_fields slot1.header slot1.st
                    slot1.requests log1 ha
                  exact ⟨slot1, Or.inr rfl, ha, hf.1, hf.2.1, hf.2.2⟩
          | succ m =>
              dsimp only at h
              cases h

theorem attachActiveModel_no_new_epoch
    (control : List Nat) (slot0 slot1 : SwitchSlot) (log : RqLog)
    (h : attachActiveModel control slot0 slot1 = .ok log) :
    ∃ slot, (slot = slot0 ∨ slot = slot1) ∧
      ∃ table acks previous,
        restoreModel slot.header.instanceEpoch slot.requests =
          .ok (table, acks, previous) ∧
        log.epoch = previous ∧
        log.st = slot.st ∧ log.recs = slot.requests := by
  obtain ⟨slot, hslot, hatt, hst, hrecs, _⟩ :=
    attachActiveModel_matches_attachLogModel control slot0 slot1 log h
  unfold attachLogModel at hatt
  cases hr : restoreModel slot.header.instanceEpoch slot.requests with
  | error e =>
      rw [hr] at hatt
      cases hatt
  | ok triple =>
      obtain ⟨table, acks, previous⟩ := triple
      rw [hr] at hatt
      dsimp only at hatt
      refine ⟨slot, hslot, table, acks, previous, hr, ?_, hst, hrecs⟩
      injection hatt with hlog
      subst hlog
      rfl

theorem attachActiveModel_torn_newest_falls_back_previous
    (old : SwitchControl) (b0 : List Nat) (slot0 slot1 : SwitchSlot)
    (h0len : b0.length = switchBankBytes)
    (h0 : readSwitchBank b0 = some old) :
    attachActiveModel (b0 ++ switchCorruptBank) slot0 slot1 =
      match old.active with
      | 0 => attachSlotModel slot0
      | 1 => attachSlotModel slot1
      | _ => .error .badHeader := by
  have hread := readSwitchControl_torn_newest_falls_back_previous
    old b0 h0len h0
  exact attachActiveModel_valid_selects_active _ slot0 slot1 old hread

theorem compactAndPublish_success_publishes
    (source : RqLog) (sourceHeader : SegmentHeader)
    (targetBytes : List Nat) (control : List Nat)
    (activeSlot generation : Nat) (log : RqLog) (info : ScanInfo)
    (hlenControl : control.length = switchBytes)
    (hactive : activeSlot ≤ 1) (hgen0 : generation ≠ 0)
    (hgen32 : generation < 2 ^ 32)
    (hcompact : compactLogModel source sourceHeader targetBytes = .ok log)
    (hrescan : switchRescan log.st.bytes = .ok info)
    (htail : info.tail = false)
    (hstate : readSwitchControl control = .empty ∨
      ∃ cur, readSwitchControl control = .valid cur ∧
        generation > cur.generation ∧ activeSlot ≠ cur.active)
    (hblank : readSwitchControl control = .empty →
      control = List.replicate switchBytes 0) :
    ∃ plan out newControl,
      planSwitchPublish control activeSlot generation = .ok plan ∧
      newControl = { active := activeSlot, previous := plan.previous, generation := generation } ∧
      (readSwitchControl control = .empty →
        plan.previous = activeSlot ^^^ 1 ∧ plan.targetBank = 0) ∧
      (∀ cur, readSwitchControl control = .valid cur →
        plan.previous = cur.active) ∧
      compactAndPublishModel source sourceHeader targetBytes
          control activeSlot generation = .ok log out ∧
      readSwitchControl out = .valid newControl ∧
      chooseSwitchActive out 0 = some activeSlot := by
  rcases hstate with hempty | ⟨cur0, hvalid0, hgenGt, hactiveNe⟩
  · have hctrl : control = List.replicate switchBytes 0 := hblank hempty
    subst control
    obtain ⟨plan, out, _bank, hplan, htarget, hprev, _henc,
      hmodel, _hbank0, _hbank1, hreadOut, hchoose⟩ :=
      compactAndPublish_empty_publishes source sourceHeader targetBytes
        activeSlot generation log info hactive hgen0 hgen32
        hcompact hrescan htail
    refine ⟨plan, out,
      { active := activeSlot, previous := plan.previous, generation := generation },
      hplan, rfl, ?_, ?_, hmodel, ?_, hchoose⟩
    · intro _
      exact ⟨hprev, htarget⟩
    · intro cur hcur
      rw [hcur] at hempty
      cases hempty
    · simpa [hprev] using hreadOut
  · obtain ⟨plan, _slot, out, _bank, _hnext, _hslot, hplan, _htarget,
      hprev, _henc, hmodel, hreadOut, hchoose, _hpres, _hpresCur⟩ :=
      compactAndPublish_valid_publishes source sourceHeader targetBytes
        control activeSlot generation log info cur0 hlenControl hvalid0
        hgenGt hactive hactiveNe hgen32 hcompact hrescan htail
    refine ⟨plan, out,
      { active := activeSlot, previous := plan.previous, generation := generation },
      hplan, rfl, ?_, ?_, hmodel, ?_, hchoose⟩
    · intro he
      rw [hvalid0] at he
      cases he
    · intro cur hcur
      rw [hvalid0] at hcur
      injection hcur with hc
      subst hc
      exact hprev
    · simpa [hprev] using hreadOut

/-! ### Wave 43: scan_segment short buffers, WalWriter accessors and RequestLog read-only views

    `recovery.rs::scan_segment` parses the segment header and then scans
    `bytes[32..min(segment_bytes, bytes.len())]`, so unlike `WalWriter::open`
    it accepts a buffer shorter than the declared segment capacity and scans
    only the bytes that actually exist.  `WalWriter::open` rejects a short
    buffer (`BadHeader`), exposes `used/capacity/next_seq/bytes/tail_truncated`
    accessors and reports whether reopening dropped a torn tail.  On the
    request side, `requests.rs` exposes read-only `acknowledged`, `watermark`,
    per-id state/result epoch and the writer-backed `used/capacity/bytes`
    views. -/

inductive ScanSegOut
  | ok (header : SegmentHeader) (info : ScanInfo)
  | err (fault : Fault)
  deriving Repr, DecidableEq

def scanSegmentModel (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) : ScanSegOut :=
  match parseHeader headerCrc bs with
  | .err f => .err f
  | .ok h =>
      match scanAux recordCrc (fun _ => true) 0 0 none
          (recordArea (min h.segmentBytes bs.length) bs) with
      | .ok info => .ok h info
      | .err f => .err f

theorem scanSegmentModel_headerError (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (fault : Fault)
    (h : parseHeader headerCrc bs = .err fault) :
    scanSegmentModel recordCrc headerCrc bs = .err fault := by
  unfold scanSegmentModel
  rw [h]

theorem scanSegmentModel_spec (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader)
    (h : parseHeader headerCrc bs = .ok header) :
    scanSegmentModel recordCrc headerCrc bs
      = (match scanAux recordCrc (fun _ => true) 0 0 none
            (recordArea (min header.segmentBytes bs.length) bs) with
         | .ok info => .ok header info
         | .err f => .err f) := by
  unfold scanSegmentModel
  rw [h]

theorem scanSegmentModel_shortBuffer_ok (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hshort : bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea bs.length bs) = .ok info) :
    scanSegmentModel recordCrc headerCrc bs = .ok header info := by
  rw [scanSegmentModel_spec recordCrc headerCrc bs header hhdr]
  have hmin : min header.segmentBytes bs.length = bs.length :=
    Nat.min_eq_right (by omega)
  rw [hmin, hscan]

theorem scanSegmentModel_shortBuffer_err (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (fault : Fault)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hshort : bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea bs.length bs) = .err fault) :
    scanSegmentModel recordCrc headerCrc bs = .err fault := by
  rw [scanSegmentModel_spec recordCrc headerCrc bs header hhdr]
  have hmin : min header.segmentBytes bs.length = bs.length :=
    Nat.min_eq_right (by omega)
  rw [hmin, hscan]

theorem scanSegmentModel_bounds (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea (min header.segmentBytes bs.length) bs) = .ok info) :
    info.used + segmentHeaderBytes ≤ min header.segmentBytes bs.length ∧
      info.used + segmentHeaderBytes ≤ bs.length := by
  have hb := scanAux_ok_used_bound recordCrc (fun _ => true) 0 0 none
    (recordArea (min header.segmentBytes bs.length) bs) info hscan
  have hlen32 : ¬ bs.length < segmentHeaderBytes := by
    unfold parseHeader at hhdr
    split at hhdr
    · cases hhdr
    · rename_i hge
      exact hge
  have hsb := parseHeader_ok_bounds headerCrc bs header hhdr
  have hmin32 : segmentHeaderBytes ≤ min header.segmentBytes bs.length := by
    omega
  have hlen : (recordArea (min header.segmentBytes bs.length) bs).length
      = min header.segmentBytes bs.length - segmentHeaderBytes := by
    unfold recordArea
    rw [List.length_drop, List.length_take]
    have htake : min (min header.segmentBytes bs.length) bs.length
        = min header.segmentBytes bs.length :=
      Nat.min_eq_left (Nat.min_le_right _ _)
    rw [htake]
  rw [hlen] at hb
  have h1 : info.used ≤ min header.segmentBytes bs.length - segmentHeaderBytes := by
    simpa using hb
  constructor <;> omega

theorem scanSegmentModel_short_tail_true (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hcls : classify recordCrc
      (recordArea (min header.segmentBytes bs.length) bs) = .short) :
    scanSegmentModel recordCrc headerCrc bs
      = .ok header ⟨0, 0, none, true⟩ := by
  rw [scanSegmentModel_spec recordCrc headerCrc bs header hhdr]
  rw [scanAux_short recordCrc (fun _ => true) 0 0 none
    (recordArea (min header.segmentBytes bs.length) bs) hcls]

theorem scanSegmentModel_matches_openSegment
    (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) :
    scanSegmentModel recordCrc headerCrc bs = .ok header info ∧
      openSegmentModel recordCrc headerCrc bs
        = .ok next (segmentHeaderBytes + info.used)
            (if info.tail then
              zeroFrom (bs.take header.segmentBytes)
                  (segmentHeaderBytes + info.used)
                ++ bs.drop header.segmentBytes
             else bs) := by
  constructor
  · have hmin : min header.segmentBytes bs.length = header.segmentBytes :=
      Nat.min_eq_left (by omega)
    rw [scanSegmentModel_spec recordCrc headerCrc bs header hhdr, hmin, hscan]
  · exact openSegment_ok_spec recordCrc headerCrc bs header info next
      hhdr hfit hscan hnext

structure WalWriterModel where
  st : WriterState
  capacity : Nat
  tailTruncated : Bool
  deriving Repr, DecidableEq

def openWriterModel (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) : Option WalWriterModel :=
  match parseHeader headerCrc bs with
  | .err _ => none
  | .ok header =>
      if header.segmentBytes > bs.length then none
      else
        match scanAux recordCrc (fun _ => true) 0 0 none
            (recordArea header.segmentBytes bs) with
        | .err _ => none
        | .ok info =>
            match appendSeq info.lastSeq with
            | none => none
            | some next =>
                let used := segmentHeaderBytes + info.used
                let bytes := if info.tail then
                    zeroFrom (bs.take header.segmentBytes) used
                      ++ bs.drop header.segmentBytes
                  else bs
                some { st := { bytes := bytes, used := used, nextSeq := next },
                       capacity := header.segmentBytes,
                       tailTruncated := info.tail }

def writerTailTruncated (w : WalWriterModel) : Bool := w.tailTruncated
def writerUsed (w : WalWriterModel) : Nat := w.st.used
def writerCapacity (w : WalWriterModel) : Nat := w.capacity
def writerNextSeq (w : WalWriterModel) : Nat := w.st.nextSeq
def writerBytes (w : WalWriterModel) : List Nat := w.st.bytes

theorem openWriterModel_none_headerError (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (fault : Fault)
    (h : parseHeader headerCrc bs = .err fault) :
    openWriterModel recordCrc headerCrc bs = none := by
  unfold openWriterModel
  rw [h]

theorem openWriterModel_none_badLength (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hshort : bs.length < header.segmentBytes) :
    openWriterModel recordCrc headerCrc bs = none := by
  unfold openWriterModel
  rw [hhdr]
  dsimp only
  have hgt : header.segmentBytes > bs.length := hshort
  rw [ite_eq_left hgt]

theorem openWriterModel_none_scanError (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (fault : Fault)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .err fault) :
    openWriterModel recordCrc headerCrc bs = none := by
  unfold openWriterModel
  rw [hhdr]
  dsimp only
  have hnot : ¬ header.segmentBytes > bs.length := by omega
  rw [ite_eq_right hnot, hscan]

theorem openWriterModel_none_seqExhausted (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = none) :
    openWriterModel recordCrc headerCrc bs = none := by
  unfold openWriterModel
  rw [hhdr]
  dsimp only
  have hnot : ¬ header.segmentBytes > bs.length := by omega
  rw [ite_eq_right hnot, hscan]
  dsimp only
  rw [hnext]

theorem openWriterModel_ok_spec (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) :
    openWriterModel recordCrc headerCrc bs
      = some { st := {
                  bytes := if info.tail then
                    zeroFrom (bs.take header.segmentBytes)
                        (segmentHeaderBytes + info.used)
                      ++ bs.drop header.segmentBytes
                    else bs
                  used := segmentHeaderBytes + info.used
                  nextSeq := next },
               capacity := header.segmentBytes,
               tailTruncated := info.tail } := by
  unfold openWriterModel
  rw [hhdr]
  dsimp only
  have hnot : ¬ header.segmentBytes > bs.length := by omega
  rw [ite_eq_right hnot, hscan]
  dsimp only
  rw [hnext]

theorem openWriterModel_ok_matches_openSegmentModel
    (recordCrc headerCrc : List Nat → Bool) (bs : List Nat) (w : WalWriterModel)
    (h : openWriterModel recordCrc headerCrc bs = some w) :
    openSegmentModel recordCrc headerCrc bs
      = .ok w.st.nextSeq w.st.used w.st.bytes := by
  unfold openWriterModel at h
  cases hh : parseHeader headerCrc bs with
  | err f =>
      rw [hh] at h
      cases h
  | ok header =>
      rw [hh] at h
      dsimp only at h
      by_cases hshort : header.segmentBytes > bs.length
      · rw [ite_eq_left hshort] at h
        cases h
      · rw [ite_eq_right hshort] at h
        cases hs : scanAux recordCrc (fun _ => true) 0 0 none
            (recordArea header.segmentBytes bs) with
        | err f =>
            rw [hs] at h
            cases h
        | ok info =>
            rw [hs] at h
            dsimp only at h
            cases hn : appendSeq info.lastSeq with
            | none =>
                rw [hn] at h
                cases h
            | some next =>
                rw [hn] at h
                dsimp only at h
                injection h with hw
                subst hw
                have hfit : ¬ bs.length < header.segmentBytes := hshort
                exact openSegment_ok_spec recordCrc headerCrc bs header
                  info next hh hfit hs hn

theorem writerTailTruncated_open_true
    (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next)
    (htail : info.tail = true) :
    ∃ w, openWriterModel recordCrc headerCrc bs = some w ∧
      writerTailTruncated w = true := by
  refine ⟨_, openWriterModel_ok_spec recordCrc headerCrc bs header info
    next hhdr hfit hscan hnext, ?_⟩
  simp [writerTailTruncated, htail]

theorem writerTailTruncated_open_false
    (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next)
    (htail : info.tail = false) :
    ∃ w, openWriterModel recordCrc headerCrc bs = some w ∧
      writerTailTruncated w = false := by
  refine ⟨_, openWriterModel_ok_spec recordCrc headerCrc bs header info
    next hhdr hfit hscan hnext, ?_⟩
  simp [writerTailTruncated, htail]

theorem writerUsed_eq (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) :
    ∃ w, openWriterModel recordCrc headerCrc bs = some w ∧
      writerUsed w = segmentHeaderBytes + info.used := by
  refine ⟨_, openWriterModel_ok_spec recordCrc headerCrc bs header info
    next hhdr hfit hscan hnext, ?_⟩
  simp [writerUsed]

theorem writerCapacity_eq_header (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) :
    ∃ w, openWriterModel recordCrc headerCrc bs = some w ∧
      writerCapacity w = header.segmentBytes := by
  refine ⟨_, openWriterModel_ok_spec recordCrc headerCrc bs header info
    next hhdr hfit hscan hnext, ?_⟩
  simp [writerCapacity]

theorem writerNextSeq_eq (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next) :
    ∃ w, openWriterModel recordCrc headerCrc bs = some w ∧
      writerNextSeq w = next := by
  refine ⟨_, openWriterModel_ok_spec recordCrc headerCrc bs header info
    next hhdr hfit hscan hnext, ?_⟩
  simp [writerNextSeq]

theorem writerBytes_tail_true_zeros (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next)
    (htail : info.tail = true) :
    ∃ w, openWriterModel recordCrc headerCrc bs = some w ∧
      writerBytes w
        = zeroFrom (bs.take header.segmentBytes)
            (segmentHeaderBytes + info.used)
          ++ bs.drop header.segmentBytes := by
  refine ⟨_, openWriterModel_ok_spec recordCrc headerCrc bs header info
    next hhdr hfit hscan hnext, ?_⟩
  simp [writerBytes, htail]

theorem writerBytes_tail_false_unchanged (recordCrc headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader) (info : ScanInfo) (next : Nat)
    (hhdr : parseHeader headerCrc bs = .ok header)
    (hfit : ¬ bs.length < header.segmentBytes)
    (hscan : scanAux recordCrc (fun _ => true) 0 0 none
      (recordArea header.segmentBytes bs) = .ok info)
    (hnext : appendSeq info.lastSeq = some next)
    (htail : info.tail = false) :
    ∃ w, openWriterModel recordCrc headerCrc bs = some w ∧
      writerBytes w = bs := by
  refine ⟨_, openWriterModel_ok_spec recordCrc headerCrc bs header info
    next hhdr hfit hscan hnext, ?_⟩
  simp [writerBytes, htail]

def logAcknowledged (log : RqLog) (cookie : Nat) : Nat :=
  acknowledgedNext log.acks cookie

def logWatermark (log : RqLog) (cookie : Nat) : Nat :=
  rqWatermark log cookie

def logState (log : RqLog) (id : ReqId) : Option RqState :=
  (findRq log.table id).map (fun e => e.state)

def logCompletedEpoch (log : RqLog) (id : ReqId) : Option Nat :=
  (findRq log.table id).bind (fun e => e.resultEpoch)

def logUsed (log : RqLog) : Nat := log.st.used
def logCapacity (log : RqLog) : Nat := log.capacity
def logSegmentBytes (log : RqLog) : List Nat := log.st.bytes

theorem rqMaxSeq_mem_ge (t : RqTable) (cookie : Nat) (e : RqEntry)
    (hmem : e ∈ t) (hc : e.id.cookie = cookie) :
    e.id.seq ≤ rqMaxSeq t cookie := by
  induction t with
  | nil => cases hmem
  | cons x rest ih =>
      rcases List.mem_cons.mp hmem with hxe | hrest
      · subst hxe
        have hrep : rqMaxSeq (e :: rest) cookie
            = max e.id.seq (rqMaxSeq rest cookie) := by
          simp only [rqMaxSeq, hc, ite_true]
        rw [hrep]
        exact Nat.le_max_left _ _
      · by_cases hx : x.id.cookie = cookie
        · have hrep : rqMaxSeq (x :: rest) cookie
              = max x.id.seq (rqMaxSeq rest cookie) := by
            simp only [rqMaxSeq, hx, ite_true]
          rw [hrep]
          exact Nat.le_trans (ih hrest) (Nat.le_max_right _ _)
        · have hrep : rqMaxSeq (x :: rest) cookie
              = rqMaxSeq rest cookie := by
            simp only [rqMaxSeq, hx, ite_false]
          rw [hrep]
          exact ih hrest

theorem logAcknowledged_zero (log : RqLog) : logAcknowledged log 0 = 1 := by
  unfold logAcknowledged
  exact acknowledgedNext_zero log.acks

theorem logAcknowledge_after_ack (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hslot : findAck log.acks cookie ≠ none ∨
      log.acks.length < maxAcknowledgedClients)
    (hcap : ¬ log.capacity < log.st.used + 48)
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log' removed,
      logAcknowledge log cookie nextSeq = .ok removed log' ∧
      logAcknowledged log' cookie = nextSeq ∧
      nextSeq ≤ logWatermark log' cookie := by
  obtain ⟨log', removed, hok, _, _, _, _, _, _, _, hfindNew, _, _⟩ :=
    logAcknowledge_success_fields log cookie nextSeq
      hne hgt huns hslot hcap hseq
  refine ⟨log', removed, hok, ?_, ?_⟩
  · unfold logAcknowledged
    exact acknowledgedNext_some log'.acks cookie nextSeq hne hfindNew
  · unfold logWatermark rqWatermark
    rw [acknowledgedNext_some log'.acks cookie nextSeq hne hfindNew]
    exact Nat.le_max_right _ _

theorem logWatermark_ge_ack (log : RqLog) (cookie : Nat) :
    acknowledgedNext log.acks cookie ≤ logWatermark log cookie := by
  unfold logWatermark rqWatermark
  exact Nat.le_max_right _ _

theorem logWatermark_ge_maxSeq (log : RqLog) (cookie : Nat)
    (h : rqMaxSeq log.table cookie ≤ u64Max) :
    rqMaxSeq log.table cookie ≤ logWatermark log cookie := by
  unfold logWatermark rqWatermark
  exact Nat.le_trans (satNext_ge _ h) (Nat.le_max_left _ _)

theorem logWatermark_ge_one (log : RqLog) (cookie : Nat) :
    1 ≤ logWatermark log cookie := by
  unfold logWatermark rqWatermark
  have h := satNext_never_zero (rqMaxSeq log.table cookie)
  exact Nat.le_trans (Nat.succ_le_of_lt h) (Nat.le_max_left _ _)

theorem logWatermark_no_entries (log : RqLog) (cookie : Nat)
    (h : rqMaxSeq log.table cookie = 0) :
    logWatermark log cookie
      = max 1 (acknowledgedNext log.acks cookie) := by
  unfold logWatermark rqWatermark
  rw [h]
  have hsat : satNext 0 = 1 := by
    unfold satNext
    exact Nat.min_eq_left (by decide : 1 ≤ u64Max)
  rw [hsat]

theorem logWatermark_after_admit (log : RqLog) (id : ReqId)
    (op flags16 argHash : Nat)
    (hnr : ¬ id.seq < acknowledgedNext log.acks id.cookie)
    (hfind : findRq log.table id = none)
    (hlen : log.table.length < maxTrackedRequests)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (admitRecPayload id op flags16 argHash))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (admitRecPayload id op flags16 argHash)))
    (hpay : payloadError 0 (admitRecPayload id op flags16 argHash) = none)
    (hseq : log.st.nextSeq < u64Max)
    (hseqmax : id.seq < u64Max) :
    ∃ log',
      logAdmit log id op flags16 argHash = .ok .new log' ∧
      id.seq < logWatermark log' id.cookie := by
  obtain ⟨log', hok, hfind', htbl, _, _, _, _, _, _, _⟩ :=
    logAdmit_success_fields log id op flags16 argHash
      hnr hfind hlen hmax hcap hpay hseq
  refine ⟨log', hok, ?_⟩
  have hmem : newAdmitEntry id op argHash ∈ log'.table := by
    rw [htbl]
    simp
  have hge : id.seq ≤ rqMaxSeq log'.table id.cookie := by
    have hm := rqMaxSeq_mem_ge log'.table id.cookie
      (newAdmitEntry id op argHash) hmem rfl
    simpa [newAdmitEntry] using hm
  have hlt : id.seq < satNext (rqMaxSeq log'.table id.cookie) := by
    unfold satNext
    by_cases hs : rqMaxSeq log'.table id.cookie < u64Max
    · rw [Nat.min_eq_left (by omega)]
      omega
    · rw [Nat.min_eq_right (by omega)]
      exact hseqmax
  have hwm : satNext (rqMaxSeq log'.table id.cookie)
      ≤ logWatermark log' id.cookie := by
    unfold logWatermark rqWatermark
    exact Nat.le_max_left _ _
  exact Nat.lt_of_lt_of_le hlt hwm

theorem logState_none_iff (log : RqLog) (id : ReqId) :
    logState log id = none ↔ findRq log.table id = none := by
  unfold logState
  cases findRq log.table id <;> simp

theorem logState_some_iff (log : RqLog) (id : ReqId) (s : RqState) :
    logState log id = some s ↔
      ∃ e, findRq log.table id = some e ∧ e.state = s := by
  unfold logState
  cases h : findRq log.table id with
  | none => simp
  | some e => simp

theorem logState_after_complete (log : RqLog) (id : ReqId)
    (status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .admitted)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status (crc32c data) data))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status (crc32c data) data)))
    (hpay : payloadError 0 (resultRecPayload id status (crc32c data) data) = none)
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log', logComplete log id status data = .ok () log' ∧
      logState log' id = some (.complete status) := by
  let log' : RqLog := { log with
    st := { bytes := writeRecord log.st.bytes
              (encodeRecord log.st.nextSeq log.epoch 0
                (resultRecPayload id status (crc32c data) data)) log.st.used
            used := log.st.used +
              (40 + payloadLen (resultRecPayload id status (crc32c data) data))
            nextSeq := log.st.nextSeq + 1 }
    table := updateRq log.table id fun x =>
      { x with state := .complete status, resultEpoch := some log.epoch }
    recs := log.recs ++
      [⟨log.epoch, 0, resultRecPayload id status (crc32c data) data⟩] }
  refine ⟨log', ?_, ?_⟩
  · simpa [log'] using logComplete_success_admitted log id status data e
      hfind hstate hmax hcap hpay hseq
  · have hf : findRq (updateRq log.table id fun x =>
        { x with state := .complete status, resultEpoch := some log.epoch }) id
        = some { e with state := .complete status, resultEpoch := some log.epoch } :=
      findRq_update_same log.table id
        (fun x => { x with state := .complete status, resultEpoch := some log.epoch })
        (fun x => rfl) e hfind
    unfold logState
    simp [log', hf]

theorem logState_after_unknown (log : RqLog) (id : ReqId)
    (status : Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .effectPending)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status 0 []))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status 0 [])))
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log', logUnknown log id status = .ok () log' ∧
      logState log' id = some (.unknown status) := by
  let log' : RqLog := { log with
    st := { bytes := writeRecord log.st.bytes
              (encodeRecord log.st.nextSeq log.epoch 1
                (resultRecPayload id status 0 [])) log.st.used
            used := log.st.used +
              (40 + payloadLen (resultRecPayload id status 0 []))
            nextSeq := log.st.nextSeq + 1 }
    table := updateRq log.table id fun x =>
      { x with state := .unknown status, resultEpoch := some log.epoch }
    recs := log.recs ++
      [⟨log.epoch, 1, resultRecPayload id status 0 []⟩] }
  refine ⟨log', ?_, ?_⟩
  · simpa [log'] using logUnknown_success log id status e
      hfind hstate hmax hcap hseq
  · have hf : findRq (updateRq log.table id fun x =>
        { x with state := .unknown status, resultEpoch := some log.epoch }) id
        = some { e with state := .unknown status, resultEpoch := some log.epoch } :=
      findRq_update_same log.table id
        (fun x => { x with state := .unknown status, resultEpoch := some log.epoch })
        (fun x => rfl) e hfind
    unfold logState
    simp [log', hf]

theorem logCompletedEpoch_none_of_absent (log : RqLog) (id : ReqId)
    (h : findRq log.table id = none) :
    logCompletedEpoch log id = none := by
  unfold logCompletedEpoch
  rw [h]
  rfl

theorem logCompletedEpoch_after_complete (log : RqLog) (id : ReqId)
    (status : Nat) (data : List Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .admitted)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status (crc32c data) data))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status (crc32c data) data)))
    (hpay : payloadError 0 (resultRecPayload id status (crc32c data) data) = none)
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log', logComplete log id status data = .ok () log' ∧
      logCompletedEpoch log' id = some log.epoch := by
  let log' : RqLog := { log with
    st := { bytes := writeRecord log.st.bytes
              (encodeRecord log.st.nextSeq log.epoch 0
                (resultRecPayload id status (crc32c data) data)) log.st.used
            used := log.st.used +
              (40 + payloadLen (resultRecPayload id status (crc32c data) data))
            nextSeq := log.st.nextSeq + 1 }
    table := updateRq log.table id fun x =>
      { x with state := .complete status, resultEpoch := some log.epoch }
    recs := log.recs ++
      [⟨log.epoch, 0, resultRecPayload id status (crc32c data) data⟩] }
  refine ⟨log', ?_, ?_⟩
  · simpa [log'] using logComplete_success_admitted log id status data e
      hfind hstate hmax hcap hpay hseq
  · have hf : findRq (updateRq log.table id fun x =>
        { x with state := .complete status, resultEpoch := some log.epoch }) id
        = some { e with state := .complete status, resultEpoch := some log.epoch } :=
      findRq_update_same log.table id
        (fun x => { x with state := .complete status, resultEpoch := some log.epoch })
        (fun x => rfl) e hfind
    unfold logCompletedEpoch
    simp [log', hf]

theorem logCompletedEpoch_after_unknown (log : RqLog) (id : ReqId)
    (status : Nat) (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hstate : e.state = .effectPending)
    (hmax : ¬ maxPayloadBytes <
      payloadLen (resultRecPayload id status 0 []))
    (hcap : ¬ log.capacity < log.st.used +
      (40 + payloadLen (resultRecPayload id status 0 [])))
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log', logUnknown log id status = .ok () log' ∧
      logCompletedEpoch log' id = some log.epoch := by
  let log' : RqLog := { log with
    st := { bytes := writeRecord log.st.bytes
              (encodeRecord log.st.nextSeq log.epoch 1
                (resultRecPayload id status 0 [])) log.st.used
            used := log.st.used +
              (40 + payloadLen (resultRecPayload id status 0 []))
            nextSeq := log.st.nextSeq + 1 }
    table := updateRq log.table id fun x =>
      { x with state := .unknown status, resultEpoch := some log.epoch }
    recs := log.recs ++
      [⟨log.epoch, 1, resultRecPayload id status 0 []⟩] }
  refine ⟨log', ?_, ?_⟩
  · simpa [log'] using logUnknown_success log id status e
      hfind hstate hmax hcap hseq
  · have hf : findRq (updateRq log.table id fun x =>
        { x with state := .unknown status, resultEpoch := some log.epoch }) id
        = some { e with state := .unknown status, resultEpoch := some log.epoch } :=
      findRq_update_same log.table id
        (fun x => { x with state := .unknown status, resultEpoch := some log.epoch })
        (fun x => rfl) e hfind
    unfold logCompletedEpoch
    simp [log', hf]

theorem logCompletedEpoch_none_of_unsettled (log : RqLog) (id : ReqId)
    (e : RqEntry)
    (hfind : findRq log.table id = some e)
    (hnone : e.resultEpoch = none) :
    logCompletedEpoch log id = none := by
  unfold logCompletedEpoch
  rw [hfind]
  simp [hnone]

theorem logUsed_eq (log : RqLog) : logUsed log = log.st.used := rfl
theorem logCapacity_eq (log : RqLog) : logCapacity log = log.capacity := rfl
theorem logSegmentBytes_eq (log : RqLog) : logSegmentBytes log = log.st.bytes := rfl

theorem logUsed_after_ack (log : RqLog) (cookie nextSeq : Nat)
    (hne : cookie ≠ 0)
    (hgt : acknowledgedNext log.acks cookie < nextSeq)
    (huns : hasUnresolvedBelow log.table cookie nextSeq = false)
    (hslot : findAck log.acks cookie ≠ none ∨
      log.acks.length < maxAcknowledgedClients)
    (hcap : ¬ log.capacity < log.st.used + 48)
    (hseq : log.st.nextSeq < u64Max) :
    ∃ log' removed,
      logAcknowledge log cookie nextSeq = .ok removed log' ∧
      logUsed log' = logUsed log + 48 := by
  obtain ⟨log', removed, hok, _, _, _, _, hused, _, _, _, _, _⟩ :=
    logAcknowledge_success_fields log cookie nextSeq
      hne hgt huns hslot hcap hseq
  refine ⟨log', removed, hok, ?_⟩
  unfold logUsed
  rw [hused]

/-! ### Wave 44: whole-segment byte decoding and the restore / open / attach bridge

    `recovery.rs::scan_segment` decodes each record with `parse_record` and
    `RequestLog` restores from those decoded records.  This wave defines an
    exact byte scanner over the record area using `parseRecordExact`, keeps
    the same `records/used/lastSeq/tail` accounting as `scanAux`, and bridges
    the decoded records into the wave-36 `restoreModel`, the wave-39
    `openLogModel`/`attachLogModel`, and whole-buffer open/attach entry
    points that reopen the writer first. -/

inductive FullFault
  | decode (f : DecodeFault)
  | badSequence
  deriving Repr, DecidableEq

inductive DecodeScanOut
  | ok (records : List DecodedRecord) (info : ScanInfo)
  | err (fault : FullFault)
  deriving Repr, DecidableEq

/-- Declared on-disk length of the record starting at `rest`. -/
def recordTotal (rest : List Nat) : Nat := recordHeaderBytes + readU32 rest 8

/-- Decoded records of a canonical `(seq, payload)` list at a fixed epoch/flags. -/
def decodedMany (epoch flags : Nat) (rs : List (Nat × RecPayload)) :
    List DecodedRecord :=
  rs.map fun q => { seq := q.1, epoch := epoch, flags := flags, payload := q.2 }

def decodedToRaw (d : DecodedRecord) : RawRec := ⟨d.epoch, d.flags, d.payload⟩

def restoreDecoded (headerEpoch : Nat) (ds : List DecodedRecord) :
    Except RqErr (RqTable × AckList × Nat) :=
  restoreModel headerEpoch (ds.map decodedToRaw)

/-- Field-range conditions under which `parseRecordExact` accepts the
    encoding of a payload (the exact hypotheses of the wave-37 per-kind
    round-trip lemmas). -/
def encodablePayload (p : RecPayload) : Prop :=
  match p with
  | .instance prev next => prev < 2 ^ 32 ∧ next < 2 ^ 64
  | .admit cookie reqSeq op flags16 argHash =>
      cookie < 2 ^ 64 ∧ reqSeq < 2 ^ 64 ∧ op < 2 ^ 16 ∧
        flags16 < 2 ^ 16 ∧ argHash < 2 ^ 32
  | .effect cookie reqSeq effectHash data =>
      cookie < 2 ^ 64 ∧ reqSeq < 2 ^ 64 ∧ effectHash < 2 ^ 32 ∧
        data.length ≤ maxDataBytes ∧ (∀ b ∈ data, b < 256)
  | .result cookie reqSeq status resultHash data =>
      cookie < 2 ^ 64 ∧ reqSeq < 2 ^ 64 ∧ status < 2 ^ 32 ∧
        resultHash < 2 ^ 32 ∧ data.length ≤ maxDataBytes ∧
        (∀ b ∈ data, b < 256)
  | .ack cookie nextSeq =>
      cookie < 2 ^ 64 ∧ nextSeq < 2 ^ 64 ∧ cookie ≠ 0 ∧ nextSeq ≠ 0

set_option linter.unusedVariables false in
def decodeScanAux (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat) : DecodeScanOut :=
  if allZero rest = true then
    .ok acc ⟨records, used, last, false⟩
  else if rest.length < recordHeaderBytes then
    .ok acc ⟨records, used, last, true⟩
  else
    match hparse : parseRecordExact (rest.take (recordTotal rest)) with
    | .ok rec total =>
        if (match last with
            | some l => decide (rec.seq ≤ l)
            | none => false) then
          .err .badSequence
        else
          decodeScanAux (used + total) (records + 1) (some rec.seq)
            (acc ++ [rec]) (rest.drop total)
    | .err .incomplete => .ok acc ⟨records, used, last, true⟩
    | .err .checksum =>
        let total := recordTotal rest
        if total ≤ rest.length ∧ allZero (rest.drop total) = true then
          .ok acc ⟨records, used, last, true⟩
        else .err (.decode .checksum)
    | .err f => .err (.decode f)
termination_by rest.length
decreasing_by
  have hb := parseRecordExact_ok_bounds hparse
  have htake : (rest.take (recordTotal rest)).length ≤ rest.length := by
    rw [List.length_take]
    exact Nat.min_le_right _ _
  have hle : total ≤ rest.length := by omega
  have hpos : 0 < total := by
    have h40 : recordHeaderBytes = 40 := rfl
    omega
  rw [List.length_drop]
  omega

def decodeScan (bytes : List Nat) : DecodeScanOut :=
  decodeScanAux 0 0 none [] bytes

theorem encodable_payloadLen_lt (p : RecPayload) (h : encodablePayload p) :
    payloadLen p < 2 ^ 32 := by
  cases p with
  | «instance» pe ns => simp [payloadLen]
  | admit c r o f a => simp [payloadLen]
  | effect c r eh data =>
      obtain ⟨_, _, _, hlen, _⟩ := h
      have hd := hlen
      simp [maxDataBytes] at hd
      simp [payloadLen]
      omega
  | result c r st rh data =>
      obtain ⟨_, _, _, _, hlen, _⟩ := h
      have hd := hlen
      simp [maxDataBytes] at hd
      simp [payloadLen]
      omega
  | ack c n => simp [payloadLen]

theorem payloadValid_of_encodable (p : RecPayload) (h : encodablePayload p) :
    payloadValid p := by
  cases p with
  | «instance» pe ns =>
      simp [payloadValid, payloadLen, maxPayloadBytes, dataOf]
  | admit c r o f a =>
      simp [payloadValid, payloadLen, maxPayloadBytes, dataOf]
  | effect c r eh data =>
      obtain ⟨_, _, _, hlen, hd⟩ := h
      refine ⟨?_, ?_, ?_⟩
      · simp [payloadLen, maxPayloadBytes, maxDataBytes] at hlen ⊢
        omega
      · simpa [dataOf] using hd
      · simpa [dataOf] using hlen
  | result c r st rh data =>
      obtain ⟨_, _, _, _, hlen, hd⟩ := h
      refine ⟨?_, ?_, ?_⟩
      · simp [payloadLen, maxPayloadBytes, maxDataBytes] at hlen ⊢
        omega
      · simpa [dataOf] using hd
      · simpa [dataOf] using hlen
  | ack c n =>
      obtain ⟨hc, hn, hcn, hnn⟩ := h
      simp [payloadValid, payloadLen, maxPayloadBytes, dataOf]
      exact ⟨hc, hcn, hn, hnn⟩

theorem parseRecordExact_encode_any (seq epoch flags : Nat) (p : RecPayload)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p) :
    parseRecordExact (encodeRecord seq epoch flags p)
      = .ok { seq := seq, epoch := epoch, flags := flags, payload := p }
          (40 + payloadLen p) := by
  cases p with
  | «instance» pe ns =>
      obtain ⟨hpe, hns⟩ := hp
      exact parseRecordExact_encode_instance seq epoch flags pe ns
        hflags hseq hepoch hpe hns
  | admit c r o f a =>
      obtain ⟨hc, hr, ho, hf, ha⟩ := hp
      exact parseRecordExact_encode_admit seq epoch flags c r o f a
        hflags hseq hepoch hc hr ho hf ha
  | effect c r eh data =>
      obtain ⟨hc, hr, he, hlen, hd⟩ := hp
      exact parseRecordExact_encode_effect seq epoch flags c r eh data
        hflags hseq hepoch hc hr he hlen hd
  | result c r st rh data =>
      obtain ⟨hc, hr, hs, hrh, hlen, hd⟩ := hp
      exact parseRecordExact_encode_result seq epoch flags c r st rh data
        hflags hseq hepoch hc hr hs hrh hlen hd
  | ack c n =>
      obtain ⟨hc, hn, hcn, hnn⟩ := hp
      exact parseRecordExact_encode_ack seq epoch flags c n
        hflags hseq hepoch hc hn hcn hnn

theorem recordTotal_encode_append (seq epoch flags : Nat) (p : RecPayload)
    (tail : List Nat) (hpl32 : payloadLen p < 2 ^ 32) :
    recordTotal (encodeRecord seq epoch flags p ++ tail)
      = 40 + payloadLen p := by
  unfold recordTotal recordHeaderBytes
  have hlen := encode_length seq epoch flags p
  rw [readU32_append_left _ _ 8 (by rw [hlen]; omega)]
  rw [readU32_enc_8, Nat.mod_eq_of_lt hpl32]

theorem encode_take_recordTotal (seq epoch flags : Nat) (p : RecPayload)
    (tail : List Nat) (hpl32 : payloadLen p < 2 ^ 32) :
    (encodeRecord seq epoch flags p ++ tail).take
        (recordTotal (encodeRecord seq epoch flags p ++ tail))
      = encodeRecord seq epoch flags p := by
  rw [recordTotal_encode_append seq epoch flags p tail hpl32,
    ← encode_length seq epoch flags p]
  rw [List.take_append_of_le_length (Nat.le_refl _)]
  exact List.take_length

theorem parseRecordExact_encode_take (seq epoch flags : Nat) (p : RecPayload)
    (tail : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p) :
    parseRecordExact ((encodeRecord seq epoch flags p ++ tail).take
        (recordTotal (encodeRecord seq epoch flags p ++ tail)))
      = .ok { seq := seq, epoch := epoch, flags := flags, payload := p }
          (40 + payloadLen p) := by
  have hpl := encodable_payloadLen_lt p hp
  rw [encode_take_recordTotal seq epoch flags p tail hpl]
  exact parseRecordExact_encode_any seq epoch flags p hflags hseq hepoch hp

theorem decodeScanAux_zero (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat)
    (hz : allZero rest = true) :
    decodeScanAux used records last acc rest
      = .ok acc ⟨records, used, last, false⟩ := by
  rw [decodeScanAux.eq_def, ite_eq_left hz]

theorem decodeScanAux_short (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat)
    (hnz : allZero rest = false)
    (hlen : rest.length < recordHeaderBytes) :
    decodeScanAux used records last acc rest
      = .ok acc ⟨records, used, last, true⟩ := by
  rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_left hlen]

theorem decodeScanAux_ok (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat)
    (rec : DecodedRecord) (total : Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .ok rec total)
    (hseq : (match last with
      | some l => decide (rec.seq ≤ l)
      | none => false) = false) :
    decodeScanAux used records last acc rest
      = decodeScanAux (used + total) (records + 1) (some rec.seq)
          (acc ++ [rec]) (rest.drop total) := by
  rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
  split <;> simp_all

theorem decodeScanAux_badSequence (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat)
    (rec : DecodedRecord) (total : Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .ok rec total)
    (hseq : (match last with
      | some l => decide (rec.seq ≤ l)
      | none => false) = true) :
    decodeScanAux used records last acc rest = .err .badSequence := by
  rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
  split <;> simp_all

theorem decodeScanAux_incomplete (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .err .incomplete) :
    decodeScanAux used records last acc rest
      = .ok acc ⟨records, used, last, true⟩ := by
  rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
  split <;> simp_all

theorem decodeScanAux_checksum_zero (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .err .checksum)
    (hboth : recordTotal rest ≤ rest.length ∧
      allZero (rest.drop (recordTotal rest)) = true) :
    decodeScanAux used records last acc rest
      = .ok acc ⟨records, used, last, true⟩ := by
  rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
  split <;> simp_all

theorem decodeScanAux_checksum_err (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .err .checksum)
    (hbad : ¬ (recordTotal rest ≤ rest.length ∧
      allZero (rest.drop (recordTotal rest)) = true)) :
    decodeScanAux used records last acc rest = .err (.decode .checksum) := by
  rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
  split <;> simp_all

theorem decodeScanAux_err (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (rest : List Nat) (f : DecodeFault)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .err f)
    (hinc : f ≠ .incomplete) (hchk : f ≠ .checksum) :
    decodeScanAux used records last acc rest = .err (.decode f) := by
  cases f with
  | incomplete => exact absurd rfl hinc
  | checksum => exact absurd rfl hchk
  | badMagic =>
      rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | badVersion =>
      rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | badKind =>
      rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | badHeader =>
      rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | tooLarge =>
      rw [decodeScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all

theorem decodeScanAux_encode_cons (used records : Nat) (last : Option Nat)
    (acc : List DecodedRecord) (seq epoch flags : Nat) (p : RecPayload)
    (tail : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hlast : (match last with
      | some l => decide (seq ≤ l)
      | none => false) = false) :
    decodeScanAux used records last acc (encodeRecord seq epoch flags p ++ tail)
      = decodeScanAux (used + (40 + payloadLen p)) (records + 1) (some seq)
          (acc ++ [{ seq := seq, epoch := epoch, flags := flags, payload := p }])
          tail := by
  have hz := allZero_encode_append seq epoch flags p tail
  have hlen : ¬ (encodeRecord seq epoch flags p ++ tail).length
      < recordHeaderBytes := by
    have hl := encode_length seq epoch flags p
    unfold recordHeaderBytes
    rw [List.length_append, hl]
    omega
  have hparse := parseRecordExact_encode_take seq epoch flags p tail
    hflags hseq hepoch hp
  rw [decodeScanAux_ok used records last acc
    (encodeRecord seq epoch flags p ++ tail)
    { seq := seq, epoch := epoch, flags := flags, payload := p }
    (40 + payloadLen p) hz hlen hparse hlast]
  have hdrop : (encodeRecord seq epoch flags p ++ tail).drop
      (40 + payloadLen p) = tail := by
    rw [← encode_length seq epoch flags p]
    rw [List.drop_append_of_le_length (by omega)]
    rw [List.drop_eq_nil_of_le (as := encodeRecord seq epoch flags p)
      (i := (encodeRecord seq epoch flags p).length) (by omega)]
    simp
  rw [hdrop]

theorem decodeScan_encode_zeroTail (seq epoch flags : Nat) (p : RecPayload)
    (k : Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p) :
    decodeScan (encodeRecord seq epoch flags p ++ List.replicate k 0)
      = .ok [{ seq := seq, epoch := epoch, flags := flags, payload := p }]
          { records := 1, used := 40 + payloadLen p,
            lastSeq := some seq, tail := false } := by
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p
    (List.replicate k 0) hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_zero _ _ _ _ _ (allZero_replicate k)

theorem decodeScan_encode_shortTail (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : junk.length < recordHeaderBytes) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .ok [{ seq := seq, epoch := epoch, flags := flags, payload := p }]
          { records := 1, used := 40 + payloadLen p,
            lastSeq := some seq, tail := true } := by
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_short _ _ _ _ _ hjz hjlen

theorem decodeScan_encode_incompleteTail (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hinc : parseRecordExact (junk.take (recordTotal junk)) = .err .incomplete) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .ok [{ seq := seq, epoch := epoch, flags := flags, payload := p }]
          { records := 1, used := 40 + payloadLen p,
            lastSeq := some seq, tail := true } := by
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_incomplete _ _ _ _ _ hjz hjlen hinc

theorem decodeScan_encode_checksumZeroTail (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hchk : parseRecordExact (junk.take (recordTotal junk)) = .err .checksum)
    (hboth : recordTotal junk ≤ junk.length ∧
      allZero (junk.drop (recordTotal junk)) = true) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .ok [{ seq := seq, epoch := epoch, flags := flags, payload := p }]
          { records := 1, used := 40 + payloadLen p,
            lastSeq := some seq, tail := true } := by
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_checksum_zero _ _ _ _ _ hjz hjlen hchk hboth

theorem decodeScan_encode_checksumBadTail (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hchk : parseRecordExact (junk.take (recordTotal junk)) = .err .checksum)
    (hbad : ¬ (recordTotal junk ≤ junk.length ∧
      allZero (junk.drop (recordTotal junk)) = true)) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .err (.decode .checksum) := by
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_checksum_err _ _ _ _ _ hjz hjlen hchk hbad

theorem decodeScanAux_encodeMany_some (epoch flags : Nat)
    (used records b : Nat) (acc : List DecodedRecord)
    (rs : List (Nat × RecPayload)) (tail : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hb : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → b < seq) :
    decodeScanAux used records (some b) acc (encodeMany epoch flags rs ++ tail)
      = decodeScanAux (used + totalOf rs) (records + rs.length)
          (lastUniv (some b) rs) (acc ++ decodedMany epoch flags rs) tail := by
  induction rs generalizing used records b acc with
  | nil =>
      simp [encodeMany, totalOf, decodedMany, lastUniv, List.length_nil]
  | cons h t ih =>
      obtain ⟨seq0, p0⟩ := h
      have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ tail
          = encodeRecord seq0 epoch flags p0 ++ (encodeMany epoch flags t ++ tail) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hmem0 : (seq0, p0) ∈ (seq0, p0) :: t := by simp
      obtain ⟨hp0, hseq0⟩ := hval seq0 p0 hmem0
      have hb0 : b < seq0 := hb seq0 p0 hmem0
      have hlast0 : (match (some b : Option Nat) with
          | some l => decide (seq0 ≤ l)
          | none => false) = false := by
        exact decide_eq_false (by omega)
      rw [decodeScanAux_encode_cons used records (some b) acc seq0 epoch flags p0
        (encodeMany epoch flags t ++ tail) hflags hseq0 hepoch hp0 hlast0]
      cases hpw with
      | cons hrel htailPw =>
        let dec0 : DecodedRecord :=
          { seq := seq0, epoch := epoch, flags := flags, payload := p0 }
        change decodeScanAux (used + (40 + payloadLen p0)) (records + 1)
            (some seq0) (acc ++ [dec0]) (encodeMany epoch flags t ++ tail)
          = decodeScanAux (used + totalOf ((seq0, p0) :: t))
              (records + ((seq0, p0) :: t).length)
              (lastUniv (some b) ((seq0, p0) :: t))
              (acc ++ decodedMany epoch flags ((seq0, p0) :: t)) tail
        rw [ih (used + (40 + payloadLen p0)) (records + 1) seq0
          (acc ++ [dec0])
          (fun seq p hmem => hval seq p (List.mem_cons_of_mem (seq0, p0) hmem))
          htailPw
          (fun seq p hmem => hrel (seq, p) hmem)]
        simp [totalOf, lastUniv, decodedMany, List.length_cons, dec0,
          List.append_assoc, Nat.add_assoc, Nat.add_comm, Nat.add_left_comm]

theorem decodeScanAux_encodeMany_none (epoch flags : Nat)
    (used records : Nat) (acc : List DecodedRecord)
    (rs : List (Nat × RecPayload)) (tail : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    decodeScanAux used records none acc (encodeMany epoch flags rs ++ tail)
      = decodeScanAux (used + totalOf rs) (records + rs.length)
          (lastUniv none rs) (acc ++ decodedMany epoch flags rs) tail := by
  induction rs generalizing used records acc with
  | nil =>
      simp [encodeMany, totalOf, decodedMany, lastUniv, List.length_nil]
  | cons h t ih =>
      obtain ⟨seq0, p0⟩ := h
      have hrest : encodeMany epoch flags ((seq0, p0) :: t) ++ tail
          = encodeRecord seq0 epoch flags p0 ++ (encodeMany epoch flags t ++ tail) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hmem0 : (seq0, p0) ∈ (seq0, p0) :: t := by simp
      obtain ⟨hp0, hseq0⟩ := hval seq0 p0 hmem0
      have hlast0 : (match (none : Option Nat) with
          | some l => decide (seq0 ≤ l)
          | none => false) = false := rfl
      rw [decodeScanAux_encode_cons used records none acc seq0 epoch flags p0
        (encodeMany epoch flags t ++ tail) hflags hseq0 hepoch hp0 hlast0]
      cases hpw with
      | cons hrel htailPw =>
        let dec0 : DecodedRecord :=
          { seq := seq0, epoch := epoch, flags := flags, payload := p0 }
        change decodeScanAux (used + (40 + payloadLen p0)) (records + 1)
            (some seq0) (acc ++ [dec0]) (encodeMany epoch flags t ++ tail)
          = decodeScanAux (used + totalOf ((seq0, p0) :: t))
              (records + ((seq0, p0) :: t).length)
              (lastUniv none ((seq0, p0) :: t))
              (acc ++ decodedMany epoch flags ((seq0, p0) :: t)) tail
        rw [decodeScanAux_encodeMany_some epoch flags
          (used + (40 + payloadLen p0)) (records + 1) seq0
          (acc ++ [dec0]) t tail
          hflags hepoch
          (fun seq p hmem => hval seq p (List.mem_cons_of_mem (seq0, p0) hmem))
          htailPw
          (fun seq p hmem => hrel (seq, p) hmem)]
        simp [totalOf, lastUniv, decodedMany, List.length_cons, dec0,
          List.append_assoc, Nat.add_assoc, Nat.add_comm, Nat.add_left_comm]

theorem decodeScan_encodeMany_zero (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    decodeScan (encodeMany epoch flags rs ++ List.replicate k 0)
      = .ok (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := false } := by
  unfold decodeScan
  rw [decodeScanAux_encodeMany_none epoch flags 0 0 [] rs
    (List.replicate k 0) hflags hepoch hval hpw]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_zero _ _ _ _ _ (allZero_replicate k)

theorem decodeScan_encodeMany_shortTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hjz : allZero junk = false)
    (hjlen : junk.length < recordHeaderBytes) :
    decodeScan (encodeMany epoch flags rs ++ junk)
      = .ok (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := true } := by
  unfold decodeScan
  rw [decodeScanAux_encodeMany_none epoch flags 0 0 [] rs junk
    hflags hepoch hval hpw]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_short _ _ _ _ _ hjz hjlen

theorem decodeScan_encodeMany_incompleteTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hinc : parseRecordExact (junk.take (recordTotal junk)) = .err .incomplete) :
    decodeScan (encodeMany epoch flags rs ++ junk)
      = .ok (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := true } := by
  unfold decodeScan
  rw [decodeScanAux_encodeMany_none epoch flags 0 0 [] rs junk
    hflags hepoch hval hpw]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_incomplete _ _ _ _ _ hjz hjlen hinc

theorem decodeScan_encodeMany_checksumZeroTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hchk : parseRecordExact (junk.take (recordTotal junk)) = .err .checksum)
    (hboth : recordTotal junk ≤ junk.length ∧
      allZero (junk.drop (recordTotal junk)) = true) :
    decodeScan (encodeMany epoch flags rs ++ junk)
      = .ok (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := true } := by
  unfold decodeScan
  rw [decodeScanAux_encodeMany_none epoch flags 0 0 [] rs junk
    hflags hepoch hval hpw]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_checksum_zero _ _ _ _ _ hjz hjlen hchk hboth

theorem decodeScan_encodeMany_checksumBadTail (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hchk : parseRecordExact (junk.take (recordTotal junk)) = .err .checksum)
    (hbad : ¬ (recordTotal junk ≤ junk.length ∧
      allZero (junk.drop (recordTotal junk)) = true)) :
    decodeScan (encodeMany epoch flags rs ++ junk)
      = .err (.decode .checksum) := by
  unfold decodeScan
  rw [decodeScanAux_encodeMany_none epoch flags 0 0 [] rs junk
    hflags hepoch hval hpw]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_checksum_err _ _ _ _ _ hjz hjlen hchk hbad

theorem decodeScan_encodeMany_fault (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (f : DecodeFault)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hparse : parseRecordExact (junk.take (recordTotal junk)) = .err f)
    (hinc : f ≠ .incomplete) (hchk : f ≠ .checksum) :
    decodeScan (encodeMany epoch flags rs ++ junk) = .err (.decode f) := by
  unfold decodeScan
  rw [decodeScanAux_encodeMany_none epoch flags 0 0 [] rs junk
    hflags hepoch hval hpw]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_err _ _ _ _ _ f hjz hjlen hparse hinc hchk

theorem decodeScan_encode_badSequence (seq1 seq2 epoch flags : Nat)
    (p1 p2 : RecPayload) (tail : List Nat)
    (hflags : flags ≤ 1)
    (hseq1 : seq1 < 2 ^ 64) (hseq2 : seq2 < 2 ^ 64)
    (hepoch : epoch < 2 ^ 32)
    (hp1 : encodablePayload p1) (hp2 : encodablePayload p2)
    (hle : seq2 ≤ seq1) :
    decodeScan (encodeRecord seq1 epoch flags p1 ++
        (encodeRecord seq2 epoch flags p2 ++ tail))
      = .err .badSequence := by
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq1 epoch flags p1
    (encodeRecord seq2 epoch flags p2 ++ tail) hflags hseq1 hepoch hp1 rfl]
  simp only [Nat.zero_add, List.nil_append]
  have hz := allZero_encode_append seq2 epoch flags p2 tail
  have hlen : ¬ (encodeRecord seq2 epoch flags p2 ++ tail).length
      < recordHeaderBytes := by
    have hl := encode_length seq2 epoch flags p2
    unfold recordHeaderBytes
    rw [List.length_append, hl]
    omega
  have hparse := parseRecordExact_encode_take seq2 epoch flags p2 tail
    hflags hseq2 hepoch hp2
  have hcond : (match (some seq1 : Option Nat) with
      | some l => decide (seq2 ≤ l)
      | none => false) = true := by
    simp [hle]
  exact decodeScanAux_badSequence _ _ _ _ _ _ _ hz hlen hparse hcond

theorem decodeScan_mid_badMagic (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hshort : ¬ (junk.take (recordTotal junk)).length < recordHeaderBytes)
    (hmagic : readU32 (junk.take (recordTotal junk)) 0 ≠ recordMagic) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .err (.decode .badMagic) := by
  have hparse := parseRecordExact_badMagic (junk.take (recordTotal junk))
    hshort hmagic
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_err _ _ _ _ _ .badMagic hjz hjlen hparse
    (by decide) (by decide)

theorem decodeScan_mid_badVersion (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hshort : ¬ (junk.take (recordTotal junk)).length < recordHeaderBytes)
    (hmagic : readU32 (junk.take (recordTotal junk)) 0 = recordMagic)
    (hver : readU16 (junk.take (recordTotal junk)) 4 ≠ walVersion) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .err (.decode .badVersion) := by
  have hparse := parseRecordExact_badVersion (junk.take (recordTotal junk))
    hshort hmagic hver
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_err _ _ _ _ _ .badVersion hjz hjlen hparse
    (by decide) (by decide)

theorem decodeScan_mid_badKind (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hshort : ¬ (junk.take (recordTotal junk)).length < recordHeaderBytes)
    (hmagic : readU32 (junk.take (recordTotal junk)) 0 = recordMagic)
    (hver : readU16 (junk.take (recordTotal junk)) 4 = walVersion)
    (hkind : byteAt (junk.take (recordTotal junk)) 6 < 1 ∨
      5 < byteAt (junk.take (recordTotal junk)) 6) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .err (.decode .badKind) := by
  have hparse := parseRecordExact_badKind (junk.take (recordTotal junk))
    hshort hmagic hver hkind
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_err _ _ _ _ _ .badKind hjz hjlen hparse
    (by decide) (by decide)

theorem decodeScan_mid_badHeader (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hshort : ¬ (junk.take (recordTotal junk)).length < recordHeaderBytes)
    (hmagic : readU32 (junk.take (recordTotal junk)) 0 = recordMagic)
    (hver : readU16 (junk.take (recordTotal junk)) 4 = walVersion)
    (hk1 : ¬ byteAt (junk.take (recordTotal junk)) 6 < 1)
    (hk5 : ¬ 5 < byteAt (junk.take (recordTotal junk)) 6)
    (hbadflags : 1 < byteAt (junk.take (recordTotal junk)) 7) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .err (.decode .badHeader) := by
  have hparse := parseRecordExact_badFlags (junk.take (recordTotal junk))
    hshort hmagic hver hk1 hk5 hbadflags
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_err _ _ _ _ _ .badHeader hjz hjlen hparse
    (by decide) (by decide)

theorem decodeScan_mid_tooLarge (seq epoch flags : Nat) (p : RecPayload)
    (junk : List Nat)
    (hflags : flags ≤ 1) (hseq : seq < 2 ^ 64) (hepoch : epoch < 2 ^ 32)
    (hp : encodablePayload p)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hshort : ¬ (junk.take (recordTotal junk)).length < recordHeaderBytes)
    (hmagic : readU32 (junk.take (recordTotal junk)) 0 = recordMagic)
    (hver : readU16 (junk.take (recordTotal junk)) 4 = walVersion)
    (hk1 : ¬ byteAt (junk.take (recordTotal junk)) 6 < 1)
    (hk5 : ¬ 5 < byteAt (junk.take (recordTotal junk)) 6)
    (hflagsok : ¬ 1 < byteAt (junk.take (recordTotal junk)) 7)
    (hplen : maxPayloadBytes < readU32 (junk.take (recordTotal junk)) 8) :
    decodeScan (encodeRecord seq epoch flags p ++ junk)
      = .err (.decode .tooLarge) := by
  have hparse := parseRecordExact_tooLarge (junk.take (recordTotal junk))
    hshort hmagic hver hk1 hk5 hflagsok hplen
  unfold decodeScan
  rw [decodeScanAux_encode_cons 0 0 none [] seq epoch flags p junk
    hflags hseq hepoch hp rfl]
  simp only [Nat.zero_add, List.nil_append]
  exact decodeScanAux_err _ _ _ _ _ .tooLarge hjz hjlen hparse
    (by decide) (by decide)

inductive DecodeSegOut
  | ok (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
  | err (fault : Fault)
  | errDecode (fault : FullFault)
  deriving Repr, DecidableEq

def decodeSegmentModel (headerCrc : List Nat → Bool) (bs : List Nat) :
    DecodeSegOut :=
  match parseHeader headerCrc bs with
  | .err f => .err f
  | .ok h =>
      match decodeScan (recordArea (min h.segmentBytes bs.length) bs) with
      | .ok records info => .ok h records info
      | .err f => .errDecode f

theorem decodeSegmentModel_headerError (headerCrc : List Nat → Bool)
    (bs : List Nat) (fault : Fault)
    (h : parseHeader headerCrc bs = .err fault) :
    decodeSegmentModel headerCrc bs = .err fault := by
  unfold decodeSegmentModel
  rw [h]

theorem decodeSegmentModel_spec (headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader)
    (h : parseHeader headerCrc bs = .ok header) :
    decodeSegmentModel headerCrc bs
      = (match decodeScan (recordArea (min header.segmentBytes bs.length) bs) with
         | .ok records info => .ok header records info
         | .err f => .errDecode f) := by
  unfold decodeSegmentModel
  rw [h]

theorem decodeSegmentModel_shortBuffer (headerCrc : List Nat → Bool)
    (bs : List Nat) (header : SegmentHeader)
    (h : parseHeader headerCrc bs = .ok header)
    (hshort : bs.length < header.segmentBytes) :
    decodeSegmentModel headerCrc bs
      = (match decodeScan (recordArea bs.length bs) with
         | .ok records info => .ok header records info
         | .err f => .errDecode f) := by
  rw [decodeSegmentModel_spec headerCrc bs header h]
  rw [Nat.min_eq_right (by omega)]

theorem decodeSegmentModel_encodeMany (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    decodeSegmentModel segmentHeaderCrcOk
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0))
      = .ok h (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := false } := by
  have hlen := encodeSegmentHeader_length h
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hhdr := parseHeader_encode_prefix h
    (encodeMany epoch flags rs ++ List.replicate k 0) hs he hb hmin
  have hbslen : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)).length
      = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  have hmin' : min h.segmentBytes
      (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0)).length
      = h.segmentBytes := by
    rw [hbslen]
    exact Nat.min_self _
  rw [decodeSegmentModel_spec segmentHeaderCrcOk _ h hhdr, hmin']
  rw [recordArea_append_canon h epoch flags rs k hcap]
  rw [decodeScan_encodeMany_zero epoch flags rs k hflags hepoch hval hpw]

theorem decodeSegmentModel_matches_scanSegment_canon (h : SegmentHeader)
    (epoch flags : Nat) (rs : List (Nat × RecPayload)) (k : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    decodeSegmentModel segmentHeaderCrcOk
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0))
      = .ok h (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := false } ∧
    scanSegmentModel recordCrcOk segmentHeaderCrcOk
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0))
      = .ok h { records := rs.length, used := totalOf rs,
                lastSeq := lastUniv none rs, tail := false } := by
  have hlen := encodeSegmentHeader_length h
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hhdr := parseHeader_encode_prefix h
    (encodeMany epoch flags rs ++ List.replicate k 0) hs he hb hmin
  have hbslen : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)).length
      = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  constructor
  · exact decodeSegmentModel_encodeMany h epoch flags rs k hs he hb hcap
      hflags hepoch hval hpw
  · rw [scanSegmentModel_spec recordCrcOk segmentHeaderCrcOk _ h hhdr]
    have hmin' : min h.segmentBytes
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0)).length
        = h.segmentBytes := by
      rw [hbslen]
      exact Nat.min_self _
    rw [hmin', recordArea_append_canon h epoch flags rs k hcap]
    have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
        (seq, p) ∈ rs →
          parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
            = .ok (40 + payloadLen p) seq := by
      intro seq p tail hmem
      obtain ⟨hp, hseq64⟩ := hval seq p hmem
      exact parseRecord_encode_valid_append seq epoch flags p tail hflags
        (payloadValid_of_encodable p hp) hseq64
    rw [scanAux_encodeMany_zero epoch flags rs k hparse hpw]

theorem decodeSegmentModel_matches_scanSegment_shortTail (h : SegmentHeader)
    (epoch flags : Nat) (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hcj : classify recordCrcOk junk = .short)
    (hjz : allZero junk = false)
    (hjlen : junk.length < recordHeaderBytes) :
    decodeSegmentModel segmentHeaderCrcOk
        (encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk))
      = .ok h (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := true } ∧
    scanSegmentModel recordCrcOk segmentHeaderCrcOk
        (encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk))
      = .ok h { records := rs.length, used := totalOf rs,
                lastSeq := lastUniv none rs, tail := true } := by
  have hlen := encodeSegmentHeader_length h
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hhdr := parseHeader_encode_prefix h
    (encodeMany epoch flags rs ++ junk) hs he hb hmin
  have hbslen : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)).length = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  have hmin' : min h.segmentBytes
      (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)).length = h.segmentBytes := by
    rw [hbslen]
    exact Nat.min_self _
  have hrecArea : recordArea h.segmentBytes
      (encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk))
      = encodeMany epoch flags rs ++ junk := by
    have hc : (encodeSegmentHeader h).length +
        (encodeMany epoch flags rs ++ junk).length = h.segmentBytes := hcap
    unfold recordArea
    rw [List.take_of_length_le (Nat.le_of_eq hbslen)]
    change List.drop 32 (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) = encodeMany epoch flags rs ++ junk
    rw [← hlen]
    exact List.drop_left
  constructor
  · rw [decodeSegmentModel_spec segmentHeaderCrcOk _ h hhdr, hmin', hrecArea,
      decodeScan_encodeMany_shortTail epoch flags rs junk
        hflags hepoch hval hpw hjz hjlen]
  · rw [scanSegmentModel_spec recordCrcOk segmentHeaderCrcOk _ h hhdr,
      hmin', hrecArea]
    have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
        (seq, p) ∈ rs →
          parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
            = .ok (40 + payloadLen p) seq := by
      intro seq p tail hmem
      obtain ⟨hp, hseq64⟩ := hval seq p hmem
      exact parseRecord_encode_valid_append seq epoch flags p tail hflags
        (payloadValid_of_encodable p hp) hseq64
    have hvisit : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
        (fun _ => true) seq = true := by
      intro seq p hmem
      rfl
    rw [scanAux_encodeMany_shortTail epoch flags rs junk (fun _ => true)
      hparse hpw hvisit hcj]

theorem restoreDecoded_eq_restoreModel (headerEpoch : Nat)
    (ds : List DecodedRecord) :
    restoreDecoded headerEpoch ds
      = restoreModel headerEpoch (ds.map decodedToRaw) := rfl

theorem map_decodedToRaw_decodedMany (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) :
    (decodedMany epoch flags rs).map decodedToRaw
      = rs.map (fun q => ⟨epoch, flags, q.2⟩) := by
  induction rs with
  | nil => rfl
  | cons q t ih =>
      obtain ⟨seq, p⟩ := q
      simp [decodedMany, decodedToRaw]

theorem restoreDecoded_decodedMany (headerEpoch epoch flags : Nat)
    (rs : List (Nat × RecPayload)) :
    restoreDecoded headerEpoch (decodedMany epoch flags rs)
      = restoreModel headerEpoch (rs.map fun q => ⟨epoch, flags, q.2⟩) := by
  rw [restoreDecoded_eq_restoreModel, map_decodedToRaw_decodedMany]


theorem openWriterModel_encodeMany_canon (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hflags : flags ≤ 1)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs) :
    openWriterModel recordCrcOk segmentHeaderCrcOk
        (encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0))
      = some
          { st := {
              bytes := encodeSegmentHeader h ++
                (encodeMany epoch flags rs ++ List.replicate k 0)
              used := segmentHeaderBytes + totalOf rs
              nextSeq := next }
            capacity := h.segmentBytes
            tailTruncated := false } := by
  let bytes := encodeSegmentHeader h ++
    (encodeMany epoch flags rs ++ List.replicate k 0)
  have hlen := encodeSegmentHeader_length h
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hhdr := parseHeader_encode_prefix h
    (encodeMany epoch flags rs ++ List.replicate k 0) hs he hb hmin
  have hbslen : bytes.length = h.segmentBytes := by
    change (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ List.replicate k 0)).length = h.segmentBytes
    rw [List.length_append]
    exact hcap
  have hfit : ¬ bytes.length < h.segmentBytes := by
    rw [hbslen]
    omega
  have hparse : ∀ (seq : Nat) (p : RecPayload) (tail : List Nat),
      (seq, p) ∈ rs →
        parseRecord recordCrcOk (encodeRecord seq epoch flags p ++ tail)
          = .ok (40 + payloadLen p) seq := by
    intro seq p tail hmem
    obtain ⟨hp, hseq64⟩ := hval seq p hmem
    exact parseRecord_encode_valid_append seq epoch flags p tail hflags
      (payloadValid_of_encodable p hp) hseq64
  have hareaeq : recordArea h.segmentBytes bytes
      = encodeMany epoch flags rs ++ List.replicate k 0 := by
    change recordArea h.segmentBytes
      (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0))
      = encodeMany epoch flags rs ++ List.replicate k 0
    exact recordArea_append_canon h epoch flags rs k hcap
  have hscan : scanAux recordCrcOk (fun _ => true) 0 0 none
      (recordArea h.segmentBytes bytes)
      = .ok { records := rs.length, used := totalOf rs,
              lastSeq := lastUniv none rs, tail := false } := by
    rw [hareaeq]
    exact scanAux_encodeMany_zero epoch flags rs k hparse hpw
  have hw := openWriterModel_ok_spec recordCrcOk segmentHeaderCrcOk bytes h
    { records := rs.length, used := totalOf rs,
      lastSeq := lastUniv none rs, tail := false }
    next hhdr hfit hscan hnext
  simpa [bytes] using hw

inductive LogBytesOut
  | ok (log : RqLog)
  | err (error : LogErr)
  deriving Repr, DecidableEq

def openLogFromBytesModel (bs : List Nat) (requestedEpoch : Nat) : LogBytesOut :=
  match decodeSegmentModel segmentHeaderCrcOk bs with
  | .err _ => .err (.wal .badHeader)
  | .errDecode _ => .err (.wal .badHeader)
  | .ok header records _info =>
      match openWriterModel recordCrcOk segmentHeaderCrcOk bs with
      | none => .err (.wal .badHeader)
      | some w =>
          match openLogModel header w.st (records.map decodedToRaw) requestedEpoch with
          | .ok log => .ok log
          | .err e _ => .err e

def attachLogFromBytesModel (bs : List Nat) : LogBytesOut :=
  match decodeSegmentModel segmentHeaderCrcOk bs with
  | .err _ => .err (.wal .badHeader)
  | .errDecode _ => .err (.wal .badHeader)
  | .ok header records _info =>
      match openWriterModel recordCrcOk segmentHeaderCrcOk bs with
      | none => .err (.wal .badHeader)
      | some w =>
          match attachLogModel header w.st (records.map decodedToRaw) with
          | .ok log => .ok log
          | .error e => .err (.request e)

theorem openLogFromBytesModel_spec (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w) :
    openLogFromBytesModel bs requestedEpoch
      = (match openLogModel header w.st (records.map decodedToRaw) requestedEpoch with
         | .ok log => .ok log
         | .err e _ => .err e) := by
  unfold openLogFromBytesModel
  rw [hdec, hwriter]

theorem openLogFromBytesModel_ok (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (log : RqLog)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hopen : openLogModel header w.st (records.map decodedToRaw) requestedEpoch
      = .ok log) :
    openLogFromBytesModel bs requestedEpoch = .ok log := by
  rw [openLogFromBytesModel_spec bs requestedEpoch header records info w hdec hwriter, hopen]

theorem openLogFromBytesModel_headerError (bs : List Nat) (requestedEpoch : Nat)
    (fault : Fault)
    (h : parseHeader segmentHeaderCrcOk bs = .err fault) :
    openLogFromBytesModel bs requestedEpoch = .err (.wal .badHeader) := by
  unfold openLogFromBytesModel
  rw [decodeSegmentModel_headerError segmentHeaderCrcOk bs fault h]

theorem openLogFromBytesModel_shortBuffer (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader)
    (h : parseHeader segmentHeaderCrcOk bs = .ok header)
    (hshort : bs.length < header.segmentBytes) :
    openLogFromBytesModel bs requestedEpoch = .err (.wal .badHeader) := by
  unfold openLogFromBytesModel
  rw [decodeSegmentModel_spec segmentHeaderCrcOk bs header h]
  cases hscan : decodeScan (recordArea (min header.segmentBytes bs.length) bs) with
  | err f => rfl
  | ok records info =>
      rw [openWriterModel_none_badLength recordCrcOk segmentHeaderCrcOk bs header h hshort]

theorem attachLogFromBytesModel_spec (bs : List Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w) :
    attachLogFromBytesModel bs
      = (match attachLogModel header w.st (records.map decodedToRaw) with
         | .ok log => .ok log
         | .error e => .err (.request e)) := by
  unfold attachLogFromBytesModel
  rw [hdec, hwriter]

theorem attachLogFromBytesModel_headerError (bs : List Nat) (fault : Fault)
    (h : parseHeader segmentHeaderCrcOk bs = .err fault) :
    attachLogFromBytesModel bs = .err (.wal .badHeader) := by
  unfold attachLogFromBytesModel
  rw [decodeSegmentModel_headerError segmentHeaderCrcOk bs fault h]

theorem attachLogFromBytesModel_shortBuffer (bs : List Nat)
    (header : SegmentHeader)
    (h : parseHeader segmentHeaderCrcOk bs = .ok header)
    (hshort : bs.length < header.segmentBytes) :
    attachLogFromBytesModel bs = .err (.wal .badHeader) := by
  unfold attachLogFromBytesModel
  rw [decodeSegmentModel_spec segmentHeaderCrcOk bs header h]
  cases hscan : decodeScan (recordArea (min header.segmentBytes bs.length) bs) with
  | err f => rfl
  | ok records info =>
      rw [openWriterModel_none_badLength recordCrcOk segmentHeaderCrcOk bs header h hshort]

theorem attachLogFromBytesModel_ok (bs : List Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (table : RqTable) (acks : AckList) (previous : Nat)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hrest : restoreModel header.instanceEpoch (records.map decodedToRaw)
      = .ok (table, acks, previous)) :
    ∃ log,
      attachLogFromBytesModel bs = .ok log ∧
      log.capacity = header.segmentBytes ∧
      log.st = w.st ∧
      log.epoch = previous ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = records.map decodedToRaw := by
  obtain ⟨log, hatt, hcap, hst, hep, htab, hack, hrecs⟩ :=
    attachLogModel_ok header w.st (records.map decodedToRaw) table acks previous hrest
  refine ⟨log, ?_, hcap, hst, hep, htab, hack, hrecs⟩
  rw [attachLogFromBytesModel_spec bs header records info w hdec hwriter, hatt]

theorem createLogModel_decode (bs : List Nat) (header : SegmentHeader)
    (instanceEpoch : Nat)
    (hs : header.serviceName < 2 ^ 64) (he : header.instanceEpoch < 2 ^ 32)
    (hb : header.segmentBytes < 2 ^ 32) (hi : instanceEpoch < 2 ^ 32)
    (hlen : bs.length = header.segmentBytes) (hcap84 : 84 ≤ header.segmentBytes) :
    ∃ log,
      createLogModel bs header instanceEpoch = .ok log ∧
      decodeSegmentModel segmentHeaderCrcOk log.st.bytes
        = .ok { header with instanceEpoch := instanceEpoch }
            [{ seq := 1, epoch := instanceEpoch, flags := 0,
               payload := .instance 0 1 }]
            { records := 1, used := 52, lastSeq := some 1, tail := false } ∧
      restoreDecoded instanceEpoch
          [{ seq := 1, epoch := instanceEpoch, flags := 0,
             payload := .instance 0 1 }]
        = .ok ([], [], instanceEpoch) := by
  obtain ⟨log, hcreate, _hcapL, _hepL, _htabL, _hackL, _hrecsL, _husedL, _hnextL,
    hbytesL, _hparseL, _hopenL⟩ :=
    createLogModel_ok bs header instanceEpoch hs he hb hi hlen hcap84
  let h' : SegmentHeader := { header with instanceEpoch := instanceEpoch }
  let p : RecPayload := .instance 0 1
  have hbytesEq : log.st.bytes = encodeSegmentHeader h' ++
      (encodeMany instanceEpoch 0 [(1, p)] ++
        List.replicate (header.segmentBytes - 84) 0) := by
    rw [hbytesL]
    simp [h', p, encodeMany]
  have hs' : h'.serviceName < 2 ^ 64 := by simpa [h'] using hs
  have he' : h'.instanceEpoch < 2 ^ 32 := by simpa [h'] using hi
  have hb' : h'.segmentBytes < 2 ^ 32 := by simpa [h'] using hb
  have hcap : (encodeSegmentHeader h').length +
      (encodeMany instanceEpoch 0 [(1, p)] ++
        List.replicate (header.segmentBytes - 84) 0).length = h'.segmentBytes := by
    rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
      List.length_replicate]
    simp [h', totalOf, payloadLen, p]
    omega
  have hval : ∀ (seq : Nat) (q : RecPayload),
      (seq, q) ∈ [(1, p)] → encodablePayload q ∧ seq < 2 ^ 64 := by
    intro seq q hmem
    simp only [List.mem_singleton, Prod.mk.injEq] at hmem
    obtain ⟨rfl, rfl⟩ := hmem
    refine ⟨?_, by simp⟩
    simp [encodablePayload, p]
  have hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) [(1, p)] := by
    simp
  have hrest : restoreDecoded instanceEpoch
      [{ seq := 1, epoch := instanceEpoch, flags := 0, payload := .instance 0 1 }]
      = .ok ([], [], instanceEpoch) := by
    unfold restoreDecoded
    change restoreModel instanceEpoch [⟨instanceEpoch, 0, .instance 0 1⟩]
      = .ok ([], [], instanceEpoch)
    rw [restoreModel_instance_payload instanceEpoch instanceEpoch 0 1,
      previousEpochOf_self]
  refine ⟨log, hcreate, ?_, hrest⟩
  have hdec : decodeSegmentModel segmentHeaderCrcOk log.st.bytes
      = .ok h' (decodedMany instanceEpoch 0 [(1, p)])
          { records := 1, used := 52, lastSeq := some 1, tail := false } := by
    rw [hbytesEq]
    have h := decodeSegmentModel_encodeMany h' instanceEpoch 0 [(1, p)]
      (header.segmentBytes - 84) hs' he' hb' hcap (by omega) hi hval hpw
    simpa [h', p, decodedMany, totalOf, payloadLen, lastUniv] using h
  simpa [h', p, decodedMany, totalOf, payloadLen, lastUniv] using hdec

def wave44LifecycleHeader : SegmentHeader := ⟨7, 1, 276⟩

def wave44LifecycleRecs : List (Nat × RecPayload) :=
  [(1, .instance 0 1),
   (2, .admit 9 1 7 0 11),
   (3, .effect 9 1 13 [1, 2]),
   (4, .result 9 1 0 17 [3, 4])]

def wave44LifecycleBytes : List Nat :=
  encodeSegmentHeader wave44LifecycleHeader ++
    (encodeMany 2 0 wave44LifecycleRecs ++ List.replicate 16 0)

theorem wave44LifecycleRecs_val :
    ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ wave44LifecycleRecs →
      encodablePayload p ∧ seq < 2 ^ 64 := by
  intro seq p hmem
  simp only [wave44LifecycleRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
  rcases hmem with h | h | h | h
  · simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨?_, by simp⟩
    simp [encodablePayload]
  · simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨?_, by simp⟩
    simp [encodablePayload]
  · simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨?_, by simp⟩
    simp [encodablePayload, maxDataBytes]
  · simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨?_, by simp⟩
    simp [encodablePayload, maxDataBytes]

theorem wave44LifecycleRecs_total :
    totalOf wave44LifecycleRecs = 228 := rfl

theorem wave44LifecycleRecs_length :
    wave44LifecycleRecs.length = 4 := rfl

theorem wave44LifecycleRecs_last :
    lastUniv none wave44LifecycleRecs = some 4 := rfl

theorem wave44Lifecycle_bytes_cap :
    (encodeSegmentHeader wave44LifecycleHeader).length +
      (encodeMany 2 0 wave44LifecycleRecs ++
        List.replicate 16 0).length = wave44LifecycleHeader.segmentBytes := by
  rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
    wave44LifecycleRecs_total, List.length_replicate]
  simp [wave44LifecycleHeader]

theorem wave44LifecycleRecs_pw :
    List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) wave44LifecycleRecs := by
  decide

theorem wave44_lifecycle_decode :
    decodeSegmentModel segmentHeaderCrcOk wave44LifecycleBytes
      = .ok wave44LifecycleHeader (decodedMany 2 0 wave44LifecycleRecs)
          { records := 4, used := 228, lastSeq := some 4, tail := false } := by
  unfold wave44LifecycleBytes
  have h := decodeSegmentModel_encodeMany wave44LifecycleHeader 2 0
    wave44LifecycleRecs 16 (by decide) (by decide) (by decide)
    wave44Lifecycle_bytes_cap (by decide) (by decide)
    wave44LifecycleRecs_val wave44LifecycleRecs_pw
  simpa [wave44LifecycleRecs_length, wave44LifecycleRecs_total,
    wave44LifecycleRecs_last] using h

theorem wave44_lifecycle_restore :
    restoreDecoded 1 (decodedMany 2 0 wave44LifecycleRecs)
      = .ok ([{ id := mkReqId 9 1, op := 7, argHash := 11,
                effectHash := some 13, resultEpoch := some 2,
                state := .complete 0 }], [], 2) := by
  rw [restoreDecoded_decodedMany]
  have hm : (wave44LifecycleRecs.map fun q => (⟨2, 0, q.2⟩ : RawRec)) =
      [⟨2, 0, .instance 0 1⟩, ⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨2, 0, .effect 9 1 13 [1, 2]⟩, ⟨2, 0, .result 9 1 0 17 [3, 4]⟩] := rfl
  rw [hm]
  exact restoreModel_closed_lifecycle

theorem wave44_lifecycle_restore_from_bytes :
    match decodeSegmentModel segmentHeaderCrcOk wave44LifecycleBytes with
    | .ok _ records _ => restoreDecoded 1 records
        = .ok ([{ id := mkReqId 9 1, op := 7, argHash := 11,
                  effectHash := some 13, resultEpoch := some 2,
                  state := .complete 0 }], [], 2)
    | _ => False := by
  rw [wave44_lifecycle_decode]
  simpa using wave44_lifecycle_restore

def wave44AckHeader : SegmentHeader := ⟨3, 1, 208⟩

def wave44AckRecs : List (Nat × RecPayload) :=
  [(1, .admit 9 1 7 0 11),
   (2, .result 9 1 0 17 [3]),
   (3, .ack 9 2)]

def wave44AckBytes : List Nat :=
  encodeSegmentHeader wave44AckHeader ++
    (encodeMany 2 0 wave44AckRecs ++ List.replicate 11 0)

theorem wave44AckRecs_val :
    ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ wave44AckRecs →
      encodablePayload p ∧ seq < 2 ^ 64 := by
  intro seq p hmem
  simp only [wave44AckRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
  rcases hmem with h | h | h
  · simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨?_, by simp⟩
    simp [encodablePayload]
  · simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨?_, by simp⟩
    simp [encodablePayload, maxDataBytes]
  · simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    refine ⟨?_, by simp⟩
    simp [encodablePayload]

theorem wave44AckRecs_total :
    totalOf wave44AckRecs = 165 := rfl

theorem wave44AckRecs_length :
    wave44AckRecs.length = 3 := rfl

theorem wave44AckRecs_last :
    lastUniv none wave44AckRecs = some 3 := rfl

theorem wave44Ack_bytes_cap :
    (encodeSegmentHeader wave44AckHeader).length +
      (encodeMany 2 0 wave44AckRecs ++
        List.replicate 11 0).length = wave44AckHeader.segmentBytes := by
  rw [encodeSegmentHeader_length, List.length_append, length_encodeMany,
    wave44AckRecs_total, List.length_replicate]
  simp [wave44AckHeader]

theorem wave44AckRecs_pw :
    List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) wave44AckRecs := by
  decide

theorem wave44_ack_decode :
    decodeSegmentModel segmentHeaderCrcOk wave44AckBytes
      = .ok wave44AckHeader (decodedMany 2 0 wave44AckRecs)
          { records := 3, used := 165, lastSeq := some 3, tail := false } := by
  unfold wave44AckBytes
  have h := decodeSegmentModel_encodeMany wave44AckHeader 2 0
    wave44AckRecs 11 (by decide) (by decide) (by decide)
    wave44Ack_bytes_cap (by decide) (by decide)
    wave44AckRecs_val wave44AckRecs_pw
  simpa [wave44AckRecs_length, wave44AckRecs_total,
    wave44AckRecs_last] using h

theorem wave44_ack_restore :
    restoreDecoded 1 (decodedMany 2 0 wave44AckRecs)
      = .ok ([], [(9, 2)], 1) := by
  rw [restoreDecoded_decodedMany]
  have hm : (wave44AckRecs.map fun q => (⟨2, 0, q.2⟩ : RawRec)) =
      [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .result 9 1 0 17 [3]⟩,
       ⟨2, 0, .ack 9 2⟩] := rfl
  rw [hm]
  exact restoreModel_closed_ack_retires_complete


theorem decodeSegmentModel_encodeMany_fault (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (f : DecodeFault)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ junk).length = h.segmentBytes)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hparse : parseRecordExact (junk.take (recordTotal junk)) = .err f)
    (hinc : f ≠ .incomplete) (hchk : f ≠ .checksum) :
    decodeSegmentModel segmentHeaderCrcOk
        (encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk))
      = .errDecode (.decode f) := by
  have hlen := encodeSegmentHeader_length h
  have hmin : segmentHeaderBytes ≤ h.segmentBytes := by
    rw [← hcap, hlen]
    simp only [segmentHeaderBytes]
    omega
  have hhdr := parseHeader_encode_prefix h
    (encodeMany epoch flags rs ++ junk) hs he hb hmin
  have hbslen : (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)).length = h.segmentBytes := by
    rw [List.length_append]
    exact hcap
  have hmin' : min h.segmentBytes
      (encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ junk)).length = h.segmentBytes := by
    rw [hbslen]
    exact Nat.min_self _
  have hrecArea : recordArea h.segmentBytes
      (encodeSegmentHeader h ++ (encodeMany epoch flags rs ++ junk))
      = encodeMany epoch flags rs ++ junk := by
    unfold recordArea
    rw [List.take_of_length_le (Nat.le_of_eq hbslen)]
    change List.drop 32 (encodeSegmentHeader h ++
      (encodeMany epoch flags rs ++ junk)) = encodeMany epoch flags rs ++ junk
    rw [← hlen]
    exact List.drop_left
  rw [decodeSegmentModel_spec segmentHeaderCrcOk _ h hhdr, hmin', hrecArea]
  rw [decodeScan_encodeMany_fault epoch flags rs junk f hflags hepoch hval hpw
    hjz hjlen hparse hinc hchk]

theorem openLogFromBytesModel_scanError (bs : List Nat) (requestedEpoch : Nat)
    (fault : FullFault)
    (h : decodeSegmentModel segmentHeaderCrcOk bs = .errDecode fault) :
    openLogFromBytesModel bs requestedEpoch = .err (.wal .badHeader) := by
  unfold openLogFromBytesModel
  rw [h]

theorem openLogFromBytesModel_writerError (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hnone : openWriterModel recordCrcOk segmentHeaderCrcOk bs = none) :
    openLogFromBytesModel bs requestedEpoch = .err (.wal .badHeader) := by
  unfold openLogFromBytesModel
  rw [hdec]
  simp only [hnone]

theorem openLogFromBytesModel_openError (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (e : LogErr) (log0 : RqLog)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hopen : openLogModel header w.st (records.map decodedToRaw) requestedEpoch
      = .err e log0) :
    openLogFromBytesModel bs requestedEpoch = .err e := by
  rw [openLogFromBytesModel_spec bs requestedEpoch header records info w hdec hwriter,
    hopen]

theorem openLogFromBytesModel_epochOverflow (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (table : RqTable) (acks : AckList) (previous : Nat)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hrest : restoreModel header.instanceEpoch (records.map decodedToRaw)
      = .ok (table, acks, previous))
    (hmax : u32Max ≤ previous) :
    openLogFromBytesModel bs requestedEpoch = .err (.wal .badHeader) := by
  obtain ⟨log0, hopen, _⟩ :=
    openLogModel_epoch_overflow header w.st (records.map decodedToRaw)
      requestedEpoch table acks previous hrest hmax
  exact openLogFromBytesModel_openError bs requestedEpoch header records info w
    (.wal .badHeader) log0 hdec hwriter hopen

theorem openLogFromBytesModel_full (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (table : RqTable) (acks : AckList)
    (previous published : Nat)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hrest : restoreModel header.instanceEpoch (records.map decodedToRaw)
      = .ok (table, acks, previous))
    (hpub : publishEpochChecked requestedEpoch previous = some published)
    (hfold : header.segmentBytes < w.st.used + 52) :
    openLogFromBytesModel bs requestedEpoch = .err (.wal .full) := by
  obtain ⟨log0, hopen, _⟩ :=
    openLogModel_full_preserves header w.st (records.map decodedToRaw)
      requestedEpoch table acks previous published hrest hpub hfold
  exact openLogFromBytesModel_openError bs requestedEpoch header records info w
    (.wal .full) log0 hdec hwriter hopen

theorem openLogFromBytesModel_seqExhausted (bs : List Nat) (requestedEpoch : Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (table : RqTable) (acks : AckList)
    (previous published : Nat)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hrest : restoreModel header.instanceEpoch (records.map decodedToRaw)
      = .ok (table, acks, previous))
    (hpub : publishEpochChecked requestedEpoch previous = some published)
    (hcap : w.st.used + 52 ≤ header.segmentBytes)
    (hseq : ¬ w.st.nextSeq < u64Max)
    (hlen : w.st.used ≤ w.st.bytes.length)
    (hused32 : segmentHeaderBytes ≤ w.st.used) :
    openLogFromBytesModel bs requestedEpoch = .err (.wal .badHeader) := by
  obtain ⟨log0, hopen, _⟩ :=
    openLogModel_seqExhausted header w.st (records.map decodedToRaw)
      requestedEpoch table acks previous published hrest hpub hcap hseq hlen hused32
  exact openLogFromBytesModel_openError bs requestedEpoch header records info w
    (.wal .badHeader) log0 hdec hwriter hopen

theorem attachLogFromBytesModel_restoreError (bs : List Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (e : RqErr)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hrest : restoreModel header.instanceEpoch (records.map decodedToRaw) = .error e) :
    attachLogFromBytesModel bs = .err (.request e) := by
  rw [attachLogFromBytesModel_spec bs header records info w hdec hwriter,
    attachLogModel_error header w.st (records.map decodedToRaw) e hrest]

theorem attachLogFromBytesModel_noPublish (bs : List Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (w : WalWriterModel) (table : RqTable) (acks : AckList) (previous : Nat)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bs = some w)
    (hrest : restoreModel header.instanceEpoch (records.map decodedToRaw)
      = .ok (table, acks, previous)) :
    ∃ log,
      attachLogFromBytesModel bs = .ok log ∧
      log.st.bytes = w.st.bytes ∧
      log.st.used = w.st.used ∧
      log.st.nextSeq = w.st.nextSeq ∧
      log.epoch = previous ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = records.map decodedToRaw := by
  obtain ⟨log, hatt, _, hst, hep, htab, hack, hrecs⟩ :=
    attachLogFromBytesModel_ok bs header records info w table acks previous
      hdec hwriter hrest
  refine ⟨log, hatt, ?_, ?_, ?_, hep, htab, hack, hrecs⟩
  · rw [hst]
  · rw [hst]
  · rw [hst]

theorem attachLogFromBytesModel_scanError (bs : List Nat) (fault : FullFault)
    (h : decodeSegmentModel segmentHeaderCrcOk bs = .errDecode fault) :
    attachLogFromBytesModel bs = .err (.wal .badHeader) := by
  unfold attachLogFromBytesModel
  rw [h]

theorem attachLogFromBytesModel_writerError (bs : List Nat)
    (header : SegmentHeader) (records : List DecodedRecord) (info : ScanInfo)
    (hdec : decodeSegmentModel segmentHeaderCrcOk bs = .ok header records info)
    (hnone : openWriterModel recordCrcOk segmentHeaderCrcOk bs = none) :
    attachLogFromBytesModel bs = .err (.wal .badHeader) := by
  unfold attachLogFromBytesModel
  rw [hdec]
  simp only [hnone]

theorem openLogFromBytesModel_canon (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k next requested : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (table : RqTable) (acks : AckList) (previous published seq : Nat)
    (st1 : WriterState) (bs' : List Nat) (h' : SegmentHeader)
    (hrest : restoreModel h.instanceEpoch
      ((decodedMany epoch flags rs).map decodedToRaw) = .ok (table, acks, previous))
    (hpub : publishEpochChecked requested previous = some published)
    (happ : appendModelCap h.segmentBytes
      { bytes := encodeSegmentHeader h ++
          (encodeMany epoch flags rs ++ List.replicate k 0),
        used := segmentHeaderBytes + totalOf rs, nextSeq := next }
      published 0 (.instance previous next) = .ok seq st1)
    (hset : setEpochModel st1.bytes published = some (bs', h')) :
    ∃ log,
      openLogFromBytesModel
          (encodeSegmentHeader h ++
            (encodeMany epoch flags rs ++ List.replicate k 0)) requested = .ok log ∧
      log.capacity = h.segmentBytes ∧
      log.epoch = published ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = (decodedMany epoch flags rs).map decodedToRaw ++
        [⟨published, 0, .instance previous next⟩] ∧
      log.st = { st1 with bytes := bs' } := by
  let bytes := encodeSegmentHeader h ++
    (encodeMany epoch flags rs ++ List.replicate k 0)
  have hdec : decodeSegmentModel segmentHeaderCrcOk bytes
      = .ok h (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := false } :=
    decodeSegmentModel_encodeMany h epoch flags rs k hs he hb hcap
      hflags hepoch hval hpw
  let w : WalWriterModel :=
    { st := { bytes := bytes, used := segmentHeaderBytes + totalOf rs,
              nextSeq := next },
      capacity := h.segmentBytes, tailTruncated := false }
  have hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bytes = some w :=
    openWriterModel_encodeMany_canon h epoch flags rs k next
      hs he hb hcap hnext hflags hval hpw
  have happ' : appendModelCap h.segmentBytes w.st published 0
      (.instance previous w.st.nextSeq) = .ok seq st1 := by
    simpa [w, bytes] using happ
  obtain ⟨log, hopen, hcapL, hepL, htabL, hackL, hrecsL, hstL, _, _, _⟩ :=
    openLogModel_success_fields h w.st ((decodedMany epoch flags rs).map decodedToRaw)
      requested table acks previous published seq st1 bs' h' hrest hpub happ' hset
  refine ⟨log, ?_, hcapL, hepL, htabL, hackL, hrecsL, hstL⟩
  rw [openLogFromBytesModel_ok bytes requested h
    (decodedMany epoch flags rs)
    { records := rs.length, used := totalOf rs,
      lastSeq := lastUniv none rs, tail := false }
    w log hdec hwriter hopen]

theorem attachLogFromBytesModel_canon (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (table : RqTable) (acks : AckList) (previous : Nat)
    (hrest : restoreModel h.instanceEpoch
      ((decodedMany epoch flags rs).map decodedToRaw) = .ok (table, acks, previous)) :
    ∃ log,
      attachLogFromBytesModel
          (encodeSegmentHeader h ++
            (encodeMany epoch flags rs ++ List.replicate k 0)) = .ok log ∧
      log.capacity = h.segmentBytes ∧
      log.st = { bytes := encodeSegmentHeader h ++
                   (encodeMany epoch flags rs ++ List.replicate k 0),
                 used := segmentHeaderBytes + totalOf rs,
                 nextSeq := next } ∧
      log.epoch = previous ∧
      log.table = table ∧
      log.acks = acks ∧
      log.recs = (decodedMany epoch flags rs).map decodedToRaw ∧
      log.st.bytes = encodeSegmentHeader h ++
        (encodeMany epoch flags rs ++ List.replicate k 0) := by
  let bytes := encodeSegmentHeader h ++
    (encodeMany epoch flags rs ++ List.replicate k 0)
  have hdec : decodeSegmentModel segmentHeaderCrcOk bytes
      = .ok h (decodedMany epoch flags rs)
          { records := rs.length, used := totalOf rs,
            lastSeq := lastUniv none rs, tail := false } :=
    decodeSegmentModel_encodeMany h epoch flags rs k hs he hb hcap
      hflags hepoch hval hpw
  let w : WalWriterModel :=
    { st := { bytes := bytes, used := segmentHeaderBytes + totalOf rs,
              nextSeq := next },
      capacity := h.segmentBytes, tailTruncated := false }
  have hwriter : openWriterModel recordCrcOk segmentHeaderCrcOk bytes = some w :=
    openWriterModel_encodeMany_canon h epoch flags rs k next
      hs he hb hcap hnext hflags hval hpw
  obtain ⟨log, hatt, hcapL, hst, hep, htab, hack, hrecs⟩ :=
    attachLogFromBytesModel_ok bytes h (decodedMany epoch flags rs)
      { records := rs.length, used := totalOf rs,
        lastSeq := lastUniv none rs, tail := false }
      w table acks previous hdec hwriter hrest
  refine ⟨log, hatt, hcapL, ?_, hep, htab, hack, hrecs, ?_⟩
  · simpa [w, bytes] using hst
  · rw [hst]



/-! ### Wave 45: single-pass byte restore and the byte-level query bridge

    `recovery.rs::RequestLog::restore` decodes each record and runs the
    visitor inline, so a visitor error on an earlier record stops the scan
    before later bytes are decoded.  `restoreBytesAux` mirrors that
    single pass over the record-area bytes: `parseRecordExact` for the
    shape/checksum verdict, the strict sequence check, then `restoreStep`
    (`recordRqAck` for `Ack`, `max` for `Instance`, `applyRqRecord` for the
    rest); visitor failures map to `RestoreByteFault.request`, decode/scan
    failures to `RestoreByteFault.scan`.  A clean zero/short/incomplete/
    checksum-plus-zero tail stops the scan and runs the same retirement
    check as `finishRestore`, and `restoreModel` on the decoded prefix is
    recovered as `liftRestoreOut (restoreModel ...)` for canonical
    encodings.

    Note on `Ack` zero-cookie / zero-watermark: `parseRecordExact` rejects
    ack records whose stored cookie or `next_seq` is zero as `.badHeader`,
    so encoded bytes never reach `recordRqAck` with zero fields.  Those
    `recordRqAck` failures remain reachable through `restoreStep` /
    `restoreModel` raw-record inputs and are mapped to `.request .corrupt`
    by `restoreStep_ack_zero_cookie` / `restoreStep_ack_zero_seq`.

    `queryBytesModel` rescans the record-area bytes for a `Complete`
    request, keeping the last matching result record that does not carry
    `FLAG_UNKNOWN`, mirroring `RequestLog::query`'s `scan_segment` visitor;
    a missing match or a scan failure is `corrupt`, and the scan agrees with
    the wave-38 `queryLog` on canonical encodings. -/

inductive RestoreByteFault
  | request (e : RqErr)
  | scan (f : FullFault)
  deriving Repr, DecidableEq

def liftRestoreOut : Except RqErr (RqTable × AckList × Nat) →
    Except RestoreByteFault (RqTable × AckList × Nat)
  | .ok res => .ok res
  | .error e => .error (.request e)

def finishRestoreBytes (headerEpoch : Nat) (t : RqTable) (acks : AckList)
    (lastEpoch : Nat) : Except RestoreByteFault (RqTable × AckList × Nat) :=
  liftRestoreOut (finishRestore headerEpoch t acks lastEpoch)

def seqLeLast (last : Option Nat) (seq : Nat) : Bool :=
  match last with
  | some l => decide (seq ≤ l)
  | none => false

set_option linter.unusedVariables false in
def restoreBytesAux (headerEpoch : Nat) (last : Option Nat)
    (t : RqTable) (acks : AckList) (lastEpoch : Nat)
    (rest : List Nat) : Except RestoreByteFault (RqTable × AckList × Nat) :=
  if allZero rest = true then
    finishRestoreBytes headerEpoch t acks lastEpoch
  else if rest.length < recordHeaderBytes then
    finishRestoreBytes headerEpoch t acks lastEpoch
  else
    match hparse : parseRecordExact (rest.take (recordTotal rest)) with
    | .ok rec total =>
        if seqLeLast last rec.seq then
          .error (.scan .badSequence)
        else
          match restoreStep t acks lastEpoch
              ⟨rec.epoch, rec.flags, rec.payload⟩ with
          | .ok (t', acks', lastEpoch') =>
              restoreBytesAux headerEpoch (some rec.seq) t' acks' lastEpoch'
                (rest.drop total)
          | .error e => .error (.request e)
    | .err .incomplete => finishRestoreBytes headerEpoch t acks lastEpoch
    | .err .checksum =>
        let total := recordTotal rest
        if total ≤ rest.length ∧ allZero (rest.drop total) = true then
          finishRestoreBytes headerEpoch t acks lastEpoch
        else .error (.scan (.decode .checksum))
    | .err f => .error (.scan (.decode f))
termination_by rest.length
decreasing_by
  have hb := parseRecordExact_ok_bounds hparse
  have htake : (rest.take (recordTotal rest)).length ≤ rest.length := by
    rw [List.length_take]
    exact Nat.min_le_right _ _
  have hle : total ≤ rest.length := by omega
  have hpos : 0 < total := by
    have h40 : recordHeaderBytes = 40 := rfl
    omega
  rw [List.length_drop]
  omega

def restoreBytesModel (headerEpoch : Nat) (bytes : List Nat) :
    Except RestoreByteFault (RqTable × AckList × Nat) :=
  restoreBytesAux headerEpoch none [] [] 0 bytes

theorem restoreBytesAux_tail_stop (headerEpoch : Nat) (last : Option Nat)
    (t : RqTable) (acks : AckList) (lastEpoch : Nat) (rest : List Nat)
    (hstop : allZero rest = true ∨
      (allZero rest = false ∧ rest.length < recordHeaderBytes) ∨
      (allZero rest = false ∧ ¬ rest.length < recordHeaderBytes ∧
        parseRecordExact (rest.take (recordTotal rest)) = .err .incomplete) ∨
      (allZero rest = false ∧ ¬ rest.length < recordHeaderBytes ∧
        parseRecordExact (rest.take (recordTotal rest)) = .err .checksum ∧
        recordTotal rest ≤ rest.length ∧ allZero (rest.drop (recordTotal rest)) = true)) :
    restoreBytesAux headerEpoch last t acks lastEpoch rest
      = finishRestoreBytes headerEpoch t acks lastEpoch := by
  rcases hstop with hz | ⟨hnz, hlen⟩ | ⟨hnz, hlen, hinc⟩ | ⟨hnz, hlen, hchk, hboth⟩
  · rw [restoreBytesAux.eq_def, ite_eq_left hz]
  · rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_left hlen]
  · rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
    split <;> simp_all
  · rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
    split <;> simp_all

theorem restoreBytesAux_parse_err (headerEpoch : Nat) (last : Option Nat)
    (t : RqTable) (acks : AckList) (lastEpoch : Nat) (rest : List Nat)
    (f : DecodeFault)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .err f)
    (hinc : f ≠ .incomplete)
    (hchk : f = .checksum → ¬ (recordTotal rest ≤ rest.length ∧
      allZero (rest.drop (recordTotal rest)) = true)) :
    restoreBytesAux headerEpoch last t acks lastEpoch rest
      = .error (.scan (.decode f)) := by
  cases f with
  | incomplete => exact absurd rfl hinc
  | checksum =>
      have hnot := hchk rfl
      rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | badMagic =>
      rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | badVersion =>
      rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | badKind =>
      rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | badHeader =>
      rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all
  | tooLarge =>
      rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
      split <;> simp_all

theorem restoreBytesAux_badSequence (headerEpoch : Nat) (last : Option Nat)
    (t : RqTable) (acks : AckList) (lastEpoch : Nat) (rest : List Nat)
    (rec : DecodedRecord) (total : Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .ok rec total)
    (hseq : seqLeLast last rec.seq = true) :
    restoreBytesAux headerEpoch last t acks lastEpoch rest
      = .error (.scan .badSequence) := by
  rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
  split <;> simp_all

theorem restoreBytesAux_ok (headerEpoch : Nat) (last : Option Nat)
    (t : RqTable) (acks : AckList) (lastEpoch : Nat) (rest : List Nat)
    (rec : DecodedRecord) (total : Nat)
    (t' : RqTable) (acks' : AckList) (lastEpoch' : Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .ok rec total)
    (hseq : seqLeLast last rec.seq = false)
    (hstep : restoreStep t acks lastEpoch
      ⟨rec.epoch, rec.flags, rec.payload⟩ = .ok (t', acks', lastEpoch')) :
    restoreBytesAux headerEpoch last t acks lastEpoch rest
      = restoreBytesAux headerEpoch (some rec.seq) t' acks' lastEpoch'
          (rest.drop total) := by
  rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_right hlen]
  split <;> simp_all

def precedesAll (last : Option Nat) (rs : List (Nat × RecPayload)) : Prop :=
  match last with
  | none => True
  | some b => ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs → b < seq

theorem precedesAll_head_false (last : Option Nat)
    (rs : List (Nat × RecPayload)) (seq : Nat) (p : RecPayload) :
    precedesAll last ((seq, p) :: rs) → seqLeLast last seq = false := by
  revert rs seq p
  cases last with
  | none => intros; rfl
  | some b =>
      intro rs seq p hpre
      have hb : b < seq := by
        have hp := hpre
        unfold precedesAll at hp
        exact hp seq p (by simp)
      unfold seqLeLast
      exact decide_eq_false (by omega)

theorem restoreBytesAux_encodeMany (headerEpoch epoch flags : Nat)
    (last : Option Nat) (t : RqTable) (acks : AckList) (lastEpoch : Nat)
    (rs : List (Nat × RecPayload)) (tail : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hpre : precedesAll last rs) :
    restoreBytesAux headerEpoch last t acks lastEpoch
        (encodeMany epoch flags rs ++ tail)
      = (match restoreScanAux t acks lastEpoch
            (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) with
         | .ok (t', acks', lastEpoch') =>
             restoreBytesAux headerEpoch (lastUniv last rs) t' acks' lastEpoch' tail
         | .error e => .error (.request e)) := by
  induction rs generalizing last t acks lastEpoch with
  | nil =>
      simp [encodeMany, restoreScanAux, lastUniv]
  | cons q0 rest ih =>
      obtain ⟨seq0, p0⟩ := q0
      have hrest : encodeMany epoch flags ((seq0, p0) :: rest) ++ tail =
          encodeRecord seq0 epoch flags p0 ++
            (encodeMany epoch flags rest ++ tail) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hmem0 : (seq0, p0) ∈ (seq0, p0) :: rest := by simp
      obtain ⟨hp0, hseq0⟩ := hval seq0 p0 hmem0
      have hseqCheck : seqLeLast last seq0 = false :=
        precedesAll_head_false last rest seq0 p0 hpre
      have hz := allZero_encode_append seq0 epoch flags p0
        (encodeMany epoch flags rest ++ tail)
      have hlen : ¬ (encodeRecord seq0 epoch flags p0 ++
          (encodeMany epoch flags rest ++ tail)).length < recordHeaderBytes := by
        have hl := encode_length seq0 epoch flags p0
        unfold recordHeaderBytes
        rw [List.length_append, hl]
        omega
      have hparse := parseRecordExact_encode_take seq0 epoch flags p0
        (encodeMany epoch flags rest ++ tail) hflags hseq0 hepoch hp0
      let raw0 : RawRec := ⟨epoch, flags, p0⟩
      cases hstep : restoreStep t acks lastEpoch raw0 with
      | error e =>
          have hL : restoreBytesAux headerEpoch last t acks lastEpoch
              (encodeRecord seq0 epoch flags p0 ++
                (encodeMany epoch flags rest ++ tail))
              = .error (.request e) := by
            rw [restoreBytesAux.eq_def, ite_eq_right (by rw [hz]; simp),
              ite_eq_right hlen]
            split <;> simp_all [raw0]
          rw [hL]
          have hmap : (((seq0, p0) :: rest).map
              fun q => (⟨epoch, flags, q.2⟩ : RawRec))
              = raw0 :: rest.map fun q => (⟨epoch, flags, q.2⟩ : RawRec) := rfl
          rw [hmap, restoreScanAux_cons_err t acks lastEpoch raw0
            (rest.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) e hstep]
      | ok res =>
          obtain ⟨t', acks', lastEpoch'⟩ := res
          have hL : restoreBytesAux headerEpoch last t acks lastEpoch
              (encodeRecord seq0 epoch flags p0 ++
                (encodeMany epoch flags rest ++ tail))
              = restoreBytesAux headerEpoch (some seq0) t' acks' lastEpoch'
                  (encodeMany epoch flags rest ++ tail) := by
            rw [restoreBytesAux_ok headerEpoch last t acks lastEpoch
              (encodeRecord seq0 epoch flags p0 ++
                (encodeMany epoch flags rest ++ tail))
              { seq := seq0, epoch := epoch, flags := flags, payload := p0 }
              (40 + payloadLen p0) t' acks' lastEpoch' hz hlen hparse hseqCheck
              (by simpa [raw0] using hstep)]
            have hdrop : (encodeRecord seq0 epoch flags p0 ++
                (encodeMany epoch flags rest ++ tail)).drop (40 + payloadLen p0)
                = encodeMany epoch flags rest ++ tail := by
              rw [← encode_length seq0 epoch flags p0]
              rw [List.drop_append_of_le_length (by omega)]
              rw [List.drop_eq_nil_of_le (as := encodeRecord seq0 epoch flags p0)
                (i := (encodeRecord seq0 epoch flags p0).length) (by omega)]
              simp
            rw [hdrop]
          rw [hL]
          have hmap : (((seq0, p0) :: rest).map
              fun q => (⟨epoch, flags, q.2⟩ : RawRec))
              = raw0 :: rest.map fun q => (⟨epoch, flags, q.2⟩ : RawRec) := rfl
          rw [hmap, restoreScanAux_cons_ok t acks lastEpoch raw0
            (rest.map fun q => (⟨epoch, flags, q.2⟩ : RawRec))
            t' acks' lastEpoch' (by simpa [raw0] using hstep)]
          cases hpw with
          | cons hrel htailPw =>
              rw [ih (some seq0) t' acks' lastEpoch'
                (fun seq p hmem => hval seq p (List.mem_cons_of_mem (seq0, p0) hmem))
                htailPw
                (fun seq p hmem => by
                  have h := hrel (seq, p) hmem
                  exact h)]
              simp [lastUniv]

theorem restoreBytesModel_encodeMany_tailStop (headerEpoch epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hstop : allZero junk = true ∨
      (allZero junk = false ∧ junk.length < recordHeaderBytes) ∨
      (allZero junk = false ∧ ¬ junk.length < recordHeaderBytes ∧
        parseRecordExact (junk.take (recordTotal junk)) = .err .incomplete) ∨
      (allZero junk = false ∧ ¬ junk.length < recordHeaderBytes ∧
        parseRecordExact (junk.take (recordTotal junk)) = .err .checksum ∧
        recordTotal junk ≤ junk.length ∧
        allZero (junk.drop (recordTotal junk)) = true)) :
    restoreBytesModel headerEpoch (encodeMany epoch flags rs ++ junk)
      = liftRestoreOut (restoreModel headerEpoch
          (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec))) := by
  unfold restoreBytesModel restoreModel
  rw [restoreBytesAux_encodeMany headerEpoch epoch flags none [] [] 0 rs junk
    hflags hepoch hval hpw trivial]
  cases hscan : restoreScanAux [] [] 0
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) with
  | ok res =>
      obtain ⟨t, acks, le⟩ := res
      dsimp only
      rw [restoreBytesAux_tail_stop headerEpoch (lastUniv none rs) t acks le junk hstop]
      rfl
  | error e =>
      dsimp only
      rfl

theorem restoreBytesModel_encodeMany_scanErr (headerEpoch epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (junk : List Nat) (f : DecodeFault)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (t : RqTable) (acks : AckList) (le : Nat)
    (hscan : restoreScanAux [] [] 0
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) = .ok (t, acks, le))
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hparse : parseRecordExact (junk.take (recordTotal junk)) = .err f)
    (hinc : f ≠ .incomplete)
    (hchk : f = .checksum → ¬ (recordTotal junk ≤ junk.length ∧
      allZero (junk.drop (recordTotal junk)) = true)) :
    restoreBytesModel headerEpoch (encodeMany epoch flags rs ++ junk)
      = .error (.scan (.decode f)) := by
  unfold restoreBytesModel
  rw [restoreBytesAux_encodeMany headerEpoch epoch flags none [] [] 0 rs junk
    hflags hepoch hval hpw trivial]
  rw [hscan]
  exact restoreBytesAux_parse_err headerEpoch (lastUniv none rs) t acks le junk f
    hjz hjlen hparse hinc hchk

theorem restoreBytesModel_encode_badSequence (headerEpoch epoch flags : Nat)
    (seq1 seq2 : Nat) (p1 p2 : RecPayload) (tail : List Nat)
    (hflags : flags ≤ 1) (hseq1 : seq1 < 2 ^ 64) (hseq2 : seq2 < 2 ^ 64)
    (hepoch : epoch < 2 ^ 32)
    (hp1 : encodablePayload p1) (hp2 : encodablePayload p2)
    (hle : seq2 ≤ seq1)
    (t1 : RqTable) (acks1 : AckList) (le1 : Nat)
    (hstep : restoreStep [] [] 0 ⟨epoch, flags, p1⟩ = .ok (t1, acks1, le1)) :
    restoreBytesModel headerEpoch
      (encodeRecord seq1 epoch flags p1 ++
        (encodeRecord seq2 epoch flags p2 ++ tail))
      = .error (.scan .badSequence) := by
  unfold restoreBytesModel
  have hz1 := allZero_encode_append seq1 epoch flags p1
    (encodeRecord seq2 epoch flags p2 ++ tail)
  have hlen1 : ¬ (encodeRecord seq1 epoch flags p1 ++
      (encodeRecord seq2 epoch flags p2 ++ tail)).length
      < recordHeaderBytes := by
    have hl := encode_length seq1 epoch flags p1
    unfold recordHeaderBytes
    rw [List.length_append, hl]
    omega
  have hparse1 := parseRecordExact_encode_take seq1 epoch flags p1
    (encodeRecord seq2 epoch flags p2 ++ tail) hflags hseq1 hepoch hp1
  have hL1 : restoreBytesAux headerEpoch none [] [] 0
      (encodeRecord seq1 epoch flags p1 ++
        (encodeRecord seq2 epoch flags p2 ++ tail))
      = restoreBytesAux headerEpoch (some seq1) t1 acks1 le1
          (encodeRecord seq2 epoch flags p2 ++ tail) := by
    rw [restoreBytesAux_ok headerEpoch none [] [] 0
      (encodeRecord seq1 epoch flags p1 ++
        (encodeRecord seq2 epoch flags p2 ++ tail))
      { seq := seq1, epoch := epoch, flags := flags, payload := p1 }
      (40 + payloadLen p1) t1 acks1 le1 hz1 hlen1 hparse1 (by rfl) hstep]
    rw [← encode_length seq1 epoch flags p1]
    rw [List.drop_append_of_le_length (by omega)]
    rw [List.drop_eq_nil_of_le (as := encodeRecord seq1 epoch flags p1)
      (i := (encodeRecord seq1 epoch flags p1).length) (by omega)]
    simp
  rw [hL1]
  have hz2 := allZero_encode_append seq2 epoch flags p2 tail
  have hlen2 : ¬ (encodeRecord seq2 epoch flags p2 ++ tail).length
      < recordHeaderBytes := by
    have hl := encode_length seq2 epoch flags p2
    unfold recordHeaderBytes
    rw [List.length_append, hl]
    omega
  have hparse2 := parseRecordExact_encode_take seq2 epoch flags p2 tail
    hflags hseq2 hepoch hp2
  refine restoreBytesAux_badSequence headerEpoch (some seq1) t1 acks1 le1
    (encodeRecord seq2 epoch flags p2 ++ tail)
    { seq := seq2, epoch := epoch, flags := flags, payload := p2 }
    (40 + payloadLen p2) hz2 hlen2 hparse2 ?_
  unfold seqLeLast
  exact decide_eq_true hle

theorem restoreBytesModel_visitor_error_preempts_later_scan_error
    (headerEpoch epoch flags : Nat) (rs : List (Nat × RecPayload)) (tail : List Nat)
    (e : RqErr)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (herrs : restoreScanAux [] [] 0
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) = .error e) :
    restoreBytesModel headerEpoch (encodeMany epoch flags rs ++ tail)
      = .error (.request e) := by
  unfold restoreBytesModel
  rw [restoreBytesAux_encodeMany headerEpoch epoch flags none [] [] 0 rs tail
    hflags hepoch hval hpw trivial]
  rw [herrs]

def w45DupRecs : List (Nat × RecPayload) :=
  [(1, .admit 9 1 7 0 11), (2, .admit 9 1 8 0 11)]

theorem restoreBytesModel_dupConflict_preempts_tail (tail : List Nat) :
    restoreBytesModel 1 (encodeMany 2 0 w45DupRecs ++ tail)
      = .error (.request .conflict) := by
  have hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ w45DupRecs →
      encodablePayload p ∧ seq < 2 ^ 64 := by
    intro seq p hmem
    simp only [w45DupRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
    rcases hmem with h | h
    · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
      exact ⟨by simp [encodablePayload], by simp⟩
    · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
      exact ⟨by simp [encodablePayload], by simp⟩
  apply restoreBytesModel_visitor_error_preempts_later_scan_error 1 2 0
    w45DupRecs tail .conflict (by decide) (by decide) hval (by decide)
  decide

def w45AckRegRecs : List (Nat × RecPayload) :=
  [(1, .ack 9 5), (2, .ack 9 4)]

theorem restoreBytesModel_ackRegression_preempts_tail (tail : List Nat) :
    restoreBytesModel 1 (encodeMany 2 0 w45AckRegRecs ++ tail)
      = .error (.request .corrupt) := by
  have hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ w45AckRegRecs →
      encodablePayload p ∧ seq < 2 ^ 64 := by
    intro seq p hmem
    simp only [w45AckRegRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
    rcases hmem with h | h
    · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
      exact ⟨by simp [encodablePayload], by simp⟩
    · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
      exact ⟨by simp [encodablePayload], by simp⟩
  apply restoreBytesModel_visitor_error_preempts_later_scan_error 1 2 0
    w45AckRegRecs tail .corrupt (by decide) (by decide) hval (by decide)
  decide


def w45AdmitRun : Nat → Nat → List (Nat × RecPayload)
  | 0, _ => []
  | n + 1, s => (s, .admit 9 s 7 0 11) :: w45AdmitRun n (s + 1)

theorem wave45AdmitRun_ge : ∀ (n s : Nat),
    ∀ q ∈ w45AdmitRun n s, s ≤ q.1 := by
  intro n
  induction n with
  | zero => intro s q h; simp [w45AdmitRun] at h
  | succ n ih =>
      intro s q h
      simp only [w45AdmitRun, List.mem_cons] at h
      rcases h with h | h
      · rw [h]
        exact Nat.le_refl s
      · have := ih (s + 1) q h
        omega

theorem wave45AdmitRun_pw : ∀ (n s : Nat),
    List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
      (w45AdmitRun n s) := by
  intro n
  induction n with
  | zero => intro s; simp [w45AdmitRun]
  | succ n ih =>
      intro s
      rw [show w45AdmitRun (n + 1) s =
        (s, .admit 9 s 7 0 11) :: w45AdmitRun n (s + 1) from rfl]
      rw [List.pairwise_cons]
      constructor
      · intro q hq
        have hg := wave45AdmitRun_ge n (s + 1) q hq
        change s < q.1
        omega
      · exact ih (s + 1)

theorem wave45AdmitRun_val : ∀ (n s : Nat), s + n < 2 ^ 64 →
    ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ w45AdmitRun n s →
      encodablePayload p ∧ seq < 2 ^ 64 := by
  intro n
  induction n with
  | zero => intro s _ seq p h; simp [w45AdmitRun] at h
  | succ n ih =>
      intro s hb seq p hmem
      simp only [w45AdmitRun, List.mem_cons] at hmem
      rcases hmem with h | h
      · rw [Prod.mk.injEq] at h
        obtain ⟨h1, h2⟩ := h
        subst h1
        subst h2
        constructor
        · simp only [encodablePayload]
          refine ⟨by decide, ?_, by decide, by decide, by decide⟩
          omega
        · omega
      · exact ih (s + 1) (by omega) seq p h

def w45AckRun : Nat → Nat → List (Nat × RecPayload)
  | 0, _ => []
  | n + 1, s => (s, .ack s 2) :: w45AckRun n (s + 1)

theorem restoreBytesModel_tableFull_preempts_tail (tail : List Nat) :
    restoreBytesModel 1 (encodeMany 2 0 (w45AdmitRun 17 1) ++ tail)
      = .error (.request .tableFull) := by
  have hval : ∀ (seq : Nat) (p : RecPayload),
      (seq, p) ∈ w45AdmitRun 17 1 → encodablePayload p ∧ seq < 2 ^ 64 :=
    wave45AdmitRun_val 17 1 (by decide)
  have hpw := wave45AdmitRun_pw 17 1
  apply restoreBytesModel_visitor_error_preempts_later_scan_error 1 2 0
    (w45AdmitRun 17 1) tail .tableFull (by decide) (by decide) hval hpw
  decide

theorem restoreBytesModel_ackTableFull_preempts_tail (tail : List Nat) :
    restoreBytesModel 1 (encodeMany 2 0 (w45AckRun 17 1) ++ tail)
      = .error (.request .tableFull) := by
  have hge : ∀ (n s : Nat), ∀ q ∈ w45AckRun n s, s ≤ q.1 := by
    intro n
    induction n with
    | zero => intro s q h; simp [w45AckRun] at h
    | succ n ih =>
        intro s q h
        simp only [w45AckRun, List.mem_cons] at h
        rcases h with h | h
        · rw [h]; exact Nat.le_refl s
        · have := ih (s + 1) q h; omega
  have hpwGen : ∀ (n s : Nat),
      List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
        (w45AckRun n s) := by
    intro n
    induction n with
    | zero => intro s; simp [w45AckRun]
    | succ n ih =>
        intro s
        rw [show w45AckRun (n + 1) s =
          (s, .ack s 2) :: w45AckRun n (s + 1) from rfl]
        rw [List.pairwise_cons]
        constructor
        · intro q hq
          have hg := hge n (s + 1) q hq
          change s < q.1
          omega
        · exact ih (s + 1)
  have hvalGen : ∀ (n s : Nat), 1 ≤ s → s + n < 2 ^ 64 →
      ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ w45AckRun n s →
        encodablePayload p ∧ seq < 2 ^ 64 := by
    intro n
    induction n with
    | zero => intro s _ _ seq p h; simp [w45AckRun] at h
    | succ n ih =>
        intro s hs hb seq p hmem
        simp only [w45AckRun, List.mem_cons] at hmem
        rcases hmem with h | h
        · rw [Prod.mk.injEq] at h
          obtain ⟨h1, h2⟩ := h
          subst h1
          subst h2
          constructor
          · simp only [encodablePayload]
            refine ⟨?_, by decide, ?_, by decide⟩ <;> omega
          · omega
        · exact ih (s + 1) (by omega) (by omega) seq p h
  have hval : ∀ (seq : Nat) (p : RecPayload),
      (seq, p) ∈ w45AckRun 17 1 → encodablePayload p ∧ seq < 2 ^ 64 :=
    hvalGen 17 1 (by decide) (by decide)
  have hpw := hpwGen 17 1
  apply restoreBytesModel_visitor_error_preempts_later_scan_error 1 2 0
    (w45AckRun 17 1) tail .tableFull (by decide) (by decide) hval hpw
  decide

def w45EffectMissingRecs : List (Nat × RecPayload) :=
  [(1, .effect 9 1 13 [1, 2])]

theorem restoreBytesModel_effectMissing_preempts_tail (tail : List Nat) :
    restoreBytesModel 1 (encodeMany 2 0 w45EffectMissingRecs ++ tail)
      = .error (.request .corrupt) := by
  have hval : ∀ (seq : Nat) (p : RecPayload),
      (seq, p) ∈ w45EffectMissingRecs → encodablePayload p ∧ seq < 2 ^ 64 := by
    intro seq p hmem
    simp only [w45EffectMissingRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
    obtain ⟨rfl, rfl⟩ := Prod.mk.inj hmem
    refine ⟨?_, by simp⟩
    simp [encodablePayload, maxDataBytes]
  apply restoreBytesModel_visitor_error_preempts_later_scan_error 1 2 0
    w45EffectMissingRecs tail .corrupt (by decide) (by decide) hval (by decide)
  decide

theorem restoreStep_ack_zero_cookie (t : RqTable) (acks : AckList)
    (lastEpoch epoch flags nextSeq : Nat) :
    restoreStep t acks lastEpoch ⟨epoch, flags, .ack 0 nextSeq⟩
      = .error .corrupt := by
  simp [restoreStep, recordRqAck]

theorem restoreStep_ack_zero_seq (t : RqTable) (acks : AckList)
    (lastEpoch epoch flags cookie : Nat) :
    restoreStep t acks lastEpoch ⟨epoch, flags, .ack cookie 0⟩
      = .error .corrupt := by
  simp [restoreStep, recordRqAck]

theorem restoreStep_ack_regress (t : RqTable) (acks : AckList)
    (lastEpoch epoch flags cookie nextSeq cur : Nat)
    (hzero : ¬ (cookie = 0 ∨ nextSeq = 0))
    (hfind : findAck acks cookie = some cur) (hlt : nextSeq < cur) :
    restoreStep t acks lastEpoch ⟨epoch, flags, .ack cookie nextSeq⟩
      = .error .corrupt := by
  simp [restoreStep, recordRqAck_regress acks cookie nextSeq cur hzero hfind hlt]

theorem restoreBytesModel_shortTail_retires_complete :
    restoreBytesModel 1
      (encodeMany 2 0 wave44AckRecs ++ (1 :: List.replicate 9 0))
      = .ok ([], [(9, 2)], 1) := by
  have hstop : allZero (1 :: List.replicate 9 0) = false ∧
      (1 :: List.replicate 9 0).length < recordHeaderBytes := by
    constructor <;> decide
  rw [restoreBytesModel_encodeMany_tailStop 1 2 0 wave44AckRecs
    (1 :: List.replicate 9 0) (by decide) (by decide)
    wave44AckRecs_val wave44AckRecs_pw (Or.inr (Or.inl hstop))]
  have hm : (wave44AckRecs.map fun q => (⟨2, 0, q.2⟩ : RawRec)) =
      [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .result 9 1 0 17 [3]⟩,
       ⟨2, 0, .ack 9 2⟩] := rfl
  rw [hm, restoreModel_closed_ack_retires_complete]
  rfl

def w45UnsettledRecs : List (Nat × RecPayload) :=
  [(1, .admit 9 1 7 0 11), (2, .ack 9 2)]

theorem restoreBytesModel_shortTail_unsettled_corrupt :
    restoreBytesModel 1
      (encodeMany 2 0 w45UnsettledRecs ++ (1 :: List.replicate 9 0))
      = .error (.request .corrupt) := by
  have hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ w45UnsettledRecs →
      encodablePayload p ∧ seq < 2 ^ 64 := by
    intro seq p hmem
    simp only [w45UnsettledRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
    rcases hmem with h | h
    · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
      exact ⟨by simp [encodablePayload], by simp⟩
    · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
      exact ⟨by simp [encodablePayload], by simp⟩
  have hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
      w45UnsettledRecs := by decide
  have hstop : allZero (1 :: List.replicate 9 0) = false ∧
      (1 :: List.replicate 9 0).length < recordHeaderBytes := by
    constructor <;> decide
  rw [restoreBytesModel_encodeMany_tailStop 1 2 0 w45UnsettledRecs
    (1 :: List.replicate 9 0) (by decide) (by decide)
    hval hpw (Or.inr (Or.inl hstop))]
  have hm : (w45UnsettledRecs.map fun q => (⟨2, 0, q.2⟩ : RawRec)) =
      [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .ack 9 2⟩] := rfl
  rw [hm, restoreModel_closed_ack_unsettled_corrupt]
  rfl

theorem restoreBytesModel_attach_agrees (h : SegmentHeader) (epoch flags : Nat)
    (rs : List (Nat × RecPayload)) (k next : Nat)
    (hs : h.serviceName < 2 ^ 64) (he : h.instanceEpoch < 2 ^ 32)
    (hb : h.segmentBytes < 2 ^ 32)
    (hcap : (encodeSegmentHeader h).length +
      (encodeMany epoch flags rs ++ List.replicate k 0).length = h.segmentBytes)
    (hnext : appendSeq (lastUniv none rs) = some next)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (t : RqTable) (acks : AckList) (previous : Nat)
    (hrest : restoreBytesModel h.instanceEpoch
      (encodeMany epoch flags rs ++ List.replicate k 0) = .ok (t, acks, previous)) :
    ∃ log,
      attachLogFromBytesModel
          (encodeSegmentHeader h ++
            (encodeMany epoch flags rs ++ List.replicate k 0)) = .ok log ∧
      log.table = t ∧ log.acks = acks ∧ log.epoch = previous := by
  have hmodel : liftRestoreOut (restoreModel h.instanceEpoch
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)))
        = .ok (t, acks, previous) := by
    have := hrest
    rw [restoreBytesModel_encodeMany_tailStop h.instanceEpoch epoch flags rs
      (List.replicate k 0) hflags hepoch hval hpw
      (Or.inl (allZero_replicate k))] at this
    exact this
  cases hres : restoreModel h.instanceEpoch
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) with
  | error e =>
      rw [hres] at hmodel
      simp [liftRestoreOut] at hmodel
  | ok res =>
      obtain ⟨t', acks', prev'⟩ := res
      rw [hres] at hmodel
      simp [liftRestoreOut] at hmodel
      obtain ⟨rfl, rfl, rfl⟩ := hmodel
      have hrestRaw : restoreModel h.instanceEpoch
          (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec))
          = .ok (t', acks', prev') := hres
      have hrestD : restoreModel h.instanceEpoch
          ((decodedMany epoch flags rs).map decodedToRaw)
          = .ok (t', acks', prev') := by
        rw [map_decodedToRaw_decodedMany]
        exact hrestRaw
      obtain ⟨log, hatt, _, _, hep, htab, hack, _, _⟩ :=
        attachLogFromBytesModel_canon h epoch flags rs k next hs he hb hcap hnext
          hflags hepoch hval hpw t' acks' prev' hrestD
      exact ⟨log, hatt, htab, hack, hep⟩

set_option linter.unusedVariables false in
def queryBytesScanAux (id : ReqId) (expected : Nat) (last : Option Nat)
    (found : Option (Nat × List Nat)) (rest : List Nat) :
    Except Unit (Option (Nat × List Nat)) :=
  if allZero rest = true then
    .ok found
  else if rest.length < recordHeaderBytes then
    .ok found
  else
    match hparse : parseRecordExact (rest.take (recordTotal rest)) with
    | .ok rec total =>
        if seqLeLast last rec.seq then
          .error ()
        else
          queryBytesScanAux id expected (some rec.seq)
            (match matchesComplete
                (⟨rec.epoch, rec.flags, rec.payload⟩ : RawRec) id expected with
             | some res => some res
             | none => found)
            (rest.drop total)
    | .err .incomplete => .ok found
    | .err .checksum =>
        let total := recordTotal rest
        if total ≤ rest.length ∧ allZero (rest.drop total) = true then
          .ok found
        else .error ()
    | .err _ => .error ()
termination_by rest.length
decreasing_by
  have hb := parseRecordExact_ok_bounds hparse
  have htake : (rest.take (recordTotal rest)).length ≤ rest.length := by
    rw [List.length_take]
    exact Nat.min_le_right _ _
  have hle : total ≤ rest.length := by omega
  have hpos : 0 < total := by
    have h40 : recordHeaderBytes = 40 := rfl
    omega
  rw [List.length_drop]
  omega

def lastCompleteResultBytes (id : ReqId) (expected : Nat) (bytes : List Nat) :
    Option (Nat × List Nat) :=
  match queryBytesScanAux id expected none none bytes with
  | .ok found => found
  | .error () => none

def queryBytesModel (table : RqTable) (bytes : List Nat) (id : ReqId) :
    QueryLiveOut :=
  match findRq table id with
  | none => .ok .notFound
  | some e =>
      match e.state with
      | .admitted => .ok .inProgress
      | .effectPending => .ok (.unknown none)
      | .unknown s => .ok (.unknown (some s))
      | .complete s =>
          match lastCompleteResultBytes id s bytes with
          | some (status, data) => .ok (.complete status data)
          | none => .corrupt

def scanMatchList (id : ReqId) (expected : Nat)
    (found : Option (Nat × List Nat)) (rs : List RawRec) :
    Option (Nat × List Nat) :=
  match rs with
  | [] => found
  | r :: rest =>
      scanMatchList id expected
        (match matchesComplete r id expected with
         | some res => some res
         | none => found) rest

theorem queryBytesScanAux_ok (id : ReqId) (expected : Nat)
    (last : Option Nat) (found : Option (Nat × List Nat)) (rest : List Nat)
    (rec : DecodedRecord) (total : Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .ok rec total)
    (hseq : seqLeLast last rec.seq = false) :
    queryBytesScanAux id expected last found rest
      = queryBytesScanAux id expected (some rec.seq)
          (match matchesComplete
              (⟨rec.epoch, rec.flags, rec.payload⟩ : RawRec) id expected with
           | some res => some res
           | none => found)
          (rest.drop total) := by
  rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
    ite_eq_right hlen]
  split <;> simp_all

theorem queryBytesScanAux_tail_stop (id : ReqId) (expected : Nat)
    (last : Option Nat) (found : Option (Nat × List Nat)) (rest : List Nat)
    (hstop : allZero rest = true ∨
      (allZero rest = false ∧ rest.length < recordHeaderBytes) ∨
      (allZero rest = false ∧ ¬ rest.length < recordHeaderBytes ∧
        parseRecordExact (rest.take (recordTotal rest)) = .err .incomplete) ∨
      (allZero rest = false ∧ ¬ rest.length < recordHeaderBytes ∧
        parseRecordExact (rest.take (recordTotal rest)) = .err .checksum ∧
        recordTotal rest ≤ rest.length ∧
        allZero (rest.drop (recordTotal rest)) = true)) :
    queryBytesScanAux id expected last found rest = .ok found := by
  rcases hstop with hz | ⟨hnz, hlen⟩ | ⟨hnz, hlen, hinc⟩ | ⟨hnz, hlen, hchk, hboth⟩
  · rw [queryBytesScanAux.eq_def, ite_eq_left hz]
  · rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp), ite_eq_left hlen]
  · rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
      ite_eq_right hlen]
    split <;> simp_all
  · rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
      ite_eq_right hlen]
    split <;> simp_all

theorem queryBytesScanAux_badSequence (id : ReqId) (expected : Nat)
    (last : Option Nat) (found : Option (Nat × List Nat)) (rest : List Nat)
    (rec : DecodedRecord) (total : Nat)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .ok rec total)
    (hseq : seqLeLast last rec.seq = true) :
    queryBytesScanAux id expected last found rest = .error () := by
  rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
    ite_eq_right hlen]
  split <;> simp_all

theorem queryBytesScanAux_err (id : ReqId) (expected : Nat)
    (last : Option Nat) (found : Option (Nat × List Nat)) (rest : List Nat)
    (f : DecodeFault)
    (hnz : allZero rest = false)
    (hlen : ¬ rest.length < recordHeaderBytes)
    (hparse : parseRecordExact (rest.take (recordTotal rest)) = .err f)
    (hinc : f ≠ .incomplete)
    (hchk : f = .checksum → ¬ (recordTotal rest ≤ rest.length ∧
      allZero (rest.drop (recordTotal rest)) = true)) :
    queryBytesScanAux id expected last found rest = .error () := by
  cases f with
  | incomplete => exact absurd rfl hinc
  | checksum =>
      have hnot := hchk rfl
      rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
        ite_eq_right hlen]
      split <;> simp_all
  | badMagic =>
      rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
        ite_eq_right hlen]
      split <;> simp_all
  | badVersion =>
      rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
        ite_eq_right hlen]
      split <;> simp_all
  | badKind =>
      rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
        ite_eq_right hlen]
      split <;> simp_all
  | badHeader =>
      rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
        ite_eq_right hlen]
      split <;> simp_all
  | tooLarge =>
      rw [queryBytesScanAux.eq_def, ite_eq_right (by rw [hnz]; simp),
        ite_eq_right hlen]
      split <;> simp_all

theorem queryBytesScanAux_encodeMany (id : ReqId) (expected : Nat)
    (epoch flags : Nat) (last : Option Nat)
    (found : Option (Nat × List Nat))
    (rs : List (Nat × RecPayload)) (tail : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hpre : precedesAll last rs) :
    queryBytesScanAux id expected last found (encodeMany epoch flags rs ++ tail)
      = queryBytesScanAux id expected (lastUniv last rs)
          (scanMatchList id expected found
            (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec))) tail := by
  induction rs generalizing last found with
  | nil =>
      simp [encodeMany, lastUniv, scanMatchList]
  | cons q0 rest ih =>
      obtain ⟨seq0, p0⟩ := q0
      have hrest : encodeMany epoch flags ((seq0, p0) :: rest) ++ tail =
          encodeRecord seq0 epoch flags p0 ++
            (encodeMany epoch flags rest ++ tail) := by
        simp [encodeMany, List.append_assoc]
      rw [hrest]
      have hmem0 : (seq0, p0) ∈ (seq0, p0) :: rest := by simp
      obtain ⟨hp0, hseq0⟩ := hval seq0 p0 hmem0
      have hseqCheck : seqLeLast last seq0 = false :=
        precedesAll_head_false last rest seq0 p0 hpre
      have hz := allZero_encode_append seq0 epoch flags p0
        (encodeMany epoch flags rest ++ tail)
      have hlen : ¬ (encodeRecord seq0 epoch flags p0 ++
          (encodeMany epoch flags rest ++ tail)).length < recordHeaderBytes := by
        have hl := encode_length seq0 epoch flags p0
        unfold recordHeaderBytes
        rw [List.length_append, hl]
        omega
      have hparse := parseRecordExact_encode_take seq0 epoch flags p0
        (encodeMany epoch flags rest ++ tail) hflags hseq0 hepoch hp0
      rw [queryBytesScanAux_ok id expected last found
        (encodeRecord seq0 epoch flags p0 ++
          (encodeMany epoch flags rest ++ tail))
        { seq := seq0, epoch := epoch, flags := flags, payload := p0 }
        (40 + payloadLen p0) hz hlen hparse hseqCheck]
      have hdrop : (encodeRecord seq0 epoch flags p0 ++
          (encodeMany epoch flags rest ++ tail)).drop (40 + payloadLen p0)
          = encodeMany epoch flags rest ++ tail := by
        rw [← encode_length seq0 epoch flags p0]
        rw [List.drop_append_of_le_length (by omega)]
        rw [List.drop_eq_nil_of_le (as := encodeRecord seq0 epoch flags p0)
          (i := (encodeRecord seq0 epoch flags p0).length) (by omega)]
        simp
      rw [hdrop]
      have hmap : (((seq0, p0) :: rest).map
          fun q => (⟨epoch, flags, q.2⟩ : RawRec)) =
          (⟨epoch, flags, p0⟩ : RawRec) ::
            rest.map fun q => (⟨epoch, flags, q.2⟩ : RawRec) := rfl
      rw [hmap]
      rw [ih (some seq0)
        (match matchesComplete (⟨epoch, flags, p0⟩ : RawRec) id expected with
         | some res => some res
         | none => found)
        (fun seq p hmem => hval seq p (List.mem_cons_of_mem (seq0, p0) hmem))
        (by
          cases hpw with
          | cons _ htailPw => exact htailPw)
        (fun seq p hmem => by
          cases hpw with
          | cons hrel _ =>
              have hh := hrel (seq, p) hmem
              exact hh)]
      simp [lastUniv, scanMatchList]

theorem scanMatchList_eq_lastCompleteResult_or (id : ReqId) (expected : Nat)
    (found : Option (Nat × List Nat)) (rs : List RawRec) :
    scanMatchList id expected found rs
      = match lastCompleteResult rs id expected with
        | some res => some res
        | none => found := by
  induction rs generalizing found with
  | nil => simp [scanMatchList, lastCompleteResult]
  | cons r rest ih =>
      unfold scanMatchList
      rw [ih (match matchesComplete r id expected with
        | some res => some res
        | none => found)]
      cases h : lastCompleteResult rest id expected with
      | none =>
          simp [lastCompleteResult, h]
      | some res =>
          simp [lastCompleteResult, h]

theorem lastCompleteResultBytes_encodeMany_tailStop (id : ReqId) (expected : Nat)
    (epoch flags : Nat) (rs : List (Nat × RecPayload)) (junk : List Nat)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hstop : allZero junk = true ∨
      (allZero junk = false ∧ junk.length < recordHeaderBytes) ∨
      (allZero junk = false ∧ ¬ junk.length < recordHeaderBytes ∧
        parseRecordExact (junk.take (recordTotal junk)) = .err .incomplete) ∨
      (allZero junk = false ∧ ¬ junk.length < recordHeaderBytes ∧
        parseRecordExact (junk.take (recordTotal junk)) = .err .checksum ∧
        recordTotal junk ≤ junk.length ∧
        allZero (junk.drop (recordTotal junk)) = true)) :
    lastCompleteResultBytes id expected (encodeMany epoch flags rs ++ junk)
      = lastCompleteResult
          (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) id expected := by
  unfold lastCompleteResultBytes
  rw [queryBytesScanAux_encodeMany id expected epoch flags none none rs junk
    hflags hepoch hval hpw trivial]
  rw [queryBytesScanAux_tail_stop id expected (lastUniv none rs)
    (scanMatchList id expected none
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec))) junk hstop]
  simp only
  rw [scanMatchList_eq_lastCompleteResult_or]
  cases h : lastCompleteResult
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) id expected <;> simp

theorem lastCompleteResultBytes_encodeMany_err (id : ReqId) (expected : Nat)
    (epoch flags : Nat) (rs : List (Nat × RecPayload)) (junk : List Nat)
    (f : DecodeFault)
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hjz : allZero junk = false)
    (hjlen : ¬ junk.length < recordHeaderBytes)
    (hparse : parseRecordExact (junk.take (recordTotal junk)) = .err f)
    (hinc : f ≠ .incomplete)
    (hchk : f = .checksum → ¬ (recordTotal junk ≤ junk.length ∧
      allZero (junk.drop (recordTotal junk)) = true)) :
    lastCompleteResultBytes id expected (encodeMany epoch flags rs ++ junk) = none := by
  unfold lastCompleteResultBytes
  rw [queryBytesScanAux_encodeMany id expected epoch flags none none rs junk
    hflags hepoch hval hpw trivial]
  rw [queryBytesScanAux_err id expected (lastUniv none rs)
    (scanMatchList id expected none
      (rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec))) junk f
    hjz hjlen hparse hinc hchk]

theorem queryLog_eq_queryBytesModel_canon (log : RqLog) (id : ReqId)
    (epoch flags k : Nat) (rs : List (Nat × RecPayload))
    (hflags : flags ≤ 1) (hepoch : epoch < 2 ^ 32)
    (hval : ∀ (seq : Nat) (p : RecPayload), (seq, p) ∈ rs →
      encodablePayload p ∧ seq < 2 ^ 64)
    (hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1) rs)
    (hrecs : log.recs = rs.map fun q => (⟨epoch, flags, q.2⟩ : RawRec)) :
    queryLog log id
      = queryBytesModel log.table
          (encodeMany epoch flags rs ++ List.replicate k 0) id := by
  unfold queryLog queryBytesModel
  cases hfind : findRq log.table id with
  | none =>
      simp
  | some e =>
      cases hstate : e.state with
      | admitted => simp [hstate]
      | effectPending => simp [hstate]
      | unknown s => simp [hstate]
      | complete s =>
          simp only [hstate]
          rw [hrecs]
          have hb := lastCompleteResultBytes_encodeMany_tailStop id s epoch flags rs
            (List.replicate k 0) hflags hepoch hval hpw
            (Or.inl (allZero_replicate k))
          rw [hb]

def w45TwoResultRecs : List (Nat × RecPayload) :=
  [(1, .result 9 1 0 17 [3]), (2, .result 9 1 0 19 [4])]

def w45UnknownRecs : List (Nat × RecPayload) :=
  [(1, .result 9 1 0 17 [3])]

theorem lastCompleteResultBytes_selects_last_ignoring_unknown :
    lastCompleteResultBytes (mkReqId 9 1) 0
        (encodeMany 2 0 w45TwoResultRecs ++ List.replicate 8 0)
      = some (0, [4]) ∧
    lastCompleteResultBytes (mkReqId 9 1) 0
        (encodeMany 2 1 w45UnknownRecs ++ List.replicate 8 0) = none := by
  constructor
  · have hval : ∀ (seq : Nat) (p : RecPayload),
        (seq, p) ∈ w45TwoResultRecs → encodablePayload p ∧ seq < 2 ^ 64 := by
      intro seq p hmem
      simp only [w45TwoResultRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
      rcases hmem with h | h
      · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
        exact ⟨by simp [encodablePayload, maxDataBytes], by simp⟩
      · obtain ⟨rfl, rfl⟩ := Prod.mk.inj h
        exact ⟨by simp [encodablePayload, maxDataBytes], by simp⟩
    have hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
        w45TwoResultRecs := by decide
    rw [lastCompleteResultBytes_encodeMany_tailStop (mkReqId 9 1) 0 2 0
      w45TwoResultRecs (List.replicate 8 0) (by decide) (by decide)
      hval hpw (Or.inl (allZero_replicate 8))]
    have hm : (w45TwoResultRecs.map fun q => (⟨2, 0, q.2⟩ : RawRec)) =
        [⟨2, 0, .result 9 1 0 17 [3]⟩, ⟨2, 0, .result 9 1 0 19 [4]⟩] := rfl
    rw [hm]
    exact lastCompleteResult_two_matches (mkReqId 9 1) 0 2 2 0 0 17 19 0 0 [3] [4]
      (by decide) (by decide) (by decide) (by decide)
  · have hval : ∀ (seq : Nat) (p : RecPayload),
        (seq, p) ∈ w45UnknownRecs → encodablePayload p ∧ seq < 2 ^ 64 := by
      intro seq p hmem
      simp only [w45UnknownRecs, List.mem_cons, List.not_mem_nil, or_false] at hmem
      obtain ⟨rfl, rfl⟩ := Prod.mk.inj hmem
      exact ⟨by simp [encodablePayload, maxDataBytes], by simp⟩
    have hpw : List.Pairwise (fun a b : Nat × RecPayload => a.1 < b.1)
        w45UnknownRecs := by decide
    rw [lastCompleteResultBytes_encodeMany_tailStop (mkReqId 9 1) 0 2 1
      w45UnknownRecs (List.replicate 8 0) (by decide) (by decide)
      hval hpw (Or.inl (allZero_replicate 8))]
    have hm : (w45UnknownRecs.map fun q => (⟨2, 1, q.2⟩ : RawRec)) =
        [⟨2, 1, .result 9 1 0 17 [3]⟩] := rfl
    rw [hm]
    simp [lastCompleteResult, matchesComplete, flagsUnknown]

theorem queryBytesModel_complete_missing_corrupt (table : RqTable)
    (bytes : List Nat) (id : ReqId) (e : RqEntry) (s : Nat)
    (hfind : findRq table id = some e)
    (hstate : e.state = .complete s)
    (hmissing : lastCompleteResultBytes id s bytes = none) :
    queryBytesModel table bytes id = .corrupt := by
  unfold queryBytesModel
  rw [hfind]
  simp [hstate, hmissing]

end RecoveryWAL
end Formal
