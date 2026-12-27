import Formal.Incarnation

-- Audit every general incarnation/reclamation theorem.
#print axioms Formal.Incarnation.alloc_check
#print axioms Formal.Incarnation.alloc_slot_generation
#print axioms Formal.Incarnation.freed_handle_rejected
#print axioms Formal.Incarnation.free_other_slot_preserved
#print axioms Formal.Incarnation.free_idempotent
#print axioms Formal.Incarnation.freeSlot_at_live
#print axioms Formal.Incarnation.free_then_alloc_no_revival
#print axioms Formal.Incarnation.container_release_keeps_token
#print axioms Formal.Incarnation.spawn_valid
#print axioms Formal.Incarnation.reused_task_id_rejects_old_cookie
#print axioms Formal.Incarnation.valid_unique_generation
#print axioms Formal.Incarnation.register_rejects_new_cookie_while_old_present
#print axioms Formal.Incarnation.register_after_death_retires_old_cookie
#print axioms Formal.Incarnation.select_client_requires_cookie

-- Executable anchors: slot 1 generation 1 alloc/free/reuse; old handle rejected.
def t0 : Formal.Incarnation.Table := Formal.Incarnation.emptyTable
def a0 := Formal.Incarnation.alloc t0 1 7
#eval Formal.Incarnation.check a0.1 a0.2 7
#eval Formal.Incarnation.check a0.1 a0.2 8
def t1 := Formal.Incarnation.freeSlot a0.1 a0.2
#eval Formal.Incarnation.check t1 a0.2 7
#eval (Formal.Incarnation.alloc t1 1 9).2.gen
def a2 := Formal.Incarnation.alloc t1 1 9
#eval Formal.Incarnation.check a2.1 a0.2 9
#eval Formal.Incarnation.check a2.1 a2.2 9
-- Task cookie reuse: id 4 generation 2 then 3.
def ts1 := (Formal.Incarnation.spawn Formal.Incarnation.emptyTasks 4 2).1
#eval Formal.Incarnation.valid ts1 { gen := 2, id := 4 }
#eval Formal.Incarnation.valid (Formal.Incarnation.spawn ts1 4 3).1 { gen := 2, id := 4 }
#eval Formal.Incarnation.valid (Formal.Incarnation.spawn ts1 4 3).1 { gen := 3, id := 4 }
-- Session client retirement: old cookie occupies id 2; new cookie rejected until cleared.
def oldClient : Formal.Incarnation.Client :=
  { cookie := { gen := 2, id := 2 }, owner := 1 }
def cs0 : Formal.Incarnation.Clients := fun i =>
  if i = 2 then some oldClient else none
#eval (Formal.Incarnation.register cs0 { gen := 3, id := 2 } 1).isSome
def afterDeath :=
  (Formal.Incarnation.register (Formal.Incarnation.clearClient cs0 2)
    { gen := 3, id := 2 } 1).getD (fun _ => none)
#eval (Formal.Incarnation.selectClient afterDeath { gen := 3, id := 2 }).isSome
#eval (Formal.Incarnation.selectClient afterDeath { gen := 2, id := 2 }).isSome
