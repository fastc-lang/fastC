(*
  VIR syntax, ported from formal/theories/Syntax.v (#240).

  The abstract syntax of crates/fastc/src/vir/mod.rs, one constructor per
  Rust variant, minus what only reporting uses (spans, source names, the
  reasons a part is not modelled). "Not modelled" is NONE: a clause,
  invariant or body VIR could not lower. The differences from the Rust
  types are those of the Rocq development: a variable is its SMT symbol;
  a call names its callee by mangled name (mod__fn); a Check keeps only
  what execution needs; an Assert's site kind is kept for reporting.
*)
Theory virSyntax
Ancestors
  virInts string option list

Datatype:
  ty = TBool | TInt ity
End

Datatype:
  expr =
    EBool bool
  | EInt int ity
  | EVar string ty
  | ENot expr
  | ENeg expr ity
  | EArith arith_op expr expr ity
  | EWrap arith_op expr expr ity
  | ECmp cmp_op expr expr
  | EAnd expr expr
  | EOr expr expr
  | ECast expr ity ity
  | EBit bit_op expr expr ity
  | EBitNot expr ity
End

(* vir::SiteKind. *)
Datatype:
  site_kind = KAssert | KFlow | KOverflow | KDivZero | KBounds | KShift | KOpaque
End

(* vir::CheckGoal: the next operation's own check, a bounds check
   0 <= index < len, or a check VIR can't state. *)
Datatype:
  check_goal = COp | CInRange expr expr | CUnproven
End

(* vir::Stmt; a Loop is inlined: SLoop invariants havoc cond body step. *)
Datatype:
  stmt =
    SAssign string expr
  | SCall string (expr option list) ((string # ty) option)
  | SEval expr
  | SIf expr (stmt list) (stmt list)
  | SReturn (expr option)
  | SAssume expr
  | SAssert site_kind expr
  | SGhost string expr
  | SLoop (expr option list) (string list) expr (stmt list) (stmt list)
  | SCheck site_kind check_goal
  | SBreak
  | SContinue
End

(* vir::Param: the position in the source parameter list (unmodelled
   parameters included), the variable and its type. *)
Datatype:
  param = <| p_index : num; p_name : string; p_ty : ty |>
End

(* vir::Function, with what execution needs. *)
Datatype:
  func = <|
    f_name : string;
    f_params : param list;
    f_result : string option;
    f_requires : expr option list;
    f_ensures : expr option list;
    f_body : (stmt list) option;
    f_returns_value : bool;
    f_param_facts : expr list
  |>
End

(* A program: its functions, looked up by mangled name. *)
Type program = ``:func list``

Definition find_func_def:
  find_func [] name = NONE /\
  find_func (f::rest) name =
    if f.f_name = name then SOME f else find_func rest name
End
