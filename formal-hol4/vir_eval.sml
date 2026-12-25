(*
  Driver for the HOL4 VIR evaluator (virExecScript.sml): the HOL4
  counterpart of formal/driver/main.ml, with the same input and output.

  Reads, on stdin, a VIR program written by fastc::vir::sexp followed by
  runs, and prints one line per run:

    (program <fn>...)
    (run "<name>" (<int>...))
    ...

  Output, per run: "returned none" | "returned int <n>" |
  "returned bool <b>" | "trap" | "contract" | "assume_failed" | "unknown",
  followed by " unsure" when the run passed a check VIR can't state.

  Each run is answered by evaluation in the logic: EVAL proves the theorem
  |- xrun gas w P name args = (r, u) and r, u are printed. This file is
  glue: it parses text into HOL terms and prints outcomes. It is not
  verified, and nothing in the proofs depends on it.

  Usage: vir_eval [--usize-bits 32|64] < input
  Built by Holmake (the vir_eval target of the Holmakefile).
*)
structure vir_eval =
struct

open HolKernel boolLib bossLib

(* ---- S-expressions ---- *)

datatype sexp = Atom of string | Str of string | List of sexp list

fun parse_all (s : string) : sexp list =
  let
    val n = String.size s
    val pos = ref 0
    fun peek () = String.sub (s, !pos)
    fun skip () =
      if !pos < n then
        case peek () of
          #" " => (pos := !pos + 1; skip ())
        | #"\n" => (pos := !pos + 1; skip ())
        | #"\t" => (pos := !pos + 1; skip ())
        | #"\r" => (pos := !pos + 1; skip ())
        | #";" =>
            (while !pos < n andalso peek () <> #"\n" do pos := !pos + 1;
             skip ())
        | _ => ()
      else ()
    fun one () =
      (skip ();
       if !pos >= n then raise Fail "unexpected end of input" else
       case peek () of
         #"(" =>
           let
             val _ = pos := !pos + 1
             fun loop acc =
               (skip ();
                if !pos >= n then raise Fail "unclosed list"
                else if peek () = #")" then (pos := !pos + 1; List (rev acc))
                else loop (one () :: acc))
           in loop [] end
       | #")" => raise Fail "unexpected )"
       | #"\"" =>
           let
             val _ = pos := !pos + 1
             fun loop acc =
               if !pos >= n then raise Fail "unclosed string" else
               let val c = peek () in
                 pos := !pos + 1;
                 if c = #"\"" then Str (String.implode (rev acc))
                 else if c = #"\\" then
                   if !pos >= n then raise Fail "bad escape"
                   else (let val d = peek () in pos := !pos + 1; loop (d :: acc) end)
                 else loop (c :: acc)
               end
           in loop [] end
       | _ =>
           let
             val start = !pos
             fun stop c = Char.isSpace c orelse c = #"(" orelse c = #")" orelse
                          c = #"\""
           in
             while !pos < n andalso not (stop (peek ())) do pos := !pos + 1;
             Atom (String.substring (s, start, !pos - start))
           end)
    fun top acc = (skip (); if !pos < n then top (one () :: acc) else rev acc)
  in
    top []
  end

fun show (Atom a) = a
  | show (Str s) = "\"" ^ s ^ "\""
  | show (List l) = "(" ^ String.concatWith " " (map show l) ^ ")"

fun fail what x = raise Fail ("expected " ^ what ^ ", got " ^ show x)

(* ---- conversions into HOL terms ---- *)

fun c thy name = prim_mk_const {Thy = thy, Name = name}
fun ty thy name = mk_thy_type {Thy = thy, Tyop = name, Args = []}
val ity_ty = ty "virInts" "ity"
val ty_ty = ty "virSyntax" "ty"
val expr_ty = ty "virSyntax" "expr"
val stmt_ty = ty "virSyntax" "stmt"
val param_ty = ty "virSyntax" "param"
val func_ty = ty "virSyntax" "func"
val value_ty = ty "virSemantics" "value"
val string_ty = stringSyntax.string_ty

fun list_mk_app (f, args) = list_mk_comb (f, args)
fun syn name args = list_mk_comb (c "virSyntax" name, args)

fun int_of_atom (Atom a) =
      (case IntInf.fromString a of
         SOME i => i
       | NONE => fail "an integer" (Atom a))
  | int_of_atom x = fail "an integer" x

fun int_tm (i : IntInf.int) = intSyntax.term_of_int (Arbint.fromLargeInt i)
fun num_tm (i : IntInf.int) = numSyntax.mk_numeral (Arbnum.fromLargeInt i)

fun str (Str s) = stringSyntax.fromMLstring s
  | str x = fail "a string" x

fun bool_atom (Atom "true") = T
  | bool_atom (Atom "false") = F
  | bool_atom x = fail "true or false" x

fun mk_ity bits signed size =
  TypeBase.mk_record (ity_ty,
    [("bits", num_tm bits), ("signed", signed), ("size", size)])

fun ity (Atom "usize") = mk_ity 64 F T
  | ity (List [Atom "i", n]) = mk_ity (int_of_atom n) T F
  | ity (List [Atom "u", n]) = mk_ity (int_of_atom n) F F
  | ity x = fail "an integer type" x

fun tyt (Atom "bool") = c "virSyntax" "TBool"
  | tyt x = mk_comb (c "virSyntax" "TInt", ity x)

fun arith_op (Atom "add") = c "virInts" "Add"
  | arith_op (Atom "sub") = c "virInts" "Sub"
  | arith_op (Atom "mul") = c "virInts" "Mul"
  | arith_op (Atom "div") = c "virInts" "Div"
  | arith_op (Atom "rem") = c "virInts" "Rem"
  | arith_op x = fail "an arithmetic operator" x

fun bit_op (Atom "and") = c "virInts" "BAnd"
  | bit_op (Atom "or") = c "virInts" "BOr"
  | bit_op (Atom "xor") = c "virInts" "BXor"
  | bit_op (Atom "shl") = c "virInts" "Shl"
  | bit_op (Atom "shr") = c "virInts" "Shr"
  | bit_op x = fail "a bitwise operator" x

fun cmp_op (Atom "eq") = c "virInts" "Eq"
  | cmp_op (Atom "ne") = c "virInts" "Ne"
  | cmp_op (Atom "lt") = c "virInts" "Lt"
  | cmp_op (Atom "le") = c "virInts" "Le"
  | cmp_op (Atom "gt") = c "virInts" "Gt"
  | cmp_op (Atom "ge") = c "virInts" "Ge"
  | cmp_op x = fail "a comparison" x

fun expr (List [Atom "bool", b]) = syn "EBool" [bool_atom b]
  | expr (List [Atom "int", n, t]) = syn "EInt" [int_tm (int_of_atom n), ity t]
  | expr (List [Atom "var", x, t]) = syn "EVar" [str x, tyt t]
  | expr (List [Atom "not", a]) = syn "ENot" [expr a]
  | expr (List [Atom "neg", a, t]) = syn "ENeg" [expr a, ity t]
  | expr (List [Atom "arith", oper, a, b, t]) =
      syn "EArith" [arith_op oper, expr a, expr b, ity t]
  | expr (List [Atom "wrap", oper, a, b, t]) =
      syn "EWrap" [arith_op oper, expr a, expr b, ity t]
  | expr (List [Atom "cmp", oper, a, b]) = syn "ECmp" [cmp_op oper, expr a, expr b]
  | expr (List [Atom "and", a, b]) = syn "EAnd" [expr a, expr b]
  | expr (List [Atom "or", a, b]) = syn "EOr" [expr a, expr b]
  | expr (List [Atom "cast", a, f, t]) = syn "ECast" [expr a, ity f, ity t]
  | expr (List [Atom "bit", oper, a, b, t]) =
      syn "EBit" [bit_op oper, expr a, expr b, ity t]
  | expr (List [Atom "bitnot", a, t]) = syn "EBitNot" [expr a, ity t]
  | expr x = fail "an expression" x

(* A clause, invariant or argument: an expression, or none / opaque when VIR
   does not model it. *)
fun opt_expr (Atom "none") = optionSyntax.mk_none expr_ty
  | opt_expr (Atom "opaque") = optionSyntax.mk_none expr_ty
  | opt_expr x = optionSyntax.mk_some (expr x)

fun opt_exprs l = listSyntax.mk_list (map opt_expr l, optionSyntax.mk_option expr_ty)

fun site_kind (Atom "assert") = c "virSyntax" "KAssert"
  | site_kind (Atom "flow") = c "virSyntax" "KFlow"
  | site_kind (Atom "overflow") = c "virSyntax" "KOverflow"
  | site_kind (Atom "div_zero") = c "virSyntax" "KDivZero"
  | site_kind (Atom "bounds") = c "virSyntax" "KBounds"
  | site_kind (Atom "shift") = c "virSyntax" "KShift"
  | site_kind (Atom "opaque") = c "virSyntax" "KOpaque"
  | site_kind x = fail "a site kind" x

fun stmts l = listSyntax.mk_list (map stmt l, stmt_ty)
and stmt (List [Atom "assign", x, e]) = syn "SAssign" [str x, expr e]
  | stmt (List [Atom "call", callee, List args, dest]) =
      let
        val dty = pairSyntax.mk_prod (string_ty, ty_ty)
        val d =
          case dest of
            Atom "none" => optionSyntax.mk_none dty
          | List [x, t] => optionSyntax.mk_some (pairSyntax.mk_pair (str x, tyt t))
          | x => fail "a call destination" x
      in
        syn "SCall" [str callee, opt_exprs args, d]
      end
  | stmt (List [Atom "eval", e]) = syn "SEval" [expr e]
  | stmt (List [Atom "if", cnd, List a, List b]) =
      syn "SIf" [expr cnd, stmts a, stmts b]
  | stmt (List [Atom "return"]) =
      mk_comb (c "virSyntax" "SReturn", optionSyntax.mk_none expr_ty)
  | stmt (List [Atom "return", e]) =
      mk_comb (c "virSyntax" "SReturn", optionSyntax.mk_some (expr e))
  | stmt (List [Atom "assume", e]) = syn "SAssume" [expr e]
  | stmt (List [Atom "assert", k, e]) = syn "SAssert" [site_kind k, expr e]
  | stmt (List [Atom "ghost", x, e]) = syn "SGhost" [str x, expr e]
  | stmt (List [Atom "loop", List (Atom "invs" :: invs),
                List (Atom "havoc" :: hv), cnd, List body, List step]) =
      syn "SLoop" [opt_exprs invs, listSyntax.mk_list (map str hv, string_ty),
                   expr cnd, stmts body, stmts step]
  | stmt (List [Atom "check", k, Atom "op"]) =
      syn "SCheck" [site_kind k, c "virSyntax" "COp"]
  | stmt (List [Atom "check", k, Atom "unproven"]) =
      syn "SCheck" [site_kind k, c "virSyntax" "CUnproven"]
  | stmt (List [Atom "check", k, List [Atom "in_range", i, n]]) =
      syn "SCheck" [site_kind k, syn "CInRange" [expr i, expr n]]
  | stmt (List [Atom "break"]) = c "virSyntax" "SBreak"
  | stmt (List [Atom "continue"]) = c "virSyntax" "SContinue"
  | stmt x = fail "a statement" x

fun func (List [Atom "fn", name, List (Atom "params" :: ps),
                List [Atom "result", res], List (Atom "requires" :: rq),
                List (Atom "ensures" :: en), List [Atom "body", body],
                List [Atom "returns_value", rv], List (Atom "facts" :: fs)]) =
      let
        fun param (List [x, i, t]) =
              TypeBase.mk_record (param_ty,
                [("p_index", num_tm (int_of_atom i)), ("p_name", str x),
                 ("p_ty", tyt t)])
          | param x = fail "a parameter" x
        val result =
          case res of
            Atom "none" => optionSyntax.mk_none string_ty
          | x => optionSyntax.mk_some (str x)
        val b =
          case body of
            Atom "none" => optionSyntax.mk_none (listSyntax.mk_list_type stmt_ty)
          | List l => optionSyntax.mk_some (stmts l)
          | x => fail "a body" x
      in
        TypeBase.mk_record (func_ty,
          [("f_name", str name),
           ("f_params", listSyntax.mk_list (map param ps, param_ty)),
           ("f_result", result),
           ("f_requires", opt_exprs rq),
           ("f_ensures", opt_exprs en),
           ("f_body", b),
           ("f_returns_value", bool_atom rv),
           ("f_param_facts", listSyntax.mk_list (map expr fs, expr_ty))])
      end
  | func x = fail "a function" x

fun value (Atom "true") = mk_comb (c "virSemantics" "VBool", T)
  | value (Atom "false") = mk_comb (c "virSemantics" "VBool", F)
  | value x = mk_comb (c "virSemantics" "VInt", int_tm (int_of_atom x))

(* ---- running ---- *)

(* Structural gas: far more than the step budget can use (virExecScript). *)
val gas = numSyntax.term_of_int 1000000000

val xrun = c "virExec" "xrun"

fun show_value v =
  let val (f, args) = strip_comb v in
    case (#Name (dest_thy_const f), args) of
      ("VInt", [i]) =>
        "returned int " ^
        String.map (fn #"~" => #"-" | ch => ch)
          (IntInf.toString (Arbint.toLargeInt (intSyntax.int_of_term i)))
    | ("VBool", [b]) => "returned bool " ^ (if b ~~ T then "true" else "false")
    | _ => raise Fail ("unexpected value " ^ term_to_string v)
  end

fun show_result tm =
  let
    val (r, u) = pairSyntax.dest_pair tm
    val (f, args) = strip_comb r
    val base =
      case (#Name (dest_thy_const f), args) of
        ("XRRet", [rv]) =>
          if optionSyntax.is_none rv then "returned none" else
          let val a = optionSyntax.dest_some rv in
            if optionSyntax.is_none a then "returned none"
            else show_value (optionSyntax.dest_some a)
          end
      | ("XRHalt", [h]) =>
          (case #Name (dest_thy_const h) of
             "HTrap" => "trap"
           | "HContract" => "contract"
           | "HAssume" => "assume_failed"
           | _ => raise Fail ("unexpected halt " ^ term_to_string h))
      | ("XRUnk", []) => "unknown"
      | _ => raise Fail ("unexpected result " ^ term_to_string r)
  in
    if u ~~ T then base ^ " unsure" else base
  end

fun main () =
  let
    val usize_bits =
      case CommandLine.arguments () of
        [] => 64
      | ["--usize-bits", "32"] => 32
      | ["--usize-bits", "64"] => 64
      | _ => (TextIO.output (TextIO.stdErr,
                "usage: vir_eval [--usize-bits 32|64] < input\n");
              OS.Process.exit OS.Process.failure)
    val w = numSyntax.term_of_int usize_bits
    val input = TextIO.inputAll TextIO.stdIn
  in
    case parse_all input of
      List (Atom "program" :: fns) :: runs =>
        let
          val p = listSyntax.mk_list (map func fns, func_ty)
          fun run (List [Atom "run", name, List args]) =
                let
                  val tm = list_mk_comb (xrun,
                    [gas, w, p, str name,
                     listSyntax.mk_list (map value args, value_ty)])
                  val th = EVAL tm
                in
                  print (show_result (rhs (concl th)) ^ "\n")
                end
            | run x = fail "a run" x
        in
          List.app run runs
        end
    | _ => (TextIO.output (TextIO.stdErr, "expected (program ...) first\n");
            OS.Process.exit OS.Process.failure)
  end
  handle e =>
    (TextIO.output (TextIO.stdErr, "vir_eval: " ^ Feedback.exn_to_string e ^ "\n");
     OS.Process.exit OS.Process.failure)

end
