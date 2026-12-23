(*
  The signed division and remainder routine in Pancake (#234, M2).

  fc_sdivmod (fc_sdivmod.pnk, the text crates/fastc/src/pancake/routines.rs
  emits) divides the magnitudes with fc_udivmod and fixes the signs, as C
  does: the quotient truncates toward zero, the remainder has the
  dividend's sign.

  udivmod_deccall: a call of fc_udivmod (the proven routine of
  fc_udivmodTheory, installed in the code table) through DecCall.
  sdivmod_parses: the pancake compiler's parser reads the text as the
  function whose body is sdivmod_body.
  sdivmod_body_correct: for every 64-bit a and nonzero b, the body returns
  <word_quot a b, word_rem a b>, HOL4's signed truncating division and
  remainder, in 65 clock ticks.
*)
Theory fc_sdivmod
Ancestors
  panLang panSem panPtreeConversion finite_map words integer_word asm
  fc_udivmod
Libs
  wordsLib blastLib stringLib

(* The routine, exactly as the parser reads fc_sdivmod.pnk, with its source
   locations as a parameter. *)
Definition sdivmod_body_def:
  sdivmod_body (L : num -> mlstring) =
    an (L 2) (Dec «ua» One (Var Local «a»)
    (an (L 3) (Dec «ub» One (Var Local «b»)
    (Seq (an (L 4) (If (Cmp Less (Var Local «a») (Const 0))
                       (an (L 5) (Assign Local «ua» (Op Sub [Const 0; Var Local «a»])))
                       (an (L 6) Skip)))
    (Seq (an (L 7) (If (Cmp Less (Var Local «b») (Const 0))
                       (an (L 8) (Assign Local «ub» (Op Sub [Const 0; Var Local «b»])))
                       (an (L 9) Skip)))
    (an (L 10) (DecCall «qr» (Comb [One; One]) «fc_udivmod»
                  [Var Local «ua»; Var Local «ub»]
    (an (L 11) (Dec «q» One (RField 0 (Var Local «qr»))
    (an (L 12) (Dec «r» One (RField 1 (Var Local «qr»))
    (Seq (an (L 13) (If (Cmp Equal (Op Xor [Cmp Less (Var Local «a») (Const 0);
                                            Cmp Less (Var Local «b») (Const 0)])
                             (Const 1))
                        (an (L 14) (Assign Local «q» (Op Sub [Const 0; Var Local «q»])))
                        (an (L 15) Skip)))
    (Seq (an (L 16) (If (Cmp Less (Var Local «a») (Const 0))
                        (an (L 17) (Assign Local «r» (Op Sub [Const 0; Var Local «r»])))
                        (an (L 18) Skip)))
         (an (L 19) (Return (RStruct [Var Local «q»; Var Local «r»]))))))))))))))))
End

(* A call of the proven unsigned routine through DecCall: one clock tick for
   the call and 64 for the body, then the continuation with the pair bound. *)
Theorem udivmod_deccall:
  FLOOKUP (s : (64, 'ffi) panSem$state).code «fc_udivmod» =
    SOME ([(«n», One); («d», One)], udivmod_body L, Comb [One; One]) /\
  eval s ea = SOME (Val n) /\ eval s eb = SOME (Val d) /\ d <> 0w /\
  65 <= s.clock ==>
  evaluate (DecCall rt (Comb [One; One]) «fc_udivmod» [ea; eb] p, s) =
    let (res', st') =
          evaluate (p, set_var rt (RStruct [Val (n // d); Val (word_mod n d)])
                         (s with clock := s.clock - 65))
    in (res', st' with locals := res_var st'.locals (rt, FLOOKUP s.locals rt))
Proof
  strip_tac >>
  simp[Once evaluate_def, lookup_code_def, shape_of_def] >>
  qmatch_goalsub_abbrev_tac `evaluate (udivmod_body L, s1)` >>
  `FLOOKUP s1.locals «n» = SOME (Val n) /\ FLOOKUP s1.locals «d» = SOME (Val d) /\
   64 <= s1.clock` by
    simp[Abbr `s1`, dec_clock_def, FUPDATE_LIST_THM, FLOOKUP_UPDATE] >>
  drule_all udivmod_body_correct >>
  disch_then (qspec_then `L` strip_assume_tac) >> simp[] >>
  simp[shape_of_def, Abbr `s1`, dec_clock_def] >>
  `s with <| locals := s.locals; clock := s.clock - 65 |> =
   s with clock := s.clock - 65` by simp[panSemTheory.state_component_equality] >>
  simp[]
QED

(* evaluate_def without its DecCall equation, so that a call to fc_udivmod
   is stepped over with udivmod_deccall instead. *)
val evaluate_no_deccall : thm =
  LIST_CONJ (List.filter
    (fn th => not (can (find_term (fn t => same_const t ``DecCall``))
                       (lhs (concl (SPEC_ALL th)))))
    (CONJUNCTS evaluate_def));

Theorem word_lt_zero:
  (a : word64) < 0w <=> word_msb a
Proof
  blastLib.BBLAST_TAC
QED

Theorem sdivmod_body_correct:
  FLOOKUP (s : (64, 'ffi) panSem$state).locals «a» = SOME (Val a) /\
  FLOOKUP s.locals «b» = SOME (Val b) /\ b <> 0w /\
  FLOOKUP s.code «fc_udivmod» =
    SOME ([(«n», One); («d», One)], udivmod_body L', Comb [One; One]) /\
  65 <= s.clock ==>
  ?lc. evaluate (sdivmod_body L, s) =
         (SOME (Return (RStruct [Val (word_quot a b); Val (word_rem a b)])),
          s with <| locals := lc; clock := s.clock - 65 |>)
Proof
  strip_tac >>
  Cases_on `word_msb a` >> Cases_on `word_msb b` >>
  simp[sdivmod_body_def, an_def, evaluate_no_deccall, eval_def,
       shape_of_def, is_valid_value_def, set_var_def, FLOOKUP_UPDATE,
       integer_wordTheory.i2w_pos, wordSemTheory.word_op_def,
       asmTheory.word_cmp_def, word_lt_zero, word_quot_def, word_rem_def] >>
  qmatch_goalsub_abbrev_tac `evaluate (DecCall _ _ _ _ pp, st0)` >>
  `?va vb. FLOOKUP st0.locals «ua» = SOME (Val va) /\
           FLOOKUP st0.locals «ub» = SOME (Val vb) /\ vb <> 0w` by
    simp[Abbr `st0`, FLOOKUP_UPDATE] >>
  mp_tac (Q.INST [`s` |-> `st0`, `p` |-> `pp`, `rt` |-> `«qr»`,
                  `ea` |-> `Var Local «ua»`, `eb` |-> `Var Local «ub»`,
                  `L` |-> `L'`, `n` |-> `va`, `d` |-> `vb`]
            (SPEC_ALL udivmod_deccall)) >>
  (impl_tac >- (simp[eval_def] >> simp[Abbr `st0`])) >>
  disch_then (fn th => ONCE_REWRITE_TAC [th]) >>
  gvs[Abbr `st0`, Abbr `pp`, FLOOKUP_UPDATE] >>
  simp[evaluate_no_deccall, eval_def, shape_of_def, is_valid_value_def,
       set_var_def, FLOOKUP_UPDATE, integer_wordTheory.i2w_pos,
       wordSemTheory.word_op_def, asmTheory.word_cmp_def, word_lt_zero,
       res_var_def, empty_locals_def, panSemTheory.state_component_equality]
QED

val sdivmod_text =
  let val f = TextIO.openIn "fc_sdivmod.pnk"
      val t = TextIO.inputAll f
  in TextIO.closeIn f; stringSyntax.fromMLstring t end

Definition sdivmod_locs_def:
  sdivmod_locs (n:num) =
    if n = 2 then «(2:6 19:12)» else if n = 3 then «(3:6 19:12)»
    else if n = 4 then «(4:5 UNKNOWN)» else if n = 5 then «(5:4 5:12)»
    else if n = 7 then «(7:5 UNKNOWN)» else if n = 8 then «(8:4 8:12)»
    else if n = 10 then «(10:6 19:12)» else if n = 11 then «(11:6 19:12)»
    else if n = 12 then «(12:6 19:12)» else if n = 13 then «(13:5 UNKNOWN)»
    else if n = 14 then «(14:4 14:11)» else if n = 16 then «(16:5 UNKNOWN)»
    else if n = 17 then «(17:4 17:11)» else if n = 19 then «(19:9 19:12)»
    else «(UNKNOWN UNKNOWN)»
End

(* The text the Pancake backend emits for the signed routine is parsed, by
   the pancake compiler's parser, into the function proven above. *)
Theorem sdivmod_parses:
  parse_topdecs_to_ast ^sdivmod_text =
  INL [Function <| name := «fc_sdivmod»; inline := F; export := F;
                   params := [(«a», One); («b», One)];
                   body := sdivmod_body sdivmod_locs;
                   return := Comb [One; One] |>]
Proof
  EVAL_TAC
QED
