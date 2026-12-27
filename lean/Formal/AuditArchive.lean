import Formal.AuditQuery

/-! R1 P5 capability-history sealing archive reference model.

    Models capability history in `arch/x86_64/kernel/src/bootstrap.rs`.
    Active capability history is a list
    of immutable `Record`s; fully retired records (handle not live and not on
    any live capability's ancestor chain) may be sealed into a bounded archive
    with a rolling FNV-1a-style digest chain. Sealing is atomic: verification,
    capacity and eligibility failures leave every state field unchanged and
    append/modify no audit log event or reservation. Archive queries match the
    full `(slot, generation)` handle; archive integrity failures fail closed
    and are explicit in this reference API.

    Explicitly out of model / unproven: concrete byte layout and collision
    resistance of FNV-1a, persistence and power-loss behaviour, Store/VFS
    dependency, cross-core concurrency beyond a single state lock, Rust
    refinement or source extraction, archive permissions/confidentiality,
    archival ordering across multiple compaction rounds (this model preserves
    active-list order within each round only), and audit payload completeness. -/

namespace Formal.AuditArchive

structure Handle where
  slot : Nat
  gen : Nat
deriving DecidableEq, Repr

structure Record where
  handle : Handle
  capId : Nat
  parent : Option Handle
  payload : Nat
deriving DecidableEq, Repr

structure Sealed where
  record : Record
  digest : Nat
deriving DecidableEq, Repr

inductive Err where
  | archiveFull
  | tampered
  | truncated
deriving DecidableEq, Repr

structure Compaction where
  sealed : Nat
  remaining : Nat
deriving DecidableEq, Repr

/-- Abstract rolling hash (concrete FNV-1a byte layout is unproven). -/
abbrev Hash := Nat → Record → Nat

def chainDigest (hash : Hash) : Nat → List Record → Nat
  | prev, [] => prev
  | prev, r :: rs => chainDigest hash (hash prev r) rs

def entriesDigestOk (hash : Hash) : Nat → List Sealed → Bool
  | _, [] => true
  | prev, e :: rest =>
      (decide (e.digest = hash prev e.record) && entriesDigestOk hash e.digest rest)

/-- State projection of the kernel's `BootstrapState` relevant to P5. -/
structure State where
  active : List Record
  sealed : List Sealed
  claimed : Nat
  digest : Nat
  liveHandles : List Handle
  liveChains : List (List Handle)
  auditLog : List Nat
  auditReserved : Nat
  authTable : List Handle
deriving DecidableEq, Repr

/-- Seal eligibility: the full handle is not live and occurs in no live chain. -/
def eligible (s : State) (r : Record) : Bool :=
  (!decide (r.handle ∈ s.liveHandles)) &&
    (!s.liveChains.any (fun ch => decide (r.handle ∈ ch)))

/-- Archive check: capacity, claimed/length match, per-entry chain digest and
    final digest. Missing slots/truncation surface as `truncated`; content or
    digest changes that break the chain surface as `tampered`. -/
def verify (hash : Hash) (seed : Nat) (maxArchive : Nat) (s : State) :
    Except Err Unit :=
  if s.claimed > maxArchive then
    Except.error .truncated
  else if s.sealed.length ≠ s.claimed then
    Except.error .truncated
  else if entriesDigestOk hash seed s.sealed = false then
    Except.error .tampered
  else if chainDigest hash seed (s.sealed.map Sealed.record) ≠ s.digest then
    Except.error .tampered
  else
    Except.ok ()

/-- Rolling seal of a list of records from a previous digest. -/
def sealList (hash : Hash) : Nat → List Record → List Sealed × Nat
  | prev, [] => ([], prev)
  | prev, r :: rs =>
      let d := hash prev r
      let rest := sealList hash d rs
      ({ record := r, digest := d } :: rest.1, rest.2)

/-- Compact retired, non-live-chain history into the archive. Failures return
    the original state unchanged. -/
def compact (hash : Hash) (seed : Nat) (maxArchive : Nat) (s : State) :
    State × Except Err Compaction :=
  match verify hash seed maxArchive s with
  | Except.error e => (s, Except.error e)
  | Except.ok _ =>
    let toSeal := s.active.filter (fun r => eligible s r)
    let kept := s.active.filter (fun r => !eligible s r)
    if toSeal = [] then
      (s, Except.ok { sealed := 0, remaining := s.active.length })
    else if s.claimed + toSeal.length > maxArchive then
      (s, Except.error .archiveFull)
    else
      let appended := sealList hash s.digest toSeal
      ({ s with active := kept,
                sealed := s.sealed ++ appended.1,
                claimed := s.claimed + toSeal.length,
                digest := appended.2 },
       Except.ok { sealed := toSeal.length, remaining := kept.length })

/-! ## Verification and integrity -/

theorem verify_intact (hash : Hash) (seed maxArchive : Nat) (s : State)
    (hcount : ¬ s.claimed > maxArchive)
    (hlen : s.sealed.length = s.claimed)
    (hentries : entriesDigestOk hash seed s.sealed = true)
    (hfinal : chainDigest hash seed (s.sealed.map Sealed.record) = s.digest) :
    verify hash seed maxArchive s = Except.ok () := by
  unfold verify
  simp [hcount, hlen, hentries, hfinal]

theorem verify_claimed_too_large (hash : Hash) (seed maxArchive : Nat) (s : State)
    (h : s.claimed > maxArchive) :
    verify hash seed maxArchive s = Except.error .truncated := by
  unfold verify
  simp [h]

theorem verify_length_mismatch (hash : Hash) (seed maxArchive : Nat) (s : State)
    (hcount : ¬ s.claimed > maxArchive) (hlen : s.sealed.length ≠ s.claimed) :
    verify hash seed maxArchive s = Except.error .truncated := by
  unfold verify
  simp [hcount, hlen]

theorem verify_entries_digest_mismatch (hash : Hash) (seed maxArchive : Nat) (s : State)
    (hcount : ¬ s.claimed > maxArchive) (hlen : s.sealed.length = s.claimed)
    (hentries : entriesDigestOk hash seed s.sealed = false) :
    verify hash seed maxArchive s = Except.error .tampered := by
  unfold verify
  simp [hcount, hlen, hentries]

theorem verify_final_digest_mismatch (hash : Hash) (seed maxArchive : Nat) (s : State)
    (hcount : ¬ s.claimed > maxArchive) (hlen : s.sealed.length = s.claimed)
    (hentries : entriesDigestOk hash seed s.sealed = true)
    (hfinal : chainDigest hash seed (s.sealed.map Sealed.record) ≠ s.digest) :
    verify hash seed maxArchive s = Except.error .tampered := by
  unfold verify
  simp [hcount, hlen, hentries, hfinal]

/-! ## Compaction: atomicity, capacity and content -/

theorem compact_verify_error_preserves (hash : Hash) (seed maxArchive : Nat) (s : State)
    (e : Err) (h : verify hash seed maxArchive s = Except.error e) :
    compact hash seed maxArchive s = (s, Except.error e) := by
  unfold compact
  rw [h]

theorem compact_failure_preserves (hash : Hash) (seed maxArchive : Nat) (s : State)
    (e : Err)
    (h : (compact hash seed maxArchive s).2 = Except.error e) :
    (compact hash seed maxArchive s).1 = s := by
  unfold compact at h ⊢
  cases hv : verify hash seed maxArchive s with
  | error err =>
      simp only [hv] at h ⊢
  | ok u =>
      simp only [hv] at h ⊢
      by_cases hzero : (s.active.filter (fun r => eligible s r)) = []
      · simp only [ite_eq_left hzero] at h ⊢
      · simp only [ite_eq_right hzero] at h ⊢
        by_cases hfull : s.claimed + (s.active.filter (fun r => eligible s r)).length > maxArchive
        · simp only [ite_eq_left hfull] at h ⊢
        · simp only [ite_eq_right hfull] at h ⊢
          simp at h

theorem compact_archive_full_preserves (hash : Hash) (seed maxArchive : Nat) (s : State)
    (hverify : verify hash seed maxArchive s = Except.ok ())
    (hnonempty : (s.active.filter (fun r => eligible s r)) ≠ [])
    (hfull : s.claimed + (s.active.filter (fun r => eligible s r)).length > maxArchive) :
    compact hash seed maxArchive s = (s, Except.error .archiveFull) := by
  unfold compact
  rw [hverify]
  dsimp only
  rw [ite_eq_right hnonempty, ite_eq_left hfull]

theorem compact_no_eligible_noop (hash : Hash) (seed maxArchive : Nat) (s : State)
    (hverify : verify hash seed maxArchive s = Except.ok ())
    (hnone : (s.active.filter (fun r => eligible s r)) = []) :
    compact hash seed maxArchive s =
      (s, Except.ok { sealed := 0, remaining := s.active.length }) := by
  unfold compact
  rw [hverify]
  dsimp only
  rw [ite_eq_left hnone]

theorem compact_keeps_ineligible (hash : Hash) (seed maxArchive : Nat) (s : State)
    (r : Record) (hr : r ∈ s.active) (hkeep : eligible s r = false) :
    r ∈ (compact hash seed maxArchive s).1.active := by
  unfold compact
  cases hv : verify hash seed maxArchive s with
  | error e => exact hr
  | ok u =>
      dsimp only
      by_cases hzero : (s.active.filter (fun r => eligible s r)) = []
      · rw [ite_eq_left hzero]
        exact hr
      · rw [ite_eq_right hzero]
        by_cases hfull : s.claimed + (s.active.filter (fun r => eligible s r)).length > maxArchive
        · rw [ite_eq_left hfull]
          exact hr
        · rw [ite_eq_right hfull]
          rw [List.mem_filter]
          exact ⟨hr, by simp [hkeep]⟩

/-- A record that is eligible in the pre-state belongs to the filter list. -/
theorem mem_sealable_of_eligible (s : State) (r : Record) (hr : r ∈ s.active)
    (h : eligible s r = true) :
    r ∈ s.active.filter (fun r => eligible s r) := by
  simp only [List.mem_filter]
  exact ⟨hr, h⟩

theorem compact_seals_only_eligible (s : State)
    (r : Record) (hr : r ∈ (s.active.filter (fun r => eligible s r))) :
    eligible s r = true := by
  simp only [List.mem_filter] at hr
  exact hr.2

theorem sealList_records (hash : Hash) (prev : Nat) (rs : List Record) :
    (sealList hash prev rs).1.map Sealed.record = rs := by
  induction rs generalizing prev with
  | nil => simp [sealList]
  | cons r rest ih =>
      simp [sealList, ih]

/-- Compaction never drops a sealed record from the archive prefix. -/
theorem compact_keeps_old_archive (hash : Hash) (seed maxArchive : Nat) (s : State)
    (e : Sealed) (he : e ∈ s.sealed) :
    e ∈ (compact hash seed maxArchive s).1.sealed := by
  unfold compact
  cases hv : verify hash seed maxArchive s with
  | error err => exact he
  | ok u =>
      dsimp only
      by_cases hzero : (s.active.filter (fun r => eligible s r)) = []
      · rw [ite_eq_left hzero]
        exact he
      · rw [ite_eq_right hzero]
        by_cases hfull : s.claimed + (s.active.filter (fun r => eligible s r)).length > maxArchive
        · rw [ite_eq_left hfull]
          exact he
        · rw [ite_eq_right hfull]
          simp only [List.mem_append]
          exact Or.inl he

/-- All pre-existing active records are kept in active or sealed by compaction. -/
theorem compact_keeps_all_active (hash : Hash) (seed maxArchive : Nat) (s : State)
    (r : Record) (hr : r ∈ s.active) :
    r ∈ (compact hash seed maxArchive s).1.active ∨
      ∃ e ∈ (compact hash seed maxArchive s).1.sealed, e.record = r := by
  by_cases helig : eligible s r = true
  · unfold compact
    cases hv : verify hash seed maxArchive s with
    | error err => left; exact hr
    | ok u =>
        dsimp only
        by_cases hzero : (s.active.filter (fun r => eligible s r)) = []
        · left
          rw [ite_eq_left hzero]
          exact hr
        · rw [ite_eq_right hzero]
          by_cases hfull : s.claimed + (s.active.filter (fun r => eligible s r)).length > maxArchive
          · left
            rw [ite_eq_left hfull]
            exact hr
          · rw [ite_eq_right hfull]
            right
            have hmem := mem_sealable_of_eligible s r hr helig
            have hmap : r ∈ (sealList hash s.digest
                (s.active.filter (fun r => eligible s r))).1.map Sealed.record := by
              rw [sealList_records]
              exact hmem
            rcases List.mem_map.mp hmap with ⟨e, he, hrec⟩
            exact ⟨e, by simp only [List.mem_append]; exact Or.inr he, hrec⟩
  · have hfalse : eligible s r = false := by
      cases h : eligible s r <;> simp_all
    left
    exact compact_keeps_ineligible hash seed maxArchive s r hr hfalse

/-- Compaction never changes the audit log content or its reservation. -/
theorem compact_audit_unchanged (hash : Hash) (seed maxArchive : Nat) (s : State) :
    (compact hash seed maxArchive s).1.auditLog = s.auditLog ∧
      (compact hash seed maxArchive s).1.auditReserved = s.auditReserved := by
  unfold compact
  cases hv : verify hash seed maxArchive s with
  | error e => exact ⟨rfl, rfl⟩
  | ok u =>
      dsimp only
      by_cases hzero : (s.active.filter (fun r => eligible s r)) = []
      · rw [ite_eq_left hzero]; exact ⟨rfl, rfl⟩
      · rw [ite_eq_right hzero]
        by_cases hfull : s.claimed + (s.active.filter (fun r => eligible s r)).length > maxArchive
        · rw [ite_eq_left hfull]; exact ⟨rfl, rfl⟩
        · rw [ite_eq_right hfull]; exact ⟨rfl, rfl⟩

/-- Compaction changes neither the live-handle set nor the authorization
    projection: retired/archived history never grants or revives authority. -/
theorem compact_preserves_live_and_auth (hash : Hash) (seed maxArchive : Nat) (s : State) :
    (compact hash seed maxArchive s).1.liveHandles = s.liveHandles ∧
      (compact hash seed maxArchive s).1.authTable = s.authTable ∧
      (compact hash seed maxArchive s).1.liveChains = s.liveChains := by
  unfold compact
  cases hv : verify hash seed maxArchive s with
  | error e => exact ⟨rfl, rfl, rfl⟩
  | ok u =>
      dsimp only
      by_cases hzero : (s.active.filter (fun r => eligible s r)) = []
      · rw [ite_eq_left hzero]; exact ⟨rfl, rfl, rfl⟩
      · rw [ite_eq_right hzero]
        by_cases hfull : s.claimed + (s.active.filter (fun r => eligible s r)).length > maxArchive
        · rw [ite_eq_left hfull]; exact ⟨rfl, rfl, rfl⟩
        · rw [ite_eq_right hfull]; exact ⟨rfl, rfl, rfl⟩

/-- A handle on a live chain cannot be sealed; it remains in active history. -/
theorem live_chain_parent_retained (hash : Hash) (seed maxArchive : Nat) (s : State)
    (r : Record) (hr : r ∈ s.active)
    (hchain : ∃ ch ∈ s.liveChains, r.handle ∈ ch) :
    r ∈ (compact hash seed maxArchive s).1.active := by
  apply compact_keeps_ineligible hash seed maxArchive s r hr
  unfold eligible
  rcases hchain with ⟨ch, hch, hmem⟩
  have hany : s.liveChains.any (fun ch => decide (r.handle ∈ ch)) = true := by
    apply List.any_eq_true.mpr
    exact ⟨ch, hch, by simp [hmem]⟩
  simp [hany]

/-- Full-handle lookup: a lookup result always carries the queried full
    `(slot, generation)` handle, so slot reuse cannot alias generations. -/
def findRecord (h : Handle) (l : List Record) : Option Record :=
  l.find? (fun r => decide (r.handle = h))

theorem findRecord_sound {h : Handle} {l : List Record} {r : Record}
    (hf : findRecord h l = some r) : r.handle = h := by
  unfold findRecord at hf
  have := List.find?_some hf
  simpa using this

def findArchived (h : Handle) (l : List Sealed) : Option Record :=
  (l.find? (fun e => decide (e.record.handle = h))).map Sealed.record

theorem findArchived_sound {h : Handle} {l : List Sealed} {r : Record}
    (hf : findArchived h l = some r) : r.handle = h := by
  unfold findArchived at hf
  cases hfl : l.find? (fun e => decide (e.record.handle = h)) with
  | none => simp [hfl] at hf
  | some e =>
      simp [hfl] at hf
      subst hf
      have := List.find?_some hfl
      simpa using this

/-- Explicit archived query: archive integrity failure is an error, never a
    silently truncated `none`. -/
def archivedQuery (hash : Hash) (seed maxArchive : Nat) (s : State) (h : Handle) :
    Except Err (Option Record) :=
  match verify hash seed maxArchive s with
  | Except.error e => Except.error e
  | Except.ok _ => Except.ok (findArchived h s.sealed)

theorem archivedQuery_error_explicit (hash : Hash) (seed maxArchive : Nat) (s : State)
    (h : Handle) (e : Err) (hv : verify hash seed maxArchive s = Except.error e) :
    archivedQuery hash seed maxArchive s h = Except.error e := by
  unfold archivedQuery
  rw [hv]

theorem archivedQuery_ok_sound (hash : Hash) (seed maxArchive : Nat) (s : State)
    (queryH : Handle) (r : Record)
    (hq : archivedQuery hash seed maxArchive s queryH = Except.ok (some r)) :
    r.handle = queryH := by
  unfold archivedQuery at hq
  cases hv : verify hash seed maxArchive s with
  | error e =>
      rw [hv] at hq
      simp at hq
  | ok u =>
      rw [hv] at hq
      simp only [Except.ok.injEq] at hq
      exact findArchived_sound hq

/-- Sealing a list from digest `prev` produces an internally consistent chain
    and returns its final digest. -/
theorem sealList_consistent (hash : Hash) (prev : Nat) (rs : List Record) :
    let out := sealList hash prev rs
    entriesDigestOk hash prev out.1 = true ∧
      chainDigest hash prev (out.1.map Sealed.record) = out.2 := by
  induction rs generalizing prev with
  | nil => simp [sealList, entriesDigestOk, chainDigest]
  | cons r rest ih =>
      simp only [sealList, entriesDigestOk, chainDigest, List.map_cons]
      have hih := ih (hash prev r)
      dsimp only at hih
      refine ⟨?_, ?_⟩
      · rw [hih.1]
        simp
      · rw [hih.2]


/-- Explicit query including the active-history short-circuit used by
    `history_record_checked`: an active hit returns `Ok(Some r)` without
    consulting the archive; otherwise the archived query (with its explicit
    `Err`) applies. GateDelivered fallback is outside this projection. -/
def checkedQuery (hash : Hash) (seed maxArchive : Nat) (s : State) (h : Handle) :
    Except Err (Option Record) :=
  match findRecord h s.active with
  | some r => Except.ok (some r)
  | none => archivedQuery hash seed maxArchive s h

theorem checkedQuery_active_hit (hash : Hash) (seed maxArchive : Nat) (s : State)
    (h : Handle) (r : Record) (hf : findRecord h s.active = some r) :
    checkedQuery hash seed maxArchive s h = Except.ok (some r) := by
  unfold checkedQuery
  rw [hf]

theorem checkedQuery_archive_error (hash : Hash) (seed maxArchive : Nat) (s : State)
    (h : Handle) (e : Err) (hmiss : findRecord h s.active = none)
    (hv : verify hash seed maxArchive s = Except.error e) :
    checkedQuery hash seed maxArchive s h = Except.error e := by
  unfold checkedQuery
  rw [hmiss]
  exact archivedQuery_error_explicit hash seed maxArchive s h e hv

end Formal.AuditArchive
