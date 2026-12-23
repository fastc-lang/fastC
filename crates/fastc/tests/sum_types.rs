//! Sum types and `match` (RFC 0011, since 1.6).
//!
//! - Diagnostics: exhaustiveness, arity, unreachable arms, payload
//!   misuse, recursion by value, `==` and `switch` on enums with data,
//!   the `opt` / `res` forms, and parse errors for what patterns can't
//!   be (nested, literals).
//! - `match` and `is` stay usable as names.
//! - Runtime: programs that build, match and release payloads (owning
//!   ones included) run under AddressSanitizer, LeakSanitizer and UBSan
//!   with the expected exit code.
//! - Verification: `is(...)` in contracts, `match` on a modelled tag and
//!   `if let` without an else get the right verdicts (needs `z3`).
//! - Robustness: mutated sum-type programs never make the compiler
//!   panic (a cheap, deterministic stand-in for the fuzz targets).

mod common;

use std::path::Path;
use std::process::Command;

fn fastc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
}

/// `fastc check` on `source`: `Ok(())` or the diagnostics.
fn check(dir: &Path, name: &str, source: &str) -> Result<(), String> {
    let src = dir.join(format!("{name}.fc"));
    std::fs::write(&src, source).unwrap();
    let out = fastc().arg("check").arg(&src).output().unwrap();
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

fn rejected(name: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    match check(dir.path(), name, source) {
        Ok(()) => panic!("{name} was accepted; expected `{expected}`"),
        Err(e) => assert!(
            e.contains(expected),
            "{name} rejected without `{expected}`:\n{e}"
        ),
    }
}

fn accepted(name: &str, source: &str) {
    let dir = tempfile::tempdir().unwrap();
    if let Err(e) = check(dir.path(), name, source) {
        panic!("{name} was rejected:\n{e}");
    }
}

const SHAPE: &str = "enum Shape { Circle(i32), Rect(i32, i32), Empty, }\n";

#[test]
fn match_must_be_exhaustive() {
    rejected(
        "missing",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Circle(r) => {{ return r; }} \
             Shape_Empty => {{ return 0; }} }} return 1; }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "no arm for `Shape_Rect(_, _)`",
    );
    // `_` covers the rest; `_` when nothing is left is an error.
    accepted(
        "wildcard",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Circle(r) => {{ return r; }} \
             _ => {{ return 0; }} }} }}\nfn main() -> i32 {{ return f(Shape_Empty); }}\n"
        ),
    );
    rejected(
        "useless_wildcard",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Circle(r) => {{ return r; }} \
             Shape_Rect(a, b) => {{ return (a + b); }} Shape_Empty => {{ return 0; }} \
             _ => {{ return 1; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "this `_` arm is unreachable",
    );
    rejected(
        "after_wildcard",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ _ => {{ return 1; }} \
             Shape_Empty => {{ return 0; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "this arm is unreachable",
    );
    rejected(
        "twice",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Empty => {{ return 1; }} \
             Shape_Empty => {{ return 0; }} _ => {{ return 2; }} }} }}\n\
             fn main() -> i32 {{ return 0; }}\n"
        ),
        "variant `Shape_Empty` is matched twice",
    );
    // Unit enums are checked too.
    rejected(
        "unit_enum",
        "enum C { A, B, }\nfn f(c: C) -> i32 { match c { C_A => { return 1; } } return 0; }\n\
         fn main() -> i32 { return 0; }\n",
        "no arm for `C_B`",
    );
    // `if let` has no exhaustiveness rule.
    accepted(
        "if_let",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ if let Shape_Rect(w, _) = s {{ return w; }} \
             return 0; }}\nfn main() -> i32 {{ return f(Shape_Empty); }}\n"
        ),
    );
}

#[test]
fn patterns_fit_their_variants() {
    rejected(
        "arity",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Rect(w) => {{ return w; }} \
             _ => {{ return 0; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "holds 2 values, the pattern",
    );
    rejected(
        "unit_with_binders",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Empty(x) => {{ return x; }} \
             _ => {{ return 0; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "variant `Shape_Empty` carries no data",
    );
    rejected(
        "payload_without_binders",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Circle => {{ return 1; }} \
             _ => {{ return 0; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "carries 1 value: bind it",
    );
    rejected(
        "other_enum",
        &format!(
            "{SHAPE}enum C {{ A, B, }}\nfn f(s: Shape) -> i32 {{ match s {{ C_A => {{ return 1; }} \
             _ => {{ return 0; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "`C_A` is not a variant of `Shape`",
    );
    rejected(
        "bound_twice",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Rect(a, a) => {{ return a; }} \
             _ => {{ return 0; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "redefinition",
    );
    rejected(
        "nested",
        "enum O { A(opt(i32)), }\nfn f(o: O) -> i32 { match o { O_A(some(x)) => { return x; } } }\n\
         fn main() -> i32 { return 0; }\n",
        "expected a name or `_`",
    );
    rejected(
        "literal",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Circle(1) => {{ return 1; }} \
             _ => {{ return 0; }} }} }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "expected a name or `_`",
    );
    rejected(
        "integer_scrutinee",
        "fn f(x: i32) -> i32 { match x { _ => { return 1; } } }\nfn main() -> i32 { return 0; }\n",
        "needs an enum value",
    );
    rejected(
        "arm_not_a_block",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ match s {{ Shape_Empty => return 1; }} }}\n\
             fn main() -> i32 {{ return 0; }}\n"
        ),
        "must be a block",
    );
}

#[test]
fn opt_and_res_patterns() {
    accepted(
        "opt_res",
        "enum E { Bad, }\n\
         fn a(o: opt(i32)) -> i32 { match o { some(x) => { return x; } none => { return 0; } } }\n\
         fn b(o: opt(i32)) -> i32 { match o { none => { return 0; } some(x) => { return x; } } }\n\
         fn c(r: res(i32, E)) -> i32 { match r { err(_) => { return 0; } ok(v) => { return v; } } }\n\
         fn d(r: res(i32, E)) -> i32 { match r { err(e) => { discard(e); return 0; } _ => { return 1; } } }\n\
         fn g(o: opt(i32)) -> i32 { match o { none => { return 0; } _ => { return 1; } } }\n\
         fn main() -> i32 { return (((a(some(1)) + b(none(i32))) + c(ok(2))) - (d(ok(1)) + g(some(5)))) - 1; }\n",
    );
    rejected(
        "opt_missing_none",
        "fn a(o: opt(i32)) -> i32 { match o { some(x) => { return x; } } return 0; }\n\
         fn main() -> i32 { return 0; }\n",
        "no arm for `none`",
    );
    rejected(
        "mixed",
        "fn a(o: opt(i32)) -> i32 { match o { some(x) => { return x; } err(e) => { return 0; } } }\n\
         fn main() -> i32 { return 0; }\n",
        "patterns can't be mixed in one match",
    );
    rejected(
        "res_on_opt",
        "fn a(o: opt(i32)) -> i32 { match o { ok(x) => { return x; } err(_) => { return 0; } } }\n\
         fn main() -> i32 { return 0; }\n",
        "needs a `res` value",
    );
}

#[test]
fn payload_rules() {
    rejected(
        "recursive",
        "enum E { A(E), B, }\nfn main() -> i32 { return 0; }\n",
        "contains itself by value",
    );
    rejected(
        "recursive_through_struct",
        "struct S { e: E, }\nenum E { A(S), B, }\nfn main() -> i32 { return 0; }\n",
        "contains itself by value",
    );
    // Through a `Vec` (a pointer) it is fine.
    accepted(
        "recursive_through_vec",
        "enum J { Num(i64), Arr(Vec[J]), }\n\
         fn main() -> i32 { let j: J = J_Arr(vec::new(J_Num(cast(i64, 1)))); \
         match j { J_Arr(v) => { vec::release(addrm(v)); } J_Num(_) => {} } return 0; }\n",
    );
    rejected(
        "empty_parens",
        "enum E { A(), B, }\nfn main() -> i32 { return 0; }\n",
        "has empty parentheses",
    );
    rejected(
        "repr",
        "@repr(u8)\nenum E { A(i32), B, }\nfn main() -> i32 { return 0; }\n",
        "can't be given to enum",
    );
    rejected(
        "void_payload",
        "enum E { A(void), }\nfn main() -> i32 { return 0; }\n",
        "cannot have type void",
    );
    rejected(
        "array_payload",
        "enum E { A(arr(i32, 2)), }\nfn main() -> i32 { return 0; }\n",
        "held by an enum variant",
    );
    rejected(
        "ctor_arity",
        &format!(
            "{SHAPE}fn main() -> i32 {{ let s: Shape = Shape_Rect(1); discard(s); return 0; }}\n"
        ),
        "takes 2 values, got 1",
    );
    rejected(
        "ctor_type",
        &format!(
            "{SHAPE}fn main() -> i32 {{ let s: Shape = Shape_Circle(true); discard(s); return 0; }}\n"
        ),
        "expected `i32`, got `bool`",
    );
    rejected(
        "unit_called",
        &format!(
            "{SHAPE}fn main() -> i32 {{ let s: Shape = Shape_Empty(); discard(s); return 0; }}\n"
        ),
        "variant `Shape_Empty` carries no data",
    );
    rejected(
        "eq",
        &format!(
            "{SHAPE}fn main() -> i32 {{ let s: Shape = Shape_Empty; if (s == Shape_Empty) {{ \
             return 1; }} return 0; }}\n"
        ),
        "can't be compared with `==`",
    );
    rejected(
        "switch",
        &format!(
            "{SHAPE}fn f(s: Shape) -> i32 {{ switch (s) {{ default: return 0; }} }}\n\
             fn main() -> i32 {{ return 0; }}\n"
        ),
        "`switch` can't inspect `Shape`",
    );
    rejected(
        "is_wrong_enum",
        &format!(
            "{SHAPE}enum C {{ A, }}\nfn main() -> i32 {{ if (is(Shape_Empty, C_A)) {{ return 1; }} \
             return 0; }}\n"
        ),
        "`C_A` is not a variant of `Shape`",
    );
    rejected(
        "field_access",
        &format!("{SHAPE}fn main() -> i32 {{ let s: Shape = Shape_Circle(1); return s.tag; }}\n"),
        "",
    );
}

#[test]
fn ownership_and_escape_through_payloads() {
    // Binding an owning payload moves the matched local, in that arm.
    rejected(
        "use_after_match_move",
        "enum T { S(Str), N(i64), }\n\
         fn main() -> i32 { let t: T = T_S(str::from_cstr(cstr(\"a\"))); \
         match t { T_S(s) => { str::dispose(addrm(s)); } T_N(_) => {} } \
         match t { T_S(s) => { str::dispose(addrm(s)); } T_N(_) => {} } return 0; }\n",
        "after `t` was moved",
    );
    // `_` moves nothing.
    accepted(
        "wildcard_keeps",
        "enum T { S(Str), N(i64), }\n\
         fn main() -> i32 { let t: T = T_N(cast(i64, 1)); \
         match t { T_S(_) => {} T_N(n) => { discard(n); } } \
         match t { T_S(s) => { str::dispose(addrm(s)); } T_N(_) => {} } return 0; }\n",
    );
    // Through a reference only non-owning payloads bind.
    rejected(
        "move_out_of_ref",
        "enum T { S(Str), N(i64), }\n\
         fn f(t: ref(T)) -> i64 { match t { T_S(s) => { discard(addr(s)); return cast(i64, 0); } \
         T_N(n) => { return n; } } }\nfn main() -> i32 { return 0; }\n",
        "cannot move a `Str` value",
    );
    accepted(
        "copy_out_of_ref",
        "enum T { S(Str), N(i64), }\n\
         fn f(t: ref(T)) -> i64 { match t { T_S(_) => { return cast(i64, 0); } \
         T_N(n) => { return n; } } }\nfn main() -> i32 { return 0; }\n",
    );
    // An enum holding a `Str` is owning: copying it out of a ref is an error.
    rejected(
        "owning_enum_copy",
        "enum T { S(Str), N(i64), }\nstruct H { t: T, }\n\
         fn f(h: ref(H)) -> T { return h.t; }\nfn main() -> i32 { return 0; }\n",
        "cannot move",
    );
    // A reference to a local can't escape inside a payload.
    rejected(
        "escape",
        "enum R { One(ref(i32)), No, }\n\
         fn f() -> R { let x: i32 = 1; return R_One(addr(x)); }\n\
         fn main() -> i32 { return 0; }\n",
        "returns a reference to local",
    );
    rejected(
        "escape_via_binder",
        "enum R { One(ref(i32)), No, }\n\
         fn f() -> ref(i32) { let x: i32 = 1; let r: R = R_One(addr(x)); \
         match r { R_One(p) => { return p; } R_No => {} } return addr(x); }\n\
         fn main() -> i32 { return 0; }\n",
        "returns a reference to local",
    );
}

#[test]
fn no_alias_sees_payloads() {
    // An enum holding an `mref` can write (RFC 0016).
    rejected(
        "mref_in_payload",
        "enum M { W(mref(i32)), N, }\n\
         fn f(a: M, b: ref(i32)) -> i32 { return deref(b); }\n\
         fn main() -> i32 { let x = 1; let m = M_W(addrm(x)); return f(m, addr(x)); }\n",
        "an `mref` is exclusive",
    );
    // A binder holds what the payload held.
    rejected(
        "mref_via_binder",
        "enum M { W(mref(i32)), N, }\n\
         fn g(a: mref(i32), b: ref(i32)) -> i32 { return deref(b); }\n\
         fn main() -> i32 { let x = 1; let m = M_W(addrm(x)); \
         match m { M_W(p) => { return g(p, addr(x)); } M_N => {} } return 0; }\n",
        "an `mref` is exclusive",
    );
    accepted(
        "mref_via_binder_disjoint",
        "enum M { W(mref(i32)), N, }\n\
         fn g(a: mref(i32), b: ref(i32)) -> i32 { return deref(b); }\n\
         fn main() -> i32 { let x = 1; let y = 2; let m = M_W(addrm(x)); \
         match m { M_W(p) => { return g(p, addr(y)); } M_N => {} } return 0; }\n",
    );
    // A unit enum holds nothing.
    accepted(
        "unit_enum",
        "enum K { A, B, }\n\
         fn g(a: mref(i32), k: ref(K)) -> i32 { return deref(a); }\n\
         fn main() -> i32 { let x = 1; let k = K_A; return g(addrm(x), addr(k)); }\n",
    );
}

#[test]
fn compact_bodies_work_with_sum_types() {
    // RFC 0010 shorthand: `let` inference of an enum, payload literals
    // typed by the variant, bare scrutinees and conditions, `+=` in arms.
    accepted(
        "compact",
        "enum E { Num(i64), Pair(usize, usize), Empty, }
         fn w(e: E) -> i64 { let t = cast(i64, 0); match e { E_Num(n) => { t += n; }          E_Pair(a, b) => { t += cast(i64, a + b); } E_Empty => {} } return t; }
         fn main() -> i32 { let e = E_Num(40); let f = E_Pair(1, 1);          if is(f, E_Pair) { match (e) { E_Num(n) => { return cast(i32, (n + w(f)) - 42); }          _ => {} } } return 1; }
",
    );
    // A struct literal at the top level of a bare scrutinee needs parentheses.
    rejected(
        "struct_scrutinee",
        "struct P { x: i32, }
enum E { A(P), B, }
         fn main() -> i32 { match P { x: 1 } { _ => { return 0; } } }
",
        "needs parentheses",
    );
}

#[test]
fn match_and_is_stay_names() {
    accepted(
        "names",
        "fn is(a: i32, b: i32) -> bool { return a == b; }\n\
         fn main() -> i32 { let match: i32 = 2; match = (match + 1); \
         if (is(match, 3)) { return 0; } return 1; }\n",
    );
}

/// Build `source` with AddressSanitizer (leaks included) and UBSan, run
/// it, and return its exit code; `None` when no such compiler exists.
fn run_sanitized(name: &str, source: &str) -> Option<i32> {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join(format!("{name}.fc"));
    let c_file = dir.path().join(format!("{name}.c"));
    std::fs::write(&src, source).unwrap();
    let out = fastc()
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&c_file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name} does not compile:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let runtime = common::workspace_root().join("runtime");
    for cc in ["clang", "gcc"] {
        let exe = dir.path().join(format!("{name}_{cc}"));
        let built = Command::new(cc)
            .args(["-std=c11", "-g", "-fsanitize=address,undefined"])
            .arg(format!("-I{}", runtime.display()))
            .arg(&c_file)
            .arg("-o")
            .arg(&exe)
            .output();
        if !built.is_ok_and(|o| o.status.success()) {
            continue;
        }
        // LeakSanitizer runs on Linux only (macOS's ASan rejects the
        // option with a warning).
        let asan = if cfg!(target_os = "linux") {
            "detect_leaks=1"
        } else {
            "detect_leaks=0"
        };
        let run = Command::new(&exe)
            .env("ASAN_OPTIONS", asan)
            .env("UBSAN_OPTIONS", "halt_on_error=1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        let report = [
            "ERROR: AddressSanitizer",
            "ERROR: LeakSanitizer",
            "runtime error:",
        ]
        .iter()
        .any(|m| stderr.contains(m));
        assert!(!report, "{name} ({cc}) has a sanitizer report:\n{stderr}");
        return run.status.code();
    }
    None
}

#[test]
fn programs_run_clean_under_sanitizers() {
    let cases: &[(&str, &str, i32)] = &[
        (
            "tree_of_strs",
            r#"
enum Node { Leaf(Str), Pair(Vec[Node]), Empty, }
fn drop_node(n: Node) -> i32 {
    match n {
        Node_Leaf(s) => { let k: i32 = cast(i32, str::byte_count(addr(s))); str::dispose(addrm(s)); return k; }
        Node_Pair(kids) => {
            let t: i32 = 0;
            while (vec::len(addr(kids)) > cast(usize, 0)) {
                if let some(k) = vec::pop(addrm(kids)) { t = (t + drop_node(k)); }
            }
            vec::release(addrm(kids));
            return t;
        }
        Node_Empty => { return 0; }
    }
}
fn main() -> i32 {
    let kids: Vec[Node] = vec::new(Node_Empty);
    vec::push(addrm(kids), Node_Leaf(str::from_cstr(cstr("abc"))));
    vec::push(addrm(kids), Node_Leaf(str::from_cstr(cstr("de"))));
    let inner: Vec[Node] = vec::new(Node_Empty);
    vec::push(addrm(inner), Node_Leaf(str::from_cstr(cstr("f"))));
    vec::push(addrm(kids), Node_Pair(inner));
    return drop_node(Node_Pair(kids));
}
"#,
            6,
        ),
        (
            "loop_control",
            r#"
enum Cmd { Add(i32), Skip, Stop, }
fn main() -> i32 {
    let cmds: Vec[Cmd] = vec::new(Cmd_Skip);
    vec::push(addrm(cmds), Cmd_Add(3));
    vec::push(addrm(cmds), Cmd_Skip);
    vec::push(addrm(cmds), Cmd_Add(4));
    vec::push(addrm(cmds), Cmd_Stop);
    vec::push(addrm(cmds), Cmd_Add(100));
    let total: i32 = 0;
    for (let i: usize = cast(usize, 0); i < vec::len(addr(cmds)); i = (i + cast(usize, 1))) {
        match vec::get(addr(cmds), i) {
            Cmd_Add(n) => { total = (total + n); }
            Cmd_Skip => { continue; }
            Cmd_Stop => { break; }
        }
    }
    vec::release(addrm(cmds));
    return total;
}
"#,
            7,
        ),
        (
            "nested_and_shadowing",
            r#"
enum In { V(i64), W, }
enum Out { Wrap(In, i32), None, }
fn f(o: Out) -> i64 {
    let v: i64 = cast(i64, 100);
    match o {
        Out_Wrap(i, v) => {
            let k: i64 = cast(i64, v);
            match i {
                In_V(v) => { let w: i64 = (v + k); return w; }
                In_W => { return k; }
            }
        }
        Out_None => { return v; }
    }
}
fn main() -> i32 {
    let a: i64 = f(Out_Wrap(In_V(cast(i64, 2)), 3));
    let b: i64 = f(Out_Wrap(In_W, 4));
    let c: i64 = f(Out_None);
    return cast(i32, ((a + b) + c) - cast(i64, 100));
}
"#,
            9,
        ),
    ];
    for (name, src, want) in cases {
        match run_sanitized(name, src) {
            Some(code) => assert_eq!(code, *want, "{name}"),
            None => {
                eprintln!("skipping: no C compiler with -fsanitize=address");
                return;
            }
        }
    }
}

fn have_z3() -> bool {
    Command::new("z3").arg("--version").output().is_ok()
}

/// `fastc prove` verdicts (status per function and clause).
fn verdicts(source: &str) -> Vec<(String, String, String)> {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("v.fc");
    std::fs::write(&src, source).unwrap();
    let out = fastc()
        .args(["prove", "--output-format", "json"])
        .arg(&src)
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!(
            "no JSON from fastc prove:\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    json["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["function"].as_str().unwrap_or("").to_string(),
                o["clause"].as_str().unwrap_or("").to_string(),
                o["status"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect()
}

#[test]
fn verifier_models_the_tag() {
    if !have_z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
enum Tok { Num(i64), Ident(usize), Eof, }

@ensures(is(result, Tok_Eof))
fn end() -> Tok { return Tok_Eof; }

@ensures(is(result, Tok_Num))
fn wrong() -> Tok { return Tok_Eof; }

@requires(is(t, Tok_Num))
@ensures(result == 1)
fn num_only(t: Tok) -> i32 {
    match t {
        Tok_Num(_) => { return 1; }
        Tok_Ident(_) => { return 2; }
        Tok_Eof => { return 3; }
    }
}

@ensures(result == 1)
fn iflet_without_else(t: Tok) -> i32 {
    if let Tok_Num(_) = t { return 1; }
    return 0;
}

@ensures(is(result, Tok_Eof) || is(result, Tok_Ident))
fn not_num(t: Tok) -> Tok {
    match t {
        Tok_Num(_) => { return Tok_Eof; }
        _ => { return t; }
    }
}

@ensures(is(result, Tok_Num) || is(result, Tok_Ident))
fn passthrough(t: Tok) -> Tok { return t; }

@ensures(result >= 0)
fn clamp(t: Tok) -> i64 {
    match t {
        Tok_Num(n) => { if (n < cast(i64, 0)) { return cast(i64, 0); } return n; }
        _ => { return cast(i64, 0); }
    }
}

@ensures(result > 0)
fn payload_unknown(t: Tok) -> i64 {
    match t {
        Tok_Num(n) => { return n; }
        _ => { return cast(i64, 1); }
    }
}

@ensures(forall(i in 0..n, is(t, Tok_Num) || (result == 0)))
fn quantified(t: Tok, n: i32) -> i32 {
    match t {
        Tok_Num(_) => { return 1; }
        _ => { return 0; }
    }
}

@ensures(exists(i in 0..1, is(result, Tok_Num)))
fn quantified_wrong() -> Tok { return Tok_Eof; }

fn main() -> i32 { return 0; }
"#;
    let got = verdicts(src);
    let status = |f: &str, clause: &str| {
        got.iter()
            .find(|(g, c, _)| g == f && c == clause)
            .map(|(_, _, s)| s.clone())
            .unwrap_or_else(|| panic!("no {clause} obligation for {f}: {got:?}"))
    };
    assert_eq!(status("end", "ensures"), "proven");
    assert_eq!(status("wrong", "ensures"), "disproved");
    assert_eq!(status("num_only", "ensures"), "proven");
    // An `if let` without else runs no arm for the other variants.
    assert_eq!(status("iflet_without_else", "ensures"), "disproved");
    assert_eq!(status("not_num", "ensures"), "proven");
    // The last variant is reachable: a third value of the tag is `Eof`.
    assert_eq!(status("passthrough", "ensures"), "disproved");
    assert_eq!(status("clamp", "ensures"), "proven");
    // A payload is an unknown value: nothing is proven about it.
    assert_ne!(status("payload_unknown", "ensures"), "proven");
    // `is` composes with bounded quantifiers (RFC 0012).
    assert_eq!(status("quantified", "ensures"), "proven");
    assert_eq!(status("quantified_wrong", "ensures"), "disproved");
}

/// A `match` binder named like a local whose `Vec` length VIR tracks is
/// another vector in its arm: an index into it is not proven by the
/// local's length (a false "proven" before; the binder here is empty).
/// The same read of the local itself, beside a binder of another name,
/// stays proven.
#[test]
fn a_binder_shadowing_a_tracked_vector_is_another_vector() {
    if !have_z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
enum E { A(Vec[u8]), B, }

fn shadowed(e: E) -> u8 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    vec::push(addrm(v), 3);
    vec::push(addrm(v), 4);
    let r: u8 = 0;
    match e {
        E_A(v) => { r = vec::get(addr(v), 3); }
        E_B => { r = 0; }
    }
    return r;
}

fn outer(e: E) -> u8 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    vec::push(addrm(v), 3);
    vec::push(addrm(v), 4);
    let r: u8 = 0;
    match e {
        E_A(w) => { r = vec::get(addr(v), 3); }
        E_B => { r = 0; }
    }
    return r;
}

fn main() -> i32 {
    let w: Vec[u8] = vec::new(cast(u8, 0));
    return cast(i32, shadowed(E_A(w)));
}
"#;
    let got = verdicts(src);
    let call_site = |f: &str| {
        got.iter()
            .find(|(g, c, _)| g.starts_with(&format!("{f}::")) && c == "call_site")
            .map(|(_, _, s)| s.clone())
            .unwrap_or_else(|| panic!("no call_site obligation for {f}: {got:?}"))
    };
    assert_ne!(call_site("shadowed"), "proven", "{got:?}");
    assert_eq!(call_site("outer"), "proven", "{got:?}");
}

/// Tiny deterministic generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

#[test]
fn mutated_programs_never_panic() {
    let root = common::workspace_root();
    let seeds: Vec<String> = [
        "examples/sum_types.fc",
        "examples/expr_interpreter.fc",
        "examples/selfhost-probe/lexer.fc",
    ]
    .iter()
    .map(|p| std::fs::read_to_string(root.join(p)).unwrap())
    .collect();
    let pieces = [
        "match",
        "=>",
        "_",
        "(",
        ")",
        "{",
        "}",
        ",",
        "if let",
        "is(",
        "Kind_Word(",
        "Tok_Eof",
        "Node_Bin(op, a, b)",
        "some(x)",
        "none",
        "ok(v)",
        "err(e)",
        "enum E { A(E), }",
        ";",
    ];
    let mut rng = Rng(0x5eed_5eed_1234_5678);
    let n = std::env::var("FASTC_SUMTYPES_MUTANTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(150usize);
    for i in 0..n {
        let seed = &seeds[i % seeds.len()];
        let bytes = seed.as_bytes();
        let mut text = String::new();
        // Splice: keep a prefix, insert a piece, keep a suffix.
        let a = rng.below(bytes.len());
        let b = (a + rng.below(200)).min(bytes.len());
        let (a, b) = (floor_char(seed, a), floor_char(seed, b));
        text.push_str(&seed[..a]);
        text.push_str(pieces[rng.below(pieces.len())]);
        text.push_str(&seed[b..]);
        let result = std::panic::catch_unwind(|| {
            let _ = fastc::compile(&text, "mutant.fc");
        });
        assert!(result.is_ok(), "fastc panicked on mutant {i}:\n{text}");
    }
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// A `const` is a C constant, and a value of an enum with payloads is
/// built by a constructor function: no constant, nor constant table
/// (RFC 0022), holds one (the C didn't compile). A table of an enum
/// without payloads is fine.
#[test]
fn a_constant_cannot_hold_an_enum_with_payloads() {
    rejected(
        "const_value",
        &format!("{SHAPE}const S: Shape = Shape_Empty;\nfn main() -> i32 {{ return 0; }}\n"),
        "a constant can't hold `Shape`, an enum with payloads",
    );
    rejected(
        "const_table",
        &format!(
            "{SHAPE}const T: arr(Shape, 2) = [Shape_Empty, Shape_Empty];\n\
             fn main() -> i32 {{ return 0; }}\n"
        ),
        "a constant can't hold `Shape`, an enum with payloads",
    );
    rejected(
        "const_table_of_tables",
        &format!(
            "{SHAPE}const T: arr(arr(Shape, 1), 1) = [[Shape_Empty]];\n\
             fn main() -> i32 {{ return 0; }}\n"
        ),
        "a constant can't hold `Shape`, an enum with payloads",
    );
    accepted(
        "unit_enum_table",
        "enum C { A, B, }\nconst T: arr(C, 2) = [C_A, C_B];\n\
         fn main() -> i32 { if (at(T, 1) == C_B) { return 0; } return 1; }\n",
    );
}
