(** * VIR syntax

    The abstract syntax of [crates/fastc/src/vir/mod.rs], one constructor
    per Rust variant, minus what only reporting uses (spans, source
    names, the reasons a part is not modelled).  "Not modelled" is kept
    as [None]: a clause, invariant or body VIR could not lower.

    Differences from the Rust types, all of them representation only:
    - a variable is its SMT symbol ([string]); its type is kept where
      the semantics needs it (a call's destination, a parameter);
    - a call names its callee by mangled name ([mod__fn]), the name the
      Rust evaluator looks up ([callee.replace("::", "__")]);
    - [Check] keeps only what execution needs: the index and length of a
      bounds check, and nothing for an operation check (the operation
      that follows traps by itself) or an unproven one;
    - an [Assert]'s site kind is kept for reporting only. *)

From Stdlib Require Import ZArith String List.
From FastcVir Require Import Ints.

(** [stmt] nests [list stmt]; no [All] scheme for lists is needed. *)
Local Set Warnings "-register-all".


Inductive ty := TBool | TInt (t : ity).

Inductive expr :=
  | EBool (b : bool)
  | EInt (z : Z) (t : ity)
  | EVar (x : string) (t : ty)
  | ENot (a : expr)
  | ENeg (a : expr) (t : ity)
  | EArith (op : arith_op) (a b : expr) (t : ity)
  | EWrap (op : arith_op) (a b : expr) (t : ity)
  | ECmp (op : cmp_op) (a b : expr)
  | EAnd (a b : expr)
  | EOr (a b : expr)
  | ECast (a : expr) (from to : ity)
  | EBit (op : bit_op) (a b : expr) (t : ity)
  | EBitNot (a : expr) (t : ity).

(** [vir::SiteKind]. *)
Inductive site_kind :=
  | KAssert | KFlow | KOverflow | KDivZero | KBounds | KShift | KOpaque.

(** [vir::CheckGoal]. *)
Inductive check_goal :=
  | COp                         (** the next operation's own check *)
  | CInRange (index len : expr) (** [0 <= index < len] *)
  | CUnproven.                  (** a check VIR can't state *)

(** [vir::Stmt]; a [Loop] is inlined.  [SLoop invs havoc cond body
    step]: each invariant ([None] if not lowered), the havocked
    variables (used by the VC only), the condition, the body and a
    [for] loop's step. *)
Inductive stmt :=
  | SAssign (x : string) (e : expr)
  | SCall (callee : string) (args : list (option expr)) (dest : option (string * ty))
  | SEval (e : expr)
  | SIf (c : expr) (s1 s2 : list stmt)
  | SReturn (e : option expr)
  | SAssume (e : expr)
  | SAssert (k : site_kind) (e : expr)
  | SGhost (x : string) (e : expr)
  | SLoop (invs : list (option expr)) (havoc : list string) (cond : expr)
          (body step : list stmt)
  | SCheck (k : site_kind) (g : check_goal)
  | SBreak
  | SContinue.

(** [vir::Param]: the position in the source parameter list (unmodelled
    parameters included), the variable and its type. *)
Record param := mk_param { p_index : nat; p_name : string; p_ty : ty }.

(** [vir::Function], with what execution needs. *)
Record func := mk_func {
  f_name : string;
  f_params : list param;
  f_result : option string;         (** [result]'s symbol, if modelled *)
  f_requires : list (option expr);
  f_ensures : list (option expr);
  f_body : option (list stmt);
  f_returns_value : bool;
  f_param_facts : list expr;        (** refined parameters' predicates *)
}.

(** A program: its functions, looked up by mangled name. *)
Definition program := list func.

Fixpoint find_func (p : program) (name : string) : option func :=
  match p with
  | nil => None
  | f :: rest => if String.eqb (f_name f) name then Some f else find_func rest name
  end.
