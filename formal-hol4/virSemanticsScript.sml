(*
  The semantics of VIR, ported from formal/theories/Semantics.v (#240).

  A big-step semantics of VIR functions, the formal counterpart of
  docs/vir.md ("Semantics") and of what crates/fastc/src/vir/eval.rs
  executes. It describes the C fastC emits at V1 (every check kept):

  - expressions are deterministic (eval is a function); an expression
    either gives a value, traps (a runtime safety check fires), or is
    stuck (ill-typed or reads an unbound variable: not a VIR program the
    lowering produces; see virTypeSafetyScript.sml);
  - statements and functions are relations (exec_stmt, call), because VIR
    leaves some things open, and every way the C may go is a behaviour:
      - a call to a function VIR does not model (the prelude, an
        <index read>, a body it could not lower) returns any value of its
        type, or traps;
      - an argument VIR does not model may trap where it is evaluated;
      - a bounds check VIR places before its statement, and a check it
        can't state (unproven), may fire (the C may stop there);
  - a function's run ends by returning, or by halting: a trap, a contract
    failure (@requires, @ensures, @assert, a refinement flow, an
    @invariant), or a false assumption (HAssume: an Assume that is not a
    @requires was false, meaning VIR is inconsistent with itself).

  What is deliberately left without a behaviour (stuck), and is "unknown"
  for the evaluator: falling off the end of a function that returns a
  value, ghost code that traps, a clause or body VIR could not lower, and
  an input that breaks a refined parameter's predicate.

  Partial correctness only: a run that does not end has no behaviour here
  (big-step). Termination is not modelled, as in docs/vir.md.

  The Rocq development fixes the usize width W and the program P as
  section variables; here they are the first two arguments of every
  relation (w and P).
*)
Theory virSemantics
Ancestors
  virInts virSyntax
Libs
  intLib

Datatype:
  value = VInt int | VBool bool
End

(* Values a variable of type ty may hold. An ill-formed integer type (not
   one VIR has) constrains nothing. *)
Definition admissible_def:
  admissible w v ty =
    case (v, ty) of
      (VBool _, TBool) => T
    | (VInt z, TInt t) => (wf_ity t ==> in_range w t z)
    | _ => F
End

(* A value of type ty in the strict sense, for type safety. *)
Definition has_type_def:
  has_type w v ty =
    case (v, ty) of
      (VBool _, TBool) => T
    | (VInt z, TInt t) => in_range w t z
    | _ => F
End

(* An environment: the value of each variable in scope. *)
Type env = ``:string -> value option``

Definition empty_env_def:
  empty_env : env = \x. NONE
End

Definition upd_def:
  upd (s : string -> 'a option) x v = \y. if y = x then SOME v else s y
End

(* ------------------------------------------------------------------ *)
(* Expressions                                                          *)
(* ------------------------------------------------------------------ *)

Datatype:
  eres = EOk value | ETrap | EStuck
End

Definition lift_def:
  lift (IOk z) = EOk (VInt z) /\
  lift ITrap = ETrap
End

(* Z.compare and Bool.compare (false < true). *)
Definition cmp_z_def:
  cmp_z op (x:int) y =
    case op of
      Eq => x = y
    | Ne => x <> y
    | Lt => x < y
    | Le => x <= y
    | Gt => x > y
    | Ge => x >= y
End

Definition b2i_def:
  b2i b = if b then 1 else 0 : int
End

(* Compare two values of the same kind (false < true for bools). *)
Definition compare_values_def:
  compare_values op a b =
    case (a, b) of
      (VInt x, VInt y) => SOME (cmp_z op x y)
    | (VBool x, VBool y) => SOME (cmp_z op (b2i x) (b2i y))
    | _ => NONE
End

(* Evaluate e in s. Operands are evaluated left to right, and an operand's
   trap is the expression's trap; && and || evaluate their right side only
   when the left does not decide the result (#56). *)
Definition eval_def:
  eval w s (EBool b) = EOk (VBool b) /\
  eval w s (EInt z _) = EOk (VInt z) /\
  eval w s (EVar x _) = (case s x of SOME v => EOk v | NONE => EStuck) /\
  eval w s (ENot a) =
    (case eval w s a of
       EOk (VBool b) => EOk (VBool (~b))
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (ENeg a t) =
    (case eval w s a of
       EOk (VInt x) => lift (neg w x t)
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (EArith op a b t) =
    (case eval w s a of
       EOk (VInt x) =>
         (case eval w s b of
            EOk (VInt y) => lift (arith w op x y t)
          | ETrap => ETrap
          | _ => EStuck)
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (EWrap op a b t) =
    (case eval w s a of
       EOk (VInt x) =>
         (case eval w s b of
            EOk (VInt y) => lift (wrapping w op x y t)
          | ETrap => ETrap
          | _ => EStuck)
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (ECmp op a b) =
    (case eval w s a of
       EOk va =>
         (case eval w s b of
            EOk vb =>
              (case compare_values op va vb of
                 SOME r => EOk (VBool r)
               | NONE => EStuck)
          | ETrap => ETrap
          | EStuck => EStuck)
     | ETrap => ETrap
     | EStuck => EStuck) /\
  eval w s (EAnd a b) =
    (case eval w s a of
       EOk (VBool T) =>
         (case eval w s b of
            EOk (VBool r) => EOk (VBool r)
          | ETrap => ETrap
          | _ => EStuck)
     | EOk (VBool F) => EOk (VBool F)
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (EOr a b) =
    (case eval w s a of
       EOk (VBool F) =>
         (case eval w s b of
            EOk (VBool r) => EOk (VBool r)
          | ETrap => ETrap
          | _ => EStuck)
     | EOk (VBool T) => EOk (VBool T)
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (ECast a _ to) =
    (case eval w s a of
       EOk (VInt x) => EOk (VInt (wrap w to x))
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (EBit op a b t) =
    (case eval w s a of
       EOk (VInt x) =>
         (case eval w s b of
            EOk (VInt y) => lift (bit w op x y t)
          | ETrap => ETrap
          | _ => EStuck)
     | ETrap => ETrap
     | _ => EStuck) /\
  eval w s (EBitNot a t) =
    (case eval w s a of
       EOk (VInt x) => EOk (VInt (bitnot w x t))
     | ETrap => ETrap
     | _ => EStuck)
End

(* ------------------------------------------------------------------ *)
(* Statements                                                           *)
(* ------------------------------------------------------------------ *)

(* How a run stops early: a runtime safety check fired, a contract check
   failed, or an assumption VIR makes was false. *)
Datatype:
  halt = HTrap | HContract | HAssume
End

Datatype:
  outcome = ONormal | OBreak | OContinue | OReturn (value option) | OHalt halt
End

(* Checking a list of clauses in order (@requires, @ensures, loop
   invariants): all true, one fails (false: a contract failure; a trap in
   it: a trap), or stuck (a clause VIR could not lower, or one that is not
   a bool). *)
Datatype:
  cres = CTrue | CHalt halt | CStuck
End

Definition clauses_def:
  clauses w s [] = CTrue /\
  clauses w s (NONE :: _) = CStuck /\
  clauses w s (SOME e :: rest) =
    case eval w s e of
      EOk (VBool T) => clauses w s rest
    | EOk (VBool F) => CHalt HContract
    | ETrap => CHalt HTrap
    | _ => CStuck
End

(* The refined parameters' predicates on entry: all hold, one fails
   (false, or traps), or stuck. *)
Datatype:
  fres = FTrue | FFalse | FStuck
End

Definition facts_def:
  facts w s [] = FTrue /\
  facts w s (e :: rest) =
    case eval w s e of
      EOk (VBool T) => facts w s rest
    | EOk (VBool F) => FFalse
    | ETrap => FFalse
    | _ => FStuck
End

(* Evaluating call arguments left to right. An argument VIR does not model
   (NONE) has no value here, and may trap in the C. *)
Datatype:
  ares = AOk (value option list) | AHalt halt
End

Inductive eval_args:
[~nil:]
  eval_args w s [] (AOk [])
[~some:]
  eval w s e = EOk v /\ eval_args w s rest (AOk vs) ==>
  eval_args w s (SOME e :: rest) (AOk (SOME v :: vs))
[~some_halt:]
  eval w s e = EOk v /\ eval_args w s rest (AHalt h) ==>
  eval_args w s (SOME e :: rest) (AHalt h)
[~some_trap:]
  eval w s e = ETrap ==> eval_args w s (SOME e :: rest) (AHalt HTrap)
[~none:]
  eval_args w s rest (AOk vs) ==>
  eval_args w s (NONE :: rest) (AOk (NONE :: vs))
[~none_halt:]
  eval_args w s rest (AHalt h) ==> eval_args w s (NONE :: rest) (AHalt h)
[~none_trap:]
  eval_args w s (NONE :: rest) (AHalt HTrap)
End

(* Binding a callee's parameters: each modelled parameter takes the
   argument at its source position, or any value of its type when VIR does
   not model that argument. *)
Inductive bind_params:
[~nil:]
  bind_params w vals [] empty_env
[~known:]
  oEL p.p_index vals = SOME (SOME v) /\ bind_params w vals ps s ==>
  bind_params w vals (p :: ps) (upd s p.p_name v)
[~any:]
  (oEL p.p_index vals = SOME NONE \/ oEL p.p_index vals = NONE) /\
  admissible w v p.p_ty /\ bind_params w vals ps s ==>
  bind_params w vals (p :: ps) (upd s p.p_name v)
End

(* Where a call's result goes: nowhere, or into its destination. A known
   result is the destination's value; only a result VIR does not know (a
   void callee, or one it does not model: rv = NONE) is any value of the
   destination's type. So a call whose callee returns a value is
   deterministic (#234: a forward simulation must match it). *)
Inductive bind_dest:
[~none:]
  bind_dest w s NONE rv s
[~known:]
  bind_dest w s (SOME (x, ty)) (SOME v) (upd s x v)
[~any:]
  admissible w v ty ==> bind_dest w s (SOME (x, ty)) NONE (upd s x v)
End

(* result bound for the @ensures of a return. *)
Definition bind_result_def:
  bind_result f v s =
    case f.f_result of SOME r => upd s r v | NONE => s
End

(* What a call does: returns (a value, or none), or halts. *)
Datatype:
  callres = RRet (value option) | RHalt halt
End

(* How a body's last outcome ends the call. *)
Inductive body_result:
[~void:]
  ~f.f_returns_value ==> body_result f ONormal (RRet NONE)
[~return:]
  body_result f (OReturn v) (RRet v)
[~halt:]
  body_result f (OHalt h) (RHalt h)
End

Inductive exec:
[x_assign:]
  eval w s e = EOk v ==> exec_stmt w P f s (SAssign x e) (upd s x v) ONormal
[x_assign_trap:]
  eval w s e = ETrap ==> exec_stmt w P f s (SAssign x e) s (OHalt HTrap)
[x_eval:]
  eval w s e = EOk v ==> exec_stmt w P f s (SEval e) s ONormal
[x_eval_trap:]
  eval w s e = ETrap ==> exec_stmt w P f s (SEval e) s (OHalt HTrap)
[x_if_true:]
  eval w s c = EOk (VBool T) /\ exec_block w P f s ss1 s' out ==>
  exec_stmt w P f s (SIf c ss1 ss2) s' out
[x_if_false:]
  eval w s c = EOk (VBool F) /\ exec_block w P f s ss2 s' out ==>
  exec_stmt w P f s (SIf c ss1 ss2) s' out
[x_if_trap:]
  eval w s c = ETrap ==> exec_stmt w P f s (SIf c ss1 ss2) s (OHalt HTrap)
(* return: every @ensures is checked, with result bound. *)
[x_return_void:]
  clauses w s f.f_ensures = CTrue ==>
  exec_stmt w P f s (SReturn NONE) s (OReturn NONE)
[x_return_void_fail:]
  clauses w s f.f_ensures = CHalt h ==>
  exec_stmt w P f s (SReturn NONE) s (OHalt h)
[x_return:]
  eval w s e = EOk v /\ clauses w (bind_result f v s) f.f_ensures = CTrue ==>
  exec_stmt w P f s (SReturn (SOME e)) s (OReturn (SOME v))
[x_return_fail:]
  eval w s e = EOk v /\ clauses w (bind_result f v s) f.f_ensures = CHalt h ==>
  exec_stmt w P f s (SReturn (SOME e)) s (OHalt h)
[x_return_trap:]
  eval w s e = ETrap ==> exec_stmt w P f s (SReturn (SOME e)) s (OHalt HTrap)
(* assume: a fact; a false one means VIR disagrees with itself. *)
[x_assume:]
  eval w s e = EOk (VBool T) ==> exec_stmt w P f s (SAssume e) s ONormal
[x_assume_false:]
  eval w s e = EOk v /\ v <> VBool T ==>
  exec_stmt w P f s (SAssume e) s (OHalt HAssume)
[x_assume_trap:]
  eval w s e = ETrap ==> exec_stmt w P f s (SAssume e) s (OHalt HAssume)
(* assert: an @assert or a refinement flow, checked by the C. *)
[x_assert:]
  eval w s e = EOk (VBool T) ==> exec_stmt w P f s (SAssert k e) s ONormal
[x_assert_false:]
  eval w s e = EOk (VBool F) ==>
  exec_stmt w P f s (SAssert k e) s (OHalt HContract)
[x_assert_trap:]
  eval w s e = ETrap ==> exec_stmt w P f s (SAssert k e) s (OHalt HTrap)
(* ghost x := e: only when e neither traps nor is stuck. *)
[x_ghost:]
  eval w s e = EOk v ==> exec_stmt w P f s (SGhost x e) (upd s x v) ONormal
(* check: a goal, not an execution, except that a check VIR places early or
   can't state may stop the C here. *)
[x_check_op:]
  exec_stmt w P f s (SCheck k COp) s ONormal
[x_check_range:]
  eval w s i = EOk (VInt zi) /\ eval w s n = EOk (VInt zn) ==>
  exec_stmt w P f s (SCheck k (CInRange i n)) s ONormal
[x_check_range_fires:]
  eval w s i = EOk (VInt zi) /\ eval w s n = EOk (VInt zn) /\
  ~(0 <= zi /\ zi < zn) ==>
  exec_stmt w P f s (SCheck k (CInRange i n)) s (OHalt HTrap)
[x_check_range_trap_i:]
  eval w s i = ETrap ==>
  exec_stmt w P f s (SCheck k (CInRange i n)) s (OHalt HTrap)
[x_check_range_trap_n:]
  eval w s i = EOk (VInt zi) /\ eval w s n = ETrap ==>
  exec_stmt w P f s (SCheck k (CInRange i n)) s (OHalt HTrap)
[x_check_unproven:]
  exec_stmt w P f s (SCheck k CUnproven) s ONormal
[x_check_unproven_fires:]
  h <> HAssume ==> exec_stmt w P f s (SCheck k CUnproven) s (OHalt h)
[x_break:]
  exec_stmt w P f s SBreak s OBreak
[x_continue:]
  exec_stmt w P f s SContinue s OContinue
(* A call to a function with a modelled body. *)
[x_call:]
  eval_args w s args (AOk vals) /\ find_func P callee = SOME g /\
  call w P g vals F (RRet rv) /\ bind_dest w s dest rv s' ==>
  exec_stmt w P f s (SCall callee args dest) s' ONormal
[x_call_halt:]
  eval_args w s args (AOk vals) /\ find_func P callee = SOME g /\
  call w P g vals F (RHalt h) ==>
  exec_stmt w P f s (SCall callee args dest) s (OHalt h)
[x_call_args_halt:]
  eval_args w s args (AHalt h) ==>
  exec_stmt w P f s (SCall callee args dest) s (OHalt h)
(* A call VIR does not model: any value, or a trap. *)
[x_call_opaque:]
  eval_args w s args (AOk vals) /\
  (find_func P callee = NONE \/
   ?g. find_func P callee = SOME g /\ g.f_body = NONE) /\
  bind_dest w s dest NONE s' ==>
  exec_stmt w P f s (SCall callee args dest) s' ONormal
[x_call_opaque_trap:]
  eval_args w s args (AOk vals) /\
  (find_func P callee = NONE \/
   ?g. find_func P callee = SOME g /\ g.f_body = NONE) ==>
  exec_stmt w P f s (SCall callee args dest) s (OHalt HTrap)
[x_loop:]
  exec_loop w P f s invs c body step s' out ==>
  exec_stmt w P f s (SLoop invs hv c body step) s' out
(* Blocks. *)
[b_nil:]
  exec_block w P f s [] s ONormal
[b_seq:]
  exec_stmt w P f s st s1 ONormal /\ exec_block w P f s1 ss s2 out ==>
  exec_block w P f s (st :: ss) s2 out
[b_stop:]
  exec_stmt w P f s st s1 out /\ out <> ONormal ==>
  exec_block w P f s (st :: ss) s1 out
(* One loop: at the head, the invariants in order, then the condition; the
   body, then (unless it breaks) the step, and around again. *)
[l_inv_halt:]
  clauses w s invs = CHalt h ==>
  exec_loop w P f s invs c body step s (OHalt h)
[l_exit:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool F) ==>
  exec_loop w P f s invs c body step s ONormal
[l_cond_trap:]
  clauses w s invs = CTrue /\ eval w s c = ETrap ==>
  exec_loop w P f s invs c body step s (OHalt HTrap)
[l_break:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  exec_block w P f s body s1 OBreak ==>
  exec_loop w P f s invs c body step s1 ONormal
[l_body_stop:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  exec_block w P f s body s1 out /\
  ((?v. out = OReturn v) \/ (?h. out = OHalt h)) ==>
  exec_loop w P f s invs c body step s1 out
[l_step_stop:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  exec_block w P f s body s1 o1 /\ (o1 = ONormal \/ o1 = OContinue) /\
  exec_block w P f s1 step s2 out /\ out <> ONormal ==>
  exec_loop w P f s invs c body step s2 out
[l_next:]
  clauses w s invs = CTrue /\ eval w s c = EOk (VBool T) /\
  exec_block w P f s body s1 o1 /\ (o1 = ONormal \/ o1 = OContinue) /\
  exec_block w P f s1 step s2 ONormal /\
  exec_loop w P f s2 invs c body step s3 out ==>
  exec_loop w P f s invs c body step s3 out
(* A call of g on vals (by source position). top is the run's own
   function: an input that breaks a refinement is not a valid input there
   (no behaviour), while for a callee the caller checked it, so a failure
   is VIR's inconsistency (HAssume). *)
[c_run:]
  g.f_body = SOME body /\
  bind_params w vals g.f_params s0 /\
  facts w s0 g.f_param_facts = FTrue /\
  clauses w s0 g.f_requires = CTrue /\
  exec_block w P g s0 body s1 out /\
  body_result g out r ==>
  call w P g vals top r
[c_requires_fail:]
  g.f_body = SOME body /\
  bind_params w vals g.f_params s0 /\
  facts w s0 g.f_param_facts = FTrue /\
  clauses w s0 g.f_requires = CHalt h ==>
  call w P g vals top (RHalt h)
[c_refinement_fail:]
  g.f_body = SOME body /\
  bind_params w vals g.f_params s0 /\
  facts w s0 g.f_param_facts = FFalse ==>
  call w P g vals F (RHalt HAssume)
End

(* The behaviours of running the function named name on args, one per
   source parameter, at usize width w. *)
Definition run_def:
  run w P name args r <=>
    ?f. find_func P name = SOME f /\ call w P f (MAP SOME args) T r
End
