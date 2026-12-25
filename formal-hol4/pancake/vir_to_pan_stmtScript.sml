(*
  The translation of VIR statements to Pancake, and its correctness
  (#234, M2b; calls since M2c).

  compile_stmt and compile_block transcribe what
  crates/fastc/src/pancake/mod.rs (FnEmit::stmt, FnEmit::call, FnEmit::lp,
  FnEmit::ret) emits for a function without contracts: assignment and
  evaluation of an expression (through compile_exp, vir_to_pan_expTheory),
  if, return, while in VIR's loop form (condition, body, step; with no
  @invariant and without the flag the backend adds when a body that
  continues has a step), break, continue, assumptions (facts: nothing is
  emitted), operation checks (the operation checks itself), and calls to
  compiled functions (each argument's statements, the argument made an
  atom, then `f_callee(xs)` or `v = f_callee(xs)`). Every other statement
  (@assert, ghost code, bounds checks) is NONE: not covered yet. compile_fun
  is a whole function: parameters, declarations, body, tail.

  compile_stmt_correct is a forward simulation from VIR's big-step
  semantics to Pancake's (panSem.evaluate): a run of a statement, block or
  loop to an outcome other than a false assumption is matched, with enough
  clock, by the compiled code ending with the corresponding result
  (res_rel): a normal end, a break, a continue, a return of the value's
  word, or the call of the fc_trap FFI when VIR traps. It is stated for
  vir_qexecTheory's runs, in which a call takes its result from call_sim
  (the callee's compiled body ends the same way); vir_to_pan_funTheory
  proves call_sim of every VIR call and states the simulation for VIR's
  own runs (compile_block_correct).

  What is assumed of the Pancake state (the function prologue establishes
  it, vir_to_pan_funTheory.prologue_correct): its locals hold the VIR
  environment's values (locals_rel) and declare every temporary the
  translation uses (temps_ok); the names of variables and temporaries are
  apart (names_ok); fc_trap does not return (trap_stops; its C stub
  exits); the code table holds every function a call reaches, compiled
  (code_rel). The program is well-typed in a type environment G that the
  VIR environment matches (stmt_ok, wt_env), with the callees' signatures
  sig and the function's result type rt.
*)
Theory vir_to_pan_stmt
Ancestors
  virInts virSyntax virSemantics virTypeSafety vir_qexec vir_to_pan vir_to_pan_exp
  panLang panSem panProps finite_map words integer_word asm integer ffi list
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

(* The Pancake name of the function VIR calls callee (pancake/mod.rs:
   f_<mangled name>). *)
Definition fun_name_def:
  fun_name (callee : string) = implode (STRCAT "f_" callee)
End

Theorem fun_name_11[simp]:
  fun_name a = fun_name b <=> a = b
Proof
  simp[fun_name_def]
QED

(* A call's arguments, left to right: each one's statements, then its value
   made an atom (FnEmit::call). An argument VIR does not model is not
   covered. *)
Definition compile_args_def:
  (compile_args tmp nu n [] = SOME (Skip, [], n)) /\
  (compile_args tmp nu n (NONE :: rest) = NONE) /\
  (compile_args tmp nu n (SOME e :: rest) =
     case compile_exp tmp nu n e of
       NONE => NONE
     | SOME (pe, p, n1) =>
         (case atomize tmp n1 p of
            (pa, x, n2) =>
              (case compile_args tmp nu n2 rest of
                 NONE => NONE
               | SOME (pr, xs, n3) => SOME (Seq pe (Seq pa pr), x :: xs, n3))))
End

(* The call itself: `f_callee(xs);`, or `v = f_callee(xs);` into the
   destination's local. *)
Definition call_prog_def:
  call_prog nu callee xs dest =
    case dest of
      NONE => Call (SOME (NONE, NONE)) (fun_name callee) xs
    | SOME (x, ty) => Call (SOME (SOME (Local, nu x), NONE)) (fun_name callee) xs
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
  (compile_stmt tmp nu n (SCall callee args dest) =
     case compile_args tmp nu n args of
       SOME (pa, xs, n1) => SOME (Seq pa (call_prog nu callee xs dest), n1)
     | NONE => NONE) /\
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

(* A call's destination (none, or a local of the callee's result type).
   sig gives each callee's parameter types and result type (NONE: void). *)
Definition dest_ok_def:
  dest_ok G (crt : ty option) dest <=>
    case dest of NONE => T | SOME (x, ty) => G x = SOME ty /\ crt = SOME ty
End

(* Every expression of a statement is well-typed (in the function's
   variable types G) with VIR's integer types, an assignment's value has
   its variable's type, a return gives a value of the function's result
   type rt (none for a void function), and a call passes, for each of the
   callee's parameters, a modelled argument of its type (sig). *)
Definition stmt_ok_def:
  (stmt_ok sig G rt (SAssign x e) <=> ?ty. G x = SOME ty /\ wt_expr 64 G e ty /\ ints_ok e) /\
  (stmt_ok sig G rt (SEval e) <=> ?ty. wt_expr 64 G e ty /\ ints_ok e) /\
  (stmt_ok sig G rt (SIf c a b) <=>
     wt_expr 64 G c TBool /\ ints_ok c /\ block_ok sig G rt a /\ block_ok sig G rt b) /\
  (stmt_ok sig G rt (SReturn NONE) <=> rt = NONE) /\
  (stmt_ok sig G rt (SReturn (SOME e)) <=>
     ?ty. rt = SOME ty /\ wt_expr 64 G e ty /\ ints_ok e) /\
  (stmt_ok sig G rt (SCall callee args dest) <=>
     ?tys crt. sig callee = SOME (tys, crt) /\
       LIST_REL (\a ty. ?e. a = SOME e /\ wt_expr 64 G e ty /\ ints_ok e) args tys /\
       dest_ok G crt dest) /\
  (stmt_ok sig G rt (SLoop invs hv c body step) <=>
     wt_expr 64 G c TBool /\ ints_ok c /\ block_ok sig G rt body /\ block_ok sig G rt step) /\
  (stmt_ok sig G rt _ <=> T) /\
  (block_ok sig G rt [] <=> T) /\
  (block_ok sig G rt (s :: ss) <=> stmt_ok sig G rt s /\ block_ok sig G rt ss)
End

(* How a VIR outcome shows in Pancake: a normal end, a break, a continue,
   a return of the value's word (0 for none), or the trap's FFI call. A
   returned value has the function's result type rt. *)
Definition res_rel_def:
  (res_rel rt ONormal (r : 64 panSem$result option) <=> r = NONE) /\
  (res_rel rt OBreak r <=> r = SOME panSem$Break) /\
  (res_rel rt OContinue r <=> r = SOME panSem$Continue) /\
  (res_rel rt (OReturn NONE) r <=> rt = NONE /\ r = SOME (panSem$Return (Val 0w))) /\
  (res_rel rt (OReturn (SOME v)) r <=>
     (?ty. rt = SOME ty /\ has_type 64 v ty) /\ r = SOME (panSem$Return (Val (enc v)))) /\
  (res_rel rt (OHalt HTrap) r <=> trapped r) /\
  (res_rel rt (OHalt HContract) r <=> F) /\
  (res_rel rt (OHalt HAssume) r <=> F)
End
(* ------------------------------------------------------------------ *)
(* Functions: what the backend emits for one, and what a call relies on *)
(* ------------------------------------------------------------------ *)

(* `var 1 d = 0;` for each name in ds, around c (FnEmit::emit declares
   every local and temporary before the body, in order of first use). *)
Definition decs_def:
  decs [] c = c /\
  decs (d :: ds) c = Dec d One (panLang$Const 0) (decs ds c)
End

(* Does every path through a block end in a return, syntactically
   (pancake/mod.rs, ends_in_return)? *)
Definition ends_ret_def:
  (ends_ret_stmt (SReturn _) = T) /\
  (ends_ret_stmt (SIf c a b) = (ends_ret a /\ ends_ret b)) /\
  (ends_ret_stmt _ = F) /\
  (ends_ret [] = F) /\
  (ends_ret [s] = ends_ret_stmt s) /\
  (ends_ret (s1 :: s2 :: ss) = ends_ret (s2 :: ss))
End

(* After a body that may fall off its end: `return 0;`, after the trap's
   call when the function returns a value (FnEmit::emit). *)
Definition fun_tail_def:
  fun_tail rv body =
    if ends_ret body then Skip
    else if rv then Seq trap (Return (panLang$Const 0))
    else Return (panLang$Const 0)
End

(* A function as the backend emits it, for the declarations ds (its
   locals and temporaries): `fun 1 f_name(1 v_p, ...) { var ...; body;
   tail }`, as an entry of Pancake's code table (parameters with their
   shapes, body, result shape). A function with a @requires or an
   @ensures is not covered (contract checks call the FFI with memory). *)
Definition compile_fun_def:
  compile_fun tmp nu ds (g : func) =
    if g.f_requires <> [] \/ g.f_ensures <> [] then NONE else
    case g.f_body of
      NONE => NONE
    | SOME body =>
      case compile_block tmp nu 0 body of
        NONE => NONE
      | SOME (c, N) =>
          SOME (MAP (\p. (nu p.p_name, One)) g.f_params,
                decs ds (Seq c (fun_tail g.f_returns_value body)), One)
End

(* Every parameter is modelled, at its own position, under its own name. *)
Definition params_ok_def:
  params_ok (ps : param list) <=>
    ALL_DISTINCT (MAP (\p. p.p_name) ps) /\
    !i. i < LENGTH ps ==> (EL i ps).p_index = i
End

(* The declarations cover every variable of G that is not a parameter and
   every temporary the body uses, and redeclare no parameter. *)
Definition decls_ok_def:
  decls_ok nu (tmp : num -> mlstring) G (ps : param list) (N : num) ds <=>
    (!x ty. G x = SOME ty ==> MEM x (MAP (\p. p.p_name) ps) \/ MEM (nu x) ds) /\
    (!m. m < N ==> MEM (tmp m) ds) /\
    (!p. MEM p ps ==> ~MEM (nu p.p_name) ds)
End

(* A function inside the proven translation, and entry its code: sig gives
   its parameter types and result type (rt; NONE when it returns no
   value); its body is well-typed in variable types G that give each
   parameter its type; entry is what compile_fun emits for it. *)
Definition fun_ok_def:
  fun_ok tmp nu sig (g : func) entry <=>
    ?tys rt body G ds c N.
      sig g.f_name = SOME (tys, rt) /\
      g.f_body = SOME body /\ g.f_requires = [] /\ g.f_ensures = [] /\
      (g.f_returns_value <=> IS_SOME rt) /\
      tys = MAP (\p. p.p_ty) g.f_params /\ params_ok g.f_params /\
      (!p. MEM p g.f_params ==> G p.p_name = SOME p.p_ty) /\
      (!x ty. G x = SOME ty ==> wf_ty ty) /\
      block_ok sig G rt body /\
      compile_block tmp nu 0 body = SOME (c, N) /\
      decls_ok nu tmp G g.f_params N ds /\
      entry = compile_fun tmp nu ds g
End

(* Pancake's code table holds, for every function sig names, the compiled
   function, and that function is inside the proven translation. *)
Definition code_rel_def:
  code_rel tmp nu sig P
      (code : mlstring |-> ((mlstring # shape) list # panLang$prog # shape)) <=>
    !name tys rt. sig name = SOME (tys, rt) ==>
      ?g. find_func P name = SOME g /\ fun_ok tmp nu sig g (FLOOKUP code (fun_name name))
End

(* How a VIR call's result shows as the result of the callee's Pancake
   body: a return of the value's word (of the result type), a return of 0
   for a void function, or the trap's FFI call. *)
Definition ret_rel_def:
  (ret_rel rt (RRet NONE) (r : 64 panSem$result option) <=>
     rt = NONE /\ r = SOME (Return (Val 0w))) /\
  (ret_rel rt (RRet (SOME v)) r <=>
     (?ty. rt = SOME ty /\ has_type 64 v ty) /\ r = SOME (Return (Val (enc v)))) /\
  (ret_rel rt (RHalt h) r <=> h = HTrap /\ trapped r)
End

(* The property of a VIR call that the statement simulation relies on (the
   Q of vir_qexecTheory): run from the call frame Pancake builds (the
   parameters bound to the arguments' words), with enough clock, the
   callee's compiled body ends as ret_rel says, changing only locals and
   clock. vir_to_pan_funTheory.call_sim_holds proves it of every VIR call
   of a function inside the translation. *)
Definition call_sim_def:
  call_sim (ffi : 'ffi itself) tmp nu sig P (g : func) vals r <=>
    !(ps : (64, 'ffi) panSem$state) vs tys rt prm body sh.
      names_ok nu tmp /\ find_func P g.f_name = SOME g /\
      sig g.f_name = SOME (tys, rt) /\
      code_rel tmp nu sig P ps.code /\ trap_stops ps.ffi /\
      vals = MAP SOME vs /\ LIST_REL (\v ty. has_type 64 v ty) vs tys /\
      FLOOKUP ps.code (fun_name g.f_name) = SOME (prm, body, sh) /\
      r <> RHalt HAssume ==>
      ?ck res lc k.
        evaluate (body, ps with <| locals := FEMPTY |++ ZIP (MAP FST prm, MAP (\v. Val (enc v)) vs);
                                   clock := ps.clock + ck |>) =
          (res, ps with <| locals := lc; clock := k |>) /\
        ret_rel rt r res
End

Theorem find_func_name:
  !P name g. find_func P name = SOME g ==> g.f_name = name
Proof
  Induct >> rw[find_func_def] >> metis_tac[]
QED

(* In a function sig names, a call reaches a compiled function: find_func
   finds it, it has a body, and the code table holds what compile_fun
   emits for it. *)
Theorem code_rel_lookup:
  code_rel tmp nu sig P code /\ sig callee = SOME (tys, rt) ==>
  ?g body G ds c N.
    find_func P callee = SOME g /\ g.f_name = callee /\ g.f_body = SOME body /\
    g.f_requires = [] /\ g.f_ensures = [] /\
    (g.f_returns_value <=> IS_SOME rt) /\
    tys = MAP (\p. p.p_ty) g.f_params /\ params_ok g.f_params /\
    (!p. MEM p g.f_params ==> G p.p_name = SOME p.p_ty) /\
    (!x ty. G x = SOME ty ==> wf_ty ty) /\
    block_ok sig G rt body /\ compile_block tmp nu 0 body = SOME (c, N) /\
    decls_ok nu tmp G g.f_params N ds /\
    FLOOKUP code (fun_name callee) =
      SOME (MAP (\p. (nu p.p_name, One)) g.f_params,
            decs ds (Seq c (fun_tail g.f_returns_value body)), One)
Proof
  rw[code_rel_def] >> first_x_assum drule >> strip_tac >>
  imp_res_tac find_func_name >> gvs[fun_ok_def] >>
  qexists_tac `G` >> qexists_tac `ds` >> rpt conj_tac >> TRY (first_assum ACCEPT_TAC) >>
  simp[compile_fun_def]
QED

Definition loops_ok_def:
  (loops_ok_stmt (SIf c a b) = (loops_ok a /\ loops_ok b)) /\
  (loops_ok_stmt (SLoop invs hv c body step) =
     (~breaks step /\ ~conts step /\ loops_ok body /\ loops_ok step)) /\
  (loops_ok_stmt _ = T) /\
  (loops_ok [] = T) /\
  (loops_ok (s :: ss) = (loops_ok_stmt s /\ loops_ok ss))
End

Theorem compile_args_mono:
  !args n pa xs n'. compile_args tmp nu n args = SOME (pa, xs, n') ==> n <= n'
Proof
  Induct >> TRY (Cases_on `h`) >> rw[compile_args_def] >>
  gvs[AllCaseEqs()] >>
  imp_res_tac compile_exp_mono >> imp_res_tac atomize_mono >> res_tac >> simp[]
QED

Theorem compile_stmt_mono:
  (!tmp nu n st c n'. compile_stmt tmp nu n st = SOME (c, n') ==> n <= n' /\ loops_ok_stmt st) /\
  (!tmp nu n ss c n'. compile_block tmp nu n ss = SOME (c, n') ==> n <= n' /\ loops_ok ss)
Proof
  ho_match_mp_tac compile_stmt_ind >> rpt conj_tac >> rpt gen_tac >> strip_tac >>
  rpt gen_tac >> strip_tac >> pop_assum mp_tac >> simp[Once compile_stmt_def] >>
  rpt (BasicProvers.TOP_CASE_TAC >> gvs[]) >> rw[] >> gvs[loops_ok_def] >>
  imp_res_tac compile_exp_mono >> imp_res_tac atomize_mono >>
  imp_res_tac compile_args_mono >> res_tac >> simp[]
QED

Theorem exec_jumps:
  (!s st s' out. qstmt Q w P f s st s' out ==>
     loops_ok_stmt st ==>
     (out = OBreak ==> brk_stmt st) /\ (out = OContinue ==> cont_stmt st)) /\
  (!s ss s' out. qblock Q w P f s ss s' out ==>
     loops_ok ss ==> (out = OBreak ==> breaks ss) /\ (out = OContinue ==> conts ss)) /\
  (!s invs c body step s' out. qloop Q w P f s invs c body step s' out ==>
     loops_ok body /\ loops_ok step /\ ~breaks step /\ ~conts step ==>
     out <> OBreak /\ out <> OContinue)
Proof
  ho_match_mp_tac qexec_ind >> rw[jumps_def, conts_def, loops_ok_def] >> gvs[]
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
  res_rel rt out (NONE : 64 panSem$result option) <=> out = ONormal
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def])
QED

Theorem res_rel_timeout:
  res_rel rt out r ==> r <> SOME TimeOut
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
  res_rel rt out r /\ out <> OBreak /\ out <> OContinue ==>
  r <> SOME Break /\ r <> SOME Continue
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def]) >> rw[] >> simp[]
QED

Theorem res_rel_break:
  res_rel rt out (SOME Break : 64 panSem$result option) <=> out = OBreak
Proof
  Cases_on `out` >> simp[res_rel_def] >>
  TRY (Cases_on `o'` >> simp[res_rel_def]) >>
  TRY (Cases_on `h` >> simp[res_rel_def, trapped_def])
QED

Theorem res_rel_continue:
  res_rel rt out (SOME Continue : 64 panSem$result option) <=> out = OContinue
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
  qblock Q w P f s [] s' out ==> s' = s /\ out = ONormal
Proof
  simp[Once qexec_cases]
QED
Theorem evaluate_seq_some:
  evaluate (c1, s) = (SOME r, s1) ==> evaluate (Seq c1 c2, s) = (SOME r, s1)
Proof
  simp[evaluate_def]
QED
Theorem res_rel_stop:
  res_rel rt out r /\ ((?v. out = OReturn v) \/ (?h. out = OHalt h)) ==>
  ?r0. r = SOME r0 /\ r0 <> Break /\ r0 <> Continue
Proof
  rw[] >> TRY (Cases_on `v`) >> TRY (Cases_on `h`) >> fs[res_rel_def, trapped_def]
QED


(* ------------------------------------------------------------------ *)
(* Calls                                                                *)
(* ------------------------------------------------------------------ *)


Theorem eval_args_some:
  (eval_args w s (SOME e :: rest) (AOk vals) <=>
     ?v vs. eval w s e = EOk v /\ eval_args w s rest (AOk vs) /\ vals = SOME v :: vs) /\
  (eval_args w s (SOME e :: rest) (AHalt h) <=>
     (?v. eval w s e = EOk v /\ eval_args w s rest (AHalt h)) \/
     (eval w s e = ETrap /\ h = HTrap)) /\
  (eval_args w s [] r <=> r = AOk [])
Proof
  rpt conj_tac >> simp[Once eval_args_cases] >> metis_tac[]
QED

(* The arguments' statements: when VIR evaluates every argument, they run
   to the end, change only temporaries from n on, and leave the atoms xs
   evaluating to the arguments' words (still after later changes to
   temporaries from n' on); when an argument traps, they stop at the
   fc_trap call. *)
Theorem compile_args_correct:
  !args tys n pa xs n' (ps : (64, 'ffi) panSem$state).
    compile_args tmp nu n args = SOME (pa, xs, n') /\ names_ok nu tmp /\
    LIST_REL (\a ty. ?e. a = SOME e /\ wt_expr 64 G e ty /\ ints_ok e) args tys /\
    wt_env 64 G sg /\ locals_rel nu sg ps.locals /\ temps_ok tmp N ps.locals /\
    n' <= N /\ trap_stops ps.ffi ==>
    (!vals. eval_args 64 sg args (AOk vals) ==>
       ?vs lc. vals = MAP SOME vs /\ LIST_REL (\v ty. has_type 64 v ty) vs tys /\
         evaluate (pa, ps) = (NONE, ps with locals := lc) /\
         frame tmp n ps.locals lc /\ temps_ok tmp N lc /\
         !lc'. frame tmp n' lc lc' ==>
           OPT_MMAP (eval (ps with locals := lc')) xs = SOME (MAP (\v. Val (enc v)) vs)) /\
    (!h. eval_args 64 sg args (AHalt h) ==>
       h = HTrap /\ ?r. evaluate (pa, ps) = (r, ps with locals := FEMPTY) /\ trapped r)
Proof
  Induct >> rpt gen_tac >> strip_tac
  >- (gvs[compile_args_def, eval_args_some, evaluate_def] >>
      qexists_tac `ps.locals` >> simp[]) >>
  gvs[] >> qpat_x_assum `compile_args _ _ _ _ = _` mp_tac >>
  simp[compile_args_def] >> rpt (BasicProvers.TOP_CASE_TAC >> gvs[]) >> strip_tac >>
  gvs[eval_args_some] >>
  rename1 `compile_exp tmp nu n e = SOME (pe, p, n1)` >>
  rename1 `atomize tmp n1 p = (pq, x, n2)` >>
  rename1 `compile_args tmp nu n2 args = SOME (pr, xs, n')` >>
  imp_res_tac compile_args_mono >> imp_res_tac atomize_mono >>
  imp_res_tac compile_exp_mono >>
  `n1 <= N` by decide_tac >>
  drule_all compile_exp_correct >> strip_tac >> rpt strip_tac >> gvs[]
  (* every argument evaluates *)
  >- (qpat_assum `atomize _ _ _ = _` (fn th => mp_tac (MATCH_MP atomize_correct_alt th)) >>
      disch_then (qspecl_then [`nu`, `N`, `ps with locals := lc`, `enc v`] mp_tac) >>
      impl_tac >- fs[] >> strip_tac >> fs[] >>
      rename1 `frame tmp n1 lc lc2` >>
      `frame tmp n ps.locals lc2` by metis_tac[frame_trans] >>
      `locals_rel nu sg lc2` by metis_tac[frame_locals_rel] >>
      first_x_assum (qspecl_then [`ys`, `n2`, `pr`, `xs`, `n'`, `ps with locals := lc2`] mp_tac) >>
      impl_tac >- fs[] >> strip_tac >>
      first_x_assum drule >> strip_tac >> gvs[] >>
      `n <= n2` by decide_tac >>
      qexists_tac `v :: vs'` >> qexists_tac `lc'` >> simp[] >> rpt conj_tac
      >- metis_tac[eval_ok_typed]
      >- (irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
          irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc2` >> simp[])
      >- metis_tac[frame_trans]
      >- (rpt strip_tac >>
          `frame tmp n2 lc2 lc''` by metis_tac[frame_trans] >> res_tac >> simp[])) >>
  (* the first argument traps *)
  TRY (qexists_tac `r` >> simp[] >> irule evaluate_seq_stop >> fs[trapped_not_none] >>
       NO_TAC) >>
  (* a later argument traps *)
  qpat_assum `atomize _ _ _ = _` (fn th => mp_tac (MATCH_MP atomize_correct_alt th)) >>
  disch_then (qspecl_then [`nu`, `N`, `ps with locals := lc`, `enc v`] mp_tac) >>
  impl_tac >- fs[] >> strip_tac >> fs[] >>
  rename1 `frame tmp n1 lc lc2` >>
  `frame tmp n ps.locals lc2` by metis_tac[frame_trans] >>
  `locals_rel nu sg lc2` by metis_tac[frame_locals_rel] >>
  first_x_assum (qspecl_then [`ys`, `n2`, `pr`, `xs`, `n'`, `ps with locals := lc2`] mp_tac) >>
  impl_tac >- fs[] >> strip_tac >>
  first_x_assum drule >> strip_tac >> gvs[] >>
  qexists_tac `r` >> simp[] >>
  irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
  irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc2` >> simp[]
QED

Theorem eval_clock_locals_fun:
  eval ((ps : ('a, 'b) panSem$state) with <| locals := lc; clock := k |>) =
  eval (ps with locals := lc)
Proof
  simp[FUN_EQ_THM, eval_clock_locals]
QED

(* A Pancake call of a function whose body, run from the call frame,
   returns a word or stops at the fc_trap call. *)
Theorem evaluate_call:
  OPT_MMAP (eval (s : (64, 'ffi) panSem$state)) xs = SOME (MAP (\w. Val w) ws) /\
  FLOOKUP s.code fname = SOME (prm, body, One) /\
  ALL_DISTINCT (MAP FST prm) /\ EVERY (\p. SND p = One) prm /\ LENGTH prm = LENGTH ws /\
  s.clock <> 0 /\
  evaluate (body, s with <| locals := FEMPTY |++ ZIP (MAP FST prm, MAP (\w. Val w) ws);
                            clock := s.clock - 1 |>) = (res, st) ==>
  (!w. res = SOME (Return (Val w)) ==>
     evaluate (Call (SOME (NONE, NONE)) fname xs, s) = (NONE, st with locals := s.locals) /\
     !v w0. FLOOKUP s.locals v = SOME (Val w0) ==>
       evaluate (Call (SOME (SOME (Local, v), NONE)) fname xs, s) =
         (NONE, st with locals := s.locals |+ (v, Val w))) /\
  (trapped res ==> !ct. evaluate (Call ct fname xs, s) = (res, st with locals := FEMPTY))
Proof
  strip_tac >>
  `lookup_code s.code fname (MAP (\w. Val w) ws) =
     SOME (body, FEMPTY |++ ZIP (MAP FST prm, MAP (\w. Val w) ws), One)` by
    (simp[lookup_code_def] >> fs[LIST_REL_EL_EQN, EL_MAP, shape_of_def, EVERY_EL]) >>
  `dec_clock s with locals := FEMPTY |++ ZIP (MAP FST prm, MAP (\w. Val w) ws) =
   s with <| locals := FEMPTY |++ ZIP (MAP FST prm, MAP (\w. Val w) ws); clock := s.clock - 1 |>` by
    simp[dec_clock_def, panSemTheory.state_component_equality] >>
  rpt strip_tac >> simp[evaluate_def] >>
  gvs[shape_of_def, is_valid_value_def, set_var_def, trapped_def, empty_locals_def]
QED

(* A call to a function inside the translation, whose VIR result r the
   callee's compiled body matches (call_sim): the arguments' statements
   and the Pancake call end, given enough clock, with the trap's FFI call
   when VIR's callee traps, and otherwise normally, with the destination's
   local holding the result's word. *)
Theorem call_step:
  names_ok nu tmp /\ compile_args tmp nu n args = SOME (pa, xs, n1) /\
  sig callee = SOME (tys, crt) /\
  LIST_REL (\a ty. ?e. a = SOME e /\ wt_expr 64 G e ty /\ ints_ok e) args tys /\
  dest_ok G crt dest /\
  wt_env 64 G s /\ locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\
  temps_ok tmp N ps.locals /\ n1 <= N /\ trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code /\
  eval_args 64 s args (AOk vals) /\ find_func P callee = SOME g /\
  call_sim (:'ffi) tmp nu sig P g vals r /\ r <> RHalt HAssume ==>
  ?ck res lc k.
    evaluate (Seq pa (call_prog nu callee xs dest), ps with clock := ps.clock + ck) =
      (res, ps with <| locals := lc; clock := k |>) /\
    (!h. r = RHalt h ==> h = HTrap /\ trapped res) /\
    (!rv s'. r = RRet rv /\ bind_dest 64 s dest rv s' ==>
       res = NONE /\ locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s')
Proof
  (strip_tac >>
  drule_all compile_args_correct >> strip_tac >>
  first_x_assum drule >> strip_tac >> gvs[] >>
  drule_all code_rel_lookup >> strip_tac >> gvs[] >>
  qpat_x_assum `call_sim _ _ _ _ _ _ _ _` (mp_tac o SIMP_RULE std_ss [call_sim_def]) >>
  disch_then (qspecl_then [`ps`, `vs`, `MAP (\p. p.p_ty) g.f_params`, `crt`,
     `MAP (\p. (nu p.p_name, One)) g.f_params`,
     `decs ds (Seq c (fun_tail g.f_returns_value body))`, `One`] mp_tac) >>
  impl_tac >- simp[] >> strip_tac) >>
  (`evaluate (pa, ps with clock := ck + 1 + ps.clock) =
     (NONE, ps with <|locals := lc; clock := ck + 1 + ps.clock|>)` by
    (qpat_x_assum `evaluate (pa, ps) = _` assume_tac >>
     drule evaluate_add_clock_eq >> simp[] >> disch_then (qspec_then `ck + 1` mp_tac) >>
     simp[]) >>
  mp_tac (Q.SPECL [`ps with <|locals := lc; clock := ck + 1 + ps.clock|>`, `xs`, `MAP enc vs`,
     `fun_name g.f_name`, `MAP (\p. (nu p.p_name,One)) g.f_params`,
     `decs ds (Seq c (fun_tail g.f_returns_value body))`, `res`,
     `ps with <|locals := lc'; clock := k|>`]
     (Q.GENL [`s`,`xs`,`ws`,`fname`,`prm`,`body`,`res`,`st`] evaluate_call)) >>
  impl_tac
  >- (imp_res_tac LIST_REL_LENGTH >>
      fs[eval_clock_locals_fun, MAP_MAP_o, combinTheory.o_DEF, EVERY_MAP] >>
      fs[params_ok_def, names_ok_def] >> conj_tac
      >- (`MAP (\p. nu p.p_name) g.f_params = MAP nu (MAP (\p. p.p_name) g.f_params)` by
            simp[MAP_MAP_o, combinTheory.o_DEF] >>
          pop_assum SUBST1_TAC >> irule ALL_DISTINCT_MAP_INJ >> simp[]) >>
      qpat_x_assum `evaluate (decs _ _, _) = _` mp_tac >>
      simp[MAP_MAP_o, combinTheory.o_DEF]) >>
  strip_tac) >>
  (fs[] >> `locals_rel nu s lc` by metis_tac[frame_locals_rel] >>
  qexists_tac `ck + 1` >> simp[] >>
  Cases_on `r` >> gvs[ret_rel_def]
  >- (Cases_on `dest`
      >- (Cases_on `o'` >> gvs[ret_rel_def, call_prog_def] >>
          qexists_tac `NONE` >> qexists_tac `lc` >> qexists_tac `k` >>
          rpt conj_tac >>
          TRY (irule evaluate_seq_none_eq >> metis_tac[] >> NO_TAC) >>
          rw[bind_dest_cases] >> fs[]) >>
      rename1 `dest_ok G crt (SOME dd)` >> PairCases_on `dd` >>
      gvs[dest_ok_def, call_prog_def] >>
      Cases_on `o'` >> gvs[ret_rel_def] >>
      rename1 `has_type 64 vv dd1` >>
      `?w0. FLOOKUP lc (nu dd0) = SOME (Val w0)` by
        (drule_all declared_var >> strip_tac >> metis_tac[frame_var]) >>
      qexists_tac `NONE` >> qexists_tac `lc |+ (nu dd0, Val (enc vv))` >> qexists_tac `k` >>
      rpt conj_tac >- (irule evaluate_seq_none_eq >> metis_tac[]) >>
      rw[bind_dest_cases]
      >- (irule locals_rel_upd >> metis_tac[])
      >- (irule temps_ok_update >> metis_tac[]) >>
      irule wt_env_upd >> metis_tac[]) >>
  qexists_tac `res` >> qexists_tac `FEMPTY` >> qexists_tac `k` >>
  fs[] >> irule evaluate_seq_none_eq >> first_assum (irule_at Any) >>
  simp[call_prog_def] >> BasicProvers.EVERY_CASE_TAC >> simp[])
QED

Theorem call_opaque_absurd:
  code_rel tmp nu sig P code /\ sig callee = SOME (tys, crt) ==>
  find_func P callee <> NONE /\
  !g. find_func P callee = SOME g ==> g.f_body <> NONE
Proof
  strip_tac >> drule_all code_rel_lookup >> strip_tac >> gvs[]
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
  qexists_tac `0` >> simp[] >> qexists_tac `FEMPTY` >> qexists_tac `ps.clock` >> simp[] >>
  metis_tac[eval_ok_typed];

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
  qpat_assum `qblock _ _ _ _ _ step _ _` (fn th => mp_tac (MATCH_MP jumps_block th)) >>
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
  qpat_assum `qblock _ _ _ _ _ body _ OContinue`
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
  qpat_assum `qblock _ _ _ _ _ body _ OContinue`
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


(* A call: its arguments' statements, then the Pancake call (call_step);
   an argument that traps (compile_args_correct); a call VIR does not
   model cannot be one sig names (call_opaque_absurd). *)
val call_tac : tactic =
  qpat_assum `compile_args _ _ _ _ = SOME _` kall_tac >>
  FIRST [
    drule_all call_opaque_absurd >> strip_tac >> gvs[] >> NO_TAC,
    (qpat_assum `eval_args _ _ _ (AHalt _)` kall_tac >>
     drule_all compile_args_correct >> strip_tac >> first_x_assum drule >> strip_tac >>
     gvs[] >>
     qexists_tac `0` >> qexists_tac `r` >> qexists_tac `FEMPTY` >> qexists_tac `ps.clock` >>
     gvs[res_rel_def, trapped_def] >> irule evaluate_seq_stop >> simp[] >> NO_TAC),
    (qpat_assum `call_sim _ _ _ _ _ _ _ (RHalt _)` kall_tac >>
     drule (GEN_ALL call_step) >> rpt (disch_then drule) >> impl_tac >- fs[] >> strip_tac >>
     gvs[] >>
     qexists_tac `ck` >> qexists_tac `res` >> qexists_tac `lc` >> qexists_tac `k` >>
     gvs[res_rel_def, trapped_def] >> NO_TAC),
    (drule (GEN_ALL call_step) >> rpt (disch_then drule) >> impl_tac >- fs[] >> strip_tac >>
     gvs[res_rel_def] >> metis_tac[])];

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
  (!s st s' out. qstmt (call_sim (:'ffi) tmp nu sig P) 64 P f s st s' out ==>
     !n c n' (ps : (64, 'ffi) panSem$state).
       f.f_ensures = [] /\
       compile_stmt tmp nu n st = SOME (c, n') /\ stmt_ok sig G rt st /\ wt_env 64 G s /\
       locals_rel nu s ps.locals /\ temps_ok tmp N ps.locals /\ n' <= N /\
       trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code /\ out <> OHalt HAssume ==>
       ?ck r lc k. evaluate (c, ps with clock := ps.clock + ck) =
                     (r, ps with <| locals := lc; clock := k |>) /\
         res_rel rt out r /\
         (r = NONE \/ r = SOME Break \/ r = SOME Continue ==>
            locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s')) /\
  (!s ss s' out. qblock (call_sim (:'ffi) tmp nu sig P) 64 P f s ss s' out ==>
     !n c n' (ps : (64, 'ffi) panSem$state).
       f.f_ensures = [] /\
       compile_block tmp nu n ss = SOME (c, n') /\ block_ok sig G rt ss /\ wt_env 64 G s /\
       locals_rel nu s ps.locals /\ temps_ok tmp N ps.locals /\ n' <= N /\
       trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code /\ out <> OHalt HAssume ==>
       ?ck r lc k. evaluate (c, ps with clock := ps.clock + ck) =
                     (r, ps with <| locals := lc; clock := k |>) /\
         res_rel rt out r /\
         (r = NONE \/ r = SOME Break \/ r = SOME Continue ==>
            locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s')) /\
  (!s invs cnd body step s' out. qloop (call_sim (:'ffi) tmp nu sig P) 64 P f s invs cnd body step s' out ==>
     !n pc p n1 cb n2 cs n3 (ps : (64, 'ffi) panSem$state).
       f.f_ensures = [] /\ invs = [] /\
       compile_exp tmp nu n cnd = SOME (pc, p, n1) /\
       compile_block tmp nu n1 body = SOME (cb, n2) /\
       compile_block tmp nu n2 step = SOME (cs, n3) /\
       ~breaks step /\ ~conts step /\ ~needs_flag body step /\
       wt_expr 64 G cnd TBool /\ ints_ok cnd /\ block_ok sig G rt body /\
       block_ok sig G rt step /\
       wt_env 64 G s /\ locals_rel nu s ps.locals /\ temps_ok tmp N ps.locals /\
       n3 <= N /\ trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code /\
       out <> OHalt HAssume ==>
       ?ck r lc k.
         evaluate (While (Const 1) (loop_body pc p cb cs), ps with clock := ps.clock + ck) =
           (r, ps with <| locals := lc; clock := k |>) /\
         res_rel rt out r /\
         (r = NONE ==> locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s'))
Proof
  strip_tac >> ho_match_mp_tac qexec_strongind >> rpt conj_tac >> rpt gen_tac >>
  rpt strip_tac >>
  gvs[compile_stmt_def, clauses_def, stmt_ok_def, res_rel_def, AllCaseEqs()] >>
  TRY (call_tac >> NO_TAC)
  >| [assign_ok_tac, assign_trap_tac, eval_ok_tac, eval_trap_tac,
      if_tac `c1` `n1` `n2` ``T``, if_tac `c2` `n2` `n'` ``F``, if_trap_tac,
      ret_void_tac, ret_ok_tac, ret_trap_tac,
      skip_tac, skip_tac, skip_tac, skip_tac,
      xloop_tac, skip_tac, bseq_tac, bstop_tac,
      lexit_tac, lctrap_tac, lbreak_tac, lbodystop_tac, lbodystop_tac,
      lstepstop_tac, lstepcont_tac, lnext_tac, lnextcont_tac]
QED

(* The simulation for a block, the form a function body has, from a qexec
   run (calls through call_sim): if VIR runs the block from environment s
   to s' with outcome out (not a false assumption), the compiled Pancake
   code, from any state whose locals hold s and declare the temporaries,
   and whose code table holds the functions sig names
   (code_rel), ends, given enough clock, with the result res_rel relates
   to out, changing only locals and clock. vir_to_pan_funTheory states it
   for VIR's own runs (compile_block_correct). *)
Theorem compile_qblock_correct:
  names_ok nu tmp /\ f.f_ensures = [] /\
  qblock (call_sim (:'ffi) tmp nu sig P) 64 P f s ss s' out /\ out <> OHalt HAssume /\
  compile_block tmp nu n ss = SOME (c, n') /\ block_ok sig G rt ss /\ wt_env 64 G s /\
  locals_rel nu s (ps : (64, 'ffi) panSem$state).locals /\ temps_ok tmp N ps.locals /\
  n' <= N /\ trap_stops ps.ffi /\ code_rel tmp nu sig P ps.code ==>
  ?ck r lc k.
    evaluate (c, ps with clock := ps.clock + ck) =
      (r, ps with <| locals := lc; clock := k |>) /\
    res_rel rt out r /\
    (r = NONE \/ r = SOME Break \/ r = SOME Continue ==>
       locals_rel nu s' lc /\ temps_ok tmp N lc /\ wt_env 64 G s')
Proof
  strip_tac >> drule (cj 2 (UNDISCH compile_stmt_correct)) >>
  disch_then drule_all >> strip_tac >> metis_tac[]
QED
