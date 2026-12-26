//! Regression tests for the soundness bugs the differential harness
//! (`soundness_differential.rs`, #93) found, minimised.
//!
//! Each compiles a program at V1 (every check kept) and V2 (proven checks
//! removed) and checks the verdict, and where it matters that both builds
//! behave the same.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, DischargeReport, ObligationKind, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn compile(src: &str, level: VerifyLevel) -> (String, DischargeReport) {
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (c, _, report) = fastc::compile_with_policy(
        src,
        "regression.fc",
        P10Config::relaxed(),
        &cfg,
        &VerifyPolicy::at(level),
    )
    .expect("compiles");
    (c, report)
}

fn status(report: &DischargeReport, kind: ObligationKind) -> Status {
    report
        .obligations
        .iter()
        .find(|o| o.kind == kind)
        .map(|o| o.status.clone())
        .expect("an obligation of that kind")
}

fn runtime_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("runtime")
}

/// Build `c` and run it: its stderr, or `None` without a C compiler.
fn run_c(c: &str, dir: &Path, name: &str) -> Option<(bool, String)> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let src = dir.join(format!("{}.c", name));
    let bin = dir.join(name);
    std::fs::write(&src, c).unwrap();
    let built = Command::new(&cc)
        .args(["-std=c11", "-w", "-I"])
        .arg(runtime_dir())
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .output()
        .ok()?;
    if !built.status.success() {
        return None;
    }
    let out = Command::new(&bin).output().unwrap();
    Some((
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

#[test]
fn a_later_write_cannot_hide_an_overflow_in_the_original_operands() {
    let src = r#"
@ensures(result == 1)
@ensures(deref(x) == 0)
fn clear(x: mref(i32)) -> i32 {
    deref(x) = 0;
    return 1;
}
fn main() -> i32 {
    let x: i32 = 2147483647;
    let sum = x + clear(addrm(x));
    discard(sum);
    return 0;
}
"#;
    let dir = tempfile::tempdir().unwrap();
    for (name, level) in [("v1", VerifyLevel::V1), ("v2", VerifyLevel::V2)] {
        let (c, report) = compile(src, level);
        if level == VerifyLevel::V2 {
            assert!(
                report.checks.iter().any(|check| check.function == "main"
                    && !matches!(check.status, Status::Proven { .. }))
            );
        }
        if let Some((ok, _)) = run_c(&c, dir.path(), name) {
            assert!(!ok, "{name} should trap at INT_MAX + 1");
        }
    }
}

/// The syntactic tier folded literal arithmetic with unbounded integers,
/// so a clause whose `i32` arithmetic overflows (and so traps) was
/// "proven", and V2 removed the check together with its trap.
#[test]
fn overflowing_literal_arithmetic_is_not_proven() {
    let src = r#"
@requires(x > 0)
fn g(x: i32) -> i32 {
    return x;
}

fn f(x: i32) -> i32 {
    @assert((5 * 2147483646) > (-11));
    return g(x);
}

fn main() -> i32 {
    return f(0);
}
"#;
    let (_, report) = compile(src, VerifyLevel::V2);
    assert!(
        !matches!(
            status(&report, ObligationKind::Assert),
            Status::Proven { .. }
        ),
        "{}",
        report.to_json()
    );
    // Both builds trap at the assert, before `g`'s precondition fails.
    let dir = tempfile::tempdir().unwrap();
    for (name, level) in [("v1", VerifyLevel::V1), ("v2", VerifyLevel::V2)] {
        let (c, _) = compile(src, level);
        let Some((ok, stderr)) = run_c(&c, dir.path(), name) else {
            eprintln!("skipping the run: no C compiler");
            return;
        };
        assert!(!ok);
        assert!(
            stderr.contains("runtime safety check failed"),
            "{}: {}",
            name,
            stderr
        );
    }
}

/// The right side of `||` is evaluated only when the left side is false,
/// and so are its checks; a goal used to have to meet them anyway, so
/// `y == 0` was reported as a counterexample that runs cleanly.
#[test]
fn short_circuit_guards_are_not_counterexamples() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@requires(x >= 0)
fn f(x: i32, y: i32) -> i32 {
    @assert((y == 0) || ((x / y) <= x));
    return x;
}

fn main() -> i32 {
    return f(3, 0);
}
"#;
    let (_, report) = compile(src, VerifyLevel::V2);
    assert!(
        matches!(
            status(&report, ObligationKind::Assert),
            Status::Proven { .. }
        ),
        "{}",
        report.to_json()
    );
}

/// A call's result is left unconstrained, so a model that picks it is
/// not something the program does: it must be inconclusive, not a
/// counterexample (`fastc prove` exits 1 on a counterexample). (The loop
/// keeps `g` from being transparent, #285, whose result would be known.)
#[test]
fn models_through_call_results_are_inconclusive() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
fn g(x: i32) -> i32 {
    while (false) {
    }
    return x;
}

@requires((x >= 0) && (x < 100))
fn f(x: i32) -> i32 {
    let r: i32 = g(x);
    @assert(r <= x);
    return r;
}

fn main() -> i32 {
    return f(1);
}
"#;
    let (_, report) = compile(src, VerifyLevel::V2);
    match status(&report, ObligationKind::Assert) {
        Status::Runtime { reason } => assert!(reason.contains("a call's result"), "{}", reason),
        other => panic!("expected an inconclusive runtime check, got {:?}", other),
    }
}

/// An `@assert` over `u16 * u16`, which overflowed C `int` (undefined,
/// #148), used to leave the body unmodelled. Narrow arithmetic is now
/// computed at its width, never undefined (#149): the assert is modelled,
/// and the interval tier proves both functions.
#[test]
fn narrow_products_in_asserts_are_modelled() {
    let src = r#"
@requires(x >= 1)
@ensures(result != 0)
fn f(x: u16) -> u16 {
    @assert((x * x) >= cast(u16, 0));
    return x;
}

@requires(x >= 1)
@ensures(result != 0)
fn g(x: u8) -> u8 {
    @assert((x * x) >= cast(u8, 0));
    return x;
}

fn main() -> i32 {
    return 0;
}
"#;
    let (_, report) = compile(src, VerifyLevel::V2);
    let ensures = |f: &str| {
        report
            .obligations
            .iter()
            .find(|o| o.function == f && o.kind == ObligationKind::Ensures)
            .map(|o| o.status.clone())
            .unwrap()
    };
    assert!(
        matches!(ensures("f"), Status::Proven { .. }),
        "{:?}",
        ensures("f")
    );
    assert!(
        matches!(ensures("g"), Status::Proven { .. }),
        "{:?}",
        ensures("g")
    );
}

/// Program 114 of 150 at the CI seed (`0x005eed93`), minimised:
/// `vec::get` of an empty local vector. Since 1.6 the vector's length is
/// tracked, so the body is modelled, and the VIR reference evaluator
/// returned normally where the C at V1 stops at `vec::get`'s
/// `@requires(i < (deref(v)).len)`. The evaluator now checks a prelude
/// function's `@requires` on entry, as the C does. The verifier was right
/// all along: the call site is not proven, and both builds keep the check.
#[test]
fn the_evaluator_checks_vec_get_like_the_c() {
    let src = r#"
fn f(x: u64) -> u64 {
    let w: Vec[u16] = vec::new(cast(u16, 0));
    let t: u16 = vec::get(addr(w), cast(usize, 0));
    vec::release(addrm(w));
    return x;
}

fn main() -> i32 {
    let r: u64 = f(cast(u64, 2));
    return 0;
}
"#;
    use fastc::vir::eval::{Evaluator, Outcome, Value};
    let fns = fastc::vir_program(src, "regression.fc", VerifyLevel::V1).expect("lowers");
    let got = Evaluator::new(&fns).run("f", &[Value::Int(2)]);
    assert!(
        matches!(&got, Outcome::Contract(w) if w.starts_with("vec__get")),
        "{:?}",
        got
    );
    if !z3_available() {
        eprintln!("skipping the verdicts and the runs: z3 is not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for (name, level) in [("v1", VerifyLevel::V1), ("v2", VerifyLevel::V2)] {
        let (c, report) = compile(src, level);
        let call = report
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::CallSite)
            .expect("the call site of vec::get");
        assert!(
            !matches!(call.status, Status::Proven { .. }),
            "{:?}",
            call.status
        );
        let Some((ok, stderr)) = run_c(&c, dir.path(), name) else {
            eprintln!("skipping the run: no C compiler");
            return;
        };
        assert!(!ok, "{}: the C ran past vec::get of an empty vector", name);
        assert!(stderr.contains("contract violated"), "{}: {}", name, stderr);
    }
}
