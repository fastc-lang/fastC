//! Unit tests for the discharge pass.
//!
//! Covers:
//!
//! - Tier-1 syntactic discharger proves trivially-true contracts.
//! - The pipeline correctly classifies obligations by status.
//! - `DischargeReport.to_json` round-trips through a minimal parse.
//!
//! Tier-2 SMT tests live in `crates/fastc/tests/discharge.rs` — they
//! require `z3` on PATH and skip gracefully when it isn't.

use crate::ast::{BinOp, Expr, Span, UnaryOp};
use crate::discharge::{
    ContractObligation, DischargeConfig, ObligationKind, ObligationParam, Status, Tier,
    discharge_file,
};
use crate::parse;

fn span() -> Span {
    0..0
}

fn ilit(v: i128) -> Expr {
    Expr::IntLit {
        value: v,
        span: span(),
    }
}

fn ident(n: &str) -> Expr {
    Expr::Ident {
        name: n.to_string(),
        span: span(),
    }
}

fn bin(op: BinOp, l: Expr, r: Expr) -> Expr {
    Expr::Binary {
        op,
        lhs: Box::new(l),
        rhs: Box::new(r),
        span: span(),
    }
}

fn fake_obligation(expr: Expr) -> ContractObligation {
    ContractObligation {
        id: "PO-test".to_string(),
        function: "test_fn".to_string(),
        kind: ObligationKind::Requires,
        index: 0,
        expr,
        params: vec![ObligationParam {
            name: "x".to_string(),
            type_label: "i32".to_string(),
        }],
        result_type: None,
        assumptions: Vec::new(),
        vc: Err("test".to_string()),
        unsigned_param_names: Vec::new(),
        status: Status::Runtime {
            reason: "no tier matched".to_string(),
        },
        runtime_model: Default::default(),
        suggestion: None,
        level: crate::verify::VerifyLevel::default(),
        span: span(),
        detail: None,
        assumes: Vec::new(),
        prelude_callee: false,
        solvers: Vec::new(),
        effort: None,
    }
}

#[test]
fn syntactic_proves_literal_true() {
    let mut ob = fake_obligation(Expr::BoolLit {
        value: true,
        span: span(),
    });
    let _ = super::syntactic::try_discharge(&ob);
    super::run_pipeline(&mut ob, &DischargeConfig::default(), None);
    assert!(matches!(
        ob.status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn syntactic_proves_constant_inequality() {
    // 0 < 1 — always true.
    let expr = bin(BinOp::Lt, ilit(0), ilit(1));
    let mut ob = fake_obligation(expr);
    super::run_pipeline(&mut ob, &DischargeConfig::default(), None);
    assert!(matches!(
        ob.status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn syntactic_refuses_constants_that_overflow_i32() {
    // #93: the C checks literal arithmetic for i32 overflow, so these
    // clauses trap instead of evaluating; their checks must stay.
    let proven = |e: Expr| super::syntactic::try_discharge(&fake_obligation(e));
    let neg = |e: Expr| Expr::Unary {
        op: UnaryOp::Neg,
        operand: Box::new(e),
        span: span(),
    };
    assert!(!proven(bin(
        BinOp::Gt,
        bin(BinOp::Mul, ilit(5), ilit(2147483646)),
        neg(ilit(11)),
    )));
    assert!(!proven(bin(
        BinOp::Gt,
        bin(BinOp::Add, ilit(2147483647), ilit(1)),
        ilit(0),
    )));
    assert!(!proven(bin(
        BinOp::Lt,
        bin(BinOp::Sub, neg(ilit(2147483647)), ilit(2)),
        ilit(0),
    )));
    // Within i32 the folding still proves.
    assert!(proven(bin(
        BinOp::Gt,
        bin(BinOp::Mul, ilit(100), ilit(3)),
        ilit(0),
    )));
}

#[test]
fn syntactic_never_proves_float_self_comparison() {
    // #308: for a NaN `x`, `x == x` is false (IEEE 754), so it is no
    // tautology for a float, an operand of unknown type, or `result` of a
    // float function; nor is `(x + 0) == x`.
    let float_ob = |e: Expr, result: Option<&str>| {
        let mut ob = fake_obligation(e);
        ob.params[0].type_label = "float".to_string();
        ob.result_type = result.map(str::to_string);
        ob
    };
    let proven = |ob: &ContractObligation| super::syntactic::try_discharge(ob);
    assert!(!proven(&float_ob(
        bin(BinOp::Eq, ident("x"), ident("x")),
        None
    )));
    assert!(!proven(&float_ob(
        bin(BinOp::Ge, ident("x"), ident("x")),
        None
    )));
    assert!(!proven(&float_ob(
        bin(BinOp::Eq, ident("result"), ident("result")),
        Some("float")
    )));
    assert!(!proven(&fake_obligation(bin(
        BinOp::Eq,
        ident("unknown"),
        ident("unknown")
    ))));
    assert!(!proven(&float_ob(
        bin(BinOp::Eq, bin(BinOp::Add, ident("x"), ilit(0)), ident("x")),
        None
    )));
    // An integer `result` still is.
    assert!(proven(&float_ob(
        bin(BinOp::Eq, ident("result"), ident("result")),
        Some("i32")
    )));
}

#[test]
fn syntactic_proves_tautology_same_ident() {
    // x >= x — always true regardless of x.
    let expr = bin(BinOp::Ge, ident("x"), ident("x"));
    let mut ob = fake_obligation(expr);
    super::run_pipeline(&mut ob, &DischargeConfig::default(), None);
    assert!(matches!(
        ob.status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn syntactic_rejects_x_lt_x_for_proof() {
    // x < x — always FALSE. Should NOT be proven as the contract.
    let expr = bin(BinOp::Lt, ident("x"), ident("x"));
    let mut ob = fake_obligation(expr);
    super::run_pipeline(&mut ob, &DischargeConfig::default(), None);
    // We need an SMT solver to know this is unsatisfiable; tier-1
    // (with default disabled) leaves it on runtime.
    assert!(matches!(ob.status, Status::Runtime { .. }));
}

#[test]
fn syntactic_proves_double_negation() {
    // !(false) — true.
    let expr = Expr::Unary {
        op: UnaryOp::Not,
        operand: Box::new(Expr::BoolLit {
            value: false,
            span: span(),
        }),
        span: span(),
    };
    let mut ob = fake_obligation(expr);
    super::run_pipeline(&mut ob, &DischargeConfig::default(), None);
    assert!(matches!(
        ob.status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn pipeline_falls_through_to_runtime_when_unprovable_and_no_smt() {
    // x > 0 — depends on x. Tier-1 can't prove it; SMT disabled in
    // default config; should land on Runtime.
    let expr = bin(BinOp::Gt, ident("x"), ilit(0));
    let mut ob = fake_obligation(expr);
    super::run_pipeline(&mut ob, &DischargeConfig::default(), None);
    assert!(matches!(ob.status, Status::Runtime { .. }));
}

#[test]
fn report_json_includes_aggregate_counts() {
    let src = r#"
        @requires(x > 0)
        @ensures(true)
        fn double(x: i32) -> i32 {
            return (x + x);
        }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = discharge_file(&file, &DischargeConfig::default());
    let json = report.to_json();
    // The `true` ensures should be syntactically discharged; the
    // `x > 0` requires can't be (unsafe without SMT).
    assert!(json.contains("\"proven\":"));
    assert!(json.contains("\"runtime\":"));
    assert!(json.contains("\"function\": \"double\""));
    assert!(json.contains("\"clause\": \"requires\""));
    assert!(json.contains("\"clause\": \"ensures\""));
}

#[test]
fn report_counts_match_obligations() {
    let src = r#"
        @requires(true)
        @requires(x >= x)
        @ensures(result == result)
        fn id(x: i32) -> i32 {
            return x;
        }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = discharge_file(&file, &DischargeConfig::default());
    assert_eq!(report.obligations.len(), 3);
    assert_eq!(report.proven_count(), 3);
    assert_eq!(report.runtime_count(), 0);
}

#[test]
fn tier1_unsigned_nonneg_for_usize_param() {
    let src = r#"
        @requires(i >= 0)
        fn get_at(i: usize) -> i32 { return 0; }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = super::discharge_file(&file, &DischargeConfig::default());
    assert_eq!(report.proven_count(), 1);
    assert!(matches!(
        report.obligations[0].status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn tier1_unsigned_nonneg_for_u32_param() {
    let src = r#"
        @requires(n >= 0)
        @requires(0 <= n)
        fn f(n: u32) -> i32 { return 0; }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = super::discharge_file(&file, &DischargeConfig::default());
    assert_eq!(report.proven_count(), 2, "both shapes should fire");
}

#[test]
fn tier1_unsigned_nonneg_rejects_signed_param() {
    let src = r#"
        @requires(x >= 0)
        fn f(x: i32) -> i32 { return 0; }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = super::discharge_file(&file, &DischargeConfig::default());
    // Signed i32 can be negative — must NOT be proven syntactically.
    assert_eq!(report.runtime_count(), 1);
}

#[test]
fn tier1_excluded_middle_proves_p_or_not_p() {
    // `p || !p` over an unknown bool — true regardless.
    let src = r#"
        @requires(b || (!b))
        fn f(b: bool) -> i32 { return 0; }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = super::discharge_file(&file, &DischargeConfig::default());
    assert_eq!(report.proven_count(), 1);
    assert!(matches!(
        report.obligations[0].status,
        Status::Proven {
            tier: Tier::Syntactic
        }
    ));
}

#[test]
fn tier1_identity_arith_x_plus_zero_equals_x() {
    let src = r#"
        @requires((x + 0) == x)
        fn f(x: i32) -> i32 { return 0; }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = super::discharge_file(&file, &DischargeConfig::default());
    assert_eq!(report.proven_count(), 1);
}

#[test]
fn tier1_identity_arith_x_times_one_equals_x() {
    let src = r#"
        @requires((x * 1) == x)
        fn f(x: i32) -> i32 { return 0; }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = super::discharge_file(&file, &DischargeConfig::default());
    assert_eq!(report.proven_count(), 1);
}

#[test]
fn is_proven_lookup_works() {
    let src = r#"
        @requires(true)
        @ensures(result >= result)
        fn f(x: i32) -> i32 { return x; }
    "#;
    let file = parse(src, "test.fc").expect("parse");
    let report = discharge_file(&file, &DischargeConfig::default());
    assert!(report.is_proven("f", ObligationKind::Requires, 0));
    assert!(report.is_proven("f", ObligationKind::Ensures, 0));
    assert!(!report.is_proven("f", ObligationKind::Requires, 99));
    assert!(!report.is_proven("nonexistent", ObligationKind::Requires, 0));
}

#[test]
fn parse_model_handles_ints_negatives_and_bools() {
    let z3 = "(\n  (define-fun amount () Int\n    1)\n  (define-fun balance () Int\n    (- 7))\n  (define-fun ok () Bool\n    false)\n  (define-fun f ((x Int)) Int x)\n)";
    let m = super::smt::parse_model(z3);
    assert_eq!(m.get("amount").map(String::as_str), Some("1"));
    assert_eq!(m.get("balance").map(String::as_str), Some("-7"));
    assert_eq!(m.get("ok").map(String::as_str), Some("false"));
    assert!(
        !m.contains_key("f"),
        "functions with arguments are not model values"
    );
}

#[test]
fn ids_stay_unique_when_two_functions_share_a_name() {
    // A fuzz finding: discharge runs on any parsed file, and two `fn abs`
    // (which resolve would reject) gave duplicate obligation IDs.
    let src = "@ensures(result >= 0)\nfn abs(x: i32) -> i32 { if (x < 0) { return (0 - x); } return x; }\n\
               @ensures(result >= 0)\nfn abs(x: i32) -> i32 { if (x < 0) { return (0 - x); } return x; }\n\
               fn main() -> i32 { return abs(0 - 4); }\n";
    let file = crate::parse(src, "dup.fc").unwrap();
    let report = discharge_file(&file, &DischargeConfig::default());
    assert!(report.obligations.len() >= 2);
    assert!(super::ids_unique(&report.obligations));
}

/// #169: every call to a function with `@requires` gets exactly one
/// call-site obligation per clause, whatever the clause contains (casts,
/// calls, fields) and wherever the call is (loops, `switch`, struct
/// literals, indexes, casts, `unsafe`, `@assert`). The count is taken by
/// an independent walk over the body, so a call the call-site pass skips
/// fails this test instead of silently disappearing from the report.
#[test]
fn every_call_gets_one_call_site_obligation_per_clause() {
    use std::collections::BTreeMap;
    let programs = [
        // The #169 reproducer: a cast in the callee's clause.
        r#"
        @requires(c >= cast(u8, 48))
        fn f(c: u8) -> i32 { return cast(i32, c); }
        fn g(c: u8) -> i32 {
            if (c >= cast(u8, 48)) { return f(c); }
            return 0;
        }
        fn main() -> i32 { return g(cast(u8, 50)); }
        "#,
        // Casts on both sides, two clauses, nested casts.
        r#"
        @requires(cast(i64, x) >= cast(i64, 0))
        @requires(cast(u8, cast(i32, x)) != cast(u8, 7))
        fn f(x: i16) -> i32 { return 0; }
        fn g(x: i16) -> i32 { return (f(x) + f(cast(i16, 3))); }
        fn main() -> i32 { return g(cast(i16, 1)); }
        "#,
        // Calls in every statement and expression position.
        r#"
        struct P { x: i32 }
        @requires(n > 0)
        fn pos(n: i32) -> i32 { return n; }
        @requires(k != 0)
        @requires(k < 100)
        fn nz(k: i32) -> i32 { return k; }
        fn many(n: i32, a: arr(i32, 4)) -> i32 {
            let s: i32 = 0;
            for (let i: i32 = 1; i < 3; i = i + 1) { s = pos(i); }
            while (s < pos(5)) { s = (s + 1); }
            switch (n) {
                case 1: { s = pos(n); }
                default: { s = nz(n); }
            }
            let p: P = P { x: pos(1) };
            let q: i64 = cast(i64, nz(pos(2)));
            let r: i32 = at(a, cast(usize, pos(1)));
            unsafe { s = pos(3); }
            @assert(pos(1) > 0);
            return ((s + p.x) + r);
        }
        fn main() -> i32 { return 0; }
        "#,
        // A callee whose clause can't be substituted into the supported
        // subset (the argument is a call).
        r#"
        fn seven() -> i32 { return 7; }
        @requires(x > 1)
        fn f(x: i32) -> i32 { return x; }
        fn main() -> i32 { return f(seven()); }
        "#,
    ];
    for src in programs {
        let file = parse(src, "callsites.fc").expect("parse");
        let requires: BTreeMap<String, usize> = file
            .items
            .iter()
            .filter_map(|i| match i {
                crate::ast::Item::Fn(f) => Some((f.name.clone(), f.requires.len())),
                _ => None,
            })
            .collect();
        // Independent count: every `Call` node whose callee is a
        // function of this file, times its clause count.
        let mut expected: BTreeMap<(String, String), usize> = BTreeMap::new();
        for item in &file.items {
            let crate::ast::Item::Fn(f) = item else {
                continue;
            };
            let mut exprs = Vec::new();
            crate::vir::lower::exprs_of_body(f, &mut exprs);
            for e in exprs {
                crate::vir::lower::visit(e, &mut |x| {
                    if let Expr::Call { callee, .. } = x
                        && let Expr::Ident { name, .. } = callee.as_ref()
                        && let Some(&n) = requires.get(name)
                        && n > 0
                    {
                        *expected.entry((f.name.clone(), name.clone())).or_default() += n;
                    }
                });
            }
        }
        assert!(!expected.is_empty());
        let report = discharge_file(&file, &DischargeConfig::default());
        let mut got: BTreeMap<(String, String), usize> = BTreeMap::new();
        for o in report
            .obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::CallSite)
        {
            let (caller, rest) = o.function.split_once("::call").expect("call-site name");
            let (_, callee) = rest.split_once("->").expect("call-site name");
            *got.entry((caller.to_string(), callee.to_string()))
                .or_default() += 1;
        }
        assert_eq!(
            got, expected,
            "call-site obligations per (caller, callee) differ from calls x clauses in:\n{}",
            src
        );
    }
}

/// #169: a call whose arguments don't match the callee's parameters is
/// still reported, as an unverified runtime obligation with the reason.
#[test]
fn arity_mismatch_is_reported_not_dropped() {
    let src = "@requires(x > 0)\nfn f(x: i32) -> i32 { return x; }\n\
               fn main() -> i32 { return f(1, 2); }\n";
    let file = parse(src, "arity.fc").expect("parse");
    let report = discharge_file(
        &file,
        &DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
    );
    let site = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::CallSite)
        .expect("the call is reported");
    assert!(
        site.vc.as_ref().is_err_and(|e| e.contains("argument")),
        "{:?}",
        site.vc
    );
    assert!(!matches!(site.status, Status::Proven { .. }));
}

/// An obligation record keeps the adaptive effort that decided it (#281),
/// so a module proven from its records still says which proofs needed
/// more than the configured limit.
#[test]
fn obligation_record_keeps_effort() {
    let mut ob = fake_obligation(Expr::BoolLit {
        value: true,
        span: span(),
    });
    ob.status = Status::Proven { tier: Tier::Smt };
    ob.effort = Some(super::Effort {
        rlimit: 4_000_000,
        base: 1_000_000,
    });
    let files = super::record::Files::anchored(0, 0, usize::MAX);
    let rec = super::record::ObRec::of(&ob, &files).expect("record");
    let back = rec
        .load(&files, &mut super::record::parse_expr)
        .expect("decodes");
    assert_eq!(back.effort, ob.effort);
    ob.effort = None;
    let rec = super::record::ObRec::of(&ob, &files).expect("record");
    let back = rec
        .load(&files, &mut super::record::parse_expr)
        .expect("decodes");
    assert_eq!(back.effort, None);
}
