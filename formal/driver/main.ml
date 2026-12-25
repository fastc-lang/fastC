(* Driver for the extracted VIR evaluator (formal/theories/Exec.v).

   Reads, on stdin, a VIR program written by [fastc::vir::sexp] followed by
   runs, and prints one line per run:

     (program <fn>...)
     (run "<name>" (<int>...))
     ...

   Output, per run: "returned none" | "returned int <n>" |
   "returned bool <b>" | "trap" | "contract" | "assume_failed" | "unknown",
   followed by " unsure" when the run passed a check VIR can't state.

   This file is glue: it parses text into the extracted syntax and prints
   outcomes.  It is not verified, and nothing in the proofs depends on it.
   Usage: vir_eval [--usize-bits 32|64] < input *)

module V = Vir_exec

(* ---- S-expressions ---- *)

type sexp = Atom of string | Str of string | List of sexp list

let parse_all (s : string) : sexp list =
  let n = String.length s in
  let pos = ref 0 in
  let rec skip () =
    if !pos < n then
      match s.[!pos] with
      | ' ' | '\n' | '\t' | '\r' -> incr pos; skip ()
      | ';' -> while !pos < n && s.[!pos] <> '\n' do incr pos done; skip ()
      | _ -> ()
  in
  let rec one () =
    skip ();
    if !pos >= n then failwith "unexpected end of input";
    match s.[!pos] with
    | '(' ->
        incr pos;
        let items = ref [] in
        let rec loop () =
          skip ();
          if !pos >= n then failwith "unclosed list";
          if s.[!pos] = ')' then incr pos
          else (items := one () :: !items; loop ())
        in
        loop ();
        List (List.rev !items)
    | ')' -> failwith "unexpected )"
    | '"' ->
        incr pos;
        let b = Buffer.create 16 in
        let rec loop () =
          if !pos >= n then failwith "unclosed string";
          let c = s.[!pos] in
          incr pos;
          if c = '"' then ()
          else if c = '\\' then begin
            if !pos >= n then failwith "bad escape";
            Buffer.add_char b s.[!pos];
            incr pos;
            loop ()
          end else (Buffer.add_char b c; loop ())
        in
        loop ();
        Str (Buffer.contents b)
    | _ ->
        let start = !pos in
        while !pos < n && not (List.mem s.[!pos] [' '; '\n'; '\t'; '\r'; '('; ')'; '"']) do
          incr pos
        done;
        Atom (String.sub s start (!pos - start))
  in
  let out = ref [] in
  let rec top () =
    skip ();
    if !pos < n then (out := one () :: !out; top ())
  in
  top ();
  List.rev !out

let fail what x =
  let rec show = function
    | Atom a -> a
    | Str s -> Printf.sprintf "%S" s
    | List l -> "(" ^ String.concat " " (List.map show l) ^ ")"
  in
  failwith (Printf.sprintf "expected %s, got %s" what (show x))

(* ---- conversions into the extracted types ---- *)

let chars (s : string) : char list = List.init (String.length s) (String.get s)

let rec pos_of (z : Z.t) : V.positive =
  if Z.equal z Z.one then V.XH
  else
    let h = pos_of (Z.shift_right z 1) in
    if Z.is_even z then V.XO h else V.XI h

let z_of (z : Z.t) : V.z =
  match Z.sign z with
  | 0 -> V.Z0
  | 1 -> V.Zpos (pos_of z)
  | _ -> V.Zneg (pos_of (Z.neg z))

let rec zarith_of_pos : V.positive -> Z.t = function
  | V.XH -> Z.one
  | V.XO p -> Z.shift_left (zarith_of_pos p) 1
  | V.XI p -> Z.succ (Z.shift_left (zarith_of_pos p) 1)

let zarith_of : V.z -> Z.t = function
  | V.Z0 -> Z.zero
  | V.Zpos p -> zarith_of_pos p
  | V.Zneg p -> Z.neg (zarith_of_pos p)

let int_atom = function Atom a -> Z.of_string a | x -> fail "an integer" x
let str = function Str s -> chars s | x -> fail "a string" x
let bool_atom = function
  | Atom "true" -> true
  | Atom "false" -> false
  | x -> fail "true or false" x

let ity = function
  | Atom "usize" -> { V.bits = z_of (Z.of_int 64); signed = false; size = true }
  | List [ Atom "i"; n ] -> { V.bits = z_of (int_atom n); signed = true; size = false }
  | List [ Atom "u"; n ] -> { V.bits = z_of (int_atom n); signed = false; size = false }
  | x -> fail "an integer type" x

let ty = function Atom "bool" -> V.TBool | x -> V.TInt (ity x)

let arith_op = function
  | Atom "add" -> V.Add | Atom "sub" -> V.Sub | Atom "mul" -> V.Mul
  | Atom "div" -> V.Div | Atom "rem" -> V.Rem
  | x -> fail "an arithmetic operator" x

let bit_op = function
  | Atom "and" -> V.BAnd | Atom "or" -> V.BOr | Atom "xor" -> V.BXor
  | Atom "shl" -> V.Shl | Atom "shr" -> V.Shr
  | x -> fail "a bitwise operator" x

let cmp_op = function
  | Atom "eq" -> V.Eq0 | Atom "ne" -> V.Ne | Atom "lt" -> V.Lt0
  | Atom "le" -> V.Le | Atom "gt" -> V.Gt0 | Atom "ge" -> V.Ge
  | x -> fail "a comparison" x

let rec expr = function
  | List [ Atom "bool"; b ] -> V.EBool (bool_atom b)
  | List [ Atom "int"; n; t ] -> V.EInt (z_of (int_atom n), ity t)
  | List [ Atom "var"; x; t ] -> V.EVar (str x, ty t)
  | List [ Atom "not"; a ] -> V.ENot (expr a)
  | List [ Atom "neg"; a; t ] -> V.ENeg (expr a, ity t)
  | List [ Atom "arith"; op; a; b; t ] -> V.EArith (arith_op op, expr a, expr b, ity t)
  | List [ Atom "wrap"; op; a; b; t ] -> V.EWrap (arith_op op, expr a, expr b, ity t)
  | List [ Atom "cmp"; op; a; b ] -> V.ECmp (cmp_op op, expr a, expr b)
  | List [ Atom "and"; a; b ] -> V.EAnd (expr a, expr b)
  | List [ Atom "or"; a; b ] -> V.EOr (expr a, expr b)
  | List [ Atom "cast"; a; f; t ] -> V.ECast (expr a, ity f, ity t)
  | List [ Atom "bit"; op; a; b; t ] -> V.EBit (bit_op op, expr a, expr b, ity t)
  | List [ Atom "bitnot"; a; t ] -> V.EBitNot (expr a, ity t)
  | x -> fail "an expression" x

(* A clause, invariant or argument: an expression, or [none] / [opaque]
   when VIR does not model it. *)
let opt_expr = function Atom ("none" | "opaque") -> None | x -> Some (expr x)

let site_kind = function
  | Atom "assert" -> V.KAssert | Atom "flow" -> V.KFlow
  | Atom "overflow" -> V.KOverflow | Atom "div_zero" -> V.KDivZero
  | Atom "bounds" -> V.KBounds | Atom "shift" -> V.KShift
  | Atom "opaque" -> V.KOpaque
  | x -> fail "a site kind" x

let rec stmt = function
  | List [ Atom "assign"; x; e ] -> V.SAssign (str x, expr e)
  | List [ Atom "call"; c; List args; dest ] ->
      let dest =
        match dest with
        | Atom "none" -> None
        | List [ x; t ] -> Some (str x, ty t)
        | x -> fail "a call destination" x
      in
      V.SCall (str c, List.map opt_expr args, dest)
  | List [ Atom "eval"; e ] -> V.SEval (expr e)
  | List [ Atom "if"; c; List a; List b ] -> V.SIf (expr c, List.map stmt a, List.map stmt b)
  | List [ Atom "return" ] -> V.SReturn None
  | List [ Atom "return"; e ] -> V.SReturn (Some (expr e))
  | List [ Atom "assume"; e ] -> V.SAssume (expr e)
  | List [ Atom "assert"; k; e ] -> V.SAssert (site_kind k, expr e)
  | List [ Atom "ghost"; x; e ] -> V.SGhost (str x, expr e)
  | List [ Atom "loop"; List (Atom "invs" :: invs); List (Atom "havoc" :: hv); c;
           List body; List step ] ->
      V.SLoop (List.map opt_expr invs, List.map str hv, expr c,
               List.map stmt body, List.map stmt step)
  | List [ Atom "check"; k; Atom "op" ] -> V.SCheck (site_kind k, V.COp)
  | List [ Atom "check"; k; Atom "unproven" ] -> V.SCheck (site_kind k, V.CUnproven)
  | List [ Atom "check"; k; List [ Atom "in_range"; i; n ] ] ->
      V.SCheck (site_kind k, V.CInRange (expr i, expr n))
  | List [ Atom "break" ] -> V.SBreak
  | List [ Atom "continue" ] -> V.SContinue
  | x -> fail "a statement" x

let func = function
  | List [ Atom "fn"; name;
           List (Atom "params" :: ps);
           List [ Atom "result"; res ];
           List (Atom "requires" :: rq);
           List (Atom "ensures" :: en);
           List [ Atom "body"; body ];
           List [ Atom "returns_value"; rv ];
           List (Atom "facts" :: fs) ] ->
      let param = function
        | List [ x; i; t ] -> { V.p_index = Z.to_int (int_atom i); p_name = str x; p_ty = ty t }
        | x -> fail "a parameter" x
      in
      {
        V.f_name = str name;
        f_params = List.map param ps;
        f_result = (match res with Atom "none" -> None | x -> Some (str x));
        f_requires = List.map opt_expr rq;
        f_ensures = List.map opt_expr en;
        f_body = (match body with Atom "none" -> None | List b -> Some (List.map stmt b)
                  | x -> fail "a body" x);
        f_returns_value = bool_atom rv;
        f_param_facts = List.map expr fs;
      }
  | x -> fail "a function" x

let value = function
  | Atom "true" -> V.VBool true
  | Atom "false" -> V.VBool false
  | x -> V.VInt (z_of (int_atom x))

(* ---- running ---- *)

let show_result (r, unsure) =
  let base =
    match r with
    | V.XRRet None | V.XRRet (Some None) -> "returned none"
    | V.XRRet (Some (Some (V.VInt z))) -> "returned int " ^ Z.to_string (zarith_of z)
    | V.XRRet (Some (Some (V.VBool b))) -> "returned bool " ^ string_of_bool b
    | V.XRHalt V.HTrap -> "trap"
    | V.XRHalt V.HContract -> "contract"
    | V.XRHalt V.HAssume -> "assume_failed"
    | V.XRUnk -> "unknown"
  in
  if unsure then base ^ " unsure" else base

(* Structural gas: far more than the step budget can use (Exec.v). *)
let gas = 1_000_000_000

let () =
  let usize_bits = ref 64 in
  Arg.parse
    [ ("--usize-bits", Arg.Set_int usize_bits, "32 or 64 (default 64)") ]
    (fun _ -> raise (Arg.Bad "no positional arguments"))
    "vir_eval [--usize-bits 32|64] < input";
  if !usize_bits <> 32 && !usize_bits <> 64 then (prerr_endline "--usize-bits: 32 or 64"; exit 2);
  let w = z_of (Z.of_int !usize_bits) in
  let input = In_channel.input_all stdin in
  match parse_all input with
  | List (Atom "program" :: fns) :: runs ->
      let p = List.map func fns in
      List.iter
        (function
          | List [ Atom "run"; name; List args ] ->
              print_endline (show_result (V.xrun gas w p (str name) (List.map value args)))
          | x -> fail "a run" x)
        runs
  | _ -> prerr_endline "expected (program ...) first"; exit 2
