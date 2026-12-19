//! Differential soundness test for refinements, `@assert` and loop
//! `@invariant`s (#22, #23; the approach of #93).
//!
//! A seeded generator writes small programs with refined types, flows
//! into them (lets, branches, returns, call arguments), asserts and loops
//! with invariants, some of them wrong on purpose. Each program is
//! verified with Z3, then compiled at **V1**, where every check stays in
//! the C even when it was proven, and run on boundary and random inputs:
//!
//! - a check whose obligation was proven must never fail (for a loop
//!   invariant, whose one check guards two obligations: never fail when
//!   both are proven);
//! - a disproved `@assert` or refinement flow, outside any loop, must fail
//!   on the counterexample Z3 reported.
//!
//! Deterministic (fixed seed). `FASTC_DIFF_PROGRAMS` raises the number of
//! programs for a longer run. Skips without `z3` or a C compiler.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, DischargeReport, ObligationKind, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

/// xorshift64*: small, deterministic, good enough for program shapes.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len() as u64) as usize]
    }
}

/// `n` as an `i32` expression (body literals are `i32`).
fn lit(n: i64) -> String {
    if n < 0 {
        format!("(0 - {})", -n)
    } else {
        n.to_string()
    }
}

/// A random predicate over `self`.
fn predicate(r: &mut Rng) -> String {
    let c = r.int(-20, 20);
    let d = c + r.int(1, 30);
    match r.below(6) {
        0 => format!("self > {}", lit(c)),
        1 => format!("self >= {}", lit(c)),
        2 => format!("self != {}", lit(c)),
        3 => format!("self < {}", lit(d)),
        4 => format!("(self > {}) && (self < {})", lit(c), lit(d)),
        _ => format!("(self < {}) || (self > {})", lit(c), lit(d)),
    }
}

/// A random small `i32` expression over `x` and `y`.
fn value(r: &mut Rng) -> String {
    let c = r.int(-10, 10);
    match r.below(6) {
        0 => "x".to_string(),
        1 => format!("x + {}", lit(c)),
        2 => "x - y".to_string(),
        3 => format!("y * {}", lit(r.int(-3, 3))),
        4 => lit(c),
        _ => format!("y + {}", lit(c)),
    }
}

fn condition(r: &mut Rng) -> String {
    let c = lit(r.int(-10, 10));
    let op = r.pick(&[">", ">=", "<", "<=", "!=", "=="]);
    match r.below(3) {
        0 => format!("x {} {}", op, c),
        1 => format!("y {} {}", op, c),
        _ => format!("x {} y", op),
    }
}

/// One generated program: `f` (flows, asserts, a loop), `h` (an argument
/// flow) and `g` (the refined parameter), and a `main` reading `--x`
/// and `--y`.
fn program(r: &mut Rng) -> String {
    let mut s = String::new();
    s.push_str(&format!("type R = i32 where {};\n", predicate(r)));
    s.push_str(&format!("type S = i32 where {};\n\n", predicate(r)));
    s.push_str("fn g(v: R) -> i32 {\n    return v;\n}\n\n");
    s.push_str(&format!(
        "fn h(x: i32, y: i32) -> i32 {{\n    return g({});\n}}\n\n",
        value(r)
    ));

    let lo = r.int(-60, 0);
    let hi = r.int(1, 60);
    if r.below(2) == 0 {
        s.push_str(&format!(
            "@requires((x >= {}) && (x <= {}))\n@requires((y >= {}) && (y <= {}))\n",
            lit(lo),
            lit(hi),
            lit(lo),
            lit(hi)
        ));
    }
    s.push_str("fn f(x: i32, y: i32) -> S {\n");
    s.push_str(&format!("    let a: i32 = {};\n", value(r)));
    if r.below(2) == 0 {
        s.push_str(&format!(
            "    if ({}) {{\n        a = {};\n    }} else {{\n        a = {};\n    }}\n",
            condition(r),
            value(r),
            value(r)
        ));
    }
    s.push_str("    let b: R = a;\n");
    let c = lit(r.int(-10, 10));
    let op = r.pick(&[">", ">=", "<", "!="]);
    s.push_str(&format!("    @assert(b {} {});\n", op, c));
    let k = r.int(0, 4);
    let n = r.int(0, 6);
    s.push_str("    let acc: i32 = 0;\n    let i: i32 = 0;\n");
    s.push_str(&format!("    @invariant((i >= 0) && (i <= {}))\n", n));
    let inv = match r.below(3) {
        0 => format!("acc == (i * {})", k),
        1 => format!("acc == (i * {})", k + 1),
        _ => format!("acc >= {}", lit(r.int(-2, 2))),
    };
    s.push_str(&format!("    @invariant({})\n", inv));
    s.push_str(&format!(
        "    while (i < {}) {{\n        i = i + 1;\n        acc = acc + {};\n    }}\n",
        n, k
    ));
    s.push_str(&format!("    @assert(acc == {});\n", n * k));
    s.push_str(&format!("    let out: S = {};\n", value(r)));
    s.push_str("    return out;\n}\n\n");
    s.push_str(
        "fn main() -> i32 {\n    let x: i32 = cli::flag_int(cstr(\"x\"), 0);\n    \
         let y: i32 = cli::flag_int(cstr(\"y\"), 0);\n    \
         if (cli::has_flag(cstr(\"h\"))) {\n        discard(h(x, y));\n    } else {\n        \
         discard(f(x, y));\n    }\n    return 0;\n}\n",
    );
    s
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

/// Run the binary; the ID of the contract check that failed, if one did.
fn failed_check(bin: &Path, x: i64, y: i64, call_h: bool) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg(format!("--x={}", x)).arg(format!("--y={}", y));
    if call_h {
        cmd.arg("--h");
    }
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let at = err.find("contract violated: PO-")?;
    Some(err[at + "contract violated: ".len()..][..13].to_string())
}

/// Did the obligation with `id` hold for every execution, per the report?
/// An invariant's check is removed only when both its obligations are
/// proven.
fn claimed_always(report: &DischargeReport, id: &str) -> Option<String> {
    let ob = report.obligations.iter().find(|o| o.id == id)?;
    let proven =
        |o: &fastc::discharge::ContractObligation| matches!(o.status, Status::Proven { .. });
    let holds = match ob.kind {
        ObligationKind::InvariantEntry | ObligationKind::InvariantPreserved => report
            .obligations
            .iter()
            .filter(|o| o.function == ob.function && o.span == ob.span && o.kind.is_invariant())
            .all(proven),
        _ => proven(ob),
    };
    holds.then(|| {
        format!(
            "{} {} `{}`",
            ob.function,
            ob.kind.as_str(),
            fastc::fmt::expr_to_source(&ob.expr)
        )
    })
}

#[test]
fn proven_points_never_fail_at_runtime() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let programs: usize = std::env::var("FASTC_DIFF_PROGRAMS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(24);
    let mut rng = Rng(0x5eed_f00d_cafe_0001);
    let dir = tempfile::tempdir().unwrap();
    let mut failures = Vec::new();
    let (mut proven_points, mut runs, mut replayed) = (0usize, 0usize, 0usize);

    for p in 0..programs {
        let src = program(&mut rng);
        let cfg = DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        };
        // V1: discharge reports its verdicts, and every check stays in.
        let (c, _, report) = match fastc::compile_with_policy(
            &src,
            "diff.fc",
            P10Config::standard(),
            &cfg,
            &VerifyPolicy::at(VerifyLevel::V1),
        ) {
            Ok(out) => out,
            Err(e) => panic!("generated program {} was rejected: {:?}\n{}", p, e, src),
        };
        proven_points += report
            .obligations
            .iter()
            .filter(|o| matches!(o.status, Status::Proven { .. }))
            .count();
        let c_path = dir.path().join(format!("p{}.c", p));
        let bin = dir.path().join(format!("p{}", p));
        std::fs::write(&c_path, &c).unwrap();
        let built = Command::new(&cc)
            .args(["-std=c11", "-Wall", "-Werror", "-I"])
            .arg(workspace_root().join("runtime"))
            .arg(&c_path)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );

        let mut inputs: Vec<(i64, i64)> = Vec::new();
        for x in [-61, -21, -1, 0, 1, 20, 61] {
            for y in [-21, 0, 21] {
                inputs.push((x, y));
            }
        }
        for _ in 0..12 {
            inputs.push((rng.int(-70, 70), rng.int(-70, 70)));
        }
        for &(x, y) in &inputs {
            for call_h in [false, true] {
                runs += 1;
                if let Some(id) = failed_check(&bin, x, y, call_h)
                    && let Some(what) = claimed_always(&report, &id)
                {
                    failures.push(format!(
                        "program {}: proven {} failed at x={} y={}\n{}",
                        p, what, x, y, src
                    ));
                }
            }
        }

        // Counterexamples of points outside loops must replay.
        for ob in &report.obligations {
            let Status::Disproved { model, .. } = &ob.status else {
                continue;
            };
            if !matches!(ob.kind, ObligationKind::Assert | ObligationKind::Refinement)
                || ob.vc.as_ref().is_ok_and(|q| q.result_free.is_some())
            {
                continue;
            }
            let get = |m: &BTreeMap<String, String>, k: &str| -> i64 {
                m.get(k).and_then(|v| v.parse().ok()).unwrap_or(0)
            };
            let (x, y) = (get(model, "x"), get(model, "y"));
            if x.abs() > i32::MAX as i64 || y.abs() > i32::MAX as i64 {
                continue;
            }
            replayed += 1;
            let got = failed_check(&bin, x, y, ob.function == "h");
            if got.as_deref() != Some(ob.id.as_str()) {
                failures.push(format!(
                    "program {}: counterexample x={} y={} of {} `{}` did not fail it (got {:?})\n{}",
                    p,
                    x,
                    y,
                    ob.kind.as_str(),
                    fastc::fmt::expr_to_source(&ob.expr),
                    got,
                    src
                ));
            }
        }
    }
    eprintln!(
        "differential: {} programs, {} proven points, {} runs, {} counterexamples replayed",
        programs, proven_points, runs, replayed
    );
    assert!(proven_points > programs, "the generator proves too little");
    assert!(failures.is_empty(), "{}", failures.join("\n---\n"));
}

/// The generator itself: every shape compiles (no Z3 or C compiler
/// needed).
#[test]
fn generated_programs_compile() {
    let mut rng = Rng(7);
    let mut seen: HashMap<String, ()> = HashMap::new();
    for _ in 0..20 {
        let src = program(&mut rng);
        seen.insert(src.clone(), ());
        fastc::compile(&src, "diff.fc").unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    }
    assert!(seen.len() > 10);
}
