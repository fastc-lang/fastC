//! Integration tests for the stage 2.1 SMT contract discharge pipeline.
//!
//! Covers the end-to-end path: parse source → discharge pass →
//! generated C contains (or omits) `fc_contract_fail` guards for each
//! obligation according to its discharge status.
//!
//! Tier-2 SMT tests shell out to `z3` and skip gracefully when it
//! isn't on PATH — same pattern as the cosign integration in
//! supply_chain.rs.

use fastc::{
    P10Config, compile_with_p10_and_discharge,
    discharge::{DischargeConfig, ObligationKind, Status, Tier},
};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn run(src: &str, cfg: DischargeConfig) -> (String, fastc::discharge::DischargeReport) {
    let (c, _h, report) =
        compile_with_p10_and_discharge(src, "test.fc", false, P10Config::standard(), &cfg)
            .expect("compile");
    (c, report)
}

#[test]
fn tier1_proves_literal_true_requires_and_elides_trap() {
    let src = r#"
        @requires(true)
        fn f() -> i32 { return 7; }
    "#;
    let (c, report) = run(src, DischargeConfig::default());
    assert_eq!(report.proven_count(), 1);
    assert_eq!(report.runtime_count(), 0);
    let f_body = extract_fn(&c, "f");
    assert!(
        !f_body.contains("fc_contract_fail"),
        "tier-1 proven obligation should elide its runtime check; got body:\n{}",
        f_body
    );
    assert!(matches!(
        report.obligations[0].status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn unproven_requires_keeps_runtime_trap() {
    let src = r#"
        @requires(x > 0)
        fn pos_only(x: i32) -> i32 { return x; }
    "#;
    let (c, report) = run(src, DischargeConfig::default());
    assert_eq!(report.runtime_count(), 1);
    let body = extract_fn(&c, "pos_only");
    assert!(
        body.contains("fc_contract_fail"),
        "unproven obligation must keep its runtime trap:\n{}",
        body
    );
}

#[test]
fn ensures_tautology_is_discharged_and_trap_elided() {
    let src = r#"
        @ensures(result == result)
        fn id(x: i32) -> i32 { return x; }
    "#;
    let (c, report) = run(src, DischargeConfig::default());
    // The body capture variable should still be there (it's how
    // ensures are wired even when the runtime trap is gone) but no
    // contract check should remain.
    assert_eq!(report.proven_count(), 1);
    let body = extract_fn(&c, "id");
    assert!(
        !body.contains("fc_contract_fail"),
        "proven ensures should elide trap:\n{}",
        body
    );
}

#[test]
fn without_smt_tier_one_still_proves_trivial_clauses() {
    let src = r#"
        @requires(true)
        fn f() -> i32 { return 0; }
    "#;
    // `enable=false` only turns off SMT; the syntactic tier still
    // proves `@requires(true)`.
    let (_c, report) = run(
        src,
        DischargeConfig {
            enable: false,
            syntactic: true,
            smt_budget_ms: 500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    assert!(matches!(
        report.obligations[0].status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn no_prove_forces_runtime_even_for_trivial_clauses() {
    let src = r#"
        @requires(true)
        fn f() -> i32 { return 0; }
    "#;
    // `--no-prove` (syntactic=false) skips both tiers, so even a
    // tautology keeps its trap.
    let (c, report) = run(
        src,
        DischargeConfig {
            enable: false,
            syntactic: false,
            smt_budget_ms: 500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    assert!(matches!(
        report.obligations[0].status,
        Status::Runtime { .. }
    ));
    assert!(extract_fn(&c, "f").contains("fc_contract_fail"));
}

#[test]
fn discharge_json_matches_report_counts() {
    let src = r#"
        @requires(true)
        @requires(x > 0)
        fn mix(x: i32) -> i32 { return x; }
    "#;
    let (_c, report) = run(src, DischargeConfig::default());
    let json = report.to_json();
    assert!(json.contains("\"proven\": 1"));
    assert!(json.contains("\"runtime\": 1"));
    assert!(json.contains("\"function\": \"mix\""));
    assert!(json.contains("\"tier\": \"syntactic\""));
}

#[test]
fn report_is_proven_query_works() {
    let src = r#"
        @requires(true)
        @ensures(result == result)
        fn f(x: i32) -> i32 { return x; }
    "#;
    let (_c, report) = run(src, DischargeConfig::default());
    assert!(report.is_proven("f", ObligationKind::Requires, 0));
    assert!(report.is_proven("f", ObligationKind::Ensures, 0));
}

#[test]
fn smt_proves_integer_trichotomy() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
        @requires((a > 0) || ((a == 0) || (a < 0)))
        fn trichotomy(a: i32) -> i32 { return a; }
    "#;
    let (c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            syntactic: true,
            smt_budget_ms: 1500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    assert!(
        matches!(
            report.obligations[0].status,
            Status::Proven { tier: Tier::Smt }
        ),
        "expected SMT-proven, got {:?}",
        report.obligations[0].status
    );
    let body = extract_fn(&c, "trichotomy");
    assert!(
        !body.contains("fc_contract_fail"),
        "SMT-proven obligation should elide trap:\n{}",
        body
    );
}

#[test]
fn smt_proves_de_morgan() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
        @requires((!(a > b)) == (a <= b))
        fn dm(a: i32, b: i32) -> i32 { return (a + b); }
    "#;
    let (_c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            syntactic: true,
            smt_budget_ms: 1500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    assert!(matches!(
        report.obligations[0].status,
        Status::Proven { tier: Tier::Smt }
    ));
}

#[test]
fn body_aware_smt_proves_ensures_via_requires_and_return_expr() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // The headline H1 case: a precondition (x > 0) combined with a
    // straight-line return `(x + 1)` lets Z3 prove `result > 1`.
    let src = r#"
        @requires(x > 0)
        @ensures(result > 1)
        fn add_one_pos(x: i32) -> i32 {
            return (x + 1);
        }
    "#;
    let (c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            syntactic: true,
            smt_budget_ms: 1500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    let ensures = report
        .obligations
        .iter()
        .find(|o| matches!(o.kind, ObligationKind::Ensures))
        .expect("found ensures");
    assert!(
        // The interval tier (#21) now proves this before Z3 is asked.
        matches!(
            ensures.status,
            Status::Proven {
                tier: Tier::Smt | Tier::Interval
            }
        ),
        "expected body-aware SMT proof, got {:?}",
        ensures.status
    );
    // The lowered C should not carry an `@ensures` trap for the
    // proven obligation. (The `@requires` trap remains.)
    let body = extract_fn(&c, "add_one_pos");
    let checks = body.matches("fc_contract_fail(").count();
    // One contract check remains: the @requires guard. The @ensures
    // check is gone. (The overflow check on `x + 1` is a separate
    // `fc_trap()`.)
    assert!(
        checks == 1,
        "expected 1 contract check (requires), got {} in:\n{}",
        checks,
        body
    );
}

#[test]
fn body_aware_smt_keeps_trap_when_ensures_too_strong() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // The @ensures here is genuinely false for x=0; Z3 should find
    // a counterexample even with body-aware encoding.
    let src = r#"
        @requires(x >= 0)
        @ensures(result >= 10)
        fn unprovable(x: i32) -> i32 { return x; }
    "#;
    let (_c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            syntactic: true,
            smt_budget_ms: 1500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    let ensures = report
        .obligations
        .iter()
        .find(|o| matches!(o.kind, ObligationKind::Ensures))
        .expect("found ensures");
    // Disproved, with a model that really violates the clause:
    // 0 <= x < 10 and result == x.
    let Status::Disproved { model, .. } = &ensures.status else {
        panic!("expected Disproved, got {:?}", ensures.status);
    };
    let x: i64 = model["x"].parse().unwrap();
    assert!(
        (0..10).contains(&x),
        "model x={} must satisfy requires and break ensures",
        x
    );
    assert_eq!(model["result"], model["x"]);
}

#[test]
fn callsite_literal_arg_proves_callee_requires() {
    // I1: divisor_safe(5) substitutes x=5 into @requires(x > 0),
    // tier-1 constant-folds 5 > 0 to true, proven.
    let src = r#"
        @requires(x > 0)
        fn divisor_safe(x: i32) -> i32 { return x; }

        fn caller() -> i32 { return divisor_safe(5); }
    "#;
    let (_c, report) = run(src, DischargeConfig::default());
    let cs = report
        .obligations
        .iter()
        .find(|o| matches!(o.kind, ObligationKind::CallSite))
        .expect("found call-site obligation");
    assert!(matches!(
        cs.status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn callsite_caller_pre_propagates_via_smt() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // I1 + tier-2: caller @requires(y > 0), divisor_safe(y) — Z3
    // proves the callee's @requires(x > 0) under that assumption.
    let src = r#"
        @requires(x > 0)
        fn divisor_safe(x: i32) -> i32 { return x; }

        @requires(y > 0)
        fn caller(y: i32) -> i32 { return divisor_safe(y); }
    "#;
    let (_c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            syntactic: true,
            smt_budget_ms: 1500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    let cs = report
        .obligations
        .iter()
        .find(|o| matches!(o.kind, ObligationKind::CallSite))
        .expect("found call-site obligation");
    assert!(
        // The interval tier (#21) now proves this before Z3 is asked.
        matches!(
            cs.status,
            Status::Proven {
                tier: Tier::Smt | Tier::Interval
            }
        ),
        "expected SMT-proven, got {:?}",
        cs.status
    );
}

#[test]
fn callsite_discharge_works_through_method_calls() {
    // K1: `@requires` on impl methods now parses. Mono rewrites
    // `c.add(5)` to `Counter_add(&c, 5)` before discharge runs, so
    // the call-site discharger sees a free-function call against
    // the lifted method and substitutes args into the callee's
    // precondition exactly like a direct call.
    let src = r#"
        struct Counter { n: i32 }

        impl Counter {
            @requires(amount > 0)
            fn add(self: ref(Self), amount: i32) -> i32 {
                return ((deref(self)).n + amount);
            }
        }

        fn caller() -> i32 {
            let c: Counter = Counter { n: 10 };
            return c.add(5);
        }
    "#;
    let (_c, report) = run(src, DischargeConfig::default());
    let cs = report
        .obligations
        .iter()
        .find(|o| matches!(o.kind, ObligationKind::CallSite))
        .expect("expected a CallSite obligation for the method call");
    assert!(
        matches!(
            cs.status,
            Status::Proven {
                tier: Tier::Syntactic
            }
        ),
        "expected method-call discharge to prove `amount > 0` via literal substitution, got {:?}",
        cs.status
    );
    assert!(
        cs.function.ends_with("->Counter_add"),
        "obligation should target Counter_add (the lifted method), got {}",
        cs.function
    );
}

#[test]
fn callsite_discharge_works_through_fn_pointer_binding() {
    // N1: `let f: fn(i32) -> i32 = safe;` binds f to safe at the
    // local level; the call-site discharger resolves `f(5)` to a
    // `safe(5)` call and substitutes args into the callee's
    // precondition just like a direct call would.
    let src = r#"
        @requires(x > 0)
        fn safe(x: i32) -> i32 { return x; }

        fn caller() -> i32 {
            let f: fn(i32) -> i32 = safe;
            return f(5);
        }
    "#;
    let (_c, report) = run(src, DischargeConfig::default());
    let cs = report
        .obligations
        .iter()
        .find(|o| matches!(o.kind, ObligationKind::CallSite))
        .expect("expected a CallSite obligation through the fn-ptr binding");
    assert!(
        matches!(
            cs.status,
            Status::Proven {
                tier: Tier::Syntactic
            }
        ),
        "expected fn-ptr discharge to prove `x > 0` via literal substitution, got {:?}",
        cs.status
    );
    assert!(
        cs.function.ends_with("->safe"),
        "obligation should target `safe` (resolved through fn-ptr binding), got {}",
        cs.function
    );
}

#[test]
fn callsite_bad_literal_falls_to_runtime() {
    // I1: divisor_safe(0) substitutes x=0 into @requires(x > 0),
    // constant folds to false → can't prove → Runtime.
    let src = r#"
        @requires(x > 0)
        fn divisor_safe(x: i32) -> i32 { return x; }

        fn caller() -> i32 { return divisor_safe(0); }
    "#;
    let (_c, report) = run(src, DischargeConfig::default());
    let cs = report
        .obligations
        .iter()
        .find(|o| matches!(o.kind, ObligationKind::CallSite))
        .expect("found call-site obligation");
    assert!(
        matches!(cs.status, Status::Runtime { .. }),
        "expected Runtime, got {:?}",
        cs.status
    );
}

#[test]
fn smt_finds_counterexample_for_unprovable_clause() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // `x > 0` standalone has counterexample x=0. v1 SMT doesn't yet
    // consider call-site context, so this lands on Runtime — the
    // safe default. Verify the report classifies it correctly.
    let src = r#"
        @requires(x > 0)
        fn f(x: i32) -> i32 { return x; }
    "#;
    let (_c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            syntactic: true,
            smt_budget_ms: 1500,
            smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            ..Default::default()
        },
    );
    assert!(matches!(
        report.obligations[0].status,
        Status::Runtime { .. }
    ));
}

/// Pull a function body out of generated C by name. Used to assert
/// on whether a contract check is present. Returns the line containing the
/// signature plus the next ~12 lines (enough for any small fn).
fn extract_fn(c: &str, name: &str) -> String {
    let needle = format!(" {}(", name);
    let mut lines: Vec<&str> = Vec::new();
    let mut capturing = false;
    let mut depth = 0;
    for line in c.lines() {
        if !capturing {
            if line.contains(&needle) && line.trim_end().ends_with('{') {
                capturing = true;
                lines.push(line);
                depth = 1;
                continue;
            }
        } else {
            lines.push(line);
            for c in line.chars() {
                if c == '{' {
                    depth += 1;
                } else if c == '}' {
                    depth -= 1;
                }
            }
            if depth == 0 {
                break;
            }
        }
    }
    lines.join("\n")
}

// ---- Soundness: wrapping unsigned arithmetic (`@overflow(wrap)`, RFC
// ---- 0033) wraps, so Int proofs about it must not elide runtime checks.

#[test]
fn unsigned_wrapping_ensures_is_not_proven() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // Over unbounded Int, y > 0 implies x + y > x. With wrapping u32
    // addition, add(UINT32_MAX, 1) == 0. Eliding the check would let the
    // program return a result that violates its "proven" contract.
    let src = r#"
        @overflow(wrap)
        @requires(y > 0)
        @ensures(result > x)
        fn add(x: u32, y: u32) -> u32 { return x + y; }
    "#;
    let (c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
    );
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    assert!(
        !matches!(ens.status, Status::Proven { .. }),
        "unsigned wrap makes this ensures false at runtime; got {:?}",
        ens.status
    );
    assert!(extract_fn(&c, "add").contains("fc_contract_fail"));
}

/// RFC 0033: an unsigned `+` is checked. The same `@ensures` is proven
/// (a run that returns didn't overflow), and the overflow check is an
/// obligation of its own, kept in the C until a bound proves it.
#[test]
fn unsigned_overflow_is_a_checked_obligation() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let cfg = || DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let src = r#"
        @verify(V2)
        @requires(y > 0)
        @ensures(result > x)
        fn add(x: u32, y: u32) -> u32 { return x + y; }
    "#;
    let (c, report) = run(src, cfg());
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    assert!(
        matches!(ens.status, Status::Proven { .. }),
        "{:?}",
        ens.status
    );
    let check = report
        .obligations
        .iter()
        .chain(report.checks.iter())
        .find(|o| o.kind == ObligationKind::Overflow)
        .expect("an overflow obligation for the unsigned `+`");
    assert!(
        !matches!(check.status, Status::Proven { .. }),
        "{:?}",
        check.status
    );
    assert!(
        extract_fn(&c, "add").contains("__builtin_add_overflow"),
        "{}",
        c
    );
    // Bounded operands: proven, and the check is gone.
    let src = r#"
        @verify(V2)
        @requires((x <= 100) && (y <= 100))
        fn add(x: u32, y: u32) -> u32 { return x + y; }
    "#;
    let (c, report) = run(src, cfg());
    let check = report
        .obligations
        .iter()
        .chain(report.checks.iter())
        .find(|o| o.kind == ObligationKind::Overflow)
        .expect("an overflow obligation for the unsigned `+`");
    assert!(
        matches!(check.status, Status::Proven { .. }),
        "{:?}",
        check.status
    );
    assert!(
        !extract_fn(&c, "add").contains("__builtin_add_overflow"),
        "{}",
        c
    );
}

#[test]
fn unsigned_arith_in_requires_is_not_proven_valid() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // x + 1 > x is valid over Int but false for x == UINT32_MAX.
    let src = r#"
        @requires((x + 1) > x)
        fn f(x: u32) -> u32 { return x; }
    "#;
    let (_c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
    );
    assert!(!matches!(
        report.obligations[0].status,
        Status::Proven { .. }
    ));
}

#[test]
fn signed_arith_ensures_is_still_proven() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // Signed overflow traps before `return`, so every run that reaches
    // the postcondition has Int semantics and the proof is sound.
    let src = r#"
        @requires(y > 0)
        @ensures(result > x)
        fn add(x: i32, y: i32) -> i32 { return x + y; }
    "#;
    let (c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
    );
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    assert!(matches!(ens.status, Status::Proven { tier: Tier::Smt }));
    let body = extract_fn(&c, "add");
    assert!(
        body.contains("__builtin_add_overflow"),
        "the overflow trap is what makes this proof sound:\n{}",
        body
    );
}

// ---- Obligations as an API: stable IDs, goals, counterexamples ----

fn ids(src: &str) -> Vec<(String, String)> {
    let (_c, report) = run(src, DischargeConfig::default());
    report
        .obligations
        .iter()
        .filter(|o| o.kind != ObligationKind::CallSite)
        .map(|o| (o.id.clone(), fastc::fmt::expr_to_source(&o.expr)))
        .collect()
}

#[test]
fn obligation_ids_are_stable_across_unrelated_edits_and_reordering() {
    let before = ids(r#"
        @requires(a > 0)
        @requires(b > a)
        fn f(a: i32, b: i32) -> i32 { return b; }
    "#);
    // Reordered clauses, plus an unrelated function above.
    let after = ids(r#"
        fn helper() -> i32 { return 1; }

        @requires(b > a)
        @requires(a > 0)
        fn f(a: i32, b: i32) -> i32 { return b; }
    "#);
    let mut b = before.clone();
    let mut a = after.clone();
    b.sort();
    a.sort();
    assert_eq!(a, b, "IDs depend only on fn, clause kind and clause text");
    assert!(
        before
            .iter()
            .all(|(id, _)| id.starts_with("PO-") && id.len() == 13)
    );

    // Changing the clause text changes the ID.
    let edited = ids(r#"
        @requires(a > 1)
        @requires(b > a)
        fn f(a: i32, b: i32) -> i32 { return b; }
    "#);
    assert_ne!(edited[0].0, before[0].0);
    assert_eq!(edited[1].0, before[1].0);
}

/// Discharge runs on the AST the resolver qualified (#114, #118): a
/// clause's text, and so its ID, names each module item by its path,
/// however the source spelled it, and calls reached through `use` or
/// a bare in-module name get their call-site obligations.
#[test]
fn obligations_name_module_items_by_their_resolved_path() {
    let src = |max: &str| {
        format!(
            r#"
            mod bank {{
                pub const MAX: i32 = 100;
                @requires(x < {max})
                pub fn clamp(x: i32) -> i32 {{ return x; }}
                pub fn top(y: i32) -> i32 {{ return clamp(y); }}
            }}
            use bank::clamp;
            fn f(v: i32) -> i32 {{ return clamp(v); }}
            fn main() -> i32 {{ return f(1) + bank::top(2); }}
        "#
        )
    };
    let (_c, bare) = run(&src("MAX"), DischargeConfig::default());
    let (_c, qualified) = run(&src("bank::MAX"), DischargeConfig::default());
    let view = |r: &fastc::discharge::DischargeReport| {
        let mut v: Vec<_> = r
            .obligations
            .iter()
            .map(|o| {
                (
                    o.function.clone(),
                    o.id.clone(),
                    fastc::fmt::expr_to_source(&o.expr),
                )
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(view(&bare), view(&qualified), "same item, same obligations");
    let v = view(&bare);
    assert!(
        v.iter()
            .any(|(f, _, e)| f == "bank__clamp" && e == "x < bank::MAX"),
        "{v:?}"
    );
    for caller in ["bank::top::call0->bank::clamp", "f::call0->bank::clamp"] {
        assert!(
            v.iter().any(|(f, _, _)| f == caller),
            "missing call-site obligation {caller}: {v:?}"
        );
    }
}

const TRANSFER: &str = r#"
    @requires(balance >= 0)
    @requires(amount >= 0)
    @ensures(result >= 0)
    fn transfer(balance: i64, amount: i64) -> i64 { return balance - amount; }
"#;

#[test]
fn disproved_ensures_reports_a_counterexample_in_json() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let (c, report) = run(
        TRANSFER,
        DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
    );
    let v: serde_json::Value = serde_json::from_str(&report.to_json()).expect("valid JSON");
    assert_eq!(v["disproved"], 1);
    // Preconditions are not findings: they stay plain runtime checks.
    assert_eq!(v["runtime"], 2);
    let ens = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["clause"] == "ensures")
        .unwrap();
    assert_eq!(ens["status"], "disproved");
    assert_eq!(ens["goal"], "result >= 0");
    let cx = &ens["counterexample"];
    let (bal, amt, res) = (
        cx["balance"].as_i64().unwrap(),
        cx["amount"].as_i64().unwrap(),
        cx["result"].as_i64().unwrap(),
    );
    assert!(bal >= 0 && amt >= 0, "model satisfies the preconditions");
    assert_eq!(res, bal - amt);
    assert!(res < 0, "model violates the postcondition");
    // The runtime check stays in.
    assert!(extract_fn(&c, "transfer").contains("fc_contract_fail"));
}

#[test]
fn cached_counterexample_survives_a_cache_hit() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir_guard = tempfile::Builder::new()
        .prefix("fastc_cx_cache_")
        .tempdir()
        .unwrap();
    let dir = dir_guard.path().to_path_buf();
    let cfg = || DischargeConfig {
        enable: true,
        cache_root: Some(dir.clone()),
        ..DischargeConfig::default()
    };
    let model_of = |r: &fastc::discharge::DischargeReport| {
        r.obligations
            .iter()
            .find_map(|o| match &o.status {
                Status::Disproved { model, .. } => Some(model.clone()),
                _ => None,
            })
            .expect("a disproved obligation")
    };
    let (_c, cold) = run(TRANSFER, cfg());
    let (_c, warm) = run(TRANSFER, cfg());
    assert_eq!(model_of(&cold), model_of(&warm));
}

#[test]
fn suggestion_is_the_verified_weakest_precondition_and_closes_the_loop() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let cfg = || DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (_c, report) = run(TRANSFER, cfg());
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    let sugg = fastc::fmt::expr_to_source(ens.suggestion.as_ref().expect("a suggestion"));
    assert_eq!(sugg, "amount <= balance");

    // Apply it, as an agent would, and the postcondition is proven.
    let repaired = TRANSFER.replace(
        "@ensures(result >= 0)",
        &format!("@requires({})\n    @ensures(result >= 0)", sugg),
    );
    let (c, report) = run(&repaired, cfg());
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    assert!(
        matches!(ens.status, Status::Proven { tier: Tier::Smt }),
        "{:?}",
        ens.status
    );
    let _ = c;
}

fn smt_cfg() -> DischargeConfig {
    DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    }
}

#[test]
fn suggestions_cover_modelled_bodies_but_not_loops() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // A `let` no longer stops VIR: the weakest precondition goes through it.
    let src = r#"
        @ensures(result > 100)
        fn f(x: i32) -> i32 {
            let y: i32 = x;
            return y;
        }
    "#;
    let (_c, report) = run(src, smt_cfg());
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    let sugg = ens.suggestion.as_ref().expect("a suggestion");
    assert_eq!(fastc::fmt::expr_to_source(sugg), "x > 100");

    // A loop is not modelled (invariants are #23): no suggestion.
    let src = r#"
        @ensures(result > 100)
        fn g(x: i32) -> i32 {
            let i: i32 = 0;
            while (i < x) {
                i = (i + 1);
            }
            return i;
        }
    "#;
    let (_c, report) = run(src, smt_cfg());
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    assert!(ens.suggestion.is_none());
    assert!(
        matches!(ens.status, Status::Runtime { .. }),
        "{:?}",
        ens.status
    );
}

#[test]
fn replay_loop_postconditions_only_on_admissible_inputs() {
    if !z3_available() {
        return;
    }
    let src = r#"
        @requires(x >= 3)
        @ensures(result > x)
        fn count(x: i32) -> i32 {
            let i: i32 = 0;
            while (i < x) { i = i + 1; }
            return i;
        }
    "#;
    let dir = tempfile::tempdir().unwrap();
    for _ in 0..2 {
        let (c, report) = run(
            src,
            DischargeConfig {
                cache_root: Some(dir.path().to_owned()),
                ..smt_cfg()
            },
        );
        let ob = report
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::Ensures)
            .unwrap();
        assert!(
            matches!(&ob.status, Status::Runtime { reason } if reason.contains("reproduced this @ensures failure with x=3")),
            "{:?}",
            ob.status
        );
        assert!(!ob.runtime_model.is_empty());
        assert!(extract_fn(&c, "count").contains("fc_contract_fail"));
    }
    for safe in [
        src.replace("result > x", "result == x"),
        src.replace("result > x", "result >= 3"),
    ] {
        let status = ensures_status(&safe);
        assert!(!matches!(status, Status::Runtime { reason } if reason.contains("reproduced")));
    }
}

#[test]
fn replay_handles_boolean_flags_mixed_triples_and_empty_inputs() {
    if !z3_available() {
        return;
    }
    for (params, requires, input) in [
        ("", "", "no arguments"),
        ("flag: bool", "@requires(flag)", "flag=true"),
        (
            "flag: bool, n: u8",
            "@requires(!flag) @requires(n == 3)",
            "flag=false, n=3",
        ),
        (
            "n: u8, flag: bool, offset: i32",
            "@requires(n == 3) @requires(flag) @requires(offset < 0)",
            "n=3, flag=true, offset=-1",
        ),
    ] {
        let src = format!(
            "{requires} @ensures(result < 3) fn count({params}) -> i32 {{
            let i: i32 = 0;
            while i < 3 {{ i += 1; }}
            return i;
        }}"
        );
        let status = ensures_status(&src);
        assert!(
            matches!(&status, Status::Runtime { reason } if reason.contains(&format!("reproduced this @ensures failure with {input};"))),
            "{status:?}"
        );
        let valid = ensures_status(&src.replace("result < 3", "result <= 3"));
        assert!(!matches!(valid, Status::Runtime { reason } if reason.contains("reproduced")));
    }
}

#[test]
fn replay_loop_preserves_parameter_order_and_both_ranges() {
    if !z3_available() {
        return;
    }
    let src = r#"
        @requires(n >= 3)
        @requires(offset < 0)
        @ensures(result > offset)
        fn count(n: u8, offset: i32) -> i32 {
            let i: u8 = 0;
            let sum: i32 = offset;
            while (i < n) {
                if i == 3 { sum = 0; }
                i += 1;
            }
            return sum;
        }
    "#;
    let status = ensures_status(src);
    assert!(
        matches!(&status, Status::Runtime { reason } if reason.contains("n=3, offset=-1")),
        "{status:?}"
    );
    let valid = ensures_status(&src.replace("result > offset", "result >= offset"));
    assert!(!matches!(valid, Status::Runtime { reason } if reason.contains("reproduced")));
}

#[test]
fn replay_does_not_attribute_an_earlier_failure_to_a_later_clause() {
    if !z3_available() {
        return;
    }
    let (_, report) = run(
        r#"
        @requires(n >= 1)
        @ensures(result < n)
        @ensures(result == n)
        fn count(n: i32) -> i32 {
            let i: i32 = 0;
            while (i < n) { i = i + 1; }
            return i;
        }
        "#,
        smt_cfg(),
    );
    let mut clauses = report
        .obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::Ensures);
    let first = &clauses.next().unwrap().status;
    let second = &clauses.next().unwrap().status;
    assert!(
        matches!(first, Status::Runtime { reason } if reason.contains("reproduced")),
        "{first:?}"
    );
    assert!(
        matches!(second, Status::Runtime { reason } if reason.contains("loop state")),
        "{second:?}"
    );
}

#[test]
fn replay_byte_ranges_preserves_order_and_checks_both_limits() {
    if !z3_available() {
        return;
    }
    let src = r#"
        @requires(s.len == 3)
        @requires(start == 1)
        @requires(end == 3)
        @requires(at(s, start) == 56)
        @ensures(result == 0)
        fn scan(s: slice(u8), start: usize, end: usize) -> i32 {
            let found: i32 = 0;
            for (let i: usize = start; i < end; i += 1) {
                if at(s, i) == 56 { found = 1; }
            }
            return found;
        }
    "#;
    for (signature, expected) in [
        (
            "s: slice(u8), start: usize, end: usize",
            "s=[48, 56, 48], start=1, end=3",
        ),
        (
            "start: usize, s: slice(u8), end: usize",
            "start=1, s=[48, 56, 48], end=3",
        ),
        (
            "start: usize, end: usize, s: slice(u8)",
            "start=1, end=3, s=[48, 56, 48]",
        ),
    ] {
        let input = src.replace("s: slice(u8), start: usize, end: usize", signature);
        let status = ensures_status(&input);
        assert!(
            matches!(&status, Status::Runtime { reason } if reason.contains(expected)),
            "{status:?}"
        );
    }
    let safe = ensures_status(&src.replace("result == 0", "result == 1"));
    assert!(!matches!(safe, Status::Runtime { reason } if reason.contains("reproduced")));
}

#[test]
fn replay_indexed_bytes_in_either_parameter_order() {
    if !z3_available() {
        return;
    }
    let src = r#"
        @requires(s.len == 3)
        @requires(k == 2)
        @requires(at(s, k) == 56)
        @ensures(result == 0)
        fn scan(s: slice(u8), k: usize) -> i32 {
            let found: i32 = 0;
            for (let i: usize = 0; i < s.len; i += 1) {
                if (i == k) && (at(s, i) == 56) { found = 1; }
            }
            return found;
        }
    "#;
    for (signature, expected) in [
        ("s: slice(u8), k: usize", "s=[48, 48, 56], k=2"),
        ("k: usize, s: slice(u8)", "k=2, s=[48, 48, 56]"),
    ] {
        let input = src.replace("s: slice(u8), k: usize", signature);
        let status = ensures_status(&input);
        assert!(
            matches!(&status, Status::Runtime { reason } if reason.contains(expected)),
            "{status:?}"
        );
        let safe = ensures_status(&input.replace("result == 0", "result == 1"));
        assert!(!matches!(safe, Status::Runtime { reason } if reason.contains("reproduced")));
    }
}

#[test]
fn replay_loop_uses_concrete_byte_slice_contents() {
    if !z3_available() {
        return;
    }
    let status = ensures_status(
        r#"
        @requires(s.len == 2)
        @ensures(result == 0)
        fn scan(s: slice(u8)) -> i32 {
            let found: i32 = 0;
            for (let i: usize = 0; i < s.len; i += 1) {
                if at(s, i) == 56 { found = 1; }
            }
            return found;
        }
    "#,
    );
    assert!(
        matches!(&status, Status::Runtime { reason } if reason.contains("s=[56, 48]")),
        "{status:?}"
    );
}

// ---- Bit-precise encoding (#13) ----

fn ensures_status(src: &str) -> Status {
    let (_c, report) = run(
        src,
        DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
    );
    report
        .obligations
        .into_iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .expect("an ensures obligation")
        .status
}

#[test]
fn literal_membership_in_contracts_and_predicates() {
    let src = "pred ws(b: u8) = b in {0x09, 10, 32};\n\
        @ensures(x in 0..=3 ==> result in {0, 1, 2, 3})\n\
        @ensures(x in 0..4 ==> result in 0..4)\n\
        @ensures(x in {4} ==> result == 4)\nfn id(x: i32) -> i32 { return x; }";
    for format in [fastc::fmt::format, fastc::fmt::format_compact] {
        let printed = format(src, "set.fc").unwrap();
        assert!(
            printed.contains("in {0x09, 10, 32}")
                && printed.contains("in 0..=3")
                && printed.contains("in 0..4")
                && printed.contains("in {4}"),
            "{printed}"
        );
        assert_eq!(format(&printed, "set.fc").unwrap(), printed);
    }
    for bad in [
        "x in {}",
        "x in {1,}",
        "x in {y}",
        "x in 1..",
        "x in 1..2..3",
        "x in 1.. =2",
        "f() in {1}",
        "x in {1} && true",
    ] {
        assert!(
            fastc::parse(&format!("@requires({bad}) fn f() {{}}"), "bad.fc").is_err(),
            "{bad}"
        );
    }
    assert!(fastc::parse("fn f() { return x in {1}; }", "bad.fc").is_err());
    for n in [32, 33] {
        let items = vec!["0"; n].join(", ");
        let input = format!("@requires(x in {{{items}}}) fn f(x: i32) {{}}");
        assert_eq!(fastc::parse(&input, "limit.fc").is_ok(), n == 32);
    }
    if z3_available() {
        let ws = "pred space(b: u8) = b in {0x09, 0x0A, 0x0C, 0x0D, 0x20};\n\
            @ensures(result == space(b)) fn classify(b: u8) -> bool {\n\
                return (((b >= 9) && (b <= 13)) && (b != 11)) || (b == 32);\n}";
        assert!(matches!(ensures_status(ws), Status::Proven { .. }));
        assert!(matches!(
            ensures_status(&ws.replace(" && (b != 11)", "")),
            Status::Disproved { .. }
        ));
        let id =
            "@ensures(x in 0..=3 ==> result in {0, 1, 2, 3}) fn id(x: i32) -> i32 { return x; }";
        assert!(matches!(ensures_status(id), Status::Proven { .. }));
        let exclusive = "@ensures(result in 0..4) fn f() -> i32 { return 3; }";
        assert!(matches!(ensures_status(exclusive), Status::Proven { .. }));
        for range in ["0..3", "3..3", "4..2"] {
            assert!(matches!(
                ensures_status(&exclusive.replace("0..4", range)),
                Status::Disproved { .. }
            ));
        }
        assert!(matches!(
            ensures_status(&id.replace(", 3}", "}")),
            Status::Disproved { .. }
        ));
    }
}

#[test]
fn predicate_implication_preserves_chains_and_stays_local() {
    let src = "pred guard(a: bool, b: bool) = a && b && a ==> (b ==> a);\n\
               @ensures(guard(x, result)) fn id(x: bool) -> bool { return x; }";
    for format in [fastc::fmt::format, fastc::fmt::format_compact] {
        let printed = format(src, "pred.fc").unwrap();
        assert!(printed.contains(" ==> "), "{printed}");
        assert_eq!(format(&printed, "pred.fc").unwrap(), printed);
    }
    for extra in [
        "fn bad() { return true ==> true; }",
        "@requires(a && b && c) fn bad() {}",
    ] {
        assert!(fastc::parse(&format!("{src}\n{extra}"), "pred.fc").is_err());
    }
    if z3_available() {
        let guard = "pred guard(a: bool, b: bool) = a ==> b;\n\
                     @ensures(guard(x, result)) fn id(x: bool) -> bool { return x; }";
        assert!(matches!(ensures_status(guard), Status::Proven { .. }));
        assert!(matches!(
            ensures_status(&guard.replace("return x", "return false")),
            Status::Disproved { .. }
        ));
    }
}

#[test]
fn implication_is_contract_only_and_right_associative() {
    let src = "@ensures(x > 0 ==> result == x)\nfn id(x: i32) -> i32 { return x; }";
    let explicit = src.replace("x > 0 ==> result == x", "!(x > 0) || (result == x)");
    assert_eq!(
        fastc::compile(src, "id.fc").unwrap(),
        fastc::compile(&explicit, "id.fc").unwrap()
    );
    for invalid in [
        "fn f() { return true ==> true; }",
        "@requires(a == > b) fn f() {}",
        "@requires(a && b && c ==> d) fn f() {}",
    ] {
        assert!(fastc::parse(invalid, "bad.fc").is_err());
    }
    let chain = "@ensures(false ==> true ==> false) fn f() {}";
    for text in [src, chain, "@requires((a ==> b) ==> c) fn f() {}"] {
        let printed = fastc::fmt::format(text, "test.fc").unwrap();
        assert!(printed.contains(" ==> "), "{printed}");
        assert_eq!(fastc::fmt::format(&printed, "test.fc").unwrap(), printed);
    }
    if z3_available() {
        for text in [src, chain] {
            assert!(matches!(ensures_status(text), Status::Proven { .. }));
        }
        assert!(matches!(
            ensures_status(&src.replace("result == x", "result < x")),
            Status::Disproved { .. }
        ));
    }
}

#[test]
fn bv_unsigned_wrap_is_disproved_with_a_real_counterexample() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // Under wrapping u32 arithmetic, x + y >= x fails when the sum wraps.
    let st = ensures_status(
        "@overflow(wrap)\n@ensures(result >= x)\nfn add(x: u32, y: u32) -> u32 { return x + y; }",
    );
    let Status::Disproved { model, .. } = st else {
        panic!("expected Disproved, got {:?}", st);
    };
    let (x, y, r): (u64, u64, u64) = (
        model["x"].parse().unwrap(),
        model["y"].parse().unwrap(),
        model["result"].parse().unwrap(),
    );
    assert_eq!(r, (x + y) % (1u64 << 32), "result is the wrapped sum");
    assert!(r < x, "and it really is smaller than x");
}

#[test]
fn bv_proves_unsigned_facts_the_int_model_had_to_refuse() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // No wrap is possible when y <= x, so x - y <= x holds. The 1.0
    // stop-gap refused all unsigned arithmetic; bitvectors prove it.
    let st = ensures_status(
        "@requires(y <= x)\n@ensures(result <= x)\nfn sub(x: u32, y: u32) -> u32 { return x - y; }",
    );
    assert!(matches!(st, Status::Proven { tier: Tier::Smt }), "{:?}", st);
}

#[test]
fn bv_goal_arithmetic_must_not_overflow_to_elide_its_check() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // Over Int, result + 1 > result is valid. In fastC the check itself
    // traps when result == INT32_MAX, so eliding it would change
    // behaviour: it must not be "proven".
    let st = ensures_status("@ensures((result + 1) > result)\nfn id(x: i32) -> i32 { return x; }");
    let Status::Disproved { model, .. } = st else {
        panic!("expected Disproved, got {:?}", st);
    };
    assert_eq!(model["result"], i32::MAX.to_string());
}

#[test]
fn bv_uses_trap_semantics_for_narrow_signed_types() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // i8: if x + x returned at all it did not overflow (it would trap),
    // so x > 0 implies result > 0.
    let st = ensures_status(
        "@requires(x > 0)\n@ensures(result > 0)\nfn dbl(x: i8) -> i8 { return x + x; }",
    );
    // Interval or SMT: both use the same trap semantics.
    assert!(
        matches!(
            st,
            Status::Proven {
                tier: Tier::Smt | Tier::Interval
            }
        ),
        "{:?}",
        st
    );
}

#[test]
fn bv_usize_proofs_hold_on_every_target() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // usize is 32-bit on wasm32 and 64-bit elsewhere (#94): a proof must
    // hold at both widths.
    let proven = |st: &Status| matches!(st, Status::Proven { .. });
    let st = ensures_status(
        "@requires(n > 0)\n@ensures(result > 0)\nfn f(n: usize) -> usize { return n; }",
    );
    assert!(proven(&st), "{:?}", st);
    // `n + 1` wraps (`@overflow(wrap)`) at the maximum of either width.
    let st = ensures_status(
        "@overflow(wrap)\n@ensures(result > n)\nfn f(n: usize) -> usize { return n + cast(usize, 1); }",
    );
    assert!(!proven(&st), "{:?}", st);
    // Below 2^32 - 1 it fits on every target...
    let st = ensures_status(
        "@overflow(wrap)\n@requires(n < 4294967295)\n@ensures(result > n)\nfn f(n: usize) -> usize { return n + cast(usize, 1); }",
    );
    assert!(proven(&st), "{:?}", st);
    // ...but at 2^32 - 1 it wraps to 0 on a 32-bit target, and the
    // counterexample says it needs one.
    let st = ensures_status(
        "@overflow(wrap)\n@requires(n <= 4294967295)\n@ensures(result > n)\nfn f(n: usize) -> usize { return n + cast(usize, 1); }",
    );
    let Status::Disproved { model, .. } = &st else {
        panic!("{:?}", st);
    };
    assert_eq!(model.get("usize_bits").map(String::as_str), Some("32"));
    assert_eq!(model.get("n").map(String::as_str), Some("4294967295"));
    // A u64 above 2^32 - 1 loses its value in a 32-bit usize.
    let st = ensures_status(
        "@ensures(cast(u64, result) == x)\nfn f(x: u64) -> usize { return cast(usize, x); }",
    );
    assert!(!proven(&st), "{:?}", st);
    let st = ensures_status(
        "@requires(x < 1000)\n@ensures(cast(u64, result) == x)\nfn f(x: u64) -> usize { return cast(usize, x); }",
    );
    assert!(proven(&st), "{:?}", st);
}

#[test]
fn unmodelled_body_is_inconclusive_not_disproved_even_from_cache() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // A loop without invariants havocs `i`, so any model Z3 finds is a
    // state the (absent) invariants allow, not necessarily one `count`
    // reaches. (The interval tier doesn't prove it either: it is not
    // relational.) Must stay a runtime check, not a spurious
    // "disproved", on a fresh solve and on a cache hit.
    let src = r#"
        @requires(x >= 0)
        @ensures(result == x)
        fn count(x: i32) -> i32 {
            let i: i32 = 0;
            while (i < x) {
                i = (i + 1);
            }
            return i;
        }
    "#;
    let dir_guard = tempfile::Builder::new()
        .prefix("fastc_inconclusive_")
        .tempdir()
        .unwrap();
    let dir = dir_guard.path().to_path_buf();
    for _ in 0..2 {
        let (_c, report) = run(
            src,
            DischargeConfig {
                enable: true,
                cache_root: Some(dir.clone()),
                ..DischargeConfig::default()
            },
        );
        let ens = report
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::Ensures)
            .unwrap();
        assert!(
            matches!(ens.status, Status::Runtime { .. }),
            "{:?}",
            ens.status
        );
    }
}

fn call_sites(
    report: &fastc::discharge::DischargeReport,
) -> Vec<&fastc::discharge::ContractObligation> {
    report
        .obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::CallSite)
        .collect()
}

/// #107: two calls with the same substituted goal get distinct IDs; the
/// first keeps the ID it had before, and an unrelated edit keeps both.
#[test]
fn identical_call_sites_get_distinct_stable_ids() {
    let src = r#"
@requires(x > 0)
fn f(x: i32) -> i32 { return x; }

fn main() -> i32 {
    let x: i32 = 1;
    discard(f(x));
    discard(f(x));
    return 0;
}
"#;
    let (_, report) = run(src, DischargeConfig::default());
    let sites = call_sites(&report);
    assert_eq!(sites.len(), 2);
    assert_ne!(sites[0].id, sites[1].id, "IDs must be unique (#107)");
    assert!(fastc::discharge::ids_unique(&report.obligations));
    // The first occurrence keeps the plain ID.
    let plain =
        fastc::discharge::obligation_id("main->f", ObligationKind::CallSite, &sites[0].expr);
    assert_eq!(sites[0].id, plain);

    // An unrelated edit (a new statement before the calls) keeps both IDs.
    let edited = src.replace(
        "let x: i32 = 1;",
        "let x: i32 = 1;\n    let unrelated: i32 = 7;\n    discard(unrelated);",
    );
    let (_, again) = run(&edited, DischargeConfig::default());
    let ids: Vec<_> = call_sites(&again).iter().map(|o| o.id.clone()).collect();
    assert_eq!(ids, vec![sites[0].id.clone(), sites[1].id.clone()]);
}

/// #107: identical clauses on one function are distinct obligations too.
#[test]
fn identical_clauses_get_distinct_ids() {
    let src = r#"
@requires(x > 0)
@requires(x > 0)
@ensures(result == x)
@ensures(result == x)
fn f(x: i32) -> i32 { return x; }
fn main() -> i32 { return f(1); }
"#;
    let (_, report) = run(src, DischargeConfig::default());
    assert!(
        fastc::discharge::ids_unique(&report.obligations),
        "{:?}",
        report.obligations.iter().map(|o| &o.id).collect::<Vec<_>>()
    );
}

/// #120: a caller local passed to a callee, in a caller whose body isn't
/// modelled (an `unsafe` block; a loop whose condition calls a function
/// is modelled since 1.6), is modelled through its initialiser.
#[test]
fn caller_locals_in_unmodelled_callers_are_modelled() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@requires(x > 0)
fn f(x: i32) -> i32 { return x; }

fn step(v: i32) -> i32 { return v; }

@requires(a > 0)
fn g(a: i32) -> i32 {
    let y: i32 = a;
    let z: i32 = (y + 1);
    let i: i32 = 0;
    unsafe { i = step(i); }
    discard(f(y));
    return f(z);
}

fn h(a: i32) -> i32 {
    let i: i32 = 0;
    unsafe { i = (step(i) + 1); }
    return f(i);
}
fn main() -> i32 { return 0; }
"#;
    let (_, report) = run(src, smt_cfg());
    let sites = call_sites(&report);
    for s in sites.iter().filter(|o| o.function.starts_with("g::")) {
        assert!(
            matches!(s.status, Status::Proven { .. }),
            "{}: {:?}",
            s.function,
            s.status
        );
    }
    // `i` is reassigned in the loop: its value at the call is unknown,
    // which is reported as such (not as an SMT error, and not disproved).
    let h = sites
        .iter()
        .find(|o| o.function.starts_with("h::"))
        .unwrap();
    match &h.status {
        Status::Runtime { reason } => assert!(reason.contains("the local `i`"), "{}", reason),
        other => panic!("expected runtime, got {:?}", other),
    }
}

/// #127: a guard atom the verifier can't encode is abstracted, so the
/// encodable guards still count, and a model that may rely on the
/// abstracted atom is inconclusive, never disproved.
#[test]
fn unencodable_guard_atoms_weaken_soundly() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // `isize` is not modelled, so neither is a comparison with `LIMIT`.
    // (Since 1.4 the verifier knows the value of an `i64` constant
    // computed from literals, #163.)
    let src = r#"
const LIMIT: isize = 4000000000;

@requires(x > 0)
fn f(x: i32) -> i32 { return x; }

fn nested(y: i32) -> i32 {
    if (y > 0) {
        if (cast(isize, y) < LIMIT) {
            return f(y);
        }
    }
    return 0;
}

fn conj(y: i32) -> i32 {
    if ((y > 0) && (cast(isize, y) < LIMIT)) {
        return f(y);
    }
    return 0;
}

fn only_opaque(y: i32) -> i32 {
    if (cast(isize, y) < LIMIT) {
        return f(y);
    }
    return 0;
}

fn looped(y: i32) -> i32 {
    let i: i32 = 0;
    while (i < 3) { i = (i + 1); }
    if (y > 0) {
        return f(y);
    }
    return 0;
}

@ensures(result > 0)
fn ens(y: i32) -> i32 {
    if ((y > 0) && (cast(isize, y) < LIMIT)) {
        return y;
    }
    return 1;
}

@ensures(result > 0)
fn ens_opaque(y: i32) -> i32 {
    if (cast(isize, y) < LIMIT) {
        return y;
    }
    return 1;
}
fn main() -> i32 { return 0; }
"#;
    let (_, report) = run(src, smt_cfg());
    assert_eq!(report.disproved_count(), 0, "{}", report.to_json());
    let status = |prefix: &str| {
        report
            .obligations
            .iter()
            .find(|o| o.function == prefix || o.function.starts_with(&format!("{}::", prefix)))
            .map(|o| o.status.clone())
            .unwrap()
    };
    // `looped`: a loop without invariants is modelled since #94.
    for f in ["nested", "conj", "ens", "looped"] {
        assert!(
            matches!(status(f), Status::Proven { .. }),
            "{}: {:?}",
            f,
            status(f)
        );
    }
    for f in ["only_opaque", "ens_opaque"] {
        assert!(
            matches!(status(f), Status::Runtime { .. }),
            "{}: {:?}",
            f,
            status(f)
        );
    }
}
