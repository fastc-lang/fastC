(** * An executable VIR evaluator

    A transcription of [crates/fastc/src/vir/eval.rs] (#187), statement
    for statement, including its step budget ([FUEL]), its call depth
    limit ([MAX_DEPTH]) and its [unsure] flag.  It is extracted to OCaml
    (Extract.v, [driver/]) and run against the Rust evaluator on the
    programs of the differential soundness generator, so the two must
    agree on every run, "unknown" included.

    ExecSound.v proves that whatever this evaluator answers, other than
    "unknown", is a behaviour of the big-step semantics (Semantics.v).

    Values VIR leaves unconstrained (an element read, a call to a
    function without a modelled body, an argument it does not model) are
    "unknown" ([None] in [xv]), and an operation that reads one makes the
    run unknown, as in the Rust. *)

From Stdlib Require Import ZArith String List Bool.
From FastcVir Require Import Ints Syntax Semantics.
Import ListNotations.
Open Scope Z_scope.

(** A variable's value, or unknown. *)
Definition xv := option value.
Definition xenv := string -> option xv.

Definition xempty : xenv := fun _ => None.

Inductive xres := XOk (v : xv) | XTrap | XUnknown.

Definition xlift (r : ires) : xres :=
  match r with IOk z => XOk (Some (VInt z)) | ITrap => XTrap end.

(** [eval.rs]'s [eval]: [int] and [truth] need a known value of the
    right kind; [Cmp] evaluates both sides before it looks at them. *)
Fixpoint xeval (W : Z) (E : xenv) (e : expr) : xres :=
  match e with
  | EBool b => XOk (Some (VBool b))
  | EInt z _ => XOk (Some (VInt z))
  | EVar x _ => match E x with Some v => XOk v | None => XUnknown end
  | ENot a =>
      match xeval W E a with
      | XOk (Some (VBool b)) => XOk (Some (VBool (negb b)))
      | XTrap => XTrap
      | _ => XUnknown
      end
  | ENeg a t =>
      match xeval W E a with
      | XOk (Some (VInt x)) => xlift (neg W x t)
      | XTrap => XTrap
      | _ => XUnknown
      end
  | EArith op a b t =>
      match xeval W E a with
      | XOk (Some (VInt x)) =>
          match xeval W E b with
          | XOk (Some (VInt y)) => xlift (arith W op x y t)
          | XTrap => XTrap
          | _ => XUnknown
          end
      | XTrap => XTrap
      | _ => XUnknown
      end
  | EWrap op a b t =>
      match xeval W E a with
      | XOk (Some (VInt x)) =>
          match xeval W E b with
          | XOk (Some (VInt y)) => xlift (wrapping W op x y t)
          | XTrap => XTrap
          | _ => XUnknown
          end
      | XTrap => XTrap
      | _ => XUnknown
      end
  | ECmp op a b =>
      match xeval W E a with
      | XOk va =>
          match xeval W E b with
          | XOk vb =>
              match va, vb with
              | Some va, Some vb =>
                  match compare_values op va vb with
                  | Some r => XOk (Some (VBool r))
                  | None => XUnknown
                  end
              | _, _ => XUnknown
              end
          | XTrap => XTrap
          | XUnknown => XUnknown
          end
      | XTrap => XTrap
      | XUnknown => XUnknown
      end
  | EAnd a b =>
      match xeval W E a with
      | XOk (Some (VBool true)) =>
          match xeval W E b with
          | XOk (Some (VBool r)) => XOk (Some (VBool r))
          | XTrap => XTrap
          | _ => XUnknown
          end
      | XOk (Some (VBool false)) => XOk (Some (VBool false))
      | XTrap => XTrap
      | _ => XUnknown
      end
  | EOr a b =>
      match xeval W E a with
      | XOk (Some (VBool false)) =>
          match xeval W E b with
          | XOk (Some (VBool r)) => XOk (Some (VBool r))
          | XTrap => XTrap
          | _ => XUnknown
          end
      | XOk (Some (VBool true)) => XOk (Some (VBool true))
      | XTrap => XTrap
      | _ => XUnknown
      end
  | ECast a _ to =>
      match xeval W E a with
      | XOk (Some (VInt x)) => XOk (Some (VInt (wrap W to x)))
      | XTrap => XTrap
      | _ => XUnknown
      end
  | EBit op a b t =>
      match xeval W E a with
      | XOk (Some (VInt x)) =>
          match xeval W E b with
          | XOk (Some (VInt y)) => xlift (bit W op x y t)
          | XTrap => XTrap
          | _ => XUnknown
          end
      | XTrap => XTrap
      | _ => XUnknown
      end
  | EBitNot a t =>
      match xeval W E a with
      | XOk (Some (VInt x)) => XOk (Some (VInt (bitnot W x t)))
      | XTrap => XTrap
      | _ => XUnknown
      end
  end.

(** Clauses in order ([@requires], [@ensures], invariants). *)
Inductive xcres := XCTrue | XCHalt (h : halt) | XCUnk.

Fixpoint xclauses (W : Z) (E : xenv) (cs : list (option expr)) : xcres :=
  match cs with
  | [] => XCTrue
  | None :: _ => XCUnk
  | Some e :: rest =>
      match xeval W E e with
      | XOk (Some (VBool true)) => xclauses W E rest
      | XOk (Some (VBool false)) => XCHalt HContract
      | XTrap => XCHalt HTrap
      | _ => XCUnk
      end
  end.

Inductive xfres := XFTrue | XFFalse | XFUnk.

Fixpoint xfacts (W : Z) (E : xenv) (fs : list expr) : xfres :=
  match fs with
  | [] => XFTrue
  | e :: rest =>
      match xeval W E e with
      | XOk (Some (VBool true)) => xfacts W E rest
      | XOk (Some (VBool false)) | XTrap => XFFalse
      | _ => XFUnk
      end
  end.

(** The evaluator's state: the remaining step budget, and whether the
    run passed a check the C performs that VIR can't state (the C may
    have stopped there). *)
Record xstate := mk_xstate { fuel : Z; unsure : bool }.

Definition set_unsure (s : xstate) : xstate := mk_xstate (fuel s) true.

(** [Evaluator::tick]. *)
Definition tick (s : xstate) : option xstate :=
  if fuel s <=? 0 then None else Some (mk_xstate (fuel s - 1) (unsure s)).

(** Call arguments, left to right. *)
Inductive xares := XAOk (vs : list xv) | XAHalt (h : halt) | XAUnk.

Fixpoint xargs (W : Z) (E : xenv) (args : list (option expr)) (s : xstate) : xares * xstate :=
  match args with
  | [] => (XAOk [], s)
  | Some e :: rest =>
      match xeval W E e with
      | XOk v =>
          match xargs W E rest s with
          | (XAOk vs, s') => (XAOk (v :: vs), s')
          | r => r
          end
      | XTrap => (XAHalt HTrap, s)
      | XUnknown => (XAUnk, s)
      end
  | None :: rest =>
      match xargs W E rest (set_unsure s) with
      | (XAOk vs, s') => (XAOk (None :: vs), s')
      | r => r
      end
  end.

(** Parameters by source position; a missing or unknown argument is
    unknown. *)
Fixpoint xbind_params (vals : list xv) (ps : list param) : xenv :=
  match ps with
  | [] => xempty
  | p :: rest =>
      let v := match nth_error vals (p_index p) with Some v => v | None => None end in
      upd (xbind_params vals rest) (p_name p) v
  end.

Inductive xout :=
  | XNormal | XBreak | XContinue
  | XReturn (v : option xv)   (** [None]: [return;] *)
  | XHalt (h : halt)
  | XUnk.

Inductive xcallres := XRRet (v : option xv) | XRHalt (h : halt) | XRUnk.

(** [eval.rs]'s [MAX_DEPTH]. *)
Definition max_depth : nat := 64.

(** The evaluator.  [gas] only makes the recursion structural: every
    run ends on [fuel] (as in the Rust) long before [gas] runs out, and
    running out of either is "unknown". *)
Fixpoint xstmt (gas : nat) (W : Z) (P : program) (f : func) (depth : nat)
         (E : xenv) (st : stmt) (s : xstate) {struct gas} : xenv * xout * xstate :=
  match gas with
  | O => (E, XUnk, s)
  | S g =>
  match tick s with
  | None => (E, XUnk, s)
  | Some s =>
  match st with
  | SAssign x e =>
      match xeval W E e with
      | XOk v => (upd E x v, XNormal, s)
      | XTrap => (E, XHalt HTrap, s)
      | XUnknown => (E, XUnk, s)
      end
  | SEval e =>
      match xeval W E e with
      | XOk _ => (E, XNormal, s)
      | XTrap => (E, XHalt HTrap, s)
      | XUnknown => (E, XUnk, s)
      end
  | SAssume e =>
      match xeval W E e with
      | XOk (Some (VBool true)) => (E, XNormal, s)
      | XOk (Some _) => (E, XHalt HAssume, s)
      | XOk None => (E, XUnk, s)
      | XTrap => (E, XHalt HAssume, s)
      | XUnknown => (E, XUnk, s)
      end
  | SAssert _ e =>
      match xeval W E e with
      | XOk (Some (VBool true)) => (E, XNormal, s)
      | XOk (Some (VBool false)) => (E, XHalt HContract, s)
      | XTrap => (E, XHalt HTrap, s)
      | _ => (E, XUnk, s)
      end
  | SGhost x e =>
      match xeval W E e with
      | XOk v => (upd E x v, XNormal, s)
      | _ => (E, XUnk, s)
      end
  | SCheck _ COp => (E, XNormal, s)
  | SCheck _ (CInRange i n) =>
      match xeval W E i with
      | XOk (Some (VInt zi)) =>
          match xeval W E n with
          | XOk (Some (VInt zn)) =>
              if (zi <? 0) || (zn <=? zi) then (E, XNormal, set_unsure s)
              else (E, XNormal, s)
          | XTrap => (E, XHalt HTrap, s)
          | _ => (E, XUnk, s)
          end
      | XTrap => (E, XHalt HTrap, s)
      | _ => (E, XUnk, s)
      end
  | SCheck _ CUnproven => (E, XNormal, set_unsure s)
  | SIf c s1 s2 =>
      match xeval W E c with
      | XOk (Some (VBool true)) => xblock g W P f depth E s1 s
      | XOk (Some (VBool false)) => xblock g W P f depth E s2 s
      | XTrap => (E, XHalt HTrap, s)
      | _ => (E, XUnk, s)
      end
  | SCall callee args dest =>
      match xargs W E args s with
      | (XAOk vals, s) =>
          let finish (rv : xv) (s : xstate) :=
            match dest with
            | Some (x, _) => (upd E x rv, XNormal, s)
            | None => (E, XNormal, s)
            end in
          match find_func P callee with
          | Some gf =>
              match xcall g W P gf vals false depth s with
              | (XRRet rv, s) => finish (match rv with Some v => v | None => None end) s
              | (XRHalt h, s) => (E, XHalt h, s)
              | (XRUnk, s) => (E, XUnk, s)
              end
          | None => finish None s
          end
      | (XAHalt h, s) => (E, XHalt h, s)
      | (XAUnk, s) => (E, XUnk, s)
      end
  | SReturn None =>
      match xclauses W E (f_ensures f) with
      | XCTrue => (E, XReturn None, s)
      | XCHalt h => (E, XHalt h, s)
      | XCUnk => (E, XUnk, s)
      end
  | SReturn (Some e) =>
      match xeval W E e with
      | XOk v =>
          (* [result] is bound to the value, known or not (a clause
             that reads an unknown one is unknown). *)
          let at_ := match f_result f with Some r => upd E r v | None => E end in
          match xclauses W at_ (f_ensures f) with
          | XCTrue => (E, XReturn (Some v), s)
          | XCHalt h => (E, XHalt h, s)
          | XCUnk => (E, XUnk, s)
          end
      | XTrap => (E, XHalt HTrap, s)
      | XUnknown => (E, XUnk, s)
      end
  | SLoop invs _ c body step => xloop g W P f depth E invs c body step s
  | SBreak => (E, XBreak, s)
  | SContinue => (E, XContinue, s)
  end
  end
  end

with xblock (gas : nat) (W : Z) (P : program) (f : func) (depth : nat)
            (E : xenv) (ss : list stmt) (s : xstate) {struct gas} : xenv * xout * xstate :=
  match gas with
  | O => (E, XUnk, s)
  | S g =>
  match ss with
  | [] => (E, XNormal, s)
  | st :: rest =>
      match xstmt g W P f depth E st s with
      | (E1, XNormal, s1) => xblock g W P f depth E1 rest s1
      | r => r
      end
  end
  end

with xloop (gas : nat) (W : Z) (P : program) (f : func) (depth : nat)
           (E : xenv) (invs : list (option expr)) (c : expr) (body step : list stmt)
           (s : xstate) {struct gas} : xenv * xout * xstate :=
  match gas with
  | O => (E, XUnk, s)
  | S g =>
  match tick s with
  | None => (E, XUnk, s)
  | Some s =>
  match xclauses W E invs with
  | XCHalt h => (E, XHalt h, s)
  | XCUnk => (E, XUnk, s)
  | XCTrue =>
      match xeval W E c with
      | XOk (Some (VBool false)) => (E, XNormal, s)
      | XOk (Some (VBool true)) =>
          match xblock g W P f depth E body s with
          | (E1, XBreak, s1) => (E1, XNormal, s1)
          | (E1, XNormal, s1) | (E1, XContinue, s1) =>
              match xblock g W P f depth E1 step s1 with
              | (E2, XNormal, s2) => xloop g W P f depth E2 invs c body step s2
              | r => r
              end
          | r => r
          end
      | XTrap => (E, XHalt HTrap, s)
      | _ => (E, XUnk, s)
      end
  end
  end
  end

with xcall (gas : nat) (W : Z) (P : program) (gf : func) (vals : list xv) (top : bool)
           (depth : nat) (s : xstate) {struct gas} : xcallres * xstate :=
  match gas with
  | O => (XRUnk, s)
  | S g =>
  if Nat.leb max_depth depth then (XRUnk, s) else
  match f_body gf with
  | None => (XRUnk, s)
  | Some body =>
      let E := xbind_params vals (f_params gf) in
      match xfacts W E (f_param_facts gf) with
      | XFUnk => (XRUnk, s)
      | XFFalse => if top then (XRUnk, s) else (XRHalt HAssume, s)
      | XFTrue =>
          match xclauses W E (f_requires gf) with
          | XCUnk => (XRUnk, s)
          | XCHalt h => (XRHalt h, s)
          | XCTrue =>
              match xblock g W P gf (S depth) E body s with
              | (_, XNormal, s1) =>
                  if f_returns_value gf then (XRUnk, s1) else (XRRet None, s1)
              | (_, XReturn v, s1) => (XRRet v, s1)
              | (_, XHalt h, s1) => (XRHalt h, s1)
              | (_, _, s1) => (XRUnk, s1)
              end
          end
      end
  end
  end.

(** [eval.rs]'s [FUEL]. *)
Definition initial_fuel : Z := 2000000.

(** [Evaluator::run]: the outcome, and whether the run was unsure. *)
Definition xrun (gas : nat) (W : Z) (P : program) (name : string) (args : list value)
  : xcallres * bool :=
  match find_func P name with
  | None => (XRUnk, false)
  | Some f =>
      let '(r, s) := xcall gas W P f (map Some args) true 0%nat (mk_xstate initial_fuel false) in
      (r, unsure s)
  end.
