//! One verdict per rule of the verifier that a planted fault (#186) showed
//! no other test pinned down. Each case names the fault in `src/fault.rs`
//! it kills: with that fault planted, the verdict here changes.
//!
//! Most cases are false claims that must not be proven, chosen so that the
//! interval tier can't decide them and the SMT tier must; the rest are the
//! check removals they stand for. Needs Z3 (skips without it).

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, ObligationKind, Status, Tier};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn compile(src: &str) -> (String, fastc::discharge::DischargeReport) {
    let src = format!("{}\nfn main() -> i32 {{\n    return 0;\n}}\n", src);
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (c, _, report) = fastc::compile_with_policy(
        &src,
        "sem.fc",
        P10Config::relaxed(),
        &cfg,
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    (c, report)
}

/// The statuses of `function`'s obligations of `kind`.
fn statuses(src: &str, function: &str, kind: ObligationKind) -> Vec<Status> {
    let (_, r) = compile(src);
    let found: Vec<Status> = r
        .obligations
        .iter()
        .filter(|o| o.kind == kind && fastc::verify::owner(o) == function)
        .map(|o| o.status.clone())
        .collect();
    assert!(
        !found.is_empty(),
        "no {:?} obligation for {}:\n{}",
        kind,
        function,
        src
    );
    found
}

fn proven(s: &Status) -> bool {
    matches!(s, Status::Proven { .. })
}

/// `(fault, source, function, kind)`: a false claim the verifier must not
/// prove.
const FALSE_CLAIMS: &[(&str, &str, &str, ObligationKind)] = &[
    (
        // A narrowing cast to a signed type in a clause is defined only
        // when the value fits: 256 is not an `i8`, so the claim is not
        // proven by its wrapped value 0.
        "bv-narrowing-cast-defined",
        "@ensures(cast(i8, result) == 0)\nfn f(x: u16) -> u16 {\n    return 256;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // `>>` of a negative signed value is arithmetic: it stays negative.
        "bv-shr-logical",
        "@requires(x < 0)\n@ensures(result > 0)\nfn f(x: i32) -> i32 {\n    return x >> 1;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // Ghost code may be erased: its overflow is not something that
        // "didn't happen".
        "vc-ghost-traps-assumed",
        "fn f(x: i32) -> i32 {\n    ghost let g: i32 = x * x;\n    @assert(x < 46341);\n    return 0;\n}\n",
        "f",
        ObligationKind::Assert,
    ),
    (
        // The loop changes `i`: after it, `i` is not its entry value.
        "vc-loop-no-havoc",
        "@requires((n >= 0) && (n <= 100))\n@ensures(result == 0)\nfn f(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // `break` leads to the code after the loop, which must meet the
        // goal too.
        "vc-break-true",
        "@ensures(result == 100)\nfn f(x: i32) -> i32 {\n    let i: i32 = 0;\n    while (true) {\n        if (i >= 5) {\n            break;\n        }\n        i = i + 1;\n    }\n    return i;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // Falling off the end of a void function is an exit like any
        // other: the clause must hold there.
        "vc-void-falloff-true",
        "@ensures(x > 0)\nfn f(x: i32) -> void {\n    let y: i32 = x;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // A `for` step changes its counter like the body would.
        "lower-step-not-havocked",
        "@ensures(result == 0)\nfn f(n: i32) -> i32 {\n    let c: i32 = 0;\n    for (let i: i32 = 0; i < 10; i = i + 1) {\n        c = i;\n    }\n    return c;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // The body isn't modelled (`unsafe`) and changes `x`: the entry
        // `@requires` says nothing about `x` at the `return`.
        "lower-params-stable",
        "@requires(x > 0)\n@ensures(x > 0)\nfn f(x: i32) -> i32 {\n    unsafe {\n        x = 0 - x;\n    }\n    return 0;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // `x >= 0` is not true of a signed parameter.
        "syn-signed-nonneg",
        "@ensures(x >= 0)\nfn f(x: i32) -> i32 {\n    return 0;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // `result < result` is never true.
        "syn-strict-tautology",
        "@ensures(result < result)\nfn f(x: i32) -> i32 {\n    return x;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // A known `i < s.len` is gone once `i` changes.
        "iv-lt-fact-kept",
        "fn f(s: slice(u8), i: usize) -> u8 {\n    let j: usize = i;\n    if (j < s.len) {\n        j = j + cast(usize, 1);\n        @assert(j < s.len);\n    }\n    return cast(u8, 0);\n}\n",
        "f",
        ObligationKind::Assert,
    ),
    (
        // `x % b` reaches `b - 1`.
        "iv-rem-bound",
        "@requires((x >= 0) && (x <= 100))\n@requires((b > 0) && (b <= 10))\n@ensures(result <= 8)\nfn f(x: i32, b: i32) -> i32 {\n    return x % b;\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
    (
        // With 32-bit `usize` (wasm32), a wrapping `n + 1` wraps to 0.
        "iv-usize-64-only",
        "@overflow(wrap)\n@requires(n <= cast(usize, 4294967295))\n@ensures(result >= cast(usize, 1))\nfn f(n: usize) -> usize {\n    return n + cast(usize, 1);\n}\n",
        "f",
        ObligationKind::Ensures,
    ),
];

/// An index equal to the length is out of bounds (fault `iv-bounds-le`):
/// its check is not proven, so it stays.
#[test]
fn an_index_at_the_length_keeps_its_bounds_check() {
    let src = "@requires(i <= cast(usize, 4))\nfn f(a: arr(i32, 4), i: usize) -> i32 {\n    return at(a, i);\n}\n";
    let (_, r) = compile(src);
    let checks: Vec<_> = r
        .checks
        .iter()
        .filter(|o| o.function == "f" && o.kind == ObligationKind::Bounds)
        .collect();
    assert_eq!(checks.len(), 1, "{:?}", r.checks);
    assert!(!proven(&checks[0].status), "{:?}", checks[0].status);
}

#[test]
fn false_claims_are_not_proven() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let mut wrong = Vec::new();
    for (fault, src, f, kind) in FALSE_CLAIMS {
        for s in statuses(src, f, *kind) {
            if proven(&s) {
                wrong.push(format!(
                    "{} (fault {}): {:?} proven\n{}",
                    f, fault, kind, src
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// The true counterparts, so a fault that only loses proofs is seen too.
#[test]
fn true_claims_are_proven() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let cases: &[(&str, &str, ObligationKind)] = &[
        (
            "@requires(x < 0)\n@ensures(result < 0)\nfn f(x: i32) -> i32 {\n    return x >> 1;\n}\n",
            "f",
            ObligationKind::Ensures,
        ),
        (
            "@requires((n >= 0) && (n <= 100))\n@ensures(result == n)\nfn f(n: i32) -> i32 {\n    let i: i32 = 0;\n    @invariant((i >= 0) && (i <= n))\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\n",
            "f",
            ObligationKind::Ensures,
        ),
        (
            "@ensures(result == 5)\nfn f(x: i32) -> i32 {\n    let i: i32 = 0;\n    @invariant((i >= 0) && (i <= 5))\n    while (true) {\n        if (i >= 5) {\n            break;\n        }\n        i = i + 1;\n    }\n    return i;\n}\n",
            "f",
            ObligationKind::Ensures,
        ),
    ];
    for (src, f, kind) in cases {
        for s in statuses(src, f, *kind) {
            assert!(proven(&s), "{} {:?}: {:?}\n{}", f, kind, s, src);
        }
    }
}

/// A refinement that allows zero (`self >= 0`) does not remove a division's
/// zero check (fault `refine-nonneg-is-nonzero`); one that rules it out
/// (`self > 0`) does.
#[test]
fn only_a_nonzero_refinement_removes_the_zero_check() {
    let src = |pred: &str| {
        format!(
            "type D = i32 where {};\nfn f(x: i32, d: D) -> i32 {{\n    return x / d;\n}}\n",
            pred
        )
    };
    let (c, _) = compile(&src("self >= 0"));
    let f = &c[c.find("int32_t f(").expect("f")..];
    let f = &f[..f.find("\n}").unwrap()];
    assert!(f.contains("== 0)"), "the zero check must stay:\n{}", f);
    let (c, _) = compile(&src("self > 0"));
    let f = &c[c.find("int32_t f(").expect("f")..];
    let f = &f[..f.find("\n}").unwrap()];
    assert!(!f.contains("d == 0"), "no zero check expected:\n{}", f);
}

/// The SMT tier's verdict when Z3 runs out of its resource limit is
/// `unknown`, never `proven` (fault `smt-unknown-is-unsat`).
#[test]
fn a_spent_resource_limit_is_not_a_proof() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = "@requires(x < 100)\n@ensures(result > x)\nfn f(x: i32) -> i32 {\n    return x + 1;\n}\n\nfn main() -> i32 {\n    return 0;\n}\n";
    let cfg = DischargeConfig {
        enable: true,
        smt_rlimit: 1,
        smt_rlimit_max: None,
        ..DischargeConfig::default()
    };
    let (_, _, r) = fastc::compile_with_policy(
        src,
        "sem.fc",
        P10Config::relaxed(),
        &cfg,
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap();
    for o in r
        .obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::Ensures)
    {
        assert!(
            !matches!(o.status, Status::Proven { tier: Tier::Smt }),
            "{:?}",
            o.status
        );
    }
}
