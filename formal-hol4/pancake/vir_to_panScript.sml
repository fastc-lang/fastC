(*
  The translation of VIR to Pancake, and its correctness (#234, M2b).

  A HOL4 definition of the lowering crates/fastc/src/pancake/mod.rs does,
  and a proof that it preserves the meaning of VIR (virSemanticsTheory)
  in Pancake's semantics (panSemTheory), at usize width 64 (the Pancake
  backend's targets are 64-bit).

  This first part covers expressions the backend lowers to a Pancake
  expression with no statement around it (compile_pure): booleans,
  integer literals and variables, comparisons, &&, ||, !, wrapping
  unsigned + - * on atoms (EWrap, an @overflow(wrap) function's
  arithmetic), and the casts that keep or mask the bits. A checked
  + - * (EArith: signed, and unsigned since RFC 0033) traps on overflow,
  so the backend tests it in a statement before the expression and calls
  fc_trap; it is not a pure expression, and comes with the statements.

  A VIR value is held in Pancake as its canonical 64-bit word (enc): an
  integer by i2w (sign-extended when signed, zero-extended when unsigned,
  since it is in its type's range), a bool as 1 or 0.
*)
Theory vir_to_pan
Ancestors
  virInts virSyntax virSemantics virTypeSafety
  panLang panSem finite_map words integer_word asm integer
Libs
  wordsLib intLib

(* ------------------------------------------------------------------ *)
(* Words and integers                                                  *)
(* ------------------------------------------------------------------ *)

Theorem int_mod_mod_mul:
  0 < a /\ 0 < c ==> (z % (a * c)) % a = z % (a : int)
Proof
  strip_tac >>
  `a * c <> 0` by (strip_tac >> fs[INT_ENTIRE] >> intLib.ARITH_TAC) >>
  `a <> 0` by intLib.ARITH_TAC >>
  `z = z / (a * c) * (a * c) + z % (a * c)` by metis_tac[INT_DIVISION] >>
  `z / (a * c) * (a * c) = (z / (a * c) * c) * a` by
    metis_tac[INT_MUL_ASSOC, INT_MUL_COMM] >>
  qabbrev_tac `q = z / (a * c) * c` >> qabbrev_tac `r = z % (a * c)` >>
  `z % a = (q * a + r) % a` by metis_tac[] >>
  pop_assum SUBST1_TAC >> simp[INT_MOD_ADD_MULTIPLES]
QED

(* Two integers congruent modulo 2^64 are the same 64-bit word. *)
Theorem i2w_congr:
  x % 18446744073709551616 = y % 18446744073709551616 ==>
  (i2w x : word64) = i2w y
Proof
  strip_tac >> ONCE_REWRITE_TAC[GSYM w2n_11] >> ONCE_REWRITE_TAC[GSYM INT_INJ] >>
  REWRITE_TAC[w2n_i2w] >> simp[]
QED

Theorem i2w_mod64:
  (i2w (z % 18446744073709551616) : word64) = i2w z
Proof
  irule i2w_congr >> simp[INT_MOD_MOD]
QED

(* Reducing to b < 64 bits, as unsigned wrapping does, is masking. *)
Theorem i2w_mod_mask:
  b < 64 ==> (i2w (z % &(2 ** b)) : word64) = i2w z && n2w (2 ** b - 1)
Proof
  strip_tac >>
  `(0:int) < &(2 ** b) /\ (0:int) < &(2 ** (64 - b))` by simp[] >>
  `&(2 ** b) * &(2 ** (64 - b)) = (18446744073709551616 : int)` by
    simp[INT_MUL, GSYM arithmeticTheory.EXP_ADD] >>
  `(z % 18446744073709551616) % &(2 ** b) = z % &(2 ** b)` by
    metis_tac[int_mod_mod_mul] >>
  `0 <= z % 18446744073709551616 /\ z % 18446744073709551616 < 18446744073709551616`
    by intLib.ARITH_TAC >>
  `?n. z % 18446744073709551616 = &n` by
    (qexists_tac `Num (z % 18446744073709551616)` >> metis_tac[INT_OF_NUM]) >>
  `&w2n (i2w z : word64) = (&n : int)` by
    (REWRITE_TAC[w2n_i2w] >> CONV_TAC (DEPTH_CONV wordsLib.SIZES_CONV) >> fs[]) >>
  `(i2w z : word64) = n2w n` by metis_tac[n2w_w2n, INT_INJ] >>
  pop_assum SUBST1_TAC >> REWRITE_TAC[WORD_AND_EXP_SUB1] >>
  `z % &(2 ** b) = &(n MOD 2 ** b)` by
    (qpat_x_assum `_ % &(2 ** b) = z % _` (SUBST1_TAC o SYM) >> simp[INT_MOD]) >>
  pop_assum SUBST1_TAC >> simp[i2w_pos]
QED

Theorem i2w_lo:
  0 <= x /\ x < 18446744073709551616 /\ 0 <= y /\ y < 18446744073709551616 ==>
  (((i2w x : word64) <+ i2w y <=> x < y) /\ ((i2w x : word64) = i2w y <=> x = y))
Proof
  rw[] >> `?m. x = &m` by (qexists_tac `Num x` >> intLib.ARITH_TAC) >>
  `?n. y = &n` by (qexists_tac `Num y` >> intLib.ARITH_TAC) >>
  gvs[i2w_pos, word_lo_n2w]
QED

Theorem i2w_lt:
  -9223372036854775808 <= x /\ x <= 9223372036854775807 /\
  -9223372036854775808 <= y /\ y <= 9223372036854775807 ==>
  (((i2w x : word64) < i2w y <=> x < y) /\ ((i2w x : word64) = i2w y <=> x = y))
Proof
  strip_tac >>
  `w2i (i2w x : word64) = x /\ w2i (i2w y : word64) = y` by
    (rw[] >> irule w2i_i2w >> simp[] >> EVAL_TAC >> intLib.ARITH_TAC) >>
  simp[WORD_LTi] >> metis_tac[]
QED
Theorem i2w_sub:
  (i2w x : word64) - i2w y = i2w (x - y)
Proof
  `x - y = x + -1 * y` by intLib.ARITH_TAC >> pop_assum SUBST1_TAC >>
  simp[GSYM word_i2w_add, GSYM word_i2w_mul, i2w_minus_1] >>
  simp[WORD_NEG_MUL, word_sub_def]
QED

Theorem i2w_sub_norm:
  -1w * (i2w y : word64) + i2w x = i2w (x - y)
Proof
  REWRITE_TAC[GSYM i2w_sub] >> simp[]
QED

Theorem int_min_max_64:
  INT_MIN (:64) = -9223372036854775808 : int /\
  INT_MAX (:64) = 9223372036854775807 : int
Proof
  EVAL_TAC
QED

(* A value in its type's range, at usize width 64, fits a 64-bit word: as
   an unsigned number, or as a signed one. *)
Theorem in_range_64:
  wf_ity t /\ in_range 64 t z ==>
  (t.signed ==> -9223372036854775808 <= z /\ z <= 9223372036854775807) /\
  (~t.signed ==> 0 <= z /\ z < 18446744073709551616)
Proof
  strip_tac >>
  `wf_width 64` by simp[wf_width_def] >>
  drule_all width_cases >> strip_tac >>
  gvs[in_range_def, min_of_def, max_of_def] >> rw[] >> gvs[] >>
  intLib.ARITH_TAC
QED

(* ------------------------------------------------------------------ *)
(* The translation of expressions                                       *)
(* ------------------------------------------------------------------ *)

(* An expression's VIR type (vir::Expr::ty). *)
Definition ty_of_def:
  ty_of (EBool _) = TBool /\
  ty_of (EInt _ t) = TInt t /\
  ty_of (EVar _ ty) = ty /\
  ty_of (ENot _) = TBool /\
  ty_of (ENeg _ t) = TInt t /\
  ty_of (EArith _ _ _ t) = TInt t /\
  ty_of (EWrap _ _ _ t) = TInt t /\
  ty_of (ECmp _ _ _) = TBool /\
  ty_of (EAnd _ _) = TBool /\
  ty_of (EOr _ _) = TBool /\
  ty_of (ECast _ _ t) = TInt t /\
  ty_of (EBit _ _ _ t) = TInt t /\
  ty_of (EBitNot _ t) = TInt t
End

Theorem wt_ty_of:
  !w G e ty. wt_expr w G e ty ==> ty_of e = ty
Proof
  gen_tac >> gen_tac >> ho_match_mp_tac wt_expr_ind >> rw[ty_of_def]
QED

(* `e` reduced to unsigned type t's width (pancake/mod.rs, mask). *)
Definition mask_def:
  mask (t : ity) e =
    if 64 <= t.bits then e else panLang$Op And [e; panLang$Const (&(2 ** t.bits) - 1)]
End

Definition is_signed_def:
  is_signed (TInt t) = t.signed /\
  is_signed TBool = F
End

(* A comparison (pancake/mod.rs, Expr::Cmp): a <= b is not (b < a), and so
   on, as the pancake parser reads <=, >, >= and their unsigned forms. *)
Definition cmp_exp_def:
  cmp_exp s op x y =
    case op of
      Eq => Cmp Equal x y
    | Ne => Cmp NotEqual x y
    | Lt => Cmp (if s then Less else Lower) x y
    | Le => Cmp (if s then NotLess else NotLower) y x
    | Gt => Cmp (if s then Less else Lower) y x
    | Ge => Cmp (if s then NotLess else NotLower) x y
End

(* A name or a literal (pancake/mod.rs, is_atom). *)
Definition is_atom_def:
  is_atom (panLang$Var _ _) = T /\
  is_atom (panLang$Const _) = T /\
  is_atom _ = F
End

(* The casts that keep the bits or mask them (pancake/mod.rs, cast).
   A cast to a narrower signed type sign-extends; it is not covered yet. *)
Definition cast_exp_def:
  cast_exp (fr : ity) (to : ity) x =
    if (fr.bits = to.bits /\ fr.signed = to.signed) \/
       (fr.bits < to.bits /\ (to.signed \/ ~fr.signed)) \/ 64 <= to.bits
    then SOME x
    else if ~to.signed then SOME (mask to x)
    else NONE
End

(* The translation of an expression that the backend lowers to a Pancake
   expression alone, with no statement before it. NONE for every other
   expression (those come later), among them every EArith: a checked
   + - * has an overflow test and a trap before it, and / and % call
   the routines. nu names VIR variables in Pancake. *)
Definition compile_pure_def:
  compile_pure nu (EBool b) = SOME (panLang$Const (if b then 1 else 0)) /\
  compile_pure nu (EInt z _) = SOME (panLang$Const z) /\
  compile_pure nu (EVar x _) = SOME (panLang$Var Local (nu x)) /\
  compile_pure nu (ENot a) =
    OPTION_MAP (\x. panLang$Op Xor [x; panLang$Const 1]) (compile_pure nu a) /\
  compile_pure nu (ECmp op a b) =
    (case (compile_pure nu a, compile_pure nu b) of
       (SOME x, SOME y) => SOME (cmp_exp (is_signed (ty_of a)) op x y)
     | _ => NONE) /\
  compile_pure nu (EAnd a b) =
    (case (compile_pure nu a, compile_pure nu b) of
       (SOME x, SOME y) => SOME (panLang$Op And [x; y])
     | _ => NONE) /\
  compile_pure nu (EOr a b) =
    (case (compile_pure nu a, compile_pure nu b) of
       (SOME x, SOME y) => SOME (panLang$Op Or [x; y])
     | _ => NONE) /\
  compile_pure nu (ECast a fr to) =
    (case compile_pure nu a of
       SOME x => cast_exp fr to x
     | NONE => NONE) /\
  compile_pure nu (EWrap op a b t) =
    (if t.signed then NONE else
     case (compile_pure nu a, compile_pure nu b) of
       (SOME x, SOME y) =>
         if is_atom x /\ is_atom y then
           (case op of
              Add => SOME (mask t (panLang$Op Add [x; y]))
            | Sub => SOME (mask t (panLang$Op Sub [x; y]))
            | Mul => SOME (mask t (Panop Mul [x; y]))
            | _ => NONE)
         else NONE
     | _ => NONE) /\
  compile_pure nu _ = NONE
End

(* An unsigned result wrapped at usize width 64 is the masked word of the
   exact result. *)
Theorem i2w_wrap_unsigned:
  wf_ity t /\ ~t.signed ==>
  (i2w (wrap 64 t z) : word64) =
    if 64 <= t.bits then i2w z else i2w z && n2w (2 ** t.bits - 1)
Proof
  strip_tac >> fs[wrap_def, modulus_def] >>
  `t.size ==> t.bits = 64` by (rw[] >> gvs[wf_ity_def]) >>
  `t.bits <= 64` by (qpat_x_assum `wf_ity _` mp_tac >> rw[wf_ity_def] >> simp[]) >>
  Cases_on `t.size` >> gvs[width_def]
  >- simp[i2w_mod64] >>
  Cases_on `64 <= t.bits`
  >- (`t.bits = 64` by decide_tac >> simp[i2w_mod64]) >>
  simp[] >> irule i2w_mod_mask >> simp[]
QED

Theorem i2w_pow_minus_1:
  (i2w (&(2 ** b) - 1) : word64) = n2w (2 ** b - 1)
Proof
  `(&(2 ** b) - 1 : int) = &(2 ** b - 1)` by
    (`1 <= 2 ** b` by simp[arithmeticTheory.ONE_LE_EXP] >> simp[INT_SUB]) >>
  simp[i2w_pos]
QED

(* A signed 64-bit result keeps its word. *)
Theorem i2w_wrap_signed64:
  wf_ity t /\ t.signed /\ 64 <= t.bits ==> (i2w (wrap 64 t z) : word64) = i2w z
Proof
  strip_tac >>
  `~t.size /\ t.bits = 64` by (qpat_x_assum `wf_ity _` mp_tac >> rw[wf_ity_def] >> gvs[]) >>
  simp[wrap_def, modulus_def, width_def] >> rw[] >> irule i2w_congr >>
  simp[INT_MOD_MOD] >>
  `(z % 18446744073709551616 - 18446744073709551616) =
     -1 * 18446744073709551616 + z % 18446744073709551616` by intLib.ARITH_TAC >>
  pop_assum SUBST1_TAC >> simp[INT_MOD_ADD_MULTIPLES, INT_MOD_MOD]
QED

(* A cast that keeps the bits (same type, widening, or to 64 bits) keeps
   the word. *)
Theorem cast_keeps_word:
  wf_ity fr /\ wf_ity to /\ in_range 64 fr z /\
  ((fr.bits = to.bits /\ fr.signed = to.signed) \/
   (fr.bits < to.bits /\ (to.signed \/ ~fr.signed)) \/ 64 <= to.bits) ==>
  (i2w (wrap 64 to z) : word64) = i2w z
Proof
  strip_tac >> Cases_on `64 <= to.bits` >>
  TRY (Cases_on `to.signed` >> gvs[i2w_wrap_signed64, i2w_wrap_unsigned] >> NO_TAC) >>
  `in_range 64 to z` suffices_by
    (strip_tac >> `wrap 64 to z = z` suffices_by simp[] >>
     irule wrap_id >> simp[wf_width_def]) >>
  qpat_x_assum `in_range _ _ _` mp_tac >>
  qpat_x_assum `wf_ity fr` mp_tac >> qpat_x_assum `wf_ity to` mp_tac >>
  rw[wf_ity_def, in_range_def, min_of_def, max_of_def, width_def] >> gvs[] >>
  intLib.ARITH_TAC
QED

(* Every integer type in the expression is one VIR has (the typing rules
   leave a cast's source type and a variable's type unchecked). *)
Definition wf_ty_def:
  wf_ty (TInt t) = wf_ity t /\
  wf_ty TBool = T
End

Definition ints_ok_def:
  ints_ok (EBool _) = T /\
  ints_ok (EInt _ t) = wf_ity t /\
  ints_ok (EVar _ ty) = wf_ty ty /\
  ints_ok (ENot a) = ints_ok a /\
  ints_ok (ENeg a t) = (wf_ity t /\ ints_ok a) /\
  ints_ok (EArith _ a b t) = (wf_ity t /\ ints_ok a /\ ints_ok b) /\
  ints_ok (EWrap _ a b t) = (wf_ity t /\ ints_ok a /\ ints_ok b) /\
  ints_ok (ECmp _ a b) = (ints_ok a /\ ints_ok b) /\
  ints_ok (EAnd a b) = (ints_ok a /\ ints_ok b) /\
  ints_ok (EOr a b) = (ints_ok a /\ ints_ok b) /\
  ints_ok (ECast a fr to) = (wf_ity fr /\ wf_ity to /\ ints_ok a) /\
  ints_ok (EBit _ a b t) = (wf_ity t /\ ints_ok a /\ ints_ok b) /\
  ints_ok (EBitNot a t) = (wf_ity t /\ ints_ok a)
End

Theorem ints_ok_ty_of:
  !e. ints_ok e ==> wf_ty (ty_of e)
Proof
  Cases >> rw[ints_ok_def, ty_of_def, wf_ty_def]
QED

(* A VIR value as a Pancake word. *)
Definition enc_def:
  enc (VInt z) = (i2w z : word64) /\
  enc (VBool b) = if b then 1w else 0w
End

(* Pancake's locals hold the VIR environment's values, under nu. *)
Definition locals_rel_def:
  locals_rel nu (sg : env) (lc : mlstring |-> 64 v) <=>
    !x v. sg x = SOME v ==> FLOOKUP lc (nu x) = SOME (Val (enc v))
End

(* The translation of pure expressions is correct: where it applies, the
   VIR expression has a value (it never traps or gets stuck), and the
   Pancake expression evaluates to that value's word. *)
Theorem compile_pure_correct:
  !e p ty.
    compile_pure nu e = SOME p /\ ints_ok e /\ wt_expr 64 G e ty /\
    wt_env 64 G sg /\
    locals_rel nu sg (s : (64, 'ffi) panSem$state).locals ==>
    ?v. eval 64 sg e = EOk v /\ has_type 64 v ty /\
        eval s p = SOME (Val (enc v))
Proof
  Induct >> rpt gen_tac >> strip_tac >>
  qpat_x_assum `wt_expr _ _ _ _`
    (strip_assume_tac o ONCE_REWRITE_RULE[wt_expr_cases]) >>
  gvs[compile_pure_def, ints_ok_def, AllCaseEqs()] >>
  rpt (first_x_assum (drule_all_then strip_assume_tac)) >>
  gvs[has_type_int, has_type_bool] >>
  simp[virSemanticsTheory.eval_def, panSemTheory.eval_def, enc_def,
       has_type_def, integer_wordTheory.i2w_pos]
  (* literals and variables *)
  >- (rw[] >> EVAL_TAC)
  >- (gvs[wt_env_def, locals_rel_def] >> first_x_assum drule >> strip_tac >>
      first_x_assum drule >> Cases_on `v` >> Cases_on `t` >>
      simp[has_type_def, enc_def] >> gvs[has_type_def])
  (* ! *)
  >- (Cases_on `b` >> simp[enc_def, wordSemTheory.word_op_def])
  (* wrapping unsigned + - * *)
  >- (simp[wrapping_def, lift_def, i2w_wrap_unsigned, mask_def] >>
      rw[panSemTheory.eval_def, wordSemTheory.word_op_def, word_i2w_add, enc_def,
         i2w_pow_minus_1,
         wrap_in_range, wf_width_def] >> simp[i2w_wrap_unsigned])
  >- (simp[wrapping_def, lift_def, i2w_wrap_unsigned, mask_def] >>
      rw[panSemTheory.eval_def, wordSemTheory.word_op_def, i2w_sub_norm, enc_def,
         i2w_pow_minus_1,
         wrap_in_range, wf_width_def] >> simp[i2w_wrap_unsigned])
  >- (simp[wrapping_def, lift_def, i2w_wrap_unsigned, mask_def] >>
      rw[panSemTheory.eval_def, pan_op_def, word_i2w_mul, enc_def,
         wordSemTheory.word_op_def,
         i2w_pow_minus_1,
         wrap_in_range, wf_width_def] >> simp[i2w_wrap_unsigned])
  (* comparisons *)
  >- (Cases_on `ty'` >> gvs[has_type_int, has_type_bool] >>
      imp_res_tac wt_ty_of >> imp_res_tac ints_ok_ty_of >>
      gvs[is_signed_def, wf_ty_def]
      >- (Cases_on `c` >>
          simp[compare_values_def, cmp_z_def, b2i_def, cmp_exp_def, enc_def,
               panSemTheory.eval_def, asmTheory.word_cmp_def] >>
          rw[] >> gvs[] >> BasicProvers.EVERY_CASE_TAC >> gvs[]) >>
      `wf_ity i` by simp[] >> imp_res_tac in_range_64 >>
      simp[compare_values_def, cmp_z_def, cmp_exp_def, enc_def] >>
      Cases_on `i.signed` >> gvs[]
      >- (mp_tac (Q.INST [`x` |-> `z'`, `y` |-> `z`] i2w_lt) >> impl_tac >- simp[] >>
          strip_tac >>
          `(i2w z < (i2w z' : word64) <=> z < z')` by
            (mp_tac (Q.INST [`x` |-> `z`, `y` |-> `z'`] i2w_lt) >> impl_tac >- simp[] >> simp[]) >>
          Cases_on `c` >>
          simp[panSemTheory.eval_def, asmTheory.word_cmp_def, enc_def] >>
          rw[] >> intLib.ARITH_TAC) >>
      mp_tac (Q.INST [`x` |-> `z'`, `y` |-> `z`] i2w_lo) >> impl_tac >- simp[] >>
      strip_tac >>
      `(i2w z <+ (i2w z' : word64) <=> z < z')` by
        (mp_tac (Q.INST [`x` |-> `z`, `y` |-> `z'`] i2w_lo) >> impl_tac >- simp[] >> simp[]) >>
      Cases_on `c` >>
      simp[panSemTheory.eval_def, asmTheory.word_cmp_def, enc_def] >>
      rw[] >> intLib.ARITH_TAC)
  (* && and || *)
  >- (rw[enc_def, wordSemTheory.word_op_def] >> BasicProvers.EVERY_CASE_TAC >>
      simp[enc_def])
  >- (rw[enc_def, wordSemTheory.word_op_def] >> BasicProvers.EVERY_CASE_TAC >>
      simp[enc_def])
  (* casts *)
  >- (simp[wrap_in_range, wf_width_def] >> gvs[cast_exp_def, AllCaseEqs()] >>
      TRY (`i2w (wrap 64 i z) = (i2w z : word64)` suffices_by simp[enc_def] >>
           irule cast_keeps_word >> simp[] >> qexists_tac `i0` >> simp[] >>
           NO_TAC) >>
      simp[mask_def, panSemTheory.eval_def, wordSemTheory.word_op_def, enc_def,
           i2w_pow_minus_1, i2w_wrap_unsigned])
QED
