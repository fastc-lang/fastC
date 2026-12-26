//! Termination (#294, RFC 0018): `@decreases` on loops and recursive
//! functions, `@terminates`, and `[verification] require_termination`.
//!
//! The generator at the end checks the verdicts against runs of the
//! reference evaluator: a measure that is proven must hold on every run
//! (bounded below where the loop goes around again, and smaller at every
//! back edge), a loop proven to terminate must end within a bound, and a
//! measure a run breaks must never be proven.

use fastc::discharge::{ContractObligation, DischargeReport, ObligationKind, Status};
use fastc::termination::FnTermination;
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// The report of a compile with static discharge on, enforcing nothing.
fn report(src: &str) -> DischargeReport {
    let cfg = fastc::discharge::DischargeConfig {
        enable: true,
        ..Default::default()
    };
    fastc::compile_with_policy(
        src,
        "t.fc",
        fastc::P10Config::standard(),
        &cfg,
        &VerifyPolicy::default(),
    )
    .unwrap_or_else(|e| panic!("compiles: {:?}\n{}", e, src))
    .2
}

/// Compile at `policy`, enforcing what a build enforces.
fn build(src: &str, policy: &VerifyPolicy) -> Result<(), String> {
    fastc::compile_verified(
        src,
        "t.fc",
        false,
        fastc::P10Config::standard(),
        &fastc::discharge::DischargeConfig::default(),
        policy,
    )
    .map(|_| ())
    .map_err(|e| {
        use miette::Diagnostic;
        let parts: Vec<&fastc::diag::CompileError> = match &e {
            fastc::diag::CompileError::Multiple { errors } => errors.iter().collect(),
            other => vec![other],
        };
        parts
            .iter()
            .map(|e| {
                format!(
                    "{} help: {}",
                    e,
                    e.help().map(|h| h.to_string()).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn verdict<'a>(r: &'a DischargeReport, f: &str) -> &'a FnTermination {
    fastc::termination::verdict(&r.terminates, f)
        .unwrap_or_else(|| panic!("no termination verdict for {}", f))
}

fn obs<'a>(r: &'a DischargeReport, f: &str) -> Vec<&'a ContractObligation> {
    r.termination.iter().filter(|o| o.function == f).collect()
}

fn proven(o: &ContractObligation) -> bool {
    matches!(o.status, Status::Proven { .. })
}

#[test]
fn decreases_and_terminates_parse_and_format() {
    let src = "@terminates\n@requires(n >= 0)\n@decreases(n, 0)\nfn f(n: i32) -> i32 {\n    if (n == 0) {\n        return 0;\n    }\n    let i: i32 = 0;\n    @invariant(i <= n)\n    @decreases(n - i)\n    while (i < n) {\n        i = i + 1;\n    }\n    return f(n - 1);\n}\n\nfn main() -> i32 {\n    return f(2);\n}\n";
    let once = fastc::format(src, "t.fc").expect("formats");
    assert!(once.contains("@terminates"), "{}", once);
    assert!(once.contains("@decreases(n, 0)"), "{}", once);
    assert!(once.contains("@decreases(n - i)"), "{}", once);
    let twice = fastc::format(&once, "t.fc").expect("formats again");
    assert_eq!(once, twice);
}

#[test]
fn decreases_must_be_an_integer_and_precede_a_loop() {
    let bad_type = "fn f(n: i32) -> i32 {\n    @decreases(n > 0)\n    while (n > 0) {\n        n = n - 1;\n    }\n    return n;\n}\nfn main() -> i32 { return f(1); }\n";
    let e = fastc::check(bad_type, "t.fc").expect_err("a bool measure is rejected");
    assert!(
        format!("{:?}", e).contains("measure is an integer"),
        "{:?}",
        e
    );
    let misplaced = "fn f(n: i32) -> i32 {\n    @decreases(n)\n    return n;\n}\nfn main() -> i32 { return f(1); }\n";
    assert!(fastc::check(misplaced, "t.fc").is_err());
    let call = "fn g(n: i32) -> i32 { return n; }\nfn f(n: i32) -> i32 {\n    @decreases(g(n))\n    while (n > 0) {\n        n = n - 1;\n    }\n    return n;\n}\nfn main() -> i32 { return f(1); }\n";
    assert!(
        fastc::check(call, "t.fc").is_err(),
        "a call in a measure is rejected"
    );
}

/// Counted loops are proven by the syntactic rule, without a solver.
#[test]
fn counted_loops_are_proven_without_a_solver() {
    let src = r#"
fn up(n: u32) -> u32 {
    let s: u32 = 0;
    let i: u32 = 0;
    while (i < n) {
        s = s ^ i;
        i = i + 1;
    }
    return s;
}

fn down(n: i32) -> i32 {
    let k: i32 = n;
    let s: i32 = 0;
    while (k > 0) {
        if (s > 100) {
            k = k - 1;
            continue;
        }
        s = s + 1;
        k = k - 1;
    }
    return s;
}

fn forloop(s: slice(u8)) -> u32 {
    let c: u32 = 0;
    for (let i: usize = 0; i < s.len; i = i + 1) {
        if (at(s, i) == cast(u8, 0)) {
            continue;
        }
        c = c + 1;
    }
    return c;
}

fn main() -> i32 {
    return (cast(i32, up(3)) + down(2)) - 2;
}
"#;
    let cfg = fastc::discharge::DischargeConfig::default();
    let r = fastc::compile_with_policy(
        src,
        "t.fc",
        fastc::P10Config::standard(),
        &cfg,
        &VerifyPolicy::default(),
    )
    .expect("compiles")
    .2;
    for f in ["up", "down", "forloop"] {
        let v = verdict(&r, f);
        assert!(v.proven, "{} not proven: {:?}", f, v.blocking);
        assert!(obs(&r, f).iter().all(|o| matches!(
            o.status,
            Status::Proven {
                tier: fastc::discharge::Tier::Syntactic
            }
        )));
    }
}

/// What the counted-loop rule must not accept (each would let a loop run
/// forever or past its bound).
#[test]
fn counted_loop_rule_refuses_what_could_run_forever() {
    let cases = [
        // `<=` on a u8 bounded by 255 never becomes false (when the step
        // wraps: `@overflow(wrap)`, RFC 0033; checked, it traps at 255).
        (
            "le_wraps",
            "@overflow(wrap)\nfn le_wraps(n: u8) -> u8 {\n    let i: u8 = 0;\n    while (i <= n) {\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
        // A `continue` skips the step.
        (
            "skips",
            "fn skips(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        if (i == 1) {\n            continue;\n        }\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
        // Two steps on one path jump past the bound and wrap.
        (
            "twice",
            "@overflow(wrap)\nfn twice(n: u8) -> u8 {\n    let i: u8 = 0;\n    while (i < n) {\n        if (i == cast(u8, 254)) {\n            i = i + 1;\n        }\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
        // The bound grows with the counter.
        (
            "grows",
            "fn grows(n: i32) -> i32 {\n    let i: i32 = 0;\n    let m: i32 = n;\n    while (i < m) {\n        m = m + 1;\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
        // The counter changes behind a pointer.
        (
            "aliased",
            "fn zero(p: mref(i32)) -> void {\n    deref(p) = 0;\n}\nfn aliased(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        zero(addrm(i));\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
        // A redeclared counter: the step moves the inner one.
        (
            "shadow",
            "fn shadow(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        if (n > 0) {\n            let i: i32 = 5;\n            discard(i);\n        }\n        i = i - 0;\n    }\n    return i;\n}\n",
        ),
        // A `match` arm (RFC 0011) resets the counter.
        (
            "match_reset",
            "enum Op { Reset, Keep, }\nfn match_reset(n: i32, op: Op) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        match op {\n            Op_Reset => {\n                i = 0;\n            }\n            Op_Keep => {\n            }\n        }\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
        // A `match` arm skips the step.
        (
            "match_skips",
            "enum Op2 { Skip, Go, }\nfn match_skips(n: i32, op: Op2) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        match op {\n            Op2_Skip => {\n                continue;\n            }\n            Op2_Go => {\n            }\n        }\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
        // A `match` binder shadows the counter: the step in its arm moves
        // the binder.
        (
            "match_shadow",
            "enum Op3 { Set(i32), Go, }\nfn match_shadow(n: i32, op: Op3) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        match op {\n            Op3_Set(i) => {\n                i = i + 1;\n                discard(i);\n            }\n            Op3_Go => {\n                i = i + 1;\n            }\n        }\n    }\n    return i;\n}\n",
        ),
        // No step at all.
        (
            "stuck",
            "fn stuck(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        discard(i);\n    }\n    return i;\n}\n",
        ),
    ];
    for (name, f) in cases {
        let src = format!("{}\nfn main() -> i32 {{\n    return 0;\n}}\n", f);
        let r = report(&src);
        let v = verdict(&r, name);
        assert!(
            !v.proven,
            "{} must not be proven to terminate:\n{}",
            name, src
        );
    }
}

#[test]
fn explicit_loop_measures_are_proven() {
    if !z3() {
        return;
    }
    let src = r#"
fn steps(n: i32) -> i32 {
    let k: i32 = n;
    let c: i32 = 0;
    @invariant(k >= 0)
    @decreases(k)
    while (k != 0) {
        if (k > 10) {
            k = k - 10;
        } else {
            k = k - 1;
        }
        c = c + 1;
    }
    return c;
}

fn halve(n: u32) -> u32 {
    let k: u32 = n;
    @decreases(k)
    while (k > 0) {
        k = k / 2;
    }
    return k;
}

fn lex(n: u8) -> u8 {
    let a: u8 = n;
    let b: u8 = 3;
    @decreases(a, b)
    while ((a > 0) || (b > 0)) {
        if (b > 0) {
            b = b - 1;
        } else {
            a = a - 1;
            b = 3;
        }
    }
    return a;
}

fn main() -> i32 {
    return steps(0) + cast(i32, halve(5)) + cast(i32, lex(2));
}
"#;
    let r = report(src);
    for f in ["steps", "halve", "lex"] {
        let v = verdict(&r, f);
        assert!(v.proven, "{}: {:?}", f, v.blocking);
        let os = obs(&r, f);
        assert!(
            os.iter()
                .any(|o| o.kind == ObligationKind::DecreasesBound && proven(o)),
            "{}: {:?}",
            f,
            os
        );
        assert!(os.iter().all(|o| proven(o)), "{}: {:?}", f, os);
    }
    // The inferred measure of `while (e > 0) { e = e / 2; }` needs Z3.
    let src = "fn bits(n: i32) -> i32 {\n    let e: i32 = n;\n    let c: i32 = 0;\n    while (e > 0) {\n        e = e / 2;\n        c = c + 1;\n    }\n    return c;\n}\nfn main() -> i32 { return bits(8) - 4; }\n";
    let r = report(src);
    assert!(
        verdict(&r, "bits").proven,
        "{:?}",
        verdict(&r, "bits").blocking
    );
}

#[test]
fn wrong_measures_are_disproved_with_inputs_that_break_them() {
    if !z3() {
        return;
    }
    let src = r#"
fn grows(n: u32) -> u32 {
    let k: u32 = n;
    @decreases(k)
    while (k > 0) {
        k = k + 1;
    }
    return k;
}

fn negative(i: i32, n: i32) -> i32 {
    let k: i32 = i;
    @decreases(n - k)
    while (k != n) {
        k = k + 1;
    }
    return k;
}

@decreases(n)
fn up(n: i32) -> i32 {
    if (n <= 0) {
        return 0;
    }
    return up(n + 1);
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    let step = obs(&r, "grows")
        .into_iter()
        .find(|o| o.kind == ObligationKind::DecreasesStep)
        .expect("a step obligation");
    let Status::Disproved { model, .. } = &step.status else {
        panic!("not disproved: {:?}", step.status);
    };
    assert!(model.contains_key("n"), "{:?}", model);
    let bound = obs(&r, "negative")
        .into_iter()
        .find(|o| o.kind == ObligationKind::DecreasesBound)
        .expect("a bound obligation");
    assert!(
        matches!(bound.status, Status::Disproved { .. }),
        "{:?}",
        bound.status
    );
    let call = obs(&r, "up")
        .into_iter()
        .find(|o| o.kind == ObligationKind::DecreasesCall)
        .expect("a call obligation");
    assert!(
        matches!(call.status, Status::Disproved { .. }),
        "{:?}",
        call.status
    );
    for f in ["grows", "negative", "up"] {
        assert!(!verdict(&r, f).proven, "{}", f);
    }
}

#[test]
fn recursive_measure_capture_respects_entry_bounds() {
    if !z3() {
        return;
    }
    let src = r#"
@requires(low <= high)
@decreases(high - low)
fn walk(low: usize, high: usize) -> usize {
    if (low >= high) {
        return low;
    }
    return walk(low + cast(usize, 1), high);
}
fn main() -> i32 { return 0; }
"#;
    for (case, expected) in [
        (src.to_owned(), true),
        (src.replace("@requires(low <= high)", ""), false),
        (src.replace("low + cast(usize, 1)", "low"), false),
    ] {
        let r = report(&case);
        let call = obs(&r, "walk")
            .into_iter()
            .find(|o| o.kind == ObligationKind::DecreasesCall)
            .expect("recursive call");
        assert_eq!(proven(call), expected, "{case}: {:?}", call.status);
    }
}

/// A correct measure the verifier can't prove without an invariant is
/// not proven, and never reported disproved: Z3's loop state is not a
/// run, and no run breaks it.
#[test]
fn a_correct_measure_without_its_invariant_is_not_disproved() {
    if !z3() {
        return;
    }
    let src = "fn f(n: i32) -> i32 {\n    let i: i32 = 0;\n    @decreases(n - i)\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\nfn main() -> i32 { return f(3) - 3; }\n";
    let r = report(src);
    for o in obs(&r, "f") {
        assert!(
            !matches!(o.status, Status::Disproved { .. }),
            "{:?}: {:?}",
            o.kind,
            o.status
        );
    }
}

#[test]
fn recursion_and_mutual_recursion_need_measures() {
    if !z3() {
        return;
    }
    let src = r#"
@decreases(n)
fn fact(n: i32) -> i32 {
    if (n <= 1) {
        return 1;
    }
    return n * fact(n - 1);
}

@requires(m >= 0)
@requires(n >= 0)
@ensures(result >= 1)
@decreases(m, n)
fn ack(m: i32, n: i32) -> i32 {
    if (m == 0) {
        return n + 1;
    }
    if (n == 0) {
        return ack(m - 1, 1);
    }
    return ack(m - 1, ack(m, n - 1));
}

@requires(n >= 0)
@decreases(n)
fn even(n: i32) -> bool {
    if (n == 0) {
        return true;
    }
    return odd(n - 1);
}

@requires(n >= 0)
@decreases(n)
fn odd(n: i32) -> bool {
    if (n == 0) {
        return false;
    }
    return even(n - 1);
}

fn no_measure(n: i32) -> i32 {
    if (n <= 0) {
        return 0;
    }
    return no_measure(n - 1);
}

fn caller(n: i32) -> i32 {
    return no_measure(n);
}

fn main() -> i32 {
    return fact(3) - 6;
}
"#;
    let r = report(src);
    for f in ["fact", "ack", "even", "odd"] {
        let v = verdict(&r, f);
        assert!(v.proven, "{}: {:?}", f, v.blocking);
        assert!(v.recursive, "{}", f);
    }
    assert!(!verdict(&r, "no_measure").proven);
    let c = verdict(&r, "caller");
    assert!(!c.proven);
    assert_eq!(c.blocking[0].kind, "callee");
}

#[test]
fn terminates_is_a_claim_checked_at_every_level() {
    if !z3() {
        return;
    }
    let ok = "@terminates\n@decreases(n)\nfn f(n: i32) -> i32 {\n    if (n <= 0) {\n        return 0;\n    }\n    return f(n - 1);\n}\nfn main() -> i32 { return f(2); }\n";
    build(ok, &VerifyPolicy::at(VerifyLevel::V1)).expect("a proven claim builds");
    let bad = "fn spin(x: i32) -> i32 {\n    while (x != 0) {\n        x = x - 2;\n    }\n    return x;\n}\n@terminates\nfn f(x: i32) -> i32 {\n    return spin(x);\n}\nfn main() -> i32 { return f(2); }\n";
    for level in [VerifyLevel::V1, VerifyLevel::V2] {
        let e = build(bad, &VerifyPolicy::at(level)).expect_err("an unproven claim fails");
        assert!(e.contains("is @terminates"), "{}", e);
        assert!(e.contains("`spin`"), "{}", e);
    }
    // A C function is assumed to return, and the assumption is listed.
    let ffi = "extern \"C\" {\n    unsafe fn abs(x: i32) -> i32;\n}\n@terminates\nfn f(x: i32) -> i32 {\n    unsafe {\n        return abs(x);\n    }\n}\nfn main() -> i32 { return f(0); }\n";
    let r = report(ffi);
    let v = verdict(&r, "f");
    assert!(v.proven, "{:?}", v.blocking);
    assert!(v.assumes.iter().any(|a| a == "ffi: abs"), "{:?}", v.assumes);
    let ledger = fastc::assumptions::ledger(&r, VerifyLevel::V2, &VerifyPolicy::default());
    assert!(
        ledger
            .iter()
            .any(|a| a.kind == fastc::assumptions::Kind::Termination && a.subject == "ffi: abs"),
        "{:?}",
        ledger
    );
}

#[test]
fn require_termination_makes_v3_require_it() {
    if !z3() {
        return;
    }
    let src = "fn spin(x: i32) -> i32 {\n    while (x != 0) {\n        x = x - 2;\n    }\n    return x;\n}\nfn main() -> i32 { return spin(2); }\n";
    let v3 = VerifyPolicy::at(VerifyLevel::V3);
    // Without the setting V3 does not ask (the loop has no obligation
    // of its own: no @decreases).
    let plain = build(src, &v3);
    assert!(
        plain
            .as_ref()
            .err()
            .is_none_or(|e| !e.contains("termination")),
        "{:?}",
        plain
    );
    let strict = VerifyPolicy {
        require_termination: true,
        ..v3
    };
    let e = build(src, &strict).expect_err("require_termination fails the build");
    assert!(e.contains("require_termination"), "{}", e);
    let fine = "fn up(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\nfn main() -> i32 {\n    discard(up(2));\n    return 0;\n}\n";
    build(fine, &strict).expect("a proven program passes");
}

#[test]
fn an_explicit_measure_must_be_proven_at_v3() {
    if !z3() {
        return;
    }
    // The loop terminates (counted), but its written measure is wrong.
    let src = "fn f(n: i32) -> i32 {\n    let i: i32 = 0;\n    @decreases(i)\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\nfn main() -> i32 { return f(2) - 2; }\n";
    let r = report(src);
    assert!(verdict(&r, "f").proven);
    let e = build(src, &VerifyPolicy::at(VerifyLevel::V3)).expect_err("V3 needs the measure");
    assert!(e.contains("decreases_step"), "{}", e);
    build(src, &VerifyPolicy::at(VerifyLevel::V2)).expect("V2 reports it only");
}

#[test]
fn indirect_calls_and_ledger() {
    let src = "fn twice(x: i32) -> i32 {\n    return x * 2;\n}\nfn apply(f: fn(i32) -> i32, x: i32) -> i32 {\n    return f(x);\n}\nfn loops(x: i32) -> i32 {\n    while (x != 0) {\n        x = x - 1;\n    }\n    return x;\n}\nfn main() -> i32 { return apply(twice, 0) + loops(0); }\n";
    let r = report(src);
    let a = verdict(&r, "apply");
    assert!(!a.proven);
    assert_eq!(a.blocking[0].kind, "indirect_call");
    let ledger = fastc::assumptions::ledger(&r, VerifyLevel::V2, &VerifyPolicy::default());
    for f in ["apply", "loops"] {
        assert!(
            ledger
                .iter()
                .any(|x| x.kind == fastc::assumptions::Kind::Termination
                    && x.function.as_deref() == Some(f)
                    && x.subject == "assumed"),
            "{}: {:?}",
            f,
            ledger
        );
    }
    // Proven functions are not listed.
    assert!(
        !ledger.iter().any(|x| x.function.as_deref() == Some("twice")
            && x.kind == fastc::assumptions::Kind::Termination)
    );
}

#[test]
fn prove_json_reports_termination() {
    let src = "fn up(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\nfn main() -> i32 { return up(2) - 2; }\n";
    let r = report(src);
    let json: serde_json::Value = serde_json::from_str(&r.to_json()).expect("json");
    let t = &json["termination"];
    assert_eq!(t["functions_with_loops_or_recursion"]["proven"], 1);
    assert_eq!(t["verdicts"][0]["function"], "up");
    assert_eq!(t["verdicts"][0]["status"], "proven");
    assert!(t["library_functions_with_loops_or_recursion"]["total"].as_u64() > Some(0));
    let text = fastc::prove::render_text(&r);
    assert!(text.contains("Termination: 1/1"), "{}", text);
}

/// The prelude: how many of its functions with loops or recursion are
/// proven by the rules or trusted. A floor, so a change that loses
/// proofs is noticed.
#[test]
fn prelude_termination_is_measured() {
    let src = "fn up(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\nfn main() -> i32 { return up(2) - 2; }\n";
    let r = report(src);
    let (proven, trusted, total) = fastc::termination::library_counts(&r.terminates);
    eprintln!(
        "prelude functions with loops or recursion: {} proven, {} trusted, {} total",
        proven, trusted, total
    );
    assert!(proven >= 40, "{} proven of {}", proven, total);
    assert!(trusted <= 15, "{} trusted", trusted);
}

// --- Generator -------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[(self.next() % xs.len() as u64) as usize]
    }
}

/// One generated loop function, `f(n, a)`.
fn generate(r: &mut Rng) -> (String, &'static str) {
    let ty = *r.pick(&["i32", "u32", "i8", "u8"]);
    let init = *r.pick(&["0", "a", "n"]);
    let cond = *r.pick(&["i < n", "i <= n", "i > n", "i >= n", "i != n", "n > i"]);
    let step = *r.pick(&[
        "i = i + 1;",
        "i = i - 1;",
        "i = i + 2;",
        "i = i / 2;",
        "",
        "if (s == cast(T, 0)) { i = i + 1; }",
        "if (i == a) { continue; }\n        i = i + 1;",
    ]);
    let measure = *r.pick(&["", "", "n - i", "i - n", "i", "n", "n - i + cast(T, 1)"]);
    let dec = if measure.is_empty() {
        String::new()
    } else {
        format!("    @decreases({})\n", measure)
    };
    let body = format!(
        "fn f(n: T, a: T) -> T {{\n    let i: T = {init};\n    let s: T = cast(T, 0);\n{dec}    while ({cond}) {{\n        s = s ^ cast(T, 1);\n        {step}\n    }}\n    return s;\n}}\n\nfn main() -> i32 {{\n    return 0;\n}}\n"
    );
    (
        body.replace("cast(T,", &format!("cast({},", ty))
            .replace(": T", &format!(": {}", ty))
            .replace("-> T", &format!("-> {}", ty)),
        ty,
    )
}

fn inputs(ty: &str) -> Vec<i128> {
    match ty {
        "u8" => vec![0, 1, 2, 3, 5, 10, 254, 255],
        "i8" => vec![-128, -10, -1, 0, 1, 2, 3, 10, 127],
        "u32" => vec![0, 1, 2, 3, 5, 10],
        _ => vec![-10, -2, -1, 0, 1, 2, 3, 10],
    }
}

#[test]
fn generated_loops_agree_with_runs() {
    if !z3() {
        return;
    }
    let cases: u64 = std::env::var("TERMINATION_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(48);
    let mut failures = Vec::new();
    let (mut proven_n, mut disproved_n, mut broken_n) = (0, 0, 0);
    for seed in 1..=cases {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (src, ty) = generate(&mut r);
        let Ok(rep) = fastc::compile_with_policy(
            &src,
            "t.fc",
            fastc::P10Config::standard(),
            &fastc::discharge::DischargeConfig {
                enable: true,
                ..Default::default()
            },
            &VerifyPolicy::default(),
        ) else {
            continue;
        };
        let rep = rep.2;
        let v = verdict(&rep, "f");
        let fns = fastc::vir_program(&src, "t.fc", VerifyLevel::V2).expect("vir");
        let Some(func) = fns.iter().find(|x| x.name == "f") else {
            continue;
        };
        let Ok(body) = &func.body else { continue };
        let Some(lp) = body.iter().find_map(|s| match s {
            fastc::vir::Stmt::Loop(l) => Some(l),
            _ => None,
        }) else {
            continue;
        };
        let explicit = lp.decreases.as_ref().is_some_and(|m| m.is_explicit());
        let tobs = obs(&rep, "f");
        let bound_proven = tobs
            .iter()
            .any(|o| o.kind == ObligationKind::DecreasesBound && proven(o));
        let step_proven = tobs.iter().any(|o| {
            o.kind == ObligationKind::DecreasesStep
                && proven(o)
                && o.detail.as_deref() != Some("counted loop")
        });
        let tvals = inputs(ty);
        let mut broke = false;
        for &n in &tvals {
            for &a in &tvals {
                let args = [
                    fastc::vir::eval::Value::Int(n),
                    fastc::vir::eval::Value::Int(a),
                ];
                // The measure on real runs.
                if lp.decreases.is_some() {
                    for bound in [true, false] {
                        let mut ev = fastc::vir::eval::Evaluator::new(&fns).with_fuel(20_000);
                        ev.watch(fastc::vir::eval::Watch {
                            span: lp.span.clone(),
                            bound,
                        });
                        let out = ev.run("f", &args);
                        if let fastc::vir::eval::Outcome::Contract(w) = &out
                            && w.starts_with(fastc::vir::eval::MEASURE_FAILED)
                            && !ev.unsure()
                        {
                            broke = true;
                            let proven_part = if bound {
                                bound_proven && explicit
                            } else {
                                step_proven
                            };
                            if proven_part {
                                failures.push(format!(
                                    "seed {}: proven {} broken by n={} a={} ({})\n{}",
                                    seed,
                                    if bound { "bound" } else { "decrease" },
                                    n,
                                    a,
                                    w,
                                    src
                                ));
                            }
                        }
                    }
                }
                // A loop proven to terminate ends within a bound (the
                // inputs are small, so its measure is).
                if v.proven {
                    let mut ev = fastc::vir::eval::Evaluator::new(&fns).with_fuel(2_000_000);
                    let out = ev.run("f", &args);
                    if matches!(&out, fastc::vir::eval::Outcome::Unknown(w) if w.contains("fuel"))
                        && !(explicit && ty.starts_with('u'))
                    {
                        failures.push(format!(
                            "seed {}: proven to terminate, but ran out of fuel on n={} a={}\n{}",
                            seed, n, a, src
                        ));
                    }
                }
            }
        }
        if broke {
            broken_n += 1;
            if v.proven
                && explicit
                && !tobs
                    .iter()
                    .any(|o| o.detail.as_deref() == Some("counted loop"))
            {
                failures.push(format!(
                    "seed {}: a broken measure, yet proven\n{}",
                    seed, src
                ));
            }
        }
        proven_n += usize::from(v.proven);
        disproved_n += tobs
            .iter()
            .filter(|o| matches!(o.status, Status::Disproved { .. }))
            .count();
    }
    eprintln!(
        "{} programs: {} proven to terminate, {} with a measure a run breaks, {} obligations disproved",
        cases, proven_n, broken_n, disproved_n
    );
    assert!(failures.is_empty(), "{}", failures.join("\n---\n"));
    assert!(
        proven_n > 0 && disproved_n > 0,
        "the generator exercises both sides"
    );
}
