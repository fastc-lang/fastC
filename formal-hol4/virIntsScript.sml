(*
  The integer model of VIR, ported from formal/theories/Ints.v (#240).

  This is the formal counterpart of the "Widths" and "Trap, wrap, or
  undefined" sections of docs/vir.md, and of the integer helpers of
  crates/fastc/src/vir/eval.rs (wrap, arith, bit).

  Integers are mathematical integers kept in the range of their type. An
  integer type is iN, uN (N in {8, 16, 32, 64}) or usize. The width of
  usize is a parameter w of the whole semantics: VIR asks every question at
  w = 32 (wasm32) and at w = 64 (every other target), and a proof must hold
  at both. The Rust reference evaluator, and the Pancake backend, run at
  w = 64.
*)
Theory virInts
Ancestors
  integer int_bitwise
Libs
  intLib

(* An integer type. size = T is usize; then bits is 64 and signed is F. *)
Datatype:
  ity = <| bits : num; signed : bool; size : bool |>
End

(* The integer types VIR has. *)
Definition wf_ity_def:
  wf_ity t =
    if t.size then t.bits = 64 /\ ~t.signed
    else t.bits = 8 \/ t.bits = 16 \/ t.bits = 32 \/ t.bits = 64
End

(* The width of usize: 32 or 64. *)
Definition wf_width_def:
  wf_width (w:num) <=> w = 32 \/ w = 64
End

(* The width of t on a target whose usize has w bits. (W is the W
   combinator in HOL, hence w.) *)
Definition width_def:
  width (w:num) t = if t.size then w else t.bits
End

Definition modulus_def:
  modulus w t = (&(2 ** width w t)) : int
End

Definition min_of_def:
  min_of w t : int = if t.signed then -&(2 ** (width w t - 1)) else 0
End

Definition max_of_def:
  max_of w t : int =
    if t.signed then &(2 ** (width w t - 1)) - 1 else &(2 ** width w t) - 1
End

Definition in_range_def:
  in_range w t (v:int) <=> min_of w t <= v /\ v <= max_of w t
End

(* v reduced to t's range, as a two's-complement conversion does: modulo
   2^width, then re-centred for a signed type. *)
Definition wrap_def:
  wrap w t (v:int) =
    let r = v % modulus w t in
      if t.signed /\ max_of w t < r then r - modulus w t else r
End

(* The result of an operation: a number, or a trap (the C calls fc_trap). *)
Datatype:
  ires = IOk int | ITrap
End

(* A signed result traps when it doesn't fit; an unsigned one wraps. This
   is <<'s rule (and, where it can't matter, / and %'s). *)
Definition fit_def:
  fit w t z =
    if t.signed then (if in_range w t z then IOk z else ITrap)
    else IOk (wrap w t z)
End

(* An exact result traps when it doesn't fit, signed or unsigned: the rule
   of + - * (for unsigned types since 1.6, RFC 0033). *)
Definition checked_def:
  checked w t z = if in_range w t z then IOk z else ITrap
End

Datatype:
  arith_op = Add | Sub | Mul | Div | Rem
End

Datatype:
  bit_op = BAnd | BOr | BXor | Shl | Shr
End

Datatype:
  cmp_op = Eq | Ne | Lt | Le | Gt | Ge
End

(* + - * / % at type t. + - * trap when the exact result doesn't fit,
   signed or unsigned (unsigned since 1.6, RFC 0033: a result below 0
   doesn't fit either); / and % trap on a zero divisor and, signed, on
   MIN / -1 and MIN % -1.
   Division truncates toward zero, as in C (quot / rem). *)
Definition arith_def:
  arith w op x y t =
    case op of
      Add => checked w t (x + y)
    | Sub => checked w t (x - y)
    | Mul => checked w t (x * y)
    | _ =>
        if y = 0 \/ (t.signed /\ x = min_of w t /\ y = -1) then ITrap
        else fit w t (if op = Div then x quot y else x rem y)
End

(* Wrapping + - * at type t (RFC 0033): the exact result wrapped to t,
   never a trap. VIR builds them at unsigned types only, for the
   arithmetic of an @overflow(wrap) function (vir::Expr::Wrap). It never
   builds a wrapping / or %; those are arith's, which is what they would
   be (an unsigned quotient or remainder fits its type). *)
Definition wrapping_def:
  wrapping w op x y t =
    case op of
      Add => IOk (wrap w t (x + y))
    | Sub => IOk (wrap w t (x - y))
    | Mul => IOk (wrap w t (x * y))
    | _ => arith w op x y t
End

(* The bits of x at t's width, as an unsigned number. *)
Definition bits_of_def:
  bits_of w t x = x % modulus w t
End

(* Bitwise operators and shifts. & | ^ act on the bits and give the value
   back at t. A shift traps on a count outside [0, width); signed << traps
   when x * 2^n doesn't fit, unsigned << wraps; >> is arithmetic (floor
   division by 2^n) for a signed value. *)
Definition bit_def:
  bit w op x y t =
    case op of
      BAnd => IOk (wrap w t (int_and (bits_of w t x) (bits_of w t y)))
    | BOr => IOk (wrap w t (int_or (bits_of w t x) (bits_of w t y)))
    | BXor => IOk (wrap w t (int_xor (bits_of w t x) (bits_of w t y)))
    | _ =>
        if y < 0 \/ &(width w t) <= y then ITrap
        else if op = Shr then IOk (x / &(2 ** Num y))
        else fit w t (x * &(2 ** Num y))
End

(* Negation: signed traps at MIN; unsigned is 0 - x, which traps unless x
   is 0 (since 1.6, RFC 0033). *)
Definition neg_def:
  neg w x t =
    if t.signed then (if x = min_of w t then ITrap else IOk (-x))
    else (if x = 0 then IOk 0 else ITrap)
End

(* ~x: exact for signed values (-x - 1); max - x for unsigned ones. *)
Definition bitnot_def:
  bitnot w x t = if t.signed then -x - 1 else max_of w t - x
End

(* ------------------------------------------------------------------ *)
(* Facts about the model                                               *)
(* ------------------------------------------------------------------ *)

Theorem width_cases:
  wf_width w /\ wf_ity t ==>
  width w t = 8 \/ width w t = 16 \/ width w t = 32 \/ width w t = 64
Proof
  rw[wf_width_def, wf_ity_def, width_def] >> gvs[]
QED

(* The modulus is twice the half-range h = 2^(width - 1), and h >= 1. *)
Theorem modulus_half:
  wf_width w /\ wf_ity t ==>
  modulus w t = 2 * &(2 ** (width w t - 1)) /\ 1 <= &(2 ** (width w t - 1)) : int
Proof
  strip_tac >> drule_all width_cases >> rw[modulus_def] >> gvs[]
QED

Theorem in_range_alt:
  wf_width w /\ wf_ity t ==>
  (in_range w t v <=>
     if t.signed then -&(2 ** (width w t - 1)) <= v /\ v < &(2 ** (width w t - 1))
     else 0 <= v /\ v < modulus w t)
Proof
  strip_tac >> drule_all modulus_half >>
  rw[in_range_def, min_of_def, max_of_def, modulus_def] >> intLib.ARITH_TAC
QED

(* Every wrapped value is in range. *)
Theorem wrap_in_range:
  wf_width w /\ wf_ity t ==> in_range w t (wrap w t v)
Proof
  strip_tac >> drule_all modulus_half >> strip_tac >>
  qabbrev_tac `h = &(2 ** (width w t - 1)) : int` >>
  `0 < modulus w t` by intLib.ARITH_TAC >>
  `modulus w t <> 0` by intLib.ARITH_TAC >>
  drule INT_MOD_BOUNDS >> disch_then (qspec_then `v` strip_assume_tac) >> gs[] >>
  drule_all in_range_alt >> strip_tac >>
  rw[wrap_def, max_of_def] >> gvs[] >> intLib.ARITH_TAC
QED

(* Wrapping a value that is already in range changes nothing. *)
Theorem wrap_id:
  wf_width w /\ wf_ity t /\ in_range w t v ==> wrap w t v = v
Proof
  strip_tac >> drule_all modulus_half >> strip_tac >>
  qabbrev_tac `h = &(2 ** (width w t - 1)) : int` >>
  `0 < modulus w t` by intLib.ARITH_TAC >>
  `modulus w t <> 0` by intLib.ARITH_TAC >>
  drule_all in_range_alt >> strip_tac >> gvs[] >>
  Cases_on `t.signed` >> gvs[]
  >- (
    Cases_on `0 <= v`
    >- (
      `v % modulus w t = v` by (irule INT_LESS_MOD >> intLib.ARITH_TAC) >>
      rw[wrap_def, max_of_def] >> intLib.ARITH_TAC) >>
    `v % modulus w t = v + modulus w t` by (
      irule INT_MOD_UNIQUE >> qexists_tac `-1` >> intLib.ARITH_TAC) >>
    rw[wrap_def, max_of_def] >> intLib.ARITH_TAC) >>
  rw[wrap_def] >> irule INT_LESS_MOD >> intLib.ARITH_TAC
QED

(* A successful operation gives a value in range: the model is closed. *)
Theorem fit_in_range:
  wf_width w /\ wf_ity t /\ fit w t z = IOk r ==> in_range w t r
Proof
  rw[fit_def] >> gvs[] >> irule wrap_in_range >> simp[]
QED

Theorem checked_in_range:
  checked w t z = IOk r ==> in_range w t r
Proof
  strip_tac >> Cases_on `in_range w t z` >> gvs[checked_def]
QED

Theorem arith_in_range:
  wf_width w /\ wf_ity t /\ arith w op x y t = IOk r ==> in_range w t r
Proof
  Cases_on `op` >> rw[arith_def] >> metis_tac[fit_in_range, checked_in_range]
QED

Theorem wrapping_in_range:
  wf_width w /\ wf_ity t /\ wrapping w op x y t = IOk r ==> in_range w t r
Proof
  Cases_on `op` >> rw[wrapping_def] >> metis_tac[wrap_in_range, arith_in_range]
QED

Theorem neg_in_range:
  wf_width w /\ wf_ity t /\ in_range w t x /\ neg w x t = IOk r ==>
  in_range w t r
Proof
  rw[neg_def] >> gvs[] >>
  gvs[in_range_def, min_of_def, max_of_def] >> intLib.ARITH_TAC
QED

Theorem bitnot_in_range:
  wf_width w /\ wf_ity t /\ in_range w t x ==> in_range w t (bitnot w x t)
Proof
  rw[bitnot_def, in_range_def, min_of_def, max_of_def] >> gvs[] >>
  intLib.ARITH_TAC
QED

(* An arithmetic right shift of a value in range stays in range. With
   x = k * c + r, 0 <= r < c, c = 2^n >= 1: for k >= 0, k <= k * c <= x;
   for k < 0, k < min would give x < k * c + c <= min. *)
Theorem shiftr_in_range:
  wf_width w /\ wf_ity t /\ in_range w t x ==>
  in_range w t (x / &(2 ** n))
Proof
  strip_tac >>
  `min_of w t <= 0 /\ 0 <= max_of w t` by (
    drule_all width_cases >> rw[min_of_def, max_of_def] >> gvs[]) >>
  qabbrev_tac `c = &(2 ** n) : int` >>
  `1 <= c` by (
    simp[Abbr `c`] >> `0 < 2 ** n` by simp[arithmeticTheory.ZERO_LT_EXP] >>
    decide_tac) >>
  `c <> 0 /\ ~(c < 0)` by intLib.ARITH_TAC >>
  qspec_then `c` mp_tac INT_DIVISION >> impl_tac >- simp[] >>
  disch_then (qspec_then `x` strip_assume_tac) >> gs[] >>
  qabbrev_tac `k = x / c` >> qabbrev_tac `r = x % c` >>
  qabbrev_tac `m = min_of w t` >> gvs[in_range_def] >>
  Cases_on `0 <= k`
  >- (
    `0 <= k * (c - 1)` by (irule INT_LE_MUL >> intLib.ARITH_TAC) >>
    gs[INT_SUB_LDISTRIB, INT_MUL_RID] >> intLib.ARITH_TAC) >>
  `m <= k` by (
    spose_not_then strip_assume_tac >>
    `0 <= (m - 1 - k) * c` by (irule INT_LE_MUL >> intLib.ARITH_TAC) >>
    `0 <= (-m) * (c - 1)` by (irule INT_LE_MUL >> intLib.ARITH_TAC) >>
    gs[INT_SUB_RDISTRIB, INT_SUB_LDISTRIB, INT_MUL_LID, INT_MUL_RID,
       GSYM INT_NEG_LMUL] >>
    intLib.ARITH_TAC) >>
  intLib.ARITH_TAC
QED

Theorem bit_in_range:
  wf_width w /\ wf_ity t /\ in_range w t x /\ bit w op x y t = IOk r ==>
  in_range w t r
Proof
  Cases_on `op` >> rw[bit_def] >> gvs[] >>
  metis_tac[wrap_in_range, fit_in_range, shiftr_in_range]
QED

(* HOL4's evaluator (EVAL) does not reduce a zero dividend over a negative
   divisor ("0 quot -3" stays as it is). These equations, added to it,
   let the evaluator of virExecScript.sml compute such a division. *)
Theorem zero_div_neg_any:
  0 < m ==> (0 quot -&m = 0) /\ (0 rem -&m = 0) /\ (0 / -&m = 0) : bool
Proof
  rpt strip_tac >> FIRST [irule INT_QUOT_0, irule INT_REM0, irule INT_DIV_0] >>
  gvs[]
QED

Theorem zero_div_neg[compute]:
  (0 quot -&(NUMERAL (BIT1 n)) = 0) /\ (0 quot -&(NUMERAL (BIT2 n)) = 0) /\
  (0 rem -&(NUMERAL (BIT1 n)) = 0) /\ (0 rem -&(NUMERAL (BIT2 n)) = 0) /\
  (0 / -&(NUMERAL (BIT1 n)) = 0) /\ (0 / -&(NUMERAL (BIT2 n)) = 0) : bool
Proof
  `0n < NUMERAL (BIT1 n) /\ 0n < NUMERAL (BIT2 n)` by (
    PURE_REWRITE_TAC [arithmeticTheory.NUMERAL_DEF, arithmeticTheory.BIT1,
                      arithmeticTheory.BIT2] >>
    DECIDE_TAC) >>
  metis_tac[zero_div_neg_any]
QED

(* ------------------------------------------------------------------ *)
(* The unit tests of crates/fastc/src/vir/eval.rs, by evaluation       *)
(* ------------------------------------------------------------------ *)

Theorem eval_rs_examples:
  wrap 64 <| bits := 8; signed := F; size := F |> 300 = 44 /\
  wrap 64 <| bits := 8; signed := T; size := F |> 200 = -56 /\
  wrap 64 <| bits := 64; signed := F; size := T |> (-1) = 18446744073709551615 /\
  wrap 32 <| bits := 64; signed := F; size := T |> (-1) = 4294967295 /\
  arith 64 Div (-7) 2 <| bits := 8; signed := T; size := F |> = IOk (-3) /\
  arith 64 Div (-128) (-1) <| bits := 8; signed := T; size := F |> = ITrap /\
  arith 64 Rem 1 0 <| bits := 8; signed := T; size := F |> = ITrap /\
  arith 64 Mul 100 3 <| bits := 8; signed := F; size := F |> = ITrap /\
  arith 64 Mul 85 3 <| bits := 8; signed := F; size := F |> = IOk 255 /\
  arith 64 Sub 2 3 <| bits := 64; signed := F; size := T |> = ITrap /\
  wrapping 64 Mul 100 3 <| bits := 8; signed := F; size := F |> = IOk 44 /\
  wrapping 64 Mul 9223372036854775808 6 <| bits := 64; signed := F; size := F |> = IOk 0 /\
  wrapping 64 Sub 2 3 <| bits := 64; signed := F; size := T |> = IOk 18446744073709551615 /\
  wrapping 32 Sub 2 3 <| bits := 64; signed := F; size := T |> = IOk 4294967295 /\
  neg 64 5 <| bits := 8; signed := F; size := F |> = ITrap /\
  neg 64 0 <| bits := 8; signed := F; size := F |> = IOk 0 /\
  arith 64 Add 2147483647 1 <| bits := 32; signed := T; size := F |> = ITrap /\
  bit 64 Shr (-8) 1 <| bits := 8; signed := T; size := F |> = IOk (-4) /\
  bit 64 Shl 64 1 <| bits := 8; signed := T; size := F |> = ITrap /\
  bit 64 Shl 200 1 <| bits := 8; signed := F; size := F |> = IOk 144 /\
  bit 64 Shl 1 32 <| bits := 32; signed := T; size := F |> = ITrap /\
  bit 64 Shl (-1) 3 <| bits := 32; signed := T; size := F |> = IOk (-8) /\
  neg 64 (-128) <| bits := 8; signed := T; size := F |> = ITrap /\
  arith 64 Div 0 (-128) <| bits := 8; signed := T; size := F |> = IOk 0 /\
  arith 64 Rem 0 (-3) <| bits := 32; signed := T; size := F |> = IOk 0
Proof
  EVAL_TAC
QED
