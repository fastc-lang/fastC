(*
  Functions and calls of the verified core (#234, M2b: the prologue and calls): the function
  prologue, and the simulation of calls by induction on VIR's derivation.

  What the backend emits for a function (vir_to_pan_stmtTheory.compile_fun,
  pancake/mod.rs FnEmit::emit): `fun 1 f_name(1 v_p, ...) { var 1 x = 0;
  ...; body; tail }`. Pancake's call binds the parameters to the
  arguments' words (lookup_code); the declarations add every local and
  temporary, as 0; the body is compile_block's; the tail returns 0 when a
  void body falls off its end.

  - prologue_correct: started from Pancake's call frame with the
    parameters bound, the declarations reach a state whose locals hold the
    VIR environment of the callee's parameters, extended with every other
    local at its type's zero (init_env), and declare every temporary
    (locals_rel, temps_ok, wt_env); VIR's own run starts from the
    parameters alone, and init_env contains it (ext).
  - exec_qexec: by induction on VIR's derivation (exec_strongind), every
    VIR run of a statement, block or loop is a qexec run (vir_qexecTheory)
    from any environment that contains its start, with calls through
    call_sim; and every VIR call of a function inside the translation
    satisfies call_sim (call_sim_holds): the callee's compiled body, run
    from the call frame, returns the word of the callee's VIR result, 0 for
    a void function, or stops at the fc_trap call when the callee traps.
    The induction is on the derivation, so it covers recursion of any depth
    (a VIR run that ends has a finite derivation).
  - compile_fun_correct: the same for a whole call, from the code table.
  - compile_block_correct, compile_block_trap, compile_block_return: the
    statement simulation of vir_to_pan_stmtTheory for VIR's own runs,
    calls included.

  Hypotheses, stated in the theorems: the function and every function it
  calls are inside the translation, with the signatures sig gives
  (code_rel: Pancake's code table holds them, compiled); variable and
  temporary names are apart (names_ok); fc_trap does not return
  (trap_stops); the arguments have the parameters' types.
*)
Theory vir_to_pan_fun
Ancestors
  virInts virSyntax virSemantics virTypeSafety vir_qexec vir_to_pan vir_to_pan_exp
  vir_to_pan_stmt panLang panSem panProps finite_map words integer_word asm integer
  ffi list
Libs
  wordsLib intLib

(* ------------------------------------------------------------------ *)
(* The prologue                                                         *)
(* ------------------------------------------------------------------ *)

(* The zero of a type: what `var 1 x = 0;` gives a local, read at x's type. *)
Definition zero_of_def:
  zero_of TBool = VBool F /\
  zero_of (TInt t) = VInt 0
End

(* The callee's environment once its locals are declared: its parameters'
   values, and every other variable of G at its type's zero. *)
Definition init_env_def:
  init_env (G : tenv) (s0 : env) =
    \x. case s0 x of SOME v => SOME v | NONE => OPTION_MAP zero_of (G x)
End

(* The locals after the declarations ds, from the call frame. *)
Definition frame_locals_def:
  frame_locals nu (ps : param list) vs ds =
    (FEMPTY |++ ZIP (MAP (\p. nu p.p_name) ps, MAP (\v. Val (enc v)) vs)) |++
    MAP (\d. (d, Val (0w : word64))) ds
End

Theorem enc_zero_of[simp]:
  enc (zero_of ty) = 0w
Proof
  Cases_on `ty` >> simp[zero_of_def, enc_def, i2w_0]
QED

Theorem zero_of_typed:
  wf_ty ty ==> has_type 64 (zero_of ty) ty
Proof
  Cases_on `ty` >> rw[zero_of_def, has_type_def, wf_ty_def, in_range_def, min_of_def, max_of_def] >>
  `1 <= 2 ** (width 64 i - 1) /\ 1 <= 2 ** width 64 i` by simp[arithmeticTheory.ONE_LE_EXP] >>
  intLib.ARITH_TAC
QED

Theorem flookup_zeros:
  !ds f k. FLOOKUP (f |++ MAP (\d. (d, Val w)) ds) k =
           if MEM k ds then SOME (Val w) else FLOOKUP f k
Proof
  Induct >> rw[FUPDATE_LIST_THM, FLOOKUP_UPDATE] >> gvs[]
QED

Theorem flookup_zip_notin:
  !ks vs f k. ~MEM k ks ==> FLOOKUP (f |++ ZIP (ks, vs)) k = FLOOKUP f k
Proof
  Induct >> Cases_on `vs` >> rw[FUPDATE_LIST_THM, FLOOKUP_UPDATE] >>
  fs[listTheory.ZIP_def, FUPDATE_LIST_THM, FLOOKUP_UPDATE]
QED

Theorem flookup_zip_el:
  !ks vs f i. ALL_DISTINCT ks /\ LENGTH ks = LENGTH vs /\ i < LENGTH ks ==>
              FLOOKUP (f |++ ZIP (ks, vs)) (EL i ks) = SOME (EL i vs)
Proof
  Induct >> Cases_on `vs` >> rw[] >>
  Cases_on `i` >> fs[FUPDATE_LIST_THM, flookup_zip_notin, FLOOKUP_UPDATE]
QED

(* Binding parameters to known arguments (bind_params): each parameter
   holds the argument at its position, and nothing else is bound. *)
Theorem bind_params_known:
  !ps s. bind_params w vals ps s ==>
    ALL_DISTINCT (MAP (\p. p.p_name) ps) /\
    (!p. MEM p ps ==> p.p_index < LENGTH vals /\ EL p.p_index vals <> NONE) ==>
    (!p. MEM p ps ==> s p.p_name = EL p.p_index vals) /\
    (!x. ~MEM x (MAP (\p. p.p_name) ps) ==> s x = NONE)
Proof
  ho_match_mp_tac bind_params_ind >> rw[upd_def, empty_env_def] >>
  gvs[oEL_THM, MEM_MAP] >> rw[] >> gvs[] >> metis_tac[]
QED

(* The declarations: the body runs from the frame's locals with every name
   of ds added as 0. *)
Theorem evaluate_decs:
  !ds (s : (64, 'ffi) panSem$state) r t.
    evaluate (c, s with locals := s.locals |++ MAP (\d. (d, Val 0w)) ds) = (r, t) ==>
    ?lc. evaluate (decs ds c, s) = (r, t with locals := lc)
Proof
  Induct >> rw[decs_def, FUPDATE_LIST_THM]
  >- (qexists_tac `t.locals` >> simp[]) >>
  simp[evaluate_def, panSemTheory.eval_def, shape_of_def, i2w_0] >>
  first_x_assum (qspec_then `s with locals := s.locals |+ (h, Val 0w)` mp_tac) >>
  simp[] >> strip_tac >> simp[] >> metis_tac[]
QED

(* The function prologue: from Pancake's call frame (the
   parameters bound to the arguments' words), the declarations reach the
   locals frame_locals, which hold init_env G s0 (the callee's parameters,
   and every other variable of G at its zero) and declare every temporary;
   init_env G s0 is well-typed and contains VIR's starting environment s0. *)
Theorem prologue_correct:
  names_ok nu tmp /\ params_ok ps /\
  (!p. MEM p ps ==> G p.p_name = SOME p.p_ty) /\
  (!x ty. G x = SOME ty ==> wf_ty ty) /\
  decls_ok nu tmp G ps N ds /\
  LIST_REL (\v ty. has_type 64 v ty) vs (MAP (\p. p.p_ty) ps) /\
  bind_params 64 (MAP SOME vs) ps s0 ==>
  ext s0 (init_env G s0) /\ wt_env 64 G (init_env G s0) /\
  locals_rel nu (init_env G s0) (frame_locals nu ps vs ds) /\
  temps_ok tmp N (frame_locals nu ps vs ds)
Proof
  strip_tac >>
  imp_res_tac LIST_REL_LENGTH >> fs[] >>
  drule bind_params_known >> impl_tac
  >- (fs[params_ok_def] >> rw[] >> fs[MEM_EL] >> rw[] >> gvs[EL_MAP]) >>
  strip_tac >>
  `!i. i < LENGTH ps ==> s0 (EL i ps).p_name = SOME (EL i vs)` by
    (rw[] >> `MEM (EL i ps) ps` by metis_tac[MEM_EL] >> res_tac >>
     fs[params_ok_def, EL_MAP]) >>
  `!i. i < LENGTH ps ==> has_type 64 (EL i vs) (EL i ps).p_ty` by
    (fs[LIST_REL_EL_EQN, EL_MAP]) >>
  `ALL_DISTINCT (MAP (\p. nu p.p_name) ps)` by
    (`MAP (\p. nu p.p_name) ps = MAP nu (MAP (\p. p.p_name) ps)` by
       simp[MAP_MAP_o, combinTheory.o_DEF] >>
     pop_assum SUBST1_TAC >> irule ALL_DISTINCT_MAP_INJ >>
     fs[params_ok_def, names_ok_def]) >>
  rpt conj_tac
  (* ext *)
  >- rw[ext_def, init_env_def]
  (* wt_env *)
  >- (rw[wt_env_def, init_env_def] >> Cases_on `s0 x` >> simp[]
      >- metis_tac[zero_of_typed] >>
      `MEM x (MAP (\p. p.p_name) ps)` by (CCONTR_TAC >> res_tac >> gvs[]) >>
      gvs[MEM_MAP, MEM_EL] >> rename1 `i < LENGTH ps` >>
      `G (EL i ps).p_name = SOME (EL i ps).p_ty` by metis_tac[MEM_EL] >>
      res_tac >> gvs[])
  (* locals_rel *)
  >- (rw[locals_rel_def, init_env_def, frame_locals_def, flookup_zeros] >>
      Cases_on `s0 x` >> gvs[]
      >- (fs[decls_ok_def] >> first_x_assum drule >> strip_tac >> simp[] >>
          gvs[MEM_MAP, MEM_EL] >> res_tac >> gvs[]) >>
      `MEM x (MAP (\p. p.p_name) ps)` by (CCONTR_TAC >> res_tac >> gvs[]) >>
      qpat_x_assum `MEM x _` (strip_assume_tac o SIMP_RULE (srw_ss()) [MEM_MAP, MEM_EL]) >>
      rename1 `i < LENGTH ps` >> gvs[] >>
      `~MEM (nu (EL i ps).p_name) ds` by (fs[decls_ok_def] >> metis_tac[MEM_EL]) >>
      res_tac >> gvs[] >>
      `nu (EL i ps).p_name = EL i (MAP (\p. nu p.p_name) ps)` by simp[EL_MAP] >>
      pop_assum SUBST1_TAC >>
      `Val (enc (EL i vs)) = EL i (MAP (\v. Val (enc v)) vs)` by simp[EL_MAP] >>
      pop_assum SUBST1_TAC >>
      irule flookup_zip_el >> simp[]) >>
  (* temps_ok *)
  rw[temps_ok_def, frame_locals_def, flookup_zeros] >> fs[decls_ok_def]
QED

(* ------------------------------------------------------------------ *)
(* Calls                                                                *)
(* ------------------------------------------------------------------ *)

(* A block that ends in a return on every path does not end normally. *)
Theorem qexec_ends_ret:
  (!s st s' out. qstmt Q w P f s st s' out ==> ends_ret_stmt st ==> out <> ONormal) /\
  (!s ss s' out. qblock Q w P f s ss s' out ==> ends_ret ss ==> out <> ONormal) /\
  (!s invs c body step s' out. qloop Q w P f s invs c body step s' out ==> T)
Proof
  ho_match_mp_tac qexec_ind >> rw[ends_ret_def] >>
  Cases_on `ss` >> gvs[ends_ret_def] >>
  qpat_x_assum `qblock _ _ _ _ _ [] _ _` (strip_assume_tac o ONCE_REWRITE_RULE[qexec_cases]) >>
  gvs[]
QED

Theorem body_result_eq:
  body_result g out r <=>
    (out = ONormal /\ ~g.f_returns_value /\ r = RRet NONE) \/
    (?v. out = OReturn v /\ r = RRet v) \/
    (?h. out = OHalt h /\ r = RHalt h)
Proof
  simp[Once body_result_cases] >> metis_tac[]
QED

(* The tail after a body's run: the Pancake result of the whole function
   body is what ret_rel relates to the VIR call's result. *)
Theorem body_tail:
  evaluate (c, s) = (r', (ps : (64, 'ffi) panSem$state) with <| locals := lc; clock := k |>) /\
  res_rel rt out r' /\ body_result g out r /\
  (g.f_returns_value <=> IS_SOME rt) /\ (out = ONormal ==> ~ends_ret bd) ==>
  ?res lc' k'.
    evaluate (Seq c (fun_tail g.f_returns_value bd), s) =
      (res, ps with <| locals := lc'; clock := k' |>) /\
    ret_rel rt r res
Proof
  rw[body_result_eq] >> gvs[res_rel_def]
  >- (simp[Once evaluate_def, fun_tail_def] >>
      qexists_tac `SOME (Return (Val 0w))` >> qexists_tac `FEMPTY` >> qexists_tac `k` >>
      simp[evaluate_def, panSemTheory.eval_def, i2w_0, empty_locals_def, ret_rel_def])
  >- (qexists_tac `r'` >> qexists_tac `lc` >> qexists_tac `k` >>
      Cases_on `v` >> gvs[res_rel_def, ret_rel_def] >> simp[Once evaluate_def]) >>
  qexists_tac `r'` >> qexists_tac `lc` >> qexists_tac `k` >>
  Cases_on `h` >> gvs[res_rel_def, ret_rel_def, trapped_def] >> simp[Once evaluate_def]
QED

val ext_fin_tac : tactic =
  rpt (FIRST [conj_tac, irule_at Any ext_upd, irule_at Any ext_bind_result,
              first_assum (irule_at Any)]) >> simp[] >> NO_TAC;

val qrules = map GEN_ALL (CONJUNCTS (SPEC_ALL qexec_rules));

(* The induction (by VIR's derivation, so through callees of any depth):
   every VIR run of a statement, block or loop is a qexec run whose calls
   satisfy call_sim, from any environment that contains its start; and
   every VIR call satisfies call_sim. The call case is the function
   prologue (prologue_correct) followed by the body's simulation
   (compile_qblock_correct) and the tail. *)
Theorem exec_qexec:
  (!f s st s' out. exec_stmt 64 P f s st s' out ==>
     !t. ext s t ==>
         ?t'. qstmt (call_sim (:'ffi) tmp nu sig P) 64 P f t st t' out /\ ext s' t') /\
  (!f s ss s' out. exec_block 64 P f s ss s' out ==>
     !t. ext s t ==>
         ?t'. qblock (call_sim (:'ffi) tmp nu sig P) 64 P f t ss t' out /\ ext s' t') /\
  (!f s invs c body step s' out. exec_loop 64 P f s invs c body step s' out ==>
     !t. ext s t ==>
         ?t'. qloop (call_sim (:'ffi) tmp nu sig P) 64 P f t invs c body step t' out /\
              ext s' t') /\
  (!g vals top r. call 64 P g vals top r ==> call_sim (:'ffi) tmp nu sig P g vals r)
Proof
  ho_match_mp_tac exec_strongind >> rpt conj_tac >> rpt gen_tac >> strip_tac >>
  TRY (rw[] >>
       rpt (first_x_assum (drule_then strip_assume_tac)) >>
       imp_res_tac eval_ext_ok >> imp_res_tac eval_ext_trap >> imp_res_tac clauses_ext_true >>
       imp_res_tac clauses_ext_halt >> imp_res_tac eval_args_ext >>
       imp_res_tac bind_dest_ext >>
       MAP_FIRST (fn th => irule_at (Pos hd) th >> ext_fin_tac) qrules >> NO_TAC)
  >| [(* a call that runs: the prologue, the body, the tail *)
      simp[call_sim_def] >> rpt strip_tac >>
      drule_all code_rel_lookup >> strip_tac >> gvs[] >>
      rename1 `decls_ok nu tmp G g.f_params N ds` >>
      rename1 `compile_block tmp nu 0 bd = SOME (c, N)` >>
      `ext s (init_env G s) /\ wt_env 64 G (init_env G s) /\
       locals_rel nu (init_env G s) (frame_locals nu g.f_params vs ds) /\
       temps_ok tmp N (frame_locals nu g.f_params vs ds)` by
        (irule prologue_correct >> simp[] >> metis_tac[]) >>
      first_x_assum drule >> strip_tac >>
      `out <> OHalt HAssume` by (strip_tac >> gvs[body_result_eq]) >>
      mp_tac (Q.INST [`ps` |-> `ps with locals := frame_locals nu g.f_params vs ds`,
                  `n` |-> `0`, `n'` |-> `N`, `f` |-> `g`, `s` |-> `init_env G s`,
                  `s'` |-> `t'`, `ss` |-> `bd`] compile_qblock_correct) >>
      impl_tac >- fs[] >> strip_tac >>
      fs[] >>
      `out = ONormal ==> ~ends_ret bd` by metis_tac[qexec_ends_ret] >>
      drule_all body_tail >> strip_tac >> gvs[] >>
      `MAP FST (MAP (\p. (nu p.p_name, One)) g.f_params) = MAP (\p. nu p.p_name) g.f_params` by
        simp[MAP_MAP_o, combinTheory.o_DEF] >>
      mp_tac (Q.INST [`c` |-> `Seq c (fun_tail (IS_SOME (rt : ty option)) bd)`] evaluate_decs) >>
      disch_then (qspecl_then [`ds`,
        `ps with <|locals := FEMPTY |++ ZIP (MAP (\p. nu p.p_name) g.f_params, MAP (\v. Val (enc v)) vs);
               clock := ck + ps.clock|>`, `res`, `ps with <|locals := lc'; clock := k'|>`] mp_tac) >>
      impl_tac >- (fs[frame_locals_def]) >> strip_tac >>
      qexists_tac `ck` >> qexists_tac `res` >> simp[] >> metis_tac[],
      (* a @requires that fails: not in the translation *)
      simp[call_sim_def] >> rpt strip_tac >>
      drule_all code_rel_lookup >> strip_tac >> gvs[clauses_def],
      (* a refined parameter's predicate that fails: excluded *)
      simp[call_sim_def]]
QED

(* ------------------------------------------------------------------ *)
(* The theorems, for VIR's own runs                                    *)
(* ------------------------------------------------------------------ *)

(* Every VIR call satisfies call_sim. *)
Theorem call_sim_holds:
  call 64 P g vals tp r ==> call_sim (:'ffi) tmp nu sig P g vals r
Proof
  metis_tac[exec_qexec]
QED

(* A call to a function inside the translation: if VIR calls g on
   the argument values vs (of g's parameter types) with result r (a
   value, none, or a trap; not a false assumption), then the Pancake code
   table holds g's compiled function, and its body, run from the call
   frame Pancake builds (each parameter bound to its argument's word),
   given enough clock, returns the word of r's value (0 when g returns
   none) or stops at the fc_trap call when r is a trap, changing only
   locals and clock. *)
Theorem compile_fun_correct:
  call 64 P g (MAP SOME vs) tp r /\ r <> RHalt HAssume /\
  names_ok nu tmp /\ find_func P g.f_name = SOME g /\ sig g.f_name = SOME (tys, rt) /\
  code_rel tmp nu sig P (ps : (64, 'ffi) panSem$state).code /\ trap_stops ps.ffi /\
  LIST_REL (\v ty. has_type 64 v ty) vs tys ==>
  ?prm body ck res lc k.
    FLOOKUP ps.code (fun_name g.f_name) = SOME (prm, body, One) /\
    evaluate (body, ps with <| locals := FEMPTY |++ ZIP (MAP FST prm, MAP (\v. Val (enc v)) vs);
                               clock := ps.clock + ck |>) =
      (res, ps with <| locals := lc; clock := k |>) /\
    ret_rel rt r res
Proof
  strip_tac >> drule_all code_rel_lookup >> strip_tac >>
  drule call_sim_holds >> simp[call_sim_def] >>
  disch_then (qspecl_then [`tmp`, `sig`, `nu`, `ps`, `vs`, `tys`, `rt`] mp_tac) >>
  gvs[] >> strip_tac >> qexists_tac `ck` >> qexists_tac `res` >> simp[] >> metis_tac[]
QED

Theorem locals_rel_ext:
  ext s t /\ locals_rel nu t lc ==> locals_rel nu s lc
Proof
  rw[ext_def, locals_rel_def]
QED

(* The statement simulation of vir_to_pan_stmtTheory, for VIR's own runs,
   calls included: if VIR runs the block from s to s' with outcome out
   (not a false assumption), the compiled code, from a state whose locals
   hold s and declare the temporaries and whose code table holds the
   functions sig names (code_rel), ends, given enough clock, with the
   result res_rel relates to out (the fc_trap call for a trap, the
   value's word for a return), changing only locals and clock; on a
   normal end, a break or a continue, the locals hold s'. *)
Theorem compile_block_correct:
  names_ok nu tmp /\ f.f_ensures = [] /\
  exec_block 64 P f s ss s' out /\ out <> OHalt HAssume /\
  compile_block tmp nu n ss = SOME (c, n') /\ block_ok sig G rt ss /\ wt_env 64 G s /\
  locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n' <= N /\ trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code ==>
  ?ck r lc k.
    evaluate (c, ps with clock := ps.clock + ck) =
      (r, ps with <| locals := lc; clock := k |>) /\
    res_rel rt out r /\
    (r = NONE \/ r = SOME Break \/ r = SOME Continue ==>
       locals_rel nu s' lc /\ temps_ok tmp N lc)
Proof
  strip_tac >>
  `?t'. qblock (call_sim (:'ffi) tmp nu sig P) 64 P f s ss t' out /\ ext s' t'` by
    metis_tac[exec_qexec, ext_refl] >>
  drule_at (Pos (el 3)) compile_qblock_correct >> simp[] >>
  disch_then drule_all >> strip_tac >> metis_tac[locals_rel_ext]
QED

(* In particular, a trap in VIR is the fc_trap call in Pancake, and a
   return of v is a Pancake Return of v's word. *)
Theorem compile_block_trap:
  names_ok nu tmp /\ f.f_ensures = [] /\
  exec_block 64 P f s ss s' (OHalt HTrap) /\
  compile_block tmp nu n ss = SOME (c, n') /\ block_ok sig G rt ss /\ wt_env 64 G s /\
  locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n' <= N /\ trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code ==>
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
  compile_block tmp nu n ss = SOME (c, n') /\ block_ok sig G rt ss /\ wt_env 64 G s /\
  locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n' <= N /\ trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code ==>
  ?ck t. evaluate (c, ps with clock := ps.clock + ck) = (SOME (Return (Val (enc v))), t)
Proof
  strip_tac >> drule_at (Pos (el 3)) compile_block_correct >> simp[] >>
  disch_then drule_all >> rw[res_rel_def] >> metis_tac[]
QED
