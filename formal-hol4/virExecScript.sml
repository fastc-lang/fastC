(*
  An executable VIR evaluator, ported from formal/theories/Exec.v (#240).

  A transcription of crates/fastc/src/vir/eval.rs (#187), statement for
  statement, including its step budget (FUEL), its call depth limit
  (MAX_DEPTH) and its unsure flag. It is run by evaluation in HOL4 (the
  driver in vir_evalScript.sml / vir_eval.sml, EVAL) against the Rust
  evaluator on the programs of the differential soundness generator, so
  the two must agree on every run, "unknown" included.

  virExecSoundScript.sml proves that whatever this evaluator answers,
  other than "unknown", is a behaviour of the big-step semantics
  (virSemanticsScript.sml).

  Values VIR leaves unconstrained (an element read, a call to a function
  without a modelled body, an argument it does not model) are "unknown"
  (NONE in an xv), and an operation that reads one makes the run unknown,
  as in the Rust.

  One representation change from the Rocq: the evaluator's environment is
  an association list with one entry per variable (xupd replaces), not a
  function, so that evaluation in the logic stays fast. The soundness
  proof relates it to the semantics' environment (approx).
*)
Theory virExec
Ancestors
  virInts virSyntax virSemantics alist
Libs
  intLib

(* A variable's value, or unknown. *)
Type xv = ``:value option``
Type xenv = ``:(string # xv) list``

Definition xempty_def:
  xempty : xenv = []
End

Definition xupd_def:
  xupd (E : xenv) x (v : xv) = (x, v) :: FILTER (\p. FST p <> x) E
End

Datatype:
  xres = XOk xv | XTrap | XUnknown
End

Definition xlift_def:
  xlift (IOk z) = XOk (SOME (VInt z)) /\
  xlift ITrap = XTrap
End

(* eval.rs's eval: int and truth need a known value of the right kind; Cmp
   evaluates both sides before it looks at them. *)
Definition xeval_def:
  xeval w (E : xenv) (EBool b) = XOk (SOME (VBool b)) /\
  xeval w E (EInt z _) = XOk (SOME (VInt z)) /\
  xeval w E (EVar x _) =
    (case ALOOKUP E x of SOME v => XOk v | NONE => XUnknown) /\
  xeval w E (ENot a) =
    (case xeval w E a of
       XOk (SOME (VBool b)) => XOk (SOME (VBool (~b)))
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (ENeg a t) =
    (case xeval w E a of
       XOk (SOME (VInt x)) => xlift (neg w x t)
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (EArith op a b t) =
    (case xeval w E a of
       XOk (SOME (VInt x)) =>
         (case xeval w E b of
            XOk (SOME (VInt y)) => xlift (arith w op x y t)
          | XTrap => XTrap
          | _ => XUnknown)
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (EWrap op a b t) =
    (case xeval w E a of
       XOk (SOME (VInt x)) =>
         (case xeval w E b of
            XOk (SOME (VInt y)) => xlift (wrapping w op x y t)
          | XTrap => XTrap
          | _ => XUnknown)
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (ECmp op a b) =
    (case xeval w E a of
       XOk va =>
         (case xeval w E b of
            XOk vb =>
              (case (va, vb) of
                 (SOME va, SOME vb) =>
                   (case compare_values op va vb of
                      SOME r => XOk (SOME (VBool r))
                    | NONE => XUnknown)
               | _ => XUnknown)
          | XTrap => XTrap
          | XUnknown => XUnknown)
     | XTrap => XTrap
     | XUnknown => XUnknown) /\
  xeval w E (EAnd a b) =
    (case xeval w E a of
       XOk (SOME (VBool T)) =>
         (case xeval w E b of
            XOk (SOME (VBool r)) => XOk (SOME (VBool r))
          | XTrap => XTrap
          | _ => XUnknown)
     | XOk (SOME (VBool F)) => XOk (SOME (VBool F))
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (EOr a b) =
    (case xeval w E a of
       XOk (SOME (VBool F)) =>
         (case xeval w E b of
            XOk (SOME (VBool r)) => XOk (SOME (VBool r))
          | XTrap => XTrap
          | _ => XUnknown)
     | XOk (SOME (VBool T)) => XOk (SOME (VBool T))
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (ECast a _ tt) =
    (case xeval w E a of
       XOk (SOME (VInt x)) => XOk (SOME (VInt (wrap w tt x)))
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (EBit op a b t) =
    (case xeval w E a of
       XOk (SOME (VInt x)) =>
         (case xeval w E b of
            XOk (SOME (VInt y)) => xlift (bit w op x y t)
          | XTrap => XTrap
          | _ => XUnknown)
     | XTrap => XTrap
     | _ => XUnknown) /\
  xeval w E (EBitNot a t) =
    (case xeval w E a of
       XOk (SOME (VInt x)) => XOk (SOME (VInt (bitnot w x t)))
     | XTrap => XTrap
     | _ => XUnknown)
End

(* Clauses in order (@requires, @ensures, invariants). *)
Datatype:
  xcres = XCTrue | XCHalt halt | XCUnk
End

Definition xclauses_def:
  xclauses w E [] = XCTrue /\
  xclauses w E (NONE :: _) = XCUnk /\
  xclauses w E (SOME e :: rest) =
    case xeval w E e of
      XOk (SOME (VBool T)) => xclauses w E rest
    | XOk (SOME (VBool F)) => XCHalt HContract
    | XTrap => XCHalt HTrap
    | _ => XCUnk
End

Datatype:
  xfres = XFTrue | XFFalse | XFUnk
End

Definition xfacts_def:
  xfacts w E [] = XFTrue /\
  xfacts w E (e :: rest) =
    case xeval w E e of
      XOk (SOME (VBool T)) => xfacts w E rest
    | XOk (SOME (VBool F)) => XFFalse
    | XTrap => XFFalse
    | _ => XFUnk
End

(* The evaluator's state: the remaining step budget, and whether the run
   passed a check the C performs that VIR can't state (the C may have
   stopped there). *)
Datatype:
  xstate = <| fuel : num; unsure : bool |>
End

Definition set_unsure_def:
  set_unsure s = s with unsure := T
End

(* Evaluator::tick. *)
Definition tick_def:
  tick s = if s.fuel = 0 then NONE else SOME (s with fuel := s.fuel - 1)
End

(* Call arguments, left to right. *)
Datatype:
  xares = XAOk (xv list) | XAHalt halt | XAUnk
End

Definition xargs_def:
  xargs w E [] s = (XAOk [], s) /\
  xargs w E (SOME e :: rest) s =
    (case xeval w E e of
       XOk v =>
         (case xargs w E rest s of
            (XAOk vs, s') => (XAOk (v :: vs), s')
          | r => r)
     | XTrap => (XAHalt HTrap, s)
     | XUnknown => (XAUnk, s)) /\
  xargs w E (NONE :: rest) s =
    (case xargs w E rest (set_unsure s) of
       (XAOk vs, s') => (XAOk (NONE :: vs), s')
     | r => r)
End

(* Parameters by source position; a missing or unknown argument is
   unknown. *)
Definition xbind_params_def:
  xbind_params vals [] = xempty /\
  xbind_params vals (p :: rest) =
    xupd (xbind_params vals rest) p.p_name
      (case oEL p.p_index vals of SOME v => v | NONE => NONE)
End

Datatype:
  xout = XNormal | XBreak | XContinue
       | XReturn (xv option) (* NONE: return; *)
       | XHalt halt
       | XUnk
End

Datatype:
  xcallres = XRRet (xv option) | XRHalt halt | XRUnk
End

(* eval.rs's MAX_DEPTH. *)
Definition max_depth_def:
  max_depth = 64n
End

(* Where a call's result goes. *)
Definition xfinish_def:
  xfinish E dest rv s =
    case dest of
      SOME (x, _) => (xupd E x rv, XNormal, s)
    | NONE => (E, XNormal, s)
End

(* The evaluator. gas only makes the recursion well founded: every run
   ends on fuel (as in the Rust) long before gas runs out, and running out
   of either is "unknown". *)
Definition xstmt_def:
  (xstmt 0 w P f depth (E : xenv) st s = (E, XUnk, s)) /\
  (xstmt (SUC g) w P f depth E st s =
     case tick s of
       NONE => (E, XUnk, s)
     | SOME s =>
     case st of
       SAssign x e =>
         (case xeval w E e of
            XOk v => (xupd E x v, XNormal, s)
          | XTrap => (E, XHalt HTrap, s)
          | XUnknown => (E, XUnk, s))
     | SEval e =>
         (case xeval w E e of
            XOk _ => (E, XNormal, s)
          | XTrap => (E, XHalt HTrap, s)
          | XUnknown => (E, XUnk, s))
     | SAssume e =>
         (case xeval w E e of
            XOk (SOME (VBool T)) => (E, XNormal, s)
          | XOk (SOME _) => (E, XHalt HAssume, s)
          | XOk NONE => (E, XUnk, s)
          | XTrap => (E, XHalt HAssume, s)
          | XUnknown => (E, XUnk, s))
     | SAssert _ e =>
         (case xeval w E e of
            XOk (SOME (VBool T)) => (E, XNormal, s)
          | XOk (SOME (VBool F)) => (E, XHalt HContract, s)
          | XTrap => (E, XHalt HTrap, s)
          | _ => (E, XUnk, s))
     | SGhost x e =>
         (case xeval w E e of
            XOk v => (xupd E x v, XNormal, s)
          | _ => (E, XUnk, s))
     | SCheck _ COp => (E, XNormal, s)
     | SCheck _ (CInRange i n) =>
         (case xeval w E i of
            XOk (SOME (VInt zi)) =>
              (case xeval w E n of
                 XOk (SOME (VInt zn)) =>
                   if zi < 0 \/ zn <= zi then (E, XNormal, set_unsure s)
                   else (E, XNormal, s)
               | XTrap => (E, XHalt HTrap, s)
               | _ => (E, XUnk, s))
          | XTrap => (E, XHalt HTrap, s)
          | _ => (E, XUnk, s))
     | SCheck _ CUnproven => (E, XNormal, set_unsure s)
     | SIf c s1 s2 =>
         (case xeval w E c of
            XOk (SOME (VBool T)) => xblock g w P f depth E s1 s
          | XOk (SOME (VBool F)) => xblock g w P f depth E s2 s
          | XTrap => (E, XHalt HTrap, s)
          | _ => (E, XUnk, s))
     | SCall callee args dest =>
         (case xargs w E args s of
            (XAOk vals, s) =>
              (case find_func P callee of
                 SOME gf =>
                   (case xcall g w P gf vals F depth s of
                      (XRRet rv, s) =>
                        xfinish E dest (case rv of SOME v => v | NONE => NONE) s
                    | (XRHalt h, s) => (E, XHalt h, s)
                    | (XRUnk, s) => (E, XUnk, s))
               | NONE => xfinish E dest NONE s)
          | (XAHalt h, s) => (E, XHalt h, s)
          | (XAUnk, s) => (E, XUnk, s))
     | SReturn NONE =>
         (case xclauses w E f.f_ensures of
            XCTrue => (E, XReturn NONE, s)
          | XCHalt h => (E, XHalt h, s)
          | XCUnk => (E, XUnk, s))
     | SReturn (SOME e) =>
         (case xeval w E e of
            XOk v =>
              (* result is bound to the value, known or not (a clause that
                 reads an unknown one is unknown). *)
              (case xclauses w
                      (case f.f_result of SOME r => xupd E r v | NONE => E)
                      f.f_ensures of
                 XCTrue => (E, XReturn (SOME v), s)
               | XCHalt h => (E, XHalt h, s)
               | XCUnk => (E, XUnk, s))
          | XTrap => (E, XHalt HTrap, s)
          | XUnknown => (E, XUnk, s))
     | SLoop invs _ c body step => xloop g w P f depth E invs c body step s
     | SBreak => (E, XBreak, s)
     | SContinue => (E, XContinue, s)) /\
  (xblock 0 w P f depth E ss s = (E, XUnk, s)) /\
  (xblock (SUC g) w P f depth E ss s =
     case ss of
       [] => (E, XNormal, s)
     | st :: rest =>
         (case xstmt g w P f depth E st s of
            (E1, XNormal, s1) => xblock g w P f depth E1 rest s1
          | r => r)) /\
  (xloop 0 w P f depth E invs c body step s = (E, XUnk, s)) /\
  (xloop (SUC g) w P f depth E invs c body step s =
     case tick s of
       NONE => (E, XUnk, s)
     | SOME s =>
     case xclauses w E invs of
       XCHalt h => (E, XHalt h, s)
     | XCUnk => (E, XUnk, s)
     | XCTrue =>
         (case xeval w E c of
            XOk (SOME (VBool F)) => (E, XNormal, s)
          | XOk (SOME (VBool T)) =>
              (case xblock g w P f depth E body s of
                 (E1, XBreak, s1) => (E1, XNormal, s1)
               | (E1, XNormal, s1) =>
                   (case xblock g w P f depth E1 step s1 of
                      (E2, XNormal, s2) => xloop g w P f depth E2 invs c body step s2
                    | r => r)
               | (E1, XContinue, s1) =>
                   (case xblock g w P f depth E1 step s1 of
                      (E2, XNormal, s2) => xloop g w P f depth E2 invs c body step s2
                    | r => r)
               | r => r)
          | XTrap => (E, XHalt HTrap, s)
          | _ => (E, XUnk, s))) /\
  (xcall 0 w P gf vals top depth s = (XRUnk, s)) /\
  (xcall (SUC g) w P gf vals top depth s =
     if max_depth <= depth then (XRUnk, s) else
     case gf.f_body of
       NONE => (XRUnk, s)
     | SOME body =>
         let E = xbind_params vals gf.f_params in
         case xfacts w E gf.f_param_facts of
           XFUnk => (XRUnk, s)
         | XFFalse => if top then (XRUnk, s) else (XRHalt HAssume, s)
         | XFTrue =>
             (case xclauses w E gf.f_requires of
                XCUnk => (XRUnk, s)
              | XCHalt h => (XRHalt h, s)
              | XCTrue =>
                  (case xblock g w P gf (SUC depth) E body s of
                     (_, XNormal, s1) =>
                       if gf.f_returns_value then (XRUnk, s1) else (XRRet NONE, s1)
                   | (_, XReturn v, s1) => (XRRet v, s1)
                   | (_, XHalt h, s1) => (XRHalt h, s1)
                   | (_, _, s1) => (XRUnk, s1))))
Termination
  WF_REL_TAC `measure (sum_case FST (sum_case FST (sum_case FST FST)))` >> rw[]
End

(* eval.rs's FUEL. *)
Definition initial_fuel_def:
  initial_fuel = 2000000n
End

(* Evaluator::run: the outcome, and whether the run was unsure. *)
Definition xrun_def:
  xrun gas w P name args =
    case find_func P name of
      NONE => (XRUnk, F)
    | SOME f =>
        (case xcall gas w P f (MAP SOME args) T 0
                (<| fuel := initial_fuel; unsure := F |>) of
           (r, s) => (r, s.unsure))
End
