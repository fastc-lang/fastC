(*
  A proven unsigned division and remainder routine in Pancake (#234, M2).

  Pancake has no division. For / and % the backend emits fc_udivmod
  (fc_udivmod.pnk, the text crates/fastc/src/pancake/routines.rs emits):
  restoring division, one quotient bit per iteration, 64 iterations.

  udivmod_parses: the pancake compiler's parser reads that text as the
  function whose body is udivmod_body.
  udivmod_body_correct: for every 64-bit n and nonzero d, the body returns
  <n // d, word_mod n d> in Pancake's semantics (panSem), using 64 clock
  ticks and changing nothing but the locals.
*)
Theory fc_udivmod
Ancestors
  panLang panSem panPtreeConversion finite_map words integer_word asm
Libs
  wordsLib blastLib stringLib

(* A statement with its source location, as Pancake's parser writes it. *)
Definition an_def:
  an l p = Seq (Annot «location» l) p
End

(* The routine, exactly as the parser reads fc_udivmod.pnk (the text the
   Pancake backend emits), with the source locations of its statements left
   as a parameter L: they differ where the routine is placed in a program,
   and no proof depends on them. *)
Definition udivmod_loop_def:
  udivmod_loop (L : num -> mlstring) =
    Seq (an (L 6) (Assign Local «i» (Op Sub [Var Local «i»; Const 1])))
    (an (L 7) (Dec «top» One (Shift Lsr (Var Local «r») (Const 63))
     (Seq (an (L 8) (Assign Local «r»
             (Op Or [Shift Lsl (Var Local «r») (Const 1);
                     Op And [Shift Lsr (Var Local «n») (Var Local «i»); Const 1]])))
     (Seq (an (L 9) (Assign Local «q» (Shift Lsl (Var Local «q») (Const 1))))
          (an (L 10)
            (If (Op Or [Var Local «top»; Cmp NotLower (Var Local «r») (Var Local «d»)])
              (Seq (an (L 11) (Assign Local «r» (Op Sub [Var Local «r»; Var Local «d»])))
                   (an (L 12) (Assign Local «q» (Op Or [Var Local «q»; Const 1]))))
              (an (L 13) Skip)))))))
End

Definition udivmod_while_def:
  udivmod_while (L : num -> mlstring) =
    While (Cmp NotEqual (Var Local «i») (Const 0)) (udivmod_loop L)
End

Definition udivmod_body_def:
  udivmod_body (L : num -> mlstring) =
    an (L 2) (Dec «q» One (Const 0)
    (an (L 3) (Dec «r» One (Const 0)
     (an (L 4) (Dec «i» One (Const 64)
      (Seq (an (L 5) (udivmod_while L))
           (an (L 15) (Return (RStruct [Var Local «q»; Var Local «r»])))))))))
End

Theorem udivmod_examples:
  evaluate (udivmod_body L,
            (s : (64, 'ffi) panSem$state) with
              <| locals := FEMPTY |+ («n», Val 100w) |+ («d», Val 7w);
                 clock := 1000 |>) =
  (SOME (Return (RStruct [Val 14w; Val 2w])),
   s with <| locals := FEMPTY; clock := 936 |>)
Proof
  EVAL_TAC
QED

Theorem n2w_suc_dec:
  (n2w (SUC k) + -1w : word64) = n2w k
Proof
  rw[arithmeticTheory.ADD1, GSYM word_add_n2w] >> simp[GSYM WORD_ADD_ASSOC]
QED

Theorem or_flag_eq:
  (((a:word64) || (if c then 1w else 0w)) = 0w <=> a = 0w /\ ~c) /\
  (((a:word64) || (if c then 1w else 0w)) <> 0w <=> a <> 0w \/ c)
Proof
  Cases_on `c` >> simp[] >> blastLib.BBLAST_TAC
QED

Theorem FLOOKUP_res_var:
  FLOOKUP (res_var lc (v, ov)) x = if x = v then ov else FLOOKUP lc x
Proof
  Cases_on `ov` >> rw[res_var_def, FLOOKUP_UPDATE, DOMSUB_FLOOKUP_THM]
QED

(* One iteration of the loop, on words: the new quotient and remainder. *)
Definition udivmod_step_def:
  udivmod_step (n:word64) (d:word64) (i:word64) (q:word64) (r:word64) =
    let r1 = (r << 1) || ((n >>> w2n i) && 1w) in
    let q1 = q << 1 in
    if (r >>> 63) <> 0w \/ d <=+ r1 then (q1 || 1w, r1 - d) else (q1, r1)
End

Theorem udivmod_loop_eval:
  FLOOKUP s.locals «n» = SOME (Val (n:word64)) /\
  FLOOKUP s.locals «d» = SOME (Val d) /\
  FLOOKUP s.locals «q» = SOME (Val q) /\
  FLOOKUP s.locals «r» = SOME (Val r) /\
  FLOOKUP s.locals «i» = SOME (Val (n2w (SUC k))) /\ k < 64 ==>
  ?s'. evaluate (udivmod_loop L, s) = (NONE, s') /\
       s' = s with locals := s'.locals /\
       FLOOKUP s'.locals «q» = SOME (Val (FST (udivmod_step n d (n2w k) q r))) /\
       FLOOKUP s'.locals «r» = SOME (Val (SND (udivmod_step n d (n2w k) q r))) /\
       FLOOKUP s'.locals «i» = SOME (Val (n2w k)) /\
       !x. x <> «q» /\ x <> «r» /\ x <> «i» ==>
           FLOOKUP s'.locals x = FLOOKUP s.locals x
Proof
  rw[udivmod_loop_def, an_def, evaluate_def, eval_def, is_valid_value_def, set_var_def,
     FLOOKUP_UPDATE, shape_of_def, wordSemTheory.word_op_def,
     wordSemTheory.word_sh_def, integer_wordTheory.i2w_pos, n2w_suc_dec] >>
  gvs[FLOOKUP_res_var, FLOOKUP_UPDATE, udivmod_step_def, or_flag_eq,
      asmTheory.word_cmp_def, WORD_NOT_LOWER] >>
  rw[]
QED

Theorem div_suc_bit:
  N DIV 2 ** k = 2 * (N DIV 2 ** SUC k) + (N DIV 2 ** k) MOD 2
Proof
  `N DIV 2 ** SUC k = (N DIV 2 ** k) DIV 2` by
    simp[arithmeticTheory.EXP, arithmeticTheory.DIV_DIV_DIV_MULT] >>
  simp[] >> qspec_then `2` mp_tac arithmeticTheory.DIVISION >> simp[] >>
  disch_then (qspec_then `N DIV 2 ** k` mp_tac) >> simp[]
QED

Theorem and_one:
  !x:word64. (x && 1w) = n2w (w2n x MOD 2)
Proof
  Cases >> `(1w:word64) = n2w (2 ** 1 - 1)` by simp[] >>
  pop_assum (fn th => PURE_ONCE_REWRITE_TAC [th]) >>
  PURE_REWRITE_TAC [WORD_AND_EXP_SUB1] >> simp[]
QED

Theorem shift_or_bit:
  ((n2w R : word64) << 1) || ((n >>> k) && 1w) =
  n2w (2 * R + (w2n n DIV 2 ** k) MOD 2)
Proof
  `((n2w R : word64) << 1) || ((n >>> k) && 1w) =
   ((n2w R : word64) << 1) + ((n >>> k) && 1w)` by blastLib.BBLAST_TAC >>
  pop_assum SUBST1_TAC >>
  simp[and_one, w2n_lsr, word_lsl_n2w, word_add_n2w]
QED

Theorem shift_or_one:
  ((n2w Q : word64) << 1) || 1w = n2w (2 * Q + 1)
Proof
  `((n2w Q : word64) << 1) || 1w = ((n2w Q : word64) << 1) + 1w` by
    blastLib.BBLAST_TAC >>
  simp[word_lsl_n2w, word_add_n2w]
QED

Theorem lsr63_zero:
  R < 18446744073709551616 ==>
  ((n2w R : word64) >>> 63 = 0w <=> R < 9223372036854775808)
Proof
  strip_tac >>
  `((n2w R : word64) >>> 63 = 0w) <=> (w2n ((n2w R : word64) >>> 63) = 0)` by
    simp[] >>
  pop_assum SUBST1_TAC >> asm_simp_tac std_ss [w2n_lsr] >>
  simp[arithmeticTheory.DIV_EQ_0]
QED

Theorem ls_n2w:
  X < 18446744073709551616 ==> ((d:word64) <=+ n2w X <=> w2n d <= X)
Proof
  simp[WORD_LS]
QED

(* One iteration keeps the invariant: the quotient and remainder so far
   are those of the dividend's top 64 - k bits. *)
Theorem udivmod_step_correct:
  (d:word64) <> 0w /\ k < 64 /\ R < w2n d /\
  Q * w2n d + R = w2n (n:word64) DIV 2 ** SUC k ==>
  ?Q' R'. udivmod_step n d (n2w k) (n2w Q) (n2w R) = (n2w Q', n2w R') /\
          R' < w2n d /\ Q' * w2n d + R' = w2n n DIV 2 ** k
Proof
  strip_tac >>
  `w2n (n2w k : word64) = k` by simp[] >>
  PURE_REWRITE_TAC [udivmod_step_def] >> simp_tac std_ss [LET_THM] >>
  ASM_REWRITE_TAC [shift_or_bit] >>
  qabbrev_tac `D = w2n d` >> qabbrev_tac `N = w2n n` >>
  qabbrev_tac `b = (N DIV 2 ** k) MOD 2` >>
  `D < 18446744073709551616 /\ N < 18446744073709551616` by (
    unabbrev_all_tac >> rpt (irule_at Any w2n_lt) >> simp[] >>
    metis_tac[w2n_lt, dimword_64, EVAL ``dimword (:64)``]) >>
  `0 < D` by (unabbrev_all_tac >> Cases_on `d` >> gvs[]) >>
  `b < 2` by simp[Abbr `b`] >>
  `N DIV 2 ** k = 2 * (Q * D + R) + b` by metis_tac[div_suc_bit] >>
  `R < 18446744073709551616` by decide_tac >>
  qabbrev_tac `X = 2 * R + b` >>
  `X < 2 * D` by simp[Abbr `X`] >>
  `((n2w R : word64) >>> 63 = 0w ==> d <=+ n2w X) <=> D <= X` by (
    Cases_on `R < 9223372036854775808`
    >- (simp[lsr63_zero] >> `X < 18446744073709551616` by simp[Abbr `X`] >>
        simp[ls_n2w, Abbr `D`]) >>
    simp[lsr63_zero, Abbr `X`]) >>
  pop_assum SUBST1_TAC >> IF_CASES_TAC
  >- (qexistsl_tac [`2 * Q + 1`, `X - D`] >>
      `d = n2w D` by simp[Abbr `D`] >> pop_assum SUBST1_TAC >>
      `n2w (X - D) = (n2w X - n2w D : word64)` by
        (irule (INST_TYPE [alpha |-> ``:64``] n2w_sub) >> simp[]) >>
      PURE_REWRITE_TAC [shift_or_one] >> pop_assum (SUBST1_TAC o SYM) >>
      simp[Abbr `X`] >> simp[shift_or_one]) >>
  qexistsl_tac [`2 * Q`, `X`] >> simp[word_lsl_n2w] >> simp[Abbr `X`]
QED


(* The loop, with k iterations left, ends with the quotient and the
   remainder, after exactly k ticks of the clock. *)
Theorem udivmod_while_correct:
  !k (s : (64, 'ffi) panSem$state) Q R.
    FLOOKUP s.locals «n» = SOME (Val n) /\
    FLOOKUP s.locals «d» = SOME (Val d) /\
    FLOOKUP s.locals «q» = SOME (Val (n2w Q)) /\
    FLOOKUP s.locals «r» = SOME (Val (n2w R)) /\
    FLOOKUP s.locals «i» = SOME (Val (n2w k)) /\
    k <= 64 /\ d <> 0w /\ R < w2n d /\ Q * w2n d + R = w2n n DIV 2 ** k /\
    k <= s.clock ==>
    ?s'. evaluate (udivmod_while L, s) = (NONE, s') /\
         s' = s with <| locals := s'.locals; clock := s.clock - k |> /\
         FLOOKUP s'.locals «q» = SOME (Val (n // d)) /\
         FLOOKUP s'.locals «r» = SOME (Val (word_mod n d)) /\
         !x. x <> «q» /\ x <> «r» /\ x <> «i» ==>
             FLOOKUP s'.locals x = FLOOKUP s.locals x
Proof
  Induct >> rpt strip_tac
  >- (
    simp[udivmod_while_def, Once evaluate_def, eval_def,
         integer_wordTheory.i2w_pos, asmTheory.word_cmp_def] >>
    simp[panSemTheory.state_component_equality] >>
    `0 < w2n d` by (Cases_on `d` >> gvs[]) >>
    fs[] >>
    `w2n n DIV w2n d = Q /\ w2n n MOD w2n d = R` by (
      conj_tac
      >- (irule arithmeticTheory.DIV_UNIQUE >> qexists_tac `R` >> simp[])
      >- (irule arithmeticTheory.MOD_UNIQUE >> qexists_tac `Q` >> simp[])) >>
    simp[word_div_def, word_mod_def]) >>
  `k < 64 /\ s.clock <> 0` by decide_tac >>
  `n2w (SUC k) <> (0w : word64)` by simp[] >>
  `?s1. evaluate (udivmod_loop L, dec_clock s) = (NONE, s1) /\
        s1 = dec_clock s with locals := s1.locals /\
        FLOOKUP s1.locals «q» =
          SOME (Val (FST (udivmod_step n d (n2w k) (n2w Q) (n2w R)))) /\
        FLOOKUP s1.locals «r» =
          SOME (Val (SND (udivmod_step n d (n2w k) (n2w Q) (n2w R)))) /\
        FLOOKUP s1.locals «i» = SOME (Val (n2w k)) /\
        !x. x <> «q» /\ x <> «r» /\ x <> «i» ==>
            FLOOKUP s1.locals x = FLOOKUP (dec_clock s).locals x` by (
    irule udivmod_loop_eval >> simp[dec_clock_def]) >>
  `?Q' R'. udivmod_step n d (n2w k) (n2w Q) (n2w R) = (n2w Q', n2w R') /\
           R' < w2n d /\ Q' * w2n d + R' = w2n n DIV 2 ** k` by (
    irule udivmod_step_correct >> simp[]) >>
  `s1.clock = s.clock - 1` by (
    qpat_x_assum `s1 = _` (fn th => ONCE_REWRITE_TAC [th]) >>
    simp[dec_clock_def]) >>
  `FLOOKUP s1.locals «n» = SOME (Val n) /\ FLOOKUP s1.locals «d» = SOME (Val d)` by (
    qpat_x_assum `!x. _ ==> FLOOKUP s1.locals x = _`
      (fn th => simp[th, dec_clock_def])) >>
  last_x_assum (qspecl_then [`s1`, `Q'`, `R'`] mp_tac) >>
  impl_tac >- gvs[] >>
  strip_tac >>
  qexists_tac `s'` >>
  simp[udivmod_while_def, Once evaluate_def, eval_def,
       integer_wordTheory.i2w_pos, asmTheory.word_cmp_def] >>
  gvs[udivmod_while_def, fix_clock_def] >>
  `s1 with clock := s1.clock = s1` by simp[panSemTheory.state_component_equality] >>
  simp[] >>
  rpt conj_tac
  >- (qpat_x_assum `s' = _` (fn th => ONCE_REWRITE_TAC [th]) >>
      qpat_x_assum `s1 = _` (fn th => ONCE_REWRITE_TAC [th]) >>
      simp[panSemTheory.state_component_equality, dec_clock_def]) >>
  rw[] >> simp[dec_clock_def]
QED

(* The routine's body: with n and d bound and d nonzero, it returns
   <n // d, n % d> (unsigned 64-bit division and remainder), using exactly
   64 ticks of the clock and changing nothing but the locals. *)
Theorem udivmod_body_correct:
  FLOOKUP (s : (64, 'ffi) panSem$state).locals «n» = SOME (Val n) /\
  FLOOKUP s.locals «d» = SOME (Val d) /\ d <> 0w /\ 64 <= s.clock ==>
  ?lc. evaluate (udivmod_body L, s) =
         (SOME (Return (RStruct [Val (n // d); Val (word_mod n d)])),
          s with <| locals := lc; clock := s.clock - 64 |>)
Proof
  rw[udivmod_body_def, an_def] >>
  simp[evaluate_def, eval_def, integer_wordTheory.i2w_pos, shape_of_def] >>
  qmatch_goalsub_abbrev_tac `evaluate (udivmod_while L, s3)` >>
  `w2n n DIV 2 ** 64 = 0` by (
    simp[arithmeticTheory.DIV_EQ_0] >>
    metis_tac[w2n_lt, EVAL ``dimword (:64)``]) >>
  qspecl_then [`64`, `s3`, `0`, `0`] mp_tac udivmod_while_correct >>
  impl_tac >- (simp[Abbr `s3`, FLOOKUP_UPDATE] >> Cases_on `d` >> gvs[]) >>
  strip_tac >> simp[fix_clock_def] >>
  `~(s3.clock < s'.clock)` by (
    qpat_x_assum `s' = _` (fn th => ONCE_REWRITE_TAC [th]) >> simp[]) >>
  simp[Once evaluate_def, eval_def] >>
  simp[empty_locals_def, Abbr `s3`, panSemTheory.state_component_equality] >>
  qpat_x_assum `s' = _` (fn th => ONCE_REWRITE_TAC [th]) >> simp[]
QED

(* The text the Pancake backend emits for the routine (fc_udivmod.pnk;
   crates/fastc/src/pancake/routines.rs checks that it emits exactly this
   file) is parsed, by the parser of the pancake compiler, into the
   function whose body is proven above. *)
val udivmod_text =
  let val f = TextIO.openIn "fc_udivmod.pnk"
      val t = TextIO.inputAll f
  in TextIO.closeIn f; stringSyntax.fromMLstring t end

Definition udivmod_locs_def:
  udivmod_locs (n:num) =
    if n = 2 then «(2:6 15:12)» else if n = 3 then «(3:6 15:12)»
    else if n = 4 then «(4:6 15:12)» else if n = 5 then «(5:8 UNKNOWN)»
    else if n = 6 then «(6:4 6:11)» else if n = 7 then «(7:8 UNKNOWN)»
    else if n = 8 then «(8:4 8:23)» else if n = 9 then «(9:4 9:12)»
    else if n = 10 then «(10:7 UNKNOWN)» else if n = 11 then «(11:6 11:13)»
    else if n = 12 then «(12:6 12:13)» else if n = 13 then «(UNKNOWN UNKNOWN)»
    else «(15:9 15:12)»
End

Theorem udivmod_parses:
  parse_topdecs_to_ast ^udivmod_text =
  INL [Function <| name := «fc_udivmod»; inline := F; export := F;
                   params := [(«n», One); («d», One)];
                   body := udivmod_body udivmod_locs;
                   return := Comb [One; One] |>]
Proof
  EVAL_TAC
QED
