(*
  Type safety of VIR expressions, ported from formal/theories/TypeSafety.v
  (#240).

  A well-typed expression, in an environment whose variables hold values
  of their types, never gets stuck: it traps, or it gives a value of its
  type. In particular every integer result is in its type's range, at both
  widths of usize: the integer model of docs/vir.md is closed. This is
  what lets the code fastC emits compute each operation at its type's
  width with no undefined behaviour once its checks have passed.
*)
Theory virTypeSafety
Ancestors
  virInts virSyntax virSemantics
Libs
  intLib

(* Types of the variables in scope. *)
Type tenv = ``:string -> ty option``

Inductive wt_expr:
[~bool:]
  wt_expr w G (EBool bv) TBool
[~int:]
  wf_ity t /\ in_range w t z ==> wt_expr w G (EInt z t) (TInt t)
[~var:]
  G x = SOME ty ==> wt_expr w G (EVar x ty) ty
[~not:]
  wt_expr w G a TBool ==> wt_expr w G (ENot a) TBool
[~neg:]
  wf_ity t /\ wt_expr w G a (TInt t) ==> wt_expr w G (ENeg a t) (TInt t)
[~arith:]
  wf_ity t /\ wt_expr w G a (TInt t) /\ wt_expr w G b (TInt t) ==>
  wt_expr w G (EArith op a b t) (TInt t)
[~wrap:]
  wf_ity t /\ wt_expr w G a (TInt t) /\ wt_expr w G b (TInt t) ==>
  wt_expr w G (EWrap op a b t) (TInt t)
[~cmp:]
  wt_expr w G a ty /\ wt_expr w G b ty ==> wt_expr w G (ECmp cop a b) TBool
[~and:]
  wt_expr w G a TBool /\ wt_expr w G b TBool ==> wt_expr w G (EAnd a b) TBool
[~or:]
  wt_expr w G a TBool /\ wt_expr w G b TBool ==> wt_expr w G (EOr a b) TBool
[~cast:]
  wf_ity tt /\ wt_expr w G a (TInt tf) ==>
  wt_expr w G (ECast a tf tt) (TInt tt)
[~bit:]
  wf_ity t /\ wt_expr w G a (TInt t) /\ wt_expr w G b (TInt t) ==>
  wt_expr w G (EBit bop a b t) (TInt t)
[~bitnot:]
  wf_ity t /\ wt_expr w G a (TInt t) ==> wt_expr w G (EBitNot a t) (TInt t)
End

(* Every variable in scope holds a value of its type. *)
Definition wt_env_def:
  wt_env w (G : tenv) (s : env) <=>
    !x ty. G x = SOME ty ==> ?v. s x = SOME v /\ has_type w v ty
End

Theorem has_type_int:
  has_type w v (TInt t) <=> ?z. v = VInt z /\ in_range w t z
Proof
  Cases_on `v` >> rw[has_type_def]
QED

Theorem has_type_bool:
  has_type w v TBool <=> ?b. v = VBool b
Proof
  Cases_on `v` >> rw[has_type_def]
QED

Theorem compare_values_typed:
  has_type w va ty /\ has_type w vb ty ==> ?r. compare_values op va vb = SOME r
Proof
  Cases_on `va` >> Cases_on `vb` >> Cases_on `ty` >>
  rw[has_type_def, compare_values_def]
QED

(* The outcome of a well-typed expression. *)
Definition safe_def:
  safe w r ty <=> r = ETrap \/ ?v. r = EOk v /\ has_type w v ty
End

Theorem lift_typed:
  (!z. r = IOk z ==> in_range w t z) ==> safe w (lift r) (TInt t)
Proof
  Cases_on `r` >> rw[lift_def, safe_def, has_type_def]
QED

(* Type safety: a well-typed expression traps or yields a value of its
   type; it is never stuck. *)
Theorem eval_type_safe:
  !w G e ty. wt_expr w G e ty ==>
    !s. wf_width w /\ wt_env w G s ==> safe w (eval w s e) ty
Proof
  gen_tac >> gen_tac >> ho_match_mp_tac wt_expr_ind >> rw[eval_def] >>
  rpt (first_x_assum (qspec_then `s` mp_tac) >> impl_tac >- simp[] >> strip_tac) >>
  gvs[safe_def, has_type_int, has_type_bool] >>
  TRY (rw[] >> simp[has_type_def] >> NO_TAC) >>
  TRY (qmatch_goalsub_abbrev_tac `lift rr` >> Cases_on `rr` >>
       gvs[lift_def, markerTheory.Abbrev_def] >>
       metis_tac[arith_in_range, wrapping_in_range, neg_in_range, bit_in_range]) >>
  TRY (simp[wrap_in_range, bitnot_in_range] >> NO_TAC) >>
  TRY (`?r. compare_values cop v' v = SOME r` by metis_tac[compare_values_typed] >>
       simp[] >> NO_TAC) >>
  gvs[wt_env_def] >> res_tac >> simp[]
QED

(* A corollary for conditions: a well-typed condition is a bool or traps,
   so if, loops, @requires and the rest never get stuck on one. *)
Theorem cond_type_safe:
  wf_width w /\ wt_expr w G e TBool /\ wt_env w G s ==>
  eval w s e = ETrap \/ ?b. eval w s e = EOk (VBool b)
Proof
  strip_tac >> drule eval_type_safe >> disch_then drule_all >>
  rw[safe_def, has_type_bool] >> gvs[]
QED
