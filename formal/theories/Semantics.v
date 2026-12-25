(** * The semantics of VIR

    A big-step semantics of VIR functions, the formal counterpart of
    [docs/vir.md] ("Semantics") and of what [crates/fastc/src/vir/eval.rs]
    executes.  It describes the C fastC emits at V1 (every check kept):

    - expressions are deterministic ([eval] is a function); an
      expression either gives a value, traps (a runtime safety check
      fires), or is stuck (ill-typed or reads an unbound variable: not a
      VIR program the lowering produces; see TypeSafety.v);
    - statements and functions are relations ([exec_stmt], [call]),
      because VIR leaves some things open, and every way the C may go is
      a behaviour:
        - a call to a function VIR does not model (the prelude, an
          [<index read>], a body it could not lower) returns any value of
          its type, or traps;
        - an argument VIR does not model may trap where it is evaluated;
        - a bounds check VIR places before its statement, and a check it
          can't state ([unproven]), may fire (the C may stop there);
    - a function's run ends by returning, or by halting: a trap, a
      contract failure ([@requires], [@ensures], [@assert], a refinement
      flow, an [@invariant]), or a false assumption ([HAssume]: an
      [Assume] that is not a [@requires] was false, meaning VIR is
      inconsistent with itself; see docs/vir.md, "Reference evaluator").

    What is deliberately left without a behaviour (stuck), and is
    "unknown" for the evaluator: falling off the end of a function that
    returns a value, ghost code that traps, a clause or body VIR could
    not lower, and an input that breaks a refined parameter's predicate.

    Partial correctness only: a run that does not end has no behaviour
    here (big-step).  Termination is not modelled, as in docs/vir.md. *)

From Stdlib Require Import ZArith String List Bool.
From FastcVir Require Import Ints Syntax.
Import ListNotations.
Open Scope Z_scope.

Inductive value := VInt (z : Z) | VBool (b : bool).

(** Values a variable of type [τ] may hold.  An ill-formed integer type
    (not one VIR has) constrains nothing. *)
Definition admissible (W : Z) (v : value) (τ : ty) : Prop :=
  match v, τ with
  | VBool _, TBool => True
  | VInt z, TInt t => wf_ity t -> in_range W t z
  | _, _ => False
  end.

(** A value of type [τ] in the strict sense, for type safety. *)
Definition has_type (W : Z) (v : value) (τ : ty) : Prop :=
  match v, τ with
  | VBool _, TBool => True
  | VInt z, TInt t => in_range W t z
  | _, _ => False
  end.

(** An environment: the value of each variable in scope. *)
Definition env := string -> option value.

Definition empty_env : env := fun _ => None.

Definition upd {A} (σ : string -> option A) (x : string) (v : A) : string -> option A :=
  fun y => if String.eqb y x then Some v else σ y.

(** ** Expressions *)

Inductive eres := EOk (v : value) | ETrap | EStuck.

Definition lift (r : ires) : eres :=
  match r with IOk z => EOk (VInt z) | ITrap => ETrap end.

Definition cmp_z (op : cmp_op) (c : comparison) : bool :=
  match op, c with
  | Eq, Datatypes.Eq => true | Eq, _ => false
  | Ne, Datatypes.Eq => false | Ne, _ => true
  | Lt, Datatypes.Lt => true | Lt, _ => false
  | Le, Datatypes.Gt => false | Le, _ => true
  | Gt, Datatypes.Gt => true | Gt, _ => false
  | Ge, Datatypes.Lt => false | Ge, _ => true
  end.

(** Compare two values of the same kind ([false < true] for [bool]s). *)
Definition compare_values (op : cmp_op) (a b : value) : option bool :=
  match a, b with
  | VInt x, VInt y => Some (cmp_z op (Z.compare x y))
  | VBool x, VBool y => Some (cmp_z op (Bool.compare x y))
  | _, _ => None
  end.

(** Evaluate [e] in [σ].  Operands are evaluated left to right, and an
    operand's trap is the expression's trap; [&&] and [||] evaluate their
    right side only when the left does not decide the result (#56). *)
Fixpoint eval (W : Z) (σ : env) (e : expr) : eres :=
  match e with
  | EBool b => EOk (VBool b)
  | EInt z _ => EOk (VInt z)
  | EVar x _ => match σ x with Some v => EOk v | None => EStuck end
  | ENot a =>
      match eval W σ a with
      | EOk (VBool b) => EOk (VBool (negb b))
      | ETrap => ETrap
      | _ => EStuck
      end
  | ENeg a t =>
      match eval W σ a with
      | EOk (VInt x) => lift (neg W x t)
      | ETrap => ETrap
      | _ => EStuck
      end
  | EArith op a b t =>
      match eval W σ a with
      | EOk (VInt x) =>
          match eval W σ b with
          | EOk (VInt y) => lift (arith W op x y t)
          | ETrap => ETrap
          | _ => EStuck
          end
      | ETrap => ETrap
      | _ => EStuck
      end
  | EWrap op a b t =>
      match eval W σ a with
      | EOk (VInt x) =>
          match eval W σ b with
          | EOk (VInt y) => lift (wrapping W op x y t)
          | ETrap => ETrap
          | _ => EStuck
          end
      | ETrap => ETrap
      | _ => EStuck
      end
  | ECmp op a b =>
      match eval W σ a with
      | EOk va =>
          match eval W σ b with
          | EOk vb =>
              match compare_values op va vb with
              | Some r => EOk (VBool r)
              | None => EStuck
              end
          | ETrap => ETrap
          | EStuck => EStuck
          end
      | ETrap => ETrap
      | EStuck => EStuck
      end
  | EAnd a b =>
      match eval W σ a with
      | EOk (VBool true) =>
          match eval W σ b with
          | EOk (VBool r) => EOk (VBool r)
          | ETrap => ETrap
          | _ => EStuck
          end
      | EOk (VBool false) => EOk (VBool false)
      | ETrap => ETrap
      | _ => EStuck
      end
  | EOr a b =>
      match eval W σ a with
      | EOk (VBool false) =>
          match eval W σ b with
          | EOk (VBool r) => EOk (VBool r)
          | ETrap => ETrap
          | _ => EStuck
          end
      | EOk (VBool true) => EOk (VBool true)
      | ETrap => ETrap
      | _ => EStuck
      end
  | ECast a _ to =>
      match eval W σ a with
      | EOk (VInt x) => EOk (VInt (wrap W to x))
      | ETrap => ETrap
      | _ => EStuck
      end
  | EBit op a b t =>
      match eval W σ a with
      | EOk (VInt x) =>
          match eval W σ b with
          | EOk (VInt y) => lift (bit W op x y t)
          | ETrap => ETrap
          | _ => EStuck
          end
      | ETrap => ETrap
      | _ => EStuck
      end
  | EBitNot a t =>
      match eval W σ a with
      | EOk (VInt x) => EOk (VInt (bitnot W x t))
      | ETrap => ETrap
      | _ => EStuck
      end
  end.

(** ** Statements *)

(** How a run stops early. *)
Inductive halt :=
  | HTrap      (** a runtime safety check fired *)
  | HContract  (** a contract check failed *)
  | HAssume.   (** an assumption VIR makes was false *)

Inductive outcome :=
  | ONormal
  | OBreak
  | OContinue
  | OReturn (v : option value)
  | OHalt (h : halt).

(** Checking a list of clauses in order ([@requires], [@ensures], loop
    invariants): all true, one fails (false: a contract failure; a trap
    in it: a trap), or stuck (a clause VIR could not lower, or one that
    is not a [bool]). *)
Inductive cres := CTrue | CHalt (h : halt) | CStuck.

Fixpoint clauses (W : Z) (σ : env) (cs : list (option expr)) : cres :=
  match cs with
  | [] => CTrue
  | None :: _ => CStuck
  | Some e :: rest =>
      match eval W σ e with
      | EOk (VBool true) => clauses W σ rest
      | EOk (VBool false) => CHalt HContract
      | ETrap => CHalt HTrap
      | _ => CStuck
      end
  end.

(** The refined parameters' predicates on entry: all hold, one fails
    (false, or traps), or stuck. *)
Inductive fres := FTrue | FFalse | FStuck.

Fixpoint facts (W : Z) (σ : env) (fs : list expr) : fres :=
  match fs with
  | [] => FTrue
  | e :: rest =>
      match eval W σ e with
      | EOk (VBool true) => facts W σ rest
      | EOk (VBool false) | ETrap => FFalse
      | _ => FStuck
      end
  end.

(** Evaluating call arguments left to right.  An argument VIR does not
    model ([None]) has no value here, and may trap in the C. *)
Inductive ares := AOk (vs : list (option value)) | AHalt (h : halt).

Inductive eval_args (W : Z) (σ : env) : list (option expr) -> ares -> Prop :=
  | ea_nil : eval_args W σ [] (AOk [])
  | ea_some : forall e rest v vs,
      eval W σ e = EOk v -> eval_args W σ rest (AOk vs) ->
      eval_args W σ (Some e :: rest) (AOk (Some v :: vs))
  | ea_some_halt : forall e rest v h,
      eval W σ e = EOk v -> eval_args W σ rest (AHalt h) ->
      eval_args W σ (Some e :: rest) (AHalt h)
  | ea_some_trap : forall e rest,
      eval W σ e = ETrap -> eval_args W σ (Some e :: rest) (AHalt HTrap)
  | ea_none : forall rest vs,
      eval_args W σ rest (AOk vs) -> eval_args W σ (None :: rest) (AOk (None :: vs))
  | ea_none_halt : forall rest h,
      eval_args W σ rest (AHalt h) -> eval_args W σ (None :: rest) (AHalt h)
  | ea_none_trap : forall rest,
      eval_args W σ (None :: rest) (AHalt HTrap).

(** Binding a callee's parameters: each modelled parameter takes the
    argument at its source position, or any value of its type when VIR
    does not model that argument. *)
Inductive bind_params (W : Z) (vals : list (option value)) : list param -> env -> Prop :=
  | bp_nil : bind_params W vals [] empty_env
  | bp_known : forall p ps σ v,
      nth_error vals (p_index p) = Some (Some v) ->
      bind_params W vals ps σ ->
      bind_params W vals (p :: ps) (upd σ (p_name p) v)
  | bp_any : forall p ps σ v,
      (nth_error vals (p_index p) = Some None \/ nth_error vals (p_index p) = None) ->
      admissible W v (p_ty p) ->
      bind_params W vals ps σ ->
      bind_params W vals (p :: ps) (upd σ (p_name p) v).

(** Where a call's result goes: nowhere, or into its destination. A
    known result is the destination's value; only a result VIR does not
    know (a void callee, or one it does not model: [rv = None]) is any
    value of the destination's type. So a call whose callee returns a
    value is deterministic (#234: a forward simulation must match it). *)
Inductive bind_dest (W : Z) (σ : env) : option (string * ty) -> option value -> env -> Prop :=
  | bd_none : forall rv, bind_dest W σ None rv σ
  | bd_known : forall x τ v, bind_dest W σ (Some (x, τ)) (Some v) (upd σ x v)
  | bd_any : forall x τ v,
      admissible W v τ -> bind_dest W σ (Some (x, τ)) None (upd σ x v).

(** [result] bound for the [@ensures] of a [return]. *)
Definition bind_result (f : func) (v : value) (σ : env) : env :=
  match f_result f with Some r => upd σ r v | None => σ end.

(** What a call does: returns (a value, or none), or halts. *)
Inductive callres := RRet (v : option value) | RHalt (h : halt).

(** How a body's last outcome ends the call. *)
Inductive body_result (f : func) : outcome -> callres -> Prop :=
  | br_void : f_returns_value f = false -> body_result f ONormal (RRet None)
  | br_return : forall v, body_result f (OReturn v) (RRet v)
  | br_halt : forall h, body_result f (OHalt h) (RHalt h).

Section Exec.
Variable W : Z.
Variable P : program.

Inductive exec_stmt : func -> env -> stmt -> env -> outcome -> Prop :=
  | x_assign : forall f σ x e v,
      eval W σ e = EOk v -> exec_stmt f σ (SAssign x e) (upd σ x v) ONormal
  | x_assign_trap : forall f σ x e,
      eval W σ e = ETrap -> exec_stmt f σ (SAssign x e) σ (OHalt HTrap)
  | x_eval : forall f σ e v,
      eval W σ e = EOk v -> exec_stmt f σ (SEval e) σ ONormal
  | x_eval_trap : forall f σ e,
      eval W σ e = ETrap -> exec_stmt f σ (SEval e) σ (OHalt HTrap)
  | x_if_true : forall f σ c s1 s2 σ' o,
      eval W σ c = EOk (VBool true) -> exec_block f σ s1 σ' o ->
      exec_stmt f σ (SIf c s1 s2) σ' o
  | x_if_false : forall f σ c s1 s2 σ' o,
      eval W σ c = EOk (VBool false) -> exec_block f σ s2 σ' o ->
      exec_stmt f σ (SIf c s1 s2) σ' o
  | x_if_trap : forall f σ c s1 s2,
      eval W σ c = ETrap -> exec_stmt f σ (SIf c s1 s2) σ (OHalt HTrap)
  (** [return]: every [@ensures] is checked, with [result] bound. *)
  | x_return_void : forall f σ,
      clauses W σ (f_ensures f) = CTrue ->
      exec_stmt f σ (SReturn None) σ (OReturn None)
  | x_return_void_fail : forall f σ h,
      clauses W σ (f_ensures f) = CHalt h ->
      exec_stmt f σ (SReturn None) σ (OHalt h)
  | x_return : forall f σ e v,
      eval W σ e = EOk v -> clauses W (bind_result f v σ) (f_ensures f) = CTrue ->
      exec_stmt f σ (SReturn (Some e)) σ (OReturn (Some v))
  | x_return_fail : forall f σ e v h,
      eval W σ e = EOk v -> clauses W (bind_result f v σ) (f_ensures f) = CHalt h ->
      exec_stmt f σ (SReturn (Some e)) σ (OHalt h)
  | x_return_trap : forall f σ e,
      eval W σ e = ETrap -> exec_stmt f σ (SReturn (Some e)) σ (OHalt HTrap)
  (** [assume]: a fact; a false one means VIR disagrees with itself. *)
  | x_assume : forall f σ e,
      eval W σ e = EOk (VBool true) -> exec_stmt f σ (SAssume e) σ ONormal
  | x_assume_false : forall f σ e v,
      eval W σ e = EOk v -> v <> VBool true -> exec_stmt f σ (SAssume e) σ (OHalt HAssume)
  | x_assume_trap : forall f σ e,
      eval W σ e = ETrap -> exec_stmt f σ (SAssume e) σ (OHalt HAssume)
  (** [assert]: an [@assert] or a refinement flow, checked by the C. *)
  | x_assert : forall f σ k e,
      eval W σ e = EOk (VBool true) -> exec_stmt f σ (SAssert k e) σ ONormal
  | x_assert_false : forall f σ k e,
      eval W σ e = EOk (VBool false) -> exec_stmt f σ (SAssert k e) σ (OHalt HContract)
  | x_assert_trap : forall f σ k e,
      eval W σ e = ETrap -> exec_stmt f σ (SAssert k e) σ (OHalt HTrap)
  (** [ghost x := e]: only when [e] neither traps nor is stuck. *)
  | x_ghost : forall f σ x e v,
      eval W σ e = EOk v -> exec_stmt f σ (SGhost x e) (upd σ x v) ONormal
  (** [check]: a goal, not an execution, except that a check VIR places
      early or can't state may stop the C here. *)
  | x_check_op : forall f σ k, exec_stmt f σ (SCheck k COp) σ ONormal
  | x_check_range : forall f σ k i n zi zn,
      eval W σ i = EOk (VInt zi) -> eval W σ n = EOk (VInt zn) ->
      exec_stmt f σ (SCheck k (CInRange i n)) σ ONormal
  | x_check_range_fires : forall f σ k i n zi zn,
      eval W σ i = EOk (VInt zi) -> eval W σ n = EOk (VInt zn) ->
      ~ (0 <= zi < zn) ->
      exec_stmt f σ (SCheck k (CInRange i n)) σ (OHalt HTrap)
  | x_check_range_trap_i : forall f σ k i n,
      eval W σ i = ETrap -> exec_stmt f σ (SCheck k (CInRange i n)) σ (OHalt HTrap)
  | x_check_range_trap_n : forall f σ k i n zi,
      eval W σ i = EOk (VInt zi) -> eval W σ n = ETrap ->
      exec_stmt f σ (SCheck k (CInRange i n)) σ (OHalt HTrap)
  | x_check_unproven : forall f σ k, exec_stmt f σ (SCheck k CUnproven) σ ONormal
  | x_check_unproven_fires : forall f σ k h,
      h <> HAssume -> exec_stmt f σ (SCheck k CUnproven) σ (OHalt h)
  | x_break : forall f σ, exec_stmt f σ SBreak σ OBreak
  | x_continue : forall f σ, exec_stmt f σ SContinue σ OContinue
  (** A call to a function with a modelled body. *)
  | x_call : forall f σ callee args dest vals g rv σ',
      eval_args W σ args (AOk vals) ->
      find_func P callee = Some g ->
      call g vals false (RRet rv) ->
      bind_dest W σ dest rv σ' ->
      exec_stmt f σ (SCall callee args dest) σ' ONormal
  | x_call_halt : forall f σ callee args dest vals g h,
      eval_args W σ args (AOk vals) ->
      find_func P callee = Some g ->
      call g vals false (RHalt h) ->
      exec_stmt f σ (SCall callee args dest) σ (OHalt h)
  | x_call_args_halt : forall f σ callee args dest h,
      eval_args W σ args (AHalt h) ->
      exec_stmt f σ (SCall callee args dest) σ (OHalt h)
  (** A call VIR does not model: any value, or a trap. *)
  | x_call_opaque : forall f σ callee args dest vals σ',
      eval_args W σ args (AOk vals) ->
      (find_func P callee = None \/
       exists g, find_func P callee = Some g /\ f_body g = None) ->
      bind_dest W σ dest None σ' ->
      exec_stmt f σ (SCall callee args dest) σ' ONormal
  | x_call_opaque_trap : forall f σ callee args dest vals,
      eval_args W σ args (AOk vals) ->
      (find_func P callee = None \/
       exists g, find_func P callee = Some g /\ f_body g = None) ->
      exec_stmt f σ (SCall callee args dest) σ (OHalt HTrap)
  | x_loop : forall f σ invs hv c body step σ' o,
      exec_loop f σ invs c body step σ' o ->
      exec_stmt f σ (SLoop invs hv c body step) σ' o

with exec_block : func -> env -> list stmt -> env -> outcome -> Prop :=
  | b_nil : forall f σ, exec_block f σ [] σ ONormal
  | b_seq : forall f σ s ss σ1 σ2 o,
      exec_stmt f σ s σ1 ONormal -> exec_block f σ1 ss σ2 o ->
      exec_block f σ (s :: ss) σ2 o
  | b_stop : forall f σ s ss σ1 o,
      exec_stmt f σ s σ1 o -> o <> ONormal ->
      exec_block f σ (s :: ss) σ1 o

(** One loop: at the head, the invariants in order, then the condition;
    the body, then (unless it breaks) the step, and around again. *)
with exec_loop : func -> env -> list (option expr) -> expr -> list stmt -> list stmt ->
                 env -> outcome -> Prop :=
  | l_inv_halt : forall f σ invs c body step h,
      clauses W σ invs = CHalt h -> exec_loop f σ invs c body step σ (OHalt h)
  | l_exit : forall f σ invs c body step,
      clauses W σ invs = CTrue -> eval W σ c = EOk (VBool false) ->
      exec_loop f σ invs c body step σ ONormal
  | l_cond_trap : forall f σ invs c body step,
      clauses W σ invs = CTrue -> eval W σ c = ETrap ->
      exec_loop f σ invs c body step σ (OHalt HTrap)
  | l_break : forall f σ invs c body step σ1,
      clauses W σ invs = CTrue -> eval W σ c = EOk (VBool true) ->
      exec_block f σ body σ1 OBreak ->
      exec_loop f σ invs c body step σ1 ONormal
  | l_body_stop : forall f σ invs c body step σ1 o,
      clauses W σ invs = CTrue -> eval W σ c = EOk (VBool true) ->
      exec_block f σ body σ1 o ->
      (exists v, o = OReturn v) \/ (exists h, o = OHalt h) ->
      exec_loop f σ invs c body step σ1 o
  | l_step_stop : forall f σ invs c body step σ1 o1 σ2 o,
      clauses W σ invs = CTrue -> eval W σ c = EOk (VBool true) ->
      exec_block f σ body σ1 o1 -> (o1 = ONormal \/ o1 = OContinue) ->
      exec_block f σ1 step σ2 o -> o <> ONormal ->
      exec_loop f σ invs c body step σ2 o
  | l_next : forall f σ invs c body step σ1 o1 σ2 σ3 o,
      clauses W σ invs = CTrue -> eval W σ c = EOk (VBool true) ->
      exec_block f σ body σ1 o1 -> (o1 = ONormal \/ o1 = OContinue) ->
      exec_block f σ1 step σ2 ONormal ->
      exec_loop f σ2 invs c body step σ3 o ->
      exec_loop f σ invs c body step σ3 o

(** A call of [g] on [vals] (by source position).  [top] is the run's
    own function: an input that breaks a refinement is not a valid input
    there (no behaviour), while for a callee the caller checked it, so a
    failure is VIR's inconsistency ([HAssume]). *)
with call : func -> list (option value) -> bool -> callres -> Prop :=
  | c_run : forall g vals top body σ0 σ1 o r,
      f_body g = Some body ->
      bind_params W vals (f_params g) σ0 ->
      facts W σ0 (f_param_facts g) = FTrue ->
      clauses W σ0 (f_requires g) = CTrue ->
      exec_block g σ0 body σ1 o ->
      body_result g o r ->
      call g vals top r
  | c_requires_fail : forall g vals top body σ0 h,
      f_body g = Some body ->
      bind_params W vals (f_params g) σ0 ->
      facts W σ0 (f_param_facts g) = FTrue ->
      clauses W σ0 (f_requires g) = CHalt h ->
      call g vals top (RHalt h)
  | c_refinement_fail : forall g vals body σ0,
      f_body g = Some body ->
      bind_params W vals (f_params g) σ0 ->
      facts W σ0 (f_param_facts g) = FFalse ->
      call g vals false (RHalt HAssume).

End Exec.

(** The behaviours of running the function named [name] on [args], one
    per source parameter, at [usize] width [W]. *)
Definition run (W : Z) (P : program) (name : string) (args : list value) (r : callres) : Prop :=
  exists f, find_func P name = Some f /\ call W P f (map Some args) true r.
