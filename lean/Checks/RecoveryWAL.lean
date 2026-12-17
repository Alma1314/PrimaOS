import Formal.RecoveryWAL

/-! Axiom audit and executable anchors for `Formal.RecoveryWAL`.

    Wave 1: durable prefixes, crash points, replay dedup, epochs, effects.
    Wave 2: persisted `KIND_ACK` watermarks, compaction retired view, and the
    `PWSW` two-slot switch control block.  Waves 3–7 extend the same audit:
    two-bank control, multi-cookie keys, settlement fidelity, the physical
    request slots, (wave 7) the bounded acknowledgment slots plus the
    saturated/checked numeric edges, and (wave 8) the byte-level scan
    classification (clean zero tail, torn tail, interior fail-closed) and
    `WalWriter::open` reopen model, (wave 9) the 32-byte segment header
    parser plus the integrated `openSegmentModel`, and (wave 10) the bitwise
    CRC32C model with the real checksum verdicts and the segment-header
    encoder round trip.  Every named theorem is audited; all dependencies are
    expected to be `propext`/`Quot.sound` or none. -/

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
#print axioms Formal.RecoveryWAL.restoreView_other_cookie_kept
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
-- Wave 36 request-table and acknowledgement restore model.
#print axioms Formal.RecoveryWAL.findRq_nil
#print axioms Formal.RecoveryWAL.findRq_cons_same
#print axioms Formal.RecoveryWAL.findRq_cons_other
#print axioms Formal.RecoveryWAL.findRq_append_new
#print axioms Formal.RecoveryWAL.updateRq_length
#print axioms Formal.RecoveryWAL.findRq_update_same
#print axioms Formal.RecoveryWAL.findRq_update_other
#print axioms Formal.RecoveryWAL.applyRqRecord_instance
#print axioms Formal.RecoveryWAL.applyRqRecord_ack
#print axioms Formal.RecoveryWAL.findAck_nil
#print axioms Formal.RecoveryWAL.findAck_cons_same
#print axioms Formal.RecoveryWAL.findAck_cons_other
#print axioms Formal.RecoveryWAL.findAck_setAck_same
#print axioms Formal.RecoveryWAL.findAck_append_new
#print axioms Formal.RecoveryWAL.restoreScanAux_nil
#print axioms Formal.RecoveryWAL.restoreScanAux_cons_ok
#print axioms Formal.RecoveryWAL.restoreScanAux_cons_err
#print axioms Formal.RecoveryWAL.applyRqRecord_admit_new
#print axioms Formal.RecoveryWAL.applyRqRecord_admit_new_lookup
#print axioms Formal.RecoveryWAL.applyRqRecord_admit_existing_same
#print axioms Formal.RecoveryWAL.applyRqRecord_admit_existing_conflict
#print axioms Formal.RecoveryWAL.applyRqRecord_admit_full
#print axioms Formal.RecoveryWAL.applyRqRecord_effect_missing
#print axioms Formal.RecoveryWAL.applyRqRecord_effect_open
#print axioms Formal.RecoveryWAL.applyRqRecord_effect_complete
#print axioms Formal.RecoveryWAL.applyRqRecord_effect_unknown
#print axioms Formal.RecoveryWAL.applyRqRecord_result_missing
#print axioms Formal.RecoveryWAL.applyRqRecord_result_present
#print axioms Formal.RecoveryWAL.applyRqRecord_result_flags0
#print axioms Formal.RecoveryWAL.applyRqRecord_result_flags1
#print axioms Formal.RecoveryWAL.applyRqRecord_update_find
#print axioms Formal.RecoveryWAL.recordRqAck_zero_cookie
#print axioms Formal.RecoveryWAL.recordRqAck_zero_seq
#print axioms Formal.RecoveryWAL.recordRqAck_regress
#print axioms Formal.RecoveryWAL.recordRqAck_same_ok
#print axioms Formal.RecoveryWAL.recordRqAck_new_ok
#print axioms Formal.RecoveryWAL.recordRqAck_full
#print axioms Formal.RecoveryWAL.recordRqAck_same_updates_watermark
#print axioms Formal.RecoveryWAL.recordRqAck_new_adds_watermark
#print axioms Formal.RecoveryWAL.acknowledgedNext_zero
#print axioms Formal.RecoveryWAL.acknowledgedNext_some
#print axioms Formal.RecoveryWAL.acknowledgedNext_none
#print axioms Formal.RecoveryWAL.previousEpochOf_zero
#print axioms Formal.RecoveryWAL.previousEpochOf_nonzero
#print axioms Formal.RecoveryWAL.acknowledgedNext_nil
#print axioms Formal.RecoveryWAL.retiredRq_nil
#print axioms Formal.RecoveryWAL.retireFilter_nil
#print axioms Formal.RecoveryWAL.retireAux_filter
#print axioms Formal.RecoveryWAL.retireAux_unsettled_retired_corrupt
#print axioms Formal.RecoveryWAL.finishRestore_ok
#print axioms Formal.RecoveryWAL.finishRestore_corrupt
#print axioms Formal.RecoveryWAL.restoreModel_nil
#print axioms Formal.RecoveryWAL.restoreModel_instance_only
#print axioms Formal.RecoveryWAL.restoreModel_admit_only
#print axioms Formal.RecoveryWAL.restoreModel_closed_instance_previous
#print axioms Formal.RecoveryWAL.restoreModel_closed_zero_instance_falls_back
#print axioms Formal.RecoveryWAL.restoreModel_closed_lifecycle
#print axioms Formal.RecoveryWAL.restoreModel_closed_duplicate_conflict
#print axioms Formal.RecoveryWAL.restoreModel_closed_unadmitted_effect_corrupt
#print axioms Formal.RecoveryWAL.restoreModel_closed_ack_retires_complete
#print axioms Formal.RecoveryWAL.restoreModel_closed_ack_unsettled_corrupt
#print axioms Formal.RecoveryWAL.restoreModel_closed_second_result_overwrites
#print axioms Formal.RecoveryWAL.restoreModel_closed_unknown_flag
-- Wave 37 exact field decoding and error classification.
#print axioms Formal.RecoveryWAL.readU16_leBytes2
#print axioms Formal.RecoveryWAL.readU64_leBytes8
#print axioms Formal.RecoveryWAL.readU32_body_instance
#print axioms Formal.RecoveryWAL.readU64_body_instance
#print axioms Formal.RecoveryWAL.readU64_body_admit_0
#print axioms Formal.RecoveryWAL.readU16_body_admit_8
#print axioms Formal.RecoveryWAL.readU16_body_admit_10
#print axioms Formal.RecoveryWAL.readU32_body_admit_12
#print axioms Formal.RecoveryWAL.readU64_body_effect_0
#print axioms Formal.RecoveryWAL.readU32_body_effect_12
#print axioms Formal.RecoveryWAL.drop16_body_effect
#print axioms Formal.RecoveryWAL.readU64_body_result_0
#print axioms Formal.RecoveryWAL.readU32_body_result_8
#print axioms Formal.RecoveryWAL.readU32_body_result_12
#print axioms Formal.RecoveryWAL.drop20_body_result
#print axioms Formal.RecoveryWAL.decodeRecordPayload_encode_instance
#print axioms Formal.RecoveryWAL.decodeRecordPayload_encode_admit
#print axioms Formal.RecoveryWAL.decodeRecordPayload_encode_effect
#print axioms Formal.RecoveryWAL.decodeRecordPayload_encode_result
#print axioms Formal.RecoveryWAL.decodeRecordPayload_encode_ack
#print axioms Formal.RecoveryWAL.parseRecordExact_encode
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_instance
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_admit
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_effect
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_result
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_ack
#print axioms Formal.RecoveryWAL.parseRecordExact_ok_bounds
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_matches_parseRecord
#print axioms Formal.RecoveryWAL.parseRecordExact_incomplete_short
#print axioms Formal.RecoveryWAL.parseRecordExact_badMagic
#print axioms Formal.RecoveryWAL.parseRecordExact_badVersion
#print axioms Formal.RecoveryWAL.parseRecordExact_badKind
#print axioms Formal.RecoveryWAL.parseRecordExact_badFlags
#print axioms Formal.RecoveryWAL.parseRecordExact_tooLarge
#print axioms Formal.RecoveryWAL.parseRecordExact_incomplete_total
#print axioms Formal.RecoveryWAL.parseRecordExact_checksum
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_instance_len
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_instance_cookie
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_admit_len
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_effect_short
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_effect_tooLarge
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_effect_len
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_result_short
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_result_tooLarge
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_result_len
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_ack_len
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_ack_cookie
#print axioms Formal.RecoveryWAL.parseRecordExact_badHeader_ack_seq
-- Existing crash anchors.
def crashId : ReqId := ⟨2, 1⟩
#eval query (rebuild (crashPrefix .preAdmit 3 crashId)) crashId
#eval query (rebuild (crashPrefix .postAdmit 3 crashId)) crashId
#eval query (rebuild (crashPrefix .postEffect 3 crashId)) crashId
#eval query (rebuild (crashPrefix .postResult 3 crashId)) crashId
-- Persisted acks, reclaim and Retired/NotFound.  The request below is
-- cookie 2 sequence 2; the Ack raises cookie 5, so it must NOT be retired.
def baseId : ReqId := ⟨2, 2⟩
def baseLog : Log :=
  [admitRecord 1 baseId 1 7, effectRecord 1 baseId 42, resultRecord 1 baseId 0 9]
def ackLog : Log := baseLog ++ [ackRecord 1 5 3]
#eval (scanAcks ackLog).map (fun a => a 5)
#eval (scanAcks (ackLog ++ [ackRecord 1 5 2])).isSome
#eval (scanAcks (ackLog ++ [ackRecord 1 6 1])).map (fun a => (a 5, a 6))
-- cookie 5's watermark leaves cookie 2's request visible (per-cookie reclaim).
#eval (restoreView ackLog).map (fun rv => viewQuery rv.table baseId)
#eval (restoreView ackLog).map (fun rv => (admitView rv.table rv.acks baseId 0).1)
#eval (restoreView ackLog).map (fun rv => (admitView rv.table rv.acks ⟨5, 2⟩ 0).1)
#eval (restoreView ackLog).map (fun rv => viewQuery rv.table ⟨5, 9⟩)
-- Compaction carries the watermark and keeps retired ids retired.
def compacted : Log := compactTarget baseLog 1 5 3
#eval (restoreView compacted).map (fun rv => (rv.acks 5, viewQuery rv.table baseId))
#eval (restoreView compacted).map (fun rv => (admitView rv.table rv.acks ⟨5, 2⟩ 0).1)
-- Two-slot switch crash prefixes and fail-closed attach.
#eval attach (switchStart baseLog)
#eval attach (switchStateAt (switchStart baseLog) .one compacted 1 .afterStage)
#eval attach (switchStateAt (switchStart baseLog) .one compacted 1 .tornControl)
#eval attach (switchStateAt (switchStart baseLog) .one compacted 1 .published)
#eval attach ({ slots := fun _ => none,
                control := some { active := .one, generation := 1, valid := true } } : SwitchState)
-- Ack records add no side effect, and replaying is still idempotent.
#eval effectsOf ackLog baseId
#eval effectsOf (ackLog ++ ackLog) baseId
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
-- Restore consistency: an unsettled request below *its own cookie's*
-- watermark fails closed.  Cookie 5 acknowledges up to 3; cookie 2 is idle.
def idA : ReqId := ⟨2, 7⟩
def idB : ReqId := ⟨5, 7⟩
def unsettledLog : Log := [admitRecord 1 idA 1 7, ackRecord 1 5 3]
def settledLog : Log :=
  [admitRecord 1 idA 1 7, effectRecord 1 idA 42, resultRecord 1 idA 0 9,
   ackRecord 1 5 3]
-- cookie 5's watermark 3 does not cover idA (cookie 2, seq 7): consistent.
#eval reclaimOk (rebuild settledLog) (fun c => if c = 5 then 3 else 0)
-- the same entry under cookie 5's watermark would be a contradiction.
#eval reclaimOk (rebuild unsettledLog) (fun c => if c = 2 then 9 else 0)
#eval (restoreChecked unsettledLog).isSome
#eval (restoreChecked settledLog).map (fun rv => viewQuery rv.table idA)
#eval (restoreView unsettledLog).map (fun rv => viewQuery rv.table idA)
-- Resume watermark is per cookie: cookie 2 has an admitted seq 7, cookie 5 none.
#eval resumeWatermark (rebuild settledLog) (fun _ => 0) 2
#eval resumeWatermark (rebuild settledLog) (fun _ => 0) 5
#eval resumeWatermark [] (fun _ => 0) 2
-- Confirmation atomicity, scoped to one cookie.
#eval (acknowledge settledLog (fun _ => 0) (rebuild settledLog) 1 2 9 true).map
  (fun r => (r.1.length, r.2.1 2, r.2.2.length))
#eval (acknowledge unsettledLog (fun _ => 0) (rebuild unsettledLog) 1 2 9 true).isSome
#eval (acknowledge settledLog (fun _ => 0) (rebuild settledLog) 1 2 9 false).isSome
-- Bounded watermark table and published epoch.
#eval recordAck fullSlots 99 1
#eval recordAck fullSlots 1 2
#eval publishEpoch 1 5
#eval publishEpoch 9 5

-- Wave 4: multi-cookie request table.
#print axioms Formal.RecoveryWAL.reqId_ext
#print axioms Formal.RecoveryWAL.reqId_eq_iff
#print axioms Formal.RecoveryWAL.reqId_eq_of_seq
#print axioms Formal.RecoveryWAL.two_cookies_same_seq
#print axioms Formal.RecoveryWAL.settle_one_cookie_keeps_other
#print axioms Formal.RecoveryWAL.reclaimView_other_cookie
#print axioms Formal.RecoveryWAL.ackPrecheck_ignores_other_cookie
#print axioms Formal.RecoveryWAL.lookup_reclaimTable_other_cookie
#print axioms Formal.RecoveryWAL.acknowledge_keeps_other_cookie
#print axioms Formal.RecoveryWAL.resumeWatermark_other_cookie
#print axioms Formal.RecoveryWAL.ackOf_zero_cookie
#print axioms Formal.RecoveryWAL.retired_of_below
#print axioms Formal.RecoveryWAL.not_retired_of_at_or_above
#print axioms Formal.RecoveryWAL.not_retired_other_cookie
#print axioms Formal.RecoveryWAL.reserved_cookie_retired
#print axioms Formal.RecoveryWAL.admitBounded_duplicate
#print axioms Formal.RecoveryWAL.admitBounded_table_full
#print axioms Formal.RecoveryWAL.admitBounded_grows
#print axioms Formal.RecoveryWAL.admitBounded_budget_is_global
#print axioms Formal.RecoveryWAL.full_table_rejects_new_cookie
#print axioms Formal.RecoveryWAL.compactAcks_single_cookie
-- Wave 4 executable anchors: same sequence under two cookies.
#eval lookup (admitEntry (admitEntry [] ⟨2, 7⟩ 1) ⟨5, 7⟩ 1) ⟨2, 7⟩
#eval lookup (admitEntry (admitEntry [] ⟨2, 7⟩ 1) ⟨5, 7⟩ 1) ⟨5, 7⟩
#eval (admitEntry (admitEntry [] ⟨2, 7⟩ 1) ⟨5, 7⟩ 1).length
-- Per-cookie reclaim: raising cookie 5 must not retire cookie 2's seq 7.
#eval reclaimView (rebuild settledLog) (fun c => if c = 5 then 9 else 0) idA
#eval reclaimView (rebuild settledLog) (fun c => if c = 2 then 9 else 0) idA
#eval retired (fun _ => 0) idA
#eval retired (fun c => if c = 2 then 9 else 0) idA
#eval retired (fun _ => 0) ⟨0, 0⟩
-- Shared slot budget: a full table rejects a new cookie's first request.
def fullTable : Table := (List.range 16).map (fun i => (⟨9, i + 1⟩, Entry.admitted 1))
#eval fullTable.length
#eval admitBounded fullTable ⟨3, 1⟩ 1
#eval admitBounded fullTable ⟨9, 1⟩ 1
#eval (admitBounded (fullTable.take 15) ⟨3, 1⟩ 1).map (fun t => t.length)
-- Compaction writes each cookie's watermark.
#eval (scanAcks (compactAcks baseLog 1 (fun c => if c = 5 then 3 else 0) [5])).map
  (fun a => (a 5, a 2))

-- Wave 5: settlement fidelity, explicit Unknown replay and orphan fail-closed.
#print axioms Formal.RecoveryWAL.settle_query_from_admitted
#print axioms Formal.RecoveryWAL.settle_query_from_effected
#print axioms Formal.RecoveryWAL.markDone_keeps_done
#print axioms Formal.RecoveryWAL.markUnknown_keeps_done
#print axioms Formal.RecoveryWAL.rebuild_unknown_query
#print axioms Formal.RecoveryWAL.unknown_requires_effect
#print axioms Formal.RecoveryWAL.settle_after_unknown
#print axioms Formal.RecoveryWAL.unknown_keeps_effects
#print axioms Formal.RecoveryWAL.foldl_stepChecked_none
#print axioms Formal.RecoveryWAL.foldl_stepChecked
#print axioms Formal.RecoveryWAL.rebuildChecked_eq
#print axioms Formal.RecoveryWAL.rebuildChecked_of_orphanFree
#print axioms Formal.RecoveryWAL.rebuildChecked_none_of_orphan
#print axioms Formal.RecoveryWAL.rebuildChecked_some_iff
#print axioms Formal.RecoveryWAL.orphanFreeAux_append
#print axioms Formal.RecoveryWAL.orphanFree_prefix
#print axioms Formal.RecoveryWAL.orphanFree_durablePrefix
#print axioms Formal.RecoveryWAL.rebuildChecked_durablePrefix
#print axioms Formal.RecoveryWAL.orphanStep_false_of_missing
#print axioms Formal.RecoveryWAL.rebuildChecked_none_of_unadmitted
#print axioms Formal.RecoveryWAL.rebuildChecked_none_of_unadmitted_effect
#print axioms Formal.RecoveryWAL.rebuildChecked_none_of_unadmitted_result
#print axioms Formal.RecoveryWAL.rebuildChecked_crashPrefix
#print axioms Formal.RecoveryWAL.restoreStrict_of_ok
#print axioms Formal.RecoveryWAL.restoreStrict_scan_failure
#print axioms Formal.RecoveryWAL.restoreStrict_none_of_orphan
#print axioms Formal.RecoveryWAL.restoreStrict_none_of_unsettled
#print axioms Formal.RecoveryWAL.restoreStrict_agrees_with_restoreChecked
#print axioms Formal.RecoveryWAL.restoreStrict_implies_rebuildChecked
#print axioms Formal.RecoveryWAL.restoreStrict_never_retires_unsettled
#print axioms Formal.RecoveryWAL.instanceEpoch_append
#print axioms Formal.RecoveryWAL.instanceEpoch_le_lastEpoch
#print axioms Formal.RecoveryWAL.lastEpoch_le_of_bound
#print axioms Formal.RecoveryWAL.lastEpoch_eq_instanceEpoch_of_dominated
#print axioms Formal.RecoveryWAL.instanceEpoch_ignores_result
#print axioms Formal.RecoveryWAL.open_floor_below_result_epoch
#print axioms Formal.RecoveryWAL.instanceEpoch_append_instance
-- Wave 5 executable anchors: settlement straight from Admitted.
#eval query (rebuild [admitRecord 1 idA 1 7, resultRecord 1 idA 0 9]) idA
#eval query (rebuild [admitRecord 1 idA 1 7, effectRecord 1 idA 42,
  resultRecord 1 idA 0 9]) idA
-- Explicit Unknown replays as unknown, never as complete.
#eval query (rebuild [admitRecord 1 idA 1 7, effectRecord 1 idA 42,
  unknownRecord 1 idA 5]) idA
#eval query (rebuild [admitRecord 1 idA 1 7, unknownRecord 1 idA 5]) idA
-- Orphan Effect/Result fails the checked rebuild closed.
def orphanLog : Log := [effectRecord 1 idA 42]
def orphanResultLog : Log := [admitRecord 1 idA 1 7, resultRecord 1 idB 0 9]
#eval rebuildChecked orphanLog
#eval rebuildChecked orphanResultLog
#eval rebuildChecked settledLog
#eval orphanFree settledLog
#eval orphanFree orphanLog
#eval (restoreStrict orphanLog).isSome
#eval (restoreStrict settledLog).map (fun rv => viewQuery rv.table idA)
-- previous_epoch comes from Instance records only.
#eval instanceEpoch settledLog
#eval lastEpoch settledLog
#eval instanceEpoch (settledLog ++ [instanceRecord 4 3 0])
#eval instanceEpoch (settledLog ++ [resultRecord 9 idA 0 9])

-- Wave 6: the physical slot array.
#print axioms Formal.RecoveryWAL.lookupSlots_replicate_none
#print axioms Formal.RecoveryWAL.hasFree_replicate_none
#print axioms Formal.RecoveryWAL.usedSlots_replicate_none
#print axioms Formal.RecoveryWAL.toSlotsAux_length
#print axioms Formal.RecoveryWAL.toSlots_length
#print axioms Formal.RecoveryWAL.lookupSlots_toSlotsAux
#print axioms Formal.RecoveryWAL.lookupSlots_toSlots
#print axioms Formal.RecoveryWAL.usedSlots_toSlotsAux
#print axioms Formal.RecoveryWAL.usedSlots_toSlots
#print axioms Formal.RecoveryWAL.hasFree_toSlotsAux
#print axioms Formal.RecoveryWAL.hasFree_toSlots
#print axioms Formal.RecoveryWAL.toSlots_full_of_budget
#print axioms Formal.RecoveryWAL.toSlots_room_of_below
#print axioms Formal.RecoveryWAL.writeSlot_length
#print axioms Formal.RecoveryWAL.updateSlots_length
#print axioms Formal.RecoveryWAL.clearSlots_length
#print axioms Formal.RecoveryWAL.insertAtFree_length
#print axioms Formal.RecoveryWAL.slotAt_writeSlot_same
#print axioms Formal.RecoveryWAL.slotAt_writeSlot_other
#print axioms Formal.RecoveryWAL.lookupSlots_updateSlots_self
#print axioms Formal.RecoveryWAL.lookupSlots_updateSlots_other
#print axioms Formal.RecoveryWAL.lookupSlots_writeSlot_free_other
#print axioms Formal.RecoveryWAL.lookupSlots_writeSlot_free_self
#print axioms Formal.RecoveryWAL.lookupSlots_insertAtFree_other
#print axioms Formal.RecoveryWAL.lookupSlots_insertAtFree_self
#print axioms Formal.RecoveryWAL.insertAtFree_isSome
#print axioms Formal.RecoveryWAL.freeSlotFrom_isSome
#print axioms Formal.RecoveryWAL.freeSlot_isSome
#print axioms Formal.RecoveryWAL.admitSlots_table_full
#print axioms Formal.RecoveryWAL.admitSlots_duplicate
#print axioms Formal.RecoveryWAL.admitSlots_grows
#print axioms Formal.RecoveryWAL.freeSlotFrom_shift
#print axioms Formal.RecoveryWAL.findSlotFrom_shift
#print axioms Formal.RecoveryWAL.freeSlot_spec
#print axioms Formal.RecoveryWAL.findSlot_spec
#print axioms Formal.RecoveryWAL.lookupSlots_of_findSlot
#print axioms Formal.RecoveryWAL.insertAtFree_preserves_occupied
#print axioms Formal.RecoveryWAL.updateSlots_preserves_other
#print axioms Formal.RecoveryWAL.findSlotFrom_writeSlot_free
#print axioms Formal.RecoveryWAL.findSlot_writeSlot_free
#print axioms Formal.RecoveryWAL.findSlotFrom_updateSlots
#print axioms Formal.RecoveryWAL.findSlot_updateSlots
#print axioms Formal.RecoveryWAL.ite_of_true
#print axioms Formal.RecoveryWAL.ite_of_false
#print axioms Formal.RecoveryWAL.clearSlots_cons_some
#print axioms Formal.RecoveryWAL.clearSlots_cons_none
#print axioms Formal.RecoveryWAL.findSlotFrom_clearSlots_other
#print axioms Formal.RecoveryWAL.findSlot_clearSlots_other
#print axioms Formal.RecoveryWAL.lookupSlots_clearSlots_below
#print axioms Formal.RecoveryWAL.lookupSlots_clearSlots_other
#print axioms Formal.RecoveryWAL.lookupSlots_clearSlots_above
#print axioms Formal.RecoveryWAL.clearSlots_replicate_none
#print axioms Formal.RecoveryWAL.clearSlots_frees_slot
#print axioms Formal.RecoveryWAL.lookupSlots_cons_none
#print axioms Formal.RecoveryWAL.lookupSlots_cons_some
#print axioms Formal.RecoveryWAL.reclaimTable_cons
#print axioms Formal.RecoveryWAL.lookup_cons_eq
#print axioms Formal.RecoveryWAL.lookupSlots_clearSlots_toSlotsAux
#print axioms Formal.RecoveryWAL.lookupSlots_clearSlots_toSlots
#print axioms Formal.RecoveryWAL.slotsAgree_toSlots
#print axioms Formal.RecoveryWAL.slotsAgree_admit
#print axioms Formal.RecoveryWAL.slotsAgree_effect
#print axioms Formal.RecoveryWAL.slotsAgree_result
#print axioms Formal.RecoveryWAL.slotsAgree_unknown
#print axioms Formal.RecoveryWAL.slotsAgree_step
#print axioms Formal.RecoveryWAL.foldl_applySlotsStep_none
#print axioms Formal.RecoveryWAL.foldl_applySlotsStep_agrees
#print axioms Formal.RecoveryWAL.rebuildSlots_agrees
#print axioms Formal.RecoveryWAL.applySlots_none_of_missing
#print axioms Formal.RecoveryWAL.applySlots_table_full
#print axioms Formal.RecoveryWAL.foldl_bind_none
#print axioms Formal.RecoveryWAL.admitSlots_foldl_full
-- Wave 6 executable anchors: the 16-slot array.
def slotTable : Table := (List.range 16).map (fun i => (⟨9, i + 1⟩, Entry.admitted 1))
def slotLog : Log := (List.range 16).map (fun i => admitRecord 1 ⟨9, i + 1⟩ 1 7)
def slotLog17 : Log := (List.range 17).map (fun i => admitRecord 1 ⟨9, i + 1⟩ 1 7)
-- capacity and occupancy
#eval (toSlots []).length
#eval usedSlots (toSlots slotTable)
#eval hasFree (toSlots slotTable)
#eval freeSlot (toSlots slotTable)
-- 16 admissions fill the array; the 17th fails closed with TableFull.
#eval ((slotLog).foldl applySlotsStep (some (toSlots []))).map (fun s => usedSlots s)
#eval ((slotLog).foldl applySlotsStep (some (toSlots []))).map (fun s => hasFree s)
#eval ((slotLog17).foldl applySlotsStep (some (toSlots []))).isSome
-- the allocator fills the first free slot and never overwrites an occupied one.
#eval freeSlot (toSlots [(⟨2, 7⟩, Entry.admitted 1)])
#eval slotAt (insertAtFree (toSlots [(⟨2, 7⟩, Entry.admitted 1)]) ⟨5, 1⟩ 1).get! 1
-- reclaim frees a slot in place and leaves other cookies where they are.
#eval usedSlots (clearSlots (toSlots slotTable) 9 17)
#eval hasFree (clearSlots (toSlots slotTable) 9 17)
#eval findSlot (clearSlots (toSlots slotTable) 9 17) ⟨9, 1⟩
#eval lookupSlots (clearSlots (toSlots slotTable) 9 17) ⟨9, 1⟩
-- an orphan Effect has no slot: replay fails closed.
#eval ((orphanLog).foldl applySlotsStep (some (toSlots []))).isSome

-- Wave 7: acknowledgment slot table, replay equivalence and numeric limits.
#print axioms Formal.RecoveryWAL.findCookie_lt
#print axioms Formal.RecoveryWAL.findCookie_spec
#print axioms Formal.RecoveryWAL.findCookie_none_spec
#print axioms Formal.RecoveryWAL.slotCookie_setSlot_same
#print axioms Formal.RecoveryWAL.slotCookie_setSlot_other
#print axioms Formal.RecoveryWAL.slotValue_setSlot_same
#print axioms Formal.RecoveryWAL.slotValue_setSlot_other
#print axioms Formal.RecoveryWAL.findCookie_replicate_zero
#print axioms Formal.RecoveryWAL.findCookie_setSlot_new
#print axioms Formal.RecoveryWAL.findCookie_setSlot_same
#print axioms Formal.RecoveryWAL.findCookie_setSlot_other
#print axioms Formal.RecoveryWAL.ackOfSlots_zero
#print axioms Formal.RecoveryWAL.ackOfSlots_of_find_some
#print axioms Formal.RecoveryWAL.ackOfSlots_of_find_none
#print axioms Formal.RecoveryWAL.ackOfSlots_setSlot_same
#print axioms Formal.RecoveryWAL.ackOfSlots_setSlot_fresh
#print axioms Formal.RecoveryWAL.ackOfSlots_setSlot_other
#print axioms Formal.RecoveryWAL.recordAck_shape
#print axioms Formal.RecoveryWAL.recordAck_agrees
#print axioms Formal.RecoveryWAL.recordAck_none_functional_or_full
#print axioms Formal.RecoveryWAL.recordAck_nondec
#print axioms Formal.RecoveryWAL.recordAck_existing_slot_stable
#print axioms Formal.RecoveryWAL.recordAck_fresh_first_empty
#print axioms Formal.RecoveryWAL.recordAck_keeps_other_values
#print axioms Formal.RecoveryWAL.recordAck_keeps_cookie_present
#print axioms Formal.RecoveryWAL.recordAck_full_general
#print axioms Formal.RecoveryWAL.emptyAckSlots_length
#print axioms Formal.RecoveryWAL.ackOfSlots_empty
#print axioms Formal.RecoveryWAL.foldRecordAck_agrees
#print axioms Formal.RecoveryWAL.foldRecordAck_none_of_applyAcks_none
#print axioms Formal.RecoveryWAL.scanAcksStep_none
#print axioms Formal.RecoveryWAL.foldl_scanAcksStep_none
#print axioms Formal.RecoveryWAL.foldl_scanAcksStep_applyAcks
#print axioms Formal.RecoveryWAL.scanAcks_eq_applyAcks
#print axioms Formal.RecoveryWAL.ackOfSlots_empty_recover
#print axioms Formal.RecoveryWAL.scanAcks_agrees_slots
#print axioms Formal.RecoveryWAL.satNext_ge
#print axioms Formal.RecoveryWAL.satNext_gt
#print axioms Formal.RecoveryWAL.satNext_bounded
#print axioms Formal.RecoveryWAL.satNext_at_max
#print axioms Formal.RecoveryWAL.satNext_never_zero
#print axioms Formal.RecoveryWAL.resumeWatermarkSat_ge_ack
#print axioms Formal.RecoveryWAL.resumeWatermarkSat_at_least_one
#print axioms Formal.RecoveryWAL.resumeWatermarkSat_ge_maxSeq
#print axioms Formal.RecoveryWAL.resumeWatermarkSat_gt_admitted
#print axioms Formal.RecoveryWAL.resumeWatermarkSat_bounded
#print axioms Formal.RecoveryWAL.resumeWatermarkSat_at_exhaustion
#print axioms Formal.RecoveryWAL.appendSeq_none_at_max
#print axioms Formal.RecoveryWAL.appendSeq_some_gt
#print axioms Formal.RecoveryWAL.appendSeq_some_le
#print axioms Formal.RecoveryWAL.appendSeq_none_iff
#print axioms Formal.RecoveryWAL.publishEpochChecked_none_at_max
#print axioms Formal.RecoveryWAL.publishEpochChecked_none_iff
#print axioms Formal.RecoveryWAL.publishEpochChecked_some_gt
#print axioms Formal.RecoveryWAL.publishEpochChecked_some_ge_requested
#print axioms Formal.RecoveryWAL.publishEpochChecked_never_reuses
#print axioms Formal.RecoveryWAL.publishEpochChecked_bounded
#print axioms Formal.RecoveryWAL.publishEpochChecked_eq
#eval ackOfSlots [(11, 3), (22, 7)] 11
#eval ackOfSlots [(11, 3), (22, 7)] 22
#eval ackOfSlots [(11, 3), (22, 7)] 33
#eval ackOfSlots [(11, 3), (0, 0)] 33
#eval recordAck [(11, 3), (0, 0)] 33 4
#eval recordAck [(11, 3), (0, 0)] 11 5
#eval recordAck fullSlots 99 1
#eval (foldRecordAck (some emptyAckSlots) [(11, 1), (22, 2)]).map (fun s => (ackOfSlots s 11, ackOfSlots s 22))
#eval (foldRecordAck (some emptyAckSlots) [(11, 1), (11, 0)]).isSome
#eval (foldRecordAck (some emptyAckSlots) (ackOps ackLog)).map (fun s => ackOfSlots s 5)
#eval (scanAcks ackLog).map (fun a => a 5)
#eval satNext 0
#eval satNext (u64Max - 1)
#eval satNext u64Max
#eval appendSeq (some (u64Max - 1))
#eval appendSeq (some u64Max)
#eval publishEpochChecked 1 (u32Max - 1)
#eval publishEpochChecked 1 u32Max

#print axioms Formal.RecoveryWAL.allZero_nil
#print axioms Formal.RecoveryWAL.allZero_cons
#print axioms Formal.RecoveryWAL.allZero_replicate
#print axioms Formal.RecoveryWAL.parseRecord_ok_bounds
#print axioms Formal.RecoveryWAL.classify_nil
#print axioms Formal.RecoveryWAL.classify_zeroTail_of
#print axioms Formal.RecoveryWAL.classify_short_of
#print axioms Formal.RecoveryWAL.classify_badMagic_of
#print axioms Formal.RecoveryWAL.classify_parsed_bounds
#print axioms Formal.RecoveryWAL.scanAux_empty
#print axioms Formal.RecoveryWAL.scanAux_zeroTail
#print axioms Formal.RecoveryWAL.scanAux_short
#print axioms Formal.RecoveryWAL.scanAux_incomplete
#print axioms Formal.RecoveryWAL.scanAux_badMagic
#print axioms Formal.RecoveryWAL.scanAux_other
#print axioms Formal.RecoveryWAL.scanAux_checksum_zero
#print axioms Formal.RecoveryWAL.scanAux_checksum_nonzero
#print axioms Formal.RecoveryWAL.scanAux_badSequence
#print axioms Formal.RecoveryWAL.scanAux_visit_false
#print axioms Formal.RecoveryWAL.scanAux_parsed
#print axioms Formal.RecoveryWAL.scanBounds_same
#print axioms Formal.RecoveryWAL.scanAux_bounds
#print axioms Formal.RecoveryWAL.scanProgress_same
#print axioms Formal.RecoveryWAL.scanAux_progress
#print axioms Formal.RecoveryWAL.scanAux_ok_used_mono
#print axioms Formal.RecoveryWAL.scanAux_ok_records_mono
#print axioms Formal.RecoveryWAL.scanAux_ok_used_bound
#print axioms Formal.RecoveryWAL.scanAux_used_eq_iff_records_eq
#print axioms Formal.RecoveryWAL.scanAux_last_of_no_progress
#print axioms Formal.RecoveryWAL.scanAux_last_strict
#print axioms Formal.RecoveryWAL.allZero_append
#print axioms Formal.RecoveryWAL.zeroFrom_length
#print axioms Formal.RecoveryWAL.zeroFrom_take
#print axioms Formal.RecoveryWAL.zeroFrom_drop_allZero
#print axioms Formal.RecoveryWAL.openModel_badCapacity
#print axioms Formal.RecoveryWAL.openModel_scanError
#print axioms Formal.RecoveryWAL.openModel_nextExhausted
#print axioms Formal.RecoveryWAL.openModel_ok_spec
#print axioms Formal.RecoveryWAL.openModel_ok_noTail_bytes
#print axioms Formal.RecoveryWAL.openModel_used_bounds
#print axioms Formal.RecoveryWAL.openModel_prefix_unchanged
#print axioms Formal.RecoveryWAL.openModel_tail_suffix_zero
#print axioms Formal.RecoveryWAL.appendSeq_some_positive

#print axioms Formal.RecoveryWAL.parseHeader_short
#print axioms Formal.RecoveryWAL.parseHeader_badMagic
#print axioms Formal.RecoveryWAL.parseHeader_badVersion
#print axioms Formal.RecoveryWAL.parseHeader_badHeaderLen
#print axioms Formal.RecoveryWAL.parseHeader_badCrc
#print axioms Formal.RecoveryWAL.parseHeader_badSegmentBytes
#print axioms Formal.RecoveryWAL.parseHeader_ok
#print axioms Formal.RecoveryWAL.parseHeader_ok_bounds
#print axioms Formal.RecoveryWAL.openSegment_headerError
#print axioms Formal.RecoveryWAL.openSegment_badLength
#print axioms Formal.RecoveryWAL.openSegment_spec
#print axioms Formal.RecoveryWAL.openSegment_ok_spec
#print axioms Formal.RecoveryWAL.openSegment_used_bounds

#print axioms Formal.RecoveryWAL.xor_mask_cancel
#print axioms Formal.RecoveryWAL.crcBit_lt
#print axioms Formal.RecoveryWAL.crcBits_lt
#print axioms Formal.RecoveryWAL.crcByte_lt
#print axioms Formal.RecoveryWAL.crcUpdate_lt
#print axioms Formal.RecoveryWAL.crc32c_lt
#print axioms Formal.RecoveryWAL.crcUpdate_append
#print axioms Formal.RecoveryWAL.crc32c_append
#print axioms Formal.RecoveryWAL.crc32c_nil
#print axioms Formal.RecoveryWAL.crc32c_check
#print axioms Formal.RecoveryWAL.leBytes_length
#print axioms Formal.RecoveryWAL.leBytes_all_lt
#print axioms Formal.RecoveryWAL.all_lt_append
#print axioms Formal.RecoveryWAL.mod_expand2
#print axioms Formal.RecoveryWAL.mod_expand4
#print axioms Formal.RecoveryWAL.encodeSegmentBase_length
#print axioms Formal.RecoveryWAL.encodeSegmentBase_all_lt
#print axioms Formal.RecoveryWAL.encodeSegmentHeader_length
#print axioms Formal.RecoveryWAL.encodeSegmentHeader_take28
#print axioms Formal.RecoveryWAL.encodeSegmentHeader_base_lt
#print axioms Formal.RecoveryWAL.readU32_encode_0
#print axioms Formal.RecoveryWAL.readU16_encode_4
#print axioms Formal.RecoveryWAL.readU16_encode_6
#print axioms Formal.RecoveryWAL.readU64_encode_8
#print axioms Formal.RecoveryWAL.readU32_encode_16
#print axioms Formal.RecoveryWAL.readU32_encode_24
#print axioms Formal.RecoveryWAL.readU32_encode_28
#print axioms Formal.RecoveryWAL.segmentHeaderCrcOk_encode
#print axioms Formal.RecoveryWAL.parseHeader_encode

#print axioms Formal.RecoveryWAL.nat_eq_beq
#print axioms Formal.RecoveryWAL.nat_ne_beq
#print axioms Formal.RecoveryWAL.encodeHeader_length
#print axioms Formal.RecoveryWAL.encode_length
#print axioms Formal.RecoveryWAL.encodeHeader_all_lt
#print axioms Formal.RecoveryWAL.bodyBytes_all_lt
#print axioms Formal.RecoveryWAL.zeros_all_lt
#print axioms Formal.RecoveryWAL.encode_crc_lt
#print axioms Formal.RecoveryWAL.byteAt_append_left
#print axioms Formal.RecoveryWAL.byteAt_append_right
#print axioms Formal.RecoveryWAL.readU16_append_left
#print axioms Formal.RecoveryWAL.readU32_append_left
#print axioms Formal.RecoveryWAL.readU64_append_left
#print axioms Formal.RecoveryWAL.readU16_append_right
#print axioms Formal.RecoveryWAL.readU32_append_right
#print axioms Formal.RecoveryWAL.readU64_append_right
#print axioms Formal.RecoveryWAL.byteAt_leBytes
#print axioms Formal.RecoveryWAL.readU32_leBytes4
#print axioms Formal.RecoveryWAL.readU32_hdr_0
#print axioms Formal.RecoveryWAL.readU16_hdr_4
#print axioms Formal.RecoveryWAL.byteAt_hdr_6
#print axioms Formal.RecoveryWAL.byteAt_hdr_7
#print axioms Formal.RecoveryWAL.readU32_hdr_8
#print axioms Formal.RecoveryWAL.readU64_hdr_12
#print axioms Formal.RecoveryWAL.readU32_hdr_20
#print axioms Formal.RecoveryWAL.readU64_hdr_28
#print axioms Formal.RecoveryWAL.readU32_enc_0
#print axioms Formal.RecoveryWAL.readU16_enc_4
#print axioms Formal.RecoveryWAL.byteAt_enc_6
#print axioms Formal.RecoveryWAL.byteAt_enc_7
#print axioms Formal.RecoveryWAL.readU32_enc_8
#print axioms Formal.RecoveryWAL.readU64_enc_12
#print axioms Formal.RecoveryWAL.readU32_enc_20
#print axioms Formal.RecoveryWAL.readU64_enc_28
#print axioms Formal.RecoveryWAL.readU32_enc_36
#print axioms Formal.RecoveryWAL.encode_take36
#print axioms Formal.RecoveryWAL.encode_drop40
#print axioms Formal.RecoveryWAL.kindByte_ge_one
#print axioms Formal.RecoveryWAL.kindByte_le_five
#print axioms Formal.RecoveryWAL.kindByte_lt
#print axioms Formal.RecoveryWAL.recordCrcOk_encode
#print axioms Formal.RecoveryWAL.headerValid_encode
#print axioms Formal.RecoveryWAL.shapeValid_instance
#print axioms Formal.RecoveryWAL.shapeValid_admit
#print axioms Formal.RecoveryWAL.shapeValid_effect
#print axioms Formal.RecoveryWAL.shapeValid_result
#print axioms Formal.RecoveryWAL.shapeValid_ack
#print axioms Formal.RecoveryWAL.parseRecord_encode
#print axioms Formal.RecoveryWAL.parseRecord_encode_instance
#print axioms Formal.RecoveryWAL.parseRecord_encode_admit
#print axioms Formal.RecoveryWAL.parseRecord_encode_effect
#print axioms Formal.RecoveryWAL.parseRecord_encode_result
#print axioms Formal.RecoveryWAL.parseRecord_encode_ack

#print axioms Formal.RecoveryWAL.take_length_eq
#print axioms Formal.RecoveryWAL.writeRecord_take
#print axioms Formal.RecoveryWAL.writeRecord_drop
#print axioms Formal.RecoveryWAL.writeRecord_length
#print axioms Formal.RecoveryWAL.append_tooLarge
#print axioms Formal.RecoveryWAL.append_full
#print axioms Formal.RecoveryWAL.append_payloadError
#print axioms Formal.RecoveryWAL.append_ok_spec
#print axioms Formal.RecoveryWAL.append_seqExhausted
#print axioms Formal.RecoveryWAL.append_ok_fields
#print axioms Formal.RecoveryWAL.append_ok_bytes
#print axioms Formal.RecoveryWAL.append_ok_used
#print axioms Formal.RecoveryWAL.append_ok_nextSeq
#print axioms Formal.RecoveryWAL.append_ok_seq
#print axioms Formal.RecoveryWAL.append_ok_prefix
#print axioms Formal.RecoveryWAL.append_tail_record
#print axioms Formal.RecoveryWAL.append_ok_tail
#print axioms Formal.RecoveryWAL.append_ok_nextSeq_gt
#print axioms Formal.RecoveryWAL.payloadError_badFlags
#print axioms Formal.RecoveryWAL.payloadError_effectTooLarge
#print axioms Formal.RecoveryWAL.payloadError_resultTooLarge
#print axioms Formal.RecoveryWAL.payloadError_ackZeroCookie
#print axioms Formal.RecoveryWAL.payloadError_ackZeroSeq

#print axioms Formal.RecoveryWAL.readU32_body_effect
#print axioms Formal.RecoveryWAL.readU32_body_result
#print axioms Formal.RecoveryWAL.readU64_body_ack
#print axioms Formal.RecoveryWAL.headerValid_encode_append
#print axioms Formal.RecoveryWAL.shapeValid_instance_append
#print axioms Formal.RecoveryWAL.shapeValid_admit_append
#print axioms Formal.RecoveryWAL.shapeValid_effect_append
#print axioms Formal.RecoveryWAL.shapeValid_result_append
#print axioms Formal.RecoveryWAL.shapeValid_ack_append
#print axioms Formal.RecoveryWAL.parseRecord_encode_append
#print axioms Formal.RecoveryWAL.classify_parsed_of
#print axioms Formal.RecoveryWAL.allZero_encode_zeros
#print axioms Formal.RecoveryWAL.scanAux_encode_zero
#print axioms Formal.RecoveryWAL.append_ok_parse

#print axioms Formal.RecoveryWAL.allZero_encode_append
#print axioms Formal.RecoveryWAL.classify_encode_append
#print axioms Formal.RecoveryWAL.scanAux_encode_two_zero
#print axioms Formal.RecoveryWAL.scanAux_encode_badTail
#print axioms Formal.RecoveryWAL.scanAux_encode_shortTail

#print axioms Formal.RecoveryWAL.scanAux_encodeMany_some
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_none
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_zero
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_valid_zero

#print axioms Formal.RecoveryWAL.scanAux_encodeMany_gen
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_none_gen
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_badTail
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_shortTail
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_incompleteTail
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_checksumZeroTail
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_checksumBadTail
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_visit
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_badSequence

#print axioms Formal.RecoveryWAL.length_encodeMany
#print axioms Formal.RecoveryWAL.encodeMany_append_single
#print axioms Formal.RecoveryWAL.lastUniv_append_single
#print axioms Formal.RecoveryWAL.totalOf_append_single
#print axioms Formal.RecoveryWAL.writeRecord_encodeMany
#print axioms Formal.RecoveryWAL.append_many_state
#print axioms Formal.RecoveryWAL.append_scan_step

#print axioms Formal.RecoveryWAL.encodeMany_append
#print axioms Formal.RecoveryWAL.totalOf_append
#print axioms Formal.RecoveryWAL.pairFrom_length
#print axioms Formal.RecoveryWAL.totalOf_pairFrom
#print axioms Formal.RecoveryWAL.pairFrom_fst_ge
#print axioms Formal.RecoveryWAL.pairFrom_fst_lt
#print axioms Formal.RecoveryWAL.pairwise_pairFrom
#print axioms Formal.RecoveryWAL.lastUniv_pairFrom
#print axioms Formal.RecoveryWAL.appendAll_state
#print axioms Formal.RecoveryWAL.appendAll_scan
#print axioms Formal.RecoveryWAL.appendAll_fresh_scan

#print axioms Formal.RecoveryWAL.shapeValid_encode_append
#print axioms Formal.RecoveryWAL.payloadError_none_of_valid
#print axioms Formal.RecoveryWAL.pairFrom_mem_snd
#print axioms Formal.RecoveryWAL.parseRecord_encode_valid_append
#print axioms Formal.RecoveryWAL.appendAll_valid_scan
#print axioms Formal.RecoveryWAL.appendAll_valid_state_scan

#print axioms Formal.RecoveryWAL.writeRecord_prefix
#print axioms Formal.RecoveryWAL.writeRecord_prefix_encodeMany
#print axioms Formal.RecoveryWAL.append_many_state_pre
#print axioms Formal.RecoveryWAL.appendAll_state_pre
#print axioms Formal.RecoveryWAL.appendAll_scan_pre
#print axioms Formal.RecoveryWAL.appendAll_valid_scan_pre

#print axioms Formal.RecoveryWAL.parseHeader_encode_prefix
#print axioms Formal.RecoveryWAL.recordArea_append_canon
#print axioms Formal.RecoveryWAL.openSegment_ok_canon
#print axioms Formal.RecoveryWAL.reopen_append_scan

#print axioms Formal.RecoveryWAL.appendAllTry_cons_ok
#print axioms Formal.RecoveryWAL.appendAllTry_cons_err
#print axioms Formal.RecoveryWAL.appendAllTry_none_iff
#print axioms Formal.RecoveryWAL.appendAll_none_iff_try
#print axioms Formal.RecoveryWAL.appendAll_append
#print axioms Formal.RecoveryWAL.appendAllTry_append_success
#print axioms Formal.RecoveryWAL.appendAllTry_reject_after_success

#print axioms Formal.RecoveryWAL.formattedBytes_eq
#print axioms Formal.RecoveryWAL.formattedBytes_length
#print axioms Formal.RecoveryWAL.formatModel_badCapacity
#print axioms Formal.RecoveryWAL.formatModel_ok
#print axioms Formal.RecoveryWAL.parseHeader_formatted
#print axioms Formal.RecoveryWAL.format_open_scan
#print axioms Formal.RecoveryWAL.format_append_scan

#print axioms Formal.RecoveryWAL.formattedBytes_take
#print axioms Formal.RecoveryWAL.recordArea_formatted
#print axioms Formal.RecoveryWAL.formattedBytes_length_ge
#print axioms Formal.RecoveryWAL.parseHeader_formatted_ge
#print axioms Formal.RecoveryWAL.formatModel_ok_ge
#print axioms Formal.RecoveryWAL.format_open_scan_ge
#print axioms Formal.RecoveryWAL.format_append_state
#print axioms Formal.RecoveryWAL.format_append_reopen

#print axioms Formal.RecoveryWAL.recordArea_drop_take
#print axioms Formal.RecoveryWAL.recordArea_setEpochModel
#print axioms Formal.RecoveryWAL.setEpochModel_err
#print axioms Formal.RecoveryWAL.setEpochModel_ok
#print axioms Formal.RecoveryWAL.parseHeader_setEpochModel
#print axioms Formal.RecoveryWAL.setEpochModel_open_canon

#print axioms Formal.RecoveryWAL.appendAllTry_reject_tooLarge
#print axioms Formal.RecoveryWAL.appendAllTry_reject_full
#print axioms Formal.RecoveryWAL.appendAllTry_reject_payloadError
#print axioms Formal.RecoveryWAL.appendAllTry_reject_seqExhausted
#print axioms Formal.RecoveryWAL.appendSeq_lastUniv_pairFrom_nil
#print axioms Formal.RecoveryWAL.appendSeq_lastUniv_pairFrom_cons
#print axioms Formal.RecoveryWAL.format_append_reopen_cons_next

#print axioms Formal.RecoveryWAL.writeRecord_suffix
#print axioms Formal.RecoveryWAL.writeRecord_encodeMany_suffix
#print axioms Formal.RecoveryWAL.appendModelCap_eq
#print axioms Formal.RecoveryWAL.appendCap_tooLarge
#print axioms Formal.RecoveryWAL.appendCap_full
#print axioms Formal.RecoveryWAL.appendCap_payloadError
#print axioms Formal.RecoveryWAL.appendCap_ok_spec
#print axioms Formal.RecoveryWAL.appendCap_seqExhausted
#print axioms Formal.RecoveryWAL.appendAllCap_state
#print axioms Formal.RecoveryWAL.appendAllCap_scan
#print axioms Formal.RecoveryWAL.appendAllCap_valid_scan

#print axioms Formal.RecoveryWAL.openSegment_ok_canon_suffix
#print axioms Formal.RecoveryWAL.format_appendCap_state
#print axioms Formal.RecoveryWAL.format_appendCap_scan
#print axioms Formal.RecoveryWAL.format_appendCap_reopen
#print axioms Formal.RecoveryWAL.format_appendCap_reopen_cons_next

#print axioms Formal.RecoveryWAL.appendAllCapTry_cons_ok
#print axioms Formal.RecoveryWAL.appendAllCapTry_cons_err
#print axioms Formal.RecoveryWAL.appendAllCapTry_none_iff
#print axioms Formal.RecoveryWAL.appendAllCap_none_iff_try
#print axioms Formal.RecoveryWAL.appendAllCapTry_append_success
#print axioms Formal.RecoveryWAL.appendAllCapTry_reject_after_success
#print axioms Formal.RecoveryWAL.appendAllCapTry_reject_tooLarge
#print axioms Formal.RecoveryWAL.appendAllCapTry_reject_full
#print axioms Formal.RecoveryWAL.appendAllCapTry_reject_payloadError
#print axioms Formal.RecoveryWAL.appendAllCapTry_reject_seqExhausted
#print axioms Formal.RecoveryWAL.format_appendCapTry_success
#print axioms Formal.RecoveryWAL.format_appendCapTry_reject_full

#print axioms Formal.RecoveryWAL.zeroFrom_prefix_append
#print axioms Formal.RecoveryWAL.scanAux_encodeMany_tail_of_scan
#print axioms Formal.RecoveryWAL.openSegment_ok_canon_tail
#print axioms Formal.RecoveryWAL.openSegment_ok_canon_short_tail
#print axioms Formal.RecoveryWAL.openSegment_ok_canon_incomplete_tail
#print axioms Formal.RecoveryWAL.openSegment_ok_canon_checksum_zero_tail
#print axioms Formal.RecoveryWAL.openSegment_badTail_junk
#print axioms Formal.RecoveryWAL.format_appendCap_torn_short_tail_reopen
#print axioms Formal.RecoveryWAL.format_appendCap_torn_short_tail_reopen_cons_next

#print axioms Formal.RecoveryWAL.setEpochModel_open_canon_suffix
#print axioms Formal.RecoveryWAL.setEpochModel_torn_short_tail_reopen
#print axioms Formal.RecoveryWAL.format_appendCap_setEpoch_reopen
#print axioms Formal.RecoveryWAL.format_appendCap_setEpoch_reopen_cons_next
#print axioms Formal.RecoveryWAL.format_appendCap_torn_short_tail_setEpoch_reopen
#print axioms Formal.RecoveryWAL.setEpochModel_canon_suffix_scan

#print axioms Formal.RecoveryWAL.pairFrom_append_single
#print axioms Formal.RecoveryWAL.format_appendCapTry_reject_tooLarge_reopen
#print axioms Formal.RecoveryWAL.format_appendCapTry_reject_payloadError_reopen
#print axioms Formal.RecoveryWAL.format_appendCapTry_reject_full_scan
#print axioms Formal.RecoveryWAL.format_appendCapTry_reject_seqExhausted_reopen

#print axioms Formal.RecoveryWAL.openSegment_ok_canon_tail_stable
#print axioms Formal.RecoveryWAL.openSegment_short_tail_recovered_append_full
#print axioms Formal.RecoveryWAL.format_appendCap_torn_short_tail_append_full

#print axioms Formal.RecoveryWAL.openSegment_torn_incomplete_publish_reopen
#print axioms Formal.RecoveryWAL.openSegment_torn_incomplete_publish_full

#print axioms Formal.RecoveryWAL.openSegment_torn_checksum_zero_publish_reopen
#print axioms Formal.RecoveryWAL.openSegment_torn_checksum_zero_publish_full

/-! ### Wave 8 executable anchors -/

/-- A structurally valid record prefix with zero-filled payload, `payloadLen`
bytes long, and the checksum field zeroed (the oracle decides validity). -/
def recBytes (seq payloadLen kind : Nat) : List Nat :=
  leBytes recordMagic 4 ++ leBytes walVersion 2 ++ [kind, 0] ++
  leBytes payloadLen 4 ++ leBytes seq 8 ++ leBytes 0 4 ++ leBytes 0 4 ++
  leBytes 0 8 ++ leBytes 0 4 ++ List.replicate payloadLen 0

def crcAll : List Nat → Bool := fun _ => true

def crcBad : List Nat → Bool := fun _ => false

def scanView : ScanRes → Option (Nat × Nat × Option Nat × Bool)
  | .ok i => some (i.records, i.used, i.lastSeq, i.tail)
  | .err _ => none

def scanFault : ScanRes → Nat
  | .ok _ => 0
  | .err .badMagic => 1
  | .err .badVersion => 7
  | .err .badSequence => 2
  | .err .checksum => 3
  | .err .visit => 4
  | .err .badHeader => 5
  | .err .other => 6

def openView : OpenRes → Option (Nat × Nat × Nat × Bool)
  | .ok next used bytes => some (next, used, bytes.length, bytes.all (fun b => b == 0))
  | .err _ => none

def openFault : OpenRes → Nat
  | .ok _ _ _ => 0
  | .err .badMagic => 1
  | .err .badVersion => 7
  | .err .badSequence => 2
  | .err .checksum => 3
  | .err .visit => 4
  | .err .badHeader => 5
  | .err .other => 6

#eval classify crcAll []
#eval classify crcAll [0, 0, 0]
#eval classify crcAll (List.replicate 40 0)
#eval classify crcAll [1, 0, 0]
#eval classify crcAll (1 :: List.replicate 39 0)
#eval classify crcAll (recBytes 1 16 2)
#eval classify crcBad (recBytes 1 16 2)
#eval scanView (scanAux crcAll (fun _ => true) 0 0 none (List.replicate 40 0))
#eval scanView (scanAux crcAll (fun _ => true) 0 0 none [1, 0, 0])
#eval scanFault (scanAux crcAll (fun _ => true) 0 0 none (1 :: List.replicate 39 0))
#eval scanView (scanAux crcAll (fun _ => true) 0 0 none (recBytes 1 16 2 ++ List.replicate 8 0))
#eval scanView (scanAux crcAll (fun _ => true) 0 0 none ((recBytes 1 16 2).take 50))
#eval scanView (scanAux crcBad (fun _ => true) 0 0 none (recBytes 1 16 2))
#eval scanFault (scanAux crcBad (fun _ => true) 0 0 none (recBytes 1 16 2 ++ [1] ++ List.replicate 7 0))
#eval scanFault (scanAux crcAll (fun _ => true) 0 0 none (recBytes 2 16 2 ++ recBytes 1 16 2))
#eval openFault (openModel crcAll 20 (List.replicate 20 0))
#eval openFault (openModel crcAll 100 [])
#eval openView (openModel crcAll 100 (List.replicate 32 0 ++ recBytes 1 16 2 ++ List.replicate 12 0))
#eval openView (openModel crcBad 100 (List.replicate 32 0 ++ (recBytes 1 16 2).take 46 ++ List.replicate 22 0))
#eval openFault (openModel crcBad 100 (List.replicate 32 0 ++ recBytes 1 16 2 ++ [1] ++ List.replicate 11 0))
#eval zeroFrom [1, 2, 3, 4] 2
#eval allZero ((zeroFrom [1, 2, 3] 1).drop 1)


/-! ### Wave 9 executable anchors -/

def rawHdr (magic version headerLen service epoch segmentBytes : Nat) : List Nat :=
  leBytes magic 4 ++ leBytes version 2 ++ leBytes headerLen 2 ++
  leBytes service 8 ++ leBytes epoch 4 ++ leBytes 0 4 ++
  leBytes segmentBytes 4 ++ leBytes 0 4

def hdrAll : List Nat → Bool := fun _ => true

def hdrBad : List Nat → Bool := fun _ => false

def headerView : HeaderOut → Option (Nat × Nat × Nat)
  | .ok h => some (h.serviceName, h.instanceEpoch, h.segmentBytes)
  | .err _ => none

def headerFault : HeaderOut → Nat
  | .ok _ => 0
  | .err .badMagic => 1
  | .err .badVersion => 7
  | .err .badSequence => 2
  | .err .checksum => 3
  | .err .visit => 4
  | .err .badHeader => 5
  | .err .other => 6

#eval headerView (parseHeader hdrAll (rawHdr segmentMagic segmentVersion 32 17 4 100))
#eval headerFault (parseHeader hdrAll ((rawHdr segmentMagic segmentVersion 32 17 4 100).take 31))
#eval headerFault (parseHeader hdrAll (rawHdr 1 segmentVersion 32 17 4 100))
#eval headerFault (parseHeader hdrAll (rawHdr segmentMagic 9 32 17 4 100))
#eval headerFault (parseHeader hdrAll (rawHdr segmentMagic segmentVersion 31 17 4 100))
#eval headerFault (parseHeader hdrBad (rawHdr segmentMagic segmentVersion 32 17 4 100))
#eval headerFault (parseHeader hdrAll (rawHdr segmentMagic segmentVersion 32 17 4 31))
#eval openView (openSegmentModel crcAll hdrAll
  (rawHdr segmentMagic segmentVersion 32 17 4 100 ++ recBytes 1 16 2 ++ List.replicate 12 0))
#eval openFault (openSegmentModel crcAll hdrBad
  (rawHdr segmentMagic segmentVersion 32 17 4 100 ++ recBytes 1 16 2 ++ List.replicate 12 0))
#eval openFault (openSegmentModel crcAll hdrAll
  (rawHdr segmentMagic segmentVersion 32 17 4 200 ++ recBytes 1 16 2 ++ List.replicate 12 0))

/-! ### Wave 10 executable anchors -/

#eval crc32c []
#eval crc32c [0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39]
#eval crc32c (leBytes 0x11223344 4)
#eval (encodeSegmentHeader ⟨17, 4, 100⟩).length
#eval headerView (parseHeader segmentHeaderCrcOk (encodeSegmentHeader ⟨17, 4, 100⟩))
#eval headerFault (parseHeader segmentHeaderCrcOk ((encodeSegmentHeader ⟨17, 4, 100⟩).set 15 1))
#eval headerFault (parseHeader segmentHeaderCrcOk ((encodeSegmentHeader ⟨17, 4, 100⟩).set 28 0))
#eval recordCrcOk (recBytes 1 16 2)
#eval recordCrcOk (recBytes 1 16 2 |>.set 36 (readU32 (recBytes 1 16 2) 36))

/-! ### Wave 11 executable anchors -/

def parseView : ParseOut → Option (Nat × Nat)
  | .ok total seq => some (total, seq)
  | _ => none

def parseFault : ParseOut → Nat
  | .ok _ _ => 0
  | .incomplete _ => 8
  | .checksum _ => 3
  | .other => 6

#eval (encodeRecord 1 2 0 (.instance 3 4)).length
#eval parseView (parseRecord recordCrcOk (encodeRecord 1 2 0 (.instance 3 4)))
#eval parseView (parseRecord recordCrcOk (encodeRecord 7 0 0 (.admit 9 5 1 0 0xAB)))
#eval parseView (parseRecord recordCrcOk (encodeRecord 7 0 0 (.effect 9 5 0xAB [1, 2, 3])))
#eval parseView (parseRecord recordCrcOk (encodeRecord 7 0 0 (.result 9 5 0 0xAB [1, 2, 3])))
#eval parseView (parseRecord recordCrcOk (encodeRecord 7 0 0 (.ack 9 5)))
#eval parseFault (parseRecord recordCrcOk ((encodeRecord 1 2 0 (.instance 3 4)).set 36 0))
#eval parseFault (parseRecord recordCrcOk (encodeRecord 1 2 2 (.instance 3 4)))

/-! ### Wave 12 executable anchors -/

def appendView : AppendOut → Option (Nat × Nat × Nat)
  | .ok seq st => some (seq, st.used, st.nextSeq)
  | .err _ _ => none

def appendErr : AppendOut → Nat
  | .ok _ _ => 0
  | .err .tooLarge _ => 1
  | .err .full _ => 2
  | .err .badHeader _ => 3

def appendUsed : AppendOut → Nat
  | .ok _ st => st.used
  | .err _ st => st.used

def st0 : WriterState := { bytes := List.replicate 100 0, used := 40, nextSeq := 1 }

#eval appendView (appendModel st0 0 0 (.instance 3 4))
#eval appendErr (appendModel { st0 with used := 90 } 0 0 (.instance 3 4))
#eval appendErr (appendModel { st0 with bytes := List.replicate 5000 0 } 0 0
  (.effect 9 5 0xAB (List.replicate 4097 0)))
#eval appendErr (appendModel st0 0 0 (.ack 0 5))
#eval appendErr (appendModel st0 0 2 (.instance 3 4))
#eval appendUsed (appendModel { st0 with nextSeq := u64Max } 0 0 (.instance 3 4))
#eval appendErr (appendModel { st0 with nextSeq := u64Max } 0 0 (.instance 3 4))

/-! ### Wave 13 executable anchors -/

#eval parseView (parseRecord recordCrcOk
  (encodeRecord 1 2 0 (.instance 3 4) ++ [9, 9]))
#eval scanView (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encodeRecord 1 2 0 (.instance 3 4) ++ List.replicate 8 0))
#eval scanView (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encodeRecord 1 2 0 (.instance 3 4)))
#eval scanView (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encodeRecord 7 0 0 (.effect 9 5 0xAB [1, 2, 3]) ++ List.replicate 5 0))

/-! ### Wave 14 executable anchors -/

def encI (s e k c : Nat) : List Nat := encodeRecord s e 0 (.instance k c)

def encA (s e c q : Nat) : List Nat := encodeRecord s e 0 (.admit c q 1 0 7)

#eval scanView (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encI 1 2 3 4 ++ encA 2 2 9 5))
#eval scanView (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encI 1 2 3 4 ++ (encA 2 2 9 5 ++ List.replicate 8 0)))
#eval scanFault (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encI 1 2 3 4 ++ (1 :: List.replicate 39 0)))
#eval scanView (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encI 1 2 3 4 ++ [1]))
#eval scanFault (scanAux recordCrcOk (fun _ => true) 0 0 none
  (encI 2 2 3 4 ++ encA 2 2 9 5))

/-! ### Wave 15 executable anchors -/

def rec3 : List (Nat × Formal.RecoveryWAL.RecPayload) :=
  [(1, .instance 3 4), (3, .admit 9 5 1 0 7), (5, .ack 9 6)]

#eval scanView (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none
  (Formal.RecoveryWAL.encodeMany 2 0 rec3 ++ List.replicate 8 0))
#eval scanView (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none (Formal.RecoveryWAL.encodeMany 2 0 rec3))
#eval Formal.RecoveryWAL.totalOf rec3
#eval Formal.RecoveryWAL.lastUniv none rec3
#eval scanView (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 10 7 (some 0)
  (Formal.RecoveryWAL.encodeMany 2 0 rec3 ++ List.replicate 3 0))
#eval scanFault (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none
  (Formal.RecoveryWAL.encodeMany 2 0 [(1, .instance 3 4), (1, .ack 9 6)]))

/-! ### Wave 16 executable anchors -/

def junkBad : List Nat := 1 :: List.replicate 39 0

#eval scanFault (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none
  (Formal.RecoveryWAL.encodeMany 2 0 rec3 ++ junkBad))
#eval scanView (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none
  (Formal.RecoveryWAL.encodeMany 2 0 rec3 ++ [1]))
#eval scanView (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none
  (Formal.RecoveryWAL.encodeMany 2 0 rec3 ++ List.replicate 20 0))
#eval scanFault (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun s => decide (s ≠ 3)) 0 0 none
  (Formal.RecoveryWAL.encodeMany 2 0 rec3 ++ List.replicate 8 0))

/-! ### Wave 17 executable anchors -/

def stCanon3 : Formal.RecoveryWAL.WriterState :=
  { bytes := Formal.RecoveryWAL.encodeMany 2 0 rec3 ++ List.replicate 100 0,
    used := Formal.RecoveryWAL.totalOf rec3, nextSeq := 7 }

#eval appendView (Formal.RecoveryWAL.appendModel stCanon3 2 0 (.ack 9 7))
#eval scanView (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none
  (Formal.RecoveryWAL.encodeMany 2 0 (rec3 ++ [(7, .ack 9 7)])
    ++ List.replicate 52 0))
#eval Formal.RecoveryWAL.totalOf (rec3 ++ [(7, .ack 9 7)])
#eval scanView (Formal.RecoveryWAL.scanAux Formal.RecoveryWAL.recordCrcOk
  (fun _ => true) 0 0 none stCanon3.bytes)
#eval appendErr (Formal.RecoveryWAL.appendModel stCanon3 2 0
  (.effect 9 5 0xAB (List.replicate 5000 0)))

/-! ### Wave 18 executable anchors -/

def stEmpty : Formal.RecoveryWAL.WriterState :=
  { bytes := List.replicate 400 0, used := 0, nextSeq := 10 }

def psTwo : List Formal.RecoveryWAL.RecPayload :=
  [.instance 3 4, .ack 9 7]

def appendAllEnd : Option Formal.RecoveryWAL.WriterState →
    Option (Nat × Nat × Nat)
  | some st => some (st.used, st.nextSeq, st.bytes.length)
  | none => none

#eval appendAllEnd (Formal.RecoveryWAL.appendAll stEmpty 2 0 psTwo)
#eval (match Formal.RecoveryWAL.appendAll stEmpty 2 0 psTwo with
  | some st => scanView (Formal.RecoveryWAL.scanAux
      Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none st.bytes)
  | none => none)
#eval Formal.RecoveryWAL.totalOf (Formal.RecoveryWAL.pairFrom 10 psTwo)
#eval Formal.RecoveryWAL.lastUniv none (Formal.RecoveryWAL.pairFrom 10 psTwo)
#eval appendAllEnd (Formal.RecoveryWAL.appendAll stEmpty 2 0
  [.instance 3 4, .effect 9 5 0xAB (List.replicate 5000 0)])
#eval appendAllEnd (Formal.RecoveryWAL.appendAll stEmpty 2 0
  [.instance 3 4, .effect 9 5 0xAB (List.replicate 340 0)])

/-! ### Wave 19 executable anchors -/

#eval appendAllEnd (Formal.RecoveryWAL.appendAll stEmpty 1 1 psTwo)
#eval appendAllEnd (Formal.RecoveryWAL.appendAll stEmpty 2 2 psTwo)
#eval appendAllEnd (Formal.RecoveryWAL.appendAll stEmpty 2 0 [.ack 0 5])
#eval appendAllEnd (Formal.RecoveryWAL.appendAll stEmpty 2 0 [.ack 5 5])


/-! ### Wave 20 executable anchors -/

def hdr32 : List Nat := List.replicate 32 7

def stPre : Formal.RecoveryWAL.WriterState :=
  { bytes := hdr32 ++ (Formal.RecoveryWAL.encodeMany 2 0 rec3
        ++ List.replicate 100 0),
    used := 32 + Formal.RecoveryWAL.totalOf rec3, nextSeq := 7 }

#eval appendAllEnd (Formal.RecoveryWAL.appendAll stPre 2 0 [(.ack 9 7)])
#eval (match Formal.RecoveryWAL.appendAll stPre 2 0 [(.ack 9 7)] with
  | some st => scanView (Formal.RecoveryWAL.scanAux
      Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none
      (st.bytes.drop 32))
  | none => none)
#eval (stPre.bytes.drop 32).length


/-! ### Wave 21 executable anchors -/

def h21 : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 192 }

def seg21 : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader h21 ++
    (Formal.RecoveryWAL.encodeMany 2 0 (Formal.RecoveryWAL.pairFrom 1 psTwo)
      ++ List.replicate 60 0)

def openSegView : Formal.RecoveryWAL.OpenRes → Option (Nat × Nat × Nat)
  | .ok next used bytes => some (next, used, bytes.length)
  | .err _ => none

#eval openSegView (Formal.RecoveryWAL.openSegmentModel Formal.RecoveryWAL.recordCrcOk
  Formal.RecoveryWAL.segmentHeaderCrcOk seg21)
#eval appendAllEnd (Formal.RecoveryWAL.appendAll
  { bytes := seg21, used := 132, nextSeq := 3 } 2 0 [.ack 9 8])
#eval (match Formal.RecoveryWAL.appendAll
    { bytes := seg21, used := 132, nextSeq := 3 } 2 0 [.ack 9 8] with
  | some st => scanView (Formal.RecoveryWAL.scanAux
      Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none
      (st.bytes.drop 32))
  | none => none)


/-! ### Wave 22 executable anchors -/

def errTag : Formal.RecoveryWAL.AppendError → Nat
  | .tooLarge => 1
  | .full => 2
  | .badHeader => 3

def tryView : Formal.RecoveryWAL.WriterState ×
    Option Formal.RecoveryWAL.AppendError → Option (Nat × Nat × Nat × Nat)
  | (st, none) => some (st.used, st.nextSeq, st.bytes.length, 0)
  | (st, some e) => some (st.used, st.nextSeq, st.bytes.length, errTag e)

#eval tryView (Formal.RecoveryWAL.appendAllTry stEmpty 2 0 psTwo)
#eval tryView (Formal.RecoveryWAL.appendAllTry stEmpty 2 0
  [.instance 3 4, .effect 9 5 0xAB (List.replicate 5000 0)])
#eval tryView (Formal.RecoveryWAL.appendAllTry stEmpty 2 0
  [.instance 3 4, .effect 9 5 0xAB (List.replicate 340 0)])
#eval tryView (Formal.RecoveryWAL.appendAllTry stEmpty 2 2 psTwo)
#eval tryView (Formal.RecoveryWAL.appendAllTry stEmpty 2 0 [])


/-! ### Wave 23 executable anchors -/

def bsEmpty192 : List Nat := List.replicate 192 9

#eval (match Formal.RecoveryWAL.formatModel bsEmpty192 h21 with
  | some st => some (st.used, st.nextSeq, st.bytes.length)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsEmpty192 h21 with
  | some st => openSegView (Formal.RecoveryWAL.openSegmentModel
      Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk st.bytes)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsEmpty192 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAll st0 2 0 psTwo with
       | some st => scanView (Formal.RecoveryWAL.scanAux
           Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none
           (st.bytes.drop 32))
       | none => none)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel (List.replicate 100 0) h21 with
  | some _ => 1
  | none => 0)


/-! ### Wave 24 executable anchors -/

def bsSuffix200 : List Nat :=
  List.replicate 192 9 ++ [1, 2, 3, 4, 5, 6, 7, 8]

#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st => some (st.used, st.nextSeq, st.bytes.length)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st => openSegView (Formal.RecoveryWAL.openSegmentModel
      Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk st.bytes)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsEmpty192 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAll st0 2 0 psTwo with
       | some st => openSegView (Formal.RecoveryWAL.openSegmentModel
           Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk st.bytes)
       | none => none)
  | none => none)


/-! ### Wave 25 executable anchors -/

#eval (match Formal.RecoveryWAL.setEpochModel seg21 5 with
  | some (bs, hdr) =>
      some (hdr.instanceEpoch, hdr.segmentBytes, bs.length)
  | none => none)
#eval (match Formal.RecoveryWAL.setEpochModel seg21 5 with
  | some (bs, _) => openSegView (Formal.RecoveryWAL.openSegmentModel
      Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk bs)
  | none => none)
#eval (match Formal.RecoveryWAL.setEpochModel seg21 5 with
  | some (bs, _) => (Formal.RecoveryWAL.recordArea 192 bs).length
  | none => 0)
#eval (match Formal.RecoveryWAL.setEpochModel (List.replicate 40 0) 5 with
  | some _ => 1
  | none => 0)


/-! ### Wave 26 executable anchors -/

#eval (match Formal.RecoveryWAL.formatModel bsEmpty192 h21 with
  | some st0 => tryView (Formal.RecoveryWAL.appendAllTry st0 2 0
      [.instance 3 4, .effect 9 5 0xAB (List.replicate 5000 0)])
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsEmpty192 h21 with
  | some st0 => tryView (Formal.RecoveryWAL.appendAllTry st0 2 0
      [.instance 3 4, .effect 9 5 0xAB (List.replicate 120 0)])
  | none => none)
#eval Formal.RecoveryWAL.appendSeq
  (Formal.RecoveryWAL.lastUniv none
    (Formal.RecoveryWAL.pairFrom 1 []))
#eval Formal.RecoveryWAL.appendSeq
  (Formal.RecoveryWAL.lastUniv none
    (Formal.RecoveryWAL.pairFrom 1 psTwo))


/-! ### Wave 27 executable anchors -/

def bsSuffix242 : List Nat :=
  List.replicate 192 9 ++ List.replicate 50 0

#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 => appendAllEnd (Formal.RecoveryWAL.appendAllCap 192 st0 2 0 psTwo)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix242 h21 with
  | some st0 => appendAllEnd (Formal.RecoveryWAL.appendAllCap 192 st0 2 0
      [.instance 3 4, .effect 9 5 0xAB (List.replicate 60 0)])
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix242 h21 with
  | some st0 => appendAllEnd (Formal.RecoveryWAL.appendAll st0 2 0
      [.instance 3 4, .effect 9 5 0xAB (List.replicate 60 0)])
  | none => none)


/-! ### Wave 28 executable anchors -/

#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 => appendAllEnd (Formal.RecoveryWAL.appendAllCap 192 st0 2 0 psTwo)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAllCap 192 st0 2 0 psTwo with
       | some st => openSegView (Formal.RecoveryWAL.openSegmentModel
           Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
           st.bytes)
       | none => none)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAllCap 192 st0 2 0 psTwo with
       | some st => scanView (Formal.RecoveryWAL.scanAux
           Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none
           ((st.bytes.take 192).drop 32))
       | none => none)
  | none => none)


/-! ### Wave 29 executable anchors -/

#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 => tryView (Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0 psTwo)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 => tryView (Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0
      [.instance 3 4, .effect 9 5 0xAB (List.replicate 120 0)])
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix242 h21 with
  | some st0 => tryView (Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0
      [.instance 3 4, .effect 9 5 0xAB (List.replicate 120 0)])
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0
          [.instance 3 4, .effect 9 5 0xAB (List.replicate 120 0)] with
       | (stx, _) => openSegView (Formal.RecoveryWAL.openSegmentModel
           Formal.RecoveryWAL.recordCrcOk
           Formal.RecoveryWAL.segmentHeaderCrcOk stx.bytes))
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 => tryView (Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0
      [.instance 3 4, .effect 9 5 0xAB (List.replicate 5000 0)])
  | none => none)


/-! ### Wave 30 executable anchors -/

def h30 : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 64 }

def h164 : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 164 }

def openErrTag : Formal.RecoveryWAL.OpenRes → Nat
  | .ok _ _ _ => 0
  | .err .badMagic => 1
  | .err .badHeader => 2
  | .err .badVersion => 3
  | .err .badSequence => 4
  | .err .checksum => 5
  | .err .visit => 6
  | .err .other => 7

#eval openSegView (Formal.RecoveryWAL.openSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  ((Formal.RecoveryWAL.encodeSegmentHeader h30 ++
    (Formal.RecoveryWAL.encodeMany 2 0 [] ++ List.replicate 32 1)) ++ [7, 8]))
#eval (match Formal.RecoveryWAL.openSegmentModel
    Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
    ((Formal.RecoveryWAL.encodeSegmentHeader h30 ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ List.replicate 32 1)) ++ [7, 8]) with
  | .ok _ _ bs => scanView (Formal.RecoveryWAL.scanAux
      Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none
      (Formal.RecoveryWAL.recordArea 64 bs))
  | .err _ => none)
#eval openErrTag (Formal.RecoveryWAL.openSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  ((Formal.RecoveryWAL.encodeSegmentHeader
      { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 72 } ++
    (Formal.RecoveryWAL.encodeMany 2 0 [] ++ List.replicate 40 1)) ++ []))
#eval openSegView (Formal.RecoveryWAL.openSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  ((Formal.RecoveryWAL.encodeSegmentHeader h164 ++
    (Formal.RecoveryWAL.encodeMany 2 0
        (Formal.RecoveryWAL.pairFrom 1 psTwo) ++ List.replicate 32 1)) ++
    (List.replicate 164 9 ++ [7, 8]).drop 164))
#eval (match Formal.RecoveryWAL.formatModel (List.replicate 164 9 ++ [7, 8]) h164 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAllCap 164 st0 2 0 psTwo with
       | some st => some (st.used, st.nextSeq, st.bytes.length)
       | none => none)
  | none => none)


/-! ### Wave 31 executable anchors -/

def segEpochSuffix : List Nat :=
  ((Formal.RecoveryWAL.encodeSegmentHeader h21 ++
    (Formal.RecoveryWAL.encodeMany 2 0
        (Formal.RecoveryWAL.pairFrom 1 psTwo) ++ List.replicate 60 0)) ++ [7, 8])

#eval (match Formal.RecoveryWAL.setEpochModel segEpochSuffix 5 with
  | some (bs', hdr) => some (hdr.instanceEpoch, hdr.segmentBytes, bs'.length)
  | none => none)
#eval (match Formal.RecoveryWAL.setEpochModel segEpochSuffix 5 with
  | some (bs', _) => openSegView (Formal.RecoveryWAL.openSegmentModel
      Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk bs')
  | none => none)
#eval (match Formal.RecoveryWAL.setEpochModel segEpochSuffix 5 with
  | some (bs', _) => scanView (Formal.RecoveryWAL.scanAux
      Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none
      (Formal.RecoveryWAL.recordArea 192 bs'))
  | none => none)
#eval (match Formal.RecoveryWAL.setEpochModel
    ((Formal.RecoveryWAL.encodeSegmentHeader h30 ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ List.replicate 32 1)) ++ [7, 8])
    9 with
  | some (bs', _) => openSegView (Formal.RecoveryWAL.openSegmentModel
      Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk bs')
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAllCap 192 st0 2 0 psTwo with
       | some st' =>
           (match Formal.RecoveryWAL.setEpochModel st'.bytes 5 with
            | some (bs', hdr) => some (hdr.instanceEpoch, bs'.length)
            | none => none)
       | none => none)
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAllCap 192 st0 2 0 psTwo with
       | some st' =>
           (match Formal.RecoveryWAL.setEpochModel st'.bytes 5 with
            | some (bs', _) => openSegView (Formal.RecoveryWAL.openSegmentModel
                Formal.RecoveryWAL.recordCrcOk
                Formal.RecoveryWAL.segmentHeaderCrcOk bs')
            | none => none)
       | none => none)
  | none => none)


/-! ### Wave 32 executable anchors -/

#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      (match Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0
          [.instance 3 4, .effect 9 5 0xAB (List.replicate 5000 0)] with
       | (stx, _) => openSegView (Formal.RecoveryWAL.openSegmentModel
           Formal.RecoveryWAL.recordCrcOk
           Formal.RecoveryWAL.segmentHeaderCrcOk stx.bytes))
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      let r := Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0
        [.instance 3 4, .ack 0 5]
      (match r with
       | (stx, _) => some (tryView r,
           openSegView (Formal.RecoveryWAL.openSegmentModel
             Formal.RecoveryWAL.recordCrcOk
             Formal.RecoveryWAL.segmentHeaderCrcOk stx.bytes)))
  | none => none)
#eval (match Formal.RecoveryWAL.formatModel bsSuffix200 h21 with
  | some st0 =>
      let r := Formal.RecoveryWAL.appendAllCapTry 192 st0 2 0
        (psTwo ++ [Formal.RecoveryWAL.RecPayload.effect 9 5 0xAB (List.replicate 120 0)])
      (match r with
       | (stx, _) => some (tryView r,
           scanView (Formal.RecoveryWAL.scanAux
             Formal.RecoveryWAL.recordCrcOk (fun _ => true) 0 0 none
             ((stx.bytes.take 192).drop 32))))
  | none => none)


/-! ### Wave 33 executable anchors -/

#eval (match Formal.RecoveryWAL.openSegmentModel
    Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
    ((Formal.RecoveryWAL.encodeSegmentHeader h30 ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ List.replicate 32 1)) ++ [7, 8]) with
  | .ok _ _ bs' => openSegView (Formal.RecoveryWAL.openSegmentModel
      Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk bs')
  | .err _ => none)
#eval (match Formal.RecoveryWAL.openSegmentModel
    Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
    ((Formal.RecoveryWAL.encodeSegmentHeader h30 ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ List.replicate 32 1)) ++ [7, 8]) with
  | .ok next used bs' =>
      let st : Formal.RecoveryWAL.WriterState :=
        { bytes := bs', used := used, nextSeq := next }
      let out := Formal.RecoveryWAL.appendModelCap 64 st 2 0
        (Formal.RecoveryWAL.RecPayload.instance 3 4)
      (match out with
       | .err e st2 => some (errTag e, st2.used, st2.bytes.length,
           (match Formal.RecoveryWAL.appendAllCap 64 st 2 0
               [Formal.RecoveryWAL.RecPayload.instance 3 4] with
            | none => 1
            | some _ => 0))
       | .ok _ _ => none)
  | .err _ => none)


/-! ### Wave 34 executable anchors -/

def junkIncomplete : List Nat := List.take 64 (recBytes 1 100 3)

def h34 : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 96 }

#eval (match Formal.RecoveryWAL.openSegmentModel
    Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
    ((Formal.RecoveryWAL.encodeSegmentHeader h34 ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ junkIncomplete)) ++ []) with
  | .ok next used recovered =>
      let st : Formal.RecoveryWAL.WriterState :=
        { bytes := recovered, used := used, nextSeq := next }
      (match Formal.RecoveryWAL.appendAllCap 96 st 2 0
          [Formal.RecoveryWAL.RecPayload.instance 7 next] with
       | some stE =>
           (match Formal.RecoveryWAL.setEpochModel stE.bytes 5 with
            | some (bs', hdr) => some ((hdr.instanceEpoch, bs'.length),
                openSegView (Formal.RecoveryWAL.openSegmentModel
                  Formal.RecoveryWAL.recordCrcOk
                  Formal.RecoveryWAL.segmentHeaderCrcOk bs'))
            | none => none)
       | none => none)
  | .err _ => none)
#eval (match Formal.RecoveryWAL.openSegmentModel
    Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
    ((Formal.RecoveryWAL.encodeSegmentHeader
        { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 80 } ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ List.take 48 (recBytes 1 100 3))) ++
      []) with
  | .ok next used recovered =>
      let st : Formal.RecoveryWAL.WriterState :=
        { bytes := recovered, used := used, nextSeq := next }
      let out := Formal.RecoveryWAL.appendModelCap 80 st 2 0
        (Formal.RecoveryWAL.RecPayload.instance 7 next)
      (match out with
       | .err e st2 => some (errTag e, st2.used, st2.bytes.length,
           (match Formal.RecoveryWAL.appendAllCap 80 st 2 0
               [Formal.RecoveryWAL.RecPayload.instance 7 next] with
            | none => 1
            | some _ => 0))
       | .ok _ _ => none)
  | .err _ => none)


/-! ### Wave 35 executable anchors -/

def corruptCrc (r : List Nat) : List Nat :=
  r.take 36 ++ [(r.getD 36 0 + 1) % 256] ++ r.drop 37

def junkChecksum64 : List Nat :=
  corruptCrc (Formal.RecoveryWAL.encodeRecord 1 2 0
    (Formal.RecoveryWAL.RecPayload.ack 5 3)) ++ List.replicate 16 0

def junkChecksum48 : List Nat :=
  corruptCrc (Formal.RecoveryWAL.encodeRecord 1 2 0
    (Formal.RecoveryWAL.RecPayload.ack 5 3))

#eval (match Formal.RecoveryWAL.openSegmentModel
    Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
    ((Formal.RecoveryWAL.encodeSegmentHeader
        { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 96 } ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ junkChecksum64)) ++ []) with
  | .ok next used recovered =>
      let st : Formal.RecoveryWAL.WriterState :=
        { bytes := recovered, used := used, nextSeq := next }
      (match Formal.RecoveryWAL.appendAllCap 96 st 2 0
          [Formal.RecoveryWAL.RecPayload.instance 7 next] with
       | some stE =>
           (match Formal.RecoveryWAL.setEpochModel stE.bytes 5 with
            | some (bs', hdr) => some ((hdr.instanceEpoch, bs'.length),
                openSegView (Formal.RecoveryWAL.openSegmentModel
                  Formal.RecoveryWAL.recordCrcOk
                  Formal.RecoveryWAL.segmentHeaderCrcOk bs'))
            | none => none)
       | none => none)
  | .err _ => none)
#eval (match Formal.RecoveryWAL.openSegmentModel
    Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
    ((Formal.RecoveryWAL.encodeSegmentHeader
        { serviceName := 0x1122, instanceEpoch := 4, segmentBytes := 80 } ++
      (Formal.RecoveryWAL.encodeMany 2 0 [] ++ junkChecksum48)) ++ []) with
  | .ok next used recovered =>
      let st : Formal.RecoveryWAL.WriterState :=
        { bytes := recovered, used := used, nextSeq := next }
      let out := Formal.RecoveryWAL.appendModelCap 80 st 2 0
        (Formal.RecoveryWAL.RecPayload.instance 7 next)
      (match out with
       | .err e st2 => some (errTag e, st2.used, st2.bytes.length,
           (match Formal.RecoveryWAL.appendAllCap 80 st 2 0
               [Formal.RecoveryWAL.RecPayload.instance 7 next] with
            | none => 1
            | some _ => 0))
       | .ok _ _ => none)
  | .err _ => none)


/-! ### Wave 36 executable anchors -/

def rqStateTag : Formal.RecoveryWAL.RqState → Nat
  | .admitted => 0
  | .effectPending => 1
  | .complete _ => 2
  | .unknown _ => 3

def rqErrTag : Formal.RecoveryWAL.RqErr → Nat
  | .conflict => 1
  | .tableFull => 2
  | .badState => 3
  | .corrupt => 4
  | .retired => 5

def rqEntryView (e : Formal.RecoveryWAL.RqEntry) :
    Nat × Option Nat × Option Nat × Nat :=
  (e.op, e.effectHash, e.resultEpoch, rqStateTag e.state)

#eval (match Formal.RecoveryWAL.restoreModel 1
    [⟨2, 0, .admit 9 1 7 0 11⟩,
     ⟨2, 0, .effect 9 1 13 [1, 2]⟩,
     ⟨2, 0, .result 9 1 0 17 [3, 4]⟩] with
  | .ok (t, acks, prev) => some ((t.map rqEntryView).length,
      (t.map rqEntryView).head?, acks.length, prev)
  | .error e => some (0, none, 0, 100 + rqErrTag e))
#eval (match Formal.RecoveryWAL.restoreModel 1
    [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .admit 9 1 8 0 11⟩] with
  | .ok _ => 0
  | .error e => rqErrTag e)
#eval (match Formal.RecoveryWAL.restoreModel 1
    [⟨2, 0, .effect 9 1 13 []⟩] with
  | .ok _ => 0
  | .error e => rqErrTag e)
#eval (match Formal.RecoveryWAL.restoreModel 1
    [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .result 9 1 0 17 [3]⟩,
     ⟨2, 0, .ack 9 2⟩] with
  | .ok (t, acks, prev) => some (t.length, acks, prev)
  | .error _ => none)
#eval (match Formal.RecoveryWAL.restoreModel 1
    [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .ack 9 2⟩] with
  | .ok _ => 0
  | .error e => rqErrTag e)
#eval (match Formal.RecoveryWAL.restoreModel 7 [⟨5, 0, .instance 0 1⟩] with
  | .ok (_, _, prev) => prev
  | .error e => 100 + rqErrTag e)
#eval (match Formal.RecoveryWAL.restoreModel 7 [⟨0, 0, .instance 0 1⟩] with
  | .ok (_, _, prev) => prev
  | .error e => 100 + rqErrTag e)
#eval (match Formal.RecoveryWAL.restoreModel 1
    [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .result 9 1 0 17 []⟩,
     ⟨2, 0, .result 9 1 5 19 []⟩] with
  | .ok (t, _, _) => (t.map rqEntryView).head?
  | .error e => some (rqErrTag e, none, none, 0))
#eval (match Formal.RecoveryWAL.restoreModel 1
    [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .effect 9 1 13 [1]⟩,
     ⟨3, 1, .result 9 1 5 0 []⟩] with
  | .ok (t, _, _) => (t.map rqEntryView).head?
  | .error e => some (rqErrTag e, none, none, 0))

def admitMany (n : Nat) : Formal.RecoveryWAL.RqTable :=
  (List.range n).foldl (fun t i =>
    match Formal.RecoveryWAL.applyRqRecord t 1 0
        (Formal.RecoveryWAL.RecPayload.admit 9 (i + 1) 7 0 11) with
    | .ok t' => t'
    | .error _ => t) []

#eval (admitMany 16).length
#eval (match Formal.RecoveryWAL.applyRqRecord (admitMany 16) 1 0
    (Formal.RecoveryWAL.RecPayload.admit 9 17 7 0 11) with
  | .ok _ => 0
  | .error e => rqErrTag e)


/-! ### Wave 37 executable anchors -/

def exactFaultTag : Formal.RecoveryWAL.DecodeFault → Nat
  | .incomplete => 1
  | .badMagic => 2
  | .badVersion => 3
  | .badKind => 4
  | .badHeader => 5
  | .tooLarge => 6
  | .checksum => 7

def exactPayloadView : Formal.RecoveryWAL.RecPayload → Nat × List Nat
  | .instance previousEpoch nextSeq => (1, [previousEpoch, nextSeq])
  | .admit cookie reqSeq op flags16 argHash =>
      (2, [cookie, reqSeq, op, flags16, argHash])
  | .effect cookie reqSeq effectHash data =>
      (3, [cookie, reqSeq, effectHash, data.length])
  | .result cookie reqSeq status resultHash data =>
      (4, [cookie, reqSeq, status, resultHash, data.length])
  | .ack cookie nextSeq => (5, [cookie, nextSeq])

def exactView : Formal.RecoveryWAL.ExactParseOut →
    Option (Nat × Nat × Nat × Nat × List Nat × Nat)
  | .ok rec total =>
      match exactPayloadView rec.payload with
      | (kind, fields) =>
          some (rec.seq, rec.epoch, rec.flags, kind, fields, total)
  | .err _ => none

def exactErrView : Formal.RecoveryWAL.ExactParseOut → Nat
  | .ok _ _ => 0
  | .err fault => exactFaultTag fault

def reCrc (bs : List Nat) : List Nat :=
  let crc := Formal.RecoveryWAL.crc32c
    (bs.take 36 ++ [0, 0, 0, 0] ++ bs.drop 40)
  bs.take 36 ++ Formal.RecoveryWAL.leBytes crc 4 ++ bs.drop 40

#eval exactView (Formal.RecoveryWAL.parseRecordExact
  (Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)))
#eval exactView (Formal.RecoveryWAL.parseRecordExact
  (Formal.RecoveryWAL.encodeRecord 7 0 0 (.admit 9 5 1 0 0xAB)))
#eval exactView (Formal.RecoveryWAL.parseRecordExact
  (Formal.RecoveryWAL.encodeRecord 7 0 0 (.effect 9 5 0xAB [1, 2, 3])))
#eval exactView (Formal.RecoveryWAL.parseRecordExact
  (Formal.RecoveryWAL.encodeRecord 7 0 0 (.result 9 5 0 0xAB [1, 2, 3])))
#eval exactView (Formal.RecoveryWAL.parseRecordExact
  (Formal.RecoveryWAL.encodeRecord 7 0 0 (.ack 9 5)))

#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  ((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).set 0 1))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  ((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).set 4 9))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  ((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).set 6 9))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  ((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).set 7 2))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  (((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).set 8 21).set 9 16))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  ((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).set 36 0))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  ((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).take 39))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  ((Formal.RecoveryWAL.encodeRecord 1 2 0 (.instance 3 4)).set 8 60))

#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  (reCrc ((Formal.RecoveryWAL.encodeRecord 7 0 0 (.instance 3 4)).set 28 1)))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  (reCrc ((Formal.RecoveryWAL.encodeRecord 7 0 0 (.instance 3 4)).set 6 2)))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  (reCrc ((((Formal.RecoveryWAL.encodeRecord 7 0 0 (.effect 9 5 0xAB [1, 2, 3])).set 48 1).set 49 16))))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  (reCrc (((Formal.RecoveryWAL.encodeRecord 7 0 0 (.result 9 5 0 0xAB [1, 2, 3])).set 56 0))))
#eval exactErrView (Formal.RecoveryWAL.parseRecordExact
  (reCrc (((Formal.RecoveryWAL.encodeRecord 7 0 0 (.ack 9 5)).set 40 0))))

/-! #### Wave 38 axiom audit -/

#print axioms Formal.RecoveryWAL.lastCompleteResult_single
#print axioms Formal.RecoveryWAL.lastCompleteResult_two_matches
#print axioms Formal.RecoveryWAL.logAdmit_append_err_preserves
#print axioms Formal.RecoveryWAL.logAdmit_append_full_preserves
#print axioms Formal.RecoveryWAL.logAdmit_conflict
#print axioms Formal.RecoveryWAL.logAdmit_existing
#print axioms Formal.RecoveryWAL.logAdmit_retired
#print axioms Formal.RecoveryWAL.logAdmit_seqExhausted_partial_write
#print axioms Formal.RecoveryWAL.logAdmit_success_fields
#print axioms Formal.RecoveryWAL.logAdmit_tableFull
#print axioms Formal.RecoveryWAL.logComplete_append_full_preserves
#print axioms Formal.RecoveryWAL.logComplete_missing_badState
#print axioms Formal.RecoveryWAL.logComplete_success_admitted
#print axioms Formal.RecoveryWAL.logComplete_success_pending
#print axioms Formal.RecoveryWAL.logComplete_terminal_conflict
#print axioms Formal.RecoveryWAL.logEffect_admitted_pending
#print axioms Formal.RecoveryWAL.logEffect_admitted_success
#print axioms Formal.RecoveryWAL.logEffect_append_full_preserves
#print axioms Formal.RecoveryWAL.logEffect_complete_conflict
#print axioms Formal.RecoveryWAL.logEffect_missing_badState
#print axioms Formal.RecoveryWAL.logEffect_pending_conflict
#print axioms Formal.RecoveryWAL.logEffect_pending_same_idempotent
#print axioms Formal.RecoveryWAL.logEffect_unknown_conflict
#print axioms Formal.RecoveryWAL.logQuery_complete_finds_result
#print axioms Formal.RecoveryWAL.logQuery_complete_ignores_unknown_flag
#print axioms Formal.RecoveryWAL.logQuery_complete_last_match
#print axioms Formal.RecoveryWAL.logQuery_complete_missing_corrupt
#print axioms Formal.RecoveryWAL.logQuery_effectPending_unknown
#print axioms Formal.RecoveryWAL.logQuery_explicit_unknown
#print axioms Formal.RecoveryWAL.logQuery_inProgress
#print axioms Formal.RecoveryWAL.logQuery_notFound
#print axioms Formal.RecoveryWAL.logUnknown_admitted_badState
#print axioms Formal.RecoveryWAL.logUnknown_missing_badState
#print axioms Formal.RecoveryWAL.logUnknown_success
#print axioms Formal.RecoveryWAL.logUnknown_terminal_conflict

/-! ### Wave 38 executable anchors -/

def w38ErrTag : Formal.RecoveryWAL.LogErr → Nat
  | .request e => rqErrTag e
  | .wal e =>
      match e with
      | .tooLarge => 10
      | .full => 11
      | .badHeader => 12

def w38StateList : Formal.RecoveryWAL.RqState → List Nat
  | .admitted => [0]
  | .effectPending => [1]
  | .complete s => [2, s]
  | .unknown s => [3, s]

def w38AdmitVal : Formal.RecoveryWAL.AdmitOutcome → List Nat
  | .new => [0]
  | .existing s => 1 :: w38StateList s

def w38Stats (l : Formal.RecoveryWAL.RqLog) : Nat × Nat × Nat × Nat × Nat :=
  (l.table.length, l.recs.length, l.st.used, l.st.nextSeq, l.acks.length)

def w38LiveView {α : Type} (vf : α → List Nat)
    (o : Formal.RecoveryWAL.LiveOut α) :
    List Nat × (Nat × Nat × Nat × Nat × Nat) :=
  match o with
  | .ok v l => (vf v, w38Stats l)
  | .err e l => ([98, w38ErrTag e], w38Stats l)

def w38UnitVal : Unit → List Nat := fun _ => []

def w38OutLog {α : Type} : Formal.RecoveryWAL.LiveOut α →
    Formal.RecoveryWAL.RqLog
  | .ok _ l => l
  | .err _ l => l

def w38QueryView : Formal.RecoveryWAL.QueryLiveOut → Nat × Nat × List Nat
  | .corrupt => (9, 0, [])
  | .ok q =>
      match q with
      | .notFound => (0, 0, [])
      | .inProgress => (1, 0, [])
      | .unknown none => (2, 0, [])
      | .unknown (some s) => (2, 1, [s])
      | .complete st data => (3, st, data)

def w38Base (cap epoch : Nat) : Formal.RecoveryWAL.RqLog :=
  { capacity := cap
    st := { bytes := List.replicate cap 0, used := 0, nextSeq := 1 }
    epoch := epoch
    table := []
    acks := []
    recs := [] }

def w38Id1 : Formal.RecoveryWAL.ReqId := Formal.RecoveryWAL.mkReqId 9 1

def w38L0 := w38Base 2048 1
def w38L1 := w38OutLog (Formal.RecoveryWAL.logAdmit w38L0 w38Id1 7 0 11)
def w38L2 := w38OutLog (Formal.RecoveryWAL.logEffect w38L1 w38Id1 [1, 2, 3])
def w38L3 := w38OutLog (Formal.RecoveryWAL.logComplete w38L2 w38Id1 5 [4, 5])

-- admit -> effect -> complete lifecycle and query states
#eval w38LiveView w38AdmitVal (Formal.RecoveryWAL.logAdmit w38L0 w38Id1 7 0 11)
#eval w38QueryView (Formal.RecoveryWAL.queryLog w38L0 w38Id1)
#eval w38QueryView (Formal.RecoveryWAL.queryLog w38L1 w38Id1)
#eval (w38L1.st.bytes.take 56) ==
  Formal.RecoveryWAL.encodeRecord 1 1 0 (.admit 9 1 7 0 11)
#eval w38LiveView w38UnitVal (Formal.RecoveryWAL.logEffect w38L1 w38Id1 [1, 2, 3])
#eval w38QueryView (Formal.RecoveryWAL.queryLog w38L2 w38Id1)
#eval w38LiveView w38UnitVal (Formal.RecoveryWAL.logComplete w38L2 w38Id1 5 [4, 5])
#eval w38QueryView (Formal.RecoveryWAL.queryLog w38L3 w38Id1)

-- repeated effect with same data is idempotent and does not grow used
#eval (match Formal.RecoveryWAL.logEffect w38L2 w38Id1 [1, 2, 3] with
  | .ok _ l => (w38L2.st.used, l.st.used, l.recs.length, l.st.nextSeq)
  | .err e _ => (w38L2.st.used, 0, 0, w38ErrTag e))

-- unknown allowed only from effectPending
#eval w38LiveView w38UnitVal (Formal.RecoveryWAL.logUnknown w38L1 w38Id1 3)
#eval w38LiveView w38UnitVal (Formal.RecoveryWAL.logUnknown w38L2 w38Id1 3)
#eval w38LiveView w38UnitVal (Formal.RecoveryWAL.logUnknown w38L3 w38Id1 3)
def w38LU := w38OutLog (Formal.RecoveryWAL.logUnknown w38L2 w38Id1 3)
#eval w38QueryView (Formal.RecoveryWAL.queryLog w38LU w38Id1)
#eval ((w38LU.recs.reverse.head?).map fun r => (r.epoch, r.flags, r.payload))

-- admit duplicate, conflict, retired and table full
#eval w38LiveView w38AdmitVal (Formal.RecoveryWAL.logAdmit w38L3 w38Id1 7 0 11)
#eval w38LiveView w38AdmitVal (Formal.RecoveryWAL.logAdmit w38L3 w38Id1 8 0 11)
#eval w38LiveView w38AdmitVal
  (Formal.RecoveryWAL.logAdmit { w38L0 with acks := [(9, 2)] } w38Id1 7 0 11)
#eval w38LiveView w38AdmitVal
  (Formal.RecoveryWAL.logAdmit { w38L0 with table := admitMany 16 }
    (Formal.RecoveryWAL.mkReqId 9 17) 7 0 11)

-- query Complete takes the last matching result and ignores unknown-flagged records
def w38LMulti := { w38L3 with recs := w38L3.recs ++
  ([{ epoch := 1, flags := 0,
      payload := Formal.RecoveryWAL.RecPayload.result 9 1 5 0 [7, 8] }] :
    List Formal.RecoveryWAL.RawRec) }
#eval w38QueryView (Formal.RecoveryWAL.queryLog w38LMulti w38Id1)
def w38LUnknownOnly := { w38L3 with recs :=
  ([{ epoch := 1, flags := 1,
      payload := Formal.RecoveryWAL.RecPayload.result 9 1 5 0 [9] }] :
    List Formal.RecoveryWAL.RawRec) }
#eval w38QueryView (Formal.RecoveryWAL.queryLog w38LUnknownOnly w38Id1)

-- capacity full leaves table and records unchanged
#eval w38LiveView w38AdmitVal
  (Formal.RecoveryWAL.logAdmit (w38Base 10 1) w38Id1 7 0 11)
def w38L1Full := { w38L1 with capacity := 56 }
#eval w38LiveView w38UnitVal
  (Formal.RecoveryWAL.logEffect w38L1Full w38Id1 [1])

-- seq exhausted: partial write updates bytes/used but not nextSeq or table
def w38LSeq := { w38Base 2048 1 with
  st := { bytes := List.replicate 2048 0, used := 0,
          nextSeq := Formal.RecoveryWAL.u64Max } }
#eval (match Formal.RecoveryWAL.logAdmit w38LSeq w38Id1 7 0 11 with
  | .err e l => (w38ErrTag e, l.st.used,
      l.st.nextSeq == Formal.RecoveryWAL.u64Max,
      l.table.length, l.recs.length, l.st.bytes.length)
  | .ok _ l => (0, l.st.used,
      l.st.nextSeq == Formal.RecoveryWAL.u64Max,
      l.table.length, l.recs.length, l.st.bytes.length))

/-! #### Wave 39 axiom audit -/

#print axioms Formal.RecoveryWAL.appendCap_instance_full
#print axioms Formal.RecoveryWAL.appendCap_instance_ok
#print axioms Formal.RecoveryWAL.appendCap_instance_seqExhausted
#print axioms Formal.RecoveryWAL.attachLogModel_error
#print axioms Formal.RecoveryWAL.attachLogModel_no_publish
#print axioms Formal.RecoveryWAL.attachLogModel_ok
#print axioms Formal.RecoveryWAL.attachLogModel_previous_uses_instance_max
#print axioms Formal.RecoveryWAL.createLogModel_badCapacity
#print axioms Formal.RecoveryWAL.createLogModel_full
#print axioms Formal.RecoveryWAL.createLogModel_ok
#print axioms Formal.RecoveryWAL.createLogModel_restore_previous
#print axioms Formal.RecoveryWAL.formatModel_nextSeq_eq
#print axioms Formal.RecoveryWAL.formatModel_some_eq
#print axioms Formal.RecoveryWAL.instancePayload_valid
#print axioms Formal.RecoveryWAL.openLogModel_epoch_overflow
#print axioms Formal.RecoveryWAL.openLogModel_full_preserves
#print axioms Formal.RecoveryWAL.openLogModel_previous_uses_instance_max
#print axioms Formal.RecoveryWAL.openLogModel_publishes_month
#print axioms Formal.RecoveryWAL.openLogModel_reopen_next
#print axioms Formal.RecoveryWAL.openLogModel_restore_error
#print axioms Formal.RecoveryWAL.openLogModel_seqExhausted
#print axioms Formal.RecoveryWAL.openLogModel_success_fields
#print axioms Formal.RecoveryWAL.openLogModel_success_header
#print axioms Formal.RecoveryWAL.payloadError_instance_zero
#print axioms Formal.RecoveryWAL.previousEpochOf_self
#print axioms Formal.RecoveryWAL.restoreModel_instance_payload
#print axioms Formal.RecoveryWAL.restoreModel_two_instances
#print axioms Formal.RecoveryWAL.setEpochModel_some_spec

/-! ### Wave 39 executable anchors -/

def w39ErrTag : Formal.RecoveryWAL.LogErr → Nat := w38ErrTag

def w39HdrEpoch (bs : List Nat) : Nat :=
  match Formal.RecoveryWAL.parseHeader
      Formal.RecoveryWAL.segmentHeaderCrcOk bs with
  | .ok h => h.instanceEpoch
  | .err _ => 999

def w39HeaderOf (bs : List Nat) : Formal.RecoveryWAL.SegmentHeader :=
  match Formal.RecoveryWAL.parseHeader
      Formal.RecoveryWAL.segmentHeaderCrcOk bs with
  | .ok h => h
  | .err _ => { serviceName := 0, instanceEpoch := 0, segmentBytes := 0 }

def w39Hdr (cap : Nat) : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 7, instanceEpoch := 1, segmentBytes := cap }

def w39Zero (cap : Nat) : List Nat := List.replicate cap 0

def w39St : Formal.RecoveryWAL.WriterState :=
  { bytes := List.replicate 256 0, used := 84, nextSeq := 2 }

def w39CreateErr (r : Except Formal.RecoveryWAL.LogErr
    Formal.RecoveryWAL.RqLog) : Nat :=
  match r with
  | .ok _ => 0
  | .error e => w39ErrTag e

def w39CreateView (r : Except Formal.RecoveryWAL.LogErr
    Formal.RecoveryWAL.RqLog) : List Nat :=
  match r with
  | .error e => [100 + w39ErrTag e]
  | .ok l =>
      let openPair :=
        match Formal.RecoveryWAL.openSegmentModel
            Formal.RecoveryWAL.recordCrcOk
            Formal.RecoveryWAL.segmentHeaderCrcOk l.st.bytes with
        | .ok nxt used _ => [nxt, used]
        | .err _ => [999, 999]
      let last := match l.recs.reverse.head? with
        | some x => [x.epoch, x.flags]
        | none => [999, 999]
      [0, l.epoch, l.st.used, l.st.nextSeq, l.capacity,
        l.recs.length, w39HdrEpoch l.st.bytes] ++ openPair ++ last

def w39OpenStats (l : Formal.RecoveryWAL.RqLog) : List Nat :=
  [l.epoch, l.st.used, l.st.nextSeq, l.recs.length,
    w39HdrEpoch l.st.bytes]

def w39OpenView : Formal.RecoveryWAL.OpenLogOut → List Nat
  | .ok l => 0 :: w39OpenStats l
  | .err e l => (100 + w39ErrTag e) :: w39OpenStats l

def w39AttachView (st : Formal.RecoveryWAL.WriterState)
    (r : Except Formal.RecoveryWAL.RqErr Formal.RecoveryWAL.RqLog) :
    List Nat :=
  match r with
  | .error e => [100 + rqErrTag e]
  | .ok l =>
      [0, l.epoch, l.capacity, l.recs.length,
        (if l.st.bytes == st.bytes then 1 else 0),
        l.st.used, l.st.nextSeq]

-- create: empty segment, format + Instance + header epoch publication
#eval w39CreateView
  (Formal.RecoveryWAL.createLogModel (w39Zero 256) (w39Hdr 256) 5)
#eval w39CreateErr
  (Formal.RecoveryWAL.createLogModel (w39Zero 31) (w39Hdr 31) 5)
#eval w39CreateErr
  (Formal.RecoveryWAL.createLogModel (w39Zero 60) (w39Hdr 60) 5)

-- open: one existing Instance epoch 5, requested 1 publishes 6, then 7
#eval match Formal.RecoveryWAL.createLogModel (w39Zero 256) (w39Hdr 256) 5 with
  | .error e => [100 + w39ErrTag e]
  | .ok c =>
      let h := w39HeaderOf c.st.bytes
      match Formal.RecoveryWAL.openLogModel h c.st c.recs 1 with
      | .err e l => [100 + w39ErrTag e, l.epoch]
      | .ok o1 =>
          let h1 := w39HeaderOf o1.st.bytes
          match Formal.RecoveryWAL.openLogModel h1 o1.st o1.recs 1 with
          | .err e l => [200 + w39ErrTag e, l.epoch]
          | .ok o2 =>
              [0, o1.epoch, o1.st.used, o1.st.nextSeq, o1.recs.length,
                w39HdrEpoch o1.st.bytes,
                o2.epoch, o2.st.used, o2.st.nextSeq, o2.recs.length,
                w39HdrEpoch o2.st.bytes]

-- open: requested epoch 9 above previous 5 publishes 9
#eval match Formal.RecoveryWAL.createLogModel (w39Zero 256) (w39Hdr 256) 5 with
  | .error e => [100 + w39ErrTag e]
  | .ok c =>
      w39OpenView (Formal.RecoveryWAL.openLogModel
        (w39HeaderOf c.st.bytes) c.st c.recs 9)

-- open full: remaining 44 < 52, no header update
#eval match Formal.RecoveryWAL.createLogModel (w39Zero 128) (w39Hdr 128) 5 with
  | .error e => [100 + w39ErrTag e]
  | .ok c =>
      w39OpenView (Formal.RecoveryWAL.openLogModel
        (w39HeaderOf c.st.bytes) c.st c.recs 1)

-- open epoch overflow: previous = u32Max fails closed
#eval match Formal.RecoveryWAL.createLogModel (w39Zero 256) (w39Hdr 256)
    Formal.RecoveryWAL.u32Max with
  | .error e => [100 + w39ErrTag e]
  | .ok c =>
      w39OpenView (Formal.RecoveryWAL.openLogModel
        (w39HeaderOf c.st.bytes) c.st c.recs 1)

-- attach: no publish, bytes unchanged, epoch from old Instance max
#eval w39AttachView w39St
  (Formal.RecoveryWAL.attachLogModel
    { serviceName := 7, instanceEpoch := 7, segmentBytes := 256 } w39St
    [⟨3, 0, .instance 0 1⟩, ⟨5, 0, .instance 0 1⟩])

-- attach: empty segment falls back to header instance epoch
#eval w39AttachView w39St
  (Formal.RecoveryWAL.attachLogModel
    { serviceName := 7, instanceEpoch := 9, segmentBytes := 256 } w39St [])

-- attach: restore error propagates unchanged
#eval w39AttachView w39St
  (Formal.RecoveryWAL.attachLogModel
    { serviceName := 7, instanceEpoch := 7, segmentBytes := 256 } w39St
    [⟨2, 0, .admit 9 1 7 0 11⟩, ⟨2, 0, .admit 9 1 8 0 11⟩])

/-! #### Wave 40 axiom audit -/
#print axioms Formal.RecoveryWAL.belowSeq_true_iff
#print axioms Formal.RecoveryWAL.belowSeq_false_iff
#print axioms Formal.RecoveryWAL.setAck_length
#print axioms Formal.RecoveryWAL.findAck_setAck_other
#print axioms Formal.RecoveryWAL.removeBelowAux_mem_iff
#print axioms Formal.RecoveryWAL.removeBelowAux_length_le
#print axioms Formal.RecoveryWAL.removeBelowAux_findRq_removed
#print axioms Formal.RecoveryWAL.removeBelowAux_findRq_kept
#print axioms Formal.RecoveryWAL.recordRqAck_ok_findAck
#print axioms Formal.RecoveryWAL.logAcknowledge_zero_cookie
#print axioms Formal.RecoveryWAL.logAcknowledge_regression
#print axioms Formal.RecoveryWAL.logAcknowledge_noop_equal
#print axioms Formal.RecoveryWAL.logAcknowledge_unresolved_below
#print axioms Formal.RecoveryWAL.logAcknowledge_unresolved_admitted_example
#print axioms Formal.RecoveryWAL.logAcknowledge_unresolved_effectPending_example
#print axioms Formal.RecoveryWAL.logAcknowledge_tableFull
#print axioms Formal.RecoveryWAL.logAcknowledge_append_err_preserves
#print axioms Formal.RecoveryWAL.logAcknowledge_append_full_preserves
#print axioms Formal.RecoveryWAL.logAcknowledge_seqExhausted
#print axioms Formal.RecoveryWAL.logAcknowledge_success_fields
#print axioms Formal.RecoveryWAL.logAcknowledge_success_retained_iff
#print axioms Formal.RecoveryWAL.restoreModel_ack_only_example
#print axioms Formal.RecoveryWAL.restoreModel_ack_reopen_example

/-! ### Wave 40 executable anchors -/

def w40NatVal (n : Nat) : List Nat := [n]

-- zero cookie / regression / equal watermark no-op
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w38L3 0 2)
def w40A1 := w38OutLog (Formal.RecoveryWAL.logAcknowledge w38L3 9 2)
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w38L3 9 2)
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w40A1 9 1)
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w40A1 9 2)

-- unsettled Admitted / EffectPending below watermark reject
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w38L1 9 2)
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w38L2 9 2)

-- 16-client acknowledgment table full (no free slot)
def w40FullAcks : Formal.RecoveryWAL.RqLog :=
  { w38L3 with acks := (List.range 16).map (fun i => (100 + i, 1)) }
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w40FullAcks 9 2)

-- new cookie success and subsequent retired admit
def w40NewAck := w38OutLog (Formal.RecoveryWAL.logAcknowledge w38L0 9 2)
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w38L0 9 2)
#eval w38LiveView w38AdmitVal (Formal.RecoveryWAL.logAdmit w40NewAck w38Id1 7 0 11)

-- full capacity preserves state; seq exhaustion partially writes writer only
#eval w38LiveView w40NatVal
  (Formal.RecoveryWAL.logAcknowledge { w38L3 with capacity := 177 } 9 2)
def w40SeqLog : Formal.RecoveryWAL.RqLog :=
  { w38L3 with st := { w38L3.st with nextSeq := Formal.RecoveryWAL.u64Max } }
#eval w38LiveView w40NatVal (Formal.RecoveryWAL.logAcknowledge w40SeqLog 9 2)

-- durable Ack record reopens with watermark retained and Complete retired
#eval (match Formal.RecoveryWAL.restoreModel 1 w40A1.recs with
  | .ok (t, acks, prev) => some (t.length, acks, prev)
  | .error _ => none)
#eval ((w40A1.recs.reverse.head?).map fun r => (r.epoch, r.flags, r.payload))

/-! #### Wave 41 axiom audit -/
#print axioms Formal.RecoveryWAL.payloadReqId_admit_effect_result
#print axioms Formal.RecoveryWAL.tracksPayload_instance_ack
#print axioms Formal.RecoveryWAL.compactStep_untracked
#print axioms Formal.RecoveryWAL.compactStep_tracked
#print axioms Formal.RecoveryWAL.compactTracked_ok_fields
#print axioms Formal.RecoveryWAL.compactTracked_ok_spec
#print axioms Formal.RecoveryWAL.compactTracked_append_err
#print axioms Formal.RecoveryWAL.compactTracked_apply_err
#print axioms Formal.RecoveryWAL.compactAux_cons_ok
#print axioms Formal.RecoveryWAL.compactAux_cons_err
#print axioms Formal.RecoveryWAL.compactAux_skip
#print axioms Formal.RecoveryWAL.compactAux_singleton_tracked_fields
#print axioms Formal.RecoveryWAL.compactAux_two_tracked_order
#print axioms Formal.RecoveryWAL.compactAux_skip_instance
#print axioms Formal.RecoveryWAL.compactAux_skip_ack
#print axioms Formal.RecoveryWAL.compactAux_skip_untracked_admit
#print axioms Formal.RecoveryWAL.compactAux_admit_tracked_used
#print axioms Formal.RecoveryWAL.appendCap_preserves_hdr
#print axioms Formal.RecoveryWAL.compactStep_hdr_invariant
#print axioms Formal.RecoveryWAL.compactAux_parseHeader
#print axioms Formal.RecoveryWAL.compactAckStep_skips
#print axioms Formal.RecoveryWAL.compactAckStep_write_fields
#print axioms Formal.RecoveryWAL.compactAckStep_append_err
#print axioms Formal.RecoveryWAL.compactAckScan_kept_prefix
#print axioms Formal.RecoveryWAL.compactAckScan_parseHeader
#print axioms Formal.RecoveryWAL.compactLogModel_ok_fields
#print axioms Formal.RecoveryWAL.compactLogModel_success_fields
#print axioms Formal.RecoveryWAL.compactLogModel_compactAux_err
#print axioms Formal.RecoveryWAL.compactLogModel_ack_err
#print axioms Formal.RecoveryWAL.compactLogModel_small_target
#print axioms Formal.RecoveryWAL.compactLogModel_header
#print axioms Formal.RecoveryWAL.compactAux_append_failure
#print axioms Formal.RecoveryWAL.compactAckScan_empty_tracks_ack_example
#print axioms Formal.RecoveryWAL.compactAux_result_flags_example
#print axioms Formal.RecoveryWAL.compactAux_untracked_and_ack_dropped_example
#print axioms Formal.RecoveryWAL.restoreModel_compact_reopen_watermark_retired_example
#print axioms Formal.RecoveryWAL.compactLogModel_insufficient_capacity_example
#print axioms Formal.RecoveryWAL.compactLogModel_source_unchanged

/-! ### Wave 41 executable anchors -/

def w41ErrTag : Formal.RecoveryWAL.LogErr → Nat := w38ErrTag

def w41Rep (n : Nat) : List Nat := List.replicate n 0

def w41PayloadView : Formal.RecoveryWAL.RecPayload → List Nat
  | .instance p n => [1, p, n]
  | .admit c s _ _ _ => [2, c, s]
  | .effect c s _ d => [3, c, s, d.length]
  | .result c s st _ d => [4, c, s, st, d.length]
  | .ack c n => [5, c, n]

def w41RecView (r : Formal.RecoveryWAL.RawRec) : List Nat :=
  [r.epoch, r.flags] ++ w41PayloadView r.payload

def w41HeaderView (bs : List Nat) : List Nat :=
  match Formal.RecoveryWAL.parseHeader
      Formal.RecoveryWAL.segmentHeaderCrcOk bs with
  | .ok h => [h.serviceName, h.instanceEpoch, h.segmentBytes]
  | .err _ => [999, 999, 999]

def w41TableView (t : Formal.RecoveryWAL.RqTable) : List (List Nat) :=
  t.map fun e =>
    [e.id.cookie, e.id.seq, (e.resultEpoch.getD 999)] ++ w38StateList e.state

def w41SourceHeader : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 7, instanceEpoch := 1, segmentBytes := 512 }

def w41Source : Formal.RecoveryWAL.RqLog :=
  { capacity := 512
    st := { bytes := w41Rep 512, used := 84, nextSeq := 2 }
    epoch := 5
    table :=
      [{ id := Formal.RecoveryWAL.mkReqId 9 1, op := 7, argHash := 11,
         effectHash := some 13, resultEpoch := some 1,
         state := .complete 0 },
       { id := Formal.RecoveryWAL.mkReqId 10 4, op := 8, argHash := 12,
         effectHash := some 14, resultEpoch := some 3,
         state := .unknown 5 }]
    acks := [(9, 2), (10, 3), (14, 1), (0, 4)]
    recs :=
      [⟨5, 0, .instance 0 1⟩,
       ⟨2, 0, .admit 9 1 7 0 11⟩,
       ⟨4, 0, .admit 10 2 9 0 22⟩,
       ⟨2, 0, .effect 9 1 13 [1, 2]⟩,
       ⟨4, 0, .result 10 2 0 21 [7]⟩,
       ⟨1, 0, .result 9 1 0 17 [3, 4]⟩,
       ⟨2, 0, .admit 10 4 8 0 12⟩,
       ⟨2, 0, .effect 10 4 14 [5]⟩,
       ⟨3, 1, .result 10 4 5 0 [6]⟩,
       ⟨2, 0, .ack 9 2⟩,
       ⟨3, 0, .ack 12 9⟩] }

def w41Compact (source : Formal.RecoveryWAL.RqLog)
    (hdr : Formal.RecoveryWAL.SegmentHeader) (cap : Nat) :
    Except Formal.RecoveryWAL.LogErr Formal.RecoveryWAL.RqLog :=
  Formal.RecoveryWAL.compactLogModel source hdr (w41Rep cap)

def w41Log : Formal.RecoveryWAL.RqLog :=
  match w41Compact w41Source w41SourceHeader 768 with
  | .ok l => l
  | .error _ => w41Source

-- tracked complete kept, untracked acked records dropped; Ack watermarks written
#eval w41HeaderView w41Log.st.bytes
#eval w41Log.recs.map w41RecView
#eval w41TableView w41Log.table
#eval (w41Log.st.used, w41Log.st.nextSeq, w41Log.recs.length)
#eval w41Log.acks

-- small target: full / badHeader error tags and source fields unchanged
#eval match w41Compact w41Source w41SourceHeader 83 with
  | .error e => [w41ErrTag e, w41Source.table.length,
      w41Source.recs.length, w41Source.epoch, w41Source.acks.length]
  | .ok _ => []
#eval match w41Compact w41Source w41SourceHeader 31 with
  | .error e => [w41ErrTag e, w41Source.table.length,
      w41Source.recs.length, w41Source.epoch, w41Source.acks.length]
  | .ok _ => []

-- reopen compact log: watermark retained, old Complete (9,1) retired
#eval match Formal.RecoveryWAL.restoreModel 5 w41Log.recs with
  | .ok (t, acks, prev) => (t.length, w41TableView t, acks, prev)
  | .error e => ((999 : Nat), [[90 + rqErrTag e]],
      ([] : Formal.RecoveryWAL.AckList), (0 : Nat))

-- flags=1 Result (Unknown) keeps epoch 3 and flags 1 after compaction
#eval (w41Log.recs.filter (fun r =>
    match r.payload with
    | .result 10 4 st _ _ => st == 5
    | _ => false)).map w41RecView

-- empty tracked table: only Ack watermarks > 1 are copied, nextSeq=1 skipped
def w41EmptyHeader : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 9, instanceEpoch := 1, segmentBytes := 512 }

def w41EmptySource : Formal.RecoveryWAL.RqLog :=
  { capacity := 512
    st := { bytes := w41Rep 512, used := 84, nextSeq := 2 }
    epoch := 6
    table := []
    acks := [(9, 5), (14, 1), (0, 7), (15, 2)]
    recs := [⟨6, 0, .instance 0 1⟩, ⟨2, 0, .admit 3 1 1 0 1⟩] }

def w41EmptyLog : Formal.RecoveryWAL.RqLog :=
  match w41Compact w41EmptySource w41EmptyHeader 512 with
  | .ok l => l
  | .error _ => w41EmptySource

#eval match w41Compact w41EmptySource w41EmptyHeader 512 with
  | .error e => 100 + w41ErrTag e
  | .ok _ => 0
#eval w41HeaderView w41EmptyLog.st.bytes
#eval w41EmptyLog.recs.map w41RecView
#eval (w41EmptyLog.table.length, w41EmptyLog.st.used,
  w41EmptyLog.st.nextSeq, w41EmptyLog.acks)

#print axioms Formal.RecoveryWAL.switchMagic_leBytes
#print axioms Formal.RecoveryWAL.encodeSwitchBank_rejects_bad_active
#print axioms Formal.RecoveryWAL.encodeSwitchBank_rejects_bad_previous
#print axioms Formal.RecoveryWAL.encodeSwitchBank_rejects_same_slot
#print axioms Formal.RecoveryWAL.encodeSwitchBank_rejects_zero_generation
#print axioms Formal.RecoveryWAL.encodeSwitchBankBase_length
#print axioms Formal.RecoveryWAL.encodeSwitchBank_length
#print axioms Formal.RecoveryWAL.encodeSwitchBankBase_all_lt
#print axioms Formal.RecoveryWAL.encodeSwitchBank_fields
#print axioms Formal.RecoveryWAL.allZero_eq_false_of_mem
#print axioms Formal.RecoveryWAL.readSwitchBank_blank
#print axioms Formal.RecoveryWAL.readSwitchBank_badMagic
#print axioms Formal.RecoveryWAL.readSwitchBank_badVersion
#print axioms Formal.RecoveryWAL.readSwitchBank_badChecksum
#print axioms Formal.RecoveryWAL.readSwitchBank_badFields
#print axioms Formal.RecoveryWAL.readSwitchBank_encode
#print axioms Formal.RecoveryWAL.readSwitchBank_prefix
#print axioms Formal.RecoveryWAL.switchBankAt_zero_append
#print axioms Formal.RecoveryWAL.switchBankAt_one_append
#print axioms Formal.RecoveryWAL.readSwitchBank_zero16
#print axioms Formal.RecoveryWAL.switchBankAt_zero_blank
#print axioms Formal.RecoveryWAL.readSwitchControl_blank
#print axioms Formal.RecoveryWAL.readSwitchControl_one_bank_first
#print axioms Formal.RecoveryWAL.readSwitchControl_one_bank_second
#print axioms Formal.RecoveryWAL.readSwitchControl_two_banks
#print axioms Formal.RecoveryWAL.readSwitchControl_newer_first
#print axioms Formal.RecoveryWAL.readSwitchControl_newer_second
#print axioms Formal.RecoveryWAL.readSwitchControl_equal_generation_torn
#print axioms Formal.RecoveryWAL.readSwitchBank_switchCorruptBank
#print axioms Formal.RecoveryWAL.readSwitchControl_torn_newest_falls_back_previous
#print axioms Formal.RecoveryWAL.readSwitchControl_both_corrupt_torn
#print axioms Formal.RecoveryWAL.readSwitchControl_short
#print axioms Formal.RecoveryWAL.chooseSwitchActive_valid
#print axioms Formal.RecoveryWAL.chooseSwitchActive_empty_fallback
#print axioms Formal.RecoveryWAL.chooseSwitchActive_torn_none
#print axioms Formal.RecoveryWAL.nextSwitchBank_blank
#print axioms Formal.RecoveryWAL.nextSwitchBank_first_only
#print axioms Formal.RecoveryWAL.nextSwitchBank_second_only
#print axioms Formal.RecoveryWAL.nextSwitchBank_newer_first
#print axioms Formal.RecoveryWAL.nextSwitchBank_newer_second
#print axioms Formal.RecoveryWAL.nextSwitchBank_equal_none
#print axioms Formal.RecoveryWAL.nextSwitchBank_valid
#print axioms Formal.RecoveryWAL.readSwitchControl_empty_banks
#print axioms Formal.RecoveryWAL.publishSwitchBank_invalid
#print axioms Formal.RecoveryWAL.publishSwitchBank_bank0_preserves
#print axioms Formal.RecoveryWAL.publishSwitchBank_bank1_preserves
#print axioms Formal.RecoveryWAL.readSwitchBank_take_prefix
#print axioms Formal.RecoveryWAL.publishSwitchBank_other_unchanged
#print axioms Formal.RecoveryWAL.publishSwitchBank_readback
#print axioms Formal.RecoveryWAL.readSwitchBank_some_props
#print axioms Formal.RecoveryWAL.switchOther_le_one
#print axioms Formal.RecoveryWAL.switchOther_ne
#print axioms Formal.RecoveryWAL.compactAndPublish_badActiveSlot
#print axioms Formal.RecoveryWAL.compactAndPublish_torn
#print axioms Formal.RecoveryWAL.compactAndPublish_generationNotIncreasing
#print axioms Formal.RecoveryWAL.compactAndPublish_compactError
#print axioms Formal.RecoveryWAL.switchRescan_tornBytes
#print axioms Formal.RecoveryWAL.compactAndPublish_tailTruncated_rejected
#print axioms Formal.RecoveryWAL.compactAndPublish_tailTruncated_rejected_example
#print axioms Formal.RecoveryWAL.compactAndPublish_empty_publishes
#print axioms Formal.RecoveryWAL.compactAndPublish_zeroGeneration_rejected
#print axioms Formal.RecoveryWAL.compactAndPublish_valid_publishes
#print axioms Formal.RecoveryWAL.publishSwitchBank_two_banks_newest_wins
#print axioms Formal.RecoveryWAL.attachLogModel_fields
#print axioms Formal.RecoveryWAL.attachSlotModel_ok
#print axioms Formal.RecoveryWAL.attachActiveModel_empty_selects_zero
#print axioms Formal.RecoveryWAL.attachActiveModel_valid_selects_active
#print axioms Formal.RecoveryWAL.attachActiveModel_torn_fails
#print axioms Formal.RecoveryWAL.attachActiveModel_matches_attachLogModel
#print axioms Formal.RecoveryWAL.attachActiveModel_no_new_epoch
#print axioms Formal.RecoveryWAL.attachActiveModel_torn_newest_falls_back_previous
#print axioms Formal.RecoveryWAL.compactAndPublish_success_publishes

/-! ### Wave 42 executable anchors -/

def w42ControlView (c : Formal.RecoveryWAL.SwitchControl) : List Nat :=
  [c.active, c.previous, c.generation]

def w42ReadView : Formal.RecoveryWAL.SwitchRead → List Nat
  | .empty => [0]
  | .valid c => 1 :: w42ControlView c
  | .torn => [2]

def w42BankView (ctl : List Nat) (index : Nat) : List Nat :=
  match Formal.RecoveryWAL.switchBankAt ctl index with
  | none => [0]
  | some c => 1 :: w42ControlView c

def w42SwitchErrTag : Formal.RecoveryWAL.SwitchErr → Nat
  | .badHeader => 1
  | .badSequence => 2
  | .corruptTail => 3
  | .compact _ => 4
  | .scan _ => 5
  | .request _ => 6

def w42PublishView (o : Formal.RecoveryWAL.SwitchPublishOut) : List Nat :=
  match o with
  | .ok log ctl =>
      [1, ctl.length, log.capacity, log.table.length, log.recs.length,
        log.st.used, log.st.nextSeq, log.epoch] ++ ctl.take 12 ++
        w42BankView ctl 0 ++ w42BankView ctl 1
  | .err e ctl => [100 + w42SwitchErrTag e, ctl.length]

def w42ErrOutView (o : Formal.RecoveryWAL.SwitchPublishOut)
    (expected : List Nat) : List Nat :=
  match o with
  | .ok _ _ => [0]
  | .err e ctl =>
      [100 + w42SwitchErrTag e,
        (if ctl = expected then 1 else 0)] ++
        w42ReadView (Formal.RecoveryWAL.readSwitchControl ctl)

def w42AttachView
    (o : Except Formal.RecoveryWAL.SwitchErr Formal.RecoveryWAL.RqLog) :
    List Nat :=
  match o with
  | .ok log => [1, log.capacity, log.epoch, log.recs.length,
      log.st.used, log.st.nextSeq]
  | .error e => [100 + w42SwitchErrTag e]

def w42Blank : List Nat :=
  List.replicate Formal.RecoveryWAL.switchBytes 0

def w42C1 : Formal.RecoveryWAL.SwitchControl :=
  { active := 1, previous := 0, generation := 1 }

def w42C2 : Formal.RecoveryWAL.SwitchControl :=
  { active := 0, previous := 1, generation := 2 }

def w42Ctl1 : List Nat :=
  (Formal.RecoveryWAL.publishSwitchBank w42Blank 0 w42C1).getD []

def w42Ctl2 : List Nat :=
  (Formal.RecoveryWAL.publishSwitchBank w42Ctl1 1 w42C2).getD []

def w42NewestTorn : List Nat :=
  w42Ctl1 ++ Formal.RecoveryWAL.switchCorruptBank

def w42BothTorn : List Nat :=
  Formal.RecoveryWAL.switchCorruptBank ++
    Formal.RecoveryWAL.switchCorruptBank

def w42CompactRun : Formal.RecoveryWAL.SwitchPublishOut :=
  Formal.RecoveryWAL.compactAndPublishModel w41Source w41SourceHeader
    (w41Rep 768) w42Blank 1 1

def w42CompactCtl : List Nat :=
  match w42CompactRun with
  | .ok _ ctl => ctl
  | .err _ _ => []

def w42GenFailRun : Formal.RecoveryWAL.SwitchPublishOut :=
  Formal.RecoveryWAL.compactAndPublishModel w41Source w41SourceHeader
    (w41Rep 768) w42CompactCtl 0 1

def w42TornRun : Formal.RecoveryWAL.SwitchPublishOut :=
  Formal.RecoveryWAL.compactAndPublishModel w41Source w41SourceHeader
    (w41Rep 768) w42BothTorn 0 5

def w42Slot0 : Formal.RecoveryWAL.SwitchSlot :=
  { header := { serviceName := 11, instanceEpoch := 7, segmentBytes := 40 }
    st := { bytes := List.replicate 40 0, used := 32, nextSeq := 1 }
    requests := [] }

def w42Slot1 : Formal.RecoveryWAL.SwitchSlot :=
  { header := { serviceName := 12, instanceEpoch := 9, segmentBytes := 40 }
    st := { bytes := List.replicate 40 5, used := 35, nextSeq := 1 }
    requests := [] }

def w42EncodeRejected (c : Formal.RecoveryWAL.SwitchControl) : Nat :=
  if Formal.RecoveryWAL.encodeSwitchBank c = none then 1 else 0

-- blank control: read empty, fallback active 0, next bank 0
#eval (w42ReadView (Formal.RecoveryWAL.readSwitchControl w42Blank),
  (Formal.RecoveryWAL.chooseSwitchActive w42Blank 0).getD 99,
  (Formal.RecoveryWAL.nextSwitchBank w42Blank).getD 99)

-- first publish writes bank0; read/readback selects slot 1 and next bank 1
#eval (w42ReadView (Formal.RecoveryWAL.readSwitchControl w42Ctl1),
  w42BankView w42Ctl1 0, w42BankView w42Ctl1 1,
  (Formal.RecoveryWAL.chooseSwitchActive w42Ctl1 0).getD 99,
  (Formal.RecoveryWAL.nextSwitchBank w42Ctl1).getD 99)

-- second publish writes bank1; newest generation wins and selects slot 0
#eval (w42ReadView (Formal.RecoveryWAL.readSwitchControl w42Ctl2),
  w42BankView w42Ctl2 0, w42BankView w42Ctl2 1,
  (Formal.RecoveryWAL.chooseSwitchActive w42Ctl2 0).getD 99,
  (Formal.RecoveryWAL.nextSwitchBank w42Ctl2).getD 99)

-- torn newest bank falls back to previous committed bank (slot 1)
#eval (w42ReadView (Formal.RecoveryWAL.readSwitchControl w42NewestTorn),
  (Formal.RecoveryWAL.chooseSwitchActive w42NewestTorn 0).getD 99,
  w42BankView w42NewestTorn 0, w42BankView w42NewestTorn 1)

-- both banks corrupt: torn, fail closed (choose none)
#eval (w42ReadView (Formal.RecoveryWAL.readSwitchControl w42BothTorn),
  (Formal.RecoveryWAL.chooseSwitchActive w42BothTorn 0).getD 99)

-- write_bank rejects zero generation, bad active, same slot; accepts valid
#eval [w42EncodeRejected { active := 0, previous := 1, generation := 0 },
  w42EncodeRejected { active := 2, previous := 0, generation := 1 },
  w42EncodeRejected { active := 1, previous := 1, generation := 1 },
  w42EncodeRejected w42C1]

-- compactAndPublish success: control head, both banks and returned log
#eval w42PublishView w42CompactRun

-- generation not increasing: BadSequence tag, control unchanged, still valid
#eval w42ErrOutView w42GenFailRun w42CompactCtl

-- torn control: BadHeader tag, control unchanged, still torn
#eval w42ErrOutView w42TornRun w42BothTorn

-- attachActive: empty selects slot 0; valid selects active slot; torn fails
#eval w42AttachView
  (Formal.RecoveryWAL.attachActiveModel w42Blank w42Slot0 w42Slot1)
#eval w42AttachView
  (Formal.RecoveryWAL.attachActiveModel w42Ctl1 w42Slot0 w42Slot1)
#eval w42AttachView
  (Formal.RecoveryWAL.attachActiveModel w42Ctl2 w42Slot0 w42Slot1)
#eval w42AttachView
  (Formal.RecoveryWAL.attachActiveModel w42BothTorn w42Slot0 w42Slot1)

/-! ### Wave 43 executable anchors -/

#print axioms Formal.RecoveryWAL.scanSegmentModel_headerError
#print axioms Formal.RecoveryWAL.scanSegmentModel_spec
#print axioms Formal.RecoveryWAL.scanSegmentModel_shortBuffer_ok
#print axioms Formal.RecoveryWAL.scanSegmentModel_shortBuffer_err
#print axioms Formal.RecoveryWAL.scanSegmentModel_bounds
#print axioms Formal.RecoveryWAL.scanSegmentModel_short_tail_true
#print axioms Formal.RecoveryWAL.scanSegmentModel_matches_openSegment
#print axioms Formal.RecoveryWAL.openWriterModel_none_headerError
#print axioms Formal.RecoveryWAL.openWriterModel_none_badLength
#print axioms Formal.RecoveryWAL.openWriterModel_none_scanError
#print axioms Formal.RecoveryWAL.openWriterModel_none_seqExhausted
#print axioms Formal.RecoveryWAL.openWriterModel_ok_spec
#print axioms Formal.RecoveryWAL.openWriterModel_ok_matches_openSegmentModel
#print axioms Formal.RecoveryWAL.writerTailTruncated_open_true
#print axioms Formal.RecoveryWAL.writerTailTruncated_open_false
#print axioms Formal.RecoveryWAL.writerUsed_eq
#print axioms Formal.RecoveryWAL.writerCapacity_eq_header
#print axioms Formal.RecoveryWAL.writerNextSeq_eq
#print axioms Formal.RecoveryWAL.writerBytes_tail_true_zeros
#print axioms Formal.RecoveryWAL.writerBytes_tail_false_unchanged
#print axioms Formal.RecoveryWAL.rqMaxSeq_mem_ge
#print axioms Formal.RecoveryWAL.logAcknowledged_zero
#print axioms Formal.RecoveryWAL.logAcknowledge_after_ack
#print axioms Formal.RecoveryWAL.logWatermark_ge_ack
#print axioms Formal.RecoveryWAL.logWatermark_ge_maxSeq
#print axioms Formal.RecoveryWAL.logWatermark_ge_one
#print axioms Formal.RecoveryWAL.logWatermark_no_entries
#print axioms Formal.RecoveryWAL.logWatermark_after_admit
#print axioms Formal.RecoveryWAL.logState_none_iff
#print axioms Formal.RecoveryWAL.logState_some_iff
#print axioms Formal.RecoveryWAL.logState_after_complete
#print axioms Formal.RecoveryWAL.logState_after_unknown
#print axioms Formal.RecoveryWAL.logCompletedEpoch_none_of_absent
#print axioms Formal.RecoveryWAL.logCompletedEpoch_after_complete
#print axioms Formal.RecoveryWAL.logCompletedEpoch_after_unknown
#print axioms Formal.RecoveryWAL.logCompletedEpoch_none_of_unsettled
#print axioms Formal.RecoveryWAL.logUsed_eq
#print axioms Formal.RecoveryWAL.logCapacity_eq
#print axioms Formal.RecoveryWAL.logSegmentBytes_eq
#print axioms Formal.RecoveryWAL.logUsed_after_ack
#print axioms Formal.RecoveryWAL.encodable_payloadLen_lt
#print axioms Formal.RecoveryWAL.payloadValid_of_encodable
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_any
#print axioms Formal.RecoveryWAL.recordTotal_encode_append
#print axioms Formal.RecoveryWAL.encode_take_recordTotal
#print axioms Formal.RecoveryWAL.parseRecordExact_encode_take
#print axioms Formal.RecoveryWAL.decodeScanAux_zero
#print axioms Formal.RecoveryWAL.decodeScanAux_short
#print axioms Formal.RecoveryWAL.decodeScanAux_ok
#print axioms Formal.RecoveryWAL.decodeScanAux_badSequence
#print axioms Formal.RecoveryWAL.decodeScanAux_incomplete
#print axioms Formal.RecoveryWAL.decodeScanAux_checksum_zero
#print axioms Formal.RecoveryWAL.decodeScanAux_checksum_err
#print axioms Formal.RecoveryWAL.decodeScanAux_err
#print axioms Formal.RecoveryWAL.decodeScanAux_encode_cons
#print axioms Formal.RecoveryWAL.decodeScan_encode_zeroTail
#print axioms Formal.RecoveryWAL.decodeScan_encode_shortTail
#print axioms Formal.RecoveryWAL.decodeScan_encode_incompleteTail
#print axioms Formal.RecoveryWAL.decodeScan_encode_checksumZeroTail
#print axioms Formal.RecoveryWAL.decodeScan_encode_checksumBadTail
#print axioms Formal.RecoveryWAL.decodeScanAux_encodeMany_some
#print axioms Formal.RecoveryWAL.decodeScanAux_encodeMany_none
#print axioms Formal.RecoveryWAL.decodeScan_encodeMany_zero
#print axioms Formal.RecoveryWAL.decodeScan_encodeMany_shortTail
#print axioms Formal.RecoveryWAL.decodeScan_encodeMany_incompleteTail
#print axioms Formal.RecoveryWAL.decodeScan_encodeMany_checksumZeroTail
#print axioms Formal.RecoveryWAL.decodeScan_encodeMany_checksumBadTail
#print axioms Formal.RecoveryWAL.decodeScan_encodeMany_fault
#print axioms Formal.RecoveryWAL.decodeScan_encode_badSequence
#print axioms Formal.RecoveryWAL.decodeScan_mid_badMagic
#print axioms Formal.RecoveryWAL.decodeScan_mid_badVersion
#print axioms Formal.RecoveryWAL.decodeScan_mid_badKind
#print axioms Formal.RecoveryWAL.decodeScan_mid_badHeader
#print axioms Formal.RecoveryWAL.decodeScan_mid_tooLarge
#print axioms Formal.RecoveryWAL.decodeSegmentModel_headerError
#print axioms Formal.RecoveryWAL.decodeSegmentModel_spec
#print axioms Formal.RecoveryWAL.decodeSegmentModel_shortBuffer
#print axioms Formal.RecoveryWAL.decodeSegmentModel_encodeMany
#print axioms Formal.RecoveryWAL.decodeSegmentModel_matches_scanSegment_canon
#print axioms Formal.RecoveryWAL.decodeSegmentModel_matches_scanSegment_shortTail
#print axioms Formal.RecoveryWAL.restoreDecoded_eq_restoreModel
#print axioms Formal.RecoveryWAL.map_decodedToRaw_decodedMany
#print axioms Formal.RecoveryWAL.restoreDecoded_decodedMany
#print axioms Formal.RecoveryWAL.openWriterModel_encodeMany_canon
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_spec
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_ok
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_headerError
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_shortBuffer
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_spec
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_headerError
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_shortBuffer
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_ok
#print axioms Formal.RecoveryWAL.createLogModel_decode
#print axioms Formal.RecoveryWAL.wave44LifecycleRecs_val
#print axioms Formal.RecoveryWAL.wave44LifecycleRecs_total
#print axioms Formal.RecoveryWAL.wave44LifecycleRecs_length
#print axioms Formal.RecoveryWAL.wave44LifecycleRecs_last
#print axioms Formal.RecoveryWAL.wave44Lifecycle_bytes_cap
#print axioms Formal.RecoveryWAL.wave44LifecycleRecs_pw
#print axioms Formal.RecoveryWAL.wave44_lifecycle_decode
#print axioms Formal.RecoveryWAL.wave44_lifecycle_restore
#print axioms Formal.RecoveryWAL.wave44_lifecycle_restore_from_bytes
#print axioms Formal.RecoveryWAL.wave44AckRecs_val
#print axioms Formal.RecoveryWAL.wave44AckRecs_total
#print axioms Formal.RecoveryWAL.wave44AckRecs_length
#print axioms Formal.RecoveryWAL.wave44AckRecs_last
#print axioms Formal.RecoveryWAL.wave44Ack_bytes_cap
#print axioms Formal.RecoveryWAL.wave44AckRecs_pw
#print axioms Formal.RecoveryWAL.wave44_ack_decode
#print axioms Formal.RecoveryWAL.wave44_ack_restore
#print axioms Formal.RecoveryWAL.decodeSegmentModel_encodeMany_fault
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_scanError
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_writerError
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_openError
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_epochOverflow
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_full
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_seqExhausted
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_restoreError
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_noPublish
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_scanError
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_writerError
#print axioms Formal.RecoveryWAL.openLogFromBytesModel_canon
#print axioms Formal.RecoveryWAL.attachLogFromBytesModel_canon

def w43Hdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 17, instanceEpoch := 4, segmentBytes := 160 }

def w43Admit : Formal.RecoveryWAL.RecPayload := .admit 9 5 1 0 7

def w43Base : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w43Hdr ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w43Admit)] ++
      List.replicate 72 0)

def w43Suffix : List Nat := w43Base ++ [9, 9, 9, 9]

def w43HdrShort : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 18, instanceEpoch := 5, segmentBytes := 108 }

def w43TornFull : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w43HdrShort ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w43Admit)] ++
      (1 :: List.replicate 19 0))

def w43ShortBuf : List Nat := w43TornFull.take 98

def w43BadHdrSeg : List Nat :=
  (Formal.RecoveryWAL.encodeSegmentHeader w43Hdr).set 0 0 ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w43Admit)] ++
      List.replicate 72 0)

def w43SeqMaxHdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 19, instanceEpoch := 6, segmentBytes := 80 }

def w43SeqMaxSeg : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w43SeqMaxHdr ++
    Formal.RecoveryWAL.encodeRecord Formal.RecoveryWAL.u64Max 0 0
      (.ack 9 7)

def w43ScanView : Formal.RecoveryWAL.ScanSegOut → List Nat
  | .ok h info =>
      [1, h.serviceName, h.instanceEpoch, h.segmentBytes,
        info.records, info.used,
        (match info.lastSeq with | none => 0 | some s => s),
        (if info.tail then 1 else 0)]
  | .err f =>
      [0, (match f with
        | .badMagic => 1
        | .badVersion => 7
        | .badSequence => 2
        | .checksum => 3
        | .visit => 4
        | .badHeader => 5
        | .other => 6)]

def w43WriterView : Option Formal.RecoveryWAL.WalWriterModel → List Nat
  | none => [0]
  | some w =>
      [1, Formal.RecoveryWAL.writerUsed w,
        Formal.RecoveryWAL.writerNextSeq w,
        Formal.RecoveryWAL.writerCapacity w,
        (if Formal.RecoveryWAL.writerTailTruncated w then 1 else 0),
        (Formal.RecoveryWAL.writerBytes w).length,
        (if ((Formal.RecoveryWAL.writerBytes w).drop
              (Formal.RecoveryWAL.writerUsed w)).all (fun b => b == 0)
          then 1 else 0)]

def w43St : Formal.RecoveryWAL.WriterState :=
  { bytes := List.replicate 512 0, used := 32, nextSeq := 2 }

def w43LogEmpty : Formal.RecoveryWAL.RqLog :=
  { capacity := 512, st := w43St, epoch := 3, table := [], acks := [],
    recs := [] }

def w43Id : Formal.RecoveryWAL.ReqId := Formal.RecoveryWAL.mkReqId 9 5

def w43EntryAdmit : Formal.RecoveryWAL.RqEntry :=
  Formal.RecoveryWAL.newAdmitEntry w43Id 1 7

def w43LogPending : Formal.RecoveryWAL.RqLog :=
  { w43LogEmpty with table :=
      [{ w43EntryAdmit with state := .effectPending }] }

def w43LogComplete : Formal.RecoveryWAL.RqLog :=
  { w43LogEmpty with table :=
      [{ w43EntryAdmit with state := .complete 42, resultEpoch := some 4 }] }

def w43LogUnknown : Formal.RecoveryWAL.RqLog :=
  { w43LogEmpty with table :=
      [{ w43EntryAdmit with state := .unknown 7, resultEpoch := some 5 }] }

def w43LogAckOld : Formal.RecoveryWAL.RqLog :=
  { w43LogEmpty with
    table := [{ w43EntryAdmit with state := .complete 42, resultEpoch := some 4 }] }

def w43StateTag : Option Formal.RecoveryWAL.RqState → Nat
  | none => 0
  | some .admitted => 1
  | some .effectPending => 2
  | some (.complete s) => 10 + s
  | some (.unknown s) => 20 + s

def w43EpochTag : Option Nat → Nat
  | none => 0
  | some e => 100 + e

def w43WatermarkPair (log : Formal.RecoveryWAL.RqLog) : List Nat :=
  [Formal.RecoveryWAL.logAcknowledged log 9,
   Formal.RecoveryWAL.logWatermark log 9]

def w43AdmitOutView
    (o : Formal.RecoveryWAL.LiveOut Formal.RecoveryWAL.AdmitOutcome) :
    List Nat :=
  match o with
  | .ok outcome log =>
      [1, (match outcome with | .new => 0 | .existing _ => 1),
        log.table.length, Formal.RecoveryWAL.logWatermark log 9,
        Formal.RecoveryWAL.logUsed log]
  | .err _ log => [0, log.table.length]

def w43UnitView (o : Formal.RecoveryWAL.LiveOut Unit)
    (id : Formal.RecoveryWAL.ReqId) : List Nat :=
  match o with
  | .ok _ log =>
      [1, w43StateTag (Formal.RecoveryWAL.logState log id),
        w43EpochTag (Formal.RecoveryWAL.logCompletedEpoch log id),
        Formal.RecoveryWAL.logUsed log]
  | .err _ log => [0, log.table.length]

def w43AckOutView (o : Formal.RecoveryWAL.LiveOut Nat) : List Nat :=
  match o with
  | .ok removed log =>
      [1, removed, Formal.RecoveryWAL.logAcknowledged log 9,
        Formal.RecoveryWAL.logWatermark log 9, log.table.length,
        log.acks.length, Formal.RecoveryWAL.logUsed log,
        Formal.RecoveryWAL.logCapacity log,
        (Formal.RecoveryWAL.logSegmentBytes log).length]
  | .err _ log => [0, log.table.length, log.acks.length]

-- scan_segment: normal, suffix ignored, short buffer, bad header, torn tail
#eval w43ScanView (Formal.RecoveryWAL.scanSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43Base)
#eval w43ScanView (Formal.RecoveryWAL.scanSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43Suffix)
#eval w43ScanView (Formal.RecoveryWAL.scanSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43ShortBuf)
#eval w43ScanView (Formal.RecoveryWAL.scanSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43BadHdrSeg)
#eval w43ScanView (Formal.RecoveryWAL.scanSegmentModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43TornFull)

-- WalWriter::open: tail=false (plain/suffix), tail=true zeroing, rejects
#eval w43WriterView (Formal.RecoveryWAL.openWriterModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43Base)
#eval w43WriterView (Formal.RecoveryWAL.openWriterModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43Suffix)
#eval w43WriterView (Formal.RecoveryWAL.openWriterModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43TornFull)
#eval w43WriterView (Formal.RecoveryWAL.openWriterModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43ShortBuf)
#eval w43WriterView (Formal.RecoveryWAL.openWriterModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43BadHdrSeg)
#eval w43WriterView (Formal.RecoveryWAL.openWriterModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w43SeqMaxSeg)

-- RequestLog accessors: empty watermark, admit, acknowledge, old row removed
#eval w43WatermarkPair w43LogEmpty
#eval w43AdmitOutView
  (Formal.RecoveryWAL.logAdmit w43LogEmpty w43Id 1 0 7)
#eval w43AckOutView
  (Formal.RecoveryWAL.logAcknowledge w43LogAckOld 9 6)
#eval (match Formal.RecoveryWAL.logAcknowledge w43LogAckOld 9 6 with
  | .ok removed log => [removed, log.table.length]
  | .err _ _ => [99])

-- state/completedEpoch representatives and writer-backed accessors
#eval w43StateTag (Formal.RecoveryWAL.logState w43LogEmpty w43Id)
#eval w43EpochTag (Formal.RecoveryWAL.logCompletedEpoch w43LogEmpty w43Id)
#eval w43StateTag (Formal.RecoveryWAL.logState
  { w43LogEmpty with table := [w43EntryAdmit] } w43Id)
#eval w43StateTag (Formal.RecoveryWAL.logState w43LogPending w43Id)
#eval w43StateTag (Formal.RecoveryWAL.logState w43LogComplete w43Id)
#eval w43EpochTag (Formal.RecoveryWAL.logCompletedEpoch w43LogComplete w43Id)
#eval w43StateTag (Formal.RecoveryWAL.logState w43LogUnknown w43Id)
#eval w43EpochTag (Formal.RecoveryWAL.logCompletedEpoch w43LogUnknown w43Id)
#eval w43UnitView (Formal.RecoveryWAL.logComplete
  { w43LogEmpty with table := [w43EntryAdmit] } w43Id 42 [3]) w43Id
#eval w43UnitView (Formal.RecoveryWAL.logUnknown w43LogPending w43Id 7) w43Id
#eval [Formal.RecoveryWAL.logUsed w43LogEmpty,
  Formal.RecoveryWAL.logCapacity w43LogEmpty,
  (Formal.RecoveryWAL.logSegmentBytes w43LogEmpty).length]

/-! ### Wave 44 executable anchors -/

def w44FaultTag : Formal.RecoveryWAL.FullFault → Nat
  | .badSequence => 9
  | .decode f =>
      match f with
      | .incomplete => 1
      | .badMagic => 2
      | .badVersion => 3
      | .badKind => 4
      | .badHeader => 5
      | .tooLarge => 6
      | .checksum => 7

def w44HeaderFaultTag : Formal.RecoveryWAL.Fault → Nat
  | .badMagic => 1
  | .badVersion => 2
  | .badSequence => 3
  | .checksum => 4
  | .visit => 5
  | .badHeader => 6
  | .other => 7

def w44RecView (r : Formal.RecoveryWAL.DecodedRecord) : List Nat :=
  [r.seq, r.epoch, r.flags,
    Formal.RecoveryWAL.kindByte r.payload,
    Formal.RecoveryWAL.payloadLen r.payload,
    Formal.RecoveryWAL.clientCookie r.payload]

def w44ScanView : Formal.RecoveryWAL.DecodeScanOut → List Nat
  | .ok recs info =>
      [1, recs.length, info.records, info.used,
        (match info.lastSeq with | none => 0 | some s => s),
        (if info.tail then 1 else 0)] ++
        (recs.flatMap w44RecView)
  | .err f => [0, w44FaultTag f]

def w44SegView : Formal.RecoveryWAL.DecodeSegOut → List Nat
  | .ok h recs info =>
      [1, h.serviceName, h.instanceEpoch, h.segmentBytes,
        recs.length, info.records, info.used,
        (match info.lastSeq with | none => 0 | some s => s),
        (if info.tail then 1 else 0)] ++
        (recs.flatMap w44RecView)
  | .err f => [0, w44HeaderFaultTag f]
  | .errDecode f => [2, w44FaultTag f]

def w44RqErrTag : Formal.RecoveryWAL.RqErr → Nat
  | .conflict => 1
  | .tableFull => 2
  | .badState => 3
  | .corrupt => 4
  | .retired => 5

def w44LogErrTag : Formal.RecoveryWAL.LogErr → Nat
  | .request e => 10 + w44RqErrTag e
  | .wal e =>
      match e with
      | .tooLarge => 1
      | .full => 2
      | .badHeader => 3

def w44EntryView (e : Formal.RecoveryWAL.RqEntry) : List Nat :=
  [e.id.cookie, e.id.seq, e.op, e.argHash,
    (match e.effectHash with | none => 0 | some x => x),
    (match e.resultEpoch with | none => 0 | some x => x),
    (match e.state with
      | .admitted => 1
      | .effectPending => 2
      | .complete s => 100 + s
      | .unknown s => 200 + s)]

def w44RestoreView :
    Except Formal.RecoveryWAL.RqErr
      (Formal.RecoveryWAL.RqTable × Formal.RecoveryWAL.AckList × Nat) →
      List Nat
  | .ok (t, acks, prev) =>
      [1, prev, t.length, acks.length] ++
        (t.flatMap w44EntryView) ++
        (acks.flatMap fun p => [p.1, p.2])
  | .error e => [0, w44RqErrTag e]

def w44SegRestoreView (bs : List Nat) (headerEpoch : Nat) : List Nat :=
  match Formal.RecoveryWAL.decodeSegmentModel
      Formal.RecoveryWAL.segmentHeaderCrcOk bs with
  | .ok _ recs info =>
      [1, recs.length, info.records, info.used,
        (match info.lastSeq with | none => 0 | some s => s),
        (if info.tail then 1 else 0)] ++
        (recs.flatMap w44RecView) ++
        w44RestoreView (Formal.RecoveryWAL.restoreDecoded headerEpoch recs) ++
        w44RestoreView
          (Formal.RecoveryWAL.restoreModel headerEpoch
            (recs.map Formal.RecoveryWAL.decodedToRaw))
  | .err f => [0, w44HeaderFaultTag f]
  | .errDecode f => [2, w44FaultTag f]

def w44HeaderEpochFromBytes (bs : List Nat) : Nat :=
  match Formal.RecoveryWAL.parseHeader
      Formal.RecoveryWAL.segmentHeaderCrcOk bs with
  | .ok h => h.instanceEpoch
  | .err _ => 999999

def w44LogView : Formal.RecoveryWAL.LogBytesOut → List Nat
  | .ok log =>
      [1, log.capacity, log.epoch,
        w44HeaderEpochFromBytes log.st.bytes,
        log.table.length, log.acks.length, log.recs.length,
        log.st.used, log.st.nextSeq, log.st.bytes.length,
        (if (log.st.bytes.drop log.st.used).all (fun b => b == 0)
          then 1 else 0)]
  | .err e => [0, w44LogErrTag e]

def w44HdrS : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 44, instanceEpoch := 9, segmentBytes := 160 }

def w44SegSingle (p : Formal.RecoveryWAL.RecPayload) : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w44HdrS ++
    (Formal.RecoveryWAL.encodeMany 9 0 [(1, p)] ++
      List.replicate
        (160 - 32 - (40 + Formal.RecoveryWAL.payloadLen p)) 0)

def w44SinglePayloads : List Formal.RecoveryWAL.RecPayload :=
  [.instance 3 4,
   .admit 21 7 2 0 99,
   .effect 21 7 5 [1, 2],
   .result 21 7 0 6 [3],
   .ack 21 8]

def w44AdmitP : Formal.RecoveryWAL.RecPayload := .admit 9 5 1 0 7

def w44ShortTailHdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 55, instanceEpoch := 4, segmentBytes := 98 }

def w44ShortTail : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w44ShortTailHdr ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w44AdmitP)] ++
      (1 :: List.replicate 9 0))

def w44TornPrefix : List Nat :=
  (Formal.RecoveryWAL.encodeRecord 2 2 0 (.effect 9 1 13 [1, 2])).take 45

def w44IncTailHdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 56, instanceEpoch := 4, segmentBytes := 133 }

def w44IncompleteTail : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w44IncTailHdr ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w44AdmitP)] ++ w44TornPrefix)

def w44CorruptAdmit : List Nat :=
  (Formal.RecoveryWAL.encodeRecord 2 2 0 (.admit 9 5 1 0 7)).set 55 1

def w44ChecksumZeroHdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 57, instanceEpoch := 4, segmentBytes := 152 }

def w44ChecksumZeroTail : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w44ChecksumZeroHdr ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w44AdmitP)] ++
      (w44CorruptAdmit ++ List.replicate 8 0))

def w44ChecksumBadHdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 58, instanceEpoch := 4, segmentBytes := 148 }

def w44ChecksumBadTail : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w44ChecksumBadHdr ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w44AdmitP)] ++
      (w44CorruptAdmit ++ [7, 7, 7, 7]))

def w44BadMagicMidHdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 59, instanceEpoch := 4, segmentBytes := 128 }

def w44BadMagicMid : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader w44BadMagicMidHdr ++
    (Formal.RecoveryWAL.encodeMany 2 0 [(1, w44AdmitP)] ++
      List.replicate 40 1)

def w44ShortBuf : List Nat :=
  Formal.RecoveryWAL.wave44LifecycleBytes.take 64

def w44BadHdrBytes : List Nat :=
  Formal.RecoveryWAL.wave44LifecycleBytes.set 0 0

def w44CreateHdr : Formal.RecoveryWAL.SegmentHeader :=
  { serviceName := 31, instanceEpoch := 0, segmentBytes := 256 }

def w44CreateBytes : List Nat :=
  match Formal.RecoveryWAL.createLogModel (List.replicate 256 0) w44CreateHdr 5 with
  | .ok log => log.st.bytes
  | .error _ => []

def w44TornPrefix2 : List Nat :=
  (Formal.RecoveryWAL.encodeRecord 5 5 0 (.admit 9 1 7 0 11)).take 45

def w44TornCreateBytes : List Nat :=
  Formal.RecoveryWAL.encodeSegmentHeader
      { serviceName := 31, instanceEpoch := 5, segmentBytes := 256 } ++
    (Formal.RecoveryWAL.encodeRecord 1 5 0 (.instance 0 1) ++
      (w44TornPrefix2 ++ List.replicate (256 - 32 - 52 - 45) 0))

-- single record of each kind: decodeSegmentModel and decodeScan
#eval w44SinglePayloads.map fun p =>
  w44SegView (Formal.RecoveryWAL.decodeSegmentModel
    Formal.RecoveryWAL.segmentHeaderCrcOk (w44SegSingle p))
#eval w44SinglePayloads.map fun p =>
  w44ScanView (Formal.RecoveryWAL.decodeScan
    (Formal.RecoveryWAL.encodeRecord 1 9 0 p ++ List.replicate 8 0))

-- canonical multi-record segments plus restoreDecoded/restoreModel
#eval w44SegRestoreView Formal.RecoveryWAL.wave44LifecycleBytes 1
#eval w44SegRestoreView Formal.RecoveryWAL.wave44AckBytes 1

-- tails: short, incomplete, checksum+zero, checksum+nonzero, badMagic
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44ShortTail)
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44IncompleteTail)
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44ChecksumZeroTail)
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44ChecksumBadTail)
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44BadMagicMid)

-- short buffer and bad segment header
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44ShortBuf)
#eval w44LogView (Formal.RecoveryWAL.openLogFromBytesModel w44ShortBuf 0)
#eval w44LogView (Formal.RecoveryWAL.attachLogFromBytesModel w44ShortBuf)
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44BadHdrBytes)
#eval w44LogView (Formal.RecoveryWAL.openLogFromBytesModel w44BadHdrBytes 0)
#eval w44LogView (Formal.RecoveryWAL.attachLogFromBytesModel w44BadHdrBytes)

-- create bytes: open publishes next epoch, attach keeps epoch and appends nothing
#eval w44LogView (Formal.RecoveryWAL.openLogFromBytesModel w44CreateBytes 0)
#eval w44LogView (Formal.RecoveryWAL.attachLogFromBytesModel w44CreateBytes)

-- torn tail: decode tail=true, writer zeroes and flags, open recovers + publishes
#eval w44SegView (Formal.RecoveryWAL.decodeSegmentModel
  Formal.RecoveryWAL.segmentHeaderCrcOk w44TornCreateBytes)
#eval w43WriterView (Formal.RecoveryWAL.openWriterModel
  Formal.RecoveryWAL.recordCrcOk Formal.RecoveryWAL.segmentHeaderCrcOk
  w44TornCreateBytes)
#eval w44LogView (Formal.RecoveryWAL.openLogFromBytesModel w44TornCreateBytes 0)
#eval w44LogView (Formal.RecoveryWAL.attachLogFromBytesModel w44TornCreateBytes)


/-! #### Wave 45 axiom audit -/

#print axioms Formal.RecoveryWAL.restoreBytesAux_tail_stop
#print axioms Formal.RecoveryWAL.restoreBytesAux_parse_err
#print axioms Formal.RecoveryWAL.restoreBytesAux_badSequence
#print axioms Formal.RecoveryWAL.restoreBytesAux_ok
#print axioms Formal.RecoveryWAL.precedesAll_head_false
#print axioms Formal.RecoveryWAL.restoreBytesAux_encodeMany
#print axioms Formal.RecoveryWAL.restoreBytesModel_encodeMany_tailStop
#print axioms Formal.RecoveryWAL.restoreBytesModel_encodeMany_scanErr
#print axioms Formal.RecoveryWAL.restoreBytesModel_encode_badSequence
#print axioms Formal.RecoveryWAL.restoreBytesModel_visitor_error_preempts_later_scan_error
#print axioms Formal.RecoveryWAL.restoreBytesModel_dupConflict_preempts_tail
#print axioms Formal.RecoveryWAL.restoreBytesModel_ackRegression_preempts_tail
#print axioms Formal.RecoveryWAL.wave45AdmitRun_ge
#print axioms Formal.RecoveryWAL.wave45AdmitRun_pw
#print axioms Formal.RecoveryWAL.wave45AdmitRun_val
#print axioms Formal.RecoveryWAL.restoreBytesModel_tableFull_preempts_tail
#print axioms Formal.RecoveryWAL.restoreBytesModel_ackTableFull_preempts_tail
#print axioms Formal.RecoveryWAL.restoreBytesModel_effectMissing_preempts_tail
#print axioms Formal.RecoveryWAL.restoreStep_ack_zero_cookie
#print axioms Formal.RecoveryWAL.restoreStep_ack_zero_seq
#print axioms Formal.RecoveryWAL.restoreStep_ack_regress
#print axioms Formal.RecoveryWAL.restoreBytesModel_shortTail_retires_complete
#print axioms Formal.RecoveryWAL.restoreBytesModel_shortTail_unsettled_corrupt
#print axioms Formal.RecoveryWAL.restoreBytesModel_attach_agrees
#print axioms Formal.RecoveryWAL.queryBytesScanAux_ok
#print axioms Formal.RecoveryWAL.queryBytesScanAux_tail_stop
#print axioms Formal.RecoveryWAL.queryBytesScanAux_badSequence
#print axioms Formal.RecoveryWAL.queryBytesScanAux_err
#print axioms Formal.RecoveryWAL.queryBytesScanAux_encodeMany
#print axioms Formal.RecoveryWAL.scanMatchList_eq_lastCompleteResult_or
#print axioms Formal.RecoveryWAL.lastCompleteResultBytes_encodeMany_tailStop
#print axioms Formal.RecoveryWAL.lastCompleteResultBytes_encodeMany_err
#print axioms Formal.RecoveryWAL.queryLog_eq_queryBytesModel_canon
#print axioms Formal.RecoveryWAL.lastCompleteResultBytes_selects_last_ignoring_unknown
#print axioms Formal.RecoveryWAL.queryBytesModel_complete_missing_corrupt

/-! ### Wave 45 executable anchors -/

def w45RestoreView :
    Except Formal.RecoveryWAL.RestoreByteFault
      (Formal.RecoveryWAL.RqTable × Formal.RecoveryWAL.AckList × Nat) →
      List Nat
  | .ok (t, acks, prev) =>
      [1, prev, t.length, acks.length] ++
        (t.flatMap w44EntryView) ++
        (acks.flatMap fun p => [p.1, p.2])
  | .error (.request e) => [0, 10 + w44RqErrTag e]
  | .error (.scan f) => [0, 100 + w44FaultTag f]

def w45QueryView : Formal.RecoveryWAL.QueryLiveOut → List Nat
  | .ok q =>
      match q with
      | .complete s d => [1, s, d.length] ++ d
      | .inProgress => [2]
      | .unknown none => [3]
      | .unknown (some s) => [4, s]
      | .notFound => [5]
  | .corrupt => [0]

def w45BadMagicRecord : List Nat := List.replicate 40 1

def w45CorruptAdmit : List Nat :=
  (Formal.RecoveryWAL.encodeRecord 3 2 0 (.admit 9 5 1 0 7)).set 55 1

def w45BadChecksumTail : List Nat := w45CorruptAdmit ++ [7, 7, 7, 7]

def w45ShortJunk : List Nat := 1 :: List.replicate 9 0

def w45TornJunk : List Nat :=
  (Formal.RecoveryWAL.encodeRecord 4 2 0 (.effect 9 1 13 [1, 2])).take 45

def w45ChecksumZeroJunk : List Nat := w45CorruptAdmit ++ List.replicate 8 0

def w45MixedRecs : List (Nat × Formal.RecoveryWAL.RecPayload) :=
  [(1, .instance 0 1),
   (2, .admit 9 1 7 0 11),
   (3, .effect 9 1 13 [1]),
   (4, .result 9 1 0 17 [3]),
   (5, .ack 9 2)]

def w45RetireRecs : List (Nat × Formal.RecoveryWAL.RecPayload) :=
  [(1, .admit 9 1 7 0 11),
   (2, .result 9 1 0 17 [3]),
   (3, .ack 9 2)]

def w45QueryRecs : List (Nat × Formal.RecoveryWAL.RecPayload) :=
  [(1, .admit 9 1 7 0 11),
   (2, .result 9 1 0 17 [3]),
   (3, .result 9 1 0 19 [4])]

def w45QueryBytes : List Nat :=
  Formal.RecoveryWAL.encodeMany 2 0 w45QueryRecs ++ List.replicate 8 0

def w45QueryUnknownBytes : List Nat :=
  Formal.RecoveryWAL.encodeMany 2 1
    [(1, .result 9 1 0 17 [3])] ++ List.replicate 8 0

def w45QueryShortTailBytes : List Nat :=
  Formal.RecoveryWAL.encodeMany 2 0
    [(1, .admit 9 1 7 0 11), (2, .result 9 1 0 17 [3])] ++ w45ShortJunk

def w45QueryMissingBytes : List Nat :=
  Formal.RecoveryWAL.encodeMany 2 0
    [(1, .admit 9 1 7 0 11)] ++ List.replicate 8 0

def w45QueryTable : Formal.RecoveryWAL.RqTable :=
  [{ id := Formal.RecoveryWAL.mkReqId 9 1, op := 7, argHash := 11,
     effectHash := none, resultEpoch := some 2, state := .complete 0 }]

def w45QueryId : Formal.RecoveryWAL.ReqId :=
  Formal.RecoveryWAL.mkReqId 9 1

def w45AnchorLog : Formal.RecoveryWAL.RqLog :=
  { capacity := 256,
    st := { bytes := w45QueryBytes, used := 0, nextSeq := 4 },
    epoch := 2,
    table := w45QueryTable,
    acks := [],
    recs := w45QueryRecs.map fun q =>
      (⟨2, 0, q.2⟩ : Formal.RecoveryWAL.RawRec) }

-- single-pass restore: mixed instance/admit/effect/result/ack retires the table
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 7
  (Formal.RecoveryWAL.encodeMany 2 0 w45MixedRecs ++ List.replicate 8 0))

-- error priority: earlier visitor errors preempt later bad bytes
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0 Formal.RecoveryWAL.w45DupRecs ++ w45BadMagicRecord))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0 Formal.RecoveryWAL.w45DupRecs ++ w45BadChecksumTail))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeRecord 1 2 0 (.ack 0 5) ++ w45BadMagicRecord))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0 Formal.RecoveryWAL.w45AckRegRecs ++ w45BadMagicRecord))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0
    (Formal.RecoveryWAL.w45AdmitRun 17 1) ++ w45BadMagicRecord))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0
    (Formal.RecoveryWAL.w45AckRun 17 1) ++ w45BadMagicRecord))

-- tail truncation stops and still applies the ack-watermark retirement
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0 w45RetireRecs ++ w45ShortJunk))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0 w45RetireRecs ++ w45TornJunk))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0 w45RetireRecs ++ w45ChecksumZeroJunk))

-- non-zero checksum tail and interior bad record are scan errors
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0 w45RetireRecs ++ w45BadChecksumTail))
#eval w45RestoreView (Formal.RecoveryWAL.restoreBytesModel 1
  (Formal.RecoveryWAL.encodeMany 2 0
    [(1, Formal.RecoveryWAL.RecPayload.admit 9 1 7 0 11)] ++ w45BadMagicRecord))

-- byte-level query: last Complete match, FLAG_UNKNOWN ignored, missing corrupt,
-- short tail still finds the scanned match, and agreement with queryLog
#eval w45QueryView (Formal.RecoveryWAL.queryBytesModel w45QueryTable
  w45QueryBytes w45QueryId)
#eval w45QueryView (Formal.RecoveryWAL.queryBytesModel w45QueryTable
  w45QueryUnknownBytes w45QueryId)
#eval w45QueryView (Formal.RecoveryWAL.queryBytesModel w45QueryTable
  w45QueryMissingBytes w45QueryId)
#eval w45QueryView (Formal.RecoveryWAL.queryBytesModel w45QueryTable
  w45QueryShortTailBytes w45QueryId)
#eval [w45QueryView (Formal.RecoveryWAL.queryLog w45AnchorLog w45QueryId),
  w45QueryView (Formal.RecoveryWAL.queryBytesModel w45QueryTable
    w45QueryBytes w45QueryId)]
