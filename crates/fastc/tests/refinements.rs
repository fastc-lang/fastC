//! Refinement types (#22) and `@assert` / `@invariant` / ghost code (#23).
//!
//! Each proof form is tested with programs that must be proven and with
//! near misses that must *not* be: an invariant not preserved, one not
//! established on entry, a refinement violated on one path, an assert that
//! can fail. Unproven points keep their runtime checks, which the C
//! programs here exercise. Tests that need a proof skip when `z3` is not on
//! PATH; everything about runtime checks and diagnostics runs without it.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, DischargeReport, ObligationKind, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn compile_at(src: &str, level: VerifyLevel, prove: bool) -> (String, DischargeReport) {
    // A generous budget: the sum invariant is nonlinear, and CI machines
    // are slow; a timeout would only turn a proof into a runtime check.
    let cfg = DischargeConfig {
        enable: prove,
        smt_budget_ms: 20_000,
        smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
        smt_rlimit_max: None,
        ..DischargeConfig::default()
    };
    let (c, _, report) = fastc::compile_with_policy(
        src,
        "refine_test.fc",
        P10Config::standard(),
        &cfg,
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("fastc rejected the program: {:?}", e));
    (c, report)
}

fn compile(src: &str, prove: bool) -> (String, DischargeReport) {
    compile_at(src, VerifyLevel::V2, prove)
}

fn rejected(src: &str) -> String {
    match fastc::compile(src, "refine_test.fc") {
        Ok(_) => panic!("expected fastc to reject:\n{}", src),
        Err(e) => format!("{:?}", e),
    }
}

/// The C body of `name`'s definition (not its prototype).
fn fn_body<'a>(c: &'a str, name: &str) -> &'a str {
    let needle = format!(" {}(", name);
    let start = c
        .lines()
        .scan(0usize, |off, line| {
            let at = *off;
            *off += line.len() + 1;
            Some((at, line))
        })
        .find(|(_, line)| line.contains(&needle) && line.trim_end().ends_with('{'))
        .map(|(at, _)| at)
        .unwrap_or_else(|| panic!("definition of {} not found", name));
    let end = c[start..].find("\n}").map(|j| start + j).unwrap_or(c.len());
    &c[start..end]
}

fn status<'a>(r: &'a DischargeReport, function: &str, kind: ObligationKind) -> Vec<&'a Status> {
    r.obligations
        .iter()
        .filter(|o| o.function == function && o.kind == kind)
        .map(|o| &o.status)
        .collect()
}

fn proven(s: &Status) -> bool {
    matches!(s, Status::Proven { .. })
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf()
}

fn c_compiler() -> Option<String> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    Command::new(&cc)
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| cc)
}

/// Compile the C with `-Wall -Werror` and run it: `Some(exit code)`, with
/// `None` for "killed by a signal" (a trap), or `None` overall without a
/// C compiler.
fn run_c(label: &str, c: &str) -> Option<Option<i32>> {
    let cc = c_compiler()?;
    let dir = tempfile::Builder::new()
        .prefix(&format!("fastc_refine_{label}_"))
        .tempdir()
        .unwrap();
    let src = dir.path().join("main.c");
    std::fs::write(&src, c).unwrap();
    let bin = dir.path().join("main");
    let built = Command::new(&cc)
        .args(["-std=c11", "-Wall", "-Werror", "-I"])
        .arg(workspace_root().join("runtime"))
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{label}: {cc} rejected the C:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let out = Command::new(&bin).output().unwrap();
    Some(out.status.code())
}

const DIV: &str = r#"
type NonZero = i64 where self != 0;

fn div(a: i64, b: NonZero) -> i64 {
    return a / b;
}

fn safe(x: i64) -> i64 {
    if (x != cast(i64, 0)) {
        return div(cast(i64, 100), x);
    }
    return cast(i64, 0);
}

fn main() -> i32 {
    return cast(i32, safe(cast(i64, 4))) - 25;
}
"#;

#[test]
fn division_by_a_nonzero_refinement_has_no_zero_check() {
    // Independent of Z3: the predicate rules out zero syntactically.
    let (c, _) = compile(DIV, false);
    let body = fn_body(&c, "fc_user_div");
    assert!(!body.contains("== 0"), "zero check left in:\n{}", body);
    // `MIN / -1` is still checked (#149): the refinement says nothing
    // about it.
    assert!(body.contains("INT64_MIN"), "{}", body);
    assert!(!body.contains("fc_contract_fail"), "{}", body);
    // Without a proof the caller checks the argument.
    assert!(fn_body(&c, "safe").contains("refinement NonZero"));
    assert_eq!(run_c("div", &c), c_compiler().map(|_| Some(0)));
}

#[test]
fn a_proven_argument_costs_nothing() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let (c, report) = compile(DIV, true);
    assert!(
        status(&report, "safe", ObligationKind::Refinement)
            .iter()
            .all(|s| proven(s))
    );
    assert!(
        !fn_body(&c, "safe").contains("fc_contract_fail"),
        "{}",
        fn_body(&c, "safe")
    );
}

#[test]
fn literal_zero_argument_is_disproved_and_rejected_at_v3() {
    let src = r#"
type NonZero = i64 where self != 0;
fn div(a: i64, b: NonZero) -> i64 { return a / b; }
@verify(V3)
fn bad() -> i64 { return div(cast(i64, 10), cast(i64, 0)); }
fn main() -> i32 { return 0; }
"#;
    let cfg = DischargeConfig::default();
    let res = fastc::compile_verified(
        src,
        "refine_test.fc",
        false,
        P10Config::standard(),
        &cfg,
        &VerifyPolicy::at(VerifyLevel::V2),
    );
    assert!(res.is_err(), "V3 accepted a call with a zero divisor");
    if z3_available() {
        let (_, report) = compile(src, true);
        assert!(matches!(
            status(&report, "bad", ObligationKind::Refinement)[0],
            Status::Disproved { .. }
        ));
    }
}

const SUM: &str = r#"
@requires((n >= 0) && (n <= 1000))
@ensures(result == ((n * (n + 1)) / 2))
fn sum(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    @invariant((i >= 0) && (i <= n))
    @invariant(total == ((i * (i + 1)) / 2))
    while (i < n) {
        i = i + 1;
        total = total + i;
    }
    return total;
}

fn main() -> i32 {
    return sum(10) - 55;
}
"#;

#[test]
fn sum_loop_invariants_prove_the_postcondition() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let (c, report) = compile(SUM, true);
    for kind in [
        ObligationKind::Ensures,
        ObligationKind::InvariantEntry,
        ObligationKind::InvariantPreserved,
    ] {
        let s = status(&report, "sum", kind);
        assert!(
            !s.is_empty() && s.iter().all(|s| proven(s)),
            "{:?}: {:?}",
            kind,
            s
        );
    }
    let body = fn_body(&c, "sum");
    assert!(!body.contains("@invariant"), "{}", body);
    assert!(!body.contains("@ensures"), "{}", body);
    assert_eq!(run_c("sum", &c), c_compiler().map(|_| Some(0)));
}

#[test]
fn unproven_invariants_are_checked_at_the_loop_head() {
    // Without Z3 nothing is proven; the program still runs correctly.
    let (c, report) = compile(SUM, false);
    assert!(
        status(&report, "sum", ObligationKind::InvariantPreserved)
            .iter()
            .all(|s| !proven(s))
    );
    assert_eq!(fn_body(&c, "sum").matches("@invariant").count(), 2);
    assert_eq!(run_c("sum_checked", &c), c_compiler().map(|_| Some(0)));
}

#[test]
fn an_invariant_that_is_not_preserved_is_not_proven_and_traps() {
    let src = r#"
fn count(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    @invariant((i >= 0) && (total == i))
    while (i < n) {
        i = i + 1;
        total = total + 2;
    }
    return total;
}
fn main() -> i32 { return count(3); }
"#;
    let (c, report) = compile(src, z3_available());
    let pres = status(&report, "count", ObligationKind::InvariantPreserved);
    assert!(!proven(pres[0]), "{:?}", pres);
    if z3_available() {
        // Established on entry, but its check stays: both must be proven.
        assert!(proven(
            status(&report, "count", ObligationKind::InvariantEntry)[0]
        ));
    }
    assert!(fn_body(&c, "count").contains("@invariant"));
    if let Some(code) = run_c("not_preserved", &c) {
        assert_ne!(code, Some(6), "the broken invariant was not caught");
    }
}

#[test]
fn an_invariant_not_established_on_entry_is_disproved() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
fn down(n: i32) -> i32 {
    let i: i32 = 5;
    @invariant(i <= 0)
    while (i < n) {
        i = i - 1;
    }
    return i;
}
fn main() -> i32 { return 0; }
"#;
    let (c, report) = compile(src, true);
    assert!(matches!(
        status(&report, "down", ObligationKind::InvariantEntry)[0],
        Status::Disproved { .. }
    ));
    assert!(fn_body(&c, "down").contains("@invariant"));
}

#[test]
fn a_loop_without_invariants_is_left_to_the_interval_tier() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@ensures(result >= 0)
fn f(n: i32) -> i32 {
    let i: i32 = 0;
    while (i < n) { i = i + 1; }
    return i;
}
fn main() -> i32 { return 0; }
"#;
    // #94: the interval tier infers `i >= 0` at the loop head, without
    // an invariant and without Z3.
    let (_, report) = compile(src, true);
    assert!(matches!(
        status(&report, "f", ObligationKind::Ensures)[0],
        Status::Proven {
            tier: fastc::discharge::Tier::Interval
        }
    ));
}

#[test]
fn a_refinement_violated_on_one_path_is_disproved() {
    let src = r#"
type Pos = i32 where self > 0;
fn pick(x: i32) -> Pos {
    if (x > 10) {
        return x;
    }
    return x + 1;
}
fn main() -> i32 { return pick(0) - 1; }
"#;
    let (c, report) = compile(src, z3_available());
    let s = status(&report, "pick", ObligationKind::Refinement);
    assert_eq!(s.len(), 2);
    if z3_available() {
        assert!(proven(s[0]), "{:?}", s);
        assert!(matches!(s[1], Status::Disproved { .. }), "{:?}", s);
    }
    assert!(fn_body(&c, "pick").contains("refinement Pos"));
    assert_eq!(run_c("one_path", &c), c_compiler().map(|_| Some(0)));
}

#[test]
fn an_unproven_flow_traps_at_runtime() {
    let src = r#"
type Port = u16 where self > 0;
fn zero() -> u16 {
    let i: i32 = 0;
    while (i < 3) { i = i + 1; }
    return cast(u16, i - 3);
}
fn main() -> i32 {
    let p: Port = zero();
    return cast(i32, p);
}
"#;
    let (c, report) = compile(src, z3_available());
    assert!(!proven(
        status(&report, "main", ObligationKind::Refinement)[0]
    ));
    if let Some(code) = run_c("flow_trap", &c) {
        assert_ne!(code, Some(0), "a zero Port was accepted");
    }
}

#[test]
fn refined_return_values_are_assumed_by_callers() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
type NonZero = i64 where self != 0;
fn three() -> NonZero { return cast(i64, 3); }
fn use_it(a: i64) -> i64 {
    let b: NonZero = three();
    return a / b;
}
fn main() -> i32 { return cast(i32, use_it(cast(i64, 9))) - 3; }
"#;
    let (c, report) = compile(src, true);
    for f in ["three", "use_it"] {
        assert!(
            status(&report, f, ObligationKind::Refinement)
                .iter()
                .all(|s| proven(s)),
            "{}",
            f
        );
    }
    assert!(!fn_body(&c, "use_it").contains("fc_contract_fail"));
    assert_eq!(run_c("ret", &c), c_compiler().map(|_| Some(0)));
}

#[test]
fn predicates_may_use_constants_and_chain() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
const LIMIT: i32 = 100;
type Pos = i32 where self > 0;
type Small = Pos where self < LIMIT;
fn widen(s: Small) -> Pos { return s; }
fn bad(p: Pos) -> Small { return p; }
fn main() -> i32 { return widen(5) - 5; }
"#;
    let (_, report) = compile(src, true);
    assert!(proven(
        status(&report, "widen", ObligationKind::Refinement)[0]
    ));
    assert!(matches!(
        status(&report, "bad", ObligationKind::Refinement)[0],
        Status::Disproved { .. }
    ));
}

#[test]
fn contract_implication_short_circuits_only_a_false_premise() {
    let source = r#"
fn check(x: i32) { @assert(x != 0 ==> (10 / x) == 10); }
fn main() -> i32 { check(0); check(1); return 0; }
"#;
    let (c, _) = compile(source, false);
    if let Some(code) = run_c("implies_skip", &c) {
        assert_eq!(code, Some(0));
        let (bad, _) = compile(&source.replace("check(1)", "check(2)"), false);
        assert_ne!(run_c("implies_fail", &bad).unwrap(), Some(0));
    }
}

#[test]
fn asserts_are_checked_unless_proven_and_suggest_a_precondition() {
    let src = r#"
fn f(x: i32) -> i32 {
    @assert(x > 0);
    return x;
}
fn g(x: i32) -> i32 {
    if (x > 3) {
        @assert(x > 2);
    }
    return x;
}
fn main() -> i32 { return f(1) - 1; }
"#;
    let (c, report) = compile(src, z3_available());
    assert!(fn_body(&c, "f").contains("@assert(x > 0)"));
    if z3_available() {
        let f = report
            .obligations
            .iter()
            .find(|o| o.function == "f" && o.kind == ObligationKind::Assert)
            .unwrap();
        assert!(matches!(f.status, Status::Disproved { .. }));
        assert_eq!(
            f.suggestion
                .as_ref()
                .map(fastc::fmt::expr_to_source)
                .as_deref(),
            Some("x > 0")
        );
        assert!(proven(status(&report, "g", ObligationKind::Assert)[0]));
        assert!(!fn_body(&c, "g").contains("@assert"));
    }
}

const GHOST: &str = r#"
fn keep(x: i32) -> i32 {
    ghost let old: i32 = x;
    let y: i32 = x;
    @assert(y == old);
    return y;
}
fn main() -> i32 { return keep(7) - 7; }
"#;

#[test]
fn ghost_code_is_erased_once_its_checks_are_proven() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let (c, report) = compile(GHOST, true);
    assert!(proven(status(&report, "keep", ObligationKind::Assert)[0]));
    let body = fn_body(&c, "keep");
    assert!(!body.contains("old"), "ghost code in the C:\n{}", body);
}

#[test]
fn ghost_code_stays_while_a_check_needs_it() {
    // V1 keeps every check, so the ghost value is computed for it.
    let (c, _) = compile_at(GHOST, VerifyLevel::V1, z3_available());
    assert!(fn_body(&c, "keep").contains("old"));
    assert_eq!(run_c("ghost_kept", &c), c_compiler().map(|_| Some(0)));
    // V0 checks nothing, so it is erased again.
    let (c, _) = compile_at(GHOST, VerifyLevel::V0, false);
    assert!(!fn_body(&c, "keep").contains("old"));
}

#[test]
fn ghost_values_cannot_reach_executable_code() {
    let e = rejected(
        "fn f(x: i32) -> i32 { ghost let g: i32 = x; return g; } fn main() -> i32 { return 0; }",
    );
    assert!(e.contains("ghost variable `g`"), "{}", e);
    let e = rejected(
        "fn f(x: i32) -> i32 { ghost let g: i32 = x; g = 1; return x; } fn main() -> i32 { return 0; }",
    );
    assert!(e.contains("can't be assigned"), "{}", e);
    let e = rejected(
        "fn h() -> i32 { return 1; } fn f(x: i32) -> i32 { ghost let g: i32 = h(); return x; } \
         fn main() -> i32 { return 0; }",
    );
    assert!(e.contains("ghost initializer"), "{}", e);
}

#[test]
fn refined_types_are_confined_to_checked_positions() {
    let pre = "type Port = u16 where self > 0;\n";
    for (body, needle) in [
        (
            "fn f(p: ref(Port)) -> i32 { return 0; }",
            "can only be the type",
        ),
        (
            "fn f(x: u16) -> u16 { return cast(Port, x); }",
            "can only be the type",
        ),
        ("const P: Port = 80;", "can only be the type"),
        ("fn id[T](x: T, p: Port) -> T { return x; }", "generic"),
        (
            "fn f(p: Port) -> i32 { let q: mref(u16) = addrm(p); return 0; }",
            "mutable reference",
        ),
        ("type Bad = f64 where self > 0.0;", "integer or bool"),
        ("type Loop = Loop2; type Loop2 = Loop;", "refers to itself"),
    ] {
        let src = format!("{}{}\nfn main() -> i32 {{ return 0; }}\n", pre, body);
        let e = rejected(&src);
        assert!(e.contains(needle), "{}\n{}", body, e);
    }
}

#[test]
fn predicates_are_typechecked_and_side_effect_free() {
    let e = rejected("type T = i32 where self + 1; fn main() -> i32 { return 0; }");
    assert!(e.contains("bool"), "{}", e);
    let e = rejected(
        "fn g(x: i32) -> bool { return true; } type T = i32 where g(self); \
         fn main() -> i32 { return 0; }",
    );
    assert!(e.contains("function calls are not allowed"), "{}", e);
}

#[test]
fn module_struct_and_imported_refinement_can_share_a_name() {
    let src = r#"
mod scalar {
    pub type CodePoint = u32 where (self <= 1114111) && ((self < 55296) || (self > 57343));
}
mod css {
    pub struct CodePoint { c: u32, }
    pub fn decode(c: u32) -> CodePoint { return CodePoint { c: c }; }
}
mod reader {
    use css::*;
    pub fn read(p: CodePoint) -> u32 { return p.c; }
}
use scalar::CodePoint;
fn bad() -> CodePoint { return 55296; }
fn main() -> i32 {
    let p = css::decode(65);
    return cast(i32, reader::read(p));
}
"#;
    let (c, report) = compile(src, z3_available());
    let checks = status(&report, "bad", ObligationKind::Refinement);
    assert_eq!(checks.len(), 1);
    if z3_available() {
        assert!(matches!(checks[0], Status::Disproved { .. }));
    }
    assert!(fn_body(&c, "bad").contains("fc_contract_fail"));
}

#[test]
fn same_named_aliases_keep_their_own_predicates() {
    let src = r#"
mod positive {
    pub type Value = i32 where self > 0;
    pub type Number = Value;
}
mod negative {
    pub type Value = i32 where self < 0;
}
use positive::Number;
use negative::Value;
fn good() -> Number { return 1; }
fn bad() -> Value { return 1; }
fn main() -> i32 { return 0; }
"#;
    let (_, report) = compile(src, z3_available());
    let good = status(&report, "good", ObligationKind::Refinement);
    let bad = status(&report, "bad", ObligationKind::Refinement);
    assert_eq!((good.len(), bad.len()), (1, 1));
    if z3_available() {
        assert!(proven(good[0]));
        assert!(matches!(bad[0], Status::Disproved { .. }));
    }
}

#[test]
fn qualified_predicates_never_share_an_underscore_key() {
    let src = r#"
type a__Value = i32 where self < 0;
mod a { pub type Value = i32 where self > 0; }
use a::Value;
type Negative = a__Value;
fn pos() -> Value { return 1; }
fn neg() -> Negative { return -1; }
fn wrong_pos() -> Value { return -1; }
fn wrong_neg() -> Negative { return 1; }
fn main() -> i32 { return pos() + neg(); }
"#;
    let prove = z3_available();
    let (c, report) = compile(src, prove);
    for (name, valid) in [
        ("pos", true),
        ("neg", true),
        ("wrong_pos", false),
        ("wrong_neg", false),
    ] {
        let obligations = status(&report, name, ObligationKind::Refinement);
        assert_eq!(obligations.len(), 1, "{name}");
        if prove {
            if valid {
                assert!(proven(obligations[0]), "{name}");
            } else {
                assert!(matches!(obligations[0], Status::Disproved { .. }), "{name}");
            }
        }
    }
    assert_eq!(run_c("alias_keys", &c), c_compiler().map(|_| Some(0)));
    for name in ["wrong_pos", "wrong_neg"] {
        let (c, _) = compile(
            &src.replace(
                "return pos() + neg();",
                &format!("discard({name}()); return 0;"),
            ),
            false,
        );
        if let Some(code) = run_c(name, &c) {
            assert_ne!(
                code,
                Some(0),
                "{name} returned without a refinement failure"
            );
        }
    }
}

#[test]
fn two_glob_imports_cannot_choose_a_refinement_by_order() {
    let e = rejected(
        r#"
mod a { pub type Value = i32 where self > 0; }
mod b { pub type Value = i32 where self < 0; }
use a::*;
use b::*;
fn read(x: Value) -> i32 { return x; }
fn main() -> i32 { return 0; }
"#,
    );
    assert!(e.contains("ambiguous name"), "{e}");
}

#[test]
fn local_alias_collision_is_still_rejected() {
    let e = rejected("mod m { struct Point { c: i32, } type Point = i32; }");
    assert!(e.contains("same name as another type"), "{e}");
}

#[test]
fn plain_aliases_are_transparent() {
    let src = r#"
type Count = i32;
type Total = Count;
fn add(a: Count, b: Total) -> Count { return a + b; }
fn main() -> i32 { let c: Count = add(2, 3); return c - 5; }
"#;
    let (c, report) = compile(src, false);
    assert!(report.obligations.is_empty());
    assert!(!c.contains("refinement"));
    assert_eq!(run_c("plain", &c), c_compiler().map(|_| Some(0)));
}

#[test]
fn functions_used_as_values_check_refined_parameters_on_entry() {
    let src = r#"
type NonZero = i64 where self != 0;
fn div(a: i64, b: NonZero) -> i64 { return a / b; }
fn apply(f: fn(i64, i64) -> i64, x: i64) -> i64 { return f(x, cast(i64, 0)); }
fn main() -> i32 { return cast(i32, apply(div, cast(i64, 1))); }
"#;
    let (c, _) = compile(src, z3_available());
    let body = fn_body(&c, "fc_user_div");
    assert!(body.contains("on entry"), "{}", body);
    if let Some(code) = run_c("escape", &c) {
        assert_ne!(
            code,
            Some(0),
            "a zero divisor reached div through a pointer"
        );
    }
}

#[test]
fn refinement_checks_are_kept_at_v0_but_asserts_are_not() {
    let src = r#"
type Pos = i32 where self > 0;
fn f(x: i32) -> Pos {
    @assert(x > 0);
    return x;
}
fn main() -> i32 { return f(1) - 1; }
"#;
    let (c, report) = compile_at(src, VerifyLevel::V0, false);
    let body = fn_body(&c, "f");
    assert!(body.contains("refinement Pos"), "{}", body);
    assert!(!body.contains("@assert"), "{}", body);
    let flow = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Refinement)
        .unwrap();
    assert_eq!(report.keeps_check(flow), Some(true));
}

#[test]
fn struct_fields_check_refinements_on_write() {
    let src = r#"
type Port = u16 where self > 0;
struct Conn { port: Port, retries: i32, }
fn mk(p: u16) -> Conn {
    let c: Conn = Conn { port: p, retries: 0 };
    c.port = p;
    return c;
}
fn main() -> i32 {
    let c: Conn = mk(cast(u16, 8));
    return cast(i32, c.port) - 8;
}
"#;
    let (c, report) = compile(src, false);
    assert_eq!(status(&report, "mk", ObligationKind::Refinement).len(), 2);
    assert_eq!(fn_body(&c, "mk").matches("refinement Port").count(), 2);
    assert_eq!(run_c("fields", &c), c_compiler().map(|_| Some(0)));
}

#[test]
fn field_refinements_observe_earlier_writes_only() {
    if !z3_available() {
        return;
    }
    for (fields, safe) in [
        ("a: reset(addrm(x)), b: x", false),
        ("b: x, a: reset(addrm(x))", true),
    ] {
        let src = format!(
            r#"
type Pos = i32 where self > 0;
struct Pair {{ a: i32, b: Pos, }}
fn reset(p: mref(i32)) -> i32 {{ deref(p) = 0; return 1; }}
fn main() -> i32 {{
    let x: i32 = 1;
    let pair = Pair {{ {fields} }};
    return pair.b;
}}
"#
        );
        let (c, report) = compile(&src, true);
        let checks = status(&report, "main", ObligationKind::Refinement);
        assert_eq!(checks.len(), 1);
        assert_eq!(proven(checks[0]), safe, "{fields}: {checks:?}");
        assert_eq!(c.contains("refinement Pos"), !safe);
        if let Some(exit) = run_c("field_order", &c) {
            let trap = if cfg!(windows) { Some(3) } else { None };
            assert_eq!(exit, if safe { Some(1) } else { trap });
        }
    }
}

#[test]
fn a_store_index_can_mutate_a_refined_initializer() {
    let src = r#"
type Pos = i32 where self > 0;
struct Pair { b: Pos, }
@ensures(result == 0)
fn reset(p: mref(i32)) -> usize { deref(p) = 0; return 0; }
fn main() -> i32 {
    let x: i32 = 1;
    let a: arr(Pair, 1) = [Pair { b: 1 }];
    at(a, reset(addrm(x))) = Pair { b: x };
    return x;
}
"#;
    let (c, report) = compile(src, z3_available());
    let field = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Refinement && &src[o.span.clone()] == "x")
        .expect("field flow for x");
    assert!(!proven(&field.status));
    let body = fn_body(&c, "fc_user_main");
    assert!(!body.contains("fc_user___tmp"), "{body}");
    assert_eq!(body.matches("reset(").count(), 1, "{body}");
    assert!(
        body.find("reset(").unwrap() < body.rfind("refinement Pos").unwrap(),
        "{body}"
    );
    if let Some(exit) = run_c("store_field", &c) {
        assert_eq!(exit, if cfg!(windows) { Some(3) } else { None });
    }
}

#[test]
fn void_postconditions_cover_implicit_and_explicit_returns() {
    let src = r#"
@ensures(x > 0)
fn positive(x: i32) -> void { if x > 0 { return; } }
fn main() -> i32 { positive(1); positive(0); return 0; }
"#;
    for (level, expected) in [
        (VerifyLevel::V0, 0),
        (VerifyLevel::V1, 2),
        (VerifyLevel::V2, 2),
    ] {
        let (c, _) = compile_at(src, level, z3_available());
        assert_eq!(
            fn_body(&c, "positive").matches("fc_contract_fail(").count(),
            expected
        );
        if let Some(exit) = run_c("void_return", &c) {
            let trap = if cfg!(windows) { Some(3) } else { None };
            assert_eq!(exit, if expected == 0 { Some(0) } else { trap });
        }
    }
}

#[test]
fn implicit_void_return_checks_the_state_after_defers() {
    let src = r#"
@ensures(deref(p) == 1)
fn finish(p: mref(i32)) -> void {
    defer { deref(p) = 1; }
    deref(p) = 0;
}
fn main() -> i32 { let x: i32 = 0; finish(addrm(x)); return x - 1; }
"#;
    let (c, _) = compile_at(src, VerifyLevel::V1, false);
    let body = fn_body(&c, "finish");
    assert_eq!(body.matches("fc_contract_fail(").count(), 1, "{body}");
    assert!(body.find("= 1;").unwrap() < body.find("fc_contract_fail(").unwrap());
    if let Some(exit) = run_c("defer_void", &c) {
        assert_eq!(exit, Some(0));
    }
}

#[test]
fn locals_cannot_hide_a_refined_callee() {
    let e = rejected(
        r#"
type NonZero = i64 where self != 0;
fn div(a: i64, b: NonZero) -> i64 { return a / b; }
fn f() -> i64 {
    if (true) { let div: i64 = cast(i64, 1); discard(div); }
    return div(cast(i64, 1), cast(i64, 0));
}
fn main() -> i32 { return 0; }
"#,
    );
    assert!(e.contains("names both a local"), "{}", e);
}

#[test]
fn discharge_json_names_the_new_clauses() {
    let (_, report) = compile(SUM, false);
    let json = report.to_json();
    for clause in ["\"invariant_entry\"", "\"invariant_preserved\""] {
        assert!(json.contains(clause), "{}", json);
    }
    let (_, report) = compile(DIV, false);
    assert!(report.to_json().contains("\"refinement\""));
    // IDs are stable across compilations and unique.
    let (_, again) = compile(DIV, false);
    let ids: Vec<_> = report.obligations.iter().map(|o| o.id.clone()).collect();
    let ids2: Vec<_> = again.obligations.iter().map(|o| o.id.clone()).collect();
    assert_eq!(ids, ids2);
    let mut dedup = ids.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(dedup.len(), ids.len());
}

#[test]
fn weakening_a_predicate_invalidates_cached_proofs() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let prove = |pred: &str| {
        let src = format!(
            "type P = i32 where {};\ntype Q = i32 where self > 0;\n\
             fn conv(p: P) -> Q {{ return p; }}\nfn main() -> i32 {{ return 0; }}\n",
            pred
        );
        let cfg = DischargeConfig {
            enable: true,
            cache_root: Some(dir.path().to_path_buf()),
            ..DischargeConfig::default()
        };
        let (_, _, report) = fastc::compile_with_policy(
            &src,
            "refine_test.fc",
            P10Config::standard(),
            &cfg,
            &VerifyPolicy::default(),
        )
        .unwrap();
        status(&report, "conv", ObligationKind::Refinement)[0].clone()
    };
    assert!(proven(&prove("self > 5")));
    assert!(matches!(prove("self > -5"), Status::Disproved { .. }));
    assert!(proven(&prove("self > 5")));
}

#[test]
fn qualified_struct_literals_follow_the_nearest_module_and_its_field_rules() {
    let src = r#"
type Pos = i32 where self > 0;
type Neg = i32 where self < 0;
mod local { pub struct Point { x: Neg, } }
mod outer {
    pub mod local { pub struct Point { x: Pos, } }
    pub fn read() -> i32 { let p = local::Point { x: 3 }; return p.x; }
}
fn main() -> i32 {
    let n = local::Point { x: -4 };
    let p = outer::local::Point { x: 1 };
    return (outer::read() + n.x) + p.x;
}
"#;
    let prove = z3_available();
    let (c, report) = compile(src, prove);
    for (name, count) in [("main", 2), ("outer__read", 1)] {
        let checks = status(&report, name, ObligationKind::Refinement);
        assert_eq!(checks.len(), count);
        if prove {
            assert!(checks.into_iter().all(proven));
        }
    }
    if let Some(code) = run_c("qualified_points", &c) {
        assert_eq!(code, Some(0));
        let (bad, _) = compile(&src.replace("x: 3", "x: -3"), false);
        assert_ne!(run_c("wrong_point", &bad).unwrap(), Some(0));
    }
    assert!(
        rejected(&src.replace("outer::local::Point", "outer::missing::Point")).contains("missing")
    );
}

#[test]
fn same_named_struct_fields_use_the_declaring_modules_refinement() {
    let src = r#"
type Pos = i32 where self > 0;
type Neg = i32 where self < 0;
mod a {
    pub struct Point { x: Pos, }
    pub fn make() -> Point { return Point { x: 5 }; }
    pub fn write(p: mref(Point)) { p.x = -2; }
}
mod b {
    pub struct Point { x: Neg, }
    pub fn make() -> Point { return Point { x: -6 }; }
    pub fn write(p: mref(Point)) { deref(p).x = 3; }
}
mod plain {
    pub struct Point { x: i32, }
    pub fn make() -> Point { let p = Point { x: 0 }; p.x = 0; return p; }
}
use a::Point;
fn imported() -> Point { return Point { x: -7 }; }
fn main() -> i32 { discard(a::make()); discard(b::make()); discard(plain::make()); return 0; }
"#;
    let prove = z3_available();
    let (c, report) = compile(src, prove);
    for (name, valid) in [
        ("a__make", true),
        ("b__make", true),
        ("a__write", false),
        ("b__write", false),
        ("imported", false),
    ] {
        let checks = status(&report, name, ObligationKind::Refinement);
        assert_eq!(checks.len(), 1, "{name}");
        if prove {
            assert_eq!(proven(checks[0]), valid, "{name}: {:?}", checks[0]);
        }
    }
    assert!(status(&report, "plain__make", ObligationKind::Refinement).is_empty());
    assert_eq!(run_c("field_paths", &c), c_compiler().map(|_| Some(0)));
    for module in ["a", "b"] {
        let bad = src.replace(
            "discard(plain::make());",
            &format!("let p = {module}::make(); {module}::write(addrm(p));"),
        );
        let (c, _) = compile(&bad, false);
        if let Some(code) = run_c("wrong_field", &c) {
            assert_ne!(
                code,
                Some(0),
                "{module}::write accepted the other predicate"
            );
        }
    }
}

#[test]
fn refined_fields_of_module_structs_are_checked_through_references() {
    let src = r#"
use link::Conn;
use link::Port;

mod link {
    pub type Port = u16 where self > 0;
    pub struct Conn { port: Port, tries: i32, }
    pub fn mk(p: u16) -> Conn {
        return Conn { port: p, tries: 0 };
    }
}

fn bump(c: mref(Conn), p: u16) -> void {
    c.port = p;
    deref(c).port = p;
}

fn main() -> i32 {
    let c: Conn = link::mk(cast(u16, 5));
    bump(addrm(c), cast(u16, 9));
    let q: Port = c.port;
    if (q == cast(u16, 9)) {
        bump(addrm(c), cast(u16, 0));
    }
    return 0;
}
"#;
    let (c, report) = compile(src, false);
    assert_eq!(status(&report, "bump", ObligationKind::Refinement).len(), 2);
    assert_eq!(
        fn_body(&c, "bump").matches("refinement link::Port").count(),
        2
    );
    if let Some(code) = run_c("module_fields", &c) {
        assert_ne!(code, Some(0), "a zero port was stored through a reference");
    }
}
