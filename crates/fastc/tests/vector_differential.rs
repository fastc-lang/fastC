//! Differential soundness for vector and string views (RFC 0017).
//!
//! Random functions over `ref(Vec[u8])` and `ref(Str)` parameters, with
//! loops over them, `vec::get` / `vec::len` / `str::byte_at`, early
//! returns, and contracts drawn from a pool of true and false ones
//! (lengths, elements, quantifiers, a view beside a writing
//! `mref`). Each program is proven at V2 and built at V1, where every
//! contract keeps its check; it then runs on a fixed set of inputs, one
//! process per (function, input). An obligation proven at V2 whose check
//! fires in the V1 build is a soundness bug (for a loop invariant, whose
//! one check stands for both of its obligations: when both are proven).
//!
//! `FASTC_VECTOR_PROGRAMS` (default 20) and `FASTC_VECTOR_SEED` (default
//! the CI seed) set the run. Needs z3 and a C compiler; skips otherwise.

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

/// xorshift64*: reproducible from the seed alone.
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
    fn pct(&mut self, p: u64) -> bool {
        self.next() % 100 < p
    }
}

/// Byte vectors the functions run on.
const VECS: &[&[u8]] = &[
    &[],
    &[7],
    &[0, 1, 2, 3],
    &[97, 97, 97],
    &[5, 0, 5, 0, 5],
    &[255, 1, 97, 200, 3, 97, 0, 9],
];

/// Strings the functions run on.
const STRS: &[&str] = &["", "a", "GET /", "zz", "hello world"];

/// The `x` argument.
const XS: &[u8] = &[0, 5, 97];

/// One generated function: its source, and how to call it from a case.
struct Gen {
    src: String,
    /// `vec`, `str` or `alias`: which inputs it takes.
    kind: &'static str,
}

fn cmp(r: &mut Rng) -> &'static str {
    r.pick(&["==", "!=", "<", "<=", ">", ">="])
}

fn count_fn(r: &mut Rng, name: &str) -> Gen {
    let c = cmp(r);
    let len = r.pick(&["v.len", "vec::len(v)"]);
    let inv = if r.pct(80) {
        "    @invariant(k <= v.len)\n    @invariant(n <= k)\n"
    } else if r.pct(50) {
        "    @invariant(k <= v.len)\n"
    } else {
        // Wrong on purpose: false once a match is counted.
        "    @invariant(n == 0)\n"
    };
    let ens = r
        .pick(&[
            "result <= v.len",
            "result < v.len",
            "result == 0",
            "(result == 0) || exists(j in 0..v.len, at(v, j) CMP x)",
            "(result < v.len) || forall(j in 0..v.len, at(v, j) CMP x)",
            "result <= 3",
        ])
        .replace("CMP", c);
    Gen {
        src: format!(
            "@ensures({ens})
fn {name}(v: ref(Vec[u8]), x: u8) -> usize {{
    let n: usize = 0;
    let k: usize = 0;
{inv}    while (k < {len}) {{
        if (vec::get(v, k) {c} x) {{
            n = n + 1;
        }}
        k = k + 1;
    }}
    return n;
}}
"
        ),
        kind: "vec",
    }
}

fn find_fn(r: &mut Rng, name: &str) -> Gen {
    let inv = if r.pct(75) {
        "    @invariant(k <= v.len)\n    @invariant(forall(j in 0..k, at(v, j) != x))\n"
    } else if r.pct(50) {
        "    @invariant(k <= v.len)\n"
    } else {
        "    @invariant(k <= v.len)\n    @invariant(forall(j in 0..k, at(v, j) == x))\n"
    };
    let ens = r.pick(&[
        "result <= v.len",
        "(result == v.len) || (at(v, result) == x)",
        "forall(j in 0..result, at(v, j) != x)",
        "result < v.len",
        "(result == v.len) || (at(v, result) != x)",
        "exists(j in 0..v.len, at(v, j) == x)",
    ]);
    Gen {
        src: format!(
            "@ensures({ens})
fn {name}(v: ref(Vec[u8]), x: u8) -> usize {{
    let k: usize = 0;
{inv}    while (k < v.len) {{
        if (vec::get(v, k) == x) {{
            return k;
        }}
        k = k + 1;
    }}
    return v.len;
}}
"
        ),
        kind: "vec",
    }
}

fn byte_fn(r: &mut Rng, name: &str) -> Gen {
    let c = cmp(r);
    let c2 = if r.pct(70) { c } else { cmp(r) };
    let at = r.pick(&["str::byte_at(s, i)", "str::byte_at(s, s.len - 1)"]);
    let req = if at.contains("s.len - 1") {
        "@requires((s.len > 0) && (i < s.len))"
    } else {
        "@requires(i < s.len)"
    };
    let ens = r
        .pick(&[
            "result == (at(s, i) C2 x)",
            "result == (at(s, s.len - cast(usize, 1)) C2 x)",
            "result == (at(s, 0) C2 x)",
            "result || !(exists(j in 0..s.len, at(s, j) C2 x))",
            "!result || exists(j in 0..s.len, at(s, j) C2 x)",
        ])
        .replace("C2", c2);
    Gen {
        src: format!(
            "{req}
@ensures({ens})
fn {name}(s: ref(Str), i: usize, x: u8) -> bool {{
    let n = str::byte_count(s);
    discard(n);
    return {at} {c} x;
}}
"
        ),
        kind: "str",
    }
}

fn last_fn(r: &mut Rng, name: &str) -> Gen {
    let ens = r.pick(&[
        "result == at(v, v.len - cast(usize, 1))",
        "exists(j in 0..v.len, at(v, j) == result)",
        "forall(j in 0..v.len, at(v, j) <= result)",
        "result == at(v, 0)",
        "result != 0",
    ]);
    Gen {
        src: format!(
            "@requires(v.len > 0)
@ensures({ens})
fn {name}(v: ref(Vec[u8])) -> u8 {{
    return vec::get(v, vec::len(v) - 1);
}}
"
        ),
        kind: "last",
    }
}

/// A writer beside a view: `w` is another vector at the call (passing
/// `v` twice breaks the no-alias rule, RFC 0016), so `v`'s view holds at
/// the `return` while `w` changes; one clause in the pool is false.
fn alias_fn(r: &mut Rng, name: &str) -> Gen {
    let ens = r.pick(&[
        "v.len == 1",
        "result == v.len",
        "at(v, 0) == 1",
        "at(v, 0) == 2",
    ]);
    Gen {
        src: format!(
            "@requires((v.len == 1) && (at(v, 0) == 1))
@ensures({ens})
fn {name}(v: ref(Vec[u8]), w: mref(Vec[u8])) -> usize {{
    let before = v.len;
    discard(vec::pop(w));
    vec::push(w, 2);
    vec::push(w, 3);
    return before;
}}
"
        ),
        kind: "alias",
    }
}

fn byte_lit(b: u8) -> String {
    format!("cast(u8, {})", b)
}

/// The statements that build `name`, a `Vec[u8]` holding `bytes`.
fn build_vec(name: &str, bytes: &[u8]) -> String {
    let mut s = format!("    let {name}: Vec[u8] = vec::new(cast(u8, 0));\n");
    for b in bytes {
        s.push_str(&format!(
            "    vec::push(addrm({name}), {});\n",
            byte_lit(*b)
        ));
    }
    s
}

/// One case: a function called on one input, as a `run_N` function.
fn case(n: usize, f: &str, g: &Gen, k: usize) -> String {
    let x = XS[k % XS.len()];
    let body = match g.kind {
        "vec" => {
            let bytes = VECS[k % VECS.len()];
            format!(
                "{}    let r = {f}(addr(v), {});\n    discard(r);\n    vec::release(addrm(v));\n",
                build_vec("v", bytes),
                byte_lit(x)
            )
        }
        "last" => {
            let bytes = VECS[k % VECS.len()];
            format!(
                "{}    if (v.len > 0) {{\n        let r = {f}(addr(v));\n        discard(r);\n    }}\n    vec::release(addrm(v));\n",
                build_vec("v", bytes)
            )
        }
        "str" => {
            let text = STRS[k % STRS.len()];
            let i = k % 3;
            format!(
                "    let s: Str = str::from_cstr(cstr(\"{text}\"));\n    if (cast(usize, {i}) < s.len) {{\n        let r = {f}(addr(s), cast(usize, {i}), {});\n        discard(r);\n    }}\n    str::dispose(addrm(s));\n",
                byte_lit(x)
            )
        }
        _ => format!(
            "{}{}    let r = {f}(addr(v), addrm(w));\n    discard(r);\n    vec::release(addrm(w));\n    vec::release(addrm(v));\n",
            build_vec("v", &[1]),
            build_vec("w", &[1])
        ),
    };
    format!("fn run_{n}() -> void {{\n{body}}}\n")
}

/// A program: its source and the number of cases its `main` dispatches.
fn program(r: &mut Rng) -> (String, usize) {
    let mut fns = Vec::new();
    let count = 2 + r.below(3);
    for i in 0..count {
        let name = format!("f{i}");
        let g = match r.below(9) {
            0 | 1 => count_fn(r, &name),
            2 | 3 => find_fn(r, &name),
            4 | 5 => byte_fn(r, &name),
            6 | 7 => last_fn(r, &name),
            _ => alias_fn(r, &name),
        };
        fns.push((name, g));
    }
    let mut src = String::new();
    let mut runs = String::new();
    let mut n = 0;
    for (name, g) in &fns {
        src.push_str(&g.src);
        src.push('\n');
        let inputs = match g.kind {
            "alias" => 1,
            _ => 6,
        };
        for k in 0..inputs {
            runs.push_str(&case(n, name, g, k));
            n += 1;
        }
    }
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
fn proven_view_obligations_never_fail_at_runtime() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let Some(cc) = compiler().filter(|_| !cfg!(windows)) else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let programs: usize = std::env::var("FASTC_VECTOR_PROGRAMS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let seed: u64 = std::env::var("FASTC_VECTOR_SEED")
        .ok()
        .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0x5eed_0017);
    let mut r = Rng(seed | 1);
    let tmp = tempfile::tempdir().unwrap();
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (mut proven_total, mut runs_total, mut fired_total) = (0, 0, 0);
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
        // One runtime check stands for both obligations of an invariant
        // (on entry, preserved): it may fire only if both are proven.
        let proven: BTreeSet<String> = report
            .obligations
            .iter()
            .filter(|o| is_proven(o))
            .filter(|o| {
                !o.kind.is_invariant()
                    || report
                        .obligations
                        .iter()
                        .filter(|p| p.function == o.function && p.span == o.span)
                        .filter(|p| p.kind.is_invariant())
                        .all(is_proven)
            })
            .map(|o| o.id.clone())
            .collect();
        proven_total += proven.len();
        // Every check kept: a proven obligation's check is still there.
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
            runs_total += 1;
            let stderr = String::from_utf8_lossy(&out.stderr);
            for line in stderr.lines() {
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
        "vector differential: {programs} programs, {proven_total} proven obligations, \
         {runs_total} runs, {fired_total} unproven checks fired"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    // The run must exercise both sides.
    assert!(proven_total > programs, "too few proofs to mean anything");
    assert!(
        fired_total > 0,
        "no false contract ever fired: the inputs miss them"
    );
}
