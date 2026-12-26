(*
  The translation of VIR expressions that need statements, and its
  correctness, traps included (#234, M2b).

  compile_exp extends vir_to_pan's compile_pure (an expression the
  backend lowers to a Pancake expression alone) to the expressions it
  lowers with statements before them (crates/fastc/src/pancake/mod.rs,
  FnEmit::expr): checked signed + and - (a range test below 64 bits, the
  sign test at 64), checked signed * up to 32 bits, signed negation (a
  test for the minimum), and !, comparisons, casts, && and || over such
  operands (the right side of && and || runs under an if when it has
  statements). Operands of an operation are first made atoms, in fresh
  temporaries (tmp n, tmp (n+1), ...), as FnEmit::atom does. A failed
  check calls the FFI function fc_trap (trap), whose C stub exits.

  compile_exp_correct: for a well-typed expression and a Pancake state
  whose locals hold the VIR environment's values, if VIR gives a value
  the statements run to the end, changing only the temporaries, and the
  expression evaluates to the value's word; if VIR traps, the statements
  stop at the call of fc_trap.

  Not covered yet: checked unsigned + - * (RFC 0033), wrapping unsigned
  + - * outside compile_pure, 64-bit signed *
  (fc_smul64), / and % (the proven division routines through Call),
  shifts, bitwise operators, signed narrowing casts, unsigned negation.
*)
Theory vir_to_pan_exp
Ancestors
  virInts virSyntax virSemantics virTypeSafety vir_to_pan
  panLang panSem panProps finite_map words integer_word asm integer ffi
Libs
  wordsLib intLib blastLib

Definition trap_def:
  trap = ExtCall «fc_trap» (Const 0) (Const 0) (Const 0) (Const 0)
End

Definition trap_if_def:
  trap_if c = If c trap Skip
End

Definition trap_stops_def:
  trap_stops (ffi : 'ffi ffi_state) <=>
    !st. ?outcome. ffi.oracle (ExtCall «fc_trap») st [] [] = Oracle_final outcome
End

Definition trapped_def:
  trapped (r : 'a panSem$result option) <=>
    ?outcome. r = SOME (FinalFFI (Final_event (ExtCall «fc_trap») [] [] outcome))
End

Theorem evaluate_trap:
  trap_stops (s : (64, 'ffi) panSem$state).ffi ==>
  ?r. evaluate (trap, s) = (r, s with locals := FEMPTY) /\ trapped r
Proof
  rw[trap_stops_def, trapped_def, trap_def] >>
  first_x_assum (qspec_then `s.ffi.ffi_state` strip_assume_tac) >>
  simp[evaluate_def, panSemTheory.eval_def, miscTheory.read_bytearray_def, i2w_0,
       call_FFI_def, empty_locals_def]
QED

Theorem evaluate_trap_if:
  eval (s : (64, 'ffi) panSem$state) c = SOME (Val w) /\ trap_stops s.ffi ==>
  (w = 0w ==> evaluate (trap_if c, s) = (NONE, s)) /\
  (w <> 0w ==> ?r. evaluate (trap_if c, s) = (r, s with locals := FEMPTY) /\ trapped r)
Proof
  rw[trap_if_def, evaluate_def] >> metis_tac[evaluate_trap]
QED
Definition names_ok_def:
  names_ok (nu : string -> mlstring) (tmp : num -> mlstring) <=>
    (!x y. nu x = nu y ==> x = y) /\ (!m n. tmp m = tmp n ==> m = n) /\
    (!x m. nu x <> tmp m)
End

Definition atomize_def:
  atomize (tmp : num -> mlstring) n x =
    if is_atom x then (Skip, x, n)
    else (Assign Local (tmp n) x, Var Local (tmp n), n + 1)
End

Definition ovf_test_def:
  ovf_test (t : ity) op x y r =
    if t.bits < 64 then
      Op Or [Cmp Less r (Const (min_of 64 t)); Cmp Less (Const (max_of 64 t)) r]
    else if op = virInts$Add then
      Cmp Less (Op And [Op Xor [x; r]; Op Xor [y; r]]) (Const 0)
    else
      Cmp Less (Op And [Op Xor [x; y]; Op Xor [x; r]]) (Const 0)
End

Definition arith_exp_def:
  arith_exp op x y =
    if op = virInts$Add then Op Add [x; y]
    else if op = virInts$Sub then Op Sub [x; y]
    else Panop Mul [x; y]
End

(* The backend tests whether a lowering emitted any statement (Rust: no
   new lines); a prelude is Skip exactly when it emitted none. *)
Definition is_skip_def:
  is_skip p <=> p = Skip
End

Definition compile_exp_def:
  compile_exp tmp nu n e =
    case compile_pure nu e of
      SOME p => SOME (Skip, p, n)
    | NONE =>
    case e of
      ENot a =>
        (case compile_exp tmp nu n a of
           SOME (pa, x, n1) => SOME (pa, Op Xor [x; Const 1], n1)
         | NONE => NONE)
    | ECmp op a b =>
        (case compile_exp tmp nu n a of
           SOME (pa, x, n1) =>
             (case compile_exp tmp nu n1 b of
                SOME (pb, y, n2) =>
                  SOME (Seq pa pb, cmp_exp (is_signed (ty_of a)) op x y, n2)
              | NONE => NONE)
         | NONE => NONE)
    | ECast a fr to =>
        (case compile_exp tmp nu n a of
           SOME (pa, x, n1) =>
             (case cast_exp fr to x of
                SOME q => SOME (pa, q, n1)
              | NONE => NONE)
         | NONE => NONE)
    | EAnd a b =>
        (case compile_exp tmp nu n a of
           SOME (pa, x, n1) =>
             (case compile_exp tmp nu n1 b of
                SOME (pb, y, n2) =>
                  if is_skip pb then SOME (pa, Op And [x; y], n2)
                  else SOME (Seq pa (Seq (Assign Local (tmp n2) (Const 0))
                               (If (Cmp Equal x (Const 1))
                                   (Seq pb (Assign Local (tmp n2) y)) Skip)),
                             Var Local (tmp n2), n2 + 1)
              | NONE => NONE)
         | NONE => NONE)
    | EOr a b =>
        (case compile_exp tmp nu n a of
           SOME (pa, x, n1) =>
             (case compile_exp tmp nu n1 b of
                SOME (pb, y, n2) =>
                  if is_skip pb then SOME (pa, Op Or [x; y], n2)
                  else SOME (Seq pa (Seq (Assign Local (tmp n2) (Const 1))
                               (If (Cmp Equal x (Const 0))
                                   (Seq pb (Assign Local (tmp n2) y)) Skip)),
                             Var Local (tmp n2), n2 + 1)
              | NONE => NONE)
         | NONE => NONE)
    | ENeg a t =>
        if ~t.signed then NONE else
        (case compile_exp tmp nu n a of
           SOME (pa, x0, n1) =>
             (case atomize tmp n1 x0 of
                (pq, x, n2) =>
                  SOME (Seq pa (Seq pq (trap_if (Cmp Equal x (Const (min_of 64 t))))),
                        Op Sub [Const 0; x], n2))
         | NONE => NONE)
    | EArith op a b t =>
        if ~t.signed \/
           ~(op = virInts$Add \/ op = virInts$Sub \/ op = virInts$Mul) \/
           (op = virInts$Mul /\ 32 < t.bits) then NONE else
        (case compile_exp tmp nu n a of
           SOME (pa, x0, n1) =>
             (case atomize tmp n1 x0 of
                (pa', x, n2) =>
                  (case compile_exp tmp nu n2 b of
                     SOME (pb, y0, n3) =>
                       (case atomize tmp n3 y0 of
                          (pb', y, n4) =>
                            SOME (Seq pa (Seq pa' (Seq pb (Seq pb'
                                    (Seq (Assign Local (tmp n4) (arith_exp op x y))
                                         (trap_if (ovf_test t op x y
                                                     (Var Local (tmp n4)))))))),
                                  Var Local (tmp n4), n4 + 1))
                   | NONE => NONE))
         | NONE => NONE)
    | _ => NONE
Termination
  WF_REL_TAC `measure (expr_size o SND o SND o SND)` >> rw[]
End
Definition frame_def:
  frame (tmp : num -> mlstring) n (lc : mlstring |-> 'a v) lc' <=>
    !k. FLOOKUP lc' k <> FLOOKUP lc k ==> ?m. n <= m /\ k = tmp m
End

Definition temps_ok_def:
  temps_ok (tmp : num -> mlstring) N (lc : mlstring |-> 'a v) <=>
    !m. m < N ==> ?w. FLOOKUP lc (tmp m) = SOME (Val w)
End

Theorem frame_refl[simp]:
  frame tmp n lc lc
Proof
  rw[frame_def]
QED

Theorem frame_trans:
  frame tmp n lc1 lc2 /\ frame tmp m lc2 lc3 /\ n <= m ==> frame tmp n lc1 lc3
Proof
  rw[frame_def] >> Cases_on `FLOOKUP lc2 k = FLOOKUP lc1 k` >> gvs[]
  >- (first_x_assum (qspec_then `k` mp_tac) >> simp[] >> strip_tac >>
      qexists_tac `m'` >> simp[]) >>
  metis_tac[]
QED

Theorem frame_mono:
  frame tmp m lc lc' /\ n <= m ==> frame tmp n lc lc'
Proof
  rw[frame_def] >> res_tac >> qexists_tac `m'` >> simp[]
QED

Theorem frame_update:
  n <= m ==> frame tmp n lc (lc |+ (tmp m, v))
Proof
  rw[frame_def, FLOOKUP_UPDATE] >> Cases_on `tmp m = k` >> gvs[] >> metis_tac[]
QED

Theorem frame_locals_rel:
  names_ok nu tmp /\ frame tmp n lc lc' /\ locals_rel nu sg lc ==> locals_rel nu sg lc'
Proof
  rw[frame_def, locals_rel_def, names_ok_def] >> res_tac >>
  Cases_on `FLOOKUP lc' (nu x) = FLOOKUP lc (nu x)` >> gvs[] >> res_tac >> gvs[]
QED

Theorem temps_ok_update:
  temps_ok tmp N lc /\ (?w0. FLOOKUP lc k = SOME (Val w0)) ==>
  temps_ok tmp N (lc |+ (k, Val w))
Proof
  rw[temps_ok_def, FLOOKUP_UPDATE] >> rw[] >> gvs[]
QED

(* Evaluating a Pancake expression only reads the locals. *)
Theorem eval_locals_eq:
  !s e. eval s e = eval (s with locals := s.locals) e
Proof
  simp[]
QED

Theorem with_same_locals[simp]:
  (t : ('a, 'ffi) panSem$state) with locals := t.locals = t
Proof
  simp[panSemTheory.state_component_equality]
QED

Theorem atomize_correct:
  !(t : (64, 'ffi) panSem$state) w.
  atomize tmp n x0 = (pq, x, n1) /\ names_ok nu tmp /\ n1 <= N /\
  temps_ok tmp N t.locals /\
  (!lc'. frame tmp n t.locals lc' ==> eval (t with locals := lc') x0 = SOME (Val w)) ==>
  n <= n1 /\
  ?lc. evaluate (pq, t) = (NONE, t with locals := lc) /\ frame tmp n t.locals lc /\
       temps_ok tmp N lc /\
       !lc'. frame tmp n1 lc lc' ==> eval (t with locals := lc') x = SOME (Val w)
Proof
  rpt gen_tac >> rw[atomize_def] >> gvs[evaluate_def]
  >- (qexists_tac `t.locals` >> simp[]) >>
  `eval t x0 = SOME (Val w)` by
    (first_x_assum (qspec_then `t.locals` mp_tac) >> simp[]) >>
  gvs[temps_ok_def] >> first_assum (qspec_then `n` mp_tac) >> impl_tac >- simp[] >>
  strip_tac >>
  simp[is_valid_value_def, shape_of_def, set_var_def] >>
  qexists_tac `t.locals |+ (tmp n, Val w)` >> simp[frame_update] >> rw[]
  >- (rw[FLOOKUP_UPDATE]) >>
  gvs[frame_def, panSemTheory.eval_def, names_ok_def] >>
  first_x_assum (qspec_then `tmp n` mp_tac) >> simp[FLOOKUP_UPDATE] >>
  rpt strip_tac >> CCONTR_TAC >> gvs[] >> res_tac >> gvs[]
QED
Theorem eval_not_word:
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (enc (VBool b))) ==>
  eval s (Op Xor [x; Const 1]) = SOME (Val (enc (VBool (~b))))
Proof
  Cases_on `b` >> rw[panSemTheory.eval_def, enc_def, wordSemTheory.word_op_def, i2w_pos]
QED

Theorem eval_and_or_word:
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (enc (VBool a))) /\ eval s y = SOME (Val (enc (VBool b))) ==>
  eval s (Op And [x; y]) = SOME (Val (enc (VBool (a /\ b)))) /\
  eval s (Op Or [x; y]) = SOME (Val (enc (VBool (a \/ b))))
Proof
  Cases_on `a` >> Cases_on `b` >>
  rw[panSemTheory.eval_def, enc_def, wordSemTheory.word_op_def]
QED

Theorem eval_cmp_word:
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (enc va)) /\ eval s y = SOME (Val (enc vb)) /\
  has_type 64 va ty /\ has_type 64 vb ty /\ wf_ty ty /\
  compare_values op va vb = SOME r ==>
  eval s (cmp_exp (is_signed ty) op x y) = SOME (Val (enc (VBool r)))
Proof
  Cases_on `ty` >> rw[has_type_int, has_type_bool] >> gvs[is_signed_def, wf_ty_def]
  >- (Cases_on `op` >>
      gvs[compare_values_def, cmp_z_def, b2i_def, cmp_exp_def, enc_def,
          panSemTheory.eval_def, asmTheory.word_cmp_def] >>
      rw[] >> gvs[] >> BasicProvers.EVERY_CASE_TAC >> gvs[]) >>
  rename1 `in_range 64 i z1` >>
  qpat_x_assum `in_range 64 i z1` assume_tac >>
  drule_all in_range_64 >> strip_tac >>
  qpat_x_assum `in_range 64 i z` assume_tac >>
  drule_all in_range_64 >> strip_tac >>
  gvs[compare_values_def, cmp_z_def, cmp_exp_def, enc_def] >>
  Cases_on `i.signed` >> gvs[]
  >- (mp_tac (Q.INST [`x` |-> `z`, `y` |-> `z1`] i2w_lt) >> impl_tac >- simp[] >>
      strip_tac >>
      mp_tac (Q.INST [`x` |-> `z1`, `y` |-> `z`] i2w_lt) >> impl_tac >- simp[] >>
      strip_tac >>
      Cases_on `op` >>
      simp[panSemTheory.eval_def, asmTheory.word_cmp_def, enc_def] >>
      rw[] >> intLib.ARITH_TAC) >>
  mp_tac (Q.INST [`x` |-> `z`, `y` |-> `z1`] i2w_lo) >> impl_tac >- simp[] >>
  strip_tac >>
  mp_tac (Q.INST [`x` |-> `z1`, `y` |-> `z`] i2w_lo) >> impl_tac >- simp[] >>
  strip_tac >>
  Cases_on `op` >>
  simp[panSemTheory.eval_def, asmTheory.word_cmp_def, enc_def] >>
  rw[] >> intLib.ARITH_TAC
QED

Theorem eval_cast_word:
  cast_exp fr to x = SOME q /\
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (i2w z : word64)) /\
  wf_ity fr /\ wf_ity to /\ in_range 64 fr z ==>
  eval s q = SOME (Val (i2w (wrap 64 to z)))
Proof
  rw[cast_exp_def] >> gvs[] >>
  TRY (`i2w (wrap 64 to z) = (i2w z : word64)` suffices_by simp[] >>
       irule cast_keeps_word >> simp[] >> qexists_tac `fr` >> simp[] >> NO_TAC) >>
  simp[mask_def, panSemTheory.eval_def, wordSemTheory.word_op_def,
       i2w_pow_minus_1, i2w_wrap_unsigned] >> rw[] >> gvs[]
QED
(* A signed type below 64 bits: its bounds. *)
Theorem signed_small_bounds:
  wf_ity t /\ t.signed /\ t.bits < 64 ==>
  -2147483648 <= min_of 64 t /\ max_of 64 t <= 2147483647 /\ min_of 64 t <= 0 /\ 0 <= max_of 64 t
Proof
  rw[wf_ity_def] >> gvs[min_of_def, max_of_def, width_def] >> EVAL_TAC
QED

Theorem signed64_bounds:
  wf_ity t /\ t.signed /\ ~(t.bits < 64) ==>
  min_of 64 t = -9223372036854775808 /\ max_of 64 t = 9223372036854775807
Proof
  rw[wf_ity_def] >> gvs[min_of_def, max_of_def, width_def] >> EVAL_TAC
QED

Theorem range_test_word:
  wf_ity t /\ t.signed /\ t.bits < 64 /\
  -9223372036854775808 <= z /\ z <= 9223372036854775807 ==>
  ((word_cmp Less (i2w z : word64) (i2w (min_of 64 t)) \/
    word_cmp Less (i2w (max_of 64 t)) (i2w z : word64)) <=> ~in_range 64 t z)
Proof
  strip_tac >> drule_all signed_small_bounds >> strip_tac >>
  simp[asmTheory.word_cmp_def, in_range_def] >>
  `(i2w z < (i2w (min_of 64 t) : word64) <=> z < min_of 64 t)` by
    (mp_tac (Q.INST [`x` |-> `z`, `y` |-> `min_of 64 t`] i2w_lt) >>
     impl_tac >- intLib.ARITH_TAC >> simp[]) >>
  `(i2w (max_of 64 t) < (i2w z : word64) <=> max_of 64 t < z)` by
    (mp_tac (Q.INST [`y` |-> `z`, `x` |-> `max_of 64 t`] i2w_lt) >>
     impl_tac >- intLib.ARITH_TAC >> simp[]) >>
  simp[] >> intLib.ARITH_TAC
QED

Theorem w2i_add_in_range:
  -9223372036854775808 <= a /\ a <= 9223372036854775807 /\
  -9223372036854775808 <= b /\ b <= 9223372036854775807 ==>
  (w2i ((i2w a : word64) + i2w b) = a + b <=>
   -9223372036854775808 <= a + b /\ a + b <= 9223372036854775807)
Proof
  strip_tac >> simp[word_i2w_add] >> eq_tac >> strip_tac
  >- (qspec_then `i2w (a + b) : word64` assume_tac w2i_ge >>
      qspec_then `i2w (a + b) : word64` assume_tac w2i_le >>
      gvs[int_min_max_64] >> intLib.ARITH_TAC) >>
  irule w2i_i2w >> simp[int_min_max_64]
QED

Theorem w2i_sub_in_range:
  -9223372036854775808 <= a /\ a <= 9223372036854775807 /\
  -9223372036854775808 <= b /\ b <= 9223372036854775807 ==>
  (w2i ((i2w a : word64) - i2w b) = a - b <=>
   -9223372036854775808 <= a - b /\ a - b <= 9223372036854775807)
Proof
  strip_tac >> simp[i2w_sub] >> eq_tac >> strip_tac
  >- (qspec_then `i2w (a - b) : word64` assume_tac w2i_ge >>
      qspec_then `i2w (a - b) : word64` assume_tac w2i_le >>
      gvs[int_min_max_64] >> intLib.ARITH_TAC) >>
  irule w2i_i2w >> simp[int_min_max_64]
QED

Theorem msb_xor_and:
  (((x ?? r) && (y ?? r)) < (0w : word64) <=>
     word_msb x <> word_msb r /\ word_msb y <> word_msb r) /\
  (((x ?? y) && (x ?? r)) < (0w : word64) <=>
     word_msb x <> word_msb y /\ word_msb x <> word_msb r)
Proof
  conj_tac >> blastLib.BBLAST_TAC
QED

(* The 64-bit signed overflow tests (pancake/mod.rs, arith): a sum
   overflows iff both operands' signs differ from the result's; a
   difference iff the operands' signs differ and the result's differs
   from the first's. *)
Theorem add64_overflow_test:
  -9223372036854775808 <= a /\ a <= 9223372036854775807 /\
  -9223372036854775808 <= b /\ b <= 9223372036854775807 ==>
  ((((i2w a : word64) ?? (i2w a + i2w b)) && (i2w b ?? (i2w a + i2w b))) < 0w <=>
   ~(-9223372036854775808 <= a + b /\ a + b <= 9223372036854775807))
Proof
  strip_tac >> REWRITE_TAC[msb_xor_and] >>
  mp_tac w2i_add_in_range >> impl_tac >- simp[] >> strip_tac >>
  `w2i (i2w a : word64) = a /\ w2i (i2w b : word64) = b` by
    (rw[] >> irule w2i_i2w >> simp[int_min_max_64]) >>
  qspecl_then [`i2w a : word64`, `i2w b`] mp_tac overflow >>
  ASM_REWRITE_TAC[] >> strip_tac >>
  Cases_on `word_msb (i2w a : word64)` >> Cases_on `word_msb (i2w b : word64)` >>
  Cases_on `word_msb (i2w a + i2w b : word64)` >> full_simp_tac bool_ss [] >> metis_tac[]
QED

Theorem sub64_overflow_test:
  -9223372036854775808 <= a /\ a <= 9223372036854775807 /\
  -9223372036854775808 <= b /\ b <= 9223372036854775807 ==>
  ((((i2w a : word64) ?? i2w b) && (i2w a ?? (i2w a - i2w b))) < 0w <=>
   ~(-9223372036854775808 <= a - b /\ a - b <= 9223372036854775807))
Proof
  strip_tac >> REWRITE_TAC[msb_xor_and] >>
  mp_tac w2i_sub_in_range >> impl_tac >- simp[] >> strip_tac >>
  `w2i (i2w a : word64) = a /\ w2i (i2w b : word64) = b` by
    (rw[] >> irule w2i_i2w >> simp[int_min_max_64]) >>
  qspecl_then [`i2w a : word64`, `i2w b`] mp_tac sub_overflow >>
  ASM_REWRITE_TAC[] >> strip_tac >>
  Cases_on `word_msb (i2w a : word64)` >> Cases_on `word_msb (i2w b : word64)` >>
  Cases_on `word_msb (i2w a - i2w b : word64)` >> full_simp_tac bool_ss [] >> metis_tac[]
QED
Theorem mul_bound32:
  -2147483648 <= (a:int) /\ a <= 2147483647 /\ -2147483648 <= (b:int) /\ b <= 2147483647 ==>
  -9223372036854775808 <= a * b /\ a * b <= 9223372036854775807
Proof
  strip_tac >>
  `?m. ABS (a:int) = &m /\ m <= 2147483648` by
    (qexists_tac `Num (ABS a)` >> intLib.ARITH_TAC) >>
  `?n. ABS (b:int) = &n /\ n <= 2147483648` by
    (qexists_tac `Num (ABS b)` >> intLib.ARITH_TAC) >>
  `m * n <= 2147483648 * 2147483648` by
    (irule arithmeticTheory.LESS_MONO_MULT2 >> fs[]) >>
  `ABS (a * b : int) = &(m * n)` by ASM_REWRITE_TAC[GSYM INT_ABS_MUL, INT_MUL] >>
  `&(m * n) <= (4611686018427387904 : int)` by
    fs[] >>
  `ABS (a * b : int) <= 4611686018427387904` by metis_tac[] >>
  intLib.ARITH_TAC
QED

Definition int_op_def:
  int_op op (a : int) b =
    if op = virInts$Add then a + b else if op = virInts$Sub then a - b else a * b
End

Theorem i2w_sub_norm2:
  (i2w x : word64) + -1w * i2w y = i2w (x - y)
Proof
  REWRITE_TAC[GSYM i2w_sub] >> simp[]
QED

Theorem eval_arith_exp:
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (i2w a : word64)) /\ eval s y = SOME (Val (i2w b)) ==>
  eval s (arith_exp op x y) = SOME (Val (i2w (int_op op a b)))
Proof
  rw[arith_exp_def, int_op_def, panSemTheory.eval_def, wordSemTheory.word_op_def,
     pan_op_def, word_i2w_add, word_i2w_mul, i2w_sub, i2w_sub_norm2]
QED

Theorem arith_checked:
  t.signed /\ (op = virInts$Add \/ op = virInts$Sub \/ op = virInts$Mul) ==>
  arith 64 op a b t =
    if in_range 64 t (int_op op a b) then IOk (int_op op a b) else ITrap
Proof
  rw[arith_def, checked_def, int_op_def] >> gvs[]
QED

Theorem ovf_test_correct:
  wf_ity t /\ t.signed /\ in_range 64 t a /\ in_range 64 t b /\
  op <> virInts$Div /\ op <> virInts$Rem /\
  (op = virInts$Mul ==> t.bits <= 32) /\
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (i2w a : word64)) /\
  eval s y = SOME (Val (i2w b)) /\
  eval s r = SOME (Val (i2w (int_op op a b))) ==>
  ?w. eval s (ovf_test t op x y r) = SOME (Val w) /\
      (w <> 0w <=> ~in_range 64 t (int_op op a b))
Proof
  strip_tac >>
  `-9223372036854775808 <= a /\ a <= 9223372036854775807 /\
   -9223372036854775808 <= b /\ b <= 9223372036854775807` by metis_tac[in_range_64] >>
  Cases_on `t.bits < 64`
  >- (drule_all signed_small_bounds >> strip_tac >>
      `-2147483648 <= a /\ a <= 2147483647 /\ -2147483648 <= b /\ b <= 2147483647` by
        (fs[in_range_def] >> intLib.ARITH_TAC) >>
      `-9223372036854775808 <= int_op op a b /\ int_op op a b <= 9223372036854775807` by
        (rw[int_op_def] >> TRY intLib.ARITH_TAC >> metis_tac[mul_bound32]) >>
      mp_tac (Q.INST [`z` |-> `int_op op a b`] range_test_word) >> impl_tac >- simp[] >>
      strip_tac >>
      simp[ovf_test_def, panSemTheory.eval_def, wordSemTheory.word_op_def] >>
      Cases_on `word_cmp Less (i2w (int_op op a b)) (i2w (min_of 64 t) : word64)` >>
      Cases_on `word_cmp Less (i2w (max_of 64 t)) (i2w (int_op op a b) : word64)` >> fs[]) >>
  drule_all signed64_bounds >> strip_tac >>
  Cases_on `op` >> fs[in_range_def, int_op_def] >>
  simp[ovf_test_def, panSemTheory.eval_def, wordSemTheory.word_op_def, i2w_0,
       asmTheory.word_cmp_def]
  >- (mp_tac add64_overflow_test >> impl_tac >- fs[] >>
      simp[word_i2w_add] >> rw[] >> fs[]) >>
  mp_tac sub64_overflow_test >> impl_tac >- fs[] >> simp[i2w_sub] >> rw[] >> fs[]
QED
Theorem compile_exp_skip:
  !e n p n'. compile_exp tmp nu n e = SOME (Skip, p, n') ==>
             compile_pure nu e = SOME p /\ n' = n
Proof
  Induct >> rpt gen_tac >> simp[Once compile_exp_def] >>
  rpt (BasicProvers.TOP_CASE_TAC >> gvs[]) >> rw[] >>
  gvs[compile_pure_def, AllCaseEqs(), is_skip_def] >>
  res_tac >> gvs[]
QED

Theorem compile_exp_pure:
  compile_pure nu e = SOME q /\ compile_exp tmp nu n e = SOME (pr, p, n') /\
  ints_ok e /\ wt_expr 64 G e ty /\ wt_env 64 G sg /\ names_ok nu tmp /\
  locals_rel nu sg (t : (64, 'ffi) panSem$state).locals ==>
  pr = Skip /\ p = q /\ n' = n /\
  ?v. eval 64 sg e = EOk v /\
      !lc'. frame tmp n t.locals lc' ==> eval (t with locals := lc') p = SOME (Val (enc v))
Proof
  strip_tac >> qpat_x_assum `compile_exp _ _ _ _ = _` mp_tac >>
  simp[Once compile_exp_def] >> strip_tac >> gvs[] >>
  drule_all compile_pure_correct >> strip_tac >> qexists_tac `v` >> simp[] >>
  rpt strip_tac >>
  `locals_rel nu sg lc'` by metis_tac[frame_locals_rel] >>
  qspecl_then [`e`, `p`, `ty`] mp_tac
    (Q.INST [`s` |-> `t with locals := lc'`] compile_pure_correct) >>
  impl_tac >- fs[] >> strip_tac >> gvs[]
QED
Theorem atomize_mono:
  atomize tmp n x = (pq, y, n') ==> n <= n'
Proof
  rw[atomize_def] >> simp[]
QED

Theorem evaluate_seq_none:
  evaluate (c1, s) = (NONE, s1) ==> evaluate (Seq c1 c2, s) = evaluate (c2, s1)
Proof
  simp[evaluate_def]
QED

Theorem evaluate_seq_stop:
  evaluate (c1, s) = (r, s1) /\ r <> NONE ==> evaluate (Seq c1 c2, s) = (r, s1)
Proof
  simp[evaluate_def]
QED

Theorem trapped_not_none:
  trapped r ==> r <> NONE
Proof
  rw[trapped_def] >> simp[]
QED

Theorem checked_step:
  wf_ity t /\ t.signed /\ in_range 64 t a /\ in_range 64 t b /\
  op <> virInts$Div /\ op <> virInts$Rem /\ (op = virInts$Mul ==> t.bits <= 32) /\
  names_ok nu tmp /\
  FLOOKUP (ps : (64, 'ffi) panSem$state).locals (tmp m) = SOME (Val w0) /\
  (!lc'. frame tmp m ps.locals lc' ==> eval (ps with locals := lc') x = SOME (Val (i2w a))) /\
  (!lc'. frame tmp m ps.locals lc' ==> eval (ps with locals := lc') y = SOME (Val (i2w b))) /\
  trap_stops ps.ffi ==>
  (in_range 64 t (int_op op a b) ==>
     evaluate (Seq (Assign Local (tmp m) (arith_exp op x y))
                   (trap_if (ovf_test t op x y (Var Local (tmp m)))), ps) =
       (NONE, ps with locals := ps.locals |+ (tmp m, Val (i2w (int_op op a b))))) /\
  (~in_range 64 t (int_op op a b) ==>
     ?r. evaluate (Seq (Assign Local (tmp m) (arith_exp op x y))
                       (trap_if (ovf_test t op x y (Var Local (tmp m)))), ps) =
           (r, ps with locals := FEMPTY) /\ trapped r)
Proof
  strip_tac >>
  `eval ps x = SOME (Val (i2w a)) /\ eval ps y = SOME (Val (i2w b))` by
    (rpt (first_x_assum (qspec_then `ps.locals` mp_tac)) >> simp[]) >>
  mp_tac (Q.INST [`s` |-> `ps`] eval_arith_exp) >> impl_tac >- fs[] >> strip_tac >>
  qabbrev_tac `s1 = ps with locals := ps.locals |+ (tmp m, Val (i2w (int_op op a b)))` >>
  `evaluate (Assign Local (tmp m) (arith_exp op x y), ps) = (NONE, s1)` by
    simp[evaluate_def, is_valid_value_def, shape_of_def, set_var_def, Abbr `s1`] >>
  `eval s1 x = SOME (Val (i2w a)) /\ eval s1 y = SOME (Val (i2w b)) /\
   eval s1 (Var Local (tmp m)) = SOME (Val (i2w (int_op op a b)))` by
    (simp[Abbr `s1`, panSemTheory.eval_def, FLOOKUP_UPDATE] >>
     rpt (first_x_assum (qspec_then `ps.locals |+ (tmp m, Val (i2w (int_op op a b)))` mp_tac)) >>
     simp[frame_update]) >>
  `trap_stops s1.ffi` by simp[Abbr `s1`] >>
  drule_all evaluate_seq_none >> strip_tac >>
  mp_tac (Q.INST [`s` |-> `s1`, `r` |-> `Var Local ((tmp : num -> mlstring) m)`]
            ovf_test_correct) >>
  impl_tac >- fs[] >> strip_tac >>
  drule_all evaluate_trap_if >> strip_tac >>
  Cases_on `in_range 64 t (int_op op a b)` >> fs[] >>
  first_x_assum drule >> strip_tac >> qexists_tac `r` >> simp[Abbr `s1`]
QED
Theorem eval_ok_typed:
  wt_expr 64 G e ty /\ wt_env 64 G sg /\ eval 64 sg e = EOk v ==> has_type 64 v ty
Proof
  strip_tac >> drule eval_type_safe >> disch_then (qspec_then `sg` mp_tac) >>
  simp[wf_width_def, safe_def]
QED

Theorem evaluate_seq_none_eq:
  evaluate (c1, s) = (NONE, s1) /\ evaluate (c2, s1) = r ==> evaluate (Seq c1 c2, s) = r
Proof
  simp[evaluate_def]
QED

Theorem signed_min_bound:
  wf_ity t /\ t.signed ==>
  -9223372036854775808 <= min_of 64 t /\ min_of 64 t <= 0 /\ min_of 64 t < max_of 64 t
Proof
  rw[wf_ity_def] >> gvs[min_of_def, max_of_def, width_def] >> EVAL_TAC
QED

Theorem eval_neg_word:
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (i2w z)) ==>
  eval s (Op Sub [Const 0; x]) = SOME (Val (i2w (-z)))
Proof
  rw[panSemTheory.eval_def, wordSemTheory.word_op_def] >>
  `-z = -1 * z` by intLib.ARITH_TAC >> pop_assum SUBST1_TAC >>
  REWRITE_TAC[GSYM word_i2w_mul, i2w_minus_1] >> simp[i2w_0]
QED

Theorem neg_step:
  wf_ity t /\ t.signed /\ in_range 64 t z /\
  eval (ps : (64, 'ffi) panSem$state) x = SOME (Val (i2w z)) /\ trap_stops ps.ffi ==>
  (z <> min_of 64 t ==>
     evaluate (trap_if (Cmp Equal x (Const (min_of 64 t))), ps) = (NONE, ps)) /\
  (z = min_of 64 t ==>
     ?r. evaluate (trap_if (Cmp Equal x (Const (min_of 64 t))), ps) =
           (r, ps with locals := FEMPTY) /\ trapped r)
Proof
  strip_tac >> drule_all signed_min_bound >> strip_tac >>
  drule_all in_range_64 >> strip_tac >> gvs[] >>
  `(i2w z = (i2w (min_of 64 t) : word64)) <=> z = min_of 64 t` by
    (mp_tac (Q.INST [`x` |-> `z`, `y` |-> `min_of 64 t`] i2w_lt) >>
     impl_tac >- intLib.ARITH_TAC >> simp[]) >>
  `eval ps (Cmp Equal x (Const (min_of 64 t))) =
     SOME (Val (if z = min_of 64 t then 1w else 0w))` by
    simp[panSemTheory.eval_def, asmTheory.word_cmp_def] >>
  drule_all evaluate_trap_if >> rw[]
QED

Theorem compile_exp_mono:
  !e n pr p n'. compile_exp tmp nu n e = SOME (pr, p, n') ==> n <= n'
Proof
  Induct >> rpt gen_tac >> simp[Once compile_exp_def] >>
  rpt (BasicProvers.TOP_CASE_TAC >> gvs[]) >> rw[] >> res_tac >>
  imp_res_tac atomize_mono >> simp[]
QED

Theorem frame_lookup_below:
  frame tmp m lc lc' /\ k < m /\ names_ok nu tmp ==>
  FLOOKUP lc' (tmp k) = FLOOKUP lc (tmp k)
Proof
  rw[frame_def, names_ok_def] >> CCONTR_TAC >> res_tac >> res_tac >> gvs[]
QED

Theorem lift_eq:
  (lift r = EOk v <=> ?z. r = IOk z /\ v = VInt z) /\
  (lift r = ETrap <=> r = ITrap) /\
  (lift r <> EStuck)
Proof
  Cases_on `r` >> simp[lift_def] >> metis_tac[]
QED

Theorem op_cases:
  (op = virInts$Add \/ op = virInts$Sub \/ op = virInts$Mul) <=>
  (op <> virInts$Div /\ op <> virInts$Rem)
Proof
  Cases_on `op` >> simp[]
QED

Theorem atomize_correct_alt:
  atomize tmp n x0 = (pq, x, n1) ==>
  !nu N (t : (64, 'ffi) panSem$state) w.
    names_ok nu tmp /\ n1 <= N /\ temps_ok tmp N t.locals /\
    (!lc'. frame tmp n t.locals lc' ==> eval (t with locals := lc') x0 = SOME (Val w)) ==>
    n <= n1 /\
    ?lc. evaluate (pq, t) = (NONE, t with locals := lc) /\ frame tmp n t.locals lc /\
         temps_ok tmp N lc /\
         !lc'. frame tmp n1 lc lc' ==> eval (t with locals := lc') x = SOME (Val w)
Proof
  rpt strip_tac >> drule_all atomize_correct >> simp[]
QED
Theorem evaluate_if_true:
  eval s e = SOME (Val w) /\ w <> 0w ==> evaluate (If e c1 c2, s) = evaluate (c1, s)
Proof
  simp[evaluate_def]
QED

Theorem evaluate_if_false:
  eval s e = SOME (Val 0w) ==> evaluate (If e c1 c2, s) = evaluate (c2, s)
Proof
  simp[evaluate_def]
QED

Theorem evaluate_assign_local:
  FLOOKUP s.locals k = SOME (Val w0) /\ eval s e = SOME (Val w) ==>
  evaluate (Assign Local k e, s) = (NONE, s with locals := s.locals |+ (k, Val w))
Proof
  simp[evaluate_def, is_valid_value_def, shape_of_def, set_var_def]
QED

Theorem eval_cmp_bool_const:
  eval (s : (64, 'ffi) panSem$state) x = SOME (Val (enc (VBool b))) ==>
  eval s (Cmp Equal x (Const 1)) = SOME (Val (if b then 1w else 0w)) /\
  eval s (Cmp Equal x (Const 0)) = SOME (Val (if b then 0w else 1w))
Proof
  Cases_on `b` >> rw[panSemTheory.eval_def, enc_def, asmTheory.word_cmp_def, i2w_pos, i2w_0]
QED
Theorem compile_pure_any_state:
  compile_pure nu e = SOME p /\ ints_ok e /\ wt_expr 64 G e ty /\ wt_env 64 G sg /\
  locals_rel nu sg (s0 : (64, 'ffi) panSem$state).locals ==>
  ?v. eval 64 sg e = EOk v /\ has_type 64 v ty /\
      !(s : (64, 'ffi) panSem$state).
        locals_rel nu sg s.locals ==> eval s p = SOME (Val (enc v))
Proof
  strip_tac >> drule_all compile_pure_correct >> strip_tac >> qexists_tac `v` >> simp[] >>
  rpt strip_tac >>
  qspecl_then [`e`, `p`, `ty`] mp_tac (Q.INST [`s0` |-> `s`] compile_pure_correct) >>
  simp[] >> strip_tac >> gvs[]
QED

(* ------------------------------------------------------------------ *)
(* compile_exp is correct                                               *)
(* ------------------------------------------------------------------ *)

Theorem arith_checked2:
  t.signed /\ op <> virInts$Div /\ op <> virInts$Rem ==>
  arith 64 op a b t =
    if in_range 64 t (int_op op a b) then IOk (int_op op a b) else ITrap
Proof
  strip_tac >> irule arith_checked >> Cases_on `op` >> fs[]
QED

fun mark_exp label : tactic = fn goal =>
  (TextIO.print ("compile_exp_correct: " ^ label ^ "\n");
   TextIO.flushOut TextIO.stdOut;
   ALL_TAC goal);

val split_pure_tac : tactic =
  qpat_assum `compile_exp _ _ _ _ = _` (fn th =>
    Cases_on `compile_pure nu ^(rand (lhs (concl th)))`);

val pure_tac : tactic =
  drule_all compile_exp_pure >> strip_tac >> gvs[] >> rw[] >> gvs[evaluate_def] >>
  qexists_tac `ps.locals` >> simp[];

fun ih_tac q : tactic =
  first_x_assum (drule_then assume_tac) >> first_x_assum (qspec_then q mp_tac) >>
  disch_then drule >> impl_tac >- fs[] >> strip_tac;

fun ihq_tac qs : tactic =
  first_x_assum (fn ih => qspecl_then qs mp_tac ih >>
                          impl_tac >- (fs[] >> decide_tac) >> strip_tac);

val seq_trap_tac : tactic =
  qexists_tac `r` >> simp[] >> irule evaluate_seq_stop >> fs[trapped_not_none];

(* ENot *)
val not_tac : tactic =
  strip_tac >> gvs[AllCaseEqs()] >>
  qpat_x_assum `wt_expr _ _ (ENot _) _`
    (strip_assume_tac o ONCE_REWRITE_RULE[wt_expr_cases]) >>
  gvs[ints_ok_def] >> ih_tac `ps` >> simp[] >> rw[] >>
  gvs[virSemanticsTheory.eval_def, AllCaseEqs()] >>
  qexists_tac `lc` >> simp[] >> rpt strip_tac >> irule eval_not_word >> res_tac;

(* ENeg: signed negation, which traps at the minimum *)
val neg_tac : tactic =
  strip_tac >> gvs[AllCaseEqs()] >>
  qpat_x_assum `wt_expr _ _ (ENeg _ _) _`
    (strip_assume_tac o ONCE_REWRITE_RULE[wt_expr_cases]) >>
  gvs[ints_ok_def] >> imp_res_tac atomize_mono >>
  mark_exp "neg: induction hypothesis" >> ih_tac `ps` >> simp[] >> rw[]
  >- (mark_exp "neg: value" >>
      gvs[virSemanticsTheory.eval_def, AllCaseEqs(), lift_eq, neg_def] >>
      mark_exp "neg: typed operand" >>
      rename1 `eval 64 sg a = EOk (VInt z)` >>
      `in_range 64 i z` by (drule_all eval_ok_typed >> simp[has_type_def]) >>
      drule atomize_correct >>
      disch_then (qspecl_then [`nu`, `N`, `ps with locals := lc`, `i2w z`] mp_tac) >>
      impl_tac >- fs[enc_def] >> strip_tac >> qexists_tac `lc'` >>
      mark_exp "neg: value step" >>
      mp_tac (Q.INST [`ps` |-> `ps with locals := lc'`, `t` |-> `i`] neg_step) >>
      impl_tac >- (fs[] >> first_x_assum irule >> simp[]) >>
      fs[] >> strip_tac >> rpt conj_tac
      >- (irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
          irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc'` >> fs[])
      >- (irule frame_trans >> qexists_tac `lc` >> qexists_tac `n1` >> fs[]) >>
      rw[enc_def] >> irule eval_neg_word >> fs[]) >>
  mark_exp "neg: trap" >>
  gvs[virSemanticsTheory.eval_def, AllCaseEqs(), lift_eq, neg_def] >>
  mark_exp "neg: trap cases" >>
  FIRST [seq_trap_tac >> NO_TAC,
         `in_range 64 i (min_of 64 i)` by
           (drule_all eval_ok_typed >> simp[has_type_def]) >>
         drule atomize_correct >>
         disch_then (qspecl_then [`nu`, `N`, `ps with locals := lc`,
                                  `i2w (min_of 64 i)`] mp_tac) >>
         impl_tac >- fs[enc_def] >> strip_tac >> fs[] >>
         mp_tac (Q.INST [`ps` |-> `ps with locals := lc'`, `t` |-> `i`,
                         `z` |-> `min_of 64 i`] neg_step) >>
         impl_tac >- (fs[] >> first_x_assum irule >> simp[]) >> strip_tac >> fs[] >>
         qexists_tac `r` >> simp[] >>
         irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
         irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc'` >> fs[] >>
         NO_TAC];

(* EArith: checked signed + - * *)
val arith_a_tac : tactic =
  rename1 `eval 64 sg a = EOk (VInt z1)` >>
  imp_res_tac eval_ok_typed >> fs[has_type_def] >>
  qpat_assum `atomize _ n1 _ = _` (fn th => mp_tac (MATCH_MP atomize_correct_alt th)) >>
  disch_then (qspecl_then [`nu`, `N`, `ps with locals := lc`, `i2w z1`] mp_tac) >>
  impl_tac >- (fs[enc_def] >> decide_tac) >> strip_tac >>
  rename1 `evaluate (pa', _) = (NONE, _ with locals := lc2)` >> fs[] >>
  `frame tmp n ps.locals lc2` by
    (irule frame_trans >> qexists_tac `lc` >> qexists_tac `n1` >> fs[]) >>
  `locals_rel nu sg lc2` by metis_tac[frame_locals_rel] >>
  ihq_tac [`n2`, `pb`, `y0`, `n3`, `ps with locals := lc2`, `TInt t`] >> fs[];

val arith_b_tac : tactic =
  rename1 `eval 64 sg b = EOk (VInt z2)` >>
  rename1 `evaluate (pb, _) = (NONE, _ with locals := lc3)` >>
  qpat_assum `atomize _ n3 _ = _` (fn th => mp_tac (MATCH_MP atomize_correct_alt th)) >>
  disch_then (qspecl_then [`nu`, `N`, `ps with locals := lc3`, `i2w z2`] mp_tac) >>
  impl_tac >- (fs[enc_def] >> decide_tac) >> strip_tac >>
  rename1 `evaluate (pb', _) = (NONE, _ with locals := lc4)` >> fs[] >>
  `?w0. FLOOKUP lc4 (tmp n4) = SOME (Val w0)` by fs[temps_ok_def] >>
  mp_tac (Q.INST [`ps` |-> `ps with locals := lc4`, `m` |-> `n4`, `a` |-> `z1`,
                  `b` |-> `z2`, `op` |-> `aop`] checked_step) >>
  impl_tac
  >- (fs[] >> rpt strip_tac >> fs[] >>
      qpat_x_assum `!lc'. frame tmp n2 lc2 lc' ==> _` irule >>
      irule frame_trans >> qexists_tac `lc4` >> qexists_tac `n4` >> simp[] >>
      irule frame_trans >> qexists_tac `lc3` >> qexists_tac `n3` >> simp[]) >>
  strip_tac >> fs[];

val seq4_tac : tactic =
  irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
  irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc2` >> simp[] >>
  irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc3` >> simp[] >>
  irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc4` >> simp[];

val arith_tac : tactic =
  rename1 `EArith aop ea eb t0` >> PURE_REWRITE_TAC[op_cases] >>
  strip_tac >> gvs[AllCaseEqs()] >>
  qpat_x_assum `wt_expr _ _ (EArith _ _ _ _) _`
    (strip_assume_tac o ONCE_REWRITE_RULE[wt_expr_cases]) >>
  gvs[ints_ok_def] >> imp_res_tac atomize_mono >> imp_res_tac compile_exp_mono >>
  ihq_tac [`n`, `pa`, `x0`, `n1`, `ps`, `TInt t`] >> simp[] >> rw[]
  >- (gvs[virSemanticsTheory.eval_def, AllCaseEqs(), lift_eq, arith_checked2] >>
      arith_a_tac >> arith_b_tac >>
      qexists_tac `lc4 |+ (tmp n4, Val (i2w (int_op aop z1 z2)))` >> rpt conj_tac
      >- seq4_tac
      >- (`frame tmp n4 lc4 (lc4 |+ (tmp n4, Val (i2w (int_op aop z1 z2))))` by
            simp[frame_update] >>
          `n <= n2 /\ n <= n3 /\ n <= n4` by decide_tac >>
          metis_tac[frame_trans])
      >- (irule temps_ok_update >> simp[]) >>
      rw[enc_def, panSemTheory.eval_def] >>
      `n4 < n4 + 1` by decide_tac >>
      drule_all frame_lookup_below >> simp[FLOOKUP_UPDATE]) >>
  gvs[virSemanticsTheory.eval_def, AllCaseEqs(), lift_eq, arith_checked2] >>
  FIRST [seq_trap_tac >> NO_TAC,
         arith_a_tac >> qexists_tac `r` >> simp[] >>
         irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
         irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc2` >> simp[] >>
         irule evaluate_seq_stop >> fs[trapped_not_none] >> NO_TAC,
         arith_a_tac >> arith_b_tac >>
         qpat_x_assum `~in_range _ _ _ ==> _` drule >> strip_tac >>
         qexists_tac `r` >> simp[] >> seq4_tac >> NO_TAC];

(* ECmp *)
val cmp_tac : tactic =
  strip_tac >> gvs[AllCaseEqs()] >>
   qpat_x_assum `wt_expr _ _ (ECmp _ _ _) _` (strip_assume_tac o ONCE_REWRITE_RULE[wt_expr_cases]) >>
   gvs[ints_ok_def] >> imp_res_tac compile_exp_mono >> (
   rename1 `compile_exp tmp nu n ea = SOME (pa,xa,n1)` >>
   rename1 `compile_exp tmp nu n1 eb = SOME (pb,yb,n2)` >>
   rename1 `wt_expr _ _ ea tya` >>
   `ty_of ea = tya /\ wf_ty tya` by metis_tac[wt_ty_of, ints_ok_ty_of] >>
   ihq_tac [`n`, `pa`, `xa`, `n1`, `ps`, `tya`] >> simp[] >> rw[]
   >- (gvs[virSemanticsTheory.eval_def, AllCaseEqs()] >>
       `locals_rel nu sg lc` by metis_tac[frame_locals_rel] >>
       ihq_tac [`n1`, `pb`, `yb`, `n2`, `ps with locals := lc`, `ty_of ea`] >> fs[] >>
       rename1 `evaluate (pb, _) = (NONE, _ with locals := lc2)` >>
       qexists_tac `lc2` >> rpt conj_tac
       >- (irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[])
       >- (irule frame_trans >> qexists_tac `lc` >> qexists_tac `n1` >> fs[])
       >- simp[] >>
       rpt strip_tac >> irule eval_cmp_word >>
       imp_res_tac eval_ok_typed >> fs[] >>
       qexists_tac `va` >> qexists_tac `vb` >> fs[] >> rpt conj_tac >>
       TRY (qpat_x_assum `!lc'. frame tmp n1 lc lc' ==> _` irule >>
            irule frame_trans >> qexists_tac `lc2` >> qexists_tac `n2` >> fs[] >> NO_TAC) >>
       first_x_assum irule >> simp[]) >>
   gvs[virSemanticsTheory.eval_def, AllCaseEqs()]
   >- (`locals_rel nu sg lc` by metis_tac[frame_locals_rel] >>
       ihq_tac [`n1`, `pb`, `yb`, `n2`, `ps with locals := lc`, `ty_of ea`] >> fs[] >>
       qexists_tac `r` >> simp[] >>
       irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[]) >>
   qexists_tac `r` >> simp[] >> irule evaluate_seq_stop >> fs[trapped_not_none]);

(* EAnd and EOr: the right side's statements run under an if *)
fun short_prefix_tac c : tactic =
   `n1 <= n2 /\ n2 < N` by decide_tac >>
   `?w0. FLOOKUP lc (tmp n2) = SOME (Val w0)` by fs[temps_ok_def] >>
   qabbrev_tac [QUOTE ("lcA = lc |+ (tmp n2, Val (i2w " ^ c ^ "))")] >>
   `evaluate (Assign Local (tmp n2) (Const ^(intSyntax.term_of_int (Arbint.fromString c))),
              ps with locals := lc) = (NONE, ps with locals := lcA)` by
     fs[evaluate_def, is_valid_value_def, shape_of_def, set_var_def, Abbr `lcA`,
        panSemTheory.eval_def] >>
   `frame tmp n1 lc lcA` by simp[Abbr `lcA`, frame_update] >>
   `frame tmp n ps.locals lcA` by
     (irule frame_trans >> qexists_tac `lc` >> qexists_tac `n1` >> fs[]) >>
   `temps_ok tmp N lcA` by (simp[Abbr `lcA`] >> irule temps_ok_update >> simp[]) >>
   `FLOOKUP lcA (tmp n2) = SOME (Val (i2w ^(intSyntax.term_of_int (Arbint.fromString c))))` by
     simp[Abbr `lcA`, FLOOKUP_UPDATE] >>
   first_assum (drule_then assume_tac) >> fs[] >>
   drule eval_cmp_bool_const >> strip_tac;


val skip_ok_tac : tactic =
   gvs[is_skip_def] >> drule compile_exp_skip >> strip_tac >> gvs[] >>
   drule_all compile_pure_any_state >> strip_tac >>
   gvs[virSemanticsTheory.eval_def, AllCaseEqs(), has_type_bool] >>
   qexists_tac `lc` >> simp[] >> rpt strip_tac >>
   `frame tmp n ps.locals lc'` by (irule frame_trans >> qexists_tac `lc` >> qexists_tac `n1` >> fs[]) >>
   `locals_rel nu sg (ps with locals := lc').locals` by (simp[] >> metis_tac[frame_locals_rel]) >>
   res_tac >> fs[panSemTheory.eval_def, wordSemTheory.word_op_def] >> rw[enc_def];

val skip_trap_tac : tactic =
   gvs[is_skip_def] >> drule compile_exp_skip >> strip_tac >> gvs[] >>
   drule_all compile_pure_any_state >> strip_tac >>
   gvs[virSemanticsTheory.eval_def, AllCaseEqs()] >> metis_tac[];

(* the right side runs: c1 is the test that holds *)
fun short_run_tac c ty : tactic =
   short_prefix_tac c >>
   `locals_rel nu sg lcA` by metis_tac[frame_locals_rel] >>
   ihq_tac [`n1`, `pb`, `yb`, `n2`, `ps with locals := lcA`, `TBool`] >> fs[] >>
   rename1 `evaluate (pb, _) = (NONE, _ with locals := lcB)` >>
   `?w1. FLOOKUP lcB (tmp n2) = SOME (Val w1)` by fs[temps_ok_def] >>
   `eval (ps with locals := lcB) yb = SOME (Val (enc (VBool r)))` by
     (first_x_assum irule >> simp[]) >>
   qexists_tac `lcB |+ (tmp n2, Val (enc (VBool r)))` >> rpt conj_tac
   >- (irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
       irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lcA` >> simp[] >>
       irule EQ_TRANS >>
       qexists_tac `evaluate (Seq pb (Assign Local (tmp n2) yb), ps with locals := lcA)` >>
       conj_tac >- (irule evaluate_if_true >> qexists_tac `1w` >> fs[]) >>
       irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lcB` >> simp[] >>
       fs[evaluate_def, is_valid_value_def, shape_of_def, set_var_def])
   >- (`frame tmp n2 lcB (lcB |+ (tmp n2, Val (enc (VBool r))))` by simp[frame_update] >>
       `n <= n2` by decide_tac >> metis_tac[frame_trans])
   >- (irule temps_ok_update >> simp[]) >>
   rw[panSemTheory.eval_def] >> `n2 < n2 + 1` by decide_tac >>
   drule_all frame_lookup_below >> simp[FLOOKUP_UPDATE];

(* the left side decides *)
fun short_skip_tac c : tactic =
   short_prefix_tac c >>
   qexists_tac `lcA` >> rpt conj_tac
   >- (irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
       irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lcA` >> simp[] >>
       irule EQ_TRANS >> qexists_tac `evaluate (Skip, ps with locals := lcA)` >> conj_tac
       >- (irule evaluate_if_false >> fs[]) >> simp[evaluate_def])
   >- fs[] >- fs[] >>
   rw[panSemTheory.eval_def, enc_def] >> `n2 < n2 + 1` by decide_tac >>
   drule_all frame_lookup_below >> simp[i2w_pos];

fun short_trap_run_tac c : tactic =
   short_prefix_tac c >> `locals_rel nu sg lcA` by metis_tac[frame_locals_rel] >>
   ihq_tac [`n1`, `pb`, `yb`, `n2`, `ps with locals := lcA`, `TBool`] >> fs[] >>
   qexists_tac `r` >> simp[] >>
   irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lc` >> simp[] >>
   irule evaluate_seq_none_eq >> qexists_tac `ps with locals := lcA` >> simp[] >>
   irule EQ_TRANS >>
   qexists_tac `evaluate (Seq pb (Assign Local (tmp n2) yb), ps with locals := lcA)` >>
   conj_tac >- (irule evaluate_if_true >> qexists_tac `1w` >> fs[]) >>
   irule evaluate_seq_stop >> fs[trapped_not_none];

fun short_case_tac c pat : tactic =
   strip_tac >> gvs[AllCaseEqs()] >>
   qpat_x_assum pat (strip_assume_tac o ONCE_REWRITE_RULE[wt_expr_cases]) >>
   gvs[ints_ok_def] >> imp_res_tac compile_exp_mono >> (
   rename1 `compile_exp tmp nu n ea = SOME (pa,xa,n1)` >>
   rename1 `compile_exp tmp nu n1 eb = SOME (pb,yb,n2)` >>
   ihq_tac [`n`, `pa`, `xa`, `n1`, `ps`, `TBool`] >> simp[] >> rw[] >>
   FIRST [skip_ok_tac >> NO_TAC, skip_trap_tac >> NO_TAC,
          gvs[virSemanticsTheory.eval_def, AllCaseEqs()] >>
          FIRST [short_run_tac c `TBool` >> NO_TAC, short_skip_tac c >> NO_TAC,
                 seq_trap_tac >> NO_TAC, short_trap_run_tac c >> NO_TAC]]);


(* ECast *)
val cast_tac : tactic =
  strip_tac >> gvs[AllCaseEqs()] >>
   qpat_x_assum `wt_expr _ _ (ECast _ _ _) _` (strip_assume_tac o ONCE_REWRITE_RULE[wt_expr_cases]) >>
   gvs[ints_ok_def] >> imp_res_tac compile_exp_mono >> (
   rename1 `compile_exp tmp nu n ea = SOME (pa,xa,n1)` >>
   rename1 `wt_expr _ _ ea (TInt tf)` >>
   ihq_tac [`n`, `pa`, `xa`, `n1`, `ps`, `TInt tf`] >> simp[] >> rw[] >>
   gvs[virSemanticsTheory.eval_def, AllCaseEqs()] >>
   mark_exp "cast: choose result case" >>
   TRY (qpat_assum `eval 64 sg _ = ETrap` (K ALL_TAC) >> metis_tac[] >> NO_TAC) >>
   rename1 `eval 64 sg ea = EOk (VInt z)` >>
   imp_res_tac eval_ok_typed >> fs[has_type_def] >>
   qexists_tac `lc` >> simp[] >> rpt strip_tac >>
   qpat_x_assum `!lc'. frame tmp n1 lc lc' ==> _` (drule_then assume_tac) >>
   fs[enc_def] >> drule_all eval_cast_word >> simp[]);

(* The translation of expressions is correct. For a well-typed expression
   whose integer types are VIR's, compiled with temporaries tmp n ..
   tmp (n' - 1) (declared in the Pancake state, and named apart from the
   variables), in a Pancake state whose locals hold the VIR environment's
   values (locals_rel) and whose FFI never returns from fc_trap:
   - if the VIR expression has a value v, the prelude pr runs to the end,
     changing only those temporaries, and leaves p evaluating to v's word,
     even after any later change to temporaries from n' on;
   - if the VIR expression traps, the prelude stops at the call of
     fc_trap. *)
Theorem compile_exp_correct:
  !e n pr p n' (ps : (64, 'ffi) panSem$state) ty.
    compile_exp tmp nu n e = SOME (pr, p, n') /\ names_ok nu tmp /\
    ints_ok e /\ wt_expr 64 G e ty /\ wt_env 64 G sg /\
    locals_rel nu sg ps.locals /\ temps_ok tmp N ps.locals /\ n' <= N /\
    trap_stops ps.ffi ==>
    n <= n' /\
    (!v. eval 64 sg e = EOk v ==>
       ?lc. evaluate (pr, ps) = (NONE, ps with locals := lc) /\
            frame tmp n ps.locals lc /\ temps_ok tmp N lc /\
            !lc'. frame tmp n' lc lc' ==>
                  eval (ps with locals := lc') p = SOME (Val (enc v))) /\
    (eval 64 sg e = ETrap ==>
       ?r. evaluate (pr, ps) = (r, ps with locals := FEMPTY) /\ trapped r)
Proof
  mark_exp "induction" >> Induct >> rpt gen_tac >> strip_tac >>
  mark_exp "pure split" >> split_pure_tac >> TRY (pure_tac >> NO_TAC) >>
  qpat_x_assum `compile_exp _ _ _ _ = _` mp_tac >> simp[Once compile_exp_def] >>
  gvs[compile_pure_def]
  >| [mark_exp "not" >> not_tac, mark_exp "neg" >> neg_tac,
      mark_exp "arith" >> arith_tac, mark_exp "cmp" >> cmp_tac,
      mark_exp "and" >> short_case_tac "0" `wt_expr _ _ (EAnd _ _) _`,
      mark_exp "or" >> short_case_tac "1" `wt_expr _ _ (EOr _ _) _`,
      mark_exp "cast" >> cast_tac]
QED
