(** * Type safety of VIR expressions

    A well-typed expression, in an environment whose variables hold
    values of their types, never gets stuck: it traps, or it gives a
    value of its type.  In particular every integer result is in its
    type's range, at both widths of [usize]: the integer model of
    docs/vir.md is closed.  This is what lets the C fastC emits compute
    each operation at its type's width with no undefined behaviour once
    its checks have passed. *)

From Stdlib Require Import ZArith String Lia Bool.
From FastcVir Require Import Ints Syntax Semantics.
Open Scope Z_scope.

(** Types of the variables in scope. *)
Definition tenv := string -> option ty.

Inductive wt_expr (W : Z) (Γ : tenv) : expr -> ty -> Prop :=
  | wt_bool : forall b, wt_expr W Γ (EBool b) TBool
  | wt_int : forall z t, wf_ity t -> in_range W t z -> wt_expr W Γ (EInt z t) (TInt t)
  | wt_var : forall x τ, Γ x = Some τ -> wt_expr W Γ (EVar x τ) τ
  | wt_not : forall a, wt_expr W Γ a TBool -> wt_expr W Γ (ENot a) TBool
  | wt_neg : forall a t, wf_ity t -> wt_expr W Γ a (TInt t) -> wt_expr W Γ (ENeg a t) (TInt t)
  | wt_arith : forall op a b t, wf_ity t ->
      wt_expr W Γ a (TInt t) -> wt_expr W Γ b (TInt t) ->
      wt_expr W Γ (EArith op a b t) (TInt t)
  | wt_wrap : forall op a b t, wf_ity t ->
      wt_expr W Γ a (TInt t) -> wt_expr W Γ b (TInt t) ->
      wt_expr W Γ (EWrap op a b t) (TInt t)
  | wt_cmp : forall op a b τ,
      wt_expr W Γ a τ -> wt_expr W Γ b τ -> wt_expr W Γ (ECmp op a b) TBool
  | wt_and : forall a b,
      wt_expr W Γ a TBool -> wt_expr W Γ b TBool -> wt_expr W Γ (EAnd a b) TBool
  | wt_or : forall a b,
      wt_expr W Γ a TBool -> wt_expr W Γ b TBool -> wt_expr W Γ (EOr a b) TBool
  | wt_cast : forall a from to, wf_ity to ->
      wt_expr W Γ a (TInt from) -> wt_expr W Γ (ECast a from to) (TInt to)
  | wt_bit : forall op a b t, wf_ity t ->
      wt_expr W Γ a (TInt t) -> wt_expr W Γ b (TInt t) ->
      wt_expr W Γ (EBit op a b t) (TInt t)
  | wt_bitnot : forall a t, wf_ity t ->
      wt_expr W Γ a (TInt t) -> wt_expr W Γ (EBitNot a t) (TInt t).

(** Every variable in scope holds a value of its type. *)
Definition wt_env (W : Z) (Γ : tenv) (σ : env) : Prop :=
  forall x τ, Γ x = Some τ -> exists v, σ x = Some v /\ has_type W v τ.

Lemma has_type_int : forall W v t, has_type W v (TInt t) -> exists z, v = VInt z /\ in_range W t z.
Proof. intros W [z|b] t H; simpl in H; [eauto|contradiction]. Qed.

Lemma has_type_bool : forall W v, has_type W v TBool -> exists b, v = VBool b.
Proof. intros W [z|b] H; simpl in H; [contradiction|eauto]. Qed.

Lemma compare_values_typed : forall W op τ va vb,
  has_type W va τ -> has_type W vb τ -> exists r, compare_values op va vb = Some r.
Proof.
  intros W op τ [x|x] [y|y] Ha Hb; destruct τ; simpl in *; try contradiction; eauto.
Qed.

Lemma lift_typed : forall W t r, (forall z, r = IOk z -> in_range W t z) ->
  lift r = ETrap \/ exists v, lift r = EOk v /\ has_type W v (TInt t).
Proof.
  intros W t [z|] H; simpl; [right; eexists; split; [reflexivity|apply H; reflexivity]|left; reflexivity].
Qed.

(** The outcome of a well-typed expression. *)
Definition safe (W : Z) (r : eres) (τ : ty) : Prop :=
  r = ETrap \/ exists v, r = EOk v /\ has_type W v τ.

(** Type safety: a well-typed expression traps or yields a value of its
    type; it is never stuck. *)
Theorem eval_type_safe : forall W Γ σ e τ,
  wf_width W -> wt_expr W Γ e τ -> wt_env W Γ σ -> safe W (eval W σ e) τ.
Proof.
  intros W Γ σ e τ HW Hwt Henv.
  induction Hwt; simpl; unfold safe in *.
  - right; eexists; split; [reflexivity|exact I].
  - right; eexists; split; [reflexivity|assumption].
  - destruct (Henv x τ H) as [v [Hx Hv]]. rewrite Hx. right; eauto.
  - destruct IHHwt as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_bool W v Hv) as [b ->]. right; eexists; split; [reflexivity|exact I].
  - destruct IHHwt as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_int W v t Hv) as [x [-> Hx]].
    apply lift_typed. intros z Hz. eapply neg_in_range; eassumption.
  - destruct IHHwt1 as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_int W v t Hv) as [x [-> Hx]].
    destruct IHHwt2 as [->|[w [-> Hw]]]; [left; reflexivity|].
    destruct (has_type_int W w t Hw) as [y [-> Hy]].
    apply lift_typed. intros z Hz. eapply arith_in_range; eassumption.
  - destruct IHHwt1 as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_int W v t Hv) as [x [-> Hx]].
    destruct IHHwt2 as [->|[w [-> Hw]]]; [left; reflexivity|].
    destruct (has_type_int W w t Hw) as [y [-> Hy]].
    apply lift_typed. intros z Hz. eapply wrapping_in_range; eassumption.
  - destruct IHHwt1 as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct IHHwt2 as [->|[w [-> Hw]]]; [left; reflexivity|].
    destruct (compare_values_typed W op τ v w Hv Hw) as [r ->].
    right; eexists; split; [reflexivity|exact I].
  - destruct IHHwt1 as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_bool W v Hv) as [[|] ->].
    + destruct IHHwt2 as [->|[w [-> Hw]]]; [left; reflexivity|].
      destruct (has_type_bool W w Hw) as [c ->]. right; eexists; split; [reflexivity|exact I].
    + right; eexists; split; [reflexivity|exact I].
  - destruct IHHwt1 as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_bool W v Hv) as [[|] ->].
    + right; eexists; split; [reflexivity|exact I].
    + destruct IHHwt2 as [->|[w [-> Hw]]]; [left; reflexivity|].
      destruct (has_type_bool W w Hw) as [c ->]. right; eexists; split; [reflexivity|exact I].
  - destruct IHHwt as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_int W v from Hv) as [x [-> Hx]].
    right; eexists; split; [reflexivity|]. simpl. apply wrap_in_range; assumption.
  - destruct IHHwt1 as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_int W v t Hv) as [x [-> Hx]].
    destruct IHHwt2 as [->|[w [-> Hw]]]; [left; reflexivity|].
    destruct (has_type_int W w t Hw) as [y [-> Hy]].
    apply lift_typed. intros z Hz. eapply (bit_in_range W op x y t z HW H Hx Hz).
  - destruct IHHwt as [->|[v [-> Hv]]]; [left; reflexivity|].
    destruct (has_type_int W v t Hv) as [x [-> Hx]].
    right; eexists; split; [reflexivity|]. simpl. apply bitnot_in_range; assumption.
Qed.

(** A corollary for conditions: a well-typed condition is a [bool] or
    traps, so [if], loops, [@requires] and the rest never get stuck on
    one. *)
Corollary cond_type_safe : forall W Γ σ e,
  wf_width W -> wt_expr W Γ e TBool -> wt_env W Γ σ ->
  eval W σ e = ETrap \/ exists b, eval W σ e = EOk (VBool b).
Proof.
  intros. destruct (eval_type_safe W Γ σ e TBool H H0 H1) as [H2|[v [H2 H3]]]; [left; assumption|].
  destruct (has_type_bool W v H3) as [b ->]. right; eauto.
Qed.
