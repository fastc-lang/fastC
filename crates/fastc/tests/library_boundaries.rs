//! Library boundaries (RFC 0024, #325): `@export_checked`, `mul_hi`,
//! integer `bit_cast`, the saturating prelude functions and `become`.
//!
//! Each feature is checked where it can go wrong: the C it emits (an
//! entry check that stays, a tail call that is a jump or `musttail`), the
//! values it computes on every installed C compiler against Rust's own
//! arithmetic, and what the verifier proves and refuses to prove about it
//! (those tests need Z3 and skip without it).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, DischargeReport, ObligationKind, SmtBackend, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3() -> bool {
    let ok = SmtBackend::detect().is_available();
    if !ok {
        eprintln!("skipping: z3 not on PATH");
    }
    ok
}

fn cfg() -> DischargeConfig {
    DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    }
}

/// Compile at `level` with discharge on (and no header): the C and the
/// report.
fn compile_at(src: &str, level: VerifyLevel) -> (String, DischargeReport) {
    let (c, _, report) = fastc::compile_with_policy(
        src,
        "t.fc",
        // Relaxed: the generated test programs have long `main`s.
        P10Config::relaxed(),
        &cfg(),
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    (c, report)
}

fn compile_error(src: &str, level: VerifyLevel) -> String {
    match fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::standard(),
        &cfg(),
        &VerifyPolicy::at(level),
    ) {
        Ok(_) => panic!("expected an error for\n{}", src),
        Err(e) => format!("{:?}", e),
    }
}

/// The C definition of the function `name`, up to its closing brace.
fn body<'a>(c: &'a str, name: &str) -> &'a str {
    let head = c
        .lines()
        .find(|l| {
            !l.starts_with(' ') && l.contains(&format!(" {}(", name)) && l.trim_end().ends_with('{')
        })
        .unwrap_or_else(|| panic!("no definition of {} in\n{}", name, c));
    let start = c.find(head).expect("line is in the text");
    let rest = &c[start..];
    let end = rest.find("\n}").map_or(rest.len(), |i| i + 2);
    &rest[..end]
}

fn status<'r>(report: &'r DischargeReport, function: &str, kind: ObligationKind) -> &'r Status {
    &report
        .obligations
        .iter()
        .find(|o| o.function == function && o.kind == kind)
        .unwrap_or_else(|| panic!("no {:?} obligation of {}", kind, function))
        .status
}

fn proven(s: &Status) -> bool {
    matches!(s, Status::Proven { .. })
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "fastc-library-boundaries-{}-{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fastc_runtime.h"), fastc::runtime::HEADER).unwrap();
    dir
}

/// Compile `src` to C, build it with every installed C compiler and run
/// it; each run must exit 0. `level` is the verification level.
fn run_everywhere(name: &str, src: &str, level: VerifyLevel) {
    let compilers = common::compilers();
    if compilers.is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let (c, _) = compile_at(src, level);
    let dir = scratch(name);
    let c_file = dir.join(format!("{name}.c"));
    std::fs::write(&c_file, &c).unwrap();
    for cc in compilers {
        let exe = common::exe_path(&dir, &format!("{name}_{}", cc.name.replace('-', "_")));
        cc.must_build(name, &c_file, &[dir.as_path()], &exe, &[]);
        let out = Command::new(&exe).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{} built with {}: {:?}\n{}",
            name,
            cc.name,
            out,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

// --- @export_checked ---

const EXPORTED: &str = r#"
@requires(len <= 1048576)
pub fn css_parse(len: usize) -> usize {
    return len % 7;
}

fn main() -> i32 {
    return cast(i32, css_parse(14));
}
"#;

fn with_export_checked(src: &str) -> String {
    src.replace("@requires(len", "@export_checked\n@requires(len")
}

#[test]
fn export_checked_keeps_the_entry_check_that_every_call_site_proves() {
    // Without the annotation the only call proves the precondition (the
    // interval tier, no Z3 needed), nothing else can enter, and the entry
    // check goes (#87).
    let (c, report) = compile_at(EXPORTED, VerifyLevel::V2);
    assert!(!report.entry_checks_removed.is_empty(), "{c}");
    assert!(!body(&c, "css_parse").contains("fc_contract_fail"), "{c}");
    // With it, a host may call the function with any argument: the check
    // stays, at V2 and V3.
    for level in [VerifyLevel::V2, VerifyLevel::V3] {
        if level == VerifyLevel::V3 && !z3() {
            continue;
        }
        let (c, report) = compile_at(&with_export_checked(EXPORTED), level);
        assert!(report.entry_checks_removed.is_empty(), "{c}");
        assert!(
            body(&c, "css_parse").contains("@requires(len <= 1048576) in css_parse"),
            "{c}"
        );
    }
}

#[test]
fn export_checked_is_checked_at_v0() {
    let (c, _) = compile_at(EXPORTED, VerifyLevel::V0);
    assert!(!body(&c, "css_parse").contains("fc_contract_fail"), "{c}");
    let (c, _) = compile_at(&with_export_checked(EXPORTED), VerifyLevel::V0);
    assert!(body(&c, "css_parse").contains("fc_contract_fail"), "{c}");
}

#[test]
fn export_checked_violation_aborts_with_the_clause() {
    let compilers = common::compilers();
    let Some(cc) = compilers.first() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let src = with_export_checked(EXPORTED).replace("css_parse(14)", "css_parse(2000000)");
    let (c, _) = compile_at(&src, VerifyLevel::V0);
    let dir = scratch("violation");
    let c_file = dir.join("v.c");
    std::fs::write(&c_file, &c).unwrap();
    let exe = common::exe_path(&dir, "v");
    cc.must_build("violation", &c_file, &[dir.as_path()], &exe, &[]);
    let out = Command::new(&exe).output().unwrap();
    assert!(common::is_trap(&out.status), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("@requires(len <= 1048576) in css_parse"),
        "{out:?}"
    );
}

#[test]
fn export_checked_header_documents_the_preconditions() {
    let (_, header) =
        fastc::compile_with_options(&with_export_checked(EXPORTED), "lib.fc", true).unwrap();
    let header = header.expect("a header");
    let at = header
        .find("size_t css_parse(size_t len);")
        .expect("prototype");
    let doc = &header[..at];
    assert!(
        doc.contains("Checked entry point (fastC @export_checked)"),
        "{header}"
    );
    assert!(
        doc.contains(" *   @requires(len <= 1048576)\n */\n"),
        "{header}"
    );
    // A function without the annotation gets no such comment.
    let (_, header) = fastc::compile_with_options(EXPORTED, "lib.fc", true).unwrap();
    assert!(!header.unwrap().contains("Checked entry point"));
}

// --- mul_hi and bit_cast ---

const U_TYPES: [(&str, u32); 4] = [("u8", 8), ("u16", 16), ("u32", 32), ("u64", 64)];

fn edge_values(bits: u32) -> Vec<u128> {
    let max = (1u128 << bits) - 1;
    let mut v = vec![
        0,
        1,
        2,
        3,
        max,
        max - 1,
        max / 2,
        max / 2 + 1,
        0x5a5a_5a5a_5a5a_5a5a & max,
    ];
    // A few fixed pseudo-random values.
    let mut x: u128 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..6 {
        x = (x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407))
            & u64::MAX as u128;
        v.push(x & max);
    }
    v
}

#[test]
fn mul_hi_and_bit_cast_compute_the_same_on_every_compiler() {
    let mut checks = Vec::new();
    for (t, bits) in U_TYPES {
        let vals = edge_values(bits);
        for &a in &vals {
            for &b in vals.iter().step_by(2) {
                let hi = (a * b) >> bits;
                checks.push(format!(
                    "(mul_hi(cast({t}, {a}), cast({t}, {b})) != cast({t}, {hi}))"
                ));
            }
            // bit_cast to the signed type and back.
            let signed = if a >> (bits - 1) == 1 {
                a as i128 - (1i128 << bits)
            } else {
                a as i128
            };
            let s = format!("i{bits}");
            let lit = if signed == -(1i128 << (bits - 1)) {
                format!("(cast({s}, {}) - cast({s}, 1))", signed + 1)
            } else {
                format!("cast({s}, {signed})")
            };
            checks.push(format!("(bit_cast({s}, cast({t}, {a})) != {lit})"));
            checks.push(format!("(bit_cast({t}, {lit}) != cast({t}, {a}))"));
        }
    }
    let mut src = String::from("fn main() -> i32 {\n");
    for (i, c) in checks.iter().enumerate() {
        src.push_str(&format!(
            "    if {c} {{\n        return {};\n    }}\n",
            i % 120 + 1
        ));
    }
    src.push_str("    return 0;\n}\n");
    // V0 and V2: the checks are the same C either way; V2 also runs the
    // verifier over every expression.
    run_everywhere("intfn", &src, VerifyLevel::V0);
}

#[test]
fn the_portable_mul_hi_agrees_with_the_wide_one() {
    // `fc_mul_hi_u64` without `unsigned __int128` (MSVC on 32-bit x86,
    // and any compiler that lacks it): forced here by undefining the
    // macro that selects the wide product.
    let Some(cc) = common::compilers()
        .into_iter()
        .find(|c| !c.is_msvc_like() && !cfg!(windows))
    else {
        eprintln!("skipping: no GNU-style C compiler");
        return;
    };
    let vals = edge_values(64);
    let mut c = String::from("#include \"fastc_runtime.h\"\nint main(void) {\n");
    for &a in &vals {
        for &b in &vals {
            let hi = ((a * b) >> 64) as u64;
            c.push_str(&format!(
                "    if (fc_mul_hi_u64({a}ull, {b}ull) != {hi}ull) return 1;\n"
            ));
        }
    }
    c.push_str("    return 0;\n}\n");
    let dir = scratch("portable");
    let c_file = dir.join("p.c");
    std::fs::write(&c_file, &c).unwrap();
    let exe = dir.join("p");
    let out = Command::new(&cc.name)
        .args(["-std=c11", "-U__SIZEOF_INT128__", "-I"])
        .arg(&dir)
        .arg(&c_file)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(Command::new(&exe).status().unwrap().code(), Some(0));
}

#[test]
fn mul_hi_and_bit_cast_are_exact_in_proofs() {
    if !z3() {
        return;
    }
    let src = r#"
@ensures(cast(u64, result) == ((cast(u64, a) * cast(u64, b)) >> 32))
fn hi32(a: u32, b: u32) -> u32 {
    return mul_hi(a, b);
}

@ensures((b > 1) || (result == 0))
fn hi64(a: u64, b: u64) -> u64 {
    return mul_hi(a, b);
}

@ensures(result == 18446744073709551614)
fn hi_max() -> u64 {
    return mul_hi(cast(u64, 18446744073709551615), cast(u64, 18446744073709551615));
}

@ensures(result < a)
fn hi_wrong(a: u8, b: u8) -> u8 {
    return mul_hi(a, b);
}

@ensures(bit_cast(u32, result) == x)
fn round_trip(x: u32) -> i32 {
    return bit_cast(i32, x);
}

@ensures(result >= 0)
fn sign_wrong(x: u32) -> i32 {
    return bit_cast(i32, x);
}

fn main() -> i32 {
    return 0;
}
"#;
    let (_, report) = compile_at(src, VerifyLevel::V2);
    for f in ["hi32", "hi64", "hi_max", "round_trip"] {
        let s = status(&report, f, ObligationKind::Ensures);
        assert!(proven(s), "{f}: {s:?}");
    }
    for f in ["hi_wrong", "sign_wrong"] {
        let s = status(&report, f, ObligationKind::Ensures);
        assert!(matches!(s, Status::Disproved { .. }), "{f}: {s:?}");
    }
}

// --- saturating arithmetic ---

/// The prelude's saturating functions, as written there.
fn saturating_source() -> String {
    let p = fastc::prelude::PRELUDE_SRC;
    let start = p
        .find("    // Saturating arithmetic (RFC 0024")
        .expect("start");
    let end = p[start..]
        .find("    // Bounded-generic helpers")
        .expect("end");
    p[start..start + end].to_string()
}

#[test]
fn saturating_functions_are_proven_at_v3() {
    if !z3() {
        return;
    }
    // The same functions as user code at V3: every @ensures and every
    // safety check of every body is proven, or the build fails.
    let src = format!(
        "{}\nfn main() -> i32 {{\n    return 0;\n}}\n",
        saturating_source().replace("pub fn", "fn")
    );
    let (_, report) = compile_at(&src, VerifyLevel::V3);
    let mut seen = 0;
    for o in &report.obligations {
        if o.function.contains("_sat_") {
            seen += 1;
            assert!(
                proven(&o.status),
                "{} {:?}: {:?}",
                o.function,
                o.kind,
                o.status
            );
        }
    }
    assert!(seen >= 20 * 2, "only {seen} obligations");
}

#[test]
fn checked_addition_reports_overflow_without_trapping() {
    if !z3() {
        return;
    }
    let src = r#"
@panics(never)
@ensures(result)
fn boundaries() -> bool {
    let min: i64 = -9223372036854775807 - 1;
    let a = math::checked_add_i64(min, -1);
    let b = math::checked_add_i64(9223372036854775807, 1);
    let c = math::checked_add_u64(18446744073709551615, 1);
    let d = math::checked_add_i64(min, 0);
    let e = math::checked_add_u64(18446744073709551614, 1);
    return is_none(a) && is_none(b) && is_none(c) && is_some(d) && is_some(e);
}
fn main() -> i32 { discard(boundaries()); return 0; }
"#;
    let (c, _) = compile_at(src, VerifyLevel::V3);
    for name in ["math__checked_add_i64", "math__checked_add_u64"] {
        let code = body(&c, name);
        assert!(
            !code.contains("fc_contract") && !code.contains("_overflow("),
            "{code}"
        );
    }
}

#[test]
fn proven_saturating_prelude_calls_are_trap_free() {
    if !z3() {
        return;
    }
    let mut src = String::from("@panics(never)\nfn main() -> i32 {\n");
    let mut names = Vec::new();
    for t in ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"] {
        for op in ["add", "sub", "mul"] {
            if op == "mul" && !matches!(t, "u8" | "u16") {
                continue;
            }
            let name = format!("{op}_sat_{t}");
            src.push_str(&format!(
                "    discard(math::{name}(cast({t}, 1), cast({t}, 2)));\n"
            ));
            names.push(format!("math__{name}"));
        }
    }
    src.push_str("    return 0;\n}\n");
    let (c, _) = compile_at(&src, VerifyLevel::V3);
    for name in names {
        let code = body(&c, &name);
        assert!(
            !code.contains("fc_trap")
                && !code.contains("fc_contract")
                && !code.contains("_overflow("),
            "{code}"
        );
    }
    for t in ["u32", "u64"] {
        let src = format!(
            "fn main() -> i32 {{ discard(math::mul_sat_{t}(cast({t}, 1), cast({t}, 2))); return 0; }}"
        );
        let (c, _) = compile_at(&src, VerifyLevel::V2);
        let code = body(&c, &format!("math__mul_sat_{t}"));
        assert!(code.contains("fc_contract_fail"), "{code}");
    }
}

#[test]
fn saturating_functions_match_rust() {
    let mut checks = Vec::new();
    for (t, bits, signed) in [
        ("u8", 8, false),
        ("u16", 16, false),
        ("u32", 32, false),
        ("u64", 64, false),
        ("i8", 8, true),
        ("i16", 16, true),
        ("i32", 32, true),
        ("i64", 64, true),
    ] {
        let (lo, hi): (i128, i128) = if signed {
            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
        } else {
            (0, (1i128 << bits) - 1)
        };
        let lit = |v: i128| {
            if v == lo && signed {
                format!("(cast({t}, {}) - cast({t}, 1))", v + 1)
            } else {
                format!("cast({t}, {v})")
            }
        };
        let vals: Vec<i128> = [lo, lo + 1, -2, -1, 0, 1, 2, 3, hi / 2, hi - 1, hi]
            .into_iter()
            .filter(|v| (lo..=hi).contains(v))
            .collect();
        let clamp = |v: i128| v.clamp(lo, hi);
        for &a in &vals {
            for &b in &vals {
                let mut ops = vec![("add", clamp(a + b)), ("sub", clamp(a - b))];
                if !signed {
                    ops.push(("mul", a.checked_mul(b).map_or(hi, clamp)));
                }
                for (op, want) in ops {
                    checks.push(format!(
                        "(math::{op}_sat_{t}({}, {}) != {})",
                        lit(a),
                        lit(b),
                        lit(want)
                    ));
                }
            }
        }
    }
    let mut src = String::from("fn main() -> i32 {\n");
    for (i, c) in checks.iter().enumerate() {
        src.push_str(&format!(
            "    if {c} {{\n        return {};\n    }}\n",
            i % 120 + 1
        ));
    }
    src.push_str("    return 0;\n}\n");
    run_everywhere("saturating", &src, VerifyLevel::V2);
}

#[test]
fn callers_rely_on_the_saturating_contracts() {
    if !z3() {
        return;
    }
    let src = r#"
@ensures(result >= a)
fn credit(a: u32, n: u32) -> u32 {
    return math::add_sat_u32(a, n);
}

@ensures(result <= a)
fn debit(a: i64, n: i64) -> i64 {
    if (n < cast(i64, 0)) {
        return a;
    }
    return math::sub_sat_i64(a, n);
}

fn main() -> i32 {
    return cast(i32, credit(1, 2) - 3);
}
"#;
    let (_, report) = compile_at(src, VerifyLevel::V2);
    for f in ["credit", "debit"] {
        let s = status(&report, f, ObligationKind::Ensures);
        assert!(proven(s), "{f}: {s:?}");
    }
}

// --- become ---

const COUNT_DOWN: &str = r#"
@requires(n <= 100000000)
fn count(n: u32, acc: u64) -> u64 {
    if (n == 0) {
        return acc;
    }
    become count(n - 1, acc + 3);
}

fn main() -> i32 {
    if (count(50000000, cast(u64, 0)) != cast(u64, 150000000)) {
        return 1;
    }
    return 0;
}
"#;

#[test]
fn a_self_tail_call_is_a_jump_on_every_compiler() {
    let (c, _) = compile_at(COUNT_DOWN, VerifyLevel::V2);
    let f = body(&c, "count");
    assert!(f.contains("fc_tail_entry:"), "{f}");
    assert!(f.contains("goto fc_tail_entry;"), "{f}");
    assert!(!f.contains("return count("), "{f}");
    assert!(!c.contains("FC_MUSTTAIL"), "{c}");
    // Fifty million frames would overflow any default stack: unoptimised
    // builds run it only because it is a loop.
    run_everywhere("selftail", COUNT_DOWN, VerifyLevel::V2);
}

#[test]
fn a_self_tail_call_checks_the_precondition_again() {
    // The jump goes back before the entry checks, as a call would: the
    // tail call with n = 11 traps at V1 (and is disproved where proven).
    let src = r#"
@requires(n <= 10)
fn up(n: u32) -> u32 {
    if (n == 0) {
        return 0;
    }
    become up(n + 1);
}

fn main() -> i32 {
    return cast(i32, up(5));
}
"#;
    let compilers = common::compilers();
    let Some(cc) = compilers.first() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let (c, _) = compile_at(src, VerifyLevel::V1);
    let dir = scratch("retry");
    let c_file = dir.join("r.c");
    std::fs::write(&c_file, &c).unwrap();
    let exe = common::exe_path(&dir, "r");
    cc.must_build("retry", &c_file, &[dir.as_path()], &exe, &[]);
    let out = Command::new(&exe).output().unwrap();
    assert!(common::is_trap(&out.status), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("@requires(n <= 10) in up"));
    if z3() {
        let (_, report) = compile_at(src, VerifyLevel::V2);
        let site = report
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::CallSite && o.function.ends_with("->up"))
            .expect("the tail call is a call site");
        assert!(
            matches!(site.status, Status::Disproved { .. }),
            "{:?}",
            site.status
        );
    }
}

const PING_PONG: &str = r#"
fn ping(n: u32, acc: u64) -> u64 {
    if (n == 0) {
        return acc;
    }
    become pong(n - 1, acc + 1);
}

fn pong(n: u32, acc: u64) -> u64 {
    if (n == 0) {
        return acc;
    }
    become ping(n - 1, acc + 2);
}

fn tick(n: u32) -> void {
    if (n == 0) {
        return;
    }
    become tock(n - 1);
}

fn tock(n: u32) -> void {
    if (n == 0) {
        return;
    }
    become tick(n - 1);
}

fn main() -> i32 {
    tick(20000000);
    if (ping(20000000, cast(u64, 0)) != cast(u64, 30000000)) {
        return 1;
    }
    return 0;
}
"#;

/// Does `cc` know `__attribute__((musttail))`?
fn has_musttail(cc: &common::Cc, dir: &Path) -> bool {
    if cc.is_msvc_like() {
        return false;
    }
    let probe = dir.join("probe.c");
    std::fs::write(
        &probe,
        "#if !defined(__has_attribute)\n#error no\n#elif !__has_attribute(musttail)\n#error no\n\
         #endif\nint main(void) { return 0; }\n",
    )
    .unwrap();
    Command::new(&cc.name)
        .arg("-c")
        .arg(&probe)
        .arg("-o")
        .arg(dir.join("probe.o"))
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn a_tail_call_to_another_function_is_musttail_or_does_not_build() {
    let (c, _) = compile_at(PING_PONG, VerifyLevel::V2);
    assert!(c.contains("FC_MUSTTAIL return pong("), "{c}");
    assert!(c.contains("FC_MUSTTAIL return tock("), "{c}");
    assert!(c.contains("#ifndef FC_MUSTTAIL"), "{c}");
    let dir = scratch("musttail");
    let c_file = dir.join("m.c");
    std::fs::write(&c_file, &c).unwrap();
    for cc in common::compilers() {
        let exe = common::exe_path(&dir, &format!("m_{}", cc.name.replace('-', "_")));
        let out = cc.build_exe(&c_file, &[dir.as_path()], &exe, &[]);
        if has_musttail(&cc, &dir) {
            assert!(out.status.success(), "{}: {out:?}", cc.name);
            let run = Command::new(&exe).output().unwrap();
            assert_eq!(run.status.code(), Some(0), "{}: {run:?}", cc.name);
        } else {
            // Never an ordinary call that could overflow the stack.
            assert!(
                !out.status.success(),
                "{} built it without musttail",
                cc.name
            );
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                text.contains("needs a C compiler with"),
                "{}: {text}",
                cc.name
            );
        }
    }
}

#[test]
fn ensures_through_a_tail_call_are_proven_or_refused() {
    if !z3() {
        return;
    }
    // Proven: each frame's @ensures follows from the next frame's.
    let good = r#"
@ensures(result == (acc + cast(u64, n)))
fn add_down(n: u32, acc: u64) -> u64 {
    if (n == 0) {
        return acc;
    }
    become add_down(n - 1, acc + 1);
}

fn main() -> i32 {
    return cast(i32, add_down(3, cast(u64, 4)) - cast(u64, 7));
}
"#;
    let (c, report) = compile_at(good, VerifyLevel::V2);
    assert!(proven(status(&report, "add_down", ObligationKind::Ensures)));
    assert!(body(&c, "add_down").contains("goto fc_tail_entry;"));
    // Holds of the last frame only: refused, at every level that checks
    // contracts, because no runtime check can stand in for the proof.
    let bad = good.replace(
        "@ensures(result == (acc + cast(u64, n)))",
        "@ensures(result == acc)",
    );
    for level in [VerifyLevel::V1, VerifyLevel::V2] {
        let e = compile_error(&bad, level);
        assert!(e.contains("uses `become`, so its @ensures"), "{e}");
    }
    // V0 checks no contract, so there is nothing to refuse.
    compile_at(&bad, VerifyLevel::V0);
}

#[test]
fn become_formats_and_round_trips() {
    let src = "@export_checked\n@requires(n > 0)\npub fn f(n: u32, x: u64) -> u64 {\n    \
               let h: u64 = mul_hi(x, x);\n    let s: i64 = bit_cast(i64, h);\n    \
               if (s < cast(i64, 0)) {\n        return h;\n    }\n    \
               become f(n, h);\n}\n";
    let out = fastc::format(src, "f.fc").unwrap();
    assert_eq!(out, src);
}

/// A `become` inside a `match` arm (RFC 0011) is held to the same rules as
/// one anywhere else: the frame rule, the signature rule, pending defers,
/// and a payload binder may hold a pointer into the frame.
#[test]
fn become_in_a_match_arm_is_checked() {
    let addr_local = r#"
enum Step { Go(u32), Stop, }

fn read(p: ref(u32), s: Step) -> u32 {
    match s {
        Step_Go(n) => {
            let local: u32 = n;
            become read(addr(local), Step_Stop);
        }
        Step_Stop => {
            return deref(p);
        }
    }
}

fn main() -> i32 {
    let x: u32 = 5;
    return cast(i32, read(addr(x), Step_Go(2)));
}
"#;
    let e = compile_error(addr_local, VerifyLevel::V1);
    assert!(
        e.contains("passes an address in this function's frame"),
        "{e}"
    );

    let signature = r#"
enum Op { Call(u32), Done, }

fn other(a: u64) -> u32 {
    return cast(u32, a);
}

fn run(o: Op) -> u32 {
    match o {
        Op_Call(n) => {
            become other(cast(u64, n));
        }
        Op_Done => {
            return 0;
        }
    }
}

fn main() -> i32 {
    return cast(i32, run(Op_Call(1)));
}
"#;
    let e = compile_error(signature, VerifyLevel::V1);
    assert!(e.contains("different signatures"), "{e}");

    let binder = r#"
enum Hold { Ptr(ref(u32)), Nothing, }

fn walk(p: ref(u32), h: Hold) -> u32 {
    match h {
        Hold_Ptr(q) => {
            become walk(q, Hold_Nothing);
        }
        Hold_Nothing => {
            return deref(p);
        }
    }
}

fn main() -> i32 {
    let x: u32 = 5;
    return cast(i32, walk(addr(x), Hold_Ptr(addr(x))));
}
"#;
    let e = compile_error(binder, VerifyLevel::V1);
    assert!(e.contains("may point into this function's frame"), "{e}");

    // A legal self tail call in an arm is still a jump.
    let ok = r#"
enum Ctl { More(u32), End, }

fn count(n: u32, c: Ctl) -> u32 {
    match c {
        Ctl_More(k) => {
            if (k == 0) {
                return n;
            }
            become count(n + 1, Ctl_More(k - 1));
        }
        Ctl_End => {
            return n;
        }
    }
}

fn main() -> i32 {
    return cast(i32, count(0, Ctl_More(3))) - 3;
}
"#;
    let (c, _) = compile_at(ok, VerifyLevel::V1);
    let f = body(&c, "count");
    assert!(f.contains("goto fc_tail_entry;"), "{f}");
}

/// `bit_cast` is one builtin (RFC 0024 and RFC 0020): the same syntax
/// between integers of one width and between a float and the unsigned
/// integer of its bits; the types decide which. Both kinds in one
/// program, nested, in code and in contracts, proven and run.
#[test]
fn bit_cast_is_one_builtin_for_integers_and_floats() {
    let src = r#"
@requires(!is_nan(x))
@ensures(result == x)
fn round_trip_f(x: f64) -> f64 {
    let bits: u64 = bit_cast(u64, x);
    return bit_cast(f64, bits);
}

@ensures(bit_cast(u32, result) == x)
fn round_trip_i(x: u32) -> i32 {
    return bit_cast(i32, x);
}

@requires(!is_nan(x))
@ensures((result < 0) == signbit(x))
fn sign_of(x: f64) -> i64 {
    return bit_cast(i64, bit_cast(u64, x));
}

@ensures(bit_cast(u32, result) == n)
fn from_bits32(n: u32) -> f32 {
    return bit_cast(f32, n);
}

fn main() -> i32 {
    let one: f64 = bit_cast(f64, 0x3ff0000000000000);
    let a: f64 = round_trip_f(one);
    let b: i32 = round_trip_i(cast(u32, 4294967295));
    let c: i64 = sign_of(0.0 - a);
    if (a != 1.0) || (b != -1) || (c >= 0) {
        return 1;
    }
    discard(from_bits32(cast(u32, 0)));
    return 0;
}
"#;
    if z3() {
        let (_, report) = compile_at(src, VerifyLevel::V2);
        for f in ["round_trip_f", "round_trip_i", "sign_of"] {
            let s = status(&report, f, ObligationKind::Ensures);
            assert!(proven(s), "{f}: {s:?}");
        }
    }
    run_everywhere("bitcast_unified", src, VerifyLevel::V2);
}
