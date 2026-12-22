(*
  The executable evaluator is sound for the semantics, ported from
  formal/theories/ExecSound.v (#240).

  Whatever xrun (virExecScript.sml, a transcription of vir/eval.rs)
  answers, other than "unknown", is a behaviour the big-step semantics
  (virSemanticsScript.sml) allows: the same return value (or, when the
  evaluator returns a value it does not know, some value), or the same
  kind of halt. Together with the differential test of xrun against the
  Rust evaluator, this ties vir::eval to the formal semantics: every run on
  which the two evaluators agree is a run the semantics allows.
*)
Theory virExecSound
Ancestors
  virInts virSyntax virSemantics virExec alist list
Libs
  intLib

val every_case_tac = BasicProvers.EVERY_CASE_TAC;

(* E approximates s: a known value is the same, an unknown one is some
   value, and the same variables are bound. *)
Definition approx_def:
  approx (E : xenv) (s : env) <=>
    !x. case ALOOKUP E x of
          NONE => s x = NONE
        | SOME (SOME v) => s x = SOME v
        | SOME NONE => ?v. s x = SOME v
End

Definition xv_match_def:
  xv_match (a : xv) v <=> case a of SOME a => a = v | NONE => T
End

Theorem ALOOKUP_xupd:
  ALOOKUP (xupd E x a) y = if y = x then SOME a else ALOOKUP E y
Proof
  rw[xupd_def] >> Induct_on `E` >> rw[] >>
  PairCases_on `h` >> gvs[] >> rw[]
QED

Theorem approx_upd:
  approx E s /\ xv_match a v ==> approx (xupd E x a) (upd s x v)
Proof
  rw[approx_def, ALOOKUP_xupd, upd_def] >> rw[] >>
  Cases_on `a` >> gvs[xv_match_def]
QED

Theorem approx_empty:
  approx xempty empty_env
Proof
  rw[approx_def, xempty_def, empty_env_def]
QED

(* What a sound answer about an expression is. *)
Definition xres_sound_def:
  xres_sound w s e r <=>
    case r of
      XOk (SOME v) => eval w s e = EOk v
    | XOk NONE => ?v. eval w s e = EOk v
    | XTrap => eval w s e = ETrap
    | XUnknown => T
End

Theorem xlift_case:
  xlift r = case r of IOk z => XOk (SOME (VInt z)) | ITrap => XTrap
Proof
  Cases_on `r` >> rw[xlift_def]
QED

Theorem lift_case:
  lift r = case r of IOk z => EOk (VInt z) | ITrap => ETrap
Proof
  Cases_on `r` >> rw[lift_def]
QED

Theorem xeval_sound:
  !e. approx E s ==> xres_sound w s e (xeval w E e)
Proof
  Induct >> rw[xeval_def, eval_def, xres_sound_def, xlift_case, lift_case]
  >- (gvs[approx_def] >> first_x_assum (qspec_then `s'` mp_tac) >>
      every_case_tac >> gvs[]) >>
  gvs[xres_sound_def] >> every_case_tac >> gvs[]
QED

Theorem xeval_known:
  approx E s /\ xeval w E e = XOk (SOME v) ==> eval w s e = EOk v
Proof
  rw[] >> `xres_sound w s e (xeval w E e)` by metis_tac[xeval_sound] >>
  gvs[xres_sound_def]
QED

Theorem xeval_some:
  approx E s /\ xeval w E e = XOk a ==> ?v. eval w s e = EOk v /\ xv_match a v
Proof
  rw[] >> `xres_sound w s e (xeval w E e)` by metis_tac[xeval_sound] >>
  Cases_on `a` >> gvs[xres_sound_def, xv_match_def]
QED

Theorem xeval_trap:
  approx E s /\ xeval w E e = XTrap ==> eval w s e = ETrap
Proof
  rw[] >> `xres_sound w s e (xeval w E e)` by metis_tac[xeval_sound] >>
  gvs[xres_sound_def]
QED

Theorem xclauses_sound:
  !cs. approx E s ==>
    case xclauses w E cs of
      XCTrue => clauses w s cs = CTrue
    | XCHalt h => clauses w s cs = CHalt h
    | XCUnk => T
Proof
  Induct >> rw[xclauses_def, clauses_def] >>
  Cases_on `h` >> rw[xclauses_def, clauses_def] >>
  `xres_sound w s x (xeval w E x)` by metis_tac[xeval_sound] >>
  gvs[xres_sound_def] >> every_case_tac >> gvs[]
QED

Theorem xfacts_sound:
  !fs. approx E s ==>
    case xfacts w E fs of
      XFTrue => facts w s fs = FTrue
    | XFFalse => facts w s fs = FFalse
    | XFUnk => T
Proof
  Induct >> rw[xfacts_def, facts_def] >>
  `xres_sound w s h (xeval w E h)` by metis_tac[xeval_sound] >>
  gvs[xres_sound_def] >> every_case_tac >> gvs[]
QED

(* Argument values: a known one is the same; an unknown one is anything (a
   value the semantics knows, or an argument it does not model). *)
Definition arg_match_def:
  arg_match (a : xv) (v : value option) <=>
    case a of SOME a => v = SOME a | NONE => T
End

Theorem xargs_sound:
  !args s r s'. approx E sg /\ xargs w E args s = (r, s') ==>
    case r of
      XAOk xs => ?vs. eval_args w sg args (AOk vs) /\ LIST_REL arg_match xs vs
    | XAHalt h => eval_args w sg args (AHalt h)
    | XAUnk => T
Proof
  Induct >> rw[xargs_def]
  >- simp[Once eval_args_cases] >>
  Cases_on `h` >> gvs[xargs_def]
  >- (
    Cases_on `xargs w E args (set_unsure s)` >> gvs[] >>
    first_x_assum drule_all >> Cases_on `q` >> gvs[] >> rw[]
    >- (qexists_tac `NONE :: vs` >> simp[arg_match_def] >>
        simp[Once eval_args_cases])
    >- simp[Once eval_args_cases]) >>
  `xres_sound w sg x (xeval w E x)` by metis_tac[xeval_sound] >>
  Cases_on `xeval w E x` >> gvs[xres_sound_def]
  >- (
    Cases_on `xargs w E args s` >> gvs[] >>
    first_x_assum drule_all >>
    `?v. eval w sg x = EOk v /\ xv_match o' v` by (
      Cases_on `o'` >> gvs[xv_match_def]) >>
    Cases_on `q` >> gvs[] >> rw[]
    >- (qexists_tac `SOME v :: vs` >> simp[Once eval_args_cases] >>
        Cases_on `o'` >> gvs[arg_match_def, xv_match_def])
    >- (simp[Once eval_args_cases] >> metis_tac[]))
  >- simp[Once eval_args_cases]
QED

(* Default values, to stand for what the evaluator does not know. *)
Definition default_value_def:
  default_value TBool = VBool F /\
  default_value (TInt _) = VInt 0
End

Theorem default_admissible:
  wf_width w ==> admissible w (default_value ty) ty
Proof
  Cases_on `ty` >> rw[default_value_def, admissible_def] >>
  drule_all modulus_half >> strip_tac >>
  drule_all in_range_alt >> rw[] >> intLib.ARITH_TAC
QED

Theorem oEL_LIST_REL:
  !xs ys n. LIST_REL R xs ys ==>
    (oEL n xs = NONE /\ oEL n ys = NONE) \/
    (?x y. oEL n xs = SOME x /\ oEL n ys = SOME y /\ R x y)
Proof
  Induct_on `LIST_REL` >> rw[oEL_def] >> Cases_on `n = 0` >> gvs[]
QED

Theorem xbind_params_sound:
  !ps. wf_width w /\ LIST_REL arg_match xs vs ==>
    ?s. bind_params w vs ps s /\ approx (xbind_params xs ps) s
Proof
  Induct >> rw[xbind_params_def]
  >- (qexists_tac `empty_env` >> simp[Once bind_params_cases, approx_empty]) >>
  first_x_assum drule_all >> strip_tac >>
  drule oEL_LIST_REL >> disch_then (qspec_then `h.p_index` strip_assume_tac)
  >- (
    qexists_tac `upd s h.p_name (default_value h.p_ty)` >>
    conj_tac >- (irule bind_params_any >> simp[default_admissible]) >>
    irule approx_upd >> simp[xv_match_def]) >>
  Cases_on `x` >> gvs[arg_match_def]
  >- (
    Cases_on `y`
    >- (qexists_tac `upd s h.p_name (default_value h.p_ty)` >>
        conj_tac >- (irule bind_params_any >> simp[default_admissible]) >>
        irule approx_upd >> simp[xv_match_def])
    >- (qexists_tac `upd s h.p_name x` >>
        conj_tac >- (irule bind_params_known >> simp[]) >>
        irule approx_upd >> simp[xv_match_def])) >>
  qexists_tac `upd s h.p_name x'` >>
  conj_tac >- (irule bind_params_known >> simp[]) >>
  irule approx_upd >> simp[xv_match_def]
QED

(* How the evaluator's outcomes correspond to the semantics'. *)
Definition out_match_def:
  out_match out out' <=>
    case (out, out') of
      (XNormal, ONormal) => T
    | (XBreak, OBreak) => T
    | (XContinue, OContinue) => T
    | (XReturn NONE, OReturn NONE) => T
    | (XReturn (SOME a), OReturn (SOME v)) => xv_match a v
    | (XHalt h, OHalt h') => h = h'
    | _ => F
End

Definition res_match_def:
  res_match r r' <=>
    case (r, r') of
      (XRRet NONE, RRet NONE) => T
    | (XRRet (SOME a), RRet (SOME v)) => xv_match a v
    | (XRHalt h, RHalt h') => h = h'
    | _ => F
End

Theorem bind_dest_sound:
  wf_width w /\ approx E sg /\
  (!a'. rv = SOME a' ==> xv_match a a') /\ (rv = NONE ==> a = NONE) ==>
  ?sg'. bind_dest w sg dest rv sg' /\
        approx (case dest of SOME (x, _) => xupd E x a | NONE => E) sg'
Proof
  rw[] >> Cases_on `dest`
  >- (qexists_tac `sg` >> simp[bind_dest_none]) >>
  PairCases_on `x` >> simp[] >> Cases_on `rv`
  >- (qexists_tac `upd sg x0 (default_value x1)` >>
      conj_tac >- (irule bind_dest_any >> simp[default_admissible]) >>
      irule approx_upd >> gvs[xv_match_def]) >>
  qexists_tac `upd sg x0 x` >> simp[bind_dest_known] >>
  irule approx_upd >> gvs[]
QED

Theorem out_match_normal:
  out_match XNormal o' <=> o' = ONormal
Proof
  Cases_on `o'` >> simp[out_match_def]
QED

Theorem out_match_break:
  out_match XBreak o' <=> o' = OBreak
Proof
  Cases_on `o'` >> simp[out_match_def]
QED

Theorem out_match_continue:
  out_match XContinue o' <=> o' = OContinue
Proof
  Cases_on `o'` >> simp[out_match_def]
QED

Theorem out_match_not_normal:
  out_match out o' /\ out <> XNormal ==> o' <> ONormal
Proof
  Cases_on `out` >> Cases_on `o'` >> simp[out_match_def]
QED

Theorem approx_bind_result:
  approx E sg /\ xv_match a v ==>
  approx (case f.f_result of SOME r => xupd E r a | NONE => E)
         (bind_result f v sg)
Proof
  rw[bind_result_def] >> Cases_on `f.f_result` >> gvs[approx_upd]
QED

(* Close a goal "?sg' out'. approx E' sg' /\ out_match out out' /\ exec_..."
   with one rule of the semantics. *)
fun by_rule ths =
  FIRST (map (fn th => irule_at Any th >> rpt (irule_at Any approx_upd) >>
                       gvs[out_match_def, xv_match_def] >> NO_TAC) ths)

val stmt_rules = [x_assign, x_assign_trap, x_eval, x_eval_trap, x_assume,
  x_assume_false, x_assume_trap, x_assert, x_assert_false, x_assert_trap,
  x_ghost, x_check_op, x_check_range, x_check_range_trap_i,
  x_check_range_trap_n, x_check_unproven, x_break, x_continue,
  x_return_void, x_return_void_fail, x_return, x_return_fail, x_return_trap,
  x_if_trap]

Theorem xfinish_eq:
  xfinish E dest rv s =
    ((case dest of SOME (x, _) => xupd E x rv | NONE => E), XNormal, s)
Proof
  Cases_on `dest` >> simp[xfinish_def] >> PairCases_on `x` >> simp[]
QED

Definition stmt_ok_def:
  stmt_ok w P gas <=>
    !f depth E st s E' out s' sg.
       xstmt gas w P f depth E st s = (E', out, s') /\ out <> XUnk /\
       approx E sg ==>
       ?sg' out'. approx E' sg' /\ out_match out out' /\
                  exec_stmt w P f sg st sg' out'
End

Definition block_ok_def:
  block_ok w P gas <=>
    !f depth E ss s E' out s' sg.
       xblock gas w P f depth E ss s = (E', out, s') /\ out <> XUnk /\
       approx E sg ==>
       ?sg' out'. approx E' sg' /\ out_match out out' /\
                  exec_block w P f sg ss sg' out'
End

Definition loop_ok_def:
  loop_ok w P gas <=>
    !f depth E invs c body step s E' out s' sg.
       xloop gas w P f depth E invs c body step s = (E', out, s') /\
       out <> XUnk /\ approx E sg ==>
       ?sg' out'. approx E' sg' /\ out_match out out' /\
                  exec_loop w P f sg invs c body step sg' out'
End

Definition call_ok_def:
  call_ok w P gas <=>
    !g xs top depth s r s' vs.
       xcall gas w P g xs top depth s = (r, s') /\ r <> XRUnk /\
       LIST_REL arg_match xs vs ==>
       ?r'. res_match r r' /\ call w P g vs top r'
End

Theorem ok_zero:
  stmt_ok w P 0 /\ block_ok w P 0 /\ loop_ok w P 0 /\ call_ok w P 0
Proof
  simp[stmt_ok_def, block_ok_def, loop_ok_def, call_ok_def, xstmt_def]
QED

Theorem stmt_step:
  wf_width w /\ block_ok w P g /\ loop_ok w P g /\ call_ok w P g ==>
  stmt_ok w P (SUC g)
Proof
  rw[stmt_ok_def] >> gvs[Once xstmt_def] >>
  Cases_on `tick s` >> gvs[] >> Cases_on `st` >> gvs[] >>
  TRY (gvs[AllCaseEqs()] >> imp_res_tac xeval_known >> imp_res_tac xeval_trap >>
       imp_res_tac xeval_some >> gvs[] >> by_rule stmt_rules >> NO_TAC)
  >- (
    Cases_on `xargs w E l x` >> rename1 `xargs w E l x = (ra, sa)` >>
    drule_all (GEN_ALL xargs_sound) >> Cases_on `ra` >> gvs[] >> strip_tac
    >- (
    Cases_on `find_func P s''` >> gvs[xfinish_eq]
      >- (
        `?sg'. bind_dest w sg o' NONE sg' /\
               approx (case o' of SOME (y, _) => xupd E y NONE | NONE => E) sg'` by (
          irule bind_dest_sound >> simp[]) >>
        qexistsl_tac [`sg'`, `ONormal`] >> simp[out_match_def] >>
        irule x_call_opaque >> metis_tac[]) >>
      Cases_on `xcall g w P x' l' F depth sa` >> rename1 `_ = (rc, sc)` >>
      Cases_on `rc` >> gvs[xfinish_eq] >>
      qpat_x_assum `call_ok _ _ _`
        (qspecl_then [`x'`, `l'`, `F`, `depth`, `sa`] mp_tac o
         REWRITE_RULE[call_ok_def]) >>
      simp[] >> disch_then drule >> strip_tac >>
      Cases_on `r'` >> gvs[res_match_def]
      >- (
        rename1 `call w P gf vs F (RRet rv')` >>
        `?sg'. bind_dest w sg o' rv' sg' /\
               approx (case o' of SOME (y, _) =>
                         xupd E y (case o'' of NONE => NONE | SOME v => v)
                       | NONE => E) sg'` by (
          irule bind_dest_sound >> simp[] >>
          Cases_on `o''` >> Cases_on `rv'` >> gvs[xv_match_def]) >>
        qexistsl_tac [`sg'`, `ONormal`] >> simp[out_match_def] >>
        irule x_call >> metis_tac[]) >>
      qexistsl_tac [`sg`, `OHalt h`] >> simp[out_match_def] >>
      irule x_call_halt >> metis_tac[]) >>
    qexistsl_tac [`sg`, `OHalt h`] >> simp[out_match_def] >>
  irule x_call_args_halt >> simp[])
  >- (
    gvs[AllCaseEqs()] >> imp_res_tac xeval_known >> imp_res_tac xeval_trap >>
  TRY (by_rule stmt_rules) >>
  qpat_x_assum `block_ok _ _ _` (drule o REWRITE_RULE[block_ok_def])
  >> simp[] >> disch_then drule >> strip_tac >>
  qexistsl_tac [`sg'`, `out'`] >> simp[] >>
  FIRST [irule x_if_true >> simp[] >> NO_TAC, irule x_if_false >> simp[] >> NO_TAC])
  >- (
    Cases_on `o'` >> gvs[]
  >- (`case xclauses w E f.f_ensures of
         XCTrue => clauses w sg f.f_ensures = CTrue
       | XCHalt h => clauses w sg f.f_ensures = CHalt h
       | XCUnk => T` by metis_tac[xclauses_sound] >>
      gvs[AllCaseEqs()] >> by_rule stmt_rules) >>
  gvs[AllCaseEqs()] >> imp_res_tac xeval_trap >> TRY (by_rule stmt_rules) >>
  imp_res_tac xeval_some >> gvs[] >>
  `approx (case f.f_result of SOME r => xupd E r v | NONE => E)
          (bind_result f v' sg)` by metis_tac[approx_bind_result] >>
  qmatch_asmsub_abbrev_tac `approx EE (bind_result f v' sg)` >>
  `case xclauses w EE f.f_ensures of
     XCTrue => clauses w (bind_result f v' sg) f.f_ensures = CTrue
   | XCHalt h => clauses w (bind_result f v' sg) f.f_ensures = CHalt h
   | XCUnk => T` by metis_tac[xclauses_sound] >>
  gvs[AllCaseEqs()] >> by_rule stmt_rules) >>
    qpat_x_assum `loop_ok _ _ _` (drule o REWRITE_RULE[loop_ok_def]) >>
  simp[] >> disch_then drule >> strip_tac >>
  qexistsl_tac [`sg'`, `out'`] >> simp[] >> irule x_loop >> simp[]
QED

Theorem block_step:
  stmt_ok w P g /\ block_ok w P g ==> block_ok w P (SUC g)
Proof
  rw[] >> simp[block_ok_def] >> rpt gen_tac >> simp[Once xstmt_def] >>
  Cases_on `ss` >> simp[]
  >- (rw[] >> qexistsl_tac [`sg`, `ONormal`] >> simp[out_match_def, b_nil]) >>
  Cases_on `xstmt g w P f depth E h s` >> rename1 `_ = (E1, rest)` >>
  PairCases_on `rest` >> rename1 `_ = (E1, o1, s1)` >>
  Cases_on `o1 = XNormal` >> gvs[]
  >- (
    rw[] >>
    qpat_x_assum `stmt_ok _ _ _` (drule o REWRITE_RULE[stmt_ok_def]) >>
    simp[] >> disch_then drule >> strip_tac >> gvs[out_match_normal] >>
    qpat_x_assum `block_ok _ _ _` (drule o REWRITE_RULE[block_ok_def]) >>
    simp[] >> disch_then drule >> strip_tac >>
    qexistsl_tac [`sg''`, `out'`] >> simp[] >>
    irule b_seq >> metis_tac[]) >>
  Cases_on `o1` >> gvs[] >> rw[] >>
  qpat_x_assum `stmt_ok _ _ _` (drule o REWRITE_RULE[stmt_ok_def]) >>
  simp[] >> disch_then drule >> strip_tac >>
  qexistsl_tac [`sg'`, `out'`] >> simp[] >>
  irule b_stop >> simp[] >> strip_tac >> gvs[out_match_def]
QED

(* Use the induction hypothesis for blocks (or loops) on the newest
   evaluator equation. *)
val use_block =
  qpat_assum `block_ok _ _ _`
    (mp_tac o REWRITE_RULE[block_ok_def]) >>
  disch_then (drule_then (drule_then (drule_then strip_assume_tac)))

val use_loop =
  qpat_assum `loop_ok _ _ _`
    (mp_tac o REWRITE_RULE[loop_ok_def]) >>
  disch_then (drule_then (drule_then (drule_then strip_assume_tac)))

Theorem loop_step:
  block_ok w P g /\ loop_ok w P g ==> loop_ok w P (SUC g)
Proof
  rw[] >> simp[loop_ok_def] >> rpt gen_tac >> strip_tac >>
  gvs[Once xstmt_def] >> Cases_on `tick s` >> gvs[] >>
  `case xclauses w E invs of
     XCTrue => clauses w sg invs = CTrue
   | XCHalt h => clauses w sg invs = CHalt h
   | XCUnk => T` by metis_tac[xclauses_sound] >>
  Cases_on `xclauses w E invs` >> gvs[]
  >- (
    `xres_sound w sg c (xeval w E c)` by metis_tac[xeval_sound] >>
    Cases_on `xeval w E c` >> gvs[xres_sound_def]
    >- (
      Cases_on `o'` >> gvs[] >> rename1 `eval w sg c = EOk vv` >>
      Cases_on `vv` >> gvs[] >> rename1 `VBool bb` >> Cases_on `bb` >> gvs[]
      >- (
        Cases_on `xblock g w P f depth E body x` >> rename1 `_ = (E1, rest)` >>
        PairCases_on `rest` >> rename1 `_ = (E1, o1, s1)` >> gvs[] >>
        `o1 <> XUnk` by (strip_tac >> gvs[]) >>
        use_block >>
        Cases_on `o1` >> gvs[]
        >~ [`out_match XBreak`]
        >- (gvs[out_match_break] >>
            qexistsl_tac [`sg'`, `ONormal`] >> simp[out_match_def] >>
            irule l_break >> metis_tac[])
        >~ [`out_match (XReturn _)`]
        >- (qexistsl_tac [`sg'`, `out'`] >> simp[] >>
            irule l_body_stop >> Cases_on `out'` >> gvs[out_match_def] >>
            metis_tac[])
        >~ [`out_match (XHalt _)`]
        >- (qexistsl_tac [`sg'`, `out'`] >> simp[] >>
            irule l_body_stop >> Cases_on `out'` >> gvs[out_match_def] >>
            metis_tac[]) >>
        (* the body ends normally or continues: the step *)
        gvs[out_match_normal, out_match_continue] >>
        rename1 `approx E1 sg1` >>
        Cases_on `xblock g w P f depth E1 step s1` >> rename1 `_ = (E2, rest)` >>
        PairCases_on `rest` >> rename1 `_ = (E2, o2, s2)` >> gvs[] >>
        `o2 <> XUnk` by (strip_tac >> gvs[]) >>
        use_block >>
        Cases_on `o2` >> gvs[out_match_normal] >>
        (* the step ends normally: around again *)
        TRY (use_loop >> metis_tac[l_next] >> NO_TAC) >>
        (* the step stops the loop *)
        qexistsl_tac [`sg'`, `out'`] >> simp[] >>
        irule l_step_stop >> simp[] >>
        Cases_on `out'` >> gvs[out_match_def] >> metis_tac[]) >>
      qexistsl_tac [`sg`, `ONormal`] >> simp[out_match_def] >>
      irule l_exit >> simp[])
    >- (qexistsl_tac [`sg`, `OHalt HTrap`] >> simp[out_match_def] >>
        irule l_cond_trap >> simp[])) >>
  qexistsl_tac [`sg`, `OHalt h`] >> simp[out_match_def] >>
  irule l_inv_halt >> simp[]
QED

Theorem call_step:
  wf_width w /\ block_ok w P n ==> call_ok w P (SUC n)
Proof
  rw[] >> simp[call_ok_def] >> rpt gen_tac >> strip_tac >>
  gvs[Once xstmt_def] >>
  Cases_on `max_depth <= depth` >> gvs[] >>
  Cases_on `g.f_body` >> gvs[] >>
  `?s0. bind_params w vs g.f_params s0 /\
        approx (xbind_params xs g.f_params) s0` by metis_tac[xbind_params_sound] >>
  qabbrev_tac `E0 = xbind_params xs g.f_params` >>
  `case xfacts w E0 g.f_param_facts of
     XFTrue => facts w s0 g.f_param_facts = FTrue
   | XFFalse => facts w s0 g.f_param_facts = FFalse
   | XFUnk => T` by metis_tac[xfacts_sound] >>
  Cases_on `xfacts w E0 g.f_param_facts` >> gvs[]
  >- (
    `case xclauses w E0 g.f_requires of
       XCTrue => clauses w s0 g.f_requires = CTrue
     | XCHalt h => clauses w s0 g.f_requires = CHalt h
     | XCUnk => T` by metis_tac[xclauses_sound] >>
    Cases_on `xclauses w E0 g.f_requires` >> gvs[]
    >- (
      Cases_on `xblock n w P g (SUC depth) E0 x s` >> rename1 `_ = (E1, rest)` >>
      PairCases_on `rest` >> rename1 `_ = (E1, o1, s1)` >> gvs[] >>
      `o1 <> XUnk` by (strip_tac >> gvs[]) >>
      use_block >>
      Cases_on `o1` >> gvs[AllCaseEqs(), out_match_normal]
      >- (qexists_tac `RRet NONE` >> simp[res_match_def] >>
          irule c_run >> qexistsl_tac [`x`, `ONormal`, `s0`, `sg'`] >>
          simp[body_result_void])
      >- (Cases_on `out'` >> gvs[out_match_def] >>
          qexists_tac `RRet o''` >>
          conj_tac >- (Cases_on `o'` >> Cases_on `o''` >>
                       gvs[res_match_def, out_match_def]) >>
          irule c_run >> qexistsl_tac [`x`, `OReturn o''`, `s0`, `sg'`] >>
          simp[body_result_return])
      >- (Cases_on `out'` >> gvs[out_match_def] >>
          qexists_tac `RHalt h` >> simp[res_match_def] >>
          irule c_run >> qexistsl_tac [`x`, `OHalt h`, `s0`, `sg'`] >>
          simp[body_result_halt])) >>
    qexists_tac `RHalt h` >> simp[res_match_def] >>
    irule c_requires_fail >> metis_tac[]) >>
  qexists_tac `RHalt HAssume` >> simp[res_match_def] >>
  Cases_on `top` >> gvs[] >>
  irule c_refinement_fail >> metis_tac[]
QED

(* The evaluator's statements, blocks, loops and calls are sound, for any
   amount of gas, at either width of usize. *)
Theorem sound_all:
  wf_width w ==>
  !gas. stmt_ok w P gas /\ block_ok w P gas /\ loop_ok w P gas /\
        call_ok w P gas
Proof
  strip_tac >> Induct >- simp[ok_zero] >>
  metis_tac[stmt_step, block_step, loop_step, call_step]
QED

Theorem args_match_self:
  !l. LIST_REL arg_match (MAP SOME l) (MAP SOME l)
Proof
  Induct >> simp[arg_match_def]
QED

(* The evaluator's answer about a whole run is a behaviour of the
   semantics, at either width of usize. *)
Theorem xrun_sound:
  wf_width w /\ xrun gas w P name args = (r, u) /\ r <> XRUnk ==>
  ?r'. res_match r r' /\ run w P name args r'
Proof
  rw[xrun_def, run_def] >>
  Cases_on `find_func P name` >> gvs[] >>
  Cases_on `xcall gas w P x (MAP SOME args) T 0
              <| fuel := initial_fuel; unsure := F |>` >> gvs[] >>
  `call_ok w P gas` by metis_tac[sound_all] >>
  gvs[call_ok_def] >>
  first_x_assum drule >> simp[args_match_self]
QED
