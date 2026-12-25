(** * The executable evaluator is sound for the semantics

    Whatever [xrun] (Exec.v, a transcription of [vir/eval.rs]) answers,
    other than "unknown", is a behaviour the big-step semantics
    (Semantics.v) allows: the same return value (or, when the evaluator
    returns a value it does not know, some value), or the same kind of
    halt.  Together with the differential test of [xrun] against the
    Rust evaluator, this ties [vir::eval] to the formal semantics: every
    run on which the two evaluators agree is a run the semantics allows. *)

From Stdlib Require Import ZArith String List Bool Lia.
From FastcVir Require Import Ints Syntax Semantics Exec.
Import ListNotations.
Open Scope Z_scope.

(** [E] approximates [σ]: a known value is the same, an unknown one is
    some value, and the same variables are bound. *)
Definition approx (E : xenv) (σ : env) : Prop :=
  forall x, match E x with
            | None => σ x = None
            | Some (Some v) => σ x = Some v
            | Some None => exists v, σ x = Some v
            end.

Definition xv_match (a : xv) (v : value) : Prop :=
  match a with Some a => a = v | None => True end.

Lemma approx_upd : forall E σ x a v,
  approx E σ -> xv_match a v -> approx (upd E x a) (upd σ x v).
Proof.
  unfold approx, upd; intros E σ x a v H Hm y.
  destruct (String.eqb y x).
  - destruct a; simpl in *; subst; eauto.
  - apply H.
Qed.

Lemma approx_empty : approx xempty empty_env.
Proof. intros x. reflexivity. Qed.

(** What a sound answer about an expression is. *)
Definition xres_sound (W : Z) (σ : env) (e : expr) (r : xres) : Prop :=
  match r with
  | XOk (Some v) => eval W σ e = EOk v
  | XOk None => exists v, eval W σ e = EOk v
  | XTrap => eval W σ e = ETrap
  | XUnknown => True
  end.

Ltac sub_sound IH :=
  match type of IH with
  | context [xeval ?W ?E ?a] =>
      let H := fresh "Hx" in
      destruct (xeval W E a) as [[[?|[|]]|]| |] eqn:H; simpl in IH; simpl;
      try (match type of IH with ex _ => destruct IH as [? IH] end);
      try (match type of IH with _ = _ => rewrite IH end)
  end.

Lemma xeval_sound : forall W E σ e, approx E σ -> xres_sound W σ e (xeval W E e).
Proof.
  intros W E σ e HE.
  induction e; simpl; unfold xres_sound in *; auto.
  - (* EVar *)
    specialize (HE x). destruct (E x) as [[v|]|]; simpl.
    + rewrite HE; reflexivity.
    + destruct HE as [v Hv]; rewrite Hv; eauto.
    + exact I.
  - sub_sound IHe; simpl; eauto.
  - sub_sound IHe; simpl; auto.
    destruct (neg W z t); simpl; reflexivity.
  - sub_sound IHe1; simpl; auto; sub_sound IHe2; simpl; auto.
    destruct (arith W op z z0 t); reflexivity.
  - sub_sound IHe1; simpl; auto; sub_sound IHe2; simpl; auto.
    destruct (wrapping W op z z0 t); reflexivity.
  - (* ECmp: both sides first *)
    destruct (xeval W E e1) as [[va|]| |] eqn:H1; simpl in IHe1; simpl; auto;
    destruct (xeval W E e2) as [[vb|]| |] eqn:H2; simpl in IHe2; simpl; auto;
    try (match type of IHe1 with ex _ => destruct IHe1 as [? IHe1] end);
    try (match type of IHe2 with ex _ => destruct IHe2 as [? IHe2] end);
    try (match type of IHe1 with _ = _ => rewrite IHe1 end);
    try (match type of IHe2 with _ = _ => rewrite IHe2 end); auto.
    destruct (compare_values op va vb); reflexivity.
  - sub_sound IHe1; simpl; auto; sub_sound IHe2; simpl; auto.
  - sub_sound IHe1; simpl; auto; sub_sound IHe2; simpl; auto.
  - sub_sound IHe; simpl; auto.
  - sub_sound IHe1; simpl; auto; sub_sound IHe2; simpl; auto.
    destruct (bit W op z z0 t); reflexivity.
  - sub_sound IHe; simpl; auto.
Qed.

Lemma xeval_known : forall W E σ e v, approx E σ ->
  xeval W E e = XOk (Some v) -> eval W σ e = EOk v.
Proof. intros. pose proof (xeval_sound W E σ e H). rewrite H0 in H1. exact H1. Qed.

Lemma xeval_some : forall W E σ e a, approx E σ ->
  xeval W E e = XOk a -> exists v, eval W σ e = EOk v /\ xv_match a v.
Proof.
  intros. pose proof (xeval_sound W E σ e H). rewrite H0 in H1.
  destruct a as [a|]; simpl in *; [exists a; split; auto|destruct H1 as [v Hv]; exists v; split; auto].
Qed.

Lemma xeval_trap : forall W E σ e, approx E σ ->
  xeval W E e = XTrap -> eval W σ e = ETrap.
Proof. intros. pose proof (xeval_sound W E σ e H). rewrite H0 in H1. exact H1. Qed.

Lemma xclauses_sound : forall W E σ cs, approx E σ ->
  match xclauses W E cs with
  | XCTrue => clauses W σ cs = CTrue
  | XCHalt h => clauses W σ cs = CHalt h
  | XCUnk => True
  end.
Proof.
  intros W E σ cs HE. induction cs as [|[e|] rest IH]; simpl; auto.
  pose proof (xeval_sound W E σ e HE) as He.
  destruct (xeval W E e) as [[[z|[|]]|]| |]; simpl in He; try (match type of He with _ = _ => rewrite He end); auto.
Qed.

Lemma xfacts_sound : forall W E σ fs, approx E σ ->
  match xfacts W E fs with
  | XFTrue => facts W σ fs = FTrue
  | XFFalse => facts W σ fs = FFalse
  | XFUnk => True
  end.
Proof.
  intros W E σ fs HE. induction fs as [|e rest IH]; simpl; auto.
  pose proof (xeval_sound W E σ e HE) as He.
  destruct (xeval W E e) as [[[z|[|]]|]| |]; simpl in He; try (match type of He with _ = _ => rewrite He end); auto.
Qed.

(** Argument values: a known one is the same; an unknown one is anything
    (a value the semantics knows, or an argument it does not model). *)
Definition arg_match (a : xv) (v : option value) : Prop :=
  match a with Some a => v = Some a | None => True end.

Lemma xargs_sound : forall W E σ args s r s', approx E σ ->
  xargs W E args s = (r, s') ->
  match r with
  | XAOk xs => exists vs, eval_args W σ args (AOk vs) /\ Forall2 arg_match xs vs
  | XAHalt h => eval_args W σ args (AHalt h)
  | XAUnk => True
  end.
Proof.
  intros W E σ args. induction args as [|[e|] rest IH]; intros s r s' HE Hx; simpl in Hx.
  - inversion Hx; subst. exists []. split; constructor.
  - pose proof (xeval_sound W E σ e HE) as He.
    destruct (xeval W E e) as [a| |] eqn:Hxe.
    + destruct (xargs W E rest s) as [r1 s1] eqn:Hr.
      specialize (IH s r1 s1 HE Hr).
      assert (Hv : exists v, eval W σ e = EOk v /\ xv_match a v).
      { destruct a as [a|]; simpl in He |- *; [exists a; split; auto|destruct He as [v Hv]; exists v; split; auto]. }
      destruct Hv as [v [Hev Hm]].
      destruct r1; inversion Hx; subst.
      * destruct IH as [vs0 [Hvs Hf]]. exists (Some v :: vs0). split.
        -- econstructor; eauto.
        -- constructor; auto. destruct a; simpl in *; subst; auto.
      * eapply ea_some_halt; eauto.
      * exact I.
    + inversion Hx; subst. apply ea_some_trap; auto.
    + inversion Hx; subst. exact I.
  - destruct (xargs W E rest (set_unsure s)) as [r1 s1] eqn:Hr.
    specialize (IH _ r1 s1 HE Hr).
    destruct r1; inversion Hx; subst.
    + destruct IH as [vs0 [Hvs Hf]]. exists (None :: vs0). split.
      * constructor; auto.
      * constructor; simpl; auto.
    + apply ea_none_halt; auto.
    + exact I.
Qed.

(** Default values, to stand for what the evaluator does not know. *)
Definition default_value (τ : ty) : value :=
  match τ with TBool => VBool false | TInt _ => VInt 0 end.

Lemma default_admissible : forall W τ, wf_width W -> admissible W (default_value τ) τ.
Proof.
  intros W [|t] HW; simpl; auto. intros Ht.
  pose proof (half_pos W t HW Ht).
  unfold in_range, min_of, max_of. destruct (signed t).
  - lia.
  - assert (0 < 2 ^ width W t) by (apply modulus_pos; auto). lia.
Qed.

Lemma nth_error_forall2 : forall {A B} (R : A -> B -> Prop) xs ys n,
  Forall2 R xs ys ->
  (nth_error xs n = None /\ nth_error ys n = None) \/
  (exists x y, nth_error xs n = Some x /\ nth_error ys n = Some y /\ R x y).
Proof.
  intros A B R xs ys n H. revert n. induction H; intros n.
  - left. destruct n; split; reflexivity.
  - destruct n; simpl.
    + right. eauto.
    + apply IHForall2.
Qed.

Lemma xbind_params_sound : forall W xs vs ps, wf_width W ->
  Forall2 arg_match xs vs ->
  exists σ, bind_params W vs ps σ /\ approx (xbind_params xs ps) σ.
Proof.
  intros W xs vs ps HW Hf. induction ps as [|p ps IH].
  - exists empty_env. split; [constructor|apply approx_empty].
  - destruct IH as [σ [Hb Ha]]. simpl.
    destruct (nth_error_forall2 _ _ _ (p_index p) Hf) as [[Hn1 Hn2]|[a [v [Hn1 [Hn2 Hm]]]]].
    + exists (upd σ (p_name p) (default_value (p_ty p))). split.
      * apply bp_any; auto. apply default_admissible; auto.
      * rewrite Hn1. apply approx_upd; simpl; auto.
    + rewrite Hn1. destruct a as [a|]; simpl in Hm.
      * subst. exists (upd σ (p_name p) a). split.
        -- apply bp_known; auto.
        -- apply approx_upd; simpl; auto.
      * destruct v as [v|].
        -- exists (upd σ (p_name p) v). split.
           ++ apply bp_known; auto.
           ++ apply approx_upd; simpl; auto.
        -- exists (upd σ (p_name p) (default_value (p_ty p))). split.
           ++ apply bp_any; auto. apply default_admissible; auto.
           ++ apply approx_upd; simpl; auto.
Qed.

(** How the evaluator's outcomes correspond to the semantics'. *)
Definition out_match (o : xout) (o' : outcome) : Prop :=
  match o, o' with
  | XNormal, ONormal | XBreak, OBreak | XContinue, OContinue => True
  | XReturn None, OReturn None => True
  | XReturn (Some a), OReturn (Some v) => xv_match a v
  | XHalt h, OHalt h' => h = h'
  | _, _ => False
  end.

Definition res_match (r : xcallres) (r' : callres) : Prop :=
  match r, r' with
  | XRRet None, RRet None => True
  | XRRet (Some a), RRet (Some v) => xv_match a v
  | XRHalt h, RHalt h' => h = h'
  | _, _ => False
  end.

Section Sound.
Variable W : Z.
Hypothesis HW : wf_width W.
Variable P : program.

Lemma bind_dest_sound : forall σ E dest rv a,
  approx E σ ->
  (forall a', rv = Some a' -> xv_match a a') ->
  (rv = None -> a = None) ->
  exists σ', bind_dest W σ dest rv σ' /\
    approx (match dest with Some (x, _) => upd E x a | None => E end) σ'.
Proof.
  intros σ E dest rv a HE H1 H2.
  destruct dest as [[x τ]|].
  - destruct rv as [v|].
    + exists (upd σ x v). split; [constructor|]. apply approx_upd; auto.
    + rewrite (H2 eq_refl). exists (upd σ x (default_value τ)). split.
      * apply bd_any. apply default_admissible; auto.
      * apply approx_upd; simpl; auto.
  - exists σ. split; [constructor|auto].
Qed.

Definition stmt_ok gas := forall f depth E st s E' o s',
  xstmt gas W P f depth E st s = (E', o, s') -> o <> XUnk ->
  forall σ, approx E σ ->
  exists σ' o', approx E' σ' /\ out_match o o' /\ exec_stmt W P f σ st σ' o'.

Definition block_ok gas := forall f depth E ss s E' o s',
  xblock gas W P f depth E ss s = (E', o, s') -> o <> XUnk ->
  forall σ, approx E σ ->
  exists σ' o', approx E' σ' /\ out_match o o' /\ exec_block W P f σ ss σ' o'.

Definition loop_ok gas := forall f depth E invs c body step s E' o s',
  xloop gas W P f depth E invs c body step s = (E', o, s') -> o <> XUnk ->
  forall σ, approx E σ ->
  exists σ' o', approx E' σ' /\ out_match o o' /\ exec_loop W P f σ invs c body step σ' o'.

Definition call_ok gas := forall g xs top depth s r s',
  xcall gas W P g xs top depth s = (r, s') -> r <> XRUnk ->
  forall vs, Forall2 arg_match xs vs ->
  exists r', res_match r r' /\ call W P g vs top r'.

Lemma out_match_normal : forall o', out_match XNormal o' -> o' = ONormal.
Proof. destruct o'; simpl; tauto. Qed.

Lemma out_match_not_normal : forall o o', out_match o o' -> o <> XNormal -> o' <> ONormal.
Proof. destruct o as [| | |[[]|]| |], o'; simpl; congruence. Qed.

Lemma out_match_break : forall o', out_match XBreak o' -> o' = OBreak.
Proof. destruct o'; simpl; tauto. Qed.

Lemma out_match_continue : forall o', out_match XContinue o' -> o' = OContinue.
Proof. destruct o'; simpl; tauto. Qed.

Ltac inv H := inversion H; subst; clear H.

(** Evaluate an expression in a hypothesis [H : match xeval W E e with
    ... end = (E', o, s')] by cases, recording what the semantics says. *)
Ltac xcase E σ HE e :=
  let Hs := fresh "Hs" in
  pose proof (xeval_sound W E σ e HE) as Hs;
  destruct (xeval W E e) as [[[?z|[|]]|]| |]; simpl in Hs;
  try (match type of Hs with ex _ => let v := fresh "v" in destruct Hs as [v Hs] end).

Lemma sound_all : forall gas, stmt_ok gas /\ block_ok gas /\ loop_ok gas /\ call_ok gas.
Proof.
  induction gas as [|g [IHs [IHb [IHl IHc]]]].
  - repeat split; intros until 1; intros Hne; simpl in *;
      try (inv H; congruence); inv H0; congruence.
  - split; [|split; [|split]].
    + (* statements *)
      intros f depth E st s E' o s' Hx Hne σ HE. simpl in Hx.
      destruct (tick s) as [s1|]; [|inv Hx; congruence].
      destruct st as [x e|callee args dest|e|c s1' s2'|[e|]|e|k e|x e|invs hv c body step|k [|i n|]| |].
      * (* assign *)
        xcase E σ HE e; inv Hx; try congruence;
          try (eexists; exists ONormal; split; [apply approx_upd; [exact HE|]; simpl; auto
                |split; [exact I|apply x_assign; eauto]]);
          try (exists σ, (OHalt HTrap); split; [exact HE|split; [reflexivity|apply x_assign_trap; auto]]).
      * (* call *)
        destruct (xargs W E args s1) as [ra sa] eqn:Ha.
        pose proof (xargs_sound W E σ args s1 ra sa HE Ha) as HA.
        destruct ra as [xs|h|].
        -- destruct HA as [vs [Hvs Hf]].
           destruct (find_func P callee) as [gf|] eqn:Hfind.
           ++ destruct (xcall g W P gf xs false depth sa) as [rc sc] eqn:Hc.
              destruct rc as [rv|h|]; [| |inv Hx; congruence].
              ** destruct (IHc gf xs false depth sa (XRRet rv) sc Hc ltac:(congruence) vs Hf)
                   as [r' [Hm Hcall]].
                 destruct rv as [a|]; destruct r' as [[v|]|h]; simpl in Hm; try contradiction.
                 --- destruct (bind_dest_sound σ E dest (Some v) a HE
                                 ltac:(intros a' Ha'; inv Ha'; auto) ltac:(discriminate))
                       as [σ' [Hbd Hap]].
                     exists σ', ONormal. destruct dest as [[x τ]|]; inv Hx;
                       (split; [exact Hap|split; [exact I|eapply x_call; eauto]]).
                 --- destruct (bind_dest_sound σ E dest None None HE
                                 ltac:(discriminate) ltac:(auto))
                       as [σ' [Hbd Hap]].
                     exists σ', ONormal. destruct dest as [[x τ]|]; inv Hx;
                       (split; [exact Hap|split; [exact I|eapply x_call; eauto]]).
              ** destruct (IHc gf xs false depth sa (XRHalt h) sc Hc ltac:(congruence) vs Hf)
                   as [r' [Hm Hcall]]. inv Hx.
                 destruct r' as [?|h']; simpl in Hm; try contradiction. subst.
                 exists σ, (OHalt h'). split; [exact HE|split; [reflexivity|eapply x_call_halt; eauto]].
           ++ destruct (bind_dest_sound σ E dest None None HE ltac:(discriminate) ltac:(auto))
                as [σ' [Hbd Hap]].
              exists σ', ONormal. destruct dest as [[x τ]|]; inv Hx;
                (split; [exact Hap|split; [exact I|eapply x_call_opaque; eauto]]).
        -- inv Hx. exists σ, (OHalt h). split; [exact HE|split; [reflexivity|apply x_call_args_halt; auto]].
        -- inv Hx; congruence.
      * (* eval *)
        xcase E σ HE e; inv Hx; try congruence;
          try (exists σ, ONormal; split; [exact HE|split; [exact I|eapply x_eval; eauto]]);
          try (exists σ, (OHalt HTrap); split; [exact HE|split; [reflexivity|apply x_eval_trap; auto]]).
      * (* if *)
        xcase E σ HE c; try (inv Hx; congruence).
        -- destruct (IHb f depth E s1' s1 E' o s' Hx Hne σ HE) as [σ' [o' [Ha [Hm Hb]]]].
           exists σ', o'. split; [exact Ha|split; [exact Hm|apply x_if_true; auto]].
        -- destruct (IHb f depth E s2' s1 E' o s' Hx Hne σ HE) as [σ' [o' [Ha [Hm Hb]]]].
           exists σ', o'. split; [exact Ha|split; [exact Hm|apply x_if_false; auto]].
        -- inv Hx. exists σ, (OHalt HTrap). split; [exact HE|split; [reflexivity|apply x_if_trap; auto]].
      * (* return e *)
        pose proof (xeval_sound W E σ e HE) as Hs.
        destruct (xeval W E e) as [a| |] eqn:Hxe; [|inv Hx; exists σ, (OHalt HTrap);
          split; [exact HE|split; [reflexivity|apply x_return_trap; auto]]|inv Hx; congruence].
        assert (Hv : exists v, eval W σ e = EOk v /\ xv_match a v).
        { destruct a as [a|]; simpl in Hs |- *; [exists a; split; auto|destruct Hs as [v Hv]; exists v; split; auto]. }
        destruct Hv as [v [Hev Hm]].
        set (at_ := match f_result f with Some r => upd E r a | None => E end) in Hx.
        assert (Hat : approx at_ (bind_result f v σ)).
        { subst at_. unfold bind_result. destruct (f_result f); auto. apply approx_upd; auto. }
        pose proof (xclauses_sound W at_ (bind_result f v σ) (f_ensures f) Hat) as Hc.
        destruct (xclauses W at_ (f_ensures f)); inv Hx; try congruence.
        -- exists σ, (OReturn (Some v)). split; [exact HE|split; [exact Hm|eapply x_return; eauto]].
        -- exists σ, (OHalt h). split; [exact HE|split; [reflexivity|eapply x_return_fail; eauto]].
      * (* return *)
        pose proof (xclauses_sound W E σ (f_ensures f) HE) as Hc.
        destruct (xclauses W E (f_ensures f)); inv Hx; try congruence.
        -- exists σ, (OReturn None). split; [exact HE|split; [exact I|apply x_return_void; auto]].
        -- exists σ, (OHalt h). split; [exact HE|split; [reflexivity|apply x_return_void_fail; auto]].
      * (* assume *)
        xcase E σ HE e; inv Hx; try congruence;
          try (exists σ, ONormal; split; [exact HE|split; [exact I|apply x_assume; auto]]);
          try (exists σ, (OHalt HAssume); split; [exact HE|split; [reflexivity|]];
               first [eapply x_assume_false; [eassumption|discriminate] | apply x_assume_trap; auto]).
      * (* assert *)
        xcase E σ HE e; inv Hx; try congruence;
          try (exists σ, ONormal; split; [exact HE|split; [exact I|apply x_assert; auto]]);
          try (exists σ, (OHalt HContract); split; [exact HE|split; [reflexivity|apply x_assert_false; auto]]);
          try (exists σ, (OHalt HTrap); split; [exact HE|split; [reflexivity|apply x_assert_trap; auto]]).
      * (* ghost *)
        pose proof (xeval_sound W E σ e HE) as Hs.
        destruct (xeval W E e) as [a| |]; inv Hx; try congruence.
        assert (Hv : exists v, eval W σ e = EOk v /\ xv_match a v).
        { destruct a as [a|]; simpl in Hs |- *; [exists a; split; auto|destruct Hs as [v Hv]; exists v; split; auto]. }
        destruct Hv as [v [Hev Hm]].
        exists (upd σ x v), ONormal. split; [apply approx_upd; auto|split; [exact I|apply x_ghost; auto]].
      * (* loop *)
        destruct (IHl f depth E invs c body step s1 E' o s' Hx Hne σ HE) as [σ' [o' [Ha [Hm Hl]]]].
        exists σ', o'. split; [exact Ha|split; [exact Hm|apply x_loop; auto]].
      * (* check op *)
        inv Hx. exists σ, ONormal. split; [exact HE|split; [exact I|apply x_check_op]].
      * (* check in range *)
        xcase E σ HE i; try (inv Hx; congruence).
        -- xcase E σ HE n; try (inv Hx; congruence).
           ++ exists σ, ONormal. destruct (_ || _); inv Hx;
                (split; [exact HE|split; [exact I|eapply x_check_range; eauto]]).
           ++ inv Hx. exists σ, (OHalt HTrap). split; [exact HE|split; [reflexivity|eapply x_check_range_trap_n; eauto]].
        -- inv Hx. exists σ, (OHalt HTrap). split; [exact HE|split; [reflexivity|apply x_check_range_trap_i; auto]].
      * (* check unproven *)
        inv Hx. exists σ, ONormal. split; [exact HE|split; [exact I|apply x_check_unproven]].
      * inv Hx. exists σ, OBreak. split; [exact HE|split; [exact I|apply x_break]].
      * inv Hx. exists σ, OContinue. split; [exact HE|split; [exact I|apply x_continue]].
    + (* blocks *)
      intros f depth E ss s E' o s' Hx Hne σ HE. simpl in Hx.
      destruct ss as [|st rest].
      * inv Hx. exists σ, ONormal. split; [exact HE|split; [exact I|apply b_nil]].
      * destruct (xstmt g W P f depth E st s) as [[E1 o1] s1] eqn:Hst.
        destruct o1 eqn:Ho1;
          try (inv Hx;
               destruct (IHs f depth E st s E' _ s' Hst ltac:(congruence) σ HE) as [σ' [o' [Ha [Hm Hx']]]];
               exists σ', o'; split; [exact Ha|split; [exact Hm|]];
               apply b_stop; [exact Hx'|eapply out_match_not_normal; [exact Hm|congruence]]).
        -- destruct (IHs f depth E st s E1 XNormal s1 Hst ltac:(congruence) σ HE) as [σ1 [o' [Ha [Hm Hx']]]].
           apply out_match_normal in Hm; subst o'.
           destruct (IHb f depth E1 rest s1 E' o s' Hx Hne σ1 Ha) as [σ' [o' [Ha' [Hm' Hb]]]].
           exists σ', o'. split; [exact Ha'|split; [exact Hm'|eapply b_seq; eauto]].
    + (* loops *)
      intros f depth E invs c body step s E' o s' Hx Hne σ HE. simpl in Hx.
      destruct (tick s) as [s1|]; [|inv Hx; congruence].
      pose proof (xclauses_sound W E σ invs HE) as Hc.
      destruct (xclauses W E invs) eqn:Hxc; [|inv Hx; exists σ, (OHalt h);
        split; [exact HE|split; [reflexivity|apply l_inv_halt; auto]]|inv Hx; congruence].
      xcase E σ HE c; try (inv Hx; congruence).
      * (* condition true: the body *)
        destruct (xblock g W P f depth E body s1) as [[E1 o1] t1] eqn:Hbody.
        destruct o1 as [| | |rv|h|] eqn:Ho1.
        -- (* body normal *)
           destruct (IHb f depth E body s1 E1 XNormal t1 Hbody ltac:(congruence) σ HE)
             as [σ1 [o1' [Ha1 [Hm1 Hb1]]]].
           apply out_match_normal in Hm1; subst o1'.
           destruct (xblock g W P f depth E1 step t1) as [[E2 o2] t2] eqn:Hstep.
           assert (Hne2 : o2 <> XUnk) by (intro; subst o2; inv Hx; congruence).
           destruct (IHb f depth E1 step t1 E2 o2 t2 Hstep Hne2 σ1 Ha1) as [σ2 [o2' [Ha2 [Hm2 Hb2]]]].
           destruct o2 eqn:Ho2;
             try (inv Hx; exists σ2, o2'; split; [exact Ha2|split; [exact Hm2|]];
                  eapply l_step_stop; eauto;
                  eapply out_match_not_normal; [exact Hm2|congruence]).
           ++ apply out_match_normal in Hm2; subst o2'.
              destruct (IHl f depth E2 invs c body step t2 E' o s' Hx Hne σ2 Ha2)
                as [σ3 [o3 [Ha3 [Hm3 Hl3]]]].
              exists σ3, o3. split; [exact Ha3|split; [exact Hm3|eapply l_next; eauto]].
           ++ inv Hx; congruence.
        -- (* body breaks *)
           inv Hx.
           destruct (IHb f depth E body s1 E' XBreak s' Hbody ltac:(congruence) σ HE)
             as [σ1 [o1' [Ha1 [Hm1 Hb1]]]].
           apply out_match_break in Hm1; subst o1'.
           exists σ1, ONormal. split; [exact Ha1|split; [exact I|eapply l_break; eauto]].
        -- (* body continues *)
           destruct (IHb f depth E body s1 E1 XContinue t1 Hbody ltac:(congruence) σ HE)
             as [σ1 [o1' [Ha1 [Hm1 Hb1]]]].
           apply out_match_continue in Hm1; subst o1'.
           destruct (xblock g W P f depth E1 step t1) as [[E2 o2] t2] eqn:Hstep.
           assert (Hne2 : o2 <> XUnk) by (intro; subst o2; inv Hx; congruence).
           destruct (IHb f depth E1 step t1 E2 o2 t2 Hstep Hne2 σ1 Ha1) as [σ2 [o2' [Ha2 [Hm2 Hb2]]]].
           destruct o2 eqn:Ho2;
             try (inv Hx; exists σ2, o2'; split; [exact Ha2|split; [exact Hm2|]];
                  eapply l_step_stop; eauto;
                  eapply out_match_not_normal; [exact Hm2|congruence]).
           ++ apply out_match_normal in Hm2; subst o2'.
              destruct (IHl f depth E2 invs c body step t2 E' o s' Hx Hne σ2 Ha2)
                as [σ3 [o3 [Ha3 [Hm3 Hl3]]]].
              exists σ3, o3. split; [exact Ha3|split; [exact Hm3|eapply l_next; eauto]].
           ++ inv Hx; congruence.
        -- (* body returns *)
           inv Hx.
           destruct (IHb f depth E body s1 E' (XReturn rv) s' Hbody ltac:(congruence) σ HE)
             as [σ1 [o1' [Ha1 [Hm1 Hb1]]]].
           exists σ1, o1'. split; [exact Ha1|split; [exact Hm1|]].
           eapply l_body_stop; eauto.
           left. destruct rv as [[[]|]|]; destruct o1'; simpl in Hm1; try contradiction; eauto.
        -- (* body halts *)
           inv Hx.
           destruct (IHb f depth E body s1 E' (XHalt h) s' Hbody ltac:(congruence) σ HE)
             as [σ1 [o1' [Ha1 [Hm1 Hb1]]]].
           exists σ1, o1'. split; [exact Ha1|split; [exact Hm1|]].
           eapply l_body_stop; eauto.
           right. destruct o1'; simpl in Hm1; try contradiction; eauto.
        -- inv Hx; congruence.
      * inv Hx. exists σ, ONormal. split; [exact HE|split; [exact I|apply l_exit; auto]].
      * inv Hx. exists σ, (OHalt HTrap). split; [exact HE|split; [reflexivity|apply l_cond_trap; auto]].
    + (* calls *)
      intros gf xs top depth s r s' Hx Hne vs Hf. cbn [xcall] in Hx.
      destruct (Nat.leb max_depth depth); [inv Hx; congruence|].
      destruct (f_body gf) as [body|] eqn:Hbody; [|inv Hx; congruence].
      destruct (xbind_params_sound W xs vs (f_params gf) HW Hf) as [σ0 [Hbp Ha0]].
      pose proof (xfacts_sound W _ σ0 (f_param_facts gf) Ha0) as Hfa.
      destruct (xfacts W (xbind_params xs (f_params gf)) (f_param_facts gf)); [| |inv Hx; congruence].
      * pose proof (xclauses_sound W _ σ0 (f_requires gf) Ha0) as Hrq.
        destruct (xclauses W (xbind_params xs (f_params gf)) (f_requires gf));
          [|inv Hx; exists (RHalt h); split; [reflexivity|eapply c_requires_fail; eauto]
           |inv Hx; congruence].
        destruct (xblock g W P gf (S depth) (xbind_params xs (f_params gf)) body s)
          as [[E1 o1] s1] eqn:Hb.
        destruct o1 as [| | |rv|h|];
          try (inv Hx; congruence).
        -- destruct (f_returns_value gf) eqn:Hrv; inv Hx; [congruence|].
           destruct (IHb gf (S depth) _ body s E1 XNormal s' Hb ltac:(congruence) σ0 Ha0)
             as [σ1 [o' [_ [Hm Hbl]]]].
           apply out_match_normal in Hm; subst.
           exists (RRet None). split; [exact I|eapply c_run; eauto; apply br_void; auto].
        -- inv Hx.
           destruct (IHb gf (S depth) _ body s E1 (XReturn rv) s' Hb ltac:(congruence) σ0 Ha0)
             as [σ1 [o' [_ [Hm Hbl]]]].
           destruct o' as [| | |v|]; simpl in Hm; try (destruct rv as [[]|]; contradiction).
           exists (RRet v). split.
           ++ destruct rv as [a|]; destruct v; simpl in *; auto.
           ++ eapply c_run; eauto. apply br_return.
        -- inv Hx.
           destruct (IHb gf (S depth) _ body s E1 (XHalt h) s' Hb ltac:(congruence) σ0 Ha0)
             as [σ1 [o' [_ [Hm Hbl]]]].
           destruct o' as [| | |v|h']; simpl in Hm; try contradiction. subst.
           exists (RHalt h'). split; [reflexivity|eapply c_run; eauto; apply br_halt].
      * destruct top; inv Hx; [congruence|].
        exists (RHalt HAssume). split; [reflexivity|eapply c_refinement_fail; eauto].
Qed.

End Sound.

Lemma args_match_self : forall l, Forall2 arg_match (map Some l) (map Some l).
Proof. induction l as [|a l IH]; simpl; constructor; [reflexivity|exact IH]. Qed.

(** The evaluator's answer about a whole run is a behaviour of the
    semantics, at either width of [usize]. *)
Theorem xrun_sound : forall gas W P name args r u,
  wf_width W ->
  xrun gas W P name args = (r, u) -> r <> XRUnk ->
  exists r', res_match r r' /\ run W P name args r'.
Proof.
  unfold xrun, run; intros gas W P name args r u HW Hx Hne.
  destruct (find_func P name) as [f|] eqn:Hf; [|inversion Hx; subst; congruence].
  destruct (xcall gas W P f (map Some args) true 0 (mk_xstate initial_fuel false)) as [r0 s0] eqn:Hc.
  inversion Hx; subst.
  destruct (sound_all W HW P gas) as [_ [_ [_ Hcall]]].
  assert (Hf2 : Forall2 arg_match (map Some args) (map Some args)) by apply args_match_self.
  destruct (Hcall f _ true 0%nat _ r s0 Hc Hne _ Hf2) as [r' [Hm Hr]].
  exists r'. split; [exact Hm|]. exists f. split; auto.
Qed.
