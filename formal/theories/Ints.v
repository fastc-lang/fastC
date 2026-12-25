(** * The integer model of VIR

    This file is the formal counterpart of the "Widths" and "Trap, wrap,
    or undefined" sections of [docs/vir.md], and of the integer helpers
    of [crates/fastc/src/vir/eval.rs] ([wrap], [arith], [bit]).

    Integers are mathematical integers ([Z]) kept in the range of their
    type.  An integer type is [iN], [uN] ([N] in {8, 16, 32, 64}) or
    [usize].  The width of [usize] is a parameter [W] of the whole
    semantics: VIR asks every question at [W = 32] (wasm32) and at
    [W = 64] (every other target), and a proof must hold at both
    (docs/vir.md, "Widths").  The Rust reference evaluator runs at
    [W = 64]. *)

From Stdlib Require Import ZArith Lia Bool.
Open Scope Z_scope.

(** An integer type.  [size = true] is [usize]; then [bits] is 64 and
    [signed] is [false], as in [vir::IntTy::USIZE]. *)
Record ity := mk_ity { bits : Z; signed : bool; size : bool }.

(** The integer types VIR has: [iN] / [uN] for [N] in {8, 16, 32, 64},
    and [usize]. *)
Definition wf_ity (t : ity) : Prop :=
  if size t then bits t = 64 /\ signed t = false
  else bits t = 8 \/ bits t = 16 \/ bits t = 32 \/ bits t = 64.

(** The width of [usize]: 32 or 64. *)
Definition wf_width (W : Z) : Prop := W = 32 \/ W = 64.

(** The width of [t] on a target whose [usize] has [W] bits. *)
Definition width (W : Z) (t : ity) : Z := if size t then W else bits t.

Definition modulus (W : Z) (t : ity) : Z := 2 ^ width W t.

Definition min_of (W : Z) (t : ity) : Z :=
  if signed t then - 2 ^ (width W t - 1) else 0.

Definition max_of (W : Z) (t : ity) : Z :=
  if signed t then 2 ^ (width W t - 1) - 1 else 2 ^ width W t - 1.

Definition in_range (W : Z) (t : ity) (v : Z) : Prop :=
  min_of W t <= v <= max_of W t.

Definition in_rangeb (W : Z) (t : ity) (v : Z) : bool :=
  (min_of W t <=? v) && (v <=? max_of W t).

(** [v] reduced to [t]'s range, as a two's-complement conversion does:
    modulo [2^width], then re-centred for a signed type.  This is the
    conversion of a cast to an unsigned type, the wrap of unsigned
    arithmetic, and (signed) what VIR's casts do to a value that fits
    (it is the identity there; see [wrap_id]). *)
Definition wrap (W : Z) (t : ity) (v : Z) : Z :=
  let r := v mod modulus W t in
  if signed t && (max_of W t <? r) then r - modulus W t else r.

(** The result of an operation, before it is a value: a number, or a
    trap (a runtime safety check fires; the C calls [fc_trap()]). *)
Inductive ires := IOk (z : Z) | ITrap.

(** A signed result traps when it doesn't fit; an unsigned one wraps.
    This is [<<]'s rule (and, where it can't matter, [/]'s and [%]'s). *)
Definition fit (W : Z) (t : ity) (z : Z) : ires :=
  if signed t then (if in_rangeb W t z then IOk z else ITrap)
  else IOk (wrap W t z).

(** An exact result traps when it doesn't fit, signed or unsigned: the
    rule of [+ - *] (for unsigned types since 1.6, RFC 0033). *)
Definition checked (W : Z) (t : ity) (z : Z) : ires :=
  if in_rangeb W t z then IOk z else ITrap.

Inductive arith_op := Add | Sub | Mul | Div | Rem.
Inductive bit_op := BAnd | BOr | BXor | Shl | Shr.
Inductive cmp_op := Eq | Ne | Lt | Le | Gt | Ge.

(** [+ - * / %] at type [t].  [+ - *] trap when the exact result doesn't
    fit, signed or unsigned (unsigned since 1.6, RFC 0033: a result below
    0 doesn't fit either); [/] and [%] trap on a zero divisor and, signed, on
    [MIN / -1] and [MIN % -1] (since 1.3, #149).  Division truncates
    toward zero, as in C ([Z.quot] / [Z.rem]). *)
Definition arith (W : Z) (op : arith_op) (x y : Z) (t : ity) : ires :=
  match op with
  | Add => checked W t (x + y)
  | Sub => checked W t (x - y)
  | Mul => checked W t (x * y)
  | Div | Rem =>
      if (y =? 0) || (signed t && (x =? min_of W t) && (y =? -1)) then ITrap
      else fit W t (match op with Div => Z.quot x y | _ => Z.rem x y end)
  end.

(** Wrapping [+ - *] at type [t] (RFC 0033): the exact result wrapped to
    [t], never a trap.  VIR builds them at unsigned types only, for the
    arithmetic of an [@overflow(wrap)] function ([vir::Expr::Wrap]).  It
    never builds a wrapping [/] or [%]; those are [arith]'s, which is what
    they would be (an unsigned quotient or remainder fits its type). *)
Definition wrapping (W : Z) (op : arith_op) (x y : Z) (t : ity) : ires :=
  match op with
  | Add => IOk (wrap W t (x + y))
  | Sub => IOk (wrap W t (x - y))
  | Mul => IOk (wrap W t (x * y))
  | Div | Rem => arith W op x y t
  end.

(** The bits of [x] at [t]'s width, as an unsigned number. *)
Definition bits_of (W : Z) (t : ity) (x : Z) : Z := x mod modulus W t.

(** Bitwise operators and shifts (#163).  [& | ^] act on the bits and
    give the value back at [t].  A shift traps on a count outside
    [[0, width)]; signed [<<] traps when [x * 2^n] doesn't fit, unsigned
    [<<] wraps; [>>] is arithmetic (sign filling) for a signed value. *)
Definition bit (W : Z) (op : bit_op) (x y : Z) (t : ity) : ires :=
  match op with
  | BAnd => IOk (wrap W t (Z.land (bits_of W t x) (bits_of W t y)))
  | BOr => IOk (wrap W t (Z.lor (bits_of W t x) (bits_of W t y)))
  | BXor => IOk (wrap W t (Z.lxor (bits_of W t x) (bits_of W t y)))
  | Shl | Shr =>
      if (y <? 0) || (width W t <=? y) then ITrap
      else match op with
           | Shr => IOk (Z.shiftr x y)
           | _ => fit W t (x * 2 ^ y)
           end
  end.

(** Negation: signed traps at [MIN] (#40); unsigned is [0 - x], which
    traps unless [x] is 0 (since 1.6, RFC 0033). *)
Definition neg (W : Z) (x : Z) (t : ity) : ires :=
  if signed t then (if x =? min_of W t then ITrap else IOk (- x))
  else (if x =? 0 then IOk 0 else ITrap).

(** [~x]: exact for signed values ([-x - 1]); [max - x] for unsigned
    ones, which is [~x] at the type's width. *)
Definition bitnot (W : Z) (x : Z) (t : ity) : Z :=
  if signed t then - x - 1 else max_of W t - x.

(** ** Facts about the model *)

Lemma width_pos : forall W t, wf_width W -> wf_ity t -> 8 <= width W t <= 64.
Proof.
  unfold wf_width, wf_ity, width; intros W t HW Ht.
  destruct (size t); [lia|]. lia.
Qed.

Lemma modulus_pos : forall W t, wf_width W -> wf_ity t -> 0 < modulus W t.
Proof.
  intros. unfold modulus. apply Z.pow_pos_nonneg; [lia|].
  pose proof (width_pos W t H H0); lia.
Qed.

Lemma modulus_half : forall W t, wf_width W -> wf_ity t ->
  modulus W t = 2 * 2 ^ (width W t - 1).
Proof.
  intros. unfold modulus.
  pose proof (width_pos W t H H0).
  replace (width W t) with (Z.succ (width W t - 1)) at 1 by lia.
  rewrite Z.pow_succ_r by lia. lia.
Qed.

Lemma half_pos : forall W t, wf_width W -> wf_ity t -> 0 < 2 ^ (width W t - 1).
Proof.
  intros. apply Z.pow_pos_nonneg; [lia|].
  pose proof (width_pos W t H H0); lia.
Qed.

Lemma in_rangeb_spec : forall W t v, in_rangeb W t v = true <-> in_range W t v.
Proof.
  unfold in_rangeb, in_range; intros.
  rewrite andb_true_iff, !Z.leb_le. tauto.
Qed.

(** Every wrapped value is in range. *)
Lemma wrap_in_range : forall W t v, wf_width W -> wf_ity t ->
  in_range W t (wrap W t v).
Proof.
  intros W t v HW Ht.
  pose proof (modulus_pos W t HW Ht) as Hm.
  pose proof (modulus_half W t HW Ht) as Hh.
  pose proof (half_pos W t HW Ht) as Hp.
  pose proof (Z.mod_pos_bound v (modulus W t) Hm) as Hb.
  unfold wrap, in_range, min_of, max_of.
  unfold modulus in *.
  destruct (signed t) eqn:Hs; simpl.
  - destruct (2 ^ (width W t - 1) - 1 <? v mod 2 ^ width W t) eqn:Hlt.
    + apply Z.ltb_lt in Hlt. lia.
    + apply Z.ltb_ge in Hlt. lia.
  - lia.
Qed.

(** Wrapping a value that is already in range changes nothing. *)
Lemma wrap_id : forall W t v, wf_width W -> wf_ity t ->
  in_range W t v -> wrap W t v = v.
Proof.
  intros W t v HW Ht Hr.
  pose proof (modulus_pos W t HW Ht) as Hm.
  pose proof (modulus_half W t HW Ht) as Hh.
  pose proof (half_pos W t HW Ht) as Hp.
  unfold wrap, in_range, min_of, max_of in *. unfold modulus in *.
  destruct (signed t) eqn:Hs; simpl.
  - destruct (Z_le_gt_dec 0 v) as [Hnn|Hneg].
    + rewrite Z.mod_small by lia.
      destruct (2 ^ (width W t - 1) - 1 <? v) eqn:E; [apply Z.ltb_lt in E; lia|reflexivity].
    + assert (Hmod : v mod 2 ^ width W t = v + 2 ^ width W t).
      { rewrite <- (Z.mod_small (v + 2 ^ width W t) (2 ^ width W t)) by lia.
        rewrite Z.add_mod, Z.mod_same, Z.add_0_r, Z.mod_mod by lia. reflexivity. }
      rewrite Hmod.
      destruct (2 ^ (width W t - 1) - 1 <? v + 2 ^ width W t) eqn:E;
        [lia|apply Z.ltb_ge in E; lia].
  - apply Z.mod_small. lia.
Qed.

(** A successful operation gives a value in range: the integer model is
    closed. *)
Lemma fit_in_range : forall W t z r, wf_width W -> wf_ity t ->
  fit W t z = IOk r -> in_range W t r.
Proof.
  unfold fit; intros W t z r HW Ht H.
  destruct (signed t).
  - destruct (in_rangeb W t z) eqn:E; inversion H; subst.
    apply in_rangeb_spec; assumption.
  - inversion H; subst. apply wrap_in_range; assumption.
Qed.

Lemma checked_in_range : forall W t z r,
  checked W t z = IOk r -> in_range W t r.
Proof.
  unfold checked; intros W t z r H.
  destruct (in_rangeb W t z) eqn:E; inversion H; subst.
  apply in_rangeb_spec; assumption.
Qed.

Lemma arith_in_range : forall W op x y t r, wf_width W -> wf_ity t ->
  arith W op x y t = IOk r -> in_range W t r.
Proof.
  unfold arith; intros W op x y t r HW Ht H.
  destruct op; try (eapply checked_in_range; eassumption).
  - destruct (_ || _); [discriminate|eapply fit_in_range; eassumption].
  - destruct (_ || _); [discriminate|eapply fit_in_range; eassumption].
Qed.

Lemma wrapping_in_range : forall W op x y t r, wf_width W -> wf_ity t ->
  wrapping W op x y t = IOk r -> in_range W t r.
Proof.
  unfold wrapping; intros W op x y t r HW Ht H.
  destruct op; try (eapply arith_in_range; eassumption);
    inversion H; subst; apply wrap_in_range; assumption.
Qed.

Lemma neg_in_range : forall W x t r, wf_width W -> wf_ity t ->
  in_range W t x -> neg W x t = IOk r -> in_range W t r.
Proof.
  unfold neg; intros W x t r HW Ht Hx H.
  pose proof (half_pos W t HW Ht).
  destruct (signed t) eqn:Hs.
  - destruct (x =? min_of W t) eqn:E; inversion H; subst.
    apply Z.eqb_neq in E.
    unfold in_range, min_of, max_of in *; rewrite Hs in *. lia.
  - destruct (x =? 0) eqn:E; inversion H; subst.
    apply Z.eqb_eq in E; subst. assumption.
Qed.

Lemma bitnot_in_range : forall W x t, wf_width W -> wf_ity t ->
  in_range W t x -> in_range W t (bitnot W x t).
Proof.
  unfold bitnot, in_range, min_of, max_of; intros W x t HW Ht Hx.
  destruct (signed t); lia.
Qed.

(** An arithmetic right shift of a value in range stays in range. *)
Lemma shiftr_in_range : forall W x y t, wf_width W -> wf_ity t ->
  0 <= y -> in_range W t x -> in_range W t (Z.shiftr x y).
Proof.
  intros W x y t HW Ht Hy Hx.
  rewrite Z.shiftr_div_pow2 by assumption.
  assert (Hp : 0 < 2 ^ y) by (apply Z.pow_pos_nonneg; lia).
  pose proof (half_pos W t HW Ht).
  unfold in_range, min_of, max_of in *.
  destruct (signed t).
  - split.
    + destruct (Z_le_gt_dec 0 x).
      * pose proof (Z.div_pos x (2 ^ y) ltac:(lia) Hp). lia.
      * (* x / 2^y >= x for negative x *)
        assert (x <= x / 2 ^ y).
        { apply Z.div_le_lower_bound; [lia|]. nia. }
        lia.
    + destruct (Z_le_gt_dec 0 x).
      * pose proof (Z.div_le_upper_bound x (2 ^ y) x Hp ltac:(nia)). lia.
      * assert (x / 2 ^ y < 0) by (apply Z.div_lt_upper_bound; lia). lia.
  - split.
    + apply Z.div_pos; lia.
    + pose proof (Z.div_le_upper_bound x (2 ^ y) x Hp ltac:(nia)). lia.
Qed.

Lemma bit_in_range : forall W op x y t r, wf_width W -> wf_ity t ->
  in_range W t x -> bit W op x y t = IOk r -> in_range W t r.
Proof.
  unfold bit; intros W op x y t r HW Ht Hx H.
  destruct op;
    try (inversion H; subst; apply wrap_in_range; assumption).
  - destruct (_ || _); [discriminate|eapply fit_in_range; eassumption].
  - destruct (_ || _) eqn:E; [discriminate|].
    apply orb_false_iff in E as [E _]. apply Z.ltb_ge in E.
    inversion H; subst. apply shiftr_in_range; assumption.
Qed.
