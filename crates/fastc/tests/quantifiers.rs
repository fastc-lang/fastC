//! Bounded quantifiers in contracts (#89, RFC 0012, since 1.6).
//!
//! - `forall(i in lo..hi, p)` / `exists(i in lo..hi, p)` parse, format
//!   and typecheck only in specifications;
//! - at runtime each is a loop over the half-open range, whose body's
//!   index checks stay;
//! - the verifier models a slice's elements, so `fill`, `contains`,
//!   `is_sorted` and `max` are proven at V3 (`examples/quantifiers.fc`);
//! - and nothing it can't justify is proven: aliasing slices, callees
//!   that may write, unmodelled bodies, an index out of range, an
//!   assumption that holds only at some index. Each of these tests also
//!   kills a planted fault (`src/fault.rs`).
//!
//! Programs run under UBSan with every C compiler available, at `-O0` and
//! `-O2`, with `-Wall -Werror`.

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

fn report(src: &str) -> DischargeReport {
    compile_at(src, VerifyLevel::V2).1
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

/// The obligations of `function` of `kind`.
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

fn proven(o: &ContractObligation) -> bool {
    matches!(o.status, Status::Proven { .. })
}

/// Every obligation of `function` of `kind` is proven, or (`false`) none.
fn assert_proven(r: &DischargeReport, function: &str, kind: ObligationKind, want: bool, src: &str) {
    let obs = of(r, function, kind);
    assert!(
        !obs.is_empty(),
        "no {:?} obligation for {}\n{}",
        kind,
        function,
        src
    );
    for o in obs {
        assert_eq!(
            proven(o),
            want,
            "{} {:?} `{}`: {:?}\n{}",
            function,
            kind,
            fastc::fmt::expr_to_source(&o.expr),
            o.status,
            src
        );
    }
}

#[derive(Debug, PartialEq)]
enum End {
    Exit(i32),
    Trap,
    Contract,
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
                    "-Werror",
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
                "{} {}: {}",
                cc,
                opt,
                String::from_utf8_lossy(&built.stderr)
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
            let end = if stderr.contains("contract violated") {
                End::Contract
            } else if stderr.contains("runtime safety check failed") {
                End::Trap
            } else {
                End::Exit(out.status.code().unwrap_or(-1))
            };
            assert_eq!(end, want, "{} {}\n{}\n{}", cc, opt, stderr, src);
        }
    }
}

// ---------------------------------------------------------------------
// Syntax and typing
// ---------------------------------------------------------------------

#[test]
fn quantifiers_parse_format_and_round_trip() {
    let src = "@requires(forall(k in 0..s.len, at(s, k) > 0))\n\
               @ensures(result == exists(j in 1..(s.len - cast(usize, 1)), at(s, j) == x))\n\
               fn f(s: slice(i32), x: i32) -> bool {\n    return false;\n}\n";
    let formatted = fastc::format(src, "t.fc").expect("formats");
    assert!(
        formatted.contains("@requires(forall(k in 0..s.len, at(s, k) > 0))"),
        "{}",
        formatted
    );
    assert!(
        formatted.contains("exists(j in 1..(s.len - cast(usize, 1)), at(s, j) == x)"),
        "{}",
        formatted
    );
    assert_eq!(fastc::format(&formatted, "t.fc").unwrap(), formatted);
}

#[test]
fn forall_and_exists_are_not_keywords() {
    // A function named `exists` (or `forall`) is still callable: the
    // quantifier needs `name in` right after the `(`.
    let src = "fn exists(x: i32) -> bool { return x > 0; }\n\
               fn forall(in_: i32) -> i32 { return in_; }\n\
               fn main() -> i32 {\n\
                   let b: bool = exists(1);\n\
                   let in: i32 = 2;\n\
                   if (b) { return forall(in) - 2; }\n\
                   return 1;\n\
               }\n";
    check_at(src, VerifyLevel::V1, End::Exit(0));
}

#[test]
fn quantifiers_are_specifications_only() {
    let e = error(
        "fn f(s: slice(u8)) -> bool {\n\
             let b: bool = forall(k in 0..s.len, at(s, k) > cast(u8, 0));\n\
             return b;\n\
         }\nfn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("only allowed in a specification"), "{}", e);
    let e = error(
        "type Even = u32 where forall(k in 0..1, (self % 2) == 0);\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("not allowed in a refinement predicate"), "{}", e);
}

/// A quantifier's body is spec layer: none of RFC 0010's body shorthand,
/// so a chain of one operator still needs its parentheses there.
#[test]
fn quantifier_bodies_follow_the_contract_rules() {
    let e = error(
        "@requires(forall(k in 0..s.len, ((at(s, k) + at(s, k) + at(s, k)) < cast(u8, 10))))\n\
         fn f(s: slice(u8)) -> i32 { return 0; }\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(
        e.contains("chained binary operators require parentheses"),
        "{}",
        e
    );
}

#[test]
fn the_variable_is_new_and_the_range_integer() {
    let e = error(
        "@requires(forall(n in 0..n, n > 0))\nfn f(n: u32) -> void {}\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("shadows a name in scope"), "{}", e);
    let e = error(
        "@ensures(forall(result in 0..3, true))\nfn f() -> i32 { return 0; }\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("shadows a name in scope"), "{}", e);
    let e = error(
        "@requires(forall(k in 0..n, k > cast(usize, 0)))\nfn f(n: i32) -> void {}\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("type error"), "{}", e);
    let e = error(
        "@requires(forall(k in a..b, k > 0))\nfn f(a: i32, b: i64) -> void {}\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(
        e.contains("the range of `forall` goes from i32 to i64"),
        "{}",
        e
    );
    let e = error(
        "@requires(exists(k in 0..n, k + 1))\nfn f(n: i32) -> void {}\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(
        e.contains("the condition of `exists` must be a bool"),
        "{}",
        e
    );
    let e = error(
        "@requires(forall(k in 0.0..1.0, true))\nfn f() -> void {}\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(
        e.contains("parse") || e.contains("must be integers"),
        "{}",
        e
    );
    let e = error(
        "@requires(forall(k in 0, true))\nfn f() -> void {}\n\
         fn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("expected `..`"), "{}", e);
}

// ---------------------------------------------------------------------
// Runtime
// ---------------------------------------------------------------------

#[test]
fn a_quantified_contract_is_a_loop_at_runtime() {
    let lib = "@requires(forall(k in 0..s.len, at(s, k) != cast(u8, 0)))\n\
               @ensures(result == exists(k in 0..s.len, at(s, k) == x))\n\
               fn find(s: slice(u8), x: u8) -> bool {\n\
                   for (let i: usize = cast(usize, 0); i < s.len; i = i + cast(usize, 1)) {\n\
                       if (at(s, i) == x) { return true; }\n\
                   }\n\
                   return false;\n\
               }\n";
    let ok = format!(
        "{}fn main() -> i32 {{\n\
             let s: slice(u8) = bytes(\"abc\");\n\
             if (find(s, cast(u8, 98)) && !find(s, cast(u8, 100))) {{ return 0; }}\n\
             return 1;\n\
         }}\n",
        lib
    );
    for level in [VerifyLevel::V1, VerifyLevel::V2] {
        check_at(&ok, level, End::Exit(0));
    }
    // An empty range: `forall` is true, `exists` false.
    check_at(
        "fn main() -> i32 {\n\
             let s: slice(u8) = bytes(\"\");\n\
             @assert(forall(k in 0..s.len, at(s, k) == cast(u8, 7)));\n\
             @assert(!exists(k in 0..s.len, at(s, k) == cast(u8, 7)));\n\
             @assert(forall(k in 5..2, false));\n\
             return 0;\n\
         }\n",
        VerifyLevel::V1,
        End::Exit(0),
    );
}

#[test]
fn a_violated_quantifier_stops_the_program() {
    let src = "@requires(forall(k in 0..s.len, at(s, k) != cast(u8, 98)))\n\
               fn f(s: slice(u8)) -> u8 {\n\
                   return cast(u8, 0);\n\
               }\n\
               fn main() -> i32 {\n\
                   let s: slice(u8) = bytes(\"abc\");\n\
                   return cast(i32, f(s));\n\
               }\n";
    check_at(src, VerifyLevel::V1, End::Contract);
    // The body's index check stays in the loop: reading past the end
    // traps rather than reading out of bounds.
    let src = "fn main() -> i32 {\n\
                   let s: slice(u8) = bytes(\"ab\");\n\
                   @assert(forall(k in 0..(s.len + cast(usize, 1)), at(s, k) != cast(u8, 255)));\n\
                   return 0;\n\
               }\n";
    check_at(src, VerifyLevel::V1, End::Trap);
    check_at(src, VerifyLevel::V2, End::Trap);
}

#[test]
fn signed_and_narrow_ranges_and_nested_quantifiers() {
    let src = "fn main() -> i32 {\n\
                   let a: i8 = cast(i8, -3);\n\
                   let b: i8 = cast(i8, 127);\n\
                   @assert(forall(k in a..b, k < b));\n\
                   @assert(exists(k in a..b, k == cast(i8, 126)));\n\
                   @assert(forall(i in 0..4, exists(j in 0..5, j > i)));\n\
                   @assert(!forall(i in 0..4, forall(j in 0..4, i == j)));\n\
                   return 0;\n\
               }\n";
    check_at(src, VerifyLevel::V1, End::Exit(0));
}

// ---------------------------------------------------------------------
// Proofs
// ---------------------------------------------------------------------

#[test]
fn the_examples_prove_at_v3() {
    if !z3() {
        return;
    }
    let src = std::fs::read_to_string(workspace_root().join("examples/quantifiers.fc")).unwrap();
    let r = report(&src);
    for f in ["fill", "contains", "is_sorted", "max"] {
        for kind in [
            ObligationKind::Ensures,
            ObligationKind::InvariantEntry,
            ObligationKind::InvariantPreserved,
        ] {
            assert_proven(&r, f, kind, true, &src);
        }
    }
    for c in &r.checks {
        assert!(proven(c), "{:?} {:?}", c.function, c.status);
    }
    // And V3 accepts them (`@verify(V3)` on every function).
    let v3 = src.replace("\nfn ", "\n@verify(V3)\nfn ");
    compile_at(&v3, VerifyLevel::V2);
}

#[test]
fn quantified_counterexamples_name_the_index_and_the_elements() {
    if !z3() {
        return;
    }
    let src = "@requires(s.len == cast(usize, 3))\n\
               @requires(forall(k in 0..s.len, at(s, k) < cast(u8, 200)))\n\
               @ensures(forall(k in 0..s.len, at(s, k) < cast(u8, 200)))\n\
               fn f(s: slice(u8)) -> void {\n\
                   at(s, 1) = cast(u8, 250);\n\
               }\nfn main() -> i32 { return 0; }\n";
    let r = report(src);
    let ob = of(&r, "f", ObligationKind::Ensures)[0];
    let Status::Disproved { model, .. } = &ob.status else {
        panic!("{:?}", ob.status);
    };
    assert_eq!(
        model.get("k (witness)").map(String::as_str),
        Some("1"),
        "{:?}",
        model
    );
    assert_eq!(
        model.get("s.len").map(String::as_str),
        Some("3"),
        "{:?}",
        model
    );
    // The elements on entry; `s[3]` and later are past the length.
    assert!(
        model.contains_key("s[0]") && model.contains_key("s[2]"),
        "{:?}",
        model
    );
    assert!(model["s[1]"].parse::<u32>().unwrap() < 200, "{:?}", model);
    assert!(!model.contains_key("s[3]"), "{:?}", model);
}

#[test]
fn ranges_over_integers_are_decided_without_slices() {
    if !z3() {
        return;
    }
    let src = "@requires(n <= 100)\n\
               @ensures(forall(k in 0..n, (k * k) < 10000))\n\
               fn sq(n: i32) -> void {}\n\
               @requires(y >= 0)\n\
               @requires(forall(k in 0..x, k != y))\n\
               fn g(x: i32, y: i32) -> void {\n\
                   @assert(y >= x);\n\
               }\n\
               @ensures(exists(k in cast(i32, 2)..10, (k * k) == result))\n\
               fn nine() -> i32 { return 9; }\n\
               fn main() -> i32 { return 0; }\n";
    let r = report(src);
    assert_proven(&r, "sq", ObligationKind::Ensures, true, src);
    assert_proven(&r, "nine", ObligationKind::Ensures, true, src);
    // Needs the assumption at `k = y`, a term none of the bounds or reads
    // offer: the query with SMT quantifiers decides it (#89).
    assert_proven(&r, "g", ObligationKind::Assert, true, src);
}

#[test]
fn an_index_out_of_range_is_never_proven() {
    if !z3() {
        return;
    }
    // Every element equals itself, but the loop reads `s[s.len]`, which
    // traps: not proven (`bv-select-bounds-dropped`,
    // `bv-select-index-le`, `bv-quant-body-traps-dropped`).
    // In `h` the upper bound cannot overflow, so the interval tier
    // must reject the read itself: nothing says n <= s.len. Otherwise
    // the u8 range alone proves the body (`iv-select-unchecked`).
    let src = "@ensures(forall(k in 0..(s.len + cast(usize, 1)), at(s, k) == at(s, k)))\n\
               fn f(s: slice(u8)) -> void {}\n\
               @ensures(forall(k in 0..(s.len + cast(usize, 1)), at(s, k) >= cast(u8, 0)))\n\
               fn g(s: slice(u8)) -> void {}\n\
               @ensures(forall(k in 0..n, at(s, k) >= cast(u8, 0)))\n\
               fn h(s: slice(u8), n: usize) -> void {}\n\
               fn main() -> i32 { return 0; }\n";
    let r = report(src);
    assert_proven(&r, "f", ObligationKind::Ensures, false, src);
    assert_proven(&r, "g", ObligationKind::Ensures, false, src);
    assert_proven(&r, "h", ObligationKind::Ensures, false, src);
}

#[test]
fn an_assumed_range_says_nothing_past_its_end() {
    if !z3() {
        return;
    }
    // `bv-quant-range-inclusive` would assume `at(s, n) == 0` too.
    let src = "@requires(n < s.len)\n\
               @requires(forall(k in 0..n, at(s, k) == cast(u8, 0)))\n\
               fn f(s: slice(u8), n: usize) -> void {\n\
                   @assert(at(s, n) == cast(u8, 0));\n\
               }\nfn main() -> i32 { return 0; }\n";
    assert_proven(&report(src), "f", ObligationKind::Assert, false, src);
}

#[test]
fn some_is_not_every() {
    if !z3() {
        return;
    }
    // `bv-quant-forall-as-exists` swaps them; an assumed `exists` tried
    // only at the bounds (`bv-assumed-exists-instantiated`) would prove
    // the second.
    let src = "@requires(exists(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               fn f(s: slice(u8)) -> void {\n\
                   @assert(forall(k in 0..s.len, at(s, k) == cast(u8, 0)));\n\
               }\n\
               @requires(exists(k in 0..s.len, at(s, k) == cast(u8, 7)))\n\
               fn g(s: slice(u8)) -> void {\n\
                   @assert((at(s, 0) == cast(u8, 7)) || (at(s, s.len - cast(usize, 1)) == cast(u8, 7)));\n\
               }\nfn main() -> i32 { return 0; }\n";
    let r = report(src);
    assert_proven(&r, "f", ObligationKind::Assert, false, src);
    assert_proven(&r, "g", ObligationKind::Assert, false, src);
}

#[test]
fn two_assumptions_of_one_exists_have_their_own_witnesses() {
    if !z3() {
        return;
    }
    // Each call's `@ensures` is a fact about its own `k`: sharing one
    // constant (`bv-skolem-shared`) would prove `a == b`.
    let src = "@requires((n >= 0) && (n <= 100))\n\
               @ensures(exists(k in 0..n, (k * k) == result))\n\
               fn some_square(n: i32) -> i32 { return 0; }\n\
               fn caller(n: i32) -> void {\n\
                   if ((n >= 1) && (n <= 100)) {\n\
                       let a: i32 = some_square(n);\n\
                       let b: i32 = some_square(n);\n\
                       @assert(a == b);\n\
                   }\n\
               }\nfn main() -> i32 { return 0; }\n";
    assert_proven(&report(src), "caller", ObligationKind::Assert, false, src);
}

#[test]
fn a_write_through_another_slice_may_change_this_one() {
    if !z3() {
        return;
    }
    // `t` may be `s` (`lower-store-keeps-aliases`); `helper` may write
    // `s` (`lower-call-keeps-elems`).
    let src = "@requires(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               @ensures(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               fn alias(s: slice(u8), t: slice(u8)) -> void {\n\
                   if (t.len > cast(usize, 0)) { at(t, cast(usize, 0)) = cast(u8, 1); }\n\
                   return;\n\
               }\n\
               fn helper(s: slice(u8)) -> void {\n\
                   if (s.len > cast(usize, 0)) { at(s, cast(usize, 0)) = cast(u8, 1); }\n\
               }\n\
               @requires(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               @ensures(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               fn calls(s: slice(u8)) -> void {\n\
                   helper(s);\n\
                   return;\n\
               }\n\
               fn reader(s: slice(u8)) -> usize { return s.len; }\n\
               @requires(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               @ensures(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               fn reads(s: slice(u8)) -> void {\n\
                   discard(reader(s));\n\
                   return;\n\
               }\n\
               @requires(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               @ensures(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               fn untouched(s: slice(u8)) -> void {}\n\
               fn main() -> i32 { return 0; }\n";
    let r = report(src);
    assert_proven(&r, "alias", ObligationKind::Ensures, false, src);
    assert_proven(&r, "calls", ObligationKind::Ensures, false, src);
    assert_proven(&r, "untouched", ObligationKind::Ensures, true, src);
    // A callee that never writes memory keeps them.
    assert_proven(&r, "reads", ObligationKind::Ensures, true, src);
    // Both stores and calls can be run: the contract fails at runtime
    // when `t` is `s`.
    let run = format!(
        "{}fn main() -> i32 {{\n\
             let s: slice(u8) = bytes(\"\\0\\0\");\n\
             alias(s, s);\n\
             return 0;\n\
         }}\n",
        src.replace("fn main() -> i32 { return 0; }\n", "")
    );
    check_at(&run, VerifyLevel::V2, End::Contract);
}

#[test]
fn an_unmodelled_body_may_have_written_the_elements() {
    if !z3() {
        return;
    }
    // VIR doesn't model a `switch`, so the body is not modelled: its
    // `@ensures` can't read the entry elements (`vc-unmodelled-elems-kept`).
    // The parameters are never assigned, so the `@requires` are assumed.
    let src = "@requires(s.len > cast(usize, 0))\n\
               @requires(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               @ensures(forall(k in 0..s.len, at(s, k) == cast(u8, 0)))\n\
               fn f(s: slice(u8), x: i32) -> void {\n\
                   switch (x) {\n\
                       case 1:\n\
                           at(s, cast(usize, 0)) = cast(u8, 1);\n\
                       default:\n\
                           discard(x);\n\
                   }\n\
                   return;\n\
               }\nfn main() -> i32 { return 0; }\n";
    assert_proven(&report(src), "f", ObligationKind::Ensures, false, src);
}

#[test]
fn callers_assume_what_a_callee_ensures_about_elements() {
    if !z3() {
        return;
    }
    // (A callee's `@ensures` is assumed when it returns a value: a void
    // function falling off its end checks none, #87.)
    let src = "@ensures(forall(k in 0..s.len, at(s, k) == v))\n\
               fn fill(s: slice(u8), v: u8) -> usize {\n\
                   let i: usize = cast(usize, 0);\n\
                   @invariant(i <= s.len)\n\
                   @invariant(forall(k in 0..i, at(s, k) == v))\n\
                   while (i < s.len) {\n\
                       at(s, i) = v;\n\
                       i = i + cast(usize, 1);\n\
                   }\n\
                   return i;\n\
               }\n\
               @requires(forall(k in 0..s.len, at(s, k) == cast(u8, 9)))\n\
               fn want_nines(s: slice(u8)) -> void {}\n\
               fn caller(s: slice(u8)) -> void {\n\
                   discard(fill(s, cast(u8, 9)));\n\
                   want_nines(s);\n\
                   if (s.len > cast(usize, 2)) {\n\
                       @assert(at(s, 2) == cast(u8, 9));\n\
                   }\n\
               }\nfn main() -> i32 { return 0; }\n";
    let r = report(src);
    assert_proven(&r, "fill", ObligationKind::Ensures, true, src);
    assert_proven(&r, "caller", ObligationKind::Assert, true, src);
    let site = r
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::CallSite && o.function.contains("want_nines"))
        .unwrap();
    assert!(proven(site), "{:?}", site.status);
}

#[test]
fn proven_checks_leave_the_c_and_runs_agree() {
    if !z3() {
        return;
    }
    let src = std::fs::read_to_string(workspace_root().join("examples/quantifiers.fc")).unwrap();
    check_at(&src, VerifyLevel::V1, End::Exit(0));
    check_at(&src, VerifyLevel::V2, End::Exit(0));
    // At V2 the proven contract loops are gone from the C.
    let (c, _) = compile_at(&src, VerifyLevel::V2);
    assert!(!c.contains("@ensures(forall"), "{}", c);
    let (c1, _) = compile_at(&src, VerifyLevel::V1);
    assert!(c1.contains("@ensures(forall"), "{}", c1);
}

#[test]
fn a_spec_file_states_a_quantified_contract() {
    if !z3() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let files = [
        (
            "fastc.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
        ),
        (
            "specs/arrays.fcs",
            "/// Every element of `s` becomes `v`.\n\
             @ensures(forall(k in 0..s.len, at(s, k) == v))\n\
             spec fn fill(s: slice(u8), v: u8) -> u8;\n",
        ),
        (
            "src/main.fc",
            "@implements(arrays::fill)\n\
             fn fill(s: slice(u8), v: u8) -> u8 {\n\
                 let i: usize = cast(usize, 0);\n\
                 @invariant(i <= s.len)\n\
                 @invariant(forall(k in 0..i, at(s, k) == v))\n\
                 while (i < s.len) {\n\
                     at(s, i) = v;\n\
                     i = i + cast(usize, 1);\n\
                 }\n\
                 return v;\n\
             }\n\
             fn main() -> i32 {\n\
                 let s: slice(u8) = bytes(\"ab\");\n\
                 return cast(i32, fill(s, cast(u8, 0)));\n\
             }\n",
        ),
    ];
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(args)
            .current_dir(dir.path())
            .env("XDG_CACHE_HOME", dir.path().join(".cache"))
            .env("HOME", dir.path())
            .output()
            .expect("run fastc")
    };
    let out = run(&["fmt", "--check", "specs/arrays.fcs"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = run(&["prove", "--level", "V3", "--output-format", "json"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}\n{}",
        stdout,
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let ens = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["clause"] == "ensures")
        .unwrap();
    assert_eq!(ens["status"], "proven", "{}", ens);
}
