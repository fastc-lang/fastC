(*
  The translation of VIR statements to Pancake, and its correctness
  (#234, M2b).

  compile_stmt and compile_block transcribe what
  crates/fastc/src/pancake/mod.rs (FnEmit::stmt, FnEmit::lp, FnEmit::ret)
  emits for a function without contracts: assignment and evaluation of an
  expression (through compile_exp, vir_to_pan_expTheory), if, return,
  while in VIR's loop form (condition, body, step; with no @invariant and
  without the flag the backend adds when a body that continues has a
  step), break, continue, assumptions (facts: nothing is emitted) and
  operation checks (the operation checks itself). Every other statement
  (calls, @assert, ghost code, bounds checks) is NONE: not covered yet.

  compile_stmt_correct is a forward simulation from VIR's big-step
  semantics (virSemanticsTheory.exec) to Pancake's (panSem.evaluate):
  a VIR run of a statement, block or loop to an outcome other than a false
  assumption is matched, with enough clock, by the compiled code ending
  with the corresponding result (res_rel): a normal end, a break, a
  continue, a return of the value's word, or the call of the fc_trap FFI
  when VIR traps. compile_block_correct, compile_block_trap and
  compile_block_return state it for a block.

  What is assumed of the Pancake state (and is the function prologue's
  job, not proven here): its locals hold the VIR environment's values
  (locals_rel) and declare every temporary the translation uses
  (temps_ok), the names of variables and temporaries are apart
  (names_ok), and fc_trap does not return (trap_stops; its C stub exits).
  The program is well-typed in a type environment G that the VIR
  environment matches (stmt_ok, wt_env).
*)
Theory vir_to_pan_stmt
Ancestors
  virInts virSyntax virSemantics virTypeSafety vir_to_pan vir_to_pan_exp
  panLang panSem panProps finite_map words integer_word asm integer ffi
Libs
  wordsLib intLib

(* A break or a continue of the enclosing loop: at the top of a block or
   in an if's branches, not in a nested loop (pancake/mod.rs, continues). *)
Definition jumps_def:
  (brk_stmt SBreak = T) /\
  (brk_stmt (SIf c a b) = (breaks a \/ breaks b)) /\
  (brk_stmt _ = F) /\
  (breaks [] = F) /\
  (breaks (s :: ss) = (brk_stmt s \/ breaks ss))
End

Definition conts_def:
  (cont_stmt SContinue = T) /\
  (cont_stmt (SIf c a b) = (conts a \/ conts b)) /\
  (cont_stmt _ = F) /\
  (conts [] = F) /\
  (conts (s :: ss) = (cont_stmt s \/ conts ss))
End

(* A loop whose body continues and whose step is not empty: the backend
   wraps its body in an inner loop and a flag (pancake/mod.rs,
   LoopMode::Wrapped). Not covered yet. *)
Definition needs_flag_def:
  needs_flag body step <=> step <> [] /\ conts body
End

(* The loop as the backend emits it (pancake/mod.rs, lp), when its body
   needs no flag (no continue, or no step): at the head, the condition's
   statements, then an exit when it is false; the body; the step. *)
Definition loop_body_def:
  loop_body pc p cb cs =
    Seq pc (Seq (If (Cmp Equal p (Const 0)) Break Skip) (Seq cb cs))
End

Definition compile_stmt_def:
  (compile_stmt tmp nu n (SAssign x e) =
     case compile_exp tmp nu n e of
       SOME (pe, p, n1) => SOME (Seq pe (Assign Local (nu x) p), n1)
     | NONE => NONE) /\
  (compile_stmt tmp nu n (SEval e) =
     case compile_exp tmp nu n e of
       SOME (pe, p, n1) => SOME (pe, n1)
     | NONE => NONE) /\
  (compile_stmt tmp nu n (SIf c ss1 ss2) =
     case compile_exp tmp nu n c of
       SOME (pc, p, n1) =>
         (case compile_block tmp nu n1 ss1 of
            SOME (c1, n2) =>
              (case compile_block tmp nu n2 ss2 of
                 SOME (c2, n3) => SOME (Seq pc (If p c1 c2), n3)
               | NONE => NONE)
          | NONE => NONE)
     | NONE => NONE) /\
  (compile_stmt tmp nu n (SReturn NONE) = SOME (Return (Const 0), n)) /\
  (compile_stmt tmp nu n (SReturn (SOME e)) =
     case compile_exp tmp nu n e of
       SOME (pe, p, n1) =>
         (case atomize tmp n1 p of
            (pa, x, n2) => SOME (Seq pe (Seq pa (Return x)), n2))
     | NONE => NONE) /\
  (compile_stmt tmp nu n (SAssume e) = SOME (Skip, n)) /\
  (compile_stmt tmp nu n (SCheck k COp) = SOME (Skip, n)) /\
  (compile_stmt tmp nu n SBreak = SOME (Break, n)) /\
  (compile_stmt tmp nu n SContinue = SOME (Continue, n)) /\
  (compile_stmt tmp nu n (SLoop invs hv c body step) =
     if invs <> [] \/ breaks step \/ conts step \/ needs_flag body step
     then NONE else
     case compile_exp tmp nu n c of
       SOME (pc, p, n1) =>
         (case compile_block tmp nu n1 body of
            SOME (cb, n2) =>
              (case compile_block tmp nu n2 step of
                 SOME (cs, n3) => SOME (While (Const 1) (loop_body pc p cb cs), n3)
               | NONE => NONE)
          | NONE => NONE)
     | NONE => NONE) /\
  (compile_stmt tmp nu n _ = NONE) /\
  (compile_block tmp nu n [] = SOME (Skip, n)) /\
  (compile_block tmp nu n (s :: ss) =
     case compile_stmt tmp nu n s of
       SOME (c, n1) =>
         (case compile_block tmp nu n1 ss of
            SOME (cs, n2) => SOME (Seq c cs, n2)
          | NONE => NONE)
     | NONE => NONE)
End

(* Every expression of a statement is well-typed (in the function's
   variable types G) with VIR's integer types, and an assignment's value
   has its variable's type. *)
Definition stmt_ok_def:
  (stmt_ok G (SAssign x e) <=> ?ty. G x = SOME ty /\ wt_expr 64 G e ty /\ ints_ok e) /\
  (stmt_ok G (SEval e) <=> ?ty. wt_expr 64 G e ty /\ ints_ok e) /\
  (stmt_ok G (SIf c a b) <=>
     wt_expr 64 G c TBool /\ ints_ok c /\ block_ok G a /\ block_ok G b) /\
  (stmt_ok G (SReturn (SOME e)) <=> ?ty. wt_expr 64 G e ty /\ ints_ok e) /\
  (stmt_ok G (SLoop invs hv c body step) <=>
     wt_expr 64 G c TBool /\ ints_ok c /\ block_ok G body /\ block_ok G step) /\
  (stmt_ok G _ <=> T) /\
  (block_ok G [] <=> T) /\
  (block_ok G (s :: ss) <=> stmt_ok G s /\ block_ok G ss)
End

(* How a VIR outcome shows in Pancake: a normal end, a break, a continue,
   a return of the value's word (0 for none), or the trap's FFI call. *)
Definition res_rel_def:
  (res_rel ONormal (r : 64 panSem$result option) <=> r = NONE) /\
  (res_rel OBreak r <=> r = SOME panSem$Break) /\
  (res_rel OContinue r <=> r = SOME panSem$Continue) /\
  (res_rel (OReturn NONE) r <=> r = SOME (panSem$Return (Val 0w))) /\
  (res_rel (OReturn (SOME v)) r <=> r = SOME (panSem$Return (Val (enc v)))) /\
  (res_rel (OHalt HTrap) r <=> trapped r) /\
  (res_rel (OHalt HContract) r <=> F) /\
  (res_rel (OHalt HAssume) r <=> F)
End
Definition loops_ok_def:
  (loops_ok_stmt (SIf c a b) = (loops_ok a /\ loops_ok b)) /\
  (loops_ok_stmt (SLoop invs hv c body step) =
     (~breaks step /\ ~conts step /\ loops_ok body /\ loops_ok step)) /\
  (loops_ok_stmt _ = T) /\
  (loops_ok [] = T) /\
  (loops_ok (s :: ss) = (loops_ok_stmt s /\ loops_ok ss))
End

Theorem compile_stmt_mono:
  (!tmp nu n st c n'. compile_stmt tmp nu n st = SOME (c, n') ==> n <= n' /\ loops_ok_stmt st) /\
  (!tmp nu n ss c n'. compile_block tmp nu n ss = SOME (c, n') ==> n <= n' /\ loops_ok ss)
Proof
  ho_match_mp_tac compile_stmt_ind >> rpt conj_tac >> rpt gen_tac >> strip_tac >>
  rpt gen_tac >> strip_tac >> pop_assum mp_tac >> simp[Once compile_stmt_def] >>
  rpt (BasicProvers.TOP_CASE_TAC >> gvs[]) >> rw[] >> gvs[loops_ok_def] >>
  imp_res_tac compile_exp_mono >> imp_res_tac atomize_mono >> res_tac >> simp[]
QED

Theorem exec_jumps:
  (!f s st s' out. exec_stmt w P f s st s' out ==>
     loops_ok_stmt st ==>
     (out = OBreak ==> brk_stmt st) /\ (out = OContinue ==> cont_stmt st)) /\
  (!f s ss s' out. exec_block w P f s ss s' out ==>
     loops_ok ss ==> (out = OBreak ==> breaks ss) /\ (out = OContinue ==> conts ss)) /\
  (!f s invs c body step s' out. exec_loop w P f s invs c body step s' out ==>
     loops_ok body /\ loops_ok step /\ ~breaks step /\ ~conts step ==>
     out <> OBreak /\ out <> OContinue) /\
  (!g vals top r. call w P g vals top r ==> T)
Proof
  ho_match_mp_tac exec_ind >> rw[jumps_def, conts_def, loops_ok_def] >> gvs[]
QED
Theorem locals_rel_upd:
  names_ok nu tmp /\ locals_rel nu s lc ==>
  locals_rel nu (upd s x v) (lc |+ (nu x, Val (enc v)))
Proof
  rw[locals_rel_def, upd_def, FLOOKUP_UPDATE, names_ok_def] >>
  Cases_on `x' = x` >> gvs[] >> metis_tac[]
QED

Theorem wt_env_upd:
  wt_env w G s /\ G x = SOME ty /\ has_type w v ty ==> wt_env w G (upd s x v)
Proof
  rw[wt_env_def, upd_def] >> rw[] >> gvs[]
QED

Theorem frame_var:
  names_ok nu tmp /\ frame tmp n lc lc' ==> FLOOKUP lc' (nu x) = FLOOKUP lc (nu x)
Proof
  rw[frame_def, names_ok_def] >> CCONTR_TAC >> res_tac >> gvs[]
QED

Theorem declared_var:
  wt_env 64 G s /\ G x = SOME ty /\ locals_rel nu s lc ==> ?w. FLOOKUP lc (nu x) = SOME (Val w)
Proof
  rw[wt_env_def, locals_rel_def] >> res_tac >> res_tac >> simp[]
QED

Theorem temps_ok_frame_var:
  temps_ok tmp N lc /\ names_ok nu tmp /\ (?w0. FLOOKUP lc (nu x) = SOME (Val w0)) ==>
  temps_ok tmp N (lc |+ (nu x, Val w))
Proof
  metis_tac[temps_ok_update]
QED

Theorem res_rel_none:
  res_rel out (NONE : 64 panSem$result option) <=> out = ONormal
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def])
QED

Theorem res_rel_timeout:
  res_rel out r ==> r <> SOME TimeOut
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def]) >> rw[] >> simp[]
QED

Theorem trapped_timeout:
  trapped r ==> r <> SOME TimeOut /\ r <> NONE /\ r <> SOME Break /\ r <> SOME Continue
Proof
  rw[trapped_def] >> simp[]
QED

(* An assignment: the value's statements, then the store. *)
Theorem assign_correct:
  compile_exp tmp nu n e = SOME (pe, p, n1) /\ names_ok nu tmp /\
  G x = SOME ty /\ wt_expr 64 G e ty /\ ints_ok e /\ wt_env 64 G sg /\
  locals_rel nu sg (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n1 <= N /\ trap_stops ps.ffi ==>
  (!v. eval 64 sg e = EOk v ==>
     ?lc. evaluate (Seq pe (Assign Local (nu x) p), ps) = (NONE, ps with locals := lc) /\
          locals_rel nu (upd sg x v) lc /\ temps_ok tmp N lc /\
          wt_env 64 G (upd sg x v)) /\
  (eval 64 sg e = ETrap ==>
     ?r. evaluate (Seq pe (Assign Local (nu x) p), ps) = (r, ps with locals := FEMPTY) /\
         trapped r)
Proof
  strip_tac >> drule_all compile_exp_correct >> strip_tac >> rw[]
  >- (first_x_assum drule >> strip_tac >>
      `eval (ps with locals := lc) p = SOME (Val (enc v))` by
        (first_x_assum irule >> simp[]) >>
      `?w0. FLOOKUP lc (nu x) = SOME (Val w0)` by
        (drule_all declared_var >> metis_tac[frame_var]) >>
      qexists_tac `lc |+ (nu x, Val (enc v))` >>
      `locals_rel nu sg lc` by metis_tac[frame_locals_rel] >>
      rpt conj_tac
      >- (irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
          fs[evaluate_def, is_valid_value_def, shape_of_def, set_var_def])
      >- (irule locals_rel_upd >> metis_tac[])
      >- (irule temps_ok_update >> metis_tac[]) >>
      irule wt_env_upd >> metis_tac[eval_ok_typed]) >>
  first_x_assum drule >> strip_tac >> qexists_tac `r` >> simp[] >>
  irule evaluate_seq_stop >> fs[trapped_not_none]
QED
Theorem return_correct:
  compile_exp tmp nu n e = SOME (pe, p, n1) /\ atomize tmp n1 p = (pa, x, n2) /\
  names_ok nu tmp /\ wt_expr 64 G e ty /\ ints_ok e /\ wt_env 64 G sg /\
  locals_rel nu sg (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n2 <= N /\ trap_stops ps.ffi ==>
  (!v. eval 64 sg e = EOk v ==>
     evaluate (Seq pe (Seq pa (Return x)), ps) =
       (SOME (Return (Val (enc v))), ps with locals := FEMPTY)) /\
  (eval 64 sg e = ETrap ==>
     ?r. evaluate (Seq pe (Seq pa (Return x)), ps) = (r, ps with locals := FEMPTY) /\
         trapped r)
Proof
  strip_tac >> imp_res_tac atomize_mono >>
  `n1 <= N` by decide_tac >>
  drule_all compile_exp_correct >> strip_tac >> rw[]
  >- (first_x_assum drule >> strip_tac >>
      qpat_assum `atomize _ _ _ = _` (fn th => mp_tac (MATCH_MP atomize_correct_alt th)) >>
      disch_then (qspecl_then [`nu`, `N`, `ps with locals := lc`, `enc v`] mp_tac) >>
      impl_tac >- fs[] >> strip_tac >>
      irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
      irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc'` >> fs[] >>
      `eval (ps with locals := lc') x = SOME (Val (enc v))` by (first_x_assum irule >> simp[]) >>
      simp[evaluate_def, empty_locals_def]) >>
  first_x_assum drule >> strip_tac >> qexists_tac `r` >> simp[] >>
  irule evaluate_seq_stop >> fs[trapped_not_none]
QED
Theorem state_clock_same[simp]:
  (ps : ('a, 'b) panSem$state) with <| locals := lc; clock := ps.clock |> =
    ps with locals := lc /\
  ps with clock := ps.clock = ps
Proof
  simp[panSemTheory.state_component_equality]
QED

Theorem seq_prelude_clock:
  evaluate (pc, ps) = (NONE, ps with locals := lc) /\
  evaluate (c2, ps with <| locals := lc; clock := ck + ps.clock |>) = res ==>
  evaluate (Seq pc c2, ps with clock := ck + ps.clock) = res
Proof
  strip_tac >> drule evaluate_add_clock_eq >> simp[] >>
  disch_then (qspec_then `ck` assume_tac) >>
  irule evaluate_seq_none_eq >> qexists_tac `ps with <| locals := lc; clock := ck + ps.clock |>` >>
  fs[]
QED

Theorem seq_trap_clock:
  evaluate (pc, ps) = (r, ps with locals := FEMPTY) /\ trapped r ==>
  evaluate (Seq pc c2, ps with clock := ck + ps.clock) =
    (r, ps with <| locals := FEMPTY; clock := ck + ps.clock |>)
Proof
  strip_tac >> imp_res_tac trapped_timeout >>
  drule_all evaluate_add_clock_eq >> disch_then (qspec_then `ck` assume_tac) >>
  irule evaluate_seq_stop >> fs[]
QED

Theorem trap_clock:
  evaluate (pc, ps) = (r, ps with locals := FEMPTY) /\ trapped r ==>
  evaluate (pc, ps with clock := ck + ps.clock) =
    (r, ps with <| locals := FEMPTY; clock := ck + ps.clock |>)
Proof
  strip_tac >> imp_res_tac trapped_timeout >>
  drule_all evaluate_add_clock_eq >> disch_then (qspec_then `ck` assume_tac) >> fs[]
QED
Theorem state_locals_clock:
  (ps : ('a, 'b) panSem$state) with <| locals := lc; clock := k |> =
  (ps with locals := lc) with clock := k
Proof
  rw[panSemTheory.state_component_equality]
QED

Theorem eval_clock_locals:
  eval ((ps : ('a, 'b) panSem$state) with <| locals := lc; clock := k |>) e =
  eval (ps with locals := lc) e
Proof
  ONCE_REWRITE_TAC[state_locals_clock] >> REWRITE_TAC[eval_upd_clock_eq]
QED
Theorem res_rel_jumps:
  res_rel out r /\ out <> OBreak /\ out <> OContinue ==>
  r <> SOME Break /\ r <> SOME Continue
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def]) >> rw[] >> simp[]
QED

Theorem res_rel_break:
  res_rel out (SOME Break : 64 panSem$result option) <=> out = OBreak
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def])
QED

Theorem res_rel_continue:
  res_rel out (SOME Continue : 64 panSem$result option) <=> out = OContinue
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def])
QED
Theorem loop_body_cond:
  evaluate (pc, s) = (NONE, s with locals := lc) /\
  eval (s with locals := lc) p = SOME (Val (enc (VBool b))) ==>
  evaluate (loop_body pc p cb cs, (s : (64, 'ffi) panSem$state) with clock := ck + s.clock) =
    if b then evaluate (Seq cb cs, s with <| locals := lc; clock := ck + s.clock |>)
    else (SOME Break, s with <| locals := lc; clock := ck + s.clock |>)
Proof
  strip_tac >> simp[loop_body_def] >> irule seq_prelude_clock >> qexists_tac `lc` >> simp[] >>
  Cases_on `b` >>
  simp[evaluate_def, eval_clock_locals, panSemTheory.eval_def, enc_def,
       asmTheory.word_cmp_def, i2w_0]
QED

Theorem loop_body_trap:
  evaluate (pc, s) = (r, s with locals := FEMPTY) /\ trapped r ==>
  evaluate (loop_body pc p cb cs, (s : (64, 'ffi) panSem$state) with clock := ck + s.clock) =
    (r, s with <| locals := FEMPTY; clock := ck + s.clock |>)
Proof
  strip_tac >> simp[loop_body_def] >> drule_all seq_trap_clock >> simp[]
QED
Theorem exec_block_nil:
  exec_block w P f s [] s' out ==> s' = s /\ out = ONormal
Proof
  simp[Once exec_cases]
QED
Theorem evaluate_seq_some:
  evaluate (c1, s) = (SOME r, s1) ==> evaluate (Seq c1 c2, s) = (SOME r, s1)
Proof
  simp[evaluate_def]
QED
Theorem res_rel_stop:
  res_rel out r /\ ((?v. out = OReturn v) \/ (?h. out = OHalt h)) ==>
  ?r0. r = SOME r0 /\ r0 <> Break /\ r0 <> Continue
Proof
  rw[] >> TRY (Cases_on `v`) >> TRY (Cases_on `h`) >> fs[res_rel_def, trapped_def]
QED


(* ------------------------------------------------------------------ *)
(* The simulation                                                       *)
(* ------------------------------------------------------------------ *)

fun ihs_tac qs : tactic =
  first_x_assum (fn ih => qspecl_then qs mp_tac ih >>
                          impl_tac >- (fs[] >> decide_tac) >> strip_tac);

val trap_fin_tac : tactic =
  TRY (qexists_tac `r`) >> qexists_tac `FEMPTY` >> qexists_tac `ps.clock` >>
  fs[trapped_timeout];

val assign_ok_tac : tactic =
  drule_all assign_correct >> strip_tac >> qexists_tac `0` >> simp[] >>
  first_x_assum drule >> strip_tac >> qexists_tac `lc` >> qexists_tac `ps.clock` >> simp[];

val assign_trap_tac : tactic =
  drule_all assign_correct >> strip_tac >> qexists_tac `0` >> simp[] >>
  first_x_assum drule >> strip_tac >> trap_fin_tac;

val eval_ok_tac : tactic =
  drule_all compile_exp_correct >> strip_tac >> qexists_tac `0` >> simp[] >>
  first_x_assum drule >> strip_tac >> qexists_tac `lc` >> qexists_tac `ps.clock` >> simp[] >>
  metis_tac[frame_locals_rel];

val eval_trap_tac : tactic =
  drule_all compile_exp_correct >> strip_tac >> qexists_tac `0` >> simp[] >>
  first_x_assum drule >> strip_tac >> trap_fin_tac;

fun if_tac c nb ne b : tactic =
  imp_res_tac (CONJUNCT2 compile_stmt_mono) >> imp_res_tac compile_exp_mono >>
  `n1 <= N` by decide_tac >>
  drule_all compile_exp_correct >> strip_tac >>
  first_x_assum drule >> strip_tac >>
  `locals_rel nu s lc` by metis_tac[frame_locals_rel] >>
  ihs_tac [nb, c, ne, `ps with locals := lc`] >>
  qexists_tac `ck` >> qexists_tac `r` >> qexists_tac `lc'` >> qexists_tac `k` >> fs[] >>
  reverse conj_tac >- fs[] >>
  irule seq_prelude_clock >> qexists_tac `lc` >> simp[] >>
  `eval (ps with locals := lc) p = SOME (Val (enc (VBool ^b)))` by
    (first_x_assum irule >> simp[]) >>
  fs[Once evaluate_def, eval_clock_locals, enc_def];

val if_trap_tac : tactic =
  imp_res_tac (CONJUNCT2 compile_stmt_mono) >> imp_res_tac compile_exp_mono >>
  `n1 <= N` by decide_tac >>
  drule_all compile_exp_correct >> strip_tac >>
  first_x_assum drule >> strip_tac >> qexists_tac `0` >> simp[] >> trap_fin_tac >>
  irule evaluate_seq_stop >> fs[trapped_not_none];

val ret_void_tac : tactic =
  qexists_tac `0` >> simp[evaluate_def, panSemTheory.eval_def, empty_locals_def, i2w_0] >>
  qexists_tac `FEMPTY` >> qexists_tac `ps.clock` >> simp[];

val ret_ok_tac : tactic =
  drule_all return_correct >> strip_tac >> first_x_assum drule >> strip_tac >>
  qexists_tac `0` >> simp[] >> qexists_tac `FEMPTY` >> qexists_tac `ps.clock` >> simp[];

val ret_trap_tac : tactic =
  drule_all return_correct >> strip_tac >> first_x_assum drule >> strip_tac >>
  qexists_tac `0` >> simp[] >> trap_fin_tac;

val skip_tac : tactic =
  qexists_tac `0` >> simp[evaluate_def] >>
  qexists_tac `ps.locals` >> qexists_tac `ps.clock` >> simp[];



val xloop_tac : tactic =
  imp_res_tac (CONJUNCT2 compile_stmt_mono) >>
  ihs_tac [`n`, `pc`, `p`, `n1`, `cb`, `n2`, `cs`, `n'`, `ps`] >>
  `out <> OBreak /\ out <> OContinue` by
    (drule (el 3 (CONJUNCTS exec_jumps)) >> simp[]) >>
  qexists_tac `ck` >> qexists_tac `r` >> qexists_tac `lc` >> qexists_tac `k` >> simp[] >>
  metis_tac[res_rel_jumps];

val bseq_tac : tactic =
  imp_res_tac (CONJUNCT1 compile_stmt_mono) >> imp_res_tac (CONJUNCT2 compile_stmt_mono) >>
  ihs_tac [`n`, `c'`, `n1`, `ps`] >>
  rename1 `evaluate (c', ps with clock := ck1 + ps.clock) =
             (NONE, ps with <|locals := lc1; clock := k1|>)` >>
  ihs_tac [`n1`, `cs`, `n'`, `ps with <|locals := lc1; clock := k1|>`] >>
  qexists_tac `ck1 + ck` >> qexists_tac `r` >> qexists_tac `lc` >> qexists_tac `k` >> fs[] >>
  reverse conj_tac >- fs[] >>
  irule evaluate_seq_none_eq >> qexists_tac `ps with <|locals := lc1; clock := ck + k1|>` >>
  fs[] >>
  qpat_x_assum `evaluate (c', _) = _` assume_tac >>
  drule evaluate_add_clock_eq >> simp[] >> disch_then (qspec_then `ck` mp_tac) >> simp[];

val bstop_tac : tactic =
  imp_res_tac (CONJUNCT1 compile_stmt_mono) >> imp_res_tac (CONJUNCT2 compile_stmt_mono) >>
  ihs_tac [`n`, `c'`, `n1`, `ps`] >>
  `r <> NONE` by (strip_tac >> fs[res_rel_none]) >>
  qexists_tac `ck` >> qexists_tac `r` >> qexists_tac `lc` >> qexists_tac `k` >>
  rpt conj_tac >- (irule evaluate_seq_stop >> simp[]) >> metis_tac[];



val loop_pre_tac : tactic =
  imp_res_tac (CONJUNCT2 compile_stmt_mono) >> imp_res_tac compile_exp_mono >>
  `n1 <= N /\ n2 <= N` by decide_tac >>
  drule_all compile_exp_correct >> strip_tac >> first_x_assum drule >> strip_tac >>
  `locals_rel nu s lc` by metis_tac[frame_locals_rel];

fun cond_tac b : tactic =
  `eval (ps with locals := lc) p = SOME (Val (enc (VBool ^b)))` by
    (first_x_assum irule >> simp[]);

val lexit_tac : tactic =
  loop_pre_tac >> cond_tac ``F`` >>
  qexists_tac `1` >> qexists_tac `lc` >> qexists_tac `ps.clock` >> simp[] >>
  simp[Once evaluate_def, panSemTheory.eval_def, dec_clock_def, i2w_pos] >>
  drule_all loop_body_cond >> disch_then (qspecl_then [`cs`, `0`, `cb`] mp_tac) >> simp[];

val lctrap_tac : tactic =
  imp_res_tac (CONJUNCT2 compile_stmt_mono) >> imp_res_tac compile_exp_mono >>
  `n1 <= N` by decide_tac >>
  drule_all compile_exp_correct >> strip_tac >> first_x_assum drule >> strip_tac >>
  `evaluate (loop_body pc p cb cs, ps) = (r, ps with locals := FEMPTY)` by
     (simp[loop_body_def] >> irule evaluate_seq_stop >> fs[trapped_not_none]) >>
  qexists_tac `1` >> qexists_tac `r` >> qexists_tac `FEMPTY` >> qexists_tac `ps.clock` >>
  imp_res_tac trapped_timeout >> fs[trapped_def] >>
  simp[Once evaluate_def, panSemTheory.eval_def, dec_clock_def, i2w_pos];



val lbreak_tac : tactic =
  loop_pre_tac >> cond_tac ``T`` >>
  ihs_tac [`n1`, `cb`, `n2`, `ps with locals := lc`] >>
  qexists_tac `1 + ck` >> qexists_tac `lc'` >> qexists_tac `k` >> simp[] >>
  simp[Once evaluate_def, panSemTheory.eval_def, dec_clock_def, i2w_pos] >>
  drule_all loop_body_cond >> disch_then (qspecl_then [`cs`, `ck`, `cb`] mp_tac) >> simp[] >>
  strip_tac >> fs[] >>
  qpat_x_assum `evaluate (cb, _) = _`
    (fn th => assume_tac (Q.GEN `c2` (MATCH_MP evaluate_seq_some th))) >>
  simp[];

val jumps_block = GEN_ALL (el 2 (CONJUNCTS exec_jumps));

val lbodystop_tac : tactic =
  loop_pre_tac >> cond_tac ``T`` >>
  ihs_tac [`n1`, `cb`, `n2`, `ps with locals := lc`] >> fs[] >>
  drule res_rel_stop >> simp[] >> strip_tac >> rpt BasicProvers.VAR_EQ_TAC >>
  qexists_tac `1 + ck` >> qexists_tac `SOME r0` >> qexists_tac `lc'` >> qexists_tac `k` >>
  simp[] >>
  simp[Once evaluate_def, panSemTheory.eval_def, dec_clock_def, i2w_pos] >>
  drule_all loop_body_cond >> disch_then (qspecl_then [`cs`, `ck`, `cb`] mp_tac) >> simp[] >>
  strip_tac >>
  qpat_x_assum `evaluate (cb, _) = _`
    (fn th => assume_tac (Q.GEN `c2` (MATCH_MP evaluate_seq_some th))) >>
  simp[] >> Cases_on `r0` >> fs[];

val lstepstop_tac : tactic =
  loop_pre_tac >> cond_tac ``T`` >>
  ihs_tac [`n1`, `cb`, `n2`, `ps with locals := lc`] >> fs[] >>
  rename1 `evaluate (cb, ps with <|locals := lc; clock := ckb + ps.clock|>) =
             (NONE, ps with <|locals := lcb; clock := kb|>)` >>
  ihs_tac [`n2`, `cs`, `n3`, `ps with <|locals := lcb; clock := kb|>`] >> fs[] >>
  `r <> NONE` by (strip_tac >> fs[res_rel_none]) >>
  qpat_assum `exec_block _ _ _ _ step _ _` (fn th => mp_tac (MATCH_MP jumps_block th)) >>
  simp[] >> strip_tac >>
  `r <> SOME Break /\ r <> SOME Continue` by metis_tac[res_rel_jumps] >>
  `?r0. r = SOME r0` by (Cases_on `r` >> fs[]) >> rpt BasicProvers.VAR_EQ_TAC >>
  qexists_tac `1 + ckb + ck` >> qexists_tac `SOME r0` >> qexists_tac `lc'` >>
  qexists_tac `k` >> simp[] >>
  simp[Once evaluate_def, panSemTheory.eval_def, dec_clock_def, i2w_pos] >>
  drule_all loop_body_cond >> disch_then (qspecl_then [`cs`, `ckb + ck`, `cb`] mp_tac) >>
  simp[] >> strip_tac >>
  `evaluate (Seq cb cs, ps with <|locals := lc; clock := ck + (ckb + ps.clock)|>) =
     (SOME r0, ps with <|locals := lc'; clock := k|>)` by
    (irule evaluate_seq_none_eq >> qexists_tac `ps with <|locals := lcb; clock := ck + kb|>` >>
     fs[] >>
     qpat_x_assum `evaluate (cb, _) = _` assume_tac >>
     drule evaluate_add_clock_eq >> simp[] >> disch_then (qspec_then `ck` mp_tac) >> simp[]) >>
  fs[] >> Cases_on `r0` >> fs[];

val lstepcont_tac : tactic =
  imp_res_tac (CONJUNCT2 compile_stmt_mono) >>
  qpat_assum `exec_block _ _ _ _ body _ OContinue`
    (fn th => mp_tac (MATCH_MP jumps_block th)) >>
  simp[] >> strip_tac >>
  `step = []` by fs[needs_flag_def] >> rpt BasicProvers.VAR_EQ_TAC >>
  imp_res_tac exec_block_nil >> fs[];



val lnext_tac : tactic =
  loop_pre_tac >> cond_tac ``T`` >>
  ihs_tac [`n1`, `cb`, `n2`, `ps with locals := lc`] >> fs[] >>
  rename1 `evaluate (cb, ps with <|locals := lc; clock := ckb + ps.clock|>) =
             (NONE, ps with <|locals := lcb; clock := kb|>)` >>
  ihs_tac [`n2`, `cs`, `n3`, `ps with <|locals := lcb; clock := kb|>`] >> fs[] >>
  rename1 `evaluate (cs, ps with <|locals := lcb; clock := cks + kb|>) =
             (NONE, ps with <|locals := lcs; clock := ks|>)` >>
  ihs_tac [`n`, `pc`, `p`, `n1`, `cb`, `n2`, `cs`, `n3`,
           `ps with <|locals := lcs; clock := ks|>`] >> fs[] >>
  qexists_tac `1 + ckb + cks + ck` >> qexists_tac `r` >> qexists_tac `lc'` >>
  qexists_tac `k` >> simp[] >>
  simp[Once evaluate_def, panSemTheory.eval_def, dec_clock_def, i2w_pos] >>
  drule_all loop_body_cond >> disch_then (qspecl_then [`cs`, `ckb + cks + ck`, `cb`] mp_tac) >>
  simp[] >> strip_tac >>
  `evaluate (Seq cb cs, ps with <|locals := lc; clock := ck + (ckb + (cks + ps.clock))|>) =
     (NONE, ps with <|locals := lcs; clock := ck + ks|>)` by
    (irule evaluate_seq_none_eq >>
     qexists_tac `ps with <|locals := lcb; clock := ck + (cks + kb)|>` >> conj_tac
     >- (qpat_x_assum `evaluate (cb, _) = _` assume_tac >>
         drule evaluate_add_clock_eq >> simp[] >> disch_then (qspec_then `ck + cks` mp_tac) >>
         simp[]) >>
     qpat_x_assum `evaluate (cs, _) = _` assume_tac >>
     drule evaluate_add_clock_eq >> simp[] >> disch_then (qspec_then `ck` mp_tac) >> simp[]) >>
  fs[];

val lnextcont_tac : tactic =
  imp_res_tac (CONJUNCT2 compile_stmt_mono) >>
  qpat_assum `exec_block _ _ _ _ body _ OContinue`
    (fn th => mp_tac (MATCH_MP jumps_block th)) >>
  simp[] >> strip_tac >>
  `step = []` by fs[needs_flag_def] >> rpt BasicProvers.VAR_EQ_TAC >>
  qpat_x_assum `compile_block _ _ _ [] = _`
    (strip_assume_tac o SIMP_RULE (srw_ss()) [compile_stmt_def]) >>
  rpt BasicProvers.VAR_EQ_TAC >>
  imp_res_tac exec_block_nil >> rpt BasicProvers.VAR_EQ_TAC >>
  loop_pre_tac >> cond_tac ``T`` >>
  ihs_tac [`n1`, `cb`, `n2`, `ps with locals := lc`] >> fs[] >>
  rename1 `evaluate (cb, ps with <|locals := lc; clock := ckb + ps.clock|>) =
             (SOME Continue, ps with <|locals := lcb; clock := kb|>)` >>
  first_x_assum (fn ih =>
    qspecl_then [`n`, `pc`, `p`, `n1`, `cb`, `n2`, `Skip`, `n2`,
                 `ps with <|locals := lcb; clock := kb|>`] mp_tac ih >>
    impl_tac >- fs[compile_stmt_def] >> strip_tac) >>
  qexists_tac `1 + ckb + ck` >> qexists_tac `r` >> qexists_tac `lc'` >>
  qexists_tac `k` >> fs[] >>
  simp[Once evaluate_def, panSemTheory.eval_def, dec_clock_def, i2w_pos] >>
  drule_all loop_body_cond >> disch_then (qspecl_then [`Skip`, `ckb + ck`, `cb`] mp_tac) >>
  simp[] >> strip_tac >>
  `evaluate (Seq cb Skip, ps with <|locals := lc; clock := ck + (ckb + ps.clock)|>) =
     (SOME Continue, ps with <|locals := lcb; clock := ck + kb|>)` by
    (irule evaluate_seq_some >>
     qpat_x_assum `evaluate (cb, _) = _` assume_tac >>
     drule evaluate_add_clock_eq >> simp[] >> disch_then (qspec_then `ck` mp_tac) >> simp[]) >>
  fs[];


(* The simulation: a VIR statement, block or loop that runs to an outcome
   other than a false assumption (HAssume, which means VIR disagrees with
   itself; the backend emits nothing for an assumption) has a Pancake
   counterpart that, given enough clock, ends with the corresponding
   result: a normal end, a break, a continue, a return of the value's word,
   or the call of fc_trap when VIR traps. On a normal end, a break or a
   continue the Pancake locals hold the new VIR environment. Nothing but the
   locals and the clock changes (no memory, no FFI call but the trap).

   Preconditions: the names of variables and temporaries are apart
   (names_ok); the function has no @ensures (contract checks call the
   FFI with memory; not covered yet); the statement's expressions are
   well-typed in G with VIR's integer types (stmt_ok) and the environment
   matches G (wt_env); the Pancake locals hold the environment (locals_rel)
   and declare the temporaries (temps_ok); fc_trap does not return
   (trap_stops). *)
Theorem compile_stmt_correct:
  names_ok nu tmp ==>
  (!f s st s' out. exec_stmt 64 P f s st s' out ==>
     !n c n' (ps : (64, 'ffi) panSem$state).
       f.f_ensures = [] /\
       compile_stmt tmp nu n st = SOME (c, n') /\ stmt_ok G st /\ wt_env 64 G s /\
       locals_rel nu s ps.locals /\ temps_ok tmp N ps.locals /\ n' <= N /\
       trap_stops ps.ffi /\ out <> OHalt HAssume ==>
       ?ck r lc k. evaluate (c, ps with clock := ps.clock + ck) =
                     (r, ps with <| locals := lc; clock := k |>) /\
         res_rel out r /\
         (r = NONE \/ r = SOME Break \/ r = SOME Continue ==>
            locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s')) /\
  (!f s ss s' out. exec_block 64 P f s ss s' out ==>
     !n c n' (ps : (64, 'ffi) panSem$state).
       f.f_ensures = [] /\
       compile_block tmp nu n ss = SOME (c, n') /\ block_ok G ss /\ wt_env 64 G s /\
       locals_rel nu s ps.locals /\ temps_ok tmp N ps.locals /\ n' <= N /\
       trap_stops ps.ffi /\ out <> OHalt HAssume ==>
       ?ck r lc k. evaluate (c, ps with clock := ps.clock + ck) =
                     (r, ps with <| locals := lc; clock := k |>) /\
         res_rel out r /\
         (r = NONE \/ r = SOME Break \/ r = SOME Continue ==>
            locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s')) /\
  (!f s invs cnd body step s' out. exec_loop 64 P f s invs cnd body step s' out ==>
     !n pc p n1 cb n2 cs n3 (ps : (64, 'ffi) panSem$state).
       f.f_ensures = [] /\ invs = [] /\
       compile_exp tmp nu n cnd = SOME (pc, p, n1) /\
       compile_block tmp nu n1 body = SOME (cb, n2) /\
       compile_block tmp nu n2 step = SOME (cs, n3) /\
       ~breaks step /\ ~conts step /\ ~needs_flag body step /\
       wt_expr 64 G cnd TBool /\ ints_ok cnd /\ block_ok G body /\ block_ok G step /\
       wt_env 64 G s /\ locals_rel nu s ps.locals /\ temps_ok tmp N ps.locals /\
       n3 <= N /\ trap_stops ps.ffi /\ out <> OHalt HAssume ==>
       ?ck r lc k.
         evaluate (While (Const 1) (loop_body pc p cb cs), ps with clock := ps.clock + ck) =
           (r, ps with <| locals := lc; clock := k |>) /\
         res_rel out r /\
         (r = NONE ==> locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s')) /\
  (!g vals top r. call 64 P g vals top r ==> T)
Proof
  strip_tac >> ho_match_mp_tac exec_strongind >> rpt conj_tac >> rpt gen_tac >>
  rpt strip_tac >>
  gvs[compile_stmt_def, clauses_def, stmt_ok_def, res_rel_def, AllCaseEqs()]
  >| [assign_ok_tac, assign_trap_tac, eval_ok_tac, eval_trap_tac,
      if_tac `c1` `n1` `n2` ``T``, if_tac `c2` `n2` `n'` ``F``, if_trap_tac,
      ret_void_tac, ret_ok_tac, ret_trap_tac,
      skip_tac, skip_tac, skip_tac, skip_tac,
      xloop_tac, skip_tac, bseq_tac, bstop_tac,
      lexit_tac, lctrap_tac, lbreak_tac, lbodystop_tac, lbodystop_tac,
      lstepstop_tac, lstepcont_tac, lnext_tac, lnextcont_tac]
QED

(* The theorem for a block, the form a function body has: if VIR runs the
   block from environment s to s' with outcome out (not a false
   assumption), the compiled Pancake code, from any state whose locals hold
   s and declare the temporaries, ends, given enough clock, with the
   result res_rel relates to out, changing only locals and clock. *)
Theorem compile_block_correct:
  names_ok nu tmp /\ f.f_ensures = [] /\
  exec_block 64 P f s ss s' out /\ out <> OHalt HAssume /\
  compile_block tmp nu n ss = SOME (c, n') /\ block_ok G ss /\ wt_env 64 G s /\
  locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n' <= N /\ trap_stops ps.ffi ==>
  ?ck r lc k.
    evaluate (c, ps with clock := ps.clock + ck) =
      (r, ps with <| locals := lc; clock := k |>) /\
    res_rel out r /\
    (r = NONE \/ r = SOME Break \/ r = SOME Continue ==>
       locals_rel nu s' lc /\ wt_env 64 G s')
Proof
  strip_tac >> drule (cj 2 (UNDISCH compile_stmt_correct)) >>
  disch_then drule_all >> strip_tac >> metis_tac[]
QED

(* In particular, a trap in VIR is the fc_trap call in Pancake, and a
   return of v is a Pancake Return of v's word. *)
Theorem compile_block_trap:
  names_ok nu tmp /\ f.f_ensures = [] /\
  exec_block 64 P f s ss s' (OHalt HTrap) /\
  compile_block tmp nu n ss = SOME (c, n') /\ block_ok G ss /\ wt_env 64 G s /\
  locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n' <= N /\ trap_stops ps.ffi ==>
  ?ck outcome t.
    evaluate (c, ps with clock := ps.clock + ck) =
      (SOME (FinalFFI (Final_event (ExtCall «fc_trap») [] [] outcome)), t)
Proof
  strip_tac >> drule_at (Pos (el 3)) compile_block_correct >> simp[] >>
  disch_then drule_all >> rw[res_rel_def, trapped_def] >> metis_tac[]
QED

Theorem compile_block_return:
  names_ok nu tmp /\ f.f_ensures = [] /\
  exec_block 64 P f s ss s' (OReturn (SOME v)) /\
  compile_block tmp nu n ss = SOME (c, n') /\ block_ok G ss /\ wt_env 64 G s /\
  locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n' <= N /\ trap_stops ps.ffi ==>
  ?ck t. evaluate (c, ps with clock := ps.clock + ck) = (SOME (Return (Val (enc v))), t)
Proof
  strip_tac >> drule_at (Pos (el 3)) compile_block_correct >> simp[] >>
  disch_then drule_all >> rw[res_rel_def] >> metis_tac[]
QED
