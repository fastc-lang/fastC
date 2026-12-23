//! Differential soundness for places behind reference parameters (#271).
//!
//! Random functions over `mref(S)` / `ref(S)` struct parameters and
//! `mref(u32)` pointees: field reads and writes, branches, calls to
//! helpers that write the struct (with and without `@ensures`), locals lent
//! by `addrm`, and the shapes that must defeat tracking (a second
//! parameter that may alias the first, a pointer into a field, a
//! reference kept in a local), with contracts drawn from a pool of true and
//! false ones. Each program is proven at V2 and built at V1, where every
//! contract keeps its check, then run on fixed inputs, one process per
//! case (the two-parameter ones called with a second struct or a local
//! `u32`: since 1.6 passing the same memory twice is a compile error,
//! RFC 0016). An
//! obligation proven at V2 whose check fires in the V1 build is a
//! soundness bug.
//!
//! `FASTC_PLACE_PROGRAMS` (default 20) and `FASTC_PLACE_SEED` set the run.
//! Needs z3 and a C compiler; skips otherwise.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

const STRUCT: &str = "struct S {
    a: u32,
    b: u32,
    on: bool,
}

@requires(deref(s).a < 100)
@ensures(deref(s).a <= 100)
fn bump(s: mref(S)) {
    deref(s).a = deref(s).a + 1;
}

fn scramble(s: mref(S)) {
    deref(s).a = 77;
    deref(s).on = !deref(s).on;
}

fn poke(n: mref(u32)) {
    deref(n) = 55;
}

fn peek(s: ref(S)) -> u32 {
    return deref(s).b;
}
";

/// A contract pool over `deref(s)` (some false on purpose).
fn ensures(r: &mut Rng) -> String {
    r.pick(&[
        "deref(s).a <= 100",
        "deref(s).a < 50",
        "deref(s).b == 3",
        "deref(s).on",
        "!deref(s).on || (deref(s).a > 0)",
        "deref(s).a == 77",
        "result <= deref(s).a",
        "result == deref(s).b",
    ])
    .to_string()
}

fn requires(r: &mut Rng) -> String {
    r.pick(&[
        "deref(s).a < 100",
        "(deref(s).a < 100) && (deref(s).b == 3)",
        "deref(s).a <= 10",
    ])
    .to_string()
}

/// One generated function over `s: mref(S)` (and, for `kind` `alias` /
/// `into`, a second parameter that may share its memory).
fn function(r: &mut Rng, name: &str) -> (String, &'static str) {
    let mut body = String::new();
    let stmts = 1 + r.below(4);
    for k in 0..stmts {
        let line = match r.below(9) {
            0 => "    deref(s).a = deref(s).a + 1;\n".to_string(),
            1 => "    deref(s).b = 3;\n".to_string(),
            2 => "    if deref(s).on {\n        deref(s).a = 0;\n    }\n".to_string(),
            3 => "    bump(s);\n".to_string(),
            4 => "    scramble(addrm(deref(s)));\n".to_string(),
            5 => "    poke(addrm(deref(s).b));\n".to_string(),
            6 => format!("    let t{k} = peek(addr(deref(s)));\n    deref(s).b = t{k};\n"),
            7 => "    deref(s).on = deref(s).a > 5;\n".to_string(),
            _ => {
                format!("    let x{k}: u32 = 4;\n    poke(addrm(x{k}));\n    deref(s).b = x{k};\n")
            }
        };
        body.push_str(&line);
    }
    let req = requires(r);
    let ens = ensures(r);
    match r.below(10) {
        0 => (
            format!(
                "@requires({req})
@ensures({ens})
fn {name}(s: mref(S), t: mref(S)) -> u32 {{
    deref(t).a = 99;
    deref(t).on = false;
{body}    return deref(s).a;
}}
"
            ),
            "alias",
        ),
        1 => (
            format!(
                "@requires({req})
@ensures({ens})
fn {name}(s: mref(S), q: mref(u32)) -> u32 {{
    deref(q) = 88;
{body}    return deref(s).a;
}}
"
            ),
            "into",
        ),
        _ => (
            format!(
                "@requires({req})
@ensures({ens})
fn {name}(s: mref(S)) -> u32 {{
{body}    return deref(s).a;
}}
"
            ),
            "plain",
        ),
    }
}

const INPUTS: &[(u32, u32, bool)] = &[
    (0, 0, false),
    (3, 3, true),
    (9, 1, true),
    (50, 3, false),
    (99, 3, true),
];

fn program(r: &mut Rng) -> (String, usize) {
    let mut src = STRUCT.to_string();
    let mut runs = String::new();
    let mut n = 0;
    for i in 0..(2 + r.below(3)) {
        let name = format!("f{i}");
        let (f, kind) = function(r, &name);
        src.push('\n');
        src.push_str(&f);
        for (a, b, on) in INPUTS {
            let call = match kind {
                // A second struct, and a local `u32`: passing `v` (or its
                // field) twice breaks the no-alias rule (RFC 0016).
                "alias" => format!(
                    "let w = S {{ a: {b}, b: {a}, on: false }};\n    discard({name}(addrm(v), addrm(w)));"
                ),
                "into" => format!("let x: u32 = {b};\n    discard({name}(addrm(v), addrm(x)));"),
                _ => format!("discard({name}(addrm(v)));"),
            };
            runs.push_str(&format!(
                "fn run_{n}() -> void {{\n    let v = S {{ a: {a}, b: {b}, on: {on} }};\n    {call}\n}}\n"
            ));
            n += 1;
        }
    }
    src.push('\n');
    src.push_str(&runs);
    src.push_str("\nfn case_id() -> i32 {\n    return 1234567;\n}\n\nfn main() -> i32 {\n    let c = case_id();\n");
    for k in 0..n {
        src.push_str(&format!(
            "    if (c == {k}) {{\n        run_{k}();\n    }}\n"
        ));
    }
    src.push_str("    return 0;\n}\n");
    (src, n)
}

fn compiler() -> Option<&'static str> {
    ["cc", "gcc", "clang"].into_iter().find(|cc| {
        Command::new(cc)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

#[test]
fn proven_place_obligations_never_fail_at_runtime() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let Some(cc) = compiler().filter(|_| !cfg!(windows)) else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let programs: usize = std::env::var("FASTC_PLACE_PROGRAMS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let seed: u64 = std::env::var("FASTC_PLACE_SEED")
        .ok()
        .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0x5eed_0271);
    let mut r = Rng(seed | 1);
    let tmp = tempfile::tempdir().unwrap();
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (mut proven_total, mut fired_total) = (0, 0);
    let mut failures = Vec::new();
    for p in 0..programs {
        let (src, cases) = program(&mut r);
        let (_, _, report) = fastc::compile_with_policy(
            &src,
            "t.fc",
            P10Config::relaxed(),
            &cfg,
            &VerifyPolicy::at(VerifyLevel::V2),
        )
        .unwrap_or_else(|e| panic!("program {p} rejected: {e:?}\n{src}"));
        let is_proven =
            |o: &fastc::discharge::ContractObligation| matches!(o.status, Status::Proven { .. });
        // A loop invariant's one check stands for both of its obligations;
        // a callee's `@requires` entry check for every call to it.
        let proven: BTreeSet<String> = report
            .obligations
            .iter()
            .filter(|o| is_proven(o) && o.kind != fastc::discharge::ObligationKind::Requires)
            .map(|o| o.id.clone())
            .collect();
        proven_total += proven.len();
        let (c, _, _) = fastc::compile_with_policy(
            &src,
            "t.fc",
            P10Config::relaxed(),
            &cfg,
            &VerifyPolicy::at(VerifyLevel::V1),
        )
        .unwrap();
        let c = c.replace(
            "return 1234567;",
            "return (int32_t)atoi(getenv(\"FC_CASE\"));",
        );
        let c_file = tmp.path().join(format!("p{p}.c"));
        let bin = tmp.path().join(format!("p{p}"));
        std::fs::write(&c_file, &c).unwrap();
        let built = Command::new(cc)
            .args(["-std=c11", "-O0", "-I"])
            .arg(workspace_root().join("runtime"))
            .arg(&c_file)
            .arg("-o")
            .arg(&bin)
            .arg("-lm")
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}\n{src}",
            String::from_utf8_lossy(&built.stderr)
        );
        for k in 0..cases {
            let out = Command::new(&bin)
                .env("FC_CASE", k.to_string())
                .output()
                .unwrap();
            for line in String::from_utf8_lossy(&out.stderr).lines() {
                let Some(rest) = line.split("contract violated: ").nth(1) else {
                    continue;
                };
                fired_total += 1;
                let id: String = rest.chars().take_while(|c| *c != ':').collect();
                if proven.contains(&id) {
                    failures.push(format!(
                        "program {p} case {k}: proven {id} fired: {line}\n{src}"
                    ));
                }
            }
        }
    }
    eprintln!(
        "place differential: {programs} programs, {proven_total} proven obligations, \
         {fired_total} unproven checks fired"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(proven_total > programs, "too few proofs to mean anything");
    assert!(
        fired_total > 0,
        "no false contract ever fired: the inputs miss them"
    );
}
