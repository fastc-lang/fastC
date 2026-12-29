//! The 1.6 syntax for self-hosting (#292, RFC 0022):
//!
//! - character literals are integer literals spelled as characters;
//! - array literals (`[a, b]`, `[v; N]`) and constant tables;
//! - sub-slices, `at(s, lo..hi)`, checked `lo <= hi <= len` unless proven;
//! - trailing commas in every list, and `fastc fmt`'s 100-column width;
//! - `///` on struct fields, enum variants, methods and `extern` items.
//!
//! Programs run with every UBSan-capable C compiler, at `-O0` and `-O2`,
//! with `-Wall -Wextra -Werror`.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{
    ContractObligation, DischargeConfig, DischargeReport, ObligationKind, Status,
};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf()
}

#[test]
fn grammar_and_stability_rfc_list_the_lexer_keywords_and_annotations() {
    use std::collections::BTreeSet;
    let read = |path: &str| std::fs::read_to_string(workspace_root().join(path)).unwrap();
    let grammar = read("documentation/docs/reference/grammar.md");
    let rfc = read("docs/rfcs/0031-stability.md");
    let lexer = read("crates/fastc/src/lexer/token.rs");
    let fixed: BTreeSet<_> = lexer
        .lines()
        .filter_map(|line| line.trim().strip_prefix("#[token(\"")?.strip_suffix("\")]"))
        .filter(|word| word.starts_with('@') || word.starts_with(char::is_alphabetic))
        .collect();
    fn blocks<'a>(doc: &'a str, heading: &str, count: usize) -> BTreeSet<&'a str> {
        doc.split_once(heading)
            .unwrap()
            .1
            .split("```text")
            .skip(1)
            .take(count)
            .flat_map(|block| block.split_once("```").unwrap().0.split_whitespace())
            .collect()
    }
    let mut reference = blocks(&grammar, "### Keywords", 1);
    reference.extend(blocks(&grammar, "### Annotation tokens", 1));
    assert_eq!(reference, fixed, "grammar reference");
    assert_eq!(blocks(&rfc, "### Reserved inventory", 2), fixed, "RFC 0031");
}

fn z3() -> bool {
    let ok = fastc::discharge::SmtBackend::detect().is_available();
    if !ok {
        eprintln!("skipping: z3 not on PATH");
    }
    ok
}

/// C compilers on PATH that link UBSan.
fn compilers(dir: &Path) -> Vec<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    let mut out: Vec<String> = Vec::new();
    for cc in ["cc", "gcc", "clang"] {
        let ok = Command::new(cc)
            .args(["-fsanitize=undefined", "-o"])
            .arg(dir.join("probe"))
            .arg(&probe)
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            out.push(cc.to_string());
        }
    }
    out
}

fn config() -> DischargeConfig {
    DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    }
}

fn compile_at(src: &str, level: VerifyLevel) -> (String, DischargeReport) {
    let (c, _, report) = fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &config(),
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    (c, report)
}

fn error(src: &str) -> String {
    match fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &DischargeConfig::default(),
        &VerifyPolicy::default(),
    ) {
        Ok(_) => panic!("accepted:\n{}", src),
        Err(e) => format!("{:?}", e),
    }
}

fn of<'r>(
    r: &'r DischargeReport,
    function: &str,
    kind: ObligationKind,
) -> Vec<&'r ContractObligation> {
    r.obligations
        .iter()
        .filter(|o| o.function == function && o.kind == kind)
        .collect()
}

/// The safety checks of `function` of `kind`.
fn checks_of<'r>(
    r: &'r DischargeReport,
    function: &str,
    kind: ObligationKind,
) -> Vec<&'r ContractObligation> {
    r.checks
        .iter()
        .filter(|o| o.function == function && o.kind == kind)
        .collect()
}

fn proven(o: &ContractObligation) -> bool {
    matches!(o.status, Status::Proven { .. })
}

#[derive(Debug, PartialEq)]
enum End {
    Exit(i32),
    Trap,
}

/// Run `src`, compiled at `level`, with every UBSan-capable compiler; each
/// run must end in `want`, with no undefined behaviour.
fn check_at(src: &str, level: VerifyLevel, want: End) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ccs = compilers(dir);
    if ccs.is_empty() || cfg!(windows) {
        eprintln!("skipping: no C compiler with UBSan");
        return;
    }
    let c = dir.join("t.c");
    std::fs::write(&c, compile_at(src, level).0).unwrap();
    for cc in &ccs {
        for opt in ["-O0", "-O2"] {
            let bin = dir.join(format!("t_{}{}", cc, opt));
            let built = Command::new(cc)
                .args([
                    "-std=c11",
                    opt,
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-Wno-unused-parameter",
                    "-Wno-unused-function",
                    "-fsanitize=undefined",
                    "-fno-sanitize-recover=all",
                    "-I",
                ])
                .arg(workspace_root().join("runtime"))
                .arg(&c)
                .arg("-o")
                .arg(&bin)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{} {}: {}\n{}",
                cc,
                opt,
                String::from_utf8_lossy(&built.stderr),
                src
            );
            let out = Command::new(&bin).output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !stderr.contains("runtime error"),
                "{} {}: {}\n{}",
                cc,
                opt,
                stderr,
                src
            );
            let end = if stderr.contains("runtime safety check failed") {
                End::Trap
            } else {
                End::Exit(out.status.code().unwrap_or(-1))
            };
            assert_eq!(end, want, "{} {}\n{}\n{}", cc, opt, stderr, src);
        }
    }
}

fn run(src: &str, want: End) {
    check_at(src, VerifyLevel::V1, want);
}

fn fmt(src: &str) -> String {
    let once = fastc::format(src, "t.fc").unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    let twice = fastc::format(&once, "t.fc").unwrap();
    assert_eq!(once, twice, "formatting is not idempotent");
    once
}

// ---------------------------------------------------------------------
// Character literals
// ---------------------------------------------------------------------

#[test]
fn character_literals_are_their_code_points() {
    run(
        "fn main() -> i32 {\n\
             let nl: u8 = '\\n';\n\
             let q: u8 = '\\'';\n\
             let bs: u8 = '\\\\';\n\
             let e: u32 = '\\u{E9}';\n\
             let euro: u32 = '€';\n\
             let big: u32 = '\\u{10FFFF}';\n\
             if nl != 10 { return 1; }\n\
             if q != 39 { return 2; }\n\
             if bs != 92 { return 3; }\n\
             if e != 233 { return 4; }\n\
             if euro != 8364 { return 5; }\n\
             if big != 1114111 { return 6; }\n\
             if 'é' != e { return 7; }\n\
             let a = 'a';\n\
             return a - 97;\n\
         }\n",
        End::Exit(0),
    );
}

#[test]
fn character_literals_take_the_type_of_their_context() {
    // A byte compared with a literal: the literal is a `u8`; a `switch`
    // over a byte with character labels; a constant.
    run(
        "const SEMI: u8 = ';';\n\
         fn class(c: u8) -> i32 {\n\
             switch c {\n\
                 case 'a': { return 1; }\n\
                 case ';': { return 2; }\n\
                 default: { return 0; }\n\
             }\n\
         }\n\
         fn main() -> i32 {\n\
             let b: u8 = 97;\n\
             if b != 'a' { return 9; }\n\
             if class(SEMI) != 2 { return 8; }\n\
             return class('a') - 1;\n\
         }\n",
        End::Exit(0),
    );
    let e = error("fn f() -> u8 { let c: u8 = '€'; return c; }\n");
    assert!(
        e.contains("character literal `'€'` (8364) does not fit in `u8`"),
        "{}",
        e
    );
    let e = error("fn f() -> i8 { return 'é'; }\n");
    assert!(e.contains("does not fit in `i8`"), "{}", e);
}

#[test]
fn malformed_character_literals_say_why() {
    for (src, why) in [
        ("''", "empty character literal"),
        ("'ab'", "holds one character"),
        ("'\\x41'", "unknown escape"),
        ("'\\u{D800}'", "surrogate"),
        ("'\\u{110000}'", "above U+10FFFF"),
        ("'\\u{1234567}'", "1 to 6 hex digits"),
    ] {
        let e = error(&format!("fn f() -> u32 {{ return {}; }}\n", src));
        assert!(e.contains(why), "{}: {}", src, e);
    }
    let e = error("fn f() -> u32 { return 'a; }\n");
    assert!(e.contains("no closing"), "{}", e);
}

#[test]
fn fmt_keeps_the_spelling_of_character_literals() {
    let src = "const T: arr(u32, 3) = [97, 'a', '\\u{61}'];\n\n\
               fn f(c: u8) -> bool {\n    return (c == 'a') || (c == 97) || (c == '\\n');\n}\n";
    assert_eq!(fmt(src), src);
}

// ---------------------------------------------------------------------
// Array literals and constant tables
// ---------------------------------------------------------------------

#[test]
fn array_literals_build_local_arrays() {
    run(
        "struct Grid {\n    cells: arr(arr(u8, 2), 2),\n    n: i32,\n}\n\
         fn sum(a: arr(i32, 3)) -> i32 {\n    return at(a, 0) + at(a, 1) + at(a, 2);\n}\n\
         fn main() -> i32 {\n\
             let a = [1, 2, 3];\n\
             let z: arr(u8, 64) = [0; 64];\n\
             let sevens: arr(u16, 40) = [7; 40];\n\
             let g = Grid { cells: [[1, 2], [3, 4]], n: 2 };\n\
             if sum(a) != 6 { return 1; }\n\
             if sum([10, 20, 30]) != 60 { return 2; }\n\
             if at(z, 63) != 0 { return 3; }\n\
             if at(sevens, 39) != 7 { return 4; }\n\
             if at(at(g.cells, 1), 0) != 3 { return 5; }\n\
             a = [4, 5, 6];\n\
             return sum(a) - 15;\n\
         }\n",
        End::Exit(0),
    );
}

#[test]
fn array_literal_elements_run_left_to_right_once() {
    // Each element is evaluated once, in order (C leaves an initializer
    // list's order unspecified), and `[v; N]` evaluates `v` once.
    run(
        "struct Ctr {\n    n: i32,\n}\n\
         fn next(c: mref(Ctr)) -> i32 {\n    deref(c).n = deref(c).n + 1;\n    return deref(c).n;\n}\n\
         fn main() -> i32 {\n\
             let c = Ctr { n: 0 };\n\
             let a = [next(addrm(c)), next(addrm(c)), next(addrm(c))];\n\
             if at(a, 0) != 1 { return 1; }\n\
             if at(a, 2) != 3 { return 2; }\n\
             let b: arr(i32, 5) = [next(addrm(c)); 5];\n\
             if at(b, 4) != 4 { return 3; }\n\
             return c.n - 4;\n\
         }\n",
        End::Exit(0),
    );
}

#[test]
fn array_literals_are_typed_by_their_context() {
    let e = error("fn main() -> i32 { let a: arr(u8, 4) = [1, 2, 3]; return 0; }\n");
    assert!(
        e.contains("this array literal has 3 elements, but the type `arr(u8, 4)` needs 4"),
        "{}",
        e
    );
    let e = error("fn main() -> i32 { let a: arr(u8, 2) = [1, 256]; return 0; }\n");
    assert!(e.contains("does not fit in `u8`"), "{}", e);
    let e = error("fn main() -> i32 { let a = [1, true]; return 0; }\n");
    assert!(e.contains("type mismatch"), "{}", e);
    let e = error("fn main() -> i32 { let a = []; return 0; }\n");
    assert!(e.contains("needs at least one element"), "{}", e);
    let e = error(
        "fn main() -> i32 { let v: Vec[u8] = vec::new(cast(u8, 0)); let a = [v; 2]; return 0; }\n",
    );
    assert!(e.contains("can't be copied"), "{}", e);
    let e = error("fn main() -> i32 { let a = [0; 0]; return 0; }\n");
    assert!(e.contains("at least one element"), "{}", e);
    let e = error("@requires([1, 2] == [1, 2])\nfn f() -> i32 { return 0; }\n");
    assert!(e.contains("can't appear in a contract"), "{}", e);
}

#[test]
fn array_lengths_are_compared() {
    // Before 1.6 an `arr(u8, 8)` accepted an `arr(u8, 2)`, and the copy
    // read 6 bytes past its source.
    let e = error(
        "fn main() -> i32 {\n\
             let small: arr(u8, 2) = [1, 2];\n\
             let big: arr(u8, 8) = small;\n\
             return cast(i32, at(big, 7));\n\
         }\n",
    );
    assert!(
        e.contains("expected `arr(u8, 8)`, got `arr(u8, 2)`"),
        "{}",
        e
    );
    let e = error(
        "fn f(a: arr(u8, 4)) -> u8 { return at(a, 3); }\n\
         fn main() -> i32 { let b: arr(u8, 3) = [1, 2, 3]; return cast(i32, f(b)); }\n",
    );
    assert!(e.contains("arr(u8, 4)"), "{}", e);
}

#[test]
fn constant_tables_are_static_and_read_only() {
    let src = "const HEX: arr(u8, 16) = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f'];\n\
               const N: usize = 4;\n\
               const ROW: arr(i32, N) = [0; N];\n\
               const NESTED: arr(arr(u8, 2), 2) = [[1, 2], [3, 4]];\n\
               fn second(t: arr(u8, 16)) -> u8 {\n    return at(t, 1);\n}\n\
               fn main() -> i32 {\n\
                   let i: usize = 10;\n\
                   if at(HEX, i) != 'a' { return 1; }\n\
                   if second(HEX) != '1' { return 2; }\n\
                   let copy = HEX;\n\
                   at(copy, 0) = 'X';\n\
                   if at(HEX, 0) != '0' { return 3; }\n\
                   if at(at(NESTED, 1), 1) != 4 { return 4; }\n\
                   let r = addr(HEX);\n\
                   if at(deref(r), 15) != 'f' { return 5; }\n\
                   return at(ROW, 3);\n\
               }\n";
    let (c, _) = compile_at(src, VerifyLevel::V1);
    assert!(
        c.contains("static uint8_t const HEX[16] = {48, 49,"),
        "{}",
        c
    );
    assert!(
        c.contains("static int32_t const ROW[4] = {0, 0, 0, 0};"),
        "{}",
        c
    );
    run(src, End::Exit(0));

    for (body, want) in [
        ("at(T, 0) = 1;", "cannot assign to part of the constant `T`"),
        (
            "let p = addrm(T);",
            "cannot take a mutable reference to the constant `T`",
        ),
        (
            "let p = addrm(at(T, 1));",
            "cannot take a mutable reference to part of the constant `T`",
        ),
        (
            "let s = at(T, 0..1);",
            "cannot take a sub-slice of the constant `T`",
        ),
    ] {
        let e = error(&format!(
            "const T: arr(u8, 2) = [1, 2];\nfn main() -> i32 {{ {} return 0; }}\n",
            body
        ));
        assert!(e.contains(want), "{}: {}", body, e);
    }
    let e = error("const T: arr(u8, 3) = [1, 2];\n");
    assert!(e.contains("its value has 2 elements"), "{}", e);
    let e = error("const T: arr(i8, 2) = [1, 200];\n");
    assert!(e.contains("does not fit"), "{}", e);
    let e = error("const T: u8 = [1];\n");
    assert!(e.contains("its value is an array"), "{}", e);
    let e = error("const T: arr(u8, 2) = 1;\n");
    assert!(e.contains("its value is not an array"), "{}", e);
}

// ---------------------------------------------------------------------
// Sub-slices
// ---------------------------------------------------------------------

#[test]
fn sub_slices_view_part_of_a_slice_or_an_array() {
    run(
        "fn sum(s: slice(u8)) -> u32 {\n\
             let t: u32 = 0;\n\
             let i: usize = 0;\n\
             while i < s.len {\n\
                 t += cast(u32, at(s, i));\n\
                 i += 1;\n\
             }\n\
             return t;\n\
         }\n\
         fn zero(s: slice(u8)) -> void {\n\
             let i: usize = 0;\n\
             while i < s.len {\n\
                 at(s, i) = 0;\n\
                 i += 1;\n\
             }\n\
         }\n\
         fn main() -> i32 {\n\
             let buf: arr(u8, 6) = [1, 2, 3, 4, 5, 6];\n\
             let all = at(buf, 0..6);\n\
             if sum(all) != 21 { return 1; }\n\
             if sum(at(all, 2..4)) != 7 { return 2; }\n\
             if at(all, 1..1).len != 0 { return 3; }\n\
             zero(at(buf, 4..6));\n\
             if sum(at(buf, 0..6)) != 10 { return 4; }\n\
             let b = bytes(\"hello\");\n\
             let lo: usize = 1;\n\
             return cast(i32, sum(at(at(b, lo..b.len), 0..2))) - 209;\n\
         }\n",
        End::Exit(0),
    );
}

#[test]
fn a_sub_slice_out_of_range_traps() {
    for range in ["0..7", "3..2", "6..7"] {
        run(
            &format!(
                "fn len_of(s: slice(u8)) -> usize {{ return s.len; }}\n\
                 fn main() -> i32 {{\n\
                     let buf: arr(u8, 6) = [0; 6];\n\
                     let lo: usize = {lo};\n\
                     let hi: usize = {hi};\n\
                     return cast(i32, len_of(at(buf, lo..hi)));\n\
                 }}\n",
                lo = range.split("..").next().unwrap(),
                hi = range.split("..").nth(1).unwrap()
            ),
            End::Trap,
        );
    }
    // A sub-slice of a slice checks against the slice's length.
    run(
        "fn tail(s: slice(u8), n: usize) -> usize {\n    return at(s, n..s.len).len;\n}\n\
         fn main() -> i32 {\n    return cast(i32, tail(bytes(\"abc\"), 4));\n}\n",
        End::Trap,
    );
}

#[test]
fn sub_slice_bounds_are_proven_and_lengths_known() {
    if !z3() {
        return;
    }
    // The check is proven from the guard; the callee's `@requires` from the
    // sub-slice's length; the checks leave the C.
    let src = "@requires(i < s.len)\n\
               fn get(s: slice(u8), i: usize) -> u8 {\n    return at(s, i);\n}\n\
               fn first_of_window(s: slice(u8), lo: usize, n: usize) -> u8 {\n\
                   if (lo > s.len) || (n > (s.len - lo)) || (n == 0) {\n\
                       return 0;\n\
                   }\n\
                   let w = at(s, lo..(lo + n));\n\
                   return get(w, n - 1);\n\
               }\n\
               fn main() -> i32 {\n    return cast(i32, first_of_window(bytes(\"abc\"), 1, 2)) - 99;\n}\n";
    let (c, r) = compile_at(src, VerifyLevel::V3);
    let checks = checks_of(&r, "first_of_window", ObligationKind::Bounds);
    assert!(!checks.is_empty());
    assert!(checks.iter().all(|o| proven(o)), "{:?}", checks);
    let calls = of(&r, "first_of_window", ObligationKind::CallSite);
    assert!(calls.iter().all(|o| proven(o)), "{:?}", calls);
    let body = c.split("first_of_window(").nth(2).unwrap_or(&c);
    assert!(!body.contains("fc_trap"), "{}", c);
    check_at(src, VerifyLevel::V3, End::Exit(0));
}

#[test]
fn an_unproven_sub_slice_keeps_its_check() {
    if !z3() {
        return;
    }
    // Off by one: `hi` may be `s.len + 1`. Not proven (kills the fault
    // `vc-subrange-goal-true`), so the check stays in the C.
    let src = "fn rest(s: slice(u8)) -> usize {\n\
                   if s.len == 0 {\n        return 0;\n    }\n\
                   return at(s, 1..(s.len + 1)).len;\n\
               }\n\
               fn main() -> i32 {\n    return cast(i32, rest(bytes(\"ab\")));\n}\n";
    let (c, r) = compile_at(src, VerifyLevel::V2);
    let checks = checks_of(&r, "rest", ObligationKind::Bounds);
    assert_eq!(checks.len(), 1, "{:?}", r.checks);
    assert!(!proven(checks[0]), "{:?}", checks[0].status);
    assert!(
        matches!(
            checks[0].status,
            Status::Disproved { .. } | Status::Runtime { .. }
        ),
        "{:?}",
        checks[0].status
    );
    assert!(c.contains("fc_trap"), "{}", c);
    check_at(src, VerifyLevel::V2, End::Trap);
    // At V3 `fastc prove` fails on it: adversarial case 210.
}

#[test]
fn sub_slices_respect_escape_and_writability() {
    let e = error(
        "fn w() -> slice(u8) {\n    let b: arr(u8, 4) = [0; 4];\n    return at(b, 0..2);\n}\n",
    );
    assert!(e.contains("returns a reference to local `b`"), "{}", e);
    let e = error("fn w(a: ref(arr(u8, 4))) -> slice(u8) {\n    return at(deref(a), 0..2);\n}\n");
    assert!(e.contains("reached through a `ref`"), "{}", e);
    let e = error("fn w(s: slice(u8), i: i32) -> slice(u8) {\n    return at(s, i..s.len);\n}\n");
    assert!(e.contains("must be a `usize`"), "{}", e);
    let e = error("fn w(v: i32) -> usize {\n    return at(v, 0..1).len;\n}\n");
    assert!(e.contains("cannot take a sub-slice of `i32`"), "{}", e);
    let e = error("@requires(at(s, 0..1).len == 1)\nfn w(s: slice(u8)) -> void {}\n");
    assert!(e.contains("can't appear in a contract"), "{}", e);
    let e = error("fn w(s: slice(u8)) -> usize { return at(s, ..1).len; }\n");
    assert!(e.contains("needs its start"), "{}", e);
    let e = error("fn w(s: slice(u8)) -> usize { return at(s, 1..).len; }\n");
    assert!(e.contains("needs its end"), "{}", e);
    // An `mref` is exclusive (RFC 0016): a sub-slice of an array is a
    // loan of it, so it can't be passed or held beside an `mref` to it.
    let e = error(
        "fn f(s: slice(u8), a: mref(arr(u8, 4))) -> void {\n    at(s, 0) = 1;\n    at(deref(a), 0) = 2;\n}\n\
         fn main() -> i32 {\n    let a: arr(u8, 4) = [0; 4];\n    f(at(a, 0..2), addrm(a));\n    return 0;\n}\n",
    );
    assert!(e.contains("gets an `mref` to `a`"), "{}", e);
    let e = error(
        "fn main() -> i32 {\n    let a: arr(u8, 4) = [0; 4];\n    let s = at(a, 0..2);\n    let m = addrm(a);\n    at(deref(m), 0) = 5;\n    return cast(i32, s.len);\n}\n",
    );
    assert!(
        e.contains("while `s` still holds a reference to `a`"),
        "{}",
        e
    );
    // Through an `mref`, and of a by-value parameter (the callee's copy).
    run(
        "fn fill(s: slice(u8)) -> void { at(s, 0) = 9; }\n\
         fn via(a: mref(arr(u8, 4))) -> void { fill(at(deref(a), 1..3)); }\n\
         fn mine(a: arr(u8, 4)) -> u8 { fill(at(a, 0..1)); return at(a, 0); }\n\
         fn main() -> i32 {\n\
             let a: arr(u8, 4) = [0; 4];\n\
             via(addrm(a));\n\
             if mine(a) != 9 { return 1; }\n\
             return cast(i32, at(a, 1)) - 9;\n\
         }\n",
        End::Exit(0),
    );
}

// ---------------------------------------------------------------------
// Trailing commas and the formatter's line width
// ---------------------------------------------------------------------

#[test]
fn trailing_commas_are_accepted_everywhere_a_list_breaks() {
    let src = "struct Pair[A, B,] {\n    a: A,\n    b: B,\n}\n\
               extern \"C\" {\n    fn abs(x: i32,) -> i32;\n}\n\
               trait Shape {\n    fn area(self: ref(Self),) -> i32;\n}\n\
               fn pick[T: Ord,](x: T, y: T,) -> T {\n    discard(y);\n    return x;\n}\n\
               fn main() -> i32 {\n\
                   let p: Pair[i32, u8,] = Pair { a: 1, b: 2, };\n\
                   let f = |x: i32, y: i32,| -> i32 { return x - y; };\n\
                   let a = [1, 2, 3,];\n\
                   return (pick(p.a, at(a, 0),) + 1) - f(4, 2,);\n\
               }\n";
    run(src, End::Exit(0));
    // Written back without them when the list fits on its line.
    let out = fmt(src);
    assert!(
        out.contains("fn pick[T: Ord](x: T, y: T) -> T {"),
        "{}",
        out
    );
    assert!(out.contains("let a = [1, 2, 3];"), "{}", out);
}

#[test]
fn fmt_breaks_lists_past_100_columns() {
    let src = "fn parse_header(input: slice(u8), start: usize, end: usize, max_fields: usize, strict: bool) -> i32 {\n    return 0;\n}\n\
               fn main() -> i32 {\n    return parse_header(bytes(\"GET / HTTP/1.1\"), 0, 14, 32, true) + parse_header(bytes(\"x\"), 0, 1, 1, false);\n}\n";
    let out = fmt(src);
    assert!(
        out.contains(
            "fn parse_header(\n    input: slice(u8),\n    start: usize,\n    end: usize,\n    max_fields: usize,\n    strict: bool,\n) -> i32 {"
        ),
        "{}",
        out
    );
    for line in out.lines() {
        assert!(line.chars().count() <= 100, "{}\n{}", line, out);
    }
    // A broken list that fits again is joined.
    let narrow = out.replace("max_fields", "m").replace("strict", "s");
    let again = fmt(&narrow);
    assert!(
        again.contains("fn parse_header(input: slice(u8), start: usize, end: usize, m: usize, s: bool) -> i32 {"),
        "{}",
        again
    );
}

#[test]
fn fmt_fills_long_tables_and_breaks_long_literals() {
    let mut src = String::from("const T: arr(u8, 64) = [");
    for i in 0..64 {
        if i > 0 {
            src.push_str(", ");
        }
        src.push_str(&format!("{}", (i * 7) % 256));
    }
    src.push_str("];\n");
    let out = fmt(&src);
    assert!(
        out.starts_with("const T: arr(u8, 64) = [\n    0, 7, 14,"),
        "{}",
        out
    );
    assert!(out.ends_with(",\n];\n"), "{}", out);
    assert!(out.lines().count() > 3, "{}", out);
    for line in out.lines() {
        assert!(line.chars().count() <= 100, "{}", line);
    }
    let lit = "struct Config {\n    name_length_limit: usize,\n    header_count_limit: usize,\n    body_size_limit_in_bytes: usize,\n}\n\n\
               fn main() -> i32 {\n    let c = Config { name_length_limit: 1024, header_count_limit: 64, body_size_limit_in_bytes: 1048576 };\n    return 0;\n}\n";
    let out = fmt(lit);
    assert!(
        out.contains("    let c = Config {\n        name_length_limit: 1024,\n        header_count_limit: 64,\n        body_size_limit_in_bytes: 1048576,\n    };"),
        "{}",
        out
    );
}

// ---------------------------------------------------------------------
// Doc comments on members
// ---------------------------------------------------------------------

#[test]
fn doc_comments_on_fields_variants_methods_and_externs_are_kept() {
    let src = "/// A token.\n\
               struct Token {\n    /// Its kind.\n    kind: u8,\n    /// Where it starts.\n    ///\n    /// In bytes.\n    start: usize,\n}\n\n\
               enum Kind {\n    /// A word.\n    Word,\n    /// A number.\n    Number,\n}\n\n\
               trait Named {\n    /// The name.\n    fn name(self: ref(Self)) -> i32;\n}\n\n\
               impl Named for Token {\n    /// The kind is the name.\n    fn name(self: ref(Self)) -> i32 {\n        return cast(i32, deref(self).kind);\n    }\n}\n\n\
               extern \"C\" {\n    /// The C library's `abs`.\n    fn abs(x: i32) -> i32;\n    /// A handle.\n    opaque Handle;\n}\n\n\
               fn main() -> i32 {\n    let t = Token { kind: 0, start: 0 };\n    return t.name();\n}\n";
    assert_eq!(fmt(src), src);
    let file = {
        let tokens = fastc::lexer::strip_comments(fastc::lexer::Lexer::new(src).collect());
        fastc::parser::Parser::new(&tokens, src, "t.fc")
            .parse_file()
            .unwrap()
    };
    let token = file
        .items
        .iter()
        .find_map(|i| match i {
            fastc::ast::Item::Struct(s) if s.name == "Token" => Some(s),
            _ => None,
        })
        .unwrap();
    assert_eq!(token.fields[0].doc_comments, vec!["Its kind."]);
    assert_eq!(
        token.fields[1].doc_comments,
        vec!["Where it starts.", "", "In bytes."]
    );
    run(src, End::Exit(0));
}

#[test]
fn a_doc_comment_must_document_something() {
    for (src, what) in [
        (
            "struct S {\n    a: i32,\n    /// dangling\n}\n",
            "next field",
        ),
        ("enum E {\n    A,\n    /// dangling\n}\n", "next variant"),
        ("extern \"C\" {\n    /// dangling\n}\n", "next item"),
    ] {
        let e = error(src);
        assert!(e.contains(what), "{}: {}", src, e);
        assert!(e.contains("write `//`"), "{}", e);
    }
}
