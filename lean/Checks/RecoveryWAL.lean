import Formal.RecoveryWAL

/-! Axiom audit and executable anchors for `Formal.RecoveryWAL`.

    Wave 1: durable prefixes, crash points, replay dedup, epochs, effects.
    Wave 2: persisted `KIND_ACK` watermarks, compaction retired view, and the
    `PWSW` two-slot switch control block.  Every named theorem is audited;
    all dependencies are expected to be `propext`/`Quot.sound` or none. -/

open Formal.RecoveryWAL

#print axioms Formal.RecoveryWAL.append_prefix
#print axioms Formal.RecoveryWAL.append_getLast
#print axioms Formal.RecoveryWAL.append_length
#print axioms Formal.RecoveryWAL.durablePrefix_length
#print axioms Formal.RecoveryWAL.durablePrefix_append
#print axioms Formal.RecoveryWAL.epoch_le_lastEpoch
#print axioms Formal.RecoveryWAL.nextEpoch_fresh
#print axioms Formal.RecoveryWAL.nextEpoch_gt
#print axioms Formal.RecoveryWAL.lastEpoch_append_eq
#print axioms Formal.RecoveryWAL.nextEpoch_append_ge
#print axioms Formal.RecoveryWAL.startInstance_epoch_strict
#print axioms Formal.RecoveryWAL.startInstance_fresh
#print axioms Formal.RecoveryWAL.lookup_cons_same
#print axioms Formal.RecoveryWAL.lookup_cons_other
#print axioms Formal.RecoveryWAL.lookup_admitEntry_self
#print axioms Formal.RecoveryWAL.admitEntry_some
#print axioms Formal.RecoveryWAL.lookup_admitEntry_none
#print axioms Formal.RecoveryWAL.lookup_admitEntry_other
#print axioms Formal.RecoveryWAL.lookup_markEffected_self
#print axioms Formal.RecoveryWAL.lookup_markEffected_other
#print axioms Formal.RecoveryWAL.lookup_markUnknown_self
#print axioms Formal.RecoveryWAL.lookup_markUnknown_other
#print axioms Formal.RecoveryWAL.lookup_markDone_self
#print axioms Formal.RecoveryWAL.lookup_markDone_other
#print axioms Formal.RecoveryWAL.replayTable_append
#print axioms Formal.RecoveryWAL.rebuild_append
#print axioms Formal.RecoveryWAL.crash_prefix_recovery
#print axioms Formal.RecoveryWAL.stepTable_preserves_done
#print axioms Formal.RecoveryWAL.replayTable_preserves_done
#print axioms Formal.RecoveryWAL.query_absent
#print axioms Formal.RecoveryWAL.query_admitted
#print axioms Formal.RecoveryWAL.query_effected
#print axioms Formal.RecoveryWAL.query_unknownEntry
#print axioms Formal.RecoveryWAL.query_done
#print axioms Formal.RecoveryWAL.done_query_epoch_agnostic
#print axioms Formal.RecoveryWAL.markUnknown_query
#print axioms Formal.RecoveryWAL.settle_query
#print axioms Formal.RecoveryWAL.query_stable_done
#print axioms Formal.RecoveryWAL.applyEffect_self
#print axioms Formal.RecoveryWAL.applyEffect_keeps_existing
#print axioms Formal.RecoveryWAL.applyEffect_other
#print axioms Formal.RecoveryWAL.applyEffect_preserves_some
#print axioms Formal.RecoveryWAL.applyEffect_idempotent
#print axioms Formal.RecoveryWAL.effectsStep_preserves_some
#print axioms Formal.RecoveryWAL.replayEffects_append
#print axioms Formal.RecoveryWAL.effectsOf_append
#print axioms Formal.RecoveryWAL.foldEffects_preserves_some
#print axioms Formal.RecoveryWAL.effectsStep_some
#print axioms Formal.RecoveryWAL.effects_of_mem
#print axioms Formal.RecoveryWAL.replayEffects_of_allApplied
#print axioms Formal.RecoveryWAL.effectsOf_allApplied
#print axioms Formal.RecoveryWAL.effectsOf_idempotent
#print axioms Formal.RecoveryWAL.crash_preAdmit_query
#print axioms Formal.RecoveryWAL.crash_postAdmit_query
#print axioms Formal.RecoveryWAL.crash_postEffect_query
#print axioms Formal.RecoveryWAL.crash_postResult_query
#print axioms Formal.RecoveryWAL.crash_postReply_query
#print axioms Formal.RecoveryWAL.crash_postConfirm_query
#print axioms Formal.RecoveryWAL.crash_postEffect_effects
#print axioms Formal.RecoveryWAL.crash_postEffect_replay_no_duplicate
#print axioms Formal.RecoveryWAL.raiseAck_success
#print axioms Formal.RecoveryWAL.raiseAck_nondec
#print axioms Formal.RecoveryWAL.raiseAcks_nondec
#print axioms Formal.RecoveryWAL.confirm_keeps_log
#print axioms Formal.RecoveryWAL.confirm_keeps_durable_prefix
#print axioms Formal.RecoveryWAL.recoverAck_zero
#print axioms Formal.RecoveryWAL.scanAcks_nil
#print axioms Formal.RecoveryWAL.scanAcks_append
#print axioms Formal.RecoveryWAL.applyAck_success
#print axioms Formal.RecoveryWAL.applyAck_nondec
#print axioms Formal.RecoveryWAL.scanAcks_append_ack
#print axioms Formal.RecoveryWAL.scanAcks_append_ack_success
#print axioms Formal.RecoveryWAL.reclaimView_below
#print axioms Formal.RecoveryWAL.reclaimView_at_or_above
#print axioms Formal.RecoveryWAL.viewQuery_lookup
#print axioms Formal.RecoveryWAL.viewQuery_reclaimView_below
#print axioms Formal.RecoveryWAL.viewQuery_reclaimView_at_or_above
#print axioms Formal.RecoveryWAL.admitView_retired
#print axioms Formal.RecoveryWAL.admitView_retired_no_new
#print axioms Formal.RecoveryWAL.restoreView_of_scan
#print axioms Formal.RecoveryWAL.restoreView_retired_identity
#print axioms Formal.RecoveryWAL.restoreView_above
#print axioms Formal.RecoveryWAL.compactTarget_retired
#print axioms Formal.RecoveryWAL.rebuild_append_ack
#print axioms Formal.RecoveryWAL.effectsOf_append_ack
#print axioms Formal.RecoveryWAL.compactTarget_preserves_ack
#print axioms Formal.RecoveryWAL.recoverAcks_same
#print axioms Formal.RecoveryWAL.open_preserves_ack
#print axioms Formal.RecoveryWAL.attach_preserves_ack
#print axioms Formal.RecoveryWAL.recoverAcks_watermark
#print axioms Formal.RecoveryWAL.fallback_ne_one
#print axioms Formal.RecoveryWAL.slot_other_ne
#print axioms Formal.RecoveryWAL.chooseSlot_valid
#print axioms Formal.RecoveryWAL.chooseSlot_torn
#print axioms Formal.RecoveryWAL.staged_slots_target
#print axioms Formal.RecoveryWAL.staged_keeps_other_slot
#print axioms Formal.RecoveryWAL.attach_staged_old
#print axioms Formal.RecoveryWAL.attach_torn
#print axioms Formal.RecoveryWAL.attach_published
#print axioms Formal.RecoveryWAL.attach_valid_missing
#print axioms Formal.RecoveryWAL.publish_keeps_old_slot
#print axioms Formal.RecoveryWAL.publish_control
#print axioms Formal.RecoveryWAL.switchStart_chooseSlot
#print axioms Formal.RecoveryWAL.switchStart_attach
#print axioms Formal.RecoveryWAL.switchCrash_afterStage_attach
#print axioms Formal.RecoveryWAL.switchCrash_torn_attach
#print axioms Formal.RecoveryWAL.switchCrash_published_attach
#print axioms Formal.RecoveryWAL.switchCrash_retired
-- Existing crash anchors.
#eval query (rebuild (crashPrefix .preAdmit 3 1)) 1
#eval query (rebuild (crashPrefix .postAdmit 3 1)) 1
#eval query (rebuild (crashPrefix .postEffect 3 1)) 1
#eval query (rebuild (crashPrefix .postResult 3 1)) 1
-- Persisted acks, reclaim and Retired/NotFound.
def baseLog : Log :=
  [admitRecord 1 2 1 7, effectRecord 1 2 42, resultRecord 1 2 0 9]
def ackLog : Log := baseLog ++ [ackRecord 1 5 3]
#eval (scanAcks ackLog).map (fun a => a 5)
#eval (scanAcks (ackLog ++ [ackRecord 1 5 2])).isSome
#eval (scanAcks (ackLog ++ [ackRecord 1 6 1])).map (fun a => (a 5, a 6))
#eval (restoreView ackLog 5).map (fun rv => (rv.watermark, viewQuery rv.table 2))
#eval (restoreView ackLog 5).map (fun rv => (admitView rv.table rv.watermark 2 0).1)
#eval (restoreView ackLog 5).map (fun rv => (admitView rv.table rv.watermark 9 0).1)
#eval (restoreView ackLog 5).map (fun rv => viewQuery rv.table 9)
-- Compaction carries the watermark and keeps retired ids retired.
def compacted : Log := compactTarget baseLog 1 5 3
#eval (restoreView compacted 5).map (fun rv => (rv.watermark, viewQuery rv.table 2))
#eval (restoreView compacted 5).map (fun rv => (admitView rv.table rv.watermark 2 0).1)
-- Two-slot switch crash prefixes and fail-closed attach.
#eval attach (switchStart baseLog)
#eval attach (switchStateAt (switchStart baseLog) .one compacted 1 .afterStage)
#eval attach (switchStateAt (switchStart baseLog) .one compacted 1 .tornControl)
#eval attach (switchStateAt (switchStart baseLog) .one compacted 1 .published)
#eval attach ({ slots := fun _ => none,
                control := some { active := .one, generation := 1, valid := true } } : SwitchState)
-- Ack records add no side effect, and replaying is still idempotent.
#eval effectsOf ackLog 2
#eval effectsOf (ackLog ++ ackLog) 2
-- Wave 3: two-bank control block.
#print axioms Formal.RecoveryWAL.readControl_blank
#print axioms Formal.RecoveryWAL.readControl_single_first
#print axioms Formal.RecoveryWAL.readControl_single_second
#print axioms Formal.RecoveryWAL.readControl_newer_first
#print axioms Formal.RecoveryWAL.readControl_newer_second
#print axioms Formal.RecoveryWAL.readControl_equal_generation_torn
#print axioms Formal.RecoveryWAL.readControl_corrupt_pair_torn
#print axioms Formal.RecoveryWAL.readControl_zero_corrupt_torn
#print axioms Formal.RecoveryWAL.chooseActive_valid
#print axioms Formal.RecoveryWAL.chooseActive_empty
#print axioms Formal.RecoveryWAL.chooseActive_torn
#print axioms Formal.RecoveryWAL.chooseActive_torn_never_fallback
#print axioms Formal.RecoveryWAL.nextBank_blank
#print axioms Formal.RecoveryWAL.nextBank_first_only
#print axioms Formal.RecoveryWAL.nextBank_second_only
#print axioms Formal.RecoveryWAL.nextBank_newer_first
#print axioms Formal.RecoveryWAL.nextBank_newer_second
#print axioms Formal.RecoveryWAL.nextBank_equal_none
#print axioms Formal.RecoveryWAL.publishBanks_blank
#print axioms Formal.RecoveryWAL.publishBanks_torn
#print axioms Formal.RecoveryWAL.publishBanks_not_monotone
#print axioms Formal.RecoveryWAL.readControl_empty_banks
#print axioms Formal.RecoveryWAL.publishBanks_blank_readback
#print axioms Formal.RecoveryWAL.publishBanks_first_only_readback
#print axioms Formal.RecoveryWAL.publishBanks_newer_second_readback
#print axioms Formal.RecoveryWAL.publishBanks_newer_first_readback
#print axioms Formal.RecoveryWAL.commitOne_shape
#print axioms Formal.RecoveryWAL.commitTwo_shape
#print axioms Formal.RecoveryWAL.two_commits_read_newest
#print axioms Formal.RecoveryWAL.torn_newest_falls_back_to_previous
#print axioms Formal.RecoveryWAL.torn_block_wave2_resolves_to_fallback
#print axioms Formal.RecoveryWAL.both_banks_unreadable_fail_closed
#print axioms Formal.RecoveryWAL.publishSegment_rescan_failure
#print axioms Formal.RecoveryWAL.publishSegment_requires_rescan
#print axioms Formal.RecoveryWAL.attachBanks_torn
#print axioms Formal.RecoveryWAL.attachBanks_valid
#print axioms Formal.RecoveryWAL.attachBanks_empty
#print axioms Formal.RecoveryWAL.attachBanks_published_target
-- Wave 3: restore-time watermark consistency.
#print axioms Formal.RecoveryWAL.reclaimOk_nil
#print axioms Formal.RecoveryWAL.reclaimOk_cons_settled
#print axioms Formal.RecoveryWAL.reclaimOk_of_all_settled
#print axioms Formal.RecoveryWAL.reclaimOk_false_of_unsettled
#print axioms Formal.RecoveryWAL.reclaimOk_forbids_unsettled
#print axioms Formal.RecoveryWAL.restoreChecked_scan_failure
#print axioms Formal.RecoveryWAL.restoreChecked_of_ok
#print axioms Formal.RecoveryWAL.restoreChecked_none_of_unsettled
#print axioms Formal.RecoveryWAL.restoreChecked_never_retires_unsettled
#print axioms Formal.RecoveryWAL.restoreChecked_agrees_with_restoreView
-- Wave 3: resume watermark.
#print axioms Formal.RecoveryWAL.maxSeq_ge_mem
#print axioms Formal.RecoveryWAL.resumeWatermark_ge_ack
#print axioms Formal.RecoveryWAL.resumeWatermark_at_least_one
#print axioms Formal.RecoveryWAL.resumeWatermark_ge_maxSeq
#print axioms Formal.RecoveryWAL.resumeWatermark_gt_admitted
#print axioms Formal.RecoveryWAL.resumeWatermark_monotone_ack
-- Wave 3: confirmation atomicity.
#print axioms Formal.RecoveryWAL.reclaimTable_nil
#print axioms Formal.RecoveryWAL.lookup_reclaimTable_below
#print axioms Formal.RecoveryWAL.lookup_reclaimTable_above
#print axioms Formal.RecoveryWAL.ackPrecheck_rejects_zero_cookie
#print axioms Formal.RecoveryWAL.ackPrecheck_rejects_regression
#print axioms Formal.RecoveryWAL.ackPrecheck_rejects_unsettled
#print axioms Formal.RecoveryWAL.acknowledge_precheck_failure
#print axioms Formal.RecoveryWAL.acknowledge_append_failure
#print axioms Formal.RecoveryWAL.acknowledge_success
#print axioms Formal.RecoveryWAL.acknowledge_retires_below
#print axioms Formal.RecoveryWAL.acknowledge_durable_matches_memory
-- Wave 3: bounded watermark table and monotone instance epoch.
#print axioms Formal.RecoveryWAL.setSlot_length
#print axioms Formal.RecoveryWAL.recordAck_zero_cookie
#print axioms Formal.RecoveryWAL.recordAck_zero_watermark
#print axioms Formal.RecoveryWAL.recordAck_length
#print axioms Formal.RecoveryWAL.fullSlots_length
#print axioms Formal.RecoveryWAL.recordAck_table_full
#print axioms Formal.RecoveryWAL.publishEpoch_gt_previous
#print axioms Formal.RecoveryWAL.publishEpoch_ge_requested
#print axioms Formal.RecoveryWAL.publishEpoch_never_reuses
#print axioms Formal.RecoveryWAL.publishEpoch_monotone_previous
#print axioms Formal.RecoveryWAL.open_twice_strict
#print axioms Formal.RecoveryWAL.attachLog_keeps_log
#print axioms Formal.RecoveryWAL.attachLog_publishes_nothing
#print axioms Formal.RecoveryWAL.openLog_appends_instance
#print axioms Formal.RecoveryWAL.openLog_epoch_strict
#print axioms Formal.RecoveryWAL.openLog_never_reuses_epoch
#print axioms Formal.RecoveryWAL.scanAcks_append_instance
#print axioms Formal.RecoveryWAL.openLog_keeps_ack
-- Wave 3 executable anchors: two-bank selection.
#eval readControl BankPair.blank
#eval readControl { first := .valid commitOne, second := .valid commitTwo }
#eval readControl { first := .valid commitOne, second := .corrupt }
#eval chooseActive { first := .valid commitOne, second := .corrupt } fallbackSlot
#eval chooseActive { first := .corrupt, second := .corrupt } fallbackSlot
#eval nextBank { first := .valid commitOne, second := .valid commitTwo }
#eval publishBanks { first := .valid commitOne, second := .valid commitTwo } Slot.one 3
#eval publishBanks { first := .valid commitOne, second := .valid commitTwo } Slot.one 2
-- Restore consistency: an unsettled request below the watermark fails closed.
def unsettledLog : Log := [admitRecord 1 2 1 7, ackRecord 1 5 3]
def settledLog : Log :=
  [admitRecord 1 2 1 7, effectRecord 1 2 42, resultRecord 1 2 0 9, ackRecord 1 5 3]
#eval reclaimOk (rebuild unsettledLog) 3
#eval reclaimOk (rebuild settledLog) 3
#eval (restoreChecked unsettledLog 5).isSome
#eval (restoreChecked settledLog 5).map (fun rv => (rv.watermark, viewQuery rv.table 2))
#eval (restoreView unsettledLog 5).map (fun rv => (rv.watermark, viewQuery rv.table 2))
-- Resume watermark and confirmation atomicity.
#eval resumeWatermark (rebuild settledLog) 3
#eval resumeWatermark [] 0
#eval (acknowledge settledLog (fun _ => 0) (rebuild settledLog) 1 5 3 true).map
  (fun r => (r.1.length, r.2.1 5, r.2.2.length))
#eval (acknowledge unsettledLog (fun _ => 0) (rebuild unsettledLog) 1 5 3 true).isSome
#eval (acknowledge settledLog (fun _ => 0) (rebuild settledLog) 1 5 3 false).isSome
-- Bounded watermark table and published epoch.
#eval recordAck fullSlots 99 1
#eval recordAck fullSlots 1 2
#eval publishEpoch 1 5
#eval publishEpoch 9 5
