import Formal.AuditArchive

-- Audit every R1 P5 history-archive theorem.
#print axioms Formal.AuditArchive.verify_intact
#print axioms Formal.AuditArchive.verify_claimed_too_large
#print axioms Formal.AuditArchive.verify_length_mismatch
#print axioms Formal.AuditArchive.verify_entries_digest_mismatch
#print axioms Formal.AuditArchive.verify_final_digest_mismatch
#print axioms Formal.AuditArchive.compact_verify_error_preserves
#print axioms Formal.AuditArchive.compact_failure_preserves
#print axioms Formal.AuditArchive.compact_archive_full_preserves
#print axioms Formal.AuditArchive.compact_no_eligible_noop
#print axioms Formal.AuditArchive.compact_keeps_ineligible
#print axioms Formal.AuditArchive.mem_sealable_of_eligible
#print axioms Formal.AuditArchive.compact_seals_only_eligible
#print axioms Formal.AuditArchive.sealList_records
#print axioms Formal.AuditArchive.compact_keeps_old_archive
#print axioms Formal.AuditArchive.compact_keeps_all_active
#print axioms Formal.AuditArchive.compact_audit_unchanged
#print axioms Formal.AuditArchive.compact_preserves_live_and_auth
#print axioms Formal.AuditArchive.live_chain_parent_retained
#print axioms Formal.AuditArchive.findRecord_sound
#print axioms Formal.AuditArchive.findArchived_sound
#print axioms Formal.AuditArchive.archivedQuery_error_explicit
#print axioms Formal.AuditArchive.archivedQuery_ok_sound
#print axioms Formal.AuditArchive.sealList_consistent
#print axioms Formal.AuditArchive.checkedQuery_active_hit
#print axioms Formal.AuditArchive.checkedQuery_archive_error

-- Executable anchors matching the P5 host tests: retired records seal;
-- full-handle lookup cannot alias a reused slot/generation.
open Formal.AuditArchive

def demoHash : Hash := fun prev r => prev * 31 + r.capId * 7 + r.payload

def rParent : Record :=
  { handle := { slot := 2, gen := 1 }, capId := 4, parent := none, payload := 10 }
def rChild : Record :=
  { handle := { slot := 3, gen := 1 }, capId := 5, parent := some rParent.handle, payload := 20 }
def rNewGen : Record :=
  { handle := { slot := 2, gen := 2 }, capId := 6, parent := none, payload := 30 }

def s0 : State :=
  { active := [rParent, rChild], sealed := [], claimed := 0, digest := 0,
    liveHandles := [], liveChains := [], auditLog := [7, 8], auditReserved := 1,
    authTable := [] }

def out0 := compact demoHash 0 4 s0
#eval out0.2
#eval (out0.1.sealed.length, out0.1.claimed, out0.1.active.length)
#eval verify demoHash 0 4 out0.1

def sReuse : State :=
  { out0.1 with active := [rNewGen] }
#eval archivedQuery demoHash 0 4 sReuse rParent.handle
#eval archivedQuery demoHash 0 4 sReuse rNewGen.handle
#eval findRecord rNewGen.handle sReuse.active
#eval findRecord rParent.handle sReuse.active
#eval (compact demoHash 0 4 out0.1).1.auditLog
#eval (compact demoHash 0 4 out0.1).1.auditReserved
