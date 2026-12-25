(*
  VIR's statements with the calls set apart, for the proof of calls
  (#234, M2b: calls).

  qstmt / qblock / qloop are virSemanticsTheory's exec_stmt / exec_block /
  exec_loop, rule for rule, except that a call to a function with a
  modelled body takes its result from a predicate Q on (callee, arguments,
  result) instead of the callee's own run (call). With Q the property
  "the compiled callee, called in Pancake, ends the same way", the
  statement simulation (vir_to_pan_stmtTheory) needs no induction through
  callees, and vir_to_pan_funTheory discharges Q by induction on VIR's
  derivation: exec_qexec turns every VIR run into a qexec run for that Q.

  This file also proves that VIR's semantics only reads the environment:
  if s is contained in t (ext s t), whatever an expression, a clause list
  or an argument list gives in s it gives in t, and the qexec runs from s
  are runs from t (qexec_ext). The function prologue needs it: VIR runs a
  callee from its parameters alone, while the compiled code declares
  every local (as 0) before the body.
*)
Theory vir_qexec
Ancestors
  virInts virSyntax virSemantics
Libs
  intLib

Inductive qexec:

[qx_assign:]
  eval w s e = EOk v ==> qstmt Q w P f s (SAssign x e) (upd s x v) ONormal
[qx_assign_trap:]
  eval w s e = ETrap ==> qstmt Q w P f s (SAssign x e) s (OHalt HTrap)
[qx_eval:]
  eval w s e = EOk v ==> qstmt Q w P f s (SEval e) s ONormal
[qx_eval_trap:]
  eval w s e = ETrap ==> qstmt Q w P f s (SEval e) s (OHalt HTrap)
[qx_if_true:]
  eval w s c = EOk (VBool T) /\ qblock Q w P f s ss1 s' out ==>
  qstmt Q w P f s (SIf c ss1 ss2) s' out
[qx_if_false:]
  eval w s c = EOk (VBool F) /\ qblock Q w P f s ss2 s' out ==>
  qstmt Q w P f s (SIf c ss1 ss2) s' out
[qx_if_trap:]
  eval w s c = ETrap ==> qstmt Q w P f s (SIf c ss1 ss2) s (OHalt HTrap)
(* return: every @ensures is checked, with result bound. *)
[qx_return_void:]
  clauses w s f.f_ensures = CTrue ==>
  qstmt Q w P f s (SReturn NONE) s (OReturn NONE)
[qx_return_void_fail:]
  clauses w s f.f_ensures = CHalt h ==>
  qstmt Q w P f s (SReturn NONE) s (OHalt h)
[qx_return:]
  eval w s e = EOk v /\ clauses w (bind_result f v s) f.f_ensures = CTrue ==>
  qstmt Q w P f s (SReturn (SOME e)) s (OReturn (SOME v))
[qx_return_fail:]
  eval w s e = EOk v /\ clauses w (bind_result f v s) f.f_ensures = CHalt h ==>
  qstmt Q w P f s (SReturn (SOME e)) s (OHalt h)
[qx_return_trap:]
  eval w s e = ETrap ==> qstmt Q w P f s (SReturn (SOME e)) s (OHalt HTrap)
(* assume: a fact; a false one means VIR disagrees with itself. *)
[qx_assume:]
  eval w s e = EOk (VBool T) ==> qstmt Q w P f s (SAssume e) s ONormal
[qx_assume_false:]
  eval w s e = EOk v /\ v <> VBool T ==>
  qstmt Q w P f s (SAssume e) s (OHalt HAssume)
[qx_assume_trap:]
  eval w s e = ETrap ==> qstmt Q w P f s (SAssume e) s (OHalt HAssume)
(* assert: an @assert or a refinement flow, checked by the C. *)
[qx_assert:]
  eval w s e = EOk (VBool T) ==> qstmt Q w P f s (SAssert k e) s ONormal
[qx_assert_false:]
  eval w s e = EOk (VBool F) ==>
  qstmt Q w P f s (SAssert k e) s (OHalt HContract)
[qx_assert_trap:]
  eval w s e = ETrap ==> qstmt Q w P f s (SAssert k e) s (OHalt HTrap)
(* ghost x := e: only when e neither traps nor is stuck. *)
[qx_ghost:]
  eval w s e = EOk v ==> qstmt Q w P f s (SGhost x e) (upd s x v) ONormal
(* check: a goal, not an execution, except that a check VIR places early or
   can't state may stop the C here. *)
[qx_check_op:]
  qstmt Q w P f s (SCheck k COp) s ONormal
[qx_check_range:]
  eval w s i = EOk (VInt zi) /\ eval w s n = EOk (VInt zn) ==>
  qstmt Q w P f s (SCheck k (CInRange i n)) s ONormal
[qx_check_range_fires:]
  eval w s i = EOk (VInt zi) /\ eval w s n = EOk (VInt zn) /\
  ~(0 <= zi /\ zi < zn) ==>
  qstmt Q w P f s (SCheck k (CInRange i n)) s (OHalt HTrap)
[qx_check_range_trap_i:]
  eval w s i = ETrap ==>
  qstmt Q w P f s (SCheck k (CInRange i n)) s (OHalt HTrap)
[qx_check_range_trap_n:]
  eval w s i = EOk (VInt zi) /\ eval w s n = ETrap ==>
  qstmt Q w P f s (SCheck k (CInRange i n)) s (OHalt HTrap)
[qx_check_unproven:]
  qstmt Q w P f s (SCheck k CUnproven) s ONormal
[qx_check_unproven_fires:]
  h <> HAssume ==> qstmt Q w P f s (SCheck k CUnproven) s (OHalt h)
[qx_break:]
  qstmt Q w P f s SBreak s OBreak
[qx_continue:]
  qstmt Q w P f s SContinue s OContinue
(* A call to a function with a modelled body. *)
[qx_call:]
  eval_args w s args (AOk vals) /\ find_func P callee = SOME g /\
  Q g vals (RRet rv) /\ bind_dest w s dest rv s' ==>
  qstmt Q w P f s (SCall callee args dest) s' ONormal
[qx_call_halt:]
  eval_args w s args (AOk vals) /\ find_func P callee = SOME g /\
  Q g vals (RHalt h) ==>
  qstmt Q w P f s (SCall callee args dest) s (OHalt h)
[qx_call_args_halt:]
  eval_args w s args (AHalt h) ==>
  qstmt Q w P f s (SCall callee args dest) s (OHalt h)
(* A call VIR does not model: any value, or a trap. *)
[qx_call_opaque:]
  eval_args w s args (AOk vals) /\
  (find_func P callee = NONE \/
   ?g. find_func P callee = SOME g /\ g.f_body = NONE) /\
  bind_dest w s dest NONE s' ==>
  qstmt Q w P f s (SCall callee args dest) s' ONormal
[qx_call_opaque_trap:]
  eval_args w s args (AOk vals) /\
  (find_func P callee = NONE \/
   ?g. find_func P callee = SOME g /\ g.f_body = NONE) ==>
  qstmt Q w P f s (SCall callee args dest) s (OHalt HTrap)
[qx_loop:]
  qloop Q w P f s invs c body step s' out ==>
  qstmt Q w P f s (SLoop invs hv c body step) s' out
(* Blocks. *)
[qb_nil:]
  qblock Q w P f s [] s ONormal
[qb_seq:]
  qstmt Q w P f s st s1 ONormal /\ qblock Q w P f s1 ss s2 out ==>
  qblock Q w P f s (st :: ss) s2 out
[qb_stop:]
  qstmt Q w P f s st s1 out /\ out <> ONormal ==>
  qblock Q w P f s (st :: ss) s1 out
(* One loop: at the head, the invariants in order, then the condition; the
   body, then (unless it breaks) the step, and around again. *)
[ql_inv_halt:]
  clauses w s invs = CHalt h ==>
  qloop Q w P f s invs c body step s (OHalt h)
[ql_exit:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool F) ==>
  qloop Q w P f s invs c body step s ONormal
[ql_cond_trap:]
  clauses w s invs = CTrue /\ eval w s c = ETrap ==>
  qloop Q w P f s invs c body step s (OHalt HTrap)
[ql_break:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  qblock Q w P f s body s1 OBreak ==>
  qloop Q w P f s invs c body step s1 ONormal
[ql_body_stop:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  qblock Q w P f s body s1 out /\
  ((?v. out = OReturn v) \/ (?h. out = OHalt h)) ==>
  qloop Q w P f s invs c body step s1 out
[ql_step_stop:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  qblock Q w P f s body s1 o1 /\ (o1 = ONormal \/ o1 = OContinue) /\
  qblock Q w P f s1 step s2 out /\ out <> ONormal ==>
  qloop Q w P f s invs c body step s2 out
[ql_next:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  qblock Q w P f s body s1 o1 /\ (o1 = ONormal \/ o1 = OContinue) /\
  qblock Q w P f s1 step s2 ONormal /\
  qloop Q w P f s2 invs c body step s3 out ==>
  qloop Q w P f s invs c body step s3 out
End

(* s's bindings are t's. *)
Definition ext_def:
  ext (s : env) (t : env) <=> !x v. s x = SOME v ==> t x = SOME v
End

Theorem ext_refl[simp]:
  ext s s
Proof
  rw[ext_def]
QED

Theorem ext_upd:
  ext s t ==> ext (upd s x v) (upd t x v)
Proof
  rw[ext_def, upd_def] >> rw[] >> gvs[]
QED

Theorem eval_ext:
  !e r. ext s t /\ eval w s e = r /\ r <> EStuck ==> eval w t e = r
Proof
  Induct >> rpt gen_tac >> strip_tac >> rpt BasicProvers.VAR_EQ_TAC >>
  pop_assum mp_tac >> simp[eval_def] >>
  rpt (BasicProvers.TOP_CASE_TAC >> gvs[]) >> rpt strip_tac >> gvs[ext_def] >>
  res_tac >> gvs[]
QED

Theorem clauses_ext:
  !cs r. ext s t /\ clauses w s cs = r /\ r <> CStuck ==> clauses w t cs = r
Proof
  Induct >> TRY (Cases_on `h`) >> rpt gen_tac >> strip_tac >>
  gvs[clauses_def, AllCaseEqs()] >> imp_res_tac eval_ext >> gvs[] >>
  res_tac >> gvs[]
QED

Theorem eval_args_ext:
  !args r. eval_args w s args r ==> !t. ext s t ==> eval_args w t args r
Proof
  ho_match_mp_tac eval_args_ind >> rw[] >>
  imp_res_tac eval_ext >> gvs[] >> metis_tac[eval_args_rules]
QED

Theorem bind_dest_ext:
  bind_dest w s dest rv s' /\ ext s t ==>
  ?t'. bind_dest w t dest rv t' /\ ext s' t'
Proof
  rw[bind_dest_cases] >> metis_tac[ext_upd]
QED

Theorem eval_ext_ok:
  ext s t /\ eval w s e = EOk v ==> eval w t e = EOk v
Proof
  metis_tac[eval_ext, eres_distinct]
QED
Theorem eval_ext_trap:
  ext s t /\ eval w s e = ETrap ==> eval w t e = ETrap
Proof
  metis_tac[eval_ext, eres_distinct]
QED
Theorem clauses_ext_true:
  ext s t /\ clauses w s cs = CTrue ==> clauses w t cs = CTrue
Proof
  metis_tac[clauses_ext, cres_distinct]
QED
Theorem clauses_ext_halt:
  ext s t /\ clauses w s cs = CHalt h ==> clauses w t cs = CHalt h
Proof
  metis_tac[clauses_ext, cres_distinct]
QED
Theorem ext_bind_result:
  ext s t ==> ext (bind_result f v s) (bind_result f v t)
Proof
  rw[bind_result_def] >> CASE_TAC >> simp[ext_upd]
QED

val qrules = map GEN_ALL (CONJUNCTS (SPEC_ALL qexec_rules));

val ext_fin_tac : tactic =
  rpt (FIRST [conj_tac, irule_at Any ext_upd, irule_at Any ext_bind_result,
              first_assum (irule_at Any)]) >> simp[] >> NO_TAC;

(* A qexec run from s is one from any t that contains s, to an
   environment that contains the first run's. *)
Theorem qexec_ext:
  (!s st s' out. qstmt Q w P f s st s' out ==>
     !t. ext s t ==> ?t'. qstmt Q w P f t st t' out /\ ext s' t') /\
  (!s ss s' out. qblock Q w P f s ss s' out ==>
     !t. ext s t ==> ?t'. qblock Q w P f t ss t' out /\ ext s' t') /\
  (!s invs c body step s' out. qloop Q w P f s invs c body step s' out ==>
     !t. ext s t ==> ?t'. qloop Q w P f t invs c body step t' out /\ ext s' t')
Proof
  ho_match_mp_tac qexec_ind >> rw[] >>
  rpt (first_x_assum (drule_then strip_assume_tac)) >>
  imp_res_tac eval_ext_ok >> imp_res_tac eval_ext_trap >> imp_res_tac clauses_ext_true >>
  imp_res_tac clauses_ext_halt >> imp_res_tac eval_args_ext >>
  imp_res_tac bind_dest_ext >>
  MAP_FIRST (fn th => irule_at (Pos hd) th >> ext_fin_tac) qrules
QED
