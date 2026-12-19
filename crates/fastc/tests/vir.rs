//! Path-sensitive verification through VIR (#20): proofs over branchy
//! bodies, and the near-misses that must not be proven.
//!
//! Every test needs Z3 and skips when it isn't on PATH.

use std::collections::BTreeMap;

use fastc::discharge::{ContractObligation, DischargeConfig, ObligationKind, Status, Tier};
use fastc::verify::{VerifyLevel, VerifyPolicy};
use fastc::{P10Config, compile_verified, compile_with_p10_and_discharge};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn cfg() -> DischargeConfig {
    DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    }
}

fn report(src: &str) -> Vec<ContractObligation> {
    let src = format!("{}\nfn main() -> i32 {{ return 0; }}\n", src);
    let (_c, _h, report) =
        compile_with_p10_and_discharge(&src, "vir.fc", false, P10Config::standard(), &cfg())
            .expect("compile");
    report.obligations
}

/// Status of the only obligation of `kind` owned by `function`.
fn status(src: &str, function: &str, kind: ObligationKind) -> ContractObligation {
    let obs: Vec<_> = report(src)
        .into_iter()
        .filter(|o| o.kind == kind && fastc::verify::owner(o) == function)
        .collect();
    assert_eq!(obs.len(), 1, "one {:?} obligation for {}", kind, function);
    obs.into_iter().next().unwrap()
}

fn ensures(src: &str, function: &str) -> ContractObligation {
    status(src, function, ObligationKind::Ensures)
}

/// Proven beyond the syntactic tier: by intervals or by Z3.
fn proven(ob: &ContractObligation) -> bool {
    matches!(
        ob.status,
        Status::Proven {
            tier: Tier::Smt | Tier::Interval
        }
    )
}

fn model(ob: &ContractObligation) -> &BTreeMap<String, String> {
    match &ob.status {
        Status::Disproved { model, .. } => model,
        other => panic!("expected disproved, got {:?}", other),
    }
}

fn int(m: &BTreeMap<String, String>, k: &str) -> i64 {
    m[k].parse().unwrap()
}

macro_rules! need_z3 {
    () => {
        if !z3_available() {
            eprintln!("skipping: z3 not on PATH");
            return;
        }
    };
}

const ENSURES_DEMO: &str = include_str!("../../../examples/ensures_demo.fc");

#[test]
fn ensures_demo_abs_and_pick_larger_are_proven() {
    need_z3!();
    let (_c, _h, rep) = compile_with_p10_and_discharge(
        ENSURES_DEMO,
        "ensures_demo.fc",
        false,
        P10Config::standard(),
        &cfg(),
    )
    .unwrap();
    let ens: Vec<_> = rep
        .obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::Ensures)
        .collect();
    assert_eq!(ens.len(), 3);
    for o in ens {
        assert!(proven(o), "{} {:?}", o.function, o.status);
    }
}

#[test]
fn issue_20_acceptance_branch_conditions_are_assumptions() {
    need_z3!();
    let ob = ensures(
        "@ensures(result > 0)\nfn f(x: i32) -> i32 { if (x > 0) { return x; } return 1; }",
        "f",
    );
    assert!(proven(&ob), "{:?}", ob.status);
}

#[test]
fn abs_with_unary_minus_is_not_proven() {
    need_z3!();
    // `-x` is not overflow-checked in the generated C: at INT_MIN it is
    // undefined behaviour, not a trap. (`0 - x` traps, which is why the
    // demo's `abs` is valid.)
    let ob = ensures(
        "@ensures(result >= 0)\nfn f(x: i32) -> i32 { if (x < 0) { return -x; } return x; }",
        "f",
    );
    assert_eq!(int(model(&ob), "x"), i32::MIN as i64);
}

#[test]
fn branchy_false_ensures_has_a_real_counterexample_and_a_suggestion() {
    need_z3!();
    let src =
        "@ensures(result > 0)\nfn f(x: i32) -> i32 { if (x > 5) { return (x - 5); } return x; }";
    let ob = ensures(src, "f");
    let m = model(&ob);
    let (x, r) = (int(m, "x"), int(m, "result"));
    // A real execution: the else branch returns x unchanged.
    assert!(x <= 5 && r == x && r <= 0, "{:?}", m);
    let sugg = fastc::fmt::expr_to_source(ob.suggestion.as_ref().expect("a suggestion"));
    assert_eq!(sugg, "(x > 5) || (x > 0)");

    // Applying the suggestion proves it.
    let fixed = format!("@requires({})\n{}", sugg, src);
    assert!(proven(&ensures(&fixed, "f")));
}

#[test]
fn every_return_must_satisfy_the_clause() {
    need_z3!();
    let ok = "@ensures(result > 0)\nfn f(x: i32) -> i32 {\n\
              if (x > 10) { return 1; } else if (x > 0) { return x; } else { return (1 - x); } }";
    assert!(proven(&ensures(ok, "f")));
    // Near miss: the middle branch admits 0.
    let bad = "@ensures(result > 0)\nfn f(x: i32) -> i32 {\n\
               if (x > 10) { return 1; } else if (x >= 0) { return x; } else { return (1 - x); } }";
    let ob = ensures(bad, "f");
    assert_eq!(int(model(&ob), "x"), 0);
}

#[test]
fn lets_and_assignments_are_tracked() {
    need_z3!();
    let ok = "@ensures(result >= 0)\nfn f(x: i32) -> i32 {\n\
              let y: i32 = x; if (y < 0) { y = (0 - y); } return y; }";
    assert!(proven(&ensures(ok, "f")));
    // Near miss: assigning the wrong local.
    let bad = "@ensures(result >= 0)\nfn f(x: i32) -> i32 {\n\
               let y: i32 = x; let z: i32 = 0; if (y < 0) { z = (0 - y); } return y; }";
    assert!(int(model(&ensures(bad, "f")), "x") < 0);
}

#[test]
fn ensures_reads_parameters_at_the_return() {
    need_z3!();
    // The runtime check is evaluated at `return`, after `x` changed.
    let src = "@ensures(result == x)\nfn f(x: i32) -> i32 { x = (x + 1); return x; }";
    assert!(proven(&ensures(src, "f")));
    let src = "@ensures(result == (x + 1))\nfn f(x: i32) -> i32 { x = (x + 1); return x; }";
    assert!(!proven(&ensures(src, "f")));
}

#[test]
fn signed_overflow_on_a_path_is_assumed_away_only_on_that_path() {
    need_z3!();
    // On the `x > 0` path `x + 1` ran, so it did not overflow; the
    // other path never computed it.
    let ok =
        "@ensures(result > 0)\nfn f(x: i32) -> i32 { if (x > 0) { return (x + 1); } return 1; }";
    assert!(proven(&ensures(ok, "f")));
    // `x + 1` did not overflow, but that says nothing about `x + 2`.
    let bad = "@ensures(result > 1)\nfn f(x: i32) -> i32 { let y: i32 = (x + 1); return (y + 0); }";
    assert!(!proven(&ensures(bad, "f")));
}

#[test]
fn unsigned_arithmetic_wraps_on_branchy_paths() {
    need_z3!();
    let src = "@ensures(result >= x)\nfn f(x: u32, y: u32) -> u32 {\n\
               if (y > cast(u32, 0)) { return (x + y); } return x; }";
    let ob = ensures(src, "f");
    let m = model(&ob);
    let (x, y, r): (u64, u64, u64) = (
        m["x"].parse().unwrap(),
        m["y"].parse().unwrap(),
        m["result"].parse().unwrap(),
    );
    assert_eq!(r, (x + y) % (1 << 32));
    assert!(r < x);
}

#[test]
fn short_circuit_side_conditions_are_handled_conservatively() {
    need_z3!();
    // Assumed: only that `x + 1` didn't overflow when it had to be
    // evaluated (x <= 0). Nothing is assumed about x == INT_MAX.
    let src = "@requires(((x > 0) || ((x + 1) > 0)))\n@ensures(result != 2147483647)\n\
               fn f(x: i32) -> i32 { return x; }";
    assert_eq!(int(model(&ensures(src, "f")), "x"), i32::MAX as i64);
    // Required: the generated check computes `result + 1` before the
    // short circuit, so it must not overflow even when the left side
    // decides the result. (Short-circuit evaluation alone would make this
    // clause true for every x.)
    let src =
        "@ensures(((result > 0) || ((result + 1) > result)))\nfn f(x: i32) -> i32 { return x; }";
    assert_eq!(int(model(&ensures(src, "f")), "x"), i32::MAX as i64);
}

#[test]
fn narrow_unsigned_arithmetic_is_not_modelled() {
    need_z3!();
    // C computes u8 + u8 in int: 200 + 100 > 200 is true here, though an
    // 8-bit wrapping model says false. VIR must not guess.
    let src = "@requires(((a == 200) && (b == 100)))\n@ensures(result)\n\
               fn f(a: u8, b: u8) -> bool { return ((a + b) > a); }";
    let ob = ensures(src, "f");
    assert!(
        matches!(ob.status, Status::Runtime { .. }),
        "{:?}",
        ob.status
    );
}

#[test]
fn loops_stay_unmodelled_and_inconclusive() {
    need_z3!();
    let src = "@ensures(result > 100)\nfn f(x: i32) -> i32 {\n\
               let i: i32 = 0; while (i < x) { i = (i + 1); } return i; }";
    let ob = ensures(src, "f");
    let Status::Runtime { reason } = &ob.status else {
        panic!("{:?}", ob.status);
    };
    assert!(reason.contains("loop"), "{}", reason);
}

#[test]
fn taking_an_address_makes_the_body_unmodelled() {
    need_z3!();
    let src = "fn bump(p: mref(i32)) -> void { deref(p) = 7; }\n\
               @ensures(result == 1)\nfn f(x: i32) -> i32 {\n\
               let y: i32 = 1; bump(addrm(y)); return y; }";
    let ob = ensures(src, "f");
    assert!(
        matches!(ob.status, Status::Runtime { .. }),
        "{:?}",
        ob.status
    );
}

#[test]
fn void_fall_through_must_satisfy_the_clause_too() {
    need_z3!();
    let src = "@ensures(x > 0)\nfn f(x: i32) -> void { if (x > 0) { return; } }";
    assert!(!proven(&ensures(src, "f")));
}

const CALLS: &str = r#"
@requires(x > 0)
fn g(x: i32) -> i32 {
    return x;
}

fn guarded(x: i32) -> i32 {
    if (x > 0) {
        return g(x);
    }
    return 0;
}

fn guarded_ge(x: i32) -> i32 {
    if (x >= 0) {
        return g(x);
    }
    return 0;
}

fn reassigned(x: i32) -> i32 {
    if (x > 0) {
        x = (x - 1);
        return g(x);
    }
    return 0;
}

fn after_early_return(x: i32) -> i32 {
    if (x <= 0) {
        return 0;
    }
    let y: i32 = (x + 1);
    return g(y);
}

@requires(x > 0)
fn in_loop(x: i32) -> i32 {
    let i: i32 = 0;
    while (i < 3) {
        discard(g(x));
        i = (i + 1);
    }
    return i;
}

fn in_loop_reassigned(x: i32) -> i32 {
    while (x < 3) {
        x = (x + 1);
    }
    return g(x);
}
"#;

fn call_site(caller: &str) -> ContractObligation {
    status(CALLS, caller, ObligationKind::CallSite)
}

#[test]
fn call_sites_assume_branch_conditions() {
    need_z3!();
    assert!(proven(&call_site("guarded")));
    assert!(proven(&call_site("after_early_return")));
    assert_eq!(int(model(&call_site("guarded_ge")), "x"), 0);
    assert_eq!(int(model(&call_site("reassigned")), "x"), 1);
}

#[test]
fn unmodelled_callers_fall_back_only_when_parameters_are_stable() {
    need_z3!();
    // Loop body, but `x` never changes: the caller's @requires suffices.
    assert!(proven(&call_site("in_loop")));
    // `x` changes in the loop: the argument's value is unknown.
    let ob = call_site("in_loop_reassigned");
    assert!(
        matches!(ob.status, Status::Runtime { .. }),
        "{:?}",
        ob.status
    );
}

#[test]
fn v3_accepts_a_call_guarded_by_its_precondition() {
    need_z3!();
    let src = "@requires(x > 0)\nfn f(x: i32) -> i32 { return x; }\n\
               fn h(x: i32) -> i32 { if (x > 0) { return f(x); } return 0; }\n\
               fn main() -> i32 { return h(3); }\n";
    compile_verified(
        src,
        "v3.fc",
        false,
        P10Config::standard(),
        &cfg(),
        &VerifyPolicy::at(VerifyLevel::V3),
    )
    .expect("V3 build");
    let bad = src.replace("if (x > 0)", "if (x > -5)");
    assert!(
        compile_verified(
            &bad,
            "v3.fc",
            false,
            P10Config::standard(),
            &cfg(),
            &VerifyPolicy::at(VerifyLevel::V3),
        )
        .is_err()
    );
}

#[test]
fn unmodelled_body_that_changes_a_parameter_assumes_nothing_about_it() {
    need_z3!();
    // The check reads `x` at `return`, after the loop drove it to 0.
    // Assuming the entry @requires(x > 0) there would "prove" a clause
    // the runtime check fails.
    let src = "@requires(x > 0)\n@ensures(x > 0)\nfn f(x: i32) -> i32 {\n\
               while (x > 0) { x = (x - 1); } return 0; }";
    let ob = ensures(src, "f");
    assert!(
        matches!(ob.status, Status::Runtime { .. }),
        "{:?}",
        ob.status
    );
    // Parameters untouched: the entry @requires still describes them.
    let src = "@requires(x > 0)\n@ensures(x > 0)\nfn f(x: i32) -> i32 {\n\
               let i: i32 = 0; while (i < 3) { i = (i + 1); } return i; }";
    assert!(proven(&ensures(src, "f")));
}

#[test]
fn shadowed_parameters_and_unsafe_blocks_block_the_entry_fallback() {
    need_z3!();
    let src = r#"
@requires(x > 0)
fn g(x: i32) -> i32 {
    return x;
}

@requires(x > 0)
fn shadowed(x: i32) -> i32 {
    let i: i32 = 0;
    while (i < 1) {
        let x: i32 = (0 - 1);
        discard(g(x));
        i = (i + 1);
    }
    return 0;
}

@requires(x > 0)
fn in_unsafe(x: i32) -> i32 {
    unsafe {
        discard(g(x));
    }
    return 0;
}
"#;
    for caller in ["shadowed", "in_unsafe"] {
        let ob = status(src, caller, ObligationKind::CallSite);
        assert!(
            !matches!(ob.status, Status::Proven { .. }),
            "{}: {:?}",
            caller,
            ob.status
        );
    }
}

#[test]
fn suggestions_read_parameters_at_the_return() {
    need_z3!();
    // At `return`, x has been incremented: the precondition must be about
    // the entry value, `(x + 1) > 10`, not `x > 10`.
    let src = "@ensures(x > 10)\nfn f(x: i32) -> i32 { x = (x + 1); return 0; }";
    let ob = ensures(src, "f");
    let sugg = fastc::fmt::expr_to_source(ob.suggestion.as_ref().expect("a suggestion"));
    assert_eq!(sugg, "(x + 1) > 10");
}

// ---- Interval tier (#21) ----

#[test]
fn interval_tier_proves_abs_without_the_solver() {
    let src = "@ensures(result >= 0)\nfn f(x: i32) -> i32 { if (x < 0) { return (0 - x); } return x; }\n\
               fn main() -> i32 { return 0; }\n";
    // Static discharge on, but whether or not z3 is installed.
    let (_c, _h, rep) =
        compile_with_p10_and_discharge(src, "iv.fc", false, P10Config::standard(), &cfg()).unwrap();
    let ob = rep
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    assert!(
        matches!(
            ob.status,
            Status::Proven {
                tier: Tier::Interval
            }
        ),
        "{:?}",
        ob.status
    );
    assert_eq!(rep.tier_counts(), [0, 1, 0]);
    assert!(
        rep.to_json()
            .contains("\"tiers\": {\"syntactic\": 0, \"interval\": 1, \"smt\": 0}")
    );
}

#[test]
fn interval_tier_rejects_the_near_misses() {
    for (src, f) in [
        // -x at INT_MIN is undefined.
        (
            "@ensures(result >= 0)\nfn f(x: i32) -> i32 { if (x < 0) { return -x; } return x; }",
            "f",
        ),
        // 0 is returned on the else path.
        (
            "@ensures(result > 0)\nfn f(x: i32) -> i32 { if (x < 0) { return (0 - x); } return x; }",
            "f",
        ),
        // The goal's own arithmetic could overflow.
        (
            "@requires(x >= 0)\n@ensures((result + 1) > 0)\nfn f(x: i32) -> i32 { return x; }",
            "f",
        ),
        // Unsigned subtraction wraps.
        (
            "@ensures(result <= x)\nfn f(x: u32, y: u32) -> u32 { return (x - y); }",
            "f",
        ),
    ] {
        let ob = ensures(src, f);
        assert!(
            !matches!(
                ob.status,
                Status::Proven {
                    tier: Tier::Interval
                }
            ),
            "{}: {:?}",
            src,
            ob.status
        );
    }
}

/// A small deterministic generator of branchy functions.
struct Gen(u64);

impl Gen {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }

    fn lit(&mut self, ty: &str) -> String {
        let pool = [
            0i64,
            1,
            2,
            3,
            5,
            7,
            10,
            100,
            1000,
            2147483647,
            -1,
            -5,
            -2147483648,
        ];
        let mut v = pool[self.next(pool.len() as u64) as usize];
        if ty.starts_with('u') && v < 0 {
            v = -v;
        }
        if ty.starts_with('u') && v > 2147483647 {
            v = 2147483647;
        }
        if ty == "i32" {
            format!("{}", v)
        } else {
            format!("cast({}, {})", ty, v)
        }
    }

    fn expr(&mut self, ty: &str, vars: &[String], depth: u32) -> String {
        if depth == 0 || self.next(3) == 0 {
            return if self.next(3) == 0 {
                self.lit(ty)
            } else {
                vars[self.next(vars.len() as u64) as usize].clone()
            };
        }
        let l = self.expr(ty, vars, depth - 1);
        let r = self.expr(ty, vars, depth - 1);
        match self.next(7) {
            0 => format!("({} + {})", l, r),
            1 => format!("({} - {})", l, r),
            2 => format!("({} * {})", l, r),
            3 => format!("({} / {})", l, r),
            4 => format!("({} % {})", l, r),
            5 if ty.starts_with('i') => format!("-{}", vars[0]),
            _ => format!("({} - {})", l, r),
        }
    }

    fn cond(&mut self, ty: &str, vars: &[String]) -> String {
        let ops = ["<", "<=", ">", ">=", "==", "!="];
        let op = ops[self.next(6) as usize];
        let c = format!(
            "({} {} {})",
            self.expr(ty, vars, 1),
            op,
            self.expr(ty, vars, 1)
        );
        match self.next(4) {
            0 => format!("({} && ({} > {}))", c, vars[0], self.lit(ty)),
            1 => format!("({} || ({} < {}))", c, vars[0], self.lit(ty)),
            _ => c,
        }
    }

    fn function(&mut self, idx: usize) -> String {
        let ty = ["i32", "i32", "u32", "i64"][self.next(4) as usize];
        let mut vars = vec!["x".to_string(), "y".to_string()];
        let mut body = String::new();
        for k in 0..(1 + self.next(4)) {
            match self.next(4) {
                0 => {
                    let e = self.expr(ty, &vars, 2);
                    body.push_str(&format!("    let t{}: {} = {};\n", k, ty, e));
                    vars.push(format!("t{}", k));
                }
                1 => {
                    let e = self.expr(ty, &vars, 2);
                    body.push_str(&format!("    x = {};\n", e));
                }
                _ => {
                    let c = self.cond(ty, &vars);
                    let e = self.expr(ty, &vars, 2);
                    body.push_str(&format!("    if {} {{\n        return {};\n    }}\n", c, e));
                }
            }
        }
        body.push_str(&format!("    return {};\n", self.expr(ty, &vars, 2)));
        let ops = [">=", ">", "<=", "<", "!="];
        let goal_rhs = if self.next(3) == 0 {
            "y".to_string()
        } else {
            let pool = ["0", "1", "5", "-1", "100"];
            let v = pool[self.next(pool.len() as u64) as usize];
            if ty.starts_with('u') {
                v.trim_start_matches('-').to_string()
            } else {
                v.to_string()
            }
        };
        let req = if self.next(2) == 0 {
            let pool = ["0", "3", "10"];
            format!(
                "@requires(x > {})\n@requires(y {} {})\n",
                pool[self.next(3) as usize],
                ops[self.next(5) as usize],
                pool[self.next(3) as usize]
            )
        } else {
            String::new()
        };
        format!(
            "{}@ensures(result {} {})\nfn f{}(x: {}, y: {}) -> {} {{\n{}}}\n",
            req,
            ops[self.next(5) as usize],
            goal_rhs,
            idx,
            ty,
            ty,
            ty,
            body
        )
    }
}

#[test]
fn interval_proofs_agree_with_z3_on_random_functions() {
    need_z3!();
    let mut g = Gen(0x5eed);
    let backend = fastc::discharge::SmtBackend::detect();
    let (mut interval, mut checked) = (0, 0);
    for batch in 0..8 {
        let mut src = String::new();
        for i in 0..40 {
            src.push_str(&g.function(batch * 100 + i));
        }
        src.push_str("fn main() -> i32 { return 0; }\n");
        // Queries (and their interval verdicts) are built without running
        // the solver; Z3 is only asked about the interval proofs.
        let Ok((_c, _h, rep)) = compile_with_p10_and_discharge(
            &src,
            "rand.fc",
            false,
            P10Config::standard(),
            &DischargeConfig::default(),
        ) else {
            continue;
        };
        for ob in &rep.obligations {
            let Ok(q) = &ob.vc else { continue };
            checked += 1;
            if !q.interval {
                continue;
            }
            interval += 1;
            // A timeout is fine; a counterexample would be a soundness bug.
            let r = format!("{:?}", backend.try_query(q, 2000, None));
            assert!(
                !r.starts_with("Failed"),
                "interval proved {} `{}` but Z3 says {}\n{}",
                ob.function,
                fastc::fmt::expr_to_source(&ob.expr),
                r,
                src
            );
        }
    }
    eprintln!("{} encoded, {} proven by intervals", checked, interval);
    assert!(checked > 100, "only {} obligations encoded", checked);
    assert!(interval > 5, "only {} interval proofs", interval);
}
